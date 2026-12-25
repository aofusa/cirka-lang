#!/bin/sh
# Builds the shared library for the "Python calls CirkaLang" example
# (FEAT-1041, docs/design/08-ffi.md §10). tests/ffi_examples.rs runs this
# script, then `python3 -I demo.py` with CIRKA_LEAK_CHECK=1 and the two
# variables that demo.py reads.
#
# Variables:
#   CIRKA  the `cirka` compiler   OUT  the directory for what is built
#   RUNTIME  release or debug (default debug: the leak check needs it)
set -eu
: "${CIRKA:?set CIRKA}" "${OUT:?set OUT}"
RUNTIME=${RUNTIME:-debug}
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
cd "$(dirname "$0")"

# The library of the c_to_cirka example, as a shared object with its header.
"$CIRKA" build --runtime="$RUNTIME" --build-dir="$OUT/build" \
    --emit=cdylib --emit-header "$OUT/demo.h" -o "$OUT/libdemo.so" ../c_to_cirka/demo.cirka
