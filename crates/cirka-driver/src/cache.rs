//! The in-process cache of compiles (FEAT-0309, ADR-213, 01-architecture.md
//! §5): a caller that compiles the same program again and again in one
//! process (the REPL, `--watch`, the edit-run benchmark) owns a
//! [`FrontendCache`] and compiles through it. A compile whose inputs are
//! all unchanged returns the earlier result (the verified MIR, the
//! warnings and their source map) without running the front end and
//! `compile_core`.
//!
//! The inputs of a compile are: every source file it read (compared by
//! content), the module files under the directories where the front end
//! looks up modules (a new file may hide a library module), each with
//! its size, modification time, mode and inode (a file the loader could
//! not read may become readable), the options that change the result,
//! the working directory, the environment variables of the verifier and
//! of the target (`CIRKA_TARGET`) and the solver it would run (its path,
//! size, modification time). A change in any of them is a miss. Packages (a directory or a manifest), dumps,
//! failed compiles, main files or roots whose paths are not UTF-8 and
//! roots with more than 20,000 directory entries are never cached. At
//! most 8 results are kept.
//!
//! Not seen: a module file that could not be read and becomes readable
//! while keeping its size, modification time, mode and inode (for
//! example through a change of its directory's permissions), and a
//! solver replaced in place with the same size and modification time.
//!
//! The front ends (CirkaLang and aCHC) compile the whole program at once,
//! so the cache keeps whole results only: editing any file recompiles
//! everything. Reusing the results of the unchanged modules needs a front
//! end that checks one module at a time (ADR-213).

use crate::cli::FrontendOutput;
use crate::pipeline::{self, Options, Output};
use cirka_diagnostics::{Diagnostic, FileId, SourceMap};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The front-end callback, as `cli::main` calls it.
pub type FrontendFn =
    fn(&mut SourceMap, &Path, &Options) -> Option<Result<FrontendOutput, Vec<Diagnostic>>>;

/// What the cache needs of a front end; each front end gives its own
/// (`cirka::cache_spec`, `achc::cache_spec`), so this module knows none.
#[derive(Clone, Copy)]
pub struct FrontendSpec {
    pub frontend: FrontendFn,
    /// The extensions of its source files. Only a main file with one of
    /// them is cached; a file with one of them that appears or goes away
    /// under a root is a miss.
    pub module_exts: &'static [&'static str],
    /// The directories in which it looks up the modules of the program
    /// whose main file is the argument, in order.
    pub roots: fn(&Path) -> Vec<PathBuf>,
}

/// A successful compile: the front end's warnings and the verified MIR
/// (with the LLVM IR unless the options skip it).
#[derive(Clone)]
pub struct Compiled {
    pub warnings: Vec<Diagnostic>,
    pub output: Output,
}

/// How the cache answered so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
    /// Earlier results returned.
    pub hits: u64,
    /// Compiles whose result is now kept.
    pub misses: u64,
    /// Compiles that cannot be kept (packages, dumps, errors, too many
    /// directory entries under the roots, paths that are not UTF-8).
    pub uncached: u64,
}

struct Entry {
    /// The source map of the compile, with every source it read.
    sm: SourceMap,
    /// The sources read from files: their ids in `sm` and their paths.
    files: Vec<(FileId, PathBuf)>,
    /// The module files under the roots when it compiled.
    listing: Listing,
    compiled: Compiled,
    /// When it was last compiled or returned (the cache's clock).
    used: u64,
}

/// The module files under the roots (sorted by path), each with its
/// [`Stamp`] (`None`: its metadata cannot be read, as for a dangling
/// link), and the directories that cannot be listed, with theirs.
type Listing = Vec<(PathBuf, Option<Stamp>)>;

/// What changes when a file is rewritten, replaced or made readable. The
/// sources a compile read are compared by content; the stamp is for the
/// module files it could not read (bad encoding, no permission, a
/// dangling link): the loader then took the module from a later root,
/// and such a file that becomes readable must be a miss.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    len: u64,
    mtime: (i64, i64),
    mode: u32,
    ino: u64,
}

#[cfg(unix)]
fn stamp(m: &std::fs::Metadata) -> Stamp {
    use std::os::unix::fs::MetadataExt;
    Stamp {
        len: m.len(),
        mtime: (m.mtime(), m.mtime_nsec()),
        mode: m.mode(),
        ino: m.ino(),
    }
}

/// Without mode bits and inodes: the read-only attribute stands for the
/// mode, and the inode is 0.
#[cfg(not(unix))]
fn stamp(m: &std::fs::Metadata) -> Stamp {
    let mtime = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or((0, 0), |d| {
            (d.as_secs() as i64, i64::from(d.subsec_nanos()))
        });
    Stamp {
        len: m.len(),
        mtime,
        mode: u32::from(m.permissions().readonly()),
        ino: 0,
    }
}

/// More directory entries than this under the roots: not cached (listing
/// them at every compile would cost more than it saves). Every entry
/// counts, module file or not.
const MAX_LISTING: usize = 20_000;

/// The number of results kept; a new one replaces the one used least
/// recently. Each holds every source the program read (the libraries
/// too) and its MIR.
const MAX_ENTRIES: usize = 8;

/// The compiles of one front end in this process; see the module comment.
pub struct FrontendCache {
    spec: FrontendSpec,
    entries: HashMap<String, Entry>,
    stats: CacheStats,
    /// Counts the compiles and hits, to find the entry used least
    /// recently.
    clock: u64,
}

impl FrontendCache {
    pub fn new(spec: FrontendSpec) -> FrontendCache {
        FrontendCache {
            spec,
            entries: HashMap::new(),
            stats: CacheStats::default(),
            clock: 0,
        }
    }

    pub fn stats(&self) -> CacheStats {
        self.stats
    }

    /// The number of results kept (at most 8).
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Forgets every result.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Compiles `file` as `run` and `test` do (the front end, then
    /// `pipeline::compile_core`), or returns the result of the last
    /// compile of `file` with the same options when none of its inputs
    /// changed. `None`: the front end does not take the file. With
    /// `--time-passes` (or `Options::timings`) the stage `cache check`
    /// reports the time spent checking the inputs.
    ///
    /// `sm` is replaced, hit or not, by the source map of this compile:
    /// the one the warnings and errors refer to. What the caller had put
    /// in it is dropped, so a caller that keeps one `SourceMap` across
    /// compiles (the REPL, `--watch`) does not make it grow, and its old
    /// sources never become inputs of a later compile. When the front end
    /// does not take the file (`None`), `sm` is left empty.
    pub fn compile(
        &mut self,
        sm: &mut SourceMap,
        file: &Path,
        opts: &Options,
    ) -> Option<Result<Compiled, Vec<Diagnostic>>> {
        let start = std::time::Instant::now();
        let key = self.key(file, opts);
        if let Some(k) = &key
            && let Some(e) = self.entries.get_mut(k)
            && unchanged(&self.spec, e, file)
        {
            self.stats.hits += 1;
            self.clock += 1;
            e.used = self.clock;
            *sm = e.sm.clone();
            let compiled = e.compiled.clone();
            pipeline::report_time(opts, "cache check", start.elapsed().as_secs_f64());
            return Some(Ok(compiled));
        }
        // Listed before the compile: a file added meanwhile is seen next
        // time.
        let listing = key
            .as_ref()
            .and_then(|_| listing(&self.spec, file, MAX_LISTING));
        pipeline::report_time(opts, "cache check", start.elapsed().as_secs_f64());
        // As on a hit, `sm` then holds only what this compile read.
        *sm = SourceMap::new();
        let r = compile_uncached(self.spec.frontend, sm, file, opts)?;
        let files = match (&r, &key, &listing) {
            (Ok(_), Some(_), Some(_)) => recorded_files(sm),
            _ => None,
        };
        match (&r, key, listing, files) {
            (Ok(c), Some(k), Some(listing), Some(files)) => {
                self.stats.misses += 1;
                self.clock += 1;
                if !self.entries.contains_key(&k) && self.entries.len() >= MAX_ENTRIES {
                    let oldest = self
                        .entries
                        .iter()
                        .min_by_key(|(_, e)| e.used)
                        .map(|(name, _)| name.clone());
                    if let Some(o) = oldest {
                        self.entries.remove(&o);
                    }
                }
                self.entries.insert(
                    k,
                    Entry {
                        sm: sm.clone(),
                        files,
                        listing,
                        compiled: c.clone(),
                        used: self.clock,
                    },
                );
            }
            (_, k, _, _) => {
                self.stats.uncached += 1;
                if let Some(k) = k {
                    self.entries.remove(&k);
                }
            }
        }
        Some(r)
    }

    /// The key of the compile of `file` with `opts`: what the inputs on
    /// disk do not tell. `None` when it cannot be cached.
    fn key(&self, file: &Path, opts: &Options) -> Option<String> {
        let ext = file.extension().and_then(|e| e.to_str())?;
        if !self.spec.module_exts.contains(&ext)
            || !file.is_file()
            || !opts.dumps.is_empty()
            || !opts.frontend_dumps.is_empty()
            || !utf8_paths(file, &(self.spec.roots)(file))
        {
            return None;
        }
        let cwd = std::env::current_dir().ok()?;
        let mut env: Vec<Option<String>> =
            VERIFIER_ENV.iter().map(|k| std::env::var(k).ok()).collect();
        // The target of the LLVM IR when `--target` is not given.
        env.push(std::env::var(TARGET_ENV).ok());
        Some(key_text(&cwd, file, opts, &env, &solver_identity()))
    }
}

/// The environment variables the verifier reads.
const VERIFIER_ENV: [&str; 3] = ["CIRKA_Z3", "CIRKA_VERIFY_TIMEOUT", "CIRKA_VERIFY_RLIMIT"];

/// The environment variable of the target without `--target`
/// (`Options::target`, ADR-242).
const TARGET_ENV: &str = "CIRKA_TARGET";

/// The text of a key: the working directory, the main file, the options
/// that change the result, the values of [`VERIFIER_ENV`] and
/// [`TARGET_ENV`], and the solver.
fn key_text(
    cwd: &Path,
    file: &Path,
    opts: &Options,
    env: &[Option<String>],
    solver: &Option<(PathBuf, Stamp)>,
) -> String {
    // Every field is named, so that a new field of `Options` does not
    // compile until it is put in the key or left out here.
    let Options {
        tests,
        opt_level,
        runtime,
        frontend_flags,
        build_dir,
        unwind,
        skip_llvm,
        target,
        emit,
        // The front end makes the C header only when it is asked for, and
        // its include guard comes from the file's name (FEAT-0313).
        emit_header,
        // A program too deep for a stack of this size is compiled without
        // the Core optimizations, with a warning (BUG-0069).
        max_stack,
        // A compile with dumps is not cached (`FrontendCache::key`).
        dumps: _,
        frontend_dumps: _,
        // Used after the result (linking) or only when diagnostics and
        // times are reported: the result is the same.
        link_args: _,
        time_passes: _,
        timings: _,
        error_format: _,
    } = opts;
    // The LLVM IR names its target (ADR-242), and only a library's code
    // differs among the emit kinds (ADR-236): `exe` and `llvm` share it.
    let target = target.map(|t| t.triple);
    let library = emit.is_library();
    format!(
        "{cwd:?}\0{file:?}\0{tests:?}\0{opt_level}\0{frontend_flags:?}\0{runtime:?}\0\
         {unwind}\0{skip_llvm}\0{library}\0{build_dir:?}\0{emit_header:?}\0{env:?}\0{solver:?}\0\
         {target:?}\0{max_stack}"
    )
}

/// Whether the main file and the roots are valid UTF-8. The loaders name
/// a source by `Path::display`, which loses what is not UTF-8; such a
/// name does not lead back to the file, so its edits would not be seen.
/// The path of a module is a root joined with names from the source
/// text, so it is UTF-8 when the root is.
fn utf8_paths(file: &Path, roots: &[PathBuf]) -> bool {
    file.to_str().is_some() && roots.iter().all(|r| r.to_str().is_some())
}

/// The solver the verifier would run (`cirka_smt::Solver::from_env`:
/// `CIRKA_Z3`, else the first executable `z3` in `PATH`), with its size,
/// modification time, mode and inode: installing, replacing or removing
/// it is a miss. `None`: none is found (or `CIRKA_Z3` is empty).
fn solver_identity() -> Option<(PathBuf, Stamp)> {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    // Read as `Solver::from_env` reads it: a value that is not UTF-8
    // counts as unset.
    let program = match std::env::var("CIRKA_Z3") {
        Ok(s) if s.is_empty() => return None,
        Ok(s) => PathBuf::from(s),
        Err(_) => PathBuf::from(cirka_smt::default_program()),
    };
    // A name without a `/` is looked up through `PATH`, as
    // `std::process::Command` does: the first file that can be run.
    let path = if program.components().count() > 1 {
        program
    } else {
        let dirs = std::env::var_os("PATH")?;
        #[cfg(unix)]
        let runnable = |m: &std::fs::Metadata| m.permissions().mode() & 0o111 != 0;
        // No mode bits: a file named `z3.exe` is the solver.
        #[cfg(not(unix))]
        let runnable = |_: &std::fs::Metadata| true;
        std::env::split_paths(&dirs)
            .map(|d| d.join(&program))
            .map(|p| {
                if cfg!(windows) && p.extension().is_none() {
                    p.with_extension("exe")
                } else {
                    p
                }
            })
            .find(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file() && runnable(&m)))?
    };
    let m = std::fs::metadata(&path).ok()?;
    Some((path, stamp(&m)))
}

/// Runs the front end and `compile_core` on `file`, as the CLI does.
fn compile_uncached(
    frontend: FrontendFn,
    sm: &mut SourceMap,
    file: &Path,
    opts: &Options,
) -> Option<Result<Compiled, Vec<Diagnostic>>> {
    let fe = pipeline::timed(opts, "frontend (total)", || frontend(sm, file, opts))?;
    let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("out");
    Some(fe.and_then(
        |out| match pipeline::compile_core(out.program, stem, opts, false) {
            Ok(output) => {
                // With the warning of a program compiled without the Core
                // optimizations (BUG-0069), which the callers report with
                // the front end's.
                let mut warnings = out.warnings;
                warnings.extend(output.warnings.iter().cloned());
                Ok(Compiled { warnings, output })
            }
            Err(ds) => {
                let mut all = out.warnings;
                all.extend(ds);
                Err(all)
            }
        },
    ))
}

/// The sources of `sm`, all read by this compile (a compile that is not
/// a hit starts from an empty map), with the paths their names give.
/// `None` when a name does not lead back to a file (it was removed
/// meanwhile, or its path was not UTF-8): the check of a later compile
/// would miss its edits.
fn recorded_files(sm: &SourceMap) -> Option<Vec<(FileId, PathBuf)>> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(f) = sm.get(FileId(i)) {
        let p = PathBuf::from(&f.name);
        if !p.is_file() {
            return None;
        }
        out.push((FileId(i), p));
        i += 1;
    }
    Some(out)
}

/// Whether the inputs of `e` are as they were: each source file has the
/// same text and the roots hold the same module files, with the same
/// stamps.
fn unchanged(spec: &FrontendSpec, e: &Entry, file: &Path) -> bool {
    e.files.iter().all(|(id, p)| {
        std::fs::read_to_string(p).is_ok_and(|text| e.sm.get(*id).is_some_and(|f| f.text == text))
    }) && listing(spec, file, MAX_LISTING).is_some_and(|l| l == e.listing)
}

/// Whether `s` can name a module or a directory of modules: both front
/// ends take an identifier that starts with an upper-case letter
/// (CirkaLang's are ASCII, aCHC's may be any letters).
fn is_module_name(s: &str) -> bool {
    let mut cs = s.chars();
    cs.next().is_some_and(char::is_uppercase)
        && cs.all(|c| c.is_alphanumeric() || c == '_' || c == '\'')
}

/// The module files under the roots of `file`: the files named
/// `<Module>.<ext>` with an extension of the front end, in directories
/// whose names are module names (others, such as `_build`, `target`,
/// `node_modules` or hidden ones, hold no module). A directory that cannot
/// be listed is recorded itself, with its stamp (`None` for a root that
/// does not exist). `None` when the walk reads more than `limit` directory
/// entries.
fn listing(spec: &FrontendSpec, file: &Path, limit: usize) -> Option<Listing> {
    let mut out: Listing = Vec::new();
    let mut stack: Vec<PathBuf> = (spec.roots)(file)
        .into_iter()
        .map(|r| {
            if r.as_os_str().is_empty() {
                PathBuf::from(".")
            } else {
                r
            }
        })
        .collect();
    // Every entry counts, so the walk is bounded also through symbolic
    // links to directories (a link may make a cycle).
    let mut entries = 0;
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            // A directory without read permission may still be searched,
            // so a loader can open a module in it by its path. Its own
            // stamp stands for its entries: adding or removing one changes
            // its modification time. A root that does not exist is
            // recorded with `None`, so creating it is a miss.
            let st = std::fs::metadata(&dir).ok().map(|m| stamp(&m));
            out.push((dir, st));
            continue;
        };
        for ent in rd.flatten() {
            entries += 1;
            if entries > limit {
                return None;
            }
            let name = ent.file_name();
            // A module is named by text, so its file name is UTF-8.
            let Some(name) = name.to_str() else {
                continue;
            };
            let module_file = name
                .rsplit_once('.')
                .is_some_and(|(stem, ext)| spec.module_exts.contains(&ext) && is_module_name(stem));
            if module_file {
                let p = ent.path();
                let st = std::fs::metadata(&p).ok().map(|m| stamp(&m));
                out.push((p, st));
            } else if is_module_name(name) {
                let p = ent.path();
                if std::fs::metadata(&p).is_ok_and(|m| m.is_dir()) {
                    stack.push(p);
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Some(out)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStrExt;

    /// A fresh, empty directory for one test.
    fn fresh(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("cirka-cache-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A front end whose main file is a Core program; it reads nothing
    /// else.
    fn core_frontend(
        sm: &mut SourceMap,
        path: &Path,
        _: &Options,
    ) -> Option<Result<FrontendOutput, Vec<Diagnostic>>> {
        let text = std::fs::read_to_string(path).ok()?;
        let id = sm.add(path.display().to_string(), text.clone());
        Some(
            cirka_core::parse_program(id, &text)
                .map(|program| FrontendOutput {
                    program,
                    warnings: Vec::new(),
                    header: None,
                })
                .map_err(|d| vec![d]),
        )
    }

    fn parent_root(main: &Path) -> Vec<PathBuf> {
        vec![main.parent().map(Path::to_path_buf).unwrap_or_default()]
    }

    fn spec(ext: &'static [&'static str]) -> FrontendSpec {
        FrontendSpec {
            frontend: core_frontend,
            module_exts: ext,
            roots: parent_root,
        }
    }

    fn options(dir: &Path) -> Options {
        let mut opts = Options::new("cache");
        opts.build_dir = dir.join("_build");
        opts.skip_llvm = true;
        opts
    }

    fn stats(hits: u64, misses: u64, uncached: u64) -> CacheStats {
        CacheStats {
            hits,
            misses,
            uncached,
        }
    }

    /// Each input of the key changes it, also two at once; the fields of
    /// `Options` left out do not.
    #[test]
    fn the_key_changes_with_each_input() {
        use crate::native::RuntimeKind;
        use crate::pipeline::{SourceTests, Timings};
        let opts = Options::new("key");
        let cwd = Path::new("/work");
        let file = Path::new("/work/Main.cirka");
        let no_env = [None, None, None];
        let base = key_text(cwd, file, &opts, &no_env, &None);
        let z3 = |len: u64| {
            let st = Stamp {
                len,
                mtime: (1, 0),
                mode: 0o100755,
                ino: 7,
            };
            Some((PathBuf::from("/usr/bin/z3"), st))
        };
        let with = |f: &dyn Fn(&mut Options)| {
            let mut o = opts.clone();
            f(&mut o);
            key_text(cwd, file, &o, &no_env, &None)
        };
        let keys = [
            base.clone(),
            key_text(Path::new("/elsewhere"), file, &opts, &no_env, &None),
            key_text(cwd, Path::new("/work/Other.cirka"), &opts, &no_env, &None),
            key_text(
                cwd,
                file,
                &opts,
                &[Some("/opt/z3".to_string()), None, None],
                &None,
            ),
            key_text(
                cwd,
                file,
                &opts,
                &[None, Some("100".to_string()), None],
                &None,
            ),
            key_text(
                cwd,
                file,
                &opts,
                &[None, None, Some("100".to_string())],
                &None,
            ),
            key_text(cwd, file, &opts, &no_env, &z3(1)),
            key_text(cwd, file, &opts, &no_env, &z3(2)),
            with(&|o| o.tests = SourceTests::Check),
            with(&|o| o.opt_level = 0),
            with(&|o| o.runtime = RuntimeKind::Debug),
            with(&|o| o.frontend_flags.push("--contracts=off".into())),
            with(&|o| o.build_dir = PathBuf::from("/elsewhere")),
            with(&|o| o.unwind = true),
            with(&|o| o.skip_llvm = true),
            with(&|o| o.target = cirka_codegen_llvm::target::find("x86_64-apple-darwin")),
            with(&|o| o.target = cirka_codegen_llvm::target::find("x86_64-unknown-linux-gnu")),
            key_text(
                cwd,
                file,
                &opts,
                &[None, None, None, Some("x86_64-pc-windows-msvc".to_string())],
                &None,
            ),
            with(&|o| o.emit = crate::native::Emit::Cdylib),
            with(&|o| o.emit_header = Some(PathBuf::from("api.h"))),
            with(&|o| o.emit_header = Some(PathBuf::from("other.h"))),
            with(&|o| o.max_stack = 1 << 20),
            with(&|o| {
                o.opt_level = 0;
                o.unwind = true;
            }),
        ];
        let distinct: std::collections::HashSet<&String> = keys.iter().collect();
        assert_eq!(distinct.len(), keys.len());
        // The default target and another one, each in executable and in
        // library mode, never share an entry (ADR-236, ADR-242).
        let darwin = cirka_codegen_llvm::target::find("x86_64-apple-darwin");
        let four = [
            with(&|_| {}),
            with(&|o| o.emit = crate::native::Emit::Staticlib),
            with(&|o| o.target = darwin),
            with(&|o| {
                o.target = darwin;
                o.emit = crate::native::Emit::Obj;
            }),
        ];
        let distinct: std::collections::HashSet<&String> = four.iter().collect();
        assert_eq!(distinct.len(), four.len());
        let same = with(&|o| {
            o.link_args.push("-lm".into());
            o.time_passes = true;
            o.timings = Some(Timings::new());
            o.error_format = cirka_diagnostics::json::ErrorFormat::Json;
            o.emit = crate::native::Emit::Llvm;
        });
        assert_eq!(same, base);
        // The libraries share their code.
        assert_eq!(
            with(&|o| o.emit = crate::native::Emit::Obj),
            with(&|o| o.emit = crate::native::Emit::Staticlib)
        );
    }

    #[test]
    fn only_utf8_paths_are_cached() {
        let bad = Path::new(std::ffi::OsStr::from_bytes(b"/tmp/caf\xe9"));
        let good = PathBuf::from("/tmp/lib");
        assert!(utf8_paths(
            Path::new("/tmp/Main.cirka"),
            std::slice::from_ref(&good)
        ));
        assert!(!utf8_paths(
            &bad.join("Main.cirka"),
            std::slice::from_ref(&good)
        ));
        assert!(!utf8_paths(
            Path::new("/tmp/Main.cirka"),
            &[good, bad.to_path_buf()]
        ));
    }

    /// A source whose name does not lead back to a file (removed, or a
    /// path made lossy by `Path::display`) makes the compile uncached.
    #[test]
    fn sources_must_lead_back_to_files() {
        let dir = fresh("record");
        let a = dir.join("A.cirka");
        std::fs::write(&a, "a").unwrap();
        let mut sm = SourceMap::new();
        sm.add(a.display().to_string(), "a");
        assert_eq!(recorded_files(&sm), Some(vec![(FileId(0), a)]));
        let gone = dir.join("Gone.cirka");
        std::fs::write(&gone, "g").unwrap();
        sm.add(gone.display().to_string(), "g");
        std::fs::remove_file(&gone).unwrap();
        assert_eq!(recorded_files(&sm), None);
        let mut lossy = SourceMap::new();
        lossy.add(format!("{}/caf\u{fffd}.cirka", dir.display()), "x");
        assert_eq!(recorded_files(&lossy), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn module_names() {
        for ok in ["Main", "Std", "A1_b'", "Ünicode"] {
            assert!(is_module_name(ok), "{ok}");
        }
        for bad in [
            "",
            "main",
            "_build",
            "node_modules",
            ".#Main",
            "A-B",
            "A.B",
            "1A",
        ] {
            assert!(!is_module_name(bad), "{bad}");
        }
    }

    /// The listing keeps the module files in module directories, counts
    /// every entry toward the limit, and changes when a listed file's
    /// mode changes.
    #[test]
    fn listing_of_module_files() {
        use std::os::unix::fs::PermissionsExt;
        let dir = fresh("listing");
        for f in [
            "Main.cirka",
            ".#Main.cirka",
            "lower.cirka",
            "notes.txt",
            "Sub/Y.cirka",
            "node_modules/X.cirka",
            "_build/Z.cirka",
        ] {
            let p = dir.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "x").unwrap();
        }
        let spec = spec(&["cirka"]);
        let main = dir.join("Main.cirka");
        // 7 entries in the directory, 1 in `Sub`; the others are not read.
        let l = listing(&spec, &main, 8).unwrap();
        let paths: Vec<&Path> = l.iter().map(|(p, _)| p.as_path()).collect();
        assert_eq!(paths, [main.as_path(), dir.join("Sub/Y.cirka").as_path()]);
        assert!(l.iter().all(|(_, st)| st.is_some()));
        assert_eq!(listing(&spec, &main, 7), None);
        let y = dir.join("Sub/Y.cirka");
        std::fs::set_permissions(&y, std::fs::Permissions::from_mode(0o000)).unwrap();
        assert_ne!(listing(&spec, &main, 8).unwrap(), l);
        std::fs::set_permissions(&y, std::fs::Permissions::from_mode(0o644)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A directory that cannot be listed is recorded with its own stamp,
    /// so a module file added to it is a miss (as root, the directory is
    /// listed anyway, and the walk sees the file). A root that does not
    /// exist is recorded with `None`, so creating it is a miss.
    #[test]
    fn unlistable_directories_and_missing_roots() {
        use std::os::unix::fs::PermissionsExt;
        fn roots(main: &Path) -> Vec<PathBuf> {
            let dir = main.parent().map(Path::to_path_buf).unwrap_or_default();
            vec![dir.clone(), dir.join("lib")]
        }
        let dir = fresh("unlistable");
        let main = dir.join("Main.cirka");
        std::fs::write(&main, "x").unwrap();
        let sub = dir.join("Data");
        std::fs::create_dir(&sub).unwrap();
        let spec = FrontendSpec {
            roots,
            ..spec(&["cirka"])
        };
        let missing = listing(&spec, &main, 8).unwrap();
        assert!(missing.contains(&(dir.join("lib"), None)));
        std::fs::create_dir(dir.join("lib")).unwrap();
        assert_ne!(listing(&spec, &main, 8).unwrap(), missing);
        // Long ago, so that adding a file surely changes the time.
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1 << 30);
        std::fs::File::open(&sub)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(old))
            .unwrap();
        std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o300)).unwrap();
        let before = listing(&spec, &main, 8).unwrap();
        std::fs::write(sub.join("Lazy.cirka"), "x").unwrap();
        let after = listing(&spec, &main, 8).unwrap();
        std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_ne!(before, after);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The caller's source map is replaced, hit or miss, so one map kept
    /// across an edit still hits afterwards and does not grow.
    #[test]
    fn a_kept_source_map_is_replaced() {
        let dir = fresh("source-map");
        let main = dir.join("Main.core");
        std::fs::write(&main, "(def main Int# 7)").unwrap();
        let opts = options(&dir);
        let mut cache = FrontendCache::new(spec(&["core"]));
        let mut sm = SourceMap::new();
        sm.add("the caller's", "text");
        let main_name = main.display().to_string();
        let only_main = |sm: &SourceMap| {
            sm.get(FileId(0)).is_some_and(|f| f.name == main_name) && sm.get(FileId(1)).is_none()
        };
        assert!(cache.compile(&mut sm, &main, &opts).unwrap().is_ok());
        assert!(only_main(&sm));
        std::fs::write(&main, "(def main Int# 8)").unwrap();
        assert!(cache.compile(&mut sm, &main, &opts).unwrap().is_ok());
        assert!(only_main(&sm));
        assert_eq!(sm.get(FileId(0)).unwrap().text, "(def main Int# 8)");
        assert!(cache.compile(&mut sm, &main, &opts).unwrap().is_ok());
        assert!(only_main(&sm));
        assert_eq!(cache.stats(), stats(1, 2, 0));
        assert_eq!(cache.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// At most [`MAX_ENTRIES`] results; a new one replaces the one used
    /// least recently.
    #[test]
    fn keeps_the_results_used_last() {
        let dir = fresh("entries");
        let n = MAX_ENTRIES + 1;
        let file = |i: usize| dir.join(format!("M{i}.core"));
        for i in 0..n {
            std::fs::write(file(i), format!("(def main Int# {i})")).unwrap();
        }
        let opts = options(&dir);
        let mut cache = FrontendCache::new(spec(&["core"]));
        let compile = |cache: &mut FrontendCache, i: usize| {
            let mut sm = SourceMap::new();
            assert!(cache.compile(&mut sm, &file(i), &opts).unwrap().is_ok());
        };
        for i in 0..n {
            compile(&mut cache, i);
        }
        assert_eq!(cache.stats(), stats(0, n as u64, 0));
        assert_eq!(cache.len(), MAX_ENTRIES);
        // `M0` was dropped; `M1` .. `M8` hit, then `M0` replaces `M1`.
        for i in 1..n {
            compile(&mut cache, i);
        }
        assert_eq!(cache.stats(), stats(MAX_ENTRIES as u64, n as u64, 0));
        compile(&mut cache, 0);
        compile(&mut cache, 2);
        compile(&mut cache, 1);
        assert_eq!(
            cache.stats(),
            stats(MAX_ENTRIES as u64 + 1, n as u64 + 2, 0)
        );
        assert_eq!(cache.len(), MAX_ENTRIES);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
