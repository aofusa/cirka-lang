#!/usr/bin/env bash
# Links the Windows test programs in the mingw form with the real driver
# (FEAT-0351, D2, unit 2; docs/design/23-distribution.md §4.2, §4.3): run by
# the stage `link` of docker/Dockerfile.windows-mingw (scripts/build-cross.sh
# windows-mingw), on Linux, from an installation tree made by
# scripts/build-mingw-layout.sh. Nothing here runs a Windows program;
# scripts/win-run-tests.ps1 runs them on the Windows host, with the same
# arguments as for the msvc form's tests-win/.
#
#   scripts/build-win-tests-mingw.sh OUT
#
# Needs (the stage sets it):
#   CIRKA_PREFIX  the installation tree: bin/cirka, libexec/llvm/, lib/cirka/
#                 (sysroot, rt) and lib/cirkalang/
#
# The script unsets CIRKA_CLANG, CIRKA_RUNTIME_DIR and CIRKA_WINDOWS_SDK_DIR
# (and CIRKA_LIB_DIR), so that every part the link takes is the tree's: a
# fallback to a clang on PATH, to a runtime built in a checkout or to an SDK
# fails the link instead of passing. It writes the versions of the tree's
# clang and ld.lld before it links.
#
# Writes OUT (removed first), in the layout of build-win-tests.sh:
#   bin/<name>.exe          each program of tests/cirkalang/windows-smoke.txt
#                           with the release runtime, and <name>-debug.exe
#                           with the debug runtime: `cirka build
#                           --target=x86_64-pc-windows-msvc --runtime=<kind>`
#                           through the tree's bin/cirka (so unit 1's driver
#                           code is what links them)
#   expected/<name>.stdout  the expected standard output (the run harness's
#                           file: <name>.windows.stdout if it exists, else
#                           <name>.stdout)
#   stdin/<name>.stdin      the standard input, for the programs with one
#   manifest.tsv            one line per executable, tab separated: name,
#                           executable, expected stdout file, expected exit
#                           code, stdin file, arguments; `-` for none. The
#                           names are those of build-win-tests.sh's, so that
#                           the two forms can be compared by name
#
# Not here (unit 5, FEAT-0351): the CUI apps, the GUI and SDL3 programs and
# the runtime's unit tests. The programs get no arguments, as in the run
# harness; the runner sets CIRKA_LEAK_CHECK=1 and CIRKA_STATS=1. A program
# that fails to link is reported, the others are still linked, and the script
# then fails.
set -euo pipefail
cd "$(dirname "$0")/.."

out=${1:?usage: scripts/build-win-tests-mingw.sh OUT}
: "${CIRKA_PREFIX:?set CIRKA_PREFIX}"
triple=x86_64-pc-windows-msvc
list=tests/cirkalang/windows-smoke.txt
cirka=$CIRKA_PREFIX/bin/cirka
llvm_bin=$CIRKA_PREFIX/libexec/llvm/bin
unset CIRKA_CLANG CIRKA_RUNTIME_DIR CIRKA_WINDOWS_SDK_DIR
unset CIRKA_LIB_DIR

[ -x "$cirka" ] || {
    echo "build-win-tests-mingw: no $cirka" >&2
    exit 1
}
[ ! -L "$cirka" ] || {
    echo "build-win-tests-mingw: $cirka is a symbolic link; the tree needs a copy" >&2
    exit 1
}
for t in clang ld.lld; do
    [ -x "$llvm_bin/$t" ] || {
        echo "build-win-tests-mingw: no $llvm_bin/$t" >&2
        exit 1
    }
done
# The tools of the tree, run before any link (a tool that does not start
# because a system library is missing is seen here).
"$llvm_bin/clang" --version
"$llvm_bin/ld.lld" --version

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
entries=0
while IFS= read -r line || [ -n "$line" ]; do
    entry=$(printf '%s' "$line" | sed 's/#.*//; s/^[[:space:]]*//; s/[[:space:]]*$//')
    [ -n "$entry" ] || continue
    entries=$((entries + 1))
    base="tests/cirkalang/run/$entry"
    src="$base.cirka"
    if [ ! -f "$src" ]; then
        echo "build-win-tests-mingw: $list names $entry, but $src does not exist" >&2
        failed+=("$entry")
        continue
    fi
    name=${entry//\//_}
    stdout=$(expect_file "$base" stdout)
    if [ ! -f "$stdout" ]; then
        echo "build-win-tests-mingw: $entry has no $stdout" >&2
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
rm -rf "$work"

echo "==> $out: $programs executables of $entries programs"
if [ "$entries" = 0 ]; then
    echo "build-win-tests-mingw: $list names no program" >&2
    failed+=("empty list")
fi
if [ "$programs" != $((entries * 2)) ]; then
    echo "build-win-tests-mingw: $programs executables for $entries programs (expected $((entries * 2)))" >&2
    failed+=("count")
fi
if [ "${#failed[@]}" -gt 0 ]; then
    echo "build-win-tests-mingw: failed: ${failed[*]}" >&2
    exit 1
fi
