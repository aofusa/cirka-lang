//! `run --interp --watch` and `test --interp --watch` (FEAT-0309,
//! 01-architecture.md §5, ADR-219): after a run, the modification times
//! of the source files are read every [`POLL`]; when one changes, the
//! watch waits until they are stable for one poll, then checks and runs
//! again. The files are those the front end read (the names of the
//! source map's files), the input file itself, and for a package the
//! manifest of its directory. The times of the files of the run before
//! are taken before the front end reads them again, so a save during a
//! run is seen; a file that did not exist (a module that was not found)
//! is not watched until a run reads it. Errors do not stop the watch. The
//! standard library only: no notification API of the system.
//!
//! [`RUNS_VAR`] (`CIRKA_WATCH_RUNS=N`) stops it after `N` runs, with the
//! exit status of the last: the tests end by themselves with it.

use crate::cli::{Args, Frontend, compile_and_run};
use cirka_diagnostics::json::{Emitter, ErrorFormat};
use cirka_diagnostics::{FileId, SourceMap};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, SystemTime};

/// How often the modification times are read.
pub const POLL: Duration = Duration::from_millis(200);

/// The variable that stops the watch after that many runs (empty or 0:
/// never).
pub const RUNS_VAR: &str = "CIRKA_WATCH_RUNS";

/// What tells a change of a file: its modification time and its length
/// (`None` when it cannot be read: a file that is gone).
pub type Stamp = Option<(SystemTime, u64)>;

pub fn stamp(p: &Path) -> Stamp {
    let m = std::fs::metadata(p).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// Adds the files of `sm` that are files on disk (not generated text) to
/// `out`, with their stamps now, unless they are there.
pub(crate) fn record(sm: &SourceMap, out: &mut Vec<(PathBuf, Stamp)>) {
    let mut i = 0u32;
    while let Some(f) = sm.get(FileId(i)) {
        let p = PathBuf::from(&f.name);
        if p.is_file() && !out.iter().any(|(q, _)| *q == p) {
            let s = stamp(&p);
            out.push((p, s));
        }
        i += 1;
    }
}

/// The input's own files: the file, or the manifests of a package's
/// directory.
fn inputs(file: &Path) -> Vec<PathBuf> {
    if file.is_dir() {
        ["cirka.toml", "achc.toml"]
            .iter()
            .map(|m| file.join(m))
            .filter(|p| p.is_file())
            .collect()
    } else {
        vec![file.to_path_buf()]
    }
}

/// The number of runs of [`RUNS_VAR`]'s value `v`.
pub fn parse_runs(v: Option<&str>) -> Option<u64> {
    v.and_then(|v| v.trim().parse().ok()).filter(|&n| n > 0)
}

/// Whether a file of `files` changed since its stamp.
pub fn changed(files: &[(PathBuf, Stamp)]) -> bool {
    files.iter().any(|(p, s)| stamp(p) != *s)
}

/// The line between two runs (stderr): a record of its own in JSON.
fn separator(tool: &str, format: ErrorFormat) {
    match format {
        ErrorFormat::Human => eprintln!("--- {tool}: a source file changed, running again ---"),
        ErrorFormat::Json => eprintln!("{{\"type\":\"watch\",\"event\":\"rerun\"}}"),
    }
}

/// Runs `args` (with `--watch`) again at each change of its sources. Each
/// run is a report of its own (with its summary in JSON).
pub fn watch(
    tool: &'static str,
    usage: &str,
    frontend: Frontend,
    args: &Args,
    format: ErrorFormat,
) -> ExitCode {
    let limit = parse_runs(std::env::var(RUNS_VAR).ok().as_deref());
    let mut runs = 0u64;
    let mut known: Vec<PathBuf> = Vec::new();
    loop {
        // The input and the files of the last run, stamped before the front
        // end reads them: the others are added when it is done.
        let mut files: Vec<(PathBuf, Stamp)> = Vec::new();
        for p in inputs(&args.file)
            .into_iter()
            .chain(std::mem::take(&mut known))
        {
            if !files.iter().any(|(q, _)| *q == p) {
                let s = stamp(&p);
                files.push((p, s));
            }
        }
        let mut em = Emitter::new(format);
        let code = compile_and_run(tool, usage, frontend, args, &mut em, &mut files);
        em.finish();
        let _ = std::io::Write::flush(&mut std::io::stdout());
        known = files.iter().map(|(p, _)| p.clone()).collect();
        runs += 1;
        if limit.is_some_and(|n| runs >= n) {
            return code;
        }
        while !changed(&files) {
            std::thread::sleep(POLL);
        }
        // A save may write a file in several steps, or several files.
        loop {
            let now: Vec<(PathBuf, Stamp)> =
                files.iter().map(|(p, _)| (p.clone(), stamp(p))).collect();
            std::thread::sleep(POLL);
            if !changed(&now) {
                break;
            }
        }
        separator(tool, format);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_number_of_runs() {
        assert_eq!(parse_runs(None), None);
        assert_eq!(parse_runs(Some("")), None);
        assert_eq!(parse_runs(Some("0")), None);
        assert_eq!(parse_runs(Some(" 2 ")), Some(2));
        assert_eq!(parse_runs(Some("two")), None);
    }

    #[test]
    fn a_change_of_a_recorded_file_is_seen() {
        let dir = std::env::temp_dir().join(format!("cirka-watch-unit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("A.cirka");
        std::fs::write(&file, "one").unwrap();
        let mut sm = SourceMap::new();
        sm.add(file.display().to_string(), "one");
        // Generated text is not a file.
        sm.add("<repl session>", "x");
        let mut files = Vec::new();
        record(&sm, &mut files);
        record(&sm, &mut files);
        assert_eq!(files.len(), 1);
        assert!(!changed(&files));
        // Another length is a change even within the same time.
        std::fs::write(&file, "three").unwrap();
        assert!(changed(&files));
        std::fs::remove_file(&file).unwrap();
        assert!(changed(&files));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
