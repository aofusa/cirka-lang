#!/usr/bin/env bash
# The products of a Release (FEAT-0347, R4; docs/design/23-distribution.md
# section 9.1): one build of `cirka` and of the runtimes per OS, collected into
# products/<os>/ in the layout of section 8.2, with a SHA256SUMS. This
# directory is the hand-off to scripts/dist-archive.sh (R5) and later to
# FEAT-0348's `image-build`.
#
#   scripts/dist-products.sh --os linux|windows|macos|all [--from DIR] [--out DIR]
#
# Without --from it builds, through scripts/build-cross.sh (Docker is needed; run
# it on the host, not in the dev container), into docs/artifacts/cross/<system>/:
#   linux    build-cross.sh linux: docker/Dockerfile.linux on ubuntu:22.04:
#            bin/cirka and the runtime x86_64-unknown-linux-gnu in four flavours
#   windows  build-cross.sh windows-mingw --runtime: cirka.exe built for gnullvm
#            with llvm-mingw (no Microsoft file), and the runtime for
#            x86_64-pc-windows-msvc, release and debug (only build-cross.sh
#            knows the images; this script runs no Docker command itself)
#   macos    build-cross.sh macos --runtime --sdk open: the universal cirka, and
#            the runtime for aarch64-apple-darwin and x86_64-apple-darwin,
#            release and debug (the Open SDK of dist/pins.toml)
# With --from DIR it builds nothing: DIR holds the outputs of build-cross.sh,
# one directory per system (linux/, windows-mingw/, macos/), and the files are
# only arranged. The windows runtime is then DIR/windows-mingw/rt/
# x86_64-pc-windows-msvc/{cirka_rt.lib,debug/cirka_rt.lib}.
#
# The standard library and the C header are not built: with and without --from
# they always come from the checkout this script runs in, so the caller builds
# and arranges from the same commit (release.yml builds its own products,
# decision D6).
#
# It writes OUT/<os>/ (default OUT docs/artifacts/products, not in git) with
# only what the archives ship: no achc, no test binary, no SDL3 or MoltenVK
# directory, no commit.txt and no link map:
#   linux    bin/cirka
#            lib/cirka/rt/x86_64-unknown-linux-gnu/{libcirka_rt.a,debug/,pic/,pic-debug/}
#   windows  bin/cirka.exe
#            lib/cirka/rt/x86_64-pc-windows-msvc/{cirka_rt.lib,debug/cirka_rt.lib}
#   macos    bin/cirka
#            lib/cirka/rt/<triple>/{libcirka_rt.a,debug/libcirka_rt.a}
#            for aarch64-apple-darwin and x86_64-apple-darwin
# and, for every OS, the standard library and the header of the checkout:
#   lib/cirkalang/<root>/...   the git-tracked files (`git ls-files`) of each
#                              directory that lib_roots() of
#                              crates/cirka/src/lib.rs names, the same bytes,
#                              mode 644 (23 section 8.2: not a list written
#                              here: the names are read from that function)
#   lib/cirka/include/cirka_lib.h
#                              crates/cirka-runtime/include/cirka_lib.h
# so that the archives (dist-archive.sh, R5) and the image (FEAT-0348) take
# everything from this directory and nothing from the tree again. OUT/<os>/
# SHA256SUMS lists every file but itself as `sha256sum` lines, the paths
# relative to OUT/<os>/ and sorted bytewise (LC_ALL=C). Only OUT/<os>/ of the
# requested systems is replaced.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
here="$PWD"
cd "$root"

# A path given on the command line is relative to where the script was run.
absolute() {
    case "$1" in
        /*) printf '%s\n' "$1" ;;
        *) printf '%s\n' "$here/$1" ;;
    esac
}

usage() {
    echo "usage: scripts/dist-products.sh --os linux|windows|macos|all [--from DIR] [--out DIR]" >&2
}

os=""
from=""
out=""
while [ "$#" -gt 0 ]; do
    case "$1" in
        --os)
            [ "$#" -ge 2 ] || { usage; exit 2; }
            os="$2"
            shift
            ;;
        --os=*) os="${1#--os=}" ;;
        --from)
            [ "$#" -ge 2 ] || { usage; exit 2; }
            from="$2"
            shift
            ;;
        --from=*) from="${1#--from=}" ;;
        --out)
            [ "$#" -ge 2 ] || { usage; exit 2; }
            out="$2"
            shift
            ;;
        --out=*) out="${1#--out=}" ;;
        -h | --help)
            usage
            exit 0
            ;;
        *)
            echo "dist-products: unknown argument: $1" >&2
            usage
            exit 2
            ;;
    esac
    shift
done
case "$os" in
    linux | windows | macos) systems="$os" ;;
    all) systems="linux windows macos" ;;
    *)
        echo "dist-products: --os is linux, windows, macos or all, not '$os'" >&2
        usage
        exit 2
        ;;
esac
if [ -n "$from" ]; then
    from="$(absolute "$from")"
    if [ ! -d "$from" ]; then
        echo "dist-products: --from $from is not a directory" >&2
        exit 2
    fi
fi
if [ -n "$out" ]; then out="$(absolute "$out")"; else out="$root/docs/artifacts/products"; fi

# The outputs of build-cross.sh: FROM/<system>/.
cross="${from:-$root/docs/artifacts/cross}"

rt_msvc=x86_64-pc-windows-msvc
rt_linux=x86_64-unknown-linux-gnu

driver_lib=crates/cirka/src/lib.rs
header=crates/cirka-runtime/include/cirka_lib.h

# The standard library of the checkout, as one path per line relative to the
# checkout: the git-tracked files of each directory that lib_roots() of the
# driver names (the names are the `lib_dir().join("NAME")` of its body, not a
# list written here). It stops with a message when the function names no
# directory, a name is not a plain directory name, or a directory has no
# tracked file or one of them is not in the tree. It is run before anything is
# built.
library_files() {
    local names name files f all=""
    [ -f "$driver_lib" ] || { echo "dist-products: $driver_lib is missing" >&2; exit 1; }
    names="$(sed -n '/^pub fn lib_roots()/,/^}/p' "$driver_lib" \
        | grep -v '^[[:space:]]*//' \
        | sed -n 's/.*lib_dir()\.join("\([^"]*\)").*/\1/p' || true)"
    if [ -z "$names" ]; then
        echo "dist-products: lib_roots() in $driver_lib names no directory (lib_dir().join(\"NAME\"))" >&2
        exit 1
    fi
    while IFS= read -r name; do
        case "$name" in
            "" | . | .. | *[!A-Za-z0-9._-]*)
                echo "dist-products: lib_roots() names '$name', which is not a plain directory name" >&2
                exit 1
                ;;
        esac
        files="$(git ls-files -z -- "lib/cirkalang/$name/" | tr '\0' '\n')" \
            || { echo "dist-products: git ls-files failed in $root" >&2; exit 1; }
        if [ -z "$files" ]; then
            echo "dist-products: lib_roots() names $name, but lib/cirkalang/$name/ has no tracked file" >&2
            exit 1
        fi
        while IFS= read -r f; do
            if [ ! -f "$f" ]; then
                echo "dist-products: the tracked file $f is missing from the checkout" >&2
                exit 1
            fi
        done <<< "$files"
        all="$all$files"$'\n'
    done <<EOF
$names
EOF
    printf '%s' "$all"
}

# Builds one system with build-cross.sh (not with --from): this script runs no
# Docker command of its own.
build() {
    echo "==> dist-products: build-cross.sh $*"
    scripts/build-cross.sh "$@"
}

# The files of a system, as `<mode> <path in the build output> <path in
# products/<os>/>` lines.
files_of() {
    case "$1" in
        linux)
            echo "755 linux/bin/cirka bin/cirka"
            for f in "" debug/ pic/ pic-debug/; do
                echo "644 linux/lib/cirka/rt/$rt_linux/${f}libcirka_rt.a lib/cirka/rt/$rt_linux/${f}libcirka_rt.a"
            done
            ;;
        windows)
            echo "755 windows-mingw/cirka.exe bin/cirka.exe"
            for f in "" debug/; do
                echo "644 windows-mingw/rt/$rt_msvc/${f}cirka_rt.lib lib/cirka/rt/$rt_msvc/${f}cirka_rt.lib"
            done
            ;;
        macos)
            echo "755 macos/cirka bin/cirka"
            for t in aarch64-apple-darwin x86_64-apple-darwin; do
                for f in "" debug/; do
                    echo "644 macos/rt/$t/${f}libcirka_rt.a lib/cirka/rt/$t/${f}libcirka_rt.a"
                done
            done
            ;;
    esac
}

# products/<os>/SHA256SUMS: every file but itself, paths relative and sorted
# bytewise.
write_sums() {
    local dir="$1"
    (
        cd "$dir"
        find . -type f ! -name SHA256SUMS | sed 's|^\./||' | LC_ALL=C sort \
            | while IFS= read -r f; do sha256sum -- "$f"; done > SHA256SUMS
    )
}

arrange() {
    local name="$1" list mode src dest missing=0
    list="$(files_of "$name")"
    # Every file must be there before anything is written.
    while read -r mode src dest; do
        if [ ! -f "$cross/$src" ]; then
            echo "dist-products: $name: missing $cross/$src" >&2
            missing=1
        fi
    done <<EOF
$list
EOF
    [ "$missing" = 0 ] || exit 1
    rm -rf "${out:?}/$name"
    mkdir -p "$out/$name"
    while read -r mode src dest; do
        mkdir -p "$out/$name/$(dirname "$dest")"
        cp "$cross/$src" "$out/$name/$dest"
        chmod "$mode" "$out/$name/$dest"
    done <<EOF
$list
EOF
    # The standard library and the header, from this checkout.
    while IFS= read -r src; do
        mkdir -p "$out/$name/$(dirname "$src")"
        cp "$src" "$out/$name/$src"
        chmod 644 "$out/$name/$src"
    done <<EOF
$lib_list
EOF
    mkdir -p "$out/$name/lib/cirka/include"
    cp "$header" "$out/$name/lib/cirka/include/cirka_lib.h"
    chmod 644 "$out/$name/lib/cirka/include/cirka_lib.h"
    write_sums "$out/$name"
    echo "==> $out/$name"
    cat "$out/$name/SHA256SUMS"
}

# Before any build: a checkout whose library cannot be shipped stops here.
lib_list="$(library_files)"
[ -f "$header" ] || { echo "dist-products: $header is missing" >&2; exit 1; }

for name in $systems; do
    if [ -z "$from" ]; then
        case "$name" in
            linux) build linux --out "$cross/linux" ;;
            windows) build windows-mingw --runtime --out "$cross/windows-mingw" ;;
            macos) build macos --runtime --sdk open --out "$cross/macos" ;;
        esac
    fi
    arrange "$name"
done
