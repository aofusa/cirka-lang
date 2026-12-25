#!/bin/sh
# Builds the "Rust calls CirkaLang" example (FEAT-1041, docs/design/08-ffi.md
# §10). The commands are the ones a user types; tests/ffi_examples.rs runs
# this script, then the program with CIRKA_LEAK_CHECK=1.
#
# Variables:
#   CIRKA  the `cirka` compiler   OUT  the directory for what is built
#   CARGO  cargo (default cargo)  RUNTIME  release or debug (default debug)
set -eu
: "${CIRKA:?set CIRKA}" "${OUT:?set OUT}"
CARGO=${CARGO:-cargo}
RUNTIME=${RUNTIME:-debug}
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
cd "$(dirname "$0")"

# 1. The library of the c_to_cirka example, as a shared object, with the
#    header whose layout of `struct Point` build.rs checks. A Rust program
#    cannot link the static archive yet (BUG-0195).
"$CIRKA" build --runtime="$RUNTIME" --build-dir="$OUT/build" \
    --emit=cdylib --emit-header "$OUT/demo.h" -o "$OUT/libdemo.so" ../c_to_cirka/demo.cirka

# 2. The Rust program. build.rs reads CIRKA_FFI_LIB_DIR and links libdemo.so.
CIRKA_FFI_LIB_DIR="$OUT" "$CARGO" build --offline --release --target-dir "$OUT/target"
