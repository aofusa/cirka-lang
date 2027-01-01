#!/usr/bin/env bash
# The three archives of a Release (FEAT-0347, R5a; docs/design/23-distribution.md
# sections 8.1 to 8.3): cirka-VER-linux-x86_64.tar.xz, cirka-VER-windows-x86_64.zip
# and cirka-VER-macos-universal.tar.xz, each with a NAME.sha256, and one SHA256SUMS,
# from the products of scripts/dist-products.sh and the pinned llvm-mingw archives of
# dist/pins.toml.
#
#   scripts/dist-archive.sh --products DIR --version VER --out DIR
#                           [--os linux|windows|macos|all] [--pins FILE]
#                           [--cache DIR] [--offline] [--epoch SECONDS]
#
# The work is in scripts/dist-archive.py (its docstring is the description of every
# check): this file runs it without writing bytecode and in isolated mode. Not in the
# archives yet: z3, the Open SDK (R5b) and the licence texts but mingw-w64's (R7).
# Needs `sha256sum`, `bash` and python3 (3.11 or later: tomllib) on the host that runs
# it, and it runs the llvm-ar and llvm-nm of the Linux llvm-mingw release that it
# unpacks (scripts/build-mingw-layout.sh --sysroot-only).
set -euo pipefail
exec python3 -I -B "$(dirname "$0")/dist-archive.py" "$@"
