//! Types passed at run time (BUG-0076). Types do not exist at run time, so
//! a parameter of multiplicity other than 0 cannot take one (E1240). The
//! declaration of a parameter whose type is a sort is checked where it is
//! declared; one whose type is a variable (`(a : k)`) is a type only where
//! the variable is given a sort (`h Type Int`), which is checked here, at
//! the application, or when the definition is done if it is not known yet.
//! Nor can a type be bound by a `let` or matched by a `case` in code that
//! runs (review of FEAT-0306). An implicit argument passed at run time
//! that is inferred from an erased variable uses the variable at run time
//! (E0304, as a use by name), checked when the definition is done.

use super::*;

/// An argument given to a parameter of multiplicity other than 0, in code
/// that runs.
pub(super) struct TypeArg {
    pub cx: Cxt,
    /// The type of the parameter.
    pub dom: Val,
    /// The argument, in `cx`.
    pub arg: Term,
    /// The function applied, when it is a global.
    pub callee: Option<GName>,
    /// The name of the parameter, or its position among the explicit
    /// parameters (from 1).
    pub param: Result<String, usize>,
    pub span: Span,
}

/// Where a type is a value in code that runs, other than an argument
/// ([`Elab::check_type_value_at_runtime`]).
pub(super) enum TypeValueUse<'a> {
    /// The value of a `let` binding, with its name.
    Let(&'a str),
    /// The value that a `case` matches.
    Case,
}

/// The global at the head of `t` (`f` in `f a b`).
pub(super) fn head_global(t: &Term) -> Option<GName> {
    let mut h = t;
    while let Term::App(f, _, _) = h {
        h = f;
    }
    match h {
        Term::Global(g) => Some(*g),
        _ => None,
    }
}

/// `1st`, `2nd`, `3rd`, `4th`…
fn ordinal(n: usize) -> String {
    let suffix = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

impl<'r> Elab<'r> {
    /// Whether what is elaborated now runs: not a type, an erased value,
    /// nor the body of a definition whose value is a type (which lowering
    /// leaves out).
    pub(super) fn runtime_code(&self) -> bool {
        self.erased.get().is_none() && !self.in_type.get() && !self.type_def.get()
    }

    /// Whether an argument of a parameter of type `dom` (at level `lvl`)
    /// may be a type: `dom` is a sort, or not known yet (a meta).
    pub(super) fn may_be_type(&self, lvl: u32, dom: &Val) -> bool {
        // Asked of most arguments in code that runs: `dom` is not copied
        // unless something is unfolded at its head (`Ev::whnf_ref`).
        let dom = self.ev().whnf_ref(dom);
        match dom.as_ref() {
            Val::Neutral(Head::Meta(..), _) => true,
            d => self.is_sort(lvl, d),
        }
    }

    /// Reports E1240 if the argument `a` is a type: its parameter's type is
    /// a sort. Decided when the definition is done if that type is not
    /// known yet, or if `later` (an implicit argument, not inferred yet).
    pub(super) fn check_type_arg_at_runtime(&self, a: TypeArg, later: bool) {
        match self.whnf(&a.dom) {
            Val::Neutral(Head::Meta(..), _) => self.runtime_type_args.borrow_mut().push(a),
            d if self.is_sort(a.cx.lvl(), &d) => {
                if later {
                    self.runtime_type_args.borrow_mut().push(a);
                } else {
                    self.report_type_at_runtime(&a);
                }
            }
            _ => {}
        }
    }

    /// The checks of [`Elab::check_type_arg_at_runtime`] that waited for
    /// the metas of the definition.
    pub(super) fn check_runtime_type_args(&self) {
        for a in std::mem::take(&mut *self.runtime_type_args.borrow_mut()) {
            if self.is_sort(a.cx.lvl(), &a.dom) {
                self.report_type_at_runtime(&a);
            }
        }
    }

    /// Reports E1240 if the value `v` of type `ty`, bound by a `let` or
    /// matched by a `case` in code that runs (not erased), is a type: `ty`
    /// is a sort, or a function type that returns one. Lowering would keep
    /// it, and refer to types that do not exist at run time.
    pub(super) fn check_type_value_at_runtime(
        &self,
        cx: &Cxt,
        v: &Term,
        ty: &Val,
        what: TypeValueUse,
        span: Span,
    ) {
        if !self.runtime_code() || !self.is_sort(cx.lvl(), ty) {
            return;
        }
        let shown = self.show(span, cx, &self.eval(cx, v));
        let value = if matches!(self.whnf(ty), Val::Type | Val::LType) {
            format!("the type `{shown}`")
        } else {
            format!("`{shown}`, a function that returns a type")
        };
        let (title, note, help) = match what {
            TypeValueUse::Let(x) => (
                format!("a type is bound at runtime to `{x}`"),
                format!(
                    "in code that runs, `{x}` is bound to {value}; types do not exist at runtime"
                ),
                if self.in_v2(span) {
                    format!(
                        "make the binding of `{x}` erased, `let erased {x} = …;`, or use the type \
                         only in types"
                    )
                } else {
                    format!(
                        "make the binding of `{x}` erased, `let 0 {x} = …`, or use the type only \
                         in types"
                    )
                },
            ),
            TypeValueUse::Case => (
                "a type is matched at runtime".to_string(),
                format!("the value matched is {value}; types do not exist at runtime"),
                "a type exists only at compile time: match on a value instead".to_string(),
            ),
        };
        self.report(
            self.error("E1240", span, title)
                .with_note(note)
                .with_help(help),
        );
    }

    fn report_type_at_runtime(&self, a: &TypeArg) {
        let callee = a.callee.map(|g| self.prog.name(g).to_string());
        // A help that changes the declaration of the function (it names
        // the parameter) is worded in the syntax of that declaration; the
        // other help is about the call, and is worded in the syntax of the
        // call's file (ADR-162): a legacy program that passes a type to a
        // function of the libraries, which are in the v2 syntax
        // (FEAT-0307), is told in legacy words.
        let declared_in_v2 = a.callee.is_some_and(|g| self.declared_in_v2(g));
        let called_in_v2 = self.in_v2(a.span);
        let to = match &callee {
            Some(f) => format!("`{f}`"),
            None => "this function".to_string(),
        };
        let ty = self.show(a.span, &a.cx, &self.eval(&a.cx, &a.arg));
        let note = match &a.param {
            Ok(x) => format!(
                "{to} takes `{x}` at run time, and here `{x}` is the type `{ty}`; types do not \
                 exist at runtime"
            ),
            Err(k) => format!(
                "{to} takes its {} argument at run time, and here it is the type `{ty}`; types \
                 do not exist at runtime",
                ordinal(*k)
            ),
        };
        let help = match (&callee, &a.param) {
            (Some(f), Ok(x)) if declared_in_v2 => format!(
                "make the parameter `{x}` of `{f}` erased, `erased {x} : …`, or do not pass a type \
                 here"
            ),
            (Some(f), Ok(x)) => format!(
                "make the parameter `{x}` of `{f}` erased, `(0 {x} : …)`, or do not pass a type \
                 here"
            ),
            _ if called_in_v2 => "a type exists only at compile time: use it in a type, or pass \
                                  it to an `erased` parameter"
                .to_string(),
            _ => "a type exists only at compile time: use it in a type, or pass it to a \
                  parameter of multiplicity 0"
                .to_string(),
        };
        self.report(
            self.error(
                "E1240",
                a.span,
                format!("a type is passed at runtime to {to}"),
            )
            .with_note(note)
            .with_help(help),
        );
    }

    /// The implicit arguments that code passes at run time (recorded by
    /// `insert_implicits`), once the metas of the definition are solved:
    /// a value inferred from an erased variable would use it at run time
    /// (`widthOf t` with `widthOf : [many k : Int] -> Tagged k Char -> Int`
    /// and `t : Tagged n Char`, `n` erased), which is E0304 as a use of
    /// the variable is (before, TT Lint reported it as an internal error).
    pub(super) fn check_runtime_implicits(&self) {
        for a in std::mem::take(&mut *self.runtime_implicits.borrow_mut()) {
            // A type is E1240 (`check_runtime_type_args`).
            if self.is_sort(a.cx.lvl(), &a.dom) {
                continue;
            }
            let v = self.quote(&a.cx, &self.eval(&a.cx, &a.arg));
            // Not solved (E1210), or after an error.
            if unsolved(&v) || mentions_error(&v) {
                continue;
            }
            let mut sc = RunScope {
                env: a.cx.env.clone(),
                mults: a.cx.mults.clone(),
                tys: Vec::new(),
            };
            if let Some(l) = self.runtime_erased(&a.cx, &mut sc, &v) {
                self.report_erased_implicit(&a, &v, l);
            }
        }
    }

    /// An erased variable of `cx` (its level) that the value `t` (in `sc`,
    /// which starts as `cx`) uses at run time: not in the types in it, the
    /// arguments that the functions it applies erase, nor the values of
    /// its erased `let`s (the rules of TT Lint, as `runtime_erased` of
    /// `cirkalang-check` for predicates).
    fn runtime_erased(&self, cx: &Cxt, sc: &mut RunScope, t: &Term) -> Option<u32> {
        let base = cx.lvl();
        match t {
            Term::Var(i) => sc.level(*i).filter(|l| sc.erased(base, *l)),
            Term::App(..) => {
                let mut args = Vec::new();
                let mut h = t;
                while let Term::App(f, a, _) = h {
                    args.push(&**a);
                    h = f;
                }
                args.reverse();
                // The type of the function says which arguments it erases;
                // when it is not known, all of them run.
                let mut fty = match h {
                    Term::Global(g) => self.global_type(*g),
                    Term::Var(i) => {
                        let l = sc.level(*i)?;
                        if sc.erased(base, l) {
                            return Some(l);
                        }
                        Some(match l.checked_sub(base) {
                            None => self.ty_val(cx, l),
                            Some(k) => sc.tys[k as usize].clone(),
                        })
                    }
                    _ => {
                        if let Some(l) = self.runtime_erased(cx, sc, h) {
                            return Some(l);
                        }
                        None
                    }
                };
                for a in args {
                    let erased = match fty.take().map(|ty| self.whnf(&ty)) {
                        Some(Val::Pi(_, m, _, _, c)) => {
                            fty = Some(self.ev().inst(&c, self.ev().eval(&sc.env, a)));
                            m == Mult::Zero
                        }
                        _ => false,
                    };
                    if !erased && let Some(l) = self.runtime_erased(cx, sc, a) {
                        return Some(l);
                    }
                }
                None
            }
            Term::Lam(_, m, _, ty, b) => {
                let tv = self.ev().eval(&sc.env, ty);
                sc.push(*m, tv, None);
                let r = self.runtime_erased(cx, sc, b);
                sc.pop();
                r
            }
            Term::Let(_, m, ty, v, b) => {
                if *m != Mult::Zero
                    && let Some(l) = self.runtime_erased(cx, sc, v)
                {
                    return Some(l);
                }
                let tv = self.ev().eval(&sc.env, ty);
                let vv = self.ev().eval(&sc.env, v);
                sc.push(*m, tv, Some(vv));
                let r = self.runtime_erased(cx, sc, b);
                sc.pop();
                r
            }
            // A match with one branch runs without its value (TT Lint,
            // lowering's `erased_case`); with more, the value chooses the
            // branch (`W (if (b) { 1 } else { 2 }) Int`).
            Term::Case(c) => {
                let branches = c.alts.len() + usize::from(c.default.is_some());
                if branches > 1
                    && let Some(l) = self.runtime_erased(cx, sc, &c.scrut)
                {
                    return Some(l);
                }
                for alt in &c.alts {
                    let r = match alt {
                        Alt::Con { fields, body, .. } => {
                            for (_, m, fty) in fields {
                                let tv = self.ev().eval(&sc.env, fty);
                                sc.push(*m, tv, None);
                            }
                            let r = self.runtime_erased(cx, sc, body);
                            for _ in fields {
                                sc.pop();
                            }
                            r
                        }
                        Alt::Lit { body, .. } => self.runtime_erased(cx, sc, body),
                    };
                    if r.is_some() {
                        return r;
                    }
                }
                c.default
                    .as_ref()
                    .and_then(|d| self.runtime_erased(cx, sc, d))
            }
            // Types, literals and globals use no variable at run time.
            _ => None,
        }
    }

    /// E0304 for the implicit argument `a`, whose value `v` uses the
    /// erased variable at level `l` of its context at run time.
    fn report_erased_implicit(&self, a: &TypeArg, v: &Term, l: u32) {
        let x = &a.cx.names[l as usize];
        let to = match a.callee {
            Some(g) => format!("`{}`", self.prog.name(g)),
            None => "this function".to_string(),
        };
        let k = match &a.param {
            Ok(k) => k.clone(),
            Err(n) => ordinal(*n),
        };
        let shown = print_term(
            &self.prog,
            &mut a.cx.names.clone(),
            v,
            self.notation(a.span),
        );
        self.report(
            self.error(
                "E0304",
                a.span,
                format!("erased variable `{x}` is used at runtime by the implicit argument `{k}` of {to}"),
            )
            .with_note(format!(
                "{to} takes `{k}` at run time, and here `{k}` is `{shown}`"
            ))
            .with_help(self.bind_many_help(&a.cx, l, a.span)),
        );
    }
}

/// Whether the value `t` has a meta (not solved: E1210). Unlike
/// `mentions_metas`, which takes any `case` to have one, it looks into
/// matches.
fn unsolved(t: &Term) -> bool {
    match t {
        Term::Meta(_) | Term::InsertedMeta(..) => true,
        Term::Pi(_, _, _, a, b) | Term::Lam(_, _, _, a, b) | Term::App(a, b, _) => {
            unsolved(a) || unsolved(b)
        }
        Term::Let(_, _, a, v, b) => unsolved(a) || unsolved(v) || unsolved(b),
        Term::Case(c) => {
            unsolved(&c.scrut)
                || unsolved(&c.ret)
                || c.alts.iter().any(|a| match a {
                    Alt::Con {
                        fields,
                        refine,
                        body,
                        ..
                    } => {
                        fields.iter().any(|f| unsolved(&f.2))
                            || refine.iter().any(|r| unsolved(&r.1))
                            || unsolved(body)
                    }
                    Alt::Lit { body, .. } => unsolved(body),
                })
                || c.default.as_ref().is_some_and(unsolved)
        }
        _ => false,
    }
}

/// The variables in scope while a value is walked for the erased variables
/// that it uses at run time ([`Elab::runtime_erased`]): those of its
/// context, then those that it binds (with their types).
struct RunScope {
    env: Env,
    mults: Vec<Mult>,
    /// The types of the variables that the value binds.
    tys: Vec<Val>,
}

impl RunScope {
    /// The level of the variable of index `i`.
    fn level(&self, i: u32) -> Option<u32> {
        (self.env.len() as u32).checked_sub(1 + i)
    }

    /// Whether the variable at level `l` is one of the context (below
    /// `base`) of multiplicity 0. (The value uses those that it binds as
    /// their binders allow: it is well typed.)
    fn erased(&self, base: u32, l: u32) -> bool {
        l < base && self.mults[l as usize] == Mult::Zero
    }

    fn push(&mut self, m: Mult, ty: Val, val: Option<Val>) {
        let l = self.env.len() as u32;
        self.env.push(val.unwrap_or(Val::var(l)));
        self.mults.push(m);
        self.tys.push(ty);
    }

    fn pop(&mut self) {
        self.env.pop();
        self.mults.pop();
        self.tys.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::ordinal;

    #[test]
    fn ordinals() {
        let got: Vec<String> = [1, 2, 3, 4, 11, 12, 13, 21, 22, 101, 111]
            .into_iter()
            .map(ordinal)
            .collect();
        assert_eq!(
            got,
            [
                "1st", "2nd", "3rd", "4th", "11th", "12th", "13th", "21st", "22nd", "101st",
                "111th"
            ]
        );
    }
}
