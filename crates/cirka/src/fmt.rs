//! `cirka fmt` (FEAT-0306, ADR-165): writes the modules of the v2 syntax
//! in their one canonical form ([`cirkalang_fmt::format_v2`]).
//!
//! The inputs are files, or directories walked for `*.cirka` files
//! (without `_build`, `target`, hidden directories and symbolic links);
//! without them, stdin is formatted to stdout. The syntax of a file is
//! `--syntax=`, else the `syntax` of the nearest `cirka.toml`, else
//! [`Syntax::DEFAULT`]: no header in the file chooses it. A file read in
//! the legacy syntax is not formatted (E1013, or E1011 when it is in the
//! v2 syntax), and a file is written only when its text changes, at once
//! (a temporary file renamed over it).

use crate::package::Package;
use cirka_diagnostics::json::{self, Emitter, ErrorFormat};
use cirka_diagnostics::{Diagnostic, FileId, SourceMap, Span};
use cirkalang_fmt::FmtError;
use cirkalang_resolve::{Chooser, Syntax};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// The name of the command in its messages.
const TOOL: &str = "cirka fmt";

pub const USAGE: &str =
    "usage: cirka fmt [--check] [--stdout] [--syntax=legacy|v2] [--error-format=human|json] [FILES...]
  writes the files of the v2 syntax in its canonical form, in place (FILES: files, or
  directories of `*.cirka` files; none: from stdin to stdout)
  --check writes nothing: lists the files that would change, and exits with 1 if there are any
  --stdout writes the result for the one file to stdout instead
  --syntax=legacy|v2 the syntax of the files, over `syntax` in their cirka.toml (default:
       that key, else legacy)";

/// Runs `cirka fmt` with the arguments after `fmt`: 0 when every file is
/// formatted (or, with `--check`, already was), 1 when one is not (or
/// would change), 2 for a usage error.
pub fn main(args: &[String]) -> ExitCode {
    let format = json::error_format_in(args);
    cirka_diagnostics::install_ice_hook_with("cirka", format);
    // As in the compiler (`cirka_driver::cli::main`): deeply nested
    // modules get a diagnostic, not an overflow (BUG-0070).
    let stack = cirka_driver::cli::STACK_SIZE;
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(stack)
            .spawn_scoped(s, || {
                cirka_diagnostics::stack::set_budget(stack);
                run_reported(args, format)
            })
            .map(|h| h.join().unwrap_or(ExitCode::from(101)))
            .unwrap_or_else(|_| run_reported(args, format))
    })
}

fn run_reported(args: &[String], format: ErrorFormat) -> ExitCode {
    let mut em = Emitter::new(format);
    let code = run(args, &mut em);
    em.finish();
    code
}

/// The options of `cirka fmt`.
#[derive(Debug, Default, PartialEq)]
struct Args {
    check: bool,
    stdout: bool,
    syntax: Option<Syntax>,
    files: Vec<PathBuf>,
    help: bool,
}

fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut a = Args::default();
    let mut only_files = false;
    for arg in args {
        if only_files || !arg.starts_with('-') {
            a.files.push(PathBuf::from(arg));
            continue;
        }
        match arg.as_str() {
            "--" => only_files = true,
            "--check" => a.check = true,
            "--stdout" => a.stdout = true,
            "--help" | "-h" => a.help = true,
            _ => {
                if let Some(v) = arg.strip_prefix("--syntax=") {
                    a.syntax = Some(Syntax::from_name(v).ok_or_else(|| {
                        format!("unknown syntax mode in `{arg}` (use `--syntax=legacy` or `--syntax=v2`)")
                    })?);
                } else if let Some(v) = arg.strip_prefix("--error-format=") {
                    ErrorFormat::from_name(v).ok_or_else(|| json::unknown_format(v))?;
                } else {
                    return Err(format!("unknown option `{arg}`"));
                }
            }
        }
    }
    if a.check && a.stdout {
        return Err("`--check` and `--stdout` cannot be used together".to_string());
    }
    if a.stdout && a.files.len() > 1 {
        return Err("`--stdout` writes the result for one file".to_string());
    }
    Ok(a)
}

fn run(args: &[String], em: &mut Emitter) -> ExitCode {
    let a = match parse_args(args) {
        Ok(a) => a,
        Err(e) => {
            em.tool_error(TOOL, &e, &[], &[USAGE]);
            return ExitCode::from(2);
        }
    };
    if a.help {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let mut f = Fmt {
        args: &a,
        em,
        sm: SourceMap::new(),
        tomls: HashMap::new(),
        changed: false,
    };
    if a.files.is_empty() {
        f.stdin();
    } else {
        let files = f.inputs();
        if a.stdout && files.len() != 1 && f.em.error_count() == 0 {
            let e = format!(
                "`--stdout` writes the result for one file, and there are {}",
                files.len()
            );
            f.em.tool_error(TOOL, &e, &[], &[USAGE]);
            return ExitCode::from(2);
        }
        for p in &files {
            f.file(p);
        }
    }
    if f.em.error_count() > 0 || f.changed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

/// Where the syntax of an input comes from (for E1013).
enum Why {
    Flag,
    Toml(PathBuf),
    Default,
}

struct Fmt<'a> {
    args: &'a Args,
    em: &'a mut Emitter,
    sm: SourceMap,
    /// The `syntax` of each `cirka.toml` read so far (`None`: it does not
    /// load, which was reported).
    tomls: HashMap<PathBuf, Option<Option<Syntax>>>,
    /// A file would change (`--check`).
    changed: bool,
}

impl Fmt<'_> {
    fn error(&mut self, message: String) {
        self.em.tool_error(TOOL, &message, &[], &[]);
    }

    /// The files of the arguments, each once: a directory gives its
    /// `*.cirka` files, sorted.
    fn inputs(&mut self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for p in &self.args.files {
            match std::fs::metadata(p) {
                Ok(m) if m.is_dir() => {
                    let mut found = Vec::new();
                    if let Err(e) = walk(p, &mut found) {
                        self.error(format!("cannot read the directory {}: {e}", p.display()));
                    }
                    found.sort();
                    out.extend(found);
                }
                Ok(_) => out.push(p.clone()),
                Err(e) => self.error(format!("cannot read {}: {e}", p.display())),
            }
        }
        let mut seen = HashSet::new();
        out.retain(|p| seen.insert(std::path::absolute(p).unwrap_or_else(|_| p.clone())));
        out
    }

    fn stdin(&mut self) {
        let mut text = String::new();
        if let Err(e) = std::io::stdin().read_to_string(&mut text) {
            self.error(format!("cannot read stdin: {e}"));
            return;
        }
        let name = "<stdin>";
        let Some((syntax, why)) = self.syntax_of(None) else {
            return;
        };
        let id = self.sm.add(name, text.clone());
        let Some(out) = self.format(id, name, &text, syntax, &why) else {
            return;
        };
        if self.args.check {
            if out != text {
                self.print(&format!("would reformat: {name}\n"));
                self.changed = true;
            }
            return;
        }
        self.print(&out);
    }

    fn file(&mut self, path: &Path) {
        let name = path.display().to_string();
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => return self.error(format!("cannot read {name}: {e}")),
        };
        let Some((syntax, why)) = self.syntax_of(Some(path)) else {
            return;
        };
        let id = self.sm.add(name.clone(), text.clone());
        let Some(out) = self.format(id, &name, &text, syntax, &why) else {
            return;
        };
        if self.args.stdout {
            return self.print(&out);
        }
        if out == text {
            return;
        }
        if self.args.check {
            self.print(&format!("would reformat: {name}\n"));
            self.changed = true;
            return;
        }
        if let Err(e) = write_at_once(path, &out) {
            self.error(format!("cannot write {name}: {e}"));
        }
    }

    fn print(&mut self, text: &str) {
        let mut out = std::io::stdout().lock();
        if let Err(e) = out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
            drop(out);
            self.error(format!("cannot write to stdout: {e}"));
        }
    }

    /// The syntax of the file at `path` (stdin: `None`), and why. `None`
    /// when its `cirka.toml` does not load (reported).
    fn syntax_of(&mut self, path: Option<&Path>) -> Option<(Syntax, Why)> {
        if let Some(s) = self.args.syntax {
            return Some((s, Why::Flag));
        }
        let start = match path {
            Some(p) => std::path::absolute(p)
                .ok()
                .and_then(|p| p.parent().map(Path::to_path_buf)),
            None => std::env::current_dir().ok(),
        };
        let Some(start) = start else {
            return Some((Syntax::DEFAULT, Why::Default));
        };
        for dir in start.ancestors() {
            let toml = dir.join("cirka.toml");
            if !toml.is_file() {
                continue;
            }
            return match self.package_syntax(&toml)? {
                Some(s) => Some((s, Why::Toml(toml))),
                None => Some((Syntax::DEFAULT, Why::Default)),
            };
        }
        Some((Syntax::DEFAULT, Why::Default))
    }

    fn package_syntax(&mut self, toml: &Path) -> Option<Option<Syntax>> {
        if let Some(r) = self.tomls.get(toml) {
            return *r;
        }
        let r = match Package::load(toml) {
            Ok(p) => Some(p.syntax),
            Err(d) => {
                self.em.emit(&d, &self.sm);
                None
            }
        };
        self.tomls.insert(toml.to_path_buf(), r);
        r
    }

    /// The formatted text of the file `id` (`name`, `text`), read in
    /// `syntax`; `None` when it has errors (reported).
    fn format(
        &mut self,
        id: FileId,
        name: &str,
        text: &str,
        syntax: Syntax,
        why: &Why,
    ) -> Option<String> {
        let errs = match syntax {
            Syntax::Legacy => vec![legacy_input(id, name, text, why)],
            Syntax::V2 => match cirkalang_fmt::format_v2(id, text) {
                Ok(out) => return Some(out),
                // As the compiler reports them (FEAT-0306, ADR-163).
                Err(FmtError::Syntax(mut errs)) => {
                    let program = Chooser::Program;
                    match cirkalang_syntax::wrong_syntax(syntax, &program, id, text, &errs) {
                        Some(d) => errs = vec![d],
                        None => cirkalang_syntax::note_other_syntax(
                            syntax, &program, id, text, &mut errs,
                        ),
                    }
                    errs
                }
                Err(e) => e.into_diagnostics(),
            },
        };
        self.em.emit_all(&errs, &self.sm);
        None
    }
}

/// The error for a file read in the legacy syntax: E1011 when it is in
/// the v2 syntax (as the compiler reports it), else E1013.
fn legacy_input(id: FileId, name: &str, text: &str, why: &Why) -> Diagnostic {
    if cirkalang_syntax::parse_v2(id, text).1.is_empty() {
        let (_, errs) = cirkalang_syntax::parse(id, text);
        let program = Chooser::Program;
        if let Some(d) = cirkalang_syntax::wrong_syntax(Syntax::Legacy, &program, id, text, &errs) {
            return d.with_help("format it with `cirka fmt --syntax=v2`");
        }
    }
    let why = match why {
        Why::Flag => "`--syntax=legacy`".to_string(),
        Why::Toml(p) => format!("`syntax = \"legacy\"` in {}", p.display()),
        Why::Default => "the default syntax".to_string(),
    };
    let convert = if name == "<stdin>" {
        "convert it to the v2 syntax with `cirka fmt --to-v2`".to_string()
    } else {
        format!("convert it to the v2 syntax with `cirka fmt --to-v2 {name}`")
    };
    Diagnostic::error(format!(
        "`cirka fmt` formats the v2 syntax, and `{name}` is read in the legacy syntax"
    ))
    .with_code("E1013")
    .with_label(Span::new(id, 0, 0), format!("read in the legacy syntax: {why}"))
    .with_help(convert)
    .with_help(
        "if it is in the v2 syntax, pass `--syntax=v2`, or set `syntax = \"v2\"` under `[package]` in its `cirka.toml`",
    )
}

/// Adds the `*.cirka` files under `dir` to `out`, without `_build`,
/// `target`, hidden directories and symbolic links.
fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let name = e.file_name();
        let name = name.to_string_lossy();
        // `file_type` does not follow symbolic links.
        let t = e.file_type()?;
        if t.is_dir() {
            if !(name.starts_with('.') || name == "_build" || name == "target") {
                walk(&e.path(), out)?;
            }
        } else if t.is_file() && name.ends_with(".cirka") && !name.starts_with('.') {
            out.push(e.path());
        }
    }
    Ok(())
}

/// Replaces the file at `path` (that of a symbolic link) with `text` at
/// once: a temporary file in its directory, with its permissions, renamed
/// over it.
fn write_at_once(path: &Path, text: &str) -> std::io::Result<()> {
    let target = std::fs::canonicalize(path)?;
    let dir = target.parent().unwrap_or(Path::new("."));
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dir.join(format!(".{name}.{}.fmt", std::process::id()));
    let written = (|| {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        std::fs::set_permissions(&tmp, std::fs::metadata(&target)?.permissions())?;
        std::fs::rename(&tmp, &target)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(xs: &[&str]) -> Result<Args, String> {
        parse_args(&xs.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn parses_the_options() {
        let a = args(&["--check", "--syntax=v2", "a.cirka", "--", "--b.cirka"]).unwrap();
        assert!(a.check && !a.stdout);
        assert_eq!(a.syntax, Some(Syntax::V2));
        assert_eq!(
            a.files,
            [PathBuf::from("a.cirka"), PathBuf::from("--b.cirka")]
        );
        assert_eq!(args(&[]).unwrap(), Args::default());
        assert!(args(&["--error-format=json", "--stdout"]).unwrap().stdout);
        for (bad, why) in [
            (&["--check", "--stdout"][..], "cannot be used together"),
            (&["--stdout", "a", "b"], "one file"),
            (&["--syntax=v3"], "unknown syntax mode in `--syntax=v3`"),
            (&["--error-format=xml"], "unknown error format `xml`"),
            (&["--to-v3"], "unknown option `--to-v3`"),
            (&["-x"], "unknown option `-x`"),
        ] {
            let e = args(bad).unwrap_err();
            assert!(e.contains(why), "{bad:?}: {e}");
        }
    }

    #[test]
    fn walks_directories_for_cirka_files() {
        let dir = std::env::temp_dir().join(format!("cirka-fmt-walk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for f in [
            "b.cirka",
            "a/c.cirka",
            "a/notes.txt",
            ".hidden/d.cirka",
            "_build/e.cirka",
            "target/f.cirka",
            "a/.g.cirka",
        ] {
            let p = dir.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "").unwrap();
        }
        std::os::unix::fs::symlink(dir.join("a"), dir.join("link")).unwrap();
        let mut found = Vec::new();
        walk(&dir, &mut found).unwrap();
        found.sort();
        let rel: Vec<String> = found
            .iter()
            .map(|p| p.strip_prefix(&dir).unwrap().display().to_string())
            .collect();
        assert_eq!(rel, ["a/c.cirka", "b.cirka"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn writes_a_file_at_once_with_its_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("cirka-fmt-write-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("m.cirka");
        std::fs::write(&p, "old").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o640)).unwrap();
        std::os::unix::fs::symlink(&p, dir.join("l.cirka")).unwrap();
        write_at_once(&dir.join("l.cirka"), "new").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "new");
        let mode = std::fs::metadata(&p).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
        assert!(
            std::fs::symlink_metadata(dir.join("l.cirka"))
                .unwrap()
                .is_symlink()
        );
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
        assert_eq!(left.len(), 2, "no temporary file is left");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
