//! Exact-case lookup of module files (BUG-0179).
//!
//! Both front ends map a module name to a file under their search roots
//! (`Data.List` → `Data/List.hs`, `Linalg` → `Linalg.cirka`). On a
//! case-insensitive file system (the defaults of macOS and Windows), a
//! plain `is_file` or `read_to_string` of `Prelude.hs` also finds
//! `prelude.hs`, so a program next to a file of that name shadows the
//! library. A module file matches only when every component of its path
//! below the search root has exactly the requested name, byte for byte, as
//! listed by `read_dir` of its parent: the same on every file system.
//!
//! The listings are cached for the life of an [`ExactCase`], one
//! compilation. The file-system calls go through [`FileSystem`], so that
//! the tests can simulate a case-insensitive file system on Linux
//! ([`FoldCaseFs`]).
//!
//! Two limits. A directory that can be entered but not listed (execute
//! permission without read permission) cannot be checked: its entries are
//! found by name, as before, and the case is not verified there. Names
//! are compared byte for byte, so a non-ASCII module name must be written
//! in the Unicode normalization form of its file name (BUG-0189).

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};

/// The file-system calls of the lookup.
pub trait FileSystem {
    /// Whether `path` names a regular file (following symbolic links).
    fn is_file(&self, path: &Path) -> bool;
    /// The names of the entries of directory `dir`; an error when it
    /// cannot be listed (`PermissionDenied` when it can be entered but not
    /// read).
    fn list_dir(&self, dir: &Path) -> std::io::Result<Vec<OsString>>;
}

/// The real file system.
#[derive(Clone, Copy, Debug, Default)]
pub struct RealFs;

impl FileSystem for RealFs {
    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn list_dir(&self, dir: &Path) -> std::io::Result<Vec<OsString>> {
        let rd = std::fs::read_dir(dir)?;
        Ok(rd.filter_map(Result::ok).map(|e| e.file_name()).collect())
    }
}

/// The real file system as a case-insensitive one would answer (ASCII
/// case folding, like the defaults of APFS and NTFS for these names): a
/// path names whatever entry matches each of its components ignoring case.
/// For the tests of the lookups on Linux.
#[derive(Clone, Copy, Debug, Default)]
pub struct FoldCaseFs;

impl FoldCaseFs {
    /// The existing path that `path` names ignoring case.
    fn fold(path: &Path) -> Option<PathBuf> {
        let mut cur = PathBuf::new();
        for c in path.components() {
            let Component::Normal(name) = c else {
                cur.push(c.as_os_str());
                continue;
            };
            let exact = cur.join(name);
            if std::fs::symlink_metadata(&exact).is_ok() {
                cur = exact;
                continue;
            }
            let want = name.to_str()?;
            let dir = if cur.as_os_str().is_empty() {
                Path::new(".")
            } else {
                cur.as_path()
            };
            let hit = std::fs::read_dir(dir)
                .ok()?
                .filter_map(Result::ok)
                .map(|e| e.file_name())
                .find(|n| n.to_str().is_some_and(|n| n.eq_ignore_ascii_case(want)))?;
            cur.push(hit);
        }
        Some(cur)
    }
}

impl FileSystem for FoldCaseFs {
    fn is_file(&self, path: &Path) -> bool {
        Self::fold(path).is_some_and(|p| p.is_file())
    }

    fn list_dir(&self, dir: &Path) -> std::io::Result<Vec<OsString>> {
        match Self::fold(dir) {
            Some(d) => RealFs.list_dir(&d),
            None => Err(std::io::ErrorKind::NotFound.into()),
        }
    }
}

/// What listing a directory gave.
#[derive(Debug)]
enum Listing {
    /// The names of its entries.
    Names(HashSet<OsString>),
    /// It cannot be listed but may be entered: names are not checked.
    Unlisted,
    /// It cannot be read at all (absent, not a directory, ...).
    Missing,
}

/// Exact-case lookups under search roots, with the directory listings
/// cached (one per compilation).
#[derive(Debug, Default)]
pub struct ExactCase<F = RealFs> {
    fs: F,
    listings: HashMap<PathBuf, Listing>,
}

impl ExactCase<RealFs> {
    /// Lookups on the real file system.
    pub fn new() -> ExactCase<RealFs> {
        ExactCase::with_fs(RealFs)
    }
}

impl<F: FileSystem> ExactCase<F> {
    /// Lookups on `fs`.
    pub fn with_fs(fs: F) -> ExactCase<F> {
        ExactCase {
            fs,
            listings: HashMap::new(),
        }
    }

    /// `root` joined with the components `rel`, when it is a file and
    /// each component is listed with exactly its name in its parent
    /// directory. The root itself is not checked: it is given, not looked
    /// up.
    pub fn find<S: AsRef<str>>(&mut self, root: &Path, rel: &[S]) -> Option<PathBuf> {
        if rel.is_empty() {
            return None;
        }
        let mut path = root.to_path_buf();
        for name in rel {
            let name = name.as_ref();
            if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\']) {
                return None;
            }
            if !self.listed(&path, name) {
                return None;
            }
            path.push(name);
        }
        self.fs.is_file(&path).then_some(path)
    }

    /// Whether directory `dir` (the current one when empty) has an entry
    /// named exactly `name`. A directory that cannot be listed because of
    /// its permissions is not checked: the entry may exist, and the open
    /// of the whole path decides.
    fn listed(&mut self, dir: &Path, name: &str) -> bool {
        let fs = &self.fs;
        let listed = if dir.as_os_str().is_empty() {
            Path::new(".")
        } else {
            dir
        };
        let listing =
            self.listings
                .entry(dir.to_path_buf())
                .or_insert_with(|| match fs.list_dir(listed) {
                    Ok(names) => Listing::Names(names.into_iter().collect()),
                    Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => Listing::Unlisted,
                    Err(_) => Listing::Missing,
                });
        match listing {
            Listing::Names(names) => names.contains(OsStr::new(name)),
            Listing::Unlisted => true,
            Listing::Missing => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A fresh directory with the files `files` (relative paths).
    fn tree(files: &[&str]) -> PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "cirka-exact-case-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        for f in files {
            let p = dir.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "").unwrap();
        }
        dir
    }

    #[test]
    fn fold_case_fs_answers_like_a_case_insensitive_one() {
        let d = tree(&["prelude.hs", "data/list.hs"]);
        assert!(FoldCaseFs.is_file(&d.join("Prelude.hs")));
        assert!(FoldCaseFs.is_file(&d.join("Data/List.hs")));
        assert!(!FoldCaseFs.is_file(&d.join("Data")));
        let names = FoldCaseFs.list_dir(&d.join("DATA")).unwrap();
        assert_eq!(names, vec![OsString::from("list.hs")]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn only_the_exact_case_matches() {
        let d = tree(&["prelude.hs", "data/list.hs", "Exact/Name.hs"]);
        let mut ec = ExactCase::with_fs(FoldCaseFs);
        assert_eq!(ec.find(&d, &["Prelude.hs"]), None);
        assert_eq!(ec.find(&d, &["Data", "List.hs"]), None);
        assert_eq!(ec.find(&d, &["data", "List.hs"]), None);
        assert_eq!(ec.find(&d, &["prelude.hs"]), Some(d.join("prelude.hs")));
        assert_eq!(
            ec.find(&d, &["Exact", "Name.hs"]),
            Some(d.join("Exact/Name.hs"))
        );
        assert_eq!(ec.find(&d, &["Exact"]), None, "a directory is no file");
        assert_eq!(ec.find(&d, &["..", "x"]), None);
        assert_eq!(ec.find::<&str>(&d, &[]), None);
        let mut real = ExactCase::new();
        assert_eq!(real.find(&d, &["Prelude.hs"]), None);
        assert_eq!(real.find(&d, &["prelude.hs"]), Some(d.join("prelude.hs")));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Counts the listings, to show that they are cached.
    struct Counting<'a>(&'a Cell<u32>);

    impl FileSystem for Counting<'_> {
        fn is_file(&self, path: &Path) -> bool {
            RealFs.is_file(path)
        }

        fn list_dir(&self, dir: &Path) -> std::io::Result<Vec<OsString>> {
            self.0.set(self.0.get() + 1);
            RealFs.list_dir(dir)
        }
    }

    #[test]
    fn listings_are_cached() {
        let d = tree(&["A.hs", "B.hs"]);
        let n = Cell::new(0);
        let mut ec = ExactCase::with_fs(Counting(&n));
        assert!(ec.find(&d, &["A.hs"]).is_some());
        assert!(ec.find(&d, &["B.hs"]).is_some());
        assert!(ec.find(&d, &["C.hs"]).is_none());
        assert_eq!(n.get(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A directory that can be entered but not listed: `refuse` is the
    /// error of listing it, the other directories are the real ones.
    struct Unlistable {
        dir: PathBuf,
        refuse: std::io::ErrorKind,
    }

    impl FileSystem for Unlistable {
        fn is_file(&self, path: &Path) -> bool {
            RealFs.is_file(path)
        }

        fn list_dir(&self, dir: &Path) -> std::io::Result<Vec<OsString>> {
            if dir == self.dir.as_path() {
                Err(self.refuse.into())
            } else {
                RealFs.list_dir(dir)
            }
        }
    }

    #[test]
    fn a_directory_that_cannot_be_listed_is_opened_by_name() {
        // `chmod 0o111` on `Data`: the names inside cannot be checked, so
        // the path is opened as before (the case is not verified there).
        let d = tree(&["Data/List.hs", "Other/X.hs"]);
        let fs = Unlistable {
            dir: d.join("Data"),
            refuse: std::io::ErrorKind::PermissionDenied,
        };
        let mut ec = ExactCase::with_fs(fs);
        assert_eq!(
            ec.find(&d, &["Data", "List.hs"]),
            Some(d.join("Data/List.hs"))
        );
        assert_eq!(ec.find(&d, &["Data", "Missing.hs"]), None, "no such file");
        // The other directories are still checked.
        assert_eq!(ec.find(&d, &["Other", "x.hs"]), None);
        assert_eq!(ec.find(&d, &["Other", "X.hs"]), Some(d.join("Other/X.hs")));
        // Any other error means that the directory cannot be used.
        let fs = Unlistable {
            dir: d.join("Data"),
            refuse: std::io::ErrorKind::NotFound,
        };
        let mut ec = ExactCase::with_fs(fs);
        assert_eq!(ec.find(&d, &["Data", "List.hs"]), None);
        let _ = std::fs::remove_dir_all(&d);
    }
}
