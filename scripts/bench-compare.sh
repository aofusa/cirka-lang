#!/usr/bin/env bash
# Compares the native speed of this tree with a base commit (FEAT-1046,
# 10-testing.md §6.4, ADR-287). Run in the Docker image (cargo, clang,
# hyperfine, valgrind), from CI by the job `bench` (`ci-bench: <sha>`):
#
#   scripts/bench-compare.sh <base-sha>      (a full 40-hex commit SHA)
#
# What it does:
#   1. Takes the base commit's tree with `git archive` into
#      $CIRKA_BENCH_BASE_DIR (default _build/bench-base; the commit must be
#      in the repository: `git fetch --depth=1 origin <sha>`).
#   2. Builds both trees in release mode, each in its OWN target directory
#      (<tree>/target): the compilers `cirka` and `achc`, and the release
#      runtime with the flags of the tree's own scripts/build-runtime.sh
#      (the `pie` line). One target directory shared by two trees would
#      silently reuse the other tree's build.
#   3. Builds every program of bench/ with each tree's own compiler and
#      runtime at -O2, the way bench/run.sh does: main.cirka and direct.cirka
#      (cirka), own.chs and plain.hs (achc; not a plain.hs that says
#      `-- achc: skip`). A directory with a cirka.toml (bench/chess-step) is
#      one project instead, built as a whole by `cirka build -O2 <dir>`
#      (label <name>.cirka); its files are not looked at one by one.
#      `scripts/bench-compare.sh --list` prints these programs, one line
#      `NAME IMPL COMPILER SOURCE` each, and stops (it needs no base
#      commit and no tool). The two trees run with the same arguments: the
#      arguments of THIS tree (bench/<name>/args, or args.wall (else
#      args.small) when the full run is slower than CIRKA_BENCH_WALL_MAX
#      seconds: binary-trees at depth 21 takes 19 s).
#      Not measured: bench/ffi (it needs a C driver; scripts of its own) and
#      bench/mir*, the hand-written MIR, which the compilers do not build.
#      bench/http-server is measured here: a loopback load of 16
#      connections, requests/s in 6 rounds that alternate the order.
#      A program with bench/<name>/llvm.keep also leaves this tree's LLVM
#      IR in the report (ir/: before and after LLVM's optimization), for a
#      reader to check what the timed code does (bench/sprites).
#   4. Runs both executables once and compares exit code and stdout: a
#      different one is reported, and the program is not timed. A program
#      with bench/<name>/expect must print exactly that (a program whose
#      output does not depend on its arguments). The lines that start with
#      `bench: ` on its standard error go to the log (bench/sprites), each
#      with its tree and arguments: `(base, arguments 5)`. When the full run
#      is too long and the wall-clock takes the shorter arguments, the lines
#      still come from the full arguments: base's first run, and one more
#      run of head with them, made only when base's printed such lines (a
#      full run that timed out or failed gives none; the log says why).
#      Head's full run must not fail: an exit code other than 0 and 124 (a
#      time-out, which only costs the lines) is run-failed, as a failure of
#      the wall-clock's run is. With bench/<name>/expect, head's output with
#      the full arguments must be it as well (bench/chess-step: 5 runs and 1
#      print the same).
#      `scripts/bench-compare.sh --check-outputs BENCHDIR RESDIR BASE HEAD`
#      runs this step alone for two executables (tests/cross_build.rs).
#   5. Wall-clock: hyperfine with both executables in one invocation
#      (--warmup 2, at least 10 runs), twice with the order reversed.
#   6. Instructions (not for a program with bench/<name>/ir.skip, which
#      opens the GPU): valgrind --tool=callgrind on each executable once, with
#      args.small when the program has it (about 0.2 s natively, 100 to 300
#      million instructions), under
#      CIRKA_ALLOC=system (the default allocator's 64 GiB reservation fails
#      under valgrind; 10-testing.md §5). Both executables sit in
#      directories whose names have the same length, so that the environment
#      and the path do not move the count.
#   7. Compile time (BUG-0069): generated v2 programs with long expressions
#      (list literals of 1,000 and 4,000 elements, a chain of 5,000 `+`,
#      1,000 `else if`) go through `cirka check` of each tree, the two trees
#      alternating, $CIRKA_BENCH_COMPILE_RUNS times each: the wall time and,
#      with /usr/bin/time, the maximum RSS. Not a failure, never flagged.
#   8. scripts/bench-compare-report.py writes report.md and report.json in
#      $CIRKA_BENCH_OUT (default docs/artifacts/bench-compare, git-ignored)
#      and one line per program in the log. A slowdown above 5 % in the
#      wall-clock (in both passes) or above 1 % in the instruction count is
#      flagged, not a failure. The script fails on a build failure, a
#      different output or exit code, or a tool error.
#
# Environment (all optional):
#   CIRKA_BENCH_NAMES      programs to measure, space separated (default all)
#   CIRKA_BENCH_MIN_RUNS   hyperfine --min-runs (default 10)
#   CIRKA_BENCH_MAX_RUNS   hyperfine --max-runs (default 20)
#   CIRKA_BENCH_WALL_MAX   whole seconds; a program whose first run takes
#                          longer uses args.wall, else args.small, for the
#                          wall-clock too (default 2)
#   CIRKA_BENCH_WALL_BUDGET  seconds for the wall-clock phase (default 1500)
#   CIRKA_BENCH_CG_BUDGET    seconds for the callgrind phase (default 900)
#   CIRKA_BENCH_CG_TIMEOUT   seconds for one callgrind run (default 240)
#   CIRKA_BENCH_IR_NOISY_RUNS  callgrind runs per side for a program with
#                          bench/<name>/ir.noisy (default 3)
#   CIRKA_BENCH_HTTP       0 leaves out bench/http-server (default 1)
#   CIRKA_BENCH_COMPILE    0 leaves out the compile times (default 1)
#   CIRKA_BENCH_COMPILE_RUNS     runs of `cirka check` per input and tree
#                          (default 3)
#   CIRKA_BENCH_COMPILE_TIMEOUT  seconds for one of them (default 300); a
#                          tree that runs out skips its later runs of that
#                          input
#   CIRKA_BENCH_BASE_DIR   the base tree (default _build/bench-base)
#   CIRKA_BENCH_WORK       executables, logs and raw results (default
#                          _build/bench-compare)
#   CIRKA_BENCH_OUT        the report (default docs/artifacts/bench-compare)
#   CIRKA_BENCH_REUSE=1    keep the builds of a former run (local use)
#
# Estimate of the time on a 4-core runner: the two release builds 15 to 25
# minutes, the programs' builds 3 to 6, the wall-clock phase 8 to 12, the
# callgrind phase 5 to 8, the HTTP server 1: about 45 minutes in all. The
# two budgets stop the measuring (never the builds) when it runs long: the
# programs left are reported as skipped.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
[ -n "${CIRKA_ROOT:-}" ] || source scripts/env.sh
# The compilers look for the runtime next to the executable (the tree's
# target/rt); an inherited value would point both trees at one runtime.
unset CIRKA_RUNTIME_DIR CARGO_TARGET_DIR CIRKA_LIB_DIR ACHC_LIB_DIR CIRKA_ALLOC CIRKA_LEAK_CHECK CIRKA_STATS
export CARGO_INCREMENTAL="${CARGO_INCREMENTAL:-0}"

say() { echo "bench-compare: $*"; }
wall_max=${CIRKA_BENCH_WALL_MAX:-2}
die() { echo "bench-compare: error: $*" >&2; exit 2; }

# The programs of bench/ in the order of the directories, one line
# `NAME IMPL COMPILER SOURCE` each (SOURCE relative to the tree): a
# directory with a cirka.toml is one project (cirka, the directory); in the
# others each of main.cirka, direct.cirka, own.chs and plain.hs that is
# there (not a plain.hs that says `-- achc: skip` in its first 5 lines).
bench_programs() {
    local dir name
    for dir in bench/*/; do
        name=$(basename "$dir")
        if [ -f "bench/$name/cirka.toml" ]; then
            echo "$name cirka cirka bench/$name"
            continue
        fi
        [ -f "bench/$name/main.cirka" ] && echo "$name cirka cirka bench/$name/main.cirka"
        [ -f "bench/$name/direct.cirka" ] && echo "$name cirka-direct cirka bench/$name/direct.cirka"
        [ -f "bench/$name/own.chs" ] && echo "$name achc-own achc bench/$name/own.chs"
        if [ -f "bench/$name/plain.hs" ] && ! head -n 5 "bench/$name/plain.hs" | grep -q '^-- achc: skip'; then
            echo "$name achc-plain achc bench/$name/plain.hs"
        fi
    done
}

# ---- the outputs of a program (step 4) --------------------------------------

# One run of EXE with ARGS, its stdout in OUT: the milliseconds in $run_ms
# and the exit code in $run_rc (124: it took longer than 60 s). Not called
# in a command substitution, which would lose the variables.
run_once() { # EXE ARGS OUT
    local s e
    s=$(date +%s%N)
    run_rc=0
    # shellcheck disable=SC2086
    timeout 60 "$1" $2 < /dev/null > "$3" 2> "$3.err" || run_rc=$?
    e=$(date +%s%N)
    run_ms=$(((e - s) / 1000000))
}

# Lines `bench: ...` on a program's standard error are its own
# measurements (bench/sprites, bench/chess-step): they go to the log as
# `LABEL (TREE, arguments ARGS): bench: ...`.
log_lines() { # LABEL TREE ARGS ERR
    { grep '^bench: ' "$4" || true; } | while IFS= read -r line; do
        say "$1 ($2, arguments ${3:-none}): $line"
    done
}

# When the wall-clock uses shorter arguments, the `bench:` lines still come
# from the full arguments (the medians of bench/chess-step's 5 runs): the
# base tree's first run, and one more run of the head tree. Only when that
# base run printed such lines; a full run that timed out or failed gives
# none, and the log says why. Head's full run that fails with another code
# than 124 (a time-out) is run-failed (1), so that a broken head does not
# pass. With bench/<name>/expect, the head tree's output with the full
# arguments must be it too (else 1: a mismatch).
full_lines() { # BENCHDIR RES HEAD_EXE ARGS BASE_RC
    local bdir=$1 res=$2 hh=$3 full=$4 rc=$5 label
    label=$(basename "$res")
    if [ "$rc" -ne 0 ]; then
        say "$label: no bench: lines from arguments $full (the base run exits with $rc; 124: over 60 s)"
        return 0
    fi
    grep -q '^bench: ' "$res/full.base.err" || return 0
    log_lines "$label" base "$full" "$res/full.base.err"
    run_once "$hh" "$full" "$res/full.head"
    if [ "$run_rc" -ne 0 ]; then
        say "$label: no head bench: lines from arguments $full (the head run exits with $run_rc; 124: over 60 s)"
        if [ "$run_rc" -eq 124 ]; then
            return 0
        fi
        echo run-failed > "$res/state"
        echo "the head executable exits with $run_rc (arguments: $full)" > "$res/detail"
        tail -n 5 "$res/full.head.err" >&2 || true
        return 1
    fi
    if [ -f "$bdir/expect" ] && ! cmp -s "$bdir/expect" "$res/full.head"; then
        echo mismatch > "$res/state"
        echo "the output differs from $bdir/expect (arguments: $full)" > "$res/detail"
        return 1
    fi
    log_lines "$label" head "$full" "$res/full.head.err"
}

# Step 4 for one program whose two executables are built: both run once
# and must give the same exit code and output (and bench/<name>/expect);
# the arguments of the wall-clock and of callgrind are chosen. The state
# goes to RES/state (ok, too-slow, run-failed or mismatch).
check_outputs() { # BENCHDIR RES BASE_EXE HEAD_EXE
    local bdir=$1 res=$2 hb=$3 hh=$4 label args small alt base_ms head_ms full= full_rc=0
    label=$(basename "$res")
    args=$(cat "$bdir/args" 2> /dev/null || true)
    small=
    [ -f "$bdir/args.small" ] && small=$(cat "$bdir/args.small")
    # What the wall-clock uses when the full run is too long: args.wall (a
    # run of about a second), else args.small.
    alt=$small
    [ -f "$bdir/args.wall" ] && alt=$(cat "$bdir/args.wall")
    run_once "$hb" "$args" "$res/out.base"
    # A run of more than CIRKA_BENCH_WALL_MAX seconds makes 20 or more runs
    # of two executables too long: the shorter arguments do for it.
    if [ "$run_rc" -eq 124 ] || { [ "$run_ms" -gt $((wall_max * 1000)) ] && [ -n "$alt" ]; }; then
        if [ -z "$alt" ]; then
            echo too-slow > "$res/state"
            echo "a run takes more than 60 s and there is no args.wall or args.small" > "$res/detail"
            return 0
        fi
        # The full run is kept for its `bench:` lines (full_lines).
        full=$args
        full_rc=$run_rc
        mv "$res/out.base" "$res/full.base"
        mv "$res/out.base.err" "$res/full.base.err"
        args=$alt
        run_once "$hb" "$args" "$res/out.base"
    fi
    if [ "$run_rc" -ne 0 ]; then
        echo run-failed > "$res/state"
        echo "the base executable exits with $run_rc (arguments: $args)" > "$res/detail"
        tail -n 5 "$res/out.base.err" >&2 || true
        return 0
    fi
    base_ms=$run_ms
    run_once "$hh" "$args" "$res/out.head"
    if [ "$run_rc" -ne 0 ]; then
        echo run-failed > "$res/state"
        echo "the head executable exits with $run_rc (arguments: $args)" > "$res/detail"
        tail -n 5 "$res/out.head.err" >&2 || true
        return 0
    fi
    # Kept here: the run with the full arguments below sets run_ms again.
    head_ms=$run_ms
    if ! cmp -s "$res/out.base" "$res/out.head"; then
        echo mismatch > "$res/state"
        echo "the two trees print different output (arguments: $args)" > "$res/detail"
        return 0
    fi
    # bench/<name>/expect: the exact output of the program, for a program
    # whose output does not depend on its arguments (bench/sprites).
    if [ -f "$bdir/expect" ] && ! cmp -s "$bdir/expect" "$res/out.head"; then
        echo mismatch > "$res/state"
        echo "the output differs from $bdir/expect (arguments: $args)" > "$res/detail"
        return 0
    fi
    if [ -n "$full" ]; then
        full_lines "$bdir" "$res" "$hh" "$full" "$full_rc" || return 0
    else
        log_lines "$label" base "$args" "$res/out.base.err"
        log_lines "$label" head "$args" "$res/out.head.err"
    fi
    echo ok > "$res/state"
    echo "$args" > "$res/args_wall"
    echo "${small:-$args}" > "$res/args_cg"
    say "$label: same output, base run $base_ms ms, head run $head_ms ms (arguments: ${args:-none})"
}

# For the tests (tests/cross_build.rs): step 4 alone for one program, with
# the files of BENCHDIR (args, args.small, args.wall, expect) and the two
# executables; the state is in RESDIR/state, the log on stdout.
if [ "$#" -eq 5 ] && [ "$1" = --check-outputs ]; then
    mkdir -p "$3"
    check_outputs "$2" "$3" "$4" "$5"
    exit 0
fi

if [ "$#" -eq 1 ] && [ "$1" = --list ]; then
    bench_programs
    exit 0
fi

[ "$#" -eq 1 ] || die "usage: scripts/bench-compare.sh <base-sha> (a full 40-hex commit SHA)"
base=$1
[[ $base =~ ^[0-9a-f]{40}$ ]] || die "'$base' is not a full 40-hex commit SHA (lower case)"
[ "$(uname -s)" = Linux ] || die "Linux only (the runtime flags and callgrind)"
git cat-file -e "$base^{commit}" 2>/dev/null \
    || die "the commit $base is not in this repository: git fetch --depth=1 origin $base"
head_sha=$(git rev-parse HEAD)
for tool in hyperfine valgrind python3 cmp timeout; do
    command -v "$tool" >/dev/null || die "$tool is not installed (the Docker image has it)"
done

min_runs=${CIRKA_BENCH_MIN_RUNS:-10}
max_runs=${CIRKA_BENCH_MAX_RUNS:-20}
wall_budget=${CIRKA_BENCH_WALL_BUDGET:-1500}
cg_budget=${CIRKA_BENCH_CG_BUDGET:-900}
cg_timeout=${CIRKA_BENCH_CG_TIMEOUT:-240}
# Runs per side for a program marked bench/<name>/ir.noisy (BUG-0205).
ir_noisy_runs=${CIRKA_BENCH_IR_NOISY_RUNS:-3}
with_http=${CIRKA_BENCH_HTTP:-1}
with_compile=${CIRKA_BENCH_COMPILE:-1}
compile_runs=${CIRKA_BENCH_COMPILE_RUNS:-3}
compile_timeout=${CIRKA_BENCH_COMPILE_TIMEOUT:-300}
base_dir=${CIRKA_BENCH_BASE_DIR:-_build/bench-base}
work=${CIRKA_BENCH_WORK:-_build/bench-compare}
out=${CIRKA_BENCH_OUT:-docs/artifacts/bench-compare}
mkdir -p "$(dirname "$base_dir")" "$work" "$out"
base_dir=$(cd "$(dirname "$base_dir")" && pwd)/$(basename "$base_dir")
work=$(cd "$work" && pwd)
out=$(cd "$out" && pwd)

# ---- 1. the base tree ------------------------------------------------------

if [ "$(cat "$base_dir/.bench-base-sha" 2>/dev/null || true)" != "$base" ]; then
    say "extracting $base into $base_dir"
    rm -rf "$base_dir"
    mkdir -p "$base_dir"
    git archive --format=tar "$base" | tar -x -C "$base_dir"
    echo "$base" > "$base_dir/.bench-base-sha"
fi
[ -f "$base_dir/Cargo.toml" ] || die "no Cargo.toml in $base_dir"

# The two trees by name. The names have the same length: they are in the
# paths of the executables, which callgrind's count can see.
declare -A tree_dir=([base]="$base_dir" [head]="$root")
trees=(base head)

# ---- 2. the compilers and the runtimes -------------------------------------

build_tree() { # TREE
    local t=$1 d=${tree_dir[$1]} start=$SECONDS pie
    # The flags of the tree's own script (the `pie` line), which is what
    # makes the release runtime the one every executable links.
    pie=$(sed -n 's/^pie="\(.*\)"$/\1/p' "$d/scripts/build-runtime.sh")
    [ -n "$pie" ] || die "no pie= line in $d/scripts/build-runtime.sh"
    say "building the $t tree in $d (RUSTFLAGS for the runtime: $pie)"
    (
        cd "$d"
        cargo build -q --release -p achc -p cirka
        RUSTFLAGS="$pie" cargo build -q -p cirka-runtime --release --target-dir target/rt
    ) || die "the $t tree does not build"
    for f in target/release/cirka target/release/achc target/rt/release/libcirka_rt.a; do
        [ -f "$d/$f" ] || die "the $t tree has no $f after the build"
    done
    say "the $t tree built in $((SECONDS - start)) s"
}

if [ "${CIRKA_BENCH_REUSE:-0}" != 1 ] || [ ! -f "$base_dir/target/release/cirka" ] \
    || [ ! -f "$root/target/release/cirka" ]; then
    for t in "${trees[@]}"; do build_tree "$t"; done
fi

# ---- 3. the programs -------------------------------------------------------

rm -rf "$work/bin" "$work/res" "$work/log"
mkdir -p "$work/bin/base" "$work/bin/head" "$work/res" "$work/log"

# `<tree> <compiler> <source> <output>`: builds one program with the tree's
# own compiler and runtime, in the tree's directory. 0 when it built.
compile() {
    local t=$1 compiler=$2 src=$3 exe=$4 d=${tree_dir[$1]}
    # A file, or a project directory (bench/<name>/cirka.toml).
    [ -f "$d/$src" ] || [ -f "$d/$src/cirka.toml" ] || return 3
    (
        cd "$d"
        CIRKA_RUNTIME_DIR="$d/target/rt/release" "$d/target/release/$compiler" build -O2 -o "$exe" "$src"
    ) > "$exe.log" 2>&1
}

# bench/<name>/llvm.keep: this tree's LLVM IR of the program goes to the
# report directory, as `cirka build --emit=llvm` writes it (ir/LABEL.ll) and
# after LLVM's optimization with the driver's flags at -O2
# (ir/LABEL.opt.ll; `llvm_opt_args`: -O3 and the ordered reductions), for a
# reader to check what the timed code does (bench/sprites: the sprites are
# made between the first two clock reads, 22-games-2d.md §8 item 9). Not a
# failure when it cannot: the log says so.
keep_llvm() { # LABEL SOURCE
    local label=$1 src=$2 dir="$out/ir"
    mkdir -p "$dir"
    if (
        cd "$root"
        "$root/target/release/cirka" build -O2 --emit=llvm -o "$dir/$label.ll" "$src" &&
            "${CIRKA_CLANG:-clang-23}" -O3 -mllvm -force-ordered-reductions -Wno-override-module \
                -S -emit-llvm -o "$dir/$label.opt.ll" "$dir/$label.ll"
    ) > "$dir/$label.log" 2>&1; then
        say "$label: LLVM IR kept (ir/$label.ll, ir/$label.opt.ll)"
    else
        say "$label: the LLVM IR could not be kept (ir/$label.log)"
    fi
}

selected() { # NAME
    [ -z "${CIRKA_BENCH_NAMES:-}" ] && return 0
    case " $CIRKA_BENCH_NAMES " in *" $1 "*) return 0 ;; esac
    return 1
}

labels=()
add_label() { # NAME IMPL COMPILER SOURCE (relative to the tree; from bench_programs)
    local name=$1 impl=$2 compiler=$3 src=$4 label res rb rh
    label="$name.$impl"
    res="$work/res/$label"
    mkdir -p "$res"
    labels+=("$label")
    echo "$name" > "$res/name"
    echo "$impl" > "$res/impl"
    say "building $label"
    # Both trees at once: each in its own directory, so the intermediate
    # files of the two compilers do not meet.
    compile base "$compiler" "$src" "$work/bin/base/$label" & rb=$!
    compile head "$compiler" "$src" "$work/bin/head/$label" & rh=$!
    local sb=0 sh=0
    wait "$rb" || sb=$?
    wait "$rh" || sh=$?
    if [ "$sh" -ne 0 ]; then
        echo build-failed > "$res/state"
        echo "the head tree does not build $src" > "$res/detail"
        cat "$work/bin/head/$label.log" >&2 || true
    elif [ "$sb" -eq 3 ]; then
        echo no-base > "$res/state"
        echo "the base commit has no $src" > "$res/detail"
    elif [ "$sb" -ne 0 ]; then
        echo build-failed > "$res/state"
        echo "the base tree does not build $src" > "$res/detail"
        cat "$work/bin/base/$label.log" >&2 || true
    else
        echo built > "$res/state"
    fi
    if [ "$sh" -eq 0 ] && [ "$compiler" = cirka ] && [ -f "$root/bench/$name/llvm.keep" ]; then
        keep_llvm "$label" "$src"
    fi
}

# The list is read from file descriptor 3, so that the builds do not read
# it from their standard input.
while read -r -u 3 name impl compiler src; do
    selected "$name" || continue
    add_label "$name" "$impl" "$compiler" "$src"
done 3< <(bench_programs)
[ ${#labels[@]} -gt 0 ] || [ "$with_http" = 1 ] || die "no program selected"

# ---- 4. the same output ----------------------------------------------------

# (run_once, check_outputs and the functions they call are at the top, so
# that --check-outputs can run them alone.)
for label in "${labels[@]}"; do
    res="$work/res/$label"
    [ "$(cat "$res/state")" = built ] || continue
    check_outputs "bench/$(cat "$res/name")" "$res" "$work/bin/base/$label" "$work/bin/head/$label"
done

# ---- 5. wall-clock ---------------------------------------------------------

# One hyperfine invocation with both executables, FIRST then SECOND.
hf() { # JSON FIRST SECOND ARGS
    local json=$1 a=$2 b=$3 args=$4
    # shellcheck disable=SC2086
    hyperfine -N --warmup 2 --min-runs "$min_runs" --max-runs "$max_runs" --export-json "$json" \
        -n "$a" "$work/bin/$a/$label $args" -n "$b" "$work/bin/$b/$label $args" > "$json.log" 2>&1
}

wall_deadline=$((SECONDS + wall_budget))
for label in "${labels[@]}"; do
    res="$work/res/$label"
    [ "$(cat "$res/state")" = ok ] || continue
    if [ "$SECONDS" -gt "$wall_deadline" ]; then
        echo "skipped: the wall-clock budget of $wall_budget s is used" > "$res/wall"
        say "$label: wall-clock skipped (budget)"
        continue
    fi
    args=$(cat "$res/args_wall")
    start=$SECONDS
    # Twice, the order reversed: a drift of the runner falls on both.
    if hf "$res/pass1.json" base head "$args" && hf "$res/pass2.json" head base "$args"; then
        echo ok > "$res/wall"
        say "$label: wall-clock measured in $((SECONDS - start)) s"
    else
        tail -n 5 "$res/pass1.json.log" "$res/pass2.json.log" 2> /dev/null >&2 || true
        die "hyperfine failed on $label"
    fi
done

# ---- 6. instructions -------------------------------------------------------

# The instruction count of EXE with ARGS under callgrind, in $ir: a number,
# `timeout`, or `error`.
callgrind_ir() { # EXE ARGS TAG
    local cgout="$work/res/cg.$3.out" cglog="$work/res/cg.$3.log" rc=0
    rm -f "$cgout" "$cglog"
    # shellcheck disable=SC2086
    CIRKA_ALLOC=system timeout "$cg_timeout" valgrind --tool=callgrind \
        --callgrind-out-file="$cgout" --dump-line=no --dump-instr=no \
        "$1" $2 < /dev/null > /dev/null 2> "$cglog" || rc=$?
    if [ "$rc" -eq 124 ] || [ "$rc" -eq 137 ]; then
        ir=timeout
        return
    fi
    ir=$(awk '/^totals:/ { print $2; exit }' "$cgout" 2> /dev/null || true)
    if [ "$rc" -ne 0 ] || ! [[ ${ir:-} =~ ^[0-9]+$ ]]; then
        tail -n 8 "$cglog" >&2 || true
        ir=error
    fi
}

cg_deadline=$((SECONDS + cg_budget))
for label in "${labels[@]}"; do
    res="$work/res/$label"
    [ "$(cat "$res/state")" = ok ] || continue
    if [ "$SECONDS" -gt "$cg_deadline" ]; then
        echo "skipped" > "$res/cg"
        say "$label: callgrind skipped (budget)"
        continue
    fi
    # bench/<name>/ir.skip: no callgrind run (a program that opens the GPU,
    # whose count is the driver's start-up; bench/sprites).
    if [ -f "bench/$(cat "$res/name")/ir.skip" ]; then
        echo "skipped" > "$res/cg"
        say "$label: callgrind skipped (ir.skip)"
        continue
    fi
    args=$(cat "$res/args_cg")
    start=$SECONDS
    # A program whose threads hand work to each other (bench/<name>/ir.noisy,
    # BUG-0205, ADR-361) has an instruction count that moves from run to run:
    # it is measured $ir_noisy_runs times on each side, and the report
    # compares the ranges. The other programs are measured once.
    runs=1
    rm -f "$res/ir_noisy"
    name=$(cat "$res/name")
    if [ -f "bench/$name/ir.noisy" ]; then
        runs=$ir_noisy_runs
        echo "$runs" > "$res/ir_noisy"
    fi
    ir=
    ir_base= ir_head= bad=ok
    for ((k = 0; k < runs; k++)); do
        # The extra runs of a noisy program stop when the callgrind budget
        # is spent; the report takes the counts measured so far.
        if [ "$k" -gt 0 ] && [ "$SECONDS" -gt "$cg_deadline" ]; then
            say "$label: extra callgrind runs skipped (budget) after $k"
            break
        fi
        callgrind_ir "$work/bin/base/$label" "$args" base
        ir_base="$ir_base${ir_base:+ }$ir"
        [ "$ir" = error ] && bad=error
        [ "$ir" = timeout ] && [ "$bad" = ok ] && bad=timeout
        callgrind_ir "$work/bin/head/$label" "$args" head
        ir_head="$ir_head${ir_head:+ }$ir"
        [ "$ir" = error ] && bad=error
        [ "$ir" = timeout ] && [ "$bad" = ok ] && bad=timeout
        # No use in measuring on after a failure.
        [ "$bad" = ok ] || break
    done
    echo "$ir_base" > "$res/ir_base"
    echo "$ir_head" > "$res/ir_head"
    echo "$bad" > "$res/cg"
    say "$label: Ir base $ir_base head $ir_head, $((SECONDS - start)) s (arguments: ${args:-none})"
done

# ---- 7. the HTTP server ----------------------------------------------------

# bench/http-server/server.cirka of each tree against the same load
# (bench/http-server/load.rs of this tree): 16 connections, 6 rounds, the
# order alternating, so that the odd rounds are one pass and the even rounds
# the other. The speed is requests/s; the report turns it into the time of a
# request.
http_label=http-server.cirka
if [ "$with_http" = 1 ] && [ -f bench/http-server/server.cirka ] && selected http-server; then
    res="$work/res/$http_label"
    mkdir -p "$res"
    echo http-server > "$res/name"
    echo cirka > "$res/impl"
    echo http > "$res/kind"
    say "building $http_label"
    sb=0
    sh=0
    compile base cirka bench/http-server/server.cirka "$work/bin/base/$http_label" || sb=$?
    compile head cirka bench/http-server/server.cirka "$work/bin/head/$http_label" || sh=$?
    if [ "$sh" -ne 0 ]; then
        echo build-failed > "$res/state"
        echo "the head tree does not build bench/http-server/server.cirka" > "$res/detail"
        cat "$work/bin/head/$http_label.log" >&2 || true
    elif [ "$sb" -eq 3 ]; then
        echo no-base > "$res/state"
        echo "the base commit has no bench/http-server/server.cirka" > "$res/detail"
    elif [ "$sb" -ne 0 ]; then
        echo build-failed > "$res/state"
        echo "the base tree does not build bench/http-server/server.cirka" > "$res/detail"
        cat "$work/bin/base/$http_label.log" >&2 || true
    elif ! rustc -C opt-level=3 -o "$work/bin/http-load" bench/http-server/load.rs 2> "$work/log/http-load.log"; then
        cat "$work/log/http-load.log" >&2
        die "bench/http-server/load.rs does not build"
    else
        conns=16
        total=100000
        : > "$res/rounds.tsv"
        echo ok > "$res/state"
        echo "$conns connections, $total requests" > "$res/args_wall"
        for r in 1 2 3 4 5 6; do
            if ((r % 2)); then order="base head"; else order="head base"; fi
            for t in $order; do
                portf="$work/res/http.port.$t.$r"
                "$work/bin/$t/$http_label" 0 > "$portf" 2> "$portf.err" &
                pid=$!
                for _ in $(seq 200); do [ -s "$portf" ] && break; sleep 0.05; done
                port=$(head -1 "$portf" || true)
                line=
                if [[ $port =~ ^[0-9]+$ ]]; then
                    line=$(timeout 120 "$work/bin/http-load" "$port" "$conns" $((total / conns)) 2> "$portf.load.err" || true)
                fi
                kill "$pid" 2> /dev/null || true
                wait "$pid" 2> /dev/null || true
                rps=$(sed -n 's/.* rps=\([0-9]*\).*/\1/p' <<< "$line")
                p99=$(sed -n 's/.* p99_us=\([0-9.]*\).*/\1/p' <<< "$line")
                if [ -z "$rps" ]; then
                    echo run-failed > "$res/state"
                    echo "the $t server gave no answer to the load in round $r" > "$res/detail"
                    tail -n 5 "$portf.err" "$portf.load.err" >&2 || true
                    break 2
                fi
                printf '%s\t%s\t%s\t%s\n' "$t" "$r" "$rps" "${p99:-0}" >> "$res/rounds.tsv"
            done
        done
        [ "$(cat "$res/state")" != ok ] || say "$http_label: 6 rounds measured"
    fi
    labels+=("$http_label")
fi

# ---- 8. compile time -------------------------------------------------------

# `cirka check` of programs with long expressions (BUG-0069), by the release
# compiler of each tree, in the tree's directory. The inputs are generated
# here, in the v2 syntax (both trees read it), and are the same file for
# both. The runs alternate the order of the trees. One line per run in
# results.tsv: input, tree, run, milliseconds, maximum RSS in KiB (empty
# without /usr/bin/time), state (ok | timeout | exit <code> | skipped).
compile_dir="$work/compile"
rm -rf "$compile_dir"
compile_args=()
if [ "$with_compile" = 1 ]; then
    mkdir -p "$compile_dir/src"
    python3 -I - "$compile_dir/src" > "$compile_dir/inputs.tsv" <<'PY'
import os, sys

out = sys.argv[1]


def program(body, main):
    return (
        "-- syntax: v2\nmodule Main;\n\n" + body + "\nfn main() -> IO () { " + main + " }\n"
    )


def ones(n, sep):
    return sep.join(["1"] * n)


def else_if(n):
    steps = "".join("if (x == %d) { %d } else " % (k, k) for k in range(n))
    return "fn g(x : Int) -> Int { " + steps + "{ 0 } }\n"


inputs = [
    ("list-1000", "list literal, 1,000 elements",
     program("fn f() -> List Int { [" + ones(1000, ", ") + "] }\n", "printInt (sum f)")),
    ("list-4000", "list literal, 4,000 elements",
     program("fn f() -> List Int { [" + ones(4000, ", ") + "] }\n", "printInt (sum f)")),
    ("chain-5000", "chain of 5,000 `+`",
     program("fn f() -> Int { " + ones(5000, " + ") + " }\n", "printInt f")),
    ("else-if-1000", "1,000 `else if`", program(else_if(1000), "printInt (g 5)")),
]
for name, what, text in inputs:
    with open(os.path.join(out, name + ".cirka"), "w", encoding="utf-8") as f:
        f.write(text)
    print("%s\t%s" % (name, what))
PY
    have_time=0
    [ -x /usr/bin/time ] && have_time=1
    : > "$compile_dir/results.tsv"
    while IFS=$'\t' read -r input _; do
        src="$compile_dir/src/$input.cirka"
        declare -A gave_up=()
        for ((k = 1; k <= compile_runs; k++)); do
            if ((k % 2)); then order="base head"; else order="head base"; fi
            for t in $order; do
                d=${tree_dir[$t]}
                if [ -n "${gave_up[$t]:-}" ]; then
                    printf '%s\t%s\t%s\t\t\tskipped\n' "$input" "$t" "$k" >> "$compile_dir/results.tsv"
                    continue
                fi
                rssf="$compile_dir/rss.$input.$t.$k"
                logf="$compile_dir/log.$input.$t.$k"
                rm -f "$rssf"
                s=$(date +%s%N)
                rc=0
                if [ "$have_time" = 1 ]; then
                    # /usr/bin/time waits for `timeout`, whose usage includes
                    # the compiler it waited for: the RSS is the compiler's.
                    (cd "$d" && /usr/bin/time -f '%M' -o "$rssf" \
                        timeout "$compile_timeout" "$d/target/release/cirka" check --syntax=v2 "$src") \
                        < /dev/null > "$logf" 2>&1 || rc=$?
                else
                    (cd "$d" && timeout "$compile_timeout" "$d/target/release/cirka" check --syntax=v2 "$src") \
                        < /dev/null > "$logf" 2>&1 || rc=$?
                fi
                e=$(date +%s%N)
                ms=$(((e - s) / 1000000))
                rss=
                if [ -f "$rssf" ]; then
                    rss=$(tail -n 1 "$rssf")
                    [[ $rss =~ ^[0-9]+$ ]] || rss=
                fi
                case $rc in
                    0) state=ok ;;
                    124) state=timeout; gave_up[$t]=1 ;;
                    *) state="exit $rc" ;;
                esac
                printf '%s\t%s\t%s\t%s\t%s\t%s\n' "$input" "$t" "$k" "$ms" "$rss" "$state" \
                    >> "$compile_dir/results.tsv"
                say "compile time: $input, $t, run $k: $ms ms, RSS ${rss:-?} KiB, $state"
                [ "$state" = ok ] || tail -n 5 "$logf" >&2 || true
            done
        done
        unset gave_up
    done < "$compile_dir/inputs.tsv"
    compile_args=(--compile "$compile_dir")
fi

# ---- 9. the report ---------------------------------------------------------

rc=0
python3 -I scripts/bench-compare-report.py "$work/res" "$out" --base "$base" --head "$head_sha" \
    "${compile_args[@]}" || rc=$?
say "the report is in $out (report.md, report.json)"
exit "$rc"
