#!/usr/bin/env bash
# Prepares a GitHub-hosted runner for the workflow (.github/workflows/ci.yml,
# 10-testing.md §6). Runs on the runner, outside the container.
#
#   scripts/ci-host.sh free-disk    removes the preinstalled SDKs
#   scripts/ci-host.sh tsan         lowers the ASLR entropy for ThreadSanitizer
set -euo pipefail

case "${1:-}" in
    free-disk)
        df -h / | tail -1
        # The image (about 7 GB), the cached tarballs and target/ do not fit
        # in the 14 GB that a runner leaves. These directories are the big
        # preinstalled toolchains that nothing here uses.
        for d in /usr/share/dotnet /usr/local/lib/android /opt/ghc /usr/local/.ghcup \
            /opt/hostedtoolcache/CodeQL /usr/share/swift /usr/local/share/chromium \
            /usr/local/share/powershell; do
            if [ -e "$d" ]; then
                sudo rm -rf "$d" &
            fi
        done
        wait
        sudo docker image prune -af >/dev/null 2>&1 || true
        sudo apt-get clean >/dev/null 2>&1 || true
        df -h / | tail -1
        ;;
    tsan)
        # The kernel of a runner has vm.mmap_rnd_bits=32, with which
        # ThreadSanitizer cannot map its shadow memory unless it re-executes
        # itself without ASLR (personality(2), which docker/seccomp.json
        # allows). This setting makes the probe of scripts/ci.sh pass in any
        # case; the setting is the runner's, not the container's.
        echo "vm.mmap_rnd_bits=$(sysctl -n vm.mmap_rnd_bits 2>/dev/null || echo '?')"
        sudo sysctl -w vm.mmap_rnd_bits=28 || echo "ci: could not lower vm.mmap_rnd_bits"
        ;;
    *)
        echo "usage: scripts/ci-host.sh free-disk | tsan" >&2
        exit 2
        ;;
esac
