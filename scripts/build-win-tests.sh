#!/usr/bin/env bash
# Builds the Windows test binaries (FEAT-0054, ADR-284,
# docs/design/15-gpu-and-remote.md §3.3): run by the `tests` stage of
# docker/Dockerfile.windows (scripts/build-cross.sh windows --tests), on
# Linux. Nothing here runs a Windows program; scripts/win-run-tests.ps1
# runs them on the Windows host.
#
#   scripts/build-win-tests.sh OUT
#
# Needs (the stage sets them):
#   CIRKA_CLANG            clang of the LLVM of the generated IR
#   CIRKA_WINDOWS_SDK_DIR  the MSVC CRT and the Windows SDK (xwin's layout)
#   CIRKA_RUNTIME_DIR      the runtime: x86_64-pc-windows-msvc/cirka_rt.lib
#                          and .../debug/cirka_rt.lib
#   CIRKA_BIN              the Linux `cirka` (default target/release/cirka)
#
# Writes OUT (removed first):
#   bin/<name>.exe          each program of tests/cirkalang/windows-smoke.txt
#                           with the release runtime, and <name>-debug.exe
#                           with the debug runtime; bin/runtime-<crate>.exe,
#                           the unit tests of cirka-runtime
#   expected/<name>.stdout  the expected standard output (the run harness's
#                           file: <name>.windows.stdout if it exists, else
#                           <name>.stdout)
#   stdin/<name>.stdin      the standard input, for the programs with one
#   manifest.tsv            one line per executable, tab separated: name,
#                           executable, expected stdout file, expected exit
#                           code, stdin file, arguments (space separated);
#                           `-` for none. Paths are relative to OUT. Lines
#                           starting with `#` are comments
#
# The programs get no arguments, as in the run harness; the runner sets
# CIRKA_LEAK_CHECK=1 and CIRKA_STATS=1 as the harness does. A program that
# fails to build is reported, the others are still built, and the script
# then fails.
set -euo pipefail
cd "$(dirname "$0")/.."

out=${1:?usage: scripts/build-win-tests.sh OUT}
triple=x86_64-pc-windows-msvc
list=tests/cirkalang/windows-smoke.txt
cirka=${CIRKA_BIN:-target/release/cirka}
: "${CIRKA_CLANG:?set CIRKA_CLANG}"
: "${CIRKA_WINDOWS_SDK_DIR:?set CIRKA_WINDOWS_SDK_DIR}"
: "${CIRKA_RUNTIME_DIR:?set CIRKA_RUNTIME_DIR}"
export CIRKA_CLANG CIRKA_WINDOWS_SDK_DIR CIRKA_RUNTIME_DIR

rm -rf "$out"
mkdir -p "$out/bin" "$out/expected" "$out/stdin"
work=$(mktemp -d)
manifest="$out/manifest.tsv"
printf '# name\texecutable\tstdout\texitcode\tstdin\targs\n' >"$manifest"

# The value of the header line `-- syntax:` of a program (the comment
# lines before the code), as the run harness reads it.
syntax_of() {
    awk '/^[[:space:]]*$/ { next }
         /^[[:space:]]*--/ { if (sub(/^[[:space:]]*--[[:space:]]*syntax:[[:space:]]*/, "")) { sub(/[[:space:]]+$/, ""); print; exit } next }
         { exit }' "$1"
}

# The expectation file `ext` of a test on Windows: the per-OS file first.
expect_file() {
    if [ -f "$1.windows.$2" ]; then
        echo "$1.windows.$2"
    else
        echo "$1.$2"
    fi
}

failed=()
programs=0
while IFS= read -r line || [ -n "$line" ]; do
    entry=$(printf '%s' "$line" | sed 's/#.*//; s/^[[:space:]]*//; s/[[:space:]]*$//')
    [ -n "$entry" ] || continue
    base="tests/cirkalang/run/$entry"
    src="$base.cirka"
    if [ ! -f "$src" ]; then
        echo "build-win-tests: $list names $entry, but $src does not exist" >&2
        failed+=("$entry")
        continue
    fi
    name=${entry//\//_}
    stdout=$(expect_file "$base" stdout)
    if [ ! -f "$stdout" ]; then
        echo "build-win-tests: $entry has no $stdout" >&2
        failed+=("$entry")
        continue
    fi
    cp "$stdout" "$out/expected/$name.stdout"
    code=0
    codefile=$(expect_file "$base" exitcode)
    if [ -f "$codefile" ]; then
        code=$(tr -d '[:space:]' <"$codefile")
    fi
    stdin=-
    if [ -f "$base.stdin" ]; then
        cp "$base.stdin" "$out/stdin/$name.stdin"
        stdin="stdin/$name.stdin"
    fi
    syntax=$(syntax_of "$src")
    for runtime in release debug; do
        exe=$name
        [ "$runtime" = release ] || exe="$name-$runtime"
        args=(build "--target=$triple" "--runtime=$runtime" "--build-dir=$work/$exe"
            -o "$out/bin/$exe.exe")
        [ -z "$syntax" ] || args+=("--syntax=$syntax")
        echo "==> $exe: $cirka ${args[*]} $src"
        if "$cirka" "${args[@]}" "$src"; then
            printf '%s\t%s\t%s\t%s\t%s\t%s\n' "$exe" "bin/$exe.exe" "expected/$name.stdout" \
                "$code" "$stdin" - >>"$manifest"
            programs=$((programs + 1))
        else
            failed+=("$exe")
        fi
    done
done <"$list"

# The unit tests of the runtime, built as Windows executables with the
# image's +crt-static (`--message-format=json` gives their paths). Each is
# run with `--test-threads=1` (the tests that use descriptors take a lock,
# and the console is shared).
echo "==> cargo xwin test --no-run --release -p cirka-runtime --target $triple"
cargo xwin test --no-run --release --locked -p cirka-runtime --target "$triple" \
    --message-format=json >"$work/rt-tests.json"
units=0
while IFS= read -r exe; do
    [ -n "$exe" ] || continue
    stem=$(basename "$exe" .exe)
    stem=${stem%-*}
    name="runtime-$stem"
    [ ! -e "$out/bin/$name.exe" ] || name="$name-$units"
    cp "$exe" "$out/bin/$name.exe"
    printf '%s\t%s\t%s\t%s\t%s\t%s\n' "$name" "bin/$name.exe" - 0 - --test-threads=1 >>"$manifest"
    units=$((units + 1))
done < <(grep '"reason":"compiler-artifact"' "$work/rt-tests.json" | grep '"test":true' |
    sed -n 's/.*"executable":"\([^"]*\)".*/\1/p')
rm -rf "$work"

echo "==> $out: $programs programs, $units runtime test executables"
if [ "$units" = 0 ]; then
    echo "build-win-tests: no test executable of cirka-runtime in cargo's output" >&2
    failed+=("cirka-runtime tests")
fi
if [ "${#failed[@]}" -gt 0 ]; then
    echo "build-win-tests: failed: ${failed[*]}" >&2
    exit 1
fi
