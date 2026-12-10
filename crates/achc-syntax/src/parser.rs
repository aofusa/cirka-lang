//! Recursive-descent parser for Haskell 2010 (Report §3–5) with the layout
//! algorithm (Report §10.3) driven by the parser, so that the
//! `parse-error(t)` rule can close implicit blocks.
// Errors are collected in the parser; `Err(())` only unwinds.
#![allow(clippy::result_unit_err)]

use crate::ast::*;
use crate::lexer::{Kw, Tok, Token};
use cirka_diagnostics::{Diagnostic, Span};

#[derive(Clone, Debug, PartialEq)]
enum Ctx {
    Implicit(u32),
    Explicit,
}

enum Block {
    Explicit,
    Implicit,
    Empty,
}

/// Parser state that can be saved and restored for backtracking.
#[derive(Clone)]
struct State {
    pos: usize,
    stack: Vec<Ctx>,
    semi_done: usize,
    block_start: usize,
    nerrors: usize,
}

pub struct Parser {
    toks: Vec<Token>,
    pos: usize,
    stack: Vec<Ctx>,
    /// The token at this position has had its layout `;` consumed.
    semi_done: usize,
    /// First token of the most recently opened implicit block (no `;`
    /// before it).
    block_start: usize,
    errors: Vec<Diagnostic>,
    /// Nesting of parse attempts; errors inside are discarded on failure.
    fuel: u32,
    /// `StrictData` (or `Strict`): constructor fields are strict unless
    /// marked lazy with `~`.
    strict_data: bool,
    /// `Strict`: arguments, case alternatives and local bindings are
    /// strict unless marked lazy with `~`.
    strict: bool,
    /// `CirkaBorrow` (or `CirkaOwnership`): `borrow e as x in body`.
    borrow_sugar: bool,
    /// `region r in e` (CirkaRegions).
    region_sugar: bool,
    /// Nesting of `let`/`where` blocks.
    local_depth: u32,
    /// Where the program nested too deeply for the stack (BUG-0070): from
    /// there on every expression, pattern and type fails, so that the
    /// parse unwinds; `finish` reports it once (E0003).
    too_deep: Option<Span>,
    /// `CirkaExtern` (or `CirkaOwnership`): `extern "C" where` blocks.
    extern_on: bool,
    /// Parsing the type of an extern block's function, which `free with`
    /// may follow.
    extern_sig: bool,
    /// Extern blocks of the module so far.
    extern_count: usize,
    /// TypeOperators (or DataKinds): infix operators in types.
    type_ops: bool,
    /// NoStarIsType (FEAT-0144): unqualified `*` is a type operator (GHC's
    /// type-level multiplication), not `Type`.
    star_op: bool,
}

/// An item of an `extern "C"` block.
enum ExternItem {
    /// `type T`.
    Opaque(Ident, Span),
    /// `f, g :: t [free with h]`.
    Fun(Vec<Ident>, Type, Option<Ident>, Span),
}

type PResult<T> = Result<T, ()>;

impl Parser {
    pub fn new(toks: Vec<Token>) -> Parser {
        Parser {
            toks,
            pos: 0,
            stack: Vec::new(),
            semi_done: usize::MAX,
            block_start: usize::MAX,
            errors: Vec::new(),
            fuel: 0,
            strict_data: false,
            borrow_sugar: false,
            region_sugar: false,
            strict: false,
            local_depth: 0,
            too_deep: None,
            extern_on: false,
            extern_sig: false,
            extern_count: 0,
            type_ops: false,
            star_op: false,
        }
    }

    // ---- tokens and layout ----

    fn real(&self) -> &Token {
        &self.toks[self.pos.min(self.toks.len() - 1)]
    }

    fn first_on_line(&self, pos: usize) -> bool {
        pos == 0 || self.toks[pos - 1].line != self.toks[pos].line
    }

    /// The current token, including virtual layout tokens.
    fn cur(&self) -> Tok {
        let t = self.real();
        if let Some(Ctx::Implicit(m)) = self.stack.last() {
            if t.tok == Tok::Eof {
                return Tok::VRBrace;
            }
            if self.first_on_line(self.pos) && self.pos != self.block_start {
                if t.col < *m {
                    return Tok::VRBrace;
                }
                if t.col == *m && self.semi_done != self.pos {
                    return Tok::VSemi;
                }
            }
        }
        t.tok.clone()
    }

    /// The real token after the current one (no layout).
    fn peek_real(&self, k: usize) -> &Tok {
        &self.toks[(self.pos + k).min(self.toks.len() - 1)].tok
    }

    fn span(&self) -> Span {
        let t = self.real();
        match self.cur() {
            Tok::VSemi | Tok::VRBrace => Span::new(t.span.file, t.span.start, t.span.start),
            _ => t.span,
        }
    }

    fn prev_span(&self) -> Span {
        if self.pos == 0 {
            return self.toks[0].span;
        }
        self.toks[self.pos - 1].span
    }

    fn bump(&mut self) {
        match self.cur() {
            Tok::VRBrace => {
                self.stack.pop();
            }
            Tok::VSemi => self.semi_done = self.pos,
            Tok::Eof => {}
            _ => self.pos += 1,
        }
    }

    fn at(&self, t: &Tok) -> bool {
        &self.cur() == t
    }

    fn at_kw(&self, k: Kw) -> bool {
        self.cur() == Tok::Kw(k)
    }

    fn at_varsym(&self, s: &str) -> bool {
        matches!(self.cur(), Tok::VarSym(None, ref x) if x == s)
    }

    fn eat(&mut self, t: &Tok) -> bool {
        if self.at(t) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn eat_kw(&mut self, k: Kw) -> bool {
        self.eat(&Tok::Kw(k))
    }

    fn save(&self) -> State {
        State {
            pos: self.pos,
            stack: self.stack.clone(),
            semi_done: self.semi_done,
            block_start: self.block_start,
            nerrors: self.errors.len(),
        }
    }

    fn restore(&mut self, s: State) {
        self.pos = s.pos;
        self.stack = s.stack;
        self.semi_done = s.semi_done;
        self.block_start = s.block_start;
        self.errors.truncate(s.nerrors);
    }

    fn error_at(&mut self, span: Span, msg: String, label: String) {
        if self.fuel > 0 {
            return;
        }
        // One error per position is enough.
        if self
            .errors
            .last()
            .is_some_and(|d| d.primary_span() == Some(span))
        {
            return;
        }
        self.errors.push(
            Diagnostic::error(msg)
                .with_code("E0102")
                .with_label(span, label),
        );
    }

    /// An error with its own code (not a syntax error).
    fn error_code(&mut self, code: &str, span: Span, msg: String, label: String) {
        if self.fuel > 0 {
            return;
        }
        self.errors.push(
            Diagnostic::error(msg)
                .with_code(code)
                .with_label(span, label),
        );
    }

    /// Whether the parser must not go deeper: the stack budget is used up
    /// (`cirka_diagnostics::stack`), now or before.
    fn too_deep(&mut self) -> bool {
        if self.too_deep.is_none() && cirka_diagnostics::stack::exhausted() {
            self.too_deep = Some(self.span());
        }
        self.too_deep.is_some()
    }

    fn expected<T>(&mut self, what: &str) -> PResult<T> {
        let sp = self.span();
        let found = self.cur().describe();
        if self.fuel == 0 {
            self.error_at(
                sp,
                format!("expected {what}, found {found}"),
                format!("expected {what}"),
            );
        }
        Err(())
    }

    fn expect(&mut self, t: &Tok) -> PResult<()> {
        if self.eat(t) {
            Ok(())
        } else {
            self.expected(&t.describe())
        }
    }

    /// Runs `f`; on failure restores the state and returns `None` without
    /// reporting errors.
    fn attempt<T>(&mut self, f: impl FnOnce(&mut Parser) -> PResult<T>) -> Option<T> {
        let s = self.save();
        self.fuel += 1;
        let r = f(self);
        self.fuel -= 1;
        match r {
            Ok(v) => Some(v),
            Err(()) => {
                self.restore(s);
                None
            }
        }
    }

    fn open_block(&mut self) -> Block {
        if self.real().tok == Tok::LBrace && !matches!(self.cur(), Tok::VRBrace | Tok::VSemi) {
            self.pos += 1;
            self.stack.push(Ctx::Explicit);
            return Block::Explicit;
        }
        let t = self.real();
        let n = if t.tok == Tok::Eof { 0 } else { t.col };
        let m = match self.stack.last() {
            Some(Ctx::Implicit(m)) => *m,
            _ => 0,
        };
        if n > m {
            self.stack.push(Ctx::Implicit(n));
            self.block_start = self.pos;
            Block::Implicit
        } else {
            Block::Empty
        }
    }

    /// Parses `{ item; ...; item }` with layout. Errors inside an item skip
    /// to the next item.
    fn block<T>(&mut self, mut item: impl FnMut(&mut Parser) -> PResult<T>) -> Vec<T> {
        let mut out = Vec::new();
        match self.open_block() {
            Block::Empty => {}
            Block::Explicit => loop {
                while self.eat(&Tok::Semi) {}
                if self.eat(&Tok::RBrace) {
                    self.stack.pop();
                    break;
                }
                if self.at(&Tok::Eof) {
                    let _ = self.expected::<()>("`}`");
                    self.stack.pop();
                    break;
                }
                match item(self) {
                    Ok(x) => out.push(x),
                    Err(()) => self.skip_item(),
                }
                if self.eat(&Tok::Semi) {
                    continue;
                }
                if self.eat(&Tok::RBrace) {
                    self.stack.pop();
                    break;
                }
                let _ = self.expected::<()>("`;` or `}`");
                self.skip_item();
                if self.eat(&Tok::RBrace) {
                    self.stack.pop();
                    break;
                }
                if self.at(&Tok::Eof) {
                    self.stack.pop();
                    break;
                }
            },
            Block::Implicit => {
                let depth = self.stack.len();
                loop {
                    while matches!(self.cur(), Tok::VSemi | Tok::Semi) {
                        self.bump();
                    }
                    if self.at(&Tok::VRBrace) {
                        self.bump();
                        break;
                    }
                    if !can_start_item(&self.cur()) {
                        // parse-error(t) before any item.
                        self.stack.truncate(depth - 1);
                        break;
                    }
                    let before = self.pos;
                    match item(self) {
                        Ok(x) => out.push(x),
                        Err(()) => {
                            self.skip_item();
                            if self.pos == before
                                && !matches!(self.cur(), Tok::VSemi | Tok::VRBrace)
                            {
                                // Nothing could be parsed: parse-error(t).
                                self.stack.truncate(depth - 1);
                                break;
                            }
                        }
                    }
                    // Inner blocks closed by parse-error(t) may have left
                    // their contexts; keep the stack consistent.
                    if self.stack.len() < depth {
                        break;
                    }
                    match self.cur() {
                        Tok::VSemi | Tok::Semi => continue,
                        Tok::VRBrace => {
                            self.bump();
                            break;
                        }
                        _ => {
                            // parse-error(t): the token cannot continue the
                            // block, so the implicit block ends here.
                            self.stack.truncate(depth - 1);
                            break;
                        }
                    }
                }
            }
        }
        out
    }

    /// Skips to the end of the current block item.
    fn skip_item(&mut self) {
        let depth = self.stack.len();
        let mut nest = 0i32;
        loop {
            match self.cur() {
                Tok::Eof => return,
                Tok::VSemi | Tok::VRBrace if self.stack.len() <= depth => return,
                Tok::Semi | Tok::RBrace if nest == 0 && self.stack.len() <= depth => return,
                Tok::LParen | Tok::LBracket | Tok::LBrace => nest += 1,
                Tok::RParen | Tok::RBracket | Tok::RBrace => nest -= 1,
                _ => {}
            }
            let before = (self.pos, self.stack.len(), self.semi_done);
            self.bump();
            if (self.pos, self.stack.len(), self.semi_done) == before {
                return;
            }
        }
    }

    // ---- names ----

    fn varid(&mut self) -> PResult<Ident> {
        match self.cur() {
            Tok::VarId(None, n) => {
                let span = self.span();
                self.bump();
                Ok(Ident { name: n, span })
            }
            _ => self.expected("a variable name"),
        }
    }

    fn conid(&mut self) -> PResult<Ident> {
        match self.cur() {
            Tok::ConId(None, n) => {
                let span = self.span();
                self.bump();
                Ok(Ident { name: n, span })
            }
            _ => self.expected("a constructor or type name"),
        }
    }

    /// A module name `A.B.C` (lexed as a qualified constructor).
    fn modid(&mut self) -> PResult<Ident> {
        match self.cur() {
            Tok::ConId(q, n) => {
                let span = self.span();
                self.bump();
                let name = match q {
                    Some(q) => format!("{q}.{n}"),
                    None => n,
                };
                Ok(Ident { name, span })
            }
            _ => self.expected("a module name"),
        }
    }

    /// `var` or `( varsym )`; also constructors when `con` is set.
    fn var_or_parens_op(&mut self, con: bool) -> PResult<Ident> {
        match self.cur() {
            Tok::VarId(None, n) => {
                let span = self.span();
                self.bump();
                Ok(Ident { name: n, span })
            }
            Tok::ConId(None, n) if con => {
                let span = self.span();
                self.bump();
                Ok(Ident { name: n, span })
            }
            Tok::LParen => {
                let start = self.span();
                self.bump();
                let name = match self.cur() {
                    Tok::VarSym(None, s) => s,
                    Tok::ConSym(None, s) if con => s,
                    _ => return self.expected("an operator"),
                };
                self.bump();
                self.expect(&Tok::RParen)?;
                Ok(Ident {
                    name,
                    span: start.to(self.prev_span()),
                })
            }
            _ => self.expected("a name"),
        }
    }

    /// An operator in infix position: a symbol or a back-quoted name.
    fn qop(&self) -> Option<(QName, usize)> {
        let t = self.real();
        if matches!(self.cur(), Tok::VSemi | Tok::VRBrace) {
            return None;
        }
        match &t.tok {
            Tok::VarSym(q, s) | Tok::ConSym(q, s) => Some((
                QName {
                    qual: q.clone(),
                    name: s.clone(),
                    span: t.span,
                },
                1,
            )),
            Tok::Backtick => {
                let n = &self.toks[(self.pos + 1).min(self.toks.len() - 1)];
                let close = &self.toks[(self.pos + 2).min(self.toks.len() - 1)];
                match (&n.tok, &close.tok) {
                    (Tok::VarId(q, s) | Tok::ConId(q, s), Tok::Backtick) => Some((
                        QName {
                            qual: q.clone(),
                            name: s.clone(),
                            span: t.span.to(close.span),
                        },
                        3,
                    )),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn bump_n(&mut self, n: usize) {
        for _ in 0..n {
            self.bump();
        }
    }

    // ---- module ----

    pub fn module(&mut self, extensions: Vec<(String, Span)>, defaults: &[&str]) -> Module {
        let on = |x: &str| defaults.contains(&x) || extensions.iter().any(|(e, _)| e == x);
        self.strict_data = on("StrictData") || on("Strict");
        self.strict = on("Strict");
        self.borrow_sugar = on("CirkaBorrow") || on("CirkaOwnership");
        self.region_sugar = on("CirkaRegions") || on("CirkaOwnership");
        self.extern_on = on("CirkaExtern") || on("CirkaOwnership");
        self.type_ops = on("TypeOperators") || on("DataKinds");
        self.star_op = on("NoStarIsType");
        let start = self.span();
        let mut name = None;
        let mut exports = None;
        if self.at_kw(Kw::Module) {
            self.bump();
            if let Ok(n) = self.modid() {
                name = Some(n);
            }
            if self.at(&Tok::LParen) {
                exports = self.exports().ok();
            }
            if self.expect(&Tok::Kw(Kw::Where)).is_err() {
                self.skip_to_where();
            }
        }
        let mut imports = Vec::new();
        let mut decls = Vec::new();
        let items = self.block(|p| {
            if p.at_kw(Kw::Import) {
                p.import().map(TopItem::Import)
            } else {
                p.topdecl().map(TopItem::Decl)
            }
        });
        for it in items {
            match it {
                TopItem::Import(i) => imports.push(i),
                TopItem::Decl(d) => decls.extend(d),
            }
        }
        if !self.at(&Tok::Eof) {
            let _ = self.expected::<()>("a declaration");
        }
        Module {
            name,
            exports,
            imports,
            decls,
            extensions,
            span: start.to(self.prev_span()),
        }
    }

    fn skip_to_where(&mut self) {
        while !matches!(self.real().tok, Tok::Eof | Tok::Kw(Kw::Where)) {
            self.pos += 1;
        }
        if self.real().tok == Tok::Kw(Kw::Where) {
            self.pos += 1;
        }
    }

    fn exports(&mut self) -> PResult<Vec<Export>> {
        self.expect(&Tok::LParen)?;
        let mut out = Vec::new();
        loop {
            if self.eat(&Tok::RParen) {
                break;
            }
            if self.eat_kw(Kw::Module) {
                out.push(Export::Module(self.modid()?));
            } else if self.eat_kw(Kw::Type) {
                // ExplicitNamespaces: `type (++)`, `type T`.
                let qn = self.type_item_name()?;
                let items = self.item_list()?;
                out.push(Export::Thing(qn, items));
            } else {
                match self.cur() {
                    Tok::ConId(q, n) => {
                        let span = self.span();
                        self.bump();
                        let items = self.item_list()?;
                        out.push(Export::Thing(
                            QName {
                                qual: q,
                                name: n,
                                span,
                            },
                            items,
                        ));
                    }
                    Tok::VarId(q, n) => {
                        let span = self.span();
                        self.bump();
                        out.push(Export::Var(QName {
                            qual: q,
                            name: n,
                            span,
                        }));
                    }
                    Tok::LParen => {
                        let start = self.span();
                        self.bump();
                        let (q, n, con) = match self.cur() {
                            Tok::VarSym(q, s) => (q, s, false),
                            Tok::ConSym(q, s) => (q, s, true),
                            _ => return self.expected("an operator"),
                        };
                        self.bump();
                        self.expect(&Tok::RParen)?;
                        let qn = QName {
                            qual: q,
                            name: n,
                            span: start.to(self.prev_span()),
                        };
                        if con {
                            let items = self.item_list()?;
                            out.push(Export::Thing(qn, items));
                        } else {
                            out.push(Export::Var(qn));
                        }
                    }
                    _ => return self.expected("an export"),
                }
            }
            if !self.eat(&Tok::Comma) {
                self.expect(&Tok::RParen)?;
                break;
            }
        }
        Ok(out)
    }

    /// The name after `type` in an export or import item: `T` or `(op)`.
    fn type_item_name(&mut self) -> PResult<QName> {
        let start = self.span();
        match self.cur() {
            Tok::ConId(q, n) => {
                self.bump();
                Ok(QName {
                    qual: q,
                    name: n,
                    span: start,
                })
            }
            Tok::LParen => {
                self.bump();
                let (q, n) = match self.cur() {
                    Tok::VarSym(q, s) | Tok::ConSym(q, s) => (q, s),
                    _ => return self.expected("an operator"),
                };
                self.bump();
                self.expect(&Tok::RParen)?;
                Ok(QName {
                    qual: q,
                    name: n,
                    span: start.to(self.prev_span()),
                })
            }
            _ => self.expected("a type name"),
        }
    }

    /// `(..)` or `(a, B, (+))` after a type or class name.
    fn item_list(&mut self) -> PResult<Option<ItemList>> {
        if !self.at(&Tok::LParen) {
            return Ok(None);
        }
        self.bump();
        if self.eat(&Tok::DotDot) {
            self.expect(&Tok::RParen)?;
            return Ok(Some(ItemList::All));
        }
        let mut items = Vec::new();
        while !self.eat(&Tok::RParen) {
            items.push(self.var_or_parens_op(true)?);
            if !self.eat(&Tok::Comma) {
                self.expect(&Tok::RParen)?;
                break;
            }
        }
        Ok(Some(ItemList::Some(items)))
    }

    fn import(&mut self) -> PResult<Import> {
        let start = self.span();
        self.bump();
        let special = |p: &Parser, s: &str| matches!(p.cur(), Tok::VarId(None, ref n) if n == s);
        let mut qualified = false;
        if special(self, "qualified") {
            self.bump();
            qualified = true;
        }
        let module = self.modid()?;
        // `import M qualified` (ImportQualifiedPost) is not Haskell 2010.
        let mut alias = None;
        if special(self, "as") {
            self.bump();
            alias = Some(self.modid()?);
        }
        let mut hiding = false;
        if special(self, "hiding") {
            self.bump();
            hiding = true;
        }
        let mut items = None;
        if self.at(&Tok::LParen) {
            self.bump();
            let mut v = Vec::new();
            loop {
                if self.eat(&Tok::RParen) {
                    break;
                }
                match self.cur() {
                    Tok::Kw(Kw::Type) => {
                        // ExplicitNamespaces: `type (++)`, `type T`.
                        self.bump();
                        let q = self.type_item_name()?;
                        let l = self.item_list()?;
                        v.push(ImportItem::Thing(
                            Ident {
                                name: q.name,
                                span: q.span,
                            },
                            l,
                        ));
                    }
                    Tok::ConId(None, _) => {
                        let n = self.conid()?;
                        let l = self.item_list()?;
                        v.push(ImportItem::Thing(n, l));
                    }
                    Tok::LParen if matches!(self.peek_real(1), Tok::ConSym(..)) => {
                        let n = self.var_or_parens_op(true)?;
                        let l = self.item_list()?;
                        v.push(ImportItem::Thing(n, l));
                    }
                    _ => v.push(ImportItem::Var(self.var_or_parens_op(false)?)),
                }
                if !self.eat(&Tok::Comma) {
                    self.expect(&Tok::RParen)?;
                    break;
                }
            }
            items = Some(v);
        }
        Ok(Import {
            module,
            qualified,
            alias,
            hiding,
            items,
            span: start.to(self.prev_span()),
        })
    }

    // ---- declarations ----

    fn topdecl(&mut self) -> PResult<Vec<Decl>> {
        let start = self.span();
        match self.cur() {
            Tok::Kw(Kw::Data) | Tok::Kw(Kw::Newtype) => {
                let newtype = self.at_kw(Kw::Newtype);
                self.bump();
                // TypeFamilies (FEAT-0141): `data family`, `data instance`.
                if !newtype && self.at_family() {
                    self.bump();
                    return Ok(vec![Decl::Family(self.family_head(true, start)?)]);
                }
                if self.eat_kw(Kw::Instance) {
                    return Ok(vec![Decl::DataInst(self.data_inst(newtype, start)?)]);
                }
                Ok(vec![Decl::Data(self.data_decl(newtype, start)?)])
            }
            Tok::Kw(Kw::Type) => {
                self.bump();
                // TypeFamilies (FEAT-0141): `type family`, `type instance`.
                if self.at_family() {
                    self.bump();
                    return Ok(vec![Decl::Family(self.type_family(start)?)]);
                }
                if self.eat_kw(Kw::Instance) {
                    return Ok(vec![Decl::TyInst(self.tyfam_eqn()?)]);
                }
                let (name, params) = if matches!(self.cur(), Tok::ConId(None, _)) {
                    let name = self.conid()?;
                    if self.eat(&Tok::DColon) {
                        // StandaloneKindSignatures: `type T :: k`.
                        let k = self.kind_sig()?;
                        return Ok(vec![Decl::KindSig(name, k, start.to(self.prev_span()))]);
                    }
                    (name, self.tyvars())
                } else {
                    // An operator synonym `type a ~> b = ..` or `type (~>) a b
                    // = ..` (TypeOperators).
                    let head = self.optype()?;
                    let Some((op, args)) = decl_head(&head) else {
                        return self.expected("a type name");
                    };
                    let mut ps = Vec::new();
                    for a in args {
                        match tyvar_binder(a) {
                            Some((v, _)) => ps.push(v),
                            None => return self.expected("a type variable"),
                        }
                    }
                    (
                        Ident {
                            name: op.name,
                            span: op.span,
                        },
                        ps,
                    )
                };
                self.expect(&Tok::Equals)?;
                let ty = self.ty()?;
                Ok(vec![Decl::TypeSyn(
                    name,
                    params,
                    ty,
                    start.to(self.prev_span()),
                )])
            }
            Tok::Kw(Kw::Class) => {
                self.bump();
                let (context, head) = self.context_and_head()?;
                let (name, params, param_kinds) = match head.kind {
                    TypeKind::App(..) | TypeKind::Con(_) | TypeKind::OpSeq(_) => {
                        let Some((c, args)) = decl_head(&head) else {
                            return self.expected("a class name");
                        };
                        let mut ps = Vec::new();
                        let mut pks = Vec::new();
                        for a in args {
                            match tyvar_binder(a) {
                                Some((v, k)) => {
                                    ps.push(v);
                                    pks.push(k);
                                }
                                None => {
                                    self.error_at(
                                        a.span,
                                        "class parameters must be type variables".into(),
                                        "expected a type variable".into(),
                                    );
                                    return Err(());
                                }
                            }
                        }
                        (
                            Ident {
                                name: c.name.clone(),
                                span: c.span,
                            },
                            ps,
                            pks,
                        )
                    }
                    _ => return self.expected("a class name"),
                };
                // FunctionalDependencies: `| a b -> c, c -> a`.
                let mut fundeps = Vec::new();
                if self.eat(&Tok::Bar) {
                    loop {
                        let fstart = self.span();
                        let from = self.tyvars();
                        self.expect(&Tok::RArrow)?;
                        let to = self.tyvars();
                        fundeps.push(FunDep {
                            from,
                            to,
                            span: fstart.to(self.prev_span()),
                        });
                        if !self.eat(&Tok::Comma) {
                            break;
                        }
                    }
                }
                let decls = if self.eat_kw(Kw::Where) {
                    self.block(|p| p.class_item())
                        .into_iter()
                        .flatten()
                        .collect()
                } else {
                    Vec::new()
                };
                Ok(vec![Decl::Class(ClassDecl {
                    context,
                    name,
                    params,
                    param_kinds,
                    fundeps,
                    decls,
                    span: start.to(self.prev_span()),
                })])
            }
            Tok::Kw(Kw::Instance) => {
                self.bump();
                let (context, head) = self.context_and_head()?;
                let Some((class, args)) = decl_head(&head) else {
                    return self.expected("a class name");
                };
                let decls = if self.eat_kw(Kw::Where) {
                    self.block(|p| p.instance_item())
                        .into_iter()
                        .flatten()
                        .collect()
                } else {
                    Vec::new()
                };
                Ok(vec![Decl::Instance(InstDecl {
                    context,
                    class,
                    types: args.into_iter().cloned().collect(),
                    decls,
                    span: start.to(self.prev_span()),
                })])
            }
            Tok::Kw(Kw::Default) => {
                self.bump();
                self.expect(&Tok::LParen)?;
                let mut tys = Vec::new();
                while !self.eat(&Tok::RParen) {
                    tys.push(self.ty()?);
                    if !self.eat(&Tok::Comma) {
                        self.expect(&Tok::RParen)?;
                        break;
                    }
                }
                Ok(vec![Decl::Default(tys, start.to(self.prev_span()))])
            }
            Tok::Kw(Kw::Foreign) => {
                self.bump();
                let import = match self.cur() {
                    Tok::Kw(Kw::Import) => true,
                    Tok::VarId(None, ref s) if s == "export" => false,
                    _ => return self.expected("`import` or `export`"),
                };
                self.bump();
                let callconv = self.varid()?;
                if matches!(self.cur(), Tok::VarId(None, ref s) if s == "safe" || s == "unsafe") {
                    self.bump();
                }
                let entity = match self.cur() {
                    Tok::Str(s) => {
                        self.bump();
                        Some(s.to_string_lossy())
                    }
                    _ => None,
                };
                let name = self.var_or_parens_op(false)?;
                self.expect(&Tok::DColon)?;
                let ty = self.ty()?;
                Ok(vec![Decl::Foreign(ForeignDecl {
                    import,
                    callconv,
                    entity,
                    name,
                    ty,
                    span: start.to(self.prev_span()),
                    ext: None,
                })])
            }
            Tok::VarId(None, ref s)
                if s == "extern" && self.extern_on && matches!(self.peek_real(1), Tok::Str(_)) =>
            {
                self.extern_block()
            }
            _ => self.decl(),
        }
    }

    /// `extern "C" [link "lib"] where` and a block of opaque types
    /// (`type T`) and C functions (`f, g :: t [free with h]`) (CirkaExtern,
    /// 08-ffi.md §7.4): `data T` and `foreign import ccall` declarations
    /// marked with the block.
    fn extern_block(&mut self) -> PResult<Vec<Decl>> {
        let start = self.span();
        self.bump();
        let conv_span = self.span();
        let Tok::Str(conv) = self.cur() else {
            return self.expected("a calling convention (`\"C\"`)");
        };
        self.bump();
        if conv.as_str() != Some("C") {
            self.error_code(
                "E0619",
                conv_span,
                format!("unsupported calling convention `{conv:?}` of an extern block"),
                "only `\"C\"` is supported".into(),
            );
        }
        let mut link = None;
        if matches!(self.cur(), Tok::VarId(None, ref s) if s == "link") {
            self.bump();
            let Tok::Str(l) = self.cur() else {
                return self.expected("a library name (`link \"name\"`)");
            };
            self.bump();
            link = Some(l.to_string_lossy());
        }
        if !self.eat_kw(Kw::Where) {
            return self.expected("`where`");
        }
        let block = self.extern_count;
        self.extern_count += 1;
        let items = self.block(|p| p.extern_item());
        let opaque: Vec<String> = items
            .iter()
            .filter_map(|i| match i {
                ExternItem::Opaque(n, _) => Some(n.name.clone()),
                ExternItem::Fun(..) => None,
            })
            .collect();
        let mut out = Vec::new();
        for item in items {
            match item {
                ExternItem::Opaque(name, span) => out.push(Decl::Data(DataDecl {
                    newtype: false,
                    context: Vec::new(),
                    name,
                    params: Vec::new(),
                    param_kinds: Vec::new(),
                    cons: Vec::new(),
                    deriving: Vec::new(),
                    span,
                    kind_sig: None,
                    gadt_syntax: false,
                })),
                ExternItem::Fun(names, ty, free_with, span) => {
                    for name in names {
                        out.push(Decl::Foreign(ForeignDecl {
                            import: true,
                            callconv: Ident {
                                name: "ccall".into(),
                                span: start,
                            },
                            entity: Some(name.name.clone()),
                            name,
                            ty: ty.clone(),
                            span,
                            ext: Some(ExternAttrs {
                                block,
                                link: link.clone(),
                                free_with: free_with.clone(),
                                opaque: opaque.clone(),
                            }),
                        }));
                    }
                }
            }
        }
        Ok(out)
    }

    fn extern_item(&mut self) -> PResult<ExternItem> {
        let start = self.span();
        if self.eat_kw(Kw::Type) {
            let name = self.conid()?;
            return Ok(ExternItem::Opaque(name, start.to(self.prev_span())));
        }
        let mut names = vec![self.var_or_parens_op(false)?];
        while self.eat(&Tok::Comma) {
            names.push(self.var_or_parens_op(false)?);
        }
        self.expect(&Tok::DColon)?;
        self.extern_sig = true;
        let ty = self.ty();
        self.extern_sig = false;
        let ty = ty?;
        let free_with = if self.at_free_with() {
            self.bump();
            self.bump();
            Some(self.varid()?)
        } else {
            None
        };
        Ok(ExternItem::Fun(
            names,
            ty,
            free_with,
            start.to(self.prev_span()),
        ))
    }

    /// `free with` after the type of an extern block's function.
    fn at_free_with(&self) -> bool {
        matches!(self.cur(), Tok::VarId(None, ref s) if s == "free")
            && matches!(self.peek_real(1), Tok::VarId(None, s) if s == "with")
    }

    fn decls_block(&mut self) -> Vec<Decl> {
        self.block(|p| p.decl()).into_iter().flatten().collect()
    }

    /// The declarations of a `let` or `where`.
    fn local_decls_block(&mut self) -> Vec<Decl> {
        self.local_depth += 1;
        let ds = self.decls_block();
        self.local_depth -= 1;
        ds
    }

    /// Under `Strict`, a pattern without `!` or `~` is strict.
    fn strict_pat(&self, p: Pat) -> Pat {
        if !self.strict || matches!(p.kind, PatKind::Bang(_) | PatKind::Lazy(_)) {
            return p;
        }
        let span = p.span;
        Pat {
            kind: PatKind::Bang(Box::new(p)),
            span,
        }
    }

    /// `Strict` applied to a declaration: strict arguments, and strict
    /// local variable bindings (`x = e` is `!x = e`).
    fn strict_decl(&self, d: Decl) -> Decl {
        if !self.strict {
            return d;
        }
        match d {
            Decl::Fun(f, args, rhs, sp) if args.is_empty() && self.local_depth > 0 => {
                let v = Pat {
                    kind: PatKind::Var(f.clone()),
                    span: f.span,
                };
                Decl::PatBind(self.strict_pat(v), rhs, sp)
            }
            Decl::Fun(f, args, rhs, sp) => Decl::Fun(
                f,
                args.into_iter().map(|a| self.strict_pat(a)).collect(),
                rhs,
                sp,
            ),
            Decl::PatBind(p, rhs, sp) if self.local_depth > 0 => {
                Decl::PatBind(self.strict_pat(p), rhs, sp)
            }
            d => d,
        }
    }

    /// Type variable binders; `(v :: k)` binders drop their kind.
    fn tyvars(&mut self) -> Vec<Ident> {
        self.tyvars_kinded().into_iter().map(|(v, _)| v).collect()
    }

    /// Type variable binders, each with an optional kind `(v :: k)`.
    fn tyvars_kinded(&mut self) -> Vec<(Ident, Option<KindSig>)> {
        let mut v = Vec::new();
        loop {
            match self.cur() {
                Tok::VarId(None, n) => {
                    v.push((
                        Ident {
                            name: n,
                            span: self.span(),
                        },
                        None,
                    ));
                    self.bump();
                }
                Tok::LParen
                    if matches!(self.peek_real(1), Tok::VarId(None, _))
                        && self.peek_real(2) == &Tok::DColon =>
                {
                    self.bump();
                    let Tok::VarId(None, n) = self.cur() else {
                        unreachable!()
                    };
                    let id = Ident {
                        name: n,
                        span: self.span(),
                    };
                    self.bump();
                    self.bump();
                    match self.kind_sig() {
                        Ok(k) if self.eat(&Tok::RParen) => v.push((id, Some(k))),
                        _ => break,
                    }
                }
                _ => break,
            }
        }
        v
    }

    /// A kind (KindSignatures; with DataKinds and PolyKinds, FEAT-0142):
    /// `*`, `Type`, `Constraint`, a kind variable `k`, a data type `Nat`
    /// (applied: `Maybe k`), `[k]`, `(k1, k2)`, `k -> k`.
    fn kind_sig(&mut self) -> PResult<KindSig> {
        let a = self.bkind()?;
        if self.eat(&Tok::RArrow) {
            let r = self.kind_sig()?;
            return Ok(KindSig::Arrow(Box::new(a), Box::new(r)));
        }
        Ok(a)
    }

    fn bkind(&mut self) -> PResult<KindSig> {
        let mut k = self.akind()?;
        while matches!(
            self.cur(),
            Tok::VarId(None, _) | Tok::ConId(..) | Tok::LParen | Tok::LBracket
        ) || self.at_varsym("*")
        {
            let a = self.akind()?;
            k = KindSig::App(Box::new(k), Box::new(a));
        }
        Ok(k)
    }

    fn akind(&mut self) -> PResult<KindSig> {
        let start = self.span();
        match self.cur() {
            Tok::VarSym(None, ref s) if s == "*" => {
                self.bump();
                Ok(KindSig::Star)
            }
            Tok::ConId(_, ref n) if n == "Type" => {
                self.bump();
                Ok(KindSig::Star)
            }
            Tok::ConId(_, ref n) if n == "LType" => {
                self.bump();
                Ok(KindSig::LType)
            }
            Tok::ConId(_, ref n) if n == "Constraint" => {
                self.bump();
                Ok(KindSig::Constraint)
            }
            Tok::ConId(q, n) => {
                self.bump();
                Ok(KindSig::Con(QName {
                    qual: q,
                    name: n,
                    span: start,
                }))
            }
            Tok::VarId(None, v) if v != "forall" => {
                self.bump();
                Ok(KindSig::Var(v))
            }
            Tok::LBracket => {
                self.bump();
                if self.eat(&Tok::RBracket) {
                    return Ok(KindSig::Con(QName::unqual(
                        "[]",
                        start.to(self.prev_span()),
                    )));
                }
                let k = self.kind_sig()?;
                self.expect(&Tok::RBracket)?;
                Ok(KindSig::List(Box::new(k)))
            }
            Tok::LParen => {
                self.bump();
                if self.eat(&Tok::RParen) {
                    return Ok(KindSig::Con(QName::unqual(
                        "()",
                        start.to(self.prev_span()),
                    )));
                }
                let k = self.kind_sig()?;
                if !self.at(&Tok::Comma) {
                    self.expect(&Tok::RParen)?;
                    return Ok(k);
                }
                let mut ks = vec![k];
                while self.eat(&Tok::Comma) {
                    ks.push(self.kind_sig()?);
                }
                self.expect(&Tok::RParen)?;
                Ok(KindSig::Tuple(ks))
            }
            _ => self.expected("a kind (`*`, `Type`, a kind variable or `k -> k`)"),
        }
    }

    fn data_decl(&mut self, newtype: bool, start: Span) -> PResult<DataDecl> {
        let (context, head) = self.context_and_head()?;
        let Some((c, args)) = decl_head(&head) else {
            return self.expected("a type name");
        };
        let name = Ident {
            name: c.name.clone(),
            span: c.span,
        };
        let mut params = Vec::new();
        let mut param_kinds = Vec::new();
        for a in args {
            match tyvar_binder(a) {
                Some((v, k)) => {
                    params.push(v);
                    param_kinds.push(k);
                }
                None => {
                    self.error_at(
                        a.span,
                        "type parameters must be type variables".into(),
                        "expected a type variable".into(),
                    );
                    return Err(());
                }
            }
        }
        self.data_body(newtype, context, name, params, param_kinds, start)
    }

    /// The part of a data declaration after its head: the kind, the
    /// constructors and `deriving`.
    fn data_body(
        &mut self,
        newtype: bool,
        context: Vec<Constraint>,
        name: Ident,
        params: Vec<Ident>,
        param_kinds: Vec<Option<KindSig>>,
        start: Span,
    ) -> PResult<DataDecl> {
        // `data T :: Type -> Type where` (a kind after the head).
        let kind_sig = if self.eat(&Tok::DColon) {
            Some(self.kind_sig()?)
        } else {
            None
        };
        let mut cons = Vec::new();
        // GADT syntax: `where` and a block of constructor signatures. The
        // block closes before `deriving` (it cannot start an item).
        let gadt_syntax = self.eat_kw(Kw::Where);
        if gadt_syntax {
            cons = self
                .block(|p| p.gadt_con_sig())
                .into_iter()
                .flatten()
                .collect();
        } else if self.eat(&Tok::Equals) {
            loop {
                cons.push(self.con_decl()?);
                if !self.eat(&Tok::Bar) {
                    break;
                }
            }
        }
        let mut deriving = Vec::new();
        if self.eat_kw(Kw::Deriving) {
            let one = |p: &mut Parser| -> PResult<QName> {
                match p.cur() {
                    Tok::ConId(q, n) => {
                        let span = p.span();
                        p.bump();
                        Ok(QName {
                            qual: q,
                            name: n,
                            span,
                        })
                    }
                    _ => p.expected("a class name"),
                }
            };
            if self.eat(&Tok::LParen) {
                while !self.eat(&Tok::RParen) {
                    deriving.push(one(self)?);
                    if !self.eat(&Tok::Comma) {
                        self.expect(&Tok::RParen)?;
                        break;
                    }
                }
            } else {
                deriving.push(one(self)?);
            }
        }
        Ok(DataDecl {
            newtype,
            context,
            name,
            params,
            param_kinds,
            cons,
            deriving,
            span: start.to(self.prev_span()),
            kind_sig,
            gadt_syntax,
        })
    }

    /// At the contextual keyword `family` (after `type` or `data`).
    fn at_family(&self) -> bool {
        matches!(self.cur(), Tok::VarId(None, ref s) if s == "family")
    }

    /// The head of a family after `type family` / `data family` (or of an
    /// associated family): `F a (b :: k) [:: k]`.
    fn family_head(&mut self, data: bool, start: Span) -> PResult<FamilyDecl> {
        let (name, params, param_kinds): (Ident, Vec<Ident>, Vec<Option<KindSig>>) =
            if matches!(self.cur(), Tok::ConId(None, _)) {
                let name = self.conid()?;
                let (ps, ks) = self.tyvars_kinded().into_iter().unzip();
                (name, ps, ks)
            } else if self.at(&Tok::LParen)
                && matches!(
                    self.peek_real(1),
                    Tok::ConSym(None, _) | Tok::VarSym(None, _)
                )
                && self.peek_real(2) == &Tok::RParen
            {
                // `type family (++) xs ys` (TypeOperators).
                let name = self.var_or_parens_op(true)?;
                let (ps, ks) = self.tyvars_kinded().into_iter().unzip();
                (name, ps, ks)
            } else {
                // `type family xs ++ ys`, `type family (a :: k) + (b :: k)`.
                let mut bs = self.tyvars_kinded();
                let op = match self.type_op() {
                    Some((op, n)) if bs.len() == 1 && !op.name.starts_with('\'') => {
                        self.bump_n(n);
                        op
                    }
                    _ => return self.expected("a type family name"),
                };
                let r = self.tyvars_kinded();
                if r.len() != 1 {
                    return self.expected("a type variable");
                }
                bs.extend(r);
                let (ps, ks) = bs.into_iter().unzip();
                (
                    Ident {
                        name: op.name,
                        span: op.span,
                    },
                    ps,
                    ks,
                )
            };
        let kind_sig = if self.eat(&Tok::DColon) {
            Some(self.kind_sig()?)
        } else {
            None
        };
        Ok(FamilyDecl {
            data,
            name,
            params,
            param_kinds,
            kind_sig,
            closed: None,
            span: start.to(self.prev_span()),
        })
    }

    /// A type family after `type family`: open, or closed with `where` and
    /// its equations.
    fn type_family(&mut self, start: Span) -> PResult<FamilyDecl> {
        let mut f = self.family_head(false, start)?;
        if self.eat_kw(Kw::Where) {
            f.closed = Some(self.block(|p| p.tyfam_eqn()));
            f.span = start.to(self.prev_span());
        }
        Ok(f)
    }

    /// An equation of a type family: `F t1 .. tn = s`.
    fn tyfam_eqn(&mut self) -> PResult<TyFamEqn> {
        let start = self.span();
        let lhs = self.optype()?;
        let Some((family, args)) = decl_head(&lhs) else {
            return self.expected("a type family name");
        };
        let args = args.into_iter().cloned().collect();
        self.expect(&Tok::Equals)?;
        let rhs = self.ty()?;
        Ok(TyFamEqn {
            family,
            args,
            rhs,
            span: start.to(self.prev_span()),
        })
    }

    /// A data instance after `data instance` / `newtype instance` (or
    /// `data` / `newtype` in an instance body): `D t1 .. tn = cons`.
    fn data_inst(&mut self, newtype: bool, start: Span) -> PResult<DataInstDecl> {
        let (context, head) = self.context_and_head()?;
        let Some((c, args)) = decl_head(&head) else {
            return self.expected("a data family name");
        };
        let family = c.clone();
        let args = args.into_iter().cloned().collect();
        let name = Ident {
            name: c.name.clone(),
            span: c.span,
        };
        let data = self.data_body(newtype, context, name, Vec::new(), Vec::new(), start)?;
        Ok(DataInstDecl { family, args, data })
    }

    /// An item of a class body: an associated family (`type F a :: k`,
    /// `data D a`, also with `family`), an associated type default
    /// (`type F a = s`, also `type instance`), or a declaration.
    fn class_item(&mut self) -> PResult<Vec<Decl>> {
        let start = self.span();
        if self.eat_kw(Kw::Data) {
            if self.at_family() {
                self.bump();
            }
            return Ok(vec![Decl::Family(self.family_head(true, start)?)]);
        }
        if !self.at_kw(Kw::Type) {
            return self.decl();
        }
        self.bump();
        if self.eat_kw(Kw::Instance) {
            return Ok(vec![Decl::TyInst(self.tyfam_eqn()?)]);
        }
        if self.at_family() {
            self.bump();
            return Ok(vec![Decl::Family(self.family_head(false, start)?)]);
        }
        // `type F a = s` is a default, `type F a [:: k]` a family.
        if let Some(e) = self.attempt(|p| p.tyfam_eqn()) {
            return Ok(vec![Decl::TyInst(e)]);
        }
        Ok(vec![Decl::Family(self.family_head(false, start)?)])
    }

    /// An item of an instance body: an associated type instance
    /// (`type F t = s`, also `type instance`), an associated data instance
    /// (`data D t = ..`, `newtype D t = ..`, also with `instance`), or a
    /// declaration.
    fn instance_item(&mut self) -> PResult<Vec<Decl>> {
        let start = self.span();
        if self.eat_kw(Kw::Type) {
            self.eat_kw(Kw::Instance);
            return Ok(vec![Decl::TyInst(self.tyfam_eqn()?)]);
        }
        if self.at_kw(Kw::Data) || self.at_kw(Kw::Newtype) {
            let newtype = self.at_kw(Kw::Newtype);
            self.bump();
            self.eat_kw(Kw::Instance);
            return Ok(vec![Decl::DataInst(self.data_inst(newtype, start)?)]);
        }
        self.decl()
    }

    /// A strictness annotation of a constructor field: `!` (strict), `~`
    /// (lazy) or none (strict under `StrictData`).
    fn field_strictness(&mut self) -> Option<bool> {
        if self.at_varsym("!") {
            self.bump();
            Some(true)
        } else if self.at(&Tok::Tilde) {
            self.bump();
            Some(false)
        } else {
            None
        }
    }

    fn strict_atype(&mut self) -> PResult<(Type, bool)> {
        let s = self.field_strictness();
        Ok((self.atype()?, s.unwrap_or(self.strict_data)))
    }

    fn at_atype_start(&self) -> bool {
        matches!(
            self.cur(),
            Tok::VarId(None, _) | Tok::ConId(..) | Tok::LParen | Tok::LBracket
        ) || self.at_varsym("!")
            || self.at(&Tok::Tilde)
    }

    /// A constructor in H98 syntax, with an optional `forall vs.` and
    /// context (ExistentialQuantification): `forall a. Show a => MkT a`.
    fn con_decl(&mut self) -> PResult<ConDecl> {
        let start = self.span();
        let forall = self.forall_binders()?;
        let context = self.con_context()?;
        let (name, fields, infix) = self.con_body()?;
        Ok(ConDecl {
            name,
            forall,
            context,
            fields,
            result: None,
            infix,
            span: start.to(self.prev_span()),
        })
    }

    /// The fields of a record constructor, from `{` to `}`:
    /// `{ f1, f2 :: T, g :: !U }`.
    fn record_fields(&mut self) -> PResult<Vec<(Vec<Ident>, Type, bool)>> {
        self.expect(&Tok::LBrace)?;
        let mut fields = Vec::new();
        while !self.eat(&Tok::RBrace) {
            let mut names = vec![self.var_or_parens_op(false)?];
            while self.eat(&Tok::Comma) {
                names.push(self.var_or_parens_op(false)?);
            }
            self.expect(&Tok::DColon)?;
            let (ty, strict) = match self.field_strictness() {
                Some(s) => (self.atype()?, s),
                None => (self.ty()?, self.strict_data),
            };
            fields.push((names, ty, strict));
            if !self.eat(&Tok::Comma) {
                self.expect(&Tok::RBrace)?;
                break;
            }
        }
        Ok(fields)
    }

    /// An optional `forall vs .` (of a signature or a constructor).
    fn forall_binders(&mut self) -> PResult<Option<Vec<TyVarBinder>>> {
        if !matches!(self.cur(), Tok::VarId(None, ref s) if s == "forall") {
            return Ok(None);
        }
        self.bump();
        let vs = self.tyvars_kinded();
        if !self.at_varsym(".") {
            return self.expected("`.`");
        }
        self.bump();
        Ok(Some(vs))
    }

    /// An optional constructor context `ctx =>`. Without `=>` nothing is
    /// consumed. An equality `a ~ b` is the constraint with the class `~`.
    fn con_context(&mut self) -> PResult<Vec<Constraint>> {
        let Some(t) = self.attempt(|p| {
            let t = p.ctx_type()?;
            if !p.eat(&Tok::FatArrow) {
                return Err(());
            }
            Ok(t)
        }) else {
            return Ok(Vec::new());
        };
        self.constraints_of(&t)
    }

    /// A context before `=>`: `C t`, `a ~ b` or a parenthesized tuple of
    /// them. Equalities become `~` applied to both sides.
    fn ctx_type(&mut self) -> PResult<Type> {
        let start = self.span();
        if !self.at(&Tok::LParen) {
            return self.ctx_item();
        }
        self.bump();
        if self.eat(&Tok::RParen) {
            return Ok(Type {
                kind: TypeKind::Con(QName::unqual("()", start.to(self.prev_span()))),
                span: start.to(self.prev_span()),
            });
        }
        let mut ts = vec![self.ctx_item()?];
        while self.eat(&Tok::Comma) {
            ts.push(self.ctx_item()?);
        }
        self.expect(&Tok::RParen)?;
        let span = start.to(self.prev_span());
        if ts.len() == 1 {
            let t = ts.pop().unwrap();
            return Ok(Type { kind: t.kind, span });
        }
        Ok(Type {
            kind: TypeKind::Tuple(ts),
            span,
        })
    }

    /// One constraint of a constructor context: `btype` or `btype ~ btype`
    /// (with type operators, `optype`s).
    fn ctx_item(&mut self) -> PResult<Type> {
        let a = self.optype()?;
        if !self.at(&Tok::Tilde) {
            return Ok(a);
        }
        let op = self.span();
        self.bump();
        let b = self.optype()?;
        let eq = Type {
            kind: TypeKind::Con(QName::unqual("~", op)),
            span: op,
        };
        let span = a.span.to(b.span);
        Ok(Type {
            kind: TypeKind::App(
                Box::new(Type {
                    kind: TypeKind::App(Box::new(eq), Box::new(a.clone())),
                    span: a.span.to(op),
                }),
                Box::new(b),
            ),
            span,
        })
    }

    /// A constructor name in a GADT signature: `C` or `(:+)`.
    fn con_name(&mut self) -> PResult<Ident> {
        match self.cur() {
            Tok::ConId(None, _) => self.conid(),
            Tok::LParen if matches!(self.peek_real(1), Tok::ConSym(None, _)) => {
                self.var_or_parens_op(true)
            }
            _ => self.expected("a constructor"),
        }
    }

    /// The arrow after a field of a GADT signature: `->`, `⊸` or `%1 ->`
    /// (aCHC constructors are linear in all their fields). Returns false
    /// when no arrow follows. Other multiplicities are reported (E0624)
    /// and read as `->`.
    fn field_arrow(&mut self) -> PResult<bool> {
        if self.eat(&Tok::RArrow) {
            return Ok(true);
        }
        if self.at_varsym("⊸") {
            self.bump();
            return Ok(true);
        }
        if !self.at_varsym("%") {
            return Ok(false);
        }
        let start = self.span();
        self.bump();
        let one = match self.cur() {
            Tok::Int(1) => true,
            Tok::ConId(_, ref n) if n == "One" => true,
            Tok::Int(0) | Tok::VarId(None, _) => false,
            Tok::ConId(_, ref n) if n == "Many" => false,
            _ => return self.expected("a multiplicity (`1`, `0`, `Many` or a variable)"),
        };
        self.bump();
        let span = start.to(self.prev_span());
        self.expect(&Tok::RArrow)?;
        if !one {
            self.error_code(
                "E0624",
                span,
                "a constructor field must have the multiplicity 1".into(),
                "write `->`, `⊸` or `%1 ->`".into(),
            );
        }
        Ok(true)
    }

    /// A constructor signature of a GADT declaration, one `ConDecl` per
    /// name: `C1, C2 :: [forall vs.] [ctx =>] t1 -> .. -> T ts` or
    /// `C :: [forall vs.] [ctx =>] { fields } -> T ts`.
    fn gadt_con_sig(&mut self) -> PResult<Vec<ConDecl>> {
        let start = self.span();
        let mut names = vec![self.con_name()?];
        while self.eat(&Tok::Comma) {
            names.push(self.con_name()?);
        }
        self.expect(&Tok::DColon)?;
        let forall = self.forall_binders()?;
        let context = self.con_context()?;
        let (fields, result) = if self.at(&Tok::LBrace) {
            let fs = self.record_fields()?;
            if !self.field_arrow()? {
                return self.expected("`->`");
            }
            (ConFields::Record(fs), self.optype()?)
        } else {
            let mut fs = Vec::new();
            loop {
                if matches!(self.cur(), Tok::VarId(None, ref s) if s == "forall") {
                    let sp = self.span();
                    self.error_at(
                        sp,
                        "a field of a constructor signature cannot start with `forall`".into(),
                        "put the `forall` at the start of the signature, or parenthesize the field"
                            .into(),
                    );
                    return Err(());
                }
                let mark_span = self.span();
                let mark = self.field_strictness();
                let t = if mark.is_some() {
                    self.atype()?
                } else {
                    self.optype()?
                };
                if self.field_arrow()? {
                    fs.push((t, mark.unwrap_or(self.strict_data)));
                    continue;
                }
                if mark.is_some() {
                    self.error_at(
                        mark_span,
                        "a strictness mark cannot be on the result type".into(),
                        "only the fields of a constructor can be strict or lazy".into(),
                    );
                    return Err(());
                }
                break (ConFields::Plain(fs), t);
            }
        };
        let span = start.to(self.prev_span());
        Ok(names
            .into_iter()
            .map(|name| ConDecl {
                name,
                forall: forall.clone(),
                context: context.clone(),
                fields: fields.clone(),
                result: Some(result.clone()),
                infix: false,
                span,
            })
            .collect())
    }

    /// A constructor after its `forall` and context: `C { .. }`, `C t ..`,
    /// `(:+) t ..` or `t1 :+ t2`, and whether it is in infix form.
    fn con_body(&mut self) -> PResult<(Ident, ConFields, bool)> {
        // Record syntax: `C { f1, f2 :: T, ... }`.
        if let Tok::ConId(None, _) = self.cur()
            && self.peek_real(1) == &Tok::LBrace
        {
            let name = self.conid()?;
            let fields = self.record_fields()?;
            return Ok((name, ConFields::Record(fields), false));
        }
        // `(:+) a b` or `C a b`.
        let prefix_name = match self.cur() {
            Tok::ConId(None, n) => {
                let sp = self.span();
                Some(Ident { name: n, span: sp })
            }
            Tok::LParen if matches!(self.peek_real(1), Tok::ConSym(None, _)) => None,
            _ => None,
        };
        let mut items = Vec::new();
        let paren_op = if prefix_name.is_none() && self.at(&Tok::LParen) {
            if let Tok::ConSym(None, _) = self.peek_real(1) {
                Some(self.var_or_parens_op(true)?)
            } else {
                None
            }
        } else {
            None
        };
        if prefix_name.is_some() {
            self.bump();
        }
        while self.at_atype_start() {
            items.push(self.strict_atype()?);
        }
        // Infix constructor: `t1 :+ t2` or ``t1 `C` t2``.
        if let Some((op, n)) = self.qop()
            && op.is_con()
            && paren_op.is_none()
        {
            let left = match prefix_name {
                Some(c) => {
                    // The left operand is a type application `C t ..`.
                    let mut t = Type {
                        kind: TypeKind::Con(QName::unqual(c.name.clone(), c.span)),
                        span: c.span,
                    };
                    let mut strict = false;
                    for (a, s) in items {
                        strict |= s;
                        let sp = t.span.to(a.span);
                        t = Type {
                            kind: TypeKind::App(Box::new(t), Box::new(a)),
                            span: sp,
                        };
                    }
                    (t, strict)
                }
                None if items.len() == 1 => items.pop().unwrap(),
                None => return self.expected("a constructor"),
            };
            self.bump_n(n);
            let right = match self.field_strictness() {
                Some(s) => (self.atype()?, s),
                None => (self.btype()?, self.strict_data),
            };
            return Ok((
                Ident {
                    name: op.name,
                    span: op.span,
                },
                ConFields::Plain(vec![left, right]),
                true,
            ));
        }
        let name = match (prefix_name, paren_op) {
            (Some(n), _) | (None, Some(n)) => n,
            _ => return self.expected("a constructor"),
        };
        Ok((name, ConFields::Plain(items), false))
    }

    /// `[context =>] head` for class, instance and data declarations.
    fn context_and_head(&mut self) -> PResult<(Vec<Constraint>, Type)> {
        // A context with an equality `a ~ b` (FEAT-0141).
        if self.sig_ctx_has_tilde()
            && let Some(t) = self.attempt(|p| {
                let t = p.ctx_type()?;
                if !p.eat(&Tok::FatArrow) {
                    return Err(());
                }
                Ok(t)
            })
        {
            let ctx = self.constraints_of(&t)?;
            let head = self.optype()?;
            return Ok((ctx, head));
        }
        let t = self.optype()?;
        if self.eat(&Tok::FatArrow) {
            let ctx = self.constraints_of(&t)?;
            let head = self.optype()?;
            Ok((ctx, head))
        } else {
            Ok((Vec::new(), t))
        }
    }

    fn constraints_of(&mut self, t: &Type) -> PResult<Vec<Constraint>> {
        let parts: Vec<&Type> = match &t.kind {
            TypeKind::Tuple(ts) => ts.iter().collect(),
            TypeKind::Con(c) if c.name == "()" => Vec::new(),
            _ => vec![t],
        };
        let mut out = Vec::new();
        for p in parts {
            // An equality among other operators (`n + 1 ~ m`): `~` is
            // `infix 4`, looser than the operators of types.
            if let TypeKind::OpSeq(items) = &p.kind
                && let Some((at, op)) = items.iter().enumerate().find_map(|(i, x)| match x {
                    OpItem::Op(q) if q.qual.is_none() && q.name == "~" => Some((i, q.clone())),
                    _ => None,
                })
                && items.len() > 3
            {
                let side = |xs: &[OpItem<Type>]| -> Option<Type> {
                    match xs {
                        [OpItem::Operand(t)] => Some(t.clone()),
                        [] => None,
                        _ => {
                            let span = match (xs.first(), xs.last()) {
                                (Some(OpItem::Operand(a)), Some(OpItem::Operand(b))) => {
                                    a.span.to(b.span)
                                }
                                _ => p.span,
                            };
                            Some(Type {
                                kind: TypeKind::OpSeq(xs.to_vec()),
                                span,
                            })
                        }
                    }
                };
                match (side(&items[..at]), side(&items[at + 1..])) {
                    (Some(l), Some(r)) => {
                        out.push(Constraint {
                            class: op,
                            types: vec![l, r],
                        });
                        continue;
                    }
                    _ => {
                        self.error_at(
                            p.span,
                            "invalid equality constraint".into(),
                            "expected `type ~ type`".into(),
                        );
                        return Err(());
                    }
                }
            }
            if let Some((c, args)) = decl_head(p)
                && matches!(p.kind, TypeKind::OpSeq(_))
            {
                // An operator class `a <: b` (TypeOperators).
                out.push(Constraint {
                    class: c,
                    types: args.into_iter().cloned().collect(),
                });
                continue;
            }
            let (h, args) = flatten_tyapp(p);
            match &h.kind {
                TypeKind::Con(c) => out.push(Constraint {
                    class: c.clone(),
                    types: args.into_iter().cloned().collect(),
                }),
                _ => {
                    self.error_at(
                        p.span,
                        "invalid class constraint".into(),
                        "expected `Class type`".into(),
                    );
                    return Err(());
                }
            }
        }
        Ok(out)
    }

    /// A declaration in a `let`, `where`, class or instance block; or a
    /// top-level value declaration.
    fn decl(&mut self) -> PResult<Vec<Decl>> {
        let start = self.span();
        // Fixity declaration.
        let assoc = match self.cur() {
            Tok::Kw(Kw::Infixl) => Some(Assoc::Left),
            Tok::Kw(Kw::Infixr) => Some(Assoc::Right),
            Tok::Kw(Kw::Infix) => Some(Assoc::None),
            _ => None,
        };
        if let Some(assoc) = assoc {
            self.bump();
            let prec = match self.cur() {
                Tok::Int(n) if n <= 9 => {
                    self.bump();
                    n as u8
                }
                Tok::Int(_) => {
                    let sp = self.span();
                    self.error_at(
                        sp,
                        "precedence must be between 0 and 9".into(),
                        "out of range".into(),
                    );
                    self.bump();
                    9
                }
                _ => 9,
            };
            let mut ops = Vec::new();
            loop {
                match self.qop() {
                    Some((q, n)) if q.qual.is_none() => {
                        self.bump_n(n);
                        ops.push(Ident {
                            name: q.name,
                            span: q.span,
                        });
                    }
                    _ => return self.expected("an operator"),
                }
                if !self.eat(&Tok::Comma) {
                    break;
                }
            }
            return Ok(vec![Decl::Fixity(
                assoc,
                prec,
                ops,
                start.to(self.prev_span()),
            )]);
        }
        // Type signature: `v1, v2 :: type`.
        if let Some(names) = self.attempt(|p| {
            let mut names = vec![p.var_or_parens_op(false)?];
            while p.eat(&Tok::Comma) {
                names.push(p.var_or_parens_op(false)?);
            }
            if p.at(&Tok::DColon) {
                p.bump();
                Ok(names)
            } else {
                Err(())
            }
        }) {
            let ty = self.sig_type()?;
            return Ok(vec![Decl::TypeSig(names, ty, start.to(self.prev_span()))]);
        }
        // Function clause or pattern binding.
        let lhs = self.pat_seq_operands()?;
        let rhs = self.rhs(&Tok::Equals)?;
        let span = start.to(self.prev_span());
        self.classify_lhs(lhs, rhs, span)
            .map(|d| vec![self.strict_decl(d)])
    }

    /// A left-hand side: operands are runs of atomic patterns.
    fn pat_seq_operands(&mut self) -> PResult<Vec<OpItem<Vec<Pat>>>> {
        let mut items = Vec::new();
        loop {
            if self.at_varsym("-") {
                let sp = self.span();
                self.bump();
                items.push(OpItem::Neg(sp));
            }
            let mut run = Vec::new();
            while self.at_apat_start() {
                run.push(self.apat()?);
            }
            if run.is_empty() {
                return self.expected("a pattern");
            }
            items.push(OpItem::Operand(run));
            match self.qop() {
                Some((op, n)) if !(op.name == "!" && self.is_bang()) => {
                    self.bump_n(n);
                    items.push(OpItem::Op(op));
                }
                _ => break,
            }
        }
        Ok(items)
    }

    fn classify_lhs(
        &mut self,
        mut items: Vec<OpItem<Vec<Pat>>>,
        rhs: Rhs,
        span: Span,
    ) -> PResult<Decl> {
        // `x op y = ...` with a variable operator defines `op`.
        if items.len() == 3
            && let OpItem::Op(op) = &items[1]
            && !op.is_con()
            && op.qual.is_none()
        {
            let op = Ident {
                name: op.name.clone(),
                span: op.span,
            };
            let OpItem::Operand(r) = items.pop().unwrap() else {
                unreachable!()
            };
            items.pop();
            let OpItem::Operand(l) = items.pop().unwrap() else {
                unreachable!()
            };
            let l = self.run_to_pat(l)?;
            let r = self.run_to_pat(r)?;
            return Ok(Decl::Fun(op, vec![l, r], rhs, span));
        }
        if items.len() == 1 {
            let OpItem::Operand(run) = items.pop().unwrap() else {
                unreachable!()
            };
            let head = &run[0];
            match &head.kind {
                PatKind::Var(f) => {
                    let f = f.clone();
                    return Ok(Decl::Fun(f, run[1..].to_vec(), rhs, span));
                }
                // `(x `op` y) z = ...`, `(f x) y = ...`.
                PatKind::Paren(inner) if run.len() > 1 => {
                    if let Some((f, mut args)) = paren_funlhs(inner) {
                        args.extend(run[1..].iter().cloned());
                        return Ok(Decl::Fun(f, args, rhs, span));
                    }
                }
                _ => {}
            }
            let p = self.run_to_pat(run)?;
            return Ok(Decl::PatBind(p, rhs, span));
        }
        let p = self.items_to_pat(items, span)?;
        Ok(Decl::PatBind(p, rhs, span))
    }

    fn items_to_pat(&mut self, items: Vec<OpItem<Vec<Pat>>>, span: Span) -> PResult<Pat> {
        let mut out = Vec::new();
        for it in items {
            out.push(match it {
                OpItem::Operand(run) => OpItem::Operand(self.run_to_pat(run)?),
                // Variable operators are rejected by the renamer, except in
                // a parenthesized function head `(f . g) x = ...`.
                OpItem::Op(op) => OpItem::Op(op),
                OpItem::Neg(s) => OpItem::Neg(s),
            });
        }
        if out.len() == 1
            && let Some(OpItem::Operand(p)) = out.pop()
        {
            return Ok(p);
        }
        Ok(Pat {
            kind: PatKind::OpSeq(out),
            span,
        })
    }

    /// `C p1 .. pn` or a single atomic pattern.
    fn run_to_pat(&mut self, mut run: Vec<Pat>) -> PResult<Pat> {
        if run.len() == 1 {
            return Ok(run.pop().unwrap());
        }
        let span = run[0].span.to(run.last().unwrap().span);
        let head = run.remove(0);
        match head.kind {
            PatKind::Con(c, args) if args.is_empty() => Ok(Pat {
                kind: PatKind::Con(c, run),
                span,
            }),
            _ => {
                self.error_at(
                    head.span,
                    "invalid pattern".into(),
                    "only a constructor can be applied to patterns".into(),
                );
                Err(())
            }
        }
    }

    fn rhs(&mut self, eq: &Tok) -> PResult<Rhs> {
        let body = if self.at(&Tok::Bar) {
            let mut gs = Vec::new();
            while self.at(&Tok::Bar) {
                gs.push(self.guarded(eq)?);
            }
            RhsBody::Guarded(gs)
        } else {
            self.expect(eq)?;
            RhsBody::Plain(self.expr()?)
        };
        let wheres = if self.at_kw(Kw::Where) {
            self.bump();
            self.local_decls_block()
        } else {
            Vec::new()
        };
        Ok(Rhs { body, wheres })
    }

    fn guarded(&mut self, eq: &Tok) -> PResult<GuardedExpr> {
        let start = self.span();
        self.expect(&Tok::Bar)?;
        let mut guards = vec![self.qual()?];
        while self.eat(&Tok::Comma) {
            guards.push(self.qual()?);
        }
        self.expect(eq)?;
        let body = self.expr()?;
        Ok(GuardedExpr {
            guards,
            body,
            span: start.to(self.prev_span()),
        })
    }

    /// A qualifier: `p <- e`, `let decls` or a boolean expression.
    fn qual(&mut self) -> PResult<Stmt> {
        let start = self.span();
        if self.at_kw(Kw::Let) {
            // `let decls` without `in` (an expression `let .. in` is tried
            // first).
            if let Some(e) = self.attempt(|p| {
                let e = p.expr()?;
                if matches!(e.kind, ExprKind::Let(..)) {
                    Ok(e)
                } else {
                    Err(())
                }
            }) {
                return Ok(Stmt::Expr(e));
            }
            self.bump();
            let ds = self.local_decls_block();
            return Ok(Stmt::Let(ds, start.to(self.prev_span())));
        }
        if let Some(p) = self.attempt(|p| {
            let pat = p.pat()?;
            if p.at(&Tok::LArrow) {
                p.bump();
                Ok(pat)
            } else {
                Err(())
            }
        }) {
            let e = self.expr()?;
            return Ok(Stmt::Bind(p, e, start.to(self.prev_span())));
        }
        Ok(Stmt::Expr(self.expr()?))
    }

    // ---- types ----

    /// A signature type: `[forall vs.] [context =>] type`.
    fn sig_type(&mut self) -> PResult<Type> {
        let start = self.span();
        if let Some(vs) = self.forall_binders()? {
            let t = self.sig_type()?;
            return Ok(Type {
                kind: TypeKind::Forall(vs, Box::new(t)),
                span: start.to(self.prev_span()),
            });
        }
        // A context with an equality `a ~ b` (reported by the type checker;
        // FEAT-0140): only tried when there is a `~` before the `=>`.
        if self.sig_ctx_has_tilde()
            && let Some(t) = self.attempt(|p| {
                let t = p.ctx_type()?;
                if !p.eat(&Tok::FatArrow) {
                    return Err(());
                }
                Ok(t)
            })
        {
            let ctx = self.constraints_of(&t)?;
            let body = self.ty()?;
            return Ok(Type {
                kind: TypeKind::Qual(ctx, Box::new(body)),
                span: start.to(self.prev_span()),
            });
        }
        let t = self.ty()?;
        if self.eat(&Tok::FatArrow) {
            let ctx = self.constraints_of(&t)?;
            let body = self.ty()?;
            return Ok(Type {
                kind: TypeKind::Qual(ctx, Box::new(body)),
                span: start.to(self.prev_span()),
            });
        }
        Ok(t)
    }

    /// Whether a `~` comes before a `=>` in the signature type starting
    /// here (on this line or the indented lines after it).
    fn sig_ctx_has_tilde(&self) -> bool {
        let indent = match self.stack.last() {
            Some(Ctx::Implicit(m)) => *m,
            _ => 0,
        };
        let mut seen = false;
        for i in self.pos..self.toks.len() {
            let t = &self.toks[i];
            if i > self.pos && self.first_on_line(i) && t.col <= indent {
                return false;
            }
            match t.tok {
                Tok::Tilde => seen = true,
                Tok::FatArrow => return seen,
                Tok::Eof | Tok::Equals | Tok::DColon | Tok::Semi | Tok::LBrace | Tok::RBrace => {
                    return false;
                }
                _ => {}
            }
        }
        false
    }

    pub fn ty(&mut self) -> PResult<Type> {
        let start = self.span();
        if matches!(self.cur(), Tok::VarId(None, ref s) if s == "forall") {
            return self.sig_type();
        }
        let t = self.optype()?;
        if self.eat(&Tok::RArrow) {
            let r = self.ty()?;
            return Ok(Type {
                kind: TypeKind::Fun(Box::new(t), Box::new(r)),
                span: start.to(self.prev_span()),
            });
        }
        // LinearTypes: `a %m -> b`, `a ⊸ b`.
        if self.at_varsym("⊸") {
            self.bump();
            let r = self.ty()?;
            return Ok(Type {
                kind: TypeKind::MulFun(Multiplicity::One, Box::new(t), Box::new(r)),
                span: start.to(self.prev_span()),
            });
        }
        if self.at_varsym("%") {
            self.bump();
            let m = match self.cur() {
                Tok::Int(1) => Multiplicity::One,
                Tok::Int(0) => Multiplicity::Zero,
                Tok::ConId(_, ref n) if n == "One" => Multiplicity::One,
                Tok::ConId(_, ref n) if n == "Many" => Multiplicity::Many,
                Tok::VarId(None, ref v) => Multiplicity::Var(v.clone()),
                _ => return self.expected("a multiplicity (`1`, `0`, `Many` or a variable)"),
            };
            self.bump();
            self.expect(&Tok::RArrow)?;
            let r = self.ty()?;
            return Ok(Type {
                kind: TypeKind::MulFun(m, Box::new(t), Box::new(r)),
                span: start.to(self.prev_span()),
            });
        }
        Ok(t)
    }

    /// A type with infix type operators (TypeOperators, FEAT-0142):
    /// `btype (op btype)*`. The renamer resolves the operators by their
    /// fixities.
    fn optype(&mut self) -> PResult<Type> {
        let first = self.btype()?;
        if self.type_op().is_none() {
            return Ok(first);
        }
        let start = first.span;
        let mut items = vec![OpItem::Operand(first)];
        while let Some((op, n)) = self.type_op() {
            self.bump_n(n);
            items.push(OpItem::Op(op));
            items.push(OpItem::Operand(self.btype()?));
        }
        Ok(Type {
            kind: TypeKind::OpSeq(items),
            span: start.to(self.prev_span()),
        })
    }

    /// An infix type operator here, with its number of tokens: a symbol
    /// (but not `.`, `!`, `%`, `⊸` and `*`, which mean something else in
    /// types; `*` is one with NoStarIsType), the equality `~` (infix 4, as
    /// GHC 9.4's), a promoted constructor symbol `':` (its name keeps the
    /// tick), or a back-quoted name.
    fn type_op(&self) -> Option<(QName, usize)> {
        if !self.type_ops {
            return None;
        }
        match self.cur() {
            // Unqualified `*` is `Type` in kinds; `.`, `!`, `%` and `⊸` are syntax.
            Tok::VarSym(None, ref s) if s == "*" && self.star_op => self.qop(),
            Tok::VarSym(None, ref s) if matches!(s.as_str(), "." | "!" | "%" | "⊸" | "*") => None,
            Tok::Tilde => Some((QName::unqual("~", self.span()), 1)),
            Tok::Tick => {
                let t = self.real();
                let n = &self.toks[(self.pos + 1).min(self.toks.len() - 1)];
                match &n.tok {
                    Tok::ConSym(q, s) => Some((
                        QName {
                            qual: q.clone(),
                            name: format!("'{s}"),
                            span: t.span.to(n.span),
                        },
                        2,
                    )),
                    _ => None,
                }
            }
            _ => self.qop(),
        }
    }

    /// A promoted constructor, list or tuple starts here (`'Z`, `'[`, `'(`).
    fn at_promoted(&self) -> bool {
        self.at(&Tok::Tick)
            && matches!(
                self.peek_real(1),
                Tok::ConId(..) | Tok::LBracket | Tok::LParen
            )
    }

    fn btype(&mut self) -> PResult<Type> {
        let mut t = self.atype()?;
        while (matches!(
            self.cur(),
            Tok::VarId(None, _)
                | Tok::ConId(..)
                | Tok::LParen
                | Tok::LBracket
                | Tok::Int(_)
                | Tok::Str(_)
        ) || self.at_promoted())
            && !matches!(self.cur(), Tok::VarId(None, ref s) if s == "forall")
            && !(self.extern_sig && self.at_free_with())
        {
            let a = self.atype()?;
            let span = t.span.to(a.span);
            t = Type {
                kind: TypeKind::App(Box::new(t), Box::new(a)),
                span,
            };
        }
        Ok(t)
    }

    /// A promoted constructor after its tick (DataKinds, FEAT-0142): `'C`,
    /// `'[t1, .., tn]`, `'()`, `'(,)`, `'(:)` or `'(t1, .., tn)`.
    fn promoted(&mut self, start: Span) -> PResult<TypeKind> {
        match self.cur() {
            Tok::ConId(q, n) => {
                self.bump();
                Ok(TypeKind::Promoted(QName {
                    qual: q,
                    name: n,
                    span: start.to(self.prev_span()),
                }))
            }
            Tok::LBracket => {
                self.bump();
                let mut ts = Vec::new();
                if !self.eat(&Tok::RBracket) {
                    loop {
                        ts.push(self.ty()?);
                        if !self.eat(&Tok::Comma) {
                            self.expect(&Tok::RBracket)?;
                            break;
                        }
                    }
                }
                Ok(TypeKind::PromotedList(ts))
            }
            Tok::LParen => {
                self.bump();
                let name = if self.eat(&Tok::RParen) {
                    Some("()".to_string())
                } else if self.at(&Tok::Comma) {
                    let mut n = 1;
                    while self.eat(&Tok::Comma) {
                        n += 1;
                    }
                    self.expect(&Tok::RParen)?;
                    Some(format!("({})", ",".repeat(n - 1)))
                } else if let Tok::ConSym(None, op) = self.cur()
                    && self.peek_real(1) == &Tok::RParen
                {
                    self.bump();
                    self.bump();
                    Some(op)
                } else {
                    None
                };
                if let Some(n) = name {
                    return Ok(TypeKind::Promoted(QName::unqual(
                        n,
                        start.to(self.prev_span()),
                    )));
                }
                let mut ts = vec![self.ty()?];
                while self.eat(&Tok::Comma) {
                    ts.push(self.ty()?);
                }
                self.expect(&Tok::RParen)?;
                if ts.len() == 1 {
                    let sp = start.to(self.prev_span());
                    self.error_at(
                        sp,
                        "a promoted tuple has two or more types".into(),
                        "remove the `'`".into(),
                    );
                    return Err(());
                }
                Ok(TypeKind::PromotedTuple(ts))
            }
            _ => self.expected("a constructor, `[` or `(` after `'`"),
        }
    }

    fn atype(&mut self) -> PResult<Type> {
        if self.too_deep() {
            return Err(());
        }
        let start = self.span();
        let kind = match self.cur() {
            Tok::VarId(None, v) => {
                self.bump();
                TypeKind::Var(v)
            }
            Tok::ConId(q, n) => {
                self.bump();
                TypeKind::Con(QName {
                    qual: q,
                    name: n,
                    span: start,
                })
            }
            Tok::LBracket => {
                self.bump();
                if self.eat(&Tok::RBracket) {
                    TypeKind::Con(QName::unqual("[]", start.to(self.prev_span())))
                } else {
                    let t = self.ty()?;
                    if self.at(&Tok::Comma) {
                        // A type-level list of two or more types (DataKinds).
                        let mut ts = vec![t];
                        while self.eat(&Tok::Comma) {
                            ts.push(self.ty()?);
                        }
                        self.expect(&Tok::RBracket)?;
                        TypeKind::PromotedList(ts)
                    } else {
                        self.expect(&Tok::RBracket)?;
                        TypeKind::List(Box::new(t))
                    }
                }
            }
            Tok::Tick => {
                self.bump();
                self.promoted(start)?
            }
            // Type-level literals (DataKinds, FEAT-0144).
            Tok::Int(n) => {
                self.bump();
                TypeKind::Lit(TyLit::Nat(n))
            }
            Tok::Str(s) => {
                self.bump();
                TypeKind::Lit(TyLit::Symbol(s.to_string_lossy()))
            }
            Tok::LParen
                if self.type_ops
                    && matches!(self.peek_real(1), Tok::ConSym(..) | Tok::VarSym(..))
                    && self.peek_real(2) == &Tok::RParen =>
            {
                // A type operator used as a prefix type constructor:
                // `(:+:)`, `(++)` (TypeOperators).
                self.bump();
                let (q, n) = match self.cur() {
                    Tok::ConSym(q, n) | Tok::VarSym(q, n) => (q, n),
                    _ => unreachable!(),
                };
                self.bump();
                self.bump();
                TypeKind::Con(QName {
                    qual: q,
                    name: n,
                    span: start.to(self.prev_span()),
                })
            }
            Tok::LParen => {
                self.bump();
                if self.eat(&Tok::RParen) {
                    TypeKind::Con(QName::unqual("()", start.to(self.prev_span())))
                } else if self.at(&Tok::RArrow) && self.peek_real(1) == &Tok::RParen {
                    self.bump();
                    self.bump();
                    TypeKind::Con(QName::unqual("->", start.to(self.prev_span())))
                } else if self.at(&Tok::Comma) {
                    let mut n = 1;
                    while self.eat(&Tok::Comma) {
                        n += 1;
                    }
                    self.expect(&Tok::RParen)?;
                    TypeKind::Con(QName::unqual(
                        format!("({})", ",".repeat(n - 1)),
                        start.to(self.prev_span()),
                    ))
                } else {
                    let t = self.sig_type()?;
                    if self.eat(&Tok::DColon) {
                        let k = self.kind_sig()?;
                        self.expect(&Tok::RParen)?;
                        return Ok(Type {
                            kind: TypeKind::Kinded(Box::new(t), k),
                            span: start.to(self.prev_span()),
                        });
                    }
                    if self.at(&Tok::Comma) {
                        let mut ts = vec![t];
                        while self.eat(&Tok::Comma) {
                            ts.push(self.sig_type()?);
                        }
                        self.expect(&Tok::RParen)?;
                        TypeKind::Tuple(ts)
                    } else {
                        self.expect(&Tok::RParen)?;
                        return Ok(Type {
                            kind: t.kind,
                            span: start.to(self.prev_span()),
                        });
                    }
                }
            }
            _ => return self.expected("a type"),
        };
        Ok(Type {
            kind,
            span: start.to(self.prev_span()),
        })
    }

    // ---- patterns ----

    /// `!` directly before a pattern with space before it is a bang pattern.
    fn is_bang(&self) -> bool {
        let t = self.real();
        let next = &self.toks[(self.pos + 1).min(self.toks.len() - 1)];
        let tight_after = next.span.start == t.span.end;
        let spaced_before = self.pos == 0 || self.toks[self.pos - 1].span.end < t.span.start;
        tight_after && spaced_before
    }

    fn at_apat_start(&self) -> bool {
        match self.cur() {
            Tok::VarId(None, _)
            | Tok::ConId(..)
            | Tok::Underscore
            | Tok::Int(_)
            | Tok::Float(_)
            | Tok::Char(_)
            | Tok::Str(_)
            | Tok::LParen
            | Tok::LBracket
            | Tok::Tilde => true,
            Tok::VarSym(None, ref s) if s == "!" => self.is_bang(),
            _ => false,
        }
    }

    pub fn pat(&mut self) -> PResult<Pat> {
        let start = self.span();
        let items = self.pat_seq_operands()?;
        let span = start.to(self.prev_span());
        let p = self.items_to_pat(items, span)?;
        if self.at(&Tok::DColon) {
            self.bump();
            let t = self.ty()?;
            return Ok(Pat {
                span: start.to(self.prev_span()),
                kind: PatKind::Typed(Box::new(p), t),
            });
        }
        Ok(p)
    }

    fn apat(&mut self) -> PResult<Pat> {
        if self.too_deep() {
            return Err(());
        }
        let start = self.span();
        let kind = match self.cur() {
            Tok::VarId(None, n) => {
                self.bump();
                let id = Ident {
                    name: n,
                    span: start,
                };
                if self.real().tok == Tok::At && !matches!(self.cur(), Tok::VSemi | Tok::VRBrace) {
                    self.bump();
                    let p = self.apat()?;
                    PatKind::As(id, Box::new(p))
                } else {
                    PatKind::Var(id)
                }
            }
            Tok::ConId(q, n) => {
                self.bump();
                let c = QName {
                    qual: q,
                    name: n,
                    span: start,
                };
                if self.real().tok == Tok::LBrace
                    && !matches!(self.cur(), Tok::VSemi | Tok::VRBrace)
                {
                    self.bump();
                    let mut fs = Vec::new();
                    while !self.eat(&Tok::RBrace) {
                        let f = self.qvar()?;
                        let p = if self.eat(&Tok::Equals) {
                            Some(self.pat()?)
                        } else {
                            None
                        };
                        fs.push((f, p));
                        if !self.eat(&Tok::Comma) {
                            self.expect(&Tok::RBrace)?;
                            break;
                        }
                    }
                    PatKind::Record(c, fs)
                } else {
                    PatKind::Con(c, Vec::new())
                }
            }
            Tok::Underscore => {
                self.bump();
                PatKind::Wild
            }
            Tok::Int(n) => {
                self.bump();
                PatKind::Lit(Lit::Int(n))
            }
            Tok::Float(x) => {
                self.bump();
                PatKind::Lit(Lit::Frac(x))
            }
            Tok::Char(c) => {
                self.bump();
                PatKind::Lit(Lit::Char(c))
            }
            Tok::Str(s) => {
                self.bump();
                PatKind::Lit(Lit::Str(s))
            }
            Tok::Tilde => {
                self.bump();
                PatKind::Lazy(Box::new(self.apat()?))
            }
            Tok::VarSym(None, ref s) if s == "!" => {
                self.bump();
                PatKind::Bang(Box::new(self.apat()?))
            }
            Tok::LBracket => {
                self.bump();
                let mut ps = Vec::new();
                while !self.eat(&Tok::RBracket) {
                    ps.push(self.pat()?);
                    if !self.eat(&Tok::Comma) {
                        self.expect(&Tok::RBracket)?;
                        break;
                    }
                }
                PatKind::List(ps)
            }
            Tok::LParen => {
                self.bump();
                if self.eat(&Tok::RParen) {
                    PatKind::Con(QName::unqual("()", start.to(self.prev_span())), Vec::new())
                } else if let Tok::ConSym(q, s) = self.cur()
                    && self.peek_real(1) == &Tok::RParen
                {
                    self.bump();
                    self.bump();
                    PatKind::Con(
                        QName {
                            qual: q,
                            name: s,
                            span: start.to(self.prev_span()),
                        },
                        Vec::new(),
                    )
                } else if let Tok::VarSym(None, s) = self.cur()
                    && self.peek_real(1) == &Tok::RParen
                {
                    // `(op)` as a variable: `(>>=) = primBindIO`.
                    self.bump();
                    self.bump();
                    PatKind::Var(Ident {
                        name: s,
                        span: start.to(self.prev_span()),
                    })
                } else if self.at(&Tok::Comma) {
                    let mut n = 1;
                    while self.eat(&Tok::Comma) {
                        n += 1;
                    }
                    self.expect(&Tok::RParen)?;
                    PatKind::Con(
                        QName::unqual(
                            format!("({})", ",".repeat(n - 1)),
                            start.to(self.prev_span()),
                        ),
                        Vec::new(),
                    )
                } else if self.at_varsym("-")
                    && matches!(self.peek_real(1), Tok::Int(_) | Tok::Float(_))
                {
                    self.bump();
                    let lit = match self.cur() {
                        Tok::Int(n) => Lit::Int(n),
                        Tok::Float(x) => Lit::Frac(x),
                        _ => unreachable!(),
                    };
                    self.bump();
                    let inner = Pat {
                        kind: PatKind::NegLit(lit),
                        span: start.to(self.prev_span()),
                    };
                    if self.eat(&Tok::RParen) {
                        PatKind::Paren(Box::new(inner))
                    } else {
                        return self.expected("`)`");
                    }
                } else {
                    let p = self.pat()?;
                    if self.at(&Tok::Comma) {
                        let mut ps = vec![p];
                        while self.eat(&Tok::Comma) {
                            ps.push(self.pat()?);
                        }
                        self.expect(&Tok::RParen)?;
                        PatKind::Tuple(ps)
                    } else {
                        self.expect(&Tok::RParen)?;
                        PatKind::Paren(Box::new(p))
                    }
                }
            }
            _ => return self.expected("a pattern"),
        };
        Ok(Pat {
            kind,
            span: start.to(self.prev_span()),
        })
    }

    fn qvar(&mut self) -> PResult<QName> {
        match self.cur() {
            Tok::VarId(q, n) => {
                let span = self.span();
                self.bump();
                Ok(QName {
                    qual: q,
                    name: n,
                    span,
                })
            }
            _ => self.expected("a field name"),
        }
    }

    // ---- expressions ----

    pub fn expr(&mut self) -> PResult<Expr> {
        let start = self.span();
        let e = self.infix_expr(false)?;
        if self.at(&Tok::DColon) {
            self.bump();
            let t = self.sig_type()?;
            return Ok(Expr {
                kind: ExprKind::Typed(Box::new(e), t),
                span: start.to(self.prev_span()),
            });
        }
        Ok(e)
    }

    /// An operator sequence. With `section`, a trailing operator before
    /// `)` is left for the caller (left section).
    fn infix_expr(&mut self, section: bool) -> PResult<Expr> {
        let start = self.span();
        let mut items = Vec::new();
        loop {
            if self.at_varsym("-") {
                let sp = self.span();
                self.bump();
                items.push(OpItem::Neg(sp));
                continue;
            }
            let e = self.exp10()?;
            let block_like = matches!(
                e.kind,
                ExprKind::Lam(..) | ExprKind::Let(..) | ExprKind::If(..)
            );
            items.push(OpItem::Operand(e));
            if block_like {
                break;
            }
            match self.qop() {
                Some((op, n)) => {
                    if section && self.peek_real(n) == &Tok::RParen {
                        break;
                    }
                    self.bump_n(n);
                    items.push(OpItem::Op(op));
                }
                None => break,
            }
        }
        if items.len() == 1
            && let Some(OpItem::Operand(e)) = items.pop()
        {
            return Ok(e);
        }
        Ok(Expr {
            kind: ExprKind::OpSeq(items),
            span: start.to(self.prev_span()),
        })
    }

    /// `borrow e as x in body` / `borrowMut e as x in body` (CirkaBorrow,
    /// 02-language-extensions.md §5): `borrow e (\x -> body)`.
    fn borrow_sugar(&mut self) -> PResult<Option<Expr>> {
        let Tok::VarId(None, f) = self.cur() else {
            return Ok(None);
        };
        if !self.borrow_sugar || !(f == "borrow" || f == "borrowMut") {
            return Ok(None);
        }
        // Only when `as x in` follows the owner; otherwise an application.
        let st = self.save();
        self.fuel += 1;
        self.bump();
        let ok = self.aexp().is_ok()
            && matches!(self.cur(), Tok::VarId(None, n) if n == "as")
            && {
                self.bump();
                matches!(self.cur(), Tok::VarId(None, _))
            }
            && {
                self.bump();
                self.at(&Tok::Kw(Kw::In))
            };
        self.fuel -= 1;
        self.restore(st);
        if !ok {
            return Ok(None);
        }
        let fspan = self.span();
        self.bump();
        let owner = self.aexp()?;
        self.bump(); // as
        let xspan = self.span();
        let Tok::VarId(None, x) = self.cur().clone() else {
            unreachable!()
        };
        self.bump();
        self.expect(&Tok::Kw(Kw::In))?;
        let body = self.expr()?;
        let span = fspan.to(body.span);
        let lam = Expr {
            kind: ExprKind::Lam(
                vec![Pat {
                    kind: PatKind::Var(Ident {
                        name: x,
                        span: xspan,
                    }),
                    span: xspan,
                }],
                Box::new(body),
            ),
            span: xspan.to(span),
        };
        let fun = Expr {
            kind: ExprKind::Var(QName {
                qual: None,
                name: f,
                span: fspan,
            }),
            span: fspan,
        };
        let app = Expr {
            kind: ExprKind::App(Box::new(fun), Box::new(owner)),
            span: fspan.to(span),
        };
        Ok(Some(Expr {
            kind: ExprKind::App(Box::new(app), Box::new(lam)),
            span,
        }))
    }

    /// `region r in body` (CirkaRegions, 02-language-extensions.md §6):
    /// `withRegion (\r -> body)`.
    fn region_sugar(&mut self) -> PResult<Option<Expr>> {
        if !self.region_sugar || !matches!(self.cur(), Tok::VarId(None, f) if f == "region") {
            return Ok(None);
        }
        let st = self.save();
        self.bump();
        let ok = matches!(self.cur(), Tok::VarId(None, _)) && {
            self.bump();
            self.at(&Tok::Kw(Kw::In))
        };
        self.restore(st);
        if !ok {
            return Ok(None);
        }
        let fspan = self.span();
        self.bump();
        let rspan = self.span();
        let Tok::VarId(None, r) = self.cur().clone() else {
            unreachable!()
        };
        self.bump();
        self.expect(&Tok::Kw(Kw::In))?;
        let body = self.expr()?;
        let span = fspan.to(body.span);
        let lam = Expr {
            kind: ExprKind::Lam(
                vec![Pat {
                    kind: PatKind::Var(Ident {
                        name: r,
                        span: rspan,
                    }),
                    span: rspan,
                }],
                Box::new(body),
            ),
            span: rspan.to(span),
        };
        let fun = Expr {
            kind: ExprKind::Var(QName {
                qual: None,
                name: "withRegion".into(),
                span: fspan,
            }),
            span: fspan,
        };
        Ok(Some(Expr {
            kind: ExprKind::App(Box::new(fun), Box::new(lam)),
            span,
        }))
    }

    fn exp10(&mut self) -> PResult<Expr> {
        if self.too_deep() {
            return Err(());
        }
        if let Some(e) = self.borrow_sugar()? {
            return Ok(e);
        }
        if let Some(e) = self.region_sugar()? {
            return Ok(e);
        }
        let start = self.span();
        let kind = match self.cur() {
            Tok::Backslash => {
                self.bump();
                if self.at_kw(Kw::Case) {
                    self.bump();
                    let alts = self.block(|p| p.alt());
                    ExprKind::LamCase(alts)
                } else {
                    let mut ps = Vec::new();
                    while self.at_apat_start() {
                        ps.push(self.apat()?);
                    }
                    if ps.is_empty() {
                        return self.expected("a pattern");
                    }
                    self.expect(&Tok::RArrow)?;
                    let body = self.expr()?;
                    let ps = ps.into_iter().map(|p| self.strict_pat(p)).collect();
                    ExprKind::Lam(ps, Box::new(body))
                }
            }
            Tok::Kw(Kw::Let) => {
                self.bump();
                let ds = self.local_decls_block();
                self.expect(&Tok::Kw(Kw::In))?;
                let body = self.expr()?;
                ExprKind::Let(ds, Box::new(body))
            }
            Tok::Kw(Kw::If) => {
                self.bump();
                if self.at(&Tok::Bar) {
                    let mut gs = Vec::new();
                    while self.at(&Tok::Bar) {
                        gs.push(self.guarded(&Tok::RArrow)?);
                    }
                    ExprKind::MultiIf(gs)
                } else {
                    let c = self.expr()?;
                    // DoAndIfThenElse: `then` / `else` may start a line of a
                    // `do` block.
                    if self.at(&Tok::VSemi) {
                        self.bump();
                    }
                    self.expect(&Tok::Kw(Kw::Then))?;
                    let t = self.expr()?;
                    if self.at(&Tok::VSemi) {
                        self.bump();
                    }
                    self.expect(&Tok::Kw(Kw::Else))?;
                    let f = self.expr()?;
                    ExprKind::If(Box::new(c), Box::new(t), Box::new(f))
                }
            }
            Tok::Kw(Kw::Case) => {
                self.bump();
                let s = self.expr()?;
                self.expect(&Tok::Kw(Kw::Of))?;
                let alts = self.block(|p| p.alt());
                ExprKind::Case(Box::new(s), alts)
            }
            Tok::Kw(Kw::Do) => {
                self.bump();
                let stmts = self.block(|p| p.qual());
                if stmts.is_empty() {
                    let sp = start.to(self.prev_span());
                    self.error_at(sp, "empty `do` block".into(), "expected statements".into());
                }
                ExprKind::Do(stmts)
            }
            _ => return self.fexp(),
        };
        Ok(Expr {
            kind,
            span: start.to(self.prev_span()),
        })
    }

    fn alt(&mut self) -> PResult<Alt> {
        let start = self.span();
        let pat = self.pat()?;
        let pat = self.strict_pat(pat);
        let rhs = self.rhs(&Tok::RArrow)?;
        Ok(Alt {
            pat,
            rhs,
            span: start.to(self.prev_span()),
        })
    }

    fn at_aexp_start(&self) -> bool {
        matches!(
            self.cur(),
            Tok::VarId(..)
                | Tok::ConId(..)
                | Tok::Int(_)
                | Tok::Float(_)
                | Tok::Char(_)
                | Tok::Str(_)
                | Tok::LParen
                | Tok::LBracket
        )
    }

    fn fexp(&mut self) -> PResult<Expr> {
        let mut f = self.aexp()?;
        loop {
            if self.at_aexp_start() {
                let a = self.aexp()?;
                let span = f.span.to(a.span);
                f = Expr {
                    kind: ExprKind::App(Box::new(f), Box::new(a)),
                    span,
                };
            } else if matches!(
                self.cur(),
                Tok::Backslash
                    | Tok::Kw(Kw::Do)
                    | Tok::Kw(Kw::Case)
                    | Tok::Kw(Kw::Let)
                    | Tok::Kw(Kw::If)
            ) {
                // BlockArguments-style trailing argument: `f $ do ..` is the
                // usual form; `f do ..` is accepted as an application too.
                let a = self.exp10()?;
                let span = f.span.to(a.span);
                f = Expr {
                    kind: ExprKind::App(Box::new(f), Box::new(a)),
                    span,
                };
                break;
            } else {
                break;
            }
        }
        Ok(f)
    }

    fn aexp(&mut self) -> PResult<Expr> {
        let mut e = self.aexp1()?;
        // Record construction / update binds tighter than application.
        while self.real().tok == Tok::LBrace && !matches!(self.cur(), Tok::VSemi | Tok::VRBrace) {
            let start = e.span;
            self.bump();
            let mut fs = Vec::new();
            while !self.eat(&Tok::RBrace) {
                let f = self.qvar()?;
                let v = if self.eat(&Tok::Equals) {
                    Some(self.expr()?)
                } else {
                    None
                };
                fs.push((f, v));
                if !self.eat(&Tok::Comma) {
                    self.expect(&Tok::RBrace)?;
                    break;
                }
            }
            let span = start.to(self.prev_span());
            e = match e.kind {
                ExprKind::Con(c) => Expr {
                    kind: ExprKind::RecordCon(c, fs),
                    span,
                },
                _ => {
                    let mut upd = Vec::new();
                    for (f, v) in fs {
                        match v {
                            Some(v) => upd.push((f, v)),
                            None => {
                                self.error_at(
                                    f.span,
                                    "a record update needs `field = value`".into(),
                                    "missing `= value`".into(),
                                );
                                return Err(());
                            }
                        }
                    }
                    Expr {
                        kind: ExprKind::RecordUpd(Box::new(e), upd),
                        span,
                    }
                }
            };
        }
        Ok(e)
    }

    fn aexp1(&mut self) -> PResult<Expr> {
        let start = self.span();
        let kind = match self.cur() {
            Tok::VarId(q, n) => {
                self.bump();
                ExprKind::Var(QName {
                    qual: q,
                    name: n,
                    span: start,
                })
            }
            Tok::ConId(q, n) => {
                self.bump();
                ExprKind::Con(QName {
                    qual: q,
                    name: n,
                    span: start,
                })
            }
            Tok::Int(n) => {
                self.bump();
                ExprKind::Lit(Lit::Int(n))
            }
            Tok::Float(x) => {
                self.bump();
                ExprKind::Lit(Lit::Frac(x))
            }
            Tok::Char(c) => {
                self.bump();
                ExprKind::Lit(Lit::Char(c))
            }
            Tok::Str(s) => {
                self.bump();
                ExprKind::Lit(Lit::Str(s))
            }
            Tok::LParen => return self.paren_expr(),
            Tok::LBracket => return self.bracket_expr(),
            _ => return self.expected("an expression"),
        };
        Ok(Expr {
            kind,
            span: start.to(self.prev_span()),
        })
    }

    fn paren_expr(&mut self) -> PResult<Expr> {
        let start = self.span();
        self.bump();
        let done = |p: &Parser, kind| Expr {
            kind,
            span: start.to(p.prev_span()),
        };
        if self.eat(&Tok::RParen) {
            return Ok(done(self, ExprKind::Con(QName::unqual("()", start))));
        }
        // `(,)`, `(,,)` and tuple sections starting with a comma.
        if self.at(&Tok::Comma) {
            let mut n = 1;
            let save = self.save();
            while self.eat(&Tok::Comma) {
                n += 1;
            }
            if self.eat(&Tok::RParen) {
                let name = format!("({})", ",".repeat(n - 1));
                return Ok(done(self, ExprKind::Con(QName::unqual(name, start))));
            }
            self.restore(save);
            return self.tuple_section(start, Vec::new());
        }
        // `(op)` and right sections `(op e)`; `(- e)` is negation.
        if let Some((op, n)) = self.qop()
            && !(op.name == "-" && op.qual.is_none())
        {
            self.bump_n(n);
            if self.eat(&Tok::RParen) {
                let kind = if op.is_con() {
                    ExprKind::Con(op)
                } else {
                    ExprKind::Var(op)
                };
                return Ok(done(self, kind));
            }
            let e = self.infix_expr(false)?;
            self.expect(&Tok::RParen)?;
            return Ok(done(self, ExprKind::RightSection(op, Box::new(e))));
        }
        if self.at_varsym("-") && self.peek_real(1) == &Tok::RParen {
            self.bump();
            self.bump();
            return Ok(done(
                self,
                ExprKind::Var(QName::unqual("-", start.to(self.prev_span()))),
            ));
        }
        let e = self.infix_expr(true)?;
        // Left section `(e op)`.
        if let Some((op, n)) = self.qop()
            && self.peek_real(n) == &Tok::RParen
        {
            self.bump_n(n);
            self.bump();
            return Ok(done(self, ExprKind::LeftSection(Box::new(e), op)));
        }
        let e = if self.at(&Tok::DColon) {
            self.bump();
            let t = self.sig_type()?;
            let span = e.span.to(self.prev_span());
            Expr {
                kind: ExprKind::Typed(Box::new(e), t),
                span,
            }
        } else {
            e
        };
        if self.at(&Tok::Comma) {
            return self.tuple_section(start, vec![Some(e)]);
        }
        self.expect(&Tok::RParen)?;
        Ok(done(self, ExprKind::Paren(Box::new(e))))
    }

    /// The rest of a tuple (possibly with missing components).
    fn tuple_section(&mut self, start: Span, mut parts: Vec<Option<Expr>>) -> PResult<Expr> {
        if parts.is_empty() {
            parts.push(None);
        }
        while self.eat(&Tok::Comma) {
            if matches!(self.cur(), Tok::Comma | Tok::RParen) {
                parts.push(None);
            } else {
                parts.push(Some(self.expr()?));
            }
        }
        self.expect(&Tok::RParen)?;
        let span = start.to(self.prev_span());
        if parts.iter().all(Option::is_some) {
            return Ok(Expr {
                kind: ExprKind::Tuple(parts.into_iter().map(Option::unwrap).collect()),
                span,
            });
        }
        Ok(Expr {
            kind: ExprKind::TupleSection(parts),
            span,
        })
    }

    fn bracket_expr(&mut self) -> PResult<Expr> {
        let start = self.span();
        self.bump();
        let done = |p: &Parser, kind| Expr {
            kind,
            span: start.to(p.prev_span()),
        };
        if self.eat(&Tok::RBracket) {
            return Ok(done(self, ExprKind::Con(QName::unqual("[]", start))));
        }
        let first = self.expr()?;
        if self.eat(&Tok::DotDot) {
            let to = if self.at(&Tok::RBracket) {
                None
            } else {
                Some(Box::new(self.expr()?))
            };
            self.expect(&Tok::RBracket)?;
            return Ok(done(self, ExprKind::Range(Box::new(first), None, to)));
        }
        if self.eat(&Tok::Bar) {
            let mut qs = vec![self.qual()?];
            while self.eat(&Tok::Comma) {
                qs.push(self.qual()?);
            }
            self.expect(&Tok::RBracket)?;
            return Ok(done(self, ExprKind::ListComp(Box::new(first), qs)));
        }
        let mut es = vec![first];
        if self.eat(&Tok::Comma) {
            let second = self.expr()?;
            if self.eat(&Tok::DotDot) {
                let to = if self.at(&Tok::RBracket) {
                    None
                } else {
                    Some(Box::new(self.expr()?))
                };
                self.expect(&Tok::RBracket)?;
                let first = es.pop().unwrap();
                return Ok(done(
                    self,
                    ExprKind::Range(Box::new(first), Some(Box::new(second)), to),
                ));
            }
            es.push(second);
            while self.eat(&Tok::Comma) {
                es.push(self.expr()?);
            }
        }
        self.expect(&Tok::RBracket)?;
        Ok(done(self, ExprKind::List(es)))
    }
}

/// Tokens that cannot begin a block item: seeing one closes an implicit
/// block (parse-error(t)).
fn can_start_item(t: &Tok) -> bool {
    !matches!(
        t,
        Tok::Kw(Kw::In | Kw::Then | Kw::Else | Kw::Of | Kw::Where | Kw::Deriving)
            | Tok::RParen
            | Tok::RBracket
            | Tok::RBrace
            | Tok::Comma
            | Tok::Equals
            | Tok::RArrow
            | Tok::LArrow
            | Tok::Bar
            | Tok::DColon
            | Tok::FatArrow
            | Tok::DotDot
            | Tok::Eof
    )
}

enum TopItem {
    Import(Import),
    Decl(Vec<Decl>),
}

/// `T a b` as head and arguments.
/// A type variable binder of a declaration head: `v` or `(v :: k)`.
fn tyvar_binder(t: &Type) -> Option<(Ident, Option<KindSig>)> {
    match &t.kind {
        TypeKind::Var(v) => Some((
            Ident {
                name: v.clone(),
                span: t.span,
            },
            None,
        )),
        TypeKind::Kinded(inner, k) => {
            let (v, _) = tyvar_binder(inner)?;
            Some((v, Some(k.clone())))
        }
        _ => None,
    }
}

/// The name and the arguments of a declaration head, an instance head or
/// the left side of a type family equation: `T a b`, `(:+:) a b`, or
/// `a :+: b` with one infix operator (TypeOperators). Fixities are not
/// known yet, so a head with more operators has no name.
pub fn decl_head(t: &Type) -> Option<(QName, Vec<&Type>)> {
    if let TypeKind::OpSeq(items) = &t.kind {
        return match items.as_slice() {
            [OpItem::Operand(l), OpItem::Op(op), OpItem::Operand(r)]
                if !op.name.starts_with('\'') && (is_op_name(&op.name) || op.is_con()) =>
            {
                Some((op.clone(), vec![l, r]))
            }
            _ => None,
        };
    }
    let (h, args) = flatten_tyapp(t);
    match &h.kind {
        TypeKind::Con(c) => Some((c.clone(), args)),
        _ => None,
    }
}

pub fn flatten_tyapp(t: &Type) -> (&Type, Vec<&Type>) {
    let mut args = Vec::new();
    let mut h = t;
    while let TypeKind::App(f, a) = &h.kind {
        args.push(&**a);
        h = f;
    }
    args.reverse();
    (h, args)
}

/// `(f p1 .. pn)` or `(p1 `op` p2)` as a function left-hand side.
fn paren_funlhs(p: &Pat) -> Option<(Ident, Vec<Pat>)> {
    match &p.kind {
        PatKind::OpSeq(items) if items.len() == 3 => {
            let (OpItem::Operand(l), OpItem::Op(op), OpItem::Operand(r)) =
                (&items[0], &items[1], &items[2])
            else {
                return None;
            };
            if op.is_con() {
                return None;
            }
            Some((
                Ident {
                    name: op.name.clone(),
                    span: op.span,
                },
                vec![l.clone(), r.clone()],
            ))
        }
        _ => None,
    }
}

impl Parser {
    pub fn finish(self) -> Vec<Diagnostic> {
        let mut errors = self.errors;
        if let Some(sp) = self.too_deep {
            // What failed while the parse unwound is not the user's.
            errors.retain(|d| d.primary_span().is_some_and(|s| s.start < sp.start));
            errors.push(nested_too_deeply(sp));
        }
        errors
    }
}

/// E0003: the program nests deeper than the compiler's stack allows
/// (BUG-0070).
pub fn nested_too_deeply(span: Span) -> Diagnostic {
    Diagnostic::error("the program is nested too deeply")
        .with_code("E0003")
        .with_label(span, "nested too deeply here")
        .with_note(
            "expressions, patterns and types can nest only as deeply as the compiler's stack \
             allows; split this one into smaller definitions",
        )
}
