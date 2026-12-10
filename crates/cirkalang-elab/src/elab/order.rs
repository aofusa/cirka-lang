//! The order in which the elaborator checks the types and the bodies of
//! the functions (12-cirkalang.md §9.1, design decision 26).
//!
//! The type of a function (its signature, the refinements of its
//! parameters and result, its contracts) may use any function of its
//! module, declared before or after it, and a body may compute with them
//! (unfold their definitions in types). The signatures are elaborated in
//! the order of their dependencies: each after the signatures of the
//! functions that its type names, wherever they are declared. Types that
//! name each other form a cycle (E1123, [`SigCycle`]). The bodies are
//! elaborated in the order of the dependencies of what they name
//! ([`body_graph`]), so that a body sees the definitions of the functions
//! it uses, except those of its own component: functions that use each
//! other, and an implementation or the default methods of a trait with
//! the functions that it uses ([`component_order`]). In both, the strongly
//! connected components come dependencies first and the members of a
//! component in the order of the items ([`sccs`]; in each module, the data
//! types, traits and implementations in the order of the source, then the
//! functions in the order of the source): a program whose definitions use
//! only earlier ones is elaborated in the order of the items, as before.
//! What elaboration produces (the program order, the diagnostics, the
//! erased uses, the implementations that instance search demanded) is put
//! back in the order of the items, phase by phase ([`in_item_order`]), so
//! that the generated code and the diagnostics do not depend on the order
//! of the declarations. The types of the functions do not compute with the
//! definitions of functions, which are elaborated after all the types.
//! Since a body sees more definitions than in the order of the items,
//! unification unfolds the definition of greater height first
//! (`Ev::unify`), not every definition at once.

use super::used;
use cirka_diagnostics::Span;
use cirkalang_resolve::rast::{self, GName};
use std::collections::{HashMap, VecDeque};
use std::ops::Range;

/// Not a node.
const NONE: u32 = u32::MAX;

/// The strongly connected components of the graph whose node `k` has the
/// edges `succ[k]` (to the nodes that it depends on): dependencies first,
/// and the members of each component in increasing order. Roots are
/// taken in increasing order and edges in the order given, so a graph
/// whose edges never go to a later node gives `[[0], [1], …]`, and a node
/// that an earlier node depends on comes just before its first user.
/// Tarjan's algorithm with an explicit stack: a long chain does not
/// overflow the stack.
pub(super) fn sccs(succ: &[Vec<u32>]) -> Vec<Vec<u32>> {
    let n = succ.len();
    let mut index = vec![NONE; n];
    let mut low = vec![0u32; n];
    let mut on_stack = vec![false; n];
    let mut stack: Vec<u32> = Vec::new();
    let mut out = Vec::new();
    let mut next = 0u32;
    // The path of the search: each node with its next edge.
    let mut path: Vec<(u32, usize)> = Vec::new();
    for root in 0..n {
        if index[root] != NONE {
            continue;
        }
        index[root] = next;
        low[root] = next;
        next += 1;
        stack.push(root as u32);
        on_stack[root] = true;
        path.push((root as u32, 0));
        while let Some(top) = path.last_mut() {
            let v = top.0 as usize;
            let edge = succ[v].get(top.1).copied();
            top.1 += 1;
            if let Some(w) = edge {
                let w = w as usize;
                if index[w] == NONE {
                    index[w] = next;
                    low[w] = next;
                    next += 1;
                    stack.push(w as u32);
                    on_stack[w] = true;
                    path.push((w as u32, 0));
                } else if on_stack[w] {
                    low[v] = low[v].min(index[w]);
                }
                continue;
            }
            path.pop();
            if let Some(&(u, _)) = path.last() {
                low[u as usize] = low[u as usize].min(low[v]);
            }
            if low[v] == index[v] {
                let mut comp = Vec::new();
                while let Some(w) = stack.pop() {
                    on_stack[w as usize] = false;
                    comp.push(w);
                    if w as usize == v {
                        break;
                    }
                }
                comp.sort_unstable();
                out.push(comp);
            }
        }
    }
    out
}

/// The graph of the signatures of the functions `defs` (in the order of
/// the source) for [`sccs`]: an edge from each to the functions of `defs`
/// that its type names (itself included), once, with the place of the
/// first use.
pub(super) fn sig_graph(defs: &[&rast::Def], nglobals: usize) -> Vec<Vec<(u32, Span)>> {
    let mut node = vec![NONE; nglobals];
    for (k, d) in defs.iter().enumerate() {
        node[d.name.0 as usize] = k as u32;
    }
    let mut seen = vec![NONE; defs.len()];
    defs.iter()
        .enumerate()
        .map(|(k, d)| {
            let mut out = Vec::new();
            rast::global_uses_in_expr(&d.sig, &mut |g, at| {
                let x = node.get(g.0 as usize).copied().unwrap_or(NONE);
                if x != NONE && seen[x as usize] != k as u32 {
                    seen[x as usize] = k as u32;
                    out.push((x, at));
                }
            });
            out
        })
        .collect()
}

/// Function types that name each other: a component of the signature
/// graph with more than one member, or one whose type names itself
/// (E1123, reported at the uses and kept once).
pub(super) struct SigCycle {
    /// In the order of the source.
    pub(super) members: Vec<GName>,
    /// The members that the type of each member names, with the place of
    /// the first use.
    pub(super) uses: HashMap<GName, Vec<(GName, Span)>>,
}

impl SigCycle {
    /// A shortest path of uses from the member `from` to the member `to`
    /// (`from` ≠ `to`): each member after `from` with the place where the
    /// type of the one before it uses it.
    pub(super) fn path(&self, from: GName, to: GName) -> Option<Vec<(GName, Span)>> {
        let mut prev: HashMap<GName, (GName, Span)> = HashMap::new();
        let mut queue = VecDeque::from([from]);
        while let Some(x) = queue.pop_front() {
            for &(y, at) in self.uses.get(&x).into_iter().flatten() {
                if y == from || prev.contains_key(&y) {
                    continue;
                }
                prev.insert(y, (x, at));
                if y == to {
                    let mut out = vec![(to, at)];
                    let mut z = x;
                    while z != from {
                        let (p, a) = prev[&z];
                        out.push((z, a));
                        z = p;
                    }
                    out.reverse();
                    return Some(out);
                }
                queue.push_back(y);
            }
        }
        None
    }
}

/// A node of the graph of the bodies ([`body_graph`]).
pub(super) enum Body<'a> {
    /// A function or a value.
    Def(&'a rast::Def),
    /// The default methods of a trait.
    Trait(&'a rast::Trait),
    /// The methods and the dictionary of an implementation.
    Impl(&'a rast::Impl),
    /// A data type, whose types are elaborated before the bodies: a node
    /// (that elaborates nothing) so that a body that names a constructor
    /// depends on the functions that the constructor's invariant uses.
    Data(&'a rast::Data),
}

impl Body<'_> {
    /// Calls `f` with the globals that the node defines.
    fn owns(&self, f: &mut dyn FnMut(GName)) {
        match self {
            Body::Def(d) => f(d.name),
            Body::Trait(t) => {
                for m in &t.methods {
                    if let Some((g, _)) = &m.default {
                        f(*g);
                    }
                }
            }
            Body::Impl(i) => {
                f(i.name);
                for m in &i.methods {
                    f(m.def);
                }
            }
            Body::Data(d) => {
                f(d.name);
                for c in &d.cons {
                    f(c.name);
                }
            }
        }
    }

    /// Calls `f` with the globals that the node names.
    fn uses(&self, f: &mut dyn FnMut(GName)) {
        match self {
            Body::Def(d) => used::def_uses(d, f),
            Body::Trait(t) => {
                for m in &t.methods {
                    if let Some((_, cs)) = &m.default {
                        rast::globals_in_clauses(cs, f);
                    }
                }
            }
            Body::Impl(i) => used::impl_uses(i, f),
            Body::Data(d) => used::data_uses(d, f),
        }
    }
}

/// The graph of the bodies `bodies` (in the order of the items) for
/// [`sccs`]: an edge from each node to the nodes that define the globals
/// that it names (its type included), and from each function, trait and
/// implementation to the last trait or implementation before it in the
/// order of the items. Instance search does not name what it finds: a
/// body may compute with the methods of any implementation before it in
/// the order of the items (and with the default methods of the traits),
/// as when the bodies were elaborated in that order, so a body that moves
/// earlier takes the traits and implementations before it along. In a
/// module, the functions come after the traits and implementations, so a
/// function that a trait or an implementation uses is in a component with
/// them ([`component_order`]). A data type elaborates nothing and has no
/// such edge.
pub(super) fn body_graph(bodies: &[Body], nglobals: usize) -> Vec<Vec<u32>> {
    let mut node = vec![NONE; nglobals];
    for (k, b) in bodies.iter().enumerate() {
        b.owns(&mut |g| {
            if let Some(x) = node.get_mut(g.0 as usize) {
                *x = k as u32;
            }
        });
    }
    let mut seen = vec![NONE; bodies.len()];
    let mut instances = NONE;
    let mut out = Vec::with_capacity(bodies.len());
    for (k, b) in bodies.iter().enumerate() {
        let k = k as u32;
        let mut succ = Vec::new();
        let mut add = |x: u32| {
            if x != NONE && x != k && seen[x as usize] != k {
                seen[x as usize] = k;
                succ.push(x);
            }
        };
        b.uses(&mut |g| add(node.get(g.0 as usize).copied().unwrap_or(NONE)));
        if !matches!(b, Body::Data(_)) {
            add(instances);
        }
        if matches!(b, Body::Trait(_) | Body::Impl(_)) {
            instances = k;
        }
        out.push(succ);
    }
    out
}

/// The order in which the members of `comp`, a component of the graph
/// `succ` of the bodies `bodies` ([`body_graph`]), are elaborated. In a
/// component with traits or implementations, they come first, in the
/// order of the items, as when the bodies were elaborated in that order
/// (the functions of the component come after them in the order of the
/// items and depend on them), then the functions, in the order of their
/// dependencies on each other ([`sccs`] of the functions alone): a
/// function that an implementation uses still sees the definitions of the
/// functions declared after it that it uses. An implementation does not
/// see the definitions of the functions of its component, as before. What
/// a function reaches only through an implementation of the component
/// (found by instance search, whose method calls a function of the
/// component) does not order the functions: it sees that definition only
/// when the function comes earlier.
pub(super) fn component_order(bodies: &[Body], succ: &[Vec<u32>], comp: Vec<u32>) -> Vec<u32> {
    let (defs, mut out): (Vec<u32>, Vec<u32>) = comp
        .iter()
        .partition(|&&k| matches!(bodies[k as usize], Body::Def(_)));
    if out.is_empty() || defs.len() < 2 {
        return comp;
    }
    let local: HashMap<u32, u32> = defs
        .iter()
        .enumerate()
        .map(|(i, &k)| (k, i as u32))
        .collect();
    let sub: Vec<Vec<u32>> = defs
        .iter()
        .map(|&k| {
            succ[k as usize]
                .iter()
                .filter_map(|x| local.get(x).copied())
                .collect()
        })
        .collect();
    out.extend(sccs(&sub).into_iter().flatten().map(|i| defs[i as usize]));
    out
}

/// Puts back in the order of the nodes what their elaboration added to
/// `v` after `mark`: `added[k]` is the range of `v` that node `k` added
/// (the nodes are elaborated one after another, in any order). What no
/// node added stays at the end, in its order.
pub(super) fn in_item_order<T>(v: &mut Vec<T>, mark: usize, added: &[Range<usize>]) {
    if added.windows(2).all(|w| w[0].end <= w[1].start) {
        return;
    }
    let mut rest: Vec<Option<T>> = v.drain(mark.min(v.len())..).map(Some).collect();
    for r in added {
        let r = r.start.saturating_sub(mark)..r.end.saturating_sub(mark);
        for x in rest.get_mut(r).into_iter().flatten() {
            v.extend(x.take());
        }
    }
    v.extend(rest.into_iter().flatten());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_order_of_the_source_is_kept() {
        assert_eq!(sccs(&[vec![], vec![0], vec![0, 1]]), [[0], [1], [2]]);
        assert_eq!(sccs(&[]), Vec::<Vec<u32>>::new());
    }

    #[test]
    fn a_dependency_comes_before_its_first_user() {
        assert_eq!(sccs(&[vec![2], vec![], vec![]]), [[2], [0], [1]]);
        // `0` uses `3`, which uses `1`: `1` and `3` come before `0`, and
        // `2` stays after.
        assert_eq!(
            sccs(&[vec![3], vec![], vec![], vec![1]]),
            [[1], [3], [0], [2]]
        );
    }

    #[test]
    fn cycles_are_components() {
        assert_eq!(sccs(&[vec![1], vec![0], vec![]]), [vec![0, 1], vec![2]]);
        // A self-loop is a component of one (the caller sees the edge).
        assert_eq!(sccs(&[vec![0]]), [[0]]);
        // A cycle through a later node: `2` uses `0`, which uses `1`, which
        // uses `2`; `3` depends on the cycle.
        assert_eq!(
            sccs(&[vec![1], vec![2], vec![0], vec![2]]),
            [vec![0, 1, 2], vec![3]]
        );
        // Two cycles, the second using the first.
        assert_eq!(
            sccs(&[vec![1], vec![0], vec![3, 0], vec![2]]),
            [vec![0, 1], vec![2, 3]]
        );
    }

    #[test]
    fn long_chains_do_not_overflow_the_stack() {
        let n = 200_000u32;
        let succ: Vec<Vec<u32>> = (0..n)
            .map(|i| if i + 1 < n { vec![i + 1] } else { vec![] })
            .collect();
        let out = sccs(&succ);
        assert_eq!(out.len(), n as usize);
        assert_eq!(out[0], [n - 1]);
        assert_eq!(out[n as usize - 1], [0]);
        // One cycle through all of them.
        let mut succ = succ;
        succ[n as usize - 1] = vec![0];
        let out = sccs(&succ);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].len(), n as usize);
    }

    #[test]
    fn outputs_are_put_back_in_item_order() {
        // Node 1 was elaborated first (`b`, `c`), then node 0 (`a`).
        let mut v = vec!['x', 'b', 'c', 'a'];
        in_item_order(&mut v, 1, &[3..4, 1..3]);
        assert_eq!(v, ['x', 'a', 'b', 'c']);
        // Nodes that added nothing, and something added by no node.
        let mut v = vec!['b', 'a', 'z'];
        in_item_order(&mut v, 0, &[1..2, 2..2, 0..1]);
        assert_eq!(v, ['a', 'b', 'z']);
        // Already in order.
        let mut v = vec!['a', 'b'];
        in_item_order(&mut v, 0, &[0..1, 1..1, 1..2]);
        assert_eq!(v, ['a', 'b']);
    }

    #[test]
    fn cycle_paths_follow_the_uses() {
        let g = |k: u32| GName(k);
        let at = Span::DUMMY;
        let c = SigCycle {
            members: vec![g(0), g(1), g(2)],
            uses: HashMap::from([
                (g(0), vec![(g(1), at)]),
                (g(1), vec![(g(2), at), (g(0), at)]),
                (g(2), vec![(g(0), at)]),
            ]),
        };
        let names = |p: Option<Vec<(GName, Span)>>| {
            p.map(|p| p.into_iter().map(|(x, _)| x.0).collect::<Vec<_>>())
        };
        assert_eq!(names(c.path(g(1), g(0))), Some(vec![0]));
        assert_eq!(names(c.path(g(2), g(1))), Some(vec![0, 1]));
        assert_eq!(names(c.path(g(0), g(2))), Some(vec![1, 2]));
        assert_eq!(names(c.path(g(0), g(5))), None);
    }
}
