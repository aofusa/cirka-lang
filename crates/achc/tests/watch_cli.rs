//! `achc run --interp --watch` (FEAT-0309, ADR-219): a change of the
//! source runs the program again. `CIRKA_WATCH_RUNS=2` stops the watch
//! after the second run; every wait is bounded.

use cirka_testkit::{exit_code, work_dir};
use std::io::{BufRead, BufReader, Read};
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(60);

#[test]
fn run_watch_runs_again_after_a_change() {
    let dir = work_dir("achc-watch-cli", "src");
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("Main.hs");
    std::fs::write(&file, "main :: IO ()\nmain = putStrLn \"one\"\n").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_achc"))
        .args(["run", "--interp", "--watch"])
        .arg(&file)
        .current_dir(&dir)
        .env("CIRKA_WATCH_RUNS", "2")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let out = child.stdout.take().unwrap();
    let (tx, lines) = channel();
    std::thread::spawn(move || {
        for l in BufReader::new(out).lines() {
            let Ok(l) = l else { break };
            if tx.send(l).is_err() {
                break;
            }
        }
    });
    let first = lines.recv_timeout(WAIT);
    if first.as_deref() != Ok("one") {
        let _ = child.kill();
        let _ = child.wait();
        panic!("the first run printed {first:?}");
    }
    std::fs::write(&file, "main :: IO ()\nmain = putStrLn \"second\"\n").unwrap();
    let second = lines.recv_timeout(WAIT);
    let deadline = Instant::now() + WAIT;
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break Some(s);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let mut err = String::new();
    if let Some(mut e) = child.stderr.take() {
        let _ = e.read_to_string(&mut err);
    }
    assert_eq!(second.as_deref(), Ok("second"), "{err}");
    let status = status.expect("the watch stops after two runs");
    assert_eq!(exit_code(status), 0, "{err}");
    assert_eq!(err, "--- achc: a source file changed, running again ---\n");
}
