//! `achc bindgen` / `cirka bindgen` (08-ffi.md §6).

use crate::model::Globs;
use crate::{Env, Lang, Options, Syntax, generate, print};
use cirka_diagnostics::json::{Emitter, ErrorFormat, error_format_in, unknown_format};
use cirka_diagnostics::{Diagnostic, Severity, SourceMap, Span};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "usage: TOOL bindgen [options] HEADER.h [-o FILE] [-- CLANG-ARGS...]
  --allowlist=PATTERNS  names of the declarations to output, with the types
                        they use (`|`-separated globs, `*` any text)
  --file=PATTERNS       paths of the files whose declarations to output
  --pure=PATTERNS       functions declared without IO
  --link=LIB            a library to link
  --module=NAME         the module name
  --extern              aCHC: an `extern \"C\"` block instead of `foreign import`s
                        (CirkaLang always writes an extern block)
  --error-format=FORMAT errors as text (`human`, the default) or as JSON lines (`json`)
";

const CLANG_USAGE: &str = "  -I DIR  -D NAME[=V]  -U NAME   passed to clang";

/// The usage text of `TOOL bindgen`. `cirka bindgen` also has `--syntax=`,
/// whose default is `default`.
fn usage(tool: &str, lang: Lang, default: Syntax) -> String {
    let mut u = USAGE.replace("TOOL", tool);
    if lang == Lang::Cirka {
        u += &format!(
            "  --syntax=legacy|v2    the syntax of the module (default: {})\n",
            default.name()
        );
    }
    u + CLANG_USAGE
}

/// The arguments of `bindgen`.
#[derive(Debug)]
pub struct Args {
    pub opts: Options,
    pub output: Option<PathBuf>,
    /// The value of `--syntax=`, which the CLI ([`main_with_format`])
    /// checks: it knows whether the tool writes CirkaLang.
    pub syntax: Option<String>,
    /// `--error-format=human|json` (FEAT-0306).
    pub error_format: ErrorFormat,
}

/// Parses the arguments after `bindgen`.
pub fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut opts = Options::default();
    let mut output = None;
    let mut header = None;
    let mut syntax = None;
    let mut error_format = ErrorFormat::Human;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let value = |p: &str| a.strip_prefix(p).map(str::to_string);
        match a.as_str() {
            "-o" => output = Some(PathBuf::from(it.next().ok_or("`-o` needs a file name")?)),
            "--" => opts.clang_args.extend(it.by_ref().cloned()),
            "-I" | "-D" | "-U" | "-include" | "-isystem" => {
                let v = it
                    .next()
                    .ok_or_else(|| format!("`{a}` needs an argument"))?;
                opts.clang_args.push(a.clone());
                opts.clang_args.push(v.clone());
            }
            s if s.starts_with("-I") || s.starts_with("-D") || s.starts_with("-U") => {
                opts.clang_args.push(s.to_string())
            }
            s if s.starts_with("--allowlist=") => {
                opts.allowlist = value("--allowlist=").map(|v| Globs::parse(&v))
            }
            s if s.starts_with("--file=") => {
                opts.files = value("--file=").map(|v| Globs::parse(&v))
            }
            s if s.starts_with("--pure=") => opts.pure = value("--pure=").map(|v| Globs::parse(&v)),
            s if s.starts_with("--link=") => opts.links.extend(value("--link=")),
            s if s.starts_with("--module=") => opts.module = value("--module="),
            "--extern" => opts.extern_block = true,
            s if s.starts_with("--syntax=") => syntax = value("--syntax="),
            s if s.starts_with("--error-format=") => {
                let v = &s["--error-format=".len()..];
                error_format = ErrorFormat::from_name(v).ok_or_else(|| unknown_format(v))?;
            }
            s if s.starts_with('-') => return Err(format!("unknown option `{s}`")),
            s => {
                if header.is_some() {
                    return Err(format!("unexpected argument `{s}`"));
                }
                header = Some(PathBuf::from(s));
            }
        }
    }
    opts.header = header.ok_or("no header file")?;
    Ok(Args {
        opts,
        output,
        syntax,
        error_format,
    })
}

/// The syntax that `TOOL bindgen` writes: the one `given` with
/// `--syntax=`, else `default`. aCHC writes Haskell, which has one: any
/// `--syntax=` is an error there, whatever its value.
fn syntax_for(lang: Lang, given: Option<&str>, default: Syntax) -> Result<Syntax, String> {
    match (lang, given) {
        (Lang::Haskell, Some(_)) => {
            Err("`--syntax` is an option of `cirka bindgen`: aCHC writes Haskell".into())
        }
        (_, Some(v)) => Syntax::from_name(v).ok_or_else(|| {
            format!("unknown syntax mode in `--syntax={v}`: use `--syntax=legacy` or `--syntax=v2`")
        }),
        (_, None) => Ok(default),
    }
}

/// The Haskell module name for the output file `p` (`math.hs` → `Math`).
fn module_of(p: &Path) -> Option<String> {
    let stem = p.file_stem()?.to_str()?;
    let s: String = stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let s = crate::print_hs::capitalized(&s);
    s.starts_with(|c: char| c.is_ascii_uppercase()).then_some(s)
}

/// Formats CirkaLang in the v2 syntax: the canonical form of `cirka fmt`
/// (open item 32 of 12-cirkalang.md §9.1). This crate does not depend on
/// the formatter, which `cirka` passes ([`main_with_format`]). The error
/// says why the text cannot be formatted.
pub type FormatV2 = fn(&str) -> Result<String, String>;

/// `TOOL bindgen ARGS`: writes the declarations of the header in the
/// language of the tool (CirkaLang in the legacy syntax without
/// `--syntax=`).
pub fn main(tool: &str, args: &[String], lang: Lang) -> ExitCode {
    main_with_default(tool, args, lang, Syntax::Legacy)
}

/// [`main`], writing CirkaLang in the syntax `default` without
/// `--syntax=`, as it is printed (without a formatter). The errors are
/// written in the format of `--error-format=`.
pub fn main_with_default(tool: &str, args: &[String], lang: Lang, default: Syntax) -> ExitCode {
    main_with_format(tool, args, lang, default, None)
}

/// [`main_with_default`], writing the v2 syntax formatted by `format_v2`.
/// `cirka bindgen` is this, with the compiler's default syntax and the
/// formatter of `cirka fmt`, so that what it writes is in the canonical
/// form (open item 32 of 12-cirkalang.md §9.1). The legacy syntax and
/// Haskell are written as they are printed.
pub fn main_with_format(
    tool: &str,
    args: &[String],
    lang: Lang,
    default: Syntax,
    format_v2: Option<FormatV2>,
) -> ExitCode {
    let mut em = Emitter::new(error_format_in(args));
    let code = run(tool, args, lang, default, format_v2, &mut em);
    em.finish();
    code
}

fn run(
    tool: &str,
    args: &[String],
    lang: Lang,
    default: Syntax,
    format_v2: Option<FormatV2>,
    em: &mut Emitter,
) -> ExitCode {
    let who = format!("{tool} bindgen");
    let mut usage_error = |e: String| {
        em.tool_error(&who, &e, &[], &[&usage(tool, lang, default)]);
        ExitCode::from(2)
    };
    let mut a = match parse_args(args) {
        Ok(a) => a,
        Err(e) => return usage_error(e),
    };
    a.opts.syntax = match syntax_for(lang, a.syntax.as_deref(), default) {
        Ok(s) => s,
        Err(e) => return usage_error(e),
    };
    if lang == Lang::Haskell && a.opts.module.is_none() {
        a.opts.module = a.output.as_deref().and_then(module_of);
    }
    let h = match generate(&Env::from_env(), &a.opts) {
        Ok(h) => h,
        Err(es) => {
            match em.format() {
                ErrorFormat::Human => {
                    for e in es {
                        eprintln!("{e}");
                    }
                    em.tool_error(&who, "no declarations written", &[], &[]);
                }
                // The errors are the diagnostics; the summary counts them.
                ErrorFormat::Json => {
                    let mut sm = SourceMap::new();
                    for e in &es {
                        let d = clang_diagnostic(&mut sm, e);
                        em.emit(&d, &sm);
                    }
                }
            }
            return ExitCode::from(1);
        }
    };
    let text = print(&h, &a.opts, lang, &a.opts.header.display().to_string());
    let text = match format_v2 {
        Some(f) if lang == Lang::Cirka && a.opts.syntax == Syntax::V2 => formatted(text, f, em),
        _ => text,
    };
    match &a.output {
        Some(p) => {
            if let Err(e) = std::fs::write(p, text) {
                em.tool_error(
                    &who,
                    &format!("cannot write {}: {e}", p.display()),
                    &[],
                    &[],
                );
                return ExitCode::from(1);
            }
        }
        None => print!("{text}"),
    }
    ExitCode::SUCCESS
}

/// `text` formatted by `format_v2`. When it cannot be (a bug of bindgen
/// or of the formatter), `text` as it is, with a warning: the declarations
/// are complete, only their layout is not the canonical one.
fn formatted(text: String, format_v2: FormatV2, em: &mut Emitter) -> String {
    match format_v2(&text) {
        Ok(t) => t,
        Err(why) => {
            let d = Diagnostic::warning("the declarations are written unformatted")
                .with_note(format!(
                    "the formatter of the v2 syntax (`cirka fmt`) cannot format them: {why}"
                ))
                .with_help(
                    "the declarations are complete, only their layout differs; please report \
                     it with the header",
                );
            em.emit(&d, &SourceMap::new());
            text
        }
    }
}

/// An error of [`generate`] as a diagnostic: clang's `FILE:LINE:COL:
/// SEVERITY: MESSAGE` gets a label at that place (the file is read into
/// `sm`; clang's column counts bytes), anything else none (and loses its
/// `error: `).
fn clang_diagnostic(sm: &mut SourceMap, text: &str) -> Diagnostic {
    let plain = |m: &str| Diagnostic::error(m.strip_prefix("error: ").unwrap_or(m));
    let Some((pos, sev, msg)) = ["fatal error", "error", "warning", "note"]
        .into_iter()
        .filter_map(|sev| {
            let p = text.find(&format!(": {sev}: "))?;
            Some((p, sev, &text[p + sev.len() + 4..]))
        })
        .min_by_key(|(p, ..)| *p)
    else {
        return plain(text);
    };
    let severity = match sev {
        "warning" => Severity::Warning,
        "note" => Severity::Note,
        _ => Severity::Error,
    };
    let mut parts = text[..pos].rsplitn(3, ':');
    let (Some(col), Some(line), Some(file)) = (parts.next(), parts.next(), parts.next()) else {
        return plain(text);
    };
    let (Ok(line), Ok(col)) = (line.parse::<usize>(), col.parse::<usize>()) else {
        return plain(text);
    };
    let d = Diagnostic::new(severity, msg);
    let Ok(src) = std::fs::read_to_string(file) else {
        return d;
    };
    if line == 0 || col == 0 {
        return d;
    }
    let id = sm.add(file, src);
    let f = sm.file(id);
    if line > f.line_count() {
        return d;
    }
    let start = f.line_start(line - 1);
    let len = f.line_text(line - 1).len() as u32;
    let at = start + (col as u32 - 1).min(len);
    d.with_label(Span::new(id, at, at), "")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Result<Args, String> {
        parse_args(&s.split_whitespace().map(String::from).collect::<Vec<_>>())
    }

    #[test]
    fn arguments() {
        let a =
            args("--allowlist=vk* -I inc -DX=1 h.h -o out.hs --link=vulkan -- -std=c11").unwrap();
        assert_eq!(a.opts.header, PathBuf::from("h.h"));
        assert_eq!(a.output, Some(PathBuf::from("out.hs")));
        assert_eq!(a.opts.clang_args, ["-I", "inc", "-DX=1", "-std=c11"]);
        assert_eq!(a.opts.links, ["vulkan"]);
        assert!(a.opts.allowlist.unwrap().matches("vkCreateInstance"));
        assert!(!a.opts.extern_block);
        assert!(args("--extern h.h").unwrap().opts.extern_block);
        assert!(args("h.h g.h").is_err());
        assert!(args("--bogus h.h").is_err());
        assert!(args("").is_err());
        // The syntax of the CirkaLang output: `--syntax=` is kept as it is
        // given, for the tool to check.
        let a = args("h.h").unwrap();
        assert_eq!((a.syntax, a.opts.syntax), (None, Syntax::Legacy));
        let a = args("--syntax=v2 h.h").unwrap();
        assert_eq!(a.syntax.as_deref(), Some("v2"));
        assert_eq!(
            args("--syntax=bogus h.h").unwrap().syntax.as_deref(),
            Some("bogus")
        );
        assert!(args("--syntax h.h").is_err());
        // The format of the errors (FEAT-0306).
        assert_eq!(args("h.h").unwrap().error_format, ErrorFormat::Human);
        assert_eq!(
            args("--error-format=json h.h").unwrap().error_format,
            ErrorFormat::Json
        );
        assert_eq!(
            args("--error-format=xml h.h").unwrap_err(),
            "unknown error format `xml` (expected `human` or `json`)"
        );
        assert_eq!(syntax_for(Lang::Cirka, None, Syntax::V2), Ok(Syntax::V2));
        assert_eq!(
            syntax_for(Lang::Cirka, None, Syntax::Legacy),
            Ok(Syntax::Legacy)
        );
        assert_eq!(
            syntax_for(Lang::Cirka, Some("legacy"), Syntax::V2),
            Ok(Syntax::Legacy)
        );
        assert_eq!(
            syntax_for(Lang::Cirka, Some("v2"), Syntax::Legacy),
            Ok(Syntax::V2)
        );
        for v in ["bogus", ""] {
            let e = syntax_for(Lang::Cirka, Some(v), Syntax::Legacy).unwrap_err();
            assert!(
                e.contains(&format!("unknown syntax mode in `--syntax={v}`")),
                "{e}"
            );
        }
        assert_eq!(
            syntax_for(Lang::Haskell, None, Syntax::Legacy),
            Ok(Syntax::Legacy)
        );
        // aCHC rejects every `--syntax=` alike: it never suggests one.
        for v in ["v2", "legacy", "bogus"] {
            let e = syntax_for(Lang::Haskell, Some(v), Syntax::Legacy).unwrap_err();
            assert!(e.contains("is an option of `cirka bindgen`"), "{v}: {e}");
            assert!(!e.contains("--syntax=legacy"), "{v}: {e}");
        }
        // Only `cirka bindgen` shows `--syntax=`, with its default.
        assert!(usage("cirka", Lang::Cirka, Syntax::V2).contains("--syntax=legacy|v2"));
        assert!(usage("cirka", Lang::Cirka, Syntax::V2).contains("(default: v2)"));
        assert!(!usage("achc", Lang::Haskell, Syntax::Legacy).contains("--syntax"));
        assert!(usage("achc", Lang::Haskell, Syntax::Legacy).ends_with("passed to clang"));
        assert_eq!(
            module_of(Path::new("dir/vulkan-core.hs")).as_deref(),
            Some("Vulkan_core")
        );
        assert!(usage("achc", Lang::Haskell, Syntax::Legacy).contains("--error-format="));
    }

    /// The v2 output is formatted by the formatter that `cirka` passes
    /// (open item 32 of 12-cirkalang.md §9.1). When it fails, the text is
    /// written as it is, with a warning (in each error format).
    #[test]
    fn v2_output_falls_back_to_the_printed_text() {
        use cirka_diagnostics::Style;
        let mut em = Emitter::buffered(ErrorFormat::Human, Style::Plain);
        let upper: FormatV2 = |t| Ok(t.to_uppercase());
        assert_eq!(formatted("fn f;\n".into(), upper, &mut em), "FN F;\n");
        assert_eq!(em.take_output(), "");
        let fail: FormatV2 = |_| Err("expected `;` (line 2, column 3)".into());
        assert_eq!(formatted("fn f\n".into(), fail, &mut em), "fn f\n");
        assert_eq!(
            em.take_output(),
            "warning: the declarations are written unformatted\n  \
             = note: the formatter of the v2 syntax (`cirka fmt`) cannot format them: expected \
             `;` (line 2, column 3)\n  \
             = help: the declarations are complete, only their layout differs; please report \
             it with the header\n"
        );
        assert_eq!((em.error_count(), em.warning_count()), (0, 1));
        let mut em = Emitter::buffered(ErrorFormat::Json, Style::Plain);
        assert_eq!(formatted("fn f\n".into(), fail, &mut em), "fn f\n");
        let out = em.take_output();
        assert!(
            out.contains("\"severity\":\"warning\"") && out.contains("line 2, column 3"),
            "{out}"
        );
    }

    /// clang's messages get a label at their place (byte columns), others
    /// none (FEAT-0306).
    #[test]
    fn clang_messages_become_labels() {
        let dir = std::env::temp_dir().join(format!("bindgen-json-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let h = dir.join("h.h");
        std::fs::write(&h, "int x;\n/* \u{3042} */ foo y;\n").unwrap();
        let mut sm = SourceMap::new();
        // `foo` is at byte 10 of line 2 (`あ` has 3 bytes), column 9.
        let text = format!("{}:2:11: error: unknown type name 'foo'", h.display());
        let d = clang_diagnostic(&mut sm, &text);
        assert_eq!(d.message, "unknown type name 'foo'");
        assert!(d.is_error());
        let sp = d.primary_span().unwrap();
        assert_eq!((sp.start, sp.end), (17, 17));
        assert_eq!(sm.file(sp.file).line_col(sp.start), (2, 9));
        // A column past the end of the line is clamped to it.
        let d = clang_diagnostic(&mut sm, &format!("{}:1:99: fatal error: x", h.display()));
        assert_eq!(d.primary_span().map(|s| s.start), Some(6));
        let d = clang_diagnostic(&mut sm, &format!("{}:9:1: error: x", h.display()));
        assert!(d.labels.is_empty());
        let d = clang_diagnostic(&mut sm, "error: cannot read missing.h");
        assert_eq!(d.message, "cannot read missing.h");
        assert!(d.labels.is_empty() && d.is_error());
        let d = clang_diagnostic(&mut sm, "nowhere.h:3:4: error: no file");
        assert_eq!(d.message, "no file");
        assert!(d.labels.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
