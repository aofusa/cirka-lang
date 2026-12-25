#!/bin/sh
# Builds the programs of the FFI call-cost benchmark (FEAT-1041): the C driver
# that times C -> CirkaLang calls, and the CirkaLang program that times
# CirkaLang -> C calls. bench/ffi/run.sh runs them; tests/ffi_examples.rs
# runs them with N and 2N calls and checks that nothing is allocated per call.
#
# Variables: CIRKA (the compiler), CC (clang), AR (default ar), CIRKA_INCLUDE
# (the directory of cirka_lib.h), OUT (the directory for the
# programs), RUNTIME (release or debug, default release).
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
: "${CIRKA:?set CIRKA}" "${CC:?set CC}" "${CIRKA_INCLUDE:?set CIRKA_INCLUDE}" "${OUT:?set OUT}"
AR=${AR:-ar}
RUNTIME=${RUNTIME:-release}
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
CIRKA=$(abs_cmd "$CIRKA")
CC=$(abs_cmd "$CC")
AR=$(abs_cmd "$AR")
CIRKA_INCLUDE=$(cd "$CIRKA_INCLUDE" && pwd)
cd "$(dirname "$0")"

# C -> CirkaLang: the exports as an archive with a header, and the driver.
"$CIRKA" build -O2 --runtime="$RUNTIME" --build-dir="$OUT/build-calls" \
    --emit=staticlib --emit-header "$OUT/calls.h" -o "$OUT/libcalls.a" calls.cirka
"$CC" -std=c11 -O2 -Wall -Wextra -Werror -I"$CIRKA_INCLUDE" -I"$OUT" driver.c \
    -lm "$OUT/libcalls.a" -lm -lpthread -o "$OUT/driver"

# CirkaLang -> C: the C functions as an archive, and the program.
"$CC" -O2 -Wall -Wextra -Werror -c callee.c -o "$OUT/callee.o"
"$AR" rcs "$OUT/libcallee.a" "$OUT/callee.o"
"$CIRKA" build -O2 --runtime="$RUNTIME" --build-dir="$OUT/build-cirka-to-c" -L"$OUT" \
    -o "$OUT/cirka_to_c" cirka_to_c.cirka
