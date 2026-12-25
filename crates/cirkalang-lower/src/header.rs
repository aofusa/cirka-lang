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
/// header includes (`offsetof`, and C23's `unreachable` of `<stddef.h>`),
/// and the standard type names it relies on (`nullptr_t` of C23 and C++):
/// not used as names in the header.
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
    "max_align_t",
    "mutable",
    "namespace",
    "new",
    "noexcept",
    "not",
    "not_eq",
    "nullptr",
    "nullptr_t",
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
    "unreachable",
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

/// Whether the headers that the header includes define or reserve `s`,
/// by the patterns of their names:
/// - the macros of `<stdint.h>` and `<stddef.h>`: `NULL`, `INT…`/`UINT…`
///   ending in `_MIN`, `_MAX` or `_C` (`INT64_MAX`, `UINT8_C`, C11
///   §7.31.10), and the limits `PTRDIFF_`, `SIZE_`, `SIG_ATOMIC_`,
///   `WCHAR_` and `WINT_` with `MIN` or `MAX`;
/// - the type names of `<stdint.h>`: `int…_t` and `uint…_t` (C11
///   §7.31.10, `int_least8_t`, `uintmax_t`);
/// - the names of `cirka_lib.h`: its macros (`CIRKA_RT_OK`, its guard)
///   start with `CIRKA_`, its functions with `cirka_rt_`. The guards of
///   the generated headers (`CIRKA_EXPORT_…`) start with `CIRKA_` too.
fn reserved_by_pattern(s: &str) -> bool {
    let int_macro = (s.starts_with("INT") || s.starts_with("UINT"))
        && (s.ends_with("_MIN") || s.ends_with("_MAX") || s.ends_with("_C"));
    let limit = ["PTRDIFF_", "SIZE_", "SIG_ATOMIC_", "WCHAR_", "WINT_"]
        .iter()
        .any(|p| s.strip_prefix(p).is_some_and(|r| r == "MIN" || r == "MAX"));
    let int_type = (s.starts_with("int") || s.starts_with("uint")) && s.ends_with("_t");
    s == "NULL"
        || int_macro
        || limit
        || int_type
        || s.starts_with("CIRKA_")
        || s.starts_with("cirka_rt_")
}

/// Whether `s` can name a parameter in C and C++: an identifier that does
/// not start with `_` (reserved, C11 §7.1.3), is no keyword, and is no
/// name of the headers that the header includes.
fn usable_name(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic())
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !RESERVED_NAMES.contains(&s)
        && !reserved_by_pattern(s)
}

/// The include guard of a header written to a file named `file`:
/// `CIRKA_EXPORT_` and its name in upper case, with one `_` for each run
/// of what is not a letter or a digit (`api.h` is `CIRKA_EXPORT_API_H`).
/// The prefix keeps it apart from the guards of the user's headers, from
/// those of the runtime's headers (`cirka_lib.h` is `CIRKA_LIB_H`, so a
/// header named `lib.h` with the guard `CIRKA_LIB_H` would hide it), and
/// from the names C reserves (`E[A-Z]…`, `_[A-Z]…`, `__`).
pub(crate) fn guard_of(file: &str) -> String {
    let mut g = String::from("CIRKA_EXPORT");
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
    if g == "CIRKA_EXPORT" {
        g.push_str("_HEADER");
    }
    g
}

/// The C names of parameters named `names`: each usable name, the first
/// time it comes; `p{i}` for the others, with `_` added until it differs
/// from every other name (`(p1, class)` is `(p1, p1_)`).
fn param_names<'a>(names: impl Iterator<Item = Option<&'a str>>) -> Vec<String> {
    let mut kept: Vec<Option<String>> = Vec::new();
    for n in names {
        let keep = n.filter(|n| usable_name(n) && !kept.iter().flatten().any(|k| k == n));
        kept.push(keep.map(str::to_string));
    }
    let mut used: BTreeSet<String> = kept.iter().flatten().cloned().collect();
    kept.into_iter()
        .enumerate()
        .map(|(i, n)| {
            n.unwrap_or_else(|| {
                let mut name = format!("p{i}");
                while used.contains(&name) {
                    name.push('_');
                }
                used.insert(name.clone());
                name
            })
        })
        .collect()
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

/// The error for a name that the header cannot write (E1278): `what` says
/// what it names (a field of `Pt`).
fn name_error(what: &str, name: &str, span: Span) -> Diagnostic {
    let why = if RESERVED_NAMES.contains(&name) {
        "it is a keyword or a standard name of C or C++"
    } else if reserved_by_pattern(name) {
        "the headers that the C header includes (`<stdint.h>`, `<stddef.h>`, \
         `cirka_lib.h`) define or reserve it"
    } else if name.starts_with('_') {
        "C reserves the names that start with `_`"
    } else {
        "it is not a C identifier"
    };
    Diagnostic::error(format!(
        "the C header cannot use `{name}` as the name of {what}: {why}"
    ))
    .with_code("E1278")
    .with_label(span, "")
    .with_note(
        "the header writes the symbols of the exports and the names of the structs, unions \
         and fields that cross to C, and names its function pointer types after them",
    )
    .with_help("rename it, or leave out `--emit-header`")
}

/// What spelling the signatures gathers.
#[derive(Default)]
struct Spelled {
    /// The structs and unions met.
    records: BTreeSet<GName>,
    /// The function pointer types, as `typedef` declarations, inner ones
    /// first, each once.
    typedefs: Vec<String>,
    /// The name of each function pointer type: its declaration, and the
    /// declaration of the program it was first made for.
    typedef_names: BTreeMap<String, (String, Span)>,
    /// The declaration being spelled (the symbol of an export, a field).
    at: Span,
    /// Whether `CLong` or `CULong` was spelled: `long` is 64 bits on LP64
    /// only, and the header checks it.
    long: bool,
    /// Two different function pointer types of the same name (E1279).
    errs: Vec<Diagnostic>,
    /// The steps on the way to the type being spelled, as in the check of
    /// exports (E1277): a data type wrapping one value, instantiated
    /// (`Some`), or a pointer (`None`).
    path: Vec<Option<DataKey>>,
    /// The function pointer types named in the declaration being spelled
    /// (one export's signature, or one struct's or union's fields), by
    /// what their spelling depends on ([`Spelled::fn_key`]): the name of
    /// the first one, which the others of the same key reuse (ADR-290,
    /// BUG-0199).
    fn_names: BTreeMap<String, String>,
    /// Whether a type was cut at the depth limit since the function
    /// pointer type being spelled began: its spelling then depends on the
    /// depth, and it is not reused.
    cut: bool,
}

impl Spelled {
    /// The key of the function pointer type `FunPtr f` met at the end of
    /// `path` (ADR-290, BUG-0199): what its spelling depends on, so that
    /// equal keys spell alike. It is `f` as written
    /// ([`Ev::folded_key`]: equal keys are equal types, and the aliases
    /// are not unfolded, so the key stays small where they nest) and the
    /// frames of `path` that a cycle inside it could go back to: for each
    /// data type of `path` (a key compared after evaluation), whether a
    /// pointer comes after it. A repeat inside is a cycle when the same
    /// data type is in `path` with a pointer after it, or is in `path` at
    /// all and a pointer inside comes before the repeat (`spell`), so those
    /// two facts are all that it reads of `path`. The depth is not in the
    /// key: the check of exports accepts only types that `spell` writes
    /// in full at the depth where they are (E1277, counted alike), and a
    /// spelling that was cut at the depth limit is not reused (`cut`).
    fn fn_key(&self, ev: &Ev<'_>, f: &Val) -> String {
        let mut frames: Vec<(&DataKey, bool)> = Vec::new();
        for (i, s) in self.path.iter().enumerate() {
            let Some(k) = s else {
                continue;
            };
            let pointer = self.path[i..].contains(&None);
            match frames.iter().position(|(o, _)| *o == k) {
                Some(j) => frames[j].1 |= pointer,
                None => frames.push((k, pointer)),
            }
        }
        format!("{} {frames:?}", ev.folded_key(f))
    }

    /// Declares the function pointer type `name` as `decl`: once for the
    /// same type, an error (E1279) for another type of the same name.
    fn typedef(&mut self, name: &str, decl: String) {
        match self.typedef_names.get(name) {
            Some((d, _)) if *d == decl => {}
            Some((_, first)) => {
                let first = *first;
                self.errs.push(
                    Diagnostic::error(format!(
                        "two different function pointer types of the C header are named `{name}`"
                    ))
                    .with_code("E1279")
                    .with_label(self.at, "this declaration's type")
                    .with_secondary(first, "clashes with this declaration's type")
                    .with_note(
                        "the header names a function pointer type after the export, or the \
                         struct and field, and its place in them (`f_arg0_fn`)",
                    )
                    .with_help("rename one of the two declarations"),
                );
            }
            None => {
                self.typedef_names
                    .insert(name.to_string(), (decl.clone(), self.at));
                self.typedefs.push(decl);
            }
        }
    }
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
            sp.at = x.span;
            // Unreachable for a program that elaborated: `check_exports`
            // only keeps exports whose types C can spell, function pointer
            // types and the fields of the structs they reach included, and
            // nested no deeper than `spell` goes (E1270, E1277,
            // `EXPORT_TYPE_DEPTH`).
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
        let mut errs = self.header_name_errors(&by_name, &sp);
        errs.append(&mut sp.errs);
        if !errs.is_empty() {
            return Err(errs);
        }
        let mut order = Vec::new();
        let mut done = BTreeSet::new();
        for g in &by_name {
            record_order(*g, &deps, &mut done, &mut order);
        }
        let ices: Vec<String> = self.errs.borrow().clone();
        if !ices.is_empty() {
            return Err(ices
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
        let mut checks = Vec::new();
        if sp.long {
            checks.push(
                "sizeof(long) == 8 && sizeof(unsigned long) == 8, \
                 \"the Cirka code passes long and unsigned long in 64 bits (LP64)\""
                    .to_string(),
            );
        }
        checks.extend(order.iter().filter_map(|g| self.layout_check(*g)));
        if !checks.is_empty() {
            h.push_str(
                "\n/* The sizes and layouts that the Cirka code uses. */\n#ifdef __cplusplus\n",
            );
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

    /// The names that the header would write and C cannot read (E1278),
    /// and the structs and unions of the same C name (E1279): the records
    /// `by_name` (in the order of their names) and their fields, then the
    /// function pointer types, named after them and the exports.
    fn header_name_errors(&self, by_name: &[GName], sp: &Spelled) -> Vec<Diagnostic> {
        let mut errs = Vec::new();
        for w in by_name.windows(2) {
            let name = self.p.short_name(w[1]);
            if self.p.short_name(w[0]) != name {
                continue;
            }
            let (Some(first), Some(second)) =
                (self.p.c_records.get(&w[0]), self.p.c_records.get(&w[1]))
            else {
                continue;
            };
            errs.push(
                Diagnostic::error(format!(
                    "two structs or unions named `{name}` cross to C: the header cannot \
                     declare both"
                ))
                .with_code("E1279")
                .with_label(second.span, "")
                .with_secondary(first.span, "the other one")
                .with_help("rename one of them, or leave out `--emit-header`"),
            );
        }
        for g in by_name {
            let Some(r) = self.p.c_records.get(g) else {
                continue;
            };
            let sname = self.p.short_name(*g);
            let (kind, member) = if r.union {
                ("union", "member")
            } else {
                ("struct", "field")
            };
            if !usable_name(sname) {
                errs.push(name_error(&format!("a {kind}"), sname, r.span));
            }
            for (f, fsp) in &r.fields {
                if !usable_name(f) {
                    errs.push(name_error(&format!("a {member} of `{sname}`"), f, *fsp));
                }
            }
        }
        // The symbols of the exports: E1274 only checks them against C's
        // rules, and the header also cannot carry a C++ keyword or a name
        // of the headers it includes (`class`, `size_t`).
        let mut exports: Vec<&ExportInfo> = self.p.exports.iter().collect();
        exports.sort_by(|a, b| a.symbol.cmp(&b.symbol));
        for x in exports {
            if !usable_name(&x.symbol) {
                errs.push(name_error("an exported function", &x.symbol, x.span));
            }
        }
        if !errs.is_empty() {
            // The function pointer types are named after those.
            return errs;
        }
        let symbols: BTreeSet<&str> = self.p.exports.iter().map(|x| x.symbol.as_str()).collect();
        let tags: BTreeSet<&str> = by_name.iter().map(|g| self.p.short_name(*g)).collect();
        for (name, (_, span)) in &sp.typedef_names {
            if !usable_name(name) {
                errs.push(name_error("a function pointer type", name, *span));
            } else if symbols.contains(name.as_str()) || tags.contains(name.as_str()) {
                errs.push(
                    Diagnostic::error(format!(
                        "the C header names a function pointer type `{name}`, which is also \
                         the name of an export or of a struct or union"
                    ))
                    .with_code("E1279")
                    .with_label(*span, "the function pointer type is made here")
                    .with_note(
                        "the header names a function pointer type after the export, or the \
                         struct and field, and its place in them (`f_arg0_fn`)",
                    )
                    .with_help("rename one of the two declarations"),
                );
            }
        }
        errs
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
        let fields = self.c_record_named_field_tys(g, r);
        let tag = self.p.short_name(g).to_string();
        // Each struct or union names the function pointer types of its
        // fields by itself (ADR-290).
        sp.fn_names.clear();
        let mut lines = Vec::new();
        let mut by_value = Vec::new();
        for (name, fsp, ty) in &fields {
            sp.at = *fsp;
            // `CArray n a`: the dimensions after the name. Each one spends
            // a level, as in the check of exports (E1277, 08-ffi.md), so
            // the element is spelled at the depth the check measured.
            let mut dims = String::new();
            let mut levels = 0;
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
                        levels += 1;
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
            // among them, within the depth `spell` goes (E1272, E1277).
            match self.spell(&t, &format!("{tag}_{name}"), sp, levels) {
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
        // Each export names its function pointer types by itself (ADR-290).
        sp.fn_names.clear();
        let ty = self.p.type_of(x.def)?;
        let tv = self.ev().eval(&Vec::new(), ty);
        let (params, ret) = self.signature(&tv, &x.symbol, sp, 0)?;
        let names = param_names(params.iter().map(|(n, _)| n.as_deref()));
        let params: Vec<String> = params
            .iter()
            .zip(&names)
            .map(|((_, t), name)| declarator(t, name))
            .collect();
        Some(format!(
            "{};",
            declarator(&ret, &format!("{}({})", x.symbol, param_list(&params)))
        ))
    }

    /// The explicit parameters (name and C type) and the C result of the
    /// function type `v`: `IO R` is `R`, `()` is `void`. A function pointer
    /// type among them is named `{base}_arg{i}_fn` (`{base}_ret_fn`), or
    /// by the place where the same type came first (ADR-290). They
    /// are spelled at `depth`: the function pointer that `v` is the type
    /// of, if any, counted the level.
    #[allow(clippy::type_complexity)]
    fn signature(
        &self,
        v: &Val,
        base: &str,
        sp: &mut Spelled,
        depth: u32,
    ) -> Option<(Vec<(Option<String>, String)>, String)> {
        let mut params = Vec::new();
        let mut v = v.clone();
        let mut l = 0;
        let result = loop {
            match self.whnf(&v) {
                Val::Pi(name, _, Icit::Expl, a, clo) => {
                    let hint = format!("{base}_arg{}", params.len());
                    let t = self.spell(&a, &hint, sp, depth)?;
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
            self.spell(&result, &format!("{base}_ret"), sp, depth)?
        };
        Some((params, ret))
    }

    /// The C spelling of a type that crosses the boundary (as
    /// `extern_pass` passes it); a function pointer type becomes the
    /// `typedef` `{hint}_fn`.
    ///
    /// Each function pointer type gets one `typedef` in one export's
    /// signature, and in one struct's or union's fields (ADR-290,
    /// BUG-0199): it is named after the first place where it comes, in the
    /// order of this walk (the parameters from left to right, then the
    /// result, depth first), and the same type again reuses the name
    /// without being spelled again, where its spelling would be the same
    /// ([`Spelled::fn_key`]). Before, every place made its own `typedef`,
    /// so the header grew exponentially with the nesting (an alias of a
    /// function type with 4 parameters of the alias below it, 16 times,
    /// made about 4^16 of them); now it has one per type.
    ///
    /// `depth` counts the levels as `check_exports` does (E1277): one for
    /// each function pointer, pointer and type wrapping one value, from 0
    /// at a parameter, a result or a field (a struct is spelled by its tag,
    /// its fields on their own). The check accepts no type deeper than
    /// [`EXPORT_TYPE_DEPTH`], so this never gives up on an export's type,
    /// but on a type behind a pointer that holds itself, which `pointee`
    /// spells `void`. A C type of `Foreign` (`CInt`) is a leaf, as in the
    /// check.
    ///
    /// A type that holds a pointer to itself (`data L { MkL (Ptr L); }`,
    /// `data Node a { MkNode (Ptr (Node a)); }`) gives up at the first
    /// repeat: the same data type with the same arguments again, after a
    /// pointer (the cycle that the check skips). The pointer there is
    /// `void *`, not a pointer to a pointer down to the depth limit.
    fn spell(&self, v: &Val, hint: &str, sp: &mut Spelled, depth: u32) -> Option<String> {
        if depth > EXPORT_TYPE_DEPTH {
            sp.cut = true;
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
                        sp.path.push(None);
                        let inner = self.pointee(&args[0].0, hint, sp, depth + 1);
                        sp.path.pop();
                        return Some(pointer(&inner));
                    }
                    Some("FunPtr") if args.len() == 1 => {
                        let f = &args[0].0;
                        let key = sp.fn_key(&self.ev(), f);
                        if let Some(name) = sp.fn_names.get(&key) {
                            return Some(name.clone());
                        }
                        let outer_cut = std::mem::take(&mut sp.cut);
                        let sig = self.signature(f, hint, sp, depth + 1);
                        let cut = sp.cut;
                        sp.cut = outer_cut || cut;
                        let (ps, r) = sig?;
                        let name = format!("{hint}_fn");
                        let ps: Vec<String> = ps.into_iter().map(|(_, t)| t).collect();
                        let decl = format!(
                            "typedef {};",
                            declarator(&r, &format!("(*{name})({})", param_list(&ps)))
                        );
                        sp.typedef(&name, decl);
                        if !cut && !self.out.get() {
                            sp.fn_names.insert(key, name.clone());
                        }
                        return Some(name);
                    }
                    Some(n) => {
                        if matches!(n, "CLong" | "CULong") {
                            sp.long = true;
                        }
                        if let Some(t) = foreign_c_name(n) {
                            return Some(t.to_string());
                        }
                    }
                    None => {}
                }
                // A data type wrapping one C type is that type. Not at a
                // repeat after a pointer: `pointee` writes `void` there.
                let (_, field) = self.single_field(d, &args)?;
                let key = self.ev().data_key(d, &args);
                let cycle = sp
                    .path
                    .iter()
                    .position(|s| s.as_ref() == Some(&key))
                    .is_some_and(|i| sp.path[i..].contains(&None));
                if cycle {
                    return None;
                }
                sp.path.push(Some(key));
                let t = self.spell(&field, hint, sp, depth + 1);
                sp.path.pop();
                t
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
        assert_eq!(guard_of("api.h"), "CIRKA_EXPORT_API_H");
        assert_eq!(guard_of("exports.h"), "CIRKA_EXPORT_EXPORTS_H");
        assert_eq!(guard_of("my-lib.v2.h"), "CIRKA_EXPORT_MY_LIB_V2_H");
        assert_eq!(guard_of("2d.h"), "CIRKA_EXPORT_2D_H");
        assert_eq!(guard_of("_x.h"), "CIRKA_EXPORT_X_H");
        assert_eq!(guard_of("a__b.h"), "CIRKA_EXPORT_A_B_H");
        assert_eq!(guard_of("--"), "CIRKA_EXPORT_HEADER");
        // Not the guards of the runtime's headers (`cirka_lib.h`, `cirka_rt.h`).
        assert_eq!(guard_of("lib.h"), "CIRKA_EXPORT_LIB_H");
        assert_eq!(guard_of("rt.h"), "CIRKA_EXPORT_RT_H");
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
            "_x",
            "class",
            "int",
            "x'",
            "",
            "2x",
            "offsetof",
            "size_t",
            "uint8_t",
            "requires",
            "co_await",
            "unreachable",
            "nullptr_t",
        ] {
            assert!(!usable_name(bad), "{bad}");
        }
        // The names of the included headers, by pattern.
        for bad in [
            "NULL",
            "INT64_MAX",
            "INT8_MIN",
            "UINT8_C",
            "INTMAX_C",
            "UINT_LEAST16_MAX",
            "INTPTR_MIN",
            "PTRDIFF_MIN",
            "SIZE_MAX",
            "SIG_ATOMIC_MAX",
            "WCHAR_MIN",
            "WINT_MAX",
            "int_least8_t",
            "uint_fast32_t",
            "intmax_t",
            "max_align_t",
            "CIRKA_LIB_H",
            "CIRKA_RT_OK",
            "CIRKA_EXPORT_API_H",
            "cirka_rt_init",
            "cirka_rt_shutdown",
        ] {
            assert!(
                reserved_by_pattern(bad) || RESERVED_NAMES.contains(&bad),
                "{bad}"
            );
            assert!(!usable_name(bad), "{bad}");
        }
        for ok in [
            "Null",
            "INT",
            "INTERVAL",
            "MINT_MAX",
            "SIZE",
            "SIZE_LIMIT",
            "integer",
            "uint",
            "cirka",
            "cirka_init",
            "Cirka_x",
        ] {
            assert!(usable_name(ok), "{ok}");
        }
        // The fallback names of parameters are unique.
        let names = |ns: &[Option<&str>]| param_names(ns.iter().copied());
        assert_eq!(names(&[Some("p1"), Some("class")]), ["p1", "p1_"]);
        assert_eq!(names(&[Some("class"), Some("p0")]), ["p0_", "p0"]);
        assert_eq!(names(&[Some("x"), Some("x")]), ["x", "p1"]);
        assert_eq!(
            names(&[None, Some("p0"), Some("p0_")]),
            ["p0__", "p0", "p0_"]
        );
        assert_eq!(names(&[]), Vec::<String>::new());
    }
}
