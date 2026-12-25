//! The operating system layer of the standard library in the interpreter
//! and the VM (FEAT-1035, 06-ir.md §2.7): directories and metadata
//! (`Std.Fs`), the working directory (`Std.Env`), the host name and child
//! processes (`Std.Process`), with the results and error codes (`-errno`,
//! `errno`, `cirka_os_result`) of `os.rs` in `cirka-runtime`.
//!
//! Only the standard library is used. Two things differ from a native
//! program, so that the process that runs the interpreter (the test
//! harness, the REPL) is not changed:
//! - the working directory is the interpreter's own (`Interp::cwd`): a
//!   relative path is taken from it, and `cirka_os_chdir` changes only it;
//! - a child cannot write to the program's standard output or error,
//!   which the interpreter keeps or streams itself: what a child (or a
//!   process it started) writes to a stream it inherits goes to a
//!   non-blocking pipe (`Collector`). A thread per pipe keeps reading it,
//!   so that it never fills while the program is blocked elsewhere, and
//!   the interpreter hands what it holds to the program's output at each
//!   `cirka_os_wait`, at the flush points and at the end of the run. A
//!   child that inherits the standard input reads nothing (`/dev/null`).

use super::{Interp, R, Val, fault};
use std::fs::File;
use std::os::fd::{AsFd, OwnedFd};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

const ESRCH: i64 = 3;
const EIO: i32 = 5;
const ECHILD: i64 = 10;
/// `EAGAIN` of the host's C library (Linux 11, macOS 35).
#[cfg(not(target_os = "macos"))]
const EAGAIN: i64 = 11;
#[cfg(target_os = "macos")]
const EAGAIN: i64 = 35;
const ENOTDIR: i64 = 20;
const EINVAL: i64 = 22;

/// The `-errno` of an I/O error.
fn neg(e: &std::io::Error) -> i64 {
    -i64::from(e.raw_os_error().unwrap_or(EIO))
}

/// How a standard stream of a child is connected: two bits per stream
/// (input, output, error) of the `flags` of `cirka_os_spawn`.
const INHERIT: i64 = 0;
const PIPE: i64 = 1;
const NULL: i64 = 2;
/// Flag: the child's error goes where its output goes.
const ERR_TO_OUT: i64 = 64;

/// A child process that the program has not waited for.
pub(super) struct Child {
    proc: std::process::Child,
}

/// A pipe that collects what a child, and the processes it starts, write
/// to the output (`err` false) or error they inherit. With `reader`, a
/// thread (`read_on`) keeps reading it into its buffer; without one (the
/// thread could not start) only the drain points read it.
pub(super) struct Collector {
    pipe: Arc<Pipe>,
    err: bool,
    reader: bool,
}

/// The read end of a collecting pipe, non-blocking, and what has been
/// read from it. It stays open while any writer may write (closing it
/// would end them with `SIGPIPE`, which natively they do not get). Every
/// read happens under the lock, so the bytes keep their order whichever
/// thread reads.
struct Pipe {
    file: File,
    held: Mutex<Held>,
    /// Its thread stops reading while the buffer holds this much
    /// (`BUF_CAP`).
    cap: usize,
}

#[derive(Default)]
struct Held {
    /// Read and not yet handed to the program.
    buf: Vec<u8>,
    /// The writers have all ended (or the pipe failed).
    ended: bool,
    /// The run is over: what is read is dropped.
    dropped: bool,
}

/// At most what one read of a collecting pipe takes before it lets the
/// lock go (a writer that never stops must not hold the other side). More
/// than a pipe can hold (`/proc/sys/fs/pipe-max-size` is 1 MiB by
/// default), so a drain reads all that was in the pipe when it began.
const READ_MAX: usize = 4 << 20;

/// How much a collecting pipe's thread keeps for the program at most:
/// beyond it, the pipe fills and its writers wait as on a full pipe until
/// the program reaches a drain point, instead of the host's memory filling
/// (natively they write to the terminal; `yes >&2` while the program
/// reads elsewhere).
const BUF_CAP: usize = 64 << 20;

impl Pipe {
    fn lock(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Reads what the pipe holds now (up to `READ_MAX`, and while the
    /// buffer holds less than `cap` unless the bytes are dropped) into
    /// `h`; marks its end. Whether it read anything.
    fn read_now(&self, h: &mut Held, cap: usize) -> bool {
        use std::io::{ErrorKind, Read};
        let mut chunk = [0u8; 16384];
        let mut total = 0;
        while !h.ended && total < READ_MAX && (h.dropped || h.buf.len() < cap) {
            match (&self.file).read(&mut chunk) {
                Ok(0) => h.ended = true,
                Ok(n) => {
                    total += n;
                    if !h.dropped {
                        h.buf.extend_from_slice(&chunk[..n]);
                    }
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => h.ended = true,
            }
        }
        total > 0
    }
}

/// The thread of a collecting pipe: reads it whenever it has data, until
/// its writers have all ended, so that a writer never blocks on it while
/// the program does something else (reads, writes or waits elsewhere).
fn read_on(p: Arc<Pipe>) {
    loop {
        let full = {
            let mut h = p.lock();
            p.read_now(&mut h, p.cap);
            if h.ended {
                return;
            }
            !h.dropped && h.buf.len() >= p.cap
        };
        if full {
            // The pipe fills meanwhile; a drain point empties the buffer.
            std::thread::sleep(std::time::Duration::from_millis(10));
            continue;
        }
        // Until there is data or no writer is left (level-triggered, so
        // nothing is missed; the limit only bounds a lost wakeup).
        if crate::ffi::wait_readable(p.file.as_fd(), 1000).is_err() {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}

/// Held while the interpreter makes the pipes of a child and starts it:
/// a child that another run starts meanwhile would get a copy of them
/// until its `exec` closes them (they are close-on-exec), and a copy of a
/// read end would keep a write to the pipe from failing with `EPIPE`.
static SPAWNING: Mutex<()> = Mutex::new(());

/// How long a wait sleeps at most between two looks at a child whose
/// output it collects.
const POLL_MAX: std::time::Duration = std::time::Duration::from_millis(20);

/// The child's end of one of its standard streams.
enum End {
    Fd(OwnedFd),
    Null,
}

impl End {
    fn stdio(self) -> std::process::Stdio {
        match self {
            End::Fd(fd) => std::process::Stdio::from(fd),
            End::Null => std::process::Stdio::null(),
        }
    }
}

/// All that `f` gives until its end (a failure ends it too).
fn read_all(mut f: File) -> Vec<u8> {
    use std::io::Read;
    let mut v = Vec::new();
    let _ = f.read_to_end(&mut v);
    v
}

/// The names in the directory `p`, each followed by a NUL.
fn list(p: &std::path::Path) -> std::io::Result<Vec<u8>> {
    use std::os::unix::ffi::OsStrExt;
    let mut names = Vec::new();
    for e in std::fs::read_dir(p)? {
        names.extend_from_slice(e?.file_name().as_bytes());
        names.push(0);
    }
    Ok(names)
}

impl Interp<'_> {
    /// The path of the program's string `v`, taken from the program's
    /// working directory when it is relative: `Err(-EINVAL)` if it
    /// contains a NUL (the runtime's `CBuf::of`).
    fn path_of(&self, v: Val) -> R<Result<PathBuf, i64>> {
        let b = self.bytes(v)?;
        if b.contains(&0) {
            return Ok(Err(-EINVAL));
        }
        Ok(Ok(self.resolve(b)))
    }

    /// The path of the program's string `v` as C sees it (up to a NUL),
    /// taken from the program's working directory when it is relative
    /// (`cirka_fs_open`, `cirka_fs_remove`).
    pub(super) fn c_path(&self, v: Val) -> R<PathBuf> {
        let b = self.bytes(v)?;
        let n = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        Ok(self.resolve(&b[..n]))
    }

    fn resolve(&self, b: &[u8]) -> PathBuf {
        use std::os::unix::ffi::OsStrExt;
        let p = std::path::Path::new(std::ffi::OsStr::from_bytes(b));
        match &self.cwd {
            // An empty path stays empty (ENOENT), as in C.
            Some(d) if !b.is_empty() && p.is_relative() => d.join(p),
            _ => p.to_path_buf(),
        }
    }

    /// `r`, with `errno` set when it is `-errno`.
    fn failed(&mut self, r: i64) -> i64 {
        if r < 0 {
            self.errno = -r;
        }
        r
    }

    /// 0, or `-errno` from `f` on the path of `v`.
    fn status(&mut self, v: Val, f: impl FnOnce(PathBuf) -> std::io::Result<()>) -> R<Val> {
        let r = match self.path_of(v)? {
            Err(e) => e,
            Ok(p) => f(p).map_or_else(|e| neg(&e), |()| 0),
        };
        Ok(Val::I(self.failed(r)))
    }

    /// A descriptor of the interpreter for `f`: the lowest free one from
    /// 3, as the kernel gives them.
    fn new_fd(&mut self, f: File) -> i64 {
        let fd = (3..).find(|n| !self.files.contains_key(n)).unwrap_or(3);
        self.files.insert(fd, f);
        fd
    }

    /// The runtime functions of `os.rs` that the interpreter has; `None`
    /// for other names.
    pub(super) fn os_extern(&mut self, name: &str, a: &[Val]) -> Option<R<Val>> {
        Some(match name {
            "cirka_os_result" => Ok(Val::I(match usize::try_from(a[0].int()) {
                Ok(i) if i < self.os_result.len() => self.os_result[i],
                _ => 0,
            })),
            "cirka_fs_list" => self.fs_list(a[0]),
            "cirka_fs_stat" => self.fs_stat(a[0], a[1].int()),
            "cirka_fs_mkdir" => {
                use std::os::unix::fs::DirBuilderExt;
                let mode = a[1].int() as u32;
                self.status(a[0], |p| std::fs::DirBuilder::new().mode(mode).create(p))
            }
            "cirka_fs_rmdir" => self.status(a[0], std::fs::remove_dir),
            "cirka_fs_rename" => self.fs_rename(a[0], a[1]),
            "cirka_os_getcwd" => self.getcwd(),
            "cirka_os_chdir" => self.chdir(a[0]),
            "cirka_os_hostname" => self.hostname(),
            "cirka_os_spawn" => self.spawn(a[0], a[1].int()),
            "cirka_os_wait" => self.wait(a[0].int(), a[1].int()),
            "cirka_os_kill" => self.kill(a[0].int(), a[1].int()),
            "cirka_os_communicate" => self.communicate(a),
            _ => return None,
        })
    }

    // ---- directories, metadata, the working directory ----

    /// `cirka_fs_list`: the names, each followed by a NUL, with `errno` 0;
    /// empty with `errno` set.
    fn fs_list(&mut self, v: Val) -> R<Val> {
        let (names, e) = match self.path_of(v)? {
            Err(e) => (Vec::new(), -e),
            Ok(p) => match list(&p) {
                Ok(n) => (n, 0),
                Err(e) => (Vec::new(), -neg(&e)),
            },
        };
        self.errno = e;
        Ok(self.bytes_from(names))
    }

    /// `cirka_fs_stat`: 0 with the size, kind, permissions and modification
    /// time as the results 0 to 3, or `-errno`.
    fn fs_stat(&mut self, v: Val, follow: i64) -> R<Val> {
        use std::os::unix::fs::MetadataExt;
        let r = match self.path_of(v)? {
            Err(e) => e,
            Ok(p) => {
                let m = if follow != 0 {
                    std::fs::metadata(&p)
                } else {
                    std::fs::symlink_metadata(&p)
                };
                match m {
                    Err(e) => neg(&e),
                    Ok(m) => {
                        let t = m.file_type();
                        let kind = if t.is_file() {
                            1
                        } else if t.is_dir() {
                            2
                        } else if t.is_symlink() {
                            3
                        } else {
                            0
                        };
                        self.os_result[..4].copy_from_slice(&[
                            m.size() as i64,
                            kind,
                            i64::from(m.mode() & 0o7777),
                            m.mtime(),
                        ]);
                        0
                    }
                }
            }
        };
        Ok(Val::I(self.failed(r)))
    }

    /// `cirka_fs_rename`: 0 or `-errno`.
    fn fs_rename(&mut self, from: Val, to: Val) -> R<Val> {
        let r = match (self.path_of(from)?, self.path_of(to)?) {
            (Ok(f), Ok(t)) => std::fs::rename(f, t).map_or_else(|e| neg(&e), |()| 0),
            (Err(e), _) | (_, Err(e)) => e,
        };
        Ok(Val::I(self.failed(r)))
    }

    /// `cirka_os_getcwd`: the program's working directory, with `errno` 0;
    /// empty with `errno` set.
    fn getcwd(&mut self) -> R<Val> {
        use std::os::unix::ffi::OsStrExt;
        let d = match &self.cwd {
            Some(d) => Ok(d.clone()),
            None => std::env::current_dir(),
        };
        let b = match d {
            Ok(d) => {
                self.errno = 0;
                d.as_os_str().as_bytes().to_vec()
            }
            Err(e) => {
                self.errno = -neg(&e);
                Vec::new()
            }
        };
        Ok(self.bytes_from(b))
    }

    /// `cirka_os_chdir`: changes the program's working directory (not the
    /// process's): 0 or `-errno`. The directory is kept as `getcwd(3)`
    /// would give it, without symbolic links. Unlike chdir(2), the search
    /// permission is not checked.
    fn chdir(&mut self, v: Val) -> R<Val> {
        let r = match self.path_of(v)? {
            Err(e) => e,
            Ok(p) => match std::fs::canonicalize(&p) {
                Err(e) => neg(&e),
                Ok(d) if !d.is_dir() => -ENOTDIR,
                Ok(d) => {
                    self.cwd = Some(d);
                    0
                }
            },
        };
        Ok(Val::I(self.failed(r)))
    }

    /// `cirka_os_hostname`: the host name (the kernel's, as
    /// gethostname(2) gives it), with `errno` 0; empty with `errno` set.
    fn hostname(&mut self) -> R<Val> {
        // Linux: the kernel's file; macOS has no /proc: `gethostname`.
        #[cfg(not(target_os = "macos"))]
        let name = std::fs::read("/proc/sys/kernel/hostname").map(|mut b| {
            if b.last() == Some(&b'\n') {
                b.pop();
            }
            b
        });
        #[cfg(target_os = "macos")]
        let name = crate::ffi::hostname();
        let b = match name {
            Ok(b) => {
                self.errno = 0;
                b
            }
            Err(e) => {
                self.errno = -neg(&e);
                Vec::new()
            }
        };
        Ok(self.bytes_from(b))
    }

    // ---- child processes ----

    /// `cirka_os_spawn`: starts the program `argv` (the program and its
    /// arguments, each ended by a NUL; looked up in `PATH`) with the
    /// streams of `flags`. The process id, or `-errno`; the program's ends
    /// of the pipes are the results 0 to 2 (-1 for a stream without one).
    /// Rust's `Command` starts the child, as `posix_spawnp` does natively,
    /// with an empty signal mask, the default action for `SIGPIPE`, this
    /// process's environment, and close-on-exec descriptors.
    fn spawn(&mut self, argv: Val, flags: i64) -> R<Val> {
        use std::os::unix::ffi::OsStrExt;
        let parts: Vec<std::ffi::OsString> = {
            let b = self.bytes(argv)?;
            let body = b.strip_suffix(&[0]).unwrap_or(b);
            if body.is_empty() {
                return Ok(Val::I(self.failed(-EINVAL)));
            }
            body.split(|&c| c == 0)
                .map(|s| std::ffi::OsStr::from_bytes(s).to_os_string())
                .collect()
        };
        // The program's ends: its pipes, and the pipes that collect what
        // the child writes to the streams it inherits.
        let mut mine: [Option<File>; 3] = [None, None, None];
        let mut collect: Vec<(File, bool)> = Vec::new();
        let spawning = SPAWNING.lock().unwrap_or_else(PoisonError::into_inner);
        let mut ends = [End::Null, End::Null, End::Null];
        for (i, end) in ends.iter_mut().enumerate() {
            let bits = (flags >> (2 * i)) & 3;
            *end = match bits {
                NULL => End::Null,
                INHERIT if i == 0 => End::Null,
                PIPE | INHERIT => {
                    let (r, w) = match std::io::pipe() {
                        Ok(p) => p,
                        Err(e) => return Ok(Val::I(self.failed(neg(&e)))),
                    };
                    // The child reads its input from the read end and
                    // writes its output to the write end.
                    let (ours, theirs) = if i == 0 {
                        (OwnedFd::from(w), OwnedFd::from(r))
                    } else {
                        (OwnedFd::from(r), OwnedFd::from(w))
                    };
                    if bits == PIPE {
                        mine[i] = Some(File::from(ours));
                    } else {
                        if let Err(e) = crate::ffi::set_nonblocking(ours.as_fd(), true) {
                            return Ok(Val::I(self.failed(neg(&e))));
                        }
                        collect.push((File::from(ours), i == 2));
                    }
                    End::Fd(theirs)
                }
                _ => return Ok(Val::I(self.failed(-EINVAL))),
            };
        }
        if flags & ERR_TO_OUT != 0 {
            ends[2] = match &ends[1] {
                End::Null => End::Null,
                End::Fd(fd) => match fd.try_clone() {
                    Ok(fd) => End::Fd(fd),
                    Err(e) => return Ok(Val::I(self.failed(neg(&e)))),
                },
            };
        }
        let [e0, e1, e2] = ends;
        let mut cmd = std::process::Command::new(&parts[0]);
        cmd.args(&parts[1..])
            .stdin(e0.stdio())
            .stdout(e1.stdio())
            .stderr(e2.stdio());
        if let Some(d) = &self.cwd {
            cmd.current_dir(d);
        }
        let started = cmd.spawn();
        // Closes the child's ends here.
        drop(cmd);
        drop(spawning);
        let proc = match started {
            Ok(p) => p,
            Err(e) => return Ok(Val::I(self.failed(neg(&e)))),
        };
        let pid = i64::from(proc.id());
        self.children.insert(pid, Child { proc });
        for (file, err) in collect {
            let pipe = Arc::new(Pipe {
                file,
                held: Mutex::default(),
                cap: BUF_CAP,
            });
            let p = pipe.clone();
            let reader = std::thread::Builder::new()
                .name("cirka-collect".into())
                .stack_size(256 << 10)
                .spawn(move || read_on(p))
                .is_ok();
            self.collectors.push(Collector { pipe, err, reader });
        }
        for (i, f) in mine.into_iter().enumerate() {
            let fd = match f {
                Some(f) => self.new_fd(f),
                None => -1,
            };
            self.os_result[i] = fd;
        }
        Ok(Val::I(pid))
    }

    /// `cirka_os_wait`: waits for the child `pid` to end (with `nohang`,
    /// only looks): 0 when it ended (its exit code, or -1 after a signal,
    /// and the signal are the results 0 and 1), 1 if it is still running,
    /// or `-errno` (`-ECHILD` for no child of the program). The collecting
    /// pipes are read meanwhile (a child must not stop on a full pipe) and
    /// once more after the child ended: all it wrote is then in them. What
    /// a process it started writes later is read at a later point; the
    /// wait does not wait for it (natively `waitpid` returns at once).
    fn wait(&mut self, pid: i64, nohang: i64) -> R<Val> {
        use std::os::unix::process::ExitStatusExt;
        let mut pause = std::time::Duration::from_millis(1);
        let st = loop {
            // While the children write, their output is read at once.
            let read = self.drain_collectors();
            let polling = !self.collectors.is_empty();
            let r = match self.children.get_mut(&pid) {
                None => return Ok(Val::I(self.failed(-ECHILD))),
                Some(c) if nohang != 0 || polling => c.proc.try_wait(),
                Some(c) => c.proc.wait().map(Some),
            };
            match r {
                Err(e) => return Ok(Val::I(self.failed(neg(&e)))),
                Ok(Some(s)) => break s,
                Ok(None) if nohang != 0 => return Ok(Val::I(1)),
                Ok(None) if read => pause = std::time::Duration::from_millis(1),
                Ok(None) => {
                    std::thread::sleep(pause);
                    pause = (pause * 2).min(POLL_MAX);
                }
            }
        };
        self.children.remove(&pid);
        self.drain_collectors();
        match st.signal() {
            Some(sig) => {
                self.os_result[0] = -1;
                self.os_result[1] = i64::from(sig);
            }
            None => {
                self.os_result[0] = i64::from(st.code().unwrap_or(0));
                self.os_result[1] = 0;
            }
        }
        Ok(Val::I(0))
    }

    /// Reads what the collecting pipes hold now into the program's output
    /// and error (`collected`); a pipe whose writers have all ended is
    /// closed. Whether it read anything.
    ///
    /// The pipe is read here too, under the lock its thread reads under:
    /// after a child ended, all it wrote is then handed over, whether its
    /// thread has read it yet or not (no wait for the pipe's end, which a
    /// process the child started may hold).
    pub(super) fn drain_collectors(&mut self) -> bool {
        let mut any = false;
        let mut i = 0;
        while i < self.collectors.len() {
            let c = &self.collectors[i];
            let err = c.err;
            let (got, ended) = {
                let mut h = c.pipe.lock();
                // The buffer first: the pipe is read past a full one.
                let mut got = std::mem::take(&mut h.buf);
                c.pipe.read_now(&mut h, usize::MAX);
                got.append(&mut h.buf);
                (got, h.ended)
            };
            if !got.is_empty() {
                any = true;
                self.collected(&got, err);
            }
            if ended {
                self.collectors.remove(i);
            } else {
                i += 1;
            }
        }
        any
    }

    /// Puts the bytes `got` that a child wrote to its inherited stdout (or
    /// stderr, `err`) where the native output has them. The child writes to
    /// the descriptor itself, so they come before what the program still
    /// buffers: a streamed run writes them out at once, and a captured one
    /// puts them at the flush mark, so that a later end by `SIGPIPE` keeps
    /// them. Likewise stderr goes before what the program wrote to it
    /// since the last runtime call (`err_seen`), and is no write of the
    /// program's to stderr (which would flush stdout).
    fn collected(&mut self, got: &[u8], err: bool) {
        use std::io::Write;
        match self.io.as_mut() {
            Some(io) => {
                let w = if err { &mut io.stderr } else { &mut io.stdout };
                // A reader that is gone ends the child natively, not the
                // program.
                let _ = w.write_all(got).and_then(|()| w.flush());
            }
            None if err => {
                let at = self.err_seen.min(self.err.len());
                let rest = self.err.split_off(at);
                self.err.extend_from_slice(got);
                self.err.extend_from_slice(&rest);
                self.err_seen = at + got.len();
            }
            None => {
                let at = self.out_mark.min(self.out.len());
                let rest = self.out.split_off(at);
                self.out.extend_from_slice(got);
                self.out.extend_from_slice(&rest);
                self.out_mark = at + got.len();
            }
        }
    }

    /// At the end of the run: reads the collecting pipes, reaps the
    /// children that ended, and hands the children that still run and the
    /// pipes that processes may still write to a detached thread, so that
    /// a long-lived host (the REPL, the test harness) keeps no zombie and
    /// no writer gets `SIGPIPE`. What they write after the run is dropped.
    pub(super) fn finish_children(&mut self) {
        self.drain_collectors();
        let mut running = Vec::new();
        for (_, mut c) in std::mem::take(&mut self.children) {
            if !matches!(c.proc.try_wait(), Ok(Some(_))) {
                running.push(c.proc);
            }
        }
        self.drain_collectors();
        let mut pipes = Vec::new();
        for c in std::mem::take(&mut self.collectors) {
            let mut h = c.pipe.lock();
            h.dropped = true;
            h.buf = Vec::new();
            drop(h);
            // A pipe with a thread is read by it to its end.
            if !c.reader {
                pipes.push(c.pipe);
            }
        }
        if running.is_empty() && pipes.is_empty() {
            return;
        }
        // If the thread cannot start, the children stay unreaped.
        let _ = std::thread::Builder::new()
            .name("cirka-reaper".into())
            .spawn(move || reap(running, pipes));
    }
    /// `cirka_os_kill`: sends the signal `sig` to the process `pid`: 0 or
    /// `-errno`. A signal to the process that runs the interpreter, or to
    /// a group of processes, would reach the test harness or the REPL as
    /// well: it needs a native build.
    fn kill(&mut self, pid: i64, sig: i64) -> R<Val> {
        // C's `pid_t` is 32 bits: the native runtime passes `pid as c_int`,
        // so the guard looks at what `kill` would see. On Linux a thread
        // id of this process names the whole process too (macOS thread ids
        // are not process ids, and it has no /proc).
        let p = pid as i32;
        if p <= 0
            || i64::from(p) == i64::from(std::process::id())
            || (cfg!(target_os = "linux")
                && std::path::Path::new(&format!("/proc/self/task/{p}")).exists())
        {
            return Err(self.unsupported(
                "cirka_os_kill",
                "a signal to this process or to a process group would reach the process \
                 that runs the interpreter",
            ));
        }
        let sig_ty =
            cirka_core::CSig::scalars(&[crate::CTy::I32, crate::CTy::I32], crate::CTy::I32);
        let r = crate::ffi::call(
            "kill",
            cirka_core::CTypes(&[]),
            &sig_ty,
            &[crate::ffi::Arg::I(i64::from(p)), crate::ffi::Arg::I(sig)],
        );
        let r = match r {
            Ok(crate::ffi::Ret::I(0)) => 0,
            Ok(_) => match crate::ffi::errno() {
                0 => -ESRCH,
                e => -e,
            },
            Err(e) => return fault(e),
        };
        Ok(Val::I(self.failed(r)))
    }

    /// `cirka_os_communicate(inp, out, err, input)`: writes `input` to the
    /// descriptor `inp` (then closes it) while reading `out` and `err` to
    /// their ends (-1 for a stream that is not used), without waiting on
    /// one pipe while the child waits on another; closes them. What `out`
    /// gave followed by what `err` gave, the length of the first part as
    /// result 0. A child that stops reading its input does not end the
    /// program: the rest of the input is dropped (natively the call blocks
    /// `SIGPIPE`; here the write fails with `EPIPE`, which is ignored).
    /// `errno` is `EAGAIN` if a thread for a stream could not start.
    fn communicate(&mut self, a: &[Val]) -> R<Val> {
        use std::io::Write;
        let input = self.bytes(a[3])?.clone();
        let mut take = |v: Val| match v.int() {
            fd if fd >= 0 => self.files.remove(&fd),
            _ => None,
        };
        let (inp, out, err) = (take(a[0]), take(a[1]), take(a[2]));
        let (o, e, failed) = std::thread::scope(|s| {
            let thread = || std::thread::Builder::new().name("cirka-communicate".into());
            let hw = inp.map(|mut f| {
                thread().spawn_scoped(s, move || {
                    let _ = f.write_all(&input);
                })
            });
            let ho = out.map(|f| thread().spawn_scoped(s, move || read_all(f)));
            let he = err.map(|f| thread().spawn_scoped(s, move || read_all(f)));
            let mut failed = false;
            let o = match ho {
                Some(Ok(h)) => h.join().unwrap_or_default(),
                Some(Err(_)) => {
                    failed = true;
                    Vec::new()
                }
                None => Vec::new(),
            };
            let e = match he {
                Some(Ok(h)) => h.join().unwrap_or_default(),
                Some(Err(_)) => {
                    failed = true;
                    Vec::new()
                }
                None => Vec::new(),
            };
            match hw {
                Some(Ok(h)) => {
                    let _ = h.join();
                }
                Some(Err(_)) => failed = true,
                None => {}
            }
            (o, e, failed)
        });
        self.os_result[0] = o.len() as i64;
        self.errno = if failed { EAGAIN } else { 0 };
        let mut all = o;
        all.extend_from_slice(&e);
        Ok(self.bytes_from(all))
    }
}

/// The reaper of a finished run: reaps `running` and reads `pipes` (the
/// collecting pipes that have no thread of their own; a writer must not
/// stop on a full one) all together until each child ended and each pipe
/// lost its writers. What it reads is dropped.
fn reap(mut running: Vec<std::process::Child>, mut pipes: Vec<Arc<Pipe>>) {
    let mut pause = std::time::Duration::from_millis(1);
    // All the pipes are read together until each ends: a writer that one
    // holds blocks no other.
    while !running.is_empty() || !pipes.is_empty() {
        let mut read = false;
        pipes.retain(|p| {
            let mut h = p.lock();
            read |= p.read_now(&mut h, usize::MAX);
            !h.ended
        });
        running.retain_mut(|p| !matches!(p.try_wait(), Ok(Some(_)) | Err(_)));
        if read {
            pause = std::time::Duration::from_millis(1);
        } else {
            std::thread::sleep(pause);
            pause = (pause * 2).min(std::time::Duration::from_secs(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// Writes to `w` until `pipe`'s buffer holds `cap` and the writer has
    /// waited for 300 ms in a row (or `limit` is written, or 20 s pass):
    /// how much it wrote.
    fn fill(w: &mut impl std::io::Write, pipe: &Pipe, cap: usize, limit: usize) -> usize {
        let chunk = [b'y'; 4096];
        let (start, mut since) = (Instant::now(), Instant::now());
        let mut total = 0;
        while total < limit && start.elapsed() < Duration::from_secs(20) {
            match w.write(&chunk) {
                Ok(n) => {
                    total += n;
                    since = Instant::now();
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    if since.elapsed() >= Duration::from_millis(300) && pipe.lock().buf.len() >= cap
                    {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(e) => panic!("{e}"),
            }
        }
        total
    }

    /// A collecting pipe's thread stops reading at the cap, so that the
    /// writer waits as on a full pipe, and reads on once the buffer is
    /// taken.
    #[test]
    fn a_full_buffer_stops_the_reading() {
        const CAP: usize = 100_000;
        const LIMIT: usize = 8 << 20;
        let (r, mut w) = std::io::pipe().unwrap();
        crate::ffi::set_nonblocking(r.as_fd(), true).unwrap();
        crate::ffi::set_nonblocking(w.as_fd(), true).unwrap();
        let pipe = Arc::new(Pipe {
            file: File::from(OwnedFd::from(r)),
            held: Mutex::default(),
            cap: CAP,
        });
        let p = pipe.clone();
        std::thread::spawn(move || read_on(p));
        // The buffer and what the pipe holds, not all that is written.
        let first = fill(&mut w, &pipe, CAP, LIMIT);
        assert!((CAP..LIMIT).contains(&first), "{first}");
        let held = std::mem::take(&mut pipe.lock().buf);
        assert!((CAP..CAP + 16384).contains(&held.len()), "{}", held.len());
        assert!(first >= held.len(), "{first}");
        let again = fill(&mut w, &pipe, CAP, LIMIT);
        assert!((1..LIMIT).contains(&again), "{again}");
        // The thread ends at the pipe's end.
        pipe.lock().dropped = true;
        drop(w);
    }
}
