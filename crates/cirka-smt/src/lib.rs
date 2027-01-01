//! cirka-smt: the SMT solver (Z3) used by the verifiers
//! (13-verification.md §4).
//!
//! Formulas are built as [`Expr`] trees over integers and booleans and sent
//! to an external `z3` process as SMT-LIB 2 text (no linking to libz3).
//! The solver is found through `CIRKA_Z3` (a path or a command name; `z3`
//! when unset, disabled when empty). A query asks whether hypotheses
//! imply a goal: it is valid when `hyps ∧ ¬goal` is unsatisfiable;
//! otherwise the model is a counterexample. Decided queries can be cached
//! in a directory (`_build/<name>/verify/`), keyed by their script.
//!
//! Answers do not depend on the speed or the load of the machine
//! (13-verification.md §6, BUG-0040): Z3's default strategy for a logic
//! switches solvers on wall-clock timers, which changed counterexamples
//! and even left queries undecided under load. Queries are put to Z3's SMT
//! core in incremental mode instead, and the solver gives up at a resource
//! limit (`CIRKA_VERIFY_RLIMIT`, Z3's `rlimit`), which is the same on any
//! machine; the wall-clock timeout `CIRKA_VERIFY_TIMEOUT` (milliseconds)
//! is only a safety net above it.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// The time this process waited for `z3` processes, in nanoseconds.
static SOLVER_NANOS: AtomicU64 = AtomicU64::new(0);
/// How many `z3` processes ran.
static SOLVER_RUNS: AtomicU64 = AtomicU64::new(0);
/// How many queries the cache answered.
static CACHE_HITS: AtomicU64 = AtomicU64::new(0);

/// What the solver cost this process so far, in all its threads
/// ([`stats`]): `--time-passes` reports the difference over a stage
/// (FEAT-0309).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Time spent waiting for `z3` processes (the version check of
    /// [`Solver::from_env`] and the queries), in nanoseconds.
    pub nanos: u64,
    /// How many `z3` processes ran.
    pub processes: u64,
    /// How many queries the cache (`Solver::cache`) answered.
    pub cache_hits: u64,
}

impl Stats {
    /// What was spent after `before` was taken.
    pub fn since(self, before: Stats) -> Stats {
        Stats {
            nanos: self.nanos.saturating_sub(before.nanos),
            processes: self.processes.saturating_sub(before.processes),
            cache_hits: self.cache_hits.saturating_sub(before.cache_hits),
        }
    }

    pub fn seconds(self) -> f64 {
        self.nanos as f64 / 1e9
    }
}

/// The solver's cost so far in this process.
pub fn stats() -> Stats {
    Stats {
        nanos: SOLVER_NANOS.load(Ordering::Relaxed),
        processes: SOLVER_RUNS.load(Ordering::Relaxed),
        cache_hits: CACHE_HITS.load(Ordering::Relaxed),
    }
}

/// Counts a `z3` process that started at `start` and has ended.
fn count_process(start: Instant) {
    let nanos = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
    SOLVER_NANOS.fetch_add(nanos, Ordering::Relaxed);
    SOLVER_RUNS.fetch_add(1, Ordering::Relaxed);
}

/// The sort of a variable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Sort {
    Int,
    Bool,
}

/// A term of SMT-LIB's integer and boolean theories.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Expr {
    Var(String, Sort),
    Int(i128),
    Bool(bool),
    /// An operator of SMT-LIB (`+`, `-`, `*`, `div`, `mod`, `abs`, `=`,
    /// `<`, `<=`, `and`, `or`, `not`, `=>`, `ite`, ...).
    App(&'static str, Vec<Expr>),
    /// An uninterpreted function with its result sort (its argument sorts
    /// are those of the arguments).
    Fun(String, Vec<Expr>, Sort),
}

impl Expr {
    pub fn int_var(name: impl Into<String>) -> Expr {
        Expr::Var(name.into(), Sort::Int)
    }

    pub fn bool_var(name: impl Into<String>) -> Expr {
        Expr::Var(name.into(), Sort::Bool)
    }

    pub fn app(op: &'static str, args: Vec<Expr>) -> Expr {
        Expr::App(op, args)
    }

    pub fn negation(e: Expr) -> Expr {
        Expr::App("not", vec![e])
    }

    pub fn and(es: Vec<Expr>) -> Expr {
        match es.len() {
            0 => Expr::Bool(true),
            1 => es.into_iter().next().unwrap_or(Expr::Bool(true)),
            _ => Expr::App("and", es),
        }
    }

    pub fn eq(a: Expr, b: Expr) -> Expr {
        Expr::App("=", vec![a, b])
    }

    pub fn lt(a: Expr, b: Expr) -> Expr {
        Expr::App("<", vec![a, b])
    }

    pub fn le(a: Expr, b: Expr) -> Expr {
        Expr::App("<=", vec![a, b])
    }

    pub fn plus(a: Expr, b: Expr) -> Expr {
        Expr::App("+", vec![a, b])
    }

    pub fn minus(a: Expr, b: Expr) -> Expr {
        Expr::App("-", vec![a, b])
    }

    pub fn ite(c: Expr, t: Expr, e: Expr) -> Expr {
        Expr::App("ite", vec![c, t, e])
    }

    /// Truncating division (the semantics of `Int` `/`): SMT-LIB's `div`
    /// is Euclidean, so it is applied to the absolute values.
    pub fn tdiv(a: Expr, b: Expr) -> Expr {
        let q = Expr::app(
            "div",
            vec![
                Expr::app("abs", vec![a.clone()]),
                Expr::app("abs", vec![b.clone()]),
            ],
        );
        let same_sign = Expr::eq(Expr::le(Expr::Int(0), a), Expr::le(Expr::Int(0), b));
        Expr::ite(same_sign, q.clone(), Expr::app("-", vec![q]))
    }

    /// The remainder of truncating division (`Int` `%`): it has the sign of
    /// the dividend.
    pub fn trem(a: Expr, b: Expr) -> Expr {
        let r = Expr::app(
            "mod",
            vec![Expr::app("abs", vec![a.clone()]), Expr::app("abs", vec![b])],
        );
        Expr::ite(
            Expr::le(Expr::Int(0), a),
            r.clone(),
            Expr::app("-", vec![r]),
        )
    }

    /// `e` wrapped to a two's complement integer of `bits` bits (the
    /// semantics of `Int` arithmetic, which wraps on overflow):
    /// `((e + 2^(bits-1)) mod 2^bits) - 2^(bits-1)`.
    pub fn wrap(e: Expr, bits: u32) -> Expr {
        let half = 1i128 << (bits - 1);
        Expr::minus(
            Expr::app(
                "mod",
                vec![Expr::plus(e, Expr::Int(half)), Expr::Int(half * 2)],
            ),
            Expr::Int(half),
        )
    }

    /// The sort of the term.
    pub fn sort(&self) -> Sort {
        match self {
            Expr::Var(_, s) | Expr::Fun(_, _, s) => *s,
            Expr::Int(_) => Sort::Int,
            Expr::Bool(_) => Sort::Bool,
            Expr::App(op, args) => match *op {
                "=" | "<" | "<=" | ">" | ">=" | "and" | "or" | "not" | "=>" | "distinct" => {
                    Sort::Bool
                }
                "ite" => args.get(1).map(Expr::sort).unwrap_or(Sort::Int),
                _ => Sort::Int,
            },
        }
    }

    fn vars(
        &self,
        out: &mut BTreeSet<(String, Sort)>,
        funs: &mut BTreeSet<(String, Vec<Sort>, Sort)>,
    ) {
        match self {
            Expr::Var(x, s) => {
                out.insert((x.clone(), *s));
            }
            Expr::App(_, args) => {
                for a in args {
                    a.vars(out, funs);
                }
            }
            Expr::Fun(f, args, s) => {
                funs.insert((f.clone(), args.iter().map(Expr::sort).collect(), *s));
                for a in args {
                    a.vars(out, funs);
                }
            }
            Expr::Int(_) | Expr::Bool(_) => {}
        }
    }

    fn write(&self, out: &mut String) {
        match self {
            Expr::Var(x, _) => out.push_str(&quote_symbol(x)),
            Expr::Int(n) if *n < 0 => {
                let _ = write!(out, "(- {})", n.unsigned_abs());
            }
            Expr::Int(n) => {
                let _ = write!(out, "{n}");
            }
            Expr::Bool(b) => {
                let _ = write!(out, "{b}");
            }
            Expr::App(op, args) => {
                out.push('(');
                out.push_str(op);
                for a in args {
                    out.push(' ');
                    a.write(out);
                }
                out.push(')');
            }
            Expr::Fun(f, args, _) if args.is_empty() => out.push_str(&quote_symbol(f)),
            Expr::Fun(f, args, _) => {
                out.push('(');
                out.push_str(&quote_symbol(f));
                for a in args {
                    out.push(' ');
                    a.write(out);
                }
                out.push(')');
            }
        }
    }
}

fn sort_name(s: Sort) -> &'static str {
    match s {
        Sort::Int => "Int",
        Sort::Bool => "Bool",
    }
}

impl std::fmt::Display for Expr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut s = String::new();
        self.write(&mut s);
        f.write_str(&s)
    }
}

fn quote_symbol(x: &str) -> String {
    let simple = !x.is_empty()
        && !x.starts_with(|c: char| c.is_ascii_digit())
        && x.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.$!?-".contains(c));
    if simple {
        x.to_string()
    } else {
        format!("|{}|", x.replace(['|', '\\'], "_"))
    }
}

/// `hyps ⇒ goal`?
#[derive(Clone, Debug, Default)]
pub struct Query {
    pub hyps: Vec<Expr>,
    pub goal: Option<Expr>,
}

impl Query {
    /// The SMT-LIB script: the declarations, the hypotheses and the negated
    /// goal, then `check-sat` and the values of the variables.
    /// Adds `lo <= x <= hi` for every integer variable of the query not in
    /// `skip` (machine integers: the values the variables stand for are
    /// in range).
    pub fn bound_int_vars(&mut self, lo: i128, hi: i128, skip: &BTreeSet<String>) {
        let mut vars = BTreeSet::new();
        let mut funs = BTreeSet::new();
        for h in &self.hyps {
            h.vars(&mut vars, &mut funs);
        }
        if let Some(g) = &self.goal {
            g.vars(&mut vars, &mut funs);
        }
        for (x, sort) in vars {
            if sort == Sort::Int && !skip.contains(&x) {
                let v = Expr::int_var(x);
                self.hyps.push(Expr::and(vec![
                    Expr::le(Expr::Int(lo), v.clone()),
                    Expr::le(v, Expr::Int(hi)),
                ]));
            }
        }
    }

    /// It starts with `(push)`, which puts Z3 in incremental mode: the
    /// SMT core decides the query, not the default strategy of the logic,
    /// whose switches between solvers depend on the time (BUG-0040). It
    /// ends by asking why an `unknown` answer is unknown and how much of
    /// the resource limit was used (the only sure sign that it was
    /// reached: Z3 may then say `unknown`, `canceled` or nothing).
    pub fn script(&self) -> String {
        let mut vars = BTreeSet::new();
        let mut funs = BTreeSet::new();
        for h in &self.hyps {
            h.vars(&mut vars, &mut funs);
        }
        if let Some(g) = &self.goal {
            g.vars(&mut vars, &mut funs);
        }
        let mut s = String::from("(push)\n");
        for (f, args, res) in &funs {
            let args: Vec<&str> = args.iter().map(|a| sort_name(*a)).collect();
            let _ = writeln!(
                s,
                "(declare-fun {} ({}) {})",
                quote_symbol(f),
                args.join(" "),
                sort_name(*res)
            );
        }
        for (x, sort) in &vars {
            let _ = writeln!(
                s,
                "(declare-const {} {})",
                quote_symbol(x),
                sort_name(*sort)
            );
        }
        for h in &self.hyps {
            let _ = writeln!(s, "(assert {h})");
        }
        if let Some(g) = &self.goal {
            let _ = writeln!(s, "(assert (not {g}))");
        }
        s.push_str("(check-sat)\n");
        if !vars.is_empty() {
            s.push_str("(get-value (");
            for (i, (x, _)) in vars.iter().enumerate() {
                if i > 0 {
                    s.push(' ');
                }
                s.push_str(&quote_symbol(x));
            }
            s.push_str("))\n");
        }
        s.push_str("(get-info :reason-unknown)\n(get-info :rlimit)\n");
        s
    }
}

/// The answer to a [`Query`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The goal follows from the hypotheses.
    Valid,
    /// A counterexample: values of the variables.
    Invalid(Vec<(String, String)>),
    /// The solver gave up (timeout, nonlinear arithmetic, ...).
    Unknown(String),
}

/// The resource limit of a query when `CIRKA_VERIFY_RLIMIT` is unset: Z3
/// spends it in about 10 seconds; the queries of the tests need less than
/// 2 % of it.
pub const DEFAULT_RLIMIT: u64 = 500_000;

/// The wall-clock limit of a query when `CIRKA_VERIFY_TIMEOUT` is unset,
/// in milliseconds: well above [`DEFAULT_RLIMIT`], so that a slow or busy
/// machine reaches the resource limit first.
pub const DEFAULT_TIMEOUT_MS: u64 = 60_000;

/// Why an undecided query was not decided ([`Outcome::Unknown`]).
pub const RESOURCE_LIMIT: &str = "resource limit `CIRKA_VERIFY_RLIMIT` reached";
pub const TIME_LIMIT: &str = "time limit `CIRKA_VERIFY_TIMEOUT` reached";

/// An external `z3` process.
#[derive(Clone, Debug)]
pub struct Solver {
    pub program: String,
    /// Wall-clock limit per query, in milliseconds (a safety net).
    pub timeout_ms: u64,
    /// Resource limit per query (Z3's `rlimit`; 0 = none): where the solver
    /// gives up, the same on any machine and load.
    pub rlimit: u64,
    /// Where decided queries are remembered.
    pub cache: Option<PathBuf>,
}

/// The program that runs when `CIRKA_Z3` is unset, if the driver has set
/// one ([`set_default_program`]).
static DEFAULT_PROGRAM: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Sets the program that [`Solver::from_env`] runs when `CIRKA_Z3` is
/// unset: the z3 of an installation (23-distribution.md §8.2). The first
/// call wins; without one the default is `z3`, looked up in `PATH`.
pub fn set_default_program(program: String) {
    let _ = DEFAULT_PROGRAM.set(program);
}

/// The program that runs when `CIRKA_Z3` is unset.
pub fn default_program() -> &'static str {
    DEFAULT_PROGRAM.get().map_or("z3", String::as_str)
}

impl Solver {
    /// The solver named by `CIRKA_Z3` (when unset, [`default_program`]:
    /// `z3` unless the driver set another; none when empty), if it can be
    /// run.
    pub fn from_env() -> Option<Solver> {
        let program = match std::env::var("CIRKA_Z3") {
            Ok(s) if s.is_empty() => return None,
            Ok(s) => s,
            Err(_) => default_program().to_string(),
        };
        let num = |k: &str, d: u64| {
            std::env::var(k)
                .ok()
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(d)
        };
        let timeout_ms = num("CIRKA_VERIFY_TIMEOUT", DEFAULT_TIMEOUT_MS);
        let rlimit = num("CIRKA_VERIFY_RLIMIT", DEFAULT_RLIMIT);
        let start = Instant::now();
        let ok = Command::new(&program)
            .arg("-version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        count_process(start);
        ok.then_some(Solver {
            program,
            timeout_ms,
            rlimit,
            cache: None,
        })
    }

    /// Remembers decided queries in `dir`.
    pub fn with_cache(mut self, dir: PathBuf) -> Solver {
        self.cache = Some(dir);
        self
    }

    /// Decides a query (from the cache when it was decided before). `Err`
    /// when the solver cannot be run or answers something unexpected.
    pub fn prove(&self, q: &Query) -> Result<Outcome, String> {
        let script = q.script();
        let file = self
            .cache
            .as_ref()
            .map(|d| d.join(format!("{:016x}.smt2.out", fnv1a(&script))));
        if let Some(f) = &file
            && let Ok(text) = std::fs::read_to_string(f)
            && let Some((key, answer)) = text.split_once("\n;; answer\n")
            && key == script
            && let Some(o) = Outcome::decode(answer)
        {
            CACHE_HITS.fetch_add(1, Ordering::Relaxed);
            return Ok(o);
        }
        let start = Instant::now();
        let o = self.run(&script);
        count_process(start);
        let o = o?;
        if let Some(f) = &file
            && !matches!(o, Outcome::Unknown(_))
        {
            if let Some(d) = f.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let _ = std::fs::write(f, format!("{script}\n;; answer\n{}", o.encode()));
        }
        Ok(o)
    }

    fn run(&self, script: &str) -> Result<Outcome, String> {
        let mut cmd = Command::new(&self.program);
        cmd.arg("-in")
            .arg("-smt2")
            .arg(format!("-t:{}", self.timeout_ms));
        if self.rlimit > 0 {
            cmd.arg(format!("rlimit={}", self.rlimit));
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("cannot run `{}`: {e}", self.program))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(script.as_bytes())
                .map_err(|e| format!("cannot write to `{}`: {e}", self.program))?;
        }
        let out = child
            .wait_with_output()
            .map_err(|e| format!("`{}` failed: {e}", self.program))?;
        let text = String::from_utf8_lossy(&out.stdout);
        parse_answer(&text, self.rlimit).ok_or_else(|| {
            format!(
                "unexpected answer from `{}`: {}{}",
                self.program,
                text.lines().next().unwrap_or("").trim(),
                String::from_utf8_lossy(&out.stderr).trim()
            )
        })
    }
}

/// Z3's answer to a [`Query::script`] run with the resource limit
/// `rlimit` (0 = none): `(error ..)` lines may come first (an assertion
/// that reached the resource limit), then `sat` / `unsat` / `unknown`, the
/// values of the variables, the reason of an `unknown` and the resources
/// used. `None` when there is no answer.
fn parse_answer(text: &str, rlimit: u64) -> Option<Outcome> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let mut errors = Vec::new();
    let status = loop {
        let l = lines.next()?;
        if l.starts_with("(error") {
            errors.push(l);
        } else {
            break l;
        }
    };
    let rest: Vec<&str> = lines.filter(|l| !l.starts_with("(error")).collect();
    let reason = rest
        .iter()
        .find_map(|l| l.strip_prefix("(:reason-unknown \""))
        .map(|r| r.trim_end_matches(')').trim_end_matches('"'));
    let used = rest.iter().find_map(|l| {
        l.strip_prefix("(:rlimit ")?
            .trim_end_matches(')')
            .trim()
            .parse::<u64>()
            .ok()
    });
    let resource = errors
        .iter()
        .copied()
        .chain(reason)
        .any(|e| e.contains("resource limit"))
        || (rlimit > 0 && used.is_some_and(|u| u >= rlimit));
    let unknown = || {
        Outcome::Unknown(if resource {
            RESOURCE_LIMIT.to_string()
        } else if status == "timeout" || matches!(reason, Some("timeout" | "canceled")) {
            TIME_LIMIT.to_string()
        } else {
            match reason.filter(|r| !r.is_empty() && *r != "unknown") {
                Some(r) => format!("the solver returned `unknown` ({r})"),
                None => match errors.first() {
                    Some(e) => format!("the solver reported {e}"),
                    None => "the solver returned `unknown`".to_string(),
                },
            }
        })
    };
    match status {
        // Fewer hypotheses than asked can only make `unsat` harder: an
        // error before it does not matter.
        "unsat" => Some(Outcome::Valid),
        // A model after an error may ignore an assertion that was not
        // added: not a counterexample.
        "sat" if errors.is_empty() => {
            let values: Vec<&str> = rest
                .iter()
                .copied()
                .take_while(|l| !l.starts_with("(:reason-unknown") && !l.starts_with("(:rlimit"))
                .collect();
            Some(Outcome::Invalid(parse_values(&values.join(" "))))
        }
        "sat" | "unknown" | "timeout" => Some(unknown()),
        _ => None,
    }
}

impl Outcome {
    fn encode(&self) -> String {
        match self {
            Outcome::Valid => "valid\n".into(),
            Outcome::Invalid(m) => {
                let mut s = String::from("invalid\n");
                for (k, v) in m {
                    let _ = writeln!(s, "{k}\t{v}");
                }
                s
            }
            Outcome::Unknown(why) => format!("unknown\t{why}\n"),
        }
    }

    fn decode(s: &str) -> Option<Outcome> {
        let mut lines = s.lines();
        match lines.next()? {
            "valid" => Some(Outcome::Valid),
            "invalid" => Some(Outcome::Invalid(
                lines
                    .filter_map(|l| l.split_once('\t'))
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
            )),
            _ => None,
        }
    }
}

/// FNV-1a (stable across builds, unlike `DefaultHasher`).
fn fnv1a(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

// ---- s-expressions (for `get-value`) ----

#[derive(Debug)]
enum Sexp {
    Atom(String),
    List(Vec<Sexp>),
}

fn parse_sexp(toks: &[String], i: &mut usize) -> Option<Sexp> {
    let t = toks.get(*i)?;
    *i += 1;
    if t == "(" {
        let mut items = Vec::new();
        while toks.get(*i).is_some_and(|t| t != ")") {
            items.push(parse_sexp(toks, i)?);
        }
        *i += 1;
        Some(Sexp::List(items))
    } else {
        Some(Sexp::Atom(t.clone()))
    }
}

fn tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_bar = false;
    for c in s.chars() {
        if in_bar {
            cur.push(c);
            if c == '|' {
                in_bar = false;
            }
            continue;
        }
        match c {
            '(' | ')' => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                out.push(c.to_string());
            }
            c if c.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            '|' => {
                in_bar = true;
                cur.push(c);
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn show_value(s: &Sexp) -> String {
    match s {
        Sexp::Atom(a) => a.clone(),
        Sexp::List(items) => match items.as_slice() {
            [Sexp::Atom(m), x] if m == "-" => format!("-{}", show_value(x)),
            _ => {
                let parts: Vec<String> = items.iter().map(show_value).collect();
                format!("({})", parts.join(" "))
            }
        },
    }
}

/// `((x 1) (y (- 2)))` → `[(x, 1), (y, -2)]`.
fn parse_values(s: &str) -> Vec<(String, String)> {
    let toks = tokens(s);
    let mut i = 0;
    let Some(Sexp::List(pairs)) = parse_sexp(&toks, &mut i) else {
        return Vec::new();
    };
    pairs
        .iter()
        .filter_map(|p| match p {
            Sexp::List(kv) if kv.len() == 2 => {
                let k = match &kv[0] {
                    Sexp::Atom(a) => a.trim_matches('|').to_string(),
                    _ => return None,
                };
                Some((k, show_value(&kv[1])))
            }
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_declares_asserts_and_negates_the_goal() {
        let x = Expr::int_var("x");
        let q = Query {
            hyps: vec![Expr::lt(Expr::Int(0), x.clone())],
            goal: Some(Expr::le(Expr::Int(-1), x)),
        };
        assert_eq!(
            q.script(),
            "(push)\n(declare-const x Int)\n(assert (< 0 x))\n(assert (not (<= (- 1) x)))\n\
             (check-sat)\n(get-value (x))\n(get-info :reason-unknown)\n(get-info :rlimit)\n"
        );
    }

    /// The forms of Z3's answers (BUG-0040): an error before the answer
    /// (the resource limit reached in an assertion), the model of `sat`
    /// before the reason line, and the reasons of `unknown`.
    #[test]
    fn answers_are_parsed() {
        let reason = |r: &str| format!("(:reason-unknown \"{r}\")");
        let parse = |t: &str| parse_answer(t, 1000);
        let sat = format!(
            "sat\n((a 0)\n (b (- 9)))\n{}\n(:rlimit 300)\n",
            reason("unknown")
        );
        assert_eq!(
            parse(&sat),
            Some(Outcome::Invalid(vec![
                ("a".into(), "0".into()),
                ("b".into(), "-9".into())
            ]))
        );
        let unsat = format!(
            "unsat\n(error \"line 6 column 14: model is not available\")\n{}\n",
            reason("unknown")
        );
        assert_eq!(parse(&unsat), Some(Outcome::Valid));
        // The resource limit reached in an assertion, in `check-sat` with
        // the reason `canceled`, and in `check-sat` with no reason.
        let rlimit = format!(
            "(error \"line 5 column 9: max. resource limit exceeded\")\nunknown\n\
             (error \"line 9 column 2: model is not available\")\n{}\n",
            reason("unknown")
        );
        assert_eq!(
            parse(&rlimit),
            Some(Outcome::Unknown(RESOURCE_LIMIT.into()))
        );
        for r in ["canceled", "unknown"] {
            let text = format!("unknown\n{}\n(:rlimit 1002)\n", reason(r));
            assert_eq!(parse(&text), Some(Outcome::Unknown(RESOURCE_LIMIT.into())));
        }
        // A timeout prints a partial model.
        let timeout = format!("unknown\n((x 0))\n{}\n(:rlimit 20)\n", reason("timeout"));
        assert_eq!(parse(&timeout), Some(Outcome::Unknown(TIME_LIMIT.into())));
        let canceled = format!("unknown\n{}\n(:rlimit 20)\n", reason("canceled"));
        assert_eq!(parse(&canceled), Some(Outcome::Unknown(TIME_LIMIT.into())));
        assert_eq!(
            parse("timeout\n"),
            Some(Outcome::Unknown(TIME_LIMIT.into()))
        );
        // Without a resource limit, the count is not a sign.
        let unlimited = format!("unknown\n{}\n(:rlimit 1002)\n", reason("unknown"));
        assert_eq!(
            parse_answer(&unlimited, 0),
            Some(Outcome::Unknown("the solver returned `unknown`".into()))
        );
        let incomplete = format!("unknown\n{}\n", reason("(incomplete (theory arithmetic))"));
        assert_eq!(
            parse(&incomplete),
            Some(Outcome::Unknown(
                "the solver returned `unknown` ((incomplete (theory arithmetic)))".into()
            ))
        );
        // A model after an error may ignore an assertion.
        let after_error = "(error \"line 3 column 1: unknown constant y\")\nsat\n((x 0))\n";
        assert_eq!(
            parse(after_error),
            Some(Outcome::Unknown(
                "the solver reported (error \"line 3 column 1: unknown constant y\")".into()
            ))
        );
        assert_eq!(parse(""), None);
        assert_eq!(parse("(error \"bad\")\n"), None);
        assert_eq!(parse("segmentation fault\n"), None);
    }

    /// The termination measure of `gcd a b = gcd b (a % b) decreasing abs b`
    /// at its recursive call (tests/cirkalang/verify/fail/overflow.cirka):
    /// `abs` of the smallest `Int` is negative.
    fn gcd_measure_query() -> Query {
        let (a, b) = (Expr::int_var("a"), Expr::int_var("b"));
        let abs = |x: Expr| {
            Expr::ite(
                Expr::lt(x.clone(), Expr::Int(0)),
                Expr::wrap(Expr::app("-", vec![x.clone()]), 64),
                x,
            )
        };
        let mut q = Query {
            hyps: vec![Expr::negation(Expr::eq(b.clone(), Expr::Int(0)))],
            goal: Some(Expr::and(vec![
                Expr::lt(abs(Expr::trem(a, b.clone())), abs(b.clone())),
                Expr::le(Expr::Int(0), abs(b)),
            ])),
        };
        q.bound_int_vars(i64::MIN.into(), i64::MAX.into(), &BTreeSet::new());
        q
    }

    /// A process kept running for a test, killed at the end.
    struct Busy(std::process::Child);

    impl Drop for Busy {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// The first CPU this process may run on.
    fn allowed_cpu() -> Option<String> {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        let list = status
            .lines()
            .find_map(|l| l.strip_prefix("Cpus_allowed_list:"))?
            .trim();
        Some(list.split([',', '-']).next()?.to_string())
    }

    #[cfg(unix)]
    /// Writes `text` to `path` as an executable file with the permission
    /// bits `mode`, without this process ever opening `path` (BUG-0355): a
    /// child `sh` writes it to a temporary name next to `path`, sets the
    /// mode and renames it onto `path`. A script that this process wrote
    /// itself can fail to start with ETXTBSY (errno 26) when a child that
    /// another thread forks keeps a copy of the open descriptor. This is a
    /// copy of `write_executable` of `tests/lib.rs`, which a crate's own
    /// tests cannot use. It panics, with the path and the standard error of
    /// the child, if the child fails. `path` is a regular file or does not
    /// exist: a symbolic link at `path` is replaced, not written through, and
    /// a directory at `path` is refused.
    fn write_executable(path: &std::path::Path, text: &str, mode: u32) {
        use std::io::Write as _;
        use std::process::{Command, Stdio};
        const SCRIPT: &str = r#"set -e
if [ -d "$1" ]; then echo "$1 is a directory" >&2; exit 1; fi
t="$1.tmp.$$"
trap 'rm -f -- "$t"' EXIT
cat > "$t"
chmod -- "$2" "$t"
mv -f -- "$t" "$1""#;
        let mut child = Command::new("sh")
            .arg("-c")
            .arg(SCRIPT)
            .arg("sh")
            .arg(path)
            .arg(format!("{mode:o}"))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap_or_else(|e| {
                panic!("write_executable {}: cannot start sh: {e}", path.display())
            });
        let mut stdin = child.stdin.take().expect("piped standard input");
        let wrote = stdin.write_all(text.as_bytes());
        drop(stdin);
        let out = child
            .wait_with_output()
            .unwrap_or_else(|e| panic!("write_executable {}: waiting for sh: {e}", path.display()));
        if !out.status.success() {
            panic!(
                "write_executable {}: sh failed ({}): {}",
                path.display(),
                out.status,
                String::from_utf8_lossy(&out.stderr).trim_end()
            );
        }
        if let Err(e) = wrote {
            panic!("write_executable {}: writing the text: {e}", path.display());
        }
    }

    /// BUG-0040: the answer to a query does not depend on the load of the
    /// machine. Z3's default strategy for this query switched to another
    /// solver when its first one had not answered after 2 seconds, and
    /// then reported another counterexample. Here Z3 runs again at the
    /// lowest priority on a CPU kept busy (about 70 times slower than
    /// alone) and must give the same answer.
    #[cfg(unix)]
    #[test]
    fn z3_answers_do_not_depend_on_load() {
        let Some(s) = Solver::from_env() else {
            eprintln!("z3 not found: skipped");
            return;
        };
        let q = gcd_measure_query();
        let alone = s.prove(&q);
        assert_eq!(
            alone,
            Ok(Outcome::Invalid(vec![
                ("a".into(), "0".into()),
                ("b".into(), "-9223372036854775808".into())
            ]))
        );
        let usable = |p: &str| {
            Command::new(p)
                .arg("--version")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        };
        let Some(cpu) = allowed_cpu().filter(|_| usable("taskset") && usable("nice")) else {
            eprintln!("taskset or nice not found: skipped");
            return;
        };
        // The loop ends by itself after 30 seconds should the test die.
        let busy = Command::new("taskset")
            .args([
                "-c",
                &cpu,
                "bash",
                "-c",
                "while [ $SECONDS -lt 30 ]; do :; done",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let Ok(busy) = busy else {
            eprintln!("cannot keep a CPU busy: skipped");
            return;
        };
        let _busy = Busy(busy);
        let dir = std::env::temp_dir().join(format!("cirka-smt-slow-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let wrapper = dir.join("z3");
        write_executable(
            &wrapper,
            &format!(
                "#!/bin/sh\nexec taskset -c {cpu} nice -n 19 '{}' \"$@\"\n",
                s.program
            ),
            0o755,
        );
        // The resource limit stays; the wall-clock limit (a safety net)
        // must not end the slowed-down run.
        let slow = Solver {
            program: wrapper.display().to_string(),
            timeout_ms: 600_000,
            cache: None,
            ..s.clone()
        };
        let loaded = slow.prove(&q);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(loaded, alone);
    }

    /// The solver gives up at the resource limit, the same way every time.
    #[test]
    fn z3_gives_up_at_the_resource_limit() {
        let Some(s) = Solver::from_env() else {
            eprintln!("z3 not found: skipped");
            return;
        };
        let tight = Solver {
            rlimit: 200,
            cache: None,
            ..s
        };
        let q = gcd_measure_query();
        for _ in 0..2 {
            assert_eq!(tight.prove(&q), Ok(Outcome::Unknown(RESOURCE_LIMIT.into())));
        }
    }

    #[test]
    fn symbols_are_quoted_when_needed() {
        assert_eq!(quote_symbol("a.b$1"), "a.b$1");
        assert_eq!(quote_symbol("x 1"), "|x 1|");
        assert_eq!(quote_symbol("1x"), "|1x|");
    }

    #[test]
    fn values_are_parsed() {
        assert_eq!(
            parse_values("((x 1)\n (|y z| (- 2)))"),
            vec![("x".into(), "1".into()), ("y z".into(), "-2".into())]
        );
    }

    #[test]
    fn integer_variables_are_bounded() {
        let mut q = Query {
            hyps: vec![Expr::lt(Expr::int_var("n"), Expr::int_var("x"))],
            goal: Some(Expr::bool_var("p")),
        };
        q.bound_int_vars(-8, 7, &BTreeSet::from(["n".to_string()]));
        assert_eq!(q.hyps.len(), 2);
        assert_eq!(q.hyps[1].to_string(), "(and (<= (- 8) x) (<= x 7))");
        assert_eq!(
            Expr::wrap(Expr::int_var("e"), 4).to_string(),
            "(- (mod (+ e 8) 16) 8)"
        );
    }

    /// BUG-0018: 64-bit integers wrap. `0 <= i ∧ 0 <= k ⇒ 0 <= i + k`
    /// holds for mathematical integers, not for wrapping ones.
    #[test]
    fn z3_wrapping_arithmetic() {
        let Some(s) = Solver::from_env() else {
            eprintln!("z3 not found: skipped");
            return;
        };
        let (i, k) = (Expr::int_var("i"), Expr::int_var("k"));
        let hyps = vec![
            Expr::le(Expr::Int(0), i.clone()),
            Expr::le(Expr::Int(0), k.clone()),
        ];
        let sum = Expr::wrap(Expr::plus(i.clone(), k.clone()), 64);
        let mut q = Query {
            hyps: hyps.clone(),
            goal: Some(Expr::le(Expr::Int(0), sum)),
        };
        q.bound_int_vars(i64::MIN.into(), i64::MAX.into(), &BTreeSet::new());
        assert!(matches!(s.prove(&q), Ok(Outcome::Invalid(_))));
        // With `i < 10` and `k < 10` it cannot overflow.
        let mut hyps2 = hyps;
        hyps2.push(Expr::lt(i.clone(), Expr::Int(10)));
        hyps2.push(Expr::lt(k.clone(), Expr::Int(10)));
        let mut q = Query {
            hyps: hyps2,
            goal: Some(Expr::le(Expr::Int(0), Expr::wrap(Expr::plus(i, k), 64))),
        };
        q.bound_int_vars(i64::MIN.into(), i64::MAX.into(), &BTreeSet::new());
        assert_eq!(s.prove(&q), Ok(Outcome::Valid));
    }

    /// Runs only where Z3 is installed (the Docker image).
    #[test]
    fn z3_decides_simple_queries() {
        let Some(s) = Solver::from_env() else {
            eprintln!("z3 not found: skipped");
            return;
        };
        let a = Expr::int_var("a");
        let b = Expr::int_var("b");
        // b ≠ 0 ⇒ |a % b| < |b|
        let q = Query {
            hyps: vec![Expr::negation(Expr::eq(b.clone(), Expr::Int(0)))],
            goal: Some(Expr::lt(
                Expr::app("abs", vec![Expr::trem(a.clone(), b.clone())]),
                Expr::app("abs", vec![b.clone()]),
            )),
        };
        assert_eq!(s.prove(&q), Ok(Outcome::Valid));
        // a - 1 < a, but not a < a - 1.
        let q = Query {
            hyps: vec![],
            goal: Some(Expr::lt(a.clone(), Expr::minus(a.clone(), Expr::Int(1)))),
        };
        assert!(matches!(s.prove(&q), Ok(Outcome::Invalid(m)) if m.iter().any(|(k, _)| k == "a")));
        // Uninterpreted functions: f a = f a, but not f a = f b.
        let fa = Expr::Fun("f".into(), vec![a.clone()], Sort::Int);
        let fb = Expr::Fun("f".into(), vec![b.clone()], Sort::Int);
        let q = Query {
            hyps: vec![Expr::eq(a.clone(), b.clone())],
            goal: Some(Expr::eq(fa.clone(), fb.clone())),
        };
        assert_eq!(s.prove(&q), Ok(Outcome::Valid));
        // The cache answers the second time without the solver.
        let dir = std::env::temp_dir().join(format!("cirka-smt-cache-{}", std::process::id()));
        let cached = s.clone().with_cache(dir.clone());
        let q = Query {
            hyps: vec![],
            goal: Some(Expr::eq(fa, fb)),
        };
        let first = cached.prove(&q);
        assert!(matches!(first, Ok(Outcome::Invalid(_))));
        let broken = Solver {
            program: "/nonexistent/z3".into(),
            ..cached
        };
        assert_eq!(broken.prove(&q), first);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn outcomes_round_trip_through_the_cache_format() {
        let o = Outcome::Invalid(vec![("x".into(), "-1".into())]);
        assert_eq!(Outcome::decode(&o.encode()), Some(o));
        assert_eq!(
            Outcome::decode(&Outcome::Valid.encode()),
            Some(Outcome::Valid)
        );
    }

    #[test]
    fn uninterpreted_functions_are_declared() {
        let q = Query {
            hyps: vec![],
            goal: Some(Expr::lt(
                Expr::Fun("len".into(), vec![Expr::int_var("xs")], Sort::Int),
                Expr::Int(3),
            )),
        };
        assert!(
            q.script()
                .starts_with("(push)\n(declare-fun len (Int) Int)\n(declare-const xs Int)\n")
        );
    }

    /// [`stats`] counts the queries the cache answers and the `z3`
    /// processes that ran, even those that failed (FEAT-0309). Other
    /// tests run in parallel, so only lower bounds are checked.
    #[test]
    fn the_solver_cost_is_counted() {
        let dir = std::env::temp_dir().join(format!("cirka-smt-stats-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let s = Solver {
            program: "/nonexistent/z3".into(),
            timeout_ms: 1000,
            rlimit: 0,
            cache: Some(dir.clone()),
        };
        let q = Query {
            hyps: vec![],
            goal: Some(Expr::le(Expr::int_var("x"), Expr::int_var("x"))),
        };
        let script = q.script();
        std::fs::write(
            dir.join(format!("{:016x}.smt2.out", fnv1a(&script))),
            format!("{script}\n;; answer\n{}", Outcome::Valid.encode()),
        )
        .unwrap();
        let before = stats();
        assert_eq!(s.prove(&q), Ok(Outcome::Valid));
        let after = stats().since(before);
        assert!(after.cache_hits >= 1, "{after:?}");
        let other = Query {
            hyps: vec![],
            goal: Some(Expr::lt(Expr::int_var("y"), Expr::Int(0))),
        };
        assert!(s.prove(&other).is_err());
        assert!(stats().since(before).processes >= 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
