#!/usr/bin/env bash
# Builds and compares every implementation found in bench/<name>/ with
# hyperfine (10-testing.md §5). Usage: bench/run.sh [name...]
#
#   mir/main.mir   hand-written MIR            (cirka-mir build)
#   mir-perceus/main.mir  MIR without dup/drop (cirka-mir build --perceus)
#   main.cirka     CirkaLang                   (cirka build)
#   direct.cirka   CirkaLang without the abstraction main.cirka measures
#                  (bench/effects: the handlers called by name)
#   own.chs        aCHC with ownership         (achc build)
#   plain.hs       plain Haskell: aCHC and GHC -O2
#   rust/main.rs   Rust baseline               (rustc -C opt-level=3)
#
# Program arguments come from bench/<name>/args. Results (markdown/JSON)
# go to docs/artifacts/bench/ (git-ignored).
set -euo pipefail
cd "$(dirname "$0")/.."
[ -n "${CIRKA_ROOT:-}" ] || source scripts/env.sh
out=docs/artifacts/bench
bin=_build/bench
mkdir -p "$out" "$bin"
cargo build -q --release -p cirka-driver -p achc -p cirka
scripts/build-runtime.sh
runs="${CIRKA_BENCH_RUNS:-5}"
# A CirkaLang program that does not build is reported with the errors of
# the compiler, and the script fails at the end: its row is not left out
# of the table without a word.
failed=()
cirka_build() { # SRC OUT
  if target/release/cirka build -O2 -o "$2" "$1" 2>"$2.log"; then
    return 0
  fi
  echo "bench/run.sh: \`cirka build -O2 $1\` failed, so its row is missing:" >&2
  cat "$2.log" >&2
  failed+=("$1")
  return 1
}
# GHC -O2: CIRKA_GHC unset means `ghc`, empty means none (the rule of CIRKA_Z3
# and of the tests, BUG-0341). When it is not used, say so once.
ghc="${CIRKA_GHC-ghc}"
if [ -z "$ghc" ]; then
  echo "bench: skipped the GHC -O2 runs: CIRKA_GHC is empty" >&2
elif ! command -v "$ghc" >/dev/null; then
  echo "bench: skipped the GHC -O2 runs: cannot run $ghc" >&2
  ghc=
fi
names=("$@")
if [ ${#names[@]} -eq 0 ]; then
  for d in bench/*/; do names+=("$(basename "$d")"); done
fi
for name in "${names[@]}"; do
  dir="bench/$name"
  [ -d "$dir" ] || continue
  args="$(cat "$dir/args" 2>/dev/null || true)"
  cmds=()
  if [ -f "$dir/mir/main.mir" ]; then
    target/release/cirka-mir build -O2 -o "$bin/$name-mir" "$dir/mir/main.mir"
    cmds+=(-n mir "$bin/$name-mir $args")
  fi
  if [ -f "$dir/mir-perceus/main.mir" ]; then
    target/release/cirka-mir build --perceus -O2 -o "$bin/$name-mir-perceus" "$dir/mir-perceus/main.mir"
    cmds+=(-n mir-perceus "$bin/$name-mir-perceus $args")
  fi
  if [ -f "$dir/main.cirka" ] && cirka_build "$dir/main.cirka" "$bin/$name-cirka"; then
    cmds+=(-n cirka "$bin/$name-cirka $args")
  fi
  if [ -f "$dir/direct.cirka" ] && cirka_build "$dir/direct.cirka" "$bin/$name-cirka-direct"; then
    cmds+=(-n cirka-direct "$bin/$name-cirka-direct $args")
  fi
  if [ -f "$dir/own.chs" ] && target/release/achc build -O2 -o "$bin/$name-chs" "$dir/own.chs" 2>/dev/null; then
    cmds+=(-n achc-own "$bin/$name-chs $args")
  fi
  if [ -f "$dir/plain.hs" ]; then
    if target/release/achc build -O2 -o "$bin/$name-achc" "$dir/plain.hs" 2>/dev/null; then
      cmds+=(-n achc-plain "$bin/$name-achc $args")
    fi
    if [ -n "$ghc" ]; then
      "$ghc" -O2 -v0 -outputdir "$bin/ghc-$name" -o "$bin/$name-ghc" "$dir/plain.hs"
      cmds+=(-n ghc-O2 "$bin/$name-ghc $args")
    fi
  fi
  if [ -f "$dir/rust/main.rs" ]; then
    rustc -C opt-level=3 -o "$bin/$name-rust" "$dir/rust/main.rs"
    cmds+=(-n rust "$bin/$name-rust $args")
  fi
  # A directory without these (bench/http-server has its own run.sh).
  [ ${#cmds[@]} -gt 0 ] || continue
  echo "== $name"
  hyperfine -N -w 1 -r "$runs" --export-markdown "$out/$name.md" --export-json "$out/$name.json" "${cmds[@]}"
  # peak RSS of each implementation: GNU time, or getrusage from python3
  # (whose values include the forked interpreter: about 11 MB at least)
  for ((i = 1; i < ${#cmds[@]}; i += 3)); do
    label="${cmds[$i]}"; cmd="${cmds[$((i + 1))]}"
    if [ -x /usr/bin/time ]; then
      rss=$( { /usr/bin/time -f '%M' $cmd >/dev/null; } 2>&1 | tail -1 )
    else
      rss=$(python3 -c 'import resource, subprocess, sys
subprocess.run(sys.argv[1:], stdout=subprocess.DEVNULL, check=True)
print(resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss)' $cmd)
    fi
    echo "max RSS $label: ${rss} KiB" | tee -a "$out/$name.md"
  done
done
if [ ${#failed[@]} -gt 0 ]; then
  echo "bench/run.sh: not built: ${failed[*]}" >&2
  exit 1
fi
