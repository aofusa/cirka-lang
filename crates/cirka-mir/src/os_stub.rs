//! The operating system layer of the interpreter where it has no
//! implementation (Windows, FEAT-0054): the directory, working directory,
//! host name and child process functions of `os.rs` end the program with a
//! message that says so, and the child bookkeeping is empty. Everything
//! else the interpreter does (output, input, files by descriptor,
//! arithmetic, data, strings) is portable and does not come here.

use super::{Interp, R, Val, fault};
use std::path::PathBuf;

/// There are no child processes here.
#[allow(dead_code)]
pub(super) struct Child;

/// There are no pipes that collect a child's output here.
#[allow(dead_code)]
pub(super) struct Collector;

const UNSUPPORTED: &str = "is not supported by the interpreter on this platform yet";

impl Interp<'_> {
    /// The path of the program's string `v` as C sees it (up to a NUL)
    /// (`cirka_fs_open`, `cirka_fs_remove`). The program's working
    /// directory is the process's here: `cirka_os_chdir` is not supported.
    pub(super) fn c_path(&self, v: Val) -> R<PathBuf> {
        let b = self.bytes(v)?;
        let n = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        Ok(PathBuf::from(String::from_utf8_lossy(&b[..n]).into_owned()))
    }

    /// The runtime functions of `os.rs` that the interpreter has: none on
    /// this platform; the names it would have are errors that say so, the
    /// others are `None`.
    pub(super) fn os_extern(&mut self, name: &str, _a: &[Val]) -> Option<R<Val>> {
        match name {
            "cirka_os_result"
            | "cirka_fs_list"
            | "cirka_fs_stat"
            | "cirka_fs_mkdir"
            | "cirka_fs_rmdir"
            | "cirka_fs_rename"
            | "cirka_os_getcwd"
            | "cirka_os_chdir"
            | "cirka_os_hostname"
            | "cirka_os_spawn"
            | "cirka_os_wait"
            | "cirka_os_kill"
            | "cirka_os_communicate" => Some(fault(format!("`{name}` {UNSUPPORTED}"))),
            _ => None,
        }
    }

    /// There is no collected output to hand to the program.
    pub(super) fn drain_collectors(&mut self) -> bool {
        false
    }

    /// There are no children to finish.
    pub(super) fn finish_children(&mut self) {}
}
