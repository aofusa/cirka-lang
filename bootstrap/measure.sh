#!/usr/bin/env bash
# Measures Stage 0 (`cirka`, a release build) against Stage 1 (the selfhost
# compiler `cirkas` that Stage 0 built) (FEAT-0318, 17-selfhost.md §10.3,
# ADR-351). Run in the Docker image (cargo, clang, hyperfine, python3), from
# CI by the job `bench` (`ci-bootstrap-measure: 1`):
#
#   bootstrap/measure.sh
#
# What it does:
#   1. Stage 0: CIRKA_STAGE0, else `cargo build --release -p cirka`. The
#      runtime: CIRKA_RUNTIME_DIR, else scripts/build-runtime.sh's.
#   2. bootstrap/build.sh with that Stage 0, into $WORK/bootstrap: Stage 1,
#      Stage 2 and Stage 3, the fixed point, and one wall time per step.
#   3. Compile time of the selfhost (hyperfine, CIRKA_MEASURE_SELF_RUNS
#      runs): Stage 0 (`cirka build $CIRKA_STAGE1_OPT`), Stage 1 and Stage 2
#      (`cirkas build`), each to an executable with the release runtime.
#   4. Compile time of the common tests (selfhost/tests/run/*.cirka, all of
#      them in one command, CIRKA_MEASURE_RUNS runs): Stage 0 at -O2 and
#      Stage 1.
#   5. Run time of the compute-heavy programs of the common tests
#      (bench_trees, bench_loop, bench_strings) with a larger argument,
#      built by Stage 0 at -O2 and by Stage 1, release runtime: both are run
#      once and must print the same; then hyperfine (--warmup 2, at least
#      10 runs) with both in one invocation.
#   6. report.md (medians and ratios) and the hyperfine JSON files in
#      $CIRKA_MEASURE_OUT.
# Release builds only: Stage 0 is cargo's release build, and every program
# links the release runtime.
#
# Exit code: 0; 1 when the bootstrap found no fixed point or the two
# builds of a program print differently (the rest is still measured); 2 on
# a build or tool error.
#
# Environment (all optional; .env.sample documents them):
#   CIRKA_STAGE0, CIRKA_STAGE1_OPT, CIRKA_RUNTIME_DIR, CIRKA_CLANG
#                            as for bootstrap/build.sh
#   CIRKA_MEASURE_SELF_RUNS  hyperfine runs of the selfhost's compile (3)
#   CIRKA_MEASURE_RUNS       hyperfine runs of the common tests' compile (5)
#   CIRKA_MEASURE_WORK       executables and logs (_build/bootstrap-measure)
#   CIRKA_MEASURE_OUT        the report (docs/artifacts/bootstrap-measure)
set -Eeuo pipefail
# An unexpected failure is an error (2), never a missing fixed point (1).
trap 'exit 2' ERR
export LC_ALL=C
cd "$(dirname "$0")/.."
root=$PWD
[ -n "${CIRKA_ROOT:-}" ] || source scripts/env.sh
# The measured programs run without the leak check and with the default
# allocator, whatever the caller's environment says.
unset CIRKA_LEAK_CHECK CIRKA_ALLOC CIRKA_STATS

say() { echo "bootstrap-measure: $*"; }
die() { echo "bootstrap-measure: error: $*" >&2; exit 2; }

[ "$#" -eq 0 ] || die "usage: bootstrap/measure.sh (settings come from the environment)"
[ "$(uname -s)" = Linux ] || die "Linux only"
for tool in hyperfine python3 cmp; do
    command -v "$tool" >/dev/null || die "$tool is not installed (the Docker image has it)"
done

self_runs=${CIRKA_MEASURE_SELF_RUNS:-3}
test_runs=${CIRKA_MEASURE_RUNS:-5}
opt=${CIRKA_STAGE1_OPT:--O2}
work=${CIRKA_MEASURE_WORK:-_build/bootstrap-measure}
out=${CIRKA_MEASURE_OUT:-docs/artifacts/bootstrap-measure}
mkdir -p "$work" "$out"
work=$(cd "$work" && pwd)
out=$(cd "$out" && pwd)
# Only directories this script made are emptied: a mistaken
# CIRKA_MEASURE_WORK or CIRKA_MEASURE_OUT (the repository, a source
# directory) must never lose files.
for d in "$work" "$out"; do
    case "$d" in
        / | "$root" | "$root/selfhost"* | "$root/bootstrap"* | "$root/tests"* | "$root/crates"* | "$root/lib"*)
            die "$d would empty a source directory" ;;
    esac
    if [ -n "$(ls -A "$d")" ] && [ ! -e "$d/.bootstrap-measure" ]; then
        die "$d is not empty and was not made by bootstrap/measure.sh"
    fi
    : >"$d/.bootstrap-measure"
done
rm -rf "${work:?}/bootstrap" "$work/self" "$work/tests" "$work/runs" "$work/runtime"
rm -f "$out"/*.json "$out/report.md" "$out/summary.txt"
mkdir -p "$work/self" "$work/tests/s0" "$work/tests/s1" "$work/runs"
selfhost=$root/selfhost
lib=$root/selfhost/lib
status=0

# ---- 1. Stage 0 and the runtime ------------------------------------------------

if [ -n "${CIRKA_STAGE0:-}" ]; then
    stage0=$CIRKA_STAGE0
else
    say "building Stage 0 (cargo build --release -p cirka)"
    cargo build -q --release -p cirka || die "cargo build of Stage 0 failed"
    stage0=${CARGO_TARGET_DIR:-$root/target}/release/cirka
fi
[ -x "$stage0" ] || die "Stage 0 is not an executable: $stage0"
stage0=$(cd "$(dirname "$stage0")" && pwd)/$(basename "$stage0")

if [ -n "${CIRKA_RUNTIME_DIR:-}" ]; then
    rt=$(cd "$CIRKA_RUNTIME_DIR" && pwd) || die "CIRKA_RUNTIME_DIR is not a directory"
else
    scripts/build-runtime.sh || die "scripts/build-runtime.sh failed"
    rt=$work/runtime
    mkdir -p "$rt/debug"
    cp target/rt/release/libcirka_rt.a "$rt/libcirka_rt.a"
    cp target/rt-debug/release/libcirka_rt.a "$rt/debug/libcirka_rt.a"
fi
export CIRKA_RUNTIME_DIR=$rt
clang=${CIRKA_CLANG:-clang}
case "$clang" in
    */*) ;;
    *) clang=$(command -v "$clang") || die "${CIRKA_CLANG:-clang} is not installed" ;;
esac
export CIRKA_CLANG=$clang

# ---- 2. the bootstrap --------------------------------------------------------

say "bootstrap/build.sh with Stage 0 = $stage0 ($opt)"
bs=0
CIRKA_ROOT=$root CIRKA_STAGE0=$stage0 CIRKA_STAGE1_OPT=$opt CIRKA_BOOTSTRAP_STAGE1= \
    CIRKA_BOOTSTRAP_OUT=$work/bootstrap bootstrap/build.sh || bs=$?
case $bs in
    0) ;;
    1) say "the bootstrap found no fixed point; measuring the rest"; status=1 ;;
    *) die "bootstrap/build.sh failed (exit code $bs)" ;;
esac
cp "$work/bootstrap/summary.txt" "$out/summary.txt"
stage1=$work/bootstrap/stage1/cirkas
stage2=$work/bootstrap/stage2/cirkas

# The commands of the measured builds, in a script that hyperfine runs (the
# paths are quoted once here).
helper=$work/compile.sh
{
    echo '#!/usr/bin/env bash'
    echo '# Generated by bootstrap/measure.sh: compiles with one stage.'
    echo 'set -euo pipefail'
    printf 'stage0=%q\nstage1=%q\nstage2=%q\n' "$stage0" "$stage1" "$stage2"
    printf 'lib=%q\nrt=%q\nclang=%q\nopt=%q\nwork=%q\nselfhost=%q\n' \
        "$lib" "$rt" "$clang" "$opt" "$work" "$selfhost"
    printf 'tests=%q\n' "$selfhost/tests/run"
    cat <<'EOF'
# compile.sh STAGE WHAT [SRC OUT]: WHAT is self (the selfhost into
# $work/self/STAGE), tests (every common test into $work/tests) or one
# (SRC into the executable OUT, at -O2 for Stage 0).
cirkas_build() { # EXE SRC OUT
    "$1" build --lib "$lib" --runtime-dir "$rt" --runtime=release --clang "$clang" -o "$3" "$2"
}
cirka_build() { # LEVEL SRC OUT
    "$stage0" build "$1" --runtime=release "--build-dir=$3.obj" -o "$3" "$2"
}
one() { # STAGE LEVEL SRC OUT
    case $1 in
        stage0) cirka_build "$2" "$3" "$4" ;;
        stage1) cirkas_build "$stage1" "$3" "$4" ;;
        stage2) cirkas_build "$stage2" "$3" "$4" ;;
        *) echo "compile.sh: unknown stage $1" >&2; exit 2 ;;
    esac
}
case $2 in
    self)
        mkdir -p "$work/self/$1"
        one "$1" "$opt" "$selfhost" "$work/self/$1/cirkas" ;;
    tests)
        d=$work/tests/$1
        mkdir -p "$d"
        for f in "$tests"/*.cirka; do one "$1" -O2 "$f" "$d/prog"; done ;;
    one)
        one "$1" -O2 "$3" "$4" ;;
    *) echo "compile.sh: unknown target $2" >&2; exit 2 ;;
esac
EOF
} >"$helper"
chmod +x "$helper"

# ---- 3. the selfhost's compile time ----------------------------------------------

say "the compile time of the selfhost ($self_runs runs each)"
hyperfine --style basic --runs "$self_runs" --export-json "$out/self.json" \
    -n stage0 "$(printf %q "$helper") stage0 self" \
    -n stage1 "$(printf %q "$helper") stage1 self" \
    -n stage2 "$(printf %q "$helper") stage2 self" \
    || die "hyperfine of the selfhost's compile failed"

# ---- 4. the common tests' compile time -------------------------------------------

ntests=$(find "$selfhost/tests/run" -maxdepth 1 -name '*.cirka' | wc -l)
say "the compile time of the $ntests common tests ($test_runs runs each)"
hyperfine --style basic --runs "$test_runs" --export-json "$out/tests.json" \
    -n stage0 "$helper stage0 tests" \
    -n stage1 "$helper stage1 tests" \
    || die "hyperfine of the common tests' compile failed"

# ---- 5. the run time of the programs ---------------------------------------------

# name and argument: about a second for Stage 0's executable.
programs=("bench_trees 18" "bench_loop 1000000" "bench_strings 100000")
for p in "${programs[@]}"; do
    read -r name arg <<<"$p"
    src=$selfhost/tests/run/$name.cirka
    [ -f "$src" ] || die "no $src"
    for s in stage0 stage1; do
        "$helper" "$s" one "$src" "$work/runs/$name-$s" >"$work/runs/$name-$s.log" 2>&1 \
            || { cat "$work/runs/$name-$s.log" >&2; die "$s cannot build $name"; }
    done
    "$work/runs/$name-stage0" "$arg" >"$work/runs/$name-stage0.out" || die "$name (Stage 0) failed"
    "$work/runs/$name-stage1" "$arg" >"$work/runs/$name-stage1.out" || die "$name (Stage 1) failed"
    if ! cmp -s "$work/runs/$name-stage0.out" "$work/runs/$name-stage1.out"; then
        echo "bootstrap-measure: $name $arg prints differently with Stage 0 and Stage 1; not timed" >&2
        status=1
        continue
    fi
    say "the run time of $name $arg"
    hyperfine --style basic --warmup 2 --min-runs 10 --export-json "$out/run-$name.json" \
        -n stage0 "$(printf %q "$work/runs/$name-stage0") $arg" \
        -n stage1 "$(printf %q "$work/runs/$name-stage1") $arg" \
        || die "hyperfine of $name failed"
done

# ---- 6. the report -------------------------------------------------------------

python3 -I - "$out" "$ntests" "$(git rev-parse HEAD 2>/dev/null || echo unknown)" "$opt" "${programs[@]}" <<'EOF'
import json, os, sys

out, ntests, commit, opt = sys.argv[1:5]
programs = [p.split() for p in sys.argv[5:]]


def medians(name):
    path = os.path.join(out, name)
    if not os.path.exists(path):
        return {}
    with open(path) as f:
        return {r["command"]: r["median"] for r in json.load(f)["results"]}


def cell(m, k):
    return f"{m[k]:.3f}" if k in m else "-"


def ratio(m, a, b):
    return f"{m[a] / m[b]:.2f}" if a in m and b in m and m[b] > 0 else "-"


lines = [
    "# Stage 0 / Stage 1 (bootstrap/measure.sh, FEAT-0318)",
    "",
    f"commit {commit}; Stage 0 = `cirka` (cargo release build); Stage 1 = `cirkas` built by Stage 0 at {opt}; "
    "Stage 2 = `cirkas` built by Stage 1; release runtime; medians of hyperfine in seconds.",
    "",
    "## Compile time",
    "",
    "| input | Stage 0 | Stage 1 | Stage 2 | Stage 1 / Stage 0 |",
    "|-------|--------:|--------:|--------:|------------------:|",
]
s = medians("self.json")
lines.append(
    f"| selfhost (to an executable; Stage 0 at {opt}) | {cell(s, 'stage0')} | {cell(s, 'stage1')} "
    f"| {cell(s, 'stage2')} | {ratio(s, 'stage1', 'stage0')} |"
)
t = medians("tests.json")
lines.append(
    f"| the {ntests} common tests (each to an executable; Stage 0 at -O2) | {cell(t, 'stage0')} "
    f"| {cell(t, 'stage1')} | - | {ratio(t, 'stage1', 'stage0')} |"
)
lines += [
    "",
    "## Run time of the generated code",
    "",
    "| program | argument | Stage 0 -O2 | Stage 1 | Stage 1 / Stage 0 |",
    "|---------|---------:|------------:|--------:|------------------:|",
]
for name, arg in programs:
    r = medians(f"run-{name}.json")
    lines.append(
        f"| {name} | {arg} | {cell(r, 'stage0')} | {cell(r, 'stage1')} | {ratio(r, 'stage1', 'stage0')} |"
    )
lines += ["", "## bootstrap/build.sh (one run)", "", "```"]
try:
    with open(os.path.join(out, "summary.txt")) as f:
        lines += f.read().rstrip("\n").split("\n")
except OSError:
    lines.append("(no summary)")
lines += ["```", ""]
with open(os.path.join(out, "report.md"), "w") as f:
    f.write("\n".join(lines))
print("\n".join(lines))
EOF
say "report: $out/report.md"
exit "$status"
