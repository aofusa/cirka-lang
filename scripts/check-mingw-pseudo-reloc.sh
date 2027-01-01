#!/usr/bin/env bash
# The regression test of BUG-0352 for the mingw form of the Windows link,
# run by the stage `link` of docker/Dockerfile.windows-mingw after
# scripts/build-win-tests-mingw.sh, on Linux, from the installation tree
# that scripts/build-mingw-layout.sh made (nothing here runs a Windows
# program). docs/design/23-distribution.md §4.5, ADR-429.
#
#   scripts/check-mingw-pseudo-reloc.sh
#
# Needs: CIRKA_PREFIX, the installation tree (bin/cirka, libexec/llvm/).
#
# tests/cirkalang/windows-link/lgamma_call.c calls `lgamma` without
# __declspec(dllimport), and the UCRT exports it only as data, so the link
# needs a pseudo relocation. The program pseudo_reloc.cirka calls it through
# FFI. Two builds of it, both in the mingw form:
#
#   1. with no extra argument: `cirka build` must exit non-zero, and its
#      standard error must have lld's "requires pseudo relocations" and the
#      help line of the driver;
#   2. with `-Wl,--enable-runtime-pseudo-reloc` among the link arguments
#      (which comes after the driver's `-Wl,--disable-runtime-pseudo-reloc`
#      and wins): `cirka build` must succeed, and its standard error must
#      have lld's warning "is too narrow" as a warning of the driver ("the
#      Windows link (mingw form, run 3 of 3, linking) said: ...").
#
# Any other outcome fails the script (and the stage).
set -euo pipefail
cd "$(dirname "$0")/.."

: "${CIRKA_PREFIX:?set CIRKA_PREFIX}"
triple=x86_64-pc-windows-msvc
cirka=$CIRKA_PREFIX/bin/cirka
clang=$CIRKA_PREFIX/libexec/llvm/bin/clang
dir=tests/cirkalang/windows-link
unset CIRKA_CLANG CIRKA_RUNTIME_DIR CIRKA_WINDOWS_SDK_DIR
unset CIRKA_LIB_DIR

for t in "$cirka" "$clang"; do
    [ -x "$t" ] || {
        echo "check-mingw-pseudo-reloc: no $t" >&2
        exit 1
    }
done

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fail() {
    echo "check-mingw-pseudo-reloc: $*" >&2
    exit 1
}

"$clang" --no-default-config --target=x86_64-w64-mingw32 -O1 -c "$dir/lgamma_call.c" -o "$work/lgamma_call.o"

# 1. The link is refused.
echo "==> refused: $cirka build $dir/pseudo_reloc.cirka -Wl,$work/lgamma_call.o"
code=0
"$cirka" build "--target=$triple" "--build-dir=$work/refused" -o "$work/refused.exe" \
    "-Wl,$work/lgamma_call.o" "$dir/pseudo_reloc.cirka" 2>"$work/refused.err" || code=$?
cat "$work/refused.err" >&2
[ "$code" != 0 ] || fail "the link with a pseudo relocation succeeded (exit 0); lld must refuse it"
grep -qF "requires pseudo relocations" "$work/refused.err" \
    || fail "the error has no \"requires pseudo relocations\" (exit $code)"
grep -qF 'declare it with `__declspec(dllimport)`' "$work/refused.err" \
    || fail "the error has no help line about __declspec(dllimport)"
grep -qF -e '-Wl,--enable-runtime-pseudo-reloc' "$work/refused.err" \
    || fail "the help line does not name -Wl,--enable-runtime-pseudo-reloc"

# 2. The user allows it: the link works, and lld's warning is the driver's.
echo "==> allowed: $cirka build $dir/pseudo_reloc.cirka -Wl,$work/lgamma_call.o -Wl,--enable-runtime-pseudo-reloc"
"$cirka" build "--target=$triple" "--build-dir=$work/allowed" -o "$work/allowed.exe" \
    "-Wl,$work/lgamma_call.o" -Wl,--enable-runtime-pseudo-reloc "$dir/pseudo_reloc.cirka" \
    2>"$work/allowed.err" || {
    cat "$work/allowed.err" >&2
    fail "the link with -Wl,--enable-runtime-pseudo-reloc failed"
}
cat "$work/allowed.err" >&2
[ -s "$work/allowed.exe" ] || fail "no executable after the allowed link"
grep -qF "is too narrow" "$work/allowed.err" \
    || fail "the allowed link has no \"is too narrow\" warning of lld"
grep -qF "warning: the Windows link (mingw form, run 3 of 3, linking) said: " "$work/allowed.err" \
    || fail "lld's warning is not reported as a warning of the driver"
echo "check-mingw-pseudo-reloc: ok"
