//! Bidirectional elaboration of the resolved program into TT, with
//! multiplicity (QTT) checking, universes, data declarations and the
//! compilation of clauses into case trees (spec-v0.0.1.md §4).

use crate::eval::*;
use crate::tt::*;
use cirka_diagnostics::{Diagnostic, Span};
use cirkalang_resolve::rast::{self, ExprKind, PatKind};
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

mod coerce;
mod order;
mod raii;
mod refined_instances;
mod runtime_types;
mod send;
mod traits;
mod used;
mod variance;
use coerce::Coercion;
use refined_instances::{InstanceSite, InstanceType};
use runtime_types::TypeArg;
use traits::{Goal, Pending, Search};

type SLit = cirkalang_resolve::rast::Lit;

#[derive(Clone, Debug, Default)]
struct Usage {
    m: Option<Mult>,
    spans: Vec<Span>,
}

impl Usage {
    fn mult(&self) -> Mult {
        self.m.unwrap_or(Mult::Zero)
    }
}

/// The elaboration context.
#[derive(Clone, Default)]
struct Cxt {
    env: Env,
    names: Vec<Name>,
    /// Type of each variable, in the context of the variables before it.
    tys: Vec<Term>,
    mults: Vec<Mult>,
    /// Bound (abstracted by inserted metas) rather than defined.
    bound: Vec<bool>,
    spans: Vec<Span>,
    /// Source names in scope.
    scope: Vec<(String, u32)>,
    uses: Vec<Usage>,
    /// Expressions of the current scope whose value may hold a linear value
    /// that its type does not show (spec-v0.0.2.md §5.1).
    holders: Vec<Span>,
    /// Binders that are linear because their value holds the linear value
    /// created at the span (for messages).
    holds: HashMap<u32, Span>,
    /// Shapes learnt by splitting (for "missing case" examples).
    shapes: HashMap<u32, Shape>,
    /// Bound variables that dependent pattern matching has given a value
    /// (the indices of a constructor): a column on one of them is split
    /// knowing it (`match (xs, n)` with `xs : Vect n a`).
    refined: HashSet<u32>,
}

/// The parameters and result of the type of an extern function.
struct ExternShape {
    /// Each type with the level of its context.
    params: Vec<(Val, u32)>,
    /// The result, without `IO` when `io`.
    result: Val,
    io: bool,
    lvl: u32,
}

/// What [`Elab::export_bad_fun_ptr`] found in the type of an exported
/// function (E1277).
struct BadFunPtr {
    /// The `FunPtr f` whose `f` is not a C function type, or the type that
    /// is nested too deep, and its level.
    ty: Val,
    lvl: u32,
    /// Whether `ty` is nested more than [`EXPORT_TYPE_DEPTH`] levels deep.
    too_deep: bool,
    /// The fields of structs and unions that lead to it, outermost first:
    /// the record, the field's name and its place.
    fields: Vec<(GName, String, Span)>,
}

#[cfg(test)]
thread_local! {
    /// The calls of [`Elab::export_bad_fun_ptr`] on this thread: the tests
    /// of its memo bound how many types it visits (BUG-0199).
    static EXPORT_WALK_VISITS: Cell<u64> = const { Cell::new(0) };
}

/// The calls of [`Elab::export_bad_fun_ptr`] on this thread so far.
#[cfg(test)]
pub(crate) fn export_walk_visits() -> u64 {
    EXPORT_WALK_VISITS.with(Cell::get)
}

#[cfg(test)]
thread_local! {
    /// The calls of [`Elab::check`] and [`Elab::infer_with`] on this
    /// thread: the tests bound how many a list literal takes per element
    /// (BUG-0069).
    static ELAB_CALLS: Cell<u64> = const { Cell::new(0) };
}

/// The calls of [`Elab::check`] and [`Elab::infer_with`] on this thread so
/// far.
#[cfg(test)]
pub(crate) fn elab_calls() -> u64 {
    ELAB_CALLS.with(Cell::get)
}

/// The state of [`Elab::export_bad_fun_ptr`].
#[derive(Default)]
struct ExportWalk {
    /// The structs and unions already checked.
    records: Vec<GName>,
    /// The steps on the way to the type being checked: a data type that
    /// wraps one value, instantiated and compared after evaluation
    /// (`Some`), or a pointer (`None`).
    stack: Vec<Option<DataKey>>,
    /// The lowest index of `stack` that a skipped cycle went back to,
    /// since the walk of the innermost function pointer type being checked
    /// began (`None`: no skip). Its walk depends on the frames from outside
    /// it when this is below the length of `stack` at its start.
    anchor: Option<usize>,
    /// The function pointer types that passed (BUG-0199): `f` of
    /// `FunPtr f` by [`Ev::folded_key`], and the deepest depth at which it
    /// passed with no help from the frames outside its walk (see
    /// [`Elab::export_bad_fun_ptr`] for why a type met again at that depth
    /// or a shallower one passes again).
    passed: HashMap<String, u32>,
    /// The function pointer types that passed with help from frames
    /// outside their walk (a skipped cycle went back to one): by
    /// [`Ev::folded_key`] and `stack` (printed) as it was at the start of
    /// the walk, the deepest depth at which it passed there and the lowest
    /// index of `stack` that its skips went back to. Reused only at exactly
    /// that stack.
    passed_at: HashMap<(String, String), (u32, usize)>,
}

/// The C type of a value (spec-v0.0.6.md §1.3).
#[derive(Clone, Copy, PartialEq, Eq)]
enum CVal {
    /// A scalar: the C type of `Foreign` (qualified name) or the primitive
    /// type that it is passed as.
    Scalar(&'static str),
    /// A struct or union of an extern block.
    Record(GName),
    /// `CArray n a`.
    Array,
}

/// The scalar C types of `Foreign`.
const FOREIGN_SCALARS: &[&str] = &[
    "Foreign.CChar",
    "Foreign.CUChar",
    "Foreign.CShort",
    "Foreign.CUShort",
    "Foreign.CInt",
    "Foreign.CUInt",
    "Foreign.CLong",
    "Foreign.CULong",
    "Foreign.CLLong",
    "Foreign.CULLong",
    "Foreign.CSize",
    "Foreign.CSSize",
    "Foreign.CFloat",
    "Foreign.CDouble",
    "Foreign.CBool",
    "Foreign.Ptr",
    "Foreign.FunPtr",
];

/// A binder pushed while the elaborator records them
/// ([`Elab::record_binders`]): where it is, and its type as a value, to be
/// printed when the metas are solved ([`Elab::binder_types`]).
struct BinderRec {
    span: Span,
    name: String,
    mult: Mult,
    /// The level of the context the type is in.
    lvl: u32,
    /// The names of that context, for printing.
    names: Vec<Name>,
    ty: Val,
}

/// What `enter_scope` saves.
struct Scope {
    uses: Vec<Usage>,
    holders: Vec<Span>,
}

/// An argument assumed used once until its type is known (see
/// `defer_resource_free`).
struct DeferredRf {
    cx: Cxt,
    ty: Val,
    /// The linear variables it consumed.
    linear: Vec<(Rc<str>, Span)>,
    /// The first holder it captured.
    holder: Option<Span>,
    code: &'static str,
    what: &'static str,
}

#[derive(Clone)]
enum Shape {
    Con(String, Vec<u32>),
    Lit(String),
}

impl Cxt {
    fn lvl(&self) -> u32 {
        self.env.len() as u32
    }

    fn lookup(&self, x: &str) -> Option<u32> {
        self.scope.iter().rev().find(|(n, _)| n == x).map(|p| p.1)
    }

    fn ix(&self, l: u32) -> u32 {
        self.lvl() - 1 - l
    }
}

/// A row of the match compiler. Its right-hand side is borrowed from the
/// program: a match nested in another one's branch is not copied for each
/// enclosing match (BUG-0069).
#[derive(Clone)]
struct Row<'e> {
    pats: Vec<(u32, rast::Pat)>,
    binds: Vec<(String, u32)>,
    rhs: &'e rast::Expr,
    clause: usize,
}

/// An alternative of a match as [`Elab::elab_case`] takes it: borrowed
/// from the program, or made for an `if` (whose patterns are `True` and
/// `False`). The branches of an `if` are not copied (BUG-0069): a chain of
/// `else if` would be copied once per `if`.
struct AltRef<'e> {
    pat: Cow<'e, rast::Pat>,
    rhs: &'e rast::Expr,
}

impl<'e> AltRef<'e> {
    fn of(alts: &'e [rast::Alt]) -> Vec<AltRef<'e>> {
        alts.iter()
            .map(|a| AltRef {
                pat: Cow::Borrowed(&a.pat),
                rhs: &a.rhs,
            })
            .collect()
    }
}

/// `f(a, b)` (FEAT-0306): the function so far, the tuple, its components
/// (and whether each is written without parentheses) and the type of the
/// parameter the tuple was given to.
struct TupleCall {
    callee: Span,
    tuple: Span,
    parts: Vec<(Span, bool)>,
    expected: String,
    /// The number of errors, and of such calls reported, before the
    /// components were checked: the type of the tuple is shown only when
    /// they have no errors of their own.
    errors_before: usize,
    calls_before: usize,
}

/// Two function types that differ in a precondition (FEAT-0305): the
/// preconditions where they differ, shown (`None` on a side without one),
/// and the explicit parameters of the actual type before that point and in
/// all, named for a lambda.
struct PreconditionDiff {
    expected: Option<String>,
    actual: Option<String>,
    before: Vec<String>,
    all: Vec<String>,
}

/// Names for the parameters of a lambda: the binders' own, or `x1`, `x2`…
/// for one that has none (`_`, a generated name) or repeats one.
fn lambda_names(binders: &[Name]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (i, x) in binders.iter().enumerate() {
        let named = x.starts_with(|c: char| c.is_lowercase())
            && x.chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '\'')
            && !out.iter().any(|o| **o == **x);
        out.push(if named {
            x.to_string()
        } else {
            format!("x{}", i + 1)
        });
    }
    out
}

/// `s` can be the head of an application as it is: an atom or an
/// application, with no operator or keyword outside parentheses.
pub(crate) fn applies_as_head(s: &str) -> bool {
    let cs: Vec<char> = s.chars().collect();
    let mut depth = 0usize;
    let mut in_string = false;
    let mut word = String::new();
    let keyword = |w: &str| {
        matches!(
            w,
            "if" | "then"
                | "else"
                | "case"
                | "of"
                | "let"
                | "in"
                | "do"
                | "match"
                | "where"
                | "with"
        )
    };
    for (i, &ch) in cs.iter().enumerate() {
        if in_string {
            in_string = ch != '"';
            continue;
        }
        if ch.is_alphanumeric() || ch == '_' || ch == '\'' {
            word.push(ch);
            continue;
        }
        if depth == 0 && keyword(&word) {
            return false;
        }
        word.clear();
        match ch {
            '"' => in_string = true,
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            ' ' => {}
            // `.` in a name qualifies it; between spaces it composes
            // (`f . g`).
            '.' if i > 0 && cs[i - 1] != ' ' && cs.get(i + 1).is_some_and(|c| *c != ' ') => {}
            _ if depth > 0 => {}
            _ => return false,
        }
    }
    !(depth == 0 && keyword(&word))
}

/// `s` is in parentheses as a whole: `(a + b)`, not `(a) + (b)`.
fn parenthesized(s: &str) -> bool {
    if !s.starts_with('(') {
        return false;
    }
    let mut depth = 0usize;
    let mut in_string = false;
    let mut chars = s.char_indices().peekable();
    while let Some((i, ch)) = chars.next() {
        match ch {
            '"' => in_string = !in_string,
            '\\' if in_string => {
                chars.next();
            }
            '(' if !in_string => depth += 1,
            ')' if !in_string => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return i + 1 == s.len();
                }
            }
            _ => {}
        }
    }
    false
}

/// `e` needs no parentheses as an argument.
fn is_atomic(e: &rast::Expr) -> bool {
    matches!(
        e.kind,
        ExprKind::Local(_)
            | ExprKind::Global(_)
            | ExprKind::Lit(_)
            | ExprKind::Hole(_)
            | ExprKind::Wildcard
            | ExprKind::Type
            | ExprKind::LType
            | ExprKind::Unit
            | ExprKind::Tuple(_)
            | ExprKind::List(_)
    )
}

/// What a match is, for its messages.
enum MatchKind {
    /// The clauses of the function with this (qualified) name.
    Clauses(String),
    /// A `case` (`match`) or `with`.
    Case,
    /// The pattern of a `do` statement `p <- e` (spec-v0.0.3.md §5).
    DoBind,
}

struct ClauseInfo {
    what: MatchKind,
    used: Vec<bool>,
    spans: Vec<Span>,
    top: Vec<u32>,
    span: Span,
    /// The pattern that the enclosing split takes apart (`compile`): where
    /// a match whose first row has no pattern left runs out of stack is
    /// reported (E1010), not at the whole match (BUG-0069).
    split: Option<Span>,
}

enum Unif {
    Ok,
    Absurd,
    Stuck(String),
}

/// How a linear value can be given up (spec-v0.0.2.md §5.3), ordered
/// from the least to the most demanding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum DropStatus {
    /// Only memory: Perceus frees it.
    Free,
    /// It holds a value with a `Drop` or `Release` implementation.
    Fin,
    /// It must be consumed explicitly (E0302).
    Stuck,
}

/// The finalizer of a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fin {
    Drop,
    Release,
}

/// What the elaborator checks, in this order: a type can use the globals
/// whose types an earlier phase checked, or, for data types and
/// constructors, the same phase earlier in the source (E1121); the type of
/// a function can use any function (`order.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// The types of data types and primitive types, and the type aliases.
    DataTypes,
    /// The types of the other primitives and of extern functions.
    Externs,
    /// The types of constructors, with the methods of traits (the fields
    /// of their dictionaries) and the operations of effects.
    Constructors,
    /// The traits (from the types of their dictionaries) and the heads of
    /// implementations.
    Declarations,
    /// The types of the functions, then the bodies.
    Functions,
}

pub struct Elab<'r> {
    rp: &'r rast::Program,
    /// The sources, for the rewrite examples of helps (FEAT-0306).
    pub sources: Option<&'r cirka_diagnostics::SourceMap>,
    /// The rewrites of the calls `f(a, b)` already reported, by the place
    /// of the call: an enclosing one quotes them (FEAT-0306).
    tuple_rewrites: RefCell<HashMap<Span, String>>,
    /// The number of those calls reported.
    tuple_calls: Cell<usize>,
    pub prog: Program,
    metas: Metas,
    meta_spans: RefCell<Vec<Span>>,
    meta_reported: RefCell<Vec<bool>>,
    fuel: Cell<u64>,
    out_of_fuel: Cell<bool>,
    /// Whether the evaluator ran out of fuel because a walk stopped at the
    /// stack budget ([`Ev::with_stack_flag`]): reported as E1010.
    out_of_stack: Cell<bool>,
    /// What the tests make of the comparison made again for the message
    /// of a mismatch ([`Elab::as_compared`]).
    #[cfg(test)]
    replay_fault: Cell<Option<ReplayFault>>,
    fuel_span: Cell<Option<Span>>,
    /// Where the diagnostics of the definition being elaborated start in
    /// `diags`: while an E1010 is among them ([`Elab::too_deep`]), what
    /// failed as its elaboration unwound is not reported. `usize::MAX`
    /// between definitions ([`Elab::end_definition`]).
    def_diags: Cell<usize>,
    /// The definitions reported too deep (E1010) when they were
    /// elaborated last (their signatures): their next elaboration (their
    /// bodies) reports neither E1010 again nor its errors
    /// ([`Elab::nested_too_deeply`]).
    too_deep_defs: RefCell<HashSet<String>>,
    /// Whether the definition being elaborated is among `too_deep_defs`.
    def_too_deep: Cell<bool>,
    pub diags: RefCell<Vec<Diagnostic>>,
    /// The places of declarations already reported as wrong (structs of
    /// extern blocks with fields of no C type): errors in the code made
    /// for them are not reported again.
    muted: RefCell<Vec<Span>>,
    /// Name of the definition being elaborated (for messages).
    current: RefCell<String>,
    /// The definition being elaborated is `partial`: missing cases panic.
    partial: Cell<bool>,
    /// The expected type of the application being inferred (see
    /// `infer_app`).
    app_expect: RefCell<Option<Val>>,
    /// Constraints to solve when more types are known.
    pending: RefCell<Vec<Pending>>,
    /// Sort metas checked against `LType` become `LType` (the variables of
    /// an `impl` of a trait over `LType`) instead of `Type`.
    ltype_vars: Cell<bool>,
    /// Checks that wait until the metas of the definition are solved
    /// (spec-v0.0.2.md §5.1): `(cx, type, sort, span, what)` must be
    /// shareable.
    shareable: RefCell<Vec<(Cxt, Val, Val, Span, &'static str)>>,
    /// Refinement sites (moved to `Program::refine_sites` at the end).
    pub sites: RefCell<Vec<RefineSite>>,
    /// The erased value being elaborated (spec-v0.0.4.md §2.4, BUG-0033):
    /// the level of the context where it starts. `None` at run time and in
    /// the types outside erased values.
    erased: Cell<Option<u32>>,
    /// A type is being elaborated (inside an erased value or not): what
    /// it uses is no evidence.
    in_type: Cell<bool>,
    /// The next expression checked is an erased argument of an application,
    /// with whether the application runs (set by `infer_app`, taken by
    /// [`Elab::check`]).
    direct_arg: Cell<Option<bool>>,
    /// The expression being checked, not one inside it, is an erased
    /// argument of an application, with whether the application runs
    /// (BUG-0075): the checks of the marks made for its refinements run
    /// before the application ([`RefineSite::hoist`]), not with the
    /// argument, which lowering drops.
    direct_now: Cell<Option<bool>>,
    /// The body of a definition is being elaborated (the functions in the
    /// types of declarations must already be total, E0505).
    in_body: Cell<bool>,
    /// Globals used in erased values (moved to `Program::erased_uses` at
    /// the end).
    pub erased_uses: RefCell<Vec<(GName, Span)>>,
    /// Arguments of `ω` parameters whose type was not yet known to be
    /// resource-free, with what they consume (checked at the end).
    deferred_rf: RefCell<Vec<DeferredRf>>,
    /// Linear binders of the definition that are left unused on some path
    /// and may need a finalizer (name, span), for the RAII pass.
    fin_spans: RefCell<Vec<(Name, Span)>>,
    /// The span of the definition, for finalizer errors on binders that
    /// `fin_spans` does not locate.
    fin_span_default: Cell<Span>,
    /// The spans of held linear values that have a finalizer: a holder of
    /// one that is left unused leaks it (W0308).
    fin_held: RefCell<HashSet<Span>>,
    /// Elaborate every item of extern blocks, used or not
    /// (`--extern-items=all`, FEAT-0255).
    pub every_extern_item: bool,
    /// The globals the program uses (`used.rs`), known before the bodies
    /// are elaborated; `None` when every item is.
    used: RefCell<Option<HashSet<GName>>>,
    /// Implementations of extern blocks that instance search chose but
    /// that are not known to be used (elaborated after the others).
    demanded: RefCell<Vec<GName>>,
    /// What is being elaborated (for `unknown_global`).
    phase: Cell<Phase>,
    /// The function whose signature is being elaborated.
    sig_owner: Cell<Option<GName>>,
    /// The signature cycle of each function whose type is in one (E1123,
    /// `order.rs`).
    sig_cycles: RefCell<HashMap<GName, Rc<order::SigCycle>>>,
    /// The uses of function values at types with other refinements, of
    /// the whole program, numbered (`coerce.rs`).
    coercions: RefCell<Vec<Coercion>>,
    /// The metas of the definition that get a refined type when nothing
    /// else solves them (`coerce.rs`): (level, meta, refined type).
    refinement_defaults: RefCell<Vec<(u32, Val, Val)>>,
    /// The definition being elaborated is a type (its value is one, so
    /// lowering leaves it out): it may pass types to any parameter.
    type_def: Cell<bool>,
    /// Arguments that may be types passed at run time, checked when the
    /// metas of the definition are solved (`runtime_types.rs`, BUG-0076).
    runtime_type_args: RefCell<Vec<TypeArg>>,
    /// The types that choose instances, checked for refinements at the end
    /// (`refined_instances.rs`, BUG-0114).
    instance_types: RefCell<Vec<InstanceType>>,
    /// Implicit arguments that code passes at run time (of multiplicity
    /// other than 0, not instances), inferred: their values must not use
    /// erased variables, checked when the metas of the definition are
    /// solved (`runtime_types.rs`).
    runtime_implicits: RefCell<Vec<TypeArg>>,
    /// While the methods of an `impl` are elaborated: the place its
    /// variables are bound at (that of the `impl`) and, by level, the help
    /// that tells how to pass each erased one at run time (`impl_body`).
    impl_var_helps: RefCell<Option<(Span, Vec<Option<String>>)>>,
    /// The binders of the program with the places they are written at and
    /// their types, when asked for ([`Elab::record_binders`]); `None`
    /// (the default) costs nothing.
    binder_log: RefCell<Option<(cirka_diagnostics::FileId, Vec<BinderRec>)>>,
}

fn sp(e: &rast::Expr) -> Span {
    e.span
}

fn mk(kind: ExprKind, span: Span) -> rast::Expr {
    rast::Expr { kind, span }
}

fn app(f: rast::Expr, a: rast::Expr) -> rast::Expr {
    let span = f.span.to(a.span);
    mk(ExprKind::App(Box::new(f), Box::new(a)), span)
}

impl<'r> Elab<'r> {
    pub fn new(rp: &'r rast::Program) -> Elab<'r> {
        let mut prog = Program {
            globals: vec![Global::Missing; rp.globals.len()],
            names: rp.globals.iter().map(|g| g.qualified()).collect(),
            main: rp.main,
            order: Vec::new(),
            builtins: Builtins::default(),
            traits: HashMap::new(),
            impls: HashMap::new(),
            impl_index: HashMap::new(),
            c_records: HashMap::new(),
            totality: HashMap::new(),
            trusted: HashSet::new(),
            measures: HashMap::new(),
            refine_sites: Vec::new(),
            erased_uses: Vec::new(),
            proofs_trusted: false,
            unused: HashSet::new(),
            heights: vec![0; rp.globals.len()],
            impl_var_decls: HashMap::new(),
            v2_files: rp
                .modules
                .iter()
                .filter(|m| m.syntax == cirkalang_resolve::Syntax::V2)
                .map(|m| m.file)
                .collect(),
            variances: HashMap::new(),
            // The modules come after those they import: the root is last.
            root_file: rp.modules.last().map(|m| m.file),
            exports: Vec::new(),
        };
        let f = |n: &str| rp.find("Prelude", n);
        prog.builtins = Builtins {
            bool_: f("Bool"),
            true_: f("True"),
            false_: f("False"),
            unit: f("Unit"),
            mk_unit: f("MkUnit"),
            pair: f("Pair"),
            mk_pair: f("MkPair"),
            mk_ur: f("MkUr"),
            and: f("&&"),
            or: f("||"),
            list: f("List"),
            nil: f("Nil"),
            cons: f("::"),
            nat: f("Nat"),
            zero: f("Z"),
            succ: f("S"),
            bind: f(">>="),
            prim_bind: f("primBind"),
            then: f(">>"),
            num: f("Num"),
            from_int: f("fromInt"),
            negate: f("negate"),
            int: f("Int"),
            uint: f("UInt"),
            float: f("Float"),
            char_: f("Char"),
            string: f("String"),
            io: f("IO"),
            unique: f("Unique"),
            io1: f("IO1"),
            prim_pure: f("primPure"),
            prim_pure1: f("primPure1"),
            prim_bind1: f("primBind1"),
            prim_bind_to1: f("primBindTo1"),
            prim_bind11: f("primBind11"),
            drop_trait: f("Drop"),
            release_trait: f("Release"),
            drop_method: f("drop"),
            release_method: f("release"),
            drop_free: f("dropFree"),
            release_free: f("releaseFree"),
            release_by_drop: f("releaseByDrop"),
            drop_after: f("dropAfter"),
            release_after: f("releaseAfter"),
            drop_after1: f("dropAfter1"),
            release_after1: f("releaseAfter1"),
            result: f("Result"),
            ok: f("Ok"),
            err: f("Err"),
            equal: f("Equal"),
            refl: f("Refl"),
            void: f("Void"),
            rewrite: f("primRewrite"),
            subset_of: f("subsetOf"),
            refine: f("primRefine"),
            coerce: f("primCoerce"),
            send_trait: f("Send"),
            cap: f("Cap"),
            capability: f("Capability"),
            maybe: f("Maybe"),
            nothing: f("Nothing"),
            just: f("Just"),
            has_trait: rp.find(EFFECT_MODULE, "Has"),
            handlers: rp.find(EFFECT_MODULE, "Handlers"),
        };
        Elab {
            rp,
            sources: None,
            tuple_rewrites: RefCell::new(HashMap::new()),
            tuple_calls: Cell::new(0),
            prog,
            metas: Metas::default(),
            meta_spans: RefCell::new(Vec::new()),
            meta_reported: RefCell::new(Vec::new()),
            fuel: Cell::new(FUEL),
            out_of_fuel: Cell::new(false),
            out_of_stack: Cell::new(false),
            #[cfg(test)]
            replay_fault: Cell::new(None),
            fuel_span: Cell::new(None),
            def_diags: Cell::new(usize::MAX),
            too_deep_defs: RefCell::new(HashSet::new()),
            def_too_deep: Cell::new(false),
            diags: RefCell::new(Vec::new()),
            muted: RefCell::new(Vec::new()),
            current: RefCell::new(String::new()),
            partial: Cell::new(false),
            app_expect: RefCell::new(None),
            pending: RefCell::new(Vec::new()),
            ltype_vars: Cell::new(false),
            shareable: RefCell::new(Vec::new()),
            sites: RefCell::new(Vec::new()),
            erased: Cell::new(None),
            in_type: Cell::new(false),
            direct_arg: Cell::new(None),
            direct_now: Cell::new(None),
            in_body: Cell::new(false),
            erased_uses: RefCell::new(Vec::new()),
            deferred_rf: RefCell::new(Vec::new()),
            fin_spans: RefCell::new(Vec::new()),
            fin_span_default: Cell::new(Span::DUMMY),
            fin_held: RefCell::new(HashSet::new()),
            every_extern_item: false,
            used: RefCell::new(None),
            demanded: RefCell::new(Vec::new()),
            phase: Cell::new(Phase::DataTypes),
            sig_owner: Cell::new(None),
            sig_cycles: RefCell::new(HashMap::new()),
            coercions: RefCell::new(Vec::new()),
            refinement_defaults: RefCell::new(Vec::new()),
            type_def: Cell::new(false),
            runtime_type_args: RefCell::new(Vec::new()),
            instance_types: RefCell::new(Vec::new()),
            runtime_implicits: RefCell::new(Vec::new()),
            impl_var_helps: RefCell::new(None),
            binder_log: RefCell::new(None),
        }
    }

    /// Records the type of every binder written in the file `file` (for
    /// the language server, FEAT-0311): read with
    /// [`Elab::binder_types`] after [`Elab::run`]. It changes nothing the
    /// elaborator computes.
    pub fn record_binders(&mut self, file: cirka_diagnostics::FileId) {
        *self.binder_log.borrow_mut() = Some((file, Vec::new()));
    }

    /// The recorded binders, with their types printed in the notation of
    /// their file. Empty unless [`Elab::record_binders`] was called.
    pub fn binder_types(&self) -> Vec<crate::BinderType> {
        let log = self.binder_log.borrow();
        let Some((_, log)) = log.as_ref() else {
            return Vec::new();
        };
        let ev = self.ev();
        log.iter()
            .map(|r| {
                let t = ev.quote(r.lvl, &r.ty);
                let mut names = r.names.clone();
                crate::BinderType {
                    span: r.span,
                    name: r.name.clone(),
                    mult: r.mult,
                    ty: print_term(&self.prog, &mut names, &t, self.notation(r.span)),
                }
            })
            .collect()
    }

    /// The evaluator of the elaborator. With the Prelude's `primCoerce`,
    /// the refinements in function types are compared exactly: function
    /// values are coerced where they are used (`coerce.rs`).
    fn ev(&self) -> Ev<'_> {
        let ev = Ev::new(&self.prog, &self.metas, &self.fuel, &self.out_of_fuel)
            .with_stack_flag(&self.out_of_stack);
        if self.prog.builtins.coerce.is_some() {
            ev.with_strict_refinements()
        } else {
            ev
        }
    }

    fn report(&self, d: Diagnostic) {
        if d.is_error() && d.code.as_deref() != Some("E1010") && self.nested_too_deeply() {
            return;
        }
        let muted = d.code.as_deref() != Some("E1272")
            && d.labels.iter().find(|l| l.primary).is_some_and(|l| {
                self.muted.borrow().iter().any(|m| {
                    m.file == l.span.file && m.start <= l.span.start && l.span.end <= m.end
                })
            });
        if !muted {
            self.diags.borrow_mut().push(d);
        }
    }

    fn error(&self, code: &str, span: Span, msg: impl Into<String>) -> Diagnostic {
        Diagnostic::error(msg).with_code(code).with_label(span, "")
    }

    fn eval(&self, cx: &Cxt, t: &Term) -> Val {
        self.ev().eval(&cx.env, t)
    }

    fn quote(&self, cx: &Cxt, v: &Val) -> Term {
        self.ev().quote(cx.lvl(), v)
    }

    fn whnf(&self, v: &Val) -> Val {
        self.ev().whnf(v.clone())
    }

    fn ty_val(&self, cx: &Cxt, l: u32) -> Val {
        // In the context of the variables before `l` (a prefix of the
        // environment, not copied).
        self.ev().eval(&cx.env[..l as usize], &cx.tys[l as usize])
    }

    /// The notation of the terms in a diagnostic whose primary label is at
    /// `at`: that of the syntax of its file, as for its helps (open item 34
    /// of 12-cirkalang.md §9.1, ADR-162); that of the program for a place
    /// in no file ([`Program::notation_of`]).
    pub(crate) fn notation(&self, at: Span) -> Notation {
        self.prog.notation_of(at.file)
    }

    /// `v` under `l` binders without names (extern signatures), for a
    /// diagnostic at `at`.
    fn show_val(&self, at: Span, l: u32, v: &Val) -> String {
        let t = self.ev().quote(l, v);
        let mut names = (0..l).map(|i| Rc::from(format!("a{i}").as_str())).collect();
        print_term(&self.prog, &mut names, &t, self.notation(at))
    }

    /// `v` in the context `cx`, for a diagnostic whose primary label is at
    /// `at` (in the notation of its file).
    fn show(&self, at: Span, cx: &Cxt, v: &Val) -> String {
        let t = self.quote(cx, v);
        print_term(&self.prog, &mut cx.names.clone(), &t, self.notation(at))
    }

    /// `v` with the definitions unfolded that reduce (`dual p` as the
    /// protocol it computes), for the notes of a mismatch at `at`.
    fn show_unfolded(&self, at: Span, cx: &Cxt, v: &Val) -> String {
        let t = self.ev().normalize_folded(cx.lvl(), v);
        print_term(&self.prog, &mut cx.names.clone(), &t, self.notation(at))
    }

    fn fresh_meta(&self, cx: &Cxt, span: Span) -> Term {
        let m = self.new_meta(span);
        Term::InsertedMeta(m, Rc::new(cx.bound.clone()))
    }

    fn fresh_meta_masked(&self, mask: &[bool], span: Span) -> Term {
        let m = self.new_meta(span);
        Term::InsertedMeta(m, Rc::new(mask.to_vec()))
    }

    /// A meta with its source position, indexed by its id. Unification
    /// also makes metas (pruning): they have no position of their own (they
    /// are reported as the meta they come from), so the tables are padded.
    fn new_meta(&self, span: Span) -> MetaId {
        let m = self.metas.fresh();
        let n = m as usize;
        let mut spans = self.meta_spans.borrow_mut();
        let mut reported = self.meta_reported.borrow_mut();
        spans.resize(n, span);
        reported.resize(n, false);
        spans.push(span);
        reported.push(false);
        m
    }

    /// Whether elaboration must not go deeper into the expression or
    /// pattern at `span`: the stack budget of the compiler is used up
    /// (`cirka_diagnostics::stack`, BUG-0069). A long chain of operators
    /// or a long list literal nests as deeply as it is long, and so does
    /// the match of a deeply nested pattern. Reported once per definition
    /// (E1010): each definition too deep is a place to change; the errors
    /// that its abandoned elaboration causes are not reported
    /// ([`Elab::report`]).
    fn too_deep(&self, span: Span) -> bool {
        if !cirka_diagnostics::stack::exhausted() {
            return false;
        }
        if !self.nested_too_deeply() {
            self.report(cirkalang_resolve::nested_too_deeply(span));
        }
        true
    }

    /// Whether an E1010 of the definition being elaborated is among the
    /// diagnostics. Asked of the list itself, not remembered: a probe that
    /// drops its diagnostics (the tuple of types in `infer_refined`) drops
    /// an E1010 of its own too, and then the errors after it are reported
    /// again, and the next use of the stack past the budget reports E1010
    /// again. So no error is dropped while no E1010 is reported, and every
    /// `Term::Error` that `too_deep` makes comes with one.
    ///
    /// A definition whose signature was reported too deep counts as too
    /// deep in its body too: its body is checked against what the
    /// abandoned signature left, and the definition is one place to
    /// change, reported once. That E1010 stays among the diagnostics: no
    /// probe outlives the elaboration that made it.
    fn nested_too_deeply(&self) -> bool {
        self.def_too_deep.get() || self.own_e1010()
    }

    /// Whether the elaboration of the current definition reported E1010.
    fn own_e1010(&self) -> bool {
        self.diags
            .borrow()
            .get(self.def_diags.get()..)
            .is_some_and(|ds| ds.iter().any(|d| d.code.as_deref() == Some("E1010")))
    }

    /// Ends the elaboration of the definition begun last ([`Elab::begin`]):
    /// remembers whether it was reported too deep, and what is reported
    /// until the next one begins belongs to no definition (`main` of the
    /// wrong type after a deep definition is reported, BUG-0069). Called
    /// before `diags` is put in the order of the items.
    ///
    /// A run-out of the definition that nothing reported is reported first
    /// ([`Elab::end_fuel`], BUG-0127), while its diagnostics are still its
    /// own: a walk cut at the stack budget after its last check gives one
    /// E1010, none if it has one already, and no E1220.
    fn end_definition(&self) {
        self.end_fuel();
        if self.own_e1010() {
            self.too_deep_defs
                .borrow_mut()
                .insert(self.current.borrow().clone());
        }
        self.def_diags.set(usize::MAX);
        self.def_too_deep.set(false);
    }

    fn check_fuel(&self, span: Span) {
        if self.out_of_fuel.get() && self.fuel_span.get().is_none() {
            self.fuel_span.set(Some(span));
            // The evaluator stopped at the stack budget: the definition
            // nests too deeply, reported once (E1010), not as a computation
            // that does not finish (BUG-0069).
            if self.out_of_stack.get() {
                if !self.nested_too_deeply() {
                    self.report(cirkalang_resolve::nested_too_deeply(span));
                }
                return;
            }
            self.report(
                self.error(
                    "E1220",
                    span,
                    "evaluation during type checking ran out of fuel",
                )
                .with_note(
                    "v0.0.1 does not check termination; a computation in a type does not finish",
                )
                .with_help("simplify the computation in the type"),
            );
        }
    }

    /// Runs `f` as a probe: what it reports, and the erased uses it
    /// records, are dropped. What it did to the fuel is kept, and so are
    /// the metas it solved or marked: a probe whose evaluation ran out of
    /// fuel (or stopped at the stack budget) may have left work undone,
    /// so the definition gets E1220 at `span` unless it already has one
    /// (BUG-0127). Before, the probe's own E1220 was dropped while
    /// `fuel_span` stayed set: nothing reported the run-out again, and
    /// running out of fuel kept the later errors of the definition quiet.
    /// A walk of the probe cut at the stack budget is reported the same
    /// way, as E1010 ([`Elab::check_fuel`], BUG-0069): an E1010 that the
    /// probe reported itself is dropped with its diagnostics.
    ///
    /// A cut inside the probe stays set after it: a probe around this one
    /// (the tuple probe nests, `((deep, 2), 3)`) drops the E1010 reported
    /// here and reports it again, and must see the cut, or it reports
    /// E1220 for it. That misreports no later run-out of the definition:
    /// a cut leaves the evaluation out of fuel and `check_fuel` has set
    /// `fuel_span`, so nothing in the definition is reported as a run-out
    /// again; the places that reset `out_of_fuel` (`begin`, `main`,
    /// `check_instance_types`) reset this flag too, and those that save it
    /// (the variances, `endless_refinements`) save both.
    fn probe<T>(&self, span: Span, f: impl FnOnce() -> T) -> T {
        let diags = self.diags.borrow().len();
        let uses = self.erased_uses.borrow().len();
        let reported = self.fuel_span.get();
        let stack = self.out_of_stack.get();
        let r = f();
        self.diags.borrow_mut().truncate(diags);
        self.erased_uses.borrow_mut().truncate(uses);
        // The place of an E1220 that was dropped is dropped too.
        self.fuel_span.set(reported);
        self.check_fuel(span);
        // A cut inside is kept for the probes around this one.
        self.out_of_stack.set(stack || self.out_of_stack.get());
        r
    }

    /// E1220 for a run-out that nothing reported (BUG-0127): a walk that
    /// ran out of fuel, or stopped at the stack budget (E1010 then,
    /// BUG-0069), after the last [`Elab::check_fuel`] of an item (or in
    /// the checks between items) may have left work undone, and resetting
    /// the fuel would hide it. Called before the fuel is reset
    /// (`end_definition`, so `begin`; `check_instance_types`, the check of
    /// `main` after the last item); reported at the item being elaborated,
    /// at most once (`check_fuel` sets `fuel_span`).
    fn end_fuel(&self) {
        if !self.out_of_fuel.get() || self.fuel_span.get().is_some() {
            return;
        }
        let span = {
            let name = self.current.borrow();
            let g = self.prog.names.iter().position(|n| *n == *name);
            g.and_then(|g| self.rp.globals.get(g))
                .map(|gi| gi.span)
                .unwrap_or_default()
        };
        self.check_fuel(span);
    }

    // ---- binders and usage ----

    #[allow(clippy::too_many_arguments)]
    fn push(
        &self,
        cx: &mut Cxt,
        name: &str,
        mult: Mult,
        ty: &Val,
        val: Option<Val>,
        span: Span,
        src: Option<&str>,
    ) -> u32 {
        let l = cx.lvl();
        if !span.is_dummy()
            && let Some((file, log)) = self.binder_log.borrow_mut().as_mut()
            && span.file == *file
        {
            log.push(BinderRec {
                span,
                name: name.to_string(),
                mult,
                lvl: l,
                names: cx.names.clone(),
                ty: ty.clone(),
            });
        }
        cx.tys.push(self.ev().quote(l, ty));
        cx.bound.push(val.is_none());
        cx.env.push(val.unwrap_or(Val::var(l)));
        cx.names.push(name.into());
        cx.mults.push(mult);
        cx.spans.push(span);
        cx.uses.push(Usage::default());
        if let Some(s) = src {
            cx.scope.push((s.to_string(), l));
        }
        l
    }

    /// U-Bind: an ω binder must have a type in `Type`. A type that is not
    /// known yet is checked when the definition is finished.
    fn check_ubind(&self, cx: &Cxt, mult: Mult, ty: &Val, span: Span, what: &'static str) {
        if mult != Mult::Many {
            return;
        }
        if self.univ_of(cx, ty) == Univ::LType {
            self.report_ubind(cx, ty, span, what);
        } else if self.has_metas(cx, ty) {
            self.shareable
                .borrow_mut()
                .push((cx.clone(), ty.clone(), Val::Type, span, what));
        }
    }

    fn report_ubind(&self, cx: &Cxt, ty: &Val, span: Span, what: &str) {
        // Worded in the syntax of the file (BUG-0122).
        let (bound, help) = if self.in_v2(span) {
            let help = match what {
                "let binding" => {
                    "bind it with `lin`, e.g. `let lin x : A = …;`, or make it shareable with `freeze`"
                }
                "parameter" => {
                    "bind it with `lin`, e.g. `lin x : A`, or make it shareable with `freeze`"
                }
                _ => "bind it with `lin`, or make it shareable with `freeze`",
            };
            ("`many`", help)
        } else {
            (
                "multiplicity ω",
                "bind it with multiplicity 1, e.g. `(1 x : A)`, or make it shareable with `freeze`",
            )
        };
        self.report(
            self.error(
                "E0301",
                span,
                format!(
                    "{what} of linear type `{}` is bound with {bound}",
                    self.show(span, cx, ty)
                ),
            )
            .with_note("values of an LType may be used only once")
            .with_help(help),
        );
    }

    /// A value that may hold a linear value (its type does not show it) is
    /// shared (spec-v0.0.2.md §5.1): the linear value would be used once per
    /// use of the value.
    fn report_shared_holder(&self, at: Span, what: &str) {
        let help = if self.in_v2(at) {
            "bind the value with `lin` (`let lin x = …;`), or create the linear value where it \
             is used"
        } else {
            "bind the value with multiplicity 1, or create the linear value where it is used"
        };
        self.report(self.shared_holder(at, what).with_help(help));
    }

    fn shared_holder(&self, at: Span, what: &str) -> Diagnostic {
        self.error(
            "E0305",
            at,
            "a linear value is captured by a value that may be used more than once",
        )
        .with_note(format!("the value that captures it is {what}"))
        .with_note("a closure or an action keeps the linear value it was built from")
    }

    fn is_unique(&self, ty: &Val) -> bool {
        matches!(self.whnf(ty), Val::Neutral(Head::Global(g), _) if Some(g) == self.prog.builtins.unique)
    }

    /// Records that the linear value at `at` (of type `ty`), held by the
    /// value being built, has a finalizer.
    fn note_held(&self, cx: &Cxt, at: Span, ty: &Val) {
        if self.drop_status(cx, ty) == DropStatus::Fin {
            self.fin_held.borrow_mut().insert(at);
        }
    }

    /// A holder that is given up without being used drops the value it
    /// holds without its finalizer (spec-v0.0.2.md §5.5): a leak, which is
    /// safe but reported.
    fn warn_leak(&self, cx: &Cxt, l: u32, name: &str) {
        let Some(h) = cx.holds.get(&l) else {
            return;
        };
        if !self.fin_held.borrow().contains(h) {
            return;
        }
        self.report(
            Diagnostic::warning(format!(
                "`{name}` is never used, so the value it holds is not finalized"
            ))
            .with_code("W0308")
            .with_label(cx.spans[l as usize], "never used")
            .with_secondary(*h, "this value has a finalizer that will not run")
            .with_note("a closure or an action keeps the linear value it was built from")
            .with_help(format!(
                "use `{name}`, or create the linear value where it is used"
            )),
        );
    }

    /// The value of an expression of type `ty` may hold a linear value
    /// without showing it: its type is in `Type` and not resource-free
    /// (a function, an action or a data type that may contain one).
    fn may_hide_linear(&self, cx: &Cxt, ty: &Val) -> bool {
        self.univ_of(cx, ty) == Univ::Type && !self.resource_free(cx, ty)
    }

    /// Solves the metas of `t` as errors (already reported).
    fn fail_metas(&self, t: &Term) {
        match t {
            Term::Meta(m) | Term::InsertedMeta(m, _) => {
                let mut sol = self.metas.sol.borrow_mut();
                if sol[*m as usize].is_none() {
                    sol[*m as usize] = Some(Val::Error);
                }
            }
            Term::Pi(_, _, _, a, b) | Term::Lam(_, _, _, a, b) | Term::App(a, b, _) => {
                self.fail_metas(a);
                self.fail_metas(b);
            }
            _ => {}
        }
    }

    fn has_metas(&self, cx: &Cxt, v: &Val) -> bool {
        mentions_metas(&self.quote(cx, v))
    }

    /// A type argument `t` of sort `sort` (`Type` or `… -> Type`) must be
    /// shareable (spec-v0.0.2.md §5.1); checked at once or, when it is not
    /// known yet, at the end of the definition.
    fn check_type_arg(&self, cx: &Cxt, t: &Val, sort: &Val, span: Span) {
        if !self.type_valued(cx.lvl(), sort) {
            return;
        }
        if self.has_metas(cx, t) {
            self.shareable.borrow_mut().push((
                cx.clone(),
                t.clone(),
                sort.clone(),
                span,
                "type argument",
            ));
        } else {
            self.check_shareable_one(cx, t, sort, span, "type argument");
        }
    }

    /// `Type`, `LType` or a function sort ending in one of them. Asked of
    /// many types that are not (the parameters of the functions applied):
    /// those are not copied (`Ev::whnf_ref`).
    fn is_sort(&self, lvl: u32, sort: &Val) -> bool {
        let ev = self.ev();
        match ev.whnf_ref(sort).as_ref() {
            Val::Type | Val::LType => true,
            Val::Pi(_, _, _, _, c) => self.is_sort(lvl + 1, &ev.inst(c, Val::var(lvl))),
            _ => false,
        }
    }

    /// Whether `sort` may become a sort once the variables below `base`
    /// are known: it is (or a function type ends in) such a variable, or a
    /// computation stuck on one (`a : k` is a type when `k` is `Type`).
    /// An unsolved meta does not count.
    fn may_become_sort(&self, base: u32, lvl: u32, sort: &Val) -> bool {
        match self.whnf(sort) {
            Val::Neutral(Head::Var(l), _) => l < base,
            Val::Pi(_, _, _, _, c) => {
                self.may_become_sort(base, lvl + 1, &self.ev().inst(&c, Val::var(lvl)))
            }
            _ => false,
        }
    }

    /// `Type` or a function sort ending in `Type`.
    fn type_valued(&self, lvl: u32, sort: &Val) -> bool {
        match self.whnf(sort) {
            Val::Type => true,
            Val::Pi(_, _, _, _, c) => self.type_valued(lvl + 1, &self.ev().inst(&c, Val::var(lvl))),
            _ => false,
        }
    }

    /// Runs the checks that waited for the metas of a definition.
    fn check_shareable(&self) {
        let items = std::mem::take(&mut *self.shareable.borrow_mut());
        for (cx, t, sort, span, what) in items {
            self.check_shareable_one(&cx, &t, &sort, span, what);
        }
        let items = std::mem::take(&mut *self.deferred_rf.borrow_mut());
        for d in items {
            if self.resource_free(&d.cx, &d.ty) {
                continue;
            }
            for (name, at) in &d.linear {
                self.report_captured(*at, name, d.code, d.what);
            }
            if let Some(at) = d.holder {
                self.report_shared_holder(at, d.what);
            }
        }
    }

    /// Records what the scope of an argument consumed, to report it if the
    /// argument's type turns out not to be resource-free.
    fn defer_resource_free(
        &self,
        cx: &Cxt,
        saved: &Scope,
        ty: &Val,
        code: &'static str,
        what: &'static str,
    ) {
        let mut linear = Vec::new();
        for l in 0..saved.uses.len() {
            let cur = &cx.uses[l];
            if cur.mult() != Mult::Zero
                && cx.mults[l] == Mult::One
                && !self.resource_free(cx, &self.ty_val(cx, l as u32))
            {
                let at = cur.spans.first().copied().unwrap_or(cx.spans[l]);
                linear.push((cx.names[l].clone(), at));
            }
        }
        let holder = cx.holders.first().copied();
        if linear.is_empty() && holder.is_none() {
            return;
        }
        self.deferred_rf.borrow_mut().push(DeferredRf {
            cx: cx.clone(),
            ty: ty.clone(),
            linear,
            holder,
            code,
            what,
        });
    }

    fn report_captured(&self, at: Span, name: &str, code: &str, what: &str) {
        self.report(
            self.error(
                code,
                at,
                format!("linear variable `{name}` is captured by {what}"),
            )
            .with_note(format!(
                "it may be evaluated more than once, so `{name}` could be used more than once"
            ))
            .with_help("use the closure linearly, or pass the value as an argument"),
        );
    }

    /// Whether the type (constructor) `t` of sort `sort` is linear: a type
    /// constructor is applied to fresh shareable types.
    fn linear_arg(&self, cx: &Cxt, t: &Val, sort: &Val) -> bool {
        if matches!(self.whnf(t), Val::Error) {
            return false;
        }
        let mut cx2 = cx.clone();
        let mut app = t.clone();
        let mut s = self.whnf(sort);
        while let Val::Pi(x, _, i, dom, c) = s {
            let dom = if matches!(self.whnf(&dom), Val::LType) {
                Val::Type
            } else {
                (*dom).clone()
            };
            let l = self.push(&mut cx2, &x, Mult::Zero, &dom, None, Span::DUMMY, None);
            app = self.ev().apply(app, Val::var(l), i);
            s = self.whnf(&self.ev().inst(&c, Val::var(l)));
        }
        self.univ_of(&cx2, &app) == Univ::LType
    }

    fn check_shareable_one(&self, cx: &Cxt, t: &Val, sort: &Val, span: Span, what: &str) {
        if !self.linear_arg(cx, t, sort) {
            return;
        }
        if what == "type argument" {
            self.report(
                self.error(
                    "E0301",
                    span,
                    format!(
                        "a shareable type is expected here, but `{}` is linear",
                        self.show(span, cx, t)
                    ),
                )
                .with_note("this type parameter is declared in `Type`")
                .with_help(if self.in_v2(span) {
                    "declare the parameter in `LType`, e.g. `[implicit a : LType]`"
                } else {
                    "declare the parameter in `LType`, e.g. `{a : LType}`"
                }),
            );
        } else {
            self.report_ubind(cx, t, span, what);
        }
    }

    /// Pops the last binder, checking its usage against its multiplicity.
    fn pop(&self, cx: &mut Cxt, check: bool) -> Usage {
        let l = cx.lvl() - 1;
        let u = cx.uses.pop().unwrap_or_default();
        if check && cx.mults[l as usize] == Mult::One {
            let name = cx.names[l as usize].clone();
            match u.mult() {
                Mult::Zero => {
                    let ty = self.ty_val(cx, l);
                    if self.can_weaken(cx, &ty) {
                        self.note_fin(cx, l, &ty);
                        self.warn_leak(cx, l, &name);
                    } else {
                        let d = self.error(
                            "E0302",
                            cx.spans[l as usize],
                            format!("linear value `{name}` is not consumed"),
                        );
                        self.report(self.why_not_weaken(
                            cx,
                            &ty,
                            d,
                            "consume it by pattern matching or by passing it to a function",
                        ));
                    }
                }
                // A value without resources may be copied (spec-v0.0.2.md
                // §5.1): it holds no linear resource.
                Mult::Many if self.resource_free(cx, &self.ty_val(cx, l)) => {}
                Mult::Many => {
                    let at = u
                        .spans
                        .get(1)
                        .or(u.spans.first())
                        .copied()
                        .unwrap_or(cx.spans[l as usize]);
                    let mut d = self.error(
                        "E0303",
                        at,
                        format!("linear variable `{name}` is used more than once"),
                    );
                    if let Some(first) = u.spans.first()
                        && u.spans.len() > 1
                    {
                        d = d.with_secondary(*first, "first use");
                    }
                    let help = if let Some(h) = cx.holds.get(&l) {
                        d = d
                            .with_secondary(*h, "its value holds this linear value")
                            .with_note(format!(
                                "`{name}` is linear because its value holds a linear value"
                            ));
                        "use it only once, or make it a function that creates the linear value at each call"
                    } else {
                        "use it only once, or make it shareable with `freeze`"
                    };
                    self.report(d.with_help(help));
                }
                Mult::One => {}
            }
        }
        cx.env.pop();
        cx.tys.pop();
        cx.bound.pop();
        cx.names.pop();
        cx.mults.pop();
        cx.spans.pop();
        cx.scope.retain(|(_, x)| *x < l);
        cx.shapes.remove(&l);
        cx.holds.remove(&l);
        cx.refined.remove(&l);
        u
    }

    fn use_var(&self, cx: &mut Cxt, l: u32, rig: Mult, span: Span) {
        if rig == Mult::Zero {
            return;
        }
        if cx.mults[l as usize] == Mult::Zero {
            self.report(
                self.error(
                    "E0304",
                    span,
                    format!(
                        "erased variable `{}` is used at runtime",
                        cx.names[l as usize]
                    ),
                )
                .with_note(self.erased_note(span))
                .with_help(self.erased_var_help(cx, l, span)),
            );
            return;
        }
        let u = &mut cx.uses[l as usize];
        u.m = Some(u.mult().plus(rig));
        if u.spans.len() < 2 {
            u.spans.push(span);
        }
    }

    /// The help of E0304 for the erased variable at level `l` of `cx`,
    /// used at run time.
    fn erased_var_help(&self, cx: &Cxt, l: u32, span: Span) -> String {
        self.impl_var_help(cx, l).unwrap_or_else(|| {
            if self.in_v2(span) {
                "give the binder `many` (the default) or `lin` instead of `erased`".to_string()
            } else {
                "give the binder multiplicity ω (the default) or 1".to_string()
            }
        })
    }

    /// The note of E0304 at `span`, worded in the syntax of its file
    /// (BUG-0122).
    fn erased_note(&self, span: Span) -> &'static str {
        if self.in_v2(span) {
            "`erased` variables do not exist at runtime"
        } else {
            "variables of multiplicity 0 do not exist at runtime"
        }
    }

    /// The help of E0304 for the erased variable at level `l` of `cx` that
    /// an inferred argument (an instance, an implicit argument) passes at
    /// run time at `span`: how to bind it to pass it, worded in the syntax
    /// of the file, or how to declare it when it is a variable of the
    /// `impl` whose methods are elaborated.
    fn bind_many_help(&self, cx: &Cxt, l: u32, span: Span) -> String {
        let x = &cx.names[l as usize];
        self.impl_var_help(cx, l).unwrap_or_else(|| {
            if self.in_v2(span) {
                format!("bind `{x}` with `many` (`many {x} : …`)")
            } else {
                format!(
                    "bind `{x}` with multiplicity ω (`{{ω {x} : ...}}` for an implicit argument)"
                )
            }
        })
    }

    /// The help for the variable at level `l` of `cx` when it is an erased
    /// variable of the `impl` whose methods are being elaborated, whose
    /// sort is the type of a value: how to declare it to pass it at run
    /// time (`impl_body`, open item 19 of 12-cirkalang.md §9.1).
    fn impl_var_help(&self, cx: &Cxt, l: u32) -> Option<String> {
        let helps = self.impl_var_helps.borrow();
        let (at, helps) = helps.as_ref()?;
        // (The variables of the `impl` are bound at its place.)
        if cx.spans.get(l as usize) != Some(at) {
            return None;
        }
        helps.get(l as usize).cloned().flatten()
    }

    fn enter_scope(&self, cx: &mut Cxt) -> Scope {
        let saved = cx.uses.clone();
        for u in &mut cx.uses {
            *u = Usage::default();
        }
        Scope {
            uses: saved,
            holders: std::mem::take(&mut cx.holders),
        }
    }

    /// Combines the usage of a scope (a lambda body, a let right-hand side)
    /// used `factor` times with the usage before it.
    fn exit_scope(&self, cx: &mut Cxt, saved: Scope, factor: Mult, code: &str, what: &str) {
        let held = std::mem::replace(&mut cx.holders, saved.holders);
        match factor {
            Mult::Many => {
                if let Some(at) = held.first() {
                    self.report_shared_holder(*at, what);
                }
            }
            Mult::One => cx.holders.extend(held),
            Mult::Zero => {}
        }
        let saved = saved.uses;
        let n = saved.len();
        for (l, s) in saved.into_iter().enumerate() {
            let cur = std::mem::take(&mut cx.uses[l]);
            let mut f = factor;
            if cur.mult() != Mult::Zero
                && factor == Mult::Many
                && cx.mults[l] == Mult::One
                && !self.resource_free(cx, &self.ty_val(cx, l as u32))
            {
                let at = cur.spans.first().copied().unwrap_or(cx.spans[l]);
                self.report_captured(at, &cx.names[l], code, what);
                f = Mult::One;
            }
            let mut spans = s.spans.clone();
            if f != Mult::Zero {
                spans.extend(cur.spans.iter().copied());
                spans.truncate(2);
            }
            cx.uses[l] = Usage {
                m: Some(s.mult().plus(f.times(cur.mult()))),
                spans,
            };
        }
        cx.uses.truncate(n);
    }

    /// Joins the usages of the branches of a case.
    fn join(&self, cx: &mut Cxt, results: Vec<Vec<Usage>>, span: Span) {
        if results.is_empty() {
            return;
        }
        let n = cx.lvl() as usize;
        for l in 0..n {
            let ms: Vec<Mult> = results.iter().map(|r| r[l].mult()).collect();
            let all_eq = ms.iter().all(|m| *m == ms[0]);
            let max = if ms.contains(&Mult::Many) {
                Mult::Many
            } else if ms.contains(&Mult::One) {
                Mult::One
            } else {
                Mult::Zero
            };
            if !all_eq && cx.mults[l] == Mult::One {
                let ty = self.ty_val(cx, l as u32);
                if self.can_weaken(cx, &ty) {
                    self.note_fin(cx, l as u32, &ty);
                } else {
                    let d = self
                        .error(
                            "E0306",
                            span,
                            format!(
                                "linear variable `{}` is consumed in some branches but not in others",
                                cx.names[l]
                            ),
                        )
                        .with_secondary(cx.spans[l], "bound here");
                    self.report(self.why_not_weaken(cx, &ty, d, "consume it in every branch"));
                }
            }
            let mut spans = Vec::new();
            for r in &results {
                if r[l].mult() == max {
                    spans = r[l].spans.clone();
                    break;
                }
            }
            cx.uses[l] = Usage {
                m: Some(max),
                spans,
            };
        }
    }

    // ---- universes and Drop ----

    /// The universe of a type (spec-v0.0.2.md §5.1). Data types propagate
    /// the linearity of their `LType` parameters, and an applied type
    /// variable is linear when its sort ends in `LType` or when an argument
    /// in an `LType` position is linear (it may be such a data type).
    fn univ_of(&self, cx: &Cxt, ty: &Val) -> Univ {
        match self.whnf(ty) {
            Val::Data(d, args) => match self.prog.get(d) {
                Global::Data {
                    univ: Univ::LType, ..
                } => Univ::LType,
                Global::Data { lin_params, .. } => {
                    let lin = lin_params.iter().enumerate().any(|(k, lin)| {
                        *lin && args
                            .get(k)
                            .is_some_and(|(a, _)| self.univ_of(cx, a) == Univ::LType)
                    });
                    if lin { Univ::LType } else { Univ::Type }
                }
                _ => Univ::Type,
            },
            Val::Neutral(Head::Global(g), _) if Some(g) == self.prog.builtins.unique => Univ::LType,
            Val::Neutral(Head::Var(l), sp) if (l as usize) < cx.tys.len() => {
                let mut k = self.whnf(&self.ty_val(cx, l));
                for e in &sp {
                    let Elim::App(a, _) = e else { break };
                    let Val::Pi(_, _, _, dom, c) = k else { break };
                    if matches!(self.whnf(&dom), Val::LType) && self.univ_of(cx, a) == Univ::LType {
                        return Univ::LType;
                    }
                    k = self.whnf(&self.ev().inst(&c, a.clone()));
                }
                if matches!(k, Val::LType) {
                    Univ::LType
                } else {
                    Univ::Type
                }
            }
            _ => Univ::Type,
        }
    }

    /// Whether the data type `d` has a finalizer: an implementation of
    /// `Drop` or `Release` without a context. An implementation with a
    /// context (`impl Drop a => Drop (List a)`) only lifts the finalizers
    /// of the fields (spec-v0.0.2.md §5.3).
    fn has_fin_impl(&self, d: GName) -> bool {
        let b = &self.prog.builtins;
        [b.drop_trait, b.release_trait]
            .into_iter()
            .flatten()
            .any(|tr| {
                self.prog
                    .impls
                    .get(&tr)
                    .is_some_and(|is| is.iter().any(|i| i.nctx == 0 && i.key == Some(d)))
            })
    }

    /// How a value of this type can be given up without being used
    /// (spec-v0.0.2.md §5.3).
    fn drop_status(&self, cx: &Cxt, ty: &Val) -> DropStatus {
        self.drop_status_go(cx, cx.lvl(), ty, &mut Vec::new())
    }

    fn drop_status_go(
        &self,
        cx: &Cxt,
        lvl: u32,
        ty: &Val,
        visiting: &mut Vec<GName>,
    ) -> DropStatus {
        let w = self.whnf(ty);
        if self.univ_of(cx, &w) == Univ::Type {
            return DropStatus::Free;
        }
        match w {
            Val::Data(d, args) => {
                if self.has_fin_impl(d) {
                    return DropStatus::Fin;
                }
                if visiting.contains(&d) {
                    return DropStatus::Free;
                }
                let Global::Data { cons, nparams, .. } = self.prog.get(d).clone() else {
                    return DropStatus::Free;
                };
                if cons.is_empty() {
                    return DropStatus::Stuck;
                }
                visiting.push(d);
                let mut st = DropStatus::Free;
                for c in cons {
                    let Some(cty) = self.prog.type_of(c) else {
                        continue;
                    };
                    let mut v = self.ev().eval(&Vec::new(), cty);
                    for (a, _) in args.iter().take(nparams) {
                        match self.whnf(&v) {
                            Val::Pi(_, _, _, _, clo) => v = self.ev().inst(&clo, a.clone()),
                            _ => break,
                        }
                    }
                    let mut l = lvl;
                    while let Val::Pi(_, m, _, a, clo) = self.whnf(&v) {
                        if m != Mult::Zero {
                            st = st.max(self.drop_status_go(cx, l, &a, visiting));
                        }
                        v = self.ev().inst(&clo, Val::var(l));
                        l += 1;
                    }
                }
                visiting.pop();
                st
            }
            // A linear type variable: given up through `Drop` / `Release`
            // from the context.
            Val::Neutral(Head::Var(_), _) => DropStatus::Fin,
            _ => DropStatus::Free,
        }
    }

    /// The note and help of E0302 / E0306.
    fn why_not_weaken(&self, cx: &Cxt, ty: &Val, d: Diagnostic, help: &str) -> Diagnostic {
        let at = d.primary_span().unwrap_or(Span::DUMMY);
        let t = self.show(at, cx, ty);
        if self.drop_status(cx, ty) == DropStatus::Fin {
            // Implementations for other arguments of the same type: the
            // endpoints of `Std.Session` can be dropped only at the end
            // of their protocol (spec-v0.0.7.md §3.3).
            if let Val::Data(head, _) = self.whnf(ty)
                && self.has_fin_impl(head)
            {
                let h = self.show(at, cx, &Val::Data(head, Vec::new()));
                return d
                    .with_note(format!(
                        "`{t}` has no `Drop` or `Release` implementation: those of `{h}` are for other arguments"
                    ))
                    .with_help(help);
            }
            d.with_note(format!(
                "`{t}` holds values with a finalizer, but has no `Drop` or `Release` implementation"
            ))
            .with_help("derive one, e.g. `deriving (Release)`, or consume the value on every path")
        } else {
            d.with_note(format!("its type `{t}` cannot be dropped implicitly"))
                .with_help(help)
        }
    }

    /// Records a linear binder that some path leaves unused, when it may
    /// need a finalizer (decided by the RAII pass on the solved program).
    fn note_fin(&self, cx: &Cxt, l: u32, ty: &Val) {
        if self.drop_status(cx, ty) == DropStatus::Fin || self.has_metas(cx, ty) {
            self.fin_spans
                .borrow_mut()
                .push((cx.names[l as usize].clone(), cx.spans[l as usize]));
        }
    }

    /// Weaken-Drop / Weaken-Release: a linear value of this type may be
    /// left unused (the finalizer is inserted by the RAII pass).
    fn can_weaken(&self, cx: &Cxt, ty: &Val) -> bool {
        match self.drop_status(cx, ty) {
            DropStatus::Free => true,
            DropStatus::Stuck => false,
            DropStatus::Fin => {
                let b = &self.prog.builtins;
                // An answer that depends on unsolved metas is left to the
                // RAII pass, which runs on the solved program.
                [b.drop_trait, b.release_trait]
                    .into_iter()
                    .flatten()
                    .any(|tr| {
                        let goal = Val::Data(tr, vec![(ty.clone(), Icit::Expl)]);
                        !matches!(self.search(cx, &goal, 0), Search::NotFound)
                    })
            }
        }
    }

    /// Values of this type cannot contain linear resources (spec §4.4):
    /// primitive scalars and strings, and `Type` data built only from them.
    fn resource_free(&self, cx: &Cxt, ty: &Val) -> bool {
        self.resource_free_go(cx.lvl(), ty, &mut Vec::new(), &mut false)
    }

    /// `Some(resource_free)`, or `None` when the answer depends on an
    /// unsolved meta (e.g. `List ?a`).
    fn resource_free_known(&self, cx: &Cxt, ty: &Val) -> Option<bool> {
        let mut blocked = false;
        let rf = self.resource_free_go(cx.lvl(), ty, &mut Vec::new(), &mut blocked);
        if rf || !blocked { Some(rf) } else { None }
    }

    fn resource_free_go(
        &self,
        lvl: u32,
        ty: &Val,
        visiting: &mut Vec<GName>,
        blocked: &mut bool,
    ) -> bool {
        match self.whnf(ty) {
            Val::Neutral(Head::Meta(_), _) => {
                *blocked = true;
                false
            }
            // A `Handle` holds runtime state only, never a CirkaLang
            // value (spec-v0.0.5.md §2.1).
            Val::Neutral(Head::Global(g), sp) if sp.is_empty() => matches!(
                self.prog.prim_of(g),
                Some(
                    Prim::Int | Prim::UInt | Prim::Float | Prim::Char | Prim::String | Prim::Handle
                )
            ),
            // Unboxed arrays hold words and dense arrays numbers; boxed
            // ones hold their elements (spec-v0.0.2.md §7).
            Val::Neutral(Head::Global(g), sp) if sp.len() == 1 => match self.prog.prim_of(g) {
                Some(Prim::UArray | Prim::Dense) => true,
                Some(Prim::Array) => match &sp[0] {
                    Elim::App(a, _) => self.resource_free_go(lvl, a, visiting, blocked),
                    _ => false,
                },
                _ => false,
            },
            Val::Data(d, args) => {
                if visiting.contains(&d) {
                    return true;
                }
                let Global::Data {
                    univ: Univ::Type,
                    cons,
                    nparams,
                    ..
                } = self.prog.get(d).clone()
                else {
                    return false;
                };
                visiting.push(d);
                let mut ok = true;
                'cons: for c in cons {
                    let Some(cty) = self.prog.type_of(c) else {
                        continue;
                    };
                    let mut v = self.ev().eval(&Vec::new(), cty);
                    for (a, _) in args.iter().take(nparams) {
                        match self.whnf(&v) {
                            Val::Pi(_, _, _, _, clo) => v = self.ev().inst(&clo, a.clone()),
                            _ => break,
                        }
                    }
                    let mut l = lvl;
                    while let Val::Pi(_, m, _, a, clo) = self.whnf(&v) {
                        if m != Mult::Zero && !self.resource_free_go(l, &a, visiting, blocked) {
                            ok = false;
                            break 'cons;
                        }
                        v = self.ev().inst(&clo, Val::var(l));
                        l += 1;
                    }
                }
                visiting.pop();
                ok
            }
            _ => false,
        }
    }

    /// A function that `t` names whose definition is not known yet: all of
    /// them in the type of a function, since the types are elaborated
    /// before the bodies.
    fn function_not_defined_yet(&self, t: &Term) -> Option<GName> {
        let mut found = None;
        for_each_global(t, &mut |g| {
            if found.is_none() && matches!(self.prog.get(g), Global::Def { body: None, .. }) {
                found = Some(g);
            }
        });
        found
    }

    /// Whether the values of type `ty` are types: `ty` is a sort
    /// ([`Elab::is_sort`]).
    fn is_universe_valued(&self, lvl: u32, ty: &Val) -> bool {
        self.is_sort(lvl, ty)
    }

    // ---- unification with diagnostics ----

    fn unify_or_err(&self, cx: &Cxt, span: Span, expected: &Val, actual: &Val) -> bool {
        self.sub_or_err(cx, span, expected, actual, false)
    }

    /// [`Elab::unify_or_err`] for the annotation of a lambda's parameter
    /// (`check_lam`), where refinements inside data types are compared by
    /// variance (BUG-0080): the callers give values of the parameter type
    /// `domain` where the lambda is used, so the annotation is the expected
    /// type of that comparison. A mismatch is shown the usual way round,
    /// with the type the lambda is used at as the expected one and the
    /// annotation as the one found.
    fn annotation_or_err(&self, cx: &Cxt, span: Span, annotation: &Val, domain: &Val) -> bool {
        self.sub_or_err(cx, span, annotation, domain, true)
    }

    /// `actual` used where `expected` is wanted ([`Ev::sub`]), or E1200.
    /// With `annotation`, `expected` is the annotation of a lambda's
    /// parameter and `actual` the parameter type where the lambda is used
    /// ([`Elab::annotation_or_err`]).
    fn sub_or_err(
        &self,
        cx: &Cxt,
        span: Span,
        expected: &Val,
        actual: &Val,
        annotation: bool,
    ) -> bool {
        let ev = self.ev();
        match ev.sub(cx.lvl(), expected, actual, self.ltype_vars.get()) {
            Ok(()) => {
                self.check_fuel(span);
                true
            }
            Err(_) => {
                self.check_fuel(span);
                if self.out_of_fuel.get() {
                    return false;
                }
                // A type may depend on a constraint that has not been solved.
                if self.solve_pending(false)
                    && ev
                        .sub(cx.lvl(), expected, actual, self.ltype_vars.get())
                        .is_ok()
                {
                    return true;
                }
                // The types are shown with the literals at their defaults.
                // With them, the types may be the same: the result of
                // `(\x => 1) 5`, whose type the literal gives where `x` is
                // bound (BUG-0083).
                if self.default_literals()
                    && ev
                        .sub(cx.lvl(), expected, actual, self.ltype_vars.get())
                        .is_ok()
                {
                    self.check_fuel(span);
                    return true;
                }
                // An annotation is shown, and explained, the usual way
                // round; where the refinements inside the types differ is
                // found in the direction compared (`compared`).
                let compared = (expected, actual);
                let (expected, actual) = if annotation {
                    (actual, expected)
                } else {
                    (expected, actual)
                };
                // A borrow escaping is decided on the store as unification
                // left it, its failed first-order steps undone (BUG-0327):
                // the result type made outside the region is unknown there,
                // and shown as `_`, without the variables of the context
                // it may depend on (`?r n`, solved `Gpu n` by a step that
                // then failed on `n =? s`).
                let escape = self
                    .escaping_region(cx, expected, actual)
                    .map(|region| Escape {
                        region,
                        expected: self.show_unknown(span, cx, &self.quote(cx, expected)),
                        expected_unfolded: self.show_unknown(
                            span,
                            cx,
                            &self.ev().normalize_folded(cx.lvl(), expected),
                        ),
                    });
                // The types are shown as the comparison saw them where it
                // failed, with the solutions of its failed first-order
                // steps (`?f := IO` for `?f T` against `IO U`: the type
                // found is `IO T`, and tells what differs), on a store
                // undone afterwards ([`Elab::as_compared`]). They are shown
                // from the store as it is when that comparison succeeds or
                // runs out of fuel, or shows the same type twice.
                let d = self
                    .as_compared(cx, compared, || {
                        let (d, alike) =
                            self.mismatch(cx, span, compared, annotation, escape.as_ref());
                        #[cfg(test)]
                        let alike = alike || self.replay_fault.get() == Some(ReplayFault::Alike);
                        (!alike).then_some(d)
                    })
                    .unwrap_or_else(|| {
                        self.mismatch(cx, span, compared, annotation, escape.as_ref())
                            .0
                    });
                // The unsolved parts of the two types are not reported again
                // (as instances that cannot be determined, BUG-0037): those
                // of the store as it is.
                self.fail_metas(&self.quote(cx, expected));
                self.fail_metas(&self.quote(cx, actual));
                self.report(d);
                false
            }
        }
    }

    /// The E1200 of [`Elab::sub_or_err`] for `compared` (the expected type
    /// and the one found; shown the other way round for an annotation) on
    /// the store as it is, and whether its two types print alike. With
    /// `escape` (a borrow escaping), the expected type is shown as given
    /// there.
    fn mismatch(
        &self,
        cx: &Cxt,
        span: Span,
        compared: (&Val, &Val),
        annotation: bool,
        escape: Option<&Escape>,
    ) -> (Diagnostic, bool) {
        let (expected, actual) = if annotation {
            (compared.1, compared.0)
        } else {
            compared
        };
        let (es, eu) = match escape {
            Some(x) => (x.expected.clone(), x.expected_unfolded.clone()),
            None => (
                self.show(span, cx, expected),
                self.show_unfolded(span, cx, expected),
            ),
        };
        let fs = self.show(span, cx, actual);
        let mut d = self
            .error("E1200", span, "type mismatch")
            .with_note(format!("expected `{es}`"))
            .with_note(format!("   found `{fs}`"));
        // A function with a precondition, as a value without the
        // parameters it names (FEAT-0305).
        let precondition = self.precondition_differs(cx, expected, actual, span);
        // Types computed by functions (a protocol and its dual,
        // spec-v0.0.7.md §3.3) are also shown computed (a
        // precondition as written).
        let fu = self.show_unfolded(span, cx, actual);
        if (eu != es || fu != fs) && eu != fu {
            d = d
                .with_note(format!("expected (unfolded) `{eu}`"))
                .with_note(format!("   found (unfolded) `{fu}`"));
        }
        if let Some(x) = escape {
            d = d
                .with_note(format!(
                    "the region `{}` exists only inside the borrow or `withRegion` \
                     that binds it, so neither a reference into it nor a computation \
                     in it can be the result",
                    x.region
                ))
                .with_help(
                    "return a value read through the reference instead \
                     (spec-v0.0.3.md §2.1, §3.1)",
                );
        } else if let Some(pd) = precondition {
            if pd.expected.is_some() && pd.actual.is_some() {
                d = d.with_note("functions with different preconditions have different types");
            }
            d = d.with_help(self.precondition_help(&pd, span));
        } else if let Some(diff) = self.refinement_difference(cx, compared.0, compared.1) {
            d = match diff {
                // Inside the argument of a type former (BUG-0080).
                coerce::RefinementDifference::Argument(a) if annotation => {
                    self.annotation_note(d, a, &es)
                }
                coerce::RefinementDifference::Argument(a) => self.argument_note(d, a, span),
                // Function types inside other types (FEAT-0306).
                coerce::RefinementDifference::Refinements => d
                    .with_note(
                        "the types differ only in the refinements of a function type \
                         inside them, which must be the same there",
                    )
                    .with_help(
                        "write the same refinements in both types: a function value \
                         takes other refinements only where it is checked against a \
                         function type, not inside another type (a list, `IO`, a data \
                         type) nor where a type variable stands for its type",
                    ),
            };
        } else if let Some(note) = self.base_only_note(cx, expected, actual) {
            // A type that a trait constraint is about (BUG-0081).
            d = d.with_note(note).with_help(
                "give the value a type without the refinement here, and check the \
                 refinement where it is needed (with `if`)",
            );
        } else if let Some(k) = self.capability_of(expected) {
            let k = self.prog.short_name(k);
            let help = if self.in_v2(span) {
                format!(
                    "take it as a parameter, `erased c : Cap {k}`, and pass it here; \
                     `main` receives it as `fn main(c : Cap {k}) -> IO ()` \
                     (spec-v0.1.0.md §4.13)"
                )
            } else {
                format!(
                    "take it as a parameter, `(0 c : Cap {k}) ->`, and pass it here; \
                     `main` receives it as `main : Cap {k} -> IO ()` (spec-v0.0.7.md §1.2)"
                )
            };
            d = d
                .with_note(format!(
                    "this needs the capability `Cap {k}`, which only `main` and tests \
                     receive"
                ))
                .with_help(help);
        } else if es == fs && eu == fs {
            // Two types that print alike (FEAT-0306).
            d = d
                .with_note(
                    "the types are printed alike but are not the same: types of the same \
                     name from two modules, or a part of one that is not known here",
                )
                .with_help(
                    "give the expression a type, `(e : T)`, or the parameters of its \
                     lambdas, `\\(x : T) => …`, to find where the types part",
                );
        } else if self.sig_owner.get().is_some()
            && let Some(f) = [expected, actual]
                .into_iter()
                .find_map(|v| self.function_not_defined_yet(&self.quote(cx, v)))
        {
            // The type of a function does not compute with the
            // definitions of functions (FEAT-0305).
            d = d.with_note(format!(
                "the types of functions are checked before the definitions of functions, \
                 so `{}` is not computed here",
                self.prog.short_name(f)
            ));
        }
        let alike = es == fs;
        (d, alike)
    }

    /// `f` on the store as the comparison of `compared` (the expected type
    /// and the one found), which has failed, leaves it with the changes of
    /// its failed first-order steps kept, as before BUG-0327
    /// ([`Ev::as_kept`]). Everything is undone afterwards: the store, the
    /// fuel and the flags of running out of fuel and of stack. `None` when
    /// the comparison then succeeds, or it or `f` runs out of fuel or
    /// stack: nothing is decided or reported here.
    fn as_compared<T>(
        &self,
        cx: &Cxt,
        compared: (&Val, &Val),
        f: impl FnOnce() -> Option<T>,
    ) -> Option<T> {
        let ev = self.ev();
        ev.as_kept(|| {
            let spent = || self.out_of_fuel.get() || self.out_of_stack.get();
            if spent() {
                return None;
            }
            let failed = ev
                .sub(cx.lvl(), compared.0, compared.1, self.ltype_vars.get())
                .is_err();
            #[cfg(test)]
            let failed = failed && self.replay_still_fails();
            if !failed || spent() {
                return None;
            }
            let r = f();
            if spent() { None } else { r }
        })
    }

    /// Whether the comparison made again in [`Elab::as_compared`], which
    /// failed, is taken as failed, as [`Elab::replay_fault`] makes it: as
    /// succeeded, or failed and run out of fuel (as `Ev::tick` leaves it)
    /// or of stack (as `Ev::stopped_by_stack` leaves it).
    #[cfg(test)]
    fn replay_still_fails(&self) -> bool {
        match self.replay_fault.get() {
            Some(ReplayFault::Succeeds) => false,
            Some(ReplayFault::OutOfFuel) => {
                self.fuel.set(0);
                self.out_of_fuel.set(true);
                true
            }
            Some(ReplayFault::OutOfStack) => {
                self.out_of_fuel.set(true);
                self.out_of_stack.set(true);
                true
            }
            Some(ReplayFault::Alike) | None => true,
        }
    }

    /// The term `t` in the context `cx`, for a diagnostic at `at`, with the
    /// unsolved metas applied to variables shown as `_` alone
    /// ([`hide_meta_spines`]).
    fn show_unknown(&self, at: Span, cx: &Cxt, t: &Term) -> String {
        print_term(
            &self.prog,
            &mut cx.names.clone(),
            &hide_meta_spines(t),
            self.notation(at),
        )
    }

    /// The name of a borrow region (a variable of type `Region`) that
    /// `actual` mentions while `expected` has unsolved parts made outside
    /// the region: the mismatch is a borrow escaping (spec-v0.0.3.md §2.1).
    fn escaping_region(&self, cx: &Cxt, expected: &Val, actual: &Val) -> Option<String> {
        if !self.has_metas(cx, expected) {
            return None;
        }
        let at = self.quote(cx, actual);
        (0..cx.lvl()).find_map(|l| {
            let region = matches!(self.whnf(&self.ty_val(cx, l)),
                Val::Neutral(Head::Global(g), sp)
                    if sp.is_empty() && self.prog.prim_of(g) == Some(Prim::Region));
            (region && term_mentions(&at, cx.ix(l))).then(|| cx.names[l as usize].to_string())
        })
    }

    fn builtin(&self, g: Option<GName>, what: &str, span: Span) -> Option<GName> {
        if g.is_none() {
            self.report(
                self.error("E1101", span, format!("`{what}` is not available"))
                    .with_note("this syntax needs the Prelude")
                    .with_help("import the Prelude"),
            );
        }
        g
    }

    // ---- checking ----

    fn check_type(&self, cx: &mut Cxt, e: &rast::Expr) -> Term {
        if matches!(e.kind, ExprKind::Unit | ExprKind::Tuple(_)) {
            return self.check(cx, e, &Val::LType, Mult::Zero);
        }
        let in_type = self.in_type.replace(true);
        let (t, s) = self.infer(cx, e, Mult::Zero);
        self.in_type.set(in_type);
        match self.whnf(&s) {
            Val::Type | Val::LType | Val::Error => t,
            Val::Neutral(Head::Meta(_), _) => {
                self.unify_or_err(cx, sp(e), &Val::Type, &s);
                t
            }
            other => {
                self.report(
                    self.error("E1200", sp(e), "expected a type")
                        .with_note(format!(
                            "this expression has type `{}`",
                            self.show(sp(e), cx, &other)
                        )),
                );
                Term::Error
            }
        }
    }

    fn check(&self, cx: &mut Cxt, e: &rast::Expr, ty: &Val, rig: Mult) -> Term {
        #[cfg(test)]
        ELAB_CALLS.with(|c| c.set(c.get() + 1));
        if self.too_deep(sp(e)) {
            return Term::Error;
        }
        self.checking(cx, ty, rig, |this, cx| this.check_mode(cx, e, ty, rig))
    }

    /// `f`, the check of an expression against `ty` at `rig` once the mode
    /// ([`Elab::check_mode`]) is set for it: run time, erased value or type.
    fn checking(
        &self,
        cx: &mut Cxt,
        ty: &Val,
        rig: Mult,
        f: impl FnOnce(&Self, &mut Cxt) -> Term,
    ) -> Term {
        // Only `e` itself is the erased argument of an application
        // (`Elab::direct_now`), not what is inside it, nor a type.
        let direct = self.direct_arg.replace(None);
        let saved = (
            self.erased.get(),
            self.in_type.get(),
            self.direct_now.replace(None),
        );
        if rig == Mult::Zero {
            if self.type_like(ty) {
                self.in_type.set(true);
            } else {
                self.in_type.set(false);
                if saved.0.is_none() {
                    self.erased.set(Some(cx.lvl()));
                }
                self.direct_now.set(direct);
            }
        }
        let t = f(self, cx);
        self.erased.set(saved.0);
        self.in_type.set(saved.1);
        self.direct_now.set(saved.2);
        t
    }

    /// A type, or a function returning one (a type family): an erased
    /// argument of this type is a type, not evidence (BUG-0033).
    fn type_like(&self, ty: &Val) -> bool {
        let mut t = self.whnf(ty);
        loop {
            match t {
                Val::Type | Val::LType => return true,
                Val::Pi(_, _, _, _, c) => t = self.whnf(&self.ev().inst(&c, Val::Error)),
                _ => return false,
            }
        }
    }

    /// `check` once the mode (run time, erased value, type) is set.
    fn check_mode(&self, cx: &mut Cxt, e: &rast::Expr, ty: &Val, rig: Mult) -> Term {
        if let Some(t) = self.check_refined(cx, e, ty, rig) {
            return t;
        }
        if self.prog.builtins.bool_.is_some() && self.short_circuit(e).is_some() {
            let (t, bt) = self.infer(cx, e, rig);
            self.unify_or_err(cx, sp(e), ty, &bt);
            return t;
        }
        let span = sp(e);
        let wty = self.whnf(ty);
        if let Val::Pi(x, m, Icit::Impl, a, c) = &wty {
            // A runtime lambda (a dictionary) evaluates its body at each call.
            let held = (*m != Mult::Zero).then(|| std::mem::take(&mut cx.holders));
            let l = self.push(cx, x, *m, a, None, span, None);
            let b = self.ev().inst(c, Val::var(l));
            let body = self.check(cx, e, &b, rig);
            self.pop(cx, false);
            if let Some(h) = held {
                cx.holders = h;
            }
            let at = self.quote(cx, a);
            return Term::Lam(x.clone(), *m, Icit::Impl, Rc::new(at), Rc::new(body));
        }
        match &e.kind {
            ExprKind::Lam(bs, body) if matches!(wty, Val::Pi(..)) => {
                self.check_lam(cx, bs, body, &wty, rig, span)
            }
            ExprKind::Let(bs, body) => self.elab_let(cx, bs, body, Some(ty), rig).0,
            ExprKind::Case(s, alts) => self.elab_case(cx, s, &AltRef::of(alts), ty, rig, span),
            ExprKind::Rewrite(p, b) => self.elab_rewrite(cx, p, b, ty, rig, span),
            ExprKind::With(s, alts) => self.elab_with(cx, s, alts, ty, rig, span),
            ExprKind::If(c, t, f) => self.check_if(cx, c, t, f, ty, rig, span),
            ExprKind::Do(ss) => {
                if self.io_kind(&wty).is_some() {
                    return self.elab_io_do(cx, ss, &wty, rig, span);
                }
                match self.desugar_do(ss, span, false) {
                    Some(d) => self.check(cx, &d, ty, rig),
                    None => Term::Error,
                }
            }
            ExprKind::Lit(SLit::Int(n)) => self.check_int(cx, *n, false, &wty, span),
            ExprKind::Lit(SLit::Float(x)) if !matches!(wty, Val::Neutral(Head::Meta(_), _)) => {
                if self.is_prim_type(&wty, self.prog.builtins.float) {
                    Term::Lit(Lit::Float(*x))
                } else if let Some((_, con, None)) = self.c_literal_type(&wty) {
                    Term::App(
                        Rc::new(Term::Global(con)),
                        Rc::new(Term::Lit(Lit::Float(*x))),
                        Icit::Expl,
                    )
                } else {
                    self.fallback(cx, e, ty, rig)
                }
            }
            ExprKind::App(f, a)
                if matches!(f.kind, ExprKind::Global(g) if Some(g) == self.prog.builtins.negate)
                    && matches!(
                        a.kind,
                        ExprKind::Lit(SLit::Int(_)) | ExprKind::Lit(SLit::Float(_))
                    ) =>
            {
                match &a.kind {
                    ExprKind::Lit(SLit::Int(n)) => self.check_int(cx, *n, true, &wty, span),
                    ExprKind::Lit(SLit::Float(x))
                        if self.is_prim_type(&wty, self.prog.builtins.float) =>
                    {
                        Term::Lit(Lit::Float(-*x))
                    }
                    ExprKind::Lit(SLit::Float(x)) => match self.c_literal_type(&wty) {
                        Some((_, con, None)) => Term::App(
                            Rc::new(Term::Global(con)),
                            Rc::new(Term::Lit(Lit::Float(-*x))),
                            Icit::Expl,
                        ),
                        _ => self.fallback(cx, e, ty, rig),
                    },
                    _ => self.fallback(cx, e, ty, rig),
                }
            }
            ExprKind::Unit if matches!(wty, Val::Type | Val::LType) => {
                match self.builtin(self.prog.builtins.unit, "Unit", span) {
                    Some(g) => Term::Global(g),
                    None => Term::Error,
                }
            }
            ExprKind::Tuple(es) if matches!(wty, Val::Type | Val::LType) => {
                let Some(pair) = self.builtin(self.prog.builtins.pair, "Pair", span) else {
                    return Term::Error;
                };
                // The components may be linear (`Pair` propagates it).
                let ts: Vec<Term> = es
                    .iter()
                    .map(|x| self.check(cx, x, &Val::LType, Mult::Zero))
                    .collect();
                let mut it = ts.into_iter().rev();
                let mut acc = it.next().unwrap_or(Term::Error);
                for t in it {
                    acc = Term::App(
                        Rc::new(Term::App(
                            Rc::new(Term::Global(pair)),
                            Rc::new(t),
                            Icit::Expl,
                        )),
                        Rc::new(acc),
                        Icit::Expl,
                    );
                }
                if matches!(wty, Val::Type) {
                    let v = self.eval(cx, &acc);
                    self.check_type_arg(cx, &v, &wty, span);
                }
                acc
            }
            ExprKind::Tuple(_) | ExprKind::List(_) => match self.desugar_value(e) {
                Some(d) => self.check(cx, &d, ty, rig),
                None => Term::Error,
            },
            ExprKind::Hole(h) => {
                let mut d = self
                    .error("E1211", span, format!("hole `?{h}`"))
                    .with_note(format!("goal: {}", self.show(span, cx, ty)));
                for l in 0..cx.lvl() {
                    let n = &cx.names[l as usize];
                    if n.contains('$') {
                        continue;
                    }
                    let t = self.ty_val(cx, l);
                    let mut sub = cx.clone();
                    sub.env.truncate(l as usize);
                    sub.names.truncate(l as usize);
                    d = d.with_note(format!(
                        "  {} {n} : {}",
                        cx.mults[l as usize].name_in(self.notation(span)),
                        self.show(span, &sub, &t)
                    ));
                }
                self.report(d);
                Term::Error
            }
            ExprKind::Wildcard => self.fresh_meta(cx, span),
            _ => self.fallback(cx, e, ty, rig),
        }
    }

    fn fallback(&self, cx: &mut Cxt, e: &rast::Expr, ty: &Val, rig: Mult) -> Term {
        if let ExprKind::App(..) = e.kind {
            *self.app_expect.borrow_mut() = Some(ty.clone());
        }
        // An expected type that a refinement is the default of keeps the
        // refinement of what is checked against it (`map (divNZ 10) [x,
        // y]` with `x` refined, `coerce.rs`).
        let awaits = self.awaits_refinement(ty);
        let (t, a) = self.infer_with(cx, e, rig, awaits);
        self.app_expect.borrow_mut().take();
        let (t, a) = self.insert_implicits(cx, t, a, sp(e));
        // What has no known type of its own then (`5 - 5`) is checked
        // against the type that the meta turns out to have later.
        if awaits && self.is_late(ty, &a) {
            return self.late_value(cx, sp(e), ty, &a, t, rig);
        }
        // A function value is coerced where it is used at a type with other
        // refinements (12-cirkalang.md §9.1).
        match self.coerce_or_err(cx, sp(e), ty, &a, t, rig) {
            Some(t) => {
                if self.type_valued(cx.lvl(), ty) {
                    let tv = self.eval(cx, &t);
                    self.check_type_arg(cx, &tv, ty, sp(e));
                }
                t
            }
            None => Term::Error,
        }
    }

    fn is_prim_type(&self, v: &Val, g: Option<GName>) -> bool {
        matches!(v, Val::Neutral(Head::Global(h), sp) if sp.is_empty() && Some(*h) == g)
    }

    /// The C type `v` of `Foreign` whose literals are written as numbers,
    /// its constructor and the range of its integers (`None`: a
    /// floating-point type).
    fn c_literal_type(&self, v: &Val) -> Option<(GName, GName, Option<(i128, i128)>)> {
        let Val::Data(d, args) = v else {
            return None;
        };
        if !args.is_empty() {
            return None;
        }
        let range = match self.prog.name(*d).strip_prefix("Foreign.")? {
            "CChar" => Some((i128::from(i8::MIN), i128::from(i8::MAX))),
            "CUChar" => Some((0, i128::from(u8::MAX))),
            "CShort" => Some((i128::from(i16::MIN), i128::from(i16::MAX))),
            "CUShort" => Some((0, i128::from(u16::MAX))),
            "CInt" => Some((i128::from(i32::MIN), i128::from(i32::MAX))),
            "CUInt" => Some((0, i128::from(u32::MAX))),
            "CLong" | "CLLong" | "CSSize" => Some((i128::from(i64::MIN), i128::from(i64::MAX))),
            "CULong" | "CULLong" | "CSize" => Some((0, i128::from(u64::MAX))),
            "CBool" => Some((0, 1)),
            "CFloat" | "CDouble" => None,
            _ => return None,
        };
        match self.prog.get(*d) {
            Global::Data { cons, .. } if cons.len() == 1 => Some((*d, cons[0], range)),
            _ => None,
        }
    }

    fn check_int(&self, cx: &mut Cxt, n: u128, neg: bool, wty: &Val, span: Span) -> Term {
        let b = &self.prog.builtins;
        let too_big = |what: &str| {
            self.report(self.error("E1200", span, format!("literal out of range for `{what}`")));
            Term::Error
        };
        if matches!(wty, Val::Neutral(Head::Meta(_), _)) {
            // Decided when the type is known (`1 + x`), `Int` by default.
            let meta = self.fresh_meta(cx, span);
            self.pending.borrow_mut().push(Pending {
                meta: meta.clone(),
                cx: cx.clone(),
                goal: Goal::Int {
                    n,
                    neg,
                    ty: wty.clone(),
                },
                span,
                erased: self.in_erased_value(),
                zero_mult: self.never_runs(Mult::Many, None),
                hoist: self.direct_now.get(),
                head: None,
                written: None,
            });
            return meta;
        }
        if self.is_prim_type(wty, b.int) {
            let v = if neg { -(n as i128) } else { n as i128 };
            if v < i64::MIN as i128 || v > i64::MAX as i128 {
                return too_big("Int");
            }
            return Term::Lit(Lit::Int(v as i64));
        }
        if self.is_prim_type(wty, b.uint) && !neg {
            if n > u64::MAX as u128 {
                return too_big("UInt");
            }
            return Term::Lit(Lit::UInt(n as u64));
        }
        if self.is_prim_type(wty, b.float) {
            let x = n as f64;
            return Term::Lit(Lit::Float(if neg { -x } else { x }));
        }
        // A C type of `Foreign` (spec-v0.0.6.md §1.1): its constructor
        // applied to the literal, in the range of the C type.
        if let Some((d, con, range)) = self.c_literal_type(wty) {
            let v = if neg { -(n as i128) } else { n as i128 };
            let lit = match range {
                None => Lit::Float(v as f64),
                Some((lo, hi)) if v < lo || v > hi => {
                    return too_big(self.prog.short_name(d));
                }
                // Unsigned 64-bit values keep their bits.
                Some(_) => Lit::Int(v as u64 as i64),
            };
            return Term::App(
                Rc::new(Term::Global(con)),
                Rc::new(Term::Lit(lit)),
                Icit::Expl,
            );
        }
        if let Val::Data(d, _) = wty
            && Some(*d) == b.nat
            && !neg
            && let (Some(z), Some(s)) = (b.zero, b.succ)
        {
            if n > 10_000 {
                return too_big("Nat (at most 10000)");
            }
            let mut t = Term::Global(z);
            for _ in 0..n {
                t = Term::App(Rc::new(Term::Global(s)), Rc::new(t), Icit::Expl);
            }
            return t;
        }
        // Any other type: `fromInt`, if it has a `Num` instance.
        let v = if neg { -(n as i128) } else { n as i128 };
        if let (Some(num), Some(from_int)) = (b.num, b.from_int)
            && v >= i64::MIN as i128
            && v <= i64::MAX as i128
        {
            let goal = Val::Data(num, vec![(wty.clone(), Icit::Expl)]);
            let dict = match self.search(cx, &goal, 0) {
                // No instance is chosen for a refined type (BUG-0114): the
                // search compares base types, and found one for the base
                // type.
                Search::Found(_) if self.refined_goal(cx, &goal, span, None) => {
                    return Term::Error;
                }
                Search::Found(d) => Some(d),
                Search::NotFound => None,
                Search::Stuck => {
                    // As for the constraints of functions (BUG-0081).
                    self.ev().mark_base_only(cx.lvl(), &goal);
                    let meta = self.fresh_meta(cx, span);
                    self.pending.borrow_mut().push(Pending {
                        meta: meta.clone(),
                        cx: cx.clone(),
                        goal: Goal::Instance(goal),
                        span,
                        erased: self.in_erased_value(),
                        zero_mult: self.never_runs(Mult::Many, None),
                        hoist: None,
                        head: None,
                        written: None,
                    });
                    Some(meta)
                }
            };
            if let Some(d) = dict {
                let t = Term::App(
                    Rc::new(Term::Global(from_int)),
                    Rc::new(self.quote(cx, wty)),
                    Icit::Impl,
                );
                let t = Term::App(Rc::new(t), Rc::new(d), Icit::Impl);
                return Term::App(
                    Rc::new(t),
                    Rc::new(Term::Lit(Lit::Int(v as i64))),
                    Icit::Expl,
                );
            }
        }
        // Infer as Int and report the mismatch.
        let it = match b.int {
            Some(g) => Val::Neutral(Head::Global(g), Vec::new()),
            None => Val::Error,
        };
        self.unify_or_err(cx, span, wty, &it);
        Term::Lit(Lit::Int(v as i64))
    }

    fn check_lam(
        &self,
        cx: &mut Cxt,
        bs: &[rast::LamBinder],
        body: &rast::Expr,
        ty: &Val,
        rig: Mult,
        span: Span,
    ) -> Term {
        let saved = self.enter_scope(cx);
        let inner = if rig == Mult::Zero {
            Mult::Zero
        } else {
            Mult::One
        };
        let t = self.check_lam_go(cx, bs, body, ty, inner, span);
        // The body of a runtime lambda is evaluated at each call, so the
        // linear values it creates are not shared.
        if runtime_lam(&t) {
            cx.holders.clear();
        }
        self.exit_scope(cx, saved, rig, "E0305", "a closure used many times");
        t
    }

    fn check_lam_go(
        &self,
        cx: &mut Cxt,
        bs: &[rast::LamBinder],
        body: &rast::Expr,
        ty: &Val,
        rig: Mult,
        span: Span,
    ) -> Term {
        let Some((b, rest)) = bs.split_first() else {
            return self.check(cx, body, ty, rig);
        };
        let wty = self.whnf(ty);
        let Val::Pi(px, m, Icit::Expl, a, c) = wty else {
            if let Val::Pi(_, _, Icit::Impl, _, _) = wty {
                // Insert the implicit lambda, then continue.
                let e = mk(ExprKind::Lam(bs.to_vec(), Box::new(body.clone())), span);
                return self.check(cx, &e, ty, rig);
            }
            self.report(
                self.error(
                    "E1200",
                    b.span,
                    "this lambda is not expected to be a function",
                )
                .with_note(format!("expected `{}`", self.show(b.span, cx, ty))),
            );
            return Term::Error;
        };
        if let Some(bm) = b.mult {
            let bm = conv_mult(bm);
            if bm != m {
                // The keywords of the v2 notation (`lin`, `many`) quoted.
                let n = self.notation(b.span);
                let word = |m: Mult| match n {
                    Notation::Legacy => m.name().to_string(),
                    Notation::V2 => format!("`{}`", m.name_in(n)),
                };
                self.report(self.error(
                    "E1200",
                    b.span,
                    format!(
                        "multiplicity mismatch: the binder has {} but the type expects {}",
                        word(bm),
                        word(m)
                    ),
                ));
            }
        }
        let name: Name = b.name.clone().map(Into::into).unwrap_or(px.clone());
        // The type of the parameter: the expected one, or the annotation
        // where it has refinements that the expected one does not (then
        // the lambda, a function value of its own type, is coerced to the
        // expected one, `coerce.rs`).
        let mut own = None;
        if let Some(t) = &b.ty {
            let tt = self.check_type(cx, t);
            let tv = self.eval(cx, &tt);
            match self.param_annotation(cx, &a, &tv) {
                coerce::ParamAnnotation::Coerce => own = Some(tv),
                coerce::ParamAnnotation::Expected => {}
                // The callers give values of the expected type `a`, which
                // the annotation must take where refinements inside data
                // types are compared by variance (BUG-0080: `\(xs : List
                // Int) => …` where a `List {d : Int | d /= 0}` is given).
                // A type not known yet is solved to the annotation, as
                // before (`LType` too, which `Type` would also take).
                coerce::ParamAnnotation::Unify => {
                    let meta = matches!(self.whnf(&a), Val::Neutral(Head::Meta(_), _));
                    if self.prog.builtins.coerce.is_some() && !meta {
                        self.annotation_or_err(cx, t.span, &tv, &a);
                    } else {
                        self.unify_or_err(cx, t.span, &a, &tv);
                    }
                }
            }
        }
        let pty: &Val = own.as_ref().unwrap_or(&a);
        if rig != Mult::Zero {
            self.check_ubind(cx, m, pty, b.span, "parameter");
        }
        let l = self.push(cx, &name, m, pty, None, b.span, b.name.as_deref());
        let cod = self.ev().inst(&c, Val::var(l));
        let bt = self.check_lam_go(cx, rest, body, &cod, rig, span);
        self.pop(cx, rig != Mult::Zero);
        let at = self.quote(cx, pty);
        let lam = Term::Lam(name, m, Icit::Expl, Rc::new(at), Rc::new(bt));
        match own {
            None => lam,
            Some(tv) => {
                let actual = Val::Pi(px.clone(), m, Icit::Expl, Rc::new(tv), c.clone());
                let expected = Val::Pi(px, m, Icit::Expl, a, c);
                let erased = self.never_runs(rig, None);
                self.coercion(cx, span, &expected, &actual, lam, erased, CoercedFn::Lambda)
            }
        }
    }

    // ---- inference ----

    /// Applies `t` of type `a` to the implicit arguments its type starts
    /// with: metas to infer, except a precondition (an erased `{u : () |
    /// p}`, `requires` in the v2 syntax), which this application proves
    /// like a refinement ([`Elab::prove_precondition`], 12-cirkalang.md
    /// §9.1).
    fn insert_implicits(&self, cx: &Cxt, mut t: Term, mut a: Val, span: Span) -> (Term, Val) {
        loop {
            match self.whnf(&a) {
                Val::Pi(_, Mult::Zero, Icit::Impl, dom, c)
                    if let Some(p) = self.precondition(&dom) =>
                {
                    let proof = self.prove_precondition(cx, &t, &p, span);
                    let pv = self.eval(cx, &proof);
                    t = Term::App(Rc::new(t), Rc::new(proof), Icit::Impl);
                    a = self.ev().inst(&c, pv);
                }
                Val::Pi(x, pm, Icit::Impl, dom, c) => {
                    let m = self.fresh_meta(cx, span);
                    let mv = self.eval(cx, &m);
                    self.check_type_arg(cx, &mv, &dom, span);
                    let instance = self.trait_of(&dom).is_some();
                    let arg = || TypeArg {
                        cx: cx.clone(),
                        dom: (*dom).clone(),
                        arg: m.clone(),
                        callee: runtime_types::head_global(&t),
                        param: Ok(x.to_string()),
                        span,
                    };
                    // A type given at run time (BUG-0076), known when the
                    // meta is solved (`{many a : k}` with `k` = `Type`).
                    if pm != Mult::Zero && self.runtime_code() && self.may_be_type(cx.lvl(), &dom) {
                        self.check_type_arg_at_runtime(arg(), true);
                    }
                    // A value given at run time (`[many k : Int]`), which
                    // must not come from an erased variable: known when the
                    // meta is solved (`check_runtime_implicits`). An
                    // instance is checked where it is found (`try_solve`).
                    if pm != Mult::Zero && self.runtime_code() && !instance {
                        self.runtime_implicits.borrow_mut().push(arg());
                    }
                    if let Some(tr) = self.trait_of(&dom) {
                        // What the constraint is about is a base type
                        // (BUG-0081): instances are chosen by base types,
                        // and the methods make values of the type that no
                        // refinement is checked on (`x - x`, `fromInt 0`).
                        // Not for `Send`, which follows from the structure
                        // of the type (spec-v0.0.5.md §1.1): no instance is
                        // chosen, and it has no methods (`newMVar 5` at
                        // `IO (MVar {d : Int | d /= 0})`).
                        if Some(tr) != self.prog.builtins.send_trait {
                            self.ev().mark_base_only(cx.lvl(), &dom);
                        }
                        self.pending.borrow_mut().push(Pending {
                            meta: m.clone(),
                            cx: cx.clone(),
                            goal: Goal::Instance((*dom).clone()),
                            span,
                            erased: self.in_erased_value(),
                            zero_mult: self.never_runs(Mult::Many, None),
                            hoist: None,
                            head: runtime_types::head_global(&t),
                            written: refined_instances::implicit_position(&t),
                        });
                    }
                    let arg = self.implicit_marks(cx, m, &dom, pm, span);
                    t = Term::App(Rc::new(t), Rc::new(arg), Icit::Impl);
                    a = self.ev().inst(&c, mv);
                }
                _ => return (t, a),
            }
        }
    }

    /// The implicit argument `m` (a meta) of a parameter of multiplicity
    /// `pm` whose type `dom` is refined, with a mark for each layer of the
    /// refinement (BUG-0117): the value that unification finds for it is
    /// checked against the refinement as an explicit argument is, since
    /// the function assumes it. An erased one is checked before the
    /// application where that runs ([`RefineSite::hoist`], BUG-0075), and
    /// is E0501 where it never runs and is not proved. The value is the
    /// meta itself (`primRefine` evaluates to its value).
    fn implicit_marks(&self, cx: &Cxt, m: Term, dom: &Val, pm: Mult, span: Span) -> Term {
        let Some(prim) = self.prog.builtins.refine else {
            return m;
        };
        let layers = self.refinement_layers(dom);
        if layers.is_empty() {
            return m;
        }
        let direct = (pm == Mult::Zero).then(|| self.runtime_code());
        let rig = if pm == Mult::Zero {
            Mult::Zero
        } else {
            Mult::Many
        };
        let erased = self.never_runs(rig, direct);
        let mut t = m;
        for (base, pred) in layers.into_iter().rev() {
            let site = self.refine_site(span, false, None, erased, direct.is_some());
            t = self.refine_mark(cx, prim, &base, &pred, site, t);
        }
        t
    }

    fn global_type(&self, g: GName) -> Option<Val> {
        self.prog.type_of(g).map(|t| self.ev().eval(&Vec::new(), t))
    }

    /// The use at `span` of `g`, whose type is not known (yet): in the type
    /// of a declaration elaborated before the type of `g` (E1121, see
    /// [`Phase`]), in the type of a function whose type is in a signature
    /// cycle with `g` (E1123, once per cycle), or after an error that left
    /// `g` out. Anything else is a dependency that the order of the
    /// signatures missed (`order.rs`, 12-cirkalang.md §9.1, design
    /// decision 26).
    fn unknown_global(&self, g: GName, span: Span) {
        let name = self.prog.short_name(g).to_string();
        let phase = self.phase.get();
        if phase != Phase::Functions {
            let used_before = |what: &str, help: String| {
                Diagnostic::error(format!("`{name}` is used before its declaration"))
                    .with_label(span, what.to_string())
                    .with_help(help)
            };
            let not_known = || {
                Diagnostic::error(format!("`{name}` cannot be used in this type"))
                    .with_label(span, format!("the type of `{name}` is not known here"))
            };
            let d = match (phase, self.rp.info(g).kind) {
                // The types of data types, then those of constructors, are
                // elaborated in the order of the source.
                (Phase::DataTypes, rast::GKind::Data) => used_before(
                    "the types of data types can only use the data types declared before them",
                    format!("declare `{name}` before the data type that uses it"),
                ),
                (Phase::Constructors, rast::GKind::Con) => used_before(
                    "the types of constructors can only use the constructors declared before them",
                    format!("declare the data type of `{name}` before this declaration"),
                ),
                (Phase::DataTypes, _) => Diagnostic::error(format!(
                    "`{name}` cannot be used in the type of a data type or a type alias"
                ))
                .with_label(
                    span,
                    "data types and type aliases are checked before constructors, functions and \
                     trait methods",
                ),
                (Phase::Externs, _) => not_known().with_note(
                    "the types of primitives and extern functions are checked before the types \
                     of constructors, functions and trait methods",
                ),
                // Implementations come after the traits, whose methods (`>`,
                // `==`) are known in their heads.
                (Phase::Declarations, _) => not_known()
                    .with_note(
                        "the heads of implementations are checked before the types of functions",
                    )
                    .with_help(
                        "only the types of functions and the refinements of the fields of a \
                         constructor (`invariant`) may use functions",
                    ),
                _ => not_known()
                    .with_note(
                        "the types of constructors, trait methods and effect operations are \
                         checked before functions and trait methods can be used in types",
                    )
                    .with_help(
                        "only the types of functions and the refinements of the fields of a \
                         constructor (`invariant`) may use functions and trait methods",
                    ),
            };
            self.report(d.with_code("E1121"));
            return;
        }
        // Reported at each use, where the elaboration counts the error, and
        // kept once per cycle by `run`: a use may be in an elaboration whose
        // diagnostics are dropped (the probe of a tuple of types,
        // `infer_refined`), so the first use is not always reported.
        if let Some(owner) = self.sig_owner.get()
            && let Some(c) = self.sig_cycles.borrow().get(&g).cloned()
            && c.members.contains(&owner)
        {
            self.report(self.signature_cycle(&c, owner, g, span));
            return;
        }
        if self.error_count() == 0 {
            self.report(
                Diagnostic::ice(format!(
                    "`{}` has no type where it is used",
                    self.prog.name(g)
                ))
                .with_label(span, ""),
            );
        }
    }

    /// E1123: the type of `owner` uses `g` at `at`, and their types are in
    /// the signature cycle `c`.
    fn signature_cycle(&self, c: &order::SigCycle, owner: GName, g: GName, at: Span) -> Diagnostic {
        let n = |x: GName| format!("`{}`", self.prog.short_name(x));
        if g == owner {
            return Diagnostic::error(format!("the type of {} uses {} itself", n(g), n(g)))
                .with_code("E1123")
                .with_label(at, "used in its own type")
                .with_note(
                    "a function's type is checked before the uses of the function, so it cannot \
                     use the function itself",
                )
                .with_help("remove the use, e.g. state the property as a separate lemma");
        }
        let path = c.path(g, owner).unwrap_or_else(|| vec![(owner, at)]);
        let names: Vec<String> = [owner, g]
            .into_iter()
            .chain(path.iter().map(|p| p.0))
            .map(n)
            .collect();
        let mut d = Diagnostic::error(format!("signature cycle: {}", names.join(" -> ")))
            .with_code("E1123")
            .with_label(at, format!("the type of {} uses {}", n(owner), n(g)));
        let mut user = g;
        for &(x, used_at) in &path {
            if used_at != at {
                d = d.with_secondary(used_at, format!("the type of {} uses {}", n(user), n(x)));
            }
            user = x;
        }
        d.with_note(
            "a function's type is checked after the types of the functions that it uses, \
             wherever they are declared, so the types of functions cannot use each other",
        )
        .with_help("remove one of the uses, e.g. state the property as a separate lemma")
    }

    /// `a && b` is `if a then b else False` and `a || b` is
    /// `if a then True else b` (spec-v0.0.3.md §4.3): the right operand is
    /// evaluated only when needed.
    /// `a && b` and `a || b` (the Prelude's `and` and `or`), which are
    /// matches: `if a then b else False` and `if a then True else b`. The
    /// operands, the constructor of the other branch, and whether it is
    /// `&&`.
    fn short_circuit<'e>(
        &self,
        e: &'e rast::Expr,
    ) -> Option<(&'e rast::Expr, &'e rast::Expr, rast::Expr, bool)> {
        let ExprKind::App(f, b) = &e.kind else {
            return None;
        };
        let ExprKind::App(op, a) = &f.kind else {
            return None;
        };
        let ExprKind::Global(g) = op.kind else {
            return None;
        };
        let b_ = &self.prog.builtins;
        let con = |c: Option<GName>| c.map(|c| mk(ExprKind::Global(c), e.span));
        if Some(g) == b_.and {
            Some((a, b, con(b_.false_)?, true))
        } else if Some(g) == b_.or {
            Some((a, b, con(b_.true_)?, false))
        } else {
            None
        }
    }

    fn infer(&self, cx: &mut Cxt, e: &rast::Expr, rig: Mult) -> (Term, Val) {
        self.infer_with(cx, e, rig, false)
    }

    /// [`Elab::infer`], keeping the refinement of the type (`refined`).
    fn infer_with(&self, cx: &mut Cxt, e: &rast::Expr, rig: Mult, refined: bool) -> (Term, Val) {
        #[cfg(test)]
        ELAB_CALLS.with(|c| c.set(c.get() + 1));
        if self.too_deep(sp(e)) {
            return (Term::Error, Val::Error);
        }
        // An erased expression inferred at run time (`let 0 p = e`, the
        // proof of `rewrite`): an erased value unless its type is a type.
        let saved = (self.erased.get(), self.in_type.get());
        // What is inferred is checked against the expected type afterwards
        // (`fallback`): its own marks are not those of an argument.
        let direct = (self.direct_arg.replace(None), self.direct_now.replace(None));
        let entered = rig == Mult::Zero && saved.0.is_none() && !saved.1;
        let mark = self.erased_uses.borrow().len();
        if entered {
            self.erased.set(Some(cx.lvl()));
        }
        let (t, ty) = self.infer_refined(cx, e, rig);
        if entered && self.type_like(&ty) {
            self.erased_uses.borrow_mut().truncate(mark);
        }
        self.erased.set(saved.0);
        self.in_type.set(saved.1);
        self.direct_arg.set(direct.0);
        self.direct_now.set(direct.1);
        if refined {
            (t, ty)
        } else {
            (t, self.unrefine(ty))
        }
    }

    /// Whether what is elaborated now is an erased value of a definition
    /// body (not a type): the globals it uses must be total (BUG-0033).
    fn in_erased_value(&self) -> Option<u32> {
        if self.in_body.get() && !self.in_type.get() {
            self.erased.get()
        } else {
            None
        }
    }

    /// Whether what is elaborated now is erased (multiplicity 0): a type
    /// or an erased value, in a definition body or not (unlike
    /// [`Elab::in_erased_value`]).
    fn at_zero_mult(&self) -> bool {
        self.erased.get().is_some() || self.in_type.get()
    }

    /// E0507 (BUG-0033): `x`, a function bound at run time outside the
    /// erased value being elaborated, is applied in it. The call is never
    /// made, so its result is no evidence: the function may panic or loop.
    fn check_erased_call(&self, cx: &Cxt, l: u32, x: &str, span: Span) {
        if let Some(entry) = self.in_erased_value()
            && l < entry
            && cx.mults.get(l as usize).is_some_and(|m| *m != Mult::Zero)
        {
            self.report(
                self.error(
                    "E0507",
                    span,
                    format!("the run-time function `{x}` is applied in an erased position"),
                )
                .with_note(
                    "an erased value is never computed, so a call in it is never made: \
                     the function may panic or loop, and its result would prove anything",
                )
                .with_help(if self.in_v2(span) {
                    "pass the proof at run time, or take the function as `erased` (its callers \
                     then show that it is total)"
                } else {
                    "pass the proof at run time, or take the function with multiplicity 0 \
                     (its callers then show that it is total)"
                }),
            );
        }
    }

    /// The type without its refinement: `subsetOf A p` is `A`
    /// (spec-v0.0.4.md §3), also written through a type alias (`nz`,
    /// BUG-0082). Inferred types are not refined, so that a refinement does
    /// not spread to what a value is used for (`x + x`).
    fn unrefine(&self, ty: Val) -> Val {
        self.ev().refinements(&ty).1
    }

    fn infer_refined(&self, cx: &mut Cxt, e: &rast::Expr, rig: Mult) -> (Term, Val) {
        if let Some((a, b, k, and)) = self.short_circuit(e)
            && let Some(bool_) = self.prog.builtins.bool_
        {
            let ty = Val::Data(bool_, Vec::new());
            let (t, f) = if and { (b, &k) } else { (&k, b) };
            return (self.check_if(cx, a, t, f, &ty, rig, e.span), ty);
        }
        let span = sp(e);
        match &e.kind {
            ExprKind::Local(x) => match cx.lookup(x) {
                Some(l) => {
                    self.use_var(cx, l, rig, span);
                    (Term::Var(cx.ix(l)), self.ty_val(cx, l))
                }
                None => {
                    self.report(
                        Diagnostic::ice(format!("unbound local `{x}` after resolution"))
                            .with_label(span, ""),
                    );
                    (Term::Error, Val::Error)
                }
            },
            ExprKind::Global(g) => match self.global_type(*g) {
                Some(t) => {
                    if self.in_erased_value().is_some() {
                        self.erased_uses.borrow_mut().push((*g, span));
                    }
                    (Term::Global(*g), t)
                }
                // A global whose type is not known (yet): until BUG-0030,
                // an error term without a diagnostic.
                None => {
                    self.unknown_global(*g, span);
                    (Term::Error, Val::Error)
                }
            },
            ExprKind::Lit(l) => {
                let b = &self.prog.builtins;
                let (lit, ty) = match l {
                    SLit::Int(n) => {
                        if *n > i64::MAX as u128 {
                            self.report(self.error(
                                "E1200",
                                span,
                                "literal out of range for `Int`",
                            ));
                        }
                        (Lit::Int(*n as i64), b.int)
                    }
                    SLit::Float(x) => (Lit::Float(*x), b.float),
                    SLit::Char(c) => (Lit::Char(*c), b.char_),
                    SLit::Str(s) => (Lit::Str(s.as_str().into()), b.string),
                };
                let ty = match ty {
                    Some(g) => Val::Neutral(Head::Global(g), Vec::new()),
                    None => {
                        self.report(self.error("E1101", span, "primitive literal types are not available (the Prelude is not imported)"));
                        Val::Error
                    }
                };
                (Term::Lit(lit), ty)
            }
            ExprKind::Type | ExprKind::LType => (
                if matches!(e.kind, ExprKind::Type) {
                    Term::Type
                } else {
                    Term::LType
                },
                Val::Type,
            ),
            ExprKind::Unit => match (self.prog.builtins.mk_unit, self.prog.builtins.unit) {
                (Some(mk), Some(u)) => (Term::Global(mk), Val::Data(u, Vec::new())),
                _ => {
                    self.builtin(None, "Unit", span);
                    (Term::Error, Val::Error)
                }
            },
            ExprKind::App(f, a) => {
                if let ExprKind::Global(g) = f.kind
                    && Some(g) == self.prog.builtins.negate
                    && let ExprKind::Lit(SLit::Int(n)) = a.kind
                    && let Some(int) = self.prog.builtins.int
                {
                    return (
                        Term::Lit(Lit::Int((n as i128).wrapping_neg() as i64)),
                        Val::Neutral(Head::Global(int), Vec::new()),
                    );
                }
                self.infer_app(cx, e, rig)
            }
            ExprKind::Lam(bs, body) => self.infer_lam(cx, bs, body, rig, span),
            ExprKind::Let(bs, body) => self.elab_let(cx, bs, body, None, rig),
            ExprKind::Case(..)
            | ExprKind::If(..)
            | ExprKind::Do(..)
            | ExprKind::Hole(_)
            | ExprKind::Rewrite(..)
            | ExprKind::With(..) => {
                // An inferred match has a non-dependent type: it does not
                // depend on the matched variables, which the branches refine
                // (those of a tuple that an alternative takes apart).
                let mut mask = cx.bound.clone();
                if let ExprKind::Case(s, alts) = &e.kind
                    && let Some(cols) = tuple_scrutinee(cx, s, alts.iter().map(|a| &a.pat))
                {
                    for (l, split) in cols {
                        if split {
                            mask[l as usize] = false;
                        }
                    }
                } else if let ExprKind::Case(s, _) | ExprKind::If(s, _, _) = &e.kind
                    && let ExprKind::Local(x) = &s.kind
                    && let Some(l) = cx.lookup(x)
                {
                    mask[l as usize] = false;
                }
                let m = self.fresh_meta_masked(&mask, span);
                let ty = self.eval(cx, &m);
                let t = self.check(cx, e, &ty, rig);
                (t, ty)
            }
            ExprKind::Wildcard => {
                let m = self.fresh_meta(cx, span);
                let ty = self.eval(cx, &m);
                (self.fresh_meta(cx, span), ty)
            }
            ExprKind::Pi {
                mult,
                implicit,
                name,
                name_span,
                dom,
                cod,
            } => {
                let a = self.check_type(cx, dom);
                let av = self.eval(cx, &a);
                if *implicit
                    && name.is_none()
                    && self.trait_of(&av).is_none()
                    && !matches!(self.whnf(&av), Val::Error)
                {
                    self.report(
                        self.error("E1250", dom.span, "a constraint must be a trait")
                            .with_note(format!("this is `{}`", self.show(dom.span, cx, &av))),
                    );
                }
                // A constraint chooses an instance where the function is
                // applied: no refinement in it (BUG-0114).
                if *implicit && self.trait_of(&av).is_some() {
                    self.record_instance_type(cx, &av, dom, InstanceSite::Constraint);
                } else if *implicit && name.is_some() {
                    // Its argument is found by unification: no refinement
                    // inside it (BUG-0117).
                    self.record_instance_type(cx, &av, dom, InstanceSite::ImplicitParam);
                }
                let univ = self.is_universe_valued(cx.lvl(), &av);
                let m = match mult {
                    Some(m) => {
                        let m = conv_mult(*m);
                        if m != Mult::Zero && univ {
                            self.report(
                                self.error("E1240", *name_span, "a type is passed at runtime")
                                    .with_note("types do not exist at runtime")
                                    .with_help(if self.in_v2(*name_span) {
                                        "give the binder `erased` (or leave the multiplicity out)"
                                    } else {
                                        "give the binder multiplicity 0 (or leave it out)"
                                    }),
                            );
                        }
                        m
                    }
                    None if *implicit || univ => Mult::Zero,
                    None => Mult::Many,
                };
                let x: Name = name.clone().unwrap_or_else(|| "_".into()).into();
                self.push(cx, &x, m, &av, None, *name_span, name.as_deref());
                let b = self.check_type(cx, cod);
                self.pop(cx, false);
                let i = if *implicit { Icit::Impl } else { Icit::Expl };
                (Term::Pi(x, m, i, Rc::new(a), Rc::new(b)), Val::Type)
            }
            ExprKind::Ann(x, t) => {
                let tt = self.check_type(cx, t);
                let tv = self.eval(cx, &tt);
                let xt = self.check(cx, x, &tv, rig);
                (xt, tv)
            }
            ExprKind::Tuple(es) => {
                // A tuple of types is a type.
                if let Some(first) = es.first() {
                    let mut probe = cx.clone();
                    let infer = || self.infer(&mut probe, first, Mult::Zero);
                    let (_, s) = self.probe(sp(first), infer);
                    if matches!(self.whnf(&s), Val::Type | Val::LType) {
                        return (self.check(cx, e, &Val::LType, Mult::Zero), Val::Type);
                    }
                }
                match self.desugar_value(e) {
                    Some(d) => self.infer(cx, &d, rig),
                    None => (Term::Error, Val::Error),
                }
            }
            ExprKind::List(_) => match self.desugar_value(e) {
                Some(d) => self.infer(cx, &d, rig),
                None => (Term::Error, Val::Error),
            },
        }
    }

    /// `span` is in a file in the v2 syntax: helps are worded in it
    /// (FEAT-0306).
    pub(crate) fn in_v2(&self, span: Span) -> bool {
        self.prog.v2_files.contains(&span.file)
    }

    /// The global `g` is declared in a file in the v2 syntax.
    pub(crate) fn declared_in_v2(&self, g: GName) -> bool {
        self.rp
            .globals
            .get(g.0 as usize)
            .is_some_and(|gi| self.in_v2(gi.span))
    }

    /// The source at `span` when it is one line of at most 60 characters,
    /// for a rewrite example (FEAT-0306).
    pub(crate) fn snippet(&self, span: Span) -> Option<&'r str> {
        self.sources.and_then(|sm| sm.snippet(span, 60))
    }

    /// A value of type `dom` is never a pair: a function, or a data or
    /// primitive type other than `Pair`, or a refinement of one. Not a
    /// type still unknown, nor a sort: `(Int, Bool)` is a type
    /// (`Either (Int, Bool) String`).
    fn never_pair(&self, dom: &Val) -> bool {
        match self.whnf(dom) {
            Val::Pi(..) => true,
            Val::Data(g, _) => Some(g) != self.prog.builtins.pair,
            Val::Neutral(Head::Global(g), es) => match &es[..] {
                [] => matches!(self.prog.get(g), Global::Prim { .. }),
                [Elim::App(base, _), Elim::App(..)] if Some(g) == self.prog.builtins.subset_of => {
                    self.never_pair(base)
                }
                _ => false,
            },
            _ => false,
        }
    }

    /// The number of explicit parameters of the type `ty` (in a context
    /// of `lvl` variables).
    fn explicit_params(&self, lvl: u32, ty: &Val) -> usize {
        let mut n = 0;
        let mut t = self.whnf(ty);
        let mut l = lvl;
        while let Val::Pi(_, _, icit, _, c) = t {
            n += usize::from(icit == Icit::Expl);
            t = self.whnf(&self.ev().inst(&c, Val::var(l)));
            l += 1;
        }
        n
    }

    /// E1200 for `f(a, b)` (FEAT-0306): the tuple given to the function
    /// at `t.callee`, which takes its arguments one at a time. Its
    /// components were checked as the next arguments, against `found`.
    fn tuple_call(&self, cx: &Cxt, t: &TupleCall, found: &[Val]) -> Diagnostic {
        let whole = t.callee.to(t.tuple);
        let call = self.snippet(whole);
        let f = self.snippet(t.callee);
        // Each component as an argument; one that is itself such a call
        // is rewritten too (`add(1, add(2, 3))`, `add 1 (add 2 3)`).
        let parts: Option<Vec<String>> = t
            .parts
            .iter()
            .map(|&(s, atomic)| {
                if let Some(r) = self.tuple_rewrites.borrow().get(&s) {
                    return Some(format!("({r})"));
                }
                self.snippet(s).map(|x| {
                    if (atomic && !x.starts_with('-')) || parenthesized(x) {
                        x.to_string()
                    } else {
                        format!("({x})")
                    }
                })
            })
            .collect();
        let rewritten = f
            .zip(parts)
            .map(|(f, ps)| format!("{f} {}", ps.join(" ")))
            .filter(|r| r.chars().count() <= 60);
        // The type the tuple would have: the pair of the types its
        // components were checked against.
        let pair = self.prog.builtins.pair.and_then(|p| {
            let mut it = found.iter().rev();
            let last = it.next()?.clone();
            Some(it.fold(last, |acc, a| {
                Val::Data(p, vec![(a.clone(), Icit::Expl), (acc, Icit::Expl)])
            }))
        });
        let mut d = Diagnostic::error("type mismatch")
            .with_code("E1200")
            .with_label(t.tuple, "one argument: a tuple")
            .with_note(format!("expected `{}`", t.expected));
        let calls = self.tuple_calls.get();
        self.tuple_calls.set(calls + 1);
        let own_errors = self
            .error_count()
            .saturating_sub(t.errors_before)
            .saturating_sub(calls - t.calls_before);
        if let Some(p) = pair
            && found.len() == t.parts.len()
            && own_errors == 0
        {
            d = d.with_note(format!("   found `{}`", self.show(t.tuple, cx, &p)));
        }
        d = d.with_note(match (call, f) {
            (Some(c), Some(f)) => format!(
                "`{c}` applies `{f}` to one tuple; a function takes its arguments one at a time"
            ),
            _ => "this applies the function to one tuple; a function takes its arguments one at \
                  a time"
                .to_string(),
        });
        match rewritten {
            Some(r) => {
                self.tuple_rewrites.borrow_mut().insert(whole, r.clone());
                d.with_help(format!("apply it to each argument in turn: `{r}`"))
                    .with_suggestion(whole, r)
            }
            None => {
                let names = ["a", "b", "c", "d", "e", "f", "g", "h"];
                let args: Vec<&str> = (0..t.parts.len())
                    .map(|i| names.get(i).copied().unwrap_or("x"))
                    .collect();
                let head = f.filter(|f| f.chars().count() <= 30).unwrap_or("f");
                d.with_help(format!(
                    "apply it to each argument in turn: `{head} {}`",
                    args.join(" ")
                ))
            }
        }
    }

    fn infer_app(&self, cx: &mut Cxt, e: &rast::Expr, rig: Mult) -> (Term, Val) {
        let mut args = Vec::new();
        let mut h = e;
        while let ExprKind::App(f, a) = &h.kind {
            args.push(a.as_ref());
            h = f;
        }
        args.reverse();
        if let ExprKind::Local(x) = &h.kind
            && let Some(l) = cx.lookup(x)
        {
            self.check_erased_call(cx, l, x, sp(e));
        }
        let expect = self.app_expect.borrow_mut().take();
        let (mut t, mut ty) = self.infer(cx, h, rig);
        // Constructor fields are used as often as the constructed value
        // (`1·ω = 1`, spec §4.5).
        let is_con =
            matches!(h.kind, ExprKind::Global(g) if matches!(self.prog.get(g), Global::Con { .. }));
        // A constructor checked against a known type: its result type
        // (when it does not depend on the explicit fields) is unified
        // first, so that the fields are checked against known types
        // (`Yes (case p of Refl => Refl) : Dec (S n = S m)`). So is the
        // result of any function where the expected type has refinements
        // inside the arguments of type formers (BUG-0080): `pure x` at `IO
        // {r : Int | r > 0}` checks `x` against the refinement (a mark),
        // where the type `IO Int` inferred from `x` could not be used
        // (with the strict comparison of refinements, `Ev::sub_args`).
        // Not for refinements at contravariant places only (`Pred {d : Int
        // | d /= 0}`), where a result without them may be used as it is:
        // unified first, they would check the arguments against them.
        if let Some(exp) = expect
            && (is_con
                || (self.prog.builtins.coerce.is_some()
                    && self.refined_inside(&exp, Variance::Co, 0)))
        {
            let (t2, ty2) = self.insert_implicits(cx, t, ty, sp(h));
            t = t2;
            ty = ty2;
            let mut r = ty.clone();
            let mut ok = true;
            for _ in 0..args.len() {
                match self.whnf(&r) {
                    Val::Pi(_, _, Icit::Expl, _, c) => r = self.ev().inst(&c, Val::Error),
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok && !matches!(self.whnf(&r), Val::Pi(..)) {
                let rt = self.ev().quote(cx.lvl(), &r);
                if !mentions_error(&rt) {
                    let _ = self.ev().unify(cx.lvl(), &exp, &r);
                }
            }
        }
        // Explicit fields declared `ω` keep their multiplicity (§5.6).
        let con_shared: Vec<bool> = match &h.kind {
            ExprKind::Global(g) => match self.prog.get(*g) {
                Global::Con {
                    field_shared,
                    field_icits,
                    ..
                } => field_shared
                    .iter()
                    .zip(field_icits)
                    .filter(|(_, i)| **i == Icit::Expl)
                    .map(|(s, _)| *s)
                    .collect(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
        let mut expl_k = 0;
        let mut span = sp(h);
        // The function applied, for the messages about its arguments.
        let callee = match h.kind {
            ExprKind::Global(g) => Some(g),
            _ => None,
        };
        // A linear argument that is not a variable (whose usage is tracked).
        let mut lin_arg = None;
        // The arguments still to apply: `f(a, b)` puts the components of
        // the tuple in front (FEAT-0306), applied one at a time.
        let mut to_apply = std::collections::VecDeque::from(args);
        // `f(a, b)` while its components are applied: what to report, the
        // types they are checked against, and how many are left.
        let mut spread: Option<(TupleCall, Vec<Val>, usize)> = None;
        while let Some(a) = to_apply.pop_front() {
            let (t2, ty2) = self.insert_implicits(cx, t, ty, span);
            t = t2;
            ty = ty2;
            // A value of unknown type that is applied is a function:
            // refine `?m` to `(x : ?A) -> ?B x`.
            if let Val::Neutral(Head::Meta(_), sp_) = self.whnf(&ty) {
                // The new metas may only depend on the variables the
                // applied meta can see (its spine), or solving it escapes.
                let mut mask = vec![false; cx.bound.len()];
                for e in &sp_ {
                    if let Elim::App(v, _) = e
                        && let Val::Neutral(Head::Var(l), es) = self.whnf(v)
                        && es.is_empty()
                        && (l as usize) < mask.len()
                    {
                        mask[l as usize] = cx.bound[l as usize];
                    }
                }
                let dom = self.fresh_meta_masked(&mask, span);
                let dv = self.eval(cx, &dom);
                let mut cx2 = cx.clone();
                self.push(&mut cx2, "x", Mult::Many, &dv, None, span, None);
                // Non-dependent: the codomain does not mention `x`.
                mask.push(false);
                let cod = self.fresh_meta_masked(&mask, span);
                let pi = Term::Pi(
                    "x".into(),
                    Mult::Many,
                    Icit::Expl,
                    Rc::new(dom),
                    Rc::new(cod),
                );
                let pv = self.eval(cx, &pi);
                if self.ev().unify(cx.lvl(), &ty, &pv).is_ok() {
                    ty = pv;
                }
            }
            // `f(a, b)` where `f` takes its arguments one at a time and its
            // parameter is never a pair: the components are its next
            // arguments, checked as such (FEAT-0306).
            if spread.is_none()
                && let ExprKind::Tuple(cs) = &a.kind
                && cs.len() >= 2
                && let Val::Pi(_, _, Icit::Expl, dom, _) = self.whnf(&ty)
                && self.never_pair(&dom)
                && self.explicit_params(cx.lvl(), &ty) >= cs.len()
            {
                let call = TupleCall {
                    callee: span,
                    tuple: sp(a),
                    parts: cs.iter().map(|c| (sp(c), is_atomic(c))).collect(),
                    expected: self.show(sp(a), cx, &dom),
                    errors_before: self.error_count(),
                    calls_before: self.tuple_calls.get(),
                };
                spread = Some((call, Vec::new(), cs.len()));
                for c in cs.iter().rev() {
                    to_apply.push_front(c);
                }
                continue;
            }
            match self.whnf(&ty) {
                Val::Pi(px, m, Icit::Expl, dom, c) => {
                    if let Some((_, found, _)) = &mut spread {
                        found.push(dom.as_ref().clone());
                    }
                    let con_field = is_con && !con_shared.get(expl_k).copied().unwrap_or(false);
                    expl_k += 1;
                    let arg_errors = self.error_count();
                    let known = if m == Mult::Many && !con_field && rig != Mult::Zero {
                        self.resource_free_known(cx, &dom)
                    } else {
                        Some(false)
                    };
                    let at = if known.is_none() {
                        // Whether the argument is resource-free is only known
                        // after checking it (`length xs` with `List ?a`):
                        // check it as a scope and scale its usage afterwards.
                        let saved = self.enter_scope(cx);
                        let at = self.check(cx, a, &dom, Mult::One);
                        let (code, what) = if matches!(a.kind, ExprKind::Lam(..)) {
                            ("E0305", "a closure used many times")
                        } else {
                            ("E0303", "an argument used many times")
                        };
                        let f = match self.resource_free_known(cx, &dom) {
                            Some(true) => Mult::One,
                            Some(false) => Mult::Many,
                            // Still blocked (`Array ?n` with a literal whose
                            // type is decided later): assume it is used once
                            // and check again when the definition is done.
                            None => {
                                self.defer_resource_free(cx, &saved, &dom, code, what);
                                Mult::One
                            }
                        };
                        self.exit_scope(cx, saved, rig.times(f), code, what);
                        at
                    } else {
                        let m = if m == Mult::Many && (con_field || known == Some(true)) {
                            Mult::One
                        } else {
                            m
                        };
                        // An erased argument: the checks of its refinements
                        // run before the application, if it runs (BUG-0075).
                        self.direct_arg.set(
                            (m == Mult::Zero).then(|| rig != Mult::Zero && self.runtime_code()),
                        );
                        let at = self.check(cx, a, &dom, rig.times(m));
                        self.direct_arg.set(None);
                        at
                    };
                    // `Unique t` is only a promise of speed (updates check
                    // at run time that the value is not shared, §7.2):
                    // holding one is harmless.
                    if m != Mult::Zero
                        && lin_arg.is_none()
                        && !matches!(a.kind, ExprKind::Local(_))
                        && self.univ_of(cx, &dom) == Univ::LType
                        && !self.is_unique(&dom)
                    {
                        lin_arg = Some(sp(a));
                        self.note_held(cx, sp(a), &dom);
                    }
                    // A type given at run time (BUG-0076): known now, or when
                    // the type of the parameter is (`(a : k)` with `k`
                    // given `Type`). Not after an error in the argument.
                    if m != Mult::Zero
                        && rig != Mult::Zero
                        && self.error_count() == arg_errors
                        && self.runtime_code()
                        && self.may_be_type(cx.lvl(), &dom)
                    {
                        self.check_type_arg_at_runtime(
                            TypeArg {
                                cx: cx.clone(),
                                dom: (*dom).clone(),
                                arg: at.clone(),
                                callee,
                                param: coerce::user_name(&px).ok_or(expl_k),
                                span: sp(a),
                            },
                            false,
                        );
                    }
                    // The argument is evaluated only for a dependent type:
                    // in `a ++ b ++ ..` it is everything applied before.
                    let av = if term_mentions(&c.body, 0) {
                        self.eval(cx, &at)
                    } else {
                        Val::Error
                    };
                    t = Term::App(Rc::new(t), Rc::new(at), Icit::Expl);
                    ty = self.ev().inst(&c, av);
                }
                Val::Error => {
                    self.check(cx, a, &Val::Error, rig);
                    t = Term::Error;
                    ty = Val::Error;
                }
                other => {
                    let mut d = self
                        .error(
                            "E1204",
                            sp(a),
                            "too many arguments, or a value that is not a function is applied",
                        )
                        .with_secondary(
                            span,
                            format!("this has type `{}`", self.show(sp(a), cx, &other)),
                        );
                    // `zero()` of other languages (FEAT-0306): `()` as the
                    // first argument.
                    if matches!(a.kind, ExprKind::Unit)
                        && span == sp(h)
                        && let Some(f) = self.snippet(span)
                    {
                        d = d
                            .with_help(format!("`{f}` takes no arguments: write `{f}`"))
                            .with_suggestion(Span::new(span.file, span.end, sp(a).end), "");
                    }
                    self.report(d);
                    if let Some((call, found, _)) = spread.take() {
                        self.report(self.tuple_call(cx, &call, &found));
                    }
                    return (Term::Error, Val::Error);
                }
            }
            span = span.to(sp(a));
            if let Some((_, _, left)) = &mut spread {
                *left -= 1;
                if *left == 0
                    && let Some((call, found, _)) = spread.take()
                {
                    self.report(self.tuple_call(cx, &call, &found));
                }
            }
        }
        if let Some((call, found, _)) = spread.take() {
            self.report(self.tuple_call(cx, &call, &found));
        }
        // The result may keep the linear argument (a partial application, an
        // action or a closure in a data value) without showing it in its
        // type (spec-v0.0.2.md §5.1).
        if let Some(at) = lin_arg
            && rig != Mult::Zero
            && self.may_hide_linear(cx, &ty)
        {
            if rig == Mult::Many {
                self.report_shared_holder(at, "used many times");
            } else {
                cx.holders.push(at);
            }
        }
        (t, ty)
    }

    fn infer_lam(
        &self,
        cx: &mut Cxt,
        bs: &[rast::LamBinder],
        body: &rast::Expr,
        rig: Mult,
        span: Span,
    ) -> (Term, Val) {
        // Build the expected type from annotations (or metas), then check.
        let mut pis = Vec::new();
        let mut sub = cx.clone();
        for b in bs {
            let a = match &b.ty {
                Some(t) => self.check_type(&mut sub, t),
                None => self.fresh_meta(&sub, b.span),
            };
            let av = self.eval(&sub, &a);
            let m = match b.mult {
                Some(m) => conv_mult(m),
                None if self.is_universe_valued(sub.lvl(), &av) => Mult::Zero,
                None => Mult::Many,
            };
            let x: Name = b.name.clone().unwrap_or_else(|| "_".into()).into();
            self.push(&mut sub, &x, m, &av, None, b.span, b.name.as_deref());
            pis.push((x, m, a));
        }
        let r = self.fresh_meta(&sub, span);
        let mut ty = r.clone();
        for (x, m, a) in pis.into_iter().rev() {
            ty = Term::Pi(x, m, Icit::Expl, Rc::new(a), Rc::new(ty));
        }
        let tv = self.eval(cx, &ty);
        let errors = self.error_count();
        let t = self.check(
            cx,
            &mk(ExprKind::Lam(bs.to_vec(), Box::new(body.clone())), span),
            &tv,
            rig,
        );
        // A body that could not be elaborated (`r > 0` in the `ensures` of
        // a trait method, where `>` cannot be used: E1121) tells nothing of
        // the type of the result: it is not reported again as a mismatch
        // of what the lambda is used as (E1200, BUG-0073).
        if self.error_count() > errors
            && let Term::InsertedMeta(m, _) = &r
            && !self.metas.is_solved(*m)
        {
            self.metas.sol.borrow_mut()[*m as usize] = Some(Val::Error);
        }
        (t, tv)
    }

    fn elab_let(
        &self,
        cx: &mut Cxt,
        bs: &[rast::LetBind],
        body: &rast::Expr,
        expected: Option<&Val>,
        rig: Mult,
    ) -> (Term, Val) {
        // The whole `let` is checked as a scope used `rig` times, so the
        // usage of its own binders is counted relative to one evaluation of
        // the `let` (a `let 1` under an ω argument is still fine).
        let outer_saved = self.enter_scope(cx);
        let outer_rig = rig;
        let rig = if rig == Mult::Zero {
            Mult::Zero
        } else {
            Mult::One
        };
        let mut binds = Vec::new();
        // The first linear binder that the result may hold.
        let mut lin_bind = None;
        for b in bs {
            let saved = self.enter_scope(cx);
            let inner = rig;
            // The value of `let 0` is checked like a run-time one (its usage
            // is scaled by 0 below), but it is an erased value (BUG-0033)
            // unless it is a type.
            let mode = (self.erased.get(), self.in_type.get());
            let mark = self.erased_uses.borrow().len();
            let erased_let = b.mult.map(conv_mult) == Some(Mult::Zero);
            if erased_let && mode.0.is_none() && !mode.1 {
                self.erased.set(Some(cx.lvl()));
            }
            let (vt, ty) = match &b.ty {
                Some(t) => {
                    let tt = self.check_type(cx, t);
                    let tv = self.eval(cx, &tt);
                    (self.check(cx, &b.rhs, &tv, inner), tv)
                }
                None => {
                    let (t, a) = self.infer(cx, &b.rhs, inner);
                    self.insert_implicits(cx, t, a, b.rhs.span)
                }
            };
            if erased_let && self.type_like(&ty) {
                self.erased_uses.borrow_mut().truncate(mark);
            }
            self.erased.set(mode.0);
            self.in_type.set(mode.1);
            let uses_linear = cx.uses.iter().enumerate().any(|(l, u)| {
                u.mult() != Mult::Zero
                    && cx.mults[l] == Mult::One
                    && !self.resource_free(cx, &self.ty_val(cx, l as u32))
            });
            // The value may hold a linear value it was built from.
            let holds = !cx.holders.is_empty();
            // Prefer a held value with a finalizer (for W0308).
            let held_at = {
                let fh = self.fin_held.borrow();
                cx.holders
                    .iter()
                    .find(|h| fh.contains(h))
                    .or(cx.holders.first())
                    .copied()
            };
            let rf = self.resource_free(cx, &ty);
            let m = match b.mult {
                Some(m) => conv_mult(m),
                None if self.univ_of(cx, &ty) == Univ::LType || ((uses_linear || holds) && !rf) => {
                    Mult::One
                }
                None => Mult::Many,
            };
            if m != Mult::Zero && rig != Mult::Zero {
                self.check_type_value_at_runtime(
                    cx,
                    &vt,
                    &ty,
                    runtime_types::TypeValueUse::Let(&b.name),
                    b.span,
                );
            }
            let factor = if m == Mult::Many && rf { Mult::One } else { m };
            // A linear binder holds them (its uses are tracked), and a
            // resource-free value cannot.
            if m != Mult::Many || rf {
                cx.holders.clear();
            }
            if m == Mult::One && !rf && lin_bind.is_none() {
                lin_bind = Some(b.span);
                self.note_held(cx, b.span, &ty);
            }
            let what = if self.in_v2(b.span) {
                "a `many` let binding"
            } else {
                "an ω let binding"
            };
            self.exit_scope(cx, saved, rig.times(factor), "E0303", what);
            if rig != Mult::Zero {
                self.check_ubind(cx, m, &ty, b.span, "let binding");
            }
            let val = self.eval(cx, &vt);
            let at = self.quote(cx, &ty);
            let l = self.push(cx, &b.name, m, &ty, Some(val), b.span, Some(&b.name));
            if let (Some(h), None, Mult::One, false) = (held_at, b.mult, m, uses_linear)
                && self.univ_of(cx, &ty) == Univ::Type
            {
                cx.holds.insert(l, h);
            }
            binds.push((Name::from(b.name.as_str()), m, at, vt));
        }
        let (bt, bty) = match expected {
            Some(ty) => {
                // `ty` lives in the outer context; values are closed, so it
                // can be used directly.
                (self.check(cx, body, ty, rig), ty.clone())
            }
            None => self.infer(cx, body, rig),
        };
        // The result may hold a linear binder (in a closure or an action).
        if let Some(at) = lin_bind
            && rig != Mult::Zero
            && self.may_hide_linear(cx, &bty)
        {
            cx.holders.push(at);
        }
        for _ in 0..binds.len() {
            self.pop(cx, rig != Mult::Zero);
        }
        self.exit_scope(
            cx,
            outer_saved,
            outer_rig,
            "E0303",
            "a `let` used many times",
        );
        let mut t = bt;
        for (x, m, a, v) in binds.into_iter().rev() {
            t = Term::Let(x, m, Rc::new(a), Rc::new(v), Rc::new(t));
        }
        (t, bty)
    }

    // ---- sugar ----

    fn gexpr(&self, g: Option<GName>, what: &str, span: Span) -> Option<rast::Expr> {
        self.builtin(g, what, span)
            .map(|g| mk(ExprKind::Global(g), span))
    }

    /// `if c then t else f`, checked as the match `case c of True => t;
    /// False => f` is ([`Elab::check`] of it), without copying the
    /// branches into one (BUG-0069). `ty` is not a function type with an
    /// implicit parameter (`check_mode` takes those first).
    #[allow(clippy::too_many_arguments)]
    fn check_if(
        &self,
        cx: &mut Cxt,
        c: &rast::Expr,
        t: &rast::Expr,
        f: &rast::Expr,
        ty: &Val,
        rig: Mult,
        span: Span,
    ) -> Term {
        if self.too_deep(span) {
            return Term::Error;
        }
        let Some(tr) = self.builtin(self.prog.builtins.true_, "True", span) else {
            return Term::Error;
        };
        let Some(fa) = self.builtin(self.prog.builtins.false_, "False", span) else {
            return Term::Error;
        };
        let pat = |g| {
            Cow::Owned(rast::Pat {
                kind: PatKind::Con(g, Vec::new()),
                span,
            })
        };
        let alts = [
            AltRef {
                pat: pat(tr),
                rhs: t,
            },
            AltRef {
                pat: pat(fa),
                rhs: f,
            },
        ];
        self.checking(cx, ty, rig, |this, cx| {
            this.elab_case(cx, c, &alts, ty, rig, span)
        })
    }

    /// In `IO` statements are sequenced by `primBind`, whose continuation
    /// is linear (so `do` blocks may hold linear resources); other monads
    /// use the method `>>=`.
    fn desugar_do(&self, ss: &[rast::Stmt], span: Span, io: bool) -> Option<rast::Expr> {
        let bind = if io {
            (self.prog.builtins.prim_bind, "primBind")
        } else {
            (self.prog.builtins.bind, ">>=")
        };
        let Some((s, rest)) = ss.split_first() else {
            self.report(self.error("E1002", span, "empty `do` block"));
            return None;
        };
        if rest.is_empty() {
            return match s {
                rast::Stmt::Expr(e) => Some(e.clone()),
                _ => {
                    self.report(self.error(
                        "E1002",
                        span,
                        "the last statement of a `do` block must be an expression",
                    ));
                    None
                }
            };
        }
        let rest_span = span;
        let rest_e = mk(ExprKind::Do(rest.to_vec()), rest_span);
        if let rast::Stmt::Try(_, _, q) = s {
            self.report(
                self.error(
                    "E1260",
                    *q,
                    "`?` can only be used in a `do` block of `IO` or `IO1`",
                )
                .with_note("in other monads, `<-` already returns the error early"),
            );
            return None;
        }
        Some(match s {
            // `e; rest` is `e >>= \_ => rest`, not `e >> rest`: evaluation is
            // strict, so `rest` must stay under a lambda until `e` has run.
            rast::Stmt::Expr(e) => {
                let lam = mk(
                    ExprKind::Lam(
                        vec![rast::LamBinder {
                            name: None,
                            span: e.span,
                            mult: None,
                            ty: None,
                        }],
                        Box::new(rest_e),
                    ),
                    span,
                );
                app(app(self.gexpr(bind.0, bind.1, e.span)?, e.clone()), lam)
            }
            rast::Stmt::Bind(x, xs, e) => {
                let lam = mk(
                    ExprKind::Lam(
                        vec![rast::LamBinder {
                            name: Some(x.clone()),
                            span: *xs,
                            mult: None,
                            ty: None,
                        }],
                        Box::new(rest_e),
                    ),
                    span,
                );
                app(app(self.gexpr(bind.0, bind.1, e.span)?, e.clone()), lam)
            }
            rast::Stmt::Let(bs) => mk(ExprKind::Let(bs.clone(), Box::new(rest_e)), span),
            rast::Stmt::Try(..) => return None,
        })
    }

    /// `Some(false)` for `IO b`, `Some(true)` for `IO1 b`.
    fn io_kind(&self, ty: &Val) -> Option<bool> {
        let b = &self.prog.builtins;
        match self.whnf(ty) {
            Val::Neutral(Head::Global(g), sp) if sp.len() == 1 && Some(g) == b.io => Some(false),
            Val::Neutral(Head::Global(g), sp) if sp.len() == 1 && Some(g) == b.io1 => Some(true),
            _ => None,
        }
    }

    /// The result type of `IO b` / `IO1 b`.
    fn io_result(&self, ty: &Val) -> Val {
        match self.whnf(ty) {
            Val::Neutral(_, sp) => match sp.first() {
                Some(Elim::App(a, _)) => a.clone(),
                _ => Val::Error,
            },
            _ => Val::Error,
        }
    }

    /// A `do` block of `IO b` / `IO1 b` (spec-v0.0.2.md §5.2). Each action
    /// is elaborated first: the result of an `IO` action is bound with
    /// multiplicity ω and that of an `IO1` action with 1, and the bind is
    /// chosen by the kinds of the action and of the block.
    fn elab_io_do(&self, cx: &mut Cxt, ss: &[rast::Stmt], ty: &Val, rig: Mult, span: Span) -> Term {
        let Some((s, rest)) = ss.split_first() else {
            self.report(self.error("E1002", span, "empty `do` block"));
            return Term::Error;
        };
        if rest.is_empty() {
            return match s {
                rast::Stmt::Expr(e) => self.check(cx, e, ty, rig),
                _ => {
                    self.report(self.error(
                        "E1002",
                        span,
                        "the last statement of a `do` block must be an expression",
                    ));
                    Term::Error
                }
            };
        }
        let rest_e = mk(ExprKind::Do(rest.to_vec()), span);
        match s {
            rast::Stmt::Let(bs) => self.elab_let(cx, bs, &rest_e, Some(ty), rig).0,
            rast::Stmt::Expr(e) => self.io_bind(cx, None, e, None, &rest_e, ty, rig),
            rast::Stmt::Bind(x, xs, e) => {
                self.io_bind(cx, Some((x.as_str(), *xs)), e, None, &rest_e, ty, rig)
            }
            rast::Stmt::Try(x, e, q) => {
                let x = x.as_ref().map(|(n, sp)| (n.as_str(), *sp));
                self.io_bind(cx, x, e, Some(*q), &rest_e, ty, rig)
            }
        }
    }

    /// `x <- e; rest` (or `x <- e?; rest` when `try_at` is set) in a block
    /// of type `ty`.
    #[allow(clippy::too_many_arguments)]
    fn io_bind(
        &self,
        cx: &mut Cxt,
        x: Option<(&str, Span)>,
        e: &rast::Expr,
        try_at: Option<Span>,
        rest: &rast::Expr,
        ty: &Val,
        rig: Mult,
    ) -> Term {
        let b = &self.prog.builtins;
        let block1 = self.io_kind(ty) == Some(true);
        let bty = self.io_result(ty);
        let (et, ety) = self.infer(cx, e, rig);
        let (et, ety) = self.insert_implicits(cx, et, ety, e.span);
        if matches!(self.whnf(&ety), Val::Error) {
            return Term::Error;
        }
        // `e?` on a `Result` value (not an action): `case e of ...`.
        if let Some(q) = try_at
            && self.io_kind(&ety).is_none()
            && self.is_result(&ety)
        {
            let m = if self.univ_of(cx, &ety) == Univ::LType {
                Mult::One
            } else {
                Mult::Many
            };
            let at = self.quote(cx, &ety);
            let ev = self.eval(cx, &et);
            self.push(cx, "r$try", m, &ety, Some(ev), e.span, Some("r$try"));
            let body = self.try_case(cx, x, q, rest, ty, block1, rig);
            // The action may hold the fields of a linear result.
            if m == Mult::One && rig != Mult::Zero && !self.resource_free(cx, &ety) {
                cx.holders.push(e.span);
                self.note_held(cx, e.span, &ety);
            }
            self.pop(cx, rig != Mult::Zero);
            return Term::Let("r$try".into(), m, Rc::new(at), Rc::new(et), Rc::new(body));
        }
        let stmt1 = match self.io_kind(&ety) {
            Some(k) => k,
            None => {
                // An action whose type is not known yet is an `IO` action.
                let Some(io) = b.io else {
                    return Term::Error;
                };
                let a = self.fresh_meta(cx, e.span);
                let av = self.eval(cx, &a);
                let want = Val::Neutral(Head::Global(io), vec![Elim::App(av, Icit::Expl)]);
                if !self.unify_or_err(cx, e.span, &want, &ety) {
                    return Term::Error;
                }
                false
            }
        };
        let a = self.io_result(&ety);
        let bind = match (stmt1, block1) {
            (false, false) => b.prim_bind,
            (true, false) => b.prim_bind1,
            (false, true) => b.prim_bind_to1,
            (true, true) => b.prim_bind11,
        };
        let Some(bind) = self.builtin(bind, "primBind", e.span) else {
            return Term::Error;
        };
        let xm = if stmt1 { Mult::One } else { Mult::Many };
        let (name, xspan, src): (Name, Span, Option<&str>) = match (try_at, x) {
            (Some(_), _) => ("r$try".into(), e.span, Some("r$try")),
            (None, Some((n, sp))) => (n.into(), sp, Some(n)),
            (None, None) => ("_".into(), e.span, None),
        };
        if rig != Mult::Zero {
            self.check_ubind(cx, xm, &a, xspan, "result");
        }
        self.push(cx, &name, xm, &a, None, xspan, src);
        // The continuation runs at each run of the action: the linear values
        // it creates are not shared.
        let held = std::mem::take(&mut cx.holders);
        let body = match try_at {
            Some(q) => {
                if self.is_result(&a) {
                    self.try_case(cx, x, q, rest, ty, block1, rig)
                } else {
                    self.report(
                        self.error("E1260", q, "`?` needs a value or an action of `Result`")
                            .with_note(format!("the action returns `{}`", self.show(q, cx, &a))),
                    );
                    Term::Error
                }
            }
            None => self.check(cx, rest, ty, rig),
        };
        cx.holders = held;
        self.pop(cx, rig != Mult::Zero);
        let aq = self.quote(cx, &a);
        let bq = self.quote(cx, &bty);
        let f = Term::App(
            Rc::new(Term::App(
                Rc::new(Term::Global(bind)),
                Rc::new(aq.clone()),
                Icit::Impl,
            )),
            Rc::new(bq),
            Icit::Impl,
        );
        Term::App(
            Rc::new(Term::App(Rc::new(f), Rc::new(et), Icit::Expl)),
            Rc::new(Term::Lam(name, xm, Icit::Expl, Rc::new(aq), Rc::new(body))),
            Icit::Expl,
        )
    }

    fn is_result(&self, ty: &Val) -> bool {
        matches!(self.whnf(ty), Val::Data(d, _) if Some(d) == self.prog.builtins.result)
    }

    /// `case r$try of { Err e => pure (Err e); Ok x => rest }` in the
    /// context where `r$try` is bound (spec-v0.0.2.md §6.2).
    #[allow(clippy::too_many_arguments)]
    fn try_case(
        &self,
        cx: &mut Cxt,
        x: Option<(&str, Span)>,
        q: Span,
        rest: &rast::Expr,
        ty: &Val,
        block1: bool,
        rig: Mult,
    ) -> Term {
        let b = &self.prog.builtins;
        if !self.is_result(&self.io_result(ty))
            && !matches!(
                self.whnf(&self.io_result(ty)),
                Val::Neutral(Head::Meta(_), _)
            )
        {
            self.report(
                self.error(
                    "E1260",
                    q,
                    "`?` returns an error early, but this block does not return `Result`",
                )
                .with_note(format!("the block has type `{}`", self.show(q, cx, ty))),
            );
            return Term::Error;
        }
        let (Some(err), Some(ok)) = (b.err, b.ok) else {
            self.builtin(None, "Result", q);
            return Term::Error;
        };
        let pure = if block1 { b.prim_pure1 } else { b.prim_pure };
        let Some(pure) = self.gexpr(pure, "primPure", q) else {
            return Term::Error;
        };
        let var = |n: &str| mk(ExprKind::Local(n.into()), q);
        let pat = |kind| rast::Pat { kind, span: q };
        let ok_pat = match x {
            Some((n, _)) => pat(PatKind::Var(n.into())),
            None => pat(PatKind::Wild),
        };
        let alts = vec![
            rast::Alt {
                pat: pat(PatKind::Con(err, vec![pat(PatKind::Var("e$try".into()))])),
                rhs: app(pure, app(mk(ExprKind::Global(err), q), var("e$try"))),
            },
            rast::Alt {
                pat: pat(PatKind::Con(ok, vec![ok_pat])),
                rhs: rest.clone(),
            },
        ];
        let c = mk(ExprKind::Case(Box::new(var("r$try")), alts), q);
        self.check(cx, &c, ty, rig)
    }

    /// Tuple and list values.
    fn desugar_value(&self, e: &rast::Expr) -> Option<rast::Expr> {
        let span = e.span;
        match &e.kind {
            ExprKind::Tuple(es) => {
                let mk_pair = self.gexpr(self.prog.builtins.mk_pair, "MkPair", span)?;
                let mut it = es.iter().rev();
                let mut acc = it.next()?.clone();
                for x in it {
                    acc = app(app(mk_pair.clone(), x.clone()), acc);
                }
                Some(acc)
            }
            ExprKind::List(es) => {
                let nil = self.gexpr(self.prog.builtins.nil, "Nil", span)?;
                let cons = self.gexpr(self.prog.builtins.cons, "::", span)?;
                let mut acc = nil;
                for (k, x) in es.iter().enumerate().rev() {
                    // A tail (`x :: …` after the first element), its `::`
                    // and its application to `x` are at its first element:
                    // where the elaboration of a long list runs out of
                    // stack is reported there (E1010).
                    let mut c = cons.clone();
                    if k > 0 {
                        c.span = x.span;
                    }
                    acc = app(app(c, x.clone()), acc);
                    if k > 0 {
                        acc.span = x.span;
                    }
                }
                Some(acc)
            }
            _ => None,
        }
    }

    fn desugar_pat(&self, p: &rast::Pat) -> rast::Pat {
        let span = p.span;
        if self.too_deep(span) {
            return rast::Pat {
                kind: PatKind::Wild,
                span,
            };
        }
        let con = |g: Option<GName>, what: &str, args: Vec<rast::Pat>| match self
            .builtin(g, what, span)
        {
            Some(g) => rast::Pat {
                kind: PatKind::Con(g, args),
                span,
            },
            None => rast::Pat {
                kind: PatKind::Wild,
                span,
            },
        };
        match &p.kind {
            PatKind::Unit => con(self.prog.builtins.mk_unit, "MkUnit", Vec::new()),
            PatKind::Tuple(ps) => {
                let ps: Vec<rast::Pat> = ps.iter().map(|x| self.desugar_pat(x)).collect();
                let mut it = ps.into_iter().rev();
                let mut acc = it.next().unwrap_or(rast::Pat {
                    kind: PatKind::Wild,
                    span,
                });
                for x in it {
                    acc = con(self.prog.builtins.mk_pair, "MkPair", vec![x, acc]);
                }
                acc
            }
            PatKind::List(ps) => {
                let mut acc = con(self.prog.builtins.nil, "Nil", Vec::new());
                for (k, x) in ps.iter().enumerate().rev() {
                    acc = con(
                        self.prog.builtins.cons,
                        "::",
                        vec![self.desugar_pat(x), acc],
                    );
                    // A tail (`x :: …` after the first element) is at its
                    // first element, as in list literals: where the match
                    // of a long list pattern runs out of stack is reported
                    // there (E1010).
                    if k > 0 {
                        acc.span = x.span;
                    }
                }
                acc
            }
            PatKind::Con(g, ps) => rast::Pat {
                kind: PatKind::Con(*g, ps.iter().map(|x| self.desugar_pat(x)).collect()),
                span,
            },
            _ => p.clone(),
        }
    }

    // ---- case expressions and clauses ----

    fn elab_case(
        &self,
        cx: &mut Cxt,
        s: &rast::Expr,
        alts: &[AltRef<'_>],
        ty: &Val,
        rig: Mult,
        span: Span,
    ) -> Term {
        // The resolver matches the value of `p <- e` in a `do` block,
        // bound to a fresh `bind$N`, with a `case`.
        let what = match &s.kind {
            ExprKind::Local(x) if x.starts_with("bind$") => MatchKind::DoBind,
            _ => MatchKind::Case,
        };
        let mut ci = ClauseInfo {
            what,
            used: vec![false; alts.len()],
            spans: alts.iter().map(|a| a.pat.span).collect(),
            top: Vec::new(),
            span,
            split: None,
        };
        // Matching on a variable refines it in the branches.
        if let ExprKind::Local(x) = &s.kind
            && let Some(l) = cx.lookup(x)
            && cx.bound[l as usize]
        {
            ci.top = vec![l];
            self.prune_refined(cx, ty, l);
            let rows = alts
                .iter()
                .enumerate()
                .map(|(i, a)| Row {
                    pats: vec![(l, self.desugar_pat(&a.pat))],
                    binds: Vec::new(),
                    rhs: a.rhs,
                    clause: i,
                })
                .collect();
            let goal = self.quote(cx, ty);
            let t = self.compile(cx, rows, &goal, rig, &mut ci);
            self.warn_unused(&ci);
            return t;
        }
        // Matching on a tuple of variables matches each of them, as the
        // clauses of a function of the variables do (12-cirkalang.md §9.1):
        // no pair is built, and each variable is refined in the branches
        // (termination checking sees them taken apart).
        if let Some(cols) = tuple_scrutinee(cx, s, alts.iter().map(|a| &*a.pat)) {
            // Only the variables that an alternative takes apart are
            // refined: the goal's metas may still depend on the others.
            for &(l, split) in &cols {
                if split {
                    self.prune_refined(cx, ty, l);
                }
            }
            let ls: Vec<u32> = cols.iter().map(|c| c.0).collect();
            ci.top = ls.clone();
            let rows = alts
                .iter()
                .enumerate()
                .map(|(i, a)| {
                    let pats: Vec<rast::Pat> = match &a.pat.kind {
                        PatKind::Tuple(ps) => ps.iter().map(|p| self.desugar_pat(p)).collect(),
                        _ => vec![
                            rast::Pat {
                                kind: PatKind::Wild,
                                span: a.pat.span,
                            };
                            ls.len()
                        ],
                    };
                    Row {
                        pats: ls.iter().copied().zip(pats).collect(),
                        binds: Vec::new(),
                        rhs: a.rhs,
                        clause: i,
                    }
                })
                .collect();
            let goal = self.quote(cx, ty);
            let t = self.compile(cx, rows, &goal, rig, &mut ci);
            self.warn_unused(&ci);
            return t;
        }
        let saved = self.enter_scope(cx);
        let inner = if rig == Mult::Zero {
            Mult::Zero
        } else {
            Mult::One
        };
        let (st, sty) = self.infer(cx, s, inner);
        let (st, sty) = self.insert_implicits(cx, st, sty, s.span);
        if rig != Mult::Zero {
            self.check_type_value_at_runtime(
                cx,
                &st,
                &sty,
                runtime_types::TypeValueUse::Case,
                s.span,
            );
        }
        let rf = self.resource_free(cx, &sty);
        // A scrutinee that holds a linear value is linear (its fields too).
        let m = if self.univ_of(cx, &sty) == Univ::LType || (!cx.holders.is_empty() && !rf) {
            Mult::One
        } else {
            Mult::Many
        };
        let factor = if m == Mult::Many && rf { Mult::One } else { m };
        cx.holders.clear();
        self.exit_scope(cx, saved, rig.times(factor), "E0303", "a shared scrutinee");
        let val = self.eval(cx, &st);
        let at = self.quote(cx, &sty);
        let l = self.push(cx, "scrut$", m, &sty, Some(val), s.span, None);
        ci.top = vec![l];
        let rows = alts
            .iter()
            .enumerate()
            .map(|(i, a)| Row {
                pats: vec![(l, self.desugar_pat(&a.pat))],
                binds: Vec::new(),
                rhs: a.rhs,
                clause: i,
            })
            .collect();
        let goal = self.quote(cx, ty);
        let body = self.compile(cx, rows, &goal, rig, &mut ci);
        // The result may hold the linear scrutinee's fields.
        if m == Mult::One && !rf && rig != Mult::Zero && self.may_hide_linear(cx, ty) {
            cx.holders.push(s.span);
            self.note_held(cx, s.span, &sty);
        }
        self.pop(cx, rig != Mult::Zero);
        self.warn_unused(&ci);
        Term::Let("scrut$".into(), m, Rc::new(at), Rc::new(st), Rc::new(body))
    }

    /// Makes the unsolved metas of the goal and of the types in scope
    /// independent of the variable `l`, which a match is about to refine
    /// (BUG-0022). They are applied to every variable bound when they were
    /// made, and once `l` is replaced by a pattern in the branches, pattern
    /// unification can no longer solve them (`pure (case m of …)`, or a
    /// variable of type `Ptr ?a` in scope). A meta whose solution should
    /// depend on `l` could not be solved in the branches either.
    fn prune_refined(&self, cx: &Cxt, ty: &Val, l: u32) {
        let lvl = cx.lvl();
        self.ev().prune_var(lvl, ty, l);
        for k in 0..lvl {
            self.ev().prune_var(lvl, &self.ty_val(cx, k), l);
        }
    }

    fn warn_unused(&self, ci: &ClauseInfo) {
        for (i, u) in ci.used.iter().enumerate() {
            if !u {
                self.report(
                    Diagnostic::warning(match &ci.what {
                        MatchKind::Clauses(f) => format!("unreachable clause of `{f}`"),
                        MatchKind::Case | MatchKind::DoBind => {
                            "unreachable alternative".to_string()
                        }
                    })
                    .with_code("W1231")
                    .with_label(ci.spans[i], "never matched"),
                );
            }
        }
    }

    /// Elaborates a definition given by clauses against `ty`.
    fn elab_clauses(
        &self,
        cx: &mut Cxt,
        name: &str,
        clauses: &[rast::Clause],
        ty: &Val,
        span: Span,
    ) -> Term {
        let n = clauses.first().map(|c| c.pats.len()).unwrap_or(0);
        for c in clauses {
            if c.pats.len() != n {
                self.report(self.error(
                    "E1200",
                    c.span,
                    format!("the clauses of `{name}` have different numbers of arguments"),
                ));
                return Term::Error;
            }
        }
        if n == 0 {
            let t = self.check(cx, &clauses[0].rhs, ty, Mult::One);
            for c in &clauses[1..] {
                self.report(
                    Diagnostic::warning(format!("unreachable clause of `{name}`"))
                        .with_code("W1231")
                        .with_label(c.span, "never matched"),
                );
            }
            return t;
        }
        let mut lams = Vec::new();
        let mut cols = Vec::new();
        let mut t = ty.clone();
        while cols.len() < n {
            match self.whnf(&t) {
                Val::Pi(x, m, i, a, c) => {
                    let mut bname: Name = x.clone();
                    let mut bspan = span;
                    if i == Icit::Expl {
                        let k = cols.len();
                        let p = &clauses[0].pats[k];
                        bspan = p.span;
                        // The name of the first clause that names it.
                        let named = clauses.iter().find_map(|c| match &c.pats[k].kind {
                            PatKind::Var(v) => Some(v.as_str()),
                            _ => None,
                        });
                        bname = match named {
                            Some(v) => v.into(),
                            None if x.as_ref() == "_" => format!("x{k}").into(),
                            None => x.clone(),
                        };
                        self.check_ubind(cx, m, &a, bspan, "parameter");
                    }
                    let l = self.push(cx, &bname, m, &a, None, bspan, None);
                    if i == Icit::Expl {
                        cols.push(l);
                    }
                    lams.push((bname, m, i, self.ev().quote(l, &a)));
                    t = self.ev().inst(&c, Val::var(l));
                }
                Val::Error => return Term::Error,
                other => {
                    self.report(
                        self.error(
                            "E1204",
                            clauses[0].span,
                            format!(
                                "`{name}` is defined with {n} arguments, but its type has only {}",
                                cols.len()
                            ),
                        )
                        .with_note(format!(
                            "the remaining type is `{}`",
                            self.show(clauses[0].span, cx, &other)
                        )),
                    );
                    for _ in 0..lams.len() {
                        self.pop(cx, false);
                    }
                    return Term::Error;
                }
            }
        }
        let goal = self.quote(cx, &t);
        let rows = clauses
            .iter()
            .enumerate()
            .map(|(i, c)| Row {
                pats: cols
                    .iter()
                    .copied()
                    .zip(c.pats.iter().map(|p| self.desugar_pat(p)))
                    .collect(),
                binds: Vec::new(),
                rhs: &c.rhs,
                clause: i,
            })
            .collect();
        let mut ci = ClauseInfo {
            what: MatchKind::Clauses(name.to_string()),
            used: vec![false; clauses.len()],
            spans: clauses.iter().map(|c| c.span).collect(),
            top: cols,
            span,
            split: None,
        };
        let mut body = self.compile(cx, rows, &goal, Mult::One, &mut ci);
        // The body runs at each call: what it holds is not shared.
        if lams.iter().any(|(_, m, _, _)| *m != Mult::Zero) {
            cx.holders.clear();
        }
        for _ in 0..lams.len() {
            self.pop(cx, true);
        }
        self.warn_unused(&ci);
        for (x, m, i, a) in lams.into_iter().rev() {
            body = Term::Lam(x, m, i, Rc::new(a), Rc::new(body));
        }
        body
    }

    fn example(&self, cx: &Cxt, ci: &ClauseInfo) -> String {
        /// The shape learnt for `l`, in parentheses unless `bare`. With
        /// `infix` (the components of a tuple), an operator constructor
        /// is written between its fields (`_ :: _`).
        fn show(cx: &Cxt, l: u32, bare: bool, infix: bool) -> String {
            match cx.shapes.get(&l) {
                Some(Shape::Con(c, fs)) if fs.is_empty() => c.clone(),
                Some(Shape::Con(c, fs)) => {
                    let op = !c.starts_with(|ch: char| ch.is_alphanumeric() || ch == '_');
                    let s = match fs.as_slice() {
                        [a, b] if infix && op => format!(
                            "{} {c} {}",
                            show(cx, *a, false, infix),
                            show(cx, *b, false, infix)
                        ),
                        _ => {
                            let a: Vec<String> =
                                fs.iter().map(|f| show(cx, *f, false, infix)).collect();
                            format!("{c} {}", a.join(" "))
                        }
                    };
                    if bare { s } else { format!("({s})") }
                }
                Some(Shape::Lit(s)) => s.clone(),
                None => "_".into(),
            }
        }
        if let MatchKind::Clauses(f) = &ci.what {
            let a: Vec<String> = ci.top.iter().map(|l| show(cx, *l, false, false)).collect();
            format!("{} {}", f.rsplit('.').next().unwrap_or(f), a.join(" "))
        } else if ci.top.len() > 1 {
            // A match on a tuple of variables: the missing tuple.
            let a: Vec<String> = ci.top.iter().map(|l| show(cx, *l, true, true)).collect();
            format!("({})", a.join(", "))
        } else {
            let a: Vec<String> = ci.top.iter().map(|l| show(cx, *l, false, false)).collect();
            a.join(" ")
        }
    }

    /// The help of E1230 for the match `ci`, whose case `ex` is missing,
    /// worded for its kind and syntax (FEAT-0306): `partial` is offered
    /// where it would make the case panic (as `compile` does).
    fn missing_case_help(&self, ci: &ClauseInfo, ex: &str, rig: Mult) -> String {
        let v2 = self.in_v2(ci.span);
        let partial = self.in_body.get()
            && rig != Mult::Zero
            && self.erased.get().is_none()
            && !self.in_type.get();
        let or_partial = if !partial {
            String::new()
        } else if v2 {
            let current = self.current.borrow();
            let f = current.rsplit('.').next().unwrap_or(&current);
            format!(", or declare the function `partial`: `partial fn {f}(…)`")
        } else {
            ", or declare the function `partial`".to_string()
        };
        let end = if v2 { ";" } else { "" };
        match &ci.what {
            MatchKind::Clauses(_) => "add a clause for the missing case (use `panic` for \
                                      impossible cases), or declare the function `partial`"
                .to_string(),
            MatchKind::Case => format!(
                "add an alternative for it, `{ex} => …{end}` (use `panic` if it cannot \
                 happen){or_partial}"
            ),
            MatchKind::DoBind => format!(
                "add an alternative for it after the expression, `| {ex} => …` (use `panic` if \
                 it cannot happen){or_partial}"
            ),
        }
    }

    fn compile(
        &self,
        cx: &mut Cxt,
        mut rows: Vec<Row<'_>>,
        goal: &Term,
        rig: Mult,
        ci: &mut ClauseInfo,
    ) -> Term {
        // A nested pattern is matched by splitting once per level of it.
        let at = rows
            .first()
            .and_then(|r| r.pats.first())
            .map(|(_, p)| p.span)
            .or(ci.split)
            .unwrap_or(ci.span);
        if self.too_deep(at) {
            return Term::Error;
        }
        if rows.is_empty() {
            // An empty match on a value whose type has no possible
            // constructor (e.g. `case h of {}` on an empty data type).
            for &x in &ci.top.clone() {
                if cx.bound[x as usize] && !cx.shapes.contains_key(&x) && self.absurd(cx, x) {
                    self.use_var(cx, x, rig, ci.span);
                    return Term::Case(Rc::new(Case {
                        scrut: Term::Var(cx.ix(x)),
                        ret: goal.clone(),
                        alts: Vec::new(),
                        default: None,
                    }));
                }
            }
            let ex = self.example(cx, ci);
            // A `partial` function (spec-v0.0.4.md §1.1): its clauses and
            // matches panic on the missing cases (12-cirkalang.md §9.1).
            // Not in a type or an erased value (`let 0`): it is never
            // computed, so the `panic` would not stop the program and would
            // prove anything (E0507).
            if self.partial.get()
                && rig != Mult::Zero
                && self.erased.get().is_none()
                && !self.in_type.get()
                && let Some(p) = self.panic_prim()
            {
                let msg = format!("{}: missing case `{ex}`", self.current.borrow());
                return Term::App(
                    Rc::new(Term::App(
                        Rc::new(Term::Global(p)),
                        Rc::new(goal.clone()),
                        Icit::Impl,
                    )),
                    Rc::new(Term::Lit(Lit::Str(msg.into()))),
                    Icit::Expl,
                );
            }
            let help = self.missing_case_help(ci, &ex, rig);
            self.report(
                self.error("E1230", ci.span, "patterns are not exhaustive")
                    .with_note(format!("missing case: `{ex}`"))
                    .with_help(help),
            );
            return Term::Error;
        }
        // Strip variables and wildcards of the first row.
        {
            let r0 = &mut rows[0];
            let mut i = 0;
            while i < r0.pats.len() {
                match &r0.pats[i].1.kind {
                    PatKind::Var(v) => {
                        r0.binds.push((v.clone(), r0.pats[i].0));
                        r0.pats.remove(i);
                    }
                    PatKind::Wild => {
                        r0.pats.remove(i);
                    }
                    _ => i += 1,
                }
            }
        }
        let Some((x, p)) = rows[0].pats.first().cloned() else {
            let r0 = rows.swap_remove(0);
            ci.used[r0.clause] = true;
            let n = cx.scope.len();
            for (v, l) in &r0.binds {
                cx.scope.push((v.clone(), *l));
            }
            let g = self.eval(cx, goal);
            let t = self.check(cx, r0.rhs, &g, rig);
            cx.scope.truncate(n);
            return t;
        };
        let mut xty = self.whnf(&self.ty_val(cx, x));
        if matches!(xty, Val::Neutral(Head::Meta(_), _))
            && (self.solve_pending(false)
                || self.default_refinement_of(&xty)
                || self.default_literals())
        {
            self.solve_pending(false);
            xty = self.whnf(&self.ty_val(cx, x));
        }
        // Nat literal patterns become constructor patterns (those of `x`
        // only: another column may be an `Int`, `f 0 0`).
        if let Val::Data(d, _) = &xty
            && Some(*d) == self.prog.builtins.nat
        {
            for r in &mut rows {
                for (_, q) in r.pats.iter_mut().filter(|(l, _)| *l == x) {
                    nat_pat(&self.prog.builtins, q);
                }
            }
        }
        let p = rows[0]
            .pats
            .iter()
            .find(|(l, _)| *l == x)
            .map(|q| q.1.clone())
            .unwrap_or(p);
        // Still unknown (`\b => if b then ..` checked before its argument):
        // the constructor decides the data type.
        if let (Val::Neutral(Head::Meta(_), _), PatKind::Con(c, _)) = (&xty, &p.kind)
            && let Global::Con { data, .. } = self.prog.get(*c)
            && let Some(dty) = self.prog.type_of(*data)
        {
            let mut v = self.ev().eval(&Vec::new(), dty);
            let mut dv = Val::Neutral(Head::Global(*data), Vec::new());
            while let Val::Pi(_, _, i, _, clo) = self.whnf(&v) {
                let m = self.fresh_meta(cx, p.span);
                let mv = self.eval(cx, &m);
                dv = self.ev().apply(dv, mv.clone(), i);
                v = self.ev().inst(&clo, mv);
            }
            if self.ev().unify(cx.lvl(), &xty, &dv).is_ok() {
                xty = self.whnf(&self.ty_val(cx, x));
            }
        }
        // The branches are compiled with `p` as the pattern split; each
        // call leaves `ci.split` as it found it.
        let outer = ci.split.replace(p.span);
        let t = match &p.kind {
            PatKind::Con(..) => self.split_con(cx, rows, x, &xty, goal, rig, ci, p.span),
            PatKind::Lit(..) => self.split_lit(cx, rows, x, &xty, goal, rig, ci),
            _ => unreachable!("stripped above"),
        };
        ci.split = outer;
        t
    }

    /// Every constructor of the type of `x` is impossible.
    fn absurd(&self, cx: &Cxt, x: u32) -> bool {
        let Val::Data(d, args) = self.whnf(&self.ty_val(cx, x)) else {
            return false;
        };
        let Global::Data { cons, nparams, .. } = self.prog.get(d).clone() else {
            return false;
        };
        let params: Vec<Val> = args.iter().take(nparams).map(|a| a.0.clone()).collect();
        let indices: Vec<Val> = args.iter().skip(nparams).map(|a| a.0.clone()).collect();
        for c in cons {
            let mut bcx = cx.clone();
            let Some(cty) = self.prog.type_of(c) else {
                return false;
            };
            let mut ct = self.ev().eval(&Vec::new(), cty);
            for p in &params {
                if let Val::Pi(_, _, _, _, clo) = self.whnf(&ct) {
                    ct = self.ev().inst(&clo, p.clone());
                }
            }
            while let Val::Pi(fx, fm, _, fa, clo) = self.whnf(&ct) {
                let l = self.push(&mut bcx, &fx, fm, &fa, None, Span::DUMMY, None);
                ct = self.ev().inst(&clo, Val::var(l));
            }
            let Val::Data(_, rargs) = self.whnf(&ct) else {
                return false;
            };
            let pairs: Vec<(Term, Term)> = rargs
                .iter()
                .skip(nparams)
                .zip(&indices)
                .map(|(a, b)| (self.quote(&bcx, &a.0), self.quote(&bcx, b)))
                .collect();
            if !matches!(
                self.match_unify(&mut bcx, pairs, &mut Vec::new(), Span::DUMMY),
                Unif::Absurd
            ) {
                return false;
            }
        }
        true
    }

    /// Weakens `goal` (in the context of `base` variables) to `cx`.
    fn weaken_goal(&self, cx: &Cxt, base: usize, goal: &Term) -> Term {
        let env: Env = cx.env[..base].to_vec();
        let v = self.ev().eval(&env, goal);
        self.quote(cx, &v)
    }

    #[allow(clippy::too_many_arguments)]
    fn split_con(
        &self,
        cx: &mut Cxt,
        rows: Vec<Row<'_>>,
        x: u32,
        xty: &Val,
        goal: &Term,
        rig: Mult,
        ci: &mut ClauseInfo,
        pspan: Span,
    ) -> Term {
        let Val::Data(d, args) = xty else {
            if !matches!(xty, Val::Error) {
                self.report(
                    self.error(
                        "E1200",
                        pspan,
                        "constructor pattern for a value that is not of a data type",
                    )
                    .with_note(format!(
                        "the value has type `{}`",
                        self.show(pspan, cx, xty)
                    )),
                );
            }
            return Term::Error;
        };
        let Global::Data { cons, nparams, .. } = self.prog.get(*d).clone() else {
            return Term::Error;
        };
        let params: Vec<Val> = args.iter().take(nparams).map(|a| a.0.clone()).collect();
        let indices: Vec<Val> = args.iter().skip(nparams).map(|a| a.0.clone()).collect();
        // Constructor patterns of other types.
        for r in &rows {
            if let Some((_, q)) = r.pats.iter().find(|(l, _)| *l == x)
                && let PatKind::Con(c, _) = &q.kind
                && !cons.contains(c)
            {
                self.report(self.error(
                    "E1200",
                    q.span,
                    format!(
                        "`{}` is not a constructor of `{}`",
                        self.prog.short_name(*c),
                        self.prog.short_name(*d)
                    ),
                ));
                return Term::Error;
            }
        }
        let xm = cx.mults[x as usize];
        let base = cx.lvl() as usize;
        let before = cx.uses.clone();
        // The constructor form that the indices of another column gave `x`
        // (`match (xs, n)` with `xs : Vect n a` refines `n` to `Z` and to
        // `S m` in the branches).
        let known = cx
            .refined
            .contains(&x)
            .then(|| self.whnf(&self.eval(cx, &self.quote(cx, &cx.env[x as usize]))))
            .filter(|v| matches!(v, Val::Con(..)));
        let mut alts = Vec::new();
        let mut results = Vec::new();
        let mut erased_unused = false;
        for &c in &cons {
            let Global::Con {
                ty: cty,
                field_icits,
                field_shared,
                ..
            } = self.prog.get(c).clone()
            else {
                continue;
            };
            let mut bcx = cx.clone();
            bcx.uses = before.clone();
            let mut ct = self.ev().eval(&Vec::new(), &cty);
            for p in &params {
                match self.whnf(&ct) {
                    Val::Pi(_, _, _, _, clo) => ct = self.ev().inst(&clo, p.clone()),
                    _ => break,
                }
            }
            // Field names from the first row that matches this constructor.
            let pat_names: Vec<Option<String>> = rows
                .iter()
                .find_map(
                    |r| match r.pats.iter().find(|(l, _)| *l == x).map(|q| &q.1.kind) {
                        Some(PatKind::Con(c2, ps)) if *c2 == c => Some(
                            ps.iter()
                                .map(|q| match &q.kind {
                                    PatKind::Var(v) => Some(v.clone()),
                                    _ => None,
                                })
                                .collect(),
                        ),
                        _ => None,
                    },
                )
                .unwrap_or_default();
            let mut fields = Vec::new();
            let mut field_lvls = Vec::new();
            let mut expl_lvls = Vec::new();
            for (k, fi) in field_icits.iter().enumerate() {
                let Val::Pi(fx, fm, _, fa, clo) = self.whnf(&ct) else {
                    break;
                };
                let m = match (xm, fm) {
                    (Mult::Zero, _) | (_, Mult::Zero) => Mult::Zero,
                    // A field declared `ω` is unrestricted (§5.6).
                    (Mult::One, _) if field_shared.get(k).copied().unwrap_or(false) => Mult::Many,
                    (Mult::One, _) => Mult::One,
                    (Mult::Many, _) => Mult::Many,
                };
                let name: Name = if *fi == Icit::Expl {
                    match pat_names.get(expl_lvls.len()).cloned().flatten() {
                        Some(v) => v.into(),
                        None if fx.as_ref() == "_" => format!(
                            "{}{k}",
                            self.prog
                                .short_name(c)
                                .to_lowercase()
                                .chars()
                                .next()
                                .unwrap_or('f')
                        )
                        .into(),
                        None => fx.clone(),
                    }
                } else {
                    fx.clone()
                };
                let l = self.push(&mut bcx, &name, m, &fa, None, pspan, None);
                fields.push((name, m, self.ev().quote(l, &fa)));
                field_lvls.push(l);
                if *fi == Icit::Expl {
                    expl_lvls.push(l);
                }
                ct = self.ev().inst(&clo, Val::var(l));
            }
            // Index unification.
            let mut refined = Vec::new();
            match self.whnf(&ct) {
                Val::Data(_, rargs) => {
                    let pairs: Vec<(Term, Term)> = rargs
                        .iter()
                        .skip(nparams)
                        .zip(&indices)
                        .map(|(a, b)| (self.quote(&bcx, &a.0), self.quote(&bcx, b)))
                        .collect();
                    match self.match_unify(&mut bcx, pairs, &mut refined, pspan) {
                        Unif::Ok => {}
                        Unif::Absurd => continue,
                        Unif::Stuck(msg) => {
                            self.report(
                                self.error(
                                    "E1232",
                                    pspan,
                                    format!(
                                        "cannot unify the indices of `{}` in this match",
                                        self.prog.short_name(c)
                                    ),
                                )
                                .with_note(msg)
                                .with_help("make the index a variable or a constructor form"),
                            );
                            continue;
                        }
                    }
                }
                _ => continue,
            }
            // x := C params fields.
            let mut con_t = Term::Global(c);
            for p in &params {
                con_t = Term::App(Rc::new(con_t), Rc::new(self.quote(&bcx, p)), Icit::Impl);
            }
            for (l, fi) in field_lvls.iter().zip(&field_icits) {
                con_t = Term::App(Rc::new(con_t), Rc::new(Term::Var(bcx.ix(*l))), *fi);
            }
            // A known `x` is not split as if nothing were known: the other
            // constructors are impossible (no alternative is needed), and
            // the fields of its own are its arguments (refined to them).
            if let Some(v) = &known {
                let kt = self.quote(&bcx, v);
                let (saved, n) = (bcx.clone(), refined.len());
                match self.match_unify(&mut bcx, vec![(con_t.clone(), kt)], &mut refined, pspan) {
                    Unif::Ok => {}
                    Unif::Absurd => continue,
                    // Parameters not known to be equal: split as if unknown.
                    Unif::Stuck(_) => {
                        bcx = saved;
                        refined.truncate(n);
                    }
                }
            }
            let blvl = bcx.lvl();
            let refine: Vec<(u32, Term)> = refined
                .iter()
                .map(|l| (blvl - 1 - l, self.ev().quote(blvl, &bcx.env[*l as usize])))
                .collect();
            let con_v = self.eval(&bcx, &con_t);
            bcx.env[x as usize] = con_v;
            bcx.bound[x as usize] = false;
            bcx.shapes.insert(
                x,
                Shape::Con(self.prog.short_name(c).to_string(), expl_lvls.clone()),
            );
            // Specialize the rows.
            let mut brows = Vec::new();
            let mut bad = false;
            for r in &rows {
                let mut r = r.clone();
                match r.pats.iter().position(|(l, _)| *l == x) {
                    None => brows.push(r),
                    Some(i) => {
                        let (_, q) = r.pats.remove(i);
                        match q.kind {
                            PatKind::Con(c2, ps) if c2 == c => {
                                if ps.len() != expl_lvls.len() {
                                    self.report(self.error(
                                        "E1200",
                                        q.span,
                                        format!(
                                            "constructor `{}` expects {} arguments, but the pattern has {}",
                                            self.prog.short_name(c),
                                            expl_lvls.len(),
                                            ps.len()
                                        ),
                                    ));
                                    bad = true;
                                    continue;
                                }
                                let mut new: Vec<(u32, rast::Pat)> =
                                    expl_lvls.iter().copied().zip(ps).collect();
                                new.extend(r.pats);
                                r.pats = new;
                                brows.push(r);
                            }
                            PatKind::Con(..) => {}
                            PatKind::Var(v) => {
                                r.binds.push((v, x));
                                brows.push(r);
                            }
                            PatKind::Wild => brows.push(r),
                            _ => {
                                self.report(self.error(
                                    "E1200",
                                    q.span,
                                    "this pattern does not match a value of a data type",
                                ));
                                bad = true;
                            }
                        }
                    }
                }
            }
            if bad {
                return Term::Error;
            }
            let bgoal = self.weaken_goal(&bcx, base, goal);
            let xb = bcx.uses[x as usize].mult();
            let body = self.compile(&mut bcx, brows, &bgoal, rig, ci);
            let x_used = bcx.uses[x as usize].mult() != xb;
            let lin = xm == Mult::One && !self.resource_free(cx, &self.ty_val(cx, x));
            for _ in 0..field_lvls.len() {
                let fl = bcx.lvl() - 1;
                let u = self.pop(&mut bcx, !(lin && x_used));
                if lin && x_used && u.mult() != Mult::Zero {
                    let at = u.spans.first().copied().unwrap_or(pspan);
                    self.report(
                        self.error(
                            "E0303",
                            at,
                            format!(
                                "field `{}` is used although the matched value `{}` is also used",
                                fields[(fl as usize) - base].0,
                                cx.names[x as usize]
                            ),
                        )
                        .with_note(
                            "a linear value is consumed either by the match or by its other uses",
                        ),
                    );
                }
            }
            if !x_used {
                if xm == Mult::Zero {
                    // Reported once, after the loop (BUG-0124).
                    erased_unused = true;
                } else {
                    self.use_var(&mut bcx, x, rig, pspan);
                }
            }
            results.push(bcx.uses.clone());
            alts.push(Alt::Con {
                con: c,
                fields,
                refine,
                body,
            });
        }
        if xm == Mult::Zero && rig != Mult::Zero && alts.len() <= 1 && erased_unused {
            // `use_var` on an erased variable only reports (it records no
            // use), so this is what the branches did before BUG-0124.
            self.use_var(cx, x, rig, pspan);
        }
        if xm == Mult::Zero && rig != Mult::Zero && alts.len() > 1 {
            self.report(
                self.error(
                    "E0304",
                    pspan,
                    format!(
                        "cannot match on the erased variable `{}`",
                        cx.names[x as usize]
                    ),
                )
                .with_note(self.erased_note(pspan))
                .with_help(self.erased_var_help(cx, x, pspan)),
            );
        }
        self.join(cx, results, pspan);
        Term::Case(Rc::new(Case {
            scrut: Term::Var(cx.ix(x)),
            ret: goal.clone(),
            alts,
            default: None,
        }))
    }

    #[allow(clippy::too_many_arguments)]
    fn split_lit(
        &self,
        cx: &mut Cxt,
        rows: Vec<Row<'_>>,
        x: u32,
        xty: &Val,
        goal: &Term,
        rig: Mult,
        ci: &mut ClauseInfo,
    ) -> Term {
        let b = &self.prog.builtins;
        let mut lits: Vec<Lit> = Vec::new();
        let conv = |q: &rast::Pat| -> Option<Lit> {
            let PatKind::Lit(l, neg) = &q.kind else {
                return None;
            };
            let r = match l {
                SLit::Int(n) if self.is_prim_type(xty, b.int) => {
                    let v = if *neg { -(*n as i128) } else { *n as i128 };
                    (v >= i64::MIN as i128 && v <= i64::MAX as i128).then_some(Lit::Int(v as i64))
                }
                SLit::Int(n) if self.is_prim_type(xty, b.uint) && !neg => {
                    (*n <= u64::MAX as u128).then_some(Lit::UInt(*n as u64))
                }
                SLit::Int(n) if self.is_prim_type(xty, b.float) => {
                    Some(Lit::Float(if *neg { -(*n as f64) } else { *n as f64 }))
                }
                SLit::Float(f) if self.is_prim_type(xty, b.float) => {
                    Some(Lit::Float(if *neg { -f } else { *f }))
                }
                SLit::Char(c) if self.is_prim_type(xty, b.char_) => Some(Lit::Char(*c)),
                SLit::Str(s) if self.is_prim_type(xty, b.string) => {
                    Some(Lit::Str(s.as_str().into()))
                }
                _ => None,
            };
            if r.is_none() {
                self.report(
                    self.error(
                        "E1200",
                        q.span,
                        "literal pattern does not match the type of the value",
                    )
                    .with_note(format!(
                        "the value has type `{}`",
                        self.show(q.span, cx, xty)
                    )),
                );
            }
            r
        };
        let mut rows2 = Vec::new();
        for r in &rows {
            let mut r = r.clone();
            let mut keep = true;
            for (l, q) in &mut r.pats {
                if *l == x && matches!(q.kind, PatKind::Lit(..)) {
                    match conv(q) {
                        Some(lit) => {
                            if !lits.contains(&lit) {
                                lits.push(lit.clone());
                            }
                            q.kind = PatKind::Lit(SLit::Str(format!("{lit}")), false);
                        }
                        None => keep = false,
                    }
                }
            }
            if !keep {
                return Term::Error;
            }
            rows2.push(r);
        }
        // `x` refined to a literal by another column's indices: only the
        // alternatives that agree with it are possible, and nothing is left
        // to test.
        if cx.refined.contains(&x)
            && let Val::Lit(k) = self.whnf(&self.eval(cx, &self.quote(cx, &cx.env[x as usize])))
        {
            let k = format!("{k}");
            let mut brows = Vec::new();
            for mut r in rows2 {
                match r.pats.iter().position(|(l, _)| *l == x) {
                    None => brows.push(r),
                    Some(i) => {
                        let (_, q) = r.pats.remove(i);
                        match q.kind {
                            PatKind::Lit(SLit::Str(s), _) if s != k => {}
                            PatKind::Var(v) => {
                                r.binds.push((v, x));
                                brows.push(r);
                            }
                            _ => brows.push(r),
                        }
                    }
                }
            }
            cx.shapes.insert(x, Shape::Lit(k));
            return self.compile(cx, brows, goal, rig, ci);
        }
        let key = |q: &rast::Pat| match &q.kind {
            PatKind::Lit(SLit::Str(s), _) => Some(s.clone()),
            _ => None,
        };
        let base = cx.lvl() as usize;
        let before = cx.uses.clone();
        let mut results = Vec::new();
        let mut alts = Vec::new();
        let branch = |bcx: &mut Cxt, want: Option<&Lit>, ci: &mut ClauseInfo| -> Term {
            let mut brows = Vec::new();
            for r in &rows2 {
                let mut r = r.clone();
                match r.pats.iter().position(|(l, _)| *l == x) {
                    None => brows.push(r),
                    Some(i) => {
                        let k = key(&r.pats[i].1);
                        match (k, want) {
                            (Some(k), Some(w)) if k == format!("{w}") => {
                                r.pats.remove(i);
                                brows.push(r);
                            }
                            (Some(_), _) => {}
                            (None, _) => {
                                let (_, q) = r.pats.remove(i);
                                if let PatKind::Var(v) = q.kind {
                                    r.binds.push((v, x));
                                }
                                brows.push(r);
                            }
                        }
                    }
                }
            }
            let bgoal = self.weaken_goal(bcx, base, goal);
            let xb = bcx.uses[x as usize].mult();
            let body = self.compile(bcx, brows, &bgoal, rig, ci);
            if bcx.uses[x as usize].mult() == xb {
                self.use_var(bcx, x, rig, ci.span);
            }
            body
        };
        for lit in &lits {
            let mut bcx = cx.clone();
            bcx.uses = before.clone();
            bcx.env[x as usize] = Val::Lit(lit.clone());
            bcx.bound[x as usize] = false;
            bcx.shapes.insert(x, Shape::Lit(format!("{lit}")));
            let body = branch(&mut bcx, Some(lit), ci);
            results.push(bcx.uses.clone());
            alts.push(Alt::Lit {
                lit: lit.clone(),
                body,
            });
        }
        let mut bcx = cx.clone();
        bcx.uses = before.clone();
        let default = branch(&mut bcx, None, ci);
        results.push(bcx.uses.clone());
        self.join(cx, results, ci.span);
        Term::Case(Rc::new(Case {
            scrut: Term::Var(cx.ix(x)),
            ret: goal.clone(),
            alts,
            default: Some(default),
        }))
    }

    /// Unifies constructor indices for dependent pattern matching,
    /// refining variables of the context. Why it is stuck is told for a
    /// diagnostic at `at`.
    fn match_unify(
        &self,
        cx: &mut Cxt,
        pairs: Vec<(Term, Term)>,
        refined: &mut Vec<u32>,
        at: Span,
    ) -> Unif {
        let mut todo: std::collections::VecDeque<(Term, Term)> = pairs.into();
        while let Some((a, b)) = todo.pop_front() {
            let va = self.whnf(&self.eval(cx, &a));
            let vb = self.whnf(&self.eval(cx, &b));
            let as_var = |v: &Val| match v {
                Val::Neutral(Head::Var(l), sp) if sp.is_empty() => Some(*l),
                _ => None,
            };
            let (la, lb) = (as_var(&va), as_var(&vb));
            let target = match (la, lb) {
                (Some(x), Some(y)) if x == y => continue,
                (Some(x), Some(y)) => Some((x.max(y), if x > y { vb.clone() } else { va.clone() })),
                (Some(x), None) => Some((x, vb.clone())),
                (None, Some(y)) => Some((y, va.clone())),
                (None, None) => None,
            };
            if let Some((l, v)) = target {
                let t = self.quote(cx, &v);
                if term_mentions(&t, cx.ix(l)) {
                    return Unif::Stuck(format!(
                        "`{}` occurs in `{}`",
                        cx.names[l as usize],
                        print_term(&self.prog, &mut cx.names.clone(), &t, self.notation(at))
                    ));
                }
                cx.env[l as usize] = v;
                cx.bound[l as usize] = false;
                cx.refined.insert(l);
                refined.push(l);
                continue;
            }
            match (&va, &vb) {
                (Val::Con(c1, a1), Val::Con(c2, a2)) => {
                    if c1 != c2 {
                        return Unif::Absurd;
                    }
                    for (x, y) in a1.iter().zip(a2) {
                        todo.push_back((self.quote(cx, x), self.quote(cx, y)));
                    }
                }
                (Val::Lit(x), Val::Lit(y)) => {
                    if x != y {
                        return Unif::Absurd;
                    }
                }
                (Val::Con(..), Val::Lit(_)) | (Val::Lit(_), Val::Con(..)) => return Unif::Absurd,
                _ => {
                    if self.ev().unify(cx.lvl(), &va, &vb).is_err() {
                        return Unif::Stuck(format!(
                            "`{}` and `{}` are not definitionally equal",
                            self.show(at, cx, &va),
                            self.show(at, cx, &vb)
                        ));
                    }
                }
            }
        }
        Unif::Ok
    }

    // ---- metas ----

    /// Replaces solved metas; reports unsolved ones (E1210).
    fn zonk(&self, lvl: u32, t: &Term) -> Term {
        let z = |l: u32, t: &Rc<Term>| Rc::new(self.zonk(l, t));
        match t {
            Term::Meta(m) | Term::InsertedMeta(m, _) => match self.metas.get(*m) {
                Some(mut v) => {
                    if let Term::InsertedMeta(_, mask) = t {
                        let args = mask
                            .iter()
                            .enumerate()
                            .filter(|&(_, b)| *b)
                            .map(|(l, _)| (Val::var(l as u32), Icit::Expl))
                            .collect();
                        v = self.ev().apply_all(v, args);
                    }
                    let q = self.ev().quote(lvl, &v);
                    self.zonk(lvl, &q)
                }
                None => {
                    let o = self.metas.origin(*m) as usize;
                    let reported = &mut self.meta_reported.borrow_mut()[o];
                    if !*reported {
                        *reported = true;
                        let span = self.meta_spans.borrow()[o];
                        self.report(
                            self.error("E1210", span, "cannot infer this implicit argument or `_`")
                                .with_help("add a type annotation"),
                        );
                    }
                    Term::Error
                }
            },
            Term::Pi(x, m, i, a, b) => Term::Pi(x.clone(), *m, *i, z(lvl, a), z(lvl + 1, b)),
            Term::Lam(x, m, i, a, b) => Term::Lam(x.clone(), *m, *i, z(lvl, a), z(lvl + 1, b)),
            Term::App(f, a, i) => {
                // A decided coercion (`coerce.rs`).
                if let Some(t) = self.zonk_coercion(lvl, t) {
                    return t;
                }
                // A solved meta applied to arguments: beta-reduce.
                let mut h: &Term = f;
                while let Term::App(g, _, _) = h {
                    h = g;
                }
                if let Term::Meta(m) | Term::InsertedMeta(m, _) = h
                    && self.metas.get(*m).is_some()
                {
                    let env: Env = (0..lvl).map(Val::var).collect();
                    let v = self.ev().eval(&env, t);
                    let q = self.ev().quote(lvl, &v);
                    return self.zonk(lvl, &q);
                }
                Term::App(z(lvl, f), z(lvl, a), *i)
            }
            Term::Let(x, m, a, v, b) => {
                Term::Let(x.clone(), *m, z(lvl, a), z(lvl, v), z(lvl + 1, b))
            }
            Term::Case(c) => Term::Case(Rc::new(Case {
                scrut: self.zonk(lvl, &c.scrut),
                ret: self.zonk(lvl, &c.ret),
                alts: c
                    .alts
                    .iter()
                    .map(|a| match a {
                        Alt::Con {
                            con,
                            fields,
                            refine,
                            body,
                        } => {
                            let n = fields.len() as u32;
                            Alt::Con {
                                con: *con,
                                fields: fields
                                    .iter()
                                    .enumerate()
                                    .map(|(k, (x, m, t))| {
                                        (x.clone(), *m, self.zonk(lvl + k as u32, t))
                                    })
                                    .collect(),
                                refine: refine
                                    .iter()
                                    .map(|(i, t)| (*i, self.zonk(lvl + n, t)))
                                    .collect(),
                                body: self.zonk(lvl + n, body),
                            }
                        }
                        Alt::Lit { lit, body } => Alt::Lit {
                            lit: lit.clone(),
                            body: self.zonk(lvl, body),
                        },
                    })
                    .collect(),
                default: c.default.as_ref().map(|d| self.zonk(lvl, d)),
            })),
            _ => t.clone(),
        }
    }

    // ---- top level ----

    pub fn run(&mut self) {
        let rp = self.rp;
        let items: Vec<&rast::Item> = rp.modules.iter().flat_map(|m| m.items.iter()).collect();
        let is_type_prim =
            |g: GName| Prim::from_name(&rp.info(g).name).is_some_and(|p| p.is_type());
        // A primitive type whose signature uses a data type (`Cap :
        // Capability -> Type`) comes after the data type signatures.
        let uses_data = |t: &rast::Expr| {
            let mut found = false;
            rast::globals_in_expr(t, &mut |g| found |= rp.info(g).kind == rast::GKind::Data);
            found
        };
        // 1. Primitive types and data type signatures.
        for it in &items {
            if let rast::Item::Prim(g, t) = it
                && is_type_prim(*g)
                && !uses_data(t)
            {
                self.prim(*g, t);
            }
        }
        let traits: Vec<&rast::Trait> = items
            .iter()
            .filter_map(|it| match it {
                rast::Item::Trait(t) => Some(t),
                _ => None,
            })
            .collect();
        let impls: Vec<&rast::Impl> = items
            .iter()
            .filter_map(|it| match it {
                rast::Item::Impl(i) => Some(i),
                _ => None,
            })
            .collect();
        // (Constraints in signatures must be known to be traits.)
        for t in &traits {
            self.prog.traits.insert(
                t.name,
                TraitInfo {
                    con: t.dict_con,
                    supers: Vec::new(),
                    super_traits: Vec::new(),
                    defaults: Vec::new(),
                },
            );
        }
        for it in &items {
            if let rast::Item::Data(d) = it {
                self.data_sig(d);
            }
        }
        for it in &items {
            if let rast::Item::Prim(g, t) = it
                && is_type_prim(*g)
                && uses_data(t)
            {
                self.prim(*g, t);
            }
        }
        // The type aliases of extern blocks (`type T = t`, spec-v0.0.6.md
        // §1.1), which the types of extern functions and constructors use.
        let aliases: Vec<&rast::Def> = items
            .iter()
            .filter_map(|it| match it {
                rast::Item::Def(d) if self.is_type_alias(d) => Some(d),
                _ => None,
            })
            .collect();
        for d in &aliases {
            self.def_sig(d);
        }
        for d in &aliases {
            self.def_body(d);
        }
        // 2. Other primitives; constructors, universes and Drop.
        self.phase.set(Phase::Externs);
        for it in &items {
            if let rast::Item::Prim(g, t) = it
                && !is_type_prim(*g)
            {
                self.prim(*g, t);
            }
        }
        for it in &items {
            match it {
                rast::Item::Extern(f) => self.extern_fn(f),
                rast::Item::CRecord(r) => {
                    self.prog.c_records.insert(r.data, r.clone());
                }
                _ => {}
            }
        }
        self.phase.set(Phase::Constructors);
        for it in &items {
            if let rast::Item::Data(d) = it {
                self.data_cons(d);
            }
        }
        // The variances of the data types, for the types compared from now
        // on (BUG-0080; again below, once constructors with refined fields
        // and the dictionaries of traits are known).
        self.compute_variances();
        // The checks between the items belong to none of them (BUG-0069).
        self.end_definition();
        self.check_externs();
        // 3. Traits, the heads of implementations, signatures.
        self.phase.set(Phase::Declarations);
        for t in &traits {
            self.trait_item(t);
        }
        self.check_supertrait_cycles(&traits);
        for i in &impls {
            self.impl_sig(i);
        }
        self.end_definition();
        self.check_coherence(&impls);
        // The signatures of the functions, each after the signatures of
        // the functions that its type names (`order.rs`).
        self.phase.set(Phase::Functions);
        let defs: Vec<&rast::Def> = items
            .iter()
            .filter_map(|it| match it {
                rast::Item::Def(d) if !self.is_type_alias(d) => Some(d),
                _ => None,
            })
            .collect();
        let graph = order::sig_graph(&defs, rp.globals.len());
        let succ: Vec<Vec<u32>> = graph
            .iter()
            .map(|es| es.iter().map(|e| e.0).collect())
            .collect();
        let mark = self.diags.borrow().len();
        let mut added = vec![0..0; defs.len()];
        for comp in order::sccs(&succ) {
            let cycle = comp.len() > 1 || succ[comp[0] as usize].contains(&comp[0]);
            if cycle {
                let members: HashSet<u32> = comp.iter().copied().collect();
                let c = Rc::new(order::SigCycle {
                    members: comp.iter().map(|&k| defs[k as usize].name).collect(),
                    uses: comp
                        .iter()
                        .map(|&k| {
                            let uses = graph[k as usize]
                                .iter()
                                .filter(|(x, _)| members.contains(x))
                                .map(|&(x, at)| (defs[x as usize].name, at))
                                .collect();
                            (defs[k as usize].name, uses)
                        })
                        .collect(),
                });
                let mut cycles = self.sig_cycles.borrow_mut();
                for m in &c.members {
                    cycles.insert(*m, c.clone());
                }
            }
            // E1123 is reported at each use of a member of the cycle whose
            // type is not known yet (`unknown_global`): only the first that
            // the elaboration of the types kept is kept.
            let mut reported = false;
            for k in comp {
                let start = self.diags.borrow().len();
                self.def_sig(defs[k as usize]);
                if cycle {
                    let mut diags = self.diags.borrow_mut();
                    let new: Vec<Diagnostic> = diags.drain(start..).collect();
                    for d in new {
                        if d.code.as_deref() == Some("E1123") {
                            if reported {
                                continue;
                            }
                            reported = true;
                        }
                        diags.push(d);
                    }
                }
                added[k as usize] = start..self.diags.borrow().len();
            }
        }
        self.end_definition();
        order::in_item_order(&mut self.diags.borrow_mut(), mark, &added);
        // The functions exported to C, now that their types are known.
        self.check_exports();
        // Constructors with invariants (refined fields, spec-v0.0.4.md §4):
        // their predicates use functions and traits, known only now.
        for it in &items {
            if let rast::Item::Data(d) = it {
                self.refined_cons(d);
            }
        }
        self.compute_variances();
        // 4. Bodies: of the items of extern blocks, those the program uses
        // (`used.rs`), each after the bodies of what it names (`order.rs`).
        let uses = used::Uses::new(&items);
        if !self.every_extern_item {
            *self.used.borrow_mut() = Some(uses.of_source(&items));
        }
        let bodies: Vec<order::Body> = items
            .iter()
            .filter_map(|it| match it {
                rast::Item::Def(d) if !self.is_type_alias(d) && !self.skipped(d.origin, d.name) => {
                    Some(order::Body::Def(d))
                }
                rast::Item::Trait(t) => Some(order::Body::Trait(t)),
                rast::Item::Impl(i) if !self.skipped(i.origin, i.name) => {
                    Some(order::Body::Impl(i))
                }
                rast::Item::Data(d) => Some(order::Body::Data(d)),
                _ => None,
            })
            .collect();
        // What the bodies add to these is put back in the order of the
        // items, as if they were elaborated in that order.
        let lens = |e: &Self| {
            [
                e.prog.order.len(),
                e.diags.borrow().len(),
                e.erased_uses.borrow().len(),
                e.demanded.borrow().len(),
            ]
        };
        let marks = lens(self);
        let mut added = vec![[0..0, 0..0, 0..0, 0..0]; bodies.len()];
        let succ = order::body_graph(&bodies, rp.globals.len());
        for comp in order::sccs(&succ) {
            for k in order::component_order(&bodies, &succ, comp) {
                let k = k as usize;
                let start = lens(self);
                match &bodies[k] {
                    order::Body::Def(d) => self.def_body(d),
                    order::Body::Trait(t) => self.default_bodies(t),
                    order::Body::Impl(i) => self.impl_body(i),
                    order::Body::Data(_) => {}
                }
                let end = lens(self);
                added[k] = std::array::from_fn(|j| start[j]..end[j]);
            }
        }
        self.end_definition();
        let added = |j: usize| -> Vec<_> { added.iter().map(|a| a[j].clone()).collect() };
        order::in_item_order(&mut self.prog.order, marks[0], &added(0));
        order::in_item_order(&mut self.diags.borrow_mut(), marks[1], &added(1));
        order::in_item_order(&mut self.erased_uses.borrow_mut(), marks[2], &added(2));
        order::in_item_order(&mut self.demanded.borrow_mut(), marks[3], &added(3));
        // Implementations that instance search chose although the items
        // did not use their types, with what they use.
        loop {
            let demanded = std::mem::take(&mut *self.demanded.borrow_mut());
            if demanded.is_empty() {
                break;
            }
            let new = match self.used.borrow_mut().as_mut() {
                Some(u) => uses.add(u, demanded),
                None => Vec::new(),
            };
            for g in new {
                match uses.item(g) {
                    Some(used::Item::Def(d)) if d.origin == rast::Origin::ExternLazy => {
                        self.def_body(d)
                    }
                    Some(used::Item::Impl(i)) if i.origin == rast::Origin::ExternLazy => {
                        self.impl_body(i)
                    }
                    _ => {}
                }
            }
        }
        self.end_definition();
        if let Some(u) = &*self.used.borrow() {
            self.prog.unused = uses.unused(u);
        }
        // The types that choose instances, now that the type aliases are
        // known (BUG-0114).
        self.check_instance_types();
        for it in &items {
            if let rast::Item::Def(d) = it
                && !self.skipped(d.origin, d.name)
            {
                self.check_lazy_value(d.name);
            }
        }
        // `main` is checked with fuel of its own, and a run-out there is
        // reported at it; one that the items left is reported first
        // (BUG-0127).
        self.end_fuel();
        self.fuel.set(FUEL);
        self.out_of_fuel.set(false);
        self.out_of_stack.set(false);
        self.fuel_span.set(None);
        // `main : IO ()`, or `Cap c1 -> ... -> Cap cn -> IO ()`: the
        // capabilities are given at run time (spec-v0.0.7.md §1.2).
        if let Some(m) = rp.main
            && let (Some(io), Some(unit)) = (self.prog.builtins.io, self.prog.builtins.unit)
            && let Some(ty) = self.global_type(m)
        {
            let want = Val::Neutral(
                Head::Global(io),
                vec![Elim::App(Val::Data(unit, Vec::new()), Icit::Expl)],
            );
            let cx = Cxt::default();
            let mut res = ty.clone();
            let mut lvl = 0;
            while let Val::Pi(_, _, Icit::Expl, dom, c) = self.whnf(&res)
                && self.capability_of(&dom).is_some()
            {
                res = self.ev().inst(&c, Val::var(lvl));
                lvl += 1;
            }
            if self.ev().unify(lvl, &want, &res).is_err() {
                self.report(
                    self.error(
                        "E1200",
                        rp.info(m).span,
                        "`main` must have type `IO ()`, after the capabilities it receives",
                    )
                    .with_note(format!(
                        "its type is `{}`",
                        self.show(rp.info(m).span, &cx, &ty)
                    ))
                    .with_help(if self.in_v2(rp.info(m).span) {
                        "write `fn main() -> IO ()`, or `fn main(fs : Cap FileSystem, net : Cap \
                         Network) -> IO ()` to receive capabilities (spec-v0.1.0.md §4.13)"
                    } else {
                        "write `main : IO ()`, or `main : Cap FileSystem -> Cap Network -> IO ()` \
                         to receive capabilities (spec-v0.0.7.md §1.2)"
                    }),
                );
            }
        }
        if let Some(m) = rp.main {
            self.check_fuel(rp.info(m).span);
        }
    }

    /// `Cap c` for a constructor `c` of `Capability` (spec-v0.0.7.md §1).
    pub(crate) fn capability_of(&self, ty: &Val) -> Option<GName> {
        let cap = self.prog.builtins.cap?;
        let Val::Neutral(Head::Global(g), sp) = self.whnf(ty) else {
            return None;
        };
        let [Elim::App(k, Icit::Expl)] = sp.as_slice() else {
            return None;
        };
        if g != cap {
            return None;
        }
        match self.whnf(k) {
            Val::Con(c, args) if args.is_empty() => match self.prog.get(c) {
                Global::Con { data, .. } if Some(*data) == self.prog.builtins.capability => Some(c),
                _ => None,
            },
            _ => None,
        }
    }

    /// An item of an extern block whose body is only elaborated when the
    /// program uses it, and which it does not use (FEAT-0255).
    fn skipped(&self, origin: rast::Origin, g: GName) -> bool {
        origin == rast::Origin::ExternLazy
            && self.used.borrow().as_ref().is_some_and(|u| !u.contains(&g))
    }

    /// Instance search chose the implementation `g`: if the program was
    /// not known to use it, it is elaborated after the other items.
    pub(super) fn note_impl_use(&self, g: GName) {
        if self.used.borrow().as_ref().is_some_and(|u| !u.contains(&g)) {
            self.demanded.borrow_mut().push(g);
        }
    }

    // ---- top-level values (spec-v0.0.2.md §5.1) ----

    /// A top-level value (a definition or a method that is not a function)
    /// is evaluated once and shared by all its uses: its type must not be
    /// linear.
    fn check_shared_type(&self, ty: &Term, span: Span, what: &str, name: &str, by: &str) {
        let mut cx = Cxt::default();
        let mut v = self.eval(&cx, ty);
        while let Val::Pi(x, Mult::Zero, _, a, c) = self.whnf(&v) {
            let l = self.push(&mut cx, &x, Mult::Zero, &a, None, span, None);
            v = self.ev().inst(&c, Val::var(l));
        }
        if matches!(self.whnf(&v), Val::Pi(..)) || self.univ_of(&cx, &v) != Univ::LType {
            return;
        }
        self.report(
            self.error(
                "E0301",
                span,
                format!(
                    "{what} has the linear type `{}`, but {by}",
                    self.show(span, &cx, &v)
                ),
            )
            .with_help(if self.in_v2(span) {
                format!(
                    "make it a function, e.g. `fn {}(unit : ()) -> {}`",
                    fn_help_name(name),
                    self.show(span, &cx, &v)
                )
            } else {
                format!(
                    "make it a function, e.g. `{name} : () -> {}`",
                    self.show(span, &cx, &v)
                )
            }),
        );
    }

    /// The body of a top-level value whose evaluation (outside runtime
    /// lambdas) holds linear values: an action is delayed, so that each run
    /// creates its own; anything else would share them (E0305).
    fn share_top(&self, cx: &mut Cxt, ty: &Term, body: Term) -> Term {
        let held = std::mem::take(&mut cx.holders);
        let Some(&at) = held.first() else {
            return body;
        };
        if matches!(body, Term::Error) {
            return body;
        }
        // Erased lambdas do not delay anything.
        let mut tcx = Cxt::default();
        let mut v = self.eval(&tcx, ty);
        let mut t = body;
        let mut lams = Vec::new();
        while let (Val::Pi(_, Mult::Zero, _, a, c), Term::Lam(x, Mult::Zero, i, at, b)) =
            (self.whnf(&v), &t)
        {
            let l = self.push(&mut tcx, x, Mult::Zero, &a, None, Span::DUMMY, None);
            v = self.ev().inst(&c, Val::var(l));
            lams.push((x.clone(), *i, at.clone()));
            let b = (**b).clone();
            t = b;
        }
        let b = &self.prog.builtins;
        let delayed = match self.io_kind(&v) {
            Some(lin) => {
                let r = self.quote(&tcx, &self.io_result(&v));
                let bind = if lin { b.prim_bind_to1 } else { b.prim_bind };
                match (bind, b.prim_pure, b.unit, b.mk_unit) {
                    (Some(bind), Some(pure), Some(unit), Some(mk_unit)) => {
                        let unit = Term::Global(unit);
                        let start = self.apply_global(
                            pure,
                            std::slice::from_ref(&unit),
                            &[Term::Global(mk_unit)],
                        );
                        let k = Term::Lam(
                            "_".into(),
                            Mult::Many,
                            Icit::Expl,
                            Rc::new(unit.clone()),
                            Rc::new(shift(&t, 0, 1)),
                        );
                        Some(self.apply_global(bind, &[unit, r], &[start, k]))
                    }
                    _ => None,
                }
            }
            None => None,
        };
        let Some(mut t) = delayed else {
            let help = if self.in_v2(at) {
                "write the parameters of the definition (e.g. `fn f(x : A) -> B { … }`), so that \
                 the linear value is created at each call"
            } else {
                "write the parameters of the definition (e.g. `f x = ...`), so that the linear \
                 value is created at each call"
            };
            self.report(
                self.shared_holder(
                    at,
                    "the value of a top-level definition, shared by all its uses",
                )
                .with_help(help),
            );
            return Term::Error;
        };
        for (x, i, a) in lams.into_iter().rev() {
            t = Term::Lam(x, Mult::Zero, i, a, Rc::new(t));
        }
        t
    }

    /// `g {imps} exps`, following the binders of the type of `g`.
    fn apply_global(&self, g: GName, imps: &[Term], exps: &[Term]) -> Term {
        let mut t = Term::Global(g);
        let mut ty = self.prog.type_of(g).cloned().unwrap_or(Term::Error);
        let (mut i, mut e) = (imps.iter(), exps.iter());
        while let Term::Pi(_, _, icit, _, b) = ty {
            let next = match icit {
                Icit::Impl => i.next(),
                Icit::Expl => e.next(),
            };
            let Some(a) = next else { break };
            t = Term::App(Rc::new(t), Rc::new(a.clone()), icit);
            ty = (*b).clone();
        }
        t
    }

    fn error_count(&self) -> usize {
        self.diags.borrow().iter().filter(|x| x.is_error()).count()
    }

    /// Solves what is left of the constraints of a definition and zonks
    /// its body (in context `cx`).
    fn finish(&self, cx: &Cxt, body: &Term) -> Term {
        self.solve_pending(true);
        self.zonk(cx.lvl(), body)
    }

    fn begin(&self, name: String) {
        // A run-out of the item before that nothing reported is reported
        // there (BUG-0127, `end_definition`).
        self.end_definition();
        let reported_too_deep = self.too_deep_defs.borrow().contains(&name);
        // What an elaboration that stopped before it was done left.
        self.abandon_coercions();
        self.refinement_defaults.borrow_mut().clear();
        self.runtime_type_args.borrow_mut().clear();
        self.runtime_implicits.borrow_mut().clear();
        self.type_def.set(false);
        self.shareable.borrow_mut().clear();
        self.fin_spans.borrow_mut().clear();
        self.fin_held.borrow_mut().clear();
        *self.current.borrow_mut() = name;
        self.fuel.set(FUEL);
        self.out_of_fuel.set(false);
        self.out_of_stack.set(false);
        self.fuel_span.set(None);
        self.def_too_deep.set(reported_too_deep);
        self.def_diags.set(self.diags.borrow().len());
    }

    fn data_sig(&mut self, d: &rast::Data) {
        self.begin(self.prog.name(d.name).to_string());
        let mut cx = Cxt::default();
        let mut ps = Vec::new();
        let mut lin_params = Vec::new();
        // The dictionary type of a trait keeps shareable parameters.
        let is_trait = self.prog.traits.contains_key(&d.name);
        for p in &d.params {
            // A parameter without a type ranges over `LType` and the data
            // type propagates its linearity (`Pair Int Int : Type`, `Pair
            // File Int` is linear).
            let a = match &p.ty {
                Some(t) => self.check_type(&mut cx, t),
                None if is_trait => Term::Type,
                None => Term::LType,
            };
            let av = self.eval(&cx, &a);
            lin_params.push(matches!(self.whnf(&av), Val::LType));
            let m = match p.mult {
                Some(m) => conv_mult(m),
                None if self.is_universe_valued(cx.lvl(), &av) => Mult::Zero,
                None => Mult::Many,
            };
            self.push(&mut cx, &p.name, m, &av, None, p.span, Some(&p.name));
            ps.push((Name::from(p.name.as_str()), m, a));
        }
        let sig = match &d.sig {
            Some(s) => self.check_type(&mut cx, s),
            None => Term::Type,
        };
        // The signature must end in a universe.
        let sv = self.eval(&cx, &sig);
        let mut univ = Univ::Type;
        {
            let mut v = self.whnf(&sv);
            let mut lvl = cx.lvl();
            loop {
                match v {
                    Val::Pi(_, _, _, _, c) => {
                        v = self.whnf(&self.ev().inst(&c, Val::var(lvl)));
                        lvl += 1;
                    }
                    Val::Type => break,
                    Val::LType => {
                        univ = Univ::LType;
                        break;
                    }
                    _ => {
                        self.report(self.error(
                            "E1201",
                            d.span,
                            "the type of a data type must end in `Type` or `LType`",
                        ));
                        break;
                    }
                }
            }
        }
        self.solve_pending(true);
        let mut ty = self.zonk(cx.lvl(), &sig);
        for (x, m, a) in ps.into_iter().rev() {
            ty = Term::Pi(x, m, Icit::Expl, Rc::new(a), Rc::new(ty));
        }
        let ty = self.zonk(0, &ty);
        self.prog.globals[d.name.0 as usize] = Global::Data {
            ty,
            nparams: d.params.len(),
            univ,
            cons: d.cons.iter().map(|c| c.name).collect(),
            lin_params,
        };
        self.prog.order.push(d.name);
    }

    fn data_cons(&mut self, d: &rast::Data) {
        self.begin(self.prog.name(d.name).to_string());
        let Global::Data {
            ty: dty,
            univ,
            nparams,
            lin_params,
            ..
        } = self.prog.get(d.name).clone()
        else {
            return;
        };
        let mut lin_field = false;
        for (tag, c) in d.cons.iter().enumerate() {
            let mut cx = Cxt::default();
            // Parameters, as implicit binders.
            let mut ps = Vec::new();
            let mut dt = self.ev().eval(&Vec::new(), &dty);
            for p in &d.params {
                let Val::Pi(x, _, _, a, clo) = self.whnf(&dt) else {
                    break;
                };
                let l = self.push(&mut cx, &x, Mult::Zero, &a, None, p.span, Some(&p.name));
                ps.push((x, self.ev().quote(l, &a)));
                dt = self.ev().inst(&clo, Val::var(l));
            }
            // Fields declared `(ω x : A)` (spec-v0.0.2.md §5.6).
            let mut shared_names: Vec<String> = Vec::new();
            if let rast::ConBody::Sig(t) = &c.body {
                let mut e = t;
                while let ExprKind::Pi {
                    mult,
                    implicit,
                    name,
                    cod,
                    ..
                } = &e.kind
                {
                    if let (Some(rast::Mult::Many), false, Some(n)) = (mult, implicit, name) {
                        shared_names.push(n.clone());
                    }
                    e = cod;
                }
            }
            let sig = match &c.body {
                rast::ConBody::Sig(t) => {
                    let before = self.diags.borrow().len();
                    let sig = self.check_type(&mut cx, t);
                    // A refined constructor is elaborated again once the
                    // data type is complete (`refined_cons`): its predicate
                    // is only checked for coverage there, and may use
                    // functions, whose types are elaborated after the types
                    // of constructors (E1121 here). Not the dictionary of
                    // a trait: the types of its methods are taken from this
                    // one (BUG-0073; before, an error term without a
                    // diagnostic).
                    if let Some(sub) = self.prog.builtins.subset_of
                        && mentions_global(&sig, sub)
                        && !self.prog.traits.contains_key(&d.name)
                    {
                        let mut ds = self.diags.borrow_mut();
                        let mut k = 0;
                        ds.retain(|d| {
                            k += 1;
                            k <= before || !matches!(d.code.as_deref(), Some("W1231" | "E1121"))
                        });
                    }
                    sig
                }
                rast::ConBody::Fields(fs) => {
                    let mut ts = Vec::new();
                    for (k, f) in fs.iter().enumerate() {
                        let t = self.check_type(&mut cx, f);
                        let tv = self.eval(&cx, &t);
                        self.push(&mut cx, "_", Mult::Many, &tv, None, f.span, None);
                        ts.push((k, t));
                    }
                    let mut res = Term::Global(d.name);
                    for k in 0..nparams {
                        res = Term::App(
                            Rc::new(res),
                            Rc::new(Term::Var(cx.ix(k as u32))),
                            Icit::Expl,
                        );
                    }
                    let mut t = res;
                    for (_, ft) in ts.into_iter().rev() {
                        self.pop(&mut cx, false);
                        t = Term::Pi("_".into(), Mult::Many, Icit::Expl, Rc::new(ft), Rc::new(t));
                    }
                    t
                }
            };
            self.solve_pending(true);
            let sig = self.zonk(cx.lvl(), &sig);
            // Walk the fields.
            let mut v = self.eval(&cx, &sig);
            let mut mults = Vec::new();
            let mut icits = Vec::new();
            let mut shared = Vec::new();
            let mut fcx = cx.clone();
            // The universe of the data type itself is computed with the
            // propagating parameters taken as shareable.
            for (k, lin) in lin_params.iter().enumerate() {
                if *lin && k < fcx.tys.len() {
                    fcx.tys[k] = Term::Type;
                }
            }
            loop {
                match self.whnf(&v) {
                    Val::Pi(x, m, i, a, clo) => {
                        if m != Mult::Zero && self.univ_of(&fcx, &a) == Univ::LType {
                            lin_field = true;
                            if univ == Univ::Type && !d.short {
                                self.report(
                                    self.error("E1203", c.span, format!("`{}` is declared in `Type` but has a field of linear type `{}`", self.prog.short_name(d.name), self.show(c.span, &fcx, &a)))
                                        .with_help("declare the data type in `LType`"),
                                );
                            }
                        }
                        mults.push(m);
                        icits.push(i);
                        shared.push(m == Mult::Many && shared_names.iter().any(|n| **n == *x));
                        let l = self.push(&mut fcx, &x, m, &a, None, c.span, None);
                        v = self.ev().inst(&clo, Val::var(l));
                    }
                    Val::Data(g, args) if g == d.name => {
                        for (k, (a, _)) in args.iter().take(nparams).enumerate() {
                            if !matches!(self.whnf(a), Val::Neutral(Head::Var(l), ref s) if l == k as u32 && s.is_empty())
                            {
                                self.report(self.error(
                                    "E1201",
                                    c.span,
                                    format!("constructor `{}` must return `{}` applied to its parameters", self.prog.short_name(c.name), self.prog.short_name(d.name)),
                                ));
                                break;
                            }
                        }
                        break;
                    }
                    Val::Error => break,
                    other => {
                        self.report(
                            self.error(
                                "E1201",
                                c.span,
                                format!(
                                    "constructor `{}` must return `{}`",
                                    self.prog.short_name(c.name),
                                    self.prog.short_name(d.name)
                                ),
                            )
                            .with_note(format!("it returns `{}`", self.show(c.span, &fcx, &other))),
                        );
                        break;
                    }
                }
            }
            let mut ty = sig;
            for (x, a) in ps.into_iter().rev() {
                ty = Term::Pi(x, Mult::Zero, Icit::Impl, Rc::new(a), Rc::new(ty));
            }
            self.prog.globals[c.name.0 as usize] = Global::Con {
                ty,
                data: d.name,
                nparams,
                field_mults: mults,
                field_icits: icits,
                field_shared: shared,
                tag,
            };
            self.prog.order.push(c.name);
        }
        let univ = if d.short && lin_field {
            Univ::LType
        } else {
            univ
        };
        if let Global::Data { univ: u, .. } = &mut self.prog.globals[d.name.0 as usize] {
            *u = univ;
        }
    }

    /// Elaborates again the types of the constructors of `d` that have
    /// refined fields, once functions and traits are known.
    fn refined_cons(&mut self, d: &rast::Data) {
        let Some(sub) = self.prog.builtins.subset_of else {
            return;
        };
        let Global::Data { ty: dty, .. } = self.prog.get(d.name).clone() else {
            return;
        };
        for c in &d.cons {
            let rast::ConBody::Sig(t) = &c.body else {
                continue;
            };
            let refined = match self.prog.get(c.name) {
                Global::Con { ty, .. } => mentions_global(ty, sub),
                _ => false,
            };
            if !refined {
                continue;
            }
            self.begin(self.prog.name(c.name).to_string());
            let mut cx = Cxt::default();
            let mut ps = Vec::new();
            let mut dt = self.ev().eval(&Vec::new(), &dty);
            for p in &d.params {
                let Val::Pi(x, _, _, a, clo) = self.whnf(&dt) else {
                    break;
                };
                let l = self.push(&mut cx, &x, Mult::Zero, &a, None, p.span, Some(&p.name));
                ps.push((x, self.ev().quote(l, &a)));
                dt = self.ev().inst(&clo, Val::var(l));
            }
            let sig = self.check_type(&mut cx, t);
            self.solve_pending(true);
            let mut ty = self.zonk(cx.lvl(), &sig);
            for (x, a) in ps.into_iter().rev() {
                ty = Term::Pi(x, Mult::Zero, Icit::Impl, Rc::new(a), Rc::new(ty));
            }
            if let Global::Con { ty: old, .. } = &mut self.prog.globals[c.name.0 as usize] {
                *old = ty;
            }
        }
    }

    fn prim(&mut self, g: GName, t: &rast::Expr) {
        self.begin(self.prog.name(g).to_string());
        let mut cx = Cxt::default();
        let tt = self.check_type(&mut cx, t);
        self.solve_pending(true);
        let ty = self.zonk(0, &tt);
        let name = &self.rp.info(g).name;
        match Prim::from_name(name) {
            Some(p) => self.prog.globals[g.0 as usize] = Global::Prim { ty, prim: p },
            None => self.report(self.error(
                "E1201",
                self.rp.info(g).span,
                format!("unknown primitive `{name}`"),
            )),
        }
        self.prog.order.push(g);
    }

    /// A function of an `extern` block (spec-v0.0.2.md §8.2): its
    /// parameters and result cross the boundary.
    fn extern_fn(&mut self, f: &rast::ExternFn) {
        let g = f.name;
        self.begin(self.prog.name(g).to_string());
        let mut cx = Cxt::default();
        let tt = self.check_type(&mut cx, &f.ty);
        self.solve_pending(true);
        let ty = self.zonk(0, &tt);
        let (symbol, call) = match f.symbol.as_ref().map(|s| s.0.as_str()) {
            None => (None, ExternCall::Call),
            Some("dynamic") => (None, ExternCall::Dynamic),
            Some("wrapper") => (None, ExternCall::Wrapper),
            Some(s) => match s.strip_prefix('&') {
                Some(x) => (Some(x.to_string()), ExternCall::Addr),
                None => (Some(s.to_string()), ExternCall::Call),
            },
        };
        let info = ExternInfo {
            symbol,
            call,
            variadic: f.variadic.map(|v| v.0),
            links: f.links.clone(),
        };
        if f.abi == Abi::Cirka && (f.symbol.is_some() || f.variadic.is_some()) {
            let sp = f.symbol.as_ref().map(|s| s.1).or(f.variadic.map(|v| v.1));
            self.report(
                self.error(
                    "E1272",
                    sp.unwrap_or(self.rp.info(g).span),
                    "functions of the runtime have no symbol names and are not variadic",
                )
                .with_note(
                    "`\"sym\" name`, `...`, `\"dynamic\"` and `\"wrapper\"` are for `extern \"C\"`",
                ),
            );
        }
        if let Some(sym) = &info.symbol
            && (sym.is_empty() || !sym.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        {
            self.report(self.error(
                "E1272",
                f.symbol.as_ref().unwrap().1,
                format!("`{sym}` is not the name of a C symbol"),
            ));
        }
        // Checked after the data types have their constructors.
        self.prog.globals[g.0 as usize] = Global::Extern {
            ty,
            abi: f.abi,
            info,
        };
        self.prog.order.push(g);
    }

    /// A top-level value (no run-time parameter) whose type holds `Lazy`
    /// keeps everything forced from it until the program ends (W0310,
    /// spec-v0.0.3.md §4.2): it is the only way a `Lazy` value can refer
    /// to itself, since local `let`s are not recursive.
    fn check_lazy_value(&self, g: GName) {
        let Some(ty) = self.prog.type_of(g).cloned() else {
            return;
        };
        let mut t = &ty;
        while let Term::Pi(_, m, _, _, b) = t {
            if *m != Mult::Zero {
                return;
            }
            t = b;
        }
        let mut seen = HashSet::new();
        if !self.mentions_lazy(t, &mut seen) {
            return;
        }
        let name = self.prog.short_name(g).to_string();
        self.report(
            Diagnostic::warning(format!(
                "the top-level value `{name}` holds a `Lazy` value"
            ))
            .with_code("W0310")
            .with_label(self.rp.info(g).span, "evaluated once and kept until the program ends")
            .with_note(
                "everything forced from it stays in memory, and a `Lazy` value that refers \
                 to it builds a cycle that is only freed at exit",
            )
            .with_help(if self.in_v2(self.rp.info(g).span) {
                format!(
                    "make `{name}` a function (`fn {}(unit : ()) -> …`), or use a region for \
                     cyclic data",
                    fn_help_name(&name)
                )
            } else {
                format!(
                    "make `{name}` a function (`{name} : () -> ...`), or use a region for cyclic data"
                )
            }),
        );
    }

    /// Whether `t` mentions `Lazy`, directly or in a field of a data type.
    fn mentions_lazy(&self, t: &Term, seen: &mut HashSet<GName>) -> bool {
        match t {
            Term::Global(g) => {
                if self.prog.prim_of(*g) == Some(Prim::Lazy) {
                    return true;
                }
                if !seen.insert(*g) {
                    return false;
                }
                match self.prog.get(*g) {
                    Global::Data { cons, .. } => cons.clone().iter().any(|c| {
                        self.prog
                            .type_of(*c)
                            .cloned()
                            .is_some_and(|ct| self.mentions_lazy(&ct, seen))
                    }),
                    _ => false,
                }
            }
            Term::Pi(_, _, _, a, b) | Term::App(a, b, _) => {
                self.mentions_lazy(a, seen) || self.mentions_lazy(b, seen)
            }
            _ => false,
        }
    }

    /// Reports the parameter and result types of extern functions that
    /// cannot cross the boundary, and the fields of structs and unions
    /// that have no C type (after `data_cons`).
    fn check_externs(&mut self) {
        self.check_c_records();
        let gs: Vec<GName> = (0..self.prog.globals.len() as u32)
            .map(GName)
            .filter(|g| matches!(self.prog.get(*g), Global::Extern { .. }))
            .collect();
        for g in gs {
            let Global::Extern { ty, abi, info } = self.prog.get(g).clone() else {
                continue;
            };
            let span = self.rp.info(g).span;
            let v = self.ev().eval(&Vec::new(), &ty);
            let shape = self.extern_shape(&v);
            match info.call {
                ExternCall::Call => {
                    self.check_extern_call(span, abi, &shape, info.variadic, false);
                }
                ExternCall::Dynamic => {
                    // `FunPtr F -> F`.
                    let f = shape
                        .params
                        .first()
                        .and_then(|(a, _)| self.fun_ptr_arg(a))
                        .filter(|f| {
                            let rest = self.extern_rest(&v, 1);
                            rest.as_ref()
                                .is_some_and(|(r, l)| self.ev().unify(*l, r, f).is_ok())
                        });
                    match f {
                        Some(_) => {
                            let rest = self.extern_rest(&v, 1).unwrap().0;
                            let inner = self.extern_shape(&rest);
                            self.check_extern_call(span, abi, &inner, info.variadic, false);
                        }
                        None => self.report(
                            self.error(
                                "E1272",
                                span,
                                "the type of a `\"dynamic\"` function is `FunPtr F -> F`",
                            )
                            .with_note("it calls the C function that the pointer points to as `F`"),
                        ),
                    }
                }
                ExternCall::Wrapper => {
                    // `F -> IO (FunPtr F)`.
                    let ok = shape.params.len() == 1
                        && shape.io
                        && self.fun_ptr_arg(&shape.result).is_some_and(|f| {
                            self.ev()
                                .unify(shape.params[0].1, &shape.params[0].0, &f)
                                .is_ok()
                        });
                    if !ok {
                        self.report(
                            self.error(
                                "E1272",
                                span,
                                "the type of a `\"wrapper\"` function is `F -> IO (FunPtr F)`",
                            )
                            .with_note(
                                "it makes a C function pointer that calls the CirkaLang function",
                            ),
                        );
                    } else if info.variadic.is_some() {
                        self.report(self.error("E1273", span, "a callback cannot be variadic"));
                    } else {
                        let inner = self.extern_shape(&shape.params[0].0);
                        self.check_extern_call(span, abi, &inner, None, false);
                    }
                }
                ExternCall::Addr => {
                    // `FunPtr F` or `Ptr T`.
                    let ok = shape.params.is_empty()
                        && !shape.io
                        && matches!(self.whnf(&shape.result), Val::Data(d, _)
                            if matches!(self.prog.name(d), "Foreign.FunPtr" | "Foreign.Ptr"));
                    if !ok {
                        self.report(
                            self.error(
                                "E1272",
                                span,
                                "the type of the address of a symbol (`\"&sym\"`) is `FunPtr F` or `Ptr T`",
                            ),
                        );
                    }
                }
            }
        }
    }

    /// The functions exported to C (`export "C" fn`, spec-v0.1.1.md §1):
    /// their C symbols are unique in the program and are not the symbols
    /// of its extern functions (E1276); their types have no implicit,
    /// erased or linear parameters (E1275), and their parameters and
    /// result cross the boundary as those of an extern function (E1270).
    /// Those that pass go to `Program::exports`.
    fn check_exports(&mut self) {
        let rp = self.rp;
        if rp.modules.iter().all(|m| m.exports.is_empty()) {
            return;
        }
        // The symbols that the extern functions of the program call or
        // refer to.
        let mut imported: HashMap<String, GName> = HashMap::new();
        for i in 0..self.prog.globals.len() as u32 {
            let g = GName(i);
            if let Global::Extern {
                abi: Abi::C, info, ..
            } = self.prog.get(g)
                && matches!(info.call, ExternCall::Call | ExternCall::Addr)
            {
                let sym = info
                    .symbol
                    .clone()
                    .unwrap_or_else(|| self.prog.short_name(g).to_string());
                imported.entry(sym).or_insert(g);
            }
        }
        let mut seen: HashMap<String, Span> = HashMap::new();
        for e in rp.modules.iter().flat_map(|m| m.exports.iter()) {
            if let Some(first) = seen.get(&e.symbol) {
                self.report(
                    self.error(
                        "E1276",
                        e.symbol_span,
                        format!("the symbol `{}` is exported twice", e.symbol),
                    )
                    .with_secondary(*first, "first exported here")
                    .with_help("give one of them another symbol with `export \"C\" = \"symbol\"`"),
                );
                continue;
            }
            seen.insert(e.symbol.clone(), e.symbol_span);
            if let Some(&x) = imported.get(&e.symbol) {
                self.report(
                    self.error(
                        "E1276",
                        e.symbol_span,
                        format!(
                            "the exported symbol `{}` is also the symbol of an extern function",
                            e.symbol
                        ),
                    )
                    .with_secondary(self.rp.info(x).span, "declared here")
                    .with_note("one C symbol names one function of the program"),
                );
                continue;
            }
            let Some(ty) = self.prog.type_of(e.def).cloned() else {
                continue;
            };
            if !matches!(self.prog.get(e.def), Global::Def { .. }) {
                continue;
            }
            let v = self.ev().eval(&Vec::new(), &ty);
            if !self.export_params_ok(e, &v) {
                continue;
            }
            let shape = self.extern_shape(&v);
            // An explicit flag, not the count of diagnostics: a muted one
            // must not leave an invalid export for the lowering.
            let mut valid = true;
            for (a, l) in &shape.params {
                if self.forgeable_wrapper(a, 0) {
                    let t = self.show_val(e.symbol_span, *l, a);
                    self.report(
                        self.error(
                            "E1275",
                            e.symbol_span,
                            format!("an exported function cannot take `{t}` from C"),
                        )
                        .with_secondary(self.rp.info(e.def).span, "the function")
                        .with_note(
                            "its constructor also holds erased proofs or a refined field, \
                             and C could pass a value that breaks them",
                        )
                        .with_help(
                            "take the wrapped value and build the type inside the function, \
                             where its invariant is checked (a result of this type is allowed)",
                        ),
                    );
                    valid = false;
                    break;
                }
            }
            if valid && !self.check_extern_call(e.symbol_span, Abi::C, &shape, None, true) {
                valid = false;
            }
            if valid {
                let tys = shape
                    .params
                    .iter()
                    .map(|(a, l)| (a, *l))
                    .chain(std::iter::once((&shape.result, shape.lvl)));
                for (a, l) in tys {
                    let Some(bad) = self.export_bad_fun_ptr(a, l, &mut ExportWalk::default(), 0)
                    else {
                        continue;
                    };
                    let t = self.show_val(e.symbol_span, bad.lvl, &bad.ty);
                    let mut d = if bad.too_deep {
                        self.error(
                            "E1277",
                            e.symbol_span,
                            format!(
                                "an exported function cannot pass a type nested more than \
                                 {EXPORT_TYPE_DEPTH} levels deep (here `{t}`)"
                            ),
                        )
                        .with_note(
                            "each function pointer, pointer, array and type wrapping one value \
                             counts as one level (the C types of `Foreign`, such as `CInt`, \
                             count none, and the fields of a struct or union start again at \
                             0), and the C header spells the types of an export up to that \
                             depth",
                        )
                        .with_help(
                            "make the type shallower, or pass the deep part behind an untyped \
                             pointer (`Ptr ()`)",
                        )
                    } else {
                        self.error(
                            "E1277",
                            e.symbol_span,
                            format!(
                                "an exported function cannot pass `{t}`: its function type is \
                                 not a C function type"
                            ),
                        )
                        .with_note(
                            "a function pointer that crosses to C, also in a field of a struct \
                             or union or behind a pointer, has parameters and a result that C \
                             can pass, as those of `\"dynamic\"` and `\"wrapper\"` functions",
                        )
                        .with_help(
                            "give the function type parameters and a result that C can pass: \
                             numbers, `Bool`, the C types of `Foreign`, pointers and structs \
                             (`Ptr CChar` for a string)",
                        )
                    };
                    if let Some((_, _, fspan)) = bad.fields.last() {
                        let label = if bad.too_deep {
                            "this field's type is too deep"
                        } else {
                            "this field's function pointer"
                        };
                        d = d.with_secondary(*fspan, label);
                        let path: Vec<String> = bad
                            .fields
                            .iter()
                            .map(|(g, f, _)| format!("`{}.{f}`", self.prog.short_name(*g)))
                            .collect();
                        d = d.with_note(format!("reached through {}", path.join(", then ")));
                    }
                    self.report(d);
                    valid = false;
                    break;
                }
            }
            if valid {
                self.prog.exports.push(ExportInfo {
                    def: e.def,
                    symbol: e.symbol.clone(),
                    span: e.symbol_span,
                });
            }
        }
    }

    /// The parameters of an exported function: only explicit ones of
    /// multiplicity ω (E1275). C passes no types, and cannot keep the
    /// promises of erased and linear parameters.
    fn export_params_ok(&self, e: &rast::Export, v: &Val) -> bool {
        let mut v = v.clone();
        let mut l = 0;
        loop {
            let (why, help) = match self.whnf(&v) {
                Val::Pi(_, _, Icit::Impl, _, _) => (
                    "an exported function cannot have type parameters or implicit parameters \
                     (nor `requires`)",
                    "C passes values only: export a function of concrete types, which may call \
                     a generic one",
                ),
                Val::Pi(_, Mult::Zero, Icit::Expl, _, _) => (
                    "an exported function cannot have erased parameters",
                    "C cannot pass a value that does not exist at run time: remove `erased`",
                ),
                Val::Pi(_, Mult::One, Icit::Expl, _, _) => (
                    "an exported function cannot have linear parameters",
                    "C cannot keep the promise of a linear parameter: take the value as `many` \
                     and make it linear inside",
                ),
                Val::Pi(_, _, Icit::Expl, _, clo) => {
                    v = self.ev().inst(&clo, Val::var(l));
                    l += 1;
                    continue;
                }
                _ => return true,
            };
            self.report(
                self.error("E1275", e.symbol_span, why)
                    .with_secondary(self.rp.info(e.def).span, "the function")
                    .with_help(help),
            );
            return false;
        }
    }

    /// The explicit parameters (with the level after each) and the result
    /// (without `IO`) of the type of an extern function.
    fn extern_shape(&self, v: &Val) -> ExternShape {
        let mut v = v.clone();
        let mut l = 0;
        let mut params = Vec::new();
        loop {
            match self.whnf(&v) {
                Val::Pi(_, _, Icit::Impl, _, clo) => {
                    v = self.ev().inst(&clo, Val::var(l));
                    l += 1;
                }
                Val::Pi(_, _, Icit::Expl, a, clo) => {
                    params.push(((*a).clone(), l));
                    v = self.ev().inst(&clo, Val::var(l));
                    l += 1;
                }
                r => {
                    let io = match &r {
                        Val::Neutral(Head::Global(h), sp)
                            if sp.len() == 1
                                && (Some(*h) == self.prog.builtins.io
                                    || Some(*h) == self.prog.builtins.io1) =>
                        {
                            match &sp[0] {
                                Elim::App(a, _) => Some(a.clone()),
                                _ => None,
                            }
                        }
                        _ => None,
                    };
                    return ExternShape {
                        params,
                        io: io.is_some(),
                        result: io.unwrap_or(r),
                        lvl: l,
                    };
                }
            }
        }
    }

    /// The type after the first `n` explicit parameters, and its level.
    fn extern_rest(&self, v: &Val, n: usize) -> Option<(Val, u32)> {
        let mut v = v.clone();
        let mut l = 0;
        let mut seen = 0;
        while seen < n {
            match self.whnf(&v) {
                Val::Pi(_, _, ic, _, clo) => {
                    if ic == Icit::Expl {
                        seen += 1;
                    }
                    v = self.ev().inst(&clo, Val::var(l));
                    l += 1;
                }
                _ => return None,
            }
        }
        Some((v, l))
    }

    /// `f` of `FunPtr f`.
    fn fun_ptr_arg(&self, v: &Val) -> Option<Val> {
        match self.whnf(v) {
            Val::Data(d, args) if self.prog.name(d) == "Foreign.FunPtr" && args.len() == 1 => {
                Some(args[0].0.clone())
            }
            _ => None,
        }
    }

    /// The first parameter or result of `shape` (with its level) that
    /// cannot cross the boundary of the convention `abi`, as
    /// [`Self::check_extern_call`] checks it, without reporting.
    fn extern_call_bad(&self, abi: Abi, shape: &ExternShape) -> Option<(Val, u32)> {
        let record = |v: &Val| {
            abi == Abi::C
                && matches!(self.whnf(v), Val::Data(d, _) if self.prog.c_records.contains_key(&d))
        };
        for (a, l) in &shape.params {
            if !self.extern_scalar(a, abi, 0)
                && !record(a)
                && !(abi == Abi::Cirka && self.extern_callback(a))
            {
                return Some((a.clone(), *l));
            }
        }
        let r = &shape.result;
        let unit = matches!(self.whnf(r), Val::Data(d, _) if Some(d) == self.prog.builtins.unit);
        if !unit && !self.extern_scalar(r, abi, 0) && !record(r) {
            return Some((r.clone(), shape.lvl));
        }
        None
    }

    /// Whether `f` of `FunPtr f` is a C function type: one whose
    /// parameters and result cross the boundary of the C convention, as
    /// the `"dynamic"` and `"wrapper"` imports check it (`check_externs`).
    fn c_fun_type(&self, f: &Val) -> bool {
        self.extern_call_bad(Abi::C, &self.extern_shape(f))
            .is_none()
    }

    /// The first `FunPtr f` (with its level) in the type `ty` of a
    /// parameter or the result of an exported function whose `f` is not a
    /// C function type ([`Self::c_fun_type`]): through pointers, arrays,
    /// types wrapping one value, the fields of structs and unions, and the
    /// parameters and results of function pointer types (E1277). C has no
    /// spelling for it, so the C header could not declare the export.
    ///
    /// The check fails closed: a type nested more than
    /// [`EXPORT_TYPE_DEPTH`] levels deep is also reported. Each function
    /// pointer, pointer, array and wrapping type is one level, the fields
    /// of a struct or union start again at level 0, and a C type of
    /// `Foreign` that [`foreign_c_name`] spells (`CInt`) is a leaf that
    /// spends none, as the C header counts them (`cirkalang-lower`'s
    /// `spell`, which starts again at each struct). So the header can spell
    /// every type this accepts.
    ///
    /// A function pointer type that passed is remembered (BUG-0199), by
    /// the key of its function type as written ([`Ev::folded_key`], so
    /// nested aliases do not make the key grow), with the deepest depth at
    /// which it passed. Met again at that depth or a shallower one, it
    /// passes at once; deeper, it is walked again. A pass whose skipped
    /// cycles all went back to frames that its own walk pushed is
    /// remembered for any place (`walk.passed`). One that a skip back to a
    /// frame from outside helped (`walk.anchor` below the length of
    /// `walk.stack` at its start) is remembered with that whole stack, and
    /// reused only at exactly the same stack (`walk.passed_at`); the
    /// lowest frame it went back to is passed on to the walks around it,
    /// as the walk it stands for would have. The plain entry is looked up
    /// first.
    ///
    /// So each function pointer type is walked once per depth and per
    /// stack of frames at which a skip back outside helped it. With the
    /// type aliases of an extern block (`type F1 = FunPtr (F0 -> F0 -> F0
    /// -> F0 -> CInt);`, and so on up to `F16`), the walk visited about
    /// 4^16 types and now visits about 16 * 5: each level once, its 3
    /// parameters after the first remembered. Also when every innermost
    /// type skips back to one wrapping type outside (`data W { MkW (Ptr
    /// F12); }` with `type F0 = FunPtr (W -> CInt);`): there the stack is
    /// the same at every place, and each type is walked once (about 4^12
    /// visits before, about 12 * 5 now). What stays:
    /// - The walks multiply with the number of distinct stacks at which a
    ///   type that skips back outside is met, as the whole stack is the key
    ///   (BUG-0211: distinct wrapping types on each level make every stack
    ///   distinct). Each frame spends one of the [`EXPORT_TYPE_DEPTH`]
    ///   levels, which bounds the stacks, but not small.
    /// - The keys of the frames normalize the arguments of wrapping types
    ///   (`Ev::data_key`), whose size grows exponentially with the nesting
    ///   of aliases in them (BUG-0210).
    ///
    /// A remembered pass is what this walk would answer there, for the walk
    /// only ever turns into a pass where it went through the type before:
    /// - Equal keys are equal types (see [`Ev::folded_key`]); equal printed
    ///   stacks are equal frames, in the same order, so every skip compares
    ///   the same frames.
    /// - Shallower, every level of the walk is shallower, and the depth
    ///   limit is the only thing the depth decides.
    /// - The structs and unions already checked (`walk.records`) only grow
    ///   in one walk, and a record in it is a pass. With more of them, the
    ///   walk goes through less of the type, and what it does go through
    ///   passed before.
    /// - A plain entry: every skip of its walk went back to frames that it
    ///   pushed itself, which it pushes again in the same order at any
    ///   place, and the frames outside can only add skips (more passes),
    ///   never take one away. Its walk did not pass on a frame from outside
    ///   (the anchor stayed at or above its start), so the walks around it
    ///   lose nothing when it passes at once.
    /// - An entry with a stack: the same type at the same stack replays the
    ///   same walk, with the same frames outside it, the same skips, more
    ///   records and as much depth left or more. The anchor it passes on is
    ///   the one its walk reported (an index of this same stack), so a walk
    ///   around it that depends on a frame outside itself through it is not
    ///   remembered as a plain entry either.
    /// - A failure ends the whole walk, so it is never met again.
    /// - Nothing is remembered once the evaluation ran out of fuel (its
    ///   values are no longer the types).
    fn export_bad_fun_ptr(
        &self,
        ty: &Val,
        lvl: u32,
        walk: &mut ExportWalk,
        depth: u32,
    ) -> Option<BadFunPtr> {
        #[cfg(test)]
        EXPORT_WALK_VISITS.with(|c| c.set(c.get() + 1));
        let found = |too_deep: bool| BadFunPtr {
            ty: ty.clone(),
            lvl,
            too_deep,
            fields: Vec::new(),
        };
        if depth > EXPORT_TYPE_DEPTH {
            return Some(found(true));
        }
        let Val::Data(d, args) = self.whnf(ty) else {
            return None;
        };
        if self.prog.c_records.contains_key(&d) {
            if walk.records.contains(&d) {
                return None;
            }
            // The fields are judged as the C header spells them: it writes
            // each struct or union once, by itself, and spells every field
            // from depth 0 with no outer cycle (`record_fields`). So the
            // fields start again at depth 0, with none of the cycle frames
            // from outside the record (a frame from outside could skip a
            // cycle that the header spells again in full, deeper than this
            // measured). Each record is checked once (`walk.records`): the
            // header spells a record met again, also one that reaches
            // itself (`struct Node { next : Ptr Node; }`), by its tag
            // without going into it, so this ends.
            walk.records.push(d);
            // The indices of the record's own stack are not those of the
            // stack outside, and its skips go back to frames inside the
            // record, so inside any walk around it: they are not reported
            // out (`walk.anchor`).
            let outer = std::mem::take(&mut walk.stack);
            let outer_anchor = walk.anchor.take();
            let mut found = None;
            for (name, fspan, t) in self.c_record_named_fields(d) {
                if let Some(mut bad) = self.export_bad_fun_ptr(&t, 0, walk, 0) {
                    bad.fields.insert(0, (d, name, fspan));
                    found = Some(bad);
                    break;
                }
            }
            walk.stack = outer;
            walk.anchor = outer_anchor;
            return found;
        }
        match self.prog.name(d) {
            "Foreign.FunPtr" if args.len() == 1 => {
                let f = &args[0].0;
                let key = self.ev().folded_key(f);
                if walk.passed.get(&key).is_some_and(|&d| d >= depth) {
                    return None;
                }
                let at = (key, format!("{:?}", walk.stack));
                if let Some(&(deepest, a)) = walk.passed_at.get(&at)
                    && deepest >= depth
                {
                    walk.anchor = Some(walk.anchor.map_or(a, |b| b.min(a)));
                    return None;
                }
                if !self.c_fun_type(f) {
                    return Some(found(false));
                }
                let shape = self.extern_shape(f);
                let start = walk.stack.len();
                let outer_anchor = walk.anchor.take();
                let bad = shape
                    .params
                    .iter()
                    .find_map(|(a, l)| self.export_bad_fun_ptr(a, *l, walk, depth + 1))
                    .or_else(|| self.export_bad_fun_ptr(&shape.result, shape.lvl, walk, depth + 1));
                let anchor = walk.anchor;
                walk.anchor = match (outer_anchor, anchor) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (a, b) => a.or(b),
                };
                if bad.is_none() && !self.out_of_fuel.get() {
                    match anchor {
                        Some(a) if a < start => {
                            let e = walk.passed_at.entry(at).or_insert((depth, a));
                            *e = (e.0.max(depth), e.1.min(a));
                        }
                        _ => {
                            let deepest = walk.passed.entry(at.0).or_insert(depth);
                            *deepest = (*deepest).max(depth);
                        }
                    }
                }
                bad
            }
            "Foreign.Ptr" | "Foreign.OwnedPtr" if args.len() == 1 => {
                walk.stack.push(None);
                let bad = self.export_bad_fun_ptr(&args[0].0, lvl, walk, depth + 1);
                walk.stack.pop();
                bad
            }
            "Foreign.CArray" if args.len() == 2 => {
                self.export_bad_fun_ptr(&args[1].0, lvl, walk, depth + 1)
            }
            name => {
                // A C type of `Foreign` (`CInt`) is a leaf: the header
                // spells it at once (`int`), so it spends no level.
                if name
                    .strip_prefix("Foreign.")
                    .is_some_and(|n| foreign_c_name(n).is_some())
                {
                    return None;
                }
                let field = self.wrapped_field(d, &args)?;
                // A type that holds a pointer to itself (`data L { MkL (Ptr
                // L); }`, `data Node a { MkNode (Ptr (Node a)); }`) is
                // checked where it was first met: the same data type with
                // the same arguments, after evaluation, again. Only through
                // a pointer: the header spells the pointer at the repeat as
                // `void *`, but not a function pointer. Polymorphic
                // recursion (`data T a { MkT (Ptr (T (List a))); }`) never
                // meets the same instance again; it reaches
                // `EXPORT_TYPE_DEPTH` and is E1277, failing closed.
                //
                // The skip goes back to the deepest frame of the same key
                // with a pointer after it (`anchor`): there is one exactly
                // when the first frame of the key has a pointer after it.
                // The deepest one tells the memo of function pointer types
                // the least of the stack this skip depends on.
                let key = self.ev().data_key(d, &args);
                let mut pointer = false;
                let mut anchor = None;
                for (i, s) in walk.stack.iter().enumerate().rev() {
                    match s {
                        None => pointer = true,
                        Some(k) if pointer && *k == key => {
                            anchor = Some(i);
                            break;
                        }
                        Some(_) => {}
                    }
                }
                if let Some(i) = anchor {
                    walk.anchor = Some(walk.anchor.map_or(i, |a| a.min(i)));
                    return None;
                }
                walk.stack.push(Some(key));
                let bad = self.export_bad_fun_ptr(&field, lvl, walk, depth + 1);
                walk.stack.pop();
                bad
            }
        }
    }

    /// The one run-time field of the data type `d` applied to `args`, when
    /// it has one constructor with one run-time field.
    fn wrapped_field(&self, d: GName, args: &[(Val, Icit)]) -> Option<Val> {
        let Global::Data { cons, nparams, .. } = self.prog.get(d).clone() else {
            return None;
        };
        if cons.len() != 1 {
            return None;
        }
        let mut v = self.ev().eval(&Vec::new(), self.prog.type_of(cons[0])?);
        for (a, _) in args.iter().take(nparams) {
            match self.whnf(&v) {
                Val::Pi(_, _, _, _, clo) => v = self.ev().inst(&clo, a.clone()),
                _ => return None,
            }
        }
        let mut fields = Vec::new();
        let mut l = 0;
        while let Val::Pi(_, m, _, a, clo) = self.whnf(&v) {
            if m != Mult::Zero {
                fields.push((*a).clone());
            }
            v = self.ev().inst(&clo, Val::var(l));
            l += 1;
        }
        match fields.len() {
            1 => fields.pop(),
            _ => None,
        }
    }

    /// The parameters and result of a function called through the
    /// boundary, and the variadic part.
    ///
    /// `export`: the function is exported to C (`check_exports`), for the
    /// wording. Returns whether no error was reported.
    fn check_extern_call(
        &self,
        span: Span,
        abi: Abi,
        shape: &ExternShape,
        variadic: Option<usize>,
        export: bool,
    ) -> bool {
        let bad = self
            .extern_call_bad(abi, shape)
            .map(|(v, l)| self.show_val(span, l, &v));
        if let Some(t) = bad {
            let what = if abi == Abi::C { "C" } else { "the runtime" };
            self.report(
                self.error(
                    "E1270",
                    span,
                    format!("`{t}` cannot be passed to or from {what}"),
                )
                .with_note(if export {
                    "exported functions take and return `Int`, `UInt`, `Float`, `Char`, `Bool`, \
                     the C types of `Foreign`, types wrapping one of them, and the structs, \
                     unions and enums of extern blocks (and `()` as a result)"
                } else if abi == Abi::C {
                    "extern functions take and return `Int`, `UInt`, `Float`, `Char`, `Bool`, \
                     the C types of `Foreign`, types wrapping one of them, and the structs, \
                     unions and enums of extern blocks (and `()` as a result)"
                } else {
                    "runtime functions take and return `Int`, `UInt`, `Float`, `Char`, `Bool`, \
                     `String`, `Handle`, the C types of `Foreign` and types wrapping one of them \
                     (and `()` as a result), and take functions and actions"
                }),
            );
            return false;
        }
        // The variadic part: the types after the default argument
        // promotions (spec-v0.0.6.md §1.4).
        let Some(fixed) = variadic else {
            return true;
        };
        for (a, l) in shape.params.iter().skip(fixed) {
            let msg = match self.c_value(a, 0) {
                Some(CVal::Record(_)) => Some("structs and unions cannot be variadic arguments"),
                Some(CVal::Scalar(
                    "Foreign.CFloat" | "Foreign.CChar" | "Foreign.CUChar" | "Foreign.CShort"
                    | "Foreign.CUShort" | "Foreign.CBool",
                )) => Some("a variadic argument is promoted"),
                _ => None,
            };
            if let Some(m) = msg {
                self.report(
                    self.error(
                        "E1273",
                        span,
                        format!(
                            "`{}` cannot be a variadic argument: {m}",
                            self.show_val(span, *l, a)
                        ),
                    )
                    .with_help(
                        "pass `CDouble` for `CFloat` and `CInt` for the smaller integers \
                         (C promotes them), and a pointer for a struct",
                    ),
                );
                return false;
            }
        }
        true
    }

    /// The C type of a value of type `ty`, for the fields of structs and
    /// the boundary (spec-v0.0.6.md §1.3).
    fn c_value(&self, ty: &Val, depth: u32) -> Option<CVal> {
        if depth > 8 {
            return None;
        }
        match self.whnf(ty) {
            Val::Neutral(Head::Global(g), sp) if sp.is_empty() => match self.prog.prim_of(g) {
                Some(Prim::Int) => Some(CVal::Scalar("Int")),
                Some(Prim::UInt) => Some(CVal::Scalar("UInt")),
                Some(Prim::Float) => Some(CVal::Scalar("Float")),
                Some(Prim::Char) => Some(CVal::Scalar("Char")),
                _ => None,
            },
            Val::Data(d, args) => {
                if Some(d) == self.prog.builtins.bool_ {
                    return Some(CVal::Scalar("Bool"));
                }
                if self.prog.c_records.contains_key(&d) {
                    return Some(CVal::Record(d));
                }
                let name = self.prog.name(d);
                if name == "Foreign.CArray" && args.len() == 2 {
                    let n_ok = matches!(self.whnf(&args[0].0), Val::Lit(Lit::Int(n)) if n >= 0);
                    return (n_ok && self.c_value(&args[1].0, depth + 1).is_some())
                        .then_some(CVal::Array);
                }
                if let Some(n) = FOREIGN_SCALARS.iter().find(|n| **n == name) {
                    return Some(CVal::Scalar(n));
                }
                let Global::Data { cons, nparams, .. } = self.prog.get(d).clone() else {
                    return None;
                };
                if cons.len() != 1 {
                    return None;
                }
                let mut v = self.ev().eval(&Vec::new(), self.prog.type_of(cons[0])?);
                for (a, _) in args.iter().take(nparams) {
                    match self.whnf(&v) {
                        Val::Pi(_, _, _, _, clo) => v = self.ev().inst(&clo, a.clone()),
                        _ => return None,
                    }
                }
                let mut fields = Vec::new();
                let mut l = 0;
                while let Val::Pi(_, m, _, a, clo) = self.whnf(&v) {
                    if m != Mult::Zero {
                        fields.push(a);
                    }
                    v = self.ev().inst(&clo, Val::var(l));
                    l += 1;
                }
                match fields.as_slice() {
                    [f] => match self.c_value(f, depth + 1)? {
                        CVal::Scalar(s) => Some(CVal::Scalar(s)),
                        _ => None,
                    },
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The fields of the structs and unions of extern blocks have C types,
    /// and a struct does not contain itself.
    fn check_c_records(&self) {
        let mut recs: Vec<(GName, CRecord)> = self
            .prog
            .c_records
            .iter()
            .map(|(g, r)| (*g, r.clone()))
            .collect();
        recs.sort_by_key(|(g, _)| g.0);
        for (g, r) in &recs {
            let fields = self.c_record_named_fields(*g);
            let sname = self.prog.short_name(*g).to_string();
            let before = self.diags.borrow().len();
            if r.fields.is_empty() {
                let what = if r.union { "union" } else { "struct" };
                self.report(
                    self.error("E1272", r.span, format!("the {what} `{sname}` has no fields"))
                        .with_help(format!(
                            "declare a type that is only used through pointers as opaque: `type {sname}`"
                        )),
                );
            }
            for (fname, fsp, t) in &fields {
                let what = if r.union { "member" } else { "field" };
                match self.c_value(t, 0) {
                    None => self.report(
                        self.error(
                            "E1272",
                            *fsp,
                            format!(
                                "the {what} `{fname}` of `{sname}` cannot have type `{}`",
                                self.show_val(*fsp, 0, t)
                            ),
                        )
                        .with_note(
                            "the fields of structs and unions have C types: the scalars of the \
                             boundary, enums, structs, unions and `CArray n T`",
                        ),
                    ),
                    // Values in memory need `Storable`, which `Bool` and
                    // `Char` do not have (their C size is not fixed).
                    Some(CVal::Scalar(s @ ("Bool" | "Char"))) => self.report(
                        self.error(
                            "E1272",
                            *fsp,
                            format!("the {what} `{fname}` of `{sname}` cannot have type `{s}`"),
                        )
                        .with_help(if s == "Bool" {
                            "use `CBool` (C's `bool`)"
                        } else {
                            "use `CUInt` (C's `char32_t`) or `CChar`"
                        }),
                    ),
                    Some(CVal::Record(_) | CVal::Array)
                        if self.record_in(t).is_some_and(|inner| {
                            self.record_contains(inner, *g, &mut Vec::new())
                        }) =>
                    {
                        self.report(
                            self.error(
                                "E1272",
                                *fsp,
                                format!("`{sname}` contains itself through the {what} `{fname}`"),
                            )
                            .with_help("use a pointer (`Ptr`)"),
                        );
                    }
                    _ => {}
                }
            }
            if self.diags.borrow().len() > before {
                self.muted.borrow_mut().push(r.span);
            }
        }
    }

    /// The types of the fields of a struct (the constructor's arguments) or
    /// the members of a union (from `U.m : Ptr U -> Ptr M`).
    pub(crate) fn c_record_fields(&self, g: GName) -> Vec<Val> {
        self.c_record_named_fields(g)
            .into_iter()
            .map(|(_, _, t)| t)
            .collect()
    }

    /// The fields of a struct or the members of a union with their names
    /// and places ([`Self::c_record_fields`]). Each name travels with its
    /// type, so a union member whose type cannot be read, and is left
    /// out, does not shift the names of those after it.
    pub(crate) fn c_record_named_fields(&self, g: GName) -> Vec<(String, Span, Val)> {
        let Some(r) = self.prog.c_records.get(&g) else {
            return Vec::new();
        };
        if r.union {
            return pair_named(&r.fields, &r.members, |m| {
                let ty = self.global_type(*m)?;
                let Val::Pi(_, _, _, _, clo) = self.whnf(&ty) else {
                    return None;
                };
                match self.whnf(&self.ev().inst(&clo, Val::var(0))) {
                    Val::Data(_, args) => args.first().map(|a| a.0.clone()),
                    _ => None,
                }
            });
        }
        let Global::Data { cons, .. } = self.prog.get(g) else {
            return Vec::new();
        };
        let Some(mut v) = cons.first().and_then(|c| self.global_type(*c)) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut l = 0;
        while let Val::Pi(_, _, _, a, clo) = self.whnf(&v) {
            out.push((*a).clone());
            v = self.ev().inst(&clo, Val::var(l));
            l += 1;
        }
        r.fields
            .iter()
            .zip(out)
            .map(|((n, sp), t)| (n.clone(), *sp, t))
            .collect()
    }

    /// Whether record `r` contains record `target` by value.
    fn record_contains(&self, r: GName, target: GName, seen: &mut Vec<GName>) -> bool {
        if r == target {
            return true;
        }
        if seen.contains(&r) {
            return false;
        }
        seen.push(r);
        self.c_record_fields(r).iter().any(|t| {
            self.record_in(t)
                .is_some_and(|d| self.record_contains(d, target, seen))
        })
    }

    /// The struct or union that a field of type `t` holds (in arrays too).
    fn record_in(&self, t: &Val) -> Option<GName> {
        let mut t = t.clone();
        loop {
            match self.whnf(&t) {
                Val::Data(d, args) if self.prog.name(d) == "Foreign.CArray" && args.len() == 2 => {
                    t = args[1].0.clone();
                }
                Val::Data(d, _) if self.prog.c_records.contains_key(&d) => return Some(d),
                _ => return None,
            }
        }
    }

    /// Whether a value of type `ty` is passed as one scalar: a number, a
    /// character, `Bool`, a `String` or a `Handle` (runtime convention
    /// only), or a data type with one constructor and one run-time field of
    /// such a type.
    fn extern_scalar(&self, ty: &Val, abi: Abi, depth: u32) -> bool {
        match self.whnf(ty) {
            Val::Neutral(Head::Global(g), sp) if sp.is_empty() => match self.prog.prim_of(g) {
                Some(Prim::Int | Prim::UInt | Prim::Float | Prim::Char) => true,
                Some(Prim::String | Prim::Handle) => abi == Abi::Cirka,
                _ => false,
            },
            Val::Data(d, args) => {
                if Some(d) == self.prog.builtins.bool_ {
                    return true;
                }
                let Global::Data { cons, nparams, .. } = self.prog.get(d).clone() else {
                    return false;
                };
                if cons.len() != 1 || depth > 8 {
                    return false;
                }
                let Some(cty) = self.prog.type_of(cons[0]) else {
                    return false;
                };
                let mut v = self.ev().eval(&Vec::new(), cty);
                for (a, _) in args.iter().take(nparams) {
                    match self.whnf(&v) {
                        Val::Pi(_, _, _, _, clo) => v = self.ev().inst(&clo, a.clone()),
                        _ => return false,
                    }
                }
                let mut fields = Vec::new();
                let mut l = 0;
                while let Val::Pi(_, m, _, a, clo) = self.whnf(&v) {
                    if m != Mult::Zero {
                        fields.push(a);
                    }
                    v = self.ev().inst(&clo, Val::var(l));
                    l += 1;
                }
                fields.len() == 1 && self.extern_scalar(&fields[0], abi, depth + 1)
            }
            _ => false,
        }
    }

    /// Whether a value of type `ty` received from C could break an
    /// invariant (spec-v0.1.1.md §1.2, E1275): a data type wrapping one
    /// value whose constructor also has erased fields (proofs about it) or
    /// refines its field, at any depth of wrapping.
    fn forgeable_wrapper(&self, ty: &Val, depth: u32) -> bool {
        if depth > 8 {
            return false;
        }
        let Val::Data(d, args) = self.whnf(ty) else {
            return false;
        };
        if Some(d) == self.prog.builtins.bool_ || self.prog.c_records.contains_key(&d) {
            return false;
        }
        let Global::Data { cons, nparams, .. } = self.prog.get(d).clone() else {
            return false;
        };
        if cons.len() != 1 {
            return false;
        }
        let Some(cty) = self.prog.type_of(cons[0]) else {
            return false;
        };
        let mut v = self.ev().eval(&Vec::new(), cty);
        for (a, _) in args.iter().take(nparams) {
            match self.whnf(&v) {
                Val::Pi(_, _, _, _, clo) => v = self.ev().inst(&clo, a.clone()),
                _ => return false,
            }
        }
        let mut erased = false;
        let mut field = None;
        let mut l = 0;
        while let Val::Pi(_, m, _, a, clo) = self.whnf(&v) {
            if m == Mult::Zero {
                erased = true;
            } else {
                field = Some(a);
            }
            v = self.ev().inst(&clo, Val::var(l));
            l += 1;
        }
        match field {
            Some(f) => {
                erased
                    || !self.ev().refinements(&f).0.is_empty()
                    || self.forgeable_wrapper(&f, depth + 1)
            }
            None => erased,
        }
    }

    /// Whether a parameter of type `ty` is a callback that the runtime
    /// convention passes as its closure (spec-v0.0.5.md §2.1): a function
    /// or an action.
    fn extern_callback(&self, ty: &Val) -> bool {
        match self.whnf(ty) {
            Val::Pi(_, _, Icit::Expl, _, _) => true,
            Val::Neutral(Head::Global(h), sp) => {
                sp.len() == 1
                    && (Some(h) == self.prog.builtins.io || Some(h) == self.prog.builtins.io1)
            }
            _ => false,
        }
    }

    /// A type alias of an extern block, `T : Type; T = t` (a definition
    /// with an upper-case name, which only extern blocks declare).
    fn is_type_alias(&self, d: &rast::Def) -> bool {
        matches!(d.sig.kind, rast::ExprKind::Type)
            && matches!(d.clauses.as_slice(), [c] if c.pats.is_empty())
            && self
                .prog
                .short_name(d.name)
                .starts_with(|c: char| c.is_ascii_uppercase())
    }

    fn def_sig(&mut self, d: &rast::Def) {
        self.begin(self.prog.name(d.name).to_string());
        // The owner of the uses of functions without a type (E1123).
        self.sig_owner.set(Some(d.name));
        let mut cx = Cxt::default();
        let tt = self.check_type(&mut cx, &d.sig);
        self.solve_pending(true);
        self.sig_owner.set(None);
        let ty = self.zonk(0, &tt);
        let short = self.prog.short_name(d.name).to_string();
        self.check_shared_type(
            &ty,
            d.sig.span,
            &format!("`{short}`"),
            &short,
            "a top-level value is shared by all its uses",
        );
        self.prog.globals[d.name.0 as usize] = Global::Def { ty, body: None };
    }

    /// The type of a function with the refinements of its result removed,
    /// also those written through a type alias (BUG-0082): `(x : A) -> {r
    /// : B | q}` is `(x : A) -> B`. A term at level `lvl`.
    fn unrefined_result(&self, lvl: u32, ty: &Val) -> Term {
        let ev = self.ev();
        let t = ev.refinements(ty).1;
        match ev.unalias(&t).as_ref() {
            Val::Pi(x, m, i, a, c) => Term::Pi(
                x.clone(),
                *m,
                *i,
                Rc::new(ev.quote(lvl, a)),
                Rc::new(self.unrefined_result(lvl + 1, &ev.inst(c, Val::var(lvl)))),
            ),
            _ => ev.quote(lvl, &t),
        }
    }

    fn def_body(&mut self, d: &rast::Def) {
        let name = self.prog.name(d.name).to_string();
        self.begin(name.clone());
        let Global::Def { ty, .. } = self.prog.get(d.name).clone() else {
            return;
        };
        if let Some(t) = d.totality {
            self.prog.totality.insert(d.name, t);
        }
        let before = self.error_count();
        let tv = self.ev().eval(&Vec::new(), &ty);
        self.type_def.set(self.is_universe_valued(0, &tv));
        // A trusted definition (spec-v0.0.5.md §4.2): its body is checked
        // against the result without its refinements, which are assumed.
        let body_ty = if d.trusted.is_some() {
            self.prog.trusted.insert(d.name);
            self.ev().eval(&Vec::new(), &self.unrefined_result(0, &tv))
        } else {
            tv.clone()
        };
        let mut cx = Cxt::default();
        self.partial
            .set(matches!(d.totality, Some((rast::Totality::Partial, _))));
        self.in_body.set(true);
        let body = self.elab_clauses(&mut cx, &name, &d.clauses, &body_ty, d.span);
        self.in_body.set(false);
        self.partial.set(false);
        self.def_measure(d, &tv);
        let body = self.finish(&cx, &body);
        let body = self.share_top(&mut cx, &ty, body);
        let body = if self.error_count() == before {
            self.insert_finalizers(&ty, body, d.span)
        } else {
            body
        };
        let after = self.error_count();
        self.define(d.name, ty, (after == before).then_some(body));
        if after == before {
            self.endless_refinements(d.name);
        }
        self.prog.order.push(d.name);
    }

    /// E1220 for a type alias whose refinements do not end (`t : Type; t =
    /// {x : t | p}`): refinements are found by unfolding type aliases, a
    /// layer at a time (BUG-0082), which would then not end. Its parameters
    /// are taken as variables. Such an alias is left as an error, which is
    /// not unfolded further.
    fn endless_refinements(&mut self, g: GName) {
        let Global::Def { ty, body: Some(_) } = self.prog.get(g).clone() else {
            return;
        };
        // A budget of its own: the fuel of the definition is left as it
        // is (an alias that unfolds to itself, `t = t`, runs out of it at
        // its uses, as before), and so is whether it stopped at the stack
        // budget (BUG-0069).
        let (fuel, out) = (self.fuel.get(), self.out_of_fuel.get());
        let stack = self.out_of_stack.get();
        self.fuel.set(10_000);
        self.out_of_fuel.set(false);
        self.out_of_stack.set(false);
        let endless = {
            let ev = self.ev();
            let mut t = ev.eval(&Vec::new(), &ty);
            let mut v = Val::Neutral(Head::Global(g), Vec::new());
            let mut lvl = 0;
            let sort = loop {
                match ev.whnf(t) {
                    Val::Pi(_, _, i, _, c) => {
                        v = ev.apply(v, Val::var(lvl), i);
                        t = ev.inst(&c, Val::var(lvl));
                        lvl += 1;
                    }
                    Val::Type | Val::LType => break true,
                    _ => break false,
                }
            };
            sort && ev.refinements(&v).0.len() == REFINEMENT_DEPTH && self.out_of_fuel.get()
        };
        self.fuel.set(fuel);
        self.out_of_fuel.set(out);
        self.out_of_stack.set(stack);
        if !endless {
            return;
        }
        // Also a chain of aliases that ends deeper than that (`t1 = {x : t0
        // | p}`, …, `t70 = {x : t69 | p}`): not told apart.
        let name = self.prog.short_name(g).to_string();
        self.report(
            self.error(
                "E1220",
                self.rp.info(g).span,
                format!("the refinements of `{name}` do not end within {REFINEMENT_DEPTH} layers"),
            )
            .with_note(format!(
                "unfolding `{name}` gives a refinement inside a refinement more than \
                 {REFINEMENT_DEPTH} times, as an alias whose refinement unfolds to the alias \
                 itself does without end"
            ))
            .with_help(format!(
                "write a base type in the refinement that does not unfold to `{name}`, or nest \
                 fewer refinements"
            )),
        );
        self.prog.globals[g.0 as usize] = Global::Def {
            ty,
            body: Some(Term::Error),
        };
    }

    /// Sets the definition of `g` to `body` (`None`: opaque, after an
    /// error), of type `ty`, with its height (`Program::heights`): one more
    /// than the greatest height of the definitions that `body` names, of
    /// those defined now.
    pub(super) fn define(&mut self, g: GName, ty: Term, body: Option<Term>) {
        let mut height = 0;
        if let Some(b) = &body {
            for_each_global(b, &mut |x| {
                if x != g {
                    height = height.max(self.prog.height(x));
                }
            });
            height += 1;
        }
        if let Some(h) = self.prog.heights.get_mut(g.0 as usize) {
            *h = height;
        }
        self.prog.globals[g.0 as usize] = Global::Def { ty, body };
    }
}

impl Elab<'_> {
    /// The `panic` primitive (for the missing cases of `partial`
    /// functions).
    fn panic_prim(&self) -> Option<GName> {
        self.prog
            .globals
            .iter()
            .position(|g| {
                matches!(
                    g,
                    Global::Prim {
                        prim: Prim::Panic,
                        ..
                    }
                )
            })
            .map(|i| GName(i as u32))
    }

    /// `rewrite p in e` (spec-v0.0.4.md §2.2): with `p : l = r`, the
    /// occurrences of `l` in the (normalized) goal are replaced by `r`, `e`
    /// is checked against the result, and `primRewrite` (erased: the
    /// identity) transports it back.
    fn elab_rewrite(
        &self,
        cx: &mut Cxt,
        p: &rast::Expr,
        body: &rast::Expr,
        ty: &Val,
        rig: Mult,
        span: Span,
    ) -> Term {
        let (Some(eq), Some(prim)) = (self.prog.builtins.equal, self.prog.builtins.rewrite) else {
            self.report(self.error("E1250", span, "`rewrite` needs the Prelude's `Equal`"));
            return Term::Error;
        };
        let (pt, pty) = self.infer(cx, p, Mult::Zero);
        let (pt, pty) = self.insert_implicits(cx, pt, pty, sp(p));
        let (a, l, r) = match self.whnf(&pty) {
            Val::Data(g, args) if g == eq && args.len() == 3 => {
                (args[0].0.clone(), args[1].0.clone(), args[2].0.clone())
            }
            Val::Error => return Term::Error,
            other => {
                self.report(
                    self.error(
                        "E1250",
                        sp(p),
                        if self.in_v2(sp(p)) {
                            "`rewrite` needs a proof of an equality `x === y`"
                        } else {
                            "`rewrite` needs a proof of an equality `x = y`"
                        },
                    )
                    .with_note(format!("its type is `{}`", self.show(sp(p), cx, &other))),
                );
                return Term::Error;
            }
        };
        let lvl = cx.lvl();
        let goal = self.ev().normalize_folded(lvl, ty);
        let lhs = self.ev().normalize_folded(lvl, &l);
        let (motive, found) = abstract_term(&goal, &lhs, 0);
        if !found {
            self.report(
                self.error("E1251", sp(p), "nothing to rewrite")
                    .with_note(format!(
                        "`{}` does not occur in the goal `{}`",
                        self.show(sp(p), cx, &l),
                        self.show(sp(p), cx, ty)
                    ))
                    .with_help(if self.in_v2(sp(p)) {
                        "`rewrite p { e }` with `p : x === y` replaces `x` by `y` in the goal"
                    } else {
                        "`rewrite p in e` with `p : x = y` replaces `x` by `y` in the goal"
                    }),
            );
            return Term::Error;
        }
        let mut env = cx.env.clone();
        env.push(r.clone());
        let goal2 = self.ev().eval(&env, &motive);
        let bt = self.check(cx, body, &goal2, rig);
        let at = self.quote(cx, &a);
        let lt = self.quote(cx, &l);
        let rt = self.quote(cx, &r);
        let pl = Term::Lam(
            "z".into(),
            Mult::Many,
            Icit::Expl,
            Rc::new(at.clone()),
            Rc::new(motive),
        );
        let app = |f: Term, x: Term, i: Icit| Term::App(Rc::new(f), Rc::new(x), i);
        let mut t = app(Term::Global(prim), at, Icit::Impl);
        for x in [pl, lt, rt, pt, bt] {
            t = app(t, x, Icit::Expl);
        }
        t
    }

    /// Checking against a refinement type `{x : A | p}` (`subsetOf A p`,
    /// spec-v0.0.4.md §3): checks against `A` and marks the value with
    /// `primRefine {A} p site`, whose obligation `p e` the verifier
    /// (`cirkalang-check`) discharges. Erased at run time.
    fn check_refined(&self, cx: &mut Cxt, e: &rast::Expr, ty: &Val, rig: Mult) -> Option<Term> {
        // Branches are checked against the refinement one by one, each
        // under what its path has learnt.
        if matches!(
            e.kind,
            ExprKind::If(..)
                | ExprKind::Case(..)
                | ExprKind::Let(..)
                | ExprKind::With(..)
                | ExprKind::Rewrite(..)
        ) {
            return None;
        }
        let prim = self.prog.builtins.refine?;
        // Also written through a type alias (BUG-0082).
        let Some((a, p)) = self.ev().refinement(ty) else {
            // A type whose refinements could not be followed (a chain of
            // them too deep for the stack) is reported, not left unmarked.
            self.check_fuel(sp(e));
            return None;
        };
        // The erased argument of an application (BUG-0075): the marks of
        // every layer of its refinement are checked before the
        // application, the value under them being the argument too.
        let direct = if rig == Mult::Zero {
            self.direct_now.get()
        } else {
            None
        };
        self.direct_arg.set(direct);
        let body = self.check(cx, e, &a, rig);
        self.direct_arg.set(None);
        let erased = self.never_runs(rig, direct);
        let site = self.refine_site(sp(e), false, None, erased, direct.is_some());
        Some(self.refine_mark(cx, prim, &a, &p, site, body))
    }

    /// Whether the check of a mark made now at multiplicity `rig` never
    /// runs ([`RefineSite::erased`]): in a type, an erased value or a
    /// definition that is a type (which lowering leaves out), unless it is
    /// the erased argument of an application that runs (`direct` =
    /// `Some(true)`), checked before the application.
    fn never_runs(&self, rig: Mult, direct: Option<bool>) -> bool {
        direct != Some(true) && (rig == Mult::Zero || self.at_zero_mult() || self.type_def.get())
    }

    /// A new refinement site (`Program::refine_sites`) in the definition
    /// being elaborated.
    fn refine_site(
        &self,
        span: Span,
        precondition: bool,
        callee: Option<String>,
        erased: bool,
        hoist: bool,
    ) -> usize {
        let mut sites = self.sites.borrow_mut();
        sites.push(RefineSite {
            span,
            def: self.current.borrow().clone(),
            precondition,
            callee,
            erased,
            hoist,
            coerced: None,
        });
        sites.len() - 1
    }

    /// A new refinement site of a coerced function value (a mark of its
    /// wrapper, `coerce.rs`).
    fn coerced_site(&self, span: Span, erased: bool, coerced: Coerced) -> usize {
        let mut sites = self.sites.borrow_mut();
        sites.push(RefineSite {
            span,
            def: self.current.borrow().clone(),
            precondition: false,
            callee: None,
            erased,
            hoist: false,
            coerced: Some(coerced),
        });
        sites.len() - 1
    }

    /// `primRefine {a} p site body`: `body`, whose obligation `p body` the
    /// verifier discharges at `site`.
    fn refine_mark(
        &self,
        cx: &Cxt,
        prim: GName,
        a: &Val,
        p: &Val,
        site: usize,
        body: Term,
    ) -> Term {
        self.refine_mark_at(cx.lvl(), prim, a, p, site, body)
    }

    /// [`Elab::refine_mark`] at level `lvl`.
    fn refine_mark_at(
        &self,
        lvl: u32,
        prim: GName,
        a: &Val,
        p: &Val,
        site: usize,
        body: Term,
    ) -> Term {
        let ev = self.ev();
        let (at, pt) = (ev.quote(lvl, a), ev.quote(lvl, p));
        let app = |f: Term, x: Term, i: Icit| Term::App(Rc::new(f), Rc::new(x), i);
        let mut t = app(Term::Global(prim), at, Icit::Impl);
        for x in [pt, Term::Lit(Lit::Int(site as i64)), body] {
            t = app(t, x, Icit::Expl);
        }
        t
    }

    /// The predicate `p` of a precondition: an erased implicit parameter
    /// whose type is `{u : () | p}` (`subsetOf () p`, not reduced), which
    /// `requires` declares in the v2 syntax (12-cirkalang.md §9.1).
    fn precondition(&self, dom: &Val) -> Option<Val> {
        let b = &self.prog.builtins;
        b.refine?;
        b.mk_unit?;
        self.ev().precondition(Mult::Zero, Icit::Impl, dom)
    }

    /// The help of a mismatch of two function types that differ in a
    /// precondition (FEAT-0306): the lambda that gives the function at
    /// `span` its parameters, worded in the syntax of its file.
    fn precondition_help(&self, pd: &PreconditionDiff, span: Span) -> String {
        let v2 = self.in_v2(span);
        let lambda = |ps: &[String], f: &str| {
            let sep = if v2 { ", " } else { " " };
            format!("\\{} => {f} {}", ps.join(sep), ps.join(" "))
        };
        // The function as written, without its parentheses, and as the
        // head of an application.
        let (shown, head) = match self.snippet(span) {
            Some(s) => {
                let s = if parenthesized(s) {
                    &s[1..s.len() - 1]
                } else {
                    s
                };
                let head = if applies_as_head(s) {
                    s.to_string()
                } else {
                    format!("({s})")
                };
                (format!("`{s}`"), head)
            }
            None => ("the function".to_string(), "f".to_string()),
        };
        match (&pd.expected, &pd.actual) {
            // The function applied to fewer arguments than its
            // precondition names (`map (safeDiv 10) ds`).
            (None, Some(p)) if !pd.before.is_empty() => {
                let names: Vec<String> = pd.before.iter().map(|x| format!("`{x}`")).collect();
                let (who, verb, them) = match names.as_slice() {
                    [x] => (x.clone(), "is", x.clone()),
                    [init @ .., last] => (
                        format!("{} and {last}", init.join(", ")),
                        "are",
                        "them".to_string(),
                    ),
                    [] => (String::new(), "is", String::new()),
                };
                format!(
                    "{shown} is a value only once {who}, which its precondition `{p}` names, \
                     {verb} given: take {them} with a lambda, `{}` (12-cirkalang.md §9.1)",
                    lambda(&pd.before, &head)
                )
            }
            (Some(q), Some(p)) => format!(
                "{shown} requires `{p}` where `{q}` is expected: a function value carries its \
                 precondition in its type; take the parameters with a lambda, `{}`",
                lambda(&pd.all, &head)
            ),
            (Some(q), None) => format!(
                "{shown} has no precondition where `{q}` is expected: a function value carries \
                 its precondition in its type; take the parameters with a lambda, `{}`",
                lambda(&pd.all, &head)
            ),
            _ => "a function with a precondition is a value only once the parameters that the \
                  precondition names are given: take them with a lambda (12-cirkalang.md §9.1)"
                .to_string(),
        }
    }

    /// Whether two function types differ first in a precondition
    /// ([`Elab::precondition`]): their parameters, in order, are the same
    /// (or not known yet) up to one that is a precondition on one side
    /// only, or two different preconditions. Then the function is used as
    /// a value without the parameters that its precondition names, and the
    /// help is the lambda that gives them (FEAT-0305). The preconditions
    /// are printed for a diagnostic at `at`.
    fn precondition_differs(
        &self,
        cx: &Cxt,
        expected: &Val,
        actual: &Val,
        at: Span,
    ) -> Option<PreconditionDiff> {
        let ev = self.ev();
        let n = self.notation(at);
        // Two types that may be the same: equal, or not known yet.
        let same = |lvl: u32, a: &Val, b: &Val| {
            let (a, b) = (ev.normalize(lvl, a), ev.normalize(lvl, b));
            mentions_metas(&a) || mentions_metas(&b) || term_eq(&a, &b)
        };
        let pre = |v: &Val| match v {
            Val::Pi(_, Mult::Zero, Icit::Impl, dom, _) => self.precondition(dom),
            _ => None,
        };
        let (mut e, mut a) = (self.whnf(expected), self.whnf(actual));
        if !matches!((&e, &a), (Val::Pi(..), Val::Pi(..))) {
            return None;
        }
        let mut lvl = cx.lvl();
        // The names of the binders gone under, on each side, and the
        // explicit ones of `actual`.
        let (mut names_e, mut names_a) = (cx.names.clone(), cx.names.clone());
        let mut before = Vec::new();
        loop {
            let (p, q) = (pre(&e), pre(&a));
            let differ = match (&p, &q) {
                (Some(p), Some(q)) => !same(lvl, p, q),
                (None, None) => false,
                _ => true,
            };
            if differ {
                // The predicate `\u => p` of a precondition, shown as `p`.
                let show = |names: &mut Vec<Name>, v: &Val| match ev.quote(lvl, v) {
                    Term::Lam(u, _, _, _, body) => {
                        names.push(u);
                        print_term(&self.prog, names, &body, n)
                    }
                    t => print_term(&self.prog, names, &t, n),
                };
                // All the explicit parameters of `actual`.
                let mut all = before.clone();
                let (mut t, mut l) = (a.clone(), lvl);
                while let Val::Pi(x, _, i, _, c) = t {
                    if i == Icit::Expl {
                        all.push(x);
                    }
                    t = self.whnf(&ev.inst(&c, Val::var(l)));
                    l += 1;
                }
                return Some(PreconditionDiff {
                    expected: p.map(|p| show(&mut names_e, &p)),
                    actual: q.map(|q| show(&mut names_a, &q)),
                    before: lambda_names(&before),
                    all: lambda_names(&all),
                });
            }
            match (&e, &a) {
                (Val::Pi(x1, m1, i1, d1, c1), Val::Pi(x2, m2, i2, d2, c2))
                    if m1 == m2 && i1 == i2 && same(lvl, d1, d2) =>
                {
                    names_e.push(x1.clone());
                    names_a.push(x2.clone());
                    if *i2 == Icit::Expl {
                        before.push(x2.clone());
                    }
                    let x = Val::var(lvl);
                    (e, a) = (
                        self.whnf(&ev.inst(c1, x.clone())),
                        self.whnf(&ev.inst(c2, x)),
                    );
                    lvl += 1;
                }
                _ => return None,
            }
        }
    }

    /// The proof of the precondition `p` of the function `t` applies,
    /// at the application `span`: `primRefine {()} p site ()`, an
    /// obligation like that of a refinement, which names the function
    /// when it is known ([`RefineSite::callee`]). It is an erased argument
    /// of the application, checked before it where it runs
    /// ([`RefineSite::hoist`]): not in a type, an erased value or a
    /// definition that is a type, unless in the predicate of a check that
    /// runs.
    fn prove_precondition(&self, cx: &Cxt, t: &Term, p: &Val, span: Span) -> Term {
        let b = &self.prog.builtins;
        let (Some(prim), Some(unit), Some(mk)) = (b.refine, b.unit, b.mk_unit) else {
            return Term::Error;
        };
        // The head of the application and the number of its arguments:
        // the parameter is the head's when its type, as declared, has more
        // parameters (not when it comes from the result, `id clamp 5 1 3`).
        let (mut h, mut n) = (t, 0);
        while let Term::App(f, _, _) = h {
            h = f;
            n += 1;
        }
        let callee = match h {
            Term::Global(g) => {
                let mut params = 0;
                let mut ty = self.prog.type_of(*g);
                while let Some(Term::Pi(_, _, _, _, c)) = ty {
                    params += 1;
                    ty = Some(c);
                }
                (n < params).then(|| self.prog.name(*g).to_string())
            }
            _ => None,
        };
        let erased = self.never_runs(Mult::Many, None);
        let site = self.refine_site(span, true, callee, erased, true);
        let a = Val::Data(unit, Vec::new());
        self.refine_mark(cx, prim, &a, p, site, Term::Global(mk))
    }

    /// `with e of alts` (spec-v0.0.4.md §2.3): a match on `e` whose
    /// occurrences in the goal are abstracted, so that each alternative's
    /// goal mentions its pattern. Elaborated as `(\z => case z of alts) e`.
    fn elab_with(
        &self,
        cx: &mut Cxt,
        s: &rast::Expr,
        alts: &[rast::Alt],
        ty: &Val,
        rig: Mult,
        span: Span,
    ) -> Term {
        let (st, sty) = self.infer(cx, s, rig.times(Mult::Many));
        let (st, sty) = self.insert_implicits(cx, st, sty, sp(s));
        if self.univ_of(cx, &sty) == Univ::LType {
            self.report(
                self.error("E1252", sp(s), "`with` needs a shareable value")
                    .with_note(format!(
                        "its type `{}` is linear",
                        self.show(sp(s), cx, &sty)
                    ))
                    .with_help(if self.in_v2(sp(s)) {
                        "use `match` for linear values"
                    } else {
                        "use `case` for linear values"
                    }),
            );
            return Term::Error;
        }
        let lvl = cx.lvl();
        let goal = self.ev().normalize_folded(lvl, ty);
        let sv = self.eval(cx, &st);
        let scrut = self.ev().normalize_folded(lvl, &sv);
        let (motive, _) = abstract_term(&goal, &scrut, 0);
        let at = self.quote(cx, &sty);
        let l = self.push(cx, "with$", Mult::Many, &sty, None, sp(s), None);
        let mut ci = ClauseInfo {
            what: MatchKind::Case,
            used: vec![false; alts.len()],
            spans: alts.iter().map(|a| a.pat.span).collect(),
            top: vec![l],
            span,
            split: None,
        };
        let rows = alts
            .iter()
            .enumerate()
            .map(|(i, a)| Row {
                pats: vec![(l, self.desugar_pat(&a.pat))],
                binds: Vec::new(),
                rhs: &a.rhs,
                clause: i,
            })
            .collect();
        let body = self.compile(cx, rows, &motive, rig, &mut ci);
        self.warn_unused(&ci);
        self.pop(cx, false);
        Term::App(
            Rc::new(Term::Lam(
                "with$".into(),
                Mult::Many,
                Icit::Expl,
                Rc::new(at),
                Rc::new(body),
            )),
            Rc::new(st),
            Icit::Expl,
        )
    }

    /// Elaborates the `decreasing` measure of a definition (spec-v0.0.4.md
    /// §1.3) in the context of its parameters: the variables of the clause
    /// that are bound directly to a parameter are in scope.
    fn def_measure(&mut self, d: &rast::Def, ty: &Val) {
        let mut ms = d
            .clauses
            .iter()
            .filter_map(|c| c.measure.as_ref().map(|m| (c, m)));
        let Some((clause, m)) = ms.next() else {
            return;
        };
        for (_, m2) in ms {
            self.report(
                self.error(
                    "E1005",
                    sp(m2),
                    "a function has at most one `decreasing` measure",
                )
                .with_help("give one measure for the whole function"),
            );
        }
        let n = clause.pats.len();
        let mut cx = Cxt::default();
        let mut t = ty.clone();
        let mut col = 0;
        let mut nparams = 0;
        while col < n {
            let Val::Pi(x, mult, i, a, c) = self.whnf(&t) else {
                return;
            };
            let src = if i == Icit::Expl {
                let p = &clause.pats[col];
                col += 1;
                match &p.kind {
                    PatKind::Var(v) => Some(v.clone()),
                    _ => None,
                }
            } else {
                None
            };
            let l = self.push(&mut cx, &x, mult, &a, None, sp(m), src.as_deref());
            t = self.ev().inst(&c, Val::var(l));
            nparams += 1;
        }
        let before = self.error_count();
        let (tm, mty) = self.infer(&mut cx, m, Mult::Zero);
        let tm = self.finish(&cx, &tm);
        if self.error_count() != before {
            return;
        }
        let nat = match self.whnf(&mty) {
            Val::Neutral(Head::Global(g), sp)
                if sp.is_empty() && Some(g) == self.prog.builtins.int =>
            {
                false
            }
            Val::Data(g, ps) if ps.is_empty() && Some(g) == self.prog.builtins.nat => true,
            other => {
                let cx0 = cx.clone();
                self.report(
                    self.error("E0502", sp(m), "a measure must be an `Int` or a `Nat`")
                        .with_note(format!("its type is `{}`", self.show(sp(m), &cx0, &other))),
                );
                return;
            }
        };
        self.prog.measures.insert(
            d.name,
            Measure {
                term: tm,
                nparams,
                nat,
                span: sp(m),
            },
        );
    }
}

/// Whether `t` may mention a meta (a match is taken to).
fn mentions_metas(t: &Term) -> bool {
    match t {
        Term::Meta(_) | Term::InsertedMeta(..) => true,
        Term::Pi(_, _, _, a, b) | Term::Lam(_, _, _, a, b) | Term::App(a, b, _) => {
            mentions_metas(a) || mentions_metas(b)
        }
        Term::Let(_, _, a, v, b) => mentions_metas(a) || mentions_metas(v) || mentions_metas(b),
        Term::Case(_) => true,
        _ => false,
    }
}

/// Whether a term contains `Error`.
fn mentions_error(t: &Term) -> bool {
    match t {
        Term::Error => true,
        Term::Pi(_, _, _, a, b) | Term::Lam(_, _, _, a, b) | Term::App(a, b, _) => {
            mentions_error(a) || mentions_error(b)
        }
        Term::Let(_, _, a, b, c) => mentions_error(a) || mentions_error(b) || mentions_error(c),
        Term::Case(c) => {
            mentions_error(&c.scrut)
                || c.alts.iter().any(|a| match a {
                    Alt::Con { body, .. } | Alt::Lit { body, .. } => mentions_error(body),
                })
                || c.default.as_ref().is_some_and(mentions_error)
        }
        _ => false,
    }
}

/// `t` (in a context Γ, under `depth` more binders) with the occurrences of
/// `e` (in Γ) replaced by a new variable `z` bound after Γ; the other
/// variables of Γ are shifted. Returns whether `e` occurred.
fn abstract_term(t: &Term, e: &Term, depth: u32) -> (Term, bool) {
    if term_eq(t, &shift(e, 0, depth)) {
        return (Term::Var(depth), true);
    }
    let rc = |x: &Rc<Term>, d: u32, f: &mut bool| {
        let (y, g) = abstract_term(x, e, d);
        *f |= g;
        Rc::new(y)
    };
    let mut found = false;
    let out = match t {
        Term::Var(i) if *i >= depth => Term::Var(i + 1),
        Term::Pi(x, m, i, a, b) => Term::Pi(
            x.clone(),
            *m,
            *i,
            rc(a, depth, &mut found),
            rc(b, depth + 1, &mut found),
        ),
        Term::Lam(x, m, i, a, b) => Term::Lam(
            x.clone(),
            *m,
            *i,
            rc(a, depth, &mut found),
            rc(b, depth + 1, &mut found),
        ),
        Term::App(f, a, i) => Term::App(rc(f, depth, &mut found), rc(a, depth, &mut found), *i),
        Term::Let(x, m, a, v, b) => Term::Let(
            x.clone(),
            *m,
            rc(a, depth, &mut found),
            rc(v, depth, &mut found),
            rc(b, depth + 1, &mut found),
        ),
        Term::Case(c) => {
            let (scrut, f1) = abstract_term(&c.scrut, e, depth);
            let (ret, f2) = abstract_term(&c.ret, e, depth);
            found |= f1 | f2;
            let alts = c
                .alts
                .iter()
                .map(|a| match a {
                    Alt::Con {
                        con,
                        fields,
                        refine,
                        body,
                    } => {
                        let mut fs = Vec::new();
                        for (k, (x, m, ty)) in fields.iter().enumerate() {
                            let (ty, f) = abstract_term(ty, e, depth + k as u32);
                            found |= f;
                            fs.push((x.clone(), *m, ty));
                        }
                        let d = depth + fields.len() as u32;
                        let (body, f) = abstract_term(body, e, d);
                        found |= f;
                        let refine = refine
                            .iter()
                            .map(|(v, t)| {
                                let v = if *v >= d { v + 1 } else { *v };
                                (v, abstract_term(t, e, d).0)
                            })
                            .collect();
                        Alt::Con {
                            con: *con,
                            fields: fs,
                            refine,
                            body,
                        }
                    }
                    Alt::Lit { lit, body } => {
                        let (body, f) = abstract_term(body, e, depth);
                        found |= f;
                        Alt::Lit {
                            lit: lit.clone(),
                            body,
                        }
                    }
                })
                .collect();
            let default = c.default.as_ref().map(|d| {
                let (d, f) = abstract_term(d, e, depth);
                found |= f;
                d
            });
            Term::Case(Rc::new(Case {
                scrut,
                ret,
                alts,
                default,
            }))
        }
        other => other.clone(),
    };
    (out, found)
}

/// Whether the leading lambdas of `t` take a runtime argument (an erased
/// lambda disappears at runtime: its body is evaluated with the value
/// around it).
fn runtime_lam(t: &Term) -> bool {
    match t {
        Term::Lam(_, m, _, _, b) => *m != Mult::Zero || runtime_lam(b),
        _ => false,
    }
}

fn conv_mult(m: rast::Mult) -> Mult {
    match m {
        rast::Mult::Zero => Mult::Zero,
        rast::Mult::One => Mult::One,
        rast::Mult::Many => Mult::Many,
    }
}

/// The variables of a match on a tuple of variables that is compiled like
/// the clauses of a function of them (12-cirkalang.md §9.1): `(x1, …, xk)`
/// of distinct variables bound by parameters, lambdas or patterns (not by
/// `let`, and not already refined by an enclosing match), when every
/// alternative is a tuple of k patterns or `_`. Each level comes with
/// whether an alternative takes the variable apart (a pattern other than a
/// variable or `_`): only those are refined in the branches. Other matches
/// on tuples build the pair and match it.
fn tuple_scrutinee<'p>(
    cx: &Cxt,
    s: &rast::Expr,
    pats: impl IntoIterator<Item = &'p rast::Pat>,
) -> Option<Vec<(u32, bool)>> {
    let ExprKind::Tuple(es) = &s.kind else {
        return None;
    };
    let mut cols: Vec<(u32, bool)> = Vec::with_capacity(es.len());
    for e in es {
        let ExprKind::Local(x) = &e.kind else {
            return None;
        };
        let l = cx.lookup(x)?;
        if !cx.bound[l as usize] || cols.iter().any(|c| c.0 == l) {
            return None;
        }
        cols.push((l, false));
    }
    for p in pats {
        match &p.kind {
            PatKind::Tuple(ps) if ps.len() == cols.len() => {
                for (c, p) in cols.iter_mut().zip(ps) {
                    c.1 |= !matches!(p.kind, PatKind::Var(_) | PatKind::Wild);
                }
            }
            PatKind::Wild => {}
            _ => return None,
        }
    }
    Some(cols)
}

/// Rewrites integer literal patterns into `S (S … Z)`.
fn nat_pat(b: &Builtins, q: &mut rast::Pat) {
    match &mut q.kind {
        PatKind::Lit(SLit::Int(n), false) if *n <= 10_000 => {
            if let (Some(z), Some(s)) = (b.zero, b.succ) {
                let mut p = rast::Pat {
                    kind: PatKind::Con(z, Vec::new()),
                    span: q.span,
                };
                for _ in 0..*n {
                    p = rast::Pat {
                        kind: PatKind::Con(s, vec![p]),
                        span: q.span,
                    };
                }
                *q = p;
            }
        }
        PatKind::Con(_, ps) => {
            for p in ps {
                nat_pat(b, p);
            }
        }
        _ => {}
    }
}

/// Calls `f` with each global that `t` names, from left to right (with an
/// explicit stack: bodies can be deep).
fn for_each_global(t: &Term, f: &mut dyn FnMut(GName)) {
    let mut todo = vec![t];
    while let Some(t) = todo.pop() {
        match t {
            Term::Global(g) => f(*g),
            Term::Pi(_, _, _, a, b) | Term::Lam(_, _, _, a, b) | Term::App(a, b, _) => {
                todo.push(b);
                todo.push(a);
            }
            Term::Let(_, _, a, v, b) => {
                todo.push(b);
                todo.push(v);
                todo.push(a);
            }
            Term::Case(c) => {
                todo.extend(&c.default);
                for a in c.alts.iter().rev() {
                    match a {
                        Alt::Con { body, .. } | Alt::Lit { body, .. } => todo.push(body),
                    }
                }
                todo.push(&c.scrut);
            }
            _ => {}
        }
    }
}

/// Does `t` mention the global `g`?
fn mentions_global(t: &Term, g: GName) -> bool {
    match t {
        Term::Global(h) => *h == g,
        Term::Pi(_, _, _, a, b) | Term::Lam(_, _, _, a, b) => {
            mentions_global(a, g) || mentions_global(b, g)
        }
        Term::App(f, a, _) => mentions_global(f, g) || mentions_global(a, g),
        Term::Let(_, _, a, v, b) => {
            mentions_global(a, g) || mentions_global(v, g) || mentions_global(b, g)
        }
        Term::Case(c) => {
            mentions_global(&c.scrut, g)
                || c.alts.iter().any(|a| match a {
                    Alt::Con { body, .. } | Alt::Lit { body, .. } => mentions_global(body, g),
                })
                || c.default.as_ref().is_some_and(|d| mentions_global(d, g))
        }
        _ => false,
    }
}

/// What a test makes of the comparison made again for the message of a
/// mismatch ([`Elab::as_compared`]), which no program is known to reach:
/// it succeeds, it shows the same type on both lines, or it runs out of
/// fuel or of stack.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq)]
enum ReplayFault {
    Succeeds,
    Alike,
    OutOfFuel,
    OutOfStack,
}

/// A borrow escaping in a mismatch ([`Elab::sub_or_err`]), found on the
/// store as unification left it (BUG-0327): the region, and the expected
/// type as shown then, its unknown parts as `_` ([`hide_meta_spines`]).
struct Escape {
    region: String,
    expected: String,
    expected_unfolded: String,
}

/// `t` with each meta applied only to variables (those of the context it
/// was made in) as the meta alone, printed `_`: the unknown result type of
/// a borrow escaping, shown as it is without a context (BUG-0327). A meta
/// applied to other terms keeps them.
pub(crate) fn hide_meta_spines(t: &Term) -> Term {
    let go = |t: &Term| Rc::new(hide_meta_spines(t));
    match t {
        Term::App(..) => {
            let mut args = Vec::new();
            let mut h = t;
            while let Term::App(f, a, i) = h {
                args.push((a, *i));
                h = f;
            }
            let meta = matches!(h, Term::Meta(_) | Term::InsertedMeta(..));
            if meta
                && args
                    .iter()
                    .all(|&(a, _)| matches!(a.as_ref(), Term::Var(_)))
            {
                h.clone()
            } else {
                args.iter().rev().fold(hide_meta_spines(h), |f, &(a, i)| {
                    Term::App(Rc::new(f), go(a), i)
                })
            }
        }
        Term::Pi(x, m, i, a, b) => Term::Pi(x.clone(), *m, *i, go(a), go(b)),
        Term::Lam(x, m, i, a, b) => Term::Lam(x.clone(), *m, *i, go(a), go(b)),
        Term::Let(x, m, a, v, b) => Term::Let(x.clone(), *m, go(a), go(v), go(b)),
        _ => t.clone(),
    }
}

/// A function name as it is written after `fn` in a help (operators in
/// parentheses, as the resolver's `Site::Fn` does).
fn fn_help_name(f: &str) -> String {
    if f.starts_with(|c: char| c.is_alphanumeric() || c == '_') {
        f.to_string()
    } else {
        format!("({f})")
    }
}

#[cfg(test)]
mod fuel_tests {
    use super::*;
    use cirka_diagnostics::SourceMap;
    use cirkalang_resolve::{MemLoader, Options, resolve_program};

    fn fuel_errors(e: &Elab) -> Vec<Span> {
        let diags = e.diags.borrow();
        let fuel = diags.iter().filter(|d| d.code.as_deref() == Some("E1220"));
        fuel.map(|d| d.labels[0].span).collect()
    }

    /// Resolves `src` (legacy syntax) with the Prelude of the tests.
    fn resolve(src: &str) -> rast::Program {
        let mut files = HashMap::new();
        files.insert("Prelude".to_string(), crate::tests::PRELUDE.to_string());
        let mut sm = SourceMap::new();
        let id = sm.add("Main.cirka", src.to_string());
        let opts = Options {
            syntax: cirkalang_resolve::Syntax::Legacy,
            ..Default::default()
        };
        let Ok(rp) = resolve_program(&mut sm, id, src, &mut MemLoader(files), &opts) else {
            panic!("resolve errors");
        };
        rp
    }

    /// The message of a mismatch is built on the comparison made again
    /// with the failed first-order steps kept, or else on the store as it
    /// is (BUG-0327). `Pair Int Bool` against `?f Int`: the first-order
    /// step solves `?f := Pair Int` and fails on `Bool =? Int`, and is
    /// undone. Made again, it shows the type found as `Pair Int Int`. When
    /// the comparison made again succeeds or shows the same type on both
    /// lines (no program is known to make it so: [`ReplayFault`] makes it),
    /// or runs out of fuel or of stack, the message is built on the store
    /// as it is, `_ Int`. Each time there is one error, the E1200, and no
    /// E1220 or E1010; the fuel, the flags of running out of fuel and of
    /// stack, and the number of metas are as after the comparison without
    /// a fault, and `?f` is failed (`fail_metas`, on the store as it is)
    /// rather than solved.
    #[test]
    fn a_mismatch_is_shown_from_the_store_as_it_is_after_a_replay_fault() {
        let rp = resolve("module Main\nf : Int\nf = 1\n");
        let e = Elab::new(&rp);
        let f = rp.globals.iter().position(|g| g.name == "f").unwrap();
        let span = rp.globals[f].span;
        e.begin(e.prog.names[f].clone());
        let g = |name: &str| GName(e.prog.names.iter().position(|n| n == name).unwrap() as u32);
        let int = Val::Neutral(Head::Global(g("Prelude.Int")), Vec::new());
        let bool_ = Val::Data(g("Prelude.Bool"), Vec::new());
        let expected = Val::Data(
            g("Prelude.Pair"),
            vec![(int.clone(), Icit::Expl), (bool_, Icit::Expl)],
        );
        let cx = Cxt::default();
        let mut after = None;
        for (fault, found) in [
            (None, "Pair Int Int"),
            (Some(ReplayFault::Succeeds), "_ Int"),
            (Some(ReplayFault::Alike), "_ Int"),
            (Some(ReplayFault::OutOfFuel), "_ Int"),
            (Some(ReplayFault::OutOfStack), "_ Int"),
        ] {
            let m = e.metas.fresh();
            let actual = Val::Neutral(Head::Meta(m), vec![Elim::App(int.clone(), Icit::Expl)]);
            e.fuel.set(FUEL);
            e.replay_fault.set(fault);
            let before = e.diags.borrow().len();
            assert!(
                !e.sub_or_err(&cx, span, &expected, &actual, false),
                "{fault:?}"
            );
            e.replay_fault.set(None);
            let diags = e.diags.borrow();
            let new: Vec<(Option<&str>, &[String])> = diags[before..]
                .iter()
                .map(|d| (d.code.as_deref(), d.notes.as_slice()))
                .collect();
            let notes = [
                "expected `Pair Int Bool`".to_string(),
                format!("   found `{found}`"),
            ];
            assert_eq!(new, [(Some("E1200"), &notes[..])], "{fault:?}");
            assert!(
                matches!(e.metas.sol.borrow()[m as usize], Some(Val::Error)),
                "{fault:?}: ?f is not failed"
            );
            let state = (
                e.fuel.get(),
                e.out_of_fuel.get(),
                e.out_of_stack.get(),
                e.metas.sol.borrow().len() - m as usize,
            );
            assert!(!state.1, "{fault:?}: out of fuel");
            assert!(!state.2, "{fault:?}: out of stack");
            assert_eq!(*after.get_or_insert(state), state, "{fault:?}");
        }
    }

    /// A run-out that no check reported is E1220 at its item when the fuel
    /// is reset for the next item, and after the last item (BUG-0127):
    /// once, and not again when `check_fuel` already reported it.
    #[test]
    fn unreported_run_outs_are_reported_once() {
        let rp = resolve("module Main\nf : Int\nf = 1\n");
        let e = Elab::new(&rp);
        let f = rp.globals.iter().position(|g| g.name == "f").unwrap();
        let f_name = e.prog.names[f].clone();
        let f_span = rp.globals[f].span;
        // Ran out in `f` after its last check: reported when the next item
        // begins, at `f`.
        e.begin(f_name.clone());
        e.out_of_fuel.set(true);
        e.begin("next".into());
        assert_eq!(fuel_errors(&e), [f_span]);
        // Already reported by a check: not again.
        e.out_of_fuel.set(true);
        e.check_fuel(f_span);
        e.begin(f_name);
        assert_eq!(fuel_errors(&e).len(), 2);
        // Ran out in the last item: reported after it, once.
        e.out_of_fuel.set(true);
        e.end_fuel();
        e.end_fuel();
        assert_eq!(fuel_errors(&e), [f_span, f_span, f_span]);
        // No run-out: nothing.
        e.begin("next".into());
        e.end_fuel();
        assert_eq!(fuel_errors(&e).len(), 3);
    }

    /// A data type whose walk runs out of fuel has invariant parameters
    /// (BUG-0127). Before, an alias that ran out of fuel unfolded to
    /// `Val::Error`, which counted as no occurrence: `P` below was
    /// covariant although its field `heavy a` is `a -> Int`. Each data
    /// type has fuel of its own: `D`, after `P`, still unfolds its alias
    /// (`sink a`, `Int -> a`) and is covariant; with the fuel shared, it
    /// would be invariant.
    ///
    /// The fields of constructors cannot name definitions (E1121), and
    /// the variances are computed before the bodies are known, so no
    /// program makes the walk unfold an alias. The test makes it: after
    /// the elaboration, the placeholder data types `Box` and `Box2` become
    /// the aliases `heavy` and `sink`, and the variances are computed
    /// again. `heavy` is cheap while it is elaborated (`depth` is `Z`
    /// then): the elaboration unfolds its body to see whether the type is
    /// linear (`linear_arg`), and running out of fuel there is E1220. It
    /// runs out only once `depth` becomes `n22`.
    #[test]
    fn variance_out_of_fuel_is_invariant() {
        let n22 = format!("{}Z{}", "(S ".repeat(22), ")".repeat(22));
        let src = format!(
            "module Main\n\
             and2 : Bool -> Bool -> Bool\n\
             and2 True x = x\n\
             and2 False _ = False\n\
             b : Nat -> Bool\n\
             b Z = True\n\
             b (S n) = and2 (b n) (b n)\n\
             sel : Bool -> Type -> Type\n\
             sel True a = a -> Int\n\
             sel False a = a -> Int\n\
             depth : Nat\n\
             depth = Z\n\
             n22 : Nat\n\
             n22 = {n22}\n\
             heavy : Type -> Type\n\
             heavy a = sel (b depth) a\n\
             sink : Type -> Type\n\
             sink a = Int -> a\n\
             data Box a = MkBox a\n\
             data Box2 a = MkBox2 a\n\
             data P a = MkP a (Box a)\n\
             data Q a = MkQ a\n\
             data D a = MkD (Box2 a)\n"
        );
        let found = std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                let rp = resolve(&src);
                let mut e = Elab::new(&rp);
                e.run();
                {
                    let diags = e.diags.borrow();
                    let errors: Vec<&str> = diags
                        .iter()
                        .filter(|d| d.is_error())
                        .map(|d| d.message.as_str())
                        .collect();
                    assert!(errors.is_empty(), "{errors:?}");
                }
                let at = |name: &str| rp.globals.iter().position(|g| g.name == name).unwrap();
                let swaps = [("Box", "heavy"), ("Box2", "sink"), ("depth", "n22")];
                for (from, to) in swaps {
                    let def = e.prog.globals[at(to)].clone();
                    e.prog.globals[at(from)] = def;
                }
                e.compute_variances();
                let of = |name: &str| e.prog.variances[&GName(at(name) as u32)].clone();
                [of("P"), of("Q"), of("D")]
            })
            .unwrap()
            .join()
            .unwrap();
        let [p, q, d] = found;
        assert_eq!(p, [Variance::Inv]);
        assert_eq!(q, [Variance::Co]);
        assert_eq!(d, [Variance::Co]);
    }

    fn too_deep_errors(e: &Elab) -> Vec<Span> {
        let diags = e.diags.borrow();
        let deep = diags.iter().filter(|d| d.code.as_deref() == Some("E1010"));
        deep.map(|d| d.labels[0].span).collect()
    }

    /// What a walk of the evaluator cut at the stack budget leaves
    /// ([`Ev::with_stack_flag`]).
    fn cut(e: &Elab) {
        e.out_of_fuel.set(true);
        e.out_of_stack.set(true);
    }

    /// A walk cut at the stack budget is E1010, not E1220 (BUG-0069), once
    /// per definition: at the check that sees it (`check_fuel`), in a
    /// probe (BUG-0127: the probe's own E1010 is dropped with its
    /// diagnostics, and `check_fuel` reports it again), and after the last
    /// check of a definition (`end_definition`, from `begin` or after the
    /// last item). `begin` resets the flag: a run-out of fuel of the next
    /// definition is E1220. A probe's cut stays set (for the probes
    /// around it, [`Elab::probe`]), and a later run-out of the same
    /// definition is not reported again.
    #[test]
    fn stack_cuts_are_reported_as_too_deep() {
        let rp = resolve(
            "module Main\nf : Int\nf = 1\ng : Int\ng = 2\nh : Int\nh = 3\n\
             k : Int\nk = 4\np : Int\np = 5\n",
        );
        let e = Elab::new(&rp);
        let item = |name: &str| {
            let k = rp.globals.iter().position(|g| g.name == name).unwrap();
            (e.prog.names[k].clone(), rp.globals[k].span)
        };
        let [f, g, h, k, p] = ["f", "g", "h", "k", "p"].map(item);
        // Seen by a check: E1010 there, once.
        e.begin(f.0.clone());
        cut(&e);
        e.check_fuel(f.1);
        e.check_fuel(f.1);
        assert_eq!(too_deep_errors(&e), [f.1]);
        // The next definition runs out of fuel: E1220.
        e.begin(g.0.clone());
        assert!(!e.out_of_stack.get());
        assert!(e.too_deep_defs.borrow().contains(&f.0));
        e.out_of_fuel.set(true);
        e.check_fuel(g.1);
        assert_eq!(fuel_errors(&e), [g.1]);
        // Cut after the last check: E1010 at the definition when the next
        // one begins, and it counts as too deep.
        e.begin(h.0.clone());
        cut(&e);
        e.begin(k.0.clone());
        assert_eq!(too_deep_errors(&e), [f.1, h.1]);
        assert!(e.too_deep_defs.borrow().contains(&h.0));
        // Cut after the last check of a definition already reported too
        // deep (by `too_deep`), the last item: nothing more.
        e.report(cirkalang_resolve::nested_too_deeply(k.1));
        cut(&e);
        e.end_definition();
        assert_eq!(too_deep_errors(&e), [f.1, h.1, k.1]);
        // A probe that reported E1010 and was cut: E1010 at the probe,
        // once, and the flag stays set.
        e.begin(p.0.clone());
        let probed = e.probe(p.1, || {
            e.report(cirkalang_resolve::nested_too_deeply(p.1));
            cut(&e);
            7
        });
        assert_eq!(probed, 7);
        assert_eq!(too_deep_errors(&e), [f.1, h.1, k.1, p.1]);
        assert!(e.out_of_stack.get());
        // A later run-out of the same definition: nothing more.
        e.out_of_fuel.set(true);
        e.check_fuel(p.1);
        e.end_definition();
        assert_eq!(too_deep_errors(&e).len(), 4);
        assert_eq!(fuel_errors(&e), [g.1]);
    }

    /// A cut inside nested probes (a tuple whose first element is a tuple,
    /// `f = let p = ((deep, 2), 3) in 1`) is E1010 once, and no E1220
    /// (BUG-0069). Before, the inner probe reported E1010 and cleared the
    /// flag; the outer one dropped that E1010 and, seeing the run-out
    /// without the flag, reported E1220.
    #[test]
    fn nested_probes_keep_the_cut() {
        let rp = resolve("module Main\nf : Int\nf = 1\n");
        let e = Elab::new(&rp);
        let k = rp.globals.iter().position(|g| g.name == "f").unwrap();
        let (f, span) = (e.prog.names[k].clone(), rp.globals[k].span);
        e.begin(f);
        e.probe(span, || {
            e.probe(span, || {
                e.report(cirkalang_resolve::nested_too_deeply(span));
                cut(&e);
            })
        });
        assert_eq!(too_deep_errors(&e), [span]);
        assert!(fuel_errors(&e).is_empty());
        e.end_definition();
        assert_eq!(too_deep_errors(&e), [span]);
        assert!(fuel_errors(&e).is_empty());
    }

    /// What is reported after `end_definition` belongs to no definition
    /// (BUG-0069, e487f75): an E1010 of the definition before mutes its own
    /// errors, not those of the checks between the items (`check_externs`,
    /// `check_coherence`), whatever pass reported the E1010.
    #[test]
    fn errors_after_the_end_of_a_deep_definition_are_kept() {
        let rp = resolve("module Main\nf : Int\nf = 1\n");
        let e = Elab::new(&rp);
        let k = rp.globals.iter().position(|g| g.name == "f").unwrap();
        let (f, span) = (e.prog.names[k].clone(), rp.globals[k].span);
        let errors = |code: &str| {
            let diags = e.diags.borrow();
            diags
                .iter()
                .filter(|d| d.code.as_deref() == Some(code))
                .count()
        };
        e.begin(f);
        e.report(cirkalang_resolve::nested_too_deeply(span));
        // Muted while the definition lasts.
        e.report(e.error("E1270", span, "an error of the definition"));
        assert_eq!(errors("E1270"), 0);
        e.end_definition();
        e.report(e.error("E1270", span, "an error between the items"));
        assert_eq!(errors("E1010"), 1);
        assert_eq!(errors("E1270"), 1);
    }

    /// The walks over types with fuel of their own (the variances, BUG-0127)
    /// leave the flag of a stack cut as they found it (BUG-0069): a cut of
    /// theirs is not the definition's, and a cut of the definition stays
    /// its own. A cut variance walk makes the type invariant.
    #[test]
    fn variance_walks_keep_the_stack_flag() {
        let rp = resolve("module Main\ndata Q a = MkQ a\nf : Int\nf = 1\n");
        let found = std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                let mut e = Elab::new(&rp);
                e.run();
                let at = |name: &str| rp.globals.iter().position(|g| g.name == name).unwrap();
                let q = GName(at("Q") as u32);
                let f = e.prog.names[at("f")].clone();
                // A cut of the definition, reported: kept.
                e.begin(f.clone());
                cut(&e);
                e.check_fuel(rp.globals[at("f")].span);
                e.compute_variances();
                let kept = (e.out_of_fuel.get(), e.out_of_stack.get());
                // Every walk cut: `Q` is invariant, and nothing is left set.
                e.begin(f);
                cirka_diagnostics::stack::set_budget(0);
                e.compute_variances();
                cirka_diagnostics::stack::set_budget(usize::MAX);
                let left = (e.out_of_fuel.get(), e.out_of_stack.get());
                (kept, left, e.prog.variances[&q].clone())
            })
            .unwrap()
            .join()
            .unwrap();
        let (kept, left, q) = found;
        assert_eq!(kept, (true, true));
        assert_eq!(left, (false, false));
        assert_eq!(q, [Variance::Inv]);
    }

    /// The same for the walk of `endless_refinements` (BUG-0069), which
    /// has fuel of its own: cut at the stack budget, it leaves the flags as
    /// it found them, both a cut of the definition and none, and reports
    /// nothing.
    #[test]
    fn endless_refinements_keep_the_stack_flag() {
        /// The walk of `t` cut at once: the flags after it, and how many
        /// diagnostics it added.
        fn walk(e: &mut Elab, t: GName) -> ((bool, bool), usize) {
            let diags = e.diags.borrow().len();
            cirka_diagnostics::stack::set_budget(0);
            e.endless_refinements(t);
            cirka_diagnostics::stack::set_budget(usize::MAX);
            let flags = (e.out_of_fuel.get(), e.out_of_stack.get());
            (flags, e.diags.borrow().len() - diags)
        }
        let rp = resolve("module Main\nt : Type\nt = Int\nf : Int\nf = 1\n");
        let found = std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                let mut e = Elab::new(&rp);
                e.run();
                let at = |name: &str| rp.globals.iter().position(|g| g.name == name).unwrap();
                let t = GName(at("t") as u32);
                let f = e.prog.names[at("f")].clone();
                // No cut of the definition: none left.
                e.begin(f.clone());
                let clean = walk(&mut e, t);
                // A cut of the definition, reported: kept.
                e.begin(f);
                cut(&e);
                e.check_fuel(rp.globals[at("f")].span);
                let kept = walk(&mut e, t);
                (clean, kept)
            })
            .unwrap()
            .join()
            .unwrap();
        let (clean, kept) = found;
        assert_eq!(clean, ((false, false), 0));
        assert_eq!(kept, ((true, true), 0));
    }
}
