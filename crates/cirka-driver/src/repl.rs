//! The read-eval-print loop of `cirka repl` and `achc repl` (FEAT-0309,
//! 01-architecture.md §5, ADR-217 and ADR-218).
//!
//! A session keeps its inputs as text: the imports, the definitions and
//! the file loaded with `:load` (the base). Each input is compiled as a
//! whole module, generated from that text: the language's header (with
//! the import of the base), the imports, the definitions, then a generated
//! `main` (which evaluates an expression, or does nothing). Nothing is
//! compiled incrementally, so nothing can go stale. The front end is
//! called in one place, [`Session::compile`].
//!
//! The parts that depend on the language (how a definition is told from
//! an expression, how an expression is wrapped into a program, how the
//! module is compiled) are a [`Language`], implemented by `cirka` and
//! `achc`: this crate does not depend on a front end (AGENTS.md
//! principle 6).
//!
//! Diagnostics point at the inputs, not at the generated module: each
//! input is its own file `<repl>` in the source map, padded with empty
//! lines so that its lines are those of the standard input, and the spans
//! of the generated module are mapped back to it.

use crate::cli::STACK_SIZE;
use crate::interp;
use crate::pipeline::{self, Options, SourceTests};
use cirka_core::Program;
use cirka_diagnostics::json::{Emitter, ErrorFormat};
use cirka_diagnostics::{Diagnostic, FileId, Severity, SourceMap, Span};
use cirka_mir::{Io, RunMode, Streams};
use std::collections::HashMap;
use std::io::{BufRead, IsTerminal, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex, PoisonError};

/// The name of the generated module in the source map: only a diagnostic
/// about generated code shows it.
pub const SESSION_NAME: &str = "<repl session>";

/// The name of every input in the source map. Its lines are those of the
/// standard input (`<repl>:3:5` is line 3, column 5).
pub const INPUT_NAME: &str = "<repl>";

/// Where a session writes its standard output: the process's stdout for
/// `<tool> repl`, a buffer for [`run_session`] (the user guide's doctest
/// feeds transcripts to a session and compares what it prints). The
/// program of an evaluation writes to it too.
pub type Out = Arc<Mutex<dyn Write + Send>>;

/// The standard output of the process, as an [`Out`].
pub fn stdout_out() -> Out {
    Arc::new(Mutex::new(std::io::stdout()))
}

/// A handle to an [`Out`] that the machine writes the program's output to.
struct Shared(Out);

impl Write for Shared {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .flush()
    }
}

/// What an input is, as the language reads it. Ranges are byte ranges of
/// the input's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// An import: it goes after the header, before the definitions.
    Import { text: Range<usize> },
    /// One or more declarations. A later definition that defines one of
    /// the same `names` replaces it (all of it). `names` is empty for a
    /// declaration without a name (an instance), which nothing replaces.
    Definition {
        names: Vec<String>,
        text: Range<usize>,
    },
    /// A value `name` whose type is `ty`, or the type of `expr` when it is
    /// not written: a definition made with [`Language::value`].
    Let {
        name: String,
        ty: Option<String>,
        expr: Range<usize>,
    },
    /// An expression to evaluate.
    Expression { expr: Range<usize> },
}

/// The `main` that the generated module ends with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrap {
    /// No expression: `main` does nothing (definitions, `:check`).
    Unit,
    /// Binds the expression to the language's probe variable, whose type
    /// the front end gives back ([`Want::Type`]).
    Probe,
    /// Binds the expression to the probe variable and forces it, so that
    /// an expression that fails or does not end does so (a value that has
    /// no way to be shown is evaluated with this).
    Force,
    /// Prints the expression's value.
    Show,
    /// Runs the expression, an action, and drops its result.
    Run,
}

/// What [`Language::compile`] makes of the module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    /// Only the type of the probe variable ([`Wrap::Probe`]): the module
    /// is checked as far as types are inferred.
    Type,
    /// The Core of the program, after every check of the front end.
    Program,
}

/// The file loaded with `:load`: its text as it was read (`:reload` reads
/// it again), and the module name the session imports it by.
#[derive(Clone, Debug)]
pub struct Base {
    pub path: PathBuf,
    pub module: String,
    pub text: String,
}

/// A module for the front end to compile.
pub struct Request<'a> {
    /// The generated module, already in the source map.
    pub file: FileId,
    pub text: &'a str,
    pub base: Option<&'a Base>,
    pub opts: &'a Options,
    pub want: Want,
}

/// What the front end made of a module without errors.
#[derive(Default)]
pub struct Compiled {
    /// [`Want::Program`]: the Core.
    pub program: Option<Program>,
    /// [`Want::Type`]: the type of the probe variable, when it is known.
    pub ty: Option<String>,
    pub warnings: Vec<Diagnostic>,
}

/// The parts of the loop that depend on the language.
pub trait Language: Sync {
    /// The tool's name in messages (`cirka`, `achc`).
    fn tool(&self) -> &'static str;
    /// The first line on a terminal.
    fn banner(&self) -> String;
    /// What starts a comment to the end of the line.
    fn line_comment(&self) -> &'static str {
        "--"
    }
    /// What the (complete) input is.
    fn classify(&self, input: &str) -> Input;
    /// The start of the module: its name and the import of the base. The
    /// session defines the names in `hidden`: they hide those of the
    /// base and the Prelude.
    fn header(&self, base: Option<&Base>, hidden: &[String]) -> String;
    /// The names that the generated module defines itself: no input may
    /// define them.
    fn reserved(&self) -> &'static [&'static str] {
        &["it", "main"]
    }
    /// The text before and after the expression in the generated `main`
    /// (for [`Wrap::Unit`], the whole `main` is before).
    fn wrap(&self, how: Wrap) -> (String, String);
    /// The text before and after the expression of a value `name : ty`.
    fn value(&self, name: &str, ty: &str) -> (String, String);
    /// Whether a value of type `ty` is an action, which is run.
    fn is_action(&self, ty: &str) -> bool;
    /// How `:type` shows that `expr` has type `ty`.
    fn type_line(&self, expr: &str, ty: &str) -> String;
    /// The option that `:verify` adds, or `None` when the language has no
    /// verification yet.
    fn verify_flag(&self) -> Option<&'static str>;
    /// The module name to import the file `path` (with `text`) by, or why
    /// it cannot be loaded.
    fn base_module(&self, path: &Path, text: &str) -> Result<String, String>;
    /// Compiles the module of `req`. Diagnostics refer to files of `sm`.
    fn compile(&self, sm: &mut SourceMap, req: &Request<'_>) -> Result<Compiled, Vec<Diagnostic>>;
}

// ---------------------------------------------------------------------
// Reading inputs

/// Characters of operators (both languages): `--` starts a comment only
/// when no other of them follows the dashes.
fn is_symbol(c: char) -> bool {
    "!#$%&*+./<=>?@\\^|-~:".contains(c)
}

/// What [`scan`] finds in a text.
struct Scan {
    /// The brackets still open at the end.
    depth: i64,
    /// The last character that is not a blank (outside comments).
    last: Option<char>,
    /// The byte offset of each line and the open brackets there.
    starts: Vec<(usize, i64)>,
}

/// Reads `text` as the languages' inputs are read: brackets in strings,
/// characters and comments do not count.
fn scan(text: &str, comment: &str) -> Scan {
    let cs: Vec<char> = text.chars().collect();
    let offs: Vec<usize> = text.char_indices().map(|(b, _)| b).collect();
    let com: Vec<char> = comment.chars().collect();
    let mut lines = std::iter::once(0)
        .chain(
            cs.iter()
                .enumerate()
                .filter(|(_, c)| **c == '\n')
                .map(|(i, _)| i + 1),
        )
        .filter(|&p| p < cs.len())
        .peekable();
    let mut starts = Vec::new();
    let mut depth: i64 = 0;
    let mut last: Option<char> = None;
    let mut i = 0;
    while i < cs.len() {
        while let Some(&p) = lines.peek() {
            if p > i {
                break;
            }
            starts.push((offs[p], depth));
            lines.next();
        }
        let c = cs[i];
        if c == '"' {
            i += 1;
            while i < cs.len() && cs[i] != '"' && cs[i] != '\n' {
                if cs[i] == '\\' {
                    i += 1;
                }
                i += 1;
            }
            last = Some('"');
            i += 1;
            continue;
        }
        if c == '\'' {
            // `'x'` or `'\n'`; otherwise a prime in a name.
            if i + 2 < cs.len() && cs[i + 1] != '\\' && cs[i + 2] == '\'' {
                last = Some('\'');
                i += 3;
                continue;
            }
            if i + 1 < cs.len()
                && cs[i + 1] == '\\'
                && let Some(k) = (i + 3..cs.len().min(i + 12)).find(|&k| cs[k] == '\'')
            {
                last = Some('\'');
                i = k + 1;
                continue;
            }
        }
        if !com.is_empty() && cs[i..].starts_with(&com) {
            let run: Vec<char> = cs[i..]
                .iter()
                .copied()
                .take_while(|&c| is_symbol(c))
                .collect();
            let only_comment = if com.iter().all(|&c| c == '-') {
                run.iter().all(|&c| c == '-')
            } else {
                true
            };
            if only_comment {
                while i < cs.len() && cs[i] != '\n' {
                    i += 1;
                }
                continue;
            }
        }
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            _ => {}
        }
        if !c.is_whitespace() {
            last = Some(c);
        }
        i += 1;
    }
    for p in lines {
        starts.push((offs[p], depth));
    }
    Scan {
        depth,
        last,
        starts,
    }
}

/// Whether the input `text` goes on on the next line: a `(`, `[` or `{`
/// is still open (outside strings, characters and comments), or its last
/// character (outside comments) is `=`.
pub fn continues(text: &str, comment: &str) -> bool {
    let s = scan(text, comment);
    s.depth > 0 || s.last == Some('=')
}

/// The byte offset of each line of `text` and how many brackets are open
/// there: the languages find the declarations of a multi-line input by
/// the lines that start at depth 0 without a blank.
pub fn line_starts(text: &str, comment: &str) -> Vec<(usize, i64)> {
    scan(text, comment).starts
}

/// Reads the inputs of the loop from `r`, one at a time
/// ([`Reader::next_input`]).
pub struct Reader<R> {
    r: R,
    line: usize,
    prompt: bool,
    comment: &'static str,
}

impl<R: BufRead> Reader<R> {
    /// With `prompt`, the prompts go to stdout (a terminal).
    pub fn new(r: R, prompt: bool, comment: &'static str) -> Reader<R> {
        Reader {
            r,
            line: 0,
            prompt,
            comment,
        }
    }

    /// The next input and the line it starts on, or `None` at the end.
    /// An input ends at the end of a line, unless it [`continues`]; an
    /// empty line ends it anyway. A command (`:…`) is one line. The lines
    /// between `:{` and `:}` are one input.
    pub fn next_input(&mut self) -> Option<(usize, String)> {
        let mut pending = String::new();
        let mut start = 0;
        let mut block = false;
        loop {
            if self.prompt {
                let p = if pending.is_empty() && !block {
                    "> "
                } else {
                    "| "
                };
                print!("{p}");
                let _ = std::io::stdout().flush();
            }
            let mut bytes = Vec::new();
            match self.r.read_until(b'\n', &mut bytes) {
                Ok(0) | Err(_) => {
                    return (block || !pending.is_empty()).then_some((start, pending));
                }
                Ok(_) => {}
            }
            self.line += 1;
            let line = String::from_utf8_lossy(&bytes);
            let l = line.trim_end_matches(['\n', '\r']);
            if block {
                if l.trim() == ":}" {
                    return Some((start, pending));
                }
                pending.push_str(l);
                pending.push('\n');
                continue;
            }
            if pending.is_empty() {
                start = self.line;
                if l.trim() == ":{" {
                    block = true;
                    start = self.line + 1;
                    continue;
                }
                if l.trim().is_empty() || l.trim_start().starts_with(':') {
                    return Some((start, format!("{l}\n")));
                }
            } else if l.trim().is_empty() {
                return Some((start, pending));
            }
            pending.push_str(l);
            pending.push('\n');
            if !continues(&pending, self.comment) {
                return Some((start, pending));
            }
        }
    }
}

// ---------------------------------------------------------------------
// Commands

/// A command of the loop. Ranges are byte ranges of the input's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Type(Range<usize>),
    Check,
    Verify,
    Load(String),
    Reload,
    Stats,
    Help,
    Quit,
    /// A command that needs an argument, without one.
    Missing(&'static str),
    /// A command that takes no argument, with one.
    Extra(&'static str),
    Unknown(String),
}

/// Parses the command line `text` (it starts with `:`, after blanks).
pub fn parse_command(text: &str) -> Command {
    let lead = text.len() - text.trim_start().len();
    let t = text.trim();
    let (word, rest) = match t.find(char::is_whitespace) {
        Some(i) => (&t[..i], &t[i..]),
        None => (t, ""),
    };
    let arg = rest.trim();
    let arg_start = lead + word.len() + (rest.len() - rest.trim_start().len());
    let bare = |c: Command, name: &'static str| {
        if arg.is_empty() {
            c
        } else {
            Command::Extra(name)
        }
    };
    match word {
        ":type" | ":t" if arg.is_empty() => Command::Missing(":type"),
        ":type" | ":t" => Command::Type(arg_start..arg_start + arg.len()),
        ":load" | ":l" if arg.is_empty() => Command::Missing(":load"),
        ":load" | ":l" => Command::Load(arg.to_string()),
        ":check" => bare(Command::Check, ":check"),
        ":verify" => bare(Command::Verify, ":verify"),
        ":reload" | ":r" => bare(Command::Reload, ":reload"),
        ":stats" => bare(Command::Stats, ":stats"),
        ":help" | ":?" => bare(Command::Help, ":help"),
        ":quit" | ":q" => bare(Command::Quit, ":quit"),
        w => Command::Unknown(w.to_string()),
    }
}

const HELP: &str = "commands:
  EXPR            evaluate an expression (an action is run)
  DEFINITION      add a definition (one of the same name is replaced)
  let x = EXPR    add a value
  :type EXPR      show the type of an expression
  :check          check the session as `check` does
  :verify         check it with the contracts verified
  :load FILE      make FILE the session's base (the definitions are dropped)
  :reload         read the base again
  :stats          allocations, leaks and steps of the last evaluation
  :help           this list
  :quit           leave (so does the end of the input)
  :{ ... :}       one input of several lines";

// ---------------------------------------------------------------------
// The session

/// An input as it was read.
struct Text {
    /// Its first line in the standard input.
    line: usize,
    text: String,
}

/// A piece of the module: generated text around a part of an input.
#[derive(Clone)]
struct Part {
    before: String,
    input: usize,
    range: Range<usize>,
    after: String,
    /// The names it defines (a definition).
    names: Vec<String>,
}

impl Part {
    /// Source text without generated text around it.
    fn plain(input: usize, range: Range<usize>, names: Vec<String>) -> Part {
        Part {
            before: String::new(),
            input,
            range,
            after: "\n".to_string(),
            names,
        }
    }
}

/// `a`, `b`: the names in backquotes.
fn quoted(names: &[String]) -> String {
    names
        .iter()
        .map(|n| format!("`{n}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Where a part of the generated module comes from.
struct Segment {
    start: usize,
    end: usize,
    input: usize,
    /// The offset in the input's text of `start`.
    offset: usize,
}

/// A generated module.
struct Module {
    text: String,
    segments: Vec<Segment>,
}

#[derive(Default)]
struct Builder {
    text: String,
    segments: Vec<Segment>,
}

impl Builder {
    fn generated(&mut self, s: &str) {
        self.text.push_str(s);
    }

    fn source(&mut self, inputs: &[Text], input: usize, range: Range<usize>) {
        let start = self.text.len();
        let text = &inputs[input].text;
        self.text.push_str(text.get(range.clone()).unwrap_or(""));
        self.segments.push(Segment {
            start,
            end: self.text.len(),
            input,
            offset: range.start,
        });
    }

    fn part(&mut self, inputs: &[Text], p: &Part) {
        self.generated(&p.before);
        self.source(inputs, p.input, p.range.clone());
        self.generated(&p.after);
    }
}

/// The source map of one compilation and where its files are.
struct Ctx {
    sm: SourceMap,
    /// The generated module.
    module: FileId,
    /// The file of the input being handled.
    current: Option<FileId>,
    /// The file of each input in the module.
    files: HashMap<usize, FileId>,
}

/// What the last evaluation used ([`Command::Stats`]).
#[derive(Clone, Copy)]
struct LastRun {
    allocs: u64,
    frees: u64,
    max_live: u64,
    leaked: u64,
    steps: u64,
}

/// Whether the loop goes on after an input.
#[derive(PartialEq, Eq)]
enum Flow {
    Go,
    Quit,
}

pub struct Session<'l> {
    lang: &'l dyn Language,
    opts: Options,
    mode: RunMode,
    inputs: Vec<Text>,
    imports: Vec<Part>,
    defs: Vec<Part>,
    base: Option<Base>,
    last: Option<LastRun>,
    em: Emitter,
    /// Where the standard output goes, and whether it is a terminal.
    out: Out,
    out_tty: bool,
    /// How many runs ended with a nonzero exit code (a `panic` or an
    /// `exit`: the program writes its message itself, not the emitter).
    failed_runs: usize,
}

/// Maps the span `sp` of the generated module `module` (with the text
/// `text`) to the input it comes from, when it does. A span that starts
/// in the wrap text just before an input, on the line where the input
/// starts, and reaches into it (the parentheses that `wrap` adds belong
/// to the expression's span) maps to the input from its start.
fn map_span(
    sp: Span,
    module: FileId,
    text: &str,
    segs: &[Segment],
    files: &HashMap<usize, (FileId, usize)>,
) -> Span {
    if sp.file != module {
        return sp;
    }
    let (start, end) = (sp.start as usize, sp.end as usize);
    let (s, start) = match segs.iter().find(|s| (s.start..=s.end).contains(&start)) {
        Some(s) => (s, start),
        None => {
            let next = segs
                .iter()
                .filter(|s| s.start > start)
                .min_by_key(|s| s.start);
            let Some(s) = next else {
                return sp;
            };
            let same_line = text.get(start..s.start).is_some_and(|g| !g.contains('\n'));
            let one_input = !segs.iter().any(|o| o.start > s.start && o.start < end);
            if !(same_line && one_input && end > s.start) {
                return sp;
            }
            (s, s.start)
        }
    };
    let Some(&(id, pad)) = files.get(&s.input) else {
        return sp;
    };
    let from = pad + s.offset + (start - s.start);
    let to = pad + s.offset + (end.min(s.end).max(start) - s.start);
    Span::new(id, from as u32, to as u32)
}

impl<'l> Session<'l> {
    pub fn new(lang: &'l dyn Language, opts: Options, mode: RunMode) -> Session<'l> {
        Session::with_output(
            lang,
            opts,
            mode,
            stdout_out(),
            std::io::stdout().is_terminal(),
        )
    }

    /// A session whose standard output is `out` (`out_tty`: whether it is a
    /// terminal, which the program's buffering depends on). Diagnostics
    /// still go to stderr.
    pub fn with_output(
        lang: &'l dyn Language,
        opts: Options,
        mode: RunMode,
        out: Out,
        out_tty: bool,
    ) -> Session<'l> {
        let em = Emitter::new(opts.error_format);
        Session {
            lang,
            opts,
            mode,
            inputs: Vec::new(),
            imports: Vec::new(),
            defs: Vec::new(),
            base: None,
            last: None,
            em,
            out,
            out_tty,
            failed_runs: 0,
        }
    }

    /// Writes a line to the standard output of the session.
    fn say(&self, line: std::fmt::Arguments<'_>) {
        let mut o = self.out.lock().unwrap_or_else(PoisonError::into_inner);
        // A reader that is gone is not an error here.
        let _ = writeln!(o, "{line}");
    }

    fn flush_out(&self) {
        let _ = self
            .out
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .flush();
    }

    /// The module of the session: its imports and definitions (without
    /// those in `skip`), then `import` and `def`, then `main` made by
    /// `wrap` around `expr`.
    fn module(
        &self,
        import: Option<&Part>,
        skip: &[usize],
        def: Option<&Part>,
        wrap: Wrap,
        expr: Option<(usize, Range<usize>)>,
    ) -> Module {
        let mut hidden: Vec<String> = Vec::new();
        for (i, d) in self.defs.iter().enumerate() {
            if !skip.contains(&i) {
                hidden.extend(d.names.iter().cloned());
            }
        }
        hidden.extend(def.iter().flat_map(|p| p.names.iter().cloned()));
        hidden.sort();
        hidden.dedup();
        let mut b = Builder::default();
        b.generated(&self.lang.header(self.base.as_ref(), &hidden));
        for p in self.imports.iter().chain(import) {
            b.part(&self.inputs, p);
        }
        for (i, d) in self.defs.iter().enumerate() {
            if !skip.contains(&i) {
                b.part(&self.inputs, d);
            }
        }
        if let Some(p) = def {
            b.part(&self.inputs, p);
        }
        let (before, after) = self.lang.wrap(wrap);
        b.generated(&before);
        if let Some((i, r)) = expr {
            b.source(&self.inputs, i, r);
        }
        b.generated(&after);
        Module {
            text: b.text,
            segments: b.segments,
        }
    }

    /// Compiles `m` with `opts`: the one call of the front end. The
    /// diagnostics point at the inputs (`current` is the input being
    /// handled).
    fn compile(
        &self,
        m: &Module,
        want: Want,
        opts: &Options,
        current: Option<usize>,
    ) -> (Ctx, Result<Compiled, Vec<Diagnostic>>) {
        let mut sm = SourceMap::new();
        let mut files: HashMap<usize, (FileId, usize)> = HashMap::new();
        for s in &m.segments {
            if files.contains_key(&s.input) {
                continue;
            }
            let t = &self.inputs[s.input];
            let pad = "\n".repeat(t.line.saturating_sub(1));
            let id = sm.add(INPUT_NAME, format!("{pad}{}", t.text));
            files.insert(s.input, (id, pad.len()));
        }
        let module = sm.add(SESSION_NAME, m.text.clone());
        let req = Request {
            file: module,
            text: &m.text,
            base: self.base.as_ref(),
            opts,
            want,
        };
        let mut result = self.lang.compile(&mut sm, &req);
        let fix = |d: &mut Diagnostic| {
            for l in &mut d.labels {
                l.span = map_span(l.span, module, &m.text, &m.segments, &files);
            }
            for s in &mut d.suggestions {
                s.span = map_span(s.span, module, &m.text, &m.segments, &files);
            }
        };
        match &mut result {
            Ok(c) => c.warnings.iter_mut().for_each(fix),
            Err(ds) => ds.iter_mut().for_each(fix),
        }
        let cx = Ctx {
            sm,
            module,
            current: current.and_then(|i| files.get(&i)).map(|f| f.0),
            files: files.into_iter().map(|(i, (f, _))| (i, f)).collect(),
        };
        (cx, result)
    }

    /// Reports `ds`: every error; the warnings about the current input
    /// (with `all`, every warning), never those about generated code.
    fn report(&mut self, cx: &Ctx, ds: &[Diagnostic], all: bool) {
        for d in ds {
            let file = d.primary_span().map(|s| s.file);
            if !d.is_error() && (file == Some(cx.module) || (!all && file != cx.current)) {
                continue;
            }
            self.em.emit(d, &cx.sm);
        }
    }

    fn tool_error(&mut self, message: &str, help: &[&str]) {
        let tool = self.lang.tool();
        self.em.tool_error(tool, message, &[], help);
    }

    /// Handles the input `idx`.
    fn input(&mut self, idx: usize) -> Flow {
        let text = self.inputs[idx].text.clone();
        let t = text.trim();
        if t.is_empty() {
            return Flow::Go;
        }
        if t.starts_with(':') {
            return self.command(idx, &text);
        }
        match self.lang.classify(&text) {
            Input::Import { text } => self.import(idx, text),
            Input::Definition { names, text } => {
                if self.refuse_reserved(&names) {
                    return Flow::Go;
                }
                self.define(Part::plain(idx, text, names), None);
            }
            Input::Let { name, ty, expr } => {
                if self.refuse_reserved(std::slice::from_ref(&name)) {
                    return Flow::Go;
                }
                let written = ty.is_some();
                let ty = match ty {
                    Some(t) => t,
                    None => match self.type_of(idx, expr.clone()) {
                        Some(t) => t,
                        None => return Flow::Go,
                    },
                };
                let (before, after) = self.lang.value(&name, &ty);
                let part = Part {
                    before,
                    input: idx,
                    range: expr,
                    after,
                    names: vec![name.clone()],
                };
                self.define(part, (!written).then_some((name.as_str(), ty.as_str())));
            }
            Input::Expression { expr } => self.evaluate(idx, expr),
        }
        Flow::Go
    }

    /// The options of a compilation that only checks: the tests of the
    /// source are checked too, so that what the session keeps checks as
    /// `:check` checks it.
    fn checking(&self) -> Options {
        let mut o = self.opts.clone();
        o.tests = SourceTests::Check;
        o
    }

    /// Whether `names` has a name that the generated module defines (it
    /// is then reported, and the input is not handled).
    fn refuse_reserved(&mut self, names: &[String]) -> bool {
        let reserved = self.lang.reserved();
        let Some(n) = names.iter().find(|n| reserved.contains(&n.as_str())) else {
            return false;
        };
        let help = format!("choose another name: {} are made by the repl", {
            let all: Vec<String> = reserved.iter().map(|r| r.to_string()).collect();
            quoted(&all)
        });
        self.tool_error(&format!("`{n}` cannot be defined in the repl"), &[&help]);
        true
    }

    fn import(&mut self, idx: usize, text: Range<usize>) {
        let part = Part::plain(idx, text, Vec::new());
        let m = self.module(Some(&part), &[], None, Wrap::Unit, None);
        let opts = self.checking();
        let (cx, result) = self.compile(&m, Want::Program, &opts, Some(idx));
        match result {
            Ok(c) => {
                self.report(&cx, &c.warnings, false);
                self.imports.push(part);
            }
            Err(ds) => self.report(&cx, &ds, false),
        }
    }

    /// Adds the definition `part`. It replaces the definitions that
    /// define a name of the same. When it replaces one, the definitions
    /// that no longer check with it (their errors are theirs) are removed
    /// too, with a note (ADR-217), and so is what a replaced input defined
    /// besides (with a note). A definition with errors of its own is not
    /// added. `inferred` is the name and the type of a `let` whose type
    /// was inferred: when the text of the type is not valid source, it is
    /// said so, instead of an error in generated code.
    fn define(&mut self, part: Part, inferred: Option<(&str, &str)>) {
        let replaced: Vec<usize> = self
            .defs
            .iter()
            .enumerate()
            .filter(|(_, d)| d.names.iter().any(|n| part.names.contains(n)))
            .map(|(i, _)| i)
            .collect();
        let opts = self.checking();
        let mut skip = replaced.clone();
        loop {
            let m = self.module(None, &skip, Some(&part), Wrap::Unit, None);
            let (cx, result) = self.compile(&m, Want::Program, &opts, Some(part.input));
            let ds = match result {
                Ok(c) => {
                    self.report(&cx, &c.warnings, false);
                    for &i in &skip {
                        let d = &self.defs[i];
                        let what = self.describe(d);
                        let text = if replaced.contains(&i) {
                            let others: Vec<String> = d
                                .names
                                .iter()
                                .filter(|n| !part.names.contains(n))
                                .cloned()
                                .collect();
                            if others.is_empty() {
                                continue;
                            }
                            let verb = if others.len() == 1 { "is" } else { "are" };
                            format!(
                                "{what} is replaced: the same input defined {}, which {verb} \
                                 removed too",
                                quoted(&others)
                            )
                        } else {
                            format!("{what} is removed: it does not check with the new definition")
                        };
                        let note = Diagnostic::new(Severity::Note, text);
                        self.em.emit(&note, &cx.sm);
                    }
                    skip.sort_unstable();
                    for i in skip.into_iter().rev() {
                        self.defs.remove(i);
                    }
                    self.defs.push(part);
                    return;
                }
                Err(ds) => ds,
            };
            let in_file = |d: &Diagnostic, f: Option<FileId>| {
                d.is_error() && f.is_some() && d.primary_span().map(|s| s.file) == f
            };
            let own = ds.iter().any(|d| in_file(d, cx.current));
            let broken: Vec<usize> = if replaced.is_empty() || own {
                Vec::new()
            } else {
                self.defs
                    .iter()
                    .enumerate()
                    .filter(|(i, d)| {
                        !skip.contains(i)
                            && ds
                                .iter()
                                .any(|e| in_file(e, cx.files.get(&d.input).copied()))
                    })
                    .map(|(i, _)| i)
                    .collect()
            };
            if broken.is_empty() {
                if let Some((name, ty)) = inferred
                    && !own
                    && ds.iter().any(|d| in_file(d, Some(cx.module)))
                {
                    self.tool_error(
                        &format!(
                            "the inferred type `{ty}` of `{name}` cannot be written as a type"
                        ),
                        &[&format!(
                            "write the type yourself: `let {name} : TYPE = ...`"
                        )],
                    );
                    return;
                }
                self.report(&cx, &ds, false);
                return;
            }
            skip.extend(broken);
        }
    }

    /// `a`, `b` (line 3): a definition, for a note.
    fn describe(&self, d: &Part) -> String {
        let line = self.inputs[d.input].line;
        if d.names.is_empty() {
            format!("the definition of line {line}")
        } else {
            format!("{} (line {line})", quoted(&d.names))
        }
    }

    /// The type of the expression `expr` of input `idx`, or `None` after
    /// reporting why it is not known.
    fn type_of(&mut self, idx: usize, expr: Range<usize>) -> Option<String> {
        let m = self.module(None, &[], None, Wrap::Probe, Some((idx, expr)));
        let (cx, result) = self.compile(&m, Want::Type, &self.opts, Some(idx));
        match result {
            Ok(c) => {
                self.report(&cx, &c.warnings, false);
                if c.ty.is_none() {
                    self.tool_error("the type of the expression is not known", &[]);
                }
                c.ty
            }
            Err(ds) => {
                self.report(&cx, &ds, false);
                None
            }
        }
    }

    /// Evaluates the expression `expr` of input `idx`: an action is run, a
    /// value with a way to show it is printed, and another value is
    /// evaluated and shown as `<value> : TYPE` (ADR-217).
    fn evaluate(&mut self, idx: usize, expr: Range<usize>) {
        let Some(ty) = self.type_of(idx, expr.clone()) else {
            return;
        };
        let how = if self.lang.is_action(&ty) {
            Wrap::Run
        } else {
            Wrap::Show
        };
        let m = self.module(None, &[], None, how, Some((idx, expr.clone())));
        let (cx, result) = self.compile(&m, Want::Program, &self.opts, Some(idx));
        let shown_errors = match result {
            Ok(c) => {
                self.report(&cx, &c.warnings, false);
                if let Some(p) = c.program {
                    let opts = self.opts.clone();
                    self.run(p, &cx, &opts);
                }
                return;
            }
            Err(ds) if how == Wrap::Show => ds,
            Err(ds) => {
                self.report(&cx, &ds, false);
                return;
            }
        };
        // No way to show it: evaluate it bound to the probe variable, which
        // the module forces. Not optimized, so that nothing that evaluates
        // it is removed as dead code.
        let mut opts = self.opts.clone();
        opts.opt_level = 0;
        let m = self.module(None, &[], None, Wrap::Force, Some((idx, expr)));
        let (pcx, result) = self.compile(&m, Want::Program, &opts, Some(idx));
        match result {
            Ok(c) => {
                self.report(&pcx, &c.warnings, false);
                if let Some(p) = c.program
                    && self.run(p, &pcx, &opts)
                {
                    self.say(format_args!("<value> : {ty}"));
                }
            }
            Err(_) => self.report(&cx, &shown_errors, false),
        }
    }

    /// Runs `main` of `p` (compiled with `opts`) on the machine of
    /// `--interp`, with an empty input and the real stdout and stderr.
    /// Whether it ended with 0.
    fn run(&mut self, p: Program, cx: &Ctx, opts: &Options) -> bool {
        let out = match pipeline::compile_core(p, "repl", opts, false) {
            Ok(o) => o,
            Err(ds) => {
                self.report(cx, &ds, true);
                return false;
            }
        };
        let io = Io::Streamed(Streams {
            stdin: Box::new(std::io::empty()),
            stdout: Box::new(Shared(self.out.clone())),
            stderr: Box::new(std::io::stderr()),
            terminal: [false, self.out_tty, std::io::stderr().is_terminal()],
        });
        let no_args: &[&str] = &[];
        let r = cirka_mir::execute_with(&out.mir, self.mode, no_args, io, u64::MAX, Some("repl"));
        self.flush_out();
        match r {
            Ok(r) => {
                self.last = Some(LastRun {
                    allocs: r.stats.allocs,
                    frees: r.stats.frees,
                    max_live: r.stats.max_live,
                    leaked: r.leaked,
                    steps: r.stats.steps,
                });
                if interp::leak_check(self.mode)
                    && let Some(l) = interp::leak_line(&r)
                {
                    eprint!("{l}");
                }
                if r.exit_code != 0 {
                    self.failed_runs += 1;
                }
                r.exit_code == 0
            }
            Err(e) => {
                let tool = self.lang.tool();
                interp::report_error(tool, &e, &mut self.em);
                // Its exit status is not 0. A stack overflow or a memory
                // error is written to the standard error directly, not
                // through the emitter, so only this counts it.
                self.failed_runs += 1;
                false
            }
        }
    }

    fn command(&mut self, idx: usize, text: &str) -> Flow {
        match parse_command(text) {
            Command::Quit => return Flow::Quit,
            Command::Type(r) => {
                if let Some(ty) = self.type_of(idx, r.clone()) {
                    let expr = text.get(r).unwrap_or("").trim().to_string();
                    self.say(format_args!("{}", self.lang.type_line(&expr, &ty)));
                }
            }
            Command::Check => self.check(false),
            Command::Verify => self.check(true),
            Command::Load(path) => self.load(Path::new(&path)),
            Command::Reload => self.reload(),
            Command::Stats => match self.last {
                Some(l) => self.say(format_args!(
                    "allocations: {}\nfrees: {}\nmost live: {}\nleaked: {}\nsteps: {}",
                    l.allocs, l.frees, l.max_live, l.leaked, l.steps
                )),
                None => self.say(format_args!("no evaluation yet")),
            },
            Command::Help => self.say(format_args!("{HELP}")),
            Command::Missing(c) => self.tool_error(&format!("`{c}` needs an argument"), &[]),
            Command::Extra(c) => self.tool_error(&format!("`{c}` takes no argument"), &[]),
            Command::Unknown(c) => self.tool_error(
                &format!("unknown command `{c}`"),
                &["`:help` lists the commands"],
            ),
        }
        Flow::Go
    }

    /// `:check` and `:verify`: the session as `check` checks a program
    /// (the tests in it too, no optimization), with `--contracts=verify`
    /// for `:verify`. Prints `ok` when there are no errors.
    fn check(&mut self, verify: bool) {
        let mut opts = self.opts.clone();
        opts.tests = SourceTests::Check;
        opts.opt_level = 0;
        if verify {
            match self.lang.verify_flag() {
                Some(f) => opts.frontend_flags.push(f.to_string()),
                None => {
                    let tool = self.lang.tool();
                    self.tool_error(&format!("`:verify` is not available in `{tool} repl`"), &[]);
                    return;
                }
            }
        }
        let m = self.module(None, &[], None, Wrap::Unit, None);
        let (cx, result) = self.compile(&m, Want::Program, &opts, None);
        match result {
            Ok(c) => {
                self.report(&cx, &c.warnings, true);
                let ok = match c.program {
                    Some(p) => match pipeline::compile_core(p, "repl", &opts, false) {
                        Ok(_) => true,
                        Err(ds) => {
                            self.report(&cx, &ds, true);
                            false
                        }
                    },
                    None => true,
                };
                if ok {
                    self.say(format_args!("ok"));
                }
            }
            Err(ds) => self.report(&cx, &ds, true),
        }
    }

    /// `:load FILE`: the file becomes the base, and the imports and
    /// definitions are dropped. When it does not check, the session stays
    /// as it was.
    pub fn load(&mut self, path: &Path) {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => {
                self.tool_error(&format!("cannot read {}: {e}", path.display()), &[]);
                return;
            }
        };
        let module = match self.lang.base_module(path, &text) {
            Ok(m) => m,
            Err(e) => {
                self.tool_error(&e, &[]);
                return;
            }
        };
        let old_base = self.base.replace(Base {
            path: path.to_path_buf(),
            module,
            text,
        });
        let old_imports = std::mem::take(&mut self.imports);
        let old_defs = std::mem::take(&mut self.defs);
        let m = self.module(None, &[], None, Wrap::Unit, None);
        let opts = self.checking();
        let (cx, result) = self.compile(&m, Want::Program, &opts, None);
        match result {
            Ok(c) => self.report(&cx, &c.warnings, true),
            Err(ds) => {
                self.report(&cx, &ds, true);
                self.base = old_base;
                self.imports = old_imports;
                self.defs = old_defs;
            }
        }
    }

    /// `:reload`: reads the base again and keeps the definitions. When
    /// the session does not check with the new text, it keeps the old.
    fn reload(&mut self) {
        let Some(base) = self.base.clone() else {
            self.tool_error("no file is loaded", &["load one with `:load FILE`"]);
            return;
        };
        let text = match std::fs::read_to_string(&base.path) {
            Ok(t) => t,
            Err(e) => {
                self.tool_error(&format!("cannot read {}: {e}", base.path.display()), &[]);
                return;
            }
        };
        let module = match self.lang.base_module(&base.path, &text) {
            Ok(m) => m,
            Err(e) => {
                self.tool_error(&e, &[]);
                return;
            }
        };
        self.base = Some(Base {
            path: base.path.clone(),
            module,
            text,
        });
        let m = self.module(None, &[], None, Wrap::Unit, None);
        let opts = self.checking();
        let (cx, result) = self.compile(&m, Want::Program, &opts, None);
        match result {
            Ok(c) => self.report(&cx, &c.warnings, true),
            Err(ds) => {
                self.report(&cx, &ds, true);
                self.base = Some(base);
            }
        }
    }

    /// Checks the empty session: the options and the libraries. Whether it
    /// has no errors.
    fn start(&mut self) -> bool {
        let m = self.module(None, &[], None, Wrap::Unit, None);
        let opts = self.checking();
        let (cx, result) = self.compile(&m, Want::Program, &opts, None);
        match result {
            Ok(_) => true,
            Err(ds) => {
                self.report(&cx, &ds, true);
                false
            }
        }
    }
}

// ---------------------------------------------------------------------
// The command

/// The options of `<tool> repl [options] [FILE]`: those of `run --interp`
/// that make sense without a build.
pub struct ReplArgs {
    pub opts: Options,
    pub mode: RunMode,
    pub file: Option<PathBuf>,
}

/// Parses the arguments after `repl`.
pub fn parse_args(tool: &str, args: &[String]) -> Result<ReplArgs, String> {
    let mut opts = Options::new("repl");
    // The program runs on the MIR (as with `--interp`); what the checks
    // write goes to a directory of the process, not to the work directory.
    opts.skip_llvm = true;
    opts.build_dir = std::env::temp_dir().join(format!("{tool}-repl-{}", std::process::id()));
    let mut mode = RunMode::Fast;
    let mut file = None;
    for a in args {
        match a.as_str() {
            "-O0" => opts.opt_level = 0,
            "-O1" => opts.opt_level = 1,
            "-O2" | "-O3" | "--release" => opts.opt_level = 2,
            "--interp" => mode = RunMode::Fast,
            s if s.starts_with("--interp=") => {
                let v = &s["--interp=".len()..];
                mode = RunMode::parse(v).ok_or_else(|| {
                    format!("unknown interpreter mode `{v}` (expected `fast` or `safe`)")
                })?;
            }
            "--time-passes" => opts.time_passes = true,
            s if s.starts_with("--error-format=") => {
                let v = &s["--error-format=".len()..];
                opts.error_format = ErrorFormat::from_name(v)
                    .ok_or_else(|| cirka_diagnostics::json::unknown_format(v))?;
            }
            // Options of `build` and of native runs: the repl builds nothing.
            s if [
                "--runtime=",
                "--build-dir=",
                "--dump=",
                "--emit=",
                "--filter=",
            ]
            .iter()
            .any(|p| s.starts_with(p)) =>
            {
                return Err(format!("`{s}` is not an option of `repl`"));
            }
            // Front end options are checked by the front end.
            s if s.starts_with("--") && s.contains('=') => opts.frontend_flags.push(s.to_string()),
            s if s.starts_with('-') => return Err(format!("unknown option `{s}` of `repl`")),
            s => {
                if file.is_some() {
                    return Err(format!("unexpected argument `{s}`"));
                }
                file = Some(PathBuf::from(s));
            }
        }
    }
    Ok(ReplArgs { opts, mode, file })
}

/// Entry point of `<tool> repl` (`args` after `repl`): reads inputs from
/// stdin until `:quit` or its end, and ends with 0 (2 for a usage error,
/// 1 when the options or the libraries do not check). An internal error
/// of the compiler is reported by the panic hook and ends the process (the
/// workspace builds with `panic = "abort"`).
pub fn main(lang: &dyn Language, usage: &str, args: &[String]) -> ExitCode {
    let format = cirka_diagnostics::json::error_format_in(args);
    cirka_diagnostics::install_ice_hook_with(lang.tool(), format);
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(STACK_SIZE)
            .spawn_scoped(s, || {
                cirka_diagnostics::stack::set_budget(STACK_SIZE);
                repl(lang, usage, args, format)
            })
            // Only a build that unwinds can fail to join.
            .map(|h| h.join().unwrap_or(ExitCode::from(101)))
            .unwrap_or_else(|_| repl(lang, usage, args, format))
    })
}

fn repl(lang: &dyn Language, usage: &str, args: &[String], format: ErrorFormat) -> ExitCode {
    let a = match parse_args(lang.tool(), args) {
        Ok(a) => a,
        Err(e) => {
            let mut em = Emitter::new(format);
            em.tool_error(lang.tool(), &e, &[], &[usage]);
            em.finish();
            return ExitCode::from(2);
        }
    };
    let build_dir = a.opts.build_dir.clone();
    let code = session(lang, a);
    let _ = std::fs::remove_dir_all(&build_dir);
    code
}

fn session(lang: &dyn Language, a: ReplArgs) -> ExitCode {
    let tty = std::io::stdin().is_terminal();
    let stdin = std::io::stdin();
    ExitCode::from(run_session(
        lang,
        a,
        stdin.lock(),
        tty,
        stdout_out(),
        std::io::stdout().is_terminal(),
    ))
}

/// Runs a session on the inputs read from `input`, writing its standard
/// output to `out` (`out_tty`: whether that is a terminal). With `prompt`
/// (a terminal), the banner and the prompts are written to the process's
/// stdout. Returns the exit status: 0 at `:quit` and at the end of the
/// input, 1 when the options or the libraries do not check. This is what
/// `<tool> repl` does, with the streams given: the user guide's doctest
/// runs the transcripts of its pages with it (ADR-224).
pub fn run_session<R: BufRead>(
    lang: &dyn Language,
    a: ReplArgs,
    input: R,
    prompt: bool,
    out: Out,
    out_tty: bool,
) -> u8 {
    run_session_counted(lang, a, input, prompt, out, out_tty).0
}

/// [`run_session`], and how many errors the session reported (to the
/// standard error: diagnostics and tool errors) plus how many runs did not
/// end with exit code 0 (a stack overflow, a memory error or a fault of the
/// machine included). Notes and warnings are not counted. The user guide's
/// doctest fails a transcript that reports one.
pub fn run_session_counted<R: BufRead>(
    lang: &dyn Language,
    a: ReplArgs,
    input: R,
    prompt: bool,
    out: Out,
    out_tty: bool,
) -> (u8, usize) {
    let mut s = Session::with_output(lang, a.opts, a.mode, out, out_tty);
    if prompt {
        s.say(format_args!("{}", lang.banner()));
    }
    if !s.start() {
        s.em.finish();
        return (1, s.em.error_count() + s.failed_runs);
    }
    if let Some(f) = &a.file {
        s.load(f);
    }
    let mut reader = Reader::new(input, prompt, lang.line_comment());
    while let Some((line, text)) = reader.next_input() {
        let idx = s.inputs.len();
        s.inputs.push(Text { line, text });
        // An internal error of the compiler ends the process: the hook has
        // reported it, and the workspace builds with `panic = "abort"`, so
        // there is nothing to recover.
        let flow = s.input(idx);
        s.flush_out();
        if flow == Flow::Quit {
            break;
        }
    }
    s.em.finish();
    (0, s.em.error_count() + s.failed_runs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs(text: &str) -> Vec<(usize, String)> {
        let mut r = Reader::new(text.as_bytes(), false, "--");
        std::iter::from_fn(|| r.next_input()).collect()
    }

    #[test]
    fn an_input_ends_with_its_line_unless_it_goes_on() {
        assert!(!continues("1 + 2\n", "--"));
        assert!(continues("fn f(x : Int) -> Int {\n", "--"));
        assert!(continues("f (1,\n", "--"));
        assert!(continues("[1, 2\n", "--"));
        assert!(continues("x =\n", "--"));
        assert!(continues("x = -- the value\n", "--"));
        assert!(!continues("fn f() -> Int { 1 }\n", "--"));
        // Brackets in strings, characters and comments do not count.
        assert!(!continues("putStrLn \"(\"\n", "--"));
        assert!(!continues("f '(' '\\''\n", "--"));
        assert!(!continues("1 -- (\n", "--"));
        // `-->` is an operator, not a comment.
        assert!(continues("a --> (\n", "--"));
        // A prime in a name is not a character.
        assert!(continues("f x' = (\n", "--"));
        // `==` ends with `=`: the input goes on.
        assert!(continues("x ==\n", "--"));
        // A closing bracket too many ends it.
        assert!(!continues(")\n", "--"));
    }

    #[test]
    fn lines_start_at_their_depth() {
        let t = "fn a() {\n  1\n}\nfn b() {}\n";
        assert_eq!(line_starts(t, "--"), vec![(0, 0), (9, 1), (13, 1), (15, 0)]);
        // A bracket in a string or a comment does not count.
        assert_eq!(
            line_starts("x = \"(\"\ny -- (\nz\n", "--"),
            vec![(0, 0), (8, 0), (15, 0)]
        );
        assert!(line_starts("", "--").is_empty());
    }

    #[test]
    fn the_reader_splits_the_inputs() {
        let got = inputs(
            "1 + 2\n\
             fn f(x : Int) -> Int {\n  x + 1\n}\n\
             :type f\n\
             \n\
             :{\nfn g() -> Int {\n\n  2 }\n:}\n\
             let y =\n  3\n\
             (open\n\nlast",
        );
        assert_eq!(
            got,
            vec![
                (1, "1 + 2\n".to_string()),
                (2, "fn f(x : Int) -> Int {\n  x + 1\n}\n".to_string()),
                (5, ":type f\n".to_string()),
                (6, "\n".to_string()),
                (8, "fn g() -> Int {\n\n  2 }\n".to_string()),
                (12, "let y =\n  3\n".to_string()),
                // An empty line ends an input that goes on.
                (14, "(open\n".to_string()),
                // The last line needs no line break.
                (16, "last\n".to_string()),
            ]
        );
        // A block that the input ends is an input.
        assert_eq!(inputs(":{\nx\n"), vec![(2, "x\n".to_string())]);
        assert!(inputs("").is_empty());
        // Not UTF-8: replaced, not an error that ends the loop.
        let mut r = Reader::new(&b"\xff\n2\n"[..], false, "--");
        assert_eq!(r.next_input(), Some((1, "\u{fffd}\n".to_string())));
        assert_eq!(r.next_input(), Some((2, "2\n".to_string())));
    }

    #[test]
    fn commands_are_parsed() {
        assert_eq!(parse_command(":quit\n"), Command::Quit);
        assert_eq!(parse_command(":q"), Command::Quit);
        assert_eq!(parse_command("  :check  "), Command::Check);
        assert_eq!(parse_command(":verify"), Command::Verify);
        assert_eq!(parse_command(":stats"), Command::Stats);
        assert_eq!(parse_command(":reload"), Command::Reload);
        assert_eq!(parse_command(":help"), Command::Help);
        let t = " :type  f 1 \n";
        let Command::Type(r) = parse_command(t) else {
            panic!("not :type");
        };
        assert_eq!(&t[r], "f 1");
        assert_eq!(parse_command(":t x"), Command::Type(3..4));
        assert_eq!(
            parse_command(":load dir/A.cirka"),
            Command::Load("dir/A.cirka".to_string())
        );
        assert_eq!(parse_command(":type"), Command::Missing(":type"));
        assert_eq!(parse_command(":load "), Command::Missing(":load"));
        assert_eq!(parse_command(":check x"), Command::Extra(":check"));
        assert_eq!(
            parse_command(":bogus 1"),
            Command::Unknown(":bogus".to_string())
        );
        assert_eq!(parse_command(":"), Command::Unknown(":".to_string()));
    }

    #[test]
    fn spans_of_the_module_map_to_the_inputs() {
        let module = FileId(5);
        let input = FileId(2);
        // The input's text is at 10..20 of the module, from its offset 3;
        // its file is padded with 4 bytes.
        let segs = [Segment {
            start: 10,
            end: 20,
            input: 0,
            offset: 3,
        }];
        let files: HashMap<usize, (FileId, usize)> = [(0, (input, 4))].into_iter().collect();
        // A newline at 0, the wrap's text up to the `(` at 9 (as in
        // `it = (`), the input at 10..20 and `)` after it.
        let text = &format!("\n{}(0123456789\n)\n", "g".repeat(8));
        let map = |s: u32, e: u32| map_span(Span::new(module, s, e), module, text, &segs, &files);
        assert_eq!(map(12, 15), Span::new(input, 9, 12));
        // Cut at the end of the input; a span at its end stays there.
        assert_eq!(map(18, 25), Span::new(input, 15, 17));
        assert_eq!(map(20, 20), Span::new(input, 17, 17));
        // Generated code and other files stay as they are.
        assert_eq!(map(2, 4), Span::new(module, 2, 4));
        let other = Span::new(FileId(1), 12, 15);
        assert_eq!(map_span(other, module, text, &segs, &files), other);
        // A parenthesised expression: its span starts at the `(` of the
        // wrap, one byte before the input, and reaches past its end.
        assert_eq!(map(9, 21), Span::new(input, 7, 17));
        assert_eq!(map(9, 15), Span::new(input, 7, 12));
        // A span of the whole module, or one that does not reach into the
        // input, is not mapped.
        assert_eq!(map(0, 21), Span::new(module, 0, 21));
        assert_eq!(map(8, 10), Span::new(module, 8, 10));
    }

    #[test]
    fn repl_options() {
        let args = |s: &str| -> Vec<String> { s.split_whitespace().map(String::from).collect() };
        let a = parse_args(
            "cirka",
            &args("--interp=safe -O0 --contracts=check A.cirka"),
        )
        .unwrap();
        assert_eq!(a.mode, RunMode::Safe);
        assert_eq!(a.opts.opt_level, 0);
        assert!(a.opts.skip_llvm);
        assert_eq!(a.opts.frontend_flags, ["--contracts=check"]);
        assert_eq!(a.file, Some(PathBuf::from("A.cirka")));
        let a = parse_args("cirka", &[]).unwrap();
        assert_eq!((a.mode, a.opts.opt_level, a.file), (RunMode::Fast, 2, None));
        assert!(parse_args("cirka", &args("--bogus")).is_err());
        assert!(parse_args("cirka", &args("A B")).is_err());
        assert!(parse_args("cirka", &args("--interp=slow")).is_err());
        // Options of `build` and of native runs.
        for o in [
            "--runtime=debug",
            "--build-dir=x",
            "--dump=tt",
            "--emit=llvm",
            "--emit=obj",
            "--emit=staticlib",
            "--emit=cdylib",
        ] {
            assert!(parse_args("cirka", &args(o)).is_err(), "{o}");
        }
    }
}
