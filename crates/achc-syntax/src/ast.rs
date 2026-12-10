//! Abstract syntax of Haskell 2010 modules. Operator applications are kept
//! as flat sequences; fixity resolution happens in the renamer.

use cirka_diagnostics::Span;

#[derive(Clone, Debug, PartialEq)]
pub struct Ident {
    pub name: String,
    pub span: Span,
}

/// A possibly qualified name (`x`, `M.x`, `+`, `M.:+`).
#[derive(Clone, Debug, PartialEq)]
pub struct QName {
    pub qual: Option<String>,
    pub name: String,
    pub span: Span,
}

impl QName {
    pub fn unqual(name: impl Into<String>, span: Span) -> QName {
        QName {
            qual: None,
            name: name.into(),
            span,
        }
    }

    /// Constructor names start with an upper-case letter or `:`; the
    /// special constructors are `()`, `[]` and `(,..)`.
    pub fn is_con(&self) -> bool {
        is_con_name(&self.name)
    }

    pub fn text(&self) -> String {
        match &self.qual {
            Some(q) => format!("{q}.{}", self.name),
            None => self.name.clone(),
        }
    }
}

pub fn is_con_name(n: &str) -> bool {
    n.starts_with(|c: char| c.is_uppercase() || c == ':' || c == '(' || c == '[')
}

pub fn is_op_name(n: &str) -> bool {
    !n.starts_with(|c: char| c.is_alphanumeric() || c == '_' || c == '(' || c == '[')
}

#[derive(Clone, Debug, PartialEq)]
pub struct Module {
    pub name: Option<Ident>,
    pub exports: Option<Vec<Export>>,
    pub imports: Vec<Import>,
    pub decls: Vec<Decl>,
    /// `{-# LANGUAGE ... #-}` extensions.
    pub extensions: Vec<(String, Span)>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Export {
    Var(QName),
    /// `T`, `T(..)`, `T(A, b)`.
    Thing(QName, Option<ItemList>),
    Module(Ident),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ItemList {
    All,
    Some(Vec<Ident>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Import {
    pub module: Ident,
    pub qualified: bool,
    pub alias: Option<Ident>,
    pub hiding: bool,
    pub items: Option<Vec<ImportItem>>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ImportItem {
    Var(Ident),
    Thing(Ident, Option<ItemList>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Assoc {
    Left,
    Right,
    None,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Decl {
    TypeSig(Vec<Ident>, Type, Span),
    Fixity(Assoc, u8, Vec<Ident>, Span),
    /// One clause of a function: `f p1 .. pn rhs` or `p1 `op` p2 rhs`.
    Fun(Ident, Vec<Pat>, Rhs, Span),
    /// A pattern binding `p = e` (a variable binding is `Fun` with no
    /// arguments).
    PatBind(Pat, Rhs, Span),
    Data(DataDecl),
    TypeSyn(Ident, Vec<Ident>, Type, Span),
    /// A standalone kind signature `type T :: k`.
    KindSig(Ident, KindSig, Span),
    Class(ClassDecl),
    Instance(InstDecl),
    Default(Vec<Type>, Span),
    Foreign(ForeignDecl),
    /// A type or data family (TypeFamilies, FEAT-0141), also an associated
    /// one in a class body.
    Family(FamilyDecl),
    /// An equation of a type family: a `type instance`, an associated type
    /// instance (an instance body) or default (a class body).
    TyInst(TyFamEqn),
    /// A `data instance` / `newtype instance`, also an associated one in
    /// an instance body.
    DataInst(DataInstDecl),
}

impl Decl {
    pub fn span(&self) -> Span {
        match self {
            Decl::TypeSig(_, _, s)
            | Decl::Fixity(_, _, _, s)
            | Decl::Fun(_, _, _, s)
            | Decl::PatBind(_, _, s)
            | Decl::TypeSyn(_, _, _, s)
            | Decl::KindSig(_, _, s)
            | Decl::Default(_, s) => *s,
            Decl::Data(d) => d.span,
            Decl::Class(c) => c.span,
            Decl::Instance(i) => i.span,
            Decl::Foreign(f) => f.span,
            Decl::Family(f) => f.span,
            Decl::TyInst(e) => e.span,
            Decl::DataInst(d) => d.data.span,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DataDecl {
    pub newtype: bool,
    pub context: Vec<Constraint>,
    pub name: Ident,
    pub params: Vec<Ident>,
    /// Kind signatures of the parameters (`data P (f :: Type -> Type)`).
    pub param_kinds: Vec<Option<KindSig>>,
    pub cons: Vec<ConDecl>,
    pub deriving: Vec<QName>,
    pub span: Span,
    /// The kind written after the head (`data T :: Type -> Type where`).
    pub kind_sig: Option<KindSig>,
    /// Declared with GADT syntax (`where`), also when the block is empty.
    pub gadt_syntax: bool,
}

impl DataDecl {
    /// The parameters with their kinds: `params`, then one synthesized
    /// parameter `$k1`, `$k2`, .. per argument arrow of `kind_sig`
    /// (`data T :: Type -> Type where` has the one parameter `$k1`).
    pub fn all_params(&self) -> Vec<(String, Option<KindSig>)> {
        let mut out: Vec<(String, Option<KindSig>)> = self
            .params
            .iter()
            .enumerate()
            .map(|(i, p)| (p.name.clone(), self.param_kinds.get(i).cloned().flatten()))
            .collect();
        let mut k = self.kind_sig.as_ref();
        let mut n = 0;
        while let Some(KindSig::Arrow(a, r)) = k {
            n += 1;
            out.push((format!("$k{n}"), Some((**a).clone())));
            k = Some(&**r);
        }
        out
    }
}

/// A type or data family: `type family F a b :: k [where eqs]`,
/// `data family D a :: k`, or an associated `type F a :: k` / `data D a`
/// in a class body (FEAT-0141).
#[derive(Clone, Debug, PartialEq)]
pub struct FamilyDecl {
    /// A data family.
    pub data: bool,
    pub name: Ident,
    pub params: Vec<Ident>,
    pub param_kinds: Vec<Option<KindSig>>,
    /// The result kind (`:: k`).
    pub kind_sig: Option<KindSig>,
    /// The equations of a closed type family, in order.
    pub closed: Option<Vec<TyFamEqn>>,
    pub span: Span,
}

/// An equation `F t1 .. tn = s` of a type family.
#[derive(Clone, Debug, PartialEq)]
pub struct TyFamEqn {
    pub family: QName,
    pub args: Vec<Type>,
    pub rhs: Type,
    pub span: Span,
}

/// `data instance D t1 .. tn = cons` (or `newtype instance`): `data` is
/// the declaration of the instance's representation type; its name is the
/// family's, and its parameters are empty (the instance's type variables
/// are those of `args`).
#[derive(Clone, Debug, PartialEq)]
pub struct DataInstDecl {
    pub family: QName,
    pub args: Vec<Type>,
    pub data: DataDecl,
}

/// A type variable binder `v` or `(v :: k)`.
pub type TyVarBinder = (Ident, Option<KindSig>);

#[derive(Clone, Debug, PartialEq)]
pub struct ConDecl {
    pub name: Ident,
    /// An explicit `forall vs.`: in H98 syntax the existential variables;
    /// in GADT syntax all the variables of the signature (`None` there
    /// quantifies over the free variables implicitly).
    pub forall: Option<Vec<TyVarBinder>>,
    /// The constructor's own context (`Show a =>`), whose dictionaries the
    /// value stores; unlike `DataDecl::context`. An equality `a ~ b` is the
    /// constraint with the class `~`.
    pub context: Vec<Constraint>,
    pub fields: ConFields,
    /// GADT syntax: the result type of the signature (`T Int`). `None` in
    /// H98 syntax, where the result is `T params`.
    pub result: Option<Type>,
    /// Declared in infix form (`Int :+ Int`, ``Int `MkFoo` Int``): derived
    /// `Show` and `Read` use the infix form (Haskell 2010 §11.4).
    pub infix: bool,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ConFields {
    /// Positional fields; `true` marks a strict field (`!T`).
    Plain(Vec<(Type, bool)>),
    Record(Vec<(Vec<Ident>, Type, bool)>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClassDecl {
    pub context: Vec<Constraint>,
    pub name: Ident,
    pub params: Vec<Ident>,
    pub param_kinds: Vec<Option<KindSig>>,
    /// FunctionalDependencies: `| a b -> c, c -> a`.
    pub fundeps: Vec<FunDep>,
    pub decls: Vec<Decl>,
    pub span: Span,
}

/// A functional dependency `from.. -> to..` of a class (its parameters).
#[derive(Clone, Debug, PartialEq)]
pub struct FunDep {
    pub from: Vec<Ident>,
    pub to: Vec<Ident>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InstDecl {
    pub context: Vec<Constraint>,
    pub class: QName,
    pub types: Vec<Type>,
    pub decls: Vec<Decl>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ForeignDecl {
    pub import: bool,
    pub callconv: Ident,
    pub entity: Option<String>,
    pub name: Ident,
    pub ty: Type,
    pub span: Span,
    /// Set for a function of an `extern "C"` block (FEAT-0130).
    pub ext: Option<ExternAttrs>,
}

/// What an `extern "C"` block adds to its functions (CirkaExtern,
/// 08-ffi.md §7.4). The block itself becomes `data T` and `foreign import
/// ccall` declarations.
#[derive(Clone, Debug, PartialEq)]
pub struct ExternAttrs {
    /// The block's position among the module's extern blocks.
    pub block: usize,
    /// `link "name"`: a C library to link.
    pub link: Option<String>,
    /// `free with h`: the function of the block that frees the result.
    pub free_with: Option<Ident>,
    /// The opaque types (`type T`) of the block.
    pub opaque: Vec<String>,
}

/// A class constraint `C t1 .. tn`.
#[derive(Clone, Debug, PartialEq)]
pub struct Constraint {
    pub class: QName,
    pub types: Vec<Type>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Type {
    pub kind: TypeKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TypeKind {
    Var(String),
    /// Type constructor, including `()`, `[]`, `->`, `(,)`.
    Con(QName),
    App(Box<Type>, Box<Type>),
    Fun(Box<Type>, Box<Type>),
    List(Box<Type>),
    Tuple(Vec<Type>),
    /// `ctx => t` (in signatures).
    Qual(Vec<Constraint>, Box<Type>),
    /// `forall a b. t` (RankNTypes / ScopedTypeVariables).
    /// `forall a (b :: k). t`; the kinds are optional.
    Forall(Vec<(Ident, Option<KindSig>)>, Box<Type>),
    /// `(t :: k)` (KindSignatures).
    Kinded(Box<Type>, KindSig),
    /// `a %m -> b` / `a ⊸ b` (LinearTypes).
    MulFun(Multiplicity, Box<Type>, Box<Type>),
    /// A data constructor used as a type (DataKinds): `'Z`, or `Z` when no
    /// type `Z` is in scope (the renamer decides), `'[]`, `'(,)`, `':`.
    Promoted(QName),
    /// A type-level list `'[t1, .., tn]` (or `[t1, .., tn]` with two or
    /// more elements).
    PromotedList(Vec<Type>),
    /// A type-level tuple `'(t1, .., tn)`.
    PromotedTuple(Vec<Type>),
    /// A type-level literal (DataKinds, FEAT-0144): a natural number of
    /// kind `Nat` or a string of kind `Symbol`.
    Lit(TyLit),
    /// Types and infix type operators before fixity resolution
    /// (TypeOperators): `a :+: b`, `x ': xs`, ``a `Either` b``. The renamer
    /// turns it into applications of the operators.
    OpSeq(Vec<OpItem<Type>>),
}

/// A type-level literal (FEAT-0144).
#[derive(Clone, Debug, PartialEq)]
pub enum TyLit {
    Nat(u128),
    Symbol(String),
}

/// The multiplicity of an arrow (LinearTypes).
#[derive(Clone, Debug, PartialEq)]
pub enum Multiplicity {
    /// `%0` (aCHC: an argument that is not used).
    Zero,
    /// `%1`, `%One`, `⊸`.
    One,
    /// `%Many` (the same as `->`).
    Many,
    /// `%m`: multiplicity polymorphism.
    Var(String),
}

/// A kind written in the source (KindSignatures): `*` / `Type` and arrows;
/// with DataKinds and PolyKinds also kind variables and data types used as
/// kinds (14-achc-advanced.md §2.8).
#[derive(Clone, Debug, PartialEq)]
pub enum KindSig {
    Star,
    /// `LType`: linear-only value types (03-type-system.md §1).
    LType,
    Arrow(Box<KindSig>, Box<KindSig>),
    /// `Constraint` (ConstraintKinds).
    Constraint,
    /// A kind variable (PolyKinds).
    Var(String),
    /// A data type used as a kind, or a type synonym of a kind (`Nat`,
    /// `Bool`, `Effect`), applied with `App`.
    Con(QName),
    App(Box<KindSig>, Box<KindSig>),
    /// `[k]`.
    List(Box<KindSig>),
    /// `(k1, .., kn)`.
    Tuple(Vec<KindSig>),
}

impl KindSig {
    /// The kind variables, in order of first occurrence.
    pub fn vars(&self, out: &mut Vec<String>) {
        match self {
            KindSig::Var(v) => {
                if !out.contains(v) {
                    out.push(v.clone());
                }
            }
            KindSig::Arrow(a, b) | KindSig::App(a, b) => {
                a.vars(out);
                b.vars(out);
            }
            KindSig::List(a) => a.vars(out),
            KindSig::Tuple(ks) => ks.iter().for_each(|k| k.vars(out)),
            KindSig::Star | KindSig::LType | KindSig::Constraint | KindSig::Con(_) => {}
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rhs {
    pub body: RhsBody,
    pub wheres: Vec<Decl>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RhsBody {
    Plain(Expr),
    Guarded(Vec<GuardedExpr>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct GuardedExpr {
    pub guards: Vec<Stmt>,
    pub body: Expr,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Lit {
    Int(u128),
    Frac(f64),
    /// A character's code point; it may be a surrogate (U+D800–DFFF),
    /// which Haskell's `Char` includes (BUG-0068).
    Char(u32),
    Str(LitStr),
}

/// A character literal for dumps and messages (`{:?}` of the `char`;
/// a surrogate, which is no `char`, as `'\u{d800}'`).
pub fn show_char(c: u32) -> String {
    match char::from_u32(c) {
        Some(ch) => format!("{ch:?}"),
        None => format!("'\\u{{{c:x}}}'"),
    }
}

/// The text of a string literal. Its characters may be surrogates
/// (`"\xD800"`, BUG-0068), which Rust's `String` cannot hold, so it is
/// kept in generalized UTF-8: a surrogate is the three bytes its code
/// would encode to. Without surrogates the bytes are UTF-8.
#[derive(Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LitStr(Vec<u8>);

impl LitStr {
    /// Appends a character (a code point up to U+10FFFF).
    pub fn push(&mut self, c: u32) {
        match char::from_u32(c) {
            Some(ch) => {
                let mut b = [0; 4];
                self.0.extend_from_slice(ch.encode_utf8(&mut b).as_bytes());
            }
            None => self.0.extend_from_slice(&[
                0xE0 | (c >> 12) as u8,
                0x80 | ((c >> 6) & 0x3F) as u8,
                0x80 | (c & 0x3F) as u8,
            ]),
        }
    }

    /// The text, unless it has a surrogate.
    pub fn as_str(&self) -> Option<&str> {
        std::str::from_utf8(&self.0).ok()
    }

    /// The text with each surrogate replaced by U+FFFD (for the strings
    /// that name things: foreign entities, libraries, type-level
    /// symbols).
    pub fn to_string_lossy(&self) -> String {
        self.codes()
            .map(|c| char::from_u32(c).unwrap_or('\u{FFFD}'))
            .collect()
    }

    /// The generalized UTF-8 bytes.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// The characters' code points.
    pub fn codes(&self) -> impl Iterator<Item = u32> + '_ {
        let b = &self.0;
        let mut i = 0;
        std::iter::from_fn(move || {
            let b0 = u32::from(*b.get(i)?);
            let (n, first) = match b0 {
                0..=0x7F => (1, b0),
                0xC0..=0xDF => (2, b0 & 0x1F),
                0xE0..=0xEF => (3, b0 & 0x0F),
                _ => (4, b0 & 0x07),
            };
            let c = b[i + 1..i + n]
                .iter()
                .fold(first, |c, &x| (c << 6) | (u32::from(x) & 0x3F));
            i += n;
            Some(c)
        })
    }
}

impl From<&str> for LitStr {
    fn from(s: &str) -> Self {
        LitStr(s.as_bytes().to_vec())
    }
}

impl From<String> for LitStr {
    fn from(s: String) -> Self {
        LitStr(s.into_bytes())
    }
}

impl std::fmt::Debug for LitStr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(s) = self.as_str() {
            return write!(f, "{s:?}");
        }
        f.write_str("\"")?;
        for c in self.codes() {
            match char::from_u32(c) {
                Some(ch) => write!(f, "{}", ch.escape_debug())?,
                None => write!(f, "\\u{{{c:x}}}")?,
            }
        }
        f.write_str("\"")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

/// An element of an unresolved operator sequence.
#[derive(Clone, Debug, PartialEq)]
pub enum OpItem<T> {
    Operand(T),
    /// A binary operator (symbol or back-quoted identifier).
    Op(QName),
    /// Prefix `-` (expressions and negative literal patterns).
    Neg(Span),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExprKind {
    Var(QName),
    Con(QName),
    Lit(Lit),
    App(Box<Expr>, Box<Expr>),
    /// `e1 op e2 op ...` before fixity resolution.
    OpSeq(Vec<OpItem<Expr>>),
    Lam(Vec<Pat>, Box<Expr>),
    Let(Vec<Decl>, Box<Expr>),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    /// `if | g -> e | ...` (MultiWayIf).
    MultiIf(Vec<GuardedExpr>),
    Case(Box<Expr>, Vec<Alt>),
    /// `\case` (LambdaCase).
    LamCase(Vec<Alt>),
    Do(Vec<Stmt>),
    Tuple(Vec<Expr>),
    /// `(, e)` / `(e ,)` (TupleSections); `None` is a missing component.
    TupleSection(Vec<Option<Expr>>),
    List(Vec<Expr>),
    /// `[a ..]`, `[a, b ..]`, `[a .. c]`, `[a, b .. c]`.
    Range(Box<Expr>, Option<Box<Expr>>, Option<Box<Expr>>),
    ListComp(Box<Expr>, Vec<Stmt>),
    /// `(e op)`.
    LeftSection(Box<Expr>, QName),
    /// `(op e)`.
    RightSection(QName, Box<Expr>),
    Typed(Box<Expr>, Type),
    RecordCon(QName, Vec<(QName, Option<Expr>)>),
    RecordUpd(Box<Expr>, Vec<(QName, Expr)>),
    /// Parentheses (kept so that `(a + b) * c` is not re-associated).
    Paren(Box<Expr>),
    /// Placeholder after a syntax error.
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Alt {
    pub pat: Pat,
    pub rhs: Rhs,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stmt {
    Bind(Pat, Expr, Span),
    Let(Vec<Decl>, Span),
    Expr(Expr),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pat {
    pub kind: PatKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PatKind {
    Var(Ident),
    Wild,
    Lit(Lit),
    /// `-1`, `-1.5`.
    NegLit(Lit),
    Con(QName, Vec<Pat>),
    /// `p1 : p2` etc. before fixity resolution.
    OpSeq(Vec<OpItem<Pat>>),
    Tuple(Vec<Pat>),
    List(Vec<Pat>),
    As(Ident, Box<Pat>),
    Lazy(Box<Pat>),
    Bang(Box<Pat>),
    Record(QName, Vec<(QName, Option<Pat>)>),
    Paren(Box<Pat>),
    Typed(Box<Pat>, Type),
    Error,
}
