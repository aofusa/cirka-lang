//! The C header of the functions that a program exports (`cirka build
//! --emit-header`, spec-v0.1.1.md §3, 08-ffi.md §10.3, FEAT-0313): the
//! structs and unions of their signatures with layout checks, the
//! function pointer types, and one prototype per export, in the C types
//! that the CirkaLang types name (`CInt` is `int`, `Int` is `int64_t`).
//!
//! The text depends only on the program's declarations, not on their
//! order: the structs and unions come in the order of their names (a
//! struct after those it holds by value), the prototypes in the order of
//! their symbols.

use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

/// The keywords of C11 and C++20, the lower-case macros of the headers the
/// header includes, and the standard type names it relies on: not used as
/// names in the header.
const RESERVED_NAMES: &[&str] = &[
    "alignas",
    "alignof",
    "and",
    "and_eq",
    "asm",
    "auto",
    "bitand",
    "bitor",
    "bool",
    "break",
    "case",
    "catch",
    "char",
    "char16_t",
    "char32_t",
    "char8_t",
    "class",
    "co_await",
    "co_return",
    "co_yield",
    "compl",
    "concept",
    "const",
    "const_cast",
    "consteval",
    "constexpr",
    "constinit",
    "continue",
    "decltype",
    "default",
    "delete",
    "do",
    "double",
    "dynamic_cast",
    "else",
    "enum",
    "explicit",
    "export",
    "extern",
    "false",
    "float",
    "for",
    "friend",
    "goto",
    "if",
    "inline",
    "int",
    "int16_t",
    "int32_t",
    "int64_t",
    "int8_t",
    "intptr_t",
    "long",
    "mutable",
    "namespace",
    "new",
    "noexcept",
    "not",
    "not_eq",
    "nullptr",
    "offsetof",
    "operator",
    "or",
    "or_eq",
    "private",
    "protected",
    "ptrdiff_t",
    "public",
    "register",
    "reinterpret_cast",
    "requires",
    "restrict",
    "return",
    "short",
    "signed",
    "size_t",
    "sizeof",
    "static",
    "static_assert",
    "static_cast",
    "struct",
    "switch",
    "template",
    "this",
    "thread_local",
    "throw",
    "true",
    "try",
    "typedef",
    "typeid",
    "typename",
    "uint16_t",
    "uint32_t",
    "uint64_t",
    "uint8_t",
    "uintptr_t",
    "union",
    "unsigned",
    "using",
    "virtual",
    "void",
    "volatile",
    "wchar_t",
    "while",
    "xor",
    "xor_eq",
];

/// The C spelling of a type of `Foreign` (by its name after `Foreign.`),
/// of the size and signedness that lowering passes it with (`foreign_cty`).
/// `CSSize` is `ptrdiff_t` (`ssize_t` is POSIX, not C), `CBool` is
/// `uint8_t` (one byte, as C's `_Bool`, also in C++).
fn foreign_c_name(name: &str) -> Option<&'static str> {
    Some(match name {
        "CChar" => "char",
        "CUChar" => "unsigned char",
        "CShort" => "short",
        "CUShort" => "unsigned short",
        "CInt" => "int",
        "CUInt" => "unsigned int",
        "CLong" => "long",
        "CULong" => "unsigned long",
        "CSize" => "size_t",
        "CSSize" => "ptrdiff_t",
        "CFloat" => "float",
        "CDouble" => "double",
        "CBool" => "uint8_t",
        _ => return None,
    })
}

/// The declaration of `name` with the type `ty` (`int x`, `struct P *p`).
fn declarator(ty: &str, name: &str) -> String {
    if ty.ends_with('*') {
        format!("{ty}{name}")
    } else {
        format!("{ty} {name}")
    }
}

/// A pointer to `ty`.
fn pointer(ty: &str) -> String {
    if ty.ends_with('*') {
        format!("{ty}*")
    } else {
        format!("{ty} *")
    }
}

/// A parameter list (`void` when empty).
fn param_list(params: &[String]) -> String {
    if params.is_empty() {
        "void".to_string()
    } else {
        params.join(", ")
    }
}

/// Whether `s` can name a parameter in C and C++: an identifier that does
/// not start with `_` (reserved, C11 §7.1.3) and is no keyword.
fn usable_name(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic())
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !RESERVED_NAMES.contains(&s)
}

/// The include guard of a header written to a file named `file`:
/// `CIRKA_` and its name in upper case, with one `_` for each run of what
/// is not a letter or a digit (`api.h` is `CIRKA_API_H`). The prefix keeps
/// it apart from the guards of the user's headers and from the names C
/// reserves (`E[A-Z]…`, `_[A-Z]…`, `__`).
pub(crate) fn guard_of(file: &str) -> String {
    let mut g = String::from("CIRKA");
    let mut sep = true;
    for c in file.chars() {
        if c.is_ascii_alphanumeric() {
            if sep {
                g.push('_');
                sep = false;
            }
            g.push(c.to_ascii_uppercase());
        } else {
            sep = true;
        }
    }
    if g == "CIRKA" {
        g.push_str("_HEADER");
    }
    g
}

/// Puts `g` in `order` after the structs and unions it holds by value.
fn record_order(
    g: GName,
    deps: &BTreeMap<GName, Vec<GName>>,
    done: &mut BTreeSet<GName>,
    order: &mut Vec<GName>,
) {
    if !done.insert(g) {
        return;
    }
    if let Some(ds) = deps.get(&g) {
        for d in ds {
            record_order(*d, deps, done, order);
        }
    }
    order.push(g);
}

/// What spelling the signatures gathers.
#[derive(Default)]
struct Spelled {
    /// The structs and unions met.
    records: BTreeSet<GName>,
    /// The function pointer types, as `typedef` declarations, inner ones
    /// first.
    typedefs: Vec<String>,
}

impl Lower<'_> {
    /// The header (see [`crate::c_header`]).
    pub(crate) fn header(&self, file: &str) -> Result<String, Vec<Diagnostic>> {
        // The layouts of the structs and unions.
        self.c_aggs();
        let mut sp = Spelled::default();
        let mut exports: Vec<&ExportInfo> = self.p.exports.iter().collect();
        exports.sort_by(|a, b| a.symbol.cmp(&b.symbol));
        let mut protos = Vec::new();
        for x in exports {
            // Unreachable for a program that elaborated: `check_exports`
            // only keeps exports whose types C can spell, function pointer
            // types and the fields of the structs they reach included
            // (E1270, E1277).
            match self.prototype(x, &mut sp) {
                Some(line) => protos.push(line),
                None => self.ice(format!("no C prototype for the export `{}`", x.symbol)),
            }
        }
        // The structs and unions, also those reached through fields, in
        // rounds in the order of their names.
        let mut fields: BTreeMap<GName, Vec<String>> = BTreeMap::new();
        let mut deps: BTreeMap<GName, Vec<GName>> = BTreeMap::new();
        loop {
            let mut pending: Vec<GName> = sp
                .records
                .iter()
                .copied()
                .filter(|g| !fields.contains_key(g))
                .collect();
            if pending.is_empty() {
                break;
            }
            pending.sort_by(|a, b| self.p.short_name(*a).cmp(self.p.short_name(*b)));
            for g in pending {
                let (lines, by_value) = self.record_fields(g, &mut sp);
                fields.insert(g, lines);
                deps.insert(g, by_value);
            }
        }
        let mut by_name: Vec<GName> = fields.keys().copied().collect();
        by_name.sort_by(|a, b| self.p.short_name(*a).cmp(self.p.short_name(*b)));
        if let Some(w) = by_name
            .windows(2)
            .find(|w| self.p.short_name(w[0]) == self.p.short_name(w[1]))
        {
            return Err(vec![
                Diagnostic::error(format!(
                    "two structs or unions named `{}` cross to C: the header cannot declare both",
                    self.p.short_name(w[0])
                ))
                .with_help("rename one of them, or leave out `--emit-header`"),
            ]);
        }
        let mut order = Vec::new();
        let mut done = BTreeSet::new();
        for g in &by_name {
            record_order(*g, &deps, &mut done, &mut order);
        }
        let errs: Vec<String> = self.errs.borrow().clone();
        if !errs.is_empty() {
            return Err(errs
                .iter()
                .map(|e| Diagnostic::ice(format!("C header: {e}")))
                .collect());
        }

        let guard = guard_of(file);
        let mut h = String::new();
        h.push_str(
            "/* Generated by `cirka build --emit-header`: the C declarations of the\n \
             * functions that the program exports (`export \"C\" fn`). Do not edit. */\n",
        );
        let _ = writeln!(h, "#ifndef {guard}");
        let _ = writeln!(h, "#define {guard}");
        h.push_str("\n#include <stddef.h>\n#include <stdint.h>\n\n#include \"cirka_lib.h\"\n");
        h.push_str("\n#ifdef __cplusplus\nextern \"C\" {\n#endif\n");
        if !by_name.is_empty() {
            h.push('\n');
            for g in &by_name {
                let _ = writeln!(h, "{};", self.record_tag(*g));
            }
        }
        if !sp.typedefs.is_empty() {
            h.push('\n');
            for t in &sp.typedefs {
                let _ = writeln!(h, "{t}");
            }
        }
        for g in &order {
            let packed = self.p.c_records.get(g).is_some_and(|r| r.packed);
            let tag = self.record_tag(*g);
            let head = match tag.split_once(' ') {
                Some((kw, name)) if packed => format!("{kw} __attribute__((packed)) {name}"),
                _ => tag,
            };
            let _ = writeln!(h, "\n{head} {{");
            for f in &fields[g] {
                let _ = writeln!(h, "    {f};");
            }
            h.push_str("};\n");
        }
        if !order.is_empty() {
            let checks: Vec<String> = order.iter().filter_map(|g| self.layout_check(*g)).collect();
            h.push_str("\n/* The layouts that the Cirka code uses. */\n#ifdef __cplusplus\n");
            for c in &checks {
                let _ = writeln!(h, "static_assert({c});");
            }
            h.push_str("#else\n");
            for c in &checks {
                let _ = writeln!(h, "_Static_assert({});", c.replace("alignof(", "_Alignof("));
            }
            h.push_str("#endif\n");
        }
        if !protos.is_empty() {
            h.push('\n');
            for p in &protos {
                let _ = writeln!(h, "{p}");
            }
        }
        h.push_str("\n#ifdef __cplusplus\n}\n#endif\n");
        let _ = writeln!(h, "\n#endif /* {guard} */");
        Ok(h)
    }

    /// `struct T` or `union T`.
    fn record_tag(&self, g: GName) -> String {
        let union = self.p.c_records.get(&g).is_some_and(|r| r.union);
        let kw = if union { "union" } else { "struct" };
        format!("{kw} {}", self.p.short_name(g))
    }

    /// The fields of the struct or union `g` as C declarations, and the
    /// structs and unions it holds by value (in arrays too), in the order
    /// of their names.
    fn record_fields(&self, g: GName, sp: &mut Spelled) -> (Vec<String>, Vec<GName>) {
        let Some(r) = self.p.c_records.get(&g) else {
            return (Vec::new(), Vec::new());
        };
        let tys = self.c_record_field_tys(g, r);
        let tag = self.p.short_name(g).to_string();
        let mut lines = Vec::new();
        let mut by_value = Vec::new();
        for ((name, _), ty) in r.fields.iter().zip(&tys) {
            // `CArray n a`: the dimensions after the name.
            let mut dims = String::new();
            let mut t = ty.clone();
            loop {
                match self.whnf(&t) {
                    Val::Data(d, args) if self.p.name(d) == "Foreign.CArray" && args.len() == 2 => {
                        match self.whnf(&args[0].0) {
                            Val::Lit(Lit::Int(n)) => {
                                let _ = write!(dims, "[{n}]");
                            }
                            _ => self.ice(format!("no length of the array field `{tag}.{name}`")),
                        }
                        t = args[1].0.clone();
                    }
                    Val::Data(d, _) if self.p.c_records.contains_key(&d) => {
                        if !by_value.contains(&d) {
                            by_value.push(d);
                        }
                        break;
                    }
                    _ => break,
                }
            }
            // `None` is an internal error: `check_c_records` gives every
            // field a C type, and `check_exports` the function pointer types
            // among them (E1272, E1277).
            match self.spell(&t, &format!("{tag}_{name}"), sp, 0) {
                Some(s) => lines.push(format!("{}{dims}", declarator(&s, name))),
                None => self.ice(format!("no C type for the field `{tag}.{name}`")),
            }
        }
        by_value.sort_by(|a, b| self.p.short_name(*a).cmp(self.p.short_name(*b)));
        (lines, by_value)
    }

    /// The condition that the C layout of `g` is the one of the code
    /// generator (`c_aggs`): its size, its alignment, and the offset of
    /// each field of a struct.
    fn layout_check(&self, g: GName) -> Option<String> {
        let layouts = self.c_layouts.borrow();
        let l = layouts.get(&g)?;
        let r = self.p.c_records.get(&g)?;
        let tag = self.record_tag(g);
        let mut c = format!(
            "sizeof({tag}) == {} && alignof({tag}) == {}",
            l.size, l.align
        );
        if !r.union {
            for ((name, _), off) in r.fields.iter().zip(&l.offsets) {
                let _ = write!(c, " && offsetof({tag}, {name}) == {off}");
            }
        }
        let _ = write!(c, ", \"the layout of {tag}\"");
        Some(c)
    }

    /// The prototype of the export `x`.
    fn prototype(&self, x: &ExportInfo, sp: &mut Spelled) -> Option<String> {
        let ty = self.p.type_of(x.def)?;
        let tv = self.ev().eval(&Vec::new(), ty);
        let (params, ret) = self.signature(&tv, &x.symbol, sp, 0)?;
        let mut used: Vec<String> = Vec::new();
        let params: Vec<String> = params
            .into_iter()
            .enumerate()
            .map(|(i, (name, t))| {
                let name = match name {
                    Some(n) if usable_name(&n) && !used.contains(&n) => n,
                    _ => format!("p{i}"),
                };
                used.push(name.clone());
                declarator(&t, &name)
            })
            .collect();
        Some(format!(
            "{};",
            declarator(&ret, &format!("{}({})", x.symbol, param_list(&params)))
        ))
    }

    /// The explicit parameters (name and C type) and the C result of the
    /// function type `v`: `IO R` is `R`, `()` is `void`. A function pointer
    /// type among them is named `{base}_arg{i}_fn` (`{base}_ret_fn`).
    #[allow(clippy::type_complexity)]
    fn signature(
        &self,
        v: &Val,
        base: &str,
        sp: &mut Spelled,
        depth: u32,
    ) -> Option<(Vec<(Option<String>, String)>, String)> {
        if depth > 16 {
            return None;
        }
        let mut params = Vec::new();
        let mut v = v.clone();
        let mut l = 0;
        let result = loop {
            match self.whnf(&v) {
                Val::Pi(name, _, Icit::Expl, a, clo) => {
                    let hint = format!("{base}_arg{}", params.len());
                    let t = self.spell(&a, &hint, sp, depth + 1)?;
                    params.push((Some(name.to_string()), t));
                    v = self.ev().inst(&clo, Val::var(l));
                    l += 1;
                }
                Val::Pi(_, _, Icit::Impl, _, clo) => {
                    v = self.ev().inst(&clo, Val::var(l));
                    l += 1;
                }
                r => break r,
            }
        };
        let result = match &result {
            Val::Neutral(Head::Global(h), spine)
                if spine.len() == 1 && matches!(self.p.prim_of(*h), Some(Prim::IO | Prim::IO1)) =>
            {
                match &spine[0] {
                    Elim::App(a, _) => a.clone(),
                    _ => return None,
                }
            }
            _ => result,
        };
        let unit = matches!(self.whnf(&result), Val::Data(d, _) if Some(d) == self.p.builtins.unit);
        let ret = if unit {
            "void".to_string()
        } else {
            self.spell(&result, &format!("{base}_ret"), sp, depth + 1)?
        };
        Some((params, ret))
    }

    /// The C spelling of a type that crosses the boundary (as
    /// `extern_pass` passes it); a function pointer type becomes the
    /// `typedef` `{hint}_fn`.
    fn spell(&self, v: &Val, hint: &str, sp: &mut Spelled, depth: u32) -> Option<String> {
        if depth > 16 {
            return None;
        }
        match self.whnf(v) {
            Val::Neutral(Head::Global(g), spine) if spine.is_empty() => {
                Some(match self.p.prim_of(g)? {
                    Prim::Int => "int64_t".to_string(),
                    Prim::UInt => "uint64_t".to_string(),
                    Prim::Float => "double".to_string(),
                    Prim::Char => "uint32_t".to_string(),
                    _ => return None,
                })
            }
            Val::Data(d, args) => {
                if Some(d) == self.p.builtins.bool_ {
                    return Some("int32_t".to_string());
                }
                if self.p.c_records.contains_key(&d) {
                    sp.records.insert(d);
                    return Some(self.record_tag(d));
                }
                match self.p.name(d).strip_prefix("Foreign.") {
                    Some("Ptr" | "OwnedPtr") if args.len() == 1 => {
                        let inner = self.pointee(&args[0].0, hint, sp, depth + 1);
                        return Some(pointer(&inner));
                    }
                    Some("FunPtr") if args.len() == 1 => {
                        let (ps, r) = self.signature(&args[0].0, hint, sp, depth + 1)?;
                        let name = format!("{hint}_fn");
                        let ps: Vec<String> = ps.into_iter().map(|(_, t)| t).collect();
                        sp.typedefs.push(format!(
                            "typedef {};",
                            declarator(&r, &format!("(*{name})({})", param_list(&ps)))
                        ));
                        return Some(name);
                    }
                    Some(n) => {
                        if let Some(t) = foreign_c_name(n) {
                            return Some(t.to_string());
                        }
                    }
                    None => {}
                }
                // A data type wrapping one C type is that type.
                let (_, field) = self.single_field(d, &args)?;
                self.spell(&field, hint, sp, depth + 1)
            }
            _ => None,
        }
    }

    /// The C spelling of what a pointer points to: `void` for `()` and for
    /// a type that C does not see (an opaque `type T;`).
    fn pointee(&self, v: &Val, hint: &str, sp: &mut Spelled, depth: u32) -> String {
        let w = self.whnf(v);
        if matches!(&w, Val::Data(d, _) if Some(*d) == self.p.builtins.unit) {
            return "void".to_string();
        }
        self.spell(&w, hint, sp, depth)
            .unwrap_or_else(|| "void".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spelling_helpers() {
        assert_eq!(guard_of("api.h"), "CIRKA_API_H");
        assert_eq!(guard_of("exports.h"), "CIRKA_EXPORTS_H");
        assert_eq!(guard_of("my-lib.v2.h"), "CIRKA_MY_LIB_V2_H");
        assert_eq!(guard_of("2d.h"), "CIRKA_2D_H");
        assert_eq!(guard_of("_x.h"), "CIRKA_X_H");
        assert_eq!(guard_of("a__b.h"), "CIRKA_A_B_H");
        assert_eq!(guard_of("--"), "CIRKA_HEADER");
        assert_eq!(declarator("int", "x"), "int x");
        assert_eq!(declarator("struct Pt *", "p"), "struct Pt *p");
        assert_eq!(pointer("char"), "char *");
        assert_eq!(pointer("char *"), "char **");
        assert_eq!(param_list(&[]), "void");
        assert_eq!(foreign_c_name("CSize"), Some("size_t"));
        assert_eq!(foreign_c_name("Ptr"), None);
        for ok in ["a", "count", "x2", "out_len"] {
            assert!(usable_name(ok), "{ok}");
        }
        for bad in [
            "_x", "class", "int", "x'", "", "2x", "offsetof", "size_t", "uint8_t", "requires",
            "co_await",
        ] {
            assert!(!usable_name(bad), "{bad}");
        }
    }
}
