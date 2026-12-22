//! `--to-v2` on small legacy modules, with the library of the repository:
//! each result must also resolve as a v2 module.

use super::*;
use cirkalang_resolve::FsLoader;
use std::path::PathBuf;

fn loader() -> FsLoader {
    let lib = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../lib/cirkalang");
    FsLoader {
        roots: vec![lib.join("core"), lib.join("std")],
        own_roots: 0,
    }
}

/// Converts the legacy module `src` (with the sorts of its type variables
/// when `sorts`), and checks that the result resolves.
fn convert(src: &str, sorts: bool) -> Result<String, FmtError> {
    let mut sm = SourceMap::new();
    let file = sm.add("Main.cirka", src);
    let info = analyze_legacy(&mut sm, file, src, &mut loader(), sorts)
        .unwrap_or_else(|ds| panic!("the legacy module does not resolve: {ds:?}"));
    let out = to_v2(file, src, &info)?;
    check_v2_resolves(&mut sm, "Main.cirka", &out, &mut loader())?;
    Ok(out)
}

#[track_caller]
fn v2(src: &str) -> String {
    match convert(src, true) {
        Ok(out) => out,
        Err(e) => panic!("{:#?}", e.into_diagnostics()),
    }
}

/// The messages and labels of what cannot be converted.
#[track_caller]
fn unconvertible(src: &str) -> Vec<(String, String)> {
    match convert(src, true) {
        Err(FmtError::Unconvertible(ds)) => ds
            .into_iter()
            .map(|d| {
                assert_eq!(d.code.as_deref(), Some("E1012"));
                let label = d
                    .labels
                    .first()
                    .map(|l| l.message.clone())
                    .unwrap_or_default();
                (d.message, label)
            })
            .collect(),
        Ok(out) => panic!("converted:\n{out}"),
        Err(e) => panic!("{:#?}", e.into_diagnostics()),
    }
}

#[test]
fn converts_clauses_to_a_match() {
    let out = v2("module Main

-- The length.
len : List a -> Int
len [] = 0
len (_ :: xs) = 1 + len xs

zipSum : List Int -> List Int -> Int
zipSum (x :: xs) (y :: ys) = x + y + zipSum xs ys
zipSum _ _ = 0

main : IO ()
main = printInt (len [1, 2] + zipSum [1] [2])
");
    assert_eq!(
        out,
        "module Main;

-- The length.
fn len[implicit a : Type](x0 : List a) -> Int {
  match x0 {
    [] => 0;
    _ :: xs => 1 + len xs;
  }
}

fn zipSum(x0 : List Int, x1 : List Int) -> Int {
  match (x0, x1) {
    (x :: xs, y :: ys) => x + y + zipSum xs ys;
    (_, _) => 0;
  }
}

fn main() -> IO () { printInt (len [1, 2] + zipSum [1] [2]) }
"
    );
}

#[test]
fn names_parameters_without_capturing() {
    let out = v2("module Main

n : Int
n = 5

-- The variable of the clauses (it may hide a global that the body does
-- not use), renamed in the clauses whose variable is another one.
f : Int -> Int -> Int
f x 0 = x
f y k = y + k

-- `n` of the signature would capture the global in the body.
g : (n : Int) -> Int
g m = m + n

-- So would the variable `n` of the second clause.
p : Int -> Int
p 0 = n
p n = n

-- Unused.
k : Int -> Int
k _ = n

main : IO ()
main = printInt (f 1 2 + g 3 + p 4 + k 5)
");
    assert!(
        out.contains(
            "fn f(x : Int, k : Int) -> Int {
  match k {
    0 => x;
    k => x + k;
  }
}"
        ),
        "{out}"
    );
    assert!(out.contains("fn g(m : Int) -> Int { m + n }"), "{out}");
    assert!(
        out.contains(
            "fn p(x0 : Int) -> Int {
  match x0 {
    0 => n;
    x0 => x0;
  }
}"
        ),
        "{out}"
    );
    assert!(out.contains("fn k(_ : Int) -> Int { n }"), "{out}");
}

#[test]
fn writes_the_type_variables_in_brackets() {
    let src = "module Main

data Box (a : LType) = MkBox a

unbox : {a : LType} -> (1 b : Box a) -> a
unbox (MkBox x) = x

pair : a -> b -> (a, b)
pair x y = (x, y)

trait Sized a where
  size : a -> Int

impl Sized (Box a) where
  size _ = 1

main : IO ()
main = printInt (size (MkBox 3) + fst (pair 1 2))
";
    let out = v2(src);
    assert!(
        out.contains("fn pair[implicit a : Type, implicit b : Type](x : a, y : b) -> (a, b)"),
        "{out}"
    );
    assert!(out.contains("impl[erased a : _] Sized (Box a) {"), "{out}");
    // Without the sorts.
    let out = convert(src, false).unwrap();
    assert!(
        out.contains("fn pair[implicit a : _, implicit b : _](x : a, y : b) -> (a, b)"),
        "{out}"
    );
}

/// A variable that a legacy `impl` declares with the type of a value is
/// passed at run time: `many` in the v2 syntax, where `implicit` erases it
/// (open item 19 of 12-cirkalang.md §9.1). A type, and a sort `_` that the
/// head solves as a type, stay `implicit`; the variables that the head
/// binds are `erased`. The elaborator decides a `_`; without the sorts,
/// the sorts as they are written do (`_` erased).
#[test]
fn passes_the_values_of_impls_at_run_time() {
    let src = "module Main

data Tagged (n : Int) (a : Type) = MkTagged a

trait Width a where
  width : a -> Int

impl {n : Int} -> {a : Type} -> Width (Tagged n a) where
  width _ = n

trait Height a where
  height : a -> Int

impl {n : _} -> {a : _} -> Height (Tagged n a) where
  height _ = n

trait Name a where
  name : a -> Int

impl Name (Tagged n a) where
  name _ = 0

main : IO ()
main = printInt (width (MkTagged 1 : Tagged 3 Int) + height (MkTagged 2 : Tagged 4 Int))
";
    let out = v2(src);
    for line in [
        "impl[many n : Int, implicit a : Type] Width (Tagged n a) {",
        "impl[many n : _, implicit a : _] Height (Tagged n a) {",
        "impl[erased n : _, erased a : _] Name (Tagged n a) {",
    ] {
        assert!(out.contains(line), "{line}\n{out}");
    }
    let out = convert(src, false).unwrap();
    for line in [
        "impl[many n : Int, implicit a : Type] Width (Tagged n a) {",
        "impl[implicit n : _, implicit a : _] Height (Tagged n a) {",
    ] {
        assert!(out.contains(line), "{line}\n{out}");
    }
}

#[test]
fn keeps_preconditions_on_their_parameters() {
    let out = v2("module Main

divide : (n : Int) -> (d : Int) -> Int
  requires d /= 0
divide n d = n / d

first : Int -> Int -> Int
  requires True
first a _ = a

curried : Int -> Int -> Int
  requires True
curried a = \\b => a + b

main : IO ()
main = printInt (divide 6 3 + first 1 2 + curried 1 2)
");
    assert!(
        out.contains("fn divide(n : Int, refined(d : Int | d /= 0)) -> Int { n / d }"),
        "{out}"
    );
    assert!(
        out.contains("fn first(a : Int, refined(x1 : Int | True)) -> Int { a }"),
        "{out}"
    );
    assert!(
        out.contains("fn curried(a : Int) -> (refined(v : Int | True)) -> Int { \\b => a + b }"),
        "{out}"
    );
}

#[test]
fn writes_expressions_in_their_one_form() {
    let out = v2("module Main

-- Two names of one type; bindings in one block.
f, g : (x, y : Int) -> Int
f x y = let h a _ = a in let k = 1 in h x k + y
g x y = x

main : IO ()
main = do
  let a = 1
  let b = 2
  printInt (f a b + g a b)
");
    assert!(
        out.contains("fn f(x : Int, y : Int) -> Int { let h = \\a, _ => a; let k = 1; h x k + y }"),
        "{out}"
    );
    assert!(out.contains("fn g(x : Int, y : Int) -> Int { x }"), "{out}");
    assert!(
        out.contains(
            "fn main() -> IO () do {
  let a = 1;
  let b = 2;
  printInt (f a b + g a b)
}"
        ),
        "{out}"
    );
}

#[test]
fn writes_comments_as_lines_and_tabs_as_escapes() {
    let out = v2("module Main

{- A block comment
   of two lines. -}
main : IO ()
main = putStrLn \"a\tb\" -- after\tit
");
    // A comment at the end of the line of a body stays after the body (in
    // its block), not after the `}` that the conversion adds.
    assert_eq!(
        out,
        "module Main;

-- A block comment
-- of two lines.
fn main() -> IO () {
  putStrLn \"a\\tb\" -- after     it
}
"
    );
}

#[test]
fn keeps_comments_at_the_ends_of_their_lines() {
    // A comment after a branch stays in it, not in the next one; two
    // comments on one line become two lines, never one comment.
    let out = v2("module Main

sign : Int -> Int
sign x = if x > 0 then 1 -- positive
  else 0 -- zero or negative

f : Int -> Int
f x = x {- inline -} + {- second -} 1

main : IO ()
main = printInt (3 {- three -} + {- four -} 4)
");
    assert_eq!(
        out,
        "module Main;

fn sign(x : Int) -> Int {
  if (x > 0) {
    1 -- positive
  } else {
    0 -- zero or negative
  }
}

fn f(x : Int) -> Int {
  x
    + -- inline
    -- second
    1
}

fn main() -> IO () {
  printInt
    (3
      + -- three
      -- four
      4)
}
"
    );
}

#[test]
fn reports_the_operators_that_the_v2_syntax_reserves() {
    // A constructor operator, where it is declared and in patterns.
    let got = unconvertible(
        "module Main

data P = Int :*/: Int

first : P -> Int
first (a :*/: _) = a

main : IO ()
main = printInt (first (1 :*/: 2))
",
    );
    let messages: Vec<&str> = got.iter().map(|(m, _)| m.as_str()).collect();
    assert_eq!(
        messages, ["the operator `:*/:` contains `*/`, which the v2 syntax reserves"; 3],
        "{got:#?}"
    );
}

/// Whether the parse failed, and the code, message and first label of each
/// diagnostic.
type Reported = (bool, Vec<(Option<String>, String, Option<String>)>);

/// Converts `src` on a thread whose stack budget is small (as `cirka fmt`
/// declares the budget of its thread).
fn to_v2_within_small_budget(src: String) -> Reported {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            cirka_diagnostics::stack::set_budget(256 << 10);
            let (syntax, ds) = match to_v2(FileId(0), &src, &LegacyInfo::default()) {
                Err(FmtError::Syntax(ds)) => (true, ds),
                Err(FmtError::Unconvertible(ds)) => (false, ds),
                Ok(out) => panic!("converted:\n{out}"),
                Err(e) => panic!("{:#?}", e.into_diagnostics()),
            };
            let ds = ds
                .into_iter()
                .map(|d| {
                    let label = d.labels.first().map(|l| l.message.clone());
                    (d.code, d.message, label)
                })
                .collect();
            (syntax, ds)
        })
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn stops_where_the_stack_budget_ends() {
    // Deeper than the budget of the thread's stack: reported once instead
    // of overflowing the stack. Parentheses nest in the legacy parser,
    // which stops first (E1010, BUG-0069).
    let n = 400;
    let src = format!(
        "module Main\n\nmain : IO ()\nmain = printInt ({}1{})\n",
        "id (".repeat(n),
        ")".repeat(n)
    );
    assert_eq!(
        to_v2_within_small_budget(src),
        (
            true,
            vec![(
                Some("E1010".to_string()),
                "the program is nested too deeply".to_string(),
                Some("nested too deeply here".to_string())
            )]
        )
    );
    // The arguments of an application are read in a loop, but each one
    // nests the application once more, which the conversion recurses into:
    // the conversion stops (E1012).
    let n = 5_000;
    let src = format!("module Main\n\nf : Int\nf = g{}\n", " 1".repeat(n));
    assert_eq!(
        to_v2_within_small_budget(src),
        (
            false,
            vec![(
                Some("E1012".to_string()),
                "this declaration is nested too deeply for the v2 syntax".to_string(),
                Some("nested too deeply".to_string())
            )]
        )
    );
}

#[test]
fn reports_what_the_v2_syntax_cannot_write() {
    let got = unconvertible(
        "module Main
import Data.Borrow

match : Int -> Int
match x = x

late : Int -> {a : Type} -> a -> a
late _ y = y

twice : Int -> Int
twice x = x
twice y = y + 1

lend : (1 x : Int) -> (Int, Int)
lend x = let f = borrow in (x, 0)

main : IO ()
main = printInt (match 1 + twice 2)
",
    );
    let messages: Vec<&str> = got.iter().map(|(m, _)| m.as_str()).collect();
    assert_eq!(
        messages,
        [
            "`match` is a keyword of the v2 syntax",
            "an implicit parameter after an explicit one cannot be written in a v2 `fn` header",
            "the clauses of `twice` after the first are never used",
            "`borrow` is used as a function here, which the v2 syntax writes only as `borrow x as a [in r] { … }`",
            "`match` is a keyword of the v2 syntax",
        ],
        "{got:#?}"
    );
}
