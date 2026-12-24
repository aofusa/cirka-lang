//! Refinement types (spec-v0.0.4.md §3): every value checked against
//! `{x : A | p}` (marked `primRefine` by elaboration) must satisfy `p`.
//! An obligation is discharged by evaluation when `p` reduces to `True`,
//! and otherwise by Z3, under what the path to the value has learnt (the
//! matched constructors and literals, the conditions of `if`), the
//! refinements of the binders in scope and of the results of the
//! functions it calls.
//!
//! A precondition (`requires` in the v2 syntax, 12-cirkalang.md §9.1) is
//! an erased implicit parameter of type `{u : () | p}`: each application
//! that reaches it proves `p` the same way, and the function's body
//! assumes it.

use crate::measure::{Tr, smt_names, strip_refine};
use crate::walk::{Facts, Obligation};
use crate::{Contracts, Place};
use cirka_diagnostics::Diagnostic;
use cirka_smt::{Expr, Outcome, Query, Solver};
use cirkalang_elab::eval::Ev;
use cirkalang_elab::tt::*;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Does the term mark a value checked against a refinement?
pub fn mentions_refine(t: &Term, refine: GName) -> bool {
    match t {
        Term::Global(g) => *g == refine,
        Term::App(f, a, _) => mentions_refine(f, refine) || mentions_refine(a, refine),
        Term::Lam(_, _, _, _, b) => mentions_refine(b, refine),
        Term::Let(_, _, _, v, b) => mentions_refine(v, refine) || mentions_refine(b, refine),
        Term::Case(c) => {
            mentions_refine(&c.scrut, refine)
                || c.alts.iter().any(|a| match a {
                    Alt::Con { body, .. } | Alt::Lit { body, .. } => mentions_refine(body, refine),
                })
                || c.default
                    .as_ref()
                    .is_some_and(|d| mentions_refine(d, refine))
        }
        _ => false,
    }
}

/// How an obligation that is not proved stands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Verdict {
    /// It evaluates to `False` (whatever the path): an error also with
    /// `--contracts=check`.
    Refuted,
    /// Z3 found a counterexample, or there is no Z3.
    Unproved,
    /// Z3 did not decide it (W0503).
    Undecided,
}

/// What the diagnostics of an obligation say.
#[derive(Clone, Copy)]
enum Says {
    DoesNotHold,
    CannotVerify,
    CannotProve,
    NotDecided,
}

/// What an obligation is about.
#[derive(Clone, Copy)]
enum About<'a> {
    /// A value checked against a refinement.
    Refinement,
    /// The precondition of an application (FEAT-0305), with the name of
    /// the function when it is known ([`RefineSite::callee`]).
    Precondition(Option<&'a str>),
    /// A refinement that a function value must meet where it is used at a
    /// function type without it ([`RefineSite::coerced`]).
    Coerced(&'a Coerced),
}

/// The function of a coerced refinement, in a diagnostic.
fn coerced_fn(c: &Coerced) -> String {
    match &c.function {
        CoercedFn::Global(f) => format!("`{f}`"),
        CoercedFn::Lambda => "this lambda".into(),
        CoercedFn::Value => "this function".into(),
    }
}

/// What an obligation is about, and its predicate.
struct Subject<'a> {
    about: About<'a>,
    /// The predicate as source-like text, in [`Subject::notation`]. Its
    /// run-time check prints it too ([`Subject::violated`]): a check in a
    /// file in the v2 syntax prints it in the v2 notation.
    shown: String,
    /// The notation of the syntax of the obligation's file (open item 34
    /// of 12-cirkalang.md §9.1): its terms are printed in it, and its help
    /// is worded in that syntax (FEAT-0306).
    notation: Notation,
}

impl Subject<'_> {
    /// The refinement `p`, the precondition `p`, or the precondition of
    /// `f` (then with `p` after the verb).
    fn name(&self) -> (String, String) {
        match self.about {
            About::Refinement => (format!("the refinement `{}`", self.shown), String::new()),
            About::Precondition(None) => {
                (format!("the precondition `{}`", self.shown), String::new())
            }
            About::Precondition(Some(f)) => (
                format!("the precondition of `{f}`"),
                format!(": `{}`", self.shown),
            ),
            About::Coerced(c) => {
                let f = coerced_fn(c);
                let what = match &c.param {
                    _ if c.nested => format!("the refinement in the type of {f}"),
                    _ if c.result => format!("the refinement of the result of {f}"),
                    Some(x) => format!("the refinement of the parameter `{x}` of {f}"),
                    None => format!("the refinement of a parameter of {f}"),
                };
                (what, format!(": `{}`", self.shown))
            }
        }
    }

    fn says(&self, what: Says) -> String {
        let (subject, tail) = self.name();
        match what {
            Says::DoesNotHold => format!("{subject} does not hold{tail}"),
            Says::CannotVerify => format!("cannot verify {subject}{tail}"),
            Says::CannotProve => format!("cannot prove {subject}{tail}"),
            Says::NotDecided => format!("{subject} was not decided{tail}"),
        }
    }

    /// E0501: its run-time check would use `x`, an erased variable.
    fn not_at_run_time(&self, x: &str) -> Diagnostic {
        self.not_checked(&format!("it uses the erased `{x}`"))
    }

    /// E0501: its check never runs where it is (BUG-0075): the value is
    /// erased (`top`), or it is in a predicate that is not checked at run
    /// time.
    fn never_checked(&self, top: bool) -> Diagnostic {
        self.not_checked(match self.about {
            _ if !top => "it is in a predicate that is not checked at run time",
            About::Precondition(_) => "the application is erased",
            _ => "the value is erased",
        })
    }

    /// E0501: it cannot be checked at run time, because of `why`.
    fn not_checked(&self, why: &str) -> Diagnostic {
        let (what, tail) = self.name();
        let d = Diagnostic::error(format!("{what} cannot be checked at run time: {why}"))
            .with_code("E0501");
        match self.about {
            _ if tail.is_empty() => d,
            About::Coerced(_) => d.with_note(format!("the refinement is `{}`", self.shown)),
            _ => d.with_note(format!("the precondition is `{}`", self.shown)),
        }
    }

    /// What a diagnostic about a coerced refinement adds: how the value is
    /// used, and the help.
    fn coerced(&self, d: Diagnostic, help: bool) -> Diagnostic {
        let About::Coerced(c) = self.about else {
            return d;
        };
        let t = &c.used_as;
        let d = d.with_note(if c.nested {
            format!("it is used as a value of type `{t}`, where this refinement is not known")
        } else if c.result {
            format!("it is used as a value of type `{t}`, whose result must have this refinement")
        } else {
            format!(
                "it is used as a value of type `{t}`, whose parameter does not have this refinement"
            )
        });
        if !help {
            return d;
        }
        // The function that checks its argument, as a lambda, when the
        // refinement names the parameter.
        let lambda = match &c.param {
            Some(x)
                if !c.result
                    && !c.nested
                    && self.shown.chars().count() <= 40
                    && self
                        .shown
                        .split(|ch: char| !(ch.is_alphanumeric() || ch == '_' || ch == '\''))
                        .any(|w| w == x) =>
            {
                Some(if self.notation == Notation::V2 {
                    format!("`\\{x} => if ({}) {{ … }} else {{ … }}`", self.shown)
                } else {
                    format!("`\\{x} => if {} then … else …`", self.shown)
                })
            }
            _ => None,
        };
        d.with_help(match lambda {
            _ if c.result => "give the function a result type with this refinement, or pass a \
                              function that checks its result"
                .to_string(),
            Some(l) => format!(
                "pass a function that checks its argument and handles the values without this \
                 refinement, {l}, or give this refinement to the type of the values it is \
                 applied to"
            ),
            None => "pass a function that checks its argument and handles the values without \
                     this refinement, or give this refinement to the type of the values it is \
                     applied to"
                .to_string(),
        })
    }

    /// The message of its run-time check in the definition `def`: the
    /// predicate in the notation of the syntax of its file, as in its
    /// diagnostics (open item 34 of 12-cirkalang.md §9.1), so a check in a
    /// file in the v2 syntax prints `if (s) { a /= 0 } else { True }` where
    /// the legacy one prints `if s then a /= 0 else True`.
    fn violated(&self, def: &str) -> String {
        match self.about {
            About::Refinement => format!("contract violated in `{def}`: {}", self.shown),
            About::Precondition(None) => {
                format!("contract violated in `{def}`: precondition: {}", self.shown)
            }
            About::Precondition(Some(f)) => format!(
                "contract violated in `{def}`: precondition of `{f}`: {}",
                self.shown
            ),
            About::Coerced(c) => {
                let f = match &c.function {
                    CoercedFn::Global(f) => format!("`{f}`"),
                    CoercedFn::Lambda => "a lambda".into(),
                    CoercedFn::Value => "a function value".into(),
                };
                let what = match &c.param {
                    _ if c.nested => format!("refinement in the type of {f}"),
                    _ if c.result => format!("result of {f}"),
                    Some(x) => format!("parameter `{x}` of {f}"),
                    None => format!("a parameter of {f}"),
                };
                format!("contract violated in `{def}`: {what}: {}", self.shown)
            }
        }
    }
}

/// Checks the obligations of one definition. With `--contracts=check`,
/// those that are not proved (but not known to be false) are checked at
/// run time instead: they are added to `unproved` with a warning, each
/// with the place of its mark ([`Place`]).
pub fn check(
    ev: &Ev,
    solver: Option<&Solver>,
    prog: &Program,
    facts: &Facts,
    mode: Contracts,
    diags: &mut Vec<Diagnostic>,
    unproved: &mut Vec<(Place, String)>,
) {
    let names = smt_names(facts);
    let cx = Context {
        ev,
        solver,
        prog,
        facts,
        names: &names,
    };
    // The places of the checks that run. A mark in the predicate of another
    // (`requires (g m x > 0)`, where `g` has a precondition) is checked
    // at run time only where that predicate is: its site, made where the
    // predicate is written, is shared by every use of the predicate, so
    // where it runs is decided by its place, not by its site. (Its
    // obligation follows its parent's: the walk records the parent first.)
    let mut running: HashSet<Place> = HashSet::new();
    for ob in &facts.obligations {
        let Some(site) = prog.refine_sites.get(ob.site) else {
            continue;
        };
        let place: Place = ob.path.iter().copied().chain([ob.site]).collect();
        // The outermost mark: its check holds this one, in its definition.
        let outer = ob
            .path
            .first()
            .and_then(|s| prog.refine_sites.get(*s))
            .unwrap_or(site);
        // A check runs when its mark is in code that runs (an erased
        // argument of an application that runs is checked before it,
        // `RefineSite::hoist`), or in the predicate of a check that runs:
        // not in a type, an erased `let` or inside an erased argument,
        // where it is dropped with the value (BUG-0075).
        let runs = if ob.path.is_empty() {
            !site.erased
        } else {
            running.contains(&ob.path)
        };
        // The value is computed where it is checked (code that runs, not
        // an erased argument, which is computed only when it is checked):
        // the calls of functions given as arguments in it are made, and
        // their results have the refinements of their types (open item
        // 29).
        let computed = ob.path.is_empty() && !site.erased && !site.hoist;
        // The diagnostics are at the site: its terms are printed in the
        // notation of its file (open item 34 of 12-cirkalang.md §9.1), as
        // is the message of its run-time check.
        let notation = prog.notation_of(site.span.file);
        let subject = Subject {
            about: if let Some(c) = &site.coerced {
                About::Coerced(c)
            } else if site.precondition {
                About::Precondition(site.callee.as_deref())
            } else {
                About::Refinement
            },
            shown: show(
                ev,
                facts,
                &ev.apply(ob.pred.clone(), ob.val.clone(), Icit::Expl),
                notation,
            ),
            notation,
        };
        let Some((verdict, d)) = obligation(cx, ob, &subject, computed) else {
            continue;
        };
        let at = |d: Diagnostic| d.with_label(site.span, format!("in `{}`", site.def));
        // Where the check of a mark in a predicate runs.
        let held = |d: Diagnostic, what: &str| {
            if ob.path.is_empty() || !runs {
                d
            } else {
                d.with_secondary(outer.span, format!("{what} here, in `{}`", outer.def))
            }
        };
        // Undecided (W0503): checked at run time even with `verify`, so that
        // what relies on the refinement stays safe.
        let undecided = verdict == Verdict::Undecided;
        if !(undecided || mode == Contracts::Check && verdict != Verdict::Refuted) {
            diags.push(at(d));
            continue;
        }
        // Where the check never runs, it is not checked at run time either
        // (BUG-0075; before, W0507 said it was).
        if !runs {
            let mut e = at(subject.never_checked(ob.path.is_empty()));
            for n in &d.notes {
                e = e.with_note(n.clone());
            }
            let why = if ob.path.is_empty() {
                "an erased value is not computed at run time"
            } else {
                "the predicate it is in is not computed at run time"
            };
            diags.push(e.with_help(format!(
                "prove it: add a condition (`if`), or require it of the caller (`requires`); \
                 {why}, so it cannot be checked then"
            )));
            continue;
        }
        // A run-time check is code, which cannot use an erased variable
        // (spec-v0.0.4.md §4.3).
        if let Some(x) = &ob.erased_use {
            // Why it is not proved.
            let mut e = at(subject.not_at_run_time(&x.name));
            for n in &d.notes {
                e = e.with_note(n.clone());
            }
            // A variable of an `impl` is passed at run time where the
            // `impl` declares it so (open item 19 of 12-cirkalang.md §9.1).
            let help = match &x.decl {
                Some(decl) => format!(
                    "prove it (with a condition `if` or `requires`), or pass `{}` at run time: {decl}",
                    x.name
                ),
                None => "prove it (with a condition `if` or `requires`), or compute what it uses at run time: an erased variable does not exist then".to_string(),
            };
            diags.push(held(e, "it would be checked").with_help(help));
            continue;
        }
        unproved.push((place.clone(), subject.violated(&outer.def)));
        running.insert(place);
        if undecided {
            diags.push(held(at(d), "checked at run time"));
        } else {
            diags.push(held(
                at(
                    Diagnostic::warning(format!("checked at run time: {}", d.message))
                        .with_code("W0507"),
                ),
                "checked",
            ));
        }
    }
}

/// Replaces the marks `primRefine {a} p site e` at the given places by
/// `checkContract {a} p msg e`. An erased argument of an application (a
/// precondition, or a value checked against the refinement of an erased
/// parameter, [`RefineSite::hoist`]) is dropped by lowering: its check
/// runs before the application, as `let pre$ = checkContract {a} p msg e
/// in h … {e} …` (a strict `let`; BUG-0075). Without a check, the argument
/// is left as it is, which costs nothing. So is the erased wrapper `w` of
/// a coerced function value `primCoerce {a} {b} w f`: with a check in it,
/// the value is `w f`, as `let coerced$ = f in <body of w>`.
pub fn insert(
    prog: &Program,
    t: &Term,
    refine: GName,
    chk: GName,
    bool_ty: GName,
    bool_cons: [GName; 2],
    msgs: &HashMap<Place, String>,
) -> Term {
    let ins = Insert {
        prog,
        refine,
        coerce: prog.builtins.coerce,
        chk,
        bool_ty,
        bool_cons,
        msgs,
        inserted: Cell::new(0),
    };
    ins.go(t, &[])
}

/// What [`insert`] works with.
struct Insert<'a> {
    prog: &'a Program,
    refine: GName,
    coerce: Option<GName>,
    chk: GName,
    bool_ty: GName,
    bool_cons: [GName; 2],
    msgs: &'a HashMap<Place, String>,
    /// The number of checks inserted so far.
    inserted: Cell<usize>,
}

fn app(f: Term, x: Term, i: Icit) -> Term {
    Term::App(Rc::new(f), Rc::new(x), i)
}

impl Insert<'_> {
    /// `t`, in the predicates of the marks at `path`.
    fn go(&self, t: &Term, path: &[usize]) -> Term {
        let go = |t: &Term| self.go(t, path);
        match t {
            Term::App(..) => self.app(t, path),
            Term::Lam(x, m, i, ty, b) => Term::Lam(x.clone(), *m, *i, ty.clone(), Rc::new(go(b))),
            Term::Let(x, m, ty, v, b) => {
                Term::Let(x.clone(), *m, ty.clone(), Rc::new(go(v)), Rc::new(go(b)))
            }
            Term::Case(c) => {
                let mut c2 = c.as_ref().clone();
                c2.scrut = go(&c.scrut);
                for a in &mut c2.alts {
                    match a {
                        Alt::Con { body, .. } | Alt::Lit { body, .. } => *body = go(body),
                    }
                }
                c2.default = c.default.as_ref().map(go);
                Term::Case(Rc::new(c2))
            }
            _ => t.clone(),
        }
    }

    /// The site of the mark `primRefine {a} p site e …` with head `h`.
    fn site(&self, h: &Term, args: &[(&Term, Icit)]) -> Option<usize> {
        match (h, args) {
            (Term::Global(g), [_, _, (Term::Lit(Lit::Int(k)), _), _, ..]) if *g == self.refine => {
                Some(*k as usize)
            }
            _ => None,
        }
    }

    /// The mark with arguments `args` (the first four) and site `k`, at
    /// `path`, when it is checked: `checkContract {a} p msg e`.
    fn checked(&self, args: &[(&Term, Icit)], k: usize, path: &[usize]) -> Option<Term> {
        let place: Place = path.iter().copied().chain([k]).collect();
        let m = self.msgs.get(&place)?;
        let [(ty, ti), (p, pi), _, (e, ei), ..] = args else {
            return None;
        };
        let p = bind_scruts(self.prog, &self.go(p, &place), self.bool_ty, self.bool_cons);
        self.inserted.set(self.inserted.get() + 1);
        let h = app(Term::Global(self.chk), (*ty).clone(), *ti);
        let h = app(h, p, *pi);
        let h = app(h, Term::Lit(Lit::Str(Rc::from(m.as_str()))), Icit::Expl);
        Some(app(h, self.go(e, path), *ei))
    }

    fn app(&self, t: &Term, path: &[usize]) -> Term {
        let (h, args) = spine(t);
        // A coerced function value `primCoerce {a} {b} w f …`: its checks
        // are in the erased wrapper `w`, which then runs, as `let coerced$
        // = f in <body of w>`. Without a check, the value is `f`, which
        // costs nothing. The arguments after its own are those of an
        // application like any other: the checks of its erased arguments
        // run before it (BUG-0075).
        let coerced = match (h, args.get(2)) {
            (Term::Global(g), Some((Term::Lam(x, _, _, ty, body), _)))
                if Some(*g) == self.coerce && args.len() >= 4 =>
            {
                let before = self.inserted.get();
                let body = self.go(body, path);
                let checked = self.inserted.get() > before;
                let f = self.go(args[3].0, path);
                Some(if checked {
                    Term::Let(x.clone(), Mult::Many, ty.clone(), Rc::new(f), Rc::new(body))
                } else {
                    f
                })
            }
            _ => None,
        };
        let site = if coerced.is_some() {
            None
        } else {
            self.site(h, &args)
        };
        // A mark that is checked here: `checkContract {a} p msg e`, applied
        // to the arguments after its own.
        let (mut out, own) = match (coerced, site.and_then(|k| self.checked(&args, k, path))) {
            (Some(value), _) => (value, 4),
            (None, Some(checked)) => (checked, 4),
            (None, None) => (self.go(h, path), 0),
        };
        // The erased arguments of the application whose checks run before
        // it (preconditions among them).
        let mut checks = Vec::new();
        for (n, (a, i)) in args.iter().enumerate().skip(own) {
            // The arguments of a mark are not those of an application.
            let of_mark = site.is_some() && n < 4;
            let a = match self.hoisted(a) {
                Some(ty) if !of_mark => {
                    let before = self.inserted.get();
                    let checked = self.go(a, path);
                    if self.inserted.get() > before {
                        checks.push((ty, checked));
                        self.go(self.unmarked(a), path)
                    } else {
                        checked
                    }
                }
                // The predicate of a mark that is not checked here: the
                // marks in it are at its place.
                _ if of_mark && n == 1 => {
                    let place: Place = path.iter().copied().chain(site).collect();
                    self.go(a, &place)
                }
                _ => self.go(a, path),
            };
            out = app(out, a, *i);
        }
        let n = checks.len() as u32;
        let mut body = shift(&out, 0, n);
        for (k, (ty, c)) in checks.into_iter().enumerate().rev() {
            let k = k as u32;
            body = Term::Let(
                Name::from("pre$"),
                Mult::Many,
                Rc::new(shift(&ty, 0, k)),
                Rc::new(shift(&c, 0, k)),
                Rc::new(body),
            );
        }
        body
    }
}

impl Insert<'_> {
    /// The type of `a` when it is a mark whose check runs before the
    /// application that `a` is an argument of ([`RefineSite::hoist`]).
    fn hoisted(&self, a: &Term) -> Option<Term> {
        let (h, args) = spine(a);
        let k = self.site(h, &args)?;
        let hoist = args.len() == 4 && self.prog.refine_sites.get(k).is_some_and(|s| s.hoist);
        hoist.then(|| args[0].0.clone())
    }

    /// `a` without the marks whose checks run before the application
    /// ([`Insert::hoisted`]), each layer of its refinement.
    fn unmarked<'t>(&self, mut a: &'t Term) -> &'t Term {
        while self.hoisted(a).is_some() {
            let (_, args) = spine(a);
            a = args[3].0;
        }
        a
    }
}

/// The head of an application and its arguments.
fn spine(t: &Term) -> (&Term, Vec<(&Term, Icit)>) {
    let mut args = Vec::new();
    let mut h = t;
    while let Term::App(f, a, i) = h {
        args.push((a.as_ref(), *i));
        h = f;
    }
    args.reverse();
    (h, args)
}

/// What the decision of every obligation of a definition shares.
#[derive(Clone, Copy)]
struct Context<'a> {
    ev: &'a Ev<'a>,
    solver: Option<&'a Solver>,
    prog: &'a Program,
    facts: &'a Facts,
    names: &'a std::collections::HashMap<u32, String>,
}

/// Decides the obligation `ob`. `computed`: its value is computed where it
/// is checked (the calls of variables in it are made, open item 29).
fn obligation(
    cx: Context,
    ob: &Obligation,
    subject: &Subject,
    computed: bool,
) -> Option<(Verdict, Diagnostic)> {
    let Context {
        ev,
        solver,
        prog,
        facts,
        names,
    } = cx;
    let holds = ev.apply(ob.pred.clone(), ob.val.clone(), Icit::Expl);
    // Decided by evaluation.
    ev.fuel.set(100_000);
    match ev.whnf(holds.clone()) {
        Val::Con(c, _) if Some(c) == prog.builtins.true_ => return None,
        Val::Con(c, _) if Some(c) == prog.builtins.false_ && ob.conds.is_empty() => {
            return Some((
                Verdict::Refuted,
                subject.coerced(
                    Diagnostic::error(subject.says(Says::DoesNotHold))
                        .with_code("E0501")
                        .with_note("it evaluates to `False`"),
                    false,
                ),
            ));
        }
        _ => {}
    }
    let Some(solver) = solver else {
        return Some((
            Verdict::Unproved,
            subject.coerced(
                Diagnostic::error(subject.says(Says::CannotVerify))
                    .with_code("E0501")
                    .with_note("it needs Z3, which was not found (set `CIRKA_Z3`)"),
                true,
            ),
        ));
    };
    let mut tr = Tr::new(ev, facts, names);
    // The calls of functions given as arguments that the value makes have
    // the refined results of their types, as those of globals do.
    if computed {
        tr.run_time_calls(&ob.val, 0);
    }
    // A call of a function with a refined result stands for itself: its
    // refinements are hypotheses, and the predicate does not unfold it.
    let goal = match tr.stand_in(&ev.force(ob.val.clone()), 0) {
        Some(x) => {
            let h = ev.apply(ob.pred.clone(), x, Icit::Expl);
            tr.boolean(&h, 0)
        }
        None => tr.boolean(&holds, 0),
    };
    // What the refined results of the calls in the value tell.
    let mut calls = Vec::new();
    refined_calls(ev, prog, &ob.val, &mut calls, 0);
    for c in calls {
        tr.stand_in(&c, 0);
    }
    let mut hyps: Vec<Expr> = ob.conds.iter().filter_map(|c| tr.cond(c)).collect();
    hyps.extend(tr.assumptions(&ob.assumed));
    // The hypotheses learnt while translating (refined results, `Nat`s).
    hyps.extend(tr.var_hyps());
    let mut q = Query {
        hyps,
        goal: Some(goal),
    };
    tr.bound_ints(&mut q);
    match solver.prove(&q) {
        Ok(Outcome::Valid) => None,
        Ok(Outcome::Invalid(model)) => {
            let vs: Vec<String> = model
                .iter()
                .filter_map(|(k, v)| {
                    let name = match tr.opaque_vals.get(k) {
                        Some(val) => {
                            let s = show(ev, facts, val, subject.notation);
                            // Unfolded definitions are not worth showing.
                            if unfolded(&s, subject.notation) || s.len() > 40 {
                                return None;
                            }
                            s
                        }
                        None => k.split('$').next().unwrap_or(k).to_string(),
                    };
                    Some(format!("{name} = {v}"))
                })
                .collect();
            let mut d = Diagnostic::error(subject.says(Says::CannotProve)).with_code("E0501");
            if !vs.is_empty() {
                d = d.with_note(format!("counterexample: {}", vs.join(", ")));
            }
            let help = match subject.about {
                About::Refinement => {
                    "check the value, add a condition (`if`), or refine the type of what it is computed from"
                }
                About::Precondition(_) => {
                    "check the arguments, add a condition (`if`), or require it of the caller (`requires`)"
                }
                About::Coerced(_) => return Some((Verdict::Unproved, subject.coerced(d, true))),
            };
            Some((Verdict::Unproved, d.with_help(help)))
        }
        Ok(Outcome::Unknown(why)) | Err(why) => Some((
            Verdict::Undecided,
            Diagnostic::warning(subject.says(Says::NotDecided))
                .with_code("W0503")
                .with_note(why)
                .with_help(
                    "simplify the refinement, or raise the solver's limit (`CIRKA_VERIFY_RLIMIT`)",
                ),
        )),
    }
}

/// Whether `s`, a value of a counterexample printed in the notation `n`,
/// is an unfolded definition: one with a `case` (`match` in the v2
/// notation), not worth showing. The legacy notation tests the text as it
/// always did (its counterexamples stay as they were); the v2 one tests
/// the keyword `match` as a word, so that `rematch n` (a name) is shown.
pub(crate) fn unfolded(s: &str, n: Notation) -> bool {
    match n {
        Notation::Legacy => s.contains("case "),
        Notation::V2 => s.match_indices("match ").any(|(i, _)| {
            !s[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '\'')
        }),
    }
}

/// The obligation as source-like text in the notation `n`, with the
/// variables' names. The marks of other refinements in it are left out: in
/// `{x : nz | x < 10}`, with `nz` a refinement of `Int`, the value checked
/// against `x < 10` is marked for `nz` too (BUG-0082), which the text does
/// not show.
fn show(ev: &Ev, facts: &Facts, v: &Val, n: Notation) -> String {
    let lvl = facts.names.keys().max().map_or(0, |m| m + 1);
    let t = strip_refine(&ev.quote(lvl, v), &ev.prog.builtins);
    let mut names: Vec<Name> = (0..lvl)
        .map(|l| {
            let x = facts
                .names
                .get(&l)
                .cloned()
                .unwrap_or_else(|| format!("v{l}"));
            Name::from(x.as_str())
        })
        .collect();
    pretty(ev.prog, n, &mut names, &t, false)
}

/// Prints operators infix (`n + 1 > n`); falls back to the TT printer.
fn pretty(prog: &Program, n: Notation, names: &mut Vec<Name>, t: &Term, nested: bool) -> String {
    let mut args = Vec::new();
    let mut h = t;
    while let Term::App(f, a, i) = h {
        if *i == Icit::Expl {
            args.push(a.as_ref());
        }
        h = f;
    }
    args.reverse();
    if let (Term::Case(c), true) = (h, args.is_empty())
        && let Some(s) = bool_case(prog, n, names, c, nested)
    {
        return s;
    }
    let Term::Global(g) = h else {
        return print_term(prog, names, t, n);
    };
    if args.is_empty() {
        return print_term(prog, names, t, n);
    }
    let name = match prog.get(*g) {
        Global::Prim { prim, .. } => prim_op(*prim).unwrap_or(prog.short_name(*g)),
        _ => prog.short_name(*g),
    };
    let op = !name.starts_with(|c: char| c.is_alphanumeric() || c == '_');
    let out = if op && args.len() == 2 {
        format!(
            "{} {name} {}",
            pretty(prog, n, names, args[0], true),
            pretty(prog, n, names, args[1], true)
        )
    } else {
        let mut s = if op {
            format!("({name})")
        } else {
            name.to_string()
        };
        for a in args {
            s.push(' ');
            s.push_str(&pretty(prog, n, names, a, true));
        }
        s
    };
    if nested { format!("({out})") } else { out }
}

fn prim_op(p: Prim) -> Option<&'static str> {
    Some(match p {
        Prim::AddInt => "+",
        Prim::SubInt => "-",
        Prim::MulInt => "*",
        Prim::DivInt => "/",
        Prim::ModInt => "%",
        Prim::EqInt => "==",
        Prim::LtInt => "<",
        Prim::LeInt => "<=",
        _ => return None,
    })
}

/// A match on a boolean: `a && b`, `a || b`, `if c then t else f` (`if
/// (c) { t } else { f }` in the v2 notation).
fn bool_case(
    prog: &Program,
    n: Notation,
    names: &mut Vec<Name>,
    c: &Case,
    nested: bool,
) -> Option<String> {
    let b = &prog.builtins;
    let (t, f) = (b.true_?, b.false_?);
    let mut on_true = None;
    let mut on_false = None;
    for a in &c.alts {
        match a {
            Alt::Con { con, body, .. } if *con == t => on_true = Some(body),
            Alt::Con { con, body, .. } if *con == f => on_false = Some(body),
            _ => return None,
        }
    }
    let on_true = on_true.or(c.default.as_ref())?;
    let on_false = on_false.or(c.default.as_ref())?;
    let is = |x: &Term, k: GName| matches!(x, Term::Global(g) if *g == k);
    let and_or = is(on_false, f) || is(on_true, t);
    // The condition of the v2 `if` is in its own parentheses.
    let v2_if = !and_or && n == Notation::V2;
    let s = pretty(prog, n, names, &c.scrut, !v2_if);
    let out = if is(on_false, f) {
        format!("{s} && {}", pretty(prog, n, names, on_true, true))
    } else if is(on_true, t) {
        format!("{s} || {}", pretty(prog, n, names, on_false, true))
    } else if v2_if {
        format!(
            "if ({s}) {{ {} }} else {{ {} }}",
            pretty(prog, n, names, on_true, false),
            pretty(prog, n, names, on_false, false)
        )
    } else {
        format!(
            "if {s} then {} else {}",
            pretty(prog, n, names, on_true, false),
            pretty(prog, n, names, on_false, false)
        )
    };
    Some(if nested { format!("({out})") } else { out })
}

/// A predicate taken from a type may match on an expression (`a && b`
/// is a match on `a`); lowering matches on variables: `case e of alts`
/// becomes `let c : Bool = e in case c of alts` (for booleans).
/// A match on a global (a trait dictionary) is bound with the global's type.
fn bind_scruts(prog: &Program, t: &Term, bool_ty: GName, bool_cons: [GName; 2]) -> Term {
    let go = |t: &Term| Rc::new(bind_scruts(prog, t, bool_ty, bool_cons));
    match t {
        Term::App(f, a, i) => Term::App(go(f), go(a), *i),
        Term::Lam(x, m, i, ty, b) => Term::Lam(x.clone(), *m, *i, ty.clone(), go(b)),
        Term::Let(x, m, ty, v, b) => Term::Let(x.clone(), *m, ty.clone(), go(v), go(b)),
        Term::Case(c) => {
            let mut c2 = c.as_ref().clone();
            c2.scrut = bind_scruts(prog, &c.scrut, bool_ty, bool_cons);
            for a in &mut c2.alts {
                match a {
                    Alt::Con { body, .. } | Alt::Lit { body, .. } => {
                        *body = bind_scruts(prog, body, bool_ty, bool_cons)
                    }
                }
            }
            c2.default = c
                .default
                .as_ref()
                .map(|d| bind_scruts(prog, d, bool_ty, bool_cons));
            let on_bool = !c2.alts.is_empty()
                && c2
                    .alts
                    .iter()
                    .all(|a| matches!(a, Alt::Con { con, .. } if bool_cons.contains(con)));
            // A boolean, or a global (a trait dictionary) of a known type.
            let ty = match &c2.scrut {
                Term::Var(_) => None,
                _ if on_bool => Some(Term::Global(bool_ty)),
                Term::Global(g) => prog.type_of(*g).cloned(),
                _ => None,
            };
            let Some(ty) = ty else {
                return Term::Case(Rc::new(c2));
            };
            let scrut = std::mem::replace(&mut c2.scrut, Term::Var(0));
            let Term::Case(shifted) = shift(&Term::Case(Rc::new(c2)), 0, 1) else {
                unreachable!()
            };
            let mut c3 = shifted.as_ref().clone();
            c3.scrut = Term::Var(0);
            Term::Let(
                Name::from("c"),
                Mult::Many,
                Rc::new(ty),
                Rc::new(scrut),
                Rc::new(Term::Case(Rc::new(c3))),
            )
        }
        _ => t.clone(),
    }
}

/// The calls in `v` of functions with a refined result.
fn refined_calls(ev: &Ev, prog: &Program, v: &Val, out: &mut Vec<Val>, depth: u32) {
    if depth > 8 {
        return;
    }
    match ev.force(v.clone()) {
        Val::Neutral(h, sp) => {
            if let Head::Global(g) = h
                && sp.iter().all(|e| matches!(e, Elim::App(..)))
                && !crate::walk::result_refinements(prog, ev, g, &sp).is_empty()
            {
                out.push(v.clone());
            }
            for e in &sp {
                if let Elim::App(a, _) = e {
                    refined_calls(ev, prog, a, out, depth + 1);
                }
            }
        }
        Val::Con(_, args) => {
            for a in &args {
                refined_calls(ev, prog, a, out, depth + 1);
            }
        }
        _ => {}
    }
}
