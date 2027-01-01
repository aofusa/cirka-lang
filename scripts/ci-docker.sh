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
# `run` passes CIRKA_TEST_NOCAPTURE, CIRKA_BLESS, ACHC_BLESS and, for a
# memcheck run (FEAT-1047), CIRKA_ALLOC, CIRKA_VALGRIND,
# CIRKA_TEST_CASE_TIMEOUT and CIRKA_TEST_FILTER on when set (not empty),
# and mounts $CI_CARGO_REGISTRY (default ~/.cache/cirka-ci/registry) as the
# cargo registry.
#
# `ci-z3` (FEAT-0347, R6b; 10-testing.md §6): when CIRKA_Z3_DIR is set (not
# empty), `run` mounts that directory read-only at /opt/cirka-z3 and passes
# CIRKA_Z3=/opt/cirka-z3/z3, so that the tests use the z3 that
# scripts/ci-z3.py put there. The directory must be an absolute path without a
# `:`, a `,` or white space (it goes into a `-v` option), and hold an
# executable `z3`, or `run` stops with status 2. Without
# CIRKA_Z3_DIR neither the mount nor CIRKA_Z3 is given, and the image's z3 is
# used. A variable of CI only (the workflow sets it for the test jobs), like
# CIRKA_TEST_FILTER: it is not in .env.sample.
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
        for v in CIRKA_TEST_NOCAPTURE CIRKA_BLESS ACHC_BLESS CIRKA_ALLOC CIRKA_VALGRIND CIRKA_TEST_CASE_TIMEOUT CIRKA_TEST_FILTER; do
            if [ -n "${!v:-}" ]; then
                env_args+=(-e "$v=${!v}")
            fi
        done
        # The pinned z3 of `ci-z3`: mounted read-only, and named to the tests.
        z3_args=()
        if [ -n "${CIRKA_Z3_DIR:-}" ]; then
            case "$CIRKA_Z3_DIR" in
                /*:* | /*,* | /*[[:space:]]*)
                    echo "ci-docker: CIRKA_Z3_DIR must not hold ':', ',' or a space" >&2
                    exit 2
                    ;;
                /*) ;;
                *)
                    echo "ci-docker: CIRKA_Z3_DIR must be an absolute path" >&2
                    exit 2
                    ;;
            esac
            if [ ! -x "$CIRKA_Z3_DIR/z3" ] || [ -d "$CIRKA_Z3_DIR/z3" ]; then
                echo "ci-docker: CIRKA_Z3_DIR has no executable z3" >&2
                exit 2
            fi
            z3_args=(-v "$CIRKA_Z3_DIR:/opt/cirka-z3:ro")
            env_args+=(-e CIRKA_Z3=/opt/cirka-z3/z3)
        fi
        # The memory cap (BUG-0214): a runaway test then fails inside the
        # container (the kernel stops its biggest process) instead of taking
        # the machine and the CI runner down with it. `auto` is the
        # machine's memory but 2 GiB, which the runner keeps.
        mem_args=()
        case "${CIRKA_DOCKER_MEMORY:-}" in
            "") ;;
            auto)
                total_kib=$(awk '/^MemTotal:/ {print $2}' /proc/meminfo 2>/dev/null || true)
                cap_kib=$((${total_kib:-0} - 2 * 1024 * 1024))
                if [ "$cap_kib" -gt 0 ]; then
                    mem_args=(--memory "${cap_kib}k" --memory-swap "${cap_kib}k")
                    echo "ci-docker: the container's memory cap is $((cap_kib / 1024)) MiB" >&2
                else
                    echo "ci-docker: no memory cap (the machine's memory, ${total_kib:-unknown} KiB, is not above 2 GiB)" >&2
                fi
                ;;
            *)
                mem_args=(--memory "$CIRKA_DOCKER_MEMORY" --memory-swap "$CIRKA_DOCKER_MEMORY")
                echo "ci-docker: the container's memory cap is $CIRKA_DOCKER_MEMORY" >&2
                ;;
        esac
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
            "${mem_args[@]}" \
            "${z3_args[@]}" \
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
