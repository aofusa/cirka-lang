#!/usr/bin/env bash
# Writes the installation tree that links Windows programs in the mingw form
# (FEAT-0351, D2, unit 2; docs/design/23-distribution.md §4.2, §8.1, §8.2),
# from the pinned llvm-mingw release and the files `cirka` itself builds. It
# is what the Windows archive of FEAT-0347 will hold, as far as this form
# needs it (a seed for that script), so the job that links with it also
# tests the archive's composition. Run by the stage `layout` of
# docker/Dockerfile.windows-mingw; nothing here runs a program.
#
#   scripts/build-mingw-layout.sh PREFIX
#
# Needs (the stage sets them):
#   LLVM_MINGW  the unpacked llvm-mingw release ([llvm-mingw] of
#               dist/pins.toml, UCRT, Linux x86_64)
#   CIRKA_BIN   the Linux `cirka` (the release build)
#   RT_MSVC     the runtime for x86_64-pc-windows-msvc: cirka_rt.lib and
#               debug/cirka_rt.lib
#
# Writes PREFIX (removed first):
#   bin/cirka                          a copy of CIRKA_BIN, not a symbolic
#                                      link, so that the executable's path
#                                      resolves inside PREFIX (the driver
#                                      finds everything below from there)
#   libexec/llvm/bin/                  exactly D1a's closure of the Linux
#                                      tools (FEAT-0350): clang-23 with the
#                                      link `clang`, lld with the link
#                                      `ld.lld`, llvm-ar, llvm-nm,
#                                      llvm-objcopy
#   libexec/llvm/lib/                  libLLVM.so.23.1 and
#                                      libclang-cpp.so.23.1 (the tools'
#                                      RUNPATH is $ORIGIN/../lib), and
#   libexec/llvm/lib/clang/23/lib/windows/libclang_rt.builtins-x86_64.a
#                                      the only part of clang's resource
#                                      directory that the mingw form is
#                                      known to need (`___chkstk_ms`, which
#                                      the shim's `__chkstk` jumps to;
#                                      23 §8.1)
#   lib/cirka/sysroot/x86_64-w64-mingw32/
#                                      llvm-mingw's x86_64-w64-mingw32/
#                                      directory, whole (§4.2: the parts to
#                                      keep are for the archive's list, §4.5)
#   lib/cirka/rt/x86_64-pc-windows-msvc/cirka_rt.lib and .../debug/cirka_rt.lib
#   lib/cirkalang/                     the standard library: the driver looks
#                                      for <bin>/../lib/cirkalang
#                                      (crates/cirka/src/lib.rs `lib_dir`),
#                                      with core/Prelude.cirka in it, and
#                                      reads core, std, vulkan, linalg, gui
#                                      and game of it (`lib_roots`)
#
# Nothing else: when a link needs another file of llvm-mingw's tree, the job
# that links fails, and the file is added here by name and written in 23
# §8.1. Whole directories are not copied to avoid that, except the sysroot
# and the standard library, which are directories of their own in the
# installation layout (§8.2).
set -euo pipefail
cd "$(dirname "$0")/.."

die() {
    echo "build-mingw-layout: $*" >&2
    exit 1
}

prefix=${1:?usage: scripts/build-mingw-layout.sh PREFIX}
: "${LLVM_MINGW:?set LLVM_MINGW}"
: "${CIRKA_BIN:?set CIRKA_BIN}"
: "${RT_MSVC:?set RT_MSVC}"
lm=$LLVM_MINGW
msvc=x86_64-pc-windows-msvc
sysroot_name=x86_64-w64-mingw32

# D1a's closure of the Linux tools (FEAT-0350): the five tools and the two
# shared libraries; the two links.
tools=(clang-23 lld llvm-ar llvm-nm llvm-objcopy)
libs=(libLLVM.so.23.1 libclang-cpp.so.23.1)
links=(clang:clang-23 ld.lld:lld)
builtins=lib/clang/23/lib/windows/libclang_rt.builtins-x86_64.a

for f in "${tools[@]/#/$lm/bin/}" "${libs[@]/#/$lm/lib/}" "$lm/$builtins" "$lm/$sysroot_name/lib/crt2.o" \
    "$CIRKA_BIN" "$RT_MSVC/cirka_rt.lib" "$RT_MSVC/debug/cirka_rt.lib" lib/cirkalang/core/Prelude.cirka; do
    [ -f "$f" ] || die "no $f"
done
for l in "${links[@]}"; do
    [ -L "$lm/bin/${l%%:*}" ] || die "$lm/bin/${l%%:*} is not a symbolic link"
    [ "$(readlink "$lm/bin/${l%%:*}")" = "${l#*:}" ] \
        || die "$lm/bin/${l%%:*} points to $(readlink "$lm/bin/${l%%:*}"), not ${l#*:}"
done

rm -rf "$prefix"
llvm="$prefix/libexec/llvm"
mkdir -p "$prefix/bin" "$llvm/bin" "$llvm/lib/clang/23/lib/windows" \
    "$prefix/lib/cirka/rt/$msvc/debug" "$prefix/lib/cirka/sysroot"

# A copy, not a link: `current_exe` of a link's target would leave PREFIX.
install -m 755 "$CIRKA_BIN" "$prefix/bin/cirka"

for f in "${tools[@]}"; do
    install -m 755 "$lm/bin/$f" "$llvm/bin/$f"
done
for l in "${links[@]}"; do
    cp -P "$lm/bin/${l%%:*}" "$llvm/bin/${l%%:*}"
done
for f in "${libs[@]}"; do
    install -m 755 "$lm/lib/$f" "$llvm/lib/$f"
done
install -m 644 "$lm/$builtins" "$llvm/$builtins"

# The sysroot, whole. A link in it must stay inside it.
cp -a "$lm/$sysroot_name" "$prefix/lib/cirka/sysroot/$sysroot_name"
# But llvm-mingw's include/ is a link to the headers that all its targets
# share (../generic-w64-mingw32/include), outside the copy. The mingw form
# compiles no C (the object, the shim and the link read no header) and the
# archive ships no headers (23 §4.5), so the link goes; any other link
# must still resolve inside the tree.
if [ -L "$prefix/lib/cirka/sysroot/$sysroot_name/include" ]; then
    rm "$prefix/lib/cirka/sysroot/$sysroot_name/include"
fi
broken=$(find "$prefix/lib/cirka/sysroot/$sysroot_name" -xtype l -print -quit)
[ -z "$broken" ] || die "a symbolic link of the sysroot does not resolve inside the tree: $broken"

install -m 644 "$RT_MSVC/cirka_rt.lib" "$prefix/lib/cirka/rt/$msvc/cirka_rt.lib"
install -m 644 "$RT_MSVC/debug/cirka_rt.lib" "$prefix/lib/cirka/rt/$msvc/debug/cirka_rt.lib"

# The standard library, where `lib_dir` looks (<bin>/../lib/cirkalang).
cp -a lib/cirkalang "$prefix/lib/cirkalang"
for d in core std vulkan linalg gui game; do
    [ -d "$prefix/lib/cirkalang/$d" ] || die "lib/cirkalang has no $d (a root of lib_roots in crates/cirka/src/lib.rs)"
done

# The tools are exactly D1a's closure: nothing more, nothing less.
got=$(ls -1 "$llvm/bin" | LC_ALL=C sort | tr '\n' ' ')
want=$(printf '%s\n' "${tools[@]}" clang ld.lld | LC_ALL=C sort | tr '\n' ' ')
[ "$got" = "$want" ] || die "libexec/llvm/bin holds [$got], expected [$want]"
got=$(ls -1 "$llvm/lib" | LC_ALL=C sort | tr '\n' ' ')
want=$(printf '%s\n' "${libs[@]}" clang | LC_ALL=C sort | tr '\n' ' ')
[ "$got" = "$want" ] || die "libexec/llvm/lib holds [$got], expected [$want]"

echo "build-mingw-layout: $prefix"
(cd "$prefix" && find . -maxdepth 4 -not -path './lib/cirka/sysroot/*/*' -not -path './lib/cirkalang/*/*' | LC_ALL=C sort)
du -sh "$prefix"
