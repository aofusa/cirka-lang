//! The variance of the arguments of type formers (BUG-0080): how a type
//! `D a` changes with `a`, so that the elaborator's comparison of types
//! (`Ev::sub`, with `Ev::strict_refinements`) may forget a refinement
//! inside a covariant argument (`List {d : Int | d /= 0}` used as `List
//! Int`), add one inside a contravariant argument, and neither inside an
//! invariant one. A data type's are computed from the types of its
//! constructors, as the least fixpoint over every data type of the
//! program: a field is covariant, the parameter of a function type flips,
//! its result keeps, the argument of a type former composes with that
//! former's variance, and what is unclear (an index, the argument of a type
//! variable, a predicate, a meta) is invariant. A parameter used nowhere
//! (`data Ghost a = MkGhost`) is invariant: nothing tells what its values
//! are. The variances of the primitive types are declared
//! (`Prim::variance`).
//!
//! Also here: the search for where two types differ in such a refinement,
//! for the note of E1200, and whether an expected type has refinements
//! inside arguments (`Elab::refined_inside`), where `infer_app` unifies the
//! result type of a function with it before checking the arguments.

use super::*;

/// A variance being computed: `None` while no occurrence constrains it.
type Est = HashMap<GName, Vec<Option<Variance>>>;

impl Elab<'_> {
    /// Computes [`Program::variances`] for every data type of the program,
    /// from the types of its constructors as they stand.
    pub(super) fn compute_variances(&mut self) {
        let datas: Vec<(GName, usize)> = (0..self.prog.globals.len())
            .filter_map(|i| match &self.prog.globals[i] {
                Global::Data { nparams, .. } => Some((GName(i as u32), *nparams)),
                _ => None,
            })
            .collect();
        let mut est: Est = datas.iter().map(|(d, n)| (*d, vec![None; *n])).collect();
        // Each data type is looked at with fuel of its own
        // (`data_variances`); the fuel of the item is left as it is, and so
        // is whether it stopped at the stack budget (BUG-0069).
        let saved = (
            self.fuel.get(),
            self.out_of_fuel.get(),
            self.out_of_stack.get(),
        );
        // The least fixpoint: an occurrence through a parameter not yet
        // constrained (a recursive one) constrains nothing yet.
        // The data types whose walk ran out of fuel: invariant, and not
        // walked again (the walk would use the same fuel each time).
        let mut spent = HashSet::new();
        self.iterate_variances(&datas, &mut est, &mut spent);
        // A parameter that nothing constrains is invariant, and so is what
        // goes through it.
        for v in est.values_mut() {
            for x in v.iter_mut().filter(|x| x.is_none()) {
                *x = Some(Variance::Inv);
            }
        }
        self.iterate_variances(&datas, &mut est, &mut spent);
        self.prog.variances = est
            .into_iter()
            .map(|(d, v)| {
                (
                    d,
                    v.into_iter().map(|x| x.unwrap_or(Variance::Inv)).collect(),
                )
            })
            .collect();
        self.fuel.set(saved.0);
        self.out_of_fuel.set(saved.1);
        self.out_of_stack.set(saved.2);
    }

    fn iterate_variances(
        &self,
        datas: &[(GName, usize)],
        est: &mut Est,
        spent: &mut HashSet<GName>,
    ) {
        loop {
            let mut changed = false;
            for (d, n) in datas {
                if spent.contains(d) {
                    continue;
                }
                let found = self.data_variances(*d, *n, est);
                if self.out_of_fuel.get() {
                    spent.insert(*d);
                }
                let old = &est[d];
                let new: Vec<Option<Variance>> =
                    old.iter().zip(&found).map(|(a, b)| join(*a, *b)).collect();
                if new != *old {
                    est.insert(*d, new);
                    changed = true;
                }
            }
            if !changed {
                return;
            }
        }
    }

    /// The variances of the `nparams` parameters of `d` that its type and
    /// constructors show, with `est` for the data types they use.
    /// A walk that ran out of fuel, or stopped at the stack budget, may
    /// have missed occurrences (an alias that did not unfold is
    /// `Val::Error`): its parameters are all invariant (BUG-0127). Each
    /// data type has fuel of its own, so that a costly one does not make
    /// the others invariant.
    fn data_variances(&self, d: GName, nparams: usize, est: &Est) -> Vec<Option<Variance>> {
        let Global::Data { ty, cons, .. } = self.prog.get(d) else {
            return vec![Some(Variance::Inv); nparams];
        };
        self.fuel.set(FUEL);
        self.out_of_fuel.set(false);
        self.out_of_stack.set(false);
        let ev = self.ev();
        let mut w = Walk {
            ev: &ev,
            prog: &self.prog,
            est,
            nparams,
            out: vec![None; nparams],
            unclear: false,
        };
        // The types of the indices, and of the later parameters, may name
        // the parameters (`data Sigma (a : Type) (p : a -> Type)`).
        let mut t = ev.eval(&Vec::new(), ty);
        let mut lvl = 0u32;
        while let Val::Pi(_, _, _, a, c) = ev.whnf(t.clone()) {
            w.occ(&a, lvl, Variance::Inv);
            t = ev.inst(&c, Val::var(lvl));
            lvl += 1;
        }
        for con in cons {
            let Global::Con { ty, .. } = self.prog.get(*con) else {
                w.unclear = true;
                continue;
            };
            let mut t = ev.eval(&Vec::new(), ty);
            let mut lvl = 0u32;
            loop {
                match ev.whnf(t) {
                    // The parameters, then the fields.
                    Val::Pi(_, _, _, a, c) => {
                        if lvl as usize >= nparams {
                            w.occ(&a, lvl, Variance::Co);
                        }
                        t = ev.inst(&c, Val::var(lvl));
                        lvl += 1;
                    }
                    // The result: the parameters as they are, and indices.
                    Val::Data(r, args) if r == d => {
                        for (k, (a, _)) in args.iter().enumerate() {
                            let param = k < nparams
                                && matches!(a, Val::Neutral(Head::Var(l), sp)
                                    if *l as usize == k && sp.is_empty());
                            if !param {
                                w.occ(a, lvl, Variance::Inv);
                            }
                        }
                        break;
                    }
                    _ => {
                        w.unclear = true;
                        break;
                    }
                }
            }
        }
        if w.unclear || self.out_of_fuel.get() {
            return vec![Some(Variance::Inv); nparams];
        }
        w.out
    }
}

/// The occurrences of the parameters (the variables below `nparams`) in a
/// type, with the variance of where they are.
struct Walk<'a, 'p> {
    ev: &'a Ev<'p>,
    prog: &'p Program,
    est: &'a Est,
    nparams: usize,
    out: Vec<Option<Variance>>,
    /// Something whose occurrences are not known (a meta).
    unclear: bool,
}

impl Walk<'_, '_> {
    fn record(&mut self, l: u32, v: Variance) {
        if let Some(x) = self.out.get_mut(l as usize) {
            *x = join(*x, Some(v));
        }
    }

    /// The occurrences in `v`, at `pol`, in a context of `lvl` variables.
    fn occ(&mut self, v: &Val, lvl: u32, pol: Variance) {
        if cirka_diagnostics::stack::exhausted() {
            self.unclear = true;
            return;
        }
        let v = self.ev.unalias(v);
        match v.as_ref() {
            Val::Neutral(Head::Var(l), sp) => {
                if (*l as usize) < self.nparams {
                    self.record(*l, if sp.is_empty() { pol } else { Variance::Inv });
                }
                self.spine(sp, lvl);
            }
            Val::Neutral(Head::Global(g), sp) => {
                let subset = Some(*g) == self.prog.builtins.subset_of;
                match (self.prog.get(*g), sp.as_slice()) {
                    // A refinement: the base keeps its place, and the
                    // predicate is invariant.
                    (_, [Elim::App(a, _), Elim::App(p, _)]) if subset => {
                        self.occ(a, lvl, pol);
                        self.occ(p, lvl, Variance::Inv);
                    }
                    (Global::Prim { prim, .. }, _) if prim.is_type() => {
                        for (k, e) in sp.iter().enumerate() {
                            match e {
                                Elim::App(a, _) => self.occ(a, lvl, pol.then(prim.variance(k))),
                                Elim::Case(env, _) => self.env(env, lvl),
                            }
                        }
                    }
                    _ => self.spine(sp, lvl),
                }
            }
            Val::Neutral(Head::Meta(_), _) => self.unclear = true,
            Val::Data(d, args) => {
                for (k, (a, _)) in args.iter().enumerate() {
                    let v = self.est.get(d).and_then(|v| v.get(k).copied());
                    // An index, or a data type not known: invariant.
                    let v = v.unwrap_or(Some(Variance::Inv));
                    if let Some(v) = v {
                        self.occ(a, lvl, pol.then(v));
                    }
                }
            }
            Val::Pi(_, _, _, a, c) => {
                self.occ(a, lvl, pol.flip());
                let b = self.ev.inst(c, Val::var(lvl));
                self.occ(&b, lvl + 1, pol);
            }
            Val::Lam(_, _, _, _, c) => {
                let b = self.ev.inst(c, Val::var(lvl));
                self.occ(&b, lvl + 1, Variance::Inv);
            }
            Val::Con(_, args) => {
                for a in args {
                    self.occ(a, lvl, Variance::Inv);
                }
            }
            // What an evaluation that ran out of fuel left (BUG-0127):
            // the occurrences in it are not known.
            Val::Error if self.ev.out_of_fuel.get() => self.unclear = true,
            Val::Type | Val::LType | Val::Lit(_) | Val::Error => {}
        }
    }

    /// The arguments of a neutral whose head does not tell their variance.
    fn spine(&mut self, sp: &[Elim], lvl: u32) {
        for e in sp {
            match e {
                Elim::App(a, _) => self.occ(a, lvl, Variance::Inv),
                Elim::Case(env, _) => self.env(env, lvl),
            }
        }
    }

    /// The values a stuck `case` refers to (its alternatives name nothing
    /// else).
    fn env(&mut self, env: &Env, lvl: u32) {
        for v in env.iter() {
            self.occ(v, lvl, Variance::Inv);
        }
    }
}

fn join(a: Option<Variance>, b: Option<Variance>) -> Option<Variance> {
    match (a, b) {
        (None, x) | (x, None) => x,
        (Some(x), Some(y)) if x == y => Some(x),
        _ => Some(Variance::Inv),
    }
}

/// Where two types that differ only in their refinements differ inside
/// the argument of a type former (BUG-0080), for the note of E1200.
#[derive(Clone, Copy, Debug)]
pub(super) struct ArgumentDifference {
    /// The type former whose argument the refinement is inside (for
    /// `Invariant`, the invariant one around it).
    pub former: GName,
    pub kind: ArgumentKind,
    /// For `Added`: the refinement on the expected side is what a type
    /// variable was solved to before the value was checked (`append xs
    /// ws` with `xs : List {d : Int | d /= 0}` and `ws : List Int`).
    pub solved: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ArgumentKind {
    /// Added at a covariant place (`List Int` used as `List {d : Int | d
    /// /= 0}`).
    Added,
    /// Forgotten at a contravariant place (`Pred {d : Int | d /= 0}` used
    /// as `Pred Int`, with `data Pred a = MkPred (a -> Bool)`).
    Forgotten,
    /// Added or forgotten inside an invariant place.
    Invariant,
    /// Two refinements with other predicates.
    Predicates,
}

impl Elab<'_> {
    /// Whether `ty`, at a place of variance `pol`, has a refinement inside
    /// the argument of a data type or a primitive type former at a place
    /// that is not contravariant (`List {d : Int | d /= 0}`, `IO {r : Int |
    /// r > 0}`, `MVar {d : Int | d /= 0}`), outside function types
    /// (BUG-0080). One at a contravariant place (`Pred {d : Int | d /= 0}`,
    /// with `data Pred a = MkPred (a -> Bool)`) does not count: a type
    /// without it may be used there, so no value needs to be checked
    /// against it.
    pub(super) fn refined_inside(&self, ty: &Val, pol: Variance, depth: usize) -> bool {
        if depth > REFINEMENT_DEPTH || cirka_diagnostics::stack::exhausted() {
            return false;
        }
        let ev = self.ev();
        let ty = ev.unalias(ty);
        let inside = |g: GName, k: usize, a: &Val| {
            let v = pol.then(self.prog.variance(g, k));
            let (layers, base) = ev.refinements(a);
            (!layers.is_empty() && v != Variance::Contra)
                || self.refined_inside(&base, v, depth + 1)
        };
        match ty.as_ref() {
            Val::Data(d, args) => args.iter().enumerate().any(|(k, (a, _))| inside(*d, k, a)),
            Val::Neutral(Head::Global(g), sp) if self.prog.is_prim_type(*g) => sp
                .iter()
                .enumerate()
                .any(|(k, e)| matches!(e, Elim::App(a, _) if inside(*g, k, a))),
            _ => false,
        }
    }

    /// The note and help of E1200 for a refinement inside the argument of
    /// a type former ([`Elab::argument_difference`], BUG-0080), worded in
    /// the syntax of the file at `span`.
    pub(super) fn argument_note(
        &self,
        d: Diagnostic,
        diff: ArgumentDifference,
        span: Span,
    ) -> Diagnostic {
        let d = d.with_note(self.difference_note(diff));
        if diff.kind != ArgumentKind::Added {
            return d;
        }
        let f = self.prog.short_name(diff.former).to_string();
        let prim = self.prog.prim_of(diff.former);
        let case = if self.in_v2(span) { "match" } else { "case" };
        let help = if Some(diff.former) == self.prog.builtins.list {
            format!(
                "check the elements one by one: `map` over the list a function whose \
                 result has the refinement, or take the list apart with `{case}`"
            )
        } else if matches!(prim, Some(Prim::IO | Prim::IO1 | Prim::RIO | Prim::Eff)) {
            "check the result: bind it, `x <- m`, and give it back with `pure x`, \
             which checks it against the refinement"
                .to_string()
        } else if prim.is_some() {
            format!("check the values where the `{f}` is made, against the refined type")
        } else {
            format!(
                "check the values inside: take the value apart with `{case}` and build \
                 it again from values checked against the refinement"
            )
        };
        // The first value given for a type variable decides it (`append xs
        // ws` with `xs` refined inside and `ws` not).
        let d = if diff.solved {
            d.with_note(
                "the refined type there is what a type variable was solved to before this \
                 value was checked: by an earlier value, or by the type that the result is \
                 used at",
            )
            .with_help(
                "if the refinement is not wanted there, give the refined value a type without \
                 it, `(e : T)`, or give first the value without it",
            )
        } else {
            d
        };
        d.with_help(help)
    }

    /// The note of E1200 for a refinement inside the argument of a type
    /// former ([`ArgumentDifference`]): added at a covariant place,
    /// forgotten at a contravariant one, different inside an invariant one,
    /// or with another predicate (BUG-0080).
    fn difference_note(&self, diff: ArgumentDifference) -> String {
        let f = self.prog.short_name(diff.former);
        match diff.kind {
            ArgumentKind::Added => {
                let prim = self.prog.prim_of(diff.former);
                let what = if Some(diff.former) == self.prog.builtins.list
                    || prim == Some(Prim::Array)
                {
                    "the elements"
                } else if matches!(
                    prim,
                    Some(Prim::IO | Prim::IO1 | Prim::RIO | Prim::Eff | Prim::Lazy | Prim::Thread)
                ) {
                    "the result"
                } else {
                    "the values inside"
                };
                format!(
                    "a refinement inside the argument of `{f}` cannot be added without \
                     checking {what}"
                )
            }
            ArgumentKind::Forgotten => format!(
                "`{f}` takes in values of its argument (it is contravariant there): a \
                 refinement inside the argument cannot be forgotten"
            ),
            ArgumentKind::Invariant => format!(
                "`{f}` is invariant in its argument (values of it may go both in and out): \
                 the refinements inside the argument must be the same"
            ),
            ArgumentKind::Predicates => format!(
                "the refinements inside the argument of `{f}` must have the same predicate \
                 (one that implies the other is not taken for it)"
            ),
        }
    }

    /// The note and help of E1200 for the annotation of a lambda's
    /// parameter that differs in a refinement inside the argument of a
    /// type former from the type `ds` that the parameter has where the
    /// lambda is used (`check_lam`, BUG-0080), whose values the callers
    /// give.
    pub(super) fn annotation_note(
        &self,
        d: Diagnostic,
        diff: ArgumentDifference,
        ds: &str,
    ) -> Diagnostic {
        let note = match diff.kind {
            ArgumentKind::Added => format!(
                "the annotation adds a refinement inside the argument of `{}`, which the \
                 values given to the lambda are not checked against",
                self.prog.short_name(diff.former)
            ),
            _ => self.difference_note(diff),
        };
        d.with_note(note).with_help(format!(
            "annotate the parameter with `{ds}`, the type that it has where the lambda is used"
        ))
    }

    /// Where `expected` and `actual` differ in a refinement inside the
    /// argument of a type former ([`ArgumentDifference`]), searched as
    /// `Ev::sub` compares them: the parameters of function types the
    /// other way round, the arguments of type formers by their variance.
    /// The refinements of the parameters and results of function types
    /// themselves are skipped (FEAT-0306 has its own note for them).
    pub(super) fn argument_difference(
        &self,
        lvl: u32,
        expected: &Val,
        actual: &Val,
    ) -> Option<ArgumentDifference> {
        self.arg_diff(lvl, expected, actual, Place::Top, 0)
    }

    fn arg_diff(
        &self,
        lvl: u32,
        e: &Val,
        a: &Val,
        place: Place,
        depth: usize,
    ) -> Option<ArgumentDifference> {
        if depth > REFINEMENT_DEPTH || cirka_diagnostics::stack::exhausted() {
            return None;
        }
        let ev = self.ev();
        // A meta here, solved (a refined type is not an unsolved meta).
        let solved = matches!(e, Val::Neutral(Head::Meta(_), _));
        let (e, a) = (ev.unalias(e).into_owned(), ev.unalias(a).into_owned());
        let meta = |v: &Val| matches!(v, Val::Neutral(Head::Meta(_), _) | Val::Error);
        let (e, a) = match place {
            // The refinements of the parameters and results of function
            // types, and of the whole type, are not inside an argument.
            Place::Top => (ev.refinements(&e).1, ev.refinements(&a).1),
            Place::Arg {
                former,
                own,
                invariant,
            } => {
                let found = |kind| {
                    Some(match invariant {
                        Some(g) => ArgumentDifference {
                            former: g,
                            kind: ArgumentKind::Invariant,
                            solved: false,
                        },
                        None => ArgumentDifference {
                            former,
                            kind,
                            solved: solved && kind == ArgumentKind::Added,
                        },
                    })
                };
                match (ev.refinement(&e), ev.refinement(&a)) {
                    (Some((eb, p)), Some((ab, q))) => {
                        if !term_eq(&ev.quote(lvl, &p), &ev.quote(lvl, &q)) {
                            return found(ArgumentKind::Predicates);
                        }
                        return self.arg_diff(lvl, &eb, &ab, place, depth + 1);
                    }
                    (Some(_), None) if meta(&a) => return None,
                    (None, Some(_)) if meta(&e) => return None,
                    (Some(_), None) => {
                        return found(match own {
                            Variance::Contra => ArgumentKind::Forgotten,
                            _ => ArgumentKind::Added,
                        });
                    }
                    (None, Some((ab, _))) => {
                        if invariant.is_some() {
                            return found(ArgumentKind::Invariant);
                        }
                        return self.arg_diff(lvl, &e, &ab, place, depth + 1);
                    }
                    (None, None) => (e, a),
                }
            }
        };
        let invariant = match place {
            Place::Arg { invariant, .. } => invariant,
            Place::Top => None,
        };
        // The arguments of the same type former, each as `Ev::sub_arg`
        // compares it: the other way round at a contravariant place.
        let args = |g: GName, xs: Vec<Val>, ys: Vec<Val>| {
            xs.iter().zip(&ys).enumerate().find_map(|(k, (x, y))| {
                let own = self.prog.variance(g, k);
                let place = Place::Arg {
                    former: g,
                    own,
                    invariant: invariant.or((own == Variance::Inv).then_some(g)),
                };
                match own {
                    Variance::Contra => self.arg_diff(lvl, y, x, place, depth + 1),
                    _ => self.arg_diff(lvl, x, y, place, depth + 1),
                }
            })
        };
        let apps = |sp: &[Elim]| -> Option<Vec<Val>> {
            sp.iter()
                .map(|e| match e {
                    Elim::App(x, _) => Some(x.clone()),
                    Elim::Case(..) => None,
                })
                .collect()
        };
        match (&e, &a) {
            (Val::Data(d1, xs), Val::Data(d2, ys)) if d1 == d2 && xs.len() == ys.len() => args(
                *d1,
                xs.iter().map(|(x, _)| x.clone()).collect(),
                ys.iter().map(|(y, _)| y.clone()).collect(),
            ),
            (Val::Neutral(Head::Global(g1), s1), Val::Neutral(Head::Global(g2), s2))
                if g1 == g2 && self.prog.is_prim_type(*g1) && s1.len() == s2.len() =>
            {
                args(*g1, apps(s1)?, apps(s2)?)
            }
            (Val::Pi(_, _, _, d1, c1), Val::Pi(_, _, _, d2, c2)) => {
                // A parameter: what the callers give is the actual one.
                let top = match invariant {
                    None => Place::Top,
                    // Inside an invariant place, every refinement must be
                    // the same.
                    Some(_) => place,
                };
                self.arg_diff(lvl, d2, d1, top, depth + 1).or_else(|| {
                    let x = Val::var(lvl);
                    self.arg_diff(
                        lvl + 1,
                        &ev.inst(c1, x.clone()),
                        &ev.inst(c2, x),
                        top,
                        depth + 1,
                    )
                })
            }
            // A constructor at the type level (in an index), whose
            // arguments the unifier compares exactly.
            (Val::Con(c1, xs), Val::Con(c2, ys)) if c1 == c2 && xs.len() == ys.len() => {
                let Place::Arg { former, .. } = place else {
                    return None;
                };
                let place = Place::Arg {
                    former,
                    own: Variance::Inv,
                    invariant: invariant.or(Some(former)),
                };
                xs.iter()
                    .zip(ys)
                    .find_map(|(x, y)| self.arg_diff(lvl, x, y, place, depth + 1))
            }
            _ => None,
        }
    }
}

/// Where [`Elab::arg_diff`] is.
#[derive(Clone, Copy)]
enum Place {
    /// The whole type, or the parameter or result of a function type.
    Top,
    /// Inside the argument of `former`, whose own variance there is
    /// `own`, inside the argument of the invariant type former
    /// `invariant`, if any.
    Arg {
        former: GName,
        own: Variance,
        invariant: Option<GName>,
    },
}
