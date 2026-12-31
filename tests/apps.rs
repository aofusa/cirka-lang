//! The test harness of `apps/` and `selfhost/` (FEAT-0326,
//! docs/design/18-apps.md §1.2).
//!
//! A project is a directory under `apps/` or `selfhost/` that holds a
//! `cirka.toml`. For each one the harness checks `cirka fmt --check` and
//! `cirka lint` on its `src/` (no difference, no error, no warning), runs
//! `cirka test` when the sources hold a `test`, and, for an app (a project
//! with `src/Main.cirka`), builds it with the debug runtime and runs each
//! case of `tests/cases/` (`<name>.args`, `.stdin`, `.stdout`, `.stderr`,
//! `.exitcode`, `.environ`, `.setup/`, `.files/`, `.opts`). A run has the
//! leak check on (`CIRKA_LEAK_CHECK=1`; a line `objects leaked` fails the
//! case), and unless the case opts out it also runs once with the release
//! runtime under valgrind (`CIRKA_ALLOC=system`). A case that says
//! `requires: vulkan` is skipped, with the reason, where there is no
//! Vulkan device, and fails (never blessed) on a line of the validation
//! layer in either run. An app whose `tests/build.opts` says `link: no` is
//! built to LLVM IR and verified, not linked, and has no cases.
//!
//! Every check and every case is one entry of the suite `apps`, `apps-gui-1`,
//! `apps-gui-2` or `apps-gui-3` (see below), so a failure names `<project>#fmt`,
//! `<project>#lint`, `<project>#test`, `<project>#build`, `<project>#cases` or
//! `<project>/<case>`.
//! `CIRKA_BLESS=1` writes the expected files from the run (never for a
//! leak) and formats the sources. `CIRKA_TEST_FILTER=<substring>` (CI's
//! `ci-cases`) keeps only the entries whose name contains it: they go through
//! `run_suite`, as in every harness (FEAT-1054).
//!
//! The projects are split in four test functions, so that CI runs them in
//! four shards (FEAT-0339, FEAT-0341, FEAT-0342, 10-testing.md §6):
//! `apps_gui_1`, `apps_gui_2` and `apps_gui_3` (the suites `apps-gui-1`,
//! `apps-gui-2` and `apps-gui-3`) take the projects of a game's GUI,
//! `apps/games-core/<game>/gui` and everything under it (`is_game_gui`); the
//! table `GUI_SHARDS` says which of the three takes a game (a GUI project of
//! a game that is not in the table fails all three). `apps`
//! takes every other project, so a new project that is not a game's GUI lands
//! there. Each checks that it found the projects it must (`REQUIRED_*`):
//! none passes on an empty set. Only the summary and the `memcheck` lines
//! carry the suite name of the function; the `[apps-time]` and `[apps-tests]`
//! lines (and the work and failure directories) keep `apps`, since the
//! project's path in them says which half it belongs to.
//!
//! The apps use POSIX calls: on a system other than Linux the tests skip,
//! with a line that says why. `apps_harness_*` test the harness itself on
//! the fixtures of `tests/apps-harness/` (outside `apps/`, so they are not
//! found as projects).

use cirka_testkit::{
    Case, Header, Outcome, RunOutput, VALGRIND_ERROR_CODE, bless, check_expect_with, exit_code,
    line_diff, repo_root, run_suite, save_failure, work_dir,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const SUITE: &str = "apps";
/// The shard (1 to `GUI_SHARD_COUNT`: the function `apps_gui_<n>`) of each
/// game's GUI projects, the only place that decides it (FEAT-0341's U4-s,
/// FEAT-0342's U5-s). A GUI project of a game that is not here fails every
/// GUI function: add the game, by the valgrind time of its cases, so that no
/// shard passes about 1000 s. At the speed of CI run 52449117851 the case
/// lines of the shards sum to about 1605 s, 1057 s and 596 s; the platformer
/// (FEAT-0343's U6b, about 627 s by its estimates) is in the shard 3, and the
/// mahjong's GUI (FEAT-0344's U7a, about 380 s by its estimates) is in the
/// shard 2.
const GUI_SHARDS: [(&str, usize); 7] = [
    ("bullet-hell", 3),
    ("chess", 1),
    ("dungeon", 1),
    ("mahjong", 2),
    ("platformer", 3),
    ("shooter", 2),
    ("solitaire", 2),
];
/// The number of the GUI shards: the shards of `GUI_SHARDS` are 1 to this.
const GUI_SHARD_COUNT: usize = 3;
/// What the GUI functions must find together (an empty or wrong set fails;
/// each function requires the entries of its games): the GUI projects of the
/// solitaire, the chess and the shooter (its `gui/sdl` came with FEAT-0340's
/// U3c), the roguelike's library (FEAT-0341's U4a), its `gui/headless` (U4b)
/// and its `gui/sdl` (U4c), the bullet-hell shooter's library, its
/// `gui/headless` (FEAT-0342's U5b) and its `gui/sdl` (U5c), and the
/// platformer's library, its `gui/headless` (FEAT-0343's U6b) and its
/// `gui/sdl` (U6c), and the mahjong's library (FEAT-0344's U7a), its
/// `gui/headless` (U7c) and its `gui/sdl` (U7w).
const REQUIRED_GUI: [&str; 21] = [
    "apps/games-core/solitaire/gui",
    "apps/games-core/solitaire/gui/headless",
    "apps/games-core/solitaire/gui/sdl",
    "apps/games-core/chess/gui",
    "apps/games-core/chess/gui/headless",
    "apps/games-core/chess/gui/sdl",
    "apps/games-core/shooter/gui",
    "apps/games-core/shooter/gui/headless",
    "apps/games-core/shooter/gui/sdl",
    "apps/games-core/dungeon/gui",
    "apps/games-core/dungeon/gui/headless",
    "apps/games-core/dungeon/gui/sdl",
    "apps/games-core/bullet-hell/gui",
    "apps/games-core/bullet-hell/gui/headless",
    "apps/games-core/bullet-hell/gui/sdl",
    "apps/games-core/platformer/gui",
    "apps/games-core/platformer/gui/headless",
    "apps/games-core/platformer/gui/sdl",
    "apps/games-core/mahjong/gui",
    "apps/games-core/mahjong/gui/headless",
    "apps/games-core/mahjong/gui/sdl",
];
/// What `apps` must find: the calculator and the selfhost project.
const REQUIRED_REST: [&str; 2] = ["apps/calc", "selfhost"];
/// The directories (of the repository) whose projects are tested.
const ROOTS: [&str; 2] = ["apps", "selfhost"];
/// The `PATH` of a case.
const BASE_PATH: &str = "/usr/local/bin:/usr/bin:/bin";
/// The timeout of a case (`timeout:` in `<case>.opts`), in seconds.
const DEFAULT_TIMEOUT_SECS: u64 = 60;
/// A run under valgrind may take this many times the timeout.
const MEMCHECK_FACTOR: u64 = 5;
/// The bound of a build or another tool run (the suite's watchdog stops a
/// case at 1800 s anyway).
const TOOL_TIMEOUT: Duration = Duration::from_secs(1500);
/// The most standard output, or standard error, that the harness takes from
/// one process. A process that writes more is stopped (an endless loop)
/// instead of filling the memory of the harness (BUG-0214).
const OUTPUT_CAP: usize = 16 << 20;
/// The words of `requires:` (as the `-- requires:` header of the run tests).
const REQUIREMENTS: [&str; 1] = ["vulkan"];
/// The variables that pick the Vulkan driver (scripts/env.sh sets them from
/// `CIRKA_VULKAN_ICD`): a `vulkan` case gets them from the harness.
const VULKAN_ENV: [&str; 2] = ["VK_DRIVER_FILES", "VK_ICD_FILENAMES"];
/// The extensions of the files of a case in `tests/cases/`.
const CASE_FILES: [&str; 9] = [
    "args", "stdin", "stdout", "stderr", "exitcode", "environ", "setup", "files", "opts",
];

// ---------------------------------------------------------------------
// Projects
// ---------------------------------------------------------------------

/// A project under `apps/` or `selfhost/`.
#[derive(Clone, Debug)]
struct Project {
    dir: PathBuf,
    /// The path from the repository, with `/`: the name in the reports.
    label: String,
}

impl Project {
    fn src(&self) -> PathBuf {
        self.dir.join("src")
    }

    /// An app has an entry point; a project without one is a library.
    fn is_app(&self) -> bool {
        self.src().join("Main.cirka").is_file()
    }

    fn cases_dir(&self) -> PathBuf {
        self.dir.join("tests/cases")
    }
}

/// The projects under `root`, sorted by path: the directories that hold a
/// `cirka.toml`, found without `_build`, `target` and hidden directories,
/// and without the `tests` directory of a project (its inputs may hold a
/// `cirka.toml` of their own). Labels are paths from `base`.
fn find_projects(root: &Path, base: &Path) -> Vec<Project> {
    fn walk(dir: &Path, base: &Path, out: &mut Vec<Project>) {
        let is_project = dir.join("cirka.toml").is_file();
        if is_project {
            let rel = dir.strip_prefix(base).unwrap_or(dir);
            out.push(Project {
                dir: dir.to_path_buf(),
                label: rel.to_string_lossy().replace('\\', "/"),
            });
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut subs: Vec<PathBuf> = Vec::new();
        for e in entries.flatten() {
            if !e.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            let skip = name.starts_with('.')
                || name == "_build"
                || name == "target"
                || (is_project && name == "tests");
            if !skip {
                subs.push(e.path());
            }
        }
        subs.sort();
        for s in subs {
            walk(&s, base, out);
        }
    }
    let mut out = Vec::new();
    walk(root, base, &mut out);
    out.sort_by(|a, b| a.label.cmp(&b.label));
    out
}

/// Every project of `apps/` and `selfhost/`.
fn all_projects() -> Vec<Project> {
    let repo = repo_root();
    let mut out = Vec::new();
    for r in ROOTS {
        out.extend(find_projects(&repo.join(r), &repo));
    }
    out.sort_by(|a, b| a.label.cmp(&b.label));
    out
}

/// Whether the project at `label` (a path from the repository, with `/`) is
/// a game's GUI: `apps/games-core/<game>/gui`, or a project under it
/// (`gui/headless`, `gui/sdl`): the game, or `None` for any other project.
/// The one rule of the split: the GUI functions take the projects that have a
/// game and `apps` takes the others.
fn game_of(label: &str) -> Option<&str> {
    let mut parts = label.split('/');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some("apps"), Some("games-core"), Some(game), Some("gui")) if !game.is_empty() => {
            Some(game)
        }
        _ => None,
    }
}

/// Whether the project at `label` is a game's GUI (see `game_of`).
fn is_game_gui(label: &str) -> bool {
    game_of(label).is_some()
}

/// The shard of a game's GUI projects, from `GUI_SHARDS`.
fn gui_shard_of(game: &str) -> Option<usize> {
    GUI_SHARDS.iter().find(|(g, _)| *g == game).map(|(_, n)| *n)
}

/// The suite name of the GUI function `apps_gui_<shard>` (the summary line
/// and the memcheck lines).
fn gui_suite(shard: usize) -> String {
    format!("apps-gui-{shard}")
}

/// The entries of `REQUIRED_GUI` that the GUI function `shard` must find:
/// those of its games.
fn required_gui_of(shard: usize) -> Vec<&'static str> {
    REQUIRED_GUI
        .iter()
        .copied()
        .filter(|l| game_of(l).and_then(gui_shard_of) == Some(shard))
        .collect()
}

/// One part of the split: the GUI projects of the games of one shard, or all
/// the other projects.
#[derive(Clone, Copy, Debug)]
enum Half {
    Gui(usize),
    Rest,
}

/// The projects of one part of the split. A GUI project of a game that is not
/// in `GUI_SHARDS` is an error for every GUI shard (never a default).
fn half_of(all: Vec<Project>, half: Half) -> Result<Vec<Project>, String> {
    let mut out = Vec::new();
    for p in all {
        let Some(game) = game_of(&p.label) else {
            if matches!(half, Half::Rest) {
                out.push(p);
            }
            continue;
        };
        let Half::Gui(n) = half else {
            continue;
        };
        match gui_shard_of(game) {
            Some(s) if s == n => out.push(p),
            Some(_) => {}
            None => {
                return Err(format!(
                    "[{}] the GUI project {} is of the game `{game}`, which is not in GUI_SHARDS of tests/apps.rs: add the game to GUI_SHARDS",
                    gui_suite(n),
                    p.label
                ));
            }
        }
    }
    Ok(out)
}

/// Fails (with the missing labels) unless `found` holds every label of
/// `required`: a half that found nothing, or the wrong projects, must not
/// pass.
fn require_labels(suite: &str, found: &[&str], required: &[&str]) -> Result<(), String> {
    let missing: Vec<&str> = required
        .iter()
        .copied()
        .filter(|r| !found.contains(r))
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "[{suite}] found {} projects, but not {}",
            found.len(),
            missing.join(", ")
        ))
    }
}

/// The `*.cirka` files under `dir` (as `cirka fmt` walks), sorted.
fn cirka_sources(dir: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                if !(name.starts_with('.') || name == "_build" || name == "target") {
                    walk(&e.path(), out);
                }
            } else if t.is_file() && name.ends_with(".cirka") && !name.starts_with('.') {
                out.push(e.path());
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, &mut out);
    out.sort();
    out
}

/// Whether a source has a `test` (`test "name" ...`, also inside `tests`).
fn source_has_tests(text: &str) -> bool {
    text.lines().any(|l| l.trim_start().starts_with("test \""))
}

fn project_has_tests(project: &Project) -> bool {
    cirka_sources(&project.src())
        .iter()
        .any(|f| std::fs::read_to_string(f).is_ok_and(|t| source_has_tests(&t)))
}

// ---------------------------------------------------------------------
// Cases
// ---------------------------------------------------------------------

/// The names of the cases of a project, sorted: the files `<name>.args`
/// of `tests/cases/`.
fn case_names(project: &Project) -> Result<Vec<String>, String> {
    let dir = project.cases_dir();
    let entries = match std::fs::read_dir(&dir) {
        Ok(r) => r,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("cannot read {}: {e}", dir.display())),
    };
    let mut names = Vec::new();
    for e in entries {
        let e = e.map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
        let file = e.file_name().to_string_lossy().into_owned();
        if let Some(n) = file.strip_suffix(".args")
            && !n.is_empty()
            && e.path().is_file()
        {
            names.push(n.to_string());
        }
    }
    names.sort();
    Ok(names)
}

/// The check of `tests/cases/` itself: a file that no case owns (a typo
/// like `x.stdou`, or an `.stdout` without its `.args`), and cases in a
/// library or in an app that is not linked, are mistakes that would pass
/// silently.
fn check_cases_dir(project: &Project) -> Result<(), String> {
    let dir = project.cases_dir();
    if !dir.is_dir() {
        return Ok(());
    }
    if !project.is_app() {
        return Err(format!(
            "{} has tests/cases/ but no src/Main.cirka: only an app has cases",
            project.label
        ));
    }
    if !links(project)? {
        return Err(format!(
            "{} has tests/cases/ but tests/build.opts says `link: no`: an app that is not \
             linked has no cases",
            project.label
        ));
    }
    let names = case_names(project)?;
    let entries =
        std::fs::read_dir(&dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
    let mut problems = Vec::new();
    for e in entries.flatten() {
        let file = e.file_name().to_string_lossy().into_owned();
        if file.starts_with('.') {
            continue;
        }
        let Some((base, ext)) = file.rsplit_once('.') else {
            problems.push(format!("{file}: not a file of a case"));
            continue;
        };
        if !CASE_FILES.contains(&ext) {
            problems.push(format!("{file}: unknown extension `.{ext}`"));
            continue;
        }
        if !names.iter().any(|n| n == base) {
            problems.push(format!("{file}: there is no {base}.args"));
        }
        // `.setup` and `.files` are directories, the others plain files.
        let path = e.path();
        let want_dir = matches!(ext, "setup" | "files");
        if want_dir && !path.is_dir() {
            problems.push(format!("{file}: must be a directory"));
        } else if !want_dir && !path.is_file() {
            problems.push(format!("{file}: must be a file"));
        }
    }
    problems.sort();
    if problems.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "tests/cases/ of {}:\n{}",
            project.label,
            problems.join("\n")
        ))
    }
}

/// The options of a case (`<name>.opts`).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Options {
    timeout: u64,
    memcheck: bool,
    /// `signal: ok`: the program may end by a signal (exit code 128 + N).
    signal_ok: bool,
    /// `requires: <word>...`: what the case needs (`REQUIREMENTS`).
    requires: Vec<String>,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            timeout: DEFAULT_TIMEOUT_SECS,
            memcheck: true,
            signal_ok: false,
            requires: Vec::new(),
        }
    }
}

/// `key: value` lines: `timeout: <seconds>`, `memcheck: skip`, `signal: ok`
/// and `requires: <word>...`. Blank lines and lines that start with `#` are
/// ignored.
fn parse_opts(text: &str) -> Result<Options, String> {
    let mut o = Options::default();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (k, v) = line
            .split_once(':')
            .ok_or_else(|| format!("`{line}` is not `key: value`"))?;
        let v = v.trim();
        match k.trim() {
            "timeout" => {
                o.timeout = v
                    .parse::<u64>()
                    .ok()
                    .filter(|t| *t > 0)
                    .ok_or_else(|| format!("timeout: `{v}` is not a number of seconds"))?;
            }
            "memcheck" => {
                if v == "skip" {
                    o.memcheck = false;
                } else {
                    return Err(format!("memcheck: `{v}` (only `skip` is known)"));
                }
            }
            "signal" => {
                if v == "ok" {
                    o.signal_ok = true;
                } else {
                    return Err(format!("signal: `{v}` (only `ok` is known)"));
                }
            }
            "requires" => {
                if v.is_empty() {
                    return Err("requires: no word (only `vulkan` is known)".to_string());
                }
                for w in v.split_whitespace() {
                    if !REQUIREMENTS.contains(&w) {
                        return Err(format!("requires: `{w}` (only `vulkan` is known)"));
                    }
                    o.requires.push(w.to_string());
                }
            }
            other => {
                return Err(format!(
                    "unknown option `{other}` (timeout, memcheck, signal, requires)"
                ));
            }
        }
    }
    Ok(o)
}

/// The arguments of `<name>.args`: one per line, no quoting; an empty file
/// has none.
fn parse_args_file(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    text.strip_suffix('\n')
        .unwrap_or(text)
        .split('\n')
        .map(str::to_string)
        .collect()
}

/// `KEY=VALUE` lines (blank lines are ignored).
fn parse_environ(text: &str) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        match line.split_once('=') {
            Some((k, v)) if !k.is_empty() => out.push((k.to_string(), v.to_string())),
            _ => return Err(format!("`{line}` is not `KEY=VALUE`")),
        }
    }
    Ok(out)
}

/// The paths and names that the files of a case write as `${PROJECT}`,
/// `${REPO}`, `${WORK}`, `${RUNTIME_DIR}` and `${CLANG}`.
#[derive(Clone, Debug)]
struct Paths {
    project: String,
    repo: String,
    work: String,
    /// The directory with `libcirka_rt.a` (release) and
    /// `debug/libcirka_rt.a`, as `CIRKA_RUNTIME_DIR` names it.
    runtime_dir: String,
    /// The `clang` of the builds (`CIRKA_CLANG`, else `clang`) as an
    /// absolute path, found in the harness's own `PATH`: a case's `PATH` is
    /// shorter, and the program must still find the compiler. `None` when it
    /// is not found (`clang_err` says so; a case that names `${CLANG}`
    /// fails with it).
    clang: Option<String>,
    clang_err: String,
}

/// The directory of the runtime libraries that programs link against, in
/// the layout of `CIRKA_RUNTIME_DIR`: that variable's directory, else a
/// directory of copies of the libraries that `cirka` finds by itself (the
/// release one at the top, the debug one in `debug/`).
fn runtime_dir() -> Result<PathBuf, String> {
    static DIR: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    DIR.get_or_init(|| {
        let cfg = cirka_driver::Config::from_env();
        if let Some(d) = &cfg.runtime_dir {
            return std::fs::canonicalize(d)
                .map_err(|e| format!("cannot resolve CIRKA_RUNTIME_DIR {}: {e}", d.display()));
        }
        use cirka_driver::native::{RuntimeKind, find_runtime};
        let release = find_runtime(&cfg, RuntimeKind::Release)?;
        let debug = find_runtime(&cfg, RuntimeKind::Debug)?;
        let dir = reset_dir(&work_dir("apps-runtime", "rt"))?;
        std::fs::create_dir_all(dir.join("debug"))
            .map_err(|e| format!("cannot create {}: {e}", dir.join("debug").display()))?;
        for (from, to) in [
            (release, dir.join("libcirka_rt.a")),
            (debug, dir.join("debug/libcirka_rt.a")),
        ] {
            std::fs::copy(&from, &to)
                .map_err(|e| format!("cannot copy {} to {}: {e}", from.display(), to.display()))?;
        }
        Ok(dir)
    })
    .clone()
}

impl Paths {
    fn new(project: &Project, work: &Path) -> Result<Paths, String> {
        let canon = |p: &Path| {
            std::fs::canonicalize(p)
                .map(|p| p.to_string_lossy().into_owned())
                .map_err(|e| format!("cannot resolve {}: {e}", p.display()))
        };
        let name = cirka_driver::Config::from_env().clang;
        let (clang, clang_err) =
            match resolve_command(&name, &std::env::var_os("PATH").unwrap_or_default()) {
                Some(p) => (Some(p.to_string_lossy().into_owned()), String::new()),
                None => (
                    None,
                    format!(
                        "${{CLANG}}: `{name}` (CIRKA_CLANG, else the default) is not found in PATH"
                    ),
                ),
            };
        Ok(Paths {
            project: canon(&project.dir)?,
            repo: canon(&repo_root())?,
            work: canon(work)?,
            runtime_dir: canon(&runtime_dir()?)?,
            clang,
            clang_err,
        })
    }

    /// The placeholder `${CLANG}` in `text` needs a `clang` that was found.
    fn need_clang(&self, text: &str) -> Result<(), String> {
        if self.clang.is_none() && text.contains("${CLANG}") {
            Err(self.clang_err.clone())
        } else {
            Ok(())
        }
    }

    /// The placeholders of an argument, a value or a name, as paths.
    fn expand(&self, s: &str) -> String {
        let out = s
            .replace("${PROJECT}", &self.project)
            .replace("${REPO}", &self.repo)
            .replace("${WORK}", &self.work)
            .replace("${RUNTIME_DIR}", &self.runtime_dir);
        match &self.clang {
            Some(c) => out.replace("${CLANG}", c),
            None => out,
        }
    }

    /// The paths of a run's output, as placeholders. Only a whole path
    /// counts (see [`replace_path`]); the longest goes first, so that the
    /// work directory under the repository is `${WORK}`. A `clang` that is
    /// not a path (the name `clang`) is not put back: it would replace the
    /// word wherever it is.
    fn collapse(&self, s: &str) -> String {
        let mut pairs = vec![
            (&self.work, "${WORK}"),
            (&self.project, "${PROJECT}"),
            (&self.repo, "${REPO}"),
            (&self.runtime_dir, "${RUNTIME_DIR}"),
        ];
        if let Some(c) = &self.clang
            && c.starts_with('/')
        {
            pairs.push((c, "${CLANG}"));
        }
        pairs.sort_by_key(|(p, _)| std::cmp::Reverse(p.len()));
        let mut out = s.to_string();
        for (path, placeholder) in pairs {
            if !path.is_empty() {
                out = replace_path(&out, path, placeholder);
            }
        }
        out
    }
}

/// The command `name` as an absolute path: itself when it has a `/`, else
/// the first executable file of that name in a directory of `path` (an
/// absolute one).
fn resolve_command(name: &str, path: &std::ffi::OsStr) -> Option<PathBuf> {
    fn executable(p: &Path) -> bool {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        }
        #[cfg(not(unix))]
        {
            p.is_file()
        }
    }
    if name.contains('/') {
        return std::path::absolute(name).ok().filter(|p| executable(p));
    }
    std::env::split_paths(path)
        .filter(|d| d.is_absolute())
        .map(|d| d.join(name))
        .find(|p| executable(p))
}

/// Whether `c` can be part of a file name.
fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '+' | '@')
}

/// `text` with each occurrence of the path `path` replaced by `with`, where
/// the path is whole: not the end of a longer name before it (`/y/work`
/// holds `/work`), and not the start of one after it (`/workspace` holds
/// `/work`). A `.` ends a path unless a name character follows it.
fn replace_path(text: &str, path: &str, with: &str) -> String {
    let mut out = String::new();
    let mut last = 0;
    for (i, m) in text.match_indices(path) {
        let end = i + m.len();
        let before_ok = !text[..i].chars().next_back().is_some_and(is_name_char);
        let mut after = text[end..].chars();
        let after_ok = match after.next() {
            None => true,
            Some('.') => !after.next().is_some_and(is_name_char),
            Some(c) => !is_name_char(c),
        };
        if before_ok && after_ok {
            out.push_str(&text[last..i]);
            out.push_str(with);
            last = end;
        }
    }
    out.push_str(&text[last..]);
    out
}

/// What a case runs with.
#[derive(Clone, Debug)]
struct CaseSpec {
    args: Vec<String>,
    stdin: Option<Vec<u8>>,
    environ: Vec<(String, String)>,
    options: Options,
}

fn read_optional(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(path) {
        Ok(t) => Ok(Some(t)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
}

fn load_spec(cases: &Path, name: &str, paths: &Paths) -> Result<CaseSpec, String> {
    let file = |ext: &str| cases.join(format!("{name}.{ext}"));
    let args_text =
        read_optional(&file("args"))?.ok_or_else(|| format!("{name}.args is missing"))?;
    paths.need_clang(&args_text)?;
    let args: Vec<String> = parse_args_file(&args_text)
        .iter()
        .map(|a| paths.expand(a))
        .collect();
    let stdin = match std::fs::read(file("stdin")) {
        Ok(b) => Some(b),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("cannot read {name}.stdin: {e}")),
    };
    let environ = match read_optional(&file("environ"))? {
        Some(t) => {
            paths.need_clang(&t)?;
            parse_environ(&t)
                .map_err(|e| format!("{name}.environ: {e}"))?
                .into_iter()
                .map(|(k, v)| (k, paths.expand(&v)))
                .collect()
        }
        None => Vec::new(),
    };
    let options = match read_optional(&file("opts"))? {
        Some(t) => parse_opts(&t).map_err(|e| format!("{name}.opts: {e}"))?,
        None => Options::default(),
    };
    Ok(CaseSpec {
        args,
        stdin,
        environ,
        options,
    })
}

/// The expected exit code (`<name>.exitcode`, default 0).
fn expected_code(path: &Path) -> Result<i32, String> {
    match read_optional(path)? {
        None => Ok(0),
        Some(t) => t.trim().parse().map_err(|_| {
            format!(
                "{} must hold an exit code, not `{}`",
                path.display(),
                t.trim()
            )
        }),
    }
}

/// The files under `root` as (path from `root` with `/`, path), sorted.
fn list_files(root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    fn walk(dir: &Path, rel: &str, out: &mut Vec<(String, PathBuf)>) -> Result<(), String> {
        let entries =
            std::fs::read_dir(dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
        for e in entries {
            let e = e.map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
            let name = e.file_name().to_string_lossy().into_owned();
            let rel_name = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            let t = e
                .file_type()
                .map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
            if t.is_dir() {
                walk(&e.path(), &rel_name, out)?;
            } else if t.is_file() {
                out.push((rel_name, e.path()));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(root, "", &mut out)?;
    out.sort();
    Ok(out)
}

/// Copies the directory `from` to `to` (which exists), each file name
/// passed through `rename`. Symbolic links are refused.
fn copy_dir(from: &Path, to: &Path, rename: &dyn Fn(&str) -> String) -> Result<(), String> {
    let entries =
        std::fs::read_dir(from).map_err(|e| format!("cannot read {}: {e}", from.display()))?;
    for e in entries {
        let e = e.map_err(|e| format!("cannot read {}: {e}", from.display()))?;
        let name = rename(&e.file_name().to_string_lossy());
        if name.is_empty() || name.contains('/') {
            return Err(format!(
                "{}: the name `{name}` is not a file name",
                from.display()
            ));
        }
        let dest = to.join(&name);
        let t = e
            .file_type()
            .map_err(|e| format!("cannot read {}: {e}", from.display()))?;
        if t.is_dir() {
            std::fs::create_dir_all(&dest)
                .map_err(|e| format!("cannot create {}: {e}", dest.display()))?;
            copy_dir(&e.path(), &dest, rename)?;
        } else if t.is_file() {
            std::fs::copy(e.path(), &dest)
                .map_err(|e| format!("cannot copy to {}: {e}", dest.display()))?;
        } else {
            return Err(format!(
                "{} is not a file or a directory (symbolic links are not copied)",
                e.path().display()
            ));
        }
    }
    Ok(())
}

/// An empty directory at `dir`, and its resolved path.
fn reset_dir(dir: &Path) -> Result<PathBuf, String> {
    match std::fs::remove_dir_all(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("cannot remove {}: {e}", dir.display())),
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    std::fs::canonicalize(dir).map_err(|e| format!("cannot resolve {}: {e}", dir.display()))
}

/// The work directory of a run: empty but for the copy of `.setup/`.
fn start_fresh(raw: &Path, setup: &Path, project: &Project) -> Result<(PathBuf, Paths), String> {
    let work = reset_dir(raw)?;
    let paths = Paths::new(project, &work)?;
    if setup.is_dir() {
        copy_dir(setup, &work, &|n| paths.expand(n))?;
    }
    Ok((work, paths))
}

/// The cleared environment of a case, then its `.environ`.
fn prepare(cmd: &mut Command, spec: &CaseSpec, work: &Path) {
    cmd.args(&spec.args)
        .current_dir(work)
        .env_clear()
        .env("PATH", BASE_PATH)
        .env("HOME", work)
        .env("LANG", "C.UTF-8")
        .env("TERM", "dumb")
        .env("CIRKA_LEAK_CHECK", "1");
    for (k, v) in vulkan_env(&spec.options) {
        cmd.env(k, v);
    }
    for (k, v) in &spec.environ {
        cmd.env(k, v);
    }
}

/// The variables of `VULKAN_ENV` that the harness has, for a `vulkan` case;
/// none for another.
fn vulkan_env(o: &Options) -> Vec<(&'static str, std::ffi::OsString)> {
    if !o.requires.iter().any(|w| w == "vulkan") {
        return Vec::new();
    }
    VULKAN_ENV
        .iter()
        .filter_map(|k| std::env::var_os(k).map(|v| (*k, v)))
        .collect()
}

/// Why a case cannot run here, if something it requires is missing.
fn missing_requirement(o: &Options) -> Option<String> {
    if o.requires.iter().any(|w| w == "vulkan") {
        return cirka_integration::vulkan_missing().map(|why| format!("requires vulkan: {why}"));
    }
    None
}

/// The lines of the validation layer in a run's output (a `vulkan` case),
/// as a failure.
fn validation_failure(o: &Options, run: &str, stdout: &str, stderr: &str) -> Option<String> {
    if !o.requires.iter().any(|w| w == "vulkan") {
        return None;
    }
    let mut lines = cirka_testkit::validation_errors(stdout.as_bytes());
    lines.extend(cirka_testkit::validation_errors(stderr.as_bytes()));
    if lines.is_empty() {
        return None;
    }
    Some(format!(
        "the validation layer reported in the {run} (never blessed):\n{}",
        lines.join("\n")
    ))
}

/// A finished process: its output, and the signal that ended it, if one did.
/// (An exit code of 128 and above is only a code; a signal is not.)
struct Ended {
    out: RunOutput,
    signal: Option<i32>,
}

#[cfg(unix)]
fn signal_of(status: std::process::ExitStatus) -> Option<i32> {
    use std::os::unix::process::ExitStatusExt;
    status.signal()
}

#[cfg(not(unix))]
fn signal_of(_status: std::process::ExitStatus) -> Option<i32> {
    None
}

/// What a reader thread has read so far.
type Captured = std::sync::Arc<std::sync::Mutex<Vec<u8>>>;

fn take_captured(buf: &Captured) -> Vec<u8> {
    std::mem::take(&mut *buf.lock().unwrap_or_else(|p| p.into_inner()))
}

/// Like `run_with_stdin_timeout`, but it also tells the signal that ended
/// the process. A process that has not ended after `limit` is killed, and
/// the result is an error of kind `TimedOut`.
///
/// The process runs in a process group of its own (BUG-0215): whatever it
/// ends with, the group is killed, so nothing it started is left running.
/// If a process of the group still holds the output pipes
/// `cirka_testkit::PIPE_GRACE` after the process ended, the result is an
/// error of kind `ResourceBusy` with what was read.
fn run_process(mut cmd: Command, stdin: Option<&[u8]>, limit: Duration) -> std::io::Result<Ended> {
    use std::io::Write;
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    let mut child = cmd.spawn()?;
    let pgid = child.id();
    if let Some(data) = stdin {
        let mut si = child.stdin.take().unwrap();
        let data = data.to_vec();
        std::thread::spawn(move || {
            let _ = si.write_all(&data);
        });
    }
    // The pipes are read while the process runs, so that a full pipe
    // cannot block it.
    let mut out = child.stdout.take().unwrap();
    let mut err = child.stderr.take().unwrap();
    // Each reader stops at `OUTPUT_CAP` and says so in its flag.
    let over_out = std::sync::Arc::new(AtomicBool::new(false));
    let over_err = std::sync::Arc::new(AtomicBool::new(false));
    let buf_out = Captured::default();
    let buf_err = Captured::default();
    let (flag_out, flag_err) = (over_out.clone(), over_err.clone());
    let (shared_out, shared_err) = (buf_out.clone(), buf_err.clone());
    let read_out = std::thread::spawn(move || read_capped(&mut out, &flag_out, &shared_out));
    let read_err = std::thread::spawn(move || read_capped(&mut err, &flag_err, &shared_err));
    let deadline = std::time::Instant::now() + limit;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => {}
            Err(e) => {
                cirka_testkit::kill_group(pgid);
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
        }
        if over_out.load(Ordering::SeqCst) || over_err.load(Ordering::SeqCst) {
            cirka_testkit::kill_group(pgid);
            let _ = child.kill();
            let _ = child.wait();
            // The reader that passed the cap has stopped reading, and what
            // it read is in its buffer: nothing waits on a grandchild.
            return Err(if over_out.load(Ordering::SeqCst) {
                output_overflow("standard output", &take_captured(&buf_out))
            } else {
                output_overflow("standard error", &take_captured(&buf_err))
            });
        }
        if std::time::Instant::now() >= deadline {
            cirka_testkit::kill_group(pgid);
            let _ = child.kill();
            let _ = child.wait();
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                format!("the process did not end in {limit:?}"),
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    // The process has ended; a process it started may still hold the pipes.
    let readers = [&read_out, &read_err];
    let all_read = cirka_testkit::wait_threads(&readers, cirka_testkit::PIPE_GRACE);
    // Nothing the process started is left running. What is in the pipes
    // stays there for the readers.
    cirka_testkit::kill_group(pgid);
    if !all_read {
        cirka_testkit::wait_threads(&readers, cirka_testkit::PIPE_GRACE);
    }
    let stdout = take_captured(&buf_out);
    let stderr = take_captured(&buf_err);
    // A process may also end by itself once a reader has stopped (a write
    // to the closed pipe): the output is cut all the same.
    if over_out.load(Ordering::SeqCst) {
        return Err(output_overflow("standard output", &stdout));
    }
    if over_err.load(Ordering::SeqCst) {
        return Err(output_overflow("standard error", &stderr));
    }
    if !all_read {
        return Err(std::io::Error::new(
            std::io::ErrorKind::ResourceBusy,
            format!(
                "a process started by the case still holds its output, so it was killed (a \
                 background job that the program should not leave behind?); what was read:\n\
                 stdout:\n{}\nstderr:\n{}",
                excerpt(&stdout),
                excerpt(&stderr)
            ),
        ));
    }
    Ok(Ended {
        out: RunOutput {
            stdout: String::from_utf8_lossy(&stdout).into_owned(),
            stderr: String::from_utf8_lossy(&stderr).into_owned(),
            code: exit_code(status),
        },
        signal: signal_of(status),
    })
}

/// Reads `pipe` to its end, or to [`OUTPUT_CAP`] bytes, into `buf`: past
/// the cap it stops reading (the pipe closes when the caller drops it) and
/// sets `over`.
fn read_capped(pipe: &mut impl std::io::Read, over: &AtomicBool, buf: &Captured) {
    let mut chunk = [0u8; 8192];
    loop {
        match pipe.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                let mut v = buf.lock().unwrap_or_else(|p| p.into_inner());
                v.extend_from_slice(&chunk[..n]);
                if v.len() > OUTPUT_CAP {
                    v.truncate(OUTPUT_CAP);
                    over.store(true, Ordering::SeqCst);
                    break;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
}

/// The first and last 2 KiB of `bytes` (all of it if it is short).
fn excerpt(bytes: &[u8]) -> String {
    const SHOWN: usize = 2048;
    if bytes.len() <= 2 * SHOWN {
        String::from_utf8_lossy(bytes).into_owned()
    } else {
        format!(
            "{}\n[...]\n{}",
            String::from_utf8_lossy(&bytes[..SHOWN]),
            String::from_utf8_lossy(&bytes[bytes.len() - SHOWN..])
        )
    }
}

/// The error of a process that wrote more than [`OUTPUT_CAP`] to the stream
/// `name`. The first and last 2 KiB of what was read show what it repeated
/// (the failure's message is kept in `_build/test-failures`).
fn output_overflow(name: &str, bytes: &[u8]) -> std::io::Error {
    const SHOWN: usize = 2048;
    let shown = excerpt(bytes);
    std::io::Error::new(
        std::io::ErrorKind::OutOfMemory,
        format!(
            "the program wrote more than {} MiB to {name}, so it was stopped (an endless \
             loop?); the first and last {} KiB of it:\n{shown}",
            OUTPUT_CAP >> 20,
            SHOWN >> 10
        ),
    )
}

fn run_limited(cmd: Command, stdin: Option<&[u8]>, secs: u64) -> Result<Ended, String> {
    run_process(cmd, stdin, Duration::from_secs(secs)).map_err(|e| match e.kind() {
        std::io::ErrorKind::TimedOut => {
            format!("timed out after {secs} s (`timeout: <seconds>` in <case>.opts changes it)")
        }
        std::io::ErrorKind::OutOfMemory | std::io::ErrorKind::ResourceBusy => e.to_string(),
        _ => format!("cannot run the program: {e}"),
    })
}

/// The leak report of the debug runtime on standard error: the line
/// `cirka: N objects leaked`, or `cirka: leak check skipped: N threads
/// still running` (no check was made, so nothing is known), or `cirka:
/// caf_held mismatch: walk N, live objects M` (the runtime's own count of
/// the live blocks disagrees with the walk from the roots). Whatever
/// `.stderr` says, either fails the case.
fn leak_report(stderr: &str) -> Option<&str> {
    stderr.lines().find(|l| {
        l.contains("objects leaked")
            || l.contains("leak check skipped")
            || l.contains("caf_held mismatch")
    })
}

/// The messages with which the runtime ends a program that cannot go on
/// (`io::fatal`, the handlers of `SIGSEGV` and of a stack overflow): each
/// is a whole line on standard error, and the exit status that follows
/// (2, 3, 251 or 139) is no mark of a crash. The first such line is one of
/// these, or starts with one of the prefixes.
const FATAL_LINES: [&str; 18] = [
    "stack overflow",
    "segmentation fault",
    "out of memory",
    "out of memory (region exhausted)",
    "cannot create the main thread",
    "cannot create a thread",
    "cannot create an epoll instance",
    "cannot create an eventfd",
    "cannot watch the eventfd",
    "not an event loop",
    "not an event loop remote",
    "no event loop is running on this thread",
    "not a descriptor object",
    "not a mapping object",
    "cirka: getrandom failed",
    "cirka runtime: internal error",
    "too many live C callbacks (at most 4096)",
    "cirka_loop_run called from a callback of the same loop",
];
const FATAL_PREFIXES: [&str; 5] = [
    "internal error: ",
    "cirka debug runtime: ",
    "cirka_callback_free: ",
    "cirka_fd_handle: ",
    "cirka: out of memory in ",
];

/// The line of a fatal error of the runtime (see [`FATAL_LINES`]).
fn runtime_fatal(stderr: &str) -> Option<&str> {
    stderr
        .lines()
        .find(|l| FATAL_LINES.contains(l) || FATAL_PREFIXES.iter().any(|p| l.starts_with(p)))
}

/// Why the program crashed (it was killed by a signal, or the runtime
/// reported a fatal error), if it did. That fails the case, and is never
/// blessed, unless the case says `signal: ok`.
fn crash_of(e: &Ended) -> Option<String> {
    if let Some(sig) = e.signal {
        return Some(format!("the program was killed by signal {sig}"));
    }
    runtime_fatal(&e.out.stderr)
        .map(|l| format!("the runtime ended the program with a fatal error: `{l}`"))
}

/// A run of the release program under valgrind (memcheck, not quiet, so
/// that the summary is printed even when the program dies by a signal).
/// `--error-exitcode` makes a normal exit with errors fail too. The shell
/// raises the soft limit of open descriptors to the hard one first (see
/// `cirka_testkit::valgrind_command`).
fn valgrind_run(exe: &Path) -> Command {
    let mut cmd = Command::new("sh");
    cmd.args([
        "-c",
        r#"ulimit -S -n "$(ulimit -H -n)" 2>/dev/null; exec "$@""#,
        "sh",
    ])
    .arg(valgrind_bin())
    .arg(format!("--error-exitcode={VALGRIND_ERROR_CODE}"))
    .arg("--leak-check=no")
    .arg(exe);
    cmd
}

/// The number of errors in valgrind's `ERROR SUMMARY: N errors ...` line.
fn valgrind_error_count(stderr: &str) -> Option<usize> {
    const MARK: &str = "ERROR SUMMARY:";
    let line = stderr.lines().find(|l| l.contains(MARK))?;
    let rest = &line[line.find(MARK)? + MARK.len()..];
    rest.trim_start()
        .split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

/// Why a run under valgrind failed: errors in its summary (warnings and
/// their continuation lines are no errors), or no summary.
fn valgrind_problem(stderr: &str) -> Option<String> {
    match valgrind_error_count(stderr) {
        Some(0) => None,
        Some(n) => Some(format!("{n} errors:\n{stderr}")),
        None => Some(format!("no ERROR SUMMARY:\n{stderr}")),
    }
}

/// Compares the bytes of an expected file; in bless mode writes them.
fn check_bytes(expected: &Path, actual: &[u8], bless: bool) -> Result<(), String> {
    let want =
        std::fs::read(expected).map_err(|e| format!("cannot read {}: {e}", expected.display()))?;
    if want == actual {
        return Ok(());
    }
    if bless {
        return std::fs::write(expected, actual)
            .map_err(|e| format!("cannot write {}: {e}", expected.display()));
    }
    match (std::str::from_utf8(&want), std::str::from_utf8(actual)) {
        (Ok(w), Ok(a)) => Err(format!(
            "differs from {} (set CIRKA_BLESS=1 to update)\n{}",
            expected.display(),
            line_diff(w, a)
        )),
        _ => Err(format!(
            "binary file differs from {} ({} bytes expected, {} written)",
            expected.display(),
            want.len(),
            actual.len()
        )),
    }
}

/// Writes (or deletes, for 0) `<name>.exitcode` in bless mode.
fn bless_code(path: &Path, code: i32) -> Result<(), String> {
    if code == 0 {
        return match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("cannot remove {}: {e}", path.display())),
        };
    }
    let text = format!("{code}\n");
    if std::fs::read_to_string(path).ok().as_deref() != Some(text.as_str()) {
        std::fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    }
    Ok(())
}

/// A failed case: the message, and the files kept in `_build/test-failures/`.
struct CaseFail {
    msg: String,
    artifacts: Vec<(String, String)>,
}

impl From<String> for CaseFail {
    fn from(msg: String) -> CaseFail {
        CaseFail {
            msg,
            artifacts: Vec::new(),
        }
    }
}

/// The result of a case: passed (`Ok(None)`), passed but for a check that a
/// missing tool skipped (`Ok(Some(why))`), or failed.
type CaseResult = Result<Option<String>, CaseFail>;

fn valgrind_bin() -> String {
    std::env::var("CIRKA_VALGRIND_BIN")
        .ok()
        .filter(|b| !b.is_empty())
        .unwrap_or_else(|| "valgrind".into())
}

/// Whether `tool --version` runs.
fn tool_runs(tool: &str) -> bool {
    Command::new(tool)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

/// The line of the time of a case's run (`debug`, or `valgrind` for the
/// release build under valgrind), written whether or not the run passed:
/// `[apps-time] <project>/<case> <run>: <seconds> s`. Information only,
/// never part of pass or fail (BUG-0335). `scripts/test-counts.py` counts
/// none of these lines: they end in ` s` (a suite's summary ends in
/// `skipped`, the memcheck count in `valgrind`), the tag is followed by
/// the project's path (not a number or `memcheck:`), and they never hold
/// the word `skipped` (a skip line): a name with it is written `skipped_`.
fn time_line(label: &str, case: &str, run: &str, took: Duration) -> String {
    let name = format!("{label}/{case}").replace("skipped", "skipped_");
    format!("[{SUITE}-time] {name} {run}: {:.1} s\n", took.as_secs_f64())
}

/// One case: the run with the debug runtime and the leak check (output,
/// exit code, files), then the run under valgrind.
fn check_case(project: &Project, builds: &Builds, name: &str, bless: bool) -> CaseResult {
    let cases = project.cases_dir();
    let setup = cases.join(format!("{name}.setup"));
    let work_raw = work_dir(SUITE, &format!("{}/{}", project.label, name));
    let (work, paths) = start_fresh(&work_raw, &setup, project)?;
    let spec = load_spec(&cases, name, &paths)?;
    if let Some(why) = missing_requirement(&spec.options) {
        return Ok(Some(why));
    }
    let exe = builds
        .debug()
        .map_err(|_| format!("the app does not build (see {}#build)", project.label))?;
    let mut cmd = Command::new(exe);
    prepare(&mut cmd, &spec, &work);
    let started = Instant::now();
    let ended = run_limited(cmd, spec.stdin.as_deref(), spec.options.timeout);
    eprint!(
        "{}",
        time_line(&project.label, name, "debug", started.elapsed())
    );
    let ended = ended?;
    let out = RunOutput {
        stdout: paths.collapse(&ended.out.stdout),
        stderr: paths.collapse(&ended.out.stderr),
        code: ended.out.code,
    };
    let artifacts = vec![
        ("stdout".to_string(), out.stdout.clone()),
        ("stderr".to_string(), out.stderr.clone()),
        ("exitcode".to_string(), format!("{}\n", out.code)),
    ];
    let fail = |msg: String| CaseFail {
        msg,
        artifacts: artifacts.clone(),
    };
    if let Some(msg) = validation_failure(&spec.options, "debug run", &out.stdout, &out.stderr) {
        return Err(fail(msg));
    }
    if leak_report(&out.stderr).is_some() {
        return Err(fail(format!(
            "the debug runtime reports a leak, or no leak check (never blessed; `exit` and panics \
             check too: free everything before them):\n{}",
            out.stderr
        )));
    }
    if let Some(why) = crash_of(&ended)
        && !spec.options.signal_ok
    {
        return Err(fail(format!(
            "{why} (exit code {}): a crash is never blessed (`signal: ok` in <case>.opts allows \
             it):\n{}",
            out.code, out.stderr
        )));
    }
    let file = |ext: &str| cases.join(format!("{name}.{ext}"));
    let mut problems: Vec<String> = Vec::new();
    for (ext, actual) in [("stdout", &out.stdout), ("stderr", &out.stderr)] {
        if let Err(e) = check_expect_with(&file(ext), actual, bless) {
            problems.push(format!("{ext}: {e}"));
        }
    }
    if bless {
        bless_code(&file("exitcode"), out.code)?;
    } else {
        let want = expected_code(&file("exitcode"))?;
        if out.code != want {
            problems.push(format!("exit code {} (expected {want})", out.code));
        }
    }
    let files = file("files");
    if files.is_dir() {
        for (rel, expected) in list_files(&files)? {
            match std::fs::read(work.join(&rel)) {
                Err(e) => problems.push(format!("{rel}: the program did not write it ({e})")),
                Ok(bytes) => {
                    let actual = match String::from_utf8(bytes) {
                        Ok(s) => paths.collapse(&s).into_bytes(),
                        Err(e) => e.into_bytes(),
                    };
                    if let Err(e) = check_bytes(&expected, &actual, bless) {
                        problems.push(format!("{rel}: {e}"));
                    }
                }
            }
        }
    }
    if !problems.is_empty() {
        return Err(fail(problems.join("\n")));
    }
    if !spec.options.memcheck {
        return Ok(None);
    }
    let bin = valgrind_bin();
    if !tool_runs(&bin) {
        return Ok(Some(format!(
            "memcheck skipped: {bin} (CIRKA_VALGRIND_BIN) is not installed"
        )));
    }
    let release = builds
        .release()
        .map_err(|_| format!("the release build fails (see {}#build)", project.label))?;
    let (work, paths) = start_fresh(&work_raw, &setup, project)?;
    let mut cmd = valgrind_run(&release);
    prepare(&mut cmd, &spec, &work);
    cmd.env("CIRKA_ALLOC", "system");
    // valgrind of a private installation finds its files through this.
    if let Some(lib) = std::env::var_os("VALGRIND_LIB") {
        cmd.env("VALGRIND_LIB", lib);
    }
    let secs = spec.options.timeout * MEMCHECK_FACTOR;
    let started = Instant::now();
    let r = run_limited(cmd, spec.stdin.as_deref(), secs);
    eprint!(
        "{}",
        time_line(&project.label, name, "valgrind", started.elapsed())
    );
    let r = r?.out;
    if let Some(msg) = validation_failure(&spec.options, "run under valgrind", &r.stdout, &r.stderr)
    {
        return Err(fail(msg));
    }
    if let Some(report) = valgrind_problem(&r.stderr) {
        return Err(fail(format!(
            "valgrind (release runtime, CIRKA_ALLOC=system) reported {report}"
        )));
    }
    let stdout = paths.collapse(&r.stdout);
    if r.code != out.code || stdout != out.stdout {
        return Err(fail(format!(
            "under valgrind the program ended with {} (the first run: {}) and wrote:\n{}\
             (the first run wrote:\n{})\n{}",
            r.code, out.code, stdout, out.stdout, r.stderr
        )));
    }
    Ok(None)
}

// ---------------------------------------------------------------------
// Builds
// ---------------------------------------------------------------------

/// The executables of an app, each built once (by whichever entry needs it
/// first; the others wait for it).
struct Builds {
    project: Project,
    debug: OnceLock<Result<PathBuf, String>>,
    release: OnceLock<Result<PathBuf, String>>,
}

impl Builds {
    fn new(project: &Project) -> Builds {
        Builds {
            project: project.clone(),
            debug: OnceLock::new(),
            release: OnceLock::new(),
        }
    }

    /// Builds that are one given program (the harness's own tests).
    #[cfg(unix)]
    fn fixed(project: &Project, exe: &Path) -> Builds {
        let b = Builds::new(project);
        let _ = b.debug.set(Ok(exe.to_path_buf()));
        let _ = b.release.set(Ok(exe.to_path_buf()));
        b
    }

    fn debug(&self) -> Result<PathBuf, String> {
        self.debug
            .get_or_init(|| build_app(&self.project, "debug"))
            .clone()
    }

    fn release(&self) -> Result<PathBuf, String> {
        self.release
            .get_or_init(|| build_app(&self.project, "release"))
            .clone()
    }
}

fn run_tool(cmd: Command, what: &str) -> Result<RunOutput, String> {
    run_process(cmd, None, TOOL_TIMEOUT)
        .map(|e| e.out)
        .map_err(|e| format!("cannot run {what}: {e}"))
}

/// `cirka build --runtime=<runtime>` of the package: the executable. The
/// debug runtime has the leak check; the release one is the speed of the
/// program (and what runs under valgrind).
fn build_app(project: &Project, runtime: &str) -> Result<PathBuf, String> {
    let (_, cirka) = cirka_integration::cli_bins();
    let out = work_dir(SUITE, &format!("{}#build-{runtime}", project.label));
    let exe = out.join("app");
    let _ = std::fs::remove_file(&exe);
    let mut cmd = Command::new(cirka);
    cmd.current_dir(repo_root())
        .arg("build")
        .arg(format!("--runtime={runtime}"))
        .arg(format!("--build-dir={}", out.join("obj").display()))
        .arg("-o")
        .arg(&exe)
        .arg(&project.dir);
    let r = run_tool(cmd, "cirka build")?;
    if r.code != 0 {
        return Err(format!(
            "cirka build --runtime={runtime} {} exited with {}:\n{}{}",
            project.label, r.code, r.stdout, r.stderr
        ));
    }
    if !exe.is_file() {
        return Err(format!(
            "cirka build --runtime={runtime} {} wrote no executable",
            project.label
        ));
    }
    Ok(exe)
}

/// `tests/build.opts` of an app: `link: no` builds it to LLVM IR only.
fn parse_build_opts(text: &str) -> Result<bool, String> {
    let mut link = true;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (k, v) = line
            .split_once(':')
            .ok_or_else(|| format!("`{line}` is not `key: value`"))?;
        match (k.trim(), v.trim()) {
            ("link", "no") => link = false,
            ("link", v) => return Err(format!("link: `{v}` (only `no` is known)")),
            (other, _) => return Err(format!("unknown option `{other}` (link)")),
        }
    }
    Ok(link)
}

/// Whether the app is linked: not when `tests/build.opts` says `link: no`.
fn links(project: &Project) -> Result<bool, String> {
    let path = project.dir.join("tests/build.opts");
    match read_optional(&path)? {
        None => Ok(true),
        Some(t) => parse_build_opts(&t).map_err(|e| format!("{}: {e}", path.display())),
    }
}

/// `cirka build --emit=llvm` of the package, and `opt -passes=verify` of the
/// IR: the build of an app that is not linked (`link: no`).
fn build_ir(project: &Project) -> Result<PathBuf, String> {
    let (_, cirka) = cirka_integration::cli_bins();
    let out = work_dir(SUITE, &format!("{}#build-ir", project.label));
    let ll = out.join("app.ll");
    let _ = std::fs::remove_file(&ll);
    let mut cmd = Command::new(cirka);
    cmd.current_dir(repo_root())
        .arg("build")
        .arg("--emit=llvm")
        .arg(format!("--build-dir={}", out.join("obj").display()))
        .arg("-o")
        .arg(&ll)
        .arg(&project.dir);
    let r = run_tool(cmd, "cirka build --emit=llvm")?;
    if r.code != 0 {
        return Err(format!(
            "cirka build --emit=llvm {} exited with {}:\n{}{}",
            project.label, r.code, r.stdout, r.stderr
        ));
    }
    if !ll.is_file() {
        return Err(format!(
            "cirka build --emit=llvm {} wrote no IR",
            project.label
        ));
    }
    cirka_driver::native::verify_ir(&cirka_driver::Config::from_env(), &ll)
        .map_err(|e| format!("the IR of {} does not verify: {e}", project.label))?;
    Ok(ll)
}

/// Whether some case of the project runs under valgrind.
fn needs_memcheck(project: &Project, names: &[String]) -> bool {
    names.iter().any(|n| {
        let opts = project.cases_dir().join(format!("{n}.opts"));
        match read_optional(&opts) {
            Ok(Some(t)) => parse_opts(&t).is_ok_and(|o| o.memcheck),
            // A bad .opts is the case's failure; the build stays as is.
            _ => true,
        }
    })
}

/// The entry `#build`: the debug build, and the release build when a case
/// runs under valgrind and valgrind is there; for an app with `link: no`,
/// the IR only.
fn check_build(project: &Project, builds: &Builds) -> Result<(), String> {
    if !links(project)? {
        return build_ir(project).map(|_| ());
    }
    builds.debug()?;
    let names = case_names(project)?;
    if needs_memcheck(project, &names) && tool_runs(&valgrind_bin()) {
        builds.release()?;
    }
    Ok(())
}

// ---------------------------------------------------------------------
// fmt, lint, test
// ---------------------------------------------------------------------

/// `cirka fmt --check` on `src/`, and on `lib/` when the project has one
/// (the selfhost's own library, ADR-294: sources that only the selfhost
/// reads, so that `cirka lint` does not check them; in bless mode `cirka
/// fmt`, which writes the files). The files are found from the directory,
/// and each file reads its package (the nearest `cirka.toml`, its
/// dependencies by path) itself, so a package with a path dependency needs
/// nothing else.
fn check_fmt(project: &Project, bless: bool) -> Result<(), String> {
    let src = project.src();
    if !src.is_dir() {
        return Err(format!("{} has no src/", project.label));
    }
    let mut problems = Vec::new();
    for dir in [src, project.dir.join("lib")] {
        if dir.is_dir()
            && let Err(e) = fmt_dir(project, &dir, bless)
        {
            problems.push(e);
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

/// `cirka fmt [--check]` on one directory of the project.
fn fmt_dir(project: &Project, dir: &Path, bless: bool) -> Result<(), String> {
    let (_, cirka) = cirka_integration::cli_bins();
    let mut cmd = Command::new(cirka);
    cmd.current_dir(repo_root()).arg("fmt");
    if !bless {
        cmd.arg("--check");
    }
    cmd.arg(dir);
    let r = run_tool(cmd, "cirka fmt")?;
    if r.code == 0 {
        return Ok(());
    }
    let mut msg = format!(
        "cirka fmt{} {}/{} exited with {}:\n{}{}",
        if bless { "" } else { " --check" },
        project.label,
        dir.file_name().unwrap_or_default().to_string_lossy(),
        r.code,
        r.stdout,
        r.stderr
    );
    // The difference of each file that would change (the first few).
    for file in r
        .stdout
        .lines()
        .filter_map(|l| l.strip_prefix("would reformat: "))
        .take(5)
    {
        let path = Path::new(file.trim());
        let mut cmd = Command::new(cirka);
        cmd.current_dir(repo_root())
            .args(["fmt", "--stdout"])
            .arg(path);
        if let (Ok(now), Ok(formatted)) =
            (std::fs::read_to_string(path), run_tool(cmd, "cirka fmt"))
            && formatted.code == 0
        {
            msg.push_str(&format!(
                "\n--- {file} (`-` now, `+` formatted)\n{}",
                line_diff(&now, &formatted.stdout)
            ));
        }
    }
    Err(msg)
}

/// The errors and the warnings of the summary record of `cirka lint
/// --error-format=json`.
fn lint_summary(stderr: &str) -> Option<(usize, usize)> {
    fn field(line: &str, key: &str) -> Option<usize> {
        let pat = format!("\"{key}\":");
        let rest = &line[line.find(&pat)? + pat.len()..];
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    }
    let line = stderr
        .lines()
        .find(|l| l.starts_with("{\"type\":\"summary\""))?;
    Some((field(line, "errors")?, field(line, "warnings")?))
}

/// `cirka lint` on `src/`: no error and no warning, counted from the JSON
/// summary (the exit code is 0 with warnings).
fn check_lint(project: &Project) -> Result<(), String> {
    let (_, cirka) = cirka_integration::cli_bins();
    let src = project.src();
    if !src.is_dir() {
        return Err(format!("{} has no src/", project.label));
    }
    let lint = |json: bool| {
        let mut cmd = Command::new(cirka);
        cmd.current_dir(repo_root()).arg("lint");
        if json {
            cmd.arg("--error-format=json");
        }
        cmd.arg(src.as_path());
        run_tool(cmd, "cirka lint")
    };
    let r = lint(true)?;
    let summary = lint_summary(&r.stderr);
    if r.code == 0 && summary == Some((0, 0)) {
        return Ok(());
    }
    let human = lint(false)?;
    let counts = match summary {
        Some((e, w)) => format!("{e} errors, {w} warnings"),
        None => "no summary record".to_string(),
    };
    Err(format!(
        "cirka lint {}: {counts} (exit code {}):\n{}{}",
        project.label, human.code, human.stdout, human.stderr
    ))
}

/// The counts of `cirka test`'s summary line (`test result: ok. N passed;
/// M failed; K filtered out`): passed and failed.
fn test_summary(line: &str) -> Option<(usize, usize)> {
    let rest = line.strip_prefix("test result: ")?;
    let (_, counts) = rest.split_once(". ")?;
    let mut parts = counts.split("; ");
    let passed = parts.next()?.strip_suffix(" passed")?.parse().ok()?;
    let failed = parts.next()?.strip_suffix(" failed")?.parse().ok()?;
    Some((passed, failed))
}

/// The line of a project's unit tests, from the last summary on `cirka
/// test`'s standard output: `[apps-tests] <project>: <N> passed, <M>
/// failed`, or `[apps-tests] <project>: no summary` when there is none (so
/// that a project whose tests drop to zero is noticed). Information only,
/// never part of pass or fail. `scripts/test-counts.py` counts none of
/// these lines: the tag is followed by the project's path and they never
/// end in `skipped` (a suite's summary), never hold `] memcheck: ` (the
/// memcheck lines) and never the word `skipped` (a skip line): a name with
/// it is written `skipped_`.
fn tests_line(label: &str, stdout: Option<&str>) -> String {
    let name = label.replace("skipped", "skipped_");
    match stdout.and_then(|out| out.lines().rev().find_map(test_summary)) {
        Some((passed, failed)) => {
            format!("[{SUITE}-tests] {name}: {passed} passed, {failed} failed\n")
        }
        None => format!("[{SUITE}-tests] {name}: no summary\n"),
    }
}

/// `cirka test` on the package: each `test` runs in its own process with
/// the leak check. Writes the `[apps-tests]` line of the project.
fn check_unit_tests(project: &Project) -> Result<(), String> {
    let (_, cirka) = cirka_integration::cli_bins();
    let out = work_dir(SUITE, &format!("{}#test", project.label));
    let mut cmd = Command::new(cirka);
    cmd.current_dir(repo_root())
        .arg("test")
        .arg(format!("--build-dir={}", out.join("obj").display()))
        .arg(&project.dir);
    let r = run_tool(cmd, "cirka test");
    let stdout = r.as_ref().ok().map(|o| o.stdout.as_str());
    eprint!("{}", tests_line(&project.label, stdout));
    let r = r?;
    if r.code != 0 {
        return Err(format!(
            "cirka test {} exited with {}:\n{}{}",
            project.label, r.code, r.stdout, r.stderr
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------
// The suite
// ---------------------------------------------------------------------

/// What an entry of the suite does.
#[derive(Clone, Debug)]
enum Task {
    Fmt,
    Lint,
    UnitTests,
    Build,
    CasesDir,
    Case(String),
}

fn outcome(entry: &str, r: CaseResult) -> Outcome {
    match r {
        Ok(None) => Outcome::Pass,
        Ok(Some(why)) => Outcome::Skip(why),
        Err(f) => {
            let mut files: Vec<(&str, &str)> = f
                .artifacts
                .iter()
                .map(|(n, c)| (n.as_str(), c.as_str()))
                .collect();
            files.push(("message.txt", f.msg.as_str()));
            let dir = save_failure(SUITE, entry, &files);
            Outcome::Fail(format!("{}\n(kept in {})", f.msg, dir.display()))
        }
    }
}

/// Runs the checks and the cases of `projects`.
fn run_projects(suite: &str, projects: &[Project], bless: bool) {
    let builds: Vec<Builds> = projects.iter().map(Builds::new).collect();
    let mut cases: Vec<Case> = Vec::new();
    let mut tasks: BTreeMap<String, (usize, Task)> = BTreeMap::new();
    let mut add = |i: usize, name: String, task: Task| {
        cases.push(Case {
            path: projects[i].dir.clone(),
            name: name.clone(),
            header: Header::default(),
        });
        tasks.insert(name, (i, task));
    };
    for (i, p) in projects.iter().enumerate() {
        let label = &p.label;
        add(i, format!("{label}#fmt"), Task::Fmt);
        add(i, format!("{label}#lint"), Task::Lint);
        if project_has_tests(p) {
            add(i, format!("{label}#test"), Task::UnitTests);
        }
        add(i, format!("{label}#cases"), Task::CasesDir);
        if p.is_app() {
            add(i, format!("{label}#build"), Task::Build);
            // A case list that cannot be read, and cases of an app that is
            // not linked, are the failure of `#cases`.
            let names = if links(p).unwrap_or(true) {
                case_names(p).unwrap_or_default()
            } else {
                Vec::new()
            };
            for n in names {
                add(i, format!("{label}/{n}"), Task::Case(n));
            }
        }
    }
    run_suite(suite, &cases, |c| {
        let Some((i, task)) = tasks.get(&c.name) else {
            return Outcome::Fail(format!("unknown entry {}", c.name));
        };
        let p = &projects[*i];
        let r: CaseResult = match task {
            Task::Fmt => check_fmt(p, bless).map(|()| None).map_err(CaseFail::from),
            Task::Lint => check_lint(p).map(|()| None).map_err(CaseFail::from),
            Task::UnitTests => check_unit_tests(p).map(|()| None).map_err(CaseFail::from),
            Task::Build => check_build(p, &builds[*i])
                .map(|()| None)
                .map_err(CaseFail::from),
            Task::CasesDir => check_cases_dir(p).map(|()| None).map_err(CaseFail::from),
            Task::Case(n) => check_case(p, &builds[*i], n, bless),
        };
        outcome(&c.name, r)
    });
}

/// Whether this system runs the apps; if not, says so (a line that
/// `scripts/test-counts.py` counts as a skip).
fn on_linux(what: &str) -> bool {
    if cfg!(target_os = "linux") {
        return true;
    }
    let line = format!(
        "[{SUITE}] skipped {what}: the apps use POSIX calls and are tested on Linux only (this is {})\n",
        std::env::consts::OS
    );
    eprint!("{line}");
    false
}

/// One part of the split: fmt, lint, `cirka test`, the build and the cases
/// of its projects (`CIRKA_BLESS=1` writes the expected files). With the
/// projects of `apps/` and `selfhost/` found by `all_projects`, there is no
/// "no project yet" case any more: an empty half fails `require_labels`.
fn check_half(suite: &str, half: Half, required: &[&str], what: &str) {
    cirka_testkit::init();
    if !on_linux(what) {
        return;
    }
    let projects = match half_of(all_projects(), half) {
        Ok(ps) => ps,
        Err(e) => panic!("{e}"),
    };
    let labels: Vec<&str> = projects.iter().map(|p| p.label.as_str()).collect();
    if let Err(e) = require_labels(suite, &labels, required) {
        panic!("{e}");
    }
    cirka_driver::native::ensure_runtime_built().unwrap();
    // Built once here, not by the first entry that needs it.
    let _ = cirka_integration::cli_bins();
    run_projects(suite, &projects, bless());
}

/// The projects of the GUIs (`apps/games-core/<game>/gui` and under it) of
/// the games that `GUI_SHARDS` gives to the shard 1: a shard of its own.
#[test]
fn apps_gui_1() {
    check_half(
        &gui_suite(1),
        Half::Gui(1),
        &required_gui_of(1),
        "apps_gui_1",
    );
}

/// The same for the games of the shard 2.
#[test]
fn apps_gui_2() {
    check_half(
        &gui_suite(2),
        Half::Gui(2),
        &required_gui_of(2),
        "apps_gui_2",
    );
}

/// The same for the games of the shard 3.
#[test]
fn apps_gui_3() {
    check_half(
        &gui_suite(3),
        Half::Gui(3),
        &required_gui_of(3),
        "apps_gui_3",
    );
}

/// Every other project of `apps/` and `selfhost/`.
#[test]
fn apps() {
    check_half(SUITE, Half::Rest, &REQUIRED_REST, "apps");
}

// ---------------------------------------------------------------------
// The harness's own tests
// ---------------------------------------------------------------------

/// The `[apps-tests]` line: the counts of `cirka test`'s summary, or `no
/// summary`; never a line that `scripts/test-counts.py` counts.
#[test]
fn apps_harness_tests_line() {
    let out = "running 3 tests\ntest A \"x\" ... ok\n\ntest result: FAILED. 2 passed; 1 failed; 0 filtered out\n";
    assert_eq!(
        tests_line("apps/a", Some(out)),
        "[apps-tests] apps/a: 2 passed, 1 failed\n"
    );
    let none = "running 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 filtered out\n";
    assert_eq!(
        tests_line("apps/a", Some(none)),
        "[apps-tests] apps/a: 0 passed, 0 failed\n"
    );
    assert_eq!(
        tests_line("apps/a", Some("error: the build failed\n")),
        "[apps-tests] apps/a: no summary\n"
    );
    assert_eq!(
        tests_line("apps/a", None),
        "[apps-tests] apps/a: no summary\n"
    );
    // Neither a summary, a memcheck line nor a skip line of
    // scripts/test-counts.py, whatever the names.
    let summary = "\ntest result: ok. 3 passed; 0 failed; 0 skipped\n";
    for label in ["apps/a", "3", "apps/skipped", "selfhost/x-skipped-y"] {
        for out in [Some(out), Some(summary), None] {
            let line = tests_line(label, out);
            let line = line.trim_end();
            assert!(line.starts_with("[apps-tests] "), "{line}");
            assert!(!line.ends_with(" skipped"), "{line}");
            assert!(!line.contains("] memcheck: "), "{line}");
            let mut words = line.split(|c: char| !(c.is_alphanumeric() || c == '_'));
            assert!(!words.any(|w| w == "skipped"), "{line}");
        }
    }
}

/// The pure parts: the file formats, the placeholders, the leak rule, the
/// lint summary, the discovery of projects.
#[test]
fn apps_harness_units() {
    assert_eq!(
        time_line("apps/a", "longdrag", "debug", Duration::from_millis(12_340)),
        "[apps-time] apps/a/longdrag debug: 12.3 s\n"
    );
    // Neither a summary, a memcheck line nor a skip line of
    // scripts/test-counts.py, whatever the names.
    for (label, case) in [
        ("apps/a", "longdrag"),
        ("3", "passed, 0 failed, 0 skipped"),
        ("apps/skipped", "x-skipped-y"),
    ] {
        for run in ["debug", "valgrind"] {
            let line = time_line(label, case, run, Duration::from_millis(5));
            let line = line.trim_end();
            assert!(
                line.starts_with("[apps-time] ") && line.ends_with(" s"),
                "{line}"
            );
            assert!(!line.contains("] memcheck: "), "{line}");
            let mut words = line.split(|c: char| !(c.is_alphanumeric() || c == '_'));
            assert!(!words.any(|w| w == "skipped"), "{line}");
        }
    }

    // The split of the projects: the one rule, and the check that a half
    // found what it must (FEAT-0339).
    for gui in [
        "apps/games-core/solitaire/gui",
        "apps/games-core/solitaire/gui/headless",
        "apps/games-core/solitaire/gui/sdl",
        "apps/games-core/chess/gui",
        "apps/games-core/chess/gui/headless",
        "apps/games-core/chess/gui/sdl",
        "apps/games-core/dungeon/gui",
        "apps/games-core/bullet-hell/gui",
        "apps/games-core/bullet-hell/gui/headless",
        "apps/games-core/bullet-hell/gui/sdl",
        "apps/games-core/platformer/gui",
        "apps/games-core/platformer/gui/headless",
        "apps/games-core/platformer/gui/sdl",
        "apps/games-core/mahjong/gui",
        "apps/games-core/mahjong/gui/headless",
        "apps/games-core/mahjong/gui/sdl",
    ] {
        assert!(is_game_gui(gui), "{gui}");
    }
    for rest in [
        "apps/calc",
        "apps/editor",
        "apps/shell",
        "apps/games-core",
        "apps/games-core/chess",
        "apps/games-core/chess/cui",
        "apps/games-core/chess/guix",
        "apps/games-core/gui",
        "apps/games-core//gui",
        "apps/other/chess/gui",
        "selfhost",
        "selfhost/x",
        "selfhost/games-core/chess/gui",
        "",
    ] {
        assert!(!is_game_gui(rest), "{rest}");
    }
    let sample: Vec<Project> = [
        "apps/calc",
        "apps/games-core/chess",
        "apps/games-core/chess/cui",
        "apps/games-core/chess/gui",
        "apps/games-core/chess/gui/sdl",
        "apps/games-core/solitaire/gui",
        "apps/games-core/bullet-hell/gui",
        "apps/games-core/bullet-hell/gui/sdl",
        "selfhost",
    ]
    .iter()
    .map(|l| Project {
        dir: PathBuf::from(*l),
        label: l.to_string(),
    })
    .collect();
    let labels = |ps: &[Project]| -> Vec<String> { ps.iter().map(|p| p.label.clone()).collect() };
    let gui1 = half_of(sample.clone(), Half::Gui(1)).unwrap();
    let gui2 = half_of(sample.clone(), Half::Gui(2)).unwrap();
    let gui3 = half_of(sample.clone(), Half::Gui(3)).unwrap();
    let rest = half_of(sample.clone(), Half::Rest).unwrap();
    assert_eq!(
        labels(&gui1),
        ["apps/games-core/chess/gui", "apps/games-core/chess/gui/sdl"]
    );
    assert_eq!(labels(&gui2), ["apps/games-core/solitaire/gui"]);
    assert_eq!(
        labels(&gui3),
        [
            "apps/games-core/bullet-hell/gui",
            "apps/games-core/bullet-hell/gui/sdl"
        ]
    );
    // Every project is in exactly one part.
    assert_eq!(
        gui1.len() + gui2.len() + gui3.len() + rest.len(),
        sample.len()
    );
    assert!(rest.iter().all(|p| {
        !gui1
            .iter()
            .chain(&gui2)
            .chain(&gui3)
            .any(|g| g.label == p.label)
    }));
    // A part that found nothing, or the other parts' projects, fails.
    let gui1_labels: Vec<&str> = gui1.iter().map(|p| p.label.as_str()).collect();
    let rest_labels: Vec<&str> = rest.iter().map(|p| p.label.as_str()).collect();
    let req1 = required_gui_of(1);
    assert!(require_labels("apps-gui-1", &[], &req1).is_err());
    assert!(require_labels("apps", &[], &REQUIRED_REST).is_err());
    assert!(require_labels("apps-gui-1", &rest_labels, &req1).is_err());
    assert!(require_labels("apps", &gui1_labels, &REQUIRED_REST).is_err());
    // The sample has the chess's `gui` and `gui/sdl` only: the rest of the
    // chess's GUI projects is missing.
    let err = require_labels("apps-gui-1", &gui1_labels, &req1).unwrap_err();
    assert!(
        err.starts_with("[apps-gui-1] found 2 projects, but not "),
        "{err}"
    );
    assert!(err.contains("apps/games-core/chess/gui/headless"), "{err}");
    assert!(!err.contains("apps/games-core/chess/gui/sdl"), "{err}");
    assert!(require_labels("apps", &rest_labels, &REQUIRED_REST).is_ok());

    // The table of the games: every required GUI project is of a game of the
    // table, every game of the table has a required project, and each shard
    // has a game and no more than `GUI_SHARD_COUNT` shards exist.
    for l in REQUIRED_GUI {
        let game = game_of(l).unwrap_or_else(|| panic!("{l} is not a game's GUI"));
        assert!(
            gui_shard_of(game).is_some(),
            "{l}: {game} is not in GUI_SHARDS"
        );
    }
    for (game, shard) in GUI_SHARDS {
        assert!(
            REQUIRED_GUI.iter().any(|l| game_of(l) == Some(game)),
            "{game} has no entry of REQUIRED_GUI"
        );
        assert!((1..=GUI_SHARD_COUNT).contains(&shard), "{game}: {shard}");
        assert_eq!(
            GUI_SHARDS.iter().filter(|(g, _)| *g == game).count(),
            1,
            "{game} is twice in GUI_SHARDS"
        );
    }
    for n in 1..=GUI_SHARD_COUNT {
        assert!(
            GUI_SHARDS.iter().any(|(_, s)| *s == n),
            "no game in shard {n}"
        );
        assert!(!required_gui_of(n).is_empty(), "shard {n} requires nothing");
    }
    // Each required project goes to exactly one shard.
    let required: usize = (1..=GUI_SHARD_COUNT)
        .map(|n| required_gui_of(n).len())
        .sum();
    assert_eq!(required, REQUIRED_GUI.len());
    // The assignment of a few labels (a game's `gui`, `gui/headless`,
    // `gui/sdl`).
    for (label, shard) in [
        ("apps/games-core/chess/gui", 1),
        ("apps/games-core/chess/gui/headless", 1),
        ("apps/games-core/chess/gui/sdl", 1),
        ("apps/games-core/shooter/gui", 2),
        ("apps/games-core/shooter/gui/headless", 2),
        ("apps/games-core/solitaire/gui/sdl", 2),
        ("apps/games-core/dungeon/gui", 1),
        ("apps/games-core/dungeon/gui/sdl", 1),
        ("apps/games-core/bullet-hell/gui", 3),
        ("apps/games-core/bullet-hell/gui/headless", 3),
        ("apps/games-core/bullet-hell/gui/sdl", 3),
        ("apps/games-core/platformer/gui", 3),
        ("apps/games-core/platformer/gui/headless", 3),
        ("apps/games-core/platformer/gui/sdl", 3),
        ("apps/games-core/mahjong/gui", 2),
        ("apps/games-core/mahjong/gui/headless", 2),
        ("apps/games-core/mahjong/gui/sdl", 2),
    ] {
        let game = game_of(label).unwrap();
        assert_eq!(gui_shard_of(game), Some(shard), "{label}");
        assert!(required_gui_of(shard).contains(&label), "{label}");
        for other in (1..=GUI_SHARD_COUNT).filter(|n| *n != shard) {
            assert!(!required_gui_of(other).contains(&label), "{label}");
        }
    }
    assert_eq!(game_of("apps/games-core/chess/gui/sdl"), Some("chess"));
    assert_eq!(game_of("apps/games-core/chess/cui"), None);
    assert_eq!(gui_shard_of("nogame"), None);
    // A GUI project of a game that is not in the table is an error for every
    // GUI shard (naming the project and the table), and not for `apps`.
    let unknown = vec![Project {
        dir: PathBuf::from("apps/games-core/nogame/gui"),
        label: "apps/games-core/nogame/gui".to_string(),
    }];
    for n in 1..=GUI_SHARD_COUNT {
        let err = half_of(unknown.clone(), Half::Gui(n)).unwrap_err();
        assert!(err.starts_with(&format!("[apps-gui-{n}] ")), "{err}");
        assert!(err.contains("apps/games-core/nogame/gui"), "{err}");
        assert!(err.contains("GUI_SHARDS"), "{err}");
    }
    assert!(half_of(unknown, Half::Rest).unwrap().is_empty());
    // The real repository: every part finds what it must, together they are
    // all the projects, and none holds a project of another.
    let all = all_projects();
    let n = all.len();
    let g1 = half_of(all.clone(), Half::Gui(1)).unwrap();
    let g2 = half_of(all.clone(), Half::Gui(2)).unwrap();
    let g3 = half_of(all.clone(), Half::Gui(3)).unwrap();
    let r = half_of(all, Half::Rest).unwrap();
    assert_eq!(g1.len() + g2.len() + g3.len() + r.len(), n);
    let g1: Vec<&str> = g1.iter().map(|p| p.label.as_str()).collect();
    let g2: Vec<&str> = g2.iter().map(|p| p.label.as_str()).collect();
    let g3: Vec<&str> = g3.iter().map(|p| p.label.as_str()).collect();
    let r: Vec<&str> = r.iter().map(|p| p.label.as_str()).collect();
    require_labels("apps-gui-1", &g1, &required_gui_of(1)).unwrap();
    require_labels("apps-gui-2", &g2, &required_gui_of(2)).unwrap();
    require_labels("apps-gui-3", &g3, &required_gui_of(3)).unwrap();
    require_labels("apps", &r, &REQUIRED_REST).unwrap();
    assert!(g1.iter().chain(&g2).chain(&g3).all(|l| is_game_gui(l)));
    assert!(g1.iter().all(|l| !g2.contains(l) && !g3.contains(l)));
    assert!(g2.iter().all(|l| !g3.contains(l)));
    assert!(r.iter().all(|l| !is_game_gui(l)));

    assert_eq!(parse_args_file(""), Vec::<String>::new());
    assert_eq!(parse_args_file("\n"), [""]);
    assert_eq!(parse_args_file("a\nb c\n"), ["a", "b c"]);
    assert_eq!(parse_args_file("a\n\nb"), ["a", "", "b"]);

    assert_eq!(
        parse_environ("A=1\n\nB=x=y\nC=\n").unwrap(),
        [
            ("A".to_string(), "1".to_string()),
            ("B".to_string(), "x=y".to_string()),
            ("C".to_string(), String::new())
        ]
    );
    assert!(parse_environ("novalue\n").is_err());
    assert!(parse_environ("=v\n").is_err());

    assert_eq!(parse_opts("").unwrap(), Options::default());
    let o = parse_opts("# a comment\ntimeout: 5\nmemcheck: skip\n").unwrap();
    assert_eq!((o.timeout, o.memcheck), (5, false));
    let o = parse_opts("requires: vulkan\n").unwrap();
    assert_eq!(o.requires, ["vulkan"]);
    assert!(vulkan_env(&Options::default()).is_empty());
    assert_eq!(missing_requirement(&Options::default()), None);
    assert_eq!(
        validation_failure(&Options::default(), "debug run", "VUID-x\n", ""),
        None,
        "only a vulkan case is checked for the layer's lines"
    );
    let v = validation_failure(&o, "debug run", "ok\n", "Validation Error: [ VUID-x ]\n");
    assert!(v.is_some_and(|m| m.contains("VUID-x") && m.contains("never blessed")));
    assert_eq!(validation_failure(&o, "debug run", "ok\n", ""), None);
    assert_eq!(parse_build_opts(""), Ok(true));
    assert_eq!(parse_build_opts("# the IR only\nlink: no\n"), Ok(false));
    for bad in ["link: yes", "strip: no", "link"] {
        assert!(parse_build_opts(bad).is_err(), "{bad}");
    }
    for bad in [
        "requires: opengl",
        "requires:",
        "requires: vulkan sdl",
        "timeout: 0",
        "timeout: x",
        "memcheck: no",
        "speed: 1",
        "nocolon",
    ] {
        assert!(parse_opts(bad).is_err(), "{bad}");
    }

    let paths = Paths {
        project: "/r/apps/x".into(),
        repo: "/r".into(),
        work: "/r/_build/w".into(),
        runtime_dir: "/r/target/rt".into(),
        clang: Some("/usr/bin/clang".into()),
        clang_err: String::new(),
    };
    assert_eq!(
        paths.expand("${WORK}/a:${PROJECT}/b:${REPO}/c"),
        "/r/_build/w/a:/r/apps/x/b:/r/c"
    );
    assert_eq!(
        paths.collapse("/r/_build/w/a /r/apps/x/b /r/c"),
        "${WORK}/a ${PROJECT}/b ${REPO}/c"
    );
    assert_eq!(
        paths.expand("${RUNTIME_DIR}/debug:${CLANG}"),
        "/r/target/rt/debug:/usr/bin/clang"
    );
    assert_eq!(
        paths.collapse("/r/target/rt/debug /usr/bin/clang -c"),
        "${RUNTIME_DIR}/debug ${CLANG} -c"
    );
    // Only whole paths: not a longer name, not the end of one, and the
    // end of a sentence is the end of a path.
    assert_eq!(
        paths.collapse("/rx /y/r /r. /r/a /r.txt (/r) a=/r,"),
        "/rx /y/r ${REPO}. ${REPO}/a /r.txt (${REPO}) a=${REPO},"
    );
    assert_eq!(
        paths.collapse("/r/_build/w2 /r/_build/w"),
        "${REPO}/_build/w2 ${WORK}"
    );
    // A `clang` that is no path is not put back.
    let bare = Paths {
        clang: Some("clang".into()),
        ..paths.clone()
    };
    assert_eq!(bare.collapse("clang /r"), "clang ${REPO}");

    assert_eq!(
        leak_report("hello\ncirka: 3 objects leaked\n"),
        Some("cirka: 3 objects leaked")
    );
    assert_eq!(
        leak_report("cirka: leaked object #4 kind=1 tag=1 size=16\n"),
        None
    );
    assert_eq!(
        leak_report("hello\ncirka: caf_held mismatch: walk 3, live objects 5\n"),
        Some("cirka: caf_held mismatch: walk 3, live objects 5")
    );
    assert_eq!(leak_report(""), None);
    assert_eq!(
        leak_report("cirka: leak check skipped: 2 threads still running\n"),
        Some("cirka: leak check skipped: 2 threads still running")
    );

    // valgrind: the errors of the summary count; a warning, with its
    // continuation lines, does not.
    let clean = "==1== Memcheck, a memory error detector\n\
                 ==1== Warning: set address range perms: large range\n\
                 ==1==    This could cause spurious value errors\n\
                 valgrind: WARNING: unhandled amd64-linux syscall: 1000\n\
                 ==1== to suppress, use: --max-stackframe=1 or greater\n\
                 ==1== ERROR SUMMARY: 0 errors from 0 contexts (suppressed: 0 from 0)\n";
    assert_eq!(valgrind_problem(clean), None);
    let bad = "==1== Invalid read of size 8\n==1== ERROR SUMMARY: 3 errors from 2 contexts\n";
    assert!(valgrind_problem(bad).unwrap().starts_with("3 errors:"));
    assert_eq!(valgrind_error_count(bad), Some(3));
    assert_eq!(valgrind_error_count("a == b\n"), None);
    assert!(valgrind_problem("").unwrap().contains("no ERROR SUMMARY"));

    // The runtime's fatal messages are whole lines.
    for l in [
        "stack overflow",
        "segmentation fault",
        "out of memory",
        "internal error: an exception could not be unwound",
        "cirka debug runtime: double free or corrupted object",
        "cirka_callback_free: C callback freed twice",
    ] {
        assert_eq!(runtime_fatal(&format!("x\n{l}\ny\n")), Some(l), "{l}");
    }
    assert_eq!(
        runtime_fatal("a stack overflow in the test\nout of memory?\n"),
        None
    );
    assert_eq!(runtime_fatal("cirka: error: bad input\n"), None);
    // A signal is a crash, an exit code of 128 and above is a code.
    let ended = |signal: Option<i32>, code: i32, stderr: &str| Ended {
        out: RunOutput {
            stdout: String::new(),
            stderr: stderr.to_string(),
            code,
        },
        signal,
    };
    assert!(
        crash_of(&ended(Some(11), 139, ""))
            .unwrap()
            .contains("signal 11")
    );
    assert_eq!(crash_of(&ended(None, 255, "usage: x\n")), None);
    assert_eq!(crash_of(&ended(None, 139, "")), None);
    assert!(
        crash_of(&ended(None, 2, "stack overflow\n"))
            .unwrap()
            .contains("fatal error")
    );

    // `${CLANG}`: the command is found by path, in absolute form.
    let sh = resolve_command(
        "sh",
        std::ffi::OsStr::new("relative:/nonexistent:/usr/bin:/bin"),
    )
    .unwrap();
    assert!(sh.is_absolute() && sh.ends_with("sh"), "{sh:?}");
    assert_eq!(
        resolve_command("no-such-command-xyz", std::ffi::OsStr::new("/usr/bin:/bin")),
        None
    );
    assert_eq!(resolve_command("sh", std::ffi::OsStr::new("")), None);
    let none = Paths {
        clang: None,
        clang_err: "no clang".into(),
        ..paths.clone()
    };
    assert_eq!(none.need_clang("${CLANG}").unwrap_err(), "no clang");
    assert_eq!(none.need_clang("${WORK}"), Ok(()));
    assert_eq!(paths.need_clang("${CLANG}"), Ok(()));
    let o = parse_opts("signal: ok\n").unwrap();
    assert!(o.signal_ok && o.memcheck);
    assert!(parse_opts("signal: yes").is_err());

    let ok = "{\"type\":\"diagnostic\",\"message\":\"x\"}\n{\"type\":\"summary\",\"errors\":0,\"warnings\":12}\n";
    assert_eq!(lint_summary(ok), Some((0, 12)));
    assert_eq!(lint_summary("{\"type\":\"diagnostic\"}\n"), None);

    assert!(source_has_tests(
        "fn f() -> Int { 1 }\n\ntest \"a\" { assert True \"x\" }\n"
    ));
    assert!(source_has_tests("tests {\n  test \"a\" { pure () }\n}\n"));
    assert!(!source_has_tests(
        "-- test \"in a comment\"\nfn test() -> Int { 1 }\n"
    ));

    // Discovery: nested projects, but not `_build`, hidden directories or
    // the `tests` of a project.
    let base = reset_dir(&work_dir("apps-selftest", "discovery")).unwrap();
    for f in [
        "a/cirka.toml",
        "a/tests/input/cirka.toml",
        "b/_build/cirka.toml",
        "c/d/cirka.toml",
        "c/.hidden/cirka.toml",
        "e/src/x.cirka",
    ] {
        let p = base.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, "").unwrap();
    }
    let labels: Vec<String> = find_projects(&base, &base)
        .into_iter()
        .map(|p| p.label)
        .collect();
    assert_eq!(labels, ["a", "c/d"]);
}

fn fixture(name: &str) -> Project {
    Project {
        dir: repo_root().join("tests/apps-harness").join(name),
        label: format!("tests/apps-harness/{name}"),
    }
}

/// A copy of a fixture in a work directory (a bless run writes files).
fn copy_fixture(name: &str) -> Project {
    let dir = reset_dir(&work_dir("apps-selftest", &format!("{name}-copy"))).unwrap();
    copy_dir(&fixture(name).dir, &dir, &|n| n.to_string()).unwrap();
    Project {
        dir,
        label: format!("selftest/{name}"),
    }
}

/// What `check_case` says of a case, as text (the failure or the skip).
fn verdict(r: &CaseResult) -> String {
    match r {
        Ok(None) => "pass".to_string(),
        Ok(Some(why)) => format!("pass ({why})"),
        Err(f) => f.msg.clone(),
    }
}

/// The fixtures: `ok` passes every check, and each of the others fails in
/// the one way it is made for. Failures are verdicts here; they do not fail
/// the suite.
#[test]
fn apps_harness_selftest() {
    cirka_testkit::init();
    if !on_linux("apps_harness_selftest") {
        return;
    }
    cirka_driver::native::ensure_runtime_built().unwrap();
    let _ = cirka_integration::cli_bins();
    let mut problems: Vec<String> = Vec::new();

    // A bless run formats the sources of the fixtures that are meant to be
    // formatted (not `bad_format`); the checks below then read them.
    if bless() {
        for n in ["ok", "bad_lint", "bad_stdout", "leak", "link_only"] {
            if let Err(e) = check_fmt(&fixture(n), true) {
                problems.push(format!("{n}: cannot format: {e}"));
            }
        }
    }

    // ok: every check passes, every case passes.
    let ok = fixture("ok");
    assert!(ok.is_app());
    let names = case_names(&ok).unwrap();
    assert_eq!(
        names,
        [
            "copy", "echo", "env", "fail", "hello", "home", "noargs", "pwd", "stdin"
        ],
        "the cases of tests/apps-harness/ok"
    );
    for (what, r) in [
        ("fmt", check_fmt(&ok, false)),
        ("lint", check_lint(&ok)),
        ("cases dir", check_cases_dir(&ok)),
        ("cirka test", check_unit_tests(&ok)),
    ] {
        if let Err(e) = r {
            problems.push(format!("ok: {what} should pass: {e}"));
        }
    }
    assert!(project_has_tests(&ok), "ok has a test");
    let builds = Builds::new(&ok);
    // A bless run writes the expected files of `ok` from the run.
    if bless() {
        for n in &names {
            if let Err(f) = check_case(&ok, &builds, n, true) {
                problems.push(format!("ok/{n}: cannot bless: {}", f.msg));
            }
        }
    }
    if let Err(e) = check_build(&ok, &builds) {
        problems.push(format!("ok: the build should pass: {e}"));
    }
    for n in &names {
        let r = check_case(&ok, &builds, n, false);
        let v = verdict(&r);
        if r.is_err() {
            problems.push(format!("ok/{n} should pass: {v}"));
        } else if v != "pass" {
            eprintln!("[{SUITE}] ok/{n}: {v}");
        }
    }

    // A formatting violation: only fmt fails, and it shows the file.
    let bad = fixture("bad_format");
    match check_fmt(&bad, false) {
        Err(e) if e.contains("would reformat") && e.contains("Main.cirka") && e.contains("+") => {}
        other => problems.push(format!(
            "bad_format: fmt should fail with a diff: {other:?}"
        )),
    }
    if let Err(e) = check_lint(&bad) {
        problems.push(format!("bad_format: lint should pass: {e}"));
    }

    // A lint warning: only lint fails, and it names the rule.
    let bad = fixture("bad_lint");
    match check_lint(&bad) {
        Err(e) if e.contains("W1402") && !e.contains("0 errors, 0 warnings") => {}
        other => problems.push(format!("bad_lint: lint should fail with W1402: {other:?}")),
    }
    if let Err(e) = check_fmt(&bad, false) {
        problems.push(format!("bad_lint: fmt should pass: {e}"));
    }

    // A wrong stdout and a wrong exit code: both are in the failure, with
    // a diff; a bless run writes both files, and then the case passes.
    let bad = fixture("bad_stdout");
    let builds = Builds::new(&bad);
    let v = verdict(&check_case(&bad, &builds, "differs", false));
    if !(v.contains("-expected") && v.contains("+actual") && v.contains("exit code 4 (expected 0)"))
    {
        problems.push(format!(
            "bad_stdout: stdout and exit code should differ: {v}"
        ));
    }
    let copy = copy_fixture("bad_stdout");
    let builds = Builds::new(&copy);
    let v = verdict(&check_case(&copy, &builds, "differs", true));
    if v != "pass" {
        problems.push(format!("bad_stdout: a bless run should pass: {v}"));
    }
    let stdout =
        std::fs::read_to_string(copy.cases_dir().join("differs.stdout")).unwrap_or_default();
    let code =
        std::fs::read_to_string(copy.cases_dir().join("differs.exitcode")).unwrap_or_default();
    if stdout != "actual\n" || code != "4\n" {
        problems.push(format!("bad_stdout: blessed {stdout:?} and {code:?}"));
    }
    let v = verdict(&check_case(&copy, &builds, "differs", false));
    if v != "pass" {
        problems.push(format!("bad_stdout: the blessed case should pass: {v}"));
    }

    // A leak: the case fails, in bless mode too (nothing is written).
    let bad = fixture("leak");
    let builds = Builds::new(&bad);
    let v = verdict(&check_case(&bad, &builds, "leaks", false));
    if !v.contains("objects leaked") {
        problems.push(format!(
            "leak: the case should fail with a leak report: {v}"
        ));
    }
    let copy = copy_fixture("leak");
    let builds = Builds::new(&copy);
    let v = verdict(&check_case(&copy, &builds, "leaks", true));
    if !v.contains("objects leaked") {
        problems.push(format!("leak: a bless run should fail too: {v}"));
    }
    if copy.cases_dir().join("leaks.stderr").exists() {
        problems.push("leak: a bless run wrote a .stderr".to_string());
    }

    // An app with `link: no`: `#build` makes the IR and verifies it (a link
    // would fail: it calls a C function that no library has), and a case
    // added to it is the failure of `#cases`.
    let lo = fixture("link_only");
    assert!(lo.is_app());
    assert_eq!(links(&lo), Ok(false));
    for (what, r) in [
        ("fmt", check_fmt(&lo, false)),
        ("lint", check_lint(&lo)),
        ("cases dir", check_cases_dir(&lo)),
        ("build", check_build(&lo, &Builds::new(&lo))),
    ] {
        if let Err(e) = r {
            problems.push(format!("link_only: {what} should pass: {e}"));
        }
    }
    let copy = copy_fixture("link_only");
    std::fs::create_dir_all(copy.cases_dir()).unwrap();
    std::fs::write(copy.cases_dir().join("run.args"), "").unwrap();
    match check_cases_dir(&copy) {
        Err(e) if e.contains("`link: no`") => {}
        other => problems.push(format!("link_only: a case should fail #cases: {other:?}")),
    }

    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The case machinery on a shell script in place of an app: arguments,
/// standard input, the environment, `.setup/`, `.files/`, the placeholders,
/// the exit code, the leak rule, bless, the timeout, `requires:` and the
/// validation layer's lines.
#[cfg(unix)]
#[test]
fn apps_harness_machinery() {
    use std::os::unix::fs::PermissionsExt;
    cirka_testkit::init();
    if !on_linux("apps_harness_machinery") {
        return;
    }
    cirka_driver::native::ensure_runtime_built().unwrap();
    let root = reset_dir(&work_dir("apps-selftest", "machinery")).unwrap();
    let dir = root.join("proj");
    // An app has `src/Main.cirka` (only an app has cases); the scripts run
    // in its place and nothing reads it.
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/Main.cirka"), "").unwrap();
    let write = |rel: &str, text: &str| {
        let p = dir.join("tests/cases").join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    let script = |name: &str, body: &str| -> PathBuf {
        let p = root.join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    };
    let project = Project {
        dir: dir.clone(),
        label: "selftest/machinery".to_string(),
    };
    let app = script(
        "app.sh",
        "cat\nprintf '%s\\n' \"$@\"\nprintf '%s\\n' \"$FOO\" >&2\ncat seed.txt\npwd > out.txt\n\
         printf '%s\\n' \"$HOME\" \"$TERM\" \"$LANG\" \"$CIRKA_LEAK_CHECK\" \"${USER:-unset}\"\nexit 3\n",
    );
    write(
        "echo.args",
        "one\n${WORK}/two\n${RUNTIME_DIR}/libcirka_rt.a\n${CLANG}\n",
    );
    write("echo.stdin", "in\n");
    write("echo.environ", "FOO=${PROJECT}/foo\n");
    write("echo.setup/seed.txt", "seed\n");
    write("echo.files/out.txt", "${WORK}\n");
    write("echo.exitcode", "3\n");
    write("echo.opts", "memcheck: skip\n");
    let stdout = "in\none\n${WORK}/two\n${RUNTIME_DIR}/libcirka_rt.a\n${CLANG}\nseed\n${WORK}\ndumb\nC.UTF-8\n1\nunset\n";
    write("echo.stdout", stdout);
    write("echo.stderr", "${PROJECT}/foo\n");
    let builds = Builds::fixed(&project, &app);
    let run = |bless: bool| verdict(&check_case(&project, &builds, "echo", bless));
    assert_eq!(run(false), "pass");
    assert_eq!(check_cases_dir(&project), Ok(()));

    // A wrong stdout, stderr, exit code and file: all are reported.
    write("echo.stdout", "wrong\n");
    write("echo.stderr", "wrong\n");
    write("echo.exitcode", "0\n");
    write("echo.files/out.txt", "wrong\n");
    let v = run(false);
    for want in [
        "stdout:",
        "stderr:",
        "exit code 3 (expected 0)",
        "out.txt:",
        "+${WORK}",
    ] {
        assert!(v.contains(want), "{want} in {v}");
    }
    // Bless writes them from the run, and then the case passes.
    assert_eq!(run(true), "pass");
    assert_eq!(
        std::fs::read_to_string(dir.join("tests/cases/echo.stdout")).unwrap(),
        stdout
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("tests/cases/echo.exitcode")).unwrap(),
        "3\n"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("tests/cases/echo.files/out.txt")).unwrap(),
        "${WORK}\n"
    );
    assert_eq!(run(false), "pass");

    // A file that the program does not write.
    write("echo.files/missing.txt", "x\n");
    assert!(run(false).contains("missing.txt: the program did not write it"));
    std::fs::remove_file(dir.join("tests/cases/echo.files/missing.txt")).unwrap();

    // A file that no case owns.
    write("lonely.stdout", "x\n");
    let e = check_cases_dir(&project).unwrap_err();
    assert!(e.contains("lonely.stdout: there is no lonely.args"), "{e}");
    std::fs::remove_file(dir.join("tests/cases/lonely.stdout")).unwrap();

    // Entries of the wrong kind: `.files` a file, `.stdout` a directory.
    write("echo.files.tmp", "x\n");
    std::fs::remove_dir_all(dir.join("tests/cases/echo.files")).unwrap();
    std::fs::rename(
        dir.join("tests/cases/echo.files.tmp"),
        dir.join("tests/cases/echo.files"),
    )
    .unwrap();
    let e = check_cases_dir(&project).unwrap_err();
    assert!(e.contains("echo.files: must be a directory"), "{e}");
    std::fs::remove_file(dir.join("tests/cases/echo.files")).unwrap();
    std::fs::create_dir_all(dir.join("tests/cases/echo.files")).unwrap();
    std::fs::remove_file(dir.join("tests/cases/echo.stdout")).unwrap();
    std::fs::create_dir_all(dir.join("tests/cases/echo.stdout")).unwrap();
    let e = check_cases_dir(&project).unwrap_err();
    assert!(e.contains("echo.stdout: must be a file"), "{e}");
    std::fs::remove_dir(dir.join("tests/cases/echo.stdout")).unwrap();
    std::fs::remove_dir_all(dir.join("tests/cases/echo.files")).unwrap();

    // The leak rule, whatever `.stderr` says, in bless mode too.
    let leaky = script("leaky.sh", "echo ok\necho 'cirka: 3 objects leaked' >&2\n");
    write("leak.args", "");
    write("leak.opts", "memcheck: skip\n");
    write("leak.stdout", "ok\n");
    write("leak.stderr", "cirka: 3 objects leaked\n");
    let builds = Builds::fixed(&project, &leaky);
    for bless in [false, true] {
        let v = verdict(&check_case(&project, &builds, "leak", bless));
        assert!(
            v.contains("objects leaked") && v.contains("never blessed"),
            "{v}"
        );
    }
    assert_eq!(
        std::fs::read_to_string(dir.join("tests/cases/leak.stderr")).unwrap(),
        "cirka: 3 objects leaked\n",
        "a leak is not blessed"
    );

    // No leak check is no leak result: it fails like a leak.
    let skipped = script(
        "skipped.sh",
        "echo ok\necho 'cirka: leak check skipped: 2 threads still running' >&2\n",
    );
    write("skip.args", "");
    write("skip.opts", "memcheck: skip\n");
    write("skip.stdout", "ok\n");
    let builds = Builds::fixed(&project, &skipped);
    for bless in [false, true] {
        let v = verdict(&check_case(&project, &builds, "skip", bless));
        assert!(v.contains("leak check skipped"), "{v}");
    }
    assert!(!dir.join("tests/cases/skip.stderr").exists());

    // A crash (a signal: exit code 128 + N) fails, and is never blessed,
    // unless the case says `signal: ok`.
    let crash = script("crash.sh", "echo before\nkill -SEGV $$\n");
    write("crash.args", "");
    write("crash.opts", "memcheck: skip\n");
    write("crash.stdout", "before\n");
    let builds = Builds::fixed(&project, &crash);
    for bless in [false, true] {
        let v = verdict(&check_case(&project, &builds, "crash", bless));
        assert!(
            v.contains("killed by signal 11") && v.contains("never blessed"),
            "{v}"
        );
    }
    assert!(!dir.join("tests/cases/crash.exitcode").exists());
    write("crash.opts", "memcheck: skip\nsignal: ok\n");
    assert!(verdict(&check_case(&project, &builds, "crash", false)).contains("exit code 139"));
    assert_eq!(
        verdict(&check_case(&project, &builds, "crash", true)),
        "pass"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("tests/cases/crash.exitcode")).unwrap(),
        "139\n"
    );
    assert_eq!(
        verdict(&check_case(&project, &builds, "crash", false)),
        "pass"
    );

    // The runtime's fatal message is a crash too, though its exit status
    // (2) is no signal's: never blessed, unless the case allows it.
    let fatal = script(
        "fatal.sh",
        "echo before\necho 'stack overflow' >&2\nexit 2\n",
    );
    write("fatal.args", "");
    write("fatal.opts", "memcheck: skip\n");
    write("fatal.stdout", "before\n");
    let builds = Builds::fixed(&project, &fatal);
    for bless in [false, true] {
        let v = verdict(&check_case(&project, &builds, "fatal", bless));
        assert!(v.contains("fatal error: `stack overflow`"), "{v}");
    }
    assert!(!dir.join("tests/cases/fatal.exitcode").exists());
    assert!(!dir.join("tests/cases/fatal.stderr").exists());
    write("fatal.opts", "memcheck: skip\nsignal: ok\n");
    assert_eq!(
        verdict(&check_case(&project, &builds, "fatal", true)),
        "pass"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("tests/cases/fatal.exitcode")).unwrap(),
        "2\n"
    );

    // An exit code of 128 and above that the program returns on purpose
    // (255 for usage) is only a code: no `signal: ok` is needed.
    let usage = script("usage.sh", "echo usage >&2\nexit 255\n");
    write("usage.args", "");
    write("usage.opts", "memcheck: skip\n");
    write("usage.stderr", "usage\n");
    write("usage.exitcode", "255\n");
    let builds = Builds::fixed(&project, &usage);
    assert_eq!(
        verdict(&check_case(&project, &builds, "usage", false)),
        "pass"
    );

    // A `vulkan` case: skipped with the reason where there is no Vulkan
    // device; else a line of the validation layer fails it, in bless mode
    // too, though `.stdout` holds the line.
    let line = "Validation Error: [ VUID-vkCmdDraw-None-02699 ] a test line";
    let layer = script("layer.sh", &format!("echo '{line}'\n"));
    write("layer.args", "");
    write("layer.opts", "requires: vulkan\nmemcheck: skip\n");
    write("layer.stdout", &format!("{line}\n"));
    let builds = Builds::fixed(&project, &layer);
    for bless in [false, true] {
        let v = verdict(&check_case(&project, &builds, "layer", bless));
        match cirka_integration::vulkan_missing() {
            Some(why) => assert_eq!(v, format!("pass (requires vulkan: {why})")),
            None => assert!(
                v.contains("the validation layer reported") && v.contains(line),
                "{v}"
            ),
        }
    }
    // An unknown requirement is an error of the case.
    write("needs.args", "");
    write("needs.opts", "requires: opengl\n");
    let v = verdict(&check_case(&project, &builds, "needs", false));
    assert!(v.contains("needs.opts: requires: `opengl`"), "{v}");
    // Cases of an app that is not linked are the failure of `#cases`.
    std::fs::write(dir.join("tests/build.opts"), "link: no\n").unwrap();
    let e = check_cases_dir(&project).unwrap_err();
    assert!(e.contains("`link: no`"), "{e}");
    std::fs::remove_file(dir.join("tests/build.opts")).unwrap();

    // The timeout.
    let slow = script("slow.sh", "exec sleep 30\n");
    write("slow.args", "");
    write("slow.opts", "timeout: 1\nmemcheck: skip\n");
    let builds = Builds::fixed(&project, &slow);
    let v = verdict(&check_case(&project, &builds, "slow", false));
    assert!(v.contains("timed out after 1 s"), "{v}");

    // BUG-0214: a program that writes without end is stopped at the output
    // cap, long before its timeout, instead of filling the harness's memory.
    let spam = script("spam.sh", "exec yes\n");
    write("spam.args", "");
    write("spam.opts", "timeout: 300\nmemcheck: skip\n");
    let builds = Builds::fixed(&project, &spam);
    let start = std::time::Instant::now();
    let v = verdict(&check_case(&project, &builds, "spam", true));
    assert!(v.contains("more than 16 MiB to standard output"), "{v}");
    assert!(
        v.contains("y\ny\ny\n"),
        "the head of the output is shown: {v}"
    );
    assert!(
        start.elapsed() < Duration::from_secs(120),
        "the endless writer was stopped only after {:?}",
        start.elapsed()
    );
    assert!(
        !dir.join("tests/cases/spam.stdout").exists(),
        "a bless run must not write the output of a stopped program"
    );

    // BUG-0215: a background job that holds the output pipes does not make
    // the runner wait for it. The case fails with a clear message within a
    // few seconds, and the job is gone. A job that closed its pipes does
    // not fail the case, but it is killed too.
    // The guard kills the job when it drops, so a failing assertion leaves
    // nothing running.
    struct JobGuard(String);
    impl Drop for JobGuard {
        fn drop(&mut self) {
            let _ = Command::new("kill")
                .args(["-KILL", &self.0])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
    let job_guard = |pid_file: &Path| -> JobGuard {
        let pid = std::fs::read_to_string(pid_file).unwrap_or_default();
        JobGuard(pid.trim().to_string())
    };
    let job_gone = |job: &JobGuard| -> bool {
        let pid = job.0.as_str();
        assert!(!pid.is_empty(), "the script wrote no pid");
        (0..100).any(|_| {
            std::thread::sleep(Duration::from_millis(50));
            match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
                // A killed job may stay a zombie until its parent reaps it.
                Ok(stat) => stat
                    .rsplit(')')
                    .next()
                    .unwrap_or("")
                    .trim_start()
                    .starts_with('Z'),
                Err(_) => true,
            }
        })
    };
    let holder_pid = root.join("holder.pid");
    let holder = script(
        "holder.sh",
        &format!(
            "echo done\nsleep 1000 &\necho $! > {}\n",
            holder_pid.display()
        ),
    );
    write("holder.args", "");
    write("holder.opts", "timeout: 300\nmemcheck: skip\n");
    write("holder.stdout", "done\n");
    let builds = Builds::fixed(&project, &holder);
    let start = std::time::Instant::now();
    let v = verdict(&check_case(&project, &builds, "holder", false));
    let holder_job = job_guard(&holder_pid);
    assert!(
        v.contains("a process started by the case still holds its output"),
        "{v}"
    );
    assert!(v.contains("done"), "what was read is shown: {v}");
    assert!(
        start.elapsed() < Duration::from_secs(60),
        "the runner waited {:?} for the background job",
        start.elapsed()
    );
    assert!(job_gone(&holder_job), "the background job is still running");
    // A bless run does not write the output of a case that failed so.
    let v = verdict(&check_case(&project, &builds, "holder", true));
    assert!(v.contains("still holds its output"), "{v}");

    let quiet_pid = root.join("quiet.pid");
    let quiet = script(
        "quiet.sh",
        &format!(
            "echo done\nsleep 1000 >/dev/null 2>&1 &\necho $! > {}\n",
            quiet_pid.display()
        ),
    );
    write("quiet.args", "");
    write("quiet.opts", "memcheck: skip\n");
    write("quiet.stdout", "done\n");
    let builds = Builds::fixed(&project, &quiet);
    let quiet_verdict = verdict(&check_case(&project, &builds, "quiet", false));
    let quiet_job = job_guard(&quiet_pid);
    assert_eq!(quiet_verdict, "pass");
    assert!(job_gone(&quiet_job), "the quiet job is still running");
}
