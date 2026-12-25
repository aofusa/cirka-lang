#!/usr/bin/env bash
# The cost of calls between C and CirkaLang (FEAT-1041). Usage:
# bench/ffi/run.sh [N]  (N calls per run, default 10000000; best of 5).
# Builds with the release compiler and runtime, then runs both programs.
# The output goes to the terminal and to docs/artifacts/bench/ffi/ (git-ignored).
set -euo pipefail
cd "$(dirname "$0")/../.."
[ -n "${CIRKA_ROOT:-}" ] || source scripts/env.sh
cargo build -q --release -p cirka
scripts/build-runtime.sh
out="$PWD/docs/artifacts/bench/ffi"
mkdir -p "$out"
CIRKA="$PWD/target/release/cirka" CC="${CIRKA_CLANG:-clang}" AR="${CIRKA_AR:-ar}" \
    CIRKA_INCLUDE="$PWD/crates/cirka-runtime/include" OUT="$out" sh bench/ffi/build.sh
n="${1:-10000000}"
{
  echo "== C -> CirkaLang (N = $n)"
  "$out/driver" "$n"
  echo "== CirkaLang -> C (N = $n)"
  "$out/cirka_to_c" "$n"
} | tee "$out/result.txt"
# The allocations of a whole run, at N and 2N: equal when nothing is
# allocated per call.
for p in driver cirka_to_c; do
  for m in 1000 2000; do
    echo "$p $m: $(CIRKA_STATS=1 "$out/$p" "$m" 2>&1 >/dev/null | grep -o 'allocs=[0-9]*')"
  done
done
