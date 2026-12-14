//! Types passed at run time (BUG-0076). Types do not exist at run time, so
//! a parameter of multiplicity other than 0 cannot take one (E1240). The
//! declaration of a parameter whose type is a sort is checked where it is
//! declared; one whose type is a variable (`(a : k)`) is a type only where
//! the variable is given a sort (`h Type Int`), which is checked here, at
//! the application, or when the definition is done if it is not known yet.
//! Nor can a type be bound by a `let` or matched by a `case` in code that
//! runs (review of FEAT-0306).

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
        let shown = self.show(cx, &self.eval(cx, v));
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
        // The help is worded in the syntax of the function's declaration,
        // which it changes.
        let v2 = match a.callee {
            Some(g) => self.declared_in_v2(g),
            None => self.in_v2(a.span),
        };
        let to = match &callee {
            Some(f) => format!("`{f}`"),
            None => "this function".to_string(),
        };
        let ty = self.show(&a.cx, &self.eval(&a.cx, &a.arg));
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
            (Some(f), Ok(x)) if v2 => format!(
                "make the parameter `{x}` of `{f}` erased, `erased {x} : …`, or do not pass a type \
                 here"
            ),
            (Some(f), Ok(x)) => format!(
                "make the parameter `{x}` of `{f}` erased, `(0 {x} : …)`, or do not pass a type \
                 here"
            ),
            _ if v2 => "a type exists only at compile time: use it in a type, or pass it to an \
                        `erased` parameter"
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
