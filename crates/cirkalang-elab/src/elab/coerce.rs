//! Function values used at function types with other refinements
//! (12-cirkalang.md §9.1, ADR-157): in `map (divNZ 10) xs` with `xs : List
//! Int`, the value `divNZ 10 : {d : Int | d /= 0} -> Int` is used at `Int
//! -> Int`, and `map` passes it any `Int`. Such a use is a coercion. It is
//! recorded where the value is used (an argument, a definition, an
//! annotation, a lambda with refined parameters) as a placeholder, and
//! decided when the definition is done, once its metas are solved:
//!
//! - where the refinements agree, the value is left as it is;
//! - otherwise it becomes `primCoerce {A} {B} w f`, which is `f` at run
//!   time. The erased `w` is `f` eta-expanded, with the marks
//!   (`primRefine`) of what the use must show: the refinements of the
//!   parameters `f` requires and of the results its new type promises.
//!   `cirkalang-check` proves them, or checks them at run time with
//!   `--contracts=check` (by running `w f` instead of `f`).
//!
//! Elsewhere (inside data types, `IO`, instance heads), the refinements of
//! function types must be the same ([`Ev::strict_refinements`]).
//!
//! A meta in a parameter type that only a refinement would solve (the `a`
//! of `map` in `map (divNZ 10) xs`) waits for the other constraints, and
//! gets the refined type by default when nothing else solves it. What is
//! checked against it while it waits, and whose own type is not known
//! (`5 - 5` in `map (divNZ 10) [5 - 5]`), is a late value: its type is
//! not unified with the meta, but with the base type of what the meta
//! turns out to be, and the refinements of the meta become its marks, as
//! if it had been checked against them at once (`check_refined`). A
//! base-only meta (one that a trait constraint is about, `Metas::base_only`)
//! gets the type without its refinements instead: what was checked against
//! it, the result of a method (`1 - 1`, `fromInt 0`), is not known to have
//! them, and a refined type would be trusted for it (BUG-0081).

use super::*;

/// The use of a value at a type whose function types have other
/// refinements than its own, or a late value.
pub(super) struct Coercion {
    cx: Cxt,
    expected: Val,
    actual: Val,
    span: Span,
    /// Where it is erased (multiplicity 0): its marks are not checked at
    /// run time ([`RefineSite::erased`], BUG-0075).
    erased: bool,
    /// A late value that is an erased argument of an application, with
    /// whether the application runs: its marks are checked before the
    /// application ([`RefineSite::hoist`], BUG-0075).
    hoist: Option<bool>,
    function: CoercedFn,
    /// A late value: one checked against a meta that waits for a refined
    /// default, whose own type was not known then. Its type `actual` is
    /// unified with the base type of `expected` once that is known
    /// ([`Elab::link_late_values`]), and the refinements of `expected`
    /// become its marks (no wrapper).
    late: bool,
    state: State,
}

#[derive(Clone)]
enum State {
    /// Not decided yet: the definition is being elaborated.
    Undecided,
    /// The refinements agree: the value as it is.
    Same,
    /// The value through a wrapper whose marks are at these refinement
    /// sites, in the order in which [`Elab::plan`] makes them. The wrapper
    /// is built where the placeholder is ([`Elab::zonk_coercion`]), from
    /// the types there: evaluation may have copied the placeholder into
    /// another context (a meta solved from the type of a value that holds
    /// it), with its variables substituted.
    Wrap(Vec<usize>),
    /// A late value with marks at these refinement sites: those of the
    /// refinements of its type, outermost first.
    Marks(Vec<usize>),
    /// The types do not agree (reported).
    Failed,
}

/// Where the marks of a plan get their refinement sites: new ones when the
/// coercion is decided, then the same ones, in the same order, each time
/// its wrapper is built.
enum Sites {
    New(Vec<usize>),
    Reuse(std::vec::IntoIter<usize>),
}

/// How a value is converted to another type.
enum Plan {
    Same,
    /// The value must satisfy `pred` (a refinement of the expected type),
    /// checked at the refinement site `site`, after `inner`.
    Refine {
        base: Val,
        pred: Val,
        site: usize,
        inner: Box<Plan>,
    },
    /// A function, eta-expanded: `\x : dom => cod (f (arg x))`, where the
    /// result is first bound with its type `cod_a` (whose refinements are
    /// then known).
    Pi {
        name: Name,
        mult: Mult,
        icit: Icit,
        dom: Val,
        arg: Box<Plan>,
        cod: Box<Plan>,
        cod_a: Closure,
    },
}

/// Where a refinement is in the type of a coerced value.
#[derive(Clone)]
enum Pos {
    /// The value's own result (after its parameters).
    Result,
    /// A parameter of the value (its name, if it has one).
    Param(Option<String>),
    /// Deeper: in the type of a parameter.
    Nested,
}

/// How two types that do not unify differ ([`Elab::refinement_difference`]).
pub(super) enum RefinementDifference {
    /// In the refinements of function types inside them.
    Refinements,
    /// In a refinement inside the argument of a type former (BUG-0080).
    Argument(super::variance::ArgumentDifference),
}

/// How a lambda's parameter annotated with a type whose refinements may
/// differ from those of the expected type is typed
/// ([`Elab::param_annotation`]).
pub(super) enum ParamAnnotation {
    /// The annotation and the expected type are unified (no refinements
    /// in either, or types that do not agree, which this reports).
    Unify,
    /// The expected type, which the annotation only forgets refinements of
    /// (`(g : Int -> Int)` where `Int -> {r : Int | r > 0}` is expected):
    /// a value of the expected type is a value of the annotated one.
    Expected,
    /// The annotated type: the lambda, a function value of its own type,
    /// is coerced to the expected one.
    Coerce,
}

/// The first of the coercions not decided yet: those of the definition
/// being elaborated, the last ones (late values may be decided before the
/// others).
fn first_undecided(cs: &[Coercion]) -> usize {
    cs.iter()
        .position(|c| matches!(c.state, State::Undecided))
        .unwrap_or(cs.len())
}

/// A name written in the source: not generated (`_`, `x$1`).
pub(super) fn user_name(x: &str) -> Option<String> {
    (x != "_" && !x.contains('$')).then(|| x.to_string())
}

impl<'r> Elab<'r> {
    /// Whether the function types in `ty` (the parameters and results of
    /// a function type, at any depth) have refinements. A precondition
    /// (ADR-156) ends the search: functions with one are not coerced.
    pub(super) fn has_refined_parts(&self, lvl: u32, ty: &Val) -> bool {
        // Every check asks this of both of its types: a type that is not a
        // function type is not copied (`Ev::whnf_ref`).
        let ev = self.ev();
        let ty = ev.whnf_ref(ty);
        let Val::Pi(_, m, i, d, c) = ty.as_ref() else {
            return false;
        };
        if ev.precondition(*m, *i, d).is_some() {
            return false;
        }
        if ev.refinement(d).is_some() || self.has_refined_parts(lvl, d) {
            return true;
        }
        let cod = ev.inst(c, Val::var(lvl));
        ev.refinement(&cod).is_some() || self.has_refined_parts(lvl + 1, &cod)
    }

    /// Checks that the value `t` of type `actual` can be used at
    /// `expected`, and returns it: coerced (a placeholder decided when the
    /// definition is done, [`Elab::decide_coercions`]) where the
    /// refinements of their function types differ. Reports E1200 and
    /// returns `None` when the types differ otherwise.
    pub(super) fn coerce_or_err(
        &self,
        cx: &Cxt,
        span: Span,
        expected: &Val,
        actual: &Val,
        t: Term,
        rig: Mult,
    ) -> Option<Term> {
        let lvl = cx.lvl();
        if self.prog.builtins.coerce.is_none()
            || !(self.has_refined_parts(lvl, expected) || self.has_refined_parts(lvl, actual))
        {
            return self.unify_or_err(cx, span, expected, actual).then_some(t);
        }
        let mut defaults = Vec::new();
        let mut r = self.pre_coerce(lvl, expected, actual, &mut defaults);
        // A type may depend on a constraint that has not been solved.
        if r.is_err() && self.solve_pending(false) {
            defaults.clear();
            r = self.pre_coerce(lvl, expected, actual, &mut defaults);
        }
        match r {
            // Reported by the strict comparison (or, if it succeeds, the
            // refinements agree).
            Err(_) => self.unify_or_err(cx, span, expected, actual).then_some(t),
            Ok(false) => Some(t),
            Ok(true) => {
                self.refinement_defaults.borrow_mut().extend(defaults);
                let erased = self.never_runs(rig, None);
                let function = self.coerced_fn(&t);
                Some(self.coercion(cx, span, expected, actual, t, erased, function))
            }
        }
    }

    /// The note of E1200 when `expected` or `actual` has an unsolved
    /// base-only meta (`Metas::base_only`, BUG-0081) and the other type a
    /// refinement: a type that a trait constraint is about takes none (`dflt
    /// : Dflt t => t` used as a `List {d : Int | d /= 0}`). It names the
    /// trait and the function whose constraint that is (the meta itself
    /// would print as `_`).
    pub(super) fn base_only_note(&self, cx: &Cxt, expected: &Val, actual: &Val) -> Option<String> {
        let ev = self.ev();
        let base_only_in = |v: &Val| {
            let mut found = None;
            term_any(&self.quote(cx, v), &mut |t| match t {
                Term::Meta(m) | Term::InsertedMeta(m, _)
                    if self.metas.is_base_only(*m) && !self.metas.is_solved(*m) =>
                {
                    found = Some(*m);
                    true
                }
                _ => false,
            });
            found
        };
        let m = match (base_only_in(expected), base_only_in(actual)) {
            (Some(m), _) if ev.refined_anywhere(cx.lvl(), actual) => m,
            (_, Some(m)) if ev.refined_anywhere(cx.lvl(), expected) => m,
            _ => return None,
        };
        let on_m = |t: &Term| matches!(t, Term::Meta(x) | Term::InsertedMeta(x, _) if *x == m);
        let constraint = self.pending.borrow().iter().find_map(|p| match &p.goal {
            Goal::Instance(g) if term_any(&self.quote(&p.cx, g), &mut |t| on_m(t)) => {
                match self.whnf(g) {
                    Val::Data(tr, _) => Some((tr, p.head)),
                    _ => None,
                }
            }
            _ => None,
        });
        let name = |g: GName| self.prog.short_name(g).to_string();
        let what = match constraint {
            Some((tr, Some(f))) => format!(
                "a type here is what the constraint `{}` of `{}` is about",
                name(tr),
                name(f)
            ),
            Some((tr, None)) => {
                format!("a type here is what the constraint `{}` is about", name(tr))
            }
            None => "a type here is what a trait constraint is about".to_string(),
        };
        Some(format!(
            "{what}: such a type has no refinements, as instances are chosen by base types and \
             the values that the methods make are not checked against a refinement"
        ))
    }

    /// The refinements of `ty` (metas forced and type aliases unfolded,
    /// [`Ev::refinement`]), outermost first: `(base, predicate)` of each
    /// layer.
    pub(super) fn refinement_layers(&self, ty: &Val) -> Vec<(Val, Val)> {
        self.ev().refinements(ty).0
    }

    /// Whether a value of type `actual`, checked against `expected`, a meta
    /// that waits for a refined default ([`Elab::awaits_refinement`]), is
    /// a late value: its own type is another meta.
    pub(super) fn is_late(&self, expected: &Val, actual: &Val) -> bool {
        let ev = self.ev();
        match (ev.force(expected.clone()), ev.force(actual.clone())) {
            (Val::Neutral(Head::Meta(e), _), Val::Neutral(Head::Meta(a), _)) => e != a,
            _ => false,
        }
    }

    /// The late value `t` of type `actual`, checked against `expected`
    /// ([`Elab::is_late`]): a placeholder, decided by
    /// [`Elab::link_late_values`].
    pub(super) fn late_value(
        &self,
        cx: &Cxt,
        span: Span,
        expected: &Val,
        actual: &Val,
        t: Term,
        rig: Mult,
    ) -> Term {
        let hoist = if rig == Mult::Zero {
            self.direct_now.get()
        } else {
            None
        };
        let erased = self.never_runs(rig, hoist);
        self.record(
            Coercion {
                cx: cx.clone(),
                expected: expected.clone(),
                actual: actual.clone(),
                span,
                erased,
                hoist,
                function: CoercedFn::Value,
                late: true,
                state: State::Undecided,
            },
            t,
        )
    }

    /// Decides the late values whose expected type is known now (with
    /// `all`, every one): the type of the value is unified with the base
    /// type of the expected one, whose refinements become its marks, at
    /// sites like those of `check_refined`. Returns whether any was
    /// decided.
    pub(super) fn link_late_values(&self, all: bool) -> bool {
        let mut any = false;
        let (first, n) = {
            let cs = self.coercions.borrow();
            (first_undecided(&cs), cs.len())
        };
        for id in first..n {
            let (cx, expected, actual, span, erased, hoist) = {
                let cs = self.coercions.borrow();
                let c = &cs[id];
                if !c.late || !matches!(c.state, State::Undecided) {
                    continue;
                }
                (
                    c.cx.clone(),
                    c.expected.clone(),
                    c.actual.clone(),
                    c.span,
                    c.erased,
                    c.hoist,
                )
            };
            let e = self.ev().force(expected);
            if !all && matches!(e, Val::Neutral(Head::Meta(_), _)) {
                continue;
            }
            any = true;
            let layers = self.refinement_layers(&e);
            self.check_fuel(span);
            let base = layers.last().map_or(e, |(b, _)| b.clone());
            let state = if !self.unify_or_err(&cx, span, &base, &actual) {
                State::Failed
            } else if layers.is_empty() {
                State::Same
            } else {
                State::Marks(
                    layers
                        .iter()
                        .map(|_| self.refine_site(span, false, None, erased, hoist.is_some()))
                        .collect(),
                )
            };
            self.coercions.borrow_mut()[id].state = state;
        }
        any
    }

    /// Records the coercion of `t` from `actual` to `expected`, and
    /// returns its placeholder `primCoerce {actual} {expected} id t`, whose
    /// erased argument (the wrapper) is the number of the coercion until
    /// it is decided.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn coercion(
        &self,
        cx: &Cxt,
        span: Span,
        expected: &Val,
        actual: &Val,
        t: Term,
        erased: bool,
        function: CoercedFn,
    ) -> Term {
        self.record(
            Coercion {
                cx: cx.clone(),
                expected: expected.clone(),
                actual: actual.clone(),
                span,
                erased,
                hoist: None,
                function,
                late: false,
                state: State::Undecided,
            },
            t,
        )
    }

    /// Records `c`, the coercion of `t`, and returns its placeholder.
    fn record(&self, c: Coercion, t: Term) -> Term {
        let Some(coerce) = self.prog.builtins.coerce else {
            return t;
        };
        let (actual, expected) = (self.quote(&c.cx, &c.actual), self.quote(&c.cx, &c.expected));
        let mut cs = self.coercions.borrow_mut();
        let id = cs.len();
        cs.push(c);
        let app = |f: Term, x: Term, i: Icit| Term::App(Rc::new(f), Rc::new(x), i);
        let h = app(Term::Global(coerce), actual, Icit::Impl);
        let h = app(h, expected, Icit::Impl);
        let h = app(h, Term::Lit(Lit::Int(id as i64)), Icit::Expl);
        app(h, t, Icit::Expl)
    }

    /// What the coerced value `t` is, for the messages.
    fn coerced_fn(&self, t: &Term) -> CoercedFn {
        let mut h = t;
        let mut args = Vec::new();
        while let Term::App(f, a, _) = h {
            args.push(a.as_ref());
            h = f;
        }
        match h {
            // A coerced value coerced again.
            Term::Global(g) if Some(*g) == self.prog.builtins.coerce && args.len() >= 4 => {
                self.coerced_fn(args[args.len() - 4])
            }
            Term::Global(g) => CoercedFn::Global(self.prog.name(*g).to_string()),
            Term::Lam(..) if args.is_empty() => CoercedFn::Lambda,
            _ => CoercedFn::Value,
        }
    }

    /// How a lambda's parameter, annotated with `tv` where its type is
    /// expected to be `a`, is typed (as far as is known now).
    pub(super) fn param_annotation(&self, cx: &Cxt, a: &Val, tv: &Val) -> ParamAnnotation {
        if self.prog.builtins.coerce.is_none() {
            return ParamAnnotation::Unify;
        }
        let lvl = cx.lvl();
        if self.ev().refinement(tv).is_none()
            && !self.has_refined_parts(lvl, tv)
            && !self.has_refined_parts(lvl, a)
        {
            return ParamAnnotation::Unify;
        }
        let mut defaults = Vec::new();
        match self.pre_coerce(lvl, tv, a, &mut defaults) {
            Ok(true) => {
                self.refinement_defaults.borrow_mut().extend(defaults);
                ParamAnnotation::Coerce
            }
            Ok(false) => ParamAnnotation::Expected,
            Err(_) => ParamAnnotation::Unify,
        }
    }

    /// Whether a value of type `actual` used at `expected` needs a
    /// coercion, as far as is known now: their refinements may differ in
    /// their function types. Solves metas as `Ev::sub` does, except that a
    /// meta that only a refinement would solve, in a parameter type, is not
    /// solved yet (`map (divNZ 10) xs` with `xs : List Int`): its default,
    /// the refined type, is pushed to `defaults`.
    fn pre_coerce(
        &self,
        lvl: u32,
        expected: &Val,
        actual: &Val,
        defaults: &mut Vec<(u32, Val, Val)>,
    ) -> Result<bool, UnifyError> {
        let ev = self.ev();
        let (e, a) = (ev.force(expected.clone()), ev.force(actual.clone()));
        if let Some((eb, _)) = ev.refinement(&e) {
            return match ev.refinement(&a) {
                Some((ab, _)) => {
                    self.pre_coerce(lvl, &eb, &ab, defaults)?;
                    Ok(true)
                }
                None if matches!(a, Val::Neutral(Head::Meta(_), _)) => {
                    defaults.push((lvl, a, e));
                    Ok(true)
                }
                None => {
                    self.pre_coerce(lvl, &eb, &a, defaults)?;
                    Ok(true)
                }
            };
        }
        if let Some((ab, _)) = ev.refinement(&a) {
            // A meta takes the refined type as it is; otherwise the
            // refinement of the value is forgotten.
            if matches!(e, Val::Neutral(Head::Meta(_), _)) {
                ev.sub(lvl, &e, &a, self.ltype_vars.get())?;
                return Ok(false);
            }
            return self.pre_coerce(lvl, &e, &ab, defaults);
        }
        match (self.whnf(&e), self.whnf(&a)) {
            (Val::Pi(_, m1, i1, d1, c1), Val::Pi(_, m2, i2, d2, c2))
                if m1 == m2
                    && i1 == i2
                    && ev.precondition(m1, i1, &d1).is_none()
                    && ev.precondition(m2, i2, &d2).is_none() =>
            {
                // The parameter: what the callers of the expected type give
                // must be what the value accepts.
                let r1 = self.pre_coerce(lvl, &d2, &d1, defaults)?;
                let x = Val::var(lvl);
                let r2 = self.pre_coerce(
                    lvl + 1,
                    &ev.inst(&c1, x.clone()),
                    &ev.inst(&c2, x),
                    defaults,
                )?;
                Ok(r1 || r2)
            }
            _ => {
                ev.sub(lvl, &e, &a, self.ltype_vars.get())?;
                Ok(false)
            }
        }
    }

    /// Whether `ty` is a meta that a refinement is the default of
    /// ([`Elab::pre_coerce`]): what is checked against it keeps its
    /// refinement (`map (divNZ 10) [x, y]` with `x` refined).
    pub(super) fn awaits_refinement(&self, ty: &Val) -> bool {
        let defaults = self.refinement_defaults.borrow();
        if defaults.is_empty() {
            return false;
        }
        let ev = self.ev();
        let Val::Neutral(Head::Meta(m), _) = ev.force(ty.clone()) else {
            return false;
        };
        defaults.iter().any(|(_, meta, _)| {
            matches!(ev.force(meta.clone()), Val::Neutral(Head::Meta(m2), _) if m2 == m)
        })
    }

    /// Gives the metas that nothing else solved their refined defaults
    /// ([`Elab::pre_coerce`]): `map (divNZ 10) [1, 2]` checks its literals
    /// against the refinement. Returns whether any was given.
    pub(super) fn default_refinements(&self) -> bool {
        let defaults = std::mem::take(&mut *self.refinement_defaults.borrow_mut());
        self.give_defaults(defaults)
    }

    /// Gives the meta `ty` its refined default now, if it waits for one:
    /// a pattern needs its type (`\d => case d of { 1 => ... }` where `d`
    /// is passed to `divNZ 10` too). Returns whether it was given.
    pub(super) fn default_refinement_of(&self, ty: &Val) -> bool {
        let ev = self.ev();
        let Val::Neutral(Head::Meta(m), _) = ev.force(ty.clone()) else {
            return false;
        };
        let defaults = std::mem::take(&mut *self.refinement_defaults.borrow_mut());
        let (mine, rest): (Vec<_>, Vec<_>) = defaults.into_iter().partition(|(_, meta, _)| {
            matches!(ev.force(meta.clone()), Val::Neutral(Head::Meta(m2), _) if m2 == m)
        });
        *self.refinement_defaults.borrow_mut() = rest;
        self.give_defaults(mine)
    }

    /// Gives the metas of `defaults` that are not solved their defaults. A
    /// base-only meta (one that a trait constraint is about,
    /// `Metas::base_only`) gets its default without refinements instead:
    /// what was checked against it may be the result of a method (`1 - 1 :
    /// a` with `Num a`), which got no mark, and whose refined type would be
    /// trusted (BUG-0081).
    fn give_defaults(&self, defaults: Vec<(u32, Val, Val)>) -> bool {
        let ev = self.ev();
        let mut any = false;
        for (lvl, meta, refined) in defaults {
            if !matches!(ev.force(meta.clone()), Val::Neutral(Head::Meta(_), _)) {
                continue;
            }
            let default = if ev.is_base_only(&meta) {
                match ev.strip_refinements(lvl, &refined, true) {
                    Some(base) => base,
                    None => continue,
                }
            } else {
                refined
            };
            if ev.unify(lvl, &meta, &default).is_ok() {
                any = true;
            }
        }
        any
    }

    /// Decides the coercions not decided yet (those of the definition
    /// being elaborated, whose metas are solved). Returns whether there
    /// were any.
    pub(super) fn decide_coercions(&self) -> bool {
        // The late values whose expected type is still not known.
        let mut any = self.link_late_values(true);
        let (first, n) = {
            let cs = self.coercions.borrow();
            (first_undecided(&cs), cs.len())
        };
        for id in first..n {
            let (cx, expected, actual, span, erased) = {
                let cs = self.coercions.borrow();
                let c = &cs[id];
                if !matches!(c.state, State::Undecided) {
                    continue;
                }
                (
                    c.cx.clone(),
                    c.expected.clone(),
                    c.actual.clone(),
                    c.span,
                    c.erased,
                )
            };
            any = true;
            // The plan is made at the levels of the wrapper's binders: the
            // wrapper's own parameter `coerced$` is at `cx.lvl()`.
            let mut sites = Sites::New(Vec::new());
            let plan = self.plan(
                id,
                cx.lvl() + 1,
                &expected,
                &actual,
                &Pos::Result,
                erased,
                &mut sites,
            );
            let made = match sites {
                Sites::New(made) => made,
                Sites::Reuse(_) => Vec::new(),
            };
            let state = match plan {
                Ok(Plan::Same) => State::Same,
                Ok(_) => State::Wrap(made),
                Err(_) => {
                    if self.unify_or_err(&cx, span, &expected, &actual) {
                        State::Same
                    } else {
                        State::Failed
                    }
                }
            };
            self.coercions.borrow_mut()[id].state = state;
        }
        any
    }

    /// Abandons the coercions of a definition whose elaboration stopped
    /// before it was done.
    pub(super) fn abandon_coercions(&self) {
        let mut cs = self.coercions.borrow_mut();
        let first = first_undecided(&cs);
        for c in &mut cs[first..] {
            c.state = State::Failed;
        }
    }

    /// How the value of the coercion `id`, of type `a`, is converted to
    /// `e` (with every meta that can be solved solved): `pre_coerce` with
    /// the refinements compared. A refinement of `e` that `a` does not
    /// have becomes a mark at a new refinement site, at `pos`.
    ///
    /// `lvl` is the level of the binder that the wrapper puts first here
    /// ([`Elab::wrap`]), so that the types of the plan, which may mention
    /// earlier parameters of the value (`(n : Int) -> {i : Int | i < n} ->
    /// Int`), refer to the wrapper's binders: a function's parameter is at
    /// `lvl`, the result of applying it (`let r`) at `lvl + 1`.
    #[allow(clippy::too_many_arguments)]
    fn plan(
        &self,
        id: usize,
        lvl: u32,
        e: &Val,
        a: &Val,
        pos: &Pos,
        erased: bool,
        sites: &mut Sites,
    ) -> Result<Plan, UnifyError> {
        let ev = self.ev();
        let (e, a) = (ev.force(e.clone()), ev.force(a.clone()));
        match (ev.refinement(&e), ev.refinement(&a)) {
            (Some((eb, ep)), Some((ab, ap))) => {
                let inner = self.plan(id, lvl, &eb, &ab, pos, erased, sites)?;
                if matches!(inner, Plan::Same) && ev.unify(lvl, &ep, &ap).is_ok() {
                    return Ok(Plan::Same);
                }
                Ok(self.refine_plan(id, eb, ep, inner, pos, erased, sites))
            }
            (Some((eb, ep)), None) => {
                let inner = self.plan(id, lvl, &eb, &a, pos, erased, sites)?;
                Ok(self.refine_plan(id, eb, ep, inner, pos, erased, sites))
            }
            // The refinement of the value is forgotten.
            (None, Some((ab, _))) => self.plan(id, lvl, &e, &ab, pos, erased, sites),
            (None, None) => match (self.whnf(&e), self.whnf(&a)) {
                (Val::Pi(xe, m1, i1, d1, c1), Val::Pi(xa, m2, i2, d2, c2))
                    if m1 == m2
                        && i1 == i2
                        && ev.precondition(m1, i1, &d1).is_none()
                        && ev.precondition(m2, i2, &d2).is_none() =>
                {
                    // The name of the parameter: the value's, the expected
                    // type's, or that of a refinement of it.
                    let pred_name = |d: &Val| match ev.refinement(d) {
                        Some((_, Val::Lam(x, ..))) => user_name(&x),
                        _ => None,
                    };
                    let param = user_name(&xa)
                        .or_else(|| user_name(&xe))
                        .or_else(|| pred_name(&d2))
                        .or_else(|| pred_name(&d1));
                    let (arg_pos, cod_pos) = match pos {
                        Pos::Result => (Pos::Param(param.clone()), Pos::Result),
                        Pos::Param(_) | Pos::Nested => (Pos::Nested, Pos::Nested),
                    };
                    let arg_erased = erased || m1 == Mult::Zero;
                    // The argument is converted under the parameter `x`
                    // (at `lvl`), the result under `x` and `let r`.
                    let arg = self.plan(id, lvl + 1, &d2, &d1, &arg_pos, arg_erased, sites)?;
                    let x = Val::var(lvl);
                    let cod = self.plan(
                        id,
                        lvl + 2,
                        &ev.inst(&c1, x.clone()),
                        &ev.inst(&c2, x),
                        &cod_pos,
                        erased,
                        sites,
                    )?;
                    if matches!((&arg, &cod), (Plan::Same, Plan::Same)) {
                        return Ok(Plan::Same);
                    }
                    Ok(Plan::Pi {
                        name: param.unwrap_or_else(|| "x".to_string()).into(),
                        mult: m1,
                        icit: i1,
                        dom: (*d1).clone(),
                        arg: Box::new(arg),
                        cod: Box::new(cod),
                        cod_a: c2,
                    })
                }
                _ => {
                    ev.sub(lvl, &e, &a, self.ltype_vars.get())?;
                    Ok(Plan::Same)
                }
            },
        }
    }

    /// A mark of the refinement `pred` of `base` after `inner`, at the next
    /// of `sites` (or at a new site).
    #[allow(clippy::too_many_arguments)]
    fn refine_plan(
        &self,
        id: usize,
        base: Val,
        pred: Val,
        inner: Plan,
        pos: &Pos,
        erased: bool,
        sites: &mut Sites,
    ) -> Plan {
        let site = match sites {
            Sites::Reuse(it) => it.next(),
            Sites::New(_) => None,
        };
        // A copy of the placeholder whose types have more refinements than
        // they had where it was decided gets new sites for them.
        let site = site.unwrap_or_else(|| {
            let (cx, expected, span, function) = {
                let cs = self.coercions.borrow();
                let c = &cs[id];
                (c.cx.clone(), c.expected.clone(), c.span, c.function.clone())
            };
            let coerced = Coerced {
                param: match pos {
                    Pos::Param(x) => x.clone(),
                    Pos::Result | Pos::Nested => None,
                },
                result: matches!(pos, Pos::Result),
                nested: matches!(pos, Pos::Nested),
                function,
                used_as: self.show(span, &cx, &expected),
            };
            let site = self.coerced_site(span, erased, coerced);
            if let Sites::New(made) = sites {
                made.push(site);
            }
            site
        });
        Plan::Refine {
            base,
            pred,
            site,
            inner: Box::new(inner),
        }
    }

    /// The wrapper of a value of type `actual` converted by `plan`, at
    /// level `lvl`: `\coerced$ : actual => <coerced$, converted>`.
    fn wrapper(&self, lvl: u32, actual: &Val, plan: &Plan) -> Term {
        let at = self.ev().quote(lvl, actual);
        let body = self.wrap(lvl + 1, plan, Term::Var(0));
        Term::Lam(
            "coerced$".into(),
            Mult::Many,
            Icit::Expl,
            Rc::new(at),
            Rc::new(body),
        )
    }

    /// `v` (a term at level `l`) converted by `plan`, which was made at
    /// level `l` ([`Elab::plan`]): a function becomes `\x => <cod> (v
    /// (<arg> x))`, with `x` at `l`, the argument converted at `l + 1`, and
    /// the result bound by `let r` at `l + 1` and converted at `l + 2`.
    fn wrap(&self, l: u32, plan: &Plan, v: Term) -> Term {
        match plan {
            Plan::Same => v,
            Plan::Refine {
                base,
                pred,
                site,
                inner,
            } => {
                let inner = self.wrap(l, inner, v);
                match self.prog.builtins.refine {
                    Some(refine) => self.refine_mark_at(l, refine, base, pred, *site, inner),
                    None => inner,
                }
            }
            Plan::Pi {
                name,
                mult,
                icit,
                dom,
                arg,
                cod,
                cod_a,
            } => {
                let ev = self.ev();
                let x = self.wrap(l + 1, arg, Term::Var(0));
                let app = Term::App(Rc::new(shift(&v, 0, 1)), Rc::new(x), *icit);
                // The result is bound with the value's result type, whose
                // refinements are known to hold.
                let body = match cod.as_ref() {
                    Plan::Same => app,
                    cod => {
                        let rt = ev.quote(l + 1, &ev.inst(cod_a, Val::var(l)));
                        Term::Let(
                            "r".into(),
                            Mult::Many,
                            Rc::new(rt),
                            Rc::new(app),
                            Rc::new(self.wrap(l + 2, cod, Term::Var(0))),
                        )
                    }
                };
                Term::Lam(
                    name.clone(),
                    *mult,
                    *icit,
                    Rc::new(ev.quote(l, dom)),
                    Rc::new(body),
                )
            }
        }
    }

    /// The placeholder `primCoerce {A} {E} id v extra…` (at level `lvl`)
    /// as decided: `v extra…` when the types agree, `primCoerce {A} {E} w
    /// v extra…` with its wrapper otherwise. `None` when `t` is not a
    /// placeholder, or one not decided yet.
    ///
    /// The wrapper is made here from `A` and `E` as they are in this
    /// placeholder, not where the coercion was decided: a copy of the
    /// placeholder that evaluation made (in the solution of a meta, at
    /// another level, with variables substituted) gets the wrapper of its
    /// own types, with the same refinement sites.
    pub(super) fn zonk_coercion(&self, lvl: u32, t: &Term) -> Option<Term> {
        let coerce = self.prog.builtins.coerce?;
        // `zonk` asks this of every application: look at the head before
        // collecting the arguments.
        let mut h = t;
        let mut n = 0;
        while let Term::App(f, _, _) = h {
            h = f;
            n += 1;
        }
        if !matches!(h, Term::Global(g) if *g == coerce) || n < 4 {
            return None;
        }
        let mut args = Vec::with_capacity(n);
        let mut h = t;
        while let Term::App(f, a, i) = h {
            args.push((a.as_ref(), *i));
            h = f;
        }
        args.reverse();
        let Term::Lit(Lit::Int(id)) = args[2].0 else {
            return None;
        };
        let id = *id as usize;
        let decided = match self.coercions.borrow().get(id) {
            None => None,
            Some(c) => match &c.state {
                State::Undecided => return None,
                state => Some((state.clone(), (c.erased, c.hoist), c.span)),
            },
        };
        let z = |t: &Term| self.zonk(lvl, t);
        let mut out = match decided {
            Some((State::Same, ..)) => z(args[3].0),
            Some((State::Wrap(sites), (erased, _), _)) => {
                // The wrapper of the value from the types of this
                // placeholder, where it is (at `lvl`), with the decided
                // sites.
                let env: Env = (0..lvl).map(Val::var).collect();
                let ev = self.ev();
                let (a, e) = (ev.eval(&env, args[0].0), ev.eval(&env, args[1].0));
                let mut sites = Sites::Reuse(sites.into_iter());
                match self.plan(id, lvl + 1, &e, &a, &Pos::Result, erased, &mut sites) {
                    Ok(plan @ (Plan::Refine { .. } | Plan::Pi { .. })) => {
                        let w = self.wrapper(lvl, &a, &plan);
                        let app = |f: Term, x: Term, i: Icit| Term::App(Rc::new(f), Rc::new(x), i);
                        let t = app(Term::Global(coerce), z(args[0].0), args[0].1);
                        let t = app(t, z(args[1].0), args[1].1);
                        let t = app(t, w, args[2].1);
                        app(t, z(args[3].0), args[3].1)
                    }
                    // A copy whose types agree.
                    Ok(Plan::Same) => z(args[3].0),
                    Err(_) => {
                        self.report(Diagnostic::ice(format!(
                            "coercion {id}: its types no longer agree here"
                        )));
                        Term::Error
                    }
                }
            }
            Some((State::Marks(sites), (erased, hoist), span)) => {
                // The marks of the refinements of the type here (a copy may
                // have more: they get new sites), innermost first.
                let env: Env = (0..lvl).map(Val::var).collect();
                let e = self.ev().eval(&env, args[1].0);
                let mut t = z(args[3].0);
                if let Some(refine) = self.prog.builtins.refine {
                    let mut sites = sites.into_iter();
                    let marks: Vec<_> = self
                        .refinement_layers(&e)
                        .into_iter()
                        .map(|layer| {
                            let site = sites.next().unwrap_or_else(|| {
                                self.refine_site(span, false, None, erased, hoist.is_some())
                            });
                            (layer, site)
                        })
                        .collect();
                    for ((base, pred), site) in marks.into_iter().rev() {
                        t = self.refine_mark_at(lvl, refine, &base, &pred, site, t);
                    }
                }
                t
            }
            Some((State::Failed | State::Undecided, ..)) => Term::Error,
            None => {
                self.report(Diagnostic::ice(format!("coercion {id} unknown")));
                Term::Error
            }
        };
        for (a, i) in &args[4..] {
            out = Term::App(Rc::new(out), Rc::new(z(a)), *i);
        }
        Some(out)
    }

    /// How two types that do not unify differ, if they differ only in
    /// refinements: inside the argument of a type former, compared by its
    /// variance (BUG-0080), or else in the refinements of function types
    /// inside them (which must then be the same, outside the places where
    /// a value is coerced). A refinement written through a type alias is
    /// the one it unfolds to (BUG-0082).
    pub(super) fn refinement_difference(
        &self,
        cx: &Cxt,
        expected: &Val,
        actual: &Val,
    ) -> Option<RefinementDifference> {
        let subset = self.prog.builtins.subset_of?;
        let (e, a) = (self.quote(cx, expected), self.quote(cx, actual));
        // Not two types that are the same as they are (`Int` and a type
        // that a default made `Int` after they were compared, BUG-0083).
        if term_eq(&e, &a) {
            return None;
        }
        let (e, a) = (self.unfold_aliases(&e, 16), self.unfold_aliases(&a, 16));
        if term_eq(&e, &a) || !term_eq(&strip_subsets(&e, subset), &strip_subsets(&a, subset)) {
            return None;
        }
        Some(match self.argument_difference(cx.lvl(), expected, actual) {
            Some(d) => RefinementDifference::Argument(d),
            None => RefinementDifference::Refinements,
        })
    }

    /// `t` with its type aliases (definitions of a sort without parameters:
    /// `nz : Type; nz = {d : Int | d /= 0}`) unfolded, `depth` deep (no
    /// other definition is unfolded: that may not end), for the notes of a
    /// mismatch.
    fn unfold_aliases(&self, t: &Term, depth: u32) -> Term {
        let go = |t: &Term| Rc::new(self.unfold_aliases(t, depth));
        match t {
            Term::Global(g) if depth > 0 => match self.prog.get(*g) {
                Global::Def {
                    ty: Term::Type | Term::LType,
                    body: Some(b),
                } => self.unfold_aliases(b, depth - 1),
                _ => t.clone(),
            },
            Term::App(f, a, i) => Term::App(go(f), go(a), *i),
            Term::Pi(x, m, i, a, b) => Term::Pi(x.clone(), *m, *i, go(a), go(b)),
            Term::Lam(x, m, i, a, b) => Term::Lam(x.clone(), *m, *i, go(a), go(b)),
            Term::Let(x, m, a, v, b) => Term::Let(x.clone(), *m, go(a), go(v), go(b)),
            _ => t.clone(),
        }
    }
}

/// `t` with its refinement types replaced by their base types.
fn strip_subsets(t: &Term, subset: GName) -> Term {
    let go = |t: &Term| Rc::new(strip_subsets(t, subset));
    match t {
        Term::App(f, p, Icit::Expl)
            if let Term::App(h, a, Icit::Expl) = f.as_ref()
                && matches!(h.as_ref(), Term::Global(g) if *g == subset)
                && matches!(p.as_ref(), Term::Lam(..)) =>
        {
            strip_subsets(a, subset)
        }
        Term::App(f, a, i) => Term::App(go(f), go(a), *i),
        Term::Pi(x, m, i, a, b) => Term::Pi(x.clone(), *m, *i, go(a), go(b)),
        Term::Lam(x, m, i, a, b) => Term::Lam(x.clone(), *m, *i, go(a), go(b)),
        Term::Let(x, m, a, v, b) => Term::Let(x.clone(), *m, go(a), go(v), go(b)),
        _ => t.clone(),
    }
}
