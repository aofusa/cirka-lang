//! Tests of the verifier against its reference copy, the verifier as it
//! was before BUG-0281 (`reference`).

use super::*;
use crate::unwind::Point;
use cirka_diagnostics::FileId;
use std::path::{Path, PathBuf};

/// Called by `verify_module` in this crate's tests, so that every module
/// a test verifies is compared: the diagnostics must be the reference's,
/// in the same order and with the same text.
pub(super) fn assert_same_diagnostics(m: &Module, errs: &[Diagnostic]) {
    let want = reference::verify_module(m);
    assert!(
        errs == &want[..],
        "the verifier and its reference copy disagree\n--- verifier:\n{}--- reference:\n{}",
        render_errors(errs),
        render_errors(&want)
    );
}

/// Called by `owned_at` in this crate's tests: the held references must
/// be the reference's at every point.
pub(super) fn assert_same_owned_at(
    m: &Module,
    f: &Function,
    points: &[Vec<Point>],
    held: &crate::unwind::Cleanups,
) {
    let want = reference::owned_at(m, f, points);
    assert!(
        *held == want,
        "owned_at of `{}` differs from the reference copy\n--- verifier: {held:?}\n--- reference: {want:?}",
        f.name
    );
}

/// The `.mir` files under `dir`, recursively, in a fixed order.
fn mir_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    for p in paths {
        if p.is_dir() {
            mir_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "mir") {
            out.push(p);
        }
    }
}

/// Verifies `m` (compared with the reference by `verify_module`) and,
/// when it is valid, computes `owned_at` for every function (compared by
/// `owned_at`) at the raising points of `unwind::cleanups`, and at every
/// instruction as a `Before` point and as an `After` point. Returns
/// whether `m` is valid.
fn compare(m: &Module) -> bool {
    if !verify_module(m).is_empty() {
        return false;
    }
    let raises = crate::unwind::may_raise(m);
    let index = m.func_index();
    let calls_raise = |g: &str| index.get(g).is_some_and(|&i| raises[i]);
    for f in &m.funcs {
        let real: Vec<Vec<Point>> = f
            .blocks
            .iter()
            .map(|b| {
                b.instrs
                    .iter()
                    .map(|i| crate::unwind::point(m, i, &calls_raise))
                    .collect()
            })
            .collect();
        let every = |p: Point| -> Vec<Vec<Point>> {
            f.blocks.iter().map(|b| vec![p; b.instrs.len()]).collect()
        };
        for points in [real, every(Point::Before), every(Point::After)] {
            owned_at(m, f, &points);
        }
    }
    true
}

/// Every MIR program of the repository's `tests/mir` (the verifier's
/// failures, the runs, the Perceus inputs before and after Perceus) gives
/// the same diagnostics and `owned_at` results as the reference copy.
#[test]
fn verifier_matches_its_reference_on_tests_mir() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/mir");
    let mut files = Vec::new();
    mir_files(&root, &mut files);
    assert!(
        files.len() > 50,
        "expected the MIR tests under {}, found {} files",
        root.display(),
        files.len()
    );
    let (mut valid, mut invalid) = (0, 0);
    for p in &files {
        let src = std::fs::read_to_string(p).unwrap();
        let Ok(mut m) = crate::parse(FileId(0), &src) else {
            continue;
        };
        if compare(&m) {
            valid += 1;
        } else {
            invalid += 1;
        }
        if p.parent().is_some_and(|d| d.ends_with("perceus")) {
            if src.contains("// pipeline: rc") {
                crate::perceus::insert_rc(&mut m);
            } else {
                crate::perceus::run(&mut m);
            }
            assert!(
                compare(&m),
                "{}: invalid after Perceus\n{}",
                p.display(),
                render_errors(&verify_module(&m))
            );
            valid += 1;
        }
    }
    // Both the accepting and the rejecting paths are compared.
    assert!(
        valid > 40 && invalid > 10,
        "valid {valid}, invalid {invalid}"
    );
}
