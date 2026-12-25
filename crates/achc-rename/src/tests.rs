use crate::*;
use achc_syntax::print::print_module;

const PRIM_SRC: &str = "{-# LANGUAGE NoImplicitPrelude #-}
module Cirka.Prim where
data Int
data Bool = False | True
foreign import prim \"int_add\" primIntAdd :: Int -> Int -> Int
";

const PRELUDE: &str = "{-# LANGUAGE NoImplicitPrelude #-}
module Prelude (module Prelude, module Cirka.Prim) where
import Cirka.Prim
infixl 6 +, -
infixr 9 .
infixr 0 $
(+) :: Int -> Int -> Int
x + y = primIntAdd x y
(-) :: Int -> Int -> Int
x - y = x
negate :: Int -> Int
negate x = x
(.) :: (b -> c) -> (a -> b) -> a -> c
(f . g) x = f (g x)
($) :: (a -> b) -> a -> b
f $ x = f x
data Maybe a = Nothing | Just a
map :: (a -> b) -> [a] -> [b]
map f [] = []
map f (x:xs) = f x : map f xs
";

fn rn(src: &str, extra: &[(&str, &str)]) -> Result<Program, Vec<String>> {
    let mut mods = vec![("Cirka.Prim", PRIM_SRC), ("Prelude", PRELUDE)];
    mods.extend_from_slice(extra);
    let mut sm = SourceMap::new();
    rename_source(&mut sm, src, &mods, &Options::default()).map_err(|es| {
        es.iter()
            .map(|d| format!("{}: {}", d.code.clone().unwrap_or_default(), d.message))
            .collect()
    })
}

fn main_of(p: &Program) -> String {
    print_module(&p.modules.last().unwrap().ast)
}

#[test]
fn resolves_and_reassociates() {
    let p = rn(
        "f x = negate x + 1 - x * 2\ng = map (+ 1) . map (2 -) $ [1, 2]\nh (x:y:_) = - x\nh _ = 0\n*x* = 3\ninfixl 7 *\n(*) :: Int -> Int -> Int\na * b = a\n",
        &[],
    );
    // `*x* = 3` is not valid; check the errors instead below.
    assert!(p.is_err());
    let p = rn(
        "infixl 7 *\n(*) :: Int -> Int -> Int\na * b = a\nf x = negate x + 1 - x * 2\ng = map (+ 1) . map (2 -) $ [1, 2]\nh (x:y:_) = - x\nh _ = 0\n",
        &[],
    )
    .unwrap();
    let out = main_of(&p);
    assert!(
        out.contains("((Prelude.- ((Prelude.+ (Prelude.negate x#3)) 1)) ((Main.* x#3) 2))"),
        "{out}"
    );
    assert!(
        out.contains("((Prelude.$ ((Prelude.. (Prelude.map (section `Prelude.+` 1))) (Prelude.map (section 2 `Prelude.-`)))) [1 2])"),
        "{out}"
    );
    assert!(
        out.contains("(fun h ((Cirka.Prim.: x#4 (Cirka.Prim.: y#5 _)))"),
        "{out}"
    );
    assert!(out.contains("(Prelude.negate x#4)"), "{out}");
}

#[test]
fn scopes_and_shadowing() {
    let p = rn(
        "f x = let x = 1; y = x in \\x -> case x of Just y -> y; z -> z\n",
        &[],
    )
    .unwrap();
    let out = main_of(&p);
    assert!(out.contains("(let ((fun x#2 () 1 ) (fun y#3 () x#2 )) (\\ (x#4) (case x#4 ((Prelude.Just y#5) -> y#5) (z#6 -> z#6))))"), "{out}");
}

#[test]
fn imports_qualified_hiding() {
    let a = "module A (T(..), val, hidden) where\ndata T = MkT Int | Other\nval = 1\nhidden = 2\n";
    let p = rn(
        "import qualified A as Q\nimport A hiding (hidden)\nf = (Q.val, val, Q.hidden, MkT 1)\n",
        &[("A", a)],
    )
    .unwrap();
    let out = main_of(&p);
    assert!(
        out.contains("(tuple A.val A.val A.hidden (A.MkT 1))"),
        "{out}"
    );
    let e = rn("import A hiding (hidden)\nf = hidden\n", &[("A", a)]).unwrap_err();
    assert!(e[0].starts_with("E0201"), "{e:?}");
    let e = rn("import A (nothing)\nf = 1\n", &[("A", a)]).unwrap_err();
    assert!(e[0].starts_with("E0205"), "{e:?}");
    // Ambiguity between two modules.
    let b = "module B where\nval = 3\n";
    let e = rn("import A\nimport B\nf = val\n", &[("A", a), ("B", b)]).unwrap_err();
    assert!(e[0].starts_with("E0202"), "{e:?}");
    // Re-export with `module M`.
    let c = "module C (module A) where\nimport A\n";
    let p = rn("import C\nf = val\n", &[("A", a), ("C", c)]).unwrap();
    assert!(main_of(&p).contains("A.val"));
}

#[test]
fn name_errors() {
    let e = rn("f = undefinedThing\n", &[]).unwrap_err();
    assert!(
        e[0].starts_with("E0201: name `undefinedThing` is not in scope"),
        "{e:?}"
    );
    let e = rn("f = 1\ng = 2\nf = 3\n", &[]).unwrap_err();
    assert!(e[0].starts_with("E0203"), "{e:?}");
    let e = rn("f (x, x) = x\n", &[]).unwrap_err();
    assert!(e[0].starts_with("E0203"), "{e:?}");
    let e = rn("g :: Int\nf = 1\n", &[]).unwrap_err();
    assert!(e[0].starts_with("E0606"), "{e:?}");
    let e = rn(
        "infix 4 ===\ninfix 4 /==\na === b = a\na /== b = b\nf = 1 === 2 /== 3\n",
        &[],
    )
    .unwrap_err();
    assert!(e[0].starts_with("E0204"), "{e:?}");
    let e = rn("import Missing\nf = 1\n", &[]).unwrap_err();
    assert!(e[0].contains("module `Missing` not found"), "{e:?}");
    let e = rn("{-# LANGUAGE TemplateHaskell #-}\nf = 1\n", &[]).unwrap_err();
    assert!(e[0].starts_with("E0001"), "{e:?}");
    let x = "module X where\nimport Y\n";
    let y = "module Y where\nimport X\n";
    let e = rn("import X\nf = 1\n", &[("X", x), ("Y", y)]).unwrap_err();
    assert!(e.iter().any(|m| m.contains("import cycle")), "{e:?}");
}

#[test]
fn display_names() {
    assert_eq!(display_name("x#12"), "x");
    assert_eq!(display_name("#"), "#");
    assert_eq!(display_name("a#b"), "a#b");
}

/// GADT and existential constructors (FEAT-0140): constructors and record
/// fields of GADT signatures are entities of the type and travel through
/// `T(..)`; the constructor context and the result type are renamed, `~`
/// is built in; the new pragmas are accepted.
#[test]
fn gadt_and_existential_constructors() {
    let a = "{-# LANGUAGE GADTs #-}
module A (Expr(..), Showable(..), Pretty(..)) where
class Pretty a where
  pretty :: a -> Int
data Expr a where
  IntE, Neg :: Int -> Expr Int
  Lit :: { litVal :: Int } -> Expr Int
  Wrap :: (Pretty b, b ~ Int) => Maybe b -> Expr (Maybe b)
data Showable = forall a. Pretty a => MkShowable a
";
    let p = rn(
        "{-# LANGUAGE GADTSyntax, ExistentialQuantification, ExplicitForAll #-}
import A
f = (IntE 1, Neg 2, litVal (Lit 3), MkShowable Nothing)
",
        &[("A", a)],
    )
    .unwrap();
    let out = main_of(&p);
    assert!(
        out.contains(
            "(tuple (A.IntE 1) (A.Neg 2) (A.litVal (A.Lit 3)) (A.MkShowable Prelude.Nothing))"
        ),
        "{out}"
    );
    let ma = print_module(&p.modules[p.modules.len() - 2].ast);
    assert!(
        ma.contains("(con Wrap (context (A.Pretty b) (Cirka.Prim.~ b Cirka.Prim.Int)) (Prelude.Maybe b) (result (A.Expr (Prelude.Maybe b))))"),
        "{ma}"
    );
    assert!(
        ma.contains("(con IntE Cirka.Prim.Int (result (A.Expr Cirka.Prim.Int)))"),
        "{ma}"
    );
    assert!(
        ma.contains("(con MkShowable (forall a) (context (A.Pretty a)) a)"),
        "{ma}"
    );
    // A multi-name signature that repeats a constructor.
    let e = rn("data T where\n  C, C :: T\n", &[]).unwrap_err();
    assert!(e[0].starts_with("E0203"), "{e:?}");
    // The context and the result are resolved like other types.
    let e = rn("data T a where\n  C :: Missing a => a -> T a\n", &[]).unwrap_err();
    assert!(e[0].starts_with("E0201"), "{e:?}");
    let e = rn("data T a where\n  C :: a -> Nope a\n", &[]).unwrap_err();
    assert!(e[0].starts_with("E0201"), "{e:?}");
}

/// A fresh directory with the files `files` (relative path, text).
fn tree(files: &[(&str, &str)]) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "achc-rename-fs-{}-{}",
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

/// The file that `l` loads for module `name`.
fn found<F: cirka_diagnostics::exact_case::FileSystem>(
    l: &mut FsLoader<F>,
    name: &str,
) -> Option<std::path::PathBuf> {
    let mut sm = SourceMap::new();
    let (id, _, _) = l.load(&mut sm, name)?;
    Some(std::path::PathBuf::from(&sm.file(id).name))
}

#[test]
fn module_files_match_in_exact_case() {
    // BUG-0179: on a case-insensitive file system (simulated), the
    // program's `prelude.hs` and `data/list.hs` would be found for
    // `Prelude` and `Data.List`; they are not those modules.
    use cirka_diagnostics::exact_case::{FileSystem, FoldCaseFs};
    let own = tree(&[
        ("prelude.hs", "module Main where\nmain = main\n"),
        ("data/list.hs", "module Main where\n"),
    ]);
    let lib = tree(&[
        ("Prelude.hs", "module Prelude where\n"),
        ("Data/List.hs", "module Data.List where\n"),
    ]);
    assert!(FoldCaseFs.is_file(&own.join("Prelude.hs")));
    assert!(FoldCaseFs.is_file(&own.join("Data/List.hs")));
    let mut l = FsLoader::with_fs(vec![own.clone(), lib.clone()], FoldCaseFs);
    assert_eq!(found(&mut l, "Prelude"), Some(lib.join("Prelude.hs")));
    assert_eq!(found(&mut l, "Data.List"), Some(lib.join("Data/List.hs")));
    assert_eq!(found(&mut l, "Missing"), None);
    // A local module in exact case still comes before the library.
    let local = tree(&[("Prelude.hs", "module Prelude where\n")]);
    let mut l = FsLoader::with_fs(vec![local.clone(), lib.clone()], FoldCaseFs);
    assert_eq!(found(&mut l, "Prelude"), Some(local.join("Prelude.hs")));
    let mut l = FsLoader::new(vec![own.clone(), lib.clone()]);
    assert_eq!(found(&mut l, "Prelude"), Some(lib.join("Prelude.hs")));
    for d in [own, lib, local] {
        let _ = std::fs::remove_dir_all(d);
    }
}

#[test]
fn a_file_of_another_module_is_not_loaded_again() {
    // BUG-0179: the file found for `X` declares `Main` and imports `X`;
    // the renamer used to load it again and again.
    let x = "module Main where\nimport X\ng = 2\n";
    let e = rn("import X\nf = 1\n", &[("X", x)]).unwrap_err();
    assert!(
        e.iter()
            .any(|m| m.contains("file `X.hs` for module `X` declares module `Main`")),
        "{e:?}"
    );
}

/// The diagnostics (code and message) of the program whose main file is
/// `main`, with the search roots `roots`.
fn rename_files(
    main: &std::path::Path,
    roots: Vec<std::path::PathBuf>,
) -> Vec<(String, String, Option<String>)> {
    let src = std::fs::read_to_string(main).unwrap();
    let mut sm = SourceMap::new();
    let id = sm.add(main.display().to_string(), src.clone());
    let mut l = FsLoader::new(roots);
    let opts = Options {
        implicit_prelude: false,
    };
    let e = rename_program(&mut sm, id, &src, false, &mut l, &opts).unwrap_err();
    e.iter()
        .map(|d| {
            (
                d.code.clone().unwrap_or_default(),
                d.message.clone(),
                d.notes.first().cloned(),
            )
        })
        .collect()
}

#[test]
fn a_file_that_imports_itself_is_an_import_cycle() {
    // BUG-0179: `App.hs` is the main module (`module Main`) and imports
    // `App`, its own file: the chain returns to a module still loading.
    let dir = tree(&[("App.hs", "module Main where\nimport App\nf = 1\n")]);
    let main = dir.join("App.hs");
    let found = rename_files(&main, vec![dir.clone()]);
    let note = format!(
        "module `App` is the file `{}` of module `Main`, which is still being loaded",
        main.display()
    );
    assert_eq!(
        found,
        [(
            "E0201".to_string(),
            "import cycle: Main -> App".to_string(),
            Some(note)
        )]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_reached_again_through_another_file_is_an_import_cycle() {
    // BUG-0179: `Start.hs` (`module Main`) imports `Helper`, which imports
    // `Start`: the file of the main module under another name.
    let dir = tree(&[
        ("Start.hs", "module Main where\nimport Helper\nf = 1\n"),
        ("Helper.hs", "module Helper where\nimport Start\ng = 2\n"),
    ]);
    let found = rename_files(&dir.join("Start.hs"), vec![dir.clone()]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "E0201");
    assert_eq!(found[0].1, "import cycle: Main -> Helper -> Start");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_reached_under_two_names_is_not_a_cycle() {
    // BUG-0179: with the search roots `Sub` and its parent, `Util.hs` is
    // both module `Util` and module `Sub.Util`: one file is one module,
    // and nothing imports itself.
    let dir = tree(&[
        (
            "Sub/Main.hs",
            "module Main where\nimport Util\nimport Sub.Util\nf = 1\n",
        ),
        ("Sub/Util.hs", "module Util where\nu = 1\n"),
    ]);
    let found = rename_files(&dir.join("Sub/Main.hs"), vec![dir.join("Sub"), dir.clone()]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "E0201");
    let want = format!(
        "file `{}` is already loaded as module `Util` and cannot also be module `Sub.Util`",
        dir.join("Sub/Util.hs").display()
    );
    assert_eq!(found[0].1, want);
    assert_eq!(
        found[0].2.as_deref(),
        Some("the file was first loaded as module `Util`, imported by `Main`")
    );
    let _ = std::fs::remove_dir_all(&dir);
}
