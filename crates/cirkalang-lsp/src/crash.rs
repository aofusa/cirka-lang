//! The crash marker (docs/design/cirkalang/lsp.md §6).
//!
//! A panic in the front end ends the process (the profiles abort on a
//! panic), and so does a stack overflow. The client starts the server
//! again and sends the same text, which would end it again, until the
//! client gives up. So before each analysis the server writes the URI and
//! a hash of the text to a marker file named by its pid, and removes it
//! after. A server that starts finds the markers of servers that are no
//! longer running: it does not analyze those texts again until they
//! change.
//!
//! The directory is private to the user (`$XDG_RUNTIME_DIR`, else the
//! cache directory; never a shared directory such as `/tmp`), made with
//! mode 0700, and a marker is written to a new file renamed over the old
//! one, so that a symbolic link planted there is never followed.

use std::io::Write as _;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// The start of the name of a marker file; the pid of its server follows.
pub const PREFIX: &str = "analysis-in-progress-";

/// The 64-bit FNV-1a hash of `text`: the same in every process and
/// version of the server.
pub fn hash(text: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// The directory of the markers of the workspace `root`:
/// `$XDG_RUNTIME_DIR/cirka-lsp/<hash of root>`, else
/// `$XDG_CACHE_HOME/cirka-lsp/<hash>`, else `$HOME/.cache/cirka-lsp/<hash>`
/// (on Windows also `%LOCALAPPDATA%\cirka-lsp\<hash>`, last).
/// `var` reads an environment variable; a variable that is empty or not
/// an absolute path counts as unset (the XDG rule). `None` when none is
/// set: the server then runs without a marker.
pub fn state_dir(var: &dyn Fn(&str) -> Option<String>, root: &Path) -> Option<PathBuf> {
    let abs = |k: &str| var(k).map(PathBuf::from).filter(|p| p.is_absolute());
    let base = abs("XDG_RUNTIME_DIR")
        .or_else(|| abs("XDG_CACHE_HOME"))
        .or_else(|| abs("HOME").map(|h| h.join(".cache")))
        .or_else(|| {
            if cfg!(windows) {
                abs("LOCALAPPDATA")
            } else {
                None
            }
        })?;
    let key = hash(&root.display().to_string());
    Some(base.join("cirka-lsp").join(format!("{key:016x}")))
}

/// Makes the directory `dir` (and its missing parents) with mode 0700,
/// and checks that it is a directory, not a symbolic link, that no other
/// user may write or read. False when it cannot be used: no marker then.
pub fn prepare(dir: &Path) -> bool {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    b.mode(0o700);
    let _ = b.create(dir);
    match std::fs::symlink_metadata(dir) {
        // Windows has no mode bits: the directory is under the user's
        // profile (`%LOCALAPPDATA%`), which other users cannot read.
        #[cfg(unix)]
        Ok(m) => m.file_type().is_dir() && m.permissions().mode() & 0o077 == 0,
        #[cfg(not(unix))]
        Ok(m) => m.file_type().is_dir(),
        Err(_) => false,
    }
}

/// Whether the process `pid` is running.
#[cfg(target_os = "linux")]
pub fn alive(pid: u32) -> bool {
    Path::new("/proc").join(pid.to_string()).exists()
}

/// Whether the process `pid` is running: `kill -0` (no `/proc` here).
#[cfg(all(unix, not(target_os = "linux")))]
pub fn alive(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Whether the process `pid` is running: `tasklist` lists it (its CSV
/// output quotes the pid; with no such process it prints an `INFO:` line).
#[cfg(windows)]
pub fn alive(pid: u32) -> bool {
    std::process::Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(&format!("\"{pid}\"")))
}

/// A document and its text, by hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marker {
    pub uri: String,
    pub hash: u64,
}

impl Marker {
    pub fn new(uri: &str, text: &str) -> Marker {
        Marker {
            uri: uri.to_string(),
            hash: hash(text),
        }
    }

    fn path(dir: &Path, pid: u32) -> PathBuf {
        dir.join(format!("{PREFIX}{pid}"))
    }

    /// Records that the server `pid` starts the analysis of this text, in
    /// the directory `dir` ([`prepare`]d). A new file is written and
    /// renamed over the marker, so that a symbolic link there is replaced,
    /// not followed. A marker that cannot be written is no marker: the
    /// analysis goes on.
    pub fn write(&self, dir: &Path, pid: u32) {
        let tmp = dir.join(format!(".{PREFIX}{pid}.new"));
        let _ = std::fs::remove_file(&tmp);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        let written = options
            .open(&tmp)
            .and_then(|mut f| write!(f, "{:016x}\n{}", self.hash, self.uri));
        if written.is_err() || std::fs::rename(&tmp, Self::path(dir, pid)).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }

    /// Records that the analysis of the server `pid` ended.
    pub fn clear(dir: &Path, pid: u32) {
        let _ = std::fs::remove_file(Self::path(dir, pid));
    }

    /// The markers left in `dir` by servers that stopped during an
    /// analysis: those whose pid is not `alive` (or is `own`, a pid used
    /// again), each removed after it is read. A marker of a running server
    /// is left alone.
    pub fn take_left(dir: &Path, own: u32, alive: &dyn Fn(u32) -> bool) -> Vec<Marker> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for e in entries.flatten() {
            let name = e.file_name();
            let Some(pid) = name
                .to_str()
                .and_then(|n| n.strip_prefix(PREFIX))
                .and_then(|p| p.parse::<u32>().ok())
            else {
                continue;
            };
            if pid != own && alive(pid) {
                continue;
            }
            let path = Self::path(dir, pid);
            // Only a regular file: a link is removed, never read.
            let regular = std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file());
            let text = if regular {
                std::fs::read_to_string(&path).ok()
            } else {
                None
            };
            let _ = std::fs::remove_file(&path);
            if let Some(m) = text.as_deref().and_then(Marker::parse) {
                out.push(m);
            }
        }
        out
    }

    fn parse(text: &str) -> Option<Marker> {
        let (h, uri) = text.split_once('\n')?;
        Some(Marker {
            uri: uri.to_string(),
            hash: u64::from_str_radix(h, 16).ok()?,
        })
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// A path for a test directory that does not exist yet.
    fn fresh(case: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cirka-lsp-{case}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn markers_of_stopped_servers_are_read_back_once() {
        let dir = fresh("marker");
        assert!(prepare(&dir));
        assert!(Marker::take_left(&dir, 1, &|_| false).is_empty());
        let a = Marker::new("file:///a/b.cirka", "text");
        let b = Marker::new("file:///a/c.cirka", "other");
        // 1 has stopped; 2 is still running.
        a.write(&dir, 1);
        b.write(&dir, 2);
        let alive_2 = |p: u32| p == 2;
        assert_eq!(
            Marker::take_left(&dir, 9, &alive_2),
            std::slice::from_ref(&a)
        );
        assert!(!dir.join(format!("{PREFIX}1")).exists());
        assert!(dir.join(format!("{PREFIX}2")).exists());
        assert!(Marker::take_left(&dir, 9, &alive_2).is_empty());
        // The pid of this server is that of a stopped one.
        assert_eq!(Marker::take_left(&dir, 2, &alive_2), [b]);
        a.write(&dir, 3);
        Marker::clear(&dir, 3);
        assert!(Marker::take_left(&dir, 9, &|_| false).is_empty());
        std::fs::write(dir.join(format!("{PREFIX}4")), "not a marker").unwrap();
        assert!(Marker::take_left(&dir, 9, &|_| false).is_empty());
        assert!(!dir.join(format!("{PREFIX}4")).exists());
        assert!(alive(std::process::id()));
        assert!(!alive(u32::MAX));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A symbolic link planted where the marker goes is replaced, and the
    /// file it points to is not written.
    #[test]
    fn a_link_at_the_marker_is_not_followed() {
        let dir = fresh("link");
        assert!(prepare(&dir));
        let target = dir.join("target");
        std::fs::write(&target, "keep").unwrap();
        let marker = dir.join(format!("{PREFIX}5"));
        std::os::unix::fs::symlink(&target, &marker).unwrap();
        Marker::new("file:///x", "t").write(&dir, 5);
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "keep");
        assert!(
            std::fs::symlink_metadata(&marker)
                .unwrap()
                .file_type()
                .is_file()
        );
        // A link left as a marker is removed, not read.
        std::fs::remove_file(&marker).unwrap();
        std::os::unix::fs::symlink(&target, &marker).unwrap();
        assert!(Marker::take_left(&dir, 9, &|_| false).is_empty());
        assert!(std::fs::symlink_metadata(&marker).is_err());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "keep");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_directory_others_may_use_is_refused() {
        let dir = fresh("perm");
        assert!(prepare(&dir.join("a/b")));
        let m = std::fs::metadata(dir.join("a")).unwrap();
        assert_eq!(m.permissions().mode() & 0o777, 0o700);
        std::fs::create_dir_all(dir.join("open")).unwrap();
        std::fs::set_permissions(dir.join("open"), std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(!prepare(&dir.join("open")));
        std::os::unix::fs::symlink(dir.join("a"), dir.join("link")).unwrap();
        assert!(!prepare(&dir.join("link")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_directory_follows_the_environment() {
        let root = Path::new("/w");
        let key = format!("{:016x}", hash("/w"));
        let dir = |vars: &[(&str, &str)]| {
            let env: HashMap<String, String> = vars
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            state_dir(&|k| env.get(k).cloned(), root)
        };
        let all = [
            ("XDG_RUNTIME_DIR", "/run/user/1000"),
            ("XDG_CACHE_HOME", "/c"),
            ("HOME", "/h"),
        ];
        assert_eq!(
            dir(&all),
            Some(Path::new("/run/user/1000/cirka-lsp").join(&key))
        );
        assert_eq!(dir(&all[1..]), Some(Path::new("/c/cirka-lsp").join(&key)));
        assert_eq!(
            dir(&all[2..]),
            Some(Path::new("/h/.cache/cirka-lsp").join(&key))
        );
        // Empty or relative values are unset.
        assert_eq!(
            dir(&[
                ("XDG_RUNTIME_DIR", ""),
                ("XDG_CACHE_HOME", "rel"),
                ("HOME", "/h")
            ]),
            Some(Path::new("/h/.cache/cirka-lsp").join(&key))
        );
        assert_eq!(dir(&[]), None);
        assert_eq!(dir(&[("TMPDIR", "/tmp")]), None);
    }

    #[test]
    fn the_hash_is_fixed() {
        assert_eq!(hash(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(hash("a"), 0xaf63_dc4c_8601_ec8c);
        assert_ne!(hash("ab"), hash("ba"));
    }
}
