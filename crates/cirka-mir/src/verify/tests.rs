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

/// A function shaped like the largest one of the selfhost's `-O2` build
/// (`ToMir.globalRes$w` after Perceus: 117,260 instructions, 98,873
/// blocks and 149,181 variables, CI run 52024527263): 4,500 segments,
/// each a head of three `add`s and a `dup` and a `drop` of an owned
/// parameter, then a `switch` of 20 arms and a default. Each arm defines
/// one variable (every seventh also has a `dup` and a `drop`) and jumps
/// to the next head with six arguments: a join of 21 predecessors with
/// six block parameters. In all 144,001 instructions, 99,001 blocks and
/// 135,002 variables.
fn large_function() -> Module {
    const SEGMENTS: usize = 4500;
    const CHAIN: usize = 3;
    const ARMS: usize = 20;
    const PARAMS: usize = 6;
    let stride = ARMS + 2;
    let int = |n: i64| Operand::Const(Const::Int(n, Ty::I64));
    let add = |a: Var, n: i64| Rhs::Prim(Prim::Add, vec![Operand::Var(a), int(n)]);
    let mut f = Function::new("large", Ty::I64);
    let o = f.new_var("o", Ty::Ptr);
    let x = f.new_var("x", Ty::I64);
    f.params = vec![
        Param {
            var: o,
            own: Own::Owned,
        },
        Param {
            var: x,
            own: Own::Owned,
        },
    ];
    let mut blocks = Vec::new();
    // The values a head passes on: its parameters (`x` for the entry).
    let mut carry: Vec<Var> = vec![x; PARAMS];
    let mut head_params = Vec::new();
    for k in 0..SEGMENTS {
        let mut instrs = Vec::new();
        let mut last = carry[0];
        for i in 0..CHAIN {
            let v = f.new_var(format!("a{k}_{i}"), Ty::I64);
            instrs.push(Instr::Let {
                var: Some(v),
                rhs: add(last, i as i64),
            });
            last = v;
        }
        instrs.push(Instr::Dup(o));
        instrs.push(Instr::Drop(o));
        let base = k * stride;
        let arms: Vec<(Case, BlockId)> = (0..ARMS)
            .map(|j| (Case::Int(j as i64), BlockId((base + 1 + j) as u32)))
            .collect();
        blocks.push(Block {
            label: format!("head{k}"),
            params: head_params,
            instrs,
            term: Terminator::Switch {
                scrut: last,
                arms,
                default: Some(BlockId((base + 1 + ARMS) as u32)),
            },
        });
        let next: Vec<Var> = (0..PARAMS)
            .map(|i| f.new_var(format!("p{}_{i}", k + 1), Ty::I64))
            .collect();
        for j in 0..=ARMS {
            let c = f.new_var(format!("c{k}_{j}"), Ty::I64);
            let mut instrs = vec![Instr::Let {
                var: Some(c),
                rhs: add(last, j as i64),
            }];
            if j % 7 == 0 {
                instrs.push(Instr::Dup(o));
                instrs.push(Instr::Drop(o));
            }
            let mut args = vec![Operand::Var(c)];
            args.extend(carry[1..].iter().map(|v| Operand::Var(*v)));
            blocks.push(Block {
                label: format!("arm{k}_{j}"),
                params: Vec::new(),
                instrs,
                term: Terminator::Jump(BlockId(((k + 1) * stride) as u32), args),
            });
        }
        head_params = next.clone();
        carry = next;
    }
    blocks.push(Block {
        label: "done".into(),
        params: head_params,
        instrs: vec![Instr::Drop(o)],
        term: Terminator::Ret(Operand::Var(carry[0])),
    });
    f.blocks = blocks;
    Module {
        funcs: vec![f],
        ..Default::default()
    }
}

/// The verifier and `owned_at` (at every instruction) on
/// `large_function`, bypassing the comparison with the reference.
///
/// The reference costs about the number of block visits times the size
/// of the state (up to 9 variables per segment on the path and 21 dropped
/// ones per join): about 10^10 map entries copied or compared here, an
/// estimated 10 minutes or more in a debug build
/// (`reference_on_a_large_function` measures it). The current verifier
/// should take a few seconds in a debug build; the bound is 20 s.
#[test]
fn verifier_is_about_linear_on_a_large_function() {
    let m = large_function();
    let f = &m.funcs[0];
    let instrs: usize = f.blocks.iter().map(|b| b.instrs.len()).sum();
    assert!(instrs >= 100_000, "{instrs} instructions");
    assert!(f.blocks.len() >= 95_000 && f.var_names.len() >= 130_000);
    let start = std::time::Instant::now();
    let errs = check_module(&m);
    assert!(errs.is_empty(), "{}", render_errors(&errs));
    let sigs: std::collections::HashMap<&str, &Function> =
        m.funcs.iter().map(|g| (g.name.as_str(), g)).collect();
    let points: Vec<Vec<Point>> = f
        .blocks
        .iter()
        .map(|b| vec![Point::Before; b.instrs.len()])
        .collect();
    let mut v = FnVerifier::new(&m, f, &sigs);
    v.points = points.as_slice();
    v.unwinding = true;
    v.run();
    let elapsed = start.elapsed();
    assert!(v.errs.is_empty(), "{}", render_errors(&v.errs));
    // `o` is held before every instruction.
    assert_eq!(v.held.len(), instrs);
    assert!(
        elapsed < std::time::Duration::from_secs(20),
        "the verifier took {elapsed:?} on {instrs} instructions"
    );
}

/// Measures the reference on `large_function` (not run by default:
/// `cargo test -p cirka-mir reference_on_a_large_function -- --ignored
/// --nocapture`).
#[test]
#[ignore]
fn reference_on_a_large_function() {
    let m = large_function();
    let start = std::time::Instant::now();
    let errs = reference::verify_module(&m);
    assert!(errs.is_empty(), "{}", render_errors(&errs));
    eprintln!("the reference took {:?}", start.elapsed());
}

/// A join of `a`, which defines `t`, and `b`, which does not, before a
/// use of `t`: the second pass runs (review of BUG-0281).
const PARTLY_DEFINED: &str = "fn f(n: i64) -> i64 {
entry:
  let y = prim add(n, 2)
  switch n { 0 => a, default => b }
a:
  let t = prim add(y, 1)
  jump j
b:
  jump j
j:
  ret t
}
";

/// The errors found before the data flow name the entry block in the
/// second pass too, as in the reference (verify_module compares).
#[test]
fn second_pass_names_the_entry_block() {
    let src = PARTLY_DEFINED.replace("entry:", "entry(p: i64):");
    let m = crate::parse(FileId(0), &src).expect("parse");
    let out = render_errors(&verify_module(&m));
    assert!(
        out.contains("block `entry`: the entry block must not have parameters"),
        "{out}"
    );
    assert!(
        out.contains("not defined on every path into block `j`"),
        "{out}"
    );
}

/// The same for a variable defined twice (which the parser refuses, so
/// the module is changed after parsing).
#[test]
fn second_pass_names_the_entry_block_for_a_double_definition() {
    let mut m = crate::parse(FileId(0), PARTLY_DEFINED).expect("parse");
    let f = &mut m.funcs[0];
    let n = f.params[0].var;
    let Instr::Let { var, .. } = &mut f.blocks[0].instrs[0] else {
        panic!("expected a let");
    };
    *var = Some(n);
    let out = render_errors(&verify_module(&m));
    assert!(
        out.contains("block `entry`: variable `n` is defined 2 times"),
        "{out}"
    );
    assert!(
        out.contains("not defined on every path into block `j`"),
        "{out}"
    );
}
