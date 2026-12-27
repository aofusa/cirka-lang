//! The CirkaLang printer (08-ffi.md §6, §8): one `extern "C"` block with
//! the declarations `type`, `enum`, `const`, `struct`, `union` and the
//! functions. The syntax and meaning of the C aggregates in extern blocks
//! are those of FEAT-0250.
//!
//! It writes the legacy or the v2 syntax ([`Syntax`], FEAT-0306, ADR-160).
//! They differ only in the ends of the declarations (`;`), the blocks
//! (`where` or `{ }`), the forms of the functions (`fn f(x : A) -> R;`,
//! also `dyn_`/`wrap_`), the notes on types that CirkaLang cannot write
//! (v2 has no block comments: they go after the line) and the words that
//! cannot be names: both parse to the same declarations.

use crate::model::*;
use crate::print_hs::capitalized;
use crate::{Options, Syntax};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

/// Reserved words of CirkaLang, the contextual keywords of extern blocks
/// and the ones planned for later versions. `bindgen_reserves_every_keyword`
/// (tests/bindgen.rs) checks that it has every keyword of the lexer
/// (`Kw::ALL` of cirkalang-syntax): `deriving` and `decreasing` were
/// missing (BUG-0084).
const KEYWORDS: &[&str] = &[
    "module",
    "import",
    "data",
    "where",
    "let",
    "in",
    "case",
    "of",
    "if",
    "then",
    "else",
    "do",
    "private",
    "infix",
    "infixl",
    "infixr",
    "prim",
    "total",
    "partial",
    "covering",
    "trait",
    "impl",
    "mutual",
    "extern",
    "link",
    "type",
    "struct",
    "union",
    "enum",
    "const",
    "packed",
    "forall",
    "with",
    "rewrite",
    "requires",
    "ensures",
    "invariant",
    "trusted",
    "deriving",
    "decreasing",
];

/// The words that only the v2 syntax reserves (`Kw::from_str_v2` of
/// cirkalang-syntax, but for `extern`, `struct`, `union` and `enum`, which
/// [`KEYWORDS`] has), its contextual words `test` and `tests`, and
/// `property`, kept for property tests. The legacy output does not avoid
/// them: it keeps the names of the modules it wrote (ADR-160).
const KEYWORDS_V2: &[&str] = &[
    "fn", "match", "erased", "lin", "many", "implicit", "refined", "effect", "borrow", "borrowIO",
    "test", "tests", "property",
];

/// Names of the Prelude and `Foreign` in the name space of types and
/// constructors.
const TAKEN: &[&str] = &[
    "Int", "UInt", "Nat", "Float", "Char", "Bool", "String", "List", "Maybe", "Result", "IO",
    "IO1", "Unit", "Type", "LType", "Ptr", "OwnedPtr", "FunPtr", "CArray", "CVarArgs", "CChar",
    "CUChar", "CShort", "CUShort", "CInt", "CUInt", "CLong", "CULong", "CLLong", "CULLong",
    "CSize", "CSSize", "CFloat", "CDouble", "CBool", "Handle", "Array", "True", "False", "Nothing",
    "Just", "Ok", "Err", "Nil", "Cons", "MkUnit",
];

/// A lowercase identifier of CirkaLang (`[a-z_][A-Za-z0-9_]*`, not `_`).
fn lower_ident(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some('a'..='z' | '_'))
        && c.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && s != "_"
}

/// `s` in the characters of CirkaLang names: the others become `_`. C
/// names may have `$` (a GNU extension that clang accepts) and letters
/// outside ASCII (BUG-0084).
fn ascii_name(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// The name of a type, a constant or an enum constant for the C name `s`:
/// its [`ascii_name`] without leading `_`s and with an upper-case first
/// letter (`timespec` is `Timespec`), `C_` before a leading digit (`_1x`
/// is `C_1x`) and `Anon` when nothing is left.
fn upper_name(s: &str) -> String {
    let a = ascii_name(s);
    let t = a.trim_start_matches('_');
    if t.starts_with(|c: char| c.is_ascii_digit()) {
        format!("C_{t}")
    } else {
        capitalized(t)
    }
}

/// Whether `s` is a reserved word in the output in `syntax`: a field or
/// parameter of that name takes a `_` after it, and a function of that
/// name is skipped.
pub fn reserved_word(s: &str, syntax: Syntax) -> bool {
    KEYWORDS.contains(&s) || (syntax == Syntax::V2 && KEYWORDS_V2.contains(&s))
}

/// A field or parameter name: C names that are reserved words get a `_`
/// after them, names starting with an uppercase letter one before, and
/// characters that CirkaLang names do not have become `_` ([`ascii_name`]).
fn field_name(s: &str, syntax: Syntax) -> String {
    let a = ascii_name(s);
    if reserved_word(&a, syntax) {
        format!("{a}_")
    } else if lower_ident(&a) {
        a
    } else {
        format!("_{a}")
    }
}

/// The names of the fields of a record, in their order: [`field_name`],
/// with `_`s added where two fields would meet (BUG-0084). The fields of a
/// struct must also miss the accessors of the others (`S.set_f` and
/// `S.ptr_f`, besides `S.f`); a union only has `U.m`. A C name that can be
/// used as it is keeps it unless an earlier field took it, then each
/// renamed field takes the first free name: `type, type_` are
/// `type__, type_`, and `x, set_x` are `x, set_x_`.
fn field_names(fields: &[Field], union: bool, syntax: Syntax) -> Vec<String> {
    let names = |n: &str| {
        let mut v = vec![n.to_string()];
        if !union {
            v.extend([format!("set_{n}"), format!("ptr_{n}")]);
        }
        v
    };
    let mut taken: HashSet<String> = HashSet::new();
    let mut out: Vec<Option<String>> = vec![None; fields.len()];
    for (f, o) in fields.iter().zip(&mut out) {
        let n = field_name(&f.name, syntax);
        if n == f.name && names(&n).iter().all(|m| !taken.contains(m)) {
            taken.extend(names(&n));
            *o = Some(n);
        }
    }
    for (f, o) in fields.iter().zip(&mut out) {
        if o.is_none() {
            let mut n = field_name(&f.name, syntax);
            while names(&n).iter().any(|m| taken.contains(m)) {
                n.push('_');
            }
            taken.extend(names(&n));
            *o = Some(n);
        }
    }
    out.into_iter().flatten().collect()
}

fn prim(p: Prim) -> &'static str {
    use Prim::*;
    match p {
        Bool => "CBool",
        Float => "CFloat",
        Double => "CDouble",
        Size => "CSize",
        SSize => "CSSize",
        // Only C `long` is `CLong`: every other 8-byte integer type
        // (`long long`, `int64_t`, `intptr_t`, ...) has 64 bits on Windows
        // too, where `long` has 32 (08-ffi.md §7.5, FEAT-1049).
        Long => "CLong",
        ULong => "CULong",
        _ => match (p.size(), p.signed()) {
            (1, true) => "CChar",
            (1, false) => "CUChar",
            (2, true) => "CShort",
            (2, false) => "CUShort",
            (4, true) => "CInt",
            (4, false) => "CUInt",
            (_, true) => "CLLong",
            (_, false) => "CULLong",
        },
    }
}

/// Whether the output writes `CLLong` or `CULLong` (FEAT-1049): its first
/// lines then say which C types they stand for.
fn uses_long_long(h: &Header) -> bool {
    fn ty(t: &Ty) -> bool {
        match t {
            Ty::Prim(p) => matches!(prim(*p), "CLLong" | "CULLong"),
            Ty::Ptr(t) | Ty::FunPtr(t) | Ty::Array(t, _) => ty(t),
            Ty::Fn(s) => sig(s),
            Ty::Void | Ty::Named(_) | Ty::Unsupported(_) => false,
        }
    }
    fn sig(s: &Sig) -> bool {
        ty(&s.ret) || s.params.iter().any(ty)
    }
    h.items.iter().any(|it| match &it.def {
        Def::Record(r) => r.fields.iter().any(|f| ty(&f.ty)),
        Def::Enum(e) => ty(&Ty::Prim(e.int)),
        Def::Alias(t) => ty(t),
        Def::Const(c) => ty(&c.ty),
        Def::Function(f) => sig(&f.sig),
        Def::Opaque(_) | Def::Skipped(_) => false,
    })
}

fn paren(atom: bool, s: String) -> String {
    if atom { format!("({s})") } else { s }
}

struct Printer<'a> {
    h: &'a Header,
    syntax: Syntax,
    /// Output names of types, constants and enum constants (one name
    /// space, with the constructors `MkT` of structs, unions and enums), by
    /// key.
    names: HashMap<String, String>,
    /// The names of `dyn_T` and `wrap_T` of each function pointer type `T`
    /// (by key): with more `_`s when a C function has the name.
    helpers: HashMap<String, (String, String)>,
    /// v2: the notes on the types that CirkaLang cannot write, written
    /// since the end of the last declaration ([`Printer::end`]).
    notes: RefCell<Vec<String>>,
}

impl Printer<'_> {
    fn new(h: &Header, syntax: Syntax) -> Printer<'_> {
        let mut taken: HashSet<String> = TAKEN.iter().map(|s| s.to_string()).collect();
        let mut names = HashMap::new();
        // The first of `base`, `base_`, ... that is free, and whose
        // constructor `Mk<name>` is free too when `con` (a struct, union or
        // enum: `struct point` and `typedef int MkPoint` met, BUG-0084).
        let mut fresh = |base: String, con: bool| {
            let mut n = base;
            while taken.contains(&n) || (con && taken.contains(&format!("Mk{n}"))) {
                n.push('_');
            }
            if con {
                taken.insert(format!("Mk{n}"));
            }
            taken.insert(n.clone());
            n
        };
        // Functions keep their C names (the symbols).
        let mut values: HashSet<String> = HashSet::new();
        for it in &h.items {
            if matches!(it.def, Def::Function(_)) {
                fresh(it.name.clone(), false);
                values.insert(it.name.clone());
            }
        }
        for it in &h.items {
            match &it.def {
                Def::Function(_) | Def::Skipped(_) => {}
                d => {
                    let con = matches!(d, Def::Record(_) | Def::Enum(_));
                    names.insert(it.key.clone(), fresh(upper_name(&it.name), con));
                }
            }
            if let Def::Enum(e) = &it.def {
                for (c, _) in &e.consts {
                    names.insert(format!("{}/{c}", it.key), fresh(upper_name(c), false));
                }
            }
        }
        // `dyn_T` and `wrap_T` miss the C functions (`int dyn_Cb(int)`
        // with `typedef int (*cb)(int)`, BUG-0084) and each other.
        let mut helper = |base: String| {
            let mut n = base;
            while !values.insert(n.clone()) {
                n.push('_');
            }
            n
        };
        let mut helpers = HashMap::new();
        for it in &h.items {
            if let Def::Alias(Ty::FunPtr(_)) = &it.def {
                let t = &names[&it.key];
                let dynamic = helper(format!("dyn_{t}"));
                let wrapper = helper(format!("wrap_{t}"));
                helpers.insert(it.key.clone(), (dynamic, wrapper));
            }
        }
        Printer {
            h,
            syntax,
            names,
            helpers,
            notes: RefCell::new(Vec::new()),
        }
    }

    fn name(&self, key: &str) -> &str {
        self.names.get(key).map_or("()", String::as_str)
    }

    fn ty(&self, t: &Ty, atom: bool) -> String {
        match t {
            Ty::Void => "()".into(),
            Ty::Prim(p) => prim(*p).into(),
            Ty::Ptr(t) => paren(atom, format!("Ptr {}", self.ty(t, true))),
            Ty::FunPtr(t) => paren(atom, format!("FunPtr {}", self.ty(t, true))),
            // CirkaLang writes `...` only in the declaration of a variadic
            // function: a pointer to one is a code pointer `FunPtr ()`, of
            // the same ABI (BUG-0084).
            Ty::Fn(s) if s.variadic => self.unsupported("a variadic function type"),
            Ty::Fn(s) => paren(atom, self.sig(s, &[], false)),
            Ty::Array(e, n) => paren(atom, format!("CArray {n} {}", self.ty(e, true))),
            Ty::Named(k) => self.name(k).to_string(),
            Ty::Unsupported(s) => self.unsupported(s),
        }
    }

    /// `()` for a type that CirkaLang cannot write, with the reason: in a
    /// block comment in the legacy syntax, and in a note that
    /// [`Printer::end`] writes after the declaration in the v2 syntax.
    fn unsupported(&self, why: &str) -> String {
        match self.syntax {
            Syntax::Legacy => format!("() {{- {why} -}}"),
            Syntax::V2 => {
                let why = why.replace(['\n', '\r'], " ");
                let mut notes = self.notes.borrow_mut();
                if !notes.contains(&why) {
                    notes.push(why);
                }
                "()".into()
            }
        }
    }

    /// The result type of a function: `IO R` (`R` alone when `pure`).
    fn result(&self, ret: &Ty, pure: bool) -> String {
        if pure {
            self.ty(ret, false)
        } else {
            format!("IO {}", self.ty(ret, true))
        }
    }

    /// `(name : A) -> B -> ... -> IO R` (`R` alone when `pure`), the type of
    /// a legacy declaration, and a function type in both syntaxes (without
    /// `names`).
    fn sig(&self, s: &Sig, names: &[Option<String>], pure: bool) -> String {
        let mut out = String::new();
        for (i, p) in s.params.iter().enumerate() {
            match names.get(i).and_then(Option::as_ref) {
                Some(n) => write!(
                    out,
                    "({} : {}) -> ",
                    field_name(n, self.syntax),
                    self.ty(p, false)
                ),
                None => write!(out, "{} -> ", self.ty(p, false)),
            }
            .ok();
        }
        if s.variadic {
            out += "... -> ";
        }
        out += &self.result(&s.ret, pure);
        out
    }

    /// v2: `fn name(x : A, B, ...) -> IO R` (`R` alone when `pure`).
    fn fn_decl(&self, name: &str, s: &Sig, names: &[Option<String>], pure: bool) -> String {
        let mut params: Vec<String> = s
            .params
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let t = self.ty(p, false);
                match names.get(i).and_then(Option::as_ref) {
                    Some(n) => format!("{} : {t}", field_name(n, self.syntax)),
                    None => t,
                }
            })
            .collect();
        if s.variadic {
            params.push("...".into());
        }
        format!(
            "fn {name}({}) -> {}",
            params.join(", "),
            self.result(&s.ret, pure)
        )
    }

    /// Ends a declaration and its line. The v2 syntax writes `;`, then
    /// after `--` the `comment` and the notes on the types written since
    /// the last end (it has no comments inside a line); the legacy syntax
    /// writes the `comment` (its notes are block comments in the types).
    fn end(&self, o: &mut String, comment: Option<String>) {
        let notes = std::mem::take(&mut *self.notes.borrow_mut());
        match self.syntax {
            Syntax::Legacy => {
                if let Some(c) = comment {
                    write!(o, "  -- {c}").ok();
                }
            }
            Syntax::V2 => {
                o.push(';');
                let notes =
                    (!notes.is_empty()).then(|| format!("unsupported: {}", notes.join(", ")));
                let parts: Vec<String> = comment.into_iter().chain(notes).collect();
                if !parts.is_empty() {
                    write!(o, " -- {}", parts.join("; ")).ok();
                }
            }
        }
        o.push('\n');
    }

    /// Opens the block of a `struct`, `union` or `enum` after its head.
    fn open(&self, o: &mut String) {
        o.push_str(match self.syntax {
            Syntax::Legacy => " where\n",
            Syntax::V2 => " {\n",
        });
    }

    /// Closes the block of a `struct`, `union` or `enum` (v2 only).
    fn close(&self, o: &mut String) {
        if self.syntax == Syntax::V2 {
            o.push_str("  }\n");
        }
    }

    /// Why a C value of type `t` cannot cross the boundary.
    fn opaque_by_value(&self, t: &Ty) -> bool {
        match self.h.resolve(t) {
            Ty::Named(k) => matches!(self.h.get(k).map(|i| &i.def), Some(Def::Opaque(_))),
            _ => false,
        }
    }

    fn literal(&self, t: &Ty, v: &Value) -> String {
        match v {
            Value::Int(i) => i.to_string(),
            Value::Float(f) if self.h.prim(t) == Some(Prim::Float) => format!("{:?}", *f as f32),
            Value::Float(f) => format!("{f:?}"),
            Value::Str(s) => string(s),
        }
    }

    fn item(&self, o: &mut String, it: &Item, opts: &Options) {
        match &it.def {
            Def::Opaque(why) => {
                if let Some(w) = why {
                    writeln!(o, "  -- {}: opaque, {w}", it.name).ok();
                }
                write!(o, "  type {}", self.name(&it.key)).ok();
                self.end(o, None);
            }
            Def::Record(r) => {
                let kw = if r.union { "union" } else { "struct" };
                let packed = if r.packed { "packed " } else { "" };
                for n in &r.notes {
                    writeln!(o, "  -- {}: {n}", it.name).ok();
                }
                write!(o, "  {packed}{kw} {}", self.name(&it.key)).ok();
                self.open(o);
                let names = field_names(&r.fields, r.union, self.syntax);
                for (f, name) in r.fields.iter().zip(names) {
                    write!(o, "    {name} : {}", self.ty(&f.ty, false)).ok();
                    let bits = (!f.bits.is_empty()).then(|| {
                        let bits: Vec<String> = f
                            .bits
                            .iter()
                            .map(|b| {
                                format!("{}: bits {}..{}", b.name, b.offset, b.offset + b.width)
                            })
                            .collect();
                        bits.join(", ")
                    });
                    self.end(o, bits);
                }
                self.close(o);
            }
            Def::Enum(e) => {
                write!(o, "  enum {} : {}", self.name(&it.key), prim(e.int)).ok();
                self.open(o);
                for (c, v) in &e.consts {
                    write!(o, "    {} = {v}", self.name(&format!("{}/{c}", it.key))).ok();
                    self.end(o, None);
                }
                self.close(o);
            }
            Def::Alias(t) => {
                let name = self.name(&it.key);
                write!(o, "  type {name} = {}", self.ty(t, false)).ok();
                self.end(o, None);
                // Calling a function pointer of this type, and making one
                // from a CirkaLang function (spec-v0.0.6.md §1.5).
                if let Ty::FunPtr(f) = t
                    && let Some(s) = self.h.sig(f)
                    && !s.variadic
                    && s.unsupported().is_none()
                    && !s
                        .params
                        .iter()
                        .chain([&s.ret])
                        .any(|t| self.opaque_by_value(t))
                    && let Some((dynamic, wrapper)) = self.helpers.get(&it.key)
                {
                    match self.syntax {
                        Syntax::Legacy => {
                            let sig = self.sig(s, &[], false);
                            write!(o, "\n  \"dynamic\" {dynamic} : {name} -> {sig}").ok();
                            self.end(o, None);
                            write!(o, "\n  \"wrapper\" {wrapper} : ({sig}) -> IO {name}").ok();
                        }
                        Syntax::V2 => {
                            let dynamic_sig = Sig {
                                params: [Ty::Named(it.key.clone())]
                                    .into_iter()
                                    .chain(s.params.iter().cloned())
                                    .collect(),
                                ret: s.ret.clone(),
                                variadic: false,
                            };
                            let decl = self.fn_decl(dynamic, &dynamic_sig, &[], false);
                            write!(o, "\n  {decl} = \"dynamic\"").ok();
                            self.end(o, None);
                            let sig = self.sig(s, &[], false);
                            write!(o, "\n  fn {wrapper}({sig}) -> IO {name} = \"wrapper\"").ok();
                        }
                    }
                    self.end(o, None);
                }
            }
            Def::Const(c) => {
                let ty = match c.value {
                    Value::Str(_) => "String".to_string(),
                    _ => self.ty(&c.ty, false),
                };
                write!(
                    o,
                    "  const {} : {ty} = {}",
                    self.name(&it.key),
                    self.literal(&c.ty, &c.value)
                )
                .ok();
                self.end(o, None);
            }
            Def::Function(f) => {
                let s = &f.sig;
                if !lower_ident(&it.name) || reserved_word(&it.name, self.syntax) {
                    writeln!(o, "  -- skipped {}: not a CirkaLang value name", it.name).ok();
                } else if s
                    .params
                    .iter()
                    .chain([&s.ret])
                    .any(|t| self.opaque_by_value(t))
                {
                    writeln!(
                        o,
                        "  -- skipped {}: passes an opaque type by value",
                        it.name
                    )
                    .ok();
                } else {
                    let pure = s.ret != Ty::Void
                        && opts.pure.as_ref().is_some_and(|p| p.matches(&it.name));
                    match self.syntax {
                        Syntax::Legacy => {
                            write!(o, "  {} : {}", it.name, self.sig(s, &f.names, pure)).ok()
                        }
                        Syntax::V2 => {
                            write!(o, "  {}", self.fn_decl(&it.name, s, &f.names, pure)).ok()
                        }
                    };
                    self.end(o, None);
                }
            }
            Def::Skipped(why) => {
                writeln!(o, "  -- skipped {}: {why}", it.name).ok();
            }
        }
    }
}

/// A CirkaLang string literal.
fn string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\0' => out.push_str("\\0"),
            ' '..='~' => out.push(c),
            _ => {
                write!(out, "\\u{{{:x}}}", c as u32).ok();
            }
        }
    }
    out.push('"');
    out
}

/// The module for the declarations of `h`, in the syntax `opts.syntax`.
pub fn print(h: &Header, opts: &Options, source: &str) -> String {
    let p = Printer::new(h, opts.syntax);
    let semi = match opts.syntax {
        Syntax::Legacy => "",
        Syntax::V2 => ";",
    };
    let mut o = String::new();
    writeln!(o, "-- Generated by `cirka bindgen` from {source}.").ok();
    writeln!(
        o,
        "-- Pointers are raw `Ptr`s: wrap the functions in safe types."
    )
    .ok();
    if uses_long_long(h) {
        writeln!(
            o,
            "-- 64-bit integers are `CLLong` and `CULLong`, C `long` is `CLong` (08-ffi.md §7.5)."
        )
        .ok();
    }
    if let Some(m) = &opts.module {
        writeln!(o, "module {m}{semi}").ok();
    }
    writeln!(o, "\nimport Foreign{semi}\n").ok();
    o.push_str("extern \"C\"");
    for l in &opts.links {
        write!(o, " link {}", string(l)).ok();
    }
    p.open(&mut o);
    for (i, it) in h.items.iter().enumerate() {
        if i > 0 {
            o.push('\n');
        }
        p.item(&mut o, it, opts);
    }
    if opts.syntax == Syntax::V2 {
        o.push_str("}\n");
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_types() {
        use Syntax::*;
        assert_eq!(field_name("type", Legacy), "type_");
        assert_eq!(field_name("deriving", Legacy), "deriving_");
        assert_eq!(field_name("decreasing", Legacy), "decreasing_");
        assert_eq!(field_name("X", Legacy), "_X");
        assert_eq!(field_name("sType", Legacy), "sType");
        // The v2 syntax reserves more words; the legacy output keeps them.
        assert_eq!(field_name("match", Legacy), "match");
        assert_eq!(field_name("match", V2), "match_");
        assert_eq!(field_name("borrowIO", V2), "borrowIO_");
        assert_eq!(field_name("test", V2), "test_");
        assert_eq!(field_name("property", V2), "property_");
        assert_eq!(field_name("type", V2), "type_");
        assert_eq!(field_name("deriving", V2), "deriving_");
        assert_eq!(field_name("as", V2), "as");
        assert_eq!(field_name("X", V2), "_X");
        assert_eq!(prim(Prim::U32), "CUInt");
        assert_eq!(prim(Prim::LongLong), "CLLong");
        assert_eq!(prim(Prim::I8), "CChar");
        assert_eq!(string("a\u{3042}\n"), "\"a\\u{3042}\\n\"");
    }

    /// Only C `long` and `unsigned long` are `CLong` and `CULong`; every
    /// other 8-byte integer type is `CLLong` or `CULLong`, `size_t` and
    /// `ssize_t` stay `CSize` and `CSSize` (FEAT-1049). The note on them
    /// is in the output's first lines when a parameter or a field uses
    /// one, and not otherwise.
    #[test]
    fn long_long_types() {
        use Prim::*;
        for (p, want) in [
            (Long, "CLong"),
            (ULong, "CULong"),
            (LongLong, "CLLong"),
            (ULongLong, "CULLong"),
            (I64, "CLLong"),
            (U64, "CULLong"),
            (IntPtr, "CLLong"),
            (UIntPtr, "CULLong"),
            (PtrDiff, "CLLong"),
            (IntMax, "CLLong"),
            (UIntMax, "CULLong"),
            (Size, "CSize"),
            (SSize, "CSSize"),
            (WChar, "CInt"),
        ] {
            assert_eq!(prim(p), want, "{p:?}");
        }
        let note = "-- 64-bit integers are `CLLong` and `CULLong`";
        let longs = Header::new(vec![item(
            "f",
            function(&[Some("x")], vec![Ty::Prim(Long)], Ty::Prim(ULong), false),
        )]);
        let out = print(&longs, &Options::default(), "t.h");
        assert!(out.contains("f : (x : CLong) -> IO CULong"), "{out}");
        assert!(!out.contains(note), "{out}");
        let param = Header::new(vec![item(
            "g",
            function(&[Some("x")], vec![Ty::Prim(I64)], Ty::Void, false),
        )]);
        let out = print(&param, &Options::default(), "t.h");
        assert!(out.contains("g : (x : CLLong) -> IO ()"), "{out}");
        assert!(
            out.lines().nth(2).is_some_and(|l| l.starts_with(note)),
            "{out}"
        );
        let field = Header::new(vec![item(
            "rec",
            record(false, false, vec![field("n", Ty::Prim(U64), &[])], &[]),
        )]);
        let out = print(&field, &Options::default(), "t.h");
        assert!(out.contains("    n : CULLong"), "{out}");
        assert!(out.contains(note), "{out}");
    }

    fn fields(names: &[&str]) -> Vec<Field> {
        names
            .iter()
            .map(|n| Field {
                name: n.to_string(),
                ty: Ty::Prim(Prim::Int),
                offset: 0,
                bits: Vec::new(),
            })
            .collect()
    }

    fn item(name: &str, def: Def) -> Item {
        Item {
            key: name.into(),
            name: name.into(),
            file: String::new(),
            line: 0,
            def,
        }
    }

    fn int() -> Ty {
        Ty::Prim(Prim::Int)
    }

    /// `int (*)(int, ...)`.
    fn variadic_ptr() -> Ty {
        Ty::FunPtr(Box::new(Ty::Fn(Box::new(Sig {
            params: vec![int()],
            ret: int(),
            variadic: true,
        }))))
    }

    /// No two fields of a record meet, nor a field the accessors of
    /// another (BUG-0084).
    #[test]
    fn field_names_are_unique() {
        let names = |ns: &[&str], union: bool| field_names(&fields(ns), union, Syntax::Legacy);
        assert_eq!(names(&["type", "type_"], false), ["type__", "type_"]);
        assert_eq!(names(&["x", "set_x"], false), ["x", "set_x_"]);
        assert_eq!(names(&["set_x", "x"], false), ["set_x", "x_"]);
        assert_eq!(names(&["ptr_a", "a"], false), ["ptr_a", "a_"]);
        assert_eq!(
            names(&["a", "bitfield0", "bitfield0"], false),
            ["a", "bitfield0", "bitfield0_"]
        );
        // A union has no `set_`/`ptr_` accessors.
        assert_eq!(names(&["x", "set_x"], true), ["x", "set_x"]);
        assert_eq!(names(&["type", "type_"], true), ["type__", "type_"]);
        assert_eq!(
            names(&["sType", "pNext", "Upper", "deriving"], false),
            ["sType", "pNext", "_Upper", "deriving_"]
        );
        assert_eq!(names(&["match", "match_"], false), ["match", "match_"]);
        let v2 = |ns: &[&str]| field_names(&fields(ns), false, Syntax::V2);
        assert_eq!(v2(&["match", "match_"]), ["match__", "match_"]);
        assert_eq!(v2(&["fn", "set_fn_"]), ["fn__", "set_fn_"]);
    }

    /// A variadic function type inside a type is a code pointer `FunPtr ()`
    /// with a note; a variadic function keeps its `...` (BUG-0084).
    #[test]
    fn variadic_function_types_are_code_pointers() {
        let h = Header::new(vec![
            item("vfn", Def::Alias(variadic_ptr())),
            item(
                "call_raw",
                Def::Function(Function {
                    names: vec![Some("f".into()), Some("x".into())],
                    sig: Sig {
                        params: vec![variadic_ptr(), int()],
                        ret: int(),
                        variadic: false,
                    },
                }),
            ),
            item(
                "log_message",
                Def::Function(Function {
                    names: vec![Some("format".into())],
                    sig: Sig {
                        params: vec![Ty::Ptr(Box::new(Ty::Prim(Prim::Char)))],
                        ret: int(),
                        variadic: true,
                    },
                }),
            ),
        ]);
        let text = print(&h, &Options::default(), "v.h");
        for line in [
            "  type Vfn = FunPtr () {- a variadic function type -}\n\n",
            "  call_raw : (f : FunPtr () {- a variadic function type -}) -> (x : CInt) -> IO CInt\n",
            "  log_message : (format : Ptr CChar) -> ... -> IO CInt\n",
        ] {
            assert!(text.contains(line), "{line}in\n{text}");
        }
        // No `dyn_`/`wrap_` for a variadic function pointer.
        assert!(!text.contains("dyn_"), "{text}");
    }

    fn ptr(t: Ty) -> Ty {
        Ty::Ptr(Box::new(t))
    }

    fn char() -> Ty {
        Ty::Prim(Prim::Char)
    }

    fn function(names: &[Option<&str>], params: Vec<Ty>, ret: Ty, variadic: bool) -> Def {
        Def::Function(Function {
            names: names.iter().map(|n| n.map(String::from)).collect(),
            sig: Sig {
                params,
                ret,
                variadic,
            },
        })
    }

    fn record(union: bool, packed: bool, fields: Vec<Field>, notes: &[&str]) -> Def {
        Def::Record(Record {
            union,
            packed,
            size: 8,
            align: 4,
            fields,
            notes: notes.iter().map(|n| n.to_string()).collect(),
        })
    }

    fn field(name: &str, ty: Ty, bits: &[(&str, u32, u32)]) -> Field {
        Field {
            name: name.into(),
            ty,
            offset: 0,
            bits: bits
                .iter()
                .map(|&(name, offset, width)| BitField {
                    name: name.into(),
                    offset,
                    width,
                })
                .collect(),
        }
    }

    /// One declaration of each kind (08-ffi.md §6), and the options
    /// `--module=Sys.Lib --link=m --link=pthread --pure=scale`. `handle`
    /// meets `Handle` of the Prelude.
    fn every_kind() -> (Header, Options) {
        let callback = Sig {
            params: vec![int(), ptr(char())],
            ret: Ty::Void,
            variadic: false,
        };
        let nothing = Sig {
            params: vec![],
            ret: Ty::Void,
            variadic: false,
        };
        let h = Header::new(vec![
            item("W", Def::Opaque(Some("an `alignas` field".into()))),
            item("handle", Def::Opaque(None)),
            item(
                "rect",
                record(
                    false,
                    false,
                    vec![
                        field("min", int(), &[]),
                        field(
                            "bitfield0",
                            Ty::Prim(Prim::U32),
                            &[("tag", 0, 24), ("flags", 24, 8)],
                        ),
                    ],
                    &["omits the flexible array member `name`"],
                ),
            ),
            item(
                "packed_s",
                record(
                    false,
                    true,
                    vec![field("a", char(), &[]), field("match", int(), &[])],
                    &[],
                ),
            ),
            item(
                "number",
                record(
                    true,
                    false,
                    vec![
                        field("i", int(), &[]),
                        field("f", Ty::Prim(Prim::Float), &[]),
                    ],
                    &[],
                ),
            ),
            item(
                "sign",
                Def::Enum(Enum {
                    int: Prim::Int,
                    consts: vec![("MINUS".into(), -1), ("PLUS".into(), 1)],
                }),
            ),
            item(
                "GREETING",
                Def::Const(Const {
                    ty: ptr(char()),
                    value: Value::Str("h\u{e9}\n".into()),
                }),
            ),
            item(
                "LIMIT",
                Def::Const(Const {
                    ty: Ty::Prim(Prim::UInt),
                    value: Value::Int(3),
                }),
            ),
            item(
                "callback",
                Def::Alias(Ty::FunPtr(Box::new(Ty::Fn(Box::new(callback))))),
            ),
            item(
                "void_fn",
                Def::Alias(Ty::FunPtr(Box::new(Ty::Fn(Box::new(nothing))))),
            ),
            item(
                "scale",
                function(
                    &[Some("x"), Some("by")],
                    vec![Ty::Prim(Prim::Double), Ty::Prim(Prim::Float)],
                    Ty::Prim(Prim::Double),
                    false,
                ),
            ),
            item(
                "frexp",
                function(
                    &[None, None],
                    vec![Ty::Prim(Prim::Double), ptr(int())],
                    Ty::Prim(Prim::Double),
                    false,
                ),
            ),
            item(
                "mixed",
                function(&[Some("a"), None], vec![int(), int()], int(), false),
            ),
            item("version", function(&[], vec![], ptr(char()), false)),
            item(
                "log_message",
                function(&[Some("format")], vec![ptr(char())], int(), true),
            ),
            item(
                "ok_fn",
                function(
                    &[Some("effect"), Some("type")],
                    vec![int(), int()],
                    int(),
                    false,
                ),
            ),
            item("match", function(&[Some("x")], vec![int()], int(), false)),
            item("data", function(&[], vec![], Ty::Void, false)),
            item("Upper", function(&[], vec![], Ty::Void, false)),
            item("precise", Def::Skipped("uses `long double`".into())),
        ]);
        let opts = Options {
            module: Some("Sys.Lib".into()),
            links: vec!["m".into(), "pthread".into()],
            pure: Some(Globs::parse("scale")),
            ..Default::default()
        };
        (h, opts)
    }

    /// The legacy output of [`every_kind`], as before the v2 syntax.
    #[test]
    fn legacy_items() {
        let (h, opts) = every_kind();
        let expected = r#"-- Generated by `cirka bindgen` from t.h.
-- Pointers are raw `Ptr`s: wrap the functions in safe types.
module Sys.Lib

import Foreign

extern "C" link "m" link "pthread" where
  -- W: opaque, an `alignas` field
  type W

  type Handle_

  -- rect: omits the flexible array member `name`
  struct Rect where
    min : CInt
    bitfield0 : CUInt  -- tag: bits 0..24, flags: bits 24..32

  packed struct Packed_s where
    a : CChar
    match : CInt

  union Number where
    i : CInt
    f : CFloat

  enum Sign : CInt where
    MINUS = -1
    PLUS = 1

  const GREETING : String = "h\u{e9}\n"

  const LIMIT : CUInt = 3

  type Callback = FunPtr (CInt -> Ptr CChar -> IO ())

  "dynamic" dyn_Callback : Callback -> CInt -> Ptr CChar -> IO ()

  "wrapper" wrap_Callback : (CInt -> Ptr CChar -> IO ()) -> IO Callback

  type Void_fn = FunPtr (IO ())

  "dynamic" dyn_Void_fn : Void_fn -> IO ()

  "wrapper" wrap_Void_fn : (IO ()) -> IO Void_fn

  scale : (x : CDouble) -> (by : CFloat) -> CDouble

  frexp : CDouble -> Ptr CInt -> IO CDouble

  mixed : (a : CInt) -> CInt -> IO CInt

  version : IO (Ptr CChar)

  log_message : (format : Ptr CChar) -> ... -> IO CInt

  ok_fn : (effect : CInt) -> (type_ : CInt) -> IO CInt

  match : (x : CInt) -> IO CInt

  -- skipped data: not a CirkaLang value name

  -- skipped Upper: not a CirkaLang value name

  -- skipped precise: uses `long double`
"#;
        let text = print(&h, &opts, "t.h");
        assert_eq!(text, expected, "\n{text}");
    }

    /// The v2 output of [`every_kind`] (FEAT-0306): the same declarations
    /// with `;` and blocks `{ }`, the functions `fn f(x : A) -> R`, and the
    /// v2-only words avoided.
    #[test]
    fn v2_items() {
        let (h, opts) = every_kind();
        let opts = Options {
            syntax: Syntax::V2,
            ..opts
        };
        let expected = r#"-- Generated by `cirka bindgen` from t.h.
-- Pointers are raw `Ptr`s: wrap the functions in safe types.
module Sys.Lib;

import Foreign;

extern "C" link "m" link "pthread" {
  -- W: opaque, an `alignas` field
  type W;

  type Handle_;

  -- rect: omits the flexible array member `name`
  struct Rect {
    min : CInt;
    bitfield0 : CUInt; -- tag: bits 0..24, flags: bits 24..32
  }

  packed struct Packed_s {
    a : CChar;
    match_ : CInt;
  }

  union Number {
    i : CInt;
    f : CFloat;
  }

  enum Sign : CInt {
    MINUS = -1;
    PLUS = 1;
  }

  const GREETING : String = "h\u{e9}\n";

  const LIMIT : CUInt = 3;

  type Callback = FunPtr (CInt -> Ptr CChar -> IO ());

  fn dyn_Callback(Callback, CInt, Ptr CChar) -> IO () = "dynamic";

  fn wrap_Callback(CInt -> Ptr CChar -> IO ()) -> IO Callback = "wrapper";

  type Void_fn = FunPtr (IO ());

  fn dyn_Void_fn(Void_fn) -> IO () = "dynamic";

  fn wrap_Void_fn(IO ()) -> IO Void_fn = "wrapper";

  fn scale(x : CDouble, by : CFloat) -> CDouble;

  fn frexp(CDouble, Ptr CInt) -> IO CDouble;

  fn mixed(a : CInt, CInt) -> IO CInt;

  fn version() -> IO (Ptr CChar);

  fn log_message(format : Ptr CChar, ...) -> IO CInt;

  fn ok_fn(effect_ : CInt, type_ : CInt) -> IO CInt;

  -- skipped match: not a CirkaLang value name

  -- skipped data: not a CirkaLang value name

  -- skipped Upper: not a CirkaLang value name

  -- skipped precise: uses `long double`
}
"#;
        let text = print(&h, &opts, "t.h");
        assert_eq!(text, expected, "\n{text}");
    }

    /// The v2 syntax has no block comments: a type that CirkaLang cannot
    /// write is `()`, and why is in a note after the declaration, once per
    /// reason, after the bit-fields of a unit (FEAT-0306).
    #[test]
    fn unsupported_types_are_line_comments() {
        let va_list = || Ty::Unsupported("`va_list`".into());
        let h = Header::new(vec![
            item("vfn", Def::Alias(variadic_ptr())),
            item(
                "unit",
                record(
                    false,
                    false,
                    vec![
                        field("bitfield0", va_list(), &[("tag", 0, 8)]),
                        field("log", variadic_ptr(), &[]),
                    ],
                    &[],
                ),
            ),
            item(
                "call2",
                function(
                    &[Some("f"), Some("ap"), Some("g")],
                    vec![variadic_ptr(), va_list(), variadic_ptr()],
                    int(),
                    false,
                ),
            ),
            item("plain", function(&[Some("x")], vec![int()], int(), false)),
        ]);
        let print_in = |syntax| {
            let opts = Options {
                syntax,
                ..Default::default()
            };
            print(&h, &opts, "u.h")
        };
        let v2 = print_in(Syntax::V2);
        for line in [
            "  type Vfn = FunPtr (); -- unsupported: a variadic function type\n",
            "    bitfield0 : (); -- tag: bits 0..8; unsupported: `va_list`\n",
            "    log : FunPtr (); -- unsupported: a variadic function type\n",
            "  fn call2(f : FunPtr (), ap : (), g : FunPtr ()) -> IO CInt; -- unsupported: a \
             variadic function type, `va_list`\n",
            // The notes of a line do not reach the next one.
            "  fn plain(x : CInt) -> IO CInt;\n",
        ] {
            assert!(v2.contains(line), "{line}in\n{v2}");
        }
        assert!(!v2.contains("{-") && !v2.contains("-}"), "{v2}");
        let legacy = print_in(Syntax::Legacy);
        for line in [
            "  type Vfn = FunPtr () {- a variadic function type -}\n",
            "    bitfield0 : () {- `va_list` -}  -- tag: bits 0..8\n",
            "  call2 : (f : FunPtr () {- a variadic function type -}) -> (ap : () {- `va_list` -}) \
             -> (g : FunPtr () {- a variadic function type -}) -> IO CInt\n",
        ] {
            assert!(legacy.contains(line), "{line}in\n{legacy}");
        }
    }

    /// C names with characters that CirkaLang names do not have (`$`,
    /// letters outside ASCII) or with a digit after their leading `_`s are
    /// written with names that it has; such functions are skipped
    /// (BUG-0084).
    #[test]
    fn names_outside_cirkalang() {
        assert!(lower_ident("_6f") && lower_ident("sType") && lower_ident("x1"));
        for s in ["a$b", "caf\u{e9}", "_", "Upper", "1x", ""] {
            assert!(!lower_ident(s), "{s}");
        }
        for syntax in [Syntax::Legacy, Syntax::V2] {
            assert_eq!(field_name("f$g", syntax), "f_g");
            assert_eq!(field_name("\u{e9}t\u{e9}", syntax), "_t_");
            assert_eq!(field_name("\u{e9}", syntax), "__");
            assert_eq!(field_name("$", syntax), "__");
            assert_eq!(field_name("X$", syntax), "_X_");
        }
        for (c, name) in [
            ("timespec", "Timespec"),
            ("_foo", "Foo"),
            ("t$u", "T_u"),
            ("E$A", "E_A"),
            ("caf\u{e9}", "Caf_"),
            ("gr\u{f6}\u{df}e", "Gr__e"),
            ("_1abc", "C_1abc"),
            ("$1", "C_1"),
            ("_", "Anon"),
            ("\u{e9}", "Anon"),
        ] {
            assert_eq!(upper_name(c), name, "{c}");
        }
        let h = Header::new(vec![
            item("a$b", function(&[Some("x$y")], vec![int()], int(), false)),
            item(
                "caf\u{e9}",
                function(&[Some("\u{e9}t\u{e9}")], vec![int()], int(), false),
            ),
            item("_6f", function(&[Some("x$y")], vec![int()], int(), false)),
            item(
                "t$u",
                record(
                    false,
                    false,
                    vec![field("f$g", int(), &[]), field("f_g", int(), &[])],
                    &[],
                ),
            ),
            item(
                "e$num",
                Def::Enum(Enum {
                    int: Prim::UInt,
                    consts: vec![("E$A".into(), 1), ("_3c".into(), 2)],
                }),
            ),
            item(
                "K$1",
                Def::Const(Const {
                    ty: int(),
                    value: Value::Int(3),
                }),
            ),
            item("_1abc", Def::Alias(int())),
        ]);
        let print_in = |syntax| {
            let opts = Options {
                syntax,
                ..Default::default()
            };
            print(&h, &opts, "n.h")
        };
        let v2 = print_in(Syntax::V2);
        for line in [
            "  -- skipped a$b: not a CirkaLang value name\n",
            "  -- skipped caf\u{e9}: not a CirkaLang value name\n",
            "  fn _6f(x_y : CInt) -> IO CInt;\n",
            "  struct T_u {\n    f_g_ : CInt;\n    f_g : CInt;\n  }\n",
            "  enum E_num : CUInt {\n    E_A = 1;\n    C_3c = 2;\n  }\n",
            "  const K_1 : CInt = 3;\n",
            "  type C_1abc = CInt;\n",
        ] {
            assert!(v2.contains(line), "{line}in\n{v2}");
        }
        let legacy = print_in(Syntax::Legacy);
        for line in [
            "  -- skipped a$b: not a CirkaLang value name\n",
            "  _6f : (x_y : CInt) -> IO CInt\n",
            "  struct T_u where\n    f_g_ : CInt\n    f_g : CInt\n",
            "  const K_1 : CInt = 3\n",
        ] {
            assert!(legacy.contains(line), "{line}in\n{legacy}");
        }
    }

    /// The names that the printer makes, the constructor `MkT` of a struct,
    /// union or enum `T` and the functions `dyn_T` and `wrap_T` of a function
    /// pointer type, miss the names of the C declarations: a C function
    /// keeps its name, and a type, constant or enum constant the first that
    /// is free (BUG-0084).
    #[test]
    fn made_names_miss_the_c_names() {
        let cb = Ty::FunPtr(Box::new(Ty::Fn(Box::new(Sig {
            params: vec![int()],
            ret: int(),
            variadic: false,
        }))));
        let three = || {
            Def::Const(Const {
                ty: int(),
                value: Value::Int(3),
            })
        };
        let h = Header::new(vec![
            // A name taken before a struct moves the struct, one taken
            // after it moves.
            item("MkPoint", Def::Alias(int())),
            item(
                "point",
                record(false, false, vec![field("x", int(), &[])], &[]),
            ),
            item(
                "size",
                record(true, false, vec![field("w", int(), &[])], &[]),
            ),
            item("MkSize", three()),
            item(
                "color",
                Def::Enum(Enum {
                    int: Prim::Int,
                    consts: vec![("MkColor".into(), 1)],
                }),
            ),
            item("cb", Def::Alias(cb)),
            item("dyn_Cb", function(&[Some("x")], vec![int()], int(), false)),
            item("wrap_Cb", function(&[Some("x")], vec![int()], int(), false)),
            item("dyn_Cb_", function(&[Some("x")], vec![int()], int(), false)),
        ]);
        let print_in = |syntax| {
            let opts = Options {
                syntax,
                ..Default::default()
            };
            print(&h, &opts, "m.h")
        };
        let v2 = print_in(Syntax::V2);
        for line in [
            "  type MkPoint = CInt;\n",
            "  struct Point_ {\n",
            "  union Size {\n",
            "  const MkSize_ : CInt = 3;\n",
            "  enum Color : CInt {\n    MkColor_ = 1;\n",
            "  fn dyn_Cb__(Cb, CInt) -> IO CInt = \"dynamic\";\n",
            "  fn wrap_Cb_(CInt -> IO CInt) -> IO Cb = \"wrapper\";\n",
            "  fn dyn_Cb(x : CInt) -> IO CInt;\n",
            "  fn wrap_Cb(x : CInt) -> IO CInt;\n",
            "  fn dyn_Cb_(x : CInt) -> IO CInt;\n",
        ] {
            assert!(v2.contains(line), "{line}in\n{v2}");
        }
        let legacy = print_in(Syntax::Legacy);
        for line in [
            "  struct Point_ where\n",
            "  \"dynamic\" dyn_Cb__ : Cb -> CInt -> IO CInt\n",
            "  \"wrapper\" wrap_Cb_ : (CInt -> IO CInt) -> IO Cb\n",
            "  dyn_Cb : (x : CInt) -> IO CInt\n",
        ] {
            assert!(legacy.contains(line), "{line}in\n{legacy}");
        }
    }

    /// A header without declarations is an empty block in either syntax.
    #[test]
    fn empty_block() {
        let opts = Options {
            syntax: Syntax::V2,
            ..Default::default()
        };
        let text = print(&Header::new(Vec::new()), &opts, "e.h");
        assert!(
            text.ends_with("import Foreign;\n\nextern \"C\" {\n}\n"),
            "{text}"
        );
        let text = print(&Header::new(Vec::new()), &Options::default(), "e.h");
        assert!(
            text.ends_with("import Foreign\n\nextern \"C\" where\n"),
            "{text}"
        );
    }
}
