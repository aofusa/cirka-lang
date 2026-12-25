//! The requests of the editor on an analyzed document (docs/design/
//! cirkalang/lsp.md sections 8 to 12): hover, definition, the symbols of
//! a document, formatting and code actions. Each takes the analysis of
//! the text the request is about ([`Report`]) and returns the JSON result;
//! the server checks that the analysis is of the current text.

use crate::analysis::Report;
use crate::index::{self, Index, Target};
use crate::json::Value;
use crate::position::{LineIndex, Range, path_to_uri};
use crate::server::{lsp_diagnostics, range_value};
use cirka_diagnostics::{Diagnostic, FileId, SourceMap, Span};
use cirkalang_elab::tt::{self, Notation};
use cirkalang_resolve::Syntax;
use cirkalang_resolve::rast::{self, GKind, GName};
use cirkalang_syntax::ast;
use std::collections::HashMap;

/// The longest signature quoted from the source, in characters.
const MAX_SIGNATURE: usize = 400;

fn text_edit(range: Range, new_text: &str) -> Value {
    Value::object([
        ("range", range_value(range)),
        ("newText", Value::from(new_text)),
    ])
}

// ---------------------------------------------------------------------
// Hover

/// `textDocument/hover` at the byte offset `off`: the signature of a
/// global, the type of a local variable; `null` where there is nothing to
/// show (not on a name, or a name the analysis cannot place).
pub fn hover(report: &Report, off: usize) -> Value {
    let Some(file) = report.sm.get(report.file) else {
        return Value::Null;
    };
    let ix = Index::build(report);
    let Some(occ) = ix.at(off) else {
        return Value::Null;
    };
    let body = match occ.target {
        Target::Global(g) => hover_global(report, g),
        Target::Local(i) => ix.binders.get(i).and_then(|b| hover_local(report, b)),
    };
    let Some(body) = body else {
        return Value::Null;
    };
    let lx = LineIndex::new(&file.text);
    Value::object([
        (
            "contents",
            Value::object([
                ("kind", Value::from("markdown")),
                ("value", Value::from(body)),
            ]),
        ),
        (
            "range",
            range_value(lx.range(&file.text, occ.start, occ.end)),
        ),
    ])
}

fn is_operator_name(name: &str) -> bool {
    name.starts_with(|c: char| !(c.is_alphanumeric() || c == '_'))
}

fn hover_global(report: &Report, g: GName) -> Option<String> {
    let program = report.front.program.as_ref()?;
    let info = program.globals.get(g.0 as usize)?;
    if info.name.contains('$') {
        return None;
    }
    let typed = report.front.tt.as_ref();
    let notation = if report.syntax == Syntax::V2 {
        Notation::V2
    } else {
        Notation::Legacy
    };
    let shown = if is_operator_name(&info.name) {
        format!("({})", info.name)
    } else {
        info.name.clone()
    };
    let what = match info.kind {
        GKind::Def => "function",
        GKind::Data if typed.is_some_and(|t| t.traits.contains_key(&g)) => "trait",
        GKind::Data => "data type",
        GKind::Con => "constructor",
        GKind::Prim => "primitive",
    };
    // The type of the elaborated program, printed in the notation of the
    // document: multiplicities, refinements, `requires` and `ensures` as
    // that syntax writes them. When the program does not elaborate, what
    // the source says of the signature.
    let ty = typed
        .and_then(|t| {
            let ty = t.type_of(g)?;
            Some(tt::print_term(t, &mut Vec::new(), ty, notation))
        })
        .or_else(|| source_signature(report, g));
    let mut md = String::from("```cirka\n");
    md.push_str(&shown);
    if let Some(ty) = ty {
        md.push_str(" : ");
        md.push_str(&ty);
    }
    md.push_str("\n```\n");
    md.push_str(&format!("*{what}* in `{}`", info.module));
    Some(md)
}

/// The text of `span` in whichever file of the analysis it is in.
fn source_text(report: &Report, span: Span) -> Option<&str> {
    if span.is_dummy() {
        return None;
    }
    let f = report.sm.get(span.file)?;
    f.text.get(span.start as usize..span.end as usize)
}

/// `text` as one operand of an arrow: in parentheses when it has several
/// words.
fn operand(text: &str) -> String {
    let t = text.trim();
    if t.contains(char::is_whitespace) && !t.starts_with('(') {
        format!("({t})")
    } else {
        t.to_string()
    }
}

/// The type of the constructor `c` of `d` from its declaration: its
/// fields, then the data type applied to its parameters (`Int -> Buf`,
/// `a -> List a -> List a`); a constructor without fields has the data
/// type alone.
fn constructor_type(report: &Report, d: &rast::Data, c: &rast::Con) -> Option<String> {
    // Generated data (extern blocks) has no declaration to read.
    if d.origin != rast::Origin::Source {
        return None;
    }
    let program = report.front.program.as_ref()?;
    let mut head = program.globals.get(d.name.0 as usize)?.name.clone();
    for p in &d.params {
        head.push(' ');
        head.push_str(&p.name);
    }
    let name = program.globals.get(c.name.0 as usize)?.name.as_str();
    // The span of a written constructor is its name. The dictionary of a
    // trait and the constructor of an effect carry the span of the
    // declaration they come from instead: they have no declaration of
    // their own.
    let at_name = source_text(report, c.span)?
        .trim()
        .trim_start_matches('(')
        .trim_end_matches(')');
    if at_name != name {
        return None;
    }
    let arrows = |fields: Vec<&str>| {
        let mut parts: Vec<String> = fields.into_iter().map(operand).collect();
        parts.push(head.clone());
        parts.join(" -> ")
    };
    match &c.body {
        rast::ConBody::Fields(fs) => {
            let texts: Option<Vec<&str>> = fs.iter().map(|f| source_text(report, f.span)).collect();
            Some(arrows(texts?))
        }
        rast::ConBody::Sig(e) => {
            let written = source_text(report, e.span)?.trim();
            // The parser builds the type of `C a b;` from the fields and
            // the constructor's name, so its span starts at the name. A
            // written type (`C : T`) starts after the colon.
            let from_fields = e.span.file == c.span.file && e.span.start <= c.span.start;
            if !from_fields {
                // The type as written (`C : T`).
                return (!written.is_empty()).then(|| written.to_string());
            }
            // `C a b;` read as a type: its fields are the domains.
            let mut fields = Vec::new();
            let mut t = e;
            while let rast::ExprKind::Pi {
                implicit, dom, cod, ..
            } = &t.kind
            {
                if !*implicit {
                    fields.push(source_text(report, dom.span)?);
                }
                t = cod;
            }
            Some(arrows(fields))
        }
    }
}

/// The signature of `g` as it is written in its module.
fn source_signature(report: &Report, g: GName) -> Option<String> {
    let program = report.front.program.as_ref()?;
    let mut found: Option<Span> = None;
    let mut written: Option<String> = None;
    'modules: for m in &program.modules {
        for it in &m.items {
            match it {
                rast::Item::Def(d) if d.name == g => found = Some(d.sig.span),
                rast::Item::Prim(n, t) if *n == g => found = Some(t.span),
                rast::Item::Extern(f) if f.name == g => found = Some(f.ty.span),
                rast::Item::Data(d) => {
                    if d.name == g {
                        found = d.sig.as_ref().map(|s| s.span);
                    }
                    for c in &d.cons {
                        if c.name == g {
                            written = constructor_type(report, d, c);
                        }
                    }
                }
                _ => {}
            }
            if found.is_some() || written.is_some() {
                break 'modules;
            }
        }
    }
    let text = match (written, found) {
        (Some(t), _) => t,
        (None, Some(span)) => source_text(report, span)?.trim().to_string(),
        (None, None) => return None,
    };
    if text.is_empty() {
        return None;
    }
    let mut out: String = text.chars().take(MAX_SIGNATURE).collect();
    if text.chars().count() > MAX_SIGNATURE {
        out.push('…');
    }
    Some(out)
}

fn hover_local(report: &Report, b: &index::Binder) -> Option<String> {
    let notation = if report.syntax == Syntax::V2 {
        Notation::V2
    } else {
        Notation::Legacy
    };
    // What the elaborator recorded (the last time it bound the name here),
    // unless it knows nothing of the type.
    let known = report
        .front
        .binders
        .get(&b.span)
        .filter(|r| r.name == b.name && !r.ty.contains("<error>") && r.ty.trim() != "_");
    let line = match known {
        Some(r) => {
            let mult = if r.mult == tt::Mult::Many {
                String::new()
            } else {
                format!("{} ", r.mult.name_in(notation))
            };
            format!("{mult}{} : {}", b.name, r.ty)
        }
        None => {
            let written = index::slice(report, b.ty_src?)?.trim();
            if written.is_empty() {
                return None;
            }
            format!("{} : {written}", b.name)
        }
    };
    Some(format!("```cirka\n{line}\n```\n*local variable*"))
}

// ---------------------------------------------------------------------
// Definition

/// `textDocument/definition` at the byte offset `off` of the document
/// `uri`: the place of the name's definition (in the document or in the
/// file of the module that defines it); `null` when the offset is not on a
/// name or the definition has no file.
pub fn definition(report: &Report, uri: &str, off: usize) -> Value {
    let ix = Index::build(report);
    let Some(occ) = ix.at(off) else {
        return Value::Null;
    };
    let place = match occ.target {
        Target::Local(i) => ix.binders.get(i).map(|b| b.span),
        Target::Global(g) => report
            .front
            .program
            .as_ref()
            .and_then(|p| p.globals.get(g.0 as usize))
            .filter(|i| !i.span.is_dummy() && !i.name.contains('$'))
            .map(|i| index::name_span(report, i.span, &i.name)),
    };
    place
        .and_then(|span| location(report, uri, span))
        .unwrap_or(Value::Null)
}

/// The `Location` of `span`: in the document `uri`, or in the file of the
/// module it is in (only a file that exists).
fn location(report: &Report, uri: &str, span: Span) -> Option<Value> {
    if span.is_dummy() {
        return None;
    }
    let f = report.sm.get(span.file)?;
    let lx = LineIndex::new(&f.text);
    let range = lx.range(&f.text, span.start as usize, span.end as usize);
    let uri = if span.file == report.file {
        uri.to_string()
    } else {
        let path = std::fs::canonicalize(&f.name).ok()?;
        path_to_uri(&path.display().to_string())
    };
    Some(Value::object([
        ("uri", Value::from(uri)),
        ("range", range_value(range)),
    ]))
}

// ---------------------------------------------------------------------
// Document symbols

/// A symbol with its children, before it is written.
struct Sym {
    name: String,
    kind: i64,
    range: Span,
    selection: Span,
    children: Vec<Sym>,
}

impl Sym {
    /// The selection is inside the range, as LSP requires.
    fn new(name: &str, kind: i64, range: Span, selection: Span) -> Sym {
        let selection = if selection.is_dummy() || selection.file != range.file {
            range
        } else {
            selection
        };
        let name = if name.is_empty() { "_" } else { name };
        Sym {
            name: name.to_string(),
            kind,
            range: range.to(selection),
            selection,
            children: Vec::new(),
        }
    }
}

// `SymbolKind` of LSP.
const NAMESPACE: i64 = 3;
const CLASS: i64 = 5;
const METHOD: i64 = 6;
const FIELD: i64 = 8;
const CONSTRUCTOR: i64 = 9;
const ENUM: i64 = 10;
const INTERFACE: i64 = 11;
const FUNCTION: i64 = 12;
const CONSTANT: i64 = 14;
const OBJECT: i64 = 19;
const ENUM_MEMBER: i64 = 22;
const STRUCT: i64 = 23;
const OPERATOR: i64 = 25;

/// `textDocument/documentSymbol`: the declarations of the document,
/// hierarchical. They come from the syntax tree, so that a document with
/// errors still has its symbols (as far as it parses).
pub fn document_symbols(report: &Report) -> Value {
    // No syntax tree: the document could not be read as a project (its
    // `cirka.toml` does not load).
    let (Some(module), Some(file)) = (&report.front.module, report.sm.get(report.file)) else {
        return Value::Null;
    };
    let mut syms = Vec::new();
    decl_syms(&file.text, report.file, &module.decls, false, &mut syms);
    let lx = LineIndex::new(&file.text);
    Value::Array(syms.iter().map(|s| sym_value(s, &file.text, &lx)).collect())
}

fn sym_value(s: &Sym, text: &str, lx: &LineIndex) -> Value {
    let at = |sp: Span| range_value(lx.range(text, sp.start as usize, sp.end as usize));
    let mut fields = vec![
        ("name", Value::from(s.name.as_str())),
        ("kind", Value::from(s.kind)),
        ("range", at(s.range)),
        ("selectionRange", at(s.selection)),
    ];
    if !s.children.is_empty() {
        let kids = s.children.iter().map(|c| sym_value(c, text, lx)).collect();
        fields.push(("children", Value::Array(kids)));
    }
    Value::object(fields)
}

/// The symbols of the declarations `ds`; `method`: they are the items of
/// a trait, an impl or an effect.
fn decl_syms(text: &str, file: FileId, ds: &[ast::Decl], method: bool, out: &mut Vec<Sym>) {
    let fn_kind = |n: &str| {
        if method {
            METHOD
        } else if is_operator_name(n) {
            OPERATOR
        } else {
            FUNCTION
        }
    };
    // A function is its signature and its clauses: one symbol.
    let mut fns: HashMap<String, usize> = HashMap::new();
    let narrow = |span: Span, name: &str| -> Span {
        let Some(s) = text.get(span.start as usize..span.end as usize) else {
            return span;
        };
        match s.strip_prefix(name) {
            Some(rest) if !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_') => {
                Span::new(span.file, span.start, span.start + name.len() as u32)
            }
            _ => span,
        }
    };
    for d in ds {
        if d.origin != ast::Origin::Source || d.span.file != file || d.span.is_dummy() {
            continue;
        }
        match &d.kind {
            ast::DeclKind::Fixity { .. } | ast::DeclKind::Export(_) => {}
            ast::DeclKind::Sig { names, .. } => {
                for (n, sp) in names {
                    fns.insert(n.clone(), out.len());
                    out.push(Sym::new(n, fn_kind(n), d.span, *sp));
                }
            }
            ast::DeclKind::Clause {
                name, name_span, ..
            } => match fns.get(name) {
                Some(&i) => {
                    let r = out[i].range.to(d.span);
                    out[i].range = r;
                }
                None => {
                    fns.insert(name.clone(), out.len());
                    out.push(Sym::new(name, fn_kind(name), d.span, *name_span));
                }
            },
            ast::DeclKind::Data(dd) => {
                let nullary = !dd.cons.is_empty() && dd.cons.iter().all(is_nullary);
                let mut s = Sym::new(
                    &dd.name,
                    if nullary { ENUM } else { STRUCT },
                    d.span,
                    dd.name_span,
                );
                for c in &dd.cons {
                    if c.span.is_dummy() || c.span.file != file {
                        continue;
                    }
                    let kind = if nullary { ENUM_MEMBER } else { CONSTRUCTOR };
                    s.children
                        .push(Sym::new(&c.name, kind, c.span, narrow(c.span, &c.name)));
                }
                out.push(s);
            }
            ast::DeclKind::Prim {
                name, name_span, ..
            } => out.push(Sym::new(name, fn_kind(name), d.span, *name_span)),
            ast::DeclKind::Test {
                name, name_span, ..
            } => out.push(Sym::new(
                &format!("test \"{name}\""),
                FUNCTION,
                d.span,
                *name_span,
            )),
            ast::DeclKind::Tests(inner) => {
                let mut s = Sym::new("tests", NAMESPACE, d.span, d.span);
                decl_syms(text, file, inner, false, &mut s.children);
                out.push(s);
            }
            ast::DeclKind::Extern(b) => {
                let abi = match b.abi {
                    ast::Abi::C => "C",
                    ast::Abi::Cirka => "cirka",
                };
                let mut s = Sym::new(&format!("extern \"{abi}\""), NAMESPACE, d.span, b.abi_span);
                for f in &b.sigs {
                    s.children
                        .push(Sym::new(&f.name, FUNCTION, f.name_span, f.name_span));
                }
                for it in &b.items {
                    s.children.push(extern_item(it));
                }
                out.push(s);
            }
            ast::DeclKind::Trait(t) => {
                let mut s = Sym::new(&t.name, INTERFACE, d.span, t.name_span);
                decl_syms(text, file, &t.items, true, &mut s.children);
                out.push(s);
            }
            ast::DeclKind::Effect(e) => {
                let mut s = Sym::new(&e.name, INTERFACE, d.span, e.name_span);
                decl_syms(text, file, &e.ops, true, &mut s.children);
                out.push(s);
            }
            ast::DeclKind::Impl(i) => {
                let head = i.head.span;
                let written = if head.file == file && !head.is_dummy() {
                    text.get(head.start as usize..head.end as usize)
                } else {
                    None
                };
                let name = match written {
                    Some(h) => format!("impl {}", h.trim()),
                    None => "impl".to_string(),
                };
                let mut s = Sym::new(&name, OBJECT, d.span, head);
                decl_syms(text, file, &i.items, true, &mut s.children);
                out.push(s);
            }
        }
    }
}

/// Whether the constructor has no fields: `Red;` (which the v2 parser
/// reads as the type `Color`, FEAT-0306) or `Red : Color`.
fn is_nullary(c: &ast::ConDecl) -> bool {
    match &c.body {
        ast::ConBody::Fields(fields) => fields.is_empty(),
        ast::ConBody::Sig(ty) => !matches!(ty.kind, ast::ExprKind::Pi { .. }),
    }
}

/// The symbol of a declaration of an `extern` block other than a
/// function.
fn extern_item(it: &ast::ExternItem) -> Sym {
    match &it.kind {
        ast::ExternItemKind::Opaque | ast::ExternItemKind::Alias(_) => {
            Sym::new(&it.name, CLASS, it.span, it.name_span)
        }
        ast::ExternItemKind::Const { .. } => Sym::new(&it.name, CONSTANT, it.span, it.name_span),
        ast::ExternItemKind::Enum { consts, .. } => {
            let mut s = Sym::new(&it.name, ENUM, it.span, it.name_span);
            for c in consts {
                s.children
                    .push(Sym::new(&c.name, ENUM_MEMBER, c.span, c.span));
            }
            s
        }
        ast::ExternItemKind::Record { fields, .. } => {
            let mut s = Sym::new(&it.name, STRUCT, it.span, it.name_span);
            for f in fields {
                s.children.push(Sym::new(&f.name, FIELD, f.span, f.span));
            }
            s
        }
    }
}

// ---------------------------------------------------------------------
// Formatting

/// `textDocument/formatting` of `text` read in `syntax`: `[]` when it is
/// formatted already, else one edit that replaces the whole text. The
/// error is the message of a request that fails (`RequestFailed`): the
/// text has a syntax error, or is in the legacy syntax, which `cirka fmt`
/// does not format; no partial edit is ever returned.
pub fn format(syntax: Syntax, text: &str) -> Result<Value, String> {
    if syntax != Syntax::V2 {
        return Err(
            "the legacy syntax is not formatted; convert it with `cirka fmt --to-v2`".to_string(),
        );
    }
    let mut sm = SourceMap::new();
    let file = sm.add("document", text);
    match cirkalang_fmt::format_v2(file, text) {
        Ok(out) if out == text => Ok(Value::Array(Vec::new())),
        Ok(out) => {
            let lx = LineIndex::new(text);
            let whole = lx.range(text, 0, text.len());
            Ok(Value::Array(vec![text_edit(whole, &out)]))
        }
        Err(e) => {
            let ds = e.into_diagnostics();
            let d = ds.iter().find(|d| d.is_error()).or(ds.first());
            let Some(d) = d else {
                return Err("cannot format: the text has an error".to_string());
            };
            let at = d
                .labels
                .iter()
                .find(|l| l.primary)
                .or(d.labels.first())
                .filter(|l| l.span.file == file && !l.span.is_dummy())
                .and_then(|l| sm.get(file).map(|f| f.line_col(l.span.start)));
            Err(match at {
                Some((line, col)) => format!("cannot format: {} (at {line}:{col})", d.message),
                None => format!("cannot format: {}", d.message),
            })
        }
    }
}

// ---------------------------------------------------------------------
// Code actions

/// The edits of the suggestions of `d`, when they are all inside the text
/// `text` of the document `file` (on character boundaries).
fn edits_of(d: &Diagnostic, file: FileId, text: &str, lx: &LineIndex) -> Option<Vec<Value>> {
    let mut out = Vec::new();
    for s in &d.suggestions {
        let (a, b) = (s.span.start as usize, s.span.end as usize);
        if s.span.file != file
            || s.span.is_dummy()
            || a > b
            || b > text.len()
            || !text.is_char_boundary(a)
            || !text.is_char_boundary(b)
        {
            return None;
        }
        out.push(text_edit(lx.range(text, a, b), &s.replacement));
    }
    Some(out)
}

fn workspace_edit(uri: &str, edits: Vec<Value>) -> Value {
    Value::object([(
        "changes",
        Value::Object(vec![(uri.to_string(), Value::Array(edits))]),
    )])
}

/// The quick fixes for the diagnostics of the analysis whose main label
/// touches the bytes `from..to`: each with a suggestion becomes an action
/// that applies its edits. The fixes of the linter are `isPreferred`: they
/// are the ones `cirka lint --fix` applies.
pub fn quick_fixes(report: &Report, uri: &str, from: usize, to: usize) -> Vec<Value> {
    let Some(file) = report.sm.get(report.file) else {
        return Vec::new();
    };
    let text = file.text.as_str();
    let lx = LineIndex::new(text);
    let mut out = Vec::new();
    for d in &report.diags {
        if d.suggestions.is_empty() {
            continue;
        }
        let primary = d.labels.iter().find(|l| l.primary).or(d.labels.first());
        let Some(p) = primary else {
            continue;
        };
        if p.span.file != report.file || p.span.is_dummy() {
            continue;
        }
        if (p.span.start as usize) > to || from > (p.span.end as usize) {
            continue;
        }
        let Some(edits) = edits_of(d, report.file, text, &lx) else {
            continue;
        };
        // The linter's own check of a safe fix: it applies, and the text
        // still parses.
        let safe =
            !cirkalang_lint::apply_fixes(report.syntax, report.file, text, std::slice::from_ref(d))
                .applied
                .is_empty();
        let first_line = d.message.lines().next().unwrap_or("");
        let mut fields = vec![
            ("title", Value::from(format!("Fix: {first_line}"))),
            ("kind", Value::from("quickfix")),
            (
                "diagnostics",
                Value::Array(lsp_diagnostics(report, std::slice::from_ref(d), uri)),
            ),
        ];
        if safe {
            fields.push(("isPreferred", Value::from(true)));
        }
        fields.push(("edit", workspace_edit(uri, edits)));
        out.push(Value::object(fields));
    }
    out
}

/// The action `source.fixAll`: one edit from `old` to `new` (the text
/// with every safe lint fix applied), as small as the common start and end
/// allow.
pub fn fix_all_action(uri: &str, old: &str, new: &str) -> Value {
    let mut p = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !(old.is_char_boundary(p) && new.is_char_boundary(p)) {
        p -= 1;
    }
    let room = old.len().min(new.len()) - p;
    let mut s = old
        .bytes()
        .rev()
        .zip(new.bytes().rev())
        .take(room)
        .take_while(|(a, b)| a == b)
        .count();
    while s > 0 && !(old.is_char_boundary(old.len() - s) && new.is_char_boundary(new.len() - s)) {
        s -= 1;
    }
    // Neither end is between the `\r` and the `\n` of a line end: a client
    // reads such a position as the end of the line before the `\r`.
    let ob = old.as_bytes();
    if p > 0 && ob[p - 1] == b'\r' && ob.get(p) == Some(&b'\n') {
        p -= 1;
    }
    let end = old.len() - s;
    if s > 0 && end > 0 && ob[end - 1] == b'\r' && ob[end] == b'\n' {
        s -= 1;
    }
    let lx = LineIndex::new(old);
    let range = lx.range(old, p, old.len() - s);
    let edit = text_edit(range, &new[p..new.len() - s]);
    Value::object([
        ("title", Value::from("Fix all auto-fixable problems")),
        ("kind", Value::from("source.fixAll")),
        ("edit", workspace_edit(uri, vec![edit])),
    ])
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Applies the edits of `action` to `text` (each is a range of the
    /// text by line and UTF-16 character).
    pub(crate) fn apply(text: &str, action: &Value) -> String {
        let changes = action
            .get("edit")
            .and_then(|e| e.get("changes"))
            .expect("an edit");
        let Value::Object(ms) = changes else {
            panic!("changes is not an object");
        };
        let edits = ms[0].1.as_array().expect("an array of edits");
        let lx = LineIndex::new(text);
        let mut spans: Vec<(usize, usize, String)> = edits
            .iter()
            .map(|e| {
                let r = e.get("range").unwrap();
                let at = |k: &str| {
                    let p = r.get(k).unwrap();
                    crate::position::Position::new(
                        p.get("line").and_then(Value::as_u32).unwrap(),
                        p.get("character").and_then(Value::as_u32).unwrap(),
                    )
                };
                (
                    lx.offset(text, at("start")),
                    lx.offset(text, at("end")),
                    e.get("newText")
                        .and_then(Value::as_str)
                        .unwrap()
                        .to_string(),
                )
            })
            .collect();
        spans.sort();
        let mut out = text.to_string();
        for (a, b, new) in spans.into_iter().rev() {
            out.replace_range(a..b, &new);
        }
        out
    }

    #[test]
    fn fix_all_is_the_smallest_edit() {
        let old = "aあb𝄞c\nxyz";
        let new = "aあB𝄞c\nxyz";
        let action = fix_all_action("file:///x", old, new);
        assert_eq!(apply(old, &action), new);
        // The edit is only the `b`.
        let edit = &action
            .get("edit")
            .and_then(|e| e.get("changes"))
            .and_then(|c| match c {
                Value::Object(ms) => ms[0].1.as_array().map(|a| a[0].clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(edit.get("newText").and_then(Value::as_str), Some("B"));
        // Text that grows or shrinks at the ends, inside characters of
        // other widths.
        for (o, n) in [
            ("", "x"),
            ("x", ""),
            ("あい", "あ"),
            ("あ", "あい"),
            ("𝄞a", "𝄞𝄞a"),
            ("abc", "abc"),
        ] {
            assert_eq!(
                apply(o, &fix_all_action("file:///x", o, n)),
                n,
                "{o:?} {n:?}"
            );
        }
    }

    #[test]
    fn formatting_refuses_the_legacy_syntax_and_syntax_errors() {
        let e = format(Syntax::Legacy, "module Main\n").unwrap_err();
        assert!(e.contains("legacy"), "{e}");
        let e = format(Syntax::V2, "module Main;\n\nfn f( {\n").unwrap_err();
        assert!(e.starts_with("cannot format: "), "{e}");
        let ok = format(
            Syntax::V2,
            "module Main;\n\nfn main() -> IO () { printInt 1 }\n",
        );
        assert!(ok.is_ok(), "{ok:?}");
    }

    #[test]
    fn fix_all_does_not_split_a_crlf() {
        // The common end starts at the `\n` of a `\r\n`, or the common
        // start ends at the `\r`: the edit would start or end inside the
        // line end, where a position has no place. Each case has the range
        // that the edit must have, (line, character) to (line, character).
        let cases = [
            ("x\r\ny", "z\ny", (0, 0), (1, 0)),
            ("a\r\nb", "a\nb", (0, 1), (1, 0)),
            ("a\r\nb\r\nc", "a\r\nQ\r\nc", (1, 0), (1, 1)),
            ("a\rb", "a\r\nb", (1, 0), (1, 0)),
        ];
        for (o, n, start, end) in cases {
            let action = fix_all_action("file:///x", o, n);
            let edits = match action.get("edit").and_then(|e| e.get("changes")) {
                Some(Value::Object(ms)) => ms[0].1.as_array().unwrap().to_vec(),
                _ => panic!("no edit"),
            };
            let r = edits[0].get("range").unwrap();
            let at = |k: &str| {
                let p = r.get(k).unwrap();
                (
                    p.get("line").and_then(Value::as_u32).unwrap(),
                    p.get("character").and_then(Value::as_u32).unwrap(),
                )
            };
            assert_eq!((at("start"), at("end")), (start, end), "{o:?} -> {n:?}");
            assert_eq!(apply(o, &action), n, "{o:?} -> {n:?}");
        }
    }
}
