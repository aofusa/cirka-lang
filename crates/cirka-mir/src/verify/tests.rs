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
/// when it is valid, compares `owned_at` (`compare_owned_at`). Returns
/// whether `m` is valid.
fn compare(m: &Module) -> bool {
    if !verify_module(m).is_empty() {
        return false;
    }
    compare_owned_at(m);
    true
}

/// Computes `owned_at` for every function of `m` (compared with the
/// reference by `owned_at`) at the raising points of `unwind::cleanups`,
/// and at every instruction as a `Before` point and as an `After` point.
fn compare_owned_at(m: &Module) {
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

// No variant of this test exercises the second pass (an undefined use):
// that pass copies `State::partial` along the paths, as the reference
// does, so on this function it would take as long as the reference
// (06-ir.md §2.3.1). It runs only on invalid functions.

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

/// A small deterministic generator (xorshift64*).
struct Rng(u64);

impl Rng {
    fn step(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.step() % n as u64) as usize
    }

    fn chance(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    fn pick(&mut self, xs: &[Var]) -> Var {
        xs[self.below(xs.len())]
    }
}

const RANDOM_PRELUDE: &str = "type T { A = 0 { x: i64, p: ptr }, B = 1 { x: i64 }, N = 2 {} }
fn keep(a: ptr @owned) -> ptr {
entry:
  ret a
}
fn peek(a: ptr @borrowed) -> i64 {
entry:
  ret 0
}
";

struct Ctors {
    a: CtorRef,
    b: CtorRef,
    n: CtorRef,
}

/// An `i64` operand: a constant, a variable of `ints`, or in a wild use
/// any variable of the function (maybe undefined there, or a pointer).
fn int_operand(
    rng: &mut Rng,
    wild: bool,
    ints: &[Var],
    all_ints: &[Var],
    all_ptrs: &[Var],
) -> Operand {
    if rng.chance(5) {
        return Operand::Const(Const::Int(rng.below(4) as i64, Ty::I64));
    }
    let pool = if !wild {
        ints
    } else if rng.chance(3) {
        all_ptrs
    } else {
        all_ints
    };
    Operand::Var(rng.pick(pool))
}

/// A random function `g(o: ptr @owned, q: ptr @borrowed, n: i64) -> i64`
/// of 2 to 7 blocks, some with a block parameter, with integer
/// arithmetic, allocations, projections of borrowed objects, `dup`,
/// `drop`, reuse tokens, calls with borrowed and owned arguments, joins,
/// switches with repeated targets and back edges.
///
/// A tidy function uses in each block only the parameters and what the
/// block defines, consumes each owned reference once, drops what is left
/// before the terminator, never returns to the entry and switches only
/// to blocks without parameters: it is valid. An untidy one also uses
/// arbitrary variables, drops or leaks at random, switches on pointers,
/// raises and panics: it is mostly invalid.
fn random_function(rng: &mut Rng, c: &Ctors, tidy: bool) -> Function {
    let int = |k: i64| Operand::Const(Const::Int(k, Ty::I64));
    let s = || Operand::Const(Const::Str(b"s".to_vec()));
    let mut f = Function::new("g", Ty::I64);
    let o = f.fresh_var("o", Ty::Ptr);
    let q = f.fresh_var("q", Ty::Ptr);
    let n = f.fresh_var("n", Ty::I64);
    f.params = vec![
        Param {
            var: o,
            own: Own::Owned,
        },
        Param {
            var: q,
            own: Own::Borrowed,
        },
        Param {
            var: n,
            own: Own::Owned,
        },
    ];
    let nblocks = 2 + rng.below(6);
    let mut params: Vec<Vec<Var>> = Vec::new();
    for i in 0..nblocks {
        let mut ps = Vec::new();
        if i > 0 && rng.chance(3) {
            let ty = if rng.chance(2) { Ty::Ptr } else { Ty::I64 };
            ps.push(f.fresh_var("p", ty));
        }
        params.push(ps);
    }
    // Every variable of the function, for the wild uses.
    let mut all_ints = vec![n];
    let mut all_ptrs = vec![o, q];
    for p in params.iter().flatten() {
        if f.ty(*p).is_ptr() {
            all_ptrs.push(*p);
        } else {
            all_ints.push(*p);
        }
    }
    let mut blocks = Vec::new();
    for (i, ps) in params.iter().enumerate() {
        let mut instrs = Vec::new();
        let mut ints = vec![n];
        // The owned references the block holds (with repetitions).
        let mut owned: Vec<Var> = if i == 0 { vec![o] } else { Vec::new() };
        // Borrowed objects alive in the whole function.
        let mut borrowed = vec![q];
        for p in ps {
            if f.ty(*p).is_ptr() {
                owned.push(*p);
            } else {
                ints.push(*p);
            }
        }
        for _ in 0..rng.below(7) {
            let wild = !tidy && rng.chance(4);
            match rng.below(9) {
                0 => {
                    let a = int_operand(rng, wild, &ints, &all_ints, &all_ptrs);
                    let v = f.fresh_var("i", Ty::I64);
                    instrs.push(Instr::Let {
                        var: Some(v),
                        rhs: Rhs::Prim(Prim::Add, vec![a, int(1)]),
                    });
                    ints.push(v);
                    all_ints.push(v);
                }
                1 => {
                    let a = int_operand(rng, wild, &ints, &all_ints, &all_ptrs);
                    let v = f.fresh_var("b", Ty::Ptr);
                    instrs.push(Instr::Let {
                        var: Some(v),
                        rhs: Rhs::Alloc {
                            ctor: c.b,
                            args: vec![a],
                            reuse: None,
                        },
                    });
                    owned.push(v);
                    all_ptrs.push(v);
                }
                2 => {
                    let x = int_operand(rng, wild, &ints, &all_ints, &all_ptrs);
                    let p = if wild {
                        Operand::Var(rng.pick(&all_ptrs))
                    } else if owned.is_empty() {
                        s()
                    } else {
                        let k = rng.below(owned.len());
                        Operand::Var(owned.swap_remove(k))
                    };
                    let v = f.fresh_var("a", Ty::Ptr);
                    instrs.push(Instr::Let {
                        var: Some(v),
                        rhs: Rhs::Alloc {
                            ctor: c.a,
                            args: vec![x, p],
                            reuse: None,
                        },
                    });
                    owned.push(v);
                    all_ptrs.push(v);
                }
                3 => {
                    let obj = if wild {
                        rng.pick(&all_ptrs)
                    } else {
                        rng.pick(&borrowed)
                    };
                    if rng.chance(2) {
                        let v = f.fresh_var("r", Ty::Ptr);
                        instrs.push(Instr::Let {
                            var: Some(v),
                            rhs: Rhs::Proj {
                                obj,
                                ctor: c.a,
                                field: 1,
                            },
                        });
                        if !wild {
                            borrowed.push(v);
                        }
                        all_ptrs.push(v);
                    } else {
                        let ctor = if wild && rng.chance(2) { c.b } else { c.a };
                        let v = f.fresh_var("x", Ty::I64);
                        instrs.push(Instr::Let {
                            var: Some(v),
                            rhs: Rhs::Proj {
                                obj,
                                ctor,
                                field: 0,
                            },
                        });
                        ints.push(v);
                        all_ints.push(v);
                    }
                }
                4 => {
                    if wild {
                        instrs.push(Instr::Dup(rng.pick(&all_ptrs)));
                    } else if !owned.is_empty() {
                        let p = rng.pick(&owned);
                        instrs.push(Instr::Dup(p));
                        owned.push(p);
                    }
                }
                5 => {
                    if wild {
                        instrs.push(Instr::Drop(rng.pick(&all_ptrs)));
                    } else if !owned.is_empty() {
                        let k = rng.below(owned.len());
                        instrs.push(Instr::Drop(owned.swap_remove(k)));
                    }
                }
                6 => {
                    let x = int_operand(rng, wild, &ints, &all_ints, &all_ptrs);
                    let b = f.fresh_var("b", Ty::Ptr);
                    instrs.push(Instr::Let {
                        var: Some(b),
                        rhs: Rhs::Alloc {
                            ctor: c.b,
                            args: vec![x],
                            reuse: None,
                        },
                    });
                    let src = if wild && rng.chance(2) {
                        rng.pick(&all_ptrs)
                    } else {
                        b
                    };
                    if src != b {
                        owned.push(b);
                    }
                    let t = f.fresh_var("tok", Ty::Ptr);
                    instrs.push(Instr::Let {
                        var: Some(t),
                        rhs: Rhs::DropReuse(src),
                    });
                    let (ctor, args) = if wild && rng.chance(2) {
                        (c.a, vec![int(1), s()])
                    } else {
                        (c.b, vec![int(2)])
                    };
                    let r = f.fresh_var("re", Ty::Ptr);
                    instrs.push(Instr::Let {
                        var: Some(r),
                        rhs: Rhs::Alloc {
                            ctor,
                            args,
                            reuse: Some(t),
                        },
                    });
                    owned.push(r);
                    all_ptrs.extend([b, t, r]);
                }
                7 => {
                    let arg = if wild {
                        rng.pick(&all_ptrs)
                    } else if !owned.is_empty() && rng.chance(2) {
                        rng.pick(&owned)
                    } else {
                        rng.pick(&borrowed)
                    };
                    let v = f.fresh_var("k", Ty::I64);
                    instrs.push(Instr::Let {
                        var: Some(v),
                        rhs: Rhs::Call {
                            func: "peek".into(),
                            args: vec![Operand::Var(arg)],
                        },
                    });
                    ints.push(v);
                    all_ints.push(v);
                }
                _ => {
                    let arg = if wild {
                        Some(rng.pick(&all_ptrs))
                    } else if owned.is_empty() {
                        None
                    } else {
                        let k = rng.below(owned.len());
                        Some(owned.swap_remove(k))
                    };
                    if let Some(arg) = arg {
                        let v = f.fresh_var("kept", Ty::Ptr);
                        instrs.push(Instr::Let {
                            var: Some(v),
                            rhs: Rhs::Call {
                                func: "keep".into(),
                                args: vec![Operand::Var(arg)],
                            },
                        });
                        owned.push(v);
                        all_ptrs.push(v);
                    }
                }
            }
        }
        if tidy || rng.chance(2) {
            for p in owned.drain(..) {
                instrs.push(Instr::Drop(p));
            }
        }
        let wild = !tidy && rng.chance(3);
        let targets: Vec<usize> = if tidy {
            (1..nblocks).filter(|j| params[*j].is_empty()).collect()
        } else {
            (0..nblocks).collect()
        };
        let term = match rng.below(if tidy { 3 } else { 6 }) {
            1 => {
                let j = if tidy {
                    1 + rng.below(nblocks - 1)
                } else {
                    rng.below(nblocks)
                };
                let mut args = Vec::new();
                for p in &params[j] {
                    if f.ty(*p).is_ptr() {
                        let b = f.fresh_var("arg", Ty::Ptr);
                        instrs.push(Instr::Let {
                            var: Some(b),
                            rhs: Rhs::Alloc {
                                ctor: c.b,
                                args: vec![int(0)],
                                reuse: None,
                            },
                        });
                        all_ptrs.push(b);
                        args.push(Operand::Var(b));
                    } else {
                        args.push(int_operand(rng, wild, &ints, &all_ints, &all_ptrs));
                    }
                }
                if wild {
                    args.push(int(0));
                }
                Terminator::Jump(BlockId(j as u32), args)
            }
            2 if !targets.is_empty() => {
                let scrut = if wild {
                    rng.pick(&all_ints)
                } else {
                    rng.pick(&ints)
                };
                let mut arms = Vec::new();
                for k in 0..1 + rng.below(4) {
                    let t = targets[rng.below(targets.len())];
                    arms.push((Case::Int(k as i64), BlockId(t as u32)));
                }
                let default = rng
                    .chance(2)
                    .then(|| BlockId(targets[rng.below(targets.len())] as u32));
                Terminator::Switch {
                    scrut,
                    arms,
                    default,
                }
            }
            3 => {
                let scrut = rng.pick(&all_ptrs);
                let mut arms = Vec::new();
                for ctor in [c.a, c.b, c.n] {
                    if rng.chance(2) {
                        let t = targets[rng.below(targets.len())];
                        arms.push((Case::Ctor(ctor), BlockId(t as u32)));
                    }
                }
                let default = rng
                    .chance(2)
                    .then(|| BlockId(targets[rng.below(targets.len())] as u32));
                Terminator::Switch {
                    scrut,
                    arms,
                    default,
                }
            }
            4 => Terminator::Raise(rng.pick(&all_ptrs)),
            5 => {
                if rng.chance(2) {
                    Terminator::Unreachable
                } else {
                    Terminator::Panic("p".into())
                }
            }
            _ => Terminator::Ret(int_operand(rng, wild, &ints, &all_ints, &all_ptrs)),
        };
        blocks.push(Block {
            label: format!("b{i}"),
            params: ps.clone(),
            instrs,
            term,
        });
    }
    f.blocks = blocks;
    f
}

/// 2,400 random functions (half tidy, all valid, half untidy) give the
/// same diagnostics as the reference, and the same `owned_at` results at
/// every kind of point (`compare_owned_at`), the invalid ones too.
#[test]
fn verifier_matches_its_reference_on_random_functions() {
    let prelude = crate::parse(FileId(0), RANDOM_PRELUDE).expect("parse");
    let ctor = |name: &str| prelude.find_ctor("T", name).unwrap();
    let c = Ctors {
        a: ctor("A"),
        b: ctor("B"),
        n: ctor("N"),
    };
    let mut rng = Rng(0x5eed_0281_b0b0_cafe);
    let (mut valid, mut invalid) = (0, 0);
    for i in 0..2400 {
        let tidy = i % 2 == 0;
        let mut m = prelude.clone();
        m.funcs.push(random_function(&mut rng, &c, tidy));
        if compare(&m) {
            valid += 1;
        } else {
            // A tidy function is valid by construction: otherwise the
            // generator is stale.
            assert!(
                !tidy,
                "tidy function {i} is invalid:\n{}\n{}",
                render_errors(&verify_module(&m)),
                crate::print_module(&m)
            );
            invalid += 1;
            compare_owned_at(&m);
        }
    }
    assert!(
        valid >= 1200 && invalid >= 300,
        "valid {valid}, invalid {invalid}"
    );
}

/// `c` comes before `b` in reverse post-order but after it in the text,
/// so `z` (defined in `c`) has a smaller key in `State::vars` than the
/// parameter `x` of `b` but a larger number. Where both are held, the
/// held references and the leak list are in the order of the numbers,
/// as in the reference (the sorts in `record` and `check_all_consumed`).
const KEY_ORDER: &str = "type T { B = 0 { v: i64 } }
fn f() -> i64 {
entry:
  jump c
b(x: ptr):
  drop x
  drop z
  ret 0
c:
  let z = alloc T.B(0)
  let w = alloc T.B(1)
  jump b(w)
}
";

#[test]
fn held_references_are_in_the_order_of_the_variables() {
    let m = crate::parse(FileId(0), KEY_ORDER).expect("parse");
    assert!(compare(&m));
    let f = &m.funcs[0];
    let points: Vec<Vec<Point>> = f
        .blocks
        .iter()
        .map(|b| vec![Point::Before; b.instrs.len()])
        .collect();
    let held = owned_at(&m, f, &points);
    let names: Vec<&str> = held[&(1, 0)].iter().map(|h| f.var_name(h.var)).collect();
    assert_eq!(names, ["x", "z"]);
}

#[test]
fn leaks_are_listed_in_the_order_of_the_variables() {
    let src = KEY_ORDER.replace("  drop x\n  drop z\n", "");
    let m = crate::parse(FileId(0), &src).expect("parse");
    let out = render_errors(&verify_module(&m));
    assert!(
        out.contains("owned `x`, `z` are not consumed before `ret`"),
        "{out}"
    );
}

// ---- ADR-424: known constructors carry into a block entered from one block ----

/// `z` is entered from `two` alone (by a `switch` arm, and `w` by a `jump`),
/// so `x`, matched as `T.Two` on the way into `two`, is still known there:
/// its reuse token has a size. Both verifiers agree (`verify_module`).
#[test]
fn reuse_token_in_a_block_with_one_predecessor() {
    let src = "type T { One = 0 { a: i64 }, Two = 1 { a: i64, b: i64 } }
fn f(x: ptr @owned, k: i64) -> ptr {
entry:
  switch x { T.Two => two, T.One => one }
two:
  let a = proj x T.Two.a
  switch k { 0 => z, default => nz }
z:
  let tok = drop_reuse x
  let r = alloc T.Two(a, 1) reuse tok
  ret r
nz:
  jump w
w:
  let tok2 = drop_reuse x
  let r2 = alloc T.Two(2, a) reuse tok2
  ret r2
one:
  ret x
}
";
    let m = crate::parse(FileId(0), src).expect("parse");
    let out = render_errors(&verify_module(&m));
    assert!(out.is_empty(), "{out}");
    assert!(compare(&m));
}

/// The same token in a join: `j` is entered from `l` and `r`, so it starts
/// with nothing known, although both know `x`.
#[test]
fn reuse_token_in_a_join_has_no_size() {
    let src = "type T { One = 0 { a: i64 }, Two = 1 { a: i64, b: i64 } }
fn f(x: ptr @owned, k: i64) -> ptr {
entry:
  switch x { T.Two => two, T.One => one }
two:
  let a = proj x T.Two.a
  switch k { 0 => l, default => r }
l:
  jump j
r:
  jump j
j:
  let tok = drop_reuse x
  let q = alloc T.Two(1, 2) reuse tok
  ret q
one:
  ret x
}
";
    let m = crate::parse(FileId(0), src).expect("parse");
    let out = render_errors(&verify_module(&m));
    assert!(
        out.contains("size of reuse token `tok` is unknown"),
        "{out}"
    );
}

/// In a loop, what the body learns does not reach the header (entered from
/// the entry and from the body), nor the exit below the header.
#[test]
fn known_constructors_do_not_flow_back_into_a_loop_header() {
    let src = "type T { One = 0 { a: i64 }, Two = 1 { a: i64, b: i64 } }
fn f(x: ptr @owned, n: i64) -> ptr {
entry:
  jump head(n)
head(i: i64):
  let c = prim le(i, 0)
  switch c { 0 => body, default => done }
body:
  let a = proj x T.Two.a
  let i2 = prim sub(i, a)
  jump head(i2)
done:
  let tok = drop_reuse x
  let q = alloc T.Two(1, 2) reuse tok
  ret q
}
";
    let m = crate::parse(FileId(0), src).expect("parse");
    let out = render_errors(&verify_module(&m));
    assert!(
        out.contains("size of reuse token `tok` is unknown"),
        "{out}"
    );
    // Matched before the loop instead, in a block that enters the header
    // alone: the header is still a join, so nothing is known there either.
    let src2 = src.replace(
        "entry:\n  jump head(n)",
        "entry:\n  switch x { T.Two => pre, T.One => pre1 }\npre1:\n  jump head(n)\npre:\n  jump head(n)",
    );
    let m = crate::parse(FileId(0), &src2).expect("parse");
    let out = render_errors(&verify_module(&m));
    assert!(
        out.contains("size of reuse token `tok` is unknown"),
        "{out}"
    );
}

/// A `proj` that contradicts a constructor learned in the single
/// predecessor is reported, as in one block.
#[test]
fn known_constructor_from_the_predecessor_checks_a_proj() {
    let src = "type T { One = 0 { a: i64 }, Two = 1 { a: i64, b: i64 } }
fn f(x: ptr @borrowed) -> i64 {
entry:
  switch x { T.Two => two, T.One => one }
two:
  jump next
next:
  let a = proj x T.One.a
  ret a
one:
  ret 0
}
";
    let m = crate::parse(FileId(0), src).expect("parse");
    let out = render_errors(&verify_module(&m));
    assert!(
        out.contains("`proj` of `x` as `T.One`, but it is known to be `T.Two`"),
        "{out}"
    );
}

/// A `switch` whose two arms go to the same block: that block has one
/// predecessor, so what is known at the end of `two` (`x` is `T.Two`)
/// carries into it, but neither arm's constructor does (two edges), so a
/// token of `y` has no size there.
#[test]
fn two_arms_into_one_block_carry_the_facts_but_no_arm_fact() {
    let src = "type T { One = 0 { a: i64 }, Two = 1 { a: i64, b: i64 } }
type U { A = 0 { p: i64 }, B = 1 { p: i64 } }
type W { W = 0 { l: ptr, r: ptr } }
fn f(x: ptr @owned, y: ptr @owned) -> ptr {
entry:
  switch x { T.Two => two, T.One => one }
two:
  let a = proj x T.Two.a
  switch y { U.A => both, U.B => both }
both:
  let t = drop_reuse x
  let r = alloc T.Two(a, 1) reuse t
  let w = alloc W.W(r, y)
  ret w
one:
  let w1 = alloc W.W(x, y)
  ret w1
}
";
    let m = crate::parse(FileId(0), src).expect("parse");
    let out = render_errors(&verify_module(&m));
    assert!(out.is_empty(), "{out}");
    assert!(compare(&m));
    let src2 = src.replace(
        "  let w = alloc W.W(r, y)\n",
        "  let u = drop_reuse y\n  let s = alloc U.A(a) reuse u\n  let w = alloc W.W(r, s)\n",
    );
    let m = crate::parse(FileId(0), &src2).expect("parse");
    let out = render_errors(&verify_module(&m));
    assert!(out.contains("size of reuse token `u` is unknown"), "{out}");
    assert!(!out.contains("token `t`"), "{out}");
}

/// A `jump` back to the entry block from `back`, its only predecessor,
/// which knows `x` as `T.Two`: the entry never inherits, so its `proj` of
/// `x` as `T.One` is not reported (the function's own start knows
/// nothing). `back` is a join (`l`, `r`), so it starts empty too, and its
/// `proj` as `T.Two` is not reported either.
#[test]
fn a_jump_back_to_the_entry_carries_nothing() {
    let src = "type T { One = 0 { a: i64 }, Two = 1 { a: i64, b: i64 } }
fn f(x: ptr @borrowed, k: i64) -> i64 {
entry:
  let a = proj x T.One.a
  switch k { 0 => l, 1 => r, default => done }
l:
  jump back
r:
  jump back
back:
  let b = proj x T.Two.b
  jump entry
done:
  ret a
}
";
    let m = crate::parse(FileId(0), src).expect("parse");
    assert_eq!(m.func("f").unwrap().predecessors()[0].len(), 1);
    let out = render_errors(&verify_module(&m));
    assert!(out.is_empty(), "{out}");
    assert!(compare(&m));
}

/// A chain of blocks each entered from the one before, unreachable from
/// the entry: valid by the rule (the token in `dead2` has the size `dead`
/// learned), and accepted by both. An unreachable block still counts as a
/// predecessor: `tail`, entered from `two` and from `dead`, is a join, so
/// the token there has no size.
#[test]
fn single_predecessors_unreachable_from_the_entry() {
    let src = "type T { One = 0 { a: i64 }, Two = 1 { a: i64, b: i64 } }
fn f(x: ptr @owned) -> ptr {
entry:
  ret x
dead:
  let a = proj x T.Two.a
  jump dead2
dead2:
  let tok = drop_reuse x
  let r = alloc T.Two(a, 1) reuse tok
  ret r
}
";
    let m = crate::parse(FileId(0), src).expect("parse");
    let out = render_errors(&verify_module(&m));
    assert!(out.is_empty(), "{out}");
    assert!(compare(&m));
    let src2 = "type T { One = 0 { a: i64 }, Two = 1 { a: i64, b: i64 } }
fn f(x: ptr @owned) -> ptr {
entry:
  switch x { T.Two => two, T.One => one }
two:
  let a = proj x T.Two.a
  jump tail
dead:
  jump tail
tail:
  let tok = drop_reuse x
  let r = alloc T.Two(a, 1) reuse tok
  ret r
one:
  ret x
}
";
    let m = crate::parse(FileId(0), src2).expect("parse");
    let out = render_errors(&verify_module(&m));
    assert!(
        out.contains("size of reuse token `tok` is unknown"),
        "{out}"
    );
}

/// `pick`, entered from `two` alone, ends in a `switch` with three arms
/// on `y`: each arm inherits `x` as `T.Two` (its token has a size in all
/// three) and adds its own constructor of `y`; the default arm adds none,
/// so a token of `y` there has no size.
#[test]
fn every_arm_of_a_single_predecessor_inherits_the_other_facts() {
    let src = "type T { One = 0 { a: i64 }, Two = 1 { a: i64, b: i64 } }
type U { A = 0 { p: i64 }, B = 1 { p: i64, q: i64 }, C = 2 { p: i64 } }
type W { W = 0 { l: ptr, r: ptr } }
fn f(x: ptr @owned, y: ptr @owned) -> ptr {
entry:
  switch x { T.Two => two, T.One => one }
two:
  let a = proj x T.Two.a
  jump pick
pick:
  switch y { U.A => ya, U.B => yb, default => yc }
ya:
  let t1 = drop_reuse x
  let u1 = drop_reuse y
  let r1 = alloc T.Two(a, 1) reuse t1
  let s1 = alloc U.A(a) reuse u1
  let w1 = alloc W.W(r1, s1)
  ret w1
yb:
  let t2 = drop_reuse x
  let u2 = drop_reuse y
  let r2 = alloc T.Two(a, 2) reuse t2
  let s2 = alloc U.B(a, 2) reuse u2
  let w2 = alloc W.W(r2, s2)
  ret w2
yc:
  let t3 = drop_reuse x
  let r3 = alloc T.Two(a, 3) reuse t3
  let w3 = alloc W.W(r3, y)
  ret w3
one:
  let w4 = alloc W.W(x, y)
  ret w4
}
";
    let m = crate::parse(FileId(0), src).expect("parse");
    let out = render_errors(&verify_module(&m));
    assert!(out.is_empty(), "{out}");
    assert!(compare(&m));
    let src2 = src.replace(
        "  let w3 = alloc W.W(r3, y)\n",
        "  let u3 = drop_reuse y\n  let s3 = alloc U.C(a) reuse u3\n  let w3 = alloc W.W(r3, s3)\n",
    );
    let m = crate::parse(FileId(0), &src2).expect("parse");
    let out = render_errors(&verify_module(&m));
    assert!(out.contains("size of reuse token `u3` is unknown"), "{out}");
    assert!(!out.contains("token `t3`"), "{out}");
}
