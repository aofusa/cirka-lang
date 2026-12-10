//! Exhaustiveness of equations by the usefulness algorithm (Maranget,
//! "Warnings for pattern matching", 2007): the match is non-exhaustive
//! when the all-wildcard vector is useful with respect to the equations
//! that cannot fall through. Guards other than `otherwise` / `True` may
//! fail, so equations with them do not count.
//!
//! The columns carry their types: a GADT constructor whose local
//! equalities clash with its column's type is not part of the signature
//! there (FEAT-0140), so `evalInt :: Expr Int -> Int` needs no `BoolE`
//! alternative. Without equalities the types change nothing.

use crate::{Ds, is_true};
use achc_typeck::tast::{self, Clause, Guard, Pat};
use achc_typeck::types::Ty;

/// A pattern reduced to what matters for coverage.
#[derive(Clone, Debug)]
enum Sp {
    Wild,
    /// A constructor (by name) with its argument patterns.
    Con(String, Vec<Sp>),
    /// A literal (never part of a complete signature).
    Lit(String),
}

impl Ds {
    /// Whether some value is matched by no equation of `cls`, whose columns
    /// have the types `tys`.
    pub(crate) fn non_exhaustive(&mut self, cls: &[Clause], tys: &[Ty]) -> bool {
        let Some(n) = cls.first().map(|c| c.pats.len()) else {
            return true;
        };
        let rows: Vec<Vec<Sp>> = cls
            .iter()
            .filter(|c| total_rhs(&c.rhs))
            .map(|c| c.pats.iter().map(|p| self.simplify(p)).collect())
            .collect();
        let mut tys = tys.to_vec();
        tys.resize(n, unknown());
        self.useful(&rows, &vec![Sp::Wild; n], &tys)
    }

    fn simplify(&mut self, p: &Pat) -> Sp {
        match p {
            Pat::Var(..) | Pat::Wild(_) | Pat::Lazy(..) => Sp::Wild,
            Pat::As(_, _, q) | Pat::Bang(q) | Pat::Coerce(_, q, _) | Pat::View(_, _, _, q) => {
                self.simplify(q)
            }
            Pat::Con(c, _, ps) => Sp::Con(c.clone(), ps.iter().map(|q| self.simplify(q)).collect()),
            Pat::Lit(tast::Lit::Str(s), _) => {
                // A string literal is a list of characters (the same
                // literals as character patterns: `'a' : _` and `"ab"`).
                let nil = Sp::Con(achc_typeck::types::list_tc(), Vec::new());
                let cs: Vec<u32> = s.codes().collect();
                cs.into_iter().rev().fold(nil, |acc, ch| {
                    Sp::Con(
                        achc_typeck::types::prim(":"),
                        vec![Sp::Lit(format!("{:?}", tast::Lit::Char(ch))), acc],
                    )
                })
            }
            Pat::Lit(l, _) | Pat::OverLit(l, _, _) => Sp::Lit(format!("{l:?}")),
        }
    }

    fn arity(&mut self, c: &str) -> usize {
        self.con(c).fields.len()
    }

    /// All constructors of the data type of constructor `c`.
    fn siblings(&mut self, c: &str) -> Vec<String> {
        let data = self.con(c).data;
        self.datas
            .get(&data)
            .map(|d| d.cons.clone())
            .unwrap_or_default()
    }

    /// The column types after specializing the first column (of type
    /// `tys[0]`) to the constructor `c`.
    ///
    /// The equalities of a GADT constructor refine the type variables of
    /// the column type, and so the types of the other columns (FEAT-0142):
    /// `VNil` at `Vec n a` makes the next column `Vec 'Z b`, where `VCons`
    /// cannot be.
    fn spec_tys(&mut self, c: &str, tys: &[Ty]) -> Vec<Ty> {
        let mut t2 = self.field_tys(c, &tys[0]);
        let refined = self.refinement(c, &tys[0]);
        t2.extend(tys[1..].iter().map(|t| t.subst(&refined)));
        t2
    }

    fn useful(&mut self, rows: &[Vec<Sp>], q: &[Sp], tys: &[Ty]) -> bool {
        let Some((head, rest)) = q.split_first() else {
            return rows.is_empty();
        };
        match head {
            Sp::Con(c, args) => {
                let spec = self.specialize(rows, &Head::Con(c.clone()));
                let mut q2 = args.clone();
                q2.extend(rest.iter().cloned());
                let t2 = self.spec_tys(c, tys);
                self.useful(&spec, &q2, &t2)
            }
            Sp::Lit(l) => {
                let spec = self.specialize(rows, &Head::Lit(l.clone()));
                self.useful(&spec, rest, &tys[1..])
            }
            Sp::Wild => {
                let mut seen: Vec<String> = Vec::new();
                for r in rows {
                    if let Sp::Con(c, _) = &r[0]
                        && !seen.contains(c)
                    {
                        seen.push(c.clone());
                    }
                }
                // The constructors that cannot build a value of the
                // column's type are left out (FEAT-0140).
                let col = tys[0].clone();
                seen.retain(|c| self.possible(c, &col));
                let complete = match seen.first() {
                    Some(c) => {
                        let all = self.siblings(c);
                        !all.is_empty()
                            && all
                                .iter()
                                .all(|k| seen.contains(k) || !self.possible(k, &col))
                    }
                    None => false,
                };
                if complete {
                    for c in seen {
                        let k = self.arity(&c);
                        let t2 = self.spec_tys(&c, tys);
                        let spec = self.specialize(rows, &Head::Con(c));
                        let mut q2 = vec![Sp::Wild; k];
                        q2.extend(rest.iter().cloned());
                        if self.useful(&spec, &q2, &t2) {
                            return true;
                        }
                    }
                    false
                } else {
                    let def: Vec<Vec<Sp>> = rows
                        .iter()
                        .filter(|r| matches!(r[0], Sp::Wild))
                        .map(|r| r[1..].to_vec())
                        .collect();
                    self.useful(&def, rest, &tys[1..])
                }
            }
        }
    }

    /// The rows whose first pattern matches `h`, with that column
    /// replaced by the constructor's arguments.
    fn specialize(&mut self, rows: &[Vec<Sp>], h: &Head) -> Vec<Vec<Sp>> {
        let k = match h {
            Head::Con(c) => self.arity(c),
            Head::Lit(_) => 0,
        };
        let mut out = Vec::new();
        for r in rows {
            let mut nr = match (&r[0], h) {
                (Sp::Wild, _) => vec![Sp::Wild; k],
                (Sp::Con(c, args), Head::Con(d)) if c == d => args.clone(),
                (Sp::Lit(l), Head::Lit(m)) if l == m => Vec::new(),
                _ => continue,
            };
            nr.extend(r[1..].iter().cloned());
            out.push(nr);
        }
        out
    }
}

/// A column type that says nothing.
fn unknown() -> Ty {
    Ty::Var(String::new())
}

enum Head {
    Con(String),
    Lit(String),
}

/// Whether the right-hand side always produces a value (no guard can fail).
fn total_rhs(r: &tast::Rhs) -> bool {
    r.body.iter().any(|(gs, _)| {
        gs.iter().all(|g| match g {
            Guard::Bool(e) => is_true(e),
            Guard::Let(_) => true,
            Guard::Bind(p, _, _) => matches!(p, Pat::Var(..) | Pat::Wild(_) | Pat::Lazy(..)),
        })
    })
}
