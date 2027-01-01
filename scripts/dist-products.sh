#!/usr/bin/env bash
# The products of a Release (FEAT-0347, R4; docs/design/23-distribution.md
# section 9.1): one build of `cirka` and of the runtimes per OS, collected into
# products/<os>/ in the layout of section 8.2, with a SHA256SUMS. This
# directory is the hand-off to scripts/dist-archive.sh (R5) and later to
# FEAT-0348's `image-build`.
#
#   scripts/dist-products.sh --os linux|windows|macos|all [--from DIR] [--out DIR]
#                            [--allow-commit-mismatch]
#
# Without --from it builds, through scripts/build-cross.sh (Docker is needed; run
# it on the host, not in the dev container), into docs/artifacts/cross/<system>/:
#   linux    build-cross.sh linux: docker/Dockerfile.linux on ubuntu:22.04:
#            bin/cirka and the runtime x86_64-unknown-linux-gnu in four flavours
#   windows  build-cross.sh windows-mingw --runtime: cirka.exe built for gnullvm
#            with llvm-mingw (no Microsoft file), and the runtime for
#            x86_64-pc-windows-msvc, release and debug (only build-cross.sh
#            knows the images; this script runs no Docker command itself);
#            then build-cross.sh windows-z3 into windows-z3/: z3 for Windows
#            (R6c), whose z3-build.txt says built, failed or skipped
#   macos    build-cross.sh macos --runtime --sdk open: the universal cirka, and
#            the runtime for aarch64-apple-darwin and x86_64-apple-darwin,
#            release and debug (the Open SDK of dist/pins.toml)
# With --from DIR it builds nothing: DIR holds the outputs of build-cross.sh,
# one directory per system (linux/, windows-mingw/ and windows-z3/, macos/),
# and the files are only arranged. The windows runtime is then
# DIR/windows-mingw/rt/x86_64-pc-windows-msvc/{cirka_rt.lib,debug/cirka_rt.lib}
# (the windows-mingw job of CI outputs it: `build-cross.sh windows-mingw
# --runtime`).
#
# z3 for Windows (FEAT-0347 R6c; 23-distribution.md sections 3 and 7): the
# windows product needs DIR/windows-z3/, the output of `build-cross.sh
# windows-z3` (CI's `ci-cross: windows-z3`), for --os windows and all; a run
# without it is refused with how to make it, so that "no z3" is always a
# status that was decided (`--z3-windows skip`), never a missing directory.
# The first line of windows-z3/z3-build.txt decides:
#   built    windows-z3/z3.exe becomes libexec/z3.exe (755), and
#            windows-z3/LICENSE.txt and windows-z3/z3-patches.txt (the note on
#            the replacements the stage made in z3's source) become
#            share/licenses/z3/LICENSE.txt and share/licenses/z3/PATCHES.txt
#            (644)
#   failed, skipped
#            nothing; the log says `windows: z3 for Windows was not built
#            (<status>): the Windows archive has no z3`
#   anything else (a missing or empty file too) is refused.
#
# The commit of --from: each system's commit.txt (written by build-cross.sh: the
# short commit it built; windows has two, windows-mingw/ and windows-z3/) is printed next to `git rev-parse HEAD` of this
# checkout, and the run is refused when one is empty, missing or not the HEAD
# (its HEAD starts with it), unless --allow-commit-mismatch is given (the trials
# of earlier runs' products in ci.yml; release.yml never passes it). Without
# --from the builds come from this checkout's HEAD already.
#
# In both modes it refuses to run when a tracked file under lib/cirkalang/ or
# crates/cirka-runtime/include/ differs from HEAD (`git diff --quiet HEAD`), since
# those files are copied from the tree.
#
# --from and --out must not be empty, and must not be the same directory or one
# inside the other (resolved paths; the build outputs are never --out's to
# replace), which is exit 2; so is the root directory `/` as either. Every requested system's inputs are checked before
# any OUT/<os> is replaced.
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
#            libexec/z3.exe, share/licenses/z3/{LICENSE.txt,PATCHES.txt} when
#            z3 for Windows was built (above)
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
#   share/licenses/rust/COPYRIGHT-library.html, share/licenses/rust/licenses/*
#                              the Rust texts (FEAT-0347 R7a, 23 section 8.4):
#                              the standard library is linked into cirka and
#                              the runtimes, so each product carries the
#                              copyright file and the licence texts of the
#                              pinned toolchain, $(rustc --print sysroot)/
#                              share/doc/rust/ (rustc is run in this checkout,
#                              so rustup picks the channel of
#                              rust-toolchain.toml, the one the images install;
#                              `rustc --version` must say it). A toolchain
#                              without them stops the run before any build:
#                              nothing is fetched and nothing is taken from the
#                              repository instead. Every package of Cargo.lock
#                              is a path package, so these are all the Rust
#                              texts: a package whose `source` is not null in
#                              `cargo metadata --locked --offline` (a crate from
#                              a registry or git, which would need its own
#                              texts) stops the run too, named.
# so that the archives (dist-archive.sh, R5) and the image (FEAT-0348) take
# everything from this directory and nothing from the tree again. OUT/<os>/
# SHA256SUMS lists every file but itself as `sha256sum` lines, the paths
# relative to OUT/<os>/ and sorted bytewise (LC_ALL=C); only the top-level
# ./SHA256SUMS is left out of it. Only OUT/<os>/ of the requested systems is
# replaced.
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
    echo "usage: scripts/dist-products.sh --os linux|windows|macos|all [--from DIR] [--out DIR] [--allow-commit-mismatch]" >&2
}

os=""
from=""
out=""
from_given=0
out_given=0
allow_mismatch=0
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
            from_given=1
            shift
            ;;
        --from=*)
            from="${1#--from=}"
            from_given=1
            ;;
        --out)
            [ "$#" -ge 2 ] || { usage; exit 2; }
            out="$2"
            out_given=1
            shift
            ;;
        --out=*)
            out="${1#--out=}"
            out_given=1
            ;;
        --allow-commit-mismatch) allow_mismatch=1 ;;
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
if [ "$from_given" = 1 ] && [ -z "$from" ]; then
    echo "dist-products: --from needs a directory, and is empty" >&2
    usage
    exit 2
fi
if [ "$out_given" = 1 ] && [ -z "$out" ]; then
    echo "dist-products: --out needs a directory, and is empty" >&2
    usage
    exit 2
fi
# The file system root is never a directory to read from or to write into.
not_root() {
    if [ "$(realpath -m -- "$2")" = / ]; then
        echo "dist-products: $1 $2 is the root directory of the file system" >&2
        exit 2
    fi
}
if [ -n "$from" ]; then
    from="$(absolute "$from")"
    not_root --from "$from"
    if [ ! -d "$from" ]; then
        echo "dist-products: --from $from is not a directory" >&2
        exit 2
    fi
fi
if [ -n "$out" ]; then out="$(absolute "$out")"; else out="$root/docs/artifacts/products"; fi
not_root --out "$out"

# The outputs of build-cross.sh: FROM/<system>/.
cross="${from:-$root/docs/artifacts/cross}"

# --out is where OUT/<os> is removed and written: never the build outputs, nor a
# directory that holds them, nor one inside them (resolved paths, so that a
# symlink or `..` does not hide it).
resolved_out="$(realpath -m -- "$out")"
resolved_cross="$(realpath -m -- "$cross")"
# `$1` is `$2` or below it (the root holds everything: "$2"/ would be //).
inside() {
    [ "$2" = / ] && return 0
    case "$1/" in "$2"/*) return 0 ;; *) return 1 ;; esac
}
if inside "$resolved_out" "$resolved_cross" || inside "$resolved_cross" "$resolved_out"; then
    echo "dist-products: --out $out and the build outputs $cross are the same directory or one is inside the other" >&2
    exit 2
fi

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
            # z3 for Windows, only when it was built (z3_windows_ok has read
            # the status before anything calls this).
            if [ "$(z3_windows_status)" = built ]; then
                echo "755 windows-z3/z3.exe libexec/z3.exe"
                echo "644 windows-z3/LICENSE.txt share/licenses/z3/LICENSE.txt"
                echo "644 windows-z3/z3-patches.txt share/licenses/z3/PATCHES.txt"
            fi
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
        find . -type f ! -path ./SHA256SUMS | sed 's|^\./||' | LC_ALL=C sort \
            | while IFS= read -r f; do sha256sum -- "$f"; done > SHA256SUMS
    )
}

# Every file of a system must be there before anything is written: prints the
# missing ones and returns 1.
inputs_ok() {
    local name="$1" list mode src dest ok=0
    list="$(files_of "$name")"
    while read -r mode src dest; do
        if [ ! -f "$cross/$src" ]; then
            echo "dist-products: $name: missing $cross/$src" >&2
            ok=1
        fi
    done <<EOF
$list
EOF
    return "$ok"
}

arrange() {
    local name="$1" list mode src dest
    list="$(files_of "$name")"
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
    # The Rust texts of the pinned toolchain (23 section 8.4).
    mkdir -p "$out/$name/share/licenses/rust/licenses"
    cp "$rust_doc/COPYRIGHT-library.html" "$out/$name/share/licenses/rust/COPYRIGHT-library.html"
    chmod 644 "$out/$name/share/licenses/rust/COPYRIGHT-library.html"
    while IFS= read -r src; do
        cp "$rust_doc/licenses/$src" "$out/$name/share/licenses/rust/licenses/$src"
        chmod 644 "$out/$name/share/licenses/rust/licenses/$src"
    done <<EOF
$rust_texts
EOF
    write_sums "$out/$name"
    echo "==> $out/$name"
    cat "$out/$name/SHA256SUMS"
}

# The build output directories of a system (build-cross.sh's --out).
cross_dirs() {
    case "$1" in
        linux) echo linux ;;
        windows) echo windows-mingw windows-z3 ;;
        macos) echo macos ;;
    esac
}

# The first line of windows-z3/z3-build.txt, exactly (empty when there is no
# such file).
z3_windows_status() {
    if [ -f "$cross/windows-z3/z3-build.txt" ]; then
        sed -n 1p -- "$cross/windows-z3/z3-build.txt"
    fi
}

# z3 for Windows (R6c): windows-z3/ must be there, and the first line of its
# z3-build.txt must be built, failed or skipped. Prints what the product gets,
# or returns 1 with a message.
z3_windows_ok() {
    local status
    if [ ! -d "$cross/windows-z3" ]; then
        echo "dist-products: windows: $cross/windows-z3 is missing: make it with scripts/build-cross.sh windows-z3 --out $cross/windows-z3 (--z3-windows skip when the Windows archive is to have no z3), or in CI with ci-cross: windows-z3" >&2
        return 1
    fi
    status="$(z3_windows_status)"
    case "$status" in
        built)
            echo "==> dist-products: windows: z3 for Windows was built: libexec/z3.exe, share/licenses/z3/LICENSE.txt and share/licenses/z3/PATCHES.txt"
            ;;
        failed | skipped)
            echo "==> dist-products: windows: z3 for Windows was not built ($status): the Windows archive has no z3"
            ;;
        *)
            echo "dist-products: windows: the first line of $cross/windows-z3/z3-build.txt is not built, failed or skipped (build-cross.sh windows-z3 writes it)" >&2
            return 1
            ;;
    esac
}

# With --from: the commit each build says it is of, next to this checkout's
# HEAD. An empty or missing commit.txt, one that is not 7 to 40 lowercase hex
# digits (white space around them is ignored), or one that is not a prefix of
# HEAD, is refused unless --allow-commit-mismatch (printed in any case).
commits_ok() {
    local head name dir text bad=0
    head="$(git rev-parse HEAD 2>/dev/null || true)"
    echo "==> dist-products: HEAD of this checkout: ${head:-unknown}"
    for name in $systems; do
        for dir in $(cross_dirs "$name"); do
            if [ -f "$cross/$dir/commit.txt" ]; then
                # Only the white space around the text goes (the line end): a space
                # inside it stays, and makes it no hash.
                text="$(cat -- "$cross/$dir/commit.txt")"
                text="${text#"${text%%[![:space:]]*}"}"
                text="${text%"${text##*[![:space:]]}"}"
            else
                text=""
            fi
            # The text is printed only when it is a hash: a refused file is named,
            # not quoted.
            if [[ "$text" =~ ^[0-9a-f]{7,40}$ ]]; then
                echo "==> dist-products: $dir/commit.txt: $text"
            elif [ -z "$text" ]; then
                echo "==> dist-products: $dir/commit.txt: (missing or empty)"
            else
                echo "==> dist-products: $dir/commit.txt: (not a commit hash)"
            fi
            if [ -z "$text" ]; then
                echo "dist-products: $name: $cross/$dir/commit.txt is missing or empty, so the commit of the build is unknown" >&2
                bad=1
            elif ! [[ "$text" =~ ^[0-9a-f]{7,40}$ ]]; then
                echo "dist-products: $name: $dir/commit.txt is not a commit hash (7 to 40 lowercase hex digits), so the commit of the build is unknown" >&2
                bad=1
            elif [ -z "$head" ]; then
                echo "dist-products: $name: this checkout has no HEAD to compare $dir/commit.txt with" >&2
                bad=1
            else
                case "$head" in
                    "$text"*) ;;
                    *)
                        echo "dist-products: $name: $dir/commit.txt is $text, but this checkout is at $head" >&2
                        bad=1
                        ;;
                esac
            fi
        done
    done
    if [ "$bad" = 1 ] && [ "$allow_mismatch" = 1 ]; then
        echo "dist-products: --allow-commit-mismatch: going on" >&2
        return 0
    fi
    return "$bad"
}

# Before any build: a checkout whose library cannot be shipped stops here.
lib_list="$(library_files)"
[ -f "$header" ] || { echo "dist-products: $header is missing" >&2; exit 1; }
# The library and the header are copied from the tree: their tracked files must
# be those of HEAD (the builds are of HEAD).
if ! git diff --quiet HEAD -- lib/cirkalang crates/cirka-runtime/include; then
    echo "dist-products: tracked files under lib/cirkalang/ or crates/cirka-runtime/include/ differ from HEAD; commit or restore them" >&2
    git diff --stat HEAD -- lib/cirkalang crates/cirka-runtime/include >&2 || true
    exit 1
fi

# The Rust texts and the guard against registry crates (23 section 8.4), before
# any build.
# The channel is read as TOML, as the CI job that installs the toolchain reads it.
channel="$(python3 -I -B - <<'PY'
import tomllib

with open("rust-toolchain.toml", "rb") as f:
    print(tomllib.load(f)["toolchain"]["channel"])
PY
)" || { echo "dist-products: no channel in rust-toolchain.toml" >&2; exit 1; }
[ -n "$channel" ] || { echo "dist-products: no channel in rust-toolchain.toml" >&2; exit 1; }
rust_version="$(rustc --version)" \
    || { echo "dist-products: rustc --version failed: the Rust texts come from the pinned toolchain (23 section 8.4)" >&2; exit 1; }
case "$rust_version" in
    "rustc $channel "*) ;;
    *)
        echo "dist-products: rustc is not the channel $channel of rust-toolchain.toml ($rust_version): the Rust texts must be the pinned toolchain's (23 section 8.4)" >&2
        exit 1
        ;;
esac
rust_sysroot="$(rustc --print sysroot)" \
    || { echo "dist-products: rustc --print sysroot failed" >&2; exit 1; }
rust_doc="$rust_sysroot/share/doc/rust"
rust_texts="$(find "$rust_doc/licenses" -maxdepth 1 -type f -size +0c -printf '%f\n' 2>/dev/null | LC_ALL=C sort || true)"
if [ ! -f "$rust_doc/COPYRIGHT-library.html" ] || [ -L "$rust_doc/COPYRIGHT-library.html" ] \
    || [ ! -s "$rust_doc/COPYRIGHT-library.html" ] || [ -z "$rust_texts" ]; then
    echo "dist-products: the toolchain $channel has no share/doc/rust/COPYRIGHT-library.html or no licence text in share/doc/rust/licenses/ (23 section 8.4); nothing is fetched instead" >&2
    exit 1
fi
# Every entry of the directory is a non-empty regular file (a link, a directory
# and an empty file are named, not dropped).
odd="$(find "$rust_doc/licenses" -mindepth 1 -maxdepth 1 ! \( -type f -size +0c \) -printf '%f\n' 2>/dev/null | LC_ALL=C sort | LC_ALL=C tr -c 'A-Za-z0-9._+\n-' '?' | tr '\n' ' ' || true)"
if [ -n "$odd" ]; then
    echo "dist-products: share/doc/rust/licenses/ of the toolchain has entries that are not non-empty regular files: $odd(23 section 8.4)" >&2
    exit 1
fi
while IFS= read -r f; do
    case "$f" in
        *[!A-Za-z0-9._+-]* | .*)
            echo "dist-products: share/doc/rust/licenses/ of the toolchain has a file name that is not plain" >&2
            exit 1
            ;;
    esac
done <<EOF
$rust_texts
EOF
registry_py='
import json, sys
try:
    packages = json.load(sys.stdin)["packages"]
except (ValueError, KeyError, TypeError):
    sys.exit(1)
for p in packages:
    if p.get("source") is not None:
        print("%s %s (%s)" % (p.get("name"), p.get("version"), p.get("source")))
'
meta="$(cargo metadata --locked --offline --format-version 1 --manifest-path "$root/Cargo.toml")" \
    || { echo "dist-products: cargo metadata --locked --offline failed" >&2; exit 1; }
crates="$(printf '%s' "$meta" | python3 -I -B -c "$registry_py")" \
    || { echo "dist-products: the output of cargo metadata cannot be read" >&2; exit 1; }
if [ -n "$crates" ]; then
    echo "dist-products: packages that are not path packages: $(printf '%s' "$crates" | tr '\n' ';' | sed 's/;$//; s/;/; /g'). Their licence texts are not collected: a crate from a registry or git needs its own texts in share/licenses/ first (23 section 8.4)" >&2
    exit 1
fi
echo "==> dist-products: the Rust texts of $rust_version: COPYRIGHT-library.html and $(printf '%s\n' "$rust_texts" | wc -l) licence texts; no registry crate"

if [ -n "$from" ]; then
    # windows-z3/ first: its absence is named with how to make it, not as a
    # missing commit.txt.
    case " $systems " in
        *" windows "*) [ -d "$cross/windows-z3" ] || { z3_windows_ok; exit 1; } ;;
    esac
    commits_ok || exit 1
else
    for name in $systems; do
        case "$name" in
            linux) build linux --out "$cross/linux" ;;
            windows)
                build windows-mingw --runtime --out "$cross/windows-mingw"
                build windows-z3 --out "$cross/windows-z3"
                ;;
            macos) build macos --runtime --sdk open --out "$cross/macos" ;;
        esac
    done
fi

# Every requested system is checked before any OUT/<os> is replaced (for
# windows, z3 for Windows first: the files it adds depend on its status).
bad=0
for name in $systems; do
    if [ "$name" = windows ]; then
        z3_windows_ok || { bad=1; continue; }
    fi
    inputs_ok "$name" || bad=1
done
[ "$bad" = 0 ] || exit 1

for name in $systems; do
    arrange "$name"
done
