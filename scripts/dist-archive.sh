#!/usr/bin/env bash
# The three archives of a Release (FEAT-0347, R5a and R5b1;
# docs/design/23-distribution.md sections 8.1 to 8.3): cirka-VER-linux-x86_64.tar.xz,
# cirka-VER-windows-x86_64.zip and cirka-VER-macos-universal.tar.xz, each with a
# NAME.sha256, and one SHA256SUMS, from the products of scripts/dist-products.sh and
# the pinned archives of dist/pins.toml (llvm-mingw, the z3 zips of [z3-4.8.16], the
# Open SDK).
#
#   scripts/dist-archive.sh --products DIR --version VER --out DIR
#                           [--os linux|windows|macos|all] [--pins FILE]
#                           [--cache DIR] [--offline] [--epoch SECONDS]
#                           [--lipo PATH] [--open-sdk-files FILE]
#                           [--open-sdk-symlinks FILE]
#
# The work is in scripts/dist-archive.py (its docstring is the description of every
# check): this file runs it without writing bytecode and in isolated mode. The archives
# hold their licence texts, README.txt and the examples (R7a; item 8 of that docstring).
# Needs `sha256sum`, `bash` and python3 (3.11 or later: tomllib) on the host that runs
# it, and it runs the llvm-ar and llvm-nm of the Linux llvm-mingw release that it
# unpacks (scripts/build-mingw-layout.sh --sysroot-only). The macOS archive also needs
# llvm-lipo (--lipo; by default llvm-lipo-23 when it is on PATH, else llvm-lipo), which
# makes the universal z3.
set -euo pipefail
exec python3 -I -B "$(dirname "$0")/dist-archive.py" "$@"
