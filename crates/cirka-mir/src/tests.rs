use crate::*;
use cirka_diagnostics::{FileId, Span};

pub(crate) const MAP_EXAMPLE: &str = r#"
type List { Nil = 0 {}, Cons = 1 { head: ptr, tail: ptr } }

fn map(f: ptr @owned, xs: ptr @owned) -> ptr {
entry:
  switch xs {
    List.Nil  => nil_case,
    List.Cons => cons_case,
  }
nil_case:
  drop f
  ret xs                              // Nil is a static object
cons_case:
  let h  = proj xs List.Cons.head
  let t  = proj xs List.Cons.tail
  dup h
  dup t
  let tok = drop_reuse xs             // reuse xs when RC==1
  dup f
  let y  = apply f(h)
  let ys = call map(f, t)
  let r  = alloc List.Cons(y, ys) reuse tok
  ret r
}
"#;

fn strip_spans(mut m: Module) -> Module {
    for f in &mut m.funcs {
        f.span = Span::DUMMY;
    }
    m
}

#[test]
fn parses_design_example() {
    let m = parse(FileId(0), MAP_EXAMPLE).unwrap();
    assert_eq!(m.types.len(), 1);
    let f = m.func("map").unwrap();
    assert_eq!(f.blocks.len(), 3);
    assert_eq!(f.params[1].own, Own::Owned);
    let printed = print_module(&m);
    let again = parse(FileId(0), &printed).unwrap();
    assert_eq!(strip_spans(m), strip_spans(again));
}

#[test]
fn parse_errors_have_spans() {
    let e = parse(FileId(0), "fn f() -> i64 {\nentry:\n  ret y\n}").unwrap_err();
    assert!(
        e.message.contains("undefined variable `y`"),
        "{}",
        e.message
    );
    assert!(e.primary_span().is_some());
    let e = parse(
        FileId(0),
        "fn f() -> i64 { entry: let x = prim nope(1) ret x }",
    )
    .unwrap_err();
    assert!(e.message.contains("unknown primitive"));
    let e = parse(
        FileId(0),
        "fn f() -> i64 { entry: let x = lit 1 let x = lit 2 ret x }",
    )
    .unwrap_err();
    assert!(e.message.contains("more than once"));
    assert!(parse(FileId(0), "fn f(").is_err());
    assert!(parse(FileId(0), "\"abc").is_err());
}

// ---- property test: print → parse round trip on random modules ----

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn random_module(rng: &mut Rng) -> Module {
    let mut m = Module::default();
    let nt = 1 + rng.below(3);
    for t in 0..nt {
        let nc = 1 + rng.below(3);
        let ctors = (0..nc)
            .map(|c| CtorDef {
                name: format!("C{c}"),
                tag: c as u32,
                fields: (0..rng.below(4))
                    .map(|i| Field {
                        name: format!("f{i}"),
                        ty: [Ty::Ptr, Ty::I64, Ty::F64, Ty::I32][rng.below(4)],
                    })
                    .collect(),
            })
            .collect();
        m.types.push(TypeDef {
            name: format!("T{t}"),
            ctors,
        });
    }
    m.externs.push(ExternDecl {
        name: "ext".into(),
        params: vec![(Ty::I64, Own::Borrowed), (Ty::Ptr, Own::Owned)],
        ret: if rng.below(2) == 0 {
            None
        } else {
            Some(Ty::I64)
        },
        c_sig: None,
        link: None,
        kind: crate::ExternKind::Call,
    });
    let nf = 1 + rng.below(3);
    for fi in 0..nf {
        let mut f = Function::new(format!("fn{fi}"), Ty::I64);
        let mut ints = Vec::new();
        let mut ptrs = Vec::new();
        for i in 0..rng.below(3) {
            let ty = if i % 2 == 0 { Ty::I64 } else { Ty::Ptr };
            let v = f.new_var(format!("p{i}"), ty);
            f.params.push(Param {
                var: v,
                // Scalars are always passed by value (printed without @).
                own: if rng.below(2) == 0 || !ty.is_ptr() {
                    Own::Owned
                } else {
                    Own::Borrowed
                },
            });
            if ty == Ty::Ptr {
                ptrs.push(v)
            } else {
                ints.push(v)
            }
        }
        let nb = 1 + rng.below(3);
        let mut blocks = Vec::new();
        for bi in 0..nb {
            let mut instrs = Vec::new();
            for k in 0..rng.below(6) {
                let pick = rng.below(9);
                let iop = |rng: &mut Rng, ints: &Vec<Var>| {
                    if !ints.is_empty() && rng.below(2) == 0 {
                        Operand::Var(ints[rng.below(ints.len())])
                    } else {
                        Operand::Const(Const::Int(rng.next() as i32 as i64, Ty::I64))
                    }
                };
                match pick {
                    0 => {
                        let v = f.new_var(format!("x{bi}_{k}"), Ty::I64);
                        let a = iop(rng, &ints);
                        let b = iop(rng, &ints);
                        instrs.push(Instr::Let {
                            var: Some(v),
                            rhs: Rhs::Prim(Prim::ALL[rng.below(18)], vec![a, b]).fix_arity(),
                        });
                        ints.push(v);
                    }
                    1 => {
                        let v = f.new_var(format!("s{bi}_{k}"), Ty::Ptr);
                        let bytes: Vec<u8> =
                            (0..rng.below(5)).map(|_| rng.below(256) as u8).collect();
                        instrs.push(Instr::Let {
                            var: Some(v),
                            rhs: Rhs::Lit(Const::Str(bytes)),
                        });
                        ptrs.push(v);
                    }
                    2 if !ptrs.is_empty() => instrs.push(Instr::Dup(ptrs[rng.below(ptrs.len())])),
                    3 if !ptrs.is_empty() => instrs.push(Instr::Drop(ptrs[rng.below(ptrs.len())])),
                    4 => {
                        let v = f.new_var(format!("d{bi}_{k}"), Ty::F64);
                        let x = (rng.next() % 10000) as f64 / 8.0;
                        instrs.push(Instr::Let {
                            var: Some(v),
                            rhs: Rhs::Lit(Const::Float(x)),
                        });
                    }
                    5 => {
                        let v = f.new_var(format!("w{bi}_{k}"), Ty::I32);
                        instrs.push(Instr::Let {
                            var: Some(v),
                            rhs: Rhs::Lit(Const::Int(-(rng.below(100) as i64), Ty::I32)),
                        });
                    }
                    6 if !ptrs.is_empty() => {
                        let v = f.new_var(format!("t{bi}_{k}"), Ty::Ptr);
                        instrs.push(Instr::Let {
                            var: Some(v),
                            rhs: Rhs::Force(ptrs[rng.below(ptrs.len())]),
                        });
                        ptrs.push(v);
                    }
                    7 => {
                        let t = rng.below(m.types.len());
                        let c = rng.below(m.types[t].ctors.len());
                        let cr = CtorRef {
                            ty: t as u32,
                            ctor: c as u32,
                        };
                        let args = m
                            .ctor(cr)
                            .fields
                            .iter()
                            .map(|fd| match fd.ty {
                                Ty::Ptr if !ptrs.is_empty() => Operand::Var(ptrs[0]),
                                Ty::Ptr => Operand::Const(Const::Str(b"z".to_vec())),
                                Ty::F64 => Operand::Const(Const::Float(2.5)),
                                t => Operand::Const(Const::Int(7, t)),
                            })
                            .collect();
                        let v = f.new_var(format!("a{bi}_{k}"), Ty::Ptr);
                        instrs.push(Instr::Let {
                            var: Some(v),
                            rhs: Rhs::Alloc {
                                ctor: cr,
                                args,
                                reuse: None,
                            },
                        });
                        ptrs.push(v);
                    }
                    8 if !ptrs.is_empty() => {
                        let a = Operand::Var(ptrs[0]);
                        let var = if m.externs[0].ret.is_some() {
                            Some(f.new_var(format!("e{bi}_{k}"), Ty::I64))
                        } else {
                            None
                        };
                        instrs.push(Instr::Let {
                            var,
                            rhs: Rhs::Extern {
                                func: "ext".into(),
                                args: vec![Operand::Const(Const::Int(1, Ty::I64)), a],
                            },
                        });
                    }
                    _ => {}
                }
            }
            let term = if bi + 1 < nb {
                match rng.below(2) {
                    0 => Terminator::Jump(BlockId(bi as u32 + 1), vec![]),
                    _ if !ints.is_empty() => Terminator::Switch {
                        scrut: ints[0],
                        arms: vec![(Case::Int(rng.below(5) as i64 - 2), BlockId(bi as u32 + 1))],
                        default: Some(BlockId(nb as u32 - 1)),
                    },
                    _ => Terminator::Panic("bad\n\"x\"".into()),
                }
            } else if !ints.is_empty() {
                Terminator::Ret(Operand::Var(ints[rng.below(ints.len())]))
            } else {
                Terminator::Ret(Operand::Const(Const::Int(-3, Ty::I64)))
            };
            blocks.push(Block {
                label: format!("b{bi}"),
                params: vec![],
                instrs,
                term,
            });
        }
        f.blocks = blocks;
        m.funcs.push(f);
    }
    m
}

impl Rhs {
    fn fix_arity(self) -> Rhs {
        match self {
            Rhs::Prim(p, mut a) => {
                a.truncate(p.signature().0.len());
                Rhs::Prim(p, a)
            }
            r => r,
        }
    }
}

#[test]
fn roundtrip_property() {
    let mut rng = Rng(0x2545F4914F6CDD1D);
    for _ in 0..500 {
        let m = random_module(&mut rng);
        let text = print_module(&m);
        let parsed = parse(FileId(0), &text).unwrap_or_else(|e| panic!("{}\n{text}", e.message));
        assert_eq!(strip_spans(parsed.clone()), strip_spans(m), "\n{text}");
        assert_eq!(print_module(&parsed), text);
    }
}

/// Names that are not identifiers are written between backquotes, and the
/// paths of constructors and fields whose names have dots resolve
/// (BUG-0045): the MIR of aCHC and CirkaLang programs reads back.
#[test]
fn operator_and_dotted_names_round_trip() {
    let src = r#"type Prelude.List { Prelude.Nil = 0 {}, `Prelude.::` = 1 { head: ptr, tail: ptr } }

fn `Cirka.Base.++`(xs: ptr @owned, ys: ptr @owned) -> ptr {
entry:
  switch xs { Prelude.List.Prelude.Nil => nil, `Prelude.List.Prelude.::` => cons }
nil:
  drop xs
  ret ys
cons:
  let h = proj xs `Prelude.List.Prelude.::.head`
  let t = proj xs `Prelude.List.Prelude.::.tail`
  dup h
  dup t
  drop xs
  let r = call `Cirka.Base.++`(t, ys)
  let c = alloc `Prelude.List.Prelude.::`(h, r)
  ret c
}
"#;
    let m = parse(FileId(0), src).unwrap_or_else(|e| panic!("{}", e.message));
    let errs = verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", verify::render_errors(&errs));
    assert_eq!(print_module(&m), src);
    assert_eq!(print::name("List.Cons"), "List.Cons");
    assert_eq!(print::name("a`b\\c"), "`a\\`b\\\\c`");
    // An escaped name reads back.
    let odd = src.replace("`Cirka.Base.++`", "`a\\`b\\\\c`");
    let m = parse(FileId(0), &odd).unwrap_or_else(|e| panic!("{}", e.message));
    assert_eq!(m.funcs[0].name, "a`b\\c");
    assert_eq!(print_module(&m), odd);
    let e = parse(FileId(0), "fn `f(x: i64) -> i64 {\nentry:\n  ret x\n}\n").unwrap_err();
    assert!(
        e.message.contains("unterminated quoted name"),
        "{}",
        e.message
    );
    // Variables and blocks that share a name (as the frontends make them)
    // are told apart.
    let mut m = parse(FileId(0), src).unwrap();
    let f = &mut m.funcs[0];
    let ys = f.params[1].var;
    f.var_names[ys.0 as usize] = "xs".into();
    f.blocks[2].label = "nil".into();
    let text = print_module(&m);
    assert!(
        text.contains("(xs: ptr @owned, xs%1: ptr @owned)"),
        "{text}"
    );
    assert!(
        text.contains("=> nil%1 }") && text.contains("\nnil%1:\n"),
        "{text}"
    );
    let m2 = parse(FileId(0), &text).unwrap_or_else(|e| panic!("{}\n{text}", e.message));
    assert_eq!(print_module(&m2), text);
}

#[test]
fn verifier_accepts_design_example() {
    let m = parse(FileId(0), MAP_EXAMPLE).unwrap();
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
}

fn interp(src: &str) -> Result<crate::interp::RunResult, String> {
    let m = parse(FileId(0), src).unwrap();
    crate::interp::run(&m, b"", 1_000_000)
}

#[test]
fn interp_detects_double_free() {
    let e = interp("type B { B = 0 { v: i64 } }\nfn main() -> i64 { entry: let b = alloc B.B(1) drop b drop b ret 0 }").unwrap_err();
    assert!(e.contains("double free"), "{e}");
}

#[test]
fn interp_detects_use_after_free() {
    let e = interp("type B { B = 0 { v: i64 } }\nfn main() -> i64 { entry: let b = alloc B.B(1) drop b let v = proj b B.B.v ret v }").unwrap_err();
    assert!(e.contains("use after free"), "{e}");
}

#[test]
fn interp_reports_leaks_and_stats() {
    let r = interp("type B { B = 0 { v: i64 } }\nfn main() -> i64 { entry: let b = alloc B.B(1) let c = alloc B.B(2) drop c ret 0 }").unwrap();
    assert_eq!(r.leaked, 1);
    assert_eq!(r.stats.allocs, 2);
    assert_eq!(r.stats.frees, 1);
}

#[test]
fn interp_counts_executed_instructions() {
    // Every executed instruction and terminator is a step (FEAT-0061): the
    // loop runs its block (2 instructions and a switch) 3 times, then the
    // exit block's `ret`; `entry` jumps once.
    let r = interp(
        "fn main() -> i64 {
entry:
  jump body(3)
body(n: i64):
  let m = prim sub(n, 1)
  let z = prim eq(m, 0)
  switch z { 0 => again, default => out }
again:
  jump body(m)
out:
  ret 0
}",
    )
    .unwrap();
    // entry: 1; body: 3 × 3; again: 2 × 1; out: 1.
    assert_eq!(r.stats.steps, 1 + 9 + 2 + 1, "{:?}", r.stats);
}

#[test]
fn interp_reuse_map_has_no_new_allocations() {
    let src = format!(
        "{MAP_EXAMPLE}\nextern fn cirka_write_i64(i64) -> void
fn id(x: ptr @owned) -> ptr {{ entry: ret x }}
fn main() -> i64 {{
entry:
  let n = alloc List.Nil()
  let a = alloc List.Cons(n, n)
  let b = alloc List.Cons(n, a)
  let f = mkclosure id()
  let r = call map(f, b)
  drop r
  ret 0
}}"
    );
    let r = interp(&src).unwrap();
    // 2 cells + 1 closure; map reuses both cells in place.
    assert_eq!(r.stats.allocs, 3, "{:?}", r.stats);
    assert_eq!(r.stats.reuses, 2);
    assert_eq!(r.leaked, 0);
}

/// BUG-0036: a field that is only read is dup'ed at the match when a
/// sibling field is consumed, so the matched object dies at the match and
/// the in-place update of the sibling does not copy it.
#[test]
fn perceus_drops_the_matched_object_before_updating_its_field() {
    let src = include_str!("../../../tests/mir/perceus/sibling_fields.mir");
    let mut m = parse(FileId(0), src).unwrap();
    crate::perceus::run(&mut m);
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!(r.stdout, "8 0\n8 8\n17 8\n");
    assert_eq!(r.leaked, 0);
    assert_eq!(r.stats.array_copies, 0, "{}", print_module(&m));
}

#[test]
fn c_signatures_round_trip_and_run() {
    let src = "extern fn abs(i64) -> i64 as c(i32) -> i32\n\
               extern fn ldexpf(f64, i64) -> f64 as c(f32, i32) -> f32\n\
               extern fn cirka_write_i64(i64) -> void\n\
               fn main() -> i64 {\n\
               entry:\n\
               let a = extern abs(-5)\n\
               let _ = extern cirka_write_i64(a)\n\
               ret 0\n\
               }\n";
    let m = parse(FileId(0), src).unwrap();
    let d = m.extern_decl("ldexpf").unwrap();
    assert_eq!(
        d.c_sig.as_ref().unwrap().params,
        vec![
            crate::CType::Scalar(crate::CTy::F32),
            crate::CType::Scalar(crate::CTy::I32)
        ]
    );
    let printed = print_module(&m);
    assert!(printed.contains("as c(f32, i32) -> f32"), "{printed}");
    let again = parse(FileId(0), &printed).unwrap();
    assert_eq!(strip_spans(m.clone()), strip_spans(again));
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!(r.stdout, "5");
}

// ---- multiple results (FEAT-0065) ----

const MULTI: &str = "type Box { B = 0 { v: i64 } }

fn pair(x: ptr @borrowed, n: i64) -> (ptr, i64) {
entry:
  let v = proj x Box.B.v
  let b = alloc Box.B(n)
  ret (b, v)
}

fn again(x: ptr @borrowed, n: i64) -> (ptr, i64) {
entry:
  let (b, v) = call pair(x, n)
  ret (b, v)
}

fn main() -> i64 {
entry:
  let a = alloc Box.B(3)
  let (b, v) = call again(a, 4)
  drop a
  let w = proj b Box.B.v
  drop b
  let r = prim add(v, w)
  ret r
}
";

fn verify_errors(src: &str) -> String {
    let m = parse(FileId(0), src).unwrap_or_else(|e| panic!("{}", e.message));
    crate::verify::render_errors(&crate::verify::verify_module(&m))
}

#[test]
fn multiple_results_round_trip_and_run() {
    let m = parse(FileId(0), MULTI).unwrap();
    let f = m.func("pair").unwrap();
    assert_eq!(f.rets, vec![Ty::Ptr, Ty::I64]);
    assert_eq!(f.results(), &[Ty::Ptr, Ty::I64]);
    assert!(f.is_multi());
    assert_eq!(m.func("main").unwrap().results(), &[Ty::I64]);
    let printed = print_module(&m);
    assert!(printed.contains("fn pair(x: ptr @borrowed, n: i64) -> (ptr, i64) {"));
    assert!(
        printed.contains("let (b, v) = call pair(x, n)"),
        "{printed}"
    );
    assert!(printed.contains("ret (b, v)"), "{printed}");
    let again = parse(FileId(0), &printed).unwrap();
    assert_eq!(strip_spans(m.clone()), strip_spans(again));
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!(r.exit_code, 7);
    assert_eq!(r.leaked, 0);
    // Perceus from scratch gives the same result.
    let mut m2 = m.clone();
    crate::perceus::strip_rc(&mut m2);
    crate::perceus::run(&mut m2);
    let errs = crate::verify::verify_module(&m2);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    let r = crate::interp::run(&m2, b"", 1_000_000).unwrap();
    assert_eq!((r.exit_code, r.leaked), (7, 0));
}

#[test]
fn multiple_results_parse_errors() {
    let e = parse(FileId(0), "fn f() -> () { entry: ret 1 }").unwrap_err();
    assert!(e.message.contains("at least one type"), "{}", e.message);
    let e = parse(
        FileId(0),
        "fn f() -> i64 { entry: let (a, b) = call g() ret a }",
    )
    .unwrap_err();
    assert!(e.message.contains("unknown function `g`"), "{}", e.message);
}

#[test]
fn verifier_rejects_wrong_multiple_results() {
    let pair = "fn pair(n: i64) -> (ptr, i64) {
entry:
  let s = lit \"s\"
  ret (s, n)
}
";
    let main0 = "fn main() -> i64 { entry: ret 0 }";
    // Wrong arity of the binding.
    let e = verify_errors(&format!(
        "{pair}fn main() -> i64 {{ entry: let (a, b, c) = call pair(1) drop a ret b }}"
    ));
    assert!(e.contains("returns 2 values, but 3 variables"), "{e}");
    // A single binding of a multi-result call and vice versa.
    let e = verify_errors(&format!(
        "{pair}fn main() -> i64 {{ entry: let a = call pair(1) drop a ret 0 }}"
    ));
    assert!(
        e.contains("`pair` returns (ptr, i64); bind it with `let (..) = call`"),
        "{e}"
    );
    let e = verify_errors(
        "fn one() -> i64 { entry: ret 1 }
fn main() -> i64 { entry: let (a, b) = call one() ret a }",
    );
    assert!(e.contains("returns a single value"), "{e}");
    // `ret` arity and types.
    let e = verify_errors(&format!(
        "fn f(n: i64) -> (ptr, i64) {{ entry: ret (n, n) }}\n{main0}"
    ));
    assert!(e.contains("`n` has type i64, expected ptr"), "{e}");
    let e = verify_errors(&format!(
        "fn f(n: i64) -> (i64, i64) {{ entry: ret (n, n, n) }}\n{main0}"
    ));
    assert!(
        e.contains("`ret` of 3 values in a function returning 2"),
        "{e}"
    );
    let e = verify_errors(&format!(
        "fn f(n: i64) -> (i64, i64) {{ entry: ret n }}\n{main0}"
    ));
    assert!(
        e.contains("`ret` of one value in a function returning (i64, i64)"),
        "{e}"
    );
    let e = verify_errors(&format!(
        "fn f(n: i64) -> i64 {{ entry: ret (n, n) }}\n{main0}"
    ));
    assert!(
        e.contains("`ret (..)` in a function returning a single value"),
        "{e}"
    );
    // Tail calls need the same result types.
    let e = verify_errors(&format!(
        "{pair}fn g(n: i64) -> (i64, ptr) {{ entry: tailcall pair(n) }}\n{main0}"
    ));
    assert!(
        e.contains("tail call to `pair` returning (ptr, i64) from a function returning (i64, ptr)"),
        "{e}"
    );
    // Results are owned: they must be consumed exactly once.
    let e = verify_errors(&format!(
        "{pair}fn main() -> i64 {{ entry: let (a, b) = call pair(1) ret b }}"
    ));
    assert!(e.contains("owned `a` is not consumed"), "{e}");
    let e = verify_errors(&format!(
        "{pair}fn main() -> i64 {{ entry: let (a, b) = call pair(1) drop a drop a ret b }}"
    ));
    assert!(e.contains("`a` is consumed more than once"), "{e}");
    let e = verify_errors(&format!(
        "{pair}fn h(n: i64) -> (ptr, i64) {{ entry: let (a, b) = call pair(n) drop a ret (a, b) }}\n{main0}"
    ));
    assert!(e.contains("`a` is consumed more than once"), "{e}");
    // Closures and thunks return one value.
    let e = verify_errors(&format!(
        "{pair}fn main() -> i64 {{ entry: let t = mkthunk pair(1) drop t ret 0 }}"
    ));
    assert!(e.contains("thunk function `pair` must return ptr"), "{e}");
}

#[test]
fn one_result_tuples() {
    // A tuple of one result (FEAT-0081): `-> (ptr)`, `let (x) = call`,
    // `ret (x)`. It is not interchangeable with a single result: the
    // element may be a thunk, and LLVM returns it in a struct.
    let one = "type Int { I = 0 { v: i64 } }
fn one(n: i64) -> (ptr) {
entry:
  let x = alloc Int.I(n)
  ret (x)
}
";
    let src = format!(
        "{one}fn main() -> i64 {{
entry:
  let (a) = call one(7)
  let v = proj a Int.I.v
  drop a
  ret v
}}
"
    );
    let m = parse(FileId(0), &src).unwrap();
    let f = m.func("one").unwrap();
    assert!(f.is_multi());
    assert_eq!(f.results(), &[Ty::Ptr]);
    let printed = print_module(&m);
    assert!(printed.contains("fn one(n: i64) -> (ptr) {"), "{printed}");
    assert!(printed.contains("let (a) = call one(7)"), "{printed}");
    assert!(printed.contains("ret (x)"), "{printed}");
    let again = parse(FileId(0), &printed).unwrap();
    assert_eq!(strip_spans(m.clone()), strip_spans(again));
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!((r.exit_code, r.leaked), (7, 0));
    let main0 = "fn main() -> i64 { entry: ret 0 }";
    // Bound as a single result.
    let e = verify_errors(&format!(
        "{one}fn main() -> i64 {{ entry: let a = call one(1) drop a ret 0 }}"
    ));
    assert!(
        e.contains("`one` returns (ptr); bind it with `let (..) = call`"),
        "{e}"
    );
    // A tail call between a single result and a tuple of one.
    let e = verify_errors(&format!(
        "{one}fn g(n: i64) -> ptr {{ entry: tailcall one(n) }}\n{main0}"
    ));
    assert!(
        e.contains("tail call to `one` returning (ptr) from a function returning ptr"),
        "{e}"
    );
    // `ret x` in a function returning a tuple of one.
    let e = verify_errors(&format!(
        "{one}fn g(x: ptr @owned) -> (ptr) {{ entry: ret x }}\n{main0}"
    ));
    assert!(
        e.contains("`ret` of one value in a function returning (ptr)"),
        "{e}"
    );
    // Thunks return one value, not a tuple.
    let e = verify_errors(&format!(
        "{one}fn main() -> i64 {{ entry: let t = mkthunk one(1) drop t ret 0 }}"
    ));
    assert!(e.contains("thunk function `one` must return ptr"), "{e}");
}

const UNIQUE_LOOP: &str = r#"
extern fn cirka_write_i64(i64) -> void

fn fill(a: ptr @owned, i: i64, n: i64) -> ptr {
entry:
  let d = prim ge(i, n)
  switch d { 0 => body, default => done }
done:
  ret a
body:
  let x = prim bytes_get_i64(a, i)
  let c = prim bytes_unique(a)
  let y = prim add(x, i)
  let s = prim bytes_set_i64(c, i, y)
  let j = prim add(i, 1)
  tailcall fill(c, j, n)
}

fn main() -> i64 {
entry:
  let a = prim bytes_new(32)
  dup a
  let b = call fill(a, 0, 4)
  let s1 = prim bytes_get_i64(a, 3)
  let s2 = prim bytes_get_i64(b, 3)
  drop a
  drop b
  let _ = extern cirka_write_i64(s1)
  let _ = extern cirka_write_i64(s2)
  ret 0
}
"#;

#[test]
fn unique_loops_are_specialized() {
    let before = parse(FileId(0), UNIQUE_LOOP).unwrap();
    let mut m = before.clone();
    assert_eq!(crate::uniq::specialize_loops(&mut m).len(), 1);
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    let printed = print_module(&m);
    let f = m.func("fill").unwrap();
    // The original checks once and continues in the specialized function.
    assert!(printed.contains("tailcall fill$u(c, j, n)"), "{printed}");
    let u = m.func("fill$u").unwrap();
    assert_eq!(u.params, f.params);
    let text = print_module(&Module {
        funcs: vec![u.clone()],
        ..before.clone()
    });
    assert!(!text.contains("bytes_unique"), "{text}");
    assert!(text.contains("tailcall fill$u(a, j, n)"), "{text}");
    // Same output and allocations (one copy of the shared array), and the
    // interpreter's check that stores go to unique arrays passes.
    let r0 = crate::interp::run(&before, b"", 1_000_000).unwrap();
    let r1 = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!(r0.stdout, r1.stdout);
    assert_eq!(r0.stats.allocs, 2);
    assert_eq!(r1.stats.allocs, 2);
    assert_eq!(r1.leaked, 0);
}

#[test]
fn unique_loops_keep_checks_of_shared_values() {
    // The checked array is shared before the next iteration: not specialized.
    let src = UNIQUE_LOOP.replace(
        "  tailcall fill(c, j, n)",
        "  dup c\n  drop c\n  tailcall fill(c, j, n)",
    );
    let mut m = parse(FileId(0), &src).unwrap();
    assert_eq!(crate::uniq::specialize_loops(&mut m).len(), 0);
    // Paths that meet in a block: one of them shares the array, so nothing
    // is known afterwards, in whichever order the analysis visits them.
    for (zero, other) in [("clean", "dirty"), ("dirty", "clean")] {
        let src = UNIQUE_LOOP.replace(
            "  tailcall fill(c, j, n)",
            &format!(
                "  switch i {{ 0 => {zero}, default => {other} }}
clean:
  jump next()
dirty:
  dup c
  drop c
  jump next()
next:
  tailcall fill(c, j, n)"
            ),
        );
        let mut m = parse(FileId(0), &src).unwrap();
        assert_eq!(
            crate::uniq::specialize_loops(&mut m).len(),
            0,
            "{zero} first"
        );
    }
    // The checked array moves to another parameter: the next iteration
    // checks the other array, which nothing is known about.
    let src = "fn rot(a: ptr @owned, b: ptr @owned, i: i64) -> i64 {
entry:
  let d = prim ge(i, 4)
  switch d { 0 => body, default => done }
done:
  drop a
  drop b
  ret 0
body:
  let c = prim bytes_unique(a)
  let s = prim bytes_set_i64(c, 0, i)
  let j = prim add(i, 1)
  tailcall rot(b, c, j)
}
fn main() -> i64 {
entry:
  let a = prim bytes_new(8)
  dup a
  let r = call rot(a, a, 0)
  ret r
}";
    let mut m = parse(FileId(0), src).unwrap();
    assert_eq!(crate::uniq::specialize_loops(&mut m).len(), 0);
    assert!(crate::interp::run(&m, b"", 1_000_000).is_ok());
    // In-place reads keep it unique.
    let src = UNIQUE_LOOP.replace(
        "  let c = prim bytes_unique(a)\n",
        "  let c = prim bytes_unique(a)\n  let k = prim bytes_len(c)\n",
    );
    let mut m = parse(FileId(0), &src).unwrap();
    assert_eq!(crate::uniq::specialize_loops(&mut m).len(), 1);
    // Only unchecked parameters reach the tail call: nothing is known.
    let src = UNIQUE_LOOP
        .replace("  let c = prim bytes_unique(a)\n", "")
        .replace("bytes_set_i64(c, i, y)", "bytes_get_i64(a, i)")
        .replace("tailcall fill(c, j, n)", "tailcall fill(a, j, n)");
    let mut m = parse(FileId(0), &src).unwrap();
    assert_eq!(crate::uniq::specialize_loops(&mut m).len(), 0);
}

/// A loop with all three routes: `skip` passes the array unchecked, `plain`
/// passes it checked, and `keep` shares it. `a` starts shared with `saved`.
const UNIQUE_ROUTES: &str = r#"
extern fn cirka_write_i64(i64) -> void

fn run(a: ptr @owned, saved: ptr @owned, i: i64, n: i64) -> i64 {
entry:
  let d = prim ge(i, n)
  switch d { 0 => body, default => done }
done:
  let x = prim bytes_get_i64(a, 0)
  let y = prim bytes_get_i64(saved, 0)
  drop a
  drop saved
  let h = prim mul(x, 100)
  let r = prim add(h, y)
  ret r
body:
  let j = prim add(i, 1)
  let w = prim lt(i, 1)
  switch w { 0 => write, default => skip }
skip:
  tailcall run(a, saved, j, n)
write:
  let c = prim bytes_unique(a)
  let s = prim bytes_set_i64(c, 0, i)
  let e = prim eq(i, 2)
  switch e { 0 => plain, default => keep }
plain:
  tailcall run(c, saved, j, n)
keep:
  drop saved
  dup c
  tailcall run(c, c, j, n)
}

fn main() -> i64 {
entry:
  let a = prim bytes_new(8)
  dup a
  let r = call run(a, a, 0, 5)
  let _ = extern cirka_write_i64(r)
  ret 0
}
"#;

#[test]
fn unique_loops_enter_and_leave_the_specialized_function() {
    let before = parse(FileId(0), UNIQUE_ROUTES).unwrap();
    let mut m = before.clone();
    assert_eq!(crate::uniq::specialize_loops(&mut m).len(), 1);
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    let text = |name: &str| {
        print_module(&Module {
            funcs: vec![m.func(name).unwrap().clone()],
            ..before.clone()
        })
    };
    // The original only enters `run$u` with a checked array.
    let f = text("run");
    assert!(f.contains("tailcall run(a, saved, j, n)"), "{f}");
    assert!(f.contains("tailcall run$u(c, saved, j, n)"), "{f}");
    assert!(f.contains("tailcall run(c, c, j, n)"), "{f}");
    // `run$u` loops while the array is unique and leaves once it is shared.
    let u = text("run$u");
    assert!(!u.contains("bytes_unique"), "{u}");
    assert_eq!(
        u.matches("tailcall run$u(a, saved, j, n)").count(),
        2,
        "{u}"
    );
    assert!(u.contains("tailcall run(a, a, j, n)"), "{u}");
    // i = 0 skips, 1 copies the shared array, 2 is saved and shared, 3 copies
    // again, 4 writes in place: a[0] = 4 and saved[0] = 2.
    let r0 = crate::interp::run(&before, b"", 1_000_000).unwrap();
    let r1 = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!(r1.stdout, "402");
    assert_eq!(r0.stdout, r1.stdout);
    assert_eq!(r0.stats.allocs, 3);
    assert_eq!(r1.stats.allocs, 3);
    assert_eq!(r1.leaked, 0);
}

// ---- FEAT-0069: bounds checks hoisted to the loop entry ----

/// Runs `hoist_checks` on `src` and checks that the result passes the
/// verifier and runs like the original in the interpreter, which faults
/// when an unchecked access is out of bounds (a wrong proof). Returns the
/// versioned module.
fn hoisted(src: &str, versioned: usize) -> Module {
    let before = parse(FileId(0), src).unwrap();
    let mut m = before.clone();
    let n = crate::bounds::hoist_checks(&mut m);
    let text = print_module(&m);
    assert_eq!(n, versioned, "{text}");
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    let r0 = crate::interp::run(&before, b"", 1_000_000).unwrap();
    let r1 = crate::interp::run(&m, b"", 1_000_000).unwrap_or_else(|e| panic!("{e}\n{text}"));
    assert_eq!(r0.stdout, r1.stdout, "{text}");
    assert_eq!(r0.stderr, r1.stderr, "{text}");
    assert_eq!(r0.exit_code, r1.exit_code);
    assert_eq!(r0.stats.allocs, r1.stats.allocs);
    assert_eq!(r0.leaked, r1.leaked);
    m
}

/// The precondition of `name` in `src`, sorted.
fn precondition(src: &str, name: &str) -> Vec<String> {
    let m = parse(FileId(0), src).unwrap();
    let mut pre = crate::bounds::precondition_of(m.func(name).unwrap()).unwrap_or_default();
    pre.sort();
    pre
}

fn func_text(m: &Module, name: &str) -> String {
    print_module(&Module {
        funcs: vec![m.func(name).unwrap().clone()],
        ..m.clone()
    })
}

/// The accesses in `text`: (unchecked, checked).
fn accesses(text: &str) -> (usize, usize) {
    let mut n = (0, 0);
    for p in Prim::ALL {
        if crate::bounds::is_access(*p) {
            let k = text.matches(&format!("prim {}(", p.name())).count();
            if p.is_unchecked() {
                n.0 += k;
            } else {
                n.1 += k;
            }
        }
    }
    n
}

const BOUNDS_FILL: &str = r#"
extern fn cirka_write_i64(i64) -> void

fn fin(a: ptr @owned) -> ptr {
entry:
  ret a
}

fn fill(n: i64, a: ptr @owned, i: i64) -> ptr {
entry:
  let d = prim ge(i, n)
  switch d { 0 => body, default => done }
done:
  tailcall fin(a)
body:
  let k = prim mul(i, 3)
  let s = prim bytes_set_i64(a, i, k)
  let j = prim add(i, 1)
  tailcall fill(n, a, j)
}

fn main() -> i64 {
entry:
  let a = prim bytes_new(32)
  let b = call fill(N, a, I)
  let x = prim bytes_get_i64(b, 3)
  drop b
  let _ = extern cirka_write_i64(x)
  ret 0
}
"#;

#[test]
fn bounds_checks_move_to_the_loop_entry() {
    let src = BOUNDS_FILL.replace("fill(N, a, I)", "fill(4, a, 0)");
    let m = parse(FileId(0), &src).unwrap();
    assert_eq!(
        crate::bounds::precondition_of(m.func("fill").unwrap()),
        Some(vec!["i >= 0".to_string(), "n <= words(a)".to_string()])
    );
    let m = hoisted(&src, 1);
    // `fill` tests the precondition once and continues in `fill$b`, which
    // stays there without checks.
    let f = func_text(&m, "fill");
    assert!(f.contains("tailcall fill$b(n, a, i)"), "{f}");
    assert!(f.contains("tailcall fill(n, a, j)"), "{f}");
    assert_eq!(accesses(&f), (0, 1), "{f}");
    let b = func_text(&m, "fill$b");
    assert!(b.contains("prim bytes_set_i64_unchecked(a, i, k)"), "{b}");
    assert!(b.contains("tailcall fill$b(n, a, j)"), "{b}");
    // Other tail calls stay.
    assert!(b.contains("tailcall fin(a)"), "{b}");
    assert_eq!(accesses(&b), (1, 0), "{b}");
    assert_eq!(crate::interp::run(&m, b"", 1_000_000).unwrap().stdout, "9");
    // The same loop with other guards: `i < n` continuing in the default
    // arm, and stopping at `i == n` (then `i <= n` is needed too).
    for (guard, want) in [
        (
            "  let d = prim lt(i, n)\n  switch d { 0 => done, default => body }",
            vec!["i >= 0", "n <= words(a)"],
        ),
        (
            "  let d = prim eq(i, n)\n  switch d { 0 => body, default => done }",
            vec!["i <= n", "i >= 0", "n <= words(a)"],
        ),
        (
            "  let d = prim ge(i, n)\n  switch d { 1 => done, default => body }",
            vec!["i >= 0", "n <= words(a)"],
        ),
    ] {
        let src = src.replace(
            "  let d = prim ge(i, n)\n  switch d { 0 => body, default => done }",
            guard,
        );
        assert_eq!(precondition(&src, "fill"), want, "{guard}");
        let m = hoisted(&src, 1);
        assert_eq!(accesses(&func_text(&m, "fill$b")), (1, 0), "{guard}");
    }
    // The precondition holds, or fails on entry (more elements than the
    // array has, a negative start): the original checks report the same
    // panic as before.
    for (args, out) in [
        ("fill(2, a, 0)", Some("0")),
        ("fill(0, a, 7)", Some("0")),
        ("fill(5, a, 0)", None),
        ("fill(4, a, -1)", None),
    ] {
        let m = hoisted(&BOUNDS_FILL.replace("fill(N, a, I)", args), 1);
        let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
        match out {
            Some(o) => assert_eq!(r.stdout, o, "{args}"),
            None => assert_eq!(r.stderr, "panic: index out of bounds\n", "{args}"),
        }
    }
}

/// The partition loop of quicksort: `a[i]` is in bounds because `i <= j`
/// and `j < hi` on the path to it, and `hi < len(a)`.
const BOUNDS_PARTITION: &str = r#"
extern fn cirka_write_i64(i64) -> void

fn part(hi: i64, x: i64, a: ptr @owned, i: i64, j: i64) -> (ptr, i64) {
entry:
  let d = prim ge(j, hi)
  switch d { 0 => body, default => done }
body:
  let v = prim bytes_get_i64(a, j)
  let l = prim lt(v, x)
  switch l { 0 => skip, default => swap }
skip:
  let j1 = prim add(j, 1)
  tailcall part(hi, x, a, i, j1)
swap:
  let ai = prim bytes_get_i64(a, i)
  let aj = prim bytes_get_i64(a, j)
  let s1 = prim bytes_set_i64(a, i, aj)
  let s2 = prim bytes_set_i64(a, j, ai)
  let i1 = prim add(i, 1)
  let j2 = prim add(j, 1)
  tailcall part(hi, x, a, i1, j2)
done:
  let bi = prim bytes_get_i64(a, i)
  let bh = prim bytes_get_i64(a, hi)
  let s3 = prim bytes_set_i64(a, i, bh)
  let s4 = prim bytes_set_i64(a, hi, bi)
  ret (a, i)
}

fn main() -> i64 {
entry:
  let a = prim bytes_new(64)
  let w0 = prim bytes_set_i64(a, 0, 5)
  let w1 = prim bytes_set_i64(a, 1, 2)
  let w2 = prim bytes_set_i64(a, 2, 8)
  let w3 = prim bytes_set_i64(a, 3, 1)
  let w4 = prim bytes_set_i64(a, 4, 9)
  let w5 = prim bytes_set_i64(a, 5, 3)
  let w6 = prim bytes_set_i64(a, 6, 7)
  let w7 = prim bytes_set_i64(a, 7, 4)
  let (b, k) = call part(HI, 4, a, LO, LO)
  let _ = extern cirka_write_i64(k)
  let r0 = prim bytes_get_i64(b, 0)
  let _ = extern cirka_write_i64(r0)
  let r1 = prim bytes_get_i64(b, 1)
  let _ = extern cirka_write_i64(r1)
  let r2 = prim bytes_get_i64(b, 2)
  let _ = extern cirka_write_i64(r2)
  let r3 = prim bytes_get_i64(b, 3)
  let _ = extern cirka_write_i64(r3)
  let r4 = prim bytes_get_i64(b, 4)
  let _ = extern cirka_write_i64(r4)
  let r5 = prim bytes_get_i64(b, 5)
  let _ = extern cirka_write_i64(r5)
  let r6 = prim bytes_get_i64(b, 6)
  let _ = extern cirka_write_i64(r6)
  let r7 = prim bytes_get_i64(b, 7)
  let _ = extern cirka_write_i64(r7)
  drop b
  ret 0
}
"#;

#[test]
fn bounds_checks_use_relations_of_the_loop_variables() {
    let src = BOUNDS_PARTITION.replace("HI", "7").replace("LO", "0");
    let m = parse(FileId(0), &src).unwrap();
    let pre = crate::bounds::precondition_of(m.func("part").unwrap()).unwrap();
    assert!(pre.contains(&"i <= j".to_string()), "{pre:?}");
    let m = hoisted(&src, 1);
    let b = func_text(&m, "part$b");
    assert_eq!(accesses(&b), (9, 0), "{b}");
    // Pivot 4 ends at index 3.
    assert_eq!(
        crate::interp::run(&m, b"", 1_000_000).unwrap().stdout,
        "321349875"
    );
    // `hi` past the end, a negative start.
    for (hi, lo) in [("8", "0"), ("7", "-1")] {
        let src = BOUNDS_PARTITION.replace("HI", hi).replace("LO", lo);
        let m = hoisted(&src, 1);
        let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
        assert_eq!(r.stderr, "panic: index out of bounds\n", "{hi} {lo}");
    }
}

/// The inner loop of n-body: fields at `7 * i + k` of five bodies, so the
/// array needs at least 35 elements.
const BOUNDS_BODIES: &str = r#"
extern fn cirka_write_f64(f64) -> void

fn mv(a: ptr @owned, i: i64) -> ptr {
entry:
  let d = prim ge(i, 5)
  switch d { 0 => body, default => done }
done:
  ret a
body:
  let b = prim mul(i, 7)
  let x = prim bytes_get_f64(a, b)
  let k = prim add(b, 6)
  let v = prim bytes_get_f64(a, k)
  let y = prim fadd(x, v)
  let s = prim bytes_set_f64(a, b, y)
  let j = prim add(i, 1)
  tailcall mv(a, j)
}

fn main() -> i64 {
entry:
  let a = prim bytes_new(BYTES)
  let w = prim bytes_set_f64(a, 27, 1.5)
  let b = call mv(a, 0)
  let r = prim bytes_get_f64(b, 21)
  drop b
  let _ = extern cirka_write_f64(r)
  ret 0
}
"#;

#[test]
fn bounds_checks_use_constant_lengths() {
    let src = BOUNDS_BODIES.replace("BYTES", "280");
    let m = parse(FileId(0), &src).unwrap();
    assert_eq!(
        crate::bounds::precondition_of(m.func("mv").unwrap()),
        Some(vec!["i >= 0".to_string(), "words(a) >= 35".to_string()])
    );
    let m = hoisted(&src, 1);
    assert_eq!(accesses(&func_text(&m, "mv$b")), (3, 0));
    assert_eq!(
        crate::interp::run(&m, b"", 1_000_000).unwrap().stdout,
        "1.5"
    );
    // 34 elements: the last body reads past the end.
    let m = hoisted(&BOUNDS_BODIES.replace("BYTES", "272"), 1);
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!(r.stderr, "panic: index out of bounds\n");
    // Inside `i < 6`, `2 * i < 10` bounds `i` by `9 / 2`, rounded down, so
    // `a[i + 4]` needs 9 elements.
    let scaled = r#"
extern fn cirka_write_i64(i64) -> void
fn sc(a: ptr @borrowed, i: i64, acc: i64) -> i64 {
entry:
  let d = prim ge(i, 6)
  switch d { 0 => body, default => done }
done:
  ret acc
body:
  let e = prim mul(i, 2)
  let f = prim lt(e, 10)
  switch f { 0 => skip, default => read }
read:
  let k = prim add(i, 4)
  let x = prim bytes_get_i64(a, k)
  let acc1 = prim add(acc, x)
  let j = prim add(i, 1)
  tailcall sc(a, j, acc1)
skip:
  let j2 = prim add(i, 1)
  tailcall sc(a, j2, acc)
}
fn main() -> i64 {
entry:
  let a = prim bytes_new(BYTES)
  let w = prim bytes_set_i64(a, 4, 3)
  let r = call sc(a, 0, 0)
  drop a
  let _ = extern cirka_write_i64(r)
  ret 0
}
"#;
    let src = scaled.replace("BYTES", "72");
    assert_eq!(precondition(&src, "sc"), vec!["i >= 0", "words(a) >= 9"]);
    let m = hoisted(&src, 1);
    assert_eq!(crate::interp::run(&m, b"", 1_000_000).unwrap().stdout, "3");
    let m = hoisted(&scaled.replace("BYTES", "64"), 1);
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!(r.stderr, "panic: index out of bounds\n");
    // Constant indices: the passed check of `a[5]` does not prove `a[6]`.
    let fixed = r#"
extern fn cirka_write_i64(i64) -> void
fn two(a: ptr @borrowed, i: i64, acc: i64) -> i64 {
entry:
  let d = prim ge(i, 3)
  switch d { 0 => body, default => done }
done:
  ret acc
body:
  let x = prim bytes_get_i64(a, 5)
  let y = prim bytes_get_i64(a, 6)
  let s = prim add(x, y)
  let acc1 = prim add(acc, s)
  let j = prim add(i, 1)
  tailcall two(a, j, acc1)
}
fn main() -> i64 {
entry:
  let a = prim bytes_new(BYTES)
  let w = prim bytes_set_i64(a, 5, 2)
  let r = call two(a, 0, 0)
  drop a
  let _ = extern cirka_write_i64(r)
  ret 0
}
"#;
    let src = fixed.replace("BYTES", "56");
    assert_eq!(precondition(&src, "two"), vec!["words(a) >= 7"]);
    let m = hoisted(&src, 1);
    assert_eq!(crate::interp::run(&m, b"", 1_000_000).unwrap().stdout, "6");
    let m = hoisted(&fixed.replace("BYTES", "48"), 1);
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!(r.stderr, "panic: index out of bounds\n");
}

const BOUNDS_REVERSE: &str = r#"
extern fn cirka_write_i64(i64) -> void

fn rev(a: ptr @owned, lo: i64, hi: i64) -> ptr {
entry:
  let d = prim ge(lo, hi)
  switch d { 0 => body, default => done }
done:
  ret a
body:
  let x = prim bytes_get_i64(a, lo)
  let y = prim bytes_get_i64(a, hi)
  let s = prim bytes_set_i64(a, lo, y)
  let t = prim bytes_set_i64(a, hi, x)
  let lo1 = prim add(lo, 1)
  let hi1 = prim sub(hi, 1)
  tailcall rev(a, lo1, hi1)
}

fn main() -> i64 {
entry:
  let a = prim bytes_new(32)
  let w = prim bytes_set_i64(a, 1, 7)
  let b = call rev(a, LO, HI)
  let r = prim bytes_get_i64(b, 2)
  drop b
  let _ = extern cirka_write_i64(r)
  ret 0
}
"#;

/// A step of a loop whose body the unrolling of literal loops (FEAT-0094)
/// made straight: `reads` reads and writes of the 35 words of `a` at
/// constant indices, then the next of `n` steps.
fn straight_loop(reads: usize, bytes: usize) -> String {
    let mut body = String::new();
    for k in 0..reads {
        let i = k * 13 % 35;
        body += &format!("  let x{k} = prim bytes_get_i64(a, {i})\n");
        body += &format!("  let y{k} = prim add(x{k}, {k})\n");
        body += &format!("  let s{k} = prim bytes_set_i64(a, {i}, y{k})\n");
    }
    format!(
        r#"
extern fn cirka_write_i64(i64) -> void

fn steps(n: i64, a: ptr @owned) -> ptr {{
entry:
  let d = prim le(n, 0)
  switch d {{ 0 => body, default => done }}
done:
  ret a
body:
{body}  let m = prim sub(n, 1)
  tailcall steps(m, a)
}}

fn main() -> i64 {{
entry:
  let a = prim bytes_new({bytes})
  let b = call steps(3, a)
  let x = prim bytes_get_i64(b, 34)
  drop b
  let _ = extern cirka_write_i64(x)
  ret 0
}}
"#
    )
}

/// The checks of a loop body larger than the 500 instructions the analysis
/// used to take move to the entry too (FEAT-0098: one step of bench/n-body
/// unrolled is 530 instructions; the checks left in it kept LLVM from
/// pairing the square roots of the bodies).
#[test]
fn bounds_checks_of_a_large_straight_loop_move_to_the_entry() {
    let src = straight_loop(200, 280);
    assert!(src.matches("prim ").count() > 600);
    assert_eq!(precondition(&src, "steps"), vec!["words(a) >= 35"]);
    let m = hoisted(&src, 1);
    assert_eq!(accesses(&func_text(&m, "steps$b")), (400, 0));
    // Word 34 is read and written by k = 8 + 35 j (13 k = 34 mod 35),
    // j = 0..5, each adding k, in each of the 3 steps.
    let expect: usize = (0..200).filter(|k| k * 13 % 35 == 34).sum::<usize>() * 3;
    assert_eq!(
        crate::interp::run(&m, b"", 10_000_000).unwrap().stdout,
        expect.to_string()
    );
    // 34 words: the checked loop runs and panics at the first access to
    // word 34, as before.
    let m = hoisted(&straight_loop(200, 272), 1);
    let r = crate::interp::run(&m, b"", 10_000_000).unwrap();
    assert_eq!(r.stderr, "panic: index out of bounds\n");
}

#[test]
fn bounds_checks_of_loops_from_both_ends() {
    let src = BOUNDS_REVERSE.replace("LO", "0").replace("HI", "3");
    let m = parse(FileId(0), &src).unwrap();
    assert_eq!(
        crate::bounds::precondition_of(m.func("rev").unwrap()),
        Some(vec!["lo >= 0".to_string(), "hi < words(a)".to_string()])
    );
    let m = hoisted(&src, 1);
    assert_eq!(accesses(&func_text(&m, "rev$b")), (4, 0));
    assert_eq!(crate::interp::run(&m, b"", 1_000_000).unwrap().stdout, "7");
    for (lo, hi) in [("0", "4"), ("-1", "3")] {
        let m = hoisted(&BOUNDS_REVERSE.replace("LO", lo).replace("HI", hi), 1);
        let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
        assert_eq!(r.stderr, "panic: index out of bounds\n", "{lo} {hi}");
    }
    // Counting down to 0: the guard `i >= 0` gives the lower bound.
    let down = r#"
extern fn cirka_write_i64(i64) -> void
fn down(a: ptr @borrowed, i: i64, acc: i64) -> i64 {
entry:
  let d = prim ge(i, 0)
  switch d { 0 => done, default => body }
done:
  ret acc
body:
  let x = prim bytes_get_i64(a, i)
  let acc1 = prim add(acc, x)
  let j = prim sub(i, 1)
  tailcall down(a, j, acc1)
}
fn main() -> i64 {
entry:
  let a = prim bytes_new(32)
  let w = prim bytes_set_i64(a, 0, 4)
  let r = call down(a, START, 0)
  drop a
  let _ = extern cirka_write_i64(r)
  ret 0
}
"#;
    let src = down.replace("START", "3");
    assert_eq!(precondition(&src, "down"), vec!["i < words(a)"]);
    let m = hoisted(&src, 1);
    assert_eq!(accesses(&func_text(&m, "down$b")), (1, 0));
    assert_eq!(crate::interp::run(&m, b"", 1_000_000).unwrap().stdout, "4");
    let m = hoisted(&down.replace("START", "4"), 1);
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!(r.stderr, "panic: index out of bounds\n");
}

#[test]
fn bounds_checks_without_a_proof_stay() {
    // An index read from the array: only the first access goes.
    let gather = r#"
extern fn cirka_write_i64(i64) -> void
fn gather(a: ptr @borrowed, i: i64, n: i64, acc: i64) -> i64 {
entry:
  let d = prim ge(i, n)
  switch d { 0 => body, default => done }
done:
  ret acc
body:
  let k = prim bytes_get_i64(a, i)
  let x = prim bytes_get_i64(a, k)
  let acc1 = prim add(acc, x)
  let j = prim add(i, 1)
  tailcall gather(a, j, n, acc1)
}
fn main() -> i64 {
entry:
  let a = prim bytes_new(32)
  let w0 = prim bytes_set_i64(a, 0, 1)
  let w1 = prim bytes_set_i64(a, 1, 2)
  let w2 = prim bytes_set_i64(a, 2, K)
  let w3 = prim bytes_set_i64(a, 3, 9)
  let r = call gather(a, 0, 3, 0)
  drop a
  let _ = extern cirka_write_i64(r)
  ret 0
}
"#;
    let m = hoisted(&gather.replace("K", "3"), 1);
    assert_eq!(accesses(&func_text(&m, "gather$b")), (1, 1));
    assert_eq!(crate::interp::run(&m, b"", 1_000_000).unwrap().stdout, "14");
    let m = hoisted(&gather.replace("K", "7"), 1);
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!(r.stderr, "panic: index out of bounds\n");
    // The same with an unnamed store (`let _ = ...`).
    let scatter = r#"
extern fn cirka_write_i64(i64) -> void
fn scatter(a: ptr @borrowed, i: i64, n: i64) -> i64 {
entry:
  let d = prim ge(i, n)
  switch d { 0 => body, default => done }
done:
  ret 0
body:
  let k = prim bytes_get_i64(a, i)
  let _ = prim bytes_set_i64(a, k, i)
  let j = prim add(i, 1)
  tailcall scatter(a, j, n)
}
fn main() -> i64 {
entry:
  let a = prim bytes_new(32)
  let w = prim bytes_set_i64(a, 0, K)
  let r = call scatter(a, 0, 2)
  let x = prim bytes_get_i64(a, 0)
  drop a
  let _ = extern cirka_write_i64(x)
  ret 0
}
"#;
    let m = hoisted(&scatter.replace("K", "1"), 1);
    assert_eq!(accesses(&func_text(&m, "scatter$b")), (1, 1));
    assert_eq!(crate::interp::run(&m, b"", 1_000_000).unwrap().stdout, "1");
    let m = hoisted(&scatter.replace("K", "9"), 1);
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!(r.stderr, "panic: index out of bounds\n");
    // The next iteration reads the other array: nothing is known about it.
    let swap = r#"
extern fn cirka_write_i64(i64) -> void
fn alt(a: ptr @borrowed, b: ptr @borrowed, i: i64, n: i64, acc: i64) -> i64 {
entry:
  let d = prim ge(i, n)
  switch d { 0 => body, default => done }
done:
  ret acc
body:
  let x = prim bytes_get_i64(a, i)
  let acc1 = prim add(acc, x)
  let j = prim add(i, 1)
  tailcall alt(b, a, j, n, acc1)
}
fn main() -> i64 {
entry:
  let a = prim bytes_new(32)
  let b = prim bytes_new(16)
  let r = call alt(a, b, 0, 4, 0)
  drop a
  drop b
  let _ = extern cirka_write_i64(r)
  ret 0
}
"#;
    let m = hoisted(swap, 0);
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!(r.stderr, "panic: index out of bounds\n");
    // A fresh array replaces the parameter: its length is unknown.
    let shrink = r#"
extern fn cirka_write_i64(i64) -> void
fn shrink(a: ptr @owned, i: i64, n: i64, acc: i64) -> i64 {
entry:
  let d = prim ge(i, n)
  switch d { 0 => body, default => done }
done:
  drop a
  ret acc
body:
  let x = prim bytes_get_i64(a, i)
  let acc1 = prim add(acc, x)
  drop a
  let c = prim bytes_new(16)
  let j = prim add(i, 1)
  tailcall shrink(c, j, n, acc1)
}
fn main() -> i64 {
entry:
  let a = prim bytes_new(32)
  let r = call shrink(a, 0, N, 0)
  let _ = extern cirka_write_i64(r)
  ret 0
}
"#;
    let m = hoisted(&shrink.replace("N", "2"), 0);
    assert_eq!(crate::interp::run(&m, b"", 1_000_000).unwrap().stdout, "0");
    let m = hoisted(&shrink.replace("N", "3"), 0);
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!(r.stderr, "panic: index out of bounds\n");
    // A quarter of the length in bytes is not the number of words.
    let quarter = r#"
extern fn cirka_write_i64(i64) -> void
fn quarter(a: ptr @borrowed, i: i64, acc: i64) -> i64 {
entry:
  let b = prim bytes_len(a)
  let n = prim lshr(b, 2)
  let d = prim ge(i, n)
  switch d { 0 => body, default => done }
done:
  ret acc
body:
  let x = prim bytes_get_i64(a, i)
  let acc1 = prim add(acc, x)
  let j = prim add(i, 1)
  tailcall quarter(a, j, acc1)
}
fn main() -> i64 {
entry:
  let a = prim bytes_new(32)
  let r = call quarter(a, 0, 0)
  drop a
  let _ = extern cirka_write_i64(r)
  ret 0
}
"#;
    let m = hoisted(quarter, 0);
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!(r.stderr, "panic: index out of bounds\n");
    // A negative factor (`7 - i`) is not followed.
    let back = r#"
extern fn cirka_write_i64(i64) -> void
fn back(a: ptr @borrowed, i: i64, acc: i64) -> i64 {
entry:
  let d = prim ge(i, 8)
  switch d { 0 => body, default => done }
done:
  ret acc
body:
  let m = prim mul(i, -1)
  let k = prim add(m, 7)
  let x = prim bytes_get_i64(a, k)
  let acc1 = prim add(acc, x)
  let j = prim add(i, 1)
  tailcall back(a, j, acc1)
}
fn main() -> i64 {
entry:
  let a = prim bytes_new(BYTES)
  let w = prim bytes_set_i64(a, 0, 3)
  let r = call back(a, 0, 0)
  drop a
  let _ = extern cirka_write_i64(r)
  ret 0
}
"#;
    let m = hoisted(&back.replace("BYTES", "64"), 0);
    assert_eq!(crate::interp::run(&m, b"", 1_000_000).unwrap().stdout, "3");
    let m = hoisted(&back.replace("BYTES", "32"), 0);
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!(r.stderr, "panic: index out of bounds\n");
    // `i + 1` wraps around for `i = i64::MAX` (then `k < 8` holds): the
    // guard bounds `i` only when the addition is known not to wrap.
    let wrap = r#"
extern fn cirka_write_i64(i64) -> void
fn wrap(a: ptr @borrowed, i: i64, acc: i64) -> i64 {
entry:
  let k = prim add(i, 1)
  let d = prim lt(k, 8)
  switch d { 0 => done, default => body }
done:
  ret acc
body:
  let x = prim bytes_get_i64(a, i)
  let acc1 = prim add(acc, x)
  tailcall wrap(a, k, acc1)
}
fn main() -> i64 {
entry:
  let a = prim bytes_new(64)
  let w = prim bytes_set_i64(a, 6, 5)
  let r = call wrap(a, I, 0)
  drop a
  let _ = extern cirka_write_i64(r)
  ret 0
}
"#;
    // So does a product: `i * 2^32` is 0 again for `i = 2^32`.
    let wrap_mul = wrap
        .replace("prim add(i, 1)", "prim mul(i, 4294967296)")
        .replace(
            "  tailcall wrap(a, k, acc1)",
            "  let j = prim add(i, 1)\n  tailcall wrap(a, j, acc1)",
        );
    for (src, i, out) in [
        (wrap, "0", "5"),
        (wrap, "9223372036854775807", ""),
        (&wrap_mul, "0", "0"),
        (&wrap_mul, "4294967296", ""),
        (&wrap_mul, "-1", ""),
    ] {
        let src = src.replace("I,", &format!("{i},"));
        let before = parse(FileId(0), &src).unwrap();
        let mut m = before.clone();
        crate::bounds::hoist_checks(&mut m);
        let r0 = crate::interp::run(&before, b"", 1_000_000).unwrap();
        let r1 = crate::interp::run(&m, b"", 1_000_000).unwrap();
        assert_eq!(r1.stdout, out);
        assert_eq!(
            (r0.stdout, r0.stderr, r0.exit_code),
            (r1.stdout, r1.stderr, r1.exit_code)
        );
    }
}

#[test]
fn unchecked_accesses_round_trip_and_fault_out_of_bounds() {
    let unchecked: Vec<Prim> = Prim::ALL
        .iter()
        .copied()
        .filter(|p| p.is_unchecked())
        .collect();
    assert_eq!(unchecked.len(), 13);
    for p in unchecked {
        assert_eq!(p.checked().unchecked(), Some(p));
        assert_eq!(Prim::from_name(p.name()), Some(p));
        assert_eq!(p.signature(), p.checked().signature());
    }
    let src = "extern fn cirka_write_i64(i64) -> void
fn main() -> i64 {
entry:
  let a = prim bytes_new(32)
  let s = prim bytes_set_i64_unchecked(a, 3, 6)
  let x = prim bytes_get_i64_unchecked(a, IDX)
  drop a
  let _ = extern cirka_write_i64(x)
  ret 0
}";
    let ok = src.replace("IDX", "3");
    let m = parse(FileId(0), &ok).unwrap();
    let again = parse(FileId(0), &print_module(&m)).unwrap();
    assert_eq!(strip_spans(m.clone()), strip_spans(again));
    assert!(crate::verify::verify_module(&m).is_empty());
    assert_eq!(interp(&ok).unwrap().stdout, "6");
    // Out of bounds, an unchecked access is a compiler bug, not a panic.
    let e = interp(&src.replace("IDX", "4")).unwrap_err();
    assert!(
        e.contains("bytes_get_i64_unchecked: unchecked access failed: index out of bounds"),
        "{e}"
    );
}

#[test]
fn division_by_a_proved_divisor() {
    // `div_nz` / `rem_nz` (FEAT-0234): like `div` / `rem` without the zero
    // check; a zero divisor is a compiler bug.
    let src = "extern fn cirka_write_i64(i64) -> void
fn main() -> i64 {
entry:
  let q = prim div_nz(-7, D)
  let r = prim rem_nz(-7, D)
  let _ = extern cirka_write_i64(q)
  let _ = extern cirka_write_i64(r)
  ret 0
}";
    let ok = src.replace('D', "2");
    let m = parse(FileId(0), &ok).unwrap();
    assert!(crate::verify::verify_module(&m).is_empty());
    assert_eq!(interp(&ok).unwrap().stdout, "-3-1");
    let e = interp(&src.replace('D', "0")).unwrap_err();
    assert!(
        e.contains("div_nz: unchecked access failed: divide by zero"),
        "{e}"
    );
}

#[test]
fn bounds_checks_of_loops_over_the_whole_array() {
    // `bytes_len / 8` and `array_len` bound the index: only `i >= 0` is
    // needed.
    let words = r#"
extern fn cirka_write_i64(i64) -> void
fn sum(a: ptr @borrowed, i: i64, acc: i64) -> i64 {
entry:
  let b = prim bytes_len(a)
  let n = prim lshr(b, 3)
  let d = prim ge(i, n)
  switch d { 0 => body, default => done }
done:
  ret acc
body:
  let x = prim bytes_get_i64(a, i)
  let acc1 = prim add(acc, x)
  let j = prim add(i, 1)
  tailcall sum(a, j, acc1)
}
fn main() -> i64 {
entry:
  let a = prim bytes_new(36)
  let w = prim bytes_set_i64(a, 3, 8)
  let r = call sum(a, START, 0)
  drop a
  let _ = extern cirka_write_i64(r)
  ret 0
}
"#;
    let elems = r#"
type Int { I = 0 { v: i64 } }
extern fn cirka_write_i64(i64) -> void
fn fill(a: ptr @borrowed, i: i64) -> i64 {
entry:
  let n = prim array_len(a)
  let c = prim ge(i, n)
  switch c { 1 => done, default => more }
done:
  ret 0
more:
  let sq = prim mul(i, i)
  let b = alloc Int.I(sq)
  let _ = prim array_set(a, i, b)
  let i1 = prim add(i, 1)
  tailcall fill(a, i1)
}
fn main() -> i64 {
entry:
  let z = alloc Int.I(0)
  let a = prim array_new(10, z)
  let _ = call fill(a, START)
  let e = prim array_get(a, 7)
  let v = proj e Int.I.v
  let _ = extern cirka_write_i64(v)
  drop a
  ret 0
}
"#;
    for (src, name, out) in [(words, "sum", "8"), (elems, "fill", "49")] {
        let ok = src.replace("START", "0");
        assert_eq!(precondition(&ok, name), vec!["i >= 0"], "{name}");
        let m = hoisted(&ok, 1);
        assert_eq!(accesses(&func_text(&m, &format!("{name}$b"))), (1, 0));
        assert_eq!(crate::interp::run(&m, b"", 1_000_000).unwrap().stdout, out);
        let m = hoisted(&src.replace("START", "-1"), 1);
        let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
        assert_eq!(r.stderr, "panic: index out of bounds\n", "{name}");
    }
}

/// A loop over an array parameter that may be a thunk: each iteration
/// forces it, and passes the value to the next.
const BOUNDS_LAZY: &str = r#"
extern fn cirka_write_i64(i64) -> void

fn mk() -> ptr {
entry:
  let a = prim bytes_new(32)
  let w = prim bytes_set_i64(a, 2, 7)
  ret a
}

fn boom() -> ptr {
entry:
  panic "boom"
}

fn sum(a: ptr @owned, i: i64, n: i64, acc: i64) -> i64 {
entry:
  let d = prim ge(i, n)
  switch d { 0 => body, default => done }
done:
  drop a
  ret acc
body:
  let ev = force a
  let x = prim bytes_get_i64(ev, i)
  let acc1 = prim add(acc, x)
  let j = prim add(i, 1)
  tailcall sum(ev, j, n, acc1)
}

fn main() -> i64 {
entry:
  let t = ARRAY
  FORCED
  let r = call sum(t, START, N, 0)
  let _ = extern cirka_write_i64(r)
  ret 0
}
"#;

#[test]
fn bounds_checks_of_lazy_arrays() {
    let lazy = |array: &str, start: &str, n: &str| {
        BOUNDS_LAZY
            .replace("ARRAY", array)
            .replace("START", start)
            .replace("N,", &format!("{n},"))
            .replace("  FORCED\n", "")
    };
    let src = lazy("mkthunk mk()", "0", "4");
    assert_eq!(precondition(&src, "sum"), vec!["i >= 0", "n <= words(a)"]);
    let m = hoisted(&src, 1);
    // The length is read only from a value: a thunk enters the checked
    // loop, whose first iteration forces it, and the next iteration the
    // unchecked one.
    let f = func_text(&m, "sum");
    assert!(f.contains("prim is_value(a)"), "{f}");
    assert!(f.contains("tailcall sum$b(a, i, n, acc)"), "{f}");
    assert_eq!(accesses(&func_text(&m, "sum$b")), (1, 0));
    assert_eq!(crate::interp::run(&m, b"", 1_000_000).unwrap().stdout, "7");
    // An array evaluated before the call; past the end; a thunk that
    // panics, which the entry test must not force when the loop does not.
    for (array, start, n, out) in [
        ("prim bytes_new(32)", "0", "4", Some("0")),
        ("mkthunk mk()", "0", "5", None),
        ("mkthunk boom()", "3", "3", Some("0")),
        ("mkthunk boom()", "0", "3", None),
    ] {
        let m = hoisted(&lazy(array, start, n), 1);
        let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
        match out {
            Some(o) => assert_eq!(r.stdout, o, "{array} {start} {n}"),
            None => assert!(r.stderr.starts_with("panic: "), "{array}: {}", r.stderr),
        }
    }
    // A thunk forced before the call is an indirection to the array, not
    // the array: the first iteration runs checked.
    let src = BOUNDS_LAZY
        .replace("ARRAY", "mkthunk mk()")
        .replace("START", "0")
        .replace("N,", "4,")
        .replace("  FORCED\n", "  dup t\n  let v = force t\n  drop v\n");
    let m = hoisted(&src, 1);
    assert_eq!(crate::interp::run(&m, b"", 1_000_000).unwrap().stdout, "7");
}

#[test]
fn bounds_checks_proved_by_the_guards_go_in_place() {
    // `0 <= i < len` is tested by the loop itself: no precondition, no
    // copy.
    let src = r#"
extern fn cirka_write_i64(i64) -> void
fn safe(a: ptr @borrowed, i: i64, acc: i64) -> i64 {
entry:
  let n = prim bytes_len(a)
  let w = prim lshr(n, 3)
  let d = prim lt(i, w)
  switch d { 0 => done, default => pos }
pos:
  let e = prim ge(i, 0)
  switch e { 0 => done, default => body }
done:
  ret acc
body:
  let x = prim bytes_get_i64(a, i)
  let y = prim bytes_get_i64(a, x)
  let acc1 = prim add(acc, y)
  let j = prim add(i, 1)
  tailcall safe(a, j, acc1)
}
fn main() -> i64 {
entry:
  let a = prim bytes_new(32)
  let w = prim bytes_set_i64(a, 3, K)
  let v = prim bytes_set_i64(a, 2, 1)
  let r = call safe(a, START, 0)
  drop a
  let _ = extern cirka_write_i64(r)
  ret 0
}
"#;
    // `a[x]` with `x` read from the array keeps its check.
    for (start, k, out) in [
        ("0", "2", Some("1")),
        ("-1", "2", Some("0")),
        ("0", "9", None),
    ] {
        let src = src.replace("START", start).replace("K)", &format!("{k})"));
        assert_eq!(precondition(&src, "safe"), Vec::<String>::new());
        let m = hoisted(&src, 1);
        assert!(m.func("safe$b").is_none());
        let f = func_text(&m, "safe");
        assert_eq!(accesses(&f), (1, 1), "{f}");
        assert!(!f.contains("tailcall safe$b"), "{f}");
        let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
        match out {
            Some(o) => assert_eq!(r.stdout, o, "{start} {k}"),
            None => assert_eq!(r.stderr, "panic: index out of bounds\n"),
        }
    }
}

// ---- FEAT-0070: loops entered through the unique specialization ----

/// The loop passes on `src` in the order of `perceus::run`. Checks that the
/// result passes the verifier and runs like the original in the
/// interpreter, which traps a store into a shared array and an access to a
/// thunk (a wrong entry test). Returns the transformed module.
fn entered(src: &str, specialized: usize) -> Module {
    let before = parse(FileId(0), src).unwrap();
    let mut m = before.clone();
    let done = crate::uniq::specialize_loops(&mut m);
    assert_eq!(done.len(), specialized);
    crate::bounds::hoist_checks(&mut m);
    crate::uniq::enter_specialized(&mut m, &done);
    let text = print_module(&m);
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    let r0 = crate::interp::run(&before, b"", 1_000_000).unwrap();
    let r1 = crate::interp::run(&m, b"", 1_000_000).unwrap_or_else(|e| panic!("{e}\n{text}"));
    assert_eq!(r0.stdout, r1.stdout, "{text}");
    assert_eq!(r0.stderr, r1.stderr, "{text}");
    assert_eq!(r0.exit_code, r1.exit_code, "{text}");
    assert_eq!(r0.stats.allocs, r1.stats.allocs, "{text}");
    assert_eq!(r0.leaked, r1.leaked, "{text}");
    m
}

/// The functions other than `f` itself and the specialized loop that tail
/// call the specialized loop of `f`.
fn hot_callers(m: &Module, f: &str) -> Vec<String> {
    let hot = [format!("{f}$u"), format!("{f}$u$b")];
    m.funcs
        .iter()
        .filter(|g| g.name != f && !hot.contains(&g.name))
        .filter(|g| {
            g.blocks
                .iter()
                .any(|b| matches!(&b.term, Terminator::TailCall { func, .. } if hot.contains(func)))
        })
        .map(|g| g.name.clone())
        .collect()
}

const UNIQUE_ENTRY: &str = r#"
extern fn cirka_write_i64(i64) -> void

fn fill(a: ptr @owned, i: i64, n: i64) -> ptr {
entry:
  let d = prim ge(i, n)
  switch d { 0 => body, default => done }
done:
  ret a
body:
  let c = prim bytes_unique(a)
  let w = prim bytes_set_i64(c, i, 9)
  let j = prim add(i, 1)
  tailcall fill(c, j, n)
}

fn main() -> i64 {
entry:
  let a = prim bytes_new(32)
  SHARE
  let b = call fill(a, 0, 4)
  let x = prim bytes_get_i64(b, 3)
  USE
  drop b
  let _ = extern cirka_write_i64(x)
  ret 0
}
"#;

/// Text that reads `name[index]`, drops it and prints the element.
fn print_and_drop(name: &str, index: i64) -> String {
    format!(
        "  let y = prim bytes_get_i64({name}, {index})\n  drop {name}\n  let _ = extern cirka_write_i64(y)\n"
    )
}

#[test]
fn unique_entry_goes_to_the_specialized_loop() {
    let src = UNIQUE_ENTRY.replace("  SHARE\n", "").replace("  USE\n", "");
    let m = entered(&src, 1);
    let f = func_text(&m, "fill");
    // The array is tested, not forced: nothing in `fill` forces it.
    assert!(f.contains("prim is_unique(a)"), "{f}");
    assert!(!f.contains("is_value"), "{f}");
    assert!(f.contains("tailcall fill$u(a, i, n)"), "{f}");
    assert!(f.contains("tailcall fill$slow(a, i, n)"), "{f}");
    assert!(!f.contains("bytes_unique"), "{f}");
    // The first iteration of a shared array runs in the cold body.
    let slow = func_text(&m, "fill$slow");
    assert!(slow.contains("cold fn fill$slow("), "{slow}");
    assert!(slow.contains("prim bytes_unique(a)"), "{slow}");
    assert!(!m.func("fill").unwrap().cold);
    // After the check the cold path goes on in copies of its own, optimized
    // like any other function: a loop that starts with a shared array spends
    // its time there.
    assert!(slow.contains("tailcall fill$slow$u(c, j, n)"), "{slow}");
    for copy in ["fill$slow$u", "fill$slow$u$b"] {
        assert!(!m.func(copy).unwrap().cold, "{copy}");
    }
    // Every iteration of the old body checks: no test is repeated.
    assert!(m.func("fill$again").is_none());
    assert!(!m.func("fill$u").unwrap().cold);
    assert!(!m.func("fill$u$b").unwrap().cold);
    assert!(
        hot_callers(&m, "fill").is_empty(),
        "{:?}",
        hot_callers(&m, "fill")
    );
    // `fill` has no self tail call left, so only the specialized loop gets
    // a copy without the bounds checks.
    assert!(m.func("fill$b").is_none());
    assert!(m.func("fill$u$b").is_some());
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!(r.stdout, "9");
    assert_eq!(r.stats.allocs, 1);
    assert_eq!(r.leaked, 0);
    // The specialized function is not given an entry test of its own.
    assert!(!func_text(&m, "fill$u").contains("is_unique"));
}

#[test]
fn unique_entry_copies_a_shared_array_as_before() {
    let src = UNIQUE_ENTRY
        .replace("  SHARE\n", "  dup a\n")
        .replace("  USE\n", &print_and_drop("a", 3));
    let m = entered(&src, 1);
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    // The caller's array keeps its zero; the loop writes into one copy.
    assert_eq!(r.stdout, "09");
    assert_eq!(r.stats.allocs, 2);
    assert_eq!(r.leaked, 0);
}

const UNIQUE_ENTRY_LAZY: &str = r#"
extern fn cirka_write_i64(i64) -> void

fn mk() -> ptr {
entry:
  let a = prim bytes_new(32)
  let w = prim bytes_set_i64(a, 2, 7)
  ret a
}

fn boom() -> ptr {
entry:
  panic "boom"
}

fn sum(a: ptr @owned, i: i64, n: i64, acc: i64) -> i64 {
entry:
  let d = prim ge(i, n)
  switch d { 0 => body, default => done }
done:
  drop a
  ret acc
body:
  let ev = force a
  let c = prim bytes_unique(ev)
  let x = prim bytes_get_i64(c, i)
  let w = prim bytes_set_i64(c, i, 0)
  let acc1 = prim add(acc, x)
  let j = prim add(i, 1)
  tailcall sum(c, j, n, acc1)
}

fn main() -> i64 {
entry:
  let t = ARRAY
  BEFORE
  let r = call sum(t, START, COUNT, 0)
  let _ = extern cirka_write_i64(r)
  ret 0
}
"#;

#[test]
fn unique_entry_tests_lazy_arrays_without_forcing() {
    let lazy = |array: &str, before: &str, start: &str, count: &str| {
        UNIQUE_ENTRY_LAZY
            .replace("ARRAY", array)
            .replace("  BEFORE\n", before)
            .replace("START", start)
            .replace("COUNT", count)
    };
    let m = entered(&lazy("mkthunk mk()", "", "0", "4"), 1);
    // A forced parameter must be a value for the specialized function, which
    // has no `force` left.
    let f = func_text(&m, "sum");
    assert!(f.contains("prim is_value(a)"), "{f}");
    assert!(f.contains("prim is_unique(a)"), "{f}");
    assert!(f.contains("tailcall sum$u(a, i, n, acc)"), "{f}");
    assert!(!func_text(&m, "sum$u").contains("force"));
    let evaluated = "  dup t\n  let v = force t\n  drop v\n";
    for (array, before, start, count, out) in [
        // A value, a thunk, and a thunk already evaluated (an indirection).
        ("prim bytes_new(32)", "", "0", "4", Some("0")),
        ("mkthunk mk()", "", "0", "4", Some("7")),
        ("mkthunk mk()", evaluated, "0", "4", Some("7")),
        // Past the end, after the thunk is evaluated.
        ("mkthunk mk()", "", "0", "5", None),
        // A thunk that panics is forced only if the loop runs.
        ("mkthunk boom()", "", "3", "3", Some("0")),
        ("mkthunk boom()", "", "0", "3", None),
    ] {
        let m = entered(&lazy(array, before, start, count), 1);
        let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
        match out {
            Some(o) => assert_eq!(r.stdout, o, "{array} {before} {start} {count}"),
            None => assert!(r.stderr.starts_with("panic: "), "{array}: {}", r.stderr),
        }
    }
}

const UNIQUE_ENTRY_TWO: &str = r#"
extern fn cirka_write_i64(i64) -> void

fn both(a: ptr @owned, b: ptr @owned, i: i64, n: i64) -> ptr {
entry:
  let d = prim ge(i, n)
  switch d { 0 => body, default => done }
done:
  drop b
  ret a
body:
  let ca = prim bytes_unique(a)
  let cb = prim bytes_unique(b)
  let w1 = prim bytes_set_i64(ca, i, 1)
  let w2 = prim bytes_set_i64(cb, i, 2)
  let j = prim add(i, 1)
  tailcall both(ca, cb, j, n)
}

fn main() -> i64 {
entry:
  let a = prim bytes_new(16)
  let b = prim bytes_new(16)
  SHARE
  let r = call both(a, b, 0, 2)
  let x = prim bytes_get_i64(r, 1)
  USE
  drop r
  let _ = extern cirka_write_i64(x)
  ret 0
}
"#;

#[test]
fn unique_entry_tests_every_assumed_array() {
    let m = entered(
        &UNIQUE_ENTRY_TWO
            .replace("  SHARE\n", "")
            .replace("  USE\n", ""),
        1,
    );
    let f = func_text(&m, "both");
    assert!(f.contains("prim is_unique(a)"), "{f}");
    assert!(f.contains("prim is_unique(b)"), "{f}");
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!(r.stdout, "1");
    assert_eq!(r.stats.allocs, 2);
    // Either array shared: the shared one is copied and keeps its zero.
    for shared in ["a", "b"] {
        let src = UNIQUE_ENTRY_TWO
            .replace("  SHARE\n", &format!("  dup {shared}\n"))
            .replace("  USE\n", &print_and_drop(shared, 1));
        let m = entered(&src, 1);
        let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
        assert_eq!(r.stdout, "01", "{shared}");
        assert_eq!(r.stats.allocs, 3, "{shared}");
        assert_eq!(r.leaked, 0, "{shared}");
    }
}

#[test]
fn unique_entry_tests_only_the_assumed_arrays() {
    // `src` is read and never checked, so the loop is entered whatever its
    // reference count is: it stays shared with the caller and is not copied.
    let src = r#"
extern fn cirka_write_i64(i64) -> void

fn copy(src: ptr @owned, dst: ptr @owned, i: i64, n: i64) -> ptr {
entry:
  let d = prim ge(i, n)
  switch d { 0 => body, default => done }
done:
  drop src
  ret dst
body:
  let x = prim bytes_get_i64(src, i)
  let c = prim bytes_unique(dst)
  let w = prim bytes_set_i64(c, i, x)
  let j = prim add(i, 1)
  tailcall copy(src, c, j, n)
}

fn main() -> i64 {
entry:
  let a = prim bytes_new(16)
  let w = prim bytes_set_i64(a, 1, 5)
  let b = prim bytes_new(16)
  dup a
  let r = call copy(a, b, 0, 2)
  let x = prim bytes_get_i64(r, 1)
  let y = prim bytes_get_i64(a, 1)
  drop r
  drop a
  let _ = extern cirka_write_i64(x)
  let _ = extern cirka_write_i64(y)
  ret 0
}
"#;
    let m = entered(src, 1);
    let f = func_text(&m, "copy");
    assert_eq!(f.matches("prim is_unique").count(), 1, "{f}");
    assert!(f.contains("prim is_unique(dst)"), "{f}");
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!(r.stdout, "55");
    assert_eq!(r.stats.allocs, 2);
}

#[test]
fn unique_entry_keeps_loops_that_share_their_arrays() {
    // The programs of FEAT-0067: the array is shared before the first write
    // and in the middle of the loop.
    assert!(hot_callers(&entered(UNIQUE_LOOP, 1), "fill").is_empty());
    let m = entered(UNIQUE_ROUTES, 1);
    assert_eq!(
        crate::interp::run(&m, b"", 1_000_000).unwrap().stdout,
        "402"
    );
    // A loop that leaves the specialized function comes back to the test.
    assert!(func_text(&m, "run$u").contains("tailcall run(a, a, j, n)"));
    // Its copy stays on the cold path.
    let copy = func_text(&m, "run$slow$u");
    assert!(copy.contains("tailcall run$slow(a, a, j, n)"), "{copy}");
    assert!(
        hot_callers(&m, "run").is_empty(),
        "{:?}",
        hot_callers(&m, "run")
    );
}

#[test]
fn unique_entry_keeps_the_body_without_checks_on_the_cold_path() {
    // A read at `i` makes the bounds checks of `mark` worth hoisting, and
    // the path that does not write keeps a self tail call in the old body.
    let src = r#"
extern fn cirka_write_i64(i64) -> void

fn mark(a: ptr @owned, i: i64, n: i64) -> ptr {
entry:
  let d = prim ge(i, n)
  switch d { 0 => body, default => done }
done:
  ret a
body:
  let v = prim bytes_get_i64(a, i)
  let j = prim add(i, 1)
  switch v { 0 => write, default => skip }
skip:
  tailcall mark(a, j, n)
write:
  let c = prim bytes_unique(a)
  let w = prim bytes_set_i64(c, i, 7)
  tailcall mark(c, j, n)
}

fn main() -> i64 {
entry:
  let a = prim bytes_new(32)
  dup a
  let b = call mark(a, 0, 4)
  let x = prim bytes_get_i64(b, 3)
  let y = prim bytes_get_i64(a, 3)
  drop a
  drop b
  let _ = extern cirka_write_i64(x)
  let _ = extern cirka_write_i64(y)
  ret 0
}
"#;
    let m = entered(src, 1);
    assert!(m.func("mark$b").unwrap().cold);
    let b = func_text(&m, "mark$b");
    assert!(b.contains("tailcall mark$b(a, j, n)"), "{b}");
    assert!(b.contains("tailcall mark$slow$u(c, j, n)"), "{b}");
    let copy = func_text(&m, "mark$slow$u$b");
    assert!(!m.func("mark$slow$u$b").unwrap().cold);
    assert!(copy.contains("tailcall mark$slow$u$b(a, j, n)"), "{copy}");
    assert!(
        hot_callers(&m, "mark").is_empty(),
        "{:?}",
        hot_callers(&m, "mark")
    );
    assert_eq!(crate::interp::run(&m, b"", 1_000_000).unwrap().stdout, "70");
}

/// A loop that forces an array and only reads it.
const VALUE_LOOP: &str = r#"
extern fn cirka_write_i64(i64) -> void

fn mk() -> ptr {
entry:
  let a = prim bytes_new(32)
  let w = prim bytes_set_i64(a, 2, 7)
  ret a
}

fn sum(a: ptr @owned, i: i64, n: i64, acc: i64) -> i64 {
entry:
  let d = prim ge(i, n)
  switch d { 0 => body, default => done }
done:
  drop a
  ret acc
body:
  let ev = force a
  let x = prim bytes_get_i64(ev, i)
  let acc1 = prim add(acc, x)
  let j = prim add(i, 1)
  tailcall sum(ev, j, n, acc1)
}

fn main() -> i64 {
entry:
  let t = ARRAY
  BEFORE
  let r = call sum(t, 0, 4, 0)
  AFTER
  let _ = extern cirka_write_i64(r)
  ret 0
}
"#;

fn value_loop(array: &str, before: &str, after: &str) -> String {
    VALUE_LOOP
        .replace("ARRAY", array)
        .replace("  BEFORE\n", before)
        .replace("  AFTER\n", after)
}

#[test]
fn value_loops_test_that_their_arrays_are_values() {
    let m = entered(&value_loop("mkthunk mk()", "", ""), 1);
    // Only the value-ness matters: the array is read, never written.
    let f = func_text(&m, "sum");
    assert!(f.contains("prim is_value(a)"), "{f}");
    assert!(!f.contains("is_unique"), "{f}");
    assert!(f.contains("tailcall sum$u(a, i, n, acc)"), "{f}");
    assert!(f.contains("tailcall sum$slow(a, i, n, acc)"), "{f}");
    assert!(!func_text(&m, "sum$u").contains("force"));
    assert!(func_text(&m, "sum$slow").contains("force a"));
    assert!(
        hot_callers(&m, "sum").is_empty(),
        "{:?}",
        hot_callers(&m, "sum")
    );
    let evaluated = "  dup t\n  let v = force t\n  drop v\n";
    let shared_read = "  let y = force t\n  drop y\n";
    for (array, before, after, out) in [
        // A value, a thunk, and a thunk already evaluated (an indirection).
        ("prim bytes_new(32)", "", "", "0"),
        ("mkthunk mk()", "", "", "7"),
        ("mkthunk mk()", evaluated, "", "7"),
        // Shared: the loop reads it, the other owner keeps it.
        ("mkthunk mk()", "  dup t\n", shared_read, "7"),
    ] {
        let m = entered(&value_loop(array, before, after), 1);
        let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
        assert_eq!(r.stdout, out, "{array}");
        assert_eq!(r.leaked, 0, "{array}");
    }
}

#[test]
fn value_loops_go_on_after_a_shared_or_lazy_entry() {
    // The first iteration forces the array in the old body, and the next
    // ones run in the copy without `force` of that body.
    let m = entered(&value_loop("mkthunk mk()", "", ""), 1);
    let slow = func_text(&m, "sum$slow");
    assert!(
        slow.contains("tailcall sum$slow$u(ev, j, n, acc1)"),
        "{slow}"
    );
    assert!(!func_text(&m, "sum$slow$u").contains("force"));
}

#[test]
fn value_and_unique_parameters_are_assumed_together() {
    let src = r#"
extern fn cirka_write_i64(i64) -> void

fn mk() -> ptr {
entry:
  let a = prim bytes_new(16)
  let w = prim bytes_set_i64(a, 1, 5)
  ret a
}

fn copy(src: ptr @owned, dst: ptr @owned, i: i64, n: i64) -> ptr {
entry:
  let d = prim ge(i, n)
  switch d { 0 => body, default => done }
done:
  drop src
  ret dst
body:
  let ev = force src
  let x = prim bytes_get_i64(ev, i)
  let c = prim bytes_unique(dst)
  let w = prim bytes_set_i64(c, i, x)
  let j = prim add(i, 1)
  tailcall copy(ev, c, j, n)
}

fn main() -> i64 {
entry:
  let s = mkthunk mk()
  let d = prim bytes_new(16)
  let r = call copy(s, d, 0, 2)
  let y = prim bytes_get_i64(r, 1)
  drop r
  let _ = extern cirka_write_i64(y)
  ret 0
}
"#;
    let m = entered(src, 1);
    let f = func_text(&m, "copy");
    assert!(f.contains("prim is_value(src)"), "{f}");
    assert!(f.contains("prim is_unique(dst)"), "{f}");
    assert!(!f.contains("prim is_unique(src)"), "{f}");
    assert!(!f.contains("prim is_value(dst)"), "{f}");
    let u = func_text(&m, "copy$u");
    assert!(!u.contains("force"), "{u}");
    assert!(!u.contains("bytes_unique"), "{u}");
    assert_eq!(crate::interp::run(&m, b"", 1_000_000).unwrap().stdout, "5");
}

/// A loop that forces the array only on some iterations. `SKIP` is the
/// argument the iterations that do not force pass on.
const VALUE_LOOP_PATHS: &str = r#"
extern fn cirka_write_i64(i64) -> void

fn mk() -> ptr {
entry:
  let a = prim bytes_new(32)
  let w = prim bytes_set_i64(a, 2, 7)
  ret a
}

fn sum(a: ptr @owned, i: i64, n: i64, acc: i64) -> i64 {
entry:
  let d = prim ge(i, n)
  switch d { 0 => body, default => done }
done:
  drop a
  ret acc
body:
  let j = prim add(i, 1)
  let e = prim eq(i, 0)
  switch e { 0 => read, default => skip }
skip:
  tailcall sum(SKIP, j, n, acc)
read:
  let ev = force a
  let x = prim bytes_get_i64(ev, i)
  let acc1 = prim add(acc, x)
  tailcall sum(ev, j, n, acc1)
}

fn main() -> i64 {
entry:
  let t = mkthunk mk()
  let r = call sum(t, 0, 4, 0)
  let _ = extern cirka_write_i64(r)
  ret 0
}
"#;

#[test]
fn value_loops_enter_the_copy_only_after_a_force() {
    let m = entered(&VALUE_LOOP_PATHS.replace("SKIP", "a"), 1);
    // In the old body the array may still be a thunk on the path that does
    // not force it.
    let slow = func_text(&m, "sum$slow");
    assert!(slow.contains("tailcall sum$slow(a, j, n, acc)"), "{slow}");
    assert!(
        slow.contains("tailcall sum$slow$u(ev, j, n, acc1)"),
        "{slow}"
    );
    // The copy assumes a value, on both paths.
    let u = func_text(&m, "sum$u");
    assert!(u.contains("tailcall sum$u(a, j, n, acc)"), "{u}");
    assert!(u.contains("tailcall sum$u(a, j, n, acc1)"), "{u}");
    assert!(!u.contains("force"), "{u}");
}

#[test]
fn value_loops_need_the_forced_array_passed_on() {
    // The forced array is not what the next iteration gets.
    let src = VALUE_LOOP.replace(
        "tailcall sum(ev, j, n, acc1)",
        "drop ev\n  let o = prim bytes_new(32)\n  tailcall sum(o, j, n, acc1)",
    );
    let src = value_loop_with(&src, "prim bytes_new(32)");
    let m = entered(&src, 0);
    assert!(m.func("sum$u").is_none());
}

fn value_loop_with(src: &str, array: &str) -> String {
    src.replace("ARRAY", array)
        .replace("  BEFORE\n", "")
        .replace("  AFTER\n", "")
}

// ---- FEAT-0076: facts that cross calls of functions returning their array ----

/// What `kept_results` finds for `f` in the module `src`.
fn kept(src: &str, f: &str) -> Vec<Option<usize>> {
    crate::uniq::kept_results(&parse(FileId(0), src).unwrap())[f].clone()
}

/// What is kept by `f(a, b, i) -> ptr` with the given body.
fn kept_by(body: &str) -> Vec<Option<usize>> {
    kept(
        &format!(
            "type Box {{ B = 0 {{ v: ptr }} }}\n\
             fn f(a: ptr @owned, b: ptr @owned, i: i64) -> ptr {{\nentry:\n{body}\n}}\n"
        ),
        "f",
    )
}

#[test]
fn kept_results_are_parameters_used_only_in_place() {
    for (body, want) in [
        ("  drop b\n  ret a", Some(0)),
        ("  drop a\n  ret b", Some(1)),
        (
            "  drop b\n  let e = force a\n  let c = prim bytes_unique(e)\n  \
             let w = prim bytes_set_i64(c, i, 1)\n  let x = prim bytes_get_i64(c, i)\n  ret c",
            Some(0),
        ),
        // A copy of it, stored somewhere, or another array is returned.
        ("  drop b\n  dup a\n  drop a\n  ret a", None),
        (
            "  drop a\n  drop b\n  let c = prim bytes_new(8)\n  ret c",
            None,
        ),
        ("  drop b\n  let c = alloc Box.B(a)\n  ret c", None),
        (
            "  drop b\n  let c = prim array_unique(a)\n  let w = prim array_set(c, i, c)\n  ret c",
            None,
        ),
    ] {
        assert_eq!(kept_by(body), [want], "{body}");
    }
    // Only owned pointers.
    let borrowed = "fn f(a: ptr @borrowed) -> ptr {\nentry:\n  ret a\n}\n";
    assert_eq!(kept(borrowed, "f"), [None]);
    let number = "fn f(a: ptr @owned) -> i64 {\nentry:\n  drop a\n  ret 1\n}\n";
    assert_eq!(kept(number, "f"), [None]);
}

#[test]
fn kept_results_hold_on_every_path() {
    let paths = |x: &str, y: &str| {
        kept_by(&format!(
            "  let d = prim eq(i, 0)\n  switch d {{ 0 => x, default => y }}\nx:\n{x}\ny:\n{y}"
        ))
    };
    let a = "  drop b\n  ret a";
    assert_eq!(paths(a, "  drop a\n  ret b"), [None]);
    assert_eq!(paths(a, "  drop b\n  panic \"no\""), [Some(0)]);
    assert_eq!(
        paths(a, "  drop b\n  let c = prim bytes_unique(a)\n  ret c"),
        [Some(0)]
    );
    // Passed through a block parameter it is lost.
    assert_eq!(
        kept_by("  drop b\n  jump x(a)\nx(p: ptr):\n  ret p"),
        [None]
    );
}

#[test]
fn kept_results_of_several_results_name_each_parameter() {
    let f = "fn f(a: ptr @owned, b: ptr @owned, i: i64) -> (i64, ptr, ptr) {\nentry:\n  \
             ret (i, b, a)\n}\n";
    assert_eq!(kept(f, "f"), [None, Some(1), Some(0)]);
}

/// A recursive `f` that returns `a` on the way out.
fn recursive(step: &str) -> String {
    format!(
        "fn f(a: ptr @owned, b: ptr @owned, i: i64) -> ptr {{\nentry:\n  \
         let d = prim eq(i, 0)\n  switch d {{ 0 => more, default => done }}\n\
         done:\n  drop b\n  ret a\nmore:\n  let j = prim sub(i, 1)\n{step}\n}}\n"
    )
}

#[test]
fn kept_results_follow_recursion() {
    // A loop, and a call that is not in tail position as in quicksort.
    assert_eq!(kept(&recursive("  tailcall f(a, b, j)"), "f"), [Some(0)]);
    let dupped = "  dup b\n  let l = call f(a, b, j)\n  let c = prim bytes_unique(l)\n  \
                  let w = prim bytes_set_i64(c, 0, 1)\n  tailcall f(c, b, j)";
    assert_eq!(kept(&recursive(dupped), "f"), [Some(0)]);
    // The next iteration gets the other array, or a call returns it.
    assert_eq!(kept(&recursive("  tailcall f(b, a, j)"), "f"), [None]);
    assert_eq!(
        kept(&recursive("  let l = call f(b, a, j)\n  ret l"), "f"),
        [None]
    );
}

#[test]
fn kept_results_follow_other_functions() {
    let src = r#"
fn f(a: ptr @owned) -> ptr {
entry:
  let r = call g(a)
  ret r
}

fn g(a: ptr @owned) -> ptr {
entry:
  tailcall id(a)
}

fn id(a: ptr @owned) -> ptr {
entry:
  ret a
}

fn pair(a: ptr @owned) -> (i64, ptr) {
entry:
  ret (1, a)
}

fn second(a: ptr @owned) -> ptr {
entry:
  let (x, r) = call pair(a)
  ret r
}

fn lost(a: ptr @owned) -> ptr {
entry:
  drop a
  let n = prim bytes_new(8)
  ret n
}

fn h(a: ptr @owned) -> ptr {
entry:
  let r = call lost(a)
  ret r
}

fn k(a: ptr @owned) -> ptr {
entry:
  tailcall lost(a)
}

fn p(a: ptr @owned, i: i64) -> ptr {
entry:
  let d = prim eq(i, 0)
  switch d { 0 => more, default => done }
done:
  ret a
more:
  let j = prim sub(i, 1)
  tailcall q(a, j)
}

fn q(a: ptr @owned, i: i64) -> ptr {
entry:
  tailcall p(a, i)
}
"#;
    assert_eq!(kept(src, "f"), [Some(0)]);
    assert_eq!(kept(src, "g"), [Some(0)]);
    assert_eq!(kept(src, "second"), [Some(0)]);
    assert_eq!(kept(src, "h"), [None]);
    assert_eq!(kept(src, "k"), [None]);
    // Cycles of different functions are not proved.
    assert_eq!(kept(src, "p"), [None]);
    assert_eq!(kept(src, "q"), [None]);
}

#[test]
fn kept_results_name_the_result_and_the_argument_of_the_call() {
    let src = r#"
fn swap(a: ptr @owned, b: ptr @owned) -> (ptr, ptr) {
entry:
  ret (b, a)
}

fn f(a: ptr @owned, b: ptr @owned) -> (ptr, ptr) {
entry:
  tailcall swap(a, b)
}

fn g(a: ptr @owned, b: ptr @owned) -> ptr {
entry:
  let (x, y) = call swap(a, b)
  drop y
  ret x
}

fn pick(y: ptr @owned, x: ptr @borrowed) -> ptr {
entry:
  ret y
}

fn twice(a: ptr @owned) -> ptr {
entry:
  let r = call pick(a, a)
  ret r
}
"#;
    assert_eq!(kept(src, "f"), [Some(1), Some(0)]);
    // `a` is dropped as `y` here: the result is `b`.
    assert_eq!(kept(src, "g"), [Some(1)]);
    // The callee may also see the array through the other argument.
    assert_eq!(kept(src, "twice"), [None]);
}

/// The functions that call `g` directly (not in tail position).
fn direct_callers(m: &Module, g: &str) -> Vec<String> {
    let calls = |ins: &Instr| match ins {
        Instr::Let {
            rhs: Rhs::Call { func, .. },
            ..
        }
        | Instr::LetMulti { func, .. } => func == g,
        _ => false,
    };
    m.funcs
        .iter()
        .filter(|f| f.blocks.iter().any(|b| b.instrs.iter().any(calls)))
        .map(|f| f.name.clone())
        .collect()
}

/// A loop over a loop, as in fannkuch-redux: `flips` passes its array
/// through `rev`, a specialized function declared later.
const THROUGH_LOOP: &str = r#"
extern fn cirka_write_i64(i64) -> void

fn mk() -> ptr {
entry:
  let a = prim bytes_new(32)
  let w = prim bytes_set_i64(a, 0, 2)
  let v = prim bytes_set_i64(a, 1, 1)
  let u = prim bytes_set_i64(a, 2, 3)
  ret a
}

fn flips(p: ptr @owned, f: i64) -> (ptr, i64) {
entry:
  let ev = force p
  let k = prim bytes_get_i64(ev, 0)
  switch k { 0 => done, default => more }
done:
  ret (ev, f)
more:
  let r = call rev(ev, 0, k)
  let g = prim add(f, 1)
  tailcall flips(r, g)
}

fn rev(a: ptr @owned, lo: i64, hi: i64) -> ptr {
entry:
  let d = prim ge(lo, hi)
  switch d { 0 => body, default => done }
done:
  ret a
body:
  let c = prim bytes_unique(a)
  let x = prim bytes_get_i64(c, lo)
  let y = prim bytes_get_i64(c, hi)
  let w = prim bytes_set_i64(c, lo, y)
  let v = prim bytes_set_i64(c, hi, x)
  let l = prim add(lo, 1)
  let h = prim sub(hi, 1)
  tailcall rev(c, l, h)
}

fn main() -> i64 {
entry:
  let t = ARRAY
  BEFORE
  let (r, n) = call flips(t, 0)
  AFTER
  let x = prim bytes_get_i64(r, 1)
  drop r
  let _ = extern cirka_write_i64(n)
  let _ = extern cirka_write_i64(x)
  ret 0
}
"#;

fn through_loop(array: &str, before: &str, after: &str) -> String {
    THROUGH_LOOP
        .replace("ARRAY", array)
        .replace("  BEFORE\n", before)
        .replace("  AFTER\n", after)
}

#[test]
fn loops_are_specialized_through_loops_they_call() {
    let m = entered(&through_loop("call mk()", "", ""), 2);
    let u = func_text(&m, "flips$u");
    assert!(u.contains("call rev$u(p, 0, k)"), "{u}");
    assert!(u.contains("tailcall flips$u(r, g)"), "{u}");
    assert!(!u.contains("force"), "{u}");
    // The test at the entry of the outer loop replaces those of the inner.
    let f = func_text(&m, "flips");
    assert!(f.contains("prim is_value(p)"), "{f}");
    assert!(f.contains("prim is_unique(p)"), "{f}");
    // The cold code stays away from the hot functions.
    assert_eq!(direct_callers(&m, "rev$u"), ["flips$u"]);
    assert_eq!(direct_callers(&m, "rev$slow"), ["flips$slow"]);
    assert_eq!(direct_callers(&m, "rev$slow$u"), ["flips$slow$u"]);
    assert_eq!(hot_callers(&m, "flips"), Vec::<String>::new());
    assert_eq!(hot_callers(&m, "rev"), Vec::<String>::new());
    // Nothing checks the array in `flips`: after an iteration in the old
    // body the test of the entry is repeated, into the copies of the cold
    // path.
    let slow = func_text(&m, "flips$slow");
    assert!(slow.contains("tailcall flips$again(r, g)"), "{slow}");
    assert!(m.func("flips$again").unwrap().cold);
    let again = func_text(&m, "flips$again");
    assert!(again.contains("prim is_value(p)"), "{again}");
    assert!(again.contains("prim is_unique(p)"), "{again}");
    assert!(again.contains("tailcall flips$slow$u(p, f)"), "{again}");
    assert!(again.contains("tailcall flips$slow(p, f)"), "{again}");
    let evaluated = "  dup t\n  let v = force t\n  drop v\n";
    let read = "  let y = force t\n  let z = prim bytes_get_i64(y, 0)\n  drop y\n  \
                let _ = extern cirka_write_i64(z)\n";
    for (array, before, after, out) in [
        ("call mk()", "", "", "22"),
        ("mkthunk mk()", "", "", "22"),
        ("mkthunk mk()", evaluated, "", "22"),
        // The other owner must not see the writes.
        ("call mk()", "  dup t\n", read, "222"),
        ("mkthunk mk()", "  dup t\n", read, "222"),
    ] {
        let m = entered(&through_loop(array, before, after), 2);
        let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
        assert_eq!(r.stdout, out, "{array} {before}");
        assert_eq!(r.leaked, 0, "{array} {before}");
    }
}

#[test]
fn the_repeated_test_goes_to_the_copy_or_the_old_body() {
    // Before the entries are split, it joins the specialized loop.
    let src = through_loop("mkthunk mk()", "", "");
    let mut m = parse(FileId(0), &src).unwrap();
    assert_eq!(crate::uniq::specialize_loops(&mut m).len(), 2);
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    let again = func_text(&m, "flips$again");
    assert!(again.contains("tailcall flips$u(p, f)"), "{again}");
    assert!(again.contains("tailcall flips(p, f)"), "{again}");
    assert!(func_text(&m, "flips").contains("tailcall flips$again(r, g)"));
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!((r.stdout.as_str(), r.leaked), ("22", 0));
}

/// A loop whose iterations pass the array through other functions. `BODY`
/// is the iteration, and `NEXT` the array it passes on.
const THROUGH_CALL: &str = r#"
extern fn cirka_write_i64(i64) -> void

fn mk() -> ptr {
entry:
  let a = prim bytes_new(16)
  let w = prim bytes_set_i64(a, 1, 5)
  ret a
}

fn id(a: ptr @owned) -> ptr {
entry:
  ret a
}

fn ev(a: ptr @owned) -> ptr {
entry:
  let e = force a
  ret e
}

fn pair(a: ptr @owned) -> (i64, ptr) {
entry:
  ret (9, a)
}

fn other(a: ptr @owned) -> ptr {
entry:
  drop a
  let n = prim bytes_new(16)
  ret n
}

fn hold(s: ptr @owned) -> ptr {
entry:
  ret s
}

fn fill(a: ptr @owned, i: i64, n: i64) -> ptr {
entry:
  let d = prim ge(i, n)
  switch d { 0 => body, default => done }
done:
  ret a
body:
  BODY
  let j = prim add(i, 1)
  tailcall fill(NEXT, j, n)
}

fn main() -> i64 {
entry:
  ENTRY
  let r = call fill(t, 0, 2)
  AFTER
  let x = prim bytes_get_i64(r, 1)
  drop r
  let _ = extern cirka_write_i64(x)
  ret 0
}
"#;

fn through_call(body: &str, next: &str, entry: &str, after: &str) -> String {
    THROUGH_CALL
        .replace("  BODY\n", body)
        .replace("NEXT", next)
        .replace("  ENTRY\n", entry)
        .replace("  AFTER\n", after)
}

const FRESH: &str = "  let t = call mk()\n";
const LAZY: &str = "  let t = mkthunk mk()\n";

#[test]
fn checked_arrays_stay_checked_across_calls_that_keep_them() {
    let body = "  let e = force a\n  let c = prim bytes_unique(e)\n  \
                let w = prim bytes_set_i64(c, i, 9)\n  let r = call id(c)\n";
    for entry in [FRESH, LAZY] {
        let m = entered(&through_call(body, "r", entry, ""), 1);
        let slow = func_text(&m, "fill$slow");
        assert!(slow.contains("tailcall fill$slow$u(r, j, n)"), "{slow}");
        let u = func_text(&m, "fill$u");
        assert!(!u.contains("bytes_unique"), "{u}");
        assert!(u.contains("tailcall fill$u(r, j, n)"), "{u}");
        let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
        assert_eq!((r.stdout.as_str(), r.leaked), ("9", 0));
    }
}

#[test]
fn arrays_returned_by_calls_need_no_checks() {
    // Also for several results and for chains of removed values.
    for (body, write) in [
        (
            "  let e = force a\n  let r = call id(e)\n  let c = prim bytes_unique(r)\n  \
             let w = prim bytes_set_i64(c, i, 9)\n",
            "bytes_set_i64(r, i, 9)",
        ),
        (
            "  let e = force a\n  let (q, r) = call pair(e)\n  let c = prim bytes_unique(r)\n  \
             let w = prim bytes_set_i64(c, i, q)\n",
            "bytes_set_i64(r, i, q)",
        ),
        (
            "  let r = call id(a)\n  let e = force r\n  let c = prim bytes_unique(e)\n  \
             let w = prim bytes_set_i64(c, i, 9)\n",
            "bytes_set_i64(r, i, 9)",
        ),
    ] {
        for entry in [FRESH, LAZY] {
            let m = entered(&through_call(body, "c", entry, ""), 1);
            let u = func_text(&m, "fill$u");
            assert!(!u.contains("bytes_unique"), "{u}");
            assert!(!u.contains("force"), "{u}");
            assert!(u.contains(write), "{u}");
            assert!(u.contains("tailcall fill$u(r, j, n)"), "{u}");
            let f = func_text(&m, "fill");
            assert!(f.contains("prim is_value(a)"), "{f}");
            assert!(f.contains("prim is_unique(a)"), "{f}");
            let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
            assert_eq!((r.stdout.as_str(), r.leaked), ("9", 0), "{body}");
        }
    }
}

#[test]
fn a_kept_result_says_nothing_about_a_thunk() {
    // The thunk is unique, what it evaluates to is not: `ev` returns the
    // array the other owner holds. The entry must not take the thunk for
    // the array.
    let body = "  let r = call ev(a)\n  let c = prim bytes_unique(r)\n  \
                let w = prim bytes_set_i64(c, i, 9)\n";
    let entry = "  let s = prim bytes_new(16)\n  dup s\n  let t = mkthunk hold(s)\n";
    let after = "  let y = prim bytes_get_i64(s, 0)\n  drop s\n  \
                 let _ = extern cirka_write_i64(y)\n";
    let m = entered(&through_call(body, "c", entry, after), 1);
    let f = func_text(&m, "fill");
    assert!(f.contains("prim is_value(a)"), "{f}");
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!((r.stdout.as_str(), r.leaked), ("09", 0));
}

#[test]
fn arrays_are_lost_in_calls_that_do_not_keep_them() {
    let body = "  let r = call other(a)\n  let c = prim bytes_unique(r)\n  \
                let w = prim bytes_set_i64(c, i, 9)\n";
    let m = entered(&through_call(body, "c", FRESH, ""), 0);
    assert!(m.func("fill$u").is_none());
}

/// `g` needs `a` to be a value and unique, and `use_it` shows why.
const CONSUMING_LOOP: &str = r#"
extern fn cirka_write_i64(i64) -> void

fn mk() -> ptr {
entry:
  let a = prim bytes_new(16)
  let w = prim bytes_set_i64(a, 1, 5)
  ret a
}

fn g(a: ptr @owned, i: i64, acc: i64) -> i64 {
entry:
  let d = prim ge(i, 2)
  switch d { 0 => body, default => done }
done:
  drop a
  ret acc
body:
  let ev = force a
  let c = prim bytes_unique(ev)
  let x = prim bytes_get_i64(c, i)
  let w = prim bytes_set_i64(c, i, 1)
  let acc1 = prim add(acc, x)
  let j = prim add(i, 1)
  tailcall g(c, j, acc1)
}

fn use_it(a: ptr @owned, i: i64, n: i64) -> i64 {
entry:
  let d = prim ge(i, n)
  switch d { 0 => more, default => done }
done:
  let x = call g(a, 0, 0)
  ret x
more:
  let j = prim add(i, 1)
  tailcall use_it(a, j, n)
}

fn main() -> i64 {
entry:
  let t = ARRAY
  let r = call use_it(t, 0, 2)
  let _ = extern cirka_write_i64(r)
  ret 0
}
"#;

#[test]
fn callers_test_what_the_copies_they_call_assume() {
    let m = entered(&CONSUMING_LOOP.replace("ARRAY", "mkthunk mk()"), 2);
    let f = func_text(&m, "use_it");
    assert!(f.contains("prim is_value(a)"), "{f}");
    assert!(f.contains("prim is_unique(a)"), "{f}");
    assert!(func_text(&m, "use_it$u").contains("call g$u(a, 0, 0)"));
    assert_eq!(crate::interp::run(&m, b"", 1_000_000).unwrap().stdout, "5");
    let m = entered(&CONSUMING_LOOP.replace("ARRAY", "call mk()"), 2);
    assert_eq!(crate::interp::run(&m, b"", 1_000_000).unwrap().stdout, "5");
}

#[test]
fn copies_are_called_only_when_their_assumptions_hold() {
    // `f` assumes only that its array is a value, `g$u` a unique one.
    let src = r#"
extern fn cirka_write_i64(i64) -> void

fn g(a: ptr @owned, i: i64) -> ptr {
entry:
  let d = prim ge(i, 2)
  switch d { 0 => body, default => done }
done:
  ret a
body:
  let c = prim bytes_unique(a)
  let w = prim bytes_set_i64(c, i, 1)
  let j = prim add(i, 1)
  tailcall g(c, j)
}

fn f(a: ptr @owned, i: i64, n: i64, acc: i64) -> i64 {
entry:
  let d = prim ge(i, n)
  switch d { 0 => body, default => done }
done:
  drop a
  ret acc
body:
  let ev = force a
  dup ev
  let r = call g(ev, 0)
  let x = prim bytes_get_i64(r, 0)
  drop r
  let acc1 = prim add(acc, x)
  let j = prim add(i, 1)
  tailcall f(ev, j, n, acc1)
}

fn main() -> i64 {
entry:
  let t = prim bytes_new(16)
  let r = call f(t, 0, 2, 0)
  let _ = extern cirka_write_i64(r)
  ret 0
}
"#;
    let m = entered(src, 2);
    let u = func_text(&m, "f$u");
    assert!(
        u.contains("call g(ev, 0)") || u.contains("call g(a, 0)"),
        "{u}"
    );
    assert_eq!(direct_callers(&m, "g$u"), Vec::<String>::new());
    assert_eq!(crate::interp::run(&m, b"", 1_000_000).unwrap().stdout, "2");
}

/// `g$u` assumes both of its arrays; `f` can vouch only for the first.
#[test]
fn assumptions_that_remove_nothing_are_dropped() {
    let src = r#"
extern fn cirka_write_i64(i64) -> void

fn g(a: ptr @owned, b: ptr @owned, i: i64) -> ptr {
entry:
  let d = prim ge(i, 2)
  switch d { 0 => body, default => done }
done:
  drop b
  ret a
body:
  let c = prim bytes_unique(a)
  let e = prim bytes_unique(b)
  let w = prim bytes_set_i64(c, i, 1)
  let v = prim bytes_set_i64(e, i, 2)
  let j = prim add(i, 1)
  tailcall g(c, e, j)
}

fn f(x: ptr @owned, y: ptr @owned, i: i64, n: i64) -> ptr {
entry:
  let d = prim ge(i, n)
  switch d { 0 => body, default => done }
done:
  drop y
  ret x
body:
  dup y
  let r = call g(x, y, 0)
  let j = prim add(i, 1)
  tailcall f(r, y, j, n)
}

fn main() -> i64 {
entry:
  let x = prim bytes_new(16)
  let y = prim bytes_new(16)
  let r = call f(x, y, 0, 2)
  let v = prim bytes_get_i64(r, 1)
  drop r
  let _ = extern cirka_write_i64(v)
  ret 0
}
"#;
    let m = entered(src, 1);
    assert!(m.func("f$u").is_none());
}

#[test]
fn recursive_calls_of_the_copy_go_to_the_copy() {
    // As in quicksort: one recursive call in tail position, one not.
    let src = r#"
extern fn cirka_write_i64(i64) -> void

fn sort(a: ptr @owned, i: i64) -> ptr {
entry:
  let d = prim eq(i, 0)
  switch d { 0 => body, default => done }
done:
  ret a
body:
  let c = prim bytes_unique(a)
  let w = prim bytes_set_i64(c, 0, i)
  let j = prim sub(i, 1)
  let l = call sort(c, j)
  tailcall sort(l, j)
}

fn main() -> i64 {
entry:
  let t = prim bytes_new(16)
  let r = call sort(t, 3)
  let x = prim bytes_get_i64(r, 0)
  drop r
  let _ = extern cirka_write_i64(x)
  ret 0
}
"#;
    let m = entered(src, 1);
    let u = func_text(&m, "sort$u");
    assert!(u.contains("call sort$u(a, j)"), "{u}");
    assert!(u.contains("tailcall sort$u(l, j)"), "{u}");
    assert!(!u.contains("bytes_unique"), "{u}");
    assert_eq!(direct_callers(&m, "sort$u"), ["sort$u"]);
    // The old body stays on the cold path.
    let slow = func_text(&m, "sort$slow");
    assert!(slow.contains("call sort$slow(c, j)"), "{slow}");
    assert_eq!(direct_callers(&m, "sort$slow$u"), ["sort$slow$u"]);
    assert_eq!(crate::interp::run(&m, b"", 1_000_000).unwrap().stdout, "1");
}

#[test]
fn recursive_calls_with_other_arrays_stay_at_the_entry() {
    // The recursive call gets a shared array: it needs the check.
    let src = r#"
extern fn cirka_write_i64(i64) -> void

fn sort(a: ptr @owned, i: i64) -> ptr {
entry:
  let d = prim eq(i, 0)
  switch d { 0 => body, default => done }
done:
  ret a
body:
  let c = prim bytes_unique(a)
  let w = prim bytes_set_i64(c, 0, i)
  let j = prim sub(i, 1)
  let n = prim bytes_new(16)
  dup n
  let l = call sort(n, j)
  drop l
  let x = prim bytes_get_i64(n, 0)
  drop n
  let _ = extern cirka_write_i64(x)
  tailcall sort(c, j)
}

fn main() -> i64 {
entry:
  let t = prim bytes_new(16)
  let r = call sort(t, 3)
  drop r
  ret 0
}
"#;
    let m = entered(src, 1);
    let u = func_text(&m, "sort$u");
    assert!(u.contains("call sort(n, j)"), "{u}");
    assert_eq!(crate::interp::run(&m, b"", 1_000_000).unwrap().leaked, 0);
}

#[test]
fn cold_functions_round_trip_through_the_text_format() {
    let src = "cold fn f(x: i64) -> i64 {\nentry:\n  ret x\n}\n\nfn main() -> i64 {\nentry:\n  let r = call f(1)\n  ret r\n}\n";
    let m = parse(FileId(0), src).unwrap();
    assert!(m.func("f").unwrap().cold);
    assert!(!m.func("main").unwrap().cold);
    let printed = print_module(&m);
    assert!(printed.contains("cold fn f(x: i64)"), "{printed}");
    assert!(parse(FileId(0), &printed).unwrap().func("f").unwrap().cold);
}

// ---- FEAT-1012: evaluated results of unboxed tuples ----

/// Lowers a program where `pair` returns an unboxed tuple whose boxed
/// result is `res`, and `main` takes the call apart and stores the result
/// in a strict field; tells whether `main` forces it.
fn main_forces_result(res: &str) -> bool {
    let src = format!(
        "(data UTup2 (t0 t1) (UTup2 t0 t1))
         (data Box () (B (! Bytes)))
         (data Lazy () (L Bytes))
         (extern arg () Int#)
         (def pair (-> Int# (UTup2 Int# Bytes))
           (lam ((n Int#))
             (case n (c Int#) (UTup2 Int# Bytes)
               (0 (con UTup2 (Int# Bytes) 0 \"\"))
               (_ {res}))))
         (def main Int#
           (case (pair (extern arg)) (u (UTup2 Int# Bytes)) Int#
             ((UTup2 k s) (case (con B () s) (b Box) Int# ((B t) (prim bytes_len t))))))"
    );
    let core = cirka_core::parse_program(FileId(0), &src).unwrap();
    let m = lower::lower_program(&core).unwrap();
    let f = m.func("main").unwrap();
    crate::print::print_function(&m, f).contains("force ")
}

#[test]
fn evaluated_tuple_results_are_not_forced() {
    // Every return gives a string evaluated: a literal and a strict `let`.
    assert!(!main_forces_result(
        "(let! (s Bytes (prim bytes_new n)) (con UTup2 (Int# Bytes) 1 s))"
    ));
    // The field of a lazy constructor may be a thunk.
    assert!(main_forces_result(
        "(case (con L () (prim bytes_new n)) (l Lazy) (UTup2 Int# Bytes) ((L s) (con UTup2 (Int# Bytes) 1 s)))"
    ));
}

// ---- BUG-0014: lazily bound constructors ----

/// Lowers a program that binds `(con B () field)` lazily and uses it in one
/// branch only, and tells whether it builds a thunk for the constructor.
fn lazy_con_makes_thunk(field: &str) -> bool {
    lazy_con_of_makes_thunk("(! Int#)", field)
}

/// [`lazy_con_makes_thunk`] with the field of `B` declared as `decl`.
fn lazy_con_of_makes_thunk(decl: &str, field: &str) -> bool {
    let src = format!(
        "(data Box () (B {decl}))
         (def pick (-> Int# Int#)
           (lam ((n Int#))
             (let ((a Box (con B () {field})))
               (case n (k Int#) Int#
                 (0 3)
                 (_ (case a (s Box) Int# ((B v) v)))))))
         (def main Int# (pick 0))"
    );
    let core = cirka_core::parse_program(FileId(0), &src).unwrap();
    let m = lower::lower_program(&core).unwrap();
    print_module(&m).contains("mkthunk")
}

#[test]
fn lazy_constructors_wait_only_for_unsafe_strict_fields() {
    // Adding cannot fail, so the box is built where it is bound.
    assert!(!lazy_con_makes_thunk("(prim add n 1)"));
    // Dividing can: it has to wait until something demands the box.
    assert!(lazy_con_makes_thunk("(prim quot 7 n)"));
}

/// An unboxed field declared without `!` is computed when the constructor
/// is built all the same (BUG-0046).
#[test]
fn lazy_constructors_wait_for_unsafe_unboxed_fields() {
    assert!(!lazy_con_of_makes_thunk("Int#", "(prim add n 1)"));
    assert!(lazy_con_of_makes_thunk("Int#", "(prim quot 7 n)"));
}

// ---- BUG-0020: unevaluated variables in strict fields ----

/// Lowers `pick`, whose body `body` binds `(con W () …)` lazily (a strict
/// field of a boxed type) and uses it in one branch only, with `main`
/// passing `pick` an unevaluated argument `x`; tells whether a function of
/// `pick` builds a thunk.
fn lazy_wrap_makes_thunk(body: &str) -> bool {
    let src = format!(
        "(data Box () (B Int#))
         (data W () (W (! Box)))
         (def mk (-> Int# Box) (lam ((i Int#)) (con B () i)))
         (def use (-> W Int#)
           (lam ((a W)) (case a (s W) Int# ((W y) (case y (t Box) Int# ((B v) v))))))
         (def pick (-> Box (-> Int# Int#)) (lam ((x Box) (n Int#)) {body}))
         (def main Int# (pick (mk 4) 0))"
    );
    let core = cirka_core::parse_program(FileId(0), &src).unwrap();
    let m = lower::lower_program(&core).unwrap();
    m.funcs
        .iter()
        .filter(|f| f.name.starts_with("pick"))
        .any(|f| crate::print::print_function(&m, f).contains("mkthunk"))
}

#[test]
fn lazy_constructors_wait_for_unevaluated_variables() {
    let wrap =
        |v: &str| format!("(let ((a W (con W () {v}))) (case n (k Int#) Int# (0 3) (_ (use a))))");
    // A parameter may be a thunk: building `W x` would force it before
    // anything demands it.
    assert!(lazy_wrap_makes_thunk(&wrap("x")));
    // After a `case`, the scrutinee is a value.
    assert!(!lazy_wrap_makes_thunk(&format!(
        "(case x (xe Box) Int# ((B _) {}))",
        wrap("xe")
    )));
    // A captured value stays evaluated in the function that captures it.
    assert!(!lazy_wrap_makes_thunk(&format!(
        "(case x (xe Box) Int# ((B _)
           (let ((h (-> Int# Int#) (lam ((m Int#)) {}))) (h n))))",
        wrap("xe").replace("case n", "case m")
    )));
}

// ---- BUG-0339: accumulators that only the joint analysis proves ----

/// A loop like `Prelude.foldl$f5$w$w` (the copy of `foldl` for
/// `Game.Input`'s `pushEvent`) and `Vulkan.parseOne$w`: `loop` conses
/// onto the array that the worker `step` gives back, in the argument of
/// its tail call. `step` returns the list it was passed in the boxed field
/// of an unboxed tuple, with `ret` as the return of its last step. So `v`
/// is evaluated if `step`'s parameter is, which it is if `loop`'s is,
/// which it is if `v` is: only the parameters and the results analysed
/// together (`ww::whnf_params_and_results`) prove it, each analysis alone
/// proves neither.
fn joint_loop(ret: &str) -> String {
    "(data UTup2 (t0 t1) (UTup2 t0 t1))
     (data L () (N) (C Int# (! L)))
     (extern arg () Int#)
     (def step (-> L Int# (UTup2 L Int#))
       (lam ((u L) (i Int#))
         (case i (c Int#) (UTup2 L Int#)
           (0 RET)
           (_ (step u (prim sub i 1))))))
     (def loop (-> L Int# L)
       (lam ((a L) (n Int#))
         (case (step a n) (r (UTup2 L Int#)) L
           ((UTup2 v k)
             (case n (d Int#) L
               (0 v)
               (_ (loop (con C () n v) (prim sub n 1))))))))
     (def len (-> L Int# Int#)
       (lam ((l L) (a Int#))
         (case l (s L) Int#
           ((N) a)
           ((C x r) (len r (prim add a x))))))
     (def main Int#
       (let! (l L (loop (con N ()) 3)) (len l 0)))"
        .replace("RET", ret)
}

/// Whether Core → MIR makes a thunk in `loop` of [`joint_loop`] (and the
/// lowered module, for the messages).
fn joint_loop_thunks(core: &cirka_core::Program) -> (bool, Module) {
    let m = lower::lower_program(core).unwrap();
    let thunks = m
        .funcs
        .iter()
        .filter(|f| f.name.starts_with("loop"))
        .any(|f| crate::print::print_function(&m, f).contains("mkthunk"));
    (thunks, m)
}

/// The cons onto the accumulator in [`joint_loop`], whose `step` gives
/// back the list it was passed, is built at once, with no thunk (BUG-0339):
/// a thunk per step is a chain around the accumulator that forcing walks
/// recursively, as deep as the list is long. Core → MIR has to take the
/// facts of the joint analysis, as float-in does; the two analyses alone
/// prove neither `loop`'s parameter nor `step`'s result. Red until Core →
/// MIR uses the joint analysis (BUG-0339's second unit).
#[test]
fn lazy_cons_onto_jointly_evaluated_accumulators_is_built_at_once() {
    let core =
        cirka_core::parse_program(FileId(0), &joint_loop("(con UTup2 (L Int#) u 0)")).unwrap();
    assert!(cirka_core::lint::lint_program(&core).is_empty());
    assert!(!cirka_core::ww::whnf_params(&core)["loop"][0]);
    assert_eq!(
        cirka_core::ww::whnf_results(&core)["step"],
        vec![false, true]
    );
    let (params, results) = cirka_core::ww::whnf_params_and_results(&core);
    assert!(params["loop"][0] && params["step"][0], "{params:?}");
    assert_eq!(results["step"], vec![true, true]);
    let (thunks, mut m) = joint_loop_thunks(&core);
    assert!(!thunks, "{}", print_module(&m));
    crate::perceus::run(&mut m);
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    // 1 + 2 + 3: the list `loop` built, 1 :: 2 :: 3 :: Nil.
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!((r.exit_code, r.leaked), (6, 0));
}

/// The same loop where `step` returns a lazily bound thunk that may fail
/// in the boxed field: `v` may be a thunk, so the cons, which would force
/// it, stays a thunk with the joint analysis too.
#[test]
fn lazy_cons_onto_maybe_thunk_accumulators_stays_a_thunk() {
    let core = cirka_core::parse_program(
        FileId(0),
        &joint_loop(
            "(let ((t L (case (extern arg) (e Int#) L (0 (panic \"bad\" L)) (_ u))))
               (con UTup2 (L Int#) t 0))",
        ),
    )
    .unwrap();
    assert!(cirka_core::lint::lint_program(&core).is_empty());
    let (params, results) = cirka_core::ww::whnf_params_and_results(&core);
    assert!(!params["loop"][0], "{params:?}");
    assert_eq!(results["step"], vec![false, true]);
    let (thunks, m) = joint_loop_thunks(&core);
    assert!(thunks, "{}", print_module(&m));
}

/// A drop before a `switch` passes its reuse token to the arms (through
/// nested switches): an arm that allocates a cell of the same size reuses
/// it, the others free it (FEAT-0079).
#[test]
fn reuse_crosses_switch_arms() {
    let src = r#"
type P { P = 0 { a: i64, b: i64 } }
fn step(p: ptr @owned, k: i64) -> i64 {
entry:
  switch p { P.P => body }
body:
  let a = proj p P.P.a
  let b = proj p P.P.b
  drop p
  switch k { 0 => done, default => more }
done:
  ret a
more:
  let c = prim lt(a, b)
  switch c { 0 => again, default => last }
again:
  let q = alloc P.P(b, a)
  let k2 = prim sub(k, 1)
  let r = call step(q, k2)
  ret r
last:
  ret b
}
fn main() -> i64 {
entry:
  let p = alloc P.P(5, 2)
  let r = call step(p, 3)
  ret r
}
"#;
    let mut m = parse(FileId(0), src).unwrap();
    crate::reuse::optimize(&mut m);
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    let out = print_module(&m);
    assert!(out.contains("drop_reuse p"), "{out}");
    assert!(out.contains("alloc P.P(b, a) reuse"), "{out}");
    let f = m.func("step").unwrap();
    let freed = f
        .blocks
        .iter()
        .filter(|b| matches!(b.instrs.first(), Some(Instr::Drop(v)) if f.var_name(*v).starts_with("ru")))
        .count();
    assert_eq!(freed, 2, "{out}");
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!(r.leaked, 0);
    assert_eq!(r.stats.allocs, 1, "{:?}", r.stats);
}

/// A drop before a `switch` whose arms allocate nothing passes its token on
/// to the block where the arms join (FEAT-1034): the allocation there
/// reuses it, and an arm that leaves the function frees it.
#[test]
fn reuse_passes_through_a_join() {
    let src = r#"
type P { P = 0 { a: i64, b: i64 } }
fn step(p: ptr @owned, k: i64) -> i64 {
entry:
  switch p { P.P => body }
body:
  let a = proj p P.P.a
  let b = proj p P.P.b
  drop p
  switch k { 0 => left, 1 => right, default => out }
left:
  let x = prim add(a, 1)
  jump join(x)
right:
  let y = prim add(b, 2)
  jump join(y)
out:
  ret k
join(z: i64):
  let c = prim lt(z, 10)
  switch c { 0 => done, default => again }
done:
  ret z
again:
  let q = alloc P.P(z, a)
  let r = call step(q, 0)
  ret r
}
fn main() -> i64 {
entry:
  let p = alloc P.P(5, 2)
  let r = call step(p, 1)
  ret r
}
"#;
    let mut m = parse(FileId(0), src).unwrap();
    crate::reuse::optimize(&mut m);
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    let out = print_module(&m);
    assert!(out.contains("drop_reuse p"), "{out}");
    assert!(out.contains("alloc P.P(z, a) reuse"), "{out}");
    // `out` and `done` free the token.
    let f = m.func("step").unwrap();
    let freed: Vec<&str> = f
        .blocks
        .iter()
        .filter(|b| matches!(b.instrs.first(), Some(Instr::Drop(v)) if f.var_name(*v).starts_with("ru")))
        .map(|b| b.label.as_str())
        .collect();
    assert_eq!(freed, ["out", "done"], "{out}");
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!((r.exit_code, r.leaked), (10, 0));
    assert_eq!(r.stats.allocs, 1, "{:?}", r.stats);
}

/// The sinking of dups for fields of fields (BUG-0346). In `take` the dup
/// of `h` (a field of the pair `x`) moves across the match of the box `b`
/// (a single successor entered from its block alone) to the `drop x`, and
/// the dup of `p` (a field of the box, which is never dropped itself) moves
/// past the projection after it to the same drop: the backend sees
/// `dup p; dup h; drop x` and specializes both levels. In `branch` the box
/// is matched after a switch with two arms, so the dup of `h` stays where
/// it is.
#[test]
fn dups_of_fields_of_fields_sink_to_the_outer_drop() {
    let src = r#"
type C { C = 0 { h: ptr, t: ptr } }
type B { B = 0 { p: ptr, n: i64 } }
type I { I = 0 { v: i64 } }
type P { P = 0 { a: ptr, b: ptr, k: i64 } }

fn take(x: ptr) -> ptr {
entry:
  switch x { C.C => c }
c:
  let h = proj x C.C.h
  let b = proj x C.C.t
  switch b { B.B => inner }
inner:
  let p = proj b B.B.p
  let n = proj b B.B.n
  let r = alloc P.P(p, h, n)
  ret r
}

fn branch(x: ptr, k: i64) -> ptr {
entry:
  switch x { C.C => c }
c:
  let h = proj x C.C.h
  let b = proj x C.C.t
  switch k { 0 => zero, default => other }
zero:
  switch b { B.B => z1 }
z1:
  let p = proj b B.B.p
  let n = proj b B.B.n
  let r = alloc P.P(p, h, n)
  ret r
other:
  ret h
}

fn main() -> i64 {
entry:
  let i1 = alloc I.I(1)
  let i2 = alloc I.I(2)
  let b1 = alloc B.B(i2, 10)
  let x1 = alloc C.C(i1, b1)
  let r1 = call take(x1)
  switch r1 { P.P => m1 }
m1:
  let k1 = proj r1 P.P.k
  let i3 = alloc I.I(3)
  let i4 = alloc I.I(4)
  let b2 = alloc B.B(i4, 20)
  let x2 = alloc C.C(i3, b2)
  let r2 = call branch(x2, 0)
  switch r2 { P.P => m2 }
m2:
  let k2 = proj r2 P.P.k
  let s = prim add(k1, k2)
  ret s
}
"#;
    let mut m = parse(FileId(0), src).unwrap();
    crate::perceus::run(&mut m);
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    let take = crate::print::print_function(&m, m.func("take").unwrap());
    assert!(
        take.contains(
            "  let p = proj b B.B.p\n  let n = proj b B.B.n\n  dup p\n  dup h\n  drop x\n"
        ),
        "{take}"
    );
    assert_eq!(
        take.lines()
            .filter(|l| l.trim_start().starts_with("dup "))
            .count(),
        2,
        "{take}"
    );
    let branch = crate::print::print_function(&m, m.func("branch").unwrap());
    assert!(
        branch.contains("  let h = proj x C.C.h\n  dup h\n"),
        "{branch}"
    );
    assert!(
        branch.contains("  let n = proj b B.B.n\n  dup p\n  drop x\n"),
        "{branch}"
    );
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!((r.exit_code, r.leaked), (30, 0));
    assert_eq!(r.stats.allocs, 10, "{:?}", r.stats);
}

/// The types and the callee of the nested-drop tests (BUG-0347): a stream
/// cell `S.Cons(h, t)` whose tail is a box `L.L(v)`, as a lazy stream's
/// thunk sees it after the worker/wrapper split.
const NESTED_TYPES: &str = r#"
type S { Cons = 0 { h: ptr, t: ptr } }
type L { L = 0 { v: ptr } }
type I { I = 0 { v: i64 } }

fn step(h: ptr @owned, t: ptr @owned) -> (ptr, ptr) {
entry:
  ret (h, t)
}
"#;

/// The three cases of a call of `thunk` on a stream cell: both cells
/// unique; the cell shared (kept by the caller); the box shared (by two
/// cells, so the second call finds it unique again).
const NESTED_MAIN: &str = r#"
fn main() -> i64 {
entry:
  let i1 = alloc I.I(1)
  let i2 = alloc I.I(2)
  let l1 = alloc L.L(i2)
  let s1 = alloc S.Cons(i1, l1)
  let r1 = call thunk(s1)
  drop r1
  let i3 = alloc I.I(3)
  let i4 = alloc I.I(4)
  let l2 = alloc L.L(i4)
  let s2 = alloc S.Cons(i3, l2)
  dup s2
  let r2 = call thunk(s2)
  drop r2
  drop s2
  let i5 = alloc I.I(5)
  let i6 = alloc I.I(6)
  let i7 = alloc I.I(7)
  let l3 = alloc L.L(i7)
  dup l3
  let s3 = alloc S.Cons(i5, l3)
  let s4 = alloc S.Cons(i6, l3)
  let r3 = call thunk(s3)
  drop r3
  let r4 = call thunk(s4)
  drop r4
  ret 0
}
"#;

/// The lines of `f` in `m`, trimmed, with the token of a `drop_reuse`
/// left out (`drop_reuse x`), for comparing a sequence of instructions.
fn rc_lines(m: &Module, f: &str) -> Vec<String> {
    crate::print::print_function(m, m.func(f).unwrap())
        .lines()
        .map(|l| match l.find("= drop_reuse ") {
            Some(k) => l[k + 2..].to_string(),
            None => l.trim().to_string(),
        })
        .collect()
}

fn has_run(lines: &[String], want: &[&str]) -> bool {
    lines
        .windows(want.len())
        .any(|w| w.iter().zip(want).all(|(a, b)| a == b))
}

fn reusing_allocs(m: &Module, f: &str) -> usize {
    crate::print::print_function(m, m.func(f).unwrap())
        .lines()
        .filter(|l| l.contains("= alloc ") && l.contains(" reuse "))
        .count()
}

/// The thunk of `bench/lazy-nth` after BUG-0344 (BUG-0347): the cell is
/// matched in `entry`, the box in `c1`, and `c2` keeps only the box's
/// field `t`, so Perceus drops the cell after `dup t` and never drops the
/// box. The cell is known in `c2` from its single predecessor (ADR-424),
/// and the drop is split (`dup b; drop s; dup t; drop b`) because a box of
/// the same size is allocated after it: both cells are reused. The dup of
/// `h` then sinks to the cell's drop (BUG-0346). The counts are right in
/// the three cases of `NESTED_MAIN`: 2 + 0 + 1 + 2 reuses in `thunk`, and one
/// in `main`, whose `drop s2` (known from its `alloc`) gives the cell, unique
/// again by then, to `s3` (6 in all, no leak).
#[test]
fn nested_drop_is_split_when_the_box_can_be_reused() {
    let src = format!(
        "{NESTED_TYPES}
fn thunk(s: ptr @owned) -> ptr {{
entry:
  switch s {{ S.Cons => c1 }}
c1:
  let h = proj s S.Cons.h
  dup h
  let b = proj s S.Cons.t
  switch b {{ L.L => c2 }}
c2:
  let t = proj b L.L.v
  dup t
  drop s
  let (r, r1) = call step(h, t)
  let b2 = alloc L.L(r1)
  let c = alloc S.Cons(r, b2)
  ret c
}}
{NESTED_MAIN}"
    );
    let mut m = parse(FileId(0), &src).unwrap();
    crate::reuse::optimize(&mut m);
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    let lines = rc_lines(&m, "thunk");
    assert!(
        has_run(
            &lines,
            &[
                "let t = proj b L.L.v",
                "dup b",
                "dup h",
                "drop_reuse s",
                "dup t",
                "drop_reuse b",
            ]
        ),
        "{lines:#?}"
    );
    assert_eq!(reusing_allocs(&m, "thunk"), 2, "{lines:#?}");
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!((r.exit_code, r.leaked), (0, 0));
    assert_eq!(r.stats.reuses, 6, "{:?}", r.stats);
    // From scratch: Perceus places the dups and drops itself, and the
    // program still runs without a leak.
    let mut m2 = m.clone();
    crate::perceus::strip_rc(&mut m2);
    crate::perceus::run(&mut m2);
    let errs = crate::verify::verify_module(&m2);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    let r = crate::interp::run(&m2, b"", 1_000_000).unwrap();
    assert_eq!((r.exit_code, r.leaked), (0, 0));
}

/// The same shape in one block: the box is known from the `proj` of its
/// field, the cell from the arm into the block.
#[test]
fn nested_drop_is_split_in_one_block() {
    let src = format!(
        "{NESTED_TYPES}
fn thunk(s: ptr @owned) -> ptr {{
entry:
  switch s {{ S.Cons => c1 }}
c1:
  let h = proj s S.Cons.h
  let b = proj s S.Cons.t
  let t = proj b L.L.v
  dup h
  dup t
  drop s
  let (r, r1) = call step(h, t)
  let b2 = alloc L.L(r1)
  let c = alloc S.Cons(r, b2)
  ret c
}}
{NESTED_MAIN}"
    );
    let mut m = parse(FileId(0), &src).unwrap();
    crate::reuse::optimize(&mut m);
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    let lines = rc_lines(&m, "thunk");
    assert!(
        has_run(
            &lines,
            &["dup h", "dup b", "drop_reuse s", "dup t", "drop_reuse b"]
        ),
        "{lines:#?}"
    );
    assert_eq!(reusing_allocs(&m, "thunk"), 2, "{lines:#?}");
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!((r.exit_code, r.leaked), (0, 0));
    // As above: 2 + 0 + 1 + 2 in `thunk`, and `main` reuses the cell of `s2`.
    assert_eq!(r.stats.reuses, 6, "{:?}", r.stats);
}

/// Without an allocation of the box's size after the drop, the nested form
/// stays (the backend specializes it, BUG-0346): only the cell is reused.
#[test]
fn nested_drop_stays_without_an_allocation_of_the_box_size() {
    let src = format!(
        "{NESTED_TYPES}
fn thunk(s: ptr @owned) -> ptr {{
entry:
  switch s {{ S.Cons => c1 }}
c1:
  let h = proj s S.Cons.h
  dup h
  let b = proj s S.Cons.t
  switch b {{ L.L => c2 }}
c2:
  let t = proj b L.L.v
  dup t
  drop s
  let (r, r1) = call step(h, t)
  let c = alloc S.Cons(r, r1)
  ret c
}}
{NESTED_MAIN}"
    );
    let mut m = parse(FileId(0), &src).unwrap();
    crate::reuse::optimize(&mut m);
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    let lines = rc_lines(&m, "thunk");
    assert!(
        has_run(&lines, &["dup t", "dup h", "drop_reuse s"]),
        "{lines:#?}"
    );
    assert!(
        !lines
            .iter()
            .any(|l| l == "dup b" || l == "drop_reuse b" || l == "drop b"),
        "{lines:#?}"
    );
    assert_eq!(reusing_allocs(&m, "thunk"), 1, "{lines:#?}");
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!((r.exit_code, r.leaked), (0, 0));
}

/// When the block of the drop is a join, the cell is not known there and
/// gets no token; the box, known from the `proj` of its field in that
/// block, is still split off and reused.
#[test]
fn nested_drop_in_a_join_gives_no_token_for_the_cell() {
    let src = format!(
        "{NESTED_TYPES}
fn thunk(s: ptr @owned, k: i64) -> ptr {{
entry:
  switch s {{ S.Cons => c1 }}
c1:
  let h = proj s S.Cons.h
  dup h
  let b = proj s S.Cons.t
  switch k {{ 0 => l, default => r }}
l:
  jump c2
r:
  jump c2
c2:
  let t = proj b L.L.v
  dup t
  drop s
  let (x, x1) = call step(h, t)
  let b2 = alloc L.L(x1)
  let c = alloc S.Cons(x, b2)
  ret c
}}
{}",
        NESTED_MAIN
            .replace("call thunk(s1)", "call thunk(s1, 0)")
            .replace("call thunk(s2)", "call thunk(s2, 1)")
            .replace("call thunk(s3)", "call thunk(s3, 0)")
            .replace("call thunk(s4)", "call thunk(s4, 1)")
    );
    let mut m = parse(FileId(0), &src).unwrap();
    crate::reuse::optimize(&mut m);
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    let lines = rc_lines(&m, "thunk");
    assert!(!lines.iter().any(|l| l == "drop_reuse s"), "{lines:#?}");
    assert!(
        has_run(&lines, &["dup b", "drop s", "dup t", "drop_reuse b"]),
        "{lines:#?}"
    );
    assert_eq!(reusing_allocs(&m, "thunk"), 1, "{lines:#?}");
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!((r.exit_code, r.leaked), (0, 0));
}

// ---- BUG-0347: where the nested drop must not be split, or splits otherwise ----

/// The cases of `NESTED_MAIN`, with the shared cell last and dropped just
/// before `ret`, so that `main` itself has no drop of a known constructor
/// followed by an allocation: every reuse counted is one of `thunk`.
const NESTED_MAIN_LAST_SHARED: &str = r#"
fn main() -> i64 {
entry:
  let i1 = alloc I.I(1)
  let i2 = alloc I.I(2)
  let l1 = alloc L.L(i2)
  let s1 = alloc S.Cons(i1, l1)
  let r1 = call thunk(s1)
  drop r1
  let i5 = alloc I.I(5)
  let i6 = alloc I.I(6)
  let i7 = alloc I.I(7)
  let l3 = alloc L.L(i7)
  dup l3
  let s3 = alloc S.Cons(i5, l3)
  let s4 = alloc S.Cons(i6, l3)
  let r3 = call thunk(s3)
  drop r3
  let r4 = call thunk(s4)
  drop r4
  let i3 = alloc I.I(3)
  let i4 = alloc I.I(4)
  let l2 = alloc L.L(i4)
  let s2 = alloc S.Cons(i3, l2)
  dup s2
  let r2 = call thunk(s2)
  drop r2
  drop s2
  ret 0
}
"#;

/// The token of `let tok = drop_reuse x` in `f`.
fn reuse_token_of(m: &Module, f: &str, x: &str) -> Option<String> {
    let want = format!("drop_reuse {x}");
    crate::print::print_function(m, m.func(f).unwrap())
        .lines()
        .find_map(|l| {
            let (lhs, rhs) = l.trim().split_once(" = ")?;
            (rhs == want).then(|| lhs.trim_start_matches("let ").to_string())
        })
}

/// The token that the allocation of `v` in `f` reuses.
fn reused_by(m: &Module, f: &str, v: &str) -> Option<String> {
    let head = format!("let {v} = alloc ");
    crate::print::print_function(m, m.func(f).unwrap())
        .lines()
        .find_map(|l| {
            let l = l.trim();
            l.strip_prefix(&head)?
                .rsplit_once(" reuse ")
                .map(|(_, t)| t.to_string())
        })
}

fn optimized_and_verified(src: &str) -> Module {
    let mut m = parse(FileId(0), src).unwrap();
    crate::reuse::optimize(&mut m);
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    m
}

/// (a) The box is dup'd (kept in the result), so it is owned elsewhere and
/// its count is not the cell's alone: no split. Only the cell is reused.
#[test]
fn nested_drop_is_not_split_when_the_box_is_dupped() {
    let src = format!(
        "{NESTED_TYPES}
fn thunk(s: ptr @owned) -> ptr {{
entry:
  switch s {{ S.Cons => c1 }}
c1:
  let h = proj s S.Cons.h
  dup h
  let b = proj s S.Cons.t
  dup b
  switch b {{ L.L => c2 }}
c2:
  let t = proj b L.L.v
  dup t
  drop s
  let (r, r1) = call step(h, t)
  let b2 = alloc L.L(r1)
  let c = alloc S.Cons(r, b2)
  let p = alloc S.Cons(c, b)
  ret p
}}
{NESTED_MAIN_LAST_SHARED}"
    );
    let m = optimized_and_verified(&src);
    let lines = rc_lines(&m, "thunk");
    assert!(lines.iter().any(|l| l == "drop_reuse s"), "{lines:#?}");
    // `other[b]` (the dup, and the allocation of `p`): `b` keeps its one
    // `dup b` and is never dropped here.
    assert_eq!(lines.iter().filter(|l| *l == "dup b").count(), 1);
    assert!(
        !lines.iter().any(|l| l == "drop b" || l == "drop_reuse b"),
        "{lines:#?}"
    );
    // The cell takes the first allocation of its size (`c`); `b2` and `p`
    // allocate.
    assert_eq!(
        reused_by(&m, "thunk", "c"),
        reuse_token_of(&m, "thunk", "s")
    );
    assert_eq!(reusing_allocs(&m, "thunk"), 1, "{lines:#?}");
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!((r.exit_code, r.leaked), (0, 0));
    // The cell is unique in the first three calls, shared in the last.
    assert_eq!(r.stats.reuses, 3, "{:?}", r.stats);
}

/// (b) A `set` writes a field of the cell before the drop: the box read
/// from it may no longer be the one `drop y` reaches, so no split
/// (`written`). The cell itself is still reused. Not run: the `set` drops
/// nothing, so the old head would leak; only the shape is checked.
#[test]
fn nested_drop_is_not_split_after_a_set_on_the_cell() {
    let src = format!(
        "{NESTED_TYPES}
fn thunk(s: ptr @owned) -> ptr {{
entry:
  switch s {{ S.Cons => c1 }}
c1:
  let n = alloc I.I(9)
  set s S.Cons.h = n
  let h = proj s S.Cons.h
  let b = proj s S.Cons.t
  let t = proj b L.L.v
  dup h
  dup t
  drop s
  let (r, r1) = call step(h, t)
  let b2 = alloc L.L(r1)
  let c = alloc S.Cons(r, b2)
  ret c
}}
{NESTED_MAIN}"
    );
    let m = optimized_and_verified(&src);
    let lines = rc_lines(&m, "thunk");
    assert!(
        has_run(&lines, &["dup h", "dup t", "drop_reuse s"]),
        "{lines:#?}"
    );
    assert!(
        !lines
            .iter()
            .any(|l| l == "dup b" || l == "drop b" || l == "drop_reuse b"),
        "{lines:#?}"
    );
    assert_eq!(reused_by(&m, "thunk", "b2"), None);
    assert_eq!(reusing_allocs(&m, "thunk"), 1, "{lines:#?}");
}

/// (c) The only allocation of the box's size (`b2`) is taken by an earlier
/// drop of the same size in the block (`drop q`), as the pairing takes
/// them in order: no split, `q` and the cell are reused.
#[test]
fn nested_drop_is_not_split_when_an_earlier_drop_takes_the_allocation() {
    let src = format!(
        "{NESTED_TYPES}
fn thunk(s: ptr @owned, q: ptr @owned) -> ptr {{
entry:
  switch s {{ S.Cons => c1 }}
c1:
  let h = proj s S.Cons.h
  let b = proj s S.Cons.t
  let t = proj b L.L.v
  let qv = proj q L.L.v
  drop q
  dup h
  dup t
  drop s
  let (r, r1) = call step(h, t)
  let b2 = alloc L.L(r1)
  let c = alloc S.Cons(r, b2)
  ret c
}}
fn main() -> i64 {{
entry:
  let i1 = alloc I.I(1)
  let i2 = alloc I.I(2)
  let l1 = alloc L.L(i2)
  let s1 = alloc S.Cons(i1, l1)
  let i3 = alloc I.I(3)
  let q1 = alloc L.L(i3)
  let r1 = call thunk(s1, q1)
  drop r1
  ret 0
}}"
    );
    let m = optimized_and_verified(&src);
    let lines = rc_lines(&m, "thunk");
    assert!(
        has_run(&lines, &["dup h", "dup t", "drop_reuse s"]),
        "{lines:#?}"
    );
    assert!(
        !lines
            .iter()
            .any(|l| l == "dup b" || l == "drop b" || l == "drop_reuse b"),
        "{lines:#?}"
    );
    let tq = reuse_token_of(&m, "thunk", "q");
    assert!(tq.is_some(), "{lines:#?}");
    assert_eq!(reused_by(&m, "thunk", "b2"), tq);
    assert_eq!(
        reused_by(&m, "thunk", "c"),
        reuse_token_of(&m, "thunk", "s")
    );
    assert_eq!(reusing_allocs(&m, "thunk"), 2, "{lines:#?}");
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!((r.exit_code, r.leaked), (0, 0));
    assert_eq!(r.stats.reuses, 2, "{:?}", r.stats);
}

/// (d) The cell and the box have the same size (`L` in `L`), with two
/// allocations of that size: the cell's drop comes first and takes the
/// first one (`a1`), the box's the second (`a2`), in the split's
/// simulation and in the pairing alike.
#[test]
fn nested_drop_of_the_same_size_gives_the_first_allocation_to_the_cell() {
    let src = format!(
        "{NESTED_TYPES}
fn thunk(y: ptr @owned) -> ptr {{
entry:
  switch y {{ L.L => c1 }}
c1:
  let b = proj y L.L.v
  let c = proj b L.L.v
  dup c
  drop y
  let a1 = alloc L.L(c)
  let a2 = alloc L.L(a1)
  ret a2
}}
fn main() -> i64 {{
entry:
  let i1 = alloc I.I(1)
  let b1 = alloc L.L(i1)
  let y1 = alloc L.L(b1)
  let r1 = call thunk(y1)
  drop r1
  let i3 = alloc I.I(3)
  let b3 = alloc L.L(i3)
  dup b3
  let y3 = alloc L.L(b3)
  let y4 = alloc L.L(b3)
  let r3 = call thunk(y3)
  drop r3
  let r4 = call thunk(y4)
  drop r4
  let i2 = alloc I.I(2)
  let b2 = alloc L.L(i2)
  let y2 = alloc L.L(b2)
  dup y2
  let r2 = call thunk(y2)
  drop r2
  drop y2
  ret 0
}}"
    );
    let m = optimized_and_verified(&src);
    let lines = rc_lines(&m, "thunk");
    assert!(
        has_run(&lines, &["dup b", "drop_reuse y", "dup c", "drop_reuse b"]),
        "{lines:#?}"
    );
    let ty = reuse_token_of(&m, "thunk", "y");
    let tb = reuse_token_of(&m, "thunk", "b");
    assert!(ty.is_some() && tb.is_some() && ty != tb, "{lines:#?}");
    assert_eq!(reused_by(&m, "thunk", "a1"), ty);
    assert_eq!(reused_by(&m, "thunk", "a2"), tb);
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!((r.exit_code, r.leaked), (0, 0));
    // Both unique: 2; the box shared by two cells: 1, then 2; the cell
    // shared: 0.
    assert_eq!(r.stats.reuses, 5, "{:?}", r.stats);
}

const TWO_BOXES_TYPES: &str = "type P { P = 0 { a: ptr, b: ptr } }";

/// A cell with two boxes, both unique in the first call; in the second
/// the second box is shared (kept by `main`).
const TWO_BOXES_MAIN: &str = r#"
fn main() -> i64 {
entry:
  let i1 = alloc I.I(1)
  let i2 = alloc I.I(2)
  let l1 = alloc L.L(i1)
  let l2 = alloc L.L(i2)
  let y1 = alloc P.P(l1, l2)
  let r1 = call thunk(y1)
  drop r1
  let i3 = alloc I.I(3)
  let i4 = alloc I.I(4)
  let l3 = alloc L.L(i3)
  let l4 = alloc L.L(i4)
  dup l4
  let y2 = alloc P.P(l3, l4)
  let r2 = call thunk(y2)
  drop r2
  drop l4
  ret 0
}
"#;

/// (e) Two boxes, each with its field dup'd, and an allocation for each:
/// both are split off, in the order of their dups, and each takes the
/// allocations in that order (cell `p`, `b1` `n1`, `b2` `n2`).
#[test]
fn nested_drop_with_two_boxes_splits_both() {
    let src = format!(
        "{NESTED_TYPES}{TWO_BOXES_TYPES}
fn thunk(y: ptr @owned) -> ptr {{
entry:
  switch y {{ P.P => c1 }}
c1:
  let b1 = proj y P.P.a
  let b2 = proj y P.P.b
  let x1 = proj b1 L.L.v
  let x2 = proj b2 L.L.v
  dup x1
  dup x2
  drop y
  let n1 = alloc L.L(x1)
  let n2 = alloc L.L(x2)
  let p = alloc P.P(n1, n2)
  ret p
}}
{TWO_BOXES_MAIN}"
    );
    let m = optimized_and_verified(&src);
    let lines = rc_lines(&m, "thunk");
    assert!(
        has_run(
            &lines,
            &[
                "dup b1",
                "dup b2",
                "drop_reuse y",
                "dup x1",
                "drop_reuse b1",
                "dup x2",
                "drop_reuse b2",
            ]
        ),
        "{lines:#?}"
    );
    assert_eq!(
        reused_by(&m, "thunk", "p"),
        reuse_token_of(&m, "thunk", "y")
    );
    assert_eq!(
        reused_by(&m, "thunk", "n1"),
        reuse_token_of(&m, "thunk", "b1")
    );
    assert_eq!(
        reused_by(&m, "thunk", "n2"),
        reuse_token_of(&m, "thunk", "b2")
    );
    assert_eq!(reusing_allocs(&m, "thunk"), 3, "{lines:#?}");
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!((r.exit_code, r.leaked), (0, 0));
    // 3 in the first call; 2 in the second (`b2` is shared).
    assert_eq!(r.stats.reuses, 5, "{:?}", r.stats);
}

/// (e) Two boxes but one allocation of their size: the first box in the
/// order of the dups takes it, whatever field it is built from; the
/// second keeps the nested form (`dup x2` before the cell's drop).
#[test]
fn nested_drop_with_two_boxes_and_one_allocation_splits_the_first() {
    let src = format!(
        "{NESTED_TYPES}{TWO_BOXES_TYPES}
fn thunk(y: ptr @owned) -> ptr {{
entry:
  switch y {{ P.P => c1 }}
c1:
  let b1 = proj y P.P.a
  let b2 = proj y P.P.b
  let x1 = proj b1 L.L.v
  let x2 = proj b2 L.L.v
  dup x1
  dup x2
  drop y
  let n = alloc L.L(x2)
  let p = alloc P.P(x1, n)
  ret p
}}
{TWO_BOXES_MAIN}"
    );
    let m = optimized_and_verified(&src);
    let lines = rc_lines(&m, "thunk");
    assert!(
        has_run(
            &lines,
            &[
                "dup x2",
                "dup b1",
                "drop_reuse y",
                "dup x1",
                "drop_reuse b1",
            ]
        ),
        "{lines:#?}"
    );
    assert!(
        !lines
            .iter()
            .any(|l| l == "dup b2" || l == "drop b2" || l == "drop_reuse b2"),
        "{lines:#?}"
    );
    assert_eq!(
        reused_by(&m, "thunk", "p"),
        reuse_token_of(&m, "thunk", "y")
    );
    assert_eq!(
        reused_by(&m, "thunk", "n"),
        reuse_token_of(&m, "thunk", "b1")
    );
    assert_eq!(reusing_allocs(&m, "thunk"), 2, "{lines:#?}");
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!((r.exit_code, r.leaked), (0, 0));
    assert_eq!(r.stats.reuses, 4, "{:?}", r.stats);
}

/// (f) The box's field dup'd twice (the backend's drop specialization
/// falls back to the generic drop): both dups move after the cell's drop,
/// so the field still gains two, and the result is balanced: it passes
/// the verifier and runs without a leak in the four cases, from the
/// split and from scratch (Perceus again, then the reuse analysis).
#[test]
fn nested_drop_with_a_field_dupped_twice_stays_balanced() {
    let src = format!(
        "{NESTED_TYPES}
fn thunk(s: ptr @owned) -> ptr {{
entry:
  switch s {{ S.Cons => c1 }}
c1:
  let b = proj s S.Cons.t
  let t = proj b L.L.v
  dup t
  dup t
  drop s
  let (r, r1) = call step(t, t)
  let b2 = alloc L.L(r1)
  let c = alloc S.Cons(r, b2)
  ret c
}}
{NESTED_MAIN_LAST_SHARED}"
    );
    let m = optimized_and_verified(&src);
    let lines = rc_lines(&m, "thunk");
    assert!(
        has_run(
            &lines,
            &["dup b", "drop_reuse s", "dup t", "dup t", "drop_reuse b"]
        ),
        "{lines:#?}"
    );
    assert_eq!(lines.iter().filter(|l| *l == "dup t").count(), 2);
    assert_eq!(reusing_allocs(&m, "thunk"), 2, "{lines:#?}");
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!((r.exit_code, r.leaked), (0, 0));
    // 2 + 1 + 2 + 0, as in `nested_drop_is_split_when_the_box_can_be_reused`.
    assert_eq!(r.stats.reuses, 5, "{:?}", r.stats);
    let mut m2 = m.clone();
    crate::perceus::strip_rc(&mut m2);
    crate::perceus::run(&mut m2);
    let errs = crate::verify::verify_module(&m2);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    let r = crate::interp::run(&m2, b"", 1_000_000).unwrap();
    assert_eq!((r.exit_code, r.leaked), (0, 0));
}

// ---- FEAT-0092: strict arrays ----

/// Lowers a program that stores computed elements in a boxed array and reads
/// one back, with the arrays of the program strict (ADR-107) or not; returns
/// the printed module (before Perceus) and checks that it computes 25
/// without leaks.
fn array_store_and_read(strict: bool) -> String {
    let src = "(data Int () (I# Int#))
         (def sq (-> Int# Int) (lam ((n Int#)) (con I# () (prim mul n n))))
         (def main Int#
           (let! (arr (Array Int) (prim array_new (Int) 3 (sq 4)))
             (let! (w Unit# (prim array_set (Int) arr 1 (sq 5)))
               (case (prim array_get (Int) arr 1) (e Int) Int#
                 ((I# v) v)))))";
    let mut core = cirka_core::parse_program(FileId(0), src).unwrap();
    core.strict_arrays = strict;
    let mut m = lower::lower_program(&core).unwrap();
    let printed = print_module(&m);
    crate::perceus::run(&mut m);
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!((r.exit_code, r.leaked), (25, 0));
    printed
}

#[test]
fn strict_arrays_store_values_and_read_without_forcing() {
    // Lazy elements (aCHC): the stores build thunks, the read forces.
    let lazy = array_store_and_read(false);
    assert!(lazy.contains("mkthunk"), "{lazy}");
    assert!(lazy.contains("force"), "{lazy}");
    // Strict elements (CirkaLang): the stores call `sq` first, and the read
    // is a value.
    let strict = array_store_and_read(true);
    assert!(!strict.contains("mkthunk"), "{strict}");
    assert!(!strict.contains("force"), "{strict}");
    assert!(strict.contains("call sq(4)"), "{strict}");
}

/// Core → MIR keeps the frontend's record of the declarations that use C
/// `long` (`Program::c_long_uses`, BUG-0200), which the text forms leave
/// out: the backend refuses them for a target whose C `long` is 32 bits.
#[test]
fn lowering_keeps_the_c_long_uses() {
    let mut core = cirka_core::parse_program(FileId(0), "(def main Int# 7)").unwrap();
    assert!(core.c_long_uses.is_empty());
    core.c_long_uses.push(cirka_core::CLongUse {
        what: "extern `labs`".into(),
        ty: "CLong".into(),
        c: cirka_core::CModelInt::Long,
    });
    let m = lower::lower_program(&core).unwrap();
    assert_eq!(m.c_long_uses, core.c_long_uses);
}

/// Which globals are static constructor objects (FEAT-1006): an init that
/// only builds one constructor with fields from constants, globals and
/// constructors without fields, and returns it.
#[test]
fn static_globals_by_the_shape_of_their_init() {
    let src = "type Int { I = 0 { v: i64 } }
type Bool { False = 0 {}, True = 1 {} }
type Pair { P = 0 { a: ptr, b: ptr } }
extern fn cirka_write_i64(i64) -> void
global k = k_init
global p = p_init
global loud = loud_init
global alias = alias_init
global two = two_init
global bare = bare_init
global clo = clo_init

fn k_init() -> ptr {
entry:
  let r = alloc Int.I(7)
  ret r
}

fn p_init() -> ptr {
entry:
  let a = global k
  let t = alloc Bool.True()
  let r = alloc Pair.P(a, t)
  ret r
}

fn loud_init() -> ptr {
entry:
  let _ = extern cirka_write_i64(1)
  let r = alloc Int.I(5)
  ret r
}

fn alias_init() -> ptr {
entry:
  let g = global k
  ret g
}

fn two_init() -> ptr {
entry:
  jump done()
done:
  let r = alloc Int.I(2)
  ret r
}

fn bare_init() -> ptr {
entry:
  let r = alloc Bool.True()
  ret r
}

fn id(x: ptr @owned) -> ptr {
entry:
  ret x
}

fn clo_init() -> ptr {
entry:
  let f = mkclosure id()
  let r = alloc Pair.P(f, f)
  ret r
}

fn main() -> i64 {
entry:
  ret 0
}
";
    let m = parse(FileId(0), src).unwrap();
    let st = m.static_globals();
    let mut names: Vec<&str> = st.keys().map(|s| s.as_str()).collect();
    names.sort();
    assert_eq!(names, ["k", "p"]);
    let int = m.find_ctor("Int", "I").unwrap();
    assert_eq!(
        st["k"],
        StaticCon {
            ctor: int,
            fields: vec![StaticField::Const(Const::Int(7, Ty::I64))],
        }
    );
    let tru = m.find_ctor("Bool", "True").unwrap();
    assert_eq!(
        st["p"].fields,
        vec![StaticField::Global("k".into()), StaticField::Fieldless(tru)]
    );
    // The results of `global` are static variables: no `dup` / `drop`.
    let p = m.func("p_init").unwrap();
    let statics = p.static_vars(|c| m.fieldless(c));
    assert!(statics[0] && statics[1] && !statics[2], "{statics:?}");
}

// ---- FEAT-0145: `raise_io` and `cleanup` ----

/// The MIR of `thrower`, whose body is `throw`.
fn thrower_mir(throw: &str) -> String {
    let src = format!(
        "(data Int () (I# Int#))
         (def thrower (-> Unit# Int) (lam ((w Unit#)) {throw}))
         (def main Int# (case (thrower unit) (r Int) Int# ((I# v) v)))"
    );
    let core = cirka_core::parse_program(FileId(0), &src).unwrap();
    assert!(cirka_core::lint::lint_program(&core).is_empty());
    let m = lower::lower_program(&core).unwrap();
    crate::print::print_function(&m, m.func("thrower").unwrap())
}

/// `raise_io` (06-ir.md §1.8) is the MIR `raise` that `raise` is: the
/// state token is not passed on.
#[test]
fn raise_io_lowers_like_raise() {
    let raise = thrower_mir("(prim raise (Int) (cast \"boom\" Any))");
    assert!(raise.contains("raise "), "{raise}");
    assert_eq!(
        thrower_mir("(prim raise_io (Int) (cast \"boom\" Any) w)"),
        raise
    );
}

/// A `cleanup` that reaches Core → MIR is an internal error, reported
/// without a panic: `opt::resolve_cleanups` replaces it first.
#[test]
fn cleanup_in_core_to_mir_is_an_internal_error() {
    let src = "(data Int () (I# Int#))
         (def main Int#
           (case (prim cleanup (Int) (lam ((w Unit#)) (con I# () 1))
                   (lam ((e Any) (w1 Unit#)) unit) unit)
             (r Int) Int# ((I# v) v)))";
    let mut core = cirka_core::parse_program(FileId(0), src).unwrap();
    assert!(cirka_core::lint::lint_program(&core).is_empty());
    let errs = lower::lower_program(&core).unwrap_err();
    assert!(
        errs.iter().any(|d| d.message.starts_with("ICE: `cleanup`")),
        "{errs:?}"
    );
    assert_eq!(cirka_core::opt::resolve_cleanups(&mut core).unwrap(), 1);
    assert!(lower::lower_program(&core).is_ok());
}

/// The interpreter ends a program with the runtime's exit status
/// (05-runtime.md §7, BUG-0050): an exit code outside 0..=255 (`main`'s
/// result, `cirka_exit`'s argument, the uncaught-exception hook's result)
/// is 255, and `cirka_exit_signal` is 128 + the signal when its default
/// action ends the process, else 255.
#[test]
fn exit_codes_follow_the_runtime_rule() {
    let run = |body: &str, hook: bool| {
        let src = format!(
            "type Int {{ I = 0 {{ v: i64 }} }}
extern fn cirka_exit(i64) -> void
extern fn cirka_exit_signal(i64) -> void
fn hook(e: ptr @owned) -> i64 {{
entry:
  let v = proj e Int.I.v
  drop e
  ret v
}}

fn main() -> i64 {{
entry:
{body}
}}
"
        );
        let mut m = parse(FileId(0), &src).unwrap();
        if hook {
            m.uncaught_hook = Some("hook".into());
        }
        let errs = crate::verify::verify_module(&m);
        assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
        crate::interp::run(&m, b"", 1_000_000).unwrap().exit_code
    };
    for (code, status) in [(7i64, 7), (255, 255), (256, 255), (-1, 255), (1 << 32, 255)] {
        assert_eq!(run(&format!("  ret {code}"), false), status, "main {code}");
        let exit = format!("  let _ = extern cirka_exit({code})\n  ret 0");
        assert_eq!(run(&exit, false), status, "exit {code}");
        let raise = format!("  let x = alloc Int.I({code})\n  raise x");
        assert_eq!(run(&raise, true), status, "hook {code}");
    }
    for (sig, status) in [
        (1, 129),
        (15, 143),
        (20, 255),
        (17, 255),
        (32, 255),
        (64, 192),
        (0, 255),
        (65, 255),
    ] {
        let body = format!("  let _ = extern cirka_exit_signal({sig})\n  ret 0");
        assert_eq!(run(&body, false), status, "signal {sig}");
    }
    // The signals that end the process: the runtime's table (its unit test
    // `exit_codes_and_signals` lists the same).
    let ending: Vec<i64> = (-1..=70)
        .filter(|&s| crate::interp::signal_status(s) != 255)
        .collect();
    let mut want: Vec<i64> = (1..=16).collect();
    want.extend([24, 25, 26, 27, 29, 30, 31]);
    want.extend(34..=64);
    assert_eq!(ending, want);
}

/// The uncaught-exception hook (FEAT-0145, 06-ir.md §1.8) must be a
/// function `(ptr) -> i64` of the module (M0103). The interpreter calls it
/// with an exception that is not a message of the runtime, where a program
/// that does not unwind raises it, and its result is the exit code;
/// without a hook the exception is reported as one that is not a message.
#[test]
fn uncaught_hook_is_verified_and_called() {
    let src = "type Int { I = 0 { v: i64 } }
fn hook(e: ptr @owned) -> i64 {
entry:
  let v = proj e Int.I.v
  drop e
  ret v
}

fn wrong(n: i64) -> i64 {
entry:
  ret n
}

fn main() -> i64 {
entry:
  let x = alloc Int.I(7)
  raise x
}
";
    let mut m = parse(FileId(0), src).unwrap();
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!(
        (r.exit_code, r.stderr.as_str()),
        (1, "panic: uncaught exception\n")
    );
    m.uncaught_hook = Some("hook".into());
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!((r.exit_code, r.stderr.as_str(), r.leaked), (7, "", 0));
    for bad in ["wrong", "nothing"] {
        m.uncaught_hook = Some(bad.into());
        let errs = crate::verify::verify_module(&m);
        assert!(
            errs.iter().any(|e| e.code.as_deref() == Some("M0103")),
            "{bad}: {}",
            crate::verify::render_errors(&errs)
        );
    }
}

/// A long chain of lazy arguments nests thunks in thunks (`1 + (1 + …)`
/// in aCHC). Lowering lifts them in about linear time (BUG-0070): the
/// lifted names stop growing after three levels (they grew with the depth,
/// and every later pass with them), and the program computes the same.
#[test]
fn nested_thunks_get_bounded_names() {
    // The sum is the exit code, which stays below 256.
    const N: i32 = 250;
    let mut e = "(mk 1)".to_string();
    for _ in 0..N {
        e = format!("(add2 (mk 1) {e})");
    }
    let src = format!(
        "(data Box () (B Int#))
         (def mk (-> Int# Box) (lam ((i Int#)) (con B () i)))
         (def get (-> Box Int#) (lam ((b Box)) (case b (s Box) Int# ((B v) v))))
         (def add2 (-> Box (-> Box Box))
           (lam ((a Box) (b Box)) (con B () (prim add (get a) (get b)))))
         (def main Int# (get {e}))"
    );
    let core = cirka_core::parse_program(FileId(0), &src).unwrap();
    let mut m = lower::lower_program(&core).unwrap();
    let thunks = m.funcs.iter().filter(|f| f.name.contains("$thk")).count();
    assert!(thunks >= N as usize, "{thunks} thunks");
    let longest = m.funcs.iter().map(|f| f.name.len()).max().unwrap();
    assert!(longest < 40, "a name of {longest} characters");
    crate::perceus::run(&mut m);
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    // Forcing the nest recurses in the interpreter.
    let r = std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || crate::interp::run(&m, b"", 100_000_000).unwrap())
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(r.exit_code, N + 1);
    assert_eq!(r.leaked, 0);
}

/// A variable that one path into a join does not define is not defined
/// after the join, whatever its count (BUG-0147). The diagnostic names the
/// variable, the join and a predecessor on whose path it is missing.
#[test]
fn partly_defined_variables_at_joins() {
    let main0 = "fn main() -> i64 { entry: ret 0 }";
    // A diamond where only one arm defines an integer.
    let e = verify_errors(&format!(
        "fn f(n: i64) -> i64 {{
entry:
  switch n {{ 0 => skip, default => def }}
def:
  let x = prim mul(n, 10)
  jump j
skip:
  jump j
j:
  let r = prim add(n, x)
  ret r
}}
{main0}"
    ));
    assert!(
        e.contains(
            "block `j`: use of `x`, which is not defined on every path into block `j` (not on the path from block `skip`)"
        ),
        "{e}"
    );
    // A `proj`-borrowed value defined on one path only.
    let e = verify_errors(&format!(
        "type Box {{ Box = 0 {{ v: ptr }} }}
fn f(p: ptr @borrowed, n: i64) -> i64 {{
entry:
  switch n {{ 0 => skip, default => def }}
def:
  let a = proj p Box.Box.v
  jump j
skip:
  jump j
j:
  let w = proj a Box.Box.v
  let k = proj w Box.Box.v
  ret n
}}
{main0}"
    ));
    assert!(
        e.contains("use of `a`, which is not defined on every path into block `j`"),
        "{e}"
    );
    // The use comes after a later block, not in the join itself.
    let e = verify_errors(&format!(
        "fn f(n: i64) -> i64 {{
entry:
  switch n {{ 0 => skip, default => def }}
def:
  let x = prim mul(n, 10)
  jump j
skip:
  jump j
j:
  jump k
k:
  ret x
}}
{main0}"
    ));
    assert!(
        e.contains("block `k`: use of `x`, which is not defined on every path into block `j` (not on the path from block `skip`)"),
        "{e}"
    );
    // A back edge narrows the state of a block processed before it: the
    // block is processed again.
    let e = verify_errors(&format!(
        "fn f(n: i64) -> i64 {{
entry:
  switch n {{ 0 => a, default => b }}
a:
  let x = prim mul(n, 10)
  jump h
b:
  jump l
h:
  let y = prim add(x, 1)
  jump l
l:
  let c = prim lt(n, 5)
  switch c {{ 1 => h, default => out }}
out:
  ret n
}}
{main0}"
    ));
    assert!(
        e.contains(
            "block `h`: use of `x`, which is not defined on every path into block `h` (not on the path from block `l`)"
        ),
        "{e}"
    );
}

/// Variables defined on every path into a join, and loops that carry
/// values in block parameters, still verify (BUG-0147).
#[test]
fn fully_defined_variables_at_joins() {
    let ok = verify_errors(
        "fn f(n: i64) -> i64 {
entry:
  let x = prim mul(n, 10)
  switch n { 0 => a, default => b }
a:
  let y = prim add(x, 1)
  jump j(y)
b:
  let z = prim add(x, 2)
  jump j(z)
j(r: i64):
  let s = prim add(r, x)
  ret s
}
fn g(n: i64) -> i64 {
entry:
  let one = prim add(0, 1)
  jump h(n, 0)
h(i: i64, acc: i64):
  let c = prim lt(i, 1)
  switch c { 1 => out, default => body }
body:
  let t = prim mul(i, 2)
  let acc1 = prim add(acc, t)
  let i1 = prim sub(i, one)
  jump h(i1, acc1)
out:
  ret acc
}
fn main() -> i64 {
entry:
  let a = call f(1)
  let b = call g(3)
  let r = prim add(a, b)
  ret r
}
",
    );
    assert!(ok.is_empty(), "{ok}");
}

/// A `switch`'s default target must not have block parameters either:
/// only `jump` passes block arguments (BUG-0147).
#[test]
fn switch_default_targets_have_no_parameters() {
    let e = verify_errors(
        "fn f(n: i64) -> i64 {
entry:
  switch n { 0 => a, default => j }
a:
  jump j(n)
j(x: i64):
  ret x
}
fn main() -> i64 { entry: ret 0 }
",
    );
    assert!(
        e.contains("block `entry`: switch targets must not have block parameters"),
        "{e}"
    );
    assert!(
        e.contains("use of `x`, which is not defined on every path into block `j`"),
        "{e}"
    );
}

// ---- BUG-0271: a `jump` that redefines an owned block parameter ----

/// A loop whose body never consumes the old block parameter: the `jump`
/// redefines `p` while it is still owned, so the reference leaks.
const BUG_0271_LEAKING_LOOP: &str = "type Int { I = 0 { v: i64 } }
fn main() -> i64 {
entry:
  let a = alloc Int.I(3)
  jump head(a)
head(p: ptr):
  let x = proj p Int.I.v
  switch x { 0 => out, default => body }
body:
  let q = alloc Int.I(0)
  jump head(q)
out:
  drop p
  ret 0
}
";

#[test]
fn jump_must_not_redefine_an_owned_block_parameter() {
    let e = verify_errors(BUG_0271_LEAKING_LOOP);
    assert_eq!(
        e,
        "error[M0100]: in function `main`, block `body`: `jump head` redefines `p` while it is still owned (it could never be dropped)\n"
    );
    // A `dup` before passing the parameter on keeps a second reference
    // that nothing drops either.
    let e = verify_errors(
        "type Int { I = 0 { v: i64 } }
fn main() -> i64 {
entry:
  let a = alloc Int.I(3)
  jump head(a)
head(p: ptr):
  let x = proj p Int.I.v
  switch x { 0 => out, default => body }
body:
  dup p
  jump head(p)
out:
  drop p
  ret 0
}
",
    );
    assert!(
        e.contains("block `body`: `jump head` redefines `p` while it is still owned"),
        "{e}"
    );
}

/// Loops that pass the old parameter on, drop it before the jump, or
/// carry only uncounted values (integers, static objects) still verify.
#[test]
fn loops_that_consume_their_block_parameters_verify() {
    let ok = verify_errors(
        "type Int { I = 0 { v: i64 } }
type Bool { False = 0 {}, True = 1 {} }
fn pass_on(n: i64) -> i64 {
entry:
  let a = alloc Int.I(n)
  jump head(a)
head(p: ptr):
  let x = proj p Int.I.v
  switch x { 0 => out, default => body }
body:
  jump head(p)
out:
  drop p
  ret 0
}
fn drop_first(n: i64) -> i64 {
entry:
  let a = alloc Int.I(n)
  jump head(a)
head(p: ptr):
  let x = proj p Int.I.v
  switch x { 0 => out, default => body }
body:
  drop p
  let x1 = prim sub(x, 1)
  let q = alloc Int.I(x1)
  jump head(q)
out:
  drop p
  ret 0
}
fn count(n: i64) -> i64 {
entry:
  jump head(n, 0)
head(i: i64, acc: i64):
  switch i { 0 => out, default => body }
body:
  let i1 = prim sub(i, 1)
  let acc1 = prim add(acc, i)
  jump head(i1, acc1)
out:
  ret acc
}
fn flags(n: i64) -> i64 {
entry:
  let f0 = alloc Bool.False()
  jump head(f0, n)
head(fl: ptr, i: i64):
  switch i { 0 => out, default => body }
body:
  let t = alloc Bool.True()
  let i1 = prim sub(i, 1)
  jump head(t, i1)
out:
  switch fl { Bool.False => no, Bool.True => yes }
no:
  ret 0
yes:
  ret 1
}
fn main() -> i64 { entry: ret 0 }
",
    );
    assert!(ok.is_empty(), "{ok}");
}

/// Perceus drops the old block parameter of a loop before the `jump`
/// redefines it, so its output passes the stricter check (BUG-0271).
#[test]
fn perceus_drops_the_old_block_parameter_of_a_loop() {
    let src = "type Int { I = 0 { v: i64 } }
fn main() -> i64 {
entry:
  let a = alloc Int.I(3)
  jump head(a)
head(p: ptr):
  let x = proj p Int.I.v
  switch x { 0 => out, default => body }
body:
  let q = alloc Int.I(0)
  jump head(q)
out:
  ret 0
}
";
    let mut m = parse(FileId(0), src).unwrap();
    crate::perceus::run(&mut m);
    let errs = crate::verify::verify_module(&m);
    assert!(
        errs.is_empty(),
        "{}\n{}",
        crate::verify::render_errors(&errs),
        print_module(&m)
    );
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!((r.exit_code, r.leaked), (0, 0));
}

// ---- BUG-0272: the owned result of `let _` ----

/// Perceus names the owned results that `let _` discards and drops them
/// right after: a call returning a (static) `Unit`, a call returning a
/// boxed integer. The void externs stay `let _`.
#[test]
fn perceus_drops_the_owned_result_of_let_discard() {
    let src = "type Unit { MkUnit = 0 {} }
type Int { I = 0 { v: i64 } }
extern fn cirka_write_i64(i64) -> void
extern fn cirka_write_char(i64) -> void
fn u() -> ptr {
entry:
  let x = alloc Unit.MkUnit()
  ret x
}
fn make(n: i64) -> ptr {
entry:
  let _ = extern cirka_write_i64(n)
  let _ = extern cirka_write_char(10)
  let b = alloc Int.I(n)
  ret b
}
fn main() -> i64 {
entry:
  let _ = call u()
  let _ = call make(7)
  ret 0
}
";
    let mut m = parse(FileId(0), src).unwrap();
    crate::perceus::run(&mut m);
    let printed = print_module(&m);
    let errs = crate::verify::verify_module(&m);
    assert!(
        errs.is_empty(),
        "{}\n{printed}",
        crate::verify::render_errors(&errs)
    );
    assert!(!printed.contains("let _ = call"), "{printed}");
    assert!(
        printed.contains("let _ = extern cirka_write_i64(n)"),
        "{printed}"
    );
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!(r.stdout, "7\n");
    assert_eq!((r.exit_code, r.leaked), (0, 0));
}

#[test]
fn let_discard_of_an_owned_result_is_a_leak() {
    let e = verify_errors(
        "type Int { I = 0 { v: i64 } }
fn make(n: i64) -> ptr {
entry:
  let b = alloc Int.I(n)
  ret b
}
fn main() -> i64 {
entry:
  let _ = call make(7)
  ret 0
}
",
    );
    assert_eq!(
        e,
        "error[M0100]: in function `main`, block `entry`: `let _` discards an owned result, which is never dropped (missing drop / leak)\n"
    );
    // Results that are not counted may be discarded: integers, static
    // objects and borrowed projections.
    let ok = verify_errors(
        "type Unit { MkUnit = 0 {} }
type Box { B = 0 { x: ptr } }
extern fn cirka_write_i64(i64) -> void
fn one(n: i64) -> i64 {
entry:
  ret n
}
fn main() -> i64 {
entry:
  let _ = call one(1)
  let _ = alloc Unit.MkUnit()
  let _ = extern cirka_write_i64(1)
  let u = alloc Unit.MkUnit()
  let b = alloc Box.B(u)
  let _ = proj b Box.B.x
  drop b
  ret 0
}
",
    );
    assert!(ok.is_empty(), "{ok}");
}

// ---- BUG-0339: constant constructors in strict fields ----

/// The Core of a fold like the copy `foldl$f2` of `Vulkan.Image.revOnto`
/// (`\r, x => x :: r`, FEAT-0061) after `statics::static_cons`
/// (BUG-0048): `k` is a global bound to a constructor of literals (a
/// static object, a value), and `main` passes `go` cells holding it in a
/// strict field. Such a cell is a value, so every call passes `go`
/// evaluated arguments: `go` forces neither, builds `C x acc` at once and
/// makes no thunk (a thunk per element is a chain that forcing walks
/// recursively, as deep as the list is long). `main` binds the result of
/// `go` strictly: a call in a lazy position (the argument of `total`)
/// would be a thunk of its own.
#[test]
fn static_constructor_globals_are_values() {
    let src = "(data Box () (B Int#))
         (data L () (N) (C (! Box) (! L)))
         (def k Box (con B () 5))
         (def go (-> L L L)
           (lam ((acc L) (xs L))
             (case xs (s L) L
               ((N) acc)
               ((C x r) (go (con C () x acc) r)))))
         (def total (-> L Int# Int#)
           (lam ((l L) (a Int#))
             (case l (s L) Int#
               ((N) a)
               ((C x r) (case x (b Box) Int# ((B v) (total r (prim add a v))))))))
         (def main Int#
           (let! (l L (go (con C () k (con N ())) (con C () k (con C () k (con N ())))))
             (total l 0)))";
    let core = cirka_core::parse_program(FileId(0), src).unwrap();
    assert!(cirka_core::lint::lint_program(&core).is_empty());
    let whnf = cirka_core::ww::whnf_params(&core);
    assert_eq!(whnf.get("go"), Some(&vec![true, true]), "{whnf:?}");
    let mut m = lower::lower_program(&core).unwrap();
    let thunks: Vec<&str> = m
        .funcs
        .iter()
        .map(|f| f.name.as_str())
        .filter(|n| n.contains("$thk"))
        .collect();
    assert!(
        thunks.is_empty(),
        "thunks: {thunks:?}\n{}",
        print_module(&m)
    );
    let go = crate::print::print_function(&m, m.func("go").unwrap());
    assert!(!go.contains("force "), "{go}");
    crate::perceus::run(&mut m);
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!((r.exit_code, r.leaked), (15, 0));
}

/// Static constants nested through strict fields (BUG-0339), as
/// `statics::static_cons` makes them of a list literal: `s1` is a
/// constructor of a literal, and `s2` and `s3` hold such globals and a
/// constructor without fields in strict fields. Each is a static object:
/// its init takes the globals of its strict fields without forcing them
/// (they are evaluated), also after Perceus. `ones` holds itself in a
/// strict field: building it would evaluate it, so it stays a CAF.
#[test]
fn nested_static_constants_are_static_objects() {
    let src = "(data Box () (B Int#))
         (data L () (N) (C (! Box) (! L)))
         (def s1 Box (con B () 5))
         (def s2 L (con C () s1 (con N ())))
         (def s3 L (con C () s1 s2))
         (def ones L (con C () s1 ones))
         (def main Int# 0)";
    let core = cirka_core::parse_program(FileId(0), src).unwrap();
    assert!(cirka_core::lint::lint_program(&core).is_empty());
    let mut m = lower::lower_program(&core).unwrap();
    let names = |m: &Module| {
        let mut n: Vec<String> = m.static_globals().into_keys().collect();
        n.sort();
        n
    };
    assert_eq!(names(&m), ["s1", "s2", "s3"], "{}", print_module(&m));
    crate::perceus::run(&mut m);
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    assert_eq!(names(&m), ["s1", "s2", "s3"], "{}", print_module(&m));
}

/// The verifier checks that every global Core → MIR used without `force`
/// (`Module::unforced`, BUG-0339) is a static constructor object: `k` is
/// one, and `loud`, whose init calls a C function, is a CAF that needs
/// evaluating (M0104). Core → MIR records the static constants it used so.
#[test]
fn unforced_globals_must_be_static_objects() {
    let src = "type Int { I = 0 { v: i64 } }
extern fn cirka_write_i64(i64) -> void
global k = k_init
global loud = loud_init

fn k_init() -> ptr {
entry:
  let r = alloc Int.I(7)
  ret r
}

fn loud_init() -> ptr {
entry:
  let _ = extern cirka_write_i64(1)
  let r = alloc Int.I(5)
  ret r
}

fn main() -> i64 {
entry:
  ret 0
}
";
    let mut m = parse(FileId(0), src).unwrap();
    m.unforced.insert("k".into());
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    m.unforced.insert("loud".into());
    let errs = crate::verify::verify_module(&m);
    assert_eq!(errs.len(), 1, "{}", crate::verify::render_errors(&errs));
    assert_eq!(errs[0].code.as_deref(), Some("M0104"));
    let text = crate::verify::render_errors(&errs);
    assert!(text.contains("`loud`"), "{text}");
    // Core → MIR names the static constants it takes without `force`.
    let core = cirka_core::parse_program(
        FileId(0),
        "(data Box () (B Int#))
         (data L () (N) (C (! Box) (! L)))
         (def s1 Box (con B () 5))
         (def s2 L (con C () s1 (con N ())))
         (def main Int# 0)",
    )
    .unwrap();
    let mut m = lower::lower_program(&core).unwrap();
    assert!(m.unforced.contains("s1"), "{:?}", m.unforced);
    crate::perceus::run(&mut m);
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
}

/// A static constant in a lazy position is recorded in `Module::unforced`
/// too (BUG-0339): `lazy` passes the static object as it is, and the
/// callee counts its parameter evaluated (`whnf_params`: every call passes
/// a value), so it is used without `force` all the same. `s1` is used only
/// as the argument of `f`.
#[test]
fn static_constants_in_lazy_positions_are_unforced() {
    let core = cirka_core::parse_program(
        FileId(0),
        "(data Box () (B Int#))
         (def s1 Box (con B () 5))
         (def f (-> Box Int#) (lam ((b Box)) (case b (c Box) Int# ((B n) n))))
         (def main Int# (f s1))",
    )
    .unwrap();
    let mut m = lower::lower_program(&core).unwrap();
    assert!(
        m.unforced.contains("s1"),
        "{:?}\n{}",
        m.unforced,
        print_module(&m)
    );
    crate::perceus::run(&mut m);
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
}

// ---- BUG-0129: Core to MIR on long list literals ----

/// The Core of a list literal of `n` boxed integers. `strict` gives it as
/// the CirkaLang lowering does: every field of a cell is bound by a `let!`,
/// so the tail is a `let!` nested in the right-hand side of the cell before
/// it, `n` levels deep. Otherwise the bindings are lazy `let`s, and every
/// tail becomes a thunk.
fn list_literal(n: usize, strict: bool) -> cirka_core::Program {
    use cirka_core::{Bind, Binder, Expr, Id, Mult, Type};
    let src = "(data Int () (I# Int#))
         (data List (a) (Nil) (Cons a (List a)))
         (def xs (List Int) (con Nil (Int)))
         (def main Int# 0)";
    let mut p = cirka_core::parse_program(FileId(0), src).unwrap();
    let int = Type::con("Int");
    let list = Type::Con("List".into(), vec![int.clone()]);
    let bind = |x: Id, ty: &Type, rhs: Expr, body: Expr| {
        let b = Binder::new(x, Mult::Many, ty.clone());
        if strict {
            Expr::LetStrict(b, Box::new(rhs), Box::new(body))
        } else {
            Expr::Let(Bind::NonRec(b, Box::new(rhs)), Box::new(body))
        }
    };
    let mut e = Expr::Con("Nil".into(), vec![int.clone()], vec![]);
    for i in 0..n as u32 {
        let h = Id::new("h", 1_000_000 + 2 * i);
        let t = Id::new("t", 1_000_001 + 2 * i);
        let cell = Expr::Con(
            "Cons".into(),
            vec![int.clone()],
            vec![Expr::var(&h), Expr::var(&t)],
        );
        let head = Expr::Con("I#".into(), vec![], vec![Expr::int(1)]);
        e = bind(h, &int, head, bind(t, &list, e, cell));
    }
    p.binds.iter_mut().find(|b| b.name == "xs").unwrap().expr = e;
    p
}

/// Lowers the list literal of `n` elements on a large stack (the walks
/// recurse with the depth, and so does dropping the Core): the number of
/// MIR functions, the work counted and the time taken.
fn lower_list_literal(n: usize, strict: bool) -> (usize, u64, std::time::Duration) {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || {
            let p = list_literal(n, strict);
            let start = std::time::Instant::now();
            let (m, work) = lower::lower_program_counted(&p);
            let took = start.elapsed();
            let m = m.unwrap_or_else(|e| panic!("{}", e[0].message));
            (m.funcs.len(), work, took)
        })
        .unwrap()
        .join()
        .unwrap()
}

/// Lowering a list literal takes work in proportion to its length
/// (BUG-0129). The analyses run first (`ww::whnf_params`) copied the set
/// of evaluated variables at every binding, and the bindings of a list
/// literal nest as deep as it is long: twice the elements took four times
/// the work, and memory with it.
#[test]
fn list_literals_lower_in_linear_work() {
    const N: usize = 2000;
    for strict in [true, false] {
        let (_, small, _) = lower_list_literal(N, strict);
        let (_, large, _) = lower_list_literal(2 * N, strict);
        assert!(
            large * 10 <= small * 22,
            "strict = {strict}: work {small} for {N} elements, {large} for {}",
            2 * N
        );
    }
}

/// A list literal of 20,000 elements lowers (BUG-0129: 25 s and growing
/// faster than the length before). The time goes to the log only.
#[test]
fn long_list_literal_lowers() {
    const N: usize = 20_000;
    let (funcs, work, took) = lower_list_literal(N, true);
    eprintln!("Core to MIR of a list literal of {N} elements: {took:?}, work {work}");
    // `xs$init` and `main`: the cells are built in place.
    assert_eq!(funcs, 2);
    let (funcs, work, took) = lower_list_literal(N, false);
    eprintln!("Core to MIR of a lazy list literal of {N} elements: {took:?}, work {work}");
    // A thunk for every tail but the last (`Nil` is a value).
    assert_eq!(funcs, N + 1);
}

// ---- BUG-0193: Core to MIR on deep `case` chains ----

/// Parses the Core program `src` and lowers it on a large stack (the
/// parser and the lowering recurse with the depth): the MIR and the work
/// counted.
fn lower_deep(src: String) -> (Module, u64) {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || {
            let p = cirka_core::parse_program(FileId(0), &src).unwrap();
            let (m, work) = lower::lower_program_counted(&p);
            (m.unwrap_or_else(|e| panic!("{}", e[0].message)), work)
        })
        .unwrap()
        .join()
        .unwrap()
}

/// Asserts that twice the depth took at most 2.2 times the work.
fn assert_linear_work(what: &str, n: usize, small: u64, large: u64) {
    eprintln!(
        "Core to MIR of {what}: work {small} at depth {n}, {large} at depth {}",
        2 * n
    );
    assert!(
        large * 10 <= small * 22,
        "{what}: work {small} at depth {n}, {large} at depth {}",
        2 * n
    );
}

/// `f n`: a chain of `depth` nested `case`s in a value position (the
/// right-hand side of a `let!`), the `else if` chain of an `if`. Level `k`
/// tests `n` against `k` and has the next level in its default
/// alternative; each level has a join block.
fn value_case_chain(depth: usize) -> String {
    let mut body = String::new();
    for k in 1..=depth {
        body.push_str(&format!("(case n (c Int#) Int# ({k} {k}) (_ "));
    }
    body.push('0');
    for _ in 0..depth {
        body.push_str("))");
    }
    format!(
        "(def f (-> Int# Int#) (lam ((n Int#)) (let! (r Int# {body}) r)))
         (def main Int# (f 0))"
    )
}

/// `f n`: a chain of `depth` nested `case`s that take apart an unboxed
/// tuple built by branches (`join_case`, FEAT-1009); the fields of every
/// level stay in scope for the next.
fn tuple_case_chain(depth: usize) -> String {
    let mut body = String::new();
    for _ in 0..depth {
        body.push_str(
            "(case (case n (c Int#) (UTup2 Int# Int#)
                     (0 (con UTup2 (Int# Int#) 1 2))
                     (_ (con UTup2 (Int# Int#) 3 4)))
                   (u (UTup2 Int# Int#)) Int#
               ((UTup2 a b) ",
        );
    }
    body.push_str("(prim add a b)");
    for _ in 0..depth {
        body.push_str("))");
    }
    format!(
        "(data UTup2 (t0 t1) (UTup2 t0 t1))
         (def f (-> Int# Int#) (lam ((n Int#)) {body}))
         (def main Int# (f 0))"
    )
}

/// `f w`: a chain of `depth` strict bindings of `catch`es, each one's
/// result in scope for the next.
fn catch_chain(depth: usize) -> String {
    let mut body = String::new();
    for _ in 0..depth {
        body.push_str("(let! (r Int (prim catch (Int) act h w)) ");
    }
    body.push('r');
    for _ in 0..depth {
        body.push(')');
    }
    format!(
        "(data Int () (I# Int#))
         (def act (-> Unit# Int) (lam ((w1 Unit#)) (con I# () 1)))
         (def h (-> Any Unit# Int) (lam ((e Any) (w2 Unit#)) (con I# () 2)))
         (def f (-> Unit# Int) (lam ((w Unit#)) {body}))
         (def main Int# (case (f unit) (s Int) Int# ((I# v) v)))"
    )
}

/// Lowering a chain of nested `case`s takes work in proportion to its
/// depth (BUG-0193). Every alternative of a `case` with a switch, the
/// branches of a `join_case` and the handler of a `catch` lowered in a
/// copy of the environment, which holds the binders of every level
/// around: twice the depth took about four times the work. The value
/// chain also asks at every level whether its join block is reached
/// (`Function::predecessors` walked every block; not counted then).
#[test]
fn case_chains_lower_in_linear_work() {
    const N: usize = 1000;
    let chains: [(&str, fn(usize) -> String); 3] = [
        ("a value `case` chain", value_case_chain),
        ("a `join_case` chain", tuple_case_chain),
        ("a `catch` chain", catch_chain),
    ];
    for (what, chain) in chains {
        let (_, small) = lower_deep(chain(N));
        let (_, large) = lower_deep(chain(2 * N));
        assert_linear_work(what, N, small, large);
    }
}

/// The MIR of a value `case` chain: per level two alternatives and a
/// join block with one parameter, reached from the alternative that
/// returns and from the join block of the next level (or the last
/// default alternative).
#[test]
fn value_case_chain_has_a_join_per_level() {
    const D: usize = 40;
    let (m, _) = lower_deep(value_case_chain(D));
    let f = m.func("f").unwrap();
    assert_eq!(f.blocks.len(), 3 * D + 1, "{}", print_module(&m));
    let preds = f.predecessors();
    let joins: Vec<usize> = (0..f.blocks.len())
        .filter(|&i| f.blocks[i].label.starts_with("join"))
        .collect();
    assert_eq!(joins.len(), D);
    for i in joins {
        assert_eq!(f.blocks[i].params.len(), 1, "{}", f.blocks[i].label);
        assert_eq!(preds[i].len(), 2, "{}", f.blocks[i].label);
    }
}

/// A variable that an alternative forces is evaluated for the rest of
/// that alternative and unevaluated again after the join (BUG-0193: the
/// rewrite of `whnf` is undone with the alternative's scope). `x` is a
/// thunk: forced once in the first alternative (its second `case` sees
/// the value) and once more after the join. A rewrite that leaked would
/// leave one `force`; one lost inside the alternative would make three.
#[test]
fn forced_variables_stay_in_their_alternative() {
    let src = "(data Int () (I# Int#))
         (def g (-> Int# Int) (lam ((m Int#)) (con I# () m)))
         (def f (-> Int# Int#)
           (lam ((n Int#))
             (let ((x Int (g n)))
               (let! (r Int# (case n (c Int#) Int#
                               (0 (case x (y Int) Int#
                                    ((I# v) (case x (z Int) Int# ((I# w) (prim add v w))))))
                               (_ 1)))
                 (case x (y2 Int) Int# ((I# u) (prim add r u)))))))
         (def main Int# (f 0))";
    let (m, _) = lower_deep(src.to_string());
    let f = m.func("f").unwrap();
    let forced: Vec<&str> = f
        .blocks
        .iter()
        .flat_map(|b| {
            b.instrs
                .iter()
                .filter(|i| {
                    matches!(
                        i,
                        Instr::Let {
                            rhs: Rhs::Force(_),
                            ..
                        }
                    )
                })
                .map(move |_| b.label.as_str())
        })
        .collect();
    assert_eq!(forced.len(), 2, "{}", print_module(&m));
    // In the first alternative, and in the join block after the `case`.
    assert!(forced.iter().any(|l| l.starts_with("alt")), "{forced:?}");
    assert!(forced.iter().any(|l| l.starts_with("join")), "{forced:?}");
}

/// The Core of a list literal of `n` functions `\x -> x`, strict or lazy
/// as [`list_literal`]: every element is a closure built where it is
/// bound.
fn fun_list_literal(n: usize, strict: bool) -> String {
    let (open, close) = if strict {
        (
            "(let! (h (-> Int Int) (lam ((x Int)) x)) (let! (t (List (-> Int Int)) ",
            ") (con Cons ((-> Int Int)) h t)))",
        )
    } else {
        (
            "(let ((h (-> Int Int) (lam ((x Int)) x))) (let ((t (List (-> Int Int)) ",
            ")) (con Cons ((-> Int Int)) h t)))",
        )
    };
    let mut body = open.repeat(n);
    body.push_str("(con Nil ((-> Int Int)))");
    body.push_str(&close.repeat(n));
    format!(
        "(data Int () (I# Int#))
         (data List (a) (Nil) (Cons a (List a)))
         (def xs (List (-> Int Int)) {body})
         (def main Int# 0)"
    )
}

/// Lowering a list literal of functions takes work in proportion to its
/// length (BUG-0193). Every closure is lifted out with `lifted_env`, which
/// walked every variable in scope to copy the known functions; in the
/// strict literal the heads of every level around are in scope: twice
/// the elements took about four times the work. (In the lazy literal
/// every tail is a thunk with a small environment of its own: linear
/// already, kept as a guard.)
#[test]
fn function_list_literals_lower_in_linear_work() {
    const N: usize = 2000;
    for strict in [true, false] {
        let (m, small) = lower_deep(fun_list_literal(N, strict));
        // A function per closure.
        assert!(m.funcs.len() > N, "strict = {strict}: {}", m.funcs.len());
        let (_, large) = lower_deep(fun_list_literal(2 * N, strict));
        let what = if strict {
            "a strict list literal of functions"
        } else {
            "a lazy list literal of functions"
        };
        assert_linear_work(what, N, small, large);
    }
}

/// `pair n`, which returns an unboxed tuple from a chain of `depth`
/// nested `case`s, every return a literal; `main` takes the call apart.
fn tuple_return_chain(depth: usize) -> String {
    let mut body = String::new();
    for k in 1..=depth {
        body.push_str(&format!(
            "(case n (c Int#) (UTup2 Int# Bytes) ({k} (con UTup2 (Int# Bytes) {k} \"\")) (_ "
        ));
    }
    body.push_str("(con UTup2 (Int# Bytes) 0 \"\")");
    for _ in 0..depth {
        body.push_str("))");
    }
    format!(
        "(data UTup2 (t0 t1) (UTup2 t0 t1))
         (def pair (-> Int# (UTup2 Int# Bytes)) (lam ((n Int#)) {body}))
         (def main Int# (case (pair 0) (u (UTup2 Int# Bytes)) Int# ((UTup2 k s) k)))"
    )
}

/// The evaluated results of a function returning an unboxed tuple
/// (`ww::whnf_results`, FEAT-1012) take work in proportion to the depth
/// of its `case`s (BUG-0193): `RetWalk` copied its set of evaluated
/// variables, which holds the case binders of every level around, at
/// every alternative (about four times the work for twice the depth; it
/// was not counted then). Its work is now part of the lowering's, and
/// lowering the chain was quadratic too (the copies of `Lowerer::case`).
#[test]
fn tuple_returning_case_chains_take_linear_work() {
    const N: usize = 1000;
    let (_, small) = lower_deep(tuple_return_chain(N));
    let (_, large) = lower_deep(tuple_return_chain(2 * N));
    assert_linear_work("a case chain returning an unboxed tuple", N, small, large);
    let results = |depth: usize| {
        let src = tuple_return_chain(depth);
        std::thread::Builder::new()
            .stack_size(1 << 30)
            .spawn(move || {
                let p = cirka_core::parse_program(FileId(0), &src).unwrap();
                let params = cirka_core::ww::whnf_params(&p);
                let mut work = 0;
                let res = cirka_core::ww::whnf_results_counted(&p, &params, &mut work);
                (res, work)
            })
            .unwrap()
            .join()
            .unwrap()
    };
    let (res, small) = results(N);
    // Every return gives the string as a literal.
    assert_eq!(res["pair"], vec![true, true]);
    let (_, large) = results(2 * N);
    assert_linear_work("`whnf_results` of the chain", N, small, large);
}

/// The shapes of "make the array writable" of 19-dense-simd.md §8.1 and
/// §9.4: an array `x` of four zero `F32` elements, `r` made writable from
/// it, element 0 of `r` set to 1.0, then element 0 of the original `x`
/// read. `main` returns `10 * x[0] + 2`: 2 when the write did not reach
/// `x` (correct), 12 when it did.
fn dense_check_program(check: &str) -> String {
    format!(
        "(extern cirka_dense_new (Int# Int#) Any)
         (extern cirka_dense_writable (Any) Int#)
         (extern cirka_dense_copy (Any) Any)
         (extern cirka_dense_unique (Any) Any)
         (extern cirka_dense_set_f (Any Int# Double#) Int#)
         (extern cirka_dense_get_f (Any Int#) Double#)
         (def main Int#
           (let! (x Any (extern cirka_dense_new 0 4))
           (let! (r Any {check})
           (let! (u Int# (extern cirka_dense_set_f r 0 1.0))
           (let! (v Double# (extern cirka_dense_get_f x 0))
             (prim add (prim double_to_int (prim fmul v 10.0)) 2))))))"
    )
}

/// The rejected borrowing check of §8.1: `writable(x)` borrows `x`.
const DENSE_BORROWING_CHECK: &str = "(case (extern cirka_dense_writable x) (k Int#) Any \
     (1 x) (_ (extern cirka_dense_copy x)))";

/// The design's consuming extern: `unique(x)` takes a reference to `x`.
const DENSE_CONSUMING_CHECK: &str = "(extern cirka_dense_unique x)";

/// The program of [`dense_check_program`] after Perceus, its Core first
/// optimized as at -O2 when `optimize`.
fn dense_check_mir(check: &str, optimize: bool) -> Module {
    let src = dense_check_program(check);
    let mut core = cirka_core::parse_program(FileId(0), &src).unwrap();
    assert!(cirka_core::lint::lint_program(&core).is_empty());
    if optimize {
        cirka_core::opt::optimize(&mut core).unwrap();
    }
    let mut m = lower::lower_program(&core).unwrap();
    crate::perceus::run(&mut m);
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    m
}

/// The line numbers in `text` of the first line containing `needle` and of
/// the first `dup`.
fn dense_dup_and_call(text: &str, needle: &str) -> (usize, usize) {
    let lines: Vec<&str> = text.lines().collect();
    // The call (`= extern f(`), not the declaration (`extern fn f(`).
    let call = lines
        .iter()
        .position(|l| l.contains(&format!("= extern {needle}")));
    let dup = lines
        .iter()
        .position(|l| l.trim_start().starts_with("dup "));
    match (dup, call) {
        (Some(d), Some(c)) => (d, c),
        _ => panic!("no `dup` or no `{needle}` in\n{text}"),
    }
}

/// 19-dense-simd.md §9.4: the borrowing check is wrong. After Perceus (at
/// -O0) the `dup` that keeps `x` for the later read comes where the arm
/// `1 -> x` passes `x` to the join, that is after `writable(x)`, which
/// therefore sees a count of 1. The post-Perceus MIR, in outline (names
/// and block labels shortened):
///
/// ```text
/// fn main() -> i64 {
/// entry:
///   let x = extern cirka_dense_new(0, 4)
///   let k = extern cirka_dense_writable(x)
///   switch k { 1 => b1, default => b2 }
/// b1:
///   dup x                      <- after the check
///   jump b3(x)
/// b2:
///   let c = extern cirka_dense_copy(x)
///   jump b3(c)
/// b3(r: ptr):
///   let u = extern cirka_dense_set_f(r, 0, 1.0)
///   drop r
///   let v = extern cirka_dense_get_f(x, 0)
///   drop x
///   ...
/// ```
#[test]
fn dense_borrowing_check_places_the_dup_after_the_check() {
    let m = dense_check_mir(DENSE_BORROWING_CHECK, false);
    let text = func_text(&m, "main");
    let (dup, call) = dense_dup_and_call(&text, "cirka_dense_writable(");
    assert!(dup > call, "the dup comes before the check:\n{text}");
}

/// The consuming extern of §8.1: `cirka_dense_unique` owns its argument
/// (`CONSUMING_EXTERNS`), so Perceus puts the `dup` for the later read of
/// `x` before the call, which then sees a count of 2 and copies. The other
/// runtime functions borrow, and a user's C function of the same name (with
/// a C signature) borrows too. Borrow inference makes the parameter of a
/// function that passes it to the call owned.
#[test]
fn dense_unique_consumes_its_argument() {
    let m = dense_check_mir(DENSE_CONSUMING_CHECK, false);
    let text = func_text(&m, "main");
    let (dup, call) = dense_dup_and_call(&text, "cirka_dense_unique(");
    assert!(dup < call, "the dup comes after the call:\n{text}");
    let own = |m: &Module, f: &str| m.extern_decl(f).unwrap().params[0].1;
    assert_eq!(own(&m, "cirka_dense_unique"), Own::Owned);
    assert_eq!(own(&m, "cirka_dense_copy"), Own::Borrowed);
    assert_eq!(own(&m, "cirka_dense_get_f"), Own::Borrowed);
    let user = cirka_core::parse_program(
        FileId(0),
        "(extern cirka_dense_unique (Any) Int# (c (ptr) i64))
         (def main Int# 0)",
    )
    .unwrap();
    let um = lower::lower_program(&user).unwrap();
    assert_eq!(own(&um, "cirka_dense_unique"), Own::Borrowed);
    let src = "(extern cirka_dense_new (Int# Int#) Any)
         (extern cirka_dense_unique (Any) Any)
         (extern cirka_dense_len (Any) Int#)
         (def mk (-> Any Any) (lam ((x Any)) (extern cirka_dense_unique x)))
         (def main Int#
           (let! (u Any (mk (extern cirka_dense_new 0 4)))
             (extern cirka_dense_len u)))";
    let core = cirka_core::parse_program(FileId(0), src).unwrap();
    let mut m = lower::lower_program(&core).unwrap();
    crate::perceus::run(&mut m);
    let errs = crate::verify::verify_module(&m);
    assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
    assert_eq!(m.func("mk").unwrap().params[0].own, Own::Owned);
}

/// The names of the dense entry points that `cirka_rt.h` declares.
fn dense_header_names() -> Vec<String> {
    let h = include_str!("../../cirka-runtime/include/cirka_rt.h");
    let mut names: Vec<String> = Vec::new();
    for l in h.lines() {
        let Some(i) = l.find("cirka_dense_") else {
            continue;
        };
        let rest = &l[i..];
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        if rest[end..].starts_with('(') && !names.iter().any(|n| n == &rest[..end]) {
            names.push(rest[..end].to_string());
        }
    }
    names
}

/// The entry points of `dense/abi.rs` that report errors: those whose body
/// goes through `status` or a `*_result` function (19-dense-simd.md §8.3).
fn dense_abi_raising() -> Vec<String> {
    let abi = include_str!("../../cirka-runtime/src/dense/abi.rs");
    let mut out = Vec::new();
    let mut lines = abi.lines();
    while let Some(l) = lines.next() {
        if l.trim() != "#[unsafe(no_mangle)]" {
            continue;
        }
        let Some(sig) = lines.find(|l| l.contains("fn ")) else {
            break;
        };
        let name = sig.split("fn ").nth(1).unwrap().split('(').next().unwrap();
        let mut body = String::new();
        if !sig.trim_end().ends_with('}') {
            for b in lines.by_ref() {
                body.push_str(b);
                body.push('\n');
                if b == "}" {
                    break;
                }
            }
        }
        if body.contains("status(") || body.contains("_result(") {
            out.push(name.to_string());
        }
    }
    out
}

/// Every one of the 28 dense entry points of `cirka_rt.h` is in exactly one
/// of the effect tables of `ww.rs` (reads and makers quiet, writes not), and
/// `raising_extern` names exactly those that report errors
/// (19-dense-simd.md §8.1, §8.3).
#[test]
fn dense_entry_points_are_in_the_effect_and_raising_tables() {
    use cirka_core::ww::{QUIET_EXTERNS, WRITE_EXTERNS};
    let names = dense_header_names();
    assert_eq!(names.len(), 28, "{names:?}");
    let raising = dense_abi_raising();
    assert_eq!(raising.len(), 25, "{raising:?}");
    let writes = [
        "cirka_dense_set_f",
        "cirka_dense_set_i",
        "cirka_dense_convert",
        "cirka_dense_map",
        "cirka_dense_rmsnorm",
        "cirka_dense_rope_cache",
        "cirka_dense_rope",
        "cirka_dense_gemv",
        "cirka_dense_gemm",
        "cirka_dense_store",
        "cirka_dense_load",
    ];
    for n in &names {
        let quiet = QUIET_EXTERNS.contains(&n.as_str());
        let write = WRITE_EXTERNS.contains(&n.as_str());
        assert!(quiet != write, "`{n}`: quiet {quiet}, write {write}");
        assert_eq!(write, writes.contains(&n.as_str()), "`{n}`");
        assert_eq!(
            crate::ir::raising_extern(n),
            raising.contains(n),
            "`{n}` and raising_extern"
        );
    }
    for n in crate::ir::DENSE_RAISING_EXTERNS {
        assert!(names.iter().any(|x| x == n), "`{n}` is not in cirka_rt.h");
    }
}

/// §9.4 on the interpreter, at -O0 and -O2. The borrowing check lets the
/// write reach the original array: either it writes in place and the read
/// of `x` gives 1.0 (12), or the runtime's own check of the written array
/// (count 2 by then) refuses it. The consuming extern copies, and the read
/// gives the original 0.0 (2), without a leak.
#[test]
fn dense_borrowing_check_loses_the_original_and_unique_keeps_it() {
    for optimize in [false, true] {
        let m = dense_check_mir(DENSE_BORROWING_CHECK, optimize);
        let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
        // The outcome in the CI log, also when the test passes (libtest
        // captures `eprintln!`, not a write to the stderr handle).
        let outcome = match r.exit_code {
            12 => "the write reached x (1.0)".to_string(),
            1 if r.stderr.contains("dense: aliased output") => "dense: aliased output".to_string(),
            c => format!("exit {c}"),
        };
        let level = if optimize { "-O2" } else { "-O0" };
        {
            use std::io::Write;
            let _ = writeln!(
                std::io::stderr(),
                "[dense-9.4] borrowing check at {level}: {outcome}"
            );
        }
        let hazard =
            r.exit_code == 12 || (r.exit_code == 1 && r.stderr.contains("dense: aliased output"));
        assert!(
            hazard,
            "optimized {optimize}: exit {}, {}\n{}",
            r.exit_code,
            r.stderr,
            func_text(&m, "main")
        );
        let m = dense_check_mir(DENSE_CONSUMING_CHECK, optimize);
        let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
        assert_eq!(
            (r.exit_code, r.leaked),
            (2, 0),
            "optimized {optimize}: {}",
            r.stderr
        );
        assert_eq!(r.stats.array_copies, 1);
        assert_eq!((r.stats.allocs, r.stats.frees), (2, 2));
    }
}

/// The externs of the interpreter's tests of the dense arrays.
const DENSE_MIR_EXTERNS: &str = "extern fn cirka_write_i64(i64) -> void
extern fn cirka_write_char(i64) -> void
extern fn cirka_dense_new(i64, i64) -> ptr
extern fn cirka_dense_unique(ptr @owned) -> ptr
extern fn cirka_dense_writable(ptr) -> i64
extern fn cirka_dense_set_f(ptr, i64, f64) -> i64
extern fn cirka_dense_set_i(ptr, i64, i64) -> i64
extern fn cirka_dense_get_f(ptr, i64) -> f64
extern fn cirka_dense_get_i(ptr, i64) -> i64
extern fn cirka_dense_byte(ptr, i64) -> i64
extern fn cirka_dense_bytes(ptr) -> i64
extern fn cirka_dense_len(ptr) -> i64
extern fn cirka_dense_from_bytes(i64, ptr) -> ptr
extern fn cirka_dense_convert(ptr, i64, ptr, i64, i64) -> i64
extern fn cirka_dense_gemv(i64, i64, i64, f64, ptr, i64, i64, ptr, i64, f64, ptr, i64) -> i64
fn say(n: i64) -> i64 {
entry:
  let _ = extern cirka_write_i64(n)
  let _ = extern cirka_write_char(10)
  ret 0
}
";

/// `body` run as `main` on the interpreter, with [`DENSE_MIR_EXTERNS`].
fn dense_interp(body: &str) -> crate::interp::RunResult {
    let src = format!("{DENSE_MIR_EXTERNS}fn main() -> i64 {{\nentry:\n{body}\n  ret 0\n}}\n");
    interp(&src).unwrap()
}

/// `cirka_dense_unique` returns an array of count 1 itself and copies a
/// shared one (one allocation, counted in `array_copies`), dropping the
/// reference it was given; the copy is independent.
#[test]
fn interp_dense_unique_copies_only_shared_arrays() {
    let r = dense_interp(
        "  let x = extern cirka_dense_new(0, 4)
  let w1 = extern cirka_dense_writable(x)
  let _ = call say(w1)
  let u = extern cirka_dense_unique(x)
  let _ = extern cirka_dense_set_f(u, 0, 1.5)
  dup u
  let w2 = extern cirka_dense_writable(u)
  let _ = call say(w2)
  let v = extern cirka_dense_unique(u)
  let _ = extern cirka_dense_set_f(v, 0, 2.5)
  let a = extern cirka_dense_get_f(u, 0)
  let a10 = prim fmul(a, 10.0)
  let ai = prim f64_to_i64(a10)
  let _ = call say(ai)
  let b = extern cirka_dense_get_f(v, 0)
  let b10 = prim fmul(b, 10.0)
  let bi = prim f64_to_i64(b10)
  let _ = call say(bi)
  let c = extern cirka_dense_byte(u, 3)
  let _ = call say(c)
  let n = extern cirka_dense_bytes(v)
  let _ = call say(n)
  drop u
  drop v",
    );
    assert_eq!(r.stdout, "1\n0\n15\n25\n63\n16\n", "{}", r.stderr);
    assert_eq!((r.exit_code, r.leaked), (0, 0));
    assert_eq!(
        (r.stats.allocs, r.stats.frees, r.stats.array_copies),
        (2, 2, 1)
    );
}

/// The interpreter reports the runtime's errors with its messages, the
/// first of two in the order of `cirka_kernels::check`, and lets two
/// ranges of one array that do not overlap pass (19-dense-simd.md §8.3).
#[test]
fn interp_dense_errors_are_the_runtime_s() {
    let cases = [
        (
            "  let x = extern cirka_dense_new(0, 4)
  let v = extern cirka_dense_get_f(x, 4)",
            "dense: out of bounds",
        ),
        (
            "  let x = extern cirka_dense_new(0, 4)
  let v = extern cirka_dense_set_i(x, 0, 1)",
            "dense: wrong element type",
        ),
        (
            "  let x = extern cirka_dense_new(2, 31)",
            "dense: bad length",
        ),
        (
            "  let x = extern cirka_dense_new(5, 4)",
            "dense: wrong element type",
        ),
        (
            "  let x = extern cirka_dense_new(0, 4611686018427387904)",
            "dense: too large",
        ),
        (
            "  let x = extern cirka_dense_from_bytes(2, \"0123456789abcdefg\")",
            "dense: bad length",
        ),
        // A shared array is not written in place.
        (
            "  let x = extern cirka_dense_new(0, 4)
  dup x
  let v = extern cirka_dense_set_f(x, 0, 1.0)",
            "dense: aliased output",
        ),
        // Overlapping ranges of one array.
        (
            "  let x = extern cirka_dense_new(0, 4)
  let v = extern cirka_dense_convert(x, 0, x, 1, 2)",
            "dense: aliased output",
        ),
        // A row stride below the column count and a negative offset: the
        // shape is reported.
        (
            "  let a = extern cirka_dense_new(0, 64)
  let x = extern cirka_dense_new(0, 8)
  let y = extern cirka_dense_new(0, 8)
  let m = prim sub(0, 1)
  let v = extern cirka_dense_gemv(0, 2, 8, 1.0, a, m, 4, x, 0, 0.0, y, 0)",
            "dense: shape mismatch",
        ),
        // A negative offset of the matrix before an output out of bounds.
        (
            "  let a = extern cirka_dense_new(0, 64)
  let x = extern cirka_dense_new(0, 8)
  let y = extern cirka_dense_new(0, 8)
  let m = prim sub(0, 1)
  let v = extern cirka_dense_gemv(0, 2, 8, 1.0, a, m, 8, x, 0, 0.0, y, 100)",
            "dense: out of bounds",
        ),
    ];
    for (body, msg) in cases {
        let r = dense_interp(body);
        assert_eq!(r.exit_code, 1, "{body}\n{}", r.stderr);
        assert!(
            r.stderr.contains(msg),
            "{body}\nwanted {msg}, got {}",
            r.stderr
        );
    }
    // Ranges of one array that do not overlap: the conversion copies.
    let r = dense_interp(
        "  let x = extern cirka_dense_new(0, 4)
  let _ = extern cirka_dense_set_f(x, 1, 1.5)
  let _ = extern cirka_dense_convert(x, 0, x, 2, 2)
  let a = extern cirka_dense_get_f(x, 3)
  let a10 = prim fmul(a, 10.0)
  let ai = prim f64_to_i64(a10)
  let _ = call say(ai)
  drop x",
    );
    assert_eq!(r.stdout, "15\n", "{}", r.stderr);
    assert_eq!((r.exit_code, r.leaked), (0, 0));
}
