#!/bin/sh
# Builds the "Rust calls CirkaLang" example (FEAT-1041, docs/design/08-ffi.md
# §10). The commands are the ones a user types; tests/ffi_examples.rs runs
# this script, then the program with CIRKA_LEAK_CHECK=1.
#
# Variables:
#   CIRKA  the `cirka` compiler   OUT  the directory for what is built
#   CARGO  cargo (default cargo)  RUNTIME  release or debug (default debug)
set -eu
# The script runs in its own directory, so what the caller gave as a relative
# path is made absolute first. A bare command name (clang) stays for PATH.
abs_cmd() {
    case $1 in
    /*) printf '%s\n' "$1" ;;
    */*) printf '%s\n' "$PWD/$1" ;;
    *) printf '%s\n' "$1" ;;
    esac
}
: "${CIRKA:?set CIRKA}" "${OUT:?set OUT}"
CARGO=${CARGO:-cargo}
RUNTIME=${RUNTIME:-debug}
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
CIRKA=$(abs_cmd "$CIRKA")
CARGO=$(abs_cmd "$CARGO")
cd "$(dirname "$0")"

# 1. The library of the c_to_cirka example, as a static archive and as a
#    shared object (both in $OUT), with the header whose layout of
#    `struct Point` build.rs checks.
"$CIRKA" build --runtime="$RUNTIME" --build-dir="$OUT/build-static" \
    --emit=staticlib --emit-header "$OUT/demo.h" -o "$OUT/libdemo.a" ../c_to_cirka/demo.cirka
"$CIRKA" build --runtime="$RUNTIME" --build-dir="$OUT/build-shared" \
    --emit=cdylib -o "$OUT/libdemo.so" ../c_to_cirka/demo.cirka

# 2. The Rust program, linked both ways. build.rs reads CIRKA_FFI_LIB_DIR and
#    CIRKA_FFI_LINK. The programs are $OUT/target-static/release/rust_to_cirka
#    (the archive) and $OUT/target/release/rust_to_cirka (the shared object).
CIRKA_FFI_LIB_DIR="$OUT" CIRKA_FFI_LINK=static \
    "$CARGO" build --offline --locked --release --target-dir "$OUT/target-static"
CIRKA_FFI_LIB_DIR="$OUT" CIRKA_FFI_LINK=shared \
    "$CARGO" build --offline --locked --release --target-dir "$OUT/target"
