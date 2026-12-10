use crate::lexer::{Tok, lex};
use crate::*;
use cirka_diagnostics::FileId;

fn toks(src: &str) -> Vec<Tok> {
    let l = lex(FileId(0), src);
    assert!(l.errors.is_empty(), "{:?}", l.errors);
    l.tokens.into_iter().map(|t| t.tok).collect()
}

fn ok(src: &str) -> String {
    let (m, errs) = parse(FileId(0), src);
    assert!(
        errs.is_empty(),
        "unexpected errors: {:?}",
        errs.iter().map(|d| &d.message).collect::<Vec<_>>()
    );
    print::print_module(&m)
}

fn err(src: &str) -> Vec<String> {
    let (_, errs) = parse(FileId(0), src);
    assert!(!errs.is_empty(), "expected a syntax error");
    errs.iter().map(|d| d.message.clone()).collect()
}

#[test]
fn lexes_names_and_literals() {
    use Tok::*;
    assert_eq!(
        toks("M.x M.N.T M.+ x.y Foo.where 0x1F 1.5e3 'a' '\\n' \"a\\&b\\x41\""),
        vec![
            VarId(Some("M".into()), "x".into()),
            ConId(Some("M.N".into()), "T".into()),
            VarSym(Some("M".into()), "+".into()),
            VarId(None, "x".into()),
            VarSym(None, ".".into()),
            VarId(None, "y".into()),
            ConId(None, "Foo".into()),
            VarSym(None, ".".into()),
            Kw(crate::lexer::Kw::Where),
            Int(31),
            Float(1500.0),
            Char('a' as u32),
            Char('\n' as u32),
            Str("abA".into()),
            Eof
        ]
    );
    // `-->` is an operator, `--` starts a comment; `{- -}` nests.
    assert_eq!(
        toks("a --> b -- c\n{- x {- y -} z -} d"),
        vec![
            VarId(None, "a".into()),
            VarSym(None, "-->".into()),
            VarId(None, "b".into()),
            VarId(None, "d".into()),
            Eof
        ]
    );
    assert_eq!(
        toks("[1..10] \\SOH"),
        vec![
            LBracket,
            Int(1),
            DotDot,
            Int(10),
            RBracket,
            Backslash,
            ConId(None, "SOH".into()),
            Eof
        ]
    );
    assert_eq!(
        toks("'\\SOH' '\\SO' '\\^A' '\\DEL'")[..4],
        [Char(0x01), Char(0x0e), Char(0x01), Char(0x7f)]
    );
}

#[test]
fn lexes_surrogates_in_literals() {
    // Haskell's `Char` includes the surrogates (U+D800–DFFF), which
    // Rust's `char` does not (BUG-0068); a string keeps them in
    // generalized UTF-8.
    use Tok::*;
    // `\&` ends the escape: `b` is a hex digit (`"a\xDC80b"` is U+DC80B).
    let t = toks("'\\xD800' '\\56319' '\\o157777' \"a\\xDC80\\&b\" \"\\x10FFFF\"");
    assert_eq!(t[..3], [Char(0xD800), Char(0xDBFF), Char(0xDFFF)]);
    let Str(s) = &t[3] else {
        panic!("{:?}", t[3]);
    };
    assert_eq!(s.codes().collect::<Vec<_>>(), [0x61, 0xDC80, 0x62]);
    assert_eq!(s.as_bytes(), b"a\xED\xB2\x80b");
    assert_eq!(s.as_str(), None);
    assert_eq!(format!("{s:?}"), "\"a\\u{dc80}b\"");
    assert_eq!(s.to_string_lossy(), "a\u{FFFD}b");
    let Str(s) = &t[4] else {
        panic!("{:?}", t[4]);
    };
    assert_eq!(s.as_str(), Some("\u{10FFFF}"));
    assert_eq!(ast::show_char(0xD800), "'\\u{d800}'");
    // Codes beyond U+10FFFF are still errors.
    for src in ["'\\x110000'", "\"\\1114112\""] {
        let l = lex(FileId(0), src);
        assert!(
            l.errors
                .first()
                .is_some_and(|e| e.message.contains("character code out of range")),
            "{src}: {:?}",
            l.errors
        );
    }
}

#[test]
fn language_pragmas() {
    let l = lex(
        FileId(0),
        "{-# LANGUAGE BangPatterns, LambdaCase #-}\n{-# OPTIONS_GHC -O2 #-}\nmodule M where\n",
    );
    let names: Vec<&str> = l.extensions.iter().map(|e| e.0.as_str()).collect();
    assert_eq!(names, ["BangPatterns", "LambdaCase"]);
}

#[test]
fn lexical_errors() {
    let l = lex(FileId(0), "x = \"abc\ny = 'ab'\nz = {- open");
    assert_eq!(l.errors.len(), 3, "{:?}", l.errors);
}

/// The layout example of Report §10.3.
#[test]
fn report_layout_example() {
    let out = ok(r#"module AStack( Stack, push, pop, top, size ) where
data Stack a = Empty
             | MkStack a (Stack a)

push :: a -> Stack a -> Stack a
push x s = MkStack x s

size :: Stack a -> Int
size s = length (stkToLst s)  where
           stkToLst  Empty         = []
           stkToLst (MkStack x s)  = x:xs where xs = stkToLst s

pop :: Stack a -> (a, Stack a)
pop (MkStack x s)
  = (x, case s of r -> i r where i x = x) -- (pop Empty) is an error

top :: Stack a -> a
top (MkStack x s) = x                     -- (top Empty) is an error
"#);
    let expected = r#"(module AStack
  (exports Stack push pop top size)
  (data Stack (a)
    (con Empty )
    (con MkStack a (Stack a))
  )
  (sig (push) (-> a (-> (Stack a) (Stack a))))
  (fun push (x s)
    ((MkStack x) s)
  )
  (sig (size) (-> (Stack a) Int))
  (fun size (s)
    (length (paren (stkToLst s)))
    (where
      (fun stkToLst (Empty)
        []
      )
      (fun stkToLst ((MkStack x s))
        (ops x `:` xs)
        (where
          (fun xs ()
            (stkToLst s)
          )
        )
      )
    )
  )
  (sig (pop) (-> (Stack a) (tuple a (Stack a))))
  (fun pop ((MkStack x s))
    (tuple x (case s (r -> (i r) (where (fun i (x) x ) ))))
  )
  (sig (top) (-> (Stack a) a))
  (fun top ((MkStack x s))
    x
  )
)
"#;
    assert_eq!(out, expected);
}

#[test]
fn parse_error_rule_closes_blocks() {
    // `let` on one line: `in` closes the implicit block.
    let out =
        ok("f = let x = 1; y = 2 in x\ng = (case 1 of 1 -> 2)\nh = [x | let y = 1, x <- [y]]\n");
    assert!(
        out.contains("(let ((fun x () 1 ) (fun y () 2 )) x)"),
        "{out}"
    );
    assert!(out.contains("(paren (case 1 (1 -> 2)))"), "{out}");
    assert!(
        out.contains("(listcomp x (let (fun y () 1 )) (<- x [y]))"),
        "{out}"
    );
    // `do` inside parentheses and a trailing `where`.
    let out = ok("main = print (do x <- [1]; return x)\n  where y = 1\n");
    assert!(out.contains("(do (<- x [1]) (return x))"), "{out}");
    assert!(out.contains("(where"), "{out}");
}

#[test]
fn nested_layout_and_do() {
    let out = ok(r#"main :: IO ()
main = do
  let xs = [1, 2, 3]
      n = length xs
  if n > 2
    then putStrLn "big"
    else return ()
  mapM_ print xs
  case xs of
    [] -> return ()
    (y:_) | y > 0 -> print y
          | otherwise -> return ()
"#);
    assert!(
        out.contains("(let (fun xs () [1 2 3] ) (fun n () (length xs) ))"),
        "{out}"
    );
    assert!(
        out.contains("(if (ops n `>` 2) (putStrLn \"big\") (return ()))"),
        "{out}"
    );
    assert!(
        out.contains(
            "((ops y `:` _) -> (| ((ops y `>` 0)) (print y)) (| (otherwise) (return ())))"
        ),
        "{out}"
    );
}

#[test]
fn do_and_if_then_else() {
    let out = ok("main = do\n  if True\n  then return ()\n  else return ()\n");
    assert!(
        out.contains("(do (if True (return ()) (return ())))"),
        "{out}"
    );
}

#[test]
fn expressions() {
    let (e, errs) = parse_expr(
        FileId(0),
        "(\\x y -> x + y * 2) (- 3) `div` f $ (+ 1) . (`elem` xs) . (2 ^) . (,) 1 . (, True)",
    );
    assert!(errs.is_empty(), "{errs:?}");
    let s = print::expr(&e.unwrap());
    assert_eq!(
        s,
        "(ops ((paren (\\ (x y) (ops x `+` y `*` 2))) (paren (ops neg 3))) `div` f `$` (section `+` 1) `.` (section `elem` xs) `.` (section 2 `^`) `.` ((,) 1) `.` (tuple-section _ True))"
    );
    let (e, _) = parse_expr(
        FileId(0),
        "[x * y | x <- [1..3], odd x, y <- [x, x+2 .. 9]]",
    );
    assert_eq!(
        print::expr(&e.unwrap()),
        "(listcomp (ops x `*` y) (<- x (range 1 _ 3)) (odd x) (<- y (range x (ops x `+` 2) 9)))"
    );
    let (e, _) = parse_expr(FileId(0), "P { px = 1, py } { px = 2 } :: P");
    assert_eq!(
        print::expr(&e.unwrap()),
        "(:: (update (record P (px 1) py) (px 2)) P)"
    );
}

#[test]
fn declarations() {
    let out = ok(r#"module M (T(..), (+++), module N, f) where
import qualified Data.List as L hiding (sort)
import Prelude (Maybe(..), (++), map)
infixr 5 +++, `cons`
data T a = Leaf | Node !(T a) a (T a) | a :+: a deriving (Eq, Show)
newtype W = W { unW :: Int }
type S = [Char]
class Eq a => C a where
  op :: a -> a
  op = id
instance C Int where op x = x + 1
(+++) :: [a] -> [a] -> [a]
xs +++ ys = foldr (:) ys xs
f :: (Ord a, Show a) => a -> String
f !x | x > x = "no"
     | otherwise = show x
(a, b) = (1, 2)
Just z = Nothing
g n@(Just _) ~(x:_) (-1) = 0
foreign import ccall unsafe "math.h sin" c_sin :: Double -> Double
"#);
    let expected = r#"(module M
  (exports T(..) +++ (module N) f)
  (import Data.List qualified as L hiding (sort))
  (import Prelude (Maybe(..) ++ map))
  (infixr 5 +++ cons)
  (data T (a)
    (con Leaf )
    (con Node !(T a) a (T a))
    (con :+: a a)
    (deriving Eq Show)
  )
  (newtype W ()
    (con W (record (unW Int)))
  )
  (type S () [Char])
  (class ((Eq a)) C (a)
    (sig (op) (-> a a))
    (fun op ()
      id
    )
  )
  (instance () C Int
    (fun op (x)
      (ops x `+` 1)
    )
  )
  (sig (+++) (-> [a] (-> [a] [a])))
  (fun +++ (xs ys)
    (((foldr :) ys) xs)
  )
  (sig (f) (=> ((Ord a) (Show a)) (-> a String)))
  (fun f (!x)
    (| ((ops x `>` x)) "no")
    (| (otherwise) (show x))
  )
  (patbind (tuple a b)
    (tuple 1 2)
  )
  (patbind (Just z)
    Nothing
  )
  (fun g (n@(Just _) ~(ops x `:` _) -1)
    0
  )
  (foreign import ccall "math.h sin" c_sin (-> Double Double))
)
"#;
    assert_eq!(out, expected);
}

#[test]
fn syntax_errors_do_not_panic() {
    let msgs = err("f x = if x then 1\n");
    assert!(
        msgs.iter().any(|m| m.contains("expected keyword `else`")),
        "{msgs:?}"
    );
    err("data = 1\n");
    err("f = (1, \n");
    err("main = do\n");
    err("x :: \n");
    // Arbitrary garbage must not panic or loop.
    for src in [
        ")))",
        "(((",
        "let in",
        "where where",
        "f = \\ ->",
        "case of",
        "{ ; }",
        "import",
        "module",
        "data T = | |",
        "f = [1 ..",
        "x = y {",
        "instance",
        "infixl 99 +",
        "`",
        "f = \\case\n",
        "f = if | x -> 1\n",
        "x = 'a",
        // GADT and existential syntax (FEAT-0140).
        "data T where C ::",
        "data T :: where",
        "data T :: Type ->",
        "data T where C, :: T",
        "data T where (:+) ::",
        "data T where { C :: { } -> }",
        "data T a where { C :: { x :: } -> T }",
        "data T where C :: Int %",
        "data T where C :: Int % 2 -> T",
        "data T where C :: !",
        "data T where C :: forall",
        "data T where C :: forall a.",
        "data T where C :: (a ~) => T",
        "data T where C :: Show a =>",
        "data T = forall",
        "data T = forall a.",
        "data T = forall a. Show a =>",
        "data T = forall a. Show a => ",
        "data T = (Show a, => MkT",
        "data T = a ~ => MkT",
    ] {
        let _ = parse(FileId(0), src);
    }
}

/// GADT syntax (FEAT-0140): `where` blocks with explicit braces or layout,
/// closed by `deriving` at a smaller indent, at the constructors' column or
/// after `}`; an empty block before the next declaration.
#[test]
fn gadt_layout() {
    let out = ok("module M where
data T a where { C :: T Int; D, E :: a -> T a } deriving Show
data U a where C2 :: U Int
data V where
x = 1
data W a where
  W1 :: W Int
  W2 :: { w :: !a } -> W a
  deriving (Eq, Show)
data X where
    X1 :: X
  deriving Show
");
    let expected = "(module M
  (data T (a) where
    (con C (result (T Int)))
    (con D a (result (T a)))
    (con E a (result (T a)))
    (deriving Show)
  )
  (data U (a) where
    (con C2 (result (U Int)))
  )
  (data V () where
  )
  (fun x ()
    1
  )
  (data W (a) where
    (con W1 (result (W Int)))
    (con W2 (record (w !a)) (result (W a)))
    (deriving Eq Show)
  )
  (data X () where
    (con X1 (result X))
    (deriving Show)
  )
)
";
    assert_eq!(out, expected);
}

/// Constructor contexts and `forall` (ExistentialQuantification): the
/// context is tried with backtracking, so constructors without `=>` parse
/// as before; `a ~ b` is the constraint with the class `~`.
#[test]
fn existential_constructors() {
    let out = ok("module M where
data T = forall a. (Show a, a ~ Int) => MkT a | N ~Int !Bool | Int :* Int
data U = forall. U
");
    let expected = "(module M
  (data T ()
    (con MkT (forall a) (context (Show a) (~ a Int)) a)
    (con N Int !Bool)
    (con :* Int Int)
  )
  (data U ()
    (con U (forall))
  )
)
";
    assert_eq!(out, expected);
    let msgs = err("data T = forall a Show a => MkT a\n");
    assert!(msgs.iter().any(|m| m.contains("expected `.`")), "{msgs:?}");
    let msgs = err("data T = a => MkT a\n");
    assert!(
        msgs.iter().any(|m| m.contains("invalid class constraint")),
        "{msgs:?}"
    );
}

/// The forbidden forms of GADT signatures are diagnostics: a strictness
/// mark on the result, a field starting with `forall`, and a multiplicity
/// other than 1 (E0624).
#[test]
fn gadt_signature_errors() {
    let msgs = err("data T where\n  C :: Int -> !T\n");
    assert!(
        msgs.iter()
            .any(|m| m.contains("strictness mark cannot be on the result")),
        "{msgs:?}"
    );
    let msgs = err("data T where\n  C :: Int -> forall a. a -> T\n");
    assert!(msgs.iter().any(|m| m.contains("`forall`")), "{msgs:?}");
    for arrow in ["%0 ->", "%Many ->", "%m ->"] {
        let (_, errs) = parse(FileId(0), &format!("data T where\n  C :: Int {arrow} T\n"));
        assert_eq!(errs.len(), 1, "{arrow}: {errs:?}");
        assert_eq!(errs[0].code.as_deref(), Some("E0624"), "{arrow}");
    }
    for arrow in ["->", "⊸", "%1 ->", "%One ->"] {
        ok(&format!("data T where\n  C :: Int {arrow} T\n"));
    }
}

/// `data T :: K where` keeps no parameters; `all_params` synthesizes one
/// per argument arrow of the kind.
#[test]
fn data_kind_signature() {
    let (m, errs) = parse(
        FileId(0),
        "data T b :: (Type -> Type) -> Type -> Type where\n  C :: f a -> T b f a\n",
    );
    assert!(errs.is_empty(), "{errs:?}");
    let ast::Decl::Data(dd) = &m.decls[0] else {
        panic!("not a data declaration")
    };
    assert!(dd.gadt_syntax);
    let ps: Vec<(String, String)> = dd
        .all_params()
        .into_iter()
        .map(|(n, k)| (n, k.map(|k| print::kind(&k)).unwrap_or_default()))
        .collect();
    assert_eq!(
        ps,
        vec![
            ("b".to_string(), String::new()),
            ("$k1".to_string(), "(-> * *)".to_string()),
            ("$k2".to_string(), "*".to_string()),
        ]
    );
}

/// `extern "C"` blocks (CirkaExtern, FEAT-0130): opaque types become empty
/// data types and functions `foreign import ccall` declarations marked
/// with the block; `free with` is not taken for type variables.
#[test]
fn extern_blocks() {
    let out = ok(r#"{-# LANGUAGE CirkaExtern #-}
module M where
extern "C" link "c" where
  type CFile
  fopen :: CString -> CString -> IO (Nullable (OwnedPtr CFile)) free with fclose
  fclose :: OwnedPtr CFile %1 -> IO CInt
  fputc, putc :: CInt -> BorrowedPtr CFile -> IO CInt
extern "C" where { labs :: CLong -> CLong; type T }
"#);
    let expected = r#"(module M
  (language CirkaExtern)
  (data CFile ()
  )
  (foreign import ccall "fopen" fopen (-> CString (-> CString (IO (Nullable (OwnedPtr CFile))))) (extern 0 (link "c") (free-with fclose) (opaque CFile)))
  (foreign import ccall "fclose" fclose (-> %1 (OwnedPtr CFile) (IO CInt)) (extern 0 (link "c") (opaque CFile)))
  (foreign import ccall "fputc" fputc (-> CInt (-> (BorrowedPtr CFile) (IO CInt))) (extern 0 (link "c") (opaque CFile)))
  (foreign import ccall "putc" putc (-> CInt (-> (BorrowedPtr CFile) (IO CInt))) (extern 0 (link "c") (opaque CFile)))
  (foreign import ccall "labs" labs (-> CLong CLong) (extern 1 (opaque T)))
  (data T ()
  )
)
"#;
    assert_eq!(out, expected);
    // Without the extension, `extern` is an ordinary name.
    let plain = ok("module M where\nextern \"C\" = 1\n");
    assert!(plain.contains("(fun extern (\"C\")"), "{plain}");
    let (_, errs) = parse(
        FileId(0),
        "{-# LANGUAGE CirkaExtern #-}\nmodule M where\nextern \"rust\" where\n  f :: Int -> Int\n",
    );
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert_eq!(errs[0].code.as_deref(), Some("E0619"));
}

/// Parses `src` on a thread with a large stack whose budget is `budget`
/// bytes (as the compiler's thread declares it), returning the code,
/// message and start of each error.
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

/// An expression nested more deeply than the stack budget allows is
/// reported once (E0003), inside the nest, instead of overflowing the
/// stack; the errors that its abandoned parse would cause are dropped. A
/// shallower one parses with the same budget (BUG-0070).
#[test]
fn nesting_beyond_the_stack_budget() {
    let deep = format!("main = {}1{}\n", "(".repeat(5000), ")".repeat(5000));
    let errs = parse_with_budget(deep, 2 << 20);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert_eq!(errs[0].0.as_deref(), Some("E0003"), "{errs:?}");
    assert_eq!(errs[0].1, "the program is nested too deeply");
    assert!(errs[0].2 > 100, "not inside the nest: {errs:?}");
    // Patterns and types nest too.
    let pat = format!("f {}x{} = x\n", "(".repeat(5000), ")".repeat(5000));
    let ty = format!("f :: {}Int{}\n", "(".repeat(5000), ")".repeat(5000));
    for src in [pat, ty] {
        let errs = parse_with_budget(src, 2 << 20);
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert_eq!(errs[0].0.as_deref(), Some("E0003"), "{errs:?}");
    }
    let shallow = format!("main = {}1{}\n", "(".repeat(50), ")".repeat(50));
    assert_eq!(parse_with_budget(shallow, 2 << 20), vec![]);
}
