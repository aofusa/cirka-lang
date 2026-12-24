use crate::*;
use cirka_diagnostics::{Diagnostic, FileId, SourceMap, Span};
use cirkalang_resolve::{Chooser, Loader, Options, Source, Syntax, TestMode, resolve_program};
use std::collections::HashMap;

/// The Prelude of the elaborator's tests (it elaborates), in the legacy
/// syntax.
const PRELUDE: &str = r#"module Prelude

infixl 6 +, -
infixr 5 ::
infix 4 ==
infixl 1 >>=, >>

prim Int : Type
prim UInt : Type
prim Float : Type
prim Char : Type
prim String : Type
prim IO : Type -> Type
prim Unique : Type -> LType

data Bool = False | True
data Unit = MkUnit
data Nat = Z | S Nat
data Pair a b = MkPair a b
data List a = Nil | a :: List a

prim primAddInt : Int -> Int -> Int
prim primSubInt : Int -> Int -> Int
prim primEqInt : Int -> Int -> Bool
prim primPure : a -> IO a
prim primBind : IO a -> (a -> IO b) -> IO b
prim printInt : Int -> IO ()
prim unique : a -> Unique a
prim freeze : (1 u : Unique a) -> a

trait Drop (a : LType) where
  drop : (1 x : a) -> ()

prim dropFree : {a : LType} -> (1 x : a) -> ()

pure : a -> IO a
pure x = primPure x

negate : Int -> Int
negate x = primSubInt 0 x

(+) : Int -> Int -> Int
x + y = primAddInt x y

(-) : Int -> Int -> Int
x - y = primSubInt x y

(==) : Int -> Int -> Bool
x == y = primEqInt x y

(>>=) : IO a -> (a -> IO b) -> IO b
m >>= f = primBind m f

(>>) : IO a -> IO b -> IO b
m >> k = primBind m (\_ => k)
"#;

/// What the resolver needs besides [`PRELUDE`] for contracts: refinements
/// and `>` (only resolved, not elaborated).
const CONTRACTS: &str = "\ninfix 4 >\n\nprim primGtInt : Int -> Int -> Bool\nprim subsetOf : (a : Type) -> (a -> Bool) -> Type\n\n(>) : Int -> Int -> Bool\nx > y = primGtInt x y\n";

/// The library modules of the tests: name, syntax and text.
const LIB: (&str, Syntax, &str) = ("Lib", Syntax::V2, "module Lib;\nfn one() -> Int { 1 }\n");
const OTHER: (&str, Syntax, &str) = (
    "Other",
    Syntax::V2,
    "module Other;\nfn two() -> Int { 2 }\n",
);
const INST: (&str, Syntax, &str) = (
    "Inst",
    Syntax::V2,
    "module Inst;\ntrait Sh(t : Type) {\n  fn sh(t) -> Int;\n}\nimpl Sh Int {\n  fn sh(_) { 1 }\n}\n",
);
const WRAP: (&str, Syntax, &str) = (
    "Wrap",
    Syntax::V2,
    "module Wrap;\nimport Inst;\nfn three() -> Int { sh 3 }\n",
);

/// A fixity declaration, which changes how every module reads `+++`,
/// and a module that brings it in too.
const OPS: (&str, Syntax, &str) = (
    "Ops",
    Syntax::V2,
    "module Ops;\nfn (+++)(a : Int, b : Int) -> Int { a - b }\n",
);
const FIX: (&str, Syntax, &str) = ("Fix", Syntax::V2, "module Fix;\ninfixr 5 +++;\n");
const KEEP: (&str, Syntax, &str) = (
    "Keep",
    Syntax::V2,
    "module Keep;\nimport Fix;\nfn four() -> Int { 4 }\n",
);

/// Loads the modules of a test from memory, each in its syntax.
struct Libs(HashMap<String, (String, Syntax)>);

impl Libs {
    fn new(prelude: &str, libs: &[(&str, Syntax, &str)]) -> Libs {
        let mut files = HashMap::new();
        files.insert("Prelude".to_string(), (prelude.to_string(), Syntax::Legacy));
        for (name, syntax, text) in libs {
            files.insert(name.to_string(), (text.to_string(), *syntax));
        }
        Libs(files)
    }
}

impl Loader for Libs {
    fn load(&mut self, sm: &mut SourceMap, path: &[String]) -> Option<Source> {
        let (text, syntax) = self.0.get(&path.join("."))?.clone();
        let file = sm.add(format!("{}.cirka", path.join("/")), text.clone());
        Some(Source {
            file,
            text,
            syntax: Some((syntax, Chooser::Compiler)),
        })
    }
}

/// The warnings of a module.
struct Linted {
    src: String,
    file: FileId,
    syntax: Syntax,
    diags: Vec<Diagnostic>,
}

impl Linted {
    /// Each warning as its code and the text of its primary label.
    fn found(&self) -> Vec<(&str, &str)> {
        self.diags
            .iter()
            .map(|d| {
                let sp = d.primary_span().expect("a label");
                (
                    d.code.as_deref().unwrap_or(""),
                    &self.src[sp.start as usize..sp.end as usize],
                )
            })
            .collect()
    }

    /// The text after the fixes.
    fn fixed(&self) -> String {
        apply_fixes(self.syntax, self.file, &self.src, &self.diags).text
    }
}

/// Lints `src` (the module `Main`, in `syntax`) with `libs`, resolved
/// only, with `config`.
fn lint_with(
    syntax: Syntax,
    prelude: &str,
    libs: &[(&str, Syntax, &str)],
    src: &str,
    config: &Config,
) -> Linted {
    let mut sm = SourceMap::new();
    let file = sm.add("Main.cirka", src.to_string());
    let opts = Options {
        tests: TestMode::Check,
        syntax,
        ..Default::default()
    };
    let program = match resolve_program(&mut sm, file, src, &mut Libs::new(prelude, libs), &opts) {
        Ok(p) => p,
        Err(e) => panic!(
            "resolve errors: {:?}",
            e.iter().map(|d| &d.message).collect::<Vec<_>>()
        ),
    };
    let (ast, surface, errs) = cirkalang_syntax::parse_with_surface(syntax, file, src);
    assert!(errs.is_empty(), "{errs:?}");
    let input = Input {
        sm: &sm,
        file,
        syntax,
        ast: &ast,
        surface: &surface,
        program: &program,
    };
    let diags = lint(&input, config);
    for d in &diags {
        assert!(rule_of(d).is_some(), "{d:?}");
        assert_eq!(d.severity, cirka_diagnostics::Severity::Warning);
    }
    Linted {
        src: src.to_string(),
        file,
        syntax,
        diags,
    }
}

fn v2(src: &str) -> Linted {
    lint_with(Syntax::V2, PRELUDE, &[], src, &Config::default())
}

fn legacy(src: &str) -> Linted {
    lint_with(Syntax::Legacy, PRELUDE, &[], src, &Config::default())
}

#[test]
fn the_rules_have_distinct_names_and_codes_in_the_lint_range() {
    for (i, r) in RULES.iter().enumerate() {
        assert!(r.code.starts_with("W14") && r.code.len() == 5, "{r:?}");
        assert!(
            r.name.chars().all(|c| c.is_ascii_lowercase() || c == '-'),
            "{r:?}"
        );
        for s in &RULES[i + 1..] {
            assert!(r.name != s.name && r.code != s.code, "{r:?} {s:?}");
        }
        assert_eq!(rule(r.name), Some(r));
        assert_eq!(rule(r.code), Some(r));
    }
    assert_eq!(rule("no-such-rule"), None);
}

#[test]
fn unused_locals_in_the_v2_syntax() {
    let l = v2("module Main;\n\
                fn f(x : Int, y : Int) -> Int { x }\n\
                fn g(n : Int) -> Int { let k = n + 1; n }\n\
                fn h(n : Int, _m : Int) -> Int { let _j = n; n }\n");
    assert_eq!(l.found(), [("W1402", "y"), ("W1402", "k")]);
    assert_eq!(
        l.fixed(),
        "module Main;\n\
         fn f(x : Int, _y : Int) -> Int { x }\n\
         fn g(n : Int) -> Int { let _k = n + 1; n }\n\
         fn h(n : Int, _m : Int) -> Int { let _j = n; n }\n"
    );
}

#[test]
fn unused_locals_in_the_legacy_syntax() {
    let l = legacy(
        "module Main\n\nf : Int -> Int -> Int\nf x y = x\n\ng : Int -> Int\ng n = let k = n + 1 in n\n",
    );
    assert_eq!(l.found(), [("W1402", "y"), ("W1402", "k")]);
}

#[test]
fn unused_pattern_and_lambda_variables() {
    let l = v2("module Main;\n\
                fn f(xs : List Int) -> Int {\n  match xs {\n    Nil => 0;\n    y :: rest => y;\n  }\n}\n\
                fn g(n : Int) -> Int { (\\a => n) 1 }\n");
    assert_eq!(l.found(), [("W1402", "rest"), ("W1402", "a")]);
}

#[test]
fn uses_in_types_and_contracts_count() {
    // An erased parameter used only by the types, in both syntaxes.
    let l = v2("module Main;\nfn idT(erased a : Type, x : a) -> a { x }\n");
    assert!(l.diags.is_empty(), "{:?}", l.found());
    let l = legacy("module Main\n\nidT : (0 a : Type) -> a -> a\nidT a x = x\n");
    assert!(l.diags.is_empty(), "{:?}", l.found());
    // A parameter used only by the precondition.
    let prelude = format!("{PRELUDE}{CONTRACTS}");
    let l = lint_with(
        Syntax::V2,
        &prelude,
        &[],
        "module Main;\nfn dec(x : Int, y : Int) -> Int requires (y > 0) { x }\n",
        &Config::default(),
    );
    assert!(l.diags.is_empty(), "{:?}", l.found());
}

#[test]
fn uses_in_the_signatures_of_default_methods_count() {
    // The type of a later parameter.
    let l = v2("module Main;\n\
                trait Pick(a : Type) {\n  fn pick(t : Type, x : t, y : Int) -> Int { 0 }\n}\n");
    assert_eq!(l.found(), [("W1402", "x"), ("W1402", "y")]);
    // A postcondition.
    let prelude = format!("{PRELUDE}{CONTRACTS}");
    let l = lint_with(
        Syntax::V2,
        &prelude,
        &[],
        "module Main;\n\
         trait Up(a : Type) {\n  fn up(x : Int, y : Int) -> Int ensures (r => r > y) { x }\n}\n",
        &Config::default(),
    );
    assert!(l.diags.is_empty(), "{:?}", l.found());
}

#[test]
fn no_rename_to_a_name_in_use() {
    let l = v2("module Main;\nfn f(_y : Int, y : Int) -> Int { _y }\n");
    assert_eq!(l.found(), [("W1402", "y")]);
    assert!(l.diags[0].suggestions.is_empty());
    // Nor to the name of another variable, used or not.
    let l = v2("module Main;\nfn f(x : Int, _x : Int) -> Int { 0 }\n");
    assert_eq!(l.found(), [("W1402", "x")]);
    assert!(l.diags[0].suggestions.is_empty());
    assert_eq!(l.fixed(), l.src);
}

#[test]
fn shadowing_but_not_replacing() {
    let l = v2("module Main;\n\
                fn f(x : Int) -> Int { (\\x => x) 1 }\n\
                fn g(x : Int) -> Int { let x = x + 1; x }\n\
                fn h(xs : List Int, y : Int) -> Int {\n  match xs {\n    Nil => y;\n    y :: _ => y + 0;\n  }\n}\n\
                fn k(xs : List Int) -> Int {\n  match xs {\n    Nil => 0;\n    _ :: xs => k xs;\n  }\n}\n");
    assert_eq!(l.found(), [("W1404", "x"), ("W1404", "y")]);
    // The second label is the earlier variable.
    let d = &l.diags[0];
    let earlier = d.labels.iter().find(|l| !l.primary).expect("a label");
    assert_eq!(earlier.span.start, l.src.find("f(x").unwrap() as u32 + 2);
    assert!(d.suggestions.is_empty());
}

#[test]
fn unused_private_definitions() {
    let l = v2("module Main;\n\
                private fn helper(x : Int) -> Int { x }\n\
                private fn used(x : Int) -> Int { x }\n\
                private fn rec(x : Int) -> Int { rec x }\n\
                fn exported(x : Int) -> Int { x }\n\
                fn main() -> IO () { printInt (used 1) }\n");
    assert_eq!(l.found(), [("W1403", "helper"), ("W1403", "rec")]);
    assert!(l.diags.iter().all(|d| d.suggestions.is_empty()));
}

#[test]
fn unused_imports() {
    let src = "module Main;\nimport Lib;\nimport Other;\nimport Inst;\nfn main() -> IO () { printInt one }\n";
    let l = lint_with(
        Syntax::V2,
        PRELUDE,
        &[LIB, OTHER, INST],
        src,
        &Config::default(),
    );
    // `Inst` has an instance: removing it could change the program.
    assert_eq!(l.found(), [("W1401", "import Other")]);
    assert_eq!(
        l.fixed(),
        "module Main;\nimport Lib;\nimport Inst;\nfn main() -> IO () { printInt one }\n"
    );
    // An instance that another import brings in too.
    let src = "module Main;\nimport Inst;\nimport Wrap;\nfn main() -> IO () { printInt three }\n";
    let l = lint_with(Syntax::V2, PRELUDE, &[INST, WRAP], src, &Config::default());
    assert_eq!(l.found(), [("W1401", "import Inst")]);
    // `Fix` and `Keep` are each safe to remove, not both: only one is
    // reported, and the fixed text still has the fixity.
    let src = "module Main;\nimport Ops;\nimport Fix;\nimport Keep;\nfn main() -> IO () { printInt (10 +++ 3 +++ 2) }\n";
    let l = lint_with(
        Syntax::V2,
        PRELUDE,
        &[OPS, FIX, KEEP],
        src,
        &Config::default(),
    );
    assert_eq!(l.found(), [("W1401", "import Fix")]);
    assert_eq!(
        l.fixed(),
        "module Main;\nimport Ops;\nimport Keep;\nfn main() -> IO () { printInt (10 +++ 3 +++ 2) }\n"
    );
    // The legacy syntax, importing a module of the v2 syntax.
    let src = "module Main\n\nimport Lib\nimport Other\n\nmain : IO ()\nmain = printInt one\n";
    let l = lint_with(
        Syntax::Legacy,
        PRELUDE,
        &[LIB, OTHER],
        src,
        &Config::default(),
    );
    assert_eq!(l.found(), [("W1401", "import Other")]);
    assert_eq!(
        l.fixed(),
        "module Main\n\nimport Lib\n\nmain : IO ()\nmain = printInt one\n"
    );
}

#[test]
fn comments_turn_rules_off() {
    let l = v2("module Main;\n\
                -- cirka-lint: allow(unused-local)\n\
                fn f(x : Int, y : Int) -> Int { x }\n\
                fn g(x : Int, y : Int) -> Int { x }\n\
                -- cirka-lint: allow(no-such-rule)\n\
                fn h(x : Int) -> Int { x }\n");
    assert_eq!(
        l.found(),
        [
            ("W1402", "y"),
            ("W1400", "-- cirka-lint: allow(no-such-rule)")
        ]
    );
    assert!(l.diags[0].labels[0].span.start > l.src.find("fn g").unwrap() as u32);
    // Inside a definition: for that definition, not the next one.
    let l = v2("module Main;\n\
                fn f(n : Int) -> Int {\n  -- cirka-lint: allow(unused-local)\n  let k = n + 1;\n  n\n}\n\
                fn g(x : Int, y : Int) -> Int { x }\n");
    assert_eq!(l.found(), [("W1402", "y")]);
    let l = v2(
        "module Main;\n-- cirka-lint: allow-file(W1402) the parameters are for the API\nfn f(x : Int, y : Int) -> Int { x }\n",
    );
    assert!(l.diags.is_empty(), "{:?}", l.found());
    // A function of the legacy syntax is its signature and equations.
    let l = legacy(
        "module Main\n\n-- cirka-lint: allow(unused-local)\nf : Int -> Int -> Int\nf x y = x\n\ng : Int -> Int -> Int\ng x y = x\n",
    );
    assert_eq!(l.found(), [("W1402", "y")]);
    assert!(l.diags[0].labels[0].span.start > l.src.find("g x y").unwrap() as u32);
}

#[test]
fn comments_that_cannot_be_read() {
    assert_eq!(
        crate::suppress::parse_for_test(" cirka-lint: allow(unused-local, W1404) why"),
        Some(Ok((false, vec!["unused-local", "shadowing"])))
    );
    assert_eq!(
        crate::suppress::parse_for_test(" cirka-lint: allow-file(all)"),
        Some(Ok((true, vec!["all"])))
    );
    assert_eq!(crate::suppress::parse_for_test(" a comment"), None);
    assert_eq!(
        crate::suppress::parse_for_test(" cirka-linter: allow(x)"),
        None
    );
    assert!(matches!(
        crate::suppress::parse_for_test(" cirka-lint allow(unused-local)"),
        Some(Err(_))
    ));
    assert!(matches!(
        crate::suppress::parse_for_test(" cirka-lint: deny(unused-local)"),
        Some(Err(_))
    ));
    assert!(matches!(
        crate::suppress::parse_for_test(" cirka-lint: allow(unused-local"),
        Some(Err(_))
    ));
    assert_eq!(
        crate::suppress::parse_for_test(" cirka-lint: allow(nothing)"),
        Some(Err("unknown nothing".to_string()))
    );
    // `allow` after code on its line, and with nothing after it.
    let l = v2(
        "module Main;\nfn f(x : Int) -> Int { x } -- cirka-lint: allow(all)\n-- cirka-lint: allow(all)\n",
    );
    assert_eq!(
        l.found(),
        [
            ("W1400", "-- cirka-lint: allow(all)"),
            ("W1400", "-- cirka-lint: allow(all)")
        ]
    );
}

#[test]
fn config_turns_rules_off() {
    let mut config = Config::default();
    assert!(config.set("unused-local", Level::Allow));
    assert!(!config.set("no-such-rule", Level::Allow));
    assert_eq!(config.level(&UNUSED_LOCAL), Level::Allow);
    assert_eq!(config.level(&SHADOWING), Level::Warn);
    let l = lint_with(
        Syntax::V2,
        PRELUDE,
        &[],
        "module Main;\nfn f(x : Int, y : Int) -> Int { (\\x => x) y }\nfn g(z : Int) -> Int { 1 }\n",
        &config,
    );
    assert_eq!(l.found(), [("W1404", "x")]);
}

/// A warning of `rule` with the edits `edits` (byte ranges of file 0).
fn warning(code: &str, edits: &[(u32, u32, &str)]) -> Diagnostic {
    let f = FileId(0);
    let mut d = Diagnostic::warning("w")
        .with_code(code)
        .with_label(Span::new(f, edits[0].0, edits[0].1), "");
    for (s, e, r) in edits {
        d = d.with_suggestion(Span::new(f, *s, *e), *r);
    }
    d
}

#[test]
fn fixes_do_not_overlap_and_keep_the_text_parsing() {
    let f = FileId(0);
    let src = "module Main;\nfn f(x : Int) -> Int { x }\n";
    let at = |s: &str| src.find(s).unwrap() as u32;
    let x = at("x :");
    let ds = vec![
        // Renames `x`, then a fix that overlaps it.
        warning("W1402", &[(x, x + 1, "_x")]),
        warning("W1402", &[(x, x + 3, "y")]),
        // A fix that would not parse: dropped.
        warning("W1402", &[(at("{"), at("{") + 1, "")]),
        // The compiler's suggestions are not the linter's.
        warning("E1101", &[(at("Int {"), at("Int {") + 3, "Nat")]),
    ];
    let fixed = apply_fixes(Syntax::V2, f, src, &ds);
    assert_eq!(fixed.text, "module Main;\nfn f(_x : Int) -> Int { x }\n");
    assert_eq!(fixed.applied, [0]);
    assert!(parses(Syntax::V2, f, &fixed.text));
    // A text that does not parse is not changed.
    let bad = "fn f( -> Int { 1 }";
    let fixed = apply_fixes(Syntax::V2, f, bad, &[warning("W1402", &[(0, 2, "")])]);
    assert_eq!(fixed.text, bad);
    assert!(fixed.applied.is_empty());
}

#[test]
fn analyze_lints_only_programs_without_errors() {
    let run = |src: &str| {
        let mut sm = SourceMap::new();
        let file = sm.add("Main.cirka", src.to_string());
        let mut libs = Libs::new(PRELUDE, &[]);
        let a = analyze(&mut sm, file, Syntax::Legacy, &mut libs)?;
        Ok::<Vec<Diagnostic>, Vec<Diagnostic>>(lint(&a.input(&sm), &Config::default()))
    };
    let src = "main : IO ()\nmain = printInt (let k : Int = 1 in 2)\n";
    let ds = run(src).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0].code.as_deref(), Some("W1402"));
    let sp = ds[0].primary_span().unwrap();
    assert_eq!(&src[sp.start as usize..sp.end as usize], "k");
    let errs = run("main : IO ()\nmain = 1\n").expect_err("a type error");
    assert!(errs.iter().any(Diagnostic::is_error), "{errs:?}");
}

#[test]
fn erased_parameters_are_never_unused() {
    // A capability or a proof is required, not used (multiplicity 0).
    let l = v2("module Main;\n\
                fn f(erased a : Int, n : Int) -> Int { n }\n\
                fn g(a : Int, n : Int) -> Int { n }\n");
    assert_eq!(l.found(), [("W1402", "a")]);
    assert!(l.diags[0].labels[0].span.start > l.src.find("fn g").unwrap() as u32);
    let l = legacy(
        "module Main\n\nf : (0 a : Int) -> Int -> Int\nf a n = n\n\ng : (a : Int) -> Int -> Int\ng a n = n\n",
    );
    assert_eq!(l.found(), [("W1402", "a")]);
    assert!(l.diags[0].labels[0].span.start > l.src.find("g a n").unwrap() as u32);
    // The variables of a pattern in an erased column too, and a variable
    // that is not a parameter is not erased.
    let l = legacy(
        "module Main\n\nf : (0 p : Pair Int Int) -> Int -> Int\nf (MkPair a b) n = n\n\ng : Pair Int Int -> Int\ng (MkPair a b) = a\n",
    );
    assert_eq!(l.found(), [("W1402", "b")]);
}

#[test]
fn a_variable_that_takes_over_the_hidden_one_is_not_shadowing() {
    // (i) a do statement made from the hidden variable.
    let l = v2("module Main;\n\
                fn f(n : Int) -> IO () do { x <- pure n; x <- pure (x + 1); printInt x }\n");
    assert!(l.diags.is_empty(), "{:?}", l.found());
    // (ii) a lambda that is an argument of an application that uses it.
    let l = v2("module Main;\n\
                fn k(x : Int, f : Int -> IO ()) -> IO () { f x }\n\
                fn g(x : Int) -> IO () { k x (\\x => printInt x) }\n\
                fn h(x : Int) -> IO () { k 1 (\\y => printInt y) >> k x (\\x => printInt 0) }\n");
    // `\x => printInt 0` leaves its `x` unused, which is reported alone.
    assert_eq!(l.found(), [("W1402", "x")]);
    // (iii) a pattern of a match on what uses it, also through a variable.
    let l = v2("module Main;\n\
                fn f(a : Int) -> Int { match (MkPair a 1) { MkPair a b => a + b; } }\n\
                fn g(a : Int) -> Int { let p = MkPair a 1; match p { MkPair a b => a + b; } }\n");
    assert!(l.diags.is_empty(), "{:?}", l.found());
    // The legacy syntax too.
    let l = legacy(
        "module Main\n\nk : Int -> (Int -> IO ()) -> IO ()\nk x f = f x\n\ng : Int -> IO ()\ng x = k x (\\x => printInt x)\n",
    );
    assert!(l.diags.is_empty(), "{:?}", l.found());
}

#[test]
fn shadowing_that_does_not_take_over_is_still_reported() {
    // The lambda's application does not use `x`; `x` is used after it.
    let l = v2("module Main;\n\
                fn k(x : Int, f : Int -> IO ()) -> IO () { f x }\n\
                fn g(x : Int) -> IO () { k 1 (\\x => printInt x) >> printInt x }\n");
    assert_eq!(l.found(), [("W1404", "x")]);
    // The match is on something that does not use `a`.
    let l = v2("module Main;\n\
                fn f(a : Int, p : Pair Int Int) -> Int { match p { MkPair a b => a + b; } }\n\
                fn g(a : Int) -> Int { let k = 1; let k = a; k }\n");
    assert_eq!(l.found(), [("W1404", "a"), ("W1404", "k")]);
}

#[test]
fn an_unused_hidden_variable_is_reported_once() {
    // The first `k` is unused (W1402): hiding it adds nothing.
    let l = v2("module Main;\n\
                fn f(n : Int) -> Int { let k = 1; let k = n; n }\n");
    assert_eq!(l.found(), [("W1402", "k"), ("W1402", "k")]);
}

#[test]
fn the_methods_of_an_impl_follow_the_trait_signature_for_erased_parameters() {
    let l = legacy(
        "module Main\n\ntrait Tr a where\n  m : (0 n : Int) -> a -> Int\n\nimpl Tr Int where\n  m n x = x\n\n\
         trait Tr2 a where\n  m2 : Int -> a -> Int\n\nimpl Tr2 Int where\n  m2 n x = x\n",
    );
    assert_eq!(l.found(), [("W1402", "n")]);
    assert!(l.diags[0].labels[0].span.start > l.src.find("m2 n x").unwrap() as u32);
}

#[test]
fn an_older_origin_of_a_name_does_not_silence_another_variable() {
    // The `x` of the `let` is made from `c`; the `x` of the `match` is the
    // parameter, so the pattern `c` hides `c` without taking it over.
    let l = v2("module Main;\n\
                fn f(c : Int, b : Bool, x : Int) -> Int {\n  if (b) { let x = c; x } else { match x { c => c; } }\n}\n");
    assert_eq!(l.found(), [("W1404", "x"), ("W1404", "c")]);
}

// ---- the rules that read the syntax (W1405..W1408, `redundant.rs`) ----

/// The Prelude of the library, in the v2 syntax: the programs with
/// contracts elaborate over it (the elaborator needs what it declares
/// around `subsetOf`, `primRefine` and `primCoerce`, which the small
/// Prelude of these tests does not have).
const REAL_PRELUDE: &str = include_str!("../../../lib/cirkalang/core/Prelude.cirka");

/// A Prelude of the tests: its text and the syntax it is in.
type Prel<'a> = (&'a str, Syntax);

const MINI: Prel = (PRELUDE, Syntax::Legacy);
const REAL: Prel = (REAL_PRELUDE, Syntax::V2);

/// Resolves and elaborates `src` (the module `Main`, in `syntax`) over
/// `prelude`: the errors, rendered, when there are any.
fn analyze_in(prelude: Prel, syntax: Syntax, src: &str) -> Result<(), String> {
    let mut sm = SourceMap::new();
    let file = sm.add("Main.cirka", src.to_string());
    let mut libs = Libs(HashMap::from([(
        "Prelude".to_string(),
        (prelude.0.to_string(), prelude.1),
    )]));
    match analyze(&mut sm, file, syntax, &mut libs) {
        Ok(_) => Ok(()),
        Err(ds) => Err(ds
            .iter()
            .map(|d| cirka_diagnostics::render(d, &sm, cirka_diagnostics::Style::Plain))
            .collect::<Vec<_>>()
            .join("\n")),
    }
}

/// `src` must resolve and elaborate (the linter reads only such programs).
fn assert_analyzes(prelude: Prel, syntax: Syntax, src: &str) {
    if let Err(e) = analyze_in(prelude, syntax, src) {
        panic!("the program does not analyze:\n{src}\n{e}");
    }
}

/// The text after the fixes of `l`; the program and the fixed text must
/// both resolve and elaborate over `prelude`.
fn fixed_and_analyzed_in(prelude: Prel, l: &Linted) -> String {
    assert_analyzes(prelude, l.syntax, &l.src);
    let fixed = l.fixed();
    assert_analyzes(prelude, l.syntax, &fixed);
    fixed
}

fn fixed_and_analyzed(l: &Linted) -> String {
    fixed_and_analyzed_in(MINI, l)
}

/// The Prelude with what the contracts need to resolve (they are linted
/// over it; `fixed_and_analyzed_in(REAL, …)` elaborates them).
fn contracts_prelude() -> String {
    format!("{PRELUDE}{CONTRACTS}")
}

fn contracts_v2(src: &str) -> Linted {
    lint_with(
        Syntax::V2,
        &contracts_prelude(),
        &[],
        src,
        &Config::default(),
    )
}

#[test]
fn an_if_whose_condition_is_a_literal_or_whose_branches_are_the_same() {
    let l = v2("module Main;\n\
                fn a(x : Int, y : Int) -> Int { if (True) { x } else { y } }\n\
                fn b(x : Int, y : Int) -> Int { if (False) { x } else { y } }\n\
                fn c(n : Int) -> Int { if (n == 1) { n + 2 } else { n + 2 } }\n");
    assert_eq!(
        l.found(),
        [("W1405", "True"), ("W1405", "False"), ("W1405", "if")]
    );
    // No fix: the other branch may fix a type, and the condition may use
    // a linear value.
    assert!(l.diags.iter().all(|d| d.suggestions.is_empty()));
    assert_eq!(l.fixed(), l.src);
    // The branch that never runs is the second label.
    let dead = |d: &Diagnostic| {
        let s = d.labels.iter().find(|x| !x.primary).expect("a label").span;
        l.src[s.start as usize..s.end as usize].to_string()
    };
    assert_eq!(dead(&l.diags[0]), "y");
    assert_eq!(dead(&l.diags[1]), "x");
    // The legacy syntax too.
    let l = legacy("module Main\n\nf : Int -> Int -> Int\nf x y = if True then x else y\n");
    assert_eq!(l.found(), [("W1405", "True")]);
}

#[test]
fn an_if_that_decides_something_is_not_reported() {
    let l = v2("module Main;\n\
                fn a(flag : Bool, n : Int) -> Int { if (flag) { n } else { n } }\n\
                fn b(n : Int) -> Int { if (n == 1) { n } else { n + 2 } }\n\
                fn c(flag : Bool) -> Int { if (flag) { 1 } else { 2 } }\n");
    assert!(l.diags.is_empty(), "{:?}", l.found());
}

#[test]
fn requires_of_true_and_a_repeated_requires_are_deleted() {
    let l = contracts_v2(
        "module Main;\n\
         fn a(x : Int) -> Int requires (True) { x }\n\
         fn b(x : Int) -> Int requires (x > 0) requires (x > 0) { x }\n\
         fn c(x : Int) -> Int\n  requires (x > 0)\n  requires (x > 1)\n  requires (True)\n{\n  x\n}\n",
    );
    assert_eq!(
        l.found(),
        [
            ("W1406", "requires (True)"),
            ("W1406", "requires (x > 0)"),
            ("W1406", "requires (True)")
        ]
    );
    // The second `requires (x > 0)` of `b`, not the first.
    let second = l.src.find("requires (x > 0) { x }").unwrap() as u32;
    assert_eq!(l.diags[1].primary_span().unwrap().start, second);
    let fixed = fixed_and_analyzed_in(REAL, &l);
    assert_eq!(
        fixed,
        "module Main;\n\
         fn a(x : Int) -> Int { x }\n\
         fn b(x : Int) -> Int requires (x > 0) { x }\n\
         fn c(x : Int) -> Int\n  requires (x > 0)\n  requires (x > 1)\n{\n  x\n}\n"
    );
    let again = contracts_v2(&fixed);
    assert!(again.diags.is_empty(), "{:?}", again.found());
}

#[test]
fn a_trivial_refinement_and_a_repeated_one_are_only_reported() {
    let l = contracts_v2(
        "module Main;\n\
         fn a(refined(x : Int | True)) -> Int { x }\n\
         fn b(refined(x : Int | x > 0)) -> Int requires (x > 0) { x }\n\
         fn c(refined(x : Int | x > 0), y : Int) -> Int requires (y > 0) { x + y }\n\
         fn d(refined(x : Int | x > 0)) -> Int requires (x > 1) { x }\n",
    );
    assert_eq!(
        l.found(),
        [("W1406", "True"), ("W1406", "requires (x > 0)")]
    );
    assert!(l.diags.iter().all(|d| d.suggestions.is_empty()));
    assert_eq!(l.fixed(), l.src);
}

#[test]
fn contracts_of_the_legacy_syntax() {
    let l = lint_with(
        Syntax::Legacy,
        &contracts_prelude(),
        &[],
        "module Main\n\nf : Int -> Int\n  requires True\nf x = x\n\ng : {x : Int | True} -> Int\ng x = x\n",
        &Config::default(),
    );
    assert_eq!(l.found(), [("W1406", "requires True"), ("W1406", "True")]);
    assert_eq!(
        fixed_and_analyzed_in(REAL, &l),
        "module Main\n\nf : Int -> Int\nf x = x\n\ng : {x : Int | True} -> Int\ng x = x\n"
    );
}

#[test]
fn unneeded_parentheses_around_an_atom_or_parentheses() {
    let l = v2("module Main;\n\
                fn id1(x : Int) -> Int { x }\n\
                fn idb(b : Bool) -> Bool { b }\n\
                fn len(_xs : List Int) -> Int { 0 }\n\
                fn a(x : Int) -> Int { id1 (x) + (1) }\n\
                fn b(x : Int) -> Int { ((x + 1)) }\n\
                fn c() -> Int { id1 (((1))) }\n\
                fn d() -> Int { len ([1, 2]) }\n\
                fn e() -> Bool { idb (True) }\n");
    assert_eq!(
        l.found(),
        [
            ("W1407", "(x)"),
            ("W1407", "(1)"),
            ("W1407", "((x + 1))"),
            ("W1407", "(((1)))"),
            ("W1407", "([1, 2])"),
            ("W1407", "(True)")
        ]
    );
    let fixed = fixed_and_analyzed(&l);
    assert_eq!(
        fixed,
        "module Main;\n\
         fn id1(x : Int) -> Int { x }\n\
         fn idb(b : Bool) -> Bool { b }\n\
         fn len(_xs : List Int) -> Int { 0 }\n\
         fn a(x : Int) -> Int { id1 x + 1 }\n\
         fn b(x : Int) -> Int { (x + 1) }\n\
         fn c() -> Int { id1 1 }\n\
         fn d() -> Int { len [1, 2] }\n\
         fn e() -> Bool { idb True }\n"
    );
    assert!(v2(&fixed).diags.is_empty());
}

#[test]
fn unneeded_parentheses_in_the_legacy_syntax() {
    let l = legacy(
        "module Main\n\nid1 : Int -> Int\nid1 x = x\n\nf : Int -> Int\nf x = id1 (x) + (1)\n\n\
         g : Int -> Int\ng x = id1 ({- hi -} x)\n",
    );
    assert_eq!(
        l.found(),
        [
            ("W1407", "(x)"),
            ("W1407", "(1)"),
            ("W1407", "({- hi -} x)")
        ]
    );
    // The comment would go with the parentheses: no fix for that one.
    assert!(l.diags[2].suggestions.is_empty());
    let fixed = fixed_and_analyzed(&l);
    assert_eq!(
        fixed,
        "module Main\n\nid1 : Int -> Int\nid1 x = x\n\nf : Int -> Int\nf x = id1 x + 1\n\n\
         g : Int -> Int\ng x = id1 ({- hi -} x)\n"
    );
}

#[test]
fn parentheses_that_group_something_are_kept() {
    let l = contracts_v2(
        "module Main;\n\
         fn id1(x : Int) -> Int { x }\n\
         fn a(x : Int) -> Int { x - (-1) }\n\
         fn b() -> (Int, Int) { (1, 2) }\n\
         fn c() -> () { () }\n\
         fn d(y : Int) -> Int { id1(y) }\n\
         fn e(x : Int) -> Int requires (x > 0) { x }\n\
         fn f(p : Bool) -> Int { if (p) { 1 } else { 2 } }\n\
         fn g() -> Int -> Int { (+ 1) }\n\
         fn h() -> Int -> Int -> Int { (+) }\n\
         fn i(x : Int) -> Int { (x : Int) }\n\
         fn j(x : Int) -> Int { (id1 x) + 1 }\n\
         fn k(x : Int) -> Int {\n  id1 (\n    x)\n}\n",
    );
    assert!(l.diags.is_empty(), "{:?}", l.found());
}

#[test]
fn a_do_of_one_expression_where_the_type_is_known() {
    let l = v2("module Main;\n\
                fn a() -> IO () do { printInt 1 }\n\
                fn b(p : Bool) -> IO () { if (p) do { printInt 1 } else do { printInt 2 } }\n");
    assert_eq!(
        l.found(),
        [("W1408", "do"), ("W1408", "do"), ("W1408", "do")]
    );
    let fixed = fixed_and_analyzed(&l);
    assert_eq!(
        fixed,
        "module Main;\n\
         fn a() -> IO () { printInt 1 }\n\
         fn b(p : Bool) -> IO () { if (p) { printInt 1 } else { printInt 2 } }\n"
    );
    assert!(v2(&fixed).diags.is_empty());
}

#[test]
fn a_do_that_does_something_or_whose_type_is_not_known_is_kept() {
    let l = v2("module Main;\n\
                fn a() -> IO () do { printInt 1; printInt 2 }\n\
                fn b() -> IO () do { x <- pure 1; printInt x }\n\
                fn c() -> IO () { pure () >>= \\_ => do { printInt 1 } }\n\
                fn d() -> IO () { printInt 1 >> do { printInt 2 } }\n\
                fn run(a : IO ()) -> IO () { a }\n\
                fn e() -> IO () { run (do { printInt 1 }) }\n");
    assert!(l.diags.is_empty(), "{:?}", l.found());
}

#[test]
fn a_do_of_one_expression_in_the_legacy_syntax() {
    let l = legacy("module Main\n\nmain : IO ()\nmain = do\n  printInt 1\n");
    assert_eq!(l.found(), [("W1408", "do")]);
    assert_eq!(
        fixed_and_analyzed(&l),
        "module Main\n\nmain : IO ()\nmain =\n  printInt 1\n"
    );
    let l = legacy("module Main\n\nmain : IO ()\nmain = do printInt 1\n");
    assert_eq!(l.found(), [("W1408", "do")]);
    assert_eq!(
        fixed_and_analyzed(&l),
        "module Main\n\nmain : IO ()\nmain = printInt 1\n"
    );
    // Explicit braces: reported, not fixed.
    let l = legacy("module Main\n\nmain : IO ()\nmain = do { printInt 1 }\n");
    assert_eq!(l.found(), [("W1408", "do")]);
    assert!(l.diags[0].suggestions.is_empty());
    assert_eq!(l.fixed(), l.src);
}

#[test]
fn the_syntax_rules_can_be_turned_off() {
    let src = "module Main;\n\
               fn id1(x : Int) -> Int { x }\n\
               -- cirka-lint: allow(unneeded-parens)\n\
               fn f(x : Int) -> Int { id1 (x) }\n\
               fn g() -> IO () do { printInt 1 }\n";
    let l = v2(src);
    assert_eq!(l.found(), [("W1408", "do")]);
    let mut config = Config::default();
    assert!(config.set("redundant-do", Level::Allow));
    let l = lint_with(Syntax::V2, PRELUDE, &[], src, &config);
    assert!(l.diags.is_empty(), "{:?}", l.found());
}

// ---- round 2: layout, glue and the missing cases ----

#[test]
fn a_legacy_fix_that_moves_a_layout_block_is_dropped() {
    let pad = |n: usize| " ".repeat(n);
    // W1408: deleting `do ` moves the `True` that opens the `of` block.
    let src = format!(
        "module Main\n\nmain : IO ()\nmain = do case True of True => printInt 0\n{}False => printInt 1\n",
        pad(23)
    );
    let l = legacy(&src);
    assert_eq!(l.found(), [("W1408", "do")]);
    assert!(l.diags[0].suggestions.is_empty());
    assert_eq!(l.fixed(), src);
    assert_analyzes(MINI, Syntax::Legacy, &src);
    // W1407: deleting the parentheses moves the first alternative.
    let src = format!(
        "module Main\n\nf : List Int -> Int\nf m = case (m) of Nil => 0\n{}y :: _ => y\n",
        pad(18)
    );
    let l = legacy(&src);
    assert_eq!(l.found(), [("W1407", "(m)")]);
    assert!(l.diags[0].suggestions.is_empty());
    assert_eq!(l.fixed(), src);
    assert_analyzes(MINI, Syntax::Legacy, &src);
    // W1402: the rename `x` to `_x` moves it too.
    let src = format!(
        "module Main\n\nf : Int -> Int -> Int\nf a = \\x => case True of True => a\n{}False => a\n",
        pad(25)
    );
    let l = legacy(&src);
    assert_eq!(l.found(), [("W1402", "x")]);
    assert!(l.diags[0].suggestions.is_empty());
    assert_eq!(l.fixed(), src);
    assert_analyzes(MINI, Syntax::Legacy, &src);
}

#[test]
fn a_legacy_fix_on_a_line_without_a_later_block_is_kept() {
    // No block opens after the edit: the lambda, and a `let` whose first
    // token is the renamed variable itself.
    let l = legacy("module Main\n\nf : Int -> Int -> Int\nf a = \\x => a\n");
    assert_eq!(l.found(), [("W1402", "x")]);
    assert_eq!(
        fixed_and_analyzed(&l),
        "module Main\n\nf : Int -> Int -> Int\nf a = \\_x => a\n"
    );
    let l = legacy("module Main\n\ng : Int -> Int\ng n = let k = n + 1 in n\n");
    assert_eq!(l.found(), [("W1402", "k")]);
    assert_eq!(
        fixed_and_analyzed(&l),
        "module Main\n\ng : Int -> Int\ng n = let _k = n + 1 in n\n"
    );
    // A block that opens on the next line is not moved by an edit here.
    let l = legacy(
        "module Main\n\nf : Int -> Int -> Int\nf a = \\x => case True of\n  True => a\n  False => a\n",
    );
    assert_eq!(l.found(), [("W1402", "x")]);
    assert_eq!(
        fixed_and_analyzed(&l),
        "module Main\n\nf : Int -> Int -> Int\nf a = \\_x => case True of\n  True => a\n  False => a\n"
    );
}

#[test]
fn ifs_with_holes_are_not_reported_and_legacy_equal_branches_are() {
    let l = v2("module Main;\n\
                fn a(n : Int) -> Int { if (?h) { n } else { n } }\n\
                fn b(n : Int) -> Int { if (n == 1) { ?h } else { ?h } }\n");
    assert!(l.diags.is_empty(), "{:?}", l.found());
    let l = legacy("module Main\n\nf : Int -> Int\nf e = if e == 1 then e else e\n");
    assert_eq!(l.found(), [("W1405", "if")]);
    assert_eq!(l.fixed(), l.src);
}

#[test]
fn repeated_requires_in_the_legacy_syntax_and_around_comments() {
    let prelude = contracts_prelude();
    let l = lint_with(
        Syntax::Legacy,
        &prelude,
        &[],
        "module Main\n\nf : (x : Int) -> Int\n  requires x > 0\n  requires x > 0\nf x = x\n",
        &Config::default(),
    );
    assert_eq!(l.found(), [("W1406", "requires x > 0")]);
    assert_eq!(
        fixed_and_analyzed_in(REAL, &l),
        "module Main\n\nf : (x : Int) -> Int\n  requires x > 0\nf x = x\n"
    );
    // On the line of the signature.
    let l = lint_with(
        Syntax::Legacy,
        &prelude,
        &[],
        "module Main\n\nf : (x : Int) -> Int requires x > 0 requires x > 0\nf x = x\n",
        &Config::default(),
    );
    assert_eq!(l.found(), [("W1406", "requires x > 0")]);
    assert_eq!(
        fixed_and_analyzed_in(REAL, &l),
        "module Main\n\nf : (x : Int) -> Int requires x > 0\nf x = x\n"
    );
    // A comment between two clauses stays.
    let l = contracts_v2(
        "module Main;\n\
         fn c(x : Int) -> Int\n  requires (x > 0)\n  -- the same again\n  requires (x > 0)\n{\n  x\n}\n",
    );
    assert_eq!(l.found(), [("W1406", "requires (x > 0)")]);
    assert_eq!(
        fixed_and_analyzed_in(REAL, &l),
        "module Main;\n\
         fn c(x : Int) -> Int\n  requires (x > 0)\n  -- the same again\n{\n  x\n}\n"
    );
    // The next clause is not glued to the type.
    let l = contracts_v2(
        "module Main;\nfn f(x : Int) -> Int requires (True)ensures (r => r > 0) { x }\n",
    );
    assert_eq!(l.found(), [("W1406", "requires (True)")]);
    assert_eq!(
        fixed_and_analyzed_in(REAL, &l),
        "module Main;\nfn f(x : Int) -> Int ensures (r => r > 0) { x }\n"
    );
}

#[test]
fn parentheses_before_a_colon_an_arrow_or_a_token_are_kept() {
    let l = v2("module Main;\n\
                fn id1(x : Int) -> Int { x }\n\
                fn g(h : (Int) -> Int) -> Int { h 1 }\n\
                fn f(x : Int) -> Int { (x)+1 }\n\
                fn s(x : Int) -> Int -> Int { (x +) }\n\
                fn k(x : Int) -> Int {\n  id1 (\n    -- a comment\n    x)\n}\n\
                fn t[implicit a : Type](_u : ((a) : Type) -> a) -> Int { 0 }\n");
    assert!(l.diags.is_empty(), "{:?}", l.found());
}

#[test]
fn parentheses_around_a_type_and_a_hole_are_reported() {
    let l = v2("module Main;\nfn t(erased _a : (Type)) -> Int { 0 }\n");
    assert_eq!(l.found(), [("W1407", "(Type)")]);
    assert_eq!(
        fixed_and_analyzed(&l),
        "module Main;\nfn t(erased _a : Type) -> Int { 0 }\n"
    );
    // A hole does not elaborate: only the text is checked.
    let l =
        v2("module Main;\nfn id1(x : Int) -> Int { x }\nfn h(n : Int) -> Int { id1 (?h) + n }\n");
    assert_eq!(l.found(), [("W1407", "(?h)")]);
    assert_eq!(
        l.fixed(),
        "module Main;\nfn id1(x : Int) -> Int { x }\nfn h(n : Int) -> Int { id1 ?h + n }\n"
    );
}

#[test]
fn a_do_of_one_expression_in_a_match_a_let_and_a_test() {
    let l = v2("module Main;\n\
                fn a(p : Bool) -> IO () { match p { True => do { printInt 0 }; False => do { printInt 1 }; } }\n\
                fn b(n : Int) -> IO () { let k = n; do { printInt k } }\n\
                test \"t\" do { printInt 1 }\n");
    assert_eq!(
        l.found(),
        [
            ("W1408", "do"),
            ("W1408", "do"),
            ("W1408", "do"),
            ("W1408", "do")
        ]
    );
    assert_eq!(
        fixed_and_analyzed(&l),
        "module Main;\n\
         fn a(p : Bool) -> IO () { match p { True => { printInt 0 }; False => { printInt 1 }; } }\n\
         fn b(n : Int) -> IO () { let k = n; { printInt k } }\n\
         test \"t\" { printInt 1 }\n"
    );
}
