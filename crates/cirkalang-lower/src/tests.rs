use crate::*;
use cirka_diagnostics::SourceMap;
use cirkalang_resolve::{
    Chooser, LIBRARY_SYNTAX, Loader, MemLoader, Options, Source, Syntax, resolve_program,
};

const PRELUDE: &str = include_str!("../../../lib/cirkalang/core/Prelude.cirka");

/// Serves the Prelude of the libraries as `cirka` reads it: a library, in
/// [`LIBRARY_SYNTAX`] (FEAT-0307).
struct LibPrelude(MemLoader);

impl Loader for LibPrelude {
    fn load(&mut self, sm: &mut SourceMap, path: &[String]) -> Option<Source> {
        let src = self.0.load(sm, path)?;
        Some(Source {
            syntax: Some((LIBRARY_SYNTAX, Chooser::Compiler)),
            ..src
        })
    }
}

/// `src`, a program in the legacy syntax (chosen, not left to the default
/// syntax: FEAT-0307), lowered with the Prelude of the libraries.
fn lower_src(src: &str) -> c::Program {
    let mut files = HashMap::new();
    files.insert("Prelude".to_string(), PRELUDE.to_string());
    let mut sm = SourceMap::new();
    let id = sm.add("Main.cirka", src.to_string());
    let opts = Options {
        syntax: Syntax::Legacy,
        ..Default::default()
    };
    let rp = resolve_program(&mut sm, id, src, &mut LibPrelude(MemLoader(files)), &opts)
        .unwrap_or_else(|e| {
            panic!(
                "resolve: {:?}",
                e.iter().map(|d| &d.message).collect::<Vec<_>>()
            )
        });
    let el = cirkalang_elab::elaborate(&rp);
    let p = el.program.unwrap_or_else(|| {
        panic!(
            "elab: {:?}",
            el.diags
                .iter()
                .map(|d| format!("{:?} {}", d.code, d.message))
                .collect::<Vec<_>>()
        )
    });
    lower(&p).unwrap_or_else(|e| {
        panic!(
            "lower: {:?}",
            e.iter().map(|d| &d.message).collect::<Vec<_>>()
        )
    })
}

const VECT: &str = r#"
data Vect : (0 n : Nat) -> (a : Type) -> Type where
  VNil : Vect Z a
  VCons : a -> Vect n a -> Vect (S n) a

vappend : Vect n a -> Vect m a -> Vect (plus n m) a
vappend VNil ys = ys
vappend (VCons x xs) ys = VCons x (vappend xs ys)

vlength : Vect n a -> Int
vlength VNil = 0
vlength (VCons _ xs) = 1 + vlength xs

replicate : (n : Nat) -> a -> Vect n a
replicate Z _ = VNil
replicate (S k) x = VCons x (replicate k x)

main : IO ()
main = do
  let v = vappend (replicate 2 7) (VCons 1 VNil)
  printInt (vlength v)
"#;

#[test]
fn erases_indices_and_types() {
    let p = lower_src(VECT);
    // The index `n` of Vect is gone; the element type became `Any`.
    let vect = p.data("Main.Vect").unwrap();
    assert!(vect.params.is_empty());
    let out = c::print_program(&p);
    assert!(out.contains("(Main.VCons (! Any) (! Main.Vect))"), "{out}");
    // `replicate` keeps its runtime Nat argument but no type arguments.
    let r = p.bind("Main.replicate").unwrap();
    let rb = c::print::print_bind(r);
    assert!(rb.starts_with("(def Main.replicate (forall (a"), "{rb}");
    assert!(
        rb.lines().next().unwrap().contains("(-> Prelude.Nat a"),
        "{rb}"
    );
    let a = p.bind("Main.vappend").unwrap();
    let ab = c::print::print_bind(a);
    // The Nat indices n and m are erased; only the element type remains.
    let first = ab.lines().next().unwrap();
    assert!(
        first.starts_with("(def Main.vappend (forall (a")
            && first.contains("(-> Main.Vect Main.Vect Main.Vect)")
            && !first.contains("Nat"),
        "{ab}"
    );
}

#[test]
fn polymorphism_becomes_forall() {
    let p = lower_src("main : IO ()\nmain = printInt (length (map (\\x => x + 1) [1, 2, 3]))\n");
    let m = p.bind("Prelude.map").unwrap();
    let t = c::print::print_bind(m);
    assert!(t.starts_with("(def Prelude.map (forall (a"), "{t}");
    assert!(p.bind("main").is_some());
}

#[test]
fn prelude_lowers_and_lints() {
    let p = lower_src(
        r#"
fact : Int -> Int
fact 0 = 1
fact n = n * fact (n - 1)

greet : String -> String
greet "world" = "hello!"
greet s = "hi " ++ s

main : IO ()
main = do
  printInt (fact 10)
  putStrLn (greet "world")
  printFloat (sqrt 2.0)
  putStrLn (showInt (-42) ++ showChar 'x')
"#,
    );
    assert!(p.bind("main").is_some());
}

/// The C header (`c_header`, FEAT-0313) of `src`, a program in the v2
/// syntax, with the core libraries of `lib/cirkalang/core` (`Foreign`).
fn header_of(src: &str) -> String {
    let el = elab_v2(src);
    let p = el.program.unwrap_or_else(|| {
        panic!(
            "elab: {:?}",
            el.diags
                .iter()
                .map(|d| format!("{:?} {}", d.code, d.message))
                .collect::<Vec<_>>()
        )
    });
    c_header(&p, "t.h").unwrap_or_else(|e| {
        panic!(
            "header: {:?}",
            e.iter().map(|d| &d.message).collect::<Vec<_>>()
        )
    })
}

/// The elaboration of `src`, a program in the v2 syntax, with the core
/// libraries of `lib/cirkalang/core` (`Foreign`).
fn elab_v2(src: &str) -> cirkalang_elab::Elaborated {
    let mut sm = SourceMap::new();
    let id = sm.add("Main.cirka", src.to_string());
    let opts = Options {
        syntax: Syntax::V2,
        ..Default::default()
    };
    let core = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lib/cirkalang/core");
    let mut loader = cirkalang_resolve::FsLoader::new(vec![core], 0);
    let rp = resolve_program(&mut sm, id, src, &mut loader, &opts).unwrap_or_else(|e| {
        panic!(
            "resolve: {:?}",
            e.iter().map(|d| &d.message).collect::<Vec<_>>()
        )
    });
    cirkalang_elab::elaborate(&rp)
}

/// The header spells a packed struct, a function pointer field, nested
/// arrays, `CBool` and the unsigned types (FEAT-0313, 08-ffi.md §10.3).
#[test]
fn header_spells_records_and_scalars() {
    let h = header_of(
        r#"module Main;

import Foreign;

extern "C" {
  packed struct Pk { a : CChar; b : CInt }
  struct Hd { cb : FunPtr (CInt -> CInt); ok : CBool; m : CArray 2 (CArray 3 CUInt) }
}

export "C" fn pk_b(p : Pk) -> CInt { Pk.b p }

export "C" fn hd_ok(h : Ptr Hd, n : CUInt, w : CULong, u : UInt, f : CBool) -> IO CBool { pure f }

fn main() -> IO () { pure () }
"#,
    );
    for line in [
        "#ifndef CIRKA_EXPORT_T_H",
        "struct __attribute__((packed)) Pk {\n    char a;\n    int b;\n};",
        "sizeof(struct Pk) == 5 && alignof(struct Pk) == 1",
        "offsetof(struct Pk, b) == 1",
        "typedef int (*Hd_cb_fn)(int);",
        "    Hd_cb_fn cb;\n    uint8_t ok;\n    unsigned int m[2][3];\n",
        "sizeof(long) == 8 && sizeof(unsigned long) == 8",
        "int pk_b(struct Pk p);",
        "uint8_t hd_ok(struct Hd *h, unsigned int n, unsigned long w, uint64_t u, uint8_t f);",
    ] {
        assert!(h.contains(line), "no `{line}` in:\n{h}");
    }
}

/// The header spells `CLLong` and `CULLong` `long long` and `unsigned long
/// long`, in a parameter, a result and a field, without the check of
/// `sizeof(long)` that `CLong` brings (FEAT-1049).
#[test]
fn header_spells_long_long_without_a_long_check() {
    let h = header_of(
        r#"module Main;

import Foreign;

extern "C" {
  struct Ll { a : CLLong; b : CULLong }
}

export "C" fn ll_sum(p : Ptr Ll, x : CLLong, y : CULLong) -> CLLong { x }

fn main() -> IO () { pure () }
"#,
    );
    for line in [
        "struct Ll {\n    long long a;\n    unsigned long long b;\n};",
        "long long ll_sum(struct Ll *p, long long x, unsigned long long y);",
    ] {
        assert!(h.contains(line), "no `{line}` in:\n{h}");
    }
    assert!(!h.contains("sizeof(long)"), "{h}");
}

/// The error codes of the elaboration of `src` (v2 syntax), with their
/// messages.
fn elab_errors(src: &str) -> Vec<(Option<String>, String)> {
    elab_v2(src)
        .diags
        .iter()
        .map(|d| (d.code.clone(), d.message.clone()))
        .collect()
}

/// `FunPtr (... FunPtr (CInt -> CInt) ... -> CInt)` with `levels` function
/// pointers.
fn nested_fun_ptr(levels: usize) -> String {
    let mut t = "CInt".to_string();
    for _ in 0..levels {
        t = format!("FunPtr ({t} -> CInt)");
    }
    t
}

/// The depth limit of the types of exports (E1277, `EXPORT_TYPE_DEPTH` =
/// 16) at its boundary, counted as the C header counts (BUG-0194): the
/// parameter is at level 0, each function pointer moves its parameters
/// and result one level down, and the leaf `CInt` spends no level (the
/// header spells it `int` at once). So 16 function pointers put the
/// innermost `CInt` at level 16: accepted, and the header is written; 17
/// put it at level 17: E1277.
#[test]
fn export_depth_limit_counts_c_types_as_leaves() {
    let src = |levels: usize| {
        format!(
            "module Main;\n\nimport Foreign;\n\n\
             export \"C\" fn deep(cb : {}) -> CInt {{ MkCInt 0 }}\n\n\
             fn main() -> IO () {{ pure () }}\n",
            nested_fun_ptr(levels)
        )
    };
    let h = header_of(&src(16));
    let inner = format!("deep_arg0{}_fn", "_arg0".repeat(15));
    assert!(h.contains(&format!("typedef int (*{inner})(int);")), "{h}");
    assert!(h.contains("int deep(deep_arg0_fn cb);"), "{h}");
    let errs = elab_errors(&src(17));
    assert!(
        errs.iter()
            .any(|(c, m)| c.as_deref() == Some("E1277")
                && m.contains("nested more than 16 levels deep")),
        "{errs:?}"
    );
}

/// A generic type that holds a pointer to itself (BUG-0194): the cycle
/// passes through a pointer and reaches `Node CInt` again, so the check of
/// exports skips it (no E1277), and the header spells the pointer at the
/// repeat `void *`, in a parameter and in a field. A self-pointing type in
/// a function pointer type is `void *` at the first repeat too, not a
/// pointer to a pointer down to the depth limit.
#[test]
fn header_spells_self_pointing_wrappers() {
    let h = header_of(
        r#"module Main;

import Foreign;

data Node(a : Type) { MkNode (Ptr (Node a)); }

data L { MkL (Ptr L); }

extern "C" {
  struct Holder { n : Ptr (Node CInt); k : CInt }
}

export "C" fn f(p : Ptr (Node CInt)) -> CInt { MkCInt 0 }

export "C" fn fh(h : Ptr Holder) -> CInt { MkCInt 0 }

export "C" fn g(cb : FunPtr (L -> CInt)) -> CInt { MkCInt 0 }

fn main() -> IO () { pure () }
"#,
    );
    for line in [
        "int f(void **p);",
        "    void **n;\n    int k;\n",
        "int fh(struct Holder *h);",
        "typedef int (*g_arg0_fn)(void *);",
        "int g(g_arg0_fn cb);",
    ] {
        assert!(h.contains(line), "no `{line}` in:\n{h}");
    }
    assert!(!h.contains("void ***"), "{h}");
}

/// Polymorphic recursion never meets the same instance again: the check
/// reaches the depth limit and fails closed with E1277 (BUG-0194).
#[test]
fn export_polymorphic_recursion_fails_closed() {
    let errs = elab_errors(
        r#"module Main;

import Foreign;

data T(a : Type) { MkT (Ptr (T (List a))); }

export "C" fn f(p : Ptr (T CInt)) -> CInt { MkCInt 0 }

fn main() -> IO () { pure () }
"#,
    );
    assert!(
        errs.iter()
            .any(|(c, m)| c.as_deref() == Some("E1277")
                && m.contains("nested more than 16 levels deep")),
        "{errs:?}"
    );
}

/// The source of the review's input (BUG-0194, item 6): a wrapper `X` of a
/// function pointer whose parameter points to a struct `R`, whose field
/// holds `X` again (through a pointer), and whose result is `levels`
/// nested function pointers. The field is `Ptr X`, not a wrapper of `X`
/// held by value: a struct's fields need `Eq`, `Show` and `Storable`
/// (E1253), which `Ptr a` has and a wrapper declared here does not.
fn record_cycle_src(levels: usize) -> String {
    format!(
        "module Main;\n\nimport Foreign;\n\n\
         data X {{ MkX (FunPtr (Ptr R -> {})); }}\n\n\
         extern \"C\" {{\n  struct R {{ f : Ptr X }}\n}}\n\n\
         export \"C\" fn e(x : X) -> CInt {{ MkCInt 0 }}\n\n\
         fn main() -> IO () {{ pure () }}\n",
        nested_fun_ptr(levels)
    )
}

/// The fields of a struct are judged as the C header spells them (BUG-0194,
/// item 6): from level 0, with no cycle frame from outside the struct. The
/// header spells `R.f` by itself: the pointer at level 0, `X` at 1, its
/// function pointer at 2, and that function pointer's parameter and result
/// at 3. So a result of 13 nested function pointers puts its innermost
/// `CInt` at level 3 + 13 = 16: accepted, and the header is written. With
/// 14 it is at 17: E1277 (the header would have written the pointee as
/// `void`, wrongly). The check used to keep the frame of `X` from the
/// parameter, skip `X` inside `R.f` as a cycle, and so measure only the
/// parameter's path.
#[test]
fn export_record_fields_start_again_at_level_zero() {
    let h = header_of(&record_cycle_src(13));
    assert!(h.contains("struct R {\n    R_f_fn *f;\n};"), "{h}");
    assert!(h.contains("int e(e_arg0_fn x);"), "{h}");
    let errs = elab_errors(&record_cycle_src(14));
    assert!(
        errs.iter()
            .any(|(c, m)| c.as_deref() == Some("E1277")
                && m.contains("nested more than 16 levels deep")),
        "{errs:?}"
    );
}

/// A struct that points to itself is accepted and the check ends (BUG-0194,
/// item 6): each struct's fields are checked once, and a struct met again
/// is not entered, as the header spells it by its tag.
#[test]
fn export_self_pointing_struct_is_accepted() {
    let h = header_of(
        r#"module Main;

import Foreign;

extern "C" {
  struct Node { next : Ptr Node; v : CInt }
}

export "C" fn f(n : Ptr Node) -> CInt { MkCInt 0 }

fn main() -> IO () { pure () }
"#,
    );
    assert!(
        h.contains("struct Node {\n    struct Node *next;\n    int v;\n};"),
        "{h}"
    );
    assert!(h.contains("int f(struct Node *n);"), "{h}");
}

/// A struct reached deep in a parameter, with shallow fields (BUG-0194,
/// item 6): 15 nested function pointers put the innermost `Ptr R` at level
/// 15 and `R` at 16, within the limit. The fields of `R` start again at
/// level 0, as the header spells them, so its function pointer field (the
/// field at 0, its parameter and result at 1) is accepted although it lies
/// "below" level 16 on the parameter's path.
#[test]
fn export_deep_record_with_shallow_fields_is_accepted() {
    let mut t = "Ptr R".to_string();
    for _ in 0..15 {
        t = format!("FunPtr ({t} -> CInt)");
    }
    let h = header_of(&format!(
        "module Main;\n\nimport Foreign;\n\n\
         extern \"C\" {{\n  struct R {{ cb : FunPtr (CInt -> CInt); n : CInt }}\n}}\n\n\
         export \"C\" fn deep(cb : {t}) -> CInt {{ MkCInt 0 }}\n\n\
         fn main() -> IO () {{ pure () }}\n"
    ));
    let inner = format!("deep_arg0{}_fn", "_arg0".repeat(14));
    assert!(
        h.contains(&format!("typedef int (*{inner})(struct R *);")),
        "{h}"
    );
    assert!(h.contains("typedef int (*R_cb_fn)(int);"), "{h}");
}

/// The program of BUG-0199: type aliases of an extern block, `F0` is
/// `CInt` and each `F{i}` a function pointer type with 4 parameters of
/// type `F{i-1}`, up to `F16`; the export `e` takes an `F16`. (A function
/// `fn f0() -> Type` would not do: it has no body when the exports are
/// checked, and the boundary check refuses it.)
fn alias_tower_src() -> String {
    let mut s =
        String::from("module Main;\n\nimport Foreign;\n\nextern \"C\" {\n  type F0 = CInt;\n");
    for i in 1..=16 {
        let p = format!("F{}", i - 1);
        s.push_str(&format!(
            "  type F{i} = FunPtr ({p} -> {p} -> {p} -> {p} -> CInt);\n"
        ));
    }
    s.push_str(
        "}\n\nexport \"C\" fn e(cb : F16) -> CInt { MkCInt 0 }\n\n\
         fn main() -> IO () { pure () }\n",
    );
    s
}

/// The header of 16 nested aliases of function pointer types with 4
/// parameters each (BUG-0199, ADR-290) has one `typedef` per level, named
/// after the first parameter on each level, and is written at once. It
/// used to name each type after every place it came, and so wrote about
/// 4^16 of them.
#[test]
fn header_names_each_function_type_once() {
    let h = header_of(&alias_tower_src());
    assert_eq!(h.matches("typedef ").count(), 16, "{h}");
    let name = |level: usize| format!("e{}_fn", "_arg0".repeat(17 - level));
    for level in 2..=16 {
        let p = name(level - 1);
        let line = format!("typedef int (*{})({p}, {p}, {p}, {p});", name(level));
        assert!(h.contains(&line), "no `{line}` in:\n{h}");
    }
    let inner = format!("typedef int (*{})(int, int, int, int);", name(1));
    assert!(h.contains(&inner), "no `{inner}` in:\n{h}");
    assert!(h.contains("int e(e_arg0_fn cb);"), "{h}");
}

/// The names of the function pointer types (ADR-290): in one export's
/// signature, the same type again reuses the name of its first place, in
/// the parameters (`a` and `b`) and nested in another function type
/// (`c`); in one struct's fields too (`Two.g`). Each export and each
/// struct names its types by itself.
#[test]
fn header_reuses_the_typedef_of_a_repeated_function_type() {
    let h = header_of(
        r#"module Main;

import Foreign;

extern "C" {
  struct Two { f : FunPtr (CInt -> CInt); g : FunPtr (CInt -> CInt) }
}

export "C" fn e(a : FunPtr (CInt -> CInt), b : FunPtr (CInt -> CInt), c : FunPtr (FunPtr (CInt -> CInt) -> CInt)) -> CInt { MkCInt 0 }

export "C" fn two(t : Ptr Two) -> CInt { MkCInt 0 }

fn main() -> IO () { pure () }
"#,
    );
    let expected = r#"/* Generated by `cirka build --emit-header`: the C declarations of the
 * functions that the program exports (`export "C" fn`). Do not edit. */
#ifndef CIRKA_EXPORT_T_H
#define CIRKA_EXPORT_T_H

#include <stddef.h>
#include <stdint.h>

#include "cirka_lib.h"

#ifdef __cplusplus
extern "C" {
#endif

struct Two;

typedef int (*e_arg0_fn)(int);
typedef int (*e_arg2_fn)(e_arg0_fn);
typedef int (*Two_f_fn)(int);

struct Two {
    Two_f_fn f;
    Two_f_fn g;
};

/* The sizes and layouts that the Cirka code uses. */
#ifdef __cplusplus
static_assert(sizeof(struct Two) == 16 && alignof(struct Two) == 8 && offsetof(struct Two, f) == 0 && offsetof(struct Two, g) == 8, "the layout of struct Two");
#else
_Static_assert(sizeof(struct Two) == 16 && _Alignof(struct Two) == 8 && offsetof(struct Two, f) == 0 && offsetof(struct Two, g) == 8, "the layout of struct Two");
#endif

int e(e_arg0_fn a, e_arg0_fn b, e_arg2_fn c);
int two(struct Two *t);

#ifdef __cplusplus
}
#endif

#endif /* CIRKA_EXPORT_T_H */
"#;
    assert_eq!(h, expected);
}

/// A function pointer type reuses a name only where its spelling would be
/// the same (ADR-290, BUG-0199). `F` (`FunPtr (Ptr W -> CInt)`) is spelled
/// twice in `a`: at the top, and inside `W`, where its `Ptr W` is the
/// repeat after a pointer that the header writes `void *`. In `b`, `F`
/// comes inside `W` again and reuses the inner one's name, not the outer
/// one's, whose parameter is spelled in full.
#[test]
fn header_reuses_a_typedef_only_where_it_spells_alike() {
    let h = header_of(
        r#"module Main;

import Foreign;

data W { MkW (Ptr (FunPtr (Ptr W -> CInt))); }

export "C" fn e(a : FunPtr (Ptr W -> CInt), b : Ptr W) -> CInt { MkCInt 0 }

fn main() -> IO () { pure () }
"#,
    );
    let expected = "\ntypedef int (*e_arg0_arg0_fn)(void *);\n\
                    typedef int (*e_arg0_fn)(e_arg0_arg0_fn **);\n\n\
                    int e(e_arg0_fn a, e_arg0_arg0_fn **b);\n";
    assert!(h.contains(expected), "no `{expected}` in:\n{h}");
    assert_eq!(h.matches("typedef ").count(), 2, "{h}");
}

/// A match stuck on a run-time variable, read back into the argument of an
/// instance (`many n : Int`), matches on an expression (`k < 5`), not on a
/// variable: lowering binds the scrutinee first instead of stopping with an
/// internal error (BUG-0253). A nested match, in an alternative and in the
/// scrutinee, is lowered the same way.
#[test]
fn match_on_an_expression_binds_the_scrutinee() {
    let el = elab_v2(
        r#"module Main;

data Tagged(n : Int, a : Type) { MkTagged a; }

trait Width(a : Type) {
  fn width(a) -> Int;
}

impl[many n : Int, implicit a : Type] Width (Tagged n a) {
  fn width(_) { n }
}

fn f(k : Int) -> Int {
  width (MkTagged True : Tagged (if (k < 5) { 1 } else { 2 }) Bool)
}

fn g(k : Int) -> Int {
  width (MkTagged True : Tagged (if (k < 5 && k > 1) { if (k < 3) { 1 } else { 2 } } else { 3 }) Bool)
}

fn main() -> IO () { pure () }
"#,
    );
    let p = el.program.unwrap_or_else(|| {
        panic!(
            "elab: {:?}",
            el.diags
                .iter()
                .map(|d| format!("{:?} {}", d.code, d.message))
                .collect::<Vec<_>>()
        )
    });
    let prog = lower_unlinted(&p).unwrap_or_else(|e| {
        panic!(
            "lower: {:?}",
            e.iter().map(|d| &d.message).collect::<Vec<_>>()
        )
    });
    for f in ["Main.f", "Main.g"] {
        let b = c::print::print_bind(prog.bind(f).unwrap());
        assert!(!b.contains("internal error"), "{b}");
    }
}

/// The dense array primitives call the runtime functions of `dense.core`,
/// and a program declares only those it calls; a program without them
/// declares none (19-dense-simd.md §8.8).
#[test]
fn dense_primitives_declare_only_the_runtime_functions_they_call() {
    let decls = c::parse_program(cirka_diagnostics::FileId(0), DENSE_SUPPORT).unwrap();
    assert!(!decls.externs.is_empty());
    for d in &decls.externs {
        assert!(d.name.starts_with("cirka_dense_"), "{}", d.name);
        assert!(d.c_sig.is_none(), "{}", d.name);
    }
    let dense_externs = |p: &c::Program| {
        let mut v: Vec<String> = p
            .externs
            .iter()
            .map(|e| e.name.clone())
            .filter(|n| n.contains("dense"))
            .collect();
        v.sort();
        v
    };
    let p = lower_src(
        r#"
prim Dense : Type -> Type
prim primDenseNew : Int -> Int -> Dense Int
prim primDenseLen : Dense Int -> Int

main : IO ()
main = printInt (primDenseLen (primDenseNew 0 4))
"#,
    );
    assert_eq!(dense_externs(&p), ["cirka_dense_len", "cirka_dense_new"]);
    let plain = lower_src("main : IO ()\nmain = printInt 1\n");
    assert!(dense_externs(&plain).is_empty());
}

/// The kernel primitives (BUG-0300, 19-dense-simd.md §8.2): an in-place
/// kernel makes its output writable with `cirka_dense_unique` before it
/// calls the runtime function, and `primDenseDot` calls its function on the
/// borrowed arrays and boxes the `Double#` result as a `Float`.
#[test]
fn dense_kernel_primitives_write_in_place_or_return_a_float() {
    let binds = |p: &c::Program| -> String { p.binds.iter().map(c::print::print_bind).collect() };
    let dense_externs = |p: &c::Program| {
        let mut v: Vec<String> = p
            .externs
            .iter()
            .map(|e| e.name.clone())
            .filter(|n| n.contains("dense"))
            .collect();
        v.sort();
        v
    };
    let map = lower_src(
        r#"
prim Dense : Type -> Type
prim primDenseNew : Int -> Int -> Dense Int
prim primDenseLen : Dense Int -> Int
prim primDenseThaw : Dense Int -> Unique (Dense Int)
prim primDenseMap : Int -> Float -> Dense Int -> Int -> (1 u : Unique (Dense Int)) -> Int -> Int -> Unique (Dense Int)

main : IO ()
main = printInt (primDenseLen (freeze (primDenseMap 0 2.0 (primDenseNew 0 4) 0 (primDenseThaw (primDenseNew 0 4)) 0 4)))
"#,
    );
    assert_eq!(
        dense_externs(&map),
        [
            "cirka_dense_len",
            "cirka_dense_map",
            "cirka_dense_new",
            "cirka_dense_unique"
        ]
    );
    let b = binds(&map);
    // One `cirka_dense_unique` for `primDenseThaw`, one for the output of
    // the kernel.
    assert_eq!(b.matches("(extern cirka_dense_unique ").count(), 2, "{b}");
    assert_eq!(b.matches("(extern cirka_dense_map ").count(), 1, "{b}");
    let dot = lower_src(
        r#"
prim Dense : Type -> Type
prim primDenseNew : Int -> Int -> Dense Int
prim primDenseDot : Dense Int -> Int -> Dense Int -> Int -> Int -> Float

main : IO ()
main = printFloat (primDenseDot (primDenseNew 0 4) 0 (primDenseNew 0 4) 0 4)
"#,
    );
    assert_eq!(dense_externs(&dot), ["cirka_dense_dot", "cirka_dense_new"]);
    let b = binds(&dot);
    assert!(b.contains("(con F# () (extern cirka_dense_dot "), "{b}");
}

/// Every `cirka_dense_*` entry point of the runtime (`cirka_rt.h`, the same
/// as the `extern "C"` functions of `dense/abi.rs`) has a primitive whose
/// lowering calls it, or is in `EXCLUDED` with its reason; every function
/// the lowering calls is declared in `dense.core`, and every declaration is
/// called (BUG-0300). A new runtime entry point without a primitive or an
/// exclusion fails here.
#[test]
fn dense_runtime_entry_points_have_primitives() {
    use std::collections::BTreeSet;
    /// The names `cirka_dense_*` spelled after `before` and followed by
    /// `after` in `text`.
    fn names(text: &str, before: &str, after: char) -> BTreeSet<String> {
        let pat = format!("{before}cirka_dense_");
        let mut out = BTreeSet::new();
        for (i, _) in text.match_indices(pat.as_str()) {
            let rest = &text[i + before.len()..];
            let end = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(rest.len());
            if rest[end..].starts_with(after) {
                out.insert(rest[..end].to_string());
            }
        }
        out
    }
    // The entry points without a primitive, each with its reason.
    const EXCLUDED: &[(&str, &str)] = &[(
        "cirka_dense_writable",
        "for tests and diagnostics only (19-dense-simd.md §8.2); the lowering makes \
         an output writable with cirka_dense_unique, which copies a shared array",
    )];
    let header = names(
        include_str!("../../cirka-runtime/include/cirka_rt.h"),
        "",
        '(',
    );
    let abi = names(
        include_str!("../../cirka-runtime/src/dense/abi.rs"),
        "fn ",
        '(',
    );
    assert_eq!(
        header, abi,
        "the entry points of cirka_rt.h and dense/abi.rs"
    );
    assert_eq!(abi.len(), 28, "{abi:?}");
    let calls = names(include_str!("lib.rs"), "\"", '"');
    let decls: BTreeSet<String> = c::parse_program(cirka_diagnostics::FileId(0), DENSE_SUPPORT)
        .unwrap()
        .externs
        .into_iter()
        .map(|d| d.name)
        .collect();
    assert_eq!(
        calls, decls,
        "the functions the lowering calls and dense.core"
    );
    for n in &decls {
        assert!(
            abi.contains(n),
            "`{n}` is in dense.core but not in the runtime"
        );
    }
    for (n, why) in EXCLUDED {
        assert!(!why.is_empty(), "`{n}`");
        assert!(abi.contains(*n), "the excluded `{n}` is not in the runtime");
        assert!(
            !decls.contains(*n),
            "`{n}` has a primitive; drop its exclusion"
        );
    }
    let missing: Vec<&String> = abi
        .iter()
        .filter(|n| !decls.contains(*n) && !EXCLUDED.iter().any(|(x, _)| *x == n.as_str()))
        .collect();
    assert!(
        missing.is_empty(),
        "runtime entry points without a primitive or an exclusion: {missing:?}"
    );
}

/// The direct subexpressions of `e`.
fn subexprs(e: &c::Expr) -> Vec<&c::Expr> {
    match e {
        c::Expr::Var(_) | c::Expr::Global(_) | c::Expr::Lit(_) | c::Expr::Panic(..) => Vec::new(),
        c::Expr::Con(_, _, xs) | c::Expr::Prim(_, _, xs) | c::Expr::Extern(_, xs) => {
            xs.iter().collect()
        }
        c::Expr::App(f, a) => vec![&**f, &**a],
        c::Expr::TyApp(f, _)
        | c::Expr::Lam(_, f)
        | c::Expr::TyLam(_, _, f)
        | c::Expr::Cast(f, _) => vec![&**f],
        c::Expr::Let(b, body) => {
            let mut v: Vec<&c::Expr> = match b {
                c::Bind::NonRec(_, r) => vec![&**r],
                c::Bind::Rec(bs) => bs.iter().map(|(_, r)| r).collect(),
            };
            v.push(&**body);
            v
        }
        c::Expr::LetStrict(_, r, body) => vec![&**r, &**body],
        c::Expr::Case(s, _, _, alts) => {
            let mut v = vec![&**s];
            v.extend(alts.iter().map(|a| &a.rhs));
            v
        }
    }
}

/// Whether `e` reads C memory: calls a struct's `$peek` or
/// `cirka_mem_read`.
fn reads_c_memory(e: &c::Expr) -> bool {
    match e {
        c::Expr::Global(g) if g.ends_with("$peek") => true,
        c::Expr::Extern(n, _) if n.starts_with("cirka_mem_read") => true,
        _ => subexprs(e).into_iter().any(reads_c_memory),
    }
}

/// The lazy positions of `e` (arguments of calls, fields of constructors,
/// right-hand sides of lazy `let`s, recursive or not) whose expressions
/// read C memory: Core to MIR makes each a thunk, which may run after the
/// memory is gone. The right-hand side of a `let!` is strict.
fn lazy_c_reads(e: &c::Expr) -> Vec<&c::Expr> {
    let lazy: Vec<&c::Expr> = match e {
        c::Expr::App(_, a) => vec![&**a],
        c::Expr::Con(_, _, xs) => xs.iter().collect(),
        c::Expr::Let(c::Bind::NonRec(_, r), _) => vec![&**r],
        c::Expr::Let(c::Bind::Rec(bs), _) => bs.iter().map(|(_, r)| r).collect(),
        _ => Vec::new(),
    };
    let mut out: Vec<&c::Expr> = lazy.into_iter().filter(|x| reads_c_memory(x)).collect();
    for s in subexprs(e) {
        out.extend(lazy_c_reads(s));
    }
    out
}

/// The handlers of the functions that C calls (a `"wrapper"` callback,
/// 08-ffi.md §7.2, and an export, §10) read their struct arguments from
/// their C addresses with `let!` before the call, not in its lazy
/// arguments, which Core to MIR makes thunks that may run after C has
/// returned and the memory is gone (BUG-0342). Also with a struct result
/// (the `out` address) and an action. `main` uses both wrappers, so that
/// their handlers are made.
#[test]
fn c_called_functions_read_struct_arguments_before_the_call() {
    let el = elab_v2(
        r#"module Main;

import Foreign;

extern "C" {
  struct Small { x : CInt; y : CInt }
  struct Large { a : CLong; b : CLong; c : CLong; d : CLong; e : CLong }

  fn mkSmallFn(Small -> IO ()) -> IO (FunPtr (Small -> IO ())) = "wrapper";
  fn mkMixFn(CInt -> Large -> IO Small) -> IO (FunPtr (CInt -> Large -> IO Small)) = "wrapper";
}

export "C" fn keep(s : Small, n : CInt, l : Large) -> CInt { n }

fn main() -> IO () do {
  f <- mkSmallFn (\_ => pure ());
  freeFunPtr f;
  g <- mkMixFn (\n, _ => pure (MkSmall n n));
  freeFunPtr g
}
"#,
    );
    let p = el.program.unwrap_or_else(|| {
        panic!(
            "elab: {:?}",
            el.diags
                .iter()
                .map(|d| format!("{:?} {}", d.code, d.message))
                .collect::<Vec<_>>()
        )
    });
    let prog = lower(&p).unwrap_or_else(|e| {
        panic!(
            "lower: {:?}",
            e.iter().map(|d| &d.message).collect::<Vec<_>>()
        )
    });
    let handlers: Vec<&c::TopBind> = prog
        .binds
        .iter()
        .filter(|b| b.name.ends_with("$handler") || b.name.ends_with("$export"))
        .collect();
    let names: Vec<&str> = handlers.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(handlers.len(), 3, "{names:?}");
    // The handlers that read C memory in a lazy position, all of them, so
    // that one failing run names every one.
    let mut late_names: Vec<&str> = Vec::new();
    let mut late_texts: Vec<String> = Vec::new();
    for b in handlers {
        let text = c::print::print_bind(b);
        // The struct arguments are read in the handler...
        assert!(reads_c_memory(&b.expr), "{text}");
        // ... but not in a lazy position.
        let late = lazy_c_reads(&b.expr);
        if !late.is_empty() {
            late_names.push(b.name.as_str());
            late_texts.push(format!(
                "{}: {} lazy arguments read C memory:\n{text}",
                b.name,
                late.len()
            ));
        }
    }
    assert!(
        late_names.is_empty(),
        "{} of 3 handlers read C memory lazily: {late_names:?}\n{}",
        late_names.len(),
        late_texts.join("\n")
    );
}
