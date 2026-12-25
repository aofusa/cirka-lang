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

/// A writer that records what reaches stdout (`err` false) or stderr:
/// one event per write, so that every flush shows. With `gone`, every
/// write fails as on a pipe whose reader has gone.
struct Record {
    log: Log,
    err: bool,
    gone: bool,
}

impl std::io::Write for Record {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        if self.gone {
            return Err(std::io::ErrorKind::BrokenPipe.into());
        }
        let e = if self.err {
            Event::Err(b.to_vec())
        } else {
            Event::Out(b.to_vec())
        };
        self.log.lock().unwrap().push(e);
        Ok(b.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Streams that read `input` one chunk at a time and record into `log`,
/// none of them a terminal.
fn streams(input: &[&[u8]], log: &Log) -> Io<'static> {
    streams_with(input, log, [false; 3], false)
}

/// As [`streams`], with the terminal flags `terminal` and, with `gone`,
/// a stdout whose reader has gone.
fn streams_with(input: &[&[u8]], log: &Log, terminal: [bool; 3], gone: bool) -> Io<'static> {
    Io::Streamed(Streams {
        stdin: Box::new(Chunks {
            chunks: input.iter().map(|c| c.to_vec()).collect(),
            log: log.clone(),
        }),
        stdout: Box::new(Record {
            log: log.clone(),
            err: false,
            gone,
        }),
        stderr: Box::new(Record {
            log: log.clone(),
            err: true,
            gone: false,
        }),
        terminal,
    })
}

/// The events of a streamed run of `m` in `mode` with `input`.
fn events_of(m: &Module, mode: RunMode, input: &[&[u8]], terminal: [bool; 3]) -> Vec<Event> {
    let log = Log::default();
    let r = execute::<&str>(
        m,
        mode,
        &[],
        streams_with(input, &log, terminal, false),
        u64::MAX,
    )
    .unwrap();
    assert_eq!(r.exit_code, 0, "{mode:?}");
    std::mem::take(&mut *log.lock().unwrap())
}

/// The diagnostic of a run of `src` in both modes, which must name `what`
/// and ask for a native build.
fn needs_native_build(src: &str, what: &str) {
    let m = module(src);
    for mode in MODES {
        let e = execute::<&str>(&m, mode, &[], Io::Captured(b""), u64::MAX).unwrap_err();
        assert!(e.contains(&format!("`{what}`")), "{mode:?}: {e}");
        assert!(e.contains("`cirka build` / `achc build`"), "{mode:?}: {e}");
        assert!(!e.contains("memory fault"), "{mode:?}: {e}");
    }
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

/// A newline alone does not flush stdout: what is written before a read
/// reaches the writer as one chunk.
#[test]
fn a_newline_alone_does_not_flush() {
    let m = module(
        r#"
extern fn cirka_write_bytes(ptr) -> void
extern fn cirka_read_byte() -> i64

fn main() -> i64 {
entry:
  let _ = extern cirka_write_bytes("a\n")
  let _ = extern cirka_write_bytes("b? ")
  let c = extern cirka_read_byte()
  let _ = extern cirka_write_bytes("c")
  ret 0
}
"#,
    );
    for mode in MODES {
        assert_eq!(
            events_of(&m, mode, &[b"x"], [false; 3]),
            [
                Event::Out(b"a\nb? ".to_vec()),
                Event::Read(b"x".to_vec()),
                Event::Out(b"c".to_vec()),
            ],
            "{mode:?}"
        );
    }
}

/// `cirka_flush` writes out what is pending.
#[test]
fn cirka_flush_splits_the_output() {
    let m = module(
        r#"
extern fn cirka_write_bytes(ptr) -> void
extern fn cirka_flush() -> void

fn main() -> i64 {
entry:
  let _ = extern cirka_write_bytes("x")
  let _ = extern cirka_flush()
  let _ = extern cirka_write_bytes("y")
  ret 0
}
"#,
    );
    for mode in MODES {
        assert_eq!(
            events_of(&m, mode, &[], [false; 3]),
            [Event::Out(b"x".to_vec()), Event::Out(b"y".to_vec())],
            "{mode:?}"
        );
    }
}

/// 64 KiB pending are written out.
#[test]
fn a_full_buffer_is_written_out() {
    let m = module(
        r#"
extern fn cirka_write_bytes(ptr) -> void

fn main() -> i64 {
entry:
  jump loop(0)
loop(i: i64):
  let c = prim lt(i, 7000)
  switch c { 1 => body, default => done }
body:
  let _ = extern cirka_write_bytes("0123456789")
  let i1 = prim add(i, 1)
  jump loop(i1)
done:
  ret 0
}
"#,
    );
    for mode in MODES {
        let lens: Vec<usize> = events_of(&m, mode, &[], [false; 3])
            .iter()
            .map(|e| match e {
                Event::Out(b) => b.len(),
                _ => panic!("{e:?}"),
            })
            .collect();
        assert_eq!(lens, [65540, 4460], "{mode:?}");
    }
}

/// aCHC's handles start in line mode on a terminal (as the native
/// `cirka_std_mode`): a newline then flushes; otherwise it does not.
#[test]
fn a_terminal_is_line_buffered() {
    let m = module(
        r#"
extern fn cirka_std_put_char(i64, i64) -> i64

fn main() -> i64 {
entry:
  let _ = extern cirka_std_put_char(1, 97)
  let _ = extern cirka_std_put_char(1, 10)
  let _ = extern cirka_std_put_char(1, 98)
  ret 0
}
"#,
    );
    for mode in MODES {
        assert_eq!(
            events_of(&m, mode, &[], [true; 3]),
            [Event::Out(b"a\n".to_vec()), Event::Out(b"b".to_vec())],
            "{mode:?}"
        );
        assert_eq!(
            events_of(&m, mode, &[], [false; 3]),
            [Event::Out(b"a\nb".to_vec())],
            "{mode:?}"
        );
    }
}

/// A stdout whose reader has gone ends the program by `SIGPIPE`, as
/// natively (exit code 128 + 13).
#[test]
fn a_broken_stdout_ends_by_sigpipe() {
    let m = module(
        r#"
extern fn cirka_write_bytes(ptr) -> void
extern fn cirka_flush() -> void

fn main() -> i64 {
entry:
  let _ = extern cirka_write_bytes("a")
  let _ = extern cirka_flush()
  let _ = extern cirka_write_bytes("b")
  ret 0
}
"#,
    );
    for mode in MODES {
        let log = Log::default();
        let r = execute::<&str>(
            &m,
            mode,
            &[],
            streams_with(&[], &log, [false; 3], true),
            u64::MAX,
        )
        .unwrap();
        assert_eq!(r.exit_code, 141, "{mode:?}");
        assert!(!r.orderly);
    }
}

/// So does a write to a pipe whose reader has ended (`cirka_fd_write`);
/// what stdout buffered after its last flush is lost with the program.
#[test]
fn a_write_to_a_closed_pipe_ends_by_sigpipe() {
    let m = module(
        r#"
extern fn cirka_write_bytes(ptr) -> void
extern fn cirka_flush() -> void
extern fn cirka_os_spawn(ptr, i64) -> i64
extern fn cirka_os_result(i64) -> i64
extern fn cirka_os_wait(i64, i64) -> i64
extern fn cirka_fd_write(i64, ptr) -> i64

fn main() -> i64 {
entry:
  let _ = extern cirka_write_bytes("before\n")
  let _ = extern cirka_flush()
  let pid = extern cirka_os_spawn("true", 41)
  let fd = extern cirka_os_result(0)
  let w = extern cirka_os_wait(pid, 0)
  let _ = extern cirka_write_bytes("lost\n")
  let r = extern cirka_fd_write(fd, "x")
  let s = prim add(r, w)
  ret s
}
"#,
    );
    for mode in MODES {
        let r = execute::<&str>(&m, mode, &[], Io::Captured(b""), u64::MAX).unwrap();
        assert_eq!(
            (r.stdout.as_str(), r.exit_code),
            ("before\n", 141),
            "{mode:?}"
        );
        assert!(!r.orderly);
    }
}

/// Runs `f` on a thread of its own; a run that takes more than `secs`
/// seconds hangs.
fn within<T: Send + 'static>(secs: u64, f: impl FnOnce() -> T + Send + 'static) -> T {
    use std::sync::mpsc::RecvTimeoutError;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    match rx.recv_timeout(std::time::Duration::from_secs(secs)) {
        Ok(v) => v,
        Err(RecvTimeoutError::Timeout) => panic!("the run hangs"),
        Err(RecvTimeoutError::Disconnected) => panic!("the run failed"),
    }
}

/// What reached stdout and stderr in `events`, each joined.
fn joined(events: &[Event]) -> (Vec<u8>, Vec<u8>) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    for e in events {
        match e {
            Event::Out(b) => out.extend_from_slice(b),
            Event::Err(b) => err.extend_from_slice(b),
            Event::Read(_) => {}
        }
    }
    (out, err)
}

/// A child writes more than a pipe holds to the stderr it inherits while
/// the program reads the child's stdout to its end: natively the child
/// writes to the terminal, so neither waits for the other.
#[test]
fn a_child_does_not_stop_while_the_program_reads_its_output() {
    const SRC: &str = r#"
extern fn cirka_write_bytes(ptr) -> void
extern fn cirka_os_spawn(ptr, i64) -> i64
extern fn cirka_os_result(i64) -> i64
extern fn cirka_os_wait(i64, i64) -> i64
extern fn cirka_fd_read(i64, i64) -> ptr
extern fn cirka_fd_close(i64) -> i64

fn main() -> i64 {
entry:
  let pid = extern cirka_os_spawn("sh\0-c\0for i in $(seq 20); do head -c 8192 /dev/zero >&2; echo $i; done", 4)
  let o = extern cirka_os_result(1)
  let d = extern cirka_fd_read(o, -1)
  let _ = extern cirka_write_bytes(d)
  drop d
  let _ = extern cirka_fd_close(o)
  let w = extern cirka_os_wait(pid, 0)
  let c = extern cirka_os_result(0)
  let s = prim add(w, c)
  ret s
}
"#;
    let want: String = (1..=20).map(|i| format!("{i}\n")).collect();
    for mode in MODES {
        let (code, events) = within(60, move || {
            let log = Log::default();
            let m = module(SRC);
            let r = execute::<&str>(&m, mode, &[], streams(&[], &log), u64::MAX).unwrap();
            (r.exit_code, std::mem::take(&mut *log.lock().unwrap()))
        });
        let (out, err) = joined(&events);
        assert_eq!(code, 0, "{mode:?}");
        assert_eq!(String::from_utf8(out).unwrap(), want, "{mode:?}");
        assert_eq!(err.len(), 20 * 8192, "{mode:?}");
        assert!(err.iter().all(|&b| b == 0), "{mode:?}");
    }
}

/// An input that answers after a while, with its end.
struct Late;

impl std::io::Read for Late {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        std::thread::sleep(std::time::Duration::from_secs(10));
        Ok(0)
    }
}

/// A child writes more than a pipe holds to the stderr it inherits while
/// the program waits for its own input: the child ends meanwhile.
#[test]
fn a_child_does_not_stop_while_the_program_reads_its_input() {
    const SRC: &str = r#"
extern fn cirka_os_spawn(ptr, i64) -> i64
extern fn cirka_os_wait(i64, i64) -> i64
extern fn cirka_fd_read(i64, i64) -> ptr

fn main() -> i64 {
entry:
  let pid = extern cirka_os_spawn("sh\0-c\0head -c 200000 /dev/zero >&2", 0)
  let d = extern cirka_fd_read(0, -1)
  drop d
  let w = extern cirka_os_wait(pid, 1)
  ret w
}
"#;
    for mode in MODES {
        let (code, events) = within(60, move || {
            let log = Log::default();
            let io = Io::Streamed(Streams {
                stdin: Box::new(Late),
                stdout: Box::new(Record {
                    log: log.clone(),
                    err: false,
                    gone: false,
                }),
                stderr: Box::new(Record {
                    log: log.clone(),
                    err: true,
                    gone: false,
                }),
                terminal: [false; 3],
            });
            let r = execute::<&str>(&module(SRC), mode, &[], io, u64::MAX).unwrap();
            (r.exit_code, std::mem::take(&mut *log.lock().unwrap()))
        });
        // 1: the child was still running, stopped on a full pipe.
        assert_eq!(code, 0, "{mode:?}");
        assert_eq!(joined(&events).1.len(), 200000, "{mode:?}");
    }
}

/// What a child wrote to the stderr it inherits comes before what the
/// program writes to stderr after it, though both are read at once.
#[test]
fn a_childs_stderr_comes_before_the_programs_later_stderr() {
    let m = module(
        r#"
extern fn cirka_os_spawn(ptr, i64) -> i64
extern fn cirka_os_result(i64) -> i64
extern fn cirka_os_wait(i64, i64) -> i64
extern fn cirka_fd_read(i64, i64) -> ptr
extern fn cirka_fd_write(i64, ptr) -> i64
extern fn cirka_fd_close(i64) -> i64

fn main() -> i64 {
entry:
  let pid = extern cirka_os_spawn("sh\0-c\0echo c >&2; echo x", 4)
  let o = extern cirka_os_result(1)
  let d = extern cirka_fd_read(o, -1)
  drop d
  let _ = extern cirka_fd_close(o)
  let r = extern cirka_fd_write(2, "A\n")
  let w = extern cirka_os_wait(pid, 0)
  let s = prim add(r, w)
  ret s
}
"#,
    );
    for mode in MODES {
        let r = execute::<&str>(&m, mode, &[], Io::Captured(b""), u64::MAX).unwrap();
        assert_eq!((r.stderr.as_str(), r.exit_code), ("c\nA\n", 0), "{mode:?}");
        let log = Log::default();
        execute::<&str>(&m, mode, &[], streams(&[], &log), u64::MAX).unwrap();
        let err = joined(&log.lock().unwrap()).1;
        assert_eq!(err, b"c\nA\n", "{mode:?}");
    }
}

/// A child writes its inherited stdout itself: what it wrote is out before
/// what the program still buffers, and an end by `SIGPIPE` keeps it.
#[test]
fn a_childs_output_survives_sigpipe() {
    let m = module(
        r#"
extern fn cirka_write_bytes(ptr) -> void
extern fn cirka_os_spawn(ptr, i64) -> i64
extern fn cirka_os_result(i64) -> i64
extern fn cirka_os_wait(i64, i64) -> i64
extern fn cirka_fd_write(i64, ptr) -> i64

fn main() -> i64 {
entry:
  let _ = extern cirka_write_bytes("buffered\n")
  let a = extern cirka_os_spawn("echo\0hi", 0)
  let v = extern cirka_os_wait(a, 0)
  let b = extern cirka_os_spawn("true", 41)
  let fd = extern cirka_os_result(0)
  let w = extern cirka_os_wait(b, 0)
  let r = extern cirka_fd_write(fd, "x")
  let s = prim add(r, w)
  let t = prim add(s, v)
  ret t
}
"#,
    );
    for mode in MODES {
        let r = execute::<&str>(&m, mode, &[], Io::Captured(b""), u64::MAX).unwrap();
        assert_eq!((r.stdout.as_str(), r.exit_code), ("hi\n", 141), "{mode:?}");
        assert!(!r.orderly);
    }
}

/// A wait returns when the child ends, though a process it started still
/// holds the inherited output: all the child wrote is there.
#[test]
fn a_wait_does_not_wait_for_descendants() {
    let m = module(
        r#"
extern fn cirka_os_spawn(ptr, i64) -> i64
extern fn cirka_os_wait(i64, i64) -> i64

fn main() -> i64 {
entry:
  let pid = extern cirka_os_spawn("sh\0-c\0sleep 5 & echo hi", 0)
  let w = extern cirka_os_wait(pid, 0)
  ret w
}
"#,
    );
    for mode in MODES {
        let t = std::time::Instant::now();
        let r = execute::<&str>(&m, mode, &[], Io::Captured(b""), u64::MAX).unwrap();
        assert!(t.elapsed() < std::time::Duration::from_secs(2), "{mode:?}");
        assert_eq!((r.stdout.as_str(), r.exit_code), ("hi\n", 0), "{mode:?}");
    }
}

/// A signal that would reach the process that runs the interpreter (its
/// own id, a process group, every process), also through the 32-bit
/// `pid_t` that C sees, needs a native build.
#[test]
fn kill_never_reaches_the_host() {
    let own = i64::from(std::process::id());
    for (pid, sig) in [
        (0, 15),
        (-1, 0),
        (4294967295, 0),
        (4294967296 + own, 0),
        (own, 0),
    ] {
        needs_native_build(
            &format!(
                "extern fn cirka_os_kill(i64, i64) -> i64\n\
                 fn main() -> i64 {{\nentry:\n  let r = extern cirka_os_kill({pid}, {sig})\n  \
                 ret r\n}}\n"
            ),
            "cirka_os_kill",
        );
    }
}

/// Threads need a native build.
#[test]
fn threads_need_a_native_build() {
    needs_native_build(
        "extern fn cirka_thread_spawn(ptr) -> ptr\n\
         fn main() -> i64 {\nentry:\n  let t = extern cirka_thread_spawn(\"x\")\n  drop t\n  \
         ret 0\n}\n",
        "cirka_thread_spawn",
    );
}

/// So do a C function of no loaded library and a signature beyond 16
/// stack words.
#[test]
fn foreign_calls_beyond_the_dynamic_path_need_a_native_build() {
    needs_native_build(
        "extern fn no_such_function_xyz(i64) -> i64 as c(i64) -> i64\n\
         fn main() -> i64 {\nentry:\n  let r = extern no_such_function_xyz(1)\n  ret r\n}\n",
        "no_such_function_xyz",
    );
    let n = 23;
    let src = format!(
        "extern fn labs({}) -> i64 as c({}) -> i64\n\
         fn main() -> i64 {{\nentry:\n  let r = extern labs({})\n  ret r\n}}\n",
        vec!["i64"; n].join(", "),
        vec!["i64"; n].join(", "),
        vec!["1"; n].join(", "),
    );
    needs_native_build(&src, "labs");
}

/// After `cirka_os_chdir`, C would use the host's working directory: a C
/// call needs a native build then, and works before.
#[test]
fn c_after_chdir_needs_a_native_build() {
    let labs = "extern fn labs(i64) -> i64 as c(i64) -> i64\n";
    let m = module(&format!(
        "{labs}fn main() -> i64 {{\nentry:\n  let x = extern labs(-3)\n  ret x\n}}\n"
    ));
    for mode in MODES {
        let r = execute::<&str>(&m, mode, &[], Io::Captured(b""), u64::MAX).unwrap();
        assert_eq!(r.exit_code, 3);
    }
    if std::env::current_dir().ok().as_deref() == Some(std::path::Path::new("/")) {
        return;
    }
    needs_native_build(
        &format!(
            "{labs}extern fn cirka_os_chdir(ptr) -> i64\n\
             fn main() -> i64 {{\nentry:\n  let r = extern cirka_os_chdir(\"/\")\n  \
             let x = extern labs(-3)\n  let s = prim add(r, x)\n  ret s\n}}\n"
        ),
        "labs",
    );
}

/// The host name is the kernel's.
#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "reads /proc/sys/kernel/hostname (BUG-0169)"
)]
fn the_host_name_is_the_kernels() {
    let want = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap();
    let m = module(
        r#"
extern fn cirka_os_hostname() -> ptr
extern fn cirka_write_bytes(ptr) -> void

fn main() -> i64 {
entry:
  let h = extern cirka_os_hostname()
  let _ = extern cirka_write_bytes(h)
  drop h
  ret 0
}
"#,
    );
    for mode in MODES {
        let r = execute::<&str>(&m, mode, &[], Io::Captured(b""), u64::MAX).unwrap();
        assert_eq!(r.stdout, want.trim_end_matches('\n'), "{mode:?}");
    }
}

/// `CIRKA_STACK_SIZE` is read as the native runtime reads it, and the
/// margin that a run leaves unused fits small stacks (FEAT-0309).
#[test]
fn the_stack_size_is_read_as_the_runtime_reads_it() {
    assert_eq!(parse_size("512M"), Some(512 << 20));
    assert_eq!(parse_size("64k"), Some(64 << 10));
    assert_eq!(parse_size("2g"), Some(2 << 30));
    assert_eq!(parse_size("123"), Some(123));
    assert_eq!(parse_size("x"), None);
    assert_eq!(parse_size("+5"), None);
    assert_eq!(parse_size("M"), None);
    assert_eq!(parse_size(""), None);
    assert_eq!(stack_margin(1 << 30), 64 << 20);
    assert_eq!(stack_margin(16 << 20), 4 << 20);
}

/// Only the memory errors of a program are faults; the machine's own
/// errors are not (FEAT-0309).
#[test]
fn memory_errors_are_told_from_errors_of_the_machine() {
    assert!(is_memory_error("use after free of object #3"));
    assert!(is_memory_error("double free of object #3"));
    assert!(!is_memory_error("unknown function f"));
    assert!(!is_memory_error("reuse token size mismatch"));
}
