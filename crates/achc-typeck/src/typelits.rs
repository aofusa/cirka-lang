//! Type-level naturals and strings (FEAT-0144, 14-achc-advanced.md §2.9).
//!
//! A type-level literal is a type constructor named by its value: a natural
//! number by its decimal digits (no leading zeros), a string by `"` and its
//! characters (not escaped: the name is never parsed as source). The same
//! value is the same name, so unification, family matching and instance
//! matching work on them structurally. The families of `GHC.TypeNats` and
//! `GHC.TypeLits` are recognized by name and reduced here.

use crate::types::Ty;
use std::cmp::Ordering;
use std::collections::BTreeMap;

/// The kind of type-level naturals (`GHC.TypeNats.Nat` is a synonym of
/// it).
pub(crate) const NATURAL: &str = "Numeric.Natural.Natural";
/// The kind of type-level strings.
pub(crate) const SYMBOL: &str = "GHC.TypeLits.Symbol";
/// The built-in classes, solved by the type checker.
pub(crate) const KNOWN_NAT: &str = "GHC.TypeNats.KnownNat";
pub(crate) const KNOWN_SYMBOL: &str = "GHC.TypeLits.KnownSymbol";
/// The constructor of `Data.Type.Equality.:~:`.
const REFL: &str = "Data.Type.Equality.Refl";

/// The largest number of bits of a natural the type checker computes
/// (`2 ^ 100000000` does not reduce).
const MAX_BITS: usize = 1 << 20;

/// A natural number of any size (little-endian 32-bit limbs, no high zero
/// limbs).
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Nat(Vec<u32>);

impl Ord for Nat {
    fn cmp(&self, o: &Nat) -> Ordering {
        cirka_bigint::cmp_mag(&self.0, &o.0)
    }
}

impl PartialOrd for Nat {
    fn partial_cmp(&self, o: &Nat) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

impl Nat {
    fn from_limbs(mut v: Vec<u32>) -> Nat {
        while v.last() == Some(&0) {
            v.pop();
        }
        Nat(v)
    }

    pub(crate) fn from_u128(mut n: u128) -> Nat {
        let mut v = Vec::new();
        while n > 0 {
            v.push(n as u32);
            n >>= 32;
        }
        Nat(v)
    }

    pub(crate) fn zero() -> Nat {
        Nat(Vec::new())
    }

    pub(crate) fn one() -> Nat {
        Nat(vec![1])
    }

    pub(crate) fn is_zero(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn is_one(&self) -> bool {
        self.0 == [1]
    }

    /// The value when it fits in an `i64`.
    pub(crate) fn to_i64(&self) -> Option<i64> {
        match self.0.len() {
            0 => Some(0),
            1 => Some(i64::from(self.0[0])),
            2 => i64::try_from(u64::from(self.0[0]) | (u64::from(self.0[1]) << 32)).ok(),
            _ => None,
        }
    }

    /// The number of bits (0 for zero).
    pub(crate) fn bits(&self) -> usize {
        match self.0.last() {
            None => 0,
            Some(h) => (self.0.len() - 1) * 32 + (32 - h.leading_zeros() as usize),
        }
    }

    /// Decimal digits (`None` for anything else).
    pub(crate) fn parse(s: &str) -> Option<Nat> {
        if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let mut out = vec![0u32; cirka_bigint::from_decimal_len(s.len())];
        let n = cirka_bigint::from_decimal(s.as_bytes(), &mut out)?;
        out.truncate(n);
        Some(Nat::from_limbs(out))
    }

    pub(crate) fn to_decimal(&self) -> String {
        let mut tmp = vec![0u32; self.0.len().max(1)];
        let mut out = vec![0u8; cirka_bigint::decimal_len(self.0.len().max(1))];
        let n = cirka_bigint::to_decimal(
            cirka_bigint::Int {
                neg: false,
                mag: &self.0,
            },
            &mut tmp,
            &mut out,
        );
        String::from_utf8_lossy(&out[..n]).into_owned()
    }

    pub(crate) fn add(&self, o: &Nat) -> Nat {
        let mut out = vec![0u32; self.0.len().max(o.0.len()) + 1];
        let n = cirka_bigint::add_mag(&self.0, &o.0, &mut out);
        out.truncate(n);
        Nat::from_limbs(out)
    }

    /// `self - o` when it is a natural.
    pub(crate) fn sub(&self, o: &Nat) -> Option<Nat> {
        if self < o {
            return None;
        }
        let mut out = vec![0u32; self.0.len()];
        let n = cirka_bigint::sub_mag(&self.0, &o.0, &mut out);
        out.truncate(n);
        Some(Nat::from_limbs(out))
    }

    /// `self * o` when it is not too large.
    pub(crate) fn mul(&self, o: &Nat) -> Option<Nat> {
        if self.is_zero() || o.is_zero() {
            return Some(Nat::zero());
        }
        if self.bits() + o.bits() > MAX_BITS + 1 {
            return None;
        }
        let mut out = vec![0u32; self.0.len() + o.0.len()];
        let n = cirka_bigint::mul_mag(&self.0, &o.0, &mut out);
        out.truncate(n);
        Some(Nat::from_limbs(out))
    }

    /// The quotient and the remainder (`None` when `o` is zero).
    pub(crate) fn divrem(&self, o: &Nat) -> Option<(Nat, Nat)> {
        if o.is_zero() {
            return None;
        }
        if self < o {
            return Some((Nat::zero(), self.clone()));
        }
        let mut q = vec![0u32; self.0.len() + 1];
        let mut r = vec![0u32; o.0.len()];
        let mut scratch = vec![0u32; cirka_bigint::divrem_scratch_len(self.0.len(), o.0.len())];
        let (qn, rn) = cirka_bigint::divrem_mag(&self.0, &o.0, &mut q, &mut r, &mut scratch);
        q.truncate(qn);
        r.truncate(rn);
        Some((Nat::from_limbs(q), Nat::from_limbs(r)))
    }

    /// `self ^ e` when it is not too large.
    pub(crate) fn pow(&self, e: &Nat) -> Option<Nat> {
        if e.is_zero() || self.is_one() {
            return Some(Nat::one());
        }
        if self.is_zero() {
            return Some(Nat::zero());
        }
        let e = e.to_i64()?;
        if (self.bits() as i64 - 1).saturating_mul(e) > MAX_BITS as i64 {
            return None;
        }
        let mut r = Nat::one();
        let mut b = self.clone();
        let mut e = e;
        while e > 0 {
            if e & 1 == 1 {
                r = r.mul(&b)?;
            }
            e >>= 1;
            if e > 0 {
                b = b.mul(&b)?;
            }
        }
        Some(r)
    }

    /// The integer logarithm in base 2 (`None` for zero).
    pub(crate) fn log2(&self) -> Option<Nat> {
        let b = self.bits();
        (b > 0).then(|| Nat::from_u128((b - 1) as u128))
    }
}

// ---- literal names ----

/// The type constructor of a natural number.
pub(crate) fn nat_ty(n: &Nat) -> Ty {
    Ty::Con(n.to_decimal())
}

/// The type constructor of a string.
pub(crate) fn symbol_ty(s: &str) -> Ty {
    Ty::Con(format!("\"{s}"))
}

/// Whether a type constructor's name is a literal's.
pub(crate) fn is_lit_name(c: &str) -> bool {
    c.starts_with(|ch: char| ch.is_ascii_digit() || ch == '"')
}

/// The natural number a type is, if it is a literal.
pub(crate) fn nat_of(t: &Ty) -> Option<Nat> {
    match t {
        Ty::Con(c) if c.starts_with(|ch: char| ch.is_ascii_digit()) => Nat::parse(c),
        _ => None,
    }
}

/// The string a type is, if it is a literal.
pub(crate) fn symbol_of(t: &Ty) -> Option<&str> {
    match t {
        Ty::Con(c) => c.strip_prefix('"'),
        _ => None,
    }
}

/// The kind of the literal named `c`.
pub(crate) fn lit_kind(c: &str) -> Option<&'static str> {
    if c.starts_with(|ch: char| ch.is_ascii_digit()) {
        Some(NATURAL)
    } else if c.starts_with('"') {
        Some(SYMBOL)
    } else {
        None
    }
}

/// How a literal's name is shown: the number, or the string as Haskell
/// shows it.
pub(crate) fn show_lit(c: &str) -> String {
    match c.strip_prefix('"') {
        Some(s) => show_string(s),
        None => c.to_string(),
    }
}

/// A string as Haskell's `show` writes it.
pub(crate) fn show_string(s: &str) -> String {
    let mut out = String::from("\"");
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if (' '..='~').contains(&c) => out.push(c),
            c => {
                out.push_str(&format!("\\{}", c as u32));
                if chars.peek().is_some_and(|n| n.is_ascii_digit()) {
                    out.push_str("\\&");
                }
            }
        }
    }
    out.push('"');
    out
}

// ---- the built-in definitions ----

/// The definitions whose bodies the type checker gives (their library
/// bodies are placeholders): `withKnownNat` / `withKnownSymbol` make the
/// dictionary of a single-method class from the method's value, which no
/// source expression can name; the private `unsafeNatEq` /
/// `unsafeSymbolEq` are the equalities `sameNat` / `sameSymbol` have shown
/// by comparing the values.
impl crate::infer::Tc {
    pub(crate) fn builtin_body(&mut self, name: &str, ty: &Ty) -> Option<crate::tast::Expr> {
        use crate::tast::Expr;
        match name {
            "GHC.TypeNats.withKnownNat" | "GHC.TypeLits.withKnownSymbol" => {
                // \s k -> k (Class$Dict s)
                let class = if name.ends_with("Nat") {
                    KNOWN_NAT
                } else {
                    KNOWN_SYMBOL
                };
                let Ty::Fun(st, rest) = ty else { return None };
                let Ty::Fun(kt, _) = &**rest else { return None };
                let (_, args) = st.spine();
                let n = (*args.first()?).clone();
                let s = self.fresh_name("s");
                let k = self.fresh_name("k");
                let dict = Expr::App(
                    Box::new(Expr::Con(format!("{class}$Dict"), vec![n])),
                    Box::new(Expr::Local(s.clone(), (**st).clone())),
                );
                let call = Expr::App(
                    Box::new(Expr::Global(k.clone(), Vec::new())),
                    Box::new(dict),
                );
                Some(Expr::Lam(
                    s,
                    (**st).clone(),
                    Box::new(Expr::Lam(k, (**kt).clone(), Box::new(call))),
                ))
            }
            "GHC.TypeNats.unsafeNatEq" | "GHC.TypeLits.unsafeSymbolEq" => {
                // Refl at `a :~: a`, cast to `a :~: b`.
                let (_, args) = ty.spine();
                let a = (*args.first()?).clone();
                let refl = Expr::Con(REFL.into(), vec![a.clone(), a]);
                Some(Expr::Coerce(Box::new(refl), ty.clone()))
            }
            _ => None,
        }
    }
}

// ---- the built-in families ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Builtin {
    Add,
    Mul,
    Pow,
    Sub,
    Div,
    Mod,
    Log2,
    CmpNat,
    Leq,
    AppendSymbol,
    CmpSymbol,
}

impl Builtin {
    /// The number of arguments.
    pub(crate) fn arity(self) -> usize {
        if self == Builtin::Log2 { 1 } else { 2 }
    }

    /// Whether it is an operation on naturals with a natural result.
    pub(crate) fn is_arith(self) -> bool {
        use Builtin::*;
        matches!(self, Add | Mul | Pow | Sub | Div | Mod | Log2)
    }
}

/// The built-in family of a family's full name.
pub(crate) fn builtin_family(name: &str) -> Option<Builtin> {
    use Builtin::*;
    Some(match name {
        "GHC.TypeNats.+" => Add,
        "GHC.TypeNats.*" => Mul,
        "GHC.TypeNats.^" => Pow,
        "GHC.TypeNats.-" => Sub,
        "GHC.TypeNats.Div" => Div,
        "GHC.TypeNats.Mod" => Mod,
        "GHC.TypeNats.Log2" => Log2,
        "GHC.TypeNats.CmpNat" => CmpNat,
        "GHC.TypeNats.<=?" => Leq,
        "GHC.TypeLits.AppendSymbol" => AppendSymbol,
        "GHC.TypeLits.CmpSymbol" => CmpSymbol,
        _ => return None,
    })
}

/// The promoted `Ordering` of a comparison.
fn ordering_ty(o: Ordering) -> Ty {
    Ty::Con(
        match o {
            Ordering::Less => "'Cirka.Base.LT",
            Ordering::Equal => "'Cirka.Base.EQ",
            Ordering::Greater => "'Cirka.Base.GT",
        }
        .to_string(),
    )
}

/// The promoted `Bool`.
fn bool_ty(b: bool) -> Ty {
    Ty::Con(
        if b {
            "'Cirka.Prim.True"
        } else {
            "'Cirka.Prim.False"
        }
        .to_string(),
    )
}

/// One reduction of a built-in family applied to normal arguments: the
/// value when the arguments are literals, or GHC's rules for a unit, a zero
/// and equal arguments (`0 + x = x`, `x * 1 = x`, `x - x = 0`, `CmpNat x x
/// = 'EQ`). `None` when it does not reduce (yet).
pub(crate) fn reduce(b: Builtin, args: &[Ty]) -> Option<Ty> {
    use Builtin::*;
    let n = |i: usize| args.get(i).and_then(nat_of);
    let (x, y) = (n(0), n(1));
    let same = args.len() == 2 && args[0] == args[1];
    let is = |v: &Option<Nat>, k: u128| v.as_ref().is_some_and(|v| *v == Nat::from_u128(k));
    match b {
        Add => match (&x, &y) {
            (Some(a), Some(b)) => Some(nat_ty(&a.add(b))),
            _ if is(&x, 0) => Some(args[1].clone()),
            _ if is(&y, 0) => Some(args[0].clone()),
            _ => None,
        },
        Mul => match (&x, &y) {
            (Some(a), Some(b)) => a.mul(b).map(|r| nat_ty(&r)),
            _ if is(&x, 0) || is(&y, 0) => Some(nat_ty(&Nat::zero())),
            _ if is(&x, 1) => Some(args[1].clone()),
            _ if is(&y, 1) => Some(args[0].clone()),
            _ => None,
        },
        Pow => match (&x, &y) {
            (Some(a), Some(b)) => a.pow(b).map(|r| nat_ty(&r)),
            _ if is(&y, 0) || is(&x, 1) => Some(nat_ty(&Nat::one())),
            _ if is(&y, 1) => Some(args[0].clone()),
            _ => None,
        },
        Sub => match (&x, &y) {
            (Some(a), Some(b)) => a.sub(b).map(|r| nat_ty(&r)),
            _ if is(&y, 0) => Some(args[0].clone()),
            _ if same => Some(nat_ty(&Nat::zero())),
            // Termwise, when every term of `y` is in `x` (`(n + 3) - 1 =
            // n + 2`).
            _ => to_poly(&args[0])
                .sub(&to_poly(&args[1]))
                .map(|p| from_poly(&p)),
        },
        Div => match (&x, &y) {
            (Some(a), Some(b)) => a.divrem(b).map(|(q, _)| nat_ty(&q)),
            _ if is(&y, 1) => Some(args[0].clone()),
            _ => None,
        },
        Mod => match (&x, &y) {
            (Some(a), Some(b)) => a.divrem(b).map(|(_, r)| nat_ty(&r)),
            _ if is(&y, 1) => Some(nat_ty(&Nat::zero())),
            _ => None,
        },
        Log2 => x.and_then(|a| a.log2()).map(|r| nat_ty(&r)),
        CmpNat => match (&x, &y) {
            (Some(a), Some(b)) => Some(ordering_ty(a.cmp(b))),
            _ if same => Some(ordering_ty(Ordering::Equal)),
            _ => None,
        },
        Leq => match (&x, &y) {
            (Some(a), Some(b)) => Some(bool_ty(a <= b)),
            _ if same || is(&x, 0) => Some(bool_ty(true)),
            _ => None,
        },
        AppendSymbol => {
            let (s, t) = (symbol_of(&args[0]), symbol_of(&args[1]));
            match (s, t) {
                (Some(a), Some(b)) => Some(symbol_ty(&format!("{a}{b}"))),
                (Some(""), _) => Some(args[1].clone()),
                (_, Some("")) => Some(args[0].clone()),
                _ => None,
            }
        }
        CmpSymbol => match (symbol_of(&args[0]), symbol_of(&args[1])) {
            (Some(a), Some(b)) => Some(ordering_ty(a.chars().cmp(b.chars()))),
            _ if same => Some(ordering_ty(Ordering::Equal)),
            _ => None,
        },
    }
}

// ---- polynomials (14-achc-advanced.md §2.9, rules 3 and 4) ----

/// The most terms of a polynomial: a larger sum or product is an atom.
const MAX_TERMS: usize = 64;
/// The largest literal exponent of a sum that is expanded (`(a + 1) ^ 3`).
const MAX_EXPAND: u32 = 16;

/// A monomial: atoms (keyed by their rendering) with their exponents,
/// sorted; the constant monomial is empty.
type Mono = Vec<(String, u32)>;

/// A polynomial with natural coefficients over atoms: the types of kind
/// `Nat` that are not literals, sums, products or powers with a literal
/// exponent (variables, metas, stuck applications such as `n - 1`).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Poly {
    terms: BTreeMap<Mono, Nat>,
    atoms: BTreeMap<String, Ty>,
}

impl Poly {
    fn constant(n: Nat) -> Poly {
        let mut p = Poly::default();
        if !n.is_zero() {
            p.terms.insert(Vec::new(), n);
        }
        p
    }

    fn atom(t: Ty) -> Poly {
        let key = format!("{t:?}");
        let mut p = Poly::default();
        p.terms.insert(vec![(key.clone(), 1)], Nat::one());
        p.atoms.insert(key, t);
        p
    }

    fn is_zero(&self) -> bool {
        self.terms.is_empty()
    }

    /// The polynomial's value when it is a constant.
    fn as_constant(&self) -> Option<Nat> {
        match self.terms.len() {
            0 => Some(Nat::zero()),
            1 => self.terms.get(&Vec::new()).cloned(),
            _ => None,
        }
    }

    /// The constant term.
    fn constant_term(&self) -> Nat {
        self.terms
            .get(&Vec::new())
            .cloned()
            .unwrap_or_else(Nat::zero)
    }

    /// The atom of a polynomial that is one atom (coefficient and exponent
    /// 1).
    fn as_atom(&self) -> Option<&Ty> {
        let (m, c) = self.terms.iter().next()?;
        match m.as_slice() {
            [(k, 1)] if self.terms.len() == 1 && c.is_one() => self.atoms.get(k),
            _ => None,
        }
    }

    /// The single term `c * m` of a polynomial without a constant.
    fn as_term(&self) -> Option<(&Mono, &Nat)> {
        match self.terms.iter().next() {
            Some((m, c)) if self.terms.len() == 1 && !m.is_empty() => Some((m, c)),
            _ => None,
        }
    }

    fn join_atoms(&mut self, o: &Poly) {
        for (k, t) in &o.atoms {
            self.atoms.entry(k.clone()).or_insert_with(|| t.clone());
        }
    }

    fn add(&self, o: &Poly) -> Option<Poly> {
        let mut r = self.clone();
        for (m, c) in &o.terms {
            let e = r.terms.entry(m.clone()).or_insert_with(Nat::zero);
            *e = e.add(c);
        }
        r.join_atoms(o);
        (r.terms.len() <= MAX_TERMS).then_some(r)
    }

    /// `self - o` when every term of `o` is in `self` with a coefficient
    /// at most its own.
    fn sub(&self, o: &Poly) -> Option<Poly> {
        let mut r = self.clone();
        for (m, c) in &o.terms {
            let d = r.terms.get(m)?.sub(c)?;
            if d.is_zero() {
                r.terms.remove(m);
            } else {
                r.terms.insert(m.clone(), d);
            }
        }
        Some(r)
    }

    fn mul(&self, o: &Poly) -> Option<Poly> {
        if self.terms.len() * o.terms.len() > MAX_TERMS * 4 {
            return None;
        }
        let mut r = Poly::default();
        for (m1, c1) in &self.terms {
            for (m2, c2) in &o.terms {
                let m = mono_mul(m1, m2)?;
                let c = c1.mul(c2)?;
                let e = r.terms.entry(m).or_insert_with(Nat::zero);
                *e = e.add(&c);
            }
        }
        r.atoms = self.atoms.clone();
        r.join_atoms(o);
        (r.terms.len() <= MAX_TERMS).then_some(r)
    }

    fn pow(&self, e: u32) -> Option<Poly> {
        // One term: its coefficient and exponents raised.
        if self.terms.len() == 1 {
            let (m, c) = self.terms.iter().next()?;
            let c = c.pow(&Nat::from_u128(u128::from(e)))?;
            let m: Option<Mono> = m
                .iter()
                .map(|(k, x)| x.checked_mul(e).map(|x| (k.clone(), x)))
                .collect();
            let mut r = Poly::default();
            let m = m?;
            if e == 0 {
                r.terms.insert(Vec::new(), Nat::one());
            } else {
                r.terms.insert(m, c);
                r.atoms = self.atoms.clone();
            }
            return Some(r);
        }
        if e > MAX_EXPAND {
            return None;
        }
        let mut r = Poly::constant(Nat::one());
        for _ in 0..e {
            r = r.mul(self)?;
        }
        Some(r)
    }

    /// The terms: the atoms with their exponents, and the coefficient.
    pub(crate) fn term_list(&self) -> Vec<(Vec<(Ty, u32)>, Nat)> {
        self.terms
            .iter()
            .map(|(m, c)| {
                let atoms = m
                    .iter()
                    .map(|(k, e)| {
                        (
                            self.atoms
                                .get(k)
                                .cloned()
                                .unwrap_or_else(|| Ty::Con(k.clone())),
                            *e,
                        )
                    })
                    .collect();
                (atoms, c.clone())
            })
            .collect()
    }

    /// Whether the meta `m` occurs in an atom.
    fn mentions_meta(&self, m: u32) -> bool {
        self.atoms.values().any(|t| ty_mentions_meta(t, m))
    }

    /// Whether the type variable `v` occurs in an atom.
    fn mentions_var(&self, v: &str) -> bool {
        self.atoms.values().any(|t| {
            let mut vs = Vec::new();
            t.vars(&mut vs);
            vs.iter().any(|x| x == v)
        })
    }
}

fn ty_mentions_meta(t: &Ty, m: u32) -> bool {
    match t {
        Ty::Meta(x) => *x == m,
        Ty::Var(_) | Ty::Con(_) => false,
        Ty::App(a, b) | Ty::Fun(a, b) => ty_mentions_meta(a, m) || ty_mentions_meta(b, m),
        Ty::Forall(_, b) => ty_mentions_meta(b, m),
    }
}

fn mono_mul(a: &Mono, b: &Mono) -> Option<Mono> {
    let mut r = a.clone();
    for (k, e) in b {
        match r.iter_mut().find(|(x, _)| x == k) {
            Some((_, x)) => *x = x.checked_add(*e)?,
            None => r.push((k.clone(), *e)),
        }
    }
    r.sort();
    Some(r)
}

/// Whether a type is an application of a built-in family on naturals
/// (`+`, `*`, `^`, `-`, `Div`, `Mod`, `Log2`).
pub fn is_nat_arith(t: &Ty) -> bool {
    let (h, args) = t.spine();
    matches!(h, Ty::Con(c) if builtin_family(c).is_some_and(|b| b.arity() == args.len() && b.is_arith()))
}

/// The polynomial of a type of kind `Nat` (zonked and reduced).
pub(crate) fn to_poly(t: &Ty) -> Poly {
    if let Some(n) = nat_of(t) {
        return Poly::constant(n);
    }
    let (h, args) = t.spine();
    if let Ty::Con(c) = h
        && args.len() == 2
    {
        let r = match builtin_family(c) {
            Some(Builtin::Add) => to_poly(args[0]).add(&to_poly(args[1])),
            Some(Builtin::Mul) => to_poly(args[0]).mul(&to_poly(args[1])),
            Some(Builtin::Pow) => nat_of(args[1])
                .and_then(|e| e.to_i64())
                .and_then(|e| u32::try_from(e).ok())
                .and_then(|e| to_poly(args[0]).pow(e)),
            _ => None,
        };
        if let Some(p) = r {
            return p;
        }
    }
    Poly::atom(canon_atom(t))
}

/// An atom with the arguments of a built-in family in normal form
/// (`Div (1 + n) 2` and `Div (n + 1) 2` are one atom).
fn canon_atom(t: &Ty) -> Ty {
    let (h, args) = t.spine();
    if let Ty::Con(c) = h
        && builtin_family(c).is_some_and(|b| b.is_arith() && b.arity() == args.len())
    {
        return Ty::con(c, args.iter().map(|a| from_poly(&to_poly(a))).collect());
    }
    t.clone()
}

/// The type of a polynomial: its terms summed in order with the constant
/// last (`n + 1`, `2 * n * m`).
pub(crate) fn from_poly(p: &Poly) -> Ty {
    let op = |f: &str, a: Ty, b: Ty| Ty::con(&format!("GHC.TypeNats.{f}"), vec![a, b]);
    let mut sum: Option<Ty> = None;
    let terms = p
        .terms
        .iter()
        .filter(|(m, _)| !m.is_empty())
        .chain(p.terms.iter().filter(|(m, _)| m.is_empty()));
    for (m, c) in terms {
        let mut term: Option<Ty> = (!c.is_one() || m.is_empty()).then(|| nat_ty(c));
        for (k, e) in m {
            let base = p
                .atoms
                .get(k)
                .cloned()
                .unwrap_or_else(|| Ty::Con(k.clone()));
            let f = if *e == 1 {
                base
            } else {
                op("^", base, nat_ty(&Nat::from_u128(u128::from(*e))))
            };
            term = Some(match term {
                Some(t) => op("*", t, f),
                None => f,
            });
        }
        let term = term.unwrap_or_else(|| nat_ty(&Nat::one()));
        sum = Some(match sum {
            Some(s) => op("+", s, term),
            None => term,
        });
    }
    sum.unwrap_or_else(|| nat_ty(&Nat::zero()))
}

/// `a` and `b` less their common part (for each monomial, the smaller
/// coefficient is taken from both).
fn cancel(a: &Poly, b: &Poly) -> (Poly, Poly) {
    let mut a = a.clone();
    let mut b = b.clone();
    let common: Vec<Mono> = a
        .terms
        .keys()
        .filter(|m| b.terms.contains_key(*m))
        .cloned()
        .collect();
    for m in common {
        let (x, y) = (a.terms[&m].clone(), b.terms[&m].clone());
        let k = if x < y { x.clone() } else { y.clone() };
        for (p, v) in [(&mut a, x), (&mut b, y)] {
            match v.sub(&k) {
                Some(r) if !r.is_zero() => {
                    p.terms.insert(m.clone(), r);
                }
                _ => {
                    p.terms.remove(&m);
                }
            }
        }
    }
    (a, b)
}

/// Whether `a = b` cannot hold for any naturals in place of the atoms:
/// after the common part is taken, two different constants, or nothing
/// against a positive constant.
fn apart(a: &Poly, b: &Poly) -> bool {
    match (a.as_constant(), b.as_constant()) {
        (Some(x), Some(y)) => x != y,
        (Some(z), None) if z.is_zero() => !b.constant_term().is_zero(),
        (None, Some(z)) if z.is_zero() => !a.constant_term().is_zero(),
        _ => false,
    }
}

/// For the coverage of patterns: `Some(false)` when the types of kind
/// `Nat` cannot be equal, `Some(true)` when they may be, `None` when
/// neither is arithmetic.
pub fn nat_may_equal(a: &Ty, b: &Ty) -> Option<bool> {
    if !is_nat_arith(a) && !is_nat_arith(b) {
        return None;
    }
    let (l, r) = cancel(&to_poly(a), &to_poly(b));
    Some(!apart(&l, &r))
}

/// For the coverage of patterns: one-way matching of a constructor's
/// index `p` (with the existential variables `exists`) against a column's
/// type `t` of kind `Nat`. `None` when neither is arithmetic; otherwise
/// whether they may be equal and, when the index is an existential
/// variable plus a part of `t` (`k + 1` against `n + 2`), what the
/// variable is (`n + 1`).
pub fn nat_match(p: &Ty, t: &Ty, exists: &[String]) -> Option<(bool, Option<(String, Ty)>)> {
    if !is_nat_arith(p) && !is_nat_arith(t) {
        return None;
    }
    let (l, r) = cancel(&to_poly(p), &to_poly(t));
    if apart(&l, &r) {
        return Some((false, None));
    }
    if let Some(Ty::Var(v)) = l.as_atom()
        && exists.contains(v)
        && !r.mentions_var(v)
    {
        return Some((true, Some((v.clone(), from_poly(&r)))));
    }
    Some((true, None))
}

/// The `e`th root of `n` when it is exact.
fn exact_root(n: &Nat, e: u32) -> Option<Nat> {
    if e == 1 {
        return Some(n.clone());
    }
    // Binary search on the bits.
    let bits = n.bits() / e as usize + 1;
    let mut lo = Nat::zero();
    let mut hi = Nat::one();
    for _ in 0..bits {
        hi = hi.add(&hi);
    }
    // Invariant: lo^e <= n < hi^e.
    loop {
        let mid = lo.add(&hi).divrem(&Nat::from_u128(2))?.0;
        if mid == lo {
            break;
        }
        match mid.pow(&Nat::from_u128(u128::from(e))) {
            Some(p) if p <= *n => lo = mid,
            _ => hi = mid,
        }
    }
    (lo.pow(&Nat::from_u128(u128::from(e)))? == *n).then_some(lo)
}

/// The exact logarithm of `n` in base `b` (`b >= 2`).
fn exact_log(n: &Nat, b: &Nat) -> Option<Nat> {
    let mut k = 0u128;
    let mut p = Nat::one();
    while p < *n {
        p = p.mul(b)?;
        k += 1;
    }
    (p == *n).then(|| Nat::from_u128(k))
}

/// How an equality of the built-in families stands.
#[derive(Debug, PartialEq)]
pub(crate) enum NatEq {
    /// It holds.
    Holds,
    /// It cannot hold.
    Apart,
    /// These equalities between parts imply it (improvement, GHC's rules).
    Implies(Vec<(Ty, Ty)>),
    /// The metas take these values (rule 4 and improvement).
    Bind(Vec<(u32, Ty)>),
    /// Nothing is known yet.
    Stuck,
}

/// An equality of two normal types where one is an application of a
/// built-in family (14-achc-advanced.md §2.9): normalization as
/// polynomials (rule 4) and GHC's improvement (rule 3).
pub(crate) fn nat_eq(a: &Ty, b: &Ty) -> Option<NatEq> {
    if let Some(r) = symbol_eq(a, b).or_else(|| symbol_eq(b, a)) {
        return Some(r);
    }
    if let Some(r) = cmp_eq(a, b).or_else(|| cmp_eq(b, a)) {
        return Some(r);
    }
    if !is_nat_arith(a) && !is_nat_arith(b) {
        return None;
    }
    let (l, r) = cancel(&to_poly(a), &to_poly(b));
    if l.is_zero() && r.is_zero() {
        return Some(NatEq::Holds);
    }
    if apart(&l, &r) {
        return Some(NatEq::Apart);
    }
    // A meta alone is the other side.
    for (x, y) in [(&l, &r), (&r, &l)] {
        if let Some(Ty::Meta(m)) = x.as_atom()
            && !y.mentions_meta(*m)
        {
            return Some(NatEq::Bind(vec![(*m, from_poly(y))]));
        }
    }
    for (x, y) in [(&l, &r), (&r, &l)] {
        // `x - y ~ p` is `x ~ p + y` (`-` is defined only then).
        if let Some(t) = x.as_atom()
            && let (Ty::Con(c), args) = t.spine()
            && builtin_family(c) == Some(Builtin::Sub)
            && args.len() == 2
            && let Some(sum) = y.add(&to_poly(args[1]))
        {
            return Some(NatEq::Implies(vec![(args[0].clone(), from_poly(&sum))]));
        }
        let Some(k) = y.as_constant() else { continue };
        // Every atom of a sum that is zero is zero.
        if k.is_zero() {
            let mut binds = Vec::new();
            for m in x.terms.keys() {
                if let [(key, _)] = m.as_slice()
                    && let Some(Ty::Meta(v)) = x.atoms.get(key)
                {
                    binds.push((*v, nat_ty(&Nat::zero())));
                }
            }
            if !binds.is_empty() {
                return Some(NatEq::Bind(binds));
            }
            continue;
        }
        // `c * x ^ e ~ k`, `c * x * y ~ c`, `b ^ y ~ k`.
        if let Some((m, c)) = x.as_term() {
            let Some((q, rem)) = k.divrem(c) else {
                continue;
            };
            if !rem.is_zero() {
                return Some(NatEq::Apart);
            }
            match m.as_slice() {
                [(key, e)] => {
                    let atom = x.atoms.get(key).cloned();
                    match exact_root(&q, *e) {
                        None => return Some(NatEq::Apart),
                        Some(v) => {
                            if let Some(Ty::Meta(mv)) = atom {
                                return Some(NatEq::Bind(vec![(mv, nat_ty(&v))]));
                            }
                            if let Some(t) = atom
                                && let (Ty::Con(f), args) = t.spine()
                                && builtin_family(f) == Some(Builtin::Pow)
                                && args.len() == 2
                                && *e == 1
                                && let Some(base) = nat_of(args[0])
                                && base > Nat::one()
                            {
                                return Some(match exact_log(&v, &base) {
                                    Some(y) => NatEq::Implies(vec![(args[1].clone(), nat_ty(&y))]),
                                    None => NatEq::Apart,
                                });
                            }
                        }
                    }
                }
                atoms if q.is_one() => {
                    let binds: Vec<(u32, Ty)> = atoms
                        .iter()
                        .filter_map(|(key, _)| match x.atoms.get(key) {
                            Some(Ty::Meta(v)) => Some((*v, nat_ty(&Nat::one()))),
                            _ => None,
                        })
                        .collect();
                    if !binds.is_empty() {
                        return Some(NatEq::Bind(binds));
                    }
                }
                _ => {}
            }
        }
    }
    Some(NatEq::Stuck)
}

/// GHC's improvement of `AppendSymbol` against a literal: `AppendSymbol
/// "ab" y ~ "abc"` gives `y ~ "c"`.
fn symbol_eq(a: &Ty, b: &Ty) -> Option<NatEq> {
    let (Ty::Con(c), args) = a.spine() else {
        return None;
    };
    if builtin_family(c) != Some(Builtin::AppendSymbol) || args.len() != 2 {
        return None;
    }
    let s = symbol_of(b)?;
    let (x, y) = (args[0], args[1]);
    if let Some(p) = symbol_of(x) {
        return Some(match s.strip_prefix(p) {
            Some(rest) => NatEq::Implies(vec![(y.clone(), symbol_ty(rest))]),
            None => NatEq::Apart,
        });
    }
    if let Some(q) = symbol_of(y) {
        return Some(match s.strip_suffix(q) {
            Some(rest) => NatEq::Implies(vec![(x.clone(), symbol_ty(rest))]),
            None => NatEq::Apart,
        });
    }
    if s.is_empty() {
        return Some(NatEq::Implies(vec![
            (x.clone(), symbol_ty("")),
            (y.clone(), symbol_ty("")),
        ]));
    }
    Some(NatEq::Stuck)
}

/// GHC's improvement of comparisons: `CmpNat x y ~ 'EQ` and `CmpSymbol x
/// y ~ 'EQ` give `x ~ y`; `(x <=? 0) ~ 'True` gives `x ~ 0`.
fn cmp_eq(a: &Ty, b: &Ty) -> Option<NatEq> {
    let (Ty::Con(c), args) = a.spine() else {
        return None;
    };
    let f = builtin_family(c)?;
    if args.len() != 2 {
        return None;
    }
    match f {
        Builtin::CmpNat | Builtin::CmpSymbol if *b == ordering_ty(Ordering::Equal) => {
            Some(NatEq::Implies(vec![(args[0].clone(), args[1].clone())]))
        }
        Builtin::Leq if *b == bool_ty(true) && nat_of(args[1]).is_some_and(|n| n.is_zero()) => {
            Some(NatEq::Implies(vec![(
                args[0].clone(),
                nat_ty(&Nat::zero()),
            )]))
        }
        Builtin::CmpNat | Builtin::CmpSymbol | Builtin::Leq => Some(NatEq::Stuck),
        _ => None,
    }
}

/// A given equality of naturals (14-achc-advanced.md §2.9, rule 4): after
/// the common part is taken, `Some(None)` when it holds, `Some(Some(..))`
/// with a rigid variable and what it is when one side is that variable
/// alone, `None` when the sides cannot be equal; `Some(None)` when nothing
/// more is known.
pub(crate) fn given_nat(a: &Ty, b: &Ty) -> Option<Option<(String, Ty)>> {
    let (l, r) = cancel(&to_poly(a), &to_poly(b));
    if apart(&l, &r) {
        return None;
    }
    for (x, y) in [(&l, &r), (&r, &l)] {
        if let Some(Ty::Var(v)) = x.as_atom()
            && !y.mentions_var(v)
        {
            return Some(Some((v.clone(), from_poly(y))));
        }
    }
    Some(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(s: &str) -> Nat {
        Nat::parse(s).unwrap()
    }

    #[test]
    fn naturals() {
        let big = n("123456789012345678901234567890");
        assert_eq!(big.to_decimal(), "123456789012345678901234567890");
        assert_eq!(n("0").to_decimal(), "0");
        assert_eq!(
            big.add(&n("10")).to_decimal(),
            "123456789012345678901234567900"
        );
        assert_eq!(n("5").sub(&n("7")), None);
        assert_eq!(
            big.mul(&big).unwrap().to_decimal(),
            "15241578753238836750495351562536198787501905199875019052100"
        );
        let (q, r) = big.divrem(&n("1000000007")).unwrap();
        assert_eq!(q.mul(&n("1000000007")).unwrap().add(&r), big);
        assert_eq!(
            n("2").pow(&n("100")).unwrap().to_decimal(),
            "1267650600228229401496703205376"
        );
        assert_eq!(n("2").pow(&n("100000000")), None);
        assert_eq!(n("1024").log2().unwrap().to_decimal(), "10");
        assert_eq!(n("1023").log2().unwrap().to_decimal(), "9");
        assert_eq!(n("0").log2(), None);
        assert_eq!(n("9223372036854775807").to_i64(), Some(i64::MAX));
        assert_eq!(n("9223372036854775808").to_i64(), None);
    }

    #[test]
    fn reductions() {
        let v = || Ty::Var("x".into());
        let lit = |k: u128| nat_ty(&Nat::from_u128(k));
        assert_eq!(reduce(Builtin::Add, &[lit(2), lit(3)]), Some(lit(5)));
        assert_eq!(reduce(Builtin::Add, &[lit(0), v()]), Some(v()));
        assert_eq!(reduce(Builtin::Add, &[v(), lit(1)]), None);
        assert_eq!(reduce(Builtin::Sub, &[lit(2), lit(3)]), None);
        assert_eq!(reduce(Builtin::Sub, &[v(), v()]), Some(lit(0)));
        assert_eq!(reduce(Builtin::Mul, &[v(), lit(0)]), Some(lit(0)));
        assert_eq!(reduce(Builtin::Div, &[lit(7), lit(0)]), None);
        assert_eq!(reduce(Builtin::Mod, &[lit(7), lit(3)]), Some(lit(1)));
        assert_eq!(reduce(Builtin::Log2, &[lit(8)]), Some(lit(3)));
        assert_eq!(
            reduce(Builtin::CmpNat, &[lit(2), lit(10)]),
            Some(Ty::Con("'Cirka.Base.LT".into()))
        );
        assert_eq!(
            reduce(Builtin::Leq, &[lit(0), v()]),
            Some(Ty::Con("'Cirka.Prim.True".into()))
        );
        assert_eq!(
            reduce(Builtin::AppendSymbol, &[symbol_ty("ab"), symbol_ty("c")]),
            Some(symbol_ty("abc"))
        );
        assert_eq!(
            reduce(Builtin::CmpSymbol, &[symbol_ty("b"), symbol_ty("ab")]),
            Some(Ty::Con("'Cirka.Base.GT".into()))
        );
        assert_eq!(show_lit("\"a\"b\n\u{e9}1"), "\"a\\\"b\\n\\233\\&1\"");
        // Termwise subtraction.
        assert_eq!(
            reduce(Builtin::Sub, &[add(v(), lit(3)), lit(1)]),
            Some(add(v(), lit(2)))
        );
        assert_eq!(reduce(Builtin::Sub, &[add(v(), lit(3)), lit(4)]), None);
    }

    fn lit(k: u128) -> Ty {
        nat_ty(&Nat::from_u128(k))
    }

    fn var(s: &str) -> Ty {
        Ty::Var(s.into())
    }

    fn op(f: &str, a: Ty, b: Ty) -> Ty {
        Ty::con(&format!("GHC.TypeNats.{f}"), vec![a, b])
    }

    fn add(a: Ty, b: Ty) -> Ty {
        op("+", a, b)
    }

    fn mul(a: Ty, b: Ty) -> Ty {
        op("*", a, b)
    }

    fn append(a: Ty, b: Ty) -> Ty {
        Ty::con("GHC.TypeLits.AppendSymbol", vec![a, b])
    }

    #[test]
    fn polynomials() {
        let (n, m) = (var("n"), var("m"));
        // `(n + 1) + m` and `(n + m) + 1`.
        assert_eq!(
            to_poly(&add(add(n.clone(), lit(1)), m.clone())),
            to_poly(&add(add(n.clone(), m.clone()), lit(1)))
        );
        // `(n + 1) ^ 2` and `n * n + 2 * n + 1`.
        assert_eq!(
            to_poly(&op("^", add(n.clone(), lit(1)), lit(2))),
            to_poly(&add(
                add(mul(n.clone(), n.clone()), mul(lit(2), n.clone())),
                lit(1)
            ))
        );
        // An atom's arithmetic arguments are in normal form.
        assert_eq!(
            to_poly(&op("-", add(lit(1), n.clone()), m.clone())),
            to_poly(&op("-", add(n.clone(), lit(1)), m.clone()))
        );
        assert_eq!(
            from_poly(&to_poly(&add(lit(1), mul(n.clone(), lit(2))))),
            add(mul(lit(2), n.clone()), lit(1))
        );
        assert_eq!(from_poly(&to_poly(&mul(n.clone(), lit(0)))), lit(0));
    }

    #[test]
    fn improvement() {
        let (n, m) = (var("n"), var("m"));
        let meta = |k: u32| Ty::Meta(k);
        let bind = |k: u32, t: Ty| Some(NatEq::Bind(vec![(k, t)]));
        let implies = |a: Ty, b: Ty| Some(NatEq::Implies(vec![(a, b)]));
        assert_eq!(nat_eq(&add(meta(1), lit(3)), &lit(5)), bind(1, lit(2)));
        assert_eq!(nat_eq(&add(meta(1), lit(5)), &lit(3)), Some(NatEq::Apart));
        assert_eq!(nat_eq(&mul(meta(1), lit(2)), &lit(8)), bind(1, lit(4)));
        assert_eq!(nat_eq(&mul(meta(1), lit(2)), &lit(7)), Some(NatEq::Apart));
        assert_eq!(nat_eq(&op("^", meta(1), lit(2)), &lit(9)), bind(1, lit(3)));
        assert_eq!(
            nat_eq(&op("^", meta(1), lit(2)), &lit(10)),
            Some(NatEq::Apart)
        );
        assert_eq!(
            nat_eq(&op("^", lit(2), meta(1)), &lit(8)),
            implies(meta(1), lit(3))
        );
        assert_eq!(
            nat_eq(&op("^", lit(2), meta(1)), &lit(12)),
            Some(NatEq::Apart)
        );
        assert_eq!(
            nat_eq(&op("-", meta(1), lit(2)), &lit(3)),
            implies(meta(1), lit(5))
        );
        assert_eq!(
            nat_eq(&add(meta(1), meta(2)), &lit(0)),
            Some(NatEq::Bind(vec![(1, lit(0)), (2, lit(0))]))
        );
        assert_eq!(
            nat_eq(&mul(meta(1), meta(2)), &lit(1)),
            Some(NatEq::Bind(vec![(1, lit(1)), (2, lit(1))]))
        );
        // A meta alone is bound before `-` is improved.
        assert_eq!(
            nat_eq(&op("-", n.clone(), lit(1)), &meta(1)),
            bind(1, op("-", n.clone(), lit(1)))
        );
        assert_eq!(
            nat_eq(
                &add(add(n.clone(), lit(1)), m.clone()),
                &add(add(n.clone(), m.clone()), lit(1))
            ),
            Some(NatEq::Holds)
        );
        assert_eq!(
            nat_eq(&add(n.clone(), lit(1)), &add(m.clone(), lit(1))),
            Some(NatEq::Stuck)
        );
        assert_eq!(nat_eq(&n, &m), None);
        let s = |x: &str| symbol_ty(x);
        assert_eq!(
            nat_eq(&append(s("ab"), meta(1)), &s("abc")),
            implies(meta(1), s("c"))
        );
        assert_eq!(
            nat_eq(&append(s("ab"), meta(1)), &s("xc")),
            Some(NatEq::Apart)
        );
        assert_eq!(
            nat_eq(&append(meta(1), s("c")), &s("abc")),
            implies(meta(1), s("ab"))
        );
        assert_eq!(
            nat_eq(&append(meta(1), meta(2)), &s("")),
            Some(NatEq::Implies(vec![(meta(1), s("")), (meta(2), s(""))]))
        );
        let cmp = Ty::con("GHC.TypeNats.CmpNat", vec![n.clone(), m.clone()]);
        assert_eq!(
            nat_eq(&cmp, &ordering_ty(Ordering::Equal)),
            implies(n.clone(), m.clone())
        );
    }

    #[test]
    fn givens_and_coverage() {
        let (n, k) = (var("n"), var("k"));
        // `n + 1 ~ k + 1` refines a variable; `0 ~ n + 1` cannot hold.
        assert_eq!(
            given_nat(&add(n.clone(), lit(1)), &add(k.clone(), lit(1))),
            Some(Some(("n".into(), k.clone())))
        );
        assert_eq!(given_nat(&lit(0), &add(n.clone(), lit(1))), None);
        assert_eq!(
            given_nat(&add(n.clone(), lit(2)), &add(k.clone(), lit(1))),
            Some(Some(("k".into(), add(n.clone(), lit(1)))))
        );
        assert_eq!(given_nat(&mul(n.clone(), k.clone()), &lit(6)), Some(None));
        assert_eq!(nat_may_equal(&lit(0), &add(n.clone(), lit(1))), Some(false));
        assert_eq!(
            nat_may_equal(&mul(n.clone(), k.clone()), &lit(0)),
            Some(true)
        );
        assert_eq!(nat_may_equal(&n, &k), None);
        assert_eq!(
            nat_match(
                &add(k.clone(), lit(1)),
                &add(n.clone(), lit(2)),
                &["k".into()]
            ),
            Some((true, Some(("k".into(), add(n.clone(), lit(1))))))
        );
        assert_eq!(
            nat_match(&add(k.clone(), lit(1)), &lit(0), &["k".into()]),
            Some((false, None))
        );
    }
}
