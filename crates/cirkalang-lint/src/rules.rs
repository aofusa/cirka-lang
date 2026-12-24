//! The rules (docs/design/cirkalang/lint.md §3): each reads what the walk
//! of the module found ([`crate::walk`]) and adds its warnings.

use crate::walk::{BinderKind, Walk};
use crate::{Input, SHADOWING, UNUSED_IMPORT, UNUSED_LOCAL, UNUSED_PRIVATE, rast, with_rule_note};
use cirka_diagnostics::{Diagnostic, FileId, Span};
use cirkalang_syntax::Syntax;
use cirkalang_syntax::ast::{Decl, DeclKind};
use std::collections::{HashMap, HashSet, VecDeque};

/// What the rules read.
pub(crate) struct Cx<'a> {
    pub input: &'a Input<'a>,
    /// The source of the module.
    pub src: &'a str,
    /// The module, resolved.
    pub module: &'a rast::Module,
    pub walk: &'a Walk,
}

/// The modules whose definitions the compiler may use by name, without a
/// use in the source (the built-in names of the Prelude, the effects and
/// the foreign types): their private definitions are never reported.
const COMPILER_MODULES: &[&str] = &["Prelude", "Std.Effect", "Foreign"];

/// `unused-local` (W1402): a variable of a `let`, a `do` statement, a
/// pattern or a lambda that nothing uses. The fix names it `_x`, unless
/// some use in the module means `_x` already or another variable of the
/// module is named `_x`.
pub(crate) fn unused_locals(cx: &Cx, out: &mut Vec<Diagnostic>) {
    let w = cx.walk;
    if w.truncated {
        return;
    }
    for b in w
        .binders
        .iter()
        .filter(|b| b.reportable && !b.used && !b.erased)
    {
        let what = match b.kind {
            BinderKind::Pattern | BinderKind::Lambda => "variable",
            BinderKind::Let | BinderKind::Bind | BinderKind::Other => "binding",
        };
        let renamed = format!("_{}", b.name);
        let mut d = Diagnostic::warning(format!("unused {what} `{}`", b.name))
            .with_code(UNUSED_LOCAL.code)
            .with_label(b.span, "never used");
        // Not to a name in use, nor to that of another variable of the
        // module: the rename must not make two variables of one name.
        let taken = w.names.contains(&renamed) || w.binders.iter().any(|o| o.name == renamed);
        d = if taken {
            d.with_help("remove it, or start its name with `_` if it is unused on purpose")
        } else {
            d.with_help(format!("if it is unused on purpose, name it `{renamed}`"))
                .with_suggestion(b.span, renamed)
        };
        out.push(with_rule_note(d, &UNUSED_LOCAL));
    }
}

/// `shadowing` (W1404): a variable that hides an earlier one of the same
/// name, unless it is made from it (`let x = f x`, `match xs { x :: r =>
/// … }` on a variable `x`): that replaces the value, as with a unique
/// value that is passed along.
pub(crate) fn shadowing(cx: &Cx, out: &mut Vec<Diagnostic>) {
    let w = cx.walk;
    for s in &w.shadows {
        let b = &w.binders[s.binder];
        let e = &w.binders[s.earlier];
        // An earlier variable that nothing uses is reported as unused
        // already: a second warning adds nothing.
        if !e.used && !e.erased && !w.truncated {
            continue;
        }
        let d = Diagnostic::warning(format!(
            "`{}` hides an earlier variable of the same name",
            b.name
        ))
        .with_code(SHADOWING.code)
        .with_label(b.span, "this variable hides the earlier one")
        .with_secondary(e.span, format!("the earlier `{}`", e.name))
        .with_help("rename one of them");
        out.push(with_rule_note(d, &SHADOWING));
    }
}

/// `unused-private` (W1403): a private function or value of the module
/// that nothing uses but itself. No fix: whether to delete it, use it or
/// make it public is the author's choice.
pub(crate) fn unused_private(cx: &Cx, out: &mut Vec<Diagnostic>) {
    let w = cx.walk;
    let program = cx.input.program;
    if w.truncated || COMPILER_MODULES.contains(&cx.module.name.as_str()) {
        return;
    }
    for it in &cx.module.items {
        let rast::Item::Def(d) = it else { continue };
        let info = program.info(d.name);
        if !info.private
            || d.origin != rast::Origin::Source
            || info.name.contains('$')
            || program.main == Some(d.name)
            || w.used_elsewhere.contains(&d.name)
            || !names_at(cx.src, cx.input.file, info.span, &info.name)
        {
            continue;
        }
        let d = Diagnostic::warning(format!("the private `{}` is never used", info.name))
            .with_code(UNUSED_PRIVATE.code)
            .with_label(info.span, "never used")
            .with_help("use it, remove it, or make it public");
        out.push(with_rule_note(d, &UNUSED_PRIVATE));
    }
}

/// Whether `span` (in `file`, whose text is `src`) is the name `name` as
/// written: `f`, or an operator `+++` or `(+++)`.
fn names_at(src: &str, file: FileId, span: Span, name: &str) -> bool {
    if span.file != file || span.is_dummy() {
        return false;
    }
    match src.get(span.start as usize..span.end as usize) {
        Some(t) => t == name || t.strip_prefix('(').and_then(|t| t.strip_suffix(')')) == Some(name),
        None => false,
    }
}

/// `unused-import` (W1401): an import of a module from which the module
/// uses nothing, when removing it cannot change the program: the module,
/// and the modules that only it brings in, have no instances, fixity
/// declarations or tests. An explicit import of the Prelude, and a module
/// imported twice, are not reported. The imports reported are decided
/// together: removing all of them, or any of them, cannot change the
/// program (an import that only another unused import keeps safe is not
/// reported with it). The fix deletes the line of the import when the
/// import is alone on it.
pub(crate) fn unused_imports(cx: &Cx, out: &mut Vec<Diagnostic>) {
    let w = cx.walk;
    if w.truncated {
        return;
    }
    let program = cx.input.program;
    let imports = &cx.input.ast.imports;
    let mut count: HashMap<String, usize> = HashMap::new();
    for i in imports {
        *count.entry(i.path.join(".")).or_default() += 1;
    }
    let used: HashSet<&str> = w
        .globals
        .iter()
        .map(|g| program.info(*g).module.as_str())
        .collect();
    let mut graph: Option<Graph> = None;
    // The imports reported so far, which a fix may remove together.
    let mut removed: Vec<String> = Vec::new();
    for i in imports {
        let m = i.path.join(".");
        if m == "Prelude"
            || m == cx.module.name
            || count.get(&m).copied().unwrap_or(0) > 1
            || used.contains(m.as_str())
            || !program.modules.iter().any(|x| x.name == m)
            || i.span.file != cx.input.file
        {
            continue;
        }
        let g = graph.get_or_insert_with(|| Graph::new(cx.input));
        removed.push(m.clone());
        if g.removal_changes_program(&cx.module.name, &removed, imports) {
            removed.pop();
            continue;
        }
        let mut d = Diagnostic::warning(format!("nothing from `{m}` is used"))
            .with_code(UNUSED_IMPORT.code)
            .with_label(i.span, "unused import");
        d = match whole_line(cx.src, i.span) {
            Some(line) => d.with_help("remove the import").with_suggestion(line, ""),
            None => d.with_help("remove the import"),
        };
        out.push(with_rule_note(d, &UNUSED_IMPORT));
    }
}

/// The line of the item at `span`, with its end of line, when nothing
/// else is on it (white space and a `;` after it).
fn whole_line(src: &str, span: Span) -> Option<Span> {
    let (s, e) = (span.start as usize, span.end as usize);
    if s > e || e > src.len() || !src.is_char_boundary(s) || !src.is_char_boundary(e) {
        return None;
    }
    let line_start = src[..s].rfind('\n').map_or(0, |k| k + 1);
    if !src[line_start..s].chars().all(|c| c == ' ' || c == '\t') {
        return None;
    }
    let rest = &src.as_bytes()[e..];
    let blanks = |mut k: usize| {
        while k < rest.len() && (rest[k] == b' ' || rest[k] == b'\t') {
            k += 1;
        }
        k
    };
    let mut k = blanks(0);
    if rest.get(k) == Some(&b';') {
        k = blanks(k + 1);
    }
    let end = match rest.get(k) {
        None => e + k,
        Some(&b'\n') => e + k + 1,
        Some(&b'\r') if rest.get(k + 1) == Some(&b'\n') => e + k + 2,
        Some(_) => return None,
    };
    Some(Span::new(span.file, line_start as u32, end as u32))
}

/// The imports between the modules of the program, read from their
/// sources: what removing an import takes out of the program.
struct Graph {
    nodes: HashMap<String, Node>,
    /// The program has a Prelude, which every other module imports.
    prelude: bool,
}

struct Node {
    /// The imports it writes.
    explicit: Vec<String>,
    /// The modules it may import without writing it: the Prelude, and
    /// `Foreign` and `Std.Effect` for extern blocks and effects.
    implicit: Vec<String>,
    /// Taking it out of the program changes the program: it has an
    /// instance, a fixity declaration or a test (or it cannot be read).
    changes: bool,
}

impl Graph {
    fn new(input: &Input) -> Graph {
        let program = input.program;
        let prelude = program.modules.iter().any(|m| m.name == "Prelude");
        let mut nodes = HashMap::new();
        for m in &program.modules {
            let parsed = input.sm.get(m.file).map(|f| match m.syntax {
                Syntax::Legacy => cirkalang_syntax::parse(m.file, &f.text),
                Syntax::V2 => cirkalang_syntax::parse_v2(m.file, &f.text),
            });
            let has_impl = m.items.iter().any(|it| matches!(it, rast::Item::Impl(_)));
            let has_test = program.tests.iter().any(|t| t.module == m.name);
            let node = match parsed {
                Some((ast, errs)) if !errs.iter().any(Diagnostic::is_error) => {
                    let mut implicit = Vec::new();
                    if prelude && m.name != "Prelude" {
                        implicit.push("Prelude".to_string());
                    }
                    if any_decl(&ast.decls, &|d| matches!(d.kind, DeclKind::Extern(_))) {
                        implicit.push("Foreign".to_string());
                    }
                    if any_decl(&ast.decls, &|d| matches!(d.kind, DeclKind::Effect(_))) {
                        implicit.push(cirkalang_syntax::effect::MODULE.to_string());
                    }
                    let fixity =
                        any_decl(&ast.decls, &|d| matches!(d.kind, DeclKind::Fixity { .. }));
                    Node {
                        explicit: ast.imports.iter().map(|i| i.path.join(".")).collect(),
                        implicit,
                        changes: has_impl || has_test || fixity,
                    }
                }
                _ => Node {
                    explicit: Vec::new(),
                    implicit: Vec::new(),
                    changes: true,
                },
            };
            nodes.insert(m.name.clone(), node);
        }
        Graph { nodes, prelude }
    }

    /// Whether removing the imports of `removed` from `root` (whose
    /// imports are `imports`) takes out of the program a module that
    /// changes it. The modules that `removed` brings in are
    /// over-approximated (all the implicit imports), those that stay are
    /// under-approximated (only the implicit imports of the Prelude): when
    /// unsure, it changes it. Removing fewer imports takes out fewer
    /// modules: when removing all of `removed` does not change the
    /// program, removing some of them does not either.
    fn removal_changes_program(
        &self,
        root: &str,
        removed: &[String],
        imports: &[cirkalang_syntax::ast::Import],
    ) -> bool {
        let mut stay_roots: Vec<String> = imports
            .iter()
            .map(|i| i.path.join("."))
            .filter(|p| !removed.contains(p))
            .collect();
        if self.prelude && root != "Prelude" {
            stay_roots.push("Prelude".to_string());
        }
        let stay = self.reach(stay_roots, false);
        let brought = self.reach(removed.to_vec(), true);
        brought
            .iter()
            .any(|x| !stay.contains(x) && self.nodes.get(x).is_none_or(|n| n.changes))
    }

    /// The modules reachable from `from` by explicit imports, the implicit
    /// import of the Prelude, and with `all` the other implicit imports.
    fn reach(&self, from: Vec<String>, all: bool) -> HashSet<String> {
        let mut seen: HashSet<String> = HashSet::new();
        let mut todo: VecDeque<String> = from.into();
        while let Some(x) = todo.pop_front() {
            if !seen.insert(x.clone()) {
                continue;
            }
            let Some(n) = self.nodes.get(&x) else {
                continue;
            };
            for y in n.explicit.iter().chain(
                n.implicit
                    .iter()
                    .filter(|y| all || (self.prelude && y.as_str() == "Prelude")),
            ) {
                if !seen.contains(y) {
                    todo.push_back(y.clone());
                }
            }
        }
        seen
    }
}

/// Whether `p` holds for a declaration of `ds`, also inside `tests`
/// blocks.
fn any_decl(ds: &[Decl], p: &dyn Fn(&Decl) -> bool) -> bool {
    ds.iter().any(|d| {
        p(d) || match &d.kind {
            DeclKind::Tests(inner) => any_decl(inner, p),
            _ => false,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_line_takes_the_line_and_its_end() {
        let f = FileId(0);
        let src = "module M;\n  import A;  \nimport B; import C;\nimport D";
        let at = |s: &str| {
            let k = src.find(s).unwrap() as u32;
            Span::new(f, k, k + s.len() as u32)
        };
        let a = whole_line(src, at("import A")).unwrap();
        assert_eq!(&src[a.start as usize..a.end as usize], "  import A;  \n");
        assert_eq!(whole_line(src, at("import B")), None);
        assert_eq!(whole_line(src, at("import C")), None);
        let d = whole_line(src, at("import D")).unwrap();
        assert_eq!(&src[d.start as usize..d.end as usize], "import D");
    }

    #[test]
    fn names_at_reads_operators_in_parentheses() {
        let f = FileId(0);
        let src = "(+++) f";
        assert!(names_at(src, f, Span::new(f, 0, 5), "+++"));
        assert!(names_at(src, f, Span::new(f, 6, 7), "f"));
        assert!(!names_at(src, f, Span::new(f, 6, 7), "g"));
        assert!(!names_at(src, f, Span::DUMMY, "f"));
    }
}
