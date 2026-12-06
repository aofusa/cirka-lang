//! Constant constructor applications become static objects (BUG-0048,
//! 06-ir.md §2.2).
//!
//! A constructor applied only to constants — literals, constructors
//! without fields, and such applications again — builds the same value
//! every time it is evaluated: the box of the result of `return ()` in
//! an IO loop (`Lazy Unit`), `Just 1`, `(0, [])`. This pass binds each
//! one to a global of its own (the same constant shares one), which MIR
//! makes a static constructor object (FEAT-1006): no allocation and no
//! reference counting where it was built.
//!
//! ```text
//! f = λx w. … Lazy Unit …      ⇒      f = λx w. … $static0 …
//!                                      $static0 = Lazy Unit
//! ```
//!
//! A top-level binding that is such an application already is a static
//! object; only the applications among its fields get globals. The pass
//! runs after the last simplifier round, which would put the value of
//! such a global back where it is taken apart (FEAT-1004). Constructors
//! of linear types are left alone (a static object is never unique),
//! and so are those whose types mention type variables.

use std::collections::{HashMap, HashSet};

use crate::expr::*;
use crate::opt::map_children;
use crate::ty::*;

/// Binds the constant constructor applications to globals; returns how
/// many applications (fields among them) were replaced by a global.
pub fn static_cons(p: &mut Program) -> usize {
    let mut binds = std::mem::take(&mut p.binds);
    let mut st = Statics {
        p,
        names: binds.iter().map(|b| b.name.clone()).collect(),
        made: HashMap::new(),
        new: Vec::new(),
        n: 0,
        replaced: 0,
    };
    for b in &mut binds {
        let e = std::mem::replace(&mut b.expr, Expr::Lit(Lit::Unit));
        b.expr = st.top(e);
    }
    let (new, replaced) = (st.new, st.replaced);
    binds.extend(new);
    p.binds = binds;
    replaced
}

struct Statics<'a> {
    /// The program without its bindings (for the data types).
    p: &'a Program,
    /// The names of the bindings.
    names: HashSet<String>,
    /// The global of each constant (by its printed form).
    made: HashMap<String, String>,
    new: Vec<TopBind>,
    n: usize,
    replaced: usize,
}

impl Statics<'_> {
    /// A top-level expression: one that is a constant application already
    /// keeps it, with globals for the applications among its fields.
    fn top(&mut self, e: Expr) -> Expr {
        match e {
            Expr::TyLam(v, k, b) => Expr::TyLam(v, k, Box::new(self.top(*b))),
            Expr::Cast(x, t) => Expr::Cast(Box::new(self.top(*x)), t),
            e if matches!(e, Expr::Con(..)) && self.constant(&e) => {
                let Expr::Con(k, ts, args) = e else {
                    unreachable!("matched above")
                };
                let args = args.into_iter().map(|a| self.field(a)).collect();
                Expr::Con(k, ts, args)
            }
            e => self.expr(e),
        }
    }

    fn expr(&mut self, e: Expr) -> Expr {
        if matches!(&e, Expr::Con(_, _, a) if !a.is_empty()) && self.constant(&e) {
            return self.global(e);
        }
        map_children(e, &mut |c| self.expr(c))
    }

    /// A field of a constant application: an application with fields
    /// becomes its global, so that the outer one only has constants,
    /// globals and constructors without fields (what a static object
    /// holds).
    fn field(&mut self, a: Expr) -> Expr {
        match a {
            Expr::Cast(x, t) => Expr::Cast(Box::new(self.field(*x)), t),
            Expr::Con(_, _, ref args) if !args.is_empty() => self.global(a),
            a => a,
        }
    }

    /// The global bound to constant `e` (a constructor with fields).
    fn global(&mut self, e: Expr) -> Expr {
        let Expr::Con(k, ts, args) = e else {
            unreachable!("only constructor applications are bound")
        };
        self.replaced += 1;
        let args: Vec<Expr> = args.into_iter().map(|a| self.field(a)).collect();
        let e = Expr::Con(k, ts, args);
        let key = crate::print::print_expr(&e);
        if let Some(g) = self.made.get(&key) {
            return Expr::Global(g.clone());
        }
        let name = loop {
            let name = format!("$static{}", self.n);
            self.n += 1;
            if !self.names.contains(&name) {
                break name;
            }
        };
        let Expr::Con(k, ts, _) = &e else {
            unreachable!()
        };
        let (d, _) = self
            .p
            .ctor(k)
            .expect("a constant's constructor is declared");
        let ty = Type::Con(d.name.clone(), ts.clone());
        self.new.push(TopBind {
            name: name.clone(),
            ty,
            expr: e,
            span: cirka_diagnostics::Span::DUMMY,
        });
        self.made.insert(key, name.clone());
        Expr::Global(name)
    }

    /// `e` is a constant: a literal, a cast of one, or an application of a
    /// constructor of a non-linear data type (not a newtype, nor an
    /// unboxed tuple, which only returns) at closed types to constants.
    fn constant(&self, e: &Expr) -> bool {
        match e {
            Expr::Lit(_) => true,
            Expr::Cast(x, t) => closed(t) && self.constant(x),
            Expr::Con(k, ts, args) => {
                if crate::cpr::is_utup(k) {
                    return false;
                }
                let Some((d, i)) = self.p.ctor(k) else {
                    return false;
                };
                !d.linear
                    && !d.newtype
                    && ts.len() == d.params.len()
                    && d.ctors[i].fields.len() == args.len()
                    && ts.iter().all(closed)
                    && args.iter().all(|a| self.constant(a))
            }
            _ => false,
        }
    }
}

fn closed(t: &Type) -> bool {
    let mut vs = Vec::new();
    t.free_vars(&mut vs);
    vs.is_empty()
}
