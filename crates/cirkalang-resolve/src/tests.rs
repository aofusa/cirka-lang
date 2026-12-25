use crate::*;
use std::collections::HashMap;

/// The options of resolving the programs of these tests in the legacy
/// syntax, which they are written in: chosen, not left to the default
/// syntax (FEAT-0307).
fn legacy() -> Options {
    Options {
        syntax: Syntax::Legacy,
        ..Default::default()
    }
}

fn run(files: &[(&str, &str)], root: &str) -> Result<(Program, SourceMap), String> {
    let mut map: HashMap<String, String> = files
        .iter()
        .map(|(n, t)| (n.to_string(), t.to_string()))
        .collect();
    let text = map.remove(root).unwrap();
    let mut sm = SourceMap::new();
    let id = sm.add(format!("{root}.cirka"), text.clone());
    let mut loader = MemLoader(map);
    match resolve_program(&mut sm, id, &text, &mut loader, &legacy()) {
        Ok(p) => Ok((p, sm)),
        Err(errs) => Err(errs
            .iter()
            .map(|e| format!("{}: {}", e.code.clone().unwrap_or_default(), e.message))
            .collect::<Vec<_>>()
            .join("\n")),
    }
}

const PRELUDE: &str = "
infixl 6 +, -
infixl 7 *
infixr 5 ::
infix 4 ==
prim Int : Type
prim primAdd : Int -> Int -> Int
negate : Int -> Int
negate x = x
(+) : Int -> Int -> Int
x + y = primAdd x y
(-) : Int -> Int -> Int
x - y = x
(*) : Int -> Int -> Int
x * y = x
(==) : Int -> Int -> Int
x == y = x
data List a = Nil | a :: List a
private secret : Int
secret = 1
";

#[test]
fn resolves_operators_by_fixity() {
    let (p, _) = run(
        &[
            ("Prelude", PRELUDE),
            ("Main", "f : Int -> Int\nf x = - x * 2 + 3 == x\ng : List Int\ng = 1 :: 2 :: Nil\nh : Int -> Int\nh = (+ 1)\n"),
        ],
        "Main",
    )
    .unwrap();
    let out = print::print_module(&p, "Main");
    assert_eq!(
        out,
        "(def Main.f : (-> Prelude.Int Prelude.Int)
    (x) = (Prelude.== (Prelude.+ (Prelude.negate (Prelude.* 'x 2)) 3) 'x))
(def Main.g : (Prelude.List Prelude.Int)
    () = (Prelude.:: 1 (Prelude.:: 2 Prelude.Nil)))
(def Main.h : (-> Prelude.Int Prelude.Int)
    () = (\\ (sec$1) (Prelude.+ 'sec$1 1)))
"
    );
}

#[test]
fn auto_binds_implicits_and_scopes_locals() {
    let (p, _) = run(
        &[
            ("Prelude", PRELUDE),
            ("Main", "map : (a -> b) -> List a -> List b\nmap f Nil = Nil\nmap f (x :: xs) = let y = f x\n                      in y :: map f xs\n"),
        ],
        "Main",
    )
    .unwrap();
    let out = print::print_module(&p, "Main");
    assert!(out.starts_with("(def Main.map : (-> {0 a : _} (-> {0 b : _} (-> (-> 'a 'b) (-> (Prelude.List 'a) (Prelude.List 'b)))))"), "{out}");
    assert!(
        out.contains(
            "((Prelude.:: x xs) 'f) = (let ((y = ('f 'x))) (Prelude.:: 'y (Main.map 'f 'xs)))"
        ) || out.contains(
            "(f (Prelude.:: x xs)) = (let ((y = ('f 'x))) (Prelude.:: 'y (Main.map 'f 'xs))))"
        ),
        "{out}"
    );
}

#[test]
fn reports_name_errors() {
    let e = run(
        &[
            ("Prelude", PRELUDE),
            ("Main", "f : Int\nf = y\ng : Int\ng = Prelude.secret\n"),
        ],
        "Main",
    )
    .unwrap_err();
    assert!(e.contains("E1101: `y` is not defined"), "{e}");
    assert!(e.contains("E1106: `Prelude.secret` is private"), "{e}");
    let e = run(
        &[
            ("Prelude", PRELUDE),
            ("Main", "f : Int\nf = 1\nf : Int\ng = 2\nh : Int\n"),
        ],
        "Main",
    )
    .unwrap_err();
    assert!(
        e.contains("E1103")
            && e.contains("E1107: `g` has no type signature")
            && e.contains("E1107: `h` has a signature but no definition"),
        "{e}"
    );
    let e = run(
        &[
            ("Prelude", PRELUDE),
            ("Main", "import A\nf : Int\nf = 1\n"),
            ("A", "import Main\n"),
        ],
        "Main",
    )
    .unwrap_err();
    assert!(e.contains("E1105: import cycle"), "{e}");
    let e = run(&[("Prelude", PRELUDE), ("Main", "import Nope\n")], "Main").unwrap_err();
    assert!(e.contains("E1104: module `Nope` not found"), "{e}");
    let e = run(
        &[
            ("Prelude", PRELUDE),
            ("Main", "f : Int -> Int\nf x = x == x == x\n"),
        ],
        "Main",
    )
    .unwrap_err();
    assert!(e.contains("E1111"), "{e}");
}

#[test]
fn ambiguity_and_qualified_names() {
    let files = [
        ("Prelude", PRELUDE),
        ("A", "x : Int\nx = 1\n"),
        ("B", "x : Int\nx = 2\n"),
        (
            "Main",
            "import A\nimport B\nf : Int\nf = x\ng : Int\ng = A.x + B.x\n",
        ),
    ];
    let e = run(&files, "Main").unwrap_err();
    assert!(e.contains("E1102: `x` is ambiguous"), "{e}");
    let ok = [
        ("Prelude", PRELUDE),
        ("A", "x : Int\nx = 1\n"),
        ("B", "x : Int\nx = 2\n"),
        (
            "Main",
            "import A\nimport B\nx : Int\nx = 3\ng : Int\ng = A.x + B.x + x\n",
        ),
    ];
    let (p, _) = run(&ok, "Main").unwrap();
    let out = print::print_module(&p, "Main");
    assert!(
        out.contains("(Prelude.+ (Prelude.+ A.x B.x) Main.x)"),
        "{out}"
    );
    // Dependency order: Prelude, A, B, Main.
    let names: Vec<&str> = p.modules.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["Prelude", "A", "B", "Main"]);
}

const TEST_PRELUDE: &str = "
prim Int : Type
prim String : Type
prim Bool : Type
prim IO : Type -> Type
prim argCount : IO Int
prim getArg : Int -> IO String
prim strEq : String -> String -> Bool
prim putStrLn : String -> IO ()
prim pure : a -> IO a
prim exit : Int -> IO a
prim (==) : Int -> Int -> Bool
";

fn run_tests(files: &[(&str, &str)], mode: TestMode) -> Result<Program, String> {
    let mut map: HashMap<String, String> = files
        .iter()
        .map(|(n, t)| (n.to_string(), t.to_string()))
        .collect();
    let text = map.remove("Main").unwrap();
    let mut sm = SourceMap::new();
    let id = sm.add("Main.cirka".to_string(), text.clone());
    let opts = Options {
        tests: mode,
        ..legacy()
    };
    resolve_program(&mut sm, id, &text, &mut MemLoader(map), &opts).map_err(|errs| {
        errs.iter()
            .map(|e| format!("{}: {}", e.code.clone().unwrap_or_default(), e.message))
            .collect::<Vec<_>>()
            .join("\n")
    })
}

#[test]
fn collects_tests_of_all_modules_and_generates_main() {
    let files = [
        ("Prelude", TEST_PRELUDE),
        (
            "Lib",
            "module Lib\nprivate k : Int\nk = 1\ntest \"lib\" = pure ()\n",
        ),
        (
            "Main",
            "import Lib\nmain : IO ()\nmain = pure ()\ntest \"main\" = pure ()\n",
        ),
    ];
    let p = run_tests(&files, TestMode::Strip).unwrap();
    assert!(p.tests.is_empty());
    assert_eq!(p.info(p.main.unwrap()).name, "main");
    let p = run_tests(&files, TestMode::Check).unwrap();
    let names: Vec<(&str, &str)> = p
        .tests
        .iter()
        .map(|t| (t.module.as_str(), t.name.as_str()))
        .collect();
    assert_eq!(names, [("Lib", "lib"), ("Main", "main")]);
    assert_eq!(p.info(p.main.unwrap()).name, "main");
    let p = run_tests(&files, TestMode::Run).unwrap();
    let m = p.info(p.main.unwrap());
    assert_eq!((m.module.as_str(), m.name.as_str()), ("Main", "main$test"));
    // The test main refers to the private test definitions of `Lib`.
    let main_def = p
        .modules
        .iter()
        .flat_map(|m| &m.items)
        .find_map(|it| match it {
            Item::Def(d) if Some(d.name) == p.main => Some(d),
            _ => None,
        })
        .unwrap();
    let mut uses = Vec::new();
    global_uses(&main_def.clauses[0].rhs, &mut uses);
    for t in &p.tests {
        assert!(uses.iter().any(|(g, _)| *g == t.def), "{}", t.name);
    }
}

#[test]
fn test_only_names_are_rejected_outside_tests() {
    let files = [
        ("Prelude", TEST_PRELUDE),
        (
            "Main",
            "main : IO ()\nmain = pure ()\nf : Int\nf = h\ntests where\n  h : Int\n  h = 1\n",
        ),
    ];
    let e = run_tests(&files, TestMode::Check).unwrap_err();
    assert!(e.contains("E1113"), "{e}");
    // In normal builds the name does not exist at all.
    let e = run_tests(&files, TestMode::Strip).unwrap_err();
    assert!(e.contains("E1101"), "{e}");
}

/// `import M (x, (+))` makes only the listed names visible unqualified;
/// `M.y` stays available, and the names must exist and be public.
#[test]
fn import_lists() {
    const A: &str = "infixl 6 +.\nx : Int\nx = 1\ny : Int\ny = 2\n(+.) : Int -> Int -> Int\na +. b = a\nprivate z : Int\nz = 3\n";
    let ok = [
        ("Prelude", PRELUDE),
        ("A", A),
        (
            "Main",
            "import A (x, (+.))\ny : Int\ny = 5\nf : Int\nf = x +. y +. A.y\n",
        ),
    ];
    let (p, _) = run(&ok, "Main").unwrap();
    let out = print::print_module(&p, "Main");
    assert!(out.contains("(A.+. (A.+. A.x Main.y) A.y)"), "{out}");
    // An alias with a list: `X.name` and the listed names.
    let alias = [
        ("Prelude", PRELUDE),
        ("A", A),
        ("Main", "import A as X (x)\nf : Int\nf = x + X.y\n"),
    ];
    run(&alias, "Main").unwrap();
    // An alias that is the module's own name qualifies as that alias
    // (BUG-0192), and still hides the unqualified names.
    let own = [
        ("Prelude", PRELUDE),
        ("A", A),
        ("Main", "import A as A\nf : Int\nf = A.x + A.y\n"),
    ];
    run(&own, "Main").unwrap();
    let e = run(
        &[
            ("Prelude", PRELUDE),
            ("A", A),
            ("Main", "import A as A\nf : Int\nf = x\n"),
        ],
        "Main",
    )
    .unwrap_err();
    assert!(e.contains("E1101: `x` is not defined"), "{e}");
    // Unlisted names are not visible unqualified, nor `A.y` with an alias.
    let e = run(
        &[
            ("Prelude", PRELUDE),
            ("A", A),
            ("Main", "import A (x)\nf : Int\nf = y\n"),
        ],
        "Main",
    )
    .unwrap_err();
    assert!(e.contains("E1101: `y` is not defined"), "{e}");
    let e = run(
        &[
            ("Prelude", PRELUDE),
            ("A", A),
            ("Main", "import A as X (x)\nf : Int\nf = A.y\n"),
        ],
        "Main",
    )
    .unwrap_err();
    assert!(e.contains("E1101: module `A` is not imported"), "{e}");
    let e = run(
        &[
            ("Prelude", PRELUDE),
            ("A", A),
            ("Main", "import A (w, z)\nf : Int\nf = 1\n"),
        ],
        "Main",
    )
    .unwrap_err();
    assert!(e.contains("E1101: `w` is not defined in module `A`"), "{e}");
    assert!(e.contains("E1106: `A.z` is private"), "{e}");
}

/// `private` constructors (spec-v0.0.6.md §2): the type and the public
/// constructors are visible elsewhere; the private ones only in their
/// module, in expressions and in patterns.
#[test]
fn private_constructors() {
    const A: &str = "module A
data T = private MkT Int | Pub
data L : Type where
  private MkL : Int -> L
  Shown : L
mk : Int -> T
mk n = MkT n
get : T -> Int
get t = case t of
  MkT n => n
  Pub => 0
";
    let ok = run(
        &[
            ("Prelude", PRELUDE),
            ("A", A),
            (
                "Main",
                "import A\nf : A.T\nf = A.mk (A.get A.Pub)\ng : L\ng = Shown\n",
            ),
        ],
        "Main",
    );
    assert!(ok.is_ok(), "{}", ok.err().unwrap_or_default());
    let e = run(
        &[
            ("Prelude", PRELUDE),
            ("A", A),
            (
                "Main",
                "import A\nf : T\nf = MkT 1\ng : T -> Int\ng t = case t of\n  A.MkT n => n\n  _ => 0\nh : L\nh = A.MkL 2\n",
            ),
        ],
        "Main",
    )
    .unwrap_err();
    assert_eq!(
        e,
        "E1106: `A.MkT` is private\nE1106: `A.MkT` is private\nE1106: `A.MkL` is private"
    );
}

/// A loader whose `Prelude` and `Std.*` modules are libraries in the
/// legacy syntax, which their texts in these tests are written in
/// (whatever [`LIBRARY_SYNTAX`] is, FEAT-0307).
struct LibLoader(MemLoader);

impl Loader for LibLoader {
    fn load(&mut self, sm: &mut SourceMap, path: &[String]) -> Option<Source> {
        let src = self.0.load(sm, path)?;
        let library = path == ["Prelude"] || path.first().is_some_and(|m| m == "Std");
        Some(Source {
            syntax: library.then_some((Syntax::Legacy, Chooser::Compiler)),
            ..src
        })
    }
}

/// Resolves the program of `files` whose root is `Main`, in the v2 syntax.
fn run_v2(files: &[(&str, &str)], lib_prelude: bool) -> Result<Program, Vec<Diagnostic>> {
    let mut map: HashMap<String, String> = files
        .iter()
        .map(|(n, t)| (n.to_string(), t.to_string()))
        .collect();
    let text = map.remove("Main").unwrap();
    let mut sm = SourceMap::new();
    let id = sm.add("Main.cirka".to_string(), text.clone());
    let opts = Options {
        syntax: Syntax::V2,
        ..Default::default()
    };
    if lib_prelude {
        resolve_program(&mut sm, id, &text, &mut LibLoader(MemLoader(map)), &opts)
    } else {
        resolve_program(&mut sm, id, &text, &mut MemLoader(map), &opts)
    }
}

#[test]
fn parses_each_module_in_its_syntax() {
    // FEAT-0304: the program in the v2 syntax imports a module of its own
    // (in the same syntax) and the Prelude, a library in the legacy syntax.
    let files = [
        ("Prelude", PRELUDE),
        ("Util", "module Util;\nfn twice(x : Int) -> Int { x + x }"),
        (
            "Main",
            "import Util;\nfn main() -> List Int { twice (1 + 2) :: Nil }",
        ),
    ];
    let p = run_v2(&files, true).unwrap_or_else(|e| panic!("{e:?}"));
    let out = print::print_module(&p, "Main");
    assert!(out.contains("Util.twice"), "{out}");
    assert!(out.contains("Prelude.+"), "{out}");
    // Without what the loader knows, the Prelude is read in the syntax of
    // the program, where it is not valid: one E1011 names its syntax
    // (FEAT-0306).
    let errs = run_v2(&files, false).unwrap_err();
    assert!(
        errs.iter().any(|e| e.code.as_deref() == Some("E1011")),
        "{errs:?}"
    );
}

/// The errors of resolving `files` (with `Main`) in the v2 syntax, with
/// the [`PRELUDE`] as a library in the legacy syntax.
fn v2_errors(files: &[(&str, &str)]) -> Vec<Diagnostic> {
    let mut all = vec![("Prelude", PRELUDE)];
    all.extend_from_slice(files);
    run_v2(&all, true).err().unwrap_or_default()
}

/// The labels of `d`: whether each is primary, and its message.
fn labels(d: &Diagnostic) -> Vec<(bool, &str)> {
    d.labels
        .iter()
        .map(|l| (l.primary, l.message.as_str()))
        .collect()
}

#[test]
fn v2_foreign_type_names_drop_the_type_variable_help() {
    // FEAT-0306: `i32` is not a type variable to declare but `Int`, with the
    // edit; names that only differ in case keep both helps (above).
    let src = "fn add(x : i32, y : i32) -> i32 { x + y }\n";
    let errs = v2_errors(&[("Main", src)]);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert_eq!(
        errs[0].help,
        ["did you mean `Int`? (`Int` is the 64-bit integer)"]
    );
    // One error for the three uses, with the edit for each.
    let uses: Vec<_> = src.match_indices("i32").map(|(k, _)| k as u32).collect();
    let edits: Vec<_> = errs[0]
        .suggestions
        .iter()
        .map(|s| (s.span.start, s.replacement.as_str()))
        .collect();
    assert_eq!(edits, uses.iter().map(|&k| (k, "Int")).collect::<Vec<_>>());
}

#[test]
fn ampersand_is_a_borrow_only_before_an_operand() {
    // FEAT-0306: `f &x` is the `&` of Rust, whose deletion fixes it; in
    // `x & 1` and `x&1` it is an operator, with no hint.
    let errs = v2_errors(&[(
        "Main",
        "fn f(x : Int) -> Int { negate &x }\nfn g(x : Int) -> Int { x & 1 }\nfn h(x : Int) -> Int { x&1 }\n",
    )]);
    assert_eq!(errs.len(), 3, "{errs:?}");
    assert!(errs.iter().all(|d| d.message == "`&` is not defined"));
    assert_eq!(
        errs[0].help,
        ["values are passed as they are (`length xs`); to lend a value, `borrow xs as b { … }`"]
    );
    assert_eq!(errs[0].suggestions[0].replacement, "");
    for d in &errs[1..] {
        assert!(d.help.is_empty() && d.suggestions.is_empty(), "{d:?}");
    }
}

#[test]
fn foreign_value_names_have_hints() {
    // In both syntaxes: the help names what CirkaLang writes, and only an
    // exact replacement is an edit.
    let legacy = run(
        &[
            ("Prelude", PRELUDE),
            ("Main", "f : Int -> Int\nf x = len x\n"),
        ],
        "Main",
    )
    .unwrap_err();
    assert!(legacy.contains("E1101: `len` is not defined"), "{legacy}");
    let errs = v2_errors(&[(
        "Main",
        "fn f(x : Int) -> Int { len x }\nfn g(x : Int) -> Int { x != 0 }\nfn h(x : Int) -> Int { return x }\n",
    )]);
    let helps: Vec<_> = errs.iter().map(|e| e.help.clone()).collect();
    assert_eq!(
        helps,
        [
            vec!["did you mean `length`?".to_string()],
            vec!["inequality is `/=`: `x /= 0`".to_string()],
            vec![
                "there is no `return`: the value of a block is its last expression; drop `return` (in `do`, use `pure`)"
                    .to_string()
            ],
        ]
    );
    assert!(errs[0].suggestions.is_empty());
    assert_eq!(errs[1].suggestions[0].replacement, "/=");
    // A name that the program defines has no hint.
    assert!(
        v2_errors(&[(
            "Main",
            "fn len(x : Int) -> Int { x }\nfn f(x : Int) -> Int { len x }\n"
        )])
        .is_empty()
    );
}

#[test]
fn lambda_without_backslash_is_one_error() {
    let errs = v2_errors(&[(
        "Main",
        "fn f(y : Int) -> Int -> Int { x => x + y }\nfn g(y : Int) -> Int -> Int -> Int { (a, b) => a + b }\n",
    )]);
    assert_eq!(errs.len(), 2, "{errs:?}");
    assert_eq!(errs[0].help, ["a lambda starts with `\\`: `\\x => …`"]);
    assert_eq!(errs[0].suggestions[0].replacement, "\\");
    assert_eq!(errs[1].help, ["a lambda starts with `\\`: `\\a, b => …`"]);
    // A constraint whose name is defined is a constraint.
    assert!(
        v2_errors(&[(
            "Main",
            "fn f(x : Int) -> Int { x }\nfn g() -> Type { f => Int }\n"
        )])
        .len()
            <= 1
    );
}

#[test]
fn ensures_names_the_result() {
    // Refinement types need the Prelude's `subsetOf`.
    let prelude = format!("{PRELUDE}prim subsetOf : Type -> Type -> Type\n");
    let files = [
        ("Prelude", prelude.as_str()),
        (
            "Main",
            "fn next(x : Int) -> Int ensures (result == x + 1) { x + 1 }\n",
        ),
    ];
    let errs = run_v2(&files, true).err().unwrap_or_default();
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert_eq!(
        errs[0].help,
        ["`ensures` names the result with a binder: `ensures (result => …)`"]
    );
    assert_eq!(errs[0].suggestions[0].replacement, "result => ");
    let sp = errs[0].suggestions[0].span;
    assert_eq!(sp.start, sp.end);
    let ensures = |src: &str| {
        let files = [("Prelude", prelude.as_str()), ("Main", src)];
        run_v2(&files, true).err().unwrap_or_default()
    };
    // The other uses of the name are labels of the error, also in a lambda
    // and after it: the binder names them all.
    let src = "fn f(x : Int) -> Int ensures (negate ((\\y => y + result) x) + result == x) { x }\n";
    let errs = ensures(src);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert_eq!(
        labels(&errs[0]),
        [(true, "not in scope"), (false, "also used here")]
    );
    assert_eq!(
        errs[0].suggestions[0].span.start as usize,
        src.find("negate").unwrap()
    );
    // An applied name is a function, not the result: `isSorted` and
    // `positive` (applied to the result) are only undefined.
    let errs = ensures("fn f(x : Int) -> Int ensures (isSorted result) { x }\n");
    assert_eq!(errs.len(), 2, "{errs:?}");
    assert_eq!(errs[0].message, "`isSorted` is not defined");
    assert!(errs[0].suggestions.is_empty());
    assert_eq!(errs[1].message, "`result` is not defined");
    assert_eq!(errs[1].suggestions[0].replacement, "result => ");
    let errs = ensures("fn f(x : Int) -> Int ensures (positive) { x }\n");
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(errs[0].suggestions.is_empty(), "{errs:?}");
}

#[test]
fn short_constructor_field_help() {
    let errs = v2_errors(&[("Main", "data Box(a : Type) { MkBox a b; }\n")]);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert_eq!(
        errs[0].help,
        ["if `b` is a type variable, make it a parameter of the type: `data Box(…, b : Type) …`"]
    );
}

#[test]
fn v2_reports_undeclared_type_variables() {
    // FEAT-0305: in the v2 syntax a lower-case name that a type does not
    // declare is not an implicit argument but E1101, once per name and
    // declaration (the later uses are labels), with how to declare it.
    let errs = v2_errors(&[(
        "Main",
        "fn double(n : int) -> int { n + n }\nfn first(xs : List a) -> a { first xs }\n",
    )]);
    let codes: Vec<_> = errs.iter().map(|e| e.code.as_deref()).collect();
    assert_eq!(codes, [Some("E1101"), Some("E1101")], "{errs:?}");
    assert_eq!(errs[0].message, "`int` is not defined");
    assert_eq!(
        labels(&errs[0]),
        [(true, "not in scope"), (false, "also used here")]
    );
    assert_eq!(
        errs[0].help,
        [
            "did you mean `Int`?",
            "if `int` is a type variable, declare it: `fn double[implicit int : Type](…)`"
        ]
    );
    assert_eq!(errs[1].message, "`a` is not defined");
    assert_eq!(
        labels(&errs[1]),
        [(true, "not in scope"), (false, "also used here")]
    );
    // No suggestion for a name of one letter.
    assert_eq!(
        errs[1].help,
        ["if `a` is a type variable, declare it: `fn first[implicit a : Type](…)`"]
    );
    // Bodies are as before: a name that is not defined is E1101 there,
    // once per use and without help.
    let errs = v2_errors(&[("Main", "fn f(x : Int) -> Int { y + y }\n")]);
    assert_eq!(errs.len(), 2, "{errs:?}");
    assert!(
        errs.iter()
            .all(|e| e.help.is_empty() && e.labels.len() == 1)
    );
}

#[test]
fn v2_shows_where_to_declare_a_type_variable() {
    let errs = v2_errors(&[(
        "Main",
        "prim idP : t -> t;\n\
         data Proxy -> k -> Type { MkProxy : Proxy e; }\n\
         trait Sized(f : Type -> Type) { fn size(f e) -> Int; }\n\
         fn (+++)(x : a, y : a) -> a { x }\n",
    )]);
    let help: Vec<(&str, String)> = errs
        .iter()
        .map(|e| (e.message.as_str(), e.help.join("; ")))
        .collect();
    let help: Vec<(&str, &str)> = help.iter().map(|(m, h)| (*m, h.as_str())).collect();
    assert_eq!(
        help,
        [
            (
                "`t` is not defined",
                "if `t` is a type variable, declare it in front of the type: `[implicit t : Type] -> …`"
            ),
            (
                "`k` is not defined",
                "if `k` is a type variable, declare it in front of the type: `[implicit k : Type] -> …`"
            ),
            (
                "`e` is not defined",
                "if `e` is a type variable, declare it in front of the type: `[implicit e : Type] -> …`"
            ),
            (
                "`e` is not defined",
                "if `e` is a type variable, declare it: `fn size[implicit e : Type](…)`"
            ),
            (
                "`a` is not defined",
                "if `a` is a type variable, declare it: `fn (+++)[implicit a : Type](…)`"
            ),
        ],
        "{errs:?}"
    );
}

/// The variables of the first `impl` of `Main`: name, declared
/// multiplicity, declared sort.
fn impl_vars(p: &Program) -> Vec<(String, Option<Mult>, Option<String>)> {
    let m = p.modules.iter().find(|m| m.name == "Main").unwrap();
    let i = m
        .items
        .iter()
        .find_map(|it| match it {
            Item::Impl(i) => Some(i),
            _ => None,
        })
        .expect("an impl");
    i.vars
        .iter()
        .map(|v| {
            let kind = v.kind.as_ref().map(|k| print::expr(p, k));
            (v.name.clone(), v.mult, kind)
        })
        .collect()
}

const SH: &str = "data W(n : Int, a : Type) { MkW a; }\ntrait Sh(a : Type) { fn sh(a) -> Int; }\n";

#[test]
fn v2_impls_declare_their_variables() {
    // FEAT-0305: the variables of an `impl` are declared, with their
    // multiplicities, and each one is in scope in the sorts after it.
    // `implicit` is 0, as in a function (open item 19 of 12-cirkalang.md
    // §9.1).
    let src = format!(
        "{SH}impl[erased n : Int, implicit a : Type, Sh a, many k : Type, implicit b : k] \
         Sh (W n a) {{ fn sh(_) {{ 1 }} }}\n"
    );
    let p =
        run_v2(&[("Prelude", PRELUDE), ("Main", &src)], true).unwrap_or_else(|e| panic!("{e:?}"));
    let sort = |s: &str| Some(s.to_string());
    assert_eq!(
        impl_vars(&p),
        [
            ("n".to_string(), Some(Mult::Zero), sort("Prelude.Int")),
            ("a".to_string(), Some(Mult::Zero), sort("Type")),
            ("k".to_string(), Some(Mult::Many), sort("Type")),
            ("b".to_string(), Some(Mult::Zero), sort("'k")),
        ]
    );
    // The legacy syntax gives none: the sort decides (spec-v0.0.6.md
    // §1.2), and the variables that the head binds follow the declared
    // ones.
    let legacy = "data W (n : Int) (a : Type) = MkW a\ntrait Sh a where\n  sh : a -> Int\n\
                  impl {n : Int} -> Sh (W n a) where\n  sh _ = 1\n";
    let (p, _) = run(&[("Prelude", PRELUDE), ("Main", legacy)], "Main").unwrap();
    assert_eq!(
        impl_vars(&p),
        [
            ("n".to_string(), None, sort("Prelude.Int")),
            ("a".to_string(), None, None),
        ]
    );
}

#[test]
fn v2_impls_report_undeclared_variables() {
    // FEAT-0305: the head and the constraints of an `impl` use no
    // variable that the brackets do not declare (the brackets come
    // first: `a` is reported where the constraint uses it).
    let src = format!("{SH}impl[Sh a] Sh (W n a) {{ fn sh(_) {{ 1 }} }}\n");
    let errs = v2_errors(&[("Main", &src)]);
    let found: Vec<(&str, Vec<(bool, &str)>, Vec<String>)> = errs
        .iter()
        .map(|e| (e.message.as_str(), labels(e), e.help.clone()))
        .collect();
    let help = |x: &str| {
        vec![format!(
            "if `{x}` is a type variable, declare it: `impl[implicit {x} : Type] …`"
        )]
    };
    assert_eq!(
        found,
        [
            (
                "`a` is not defined",
                vec![(true, "not in scope"), (false, "also used here")],
                help("a")
            ),
            (
                "`n` is not defined",
                vec![(true, "not in scope")],
                help("n")
            ),
        ],
        "{errs:?}"
    );
}

#[test]
fn legacy_impls_bind_the_names_of_their_heads() {
    // The legacy syntax is unchanged: the declared variables first, then
    // the other names of the head and the context (spec-v0.0.3.md §2.4).
    let (p, _) = run(
        &[
            ("Prelude", PRELUDE),
            (
                "Main",
                "data W (n : Int) (a : Type) = MkW a\ntrait Sh (a : Type) where\n  sh : a -> Int\n\
                 impl {a : Type} -> Sh a => Sh (W n a) where\n  sh _ = 1\n",
            ),
        ],
        "Main",
    )
    .unwrap();
    assert_eq!(
        impl_vars(&p),
        [
            ("a".to_string(), None, Some("Type".to_string())),
            ("n".to_string(), None, None),
        ]
    );
}

/// The head of the `impl` of `Main` of `p`, printed.
fn impl_head(p: &Program) -> String {
    let m = p.modules.iter().find(|m| m.name == "Main").unwrap();
    m.items
        .iter()
        .find_map(|it| match it {
            Item::Impl(i) => Some(print::expr(p, &i.head)),
            _ => None,
        })
        .expect("an impl")
}

#[test]
fn derived_instances_declare_the_parameters_of_their_types() {
    // FEAT-0305: a derived instance declares the parameters of the type;
    // they are its variables even if a global has the same name (`id`),
    // in both syntaxes (the legacy syntax used to resolve the head to the
    // global, and to reject the program).
    let prelude = "module Prelude\ninfix 4 ==\ndata Bool = False | True\n\
                   trait Eq (a : Type) where\n  (==) : a -> a -> Bool\n\
                   id : a -> a\nid x = x\n";
    let var = [("id".to_string(), None, None)];
    let (p, _) = run(
        &[
            ("Prelude", prelude),
            ("Main", "data Box id = MkBox id deriving (Eq)\n"),
        ],
        "Main",
    )
    .unwrap();
    assert_eq!(impl_vars(&p), var);
    assert_eq!(impl_head(&p), "(Prelude.Eq (Main.Box 'id))");
    let p = run_v2(
        &[
            ("Prelude", prelude),
            ("Main", "data Box(id) deriving (Eq) { MkBox id; }\n"),
        ],
        true,
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(impl_vars(&p), var);
    assert_eq!(impl_head(&p), "(Prelude.Eq (Main.Box 'id))");
}

#[test]
fn v2_suggests_a_type_that_differs_in_case() {
    let errs = v2_errors(&[
        (
            "A",
            "module A;\ndata Shape { Sq; }\nprivate data Hidden { H; }\n",
        ),
        (
            "Main",
            "import A (Shape);\nimport A;\ndata Color { Red; }\ndata Foo { F; }\ndata FOO { G; }\n\
             fn f(c : color, s : shape, x : foo, h : hidden) -> Int { 1 }\n",
        ),
    ]);
    let help: Vec<Vec<String>> = errs.iter().map(|e| e.help.clone()).collect();
    let decl = |x: &str| {
        format!("if `{x}` is a type variable, declare it: `fn f[implicit {x} : Type](…)`")
    };
    assert_eq!(
        help,
        [
            vec!["did you mean `Color`?".to_string(), decl("color")],
            vec!["did you mean `Shape`?".to_string(), decl("shape")],
            // Two types differ from `foo` in case only, and `Hidden` is
            // private: no suggestion.
            vec![decl("foo")],
            vec![decl("hidden")],
        ],
        "{errs:?}"
    );
}

#[test]
fn v2_declared_type_variables_resolve() {
    let main = "fn first[implicit a : Type](xs : List a) -> a { first xs }\n\
                data V -> Type { C : [implicit t : Type] -> t -> V; }\n";
    let p =
        run_v2(&[("Prelude", PRELUDE), ("Main", main)], true).unwrap_or_else(|e| panic!("{e:?}"));
    let out = print::print_module(&p, "Main");
    assert!(
        out.contains("(def Main.first : (-> {a : Type} (-> (xs : (Prelude.List 'a)) 'a))"),
        "{out}"
    );
    assert!(
        out.contains("(Main.C : (-> {t : Type} (-> 't Main.V)))"),
        "{out}"
    );
}

#[test]
fn v2_programs_keep_the_implicit_arguments_of_legacy_modules() {
    // This Prelude is a library in the legacy syntax (`LibLoader`), where
    // the names are bound.
    let prelude = format!("{PRELUDE}idL : a -> a\nidL x = x\n");
    let files = [
        ("Prelude", prelude.as_str()),
        ("Main", "fn main() -> Int { idL 1 }\n"),
    ];
    let p = run_v2(&files, true).unwrap_or_else(|e| panic!("{e:?}"));
    let out = print::print_module(&p, "Prelude");
    assert!(
        out.contains("(def Prelude.idL : (-> {0 a : _} (-> 'a 'a))"),
        "{out}"
    );
}

#[test]
fn v2_private_names_in_types_are_private() {
    // A private name of an import is E1106 in a type too, not E1101 (the
    // legacy syntax bound it as an implicit argument).
    let errs = v2_errors(&[("Main", "fn f(x : secret) -> Int { 1 }\n")]);
    let found: Vec<_> = errs
        .iter()
        .map(|e| (e.code.as_deref(), e.message.as_str()))
        .collect();
    assert_eq!(
        found,
        [(Some("E1106"), "`Prelude.secret` is private")],
        "{errs:?}"
    );
}

#[test]
fn fs_loader_reads_libraries_in_their_syntax() {
    let dir = std::env::temp_dir().join(format!("cirka-fs-loader-{}", std::process::id()));
    let own = dir.join("own");
    let lib = dir.join("lib");
    std::fs::create_dir_all(own.join("A")).unwrap();
    std::fs::create_dir_all(&lib).unwrap();
    for (p, text) in [
        (own.join("A").join("B.cirka"), "fn f() -> Int { 1 }"),
        (lib.join("Prelude.cirka"), "f : Int\nf = 1\n"),
        (lib.join("Own.cirka"), "f : Int\nf = 1\n"),
        (own.join("Own.cirka"), "fn f() -> Int { 1 }"),
    ] {
        std::fs::write(p, text).unwrap();
    }
    let mut loader = FsLoader::new(vec![own.clone(), lib], 1);
    let mut sm = SourceMap::new();
    let mut load = |s: &str| -> Option<(String, Option<(Syntax, Chooser)>)> {
        let path: Vec<String> = s.split('.').map(String::from).collect();
        loader
            .load(&mut sm, &path)
            .map(|src| (src.text, src.syntax))
    };
    // The program's modules take the syntax of the program (`None`), also
    // when a library has a module of the same name; the libraries keep
    // theirs, which the compiler chooses (E1011 has no help for them).
    let v2 = Some(("fn f() -> Int { 1 }".to_string(), None));
    let library = Some((LIBRARY_SYNTAX, Chooser::Compiler));
    assert_eq!(load("A.B"), v2);
    assert_eq!(load("Own"), v2);
    assert_eq!(
        load("Prelude"),
        Some(("f : Int\nf = 1\n".to_string(), library.clone()))
    );
    assert_eq!(load("Missing"), None);
    // A file of the program that cannot be read (not UTF-8) is skipped,
    // and its syntax with it: the library's module is read in the syntax
    // of the libraries, not in that of the program.
    std::fs::write(own.join("Own.cirka"), b"\xff\xfe").unwrap();
    assert_eq!(load("Own"), Some(("f : Int\nf = 1\n".to_string(), library)));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A `Std.Effect` with the names that the expansion of `effect` uses.
const STD_EFFECT: &str = "module Std.Effect\ndata Eff es a = MkEff a\ndata Has e es = MkHas\nperform : Int\nperform = 1\n";

#[test]
fn effect_operations_declare_their_variables() {
    // FEAT-0305: the operations of an effect declare its parameters and
    // the row as the legacy syntax bound them (in the order of their first
    // use), so they resolve the same in both syntaxes.
    let prelude = format!("{PRELUDE}prim IO : Type -> Type\n");
    let (p, _) = run(
        &[
            ("Prelude", &prelude),
            ("Std.Effect", STD_EFFECT),
            (
                "Main",
                "effect State (s : Type) where\n  get : s\n  put : s -> ()\n",
            ),
        ],
        "Main",
    )
    .unwrap();
    let legacy = print::print_module(&p, "Main");
    assert!(
        legacy.contains(
            "(def Main.get : (-> {0 s : _} (-> {0 es : _} (-> {w _ : (Std.Effect.Has (Main.State 's) 'es)} (Std.Effect.Eff 'es 's))))"
        ),
        "{legacy}"
    );
    let files = [
        ("Prelude", prelude.as_str()),
        ("Std.Effect", STD_EFFECT),
        (
            "Main",
            "effect State(s : Type) {\n  fn get() -> s;\n  fn put(s) -> ();\n}\n",
        ),
    ];
    let p = run_v2(&files, true).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(print::print_module(&p, "Main"), legacy);
}

/// The names that the types of `main` (legacy, or v2) bind implicitly, as
/// `cirka fmt --to-v2` asks for them: `(the source at the site, kind,
/// global, names with the source at each)`.
fn auto_bound(
    main: &str,
    syntax: Syntax,
    record: bool,
) -> Vec<(String, AutoBoundSite, Option<String>, Vec<(String, String)>)> {
    let mut sm = SourceMap::new();
    let id = sm.add("Main.cirka".to_string(), main.to_string());
    let mut loader = LibLoader(MemLoader(HashMap::from([(
        "Prelude".to_string(),
        PRELUDE.to_string(),
    )])));
    let opts = Options {
        syntax,
        record_auto_bound: record,
        ..Default::default()
    };
    let p =
        resolve_program(&mut sm, id, main, &mut loader, &opts).unwrap_or_else(|e| panic!("{e:?}"));
    let at = |s: Span| main[s.start as usize..s.end as usize].to_string();
    p.auto_bound
        .iter()
        .map(|a| {
            (
                at(a.site),
                a.kind,
                a.global.map(|g| p.info(g).name.clone()),
                a.names.iter().map(|(n, s)| (n.clone(), at(*s))).collect(),
            )
        })
        .collect()
}

#[test]
fn records_auto_bound_names() {
    let main = "module Main\n\
                data Pair a = MkPair a a\n\
                data V : Nat -> k -> Type where\n  VNil : V Z b\n\
                prim Nat : Type\nprim Z : Nat\n\
                prim cast : a -> b\n\
                f, g : (x : b) -> a -> b\nf x y = x\ng x y = x\n\
                extern \"C\" where\n  peek : Ptr c -> IO c\n\
                prim Ptr : Type -> Type\nprim IO : Type -> Type\n\
                trait Sh (t : Type) where\n  sh : t -> u -> Int\n";
    let names = |xs: &[&str]| -> Vec<(String, String)> {
        xs.iter().map(|x| (x.to_string(), x.to_string())).collect()
    };
    let sig = AutoBoundSite::Signature;
    let got = auto_bound(main, Syntax::Legacy, true);
    assert_eq!(
        got,
        vec![
            (
                "Nat -> k -> Type".into(),
                sig,
                Some("V".into()),
                names(&["k"])
            ),
            ("V Z b".into(), sig, Some("VNil".into()), names(&["b"])),
            (
                "a -> b".into(),
                sig,
                Some("cast".into()),
                names(&["a", "b"])
            ),
            // In the order of their first use; once for the two names.
            (
                "(x : b) -> a -> b".into(),
                sig,
                Some("f".into()),
                names(&["b", "a"])
            ),
            (
                "Ptr c -> IO c".into(),
                sig,
                Some("peek".into()),
                names(&["c"])
            ),
            ("t -> u -> Int".into(), sig, None, names(&["u"])),
        ]
    );
}

#[test]
fn records_auto_bound_impl_variables() {
    let main = "module Main\n\
                trait C (t : Type) where\n  m : t -> Int\n\
                data Box a = MkBox a\n\
                impl {a : Type} -> C (Box (List b)) => C (Box a) where\n  m x = 1\n\
                impl C (List d) where\n  m x = 2\n";
    let got = auto_bound(main, Syntax::Legacy, true);
    let head = AutoBoundSite::ImplHead;
    // The declared variable `a` is not recorded; the head, then the
    // context.
    let names = |xs: &[&str]| -> Vec<(String, String)> {
        xs.iter().map(|x| (x.to_string(), x.to_string())).collect()
    };
    assert_eq!(
        got,
        vec![
            ("C (Box a)".into(), head, None, names(&["b"])),
            ("C (List d)".into(), head, None, names(&["d"])),
        ]
    );
}

#[test]
fn records_nothing_by_default_or_in_v2() {
    let legacy = "module Main\nid : a -> a\nid x = x\n";
    assert!(auto_bound(legacy, Syntax::Legacy, false).is_empty());
    let v2 = "module Main;\nfn id[implicit a : Type](x : a) -> a { x }\n";
    assert!(auto_bound(v2, Syntax::V2, true).is_empty());
}

#[test]
fn equality_without_the_prelude_equal_is_worded_in_the_syntax_of_the_file() {
    // BUG-0122: `===` in v2 and `=` in legacy. The test Prelude has no
    // `Equal`.
    let errs = v2_errors(&[("Main", "fn f(x : Int) -> x === x { x }\n")]);
    assert!(
        errs.iter().any(|d| d.code.as_deref() == Some("E1101")
            && d.message == "`===` needs the Prelude's `Equal`"),
        "{errs:?}"
    );
    let e = run(
        &[
            ("Prelude", PRELUDE),
            ("Main", "f : (x : Int) -> x = x\nf x = x\n"),
        ],
        "Main",
    )
    .unwrap_err();
    assert!(e.contains("E1101: `=` needs the Prelude's `Equal`"), "{e}");
}

#[test]
fn local_function_pattern_arguments_are_worded_in_the_syntax_of_the_file() {
    // BUG-0122: E1108 in the legacy syntax says `case`. The v2 wording
    // (`match`) is not reachable from source: the v2 parser has no local
    // functions with arguments, so only the legacy wording is observed.
    let e = run(
        &[
            ("Prelude", PRELUDE),
            ("Main", "f : Int\nf = let g (x :: xs) = x in 1\n"),
        ],
        "Main",
    )
    .unwrap_err();
    assert!(e.contains("E1108"), "{e}");
}

/// A fresh directory with the files `files` (relative path, text).
fn tree(files: &[(&str, &str)]) -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "cirka-resolve-fs-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    for (f, text) in files {
        let p = dir.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, text).unwrap();
    }
    dir
}

#[test]
fn module_files_match_in_exact_case() {
    // BUG-0179: on a case-insensitive file system (simulated), the
    // program's `linalg.cirka` would be found for the library's `Linalg`
    // (and `data/list.cirka` for `Data.List`); they are not those modules.
    use cirka_diagnostics::exact_case::{FileSystem, FoldCaseFs};
    let own = tree(&[
        ("linalg.cirka", "module Main;\n"),
        ("data/list.cirka", "module Main;\n"),
    ]);
    let lib = tree(&[
        ("Linalg.cirka", "module Linalg;\n"),
        ("Data/List.cirka", "module Data.List;\n"),
    ]);
    assert!(FoldCaseFs.is_file(&own.join("Linalg.cirka")));
    assert!(FoldCaseFs.is_file(&own.join("Data/List.cirka")));
    fn found<F: FileSystem>(l: &mut FsLoader<F>, name: &str) -> Option<PathBuf> {
        let mut sm = SourceMap::new();
        let path: Vec<String> = name.split('.').map(String::from).collect();
        let src = l.load(&mut sm, &path)?;
        Some(PathBuf::from(&sm.file(src.file).name))
    }
    let mut l = FsLoader::with_fs(vec![own.clone(), lib.clone()], 1, FoldCaseFs);
    assert_eq!(found(&mut l, "Linalg"), Some(lib.join("Linalg.cirka")));
    assert_eq!(
        found(&mut l, "Data.List"),
        Some(lib.join("Data/List.cirka"))
    );
    assert_eq!(found(&mut l, "Missing"), None);
    // A local module in exact case still comes before the library.
    let local = tree(&[("Linalg.cirka", "module Linalg;\n")]);
    let mut l = FsLoader::with_fs(vec![local.clone(), lib.clone()], 1, FoldCaseFs);
    assert_eq!(found(&mut l, "Linalg"), Some(local.join("Linalg.cirka")));
    let mut l = FsLoader::new(vec![own.clone(), lib.clone()], 1);
    assert_eq!(found(&mut l, "Linalg"), Some(lib.join("Linalg.cirka")));
    for d in [own, lib, local] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// The diagnostics (code, message, first note) of the program whose main
/// file is `main`, with the source roots `roots`.
fn resolve_files(
    main: &Path,
    roots: Vec<PathBuf>,
) -> Vec<(Option<String>, String, Option<String>)> {
    let mut sm = SourceMap::new();
    let mut l = FsLoader::new(roots, 1);
    let errs = resolve_main(&mut sm, main, &mut l, &legacy()).unwrap_err();
    errs.iter()
        .map(|e| (e.code.clone(), e.message.clone(), e.notes.first().cloned()))
        .collect()
}

#[test]
fn a_file_that_imports_itself_is_an_import_cycle() {
    // BUG-0179: `App.cirka` is the main module and imports `App`, its own
    // file: one cycle through the file, not `App -> App` on a second copy.
    let dir = tree(&[("App.cirka", "import App\nf : Int\nf = 1\n")]);
    let main = dir.join("App.cirka");
    let note = format!(
        "module `App` is the file `{}` of module `Main`, which is still being loaded",
        main.display()
    );
    assert_eq!(
        resolve_files(&main, vec![dir.clone()]),
        [(
            Some("E1105".to_string()),
            "import cycle: Main -> App".to_string(),
            Some(note)
        )]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_reached_again_through_another_file_is_an_import_cycle() {
    // BUG-0179: `Start.cirka` (the main module) imports `Helper`, which
    // imports `Start`: the file of the main module under another name.
    let dir = tree(&[
        ("Start.cirka", "import Helper\nf : Int\nf = 1\n"),
        ("Helper.cirka", "import Start\ng : Int\ng = 2\n"),
    ]);
    let found = resolve_files(&dir.join("Start.cirka"), vec![dir.clone()]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0.as_deref(), Some("E1105"));
    assert_eq!(found[0].1, "import cycle: Main -> Helper -> Start");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_reached_under_two_names_is_not_a_cycle() {
    // BUG-0179: with the source roots `App` and its parent, `Util.cirka`
    // is both module `Util` and module `App.Util`: one file is one
    // module, and nothing imports itself.
    let dir = tree(&[
        (
            "App/Main.cirka",
            "import Util\nimport App.Util\nf : Int\nf = 1\n",
        ),
        ("App/Util.cirka", "u : Int\nu = 1\n"),
    ]);
    let found = resolve_files(
        &dir.join("App/Main.cirka"),
        vec![dir.join("App"), dir.clone()],
    );
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0.as_deref(), Some("E1105"));
    let want = format!(
        "file `{}` is already loaded as module `Util` and cannot also be module `App.Util`",
        dir.join("App/Util.cirka").display()
    );
    assert_eq!(found[0].1, want);
    assert_eq!(
        found[0].2.as_deref(),
        Some("the file was first loaded as module `Util`, imported by `Main`")
    );
    let _ = std::fs::remove_dir_all(&dir);
}
