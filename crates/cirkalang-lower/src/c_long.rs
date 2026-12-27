//! C `long` in the declarations that cross to C (BUG-0200, ADR-244,
//! 08-ffi.md §7.5).
//!
//! `CLong` and `CULong` cross as 64-bit integers (`foreign_cty`) and take
//! 8 bytes in memory (their `Storable` instances): C `long` on LP64
//! (Linux, macOS), but not on LLP64 (Windows), where it has 32 bits. The
//! externs (of the C convention: calls, `"dynamic"` calls, `"wrapper"`
//! callbacks and addresses; and of the runtime's, whose functions take
//! `Int` and never `CLong`), the exports, and the structs and unions whose
//! C types hold one anywhere (a parameter or the result, behind `Ptr` or
//! `OwnedPtr`, in a field of a struct or union, in a function pointer
//! type) are recorded in `Program::c_long_uses`, and the code generator
//! refuses them for a target whose C `long` has 32 bits (`check_target`).
//! `CLLong` and `CULLong` (`long long`, 64 bits on every target,
//! FEAT-1049) are not recorded: the walk matches the names of `CLong` and
//! `CULong` only.

use super::*;
use std::collections::HashSet;

/// How many pointers, function types, arrays and wrappers with type
/// arguments the walk goes through: a type that holds itself through them
/// (`data Node(a : Type) { MkNode (Ptr (Node a)); }`) ends there.
const DEPTH: u32 = 2 * EXPORT_TYPE_DEPTH;

/// What one walk has entered: the structs and unions, and the wrappers
/// without type arguments, are walked once each.
type Seen = HashSet<GName>;

impl Lower<'_> {
    /// The declarations whose C types use `CLong` or `CULong`
    /// (`Program::c_long_uses`): the externs in the order of the program,
    /// then the exports, then the structs and unions. The items of extern
    /// blocks that the program does not use are left out, as they are not
    /// lowered.
    pub(crate) fn c_long_uses(&self) -> Vec<c::CLongUse> {
        let mut out: Vec<c::CLongUse> = Vec::new();
        let mut push = |what: String, ty: &str| {
            let u = c::CLongUse {
                what,
                ty: ty.to_string(),
                c: c::CModelInt::Long,
            };
            if !out.contains(&u) {
                out.push(u);
            }
        };
        for g in &self.p.order {
            if self.p.unused.contains(g) {
                continue;
            }
            // Both conventions. The runtime's functions (`extern "cirka"`)
            // take `Int`, never `CLong`, so a declaration of the runtime's
            // convention that uses it names something else, such as a C
            // function, which would get 64 bits where it has 32 (the
            // libraries have none: this refuses nothing they declare).
            let Global::Extern { ty, .. } = self.p.get(*g) else {
                continue;
            };
            self.fuel.set(FUEL);
            let tv = self.ev().eval(&Vec::new(), ty);
            if let Some(t) = self.c_long_in(&tv, &mut Seen::new(), 0) {
                push(format!("extern `{}`", self.p.short_name(*g)), t);
            }
        }
        for x in &self.p.exports {
            let Some(ty) = self.p.type_of(x.def) else {
                continue;
            };
            self.fuel.set(FUEL);
            let tv = self.ev().eval(&Vec::new(), ty);
            if let Some(t) = self.c_long_in(&tv, &mut Seen::new(), 0) {
                push(format!("export `{}`", x.symbol), t);
            }
        }
        let mut recs: Vec<(GName, &CRecord)> = self
            .p
            .c_records
            .iter()
            .filter(|(g, _)| !self.p.unused.contains(*g))
            .map(|(g, r)| (*g, r))
            .collect();
        recs.sort_by_key(|(g, _)| g.0);
        for (g, r) in recs {
            self.fuel.set(FUEL);
            let mut seen = Seen::from([g]);
            let found = self
                .c_record_field_tys(g, r)
                .iter()
                .find_map(|t| self.c_long_in(t, &mut seen, 0));
            if let Some(t) = found {
                let kind = if r.union { "union" } else { "struct" };
                push(format!("C {kind} `{}`", self.p.short_name(g)), t);
            }
        }
        out
    }

    /// The type of `Foreign`, `CLong` or `CULong`, that the C type of `v`
    /// holds (the first one met), if any: `v` as `extern_pass` and
    /// `c_type` take a parameter, a result or a field (a type wrapping one
    /// value is that value's type), and also what a `Ptr`, an `OwnedPtr`
    /// or a `CArray` holds, the fields of a struct or union, and the
    /// parameters and the result of a function type (`FunPtr F`, the
    /// function of a callback).
    fn c_long_in(&self, v: &Val, seen: &mut Seen, depth: u32) -> Option<&'static str> {
        if depth > DEPTH {
            return None;
        }
        match self.whnf(v) {
            f @ Val::Pi(..) => self.c_long_in_fn(&f, seen, depth + 1),
            Val::Data(d, args) => {
                if let Some(r) = self.p.c_records.get(&d) {
                    if !seen.insert(d) {
                        return None;
                    }
                    return self
                        .c_record_field_tys(d, r)
                        .iter()
                        .find_map(|t| self.c_long_in(t, seen, depth));
                }
                match self.p.name(d) {
                    "Foreign.CLong" => Some("CLong"),
                    "Foreign.CULong" => Some("CULong"),
                    "Foreign.Ptr" | "Foreign.OwnedPtr" | "Foreign.FunPtr" if args.len() == 1 => {
                        self.c_long_in(&args[0].0, seen, depth + 1)
                    }
                    "Foreign.CArray" if args.len() == 2 => {
                        self.c_long_in(&args[1].0, seen, depth + 1)
                    }
                    _ => {
                        // Without type arguments, its field is always the
                        // same type: walked once.
                        if args.is_empty() && !seen.insert(d) {
                            return None;
                        }
                        let (_, field) = self.single_field(d, &args)?;
                        let depth = if args.is_empty() { depth } else { depth + 1 };
                        self.c_long_in(&field, seen, depth)
                    }
                }
            }
            _ => None,
        }
    }

    /// [`Self::c_long_in`] of the explicit parameters and of the result
    /// of the function type `f` (`IO R` is `R`).
    fn c_long_in_fn(&self, f: &Val, seen: &mut Seen, depth: u32) -> Option<&'static str> {
        let mut v = f.clone();
        let mut l = 0;
        let result = loop {
            match self.whnf(&v) {
                Val::Pi(_, _, icit, a, clo) => {
                    if icit == Icit::Expl
                        && let Some(t) = self.c_long_in(&a, seen, depth)
                    {
                        return Some(t);
                    }
                    v = self.ev().inst(&clo, Val::var(l));
                    l += 1;
                }
                r => break r,
            }
        };
        let result = match &result {
            Val::Neutral(Head::Global(h), sp)
                if sp.len() == 1 && matches!(self.p.prim_of(*h), Some(Prim::IO | Prim::IO1)) =>
            {
                match &sp[0] {
                    Elim::App(a, _) => a.clone(),
                    Elim::Case(..) => return None,
                }
            }
            _ => result,
        };
        self.c_long_in(&result, seen, depth)
    }
}

#[cfg(test)]
mod tests {
    use crate::*;
    use cirka_diagnostics::SourceMap;
    use cirkalang_resolve::{FsLoader, Options, Syntax, resolve_program};

    /// `src`, a program in the v2 syntax, lowered with the core libraries
    /// of `lib/cirkalang/core` (`Foreign`).
    fn lowered(src: &str) -> c::Program {
        let mut sm = SourceMap::new();
        let id = sm.add("Main.cirka", src.to_string());
        let opts = Options {
            syntax: Syntax::V2,
            ..Default::default()
        };
        let core =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lib/cirkalang/core");
        let mut loader = FsLoader::new(vec![core], 0);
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
        lower_unlinted(&p).unwrap_or_else(|e| {
            panic!(
                "lower: {:?}",
                e.iter().map(|d| &d.message).collect::<Vec<_>>()
            )
        })
    }

    /// The declarations that use `CLong` or `CULong` are recorded (BUG-0200):
    /// as a parameter, as a result, behind a `Ptr`, in a field of a struct
    /// reached through pointers (both structs too), in a callback's
    /// function, in an export and in an extern of the runtime's convention
    /// (which would call a C function with 64 bits). `CInt`, `CSize`,
    /// `CSSize` (also 64 bits, but on Windows too) and `Int` are not, nor an
    /// extern that the program does not use.
    #[test]
    fn declarations_that_use_c_long_are_recorded() {
        let p = lowered(
            r#"module Main;

import Foreign;

extern "C" {
  struct Inner { n : CLong; }
  struct Outer { i : Ptr Inner; k : CInt; }
  struct Plain { a : CInt; b : CSize; }

  fn labs(x : CLong) -> CLong;
  fn lret(x : CInt) -> IO CULong;
  fn lptr(p : Ptr CLong) -> IO ();
  fn outer(o : Ptr Outer) -> IO CInt;
  fn mk_cb(CLong -> IO ()) -> IO (FunPtr (CLong -> IO ())) = "wrapper";
  fn plain(a : CInt, b : CSize, c : CSSize, d : Int, p : Ptr Plain) -> IO CInt;
  fn unused_long(x : CLong) -> CLong;
}

extern "cirka" {
  fn cirka_long_test(CLong) -> IO Int;
}

export "C" fn e(x : CULong) -> CInt { MkCInt 0 }

export "C" fn fine(x : CInt) -> CInt { x }

fn u1(x : CLong) -> CLong { labs x }
fn u2(x : CInt) -> IO CULong { lret x }
fn u3(p : Ptr CLong) -> IO () { lptr p }
fn u4(o : Ptr Outer) -> IO CInt { outer o }
fn u5(f : CLong -> IO ()) -> IO (FunPtr (CLong -> IO ())) { mk_cb f }
fn u6(a : CInt, b : CSize, c : CSSize, p : Ptr Plain) -> IO CInt { plain a b c 1 p }
fn u7(a : CLong) -> IO Int { cirka_long_test a }

fn main() -> IO () { pure () }
"#,
        );
        let uses: Vec<(&str, &str)> = p
            .c_long_uses
            .iter()
            .map(|u| (u.what.as_str(), u.ty.as_str()))
            .collect();
        for (what, ty) in [
            ("extern `labs`", "CLong"),
            ("extern `lret`", "CULong"),
            ("extern `lptr`", "CLong"),
            ("extern `outer`", "CLong"),
            ("extern `mk_cb`", "CLong"),
            ("extern `cirka_long_test`", "CLong"),
            ("export `e`", "CULong"),
            ("C struct `Inner`", "CLong"),
            ("C struct `Outer`", "CLong"),
        ] {
            assert!(uses.contains(&(what, ty)), "no {what} ({ty}) in {uses:?}");
        }
        for what in [
            "extern `plain`",
            "extern `unused_long`",
            "export `fine`",
            "C struct `Plain`",
        ] {
            assert!(uses.iter().all(|(w, _)| *w != what), "{what} in {uses:?}");
        }
        assert_eq!(uses.len(), 9, "{uses:?}");
        assert!(p.c_long_uses.iter().all(|u| u.c == c::CModelInt::Long));
    }

    /// `CLLong` and `CULLong` (FEAT-1049) cross as `i64` and `u64`, as
    /// `CLong` and `CULong` do on LP64, in a parameter, a result and the
    /// fields of a struct; and they are not recorded, so `check_target`
    /// accepts them where C `long` has 32 bits. `CLong` beside them still
    /// is.
    #[test]
    fn long_long_is_64_bits_and_not_recorded() {
        let p = lowered(
            r#"module Main;

import Foreign;

extern "C" {
  struct LlPair { a : CLLong; b : CULLong; }

  fn llabs(x : CLLong) -> CLLong;
  fn strtoull(s : Ptr CChar, end : Ptr (Ptr CChar), base : CInt) -> IO CULLong;
  fn llpair(p : Ptr LlPair) -> IO CInt;
  fn labs(x : CLong) -> CLong;
}

fn u1(x : CLLong) -> CLLong { llabs x }
fn u2(s : Ptr CChar) -> IO CULLong { strtoull s nullPtr (MkCInt 10) }
fn u3(p : Ptr LlPair) -> IO CInt { llpair p }
fn u4(x : CLong) -> CLong { labs x }

fn main() -> IO () { pure () }
"#,
        );
        let sig = |sym: &str| {
            p.externs
                .iter()
                .find(|e| e.symbol() == sym)
                .and_then(|e| e.c_sig.clone())
                .unwrap_or_else(|| panic!("no C signature for `{sym}`"))
        };
        let i64t = c::CType::Scalar(c::CTy::I64);
        let u64t = c::CType::Scalar(c::CTy::U64);
        let llabs = sig("llabs");
        assert_eq!(llabs.params, vec![i64t.clone()]);
        assert_eq!(llabs.ret, i64t);
        let strtoull = sig("strtoull");
        assert_eq!(strtoull.ret, u64t);
        let pair = p
            .caggs
            .iter()
            .find(|a| a.name.ends_with("LlPair"))
            .expect("the struct `LlPair`");
        assert_eq!(pair.fields, vec![i64t, u64t]);
        let uses: Vec<(&str, &str)> = p
            .c_long_uses
            .iter()
            .map(|u| (u.what.as_str(), u.ty.as_str()))
            .collect();
        assert_eq!(uses, vec![("extern `labs`", "CLong")]);
    }

    /// A program without C `long` records nothing, also with the
    /// `Storable` instances of `CLong` in its libraries.
    #[test]
    fn programs_without_c_long_record_nothing() {
        let p = lowered(
            r#"module Main;

import Foreign;

extern "C" {
  fn twice(x : CInt) -> CInt;
}

fn main() -> IO () { printInt (fromCInt (twice (MkCInt 3))) }
"#,
        );
        assert!(p.c_long_uses.is_empty(), "{:?}", p.c_long_uses);
    }
}
