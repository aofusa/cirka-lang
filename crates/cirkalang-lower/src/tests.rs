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
    let mut sm = SourceMap::new();
    let id = sm.add("Main.cirka", src.to_string());
    let opts = Options {
        syntax: Syntax::V2,
        ..Default::default()
    };
    let core = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lib/cirkalang/core");
    let mut loader = cirkalang_resolve::FsLoader {
        roots: vec![core],
        own_roots: 0,
    };
    let rp = resolve_program(&mut sm, id, src, &mut loader, &opts).unwrap_or_else(|e| {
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
    c_header(&p, "t.h").unwrap_or_else(|e| {
        panic!(
            "header: {:?}",
            e.iter().map(|d| &d.message).collect::<Vec<_>>()
        )
    })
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
