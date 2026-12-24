//! The in-process cache of compiles (FEAT-0309, ADR-213, 01-architecture.md
//! §5): a caller that compiles the same program again and again in one
//! process (the REPL, `--watch`, the edit-run benchmark) owns a
//! [`FrontendCache`] and compiles through it. A compile whose inputs are
//! all unchanged returns the earlier result (the verified MIR, the
//! warnings and their source map) without running the front end and
//! `compile_core`.
//!
//! The inputs of a compile are: every source file it read (compared by
//! content), the list of the source files under the directories where
//! the front end looks up modules (a new file may hide a library module),
//! the options that change the result, the working directory and the
//! environment variables of the verifier. Anything else that changes is a
//! miss. Packages (a directory or a manifest), dumps and failed compiles
//! are never cached.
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
    /// files under the roots).
    pub uncached: u64,
}

struct Entry {
    /// The source map of the compile, with every source it read.
    sm: SourceMap,
    /// The sources read from files: their ids in `sm` and their paths.
    files: Vec<(FileId, PathBuf)>,
    /// The source files under the roots when it compiled.
    listing: Vec<PathBuf>,
    compiled: Compiled,
}

/// More source files than this under the roots: not cached (listing them
/// at every compile would cost more than it saves).
const MAX_LISTING: usize = 20_000;

/// The compiles of one front end in this process; see the module comment.
pub struct FrontendCache {
    spec: FrontendSpec,
    entries: HashMap<String, Entry>,
    stats: CacheStats,
}

impl FrontendCache {
    pub fn new(spec: FrontendSpec) -> FrontendCache {
        FrontendCache {
            spec,
            entries: HashMap::new(),
            stats: CacheStats::default(),
        }
    }

    pub fn stats(&self) -> CacheStats {
        self.stats
    }

    /// Forgets every result.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Compiles `file` as `run` and `test` do (the front end, then
    /// `pipeline::compile_core`), or returns the result of the last
    /// compile of `file` with the same options when none of its inputs
    /// changed. `sm` becomes the source map that the warnings and errors
    /// refer to. `None`: the front end does not take the file. With
    /// `--time-passes` (or `Options::timings`) the stage `cache check`
    /// reports the time spent checking the inputs.
    pub fn compile(
        &mut self,
        sm: &mut SourceMap,
        file: &Path,
        opts: &Options,
    ) -> Option<Result<Compiled, Vec<Diagnostic>>> {
        let start = std::time::Instant::now();
        let key = self.key(file, opts);
        if let Some(k) = &key
            && let Some(e) = self.entries.get(k)
            && unchanged(&self.spec, e, file)
        {
            self.stats.hits += 1;
            *sm = e.sm.clone();
            let compiled = e.compiled.clone();
            pipeline::report_time(opts, "cache check", start.elapsed().as_secs_f64());
            return Some(Ok(compiled));
        }
        // Listed before the compile: a file added meanwhile is seen next
        // time.
        let listing = key.as_ref().and_then(|_| listing(&self.spec, file));
        pipeline::report_time(opts, "cache check", start.elapsed().as_secs_f64());
        let r = compile_uncached(self.spec.frontend, sm, file, opts)?;
        match (&r, key, listing) {
            (Ok(c), Some(k), Some(listing)) => {
                self.stats.misses += 1;
                let files = read_files(sm);
                self.entries.insert(
                    k,
                    Entry {
                        sm: sm.clone(),
                        files,
                        listing,
                        compiled: c.clone(),
                    },
                );
            }
            (_, k, _) => {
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
        {
            return None;
        }
        let cwd = std::env::current_dir().ok()?;
        let env: Vec<Option<String>> = ["CIRKA_Z3", "CIRKA_VERIFY_TIMEOUT", "CIRKA_VERIFY_RLIMIT"]
            .iter()
            .map(|k| std::env::var(k).ok())
            .collect();
        Some(format!(
            "{cwd:?}\0{file:?}\0{:?}\0{}\0{:?}\0{:?}\0{}\0{}\0{:?}\0{env:?}",
            opts.tests,
            opts.opt_level,
            opts.frontend_flags,
            opts.runtime,
            opts.unwind,
            opts.skip_llvm,
            opts.build_dir,
        ))
    }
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
            Ok(output) => Ok(Compiled {
                warnings: out.warnings,
                output,
            }),
            Err(ds) => {
                let mut all = out.warnings;
                all.extend(ds);
                Err(all)
            }
        },
    ))
}

/// The sources of `sm` that are files on disk.
fn read_files(sm: &SourceMap) -> Vec<(FileId, PathBuf)> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(f) = sm.get(FileId(i)) {
        let p = PathBuf::from(&f.name);
        if p.is_file() {
            out.push((FileId(i), p));
        }
        i += 1;
    }
    out
}

/// Whether the inputs of `e` are as they were: each source file has the
/// same text and the roots hold the same source files.
fn unchanged(spec: &FrontendSpec, e: &Entry, file: &Path) -> bool {
    e.files.iter().all(|(id, p)| {
        std::fs::read_to_string(p).is_ok_and(|text| e.sm.get(*id).is_some_and(|f| f.text == text))
    }) && listing(spec, file).is_some_and(|l| l == e.listing)
}

/// The source files under the roots of `file` (sorted), or `None` when
/// there are more than [`MAX_LISTING`]. Build directories (`_build`,
/// `target`) and hidden ones are skipped.
fn listing(spec: &FrontendSpec, file: &Path) -> Option<Vec<PathBuf>> {
    let mut out = Vec::new();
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
    // Directories are followed through symbolic links, so their number is
    // bounded too (a link may make a cycle).
    let mut dirs = 0;
    while let Some(dir) = stack.pop() {
        dirs += 1;
        if dirs > MAX_LISTING {
            return None;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for ent in rd.flatten() {
            let p = ent.path();
            let name = ent.file_name();
            let name = name.to_string_lossy();
            if p.is_dir() {
                if !(name.starts_with('.') || name == "_build" || name == "target") {
                    stack.push(p);
                }
            } else if p
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| spec.module_exts.contains(&e))
            {
                out.push(p);
                if out.len() > MAX_LISTING {
                    return None;
                }
            }
        }
    }
    out.sort();
    Some(out)
}
