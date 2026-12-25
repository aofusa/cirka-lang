use crate::*;
use achc_rename::{Options, rename_source};
use cirka_diagnostics::SourceMap;

const PRIM_SRC: &str = "{-# LANGUAGE NoImplicitPrelude #-}
module Cirka.Prim where
data Int
data Char
data Double
data IO a
data Bool = False | True
foreign import prim \"int_add\" primIntAdd :: Int -> Int -> Int
foreign import prim \"int_sub\" primIntSub :: Int -> Int -> Int
foreign import prim \"int_eq\" primIntEq :: Int -> Int -> Bool
foreign import prim \"show_int\" primShowInt :: Int -> [Char]
foreign import prim \"io_return\" primReturnIO :: a -> IO a
foreign import prim \"io_bind\" primBindIO :: IO a -> (a -> IO b) -> IO b
foreign import prim \"put_str\" putStr :: [Char] -> IO ()
foreign import prim \"error\" error :: [Char] -> a
";

const PRELUDE: &str = "{-# LANGUAGE NoImplicitPrelude #-}
module Prelude (module Prelude, module Cirka.Prim) where
import Cirka.Prim
infixl 6 +, -
infix 4 ==
infixr 5 ++
infixl 1 >>=, >>
infixr 0 $
(+), (-) :: Int -> Int -> Int
(+) = primIntAdd
(-) = primIntSub
(==) :: Int -> Int -> Bool
(==) = primIntEq
negate :: Int -> Int
negate x = 0 - x
($) :: (a -> b) -> a -> b
f $ x = f x
(>>=) :: IO a -> (a -> IO b) -> IO b
(>>=) = primBindIO
(>>) :: IO a -> IO b -> IO b
m >> k = m >>= \\_ -> k
return :: a -> IO a
return = primReturnIO
otherwise :: Bool
otherwise = True
show :: Int -> [Char]
show = primShowInt
(++) :: [a] -> [a] -> [a]
[] ++ ys = ys
(x:xs) ++ ys = x : (xs ++ ys)
concatMap :: (a -> [b]) -> [a] -> [b]
concatMap _ [] = []
concatMap f (x:xs) = f x ++ concatMap f xs
enumFromTo :: Int -> Int -> [Int]
enumFromTo a b = if a == b then [b] else a : enumFromTo (a + 1) b
print :: Int -> IO ()
print n = putStr (show n ++ \"\\n\")
";

/// The primitives of the exception core and of files (FEAT-0145), declared
/// as in the base library's Cirka.Prim.
const EXN_PRIMS: &str = "data Exn
foreign import prim \"raise\" primRaise :: Exn -> a
foreign import prim \"raise_io\" primRaiseIO :: Exn -> IO a
foreign import prim \"catch\" primCatch :: IO a -> (Exn -> IO a) -> IO a
foreign import prim \"cleanup\" primCleanup :: IO a -> (Exn -> IO ()) -> IO a
foreign import prim \"exn\" primToExn :: a -> Exn
foreign import prim \"exn_value\" primExnValue :: Exn -> a
foreign import prim \"exn_is_message\" primExnIsMessage :: Exn -> Bool
foreign import prim \"exn_message\" primExnMessage :: Exn -> [Char]
foreign import prim \"evaluate\" primEvaluate :: a -> IO a
foreign import prim \"errno\" primErrno :: IO Int
foreign import prim \"fs_open\" primFsOpen :: [Char] -> Int -> IO Int
data Bytes
foreign import prim \"fd_read\" primFdRead :: Int -> Int -> IO Bytes
foreign import prim \"unpack_text\" primUnpackText :: Bytes -> (Int -> [Char]) -> [Char]
foreign import prim \"fd_write\" primFdWrite :: Int -> [Char] -> IO Int
foreign import prim \"fd_close\" primFdClose :: Int -> IO Int
";

fn compile(src: &str) -> Result<Output, Vec<String>> {
    compile_with(PRIM_SRC, src)
}

fn compile_with(prim_src: &str, src: &str) -> Result<Output, Vec<String>> {
    let mods = [("Cirka.Prim", prim_src), ("Prelude", PRELUDE)];
    let mut sm = SourceMap::new();
    let fmt = |es: Vec<Diagnostic>| -> Vec<String> {
        es.iter()
            .map(|d| format!("{}: {}", d.code.clone().unwrap_or_default(), d.message))
            .collect()
    };
    let p = rename_source(&mut sm, src, &mods, &Options::default()).map_err(fmt)?;
    let t = achc_typeck::typecheck(&p).map_err(fmt)?;
    desugar(&t).map_err(fmt)
}

/// Runs the program in the MIR interpreter (optimized and not).
fn run(src: &str) -> String {
    run_with(PRIM_SRC, src)
}

fn run_with(prim_src: &str, src: &str) -> String {
    let out = compile_with(prim_src, src).unwrap_or_else(|e| panic!("{e:?}"));
    let mut results = Vec::new();
    for opt in [false, true] {
        let mut p = out.program.clone();
        // What every build does before Core → MIR, at every level: no
        // `cleanup` reaches MIR (06-ir.md §1.8).
        c::opt::resolve_cleanups(&mut p).unwrap_or_else(|e| panic!("{}", e.message));
        if opt {
            c::opt::optimize(&mut p).unwrap_or_else(|e| panic!("{}", e.message));
        }
        let mut m = cirka_mir::lower::lower_program(&p)
            .unwrap_or_else(|e| panic!("{:?}\n{}", e, c::print_program(&p)));
        cirka_mir::perceus::run(&mut m);
        let errs = cirka_mir::verify::verify_module(&m);
        assert!(errs.is_empty(), "{errs:?}");
        let r = cirka_mir::interp::run(&m, b"", 10_000_000).unwrap();
        // `error` does not unwind: only a normal exit must free everything.
        if r.exit_code == 0 {
            assert_eq!(r.leaked, 0, "leak (opt={opt})");
        }
        results.push(format!(
            "{}{}",
            r.stdout,
            if r.exit_code != 0 {
                format!("[exit {}]", r.exit_code)
            } else {
                String::new()
            }
        ));
    }
    assert_eq!(results[0], results[1]);
    results.pop().unwrap()
}

fn warnings(src: &str) -> Vec<String> {
    compile(src)
        .unwrap_or_else(|e| panic!("{e:?}"))
        .warnings
        .iter()
        .map(|d| d.code.clone().unwrap_or_default())
        .collect()
}

#[test]
fn hello_and_arithmetic() {
    assert_eq!(run("main = putStr \"hello, wörld\\n\"\n"), "hello, wörld\n");
    assert_eq!(
        run("fact 0 = 1\nfact n = n + fact (n - 1)\nmain = print (fact 10)\n"),
        "56\n"
    );
}

#[test]
fn lists_and_laziness() {
    let src = "nats n = n : nats (n + 1)\n\
        take 0 _ = []\n\
        take _ [] = []\n\
        take n (x:xs) = x : take (n - 1) xs\n\
        sum [] = 0\n\
        sum (x:xs) = x + sum xs\n\
        main = do\n  print (sum (take 5 (nats 1)))\n  print (sum [x + x | x <- [1 .. 4]])\n";
    assert_eq!(run(src), "15\n20\n");
}

#[test]
fn guards_where_and_fallthrough() {
    let src = "classify n\n  | n == 0 = \"zero\"\n  | small = \"small\"\n  | otherwise = \"big\"\n  where small = n == 1\n\
        f (Just 0) = 0\nf (Just n) | n == 5 = 50\nf _ = 1\n\
        data Maybe a = Nothing | Just a\n\
        main = do\n  putStr (classify 0 ++ classify 1 ++ classify 7 ++ \"\\n\")\n  print (f (Just 0) + f (Just 5) + f (Just 2) + f Nothing)\n";
    assert_eq!(run(src), "zerosmallbig\n52\n");
}

#[test]
fn tuples_chars_and_strings() {
    let src = "swap (a, b) = (b, a)\n\
        isA 'a' = True\nisA _ = False\n\
        greet \"bob\" = \"hi bob\"\ngreet _ = \"who?\"\n\
        count [] = 0\ncount (c:cs) = if isA c then 1 + count cs else count cs\n\
        main = do\n  let (x, y) = swap (1, 2)\n  print (x - y)\n  print (count \"banana\")\n  putStr (greet \"bob\" ++ greet \"al\")\n";
    assert_eq!(run(src), "1\n3\nhi bobwho?");
}

#[test]
fn lazy_patterns_and_errors() {
    let src = "f ~(a, b) = 1\nmain = do\n  print (f undefined)\n  print (g 2)\n\
        undefined = error \"boom\"\ng 1 = 1\n";
    let out = compile(src).unwrap();
    assert!(
        out.warnings
            .iter()
            .any(|w| w.code.as_deref() == Some("W0610"))
    );
    assert_eq!(run(src), "1\n[exit 1]");
}

#[test]
fn exhaustiveness_warnings() {
    assert_eq!(
        warnings("f True = 1\nmain = print (f True)\n"),
        vec!["W0610"]
    );
    assert_eq!(
        warnings("f True = 1\nf False = 2\nmain = print (f True)\n"),
        Vec::<String>::new()
    );
    assert_eq!(
        warnings("f _ = 1\nf True = 2\nmain = print (f True)\n"),
        vec!["W0611"]
    );
    assert_eq!(
        warnings("f n | n == 0 = 1\n    | otherwise = 2\nmain = print (f 0)\n"),
        Vec::<String>::new()
    );
}

/// Recursive value bindings warn (W0401, FEAT-0126); recursive functions
/// and top-level values do not.
#[test]
fn recursive_value_warnings() {
    assert_eq!(
        warnings("main = print (h xs)\n  where xs = 1 : xs\nh (x : _) = x\nh [] = 0\n"),
        vec!["W0401"]
    );
    assert_eq!(
        warnings("main = let { e = 0 : o; o = e } in print (h e)\nh (x : _) = x\nh [] = 0\n"),
        vec!["W0401", "W0401"]
    );
    assert_eq!(
        warnings(
            "main = print (go 3)\n  where go n = if n == 0 then 0 else go (n - 1)\nh (x : _) = x\nh [] = 0\n"
        ),
        Vec::<String>::new()
    );
    // A function defined without arguments is not a cyclic value.
    assert_eq!(
        warnings("main = print (f 3)\n  where f = g where g n = if n == 0 then 0 else f (n - 1)\n"),
        Vec::<String>::new()
    );
    assert_eq!(
        warnings("xs = 1 : xs\nmain = print (h xs)\nh (x : _) = x\nh [] = 0\n"),
        Vec::<String>::new()
    );
}

#[test]
fn lazy_pattern_with_several_variables() {
    // Regression: the selector of `b` re-bound `a` to its own field.
    let src = "add ~(a, b) = a + b\nmain = print (add (3, 4))\n";
    assert_eq!(run(src), "7\n");
}

#[test]
fn existential_fields_are_any() {
    // FEAT-0140: existential types are `Any` in the fields, a packed
    // dictionary is a lazy `C Any` field before them, and the values run
    // (Core Lint passes inside `compile`).
    let src = "{-# LANGUAGE ExistentialQuantification #-}\n\
               class Pretty a where\n  pretty :: a -> [Char]\n\
               instance Pretty Int where\n  pretty n = show n\n\
               instance Pretty Bool where\n  pretty b = if b then \"yes\" else \"no\"\n\
               data Showable = forall a. Pretty a => MkShowable a\n\
               data Box b = forall a. MkBox !a (a -> b)\n\
               open (MkBox x f) = f x\n\
               main = do\n  \
               let xs = [MkShowable (1 :: Int), MkShowable True]\n  \
               putStr (concatMap (\\(MkShowable x) -> pretty x) xs)\n  \
               print (open (MkBox True (\\b -> if b then 3 else 4)))\n";
    let out = compile(src).unwrap_or_else(|e| panic!("{e:?}"));
    let datas = c::print_program(&out.program);
    assert!(
        datas.contains("(data Main.Showable () (Main.MkShowable (Main.Pretty Any) Any))"),
        "{datas}"
    );
    assert!(datas.contains("(Main.MkBox (! Any) (-> Any b))"), "{datas}");
    assert_eq!(run(src), "1yes3\n");
}

/// The primitives of the exception core (FEAT-0145, 14-achc-advanced.md
/// §2.2), unoptimized and optimized, freeing everything: `catch` gets a
/// raised value (`raise_io`, `raise`) or a message of the runtime
/// (`error`), told apart by `exn_is_message`; `cleanup` runs its handler
/// when an exception leaves the action and raises it again, and does not
/// run it otherwise; `evaluate` evaluates inside the action.
#[test]
fn exception_primitives() {
    let prims = format!("{PRIM_SRC}{EXN_PRIMS}");
    let src = "data Boom = Boom Int\n\
        handler :: Exn -> IO Int\n\
        handler x = if primExnIsMessage x\n  \
        then putStr (primExnMessage x) >> return 0\n  \
        else case primExnValue x of Boom n -> return n\n\
        boom :: Int -> Exn\n\
        boom n = primToExn (Boom n)\n\
        main = do\n  \
        a <- primCatch (primRaiseIO (boom 1)) handler\n  \
        print a\n  \
        b <- primCatch (error \"message\\n\") handler\n  \
        print b\n  \
        c <- primCatch (primCleanup (primRaiseIO (boom 2)) (\\_ -> putStr \"cleanup\\n\")) handler\n  \
        print c\n  \
        d <- primCatch (primEvaluate (primRaise (boom 3) + 1)) handler\n  \
        print d\n  \
        e <- primCleanup (return 4) (\\_ -> putStr \"not run\\n\")\n  \
        print e\n";
    assert_eq!(run_with(&prims, src), "1\nmessage\n0\ncleanup\n2\n3\n4\n");
}

/// The descriptor primitives that the files of the base library use
/// (FEAT-0145): writing, appending and reading back a file, errors as
/// `-errno` (a missing file, a closed descriptor), and a directory, which
/// opens but cannot be read (`errno` 21, EISDIR).
#[test]
fn file_descriptor_primitives() {
    let dir = std::env::temp_dir().join(format!("achc-desugar-fd-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let prims = format!("{PRIM_SRC}{EXN_PRIMS}");
    let src = format!(
        "main = do\n  \
        w <- primFsOpen \"{f}\" 1\n  \
        r1 <- primFdWrite w \"one\\n\"\n  \
        c1 <- primFdClose w\n  \
        a <- primFsOpen \"{f}\" 2\n  \
        r2 <- primFdWrite a \"two\\n\"\n  \
        c2 <- primFdClose a\n  \
        print (r1 + r2 + c1 + c2)\n  \
        fd <- primFsOpen \"{f}\" 0\n  \
        s <- primFdRead fd (0 - 1)\n  \
        e <- primErrno\n  \
        c3 <- primFdClose fd\n  \
        putStr (primUnpackText s (\\_ -> \"\"))\n  \
        print (e + c3)\n  \
        m <- primFsOpen \"{d}/missing\" 0\n  \
        print m\n  \
        dfd <- primFsOpen \"{d}\" 0\n  \
        t <- primFdRead dfd (0 - 1)\n  \
        e2 <- primErrno\n  \
        c4 <- primFdClose dfd\n  \
        putStr (primUnpackText t (\\_ -> \"\"))\n  \
        print e2\n  \
        print c4\n  \
        c5 <- primFdClose dfd\n  \
        print c5\n",
        f = dir.join("f.txt").display(),
        d = dir.display()
    );
    let out = run_with(&prims, &src);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(out, "0\none\ntwo\n0\n-2\n21\n0\n-9\n");
}

/// The foreign imports whose types use `CLong`, `CULong` or `CWchar` are
/// recorded for the backend, which refuses them where C `long` is 32 bits
/// (BUG-0200): as a parameter, as a result, behind a `Ptr` and through a
/// newtype of the program. `CInt` and `CLLong` are not.
#[test]
fn foreign_imports_that_use_c_long_are_recorded() {
    const TYPES: &str = "module Cirka.Foreign.Types where\n\
        newtype CInt = CInt Int\n\
        newtype CLong = CLong Int\n\
        newtype CULong = CULong Int\n\
        newtype CLLong = CLLong Int\n\
        newtype CWchar = CWchar Int\n";
    const FOREIGN: &str = "module Cirka.Foreign where\nnewtype Ptr a = Ptr Int\n";
    let src = "import Cirka.Foreign.Types\n\
        import Cirka.Foreign\n\
        newtype Fd = Fd CLong\n\
        foreign import ccall \"labs\" c_labs :: CLong -> CLong\n\
        foreign import ccall \"ul\" c_ul :: Int -> IO CULong\n\
        foreign import ccall \"pl\" c_pl :: Ptr CLong -> IO ()\n\
        foreign import ccall \"fd\" c_fd :: Fd -> IO ()\n\
        foreign import ccall \"wc\" c_wc :: CWchar -> IO ()\n\
        foreign import ccall \"ok\" c_ok :: CInt -> CLLong -> Ptr CInt -> IO CInt\n\
        main = print 1\n";
    let mods = [
        ("Cirka.Prim", PRIM_SRC),
        ("Prelude", PRELUDE),
        ("Cirka.Foreign.Types", TYPES),
        ("Cirka.Foreign", FOREIGN),
    ];
    let fmt =
        |es: Vec<Diagnostic>| -> Vec<String> { es.iter().map(|d| d.message.clone()).collect() };
    let mut sm = SourceMap::new();
    let p = rename_source(&mut sm, src, &mods, &Options::default())
        .unwrap_or_else(|e| panic!("{:?}", fmt(e)));
    let t = achc_typeck::typecheck(&p).unwrap_or_else(|e| panic!("{:?}", fmt(e)));
    let out = desugar(&t).unwrap_or_else(|e| panic!("{:?}", fmt(e)));
    let uses: Vec<(&str, &str, c::CModelInt)> = out
        .program
        .c_long_uses
        .iter()
        .map(|u| (u.what.as_str(), u.ty.as_str(), u.c))
        .collect();
    for want in [
        ("foreign import `c_labs`", "CLong", c::CModelInt::Long),
        ("foreign import `c_ul`", "CULong", c::CModelInt::Long),
        ("foreign import `c_pl`", "CLong", c::CModelInt::Long),
        ("foreign import `c_fd`", "CLong", c::CModelInt::Long),
        ("foreign import `c_wc`", "CWchar", c::CModelInt::WChar),
    ] {
        assert!(uses.contains(&want), "no {want:?} in {uses:?}");
    }
    assert_eq!(uses.len(), 5, "{uses:?}");
}

#[test]
fn promoted_and_higher_kinded_arguments() {
    // FEAT-0142 (14-achc-advanced.md §2.8): a promoted constructor is `Any`
    // in Core and so is a type constructor given for a poly-kinded
    // parameter; a parameter of a higher kind keeps its kind (BUG-0057:
    // `T G` was an error of Core Lint). Core Lint passes inside `compile`.
    let src = "{-# LANGUAGE DataKinds, PolyKinds, GADTs, KindSignatures #-}\n\
               module Main where\n\
               data Nat = Z | S Nat\n\
               data V (n :: Nat) a where\n  VN :: V 'Z a\n  VC :: a -> V n a -> V ('S n) a\n\
               vhead :: V ('S n) a -> a\nvhead (VC x _) = x\n\
               data Opt a = None | Some a\n\
               data Proxy a = Proxy\n\
               data T f = T (f Opt)\n\
               data G m = G (m Int)\n\
               p :: Proxy Opt\np = Proxy\n\
               t :: T G\nt = T (G (Some 3))\n\
               main = case (t, p) of\n  (T (G (Some n)), Proxy) -> print (vhead (VC n VN))\n  _ -> return ()\n";
    let out = compile(src).unwrap_or_else(|e| panic!("{e:?}"));
    let core = c::print_program(&out.program);
    for want in [
        "(data Main.T ((f (-> (-> Type Type) Type))) (Main.T (f Main.Opt)))",
        "(data Main.G ((m (-> Type Type))) (Main.G (m Int)))",
        "(def Main.p (Main.Proxy Any)",
        "(def Main.t (Main.T Main.G)",
        "(forall (n a) (-> (Main.V Any a) a))",
    ] {
        assert!(core.contains(want), "{want}\n{core}");
    }
    assert_eq!(run(src), "3\n");
}

#[test]
fn gadt_refinement_across_columns() {
    // FEAT-0142: the equality of a GADT constructor in one column refines
    // the types of the other columns, so `f (B _) (B _)` after
    // `f (I _) (I _)` is exhaustive (an item of FEAT-0146).
    let src = "{-# LANGUAGE GADTs #-}\n\
               data T a where\n  I :: Int -> T Int\n  B :: Bool -> T Bool\n\
               f :: T a -> T a -> Int\n\
               f (I _) (I _) = 1\n\
               f (B _) (B _) = 2\n\
               main = print (f (I 3) (I 4) + f (B True) (B False))\n";
    let w = warnings(src);
    assert!(w.is_empty(), "{w:?}");
    assert_eq!(run(src), "3\n");
}
