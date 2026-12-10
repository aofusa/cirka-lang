//! Tests of the v2 syntax (FEAT-0304, 12-cirkalang.md §9.1): its lexer.

use crate::lexer::{Kw, Tok, lex, lex_v2};
use cirka_diagnostics::{Diagnostic, FileId};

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
    // One error per run of tabs, with its span.
    let (_, errs) = lex_v2(FileId(0), "f\t\tx\n\ty");
    assert_eq!(errs.len(), 2, "{:?}", messages(&errs));
    for e in &errs {
        assert_eq!(e.code.as_deref(), Some("E1001"));
        assert!(e.message.contains("tabs"), "{}", e.message);
        assert!(e.help.iter().any(|h| h.contains("`\\t`")), "{:?}", e.help);
    }
    let spans: Vec<(u32, u32)> = errs
        .iter()
        .filter_map(|e| e.primary_span().map(|s| (s.start, s.end)))
        .collect();
    assert_eq!(spans, [(1, 3), (5, 6)]);
    // Also in literals and comments.
    let (_, errs) = lex_v2(FileId(0), "x \"a\tb\" -- c\td\n");
    assert_eq!(errs.len(), 2, "{:?}", messages(&errs));
    // In source order with the other lexical errors.
    let (_, errs) = lex_v2(FileId(0), "'ab' \t €");
    let starts: Vec<u32> = errs
        .iter()
        .filter_map(|e| e.primary_span().map(|s| s.start))
        .collect();
    assert_eq!(starts.len(), 3, "{:?}", messages(&errs));
    assert!(starts.windows(2).all(|w| w[0] <= w[1]), "{starts:?}");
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
    // It is read as `many`.
    assert_eq!(t[1].tok, Tok::Kw(Kw::Many));
    // The legacy syntax writes it.
    assert_eq!(toks("(ω x : A)")[1], Tok::Omega);
}

#[test]
fn v2_has_no_block_comments() {
    // `{` always opens a block: `{-1}` is the block of `-1`.
    assert_eq!(
        toks_v2("{- a -}"),
        vec![
            Tok::LBrace,
            Tok::Op(vec![], "-".into()),
            ident("a"),
            Tok::Op(vec![], "-".into()),
            Tok::RBrace,
            Tok::Eof
        ]
    );
    assert_eq!(toks("{- a -} b"), vec![ident("b"), Tok::Eof]);
    // Line comments are the same in both syntaxes.
    assert_eq!(toks_v2("a -- b\nc"), vec![ident("a"), ident("c"), Tok::Eof]);
}
