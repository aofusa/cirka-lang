//! Recursive-descent parser (spec-v0.0.1.md §3).

use crate::ast::*;
use crate::lexer::{Kw, Tok, Token};
use cirka_diagnostics::{Diagnostic, Span};

type R<T> = Result<T, ()>;

pub struct Parser {
    toks: Vec<Token>,
    pos: usize,
    pub errs: Vec<Diagnostic>,
    /// `=` ends the expression (a `let` type annotation) instead of
    /// meaning equality.
    no_eq: bool,
    /// `...` may be a parameter (the type of an extern function,
    /// spec-v0.0.6.md §1.4).
    ellipsis: bool,
    /// The operations of an `effect` are parsed: they have no
    /// precondition (`requires`, E1008).
    in_effect: bool,
    /// The levels of declarations, expressions and patterns open.
    depth: u32,
    /// The work done so far: the tokens taken and the levels entered
    /// (counting the tokens and levels that a try takes again).
    steps: u64,
    /// The most of both that the parse may use.
    budget: Budget,
    /// Where the stack budget of the compiler was used up
    /// (`cirka_diagnostics::stack`, BUG-0069): the parse stopped there.
    too_deep: Option<Span>,
}

/// The most that a parse may use (FEAT-0306): how deeply declarations,
/// expressions and patterns nest, and how much work it does (the tokens
/// taken and the levels entered, again when a try is undone). A parse
/// that would go further stops. The legacy syntax itself has no limits
/// ([`Budget::NONE`]): its parser nests as deeply as the program
/// (BUG-0069), and it reads some forms again after a failed try, which
/// takes exponential time on nested ones (BUG-0089). The trial of a
/// module in the legacy syntax that the v2 syntax does not read (E1011,
/// ADR-163) is bounded, so that such a module cannot exhaust the stack or
/// take that time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    pub depth: u32,
    pub steps: u64,
}

impl Budget {
    /// No limits: the legacy syntax.
    pub const NONE: Budget = Budget {
        depth: u32::MAX,
        steps: u64::MAX,
    };

    /// Nothing left: the budget of a parse that went beyond it, after
    /// which every level fails at once (the parse ends soon).
    const SPENT: Budget = Budget { depth: 0, steps: 0 };
}

impl Parser {
    fn new(toks: Vec<Token>, budget: Budget) -> Parser {
        Parser {
            toks,
            pos: 0,
            errs: Vec::new(),
            no_eq: false,
            ellipsis: false,
            in_effect: false,
            depth: 0,
            steps: 0,
            budget,
            too_deep: None,
        }
    }

    /// The diagnostics of a parse with no [`Budget`]: one E1010 where the
    /// stack budget was used up, if it was, without the errors that the
    /// abandoned parse caused while it unwound (BUG-0069).
    fn finish(self) -> Vec<Diagnostic> {
        let mut errs = self.errs;
        if let Some(sp) = self.too_deep {
            errs.retain(|d| d.primary_span().is_some_and(|s| s.start < sp.start));
            errs.push(crate::nested_too_deeply(sp));
        }
        errs
    }
}

/// Parses a module from layout-processed tokens.
pub fn parse_module(toks: Vec<Token>) -> (Module, Vec<Diagnostic>) {
    let mut p = Parser::new(toks, Budget::NONE);
    let m = p.module();
    (m, p.finish())
}

/// [`parse_module`] within `budget`; `None` for a module that needs more.
pub fn parse_module_within(toks: Vec<Token>, budget: Budget) -> Option<(Module, Vec<Diagnostic>)> {
    let mut p = Parser::new(toks, budget);
    let m = p.module();
    (p.budget != Budget::SPENT).then_some((m, p.errs))
}

/// Parses a single expression (tests and the REPL-like helpers).
pub fn parse_expr_tokens(toks: Vec<Token>) -> (Option<Expr>, Vec<Diagnostic>) {
    let mut p = Parser::new(toks, Budget::NONE);
    while p.at(&Tok::VSemi) {
        p.bump();
    }
    let e = p.expr().ok();
    (e, p.finish())
}

/// The constraints written before `=>`.
pub(crate) fn context_items(e: Expr) -> Vec<Expr> {
    match e.kind {
        ExprKind::Tuple(items) => items,
        ExprKind::Unit => Vec::new(),
        _ => vec![e],
    }
}

// ---- checks shared with the v2 parser (crate::parser_v2) ----

/// The calling convention named by the string after `extern`.
pub(crate) fn extern_abi(errs: &mut Vec<Diagnostic>, abi: &str, abi_span: Span) -> Abi {
    match abi {
        "C" => Abi::C,
        "cirka" => Abi::Cirka,
        _ => {
            errs.push(
                Diagnostic::error(format!("unknown calling convention `{abi}`"))
                    .with_code("E1007")
                    .with_label(abi_span, "expected \"C\" or \"cirka\""),
            );
            Abi::C
        }
    }
}

/// A library of `link "name"`, linked as `-l<name>` (spec-v0.0.6.md §1.6).
pub(crate) fn check_link(errs: &mut Vec<Diagnostic>, l: &str, sp: Span) {
    let ok = !l.is_empty()
        && l.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.+-".contains(c));
    if !ok {
        errs.push(
            Diagnostic::error(format!("`{l}` is not the name of a library"))
                .with_code("E1007")
                .with_label(sp, "linked as `-l<name>`"),
        );
    }
}

/// Removes the parameter `...` from the type of a function and counts
/// the parameters before it.
pub(crate) fn strip_ellipsis(
    errs: &mut Vec<Diagnostic>,
    ty: Expr,
) -> (Expr, Option<(usize, Span)>) {
    fn is_dots(e: &Expr) -> bool {
        matches!(&e.kind, ExprKind::Var(q) if q.module.is_empty() && q.name == "...")
    }
    let mut params = Vec::new();
    let mut t = ty;
    let mut found: Option<(usize, Span)> = None;
    let mut fixed = 0;
    while let ExprKind::Pi {
        mult,
        implicit,
        names,
        dom,
        cod,
    } = t.kind
    {
        if is_dots(&dom) {
            if found.is_some() {
                errs.push(
                    Diagnostic::error("a function has one `...`")
                        .with_code("E1273")
                        .with_label(dom.span, "second `...`"),
                );
            } else {
                found = Some((fixed, dom.span));
            }
        } else {
            if !implicit && found.is_none() {
                fixed += names.len().max(1);
            }
            params.push((mult, implicit, names, *dom, t.span));
        }
        t = *cod;
    }
    let ty = params
        .into_iter()
        .rev()
        .fold(t, |cod, (mult, implicit, names, dom, span)| Expr {
            kind: ExprKind::Pi {
                mult,
                implicit,
                names,
                dom: Box::new(dom),
                cod: Box::new(cod),
            },
            span,
        });
    (ty, found)
}

/// The contents of an `effect` block (spec-v0.0.7.md §2.2): signatures of
/// distinct operations whose arguments are plain values. `plain` tells how
/// to write such a type.
pub(crate) fn check_effect_ops(errs: &mut Vec<Diagnostic>, ops: &[Decl], plain: &str) {
    let mut seen: Vec<String> = Vec::new();
    for d in ops {
        let DeclKind::Sig {
            names,
            ty,
            totality: None,
            trusted: None,
        } = &d.kind
        else {
            errs.push(
                Diagnostic::error("an effect may contain only the signatures of its operations")
                    .with_code("E1122")
                    .with_label(d.span, "not allowed in an `effect` block"),
            );
            continue;
        };
        if d.private {
            errs.push(
                Diagnostic::error("an operation is as visible as its effect")
                    .with_code("E1122")
                    .with_label(d.span, "make the whole `effect` private instead"),
            );
        }
        for (n, sp) in names {
            if seen.contains(n) {
                errs.push(
                    Diagnostic::error(format!("the operation `{n}` is declared twice"))
                        .with_code("E1122")
                        .with_label(*sp, "already an operation of this effect"),
                );
            }
            seen.push(n.clone());
        }
        let mut t = ty;
        while let ExprKind::Pi {
            mult,
            implicit,
            names,
            dom,
            cod,
        } = &t.kind
        {
            if mult.is_some() || *implicit || !names.is_empty() {
                errs.push(
                    Diagnostic::error("the arguments of an operation are plain values")
                        .with_code("E1122")
                        .with_label(dom.span, plain),
                );
                break;
            }
            t = cod;
        }
    }
}

/// The contents of a `trait` block: method signatures and default
/// definitions.
pub(crate) fn check_trait_items(errs: &mut Vec<Diagnostic>, items: &[Decl]) {
    for d in items {
        if !matches!(d.kind, DeclKind::Sig { .. } | DeclKind::Clause { .. }) || d.private {
            errs.push(
                Diagnostic::error(
                    "a trait may contain only method signatures and default definitions",
                )
                .with_code("E1006")
                .with_label(d.span, "not allowed in a `trait` block"),
            );
        }
        if let DeclKind::Sig {
            trusted: Some(sp), ..
        } = d.kind
        {
            errs.push(
                Diagnostic::error("a trait method cannot be `trusted`")
                    .with_code("E1006")
                    .with_label(sp, "not allowed in a `trait` block"),
            );
        }
    }
}

/// The contents of an `impl` block: method definitions. `help` tells how
/// to write one.
pub(crate) fn check_impl_items(errs: &mut Vec<Diagnostic>, items: &[Decl], help: Option<&str>) {
    for d in items {
        if !matches!(d.kind, DeclKind::Clause { .. }) || d.private {
            let mut e = Diagnostic::error("an `impl` may contain only method definitions")
                .with_code("E1006")
                .with_label(d.span, "not allowed in an `impl` block");
            if let Some(h) = help {
                e = e.with_help(h);
            }
            errs.push(e);
        }
    }
}

/// `tests` blocks are not nested.
pub(crate) fn check_tests_block(errs: &mut Vec<Diagnostic>, ds: &[Decl]) {
    for d in ds {
        if let DeclKind::Tests(_) = d.kind {
            errs.push(
                Diagnostic::error("`tests` blocks cannot be nested")
                    .with_code("E1003")
                    .with_label(d.span, "move this block to the top level"),
            );
        }
    }
}

/// A malformed contract (spec-v0.0.4.md §4).
pub(crate) fn contract_error(errs: &mut Vec<Diagnostic>, sp: Span, msg: &str) {
    errs.push(
        Diagnostic::error(msg.to_string())
            .with_code("E1008")
            .with_label(sp, "see spec-v0.0.4.md §4"),
    );
}

impl Parser {
    // ---- token helpers ----

    fn peek(&self) -> &Tok {
        &self.toks[self.pos.min(self.toks.len() - 1)].tok
    }

    fn peek_at(&self, k: usize) -> &Tok {
        &self.toks[(self.pos + k).min(self.toks.len() - 1)].tok
    }

    fn span(&self) -> Span {
        self.toks[self.pos.min(self.toks.len() - 1)].span
    }

    fn prev_end(&self) -> Span {
        if self.pos == 0 {
            return self.span();
        }
        // Skip virtual tokens backwards (they have empty spans).
        let mut i = self.pos - 1;
        while i > 0 && matches!(self.toks[i].tok, Tok::VLBrace | Tok::VSemi | Tok::VRBrace) {
            i -= 1;
        }
        self.toks[i].span
    }

    fn bump(&mut self) -> Token {
        let t = self.toks[self.pos.min(self.toks.len() - 1)].clone();
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        self.steps = self.steps.saturating_add(1);
        t
    }

    /// Counts a level of nesting, which fails beyond the budget (and from
    /// then on at once). Without an error: such a parse has no result
    /// ([`parse_module_within`]). The stack budget of the compiler
    /// (`cirka_diagnostics::stack`) ends the parse the same way; without a
    /// [`Budget`], that is reported once (E1010, [`Parser::finish`]),
    /// instead of exhausting the stack (BUG-0069).
    fn enter(&mut self) -> R<()> {
        self.steps = self.steps.saturating_add(1);
        if self.too_deep.is_none() && cirka_diagnostics::stack::exhausted() {
            self.too_deep = Some(self.span());
            self.budget = Budget::SPENT;
        }
        if self.depth >= self.budget.depth || self.steps > self.budget.steps {
            self.budget = Budget::SPENT;
            return Err(());
        }
        self.depth += 1;
        Ok(())
    }

    fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    /// `f` as a level of nesting ([`Self::enter`]).
    fn nested<T>(&mut self, f: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        self.enter()?;
        let r = f(self);
        self.leave();
        r
    }

    fn at(&self, t: &Tok) -> bool {
        self.peek() == t
    }

    fn at_kw(&self, k: Kw) -> bool {
        *self.peek() == Tok::Kw(k)
    }

    fn eat(&mut self, t: &Tok) -> bool {
        if self.at(t) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn error_here(&mut self, what: &str) {
        let found = self.peek().describe();
        let sp = self.span();
        self.errs.push(
            Diagnostic::error(format!("expected {what}, found {found}"))
                .with_code("E1002")
                .with_label(sp, format!("expected {what}")),
        );
    }

    fn expect(&mut self, t: &Tok, what: &str) -> R<Span> {
        if self.at(t) {
            Ok(self.bump().span)
        } else {
            self.error_here(what);
            Err(())
        }
    }

    fn from(&self, start: Span) -> Span {
        start.to(self.prev_end())
    }

    // ---- blocks ----

    fn block_open(&mut self) -> R<bool> {
        match self.peek() {
            Tok::VLBrace => {
                self.bump();
                Ok(true)
            }
            Tok::LBrace => {
                self.bump();
                Ok(false)
            }
            _ => {
                self.error_here("a block");
                Err(())
            }
        }
    }

    /// Parses `{ item ; item ; ... }` (virtual or explicit), recovering
    /// from errors at item boundaries.
    fn block<T>(&mut self, mut item: impl FnMut(&mut Self) -> R<T>) -> R<Vec<T>> {
        let virt = self.block_open()?;
        let (sep, close) = if virt {
            (Tok::VSemi, Tok::VRBrace)
        } else {
            (Tok::Semi, Tok::RBrace)
        };
        let mut out = Vec::new();
        loop {
            while self.eat(&sep) {}
            if self.eat(&close) {
                return Ok(out);
            }
            if self.at(&Tok::Eof) {
                if !virt {
                    self.error_here("`}`");
                }
                return Ok(out);
            }
            let start = self.pos;
            match item(self) {
                Ok(x) => {
                    out.push(x);
                    if !self.at(&sep) && !self.at(&close) {
                        if virt && self.at_layout_closer() {
                            // e.g. `)` closing an implicit block on the same line:
                            // the layout pass already inserted the brace.
                        }
                        self.error_here(if virt { "end of line" } else { "`;` or `}`" });
                        self.recover(&sep, &close);
                    }
                }
                Err(()) => {
                    self.recover(&sep, &close);
                    if self.pos == start {
                        self.bump();
                    }
                }
            }
        }
    }

    fn at_layout_closer(&self) -> bool {
        matches!(self.peek(), Tok::RParen | Tok::RBracket | Tok::Comma)
    }

    /// Skips to the next separator or closer of the current block.
    fn recover(&mut self, sep: &Tok, close: &Tok) {
        let mut depth = 0i32;
        loop {
            let t = self.peek().clone();
            match t {
                Tok::Eof => return,
                Tok::VLBrace | Tok::LBrace => depth += 1,
                Tok::VRBrace | Tok::RBrace => {
                    if depth == 0 {
                        if &t == close {
                            return;
                        }
                    } else {
                        depth -= 1;
                    }
                }
                _ if depth == 0 && &t == sep => return,
                _ => {}
            }
            self.bump();
        }
    }

    // ---- module ----

    fn module(&mut self) -> Module {
        let mut m = Module {
            name: None,
            imports: Vec::new(),
            decls: Vec::new(),
        };
        // The top level is an implicit block without an opening brace.
        loop {
            while self.eat(&Tok::VSemi) {}
            if self.at(&Tok::VRBrace) || self.at(&Tok::Eof) {
                break;
            }
            let start = self.pos;
            let r = self.top_item(&mut m);
            let ok =
                r.is_ok() && (self.at(&Tok::VSemi) || self.at(&Tok::VRBrace) || self.at(&Tok::Eof));
            if r.is_ok() && !ok {
                self.error_here("end of the declaration");
            }
            if !ok {
                self.recover(&Tok::VSemi, &Tok::VRBrace);
                if self.pos == start {
                    self.bump();
                }
            }
        }
        while !self.at(&Tok::Eof) {
            if !matches!(self.peek(), Tok::VRBrace | Tok::VSemi) {
                self.error_here("a declaration at column 1");
                break;
            }
            self.bump();
        }
        m
    }

    fn top_item(&mut self, m: &mut Module) -> R<()> {
        let start = self.span();
        match self.peek() {
            Tok::Kw(Kw::Module) => {
                self.bump();
                let path = self.modname()?;
                if m.name.is_some() || !m.decls.is_empty() || !m.imports.is_empty() {
                    self.errs.push(
                        Diagnostic::error("`module` must be the first declaration")
                            .with_code("E1003")
                            .with_label(self.from(start), "move this to the top of the file"),
                    );
                }
                m.name = Some((path, self.from(start)));
                Ok(())
            }
            Tok::Kw(Kw::Import) => {
                self.bump();
                let path = self.modname()?;
                // `as` is a keyword only here.
                let alias = if matches!(self.peek(), Tok::LIdent(q, n) if q.is_empty() && n == "as")
                {
                    self.bump();
                    let s = self.span();
                    let a = self.modname()?;
                    Some((a, self.from(s)))
                } else {
                    None
                };
                let names = if self.at(&Tok::LParen) {
                    Some(self.import_names()?)
                } else {
                    None
                };
                if !m.decls.is_empty() {
                    self.errs.push(
                        Diagnostic::error("`import` must come before the declarations")
                            .with_code("E1003")
                            .with_label(self.from(start), "move this import up"),
                    );
                }
                m.imports.push(Import {
                    path,
                    alias,
                    names,
                    span: self.from(start),
                });
                Ok(())
            }
            _ => {
                let d = self.decl()?;
                m.decls.push(d);
                Ok(())
            }
        }
    }

    /// `(x, T, (+))`: the names of an import list.
    fn import_names(&mut self) -> R<Vec<(String, Span)>> {
        self.expect(&Tok::LParen, "`(`")?;
        let mut names = Vec::new();
        if self.at(&Tok::RParen) {
            self.bump();
            return Ok(names);
        }
        loop {
            let s = self.span();
            match self.peek().clone() {
                Tok::LIdent(q, n) | Tok::UIdent(q, n) if q.is_empty() => {
                    self.bump();
                    names.push((n, self.from(s)));
                }
                Tok::LParen => {
                    self.bump();
                    match self.peek().clone() {
                        Tok::Op(q, o) if q.is_empty() => {
                            self.bump();
                            self.expect(&Tok::RParen, "`)`")?;
                            names.push((o, self.from(s)));
                        }
                        _ => {
                            self.error_here("an operator");
                            return Err(());
                        }
                    }
                }
                _ => {
                    self.error_here("a name to import");
                    return Err(());
                }
            }
            if self.at(&Tok::Comma) {
                self.bump();
            } else {
                break;
            }
        }
        self.expect(&Tok::RParen, "`)` or `,`")?;
        Ok(names)
    }

    fn modname(&mut self) -> R<Vec<String>> {
        match self.peek().clone() {
            Tok::UIdent(mut path, last) => {
                self.bump();
                path.push(last);
                Ok(path)
            }
            _ => {
                self.error_here("a module name");
                Err(())
            }
        }
    }

    fn decl(&mut self) -> R<Decl> {
        self.nested(Self::decl_inner)
    }

    fn decl_inner(&mut self) -> R<Decl> {
        let start = self.span();
        let mut private = self.eat(&Tok::Kw(Kw::Private));
        let kind = match self.peek().clone() {
            Tok::Kw(Kw::Data) => DeclKind::Data(self.data()?),
            Tok::Kw(k @ (Kw::Infix | Kw::Infixl | Kw::Infixr)) => {
                self.bump();
                let assoc = match k {
                    Kw::Infixl => Assoc::Left,
                    Kw::Infixr => Assoc::Right,
                    _ => Assoc::None,
                };
                let prec = match self.peek().clone() {
                    Tok::Int(n) if n <= 9 => {
                        self.bump();
                        n as u8
                    }
                    _ => {
                        self.error_here("a precedence between 0 and 9");
                        return Err(());
                    }
                };
                let mut ops = Vec::new();
                loop {
                    let sp = self.span();
                    match self.peek().clone() {
                        Tok::Op(path, name) if path.is_empty() => {
                            self.bump();
                            ops.push((name, sp));
                        }
                        Tok::Backtick => {
                            self.bump();
                            let name = match self.peek().clone() {
                                Tok::LIdent(p, n) | Tok::UIdent(p, n) if p.is_empty() => {
                                    self.bump();
                                    n
                                }
                                _ => {
                                    self.error_here("a name");
                                    return Err(());
                                }
                            };
                            self.expect(&Tok::Backtick, "`` ` ``")?;
                            ops.push((name, self.from(sp)));
                        }
                        _ => {
                            self.error_here("an operator");
                            return Err(());
                        }
                    }
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                DeclKind::Fixity { assoc, prec, ops }
            }
            Tok::Kw(Kw::Prim) => {
                self.bump();
                // Primitive types have upper-case names (`prim Int : Type`).
                let (name, name_span) = match self.peek().clone() {
                    Tok::UIdent(p, n) if p.is_empty() => (n, self.bump().span),
                    _ => self.def_name()?,
                };
                self.expect(&Tok::Colon, "`:`")?;
                let ty = self.expr()?;
                DeclKind::Prim {
                    name,
                    name_span,
                    ty,
                }
            }
            Tok::Kw(Kw::Trait) => DeclKind::Trait(self.trait_decl()?),
            Tok::Kw(Kw::Impl) => {
                if private {
                    let sp = self.span();
                    self.errs.push(
                        Diagnostic::error("`impl` cannot be private")
                            .with_code("E1006")
                            .with_label(sp, "instances are visible wherever their trait is"),
                    );
                }
                DeclKind::Impl(self.impl_decl()?)
            }
            Tok::Kw(Kw::Total | Kw::Partial | Kw::Covering | Kw::Trusted) => {
                // `total` and `trusted` (on their own lines or before the
                // signature, in either order) apply to the signature that
                // follows (spec-v0.0.4.md §1, spec-v0.0.5.md §4.2).
                let mut totality = None;
                let mut trusted = None;
                let mut last = (Kw::Total, self.span());
                while let Tok::Kw(k @ (Kw::Total | Kw::Partial | Kw::Covering | Kw::Trusted)) =
                    self.peek().clone()
                {
                    let sp = self.bump().span;
                    let twice = match k {
                        Kw::Trusted => trusted.replace(sp).is_some(),
                        _ => {
                            let t = match k {
                                Kw::Total => Totality::Total,
                                Kw::Partial => Totality::Partial,
                                _ => Totality::Covering,
                            };
                            totality.replace((t, sp)).is_some()
                        }
                    };
                    if twice {
                        self.errs.push(
                            Diagnostic::error(format!("`{}` repeats a modifier", k.name()))
                                .with_code("E1005")
                                .with_label(
                                    sp,
                                    "a signature has one totality and is trusted at most once",
                                ),
                        );
                    }
                    last = (k, sp);
                    while matches!(self.peek(), Tok::VSemi | Tok::Semi) {
                        self.bump();
                    }
                    private |= self.eat(&Tok::Kw(Kw::Private));
                }
                if !self.is_sig_start() {
                    self.errs.push(
                        Diagnostic::error(format!(
                            "`{}` must be followed by a type signature",
                            last.0.name()
                        ))
                        .with_code("E1005")
                        .with_label(last.1, "write `name : type` after it"),
                    );
                    return Err(());
                }
                let mut names = vec![self.def_name()?];
                while self.eat(&Tok::Comma) {
                    names.push(self.def_name()?);
                }
                self.expect(&Tok::Colon, "`:`")?;
                let ty = self.expr()?;
                let ty = self.contracts(ty)?;
                DeclKind::Sig {
                    names,
                    ty,
                    totality,
                    trusted,
                }
            }
            Tok::Kw(k @ Kw::Mutual) => {
                let sp = self.span();
                self.errs.push(
                    Diagnostic::error(format!(
                        "`{}` is not supported in CirkaLang v{}",
                        k.name(),
                        env!("CARGO_PKG_VERSION")
                    ))
                    .with_code("E1004")
                    .with_label(sp, "reserved for a later version"),
                );
                return Err(());
            }
            Tok::LIdent(path, w)
                if path.is_empty() && w == "test" && matches!(self.peek_at(1), Tok::Str(_)) =>
            {
                self.bump();
                let name_span = self.span();
                let Tok::Str(name) = self.bump().tok else {
                    unreachable!()
                };
                // The capabilities it receives (spec-v0.0.7.md §1.2); what
                // is not a capability is reported when tests are expanded.
                let mut params = Vec::new();
                while matches!(self.peek(), Tok::LParen | Tok::Underscore)
                    || matches!(self.peek(), Tok::LIdent(p, _) if p.is_empty())
                {
                    params.push(self.lam_binder()?);
                }
                self.expect(&Tok::Equals, "`=`")?;
                let body = self.expr()?;
                DeclKind::Test {
                    name,
                    name_span,
                    params,
                    body,
                }
            }
            Tok::LIdent(path, w)
                if path.is_empty() && w == "extern" && matches!(self.peek_at(1), Tok::Str(_)) =>
            {
                DeclKind::Extern(self.extern_block()?)
            }
            Tok::LIdent(path, w) if path.is_empty() && w == "effect" && self.at_effect() => {
                DeclKind::Effect(self.effect_decl()?)
            }
            Tok::LIdent(path, w)
                if path.is_empty()
                    && w == "tests"
                    && matches!(self.peek_at(1), Tok::Kw(Kw::Where)) =>
            {
                self.bump();
                self.bump();
                let ds = self.block(|p| p.decl())?;
                check_tests_block(&mut self.errs, &ds);
                DeclKind::Tests(ds)
            }
            _ => {
                if self.is_sig_start() {
                    let mut names = vec![self.def_name()?];
                    while self.eat(&Tok::Comma) {
                        names.push(self.def_name()?);
                    }
                    self.expect(&Tok::Colon, "`:`")?;
                    let ty = self.expr()?;
                    let ty = self.contracts(ty)?;
                    DeclKind::Sig {
                        names,
                        ty,
                        totality: None,
                        trusted: None,
                    }
                } else {
                    self.clause()?
                }
            }
        };
        Ok(Decl {
            private,
            origin: Origin::Source,
            kind,
            span: self.from(start),
        })
    }

    /// `extern "C" [link "lib" ..] where { name : type; .. }` (after `extern`).
    fn extern_block(&mut self) -> R<ExternBlock> {
        self.bump();
        let abi_span = self.span();
        let Tok::Str(abi) = self.bump().tok else {
            unreachable!()
        };
        let abi = extern_abi(&mut self.errs, &abi, abi_span);
        let mut links = Vec::new();
        while let Tok::LIdent(p, w) = self.peek().clone()
            && p.is_empty()
            && w == "link"
        {
            self.bump();
            let sp = self.span();
            let Tok::Str(l) = self.peek().clone() else {
                self.error_here("a library name");
                return Err(());
            };
            self.bump();
            check_link(&mut self.errs, &l, sp);
            links.push((l, sp));
        }
        self.expect(&Tok::Kw(Kw::Where), "`where`")?;
        let mut sigs = Vec::new();
        let mut items = Vec::new();
        for it in self.block(|p| p.extern_item())? {
            match it {
                Ok(sig) => sigs.push(sig),
                Err(item) => items.push(item),
            }
        }
        Ok(ExternBlock {
            abi,
            abi_span,
            links,
            sigs,
            items,
        })
    }

    /// A declaration of an extern block: a function `["sym"] name : type`
    /// or one of the declarations of spec-v0.0.6.md §1.1, which start with
    /// a word that is a keyword only here.
    fn extern_item(&mut self) -> R<Result<ExternSig, ExternItem>> {
        let start = self.span();
        let word = match self.peek() {
            Tok::LIdent(p, w) if p.is_empty() => Some(w.clone()),
            _ => None,
        };
        // A function may have one of these names: it is followed by `:`.
        let decl = matches!(self.peek_at(1), Tok::UIdent(..) | Tok::LIdent(..));
        match word.as_deref() {
            Some("type" | "const" | "enum" | "struct" | "union") if decl => {
                self.bump();
                let w = word.unwrap();
                let item = self.extern_decl(&w, false, start)?;
                return Ok(Err(item));
            }
            Some("packed") if matches!(self.peek_at(1), Tok::LIdent(p, w) if p.is_empty() && w == "struct") =>
            {
                self.bump();
                self.bump();
                let item = self.extern_decl("struct", true, start)?;
                return Ok(Err(item));
            }
            _ => {}
        }
        let symbol = match self.peek().clone() {
            Tok::Str(s) => Some((s, self.bump().span)),
            _ => None,
        };
        let (name, name_span) = match self.peek().clone() {
            Tok::LIdent(path, n) if path.is_empty() => (n, self.bump().span),
            _ => {
                self.error_here("the name of a function");
                return Err(());
            }
        };
        self.expect(&Tok::Colon, "`:`")?;
        let saved = std::mem::replace(&mut self.ellipsis, true);
        let ty = self.expr();
        self.ellipsis = saved;
        let (ty, variadic) = self.strip_ellipsis(ty?);
        Ok(Ok(ExternSig {
            name,
            name_span,
            symbol,
            ty,
            variadic,
        }))
    }

    /// Removes the parameter `...` from the type of a function and counts
    /// the parameters before it.
    fn strip_ellipsis(&mut self, ty: Expr) -> (Expr, Option<(usize, Span)>) {
        strip_ellipsis(&mut self.errs, ty)
    }

    /// The declaration after its first word (`type`, `const`, `enum`,
    /// `struct`, `union`).
    fn extern_decl(&mut self, word: &str, packed: bool, start: Span) -> R<ExternItem> {
        let (name, name_span) = match self.peek().clone() {
            Tok::UIdent(p, n) if p.is_empty() => (n, self.bump().span),
            _ => {
                self.error_here("a name starting with an upper-case letter");
                return Err(());
            }
        };
        let kind = match word {
            "type" => {
                if self.eat(&Tok::Equals) {
                    ExternItemKind::Alias(self.expr()?)
                } else {
                    ExternItemKind::Opaque
                }
            }
            "const" => {
                self.expect(&Tok::Colon, "`:`")?;
                let saved = std::mem::replace(&mut self.no_eq, true);
                let ty = self.expr();
                self.no_eq = saved;
                let ty = ty?;
                self.expect(&Tok::Equals, "`=`")?;
                let value = self.extern_literal(true)?;
                ExternItemKind::Const { ty, value }
            }
            "enum" => {
                self.expect(&Tok::Colon, "`:`")?;
                let saved = std::mem::replace(&mut self.no_eq, true);
                let repr = self.opseq();
                self.no_eq = saved;
                let repr = repr?;
                self.expect(&Tok::Kw(Kw::Where), "`where`")?;
                let consts = self.block(|p| {
                    let (name, span) = match p.peek().clone() {
                        Tok::UIdent(q, n) if q.is_empty() => (n, p.bump().span),
                        _ => {
                            p.error_here("the name of a constant");
                            return Err(());
                        }
                    };
                    p.expect(&Tok::Equals, "`=`")?;
                    let value = p.extern_literal(false)?;
                    Ok(ExternConst { name, span, value })
                })?;
                ExternItemKind::Enum { repr, consts }
            }
            _ => {
                self.expect(&Tok::Kw(Kw::Where), "`where`")?;
                let fields = self.block(|p| {
                    let (name, span) = match p.peek().clone() {
                        Tok::LIdent(q, n) if q.is_empty() => (n, p.bump().span),
                        _ => {
                            p.error_here("the name of a field");
                            return Err(());
                        }
                    };
                    p.expect(&Tok::Colon, "`:`")?;
                    let ty = p.expr()?;
                    Ok(ExternField { name, span, ty })
                })?;
                ExternItemKind::Record {
                    union: word == "union",
                    packed,
                    fields,
                }
            }
        };
        Ok(ExternItem {
            name,
            name_span,
            span: self.from(start),
            kind,
        })
    }

    /// An integer literal (or, for constants, a floating point number or a
    /// string), possibly negated.
    fn extern_literal(&mut self, any: bool) -> R<Expr> {
        let start = self.span();
        let neg = match self.peek() {
            Tok::Op(p, n) if p.is_empty() && n == "-" => Some(self.bump().span),
            _ => None,
        };
        let sp = self.span();
        let lit = match self.peek().clone() {
            Tok::Int(n) => Lit::Int(n),
            Tok::Float(x) if any => Lit::Float(x),
            Tok::Str(s) if any && neg.is_none() => Lit::Str(s),
            _ => {
                self.error_here(if any { "a literal" } else { "an integer" });
                return Err(());
            }
        };
        self.bump();
        let e = Expr {
            kind: ExprKind::Lit(lit),
            span: sp,
        };
        Ok(match neg {
            None => e,
            Some(_) => Expr {
                kind: ExprKind::OpSeq {
                    neg,
                    operands: vec![e],
                    ops: Vec::new(),
                },
                span: self.from(start),
            },
        })
    }

    /// `name :` or `name ,` or `(op) :`.
    fn is_sig_start(&self) -> bool {
        match (self.peek(), self.peek_at(1)) {
            (Tok::LIdent(p, _), Tok::Colon | Tok::Comma) => p.is_empty(),
            (Tok::LParen, Tok::Op(..)) => {
                matches!(self.peek_at(2), Tok::RParen)
                    && matches!(self.peek_at(3), Tok::Colon | Tok::Comma)
            }
            _ => false,
        }
    }

    /// A defined name: `x` or `(op)`.
    fn def_name(&mut self) -> R<(String, Span)> {
        let sp = self.span();
        match self.peek().clone() {
            Tok::LIdent(p, n) if p.is_empty() => {
                self.bump();
                Ok((n, sp))
            }
            Tok::LParen => {
                self.bump();
                let n = match self.peek().clone() {
                    Tok::Op(p, n) if p.is_empty() => {
                        self.bump();
                        n
                    }
                    _ => {
                        self.error_here("an operator");
                        return Err(());
                    }
                };
                self.expect(&Tok::RParen, "`)`")?;
                Ok((n, self.from(sp)))
            }
            _ => {
                self.error_here("a name");
                Err(())
            }
        }
    }

    fn clause(&mut self) -> R<DeclKind> {
        // lhs ::= item { item } with items being apats or operators.
        let mut pats: Vec<Pat> = Vec::new();
        let mut ops: Vec<(usize, OpRef)> = Vec::new();
        let start = self.span();
        loop {
            match self.peek().clone() {
                Tok::Equals => break,
                Tok::Op(path, name)
                    if path.is_empty()
                        && !(name == "-" && matches!(self.peek_at(1), Tok::Int(_))) =>
                {
                    let sp = self.bump().span;
                    ops.push((
                        pats.len(),
                        OpRef {
                            name: QName::simple(name),
                            span: sp,
                            backtick: false,
                        },
                    ));
                }
                Tok::Backtick => {
                    let o = self.backtick_op()?;
                    ops.push((pats.len(), o));
                }
                _ => {
                    if pats.is_empty()
                        && ops.is_empty()
                        && matches!(self.peek(), Tok::LParen)
                        && matches!(self.peek_at(1), Tok::Op(..))
                        && matches!(self.peek_at(2), Tok::RParen)
                    {
                        // `(op) x y = ...`
                        let (n, sp) = self.def_name()?;
                        pats.push(Pat {
                            kind: PatKind::Var(n),
                            span: sp,
                        });
                        continue;
                    }
                    if !self.starts_apat() {
                        self.error_here("a pattern or `=`");
                        return Err(());
                    }
                    pats.push(self.apat()?);
                }
            }
        }
        let lhs_span = self.from(start);
        self.expect(&Tok::Equals, "`=`")?;
        let rhs = self.expr()?;
        let measure = if self.eat(&Tok::Kw(Kw::Decreasing)) {
            Some(self.expr()?)
        } else {
            None
        };
        let var_ops: Vec<&(usize, OpRef)> = ops.iter().filter(|(_, o)| !o.name.is_con()).collect();
        match var_ops.as_slice() {
            [] => {
                if !ops.is_empty() {
                    self.errs.push(
                        Diagnostic::error("a definition must start with the name being defined")
                            .with_code("E1005")
                            .with_label(lhs_span, "put constructor patterns in parentheses"),
                    );
                    return Err(());
                }
                let mut it = pats.into_iter();
                match it.next() {
                    Some(Pat {
                        kind: PatKind::Var(name),
                        span,
                    }) => Ok(DeclKind::Clause {
                        name,
                        name_span: span,
                        pats: it.collect(),
                        rhs,
                        measure,
                    }),
                    _ => {
                        self.errs.push(
                            Diagnostic::error(
                                "a definition must start with the name being defined",
                            )
                            .with_code("E1005")
                            .with_label(lhs_span, "expected `name patterns = expression`"),
                        );
                        Err(())
                    }
                }
            }
            [(i, op)] => {
                let i = *i;
                let op = op.clone();
                let mk = |pats: Vec<Pat>, ops: Vec<OpRef>| -> Option<Pat> {
                    match (pats.len(), ops.len()) {
                        (1, 0) => pats.into_iter().next(),
                        (n, m) if n == m + 1 && n > 1 => {
                            let sp = pats[0].span.to(pats[n - 1].span);
                            Some(Pat {
                                kind: PatKind::OpSeq(pats, ops),
                                span: sp,
                            })
                        }
                        _ => None,
                    }
                };
                let (lp, rp): (Vec<Pat>, Vec<Pat>) = {
                    let mut l = pats;
                    let r = l.split_off(i);
                    (l, r)
                };
                let lo: Vec<OpRef> = ops
                    .iter()
                    .filter(|(j, o)| *j < i && o.name.is_con())
                    .map(|x| x.1.clone())
                    .collect();
                let ro: Vec<OpRef> = ops
                    .iter()
                    .filter(|(j, o)| *j > i && o.name.is_con())
                    .map(|x| x.1.clone())
                    .collect();
                match (mk(lp, lo), mk(rp, ro)) {
                    (Some(l), Some(r)) => Ok(DeclKind::Clause {
                        name: op.name.name,
                        name_span: op.span,
                        pats: vec![l, r],
                        rhs,
                        measure,
                    }),
                    _ => {
                        self.errs.push(
                            Diagnostic::error("malformed operator definition")
                                .with_code("E1005")
                                .with_label(lhs_span, "expected `pattern op pattern = expression`"),
                        );
                        Err(())
                    }
                }
            }
            _ => {
                self.errs.push(
                    Diagnostic::error("more than one operator on the left-hand side")
                        .with_code("E1005")
                        .with_label(lhs_span, "put patterns with operators in parentheses"),
                );
                Err(())
            }
        }
    }

    /// `ctx =>` if the following tokens start with one.
    fn opt_context(&mut self) -> R<Vec<Expr>> {
        let save = (self.pos, self.errs.len());
        if let Ok(e) = self.opseq()
            && self.at(&Tok::FatArrow)
        {
            self.bump();
            return Ok(context_items(e));
        }
        self.pos = save.0;
        self.errs.truncate(save.1);
        Ok(Vec::new())
    }

    fn type_name(&mut self) -> R<(String, Span)> {
        let sp = self.span();
        match self.peek().clone() {
            Tok::UIdent(p, n) if p.is_empty() => {
                self.bump();
                Ok((n, sp))
            }
            _ => {
                self.error_here("a type name");
                Err(())
            }
        }
    }

    /// Whether `effect` starts an effect declaration (`effect Name params
    /// where`) rather than a clause of a function named `effect`: the
    /// name is followed by `where` before any `=`.
    fn at_effect(&self) -> bool {
        if !matches!(self.peek_at(1), Tok::UIdent(p, _) if p.is_empty()) {
            return false;
        }
        for k in 2..256 {
            match self.peek_at(k) {
                Tok::Kw(Kw::Where) => return true,
                Tok::Equals | Tok::VSemi | Tok::Semi | Tok::Eof => return false,
                _ => {}
            }
        }
        false
    }

    /// `effect Name params where { op : type; .. }` (spec-v0.0.7.md §2.2).
    fn effect_decl(&mut self) -> R<EffectDecl> {
        self.bump(); // effect
        let (name, name_span) = self.type_name()?;
        let params = self.type_params()?;
        if !self.at_kw(Kw::Where) {
            self.error_here("`where`");
            return Err(());
        }
        self.bump();
        let saved = std::mem::replace(&mut self.in_effect, true);
        let ops = self.block(|p| p.decl());
        self.in_effect = saved;
        let ops = ops?;
        check_effect_ops(
            &mut self.errs,
            &ops,
            "write `A -> B`: no implicit, dependent or linear arguments",
        );
        Ok(EffectDecl {
            name,
            name_span,
            params,
            ops,
        })
    }

    fn trait_decl(&mut self) -> R<TraitDecl> {
        self.bump(); // trait
        let context = self.opt_context()?;
        let (name, name_span) = self.type_name()?;
        let params = self.type_params()?;
        let mut items = Vec::new();
        if self.at_kw(Kw::Where) {
            self.bump();
            items = self.block(|p| p.decl())?;
        }
        check_trait_items(&mut self.errs, &items);
        Ok(TraitDecl {
            context,
            name,
            name_span,
            params,
            items,
        })
    }

    fn impl_decl(&mut self) -> R<ImplDecl> {
        self.bump(); // impl
        // `{a, b : K} ->` declares the sort of variables of the head.
        let mut binders = Vec::new();
        while self.at(&Tok::LBrace) {
            self.bump();
            let names = self.name_list()?;
            self.expect(&Tok::Colon, "`:`")?;
            let k = self.expr()?;
            self.expect(&Tok::RBrace, "`}`")?;
            self.expect(&Tok::Arrow, "`->`")?;
            for (name, span) in names {
                binders.push(ImplVar {
                    name,
                    span,
                    mult: None,
                    kind: Some(k.clone()),
                });
            }
        }
        let context = self.opt_context()?;
        let head = self.opseq()?;
        let mut items = Vec::new();
        if self.at_kw(Kw::Where) {
            self.bump();
            items = self.block(|p| p.decl())?;
        }
        check_impl_items(&mut self.errs, &items, None);
        Ok(ImplDecl {
            binders,
            context,
            head,
            items,
        })
    }

    /// `deriving C`, `deriving (C, D)`.
    fn deriving(&mut self) -> R<Vec<(QName, Span)>> {
        self.bump(); // deriving
        let mut out = Vec::new();
        let one = |p: &mut Self, out: &mut Vec<(QName, Span)>| -> R<()> {
            let sp = p.span();
            match p.peek().clone() {
                Tok::UIdent(m, n) => {
                    p.bump();
                    out.push((QName { module: m, name: n }, sp));
                    Ok(())
                }
                _ => {
                    p.error_here("a trait name");
                    Err(())
                }
            }
        };
        if self.eat(&Tok::LParen) {
            if !self.eat(&Tok::RParen) {
                loop {
                    one(self, &mut out)?;
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                self.expect(&Tok::RParen, "`)` or `,`")?;
            }
        } else {
            one(self, &mut out)?;
        }
        Ok(out)
    }

    fn type_params(&mut self) -> R<Vec<Param>> {
        let mut params = Vec::new();
        loop {
            match self.peek().clone() {
                Tok::LIdent(p, n) if p.is_empty() => {
                    let sp = self.bump().span;
                    params.push(Param {
                        mult: None,
                        names: vec![(n, sp)],
                        ty: None,
                    });
                }
                Tok::LParen => {
                    self.bump();
                    let mult = self.opt_mult();
                    let names = self.name_list()?;
                    self.expect(&Tok::Colon, "`:`")?;
                    let ty = self.expr()?;
                    self.expect(&Tok::RParen, "`)`")?;
                    params.push(Param {
                        mult,
                        names,
                        ty: Some(ty),
                    });
                }
                _ => break,
            }
        }
        Ok(params)
    }

    fn data(&mut self) -> R<DataDecl> {
        self.bump(); // data
        let (name, name_span) = self.type_name()?;
        let params = self.type_params()?;
        if self.eat(&Tok::Equals) {
            let mut cons = vec![self.short_con()?];
            while self.eat(&Tok::Bar) {
                cons.push(self.short_con()?);
            }
            let deriving = if self.at_kw(Kw::Deriving) {
                self.deriving()?
            } else {
                Vec::new()
            };
            return Ok(DataDecl {
                name,
                name_span,
                params,
                sig: None,
                cons,
                short: true,
                deriving,
            });
        }
        let sig = if self.eat(&Tok::Colon) {
            Some(self.expr()?)
        } else {
            None
        };
        if !self.at_kw(Kw::Where) {
            self.error_here("`where` or `=`");
            return Err(());
        }
        self.bump();
        let mut deriving = Vec::new();
        // `invariant p` after a constructor refines its last field
        // (spec-v0.0.4.md §4).
        let mut ncons = 0usize;
        let mut invariants: Vec<(usize, Expr, Span)> = Vec::new();
        let groups = self.block(|p| {
            if p.at_kw(Kw::Deriving) {
                deriving.extend(p.deriving()?);
                return Ok(Vec::new());
            }
            if p.at_kw(Kw::Invariant) {
                let sp = p.span();
                p.bump();
                let e = p.expr()?;
                invariants.push((ncons, e, sp));
                return Ok(Vec::new());
            }
            // `private` constructors (spec-v0.0.6.md §2).
            let private = p.eat(&Tok::Kw(Kw::Private));
            let mut names = vec![p.con_name()?];
            while p.eat(&Tok::Comma) {
                names.push(p.con_name()?);
            }
            p.expect(&Tok::Colon, "`:`")?;
            let mut ty = p.expr()?;
            while p.at_kw(Kw::Invariant) {
                let sp = p.span();
                p.bump();
                let e = p.expr()?;
                if !refine_last_param(&mut ty, e) {
                    p.contract_error(sp, "`invariant` needs a field to refine");
                }
            }
            ncons += names.len();
            Ok(names
                .into_iter()
                .map(|(n, sp)| ConDecl {
                    name: n,
                    span: sp,
                    body: ConBody::Sig(ty.clone()),
                    private,
                    from_fields: false,
                })
                .collect::<Vec<_>>())
        })?;
        if self.at_kw(Kw::Deriving) {
            deriving.extend(self.deriving()?);
        }
        let mut cons: Vec<ConDecl> = groups.into_iter().flatten().collect();
        for (n, e, sp) in invariants {
            let ok = n > 0
                && match &mut cons[n - 1].body {
                    ConBody::Sig(ty) => refine_last_param(ty, e),
                    _ => false,
                };
            if !ok {
                self.contract_error(sp, "`invariant` must follow a constructor with fields");
            }
        }
        Ok(DataDecl {
            name,
            name_span,
            params,
            sig,
            cons,
            short: false,
            deriving,
        })
    }

    fn contract_error(&mut self, sp: Span, msg: &str) {
        contract_error(&mut self.errs, sp, msg);
    }

    /// `requires p` / `ensures q` after a type signature (spec-v0.0.4.md
    /// §4): `requires` refines the last explicit parameter, `ensures` (a
    /// function of the result) refines the result.
    fn contracts(&mut self, mut ty: Expr) -> R<Expr> {
        // E1008 is reported once for each operation of an `effect`, as in
        // the v2 syntax.
        let mut in_effect_reported = false;
        loop {
            let sp = self.span();
            if self.at_kw(Kw::Requires) {
                self.bump();
                let p = self.expr()?;
                // As in the v2 syntax (BUG-0073): nothing proves it, as an
                // operation is not called by its name.
                if self.in_effect {
                    if !std::mem::replace(&mut in_effect_reported, true) {
                        self.errs.push(
                            Diagnostic::error("an operation of an `effect` has no precondition")
                                .with_code("E1008")
                                .with_label(
                                    sp,
                                    "a precondition, which the callers of a function prove",
                                )
                                .with_help(
                                    "write a function with the precondition that performs the \
                                     operation",
                                ),
                        );
                    }
                } else if !refine_last_param(&mut ty, p) {
                    self.contract_error(sp, "`requires` needs a parameter");
                }
            } else if self.at_kw(Kw::Ensures) {
                self.bump();
                let q = self.expr()?;
                refine_result(&mut ty, q);
            } else {
                return Ok(ty);
            }
        }
    }

    fn con_name(&mut self) -> R<(String, Span)> {
        let sp = self.span();
        match self.peek().clone() {
            Tok::UIdent(p, n) if p.is_empty() => {
                self.bump();
                Ok((n, sp))
            }
            Tok::LParen => {
                self.bump();
                let n = match self.peek().clone() {
                    Tok::Op(p, n) if p.is_empty() && n.starts_with(':') => {
                        self.bump();
                        n
                    }
                    _ => {
                        self.error_here("a constructor operator (starting with `:`)");
                        return Err(());
                    }
                };
                self.expect(&Tok::RParen, "`)`")?;
                Ok((n, self.from(sp)))
            }
            _ => {
                self.error_here("a constructor name");
                Err(())
            }
        }
    }

    /// A constructor of the short form, possibly `private`.
    fn short_con(&mut self) -> R<ConDecl> {
        let private = self.eat(&Tok::Kw(Kw::Private));
        let mut c = self.short_con_body()?;
        c.private = private;
        Ok(c)
    }

    fn short_con_body(&mut self) -> R<ConDecl> {
        let start = self.span();
        if matches!(self.peek(), Tok::UIdent(p, _) if p.is_empty())
            || (self.at(&Tok::LParen)
                && matches!(self.peek_at(1), Tok::Op(_, n) if n.starts_with(':')))
        {
            let (name, span) = self.con_name()?;
            let mut fields = Vec::new();
            while self.starts_atom() {
                fields.push(self.atom()?);
            }
            // `a :: List a` form starting with an upper-case type.
            if let Tok::Op(p, op) = self.peek().clone()
                && p.is_empty()
                && op.starts_with(':')
            {
                let lhs_span = self.from(start);
                let lhs = if fields.is_empty() {
                    Expr {
                        kind: ExprKind::Var(QName::simple(name)),
                        span,
                    }
                } else {
                    fields.into_iter().fold(
                        Expr {
                            kind: ExprKind::Var(QName::simple(name)),
                            span,
                        },
                        |f, a| Expr {
                            span: lhs_span,
                            kind: ExprKind::App(Box::new(f), Box::new(a)),
                        },
                    )
                };
                let sp = self.bump().span;
                let rhs = self.app()?;
                return Ok(ConDecl {
                    name: op,
                    span: sp,
                    body: ConBody::Fields(vec![lhs, rhs]),
                    private: false,
                    from_fields: false,
                });
            }
            return Ok(ConDecl {
                name,
                span,
                body: ConBody::Fields(fields),
                private: false,
                from_fields: false,
            });
        }
        let lhs = self.app()?;
        match self.peek().clone() {
            Tok::Op(p, op) if p.is_empty() && op.starts_with(':') => {
                let sp = self.bump().span;
                let rhs = self.app()?;
                Ok(ConDecl {
                    name: op,
                    span: sp,
                    body: ConBody::Fields(vec![lhs, rhs]),
                    private: false,
                    from_fields: false,
                })
            }
            _ => {
                self.error_here("a constructor");
                Err(())
            }
        }
    }

    fn opt_mult(&mut self) -> Option<Mult> {
        match self.peek() {
            Tok::Int(0) if matches!(self.peek_at(1), Tok::LIdent(..) | Tok::Underscore) => {
                self.bump();
                Some(Mult::Zero)
            }
            Tok::Int(1) if matches!(self.peek_at(1), Tok::LIdent(..) | Tok::Underscore) => {
                self.bump();
                Some(Mult::One)
            }
            Tok::Omega if matches!(self.peek_at(1), Tok::LIdent(..) | Tok::Underscore) => {
                self.bump();
                Some(Mult::Many)
            }
            _ => None,
        }
    }

    fn name_list(&mut self) -> R<Vec<(String, Span)>> {
        let mut out = Vec::new();
        loop {
            let sp = self.span();
            match self.peek().clone() {
                Tok::LIdent(p, n) if p.is_empty() => {
                    self.bump();
                    out.push((n, sp));
                }
                Tok::Underscore => {
                    self.bump();
                    out.push(("_".into(), sp));
                }
                _ => {
                    self.error_here("a variable name");
                    return Err(());
                }
            }
            if !self.eat(&Tok::Comma) {
                return Ok(out);
            }
        }
    }

    // ---- expressions ----

    pub(crate) fn expr(&mut self) -> R<Expr> {
        self.nested(Self::expr_inner)
    }

    fn expr_inner(&mut self) -> R<Expr> {
        let start = self.span();
        if let Some(e) = self.borrow_sugar()? {
            return Ok(e);
        }
        match self.peek().clone() {
            Tok::Backslash => {
                self.bump();
                let mut bs = vec![self.lam_binder()?];
                while self.eat(&Tok::Comma) {
                    bs.push(self.lam_binder()?);
                }
                self.expect(&Tok::FatArrow, "`=>`")?;
                let body = self.expr()?;
                Ok(Expr {
                    kind: ExprKind::Lam(bs, Box::new(body)),
                    span: self.from(start),
                })
            }
            Tok::Kw(Kw::Let) => {
                self.bump();
                let bs = self.block(|p| p.let_bind())?;
                if !self.at_kw(Kw::In) {
                    self.error_here("`in`");
                    return Err(());
                }
                self.bump();
                let body = self.expr()?;
                Ok(Expr {
                    kind: ExprKind::Let(bs, Box::new(body)),
                    span: self.from(start),
                })
            }
            Tok::Kw(Kw::Case) => {
                self.bump();
                let scrut = self.expr()?;
                if !self.at_kw(Kw::Of) {
                    self.error_here("`of`");
                    return Err(());
                }
                self.bump();
                let alts = self.block(|p| {
                    let pat = p.pat()?;
                    p.expect(&Tok::FatArrow, "`=>`")?;
                    let rhs = p.expr()?;
                    Ok(Alt { pat, rhs })
                })?;
                Ok(Expr {
                    kind: ExprKind::Case(Box::new(scrut), alts),
                    span: self.from(start),
                })
            }
            Tok::Kw(Kw::Rewrite) => {
                self.bump();
                let p = self.expr()?;
                if !self.at_kw(Kw::In) {
                    self.error_here("`in`");
                    return Err(());
                }
                self.bump();
                let e = self.expr()?;
                Ok(Expr {
                    kind: ExprKind::Rewrite(Box::new(p), Box::new(e)),
                    span: self.from(start),
                })
            }
            Tok::Kw(Kw::With) => {
                self.bump();
                let scrut = self.expr()?;
                if !self.at_kw(Kw::Of) {
                    self.error_here("`of`");
                    return Err(());
                }
                self.bump();
                let alts = self.block(|p| {
                    let pat = p.pat()?;
                    p.expect(&Tok::FatArrow, "`=>`")?;
                    let rhs = p.expr()?;
                    Ok(Alt { pat, rhs })
                })?;
                Ok(Expr {
                    kind: ExprKind::With(Box::new(scrut), alts),
                    span: self.from(start),
                })
            }
            Tok::Kw(Kw::If) => {
                self.bump();
                let c = self.expr()?;
                if !self.at_kw(Kw::Then) {
                    self.error_here("`then`");
                    return Err(());
                }
                self.bump();
                let t = self.expr()?;
                // Allow `else` at the start of a line in a `do` block.
                if self.at(&Tok::VSemi) && *self.peek_at(1) == Tok::Kw(Kw::Else) {
                    self.bump();
                }
                if !self.at_kw(Kw::Else) {
                    self.error_here("`else`");
                    return Err(());
                }
                self.bump();
                let e = self.expr()?;
                Ok(Expr {
                    kind: ExprKind::If(Box::new(c), Box::new(t), Box::new(e)),
                    span: self.from(start),
                })
            }
            Tok::Kw(Kw::Do) => {
                self.bump();
                let stmts = self.block(|p| p.stmt())?;
                Ok(Expr {
                    kind: ExprKind::Do(stmts),
                    span: self.from(start),
                })
            }
            Tok::LBrace => {
                // Implicit binder `{π x, y : A} -> B`, or a refinement
                // type `{x : A | p}`.
                self.bump();
                let mult = self.opt_mult();
                let names = self.name_list()?;
                let dom = if self.eat(&Tok::Colon) {
                    self.expr()?
                } else {
                    Expr {
                        kind: ExprKind::Wildcard,
                        span: self.prev_end(),
                    }
                };
                if self.at(&Tok::Bar) {
                    let bar = self.span();
                    self.bump();
                    let pred = self.expr()?;
                    self.expect(&Tok::RBrace, "`}`")?;
                    if mult.is_some() || names.len() != 1 {
                        self.errs.push(
                            Diagnostic::error("a refinement type binds one variable")
                                .with_code("E1008")
                                .with_label(bar, "write `{x : A | p}`"),
                        );
                    }
                    let (x, xs) = names.into_iter().next().ok_or(())?;
                    let sub = Expr {
                        kind: ExprKind::Subset(x.clone(), xs, Box::new(dom), Box::new(pred)),
                        span: self.from(start),
                    };
                    if !self.eat(&Tok::Arrow) {
                        return Ok(sub);
                    }
                    // `{x : A | p} -> B` binds `x` in `B` too
                    // (`(x : {x : A | p}) -> B`).
                    let cod = self.expr()?;
                    return Ok(Expr {
                        kind: ExprKind::Pi {
                            mult: None,
                            implicit: false,
                            names: vec![(x, xs)],
                            dom: Box::new(sub),
                            cod: Box::new(cod),
                        },
                        span: self.from(start),
                    });
                }
                self.expect(&Tok::RBrace, "`}`")?;
                self.expect(&Tok::Arrow, "`->`")?;
                let cod = self.expr()?;
                Ok(Expr {
                    kind: ExprKind::Pi {
                        mult,
                        implicit: true,
                        names,
                        dom: Box::new(dom),
                        cod: Box::new(cod),
                    },
                    span: self.from(start),
                })
            }
            Tok::LParen if self.looks_like_binder() => {
                let save = (self.pos, self.errs.len());
                if let Ok((mult, names, dom)) = self.explicit_binder()
                    && self.at(&Tok::Arrow)
                {
                    self.bump();
                    let cod = self.expr()?;
                    return Ok(Expr {
                        kind: ExprKind::Pi {
                            mult,
                            implicit: false,
                            names,
                            dom: Box::new(dom),
                            cod: Box::new(cod),
                        },
                        span: self.from(start),
                    });
                }
                self.pos = save.0;
                self.errs.truncate(save.1);
                self.arrow_expr(start)
            }
            _ => self.arrow_expr(start),
        }
    }

    /// `(` [0|1|ω] name {, name} `:` ...
    fn looks_like_binder(&self) -> bool {
        let mut k = 1;
        if matches!(self.peek_at(k), Tok::Int(0 | 1) | Tok::Omega) {
            k += 1;
        }
        loop {
            if !matches!(self.peek_at(k), Tok::LIdent(p, _) if p.is_empty())
                && !matches!(self.peek_at(k), Tok::Underscore)
            {
                return false;
            }
            k += 1;
            match self.peek_at(k) {
                Tok::Comma => k += 1,
                Tok::Colon => return true,
                _ => return false,
            }
        }
    }

    fn explicit_binder(&mut self) -> R<(Option<Mult>, Vec<(String, Span)>, Expr)> {
        self.expect(&Tok::LParen, "`(`")?;
        let mult = self.opt_mult();
        let names = self.name_list()?;
        self.expect(&Tok::Colon, "`:`")?;
        let dom = self.expr()?;
        self.expect(&Tok::RParen, "`)`")?;
        Ok((mult, names, dom))
    }

    fn arrow_expr(&mut self, start: Span) -> R<Expr> {
        // `... ->` in the type of an extern function: a marker removed by
        // `strip_ellipsis`.
        if self.ellipsis
            && matches!(self.peek(), Tok::Op(p, n) if p.is_empty() && n == "...")
            && matches!(self.peek_at(1), Tok::Arrow)
        {
            let sp = self.bump().span;
            self.bump();
            let cod = self.expr()?;
            return Ok(Expr {
                kind: ExprKind::Pi {
                    mult: None,
                    implicit: false,
                    names: Vec::new(),
                    dom: Box::new(Expr {
                        kind: ExprKind::Var(QName::simple("...")),
                        span: sp,
                    }),
                    cod: Box::new(cod),
                },
                span: self.from(start),
            });
        }
        let mut lhs = self.opseq()?;
        if !self.no_eq && self.eat(&Tok::Equals) {
            let rhs = self.opseq()?;
            lhs = Expr {
                kind: ExprKind::Equal(Box::new(lhs), Box::new(rhs)),
                span: self.from(start),
            };
        }
        if self.eat(&Tok::Arrow) {
            let cod = self.expr()?;
            return Ok(Expr {
                kind: ExprKind::Pi {
                    mult: None,
                    implicit: false,
                    names: Vec::new(),
                    dom: Box::new(lhs),
                    cod: Box::new(cod),
                },
                span: self.from(start),
            });
        }
        // `C a => T`, `(C a, D b) => T`: instance-implicit binders.
        if self.eat(&Tok::FatArrow) {
            let cod = self.expr()?;
            let span = self.from(start);
            return Ok(context_items(lhs)
                .into_iter()
                .rev()
                .fold(cod, |cod, c| Expr {
                    span,
                    kind: ExprKind::Pi {
                        mult: Some(Mult::Many),
                        implicit: true,
                        names: Vec::new(),
                        dom: Box::new(c),
                        cod: Box::new(cod),
                    },
                }));
        }
        Ok(lhs)
    }

    fn backtick_op(&mut self) -> R<OpRef> {
        let sp = self.span();
        self.expect(&Tok::Backtick, "`` ` ``")?;
        let name = match self.peek().clone() {
            Tok::LIdent(m, n) | Tok::UIdent(m, n) => {
                self.bump();
                QName { module: m, name: n }
            }
            _ => {
                self.error_here("a name");
                return Err(());
            }
        };
        self.expect(&Tok::Backtick, "`` ` ``")?;
        Ok(OpRef {
            name,
            span: self.from(sp),
            backtick: true,
        })
    }

    /// An operator at the current position, unless it is followed by `)`
    /// (a left section, handled by the caller).
    fn at_binop(&self) -> bool {
        match self.peek() {
            Tok::Op(..) => !matches!(self.peek_at(1), Tok::RParen),
            Tok::Backtick => !matches!(self.peek_at(3), Tok::RParen),
            _ => false,
        }
    }

    fn opseq(&mut self) -> R<Expr> {
        let start = self.span();
        let neg = match self.peek() {
            Tok::Op(p, n) if p.is_empty() && n == "-" => Some(self.bump().span),
            _ => None,
        };
        let first = self.operand()?;
        let mut operands = vec![first];
        let mut ops = Vec::new();
        while self.at_binop() {
            let o = if self.at(&Tok::Backtick) {
                self.backtick_op()?
            } else {
                let t = self.bump();
                let Tok::Op(m, n) = t.tok else { unreachable!() };
                OpRef {
                    name: QName { module: m, name: n },
                    span: t.span,
                    backtick: false,
                }
            };
            ops.push(o);
            let last = matches!(
                self.peek(),
                Tok::Backslash | Tok::Kw(Kw::Let | Kw::If | Kw::Case | Kw::Do)
            );
            operands.push(self.operand()?);
            if last {
                break;
            }
        }
        if ops.is_empty() && neg.is_none() {
            return Ok(operands.pop().unwrap());
        }
        Ok(Expr {
            kind: ExprKind::OpSeq { neg, operands, ops },
            span: self.from(start),
        })
    }

    /// `borrow x as a in e` is `borrow x (\_, a => e)`, and likewise for
    /// `borrowIO` (spec-v0.0.3.md §2.2): the region is not named.
    fn borrow_sugar(&mut self) -> R<Option<Expr>> {
        let start = self.span();
        let f = match self.peek() {
            Tok::LIdent(q, n) if q.is_empty() && (n == "borrow" || n == "borrowIO") => n.clone(),
            _ => return Ok(None),
        };
        let save = (self.pos, self.errs.len());
        self.bump();
        let x = match self.atom() {
            Ok(x) if matches!(self.peek(), Tok::LIdent(q, n) if q.is_empty() && n == "as") => x,
            _ => {
                self.pos = save.0;
                self.errs.truncate(save.1);
                return Ok(None);
            }
        };
        self.bump(); // as
        let sp = self.span();
        let name = match self.peek().clone() {
            Tok::LIdent(q, n) if q.is_empty() => {
                self.bump();
                n
            }
            _ => {
                self.error_here("a variable name");
                return Err(());
            }
        };
        if !self.at_kw(Kw::In) {
            self.error_here("`in`");
            return Err(());
        }
        self.bump();
        let body = self.expr()?;
        let span = self.from(start);
        let bind = |name: Option<String>, span| LamBinder {
            name,
            span,
            mult: None,
            ty: None,
        };
        let lam = Expr {
            kind: ExprKind::Lam(
                vec![bind(None, start), bind(Some(name), sp)],
                Box::new(body),
            ),
            span,
        };
        let head = Expr {
            kind: ExprKind::Var(QName::simple(f)),
            span: start,
        };
        let app = Expr {
            kind: ExprKind::App(Box::new(head), Box::new(x)),
            span,
        };
        Ok(Some(Expr {
            kind: ExprKind::App(Box::new(app), Box::new(lam)),
            span,
        }))
    }

    /// An operand of an operator: an application, or a keyword expression
    /// (`\`, `let`, `if`, `case`, `do`) extending to the right.
    fn operand(&mut self) -> R<Expr> {
        match self.peek() {
            Tok::Backslash | Tok::Kw(Kw::Let | Kw::If | Kw::Case | Kw::Do) => self.expr(),
            _ => self.app(),
        }
    }

    fn app(&mut self) -> R<Expr> {
        let start = self.span();
        let mut f = self.atom()?;
        while self.starts_atom() {
            let a = self.atom()?;
            f = Expr {
                kind: ExprKind::App(Box::new(f), Box::new(a)),
                span: self.from(start),
            };
        }
        // A trailing `\x => ...` / `do` block as the last argument is not
        // allowed (write `f $ \x => ...`).
        Ok(f)
    }

    fn starts_atom(&self) -> bool {
        matches!(
            self.peek(),
            Tok::LIdent(..)
                | Tok::UIdent(..)
                | Tok::Int(_)
                | Tok::Float(_)
                | Tok::Char(_)
                | Tok::Str(_)
                | Tok::Hole(_)
                | Tok::Underscore
                | Tok::LParen
                | Tok::LBracket
        )
    }

    fn atom(&mut self) -> R<Expr> {
        let start = self.span();
        let t = self.peek().clone();
        let kind = match t {
            Tok::LIdent(m, n) => {
                self.bump();
                ExprKind::Var(QName { module: m, name: n })
            }
            Tok::UIdent(m, n) => {
                self.bump();
                if m.is_empty() && n == "Type" {
                    ExprKind::Type
                } else if m.is_empty() && n == "LType" {
                    ExprKind::LType
                } else {
                    ExprKind::Var(QName { module: m, name: n })
                }
            }
            Tok::Int(n) => {
                self.bump();
                ExprKind::Lit(Lit::Int(n))
            }
            Tok::Float(x) => {
                self.bump();
                ExprKind::Lit(Lit::Float(x))
            }
            Tok::Char(c) => {
                self.bump();
                ExprKind::Lit(Lit::Char(c))
            }
            Tok::Str(s) => {
                self.bump();
                ExprKind::Lit(Lit::Str(s))
            }
            Tok::Hole(h) => {
                self.bump();
                ExprKind::Hole(h)
            }
            Tok::Underscore => {
                self.bump();
                ExprKind::Wildcard
            }
            Tok::LBracket => {
                self.bump();
                let mut items = Vec::new();
                if !self.at(&Tok::RBracket) {
                    items.push(self.expr()?);
                    while self.eat(&Tok::Comma) {
                        items.push(self.expr()?);
                    }
                }
                self.expect(&Tok::RBracket, "`]` or `,`")?;
                ExprKind::List(items)
            }
            Tok::LParen => return self.paren(),
            _ => {
                self.error_here("an expression");
                return Err(());
            }
        };
        Ok(Expr {
            kind,
            span: self.from(start),
        })
    }

    fn paren(&mut self) -> R<Expr> {
        let saved = std::mem::replace(&mut self.no_eq, false);
        let r = self.paren_inner();
        self.no_eq = saved;
        r
    }

    fn paren_inner(&mut self) -> R<Expr> {
        let start = self.bump().span; // (
        if self.eat(&Tok::RParen) {
            return Ok(Expr {
                kind: ExprKind::Unit,
                span: self.from(start),
            });
        }
        // `(op)` and right sections `(op e)`.
        let is_neg = matches!(self.peek(), Tok::Op(p, n) if p.is_empty() && n == "-")
            && !matches!(self.peek_at(1), Tok::RParen);
        if !is_neg && matches!(self.peek(), Tok::Op(..)) {
            let t = self.bump();
            let Tok::Op(m, n) = t.tok else { unreachable!() };
            let o = OpRef {
                name: QName { module: m, name: n },
                span: t.span,
                backtick: false,
            };
            if self.eat(&Tok::RParen) {
                return Ok(Expr {
                    kind: ExprKind::Var(o.name),
                    span: self.from(start),
                });
            }
            let e = self.nested(Self::opseq)?;
            self.expect(&Tok::RParen, "`)`")?;
            return Ok(Expr {
                kind: ExprKind::RightSection(o, Box::new(e)),
                span: self.from(start),
            });
        }
        if self.at(&Tok::Backtick) {
            let o = self.backtick_op()?;
            let e = self.nested(Self::opseq)?;
            self.expect(&Tok::RParen, "`)`")?;
            return Ok(Expr {
                kind: ExprKind::RightSection(o, Box::new(e)),
                span: self.from(start),
            });
        }
        let e = self.expr()?;
        match self.peek().clone() {
            Tok::RParen => {
                self.bump();
                // Keep the parentheses' span.
                Ok(Expr {
                    kind: e.kind,
                    span: self.from(start),
                })
            }
            Tok::Comma => {
                let mut items = vec![e];
                while self.eat(&Tok::Comma) {
                    items.push(self.expr()?);
                }
                self.expect(&Tok::RParen, "`)` or `,`")?;
                Ok(Expr {
                    kind: ExprKind::Tuple(items),
                    span: self.from(start),
                })
            }
            Tok::Colon => {
                self.bump();
                let ty = self.expr()?;
                self.expect(&Tok::RParen, "`)`")?;
                Ok(Expr {
                    kind: ExprKind::Ann(Box::new(e), Box::new(ty)),
                    span: self.from(start),
                })
            }
            Tok::Op(m, n) => {
                let sp = self.bump().span;
                self.expect(&Tok::RParen, "`)`")?;
                Ok(Expr {
                    kind: ExprKind::LeftSection(
                        Box::new(e),
                        OpRef {
                            name: QName { module: m, name: n },
                            span: sp,
                            backtick: false,
                        },
                    ),
                    span: self.from(start),
                })
            }
            Tok::Backtick => {
                let o = self.backtick_op()?;
                self.expect(&Tok::RParen, "`)`")?;
                Ok(Expr {
                    kind: ExprKind::LeftSection(Box::new(e), o),
                    span: self.from(start),
                })
            }
            _ => {
                self.error_here("`)`");
                Err(())
            }
        }
    }

    fn lam_binder(&mut self) -> R<LamBinder> {
        let sp = self.span();
        match self.peek().clone() {
            Tok::LIdent(p, n) if p.is_empty() => {
                self.bump();
                Ok(LamBinder {
                    name: Some(n),
                    span: sp,
                    mult: None,
                    ty: None,
                })
            }
            Tok::Underscore => {
                self.bump();
                Ok(LamBinder {
                    name: None,
                    span: sp,
                    mult: None,
                    ty: None,
                })
            }
            Tok::LParen => {
                self.bump();
                let mult = self.opt_mult();
                let name = match self.peek().clone() {
                    Tok::LIdent(p, n) if p.is_empty() => {
                        self.bump();
                        Some(n)
                    }
                    Tok::Underscore => {
                        self.bump();
                        None
                    }
                    _ => {
                        self.error_here("a variable name");
                        return Err(());
                    }
                };
                self.expect(&Tok::Colon, "`:`")?;
                let ty = self.expr()?;
                self.expect(&Tok::RParen, "`)`")?;
                Ok(LamBinder {
                    name,
                    span: self.from(sp),
                    mult,
                    ty: Some(ty),
                })
            }
            _ => {
                self.error_here("a lambda parameter");
                Err(())
            }
        }
    }

    fn let_bind(&mut self) -> R<LetBind> {
        let mult = self.opt_mult();
        let name_span = self.span();
        let name = match self.peek().clone() {
            Tok::LIdent(p, n) if p.is_empty() => {
                self.bump();
                n
            }
            _ => {
                self.error_here("a variable name");
                return Err(());
            }
        };
        let ty = if self.eat(&Tok::Colon) {
            let saved = std::mem::replace(&mut self.no_eq, true);
            let t = self.expr();
            self.no_eq = saved;
            Some(t?)
        } else {
            None
        };
        let mut args = Vec::new();
        if ty.is_none() {
            while self.starts_apat() {
                args.push(self.apat()?);
            }
        }
        self.expect(&Tok::Equals, "`=`")?;
        let rhs = self.expr()?;
        Ok(LetBind {
            mult,
            name,
            name_span,
            ty,
            args,
            rhs,
        })
    }

    fn stmt(&mut self) -> R<Stmt> {
        if let (Tok::LIdent(p, n), Tok::LArrow) = (self.peek().clone(), self.peek_at(1))
            && p.is_empty()
        {
            let sp = self.bump().span;
            self.bump();
            let e = self.expr()?;
            if self.at(&Tok::Question) {
                let q = self.bump().span;
                return Ok(Stmt::Try(Some((n, sp)), e, q));
            }
            return Ok(Stmt::Bind(n, sp, e));
        }
        // `p <- e` with a pattern: tried, and undone when no `<-` follows.
        if self.starts_apat() {
            let save = (self.pos, self.errs.len());
            if let Ok(p) = self.pat()
                && self.at(&Tok::LArrow)
            {
                self.bump();
                let e = self.expr()?;
                let mut alts = Vec::new();
                while self.eat(&Tok::Bar) {
                    let q = self.pat()?;
                    self.expect(&Tok::FatArrow, "`=>`")?;
                    let rhs = self.expr()?;
                    alts.push(Alt { pat: q, rhs });
                }
                return Ok(Stmt::BindPat(p, e, alts));
            }
            self.pos = save.0;
            self.errs.truncate(save.1);
        }
        if self.at_kw(Kw::Let) {
            let start = self.span();
            self.bump();
            let bs = self.block(|p| p.let_bind())?;
            if self.at_kw(Kw::In) {
                self.bump();
                let body = self.expr()?;
                return Ok(Stmt::Expr(Expr {
                    kind: ExprKind::Let(bs, Box::new(body)),
                    span: self.from(start),
                }));
            }
            return Ok(Stmt::Let(bs));
        }
        let e = self.expr()?;
        if self.at(&Tok::Question) {
            let q = self.bump().span;
            return Ok(Stmt::Try(None, e, q));
        }
        Ok(Stmt::Expr(e))
    }

    // ---- patterns ----

    fn starts_apat(&self) -> bool {
        match self.peek() {
            Tok::LIdent(p, _) => p.is_empty(),
            Tok::UIdent(..)
            | Tok::Underscore
            | Tok::Int(_)
            | Tok::Float(_)
            | Tok::Char(_)
            | Tok::Str(_)
            | Tok::LParen
            | Tok::LBracket => true,
            Tok::Op(p, n) => {
                p.is_empty() && n == "-" && matches!(self.peek_at(1), Tok::Int(_) | Tok::Float(_))
            }
            _ => false,
        }
    }

    pub(crate) fn pat(&mut self) -> R<Pat> {
        self.nested(Self::pat_inner)
    }

    fn pat_inner(&mut self) -> R<Pat> {
        let start = self.span();
        let first = self.con_app_pat()?;
        let mut pats = vec![first];
        let mut ops = Vec::new();
        loop {
            match self.peek().clone() {
                Tok::Op(m, n) if n.starts_with(':') => {
                    let sp = self.bump().span;
                    ops.push(OpRef {
                        name: QName { module: m, name: n },
                        span: sp,
                        backtick: false,
                    });
                }
                Tok::Backtick if matches!(self.peek_at(1), Tok::UIdent(..)) => {
                    ops.push(self.backtick_op()?);
                }
                _ => break,
            }
            pats.push(self.con_app_pat()?);
        }
        if ops.is_empty() {
            return Ok(pats.pop().unwrap());
        }
        Ok(Pat {
            kind: PatKind::OpSeq(pats, ops),
            span: self.from(start),
        })
    }

    fn con_app_pat(&mut self) -> R<Pat> {
        let start = self.span();
        if let Tok::UIdent(m, n) = self.peek().clone() {
            self.bump();
            let mut args = Vec::new();
            while self.starts_apat() {
                args.push(self.apat()?);
            }
            return Ok(Pat {
                kind: PatKind::Con(QName { module: m, name: n }, args),
                span: self.from(start),
            });
        }
        self.apat()
    }

    fn apat(&mut self) -> R<Pat> {
        let start = self.span();
        let kind = match self.peek().clone() {
            Tok::LIdent(p, n) if p.is_empty() => {
                self.bump();
                PatKind::Var(n)
            }
            Tok::Underscore => {
                self.bump();
                PatKind::Wild
            }
            Tok::UIdent(m, n) => {
                self.bump();
                PatKind::Con(QName { module: m, name: n }, Vec::new())
            }
            Tok::Int(n) => {
                self.bump();
                PatKind::Lit(Lit::Int(n), false)
            }
            Tok::Float(x) => {
                self.bump();
                PatKind::Lit(Lit::Float(x), false)
            }
            Tok::Char(c) => {
                self.bump();
                PatKind::Lit(Lit::Char(c), false)
            }
            Tok::Str(s) => {
                self.bump();
                PatKind::Lit(Lit::Str(s), false)
            }
            Tok::Op(p, n) if p.is_empty() && n == "-" => {
                self.bump();
                match self.peek().clone() {
                    Tok::Int(k) => {
                        self.bump();
                        PatKind::Lit(Lit::Int(k), true)
                    }
                    Tok::Float(x) => {
                        self.bump();
                        PatKind::Lit(Lit::Float(-x), false)
                    }
                    _ => {
                        self.error_here("a number");
                        return Err(());
                    }
                }
            }
            Tok::LParen => {
                self.bump();
                if self.eat(&Tok::RParen) {
                    PatKind::Unit
                } else {
                    let p = self.pat()?;
                    if self.at(&Tok::Comma) {
                        let mut items = vec![p];
                        while self.eat(&Tok::Comma) {
                            items.push(self.pat()?);
                        }
                        self.expect(&Tok::RParen, "`)` or `,`")?;
                        PatKind::Tuple(items)
                    } else {
                        self.expect(&Tok::RParen, "`)`")?;
                        p.kind
                    }
                }
            }
            Tok::LBracket => {
                self.bump();
                let mut items = Vec::new();
                if !self.at(&Tok::RBracket) {
                    items.push(self.pat()?);
                    while self.eat(&Tok::Comma) {
                        items.push(self.pat()?);
                    }
                }
                self.expect(&Tok::RBracket, "`]` or `,`")?;
                PatKind::List(items)
            }
            _ => {
                self.error_here("a pattern");
                return Err(());
            }
        };
        Ok(Pat {
            kind,
            span: self.from(start),
        })
    }
}

/// Wraps the domain of the last explicit parameter of the function type
/// `ty` in `{x : A | p}` (`x` is the parameter's name). Returns `false`
/// when there is no explicit parameter.
pub(crate) fn refine_last_param(ty: &mut Expr, pred: Expr) -> bool {
    let ExprKind::Pi {
        mult,
        implicit,
        names,
        dom,
        cod,
    } = &mut ty.kind
    else {
        return false;
    };
    if matches!(cod.kind, ExprKind::Pi { .. }) && refine_last_param(cod, pred.clone()) {
        return true;
    }
    if *implicit {
        return false;
    }
    let span = dom.span;
    let wrap = |x: String, xs: Span, d: Expr| Expr {
        kind: ExprKind::Subset(x, xs, Box::new(d), Box::new(pred.clone())),
        span,
    };
    match names.len() {
        0 => {
            let d = std::mem::replace(dom.as_mut(), wild(span));
            **dom = wrap(REQUIRES_VAR.into(), span, d);
        }
        1 => {
            let (x, xs) = names[0].clone();
            let d = std::mem::replace(dom.as_mut(), wild(span));
            **dom = wrap(x, xs, d);
        }
        _ => {
            // `(x, y : A) -> B`: `(x : A) -> (y : {y : A | p}) -> B`.
            let (x, xs) = names.pop().unwrap_or_default();
            let inner_cod = std::mem::replace(cod.as_mut(), wild(span));
            let inner = Expr {
                kind: ExprKind::Pi {
                    mult: *mult,
                    implicit: false,
                    names: vec![(x.clone(), xs)],
                    dom: Box::new(wrap(x, xs, (**dom).clone())),
                    cod: Box::new(inner_cod),
                },
                span: ty.span,
            };
            **cod = inner;
        }
    }
    true
}

/// Wraps the result of the function type `ty` in `{r : R | q r}`.
pub(crate) fn refine_result(ty: &mut Expr, q: Expr) {
    if let ExprKind::Pi { cod, .. } = &mut ty.kind {
        return refine_result(cod, q);
    }
    let span = ty.span;
    let r = RESULT_VAR.to_string();
    let var = Expr {
        kind: ExprKind::Var(QName {
            module: Vec::new(),
            name: r.clone(),
        }),
        span: q.span,
    };
    let app = Expr {
        kind: ExprKind::App(Box::new(q.clone()), Box::new(var)),
        span: q.span,
    };
    let base = std::mem::replace(ty, wild(span));
    *ty = Expr {
        kind: ExprKind::Subset(r, span, Box::new(base), Box::new(app)),
        span,
    };
}

pub(crate) fn wild(span: Span) -> Expr {
    Expr {
        kind: ExprKind::Wildcard,
        span,
    }
}
