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
#   windows  build-cross.sh windows-mingw: cirka.exe built for gnullvm with
#            llvm-mingw (no Microsoft file); and the runtime for
#            x86_64-pc-windows-msvc, release and debug, which that system builds
#            (the stage `rust` of docker/Dockerfile.windows-mingw) but does not
#            copy out: this script builds that stage, which Docker has cached
#            from the first build, and copies /rt/msvc out of it
#   macos    build-cross.sh macos --runtime --sdk open: the universal cirka, and
#            the runtime for aarch64-apple-darwin and x86_64-apple-darwin,
#            release and debug (the Open SDK of dist/pins.toml)
# With --from DIR it builds nothing: DIR holds the outputs of build-cross.sh,
# one directory per system (linux/, windows-mingw/, macos/), and the files are
# only arranged. The windows runtime is then DIR/windows-mingw/rt/
# x86_64-pc-windows-msvc/{cirka_rt.lib,debug/cirka_rt.lib}.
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
# and OUT/<os>/SHA256SUMS: `sha256sum` lines of every file but itself, the paths
# relative to OUT/<os>/ and sorted bytewise (LC_ALL=C). The standard library of
# lib/cirkalang/ is not here: dist-archive.sh takes it from the tree, by
# `lib_roots()`. Only OUT/<os>/ of the requested systems is replaced.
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

# Builds one system with build-cross.sh (not with --from).
build() {
    echo "==> dist-products: build-cross.sh $*"
    scripts/build-cross.sh "$@"
}

# The runtime for x86_64-pc-windows-msvc of docker/Dockerfile.windows-mingw: its
# stage `rust` builds it (the release and the debug flavour) and
# build-cross.sh windows-mingw does not copy it out. The stage is the one the
# build before this made (the same Dockerfile, the same RUST_CHANNEL, the
# sources of the same tree), so Docker finds it in its cache.
windows_runtime() {
    local dest="$1" channel tag cid=""
    channel="$(sed -n 's/^channel *= *"\(.*\)"/\1/p' rust-toolchain.toml)"
    [ -n "$channel" ] || { echo "dist-products: no channel in rust-toolchain.toml" >&2; exit 1; }
    tag="cirka-products-rt:$$"
    echo "==> dist-products: the $rt_msvc runtime (docker/Dockerfile.windows-mingw, stage rust)"
    export DOCKER_BUILDKIT=1
    docker build -f docker/Dockerfile.windows-mingw --target rust \
        --build-arg "RUST_CHANNEL=$channel" -t "$tag" "$root"
    cid="$(docker create "$tag")"
    rm -rf "${dest:?}/rt"
    mkdir -p "$dest/rt"
    docker cp "$cid:/rt/msvc" "$dest/rt/$rt_msvc"
    docker rm "$cid" >/dev/null 2>&1 || true
    docker rmi "$tag" >/dev/null 2>&1 || true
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
    write_sums "$out/$name"
    echo "==> $out/$name"
    cat "$out/$name/SHA256SUMS"
}

for name in $systems; do
    if [ -z "$from" ]; then
        case "$name" in
            linux) build linux --out "$cross/linux" ;;
            windows)
                build windows-mingw --out "$cross/windows-mingw"
                windows_runtime "$cross/windows-mingw"
                ;;
            macos) build macos --runtime --sdk open --out "$cross/macos" ;;
        esac
    fi
    arrange "$name"
done
