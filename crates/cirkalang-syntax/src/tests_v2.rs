//! Tests of the v2 syntax (FEAT-0304, 12-cirkalang.md §9.1): its lexer,
//! its parser into the AST of the legacy syntax, its diagnostics and its
//! robustness.

use crate::lexer::{Kw, Tok, lex, lex_v2};
use crate::*;
use cirka_diagnostics::{Diagnostic, FileId, Span};

fn toks(src: &str) -> Vec<Tok> {
    let (t, e) = lex(FileId(0), src);
    assert!(e.is_empty(), "{e:?}");
    t.into_iter().map(|t| t.tok).collect()
}

fn toks_v2(src: &str) -> Vec<Tok> {
    let (t, e) = lex_v2(FileId(0), src);
    assert!(e.is_empty(), "{e:?}");
    t.into_iter().map(|t| t.tok).collect()
}

fn ident(n: &str) -> Tok {
    Tok::LIdent(vec![], n.into())
}

fn messages(errs: &[Diagnostic]) -> Vec<String> {
    errs.iter()
        .map(|e| {
            format!(
                "{}: {} {:?}",
                e.code.as_deref().unwrap_or(""),
                e.message,
                e.help
            )
        })
        .collect()
}

fn legacy_ast(src: &str) -> ast::Module {
    let (m, errs) = parse(FileId(0), src);
    assert!(errs.is_empty(), "legacy: {:?}", messages(&errs));
    m
}

fn v2_ast(src: &str) -> ast::Module {
    let (m, errs) = parse_v2(FileId(0), src);
    assert!(errs.is_empty(), "v2: {:?}\n{src}", messages(&errs));
    m
}

fn legacy(src: &str) -> String {
    print::print_module(&legacy_ast(src))
}

fn v2(src: &str) -> String {
    print::print_module(&v2_ast(src))
}

/// `src` in the v2 syntax has the AST of `old` in the legacy syntax: all
/// of it, but the positions.
#[track_caller]
fn same(src: &str, old: &str) {
    let (new, old_m) = (v2_ast(src), legacy_ast(old));
    assert_eq!(
        print::structure(&new),
        print::structure(&old_m),
        "\n{src}\nv2:     {}\nlegacy: {}",
        print::print_module(&new),
        print::print_module(&old_m)
    );
}

/// Two texts in the v2 syntax have the same AST (but the positions): a
/// short form and the longer one it stands for.
#[track_caller]
fn same_v2(short: &str, long: &str) {
    let (s, l) = (v2_ast(short), v2_ast(long));
    assert_eq!(
        print::structure(&s),
        print::structure(&l),
        "\n{short}\nshort: {}\nlong:  {}",
        print::print_module(&s),
        print::print_module(&l)
    );
}

fn v2_errors(src: &str) -> Vec<Diagnostic> {
    parse_v2(FileId(0), src).1
}

/// An error of `src` has `code` and mentions `needle` in its message,
/// labels or help.
#[track_caller]
fn has_error(src: &str, code: &str, needle: &str) {
    let errs = v2_errors(src);
    let found = errs.iter().any(|e| {
        e.code.as_deref() == Some(code)
            && (e.message.contains(needle)
                || e.help.iter().any(|h| h.contains(needle))
                || e.labels.iter().any(|l| l.message.contains(needle)))
    });
    assert!(
        found,
        "no {code} mentioning {needle:?} for {src:?}: {:?}",
        messages(&errs)
    );
}

// ---- lexer ----

#[test]
fn v2_reserves_its_words() {
    let words = [
        ("fn", Kw::Fn),
        ("match", Kw::Match),
        ("erased", Kw::Erased),
        ("lin", Kw::Lin),
        ("many", Kw::Many),
        ("implicit", Kw::Implicit),
        ("refined", Kw::Refined),
        ("effect", Kw::Effect),
        ("extern", Kw::Extern),
        ("struct", Kw::Struct),
        ("union", Kw::Union),
        ("enum", Kw::Enum),
        ("borrow", Kw::Borrow),
        ("borrowIO", Kw::BorrowIO),
    ];
    let src: Vec<&str> = words.iter().map(|(w, _)| *w).collect();
    let src = src.join(" ");
    let mut want: Vec<Tok> = words.iter().map(|(_, k)| Tok::Kw(*k)).collect();
    want.push(Tok::Eof);
    assert_eq!(toks_v2(&src), want);
    for (w, k) in words {
        assert_eq!(k.name(), w);
    }
    // The legacy syntax keeps them as names (some are contextual keywords
    // of its parser).
    let mut names: Vec<Tok> = words.iter().map(|(w, _)| ident(w)).collect();
    names.push(Tok::Eof);
    assert_eq!(toks(&src), names);
    // Longer names, qualified names and the keywords of both syntaxes.
    assert_eq!(
        toks_v2("fnord lineage M.match data where"),
        vec![
            ident("fnord"),
            ident("lineage"),
            Tok::LIdent(vec!["M".into()], "match".into()),
            Tok::Kw(Kw::Data),
            Tok::Kw(Kw::Where),
            Tok::Eof
        ]
    );
}

#[test]
fn v2_lexes_propositional_equality() {
    assert_eq!(
        toks_v2("a === b"),
        vec![ident("a"), Tok::TripleEq, ident("b"), Tok::Eof]
    );
    // Other operators with `=` are unchanged.
    assert_eq!(
        toks_v2("a ==== b == c = d"),
        vec![
            ident("a"),
            Tok::Op(vec![], "====".into()),
            ident("b"),
            Tok::Op(vec![], "==".into()),
            ident("c"),
            Tok::Equals,
            ident("d"),
            Tok::Eof
        ]
    );
    // In the legacy syntax `===` is an ordinary operator.
    assert_eq!(toks("a === b")[1], Tok::Op(vec![], "===".into()));
}

#[test]
fn v2_rejects_tabs() {
    // One error, at the first run of tabs, which counts the others.
    let (_, errs) = lex_v2(FileId(0), "f\t\tx\n\ty\n\tz");
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    let e = &errs[0];
    assert_eq!(e.code.as_deref(), Some("E1001"));
    assert!(e.message.contains("tabs"), "{}", e.message);
    assert!(e.help.iter().any(|h| h.contains("`\\t`")), "{:?}", e.help);
    assert_eq!(e.notes, ["the file has 2 more runs of tabs"]);
    assert_eq!(e.primary_span().map(|s| (s.start, s.end)), Some((1, 3)));
    // One run alone has no note; two say "run".
    assert!(lex_v2(FileId(0), "f\tx").1[0].notes.is_empty());
    let (_, errs) = lex_v2(FileId(0), "f\tx\n\ty");
    assert_eq!(errs[0].notes, ["the file has 1 more run of tabs"]);
    // Also in literals and comments.
    let (_, errs) = lex_v2(FileId(0), "x \"a\tb\" -- c\td\n");
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].primary_span().map(|s| s.start), Some(4));
    // In source order with the other lexical errors.
    let (_, errs) = lex_v2(FileId(0), "'ab' \t €");
    let starts: Vec<u32> = errs
        .iter()
        .filter_map(|e| e.primary_span().map(|s| s.start))
        .collect();
    assert_eq!(starts.len(), 3, "{:?}", messages(&errs));
    assert!(starts.windows(2).all(|w| w[0] <= w[1]), "{starts:?}");
    // The parser reports the same error once.
    has_error("fn f() -> Int {\n\t1\n}", "E1001", "tabs");
    assert_eq!(v2_errors("fn f() -> Int {\n\t1\n}").len(), 1);
    // The legacy syntax accepts tabs.
    assert!(lex(FileId(0), "f\tx").1.is_empty());
}

#[test]
fn v2_rejects_omega() {
    let (t, errs) = lex_v2(FileId(0), "(ω x : A) -> B");
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].code.as_deref(), Some("E1001"));
    assert!(errs[0].message.contains('ω'));
    assert!(errs[0].help.iter().any(|h| h.contains("`many`")));
    // It is read as `many`, so the parser reports nothing else.
    assert_eq!(t[1].tok, Tok::Kw(Kw::Many));
    let (m, errs) = parse_v2(FileId(0), "fn f(ω x : A) -> A { x }");
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(print::print_module(&m), v2("fn f(many x : A) -> A { x }"));
    // Where no multiplicity goes, the parser's error at the same place is
    // a consequence of the lexer's: dropped.
    let errs = v2_errors("fn f() -> Int { ω }");
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].code.as_deref(), Some("E1001"));
    // There, `many` would not fix it: no edit. Where it goes, the edit.
    assert!(errs[0].suggestions.is_empty());
    let errs = v2_errors("fn f(ω x : A) -> A { x }");
    assert_eq!(errs[0].suggestions.len(), 1);
    assert_eq!(errs[0].suggestions[0].replacement, "many");
    let (e, errs) = parse_expr_v2(FileId(0), "ω");
    assert!(e.is_none());
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    // The legacy syntax writes it.
    assert_eq!(toks("(ω x : A)")[1], Tok::Omega);
}

/// `src` with the edits of `d` made.
fn with_edits(src: &str, d: &Diagnostic) -> String {
    let mut out = src.to_string();
    for s in d.suggestions.iter().rev() {
        out.replace_range(s.span.start as usize..s.span.end as usize, &s.replacement);
    }
    out
}

/// The edits of `T<a, b>` (FEAT-0306) write the type as the v2 syntax
/// does, with parentheses where it needs them.
#[test]
fn angle_brackets_are_rewritten_exactly() {
    for (src, help, fixed) in [
        (
            "fn k(xs : Vec<Maybe Int>) -> Int { 0 }",
            "`Vec (Maybe Int)`",
            "fn k(xs : Vec (Maybe Int)) -> Int { 0 }",
        ),
        (
            "fn m(p : Map<String, List Int>) -> Int { 0 }",
            "`Map String (List Int)`",
            "fn m(p : Map String (List Int)) -> Int { 0 }",
        ),
        (
            "fn e(x : Either String List<Int>) -> Int { 0 }",
            "`(List Int)`",
            "fn e(x : Either String (List Int)) -> Int { 0 }",
        ),
        (
            "fn p(x : Pair<a, b>) -> Int { 0 }",
            "`Pair a b`",
            "fn p(x : Pair a b) -> Int { 0 }",
        ),
    ] {
        let errs = v2_errors(src);
        assert_eq!(errs.len(), 1, "{src}: {:?}", messages(&errs));
        assert!(errs[0].help[0].ends_with(help), "{:?}", errs[0].help);
        let out = with_edits(src, &errs[0]);
        assert_eq!(out, fixed);
        assert!(v2_errors(&out).is_empty(), "{out}");
    }
    // Arguments that are not names: the help alone.
    let errs = v2_errors("fn k(xs : Vec<(Int, Int)>) -> Int { 0 }");
    assert!(errs.iter().all(|d| d.suggestions.is_empty()));
}

/// `!b` is `not b`, and `!f x` is `not (f x)`: `!` applies to the call
/// (FEAT-0306). The edit and the recovery agree.
#[test]
fn negation_takes_the_call() {
    for (src, help, fixed) in [
        (
            "fn f(x : Int) -> Bool { !isZero x }",
            "negation is `not`: `not (isZero x)`",
            "fn f(x : Int) -> Bool { not (isZero x) }",
        ),
        (
            "fn f(x : Int) -> Bool { !isZero(x) && b }",
            "negation is `not`: `not (isZero(x))`",
            "fn f(x : Int) -> Bool { not (isZero(x)) && b }",
        ),
        (
            "fn f(b : Bool) -> Bool { !b || c }",
            "negation is `not`: `not b`",
            "fn f(b : Bool) -> Bool { not b || c }",
        ),
    ] {
        let (m, errs) = parse_v2(FileId(0), src);
        assert_eq!(errs.len(), 1, "{src}: {:?}", messages(&errs));
        assert_eq!(errs[0].help, [help]);
        let out = with_edits(src, &errs[0]);
        assert_eq!(out, fixed);
        assert_eq!(print::print_module(&m), v2(fixed));
    }
}

/// The declarations that `src` names with a signature, in order.
fn sig_names(m: &ast::Module) -> Vec<String> {
    m.decls
        .iter()
        .filter_map(|d| match &d.kind {
            ast::DeclKind::Sig { names, .. } => Some(names[0].0.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn block_comments_are_one_error_each() {
    // `{- -}` and `/* */` (FEAT-0306): one E1001 each, with the line
    // comments that replace them, and the rest of the file is read.
    let src = "{- a -}\nfn f() -> Int { /* b */ 1 }\n/* c\n   d */\nfn g() -> Int { 2 }";
    let (m, errs) = parse_v2(FileId(0), src);
    let codes: Vec<_> = errs.iter().map(|e| e.code.as_deref()).collect();
    assert_eq!(codes, [Some("E1001"); 3], "{:?}", messages(&errs));
    assert_eq!(sig_names(&m), ["f", "g"]);
    assert_eq!(
        errs[0].help,
        ["a comment starts with `--` and runs to the end of the line: `-- a`"]
    );
    // The edit, where nothing follows the comment on its last line.
    assert_eq!(errs[0].suggestions[0].replacement, "-- a");
    assert!(errs[1].suggestions.is_empty());
    assert_eq!(errs[2].suggestions[0].replacement, "-- c\n-- d");
    // The legacy syntax has them; line comments are the same in both.
    assert_eq!(toks("{- a -} b"), vec![ident("b"), Tok::Eof]);
    assert_eq!(toks_v2("a -- b\nc"), vec![ident("a"), ident("c"), Tok::Eof]);
}

#[test]
fn brace_minus_without_its_end_is_a_block() {
    // `{` opens a block: `{-1}` is the block of `-1`, as no `-}` closes it.
    assert!(v2_errors("fn f() -> Int {-1}\nfn g() -> Int { 2 }").is_empty());
    assert_eq!(
        toks_v2("{-1}")[..2],
        [Tok::LBrace, Tok::Op(vec![], "-".into())]
    );
    // `/` and `*` stay operators: `/*` only opens a comment.
    assert!(v2_errors("fn f(x : Int) -> Int { x / 2 * 3 }").is_empty());
}

#[test]
fn nested_block_comments_pair_with_the_nearest() {
    // The `-}` closes the nearest `{-`: the block of `-1` stays a block.
    let errs = v2_errors("fn f() -> Int {-1}\n{- c -}\nfn g() -> Int { 2 }");
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].code.as_deref(), Some("E1001"));
    // Nested comments are one comment.
    let errs = v2_errors("{- a {- b -} c -}\nfn g() -> Int { 2 }");
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    // What a comment hides is not read: an unbalanced quote, `--`.
    for src in [
        "{- say \"hi -}\nfn g() -> Int { 2 }",
        "/* a -- b */\nfn g() -> Int { 2 }",
    ] {
        let (m, errs) = parse_v2(FileId(0), src);
        assert_eq!(errs.len(), 1, "{src:?}: {:?}", messages(&errs));
        assert_eq!(errs[0].code.as_deref(), Some("E1001"));
        assert_eq!(sig_names(&m), ["g"]);
    }
}

/// An end that only the text shows (in a string or a line comment) ends
/// a `{-` only when no `}` closes its `{` before: `{-x}` is a block even
/// when a later string holds `-}` and the module has an error elsewhere.
#[test]
fn hidden_ends_do_not_end_a_block() {
    let src = "fn neg(x : Int) -> Int {-x}
fn main() -> IO () do {
  putStrLn \"a -} b\";
  printInt (neg 1;
}";
    let errs = v2_errors(src);
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].message, "expected `)`, found `;`");
    // The same with a line comment.
    let src = "fn neg(x : Int) -> Int {-x}
-- a -} b
fn g() -> Int { (1 }";
    let errs = v2_errors(src);
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].code.as_deref(), Some("E1002"));
    // A comment whose end a string hides is still one, in a block too.
    let src = "fn f() -> Int {
  {- say \"hi -}
  1
}
fn g() -> Int { 2 }";
    let (m, errs) = parse_v2(FileId(0), src);
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].code.as_deref(), Some("E1001"));
    assert_eq!(sig_names(&m), ["f", "g"]);
}

/// The v2 syntax reserves `/*` and `*/` (ADR-164): an operator that
/// holds one, outside a block comment, is an error (E1001) at each use,
/// in a fixity, a definition or an expression.
#[test]
fn comment_markers_are_reserved() {
    let src = "infixl 7 */;\nfn (*/)(a : Int, b : Int) -> Int { a * b }\nfn main() -> IO () { printInt (3 */ 4) }";
    let errs = v2_errors(src);
    assert_eq!(errs.len(), 3, "{:?}", messages(&errs));
    for d in &errs {
        assert_eq!(d.code.as_deref(), Some("E1001"));
        assert_eq!(d.message, "`*/` is reserved in the v2 syntax");
    }
    // An opening that does not end, and operators that hold them.
    for (src, message) in [
        (
            "fn f(x : Int) -> Int { x /* 2 }",
            "`/*` is reserved in the v2 syntax",
        ),
        (
            "fn f(x : Int) -> Int { x **/ 2 }",
            "the operator `**/` contains `*/`, which the v2 syntax reserves",
        ),
        (
            "fn f(x : Int) -> Int { x +/* 2 }",
            "the operator `+/*` contains `/*`, which the v2 syntax reserves",
        ),
    ] {
        let errs = v2_errors(src);
        assert_eq!(errs.len(), 1, "{src}: {:?}", messages(&errs));
        assert_eq!(errs[0].message, message);
    }
    // In comments they are text; `/` and `*` stay operators.
    assert!(v2_errors("-- a /* b */\nfn f(x : Int) -> Int { x / 2 * 3 }").is_empty());
    // The legacy syntax keeps them as operators.
    assert!(lex(FileId(0), "a */ b").1.is_empty());
}

#[test]
fn comment_to_lines_keeps_the_relative_indentation() {
    assert_eq!(comment_to_lines(" a comment "), "-- a comment");
    assert_eq!(comment_to_lines(""), "--");
    assert_eq!(comment_to_lines("\n  \n"), "--");
    // The first line follows the opening; the others lose the indentation
    // they have in common.
    assert_eq!(
        comment_to_lines(" first\n    second\n      third\n  "),
        "-- first\n-- second\n--   third"
    );
    // A blank first line: all the others are indented alike.
    assert_eq!(
        comment_to_lines("\n   * Over lines,\n   *   indented.\n   "),
        "-- * Over lines,\n-- *   indented."
    );
    // Blank lines inside, and tabs expanded to 8 columns.
    assert_eq!(comment_to_lines("a\n\n\tb"), "-- a\n--\n-- b");
    // Other spaces are text, not indentation.
    assert_eq!(
        comment_to_lines("a\n  b\n\u{3000}c"),
        "-- a\n--   b\n-- \u{3000}c"
    );
}

#[test]
fn arrows_in_a_match_are_one_error() {
    let src = "fn f(b : Bool) -> Int {\n  match b {\n    True -> 1;\n    False -> 0;\n  }\n}";
    let errs = v2_errors(src);
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].message, "expected `=>`, found `->`");
    assert_eq!(
        errs[0].help,
        ["an alternative is `pattern => expression;`: `True => 1;`"]
    );
    assert_eq!(errs[0].suggestions.len(), 2);
    points_to(&errs[0], src.rfind("->").unwrap() as u32, "also here");
    // A lambda: read with its body.
    let (m, errs) = parse_v2(FileId(0), "fn f() -> Int -> Int { \\x -> x + 1 }");
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].help, ["a lambda is `\\x => e`: `\\x => x + 1`"]);
    assert_eq!(
        print::print_module(&m),
        v2("fn f() -> Int -> Int { \\x => x + 1 }")
    );
}

#[test]
fn multi_name_fn_declares_each_name() {
    let (m, errs) = parse_v2(FileId(0), "fn put, replace(x : Int) -> Int { x }");
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].message, "a `fn` declares one function");
    assert_eq!(
        errs[0].help,
        ["declare each with its own `fn`: `fn put(x : Int) -> Int; fn replace(x : Int) -> Int;`"]
    );
    assert_eq!(sig_names(&m), ["put", "replace"]);
}

#[test]
fn space_separated_params_recover() {
    // `(x y : Int)`: one E1005, and both parameters are read.
    let (m, errs) = parse_v2(FileId(0), "fn add(x y : Int) -> Int { x + y }");
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].code.as_deref(), Some("E1005"));
    assert_eq!(errs[0].help, ["give each its type: `(x : Int, y : Int)`"]);
    assert_eq!(
        print::print_module(&m),
        v2("fn add(x : Int, y : Int) -> Int { x + y }")
    );
    // In a type, before `->`; the annotation of an application is not a
    // binder.
    let errs = v2_errors("fn apply(f : (x y : Int) -> Int) -> Int { f 1 2 }");
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert!(v2_errors("fn g(f : Int -> Int, a : Int) -> Int { (f a : Int) }").is_empty());
    // `[implicit a b : Type]`.
    let errs = v2_errors("fn pair[implicit a b : Type](x : a, y : b) -> a { x }");
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
}

/// The rewrites of several names in one binder keep the multiplicity of
/// each name: written as shown, the parameters stay erased or linear.
#[test]
fn multi_names_keep_their_multiplicity() {
    let (m, errs) = parse_v2(FileId(0), "fn f(erased a b : Type, x : a) -> a { x }");
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(
        errs[0].help,
        ["give each its type: `(erased a : Type, erased b : Type)`"]
    );
    assert_eq!(
        print::print_module(&m),
        v2("fn f(erased a : Type, erased b : Type, x : a) -> a { x }")
    );
    let errs = v2_errors("fn g(lin x y : Int) -> Int { x + y }");
    assert_eq!(
        errs[0].help,
        ["give each its type: `(lin x : Int, lin y : Int)`"]
    );
    // A type too long to quote: the template keeps the word too.
    let long = format!("fn h(lin x y : {}Int) -> Int {{ 1 }}", "Int -> ".repeat(10));
    assert_eq!(
        v2_errors(&long)[0].help,
        ["give each its type: `(lin x : A, lin y : A)`"]
    );
    // A function type with commas: each binder keeps its own multiplicity,
    // as the parameters of a `fn` do.
    let (m, errs) = parse_v2(
        FileId(0),
        "fn k(f : (lin x : Int, y : Int) -> Int) -> Int { 1 }",
    );
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(
        errs[0].help,
        ["a function type takes one parameter at a time: `(lin x : Int) -> (y : Int) -> Int`"]
    );
    assert_eq!(
        print::print_module(&m),
        v2("fn k(f : (lin x : Int) -> (y : Int) -> Int) -> Int { 1 }")
    );
    let errs = v2_errors("fn k(f : (erased a : Type, x : a, lin y : Int) -> a) -> Int { 1 }");
    assert_eq!(
        errs[0].help,
        [
            "a function type takes one parameter at a time: `(erased a : Type) -> (x : a) -> (lin y : Int) -> a`"
        ]
    );
    // A type too long to quote is `…`; a rewrite too long, a template.
    let long = format!(
        "fn k(f : (lin x : Int, erased y : {}Int) -> Int) -> Int {{ 1 }}",
        "Int -> ".repeat(10)
    );
    assert_eq!(
        v2_errors(&long)[0].help,
        ["a function type takes one parameter at a time: `(lin x : Int) -> (erased y : …) -> Int`"]
    );
    let many =
        "fn k(f : (lin a : Int, erased b : Int, c : Int, d : Int, e : Int) -> Int) -> Int { 1 }";
    assert_eq!(
        v2_errors(many)[0].help,
        ["a function type takes one parameter at a time: `(lin x : A) -> (erased y : B) -> C`"]
    );
}

#[test]
fn missing_semi_in_trait_points_after_the_item() {
    let src = "trait Shape(a : Type) {\n  fn area(a) -> Int\n  fn name(a) -> String;\n}";
    let errs = v2_errors(src);
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].message, "expected `;`, found keyword `fn`");
    let at = src.find("Int\n").unwrap() as u32 + 3;
    assert_eq!(errs[0].primary_span().map(|s| s.start), Some(at));
}

#[test]
fn unclosed_extern_is_reported_once() {
    let src =
        "extern \"C\" { fn puts(Ptr CChar) -> IO CInt;\nfn a() -> Int { 1 }\nfn b() -> Int { 2 }";
    let (m, errs) = parse_v2(FileId(0), src);
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].message, "expected `}`, found keyword `fn`");
    assert_eq!(
        errs[0].help,
        ["an `extern` block holds declarations without bodies: close it with `}` before `fn a`"]
    );
    assert_eq!(sig_names(&m), ["a", "b"]);
    // A block closed after it keeps E1007.
    has_error(
        "extern \"C\" {\n  fn a() -> Int { 1 }\n}",
        "E1007",
        "has no body",
    );
}

#[test]
fn ensures_result_binder_without_type() {
    let errs = v2_errors("fn f(x : Int) -> Int ensures ((r : Int) => r > x) { x + 1 }");
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(
        errs[0].message,
        "the result of `ensures` is named without a type"
    );
    assert_eq!(errs[0].suggestions[0].replacement, "r");
    let errs = v2_errors("fn h(x : Int) -> Int ensures (r -> r > x) { x + 1 }");
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].help, ["write `ensures (r => r > x)`"]);
    // `(\r => p)` and `(p)` are unchanged.
    assert!(v2_errors("fn h(x : Int) -> Int ensures (\\r => r > x) { x + 1 }").is_empty());
}

#[test]
fn rewrite_quotes_short_single_lines() {
    // The helps quote the source when it is one line of at most 60
    // characters, and give a template otherwise.
    let errs = v2_errors("fn f(x : Int) -> Int requires (x = 0) { 1 }");
    assert_eq!(errs[0].help, ["compare values with `==`: `x == 0`"]);
    let long = "a".repeat(70);
    let errs = v2_errors(&format!(
        "fn f({long} : Int) -> Int requires ({long} = 0) {{ 1 }}"
    ));
    assert_eq!(errs[0].help, ["compare values with `==`"]);
    let errs = v2_errors("fn f(x : Int) -> Int requires (x\n = 0) { 1 }");
    assert_eq!(errs[0].help, ["compare values with `==`"]);
    let errs = v2_errors("fn f(s : String) -> Int requires (\"あい\" = s) { 1 }");
    assert_eq!(errs[0].help, ["compare values with `==`: `\"あい\" == s`"]);
}

// ---- functions ----

#[test]
fn parses_functions_like_the_legacy_syntax() {
    // A list is never the domain of `->`: `[…] ->` is an implicit
    // function type, as in the head of a function.
    same(
        "fn f(g : [Show a] -> a -> String, h : [implicit b : Type, Eq b] -> b) -> Int { 1 }\nfn l() -> List Int { [1] }",
        "f : (g : Show a => a -> String) -> (h : {b : Type} -> Eq b => b) -> Int\nf g h = 1\nl : List Int\nl = [1]\n",
    );
    // (`requires` is a precondition of the function, unlike the legacy
    // syntax: `requires_is_a_precondition_of_the_function`.)
    same(
        "fn f[implicit a : Type](x : a, lin y : B) -> a ensures (\\r => r === x) { x }",
        "f : {a : Type} -> (x : a) -> (1 y : B) -> a\n  ensures \\r => r = x\nf x y = x\n",
    );
    same(
        "fn g(erased n : Nat, lin v : Vect n Int, many k : Int) -> Int { k }",
        "g : (0 n : Nat) -> (1 v : Vect n Int) -> (ω k : Int) -> Int\ng n v k = k\n",
    );
    // Constraints and erased implicit parameters in brackets.
    same(
        "fn elem[implicit a : Type, Eq a](x : a, xs : List a) -> Bool { any (\\y => y == x) xs }",
        "elem : {a : Type} -> Eq a => (x : a) -> (xs : List a) -> Bool\nelem x xs = any (\\y => y == x) xs\n",
    );
    same(
        "fn len[erased n : Nat](v : Vect n Int) -> Int { 0 }",
        "len : {0 n : Nat} -> (v : Vect n Int) -> Int\nlen v = 0\n",
    );
    // Without parameters, without a body, with operators as names.
    same(
        "fn main() -> IO () { pure () }\nfn index(arr : Array a, refined(i : Int | 0 <= i && i < size arr)) -> a;\nfn map(a -> b, List a) -> List b;\nfn id(a) -> a;\nfn (++)(xs : List a, ys : List a) -> List a { append xs ys }",
        "main : IO ()\nmain = pure ()\nindex : (arr : Array a) -> {i : Int | 0 <= i && i < size arr} -> a\nmap : (a -> b) -> List a -> List b\nid : a -> a\n(++) : (xs : List a) -> (ys : List a) -> List a\nxs ++ ys = append xs ys\n",
    );
    // Modifiers in any order, the measure of a recursive function.
    same(
        "trusted total private fn f(n : Int) -> Int decreasing (abs n) { n }\npartial fn g(_ : Int) -> Int { 0 }",
        "trusted total\nprivate f : (n : Int) -> Int\nf n = n\n  decreasing abs n\npartial g : (_ : Int) -> Int\ng _ = 0\n",
    );
    // A refined parameter names its variable; so does a refined result.
    same(
        "fn safeDiv(n : Int, refined(d : Int | d /= 0)) -> Int { n / d }\nfn pos(n : Int) -> refined(r : Int | r > n);",
        "safeDiv : (n : Int) -> {d : Int | d /= 0} -> Int\nsafeDiv n d = n / d\npos : (n : Int) -> {r : Int | r > n}\n",
    );
    // Contracts on unnamed parameters (spec-v0.0.4.md §4).
    same(
        "fn clamp(lo : Int, hi : Int, Int) -> Int ensures (\\r => r >= lo);",
        "clamp : (lo : Int) -> (hi : Int) -> Int -> Int\n  ensures \\r => r >= lo\n",
    );
}

/// `requires (p)` is a precondition of the whole function (12-cirkalang.md
/// §9.1, FEAT-0305): the erased implicit parameter `{0 requires$ : {u$ :
/// () | p}}`, after the last parameter that `p` names (an
/// over-approximation of its free variables) and after the brackets.
#[test]
fn requires_is_a_precondition_of_the_function() {
    let pre = |p: &str| format!("{{0 requires$ : (subset u$ () {p})}}");
    for (src, ty) in [
        // After the parameters it names: a partial application such as
        // `map (clamp lo hi) xs` proves it.
        (
            "fn clamp(lo : Int, hi : Int, x : Int) -> Int requires (lo <= hi) { x }",
            format!(
                "(-> (lo : Int) (-> (hi : Int) (-> {} (-> (x : Int) Int))))",
                pre("(ops lo <= hi)")
            ),
        ),
        // In any order.
        (
            "fn clamp(lo : Int, hi : Int, x : Int) -> Int requires (x > lo) { x }",
            format!(
                "(-> (lo : Int) (-> (hi : Int) (-> (x : Int) (-> {} Int))))",
                pre("(ops x > lo)")
            ),
        ),
        // Without parameters: its only parameter.
        (
            "fn limit() -> Int requires (cap > 0) { 1 }",
            format!("(-> {} Int)", pre("(ops cap > 0)")),
        ),
        // After the brackets, also when it names only what is in them.
        (
            "fn f[erased n : Nat, Eq a](v : Vect n a) -> Int requires (n > 0) { 0 }",
            format!(
                "(-> {{0 n : Nat}} (-> (Eq a) (-> {} (-> (v : (Vect n a)) Int))))",
                pre("(ops n > 0)")
            ),
        ),
        // Never in a function-typed result.
        (
            "fn add(x : Int) -> Int -> Int requires (x > 0) { \\y => x + y }",
            format!("(-> (x : Int) (-> {} (-> Int Int)))", pre("(ops x > 0)")),
        ),
        // Not on the last parameter: a linear one stays as it is.
        (
            "fn put(n : Int, lin a : Unique (Array Int)) -> Unique (Array Int) requires (n >= 0) { a }",
            format!(
                "(-> (n : Int) (-> {} (-> (1 a : (Unique (Array Int))) (Unique (Array Int)))))",
                pre("(ops n >= 0)")
            ),
        ),
        // One parameter each, in the order of the source where they meet.
        (
            "fn clamp(lo : Int, hi : Int, x : Int) -> Int requires (x > 0) requires (lo <= hi) requires (hi < 99) { x }",
            format!(
                "(-> (lo : Int) (-> (hi : Int) (-> {} (-> {} (-> (x : Int) (-> {} Int))))))",
                pre("(ops lo <= hi)"),
                pre("(ops hi < 99)"),
                pre("(ops x > 0)")
            ),
        ),
        // A name hidden by a binder of `p` still counts, and a qualified
        // one does not.
        (
            "fn f(x : Int, y : Int) -> Int requires ((\\y => y > 0) x) requires (M.y > 0) { x }",
            format!(
                "(-> {} (-> (x : Int) (-> (y : Int) (-> {} Int))))",
                pre("(ops M.y > 0)"),
                pre("((\\ (y) (ops y > 0)) x)")
            ),
        ),
        // With `ensures`, which refines the result.
        (
            "fn pos(x : Int) -> Int requires (x > 0) ensures (r => r > 0) { x }",
            format!(
                "(-> (x : Int) (-> {} (subset result$ Int ((\\ (r) (ops r > 0)) result$))))",
                pre("(ops x > 0)")
            ),
        ),
    ] {
        let printed = v2(src);
        let sig = printed
            .lines()
            .find(|l| l.starts_with("(sig "))
            .unwrap_or_else(|| panic!("no signature: {printed}"));
        let (_, got) = sig.split_once(") ").unwrap_or_default();
        assert_eq!(got.strip_suffix(')'), Some(ty.as_str()), "{src}");
    }
    // The clause has the explicit parameters only.
    let clauses = |src: &str| -> Vec<String> {
        v2(src)
            .lines()
            .filter(|l| !l.starts_with("(sig "))
            .map(String::from)
            .collect()
    };
    assert_eq!(
        clauses("fn clamp(lo : Int, hi : Int, x : Int) -> Int requires (lo <= hi) { x }"),
        clauses("fn clamp(lo : Int, hi : Int, x : Int) -> Int { x }")
    );
}

#[test]
fn parses_blocks_and_control_flow() {
    same(
        "fn k(x : Int) -> Int { let y = x + 1; let lin z : Int = y; z }",
        "k : (x : Int) -> Int\nk x = let { y = x + 1; 1 z : Int = y } in z\n",
    );
    same(
        "fn sign(n : Int) -> Int { if (n > 0) { 1 } else if (n < 0) { -1 } else { 0 } }",
        "sign : (n : Int) -> Int\nsign n = if n > 0 then 1 else if n < 0 then -1 else 0\n",
    );
    same(
        "fn h(m : Maybe Int) -> Int { match m { Just x => x; Nothing => 0; } }",
        "h : (m : Maybe Int) -> Int\nh m = case m of { Just x => x; Nothing => 0 }\n",
    );
    same(
        "fn main() -> IO () {\n  do {\n    x <- readInt;\n    let y = x + 1;\n    let z = - y * 2;\n    if (y > 0) { printInt y } else { printInt (negate y) };\n    r <- act?;\n    act2?;\n    Just w <- k r | Nothing => pure 0 | Just _ => pure 1;\n    (a, _) <- h;\n    pure ()\n  }\n}",
        "main : IO ()\nmain = do\n  x <- readInt\n  let y = x + 1\n      z = - y * 2\n  if y > 0 then printInt y else printInt (negate y)\n  r <- act?\n  act2?\n  Just w <- k r\n    | Nothing => pure 0\n    | Just _ => pure 1\n  (a, _) <- h\n  pure ()\n",
    );
    // Lambdas, annotations, sections, tuples, lists, holes, implicit Pi
    // types.
    same(
        "fn f() -> T { \\x, (lin y : Int), _ => (x : Int) }\nfn g() -> T { map (+ 1) . filter (`elem` xs) $ ys }\nfn h() -> Type { [implicit a : Type] -> (x : a) -> a }\nfn k() -> T { (x, y, ?hole, _, [1, 2], (-) 1 2, (- 4), (x `mod`)) }",
        "f : T\nf = \\x, (1 y : Int), _ => (x : Int)\ng : T\ng = map (+ 1) . filter (`elem` xs) $ ys\nh : Type\nh = {a : Type} -> (x : a) -> a\nk : T\nk = (x, y, ?hole, _, [1, 2], (-) 1 2, (- 4), (x `mod`))\n",
    );
    // Propositional equality, `with` and `rewrite`.
    same(
        "fn f(xs : List Int) -> Either (null xs === True) (null xs === False) { with null xs { True => Left Refl; False => Right Refl } }\nfn plusZero(n : Nat, p : plus n Z + 0 === n) -> n === n { rewrite p { Refl } }",
        "f : (xs : List Int) -> Either (null xs = True) (null xs = False)\nf xs = with null xs of\n  True => Left Refl\n  False => Right Refl\nplusZero : (n : Nat) -> (p : plus n Z + 0 = n) -> n = n\nplusZero n p = rewrite p in Refl\n",
    );
    // The borrow sugar (spec-v0.0.3.md §2.2).
    same(
        "fn f(x : A) -> B { borrow x as a { g a } }\nfn h(x : A) -> IO B { borrowIO x as a { do { y <- g a; pure y } } }",
        "f : (x : A) -> B\nf x = borrow x as a in g a\nh : (x : A) -> IO B\nh x = borrowIO x as a in do\n  y <- g a\n  pure y\n",
    );
}

#[test]
fn closed_constructs_are_operands() {
    // `}` ends `if`, `match`, `do` and blocks, so operators may follow.
    assert_eq!(
        v2("fn f(c : Bool) -> Int { if (c) { 1 } else { 2 } + match c { _ => 3 } }"),
        "(sig (f) (-> (c : Bool) Int))\n(def f (c) (ops (if c 1 2) + (case c (_ => 3))))\n"
    );
    assert_eq!(
        v2("fn f() -> IO () { act >>= \\x => do { pure x } }"),
        "(sig (f) (IO ()))\n(def f () (ops act >>= (\\ (x) (do (pure x)))))\n"
    );
    // A block is an expression: its `let`s, then its value.
    assert_eq!(
        v2("fn f() -> Int { 1 + { let x = 2; x } }"),
        "(sig (f) Int)\n(def f () (ops 1 + (let ((x = 2)) x)))\n"
    );
}

// ---- other declarations ----

#[test]
fn parses_declarations_like_the_legacy_syntax() {
    same(
        "module Main;\nimport Core.List;\nimport Data.List as L (sort, (++));\ninfixl 6 +, `div`;\nprim Int : Type;",
        "module Main\nimport Core.List\nimport Data.List as L (sort, (++))\ninfixl 6 +, `div`\nprim Int : Type\n",
    );
    same(
        "data List(a : Type) { Nil : List a; (::) : a -> List a -> List a; }\ndata Maybe(a) { Nothing; Just a; }\ndata Vect -> (erased n : Nat) -> (a : Type) -> Type { VNil : Vect 0 a; VCons : a -> Vect n a -> Vect (S n) a; }\ndata Color deriving (Eq, Show) { Red; Green; }",
        "data List (a : Type) where\n  Nil : List a\n  (::) : a -> List a -> List a\ndata Maybe a = Nothing | Just a\ndata Vect : (0 n : Nat) -> (a : Type) -> Type where\n  VNil : Vect 0 a\n  VCons : a -> Vect n a -> Vect (S n) a\ndata Color = Red | Green deriving (Eq, Show)\n",
    );
    same(
        "trait Show(a : Type) { fn show(a) -> String; fn shows(x : a) -> String { show x } }\ntrait Ord[Eq a](a : Type) { fn compare(a, a) -> Ordering; }",
        "trait Show (a : Type) where\n  show : a -> String\n  shows : (x : a) -> String\n  shows x = show x\ntrait Eq a => Ord (a : Type) where\n  compare : a -> a -> Ordering\n",
    );
    same(
        "impl[implicit a : Type, Show a] Show (List a) { fn show(xs) { showList xs } }\nimpl[implicit a : LType, implicit b : Type, implicit c : Type] Show (T a b c) { fn show(_) { \"T\" } }\nimpl Eq Int { }",
        "impl {a : Type} -> Show a => Show (List a) where\n  show xs = showList xs\nimpl {a : LType} -> {b, c : Type} -> Show (T a b c) where\n  show _ = \"T\"\nimpl Eq Int\n",
    );
    // Constructors with fields under a sort, or beside constructors with
    // types, get the types of the legacy syntax.
    same(
        "data Pair(a : LType, b : LType) -> LType { MkPair a b; }\ndata T(a : Type) { A : T a; private B a (List a); }\ndata U -> Type { C (Int -> Int); }",
        "data Pair (a : LType) (b : LType) : LType where\n  MkPair : a -> b -> Pair a b\ndata T (a : Type) where\n  A : T a\n  private B : a -> List a -> T a\ndata U : Type where\n  C : (Int -> Int) -> U\n",
    );
    same(
        "effect Counter { fn tick(Int) -> (); }\nprivate effect State(s : Type) { fn get() -> s; fn put(s) -> (); }",
        "effect Counter where\n  tick : Int -> ()\n\nprivate effect State (s : Type) where\n  get : s\n  put : s -> ()\n",
    );
    same(
        "test \"no capabilities\" { pure () }\ntest \"two\"(erased clk : Cap Clock, _ : Cap Random) { pure () }\ntests { fn h() -> Int { 2 } test \"in a block\"(net : Cap Network) { check h } }",
        "test \"no capabilities\" = pure ()\ntest \"two\" (0 clk : Cap Clock) (_ : Cap Random) = pure ()\ntests where\n  h : Int\n  h = 2\n  test \"in a block\" (net : Cap Network) = check h\n",
    );
}

#[test]
fn impl_variables_have_multiplicities() {
    // FEAT-0305: `implicit` (no multiplicity in the AST, so that `cirka
    // fmt` writes it back; the resolver makes it 0, open item 19),
    // `erased` and `many`, in the order of the brackets.
    let src = "impl[implicit a : Type, erased n : Nat, Show a, many k : Int] C (T a n k) { }";
    let m = v2_ast(src);
    let ast::DeclKind::Impl(i) = &m.decls[0].kind else {
        panic!("{:?}", m.decls[0].kind)
    };
    let vars: Vec<(&str, Option<ast::Mult>)> = i
        .binders
        .iter()
        .map(|b| (b.name.as_str(), b.mult))
        .collect();
    assert_eq!(
        vars,
        [
            ("a", None),
            ("n", Some(ast::Mult::Zero)),
            ("k", Some(ast::Mult::Many))
        ]
    );
    assert!(i.binders.iter().all(|b| b.kind.is_some()));
    assert_eq!(i.context.len(), 1);
    assert_eq!(
        v2(src),
        "(impl {a : Type} {0 n : Nat} {w k : Int} ((Show a)) (C (T a n k)) )\n"
    );
}

#[test]
fn parses_extern_blocks_like_the_legacy_syntax() {
    same(
        "extern \"C\" link \"z\" {\n  type ZInternal;\n  type Bytef = CUChar;\n  const MAX : CInt = -15;\n  const NAME : String = \"z\";\n  const HALF : CDouble = 0.5;\n  enum Flush : CInt { Z_NO_FLUSH = 0; Z_BAD = -2; }\n  struct Point { x : CInt; y : CArray 2 CFloat; }\n  packed struct P { a : CChar; }\n  union U { i : CInt; }\n  fn deflate(strm : Ptr ZStream, CInt) -> IO CInt;\n  fn deflateInit(Ptr ZStream) -> IO CInt = \"deflateInit_\";\n  fn printf(Ptr CChar, ..., CInt) -> IO CInt;\n  fn call(FunPtr (CInt -> IO CInt), CInt) -> IO CInt = \"dynamic\";\n  fn type(CInt) -> CInt;\n}\nprivate extern \"cirka\" { fn cirka_errno() -> IO Int; }",
        "extern \"C\" link \"z\" where\n  type ZInternal\n  type Bytef = CUChar\n  const MAX : CInt = -15\n  const NAME : String = \"z\"\n  const HALF : CDouble = 0.5\n  enum Flush : CInt where\n    Z_NO_FLUSH = 0\n    Z_BAD = -2\n  struct Point where\n    x : CInt\n    y : CArray 2 CFloat\n  packed struct P where\n    a : CChar\n  union U where\n    i : CInt\n  deflate : (strm : Ptr ZStream) -> CInt -> IO CInt\n  \"deflateInit_\" deflateInit : Ptr ZStream -> IO CInt\n  printf : Ptr CChar -> ... -> CInt -> IO CInt\n  \"dynamic\" call : FunPtr (CInt -> IO CInt) -> CInt -> IO CInt\n  type : CInt -> CInt\nprivate extern \"cirka\" where\n  cirka_errno : IO Int\n",
    );
    let errs = v2_errors(
        "extern \"C\" { fn f(CInt, ..., ...) -> IO (); type foo; const X : CInt = y; fn g(Int) -> Int { 1 } }",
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
            "E1007: an extern function has no body",
        ]
    );
    has_error("extern \"Rust\" { }", "E1007", "unknown calling convention");
    has_error(
        "extern \"C\" link \"a b\" { }",
        "E1007",
        "not the name of a library",
    );
}

// ---- the forms settled in Phase 1-2 (FEAT-0305) ----

#[test]
fn parses_the_forms_settled_in_phase_1_2() {
    // The `;` after the last item of a block of declarations may be left
    // out: the `}` ends it.
    same("data T { A; B }", "data T = A | B");
    for (short, long) in [
        (
            "trait C(a : Type) { fn m(a) -> a; fn n(a) -> a }",
            "trait C(a : Type) { fn m(a) -> a; fn n(a) -> a; }",
        ),
        (
            "effect E { fn op(Int) -> () }",
            "effect E { fn op(Int) -> (); }",
        ),
        (
            "extern \"C\" { type F; fn f(Int) -> Int; enum K : CInt { A = 0; B = 1 } struct P { x : CInt; y : CInt } union U { i : CInt } }",
            "extern \"C\" { type F; fn f(Int) -> Int; enum K : CInt { A = 0; B = 1; } struct P { x : CInt; y : CInt; } union U { i : CInt; } }",
        ),
        (
            "extern \"C\" { const K : CInt = 1 }\nextern \"C\" { type F = CInt }",
            "extern \"C\" { const K : CInt = 1; }\nextern \"C\" { type F = CInt; }",
        ),
        (
            "data V -> (erased n : Nat) -> Type { N : V 0; C : (x : Int) -> V (S n) invariant (x > 0) }",
            "data V -> (erased n : Nat) -> Type { N : V 0; C : (x : Int) -> V (S n) invariant (x > 0); }",
        ),
        (
            "data T(a : Type) { private A a; B }",
            "data T(a : Type) { private A a; B; }",
        ),
        (
            "tests { fn h() -> Int; prim X : Type; infixl 6 +++ }",
            "tests { fn h() -> Int; prim X : Type; infixl 6 +++; }",
        ),
    ] {
        same_v2(short, long);
    }
    // A body that is one `do` drops the block around it: that of a
    // function, a method, a test, a borrow and a branch of `if`.
    same(
        "fn main() -> IO () do { x <- readInt; printInt x }",
        "main : IO ()\nmain = do\n  x <- readInt\n  printInt x\n",
    );
    for (short, long) in [
        (
            "test \"t\" do { pure () }\ntest \"u\"(c : Cap Clock) do { pure () }",
            "test \"t\" { do { pure () } }\ntest \"u\"(c : Cap Clock) { do { pure () } }",
        ),
        (
            "impl Run T { fn run(x) do { a } }\ntrait D(a : Type) { fn d(x : a) -> IO () do { pure () } }",
            "impl Run T { fn run(x) { do { a } } }\ntrait D(a : Type) { fn d(x : a) -> IO () { do { pure () } } }",
        ),
        (
            "fn h(lin x : A) -> IO1 (A, B) { borrowIO x as a do { y <- g a; pure y } }",
            "fn h(lin x : A) -> IO1 (A, B) { borrowIO x as a { do { y <- g a; pure y } } }",
        ),
        (
            "fn f(c : Bool, d : Bool) -> IO () { if (c) do { a; b } else if (d) do { b } else do { a } }",
            "fn f(c : Bool, d : Bool) -> IO () { if (c) { do { a; b } } else if (d) { do { b } } else { do { a } } }",
        ),
    ] {
        same_v2(short, long);
    }
    // A borrow may name its region, which the body can then use.
    same(
        "fn k(lin x : A) -> (A, B) { borrow x as a in r { g a r } }\nfn h(lin x : A) -> IO1 (A, B) { borrowIO x as a in r do { y <- g a r; pure y } }",
        "k : (1 x : A) -> (A, B)\nk x = borrow x (\\r, a => g a r)\nh : (1 x : A) -> IO1 (A, B)\nh x = borrowIO x (\\r, a => do\n  y <- g a r\n  pure y)\n",
    );
    same_v2(
        "fn h(lin x : A) -> IO1 (A, B) { borrowIO x as a in r do { y <- g a r; pure y } }",
        "fn h(lin x : A) -> IO1 (A, B) { borrowIO x as a in r { do { y <- g a r; pure y } } }",
    );
    // The functions are written qualified (qualified names are never
    // keywords).
    same(
        "fn k(lin x : A) -> (A, B) { B.borrow x (\\r, a => g a r) }",
        "k : (1 x : A) -> (A, B)\nk x = B.borrow x (\\r, a => g a r)\n",
    );
    // A module may define and import the functions themselves (ADR-168):
    // `borrow` and `borrowIO` are names after `fn` and in import lists,
    // and nowhere else.
    same(
        "import Data.Borrow (borrow, borrowIO, Ref);\n\
         fn borrow[implicit a : LType](lin x : a) -> a { x }\n\
         fn borrowIO(x : A) -> A { borrow x as a { a } }",
        "import Data.Borrow (borrow, borrowIO, Ref)\nborrow : {a : LType} -> (1 x : a) -> a\n\
         borrow x = x\nborrowIO : (x : A) -> A\nborrowIO x = borrow x as a in a\n",
    );
    for src in [
        "prim borrow : A;",
        "fn f(borrow : A) -> A { x }",
        "fn f(x : A) -> A { let borrowIO = x; x }",
        "fn borrow -> A;",
    ] {
        assert!(!v2_errors(src).is_empty(), "{src}");
    }
    // `ensures (r => p)`: `r` names the result. A lambda or another
    // function of the result is still written as such.
    same(
        "fn f(x : Int) -> Int ensures (r => r >= x) ensures (\\r => r <= 9) { x }",
        "f : (x : Int) -> Int\n  ensures \\r => r >= x\n  ensures \\r => r <= 9\nf x = x\n",
    );
    same(
        "fn f(xs : List Int) -> List Int ensures (isSorted) { xs }",
        "f : (xs : List Int) -> List Int\n  ensures isSorted\nf xs = xs\n",
    );
    for (short, long) in [
        (
            "fn f(x : Int) -> Int ensures (_ => true) { x }",
            "fn f(x : Int) -> Int ensures (\\_ => true) { x }",
        ),
        // The binder may hide a parameter, as `\x` does.
        (
            "fn f(x : Int) -> Int ensures (x => x > 0) { x }",
            "fn f(x : Int) -> Int ensures (\\x => x > 0) { x }",
        ),
        // The body of the binder reaches the `)`.
        (
            "fn f(x : Int) -> Int requires (x > 0) ensures (r => r > 0 && r <= x) ensures (r => r === r) { x }",
            "fn f(x : Int) -> Int requires (x > 0) ensures (\\r => (r > 0 && r <= x)) ensures (\\r => (r === r)) { x }",
        ),
        // Also without a body, and in a trait.
        (
            "trait C(a : Type) { fn m(x : a) -> Int ensures (r => r >= 0) }",
            "trait C(a : Type) { fn m(x : a) -> Int ensures (\\r => r >= 0); }",
        ),
    ] {
        same_v2(short, long);
    }
    // The names of the arguments of an effect operation are labels, which
    // the type of the operation does not have.
    same(
        "effect State(s : Type) { fn get() -> s; fn put(new : s) -> (); fn both(x : Int, Bool) -> s; fn skip(_ : Int) -> () }",
        "effect State (s : Type) where\n  get : s\n  put : s -> ()\n  both : Int -> Bool -> s\n  skip : Int -> ()\n",
    );
    for (short, long) in [
        (
            "effect E { fn tick(n : Int) -> () }",
            "effect E { fn tick(Int) -> () }",
        ),
        // A name bound in the type of an argument is not a label, and a
        // binder of the same name hides a label.
        (
            "effect E { fn op(n : Int, f : (n : Int) -> Vect n Int) -> () }",
            "effect E { fn op(Int, (n : Int) -> Vect n Int) -> () }",
        ),
        (
            "effect E { fn op(r : Int) -> Int ensures (r => r > 0) }",
            "effect E { fn op(Int) -> Int ensures (\\r => r > 0) }",
        ),
        // So do the binders of a subset type, a `let`, a pattern and `<-`.
        (
            "effect E { fn op(n : Int) -> refined(n : Int | n > 0) }",
            "effect E { fn op(Int) -> refined(n : Int | n > 0) }",
        ),
        (
            "effect E { fn op(n : Int) -> () ensures (_ => { let n = 1; n > 0 }) }",
            "effect E { fn op(Int) -> () ensures (_ => { let n = 1; n > 0 }) }",
        ),
        (
            "effect E { fn op(n : Int) -> () ensures (_ => match 1 { n => n > 0 }) }",
            "effect E { fn op(Int) -> () ensures (_ => match 1 { n => n > 0 }) }",
        ),
        (
            "effect E { fn op(n : Int) -> () ensures (_ => do { n <- pure 1; pure (n > 0) }) }",
            "effect E { fn op(Int) -> () ensures (_ => do { n <- pure 1; pure (n > 0) }) }",
        ),
        (
            "effect E { fn op(n : Int) -> () ensures (_ => do { (n, m) <- pure (1, 2); pure (n > m) }) }",
            "effect E { fn op(Int) -> () ensures (_ => do { (n, m) <- pure (1, 2); pure (n > m) }) }",
        ),
        // Labels are not checked against each other: they are not in the
        // AST.
        (
            "effect E { fn op(n : Int, n : Bool) -> () }",
            "effect E { fn op(Int, Bool) -> () }",
        ),
    ] {
        same_v2(short, long);
    }
}

#[test]
fn misuses_of_the_settled_forms() {
    // A `;` between two items is still required, where it goes.
    has_error(
        "extern \"C\" { fn f(Int) -> Int fn g(Int) -> Int }",
        "E1002",
        "add `;` here",
    );
    has_error(
        "trait C(a : Type) { fn m(a) -> a fn n(a) -> a }",
        "E1002",
        "expected `{` or `;`",
    );
    has_error("data T { A : T B : T }", "E1002", "expected `;`");
    // At the top level the `;` is required, also before a stray `}`.
    for src in ["fn f() -> Int", "module M", "import A", "fn f() -> Int }"] {
        let errs = v2_errors(src);
        assert!(
            errs.iter().any(|e| e.code.as_deref() == Some("E1002")
                && e.message.starts_with("expected `")
                && e.message.contains(";`")),
            "{src}: {:?}",
            messages(&errs)
        );
    }
    for src in [
        "data T { A; B }",
        "effect E { fn tick(Int) -> () }",
        "trait C(a : Type) { fn m(a) -> a }",
    ] {
        assert!(v2_errors(src).is_empty(), "{src}");
    }
    // A method of an `impl` needs its body.
    has_error("impl C T { fn m(x) }", "E1005", "needs a body");
    // A body follows the header without `=`; `do` is followed by its
    // block.
    has_error(
        "fn main() -> IO () = do { pure () }",
        "E1002",
        "the body follows the header without `=`",
    );
    has_error("fn f() -> IO () do pure ()", "E1002", "expected `{`");
    has_error(
        "fn f(n : Nat) -> n = n do { Refl }",
        "E1002",
        "propositional equality is `===`",
    );
    // A `do` body where no body goes is reported as a block is.
    has_error(
        "extern \"C\" { fn f(Int) -> Int do { 1 } }",
        "E1007",
        "no body",
    );
    assert_eq!(
        v2_errors("extern \"C\" { fn f(Int) -> Int do { 1 } }\nfn g() -> Int { 2 }").len(),
        1
    );
    has_error(
        "effect E { fn op(Int) -> () do { pure () } }",
        "E1122",
        "only the signatures",
    );
    // `in` is followed by the name of the region, then by the body. A
    // borrow without a name is read on (one error).
    for (src, needle) in [
        (
            "fn f(lin x : A) -> B { borrow x as a in { g a } }",
            "`in` names the region of the borrow",
        ),
        (
            "fn f(lin x : A) -> B { borrowIO x as a in _ do { g a } }",
            "leave out `in _`: `borrowIO x as a { … }`",
        ),
    ] {
        has_error(src, "E1002", needle);
        assert_eq!(v2_errors(src).len(), 1, "{src}");
    }
    has_error(
        "fn f(lin x : A) -> B { borrow x as a in 1 { g a } }",
        "E1002",
        "expected the name of a region",
    );
    // The legacy `in e`: `g` is the region, and the body is missing.
    has_error(
        "fn f(lin x : A) -> B { borrow x as a in g a }",
        "E1002",
        "the body of a borrow is a block",
    );
    // The function form needs the qualified name.
    has_error(
        "fn f(lin x : A) -> B { borrow x (\\r, a => g a) }",
        "E1002",
        "`borrow x as a in r { … }` also names the region",
    );
    // The argument of `ensures` is in parentheses; a binder without `\`
    // is only there.
    for src in [
        "fn f(x : Int) -> Int ensures r => r > 0 { x }",
        "fn f(x : Int) -> Int ensures \\r => r > 0 { x }",
    ] {
        has_error(
            src,
            "E1002",
            "write `ensures (r => p)`: `r` names the result",
        );
    }
    has_error(
        "fn f(x : Int) -> Int requires x > 0 { x }",
        "E1002",
        "write `requires (…)`",
    );
    has_error(
        "fn f(x : Int) -> Int ensures (r => ) { x }",
        "E1002",
        "expected",
    );
    has_error(
        "fn f(x : Int) -> Int ensures (r => r > 0 { x }",
        "E1002",
        "expected `)`",
    );
    // A label cannot be used by the rest of the signature: the type of a
    // later argument (a name alone is a type there), the result or a
    // contract. The use is shown, and the label; one error each.
    for (src, used) in [
        ("effect E { fn op(n : Int) -> Vect n Int; }", "n Int;"),
        (
            "effect E { fn op(n : Int, v : Vect n Int) -> (); }",
            "n Int)",
        ),
        (
            "effect E { fn op(n : Int) -> () ensures (_ => n > 0); }",
            "n > 0",
        ),
        (
            "effect E { fn op(n : Int) -> Int ensures (r => r > n); }",
            "n); }",
        ),
        ("effect E { fn op(a : Type, a) -> (); }", "a) ->"),
        // A label hides a type parameter of the same name.
        ("effect S(s : Type) { fn swap(s : s) -> s; }", "s; }"),
        // Uses in the type of a binder of a lambda or of a `let`, and an
        // operator in backticks.
        (
            "effect E { fn op(n : Int) -> () ensures (_ => (\\(m : Vect n Int) => True) v); }",
            "n Int) =>",
        ),
        (
            "effect E { fn op(n : Int) -> () ensures (_ => { let m : Vect n Int = v; True }); }",
            "n Int = v",
        ),
        (
            "effect E { fn op(n : Int) -> () ensures (_ => 1 `n` 2); }",
            "`n` 2",
        ),
        // A binder of the same name does not hide a label where it is not
        // in scope: the scrutinee of its `match`, the right of its `<-`
        // or `let`.
        (
            "effect E { fn op(n : Int) -> () ensures (_ => match n { n => n > 0 }); }",
            "n { n =>",
        ),
        (
            "effect E { fn op(n : Int) -> () ensures (_ => do { n <- pure n; pure (n > 0) }); }",
            "n; pure",
        ),
        (
            "effect E { fn op(n : Int) -> () ensures (_ => { let n = n; n > 0 }); }",
            "n; n > 0",
        ),
    ] {
        let errs = v2_errors(src);
        assert_eq!(errs.len(), 1, "{src}: {:?}", messages(&errs));
        has_error(
            src,
            "E1122",
            "the type of an operation cannot use its argument",
        );
        has_error(
            src,
            "E1122",
            "rename the argument; its name is only a label",
        );
        let at = |s: Option<Span>| s.map(|s| s.start as usize);
        assert_eq!(at(errs[0].primary_span()), src.rfind(used), "{src}");
    }
    // Multiplicities, refinements and implicit parameters stay E1122.
    for src in [
        "effect E { fn op(lin x : Int) -> (); }",
        "effect E { fn op(refined(n : Int | n > 0)) -> (); }",
        "effect E { fn op(x : refined(n : Int | n > 0)) -> (); }",
        "effect E { fn op[implicit a : Type](a) -> a; }",
    ] {
        has_error(
            src,
            "E1122",
            "the arguments of an operation are plain values",
        );
    }
    // An operation with a body: the body is the error, and its signature
    // follows the rules of one without a body, so a label is not reported
    // as an argument that is not plain.
    for src in [
        "effect E { fn op(n : Int) -> () { () } }",
        "effect E { fn op(n : Int, _ : Bool) -> () do { pure () } }",
    ] {
        let errs = v2_errors(src);
        assert_eq!(errs.len(), 1, "{src}: {:?}", messages(&errs));
        has_error(src, "E1122", "only the signatures");
    }
    for (src, code, needle) in [
        (
            "effect E { fn op(n : Int) -> Vect n Int { v } }",
            "E1122",
            "cannot use its argument `n`",
        ),
        (
            "effect E { fn op(lin x : Int) -> () { () } }",
            "E1122",
            "the arguments of an operation are plain values",
        ),
        (
            "effect E { fn op(Int) -> () { () } }",
            "E1005",
            "needs a name",
        ),
    ] {
        let errs = v2_errors(src);
        assert_eq!(errs.len(), 2, "{src}: {:?}", messages(&errs));
        has_error(src, "E1122", "only the signatures");
        has_error(src, code, needle);
    }
    // Elsewhere `x => e` is a constraint: no lambda is made.
    let m = v2_ast("fn f(x : Int) -> Int { let g = (y => y); g }");
    assert!(
        !print::print_module(&m).contains("(\\ (y)"),
        "{}",
        print::print_module(&m)
    );
}

// ---- diagnostics ----

#[test]
fn v2_errors_point_to_the_v2_forms() {
    // Legacy forms.
    has_error("f x = x", "E1002", "fn name(x : A) -> R");
    has_error("f : Int -> Int", "E1002", "fn name(x : A) -> R");
    has_error(
        "fn f(x : Int) -> Int = x;",
        "E1002",
        "the body of a function is a block",
    );
    has_error(
        "fn f(0 x : Int) -> Int { x }",
        "E1002",
        "multiplicities are words",
    );
    has_error(
        "fn f(x : Int) -> Int { case x of { _ => 1 } }",
        "E1002",
        "match e",
    );
    has_error(
        "fn f(x : Bool) -> Int { if x then 1 else 2 }",
        "E1002",
        "if (c)",
    );
    has_error("fn f(x : Bool) -> Int { if (x) { 1 } }", "E1002", "`else`");
    has_error("fn f(x : Int) -> Bool { x = 1 }", "E1002", "`===`");
    has_error(
        "fn f(x : Int) -> Int { let y = x in y }",
        "E1002",
        "let … in",
    );
    has_error(
        "fn f(x : Int) -> Int { let g y = y; g x }",
        "E1002",
        "let f = \\x => e;",
    );
    has_error(
        "fn f(x : {n : Int | n > 0}) -> Int { 1 }",
        "E1002",
        "refined(x : A | p)",
    );
    has_error(
        "fn f{a : Type}(x : a) -> a { x }",
        "E1002",
        "[implicit a : Type]",
    );
    has_error(
        "fn f[a : Type](x : a) -> a { x }",
        "E1002",
        "starts with `implicit`",
    );
    has_error(
        "fn f(x, y : Int) -> Int { x }",
        "E1005",
        "the parameter `x` needs a type",
    );
    has_error("fn f(Int) -> Int { 1 }", "E1005", "needs a name");
    has_error("fn f(x : Int) { x }", "E1005", "`f` needs a type");
    has_error(
        "fn f() -> Type { (x, y : A) -> B }",
        "E1002",
        "one variable",
    );
    has_error(
        "data T = A | B",
        "E1002",
        "data T(a : Type) { C : T a; D a; }",
    );
    has_error("data T : Type { A : T; }", "E1002", "`->`");
    has_error("fn f(x : Int) -> Int { x } where", "E1002", "`where`");
    // Modifiers.
    has_error(
        "total data T { A; }",
        "E1005",
        "must be followed by a function",
    );
    has_error(
        "private private fn f() -> Int { 1 }",
        "E1005",
        "repeats a modifier",
    );
    has_error(
        "fn f(n : Int) -> Int decreasing (n);",
        "E1005",
        "needs the body",
    );
    // Traits, impls, effects, tests.
    has_error(
        "impl Show Int { fn show(x : Int) -> String { \"\" } }",
        "E1006",
        "without types",
    );
    has_error(
        "impl Show Int { fn show(x : Int) { \"\" } }",
        "E1005",
        "without types",
    );
    has_error(
        "impl[a : Type] Show a { }",
        "E1002",
        "starts with `implicit`",
    );
    has_error(
        "impl[lin a : Type] Show a { }",
        "E1006",
        "are `implicit`, `erased` or `many`",
    );
    has_error("private impl Show Int { }", "E1006", "cannot be private");
    has_error(
        "trait C[implicit a : Type](a) { }",
        "E1006",
        "no implicit parameters",
    );
    has_error(
        "trait[Eq a] Ord(a) { }",
        "E1002",
        "trait Ord[Eq a](a : Type)",
    );
    has_error("trait C(a) { fn m(x) { x } }", "E1005", "`m` needs a type");
    has_error(
        "effect E { fn op(lin x : Int) -> (); }",
        "E1122",
        "has no multiplicity, refinement or implicit parameter: `fn op(x : A, y : B) -> R;`",
    );
    has_error(
        "effect E { fn op(Int) -> () { () } }",
        "E1122",
        "only the signatures",
    );
    has_error("tests { tests { } }", "E1003", "nested");
    has_error(
        "fn f() -> Int { 1 }\nmodule M;",
        "E1003",
        "must be the first",
    );
    has_error(
        "fn f() -> Int { 1 }\nimport M;",
        "E1003",
        "before the declarations",
    );
    has_error("mutual { fn f() -> Int { 1 } }", "E1004", "`mutual`");
    assert_eq!(v2_errors("mutual { fn f() -> Int { 1 } }").len(), 1);
    // Contracts. `requires` is a precondition, which the callers of a
    // function prove: not of what is not called by name.
    has_error(
        "trait C(a : Type) { fn m(x : a, k : Int) -> Int requires (k > 0); }",
        "E1008",
        "a method of a `trait` has no precondition",
    );
    has_error(
        "effect E { fn op(Int) -> () requires (True); }",
        "E1008",
        "an operation of an `effect` has no precondition",
    );
    has_error(
        "fn main() -> IO () requires (True) { pure () }",
        "E1008",
        "`main` has no precondition",
    );
    // Only E1008 for an operation: its `requires` is not checked for
    // labels (E1122).
    assert_eq!(
        v2_errors("effect E { fn op(n : Int) -> () requires (n > 0) requires (n > 1); }").len(),
        1
    );
    has_error(
        "fn f(x : Int) -> Int requires x > 0 { x }",
        "E1002",
        "requires (…)",
    );
    has_error("data T { C Int invariant (true); }", "E1008", "`invariant`");
    has_error(
        "impl Show Int { fn show(x) requires (x > 0) { \"\" } }",
        "E1008",
        "contract",
    );
    // Expressions.
    has_error("fn f() -> Int { }", "E1002", "a block ends with its value");
    has_error(
        "fn f() -> Int { 1; 2 }",
        "E1002",
        "the value of a block is its last item",
    );
    has_error("fn f() -> Int { 1, 2 }", "E1002", "separated by `;`");
    has_error("fn f() -> Int { x <- g; x }", "E1002", "do {");
}

#[test]
fn v2_asks_indexed_data_types_for_constructor_types() {
    // Under a sort with indices, a constructor with fields has no type:
    // an error for each, which shows its signature.
    let src = "data Vect(a : Type) -> (erased n : Nat) -> Type { VNil; VCons a (Vect a n); }\nfn f() -> Int { 1 }";
    let (m, errs) = parse_v2(FileId(0), src);
    assert_eq!(errs.len(), 2, "{:?}", messages(&errs));
    for (e, (name, hint)) in errs.iter().zip([
        ("VNil", "`VNil : Vect a …;`"),
        ("VCons", "`VCons : a -> Vect a n -> Vect a …;`"),
    ]) {
        assert_eq!(e.code.as_deref(), Some("E1002"));
        assert_eq!(
            e.message,
            format!("the constructor `{name}` of an indexed data type needs a type")
        );
        assert_eq!(
            e.help,
            [format!(
                "an indexed data type needs constructor types: {hint}"
            )]
        );
        let at = src.find(name).unwrap() as u32;
        assert_eq!(e.primary_span().map(|s| s.start), Some(at));
    }
    assert!(print::print_module(&m).contains("(def f () 1)"));
    // Operators and fields that are not simple types.
    has_error(
        "data V -> (n : Nat) -> Type { (:+) Int (\\x => x); }",
        "E1002",
        "`(:+) : Int -> … -> V …;`",
    );
    // A sort that is not syntactically a function type is left to the
    // elaborator, and constructors with types are fine.
    assert!(v2_errors("data V -> K { A; }").is_empty());
    assert!(v2_errors("data V -> (n : Nat) -> Type { A : V 0; }").is_empty());
}

#[test]
fn v2_hints_at_the_forms_of_other_languages() {
    // `===` where a value is compared.
    let errs = v2_errors("fn f(x : Int) -> Int { if (x === 1) { 1 } else { 2 } }");
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(
        errs[0].help,
        ["`===` is propositional equality (a type); compare values with `==`"]
    );
    has_error(
        "fn f(a : Int, b : Int, c : Int) -> Type { a === b === c }",
        "E1002",
        "`===` does not chain",
    );
    assert_eq!(
        v2_errors("fn f(a : Int, b : Int, c : Int) -> Type { a === b === c }").len(),
        1
    );
    // `=` for `===` in types.
    for src in [
        "fn f(n : Nat) -> n = n { Refl }",
        "fn f(n : Nat, p : n = n) -> Int { 1 }",
    ] {
        has_error(src, "E1002", "propositional equality is `===`");
    }
    // A function without a name.
    let errs = v2_errors("fn (x : Int) -> Int { x }\nfn g() -> Int { 1 }");
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].message, "expected a function name, found `(`");
    assert!(
        errs[0].help[0].contains("\\(x : A) => e"),
        "{:?}",
        errs[0].help
    );
    assert!(v2_errors("fn (+)(x : Int, y : Int) -> Int { x }").is_empty());
    // `let mut`: reported, and the binding read on.
    let (m, errs) = parse_v2(FileId(0), "fn f() -> Int { let mut x = 1; x }");
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].message, "bindings are immutable in the v2 syntax");
    assert!(
        print::print_module(&m).contains("(let ((x = 1)) x)"),
        "{}",
        print::print_module(&m)
    );
    assert!(v2_errors("fn f(mut : Int) -> Int { let y = mut; y }").is_empty());
    // Modifiers of imports.
    let (m, errs) = parse_v2(FileId(0), "private import Foo;\nfn f() -> Int { 1 }");
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].code.as_deref(), Some("E1005"));
    assert_eq!(errs[0].message, "`import` takes no modifiers");
    let out = print::print_module(&m);
    assert!(
        out.contains("(import Foo") && out.contains("(def f () 1)"),
        "{out}"
    );
    has_error("total module M;", "E1005", "`module` takes no modifiers");
    // The constraints of an instance in the legacy syntax.
    let src = "impl Show a => Show (List a) { fn show(xs) { showList xs } }";
    let (m, errs) = parse_v2(FileId(0), src);
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert!(
        errs[0].help[0].contains("impl[implicit a : Type, Show a] Show (List a) { … }"),
        "{:?}",
        errs[0].help
    );
    assert!(
        print::print_module(&m).contains("Show (List a)"),
        "{}",
        print::print_module(&m)
    );
    // The types of extern blocks at the top level.
    for (src, kw) in [
        ("struct P { x : Int; }", "struct"),
        ("enum Color { Red; }", "enum"),
        ("union U { i : Int; }", "union"),
    ] {
        let (m, errs) = parse_v2(FileId(0), &format!("{src}\nfn f() -> Int {{ 1 }}"));
        assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
        assert_eq!(
            errs[0].message,
            format!("`{kw}` declares a C type, only in an `extern` block")
        );
        assert!(errs[0].help[0].contains("`data "), "{:?}", errs[0].help);
        assert!(print::print_module(&m).contains("(def f () 1)"));
    }
    // Trailing commas: reported at the comma, and the list read on.
    for src in [
        "fn f(x : Int,) -> Int { x }",
        "fn f[implicit a : Type,](x : a) -> a { x }",
        "data T(a : Type,) { C a; }",
    ] {
        let (m, errs) = parse_v2(FileId(0), src);
        assert_eq!(errs.len(), 1, "{src}: {:?}", messages(&errs));
        let comma = src.find(",)").or(src.find(",]")).unwrap() as u32;
        assert_eq!(
            errs[0].primary_span().map(|s| s.start),
            Some(comma),
            "{src}"
        );
        assert_eq!(errs[0].labels[0].message, "remove the trailing `,`");
        assert!(!m.decls.is_empty(), "{src}");
    }
}

#[test]
fn v2_errors_have_positions_and_recover() {
    // Every error has a position.
    let src = "fn f(x : Int) -> Int { x + }\nfn g() -> Int { 1 }\ndata T = A\nfn h() -> Int { if (c) { 1 } }\nfn k() -> Int { 2 }\n";
    let (m, errs) = parse_v2(FileId(0), src);
    assert!(errs.len() >= 3, "{:?}", messages(&errs));
    assert!(errs.iter().all(|e| e.primary_span().is_some()));
    // The declarations after each error are kept.
    let out = print::print_module(&m);
    assert!(
        out.contains("(def g () 1)") && out.contains("(def k () 2)"),
        "{out}"
    );
    // Recovery inside blocks: the other items are still checked.
    let errs = v2_errors("fn f() -> IO () { do { a <- ; b <- g; c <- ; pure () } }");
    assert_eq!(errs.len(), 2, "{:?}", messages(&errs));
    let errs = v2_errors("trait C(a) { fn m(a) -> ; fn n(a) -> Int; fn o(a) -> ; }");
    assert_eq!(errs.len(), 2, "{:?}", messages(&errs));
    // A missing `;` before the next declaration is reported once, at the
    // end of the previous token, and the declaration is kept.
    let (m, errs) = parse_v2(FileId(0), "import A\nfn f() -> Int { 1 }");
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].message, "expected `;`, found keyword `fn`");
    assert_eq!(
        errs[0].primary_span().map(|s| (s.start, s.end)),
        Some((8, 8))
    );
    assert_eq!(errs[0].labels[0].message, "add `;` here");
    assert!(print::print_module(&m).contains("(def f () 1)"));
    // In a block, an item on a new line: at the end of the item before.
    let src = "fn f() -> Int {\n  let x = 1\n  let y = 2;\n  x + y\n}";
    let errs = v2_errors(src);
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].message, "expected `;` or `}`, found keyword `let`");
    let at = src.find("1\n").unwrap() as u32 + 1;
    assert_eq!(
        errs[0].primary_span().map(|s| (s.start, s.end)),
        Some((at, at))
    );
    assert_eq!(errs[0].labels[0].message, "add `;` here");
    // On the same line, at the token.
    let errs = v2_errors("fn f() -> Int { let x = 1 let y = 2; x }");
    assert_eq!(errs[0].labels[0].message, "expected `;` or `}`");
    // A stray `}`.
    let (m, errs) = parse_v2(FileId(0), "}\nfn f() -> Int { 1 }");
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert!(print::print_module(&m).contains("(def f () 1)"));
    // An unclosed block at the end of the file.
    has_error("fn f() -> Int { 1", "E1002", "`}`");
    has_error("data T { A;", "E1002", "`}`");
}

#[test]
fn v2_reports_unclosed_blocks_once() {
    // A declaration inside a block of expressions: the innermost block that
    // is not closed is reported, once, and the declaration is kept.
    let src =
        "fn f(x : T) -> Int {\n  match x {\n    A => 1;\n    B => { 2;\n\nfn g() -> Int { 3 }\n";
    let (m, errs) = parse_v2(FileId(0), src);
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].message, "expected `}`, found keyword `fn`");
    let open = src.find("{ 2").unwrap() as u32;
    assert!(
        errs[0]
            .labels
            .iter()
            .any(|l| !l.primary && l.span.start == open && l.message.contains("not closed")),
        "{:?}",
        errs[0].labels
    );
    assert!(print::print_module(&m).contains("(def g () 3)"));
    // After an error inside the block too: the error, then the block.
    let src = "fn f() -> Int {\n  1 +\n\nprivate fn g() -> Int { 3 }";
    let (m, errs) = parse_v2(FileId(0), src);
    assert_eq!(errs.len(), 2, "{:?}", messages(&errs));
    assert_eq!(
        errs[0].message,
        "expected an expression, found keyword `private`"
    );
    assert_eq!(errs[1].message, "expected `}`, found keyword `private`");
    assert!(
        errs[1]
            .labels
            .iter()
            .any(|l| !l.primary && l.span.start == 14 && l.message.contains("not closed")),
        "{:?}",
        errs[1].labels
    );
    assert!(print::print_module(&m).contains("(def g () 3)"));
    // At the end of the file, the label points to the block.
    let errs = v2_errors("fn f() -> IO () {\n  do {\n    pure ()");
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert!(
        errs[0].labels.iter().any(|l| !l.primary),
        "{:?}",
        errs[0].labels
    );
    let errs = v2_errors("trait C(a) {\n  fn m(a) -> a;");
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert!(
        errs[0].labels.iter().any(|l| !l.primary),
        "{:?}",
        errs[0].labels
    );
    // `test` and `tests` are names in expressions.
    assert!(v2_errors("fn f() -> IO () { do { test \"a\"; tests } }").is_empty());
}

/// The `{` of a block, in `src`, at its `n`-th occurrence (from 0).
fn brace(src: &str, n: usize) -> u32 {
    src.match_indices('{').nth(n).expect("a `{`").0 as u32
}

/// A label of `e` other than its primary one starts at `at`.
#[track_caller]
fn points_to(e: &Diagnostic, at: u32, text: &str) {
    assert!(
        e.labels
            .iter()
            .any(|l| !l.primary && l.span.start == at && l.message.contains(text)),
        "{}: {:?}",
        e.message,
        e.labels
    );
}

#[test]
fn v2_reports_unclosed_declaration_blocks() {
    // An extern block that is not closed: the `}` is missing before the
    // first function with a body (FEAT-0306), reported once, and the
    // functions are read at the top level.
    let src = "extern \"C\" { fn puts(Ptr CChar) -> IO CInt;\nfn a() -> Int { 1 }\nfn b() -> Int { 2 }\nfn main() -> IO () { pure () }\n";
    let (m, errs) = parse_v2(FileId(0), src);
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].message, "expected `}`, found keyword `fn`");
    points_to(&errs[0], brace(src, 0), "not closed");
    assert_eq!(sig_names(&m), ["a", "b", "main"]);
    // A data block is not closed where a declaration starts: reported
    // once, and the declarations after it are read.
    let src = "data Color { Red; Green;\nfn a() -> Int { 1 }\nfn b() -> Int { 2 }\n";
    let (m, errs) = parse_v2(FileId(0), src);
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].message, "expected `}`, found keyword `fn`");
    points_to(&errs[0], brace(src, 0), "not closed");
    let out = print::print_module(&m);
    assert!(
        out.contains("(Green )") && out.contains("(def a () 1)") && out.contains("(def b () 2)"),
        "{out}"
    );
    // After an error in the block, at the end of the file.
    let errs = v2_errors("data T { A; B : ;\n");
    assert_eq!(errs.len(), 2, "{:?}", messages(&errs));
    assert_eq!(errs[1].message, "expected `}`, found end of file");
    // A struct of an extern block that is not closed ends at the next
    // extern declaration (where the braces after it do not balance), and
    // the extern block at the end of the file.
    let src = "extern \"C\" {\n  struct P { x : CInt;\n  fn f(P) -> CInt;\n";
    let (m, errs) = parse_v2(FileId(0), src);
    assert_eq!(errs.len(), 2, "{:?}", messages(&errs));
    assert_eq!(errs[0].message, "expected `}`, found keyword `fn`");
    points_to(&errs[0], brace(src, 1), "not closed");
    assert_eq!(errs[1].message, "expected `}`, found end of file");
    points_to(&errs[1], brace(src, 0), "not closed");
    let out = print::print_module(&m);
    assert!(
        out.contains("(struct P (x CInt))") && out.contains("(f (-> P CInt))"),
        "{out}"
    );
    // A field named `type` is a field.
    assert!(v2_errors("extern \"C\" { struct E { type : CInt; } }").is_empty());
    // In a block that is closed after it, a declaration is misplaced: it
    // is skipped, and the block read on.
    let src = "data T { A; fn f() -> Int { 1 } B; }\nfn g() -> Int { 2 }";
    let (m, errs) = parse_v2(FileId(0), src);
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].code.as_deref(), Some("E1003"));
    assert_eq!(
        errs[0].message,
        "a declaration cannot appear inside a block"
    );
    points_to(&errs[0], brace(src, 0), "in this block");
    let out = print::print_module(&m);
    assert!(
        out.contains("(A )\n  (B )") && out.contains("(def g () 2)"),
        "{out}"
    );
    // A trait reads the declarations it may not contain (to report them)
    // unless its `}` is missing before them.
    has_error(
        "trait C(a) { data D { X; } }",
        "E1006",
        "only method signatures",
    );
    let src = "trait C(a) {\n  fn m(a) -> a;\n\ndata D { X; }\n";
    let errs = v2_errors(src);
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].message, "expected `}`, found keyword `data`");
}

#[test]
fn v2_tells_misplaced_declarations_from_unclosed_blocks() {
    // The block is closed after the declaration: the declaration is
    // misplaced, skipped, and the block read on.
    let src = "fn f() -> Int {\n  fn g(x : Int) -> Int { x }\n  g 1\n}\nfn h() -> Int { 2 }\n";
    let (m, errs) = parse_v2(FileId(0), src);
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].code.as_deref(), Some("E1003"));
    assert_eq!(
        errs[0].message,
        "a declaration cannot appear inside a block"
    );
    assert!(
        errs[0]
            .help
            .iter()
            .any(|h| h.contains("let f = \\(x : A) => e;") && h.contains("top level")),
        "{:?}",
        errs[0].help
    );
    points_to(&errs[0], brace(src, 0), "in this block");
    assert!(print::print_module(&m).contains("(def h () 2)"));
    // In `do`, and with modifiers.
    let errs = v2_errors(
        "fn main() -> IO () {\n  do {\n    private fn helper(x : Int) -> Int { x };\n    printInt (helper 1)\n  }\n}\n",
    );
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].code.as_deref(), Some("E1003"));
    // A declaration keyword where an expression is expected: the item is
    // skipped with it, and the block read on.
    let src =
        "fn f() -> Int {\n  let g = fn(x : Int) -> Int { x };\n  g 1\n}\nfn h() -> Int { 2 }\n";
    let (m, errs) = parse_v2(FileId(0), src);
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(
        errs[0].message,
        "expected an expression, found keyword `fn`"
    );
    assert!(print::print_module(&m).contains("(def h () 2)"));
    // Where the braces do not balance, the `}` is missing: the block ends
    // before the declaration, which is read at the top level (and so is
    // what follows it).
    let src = "fn f() -> Int {\n  fn g(x : Int) -> Int { x }\n  g 1\n\nfn h() -> Int { 2 }\n";
    let (m, errs) = parse_v2(FileId(0), src);
    assert_eq!(errs.len(), 2, "{:?}", messages(&errs));
    assert_eq!(errs[0].message, "expected `}`, found keyword `fn`");
    assert_eq!(errs[0].primary_span().map(|s| s.start), Some(18));
    points_to(&errs[0], brace(src, 0), "not closed");
    assert_eq!(errs[1].message, "expected a declaration, found `g`");
    let out = print::print_module(&m);
    assert!(
        out.contains("(def g (x) x)") && out.contains("(def h () 2)"),
        "{out}"
    );
}

#[test]
fn v2_errors_follow_the_source() {
    // The implicit parameters of the legacy syntax are reported once, and
    // the function is read on.
    let (m, errs) = parse_v2(
        FileId(0),
        "fn p{a : Type}(x : a) -> a { x }\nfn q() -> Int { 1 }",
    );
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert!(
        errs[0]
            .help
            .iter()
            .any(|h| h.contains("[implicit a : Type]"))
    );
    assert!(print::print_module(&m).contains("(def q () 1)"));
    has_error("fn f { x }", "E1002", "a function without parameters");
    // The checks of a block run after its items are parsed; the errors are
    // still in the order of the source.
    let errs = v2_errors(
        "effect E {\n  fn op(lin x : Int) -> ();\n  fn other(Int) -> () { () }\n}\nfn g(x, y : Int) -> Int { x }",
    );
    assert!(errs.len() >= 3, "{:?}", messages(&errs));
    let starts: Vec<u32> = errs
        .iter()
        .map(|e| e.primary_span().map_or(0, |s| s.start))
        .collect();
    assert!(starts.is_sorted(), "{starts:?}");
}

#[test]
fn parses_standalone_expressions() {
    let (e, errs) = parse_expr_v2(
        FileId(0),
        "\\x => match x { 0 => a === b; _ => { let y = x; y } }",
    );
    assert!(errs.is_empty(), "{:?}", messages(&errs));
    assert_eq!(
        e.map(|e| print::expr(&e)).as_deref(),
        Some("(\\ (x) (case x (0 => (= a b)) (_ => (let ((y = x)) y))))")
    );
    // The whole input is the expression.
    let (_, errs) = parse_expr_v2(FileId(0), "f x }");
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert!(errs[0].message.contains("the end of the expression"));
    let (e, errs) = parse_expr_v2(FileId(0), "");
    assert!(e.is_none() && errs.len() == 1, "{:?}", messages(&errs));
}

#[test]
fn legacy_syntax_is_unchanged() {
    // The new words stay names in the legacy syntax, also where the v2
    // syntax reserves them.
    let out = legacy(
        "fn : Int -> Int\nfn match = match\nlin many = many\nrefined = 1\nl borrow = borrow 1\nf x = borrow x as a in g a\n",
    );
    assert!(out.contains("(def fn (match) match)"), "{out}");
    assert!(out.contains("(def lin (many) many)"), "{out}");
    assert!(out.contains("(def l (borrow) (borrow 1))"), "{out}");
    assert!(
        out.contains("(def f (x) (borrow x (\\ (_ a) (g a))))"),
        "{out}"
    );
}

#[test]
fn parse_with_selects_the_syntax() {
    assert_eq!(Syntax::from_name("legacy"), Some(Syntax::Legacy));
    assert_eq!(Syntax::from_name("v2"), Some(Syntax::V2));
    assert_eq!(Syntax::from_name("v3"), None);
    for s in Syntax::ALL {
        assert_eq!(Syntax::from_name(s.name()), Some(s));
    }
    let (_, errs) = parse_with(Syntax::Legacy, FileId(0), "f : Int\nf = 1\n");
    assert!(errs.is_empty());
    let (_, errs) = parse_with(Syntax::V2, FileId(0), "f : Int\nf = 1\n");
    assert!(!errs.is_empty());
    let (_, errs) = parse_with(Syntax::V2, FileId(0), "fn f() -> Int { 1 }");
    assert!(errs.is_empty());
}

// ---- robustness ----

/// Valid v2 programs that use most of the syntax.
const SAMPLES: [&str; 3] = [
    "module M;\nimport A.B as C (x, (+));\ninfixr 5 ++;\ndata T(a : Type) deriving (Eq) { A a; private B; }\ndata V -> (erased n : Nat) -> Type { N : V 0; C : (x : Int) -> V (S n) invariant (x > 0); }\ntrait Ord[Eq a](a : Type) { fn cmp(a, a) -> Int; fn le(x : a, y : a) -> Bool { cmp x y <= 0 } }\nimpl[implicit a : Type, Show a] Show (List a) { fn show(xs) { showList xs } }\n",
    "total private fn f[implicit a : Type, erased n : Nat](lin x : V n, refined(y : Int | y > 0)) -> refined(r : Int | r === y) requires (y < 9) ensures (\\r => r > 0) ensures (q => q < 9) decreasing (y) {\n  let z = match x { N => 1; C k => -k * 2; };\n  if (z > 0) { borrow x as b in q { g b z } } else if (z == 0) { (z, [1, 2], (+ 1), (`div` 2)) } else { rewrite p { Refl } }\n}\nfn main() -> IO () { do { a <- f 1?; Just b <- g a | Nothing => pure (); let c = \\u, (lin v : Int) => (u : Int); borrowIO a as r { h r }; pure () } }\nfn main2(c : Bool) -> IO () do { x <- readInt; if (c) do { printInt x } else do { pure () } }\n",
    "effect E(s : Type) { fn get() -> s; fn put(new : s) -> () }\nextern \"C\" link \"m\" { fn sin(CDouble) -> CDouble = \"sin\"; fn printf(Ptr CChar, ...) -> IO CInt; type F; enum M : CInt { A = 0 } packed struct P { x : CInt } union U { y : CInt } const K : CInt = -1 }\ntests { test \"a\"(fs : Cap FileSystem) do { pure () } fn h() -> Int { with f 1 { _ => 2 } } }\nprim Int : Type;\n",
];

#[test]
fn samples_are_valid() {
    for s in SAMPLES {
        let _ = v2(s);
    }
}

/// Deterministic fuzzing: truncations, token insertions and deletions of
/// valid input and random token soups never make the v2 lexer or parser
/// panic, and every error has a position.
#[test]
fn v2_parser_never_panics() {
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let check = |s: &str| {
        let (_, errs) = parse_v2(FileId(0), s);
        assert!(errs.iter().all(|e| e.primary_span().is_some()), "{s:?}");
        let _ = parse_expr_v2(FileId(0), s);
    };
    let pieces = [
        "(", ")", "[", "]", "{", "}", "=>", "->", "\\", "let", "match", "do", "if", "else", ",",
        ";", "::", "-", "\n", "fn", "data", "trait", "impl", "effect", "extern", "`", "_", "?",
        ":", "=", "===", "|", "<-", "refined", "implicit", "lin", "erased", "many", "borrow", "as",
        "test", "tests", "\"s\"", "...", "requires", "private", "total", "\t", "ω", "0", "x", "T",
        "in", "ensures", "/*", "*/", "{-", "-}", "//", "&", "!", "<", ">", "where",
    ];
    for src in SAMPLES {
        let chars: Vec<char> = src.chars().collect();
        for i in 0..=chars.len() {
            let s: String = chars[..i].iter().collect();
            check(&s);
        }
        for _ in 0..1500 {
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
            check(&s);
        }
    }
    // Token soups.
    for _ in 0..3000 {
        let n = (next() % 40) as usize;
        let s: Vec<&str> = (0..n)
            .map(|_| pieces[(next() as usize) % pieces.len()])
            .collect();
        check(&s.join(" "));
    }
}

/// Deep nesting is an error (E1010), not a stack overflow.
#[test]
fn v2_limits_nesting() {
    let run = || {
        let deep = |open: &str, close: &str, n: usize| {
            format!("fn f() -> Int {{ {}1{} }}", open.repeat(n), close.repeat(n))
        };
        let cases = [
            deep("(", ")", 5000),
            deep("[", "]", 5000),
            deep("{ ", " }", 5000),
            deep("\\x => ", "", 5000),
            deep("if (c) { ", " } else { 0 }", 5000),
            deep("match x { _ => ", " }", 5000),
            deep("do { ", " }", 5000),
            format!("fn f() -> {}Int {{ 1 }}", "Int -> ".repeat(5000)),
            format!("fn f({}) -> Int {{ 1 }}", "(".repeat(5000)),
            "tests { ".repeat(5000),
            format!(
                "fn f() -> Int {{ match x {{ {}_ => 1 }} }}",
                "(".repeat(5000)
            ),
        ];
        for src in &cases {
            let (_, errs) = parse_v2(FileId(0), src);
            let deep: Vec<&Diagnostic> = errs
                .iter()
                .filter(|e| e.message.contains("nested too deeply"))
                .collect();
            assert_eq!(deep.len(), 1, "{:?}", messages(&errs));
            assert_eq!(deep[0].code.as_deref(), Some("E1010"));
            let _ = parse_expr_v2(FileId(0), src);
        }
        // Nesting below the limit is fine.
        let _ = v2(&format!(
            "fn f() -> Int {{ {}1{} }}",
            "(".repeat(200),
            ")".repeat(200)
        ));
    };
    // The compiler parses on a large stack (cirka-driver). At the limit,
    // the parser uses about 1.5 MiB of stack (opt-level 1).
    std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(run)
        .expect("spawn a thread")
        .join()
        .expect("no stack overflow");
}

const V2_FILE: &str = "module Main;\nimport Data.List;\n\nfn twice(x : Int) -> Int {\n  x + x\n}\n\nfn main() -> IO () do {\n  printInt (twice 2);\n}\n";
const LEGACY_FILE: &str = "module Main\n\ntwice : Int -> Int\ntwice x = x + x\n\nmain : IO ()\nmain = printInt (twice 2)\n";

/// A file in the other syntax is one E1011 that names it and how to
/// choose it, at the first error (FEAT-0306, ADR-163); `parse` and
/// `parse_v2` themselves do not change.
#[test]
fn wrong_syntax_is_one_e1011() {
    let f = FileId(0);
    let (_, legacy_errs) = parse(f, V2_FILE);
    assert!(legacy_errs.len() > 1, "{:?}", messages(&legacy_errs));
    assert!(
        legacy_errs
            .iter()
            .all(|d| d.code.as_deref() != Some("E1011"))
    );
    let (_, errs) = parse_with(Syntax::Legacy, f, V2_FILE);
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    let d = &errs[0];
    assert_eq!(d.code.as_deref(), Some("E1011"));
    assert_eq!(
        d.message,
        "this file is in the v2 syntax, but it is read in the legacy syntax"
    );
    let first = legacy_errs
        .iter()
        .filter_map(Diagnostic::primary_span)
        .min_by_key(|s| s.start);
    assert_eq!(d.primary_span(), first);
    assert!(d.notes[0].contains(&format!("finds {} problems", legacy_errs.len())));
    assert_eq!(
        d.help,
        [
            "compile it with `--syntax=v2`, or set `syntax = \"v2\"` under `[package]` in its `cirka.toml`"
        ]
    );
    let (_, errs) = parse_with(Syntax::V2, f, LEGACY_FILE);
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(
        errs[0].message,
        "this file is in the legacy syntax, but it is read in the v2 syntax"
    );
    assert!(errs[0].help[0].contains("`--syntax=legacy`"));
    assert_eq!(
        errs[0].help[1],
        "or convert it to the v2 syntax with `cirka fmt --to-v2`"
    );
    // Files in their own syntax are unchanged.
    assert!(parse_with(Syntax::V2, f, V2_FILE).1.is_empty());
    assert!(parse_with(Syntax::Legacy, f, LEGACY_FILE).1.is_empty());
    // The help never says "error" (the CLI tests count the word).
    assert!(!format!("{:?}{:?}", d.notes, d.help).contains("error"));
}

/// The help of E1011 tells what the one who chose the syntax changes
/// (FEAT-0306): `--syntax=` reaches only the program; a dependency has its
/// `cirka.toml`, and the libraries have nothing to change.
#[test]
fn wrong_syntax_names_who_chooses() {
    let f = FileId(0);
    let old_lib = Chooser::Package("old-lib".into());
    let (_, errs) = parse_chosen(Syntax::Legacy, &old_lib, f, V2_FILE);
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].code.as_deref(), Some("E1011"));
    assert_eq!(
        errs[0].help,
        ["set `syntax = \"v2\"` under `[package]` in the `cirka.toml` of package `old-lib`"]
    );
    let (_, errs) = parse_chosen(Syntax::V2, &Chooser::Compiler, f, LEGACY_FILE);
    assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
    assert_eq!(errs[0].code.as_deref(), Some("E1011"));
    assert!(errs[0].help.is_empty(), "{:?}", errs[0].help);
    assert_eq!(errs[0].notes.len(), 1);
    // The note on a file that parses in neither syntax, likewise.
    let broken = V2_FILE.replace("x + x", "x + ");
    let (_, errs) = parse_chosen(Syntax::Legacy, &old_lib, f, &broken);
    let helps: Vec<&String> = errs.iter().flat_map(|d| &d.help).collect();
    assert_eq!(
        helps,
        [
            "if it is, set `syntax = \"v2\"` under `[package]` in the `cirka.toml` of package `old-lib`"
        ]
    );
    let (_, errs) = parse_chosen(Syntax::Legacy, &Chooser::Compiler, f, &broken);
    assert!(
        errs.iter().all(|d| d.help.is_empty()),
        "{:?}",
        messages(&errs)
    );
    assert!(errs.iter().any(|d| {
        d.notes
            .iter()
            .any(|n| n.contains("looks like the v2 syntax"))
    }));
}

/// A file with errors in both syntaxes keeps its errors; the first notes
/// the line that looks like the other syntax.
#[test]
fn wrong_syntax_note_when_neither_parses() {
    let f = FileId(0);
    let broken = V2_FILE.replace("x + x", "x + ");
    let (_, plain) = parse(f, &broken);
    let (_, errs) = parse_with(Syntax::Legacy, f, &broken);
    assert_eq!(errs.len(), plain.len());
    let first = errs
        .iter()
        .min_by_key(|d| d.primary_span().map(|s| s.start))
        .unwrap();
    assert!(
        first
            .notes
            .iter()
            .any(|n| n.contains("looks like the v2 syntax (`module Main;` on line 1)")),
        "{:?}",
        first.notes
    );
    assert!(first.help.iter().any(|h| h.contains("`--syntax=v2`")));
    let broken = LEGACY_FILE.replace("x + x", "x + ");
    let (_, errs) = parse_with(Syntax::V2, f, &broken);
    assert!(
        errs.iter().any(|d| d
            .notes
            .iter()
            .any(|n| n.contains("looks like the legacy syntax (`module Main` on line 1)"))),
        "{:?}",
        messages(&errs)
    );
    // Without such a line, the errors are as `parse_v2` reports them.
    let (_, plain) = parse_v2(f, "fn f() -> Int { 1 +  }\n");
    let (_, errs) = parse_with(Syntax::V2, f, "fn f() -> Int { 1 +  }\n");
    assert_eq!(errs, plain);
}

/// A legacy-shaped module nested more deeply than the v2 syntax allows,
/// read in the v2 syntax, is not tried in the legacy syntax beyond that
/// depth: its parser has no limit of nesting (BUG-0069). Every form that
/// it reads by recursion is bounded, with brackets or without (lambdas,
/// `let`, `if`, `case`, `do`, `rewrite`, sections, function types,
/// patterns, declarations). The module gets the errors of the v2 syntax,
/// without exhausting the stack (critic E1 of FEAT-0306; the test runs
/// on a thread of 2 MiB, which an unbounded trial overflows).
#[test]
fn deep_legacy_module_is_not_tried() {
    let n = 20_000;
    let module = |body: String| format!("module Main\n\nmain : IO ()\nmain = {body}\n");
    let cases = [
        module(format!("printInt {}1{}", "(".repeat(n), ")".repeat(n))),
        module(format!("printInt ({}1)", "\\x => ".repeat(n))),
        module(format!("printInt ({}1)", "let x = 1 in ".repeat(n))),
        module(format!("printInt ({}1)", "if True then 1 else ".repeat(n))),
        module(format!("printInt ({}1)", "case 1 of _ => ".repeat(n))),
        module(format!("{}pure ()", "do ".repeat(n))),
        module(format!("printInt ({}1)", "rewrite x in ".repeat(n))),
        module(format!("printInt {}1{}", "(+ ".repeat(n), ")".repeat(n))),
        format!("module Main\n\nf : {}Int\nf = 1\n", "Int -> ".repeat(n)),
        format!(
            "module Main\n\nf : Int -> Int\nf {}x{} = 1\n",
            "(".repeat(n),
            ")".repeat(n)
        ),
        format!("module Main\n\n{}f : Int\n", "tests where ".repeat(n)),
    ];
    let run = move || {
        for src in &cases {
            let (_, errs) = parse_with(Syntax::V2, FileId(0), src);
            assert!(!errs.is_empty());
            assert!(
                errs.iter().all(|d| d.code.as_deref() != Some("E1011")),
                "{:?}",
                messages(&errs)
            );
        }
    };
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(run)
        .expect("spawn a thread")
        .join()
        .expect("no stack overflow");
    // Within the bound, the legacy syntax is tried.
    let k = parser_v2::MAX_DEPTH as usize - 8;
    for body in [
        format!("printInt {}1{}", "(".repeat(k), ")".repeat(k)),
        format!("printInt ({}1)", "if True then 1 else ".repeat(k)),
    ] {
        let (_, errs) = parse_with(Syntax::V2, FileId(0), &module(body));
        assert_eq!(errs.len(), 1, "{:?}", messages(&errs));
        assert_eq!(errs[0].code.as_deref(), Some("E1011"));
    }
}

/// The legacy parser reads `(x : A)` first as a binder and then again as
/// an annotation, which takes exponential time on nested ones (BUG-0089).
/// The trial of the legacy syntax does work only in proportion to the
/// length of the module (FEAT-0306): a module that needs more keeps the
/// errors of the v2 syntax.
#[test]
fn legacy_trial_does_bounded_work() {
    let mut ty = "Int".to_string();
    for i in 0..60 {
        ty = format!("(x{i} : {ty})");
    }
    let src = format!("module Main\n\nf : Int\nf = {ty}\n");
    let (_, errs) = parse_with(Syntax::V2, FileId(0), &src);
    assert!(!errs.is_empty());
    assert!(
        errs.iter().all(|d| d.code.as_deref() != Some("E1011")),
        "{:?}",
        messages(&errs)
    );
}

/// The budget of the trial is far above what real modules need: every
/// legacy module of the tests that the legacy syntax reads, the trial reads
/// too (the libraries took at most 1.5 steps per token and 14 levels when
/// they were in the legacy syntax). The libraries are in the v2 syntax
/// (FEAT-0307): legacy copies of some of their modules are among the tests
/// (fmt-to-v2/lib), and the tests that stay in the legacy syntax (those with
/// the header `-- syntax: legacy`). Those of fmt-to-v2/fail are deeper than
/// the v2 syntax reads on purpose.
#[test]
fn legacy_trial_reads_the_legacy_tests() {
    fn walk(d: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(d).expect("a directory").flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "cirka") {
                out.push(p);
            }
        }
    }
    let tests = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/cirkalang");
    let mut files = Vec::new();
    for d in [
        "run",
        "contracts",
        "extern",
        "modules",
        "packages",
        "test",
        "verify",
        "fail",
        "parse",
        "fmt-to-v2/lib",
    ] {
        walk(&tests.join(d), &mut files);
    }
    let mut read = 0;
    for f in files {
        let src = std::fs::read_to_string(&f).expect("a test source");
        if parse(FileId(0), &src).1.is_empty() {
            read += 1;
            assert!(
                crate::parses_in(Syntax::Legacy, FileId(0), &src),
                "{}",
                f.display()
            );
        }
    }
    assert!(read > 130, "only {read} legacy modules");
}

// ---- open items 19 and 8 of 12-cirkalang.md §9.1 (FEAT-0307) ----

/// `[implicit a]` has no sort: there is no shorthand, and the help writes
/// the sort, or `_` to infer it, with the word of the binder. A binder
/// passed at run time (`many`, `lin`) takes a value, not a type (E1240):
/// its help writes the type of the value. The binder is read with the sort
/// `_`, so the rest of the module is read on.
#[test]
fn implicit_parameters_write_their_sorts() {
    for (src, help, fixed) in [
        (
            "fn id[implicit a](x : a) -> a { x }",
            "write `implicit a : Type`, or `implicit a : _` to infer the sort",
            "fn id[implicit a : _](x : a) -> a { x }",
        ),
        (
            "impl[erased n, implicit a : Type] Sh (V a n) { fn sh(_) { 1 } }",
            "write `erased n : Type`, or `erased n : _` to infer the sort",
            "impl[erased n : _, implicit a : Type] Sh (V a n) { fn sh(_) { 1 } }",
        ),
        (
            "fn f(g : [many k] -> Int) -> Int { 1 }",
            "write `many k : A` with the type of `k`, or `many k : _` to infer it",
            "fn f(g : [many k : _] -> Int) -> Int { 1 }",
        ),
        (
            "fn f(g : [lin k, implicit a : Type] -> a) -> Int { 1 }",
            "write `lin k : A` with the type of `k`, or `lin k : _` to infer it",
            "fn f(g : [lin k : _, implicit a : Type] -> a) -> Int { 1 }",
        ),
    ] {
        let (m, errs) = parse_v2(FileId(0), src);
        assert_eq!(errs.len(), 1, "{src}: {:?}", messages(&errs));
        assert_eq!(errs[0].code.as_deref(), Some("E1002"));
        assert!(
            errs[0].message.starts_with("expected `:`, found `"),
            "{src}: {}",
            errs[0].message
        );
        assert_eq!(errs[0].help, [help], "{src}");
        assert!(errs[0].suggestions.is_empty());
        assert_eq!(
            print::structure(&m),
            print::structure(&v2_ast(fixed)),
            "{src}"
        );
    }
}

/// `C a => T` in a type (open item 8): the v2 syntax writes constraints
/// in brackets, `[C a] -> T`. The error edits it to that form, which reads
/// to the same AST. `x => e` is a lambda without its `\` (the resolver
/// reports it), and the constraints of a trait stay in brackets after its
/// name.
#[test]
fn constraints_are_written_in_brackets() {
    let (one, more) = ("a constraint before `=>`", "constraints before `=>`");
    for (src, label, help, fixed) in [
        (
            "fn f(g : Show a => a -> String) -> Int { 1 }",
            one,
            "write it in brackets: `[Show a] -> a -> String`",
            "fn f(g : [Show a] -> a -> String) -> Int { 1 }",
        ),
        (
            "fn f(g : (Eq a, Show a) => a -> String) -> Int { 1 }",
            more,
            "write them in brackets: `[Eq a, Show a] -> a -> String`",
            "fn f(g : [Eq a, Show a] -> a -> String) -> Int { 1 }",
        ),
        (
            "fn f(g : (Has (State Int) es) => Eff es Int) -> Int { 1 }",
            one,
            "write it in brackets: `[Has (State Int) es] -> Eff es Int`",
            "fn f(g : [Has (State Int) es] -> Eff es Int) -> Int { 1 }",
        ),
        (
            "fn f(g : M.Eq a => a) -> Int { 1 }",
            one,
            "write it in brackets: `[M.Eq a] -> a`",
            "fn f(g : [M.Eq a] -> a) -> Int { 1 }",
        ),
    ] {
        let (m, errs) = parse_v2(FileId(0), src);
        assert_eq!(errs.len(), 1, "{src}: {:?}", messages(&errs));
        let d = &errs[0];
        assert_eq!(d.code.as_deref(), Some("E1002"));
        assert_eq!(
            d.message,
            "constraints are written in brackets in the v2 syntax"
        );
        assert_eq!(d.labels[0].message, label, "{src}");
        assert_eq!(d.help, [help], "{src}");
        let out = with_edits(src, d);
        assert_eq!(out, fixed);
        // Read as the instance arguments that the edit writes.
        assert_eq!(
            print::structure(&m),
            print::structure(&v2_ast(fixed)),
            "{src}"
        );
    }
    // A long type: the help gives the form.
    let long = format!(
        "fn f(g : Show a => {} -> String) -> Int {{ 1 }}",
        "a".repeat(60)
    );
    let errs = v2_errors(&long);
    assert_eq!(errs[0].help, ["write it in brackets: `[C a] -> T`"]);
    // Not constraints: `x => e` and `(x, y) => e` are lambdas without
    // their `\` (the resolver reports them), and an upper-case name alone
    // is not applied.
    for src in [
        "fn f(xs : List Int) -> List Int { map (x => x + 1) xs }",
        "fn f(xs : List (Int, Int)) -> List Int { map ((a, b) => a + b) xs }",
        "fn f(x : Int) -> Int { k (Nothing => x) }",
    ] {
        assert!(
            v2_errors(src).is_empty(),
            "{src}: {:?}",
            messages(&v2_errors(src))
        );
    }
    // The constraints of a trait, after its name.
    assert!(v2_errors("trait Ord[Eq a](a : Type) { fn compare(a, a) -> Ordering; }").is_empty());
}
