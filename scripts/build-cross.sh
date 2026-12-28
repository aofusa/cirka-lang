#!/usr/bin/env bash
# Builds the toolchain (cirka, achc) for Windows or macOS in Docker and copies
# it out (FEAT-0053, FEAT-0054, ADR-252, docs/design/15-gpu-and-remote.md
# §3.2). Run on the host (Docker is needed; not inside the dev container).
#
#   scripts/build-cross.sh <windows|macos> [--out DIR] [--runtime] [--tests]
#
#   windows   docker/Dockerfile.windows (cargo-xwin):
#             cirka.exe achc.exe
#   macos     docker/Dockerfile.macos (cargo-zigbuild, universal2):
#             cirka achc
#   --out     where the files go (default docs/artifacts/cross/<os>/, not
#             in git)
#   --runtime also build the runtime library: for windows
#             rt/x86_64-pc-windows-msvc/cirka_rt.lib and .../debug/cirka_rt.lib
#             (release and debug, the layout CIRKA_RUNTIME_DIR takes,
#             07-backend.md §4.2); for macos rt/<triple>/libcirka_rt.a and
#             rt/<triple>/debug/libcirka_rt.a for aarch64-apple-darwin and
#             x86_64-apple-darwin (set CIRKA_RUNTIME_DIR=rt/<triple> on the
#             Mac; scripts/mac-run-tests.sh, ADR-286; FEAT-0053/0054); for
#             macos also sdl3/ (SDL3.framework and libSDL3.dylib: SDL3's
#             official dmg, checked and unpacked in Docker, with no symbolic
#             link; scripts/mac-gui-smoke.sh builds the SDL3 samples with it
#             on the Mac, FEAT-0335, 21-gui-input-audio.md §8.2) and
#             moltenvk/ (libMoltenVK.dylib and its LICENSE: MoltenVK's
#             official release tar, checked and unpacked in Docker; the
#             samples link it directly, so that a Mac with no Vulkan SDK
#             runs them)
#   --tests   windows only, implies --runtime: also the Windows test binaries
#             tests-win/ (bin/*.exe, expected/, stdin/, manifest.tsv), linked
#             in Docker with the Linux cirka, clang and lld-link of the dev
#             image's LLVM (ARG LLVM_VERSION of ./Dockerfile, passed as
#             LLVM_VERSION; ADR-284), and the SDL3 samples tests-win/gui/
#             (the .exe files with SDL3.dll beside them) and the solitaire,
#             tests-win/gui/solitaire_sdl.exe (FEAT-0338). scripts/win-run-tests.ps1
#             runs the first on the Windows host (15-gpu-and-remote.md §3.3)
#
# `docker build --target artifact`, then `docker create`, `docker cp` and
# `docker rm`: `--output type=local` fails on snap Docker (`lchownat:
# operation not permitted`). The image this run tags is removed at the end;
# nothing else is pruned or removed (the build cache and the other images
# are the user's).
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

usage() {
    echo "usage: scripts/build-cross.sh <windows|macos> [--out DIR] [--runtime] [--tests]" >&2
}

os=""
out=""
runtime=0
tests=0
while [ "$#" -gt 0 ]; do
    case "$1" in
        windows | macos)
            [ -z "$os" ] || { usage; exit 2; }
            os="$1"
            ;;
        --out)
            [ "$#" -ge 2 ] || { usage; exit 2; }
            out="$2"
            shift
            ;;
        --out=*) out="${1#--out=}" ;;
        --runtime) runtime=1 ;;
        --tests)
            tests=1
            runtime=1
            ;;
        -h | --help)
            usage
            exit 0
            ;;
        *)
            echo "build-cross: unknown argument: $1" >&2
            usage
            exit 2
            ;;
    esac
    shift
done
[ -n "$os" ] || { usage; exit 2; }
if [ "$tests" = 1 ] && [ "$os" != windows ]; then
    echo "build-cross: --tests is for windows only" >&2
    usage
    exit 2
fi
[ -n "$out" ] || out="$root/docs/artifacts/cross/$os"

case "$os" in
    windows) files=(cirka.exe achc.exe) ;;
    macos) files=(cirka achc) ;;
esac

# The Rust version is written once, in rust-toolchain.toml; the Dockerfiles
# install it, pin it and check it (ARG RUST_CHANNEL).
channel="$(sed -n 's/^channel *= *"\(.*\)"/\1/p' rust-toolchain.toml)"
[ -n "$channel" ] || { echo "build-cross: no channel in rust-toolchain.toml" >&2; exit 1; }

# The LLVM of the Windows test binaries is the dev image's: its version is
# CIRKA_LLVM_VERSION when set, else `ARG LLVM_VERSION=` of ./Dockerfile.
extra=()
if [ "$os" = windows ]; then
    # CIRKA_LLVM_VERSION (as compose.yaml and the CI scripts read it) when
    # set and not empty; else the default of the Dockerfile.
    llvm="${CIRKA_LLVM_VERSION:-}"
    if [ -z "$llvm" ]; then
        llvm="$(sed -n 's/^ARG LLVM_VERSION=\([0-9][0-9]*\)$/\1/p' Dockerfile)"
        [ -n "$llvm" ] || { echo "build-cross: no ARG LLVM_VERSION in Dockerfile" >&2; exit 1; }
    fi
    case "$llvm" in
        *[!0-9]*) echo "build-cross: CIRKA_LLVM_VERSION must be a number, got '$llvm'" >&2; exit 1 ;;
    esac
    echo "build-cross: LLVM $llvm for the Windows test binaries"
    extra=(--build-arg "BUILD_TESTS=$tests" --build-arg "LLVM_VERSION=$llvm")
fi

export DOCKER_BUILDKIT=1
tag="cirka-cross-$os:$$"
cid=""
cleanup() {
    if [ -n "$cid" ]; then
        docker rm "$cid" >/dev/null 2>&1 || true
    fi
    docker rmi "$tag" >/dev/null 2>&1 || true
}
trap cleanup EXIT

echo "==> docker build docker/Dockerfile.$os (target artifact)"
docker build \
    -f "docker/Dockerfile.$os" \
    --target artifact \
    --build-arg "RUST_CHANNEL=$channel" \
    --build-arg "BUILD_RUNTIME=$runtime" \
    ${extra[@]+"${extra[@]}"} \
    -t "$tag" \
    "$root"

# The files of an older run are replaced, not mixed with the new ones. Only
# the files this script is about to write are removed (`rt/` only with
# --runtime): DIR may be a directory of the user's.
mkdir -p "$out"
for f in "${files[@]}"; do
    rm -f "${out:?}/$f"
done
if [ "$runtime" = 1 ]; then
    rm -rf "${out:?}/rt"
elif [ -e "$out/rt" ]; then
    echo "note: $out/rt is from an earlier run with --runtime and was left as it is" >&2
fi
if [ "$os" = macos ]; then
    if [ "$runtime" = 1 ]; then
        rm -rf "${out:?}/sdl3" "${out:?}/moltenvk"
    else
        for d in sdl3 moltenvk; do
            if [ -e "$out/$d" ]; then
                echo "note: $out/$d is from an earlier run with --runtime and was left as it is" >&2
            fi
        done
    fi
fi
if [ "$tests" = 1 ]; then
    rm -rf "${out:?}/tests-win"
elif [ -e "$out/tests-win" ]; then
    echo "note: $out/tests-win is from an earlier run with --tests and was left as it is" >&2
fi
cid="$(docker create "$tag")"
for f in "${files[@]}"; do
    docker cp "$cid:/$f" "$out/$f"
done
if [ "$runtime" = 1 ]; then
    docker cp "$cid:/rt" "$out/rt"
    if [ "$os" = macos ]; then
        docker cp "$cid:/sdl3" "$out/sdl3"
        docker cp "$cid:/moltenvk" "$out/moltenvk"
    fi
fi
if [ "$tests" = 1 ]; then
    docker cp "$cid:/tests-win" "$out/tests-win"
fi

echo "==> $out"
ls -l "$out"
