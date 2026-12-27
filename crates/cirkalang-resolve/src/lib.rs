//! cirkalang-resolve: module loading, scopes and name resolution
//! (docs/design/cirkalang/spec-v0.0.1.md §1, §3.1).
//!
//! The result ([`rast::Program`]) has every name resolved to a local or a
//! global, operator sequences associated by fixity, sections and
//! `let f x = e` desugared, and the auto-bound implicit arguments of the
//! signatures of legacy modules made explicit. In a module in the v2
//! syntax, a lower-case name that a type uses without declaring it is an
//! error ([`Syntax::binds_free_names`], FEAT-0305).

mod c_names;
mod hints;
pub mod rast;

pub use c_names::GENERATED_SYMBOLS;
use cirka_diagnostics::exact_case::{ExactCase, FileSystem, RealFs};
use cirka_diagnostics::{Diagnostic, FileId, Label, SourceMap, Span};
use cirkalang_syntax::ast;
use cirkalang_syntax::testing::CAPABILITIES;
pub use cirkalang_syntax::{Chooser, Syntax, nested_too_deeply};
use rast::*;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// The source of a module, found by a [`Loader`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub file: FileId,
    pub text: String,
    /// Its surface syntax and who chose it, when the loader knows them:
    /// the libraries and the packages that the program depends on keep
    /// theirs whatever the program uses. `None`: the syntax of the program
    /// ([`Options::syntax`]).
    pub syntax: Option<(Syntax, Chooser)>,
}

/// Finds module sources.
pub trait Loader {
    /// Loads module `path` (e.g. `["Core", "List"]`), adding it to `sm`:
    /// its text and syntax come from the same file.
    fn load(&mut self, sm: &mut SourceMap, path: &[String]) -> Option<Source>;

    /// Why module `importer` may not import `path`, if it may not (a
    /// package that does not depend on the owner of `path`).
    fn forbidden(&self, _path: &[String], _importer: &str) -> Option<String> {
        None
    }

    /// Why module `path` was not found, if something is known about it.
    fn not_found_hint(&self, _path: &[String]) -> Option<String> {
        None
    }

    /// The identity of file `file` of `sm` (its canonical path), when it
    /// has one: a file is one module, so a file reached again under
    /// another module name is rejected (BUG-0179).
    fn key(&self, _sm: &SourceMap, _file: FileId) -> Option<PathBuf> {
        None
    }
}

/// The syntax of the libraries in `lib/cirkalang` (FEAT-0304): the v2
/// syntax, in which they are written since Phase 1-4 of 12-cirkalang.md
/// §9.1 (FEAT-0307). A program reads them in it whatever its own syntax.
pub const LIBRARY_SYNTAX: Syntax = Syntax::V2;

/// Loads `A/B.cirka` from the first root that has it. The first
/// `own_roots` roots hold the program's modules, in the syntax of the
/// program; the others are libraries, in [`LIBRARY_SYNTAX`]. The path
/// matches the module name in exact case on every file system (BUG-0179):
/// `linalg.cirka` is not module `Linalg`.
pub struct FsLoader<F = RealFs> {
    pub roots: Vec<PathBuf>,
    pub own_roots: usize,
    files: ExactCase<F>,
}

impl FsLoader<RealFs> {
    /// A loader of the real file system (one per compilation: it caches
    /// the listings of the directories).
    pub fn new(roots: Vec<PathBuf>, own_roots: usize) -> FsLoader<RealFs> {
        FsLoader::with_fs(roots, own_roots, RealFs)
    }
}

impl<F: FileSystem> FsLoader<F> {
    /// A loader whose lookups go through `fs` (the tests simulate a
    /// case-insensitive file system).
    pub fn with_fs(roots: Vec<PathBuf>, own_roots: usize, fs: F) -> FsLoader<F> {
        FsLoader {
            roots,
            own_roots,
            files: ExactCase::with_fs(fs),
        }
    }
}

/// The components of the file of module `path` below a root:
/// `["A", "B"]` → `A/B.cirka`.
pub fn module_file(path: &[String]) -> Vec<String> {
    let mut rel = path.to_vec();
    if let Some(last) = rel.last_mut() {
        last.push_str(".cirka");
    }
    rel
}

/// The canonical path of file `file` of `sm`, when it names one: the
/// [`Loader::key`] of the loaders of the file system.
pub fn file_key(sm: &SourceMap, file: FileId) -> Option<PathBuf> {
    std::fs::canonicalize(&sm.get(file)?.name).ok()
}

impl<F: FileSystem> Loader for FsLoader<F> {
    fn load(&mut self, sm: &mut SourceMap, path: &[String]) -> Option<Source> {
        let rel = module_file(path);
        for (i, r) in self.roots.iter().enumerate() {
            let Some(p) = self.files.find(r, &rel) else {
                continue;
            };
            if let Ok(text) = std::fs::read_to_string(&p) {
                let file = sm.add(p.display().to_string(), text.clone());
                return Some(Source {
                    file,
                    text,
                    syntax: (i >= self.own_roots).then_some((LIBRARY_SYNTAX, Chooser::Compiler)),
                });
            }
        }
        None
    }

    fn key(&self, sm: &SourceMap, file: FileId) -> Option<PathBuf> {
        file_key(sm, file)
    }
}

/// In-memory sources (tests): module name → text.
pub struct MemLoader(pub HashMap<String, String>);

impl Loader for MemLoader {
    fn load(&mut self, sm: &mut SourceMap, path: &[String]) -> Option<Source> {
        let name = path.join(".");
        let text = self.0.get(&name)?.clone();
        let file = sm.add(format!("{}.cirka", path.join("/")), text.clone());
        Some(Source {
            file,
            text,
            syntax: None,
        })
    }
}

/// What to do with the tests in source files (12-cirkalang.md §11).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TestMode {
    /// Remove them right after parsing (`build`, `run`).
    #[default]
    Strip,
    /// Keep and check them (`check`).
    Check,
    /// Keep them and make `main` run the test chosen by the command line
    /// (`test`).
    Run,
}

pub struct Options {
    /// Import `Prelude` implicitly (when it can be found).
    pub prelude: bool,
    pub tests: TestMode,
    /// The surface syntax of the program's modules (FEAT-0304); a
    /// [`Loader`] may say otherwise for the modules it loads.
    pub syntax: Syntax,
    /// Record the names that the types of the legacy modules written in
    /// the source bind implicitly ([`rast::Program::auto_bound`],
    /// FEAT-0306). Off when compiling.
    pub record_auto_bound: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            prelude: true,
            tests: TestMode::Strip,
            syntax: Syntax::DEFAULT,
            record_auto_bound: false,
        }
    }
}

/// Parses and resolves the program whose root module is in `file`
/// (already added to `sm`). Other modules come from `loader`.
pub fn resolve_program(
    sm: &mut SourceMap,
    root: FileId,
    root_text: &str,
    loader: &mut dyn Loader,
    opts: &Options,
) -> Result<Program, Vec<Diagnostic>> {
    let mut st = State {
        loaded: HashMap::new(),
        order: Vec::new(),
        errs: Vec::new(),
        visiting: Vec::new(),
        files: HashMap::new(),
        tests: opts.tests,
        test_decls: HashMap::new(),
        syntax: opts.syntax,
    };
    let (m, errs) = cirkalang_syntax::parse_with(opts.syntax, root, root_text);
    st.errs.extend(errs);
    let root_name = m
        .name
        .as_ref()
        .map(|(p, _)| p.join("."))
        .unwrap_or_else(|| "Main".to_string());
    if let Some(k) = loader.key(sm, root) {
        st.files.insert(k, (root_name.clone(), None));
    }
    let has_prelude = opts.prelude && root_name != "Prelude" && {
        let mut probe = SourceMap::new();
        loader.load(&mut probe, &["Prelude".to_string()]).is_some()
    };
    st.add_module(
        sm,
        loader,
        root_name.clone(),
        root,
        m,
        opts.syntax,
        has_prelude,
        None,
    );
    if st.errs.iter().any(|e| e.is_error()) {
        return Err(st.errs);
    }
    let mut r = Resolver::new(&st);
    r.record_auto_bound = opts.record_auto_bound;
    r.declare_all();
    r.collect_fixities();
    let mut prog = Program {
        globals: r.globals.clone(),
        modules: Vec::new(),
        main: None,
        tests: Vec::new(),
        auto_bound: Vec::new(),
    };
    for name in st.order.clone() {
        let m = r.module(&name);
        prog.modules.push(m);
    }
    prog.globals = r.globals.clone();
    prog.main = r.tables[&root_name]
        .own
        .get("main")
        .copied()
        .filter(|g| r.globals[g.0 as usize].kind == GKind::Def);
    if opts.tests != TestMode::Strip {
        r.check_test_only(&prog);
        prog.tests = r.tests(&st.order);
    }
    if opts.tests == TestMode::Run {
        r.test_main(&mut prog, &root_name);
    }
    let rerrs = std::mem::take(&mut r.errs);
    prog.auto_bound = std::mem::take(&mut r.auto_bound);
    drop(r);
    let mut errs = st.errs;
    errs.extend(rerrs);
    if errs.iter().any(|e| e.is_error()) {
        return Err(errs);
    }
    Ok(prog)
}

/// Convenience: reads `main_file`, uses its directory and `lib_roots` as
/// source roots. The modules of its directory are in the syntax of
/// `opts`; those of `lib_roots` in [`LIBRARY_SYNTAX`].
pub fn resolve_file(
    sm: &mut SourceMap,
    main_file: &Path,
    lib_roots: &[PathBuf],
    opts: &Options,
) -> Result<Program, Vec<Diagnostic>> {
    let mut roots = vec![
        main_file
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_default(),
    ];
    roots.extend(lib_roots.iter().cloned());
    let mut loader = FsLoader::new(roots, 1);
    resolve_main(sm, main_file, &mut loader, opts)
}

/// Reads `main_file` and resolves it with its imports from `loader`.
pub fn resolve_main(
    sm: &mut SourceMap,
    main_file: &Path,
    loader: &mut dyn Loader,
    opts: &Options,
) -> Result<Program, Vec<Diagnostic>> {
    let text = std::fs::read_to_string(main_file).map_err(|e| {
        vec![
            Diagnostic::error(format!("cannot read {}: {e}", main_file.display()))
                .with_code("E1104"),
        ]
    })?;
    let id = sm.add(main_file.display().to_string(), text.clone());
    resolve_program(sm, id, &text, loader, opts)
}

// ---------------------------------------------------------------------
// Loading

struct Loaded {
    file: FileId,
    ast: ast::Module,
    /// Whether the unbound lower-case names of its types are implicit
    /// arguments (legacy) or errors (v2): [`Syntax::binds_free_names`].
    binds_free_names: bool,
    syntax: Syntax,
    /// Modules whose names are visible unqualified (including the implicit
    /// Prelude).
    imports: Vec<String>,
    /// `import A.B as X`: `X` → `A.B` (visible only as `X.name`).
    aliases: HashMap<String, String>,
    /// Modules usable qualified by their own path (imported without alias).
    qualified: Vec<String>,
    /// `import A.B (x, y)`: module → the names visible unqualified.
    only: Vec<(String, Vec<(String, Span)>)>,
}

struct State {
    loaded: HashMap<String, Loaded>,
    /// Dependency order.
    order: Vec<String>,
    errs: Vec<Diagnostic>,
    visiting: Vec<String>,
    /// The loaded files by identity ([`Loader::key`]), with the module
    /// each one is and the module that first imported it (none for the
    /// root).
    files: HashMap<PathBuf, (String, Option<String>)>,
    tests: TestMode,
    /// Per module: its tests and the names defined only for tests.
    test_decls: HashMap<String, cirkalang_syntax::testing::Expanded>,
    /// The syntax of the modules whose loader does not tell theirs.
    syntax: Syntax,
}

impl State {
    #[allow(clippy::too_many_arguments)]
    fn add_module(
        &mut self,
        sm: &mut SourceMap,
        loader: &mut dyn Loader,
        name: String,
        file: FileId,
        mut m: ast::Module,
        syntax: Syntax,
        prelude: bool,
        expected: Option<Span>,
    ) {
        if let Some((p, sp)) = &m.name
            && p.join(".") != name
        {
            self.errs.push(
                Diagnostic::error(format!(
                    "module `{}` is declared in the file for `{name}`",
                    p.join(".")
                ))
                .with_code("E1104")
                .with_label(*sp, format!("expected `module {name}`")),
            );
        }
        let _ = expected;
        // Effects (spec-v0.0.7.md §2.2) use `Std.Effect` (qualified); they
        // are expanded first, since `tests` blocks may declare them.
        let uses_effect =
            cirkalang_syntax::effect::expand(&mut m) && name != cirkalang_syntax::effect::MODULE;
        if self.tests == TestMode::Strip {
            cirkalang_syntax::testing::strip(&mut m);
        } else {
            let mut ex = cirkalang_syntax::testing::expand(&mut m);
            self.errs.append(&mut ex.errors);
            self.test_decls.insert(name.clone(), ex);
        }
        // The declarations of extern blocks use `Foreign` (qualified).
        let uses_foreign = cirkalang_syntax::cextern::expand(&mut m) && name != "Foreign";
        self.errs
            .append(&mut cirkalang_syntax::derive::expand(&mut m));
        let mut imports: Vec<(String, Span)> = m
            .imports
            .iter()
            .map(|i| (i.path.join("."), i.span))
            .collect();
        if prelude && name != "Prelude" && !imports.iter().any(|(n, _)| n == "Prelude") {
            imports.insert(0, ("Prelude".to_string(), Span::new(file, 0, 0)));
        }
        if uses_foreign && !imports.iter().any(|(n, _)| n == "Foreign") {
            imports.push(("Foreign".to_string(), Span::new(file, 0, 0)));
        }
        let effect_mod = cirkalang_syntax::effect::MODULE;
        if uses_effect && !imports.iter().any(|(n, _)| n == effect_mod) {
            imports.push((effect_mod.to_string(), Span::new(file, 0, 0)));
        }
        // Aliases (spec-v0.0.2.md §7.1): one module per alias, and an alias
        // is not the name of a module imported without one.
        let mut aliases: HashMap<String, String> = HashMap::new();
        for i in &m.imports {
            let Some((a, asp)) = &i.alias else { continue };
            let (a, target) = (a.join("."), i.path.join("."));
            let plain = m
                .imports
                .iter()
                .any(|j| j.alias.is_none() && j.path.join(".") == a);
            match aliases.get(&a) {
                Some(t) if *t != target => self.errs.push(
                    Diagnostic::error(format!("`{a}` is the alias of two modules"))
                        .with_code("E1120")
                        .with_label(*asp, format!("already the alias of `{t}`")),
                ),
                _ if plain || a == name => self.errs.push(
                    Diagnostic::error(format!("the alias `{a}` is the name of a module"))
                        .with_code("E1120")
                        .with_label(*asp, "choose another alias"),
                ),
                _ => {
                    aliases.insert(a, target);
                }
            }
        }
        let unqualified: Vec<String> = imports
            .iter()
            .filter(|(n, _)| {
                n == "Prelude" && !m.imports.iter().any(|i| i.path.join(".") == "Prelude")
                    || m.imports
                        .iter()
                        .any(|i| i.alias.is_none() && i.names.is_none() && i.path.join(".") == *n)
            })
            .map(|(n, _)| n.clone())
            .collect();
        let qualified: Vec<String> = imports
            .iter()
            .filter(|(n, _)| {
                n == "Prelude"
                    || (uses_foreign && n == "Foreign")
                    || (uses_effect && n == effect_mod)
                    || m.imports
                        .iter()
                        .any(|i| i.alias.is_none() && i.path.join(".") == *n)
            })
            .map(|(n, _)| n.clone())
            .collect();
        let only: Vec<(String, Vec<(String, Span)>)> = m
            .imports
            .iter()
            .filter_map(|i| Some((i.path.join("."), i.names.clone()?)))
            .collect();
        self.visiting.push(name.clone());
        for (imp, sp) in &imports {
            if self.visiting.contains(imp) {
                let cycle = self.visiting[self.visiting.iter().position(|v| v == imp).unwrap()..]
                    .join(" -> ");
                self.errs.push(
                    Diagnostic::error(format!("import cycle: {cycle} -> {imp}"))
                        .with_code("E1105")
                        .with_label(*sp, "this import closes the cycle"),
                );
                continue;
            }
            let path: Vec<String> = imp.split('.').map(|s| s.to_string()).collect();
            if let Some(why) = loader.forbidden(&path, &name) {
                self.errs.push(
                    Diagnostic::error(why)
                        .with_code("E1119")
                        .with_label(*sp, "add the package to `[dependencies]`"),
                );
                continue;
            }
            if self.loaded.contains_key(imp) {
                continue;
            }
            match loader.load(sm, &path) {
                Some(src) => {
                    if let Some(k) = loader.key(sm, src.file) {
                        if let Some((prev, by)) = self.files.get(&k) {
                            let f = sm.get(src.file).map(|f| f.name.clone()).unwrap_or_default();
                            let d = match self.visiting.iter().position(|v| v == prev) {
                                // The chain of imports returns to a module
                                // that is still being loaded.
                                Some(i) => Diagnostic::error(format!(
                                    "import cycle: {} -> {imp}",
                                    self.visiting[i..].join(" -> ")
                                ))
                                .with_code("E1105")
                                .with_label(*sp, "this import closes the cycle")
                                .with_note(format!(
                                    "module `{imp}` is the file `{f}` of module `{prev}`, \
                                     which is still being loaded"
                                )),
                                // The file is loaded, and under another name.
                                None => Diagnostic::error(format!(
                                    "file `{f}` is already loaded as module `{prev}` and \
                                     cannot also be module `{imp}`"
                                ))
                                .with_code("E1105")
                                .with_label(*sp, "this import reaches that file again")
                                .with_note(match by {
                                    Some(by) => format!(
                                        "the file was first loaded as module `{prev}`, \
                                         imported by `{by}`"
                                    ),
                                    None => format!("the file was first loaded as module `{prev}`"),
                                })
                                .with_help(
                                    "one file is one module: reach it under one name, with \
                                     one source root that contains it",
                                ),
                            };
                            self.errs.push(d);
                            continue;
                        }
                        self.files.insert(k, (imp.clone(), Some(name.clone())));
                    }
                    let (syntax, chooser) = src.syntax.unwrap_or((self.syntax, Chooser::Program));
                    let (sub, errs) =
                        cirkalang_syntax::parse_chosen(syntax, &chooser, src.file, &src.text);
                    self.errs.extend(errs);
                    self.add_module(
                        sm,
                        loader,
                        imp.clone(),
                        src.file,
                        sub,
                        syntax,
                        prelude,
                        Some(*sp),
                    );
                }
                None => {
                    let mut d = Diagnostic::error(format!("module `{imp}` not found"))
                        .with_code("E1104")
                        .with_label(
                            *sp,
                            format!("no file `{}.cirka` in the source roots", path.join("/")),
                        );
                    if let Some(h) = loader.not_found_hint(&path) {
                        d = d.with_help(h);
                    }
                    self.errs.push(d);
                }
            }
        }
        self.visiting.pop();
        self.loaded.insert(
            name.clone(),
            Loaded {
                file,
                ast: m,
                binds_free_names: syntax.binds_free_names(),
                syntax,
                imports: unqualified,
                aliases,
                qualified,
                only,
            },
        );
        self.order.push(name);
    }
}

// ---------------------------------------------------------------------
// Resolution

#[derive(Default)]
struct Table {
    /// Names defined in the module.
    own: HashMap<String, GName>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Fixity {
    assoc: ast::Assoc,
    prec: i32,
}

const DEFAULT_FIXITY: Fixity = Fixity {
    assoc: ast::Assoc::Left,
    prec: 9,
};

/// What becomes of the unbound lower-case names of the type being
/// resolved (a signature, the head of an `impl`).
enum Free {
    /// Legacy modules: they are implicit arguments, collected in the order
    /// of their first use (spec-v0.0.1.md §4.5).
    Bind(Vec<(String, Span)>),
    /// v2 modules (FEAT-0305): they are not declared, an error (E1101)
    /// once per name of the declaration: the names reported so far, with
    /// the index of their diagnostic, which later uses add a label to.
    Report(Site, Vec<(String, usize)>),
}

/// Where a type of a v2 module is: the help for a name that it does not
/// declare shows how to declare it there.
#[derive(Clone)]
enum Site {
    /// The type of a function (a `fn`, the method of a trait, an extern
    /// function): its brackets.
    Fn(String),
    /// A type of its own (a constructor, the sort of `data`, a `prim`):
    /// a binder in front of it.
    Type,
    /// A type expanded from an extern block (a constant, an accessor of a
    /// field), which has no type variables: no help.
    Extern,
    /// The brackets, the constraints or the head of an `impl`: its
    /// brackets.
    Impl,
    /// A field of a constructor written as its fields (`MkBox a b;`) in
    /// the data type `data` with the parameters `params` (FEAT-0306).
    Field { data: String, params: bool },
}

impl Site {
    /// How to declare type variable `x` here.
    fn help(&self, x: &str) -> Option<String> {
        let how = match self {
            Site::Fn(f) => {
                let f = if f.starts_with(|c: char| c.is_alphanumeric() || c == '_') {
                    f.clone()
                } else {
                    format!("({f})")
                };
                format!("declare it: `fn {f}[implicit {x} : Type](…)`")
            }
            Site::Type => {
                format!("declare it in front of the type: `[implicit {x} : Type] -> …`")
            }
            Site::Impl => format!("declare it: `impl[implicit {x} : Type] …`"),
            Site::Field { data, params } => {
                let before = if *params { "…, " } else { "" };
                format!("make it a parameter of the type: `data {data}({before}{x} : Type) …`")
            }
            Site::Extern => return None,
        };
        Some(format!("if `{x}` is a type variable, {how}"))
    }
}

/// The predicate `p` of `ensures (p)` that is not a function of the result
/// (`ensures (result > x)`, v2, FEAT-0306): its first undefined name that
/// is not applied is the result, to name with a binder.
struct EnsuresPred {
    /// Where `p` starts, for the binder to insert.
    at: Span,
    /// The names of `p` that are applied (`isSorted` in `isSorted r`) or
    /// are operators: functions, not the result.
    applied: Vec<Span>,
    /// The name read as the result and the index of its error, once found.
    result: Option<(String, usize)>,
}

struct Resolver<'s> {
    st: &'s State,
    globals: Vec<GlobalInfo>,
    tables: HashMap<String, Table>,
    fixity: HashMap<String, (Fixity, Span)>,
    errs: Vec<Diagnostic>,
    // Per-module state.
    cur: String,
    locals: Vec<String>,
    /// Whether the current module binds the unbound lower-case names of
    /// its types ([`Syntax::binds_free_names`]).
    binds_free: bool,
    /// While a type is resolved: its unbound lower-case names.
    free: Option<Free>,
    fresh: u32,
    /// Per trait: its methods (name, selector).
    traits: HashMap<GName, Vec<(String, GName)>>,
    /// While the predicate of `ensures (p)` that is not a function of the
    /// result is resolved (`ensures (result > x)`, v2, FEAT-0306).
    ensures_pred: Option<EnsuresPred>,
    /// The operators `&` written before their right operand, apart from
    /// their left one (`length &xs`): the `&` of Rust, whose deletion is
    /// exact (FEAT-0306).
    prefix_amps: HashSet<Span>,
    /// [`Options::record_auto_bound`], and what it records.
    record_auto_bound: bool,
    auto_bound: Vec<AutoBound>,
    /// The origin of the declaration being resolved: only those of the
    /// source are recorded.
    origin: ast::Origin,
}

impl<'s> Resolver<'s> {
    /// E1113: a declaration outside the tests uses a name defined only for
    /// tests (it would not exist in normal builds).
    fn check_test_only(&mut self, prog: &Program) {
        for m in &prog.modules {
            let Some(ex) = self.st.test_decls.get(&m.name) else {
                continue;
            };
            for it in &m.items {
                let Item::Def(d) = it else { continue };
                if ex.test_only.contains(&self.globals[d.name.0 as usize].name) {
                    continue;
                }
                let mut uses = Vec::new();
                global_uses(&d.sig, &mut uses);
                for c in &d.clauses {
                    global_uses(&c.rhs, &mut uses);
                }
                for (g, sp) in uses {
                    let gi = &self.globals[g.0 as usize];
                    if gi.module == m.name && ex.test_only.contains(&gi.name) {
                        let name = gi.name.clone();
                        self.errs.push(
                            Diagnostic::error(format!(
                                "`{name}` is defined only for tests"
                            ))
                            .with_code("E1113")
                            .with_label(sp, "used outside the tests here")
                            .with_help(format!(
                                "move `{name}` out of the `tests` block, or this use into a test"
                            )),
                        );
                    }
                }
            }
        }
    }

    /// The tests of the modules in `order`.
    fn tests(&self, order: &[String]) -> Vec<Test> {
        let mut out = Vec::new();
        for m in order {
            let Some(ex) = self.st.test_decls.get(m) else {
                continue;
            };
            for t in &ex.tests {
                if let Some(&g) = self.tables[m].own.get(&t.def) {
                    out.push(Test {
                        module: m.clone(),
                        name: t.name.clone(),
                        def: g,
                        caps: t.caps.clone(),
                        span: t.span,
                    });
                }
            }
        }
        out
    }

    /// Replaces `main` by the test main of the root module, which receives
    /// every capability and gives each test those it asks for
    /// (spec-v0.0.7.md §1.2):
    ///
    /// ```text
    /// main$test : Cap FileSystem -> ... -> Cap Environment -> IO ()
    /// main$test cap$FileSystem ... = do n <- argCount
    ///                if n == 0 then exit 2 else do
    ///                  a <- getArg 0
    ///                  if strEq a "--list" then do { putStrLn "M\tname"; ...; pure () }
    ///                  else if strEq a "0" then test$0 cap$K.. else ... else exit 2
    /// ```
    fn test_main(&mut self, prog: &mut Program, root: &str) {
        let sp = Span::new(self.st.loaded[root].file, 0, 0);
        let prelude = |n: &str| prog.find("Prelude", n);
        let names = [
            "argCount", "getArg", "strEq", "putStrLn", "pure", "exit", "==", "IO",
        ];
        let gs: Vec<Option<GName>> = names.iter().map(|n| prelude(n)).collect();
        let Some(gs) = gs.into_iter().collect::<Option<Vec<GName>>>() else {
            self.errs.push(
                Diagnostic::error("running tests needs the Prelude")
                    .with_code("E1114")
                    .with_label(sp, "the Prelude was not found or not imported"),
            );
            return;
        };
        let [arg_count, get_arg, str_eq, put_str_ln, pure, exit, eq, io] = gs[..] else {
            unreachable!()
        };
        let e = |k: ExprKind| Expr { kind: k, span: sp };
        let g = |n: GName| e(ExprKind::Global(n));
        let app = |f: Expr, args: Vec<Expr>| {
            args.into_iter()
                .fold(f, |f, a| e(ExprKind::App(Box::new(f), Box::new(a))))
        };
        let str_lit = |s: String| e(ExprKind::Lit(Lit::Str(s)));
        let int = |n: u128| e(ExprKind::Lit(Lit::Int(n)));
        let local = |s: &str| e(ExprKind::Local(s.to_string()));
        let io_unit = || app(g(io), vec![e(ExprKind::Unit)]);
        // `(exit 2 : IO ())`: fixes the result type of `exit`.
        let fail = e(ExprKind::Ann(
            Box::new(app(g(exit), vec![int(2)])),
            Box::new(io_unit()),
        ));
        let mut list: Vec<Stmt> = prog
            .tests
            .iter()
            .map(|t| {
                Stmt::Expr(app(
                    g(put_str_ln),
                    vec![str_lit(format!("{}\t{}", t.module, t.name))],
                ))
            })
            .collect();
        list.push(Stmt::Expr(app(g(pure), vec![e(ExprKind::Unit)])));
        // The capabilities, when the Prelude has them (a test that asks
        // for one without them is ill-typed already).
        let caps: Option<(GName, Vec<GName>)> = prelude("Cap").and_then(|c| {
            let ks: Option<Vec<GName>> = CAPABILITIES.iter().map(|k| prelude(k)).collect();
            Some((c, ks?))
        });
        let cap_var = |k: &str| format!("cap${k}");
        let mut run = fail.clone();
        for (i, t) in prog.tests.iter().enumerate().rev() {
            let args = t.caps.iter().map(|k| local(&cap_var(k))).collect();
            run = e(ExprKind::If(
                Box::new(app(g(str_eq), vec![local("a"), str_lit(i.to_string())])),
                Box::new(app(g(t.def), args)),
                Box::new(run),
            ));
        }
        let run = e(ExprKind::If(
            Box::new(app(
                g(str_eq),
                vec![local("a"), str_lit("--list".to_string())],
            )),
            Box::new(e(ExprKind::Do(list))),
            Box::new(run),
        ));
        let body = e(ExprKind::Do(vec![
            Stmt::Bind("n".into(), sp, g(arg_count)),
            Stmt::Expr(e(ExprKind::If(
                Box::new(app(g(eq), vec![local("n"), int(0)])),
                Box::new(fail),
                Box::new(e(ExprKind::Do(vec![
                    Stmt::Bind("a".into(), sp, app(g(get_arg), vec![int(0)])),
                    Stmt::Expr(run),
                ]))),
            ))),
        ]));
        let name = self.declare(root, "main$test", GKind::Def, sp, true);
        let mut sig = io_unit();
        let mut pats = Vec::new();
        if let Some((cap, kinds)) = caps {
            for (k, kg) in CAPABILITIES.iter().zip(kinds).rev() {
                sig = e(ExprKind::Pi {
                    mult: None,
                    implicit: false,
                    name: None,
                    name_span: sp,
                    dom: Box::new(app(g(cap), vec![g(kg)])),
                    cod: Box::new(sig),
                });
                pats.push(Pat {
                    kind: PatKind::Var(cap_var(k)),
                    span: sp,
                });
            }
            pats.reverse();
        }
        let def = Def {
            name,
            sig,
            clauses: vec![Clause {
                pats,
                rhs: body,
                span: sp,
                measure: None,
            }],
            span: sp,
            totality: None,
            trusted: None,
            origin: Origin::Source,
        };
        if let Some(m) = prog.modules.iter_mut().find(|m| m.name == root) {
            m.items.push(Item::Def(def));
        }
        prog.globals = self.globals.clone();
        prog.main = Some(name);
    }

    fn new(st: &'s State) -> Resolver<'s> {
        Resolver {
            st,
            globals: Vec::new(),
            tables: HashMap::new(),
            fixity: HashMap::new(),
            errs: Vec::new(),
            cur: String::new(),
            locals: Vec::new(),
            binds_free: true,
            free: None,
            fresh: 0,
            traits: HashMap::new(),
            ensures_pred: None,
            prefix_amps: HashSet::new(),
            record_auto_bound: false,
            auto_bound: Vec::new(),
            origin: ast::Origin::Source,
        }
    }

    fn declare(
        &mut self,
        module: &str,
        name: &str,
        kind: GKind,
        span: Span,
        private: bool,
    ) -> GName {
        let t = self.tables.entry(module.to_string()).or_default();
        if let Some(&g) = t.own.get(name) {
            let prev = self.globals[g.0 as usize].span;
            self.errs.push(
                Diagnostic::error(format!("`{name}` is defined more than once"))
                    .with_code("E1103")
                    .with_label(span, "redefined here")
                    .with_secondary(prev, "first defined here"),
            );
            return g;
        }
        let g = GName(self.globals.len() as u32);
        self.globals.push(GlobalInfo {
            module: module.to_string(),
            name: name.to_string(),
            kind,
            span,
            private,
        });
        self.tables
            .get_mut(module)
            .unwrap()
            .own
            .insert(name.to_string(), g);
        g
    }

    fn declare_all(&mut self) {
        for name in &self.st.order {
            let m = &self.st.loaded[name].ast;
            self.tables.entry(name.clone()).or_default();
            let mut seen_defs: HashSet<String> = HashSet::new();
            for d in &m.decls {
                match &d.kind {
                    ast::DeclKind::Sig { names, .. } => {
                        for (n, sp) in names {
                            if seen_defs.insert(n.clone()) {
                                self.declare(name, n, GKind::Def, *sp, d.private);
                            } else {
                                self.errs.push(
                                    Diagnostic::error(format!(
                                        "`{n}` has more than one type signature"
                                    ))
                                    .with_code("E1103")
                                    .with_label(*sp, "second signature"),
                                );
                            }
                        }
                    }
                    ast::DeclKind::Clause {
                        name: n, name_span, ..
                    } => {
                        if !seen_defs.contains(n) {
                            self.errs.push(
                                Diagnostic::error(format!("`{n}` has no type signature"))
                                    .with_code("E1107")
                                    .with_label(
                                        *name_span,
                                        "top-level definitions need a signature",
                                    )
                                    .with_help(format!("add `{n} : <type>` before the definition")),
                            );
                            seen_defs.insert(n.clone());
                            self.declare(name, n, GKind::Def, *name_span, d.private);
                        }
                    }
                    ast::DeclKind::Data(dd) => {
                        self.declare(name, &dd.name, GKind::Data, dd.name_span, d.private);
                        for c in &dd.cons {
                            // A `private` constructor of a public type
                            // (spec-v0.0.6.md §2).
                            self.declare(name, &c.name, GKind::Con, c.span, d.private || c.private);
                        }
                    }
                    ast::DeclKind::Prim {
                        name: n, name_span, ..
                    } => {
                        self.declare(name, n, GKind::Prim, *name_span, d.private);
                    }
                    ast::DeclKind::Extern(b) => {
                        for sig in &b.sigs {
                            self.declare(name, &sig.name, GKind::Prim, sig.name_span, d.private);
                        }
                    }
                    ast::DeclKind::Trait(t) => self.declare_trait(name, t, d.private),
                    // Tests and effects are expanded when the module is
                    // loaded; instances are declared when they are resolved.
                    ast::DeclKind::Fixity { .. }
                    | ast::DeclKind::Test { .. }
                    | ast::DeclKind::Tests(_)
                    | ast::DeclKind::Effect(_)
                    | ast::DeclKind::Impl(_)
                    | ast::DeclKind::Export(_) => {}
                }
            }
        }
    }

    fn declare_trait(&mut self, module: &str, t: &ast::TraitDecl, private: bool) {
        let g = self.declare(module, &t.name, GKind::Data, t.name_span, private);
        let con = format!("{}$Dict", t.name);
        self.declare(module, &con, GKind::Con, t.name_span, true);
        for (k, c) in t.context.iter().enumerate() {
            let sel = format!("{}$super{k}", t.name);
            self.declare(module, &sel, GKind::Def, c.span, true);
        }
        let mut methods: Vec<(String, GName)> = Vec::new();
        for it in &t.items {
            if let ast::DeclKind::Sig { names, .. } = &it.kind {
                for (n, sp) in names {
                    let m = self.declare(module, n, GKind::Def, *sp, private);
                    methods.push((n.clone(), m));
                }
            }
        }
        let mut with_default: HashSet<&str> = HashSet::new();
        for it in &t.items {
            let ast::DeclKind::Clause {
                name: n, name_span, ..
            } = &it.kind
            else {
                continue;
            };
            if !methods.iter().any(|(m, _)| m == n) {
                self.errs.push(
                    Diagnostic::error(format!("`{n}` is not a method of trait `{}`", t.name))
                        .with_code("E1115")
                        .with_label(*name_span, "add a signature for it to the trait"),
                );
            } else if with_default.insert(n) {
                let dm = format!("{}$dm${n}", t.name);
                self.declare(module, &dm, GKind::Def, *name_span, true);
            }
        }
        self.traits.insert(g, methods);
    }

    fn collect_fixities(&mut self) {
        for name in &self.st.order {
            for d in &self.st.loaded[name].ast.decls {
                if let ast::DeclKind::Fixity { assoc, prec, ops } = &d.kind {
                    for (op, sp) in ops {
                        let f = Fixity {
                            assoc: *assoc,
                            prec: *prec as i32,
                        };
                        match self.fixity.get(op) {
                            Some((g, prev)) if *g != f => {
                                let prev = *prev;
                                self.errs.push(
                                    Diagnostic::error(format!(
                                        "conflicting fixity declarations for `{op}`"
                                    ))
                                    .with_code("E1110")
                                    .with_label(*sp, "this declaration")
                                    .with_secondary(prev, "conflicts with this one"),
                                );
                            }
                            Some(_) => {}
                            None => {
                                self.fixity.insert(op.clone(), (f, *sp));
                            }
                        }
                    }
                }
            }
        }
    }

    fn fixity_of(&self, name: &str) -> Fixity {
        self.fixity.get(name).map(|x| x.0).unwrap_or(DEFAULT_FIXITY)
    }

    // ---- lookup ----

    fn visible(&self, module: &str, name: &str) -> Option<GName> {
        let g = *self.tables.get(module)?.own.get(name)?;
        if module != self.cur && self.globals[g.0 as usize].private {
            return None;
        }
        Some(g)
    }

    fn lookup_global(&mut self, q: &ast::QName, span: Span) -> Option<GName> {
        if !q.module.is_empty() {
            let mut m = q.module.join(".");
            if let Some(t) = self.st.loaded[&self.cur].aliases.get(&m) {
                m = t.clone();
            }
            // Imported when the qualifier is an alias (`import A.B as C;`
            // then `C.x`, also when the alias is the module's own name,
            // BUG-0192) or the path of a module imported without one;
            // `A.B.y` stays hidden behind the alias.
            let imported = m == self.cur
                || self.st.loaded[&self.cur].qualified.contains(&m)
                || self.st.loaded[&self.cur]
                    .aliases
                    .contains_key(&q.module.join("."));
            if !imported && let Some(g) = self.member_of_type(q) {
                return Some(g);
            }
            if !imported {
                self.errs.push(
                    Diagnostic::error(format!("module `{m}` is not imported"))
                        .with_code("E1101")
                        .with_label(span, format!("add `import {m}`")),
                );
                return None;
            }
            if let Some(g) = self.visible(&m, &q.name) {
                return Some(g);
            }
            let private = self
                .tables
                .get(&m)
                .and_then(|t| t.own.get(&q.name))
                .is_some();
            self.errs.push(
                Diagnostic::error(if private {
                    format!("`{q}` is private")
                } else {
                    format!("`{}` is not defined in module `{m}`", q.name)
                })
                .with_code(if private { "E1106" } else { "E1101" })
                .with_label(
                    span,
                    if private {
                        format!("declared `private` in `{m}`")
                    } else {
                        "unknown name".to_string()
                    },
                ),
            );
            return None;
        }
        if let Some(g) = self.visible(&self.cur.clone(), &q.name) {
            return Some(g);
        }
        let mut found: Vec<GName> = Vec::new();
        let loaded = &self.st.loaded[&self.cur];
        let mods = loaded.imports.iter().chain(
            loaded
                .only
                .iter()
                .filter(|(_, ns)| ns.iter().any(|(n, _)| *n == q.name))
                .map(|(m, _)| m),
        );
        for imp in mods {
            if let Some(g) = self.visible(imp, &q.name)
                && !found.contains(&g)
            {
                found.push(g);
            }
        }
        match found.as_slice() {
            [g] => Some(*g),
            [] => None,
            _ => {
                let mods: Vec<String> = found
                    .iter()
                    .map(|g| self.globals[g.0 as usize].qualified())
                    .collect();
                self.errs.push(
                    Diagnostic::error(format!("`{}` is ambiguous", q.name))
                        .with_code("E1102")
                        .with_label(span, "refers to more than one definition")
                        .with_note(format!("candidates: {}", mods.join(", ")))
                        .with_help("use a qualified name"),
                );
                Some(found[0])
            }
        }
    }

    /// `S.f` / `M.S.f`: a function of the struct, union or enum `S` of an
    /// extern block (spec-v0.0.6.md §1.3), named after the type and defined
    /// in its module, when `S` is not a module.
    fn member_of_type(&self, q: &ast::QName) -> Option<GName> {
        let (tname, prefix) = q.module.split_last()?;
        if !tname.starts_with(|c: char| c.is_uppercase()) {
            return None;
        }
        let ty = if prefix.is_empty() {
            let loaded = &self.st.loaded[&self.cur];
            std::iter::once(&self.cur)
                .chain(loaded.imports.iter())
                .chain(
                    loaded
                        .only
                        .iter()
                        .filter(|(_, ns)| ns.iter().any(|(n, _)| n == tname))
                        .map(|(m, _)| m),
                )
                .find_map(|m| self.visible(m, tname))?
        } else {
            let mut m = prefix.join(".");
            let loaded = &self.st.loaded[&self.cur];
            if let Some(t) = loaded.aliases.get(&m) {
                m = t.clone();
            } else if m != self.cur && !loaded.qualified.contains(&m) {
                return None;
            }
            self.visible(&m, tname)?
        };
        let info = &self.globals[ty.0 as usize];
        if info.kind != GKind::Data {
            return None;
        }
        let module = info.module.clone();
        self.visible(
            &module,
            &cirkalang_syntax::cextern::member_name(&info.name, &q.name),
        )
    }

    /// The module imported without qualification that has `q` as a private
    /// name, such as a `private` constructor (spec-v0.0.6.md §2).
    fn private_owner(&self, q: &ast::QName) -> Option<String> {
        if !q.module.is_empty() {
            return None;
        }
        let loaded = &self.st.loaded[&self.cur];
        loaded
            .imports
            .iter()
            .chain(
                loaded
                    .only
                    .iter()
                    .filter(|(_, ns)| ns.iter().any(|(n, _)| *n == q.name))
                    .map(|(m, _)| m),
            )
            .find(|m| {
                self.tables
                    .get(*m)
                    .and_then(|t| t.own.get(&q.name))
                    .is_some_and(|g| self.globals[g.0 as usize].private)
            })
            .cloned()
    }

    /// E1106 for a private name of an unqualified import: whether `q` is
    /// one.
    fn private_name(&mut self, q: &ast::QName, span: Span) -> bool {
        let Some(m) = self.private_owner(q) else {
            return false;
        };
        self.errs.push(
            Diagnostic::error(format!("`{m}.{}` is private", q.name))
                .with_code("E1106")
                .with_label(span, format!("declared `private` in `{m}`")),
        );
        true
    }

    fn unknown(&mut self, q: &ast::QName, span: Span) {
        if self.private_name(q, span) {
            return;
        }
        let mut d = Diagnostic::error(format!("`{q}` is not defined"))
            .with_code("E1101")
            .with_label(span, "not in scope");
        // `&` is the borrow of Rust only before an operand (`length &xs`):
        // `x & 1` is not, and deleting it there would not fix it.
        if q.module.is_empty() && (q.name != "&" || self.prefix_amps.contains(&span)) {
            d = with_foreign_hint(d, &q.name, span);
        }
        self.errs.push(d);
    }

    /// A lower-case name that a type of a v2 module uses without declaring
    /// it (FEAT-0305): E1101 once per name and declaration, the later uses
    /// as labels, with how to declare it.
    fn undeclared(&mut self, q: &ast::QName, span: Span) {
        if self.private_name(q, span) {
            return;
        }
        let Some(Free::Report(site, seen)) = &self.free else {
            return self.unknown(q, span);
        };
        if let Some(&(_, i)) = seen.iter().find(|(n, _)| *n == q.name) {
            also_used_here(&mut self.errs[i], span);
            // `i32` three times: the edit for each.
            if let Some((_, Some(by))) = hints::foreign_name(&q.name) {
                let d = std::mem::replace(&mut self.errs[i], Diagnostic::error(""));
                self.errs[i] = d.with_suggestion(span, by);
            }
            return;
        }
        // A type expanded twice from the same source (the operations of an
        // effect and the fields of its handlers, the accessors of a field
        // of an extern struct): reported once.
        if self
            .errs
            .iter()
            .any(|d| d.code.as_deref() == Some("E1101") && d.primary_span() == Some(span))
        {
            return;
        }
        // `ensures (result > x)`: the result is named by a binder. Reported
        // once, with the other uses of the name in the predicate as labels.
        if let Some(e) = &mut self.ensures_pred
            && !e.applied.contains(&span)
        {
            match &e.result {
                Some((r, i)) if *r == q.name => {
                    also_used_here(&mut self.errs[*i], span);
                    return;
                }
                Some(_) => {}
                None => {
                    let n = &q.name;
                    e.result = Some((n.clone(), self.errs.len()));
                    self.errs.push(
                        Diagnostic::error(format!("`{n}` is not defined"))
                            .with_code("E1101")
                            .with_label(span, "not in scope")
                            .with_help(format!(
                                "`ensures` names the result with a binder: `ensures ({n} => …)`"
                            ))
                            .with_suggestion(
                                Span::new(e.at.file, e.at.start, e.at.start),
                                format!("{n} => "),
                            ),
                    );
                    return;
                }
            }
        }
        let site_help = site.help(&q.name);
        let mut d = Diagnostic::error(format!("`{}` is not defined", q.name))
            .with_code("E1101")
            .with_label(span, "not in scope");
        if hints::foreign_name(&q.name).is_some() {
            // `i32`: the type it stands for, not a type variable.
            d = with_foreign_hint(d, &q.name, span);
        } else {
            if let Some(t) = self.similar_type(&q.name) {
                d = d.with_help(format!("did you mean `{t}`?"));
            }
            if let Some(h) = site_help {
                d = d.with_help(h);
            }
        }
        let i = self.errs.len();
        self.errs.push(d);
        if let Some(Free::Report(_, seen)) = &mut self.free {
            seen.push((q.name.clone(), i));
        }
    }

    /// The type in scope whose name is `n` but for case (`Nat` for `nat`),
    /// if there is one and only one and `n` has two characters or more.
    fn similar_type(&self, n: &str) -> Option<String> {
        if n.chars().count() < 2 {
            return None;
        }
        let is_type = |g: GName| {
            let info = &self.globals[g.0 as usize];
            matches!(info.kind, GKind::Data | GKind::Prim)
                && info.name.starts_with(|c: char| c.is_uppercase())
                && info.name.eq_ignore_ascii_case(n)
        };
        let loaded = &self.st.loaded[&self.cur];
        let mut found: Vec<GName> = Vec::new();
        let mut add = |g: Option<GName>| {
            if let Some(g) = g.filter(|g| is_type(*g))
                && !found.contains(&g)
            {
                found.push(g);
            }
        };
        for m in std::iter::once(&self.cur).chain(&loaded.imports) {
            let Some(t) = self.tables.get(m) else {
                continue;
            };
            for name in t.own.keys() {
                if name.eq_ignore_ascii_case(n) {
                    add(self.visible(m, name));
                }
            }
        }
        for (m, ns) in &loaded.only {
            for (name, _) in ns {
                if name.eq_ignore_ascii_case(n) {
                    add(self.visible(m, name));
                }
            }
        }
        match found[..] {
            [g] => Some(self.globals[g.0 as usize].name.clone()),
            _ => None,
        }
    }

    fn resolve_name(&mut self, q: &ast::QName, span: Span) -> ExprKind {
        if q.module.is_empty() && self.locals.iter().rev().any(|l| *l == q.name) {
            return ExprKind::Local(q.name.clone());
        }
        let before = self.errs.len();
        match self.lookup_global(q, span) {
            Some(g) => ExprKind::Global(g),
            None => {
                if self.errs.len() == before {
                    let lower = q.module.is_empty()
                        && q.name.starts_with(|c: char| c.is_lowercase() || c == '_');
                    match &mut self.free {
                        Some(Free::Bind(bound)) if lower => {
                            if !bound.iter().any(|(n, _)| *n == q.name) {
                                bound.push((q.name.clone(), span));
                            }
                            return ExprKind::Local(q.name.clone());
                        }
                        Some(Free::Report(..)) if lower => self.undeclared(q, span),
                        _ => self.unknown(q, span),
                    }
                }
                ExprKind::Wildcard
            }
        }
    }

    /// `xs => body` (an expression at `span`): the lambda `\\xs => body`,
    /// reported once (E1101 for the first name).
    fn lambda_without_backslash(
        &mut self,
        xs: Vec<(String, Span)>,
        body: &ast::Expr,
        span: Span,
    ) -> Expr {
        let shown = xs
            .iter()
            .map(|(x, _)| x.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let (first, at) = (&xs[0].0, xs[0].1);
        let mut d = Diagnostic::error(format!("`{first}` is not defined"))
            .with_code("E1101")
            .with_label(at, "not in scope")
            .with_help(format!("a lambda starts with `\\`: `\\{shown} => …`"));
        // `x => e`: the `\\` goes before `x`. (`(x, y) => e` also drops
        // its parentheses, whose end is not known here.)
        if xs.len() == 1 && (at.end - at.start) as usize == first.len() {
            d = d.with_suggestion(Span::new(at.file, at.start, at.start), "\\");
        }
        self.errs.push(d);
        let base = self.locals.len();
        self.locals.extend(xs.iter().map(|(x, _)| x.clone()));
        let body = self.expr(body);
        self.locals.truncate(base);
        let bs = xs
            .into_iter()
            .map(|(x, sp)| LamBinder {
                name: Some(x),
                span: sp,
                mult: None,
                ty: None,
            })
            .collect();
        Expr {
            kind: ExprKind::Lam(bs, Box::new(body)),
            span,
        }
    }

    /// `x` or `(x, y)`, bare lower-case names that are all undefined: the
    /// binders of a lambda written without `\\`.
    fn lambda_names(&mut self, e: &ast::Expr) -> Option<Vec<(String, Span)>> {
        let one = |r: &mut Self, e: &ast::Expr| match &e.kind {
            ast::ExprKind::Var(q)
                if q.module.is_empty()
                    && q.name.starts_with(|c: char| c.is_lowercase() || c == '_')
                    && !r.locals.contains(&q.name) =>
            {
                let before = r.errs.len();
                let g = r.lookup_global(q, e.span);
                r.errs.truncate(before);
                g.is_none().then(|| (q.name.clone(), e.span))
            }
            _ => None,
        };
        match &e.kind {
            ast::ExprKind::Tuple(es) => es.iter().map(|x| one(self, x)).collect(),
            _ => one(self, e).map(|x| vec![x]),
        }
    }

    /// A name no source name is: it has a `$`. (The elaborator knows the
    /// value of `p <- e` in a `do` block by its name `bind$N`.)
    fn fresh_name(&mut self, base: &str) -> String {
        self.fresh += 1;
        format!("{base}${}", self.fresh)
    }

    // ---- modules ----

    fn module(&mut self, name: &str) -> Module {
        self.cur = name.to_string();
        self.binds_free = self.st.loaded[name].binds_free_names;
        // The names of import lists exist and are public.
        for (m, ns) in self.st.loaded[name].only.clone() {
            if !self.tables.contains_key(&m) {
                continue;
            }
            for (n, sp) in ns {
                if self.visible(&m, &n).is_none() {
                    let private = self.tables[&m].own.contains_key(&n);
                    self.errs.push(
                        Diagnostic::error(if private {
                            format!("`{m}.{n}` is private")
                        } else {
                            format!("`{n}` is not defined in module `{m}`")
                        })
                        .with_code(if private { "E1106" } else { "E1101" })
                        .with_label(sp, "cannot be imported"),
                    );
                }
            }
        }
        let loaded = &self.st.loaded[name];
        let mut items = Vec::new();
        // Group clauses with their signature.
        let mut defs: Vec<Def> = Vec::new();
        let mut def_index: HashMap<String, usize> = HashMap::new();
        let mut impls = 0;
        let mut exports = Vec::new();
        let decls = loaded.ast.decls.clone();
        for d in &decls {
            self.origin = d.origin;
            match &d.kind {
                ast::DeclKind::Sig {
                    names,
                    ty,
                    totality,
                    trusted,
                } => {
                    let site = match (d.origin, names.first()) {
                        (ast::Origin::Source, Some((n, _))) => Site::Fn(n.clone()),
                        _ => Site::Extern,
                    };
                    let of = names.first().map(|(n, _)| self.tables[name].own[n]);
                    let sig = self.signature(ty, site, of);
                    for (n, sp) in names {
                        let g = self.tables[name].own[n];
                        if def_index.contains_key(n) {
                            continue;
                        }
                        def_index.insert(n.clone(), defs.len());
                        defs.push(Def {
                            name: g,
                            sig: sig.clone(),
                            clauses: Vec::new(),
                            span: *sp,
                            totality: *totality,
                            trusted: *trusted,
                            origin: d.origin,
                        });
                    }
                }
                ast::DeclKind::Clause {
                    name: n,
                    pats,
                    rhs,
                    measure,
                    ..
                } => {
                    let c = self.clause(pats, rhs, measure.as_ref(), d.span);
                    match def_index.get(n) {
                        Some(&i) => defs[i].clauses.push(c),
                        None => {
                            // Missing signature (already reported).
                            let g = self.tables[name].own[n];
                            def_index.insert(n.clone(), defs.len());
                            defs.push(Def {
                                name: g,
                                sig: Expr {
                                    kind: ExprKind::Wildcard,
                                    span: d.span,
                                },
                                clauses: vec![c],
                                span: d.span,
                                totality: None,
                                trusted: None,
                                origin: d.origin,
                            });
                        }
                    }
                }
                ast::DeclKind::Data(dd) => {
                    let mut data = self.data(dd, d.span);
                    data.origin = d.origin;
                    items.push(Item::Data(data));
                }
                ast::DeclKind::Prim { name: n, ty, .. } => {
                    let g = self.tables[name].own[n];
                    let t = self.signature(ty, Site::Type, Some(g));
                    items.push(Item::Prim(g, t));
                }
                ast::DeclKind::Extern(b) => {
                    for sig in &b.sigs {
                        let g = self.tables[name].own[&sig.name];
                        let t = self.signature(&sig.ty, Site::Fn(sig.name.clone()), Some(g));
                        items.push(Item::Extern(ExternFn {
                            name: g,
                            ty: t,
                            abi: b.abi,
                            symbol: sig.symbol.clone(),
                            variadic: sig.variadic,
                            links: b.links.iter().map(|l| l.0.clone()).collect(),
                        }));
                    }
                    for it in &b.items {
                        if let Some(r) = self.c_record(name, it) {
                            items.push(Item::CRecord(r));
                        }
                    }
                }
                ast::DeclKind::Trait(t) => {
                    let (data, tr) = self.trait_(t, d.span);
                    items.push(Item::Data(data));
                    items.push(Item::Trait(tr));
                }
                ast::DeclKind::Impl(i) => {
                    let k = impls;
                    impls += 1;
                    if let Some(mut it) = self.impl_(i, k, d.span) {
                        it.origin = d.origin;
                        items.push(Item::Impl(it));
                    }
                }
                ast::DeclKind::Export(e) => {
                    if let Some(x) = self.export(name, e, d.span) {
                        exports.push(x);
                    }
                }
                // Tests and effects are expanded when the module is loaded.
                ast::DeclKind::Fixity { .. }
                | ast::DeclKind::Test { .. }
                | ast::DeclKind::Tests(_)
                | ast::DeclKind::Effect(_) => {}
            }
        }
        for d in defs {
            if d.clauses.is_empty() {
                let n = self.globals[d.name.0 as usize].name.clone();
                self.errs.push(
                    Diagnostic::error(format!("`{n}` has a signature but no definition"))
                        .with_code("E1107")
                        .with_label(d.span, "add equations for this name"),
                );
            }
            items.push(Item::Def(d));
        }
        Module {
            name: name.to_string(),
            file: loaded.file,
            items,
            exports,
            syntax: loaded.syntax,
        }
    }

    /// The export `e` of module `name` (spec-v0.1.1.md §1): its symbol is a
    /// C identifier that neither the runtime nor C reserves, and not a name
    /// of the C library or of the generated code (`c_names`, E1274). The
    /// types are checked by the elaborator, the symbols of the whole
    /// program by the elaborator (`check_exports`).
    fn export(&mut self, name: &str, e: &ast::ExportDecl, span: Span) -> Option<Export> {
        // The parser puts the export before its function.
        let def = *self.tables[name].own.get(&e.name)?;
        let sym = e.symbol();
        let sp = e.symbol_span();
        let c_ident = sym
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && sym.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        let why = if !c_ident {
            Some((
                format!("`{sym}` is not the name of a C symbol"),
                "a C identifier: letters, digits and `_`, not starting with a digit",
            ))
        } else if sym.starts_with("cirka_") {
            Some((
                format!("the symbol `{sym}` is reserved for the runtime"),
                "symbols starting with `cirka_` belong to the Cirka runtime",
            ))
        } else if sym == "main" {
            Some((
                "the symbol `main` cannot be exported".to_string(),
                "it is the entry of a C program (and of a Cirka executable)",
            ))
        } else if sym.starts_with('_') {
            Some((
                format!("the symbol `{sym}` is reserved by C"),
                "C reserves the identifiers starting with `_` at file scope (C11 §7.1.3)",
            ))
        } else {
            c_names::reserved(sym).map(|what| {
                (
                    format!("the symbol `{sym}` is {what}"),
                    "an exported function would replace it for the whole program, also for the C \
                     library and the runtime",
                )
            })
        };
        if let Some((msg, note)) = why {
            self.errs.push(
                Diagnostic::error(msg)
                    .with_code("E1274")
                    .with_label(sp, "the C symbol of this export")
                    .with_note(note)
                    .with_help("give another symbol with `export \"C\" = \"symbol\" fn …`"),
            );
            return None;
        }
        Some(Export {
            def,
            symbol: sym.to_string(),
            symbol_span: sp,
            span,
        })
    }

    /// A type signature, at `site`, of the global `of`. In a legacy
    /// module, unbound lower-case names become implicit arguments
    /// `{x : _}` (multiplicity 0) in front; in a v2 module, they are
    /// reported (E1101).
    fn signature(&mut self, ty: &ast::Expr, site: Site, of: Option<GName>) -> Expr {
        if !self.binds_free {
            let saved = self.free.replace(Free::Report(site, Vec::new()));
            let t = self.expr(ty);
            self.free = saved;
            return t;
        }
        let saved = self.free.replace(Free::Bind(Vec::new()));
        let t = self.expr(ty);
        let bound = match std::mem::replace(&mut self.free, saved) {
            Some(Free::Bind(bound)) => bound,
            _ => Vec::new(),
        };
        self.record(ty.span, AutoBoundSite::Signature, of, &bound);
        bound.into_iter().rev().fold(t, |acc, (n, sp)| Expr {
            span: acc.span,
            kind: ExprKind::Pi {
                mult: Some(Mult::Zero),
                implicit: true,
                name: Some(n),
                name_span: sp,
                dom: Box::new(Expr {
                    kind: ExprKind::Wildcard,
                    span: sp,
                }),
                cod: Box::new(acc),
            },
        })
    }

    /// Records the names `names` that the type at `site` binds implicitly
    /// ([`Options::record_auto_bound`]), for a declaration of the source.
    fn record(
        &mut self,
        site: Span,
        kind: AutoBoundSite,
        global: Option<GName>,
        names: &[(String, Span)],
    ) {
        if self.record_auto_bound && self.origin == ast::Origin::Source && !names.is_empty() {
            self.auto_bound.push(AutoBound {
                site,
                kind,
                global,
                names: names.to_vec(),
            });
        }
    }

    fn data(&mut self, dd: &ast::DataDecl, span: Span) -> Data {
        let name = self.tables[&self.cur].own[&dd.name];
        let mut params = Vec::new();
        let base = self.locals.len();
        for p in &dd.params {
            let ty = p.ty.as_ref().map(|t| self.expr(t));
            for (n, sp) in &p.names {
                params.push(Param {
                    mult: p.mult,
                    name: n.clone(),
                    span: *sp,
                    ty: ty.clone(),
                });
                self.locals.push(n.clone());
            }
        }
        let sig = dd
            .sig
            .as_ref()
            .map(|t| self.signature(t, Site::Type, Some(name)));
        let field = Site::Field {
            data: dd.name.clone(),
            params: !dd.params.is_empty(),
        };
        let mut cons = Vec::new();
        for c in &dd.cons {
            let g = self.tables[&self.cur].own[&c.name];
            let body = match &c.body {
                // The type that the v2 parser makes of `C a b;` (FEAT-0306).
                ast::ConBody::Sig(t) if c.from_fields => {
                    ConBody::Sig(self.signature(t, field.clone(), Some(g)))
                }
                ast::ConBody::Sig(t) => ConBody::Sig(self.signature(t, Site::Type, Some(g))),
                ast::ConBody::Fields(fs) if !self.binds_free => {
                    let saved = self.free.replace(Free::Report(field.clone(), Vec::new()));
                    let fs = fs.iter().map(|f| self.expr(f)).collect();
                    self.free = saved;
                    ConBody::Fields(fs)
                }
                ast::ConBody::Fields(fs) => {
                    ConBody::Fields(fs.iter().map(|f| self.expr(f)).collect())
                }
            };
            cons.push(Con {
                name: g,
                span: c.span,
                body,
            });
        }
        self.locals.truncate(base);
        Data {
            name,
            params,
            sig,
            cons,
            short: dd.short,
            span,
            origin: Origin::Source,
        }
    }

    /// A trait as its dictionary data type plus what elaboration generates.
    fn trait_(&mut self, t: &ast::TraitDecl, span: Span) -> (Data, Trait) {
        let own = |r: &Self, n: &str| r.tables[&r.cur].own[n];
        let name = own(self, &t.name);
        let dict_con = own(self, &format!("{}$Dict", t.name));
        let base = self.locals.len();
        let mut params = Vec::new();
        let mut pnames = Vec::new();
        for p in &t.params {
            let ty = p.ty.as_ref().map(|x| self.expr(x));
            for (n, sp) in &p.names {
                params.push(Param {
                    mult: Some(Mult::Zero),
                    name: n.clone(),
                    span: *sp,
                    ty: ty.clone(),
                });
                pnames.push(n.clone());
                self.locals.push(n.clone());
            }
        }
        let mut fields: Vec<Expr> = Vec::new();
        let mut supers = Vec::new();
        for (k, c) in t.context.iter().enumerate() {
            fields.push(self.expr(c));
            supers.push(own(self, &format!("{}$super{k}", t.name)));
        }
        let mut methods: Vec<TraitMethod> = Vec::new();
        for it in &t.items {
            if let ast::DeclKind::Sig { names, ty, .. } = &it.kind {
                let site = names
                    .first()
                    .map_or(Site::Type, |(n, _)| Site::Fn(n.clone()));
                let sig = self.signature(ty, site, None);
                for (n, sp) in names {
                    fields.push(sig.clone());
                    methods.push(TraitMethod {
                        name: own(self, n),
                        default: None,
                        span: *sp,
                    });
                }
            }
        }
        for it in &t.items {
            let ast::DeclKind::Clause {
                name: n,
                pats,
                rhs,
                measure,
                ..
            } = &it.kind
            else {
                continue;
            };
            self.no_measure(measure.as_ref());
            let g = self.tables[&self.cur].own.get(n).copied();
            let Some(m) = methods.iter_mut().find(|m| Some(m.name) == g) else {
                continue; // reported by `declare_trait`
            };
            let dm = self.tables[&self.cur].own[&format!("{}$dm${n}", t.name)];
            let c = self.clause(pats, rhs, None, it.span);
            m.default.get_or_insert((dm, Vec::new())).1.push(c);
        }
        self.locals.truncate(base);
        // `Name$Dict : field1 -> ... -> Name params`.
        let e = |kind| Expr { kind, span };
        let mut sig = pnames.iter().fold(e(ExprKind::Global(name)), |f, p| {
            e(ExprKind::App(
                Box::new(f),
                Box::new(e(ExprKind::Local(p.clone()))),
            ))
        });
        for f in fields.into_iter().rev() {
            sig = Expr {
                span: f.span,
                kind: ExprKind::Pi {
                    mult: Some(Mult::Many),
                    implicit: false,
                    name: None,
                    name_span: f.span,
                    dom: Box::new(f),
                    cod: Box::new(sig),
                },
            };
        }
        let data = Data {
            name,
            params,
            sig: None,
            cons: vec![Con {
                name: dict_con,
                span: t.name_span,
                body: ConBody::Sig(sig),
            }],
            short: false,
            span,
            origin: Origin::Source,
        };
        let tr = Trait {
            name,
            dict_con,
            params: pnames,
            supers,
            methods,
            span,
        };
        (data, tr)
    }

    /// The names generated for a struct or union of an extern block
    /// (`cirkalang_syntax::cextern`).
    fn c_record(&self, module: &str, it: &ast::ExternItem) -> Option<CRecord> {
        use cirkalang_syntax::cextern;
        let ast::ExternItemKind::Record {
            union,
            packed,
            fields,
        } = &it.kind
        else {
            return None;
        };
        let own = &self.tables.get(module)?.own;
        let members = if *union {
            fields
                .iter()
                .map(|f| own.get(&cextern::member_name(&it.name, &f.name)).copied())
                .collect::<Option<Vec<GName>>>()?
        } else {
            Vec::new()
        };
        Some(CRecord {
            data: *own.get(&it.name)?,
            union: *union,
            packed: *packed,
            peek: *own.get(&cextern::peek_name(&it.name))?,
            poke: *own.get(&cextern::poke_name(&it.name))?,
            members,
            fields: fields.iter().map(|f| (f.name.clone(), f.span)).collect(),
            span: it.span,
        })
    }

    fn impl_(&mut self, i: &ast::ImplDecl, k: usize, span: Span) -> Option<Impl> {
        let (vars, head, context) = if self.binds_free {
            self.impl_head_legacy(i)
        } else {
            self.impl_head_v2(i)
        };
        let mut h = &head;
        while let ExprKind::App(f, _) = &h.kind {
            h = f;
        }
        let tr = match h.kind {
            ExprKind::Global(g) if self.traits.contains_key(&g) => g,
            _ => {
                if !matches!(h.kind, ExprKind::Wildcard) {
                    self.errs.push(
                        Diagnostic::error("the head of an `impl` must be a trait")
                            .with_code("E1115")
                            .with_label(h.span, "not a trait"),
                    );
                }
                return None;
            }
        };
        let tname = self.globals[tr.0 as usize].name.clone();
        let cur = self.cur.clone();
        let name = self.declare(&cur, &format!("impl${tname}${k}"), GKind::Def, span, true);
        let trait_methods = self.traits[&tr].clone();
        let base = self.locals.len();
        self.locals.extend(vars.iter().map(|v| v.name.clone()));
        let mut methods: Vec<ImplMethod> = trait_methods
            .iter()
            .map(|(n, m)| ImplMethod {
                method: *m,
                def: self.declare(
                    &cur,
                    &format!("impl${tname}${k}${n}"),
                    GKind::Def,
                    span,
                    true,
                ),
                clauses: Vec::new(),
            })
            .collect();
        for it in &i.items {
            let ast::DeclKind::Clause {
                name: n,
                name_span,
                pats,
                rhs,
                measure,
            } = &it.kind
            else {
                continue;
            };
            self.no_measure(measure.as_ref());
            match trait_methods.iter().position(|(m, _)| m == n) {
                Some(j) => {
                    let c = self.clause(pats, rhs, None, it.span);
                    methods[j].clauses.push(c);
                }
                None => self.errs.push(
                    Diagnostic::error(format!("`{n}` is not a method of trait `{tname}`"))
                        .with_code("E1115")
                        .with_label(*name_span, "defined in this `impl`"),
                ),
            }
        }
        self.locals.truncate(base);
        Some(Impl {
            name,
            vars,
            context,
            head,
            trait_: tr,
            methods,
            span,
            origin: Origin::Source,
        })
    }

    /// The variables, head and context of an `impl` of a legacy module:
    /// the sorts do not see the variables, and the other lower-case names
    /// of the head and the context are variables too, after the declared
    /// ones (spec-v0.0.3.md §2.4). A declared variable is only a name that
    /// is not found otherwise, except those of a derived instance (with no
    /// sort), which are the parameters of the type even if a global has
    /// the same name (`data Box id = MkBox id deriving (Show)`), as in the
    /// v2 syntax and in the operations of an `effect` (FEAT-0305).
    fn impl_head_legacy(&mut self, i: &ast::ImplDecl) -> (Vec<ImplVar>, Expr, Vec<Expr>) {
        let kinds: Vec<Option<Expr>> = i
            .binders
            .iter()
            .map(|b| b.kind.as_ref().map(|k| self.expr(k)))
            .collect();
        let declared: Vec<(String, Span)> =
            i.binders.iter().map(|b| (b.name.clone(), b.span)).collect();
        let saved = self.free.replace(Free::Bind(declared));
        let base = self.locals.len();
        self.locals.extend(
            i.binders
                .iter()
                .filter(|b| b.kind.is_none())
                .map(|b| b.name.clone()),
        );
        let head = self.expr(&i.head);
        let context: Vec<Expr> = i.context.iter().map(|c| self.expr(c)).collect();
        self.locals.truncate(base);
        let names = match std::mem::replace(&mut self.free, saved) {
            Some(Free::Bind(names)) => names,
            _ => Vec::new(),
        };
        let declared = i.binders.len().min(names.len());
        self.record(
            i.head.span,
            AutoBoundSite::ImplHead,
            None,
            &names[declared..],
        );
        // The declared variables come first, in order.
        let mut kinds = kinds.into_iter();
        let mut mults = i.binders.iter().map(|b| b.mult);
        let vars = names
            .into_iter()
            .map(|(name, span)| ImplVar {
                name,
                span,
                kind: kinds.next().flatten(),
                mult: mults.next().flatten(),
            })
            .collect();
        (vars, head, context)
    }

    /// The variables, head and context of an `impl` of a v2 module
    /// (FEAT-0305): each declared variable is in scope in the later sorts,
    /// the constraints and the head, which use no other variables (E1101).
    /// An `implicit` variable has multiplicity 0, as an implicit parameter
    /// of a function has; one that the methods use at run time is declared
    /// `many` (open item 19 of 12-cirkalang.md §9.1). The AST keeps no
    /// multiplicity for `implicit`, so that `cirka fmt` writes it back.
    /// The variables of a derived instance (without sorts) are 0 too, as
    /// in the legacy syntax.
    fn impl_head_v2(&mut self, i: &ast::ImplDecl) -> (Vec<ImplVar>, Expr, Vec<Expr>) {
        let saved = self.free.replace(Free::Report(Site::Impl, Vec::new()));
        let base = self.locals.len();
        let mut vars = Vec::new();
        for b in &i.binders {
            let kind = b.kind.as_ref().map(|k| self.expr(k));
            self.locals.push(b.name.clone());
            let mult = match kind {
                Some(_) => Some(b.mult.unwrap_or(Mult::Zero)),
                None => b.mult,
            };
            vars.push(ImplVar {
                name: b.name.clone(),
                span: b.span,
                kind,
                mult,
            });
        }
        // In the order of the source: the brackets, then the head.
        let context: Vec<Expr> = i.context.iter().map(|c| self.expr(c)).collect();
        let head = self.expr(&i.head);
        self.locals.truncate(base);
        self.free = saved;
        (vars, head, context)
    }

    fn clause(
        &mut self,
        pats: &[ast::Pat],
        rhs: &ast::Expr,
        measure: Option<&ast::Expr>,
        span: Span,
    ) -> Clause {
        let base = self.locals.len();
        let mut bound = Vec::new();
        let pats: Vec<Pat> = pats.iter().map(|p| self.pat(p, &mut bound)).collect();
        self.locals.extend(bound);
        let rhs = self.expr(rhs);
        let measure = measure.map(|m| self.expr(m));
        self.locals.truncate(base);
        Clause {
            pats,
            rhs,
            span,
            measure,
        }
    }

    /// Measures are only given to top-level functions.
    fn no_measure(&mut self, m: Option<&ast::Expr>) {
        if let Some(m) = m {
            self.errs.push(
                Diagnostic::error("`decreasing` is only supported on top-level functions")
                    .with_code("E1004")
                    .with_label(m.span, "methods cannot have a measure in this version"),
            );
        }
    }

    // ---- patterns ----

    fn pat(&mut self, p: &ast::Pat, bound: &mut Vec<String>) -> Pat {
        let kind = match &p.kind {
            ast::PatKind::Var(x) => {
                if bound.contains(x) {
                    self.errs.push(
                        Diagnostic::error(format!(
                            "`{x}` is bound more than once in the same pattern"
                        ))
                        .with_code("E1109")
                        .with_label(p.span, "rename one of the occurrences"),
                    );
                }
                bound.push(x.clone());
                PatKind::Var(x.clone())
            }
            ast::PatKind::Wild => PatKind::Wild,
            ast::PatKind::Con(q, args) => match self.con_ref(q, p.span) {
                Some(g) => PatKind::Con(g, args.iter().map(|a| self.pat(a, bound)).collect()),
                None => {
                    // The variables are still bound: no errors about their
                    // uses follow the one about the constructor.
                    for a in args {
                        self.pat(a, bound);
                    }
                    PatKind::Wild
                }
            },
            ast::PatKind::Lit(l, neg) => PatKind::Lit(l.clone(), *neg),
            ast::PatKind::Unit => PatKind::Unit,
            ast::PatKind::Tuple(ps) => {
                PatKind::Tuple(ps.iter().map(|a| self.pat(a, bound)).collect())
            }
            ast::PatKind::List(ps) => {
                PatKind::List(ps.iter().map(|a| self.pat(a, bound)).collect())
            }
            ast::PatKind::OpSeq(ps, ops) => {
                let ps: Vec<Pat> = ps.iter().map(|a| self.pat(a, bound)).collect();
                return self.assoc_pats(ps, ops, p.span);
            }
        };
        Pat { kind, span: p.span }
    }

    fn con_ref(&mut self, q: &ast::QName, span: Span) -> Option<GName> {
        let before = self.errs.len();
        match self.lookup_global(q, span) {
            Some(g) if self.globals[g.0 as usize].kind == GKind::Con => Some(g),
            Some(_) => {
                self.errs.push(
                    Diagnostic::error(format!("`{q}` is not a constructor"))
                        .with_code("E1108")
                        .with_label(span, "only constructors can be matched"),
                );
                None
            }
            None => {
                if self.errs.len() == before {
                    self.unknown(q, span);
                }
                None
            }
        }
    }

    /// Associates `p1 op p2 op p3` by fixity (constructor operators).
    fn assoc_pats(&mut self, ps: Vec<Pat>, ops: &[ast::OpRef], span: Span) -> Pat {
        let mut items: Vec<Either<Pat, (ast::OpRef, Fixity)>> = Vec::new();
        for (i, p) in ps.into_iter().enumerate() {
            if i > 0 {
                let o = ops[i - 1].clone();
                let f = self.fixity_of(&o.name.name);
                items.push(Either::R((o, f)));
            }
            items.push(Either::L(p));
        }
        let mut it = items.into_iter().peekable();
        match self.assoc(
            &mut it,
            -1,
            ast::Assoc::None,
            None,
            span,
            &mut |r: &mut Self, o: &ast::OpRef, l: Pat, rr: Pat| {
                let sp = l.span.to(rr.span);
                match r.con_ref(&o.name, o.span) {
                    Some(g) => Pat {
                        kind: PatKind::Con(g, vec![l, rr]),
                        span: sp,
                    },
                    None => Pat {
                        kind: PatKind::Wild,
                        span: sp,
                    },
                }
            },
        ) {
            Some(p) => p,
            None => Pat {
                kind: PatKind::Wild,
                span,
            },
        }
    }

    /// Haskell 2010 §10.6 operator resolution over a token stream.
    #[allow(clippy::too_many_arguments)]
    fn assoc<T, I: Iterator<Item = Either<T, (ast::OpRef, Fixity)>>>(
        &mut self,
        it: &mut std::iter::Peekable<I>,
        prec1: i32,
        assoc1: ast::Assoc,
        neg: Option<&mut dyn FnMut(&mut Self, T) -> T>,
        span: Span,
        mk: &mut dyn FnMut(&mut Self, &ast::OpRef, T, T) -> T,
    ) -> Option<T> {
        let _ = neg;
        let first = match it.next()? {
            Either::L(x) => x,
            Either::R(_) => return None,
        };
        self.assoc_rest(it, prec1, assoc1, first, span, mk)
    }

    fn assoc_rest<T, I: Iterator<Item = Either<T, (ast::OpRef, Fixity)>>>(
        &mut self,
        it: &mut std::iter::Peekable<I>,
        prec1: i32,
        assoc1: ast::Assoc,
        mut lhs: T,
        _span: Span,
        mk: &mut dyn FnMut(&mut Self, &ast::OpRef, T, T) -> T,
    ) -> Option<T> {
        loop {
            let (op2, f2) = match it.peek() {
                Some(Either::R((o, f))) => (o.clone(), *f),
                _ => return Some(lhs),
            };
            if prec1 == f2.prec && (assoc1 != f2.assoc || assoc1 == ast::Assoc::None) {
                self.errs.push(
                    Diagnostic::error(format!("cannot mix operators with the same precedence {} but different associativity", f2.prec))
                        .with_code("E1111")
                        .with_label(op2.span, "add parentheses"),
                );
                return None;
            }
            if prec1 > f2.prec || (prec1 == f2.prec && assoc1 == ast::Assoc::Left) {
                return Some(lhs);
            }
            it.next();
            let rhs_first = match it.next()? {
                Either::L(x) => x,
                Either::R(_) => return None,
            };
            let rhs = self.assoc_rest(it, f2.prec, f2.assoc, rhs_first, _span, mk)?;
            lhs = mk(self, &op2, lhs, rhs);
        }
    }

    // ---- expressions ----

    fn alts(&mut self, alts: &[ast::Alt]) -> Vec<Alt> {
        alts.iter()
            .map(|a| {
                let base = self.locals.len();
                let mut bound = Vec::new();
                let pat = self.pat(&a.pat, &mut bound);
                self.locals.extend(bound);
                let rhs = self.expr(&a.rhs);
                self.locals.truncate(base);
                Alt { pat, rhs }
            })
            .collect()
    }

    fn expr(&mut self, e: &ast::Expr) -> Expr {
        let span = e.span;
        let kind = match &e.kind {
            ast::ExprKind::Var(q) => self.resolve_name(q, span),
            ast::ExprKind::Lit(l) => ExprKind::Lit(l.clone()),
            ast::ExprKind::Hole(h) => ExprKind::Hole(h.clone()),
            ast::ExprKind::Wildcard => ExprKind::Wildcard,
            ast::ExprKind::Type => ExprKind::Type,
            ast::ExprKind::LType => ExprKind::LType,
            ast::ExprKind::Unit => ExprKind::Unit,
            ast::ExprKind::App(f, a) => {
                if let (Some(e), ast::ExprKind::Var(_)) = (&mut self.ensures_pred, &f.kind) {
                    e.applied.push(f.span);
                }
                ExprKind::App(Box::new(self.expr(f)), Box::new(self.expr(a)))
            }
            ast::ExprKind::Lam(bs, body) => {
                let base = self.locals.len();
                let mut out = Vec::new();
                for b in bs {
                    let ty = b.ty.as_ref().map(|t| self.expr(t));
                    if let Some(n) = &b.name {
                        self.locals.push(n.clone());
                    }
                    out.push(LamBinder {
                        name: b.name.clone(),
                        span: b.span,
                        mult: b.mult,
                        ty,
                    });
                }
                let body = self.expr(body);
                self.locals.truncate(base);
                ExprKind::Lam(out, Box::new(body))
            }
            ast::ExprKind::Let(bs, body) => {
                let base = self.locals.len();
                let bs = self.let_binds(bs);
                let body = self.expr(body);
                self.locals.truncate(base);
                ExprKind::Let(bs, Box::new(body))
            }
            ast::ExprKind::Case(s, alts) => {
                let s = self.expr(s);
                let alts = self.alts(alts);
                ExprKind::Case(Box::new(s), alts)
            }
            ast::ExprKind::With(s, alts) => {
                let s = self.expr(s);
                let alts = self.alts(alts);
                ExprKind::With(Box::new(s), alts)
            }
            ast::ExprKind::Rewrite(p, b) => {
                ExprKind::Rewrite(Box::new(self.expr(p)), Box::new(self.expr(b)))
            }
            ast::ExprKind::Equal(a, b) => {
                let eq = self
                    .tables
                    .get("Prelude")
                    .and_then(|t| t.own.get("Equal"))
                    .copied();
                match eq {
                    Some(g) => {
                        let head = Expr {
                            kind: ExprKind::Global(g),
                            span,
                        };
                        let l = Expr {
                            kind: ExprKind::App(Box::new(head), Box::new(self.expr(a))),
                            span,
                        };
                        ExprKind::App(Box::new(l), Box::new(self.expr(b)))
                    }
                    None => {
                        self.errs.push(
                            Diagnostic::error(if self.binds_free {
                                "`=` needs the Prelude's `Equal`"
                            } else {
                                "`===` needs the Prelude's `Equal`"
                            })
                            .with_code("E1101")
                            .with_label(span, "equality is not available here"),
                        );
                        ExprKind::Wildcard
                    }
                }
            }
            ast::ExprKind::Subset(x, xs, a, pred) => {
                // `{x : A | p}` is `subsetOf A (\x : A => p)` (spec-v0.0.4.md §3).
                let g = self
                    .tables
                    .get("Prelude")
                    .and_then(|t| t.own.get("subsetOf"))
                    .copied();
                let Some(g) = g else {
                    self.errs.push(
                        Diagnostic::error("refinement types need the Prelude's `subsetOf`")
                            .with_code("E1101")
                            .with_label(span, "refinement types are not available here"),
                    );
                    return Expr {
                        kind: ExprKind::Wildcard,
                        span,
                    };
                };
                let dom = self.expr(a);
                let base = self.locals.len();
                self.locals.push(x.clone());
                // `ensures (p)` with a `p` that is not a function of the
                // result (`refine_result`): its first undefined name is the
                // result (v2, FEAT-0306).
                let ensures = if x == "result$"
                    && !self.binds_free
                    && let ast::ExprKind::App(q, _) = &pred.kind
                    && !matches!(q.kind, ast::ExprKind::Lam(..))
                {
                    Some(EnsuresPred {
                        at: q.span,
                        applied: Vec::new(),
                        result: None,
                    })
                } else {
                    None
                };
                let inner = ensures.is_some();
                let outer = ensures.and_then(|e| self.ensures_pred.replace(e));
                let body = self.expr(pred);
                if inner {
                    self.ensures_pred = outer;
                }
                self.locals.truncate(base);
                let lam = Expr {
                    kind: ExprKind::Lam(
                        vec![LamBinder {
                            name: Some(x.clone()),
                            span: *xs,
                            mult: None,
                            ty: Some(dom.clone()),
                        }],
                        Box::new(body),
                    ),
                    span: pred.span,
                };
                let head = Expr {
                    kind: ExprKind::Global(g),
                    span,
                };
                let l = Expr {
                    kind: ExprKind::App(Box::new(head), Box::new(dom)),
                    span,
                };
                ExprKind::App(Box::new(l), Box::new(lam))
            }
            ast::ExprKind::If(c, t, f) => ExprKind::If(
                Box::new(self.expr(c)),
                Box::new(self.expr(t)),
                Box::new(self.expr(f)),
            ),
            ast::ExprKind::Do(stmts) => {
                let base = self.locals.len();
                let mut out = Vec::new();
                for (i, s) in stmts.iter().enumerate() {
                    match s {
                        // `p <- e; rest` = `x <- e; case x of p => do rest`.
                        ast::Stmt::BindPat(p, e, others) => {
                            let x = self.fresh_name("bind");
                            let re = self.expr(e);
                            out.push(Stmt::Bind(x.clone(), p.span, re));
                            let rest = &stmts[i + 1..];
                            let span = e.span;
                            let body = if rest.is_empty() {
                                self.errs.push(
                                    Diagnostic::error(
                                        "the last statement of a `do` block cannot bind a pattern",
                                    )
                                    .with_code("E1002")
                                    .with_label(p.span, "nothing uses this pattern"),
                                );
                                break;
                            } else {
                                ast::Expr {
                                    kind: ast::ExprKind::Do(rest.to_vec()),
                                    span,
                                }
                            };
                            let case = ast::Expr {
                                kind: ast::ExprKind::Case(
                                    Box::new(ast::Expr {
                                        kind: ast::ExprKind::Var(ast::QName::simple(x.clone())),
                                        span,
                                    }),
                                    std::iter::once(ast::Alt {
                                        pat: p.clone(),
                                        rhs: body,
                                    })
                                    .chain(others.iter().cloned())
                                    .collect(),
                                ),
                                span,
                            };
                            self.locals.push(x);
                            out.push(Stmt::Expr(self.expr(&case)));
                            break;
                        }
                        ast::Stmt::Bind(x, sp, e) => {
                            let e = self.expr(e);
                            self.locals.push(x.clone());
                            out.push(Stmt::Bind(x.clone(), *sp, e));
                        }
                        ast::Stmt::Let(bs) => {
                            let bs = self.let_binds(bs);
                            out.push(Stmt::Let(bs));
                        }
                        ast::Stmt::Expr(e) => out.push(Stmt::Expr(self.expr(e))),
                        ast::Stmt::Try(x, e, q) => {
                            let e = self.expr(e);
                            if let Some((x, _)) = x {
                                self.locals.push(x.clone());
                            }
                            out.push(Stmt::Try(x.clone(), e, *q));
                        }
                    }
                }
                self.locals.truncate(base);
                ExprKind::Do(out)
            }
            ast::ExprKind::Pi {
                mult,
                implicit,
                names,
                dom,
                cod,
            } => {
                // `x => e` and `(x, y) => e` in an expression, the names
                // undefined: a lambda without its `\\` (FEAT-0306). The
                // parser makes one arrow of each item of `(x, y)`, each
                // starting where the tuple does (`x => y => e` are two).
                if *implicit && names.is_empty() && self.free.is_none() {
                    let mut doms = vec![dom.as_ref()];
                    let mut body = cod.as_ref();
                    while let ast::ExprKind::Pi {
                        implicit: true,
                        names: ns,
                        dom: d,
                        cod: c,
                        ..
                    } = &body.kind
                        && ns.is_empty()
                        && body.span.start <= dom.span.start
                    {
                        doms.push(d);
                        body = c;
                    }
                    let xs: Option<Vec<Vec<(String, Span)>>> =
                        doms.iter().map(|d| self.lambda_names(d)).collect();
                    if let Some(xs) = xs.map(|v| v.concat()) {
                        return self.lambda_without_backslash(xs, body, span);
                    }
                }
                let dom = self.expr(dom);
                if names.is_empty() {
                    let cod = self.expr(cod);
                    ExprKind::Pi {
                        mult: *mult,
                        implicit: *implicit,
                        name: None,
                        name_span: span,
                        dom: Box::new(dom),
                        cod: Box::new(cod),
                    }
                } else {
                    let base = self.locals.len();
                    for (n, _) in names {
                        self.locals.push(n.clone());
                    }
                    let mut acc = self.expr(cod);
                    self.locals.truncate(base);
                    for (n, sp) in names.iter().rev() {
                        acc = Expr {
                            span,
                            kind: ExprKind::Pi {
                                mult: *mult,
                                implicit: *implicit,
                                name: if n == "_" { None } else { Some(n.clone()) },
                                name_span: *sp,
                                dom: Box::new(dom.clone()),
                                cod: Box::new(acc),
                            },
                        };
                    }
                    return acc;
                }
            }
            ast::ExprKind::Ann(e, t) => {
                ExprKind::Ann(Box::new(self.expr(e)), Box::new(self.expr(t)))
            }
            ast::ExprKind::Tuple(es) => ExprKind::Tuple(es.iter().map(|x| self.expr(x)).collect()),
            ast::ExprKind::List(es) => ExprKind::List(es.iter().map(|x| self.expr(x)).collect()),
            ast::ExprKind::OpSeq { neg, operands, ops } => {
                return self.opseq(*neg, operands, ops, span);
            }
            ast::ExprKind::LeftSection(e, o) => {
                let f = self.op_expr(o);
                let e = self.expr(e);
                ExprKind::App(Box::new(f), Box::new(e))
            }
            ast::ExprKind::RightSection(o, e) => {
                let x = self.fresh_name("sec");
                let f = self.op_expr(o);
                let e = self.expr(e);
                let xv = Expr {
                    kind: ExprKind::Local(x.clone()),
                    span: o.span,
                };
                let body = app2(f, xv, e, span);
                ExprKind::Lam(
                    vec![LamBinder {
                        name: Some(x),
                        span: o.span,
                        mult: None,
                        ty: None,
                    }],
                    Box::new(body),
                )
            }
        };
        Expr { kind, span }
    }

    fn let_binds(&mut self, bs: &[ast::LetBind]) -> Vec<LetBind> {
        let mut out = Vec::new();
        for b in bs {
            let ty = b.ty.as_ref().map(|t| self.expr(t));
            let rhs = if b.args.is_empty() {
                self.expr(&b.rhs)
            } else {
                let base = self.locals.len();
                let mut binders = Vec::new();
                for a in &b.args {
                    match &a.kind {
                        ast::PatKind::Var(x) => {
                            self.locals.push(x.clone());
                            binders.push(LamBinder {
                                name: Some(x.clone()),
                                span: a.span,
                                mult: None,
                                ty: None,
                            });
                        }
                        ast::PatKind::Wild => binders.push(LamBinder {
                            name: None,
                            span: a.span,
                            mult: None,
                            ty: None,
                        }),
                        _ => self.errs.push(
                            Diagnostic::error("arguments of a local function must be variables")
                                .with_code("E1108")
                                .with_label(
                                    a.span,
                                    if self.binds_free {
                                        "use `case` to match on this argument"
                                    } else {
                                        "use `match` to match on this argument"
                                    },
                                ),
                        ),
                    }
                }
                let body = self.expr(&b.rhs);
                self.locals.truncate(base);
                Expr {
                    span: b.rhs.span,
                    kind: ExprKind::Lam(binders, Box::new(body)),
                }
            };
            // Bindings are sequential: later ones see earlier ones.
            self.locals.push(b.name.clone());
            out.push(LetBind {
                mult: b.mult,
                name: b.name.clone(),
                span: b.name_span,
                ty,
                rhs,
            });
        }
        out
    }

    fn op_expr(&mut self, o: &ast::OpRef) -> Expr {
        if let Some(e) = &mut self.ensures_pred {
            e.applied.push(o.span);
        }
        Expr {
            kind: self.resolve_name(&o.name, o.span),
            span: o.span,
        }
    }

    fn opseq(
        &mut self,
        neg: Option<Span>,
        operands: &[ast::Expr],
        ops: &[ast::OpRef],
        span: Span,
    ) -> Expr {
        let mut items: Vec<Either<Expr, (ast::OpRef, Fixity)>> = Vec::new();
        for (i, e) in operands.iter().enumerate() {
            if i > 0 {
                let o = ops[i - 1].clone();
                if o.name.module.is_empty()
                    && o.name.name == "&"
                    && operands[i - 1].span.end < o.span.start
                    && o.span.end == e.span.start
                {
                    self.prefix_amps.insert(o.span);
                }
                let f = self.fixity_of(&o.name.name);
                items.push(Either::R((o, f)));
            }
            items.push(Either::L(self.expr(e)));
        }
        let mut mk = |r: &mut Self, o: &ast::OpRef, l: Expr, rr: Expr| {
            let f = r.op_expr(o);
            let sp = l.span.to(rr.span);
            app2(f, l, rr, sp)
        };
        let mut it = items.into_iter().peekable();
        let result = if let Some(nsp) = neg {
            // `- e1 op ...`: negation binds like a precedence-6 left operator.
            let first = match it.next() {
                Some(Either::L(x)) => x,
                _ => return err_expr(span),
            };
            let operand = match self.assoc_rest(&mut it, 6, ast::Assoc::Left, first, span, &mut mk)
            {
                Some(x) => x,
                None => return err_expr(span),
            };
            let negate = Expr {
                kind: self.resolve_name(&ast::QName::simple("negate"), nsp),
                span: nsp,
            };
            let sp = nsp.to(operand.span);
            let n = Expr {
                kind: ExprKind::App(Box::new(negate), Box::new(operand)),
                span: sp,
            };
            self.assoc_rest(&mut it, -1, ast::Assoc::None, n, span, &mut mk)
        } else {
            self.assoc(&mut it, -1, ast::Assoc::None, None, span, &mut mk)
        };
        result.unwrap_or_else(|| err_expr(span))
    }
}

enum Either<A, B> {
    L(A),
    R(B),
}

fn app2(f: Expr, a: Expr, b: Expr, span: Span) -> Expr {
    let fa = Expr {
        span,
        kind: ExprKind::App(Box::new(f), Box::new(a)),
    };
    Expr {
        span,
        kind: ExprKind::App(Box::new(fa), Box::new(b)),
    }
}

fn err_expr(span: Span) -> Expr {
    Expr {
        kind: ExprKind::Wildcard,
        span,
    }
}

/// `span` as a label "also used here" of `d`, once.
fn also_used_here(d: &mut Diagnostic, span: Span) {
    if !d.labels.iter().any(|l| l.span == span) {
        d.labels.push(Label {
            span,
            message: "also used here".into(),
            primary: false,
        });
    }
}

/// `d` (E1101 for the name `n` at `span`) with the hint for a name of
/// another language, if `n` is one (FEAT-0306).
fn with_foreign_hint(d: Diagnostic, n: &str, span: Span) -> Diagnostic {
    match hints::foreign_name(n) {
        Some((help, Some(by))) => d.with_help(help).with_suggestion(span, by),
        Some((help, None)) => d.with_help(help),
        None => d,
    }
}

pub mod print;

#[cfg(test)]
mod tests;

/// The globals used in `e`, with the spans of the uses.
fn global_uses(e: &Expr, out: &mut Vec<(GName, Span)>) {
    let mut go = |x: &Expr| global_uses(x, out);
    match &e.kind {
        ExprKind::Global(g) => out.push((*g, e.span)),
        ExprKind::Local(_)
        | ExprKind::Lit(_)
        | ExprKind::Hole(_)
        | ExprKind::Wildcard
        | ExprKind::Type
        | ExprKind::LType
        | ExprKind::Unit => {}
        ExprKind::App(f, a) => {
            go(f);
            go(a);
        }
        ExprKind::Lam(bs, b) => {
            for t in bs.iter().filter_map(|b| b.ty.as_ref()) {
                go(t);
            }
            go(b);
        }
        ExprKind::Let(bs, b) => {
            for lb in bs {
                if let Some(t) = &lb.ty {
                    go(t);
                }
                go(&lb.rhs);
            }
            go(b);
        }
        ExprKind::Case(s, alts) | ExprKind::With(s, alts) => {
            go(s);
            for a in alts {
                go(&a.rhs);
            }
        }
        ExprKind::Rewrite(p, b) => {
            go(p);
            go(b);
        }
        ExprKind::If(c, t, f) => {
            go(c);
            go(t);
            go(f);
        }
        ExprKind::Do(ss) => {
            for s in ss {
                match s {
                    Stmt::Bind(_, _, x) | Stmt::Expr(x) | Stmt::Try(_, x, _) => go(x),
                    Stmt::Let(bs) => {
                        for lb in bs {
                            if let Some(t) = &lb.ty {
                                go(t);
                            }
                            go(&lb.rhs);
                        }
                    }
                }
            }
        }
        ExprKind::Pi { dom, cod, .. } => {
            go(dom);
            go(cod);
        }
        ExprKind::Ann(x, t) => {
            go(x);
            go(t);
        }
        ExprKind::Tuple(xs) | ExprKind::List(xs) => {
            for x in xs {
                go(x);
            }
        }
    }
}
