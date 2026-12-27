use crate::lexer::{Tok, lex};
use crate::*;
use cirka_diagnostics::FileId;

fn toks(src: &str) -> Vec<Tok> {
    let (t, e) = lex(FileId(0), src);
    assert!(e.is_empty(), "{e:?}");
    t.into_iter().map(|t| t.tok).collect()
}

fn layout_str(src: &str) -> String {
    let (t, _) = lex(FileId(0), src);
    layout::layout(t)
        .into_iter()
        .map(|t| match t.tok {
            Tok::VLBrace => "{".to_string(),
            Tok::VSemi => ";".to_string(),
            Tok::VRBrace => "}".to_string(),
            Tok::Eof => String::new(),
            Tok::Kw(k) => k.name().to_string(),
            Tok::Int(n) => n.to_string(),
            other => other.describe().trim_matches('`').to_string(),
        })
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn parse_ok(src: &str) -> String {
    let (m, errs) = parse(FileId(0), src);
    assert!(
        errs.is_empty(),
        "{:?}",
        errs.iter().map(|e| &e.message).collect::<Vec<_>>()
    );
    print::print_module(&m)
}

#[test]
fn lexes_literals_and_names() {
    assert_eq!(
        toks("x A.B.y A.B 0xFF 1_000 1.5e3 'a' '\\n' \"s\\t\" ?h _ :: -> => <- ;"),
        vec![
            Tok::LIdent(vec![], "x".into()),
            Tok::LIdent(vec!["A".into(), "B".into()], "y".into()),
            Tok::UIdent(vec!["A".into()], "B".into()),
            Tok::Int(255),
            Tok::Int(1000),
            Tok::Float(1500.0),
            Tok::Char('a'),
            Tok::Char('\n'),
            Tok::Str("s\t".into()),
            Tok::Hole("h".into()),
            Tok::Underscore,
            Tok::Op(vec![], "::".into()),
            Tok::Arrow,
            Tok::FatArrow,
            Tok::LArrow,
            Tok::Semi,
            Tok::Eof,
        ]
    );
}

#[test]
fn comments_and_dash_operators() {
    assert_eq!(
        toks("a -- comment\n{- block {- nested -} -} b --> c"),
        vec![
            Tok::LIdent(vec![], "a".into()),
            Tok::LIdent(vec![], "b".into()),
            Tok::Op(vec![], "-->".into()),
            Tok::LIdent(vec![], "c".into()),
            Tok::Eof
        ]
    );
}

#[test]
fn lexical_errors_are_reported() {
    for src in ["'ab'", "\"abc", "{- open", "'\\q'", "1x", "0x", "€"] {
        let (_, e) = lex(FileId(0), src);
        assert!(!e.is_empty(), "no error for {src:?}");
    }
}

#[test]
fn columns_count_characters_and_tabs() {
    let (t, _) = lex(FileId(0), "a\tb c\n  d\te ω f");
    let cols: Vec<(u32, u32)> = t.iter().map(|t| (t.line, t.col)).collect();
    assert_eq!(
        cols,
        [
            (1, 1),
            (1, 9),
            (1, 11),
            (2, 3),
            (2, 9),
            (2, 11),
            (2, 13),
            (3, 0)
        ]
    );
    // A long line is lexed in linear time (the column of each token goes
    // on from the previous one).
    let long = "x + ".repeat(200_000);
    let (t, e) = lex(FileId(0), &long);
    assert!(e.is_empty());
    assert_eq!(t[t.len() - 2].col, 799_999); // the last `+`
}

#[test]
fn layout_inserts_braces() {
    assert_eq!(
        layout_str("f = do\n  a\n  b\ng = 1"),
        "; f = do { a ; b } ; g = 1 }"
    );
    assert_eq!(
        layout_str("x = let a = 1\n        b = 2\n    in a"),
        "; x = let { a = 1 ; b = 2 } in a }"
    );
    assert_eq!(
        layout_str("x = (case y of A => 1, 2)"),
        "; x = ( case y of { A => 1 } , 2 ) }"
    );
    assert_eq!(
        layout_str("x = let a = 1 in a"),
        "; x = let { a = 1 } in a }"
    );
}

#[test]
fn parses_declarations() {
    let src = r#"
module Main
import Core.List

infixl 6 +, -
data List (a : Type) where
  Nil  : List a
  (::) : a -> List a -> List a
data Maybe a = Nothing | Just a
data Vect : (0 n : Nat) -> (a : Type) -> Type where
  VNil  : Vect 0 a
  VCons : a -> Vect n a -> Vect (S n) a

map : (a -> b) -> List a -> List b
map f [] = []
map f (x :: xs) = f x :: map f xs

x ++ y = append x y
private swap : (1 p : (a, b)) -> (b, a)
swap (x, y) = (y, x)
"#;
    let out = parse_ok(src);
    let expected = "(module Main)
(import Core.List)
(infixl 6 + -)
(data List (a : Type)
  (Nil : (List a))
  (:: : (-> a (-> (List a) (List a)))))
(data Maybe a
  (Nothing )
  (Just a))
(data Vect : (-> (0 n : Nat) (-> (a : Type) Type))
  (VNil : (Vect 0 a))
  (VCons : (-> a (-> (Vect n a) (Vect (S n) a)))))
(sig (map) (-> (-> a b) (-> (List a) (List b))))
(def map (f []) [])
(def map (f (ops x :: xs)) (ops (f x) :: (map f xs)))
(def ++ (x y) (append x y))
(private sig (swap) (-> (1 p : (tuple a b)) (tuple b a)))
(def swap ((tuple x y)) (tuple y x))
";
    assert_eq!(out, expected);
}

#[test]
fn parses_expressions() {
    let src = r#"
main : IO ()
main = do
  x <- readInt
  let y = x + 1
      z = - y * 2
  if y > 0
    then printInt y
    else printInt (negate y)
  case z of
    0 => pure ()
    n => printInt n
  pure ()
f = \x, (1 y : Int) => (x : Int)
g = map (+ 1) . filter (`elem` xs) $ ys
h = {a : Type} -> (x : a) -> a
k = (x, y, ?hole, _)
"#;
    let out = parse_ok(src);
    let expected = "(sig (main) (IO ()))
(def main () (do (x <- readInt) (let (y = (ops x + 1)) (z = (ops neg y * 2))) (if (ops y > 0) (printInt y) (printInt (negate y))) (case z (0 => (pure ())) (n => (printInt n))) (pure ())))
(def f () (\\ (x (1 y : Int)) (the Int x)))
(def g () (ops (map (section + 1)) . (filter (section `elem` xs)) $ ys))
(def h () (-> {a : Type} (-> (x : a) a)))
(def k () (tuple x y ?hole _))
";
    assert_eq!(out, expected);
}

#[test]
fn syntax_errors_recover_per_declaration() {
    let src = "f = (1 +\ng : Int\ng = 2\nh = )\nk = 3\n";
    let (m, errs) = parse(FileId(0), src);
    assert_eq!(
        errs.len(),
        2,
        "{:?}",
        errs.iter().map(|e| &e.message).collect::<Vec<_>>()
    );
    let out = print::print_module(&m);
    assert!(
        out.contains("(sig (g) Int)")
            && out.contains("(def g () 2)")
            && out.contains("(def k () 3)"),
        "{out}"
    );
}

/// Deterministic fuzzing: truncations and token deletions of valid input
/// never make the lexer or parser panic.
#[test]
fn parser_never_panics() {
    let src = "module M\nimport A\ndata T a = A a | B\nf : (1 x : T Int) -> {n : Nat} -> Int\nf (A x) = case x of\n  0 => let y = 1 in y\n  _ => do { a <- b; pure (a, [1, 2]) }\ng = \\x => if x then (+ 1) else (`div` 2)\n";
    let chars: Vec<char> = src.chars().collect();
    let mut seed: u64 = 12345;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for i in 0..chars.len() {
        let s: String = chars[..i].iter().collect();
        let _ = parse(FileId(0), &s);
    }
    let pieces = [
        "(", ")", "[", "]", "{", "}", "=>", "->", "\\", "let", "in", "case", "of", "do", "if",
        "then", "else", ",", ";", "::", "-", "\n ", "\n", "data", "where", "`", "_", "?", ":",
    ];
    for _ in 0..3000 {
        let mut s = chars.clone();
        for _ in 0..(next() % 4 + 1) {
            let at = (next() as usize) % (s.len() + 1);
            if next() % 2 == 0 && at < s.len() {
                s.remove(at);
            } else {
                let p = pieces[(next() as usize) % pieces.len()];
                for (j, c) in p.chars().enumerate() {
                    s.insert(at + j, c);
                }
            }
        }
        let s: String = s.into_iter().collect();
        let _ = parse(FileId(0), &s);
        let _ = parse_expr(FileId(0), &s);
    }
}

#[test]
fn parses_tests_in_source_files() {
    let src = "f : Int\nf = 1\ntest \"one\" = check f\ntests where\n  h : Int\n  h = 2\n  test \"two\" = check h\n";
    let out = parse_ok(src);
    assert!(out.contains("(test \"one\""), "{out}");
    assert!(out.contains("(tests (sig (h)"), "{out}");
    assert!(out.contains("(test \"two\""), "{out}");
    // `test` without a string literal is an ordinary name.
    let out = parse_ok("test : Int -> Int\ntest x = x\n");
    assert!(out.contains("(def test (x)"), "{out}");
    // Nested `tests` blocks are rejected.
    let (_, errs) = parse(FileId(0), "tests where\n  tests where\n    x = 1\n");
    assert!(
        errs.iter().any(|e| e.message.contains("nested")),
        "{errs:?}"
    );
}

#[test]
fn strips_or_expands_tests() {
    let src =
        "f : Int\nf = 1\ntest \"one\" = f\ntests where\n  h : Int\n  h = 2\n  test \"two\" = h\n";
    let (mut m, _) = parse(FileId(0), src);
    testing::strip(&mut m);
    assert_eq!(m.decls.len(), 2);
    let (mut m, _) = parse(FileId(0), src);
    let ex = testing::expand(&mut m);
    assert!(ex.errors.is_empty());
    let names: Vec<(&str, &str)> = ex
        .tests
        .iter()
        .map(|t| (t.name.as_str(), t.def.as_str()))
        .collect();
    assert_eq!(names, [("one", "test$0"), ("two", "test$1")]);
    for n in ["h", "test$0", "test$1"] {
        assert!(ex.test_only.contains(n), "{n}");
    }
    assert!(!ex.test_only.contains("f"));
    let out = print::print_module(&m);
    assert!(out.contains("(private sig (test$0) (IO ()))"), "{out}");
}

#[test]
fn parses_extern_declarations() {
    // spec-v0.0.6.md §1.1, §1.4, §1.5: the declarations of extern blocks.
    let src = "extern \"C\" link \"z\" where\n  type ZInternal\n  type Bytef = CUChar\n  const MAX : CInt = -15\n  const NAME : String = \"z\"\n  const HALF : CDouble = 0.5\n  enum Flush : CInt where\n    Z_NO_FLUSH = 0\n    Z_BAD = -2\n  struct Point where\n    x : CInt\n    y : CArray 2 CFloat\n  packed struct P where\n    a : CChar\n  union U where\n    i : CInt\n  deflate : (strm : Ptr ZStream) -> CInt -> IO CInt\n  \"deflateInit_\" deflateInit : Ptr ZStream -> IO CInt\n  printf : Ptr CChar -> ... -> CInt -> IO CInt\n  \"dynamic\" call : FunPtr (CInt -> IO CInt) -> CInt -> IO CInt\n  type : CInt -> CInt\n";
    assert_eq!(
        parse_ok(src),
        "(extern \"C\" (link \"z\") \
         (deflate (-> (strm : (Ptr ZStream)) (-> CInt (IO CInt)))) \
         (deflateInit (symbol \"deflateInit_\") (-> (Ptr ZStream) (IO CInt))) \
         (printf (variadic 1) (-> (Ptr CChar) (-> CInt (IO CInt)))) \
         (call (symbol \"dynamic\") (-> (FunPtr (-> CInt (IO CInt))) (-> CInt (IO CInt)))) \
         (type (-> CInt CInt)) \
         (type ZInternal) (type Bytef CUChar) (const MAX CInt (ops neg 15)) \
         (const NAME String \"z\") (const HALF CDouble 0.5) \
         (enum Flush CInt (Z_NO_FLUSH 0) (Z_BAD (ops neg 2))) \
         (struct Point (x CInt) (y (CArray 2 CFloat))) (packed-struct P (a CChar)) \
         (union U (i CInt)))\n"
    );
    // Errors: two `...`, a lower-case type name, a missing literal.
    let (_, errs) = parse(
        FileId(0),
        "extern \"C\" where\n  f : CInt -> ... -> ... -> IO ()\n  type foo\n  const X : CInt = y\n",
    );
    let msgs: Vec<String> = errs
        .iter()
        .map(|e| format!("{}: {}", e.code.as_deref().unwrap_or(""), e.message))
        .collect();
    assert_eq!(
        msgs,
        [
            "E1273: a function has one `...`",
            "E1002: expected a name starting with an upper-case letter, found `foo`",
            "E1002: expected a literal, found `y`",
        ]
    );
}

/// An operation of an `effect` has no precondition (BUG-0073): `requires`
/// is E1008 at its keyword, with the message of the v2 syntax (before, its
/// predicate was elaborated as a type: E1121, which did not say why). A
/// function keeps its `requires`.
#[test]
fn effect_operations_have_no_preconditions() {
    let (_, errs) = parse(
        FileId(0),
        "effect Sink where\n  emit : Int -> ()\n    requires 1 > 2\n",
    );
    let ms: Vec<String> = errs
        .iter()
        .map(|e| format!("{}: {}", e.code.as_deref().unwrap_or(""), e.message))
        .collect();
    assert_eq!(
        ms,
        ["E1008: an operation of an `effect` has no precondition"]
    );
    let (_, v2) = parse_v2(
        FileId(0),
        "effect Sink { fn emit(Int) -> () requires (1 > 2); }\n",
    );
    assert_eq!(v2.len(), 1, "{v2:?}");
    assert_eq!(errs[0].message, v2[0].message);
    assert_eq!(errs[0].labels[0].message, v2[0].labels[0].message);
    assert_eq!(errs[0].help, v2[0].help);
    let (start, end) = (errs[0].labels[0].span.start, errs[0].labels[0].span.end);
    assert_eq!(end - start, "requires".len() as u32);
    parse_ok("f : (n : Int) -> Int\n  requires n > 0\nf n = n\n");
    // One error for each operation, however many `requires` it has, as in
    // the v2 syntax (review of Unit S3).
    let (_, errs) = parse(
        FileId(0),
        "effect Sink where\n  emit : Int -> ()\n    requires 1 > 2\n    requires 2 > 3\n  \
         other : Int -> ()\n    requires 1 > 2\n",
    );
    let codes: Vec<_> = errs.iter().map(|e| e.code.as_deref()).collect();
    assert_eq!(codes, [Some("E1008"), Some("E1008")], "{errs:?}");
    assert_ne!(errs[0].labels[0].span, errs[1].labels[0].span);
}

#[test]
fn effect_operations_declare_their_variables() {
    // FEAT-0305: the operations bind the parameters of the effect and the
    // row themselves, in the order and at the positions where the legacy
    // syntax bound them implicitly (the v2 syntax does not).
    let src = "effect State (s : Type) where\n  get : s\n  put : s -> ()\n";
    let (mut m, errs) = parse(FileId(0), src);
    assert!(errs.is_empty(), "{errs:?}");
    assert!(effect::expand(&mut m));
    let out = print::print_module(&m);
    assert!(
        out.contains("(sig (get) (-> {0 s : _} (-> {0 es : _} "),
        "{out}"
    );
    assert!(
        out.contains("(sig (put) (-> {0 s : _} (-> {0 es : _} "),
        "{out}"
    );
    // The v2 syntax expands to the same declarations.
    let (mut m2, errs) = parse_v2(
        FileId(0),
        "effect State(s : Type) {\n  fn get() -> s;\n  fn put(s) -> ();\n}\n",
    );
    assert!(errs.is_empty(), "{errs:?}");
    assert!(effect::expand(&mut m2));
    assert_eq!(print::print_module(&m2), out);
}

/// Parses `src` in the legacy syntax on a thread with a large stack whose
/// budget is `budget` bytes (as the compiler's thread declares it),
/// returning the code, message and start of each error.
fn parse_with_budget(src: String, budget: usize) -> Vec<(Option<String>, String, u32)> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            cirka_diagnostics::stack::set_budget(budget);
            let (_, errs) = parse(FileId(0), &src);
            errs.iter()
                .map(|d| {
                    let start = d.primary_span().map_or(0, |s| s.start);
                    (d.code.clone(), d.message.clone(), start)
                })
                .collect()
        })
        .unwrap()
        .join()
        .unwrap()
}

/// The legacy parser has no limit of its own on nesting: an expression
/// nested more deeply than the stack budget allows is reported once
/// (E1010), inside the nest, instead of overflowing the stack; the errors
/// that its abandoned parse would cause are dropped. Patterns and types
/// nest too. A shallower one parses with the same budget (BUG-0069).
#[test]
fn nesting_beyond_the_stack_budget() {
    let n = 10_000;
    let (open, close) = ("(".repeat(n), ")".repeat(n));
    let sources = [
        format!("module Main\n\nf : Int\nf = {open}1{close}\n"),
        format!("module Main\n\nf : Int -> Int\nf {open}x{close} = x\n"),
        format!("module Main\n\nf : {open}Int{close}\nf = 1\n"),
    ];
    for src in sources {
        let errs = parse_with_budget(src, 2 << 20);
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert_eq!(errs[0].0.as_deref(), Some("E1010"), "{errs:?}");
        assert_eq!(errs[0].1, "the program is nested too deeply");
        assert!(errs[0].2 > 100, "not inside the nest: {errs:?}");
    }
    let shallow = format!(
        "module Main\n\nf : Int\nf = {}1{}\n",
        "(".repeat(50),
        ")".repeat(50)
    );
    assert_eq!(parse_with_budget(shallow, 2 << 20), vec![]);
}
