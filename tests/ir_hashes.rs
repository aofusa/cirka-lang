//! The LLVM IR identity gate (FEAT-1042, ADR-257).
//!
//! `ir_hashes` compiles the executables below the way the suite or the
//! script that builds them does, and prints one line with the hash of the
//! LLVM IR text that the executable build passes to `clang`. Run on two
//! builds of the compiler (before and after a merge), the lines differ
//! exactly where the generated code changed:
//!
//! ```text
//! IRHASH <repo-relative path>[#variant] <bytes> <fnv-1a 64>
//! IRHASH-SKIP <label> <reason>
//! IRHASH-TOTAL <programs> <skipped> <hash of all the lines above>
//! IRTHUNKS <repo-relative path>[#variant] <thunk functions>
//! IRTHUNKFN <repo-relative path>[#variant] <function> <thunk functions>
//! IRFLOATIN-ROUNDS <label> <rounds> <work> <first>
//! IRFLOATIN-WORK <label> <rounds> <work> <first>
//! IRFLOATIN-MAX <variants> <most rounds> <its label> <highest work/first> <its label>
//! IRFLOATIN-SEED <label> <seed work>
//! IRSEEDLOST <label> <function> <position>
//! ```
//!
//! The output starts with a newline: with `--nocapture` libtest has already
//! printed `test ir_hashes ... ` on the line, and `grep -a -o 'IRHASH.*'`
//! finds every line either way.
//!
//! The `IRTHUNKS` lines (BUG-0339) follow the total, one per variant with
//! IR, sorted by label: the number of thunk functions the IR defines (the
//! bodies `…$thk<n>` that Core to MIR lifts, not the C stubs `…$thk<n>$thk`
//! that code generation adds for them). They are not part of the total, so
//! the `IRHASH` lines and the total stay those of the logs before them.
//! The `IRTHUNKFN` lines follow them: for each CirkaLang program's release
//! build, the functions its thunks are lifted from (the name of a thunk
//! without `$thk<n>`) and how many each has, sorted, to tell where the
//! thunks left in a strict program come from.
//!
//! The `IRFLOATIN` lines (BUG-0339) follow, for the variants whose Core
//! was optimized (not at -O0): what float-in's joint fixed point of
//! evaluated parameters and results cost (`cirka_core::opt::Stats`).
//! `<rounds>` is the most rounds of one call of float-in, `<work>` the
//! work of both analyses over all rounds and calls, and `<first>` that of
//! the first rounds' parameter analyses alone (what float-in spent before
//! the joint analysis, plus, since BUG-0344, the work of the rules only
//! the joint analysis has: `rec_binders` and R1's walks of the tails of
//! product joins, so `first` grew and `work / first` fell against the
//! gate's values before it). `IRFLOATIN-ROUNDS` lists the five variants with
//! the most rounds (ties: more work, then the label), `IRFLOATIN-WORK` the
//! five with the most work (ties: the label), and the one `IRFLOATIN-MAX`
//! line the number of such variants, the most rounds with its label and
//! the highest `work / first` (two decimals; 0 where `first` is 0) with
//! its label (ties: the first in the order of `IRFLOATIN-ROUNDS`; for the
//! ratio, the first label), over all of them:
//! a follow-up ticket is due when some program takes more than 5 rounds
//! or its work exceeds 10 times its `first`. Without such variants there
//! are no `IRFLOATIN` lines.
//!
//! The `IRFLOATIN-SEED` lines (BUG-0344) follow, for the same variants:
//! the five whose simplifier spent the most on its seeds (the joint
//! analysis at the start of each of its calls, `Stats::seed_work`; ties:
//! the label), with that work.
//!
//! The `IRSEEDLOST` lines (BUG-0344) come last: one per seed that a
//! variant with Core statistics lost (`Stats::seeds_lost`), sorted. A seed
//! is a parameter that the simplifier took as evaluated because its joint
//! fact was true; it is lost when the function still has its name and
//! number of parameters and its fact is false at the end. That costs a
//! `force` (Core to MIR forces the argument), never correctness. Each line
//! is a change to explain: the aCHC shapes where `force_fields` opened a
//! lazily bound constructor that stays bound may give some, a CirkaLang
//! program none.
//!
//! The test is `#[ignore]` (it is a measuring tool, not a check). CI runs it
//! with `ci-shards: misc` and `ci-filter: --release -- --ignored
//! --test-threads=1 ir_hashes` (10-testing.md §6.2).
//!
//! `ir_text`, also `#[ignore]`, prints the IR text of a few programs, to see
//! what changed where two builds' hashes differ (see its documentation).
//!
//! The groups (what each is compiled like):
//!
//! - `tests/cirkalang/run/**`: `cirkalang_run` (the syntax header, -O2);
//! - `tests/achc/run/**`: `achc_run` (`-- flags:`, `-- opt-levels:`,
//!   default levels 0 and 2, every level when `-- skip-backend: interp`);
//! - `tests/achc/diff/**`: `achc_diff` (the same, default level 2 only);
//! - `tests/cirkalang/packages/<case>`: `cirkalang_packages`
//!   (`compile_package` of `<case>/app`, -O2; the cases that must be
//!   rejected give an `IRHASH-SKIP`);
//! - `bench/*/{main,direct,server}.cirka`, `bench/*/{own.chs,plain.hs}`: what
//!   `bench/run.sh` builds (`cirka build -O2`, `achc build -O2`: the CLI's
//!   front end options, the file stem as the name, the release runtime).
//!   `bench/http-server/server.cirka` is the exception: bench/run.sh does
//!   not build it, tests/bench.rs builds it with the debug runtime, and the
//!   gate hashes it like the others (release, -O2).
//! - `bench/dense/*/main.cirka` (FEAT-0330): what `bench/dense/run.sh`
//!   builds (`cirka build -O2`), hashed like the programs of `bench/*`.
//!
//! A suite program has the labels `<path>` (the release runtime at its last
//! level), `<path>#debug` (the debug runtime), `<path>#tsan` (with the
//! header `tsan: 1`) and `<path>#O<n>` (an earlier level, built natively too
//! when the interpreter cannot run the program). Not covered: hand-written
//! MIR (`tests/mir`, `bench/*/mir*`), the other options of the CLIs
//! (`--unwind`, `--emit=lib`), `cirkalang_packages_in_two_syntaxes` and what
//! is not IR: the `clang` command line, the link and the runtime.
//!
//! Normalisation: the repository's absolute path (`<root>/`) is removed from
//! the text, so that two checkouts in different directories agree. Nothing
//! else is changed; the hash is FNV-1a 64 over the exact bytes. The test
//! fails when the normalised text still holds the root or the temporary
//! directory (unless the program's own source names it).
//!
//! Determinism: every variant is compiled twice, the second time with the
//! programs and the variants in the reverse order (so that a dependence on
//! the order, on the scheduling of the threads or on a counter of the
//! process shows). The test fails and names every label whose two IR texts
//! differ, with the first differing line.

use cirka_diagnostics::{Diagnostic, SourceMap, Style, render};
use cirka_driver::native::RuntimeKind;
use cirka_driver::pipeline::{Options, SourceTests, compile_core};
use cirka_testkit::{Case, Header, Outcome, discover, fnv64, repo_root, run_cases, work_dir};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

/// The IR of each variant of a program (or why it has none), by label.
type Irs = Vec<(String, Result<String, String>)>;

/// What float-in's joint analysis cost a variant (BUG-0339,
/// `cirka_core::opt::Stats::float_in_rounds` and the others): the most
/// rounds of one call, the work of all, and the work of the first rounds'
/// parameter analyses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FloatIn {
    rounds: usize,
    work: u64,
    first: u64,
}

/// The costs of float-in of the variants whose Core was optimized, by
/// label.
type FloatIns = Vec<(String, FloatIn)>;

/// What the Core optimizations of a variant reported (`cirka_core::opt::Stats`):
/// float-in's cost (BUG-0339), the work of the simplifier's seeds and the
/// seeds lost (BUG-0344).
struct CoreCost {
    float_in: FloatIn,
    seed_work: u64,
    seeds_lost: Vec<(String, usize)>,
}

/// The groups of programs (see the module documentation).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    CirkaRun,
    AchcRun,
    AchcDiff,
    Package,
    BenchCirka,
    BenchAchc,
}

/// One IR to hash: a label (the path and the variant), the optimization
/// level and the runtime it is built for.
struct Variant {
    label: String,
    level: u8,
    runtime: RuntimeKind,
}

fn kind_of(c: &Case) -> Kind {
    let n = c.name.as_str();
    if n.starts_with("tests/cirkalang/packages/") {
        Kind::Package
    } else if n.starts_with("tests/cirkalang/") {
        Kind::CirkaRun
    } else if n.starts_with("tests/achc/diff/") {
        Kind::AchcDiff
    } else if n.starts_with("tests/achc/") {
        Kind::AchcRun
    } else if n.ends_with(".cirka") {
        Kind::BenchCirka
    } else {
        Kind::BenchAchc
    }
}

/// The repository-relative path of `p`, with `/`.
fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// The programs of all groups, named by their repository-relative path and
/// sorted by it. In tests/achc the files of `run` and `diff` are programs,
/// but a directory with a `Main.hs` (or `Main.chs`) is one program
/// (`run_programs` of tests/achc.rs).
fn programs() -> Vec<Case> {
    let root = repo_root();
    let mut out = Vec::new();
    let mut versions: Vec<_> = std::fs::read_dir(root.join("tests/cirkalang/run"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    versions.sort();
    for v in versions {
        for mut c in discover(&v, &["cirka"]) {
            c.name = rel(&root, &c.path);
            out.push(c);
        }
    }
    let is_main = |p: &Path| {
        p.file_name()
            .is_some_and(|n| n == "Main.hs" || n == "Main.chs")
    };
    for sub in ["run", "diff"] {
        for mut c in discover(&root.join("tests/achc").join(sub), &["hs", "chs"]) {
            let own_program = is_main(&c.path)
                || !c
                    .path
                    .ancestors()
                    .skip(1)
                    .take_while(|d| !d.ends_with(sub))
                    .any(|d| d.join("Main.hs").exists() || d.join("Main.chs").exists());
            if own_program {
                c.name = rel(&root, &c.path);
                out.push(c);
            }
        }
    }
    // The projects of tests/cirkalang/packages/<case>/app.
    let pkgs = root.join("tests/cirkalang/packages");
    for e in std::fs::read_dir(&pkgs).unwrap().flatten() {
        if e.path().is_dir() {
            out.push(Case {
                path: e.path().join("app"),
                name: rel(&root, &e.path()),
                header: Header::default(),
            });
        }
    }
    // The implementations that bench/run.sh builds with the CLIs, and those
    // of bench/dense/<name> that bench/dense/run.sh builds the same way.
    let subdirs = |d: &Path| -> Vec<std::path::PathBuf> {
        std::fs::read_dir(d)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect()
    };
    let mut benches = subdirs(&root.join("bench"));
    benches.extend(subdirs(&root.join("bench/dense")));
    benches.sort();
    for b in benches {
        for f in [
            "main.cirka",
            "direct.cirka",
            "server.cirka",
            "own.chs",
            "plain.hs",
        ] {
            let path = b.join(f);
            if path.is_file() {
                let header = Header::parse(&std::fs::read_to_string(&path).unwrap_or_default());
                out.push(Case {
                    name: rel(&root, &path),
                    path,
                    header,
                });
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// The IR texts to hash for `c`: the last level of the suite's levels
/// (every level when the interpreter cannot run the program) with the
/// debug and the release runtime, and ThreadSanitizer with `-- tsan: 1`;
/// the programs of the benchmarks are built by the scripts at -O2 with the
/// release runtime only.
fn variants(c: &Case) -> Result<Vec<Variant>, String> {
    let kind = kind_of(c);
    let (levels, every_level) = match kind {
        Kind::AchcRun | Kind::AchcDiff => {
            let default: &[u8] = if kind == Kind::AchcRun { &[0, 2] } else { &[2] };
            let levels: Vec<u8> = match c.header.get("opt-levels") {
                Some(l) => l
                    .split_whitespace()
                    .filter_map(|x| x.parse().ok())
                    .collect(),
                None => default.to_vec(),
            };
            (levels, c.header.get("skip-backend") == Some("interp"))
        }
        _ => (vec![2], false),
    };
    let Some(&last) = levels.last() else {
        return Err("`opt-levels` names no level".into());
    };
    let native: Vec<u8> = if every_level { levels } else { vec![last] };
    let mut runtimes = vec![("", RuntimeKind::Release)];
    if !matches!(kind, Kind::BenchCirka | Kind::BenchAchc) {
        runtimes.push(("#debug", RuntimeKind::Debug));
    }
    if matches!(kind, Kind::CirkaRun | Kind::AchcRun | Kind::AchcDiff)
        && c.header.get("tsan") == Some("1")
    {
        runtimes.push(("#tsan", RuntimeKind::Tsan));
    }
    let mut out = Vec::new();
    for level in native {
        for (suffix, runtime) in &runtimes {
            let at = if level == last {
                String::new()
            } else {
                format!("#O{level}")
            };
            out.push(Variant {
                label: format!("{}{at}{suffix}", c.name),
                level,
                runtime: *runtime,
            });
        }
    }
    Ok(out)
}

fn render_all(sm: &SourceMap, ds: &[Diagnostic]) -> String {
    ds.iter().map(|d| render(d, sm, Style::Plain)).collect()
}

/// The Core of a program, compiled by its front end like its suite or
/// script does.
fn core_of(c: &Case) -> Result<cirka_core::Program, String> {
    let mut sm = SourceMap::new();
    let stem = c
        .path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("out")
        .to_string();
    match kind_of(c) {
        Kind::CirkaRun => cirka_integration::compile_cirka_with(&c.path, SourceTests::Strip, &[])
            .map(|(core, _warnings)| core),
        Kind::Package => {
            let opts = Options::new("test");
            match cirka::compile_package(&mut sm, &c.path, &opts) {
                Ok(compiled) => Ok(compiled.core),
                Err(ds) => Err(render_all(&sm, &ds)),
            }
        }
        Kind::BenchCirka => {
            // `cirka build -O2 FILE`: the file's stem, the library roots.
            let opts = Options::new(&stem);
            match cirka::compile(&mut sm, &c.path, &cirka::lib_roots(), &opts, &stem) {
                Ok(compiled) => Ok(compiled.core),
                Err(ds) => Err(render_all(&sm, &ds)),
            }
        }
        Kind::AchcRun | Kind::AchcDiff | Kind::BenchAchc => {
            let (opts, name) = if kind_of(c) == Kind::BenchAchc {
                // `achc build -O2 FILE`: no front end options.
                (Options::new(&stem), stem)
            } else {
                // `-- flags: --ownership=…` are front end options.
                let mut opts = Options::new(&c.name);
                opts.frontend_flags = c.header.flags();
                (opts, "test".to_string())
            };
            let roots = vec![c.path.parent().unwrap().to_path_buf(), achc::lib_dir()];
            match achc::compile(&mut sm, &c.path, &roots, &opts, &name) {
                Ok(compiled) => Ok(compiled.core),
                Err(ds) => Err(render_all(&sm, &ds)),
            }
        }
    }
}

/// The normalised LLVM IR of `core` for a variant, with what the Core
/// optimizations reported when they ran.
fn ir_of(
    c: &Case,
    core: &cirka_core::Program,
    v: &Variant,
    root: &str,
) -> Result<(String, Option<CoreCost>), String> {
    let mut opts = Options::new(&c.name);
    opts.opt_level = v.level;
    opts.runtime = v.runtime;
    opts.build_dir = work_dir("ir-hashes", &c.name);
    compile_core(core.clone(), &c.name, &opts, false)
        .map(|out| {
            let cost = out.core_stats.as_ref().map(|st| CoreCost {
                float_in: FloatIn {
                    rounds: st.float_in_rounds,
                    work: st.float_in_work,
                    first: st.float_in_first_work,
                },
                seed_work: st.seed_work,
                seeds_lost: st.seeds_lost.clone(),
            });
            (out.llvm.replace(root, ""), cost)
        })
        .map_err(|ds| {
            ds.iter()
                .map(|d| d.message.clone())
                .collect::<Vec<_>>()
                .join("; ")
        })
}

/// Compiles the program once: the label and the IR (or the reason it has
/// none) of each variant, in the order of `variants` (reversed with
/// `reverse`), and what the Core optimizations of the variants with Core
/// statistics reported. A program that does not compile has one entry.
fn compile_all(c: &Case, root: &str, reverse: bool) -> (Irs, Vec<(String, CoreCost)>) {
    let mut vs = match variants(c) {
        Ok(vs) => vs,
        Err(e) => return (vec![(c.name.clone(), Err(e))], Vec::new()),
    };
    if reverse {
        vs.reverse();
    }
    let core = match core_of(c) {
        Ok(core) => core,
        Err(e) => return (vec![(c.name.clone(), Err(e.replace(root, "")))], Vec::new()),
    };
    let mut irs = Vec::new();
    let mut costs = Vec::new();
    for v in &vs {
        match ir_of(c, &core, v, root) {
            Ok((ir, cost)) => {
                if let Some(cost) = cost {
                    costs.push((v.label.clone(), cost));
                }
                irs.push((v.label.clone(), Ok(ir)));
            }
            Err(e) => irs.push((v.label.clone(), Err(e))),
        }
    }
    (irs, costs)
}

/// `work / first` of a cost, 0 when `first` is 0.
fn work_ratio(c: &FloatIn) -> f64 {
    if c.first == 0 {
        0.0
    } else {
        c.work as f64 / c.first as f64
    }
}

/// The `IRFLOATIN` lines of `costs` (see the module documentation), each
/// after a newline; none when `costs` is empty.
fn float_in_lines(costs: &[(String, FloatIn)]) -> String {
    if costs.is_empty() {
        return String::new();
    }
    let line = |kind: &str, (label, c): &(String, FloatIn)| {
        format!(
            "\nIRFLOATIN-{kind} {label} {} {} {}",
            c.rounds, c.work, c.first
        )
    };
    let mut by_rounds = costs.to_vec();
    by_rounds.sort_by(|(la, a), (lb, b)| {
        b.rounds
            .cmp(&a.rounds)
            .then(b.work.cmp(&a.work))
            .then(la.cmp(lb))
    });
    let mut by_work = costs.to_vec();
    by_work.sort_by(|(la, a), (lb, b)| b.work.cmp(&a.work).then(la.cmp(lb)));
    let mut by_ratio = costs.to_vec();
    by_ratio.sort_by(|(la, a), (lb, b)| work_ratio(b).total_cmp(&work_ratio(a)).then(la.cmp(lb)));
    let mut out: String = by_rounds
        .iter()
        .take(5)
        .map(|c| line("ROUNDS", c))
        .collect();
    out.extend(by_work.iter().take(5).map(|c| line("WORK", c)));
    let (most, m) = &by_rounds[0];
    let (high, h) = &by_ratio[0];
    out.push_str(&format!(
        "\nIRFLOATIN-MAX {} {} {most} {:.2} {high}",
        costs.len(),
        m.rounds,
        work_ratio(h)
    ));
    out
}

/// The `IRFLOATIN-SEED` lines of `works` (label, seed work; see the module
/// documentation), each after a newline: the five with the most work
/// (ties: the label); none when `works` is empty.
fn seed_work_lines(works: &[(String, u64)]) -> String {
    let mut by_work = works.to_vec();
    by_work.sort_by(|(la, a), (lb, b)| b.cmp(a).then(la.cmp(lb)));
    by_work
        .iter()
        .take(5)
        .map(|(label, w)| format!("\nIRFLOATIN-SEED {label} {w}"))
        .collect()
}

/// The `IRSEEDLOST` lines of `lost` (label, function, position; see the
/// module documentation), sorted, each after a newline.
fn seed_lost_lines(lost: &[(String, String, usize)]) -> String {
    let mut lines = lost.to_vec();
    lines.sort();
    lines
        .iter()
        .map(|(label, f, pos)| format!("\nIRSEEDLOST {label} {f} {pos}"))
        .collect()
}

/// The thunk functions that the LLVM IR `ir` defines: the functions whose
/// name ends in `$thk` and a number (`Lowerer::thunk` of Core to MIR names
/// them `<function>$thk<n>`), without the prefix `_C<length>` of the
/// symbol. The C stub of a thunk, `<thunk>$thk`, is not one, nor is a
/// declaration.
fn thunk_names(ir: &str) -> Vec<String> {
    ir.lines()
        .filter(|l| l.starts_with("define "))
        .filter_map(|l| {
            let name = &l[l.find('@')? + 1..];
            let name = &name[..name.find('(')?];
            Some(name.trim_matches('"').to_string())
        })
        .filter(|name| {
            name.rfind("$thk").is_some_and(|i| {
                let n = &name[i + "$thk".len()..];
                !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
            })
        })
        .map(|name| {
            let digits = name.strip_prefix("_C").map_or(0, |rest| {
                rest.bytes().take_while(|b| b.is_ascii_digit()).count()
            });
            if digits > 0 {
                name["_C".len() + digits..].to_string()
            } else {
                name
            }
        })
        .collect()
}

/// The number of thunk functions that the LLVM IR `ir` defines
/// ([`thunk_names`]).
fn thunk_functions(ir: &str) -> usize {
    thunk_names(ir).len()
}

/// The function that thunk `name` is lifted from: the name without its
/// `$thk<n>`.
fn thunk_owner(name: &str) -> &str {
    name.rfind("$thk").map_or(name, |i| &name[..i])
}

/// Whether `label` is a CirkaLang program's, where every thunk needs a
/// reason (BUG-0339): a `.cirka` file or a CirkaLang package.
fn cirkalang_label(label: &str) -> bool {
    let path = label.split('#').next().unwrap_or(label);
    path.ends_with(".cirka") || path.starts_with("tests/cirkalang/")
}

/// A line cut at 160 characters.
fn clip(s: Option<&str>) -> String {
    match s {
        Some(s) if s.chars().count() > 160 => s.chars().take(160).collect::<String>() + "...",
        Some(s) => s.to_string(),
        None => "<end of the text>".into(),
    }
}

/// The index of the first line in which `a` and `b` differ (the number of
/// lines of the shorter when one is a prefix of the other).
fn first_difference_line(a: &str, b: &str) -> usize {
    a.lines()
        .zip(b.lines())
        .position(|(x, y)| x != y)
        .unwrap_or_else(|| a.lines().count().min(b.lines().count()))
}

/// What a compilation gave, in a few words.
fn outcome_text(r: &Result<String, String>) -> String {
    match r {
        Ok(x) => format!("{} bytes of IR", x.len()),
        Err(e) => clip(Some(e.as_str())),
    }
}

/// What differs between the two compilations of a variant (`None` when
/// nothing does), in a few lines.
fn describe_difference(
    label: &str,
    a: &Result<String, String>,
    b: &Result<String, String>,
) -> Option<String> {
    if a == b {
        return None;
    }
    Some(match (a, b) {
        (Ok(x), Ok(y)) => {
            let n = first_difference_line(x, y);
            format!(
                "{label}: IR differs between the two compilations ({} and {} bytes); first \
                 difference at line {}:\n    pass 1: {}\n    pass 2: {}",
                x.len(),
                y.len(),
                n + 1,
                clip(x.lines().nth(n)),
                clip(y.lines().nth(n))
            )
        }
        _ => format!(
            "{label}: the two compilations differ in the result:\n    pass 1: {}\n    pass 2: {}",
            outcome_text(a),
            outcome_text(b)
        ),
    })
}

/// The differences between the first and the second compilation of a
/// program, by label.
fn differences(first: &Irs, second: &Irs) -> Vec<String> {
    let mut out = Vec::new();
    for (label, a) in first {
        match second.iter().find(|(l, _)| l == label) {
            Some((_, b)) => out.extend(describe_difference(label, a, b)),
            None => out.push(format!("{label}: missing from the second compilation")),
        }
    }
    for (label, _) in second {
        if !first.iter().any(|(l, _)| l == label) {
            out.push(format!("{label}: missing from the first compilation"));
        }
    }
    out
}

/// A reason on one line, not too long.
fn one_line(reason: &str) -> String {
    let flat: String = reason
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(200)
        .collect();
    if flat.is_empty() {
        "no reason".into()
    } else {
        flat
    }
}

/// The hash lines of the programs of all groups (see the module
/// documentation). `-- --ignored` runs it; CIRKA_TEST_FILTER=<part of a
/// path> limits it to some programs (and then the TOTAL is of those).
#[test]
#[ignore = "prints the IR hashes; run by `ci-filter: ... --ignored ... ir_hashes` (10-testing.md)"]
fn ir_hashes() {
    cirka_testkit::init();
    let cases = programs();
    for kind in [
        Kind::CirkaRun,
        Kind::AchcRun,
        Kind::AchcDiff,
        Kind::Package,
        Kind::BenchCirka,
        Kind::BenchAchc,
    ] {
        assert!(
            cases.iter().any(|c| kind_of(c) == kind),
            "no program of the group {kind:?}"
        );
    }
    let root = format!("{}/", repo_root().display());
    let leaks = [
        ("the repository root", repo_root().display().to_string()),
        (
            "the temporary directory",
            std::env::temp_dir().display().to_string(),
        ),
    ];
    let problems: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let filter = std::env::var("CIRKA_TEST_FILTER").ok();
    let count = cases
        .iter()
        .filter(|c| filter.as_deref().is_none_or(|p| c.name.contains(p)))
        .count();

    // Pass 1, in the order of the paths.
    let firsts: Mutex<HashMap<String, Irs>> = Mutex::new(HashMap::new());
    let costs: Mutex<Vec<(String, CoreCost)>> = Mutex::new(Vec::new());
    let rep1 = run_cases(&cases, |c| {
        let (irs, cost) = compile_all(c, &root, false);
        costs.lock().unwrap().extend(cost);
        // The program's own text may name such a path itself.
        let source = std::fs::read_to_string(&c.path).unwrap_or_default();
        for (label, ir) in &irs {
            let Ok(ir) = ir else { continue };
            for (what, needle) in &leaks {
                if !needle.is_empty()
                    && ir.contains(needle.as_str())
                    && !source.contains(needle.as_str())
                {
                    problems
                        .lock()
                        .unwrap()
                        .push(format!("{label}: the IR holds {what} `{needle}`"));
                }
            }
        }
        firsts.lock().unwrap().insert(c.name.clone(), irs);
        Outcome::Pass
    });
    let firsts = firsts.into_inner().unwrap();
    let costs = costs.into_inner().unwrap();
    let float_ins: FloatIns = costs
        .iter()
        .map(|(label, c)| (label.clone(), c.float_in))
        .collect();
    let float_ins = float_in_lines(&float_ins);
    let seed_works: Vec<(String, u64)> = costs
        .iter()
        .map(|(label, c)| (label.clone(), c.seed_work))
        .collect();
    let seed_works = seed_work_lines(&seed_works);
    let lost: Vec<(String, String, usize)> = costs
        .iter()
        .flat_map(|(label, c)| {
            c.seeds_lost
                .iter()
                .map(|(f, pos)| (label.clone(), f.clone(), *pos))
        })
        .collect();
    let lost = seed_lost_lines(&lost);

    // Pass 2, in the reverse order, the variants too.
    let reversed: Vec<Case> = cases.iter().rev().cloned().collect();
    let rep2 = run_cases(&reversed, |c| {
        let (second, _) = compile_all(c, &root, true);
        let Some(first) = firsts.get(&c.name) else {
            return Outcome::Fail("no result of the first compilation".into());
        };
        let diffs = differences(first, &second);
        if !diffs.is_empty() {
            problems
                .lock()
                .unwrap()
                .extend(diffs.into_iter().map(|d| format!("not deterministic: {d}")));
        }
        Outcome::Pass
    });

    // (label, line)
    let mut lines: Vec<(String, String)> = Vec::new();
    for irs in firsts.values() {
        for (label, ir) in irs {
            let line = match ir {
                Ok(ir) => format!("IRHASH {label} {} {:016x}", ir.len(), fnv64(ir.as_bytes())),
                Err(e) => format!("IRHASH-SKIP {label} {}", one_line(e)),
            };
            lines.push((label.clone(), line));
        }
    }
    lines.sort();
    let skipped = lines
        .iter()
        .filter(|(_, l)| l.starts_with("IRHASH-SKIP "))
        .count();
    let all = lines.iter().fold(String::new(), |mut all, (_, l)| {
        all.push_str(l);
        all.push('\n');
        all
    });
    // The thunk counts, after the total (not part of it).
    let mut counts: Vec<(String, usize)> = firsts
        .values()
        .flatten()
        .filter_map(|(label, ir)| {
            ir.as_ref()
                .ok()
                .map(|ir| (label.clone(), thunk_functions(ir)))
        })
        .collect();
    counts.sort();
    let thunks: String = counts
        .iter()
        .map(|(label, n)| format!("\nIRTHUNKS {label} {n}"))
        .collect();
    // Where the thunks of CirkaLang's programs are lifted from, per
    // function (release builds only: a debug build has the same counts).
    let mut owners: Vec<(String, String, usize)> = Vec::new();
    for irs in firsts.values() {
        for (label, ir) in irs {
            let Ok(ir) = ir else { continue };
            if label.contains("#debug") || !cirkalang_label(label) {
                continue;
            }
            let mut by: HashMap<String, usize> = HashMap::new();
            for name in thunk_names(ir) {
                *by.entry(thunk_owner(&name).to_string()).or_default() += 1;
            }
            owners.extend(by.into_iter().map(|(f, n)| (label.clone(), f, n)));
        }
    }
    owners.sort();
    let owners: String = owners
        .iter()
        .map(|(label, f, n)| format!("\nIRTHUNKFN {label} {f} {n}"))
        .collect();
    // One write, after a newline: the lines are read from a log, where the
    // first one would follow libtest's `test ir_hashes ... `.
    println!(
        "\n{all}IRHASH-TOTAL {count} {skipped} {:016x}{thunks}{owners}{float_ins}{seed_works}{lost}",
        fnv64(all.as_bytes())
    );
    let mut problems = problems.into_inner().unwrap();
    problems.sort();
    for rep in [&rep1, &rep2] {
        problems.extend(rep.failed.iter().map(|(n, m)| format!("{n}: {m}")));
    }
    assert!(
        problems.is_empty(),
        "{} problems:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

/// The IR text of the programs that CIRKA_TEST_FILTER selects (one to four),
/// to compare two builds by hand where their hashes differ: `ci-cases: <part
/// of a path>` with `ci-filter: --release -- --ignored --test-threads=1
/// ir_text` (10-testing.md §6.2). Each variant's text, normalised as for the
/// hash, is printed in base64 lines between `IRTEXT-BEGIN <label> <bytes>`
/// and `IRTEXT-END <label>`, so that no line of a program's text reads as a
/// harness line (a string constant that says `skipped`, for example); a
/// variant without IR gives `IRTEXT-NONE <label> <reason>`. The last line,
/// `[ir-text] <n> passed, 0 failed, 0 skipped`, is the count that the Counts
/// step of a `ci-cases` run requires.
#[test]
#[ignore = "prints IR texts; run by `ci-filter: ... --ignored ... ir_text` with `ci-cases` (10-testing.md)"]
fn ir_text() {
    cirka_testkit::init();
    let filter = std::env::var("CIRKA_TEST_FILTER").unwrap_or_default();
    assert!(
        !filter.is_empty(),
        "ir_text prints whole IR texts: choose the programs with CIRKA_TEST_FILTER (`ci-cases`)"
    );
    let root = format!("{}/", repo_root().display());
    let cases: Vec<Case> = programs()
        .into_iter()
        .filter(|c| c.name.contains(&filter))
        .collect();
    assert!(
        (1..=4).contains(&cases.len()),
        "CIRKA_TEST_FILTER={filter} selects {} programs; ir_text prints 1 to 4",
        cases.len()
    );
    let mut out = String::from("\n");
    let mut printed = 0;
    for c in &cases {
        // The compiler recurses over deeply nested terms: compile on the
        // compiler's stack, not on the test harness's thread (BUG-0343).
        let variants = cirka_testkit::on_compiler_stack(|| compile_all(c, &root, false).0);
        for (label, ir) in variants {
            match ir {
                Ok(ir) => {
                    printed += 1;
                    out.push_str(&format!("IRTEXT-BEGIN {label} {}\n", ir.len()));
                    out.push_str(&base64_lines(ir.as_bytes()));
                    out.push_str(&format!("IRTEXT-END {label}\n"));
                }
                Err(e) => {
                    out.push_str(&format!("IRTEXT-NONE {label} {}\n", clip(e.lines().next())));
                }
            }
        }
    }
    assert!(printed > 0, "no variant of the programs has IR:{out}");
    out.push_str(&format!(
        "[ir-text] {printed} passed, 0 failed, 0 skipped\n"
    ));
    print!("{out}");
}

/// `bytes` in base64 (RFC 4648, with padding), in lines of at most 76
/// characters, each ended by a newline.
fn base64_lines(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len() / 57 * 77 + 80);
    for line in bytes.chunks(57) {
        for g in line.chunks(3) {
            let n = (u32::from(g[0]) << 16)
                | (u32::from(g.get(1).copied().unwrap_or(0)) << 8)
                | u32::from(g.get(2).copied().unwrap_or(0));
            for i in 0..4 {
                if i <= g.len() {
                    out.push(char::from(ABC[((n >> (18 - 6 * i)) & 63) as usize]));
                } else {
                    out.push('=');
                }
            }
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 4648's test vectors, and a line break after 57 bytes (76
    /// characters).
    #[test]
    fn base64_lines_follow_rfc_4648() {
        let cases = [
            ("", ""),
            ("f", "Zg==\n"),
            ("fo", "Zm8=\n"),
            ("foo", "Zm9v\n"),
            ("foob", "Zm9vYg==\n"),
            ("fooba", "Zm9vYmE=\n"),
            ("foobar", "Zm9vYmFy\n"),
        ];
        for (plain, coded) in cases {
            assert_eq!(base64_lines(plain.as_bytes()), coded, "{plain:?}");
        }
        let long = base64_lines(&[0xff; 58]);
        let lines: Vec<&str> = long.lines().collect();
        assert_eq!(lines.len(), 2, "{long}");
        assert_eq!(lines[0], "/".repeat(76));
        assert_eq!(lines[1], "/w==");
    }

    fn case(name: &str, header: &str) -> Case {
        Case {
            path: std::path::PathBuf::from(name),
            name: name.to_string(),
            header: Header::parse(header),
        }
    }

    fn labels(c: &Case) -> Vec<String> {
        variants(c).unwrap().into_iter().map(|v| v.label).collect()
    }

    /// Thunk bodies count; their C stubs, other functions and declarations
    /// do not.
    #[test]
    fn thunk_functions_are_the_lifted_bodies() {
        let ir = "declare ptr @cirka_force(ptr)\n\
                  define internal tailcc ptr @\"_C16Prelude.foldl$f2\"(ptr %v0.in, ptr %v1.in) #0 {\n\
                  }\n\
                  define internal tailcc ptr @\"_C21Prelude.foldl$f2$thk1\"(ptr %v0, ptr %v1) #0 {\n\
                  }\n\
                  define internal ptr @\"_C21Prelude.foldl$f2$thk1$thk\"(ptr %t) #0 {\n\
                  }\n\
                  define internal tailcc ptr @\"_C24Main.main$init$lam2$thk37\"(ptr %v0) #0 {\n\
                  }\n\
                  define internal tailcc ptr @\"_C9Main.f$thkx\"() #0 {\n\
                  }\n";
        assert_eq!(thunk_functions(ir), 2);
        assert_eq!(thunk_functions(""), 0);
        assert_eq!(
            thunk_names(ir),
            ["Prelude.foldl$f2$thk1", "Main.main$init$lam2$thk37"]
        );
        assert_eq!(
            thunk_owner("Main.main$init$lam2$thk37"),
            "Main.main$init$lam2"
        );
        assert_eq!(thunk_owner("Prelude.foldl$f2$thk1"), "Prelude.foldl$f2");
    }

    /// The labels whose thunks are listed per function: CirkaLang's.
    #[test]
    fn cirkalang_labels_are_its_files_and_packages() {
        assert!(cirkalang_label(
            "tests/cirkalang/run/v010/strict_fold.cirka"
        ));
        assert!(cirkalang_label("bench/sprites/main.cirka"));
        assert!(cirkalang_label("tests/cirkalang/packages/diamond#debug"));
        assert!(!cirkalang_label("bench/sprites/own.chs"));
        assert!(!cirkalang_label("tests/achc/run/h2/prelude.hs#O0"));
    }

    /// The two top-5 lists and the most over all variants, with their
    /// ties; a `first` of 0 counts as a ratio of 0.
    #[test]
    fn float_in_lines_list_the_most_rounds_and_work() {
        let cost = |label: &str, rounds, work, first| {
            (
                label.to_string(),
                FloatIn {
                    rounds,
                    work,
                    first,
                },
            )
        };
        let costs = [
            cost("a", 3, 100, 50),
            cost("b", 3, 200, 10),
            cost("c", 1, 50, 0),
            cost("d", 7, 70, 70),
            cost("f", 2, 10, 5),
            cost("e", 2, 10, 5),
        ];
        assert_eq!(
            float_in_lines(&costs),
            "\nIRFLOATIN-ROUNDS d 7 70 70\
             \nIRFLOATIN-ROUNDS b 3 200 10\
             \nIRFLOATIN-ROUNDS a 3 100 50\
             \nIRFLOATIN-ROUNDS e 2 10 5\
             \nIRFLOATIN-ROUNDS f 2 10 5\
             \nIRFLOATIN-WORK b 3 200 10\
             \nIRFLOATIN-WORK a 3 100 50\
             \nIRFLOATIN-WORK d 7 70 70\
             \nIRFLOATIN-WORK c 1 50 0\
             \nIRFLOATIN-WORK e 2 10 5\
             \nIRFLOATIN-MAX 6 7 d 20.00 b"
        );
        assert_eq!(
            float_in_lines(&[cost("c", 1, 50, 0)]),
            "\nIRFLOATIN-ROUNDS c 1 50 0\nIRFLOATIN-WORK c 1 50 0\nIRFLOATIN-MAX 1 1 c 0.00 c"
        );
        assert_eq!(float_in_lines(&[]), "");
    }

    /// The lost seeds, one line each, sorted by label, function and
    /// position (BUG-0344); none without any.
    #[test]
    fn seed_lost_lines() {
        let seed = |label: &str, f: &str, pos: usize| (label.to_string(), f.to_string(), pos);
        let lost = [
            seed("tests/achc/run/h2/b.hs", "Main.g", 0),
            seed("tests/achc/diff/a.hs", "Main.f", 1),
            seed("tests/achc/diff/a.hs", "Main.f", 0),
        ];
        assert_eq!(
            super::seed_lost_lines(&lost),
            "\nIRSEEDLOST tests/achc/diff/a.hs Main.f 0\
             \nIRSEEDLOST tests/achc/diff/a.hs Main.f 1\
             \nIRSEEDLOST tests/achc/run/h2/b.hs Main.g 0"
        );
        assert_eq!(super::seed_lost_lines(&[]), "");
        // The seeds' work: the five with the most, ties by label.
        let works: Vec<(String, u64)> =
            [("a", 5), ("b", 9), ("c", 1), ("d", 9), ("e", 3), ("f", 4)]
                .into_iter()
                .map(|(l, w)| (l.to_string(), w))
                .collect();
        assert_eq!(
            seed_work_lines(&works),
            "\nIRFLOATIN-SEED b 9\nIRFLOATIN-SEED d 9\nIRFLOATIN-SEED a 5\
             \nIRFLOATIN-SEED f 4\nIRFLOATIN-SEED e 3"
        );
        assert_eq!(seed_work_lines(&[]), "");
    }

    #[test]
    fn first_difference_finds_the_line() {
        assert_eq!(first_difference_line("a\nb\nc", "a\nx\nc"), 1);
        assert_eq!(first_difference_line("a\nb", "a\nb\nc"), 2);
        assert_eq!(first_difference_line("", ""), 0);
    }

    #[test]
    fn differences_name_every_label() {
        let ok = |s: &str| Ok(s.to_string());
        let first: Irs = vec![
            ("a".into(), ok("x\ny")),
            ("b".into(), ok("same")),
            ("c".into(), ok("p\nq")),
        ];
        let second: Irs = vec![
            ("c".into(), ok("p\nr")),
            ("b".into(), ok("same")),
            ("a".into(), ok("x\nz")),
        ];
        let d = differences(&first, &second);
        assert_eq!(d.len(), 2);
        assert!(d[0].starts_with("a: ") && d[0].contains("line 2"));
        assert!(d[1].starts_with("c: ") && d[1].contains("pass 2: r"));
        assert!(differences(&first, &first).is_empty());
    }

    #[test]
    fn reasons_are_one_short_line() {
        assert_eq!(one_line("a\n  b\tc"), "a b c");
        assert_eq!(one_line(""), "no reason");
        assert_eq!(one_line(&"x".repeat(500)).len(), 200);
    }

    #[test]
    fn groups_follow_the_paths() {
        let kind = |n: &str| kind_of(&case(n, ""));
        assert_eq!(kind("tests/cirkalang/run/v001/a.cirka"), Kind::CirkaRun);
        assert_eq!(kind("tests/cirkalang/packages/abstract"), Kind::Package);
        assert_eq!(kind("tests/achc/run/h1/a.hs"), Kind::AchcRun);
        assert_eq!(kind("tests/achc/diff/a.hs"), Kind::AchcDiff);
        assert_eq!(kind("bench/n-body/main.cirka"), Kind::BenchCirka);
        assert_eq!(kind("bench/n-body/own.chs"), Kind::BenchAchc);
    }

    #[test]
    fn variants_follow_the_headers() {
        let plain = case("tests/cirkalang/run/v001/a.cirka", "");
        assert_eq!(
            labels(&plain),
            [plain.name.clone(), format!("{}#debug", plain.name)]
        );
        let tsan = case("tests/cirkalang/run/v005/a.cirka", "-- tsan: 1\n");
        assert_eq!(labels(&tsan).len(), 3);
        let c = case("tests/achc/run/h1/a.hs", "-- skip-backend: interp\n");
        assert_eq!(
            labels(&c),
            [
                "tests/achc/run/h1/a.hs#O0",
                "tests/achc/run/h1/a.hs#O0#debug",
                "tests/achc/run/h1/a.hs",
                "tests/achc/run/h1/a.hs#debug",
            ]
        );
        let two = case("tests/achc/run/h1/b.hs", "-- opt-levels: 2\n");
        assert_eq!(labels(&two).len(), 2);
        let none = case("tests/achc/run/h1/c.hs", "-- opt-levels: x\n");
        assert!(variants(&none).is_err());
        // The diff suite builds at -O2 only; a benchmark has the release
        // runtime only.
        let diff = case("tests/achc/diff/d.hs", "-- skip-backend: interp\n");
        assert_eq!(labels(&diff).len(), 2);
        let bench = case("bench/n-body/main.cirka", "");
        assert_eq!(labels(&bench), ["bench/n-body/main.cirka"]);
    }
}
