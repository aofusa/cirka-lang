//! `cirka`: the CirkaLang command line driver.

use std::process::ExitCode;

const USAGE: &str =
    "usage: cirka <build|run|check|test> [options] FILE.cirka | DIR (with cirka.toml) | FILE.core
  --dump=rn,tt also writes the resolved program and the elaborated TT
  --time-passes prints how long each stage takes
  --target=TRIPLE generates code for x86_64-unknown-linux-gnu (the default, or CIRKA_TARGET),
       x86_64-apple-darwin, aarch64-apple-darwin or x86_64-pc-windows-msvc; for now only the
       default links, and the other targets need --emit=llvm or --emit=obj
  --error-format=human|json writes the diagnostics as text (default) or as JSON lines on stderr
  --extern-items=all also checks the items of extern blocks that the program does not use
  --syntax=legacy|v2 chooses the syntax of the program's own modules, over `syntax` in its
       cirka.toml (default: that key, else v2); dependencies keep theirs
  test [--filter=S] runs the `test` declarations, each in its own process
       cirka bindgen [options] HEADER.h [-o FILE.cirka] (extern declarations for a C header,
       in the syntax of --syntax=legacy|v2, default v2 as for programs)
       cirka fmt [--check] [--stdout] [--to-v2] [FILES...] (writes the v2 syntax in its canonical
       form; --to-v2 converts the legacy syntax to it)
       cirka lint [--fix] [--syntax=legacy|v2] FILES... (the warnings of the linter for the files
       and directories, with --error-format=human|json; --fix writes the safe fixes)
       cirka lsp [--stdio] (the language server, LSP on stdin and stdout)
       cirka repl [--interp[=fast|safe]] [-O0|-O1|-O2|-O3|--release] [--time-passes]
       [--error-format=human|json] [--NAME=VALUE] [FILE.cirka] (reads definitions, expressions
       and commands such as :type, :load and :quit on stdin, in the v2 syntax; :help lists
       the commands)
  build --emit=obj|staticlib|cdylib makes a library for C (FILE.o, libFILE.a, libFILE.so) with the
       runtime's cirka_rt_init / cirka_rt_shutdown (cirka_lib.h); release or debug runtime;
       x86_64 Linux only, except obj (with --target, the program's object for that target)
  build --emit-header FILE.h also writes the C header of the functions the program exports
       (`export \"C\" fn`: their structs, unions and prototypes), with any --emit
  run|test --interp[=fast|safe] runs the program or the tests without a build, on the bytecode VM
       (fast, default) or the reference interpreter (safe: every memory check, reports leaks);
       not with build, check, -o, --emit=llvm|obj|staticlib|cdylib, --target, -l, -L, -Wl,
       --runtime= or --unwind
  run|test --interp --watch checks and runs again each time a source file changes";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // The z3 of an installation, when CIRKA_Z3 is unset (23-distribution.md §8.2).
    cirka_driver::layout::use_installed_solver();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("CirkaLang v{}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if args.first().is_some_and(|a| a == "fmt") {
        return cirka::fmt::main(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "lint") {
        return cirka::lint::main(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "lsp") {
        return cirka::lsp::main(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "repl") {
        return cirka_driver::repl::main(&cirka::repl::Cirka, USAGE, &args[1..]);
    }
    if args.first().is_some_and(|a| a == "bindgen") {
        // Without `--syntax=`, the compiler's default syntax (FEAT-0306);
        // the v2 syntax in the canonical form of `cirka fmt` (open item 32
        // of 12-cirkalang.md §9.1).
        return cirka_bindgen::cli::main_with_format(
            "cirka",
            &args[1..],
            cirka_bindgen::Lang::Cirka,
            cirka::bindgen_syntax(),
            Some(cirka::format_bindgen_v2),
        );
    }
    cirka_driver::cli::main("cirka", USAGE, &cirka::frontend)
}
