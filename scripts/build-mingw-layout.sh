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
#   scripts/build-mingw-layout.sh --sysroot-only PREFIX
#   scripts/build-mingw-layout.sh --print-lists
#
# The tools, the shared libraries, the links and the builtins below are read
# from the [linux-x86_64] part of dist/llvm-tools.txt, the list that
# scripts/dist-archive.sh (FEAT-0347 R5a) reads too (its `made-link`, the
# ld64.lld link that no release has, is not made here, so that the output of
# this script does not change). --print-lists prints what was read and exits.
# --sysroot-only writes only PREFIX/lib/cirka/sysroot/ (the 13 files, with the
# libmingwex.a made as below, and the checks of it), which is the part that
# dist-archive.sh takes from here instead of copying the code; it needs only
# LLVM_MINGW, and runs that release's llvm-ar and llvm-nm.
#
# Needs (the stage sets them):
#   LLVM_MINGW  the unpacked llvm-mingw release ([llvm-mingw] of
#               dist/pins.toml, UCRT, Linux x86_64)
#   CIRKA_BIN   the Linux `cirka` (the release build)
#   RT_MSVC     the runtime for x86_64-pc-windows-msvc: cirka_rt.lib and
#               debug/cirka_rt.lib
# (--sysroot-only needs LLVM_MINGW alone.)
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
#   lib/cirka/sysroot/x86_64-w64-mingw32/lib/
#                                      exactly the 13 files of 23 §4.5's
#                                      table that llvm-mingw has in its
#                                      x86_64-w64-mingw32/lib/ (the
#                                      builtins are the 14th, above), and
#                                      nothing else: no include/, bin/,
#                                      share/ or libunwind.dll.a. Of
#                                      libmingwex.a, the 10 members of
#                                      dist/mingw-w64-removed-members.txt
#                                      (Cephes, §4.5) are removed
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
# §8.1 and §4.5. Whole directories are not copied to avoid that, except the
# standard library, which is a directory of its own in the installation
# layout (§8.2).
set -euo pipefail
cd "$(dirname "$0")/.."

die() {
    echo "build-mingw-layout: $*" >&2
    exit 1
}

# D1a's closure of the Linux tools (FEAT-0350): the five tools and the two
# shared libraries, the two links and the builtins, from the [linux-x86_64]
# part of the list that dist-archive.sh reads too. Lines of `made-link` are
# not ours; every path must have the directory that its kind has here.
tool_list=dist/llvm-tools.txt
tools=()
libs=()
links=()
builtins=
read_tool_list() {
    local part="" kind a b extra
    [ -f "$tool_list" ] || die "no $tool_list"
    while read -r kind a b extra; do
        case $kind in
            "" | "#"*) continue ;;
            \[*\]) part=${kind#[}; part=${part%]}; continue ;;
        esac
        [ "$part" = linux-x86_64 ] || continue
        [ -z "$extra" ] || die "$tool_list: too many words on the line of $kind $a"
        case $kind in
            tool) case $a in bin/?*) tools+=("${a#bin/}") ;; *) die "$tool_list: tool $a is not in bin/" ;; esac ;;
            lib) case $a in lib/?*) libs+=("${a#lib/}") ;; *) die "$tool_list: lib $a is not in lib/" ;; esac ;;
            link)
                case $a in bin/?*) ;; *) die "$tool_list: link $a is not in bin/" ;; esac
                [ -n "$b" ] || die "$tool_list: link $a has no target"
                links+=("${a#bin/}:$b")
                ;;
            made-link) ;;
            builtins) builtins=$a ;;
            *) die "$tool_list: unknown kind $kind" ;;
        esac
    done < "$tool_list"
    [ "${#tools[@]}" -gt 0 ] && [ "${#libs[@]}" -gt 0 ] && [ "${#links[@]}" -gt 0 ] && [ -n "$builtins" ] \
        || die "$tool_list has no complete [linux-x86_64] part"
}
read_tool_list

sysroot_name=x86_64-w64-mingw32
# The 13 files of the sysroot's lib/ (23 §4.5's table; the builtins are the
# 14th and live in clang's resource directory). Nothing else goes in: the
# headers, the other import libraries, libc++, libwinpthread, bin/ and
# libunwind.dll.a are not shipped. Without libunwind.dll.a, `-lunwind` finds
# the static libunwind.a (§4.5).
sysroot_files=(crt2.o crtbegin.o crtend.o libmingw32.a libmingwex.a libucrt.a
    libmoldname.a libkernel32.a libbcrypt.a libadvapi32.a libshell32.a
    libuser32.a libunwind.a)

if [ "${1:-}" = --print-lists ]; then
    echo "tools=${tools[*]}"
    echo "libs=${libs[*]}"
    echo "links=${links[*]}"
    echo "builtins=$builtins"
    # The sysroot's files, as paths below the release's top directory: the
    # one list that dist-archive.sh reads to know which files it unpacks.
    echo "sysroot=${sysroot_files[*]/#/$sysroot_name/lib/}"
    exit 0
fi
sysroot_only=0
if [ "${1:-}" = --sysroot-only ]; then
    sysroot_only=1
    shift
fi

prefix=${1:?usage: scripts/build-mingw-layout.sh [--sysroot-only] PREFIX}
: "${LLVM_MINGW:?set LLVM_MINGW}"
if [ "$sysroot_only" = 0 ]; then
    : "${CIRKA_BIN:?set CIRKA_BIN}"
    : "${RT_MSVC:?set RT_MSVC}"
fi
lm=$LLVM_MINGW
msvc=x86_64-pc-windows-msvc

# A release may have links inside its tree, and `install` follows them; but
# nothing is copied or run unless it resolves, through every link, to a place
# below LLVM_MINGW (a link that leaves the tree would copy another file).
lm_real=$(realpath -e -- "$lm") || die "no $lm"
inside_lm() {
    local r
    r=$(realpath -e -- "$1" 2>/dev/null) || die "$1 cannot be resolved"
    case $r in
        "$lm_real"/*) ;;
        *) die "$1 resolves to $r, which is outside $lm_real" ;;
    esac
}

# The members of libmingwex.a that are not shipped (Cephes, §4.5): one list
# that this script, the link-map check and the tests read.
removed_list=dist/mingw-w64-removed-members.txt

# The members of libmingwex.a that stay and reference a symbol that a removed
# member defines (hypotl, coshl, sinhl: the long double complex functions).
# A user's FFI C library that uses them, or the removed *l functions, cannot
# link with this sysroot (§4.5). The script fails unless this is the set in
# the archive: a new pin of llvm-mingw must re-examine it.
EXPECTED_REFERRERS=(
    lib64_libmingwex_a-cabsl.o
    lib64_libmingwex_a-ccosl.o
    lib64_libmingwex_a-clogl.o
    lib64_libmingwex_a-clog10l.o
    lib64_libmingwex_a-csinl.o
    lib64_libmingwex_a-csqrtl.o
    lib64_libmingwex_a-ctanl.o
)

if [ "$sysroot_only" = 1 ]; then
    for f in "$lm/bin/llvm-ar" "$lm/bin/llvm-nm" "$removed_list"; do
        [ -f "$f" ] || die "no $f"
    done
else
    for f in "${tools[@]/#/$lm/bin/}" "${libs[@]/#/$lm/lib/}" "$lm/$builtins" "$removed_list" \
        "$CIRKA_BIN" "$RT_MSVC/cirka_rt.lib" "$RT_MSVC/debug/cirka_rt.lib" lib/cirkalang/core/Prelude.cirka; do
        [ -f "$f" ] || die "no $f"
    done
fi
for f in "${sysroot_files[@]}"; do
    case $f in *.dll.a) die "$f is an import library of a DLL (§4.5 ships none)" ;; esac
    [ -f "$lm/$sysroot_name/lib/$f" ] || die "no $lm/$sysroot_name/lib/$f"
done
lm_sources=()
if [ "$sysroot_only" = 1 ]; then
    lm_sources+=("$lm/bin/llvm-ar" "$lm/bin/llvm-nm")
else
    lm_sources+=("${tools[@]/#/$lm/bin/}" "${libs[@]/#/$lm/lib/}" "$lm/$builtins")
fi
lm_sources+=("${sysroot_files[@]/#/$lm/$sysroot_name/lib/}")
for f in "${lm_sources[@]}"; do
    inside_lm "$f"
done
if [ "$sysroot_only" = 0 ]; then
    for l in "${links[@]}"; do
        [ -L "$lm/bin/${l%%:*}" ] || die "$lm/bin/${l%%:*} is not a symbolic link"
        inside_lm "$lm/bin/${l%%:*}"
        [ "$(readlink "$lm/bin/${l%%:*}")" = "${l#*:}" ] \
            || die "$lm/bin/${l%%:*} points to $(readlink "$lm/bin/${l%%:*}"), not ${l#*:}"
    done
fi

rm -rf "$prefix"
llvm="$prefix/libexec/llvm"
mkdir -p "$prefix/lib/cirka/sysroot"

if [ "$sysroot_only" = 0 ]; then
    mkdir -p "$prefix/bin" "$llvm/bin" "$llvm/lib/clang/23/lib/windows" \
        "$prefix/lib/cirka/rt/$msvc/debug"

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
fi

# The sysroot: the 13 files, nothing else (§4.5).
sys_lib="$prefix/lib/cirka/sysroot/$sysroot_name/lib"
mkdir -p "$sys_lib"
for f in "${sysroot_files[@]}"; do
    install -m 644 "$lm/$sysroot_name/lib/$f" "$sys_lib/$f"
done

# libmingwex.a without the Cephes members, and the checks that say that this
# is all that changed. llvm-mingw's own llvm-ar and llvm-nm read it.
ar=$lm/bin/llvm-ar
nm=$lm/bin/llvm-nm
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mex=$sys_lib/libmingwex.a

# "member symbol" lines of the archive's global symbols: MODE is -u (the
# undefined ones) or --defined-only. `llvm-nm -A` prefixes each line with
# "<archive>:<member>:". The `.refptr.*` entries are the locals of a
# member's own (a pointer stub in a comdat), not symbols other members use.
nm_pairs() {
    "$nm" -A -g "$2" "$1" | awk -v a="$1" '{
        s = substr($0, length(a) + 2); i = index(s, ": ")
        n = split(substr(s, i + 2), f, " ")
        if (f[n] !~ /^\.refptr\./) print substr(s, 1, i - 1), f[n]
    }' | LC_ALL=C sort -u
}

removed=$(sed -e '/^[[:space:]]*#/d' -e '/^[[:space:]]*$/d' "$removed_list" | LC_ALL=C sort)
[ "$(printf '%s\n' "$removed" | wc -l)" -eq 10 ] || die "$removed_list does not name 10 members"
cp "$mex" "$work/before.a"
"$ar" t "$work/before.a" | LC_ALL=C sort > "$work/before.names"
[ -z "$(uniq -d "$work/before.names")" ] || die "libmingwex.a has two members of one name: $(uniq -d "$work/before.names" | head -3)"
[ -z "$(printf '%s\n' "$removed" | LC_ALL=C comm -23 - "$work/before.names")" ] \
    || die "libmingwex.a lacks a member of $removed_list"
nm_pairs "$work/before.a" --defined-only > "$work/before.defs"
printf '%s\n' "$removed" > "$work/removed.names"
awk 'NR == FNR { r[$1] = 1; next } ($1 in r) { print $2 }' "$work/removed.names" "$work/before.defs" \
    | LC_ALL=C sort -u > "$work/removed.syms"
[ -s "$work/removed.syms" ] || die "the removed members define no symbol"

# shellcheck disable=SC2046
"$ar" d "$mex" $(cat "$work/removed.names")

"$ar" t "$mex" | LC_ALL=C sort > "$work/after.names"
[ "$(LC_ALL=C comm -23 "$work/before.names" "$work/after.names")" = "$removed" ] \
    || die "the members that went are not exactly those of $removed_list"
[ -z "$(LC_ALL=C comm -13 "$work/before.names" "$work/after.names")" ] \
    || die "libmingwex.a gained a member"
# Every remaining member is byte-identical.
mkdir "$work/b" "$work/a"
(cd "$work/b" && "$ar" x "$work/before.a")
(cd "$work/a" && "$ar" x "$mex")
while read -r m; do
    cmp -s "$work/b/$m" "$work/a/$m" || die "member $m of libmingwex.a changed"
done < "$work/after.names"
# The remaining members that reference what the removed ones define are the
# expected ones, and none of them defines one of those symbols.
nm_pairs "$mex" -u > "$work/after.undefs"
nm_pairs "$mex" --defined-only > "$work/after.defs"
awk 'NR == FNR { s[$1] = 1; next } ($2 in s) { print $1 }' "$work/removed.syms" "$work/after.undefs" \
    | LC_ALL=C sort -u > "$work/referrers"
want=$(printf '%s\n' "${EXPECTED_REFERRERS[@]}" | LC_ALL=C sort | tr '\n' ' ')
got=$(tr '\n' ' ' < "$work/referrers")
[ "$got" = "$want" ] || die "the members of libmingwex.a that reference a removed symbol are [$got], expected [$want] (a new pin of llvm-mingw must re-examine them: §4.5)"
redefined=$(awk 'NR == FNR { s[$1] = 1; next } ($2 in s) { print $1 " " $2 }' "$work/removed.syms" "$work/after.defs")
[ -z "$redefined" ] || die "a remaining member of libmingwex.a defines a removed symbol: $redefined"

# Nothing but the 13 files.
got=$(cd "$prefix/lib/cirka/sysroot" && find . -mindepth 1 | LC_ALL=C sort | tr '\n' ' ')
want=$({ echo "./$sysroot_name"; echo "./$sysroot_name/lib"; for f in "${sysroot_files[@]}"; do echo "./$sysroot_name/lib/$f"; done; } | LC_ALL=C sort | tr '\n' ' ')
[ "$got" = "$want" ] || die "the sysroot holds [$got], expected [$want]"
[ ! -e "$sys_lib/libunwind.dll.a" ] || die "libunwind.dll.a is in the sysroot"

if [ "$sysroot_only" = 1 ]; then
    echo "build-mingw-layout: the sysroot is in $prefix/lib/cirka/sysroot"
    exit 0
fi

install -m 644 "$RT_MSVC/cirka_rt.lib" "$prefix/lib/cirka/rt/$msvc/cirka_rt.lib"
install -m 644 "$RT_MSVC/debug/cirka_rt.lib" "$prefix/lib/cirka/rt/$msvc/debug/cirka_rt.lib"

# The standard library, where `lib_dir` looks (<bin>/../lib/cirkalang).
cp -a lib/cirkalang "$prefix/lib/cirkalang"
for d in core std vulkan linalg gui game; do
    [ -d "$prefix/lib/cirkalang/$d" ] || die "lib/cirkalang has no $d (a root of lib_roots in crates/cirka/src/lib.rs)"
done

# The tools are exactly D1a's closure: nothing more, nothing less.
got=$(ls -1 "$llvm/bin" | LC_ALL=C sort | tr '\n' ' ')
want=$(printf '%s\n' "${tools[@]}" "${links[@]%%:*}" | LC_ALL=C sort | tr '\n' ' ')
[ "$got" = "$want" ] || die "libexec/llvm/bin holds [$got], expected [$want]"
got=$(ls -1 "$llvm/lib" | LC_ALL=C sort | tr '\n' ' ')
want=$(printf '%s\n' "${libs[@]}" clang | LC_ALL=C sort | tr '\n' ' ')
[ "$got" = "$want" ] || die "libexec/llvm/lib holds [$got], expected [$want]"

echo "build-mingw-layout: $prefix"
(cd "$prefix" && find . -maxdepth 4 -not -path './lib/cirka/sysroot/*/*' -not -path './lib/cirkalang/*/*' | LC_ALL=C sort)
du -sh "$prefix"
