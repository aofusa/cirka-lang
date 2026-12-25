#!/bin/sh
# Builds the "CirkaLang calls C" example (FEAT-1041, docs/design/08-ffi.md
# §6, §7.3). The commands are the ones a user types; tests/ffi_examples.rs
# runs this script, runs the program and compares Geom.cirka with the
# declarations that `cirka bindgen` writes here.
#
# Variables:
#   CIRKA  the `cirka` compiler       CC   a C compiler (clang)
#   AR     an archiver (default ar)   OUT  the directory for what is built
#   RUNTIME  release or debug (default debug: the leak check needs it)
set -eu
: "${CIRKA:?set CIRKA}" "${CC:?set CC}" "${OUT:?set OUT}"
AR=${AR:-ar}
RUNTIME=${RUNTIME:-debug}
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
cd "$(dirname "$0")"

# 1. The C library, as a static archive.
"$CC" -O2 -Wall -Wextra -Werror -c geom.c -o "$OUT/geom.o"
"$AR" rcs "$OUT/libgeom.a" "$OUT/geom.o"

# 2. The declarations of its header: structs, the callback type and its
#    "dynamic" and "wrapper" functions, the functions. `--link=geom` makes
#    the block link libgeom; `--pure` declares the vector functions without
#    IO. Geom.cirka in this directory is this output, kept in git so that a
#    change of geom.h shows; the test compares the two.
"$CIRKA" bindgen --syntax=v2 --module=Geom --link=geom --file='*geom.h' --pure='vec2_*' \
    geom.h -o "$OUT/Geom.cirka"

# 3. The program, built with the declarations just written. `-L` tells the
#    linker where libgeom.a is.
cp main.cirka "$OUT/main.cirka"
"$CIRKA" build --runtime="$RUNTIME" --build-dir="$OUT/build" -L"$OUT" \
    -o "$OUT/cirka_to_c" "$OUT/main.cirka"
