//! cirkalang-lint: the linter of CirkaLang (FEAT-0310, ADR-190..193,
//! docs/design/cirkalang/lint.md).
//!
//! It reads a module that resolves and elaborates without errors
//! ([`analyze`]) and warns about code that compiles but is probably not
//! what was meant: an import, a local variable or a private definition
//! that nothing uses, a local variable that hides another one, an `if`
//! whose branch never runs, a condition that asks for nothing, parentheses
//! that group nothing, a `do` around one expression. Each rule
//! ([`RULES`]) has a stable name and a code (`W1400`..`W1499`), and is on
//! or off by its [`Level`]. A warning carries an exact edit
//! ([`cirka_diagnostics::Suggestion`]) when applying it cannot change the
//! meaning of the program, so that an agent can fix it in one step;
//! [`apply_fixes`] applies all of them in a file at once.
//!
//! The rules never guess: when a rule cannot tell that a name is unused
//! (a use it cannot see, a generated name), it says nothing. Every use
//! counts, at run time or not: in types and proofs (multiplicity 0), in
//! `requires` and `ensures`, in instances and in tests.
//!
//! A comment turns a rule off: `-- cirka-lint: allow(unused-local)` on
//! its own line before a definition or an import, for that item, and
//! `-- cirka-lint: allow-file(unused-local)` anywhere, for the file
//! (both syntaxes).
//!
//! The crate depends only on the front end (`cirka` runs it as
//! `cirka lint`); a language server can call it directly.

mod fix;
mod redundant;
mod rules;
mod suppress;
mod walk;

pub use fix::{Fixed, apply_fixes, parses};

use cirka_diagnostics::{Diagnostic, FileId, SourceMap};
use cirkalang_resolve::rast;
use cirkalang_resolve::{Loader, Syntax, TestMode};
use cirkalang_syntax::{Surface, ast};

/// Whether a rule reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// Off.
    Allow,
    /// Reported as a warning.
    Warn,
}

/// A rule of the linter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rule {
    /// Its stable name (kebab-case), used in `cirka-lint` comments.
    pub name: &'static str,
    /// Its code, in `W1400`..`W1499`.
    pub code: &'static str,
    /// Its level when nothing changes it.
    pub default: Level,
    /// What it reports, in one line.
    pub summary: &'static str,
}

/// A `cirka-lint` comment that the linter cannot read: a rule it does not
/// know, a form it does not know, or nothing for it to apply to.
pub const LINT_COMMENT: Rule = Rule {
    name: "lint-comment",
    code: "W1400",
    default: Level::Warn,
    summary: "a `cirka-lint` comment that the linter cannot read",
};

/// An import from which the module uses nothing.
pub const UNUSED_IMPORT: Rule = Rule {
    name: "unused-import",
    code: "W1401",
    default: Level::Warn,
    summary: "an import from which the module uses nothing",
};

/// A local variable that nothing uses (a name starting with `_` is not
/// reported).
pub const UNUSED_LOCAL: Rule = Rule {
    name: "unused-local",
    code: "W1402",
    default: Level::Warn,
    summary: "a local variable that nothing uses",
};

/// A private definition that nothing uses.
pub const UNUSED_PRIVATE: Rule = Rule {
    name: "unused-private",
    code: "W1403",
    default: Level::Warn,
    summary: "a private definition that nothing uses",
};

/// A local variable that hides another one of the same name.
pub const SHADOWING: Rule = Rule {
    name: "shadowing",
    code: "W1404",
    default: Level::Warn,
    summary: "a local variable that hides another one of the same name",
};

/// An `if` branch that never runs, or two branches that are the same.
pub const UNREACHABLE_BRANCH: Rule = Rule {
    name: "unreachable-branch",
    code: "W1405",
    default: Level::Warn,
    summary: "an `if` whose condition is `True` or `False`, or whose branches are the same",
};

/// A `requires` or a refinement that asks for nothing or repeats another.
pub const TRIVIAL_CONTRACT: Rule = Rule {
    name: "trivial-contract",
    code: "W1406",
    default: Level::Warn,
    summary: "a `requires` or a refinement that is `True`, or that repeats another condition",
};

/// Parentheses that group nothing.
pub const UNNEEDED_PARENS: Rule = Rule {
    name: "unneeded-parens",
    code: "W1407",
    default: Level::Warn,
    summary: "parentheses around an atom, or around other parentheses",
};

/// A `do` block of one expression where the type is known without it.
pub const REDUNDANT_DO: Rule = Rule {
    name: "redundant-do",
    code: "W1408",
    default: Level::Warn,
    summary: "a `do` block of a single expression",
};

/// Every rule, in the order of their codes.
pub const RULES: &[Rule] = &[
    LINT_COMMENT,
    UNUSED_IMPORT,
    UNUSED_LOCAL,
    UNUSED_PRIVATE,
    SHADOWING,
    UNREACHABLE_BRANCH,
    TRIVIAL_CONTRACT,
    UNNEEDED_PARENS,
    REDUNDANT_DO,
];

/// The rule named `name`, or whose code is `name`.
pub fn rule(name: &str) -> Option<&'static Rule> {
    RULES.iter().find(|r| r.name == name || r.code == name)
}

/// The rule that reported `d`; `None` for a diagnostic of the compiler.
pub fn rule_of(d: &Diagnostic) -> Option<&'static Rule> {
    let code = d.code.as_deref()?;
    RULES.iter().find(|r| r.code == code)
}

/// The levels of the rules: their defaults, unless changed.
#[derive(Clone, Debug, Default)]
pub struct Config {
    levels: Vec<(&'static str, Level)>,
}

impl Config {
    /// Sets the level of the rule named `name` (or of code `name`); false
    /// when there is no such rule.
    pub fn set(&mut self, name: &str, level: Level) -> bool {
        let Some(r) = rule(name) else {
            return false;
        };
        self.levels.retain(|(n, _)| *n != r.name);
        self.levels.push((r.name, level));
        true
    }

    /// The level of `r`.
    pub fn level(&self, r: &Rule) -> Level {
        self.levels
            .iter()
            .find(|(n, _)| *n == r.name)
            .map_or(r.default, |(_, l)| *l)
    }
}

/// A module to lint: the root module of a resolved program, with the AST
/// and the surface (comments) of its file.
pub struct Input<'a> {
    /// The sources of the program (all its modules).
    pub sm: &'a SourceMap,
    /// The file of the module.
    pub file: FileId,
    /// The syntax it is read in.
    pub syntax: Syntax,
    /// Its AST, as parsed (before the expansions of name resolution).
    pub ast: &'a ast::Module,
    pub surface: &'a Surface,
    /// The program, resolved with the Prelude (as [`analyze`] does) and
    /// with its tests kept ([`TestMode::Check`]): the uses in tests count.
    pub program: &'a rast::Program,
}

/// A module that resolves and elaborates without errors, ready to lint
/// ([`Analysis::input`]).
pub struct Analysis {
    pub file: FileId,
    pub syntax: Syntax,
    pub ast: ast::Module,
    pub surface: Surface,
    pub program: rast::Program,
    /// The warnings of the compiler (not the linter's).
    pub warnings: Vec<Diagnostic>,
}

impl Analysis {
    /// The module to lint; `sm` holds the sources the analysis read.
    pub fn input<'a>(&'a self, sm: &'a SourceMap) -> Input<'a> {
        Input {
            sm,
            file: self.file,
            syntax: self.syntax,
            ast: &self.ast,
            surface: &self.surface,
            program: &self.program,
        }
    }
}

/// Resolves and elaborates the module in `file` (added to `sm`), read in
/// `syntax`, with its imports from `loader` and its tests: the linter
/// reads only programs without errors, so that it never reports what an
/// error explains. The errors (with the warnings) when there are any.
pub fn analyze(
    sm: &mut SourceMap,
    file: FileId,
    syntax: Syntax,
    loader: &mut dyn Loader,
) -> Result<Analysis, Vec<Diagnostic>> {
    let Some(text) = sm.get(file).map(|f| f.text.clone()) else {
        return Err(vec![Diagnostic::ice(
            "the file to lint is not in the source map",
        )]);
    };
    let opts = cirkalang_resolve::Options {
        tests: TestMode::Check,
        syntax,
        ..Default::default()
    };
    let program = cirkalang_resolve::resolve_program(sm, file, &text, loader, &opts)?;
    let el = cirkalang_elab::elaborate_in(&program, sm, false);
    let (errors, warnings): (Vec<Diagnostic>, Vec<Diagnostic>) =
        el.diags.into_iter().partition(Diagnostic::is_error);
    if !errors.is_empty() || el.program.is_none() {
        let mut all = errors;
        all.extend(warnings);
        return Err(all);
    }
    let (ast, surface, errs) = cirkalang_syntax::parse_with_surface(syntax, file, &text);
    if errs.iter().any(Diagnostic::is_error) {
        return Err(errs);
    }
    Ok(Analysis {
        file,
        syntax,
        ast,
        surface,
        program,
        warnings,
    })
}

/// The warnings of the rules that `config` turns on for the module of
/// `input`, in the order of the source, without those that its
/// `cirka-lint` comments turn off.
pub fn lint(input: &Input, config: &Config) -> Vec<Diagnostic> {
    let Some(src) = input.sm.get(input.file).map(|f| f.text.as_str()) else {
        return Vec::new();
    };
    let Some(module) = input.program.modules.iter().find(|m| m.file == input.file) else {
        return Vec::new();
    };
    let walk = walk::walk(input.program, module, src, input.file);
    let cx = rules::Cx {
        input,
        src,
        module,
        walk: &walk,
    };
    let mut out = Vec::new();
    rules::unused_imports(&cx, &mut out);
    rules::unused_locals(&cx, &mut out);
    rules::unused_private(&cx, &mut out);
    rules::shadowing(&cx, &mut out);
    redundant::run(&cx, &mut out);
    let (allowed, comments) = suppress::collect(input, src);
    out.extend(comments);
    if input.syntax == Syntax::Legacy {
        fix::drop_layout_breaking_fixes(src, &input.surface.tokens, &mut out);
    }
    out.retain(|d| {
        rule_of(d).is_some_and(|r| config.level(r) == Level::Warn && !allowed.silences(r, d))
    });
    out.sort_by_key(|d| d.primary_span().map(|s| (s.start, s.end)));
    cirka_diagnostics::dedup(&mut out);
    out
}

/// The note of every warning of `r`: which rule it is and how to turn it
/// off.
fn with_rule_note(d: Diagnostic, r: &Rule) -> Diagnostic {
    d.with_note(format!(
        "`{}` is on by default; `-- cirka-lint: allow({})` on the line before the definition turns it off there",
        r.name, r.name
    ))
}

#[cfg(test)]
mod tests;
