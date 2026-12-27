//! Unit tests of the formatter: the canonical forms (ADR-165) and the
//! rules that keep the choices of the source.

use super::*;
use crate::print::fixity;

fn fmt(src: &str) -> String {
    match format_v2(FileId(0), src) {
        Ok(s) => s,
        Err(e) => panic!("{e:?}"),
    }
}

/// Formats `src`, checks that the result is `want` and that it is a fixed
/// point.
#[track_caller]
fn check(src: &str, want: &str) {
    let got = fmt(src);
    assert_eq!(got, want, "\n--- got ---\n{got}--- want ---\n{want}");
    assert_eq!(fmt(&got), got, "not idempotent");
}

/// `src` is already canonical.
#[track_caller]
fn fixed(src: &str) {
    check(src, src);
}

#[test]
fn formats_a_small_module() {
    check(
        "module   M ;\nimport  Data.List ( map , filter ) ;\nfn f ( x : Int ) -> Int { x + 1 }\n",
        "module M;\nimport Data.List (map, filter);\nfn f(x : Int) -> Int { x + 1 }\n",
    );
}

#[test]
fn keeps_comments_in_place() {
    fixed(
        "-- The head.\n\nmodule M; -- the module\n\n-- Before f.\nfn f(x : Int) -> Int {\n  \
         let y = x + 1; -- one more\n  -- the value\n  y * 2 -- doubled\n  -- after the value\n}\n\
         -- The end.\n",
    );
}

#[test]
fn comments_between_contracts_stay_before_them() {
    // Each contract takes the comments before it (not its predicate).
    fixed(
        "fn c(x : Int) -> Int\n  -- the first\n  requires (x > 0) -- why\n  -- between\n  \
         ensures (r => r > 0)\n  decreasing (x) -- the measure\n{ x }\n",
    );
}

#[test]
fn a_comment_moves_to_the_end_of_its_line() {
    // A comment after `;` on the next line stays with the code before it.
    check(
        "fn f(x : Maybe Int) -> Int {\n  match x {\n    Just n => n   -- just\n    ;\n    \
         Nothing => 0\n  }\n}\n",
        "fn f(x : Maybe Int) -> Int {\n  match x {\n    Just n => n; -- just\n    \
         Nothing => 0;\n  }\n}\n",
    );
}

#[test]
fn keeps_one_empty_line_between_items() {
    check(
        "fn a() -> Int { 1 }\n\n\n\nfn b() -> Int { 2 }\nfn c() -> Int {\n\n  let x = 1;\n\n\n  x\n\n}\n",
        "fn a() -> Int { 1 }\n\nfn b() -> Int { 2 }\nfn c() -> Int {\n  let x = 1;\n\n  x\n}\n",
    );
}

#[test]
fn brace_lists_keep_their_lines() {
    // On one line when the first item is on the line of `{` and it fits,
    // else one item per line.
    fixed("data Shape { Circle Int; Rect Int Int; }\n");
    check(
        "data Shape {\n  Circle Int; Rect Int Int }\n",
        "data Shape {\n  Circle Int;\n  Rect Int Int;\n}\n",
    );
    fixed("fn f(x : Int) -> Int { let y = x; y }\n");
    check(
        "fn f(x : Int) -> Int {\n  let y = x; y }\n",
        "fn f(x : Int) -> Int {\n  let y = x;\n  y\n}\n",
    );
}

#[test]
fn semicolons_are_canonical() {
    // After every item of a declaration block and every arm, the last
    // too; between the statements of `do` and the items of a block.
    check(
        "trait C(a : Type) { fn m(x : a) -> Int }\n\
         fn f(x : Bool) -> Int { match x { True => 1; False => 0 } }\n\
         fn main() -> IO () do { printInt 1; printInt 2; }\n",
        "trait C(a : Type) { fn m(x : a) -> Int; }\n\
         fn f(x : Bool) -> Int { match x { True => 1; False => 0; } }\n\
         fn main() -> IO () do { printInt 1; printInt 2 }\n",
    );
}

#[test]
fn a_body_that_is_one_do_is_written_after_the_header() {
    check(
        "fn main() -> IO () {\n  do {\n    printInt 1;\n    printInt 2\n  }\n}\n",
        "fn main() -> IO () do {\n  printInt 1;\n  printInt 2\n}\n",
    );
}

#[test]
fn long_headers_break_their_parameters_then_their_brackets() {
    check(
        "fn vmap[erased n : Nat, implicit a : Type, implicit b : Type](f : a -> b, xs : Vect n a) -> Vect n b { xs }\n",
        "fn vmap[erased n : Nat, implicit a : Type, implicit b : Type](\n  f : a -> b,\n  \
         xs : Vect n a\n) -> Vect n b { xs }\n",
    );
    check(
        "fn zipWith3[erased n : Nat, implicit a : Type, implicit b : Type, implicit c : Type, implicit d : Type](f : a -> b -> c -> d) -> Int { 0 }\n",
        "fn zipWith3[\n  erased n : Nat,\n  implicit a : Type,\n  implicit b : Type,\n  \
         implicit c : Type,\n  implicit d : Type\n](f : a -> b -> c -> d) -> Int { 0 }\n",
    );
}

#[test]
fn contracts_go_on_their_own_lines_when_the_header_is_long() {
    fixed("fn clamp(lo : Int, hi : Int, x : Int) -> Int requires (lo <= hi) { x }\n");
    check(
        "fn between(lo : Int, hi : Int, x : Int) -> Int requires (lo <= hi) ensures (r => lo <= r && r <= hi) { x }\n",
        "fn between(lo : Int, hi : Int, x : Int) -> Int\n  requires (lo <= hi)\n  \
         ensures (r => lo <= r && r <= hi)\n{ x }\n",
    );
}

#[test]
fn contracts_are_printed_back() {
    fixed(
        "fn f(x : Int, refined(y : Int | y > x)) -> Int requires (x > 0) ensures (r => r > 0) {\n  \
         y\n}\n",
    );
    fixed("fn d(x : Nat) -> Nat decreasing (x) { x }\n");
    fixed("fn g(x : Int) -> Int ensures (isPos) { x }\n");
    fixed("data P { MkP : (x : Int) -> Int -> P invariant (x > 0); }\n");
    // An invariant on a parameter without a name.
    fixed("data Q { MkQ : Int -> Q invariant (True); }\n");
}

#[test]
fn if_chains_break_together() {
    fixed("fn f(x : Int) -> Int { if (x > 0) { 1 } else if (x < 0) { 2 } else { 3 } }\n");
    check(
        "fn f(x : Int) -> Int {\n  if (x == 1000000000) { someLongFunctionName x } else if (x < 0) \
         { otherLongFunctionName x } else { 3 }\n}\n",
        "fn f(x : Int) -> Int {\n  if (x == 1000000000) {\n    someLongFunctionName x\n  } \
         else if (x < 0) {\n    otherLongFunctionName x\n  } else {\n    3\n  }\n}\n",
    );
}

#[test]
fn a_last_tuple_argument_hugs_the_function() {
    check(
        "fn main() -> IO () do { print (sizeOf (nullPtr : Ptr VkPhysicalDeviceProperties), sizeOf (nullPtr : Ptr VkPhysicalDeviceLimits)) }\n",
        "fn main() -> IO () do {\n  print (\n    sizeOf (nullPtr : Ptr VkPhysicalDeviceProperties),\n    \
         sizeOf (nullPtr : Ptr VkPhysicalDeviceLimits)\n  )\n}\n",
    );
}

#[test]
fn a_last_argument_hugs_only_when_the_others_fit() {
    // The others on the line of the function with the start of the last
    // one, whatever lines the source gave them.
    check(
        "fn main() -> IO () do {\n  forM_\n    xs\n    (\\x => do {\n      printInt x;\n      \
         pure ()\n    });\n  pure ()\n}\n",
        "fn main() -> IO () do {\n  forM_ xs (\\x => do {\n    printInt x;\n    pure ()\n  });\n  \
         pure ()\n}\n",
    );
    // When they do not fit, each argument is on its own line, the last one
    // too: the choice does not depend on the lines of the source, which
    // the first run changes.
    check(
        "fn sumPos() -> Int {\n  foldl (\\acc, x => if (x > 0) { acc + x * 2 + 1000000000 + \
         2000000000 + 3000000000 + 4000000000 } else { acc - x * 3 }) 0 [1, 2, 3]\n}\n",
        "fn sumPos() -> Int {\n  foldl\n    (\\acc, x => if (x > 0) {\n      acc + x * 2 + \
         1000000000 + 2000000000 + 3000000000 + 4000000000\n    } else {\n      acc - x * 3\n    \
         })\n    0\n    [1, 2, 3]\n}\n",
    );
}

#[test]
fn a_last_operand_hugs_only_when_the_others_fit() {
    // The others on one line with the start of the last one, whatever
    // lines the source gave them.
    check(
        "fn main() -> IO () do {\n  foo\n    a\n    b\n    >>= \\x => do {\n      printInt x;\n      \
         pure ()\n    };\n  pure ()\n}\n",
        "fn main() -> IO () do {\n  foo a b >>= \\x => do {\n    printInt x;\n    pure ()\n  };\n  \
         pure ()\n}\n",
    );
    // When they do not fit, each operand is on its own line.
    check(
        "fn f(acc : Int, x : Int, y : Int) -> Int {\n  acc + (if (x > 0) { aaaaaaaaaaaaaaaaaa + \
         bbbbbbbbbbbbbbbbbbbbbbbb } else { cccccccccccccccccccccccccc }) + match y { 0 => 1; _ => 2; \
         }\n}\n",
        "fn f(acc : Int, x : Int, y : Int) -> Int {\n  acc\n    + (if (x > 0) {\n      \
         aaaaaaaaaaaaaaaaaa + bbbbbbbbbbbbbbbbbbbbbbbb\n    } else {\n      \
         cccccccccccccccccccccccccc\n    })\n    + match y { 0 => 1; _ => 2; }\n}\n",
    );
}

#[test]
fn comments_stay_at_the_ends_of_their_lines() {
    fixed("import Data.Nat (\n  mult, -- multiply\n  minus -- subtract\n);\n");
    fixed("fn f(\n  x : Int, -- the x\n  y : Int -- the y\n) -> Int { x + y }\n");
    fixed(
        "fn g() -> List Int {\n  let ys =\n    [\n      1, -- one\n      2 -- two\n    ]; -- the \
         list\n  ys\n}\n",
    );
    // A comment after a branch stays before `else`.
    check(
        "fn h(c : Bool) -> Int {\n  if (c) { 1 } -- then\n  else { 2 }\n}\n",
        "fn h(c : Bool) -> Int {\n  if (c) {\n    1\n  } -- then\n  else {\n    2\n  }\n}\n",
    );
    // A comment on a line of its own before the last item of a list stays
    // in it.
    fixed("fn k(\n  x : Int,\n  y : Int\n  -- the end\n) -> Int { x + y }\n");
    // Two comments that would end one line: the second gets its own line.
    check(
        "fn j(x : Int) -> Int {\n  let y = {\n    x + 1 -- plus\n  }; -- y\n  y\n}\n",
        "fn j(x : Int) -> Int {\n  let y = x + 1; -- plus\n  -- y\n  y\n}\n",
    );
}

#[test]
fn parentheses_come_from_the_grammar() {
    check(
        "fn f(x : Int) -> Int { ((g ((x)))) + (h (- x)) + (-1) }\n",
        "fn f(x : Int) -> Int { g x + h (-x) + (-1) }\n",
    );
    check(
        "fn f(x : Maybe Int) -> Int { printInt (match (wrap 2) { Just n => n; }) }\n",
        "fn f(x : Maybe Int) -> Int { printInt (match wrap 2 { Just n => n; }) }\n",
    );
    // Sections, operators as values and backquotes.
    fixed(
        "fn f(xs : List Int) -> List Int { map (+ 1) (map (2 *) (foldr (+) 0 (map (`div` 2) xs))) }\n",
    );
}

#[test]
fn literals_are_written_as_in_the_source() {
    fixed("fn f() -> Int { 0x1F + 1_000 + 0b101 }\nfn s() -> String { \"a\\tb\\n\" }\n");
    fixed("fn g(x : Int) -> Int { match x { -1 => 0; 0x10 => 1; _ => 2; } }\n");
}

#[test]
fn labels_and_bodiless_parameters_are_kept() {
    // The labels of the arguments of an operation, and the parameters of
    // a function without a body as written (`m(a) -> a -> a`).
    fixed(
        "effect Tick {\n  fn tick(n : Int, _ : Bool, Int) -> ();\n}\n\
         trait C(a : Type) {\n  fn m(a) -> a -> a;\n  fn k(a, a) -> a;\n}\n",
    );
}

#[test]
fn every_declaration_kind() {
    fixed(
        "module Play;\n\nimport Data.List as L (map, (++));\n\ninfixl 6 <+>, `plus`;\n\n\
         data Tree(a) deriving (Eq) {\n  Leaf;\n  -- a node\n  Node (Tree a) a (Tree a);\n}\n\n\
         data V(a : Type) -> (erased n : Nat) -> Type {\n  VNil : V a Z;\n  \
         VCons : a -> V a n -> V a (S n);\n}\n\n\
         fn (<+>)(x : Int, y : Int) -> Int { x + y }\n\n\
         private trusted total fn h[implicit a : Type, Show a](x : a) -> String { show x }\n\n\
         trait Show2[Show a](a : Type) {\n  fn show2(x : a) -> String;\n  \
         fn twice(x : a) -> String { show2 x ++ show2 x }\n}\n\n\
         impl[implicit a : Type, Show2 a] Show2 (List a) {\n  fn show2(xs) { \"list\" }\n}\n\n\
         extern \"C\" link \"m\" {\n  fn sin(Double) -> Double = \"sin\";\n  \
         fn printf(Ptr CChar, ...) -> IO CInt;\n  type FILE;\n  type Size = CULong;\n  \
         const PI : Double = 3.14;\n  enum Color : CInt { Red = 0; Blue = -1; }\n  \
         packed struct P { x : CInt; y : CInt; }\n  union U { i : CInt; }\n}\n\n\
         test \"adds\" { assertEqInt (1 <+> 2) 3 }\n\n\
         test \"caps\" (fs : Cap FileSystem) do {\n  pure ()\n}\n\n\
         tests {\n  fn helper() -> Int { 1 }\n}\n",
    );
}

#[test]
fn constructors_keep_their_form() {
    // In a data type with a sort, or with a constructor that has a type,
    // a constructor written as its fields gets its type from the parser
    // (`ConDecl::from_fields`): it is written as its fields again.
    check(
        "data T -> Type {C Int Bool ;E : Int -> T}\n\ndata U(a : Type) {\n  Pair a a;\n  One : a -> U a\n}\n",
        "data T -> Type { C Int Bool; E : Int -> T; }\n\ndata U(a : Type) {\n  Pair a a;\n  One : a -> U a;\n}\n",
    );
    // The check of every result compares the form, not only the type: the
    // type written out is another text of the same type.
    let file = FileId(0);
    let fields = "data T -> Type { C Int Bool; }\n";
    let (m, errs) = cirkalang_syntax::parse_v2(file, fields);
    assert!(errs.is_empty(), "{errs:?}");
    assert!(crate::check::same_module(file, &m, &[], None, fields).is_ok());
    let typed = "data T -> Type { C : Int -> Bool -> T; }\n";
    let e =
        crate::check::same_module(file, &m, &[], None, typed).expect_err("the form of `C` changed");
    let label = e.labels.first().map(|l| l.message.as_str());
    assert_eq!(label, Some("this declaration is printed differently"));
}

#[test]
fn statements_and_lambdas() {
    fixed(
        "fn main() -> IO () do {\n  x <- readInt;\n  let y = x + 1;\n  \
         Just z <- pure (Just y) | Nothing => pure ();\n  r <- tryIt?;\n  check?;\n  \
         borrow x as a in r { printInt a };\n  borrow x as b { printInt b };\n  \
         let f = \\u, (lin v : Int) => u + v;\n  printInt (f 1 2)\n}\n",
    );
}

#[test]
fn types_with_brackets_and_refinements() {
    fixed(
        "fn f(g : [implicit a : Type, Show a] -> a -> String, h : (x : Int) -> Vect x Int) -> Int { 0 }\n\
         fn p(x : refined(v : Int | v > 0) -> Int) -> Int { 0 }\n\
         fn q[implicit a : Type](e : a === a, l : List (Int -> Int)) -> Int { 0 }\n",
    );
}

#[test]
fn long_applications_break_one_argument_per_line() {
    check(
        "fn main() -> IO () do {\n  let app = MkVkApplicationInfo VK_STRUCTURE_TYPE_APPLICATION_INFO nullPtr name 1 nullPtr 0 VK_API_VERSION_1_0;\n  pure ()\n}\n",
        "fn main() -> IO () do {\n  let app =\n    MkVkApplicationInfo\n      \
         VK_STRUCTURE_TYPE_APPLICATION_INFO\n      nullPtr\n      name\n      1\n      \
         nullPtr\n      0\n      VK_API_VERSION_1_0;\n  pure ()\n}\n",
    );
}

#[test]
fn a_comment_in_an_application_breaks_it() {
    check(
        "fn f() -> Int {\n  g 1 -- one\n    2 -- two\n}\n",
        "fn f() -> Int {\n  g\n    1 -- one\n    2 -- two\n}\n",
    );
}

#[test]
fn wide_characters_count_twice() {
    // 2 columns each: the line does not fit in 100 columns.
    let s = "日".repeat(45);
    check(
        &format!("fn f() -> String {{ g \"{s}\" x }}\n"),
        &format!("fn f() -> String {{\n  g \"{s}\" x\n}}\n"),
    );
}

#[test]
fn a_module_with_errors_is_not_formatted() {
    let e = format_v2(FileId(0), "fn f( -> Int { 1 }\n").unwrap_err();
    assert!(
        matches!(e, FmtError::Syntax(ref ds) if !ds.is_empty()),
        "{e:?}"
    );
    // A legacy module is not formatted either.
    let e = format_v2(FileId(0), "module M\n\nf : Int\nf = 1\n").unwrap_err();
    assert!(matches!(e, FmtError::Syntax(_)), "{e:?}");
}

#[test]
fn line_ends_are_normalized() {
    check(
        "fn f() -> Int {\r\n  1\r\n}\r\n",
        "fn f() -> Int {\n  1\n}\n",
    );
}

#[test]
fn an_empty_module() {
    fixed("");
    check("\n\n", "");
    check("-- only a comment\n", "-- only a comment\n");
    check("module M;\n\n\n", "module M;\n");
}

/// `export "C"` is printed before its function, and its symbol as written,
/// escapes too (the resolver reports a symbol that is not a C identifier).
#[test]
fn export_symbols_keep_their_escapes() {
    fixed("export \"C\" fn add(a : Int, b : Int) -> Int { a + b }\n");
    fixed("export \"C\" = \"a\\\"b\\\\c\" fn f(x : Int) -> Int { x }\n");
}

/// The fixity declarations (`infixl 6 +, -;`) of the text of a module, as
/// `(operator, associativity, precedence)`.
fn declared_fixities(src: &str) -> Vec<(String, fixity::Assoc, u8)> {
    let mut out = Vec::new();
    for line in src.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("infix") else {
            continue;
        };
        let (assoc, rest) = if let Some(r) = rest.strip_prefix('l') {
            (fixity::Assoc::Left, r)
        } else if let Some(r) = rest.strip_prefix('r') {
            (fixity::Assoc::Right, r)
        } else {
            (fixity::Assoc::None, rest)
        };
        let rest = rest.trim_end_matches(';').trim();
        let (prec, names) = rest.split_once(' ').expect("a fixity declaration");
        let prec: u8 = prec.parse().expect("a precedence");
        for n in names.split(',') {
            out.push((n.trim().to_string(), assoc, prec));
        }
    }
    out
}

fn table(entries: &[fixity::Entry]) -> Vec<(String, fixity::Assoc, u8)> {
    let mut v: Vec<_> = entries
        .iter()
        .map(|(n, a, p)| (n.to_string(), *a, *p))
        .collect();
    v.sort();
    v
}

fn cirka_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).expect("a library directory") {
        let path = e.expect("a directory entry").path();
        if path.is_dir() {
            cirka_files(&path, out);
        } else if path.extension().is_some_and(|x| x == "cirka") {
            out.push(path);
        }
    }
}

#[test]
fn the_precedence_table_equals_the_libraries_declarations() {
    let lib = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lib/cirkalang");
    let prelude = std::fs::read_to_string(lib.join("core/Prelude.cirka")).expect("the Prelude");
    let mut declared = declared_fixities(&prelude);
    declared.sort();
    assert!(
        declared.len() > 20,
        "the Prelude's declarations were not read"
    );
    assert_eq!(
        declared,
        table(fixity::PRELUDE),
        "the table differs from the Prelude"
    );
    // The other library modules declare only what the table also holds.
    let mut files = Vec::new();
    cirka_files(&lib, &mut files);
    let mut others = Vec::new();
    for f in files.iter().filter(|f| !f.ends_with("core/Prelude.cirka")) {
        others.extend(declared_fixities(
            &std::fs::read_to_string(f).expect("a library file"),
        ));
    }
    others.sort();
    others.dedup();
    assert!(!others.is_empty(), "no other declarations were read");
    assert_eq!(
        others,
        table(fixity::LIBRARY),
        "the table differs from the libraries"
    );
}

/// The module `fn f() -> Bool {\n  <body>\n}\n`.
fn body_of(body: &str) -> String {
    format!("fn f() -> Bool {{\n  {body}\n}}\n")
}

#[test]
fn a_sequence_that_fits_stays_on_one_line() {
    fixed("fn f(x : Int) -> Bool { x == 1 || x == 2 && x /= 3 }\n");
    check(
        "fn f(x : Int) -> Bool {\n  x ==\n    1 ||\n    x == 2\n}\n",
        "fn f(x : Int) -> Bool {\n  x == 1 || x == 2\n}\n",
    );
}

#[test]
fn a_long_sequence_breaks_before_its_weakest_operators_only() {
    // The example of BUG-0212: `f == "sqrt"` stays on one line.
    check(
        "fn known(f : String) -> Bool {\n  f == \"sqrt\" || f == \"sin\" || f == \"cos\" || f == \"tan\" || \
         f == \"log\" || f == \"exp\" || f == \"abs\" || f == \"floor\"\n}\n",
        "fn known(f : String) -> Bool {\n  f == \"sqrt\"\n    || f == \"sin\"\n    || f == \"cos\"\n    \
         || f == \"tan\"\n    || f == \"log\"\n    || f == \"exp\"\n    || f == \"abs\"\n    \
         || f == \"floor\"\n}\n",
    );
}

#[test]
fn a_conjunction_of_comparisons_breaks_before_the_and() {
    // The style of the tests: `answer "…" == "…" && …`.
    check(
        &body_of(
            "answer \"one plus one\" == \"two\" && answer \"two plus two\" == \"four\" && \
             answer \"three plus three\" == \"six\"",
        ),
        &body_of(
            "answer \"one plus one\" == \"two\"\n    && answer \"two plus two\" == \"four\"\n    \
             && answer \"three plus three\" == \"six\"",
        ),
    );
}

#[test]
fn plus_and_append_have_one_strength_and_times_binds_tighter() {
    let (a, b, c) = ("a".repeat(30), "b".repeat(30), "c".repeat(30));
    // `++` and `+` are both `infixl 6`: a break before each.
    check(
        &body_of(&format!("{a} ++ {b} + {c} ++ {a} + {b}")),
        &body_of(&format!(
            "{a}\n    ++ {b}\n    + {c}\n    ++ {a}\n    + {b}"
        )),
    );
    // `*` binds tighter: `b * c` stays together.
    check(
        &body_of(&format!("{a} ++ {b} * {c} ++ {a} + {b}")),
        &body_of(&format!("{a}\n    ++ {b} * {c}\n    ++ {a}\n    + {b}")),
    );
}

#[test]
fn dollar_and_bind_chains_break_before_the_weakest_one_first() {
    let (a, b, c, d) = (
        "a".repeat(22),
        "b".repeat(23),
        "c".repeat(24),
        "d".repeat(13),
    );
    // `$` is the weakest: the chain of `>>=` is one operand, one step in.
    check(
        &body_of(&format!(
            "print $ foo {a} >>= bar {b} >>= baz {c} >>= qux {d}"
        )),
        &body_of(&format!(
            "print\n    $ foo {a}\n      >>= bar {b}\n      >>= baz {c}\n      >>= qux {d}"
        )),
    );
    // Only `>>=`: a break before each of them.
    let e = "e".repeat(30);
    check(
        &body_of(&format!("foo {a} >>= bar {b} >>= baz {e} >>= qux {e}")),
        &body_of(&format!(
            "foo {a}\n    >>= bar {b}\n    >>= baz {e}\n    >>= qux {e}"
        )),
    );
}

#[test]
fn a_run_that_does_not_fit_breaks_one_step_further() {
    let (a, b, c) = ("a".repeat(30), "b".repeat(30), "c".repeat(30));
    check(
        &body_of(&format!("{a} + {b} + {c} == d || e")),
        &body_of(&format!("{a} + {b} + {c}\n      == d\n    || e")),
    );
}

#[test]
fn an_operand_that_does_not_fit_breaks_inside_its_run() {
    let (a, b) = ("a".repeat(45), "b".repeat(45));
    check(
        &body_of(&format!("short == 1 || isValid {a} {b}")),
        &body_of(&format!("short == 1\n    || isValid\n      {a}\n      {b}")),
    );
}

#[test]
fn comments_in_a_sequence_are_kept_and_the_runs_stay_together() {
    let (a, b) = ("a".repeat(40), "b".repeat(40));
    let src = body_of(&format!("{a} == 1 || -- the second\n  {b} == 2 || c == 3"));
    let got = fmt(&src);
    assert!(got.contains("-- the second"), "{got}");
    assert!(got.contains(&format!("{a} == 1")), "{got}");
    assert_eq!(fmt(&got), got, "not idempotent");
}

#[test]
fn a_user_operator_keeps_the_layout_of_one_level() {
    // The formatter does not know the fixity of `<+>`: every operator
    // of the sequence is one level.
    let n = ["a", "b", "c", "d"].map(|c| c.repeat(30));
    check(
        &body_of(&format!("{} <+> {} == {} <+> {}", n[0], n[1], n[2], n[3])),
        &body_of(&format!(
            "{}\n    <+> {}\n    == {}\n    <+> {}",
            n[0], n[1], n[2], n[3]
        )),
    );
    // So does a backquoted name.
    let (a, b) = ("a".repeat(50), "b".repeat(50));
    check(
        &body_of(&format!("{a} `div` {b} + {a}")),
        &body_of(&format!("{a}\n    `div` {b}\n    + {a}")),
    );
}

#[test]
fn a_last_closed_operand_still_hugs_below_a_weaker_operator() {
    // `a && b == match … {…}`: the last operand is in the last run, which
    // keeps the start of the block on its line; only `&&` breaks.
    check(
        "fn f(y : Int) -> Bool {\n  y > 0 && y == match y {\n    0 => 1;\n    _ => 2;\n  }\n}\n",
        "fn f(y : Int) -> Bool {\n  y > 0\n    && y == match y {\n      0 => 1;\n      _ => 2;\n    }\n}\n",
    );
}
