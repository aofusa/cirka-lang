#!/usr/bin/env bash
# The bootstrap of the selfhost compiler (FEAT-0318, 17-selfhost.md §10.2,
# ADR-349): Stage 0 (`cirka`, Rust) builds the selfhost `cirkas` (Stage 1);
# Stage 1 builds it again (Stage 2), Stage 2 builds Stage 3, and Stage 3
# writes its LLVM IR of the selfhost. Then the fixed point:
#
#   - the IR that Stage 2 and Stage 3 write for the selfhost are
#     byte-identical, and so are the executables Stage 2 and Stage 3;
#   - the IR that Stage 1 writes is the same too (Stage 1 and Stage 2 are
#     the same source program, so a difference means that Stage 0 compiled
#     the selfhost wrongly).
#
#   bootstrap/build.sh
#
# Every stage gets the same absolute paths of the sources and the library,
# and builds in its own directory with the relative output `-o cirkas`, so
# that the paths clang sees (the name of the IR file goes into the
# executable's symbol table) are the same for every stage.
#
# Outputs, all under $CIRKA_BOOTSTRAP_OUT (default _build/bootstrap; it is
# emptied first):
#   stage1/cirkas          Stage 1 (built by Stage 0, or a copy of
#                          $CIRKA_BOOTSTRAP_STAGE1)
#   stage2/cirkas(.ll)     Stage 2 and the IR Stage 1 wrote for it
#   stage3/cirkas(.ll)     Stage 3 and the IR Stage 2 wrote for it
#   ir/stageN.ll           the IR of the selfhost written by Stage N (1-3)
#   runtime/               the runtime libraries in the layout of
#                          `cirkas --runtime-dir` (when CIRKA_RUNTIME_DIR is
#                          empty)
#   logs/<step>.log        the output of each step
#   summary.txt            the wall time of each step and the result
# The time of each step is also printed. Only the cargo builds of Stage 0
# and of the runtime (when they are not given) write elsewhere, to cargo's
# target directory.
#
# Exit code: 0 at the fixed point; 1 when an IR or the executables differ
# (with the first differing line or byte); 2 on a usage, tool or build
# error.
#
# Environment (all optional; .env.sample documents them):
#   CIRKA_STAGE0            Stage 0's `cirka` (default: `cargo build
#                           --release -p cirka`, then target/release/cirka)
#   CIRKA_STAGE1_OPT        Stage 0's optimization level for Stage 1
#                           (default -O2; -O0 avoids BUG-0255 on an older
#                           Stage 0)
#   CIRKA_BOOTSTRAP_STAGE1  an existing Stage 1 to use instead of building
#                           one (the tests share theirs)
#   CIRKA_BOOTSTRAP_OUT     the output directory (default _build/bootstrap)
#   CIRKA_RUNTIME_DIR       the runtime libraries (libcirka_rt.a and
#                           debug/libcirka_rt.a), for Stage 0 and for
#                           `cirkas --runtime-dir` (default: those of
#                           scripts/build-runtime.sh, built when missing)
#   CIRKA_CLANG             the clang that `cirkas` links with (default clang)
set -Eeuo pipefail
# An unexpected failure is an error (2), never "no fixed point" (1).
trap 'exit 2' ERR
export LC_ALL=C
cd "$(dirname "$0")/.."
root=$PWD
[ -n "${CIRKA_ROOT:-}" ] || source scripts/env.sh

say() { echo "bootstrap: $*"; }
# After the output directory is made, an error is written to the summary too.
summary_ready=0
die() {
    echo "bootstrap: error: $*" >&2
    if [ "$summary_ready" = 1 ]; then summary "error: $*"; fi
    exit 2
}

[ "$#" -eq 0 ] || die "usage: bootstrap/build.sh (settings come from the environment)"
[ "$(uname -s)" = Linux ] || die "Linux only (the selfhost compiler targets x86_64 Linux)"
for tool in cmp sed awk; do
    command -v "$tool" >/dev/null || die "$tool is not installed"
done

out=${CIRKA_BOOTSTRAP_OUT:-_build/bootstrap}
opt=${CIRKA_STAGE1_OPT:--O2}
case "$opt" in
    -O0 | -O1 | -O2 | -O3) ;;
    *) die "CIRKA_STAGE1_OPT=$opt: one of -O0, -O1, -O2, -O3" ;;
esac
selfhost=$root/selfhost
lib=$root/selfhost/lib
[ -f "$selfhost/cirka.toml" ] || die "no selfhost/cirka.toml in $root"

# The output directory, emptied: a stale stage must never pass for a new one.
mkdir -p "$out"
out=$(cd "$out" && pwd)
case "$out" in
    / | "$root" | "$root/selfhost"*) die "CIRKA_BOOTSTRAP_OUT=$out would empty a source directory" ;;
esac
rm -rf "${out:?}/stage1" "$out/stage2" "$out/stage3" "$out/ir" "$out/runtime" "$out/logs" "$out/summary.txt"
mkdir -p "$out/stage1" "$out/stage2" "$out/stage3" "$out/ir" "$out/logs"

# ---- the summary -------------------------------------------------------------

steps=()
summary() { # RESULT
    {
        echo "# bootstrap/build.sh (FEAT-0318, 17-selfhost.md §10.2)"
        echo "commit: $(git -C "$root" rev-parse HEAD 2>/dev/null || echo unknown)"
        echo "stage0: $stage0_label"
        echo "stage1-opt: $opt"
        echo "result: $1"
        echo "# step seconds"
        local s
        for s in "${steps[@]}"; do echo "$s"; done
    } >"$out/summary.txt"
}
stage0_label=unknown
summary_ready=1

now() { echo "$EPOCHREALTIME"; }
since() { awk -v a="$1" -v b="$EPOCHREALTIME" 'BEGIN { printf "%.1f", b - a }'; }

# Runs the step NAME in DIR, its output in logs/NAME.log, and records its
# wall time. A failed step ends the script with exit code 2.
step() { # NAME DIR COMMAND...
    local name=$1 dir=$2 t0 secs
    shift 2
    t0=$(now)
    if (cd "$dir" && "$@") >"$out/logs/$name.log" 2>&1; then
        secs=$(since "$t0")
        steps+=("$name $secs")
        say "$name: $secs s"
        return 0
    fi
    secs=$(since "$t0")
    steps+=("$name $secs failed")
    echo "bootstrap: error: $name failed after $secs s; the end of its output:" >&2
    tail -n 60 "$out/logs/$name.log" >&2
    summary "failed: $name"
    exit 2
}

start=$(now)

# ---- Stage 0 and the runtime ---------------------------------------------------

if [ -n "${CIRKA_STAGE0:-}" ]; then
    stage0=$CIRKA_STAGE0
else
    say "building Stage 0 (cargo build --release -p cirka)"
    cargo build -q --release -p cirka || die "cargo build of Stage 0 failed"
    stage0=${CARGO_TARGET_DIR:-$root/target}/release/cirka
fi
[ -x "$stage0" ] || die "Stage 0 is not an executable: $stage0"
stage0=$(cd "$(dirname "$stage0")" && pwd)/$(basename "$stage0") || die "cannot resolve $stage0"
stage0_label=$stage0

if [ -n "${CIRKA_RUNTIME_DIR:-}" ]; then
    rt=$(cd "$CIRKA_RUNTIME_DIR" && pwd) || die "CIRKA_RUNTIME_DIR is not a directory: $CIRKA_RUNTIME_DIR"
else
    if [ ! -f target/rt/release/libcirka_rt.a ] || [ ! -f target/rt-debug/release/libcirka_rt.a ]; then
        say "building the runtime (scripts/build-runtime.sh)"
        scripts/build-runtime.sh || die "scripts/build-runtime.sh failed"
    fi
    rt=$out/runtime
    mkdir -p "$rt/debug"
    cp target/rt/release/libcirka_rt.a "$rt/libcirka_rt.a"
    cp target/rt-debug/release/libcirka_rt.a "$rt/debug/libcirka_rt.a"
fi
[ -f "$rt/libcirka_rt.a" ] || die "no libcirka_rt.a in $rt"
# Stage 0 links with the same runtime as the other stages.
export CIRKA_RUNTIME_DIR=$rt

clang=${CIRKA_CLANG:-clang}
# `cirkas` runs the program it is given as is, without a search of PATH.
case "$clang" in
    */*) ;;
    *) clang=$(command -v "$clang") || die "${CIRKA_CLANG:-clang} is not installed" ;;
esac

say "Stage 0: $stage0; runtime: $rt; clang: $clang; output: $out"

# ---- the stages ------------------------------------------------------------

if [ -n "${CIRKA_BOOTSTRAP_STAGE1:-}" ]; then
    [ -x "$CIRKA_BOOTSTRAP_STAGE1" ] || die "CIRKA_BOOTSTRAP_STAGE1 is not an executable: $CIRKA_BOOTSTRAP_STAGE1"
    cp "$CIRKA_BOOTSTRAP_STAGE1" "$out/stage1/cirkas"
    say "Stage 1: a copy of $CIRKA_BOOTSTRAP_STAGE1"
    steps+=("stage0-builds-stage1 given")
else
    step stage0-builds-stage1 "$out/stage1" \
        "$stage0" build "$opt" --runtime=release "--build-dir=$out/stage1/obj" -o cirkas "$selfhost"
fi
[ -x "$out/stage1/cirkas" ] || die "Stage 0 wrote no stage1/cirkas"

# Stage N builds Stage N+1 (with the release runtime); the IR it wrote is
# stageN+1/cirkas.ll.
build_next() { # N
    local n=$1 next=$(($1 + 1))
    step "stage$n-builds-stage$next" "$out/stage$next" \
        "$out/stage$n/cirkas" build --lib "$lib" --runtime-dir "$rt" --runtime=release \
        --clang "$clang" -o cirkas "$selfhost"
    [ -x "$out/stage$next/cirkas" ] && [ -f "$out/stage$next/cirkas.ll" ] \
        || die "Stage $n wrote no stage$next/cirkas and stage$next/cirkas.ll"
    cp "$out/stage$next/cirkas.ll" "$out/ir/stage$n.ll"
}
build_next 1
build_next 2
step stage3-emits-ll "$out/stage3" \
    "$out/stage3/cirkas" emit-ll --lib "$lib" -o "$out/ir/stage3.ll" "$selfhost"
[ -f "$out/ir/stage3.ll" ] || die "Stage 3 wrote no IR"

# ---- the fixed point ---------------------------------------------------------

differs=()
# Compares two text files; on a difference, prints the first differing line.
same_text() { # WHAT A B
    local what=$1 a=$2 b=$3 where line
    if cmp -s "$a" "$b"; then
        say "$what: identical ($(wc -c <"$a") bytes)"
        return 0
    fi
    where=$(cmp "$a" "$b" 2>&1 || true)
    line=$(sed -n 's/.* line \([0-9][0-9]*\).*/\1/p' <<<"$where")
    echo "bootstrap: $what DIFFER: $where" >&2
    if [ -n "$line" ]; then
        echo "  ${a#"$out"/}:$line: $(sed -n "${line}p" "$a")" >&2
        echo "  ${b#"$out"/}:$line: $(sed -n "${line}p" "$b")" >&2
    fi
    differs+=("$what")
}
# Compares two executables; on a difference, prints the first differing byte.
same_binary() { # WHAT A B
    local what=$1 a=$2 b=$3
    if cmp -s "$a" "$b"; then
        say "$what: identical ($(wc -c <"$a") bytes)"
        return 0
    fi
    echo "bootstrap: $what DIFFER: $(cmp "$a" "$b" 2>&1 || true)" >&2
    differs+=("$what")
}
same_text "the IR of Stage 2 and Stage 3 (fixed point)" "$out/ir/stage2.ll" "$out/ir/stage3.ll"
same_binary "the executables Stage 2 and Stage 3 (fixed point)" "$out/stage2/cirkas" "$out/stage3/cirkas"
same_text "the IR of Stage 1 and Stage 2" "$out/ir/stage1.ll" "$out/ir/stage2.ll"

total=$(since "$start")
steps+=("total $total")
say "total: $total s"
if [ "${#differs[@]}" -ne 0 ]; then
    summary "differ: $(IFS=';'; echo "${differs[*]}")"
    say "no fixed point; see $out/summary.txt"
    exit 1
fi
summary "fixed point"
say "fixed point reached; summary in $out/summary.txt"
