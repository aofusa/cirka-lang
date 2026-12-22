#!/usr/bin/env bash
# The Docker side of the GitHub Actions workflow (.github/workflows/ci.yml,
# 10-testing.md §6): builds, saves and loads the development image of the
# Dockerfile, and runs a command in it the way compose.yaml does.
#
#   scripts/ci-docker.sh build          docker build with the uid/gid of the runner
#   scripts/ci-docker.sh save FILE      the image as a zstd-compressed tarball
#   scripts/ci-docker.sh load FILE      the same, back
#   scripts/ci-docker.sh run CMD...     CMD in the image, the checkout at /work
#
# CIRKA_DOCKER_IMAGE names the image (default achc-dev, as in .env.sample).
# `run` passes CIRKA_TEST_NOCAPTURE, CIRKA_BLESS and ACHC_BLESS on when set,
# and mounts $CI_CARGO_REGISTRY (default ~/.cache/cirka-ci/registry) as the
# cargo registry.
set -euo pipefail
cd "$(dirname "$0")/.."

image=${CIRKA_DOCKER_IMAGE:-achc-dev}
uid=${CI_USER_UID:-$(id -u)}
# The group of the container user is a new group with the id of the user:
# the group ids of a runner (docker, adm, ...) can collide with groups of
# the image, and the checkout is writable through its owner anyway.
gid=${CI_USER_GID:-$uid}

case "${1:-}" in
    build)
        docker build \
            --build-arg "USER_UID=$uid" \
            --build-arg "USER_GID=$gid" \
            --build-arg "LLVM_VERSION=${CIRKA_LLVM_VERSION:-23}" \
            -t "$image" .
        ;;
    save)
        docker save "$image" | zstd -T0 -3 -q -f -o "${2:?usage: save FILE}"
        ;;
    load)
        zstd -dc "${2:?usage: load FILE}" | docker load
        ;;
    run)
        shift
        registry=${CI_CARGO_REGISTRY:-$HOME/.cache/cirka-ci/registry}
        mkdir -p "$registry"
        env_args=()
        for v in CIRKA_TEST_NOCAPTURE CIRKA_BLESS ACHC_BLESS; do
            if [ -n "${!v:-}" ]; then
                env_args+=(-e "$v=${!v}")
            fi
        done
        # Like compose.yaml: the seccomp profile that lets ThreadSanitizer
        # re-execute itself without ASLR (docker/README.md), an unlimited
        # stack and the limits of open files compose.yaml sets (the Docker
        # of the runners defaults to 65536 for both, which would skip a
        # test of tests/harness_selftest.rs). CARGO_INCREMENTAL=0: an
        # incremental cache is large and useless in CI. Standard error goes
        # into standard output inside the container: docker copies the two
        # streams separately, and a line of one could land inside a line of
        # the other in the log (scripts/test-counts.py reads it).
        exec docker run --rm \
            --security-opt seccomp=docker/seccomp.json \
            --ulimit stack=-1:-1 \
            --ulimit nofile=1024:524288 \
            -v "$PWD:/work" \
            -v "$registry:/usr/local/cargo/registry" \
            -w /work \
            -e CARGO_INCREMENTAL=0 \
            -e CARGO_TERM_COLOR=never \
            "${env_args[@]}" \
            "$image" bash -c 'exec "$@" 2>&1' bash "$@" </dev/null
        ;;
    *)
        echo "usage: scripts/ci-docker.sh build | save FILE | load FILE | run CMD..." >&2
        exit 2
        ;;
esac
