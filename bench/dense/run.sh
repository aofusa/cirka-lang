#!/usr/bin/env bash
# The dense kernel benchmarks (FEAT-0330, 19-dense-simd.md §10). Builds
# every version of bench/dense/<name>/, runs each one's check and compares
# it with <name>/check, measures them on one processor, and writes
# report.md and results.json to docs/artifacts/bench/dense/ (git-ignored).
#
#   main.cirka            CirkaLang          cirka build -O2 (as bench/run.sh)
#   rust/main.rs          plain Rust         rustc -C opt-level=3
#                                            -C target-cpu=x86-64-v3
#                                            -C codegen-units=1 -C panic=abort
#   c/main.c              plain C            $CIRKA_CLANG -O3 -march=x86-64-v3
#   rust-intrin/main.rs   Rust with AVX2 and FMA intrinsics (recorded only)
#   naive/main.c          the naive triple loop in C (recorded only)
#
# Every version runs on one thread; the script pins it to one processor
# with `taskset -c` when there is one. A program prints, for each size, one
# line of integers: `bench= size= calls= t_med= t_min= t_max= t_half= flops=
# sum= kernel=` (the times are those of one measurement of `calls` calls, in
# ns; `t_half` is the time of `calls / 2` calls, or `none` when no doubling
# happened; `sum` is a checksum of the kernel's output, computed after the
# clock stops). report.py makes the tables and the ratios, puts the rows below
# the criterion of §10.3 first, and lists the rows whose `t_med / t_half` is
# outside 1.6-2.4 (it only reports).
#
# It also writes, for each CirkaLang program, the LLVM IR that `cirka build
# -O2` hands to LLVM (after CirkaLang's optimizations, before LLVM's) to
# $out/ir/<name>.ll, and that IR after `opt -O2` ($CIRKA_OPT) to
# $out/ir/<name>.opt.ll, to check that the kernel calls stay between the two
# clock reads (a failure to write either is a warning).
#
# The script fails (non-zero status) on a build failure, a missing tool, a
# program that fails, a check output that differs from <name>/check, or two
# versions whose checksums differ for one size. A slow row never fails it.
# Usage: bench/dense/run.sh [name...] (in the Docker image).
set -euo pipefail
cd "$(dirname "$0")/../.."
[ -n "${CIRKA_ROOT:-}" ] || source scripts/env.sh
out=docs/artifacts/bench/dense
bin=_build/bench/dense
mkdir -p "$out" "$out/ir" "$bin"

die() {
  echo "bench/dense/run.sh: $*" >&2
  exit 1
}

clang="${CIRKA_CLANG:-clang}"
command -v "$clang" > /dev/null || die "the C compiler \`$clang\` (CIRKA_CLANG) is not found"
opt="${CIRKA_OPT:-opt}"
command -v rustc > /dev/null || die "rustc is not found"
command -v python3 > /dev/null || die "python3 is not found"
cargo build -q --release -p cirka || die "cargo build of cirka failed"
scripts/build-runtime.sh || die "scripts/build-runtime.sh failed"
cirka="${CARGO_TARGET_DIR:-target}/release/cirka"

rustflags=(-C opt-level=3 -C target-cpu=x86-64-v3 -C codegen-units=1 -C panic=abort --edition 2021)
cflags=(-O3 -march=x86-64-v3)

benches=(sgemm q4gemv dot axpy softmax rmsnorm)
[ $# -eq 0 ] || benches=("$@")

# One processor: the first one this process may run on.
pin=()
cpu_id=none
if command -v taskset > /dev/null; then
  cpu_id=$(taskset -pc $$ | sed 's/.*: *//; s/[,-].*//')
  pin=(taskset -c "$cpu_id")
fi
cpu_model=$(grep -m 1 '^model name' /proc/cpuinfo 2> /dev/null | sed 's/^[^:]*: *//' || true)

# Builds one version: IMPL EXE COMMAND... (the log next to the executable).
build() {
  local impl=$1 exe=$2
  shift 2
  if ! "$@" > "$exe.log" 2>&1; then
    cat "$exe.log" >&2
    die "building $impl failed: $*"
  fi
}

raw="$out/raw.txt"
: > "$raw"
skipped=()
for name in "${benches[@]}"; do
  dir="bench/dense/$name"
  [ -f "$dir/main.cirka" ] || die "$dir/main.cirka does not exist"
  exe="$bin/$name"
  impls=(cirka rust c)
  build "$name/cirka" "$exe-cirka" "$cirka" build -O2 -o "$exe-cirka" "$dir/main.cirka"
  "$cirka" build -O2 --emit=llvm --build-dir="$bin/$name-ir" -o "$out/ir/$name.ll" \
    "$dir/main.cirka" > "$bin/$name-ir.log" 2>&1 \
    || echo "warning: the LLVM IR of $name was not written (see $bin/$name-ir.log)" >&2
  if [ -s "$out/ir/$name.ll" ]; then
    "$opt" -O2 -S -o "$out/ir/$name.opt.ll" "$out/ir/$name.ll" > "$bin/$name-opt.log" 2>&1 \
      || echo "warning: \`$opt -O2\` failed on the IR of $name (see $bin/$name-opt.log)" >&2
  fi
  build "$name/rust" "$exe-rust" rustc "${rustflags[@]}" -o "$exe-rust" "$dir/rust/main.rs"
  build "$name/c" "$exe-c" "$clang" "${cflags[@]}" -o "$exe-c" "$dir/c/main.c" -lm
  if [ -f "$dir/rust-intrin/main.rs" ]; then
    build "$name/rust-intrin" "$exe-rust-intrin" \
      rustc "${rustflags[@]}" -o "$exe-rust-intrin" "$dir/rust-intrin/main.rs"
    impls+=(rust-intrin)
  fi
  if [ -f "$dir/naive/main.c" ]; then
    build "$name/naive" "$exe-naive" "$clang" "${cflags[@]}" -o "$exe-naive" "$dir/naive/main.c" -lm
    impls+=(naive)
  fi

  # The check run of each version, compared with the check file (its first
  # line is the arguments). CirkaLang runs with the leak check.
  check_args=$(head -n 1 "$dir/check")
  want="$bin/$name.check.want"
  tail -n +2 "$dir/check" > "$want"
  measured=()
  for impl in "${impls[@]}"; do
    got="$bin/$name-$impl.check"
    # shellcheck disable=SC2086
    CIRKA_LEAK_CHECK=1 "$exe-$impl" $check_args > "$got" 2> "$got.err" \
      || { cat "$got.err" >&2; die "$name/$impl: the check run failed"; }
    if [ "$impl" = rust-intrin ] && grep -q '^rust-intrin: this CPU has no AVX2' "$got"; then
      skipped+=("$name/$impl")
      continue
    fi
    if ! cmp -s "$want" "$got"; then
      diff -u "$want" "$got" >&2 || true
      die "$name/$impl: the check output differs from $dir/check"
    fi
    measured+=("$impl")
  done

  # The measurements: each line gets the name of the version.
  for impl in "${measured[@]}"; do
    echo "== $name/$impl" >&2
    res="$bin/$name-$impl.out"
    # shellcheck disable=SC2046
    "${pin[@]}" "$exe-$impl" $(cat "$dir/args") > "$res" \
      || die "$name/$impl: the measuring run failed"
    grep -q '^bench=' "$res" || die "$name/$impl: the measuring run printed no result"
    grep '^bench=' "$res" | sed "s/^/impl=$impl /" | tee -a "$raw" >&2
  done
done

# The tables, the ratios and the comparison of the checksums (a mismatch
# makes report.py exit with 2 after it wrote the report).
status=0
python3 -I bench/dense/report.py \
  --raw "$raw" \
  --out "$out" \
  --cpu "${cpu_model:-unknown}" \
  --pinned "$cpu_id" \
  --rustc "$(rustc --version)" \
  --rustflags "${rustflags[*]}" \
  --cc "$("$clang" --version | head -n 1)" \
  --cflags "${cflags[*]}" \
  --skipped "${skipped[*]:-}" || status=$?
[ -f "$out/report.md" ] && cat "$out/report.md"
[ "$status" -eq 0 ] || die "report.py failed (status $status): see $out/report.md"
