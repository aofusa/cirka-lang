#!/usr/bin/env bash
# Builds the toolchain (cirka, achc) for Windows or macOS in Docker and copies
# it out (FEAT-0053, FEAT-0054, ADR-252, docs/design/15-gpu-and-remote.md
# §3.2). Run on the host (Docker is needed; not inside the dev container).
#
#   scripts/build-cross.sh <windows|macos> [--out DIR] [--runtime]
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
#             07-backend.md §4.2); for macos rt/<triple>/libcirka_rt.a
#             (FEAT-0053/0054)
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
    echo "usage: scripts/build-cross.sh <windows|macos> [--out DIR] [--runtime]" >&2
}

os=""
out=""
runtime=0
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
[ -n "$out" ] || out="$root/docs/artifacts/cross/$os"

case "$os" in
    windows) files=(cirka.exe achc.exe) ;;
    macos) files=(cirka achc) ;;
esac

# The Rust version is written once, in rust-toolchain.toml; the Dockerfiles
# install it, pin it and check it (ARG RUST_CHANNEL).
channel="$(sed -n 's/^channel *= *"\(.*\)"/\1/p' rust-toolchain.toml)"
[ -n "$channel" ] || { echo "build-cross: no channel in rust-toolchain.toml" >&2; exit 1; }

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
cid="$(docker create "$tag")"
for f in "${files[@]}"; do
    docker cp "$cid:/$f" "$out/$f"
done
if [ "$runtime" = 1 ]; then
    docker cp "$cid:/rt" "$out/rt"
fi

echo "==> $out"
ls -l "$out"
