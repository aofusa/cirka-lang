//! Streamed runs, the two modes of `execute`, the program's own working
//! directory and the diagnostic of what needs a native build (FEAT-1035,
//! 06-ir.md §2.7).

use super::*;
use cirka_diagnostics::FileId;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

fn module(src: &str) -> Module {
    let m = crate::parse(FileId(0), src).expect("parse");
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    m
}

/// What reached the streams of a run, in order.
#[derive(Debug, PartialEq, Eq)]
enum Event {
    Out(Vec<u8>),
    Err(Vec<u8>),
    Read(Vec<u8>),
}

type Log = Arc<Mutex<Vec<Event>>>;

/// An input that hands out one chunk (a line) per read and records it.
struct Chunks {
    chunks: VecDeque<Vec<u8>>,
    log: Log,
}

impl std::io::Read for Chunks {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let Some(c) = self.chunks.pop_front() else {
            return Ok(0);
        };
        let n = c.len().min(buf.len());
        buf[..n].copy_from_slice(&c[..n]);
        self.log.lock().unwrap().push(Event::Read(c[..n].to_vec()));
        Ok(n)
    }
}

/// A writer that records what reaches stdout (`err` false) or stderr;
/// consecutive writes to one stream make one event.
struct Record {
    log: Log,
    err: bool,
}

impl std::io::Write for Record {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let mut log = self.log.lock().unwrap();
        let same = matches!(
            (log.last(), self.err),
            (Some(Event::Out(_)), false) | (Some(Event::Err(_)), true)
        );
        if same {
            if let Some(Event::Out(v) | Event::Err(v)) = log.last_mut() {
                v.extend_from_slice(b);
            }
        } else if self.err {
            log.push(Event::Err(b.to_vec()));
        } else {
            log.push(Event::Out(b.to_vec()));
        }
        Ok(b.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Streams that read `input` one chunk at a time and record into `log`.
fn streams(input: &[&[u8]], log: &Log) -> Io<'static> {
    Io::Streamed(Streams {
        stdin: Box::new(Chunks {
            chunks: input.iter().map(|c| c.to_vec()).collect(),
            log: log.clone(),
        }),
        stdout: Box::new(Record {
            log: log.clone(),
            err: false,
        }),
        stderr: Box::new(Record {
            log: log.clone(),
            err: true,
        }),
    })
}

const MODES: [RunMode; 2] = [RunMode::Safe, RunMode::Fast];

/// A dialog: prompts, lines read, a warning on stderr, and the end of the
/// input as the exit code.
const DIALOG: &str = r#"
extern fn cirka_write_bytes(ptr) -> void
extern fn cirka_ewrite_bytes(ptr) -> void
extern fn cirka_read_line() -> ptr
extern fn cirka_stdin_eof() -> i64

fn main() -> i64 {
entry:
  let _ = extern cirka_write_bytes("name? ")
  let a = extern cirka_read_line()
  let _ = extern cirka_write_bytes("hello, ")
  let _ = extern cirka_write_bytes(a)
  drop a
  let _ = extern cirka_write_bytes("\n")
  let _ = extern cirka_ewrite_bytes("warn\n")
  let _ = extern cirka_write_bytes("again? ")
  let b = extern cirka_read_line()
  let _ = extern cirka_write_bytes(b)
  drop b
  let _ = extern cirka_write_bytes("\n")
  let e = extern cirka_stdin_eof()
  ret e
}
"#;

/// A prompt reaches the writer before the read that waits for its answer
/// (stdout is flushed before stdin is read, as natively), stderr comes
/// after the stdout written before it, and a newline alone does not flush
/// stdout. The counts are those of a captured run.
#[test]
fn prompts_reach_the_writer_before_the_read() {
    let m = module(DIALOG);
    for mode in MODES {
        let log = Log::default();
        let r = execute::<&str>(
            &m,
            mode,
            &[],
            streams(&[b"ann\n", b"bob\n"], &log),
            u64::MAX,
        )
        .unwrap();
        let events = std::mem::take(&mut *log.lock().unwrap());
        assert_eq!(
            events,
            [
                Event::Out(b"name? ".to_vec()),
                Event::Read(b"ann\n".to_vec()),
                Event::Out(b"hello, ann\n".to_vec()),
                Event::Err(b"warn\n".to_vec()),
                Event::Out(b"again? ".to_vec()),
                Event::Read(b"bob\n".to_vec()),
                Event::Out(b"bob\n".to_vec()),
            ],
            "{mode:?}"
        );
        assert_eq!((r.stdout.as_str(), r.stderr.as_str()), ("", ""));
        let c = execute::<&str>(&m, mode, &[], Io::Captured(b"ann\nbob\n"), u64::MAX).unwrap();
        assert_eq!(c.stdout, "name? hello, ann\nagain? bob\n");
        assert_eq!(c.stderr, "warn\n");
        assert_eq!((r.exit_code, c.exit_code), (1, 1));
        assert_eq!(r.stats, c.stats, "{mode:?}");
        assert_eq!((r.leaked, r.orderly), (c.leaked, c.orderly));
    }
}

/// A character that two reads cut is read whole.
#[test]
fn a_cut_character_is_read_whole() {
    let m = module(
        "extern fn cirka_read_char() -> i64\nextern fn cirka_write_i64(i64) -> void\n\
         fn main() -> i64 {\nentry:\n  let c = extern cirka_read_char()\n  \
         let _ = extern cirka_write_i64(c)\n  ret 0\n}\n",
    );
    for mode in MODES {
        let log = Log::default();
        let r = execute::<&str>(
            &m,
            mode,
            &[],
            streams(&[b"\xE3\x81", b"\x82\n"], &log),
            u64::MAX,
        )
        .unwrap();
        assert_eq!(r.exit_code, 0);
        let events = std::mem::take(&mut *log.lock().unwrap());
        assert_eq!(
            events,
            [
                Event::Read(b"\xE3\x81".to_vec()),
                Event::Read(b"\x82\n".to_vec()),
                Event::Out(b"12354".to_vec()),
            ],
            "{mode:?}"
        );
    }
}

/// One entry point takes the mode: `fast` is the VM, `safe` the
/// interpreter, and both give what `vm::run` and `run` give.
#[test]
fn one_entry_point_for_both_modes() {
    assert_eq!(RunMode::parse("fast"), Some(RunMode::Fast));
    assert_eq!(RunMode::parse("safe"), Some(RunMode::Safe));
    assert_eq!(RunMode::parse("jit"), None);
    assert_eq!(RunMode::default(), RunMode::Fast);
    assert_eq!(RunMode::Safe.name(), "safe");
    let m = module(DIALOG);
    let input = b"ann\nbob\n";
    let safe = execute::<&str>(&m, RunMode::Safe, &[], Io::Captured(input), u64::MAX).unwrap();
    let fast = execute::<&str>(&m, RunMode::Fast, &[], Io::Captured(input), u64::MAX).unwrap();
    assert_eq!(safe, run(&m, input, u64::MAX).unwrap());
    assert_eq!(fast, vm::run(&m, input, u64::MAX).unwrap());
    assert_eq!(
        (&safe.stdout, &safe.stderr, safe.exit_code),
        (&fast.stdout, &fast.stderr, fast.exit_code)
    );
    assert_eq!(
        (safe.stats.allocs, safe.stats.frees),
        (fast.stats.allocs, fast.stats.frees)
    );
}

/// A C callback cannot be called without a native build: both modes end
/// the run with a diagnostic that names the extern and says to build.
#[test]
fn a_callback_needs_a_native_build() {
    let m = module(
        r#"
type Box { B = 0 { v: i64 } }
extern fn cirka_write_bytes(ptr) -> void
extern fn cb(ptr @owned) -> i64 as c(i64) -> i64 callback handler

fn handler(e: ptr @borrowed, x: i64) -> i64 {
entry:
  ret x
}

fn main() -> i64 {
entry:
  let _ = extern cirka_write_bytes("before\n")
  let b = alloc Box.B(1)
  let f = extern cb(b)
  ret f
}
"#,
    );
    for mode in MODES {
        let e = execute::<&str>(&m, mode, &[], Io::Captured(b""), u64::MAX).unwrap_err();
        assert!(e.contains("`cb`"), "{e}");
        assert!(e.contains("callbacks"), "{e}");
        assert!(e.contains("`cirka build` / `achc build`"), "{e}");
        assert!(!e.contains("memory fault"), "{e}");
    }
}

/// So does a runtime function that the interpreter does not have (the
/// event loop's sockets).
#[test]
fn a_missing_runtime_function_needs_a_native_build() {
    let m = module(
        "extern fn cirka_net_listen(ptr, i64, i64) -> i64\n\
         fn main() -> i64 {\nentry:\n  let fd = extern cirka_net_listen(\"127.0.0.1\", 0, 0)\n  \
         ret fd\n}\n",
    );
    for mode in MODES {
        let e = execute::<&str>(&m, mode, &[], Io::Captured(b""), u64::MAX).unwrap_err();
        assert!(e.contains("`cirka_net_listen`"), "{e}");
        assert!(e.contains("native build"), "{e}");
    }
}

/// `cirka_os_chdir` changes the program's working directory, not the
/// process's (the test harness, the REPL).
#[test]
fn the_working_directory_is_the_programs_own() {
    let before = std::env::current_dir().unwrap();
    let m = module(
        r#"
extern fn cirka_os_chdir(ptr) -> i64
extern fn cirka_os_getcwd() -> ptr
extern fn cirka_write_bytes(ptr) -> void

fn main() -> i64 {
entry:
  let r = extern cirka_os_chdir("/")
  let d = extern cirka_os_getcwd()
  let _ = extern cirka_write_bytes(d)
  drop d
  let n = extern cirka_os_chdir("no/such/directory")
  let e = prim sub(0, n)
  ret e
}
"#,
    );
    for mode in MODES {
        let r = execute::<&str>(&m, mode, &[], Io::Captured(b""), u64::MAX).unwrap();
        assert_eq!(r.stdout, "/");
        // ENOENT, from `/`.
        assert_eq!(r.exit_code, 2);
        assert_eq!(r.leaked, 0);
    }
    assert_eq!(std::env::current_dir().unwrap(), before);
}
