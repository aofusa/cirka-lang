//! Hindley–Milner inference with let-polymorphism over the renamed AST,
//! elaborating it into the typed program (`tast`).

use crate::classes::{app_all, wrap_dicts};
use crate::tast::{self, BindGroup, Clause, Guard, Rhs};
use crate::types::*;
use achc_syntax::ast::{self, ConFields, Decl, ExprKind, PatKind, Stmt, TypeKind};
use cirka_diagnostics::{Diagnostic, Span};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};

pub(crate) fn err(code: &str, span: Span, msg: impl Into<String>) -> Diagnostic {
    Diagnostic::error(msg).with_code(code).with_label(span, "")
}

#[derive(Clone, Debug)]
pub struct DataInfo {
    pub params: Vec<String>,
    pub kinds: Vec<Kind>,
    pub cons: Vec<String>,
    pub newtype: bool,
}

/// A constructor in the normal form `K :: forall params ex_vars. ctx =>
/// fields -> T params` with the local equalities `eqs` (FEAT-0140,
/// 14-achc-advanced.md §2.1), whichever syntax declared it.
#[derive(Clone, Debug)]
pub struct ConInfo {
    pub data: String,
    /// Source field types over the data type's parameters and `ex_vars`
    /// (`Ty::Var`); the dictionaries of `ctx` are not among them.
    pub fields: Vec<Ty>,
    pub strict: Vec<bool>,
    pub field_names: Vec<Option<String>>,
    /// Existential type variables (unique names).
    pub ex_vars: Vec<String>,
    /// The constructor's context, whose dictionaries the value stores.
    pub ctx: Vec<Pred>,
    /// Local equalities: parameter index ~ type (over params and ex_vars).
    pub eqs: Vec<(usize, Ty)>,
}

impl ConInfo {
    /// No existential variables, context or equalities: the constructor
    /// is checked and desugared as in Haskell 98.
    pub fn vanilla(&self) -> bool {
        self.ex_vars.is_empty() && self.ctx.is_empty() && self.eqs.is_empty()
    }

    /// The type of the values the constructor builds: its data type at the
    /// parameters, with the equalities' types in their places (`Term Int`
    /// for `Lit :: Int -> Term Int`).
    pub fn result_ty(&self, params: &[String]) -> Ty {
        let args = params
            .iter()
            .enumerate()
            .map(|(i, p)| match self.eqs.iter().find(|e| e.0 == i) {
                Some((_, t)) => t.clone(),
                None => Ty::Var(p.clone()),
            })
            .collect();
        Ty::con(&self.data, args)
    }

    /// `tys` with the existential variables renamed in their order of
    /// appearance, to compare two constructors' types.
    fn canonical(&self, tys: &[&Ty]) -> Vec<Ty> {
        let mut vs = Vec::new();
        for t in tys {
            t.vars(&mut vs);
        }
        let ren: Vec<(String, Ty)> = vs
            .into_iter()
            .filter(|v| self.ex_vars.contains(v))
            .enumerate()
            .map(|(i, v)| (v, Ty::Var(format!("$e{i}"))))
            .collect();
        tys.iter().map(|t| t.subst(&ren)).collect()
    }

    /// The existential variable that the type of field `i` mentions and
    /// its result type does not: the field has no selector function.
    pub fn escaped_var(&self, i: usize, params: &[String]) -> Option<String> {
        let mut rv = Vec::new();
        self.result_ty(params).vars(&mut rv);
        let mut fv = Vec::new();
        self.fields[i].vars(&mut fv);
        fv.into_iter()
            .find(|v| self.ex_vars.contains(v) && !rv.contains(v))
    }
}

/// The non-Haskell-98 part of a constructor's normal form (see `ConInfo`).
#[derive(Default)]
struct ConNorm {
    ex_vars: Vec<String>,
    ctx: Vec<Pred>,
    eqs: Vec<(usize, Ty)>,
}

impl ConNorm {
    fn vanilla(&self) -> bool {
        self.ex_vars.is_empty() && self.ctx.is_empty() && self.eqs.is_empty()
    }
}

/// The free type variables of a source type, in order of appearance.
fn ast_free_tyvars(t: &ast::Type, bound: &mut Vec<String>, out: &mut Vec<String>) {
    fn var(v: &String, bound: &[String], out: &mut Vec<String>) {
        if !bound.contains(v) && !out.contains(v) {
            out.push(v.clone());
        }
    }
    match &t.kind {
        TypeKind::Var(v) => var(v, bound, out),
        TypeKind::Con(_) => {}
        TypeKind::App(a, b) | TypeKind::Fun(a, b) => {
            ast_free_tyvars(a, bound, out);
            ast_free_tyvars(b, bound, out);
        }
        TypeKind::MulFun(mu, a, b) => {
            if let ast::Multiplicity::Var(v) = mu {
                var(v, bound, out);
            }
            ast_free_tyvars(a, bound, out);
            ast_free_tyvars(b, bound, out);
        }
        TypeKind::List(a) | TypeKind::Kinded(a, _) => ast_free_tyvars(a, bound, out),
        TypeKind::Tuple(ts) => {
            for a in ts {
                ast_free_tyvars(a, bound, out);
            }
        }
        TypeKind::Qual(ctx, b) => {
            for c in ctx {
                for a in &c.types {
                    ast_free_tyvars(a, bound, out);
                }
            }
            ast_free_tyvars(b, bound, out);
        }
        TypeKind::Forall(vs, b) => {
            let n = bound.len();
            bound.extend(vs.iter().map(|(v, _)| v.name.clone()));
            ast_free_tyvars(b, bound, out);
            bound.truncate(n);
        }
        TypeKind::Promoted(_) | TypeKind::Lit(_) => {}
        TypeKind::PromotedList(ts) | TypeKind::PromotedTuple(ts) => {
            for a in ts {
                ast_free_tyvars(a, bound, out);
            }
        }
        // Resolved by the renamer.
        TypeKind::OpSeq(_) => {}
    }
}

#[derive(Clone, Debug)]
struct Meta {
    sol: Option<Ty>,
    level: u32,
    /// A meta that following the solutions from this one reaches (itself
    /// at first): `shallow` points every meta it passes to the last meta
    /// of the chain, so a long chain of metas solved by metas is walked
    /// once, not at every look (BUG-0070: `1 + 1 + … + 1`). Solutions
    /// are only given to the last meta of a chain (and taken back from it
    /// after a trial), so the shortcut stays on the chain.
    next: Cell<u32>,
}

#[derive(Clone, Debug)]
enum LocalKind {
    /// Lambda- or pattern-bound: monomorphic.
    Mono(Ty),
    /// Let-bound: a scheme (monomorphic while its group is inferred).
    Let(Scheme),
}

/// The name of the type variable `v` in a message, after the renaming
/// `ren` of [`Tc::existential_renaming`].
fn renamed(v: &str, ren: &[(String, Ty)]) -> String {
    match ren.iter().find(|r| r.0 == v) {
        Some((_, Ty::Var(n))) => n.clone(),
        _ => achc_rename::display_name(v).to_string(),
    }
}

/// Marker for references to a binding of the group being inferred; replaced
/// by the group's type variables after generalization.
pub(crate) const REC: &str = "#rec";

/// A class constraint to solve; its dictionary fills `hole`.
#[derive(Clone, Debug)]
pub(crate) struct Wanted {
    pub pred: Pred,
    pub hole: u32,
    pub span: Span,
    /// The hole counter when the constraint arose: its own hole, or for a
    /// constraint deferred while solving another, that one's age. A packed
    /// dictionary only solves constraints younger than its pattern
    /// (FEAT-0140).
    pub age: u32,
    /// The number of GADT equalities in force where the constraint arose
    /// (the length of `Tc::refine` then, or for a deferred constraint, the
    /// one it was deferred from): it is solved under those only, never
    /// under the equalities of a pattern to its right (FEAT-0140).
    pub depth: usize,
}

#[derive(Clone, Debug)]
pub struct ClassInfo {
    pub module: String,
    /// The class variables (unique type variable names); more than one
    /// for a multi-parameter class.
    pub vars: Vec<String>,
    pub kinds: Vec<Kind>,
    /// The superclass constraints, on the class variables (`Monad m` of
    /// `class Monad m => MonadState s m`): the first fields of the
    /// dictionary.
    pub supers: Vec<Pred>,
    /// The functional dependencies (FEAT-0143) as positions of the class
    /// variables: the `from` arguments determine the `to` ones.
    pub fundeps: Vec<(Vec<usize>, Vec<usize>)>,
    /// Methods (global names) with their schemes: the class variable and
    /// the class constraint first, then the method's own.
    pub methods: Vec<(String, Scheme)>,
    /// Methods with a default definition.
    pub defaults: HashSet<String>,
}

impl ClassInfo {
    /// The type of a constraint on the class variables: the variable, or
    /// the packed variables of a multi-parameter class.
    pub fn class_ty(&self) -> Ty {
        let vs: Vec<Ty> = self.vars.iter().map(|v| Ty::Var(v.clone())).collect();
        pack_class_tys(vs)
    }

    /// The class arguments of a constraint type (`[t]` or the packed ones).
    pub fn head_args(&self, t: &Ty) -> Vec<Ty> {
        if self.vars.len() == 1 {
            return vec![t.clone()];
        }
        match crate::types::mp_args(t) {
            Some(a) => a.into_iter().cloned().collect(),
            None => vec![t.clone()],
        }
    }

    /// The substitution of the class variables by a constraint type.
    pub fn csub(&self, t: &Ty) -> Vec<(String, Ty)> {
        self.vars.iter().cloned().zip(self.head_args(t)).collect()
    }
}

/// The type of a class constraint on `tys` (packed when there are several).
pub fn pack_class_tys(mut tys: Vec<Ty>) -> Ty {
    if tys.len() == 1 {
        tys.pop().unwrap()
    } else {
        Ty::con(&crate::types::mp_tc(tys.len()), tys)
    }
}

#[derive(Clone, Debug)]
pub struct InstInfo {
    pub class: String,
    pub vars: Vec<String>,
    pub head: Ty,
    /// The class constraints of the context, with [`InstInfo::given`]
    /// applied.
    pub ctx: Vec<Pred>,
    /// The equalities of the context (FEAT-0141): unified when the
    /// instance is chosen, after its head has matched.
    pub eqs: Vec<(Ty, Ty)>,
    /// Their solution for the instance's variables: the methods and the
    /// dictionary are those of the head with it applied.
    pub given: Vec<(String, Ty)>,
    /// The dictionary function.
    pub dfun: String,
    pub span: Span,
}

impl InstInfo {
    /// The head with the given equalities applied: the type of the
    /// dictionary and of the methods.
    pub fn dict_head(&self) -> Ty {
        if self.given.is_empty() {
            self.head.clone()
        } else {
            self.head.subst(&self.given)
        }
    }
}

pub struct Tc {
    metas: Vec<Meta>,
    level: u32,
    pub datas: HashMap<String, DataInfo>,
    pub cons: HashMap<String, ConInfo>,
    pub(crate) synonyms: HashMap<String, (Vec<String>, ast::Type)>,
    syn_module: HashMap<String, String>,
    pub globals: HashMap<String, Scheme>,
    locals: HashMap<String, LocalKind>,
    /// Bindings of groups being inferred, to their quantified variables.
    rec_tvs: HashMap<String, Vec<String>>,
    /// Local bindings evaluated before the body (`let !p = e`).
    strict_locals: HashSet<String>,
    fields: HashMap<String, Vec<(String, usize)>>,
    pub(crate) counter: u32,
    pub errors: Vec<Diagnostic>,
    pub out: tast::Program,
    pub classes: HashMap<String, ClassInfo>,
    pub instances: Vec<InstInfo>,
    pub(crate) wanted: Vec<Wanted>,
    /// Dictionaries in scope (signature contexts, instance contexts).
    pub(crate) givens: Vec<(Pred, tast::Expr)>,
    /// Solutions of the dictionary holes.
    pub(crate) dict_sol: HashMap<u32, tast::Expr>,
    holes: u32,
    /// Dictionary parameters of the bindings of a group, for recursive
    /// references (`REC`).
    rec_dicts: HashMap<String, Vec<(String, Ty)>>,
    /// Constraints of the contexts met by `ast_ty`.
    pub(crate) qual_preds: Vec<Pred>,
    /// The equalities `t1 ~ t2` of the signature context being read
    /// (FEAT-0141).
    pub(crate) qual_eqs: Vec<(Ty, Ty, Span)>,
    /// Schemes of generated bindings (default and instance methods).
    pub(crate) extra_sigs: HashMap<String, Scheme>,
    /// Record fields whose type mentions an existential type variable of
    /// their constructor (FEAT-0146): no selector function, to the
    /// constructor and that variable.
    escaped_fields: HashMap<String, (String, String)>,
    /// The type variables of the class or instance head (as written, and
    /// as in the scheme), in scope over a generated method binding of
    /// `extra_sigs` under ScopedTypeVariables (BUG-0052).
    pub(crate) extra_scoped: HashMap<String, Vec<(String, Ty)>>,
    /// The modules with ScopedTypeVariables.
    pub(crate) scoped_modules: HashSet<String>,
    /// The type variables of each instance's head and context (as written),
    /// for its methods (BUG-0052; the modules with ScopedTypeVariables).
    pub(crate) inst_scoped: HashMap<usize, Vec<(String, Ty)>>,
    /// Fixity of constructor operators (derived `Show` / `Read`).
    pub(crate) con_fixity: HashMap<String, (ast::Assoc, u8)>,
    /// Newtype-derived instances to declare (module, data type, class,
    /// span of the `deriving` entry).
    pub(crate) gnd_pending: Vec<(String, String, String, Span)>,
    /// Instances of `deriving` clauses (class, span of the data type,
    /// data type), whose contexts are inferred once every instance is
    /// registered (BUG-0054).
    pub(crate) derived_insts: Vec<(String, Span, String)>,
    /// Type variables in scope (ScopedTypeVariables): those bound by an
    /// explicit `forall` of the signatures of the enclosing bindings, and
    /// those of the class or instance head over its methods.
    scoped: Vec<(String, Ty)>,
    /// LinearTypes: the multiplicity of the arrow each argument (by the
    /// span of the argument expression) is passed to, and of the arrow each
    /// parameter pattern (by its span) is bound by, when it is not `Many`.
    pub(crate) lin_args: HashMap<Span, Ty>,
    pub(crate) lin_pats: HashMap<Span, Ty>,
    /// Uniqueness (FEAT-0121, 03-type-system.md §2.2). Set when the
    /// program declares linear-only types or `LType` type variables; the
    /// records below are kept only then.
    pub(crate) has_ltype: bool,
    /// Data types declared `type T :: k1 -> .. -> LType` (with the arity).
    pub(crate) ltype_datas: HashMap<String, usize>,
    /// The `ltype_datas` of `Unsafe.*` modules (`OwnedPtr`): values the
    /// unwinding cannot free (W0305, 03-type-system.md §8).
    pub(crate) resource_datas: HashMap<String, usize>,
    /// Data types of `Unsafe.*` modules declared `... -> Type` although
    /// they hold linear-only fields (the borrows of Cirka.Borrow, FEAT-0124).
    pub(crate) type_datas: HashSet<String>,
    /// Rigid variables of rank-N arguments (`check_poly`) and of
    /// existential patterns: their level, and whether they are the region
    /// of a borrow (E0320) or existential (E0621).
    skolems: HashMap<String, (u32, Option<ScopeKind>)>,
    /// Where the patterns being checked are: GADT and existential
    /// constructors match only in the patterns of a branch scope (FEAT-0140,
    /// E0622).
    pat_place: PatPlace,
    /// In the patterns of a function clause, a lambda, a case alternative,
    /// a `do` bind or a generator: their pattern signatures bind the type
    /// variables that are not in scope, over the clause (ScopedTypeVariables,
    /// BUG-0053).
    pat_binds_tyvars: bool,
    /// The existential skolems bound by the patterns of the innermost
    /// branch scope.
    branch_skolems: Vec<String>,
    /// Existential skolems: the constructor and the pattern that bound
    /// them (for messages).
    pub(crate) skolem_origin: HashMap<String, (String, Span)>,
    /// Rigid variables of polymorphic types (RankNTypes, FEAT-0155): the
    /// type that bound them, and whether it was expected at an expression
    /// (`check_poly`) rather than met between a signature's arguments (for
    /// messages).
    pub(crate) poly_origin: HashMap<String, (Ty, bool)>,
    /// The packed dictionaries `$edictN` given by existential patterns,
    /// with the hole counter when they were given: a constraint that arose
    /// before (e.g. from a column to the left) cannot use them.
    pub(crate) packed_given_at: HashMap<String, u32>,
    /// The age of the constraint being solved ([`Wanted::age`]), if any.
    pub(crate) solving_age: Option<u32>,
    /// The depth of the constraint being solved ([`Wanted::depth`]), if
    /// any.
    pub(crate) solving_depth: Option<usize>,
    /// Whether a class has functional dependencies: only then are the
    /// constraints improved (FEAT-0143).
    pub(crate) has_fundeps: bool,
    /// The instances being applied while solving a constraint (E0627
    /// beyond `classes::MAX_INSTANCE_DEPTH`).
    pub(crate) instance_depth: usize,
    /// The constraints being solved through instances, outermost first: a
    /// constraint met again refers to the dictionary being built
    /// (recursive dictionaries, FEAT-0157).
    pub(crate) loop_frames: Vec<crate::classes::LoopFrame>,
    /// The top-level bindings of the recursive dictionaries (FEAT-0157).
    pub(crate) loop_dicts: Vec<tast::Bind>,
    /// The constraints of the closed recursive dictionaries and their
    /// constants, shared by the later uses.
    pub(crate) loop_closed: Vec<(Pred, tast::Expr)>,
    /// The constraints whose head normal form is being computed through
    /// instances: one met again needs nothing more (FEAT-0157).
    pub(crate) hnf_stack: Vec<Pred>,
    /// While a superclass of an instance declaration is solved, the size
    /// of the instance head: a given's superclass serves it only from a
    /// smaller constraint (GHC's rule, FEAT-0157). Taken by the next
    /// `solve`.
    pub(crate) sc_limit: Option<usize>,
    /// The given whose superclass that rule kept from serving.
    pub(crate) sc_blocked: Option<Pred>,
    /// Whether E0627 has been reported (once per program).
    pub(crate) depth_reported: bool,
    /// The constraint whose solving applied the first instance of the
    /// current chain, for E0627.
    pub(crate) depth_root: Option<Pred>,
    /// Where the constraint being solved arose, if known.
    pub(crate) solving_span: Option<Span>,
    /// While the constraints are only reduced to choose defaults: E0627
    /// waits for the constraint to be solved.
    pub(crate) depth_quiet: bool,
    /// The holes whose constraints a functional dependency contradicted
    /// (E0601 once).
    pub(crate) fd_failed: HashSet<u32>,
    /// Metas standing for the types of a refused GADT or existential
    /// pattern or construction (E0622, E0624): an ambiguity on them is a
    /// follow-up of that error and is not reported.
    pub(crate) err_metas: Vec<u32>,
    /// GADT refinement (FEAT-0140, 14-achc-advanced.md §2.1): the local
    /// equalities of the enclosing branch scopes as a substitution of rigid
    /// variables, in the order they were given. Each image is normal under
    /// the entries before it, so applying the entries in order normalizes
    /// a type ([`Tc::refine_norm`]). Empty for programs without GADT
    /// equalities, and then nothing below applies.
    refine: Vec<Refinement>,
    /// While `refine` is non-empty, the metas of this level or below come
    /// from outside the refining branch and are untouchable (E0620).
    untouchable: Option<u32>,
    /// Equalities that would bind an untouchable meta (FEAT-0146): they
    /// wait for the code outside the branch, and are checked again under
    /// the branch's equalities when the enclosing implication closes
    /// ([`Tc::settle_untouched`]).
    untouched: Vec<UntouchedEq>,
    /// The reporting unification in progress may defer an equality on an
    /// untouchable meta (set by [`Tc::unify`]); `defer_metas` records the
    /// metas it did not bind.
    defer_ok: bool,
    defer_metas: Vec<u32>,
    /// The equalities of the clause being checked contradict the type of
    /// its scrutinee: the clause is inaccessible (W0623).
    clause_inaccessible: bool,
    /// A GADT pattern of the clause being checked was refused (its arity
    /// is wrong): the right-hand side is not checked, since its
    /// equalities are unknown.
    clause_skip_rhs: bool,
    /// The equalities each refining clause added (by the span of its
    /// `Clause`), zonked, in the order of `refine` (apply them in order
    /// after those of the enclosing clauses). For the evidence of the
    /// finish pass.
    pub clause_refine: HashMap<Span, Vec<(String, Ty)>>,
    /// The length of `refine` when the innermost branch scope opened: the
    /// entries from there on are the clause's own equalities.
    scope_base: usize,
    /// Type variables (unique names) declared `:: LType`.
    pub(crate) ltype_vars: HashSet<String>,
    /// The type of each pattern and of each let-bound name (by span).
    pub(crate) pat_tys: HashMap<Span, Ty>,
    /// Arguments passed to unrestricted arrows (U-Bind, E0301).
    pub(crate) omega_args: Vec<(Span, Ty)>,
    /// The type of each argument (by span).
    pub(crate) arg_tys: HashMap<Span, Ty>,
    /// Instantiations of `Type` variables of a referenced name (E0310):
    /// (use site, name, variable, its instance).
    pub(crate) inst_checks: Vec<(Span, String, String, Ty)>,
    /// Metas created by those instantiations (E0310 reports them, not
    /// E0301).
    inst_metas: HashSet<u32>,
    /// U-Arg multiplicities of bindings without signatures whose argument
    /// type is not known yet (it mentions variables to generalize): the
    /// multiplicity and the argument type, decided after generalization
    /// (FEAT-0128).
    pending_mults: Vec<(Ty, Ty)>,
    /// The type of each `do` block (by span): `IO` blocks run their
    /// statements once.
    pub(crate) do_tys: HashMap<Span, Ty>,
    /// Top-level value names of all modules (for deriving helpers).
    pub(crate) top_names: HashSet<String>,
    /// Source files and their modules, for the call stack of `error`
    /// (`file:line:col in main:Module`).
    pub(crate) sources: Option<(cirka_diagnostics::SourceMap, HashMap<u32, String>)>,
    /// Type and data families (FEAT-0141): nothing applies without them.
    pub(crate) fams: crate::families::Fams,
    /// The kinds of the type-level declarations (FEAT-0142).
    pub(crate) kinds: crate::kinds::Kinds,
}

impl Tc {
    pub fn new() -> Tc {
        let mut tc = Tc {
            metas: Vec::new(),
            level: 0,
            datas: HashMap::new(),
            cons: HashMap::new(),
            synonyms: HashMap::new(),
            syn_module: HashMap::new(),
            globals: HashMap::new(),
            locals: HashMap::new(),
            rec_tvs: HashMap::new(),
            strict_locals: HashSet::new(),
            fields: HashMap::new(),
            counter: 0,
            errors: Vec::new(),
            out: tast::Program::default(),
            classes: HashMap::new(),
            instances: Vec::new(),
            wanted: Vec::new(),
            givens: Vec::new(),
            dict_sol: HashMap::new(),
            holes: 0,
            rec_dicts: HashMap::new(),
            qual_preds: Vec::new(),
            qual_eqs: Vec::new(),
            extra_sigs: HashMap::new(),
            escaped_fields: HashMap::new(),
            extra_scoped: HashMap::new(),
            scoped_modules: HashSet::new(),
            inst_scoped: HashMap::new(),
            con_fixity: HashMap::new(),
            gnd_pending: Vec::new(),
            derived_insts: Vec::new(),
            scoped: Vec::new(),
            lin_args: HashMap::new(),
            lin_pats: HashMap::new(),
            has_ltype: false,
            ltype_datas: HashMap::new(),
            resource_datas: HashMap::new(),
            type_datas: HashSet::new(),
            skolems: HashMap::new(),
            pat_place: PatPlace::Other,
            pat_binds_tyvars: false,
            branch_skolems: Vec::new(),
            skolem_origin: HashMap::new(),
            poly_origin: HashMap::new(),
            packed_given_at: HashMap::new(),
            solving_age: None,
            solving_depth: None,
            has_fundeps: false,
            instance_depth: 0,
            loop_frames: Vec::new(),
            loop_dicts: Vec::new(),
            loop_closed: Vec::new(),
            hnf_stack: Vec::new(),
            sc_limit: None,
            sc_blocked: None,
            depth_reported: false,
            depth_root: None,
            solving_span: None,
            depth_quiet: false,
            fd_failed: HashSet::new(),
            err_metas: Vec::new(),
            refine: Vec::new(),
            untouchable: None,
            untouched: Vec::new(),
            defer_ok: false,
            defer_metas: Vec::new(),
            clause_inaccessible: false,
            clause_skip_rhs: false,
            clause_refine: HashMap::new(),
            scope_base: 0,
            ltype_vars: HashSet::new(),
            pat_tys: HashMap::new(),
            omega_args: Vec::new(),
            arg_tys: HashMap::new(),
            inst_checks: Vec::new(),
            inst_metas: HashSet::new(),
            pending_mults: Vec::new(),
            do_tys: HashMap::new(),
            top_names: HashSet::new(),
            sources: None,
            fams: Default::default(),
            kinds: Default::default(),
        };
        // Built-in syntax: lists and unit.
        let a = || Ty::Var("a".into());
        tc.add_data(&list_tc(), vec!["a".into()], vec![Kind::Star], false);
        tc.add_con(&list_tc(), &list_tc(), vec![], vec![]);
        tc.add_con(
            &prim(":"),
            &list_tc(),
            vec![a(), Ty::list(a())],
            vec![false, false],
        );
        tc.add_data(&unit_tc(), vec![], vec![], false);
        tc.add_con(&unit_tc(), &unit_tc(), vec![], vec![]);
        tc
    }

    pub(crate) fn add_data(
        &mut self,
        name: &str,
        params: Vec<String>,
        kinds: Vec<Kind>,
        newtype: bool,
    ) {
        self.datas.insert(
            name.to_string(),
            DataInfo {
                params,
                kinds,
                cons: Vec::new(),
                newtype,
            },
        );
    }

    pub(crate) fn add_con(&mut self, name: &str, data: &str, fields: Vec<Ty>, strict: Vec<bool>) {
        let n = fields.len();
        self.datas
            .get_mut(data)
            .unwrap()
            .cons
            .push(name.to_string());
        self.cons.insert(
            name.to_string(),
            ConInfo {
                data: data.to_string(),
                fields,
                strict,
                field_names: vec![None; n],
                ex_vars: Vec::new(),
                ctx: Vec::new(),
                eqs: Vec::new(),
            },
        );
    }

    /// Tuple types are created on demand.
    fn ensure_tuple(&mut self, n: usize) -> String {
        let tc = tuple_tc(n);
        if !self.datas.contains_key(&tc) {
            let ps: Vec<String> = (0..n).map(|i| format!("a{i}")).collect();
            let fs: Vec<Ty> = ps.iter().map(|p| Ty::Var(p.clone())).collect();
            self.add_data(&tc, ps, vec![Kind::Star; n], false);
            self.add_con(&tc, &tc, fs, vec![false; n]);
        }
        tc
    }

    pub(crate) fn error(&mut self, d: Diagnostic) {
        self.errors.push(d);
    }

    /// An expression nested deeper than the stack allows (BUG-0070):
    /// E0003, once, and an error that the expressions around it accept.
    fn nested_too_deeply(&mut self, sp: Span) -> (tast::Expr, Ty) {
        if !self
            .errors
            .iter()
            .any(|d| d.code.as_deref() == Some("E0003"))
        {
            self.error(achc_syntax::parser::nested_too_deeply(sp));
        }
        let t = self.fresh_err();
        (tast::Expr::Error("nested too deeply".into(), t.clone()), t)
    }

    /// A source span as GHC prints it in runtime errors: `f.hs:3:5-12`,
    /// or `f.hs:(3,5)-(4,2)` across lines.
    pub(crate) fn ghc_loc(&self, sp: Span) -> Option<String> {
        let (sm, _) = self.sources.as_ref()?;
        if sp.is_dummy() {
            return None;
        }
        let file = sm.get(sp.file)?;
        let (l1, c1) = file.line_col(sp.start);
        let (l2, c2) = file.line_col(sp.end.max(sp.start + 1) - 1);
        Some(if l1 != l2 {
            format!("{}:({l1},{c1})-({l2},{c2})", file.name)
        } else if c1 != c2 {
            format!("{}:{l1}:{c1}-{c2}", file.name)
        } else {
            format!("{}:{l1}:{c1}", file.name)
        })
    }

    /// `msg` prefixed with the GHC location of `sp` when it is known.
    fn located(&self, sp: Span, msg: &str) -> String {
        match self.ghc_loc(sp) {
            Some(l) => format!("{l}: {msg}"),
            None => msg.to_string(),
        }
    }

    /// The failure of a function binding (GHC's `FunRhs`, BUG-0005):
    /// `Non-exhaustive patterns in function f` at all its equations.
    fn fun_fail(&self, clauses: &[&Decl]) -> tast::Fail {
        let (Some(first), Some(last)) = (clauses.first(), clauses.last()) else {
            return tast::Fail::default();
        };
        let Decl::Fun(f, ..) = first else {
            return tast::Fail::default();
        };
        // The name as written: an instance method's binder has an
        // internal name.
        let src = self.src_or(f.span, "");
        let name =
            src.trim_matches(|c: char| c == '(' || c == ')' || c == '`' || c.is_whitespace());
        let name = if name.is_empty() {
            short(&f.name)
        } else {
            name
        };
        tast::Fail::new(
            self.ghc_loc(first.span().to(last.span())),
            format!("Non-exhaustive patterns in function {name}"),
        )
    }

    /// GHC's text of a pattern (its `ppr`, BUG-0005): the structure with
    /// GHC's spacing (`a : _`, `(p, Just q)`, `R {f = x}`), the names and
    /// literals as written, and the parentheses the source has around a
    /// part (GHC keeps them; the renamer drops them).
    pub(crate) fn pat_text(&self, p: &ast::Pat) -> String {
        let mut out = String::new();
        self.write_pat(p, &mut out);
        out
    }

    fn write_pat(&self, p: &ast::Pat, out: &mut String) {
        match &p.kind {
            PatKind::Var(v) => {
                out.push_str(&self.src_or(v.span, achc_rename::display_name(&v.name)))
            }
            PatKind::Wild | PatKind::Error => out.push('_'),
            PatKind::Lit(l) => out.push_str(&self.src_or(p.span, &lit_text(l))),
            PatKind::NegLit(l) => {
                let t = self.src_or(p.span, &format!("-{}", lit_text(l)));
                match t.strip_prefix('-') {
                    Some(r) => {
                        out.push('-');
                        out.push_str(r.trim_start());
                    }
                    None => out.push_str(&t),
                }
            }
            PatKind::Con(c, ps)
                if ps.len() == 2 && !c.span.is_dummy() && ps[0].span.end <= c.span.start =>
            {
                // Written infix (`a : _`, ``x `C` y``).
                self.write_sub(&ps[0], out);
                out.push(' ');
                if is_symbol(&c.name) {
                    out.push_str(&c.name);
                } else {
                    out.push('`');
                    out.push_str(&c.name);
                    out.push('`');
                }
                out.push(' ');
                self.write_sub(&ps[1], out);
            }
            PatKind::Con(c, ps) => {
                write_prefix_name(&c.name, out);
                for q in ps {
                    out.push(' ');
                    self.write_sub(q, out);
                }
            }
            PatKind::OpSeq(items) => {
                for (i, it) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(' ');
                    }
                    match it {
                        ast::OpItem::Operand(q) => self.write_sub(q, out),
                        ast::OpItem::Op(q) => out.push_str(&q.name),
                        ast::OpItem::Neg(_) => out.push('-'),
                    }
                }
            }
            PatKind::Tuple(ps) | PatKind::List(ps) => {
                let tuple = matches!(p.kind, PatKind::Tuple(_));
                out.push(if tuple { '(' } else { '[' });
                for (i, q) in ps.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    self.write_sub(q, out);
                }
                out.push(if tuple { ')' } else { ']' });
            }
            PatKind::As(x, q) => {
                out.push_str(&self.src_or(x.span, achc_rename::display_name(&x.name)));
                out.push('@');
                self.write_sub(q, out);
            }
            PatKind::Lazy(q) => {
                out.push('~');
                self.write_sub(q, out);
            }
            PatKind::Bang(q) => {
                out.push('!');
                self.write_sub(q, out);
            }
            PatKind::Record(c, fs) => {
                write_prefix_name(&c.name, out);
                out.push_str(" {");
                for (i, (f, q)) in fs.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    out.push_str(short(&f.name));
                    if let Some(q) = q {
                        out.push_str(" = ");
                        self.write_sub(q, out);
                    }
                }
                out.push('}');
            }
            PatKind::Paren(q) => {
                out.push('(');
                self.write_pat(q, out);
                out.push(')');
            }
            PatKind::Typed(q, t) => {
                self.write_sub(q, out);
                out.push_str(" :: ");
                let t = self.src_or(t.span, "_");
                out.push_str(&t.split_whitespace().collect::<Vec<_>>().join(" "));
            }
        }
    }

    /// A part of a pattern with the parentheses the source has around it.
    fn write_sub(&self, p: &ast::Pat, out: &mut String) {
        let n = self.parens_around(p.span);
        for _ in 0..n {
            out.push('(');
        }
        self.write_pat(p, out);
        for _ in 0..n {
            out.push(')');
        }
    }

    /// How many parentheses enclose `sp` in the source: `(`s just before
    /// it and `)`s just after it (whitespace aside).
    fn parens_around(&self, sp: Span) -> usize {
        let Some((sm, _)) = &self.sources else {
            return 0;
        };
        let Some(file) = sm.get(sp.file).filter(|_| !sp.is_dummy()) else {
            return 0;
        };
        let text = file.text.as_bytes();
        let (mut i, mut j) = (sp.start as usize, sp.end as usize);
        let mut n = 0;
        loop {
            while i > 0 && text[i - 1].is_ascii_whitespace() {
                i -= 1;
            }
            while j < text.len() && text[j].is_ascii_whitespace() {
                j += 1;
            }
            if i > 0 && j < text.len() && text[i - 1] == b'(' && text[j] == b')' {
                n += 1;
                i -= 1;
                j += 1;
            } else {
                return n;
            }
        }
    }

    /// The source text of `sp`, or `alt` without the source.
    fn src_or(&self, sp: Span, alt: &str) -> String {
        match &self.sources {
            Some((sm, _)) if !sp.is_dummy() && sm.get(sp.file).is_some() => sm.text(sp).to_string(),
            _ => alt.to_string(),
        }
    }

    pub(crate) fn fresh_name(&mut self, base: &str) -> String {
        self.counter += 1;
        format!("{base}{}", self.counter)
    }

    // ---- metas and unification ----

    pub fn fresh(&mut self) -> Ty {
        let m = self.metas.len() as u32;
        self.metas.push(Meta {
            sol: None,
            level: self.level,
            next: Cell::new(m),
        });
        Ty::Meta(m)
    }

    /// A fresh meta for a type that an error already made unknown (see
    /// [`Tc::err_metas`]).
    fn fresh_err(&mut self) -> Ty {
        let t = self.fresh();
        if let Ty::Meta(m) = t {
            self.err_metas.push(m);
        }
        t
    }

    /// Whether `t` mentions a meta that stands for a type made unknown by
    /// an earlier error.
    pub(crate) fn mentions_err_meta(&self, t: &Ty) -> bool {
        if self.err_metas.is_empty() {
            return false;
        }
        let mut mm = Vec::new();
        self.metas_of(t, &mut mm);
        self.err_metas.iter().any(|&e| {
            let mut em = Vec::new();
            self.metas_of(&Ty::Meta(e), &mut em);
            em.iter().any(|m| mm.contains(m))
        })
    }

    pub(crate) fn shallow(&self, t: &Ty) -> Ty {
        let &Ty::Meta(start) = t else {
            return t.clone();
        };
        // The last meta of the chain: unsolved or solved by a non-meta.
        let step = |m: u32| -> Option<u32> {
            let meta = &self.metas[m as usize];
            match (meta.next.get(), &meta.sol) {
                (n, _) if n != m => Some(n),
                (_, Some(Ty::Meta(x))) => Some(*x),
                _ => None,
            }
        };
        let mut last = start;
        while let Some(n) = step(last) {
            last = n;
        }
        let mut m = start;
        while m != last {
            let n = step(m).expect("on the chain");
            self.metas[m as usize].next.set(last);
            m = n;
        }
        match &self.metas[last as usize].sol {
            Some(s) => s.clone(),
            None => Ty::Meta(last),
        }
    }

    pub fn zonk(&self, t: &Ty) -> Ty {
        match self.shallow(t) {
            Ty::App(f, a) => {
                let t = Ty::App(Box::new(self.zonk(&f)), Box::new(self.zonk(&a)));
                // `#FUN #Many a b` is `a -> b`.
                match as_mul_fun(&t) {
                    Some((m, a, b)) if *m == mult_many() => Ty::fun(a.clone(), b.clone()),
                    _ => t,
                }
            }
            Ty::Fun(a, b) => Ty::Fun(Box::new(self.zonk(&a)), Box::new(self.zonk(&b))),
            Ty::Forall(vs, b) => Ty::Forall(vs, Box::new(self.zonk(&b))),
            t => t,
        }
    }

    /// Metas of `t`.
    pub(crate) fn metas_of(&self, t: &Ty, out: &mut Vec<u32>) {
        match self.shallow(t) {
            Ty::Meta(m) => {
                if !out.contains(&m) {
                    out.push(m)
                }
            }
            Ty::App(a, b) | Ty::Fun(a, b) => {
                self.metas_of(&a, out);
                self.metas_of(&b, out);
            }
            Ty::Forall(_, b) => self.metas_of(&b, out),
            _ => {}
        }
    }

    pub(crate) fn meta_level(&self, m: u32) -> u32 {
        self.metas[m as usize].level
    }

    pub(crate) fn set_meta_level(&mut self, m: u32, l: u32) {
        let x = &mut self.metas[m as usize].level;
        if *x > l {
            *x = l;
        }
    }

    pub(crate) fn solve_meta(&mut self, m: u32, t: Ty) {
        self.metas[m as usize].sol = Some(t);
    }

    pub(crate) fn level(&self) -> u32 {
        self.level
    }

    /// Sets the level of new metas; returns the previous one.
    pub(crate) fn set_level(&mut self, l: u32) -> u32 {
        std::mem::replace(&mut self.level, l)
    }

    /// A new dictionary hole for `p`.
    pub(crate) fn want(&mut self, p: Pred, span: Span) -> u32 {
        self.holes += 1;
        let h = self.holes;
        self.wanted.push(Wanted {
            pred: p,
            hole: h,
            span,
            age: self.solving_age.unwrap_or(h),
            depth: self
                .solving_depth
                .map_or(self.refine.len(), |d| d.min(self.refine.len())),
        });
        h
    }

    /// Runs `f` while solving the constraint `w`: a packed dictionary
    /// given after it arose, or a GADT equality given after it arose, is
    /// not used ([`Wanted::age`], [`Wanted::depth`]).
    pub(crate) fn solving<R>(&mut self, w: &Wanted, f: impl FnOnce(&mut Self) -> R) -> R {
        let age = self.solving_age.replace(w.age);
        let depth = self.solving_depth.replace(w.depth);
        let span = self.solving_span.replace(w.span);
        let r = f(self);
        self.solving_age = age;
        self.solving_depth = depth;
        self.solving_span = span;
        r
    }

    /// The occurs check, and the escape of a rank-N rigid variable created
    /// deeper than the meta.
    fn occurs_or_escapes(&mut self, m: u32, level: u32, t: &Ty) -> Result<(), UErr> {
        match self.shallow(t) {
            Ty::Meta(n) => {
                if n == m {
                    return Err(UErr::Occurs);
                }
                let l = &mut self.metas[n as usize].level;
                if *l > level {
                    *l = level;
                }
                Ok(())
            }
            Ty::Var(v) => match self.skolems.get(&v) {
                Some(&(l, _)) if l > level => Err(UErr::Escape(v)),
                _ => Ok(()),
            },
            Ty::App(a, b) | Ty::Fun(a, b) => {
                self.occurs_or_escapes(m, level, &a)?;
                self.occurs_or_escapes(m, level, &b)
            }
            Ty::Forall(_, b) => self.occurs_or_escapes(m, level, &b),
            _ => Ok(()),
        }
    }

    /// Occurs check and level adjustment before binding meta `m`.
    fn occurs(&mut self, m: u32, level: u32, t: &Ty) -> bool {
        match self.shallow(t) {
            Ty::Meta(n) => {
                if n == m {
                    return true;
                }
                let l = &mut self.metas[n as usize].level;
                if *l > level {
                    *l = level;
                }
                false
            }
            Ty::App(a, b) | Ty::Fun(a, b) => self.occurs(m, level, &a) || self.occurs(m, level, &b),
            Ty::Forall(_, b) => self.occurs(m, level, &b),
            _ => false,
        }
    }

    pub(crate) fn unify_raw(&mut self, a: &Ty, b: &Ty) -> Result<(), UErr> {
        let a = self.shallow(a);
        let b = self.shallow(b);
        // Family applications are reduced first (FEAT-0141).
        if self.fams.on
            && let Some(r) = self.unify_fam(&a, &b)
        {
            return r;
        }
        match (&a, &b) {
            (Ty::Meta(x), Ty::Meta(y)) if x == y => Ok(()),
            // Under a GADT refinement, the meta of the inner scope is bound
            // (the other one may be untouchable).
            (Ty::Meta(x), Ty::Meta(y)) if !self.refine.is_empty() => {
                if self.metas[*x as usize].level >= self.metas[*y as usize].level {
                    self.bind_meta(*x, &b)
                } else {
                    self.bind_meta(*y, &a)
                }
            }
            (Ty::Meta(m), t) | (t, Ty::Meta(m)) => self.bind_meta(*m, t),
            (Ty::Var(x), Ty::Var(y)) if x == y => Ok(()),
            (Ty::Con(x), Ty::Con(y)) if x == y => Ok(()),
            (Ty::App(f, x), Ty::App(g, y)) => {
                self.unify_raw(f, g)?;
                self.unify_raw(x, y)
            }
            (Ty::Fun(a1, b1), Ty::Fun(a2, b2)) => {
                self.unify_raw(a1, a2)?;
                self.unify_raw(b1, b2)
            }
            // `a -> b` is `FUN Many a b`.
            (Ty::Fun(a1, b1), t @ Ty::App(..)) | (t @ Ty::App(..), Ty::Fun(a1, b1))
                if as_mul_fun(t).is_some() =>
            {
                let (m, a2, b2) = as_mul_fun(t).unwrap();
                let (m, a2, b2) = (m.clone(), a2.clone(), b2.clone());
                self.unify_raw(&m, &mult_many())?;
                self.unify_raw(a1, &a2)?;
                self.unify_raw(b1, &b2)
            }
            // `m a ~ (r -> a)` with `m := (->) r`.
            (Ty::App(f, x), Ty::Fun(a1, b1)) | (Ty::Fun(a1, b1), Ty::App(f, x)) => {
                let arrow = Ty::App(Box::new(Ty::Con(prim("->"))), a1.clone());
                self.unify_raw(f, &arrow)?;
                self.unify_raw(x, b1)
            }
            // RankNTypes (FEAT-0143): polymorphic types are equal up to the
            // names of their variables (in order), which become the same
            // new rigid variables. They are deeper than every meta here,
            // so none can take them out of the `forall` (an escape).
            (Ty::Forall(vs1, b1), Ty::Forall(vs2, b2)) if vs1.len() == vs2.len() => {
                let mut s1 = Vec::new();
                let mut s2 = Vec::new();
                for (v1, v2) in vs1.iter().zip(vs2) {
                    let base = short(v1).trim_end_matches(|c: char| c == '#' || c.is_ascii_digit());
                    let k = self.fresh_name(&format!("{base}#"));
                    self.skolems.insert(k.clone(), (self.level + 1, None));
                    s1.push((v1.clone(), Ty::Var(k.clone())));
                    s2.push((v2.clone(), Ty::Var(k)));
                }
                self.unify_raw(&b1.subst(&s1), &b2.subst(&s2))
            }
            // A rigid variable refined by a GADT equality is its image
            // there (only where unification would fail otherwise).
            (Ty::Var(v), _) if self.refined(v).is_some() => {
                let t = self.refined(v).unwrap();
                self.unify_raw(&t, &b)
            }
            (_, Ty::Var(v)) if self.refined(v).is_some() => {
                let t = self.refined(v).unwrap();
                self.unify_raw(&a, &t)
            }
            // An existential skolem against another rigid variable is
            // reported as the existential (E0621).
            (Ty::Var(x), Ty::Var(y)) if self.is_existential(y) && !self.is_existential(x) => {
                Err(UErr::Rigid(y.clone()))
            }
            (Ty::Var(v), _) | (_, Ty::Var(v)) => Err(UErr::Rigid(v.clone())),
            _ => Err(UErr::Mismatch),
        }
    }

    /// Binds the meta `m` to `t` after the occurs and escape checks. Under
    /// a GADT refinement, a meta from outside the refining branch is
    /// untouchable.
    pub(crate) fn bind_meta(&mut self, m: u32, t: &Ty) -> Result<(), UErr> {
        let level = self.metas[m as usize].level;
        if !self.refine.is_empty()
            && let Some(u) = self.untouchable
            && level <= u
        {
            // An existential skolem in `t` is reported as its escape.
            let mut vs = Vec::new();
            self.zonk(t).vars(&mut vs);
            if let Some(v) = vs.into_iter().find(|v| {
                matches!(self.skolems.get(v), Some(&(l, Some(ScopeKind::Existential))) if l > level)
            }) {
                return Err(UErr::Escape(v));
            }
            // The code outside the branch may decide the meta (FEAT-0146):
            // the equality waits for it.
            if self.defer_ok {
                if !self.defer_metas.contains(&m) {
                    self.defer_metas.push(m);
                }
                return Ok(());
            }
            return Err(UErr::Untouchable(m));
        }
        self.occurs_or_escapes(m, level, t)?;
        self.metas[m as usize].sol = Some(t.clone());
        self.fams.binds += 1;
        Ok(())
    }

    /// The image of the rigid variable `v` under the GADT refinement, if
    /// it is refined.
    fn refined(&self, v: &str) -> Option<Ty> {
        self.refine
            .iter()
            .find(|r| r.var == v)
            .map(|r| r.ty.clone())
    }

    /// Whether no GADT refinement is active.
    pub(crate) fn refine_is_empty(&self) -> bool {
        self.refine.is_empty()
    }

    /// Whether no equality waits for an untouchable meta (FEAT-0146).
    pub(crate) fn untouched_is_empty(&self) -> bool {
        self.untouched.is_empty()
    }

    /// `t` zonked and normalized under the GADT refinement (just zonked
    /// without one).
    pub(crate) fn refine_norm(&self, t: &Ty) -> Ty {
        self.refine_norm_upto(t, self.refine.len())
    }

    /// `t` zonked and normalized under the GADT equalities in force where
    /// the constraint being solved arose (all of them outside solving).
    pub(crate) fn solve_norm(&self, t: &Ty) -> Ty {
        if self.fams.on {
            return self.norm_fams_or_keep(t);
        }
        self.solve_norm_plain(t)
    }

    /// [`Tc::solve_norm`] without reducing family applications.
    pub(crate) fn solve_norm_plain(&self, t: &Ty) -> Ty {
        let n = self
            .solving_depth
            .map_or(self.refine.len(), |d| d.min(self.refine.len()));
        self.refine_norm_upto(t, n)
    }

    /// `t` zonked and normalized under the first `n` entries of the GADT
    /// refinement.
    fn refine_norm_upto(&self, t: &Ty, n: usize) -> Ty {
        let mut t = self.zonk(t);
        for r in &self.refine[..n] {
            t = t.subst(&[(r.var.clone(), r.ty.clone())]);
        }
        t
    }

    /// Whether `v` is the skolem of an existential type variable bound by a
    /// pattern (FEAT-0140).
    pub(crate) fn is_existential(&self, v: &str) -> bool {
        matches!(self.skolems.get(v), Some((_, Some(ScopeKind::Existential))))
    }

    /// E0621: the existential skolem `v` escapes its alternative or is
    /// matched with another type; `msg` is the message.
    /// `ren` tells apart existential skolems with the same source name
    /// ([`Tc::existential_renaming`]); each of them gets its pattern.
    fn existential_error(
        &self,
        span: Span,
        v: &str,
        msg: String,
        note: String,
        (ren, namesakes): (&[(String, Ty)], &[String]),
    ) -> Diagnostic {
        let mut d = err("E0621", span, msg).with_note(note);
        let mut vs = vec![v.to_string()];
        vs.extend(
            ren.iter()
                .map(|r| r.0.clone())
                .filter(|x| x != v && self.is_existential(x)),
        );
        for x in &vs {
            if let Some((k, psp)) = self.skolem_origin.get(x) {
                d = d.with_secondary(
                    *psp,
                    format!(
                        "`{}` is bound by this pattern of the constructor `{}`",
                        renamed(x, ren),
                        short(k)
                    ),
                );
            }
        }
        if vs.len() > 1 {
            d = d.with_note(format!(
                "{} are different existential types",
                vs.iter()
                    .map(|x| format!("`{}`", renamed(x, ren)))
                    .collect::<Vec<_>>()
                    .join(" and ")
            ));
        }
        // The other variable of the same name (BUG-0059).
        for x in namesakes {
            d = d.with_note(format!(
                "`{}` is a rigid type variable bound by {}",
                achc_rename::display_name(x),
                self.rigid_origin(x)
            ));
        }
        d.with_note(
            "an existential type is only known inside the alternative that matches its \
             constructor",
        )
    }

    /// Distinct existential skolems of `tys` with the same source name,
    /// renamed apart for a message as GHC does (`a`, `a1`): the first keeps
    /// its name. Empty when there are none (always for programs without
    /// existential constructors).
    fn existential_renaming(&self, tys: &[&Ty]) -> Vec<(String, Ty)> {
        let mut vs = Vec::new();
        for t in tys {
            t.vars(&mut vs);
        }
        if !vs.iter().any(|v| self.is_existential(v)) {
            return Vec::new();
        }
        // The other type variables keep their names: an existential with
        // the same name is renamed (`a` and `a1`, BUG-0059).
        let mut used: Vec<String> = Vec::new();
        for v in vs.iter().filter(|v| !self.is_existential(v)) {
            let n = achc_rename::display_name(v).to_string();
            if !used.contains(&n) {
                used.push(n);
            }
        }
        // The skolem bound first keeps the plain name, in every message.
        vs.retain(|v| self.is_existential(v));
        vs.sort_by_key(|v| {
            v.rsplit_once('#')
                .and_then(|(_, n)| n.parse::<u64>().ok())
                .unwrap_or(0)
        });
        vs.dedup();
        let mut plain: Vec<(String, &String)> = Vec::new();
        let mut clashed: Vec<String> = Vec::new();
        let mut ren = Vec::new();
        for v in &vs {
            let base = achc_rename::display_name(v).to_string();
            if !used.contains(&base) {
                used.push(base.clone());
                plain.push((base, v));
                continue;
            }
            // A name no other variable has (`a1`, `a2`, …).
            let name = (1..)
                .map(|i| format!("{base}{i}"))
                .find(|n| !used.contains(n))
                .expect("an unused name");
            used.push(name.clone());
            ren.push((v.clone(), Ty::Var(name)));
            if !clashed.contains(&base) {
                clashed.push(base);
            }
        }
        // The existential keeping a name that another one took too is
        // listed, so its pattern is shown.
        for (base, v) in plain {
            if clashed.contains(&base) {
                ren.push((v.clone(), Ty::Var(base)));
            }
        }
        ren
    }

    /// The rigid type variables of `tys` that are not existential but have
    /// the name of an existential one (renamed apart in messages).
    fn rigid_namesakes(&self, tys: &[&Ty]) -> Vec<String> {
        let mut vs = Vec::new();
        for t in tys {
            t.vars(&mut vs);
        }
        let ex: Vec<&str> = vs
            .iter()
            .filter(|v| self.is_existential(v))
            .map(|v| achc_rename::display_name(v))
            .collect();
        let mut out: Vec<String> = Vec::new();
        for v in &vs {
            if !self.is_existential(v)
                && ex.contains(&achc_rename::display_name(v))
                && !out.contains(v)
            {
                out.push(v.clone());
            }
        }
        out
    }

    /// Unifies `expected` with `actual`, reporting at `span`.
    pub fn unify(&mut self, span: Span, expected: &Ty, actual: &Ty) -> bool {
        if !self.refine.is_empty() && self.untouchable.is_some() {
            return self.unify_deferring(span, expected, actual);
        }
        self.unify_reporting(span, expected, actual)
    }

    fn unify_reporting(&mut self, span: Span, expected: &Ty, actual: &Ty) -> bool {
        if !self.fams.on {
            return self.unify_in(span, expected, actual);
        }
        // An equality deferred on a family application reports here.
        let saved = self.fams.span.replace(span);
        let r = self.unify_in(span, expected, actual);
        self.fams.span = saved;
        r
    }

    /// [`Tc::unify`] inside a branch with GADT equalities (FEAT-0146): an
    /// equality that would bind a meta from outside the branch is kept,
    /// with the branch's equalities, until the enclosing implication
    /// closes. The code after the branch may decide the meta (`let y =
    /// case e of { I _ -> x; _ -> 0 } in y` with the result `Int`, as in
    /// GHC); one that nothing decides is bound there to the type of the
    /// equality ([`Tc::settle_untouched`]).
    fn unify_deferring(&mut self, span: Span, expected: &Ty, actual: &Ty) -> bool {
        let ok = std::mem::replace(&mut self.defer_ok, true);
        let saved = std::mem::take(&mut self.defer_metas);
        let r = self.unify_reporting(span, expected, actual);
        let metas = std::mem::replace(&mut self.defer_metas, saved);
        self.defer_ok = ok;
        if r && !metas.is_empty() {
            self.defer_untouched(span, expected, actual, metas);
        }
        r
    }

    fn defer_untouched(&mut self, span: Span, expected: &Ty, actual: &Ty, metas: Vec<u32>) {
        // The types as the branch sees them, for a message.
        let (ze, za) = (self.zonk(expected), self.zonk(actual));
        let shown = (show(&self.for_display(&ze)), show(&self.for_display(&za)));
        self.untouched.push(UntouchedEq {
            span,
            expected: expected.clone(),
            actual: actual.clone(),
            refine: self.refine.clone(),
            untouchable: self.untouchable.unwrap_or(0),
            metas,
            shown,
        });
    }

    /// Checks again the equalities deferred on untouchable metas
    /// (FEAT-0146), each under the equalities of its branch, when an
    /// implication closes. As in GHC, a meta from outside a branch is not
    /// inferred from the branch's equalities: only the code outside the
    /// alternatives decides it. An equality whose metas are decided is
    /// checked (a mismatch is an ordinary type error there); one that
    /// still needs a meta of a level above `level` (any meta with `None`,
    /// at the top), whose uses have all been seen, is E0620; one that
    /// needs a meta from further out waits for the enclosing implication.
    pub(crate) fn settle_untouched(&mut self, level: Option<u32>) {
        if self.untouched.is_empty() {
            return;
        }
        let eqs = std::mem::take(&mut self.untouched);
        let refine = std::mem::take(&mut self.refine);
        let untouchable = self.untouchable;
        let mut reported: Vec<u32> = Vec::new();
        for e in eqs {
            // As in the branch: the metas born in it can be bound (an
            // equality there may decide them), those from outside are
            // deferred again while open.
            self.refine = e.refine.clone();
            self.untouchable = Some(e.untouchable);
            let n = self.untouched.len();
            self.unify(e.span, &e.expected, &e.actual);
            if self.untouched.len() == n {
                continue;
            }
            let d = self.untouched.pop().expect("a deferred equality");
            let local = d
                .metas
                .iter()
                .copied()
                .find(|m| level.is_none_or(|l| self.meta_level(*m) > l));
            let Some(m) = local else {
                self.untouched.push(d);
                continue;
            };
            if !reported.contains(&m) {
                reported.push(m);
                // The meta as the branch saw it (the message's types).
                let seen = e
                    .metas
                    .iter()
                    .copied()
                    .find(|x| matches!(self.shallow(&Ty::Meta(*x)), Ty::Meta(y) if y == m))
                    .unwrap_or(m);
                let shown = (e.shown.0.as_str(), e.shown.1.as_str());
                let diag = self.untouchable_error(e.span, seen, shown);
                self.error(diag);
                // Its type is unknown: no follow-up errors.
                self.err_metas.push(m);
            }
        }
        self.refine = refine;
        self.untouchable = untouchable;
    }

    /// The metas of the equalities deferred on untouchable metas
    /// (FEAT-0146): not generalized, nor defaulted. With `outer`, only
    /// those from outside the equality's branch.
    pub(crate) fn untouched_metas(&self, outer: bool) -> Vec<u32> {
        let mut ms = Vec::new();
        for e in &self.untouched {
            let mut es = Vec::new();
            self.metas_of(&e.expected, &mut es);
            self.metas_of(&e.actual, &mut es);
            for m in es {
                if (!outer || self.meta_level(m) <= e.untouchable) && !ms.contains(&m) {
                    ms.push(m);
                }
            }
        }
        ms
    }

    /// Unification that only propagates a type (the result is ignored):
    /// an application of a type family that does not reduce is a mismatch
    /// here rather than a deferred equality.
    pub(crate) fn unify_hint(&mut self, a: &Ty, b: &Ty) {
        let saved = std::mem::replace(&mut self.fams.no_defer, true);
        let _ = self.unify_raw(a, b);
        self.fams.no_defer = saved;
    }

    fn unify_in(&mut self, span: Span, expected: &Ty, actual: &Ty) -> bool {
        // A linear (or `%0`) function can be used where an unrestricted one
        // is expected (not under other type constructors: variance).
        if let Ty::Fun(ea, eb) = self.shallow(expected)
            && let a = self.shallow(actual)
            && let Some((m, aa, ab)) = as_mul_fun(&a)
            && matches!(self.shallow(m), Ty::Con(c) if is_mult_con(&c))
        {
            let (aa, ab) = (aa.clone(), ab.clone());
            if self.unify_raw(&ea, &aa).is_ok() && self.unify_raw(&eb, &ab).is_ok() {
                return true;
            }
        }
        match self.unify_raw(expected, actual) {
            Ok(()) => true,
            Err(e) => {
                let (ze, za) = (self.zonk(expected), self.zonk(actual));
                let ren = self.existential_renaming(&[&ze, &za]);
                let namesakes = if ren.is_empty() {
                    Vec::new()
                } else {
                    self.rigid_namesakes(&[&ze, &za])
                };
                let ex = show(&self.for_display(&ze.subst(&ren)));
                let ac = show(&self.for_display(&za.subst(&ren)));
                let untouchable = matches!(e, UErr::Untouchable(_));
                let d = match e {
                    UErr::Mismatch => err(
                        "E0601",
                        span,
                        format!("couldn't match expected type `{ex}` with actual type `{ac}`"),
                    ),
                    UErr::Rigid(v) if self.is_existential(&v) => self.existential_error(
                        span,
                        &v,
                        format!("couldn't match expected type `{ex}` with actual type `{ac}`"),
                        format!(
                            "`{}` is an existential type variable: a type of a field that only \
                             its constructor knows",
                            renamed(&v, &ren)
                        ),
                        (&ren, &namesakes),
                    ),
                    UErr::Rigid(v) => err(
                        "E0604",
                        span,
                        format!("couldn't match expected type `{ex}` with actual type `{ac}`"),
                    )
                    .with_note(format!(
                        "`{}` is a rigid type variable bound by {}",
                        achc_rename::display_name(&v),
                        self.rigid_origin(&v)
                    )),
                    UErr::Escape(v) => {
                        let name = achc_rename::display_name(&v);
                        let name = name.trim_end_matches(|c: char| c == '#' || c.is_ascii_digit());
                        let kind = self.skolems.get(&v).and_then(|s| s.1);
                        if kind == Some(ScopeKind::Borrow) {
                            err(
                                "E0320",
                                span,
                                format!(
                                    "a borrow escapes its scope: the region `{name}` would occur in the result `{ac}`"
                                ),
                            )
                            .with_note(
                                "a borrow (`Ref`/`MutRef`), or a function or computation using it, \
                                 cannot leave the `borrow` that created it",
                            )
                            .with_help(
                                "return a value read through the borrow instead (e.g. `Ur <$> index a i`)",
                            )
                        } else if kind == Some(ScopeKind::Region) {
                            err(
                                "E0320",
                                span,
                                format!(
                                    "a region value escapes its scope: the region `{name}` would occur in the result `{ac}`"
                                ),
                            )
                            .with_note(
                                "the arena, its handles (`In`/`RefIn`) and computations using them \
                                 (`RIO`) cannot leave the `withRegion` that created them: the region \
                                 is freed when it ends",
                            )
                            .with_help("return a value read from the region instead (e.g. with `readIn`)")
                        } else if kind == Some(ScopeKind::Existential) {
                            self.existential_error(
                                span,
                                &v,
                                format!(
                                    "the existential type variable `{}` would escape its scope",
                                    renamed(&v, &ren)
                                ),
                                format!(
                                    "couldn't match expected type `{ex}` with actual type `{ac}`"
                                ),
                                (&ren, &namesakes),
                            )
                        } else if kind == Some(ScopeKind::Pointer) {
                            err(
                                "E0320",
                                span,
                                format!(
                                    "a borrowed pointer escapes its scope: the scope `{name}` would occur in the result `{ac}`"
                                ),
                            )
                            .with_note(
                                "a borrowed C pointer (`BorrowedPtr`), or a function or computation \
                                 using it (`BorrowIO`), cannot leave the `withBorrowed` / \
                                 `withBorrowedIO` that lent it: the owner may free the pointer after",
                            )
                            .with_help("return a value read through the pointer instead")
                        } else {
                            err(
                                "E0604",
                                span,
                                format!(
                                    "couldn't match expected type `{ex}` with actual type `{ac}`"
                                ),
                            )
                            .with_note(format!(
                                "the type variable `{name}` of a polymorphic argument would escape its scope"
                            ))
                        }
                    }
                    UErr::Untouchable(m) => self.untouchable_error(span, m, (&ex, &ac)),
                    UErr::Occurs => err(
                        "E0602",
                        span,
                        format!("cannot construct the infinite type `{ex} ~ {ac}`"),
                    )
                    .with_help("a value is used both as a whole and as a part of itself"),
                };
                // The refinements the types depend on (none without GADT
                // equalities).
                let mut vs = Vec::new();
                ze.vars(&mut vs);
                za.vars(&mut vs);
                let mut d = d;
                for r in &self.refine {
                    if !untouchable && vs.contains(&r.var) {
                        d = d.with_note(format!(
                            "here `{}` is `{}`, by the equality of the pattern of the GADT \
                             constructor `{}`",
                            achc_rename::display_name(&r.var),
                            show(&self.refine_norm(&Ty::Var(r.var.clone()))),
                            short(&r.con)
                        ));
                    }
                }
                // What the family applications are (FEAT-0141).
                if self.fams.on {
                    for t in [&ze, &za] {
                        if let Some(n) = self.fam_note(t) {
                            d = d.with_note(n);
                        }
                    }
                }
                self.error(d);
                false
            }
        }
    }

    /// E0620: the meta `m` from outside a branch with GADT equalities would
    /// have to be inferred inside it (`ex` / `ac` are the types unified).
    fn untouchable_error(&self, span: Span, m: u32, (ex, ac): (&str, &str)) -> Diagnostic {
        let mut d = match self.refine.last() {
            Some(r) => err(
                "E0620",
                span,
                format!(
                    "the type `{}` would have to be inferred from the equality `{} ~ {}` of \
                     the pattern of the GADT constructor `{}`",
                    show(&Ty::Meta(m)),
                    achc_rename::display_name(&r.var),
                    show(&r.ty),
                    short(&r.con)
                ),
            )
            .with_secondary(r.span, "the equality is given by this pattern"),
            None => err(
                "E0620",
                span,
                "a type would have to be inferred from a GADT equality",
            ),
        };
        d = d.with_note(format!(
            "couldn't match expected type `{ex}` with actual type `{ac}`"
        ));
        d = d.with_note(
            "a type from outside an alternative with type equalities is not inferred from \
             them: only the code outside the alternatives decides it",
        );
        d.with_help("add a type signature to the enclosing binding or annotate the expression")
    }

    pub fn instantiate(&mut self, s: &Scheme) -> (Ty, Vec<Ty>) {
        let (t, inst, _) = self.instantiate_q(s);
        (t, inst)
    }

    /// Instantiates a scheme with fresh metas, also its constraints.
    pub fn instantiate_q(&mut self, s: &Scheme) -> (Ty, Vec<Ty>, Vec<Pred>) {
        let inst: Vec<Ty> = s.vars.iter().map(|_| self.fresh()).collect();
        let sub: Vec<(String, Ty)> = s.vars.iter().cloned().zip(inst.iter().cloned()).collect();
        let preds = s.preds.iter().map(|p| p.subst(&sub)).collect();
        (s.ty.subst(&sub), inst, preds)
    }

    /// `name @inst` applied to a dictionary hole per constraint.
    fn global_ref(&mut self, name: &str, s: &Scheme, span: Span) -> (tast::Expr, Ty) {
        let (t, inst, preds) = self.instantiate_q(s);
        let mut e = tast::Expr::Global(name.to_string(), inst);
        for p in preds {
            let h = self.want(p, span);
            e = tast::Expr::App(Box::new(e), Box::new(tast::Expr::Hole(h)));
        }
        (e, t)
    }

    /// Metas of `t` above the current level.
    fn gen_metas(&self, t: &Ty, out: &mut Vec<u32>) {
        match self.shallow(t) {
            Ty::Meta(m) => {
                if self.metas[m as usize].level > self.level && !out.contains(&m) {
                    out.push(m);
                }
            }
            Ty::App(a, b) | Ty::Fun(a, b) => {
                self.gen_metas(&a, out);
                self.gen_metas(&b, out);
            }
            _ => {}
        }
    }

    fn lower_levels(&mut self, t: &Ty) {
        let level = self.level;
        let _ = self.occurs(u32::MAX, level, t);
    }

    // ---- types from the AST ----

    /// Converts a source type; `tvs` maps source type variables.
    pub fn ast_ty(&mut self, t: &ast::Type, tvs: &mut Vec<(String, Ty)>, bind_new: bool) -> Ty {
        match &t.kind {
            TypeKind::Var(v) => {
                if let Some((_, ty)) = tvs.iter().rev().find(|(n, _)| n == v) {
                    return ty.clone();
                }
                if bind_new {
                    let ty = Ty::Var(self.fresh_name(&format!("{v}#")));
                    tvs.push((v.clone(), ty.clone()));
                    ty
                } else {
                    self.error(err(
                        "E0201",
                        t.span,
                        format!("type variable `{v}` is not in scope"),
                    ));
                    self.fresh()
                }
            }
            TypeKind::Con(_) | TypeKind::App(..) => {
                let (h, args) = achc_syntax::parser::flatten_tyapp(t);
                let args: Vec<Ty> = args.iter().map(|a| self.ast_ty(a, tvs, bind_new)).collect();
                let TypeKind::Con(q) = &h.kind else {
                    let h = self.ast_ty(h, tvs, bind_new);
                    return args
                        .into_iter()
                        .fold(h, |f, a| Ty::App(Box::new(f), Box::new(a)));
                };
                let name = q.text();
                if let Some((ps, body)) = self.synonyms.get(&name).cloned() {
                    if args.len() < ps.len() {
                        self.error(err(
                            "E0603",
                            t.span,
                            format!(
                                "type synonym `{}` should have {} arguments, but has been given {}",
                                short(&name),
                                ps.len(),
                                args.len()
                            ),
                        ));
                        return self.fresh();
                    }
                    let mut sub: Vec<(String, Ty)> =
                        ps.iter().cloned().zip(args.iter().cloned()).collect();
                    let body = self.ast_ty(&body, &mut sub, false);
                    return args[ps.len()..]
                        .iter()
                        .cloned()
                        .fold(body, |f, a| Ty::App(Box::new(f), Box::new(a)));
                }
                if name == prim("->") && args.len() == 2 {
                    return Ty::fun(args[0].clone(), args[1].clone());
                }
                // A family is applied to all its arguments (FEAT-0141).
                if let Some(f) = self.fams.map.get(&name) {
                    if args.len() < f.arity {
                        let arity = f.arity;
                        self.error(err(
                            "E0628",
                            t.span,
                            format!(
                                "the family `{}` should have {arity} argument{}, but has been given {}",
                                short(&name),
                                if arity == 1 { "" } else { "s" },
                                args.len()
                            ),
                        ));
                        return self.fresh();
                    }
                    return Ty::con(&name, args);
                }
                if let Some(n) = tuple_arity(&name) {
                    self.ensure_tuple(n);
                }
                if !self.datas.contains_key(&name) && name != prim("->") {
                    self.error(err(
                        "E0201",
                        q.span,
                        format!("type `{}` is not defined", short(&name)),
                    ));
                }
                Ty::con(&name, args)
            }
            TypeKind::Fun(a, b) => {
                // A context in an argument (`(KnownNat n => r) -> r`) is a
                // nested one, as under an implicit `forall` without
                // variables (GHC's rank-2 type): dictionary arrows.
                let a = if matches!(a.kind, TypeKind::Qual(..)) {
                    let nested = ast::Type {
                        kind: TypeKind::Forall(Vec::new(), a.clone()),
                        span: a.span,
                    };
                    self.ast_ty(&nested, tvs, bind_new)
                } else {
                    self.ast_ty(a, tvs, bind_new)
                };
                let b = self.ast_ty(b, tvs, bind_new);
                Ty::fun(a, b)
            }
            TypeKind::List(a) => {
                let a = self.ast_ty(a, tvs, bind_new);
                Ty::list(a)
            }
            TypeKind::Tuple(ts) => {
                let args: Vec<Ty> = ts.iter().map(|a| self.ast_ty(a, tvs, bind_new)).collect();
                let tc = self.ensure_tuple(args.len());
                Ty::con(&tc, args)
            }
            TypeKind::Qual(ctx, b) => {
                for c in &self.expand_constraints(ctx) {
                    if let Some(p) = self.constraint(c, tvs, bind_new) {
                        self.qual_preds.push(p);
                    }
                }
                self.ast_ty(b, tvs, bind_new)
            }
            TypeKind::Kinded(b, _) => self.ast_ty(b, tvs, bind_new),
            // A promoted data constructor (DataKinds, FEAT-0142): a type
            // constructor of its own name with a tick.
            TypeKind::Promoted(q) => Ty::Con(format!("'{}", q.text())),
            TypeKind::Lit(ast::TyLit::Nat(n)) => {
                crate::typelits::nat_ty(&crate::typelits::Nat::from_u128(*n))
            }
            TypeKind::Lit(ast::TyLit::Symbol(s)) => crate::typelits::symbol_ty(s),
            TypeKind::PromotedList(ts) => {
                let ts: Vec<Ty> = ts.iter().map(|a| self.ast_ty(a, tvs, bind_new)).collect();
                ts.into_iter()
                    .rev()
                    .fold(Ty::Con(format!("'{}", prim("[]"))), |r, x| {
                        Ty::con(&format!("'{}", prim(":")), vec![x, r])
                    })
            }
            TypeKind::PromotedTuple(ts) => {
                let args: Vec<Ty> = ts.iter().map(|a| self.ast_ty(a, tvs, bind_new)).collect();
                Ty::con(&format!("'{}", tuple_tc(args.len())), args)
            }
            // Resolved by the renamer.
            TypeKind::OpSeq(_) => self.fresh(),
            TypeKind::MulFun(m, a, b) => {
                let m = match m {
                    ast::Multiplicity::One => mult_one(),
                    ast::Multiplicity::Zero => mult_zero(),
                    ast::Multiplicity::Many => mult_many(),
                    ast::Multiplicity::Var(v) => {
                        let vt = ast::Type {
                            kind: TypeKind::Var(v.clone()),
                            span: t.span,
                        };
                        self.ast_ty(&vt, tvs, bind_new)
                    }
                };
                let a = self.ast_ty(a, tvs, bind_new);
                let b = self.ast_ty(b, tvs, bind_new);
                mul_fun(m, a, b)
            }
            TypeKind::Forall(vs, b) => {
                // A nested `forall` (RankNTypes): a polymorphic argument
                // or field.
                let n0 = tvs.len();
                let mut names = Vec::new();
                // Variables only in kinds are kind variables (FEAT-0142).
                let kvs = crate::kinds::ast_kind_vars(t);
                let vs: Vec<_> = vs.iter().filter(|(v, _)| !kvs.contains(&v.name)).collect();
                for (v, k) in vs {
                    let n = self.fresh_name(&format!("{}#", v.name));
                    self.note_tyvar_kind(&n, k.as_ref());
                    tvs.push((v.name.clone(), Ty::Var(n.clone())));
                    names.push(n);
                }
                let saved = std::mem::take(&mut self.qual_preds);
                let body = self.ast_ty(b, tvs, bind_new);
                let preds = std::mem::replace(&mut self.qual_preds, saved);
                // The context becomes dictionary arrows in front of the
                // body, as the methods of class dictionaries (FEAT-0155).
                let body = preds
                    .iter()
                    .rev()
                    .fold(body, |t, p| Ty::fun(p.dict_ty(), t));
                // Variables first seen in the body stay in scope.
                tvs.drain(n0..n0 + names.len());
                if names.is_empty() && preds.is_empty() {
                    body
                } else {
                    Ty::Forall(names, Box::new(body))
                }
            }
        }
    }

    /// A class constraint `C t` of a context.
    pub(crate) fn constraint(
        &mut self,
        c: &ast::Constraint,
        tvs: &mut Vec<(String, Ty)>,
        bind_new: bool,
    ) -> Option<Pred> {
        let class = c.class.text();
        if class == prim("~") {
            // Equalities in signatures and instances (FEAT-0141) and in
            // constructor contexts (FEAT-0140) are read elsewhere.
            self.error(
                err(
                    "E0624",
                    c.class.span,
                    "a type equality `~` in this context is not supported yet",
                )
                .with_note(
                    "a type equality is supported in the context of a type signature, an \
                     instance or a GADT constructor",
                ),
            );
            return None;
        }
        if !self.classes.contains_key(&class) {
            self.error(err(
                "E0201",
                c.class.span,
                format!("class `{}` is not defined", short(&class)),
            ));
            return None;
        }
        let n = self.classes[&class].vars.len();
        if c.types.len() != n {
            self.error(err(
                "E0001",
                c.class.span,
                format!(
                    "the class `{}` takes {n} type argument{}, but the constraint has {}",
                    short(&class),
                    if n == 1 { "" } else { "s" },
                    c.types.len()
                ),
            ));
            return None;
        }
        let tys = c
            .types
            .iter()
            .map(|t| self.ast_ty(t, tvs, bind_new))
            .collect();
        Some(Pred::new(&class, pack_class_tys(tys)))
    }

    /// A signature type: its outermost `forall` binds variables (that
    /// shadow the scoped ones) instead of making a nested polymorphic type.
    /// Returns the explicitly bound variables.
    pub(crate) fn ast_sig_ty(
        &mut self,
        t: &ast::Type,
        tvs: &mut Vec<(String, Ty)>,
    ) -> (Ty, Vec<(String, Ty)>) {
        match &t.kind {
            TypeKind::Forall(vs, b) => {
                let mut bound = Vec::new();
                // Variables only in kinds are kind variables (FEAT-0142).
                let kvs = crate::kinds::ast_kind_vars(t);
                for (v, k) in vs {
                    if kvs.contains(&v.name) {
                        continue;
                    }
                    let n = self.fresh_name(&format!("{}#", v.name));
                    self.note_tyvar_kind(&n, k.as_ref());
                    let ty = Ty::Var(n);
                    tvs.push((v.name.clone(), ty.clone()));
                    bound.push((v.name.clone(), ty));
                }
                let (ty, more) = self.ast_sig_ty(b, tvs);
                bound.extend(more);
                (ty, bound)
            }
            TypeKind::Qual(ctx, b) => {
                for c in &self.expand_constraints(ctx) {
                    // An equality (FEAT-0141): solved by the caller.
                    if let Some(eq) = self.equality(c, tvs, true) {
                        self.qual_eqs.push(eq);
                    } else if let Some(p) = self.constraint(c, tvs, true) {
                        self.qual_preds.push(p);
                    }
                }
                self.ast_sig_ty(b, tvs)
            }
            _ => (self.ast_ty(t, tvs, true), Vec::new()),
        }
    }

    /// The scheme of a type signature.
    pub fn sig_scheme(&mut self, t: &ast::Type) -> Scheme {
        self.sig_scheme_scoped(t).0
    }

    /// The scheme of a type signature and the type variables its explicit
    /// `forall` brings into scope over the definition. Type variables
    /// already in scope are not generalized.
    pub(crate) fn sig_scheme_scoped(&mut self, t: &ast::Type) -> (Scheme, Vec<(String, Ty)>) {
        let scoped = self.scoped.clone();
        self.check_sig_kinds(t, &scoped);
        let mut tvs = self.scoped.clone();
        let n0 = tvs.len();
        let saved = std::mem::take(&mut self.qual_preds);
        let saved_eqs = std::mem::take(&mut self.qual_eqs);
        let (ty, bound) = self.ast_sig_ty(t, &mut tvs);
        let preds = std::mem::replace(&mut self.qual_preds, saved);
        let eqs = std::mem::replace(&mut self.qual_eqs, saved_eqs);
        let mut s = Scheme {
            vars: tvs
                .drain(n0..)
                .filter_map(|(_, t)| match t {
                    Ty::Var(v) => Some(v),
                    _ => None,
                })
                .collect(),
            preds,
            ty,
        };
        let mut bound = bound;
        // The equalities of the context are solved for the signature's
        // variables (FEAT-0141, 14-achc-advanced.md §2.7): `(F a ~ b) =>
        // a -> b` is `a -> F a`.
        if !eqs.is_empty() {
            let sub = self.given_eqs_sub(&eqs, &s.vars);
            if !sub.is_empty() {
                s.ty = s.ty.subst(&sub);
                s.preds = s.preds.iter().map(|p| p.subst(&sub)).collect();
                s.vars.retain(|v| !sub.iter().any(|(n, _)| n == v));
                for (_, t) in bound.iter_mut() {
                    *t = t.subst(&sub);
                }
            }
        }
        (s, bound)
    }

    // ---- declarations ----

    /// Data types, synonyms and foreign imports of all modules.
    pub fn declare_types(&mut self, modules: &[(String, Vec<Decl>)]) {
        self.declare_families(modules);
        for (m, decls) in modules {
            for d in decls {
                match d {
                    Decl::Data(dd) => {
                        let name = format!("{m}.{}", dd.name.name);
                        // With `data T :: K where`, also the parameters of `K`.
                        let ps: Vec<String> = dd.all_params().into_iter().map(|p| p.0).collect();
                        let n = ps.len();
                        if let Some(k) = &dd.kind_sig {
                            let mut r = k;
                            while let ast::KindSig::Arrow(_, b) = r {
                                r = b;
                            }
                            // `data T :: Type -> LType where` as with a
                            // standalone kind signature.
                            if *r == ast::KindSig::LType {
                                self.ltype_datas.insert(name.clone(), n);
                                if m.starts_with("Unsafe.") {
                                    self.resource_datas.insert(name.clone(), n);
                                }
                                self.has_ltype = true;
                            }
                        }
                        self.add_data(&name, ps, vec![Kind::Star; n], dd.newtype);
                    }
                    Decl::TypeSyn(n, ps, t, _) => {
                        let name = format!("{m}.{}", n.name);
                        self.synonyms.insert(
                            name.clone(),
                            (ps.iter().map(|p| p.name.clone()).collect(), t.clone()),
                        );
                        self.syn_module.insert(name, m.clone());
                    }
                    Decl::Class(c) => self.declare_class_name(m, c),
                    _ => {}
                }
            }
        }
        self.declare_family_eqns(modules);
        for (m, decls) in modules {
            for d in decls {
                if let Decl::KindSig(n, k, sp) = d {
                    let name = format!("{m}.{}", n.name);
                    // A data type, class, synonym or family (FEAT-0142).
                    if !self.datas.contains_key(&name)
                        && !self.synonyms.contains_key(&name)
                        && !self.fams.map.contains_key(&name)
                    {
                        self.error(err(
                            "E0201",
                            *sp,
                            format!(
                                "the kind signature is for `{}`, which is not a type of this module",
                                n.name
                            ),
                        ));
                        continue;
                    }
                    let mut arity = 0;
                    let mut r = k;
                    while let ast::KindSig::Arrow(_, b) = r {
                        arity += 1;
                        r = b;
                    }
                    if *r == ast::KindSig::LType {
                        if m.starts_with("Unsafe.") {
                            self.resource_datas.insert(name.clone(), arity);
                        }
                        self.ltype_datas.insert(name, arity);
                        self.has_ltype = true;
                    } else if m.starts_with("Unsafe.") {
                        // Only the escape hatches may declare a type with
                        // linear-only fields shareable.
                        self.type_datas.insert(name);
                    }
                }
            }
        }
        // The kinds of the declarations, before the constructors' types
        // (their representation kinds) are built (FEAT-0142).
        self.infer_kinds(modules);
        self.apply_inferred_kinds();
        for (m, decls) in modules {
            for d in decls {
                match d {
                    Decl::Data(dd) => self.data_cons(m, dd),
                    Decl::Foreign(f) if f.import => {
                        let s = self.sig_scheme(&f.ty);
                        if f.ext.is_some()
                            && let Some((msg, note)) = crate::externs::violation(&s.ty)
                        {
                            self.error(
                                Diagnostic::error(msg)
                                    .with_code("E0619")
                                    .with_label(f.span, format!("in the type of `{}`", f.name.name))
                                    .with_note(note),
                            );
                        }
                        let name = format!("{m}.{}", f.name.name);
                        self.globals.insert(name.clone(), s.clone());
                        let tvs = s
                            .vars
                            .iter()
                            .map(|v| (v.clone(), kind_of(v, &s.ty)))
                            .collect();
                        self.out.foreigns.push(tast::Foreign {
                            name,
                            callconv: f.callconv.name.clone(),
                            entity: f.entity.clone().unwrap_or_else(|| f.name.name.clone()),
                            tvs,
                            ty: s.ty,
                            span: f.span,
                            ext: f.ext.is_some(),
                            link: f.ext.as_ref().and_then(|x| x.link.clone()),
                        });
                    }
                    Decl::Foreign(f) => {
                        self.error(err("E0001", f.span, "`foreign export` is not supported"))
                    }
                    _ => {}
                }
            }
        }
    }

    fn data_cons(&mut self, m: &str, dd: &ast::DataDecl) {
        let name = format!("{m}.{}", dd.name.name);
        // With `data T :: K where`, also the parameters of `K`.
        let all_params = dd.all_params();
        let params: Vec<String> = all_params.iter().map(|p| p.0.clone()).collect();
        let mut tvs: Vec<(String, Ty)> = params
            .iter()
            .map(|p| (p.clone(), Ty::Var(p.clone())))
            .collect();
        let mut tcons = Vec::new();
        if dd.newtype {
            let ok = dd.cons.len() == 1
                && match &dd.cons[0].fields {
                    ConFields::Plain(fs) => fs.len() == 1,
                    ConFields::Record(fs) => fs.len() == 1 && fs[0].0.len() == 1,
                };
            if !ok {
                self.error(err(
                    "E0603",
                    dd.span,
                    "a newtype must have exactly one constructor with exactly one field",
                ));
            }
        }
        for c in &dd.cons {
            let cname = format!("{m}.{}", c.name.name);
            let h98 = c.forall.is_none() && c.context.is_empty() && c.result.is_none();
            let (fields, strict, names, norm) = if h98 {
                let (f, s, n) = self.con_fields(m, c, &mut tvs);
                (f, s, n, ConNorm::default())
            } else {
                self.con_normal_form(m, &name, &params, dd.newtype, c)
            };
            for (i, f) in names.iter().enumerate() {
                if let Some(f) = f {
                    self.fields
                        .entry(f.clone())
                        .or_default()
                        .push((cname.clone(), i));
                }
            }
            // The value stores the context's dictionaries (lazily) before
            // the source fields.
            let ndicts = norm.ctx.len();
            let mut core_fields: Vec<Ty> = norm.ctx.iter().map(Pred::dict_ty).collect();
            core_fields.extend(fields.iter().cloned());
            let mut core_strict = vec![false; ndicts];
            core_strict.extend(strict.iter().copied());
            self.datas.get_mut(&name).unwrap().cons.push(cname.clone());
            self.cons.insert(
                cname.clone(),
                ConInfo {
                    data: name.clone(),
                    fields,
                    strict,
                    field_names: names,
                    ex_vars: norm.ex_vars.clone(),
                    ctx: norm.ctx,
                    eqs: norm.eqs.clone(),
                },
            );
            self.out.any_vars.extend(norm.ex_vars.iter().cloned());
            // The kinds of the existential variables, from their uses in
            // the fields and the dictionaries (a higher kind, FEAT-0146).
            let uses = core_fields.iter().rev().fold(Ty::Con(unit_tc()), |r, f| {
                Ty::Fun(Box::new(f.clone()), Box::new(r))
            });
            let exists = norm
                .ex_vars
                .into_iter()
                .map(|v| {
                    let k = self.kind_in(&v, &uses);
                    (v, k)
                })
                .collect();
            tcons.push(tast::ConDecl {
                name: cname,
                fields: core_fields,
                strict: core_strict,
                ndicts,
                exists,
                eqs: norm.eqs,
            });
        }
        self.check_shared_fields(m, dd, &params);
        // Kinds of the parameters: inferred (FEAT-0142), or else from
        // their signatures or their uses.
        let inferred = self
            .rep_param_kinds(&name)
            .filter(|ks| ks.len() == all_params.len());
        let kinds: Vec<Kind> = all_params
            .iter()
            .enumerate()
            .map(|(i, (p, sig))| {
                if let Some(k) = sig {
                    return Kind::from_sig(k);
                }
                let mut k = None;
                for c in &tcons {
                    for f in c.fields.iter().chain(c.eqs.iter().map(|e| &e.1)) {
                        if let Some(n) = applied_arity(p, f) {
                            k = Some(Kind::arity(n));
                        }
                    }
                }
                // A parameter used only in equalities (`MkT :: T Maybe`)
                // has the kind of their types.
                k.or_else(|| {
                    tcons
                        .iter()
                        .flat_map(|c| &c.eqs)
                        .filter(|e| e.0 == i)
                        .find_map(|e| self.ty_kind(&e.1))
                })
                .unwrap_or(Kind::Star)
            })
            .collect();
        let kinds = inferred.unwrap_or(kinds);
        self.datas.get_mut(&name).unwrap().kinds = kinds.clone();
        self.out.datas.push(tast::DataDecl {
            name,
            params: params.into_iter().zip(kinds).collect(),
            cons: tcons,
            newtype: dd.newtype,
        });
    }

    /// The source fields of a constructor (types, strictness and the
    /// qualified record field names), with the type variables `tvs`.
    fn con_fields(
        &mut self,
        m: &str,
        c: &ast::ConDecl,
        tvs: &mut Vec<(String, Ty)>,
    ) -> (Vec<Ty>, Vec<bool>, Vec<Option<String>>) {
        let mut fields = Vec::new();
        let mut strict = Vec::new();
        let mut names = Vec::new();
        match &c.fields {
            ConFields::Plain(fs) => {
                for (t, s) in fs {
                    fields.push(self.ast_ty(t, tvs, false));
                    strict.push(*s);
                    names.push(None);
                }
            }
            ConFields::Record(fs) => {
                for (ns, t, s) in fs {
                    let ty = self.ast_ty(t, tvs, false);
                    for n in ns {
                        fields.push(ty.clone());
                        strict.push(*s);
                        names.push(Some(format!("{m}.{}", n.name)));
                    }
                }
            }
        }
        (fields, strict, names)
    }

    /// The normal form of a constructor declared with a `forall`, a context
    /// or a GADT signature (FEAT-0140, 14-achc-advanced.md §2.1): the
    /// result `T ρ1 .. ρn` renames a variable ρi that is not used yet to
    /// parameter i and makes every other ρi the equality `(i, ρi)`; an
    /// equality `~` of the context joins them; the other variables are
    /// existential. Returns the source fields (over the parameters and the
    /// existential variables), their strictness, the record field names
    /// and the normal form; the v1 restrictions are E0624.
    /// The constructors of `dd` that share a record field build the same
    /// type and give the field the same type, up to the names of their
    /// existential variables (as GHC requires: the field's selector has one
    /// type). Haskell 98 constructors are checked too (BUG-0060).
    fn check_shared_fields(&mut self, m: &str, dd: &ast::DataDecl, params: &[String]) {
        let mut seen: Vec<(String, usize, usize)> = Vec::new();
        for (k, c) in dd.cons.iter().enumerate() {
            let Some(ci) = self.cons.get(&format!("{m}.{}", c.name.name)).cloned() else {
                continue;
            };
            for (i, f) in ci.field_names.iter().enumerate() {
                let Some(f) = f else { continue };
                let Some(&(_, k0, i0)) = seen.iter().find(|s| &s.0 == f) else {
                    seen.push((f.clone(), k, i));
                    continue;
                };
                let c0 = &dd.cons[k0];
                let Some(ci0) = self.cons.get(&format!("{m}.{}", c0.name.name)).cloned() else {
                    continue;
                };
                let (r0, r1) = (ci0.result_ty(params), ci.result_ty(params));
                if ci0.canonical(&[&r0, &ci0.fields[i0]]) != ci.canonical(&[&r1, &ci.fields[i]]) {
                    self.error(
                        err(
                            "E0603",
                            c.span,
                            format!(
                                "the constructors `{}` and `{}` give different types for the \
                                 field `{}`",
                                c0.name.name,
                                c.name.name,
                                short(f)
                            ),
                        )
                        .with_secondary(c0.span, "the field is also declared here")
                        .with_note(
                            "the constructors with a field must build the same type and give the \
                             field the same type: its selector function has one type",
                        ),
                    );
                }
            }
        }
    }

    fn con_normal_form(
        &mut self,
        m: &str,
        data: &str,
        params: &[String],
        newtype: bool,
        c: &ast::ConDecl,
    ) -> (Vec<Ty>, Vec<bool>, Vec<Option<String>>, ConNorm) {
        // The constructor's own type variables: (placeholder, binder kind,
        // source name). Placeholders do not use the name counter, so a
        // vanilla constructor in GADT syntax leaves no trace and checks
        // exactly like its Haskell 98 form.
        let mut own: Vec<(String, Option<ast::KindSig>, String)> = Vec::new();
        let binders: Vec<(String, Option<ast::KindSig>)> = match &c.forall {
            Some(bs) => {
                let mut out: Vec<(String, Option<ast::KindSig>)> = Vec::new();
                // Variables only in the binders' kinds are kind variables
                // (FEAT-0142).
                let mut kvs = Vec::new();
                for (_, k) in bs {
                    if let Some(k) = k {
                        k.vars(&mut kvs);
                    }
                }
                for (i, (v, k)) in bs.iter().enumerate() {
                    if kvs.contains(&v.name) {
                        continue;
                    }
                    if let Some((first, _)) = bs[..i].iter().find(|b| b.0.name == v.name) {
                        self.error(
                            err(
                                "E0203",
                                v.span,
                                format!("conflicting definitions for `{}`", v.name),
                            )
                            .with_secondary(first.span, "first bound here")
                            .with_note("a type variable can be bound only once by a `forall`"),
                        );
                        continue;
                    }
                    out.push((v.name.clone(), k.clone()));
                }
                out
            }
            // A GADT signature without `forall` quantifies over its free
            // variables (an H98 constructor without `forall` has none).
            None if c.result.is_some() => {
                let mut vs = Vec::new();
                for k in &c.context {
                    for t in &k.types {
                        ast_free_tyvars(t, &mut Vec::new(), &mut vs);
                    }
                }
                match &c.fields {
                    ConFields::Plain(fs) => {
                        for (t, _) in fs {
                            ast_free_tyvars(t, &mut Vec::new(), &mut vs);
                        }
                    }
                    ConFields::Record(fs) => {
                        for (_, t, _) in fs {
                            ast_free_tyvars(t, &mut Vec::new(), &mut vs);
                        }
                    }
                }
                if let Some(r) = &c.result {
                    ast_free_tyvars(r, &mut Vec::new(), &mut vs);
                }
                vs.into_iter().map(|v| (v, None)).collect()
            }
            None => Vec::new(),
        };
        // A GADT signature does not see the head's parameter names.
        let mut tvs: Vec<(String, Ty)> = if c.result.is_some() {
            Vec::new()
        } else {
            params
                .iter()
                .map(|p| (p.clone(), Ty::Var(p.clone())))
                .collect()
        };
        for (i, (v, k)) in binders.into_iter().enumerate() {
            let u = format!("{v}#?{i}");
            tvs.push((v.clone(), Ty::Var(u.clone())));
            own.push((u, k, v));
        }
        // The context: class constraints and equalities.
        let mut ctx = Vec::new();
        let mut raw_eqs: Vec<(Ty, Ty, Span)> = Vec::new();
        for k in &self.expand_constraints(&c.context) {
            if k.class.text() == prim("~") && k.types.len() == 2 {
                let l = self.ast_ty(&k.types[0], &mut tvs, false);
                let r = self.ast_ty(&k.types[1], &mut tvs, false);
                raw_eqs.push((l, r, k.types[0].span.to(k.types[1].span)));
            } else if let Some(p) = self.constraint(k, &mut tvs, false) {
                ctx.push(p);
            }
        }
        let (fields, strict, names) = self.con_fields(m, c, &mut tvs);
        // The result type: the declared type with the declared arity.
        let mut sub: Vec<(String, Ty)> = Vec::new();
        let mut eqs: Vec<(usize, Ty)> = Vec::new();
        if let Some(rt) = &c.result {
            let res = self.ast_ty(rt, &mut tvs, false);
            let (h, args) = res.spine();
            if matches!(h, Ty::Con(n) if n == data) && args.len() == params.len() {
                for (i, a) in args.into_iter().enumerate() {
                    match a {
                        Ty::Var(u)
                            if own.iter().any(|o| &o.0 == u) && !sub.iter().any(|s| &s.0 == u) =>
                        {
                            sub.push((u.clone(), Ty::Var(params[i].clone())))
                        }
                        _ => eqs.push((i, a.clone())),
                    }
                }
            } else {
                let n = params.len();
                self.error(
                    err(
                        "E0624",
                        rt.span,
                        format!(
                            "the constructor `{}` must return the type `{}`{}",
                            c.name.name,
                            short(data),
                            match n {
                                0 => String::new(),
                                1 => " applied to 1 type argument".into(),
                                _ => format!(" applied to {n} type arguments"),
                            }
                        ),
                    )
                    .with_note("a GADT constructor returns the declared type"),
                );
            }
        }
        let mut exs: Vec<String> = own
            .iter()
            .map(|o| o.0.clone())
            .filter(|u| !sub.iter().any(|s| &s.0 == u))
            .collect();
        let mut fields: Vec<Ty> = fields.iter().map(|t| t.subst(&sub)).collect();
        let mut ctx: Vec<Pred> = ctx.iter().map(|p| p.subst(&sub)).collect();
        for e in eqs.iter_mut() {
            e.1 = e.1.subst(&sub);
        }
        // Equalities of the context: `param ~ t` (a parameter without an
        // equality yet) joins `eqs`; `b ~ t` for an existential variable
        // `b` replaces `b` by `t`.
        let mut elim: Vec<(String, Ty)> = Vec::new();
        for (l, r, sp) in raw_eqs {
            let l = l.subst(&sub).subst(&elim);
            let r = r.subst(&sub).subst(&elim);
            if l == r {
                continue;
            }
            let free_param = |t: &Ty, eqs: &[(usize, Ty)]| match t {
                Ty::Var(v) => params
                    .iter()
                    .position(|p| p == v)
                    .filter(|i| !eqs.iter().any(|e| e.0 == *i)),
                _ => None,
            };
            if let Some(i) = free_param(&l, &eqs) {
                eqs.push((i, r));
                continue;
            }
            if let Some(i) = free_param(&r, &eqs) {
                eqs.push((i, l));
                continue;
            }
            let existential = |t: &Ty, other: &Ty| match t {
                Ty::Var(v) if exs.contains(v) => {
                    let mut vs = Vec::new();
                    other.vars(&mut vs);
                    (!vs.contains(v)).then(|| (v.clone(), other.clone()))
                }
                _ => None,
            };
            if let Some((v, t)) = existential(&l, &r).or_else(|| existential(&r, &l)) {
                let one = [(v.clone(), t.clone())];
                for e in elim.iter_mut() {
                    e.1 = e.1.subst(&one);
                }
                for e in eqs.iter_mut() {
                    e.1 = e.1.subst(&one);
                }
                elim.push((v.clone(), t));
                exs.retain(|x| *x != v);
                continue;
            }
            self.error(
                err("E0624", sp, "this type equality is not supported yet").with_note(
                    "one side must be a type parameter without another equality, or a type \
                     variable of the constructor",
                ),
            );
        }
        // The existential variables get unique names.
        let mut ren: Vec<(String, Ty)> = elim;
        let mut ex_vars = Vec::new();
        for (u, k, v) in &own {
            if !exs.contains(u) {
                continue;
            }
            let n = self.fresh_name(&format!("{v}#"));
            ren.push((u.clone(), Ty::Var(n.clone())));
            ex_vars.push((n, k.clone(), v.clone()));
        }
        fields = fields.iter().map(|t| t.subst(&ren)).collect();
        ctx = ctx.iter().map(|p| p.subst(&ren)).collect();
        for e in eqs.iter_mut() {
            e.1 = e.1.subst(&ren);
        }
        // Restrictions of this version (E0624). An existential type
        // constructor (`forall f. MkF (f Int)`) is `Any` in Core, at any kind
        // (FEAT-0146).
        for (_, k, v) in &ex_vars {
            if let Some(ast::KindSig::LType) = k {
                self.error(err(
                    "E0624",
                    c.span,
                    format!(
                        "the existential type variable `{v}` has the kind `LType`, \
                         which is not supported yet"
                    ),
                ));
            }
        }
        let norm = ConNorm {
            ex_vars: ex_vars.into_iter().map(|x| x.0).collect(),
            ctx,
            eqs,
        };
        if !norm.vanilla() && newtype {
            self.error(
                err(
                    "E0624",
                    c.span,
                    "a newtype cannot have a GADT or existential constructor",
                )
                .with_note("use `data` instead"),
            );
        }
        (fields, strict, names, norm)
    }

    /// The kind of a type from the kinds of its head type constructor
    /// (`Maybe` has `* -> *`); `None` when the head is a variable.
    fn ty_kind(&self, t: &Ty) -> Option<Kind> {
        if let Ty::Fun(..) = t {
            return Some(Kind::Star);
        }
        let (h, args) = t.spine();
        let Ty::Con(c) = h else {
            return None;
        };
        let d = self.datas.get(c)?;
        let rest = d.kinds.get(args.len()..)?;
        Some(rest.iter().rev().fold(Kind::Star, |r, k| {
            Kind::Arrow(Box::new(k.clone()), Box::new(r))
        }))
    }

    /// The selector of a record field of GADT or existential constructors
    /// (FEAT-0146): as GHC, it takes the type the constructors build
    /// (`val :: Term Int -> Int`, `arg1 :: Term (b, c) -> Term b`). A field
    /// whose type mentions an existential variable that this type does not
    /// has no selector function (its uses are E0621).
    fn special_selector(
        &mut self,
        f: &str,
        cons: &[(String, usize)],
        info: &DataInfo,
        n: usize,
    ) -> Option<BindGroup> {
        let params = &info.params;
        let (c0, i0) = &cons[0];
        let ci0 = self.cons[c0].clone();
        if let Some(v) = ci0.escaped_var(*i0, params) {
            self.escaped_fields.insert(f.to_string(), (c0.clone(), v));
            return None;
        }
        // The existential variables of the result type are universal for
        // the selector: renamed apart from the constructor's own (which are
        // `Any` in Core).
        let r0 = ci0.result_ty(params);
        let mut rv = Vec::new();
        r0.vars(&mut rv);
        let ren: Vec<(String, Ty)> = rv
            .iter()
            .filter(|v| ci0.ex_vars.contains(v))
            .map(|v| {
                let u = self.fresh_name(&format!("{}#", achc_rename::display_name(v)));
                (v.clone(), Ty::Var(u))
            })
            .collect();
        let pty = r0.subst(&ren);
        let fty = ci0.fields[*i0].subst(&ren);
        let x = format!("$r{n}");
        let res = format!("$v{n}");
        let (_, args) = pty.spine();
        let column: Vec<Ty> = args.into_iter().cloned().collect();
        let mut clauses = Vec::new();
        for (c, i) in cons {
            let ci = self.cons[c].clone();
            // The column's parameters, then the existential variables by
            // their own names.
            let mut inst = column.clone();
            inst.extend(ci.ex_vars.iter().map(|v| Ty::Var(v.clone())));
            let mut pats: Vec<tast::Pat> = ci
                .ctx
                .iter()
                .map(|p| tast::Pat::Wild(p.dict_ty()))
                .collect();
            for (k, t) in ci.fields.iter().enumerate() {
                pats.push(if k == *i {
                    tast::Pat::Var(res.clone(), t.clone())
                } else {
                    tast::Pat::Wild(t.clone())
                });
            }
            let mut body = tast::Expr::Local(res.clone(), ci.fields[*i].clone());
            if ci.fields[*i] != fty {
                body = tast::Expr::Coerce(Box::new(body), fty.clone());
            }
            clauses.push(Clause {
                pats: vec![tast::Pat::Con(c.clone(), inst, pats)],
                rhs: Rhs {
                    wheres: Vec::new(),
                    body: vec![(Vec::new(), body)],
                },
                span: Span::DUMMY,
            });
        }
        // A constructor without the field that can build the type.
        let partial = info.cons.iter().any(|c| {
            !cons.iter().any(|x| &x.0 == c) && may_match(&self.cons[c].result_ty(params), &pty)
        });
        if partial {
            clauses.push(Clause {
                pats: vec![tast::Pat::Wild(pty.clone())],
                rhs: Rhs {
                    wheres: Vec::new(),
                    body: vec![(
                        Vec::new(),
                        tast::Expr::Error(
                            format!("No match in record selector {}", short(f)),
                            fty.clone(),
                        ),
                    )],
                },
                span: Span::DUMMY,
            });
        }
        let ty = Ty::fun(pty.clone(), fty.clone());
        let body = tast::Expr::Lam(
            x.clone(),
            pty.clone(),
            Box::new(tast::Expr::Match(
                vec![(x, pty.clone())],
                clauses,
                fty,
                tast::Fail::default(),
            )),
        );
        let mut vars = Vec::new();
        pty.vars(&mut vars);
        let tvs: Vec<(String, Kind)> = vars
            .iter()
            .map(|v| (v.clone(), self.kind_in(v, &ty)))
            .collect();
        self.globals
            .insert(f.to_string(), Scheme::poly(vars, ty.clone()));
        Some(BindGroup::NonRec(tast::Bind {
            name: f.to_string(),
            tvs,
            ty,
            rhs: body,
            span: Span::DUMMY,
            strict: false,
        }))
    }

    /// Record field selectors as top-level bindings.
    pub fn field_selectors(&mut self) -> Vec<BindGroup> {
        let mut out = Vec::new();
        let mut fields: Vec<(String, Vec<(String, usize)>)> = self
            .fields
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        fields.sort();
        for (f, cons) in fields {
            let data = self.cons[&cons[0].0].data.clone();
            let info = self.datas[&data].clone();
            if cons.iter().any(|(c, _)| !self.cons[c].vanilla()) {
                if let Some(b) = self.special_selector(&f, &cons, &info, out.len()) {
                    out.push(b);
                }
                continue;
            }
            let pty = Ty::con(
                &data,
                info.params.iter().map(|p| Ty::Var(p.clone())).collect(),
            );
            let fty = self.cons[&cons[0].0].fields[cons[0].1].clone();
            let x = format!("$r{}", out.len());
            let res = format!("$v{}", out.len());
            let inst: Vec<Ty> = info.params.iter().map(|p| Ty::Var(p.clone())).collect();
            let mut clauses = Vec::new();
            for (c, i) in &cons {
                let n = self.cons[c].fields.len();
                let pats = (0..n)
                    .map(|k| {
                        let t = self.cons[c].fields[k].clone();
                        if k == *i {
                            tast::Pat::Var(res.clone(), t)
                        } else {
                            tast::Pat::Wild(t)
                        }
                    })
                    .collect();
                clauses.push(Clause {
                    pats: vec![tast::Pat::Con(c.clone(), inst.clone(), pats)],
                    rhs: Rhs {
                        wheres: Vec::new(),
                        body: vec![(Vec::new(), tast::Expr::Local(res.clone(), fty.clone()))],
                    },
                    span: Span::DUMMY,
                });
            }
            if cons.len() < info.cons.len() {
                clauses.push(Clause {
                    pats: vec![tast::Pat::Wild(pty.clone())],
                    rhs: Rhs {
                        wheres: Vec::new(),
                        body: vec![(
                            Vec::new(),
                            tast::Expr::Error(
                                format!("No match in record selector {}", short(&f)),
                                fty.clone(),
                            ),
                        )],
                    },
                    span: Span::DUMMY,
                });
            }
            let ty = Ty::fun(pty.clone(), fty.clone());
            let body = tast::Expr::Lam(
                x.clone(),
                pty.clone(),
                Box::new(tast::Expr::Match(
                    vec![(x, pty)],
                    clauses,
                    fty,
                    tast::Fail::default(),
                )),
            );
            let tvs: Vec<(String, Kind)> = info
                .params
                .iter()
                .cloned()
                .zip(info.kinds.clone())
                .collect();
            self.globals
                .insert(f.clone(), Scheme::poly(info.params.clone(), ty.clone()));
            out.push(BindGroup::NonRec(tast::Bind {
                name: f,
                tvs,
                ty,
                rhs: body,
                span: Span::DUMMY,
                strict: false,
            }));
        }
        out
    }

    // ---- binding groups ----

    /// Infers a group of value declarations. `top` names are globals of
    /// `module`; otherwise the names are unique locals.
    pub fn bind_group(&mut self, decls: &[(String, Decl)], top: bool) -> Vec<BindGroup> {
        // Collect bindings.
        struct B<'a> {
            name: String,
            module: String,
            clauses: Vec<&'a Decl>,
            pat: Option<&'a Decl>,
            span: Span,
        }
        let mut binds: Vec<B> = Vec::new();
        let mut sigs: HashMap<String, (ast::Type, Span)> = HashMap::new();
        for (m, d) in decls {
            let qual = |n: &str| {
                if top {
                    format!("{m}.{n}")
                } else {
                    n.to_string()
                }
            };
            match d {
                Decl::Fun(f, _, _, sp) => {
                    let name = qual(&f.name);
                    match binds.last_mut() {
                        Some(b) if b.name == name && b.pat.is_none() => b.clauses.push(d),
                        _ => binds.push(B {
                            name,
                            module: m.clone(),
                            clauses: vec![d],
                            pat: None,
                            span: *sp,
                        }),
                    }
                }
                Decl::PatBind(_, _, sp) => {
                    let name = self.fresh_name("$p");
                    binds.push(B {
                        name,
                        module: m.clone(),
                        clauses: Vec::new(),
                        pat: Some(d),
                        span: *sp,
                    });
                }
                Decl::TypeSig(ns, t, sp) => {
                    for n in ns {
                        sigs.insert(qual(&n.name), (t.clone(), *sp));
                    }
                }
                _ => {}
            }
        }
        // Signatures are known up front.
        let mut sig_schemes: HashMap<String, Scheme> = HashMap::new();
        let mut sig_scoped: HashMap<String, Vec<(String, Ty)>> = HashMap::new();
        for b in &binds {
            let s = match sigs.get(&b.name) {
                Some((t, _)) => {
                    let (s, bound) = self.sig_scheme_scoped(t);
                    sig_scoped.insert(b.name.clone(), bound);
                    s
                }
                None => match self.extra_sigs.get(&b.name) {
                    Some(s) => s.clone(),
                    None => continue,
                },
            };
            sig_schemes.insert(b.name.clone(), s.clone());
            self.bind_name(&b.name, top, LocalKind::Let(s));
        }
        // Names bound by each binding (pattern bindings bind several).
        let bound: Vec<Vec<String>> = binds
            .iter()
            .map(|b| match b.pat {
                Some(Decl::PatBind(p, _, _)) => {
                    let mut vs = Vec::new();
                    achc_rename_pat_vars(p, &mut vs);
                    vs.into_iter()
                        .map(|v| if top { format!("{}.{v}", b.module) } else { v })
                        .collect()
                }
                _ => vec![b.name.clone()],
            })
            .collect();
        for (n, (_, sp)) in &sigs {
            if !bound.iter().any(|ns| ns.contains(n)) {
                self.error(err(
                    "E0606",
                    *sp,
                    format!(
                        "the type signature for `{}` lacks an accompanying binding",
                        short(n)
                    ),
                ));
            }
        }
        let mut owner: HashMap<String, usize> = HashMap::new();
        for (i, ns) in bound.iter().enumerate() {
            for n in ns {
                owner.insert(n.clone(), i);
            }
        }
        // Dependency graph and SCCs (dependencies first).
        let edges: Vec<Vec<usize>> = binds
            .iter()
            .map(|b| {
                let mut fv = HashSet::new();
                for d in b.clauses.iter().chain(b.pat.iter()) {
                    decl_free_vars(d, &mut fv);
                }
                let mut e: Vec<usize> = fv.iter().filter_map(|v| owner.get(v).copied()).collect();
                e.sort();
                e.dedup();
                e
            })
            .collect();
        let sccs = tarjan(binds.len(), &edges);
        let mut out = Vec::new();
        for scc in sccs {
            let recursive = scc.len() > 1 || edges[scc[0]].contains(&scc[0]);
            // Bindings without signatures are inferred together.
            let infer_ids: Vec<usize> = scc
                .iter()
                .copied()
                .filter(|i| !sig_schemes.contains_key(&binds[*i].name) || binds[*i].pat.is_some())
                .collect();
            let mut results: Vec<tast::Bind> = Vec::new();
            if !infer_ids.is_empty() {
                let wstart = self.wanted.len();
                let pstart = self.pending_mults.len();
                let checks = (self.inst_checks.len(), self.omega_args.len());
                self.level += 1;
                let mut tys = Vec::new();
                for &i in &infer_ids {
                    let t = self.fresh();
                    for n in &bound[i] {
                        if n == &binds[i].name || binds[i].pat.is_some() {
                            let tv = if binds[i].pat.is_some() {
                                self.fresh()
                            } else {
                                t.clone()
                            };
                            self.bind_name(n, top, LocalKind::Let(Scheme::mono(tv)));
                        }
                    }
                    if binds[i].pat.is_none() {
                        self.rec_tvs.insert(binds[i].name.clone(), Vec::new());
                    }
                    tys.push(t);
                }
                let mut rhss = Vec::new();
                for (k, &i) in infer_ids.iter().enumerate() {
                    let b = &binds[i];
                    match b.pat {
                        Some(Decl::PatBind(p, rhs, sp)) => {
                            let r = self.pat_bind(p, rhs, *sp, &tys[k], top, &b.module);
                            rhss.push(r);
                        }
                        _ => {
                            let e = self.fun_bind(&b.clauses, &tys[k], b.span);
                            rhss.push(vec![(b.name.clone(), tys[k].clone(), e)]);
                        }
                    }
                }
                // Functional dependencies fix types before the group is
                // generalized (FEAT-0143).
                if self.has_fundeps {
                    let ws: Vec<Wanted> = self.wanted[wstart..].to_vec();
                    self.improve_at(&ws, self.level);
                }
                // Deferred family equalities may be decided now (FEAT-0141).
                if self.fams.on {
                    self.retry_fam_eqs();
                }
                self.level -= 1;
                let pending = self.pending_mults.split_off(pstart);
                // Generalize function bindings; pattern bindings stay
                // monomorphic.
                let generalize = infer_ids.iter().all(|&i| binds[i].pat.is_none());
                // The monomorphism restriction: a group with a binding
                // without arguments does not generalize constrained
                // variables.
                let restricted = !generalize
                    || infer_ids.iter().any(|&i| {
                        matches!(binds[i].clauses.first(), Some(Decl::Fun(_, args, _, _)) if args.is_empty())
                    });
                let mut ms = Vec::new();
                if generalize {
                    for t in &tys {
                        self.gen_metas(t, &mut ms);
                    }
                    // Pending multiplicities are decided below, not
                    // generalized.
                    ms.retain(|m| {
                        !pending
                            .iter()
                            .any(|(pm, _)| matches!(self.shallow(pm), Ty::Meta(x) if x == *m))
                    });
                    // The metas of deferred family equalities stay
                    // monomorphic (FEAT-0141): a use may decide them.
                    if self.fams.on && !self.fams.eqs.is_empty() {
                        let blocked = self.fam_eq_metas();
                        let level = self.level;
                        for m in &blocked {
                            self.set_meta_level(*m, level);
                        }
                        ms.retain(|m| !blocked.contains(m));
                    }
                    // So do those of the equalities on untouchable metas
                    // (FEAT-0146).
                    if !self.untouched.is_empty() {
                        // Those born in the equality's branch stay there:
                        // the branch's equalities may decide them.
                        let level = self.level;
                        for m in self.untouched_metas(true) {
                            self.set_meta_level(m, level);
                        }
                        let blocked = self.untouched_metas(false);
                        ms.retain(|m| !blocked.contains(m));
                    }
                } else {
                    for r in &rhss {
                        for (_, t, _) in r {
                            self.lower_levels(t);
                        }
                    }
                }
                let new = self.wanted.split_off(wstart);
                let (ctx, mine) = self.generalize_preds(new, &mut ms, &tys, restricted);
                let tvs: Vec<String> = (0..ms.len())
                    .map(|i| self.fresh_name(&format!("{}#", tv_letter(i))))
                    .collect();
                for (m, v) in ms.iter().zip(&tvs) {
                    self.metas[*m as usize].sol = Some(Ty::Var(v.clone()));
                }
                if generalize && self.has_ltype {
                    let clauses: Vec<&Decl> = infer_ids
                        .iter()
                        .flat_map(|&i| binds[i].clauses.iter().copied())
                        .collect();
                    self.infer_ltype_vars(&tvs, &tys, &clauses, &pending, checks);
                }
                self.decide_mults(&pending, binds[infer_ids[0]].span);
                let ctx: Vec<Pred> = ctx
                    .into_iter()
                    .map(|p| Pred::new(&p.class, self.zonk(&p.ty)))
                    .collect();
                let dicts = self.dict_params(&ctx);
                self.solve_with(mine, &dicts);
                for r in rhss {
                    for (name, t, e) in r {
                        let t = self.zonk(&t);
                        let s = Scheme {
                            vars: tvs.clone(),
                            preds: ctx.clone(),
                            ty: t.clone(),
                        };
                        self.bind_name(&name, top, LocalKind::Let(s));
                        self.rec_tvs.insert(name.clone(), tvs.clone());
                        self.rec_dicts.insert(name.clone(), dicts.clone());
                        let (e, full) = wrap_dicts(&dicts, e, t);
                        let ktvs = tvs
                            .iter()
                            .map(|v| (v.clone(), self.kind_in(v, &full)))
                            .collect();
                        let strict = !recursive && self.strict_locals.contains(&name);
                        let span = binds
                            .iter()
                            .find(|b| b.name == name)
                            .map_or(Span::DUMMY, |b| b.span);
                        results.push(tast::Bind {
                            name,
                            tvs: ktvs,
                            ty: full,
                            rhs: e,
                            span,
                            strict,
                        });
                    }
                }
            }
            // Bindings with signatures.
            for &i in &scc {
                let b = &binds[i];
                let Some(s) = sig_schemes.get(&b.name).cloned() else {
                    continue;
                };
                if b.pat.is_some() {
                    continue;
                }
                self.rec_tvs.insert(b.name.clone(), s.vars.clone());
                self.rec_dicts.insert(b.name.clone(), Vec::new());
                let dicts = self.dict_params(&s.preds);
                let gstart = self.givens.len();
                for (p, (d, t)) in s.preds.iter().zip(&dicts) {
                    self.givens
                        .push((p.clone(), tast::Expr::Local(d.clone(), t.clone())));
                }
                let wstart = self.wanted.len();
                let scoped_len = self.scoped.len();
                if let Some(bound) = sig_scoped.get(&b.name) {
                    self.scoped.extend(bound.iter().cloned());
                } else if let Some(bound) = self.extra_scoped.get(&b.name) {
                    let bound = bound.clone();
                    self.scoped.extend(bound);
                }
                self.level += 1;
                let e = self.fun_bind(&b.clauses, &s.ty, b.span);
                self.level -= 1;
                self.scoped.truncate(scoped_len);
                self.settle_untouched(Some(self.level));
                let new = self.wanted.split_off(wstart);
                if self.fams.on {
                    self.retry_fam_eqs();
                }
                self.solve_implication(new, &s.vars, gstart);
                // Equalities on the signature's rigid variables cannot be
                // decided later (FEAT-0141).
                if self.fams.on {
                    self.report_fam_eqs(Some(&s.vars));
                }
                self.givens.truncate(gstart);
                // A built-in definition (FEAT-0144): the body is the type
                // checker's.
                let e = self.builtin_body(&b.name, &s.ty).unwrap_or(e);
                let (e, full) = wrap_dicts(&dicts, e, s.ty.clone());
                let tvs = s
                    .vars
                    .iter()
                    .map(|v| (v.clone(), self.kind_in(v, &full)))
                    .collect();
                results.push(tast::Bind {
                    name: b.name.clone(),
                    tvs,
                    ty: full,
                    rhs: e,
                    span: b.span,
                    strict: false,
                });
            }
            if recursive {
                out.push(BindGroup::Rec(results));
            } else {
                // A non-recursive pattern binding: the shared right-hand
                // side first, then the selectors.
                out.extend(results.into_iter().map(BindGroup::NonRec));
            }
        }
        // Pattern-bound variables with a signature: check the annotation.
        for (n, (t, sp)) in &sigs {
            if binds.iter().any(|b| &b.name == n) {
                continue;
            }
            if let Some(LocalKind::Let(s)) = self.lookup_kind(n, top) {
                let want = self.sig_scheme(t);
                if !want.vars.is_empty() {
                    continue;
                }
                let got = s.ty.clone();
                self.unify(*sp, &want.ty, &got);
            }
        }
        out
    }

    fn lookup_kind(&self, n: &str, top: bool) -> Option<LocalKind> {
        if top {
            self.globals.get(n).cloned().map(LocalKind::Let)
        } else {
            self.locals.get(n).cloned()
        }
    }

    fn bind_name(&mut self, n: &str, top: bool, k: LocalKind) {
        if top {
            if let LocalKind::Let(s) = k {
                self.globals.insert(n.to_string(), s);
            }
        } else {
            self.locals.insert(n.to_string(), k);
        }
    }

    /// `p = rhs`: binds a fresh variable to the right-hand side and each
    /// pattern variable to a match on it (lazily, as Haskell requires).
    fn pat_bind(
        &mut self,
        p: &ast::Pat,
        rhs: &ast::Rhs,
        sp: Span,
        t: &Ty,
        top: bool,
        module: &str,
    ) -> Vec<(String, Ty, tast::Expr)> {
        let whole = self.fresh_name("$pb");
        let whole = if top {
            format!("{module}.{whole}")
        } else {
            whole
        };
        let e = self.rhs_expr(rhs, t, sp);
        let place = std::mem::replace(&mut self.pat_place, PatPlace::Binding);
        let tp = self.pat(p, t);
        self.pat_place = place;
        if !top && matches!(strip_paren(p).kind, PatKind::Bang(_)) {
            self.strict_locals.insert(whole.clone());
        }
        // GHC's text: the pattern without its outer parentheses and bangs,
        // at the whole binding (BUG-0005).
        let fail = tast::Fail::new(
            self.ghc_loc(sp),
            format!(
                "Non-exhaustive patterns in {}",
                self.pat_text(strip_bangs(p))
            ),
        );
        let mut out = vec![(whole.clone(), t.clone(), e)];
        let mut vars = Vec::new();
        tpat_vars(&tp, &mut vars);
        for (v, vt) in vars {
            let gname = if top {
                format!("{module}.{v}")
            } else {
                v.clone()
            };
            // The pattern variable `v` itself is bound to the matched value.
            let body = tast::Expr::Match(
                vec![(whole.clone() + "$", t.clone())],
                vec![Clause {
                    pats: vec![tp.clone()],
                    rhs: Rhs {
                        wheres: Vec::new(),
                        body: vec![(Vec::new(), tast::Expr::Local(v.clone(), vt.clone()))],
                    },
                    span: sp,
                }],
                vt.clone(),
                fail.clone(),
            );
            // `whole$` is bound to the shared right-hand side.
            let e = tast::Expr::Let(
                vec![BindGroup::NonRec(tast::Bind {
                    name: whole.clone() + "$",
                    tvs: Vec::new(),
                    ty: t.clone(),
                    rhs: tast::Expr::Global(whole.clone(), vec![Ty::Con(REC.into())]),
                    span: sp,
                    strict: false,
                })],
                Box::new(body),
            );
            if let Some(LocalKind::Let(s)) = self.lookup_kind(&gname, top) {
                self.unify(sp, &s.ty, &vt);
            }
            out.push((gname, vt, e));
        }
        out
    }

    /// Decides the pending U-Arg multiplicities of a binding group: `%1`
    /// when the argument type is linear-only, ω otherwise.
    fn decide_mults(&mut self, pending: &[(Ty, Ty)], span: Span) {
        for (m, a) in pending {
            if matches!(self.shallow(m), Ty::Meta(_)) {
                let lin = self.is_ltype(a);
                self.unify(span, m, &if lin { mult_one() } else { mult_many() });
            }
        }
    }

    /// Linearity inference (FEAT-0128, 03-type-system.md §1.2): a
    /// generalized variable `a` of a binding group without signatures
    /// becomes `a :: LType` when the group still passes the linearity check
    /// with the values of type `a` linear-only (each used exactly once,
    /// passed only to linear arrows and `LType` variables). The variables
    /// are tried one by one, then together; a failure keeps them `Type`.
    fn infer_ltype_vars(
        &mut self,
        tvs: &[String],
        tys: &[Ty],
        clauses: &[&Decl],
        pending: &[(Ty, Ty)],
        checks: (usize, usize),
    ) {
        let candidates: Vec<&String> = tvs
            .iter()
            .filter(|v| {
                tys.iter()
                    .all(|t| applied_arity(v, &self.zonk(t)).is_none())
            })
            .collect();
        // Only functions: their arguments carry the values.
        if candidates.is_empty()
            || clauses
                .iter()
                .any(|d| !matches!(d, Decl::Fun(_, args, ..) if !args.is_empty()))
        {
            return;
        }
        let Some(base) = self.trial(clauses, pending, checks) else {
            return;
        };
        let mut chosen = Vec::new();
        for v in candidates {
            self.ltype_vars.insert(v.clone());
            let r = self.trial(clauses, pending, checks);
            if r == Some(base) {
                chosen.push(v.clone());
            }
            self.ltype_vars.remove(v);
        }
        if chosen.is_empty() {
            return;
        }
        self.ltype_vars.extend(chosen.iter().cloned());
        if self.trial(clauses, pending, checks) != Some(base) {
            for v in &chosen {
                self.ltype_vars.remove(v);
            }
        }
    }

    /// The number of linearity errors of a group's clauses with the
    /// current `ltype_vars` (the pending multiplicities decided
    /// accordingly for the trial); `None` when an instantiation or argument
    /// of the group sends a linear-only value to a `Type` position.
    fn trial(
        &mut self,
        clauses: &[&Decl],
        pending: &[(Ty, Ty)],
        checks: (usize, usize),
    ) -> Option<usize> {
        let leaks = self.inst_checks[checks.0..]
            .iter()
            .any(|(_, _, _, t)| self.is_ltype(t))
            || self.omega_args[checks.1..]
                .iter()
                .any(|(_, t)| self.is_ltype(t));
        if leaks {
            return None;
        }
        let mut set = Vec::new();
        for (m, a) in pending {
            if let Ty::Meta(id) = self.shallow(m) {
                let lin = self.is_ltype(a);
                self.metas[id as usize].sol = Some(if lin { mult_one() } else { mult_many() });
                set.push(id);
            }
        }
        let n = crate::linear::trial(self, clauses);
        for id in set {
            self.metas[id as usize].sol = None;
        }
        Some(n)
    }

    /// The clauses of a function as nested lambdas over a match.
    fn fun_bind(&mut self, clauses: &[&Decl], ty: &Ty, span: Span) -> tast::Expr {
        let arity = match clauses[0] {
            Decl::Fun(_, args, _, _) => args.len(),
            _ => 0,
        };
        for c in &clauses[1..] {
            if let Decl::Fun(f, args, _, sp) = c
                && args.len() != arity
            {
                self.error(
                    err(
                        "E0605",
                        *sp,
                        format!(
                            "equations for `{}` have different numbers of arguments",
                            short(&f.name)
                        ),
                    )
                    .with_secondary(span, "the first equation is here"),
                );
                return tast::Expr::Error("arity".into(), ty.clone());
            }
        }
        // Split the expected type into argument and result types.
        let mut args = Vec::new();
        let mut res = ty.clone();
        let mut mults = Vec::new();
        if self.has_ltype
            && let Decl::Fun(f, ..) = clauses[0]
        {
            self.pat_tys.insert(f.span, ty.clone());
        }
        // U-Arg (03-type-system.md §2.2): an arrow of a binding without a
        // signature becomes linear when its argument is linear-only.
        let mut open_mults = Vec::new();
        let mut polys: Vec<PolyArgs> = Vec::new();
        for i in 0..arity {
            let mut r = self.shallow(&res);
            // A polymorphic type between the arguments (`f :: Int -> forall
            // a. a -> a` with `f _ x = x`, FEAT-0155): rigid variables and
            // the context given, for the rest of the clauses.
            while let Ty::Forall(vs, b) = r.clone() {
                let (sk, inner) = self.skolemize(&vs, &b, false);
                let (preds, rest) = self.split_dict_arrows(&inner);
                let (dicts, gstart) = self.give(&preds);
                self.level += 1;
                polys.push(PolyArgs {
                    at: i,
                    sk,
                    inner,
                    dicts,
                    gstart,
                    wstart: self.wanted.len(),
                });
                r = rest;
            }
            if self.has_ltype && matches!(r, Ty::Meta(_)) {
                let (m, a, b) = (self.fresh(), self.fresh(), self.fresh());
                self.unify(span, &r, &mul_fun(m.clone(), a.clone(), b.clone()));
                open_mults.push((i, m.clone()));
                mults.push(Some(m));
                args.push(a);
                res = b;
                continue;
            }
            if let Some((m, a, b)) = as_mul_fun(&r) {
                mults.push(Some(m.clone()));
                args.push(a.clone());
                res = b.clone();
                continue;
            }
            mults.push(None);
            match r {
                Ty::Fun(a, b) => {
                    args.push(*a);
                    res = *b;
                }
                _ => {
                    let a = self.fresh();
                    let b = self.fresh();
                    self.unify(span, &r, &Ty::fun(a.clone(), b.clone()));
                    args.push(a);
                    res = b;
                }
            }
        }
        // `x = e` without guards or `where` is just the expression.
        if arity == 0
            && clauses.len() == 1
            && let Decl::Fun(_, _, rhs, sp) = clauses[0]
            && rhs.wheres.is_empty()
            && let ast::RhsBody::Plain(e) = &rhs.body
        {
            let _ = sp;
            return self.expr(e, &res);
        }
        let vars: Vec<(String, Ty)> = args
            .iter()
            .map(|t| (self.fresh_name("$a"), t.clone()))
            .collect();
        let mut tclauses = Vec::new();
        for c in clauses {
            if let Decl::Fun(_, ps, rhs, sp) = c {
                for (p, m) in ps.iter().zip(&mults) {
                    if let Some(m) = m {
                        self.lin_pats.insert(p.span, m.clone());
                    }
                }
                let refs: Vec<&ast::Pat> = ps.iter().collect();
                let (pats, rhs) = self.branch(&refs, *sp, |tc| {
                    let pats = ps.iter().zip(&args).map(|(p, t)| tc.pat(p, t)).collect();
                    (pats, tc.clause_rhs(rhs, &res))
                });
                tclauses.push(Clause {
                    pats,
                    rhs,
                    span: *sp,
                });
            }
        }
        for (i, m) in open_mults {
            if matches!(self.shallow(&m), Ty::Meta(_)) {
                // The argument type may still become linear-only when its
                // variables are generalized (FEAT-0128).
                if crate::classes::has_meta(&self.zonk(&args[i])) {
                    self.pending_mults.push((m, args[i].clone()));
                    continue;
                }
                let lin = self.is_ltype(&args[i]);
                self.unify(span, &m, &if lin { mult_one() } else { mult_many() });
            }
        }
        let fail = self.fun_fail(clauses);
        let mut e = tast::Expr::Match(vars.clone(), tclauses, res, fail);
        let mut k = vars.len();
        for p in polys.into_iter().rev() {
            while k > p.at {
                k -= 1;
                let (v, t) = vars[k].clone();
                e = tast::Expr::Lam(v, t, Box::new(e));
            }
            self.level -= 1;
            self.settle_untouched(Some(self.level));
            let new = self.wanted.split_off(p.wstart);
            self.solve_implication(new, &p.sk, p.gstart);
            self.givens.truncate(p.gstart);
            let (rhs, _) = wrap_dicts(&p.dicts, e, Ty::Con(unit_tc()));
            let name = self.fresh_name("$poly");
            let tvs =
                p.sk.iter()
                    .map(|v| (v.clone(), self.kind_in(v, &p.inner)))
                    .collect();
            e = tast::Expr::Let(
                vec![BindGroup::NonRec(tast::Bind {
                    name: name.clone(),
                    tvs,
                    ty: p.inner.clone(),
                    rhs,
                    span,
                    strict: false,
                })],
                Box::new(tast::Expr::Local(name, Ty::Forall(p.sk, Box::new(p.inner)))),
            );
        }
        for (v, t) in vars.into_iter().take(k).rev() {
            e = tast::Expr::Lam(v, t, Box::new(e));
        }
        e
    }

    fn rhs(&mut self, r: &ast::Rhs, res: &Ty) -> Rhs {
        let wheres = self.local_decls(&r.wheres);
        let body = match &r.body {
            ast::RhsBody::Plain(e) => vec![(Vec::new(), self.marked(e, res))],
            ast::RhsBody::Guarded(gs) => gs
                .iter()
                .map(|g| self.guarded(&g.guards, &g.body, res))
                .collect(),
        };
        Rhs { wheres, body }
    }

    /// The guards `gs` of an alternative and its body `body`. A pattern
    /// guard that names a GADT or existential constructor opens a branch
    /// scope (FEAT-0146) over the guards after it and the body, keyed by
    /// the guard's span.
    fn guarded(&mut self, gs: &[Stmt], body: &ast::Expr, res: &Ty) -> (Vec<Guard>, tast::Expr) {
        let Some((g, rest)) = gs.split_first() else {
            return (Vec::new(), self.marked(body, res));
        };
        if let Stmt::Bind(p, e, sp) = g
            && self.names_special_con(p)
        {
            let t = self.fresh();
            let te = self.expr(e, &t);
            let (tp, (mut guards, b)) = self.branch(&[p], *sp, |tc| {
                let tp = tc.pat(p, &t);
                let r = if tc.begin_rhs() {
                    tc.guarded(rest, body, res)
                } else {
                    (Vec::new(), tc.inaccessible(res))
                };
                let r = if tc.clause_dead() {
                    (Vec::new(), tc.inaccessible(res))
                } else {
                    r
                };
                (tp, r)
            });
            guards.insert(0, Guard::Bind(tp, te, *sp));
            return (guards, b);
        }
        let g = self.guard(g);
        let (mut guards, b) = self.guarded(rest, body, res);
        guards.insert(0, g);
        (guards, b)
    }

    /// A right-hand side as an expression (pattern bindings).
    fn rhs_expr(&mut self, r: &ast::Rhs, t: &Ty, sp: Span) -> tast::Expr {
        if r.wheres.is_empty()
            && let ast::RhsBody::Plain(e) = &r.body
        {
            return self.expr(e, t);
        }
        let rhs = self.rhs(r, t);
        tast::Expr::Match(
            Vec::new(),
            vec![Clause {
                pats: Vec::new(),
                rhs,
                span: sp,
            }],
            t.clone(),
            tast::Fail::new(self.ghc_loc(sp), "Non-exhaustive guards in pattern binding"),
        )
    }

    fn guard(&mut self, s: &Stmt) -> Guard {
        match s {
            Stmt::Expr(e) => {
                let b = self.bool_ty();
                Guard::Bool(self.expr(e, &b))
            }
            Stmt::Bind(p, e, sp) => {
                let t = self.fresh();
                let te = self.expr(e, &t);
                let tp = self.pat(p, &t);
                Guard::Bind(tp, te, *sp)
            }
            Stmt::Let(ds, _) => Guard::Let(self.local_decls(ds)),
        }
    }

    fn local_decls(&mut self, ds: &[Decl]) -> Vec<BindGroup> {
        let v: Vec<(String, Decl)> = ds.iter().map(|d| (String::new(), d.clone())).collect();
        self.bind_group(&v, false)
    }

    // ---- built-in names ----

    fn bool_ty(&self) -> Ty {
        Ty::Con(prim("Bool"))
    }

    fn lit_ty(&mut self, name: &str) -> Ty {
        Ty::Con(prim(name))
    }

    /// A reference to a global needed by syntactic sugar.
    /// A name wired into syntax (`Prelude.x`): the base library defines it
    /// in `Cirka.Base` (re-exported by `Prelude`); small test preludes
    /// define it in `Prelude` itself.
    /// The type of integer literals given to `fromInteger`: the base
    /// library's `Integer`, or `Int` with a small test prelude.
    pub(crate) fn integer_ty(&self) -> Ty {
        let b = format!("{}.Integer", achc_rename::BASE_MODULE);
        if self.datas.contains_key(&b) {
            Ty::Con(b)
        } else {
            Ty::Con(prim("Int"))
        }
    }

    /// An `Integer` literal (`cirkaIntegerLit n`, or `cirkaIntegerLitBig
    /// "digits"` beyond `Int`); a plain `Int` literal with a small prelude.
    pub(crate) fn integer_lit(&self, n: i128) -> tast::Expr {
        let small = self.wired("Prelude.cirkaIntegerLit");
        if !self.globals.contains_key(&small) {
            return tast::Expr::Lit(tast::Lit::Int(n as i64));
        }
        match i64::try_from(n) {
            Ok(k) => tast::Expr::App(
                Box::new(tast::Expr::Global(small, Vec::new())),
                Box::new(tast::Expr::Lit(tast::Lit::Int(k))),
            ),
            Err(_) => tast::Expr::App(
                Box::new(tast::Expr::Global(
                    self.wired("Prelude.cirkaIntegerLitBig"),
                    Vec::new(),
                )),
                Box::new(tast::Expr::Lit(tast::Lit::Str(n.to_string().into()))),
            ),
        }
    }

    /// [`Self::integer_lit`] of a decimal string (with optional `-`).
    pub(crate) fn integer_lit_str(&self, s: &str) -> tast::Expr {
        match s.parse::<i128>() {
            Ok(n)
                if i64::try_from(n).is_ok()
                    || !self
                        .globals
                        .contains_key(&self.wired("Prelude.cirkaIntegerLit")) =>
            {
                self.integer_lit(n)
            }
            _ => tast::Expr::App(
                Box::new(tast::Expr::Global(
                    self.wired("Prelude.cirkaIntegerLitBig"),
                    Vec::new(),
                )),
                Box::new(tast::Expr::Lit(tast::Lit::Str(s.into()))),
            ),
        }
    }

    pub(crate) fn wired(&self, name: &str) -> String {
        if let Some(short) = name.strip_prefix("Prelude.") {
            let b = format!("{}.{short}", achc_rename::BASE_MODULE);
            if self.globals.contains_key(&b)
                || self.classes.contains_key(&b)
                || self.cons.contains_key(&b)
            {
                return b;
            }
        }
        name.to_string()
    }

    /// Whether matching `p` can fail (it needs `MonadFail` in `do`).
    fn failable(&self, p: &tast::Pat) -> bool {
        match p {
            tast::Pat::Var(..) | tast::Pat::Wild(_) | tast::Pat::Lazy(..) => false,
            tast::Pat::As(_, _, q)
            | tast::Pat::Bang(q)
            | tast::Pat::Coerce(_, q, _)
            | tast::Pat::View(_, _, _, q) => self.failable(q),
            tast::Pat::Con(c, _, ps) => {
                let many = self
                    .cons
                    .get(c)
                    .and_then(|k| self.datas.get(&k.data))
                    .is_none_or(|d| d.cons.len() != 1);
                many || ps.iter().any(|q| self.failable(q))
            }
            tast::Pat::Lit(..) | tast::Pat::OverLit(..) => true,
        }
    }

    fn sugar(&mut self, name: &str, span: Span) -> (tast::Expr, Ty) {
        let name = &self.wired(name);
        match self.globals.get(name).cloned() {
            Some(s) => self.global_ref(name, &s, span),
            None => {
                self.error(err(
                    "E0201",
                    span,
                    format!("this syntax needs `{name}`, which is not defined"),
                ));
                let t = self.fresh();
                (tast::Expr::Error(name.into(), t.clone()), t)
            }
        }
    }

    fn app(
        &mut self,
        span: Span,
        f: (tast::Expr, Ty),
        a: tast::Expr,
        aty: &Ty,
    ) -> (tast::Expr, Ty) {
        let r = self.fresh();
        self.unify(span, &f.1, &Ty::fun(aty.clone(), r.clone()));
        (tast::Expr::App(Box::new(f.0), Box::new(a)), r)
    }

    /// A constructor as a function of its source fields: the parameters
    /// (and the existential variables) instantiated with fresh metas. The
    /// context of a non-vanilla constructor becomes dictionary holes
    /// applied first, solved at the enclosing generalization point
    /// (FEAT-0140, 14-achc-advanced.md §2.1).
    fn con_expr(&mut self, name: &str, span: Span) -> (tast::Expr, Ty) {
        let ci = self.cons[name].clone();
        let di = self.datas[&ci.data].clone();
        let inst: Vec<Ty> = di.params.iter().map(|_| self.fresh()).collect();
        let mut sub: Vec<(String, Ty)> = di
            .params
            .iter()
            .cloned()
            .zip(inst.iter().cloned())
            .collect();
        let res = Ty::con(&ci.data, inst.clone());
        if ci.vanilla() {
            let t = Ty::funs(ci.fields.iter().map(|f| f.subst(&sub)).collect(), res);
            return (tast::Expr::Con(name.to_string(), inst), t);
        }
        // `inst` is the parameters, then the existential variables.
        let mut full = inst;
        for v in &ci.ex_vars {
            let m = self.fresh();
            sub.push((v.clone(), m.clone()));
            full.push(m);
        }
        // A local equality is a wanted equality: plain unification.
        for (i, s) in &ci.eqs {
            let s = s.subst(&sub);
            self.unify(span, &full[*i], &s);
        }
        let mut e = tast::Expr::Con(name.to_string(), full);
        for p in &ci.ctx {
            let h = self.want(p.subst(&sub), span);
            e = tast::Expr::App(Box::new(e), Box::new(tast::Expr::Hole(h)));
        }
        let t = Ty::funs(ci.fields.iter().map(|f| f.subst(&sub)).collect(), res);
        (e, t)
    }

    // ---- expressions ----

    pub fn expr(&mut self, e: &ast::Expr, expected: &Ty) -> tast::Expr {
        if let Ty::Forall(vs, body) = self.shallow(expected) {
            return self.check_poly(e, &vs, &body);
        }
        let before = self.errors.len();
        let (te, t) = self.infer(e, Some(expected));
        if self.errors.len() == before {
            self.unify(e.span, expected, &t);
        } else {
            // Do not report the same mistake again for the enclosing
            // expression.
            self.unify_hint(expected, &t);
        }
        te
    }

    /// Checks `e` against `forall vs. body` (RankNTypes): with the
    /// variables rigid, as a local polymorphic binding. The constraints of
    /// the body's context (its dictionary arrows) are given to `e` as
    /// dictionary parameters (FEAT-0155).
    fn check_poly(&mut self, e: &ast::Expr, vs: &[String], body: &Ty) -> tast::Expr {
        let (sk, inner) = self.skolemize(vs, body, true);
        let (preds, rest) = self.split_dict_arrows(&inner);
        let (dicts, gstart) = self.give(&preds);
        let wstart = self.wanted.len();
        self.level += 1;
        let te = self.expr(e, &rest);
        self.level -= 1;
        self.settle_untouched(Some(self.level));
        let new = self.wanted.split_off(wstart);
        self.solve_implication(new, &sk, gstart);
        self.givens.truncate(gstart);
        let (te, _) = wrap_dicts(&dicts, te, rest);
        let name = self.fresh_name("$poly");
        let tvs = sk
            .iter()
            .map(|v| (v.clone(), self.kind_in(v, &inner)))
            .collect();
        tast::Expr::Let(
            vec![BindGroup::NonRec(tast::Bind {
                name: name.clone(),
                tvs,
                ty: inner.clone(),
                rhs: te,
                span: e.span,
                strict: false,
            })],
            Box::new(tast::Expr::Local(name, Ty::Forall(sk, Box::new(inner)))),
        )
    }

    /// The rigid variables of `forall vs. body` at the next level and the
    /// body with them (RankNTypes).
    fn skolemize(&mut self, vs: &[String], body: &Ty, expected: bool) -> (Vec<String>, Ty) {
        let sk: Vec<String> = vs
            .iter()
            .map(|v| {
                self.fresh_name(&format!(
                    "{}#",
                    short(v).trim_end_matches(|c: char| c == '#' || c.is_ascii_digit())
                ))
            })
            .collect();
        let sub: Vec<(String, Ty)> = vs
            .iter()
            .cloned()
            .zip(sk.iter().map(|v| Ty::Var(v.clone())))
            .collect();
        let inner = body.subst(&sub);
        let poly = Ty::Forall(vs.to_vec(), Box::new(body.clone()));
        for (v, k) in vs.iter().zip(&sk) {
            let region = mentions_region(body, v);
            self.skolems.insert(k.clone(), (self.level + 1, region));
            self.poly_origin.insert(k.clone(), (poly.clone(), expected));
        }
        (sk, inner)
    }

    /// What bound the rigid variable `v`, for messages: the polymorphic
    /// type of a rank-N argument or result (FEAT-0155), or a signature.
    pub(crate) fn rigid_origin(&self, v: &str) -> String {
        match self.poly_origin.get(v) {
            Some((t, expected)) => format!(
                "the polymorphic type `{}` {}",
                show(&self.for_display(&self.zonk(t))),
                if *expected {
                    "expected here"
                } else {
                    "in the type signature"
                }
            ),
            None => "a type signature".into(),
        }
    }

    /// Gives the constraints `preds` (a context) as dictionary parameters:
    /// the parameters and the number of givens before them.
    fn give(&mut self, preds: &[Pred]) -> (Vec<(String, Ty)>, usize) {
        let dicts = self.dict_params(preds);
        let gstart = self.givens.len();
        for (p, (d, t)) in preds.iter().zip(&dicts) {
            self.givens
                .push((p.clone(), tast::Expr::Local(d.clone(), t.clone())));
        }
        (dicts, gstart)
    }

    /// The constraint whose dictionary has the type `d`, if `d` is the
    /// type of a class dictionary (classes and types share a namespace).
    pub(crate) fn dict_pred(&self, d: &Ty) -> Option<Pred> {
        let (h, args) = d.spine();
        let Ty::Con(c) = h else {
            return None;
        };
        let ci = self.classes.get(c)?;
        if args.len() != ci.vars.len() || args.is_empty() {
            return None;
        }
        let ty = if args.len() == 1 {
            args[0].clone()
        } else {
            Ty::con(&mp_tc(args.len()), args.into_iter().cloned().collect())
        };
        Some(Pred::new(c, ty))
    }

    /// The dictionary arrows at the front of `t` (the context of a
    /// polymorphic type, FEAT-0155): their constraints and the rest.
    pub(crate) fn split_dict_arrows(&self, t: &Ty) -> (Vec<Pred>, Ty) {
        let mut preds = Vec::new();
        let mut t = self.shallow(t);
        loop {
            let next = match &t {
                Ty::Fun(d, r) => self.dict_pred(&self.shallow(d)).map(|p| (p, (**r).clone())),
                _ => None,
            };
            match next {
                Some((p, r)) => {
                    preds.push(p);
                    t = self.shallow(&r);
                }
                None => return (preds, t),
            }
        }
    }

    /// Instantiates the polymorphic type `t` of `e` (RankNTypes): fresh
    /// metas for its variables and dictionary holes for its context
    /// (FEAT-0155), again while the result is polymorphic. A polymorphic
    /// local is applied to the types; another expression is bound first.
    fn instantiate_poly(&mut self, e: tast::Expr, t: Ty, span: Span) -> (tast::Expr, Ty) {
        let mut e = e;
        let mut t = t;
        loop {
            let Ty::Forall(vs, b) = self.shallow(&t) else {
                return (e, t);
            };
            let ms: Vec<Ty> = vs.iter().map(|_| self.fresh()).collect();
            let sub: Vec<(String, Ty)> = vs.iter().cloned().zip(ms.iter().cloned()).collect();
            e = match e {
                tast::Expr::Local(n, _) => tast::Expr::Global(n, ms),
                other => {
                    let n = self.fresh_name("$inst");
                    tast::Expr::Let(
                        vec![BindGroup::NonRec(tast::Bind {
                            name: n.clone(),
                            tvs: Vec::new(),
                            ty: Ty::Forall(vs.clone(), b.clone()),
                            rhs: other,
                            span,
                            strict: false,
                        })],
                        Box::new(tast::Expr::Global(n, ms)),
                    )
                }
            };
            let (preds, rest) = self.split_dict_arrows(&b.subst(&sub));
            for p in preds {
                let h = self.want(p, span);
                e = tast::Expr::App(Box::new(e), Box::new(tast::Expr::Hole(h)));
            }
            t = rest;
        }
    }

    /// `t` for messages: the dictionary arrows of polymorphic types (their
    /// contexts, FEAT-0155) shown as `C a => τ`.
    pub(crate) fn for_display(&self, t: &Ty) -> Ty {
        if !self.fams.reps.is_empty() {
            let t = self.fam_display(t);
            return self.for_display_in(&t);
        }
        self.for_display_in(t)
    }

    fn for_display_in(&self, t: &Ty) -> Ty {
        match t {
            Ty::Forall(vs, b) => {
                let (preds, rest) = self.split_dict_arrows(b);
                let body = self.for_display(&rest);
                let body = match preds.len() {
                    0 => body,
                    1 => Ty::con(&ctx_tc(), vec![preds[0].dict_ty(), body]),
                    n => Ty::con(
                        &ctx_tc(),
                        vec![
                            Ty::con(&tuple_tc(n), preds.iter().map(Pred::dict_ty).collect()),
                            body,
                        ],
                    ),
                };
                Ty::Forall(vs.clone(), Box::new(body))
            }
            Ty::Fun(a, b) => Ty::fun(self.for_display(a), self.for_display(b)),
            Ty::App(a, b) => Ty::App(Box::new(self.for_display(a)), Box::new(self.for_display(b))),
            _ => t.clone(),
        }
    }

    /// Infers the type of `e`. A polymorphic type (RankNTypes: a variable
    /// bound to a polymorphic argument, the result of an application) is
    /// instantiated, as GHC types an expression in inference mode
    /// (FEAT-0155); checking against a polymorphic type is `check_poly`.
    fn infer(&mut self, e: &ast::Expr, expected: Option<&Ty>) -> (tast::Expr, Ty) {
        let (te, t) = self.infer_poly(e, expected);
        if matches!(self.shallow(&t), Ty::Forall(..)) {
            return self.instantiate_poly(te, t, e.span);
        }
        (te, t)
    }

    fn infer_poly(&mut self, e: &ast::Expr, expected: Option<&Ty>) -> (tast::Expr, Ty) {
        if cirka_diagnostics::stack::exhausted() {
            return self.nested_too_deeply(e.span);
        }
        let sp = e.span;
        match &e.kind {
            ExprKind::Var(q) => self.var(q),
            ExprKind::Con(q) => {
                let name = q.text();
                if let Some(n) = tuple_arity(&name) {
                    self.ensure_tuple(n);
                }
                if !self.cons.contains_key(&name) {
                    self.error(err(
                        "E0201",
                        sp,
                        format!("constructor `{}` is not defined", short(&name)),
                    ));
                    let t = self.fresh();
                    return (tast::Expr::Error(name, t.clone()), t);
                }
                self.con_expr(&name, sp)
            }
            ExprKind::Lit(l) => self.lit(l, sp),
            ExprKind::App(f, a) => {
                let (tf, ft) = self.infer(f, None);
                let ft = self.shallow(&ft);
                if let Some((m, at, rt)) = as_mul_fun(&ft) {
                    self.lin_args.insert(a.span, m.clone());
                    let (at, rt) = (at.clone(), rt.clone());
                    let at = self.con_arg_ty(a, at);
                    if self.has_ltype {
                        self.arg_tys.insert(a.span, at.clone());
                    }
                    let ta = self.marked(a, &at);
                    return (tast::Expr::App(Box::new(tf), Box::new(ta)), rt);
                }
                let (at, rt) = match ft {
                    Ty::Fun(a, r) => (*a, *r),
                    other => {
                        let a = self.fresh();
                        let r = self.fresh();
                        if !self.unify(f.span, &Ty::fun(a.clone(), r.clone()), &other) {
                            return (tast::Expr::Error("app".into(), r.clone()), r);
                        }
                        (a, r)
                    }
                };
                let at = self.con_arg_ty(a, at);
                if self.has_ltype {
                    self.arg_tys.insert(a.span, at.clone());
                }
                if self.has_ltype && !con_headed(f) {
                    let from_inst =
                        matches!(self.shallow(&at), Ty::Meta(id) if self.inst_metas.contains(&id));
                    if !from_inst {
                        self.omega_args.push((a.span, at.clone()));
                    }
                }
                let ta = self.marked(a, &at);
                (tast::Expr::App(Box::new(tf), Box::new(ta)), rt)
            }
            ExprKind::Lam(ps, body) => {
                // Parameter types and multiplicities from the expected type.
                let mut tys: Vec<Ty> = Vec::new();
                let mut mults: Vec<Ty> = Vec::new();
                let mut cur = expected.map(|t| self.shallow(t));
                for p in ps {
                    match cur.as_ref().map(|t| (as_mul_fun(t), t)) {
                        Some((Some((m, a, b)), _)) => {
                            let (m, a, b) = (self.shallow(m), a.clone(), self.shallow(b));
                            if m != mult_many() {
                                self.lin_pats.insert(p.span, m.clone());
                            }
                            mults.push(m);
                            tys.push(a);
                            cur = Some(b);
                        }
                        Some((None, Ty::Fun(a, b))) => {
                            let (a, b) = ((**a).clone(), self.shallow(b));
                            mults.push(mult_many());
                            tys.push(a);
                            cur = Some(b);
                        }
                        _ => {
                            mults.push(mult_many());
                            tys.push(self.fresh());
                            cur = None;
                        }
                    }
                }
                let res = match cur {
                    Some(t) if tys.len() == ps.len() => t,
                    _ => self.fresh(),
                };
                let simple: Option<Vec<String>> = ps
                    .iter()
                    .map(|p| match &p.kind {
                        PatKind::Var(v) => Some(v.name.clone()),
                        _ => None,
                    })
                    .collect();
                let te = if let Some(names) = simple {
                    for (n, t) in names.iter().zip(&tys) {
                        self.locals.insert(n.clone(), LocalKind::Mono(t.clone()));
                    }
                    let b = self.marked(body, &res);
                    let mut e = b;
                    for (n, t) in names.into_iter().zip(&tys).rev() {
                        e = tast::Expr::Lam(n, t.clone(), Box::new(e));
                    }
                    e
                } else {
                    let refs: Vec<&ast::Pat> = ps.iter().collect();
                    let (pats, b) = self.branch(&refs, sp, |tc| {
                        let pats: Vec<tast::Pat> =
                            ps.iter().zip(&tys).map(|(p, t)| tc.pat(p, t)).collect();
                        let b = if tc.begin_rhs() {
                            tc.marked(body, &res)
                        } else {
                            tc.inaccessible(&res)
                        };
                        let b = if tc.clause_dead() {
                            tc.inaccessible(&res)
                        } else {
                            b
                        };
                        (pats, b)
                    });
                    let vars: Vec<(String, Ty)> = tys
                        .iter()
                        .map(|t| (self.fresh_name("$l"), t.clone()))
                        .collect();
                    let m = tast::Expr::Match(
                        vars.clone(),
                        vec![Clause {
                            pats,
                            rhs: Rhs {
                                wheres: Vec::new(),
                                body: vec![(Vec::new(), b)],
                            },
                            span: sp,
                        }],
                        res.clone(),
                        tast::Fail::new(self.ghc_loc(sp), "Non-exhaustive patterns in lambda"),
                    );
                    let mut e = m;
                    for (n, t) in vars.into_iter().rev() {
                        e = tast::Expr::Lam(n, t, Box::new(e));
                    }
                    e
                };
                let ty = tys
                    .into_iter()
                    .zip(mults)
                    .rev()
                    .fold(res, |r, (a, m)| mul_fun(m, a, r));
                (te, ty)
            }
            ExprKind::Let(ds, body) => {
                let gs = self.local_decls(ds);
                let (b, t) = self.infer(body, expected);
                let b = self.mark(body.span, b, &t);
                (tast::Expr::Let(gs, Box::new(b)), t)
            }
            ExprKind::If(c, t, f) => {
                let b = self.bool_ty();
                let tc = self.expr(c, &b);
                let res = expected.cloned().unwrap_or_else(|| self.fresh());
                let tt = self.marked(t, &res);
                let tf = self.marked(f, &res);
                let e = self.match_on(
                    tc,
                    b,
                    vec![(self.con_pat0("True"), tt), (self.con_pat0("False"), tf)],
                    res.clone(),
                    sp,
                );
                (e, res)
            }
            ExprKind::MultiIf(gs) => {
                let res = expected.cloned().unwrap_or_else(|| self.fresh());
                let body = gs
                    .iter()
                    .map(|g| self.guarded(&g.guards, &g.body, &res))
                    .collect();
                let m = tast::Expr::Match(
                    Vec::new(),
                    vec![Clause {
                        pats: Vec::new(),
                        rhs: Rhs {
                            wheres: Vec::new(),
                            body,
                        },
                        span: sp,
                    }],
                    res.clone(),
                    tast::Fail::new(self.ghc_loc(sp), "Non-exhaustive guards in multi-way if"),
                );
                (m, res)
            }
            ExprKind::Case(s, alts) => {
                let st = self.fresh();
                let ts = self.expr(s, &st);
                let res = expected.cloned().unwrap_or_else(|| self.fresh());
                let clauses = self.alts(alts, &st, &res);
                let v = self.fresh_name("$c");
                let fail = tast::Fail::new(self.ghc_loc(sp), "Non-exhaustive patterns in case");
                let m =
                    tast::Expr::Match(vec![(v.clone(), st.clone())], clauses, res.clone(), fail);
                (self.let_mono(&v, st, ts, m), res)
            }
            ExprKind::LamCase(alts) => {
                let st = self.fresh();
                let mut mult = mult_many();
                let mut arg = None;
                let res = expected
                    .and_then(|t| {
                        let t = self.shallow(t);
                        if let Some((m, a, r)) = as_mul_fun(&t) {
                            mult = m.clone();
                            arg = Some(a.clone());
                            return Some(r.clone());
                        }
                        match t {
                            Ty::Fun(a, r) => {
                                arg = Some(*a);
                                Some(*r)
                            }
                            _ => None,
                        }
                    })
                    .unwrap_or_else(|| self.fresh());
                // With a GADT or existential constructor, the scrutinee
                // type is the expected argument type (FEAT-0140).
                if let Some(a) = arg
                    && alts.iter().any(|x| self.names_special_con(&x.pat))
                {
                    self.unify(sp, &st, &a);
                }
                if mult != mult_many() {
                    self.lin_pats.insert(sp, mult.clone());
                }
                let clauses = self.alts(alts, &st, &res);
                let v = self.fresh_name("$c");
                let fail = tast::Fail::new(self.ghc_loc(sp), "Non-exhaustive patterns in \\case");
                let m =
                    tast::Expr::Match(vec![(v.clone(), st.clone())], clauses, res.clone(), fail);
                (
                    tast::Expr::Lam(v, st.clone(), Box::new(m)),
                    mul_fun(mult, st, res),
                )
            }
            ExprKind::Do(ss) => {
                let (e, t) = self.do_stmts(ss, sp, expected);
                if self.has_ltype {
                    self.do_tys.insert(sp, t.clone());
                }
                (e, t)
            }
            ExprKind::Tuple(es) => {
                let tc = self.ensure_tuple(es.len());
                let (mut f, mut ft) = self.con_expr(&tc, sp);
                for x in es {
                    let a = self.fresh();
                    // Marked like constructor arguments: a linear-only
                    // component is evaluated before the tuple is built
                    // (Strict-Linear, BUG-0009).
                    let ta = self.marked(x, &a);
                    (f, ft) = self.app(x.span, (f, ft), ta, &a);
                }
                (f, ft)
            }
            ExprKind::TupleSection(parts) => {
                let tc = self.ensure_tuple(parts.len());
                let (mut f, mut ft) = self.con_expr(&tc, sp);
                let mut lams = Vec::new();
                for p in parts {
                    let a = self.fresh();
                    let ta = match p {
                        Some(x) => self.expr(x, &a),
                        None => {
                            let v = self.fresh_name("$s");
                            lams.push((v.clone(), a.clone()));
                            tast::Expr::Local(v, a.clone())
                        }
                    };
                    (f, ft) = self.app(sp, (f, ft), ta, &a);
                }
                for (v, t) in lams.into_iter().rev() {
                    ft = Ty::fun(t.clone(), ft);
                    f = tast::Expr::Lam(v, t, Box::new(f));
                }
                (f, ft)
            }
            ExprKind::List(es) => {
                let a = self.fresh();
                let items: Vec<tast::Expr> = es.iter().map(|x| self.expr(x, &a)).collect();
                (self.list_lit(items, &a), Ty::list(a))
            }
            ExprKind::Range(from, then, to) => {
                let name = match (then.is_some(), to.is_some()) {
                    (false, false) => "Prelude.enumFrom",
                    (true, false) => "Prelude.enumFromThen",
                    (false, true) => "Prelude.enumFromTo",
                    (true, true) => "Prelude.enumFromThenTo",
                };
                let mut f = self.sugar(name, sp);
                for x in std::iter::once(from).chain(then.iter()).chain(to.iter()) {
                    let a = self.fresh();
                    let ta = self.expr(x, &a);
                    f = self.app(x.span, f, ta, &a);
                }
                f
            }
            ExprKind::ListComp(h, qs) => {
                let a = self.fresh();
                // With GADT equalities in a generator, the element type
                // comes from the expected type: it cannot be inferred
                // inside the generator's scope (E0620).
                if let Some(exp) = expected
                    && qs
                        .iter()
                        .any(|q| matches!(q, Stmt::Bind(p, ..) if self.names_eq_con(p)))
                {
                    self.unify_hint(&Ty::list(a.clone()), exp);
                }
                let e = self.list_comp(h, qs, &a, sp);
                (e, Ty::list(a))
            }
            ExprKind::LeftSection(x, op) => {
                // `(x op)` is `(op x)`.
                let f = self.var_or_con(op);
                let a = self.fresh();
                let tx = self.expr(x, &a);
                self.app(sp, f, tx, &a)
            }
            ExprKind::RightSection(op, x) => {
                // `(op x)` is `\y -> op y x`.
                let (f, ft) = self.var_or_con(op);
                let a = self.fresh();
                let b = self.fresh();
                let r = self.fresh();
                self.unify(
                    op.span,
                    &Ty::funs(vec![a.clone(), b.clone()], r.clone()),
                    &ft,
                );
                let tx = self.expr(x, &b);
                let y = self.fresh_name("$s");
                let body = tast::Expr::App(
                    Box::new(tast::Expr::App(
                        Box::new(f),
                        Box::new(tast::Expr::Local(y.clone(), a.clone())),
                    )),
                    Box::new(tx),
                );
                (tast::Expr::Lam(y, a.clone(), Box::new(body)), Ty::fun(a, r))
            }
            ExprKind::Typed(x, t) => self.typed(x, t, sp),
            ExprKind::RecordCon(c, fs) => self.record_con(c, fs, sp),
            ExprKind::RecordUpd(x, fs) => self.record_upd(x, fs, sp),
            ExprKind::OpSeq(_) | ExprKind::Paren(_) => {
                self.error(err("E0102", sp, "internal: unresolved operator expression"));
                let t = self.fresh();
                (tast::Expr::Error("ops".into(), t.clone()), t)
            }
            ExprKind::Error => {
                let t = self.fresh();
                (tast::Expr::Error("error".into(), t.clone()), t)
            }
        }
    }

    /// LinearTypes: data constructors are linear functions. An argument
    /// headed by a constructor is checked against the expected type with
    /// its linear arrows made unrestricted (the multiplicity is erased and
    /// the linearity checker treats constructor fields as linear).
    fn con_arg_ty(&self, a: &ast::Expr, t: Ty) -> Ty {
        if !con_headed(a) {
            return t;
        }
        let t = self.shallow(&t);
        match as_mul_fun(&t) {
            Some((_, x, r)) => {
                let r = self.con_arg_ty(a, r.clone());
                Ty::fun(x.clone(), r)
            }
            None => t,
        }
    }

    fn var_or_con(&mut self, q: &ast::QName) -> (tast::Expr, Ty) {
        if q.is_con() {
            let n = q.text();
            if self.cons.contains_key(&n) {
                return self.con_expr(&n, q.span);
            }
        }
        self.var(q)
    }

    /// `error` of the base library becomes `cirkaErrorCalledAt "<site>"`,
    /// so that the message has GHC's `CallStack` line.
    fn error_with_call_site(&mut self, name: &str, sp: Span) -> Option<(tast::Expr, Ty)> {
        let base = achc_rename::BASE_MODULE;
        let (fun, helper) = [
            ("error", "cirkaErrorCalledAt"),
            ("undefined", "cirkaUndefinedAt"),
        ]
        .into_iter()
        .find(|(f, _)| name == format!("{base}.{f}"))?;
        let helper = format!("{base}.{helper}");
        let s = self.globals.get(&helper)?.clone();
        let (sm, mods) = self.sources.as_ref()?;
        let file = sm.get(sp.file)?;
        let (line, col) = file.line_col(sp.start);
        let module = mods.get(&sp.file.0)?;
        let site = format!(
            "{fun}, called at {}:{line}:{col} in main:{module}",
            file.name
        );
        let f = self.let_ref(&helper, &s, sp);
        let st = Ty::list(Ty::Con(prim("Char")));
        Some(self.app(sp, f, tast::Expr::Lit(tast::Lit::Str(site.into())), &st))
    }

    fn var(&mut self, q: &ast::QName) -> (tast::Expr, Ty) {
        let name = q.text();
        if q.qual.is_none() {
            match self.locals.get(&name).cloned() {
                Some(LocalKind::Mono(t)) => {
                    // A polymorphic argument (RankNTypes) is instantiated
                    // at each use, with dictionary holes for its context
                    // (FEAT-0155).
                    if matches!(self.shallow(&t), Ty::Forall(..)) {
                        let e = tast::Expr::Local(name, t.clone());
                        return self.instantiate_poly(e, t, q.span);
                    }
                    return (tast::Expr::Local(name, t.clone()), t);
                }
                Some(LocalKind::Let(s)) => return self.let_ref(&name, &s, q.span),
                None => {
                    self.error(err(
                        "E0201",
                        q.span,
                        format!("`{}` is not defined", short(&name)),
                    ));
                    let t = self.fresh();
                    return (tast::Expr::Error(name, t.clone()), t);
                }
            }
        }
        if q.is_con() {
            if self.cons.contains_key(&name) {
                return self.con_expr(&name, q.span);
            }
            self.error(err(
                "E0201",
                q.span,
                format!("constructor `{}` is not defined", short(&name)),
            ));
            let t = self.fresh();
            return (tast::Expr::Error(name, t.clone()), t);
        }
        if let Some(e) = self.error_with_call_site(&name, q.span) {
            return e;
        }
        match self.globals.get(&name).cloned() {
            Some(s) => self.let_ref(&name, &s, q.span),
            None => {
                let d = match self.escaped_fields.get(&name) {
                    // A field of an existential type (FEAT-0146), as GHC.
                    Some((c, v)) => err(
                        "E0621",
                        q.span,
                        format!(
                            "the record selector `{}` cannot be used as a function: the field's \
                             type mentions the existential type variable `{}` of the constructor \
                             `{}`",
                            short(&name),
                            achc_rename::display_name(v),
                            short(c)
                        ),
                    )
                    .with_help(format!("match the constructor `{}` instead", short(c))),
                    None => err(
                        "E0201",
                        q.span,
                        format!("`{}` is not defined", short(&name)),
                    ),
                };
                self.error(d);
                let t = self.fresh();
                (tast::Expr::Error(name, t.clone()), t)
            }
        }
    }

    /// A reference to a let-bound name (monomorphic inside its own group).
    fn let_ref(&mut self, name: &str, s: &Scheme, span: Span) -> (tast::Expr, Ty) {
        // A reference within a group being inferred: the group's
        // variables and dictionaries are filled in when it is generalized.
        // A scheme with a context (a signature whose context mentions only
        // outer type variables, BUG-0058) is instantiated as usual.
        if s.vars.is_empty()
            && s.preds.is_empty()
            && let Some(tvs) = self.rec_tvs.get(name)
            && tvs.is_empty()
        {
            return (
                tast::Expr::Global(name.to_string(), vec![Ty::Con(REC.into())]),
                s.ty.clone(),
            );
        }
        let (e, t) = self.global_ref(name, s, span);
        if self.has_ltype
            && let tast::Expr::Global(_, inst) = head_global(&e)
        {
            for (v, m) in s.vars.iter().zip(inst.clone()) {
                if !self.ltype_vars.contains(v) {
                    if let Ty::Meta(id) = m {
                        self.inst_metas.insert(id);
                    }
                    self.inst_checks
                        .push((span, name.to_string(), v.clone(), m));
                }
            }
        }
        (e, t)
    }

    /// Checks an expression; with linear-only types, marks it with its span
    /// for the insertions of FEAT-0122.
    fn marked(&mut self, e: &ast::Expr, t: &Ty) -> tast::Expr {
        let te = self.expr(e, t);
        self.mark(e.span, te, t)
    }

    fn mark(&self, sp: Span, e: tast::Expr, t: &Ty) -> tast::Expr {
        if self.has_ltype {
            tast::Expr::Mark(sp, Box::new(e), t.clone())
        } else {
            e
        }
    }

    /// Records the kind annotation of a type variable (`LType`).
    fn note_tyvar_kind(&mut self, v: &str, k: Option<&ast::KindSig>) {
        if k == Some(&ast::KindSig::LType) {
            self.ltype_vars.insert(v.to_string());
            self.has_ltype = true;
        }
    }

    /// Whether values of a type are linear-only (kind `LType`): `Unique`
    /// and types declared `:: LType`, data types with such a field (the lub
    /// of the field kinds, 03-type-system.md §1.1) and `LType` variables.
    pub fn is_ltype(&self, t: &Ty) -> bool {
        if !self.has_ltype {
            return false;
        }
        self.is_ltype_in(&self.zonk(t), &mut Vec::new())
    }

    /// Whether a value of a type may hold a closure (and so use the
    /// variables it captures more than once): functions, `IO` actions,
    /// type variables and data types with such a field.
    pub fn may_hold_closure(&self, t: &Ty) -> bool {
        self.closure_in(&self.zonk(t), &mut Vec::new())
    }

    fn closure_in(&self, t: &Ty, visiting: &mut Vec<String>) -> bool {
        match t {
            Ty::Fun(..) | Ty::Forall(..) | Ty::Var(_) | Ty::Meta(_) => true,
            Ty::Con(_) | Ty::App(..) => {
                let (h, args) = t.spine();
                let Ty::Con(n) = h else {
                    return true;
                };
                if *n == fun_tc() || *n == prim("IO") {
                    return true;
                }
                if visiting.contains(n) {
                    return false;
                }
                let Some(d) = self.datas.get(n) else {
                    // Primitive types.
                    return args.iter().any(|a| self.closure_in(a, visiting));
                };
                if args.len() != d.params.len() {
                    return true;
                }
                let sub: Vec<(String, Ty)> = d
                    .params
                    .iter()
                    .cloned()
                    .zip(args.iter().map(|a| (*a).clone()))
                    .collect();
                visiting.push(n.clone());
                let r = d.cons.iter().any(|c| {
                    self.cons.get(c).is_none_or(|ci| {
                        ci.fields
                            .iter()
                            .any(|f| self.closure_in(&f.subst(&sub), visiting))
                    })
                });
                visiting.pop();
                r
            }
        }
    }

    /// Whether a linear-only value of a type may hold a resource that the
    /// unwinding cannot free (03-type-system.md §8, W0305): a linear-only
    /// type of an `Unsafe.*` module (`OwnedPtr`) or an `LType` variable,
    /// also inside the fields of other data types. The program's `LType`s
    /// and `Unique` are looked into: with memory only, the landing pads
    /// give them back.
    pub fn may_hold_resource(&self, t: &Ty) -> bool {
        self.has_ltype && self.resource_in(&self.zonk(t), &mut Vec::new())
    }

    fn resource_in(&self, t: &Ty, visiting: &mut Vec<String>) -> bool {
        match t {
            Ty::Var(v) => self.ltype_vars.contains(v),
            Ty::Fun(..) | Ty::Forall(..) | Ty::Meta(_) => false,
            Ty::Con(_) | Ty::App(..) => {
                let (h, args) = t.spine();
                let Ty::Con(n) = h else {
                    return false;
                };
                if n == "Cirka.Ownership.Unique" {
                    return false;
                }
                if let Some(&k) = self.resource_datas.get(n) {
                    return args.len() >= k;
                }
                if visiting.contains(n) || self.type_datas.contains(n) {
                    return false;
                }
                let Some(d) = self.datas.get(n) else {
                    return false;
                };
                if args.len() != d.params.len() {
                    return false;
                }
                let sub: Vec<(String, Ty)> = d
                    .params
                    .iter()
                    .cloned()
                    .zip(args.iter().map(|a| (*a).clone()))
                    .collect();
                visiting.push(n.clone());
                let r = d.cons.iter().any(|c| {
                    self.cons.get(c).is_some_and(|ci| {
                        ci.fields
                            .iter()
                            .any(|f| self.resource_in(&f.subst(&sub), visiting))
                    })
                });
                visiting.pop();
                r
            }
        }
    }

    fn is_ltype_in(&self, t: &Ty, visiting: &mut Vec<String>) -> bool {
        match t {
            Ty::Var(v) => self.ltype_vars.contains(v),
            Ty::Fun(..) | Ty::Forall(..) | Ty::Meta(_) => false,
            Ty::Con(_) | Ty::App(..) => {
                let (h, args) = t.spine();
                let Ty::Con(n) = h else {
                    return false;
                };
                if let Some(&k) = self.ltype_datas.get(n) {
                    return args.len() >= k;
                }
                if visiting.contains(n) || self.type_datas.contains(n) {
                    return false;
                }
                let Some(d) = self.datas.get(n) else {
                    return false;
                };
                if args.len() != d.params.len() {
                    return false;
                }
                let sub: Vec<(String, Ty)> = d
                    .params
                    .iter()
                    .cloned()
                    .zip(args.iter().map(|a| (*a).clone()))
                    .collect();
                visiting.push(n.clone());
                let r = d.cons.iter().any(|c| {
                    self.cons.get(c).is_some_and(|ci| {
                        ci.fields
                            .iter()
                            .any(|f| self.is_ltype_in(&f.subst(&sub), visiting))
                    })
                });
                visiting.pop();
                r
            }
        }
    }

    fn lit(&mut self, l: &ast::Lit, sp: Span) -> (tast::Expr, Ty) {
        match l {
            ast::Lit::Int(n) => {
                if let Some(c) = self.overloaded("Prelude.Num", "Prelude.fromInteger") {
                    let t = self.fresh();
                    let h = self.want(Pred::new(&c, t.clone()), sp);
                    let l = match i64::try_from(*n) {
                        Ok(n) => tast::Lit::Int(n),
                        Err(_) => tast::Lit::BigInt(*n),
                    };
                    return (tast::Expr::OverLit(l, t.clone(), h), t);
                }
                (
                    tast::Expr::Lit(tast::Lit::Int(*n as i64)),
                    self.lit_ty("Int"),
                )
            }
            ast::Lit::Frac(x) => {
                if let Some(c) = self.overloaded("Prelude.Fractional", "Prelude.fromRational") {
                    let t = self.fresh();
                    let h = self.want(Pred::new(&c, t.clone()), sp);
                    return (tast::Expr::OverLit(tast::Lit::Double(*x), t.clone(), h), t);
                }
                (
                    tast::Expr::Lit(tast::Lit::Double(*x)),
                    self.lit_ty("Double"),
                )
            }
            ast::Lit::Char(c) => (tast::Expr::Lit(tast::Lit::Char(*c)), self.lit_ty("Char")),
            ast::Lit::Str(s) => {
                let c = self.lit_ty("Char");
                (tast::Expr::Lit(tast::Lit::Str(s.clone())), Ty::list(c))
            }
        }
    }

    /// The class of overloaded literals when the Prelude defines it.
    fn overloaded(&self, class: &str, method: &str) -> Option<String> {
        let class = self.wired(class);
        (self.classes.contains_key(&class) && self.globals.contains_key(&self.wired(method)))
            .then_some(class)
    }

    fn list_lit(&mut self, items: Vec<tast::Expr>, a: &Ty) -> tast::Expr {
        let nil = tast::Expr::Con(list_tc(), vec![a.clone()]);
        items.into_iter().rev().fold(nil, |acc, x| {
            tast::Expr::App(
                Box::new(tast::Expr::App(
                    Box::new(tast::Expr::Con(prim(":"), vec![a.clone()])),
                    Box::new(x),
                )),
                Box::new(acc),
            )
        })
    }

    fn con_pat0(&self, name: &str) -> tast::Pat {
        tast::Pat::Con(prim(name), Vec::new(), Vec::new())
    }

    fn let_mono(&mut self, v: &str, t: Ty, rhs: tast::Expr, body: tast::Expr) -> tast::Expr {
        tast::Expr::Let(
            vec![BindGroup::NonRec(tast::Bind {
                name: v.to_string(),
                tvs: Vec::new(),
                ty: t,
                rhs,
                span: Span::DUMMY,
                strict: false,
            })],
            Box::new(body),
        )
    }

    /// `case scrut of { p1 -> e1; ... }` with already typed parts.
    fn match_on(
        &mut self,
        scrut: tast::Expr,
        st: Ty,
        alts: Vec<(tast::Pat, tast::Expr)>,
        res: Ty,
        sp: Span,
    ) -> tast::Expr {
        let v = self.fresh_name("$c");
        let clauses = alts
            .into_iter()
            .map(|(p, e)| Clause {
                pats: vec![p],
                rhs: Rhs {
                    wheres: Vec::new(),
                    body: vec![(Vec::new(), e)],
                },
                span: sp,
            })
            .collect();
        let m = tast::Expr::Match(
            vec![(v.clone(), st.clone())],
            clauses,
            res,
            tast::Fail::default(),
        );
        self.let_mono(&v, st, scrut, m)
    }

    fn alts(&mut self, alts: &[ast::Alt], st: &Ty, res: &Ty) -> Vec<Clause> {
        alts.iter()
            .map(|a| {
                let (p, rhs) = self.branch(&[&a.pat], a.span, |tc| {
                    let p = tc.pat(&a.pat, st);
                    (p, tc.clause_rhs(&a.rhs, res))
                });
                Clause {
                    pats: vec![p],
                    rhs,
                    span: a.span,
                }
            })
            .collect()
    }

    /// Whether a pattern names a GADT or existential constructor.
    fn names_special_con(&self, p: &ast::Pat) -> bool {
        self.names_con_where(p, &|k| !k.vanilla())
    }

    /// Whether a pattern names a constructor with GADT equalities.
    fn names_eq_con(&self, p: &ast::Pat) -> bool {
        self.names_con_where(p, &|k| !k.eqs.is_empty())
    }

    /// Whether a pattern names a constructor that satisfies `special`.
    fn names_con_where(&self, p: &ast::Pat, special: &dyn Fn(&ConInfo) -> bool) -> bool {
        let is = |c: &ast::QName| self.cons.get(&c.text()).is_some_and(special);
        let sub = |q: &ast::Pat| self.names_con_where(q, special);
        match &p.kind {
            PatKind::Con(c, ps) => is(c) || ps.iter().any(sub),
            PatKind::Record(c, fs) => is(c) || fs.iter().any(|(_, q)| q.as_ref().is_some_and(sub)),
            PatKind::Tuple(ps) | PatKind::List(ps) => ps.iter().any(sub),
            PatKind::As(_, q)
            | PatKind::Lazy(q)
            | PatKind::Bang(q)
            | PatKind::Paren(q)
            | PatKind::Typed(q, _) => sub(q),
            PatKind::Var(_)
            | PatKind::Wild
            | PatKind::Lit(_)
            | PatKind::NegLit(_)
            | PatKind::OpSeq(_)
            | PatKind::Error => false,
        }
    }

    /// The branch scope of a clause (FEAT-0140, 14-achc-advanced.md §2.1):
    /// `f` checks the clause's patterns `pats`, calls [`Self::begin_rhs`],
    /// then checks its right-hand side. Only a clause whose patterns name a
    /// GADT or existential constructor opens a scope: one level deeper, the
    /// existential skolems, packed dictionaries and local type equalities
    /// of its patterns, and the constraints of the clause solved at its end
    /// with those givens and equalities. `span` is the span of the clause's
    /// `Clause` (the key of [`Tc::clause_refine`]). Other clauses are
    /// checked as before.
    fn branch<R>(&mut self, pats: &[&ast::Pat], span: Span, f: impl FnOnce(&mut Self) -> R) -> R {
        if !pats.iter().any(|p| self.names_special_con(p)) {
            // The type variables that pattern signatures bind are in scope
            // over the clause (BUG-0053).
            let scoped_len = self.scoped.len();
            let binds = std::mem::replace(&mut self.pat_binds_tyvars, true);
            let r = f(self);
            self.pat_binds_tyvars = binds;
            self.scoped.truncate(scoped_len);
            return r;
        }
        let wstart = self.wanted.len();
        let gstart = self.givens.len();
        let rstart = self.refine.len();
        let scope_base = std::mem::replace(&mut self.scope_base, rstart);
        let untouchable = self.untouchable;
        let inaccessible = std::mem::replace(&mut self.clause_inaccessible, false);
        let skip_rhs = std::mem::replace(&mut self.clause_skip_rhs, false);
        let skolems = std::mem::take(&mut self.branch_skolems);
        let place = std::mem::replace(&mut self.pat_place, PatPlace::Branch);
        let scoped_len = self.scoped.len();
        self.level += 1;
        let r = f(self);
        self.level -= 1;
        self.scoped.truncate(scoped_len);
        self.pat_place = place;
        let mut sks = std::mem::replace(&mut self.branch_skolems, skolems);
        // The constraints on refined variables are solved here, while the
        // equalities hold.
        sks.extend(self.refine[rstart..].iter().map(|r| r.var.clone()));
        // A constraint on exactly a packed dictionary's type is solved by
        // it, even when that type is not the branch's own (`Ctx a` with
        // `Pretty a =>`): the dictionary is the one the value carries.
        // Under the clause's equalities, any given that matches only
        // through them is used here too (`Pretty Int` by `Pretty a` with
        // `a ~ Int`).
        let refined = self.refine.len() > rstart;
        let mut rest = Vec::new();
        for w in self.wanted.split_off(wstart) {
            let found = self.solving(&w, |tc| {
                let mut found = tc.given_dict(&w.pred, gstart);
                if found.is_none() && refined {
                    found = tc.given_dict(&w.pred, 0);
                }
                found
            });
            match found {
                Some(e) => {
                    self.dict_sol.insert(w.hole, e);
                }
                None => rest.push(w),
            }
        }
        self.solve_sig(rest, &sks);
        self.givens.truncate(gstart);
        if self.refine.len() > rstart {
            let own = self.refine[rstart..]
                .iter()
                .map(|r| (r.var.clone(), self.zonk(&r.ty)))
                .collect();
            self.clause_refine.insert(span, own);
        }
        self.refine.truncate(rstart);
        // The constraints deferred out of the scope arose outside its
        // equalities (or do not depend on them).
        let from = wstart.min(self.wanted.len());
        for w in &mut self.wanted[from..] {
            w.depth = w.depth.min(rstart);
        }
        self.scope_base = scope_base;
        self.untouchable = untouchable;
        self.clause_inaccessible = inaccessible;
        self.clause_skip_rhs = skip_rhs;
        r
    }

    /// The end of a clause's patterns in [`Self::branch`]. `false` when the
    /// right-hand side is not checked: a GADT pattern of the clause was
    /// refused, so its equalities are unknown (the error is reported).
    fn begin_rhs(&mut self) -> bool {
        self.pat_place = PatPlace::Other;
        self.pat_binds_tyvars = false;
        !self.clause_skip_rhs
    }

    /// Whether the right-hand side of the clause being checked is replaced
    /// by [`Self::inaccessible`]: the clause is inaccessible (W0623; its
    /// right-hand side is still checked, as GHC does), or its right-hand
    /// side was not checked.
    fn clause_dead(&self) -> bool {
        self.clause_inaccessible || self.clause_skip_rhs
    }

    /// The right-hand side of an inaccessible clause, of type `t`.
    fn inaccessible(&self, t: &Ty) -> tast::Expr {
        tast::Expr::Error("inaccessible alternative".into(), t.clone())
    }

    /// The right-hand side `r` of a clause with result type `res`, unless
    /// the clause is inaccessible.
    fn clause_rhs(&mut self, r: &ast::Rhs, res: &Ty) -> Rhs {
        let checked = self.begin_rhs().then(|| self.rhs(r, res));
        match checked {
            Some(rhs) if !self.clause_dead() => rhs,
            _ => Rhs {
                wheres: Vec::new(),
                body: vec![(Vec::new(), self.inaccessible(res))],
            },
        }
    }

    /// The statements `ss` of a `do` block; `expected` is the type of the
    /// block when it is checked against one (it is used only to type the
    /// statements after a bind with GADT equalities, FEAT-0140).
    fn do_stmts(&mut self, ss: &[Stmt], sp: Span, expected: Option<&Ty>) -> (tast::Expr, Ty) {
        let Some((s, rest)) = ss.split_first() else {
            self.error(err("E0102", sp, "empty `do` block"));
            let t = self.fresh();
            return (tast::Expr::Error("do".into(), t.clone()), t);
        };
        if rest.is_empty() {
            return match s {
                Stmt::Expr(e) => {
                    let (te, t) = self.infer(e, None);
                    (self.mark(e.span, te, &t), t)
                }
                _ => {
                    let t = self.fresh();
                    (tast::Expr::Error("do".into(), t.clone()), t)
                }
            };
        }
        match s {
            Stmt::Expr(e) => {
                let then = self.sugar("Prelude.>>", e.span);
                let a = self.fresh();
                // Marked: a guard may wrap the statement (FEAT-0145).
                let te = self.marked(e, &a);
                let f = self.app(e.span, then, te, &a);
                let (r, rt) = self.do_stmts(rest, sp, expected);
                self.app(sp, f, r, &rt)
            }
            Stmt::Bind(p, e, bsp) => {
                let bind = self.sugar("Prelude.>>=", *bsp);
                let a = self.fresh();
                let te = self.marked(e, &a);
                let f = self.app(e.span, bind, te, &a);
                // The bound value's type is the argument of the monad.
                let x = self.fresh();
                let m = self.fresh();
                self.unify(
                    e.span,
                    &Ty::App(Box::new(m.clone()), Box::new(x.clone())),
                    &a,
                );
                // In a branch scope (FEAT-0140), the statements after the
                // bind are its right-hand side, in the monad of `e`, which
                // is known before the scope ends.
                let after = self.names_special_con(p).then(|| self.fresh());
                // With GADT equalities, the type of the statements comes
                // from the block's expected type: it cannot be inferred
                // inside the scope (E0620).
                if let (Some(b), Some(exp)) = (&after, expected)
                    && self.names_eq_con(p)
                {
                    let mb = Ty::App(Box::new(m.clone()), Box::new(b.clone()));
                    self.unify_hint(&mb, exp);
                }
                let (tp, (r, rt)) = self.branch(&[p], *bsp, |tc| {
                    let tp = tc.pat(p, &x);
                    let (r, rt) = if tc.begin_rhs() {
                        tc.do_stmts(rest, sp, expected)
                    } else {
                        let t = tc.fresh();
                        (tc.inaccessible(&t), t)
                    };
                    let r = if tc.clause_dead() {
                        tc.inaccessible(&rt)
                    } else {
                        r
                    };
                    // The statements after the binding: what it binds and
                    // they leave unused is given up after them (FEAT-0145).
                    let r = tc.mark_rest(rest, r, &rt);
                    if let Some(b) = &after {
                        tc.unify(sp, &Ty::App(Box::new(m.clone()), Box::new(b.clone())), &rt);
                    }
                    (tp, (r, rt))
                });
                // After an escape (E0621), the statements' type is not
                // reported again.
                let rt = match after {
                    Some(b) => Ty::App(Box::new(m), Box::new(b)),
                    None => rt,
                };
                let v = self.fresh_name("$d");
                let body = if let tast::Pat::Var(n, t) = &tp {
                    tast::Expr::Lam(n.clone(), t.clone(), Box::new(r))
                } else {
                    // GHC 9.4's text, with the location of the pattern.
                    let msg = match self.ghc_loc(p.span) {
                        Some(l) => format!("Pattern match failure in 'do' block at {l}"),
                        None => "Pattern match failure in 'do' block".to_string(),
                    };
                    let fail_fn = self.wired("Prelude.fail");
                    let fail = if self.failable(&tp) && self.globals.contains_key(&fail_fn) {
                        // `fail "..."` of `MonadFail` (Haskell 2010 §3.14 with
                        // the MonadFail proposal).
                        let (f, ft) = self.sugar("Prelude.fail", *bsp);
                        let s = tast::Expr::Lit(tast::Lit::Str(msg.into()));
                        let st = Ty::list(Ty::Con(prim("Char")));
                        let (e, et) = self.app(*bsp, (f, ft), s, &st);
                        self.unify(*bsp, &et, &rt);
                        e
                    } else {
                        tast::Expr::Error(msg, rt.clone())
                    };
                    let m = tast::Expr::Match(
                        vec![(v.clone(), x.clone())],
                        vec![
                            Clause {
                                pats: vec![tp],
                                rhs: Rhs {
                                    wheres: Vec::new(),
                                    body: vec![(Vec::new(), r)],
                                },
                                span: *bsp,
                            },
                            Clause {
                                pats: vec![tast::Pat::Wild(x.clone())],
                                rhs: Rhs {
                                    wheres: Vec::new(),
                                    body: vec![(Vec::new(), fail)],
                                },
                                span: Span::DUMMY,
                            },
                        ],
                        rt.clone(),
                        // Lazy patterns fail at the statement (GHC's `dsDo`).
                        tast::Fail::new(self.ghc_loc(*bsp), ""),
                    );
                    tast::Expr::Lam(v, x.clone(), Box::new(m))
                };
                let kt = Ty::fun(x, rt);
                self.app(sp, f, body, &kt)
            }
            Stmt::Let(ds, _) => {
                let gs = self.local_decls(ds);
                let (r, rt) = self.do_stmts(rest, sp, expected);
                let r = self.mark_rest(rest, r, &rt);
                (tast::Expr::Let(gs, Box::new(r)), rt)
            }
        }
    }

    /// Marks the statements `rest` after a binding of a `do` block (their
    /// expression `r`) with their span (`linear::stmts_span`): the linearity
    /// checker gives up there what the binding binds and they leave unused
    /// (FEAT-0145). A single statement is the block's result, which is
    /// marked already.
    fn mark_rest(&self, rest: &[Stmt], r: tast::Expr, t: &Ty) -> tast::Expr {
        if rest.len() > 1 {
            self.mark(crate::linear::stmts_span(rest), r, t)
        } else {
            r
        }
    }

    /// `[h | qs]` with element type `a`.
    fn list_comp(&mut self, h: &ast::Expr, qs: &[Stmt], a: &Ty, sp: Span) -> tast::Expr {
        let Some((q, rest)) = qs.split_first() else {
            let th = self.expr(h, a);
            return self.list_lit(vec![th], a);
        };
        match q {
            Stmt::Expr(c) => {
                let b = self.bool_ty();
                let tc = self.expr(c, &b);
                let inner = self.list_comp(h, rest, a, sp);
                let nil = tast::Expr::Con(list_tc(), vec![a.clone()]);
                let la = Ty::list(a.clone());
                self.match_on(
                    tc,
                    b,
                    vec![
                        (self.con_pat0("True"), inner),
                        (self.con_pat0("False"), nil),
                    ],
                    la,
                    sp,
                )
            }
            Stmt::Let(ds, _) => {
                let gs = self.local_decls(ds);
                let inner = self.list_comp(h, rest, a, sp);
                tast::Expr::Let(gs, Box::new(inner))
            }
            Stmt::Bind(p, l, bsp) => {
                // concatMap (\x -> case x of { p -> [h | rest]; _ -> [] }) l
                let x = self.fresh();
                let tl = self.expr(l, &Ty::list(x.clone()));
                let (tp, inner) = self.branch(&[p], *bsp, |tc| {
                    let tp = tc.pat(p, &x);
                    let inner = if tc.begin_rhs() {
                        tc.list_comp(h, rest, a, sp)
                    } else {
                        tc.inaccessible(&Ty::list(a.clone()))
                    };
                    let inner = if tc.clause_dead() {
                        tc.inaccessible(&Ty::list(a.clone()))
                    } else {
                        inner
                    };
                    (tp, inner)
                });
                let la = Ty::list(a.clone());
                let v = self.fresh_name("$q");
                let m = tast::Expr::Match(
                    vec![(v.clone(), x.clone())],
                    vec![
                        Clause {
                            pats: vec![tp],
                            rhs: Rhs {
                                wheres: Vec::new(),
                                body: vec![(Vec::new(), inner)],
                            },
                            span: *bsp,
                        },
                        Clause {
                            pats: vec![tast::Pat::Wild(x.clone())],
                            rhs: Rhs {
                                wheres: Vec::new(),
                                body: vec![(
                                    Vec::new(),
                                    tast::Expr::Con(list_tc(), vec![a.clone()]),
                                )],
                            },
                            // Generated: never reported as redundant.
                            span: Span::DUMMY,
                        },
                    ],
                    la.clone(),
                    tast::Fail::new(self.ghc_loc(*bsp), ""),
                );
                let lam = tast::Expr::Lam(v, x.clone(), Box::new(m));
                let cm = self.sugar("Prelude.concatMap", *bsp);
                let f = self.app(*bsp, cm, lam, &Ty::fun(x.clone(), la.clone()));
                let (r, rt) = self.app(*bsp, f, tl, &Ty::list(x));
                self.unify(sp, &la, &rt);
                r
            }
        }
    }

    /// `e :: t`: a signature with type variables makes a local polymorphic
    /// binding.
    fn typed(&mut self, x: &ast::Expr, t: &ast::Type, sp: Span) -> (tast::Expr, Ty) {
        let s = self.sig_scheme(t);
        if s.vars.is_empty() && s.preds.is_empty() {
            let te = self.expr(x, &s.ty);
            return (te, s.ty);
        }
        if !s.preds.is_empty() {
            // `(e :: forall a. Show a => a -> String)` (FEAT-0155): checked
            // as a local binding with that signature.
            let name = self.fresh_name("$t");
            let (dicts, gstart) = self.give(&s.preds);
            let wstart = self.wanted.len();
            self.level += 1;
            let te = self.expr(x, &s.ty);
            self.level -= 1;
            self.settle_untouched(Some(self.level));
            let new = self.wanted.split_off(wstart);
            self.solve_implication(new, &s.vars, gstart);
            self.givens.truncate(gstart);
            let (rhs, full) = wrap_dicts(&dicts, te, s.ty.clone());
            let tvs = s
                .vars
                .iter()
                .map(|v| (v.clone(), kind_of(v, &full)))
                .collect();
            let (e, ty) = self.global_ref(&name, &s, sp);
            let e = tast::Expr::Let(
                vec![BindGroup::NonRec(tast::Bind {
                    name,
                    tvs,
                    ty: full,
                    rhs,
                    span: sp,
                    strict: false,
                })],
                Box::new(e),
            );
            return (e, ty);
        }
        let name = self.fresh_name("$t");
        let te = self.expr(x, &s.ty);
        let tvs = s
            .vars
            .iter()
            .map(|v| (v.clone(), kind_of(v, &s.ty)))
            .collect();
        let (ty, inst) = self.instantiate(&s);
        let e = tast::Expr::Let(
            vec![BindGroup::NonRec(tast::Bind {
                name: name.clone(),
                tvs,
                ty: s.ty.clone(),
                rhs: te,
                span: sp,
                strict: false,
            })],
            Box::new(tast::Expr::Global(name, inst)),
        );
        (e, ty)
    }

    fn record_con(
        &mut self,
        c: &ast::QName,
        fs: &[(ast::QName, Option<ast::Expr>)],
        sp: Span,
    ) -> (tast::Expr, Ty) {
        let name = c.text();
        let Some(ci) = self.cons.get(&name).cloned() else {
            self.error(err(
                "E0201",
                c.span,
                format!("constructor `{}` is not defined", short(&name)),
            ));
            let t = self.fresh();
            return (tast::Expr::Error(name, t.clone()), t);
        };
        let (mut f, mut ft) = self.con_expr(&name, c.span);
        let mut given: Vec<Option<&ast::Expr>> = vec![None; ci.fields.len()];
        for (fname, v) in fs {
            let fq = fname.text();
            match ci
                .field_names
                .iter()
                .position(|n| n.as_deref() == Some(&fq))
            {
                Some(i) => given[i] = v.as_ref(),
                None => self.error(err(
                    "E0201",
                    fname.span,
                    format!(
                        "constructor `{}` does not have field `{}`",
                        short(&name),
                        short(&fq)
                    ),
                )),
            }
        }
        let named = |i: usize| ci.field_names[i].as_deref().map(short).unwrap_or("?");
        let missing: Vec<usize> = (0..ci.fields.len())
            .filter(|&i| given[i].is_none() && ci.field_names[i].is_some())
            .collect();
        let strict: Vec<&str> = missing
            .iter()
            .filter(|&&i| ci.strict[i])
            .map(|&i| named(i))
            .collect();
        if !strict.is_empty() {
            self.error(
                err(
                    "E0616",
                    sp,
                    format!(
                        "constructor `{}` does not have the required strict field(s): {}",
                        short(&name),
                        strict.join(", ")
                    ),
                )
                .with_note("a strict field must be given when the record is constructed"),
            );
        } else if !missing.is_empty() {
            let names: Vec<String> = missing.iter().map(|&i| format!("`{}`", named(i))).collect();
            self.out.warnings.push(
                Diagnostic::warning(format!(
                    "fields of `{}` not initialised: {}",
                    short(&name),
                    names.join(", ")
                ))
                .with_code("W0617")
                .with_label(sp, "")
                .with_note("using a missing field is a runtime error"),
            );
        }
        for (i, g) in given.into_iter().enumerate() {
            // The field's type from the constructor's: a polymorphic field
            // (RankNTypes) is checked against its type (FEAT-0155).
            let a = match self.shallow(&ft) {
                Ty::Fun(a, _) => *a,
                _ => self.fresh(),
            };
            let ta = match g {
                Some(x) => self.expr(x, &a),
                None => tast::Expr::Error(
                    self.located(
                        sp,
                        &format!("Missing field in record construction {}\n", named(i)),
                    ),
                    a.clone(),
                ),
            };
            (f, ft) = self.app(sp, (f, ft), ta, &a);
        }
        (f, ft)
    }

    fn record_upd(
        &mut self,
        x: &ast::Expr,
        fs: &[(ast::QName, ast::Expr)],
        sp: Span,
    ) -> (tast::Expr, Ty) {
        let names: Vec<String> = fs.iter().map(|(f, _)| f.text()).collect();
        let Some(first) = names.first().and_then(|n| self.fields.get(n)).cloned() else {
            self.error(err("E0201", sp, "record update with an unknown field"));
            let t = self.fresh();
            return (tast::Expr::Error("upd".into(), t.clone()), t);
        };
        let data = self.cons[&first[0].0].data.clone();
        let di = self.datas[&data].clone();
        if di.cons.iter().any(|c| !self.cons[c].vanilla()) {
            return self.special_record_upd(x, fs, sp, &data, &names);
        }
        let inst: Vec<Ty> = di.params.iter().map(|_| self.fresh()).collect();
        let sub: Vec<(String, Ty)> = di
            .params
            .iter()
            .cloned()
            .zip(inst.iter().cloned())
            .collect();
        let rt = Ty::con(&data, inst.clone());
        let tx = self.expr(x, &rt);
        let mut vals = Vec::new();
        for (f, v) in fs {
            let fq = f.text();
            let Some((c0, i0)) = self.fields.get(&fq).and_then(|v| v.first()).cloned() else {
                self.error(err(
                    "E0201",
                    f.span,
                    format!("`{}` is not a record field", short(&fq)),
                ));
                continue;
            };
            if self.cons[&c0].data != data {
                self.error(err(
                    "E0601",
                    f.span,
                    format!(
                        "field `{}` does not belong to type `{}`",
                        short(&fq),
                        short(&data)
                    ),
                ));
                continue;
            }
            let ft = self.cons[&c0].fields[i0].subst(&sub);
            vals.push((fq, self.expr(v, &ft)));
        }
        let mut clauses = Vec::new();
        let mut all = true;
        for c in &di.cons {
            let ci = self.cons[c].clone();
            if !names
                .iter()
                .all(|n| ci.field_names.iter().any(|f| f.as_deref() == Some(n)))
            {
                all = false;
                continue;
            }
            let vars: Vec<(String, Ty)> = ci
                .fields
                .iter()
                .map(|t| (self.fresh_name("$u"), t.subst(&sub)))
                .collect();
            let pats = vars
                .iter()
                .map(|(v, t)| tast::Pat::Var(v.clone(), t.clone()))
                .collect();
            let mut e = tast::Expr::Con(c.clone(), inst.clone());
            for (k, (v, t)) in vars.iter().enumerate() {
                let field = ci.field_names[k].clone();
                let val = vals
                    .iter()
                    .find(|(n, _)| Some(n) == field.as_ref())
                    .map(|x| x.1.clone())
                    .unwrap_or_else(|| tast::Expr::Local(v.clone(), t.clone()));
                e = tast::Expr::App(Box::new(e), Box::new(val));
            }
            clauses.push(Clause {
                pats: vec![tast::Pat::Con(c.clone(), inst.clone(), pats)],
                rhs: Rhs {
                    wheres: Vec::new(),
                    body: vec![(Vec::new(), e)],
                },
                span: sp,
            });
        }
        if clauses.is_empty() && vals.len() == fs.len() {
            let shown: Vec<String> = names.iter().map(|n| format!("`{}`", short(n))).collect();
            self.error(
                err(
                    "E0601",
                    sp,
                    format!("no constructor has all these fields: {}", shown.join(", ")),
                )
                .with_note("the fields of one record update must belong to one constructor"),
            );
        }
        if !all {
            clauses.push(Clause {
                pats: vec![tast::Pat::Wild(rt.clone())],
                rhs: Rhs {
                    wheres: Vec::new(),
                    body: vec![(
                        Vec::new(),
                        tast::Expr::Error(
                            self.located(sp, "Non-exhaustive patterns in record update\n"),
                            rt.clone(),
                        ),
                    )],
                },
                span: Span::DUMMY,
            });
        }
        let v = self.fresh_name("$c");
        let m = tast::Expr::Match(
            vec![(v.clone(), rt.clone())],
            clauses,
            rt.clone(),
            tast::Fail::default(),
        );
        (self.let_mono(&v, rt.clone(), tx, m), rt)
    }

    /// A record update of a type with GADT or existential constructors
    /// (FEAT-0146): the record has the type the constructors with the
    /// fields build (as their selectors take), the dictionaries the value
    /// stores are kept, and a field whose type mentions an existential
    /// variable (also one in the constructor's result type) cannot be
    /// updated (E0621, as GHC).
    fn special_record_upd(
        &mut self,
        x: &ast::Expr,
        fs: &[(ast::QName, ast::Expr)],
        sp: Span,
        data: &str,
        names: &[String],
    ) -> (tast::Expr, Ty) {
        let di = self.datas[data].clone();
        let params = di.params.clone();
        let with: Vec<String> = di
            .cons
            .iter()
            .filter(|c| {
                names.iter().all(|n| {
                    self.cons[*c]
                        .field_names
                        .iter()
                        .any(|f| f.as_deref() == Some(n))
                })
            })
            .cloned()
            .collect();
        let Some(c0) = with.first().cloned() else {
            for (f, v) in fs {
                if !self.fields.contains_key(&f.text()) {
                    self.error(err(
                        "E0201",
                        f.span,
                        format!("`{}` is not a record field", short(&f.text())),
                    ));
                }
                let t = self.fresh_err();
                self.expr(v, &t);
            }
            let shown: Vec<String> = names.iter().map(|n| format!("`{}`", short(n))).collect();
            self.error(
                err(
                    "E0601",
                    sp,
                    format!("no constructor has all these fields: {}", shown.join(", ")),
                )
                .with_note("the fields of one record update must belong to one constructor"),
            );
            let t = self.fresh();
            let tx = self.expr(x, &t);
            return (tx, t);
        };
        let ci0 = self.cons[&c0].clone();
        // The record's type: the type the constructors build, its
        // parameters and existential variables instantiated.
        let r0 = ci0.result_ty(&params);
        let mut rv = Vec::new();
        r0.vars(&mut rv);
        let sub0: Vec<(String, Ty)> = rv.iter().map(|v| (v.clone(), self.fresh())).collect();
        let rt = r0.subst(&sub0);
        let tx = self.expr(x, &rt);
        let mut vals: Vec<(String, tast::Expr)> = Vec::new();
        for (f, v) in fs {
            let fq = f.text();
            let i = ci0
                .field_names
                .iter()
                .position(|n| n.as_deref() == Some(&fq))
                .expect("a field of every constructor in `with`");
            // As GHC ("insufficiently polymorphic field"): the field's type
            // mentions only the data type's parameters, so a variable that
            // the constructor's result type fixes stops an update too.
            let mut fv = Vec::new();
            ci0.fields[i].vars(&mut fv);
            if let Some(ev) = fv.into_iter().find(|v| ci0.ex_vars.contains(v)) {
                let shown = achc_rename::display_name(&ev);
                let note = if rv.contains(&ev) {
                    format!(
                        "the type `{}` builds fixes `{shown}`, which is not a parameter of \
                         `{}`: an update keeps the constructor's type equalities",
                        short(&c0),
                        short(data)
                    )
                } else {
                    "an update keeps the existential types of the value".to_string()
                };
                self.error(
                    err(
                        "E0621",
                        f.span,
                        format!(
                            "the record field `{}` cannot be updated: its type mentions the \
                             existential type variable `{shown}` of the constructor `{}`",
                            short(&fq),
                            short(&c0)
                        ),
                    )
                    .with_note(note),
                );
                let t = self.fresh_err();
                self.expr(v, &t);
                continue;
            }
            let ft = ci0.fields[i].subst(&sub0);
            vals.push((fq, self.expr(v, &ft)));
        }
        let (_, args) = rt.spine();
        let column: Vec<Ty> = args.into_iter().cloned().collect();
        let psub: Vec<(String, Ty)> = params.iter().cloned().zip(column.iter().cloned()).collect();
        let mut clauses = Vec::new();
        for c in &with {
            let ci = self.cons[c].clone();
            // The column's parameters, then the existential variables by
            // their own names (`Any` in Core).
            let mut inst = column.clone();
            inst.extend(ci.ex_vars.iter().map(|v| Ty::Var(v.clone())));
            let dicts: Vec<(String, Ty)> = ci
                .ctx
                .iter()
                .map(|p| (self.fresh_name("$ud"), p.subst(&psub).dict_ty()))
                .collect();
            let own: Vec<(String, Ty)> = ci
                .fields
                .iter()
                .map(|t| (self.fresh_name("$u"), t.subst(&psub)))
                .collect();
            let mut pats: Vec<tast::Pat> = Vec::new();
            let mut e = tast::Expr::Con(c.clone(), inst.clone());
            for (v, t) in &dicts {
                pats.push(tast::Pat::Var(v.clone(), t.clone()));
                e = tast::Expr::App(
                    Box::new(e),
                    Box::new(tast::Expr::Local(v.clone(), t.clone())),
                );
            }
            for (k, (v, t)) in own.iter().enumerate() {
                pats.push(tast::Pat::Var(v.clone(), t.clone()));
                let field = ci.field_names[k].clone();
                let val = match vals.iter().find(|(n, _)| Some(n) == field.as_ref()) {
                    // A field over existential variables that the result
                    // type determines (`arg1` of `Pair`): `Any` in Core.
                    Some((_, te)) => {
                        let mut fv = Vec::new();
                        ci.fields[k].vars(&mut fv);
                        if fv.iter().any(|w| ci.ex_vars.contains(w)) {
                            tast::Expr::Coerce(Box::new(te.clone()), t.clone())
                        } else {
                            te.clone()
                        }
                    }
                    None => tast::Expr::Local(v.clone(), t.clone()),
                };
                e = tast::Expr::App(Box::new(e), Box::new(val));
            }
            clauses.push(Clause {
                pats: vec![tast::Pat::Con(c.clone(), inst, pats)],
                rhs: Rhs {
                    wheres: Vec::new(),
                    body: vec![(Vec::new(), e)],
                },
                span: sp,
            });
        }
        let partial = di
            .cons
            .iter()
            .any(|c| !with.contains(c) && may_match(&self.cons[c].result_ty(&params), &rt));
        if partial {
            clauses.push(Clause {
                pats: vec![tast::Pat::Wild(rt.clone())],
                rhs: Rhs {
                    wheres: Vec::new(),
                    body: vec![(
                        Vec::new(),
                        tast::Expr::Error(
                            self.located(sp, "Non-exhaustive patterns in record update\n"),
                            rt.clone(),
                        ),
                    )],
                },
                span: Span::DUMMY,
            });
        }
        let v = self.fresh_name("$c");
        let m = tast::Expr::Match(
            vec![(v.clone(), rt.clone())],
            clauses,
            rt.clone(),
            tast::Fail::default(),
        );
        (self.let_mono(&v, rt.clone(), tx, m), rt)
    }

    // ---- patterns ----

    /// The pattern of an overloaded literal: `(== lit)` with an `Eq`
    /// dictionary (Haskell 2010 §3.17.2), or a plain literal pattern once
    /// the type is known to be `Int` / `Double`.
    fn overlit_pat(&mut self, l: tast::Lit, h: u32, t: &Ty, sp: Span) -> tast::Pat {
        let eq = self.want(Pred::new(&self.wired("Prelude.Eq"), t.clone()), sp);
        let x = format!("lit${}", self.holes);
        let test = tast::Expr::Lam(
            x.clone(),
            t.clone(),
            Box::new(app_all(
                tast::Expr::Global(self.wired("Prelude.=="), vec![t.clone()]),
                vec![
                    tast::Expr::Hole(eq),
                    tast::Expr::Local(x, t.clone()),
                    tast::Expr::OverLit(l.clone(), t.clone(), h),
                ],
            )),
        );
        tast::Pat::OverLit(l, Box::new(test), t.clone())
    }

    pub fn pat(&mut self, p: &ast::Pat, t: &Ty) -> tast::Pat {
        // In the patterns of a clause with GADT equalities (FEAT-0140), a
        // pattern that inspects a column whose type is known only through
        // the clause's earlier equalities is checked at the refined type
        // and matches the column after a cast (`g (BoolE _) True` with
        // `g :: Expr a -> a -> Int`). Without equalities, nothing changes.
        if self.pat_place == PatPlace::Branch
            && self.refine.len() > self.scope_base
            && let Some(rt) = self.refined_column(p, t)
        {
            // Only the equalities given so far apply to the pattern.
            let k = self.refine.len() - self.scope_base;
            let tp = self.pat_at(p, &rt);
            return tast::Pat::Coerce(rt, Box::new(tp), k);
        }
        // A pattern that inspects a value of a polymorphic type (RankNTypes,
        // FEAT-0155) matches the value instantiated: `FA (L x)` with
        // `newtype FA c = FA (forall x. c x)`. A variable keeps the
        // polymorphic value.
        if matches!(
            p.kind,
            PatKind::Con(..)
                | PatKind::Tuple(_)
                | PatKind::List(_)
                | PatKind::Record(..)
                | PatKind::Lit(_)
                | PatKind::NegLit(_)
        ) && let t @ Ty::Forall(..) = self.shallow(t)
        {
            let pv = self.fresh_name("$p");
            let col = tast::Expr::Local(pv.clone(), t.clone());
            let (e, it) = self.instantiate_poly(col, t.clone(), p.span);
            let f = tast::Expr::Lam(pv, t.clone(), Box::new(e));
            let q = self.pat(p, &it);
            return tast::Pat::View(Box::new(f), t, it, Box::new(q));
        }
        self.pat_at(p, t)
    }

    /// The type a pattern `p` of the column type `t` is checked at when the
    /// equalities of the clause's earlier patterns change `t` where `p`
    /// inspects it: a literal at a refined type, or a constructor pattern
    /// on a refined type variable. `None` otherwise.
    fn refined_column(&self, p: &ast::Pat, t: &Ty) -> Option<Ty> {
        let lit = matches!(p.kind, PatKind::Lit(_) | PatKind::NegLit(_));
        let con = matches!(
            p.kind,
            PatKind::Con(..) | PatKind::Tuple(_) | PatKind::List(_) | PatKind::Record(..)
        );
        if !lit && !con {
            return None;
        }
        let outer = self.refine_norm_upto(t, self.scope_base);
        let full = self.refine_norm(t);
        if outer == full || (con && matches!(outer.spine().0, Ty::Con(_))) {
            return None;
        }
        Some(full)
    }

    fn pat_at(&mut self, p: &ast::Pat, t: &Ty) -> tast::Pat {
        let sp = p.span;
        if self.has_ltype {
            self.pat_tys.insert(sp, t.clone());
        }
        match &p.kind {
            PatKind::Var(v) => {
                self.locals
                    .insert(v.name.clone(), LocalKind::Mono(t.clone()));
                tast::Pat::Var(v.name.clone(), t.clone())
            }
            PatKind::Wild | PatKind::Error => tast::Pat::Wild(t.clone()),
            PatKind::Lit(l) => {
                let (e, lt) = self.lit(l, sp);
                self.unify(sp, t, &lt);
                match e {
                    tast::Expr::Lit(l) => tast::Pat::Lit(l, t.clone()),
                    tast::Expr::OverLit(l, _, h) => self.overlit_pat(l, h, t, sp),
                    _ => tast::Pat::Wild(t.clone()),
                }
            }
            PatKind::NegLit(l) => {
                let (e, lt) = self.lit(l, sp);
                self.unify(sp, t, &lt);
                match e {
                    tast::Expr::OverLit(tast::Lit::Int(n), _, h) => {
                        self.overlit_pat(tast::Lit::Int(-n), h, t, sp)
                    }
                    tast::Expr::OverLit(tast::Lit::Double(x), _, h) => {
                        self.overlit_pat(tast::Lit::Double(-x), h, t, sp)
                    }
                    tast::Expr::Lit(tast::Lit::Int(n)) => {
                        tast::Pat::Lit(tast::Lit::Int(-n), t.clone())
                    }
                    tast::Expr::Lit(tast::Lit::Double(x)) => {
                        tast::Pat::Lit(tast::Lit::Double(-x), t.clone())
                    }
                    _ => tast::Pat::Wild(t.clone()),
                }
            }
            PatKind::Con(c, ps) => {
                let name = c.text();
                self.con_pat(&name, ps.iter().collect(), t, sp, c.span)
            }
            PatKind::Tuple(ps) => {
                let tc = self.ensure_tuple(ps.len());
                self.con_pat(&tc, ps.iter().collect(), t, sp, sp)
            }
            PatKind::List(ps) => {
                let a = self.fresh();
                self.unify(sp, t, &Ty::list(a.clone()));
                let mut acc = tast::Pat::Con(list_tc(), vec![a.clone()], Vec::new());
                let items: Vec<tast::Pat> = ps.iter().map(|q| self.pat(q, &a)).collect();
                for q in items.into_iter().rev() {
                    acc = tast::Pat::Con(prim(":"), vec![a.clone()], vec![q, acc]);
                }
                acc
            }
            PatKind::As(v, q) => {
                self.locals
                    .insert(v.name.clone(), LocalKind::Mono(t.clone()));
                let tq = self.pat(q, t);
                tast::Pat::As(v.name.clone(), t.clone(), Box::new(tq))
            }
            PatKind::Lazy(q) => {
                let place = std::mem::replace(&mut self.pat_place, PatPlace::Lazy);
                let tq = self.pat(q, t);
                self.pat_place = place;
                tast::Pat::Lazy(Box::new(tq), self.pat_text(strip_bangs(q)))
            }
            PatKind::Bang(q) => tast::Pat::Bang(Box::new(self.pat(q, t))),
            PatKind::Record(c, fs) => {
                let name = c.text();
                let Some(ci) = self.cons.get(&name).cloned() else {
                    self.error(err(
                        "E0201",
                        c.span,
                        format!("constructor `{}` is not defined", short(&name)),
                    ));
                    return tast::Pat::Wild(t.clone());
                };
                let wild = ast::Pat {
                    kind: PatKind::Wild,
                    span: sp,
                };
                let mut args: Vec<&ast::Pat> = vec![&wild; ci.fields.len()];
                for (f, q) in fs {
                    let fq = f.text();
                    match ci
                        .field_names
                        .iter()
                        .position(|n| n.as_deref() == Some(&fq))
                    {
                        Some(i) => {
                            if let Some(q) = q {
                                args[i] = q;
                            }
                        }
                        None => self.error(err(
                            "E0201",
                            f.span,
                            format!(
                                "constructor `{}` does not have field `{}`",
                                short(&name),
                                short(&fq)
                            ),
                        )),
                    }
                }
                self.con_pat(&name, args, t, sp, c.span)
            }
            PatKind::Typed(q, ty) => {
                // In the patterns of a clause, a lambda, an alternative or
                // a bind, a pattern signature binds its type variables that
                // are not in scope (ScopedTypeVariables, as GHC): `MkS (y ::
                // b)` names the existential type `b` (FEAT-0140), and
                // `\(x :: t) -> …` the type of `x` (BUG-0053). They stay in
                // scope until the end of the clause. (A pattern binding
                // binds none: its signatures mention variables in scope.)
                if self.pat_place == PatPlace::Branch || self.pat_binds_tyvars {
                    let mut free = Vec::new();
                    ast_free_tyvars(ty, &mut Vec::new(), &mut free);
                    for v in free {
                        if !self.scoped.iter().any(|s| s.0 == v) {
                            let m = self.fresh();
                            self.scoped.push((v, m));
                        }
                    }
                }
                let s = self.sig_scheme(ty);
                let (at, _) = self.instantiate(&s);
                self.unify(sp, t, &at);
                self.pat(q, t)
            }
            PatKind::Paren(q) => self.pat(q, t),
            PatKind::OpSeq(_) => tast::Pat::Wild(t.clone()),
        }
    }

    fn con_pat(
        &mut self,
        name: &str,
        ps: Vec<&ast::Pat>,
        t: &Ty,
        sp: Span,
        csp: Span,
    ) -> tast::Pat {
        if let Some(n) = tuple_arity(name) {
            self.ensure_tuple(n);
        }
        let Some(ci) = self.cons.get(name).cloned() else {
            self.error(err(
                "E0201",
                csp,
                format!("constructor `{}` is not defined", short(name)),
            ));
            return tast::Pat::Wild(t.clone());
        };
        if ci.fields.len() != ps.len() {
            self.error(err(
                "E0601",
                sp,
                format!(
                    "the constructor `{}` should have {} arguments, but has been given {}",
                    short(name),
                    ci.fields.len(),
                    ps.len()
                ),
            ));
            // A GADT constructor: the clause's equalities are unknown, so
            // its right-hand side is not checked (no follow-up errors).
            let gadt = !ci.eqs.is_empty() && self.pat_place == PatPlace::Branch;
            if gadt {
                self.clause_skip_rhs = true;
            }
            for p in ps {
                let a = if gadt { self.fresh_err() } else { self.fresh() };
                self.pat(p, &a);
            }
            return tast::Pat::Wild(t.clone());
        }
        if !ci.vanilla() {
            return self.special_con_pat(name, &ci, ps, t, sp, csp);
        }
        let di = self.datas[&ci.data].clone();
        let inst: Vec<Ty> = di.params.iter().map(|_| self.fresh()).collect();
        let sub: Vec<(String, Ty)> = di
            .params
            .iter()
            .cloned()
            .zip(inst.iter().cloned())
            .collect();
        self.unify(sp, t, &Ty::con(&ci.data, inst.clone()));
        let args = ps
            .iter()
            .zip(&ci.fields)
            .map(|(p, f)| {
                let ft = f.subst(&sub);
                self.pat(p, &ft)
            })
            .collect();
        tast::Pat::Con(name.to_string(), inst, args)
    }

    /// A pattern of a GADT or existential constructor (FEAT-0140,
    /// 14-achc-advanced.md §2.1), in the patterns of a branch scope: each
    /// existential variable becomes a fresh skolem of the branch, and each
    /// dictionary of the context a hidden pattern variable `$edictN` given
    /// to the branch. `inst` is the column's parameters, then the skolems;
    /// the sub-patterns are the dictionaries, then the source fields.
    fn special_con_pat(
        &mut self,
        name: &str,
        ci: &ConInfo,
        ps: Vec<&ast::Pat>,
        t: &Ty,
        sp: Span,
        csp: Span,
    ) -> tast::Pat {
        let refuse = |tc: &mut Self, d: Option<Diagnostic>| {
            if let Some(d) = d {
                tc.error(d);
            }
            for p in &ps {
                let a = tc.fresh_err();
                tc.pat(p, &a);
            }
            tast::Pat::Wild(t.clone())
        };
        if self.pat_place != PatPlace::Branch {
            let k = short(name);
            let d = match self.pat_place {
                PatPlace::Lazy => err(
                    "E0622",
                    csp,
                    format!("the existential or GADT constructor `{k}` cannot be matched lazily"),
                )
                .with_note("its types and dictionaries are only known once the value is matched"),
                PatPlace::Binding => err(
                    "E0622",
                    csp,
                    format!(
                        "the existential or GADT constructor `{k}` cannot be matched in a \
                         pattern binding"
                    ),
                )
                .with_help("match it with `case` or in a function clause"),
                PatPlace::Branch | PatPlace::Other => err(
                    "E0622",
                    csp,
                    format!("the existential or GADT constructor `{k}` cannot be matched here"),
                ),
            };
            return refuse(self, Some(d));
        }
        let di = self.datas[&ci.data].clone();
        let mut inst: Vec<Ty> = if ci.eqs.is_empty() {
            let inst: Vec<Ty> = di.params.iter().map(|_| self.fresh()).collect();
            self.unify(sp, t, &Ty::con(&ci.data, inst.clone()));
            inst
        } else {
            // The equalities refine the scrutinee's type, which must be
            // known where they apply (no equality is inferred).
            let n = di.params.len();
            let headed = |ty: &Ty| {
                let (h, args) = ty.spine();
                matches!(h, Ty::Con(c) if *c == ci.data) && args.len() == n
            };
            let mut zt = self.zonk(t);
            if !headed(&zt) && !self.refine.is_empty() {
                zt = self.refine_norm(&zt);
            }
            if !headed(&zt) && !matches!(zt.spine().0, Ty::Meta(_)) {
                // Another type: the usual mismatch.
                let fresh: Vec<Ty> = di.params.iter().map(|_| self.fresh()).collect();
                if self.unify(sp, t, &Ty::con(&ci.data, fresh)) {
                    self.error(err(
                        "E0620",
                        csp,
                        format!(
                            "the GADT constructor `{}` needs a known type for the scrutinee",
                            short(name)
                        ),
                    ));
                }
                return refuse(self, None);
            }
            let args: Vec<Ty> = if headed(&zt) {
                zt.spine().1.into_iter().cloned().collect()
            } else {
                Vec::new()
            };
            let known = !args.is_empty()
                && ci.eqs.iter().all(|(i, s)| {
                    let mut vs = Vec::new();
                    s.vars(&mut vs);
                    !crate::classes::has_meta(&args[*i])
                        && di
                            .params
                            .iter()
                            .zip(&args)
                            .all(|(p, a)| !vs.contains(p) || !crate::classes::has_meta(a))
                });
            if !known {
                let tparams = Ty::con(
                    &ci.data,
                    di.params.iter().map(|p| Ty::Var(p.clone())).collect(),
                );
                let d = err(
                    "E0620",
                    csp,
                    format!(
                        "the GADT constructor `{}` needs a known type for the scrutinee",
                        short(name)
                    ),
                )
                .with_note(format!(
                    "matching `{}` refines the type of the scrutinee, so its type `{}` must be \
                     known before the match",
                    short(name),
                    show(&tparams)
                ))
                .with_help(format!(
                    "add a type signature that gives the scrutinee a type `{}`",
                    show(&tparams)
                ));
                return refuse(self, Some(d));
            }
            args
        };
        let mut sub: Vec<(String, Ty)> = di
            .params
            .iter()
            .cloned()
            .zip(inst.iter().cloned())
            .collect();
        for v in &ci.ex_vars {
            let base = achc_rename::display_name(v);
            let n = self.fresh_name(&format!("{base}#"));
            self.skolems
                .insert(n.clone(), (self.level, Some(ScopeKind::Existential)));
            self.skolem_origin.insert(n.clone(), (name.to_string(), sp));
            self.branch_skolems.push(n.clone());
            self.out.any_vars.insert(n.clone());
            sub.push((v.clone(), Ty::Var(n.clone())));
            inst.push(Ty::Var(n));
        }
        let mut args = Vec::new();
        for p in &ci.ctx {
            let p = p.subst(&sub);
            let d = self.fresh_name("$edict");
            let dt = p.dict_ty();
            self.packed_given_at.insert(d.clone(), self.holes);
            self.givens
                .push((p, tast::Expr::Local(d.clone(), dt.clone())));
            args.push(tast::Pat::Var(d, dt));
        }
        // The local equalities become given (W0623 when they contradict
        // the scrutinee's type). After a contradiction the other
        // equalities are still given (as in GHC): the right-hand side is
        // checked under them.
        let given_from = self.refine.len();
        for (i, s) in &ci.eqs {
            let s = s.subst(&sub);
            if !self.given_eq(&inst[*i], &s, name, sp) && !self.clause_inaccessible {
                self.clause_inaccessible = true;
                // The types as they were before this pattern.
                let n = di.params.len();
                let col = Ty::con(&ci.data, inst[..n].to_vec());
                let col = self.refine_norm_upto(&col, given_from);
                let mut built = inst[..n].to_vec();
                for (j, s) in &ci.eqs {
                    built[*j] = s.subst(&sub);
                }
                let built = self.refine_norm_upto(&Ty::con(&ci.data, built), given_from);
                self.out.warnings.push(
                    Diagnostic::warning(format!(
                        "this alternative can never match: `{}` is not `{}`",
                        show(&col),
                        show(&built)
                    ))
                    .with_code("W0623")
                    .with_label(sp, "")
                    .with_note(format!(
                        "the constructor `{}` only builds values of the type `{}`",
                        short(name),
                        show(&built)
                    ))
                    .with_note(
                        "the alternative is inaccessible code: its right-hand side never runs",
                    ),
                );
            }
        }
        for (p, f) in ps.iter().zip(&ci.fields) {
            let ft = f.subst(&sub);
            args.push(self.pat(p, &ft));
        }
        tast::Pat::Con(name.to_string(), inst, args)
    }

    /// Gives the local equality `a ~ b` of the GADT pattern `sp` of the
    /// constructor `con` to the branch (14-achc-advanced.md §2.1): both
    /// sides normalized, an unrefined rigid variable is refined to the
    /// other side (the clause's own existential skolems first), and
    /// applications are decomposed. `false` when the sides clash: the
    /// alternative is inaccessible.
    ///
    /// A type family is not injective: an equality with an application
    /// of one that does not reduce gives nothing (§2.7). Decomposing
    /// `F c ~ F Int` into `c ~ Int` was unsound (a `Char` taken for an
    /// `Int` when `F Char` and `F Int` are the same type).
    fn given_eq(&mut self, a: &Ty, b: &Ty, con: &str, sp: Span) -> bool {
        let (a, b) = if self.fams.on {
            (self.norm_fams_or_keep(a), self.norm_fams_or_keep(b))
        } else {
            (self.refine_norm(a), self.refine_norm(b))
        };
        if a == b {
            return true;
        }
        match (&a, &b) {
            // Not reached: the scrutinee's type is known at the equalities.
            (Ty::Meta(_), _) | (_, Ty::Meta(_)) => self.unify_raw(&a, &b).is_ok(),
            (Ty::Var(x), Ty::Var(y)) => {
                let (v, t) = if self.branch_skolems.contains(y) && !self.branch_skolems.contains(x)
                {
                    (y, &a)
                } else {
                    (x, &b)
                };
                self.push_refine(v, t, con, sp);
                true
            }
            (Ty::Var(v), t) | (t, Ty::Var(v)) => {
                let mut vs = Vec::new();
                t.vars(&mut vs);
                if vs.contains(v) {
                    // `v ~ F v` may hold.
                    return self.mentions_fam(t);
                }
                self.push_refine(v, t, con, sp);
                true
            }
            _ if self.fam_app(&a).is_some() || self.fam_app(&b).is_some() => {
                // A data family is injective.
                if let (Some((f, xs)), Some((g, ys))) = (self.fam_app(&a), self.fam_app(&b))
                    && f == g
                    && self.is_data_fam(&f)
                {
                    let mut ok = true;
                    for (x, y) in xs.iter().zip(&ys) {
                        ok &= self.given_eq(x, y, con, sp);
                    }
                    return ok;
                }
                // Naturals (FEAT-0144): `n + 1 ~ k + 1` gives `n ~ k`,
                // `0 ~ n + 1` cannot hold.
                if crate::typelits::is_nat_arith(&a) || crate::typelits::is_nat_arith(&b) {
                    return match crate::typelits::given_nat(&a, &b) {
                        None => false,
                        Some(Some((v, t))) => self.given_eq(&Ty::Var(v), &t, con, sp),
                        Some(None) => true,
                    };
                }
                true
            }
            // Different type constructors clash without decomposing
            // (`Maybe x ~ [y]` gives no `x ~ y`, as in GHC). A family at
            // the head of an application with more arguments (`F a b`)
            // is not a constructor.
            (Ty::App(..), Ty::App(..))
                if matches!(
                    (a.spine().0, b.spine().0),
                    (Ty::Con(c), Ty::Con(d))
                        if c != d && !self.fams.map.contains_key(c) && !self.fams.map.contains_key(d)
                ) =>
            {
                false
            }
            // Both parts are given even when one clashes (`(Int, x) ~
            // (Bool, y)` still gives `x ~ y` to the inaccessible
            // right-hand side, as in GHC).
            (Ty::App(f, x), Ty::App(g, y)) | (Ty::Fun(f, x), Ty::Fun(g, y)) => {
                let (f, x, g, y) = (f.clone(), x.clone(), g.clone(), y.clone());
                let l = self.given_eq(&f, &g, con, sp);
                let r = self.given_eq(&x, &y, con, sp);
                l && r
            }
            // `m a ~ (r -> b)` is `m ~ (->) r` and `a ~ b`.
            (Ty::App(f, x), Ty::Fun(r, y)) | (Ty::Fun(r, y), Ty::App(f, x)) => {
                let arrow = Ty::App(Box::new(Ty::Con(prim("->"))), r.clone());
                let (f, x, y) = (f.clone(), x.clone(), y.clone());
                let l = self.given_eq(&f, &arrow, con, sp);
                let r = self.given_eq(&x, &y, con, sp);
                l && r
            }
            _ => false,
        }
    }

    /// Adds the refinement `v ~ t` (`t` normal); the metas from outside the
    /// branch become untouchable.
    fn push_refine(&mut self, v: &str, t: &Ty, con: &str, sp: Span) {
        let outer = self.level.saturating_sub(1);
        self.untouchable = Some(self.untouchable.map_or(outer, |u| u.max(outer)));
        self.refine.push(Refinement {
            var: v.to_string(),
            ty: t.clone(),
            con: con.to_string(),
            span: sp,
        });
    }

    // ---- final pass ----

    /// Replaces metas by their solutions (unsolved ones default to `()`)
    /// and fills in recursive instantiations. False if an expression was
    /// nested deeper than the stack allows and was left unfinished
    /// (BUG-0070): the caller reports E0003.
    pub fn finish_group(&self, g: &mut BindGroup) -> bool {
        let mut f = Fin {
            on: !self.clause_refine.is_empty() || self.fams.on,
            ..Fin::default()
        };
        self.finish_group_in(g, &mut f);
        !f.too_deep
    }

    /// `t` final under the GADT refinement `sigma` (FEAT-0140).
    fn fin_ty(&self, t: &Ty, sigma: &[(String, Ty)]) -> Ty {
        let mut t = self.final_ty(t);
        for (v, img) in sigma {
            t = t.subst(&[(v.clone(), img.clone())]);
        }
        // Family applications reduced (FEAT-0141).
        if self.fams.on {
            t = self.norm_fams_or_keep(&t);
        }
        t
    }

    /// A reference `name @inst` (`inst` final) to a polymorphic binding
    /// whose type mentions a family application: its type there when it
    /// differs from the binding's type instantiated (the type of the
    /// reference in Core, where the application is `Any`). FEAT-0141,
    /// 14-achc-advanced.md §2.7.
    fn fam_ref_ty(&self, name: &str, inst: &[Ty], f: &Fin) -> Option<Ty> {
        let (d, vs, full) = match f.lets.get(name) {
            Some((d, vs, ty)) => (*d, vs.clone(), ty.clone()),
            None => {
                let s = self.globals.get(name)?;
                let full = s
                    .preds
                    .iter()
                    .rev()
                    .fold(s.ty.clone(), |t, p| Ty::fun(p.dict_ty(), t));
                (0, s.vars.clone(), full)
            }
        };
        if vs.is_empty() || !self.mentions_fam(&self.final_ty(&full)) {
            return None;
        }
        let sub: Vec<(String, Ty)> = vs.into_iter().zip(inst.iter().cloned()).collect();
        let src = self
            .fin_ty(&full, &f.sigma[..d.min(f.sigma.len())])
            .subst(&sub);
        let tgt = self.fin_ty(&full.subst(&sub), &f.sigma);
        (src != tgt).then_some(tgt)
    }

    /// A constructor applied to `nargs` of its fields, at `inst`: when a
    /// remaining field mentions a family application that reduces there,
    /// the type of the partial application (the constructor's wrapper has
    /// the field's type in Core, FEAT-0141).
    fn fam_con_partial(&self, k: &str, inst: &[Ty], nargs: usize) -> Option<Ty> {
        let ci = self.cons.get(k)?;
        if nargs >= ci.fields.len() || !ci.fields[nargs..].iter().any(|t| self.mentions_fam(t)) {
            return None;
        }
        let di = self.datas.get(&ci.data)?;
        let mut sub: Vec<(String, Ty)> = di
            .params
            .iter()
            .cloned()
            .zip(inst.iter().cloned())
            .collect();
        sub.extend(
            ci.ex_vars
                .iter()
                .cloned()
                .zip(inst.iter().skip(di.params.len()).cloned()),
        );
        let res = Ty::con(
            &ci.data,
            inst.iter().take(di.params.len()).cloned().collect(),
        );
        let src = Ty::funs(
            ci.fields[nargs..].iter().map(|t| t.subst(&sub)).collect(),
            res,
        );
        let tgt = self.norm_fams_or_keep(&src);
        (src != tgt).then_some(tgt)
    }

    /// The sub-patterns of a constructor pattern `k @inst` whose field type
    /// mentions a family application that reduces there: matched at the
    /// reduced type (`Pat::Coerce`, FEAT-0141).
    fn fam_con_pats(&self, k: &str, inst: &[Ty], ps: &mut [tast::Pat]) {
        let Some(ci) = self.cons.get(k) else { return };
        if !ci.fields.iter().any(|t| self.mentions_fam(t)) {
            return;
        }
        let Some(di) = self.datas.get(&ci.data) else {
            return;
        };
        let mut sub: Vec<(String, Ty)> = di
            .params
            .iter()
            .cloned()
            .zip(inst.iter().cloned())
            .collect();
        sub.extend(
            ci.ex_vars
                .iter()
                .cloned()
                .zip(inst.iter().skip(di.params.len()).cloned()),
        );
        for (fty, p) in ci.fields.iter().zip(ps.iter_mut()) {
            if !self.mentions_fam(fty) {
                continue;
            }
            let src = fty.subst(&sub);
            let tgt = self.norm_fams_or_keep(&src);
            if src != tgt {
                let q = std::mem::replace(p, tast::Pat::Wild(Ty::Con(unit_tc())));
                *p = tast::Pat::Coerce(tgt, Box::new(q), 0);
            }
        }
    }

    /// Records a binder of the final pass (only in programs with GADT
    /// equalities): the refinement depth it is bound at, and the scheme of
    /// a polymorphic one, referenced as a `Global`.
    fn fin_bind(&self, name: &str, t: &Ty, f: &mut Fin) {
        if !f.on {
            return;
        }
        let d = f.sigma.len();
        f.depth.insert(name.to_string(), d);
        if let Ty::Forall(vs, b) = self.final_ty(t) {
            f.lets.insert(name.to_string(), (d, vs, *b));
        }
    }

    /// A reference `name @inst` (`inst` final) to a polymorphic local
    /// bound under fewer GADT equalities than are in force: its type there
    /// when it differs from its type at the binding (boundary (b) of
    /// 14-achc-advanced.md §2.1).
    fn fin_let_ref(&self, name: &str, inst: &[Ty], f: &Fin) -> Option<Ty> {
        let (d, vs, ty) = f.lets.get(name)?;
        if *d >= f.sigma.len() {
            return None;
        }
        // The quantified variables are instantiated first: they may be the
        // rigid variables the equalities refine inside the binding.
        let sub: Vec<(String, Ty)> = vs.iter().cloned().zip(inst.iter().cloned()).collect();
        let t = ty.subst(&sub);
        let src = self.fin_ty(&t, &f.sigma[..*d]);
        let tgt = self.fin_ty(&t, &f.sigma);
        (src != tgt).then_some(tgt)
    }

    /// A constructor applied to some of its fields (`e` is the
    /// application, finished): cast to its type when a remaining field
    /// reduces ([`Tc::fam_con_partial`]). A saturated application needs
    /// nothing: the desugarer casts the arguments of such fields.
    fn fam_con_app(&self, e: &mut tast::Expr) {
        let mut head = &*e;
        let mut nargs = 0;
        while let tast::Expr::App(a, _) = head {
            head = a;
            nargs += 1;
        }
        let tast::Expr::Con(k, inst) = head else {
            return;
        };
        if let Some(t) = self.fam_con_partial(k, inst, nargs) {
            let x = std::mem::replace(e, tast::Expr::Lit(tast::Lit::Int(0)));
            *e = tast::Expr::Coerce(Box::new(x), t);
        }
    }

    fn finish_expr(&self, e: &mut tast::Expr, f: &mut Fin) {
        if cirka_diagnostics::stack::exhausted() {
            f.too_deep = true;
            return;
        }
        match e {
            tast::Expr::Local(x, t) => {
                // A local bound under fewer GADT equalities than are in
                // force is cast to its type here (boundaries (b) and (c)).
                let d = f.depth.get(x.as_str()).copied().unwrap_or(0);
                let tgt = self.fin_ty(t, &f.sigma);
                if d < f.sigma.len() {
                    let src = self.fin_ty(t, &f.sigma[..d]);
                    if src != tgt {
                        let x = tast::Expr::Local(x.clone(), src);
                        *e = tast::Expr::Coerce(Box::new(x), tgt);
                        return;
                    }
                }
                *t = tgt;
            }
            tast::Expr::Error(_, t) => *t = self.fin_ty(t, &f.sigma),
            tast::Expr::Hole(h) => {
                let mut d = match self.dict_sol.get(h) {
                    Some(d) => d.clone(),
                    None => {
                        tast::Expr::Error("unsolved class constraint".into(), Ty::Con(unit_tc()))
                    }
                };
                self.finish_expr(&mut d, f);
                *e = d;
            }
            tast::Expr::OverLit(l, t, h) => {
                let t = self.fin_ty(t, &f.sigma);
                let int = Ty::Con(prim("Int"));
                let dbl = Ty::Con(prim("Double"));
                let lit = |l: tast::Lit| tast::Expr::Lit(l);
                *e = match (&*l, &t) {
                    (tast::Lit::Int(n), t) if *t == int => lit(tast::Lit::Int(*n)),
                    (tast::Lit::BigInt(n), t) if *t == int => lit(tast::Lit::Int(*n as i64)),
                    (tast::Lit::Int(n), t) if *t == dbl => lit(tast::Lit::Double(*n as f64)),
                    (tast::Lit::BigInt(n), t) if *t == dbl => lit(tast::Lit::Double(*n as f64)),
                    (tast::Lit::Double(x), t) if *t == dbl => lit(tast::Lit::Double(*x)),
                    (tast::Lit::Int(_) | tast::Lit::BigInt(_), _) => {
                        let n = match &*l {
                            tast::Lit::Int(n) => i128::from(*n),
                            tast::Lit::BigInt(n) => *n as i128,
                            _ => unreachable!(),
                        };
                        let mut d = tast::Expr::Hole(*h);
                        self.finish_expr(&mut d, f);
                        let fi =
                            tast::Expr::Global(self.wired("Prelude.fromInteger"), vec![t.clone()]);
                        let arg = self.integer_lit(n);
                        tast::Expr::App(
                            Box::new(tast::Expr::App(Box::new(fi), Box::new(d))),
                            Box::new(arg),
                        )
                    }
                    (tast::Lit::Double(x), _) => {
                        let mut d = tast::Expr::Hole(*h);
                        self.finish_expr(&mut d, f);
                        let (n, q) = rational_digits(*x);
                        let it = self.integer_ty();
                        let (n, q) = (self.integer_lit_str(&n), self.integer_lit_str(&q));
                        let ratio = tast::Expr::App(
                            Box::new(tast::Expr::App(
                                Box::new(tast::Expr::Con(self.wired("Prelude.:%"), vec![it])),
                                Box::new(n),
                            )),
                            Box::new(q),
                        );
                        let fr =
                            tast::Expr::Global(self.wired("Prelude.fromRational"), vec![t.clone()]);
                        tast::Expr::App(
                            Box::new(tast::Expr::App(Box::new(fr), Box::new(d))),
                            Box::new(ratio),
                        )
                    }
                    (l, _) => lit(l.clone()),
                };
            }
            tast::Expr::Global(n, inst) => {
                if inst.len() == 1 && inst[0] == Ty::Con(REC.into()) {
                    *inst = self
                        .rec_tvs
                        .get(n.as_str())
                        .map(|vs| vs.iter().map(|v| Ty::Var(v.clone())).collect())
                        .unwrap_or_default();
                    let n = n.clone();
                    let mut x = e.clone();
                    if let tast::Expr::Global(n, inst) = &x
                        && let Some(t) = self.fin_let_ref(n, inst, f)
                    {
                        x = tast::Expr::Coerce(Box::new(x), t);
                    }
                    if let Some(ds) = self.rec_dicts.get(n.as_str())
                        && !ds.is_empty()
                    {
                        for (d, t) in ds {
                            let mut a = tast::Expr::Local(d.clone(), t.clone());
                            if !f.sigma.is_empty() {
                                self.finish_expr(&mut a, f);
                            }
                            x = tast::Expr::App(Box::new(x), Box::new(a));
                        }
                    }
                    *e = x;
                } else {
                    for t in inst.iter_mut() {
                        *t = self.fin_ty(t, &f.sigma);
                    }
                    let t = if self.fams.on {
                        self.fam_ref_ty(n, inst, f)
                            .or_else(|| self.fin_let_ref(n, inst, f))
                    } else {
                        self.fin_let_ref(n, inst, f)
                    };
                    if let Some(t) = t {
                        *e = tast::Expr::Coerce(Box::new(e.clone()), t);
                    }
                }
            }
            tast::Expr::Con(_, inst) => {
                for t in inst.iter_mut() {
                    *t = self.fin_ty(t, &f.sigma);
                }
                if self.fams.on {
                    self.fam_con_app(e);
                }
            }
            tast::Expr::Lit(_) => {}
            tast::Expr::App(a, b) => {
                self.finish_expr(a, f);
                self.finish_expr(b, f);
                if self.fams.on {
                    self.fam_con_app(e);
                }
            }
            tast::Expr::Coerce(x, t) | tast::Expr::Mark(_, x, t) => {
                *t = self.fin_ty(t, &f.sigma);
                self.finish_expr(x, f);
            }
            tast::Expr::Lam(x, t, b) => {
                self.fin_bind(x, t, f);
                *t = self.fin_ty(t, &f.sigma);
                self.finish_expr(b, f);
            }
            tast::Expr::Let(gs, b) => {
                for g in gs.iter_mut() {
                    self.finish_group_in(g, f);
                }
                self.finish_expr(b, f);
            }
            tast::Expr::Match(vs, cls, t, _) => {
                for (_, vt) in vs.iter_mut() {
                    *vt = self.fin_ty(vt, &f.sigma);
                }
                let res = self.fin_ty(t, &f.sigma);
                for c in cls.iter_mut() {
                    // A clause with GADT equalities: its patterns are
                    // final under the enclosing equalities, the rest of it
                    // also under its own, and its bodies are cast to the
                    // match's type (boundary (a)).
                    let own: Vec<(String, Ty)> = match self.clause_refine.get(&c.span) {
                        Some(r) if f.on => r
                            .iter()
                            .map(|(v, t)| (v.clone(), self.final_ty(t)))
                            .collect(),
                        _ => Vec::new(),
                    };
                    for p in c.pats.iter_mut() {
                        self.finish_pat(p, f, &own, 0);
                    }
                    if own.is_empty() {
                        self.finish_rhs(&mut c.rhs, f, t);
                        continue;
                    }
                    let n = f.sigma.len();
                    f.sigma.extend(own);
                    self.finish_rhs(&mut c.rhs, f, t);
                    let inner = self.fin_ty(t, &f.sigma);
                    f.sigma.truncate(n);
                    if inner != res {
                        for (_, b) in c.rhs.body.iter_mut() {
                            let x = std::mem::replace(b, tast::Expr::Lit(tast::Lit::Int(0)));
                            *b = tast::Expr::Coerce(Box::new(x), res.clone());
                        }
                    }
                }
                *t = res;
            }
        }
    }

    /// A right-hand side of type `t` (not final). A pattern guard with
    /// GADT equalities (FEAT-0146) puts the guards after it and the body
    /// under them, and the body is cast to the alternative's type.
    fn finish_rhs(&self, r: &mut Rhs, f: &mut Fin, t: &Ty) {
        for g in r.wheres.iter_mut() {
            self.finish_group_in(g, f);
        }
        for (gs, e) in r.body.iter_mut() {
            let n = f.sigma.len();
            for g in gs.iter_mut() {
                match g {
                    Guard::Bool(e) => self.finish_expr(e, f),
                    Guard::Bind(p, e, sp) => {
                        self.finish_expr(e, f);
                        let own: Vec<(String, Ty)> = match self.clause_refine.get(sp) {
                            Some(r) if f.on => r
                                .iter()
                                .map(|(v, t)| (v.clone(), self.final_ty(t)))
                                .collect(),
                            _ => Vec::new(),
                        };
                        self.finish_pat(p, f, &own, 0);
                        f.sigma.extend(own);
                    }
                    Guard::Let(bs) => {
                        for b in bs.iter_mut() {
                            self.finish_group_in(b, f);
                        }
                    }
                }
            }
            self.finish_expr(e, f);
            if f.sigma.len() > n {
                let inner = self.fin_ty(t, &f.sigma);
                f.sigma.truncate(n);
                let res = self.fin_ty(t, &f.sigma);
                if inner != res {
                    let x = std::mem::replace(e, tast::Expr::Lit(tast::Lit::Int(0)));
                    *e = tast::Expr::Coerce(Box::new(x), res);
                }
            }
        }
    }

    fn finish_group_in(&self, g: &mut BindGroup, f: &mut Fin) {
        let bs: &mut [tast::Bind] = match g {
            BindGroup::NonRec(b) => std::slice::from_mut(b),
            BindGroup::Rec(bs) => bs,
        };
        if f.on {
            let d = f.sigma.len();
            for b in bs.iter() {
                f.depth.insert(b.name.clone(), d);
                let vs = b.tvs.iter().map(|x| x.0.clone()).collect();
                f.lets.insert(b.name.clone(), (d, vs, b.ty.clone()));
            }
        }
        for b in bs {
            b.ty = self.fin_ty(&b.ty, &f.sigma);
            self.finish_expr(&mut b.rhs, f);
        }
    }

    /// A pattern, final under the equalities in force (`f.sigma`, which
    /// holds the first `base` of the clause's own equalities `own`); a
    /// `Pat::Coerce` and the pattern inside it also under the clause's own
    /// equalities given before it was checked.
    fn finish_pat(&self, p: &mut tast::Pat, f: &mut Fin, own: &[(String, Ty)], base: usize) {
        match p {
            tast::Pat::Var(x, t) => {
                self.fin_bind(x, t, f);
                *t = self.fin_ty(t, &f.sigma)
            }
            tast::Pat::Wild(t) | tast::Pat::Lit(_, t) => *t = self.fin_ty(t, &f.sigma),
            tast::Pat::Con(k, inst, ps) => {
                for t in inst.iter_mut() {
                    *t = self.fin_ty(t, &f.sigma);
                }
                for q in ps.iter_mut() {
                    self.finish_pat(q, f, own, base);
                }
                if self.fams.on {
                    self.fam_con_pats(k, inst, ps);
                }
            }
            tast::Pat::As(x, t, q) => {
                self.fin_bind(x, t, f);
                *t = self.fin_ty(t, &f.sigma);
                self.finish_pat(q, f, own, base);
            }
            tast::Pat::Lazy(q, _) | tast::Pat::Bang(q) => self.finish_pat(q, f, own, base),
            tast::Pat::View(e, ct, t, q) => {
                self.finish_expr(e, f);
                *ct = self.fin_ty(ct, &f.sigma);
                *t = self.fin_ty(t, &f.sigma);
                self.finish_pat(q, f, own, base);
            }
            tast::Pat::Coerce(t, q, k) => {
                let k = (*k).min(own.len()).max(base);
                let n = f.sigma.len();
                f.sigma.extend(own[base..k].iter().cloned());
                *t = self.fin_ty(t, &f.sigma);
                self.finish_pat(q, f, own, k);
                f.sigma.truncate(n);
            }
            tast::Pat::OverLit(l, test, t) => {
                let ft = self.fin_ty(t, &f.sigma);
                let lit = match (&*l, &ft) {
                    (tast::Lit::Int(n), Ty::Con(c)) if *c == prim("Int") => {
                        Some(tast::Lit::Int(*n))
                    }
                    (tast::Lit::BigInt(n), Ty::Con(c)) if *c == prim("Int") => {
                        Some(tast::Lit::Int(*n as i64))
                    }
                    (tast::Lit::Int(n), Ty::Con(c)) if *c == prim("Double") => {
                        Some(tast::Lit::Double(*n as f64))
                    }
                    (tast::Lit::Double(x), Ty::Con(c)) if *c == prim("Double") => {
                        Some(tast::Lit::Double(*x))
                    }
                    _ => None,
                };
                match lit {
                    Some(l) => *p = tast::Pat::Lit(l, ft),
                    None => {
                        *t = ft;
                        self.finish_expr(test, f);
                    }
                }
            }
        }
    }

    pub fn final_ty(&self, t: &Ty) -> Ty {
        match self.shallow(t) {
            Ty::Meta(_) => Ty::Con(unit_tc()),
            Ty::App(f, a) => Ty::App(Box::new(self.final_ty(&f)), Box::new(self.final_ty(&a))),
            Ty::Fun(a, b) => Ty::Fun(Box::new(self.final_ty(&a)), Box::new(self.final_ty(&b))),
            Ty::Forall(vs, b) => Ty::Forall(vs, Box::new(self.final_ty(&b))),
            t => t,
        }
    }
}

/// `x` as a fraction `n / d` in lowest terms, from its shortest decimal
/// representation (`0.1` is `1/10`, as the literal is written), as decimal
/// strings of any size (`1e300`, `5e-324`); the numerator carries the sign.
pub(crate) fn rational_digits(x: f64) -> (String, String) {
    if !x.is_finite() {
        // Not produced by the lexer; keep something well formed.
        return ("0".into(), "1".into());
    }
    let s = format!("{x:e}");
    let (mant, exp) = s.split_once('e').unwrap_or((&s, "0"));
    let exp: i64 = exp.parse().unwrap_or(0);
    let neg = mant.starts_with('-');
    let mant = mant.trim_start_matches('-');
    let (ip, fp) = mant.split_once('.').unwrap_or((mant, ""));
    let mut n: u64 = format!("{ip}{fp}").parse().unwrap_or(0);
    let scale = exp - fp.len() as i64;
    let sign = if neg && n != 0 { "-" } else { "" };
    if n == 0 {
        return ("0".into(), "1".into());
    }
    if scale >= 0 {
        let mut v = decimal_mul_small(&n.to_string(), 1);
        for _ in 0..scale {
            v.push('0');
        }
        return (format!("{sign}{v}"), "1".into());
    }
    // n / (2^k * 5^k): cancel the factors 2 and 5 of n.
    let (mut twos, mut fives) = (-scale, -scale);
    while twos > 0 && n.is_multiple_of(2) {
        n /= 2;
        twos -= 1;
    }
    while fives > 0 && n.is_multiple_of(5) {
        n /= 5;
        fives -= 1;
    }
    let mut d = String::from("1");
    for _ in 0..twos {
        d = decimal_mul_small(&d, 2);
    }
    for _ in 0..fives {
        d = decimal_mul_small(&d, 5);
    }
    (format!("{sign}{n}"), d)
}

/// A non-negative decimal string times a small factor.
fn decimal_mul_small(s: &str, k: u32) -> String {
    let mut out = Vec::with_capacity(s.len() + 2);
    let mut carry = 0u32;
    for c in s.bytes().rev() {
        let v = u32::from(c - b'0') * k + carry;
        out.push(b'0' + (v % 10) as u8);
        carry = v / 10;
    }
    while carry > 0 {
        out.push(b'0' + (carry % 10) as u8);
        carry /= 10;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// `a`, `b`, ..., `z`, `a1`, ...
fn tv_letter(i: usize) -> String {
    let c = (b'a' + (i % 26) as u8) as char;
    if i < 26 {
        c.to_string()
    } else {
        format!("{c}{}", i / 26)
    }
}

pub(crate) enum UErr {
    Mismatch,
    Rigid(String),
    Occurs,
    /// A rigid variable of a rank-N argument would escape its scope.
    Escape(String),
    /// The meta comes from outside a branch with GADT equalities and
    /// would have to be bound inside it (E0620).
    Untouchable(u32),
}

/// A polymorphic type met between the arguments of a function's clauses
/// (FEAT-0155): the argument it comes before, its rigid variables, its
/// body with them, the dictionary parameters of its context, and where its
/// givens and constraints start.
struct PolyArgs {
    at: usize,
    sk: Vec<String>,
    inner: Ty,
    dicts: Vec<(String, Ty)>,
    gstart: usize,
    wstart: usize,
}

/// The context of the final pass (FEAT-0140, 14-achc-advanced.md §2.1):
/// the GADT equalities in force and where the locals were bound. Only
/// programs with GADT equalities (`on`) record binders.
#[derive(Default)]
struct Fin {
    on: bool,
    /// The equalities of the enclosing refining clauses, in order (final
    /// images; apply them in order).
    sigma: Vec<(String, Ty)>,
    /// The length of `sigma` where each local was bound (absent: 0).
    depth: HashMap<String, usize>,
    /// The polymorphic locals, referenced as a `Global`: the length of
    /// `sigma` at the binding, the quantified variables and the type.
    lets: HashMap<String, (usize, Vec<String>, Ty)>,
    /// An expression was nested deeper than the stack allows and was left
    /// unfinished (BUG-0070).
    too_deep: bool,
}

/// An equality that would bind a meta from outside a branch with GADT
/// equalities (FEAT-0146): the unification, and the branch's equalities
/// it is checked under ([`Tc::settle_untouched`]).
#[derive(Clone, Debug)]
struct UntouchedEq {
    span: Span,
    expected: Ty,
    actual: Ty,
    refine: Vec<Refinement>,
    /// The metas of this level or below are from outside the branch.
    untouchable: u32,
    /// The untouchable metas the equality needed.
    metas: Vec<u32>,
    /// The expected and actual types as the branch saw them (messages).
    shown: (String, String),
}

/// A local equality `var ~ ty` given by a GADT pattern (FEAT-0140): the
/// constructor and the pattern, for messages.
#[derive(Clone, Debug)]
struct Refinement {
    var: String,
    ty: Ty,
    con: String,
    span: Span,
}

/// The kind of type variable `v` in `t`, from how it is applied (see
/// [`applied_kind`]).
pub fn kind_of(v: &str, t: &Ty) -> Kind {
    applied_kind(v, t).unwrap_or(Kind::Star)
}

/// The kind of type variable `v` from its first application in `t`, if
/// it is applied: an argument that is a variable applied in `t` in turn
/// has that variable's kind, any other `*` (FEAT-0143: `t` of `m a -> t
/// m a` is `(* -> *) -> * -> *`, not `* -> * -> *`).
pub(crate) fn applied_kind(v: &str, t: &Ty) -> Option<Kind> {
    applied_kind_at(v, t, 0)
}

fn applied_kind_at(v: &str, t: &Ty, depth: usize) -> Option<Kind> {
    let args = applied_args(v, t)?;
    Some(args.iter().rev().fold(Kind::Star, |k, a| {
        let ak = match a {
            Ty::Var(x) if x != v && depth < 8 => {
                applied_kind_at(x, t, depth + 1).unwrap_or(Kind::Star)
            }
            _ => Kind::Star,
        };
        Kind::Arrow(Box::new(ak), Box::new(k))
    }))
}

/// The arguments of the first application of type variable `v` in `t`.
fn applied_args<'a>(v: &str, t: &'a Ty) -> Option<Vec<&'a Ty>> {
    match t {
        Ty::App(..) => {
            let (h, args) = t.spine();
            match h {
                Ty::Var(x) if x == v => Some(args),
                _ => args.iter().find_map(|a| applied_args(v, a)),
            }
        }
        Ty::Fun(a, b) => applied_args(v, a).or_else(|| applied_args(v, b)),
        Ty::Forall(_, b) => applied_args(v, b),
        _ => None,
    }
}

pub(crate) fn applied_arity(v: &str, t: &Ty) -> Option<usize> {
    match t {
        Ty::App(..) => {
            let (h, args) = t.spine();
            let here = match h {
                Ty::Var(x) if x == v => Some(args.len()),
                _ => None,
            };
            here.or_else(|| args.iter().find_map(|a| applied_arity(v, a)))
        }
        Ty::Fun(a, b) => applied_arity(v, a).or_else(|| applied_arity(v, b)),
        Ty::Forall(_, b) => applied_arity(v, b),
        _ => None,
    }
}

fn tpat_vars(p: &tast::Pat, out: &mut Vec<(String, Ty)>) {
    match p {
        tast::Pat::Var(v, t) => out.push((v.clone(), t.clone())),
        tast::Pat::As(v, t, q) => {
            out.push((v.clone(), t.clone()));
            tpat_vars(q, out);
        }
        tast::Pat::Con(_, _, ps) => {
            for q in ps {
                tpat_vars(q, out);
            }
        }
        tast::Pat::Lazy(q, _)
        | tast::Pat::Bang(q)
        | tast::Pat::Coerce(_, q, _)
        | tast::Pat::View(_, _, _, q) => tpat_vars(q, out),
        _ => {}
    }
}

fn achc_rename_pat_vars(p: &ast::Pat, out: &mut Vec<String>) {
    match &p.kind {
        PatKind::Var(v) => out.push(v.name.clone()),
        PatKind::As(v, q) => {
            out.push(v.name.clone());
            achc_rename_pat_vars(q, out);
        }
        PatKind::Con(_, ps) | PatKind::Tuple(ps) | PatKind::List(ps) => {
            for q in ps {
                achc_rename_pat_vars(q, out);
            }
        }
        PatKind::Lazy(q) | PatKind::Bang(q) | PatKind::Paren(q) | PatKind::Typed(q, _) => {
            achc_rename_pat_vars(q, out)
        }
        PatKind::Record(_, fs) => {
            for (_, q) in fs {
                if let Some(q) = q {
                    achc_rename_pat_vars(q, out);
                }
            }
        }
        _ => {}
    }
}

// ---- free variables for dependency analysis ----

fn decl_free_vars(d: &Decl, out: &mut HashSet<String>) {
    match d {
        Decl::Fun(_, ps, rhs, _) => {
            for p in ps {
                pat_free_vars(p, out);
            }
            rhs_free_vars(rhs, out);
        }
        Decl::PatBind(p, rhs, _) => {
            pat_free_vars(p, out);
            rhs_free_vars(rhs, out);
        }
        _ => {}
    }
}

fn pat_free_vars(_p: &ast::Pat, _out: &mut HashSet<String>) {}

fn rhs_free_vars(r: &ast::Rhs, out: &mut HashSet<String>) {
    for d in &r.wheres {
        decl_free_vars(d, out);
    }
    match &r.body {
        ast::RhsBody::Plain(e) => expr_free_vars(e, out),
        ast::RhsBody::Guarded(gs) => {
            for g in gs {
                for s in &g.guards {
                    stmt_free_vars(s, out);
                }
                expr_free_vars(&g.body, out);
            }
        }
    }
}

fn stmt_free_vars(s: &Stmt, out: &mut HashSet<String>) {
    match s {
        Stmt::Expr(e) | Stmt::Bind(_, e, _) => expr_free_vars(e, out),
        Stmt::Let(ds, _) => {
            for d in ds {
                decl_free_vars(d, out);
            }
        }
    }
}

/// Whether an expression is a (partially applied) data constructor.
fn con_headed(e: &ast::Expr) -> bool {
    match &e.kind {
        ExprKind::Con(_) => true,
        ExprKind::App(f, _) | ExprKind::Paren(f) => con_headed(f),
        _ => false,
    }
}

/// The `Global` at the head of a reference applied to dictionaries.
fn head_global(e: &tast::Expr) -> &tast::Expr {
    match e {
        tast::Expr::App(f, _) => head_global(f),
        _ => e,
    }
}

/// Names referenced by an expression (over-approximated: locals have
/// unique names, so shadowing cannot confuse the analysis).
fn expr_free_vars(e: &ast::Expr, out: &mut HashSet<String>) {
    match &e.kind {
        ExprKind::Var(q) => {
            out.insert(q.text());
        }
        ExprKind::Con(_) | ExprKind::Lit(_) | ExprKind::Error => {}
        ExprKind::App(f, a) => {
            expr_free_vars(f, out);
            expr_free_vars(a, out);
        }
        ExprKind::OpSeq(items) => {
            for i in items {
                if let ast::OpItem::Operand(x) = i {
                    expr_free_vars(x, out);
                }
                if let ast::OpItem::Op(q) = i {
                    out.insert(q.text());
                }
            }
        }
        ExprKind::Lam(_, b) | ExprKind::Paren(b) | ExprKind::Typed(b, _) => expr_free_vars(b, out),
        ExprKind::Let(ds, b) => {
            for d in ds {
                decl_free_vars(d, out);
            }
            expr_free_vars(b, out);
        }
        ExprKind::If(a, b, c) => {
            expr_free_vars(a, out);
            expr_free_vars(b, out);
            expr_free_vars(c, out);
        }
        ExprKind::MultiIf(gs) => {
            for g in gs {
                for s in &g.guards {
                    stmt_free_vars(s, out);
                }
                expr_free_vars(&g.body, out);
            }
        }
        ExprKind::Case(s, alts) => {
            expr_free_vars(s, out);
            for a in alts {
                rhs_free_vars(&a.rhs, out);
            }
        }
        ExprKind::LamCase(alts) => {
            for a in alts {
                rhs_free_vars(&a.rhs, out);
            }
        }
        ExprKind::Do(ss) => {
            for s in ss {
                stmt_free_vars(s, out);
            }
        }
        ExprKind::Tuple(es) | ExprKind::List(es) => {
            for x in es {
                expr_free_vars(x, out);
            }
        }
        ExprKind::TupleSection(es) => {
            for x in es.iter().flatten() {
                expr_free_vars(x, out);
            }
        }
        ExprKind::Range(a, b, c) => {
            expr_free_vars(a, out);
            if let Some(b) = b {
                expr_free_vars(b, out);
            }
            if let Some(c) = c {
                expr_free_vars(c, out);
            }
        }
        ExprKind::ListComp(h, qs) => {
            expr_free_vars(h, out);
            for s in qs {
                stmt_free_vars(s, out);
            }
        }
        ExprKind::LeftSection(x, op) | ExprKind::RightSection(op, x) => {
            out.insert(op.text());
            expr_free_vars(x, out);
        }
        ExprKind::RecordCon(_, fs) => {
            for (_, v) in fs {
                if let Some(v) = v {
                    expr_free_vars(v, out);
                }
            }
        }
        ExprKind::RecordUpd(x, fs) => {
            expr_free_vars(x, out);
            for (_, v) in fs {
                expr_free_vars(v, out);
            }
        }
    }
}

/// Strongly connected components in dependency order (Tarjan).
fn tarjan(n: usize, edges: &[Vec<usize>]) -> Vec<Vec<usize>> {
    struct S<'a> {
        edges: &'a [Vec<usize>],
        index: Vec<Option<usize>>,
        low: Vec<usize>,
        on: Vec<bool>,
        stack: Vec<usize>,
        next: usize,
        out: Vec<Vec<usize>>,
    }
    fn go(s: &mut S, v: usize) {
        s.index[v] = Some(s.next);
        s.low[v] = s.next;
        s.next += 1;
        s.stack.push(v);
        s.on[v] = true;
        for &w in &s.edges[v] {
            match s.index[w] {
                None => {
                    go(s, w);
                    s.low[v] = s.low[v].min(s.low[w]);
                }
                Some(i) if s.on[w] => s.low[v] = s.low[v].min(i),
                _ => {}
            }
        }
        if Some(s.low[v]) == s.index[v] {
            let mut c = Vec::new();
            loop {
                let w = s.stack.pop().unwrap();
                s.on[w] = false;
                c.push(w);
                if w == v {
                    break;
                }
            }
            c.sort();
            s.out.push(c);
        }
    }
    let mut s = S {
        edges,
        index: vec![None; n],
        low: vec![0; n],
        on: vec![false; n],
        stack: Vec::new(),
        next: 0,
        out: Vec::new(),
    };
    for v in 0..n {
        if s.index[v].is_none() {
            go(&mut s, v);
        }
    }
    s.out
}

/// A pattern without its parentheses and type annotations.
fn strip_paren(p: &ast::Pat) -> &ast::Pat {
    match &p.kind {
        PatKind::Paren(q) | PatKind::Typed(q, _) => strip_paren(q),
        _ => p,
    }
}

/// A pattern without its outer parentheses and bangs (GHC's `strip_bangs`
/// before it shows the pattern of a failed binding, BUG-0005).
fn strip_bangs(p: &ast::Pat) -> &ast::Pat {
    match &p.kind {
        PatKind::Paren(q) | PatKind::Bang(q) => strip_bangs(q),
        _ => p,
    }
}

/// A name made of symbols (`:+`, `|+|`), shown in parentheses where a
/// prefix name is expected.
fn is_symbol(n: &str) -> bool {
    n.chars()
        .next()
        .is_some_and(|c| !c.is_alphanumeric() && c != '_' && c != '(' && c != '[')
}

fn write_prefix_name(n: &str, out: &mut String) {
    if is_symbol(n) {
        out.push('(');
        out.push_str(n);
        out.push(')');
    } else {
        out.push_str(n);
    }
}

/// A literal of a pattern as Haskell writes it (when the source is not
/// known).
fn lit_text(l: &ast::Lit) -> String {
    match l {
        ast::Lit::Int(n) => n.to_string(),
        ast::Lit::Frac(x) => x.to_string(),
        ast::Lit::Char(c) => ast::show_char(*c),
        ast::Lit::Str(t) => format!("{t:?}"),
    }
}

/// Whether `v` is the region (first argument) of a borrow type
/// (`Ref`/`MutRef`/`Borrow` of Cirka.Borrow, FEAT-0124) in `t`.
/// What a rank-2 type variable scopes: borrows or a region (for E0320).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ScopeKind {
    Borrow,
    Region,
    /// A C pointer lent by `withBorrowed` / `withBorrowedIO` (FEAT-0130).
    Pointer,
    /// The type of an existential field, bound by a pattern (FEAT-0140).
    Existential,
}

/// Where a pattern is checked (FEAT-0140): GADT and existential
/// constructors match only in the patterns of a branch scope.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PatPlace {
    /// The patterns of a clause that opened a branch scope.
    Branch,
    /// Under `~`.
    Lazy,
    /// A `let` / `where` / top-level pattern binding.
    Binding,
    Other,
}

/// Whether the types `a` and `b` may be the same type (a variable on
/// either side matches anything): the constructors that can build a type.
fn may_match(a: &Ty, b: &Ty) -> bool {
    match (a, b) {
        (Ty::Var(_), _) | (_, Ty::Var(_)) | (Ty::Meta(_), _) | (_, Ty::Meta(_)) => true,
        (Ty::Con(x), Ty::Con(y)) => x == y,
        (Ty::App(f, x), Ty::App(g, y)) | (Ty::Fun(f, x), Ty::Fun(g, y)) => {
            may_match(f, g) && may_match(x, y)
        }
        _ => false,
    }
}

/// Whether `v` is the scope variable of a borrow or region type in `t`.
fn mentions_region(t: &Ty, v: &str) -> Option<ScopeKind> {
    match t {
        Ty::App(f, x) => {
            if let (Ty::Con(c), Ty::Var(w)) = (&**f, &**x)
                && w == v
            {
                match c.as_str() {
                    "Unsafe.Borrow.Ref" | "Unsafe.Borrow.MutRef" | "Unsafe.Borrow.Borrow" => {
                        return Some(ScopeKind::Borrow);
                    }
                    "Cirka.Region.Arena" | "Cirka.Region.RIO" | "Cirka.Region.In"
                    | "Cirka.Region.RefIn" => return Some(ScopeKind::Region),
                    "Unsafe.Extern.BorrowedPtr" | "Unsafe.Extern.BorrowIO" => {
                        return Some(ScopeKind::Pointer);
                    }
                    _ => {}
                }
            }
            mentions_region(f, v).or_else(|| mentions_region(x, v))
        }
        Ty::Fun(a, b) => mentions_region(a, v).or_else(|| mentions_region(b, v)),
        Ty::Forall(_, b) => mentions_region(b, v),
        _ => None,
    }
}
