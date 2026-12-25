#!/bin/sh
# Builds the "C calls CirkaLang" example (FEAT-1041, docs/design/08-ffi.md
# §10). The commands are the ones a user types; tests/ffi_examples.rs runs
# this script and then the programs it builds.
#
# Variables (the test sets them; set them yourself to run it by hand):
#   CIRKA          the `cirka` compiler
#   CC             a C compiler (clang)
#   CIRKA_INCLUDE  the directory of cirka_lib.h (crates/cirka-runtime/include)
#   OUT            the directory for everything this script builds (also the
#                  build directories of `cirka`, which would else go to _build/)
#   RUNTIME        release or debug (default debug: the leak check of
#                  CIRKA_LEAK_CHECK=1 needs the debug runtime)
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
RUNTIME=${RUNTIME:-debug}
mkdir -p "$OUT/shared"
OUT=$(cd "$OUT" && pwd)
CIRKA=$(abs_cmd "$CIRKA")
CC=$(abs_cmd "$CC")
CIRKA_INCLUDE=$(cd "$CIRKA_INCLUDE" && pwd)
cd "$(dirname "$0")"

# 1. The library as a static archive (with the runtime) and its C header.
"$CIRKA" build --runtime="$RUNTIME" --build-dir="$OUT/build-static" \
    --emit=staticlib --emit-header "$OUT/demo.h" -o "$OUT/libdemo.a" demo.cirka

# 2. The same library as a shared object (alone in its directory, so that
#    `-ldemo` cannot find the archive).
"$CIRKA" build --runtime="$RUNTIME" --build-dir="$OUT/build-shared" \
    --emit=cdylib -o "$OUT/shared/libdemo.so" demo.cirka

# 3. The C program, linked with the archive: -lm before the archive and
#    after it (BUG-0154).
"$CC" -std=c11 -O2 -Wall -Wextra -Werror -I"$CIRKA_INCLUDE" -I"$OUT" main.c \
    -lm "$OUT/libdemo.a" -lm -lpthread -o "$OUT/main_static"

# 4. The same program, linked with the shared object.
"$CC" -std=c11 -O2 -Wall -Wextra -Werror -I"$CIRKA_INCLUDE" -I"$OUT" main.c \
    -L"$OUT/shared" -ldemo -Wl,-rpath,"$OUT/shared" -lpthread -o "$OUT/main_shared"

# 5. The panic boundary: an export that panics aborts the process.
"$CIRKA" build --runtime="$RUNTIME" --build-dir="$OUT/build-panic" \
    --emit=staticlib --emit-header "$OUT/panic.h" -o "$OUT/libpanic.a" panic.cirka
"$CC" -std=c11 -O2 -Wall -Wextra -Werror -I"$CIRKA_INCLUDE" -I"$OUT" panic_main.c \
    -lm "$OUT/libpanic.a" -lm -lpthread -o "$OUT/panic_main"
