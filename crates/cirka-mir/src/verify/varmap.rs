//! The verifier's map from variables to owned counts (06-ir.md §2.3,
//! BUG-0281): a persistent map, so that the states of the data flow share
//! what they have in common.
//!
//! It is a big-endian Patricia trie (Okasaki and Gill, "Fast Mergeable
//! Integer Maps", 1998) whose nodes are shared between versions:
//!
//! - a clone costs O(1); a lookup, an insertion or a removal copies one
//!   path, at most 33 nodes (about log2 n for the dense variable numbers of
//!   a function);
//! - the visits are in increasing order of the variables, as for a
//!   `BTreeMap`, so the diagnostics keep their order;
//! - the shape depends only on the keys, so two maps derived from one share
//!   every subtree that neither changed, and `VarMap::meet` (the join of
//!   the data flow) skips them: it costs what differs, not what is shared;
//! - every node knows whether a count under it is positive, so the visit
//!   of the owned variables (`VarMap::for_each_held`) skips the rest.

use crate::ir::Var;
use std::rc::Rc;

/// A persistent map from variables to owned counts (see the module).
#[derive(Clone, Default)]
pub(super) struct VarMap(Option<Rc<Node>>);

enum Node {
    Leaf {
        key: u32,
        count: u32,
    },
    /// The keys with `bit` clear are in `left`, the others in `right`.
    /// All have the bits above `bit` of `prefix` (whose other bits are
    /// clear). `held`: some count in the subtree is positive.
    Branch {
        prefix: u32,
        bit: u32,
        held: bool,
        left: Rc<Node>,
        right: Rc<Node>,
    },
}

/// What `VarMap::meet` found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Meet {
    /// Some variable has different counts in the two maps (a variable
    /// that a map does not have counts 0 there).
    pub differs: bool,
    /// Some variable with count 0 was removed because the other map does
    /// not have it.
    pub removed: bool,
}

impl Node {
    fn held(&self) -> bool {
        match self {
            Node::Leaf { count, .. } => *count > 0,
            Node::Branch { held, .. } => *held,
        }
    }

    /// A key that locates the node: its key, or its prefix.
    fn tag(&self) -> u32 {
        match self {
            Node::Leaf { key, .. } => *key,
            Node::Branch { prefix, .. } => *prefix,
        }
    }
}

/// The bits of `k` above `bit` (a single bit).
fn mask(k: u32, bit: u32) -> u32 {
    k & !((bit - 1) | bit)
}

/// The highest bit in which `a` and `b` (different) differ.
fn branching_bit(a: u32, b: u32) -> u32 {
    1 << (31 - (a ^ b).leading_zeros())
}

fn leaf(key: u32, count: u32) -> Rc<Node> {
    Rc::new(Node::Leaf { key, count })
}

fn branch(prefix: u32, bit: u32, left: Rc<Node>, right: Rc<Node>) -> Rc<Node> {
    let held = left.held() || right.held();
    Rc::new(Node::Branch {
        prefix,
        bit,
        held,
        left,
        right,
    })
}

/// The node over two subtrees whose keys share no prefix (neither lies
/// inside the other).
fn link(a: Rc<Node>, b: Rc<Node>) -> Rc<Node> {
    let (ta, tb) = (a.tag(), b.tag());
    let bit = branching_bit(ta, tb);
    if ta & bit == 0 {
        branch(mask(ta, bit), bit, a, b)
    } else {
        branch(mask(ta, bit), bit, b, a)
    }
}

/// The branch `old` (with `prefix`, `bit` and the children `ol` and `or`)
/// with the children `l` and `r` instead, either of which may be empty;
/// `old` itself when they are its own.
fn rebuild(
    old: &Rc<Node>,
    prefix: u32,
    bit: u32,
    ol: &Rc<Node>,
    or: &Rc<Node>,
    l: Option<Rc<Node>>,
    r: Option<Rc<Node>>,
) -> Option<Rc<Node>> {
    match (l, r) {
        (None, None) => None,
        (Some(l), None) => Some(l),
        (None, Some(r)) => Some(r),
        (Some(l), Some(r)) => {
            if Rc::ptr_eq(&l, ol) && Rc::ptr_eq(&r, or) {
                Some(old.clone())
            } else {
                Some(branch(prefix, bit, l, r))
            }
        }
    }
}

fn lookup(mut n: &Node, key: u32) -> Option<u32> {
    loop {
        match n {
            Node::Leaf { key: k, count } => return (*k == key).then_some(*count),
            Node::Branch {
                bit, left, right, ..
            } => n = if key & *bit == 0 { &**left } else { &**right },
        }
    }
}

fn insert(t: &Rc<Node>, key: u32, count: u32) -> Rc<Node> {
    match &**t {
        Node::Leaf { key: k, count: c } => {
            if *k != key {
                link(leaf(key, count), t.clone())
            } else if *c == count {
                t.clone()
            } else {
                leaf(key, count)
            }
        }
        Node::Branch {
            prefix,
            bit,
            left,
            right,
            ..
        } => {
            if mask(key, *bit) != *prefix {
                link(leaf(key, count), t.clone())
            } else if key & *bit == 0 {
                let l = insert(left, key, count);
                if Rc::ptr_eq(&l, left) {
                    t.clone()
                } else {
                    branch(*prefix, *bit, l, right.clone())
                }
            } else {
                let r = insert(right, key, count);
                if Rc::ptr_eq(&r, right) {
                    t.clone()
                } else {
                    branch(*prefix, *bit, left.clone(), r)
                }
            }
        }
    }
}

/// (The verifier never removes a variable; the tests do.)
#[cfg(test)]
fn remove(t: &Rc<Node>, key: u32) -> Option<Rc<Node>> {
    match &**t {
        Node::Leaf { key: k, .. } => {
            if *k == key {
                None
            } else {
                Some(t.clone())
            }
        }
        Node::Branch {
            prefix,
            bit,
            left,
            right,
            ..
        } => {
            if mask(key, *bit) != *prefix {
                return Some(t.clone());
            }
            let (l, r) = if key & *bit == 0 {
                (remove(left, key), Some(right.clone()))
            } else {
                (Some(left.clone()), remove(right, key))
            };
            rebuild(t, *prefix, *bit, left, right, l, r)
        }
    }
}

fn walk(n: &Node, held_only: bool, f: &mut impl FnMut(Var, u32)) {
    if held_only && !n.held() {
        return;
    }
    match n {
        Node::Leaf { key, count } => f(Var(*key), *count),
        Node::Branch { left, right, .. } => {
            walk(left, held_only, &mut *f);
            walk(right, held_only, &mut *f);
        }
    }
}

/// Whether `n` has a positive count under a key other than `key`. It
/// only descends into subtrees with a positive count, so it costs about
/// the depth of `n` squared.
fn held_except(n: &Node, key: u32) -> bool {
    match n {
        Node::Leaf { key: k, count } => *k != key && *count > 0,
        Node::Branch {
            held, left, right, ..
        } => *held && (held_except(left, key) || held_except(right, key)),
    }
}

/// The entries of `n` that `keep` accepts; a dropped entry sets
/// `m.removed`. It visits all of `n`, so it serves only the error paths
/// (a positive count that the other map lacks).
fn filter(n: &Rc<Node>, keep: &dyn Fn(u32, u32) -> bool, m: &mut Meet) -> Option<Rc<Node>> {
    match &**n {
        Node::Leaf { key, count } => {
            if keep(*key, *count) {
                Some(n.clone())
            } else {
                m.removed = true;
                None
            }
        }
        Node::Branch {
            prefix,
            bit,
            left,
            right,
            ..
        } => {
            let l = filter(left, keep, m);
            let r = filter(right, keep, m);
            rebuild(n, *prefix, *bit, left, right, l, r)
        }
    }
}

/// `meet` of a subtree none of whose keys the other map has: the entries
/// with a positive count stay (and differ); the others are removed.
fn only_held(a: &Rc<Node>, m: &mut Meet) -> Option<Rc<Node>> {
    if !a.held() {
        m.removed = true;
        return None;
    }
    m.differs = true;
    filter(a, &|_: u32, c: u32| c > 0, m)
}

/// The entries of `a` whose key `b` has or whose count is positive (see
/// `VarMap::meet`), and whether they are exactly the entries of `b`:
/// then the result is `b` itself, so that later joins find it shared.
fn meet(a: &Rc<Node>, b: &Rc<Node>, m: &mut Meet) -> (Option<Rc<Node>>, bool) {
    if Rc::ptr_eq(a, b) {
        return (Some(a.clone()), true);
    }
    match (&**a, &**b) {
        (Node::Leaf { key, count }, _) => {
            let other = lookup(b, *key);
            if other.unwrap_or(0) != *count || held_except(b, *key) {
                m.differs = true;
            }
            if other.is_some() {
                if matches!(&**b, Node::Leaf { count: c, .. } if *c == *count) {
                    (Some(b.clone()), true)
                } else {
                    (Some(a.clone()), false)
                }
            } else if *count > 0 {
                (Some(a.clone()), false)
            } else {
                m.removed = true;
                (None, false)
            }
        }
        (Node::Branch { .. }, Node::Leaf { key, count }) => {
            let mine = lookup(a, *key);
            if mine.unwrap_or(0) != *count {
                m.differs = true;
            }
            if held_except(a, *key) {
                // A positive count that `b` lacks: it stays.
                m.differs = true;
                let k = *key;
                (filter(a, &|x: u32, c: u32| c > 0 || x == k, m), false)
            } else {
                // A branch has at least two keys, so some key other than
                // `key`, with count 0, goes.
                m.removed = true;
                match mine {
                    Some(c) if c == *count => (Some(b.clone()), true),
                    Some(c) => (Some(leaf(*key, c)), false),
                    None => (None, false),
                }
            }
        }
        (
            Node::Branch {
                prefix: pa,
                bit: ma,
                left: al,
                right: ar,
                ..
            },
            Node::Branch {
                prefix: pb,
                bit: mb,
                left: bl,
                right: br,
                ..
            },
        ) => {
            if ma == mb && pa == pb {
                let (l, sl) = meet(al, bl, m);
                let (r, sr) = meet(ar, br, m);
                if sl && sr {
                    return (Some(b.clone()), true);
                }
                (rebuild(a, *pa, *ma, al, ar, l, r), false)
            } else if ma > mb && mask(*pb, *ma) == *pa {
                // `b` lies in one half of `a`; `b` has no key of the other.
                let (l, r, same) = if *pb & *ma == 0 {
                    let (l, sl) = meet(al, b, m);
                    let r = only_held(ar, m);
                    let same = sl && r.is_none();
                    (l, r, same)
                } else {
                    let l = only_held(al, m);
                    let (r, sr) = meet(ar, b, m);
                    let same = sr && l.is_none();
                    (l, r, same)
                };
                if same {
                    return (Some(b.clone()), true);
                }
                (rebuild(a, *pa, *ma, al, ar, l, r), false)
            } else if mb > ma && mask(*pa, *mb) == *pb {
                // `a` lies in one half of `b`; `a` has no key of the other.
                let (inner, other) = if *pa & *mb == 0 { (bl, br) } else { (br, bl) };
                if other.held() {
                    m.differs = true;
                }
                (meet(a, inner, m).0, false)
            } else {
                // No key in common.
                if b.held() {
                    m.differs = true;
                }
                (only_held(a, m), false)
            }
        }
    }
}

impl VarMap {
    pub(super) fn get(&self, v: Var) -> Option<u32> {
        lookup(self.0.as_deref()?, v.0)
    }

    pub(super) fn contains(&self, v: Var) -> bool {
        self.get(v).is_some()
    }

    pub(super) fn insert(&mut self, v: Var, count: u32) {
        let t = match &self.0 {
            None => leaf(v.0, count),
            Some(t) => insert(t, v.0, count),
        };
        self.0 = Some(t);
    }

    #[cfg(test)]
    pub(super) fn remove(&mut self, v: Var) {
        let t = match &self.0 {
            None => return,
            Some(t) => remove(t, v.0),
        };
        self.0 = t;
    }

    /// Visits the entries in increasing order of the variables.
    pub(super) fn for_each(&self, mut f: impl FnMut(Var, u32)) {
        if let Some(t) = &self.0 {
            walk(t, false, &mut f);
        }
    }

    /// Visits the entries with a positive count in increasing order of
    /// the variables, skipping the subtrees without one.
    pub(super) fn for_each_held(&self, mut f: impl FnMut(Var, u32)) {
        if let Some(t) = &self.0 {
            walk(t, true, &mut f);
        }
    }

    /// The entries in increasing order of the variables.
    pub(super) fn entries(&self) -> Vec<(Var, u32)> {
        let mut v = Vec::new();
        self.for_each(|k, c| v.push((k, c)));
        v
    }

    /// The join of the data flow: keeps the entries whose variable `other`
    /// has or whose count is positive (a variable with count 0 that
    /// `other` lacks is not defined on every path), and tells whether some
    /// count differs and whether some entry was removed. The subtrees the
    /// two maps share are skipped, and a part of the result equal to a
    /// part of `other` is that part of `other`.
    pub(super) fn meet(&mut self, other: &VarMap) -> Meet {
        let mut m = Meet::default();
        let t = match (&self.0, &other.0) {
            (None, None) => None,
            (None, Some(b)) => {
                m.differs = b.held();
                None
            }
            (Some(a), None) => only_held(a, &mut m),
            (Some(a), Some(b)) => meet(a, b, &mut m).0,
        };
        self.0 = t;
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// A small deterministic generator (xorshift64*).
    struct Rng(u64);

    impl Rng {
        fn step(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
        }

        fn below(&mut self, n: u64) -> u64 {
            self.step() % n
        }

        /// A key: mostly dense small numbers (like a function's
        /// variables), sometimes anywhere, including the top bit.
        fn key(&mut self, dense: u32) -> u32 {
            match self.below(8) {
                0 => self.step() as u32,
                1 => 0x8000_0000 | self.below(64) as u32,
                _ => self.below(dense as u64) as u32,
            }
        }

        fn count(&mut self) -> u32 {
            match self.below(4) {
                0 | 1 => 0,
                2 => 1,
                _ => self.below(4) as u32,
            }
        }
    }

    /// Checks the trie's invariants; returns its keys and whether a count
    /// is positive.
    fn check(n: &Node, keys: &mut Vec<u32>) -> bool {
        match n {
            Node::Leaf { key, count } => {
                keys.push(*key);
                *count > 0
            }
            Node::Branch {
                prefix,
                bit,
                held,
                left,
                right,
            } => {
                assert_eq!(bit.count_ones(), 1);
                assert_eq!(mask(*prefix, *bit), *prefix);
                let start = keys.len();
                let hl = check(left, keys);
                let mid = keys.len();
                let hr = check(right, keys);
                assert!(
                    mid > start && keys.len() > mid,
                    "a branch with an empty side"
                );
                for (i, k) in keys[start..].iter().enumerate() {
                    assert_eq!(mask(*k, *bit), *prefix);
                    assert_eq!(*k & *bit == 0, start + i < mid);
                }
                assert_eq!(*held, hl || hr);
                *held
            }
        }
    }

    fn same(m: &VarMap, want: &BTreeMap<u32, u32>) {
        let mut keys = Vec::new();
        if let Some(t) = &m.0 {
            check(t, &mut keys);
        }
        let got: Vec<(u32, u32)> = m.entries().into_iter().map(|(v, c)| (v.0, c)).collect();
        let want_v: Vec<(u32, u32)> = want.iter().map(|(k, c)| (*k, *c)).collect();
        assert_eq!(got, want_v);
        let mut held = Vec::new();
        m.for_each_held(|v, c| held.push((v.0, c)));
        let want_held: Vec<(u32, u32)> = want_v.iter().copied().filter(|e| e.1 > 0).collect();
        assert_eq!(held, want_held);
        for k in want.keys() {
            assert_eq!(m.get(Var(*k)), want.get(k).copied());
        }
    }

    /// Random insertions and removals, checked against a `BTreeMap`
    /// after every step, and old versions unchanged by later steps.
    #[test]
    fn map_agrees_with_btreemap() {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        for round in 0..200 {
            let dense = [4, 16, 64, 1000][round % 4];
            let mut m = VarMap::default();
            let mut want = BTreeMap::new();
            let mut versions = Vec::new();
            for step in 0..200 {
                let k = rng.key(dense);
                if rng.below(3) == 0 {
                    m.remove(Var(k));
                    want.remove(&k);
                } else {
                    let c = rng.count();
                    m.insert(Var(k), c);
                    want.insert(k, c);
                }
                assert_eq!(m.get(Var(k)), want.get(&k).copied());
                let probe = rng.key(dense);
                assert_eq!(m.contains(Var(probe)), want.contains_key(&probe));
                if step % 50 == 0 {
                    versions.push((m.clone(), want.clone()));
                }
            }
            same(&m, &want);
            for (vm, vw) in &versions {
                same(vm, vw);
            }
        }
    }

    /// `meet` against its definition on maps derived from a common one
    /// (which share subtrees) and on unrelated maps.
    #[test]
    fn meet_agrees_with_its_definition() {
        let mut rng = Rng(0x2545_f491_4f6c_dd1d);
        for round in 0..3000 {
            let dense = [8, 32, 256, 5000][round % 4];
            let mut base = VarMap::default();
            let mut base_w = BTreeMap::new();
            for _ in 0..rng.below(60) {
                let (k, c) = (rng.key(dense), rng.count());
                base.insert(Var(k), c);
                base_w.insert(k, c);
            }
            let derive = |rng: &mut Rng, related: bool| {
                let (mut m, mut w) = if related {
                    (base.clone(), base_w.clone())
                } else {
                    (VarMap::default(), BTreeMap::new())
                };
                for _ in 0..rng.below(if related { 8 } else { 60 }) {
                    let k = rng.key(dense);
                    if rng.below(4) == 0 {
                        m.remove(Var(k));
                        w.remove(&k);
                    } else {
                        let c = rng.count();
                        m.insert(Var(k), c);
                        w.insert(k, c);
                    }
                }
                (m, w)
            };
            let (mut a, aw) = derive(&mut rng, round % 5 != 0);
            let (b, bw) = derive(&mut rng, round % 7 != 0);
            let before = a.clone();
            let got = a.meet(&b);
            let want: BTreeMap<u32, u32> = aw
                .iter()
                .filter(|(k, c)| bw.contains_key(k) || **c > 0)
                .map(|(k, c)| (*k, *c))
                .collect();
            same(&a, &want);
            same(&before, &aw);
            same(&b, &bw);
            let differs = aw
                .keys()
                .chain(bw.keys())
                .any(|k| aw.get(k).copied().unwrap_or(0) != bw.get(k).copied().unwrap_or(0));
            let removed = aw.iter().any(|(k, c)| *c == 0 && !bw.contains_key(k));
            assert_eq!(got, Meet { differs, removed }, "round {round}");
        }
    }

    /// After a join, the result shares the parts that equal the other
    /// map, so that a second join with a sibling skips them.
    #[test]
    fn meet_shares_with_the_other_map() {
        let mut base = VarMap::default();
        for k in 0..1000 {
            base.insert(Var(k), 0);
        }
        let mut a = base.clone();
        let mut b = base.clone();
        for k in 1000..1100 {
            a.insert(Var(k), 0);
            b.insert(Var(k + 100), 0);
        }
        let got = a.meet(&b);
        assert_eq!(
            got,
            Meet {
                differs: false,
                removed: true
            }
        );
        // Nothing of `a`'s own keys is left, and the result is `base`
        // itself: `b` changed only a part that the result lacks.
        assert_eq!(a.entries(), base.entries());
        assert!(Rc::ptr_eq(a.0.as_ref().unwrap(), base.0.as_ref().unwrap()));
    }
}
