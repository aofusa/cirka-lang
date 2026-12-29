//! Whether building an expression evaluates nothing (BUG-0339, 06-ir.md
//! §2.2): the one judgment of the Core passes that decide whether a
//! binding or an argument is a value, of [`crate::ww::whnf_params`] and
//! [`crate::ww::whnf_results`], and of Core → MIR, which builds such an
//! expression in a lazy position right away instead of making a thunk.
//!
//! - A literal, a lambda and a top-level function (a closure) are values.
//! - A global that is not a function is a value only when MIR makes it a
//!   static constructor object (FEAT-1006): [`static_globals`] gives
//!   exactly those. Any other is a CAF, which evaluating may fail or run
//!   long.
//! - A constructor application is a value when every field its building
//!   computes (a strict field, or one of an unboxed type) gets a value or
//!   a total primitive operation on values ([`Values::safe`]). A lazy
//!   field may get anything: it is a thunk if it is not a value.
//! - A newtype constructor, a cast and a type abstraction or application
//!   are what they wrap.
//! - A variable is what the caller knows of it (an evaluated variable).
//!
//! Each rule holds in a lazy language as well as in a strict one.

use std::collections::{HashMap, HashSet};

use crate::expr::*;
use crate::ty::*;

/// What the judgment needs to know of a program: its functions, its
/// static constants and its constructors. Owned, so that a pass can
/// rewrite the bindings while it holds one.
#[derive(Clone, Debug, Default)]
pub struct Values {
    /// Top-level functions: their value is a closure.
    funs: HashSet<String>,
    /// The globals MIR makes static constructor objects.
    statics: HashSet<String>,
    /// Per constructor of a data type that is not a newtype: which fields
    /// building it computes ([`CtorDecl::computes`]).
    computes: HashMap<String, Vec<bool>>,
    /// The constructors of newtypes (their field is the value).
    newtypes: HashSet<String>,
}

impl Values {
    pub fn new(p: &Program) -> Values {
        let funs = p
            .binds
            .iter()
            .filter(|b| !crate::ww::split_fun(&b.expr).1.is_empty())
            .map(|b| b.name.clone())
            .collect();
        let mut computes = HashMap::new();
        let mut newtypes = HashSet::new();
        for d in &p.datas {
            for k in &d.ctors {
                if d.newtype {
                    newtypes.insert(k.name.clone());
                } else {
                    let c = (0..k.fields.len()).map(|i| k.computes(i)).collect();
                    computes.insert(k.name.clone(), c);
                }
            }
        }
        Values {
            funs,
            statics: static_globals(p),
            computes,
            newtypes,
        }
    }

    /// Which fields building constructor `c` computes (`None` for a
    /// newtype's or an unknown constructor).
    pub fn computed_fields(&self, c: &str) -> Option<&[bool]> {
        self.computes.get(c).map(|v| v.as_slice())
    }

    /// Whether `c` is the constructor of a newtype.
    pub fn is_newtype_ctor(&self, c: &str) -> bool {
        self.newtypes.contains(c)
    }

    /// Whether global `g` is a value: a function or a static constant.
    pub fn global(&self, g: &str) -> bool {
        self.funs.contains(g) || self.statics.contains(g)
    }

    /// Whether global `g` is a static constructor object in MIR.
    pub fn is_static(&self, g: &str) -> bool {
        self.statics.contains(g)
    }

    /// The globals MIR makes static constructor objects.
    pub fn statics(&self) -> &HashSet<String> {
        &self.statics
    }

    /// The one judgment: building `e` evaluates nothing, and in a lazy
    /// position `e` is built as a value (in WHNF), not a thunk. `var`
    /// tells whether a variable is evaluated.
    pub fn value(&self, e: &Expr, var: &dyn Fn(&Id) -> bool) -> bool {
        match e {
            Expr::Lit(_) | Expr::Lam(..) => true,
            Expr::Var(x) => var(x),
            Expr::Global(g) => self.global(g),
            Expr::Cast(x, _) | Expr::TyApp(x, _) | Expr::TyLam(_, _, x) => self.value(x, var),
            Expr::Con(c, _, args) if self.newtypes.contains(c) => {
                args.first().is_some_and(|a| self.value(a, var))
            }
            Expr::Con(c, _, args) => match self.computes.get(c) {
                Some(computes) => args
                    .iter()
                    .zip(computes)
                    .all(|(a, &comp)| !comp || self.safe(a, var)),
                None => false,
            },
            _ => false,
        }
    }

    /// What a field that building a constructor computes may get: a value,
    /// or a primitive operation that cannot fail on such operands.
    pub fn safe(&self, e: &Expr, var: &dyn Fn(&Id) -> bool) -> bool {
        match e {
            Expr::Prim(op, _, args) => {
                crate::ww::total_prim(*op) && args.iter().all(|a| self.safe(a, var))
            }
            Expr::Cast(x, _) | Expr::TyApp(x, _) | Expr::TyLam(_, _, x) => self.safe(x, var),
            Expr::Con(c, _, args) if self.newtypes.contains(c) => {
                args.first().is_some_and(|a| self.safe(a, var))
            }
            _ => self.value(e, var),
        }
    }
}

/// The variables of a pass that knows nothing of them count as evaluated,
/// as they did before the judgment (`Expr::is_value`).
pub fn any_var(_: &Id) -> bool {
    true
}

/// Whether MIR represents a value of type `t` as a pointer (Core → MIR's
/// `rep`: a newtype is its field).
pub fn boxed(p: &Program, t: &Type) -> bool {
    boxed_depth(p, t, 0)
}

fn boxed_depth(p: &Program, t: &Type, depth: u32) -> bool {
    if t.rep().is_some() {
        return false;
    }
    if let Type::Con(c, args) = t
        && depth < 32
        && let Some(d) = p.data(c)
        && d.newtype
        && args.len() == d.params.len()
    {
        let s: Vec<(TyVar, Type)> = d
            .params
            .iter()
            .map(|v| v.0.clone())
            .zip(args.iter().cloned())
            .collect();
        return boxed_depth(p, &d.ctors[0].fields[0].subst_all(&s), depth + 1);
    }
    true
}

/// Whether Core → MIR makes binding `b` a CAF (a global with an init
/// function): not a function, not `main`, and of a pointer type.
fn caf(p: &Program, b: &TopBind) -> bool {
    b.name != "main" && crate::ww::split_fun(&b.expr).1.is_empty() && boxed(p, &b.ty)
}

/// The globals that MIR makes static constructor objects (FEAT-1006,
/// `Module::static_globals`), as Core → MIR lowers their init functions:
/// a CAF whose expression (under type abstractions and casts) is a
/// constructor with fields, not of a newtype nor an unboxed tuple, whose
/// every argument (under casts) is
///
/// - a literal of the field's representation (a string for a pointer
///   field, any other literal for an unboxed one);
/// - a constructor without fields, in a pointer field;
/// - in a pointer field the constructor computes, a static global: Core →
///   MIR takes it without forcing it;
/// - in a lazy pointer field, any CAF: Core → MIR takes its static thunk.
///
/// The least fixed point: a constant that needs itself in a computed field
/// (directly or through others) would evaluate itself, and is a CAF. In
/// debug builds Core → MIR checks every global of this set against the
/// static objects of the module (an internal error otherwise): counting a
/// CAF as evaluated would skip its `force`.
pub fn static_globals(p: &Program) -> HashSet<String> {
    let binds: HashMap<&str, &TopBind> = p.binds.iter().map(|b| (b.name.as_str(), b)).collect();
    // The candidates and the static globals each needs.
    let mut needs: HashMap<&str, Vec<&str>> = HashMap::new();
    for b in &p.binds {
        if caf(p, b)
            && let Some(mut deps) = static_shape(p, &binds, b)
        {
            deps.sort_unstable();
            deps.dedup();
            needs.insert(b.name.as_str(), deps);
        }
    }
    let mut waiting: HashMap<&str, usize> = HashMap::new();
    let mut users: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut ready: Vec<&str> = Vec::new();
    for (&g, deps) in &needs {
        waiting.insert(g, deps.len());
        for &d in deps {
            users.entry(d).or_default().push(g);
        }
        if deps.is_empty() {
            ready.push(g);
        }
    }
    let mut out = HashSet::new();
    while let Some(g) = ready.pop() {
        out.insert(g.to_string());
        for &u in users.get(g).into_iter().flatten() {
            if let Some(n) = waiting.get_mut(u) {
                *n -= 1;
                if *n == 0 {
                    ready.push(u);
                }
            }
        }
    }
    out
}

/// The static globals that CAF `b` needs to be a static object, or `None`
/// when its expression does not have the shape of one.
fn static_shape<'a>(
    p: &Program,
    binds: &HashMap<&str, &TopBind>,
    b: &'a TopBind,
) -> Option<Vec<&'a str>> {
    let mut e = &b.expr;
    while let Expr::TyLam(_, _, x) | Expr::Cast(x, _) = e {
        e = x;
    }
    let Expr::Con(k, _, args) = e else {
        return None;
    };
    if crate::cpr::is_utup(k) {
        return None;
    }
    let (d, i) = p.ctor(k)?;
    let c = &d.ctors[i];
    if d.newtype || c.fields.is_empty() || c.fields.len() != args.len() {
        return None;
    }
    let mut deps = Vec::new();
    for (j, a) in args.iter().enumerate() {
        let mut a = a;
        while let Expr::Cast(x, _) = a {
            a = x;
        }
        let ptr = boxed(p, &c.fields[j]);
        let ok = match a {
            Expr::Lit(Lit::Str(_)) => ptr,
            Expr::Lit(_) => !ptr,
            Expr::Con(k2, _, xs) if xs.is_empty() => {
                ptr && !crate::cpr::is_utup(k2)
                    && p.ctor(k2)
                        .is_some_and(|(d2, i2)| !d2.newtype && d2.ctors[i2].fields.is_empty())
            }
            Expr::Global(h) if ptr => {
                if c.computes(j) {
                    deps.push(h.as_str());
                    true
                } else {
                    binds.get(h.as_str()).is_some_and(|hb| caf(p, hb))
                }
            }
            _ => false,
        };
        if !ok {
            return None;
        }
    }
    Some(deps)
}
