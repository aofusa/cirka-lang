//! Refinements never choose instances (BUG-0114). Instance search compares
//! the base types of a goal and of the heads of the implementations (`whnf`
//! makes `subsetOf a p` the base `a`): an `impl` for `{d : Int | d /= 0}`
//! would be chosen for every `Int`, its methods assuming a refinement that
//! nothing checks, and a constraint on a refined type would be met by an
//! instance for the base type, whose methods make values that are not
//! checked against the refinement. For v0.1.0, a refinement (written
//! directly, through a type alias, inside an argument, `List {d : Int | d
//! /= 0}`, or in the body of a function on types given as an argument,
//! `Wrap nzOf`, which a constraint of an `impl` may apply) is rejected
//! (E1263) in every type that chooses an instance:
//! the head and the constraints of an `impl`, a constraint written in a
//! type (`C t =>`, `[C t]`, `Has e es`), a supertrait. So is a refinement
//! in the type of a variable of an `impl` (`impl[many n : {x : Int | x >
//! 0}] Width (Tagged n a)`, BUG-0121): the value of the variable is
//! matched from the type that the instance is chosen for, and never checked
//! against the refinement, which the methods would assume. The goals of
//! instance search are then without refinements: the types that the
//! constraints of a function are about are base-only metas where it is
//! applied (`Metas::base_only`, BUG-0081), and a goal that still has one (a
//! type given explicitly, or the type of a literal) is rejected the same
//! way, where an instance for the base type would be chosen (a goal that
//! no instance meets is reported as not met). `Send` is not chosen by an
//! instance (it follows from the structure of the type) and has no
//! methods: its argument may be refined. Matching instances by their
//! refinements is left for later.

use super::*;

/// Where a type that chooses an instance is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum InstanceSite {
    /// The head of an `impl`.
    ImplHead,
    /// A constraint of an `impl`.
    ImplContext,
    /// The type of a variable of an `impl` (BUG-0121): the whole type, not
    /// the arguments of a trait.
    ImplVar,
    /// A constraint written in a type (`C t =>`, `[C t]`, an implicit
    /// parameter whose type is a trait).
    Constraint,
    /// A supertrait of a trait.
    Supertrait,
    /// The type of an implicit parameter that is not a constraint
    /// (BUG-0117), which chooses no instance but is recorded with them to
    /// be looked at when its metas are solved: its argument is found by
    /// unification, and only the refinements of the whole type are checked
    /// where it is ([`Elab::insert_implicits`]). A refinement inside it
    /// (`{g : Int -> {r : Int | r > 0}}`, `{xs : List {d : Int | d /= 0}}`)
    /// would not be checked, but assumed in the body: E1264.
    ImplicitParam,
}

/// What has a refinement in an E1263 ([`Elab::refined_instance_error`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refined {
    /// An argument of a trait other than `Has`.
    TraitArg,
    /// An argument of `Has`: an effect, whose handler is found by its base
    /// type.
    Effect,
    /// The type of a variable of an `impl`.
    ImplVar,
}

/// A type that chooses an instance, checked for refinements once the type
/// aliases are known ([`Elab::check_instance_types`]).
pub(super) struct InstanceType {
    cx: Cxt,
    ty: Val,
    span: Span,
    /// The globals that the type is written with, and where.
    uses: Vec<(GName, Span)>,
    site: InstanceSite,
}

/// The number of arguments that `t`, a global applied to implicit
/// arguments only, applies it to (see [`Pending::written`]): the index of
/// the next parameter of its type.
pub(super) fn implicit_position(t: &Term) -> Option<u32> {
    let mut h = t;
    let mut n = 0;
    while let Term::App(f, _, icit) = h {
        if *icit != Icit::Impl {
            return None;
        }
        h = f;
        n += 1;
    }
    matches!(h, Term::Global(_)).then_some(n)
}

impl Elab<'_> {
    /// Records `ty`, written as `e` in the context `cx`, a type that
    /// chooses an instance at `site`.
    pub(super) fn record_instance_type(
        &self,
        cx: &Cxt,
        ty: &Val,
        e: &rast::Expr,
        site: InstanceSite,
    ) {
        let mut uses = Vec::new();
        rast::global_uses_in_expr(e, &mut |g, s| uses.push((g, s)));
        self.instance_types.borrow_mut().push(InstanceType {
            cx: cx.clone(),
            ty: ty.clone(),
            span: e.span,
            uses,
            site,
        });
    }

    /// The trait of `ty`, a type that chooses an instance at level `lvl`,
    /// and the first of its arguments that has a refinement. Never `Send`,
    /// which follows from the structure of the type (spec-v0.0.5.md §1.1):
    /// no instance is chosen, and it has no methods.
    fn refined_arg(&self, lvl: u32, ty: &Val) -> Option<(GName, Val)> {
        let Val::Data(tr, args) = self.whnf(ty) else {
            return None;
        };
        if !self.prog.traits.contains_key(&tr) || Some(tr) == self.prog.builtins.send_trait {
            return None;
        }
        let ev = self.ev();
        let (arg, _) = args.iter().find(|(a, _)| ev.refined_anywhere(lvl, a))?;
        Some((tr, arg.clone()))
    }

    /// Whether `v` has an error inside (a predicate that could not be
    /// elaborated, E1121): what it chooses is not reported again.
    fn has_error(&self, cx: &Cxt, v: &Val) -> bool {
        term_any(&self.quote(cx, v), &mut |t| matches!(t, Term::Error))
    }

    /// Whether the parameter `k` of the type of the global `g` is a
    /// constraint with a refinement in it as written (its earlier
    /// parameters variables), which [`Elab::check_instance_types`] reports
    /// where it is written: the type of `g` is elaborated from a signature,
    /// a constructor, a method or an alias, whose constraints are recorded
    /// ([`Elab::record_instance_type`]).
    fn refined_param(&self, g: GName, k: u32) -> bool {
        let Some(mut v) = self.global_type(g) else {
            return false;
        };
        let ev = self.ev();
        for l in 0..k {
            match ev.whnf(v) {
                Val::Pi(_, _, _, _, c) => v = ev.inst(&c, Val::var(l)),
                _ => return false,
            }
        }
        match ev.whnf(v) {
            Val::Pi(_, _, Icit::Impl, dom, _) => self.refined_arg(k, &dom).is_some(),
            _ => false,
        }
    }

    /// E1263 for each recorded type that chooses an instance with a
    /// refinement in an argument of its trait. Done when the bodies are
    /// elaborated: a type alias with a lower-case name (`nz : Type`, `fn
    /// nz() -> Type` in the v2 syntax) is known only then. Each type is
    /// looked at with the fuel of an item (the last body may have used up
    /// most of it): one that runs out of it is E1220, not a type without
    /// refinements.
    pub(super) fn check_instance_types(&self) {
        let mut sites = std::mem::take(&mut *self.instance_types.borrow_mut());
        // In the order of the source, each once (the type of a refined
        // constructor is elaborated twice, `refined_cons`).
        sites.sort_by_key(|s| (s.span.file, s.span.start, s.span.end));
        sites.dedup_by(|a, b| a.span == b.span && a.site == b.site);
        // The fuel is reset below: a run-out of the last body that nothing
        // reported is reported first, and each type reports its own
        // (BUG-0127).
        self.end_fuel();
        for s in sites {
            self.fuel.set(FUEL);
            self.out_of_fuel.set(false);
            // A cut of the type before is not this one's (BUG-0069).
            self.out_of_stack.set(false);
            self.fuel_span.set(None);
            self.check_instance_type(&s);
            self.check_fuel(s.span);
        }
    }

    /// E1263 for the recorded type `s` ([`Elab::check_instance_types`]).
    fn check_instance_type(&self, s: &InstanceType) {
        if s.site == InstanceSite::ImplicitParam {
            self.check_implicit_param(s);
            return;
        }
        let (kind, arg) = match s.site {
            InstanceSite::ImplVar => {
                if !self.ev().refined_anywhere(s.cx.lvl(), &s.ty) {
                    return;
                }
                (Refined::ImplVar, s.ty.clone())
            }
            _ => match self.refined_arg(s.cx.lvl(), &s.ty) {
                Some((tr, arg)) => (self.refined_kind(tr), arg),
                None => return,
            },
        };
        if self.has_error(&s.cx, &arg) {
            return;
        }
        // The refinement as it is written, or else the whole type.
        let ev = self.ev();
        let at = s
            .uses
            .iter()
            .find(|(g, _)| ev.gives_refinement(*g))
            .map_or(s.span, |(_, at)| *at);
        let what = match s.site {
            InstanceSite::ImplHead => "a refinement in the head of an `impl`",
            InstanceSite::ImplContext => "a refinement in a constraint of an `impl`",
            InstanceSite::ImplVar => "a refinement in the type of a variable of an `impl`",
            InstanceSite::Constraint if kind == Refined::Effect => {
                "a refinement in a `Has` constraint"
            }
            InstanceSite::Constraint => "a refinement in a constraint",
            InstanceSite::Supertrait => "a refinement in a supertrait",
            InstanceSite::ImplicitParam => "a refinement in the type of an implicit parameter",
        };
        self.report(self.refined_instance_error(&s.cx, kind, &arg, at, what, false));
    }

    /// E1264 for the type of an implicit parameter with a refinement
    /// inside it, under the refinements of the whole type (BUG-0117).
    fn check_implicit_param(&self, s: &InstanceType) {
        let ev = self.ev();
        let lvl = s.cx.lvl();
        let (_, base) = ev.refinements(&s.ty);
        if !ev.refined_anywhere(lvl, &base) || self.has_error(&s.cx, &base) {
            return;
        }
        let at = s
            .uses
            .iter()
            .find(|(g, _)| ev.gives_refinement(*g))
            .map_or(s.span, |(_, at)| *at);
        let refined = match ev.first_refinement(&base) {
            Some(l) => format!("the refinement `{}`", self.show(at, &s.cx, &l)),
            None => format!("the refinements in `{}`", self.show(at, &s.cx, &base)),
        };
        let explicit = if self.in_v2(at) {
            "make the parameter explicit (in the parentheses of `fn`)"
        } else {
            "make the parameter explicit (`(x : …) ->`)"
        };
        self.report(
            Diagnostic::error(
                "a refinement inside the type of an implicit parameter is not checked",
            )
            .with_code("E1264")
            .with_label(at, "a refinement inside the type of an implicit parameter")
            .with_note(format!(
                "an implicit argument is found by unification, where only the refinements of \
                     its whole type are checked: {refined} would not be"
            ))
            .with_help(format!(
                "{explicit}: an explicit argument is checked against its type where it is given"
            )),
        );
    }

    /// What an argument of the trait `tr` with a refinement is.
    fn refined_kind(&self, tr: GName) -> Refined {
        if Some(tr) == self.prog.builtins.has_trait {
            Refined::Effect
        } else {
            Refined::TraitArg
        }
    }

    /// Whether `goal`, the goal of instance search at `span`, for which an
    /// instance of the base type was found, has a refinement in an argument
    /// of its trait, which is then E1263: a type given as an explicit
    /// argument (`f {d : Int | d /= 0}` with `f : (t : Type) -> C t => …`),
    /// one that a meta was solved to before the constraint was met (`g ys`
    /// with `g : (x : a) -> C a => …`), or the type of a literal. A
    /// refinement written in the constraint, the parameter `k` of the type
    /// of the global `g` applied here to implicit arguments only (`written`
    /// = `Some((g, k))`, [`Pending::written`]), is reported where it is
    /// written, not at each use.
    pub(super) fn refined_goal(
        &self,
        cx: &Cxt,
        goal: &Val,
        span: Span,
        written: Option<(GName, u32)>,
    ) -> bool {
        let Some((tr, arg)) = self.refined_arg(cx.lvl(), goal) else {
            return false;
        };
        if self.has_error(cx, &arg) || written.is_some_and(|(g, k)| self.refined_param(g, k)) {
            return true;
        }
        let what = format!(
            "the instance for `{}` is chosen here",
            self.show(span, cx, goal)
        );
        let kind = self.refined_kind(tr);
        self.report(self.refined_instance_error(cx, kind, &arg, span, &what, true));
        true
    }

    /// E1263: `arg`, an argument of a trait in a type that chooses an
    /// instance, or the type of a variable of an `impl` (as `kind` says),
    /// has a refinement; the label at `at` says `what`. Where the
    /// instance is chosen (`use_site`), the type to use instead is said;
    /// where the type is written, the type to write and where to check the
    /// refinement, worded in the syntax of the file at `at`.
    fn refined_instance_error(
        &self,
        cx: &Cxt,
        kind: Refined,
        arg: &Val,
        at: Span,
        what: &str,
        use_site: bool,
    ) -> Diagnostic {
        let ev = self.ev();
        let lvl = cx.lvl();
        let layer = ev.first_refinement(arg);
        // The refinement itself, or else the type that has it inside a
        // function type, a lambda or a stuck match (`Wrap nzOf`).
        let refined = match &layer {
            Some(l) => format!("the refinement `{}`", self.show(at, cx, l)),
            None => format!("the refinements in `{}`", self.show(at, cx, arg)),
        };
        let base = layer
            .as_ref()
            .and_then(|l| ev.strip_refinements(lvl, l, true))
            .map(|b| self.show(at, cx, &b));
        let chosen = if kind == Refined::Effect {
            "the handler of an effect is found by its base type"
        } else {
            "instances are chosen by base types"
        };
        // The value of a variable of an `impl` is not made: it is matched
        // from the type that the instance is chosen for.
        let made = if kind == Refined::ImplVar {
            ""
        } else {
            " or where the values are made"
        };
        let fix = if kind == Refined::Effect {
            "check the refinement where the values of the effect are used (with `if`)".to_string()
        } else if self.in_v2(at) {
            format!(
                "check the refinement in the methods (with `if`, or by calling a function that \
                 `requires` it){made}"
            )
        } else {
            format!(
                "check the refinement in the methods (with `if`, or by calling a function whose \
                 parameter has the refined type){made}"
            )
        };
        let write = match base {
            Some(b) => format!("write the base type `{b}` here"),
            None => "write the type without its refinements here".to_string(),
        };
        let help = if use_site {
            let instead = match ev.strip_refinements(lvl, arg, true) {
                Some(b) => format!(
                    "use `{}` instead of `{}` here",
                    self.show(at, cx, &b),
                    self.show(at, cx, arg)
                ),
                None => "use a type without refinements here".to_string(),
            };
            format!("{instead}, and check the refinement where it is needed (with `if`)")
        } else {
            format!("{write}, and {fix}")
        };
        Diagnostic::error("a refined type cannot choose an instance")
            .with_code("E1263")
            .with_label(at, what)
            .with_note(format!("{chosen}: {refined} would not be checked"))
            .with_help(help)
    }
}
