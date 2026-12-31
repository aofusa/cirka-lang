//! `achc`: the aCHC command line driver.

use std::process::ExitCode;

const USAGE: &str =
    "usage: achc <build|run|check> [options] FILE.hs | FILE.chs | DIR (with achc.toml) | FILE.core
       achc bindgen [options] HEADER.h [-o FILE.hs] (Haskell FFI imports for a C header)
       achc repl [--interp[=fast|safe]] [-O0|-O1|-O2|-O3|--release] [--time-passes]
       [--error-format=human|json] [--NAME=VALUE] [FILE.hs] (reads declarations, expressions and
       commands such as :type, :load and :quit on stdin; :help lists the commands)
  --dump=rn,tc also writes the renamed main module and the typed program
  --time-passes prints how long each stage takes
  --target=TRIPLE generates code for x86_64-unknown-linux-gnu (the default, or CIRKA_TARGET),
       x86_64-apple-darwin, aarch64-apple-darwin or x86_64-pc-windows-msvc; for now only the
       default links, and the other targets need --emit=llvm or --emit=obj
  --error-format=human|json writes the diagnostics as text (default) or as JSON lines on stderr
  build --emit=obj|staticlib|cdylib makes a library for C (FILE.o, libFILE.a, libFILE.so) with the
       runtime's cirka_rt_init / cirka_rt_shutdown (cirka_lib.h); release or debug runtime;
       x86_64 Linux only, except obj (with --target, the program's object for that target)
  run --interp[=fast|safe] runs the program without a build, on the bytecode VM (fast, default) or
       the reference interpreter (safe: every memory check, reports leaks);
       not with -o, --emit=llvm|obj|staticlib|cdylib, --target, -l, -L, -Wl, --runtime= or
       --unwind
  run --interp --watch checks and runs again each time a source file changes";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!(
            "aCHC v{} ({})",
            env!("CARGO_PKG_VERSION"),
            env!("ACHC_COMMIT")
        );
        return ExitCode::SUCCESS;
    }
    if args.first().is_some_and(|a| a == "repl") {
        return cirka_driver::repl::main(&achc::repl::Haskell, USAGE, &args[1..]);
    }
    if args.first().is_some_and(|a| a == "bindgen") {
        return cirka_bindgen::cli::main("achc", &args[1..], cirka_bindgen::Lang::Haskell);
    }
    cirka_driver::cli::main("achc", USAGE, &achc::frontend)
}
