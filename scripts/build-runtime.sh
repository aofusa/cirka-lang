#!/usr/bin/env bash
# Builds libcirka_rt.a in its flavours:
#   target/rt/release/libcirka_rt.a        (release runtime)
#   target/rt-debug/release/libcirka_rt.a  (debug runtime: checks + leak report)
#   target/rt-tsan/release/libcirka_rt.a   (ThreadSanitizer, --runtime=tsan)
#   target/rt-pic/release/libcirka_rt.a        (library flavour, release)
#   target/rt-pic-debug/release/libcirka_rt.a  (library flavour, debug)
# The compiler drivers look for these unless CIRKA_RUNTIME_DIR is set.
# Stable Rust has no sanitizers: the tsan flavour is built with
# RUSTC_BOOTSTRAP=1; `core` is not instrumented (05-runtime.md §9.7). It
# calls libc's I/O functions (`--cfg cirka_tsan`, FEAT-1007).
# The runtime is only linked into executables: it is compiled as their
# position-independent code (`-C relocation-model=pie`), so that its calls
# and accesses to its own functions and statics do not go through the GOT
# (FEAT-1026; the same flags as crates/cirka-driver/src/native.rs).
# The library flavours (--emit=obj|staticlib|cdylib, ADR-236) are PIC for
# shared objects, have no `main` and read the thread block through the
# generated module (`--cfg cirka_lib`, ADR-237).
# Off Linux (a native build on macOS) only the release and debug flavours
# are built, with the target's default code model: ThreadSanitizer and the
# library flavours are Linux's (ADR-262).
# `--target TRIPLE` compiles the release and debug flavours for another
# target, compile only (CI checks the macOS and Windows targets with it,
# ADR-262):
#   target/rt-TRIPLE/TRIPLE/release/libcirka_rt.a
#   target/rt-debug-TRIPLE/TRIPLE/release/libcirka_rt.a
# (`cirka_rt.lib` for an MSVC target: cargo names the library by the
# target's convention; nothing here depends on the name).
# It adds the target with `rustup target add` first (rust-toolchain.toml
# lists only the host's). It never touches the outputs above. Runs with
# bash 3.2 (macOS).
set -euo pipefail
cd "$(dirname "$0")/.."
pie="-C relocation-model=pie"
pic="-C relocation-model=pic --cfg cirka_lib"
plain=""
if [ "$#" -gt 0 ]; then
    if [ "$1" != "--target" ] || [ "$#" -ne 2 ]; then
        echo "usage: scripts/build-runtime.sh [--target TRIPLE]" >&2
        exit 2
    fi
    t=$2
    # rust-toolchain.toml lists only the host target (ADR-262).
    if command -v rustup >/dev/null 2>&1; then
        rustup target add "$t" >/dev/null
    fi
    RUSTFLAGS="$plain" cargo build -q -p cirka-runtime --release --target "$t" --target-dir "target/rt-$t"
    RUSTFLAGS="$plain" cargo build -q -p cirka-runtime --release --features debug-rt --target "$t" \
        --target-dir "target/rt-debug-$t"
    exit 0
fi
os=$(uname -s)
if [ "$os" != "Linux" ]; then
    echo "build-runtime.sh: on $os only the release and debug flavours (no tsan, no library flavours)" >&2
    RUSTFLAGS="$plain" cargo build -q -p cirka-runtime --release --target-dir target/rt
    RUSTFLAGS="$plain" cargo build -q -p cirka-runtime --release --features debug-rt --target-dir target/rt-debug
    exit 0
fi
RUSTFLAGS="$pie" cargo build -q -p cirka-runtime --release --target-dir target/rt
RUSTFLAGS="$pie" cargo build -q -p cirka-runtime --release --features debug-rt --target-dir target/rt-debug
RUSTC_BOOTSTRAP=1 RUSTFLAGS="$pie -Zsanitizer=thread -Cunsafe-allow-abi-mismatch=sanitizer --cfg cirka_tsan" \
    cargo build -q -p cirka-runtime --release --target-dir target/rt-tsan
RUSTFLAGS="$pic" cargo build -q -p cirka-runtime --release --target-dir target/rt-pic
RUSTFLAGS="$pic" cargo build -q -p cirka-runtime --release --features debug-rt --target-dir target/rt-pic-debug
