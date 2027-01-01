#!/usr/bin/env python3
"""The three archives of a Release (FEAT-0347, units R5a, R5b1 and R7a; docs/design/
23-distribution.md sections 8.1 to 8.4). Standard library only. It is run by
scripts/dist-archive.sh, which takes the same arguments:

    scripts/dist-archive.sh --products DIR --version VER --out DIR
        [--os linux|windows|macos|all] [--pins FILE] [--cache DIR]
        [--offline] [--epoch SECONDS] [--lipo PATH]
        [--open-sdk-files FILE] [--open-sdk-symlinks FILE] [--external-out FILE]

Input: products/<os>/ of scripts/dist-products.sh (each with its SHA256SUMS)
and the pinned archives of dist/pins.toml: the llvm-mingw releases
([llvm-mingw]), the z3 zips ([z3-4.8.16]: linux-x86_64, macos-x86_64 and
macos-arm64; ADR-422) and the Open SDK ([open-sdk.macos-universal]). Output:
cirka-VER-linux-x86_64.tar.xz, cirka-VER-windows-x86_64.zip and
cirka-VER-macos-universal.tar.xz in --out, each with a NAME.sha256 and one
SHA256SUMS over the archives, each with its licence texts, README.txt and
the examples (step 8).

What it does, in this order:

  1. Checks the arguments. --version must fully match
     [0-9]+.[0-9]+.[0-9]+(-dev)?; --out must be absent or empty, must not be
     the root directory and must not contain --products or be inside it, and
     its parent must exist (only the last component is created).
  2. Checks each products/<os>/ it needs: `sha256sum -c --strict` of its
     SHA256SUMS, and every file below it (but the top SHA256SUMS) is listed
     there; a symbolic link or a special file is refused.
  3. Finds each pinned archive in --cache by its `file` name (it is fetched
     into the cache by its `url` only when absent and --offline is not
     given) and checks its size and SHA-256 before any use. Nothing is
     copied from the pins file but the four fields it holds.
  4. Unpacks them safely (see `unpack`), in two passes. The first reads the
     list of members: a member that is an absolute name, has a .. component,
     is a hard link, a device, a fifo or another special member, is a
     symbolic link whose target is absolute or leaves the tree by its text,
     or has a name that an earlier member has (also one that differs only in
     case or Unicode normalisation), is refused with the archive and the
     member named. Then every symbolic link that will be written is resolved
     through the members themselves, before anything is written, component by
     component (`resolve_link`): a chain that goes above the root of the
     tree, a lookup that follows more than 40 links (one counter for the
     whole lookup, as the kernel counts; a loop and a farm of directory links
     end there), a link through a file and a wanted link whose target is not
     in the archive are refused. The second pass writes only the files that
     are needed, the links that they resolve through, the file behind them,
     and creates the directories that the resolution walked through. After
     writing, each link is checked on the disk (`os.path.realpath`, strict:
     it must exist, and be inside the tree). A member whose data is corrupt
     is refused, named.
  5. Takes the files of dist/llvm-tools.txt (the list that
     scripts/build-mingw-layout.sh reads too). The mingw sysroot's file names
     come from `build-mingw-layout.sh --print-lists` (the only list of them),
     and the sysroot itself from `build-mingw-layout.sh --sysroot-only` run
     on the Linux llvm-mingw, so the code that removes the Cephes members is not
     copied here. The Windows archive's builtins are the Linux release's,
     like its sysroot; the Windows zip's copy is compared with them and the
     result (identical or differs) is printed, for information.
  6. z3 (`unpack_z3`): each zip has one top directory, exactly one bin/z3
     and a LICENSE.txt in the top directory, both regular files; only those
     two members are written to disk. The Linux archive takes the Linux
     zip's as libexec/z3 (0755) and share/licenses/z3/LICENSE.txt. The macOS
     archive takes one universal libexec/z3 that --lipo (default
     llvm-lipo-23 when it is on PATH, else llvm-lipo; the first line of its
     --version that holds "version", or its first line, is printed) makes
     with -create from the two macOS zips
     (`make_universal_z3`): before the lipo runs, the x86_64 zip's bin/z3 is
     one thin x86_64 Mach-O file, and the arm64 zip's is one thin arm64 file
     with a code signature that matches it (scripts/check-cross-artifacts.py's
     `macho_entries`, `macho_slice` and `code_signature_note`: macOS kills an
     arm64 program without one; the import rules of that script are for our
     compiler, not z3, and are not used); -archs must say exactly x86_64 and
     arm64, and -thin of each must be that zip's bin/z3, byte for byte; the two
     LICENSE.txt must be identical, and are copied once. The Windows archive
     takes products/windows/libexec/z3.exe as it is when the product has it
     (0755), and has no z3 otherwise (the log says so); with it, the product's
     share/licenses/z3/LICENSE.txt and share/licenses/z3/PATCHES.txt (the note
     on the replacements in z3's source, R6c), which scripts/dist-products.sh
     arranges, go in like the rest of the product (the log names them). The
     Windows archive takes no z3 zip, so nothing else writes
     share/licenses/z3/ in it; scripts/dist-scan.py check 6 requires the two
     texts with z3.exe and refuses them without it.
  7. The Open SDK (`check_open_sdk`), for the Linux and macOS archives: the
     pinned tar.xz unpacked by `unpack` (links to directories allowed) below
     lib/cirka/sysroot/macos/<its top directory, MacOSX<sdk_version>.sdk>/,
     and the tree compared exactly with --open-sdk-files (the regular files,
     as `sha256sum` prints them, `./path`) and --open-sdk-symlinks (`./path ->
     target`): the same files with the same SHA-256, the same links with the
     same targets, nothing more (unpack refuses the other member kinds, and a
     link to a directory with no member below it; a line of the symlinks list
     with more than one ' -> ' is refused as unclear). A
     difference fails with the counts and the first 10 differences. An
     empty directory of the SDK is not kept (an archive holds the
     directories above its files and links only).
  8. The licence texts, README.txt and the examples (R7a; 23 sections 5.6,
     8.2 and 8.4). Each product must hold the Rust texts that
     scripts/dist-products.sh copies from the pinned toolchain,
     share/licenses/rust/COPYRIGHT-library.html and at least one file below
     share/licenses/rust/licenses/ (`check_product_licences`); they go into
     the archive with the rest of the product. Every archive gets
     share/licenses/cirka/ (LICENSE-MIT and LICENSE-APACHE of the repository
     root), share/licenses/llvm-project/<sub>/LICENSE.TXT for the parts of
     LLVM that it ships (`llvm_licences` of ARCHIVES, from
     dist/licenses/llvm-project/), README.txt (dist/README.<os>.txt with
     @VERSION@ replaced: a template without @VERSION@, or one that keeps
     another @...@, is refused) and share/examples/ (every file of
     dist/examples/). The macOS archive also gets share/licenses/zig/ (LICENSE
     and musl-COPYRIGHT of dist/licenses/zig/): its bin/cirka is linked by zig
     and holds zig's compiler_rt (23 section 8.4). The archives with the Open SDK get
     share/licenses/open-sdk/ (`add_open_sdk_licences`): the SDK's
     usr/share/licenses/open-sdk/ as it is (names with spaces kept), the
     SDK's README.LICENSE.txt, and the files of dist/licenses/open-sdk/ (the
     repository's LICENSE, the libiconv and ncurses texts, SOURCE-OFFER.txt,
     ADDED.txt); an added file that would replace one of the SDK's (also one
     that differs only in case or Unicode normalisation) is refused, and the
     SDK's tree below lib/cirka/sysroot/macos/ is not touched. A missing
     text is refused, named.
  9. Writes the archives (deterministic: see `write_tar_xz`, `write_zip`).
 10. With --external-out FILE (R7b1; 23 section 10.5, check 3): writes the
     external list of scripts/dist-scan.py, the future
     dist/external.files.sha256, with one section per archive made, in the
     order linux, windows, macos. A section lists, sorted by path (bytes), the
     SHA-256 and the archive path of every regular file that the archive takes
     from a pinned llvm-mingw release: the `tool`, `lib` and `builtins` files of
     dist/llvm-tools.txt for its host (the Windows builtins are the Linux
     release's) and the files of the mingw sysroot (its mingwex library
     without the 10 Cephes members, removed by llvm-mingw's own llvm-ar). The hash is of
     the bytes written into the archive, computed while they are written (the
     finished archive is not read back). Never listed: the products, the
     licence texts, README.txt, the examples, z3, the Open SDK (check 4b and
     dist/open-sdk.files.sha256 cover it) and links. A listed path that the
     products would also write, or that is not a regular file of the finished
     tree, is refused, named. The file starts with `#` lines that hold nothing
     that changes from run to run: two runs give the same bytes. FILE must not
     exist, its parent must, and it must not be inside --out or --products.

Exit codes: 0 done; 1 a check failed (the message names the file and, where
there are two, both values); 2 a wrong argument or an unreadable input.
"""

import argparse
import hashlib
import http.client
import importlib.util
import lzma
import os
import posixpath
import re
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import time
import tomllib
import unicodedata
import urllib.error
import urllib.parse
import urllib.request
import zipfile
import zlib


def whole(rx, text, flags=0):
    """rx over all of text: the result of a search for rx anchored at both
    ends (None when the whole text does not fit it)."""
    if isinstance(rx, str):
        rx = re.compile(rx, flags)
    return re.compile(r"\A(?:" + rx.pattern + r")\Z", rx.flags).search(text)


ROOT = os.path.dirname(os.path.dirname(os.path.realpath(__file__)))
TAG = "dist-archive: "

VERSION_RE = re.compile(r"[0-9]+\.[0-9]+\.[0-9]+(-dev)?")
SHA_RE = re.compile(r"[0-9a-f]{64}")
FILE_RE = re.compile(r"[A-Za-z0-9][A-Za-z0-9._+-]*")

LINUX_RT = "x86_64-unknown-linux-gnu"
MSVC_RT = "x86_64-pc-windows-msvc"
ARM_RT = "aarch64-apple-darwin"
X86_RT = "x86_64-apple-darwin"

# 23 section 8.3: the runtime files of each triple (below lib/cirka/rt/<triple>/)
# and the product they come from. Nothing from tsan goes in (8.2).
RUNTIMES = {
    LINUX_RT: (
        "linux",
        ["libcirka_rt.a", "debug/libcirka_rt.a", "pic/libcirka_rt.a", "pic-debug/libcirka_rt.a"],
    ),
    MSVC_RT: ("windows", ["cirka_rt.lib", "debug/cirka_rt.lib"]),
    ARM_RT: ("macos", ["libcirka_rt.a", "debug/libcirka_rt.a"]),
    X86_RT: ("macos", ["libcirka_rt.a", "debug/libcirka_rt.a"]),
}

# The archives of 8.3. `host` is the name of the pin (and of the part of
# dist/llvm-tools.txt); `triples` are the runtimes it holds.
ARCHIVES = {
    "linux": {
        "suffix": "linux-x86_64",
        "ext": "tar.xz",
        "host": "linux-x86_64",
        "triples": [LINUX_RT, MSVC_RT, ARM_RT, X86_RT],
        "sysroot": True,
        "licences": True,
        "exe": "bin/cirka",
        "z3": "linux-x86_64",
        "open_sdk": True,
        # The LLVM tools, the compiler-rt builtins and libunwind.a of the sysroot.
        "llvm_licences": ["llvm", "clang", "lld", "compiler-rt", "libunwind"],
        "zig_licences": False,
    },
    "windows": {
        "suffix": "windows-x86_64",
        "ext": "zip",
        "host": "windows-x86_64",
        "triples": [MSVC_RT],
        "sysroot": True,
        "licences": True,
        "exe": "bin/cirka.exe",
        "z3": None,
        "open_sdk": False,
        # Also libc++.dll (with libc++abi) and libunwind.dll beside the tools.
        "llvm_licences": ["llvm", "clang", "lld", "compiler-rt", "libunwind", "libcxx", "libcxxabi"],
        "zig_licences": False,
    },
    "macos": {
        "suffix": "macos-universal",
        "ext": "tar.xz",
        "host": "macos-universal",
        "triples": [ARM_RT, X86_RT],
        "sysroot": False,
        "licences": False,
        "exe": "bin/cirka",
        "z3": "universal",
        "open_sdk": True,
        # The tools only: no builtins and no sysroot (they use the system's libc++).
        "llvm_licences": ["llvm", "clang", "lld"],
        # bin/cirka is linked by zig and holds zig's compiler_rt (23 section 8.4).
        "zig_licences": True,
    },
}
ORDER = ["linux", "windows", "macos"]

MAX_LINK_DEPTH = 40
LLVM_DIR = "libexec/llvm"
LICENCE_SRC = "dist/licenses/mingw-w64"
LICENCE_DST = "share/licenses/mingw-w64"
LIST_FILE = "dist/llvm-tools.txt"

# z3 (ADR-422, 23 section 8.3): the one group of dist/pins.toml that the
# archives read, the two members taken from each zip, and where they go.
Z3_GROUP = "z3-4.8.16"
Z3_BIN = "bin/z3"
Z3_LICENCE = "LICENSE.txt"
Z3_DST = "libexec/z3"
Z3_LICENCE_DST = "share/licenses/z3/LICENSE.txt"
Z3_TEXT_DIR = "share/licenses/z3"
WINDOWS_Z3 = "libexec/z3.exe"
Z3_MACOS = {"x86_64": "macos-x86_64", "arm64": "macos-arm64"}
LIPO_DEFAULTS = ["llvm-lipo-23", "llvm-lipo"]

# The Open SDK (23 sections 5.3 and 8.3).
SDK_GROUP = "open-sdk"
SDK_KEY = "macos-universal"
SDK_DIR = "lib/cirka/sysroot/macos"
SDK_FILES = "dist/open-sdk.files.sha256"
SDK_LINKS = "dist/open-sdk.symlinks"
MAX_DIFFS = 10

# The licence texts, the README and the examples (R7a; 23 sections 5.6, 8.2, 8.4).
CIRKA_LICENCES = ["LICENSE-MIT", "LICENSE-APACHE"]
CIRKA_LICENCE_DST = "share/licenses/cirka"
RUST_COPYRIGHT = "share/licenses/rust/COPYRIGHT-library.html"
RUST_LICENCES = "share/licenses/rust/licenses/"
LLVM_LICENCE_SRC = "dist/licenses/llvm-project"
LLVM_LICENCE_DST = "share/licenses/llvm-project"
ZIG_LICENCE_SRC = "dist/licenses/zig"
ZIG_LICENCE_DST = "share/licenses/zig"
ZIG_LICENCES = ["LICENSE", "musl-COPYRIGHT"]
SDK_LICENCE_SRC = "dist/licenses/open-sdk"
SDK_LICENCE_DST = "share/licenses/open-sdk"
SDK_LICENCE_TREE = "usr/share/licenses/open-sdk"
SDK_README_LICENCE = "README.LICENSE.txt"
SDK_LICENSES_MD = "LICENSES.md"
# The files of dist/licenses/open-sdk/ that the archives must add (ADDED.txt names them).
SDK_ADDED = [
    "ADDED.txt",
    "LICENSE",
    "SOURCE-OFFER.txt",
    "libiconv/COPYING.LIB",
    "libiconv/head-of-iconv.h.txt",
    "libiconv/head-of-libcharset.h.txt",
    "libiconv/head-of-localcharset.h.txt",
    "ncurses/head-of-curses.h.in.txt",
]
README_SRC = "dist/README.{}.txt"
README_DST = "README.txt"
VERSION_MARK = "@VERSION@"
EXAMPLES_SRC = "dist/examples"
EXAMPLES_DST = "share/examples"


class Refuse(Exception):
    """A check failed (exit 1)."""


class Usage(Exception):
    """A wrong argument or an unreadable input (exit 2)."""


def note(text):
    print(TAG + text, flush=True)


# ---------------------------------------------------------------- arguments


class Parser(argparse.ArgumentParser):
    def error(self, message):
        raise Usage(message)


def parse_args(argv):
    p = Parser(prog="dist-archive.sh", allow_abbrev=False, add_help=False)
    p.add_argument("--products", required=True)
    p.add_argument("--version", required=True)
    p.add_argument("--out", required=True)
    p.add_argument("--os", default="all")
    p.add_argument("--pins", default=os.path.join(ROOT, "dist", "pins.toml"))
    p.add_argument("--cache", default=os.path.join(ROOT, "docs", "artifacts", "dist-cache"))
    p.add_argument("--offline", action="store_true")
    p.add_argument("--epoch", default=None)
    p.add_argument("--lipo", default=None)
    p.add_argument("--open-sdk-files", default=os.path.join(ROOT, *SDK_FILES.split("/")))
    p.add_argument("--open-sdk-symlinks", default=os.path.join(ROOT, *SDK_LINKS.split("/")))
    p.add_argument("--external-out", default=None)
    return p.parse_args(argv)


def inside(a, b):
    """`a` is `b` or below it (the root holds everything)."""
    if b == "/":
        return True
    return (a + "/").startswith(b + "/")


def check_args(args):
    if not whole(VERSION_RE, args.version):
        raise Usage(f"--version {args.version!r} is not [0-9]+.[0-9]+.[0-9]+ or the same with -dev")
    if args.os not in ("linux", "windows", "macos", "all"):
        raise Usage(f"--os is linux, windows, macos or all, not {args.os!r}")
    for name in ("products", "out", "pins", "cache", "lipo", "open_sdk_files", "open_sdk_symlinks", "external_out"):
        if getattr(args, name) == "":
            raise Usage(f"--{name.replace('_', '-')} needs a path, and is empty")
    args.products = os.path.realpath(args.products)
    args.out = os.path.realpath(args.out)
    args.cache = os.path.realpath(args.cache)
    for name in ("products", "out"):
        if getattr(args, name) == "/":
            raise Usage(f"--{name} is the root directory of the file system")
    if not os.path.isdir(args.products):
        raise Usage(f"--products {args.products} is not a directory")
    if inside(args.out, args.products) or inside(args.products, args.out):
        raise Usage(
            f"--out {args.out} and --products {args.products} are the same directory or one is inside the other"
        )
    if inside(args.out, args.cache) or inside(args.cache, args.out):
        raise Usage(f"--out {args.out} and --cache {args.cache} are the same directory or one is inside the other")
    if not os.path.isdir(os.path.dirname(args.out)):
        raise Usage(
            f"--out {args.out}: its parent {os.path.dirname(args.out)} is not a directory "
            "(only the last component is created)"
        )
    if os.path.lexists(args.out):
        if not os.path.isdir(args.out):
            raise Usage(f"--out {args.out} exists and is not a directory")
        if os.listdir(args.out):
            raise Usage(f"--out {args.out} is not empty")
    if os.path.lexists(args.cache) and not os.path.isdir(args.cache):
        raise Usage(f"--cache {args.cache} exists and is not a directory")
    if args.external_out is not None:
        args.external_out = os.path.join(
            os.path.realpath(os.path.dirname(os.path.abspath(args.external_out))),
            os.path.basename(args.external_out),
        )
        ext = args.external_out
        if os.path.basename(ext) in ("", ".", ".."):
            raise Usage(f"--external-out {ext} does not name a file")
        if not os.path.isdir(os.path.dirname(ext)):
            raise Usage(f"--external-out {ext}: its parent {os.path.dirname(ext)} is not a directory")
        if os.path.lexists(ext):
            raise Usage(f"--external-out {ext} exists (the list is written to a new file)")
        for name in ("out", "products"):
            if inside(ext, getattr(args, name)):
                raise Usage(f"--external-out {ext} is inside --{name} {getattr(args, name)}")
    args.systems = ORDER if args.os == "all" else [args.os]
    if args.epoch is None:
        args.epoch = head_epoch()
    else:
        if not whole(r"[0-9]+", args.epoch):
            raise Usage(f"--epoch {args.epoch!r} is not a number of seconds")
        args.epoch = int(args.epoch)
    if "windows" in args.systems and not 315532800 <= args.epoch <= 4354819199:
        raise Usage("--epoch must be between 1980 and 2107 (315532800 and 4354819199) for a zip")


def head_epoch():
    """The commit time of HEAD of this checkout: the default of --epoch."""
    try:
        r = subprocess.run(
            ["git", "-C", ROOT, "log", "-1", "--format=%ct", "HEAD"],
            capture_output=True,
            text=True,
            timeout=60,
        )
    except (OSError, subprocess.SubprocessError):
        r = None
    if r is None or r.returncode != 0 or not whole(r"[0-9]+", r.stdout.strip()):
        raise Usage("no --epoch, and the commit time of HEAD cannot be read: give --epoch")
    return int(r.stdout.strip())


# ------------------------------------------------------------------ hashing


def sha256_file(path):
    h = hashlib.sha256()
    size = 0
    with open(path, "rb") as f:
        while True:
            b = f.read(1 << 20)
            if not b:
                break
            h.update(b)
            size += len(b)
    return h.hexdigest(), size


# ----------------------------------------------------------------- products


def check_products(prod_dir, name):
    """`sha256sum -c` of SHA256SUMS, and every file is listed there. Returns
    the sorted relative paths of the files (without the top SHA256SUMS)."""
    label = f"products/{name}"
    sums = os.path.join(prod_dir, "SHA256SUMS")
    if not os.path.isdir(prod_dir):
        raise Refuse(f"{label}: {prod_dir} is not a directory")
    if not os.path.isfile(sums) or os.path.islink(sums):
        raise Refuse(f"{label}: there is no SHA256SUMS")
    try:
        text = open(sums, "rb").read().decode("utf-8")
    except (OSError, UnicodeDecodeError) as e:
        raise Refuse(f"{label}: SHA256SUMS cannot be read: {e}")
    listed = set()
    lines = text.split("\n")
    if lines and lines[-1] == "":
        lines.pop()
    for i, line in enumerate(lines, 1):
        m = whole(r"[0-9a-f]{64} [ *](.+)", line)
        if not m:
            raise Refuse(f"{label}: SHA256SUMS line {i} is not a line of `sha256sum`")
        rel = m.group(1)
        if rel.startswith("./"):
            rel = rel[2:]
        parts = rel.split("/")
        if rel.startswith("/") or any(p in ("", "..", ".") for p in parts):
            raise Refuse(f"{label}: SHA256SUMS line {i} names {ascii(rel)}, which is not a path below the directory")
        if rel in listed:
            raise Refuse(f"{label}: SHA256SUMS lists {ascii(rel)} twice")
        listed.add(rel)
    r = subprocess.run(
        ["sha256sum", "-c", "--strict", "SHA256SUMS"],
        cwd=prod_dir,
        capture_output=True,
        text=True,
        errors="replace",
    )
    if r.returncode != 0:
        lines = [l for l in (r.stdout + r.stderr).splitlines() if l and not l.endswith(": OK")]
        raise Refuse(f"{label}: sha256sum -c failed: " + "; ".join(lines[:10]))
    found = []
    for dirpath, dirnames, filenames in os.walk(prod_dir, followlinks=False):
        dirnames.sort()
        for d in dirnames:
            if os.path.islink(os.path.join(dirpath, d)):
                raise Refuse(f"{label}: {os.path.relpath(os.path.join(dirpath, d), prod_dir)} is a symbolic link")
        for f in sorted(filenames):
            full = os.path.join(dirpath, f)
            rel = os.path.relpath(full, prod_dir).replace(os.sep, "/")
            if not stat.S_ISREG(os.lstat(full).st_mode):
                raise Refuse(f"{label}: {ascii(rel)} is not a regular file")
            if rel != "SHA256SUMS":
                found.append(rel)
    for rel in found:
        if rel not in listed:
            raise Refuse(f"{label}: {ascii(rel)} is not listed in SHA256SUMS")
    if "SHA256SUMS" in listed:
        raise Refuse(f"{label}: SHA256SUMS lists itself")
    return sorted(found)


def rt_expected(triples):
    want = set()
    for t in triples:
        for f in RUNTIMES[t][1]:
            want.add(f"lib/cirka/rt/{t}/{f}")
    return want


def check_product_runtime(name, rels):
    """The runtimes that a product holds are exactly the files of 8.3 for its
    own triples (nothing of tsan, no other triple)."""
    own = [t for t, (os_name, _) in RUNTIMES.items() if os_name == name]
    want = rt_expected(own)
    got = {r for r in rels if r.startswith("lib/cirka/rt/")}
    if got != want:
        missing = sorted(want - got)
        extra = sorted(got - want)
        raise Refuse(
            f"products/{name}: lib/cirka/rt is not the set of 23 8.3 (missing: {missing}, not wanted: {extra})"
        )
    exe = ARCHIVES[name]["exe"]
    if exe not in rels:
        raise Refuse(f"products/{name}: there is no {exe}")


def check_product_licences(name, prod_dir, rels):
    """The Rust texts that scripts/dist-products.sh copies from the pinned
    toolchain (23 section 8.4): the standard library is linked into cirka and
    the runtimes. Each must be a non-empty file."""
    texts = [r for r in rels if r == RUST_COPYRIGHT or r.startswith(RUST_LICENCES)]
    if RUST_COPYRIGHT not in texts:
        raise Refuse(f"products/{name}: there is no {RUST_COPYRIGHT} (scripts/dist-products.sh copies it, 23 8.4)")
    if len(texts) < 2:
        raise Refuse(f"products/{name}: there is no file below {RUST_LICENCES} (scripts/dist-products.sh copies them)")
    for r in texts:
        if os.path.getsize(os.path.join(prod_dir, r)) == 0:
            raise Refuse(f"products/{name}: {r} is empty")


# ------------------------------------------------------------ licences, README


def repo_text(rel):
    """A file of this checkout that an archive ships: it must be a non-empty
    regular file (not a link)."""
    path = os.path.join(ROOT, *rel.split("/"))
    if os.path.islink(path) or not os.path.isfile(path):
        raise Refuse(f"{rel} is missing (23 8.4)")
    if os.path.getsize(path) == 0:
        raise Refuse(f"{rel} is empty")
    return path


def repo_files(rel_dir):
    """The regular files below a directory of this checkout, as (path below it,
    path on disk), sorted; a link or another kind of entry is refused."""
    base = os.path.join(ROOT, *rel_dir.split("/"))
    if not os.path.isdir(base) or os.path.islink(base):
        raise Refuse(f"{rel_dir} is missing")
    out = []
    for dirpath, dirnames, filenames in os.walk(base, followlinks=False):
        dirnames.sort()
        for d in dirnames:
            if os.path.islink(os.path.join(dirpath, d)):
                raise Refuse(f"{rel_dir}: {ascii(os.path.relpath(os.path.join(dirpath, d), base))} is a symbolic link")
        for f in sorted(filenames):
            full = os.path.join(dirpath, f)
            rel = os.path.relpath(full, base).replace(os.sep, "/")
            if not stat.S_ISREG(os.lstat(full).st_mode):
                raise Refuse(f"{rel_dir}: {ascii(rel)} is not a regular file")
            out.append((rel, repo_text(f"{rel_dir}/{rel}")))
    if not out:
        raise Refuse(f"{rel_dir} has no file")
    return sorted(out)


def make_readme(name, version, work):
    """README.txt of one archive: dist/README.<os>.txt with @VERSION@ replaced
    (23 section 8.2). A template without @VERSION@, or one that keeps another
    @...@ after the replacement, is refused."""
    rel = README_SRC.format(name)
    try:
        text = open(repo_text(rel), "rb").read().decode("utf-8")
    except UnicodeDecodeError as e:
        raise Refuse(f"{rel} is not UTF-8: {e}")
    if VERSION_MARK not in text:
        raise Refuse(f"{rel} has no {VERSION_MARK}")
    text = text.replace(VERSION_MARK, version)
    left = re.search(r"@[^@\s]*@", text)
    if left:
        raise Refuse(f"{rel} keeps a placeholder {ascii(left.group(0))} (only {VERSION_MARK} is replaced)")
    path = os.path.join(work, f"README.{name}.txt")
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    return path


def add_open_sdk_licences(tree, sdk):
    """share/licenses/open-sdk/ (23 section 5.6): the SDK's
    usr/share/licenses/open-sdk/ as it is, the SDK's README.LICENSE.txt, and
    the files of dist/licenses/open-sdk/. An added file never replaces one of
    the SDK's: the SDK's texts stay as the SDK has them."""
    prefix = SDK_LICENCE_TREE + "/"
    own = {rel[len(prefix) :]: path for rel, path in sdk.files.items() if rel.startswith(prefix)}
    links = sorted(rel for rel in sdk.links if rel.startswith(prefix))
    if links:
        raise Refuse(f"the Open SDK's {SDK_LICENCE_TREE}/ holds a symbolic link, {ascii(links[0])}: it is copied as files only")
    if SDK_LICENSES_MD not in own:
        raise Refuse(f"the Open SDK has no {SDK_LICENCE_TREE}/{SDK_LICENSES_MD}")
    readme = sdk.files.get(SDK_README_LICENCE)
    if readme is None:
        raise Refuse(f"the Open SDK has no {SDK_README_LICENCE} in its top directory")
    if SDK_README_LICENCE in own:
        raise Refuse(f"the Open SDK's {SDK_LICENCE_TREE}/{SDK_README_LICENCE} and its top {SDK_README_LICENCE} would be one file")
    added = repo_files(SDK_LICENCE_SRC)
    names = [rel for rel, _ in added]
    for rel in SDK_ADDED:
        if rel not in names:
            raise Refuse(f"{SDK_LICENCE_SRC}/{rel} is missing (23 5.6)")
    theirs = {fold(r): f"{SDK_LICENCE_TREE}/{r}" for r in own}
    theirs[fold(SDK_README_LICENCE)] = SDK_README_LICENCE
    for rel in names:
        clash = theirs.get(fold(rel))
        if clash is not None:
            raise Refuse(
                f"{SDK_LICENCE_SRC}/{rel} would replace the Open SDK's {clash} in {SDK_LICENCE_DST}/: "
                "the SDK's texts are kept as they are"
            )
    for rel in sorted(own):
        tree.add_file(f"{SDK_LICENCE_DST}/{rel}", own[rel], 0o644)
    tree.add_file(f"{SDK_LICENCE_DST}/{SDK_README_LICENCE}", readme, 0o644)
    for rel, path in added:
        tree.add_file(f"{SDK_LICENCE_DST}/{rel}", path, 0o644)


# --------------------------------------------------------------------- pins


def pin_table(pins, group, path):
    """The table [group]. A dot in a bare TOML key separates tables, so
    [z3-4.8.16] is the table `16` of the table `8` of `z3-4`: it is walked as
    TOML reads it (the header of dist/pins.toml is not quoted)."""
    t = pins
    for part in group.split("."):
        if not isinstance(t, dict) or part not in t:
            raise Usage(f"{path}: no [{group}]")
        t = t[part]
    if not isinstance(t, dict):
        raise Usage(f"{path}: [{group}] is not a table")
    return t


def load_pin(pins, group, key, path):
    try:
        e = pin_table(pins, group, path)[key]
    except (KeyError, TypeError, Usage):
        raise Usage(f"{path}: no [{group}.{key}]")
    if not isinstance(e, dict):
        raise Usage(f"{path}: [{group}.{key}] is not a table")
    file = e.get("file")
    url = e.get("url")
    size = e.get("size")
    sha = e.get("sha256")
    if not isinstance(file, str) or not whole(FILE_RE, file):
        raise Usage(f"{path}: [{group}.{key}] `file` is not a plain file name")
    if not isinstance(url, str) or url == "":
        raise Usage(f"{path}: [{group}.{key}] has no `url`")
    if type(size) is not int or size < 0:
        raise Usage(f"{path}: [{group}.{key}] `size` is not a number")
    if not isinstance(sha, str) or not whole(SHA_RE, sha):
        raise Usage(f"{path}: [{group}.{key}] `sha256` is not 64 lower-case hex digits")
    return {"file": file, "url": url, "size": size, "sha256": sha}


def verify_pinned(path, pin):
    sha, size = sha256_file(path)
    problems = []
    if size != pin["size"]:
        problems.append(f"size is {size}, the pin says {pin['size']}")
    if sha != pin["sha256"]:
        problems.append(f"sha256 is {sha}, the pin says {pin['sha256']}")
    if problems:
        raise Refuse(f"{pin['file']}: " + "; ".join(problems))


class HttpsOnlyRedirects(urllib.request.HTTPRedirectHandler):
    """A redirect is followed only to an https URL: the first URL is https,
    and a server must not send the download to http or ftp."""

    def __init__(self, file):
        self.file = file

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if urllib.parse.urlsplit(newurl).scheme.lower() != "https":
            raise Refuse(f"{self.file}: the download is redirected to {ascii(newurl)}, which is not https")
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def download(pin, dest):
    url = pin["url"]
    if not url.startswith("https://"):
        raise Refuse(f"{pin['file']}: the url is not https, and the file is not in the cache")
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    part = dest + ".part"
    note(f"downloading {pin['file']}")
    req = urllib.request.Request(url, headers={"User-Agent": "dist-archive"})
    opener = urllib.request.build_opener(HttpsOnlyRedirects(pin["file"]))
    total = 0
    try:
        with opener.open(req, timeout=120) as r, open(part, "wb") as out:
            while True:
                b = r.read(1 << 20)
                if not b:
                    break
                total += len(b)
                if total > pin["size"]:
                    raise Refuse(f"{pin['file']}: the download is larger than the pin's size {pin['size']}")
                out.write(b)
        verify_pinned(part, pin)
        os.replace(part, dest)
    except (urllib.error.URLError, http.client.HTTPException, OSError, TimeoutError, ValueError) as e:
        raise Refuse(f"{pin['file']}: the download failed: {e}")
    finally:
        if os.path.lexists(part):
            os.unlink(part)


def fetch_pinned(pin, cache, offline):
    path = os.path.join(cache, pin["file"])
    if not os.path.isfile(path):
        if os.path.lexists(path):
            raise Refuse(f"{pin['file']}: {path} is not a file")
        if offline:
            raise Refuse(f"{pin['file']}: is not in the cache {cache}, and --offline is given")
        download(pin, path)
    verify_pinned(path, pin)
    return path


# ----------------------------------------------------------- the shared list


def read_tool_list(path):
    """dist/llvm-tools.txt: {part: {"tool": [...], "lib": [...], "link":
    [(path, target)], "made-link": [(path, target)], "builtins": [...]}}."""
    try:
        text = open(path, encoding="utf-8").read()
    except (OSError, UnicodeDecodeError) as e:
        raise Usage(f"{path}: cannot be read: {e}")
    parts = {}
    cur = None
    for n, line in enumerate(text.split("\n"), 1):
        words = line.split()
        if not words or words[0].startswith("#"):
            continue
        where = f"{path} line {n}"
        m = whole(r"\[([a-z0-9_-]+)\]", line.strip())
        if m:
            cur = parts.setdefault(m.group(1), {k: [] for k in ("tool", "lib", "link", "made-link", "builtins")})
            continue
        if cur is None:
            raise Usage(f"{where}: an entry before any [part]")
        kind = words[0]
        if kind in ("tool", "lib", "builtins"):
            want = 2
        elif kind in ("link", "made-link"):
            want = 3
        else:
            raise Usage(f"{where}: unknown kind {kind}")
        if len(words) != want:
            raise Usage(f"{where}: {kind} takes {want - 1} words")
        p = words[1]
        if p.startswith("/") or any(c in ("", ".", "..") for c in p.split("/")) or "\\" in p:
            raise Usage(f"{where}: {p} is not a plain relative path")
        if want == 3:
            if "/" in words[2] or words[2] in (".", ".."):
                raise Usage(f"{where}: the target {words[2]} is not a name in the same directory")
            cur[kind].append((p, words[2]))
        else:
            cur[kind].append(p)
    return parts


# ------------------------------------------------------------ safe unpacking


class Extracted:
    def __init__(self, root, label, top):
        self.root = root
        self.label = label
        self.top = top
        self.files = {}
        self.links = {}

    def path(self, rel):
        return os.path.join(self.root, rel)


def norm_parts(raw):
    """The components of a member name, or the reason it is refused."""
    if "\0" in raw or "\\" in raw:
        return None, "has a NUL or a backslash in its name"
    if raw.startswith("/") or re.match(r"[A-Za-z]:", raw):
        return None, "is an absolute name"
    parts = [p for p in raw.split("/") if p not in ("", ".")]
    if ".." in parts:
        return None, "has a .. component"
    return parts, None


def tar_members(path, label):
    try:
        with tarfile.open(path, "r|xz") as tf:
            for m in tf:
                if m.islnk():
                    kind = "hardlink"
                elif m.issym():
                    kind = "link"
                elif m.isdir():
                    kind = "dir"
                elif m.isreg() and not m.issparse():
                    kind = "file"
                else:
                    kind = "special"
                yield m.name, kind, m.mode, m.linkname, (lambda m=m: tf.extractfile(m))
    except (tarfile.TarError, lzma.LZMAError, EOFError, OSError) as e:
        raise Refuse(f"{label}: cannot be read as a tar.xz archive: {e}")


def zip_members(path, label):
    try:
        with zipfile.ZipFile(path) as zf:
            for info in zf.infolist():
                mode = info.external_attr >> 16 if info.create_system == 3 else 0
                fmt = stat.S_IFMT(mode)
                target = ""
                if fmt == stat.S_IFLNK:
                    kind = "link"
                    if info.file_size > 4096:
                        raise Refuse(f"{label}: member {ascii(info.filename)}: a link with a target of {info.file_size} bytes")
                    try:
                        target = zf.read(info).decode("utf-8", "replace")
                    except (
                        zipfile.BadZipFile,
                        zlib.error,
                        lzma.LZMAError,
                        EOFError,
                        OSError,
                        NotImplementedError,
                        RuntimeError,
                    ) as e:
                        # OSError: a corrupt bzip2 stream ("Invalid data stream").
                        raise Refuse(
                            f"{label}: member {ascii(info.filename)}: cannot be read "
                            f"(corrupt, encrypted or of an unsupported compression method): {e}"
                        )
                elif info.is_dir() or fmt == stat.S_IFDIR:
                    kind = "dir"
                elif fmt in (0, stat.S_IFREG):
                    kind = "file"
                else:
                    kind = "special"
                yield info.filename, kind, mode, target, (lambda info=info: zf.open(info))
    except (zipfile.BadZipFile, zlib.error, lzma.LZMAError, EOFError, OSError, NotImplementedError, RuntimeError) as e:
        raise Refuse(f"{label}: cannot be read as a zip archive: {e}")


def fold(name):
    """The key by which two names are the same on a file system that folds
    case or normalises Unicode (macOS, Windows): NFC, then case-folded."""
    return unicodedata.normalize("NFC", name).casefold()


def resolve_link(rel, links, kinds, below, what):
    """Follows the symbolic link member `rel` through the members of the
    archive (no file system is read). Component by component: `.` is skipped,
    `..` goes up (above the root of the tree is refused, and so is a `..`
    after a component that is not a directory of the archive), a name that is a
    link member is followed in turn, and a file followed by more components
    is refused. The links followed are counted as the kernel counts them, one
    counter for the whole lookup of `rel` (`rel` itself is the first link),
    and the lookup is refused at more than MAX_LINK_DEPTH: a loop ends there,
    and so does a farm of directory links that would need 2^n steps. Returns
    the path that it ends at (a tuple of components: a file, a directory or
    nothing at all), the link members that it went through, and the
    directories that the walk stood in (the unpacking creates them, so that
    the tree on the disk resolves as the archive does)."""
    via = set()
    dirs = set()
    followed = [1]  # `rel` itself

    def walk(start, parts):
        cur = list(start)
        for i, p in enumerate(parts):
            if p in ("", "."):
                continue
            if p == "..":
                if not cur:
                    raise Refuse(f"{what}: a symbolic link that goes through .. above the root of the tree")
                here = "/".join(cur)
                if kinds.get(here) != "dir" and here not in below:
                    raise Refuse(
                        f"{what}: a symbolic link that goes through .. after {ascii(here)}, "
                        "which is not a directory in the archive"
                    )
                cur.pop()
                continue
            cur.append(p)
            key = "/".join(cur)
            if key in links:
                followed[0] += 1
                if followed[0] > MAX_LINK_DEPTH:
                    raise Refuse(
                        f"{what}: a symbolic link in a loop, or one that follows more than {MAX_LINK_DEPTH} links"
                    )
                via.add(key)
                cur.pop()
                cur = list(walk(cur, links[key].split("/")))
                continue
            rest = parts[i + 1 :]
            kind = kinds.get(key)
            if rest:
                if kind == "file":
                    raise Refuse(f"{what}: a symbolic link through the file {ascii(key)}, which is followed by {ascii('/'.join(rest))}")
                if kind is None and key not in below:
                    raise Refuse(f"{what}: a symbolic link through {ascii(key)}, which is not in the archive")
            if kind == "dir" or key in below:
                dirs.add(key)
        return tuple(cur)

    final = walk(rel.split("/")[:-1], links[rel].split("/"))
    return final, via, dirs


# What reading a member's data can raise: a corrupt member (zip CRC,
# deflate, LZMA, a bzip2 stream, which raises OSError "Invalid data stream",
# xz), and a member that Python does not read (encrypted, an unknown method).
READ_CORRUPT = (zipfile.BadZipFile, zlib.error, lzma.LZMAError, EOFError, tarfile.TarError, OSError)
READ_UNSUPPORTED = (NotImplementedError, RuntimeError)


def read_refusal(what, e):
    if isinstance(e, READ_UNSUPPORTED):
        return Refuse(f"{what}: cannot be read (encrypted or of an unsupported compression method): {e}")
    return Refuse(f"{what}: cannot be read (the archive is corrupt): {e}")


def copy_member(opener, out, what):
    """Copies the data of one member to `out`, keeping a read error ("cannot
    be read") apart from a write error ("cannot be written"): both raise
    OSError for some causes (a corrupt bzip2 stream, a full disk)."""
    try:
        src = opener()
    except READ_CORRUPT + READ_UNSUPPORTED as e:
        raise read_refusal(what, e)
    with src:
        try:
            dst = open(out, "wb")
        except OSError as e:
            raise Refuse(f"{what}: cannot be written: {e}")
        # Every read error becomes a Refuse inside, so an OSError that leaves
        # this block (a write, or the flush when the file is closed) is the disk's.
        try:
            with dst:
                while True:
                    try:
                        b = src.read(1 << 20)
                    except READ_CORRUPT + READ_UNSUPPORTED as e:
                        raise read_refusal(what, e)
                    if not b:
                        break
                    dst.write(b)
        except OSError as e:
            raise Refuse(f"{what}: cannot be written: {e}")


def unpack(archive, label, dest, wanted, dir_links=False):
    """Unpacks the members of `archive` (a tar.xz or a zip) for which
    `wanted(relative path)` is true, below `dest`, after the top directory
    that all members share. Refuses, naming `label` and the member: an
    absolute name or one with a .. component, a hard link, a device, a fifo or
    another special member, a symbolic link whose target is absolute or leaves
    the tree by its text, a name that an earlier member has (also one that
    differs only in case or Unicode normalisation: `fold`), a member that is
    below a symbolic link or a file, and a second top directory.

    Two passes. The first reads the list of members and checks them all. Then
    every symbolic link that will be written is resolved through the members
    (`resolve_link`), before anything is written: a chain that leaves the tree
    is refused, and so is a loop, a link through a file and a link whose
    target is not in the archive. The links it goes through, the file it
    ends at and the directories it walks through are written (created) with
    it. The second pass writes exactly that set. After writing, every link is
    checked once more on the disk (strict: it must exist, and be inside the
    tree). A corrupt member is refused naming the member: "cannot be read"
    when its data cannot be read, "cannot be written" when the disk refuses
    it. A wanted link that ends at a directory is refused, unless
    `dir_links` is true (the Open SDK's `Versions/Current -> A`): the
    directory is then created with the others, but a directory with no member
    below it is still refused (it would dangle in an archive, which holds no
    empty directory)."""
    members = zip_members if archive.endswith(".zip") else tar_members
    top = None
    kinds = {}
    links = {}
    below = set()
    spelled = {}
    for raw, kind, mode, target, opener in members(archive, label):
        what = f"{label}: member {ascii(raw)}"
        if kind == "hardlink":
            raise Refuse(f"{what}: is a hard link")
        if kind == "special":
            raise Refuse(f"{what}: is a device, a fifo or another special member")
        parts, why = norm_parts(raw)
        if why:
            raise Refuse(f"{what}: {why}")
        if not parts:
            continue
        if top is None:
            top = parts[0]
        if parts[0] != top:
            raise Refuse(f"{what}: is not below the one top directory {ascii(top)}")
        rel_parts = parts[1:]
        if not rel_parts:
            if kind != "dir":
                raise Refuse(f"{what}: is the top directory, but not a directory")
            continue
        rel = "/".join(rel_parts)
        if rel in kinds:
            raise Refuse(f"{what}: is a duplicate name")
        for i in range(1, len(rel_parts)):
            a = "/".join(rel_parts[:i])
            if kinds.get(a) in ("file", "link"):
                raise Refuse(f"{what}: is below {ascii(a)}, which is not a directory")
            below.add(a)
        if rel in below and kind != "dir":
            raise Refuse(f"{what}: is a {kind}, but an earlier member is below it")
        for i in range(1, len(rel_parts) + 1):
            a = "/".join(rel_parts[:i])
            first = spelled.setdefault(fold(a), a)
            if first != a:
                raise Refuse(
                    f"{what}: has a name that differs from {ascii(first)} only in case or Unicode normalisation"
                )
        kinds[rel] = kind
        if kind == "link":
            if target == "" or "\0" in target or "\\" in target or target.startswith("/"):
                raise Refuse(f"{what}: is a symbolic link to {ascii(target)}, which is empty or absolute")
            res = posixpath.normpath(posixpath.join(posixpath.dirname(rel), target))
            if res == ".." or res.startswith("../"):
                raise Refuse(f"{what}: is a symbolic link to {ascii(target)}, which leaves the tree")
            links[rel] = target
    if top is None:
        raise Refuse(f"{label}: the archive is empty")

    # What is written: the wanted files and links, the links that a wanted
    # link goes through, and the file that it ends at.
    need = {rel for rel, kind in kinds.items() if kind in ("file", "link") and wanted(rel)}
    need_dirs = set()
    for rel in sorted(need):
        if kinds[rel] != "link":
            continue
        what = f"{label}: member {ascii(rel)}"
        final, via, dirs = resolve_link(rel, links, kinds, below, what)
        end = "/".join(final)
        end_kind = "dir" if end == "" or end in below else kinds.get(end)
        if end_kind is None:
            raise Refuse(f"{what}: is a symbolic link to {ascii(links[rel])}, whose target is not in the archive")
        need |= via
        need_dirs |= dirs
        if end_kind == "dir":
            if not dir_links:
                raise Refuse(f"{what}: is a symbolic link to {ascii(links[rel])}, which is a directory")
            if end and end not in below:
                raise Refuse(
                    f"{what}: is a symbolic link to {ascii(links[rel])}, a directory with no member below it"
                    " (it would dangle in the archive, which holds no empty directory)"
                )
            if end:
                need_dirs.add(end)
            continue
        need.add(end)

    ex = Extracted(dest, label, top)
    os.makedirs(dest, exist_ok=True)
    # The directories that the resolution walks through, so that the tree on
    # the disk resolves as the archive does (a link to a directory member
    # that holds nothing that is written, and a `..` after it).
    for d in sorted(need_dirs):
        try:
            os.makedirs(os.path.join(dest, *d.split("/")), exist_ok=True)
        except OSError as e:
            raise Refuse(f"{label}: directory {ascii(d)}: cannot be created: {e}")
    for raw, kind, mode, target, opener in members(archive, label):
        parts, _ = norm_parts(raw)
        if not parts or len(parts) < 2:
            continue
        rel = "/".join(parts[1:])
        if rel not in need or kinds.get(rel) != kind:
            continue
        out = os.path.join(dest, *parts[1:])
        what = f"{label}: member {ascii(raw)}"
        try:
            os.makedirs(os.path.dirname(out), exist_ok=True)
            if kind == "link":
                os.symlink(target, out)
        except OSError as e:
            raise Refuse(f"{what}: cannot be written: {e}")
        if kind != "link":
            copy_member(opener, out, what)
            try:
                os.chmod(out, 0o755 if mode & 0o111 else 0o644)
            except OSError as e:
                raise Refuse(f"{what}: cannot be written: {e}")
        if kind == "link":
            ex.links[rel] = target
        else:
            ex.files[rel] = out

    # Defence in depth: on the disk, every link ends inside the tree, and
    # what it ends at exists (strict: a link that dangles is refused here,
    # naming the member, not later by a script that reads it).
    real_dest = os.path.realpath(dest)
    for rel in ex.links:
        try:
            real = os.path.realpath(os.path.join(dest, rel), strict=True)
        except OSError as e:
            raise Refuse(f"{label}: member {ascii(rel)}: the link written does not resolve on the disk: {e}")
        if os.path.commonpath([real, real_dest]) != real_dest:
            raise Refuse(f"{label}: member {ascii(rel)}: the link written resolves to {ascii(real)}, outside the tree")
    return ex


# ------------------------------------------------------------------- the tree


class Tree:
    """The entries of one archive, by path below the top directory."""

    def __init__(self):
        self.nodes = {}
        self.spelled = {}
        # The paths of the files taken from a pinned llvm-mingw release: the
        # external list (--external-out).
        self.pinned = set()

    def _spell(self, path):
        """One spelling for every name that `fold` makes the same."""
        first = self.spelled.setdefault(fold(path), path)
        if first != path:
            raise Refuse(
                f"the archive would hold {ascii(path)} and {ascii(first)}, which differ only in case or Unicode normalisation"
            )

    def _parents(self, rel):
        parts = rel.split("/")[:-1]
        for i in range(1, len(parts) + 1):
            d = "/".join(parts[:i])
            self._spell(d)
            if d in self.nodes and self.nodes[d][0] != "dir":
                raise Refuse(f"the archive would hold {d} as a file and as a directory")
            self.nodes.setdefault(d, ("dir",))

    def _add(self, rel, node):
        if rel in self.nodes:
            raise Refuse(f"two sources for {rel} in one archive")
        self._parents(rel)
        self._spell(rel)
        self.nodes[rel] = node

    def add_file(self, rel, src, mode, pinned=False):
        self._add(rel, ("file", src, mode))
        if pinned:
            self.pinned.add(rel)

    def add_link(self, rel, target):
        self._add(rel, ("link", target))

    def files(self):
        return sorted(r for r, n in self.nodes.items() if n[0] == "file")


def file_mode(path):
    return 0o755 if os.stat(path).st_mode & 0o111 else 0o644


def walk_files(base):
    """Relative paths of the regular files below `base`, sorted."""
    out = []
    for dirpath, dirnames, filenames in os.walk(base, followlinks=False):
        dirnames.sort()
        for f in sorted(filenames):
            out.append(os.path.relpath(os.path.join(dirpath, f), base).replace(os.sep, "/"))
    return sorted(out)


# ---------------------------------------------------------------- the writing


class HashingReader:
    """A file read through `read`, with the SHA-256 of what was read: the
    hash of the bytes that go into the archive, taken as they go in."""

    def __init__(self, f):
        self.f = f
        self.h = hashlib.sha256()

    def read(self, n=-1):
        b = self.f.read(n)
        self.h.update(b)
        return b


def write_tar_xz(tree, top, path, epoch):
    """Entries sorted by name, time `epoch`, owner and group 0 with no names,
    modes 0755 (directories, executables, links) and 0644; PAX format; xz at
    preset 6 with CRC64, single-threaded: the same input gives the same
    bytes. Returns {path below the top: the SHA-256 of the bytes written} of
    the regular files."""
    entries = [(top, ("dir",))] + [(f"{top}/{r}", n) for r, n in tree.nodes.items()]
    entries.sort(key=lambda e: e[0])
    hashes = {}
    with lzma.LZMAFile(path, "wb", format=lzma.FORMAT_XZ, check=lzma.CHECK_CRC64, preset=6) as xz:
        with tarfile.open(fileobj=xz, mode="w", format=tarfile.PAX_FORMAT) as tf:
            for name, node in entries:
                ti = tarfile.TarInfo(name)
                ti.mtime = epoch
                ti.uid = ti.gid = 0
                ti.uname = ti.gname = ""
                if node[0] == "dir":
                    ti.type = tarfile.DIRTYPE
                    ti.mode = 0o755
                    tf.addfile(ti)
                elif node[0] == "link":
                    ti.type = tarfile.SYMTYPE
                    ti.mode = 0o755
                    ti.linkname = node[1]
                    tf.addfile(ti)
                else:
                    ti.type = tarfile.REGTYPE
                    ti.mode = node[2]
                    ti.size = os.path.getsize(node[1])
                    with open(node[1], "rb") as f:
                        reader = HashingReader(f)
                        tf.addfile(ti, reader)
                    hashes[name[len(top) + 1 :]] = reader.h.hexdigest()
    return hashes


def write_zip(tree, top, path, epoch):
    """Entries sorted by name, time `epoch` (UTC), Unix modes in the external
    attributes (0755 and 0644), deflate at level 9. A zip has no links.
    Returns {path below the top: the SHA-256 of the bytes written} of the
    regular files."""
    entries = [(top, ("dir",))] + [(f"{top}/{r}", n) for r, n in tree.nodes.items()]
    entries.sort(key=lambda e: e[0])
    when = time.gmtime(epoch)[:6]
    hashes = {}
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
        for name, node in entries:
            if node[0] == "link":
                raise Refuse(f"{name}: a zip archive has no symbolic links")
            if node[0] == "dir":
                zi = zipfile.ZipInfo(name + "/", when)
                zi.create_system = 3
                zi.external_attr = ((stat.S_IFDIR | 0o755) << 16) | 0x10
                zi.compress_type = zipfile.ZIP_STORED
                zf.writestr(zi, b"")
            else:
                zi = zipfile.ZipInfo(name, when)
                zi.create_system = 3
                zi.external_attr = (stat.S_IFREG | node[2]) << 16
                zi.compress_type = zipfile.ZIP_DEFLATED
                with open(node[1], "rb") as f:
                    data = f.read()
                zf.writestr(zi, data, zipfile.ZIP_DEFLATED, 9)
                hashes[name[len(top) + 1 :]] = hashlib.sha256(data).hexdigest()
    return hashes


# ------------------------------------------------------------- the assembling


def verify_section(ex, section, label):
    """The files and links of the list are in the unpacked release."""
    for p in section["tool"] + section["lib"] + section["builtins"]:
        if p not in ex.files:
            raise Refuse(f"{label}: {p} is not a file of the release (dist/llvm-tools.txt names it)")
    for p, target in section["link"]:
        if ex.links.get(p) != target:
            raise Refuse(f"{label}: {p} is not a symbolic link to {target} (dist/llvm-tools.txt says it is)")
    for p, _ in section["made-link"]:
        if p in ex.files or p in ex.links:
            raise Refuse(f"{label}: {p} is in the release, but dist/llvm-tools.txt says it is made here")


def wanted_paths(section):
    want = set()
    for p in section["tool"] + section["lib"] + section["builtins"]:
        want.add(p)
    for p, _ in section["link"] + section["made-link"]:
        want.add(p)
    return want


def add_llvm(tree, ex, section, builtins_from=None):
    """libexec/llvm/...: the files as copies, the links of the release and the
    links that are made here. The builtins come from `builtins_from` (the
    Linux release, for the Windows archive) when it is given."""
    for p in section["tool"] + section["lib"]:
        tree.add_file(f"{LLVM_DIR}/{p}", ex.files[p], 0o755, pinned=True)
    for p in section["builtins"]:
        src = (builtins_from or ex).files[p]
        tree.add_file(f"{LLVM_DIR}/{p}", src, 0o644, pinned=True)
    for p, target in section["link"] + section["made-link"]:
        d = posixpath.dirname(p)
        dest = posixpath.join(d, target) if d else target
        if dest not in section["tool"] and dest not in ex.files:
            raise Refuse(f"{LIST_FILE}: the link {p} points to {target}, which is not a listed file")
        tree.add_link(f"{LLVM_DIR}/{p}", target)


def layout_sysroot_list():
    """The files of the mingw sysroot, as paths below the release's top
    directory, from `build-mingw-layout.sh --print-lists` (the one place that
    has the list)."""
    try:
        r = subprocess.run(
            ["bash", os.path.join(ROOT, "scripts", "build-mingw-layout.sh"), "--print-lists"],
            capture_output=True,
            text=True,
            errors="replace",
            timeout=60,
        )
    except (OSError, subprocess.SubprocessError) as e:
        raise Refuse(f"build-mingw-layout.sh --print-lists cannot be run: {e}")
    if r.returncode != 0:
        raise Refuse("build-mingw-layout.sh --print-lists failed: " + " ".join(r.stderr.split())[-300:])
    files = None
    for line in r.stdout.split("\n"):
        if line.startswith("sysroot="):
            files = line[len("sysroot=") :].split()
    if not files:
        raise Refuse("build-mingw-layout.sh --print-lists has no sysroot= line")
    for f in files:
        if f.startswith("/") or any(c in ("", ".", "..") for c in f.split("/")):
            raise Refuse(f"build-mingw-layout.sh --print-lists: {ascii(f)} is not a plain relative path")
    return set(files)


def make_sysroot(ex, work):
    """scripts/build-mingw-layout.sh --sysroot-only on the unpacked Linux
    llvm-mingw: the code that removes the Cephes members and checks what
    changed is that script's. Returns the directory that holds
    lib/cirka/sysroot."""
    out = os.path.join(work, "sysroot")
    env = dict(os.environ)
    env["LLVM_MINGW"] = ex.root
    env.pop("CIRKA_BIN", None)
    env.pop("RT_MSVC", None)
    r = subprocess.run(
        ["bash", os.path.join(ROOT, "scripts", "build-mingw-layout.sh"), "--sysroot-only", out],
        capture_output=True,
        text=True,
        errors="replace",
        env=env,
    )
    if r.returncode != 0:
        tail = " ".join((r.stderr or r.stdout).split())[-600:]
        raise Refuse(f"build-mingw-layout.sh --sysroot-only failed: {tail}")
    return out


# ------------------------------------------------------------------------- z3


def unpack_z3(path, label, dest):
    """One z3 zip of [z3-4.8.16]: one top directory (`unpack`), exactly one
    bin/z3 and one LICENSE.txt in the top directory, both regular files.
    Only those two members are written. Returns the Extracted."""
    found = {Z3_BIN: [], Z3_LICENCE: []}
    for raw, kind, _mode, _target, _opener in zip_members(path, label):
        parts, why = norm_parts(raw)
        if why or len(parts) < 2:
            continue  # refused by `unpack` below, naming the member
        rel = "/".join(parts[1:])
        if rel in found:
            found[rel].append(kind)
    for rel, where in ((Z3_BIN, "below the top directory"), (Z3_LICENCE, "in the top directory")):
        kinds = found[rel]
        if len(kinds) != 1:
            raise Refuse(f"{label}: {len(kinds)} members are {rel} {where}; a z3 zip has exactly one")
        if kinds[0] != "file":
            raise Refuse(f"{label}: {rel} is a {kinds[0]}, not a regular file")
    want = set(found)
    ex = unpack(path, label, dest, lambda rel: rel in want)
    if sorted(ex.files) != sorted(want) or ex.links:
        raise Refuse(f"{label}: the unpacking wrote {sorted(ex.files) + sorted(ex.links)}, not {sorted(want)}")
    return ex


def resolve_lipo(args):
    """--lipo, or the first of LIPO_DEFAULTS on PATH (the last one when none
    is). Prints the path and the first line of its --version that holds
    "version" in any case, or its first line when none does (the real
    llvm-lipo prints its name alone on line 1 and `LLVM version 23...` on a
    later one; the image's llvm-lipo is the one input of the archives that is
    not pinned)."""
    if args.lipo is None:
        args.lipo = next((n for n in LIPO_DEFAULTS if shutil.which(n)), LIPO_DEFAULTS[-1])
    try:
        r = subprocess.run(
            [args.lipo, "--version"], capture_output=True, text=True, errors="replace", timeout=60
        )
    except (OSError, subprocess.SubprocessError) as e:
        raise Usage(f"--lipo {args.lipo}: cannot be run: {e}")
    lines = [l.strip() for l in (r.stdout or r.stderr).split("\n") if l.strip()]
    if r.returncode != 0 or not lines:
        raise Usage(f"--lipo {args.lipo}: `--version` failed (exit {r.returncode})")
    where = shutil.which(args.lipo) or args.lipo
    line = next((l for l in lines if "version" in l.lower()), lines[0])
    note(f"llvm-lipo: {where}: {line}")


def run_lipo(lipo, argv, what):
    try:
        r = subprocess.run([lipo] + argv, capture_output=True, text=True, errors="replace", timeout=600)
    except (OSError, subprocess.SubprocessError) as e:
        raise Refuse(f"{lipo} {what}: cannot be run: {e}")
    if r.returncode != 0:
        tail = " ".join((r.stderr or r.stdout).split())[-300:]
        raise Refuse(f"{lipo} {what} failed (exit {r.returncode}): {tail}")
    return r.stdout


def load_checker():
    """scripts/check-cross-artifacts.py (R5b2's checks of Mach-O files),
    loaded by its path; no bytecode is written next to it."""
    spec = importlib.util.spec_from_file_location(
        "check_cross_artifacts", os.path.join(ROOT, "scripts", "check-cross-artifacts.py")
    )
    mod = importlib.util.module_from_spec(spec)
    keep = sys.dont_write_bytecode
    sys.dont_write_bytecode = True
    try:
        spec.loader.exec_module(mod)
    finally:
        sys.dont_write_bytecode = keep
    return mod


def check_z3_slice(checker, arch, name, path):
    """The bin/z3 of the macOS zip `name` for `arch`: one thin Mach-O file of
    that architecture. An arm64 one must carry a code signature that matches
    its pages (macOS kills an arm64 program without one): the checks of
    `checker` on the signature, and only those (its import rules are for our
    compiler; z3 links libc++). Returns the line for the log."""
    cpu = {"x86_64": checker.CPU_X86_64, "arm64": checker.CPU_ARM64}[arch]
    what = f"{name}: {Z3_BIN}"
    try:
        with open(path, "rb") as f:
            data = f.read()
    except OSError as e:
        raise Refuse(f"{what}: cannot be read: {e}")
    try:
        entries = checker.macho_entries(data)
        names = [checker.CPU_NAMES.get(c, hex(c)) for c, _, _ in entries]
        if len(entries) != 1:
            raise Refuse(f"{what}: holds {len(entries)} slices ({', '.join(names)}), not one thin {arch} slice")
        if entries[0][0] != cpu:
            raise Refuse(f"{what}: is for cpu {names[0]}, not {arch}")
        if entries[0][1] != 0:
            raise Refuse(f"{what}: is a fat file with one {arch} slice, not a thin file")
        if arch != "arm64":
            return f"{what}: one thin {arch} slice"
        signature = checker.macho_slice(data, 0)[2]
        if signature is None:
            raise Refuse(f"{what}: the arm64 slice has no code signature (macOS kills an unsigned arm64 program)")
        return f"{what}: {checker.code_signature_note(data, signature, 'arm64')}"
    except checker.Bad as e:
        raise Refuse(f"{what}: {e}")


def make_universal_z3(lipo, zips, work):
    """The universal libexec/z3 of the macOS archive: `lipo -create` of the
    two zips' bin/z3, checked with -archs (exactly x86_64 and arm64) and
    -thin (each slice is its zip's bin/z3, byte for byte). Before that, each
    bin/z3 is checked as one thin slice of its architecture, the arm64 one
    with a code signature that matches it (`check_z3_slice`). `zips` maps the
    architecture to (the zip's file name, its Extracted). Returns the path."""
    checker = load_checker()
    for arch, (name, ex) in zips.items():
        note(check_z3_slice(checker, arch, name, ex.files[Z3_BIN]))
    out = os.path.join(work, "z3-universal", "z3")
    os.makedirs(os.path.dirname(out))
    inputs = [zips[a][1].files[Z3_BIN] for a in Z3_MACOS]
    run_lipo(lipo, ["-create"] + inputs + ["-output", out], "-create")
    archs = run_lipo(lipo, [out, "-archs"], "-archs").split()
    if sorted(archs) != sorted(Z3_MACOS):
        raise Refuse(
            f"the universal z3: {lipo} -archs says {ascii(' '.join(archs))}, not exactly {' and '.join(Z3_MACOS)}"
        )
    for arch, (name, ex) in zips.items():
        thin = os.path.join(work, "z3-universal", f"thin-{arch}")
        run_lipo(lipo, [out, "-thin", arch, "-output", thin], f"-thin {arch}")
        mine = sha256_file(thin)
        theirs = sha256_file(ex.files[Z3_BIN])
        if mine != theirs:
            raise Refuse(
                f"the universal z3: the {arch} slice (sha256 {mine[0]}, {mine[1]} bytes) is not "
                f"{Z3_BIN} of {name} (sha256 {theirs[0]}, {theirs[1]} bytes)"
            )
    return out


# ------------------------------------------------------------------ Open SDK


def read_sdk_lists(files_path, links_path):
    """--open-sdk-files (`<sha256>  ./<path>` per line) and
    --open-sdk-symlinks (`./<path> -> <target>`): ({path: sha256},
    {path: target}), the paths without the leading `./`."""
    out = []
    for path, rx, sha_first in (
        (files_path, re.compile(r"([0-9a-f]{64})  \./(.+)"), True),
        (links_path, re.compile(r"\./(.+?) -> (.+)"), False),
    ):
        try:
            text = open(path, "rb").read().decode("utf-8")
        except (OSError, UnicodeDecodeError) as e:
            raise Usage(f"{path}: cannot be read: {e}")
        entries = {}
        lines = text.split("\n")
        if lines and lines[-1] == "":
            lines.pop()
        for i, line in enumerate(lines, 1):
            m = whole(rx, line)
            if not m:
                raise Usage(f"{path} line {i}: not a line of the list")
            if not sha_first and line.count(" -> ") > 1:
                raise Usage(f"{path} line {i}: more than one ' -> ' (the target is not clear)")
            rel, value = (m.group(2), m.group(1)) if sha_first else (m.group(1), m.group(2))
            if rel in entries:
                raise Usage(f"{path} line {i}: {ascii('./' + rel)} is listed twice")
            entries[rel] = value
        out.append(entries)
    return out[0], out[1]


def check_open_sdk(ex, label, files, links, lists):
    """The unpacked Open SDK is exactly the tree of the two lists: the same
    regular files with the same SHA-256, the same links with the same
    targets. A difference fails with the counts and the first MAX_DIFFS."""
    got = {rel: sha256_file(p)[0] for rel, p in ex.files.items()}
    diffs = []
    counts = {}

    def add(kind, rel, text=""):
        counts[kind] = counts.get(kind, 0) + 1
        diffs.append((rel, f"{kind} {ascii('./' + rel)}{text}"))

    for rel in sorted(set(files) | set(got)):
        if rel not in got:
            add("missing file", rel)
        elif rel not in files:
            add("extra file", rel)
        elif got[rel] != files[rel]:
            add("changed file", rel, f" (sha256 {got[rel]}, the list says {files[rel]})")
    for rel in sorted(set(links) | set(ex.links)):
        if rel not in ex.links:
            add("missing link", rel)
        elif rel not in links:
            add("extra link", rel, f" (to {ascii(ex.links[rel])})")
        elif ex.links[rel] != links[rel]:
            add("changed link", rel, f" (to {ascii(ex.links[rel])}, the list says {ascii(links[rel])})")
    if diffs:
        diffs.sort()
        summary = "; ".join(
            f"{what}s: " + ", ".join(f"{counts.get(f'{k} {what}', 0)} {k}" for k in ("missing", "extra", "changed"))
            for what in ("file", "link")
        )
        first = "; ".join(t for _, t in diffs[:MAX_DIFFS])
        raise Refuse(
            f"{label}: the tree is not the one of {lists} "
            f"({len(diffs)} difference{'' if len(diffs) == 1 else 's'}: {summary}); "
            f"the first {min(len(diffs), MAX_DIFFS)}: {first}"
        )


def assemble(name, ctx):
    spec = ARCHIVES[name]
    tree = Tree()
    own_rels = ctx["rels"][name]
    for rel in own_rels:
        src = os.path.join(ctx["products"], name, rel)
        # The Windows z3 of the products (R6) is an executable: 0755 as the others.
        tree.add_file(rel, src, 0o755 if rel == WINDOWS_Z3 else file_mode(src))
    for t in spec["triples"]:
        owner = RUNTIMES[t][0]
        if owner == name:
            continue
        for rel in ctx["rels"][owner]:
            if rel.startswith(f"lib/cirka/rt/{t}/"):
                src = os.path.join(ctx["products"], owner, rel)
                tree.add_file(rel, src, file_mode(src))
    got = {r for r in tree.files() if r.startswith("lib/cirka/rt/")}
    if got != rt_expected(spec["triples"]):
        raise Refuse(f"{name}: the runtimes of the archive are not the set of 23 8.3")
    host = ctx["unpacked"][spec["host"]]
    # The Windows archive takes the builtins from the Linux release, as it
    # takes the sysroot (the bytes that the mingw form was tested with, 23 8.3).
    linux = ctx["unpacked"]["linux-x86_64"] if spec["host"] != "linux-x86_64" and spec["sysroot"] else None
    section = ctx["lists"][spec["host"]]
    from_release = [f"{LLVM_DIR}/{p}" for p in section["tool"] + section["lib"] + section["builtins"]]
    base = None
    if spec["sysroot"]:
        base = os.path.join(ctx["sysroot"], "lib", "cirka", "sysroot")
        from_release += [f"lib/cirka/sysroot/{rel}" for rel in walk_files(base)]
    # The products are in the tree already: a path of the pinned release that
    # they hold too would make the external list unclear.
    for rel in from_release:
        if rel in tree.nodes:
            raise Refuse(
                f"{name}: {rel} comes from the pinned llvm-mingw release and from the products: "
                "the external list (--external-out) cannot tell which"
            )
    add_llvm(tree, host, section, linux)
    if spec["sysroot"]:
        for rel in walk_files(base):
            src = os.path.join(base, rel)
            tree.add_file(f"lib/cirka/sysroot/{rel}", src, file_mode(src), pinned=True)
    if spec["licences"]:
        src_dir = os.path.join(ROOT, *LICENCE_SRC.split("/"))
        files = walk_files(src_dir) if os.path.isdir(src_dir) else []
        if not files:
            raise Refuse(f"{LICENCE_SRC} has no file")
        for rel in files:
            tree.add_file(f"{LICENCE_DST}/{rel}", os.path.join(src_dir, rel), 0o644)
    if spec["z3"]:
        z3, licence = ctx["z3"][spec["z3"]]
        tree.add_file(Z3_DST, z3, 0o755)
        tree.add_file(Z3_LICENCE_DST, licence, 0o644)
    if spec["open_sdk"]:
        sdk = ctx["sdk"]
        base = f"{SDK_DIR}/{sdk.top}"
        for rel in sorted(sdk.files):
            tree.add_file(f"{base}/{rel}", sdk.files[rel], file_mode(sdk.files[rel]))
        for rel in sorted(sdk.links):
            tree.add_link(f"{base}/{rel}", sdk.links[rel])
        add_open_sdk_licences(tree, sdk)
    # 8. The licence texts of cirka and of LLVM, README.txt and the examples.
    for f in CIRKA_LICENCES:
        tree.add_file(f"{CIRKA_LICENCE_DST}/{f}", repo_text(f), 0o644)
    for sub in spec["llvm_licences"]:
        rel = f"{sub}/LICENSE.TXT"
        tree.add_file(f"{LLVM_LICENCE_DST}/{rel}", repo_text(f"{LLVM_LICENCE_SRC}/{rel}"), 0o644)
    if spec["zig_licences"]:
        for f in ZIG_LICENCES:
            tree.add_file(f"{ZIG_LICENCE_DST}/{f}", repo_text(f"{ZIG_LICENCE_SRC}/{f}"), 0o644)
    tree.add_file(README_DST, ctx["readme"][name], 0o644)
    for rel, path in ctx["examples"]:
        tree.add_file(f"{EXAMPLES_DST}/{rel}", path, 0o644)
    return tree


# ------------------------------------------------------------ external list

EXTERNAL_HEADER = """\
# dist/external.files.sha256: the files that the archives of a Release take
# unchanged from the pinned llvm-mingw releases (dist/pins.toml [llvm-mingw]), one
# section per archive, as `sha256sum` prints them (the SHA-256, two spaces, the path
# below the archive's top directory). scripts/dist-scan.py checks each listed file
# by its hash only, and fails a listed path that the tree lacks (check 3;
# docs/design/23-distribution.md section 10.5).
#
# Made by `scripts/dist-archive.py --external-out FILE` from the bytes that it wrote
# into the archives: the tool, lib and builtins files of dist/llvm-tools.txt, and the
# files of the mingw sysroot (scripts/build-mingw-layout.sh --sysroot-only;
# the mingwex library without its 10 Cephes members). It never lists the products, the
# licence texts, README.txt, the examples, z3, the Open SDK or links.
#
# Do not edit it by hand. FEAT-0347 R7b2 commits it from the `dist-external`
# artifact of the `dist` job of a CI run (ci.yml), made from the real pinned files.
"""


def external_section(name, tree, hashes):
    """The lines of one archive's section of the external list: its pinned
    files, sorted by path (bytes), each with the hash of the bytes written.
    A pinned path that is not a regular file of the finished tree, or that
    was not written, is refused."""
    lines = []
    for rel in sorted(tree.pinned, key=lambda r: r.encode("utf-8", "surrogateescape")):
        node = tree.nodes.get(rel)
        if node is None or node[0] != "file" or rel not in hashes:
            raise Refuse(f"{name}: {rel} is in the external list, but not a regular file written into the archive")
        lines.append(f"{hashes[rel]}  {rel}")
    return lines


def external_text(systems, external):
    """The external list: the header, then one section per archive made, in
    the order of ORDER."""
    out = [EXTERNAL_HEADER]
    for s in ORDER:
        if s in systems:
            out.append(f"\n[{s}]\n")
            out.extend(line + "\n" for line in external[s])
    return "".join(out)


# ----------------------------------------------------------------------- main


def run(args):
    systems = args.systems
    prod_names = []
    for s in systems:
        for t in ARCHIVES[s]["triples"]:
            o = RUNTIMES[t][0]
            if o not in prod_names:
                prod_names.append(o)
        if s not in prod_names:
            prod_names.append(s)
    prod_names.sort(key=ORDER.index)

    # 2. The products.
    rels = {}
    for n in prod_names:
        rels[n] = check_products(os.path.join(args.products, n), n)
        check_product_runtime(n, rels[n])
        check_product_licences(n, os.path.join(args.products, n), rels[n])
        note(f"products/{n}: {len(rels[n])} files, SHA256SUMS ok")

    # The shared list and the pins.
    lists = read_tool_list(os.path.join(ROOT, *LIST_FILE.split("/")))
    try:
        with open(args.pins, "rb") as f:
            pins = tomllib.load(f)
    except (OSError, tomllib.TOMLDecodeError) as e:
        raise Usage(f"{args.pins}: cannot be read: {e}")
    hosts = []
    for s in systems:
        h = ARCHIVES[s]["host"]
        if h not in hosts:
            hosts.append(h)
        if ARCHIVES[s]["sysroot"] and "linux-x86_64" not in hosts:
            hosts.append("linux-x86_64")
    for h in hosts:
        if h not in lists:
            raise Usage(f"{LIST_FILE}: no part [{h}]")

    # 3. The pinned archives: checked by size and hash before any use (the
    # llvm-mingw releases first, then the z3 zips, then the Open SDK).
    pin_of = {h: load_pin(pins, "llvm-mingw", h, args.pins) for h in hosts}
    z3_keys = []
    if any(ARCHIVES[s]["z3"] == "linux-x86_64" for s in systems):
        z3_keys.append("linux-x86_64")
    if any(ARCHIVES[s]["z3"] == "universal" for s in systems):
        z3_keys += list(Z3_MACOS.values())
    z3_pin = {k: load_pin(pins, Z3_GROUP, k, args.pins) for k in z3_keys}
    need_sdk = any(ARCHIVES[s]["open_sdk"] for s in systems)
    sdk_pin = load_pin(pins, SDK_GROUP, SDK_KEY, args.pins) if need_sdk else None
    sdk_top = None
    sdk_lists = None
    if need_sdk:
        ver = pin_table(pins, SDK_GROUP, args.pins).get("sdk_version")
        if not isinstance(ver, str) or not whole(r"[0-9]+(\.[0-9]+)*", ver):
            raise Usage(f"{args.pins}: [{SDK_GROUP}] `sdk_version` is not a version")
        sdk_top = f"MacOSX{ver}.sdk"
        sdk_lists = read_sdk_lists(args.open_sdk_files, args.open_sdk_symlinks)
    paths = {h: fetch_pinned(pin_of[h], args.cache, args.offline) for h in hosts}
    for h in hosts:
        note(f"{pin_of[h]['file']}: size and sha256 are the pin's")
    z3_path = {k: fetch_pinned(z3_pin[k], args.cache, args.offline) for k in z3_keys}
    for k in z3_keys:
        note(f"{z3_pin[k]['file']}: size and sha256 are the pin's")
    sdk_path = None
    if need_sdk:
        sdk_path = fetch_pinned(sdk_pin, args.cache, args.offline)
        note(f"{sdk_pin['file']}: size and sha256 are the pin's")

    need_sysroot = any(ARCHIVES[s]["sysroot"] for s in systems)
    sysroot_files = layout_sysroot_list() if need_sysroot else set()
    for s in systems:
        spec = ARCHIVES[s]
        if spec["sysroot"] and spec["host"] != "linux-x86_64":
            mine = lists[spec["host"]]["builtins"]
            if mine != lists["linux-x86_64"]["builtins"]:
                raise Usage(f"{LIST_FILE}: the builtins of [{spec['host']}] and of [linux-x86_64] are not the same path")

    work = tempfile.mkdtemp(prefix="cirka-dist-archive-")
    created_out = not os.path.lexists(args.out)
    written = []
    try:
        # 4. Unpack, and check the list against the release.
        unpacked = {}
        for h in hosts:
            want = wanted_paths(lists[h])
            if h == "linux-x86_64":
                want = want | sysroot_files

            def wanted(rel, want=want):
                return rel in want

            ex = unpack(paths[h], pin_of[h]["file"], os.path.join(work, "llvm-mingw-" + h), wanted)
            verify_section(ex, lists[h], pin_of[h]["file"])
            unpacked[h] = ex
            note(f"{pin_of[h]['file']}: unpacked {len(ex.files)} files and {len(ex.links)} links")

        # The Windows zip's copy of the builtins is not used: the archive holds
        # the Linux release's. Say whether they are the same bytes.
        if "windows" in systems:
            for p in lists["windows-x86_64"]["builtins"]:
                mine = sha256_file(unpacked["windows-x86_64"].files[p])[0]
                theirs = sha256_file(unpacked["linux-x86_64"].files[p])[0]
                state = "identical" if mine == theirs else "differs"
                note(
                    f"{p}: Windows zip copy against Linux release copy: {state} "
                    "(information only; the Windows archive holds the Linux release's)"
                )

        # 5. The sysroot, made by build-mingw-layout.sh.
        sysroot = None
        if need_sysroot:
            sysroot = make_sysroot(unpacked["linux-x86_64"], work)

        # 6. z3: the Linux zip's, the universal of the two macOS zips, and the
        # Windows z3.exe of the products when there is one.
        z3_ex = {}
        for k in z3_keys:
            z3_ex[k] = unpack_z3(z3_path[k], z3_pin[k]["file"], os.path.join(work, "z3-" + k))
            note(f"{z3_pin[k]['file']}: unpacked {Z3_BIN} and {Z3_LICENCE}")
        z3 = {}
        if "linux-x86_64" in z3_ex:
            ex = z3_ex["linux-x86_64"]
            z3["linux-x86_64"] = (ex.files[Z3_BIN], ex.files[Z3_LICENCE])
        if any(ARCHIVES[s]["z3"] == "universal" for s in systems):
            zips = {a: (z3_pin[k]["file"], z3_ex[k]) for a, k in Z3_MACOS.items()}
            licences = [(name, ex.files[Z3_LICENCE]) for name, ex in zips.values()]
            (name_a, lic_a), (name_b, lic_b) = licences
            if sha256_file(lic_a) != sha256_file(lic_b):
                raise Refuse(f"the {Z3_LICENCE} of {name_a} and of {name_b} differ: the macOS archive copies one")
            universal = make_universal_z3(args.lipo, zips, work)
            note(
                f"macos: the universal {Z3_DST} holds {' and '.join(Z3_MACOS)}, each slice the "
                f"{Z3_BIN} of its zip; one {Z3_LICENCE} (the two are identical)"
            )
            z3["universal"] = (universal, lic_a)
        if "windows" in systems:
            if WINDOWS_Z3 in rels["windows"]:
                note(f"windows: {WINDOWS_Z3} from the products")
            else:
                note("windows: no z3.exe in the products")
            # Its texts (R6c): z3's licence and the note on the replacements
            # in its source, as dist-products.sh arranged them.
            texts = [r for r in rels["windows"] if r.startswith(Z3_TEXT_DIR + "/")]
            if texts:
                note(f"windows: {', '.join(texts)} from the products")

        # 7. The Open SDK: unpacked, and compared with the two lists.
        sdk = None
        if need_sdk:
            sdk = unpack(sdk_path, sdk_pin["file"], os.path.join(work, "open-sdk"), lambda rel: True, dir_links=True)
            if sdk.top != sdk_top:
                raise Refuse(f"{sdk_pin['file']}: the top directory is {ascii(sdk.top)}, not {sdk_top}")
            lists_name = f"{args.open_sdk_files} and {args.open_sdk_symlinks}"
            check_open_sdk(sdk, sdk_pin["file"], sdk_lists[0], sdk_lists[1], lists_name)
            note(
                f"{sdk_pin['file']}: {len(sdk.files)} files and {len(sdk.links)} links, "
                f"the tree of {lists_name}"
            )

        # 8. The README of each archive and the examples (the licence texts are
        # added by `assemble`).
        readme = {s: make_readme(s, args.version, work) for s in systems}
        examples = repo_files(EXAMPLES_SRC)

        ctx = {
            "products": args.products,
            "rels": rels,
            "lists": lists,
            "unpacked": unpacked,
            "sysroot": sysroot,
            "z3": z3,
            "sdk": sdk,
            "readme": readme,
            "examples": examples,
        }
        trees = {s: assemble(s, ctx) for s in systems}

        # 9. Write.
        if not os.path.isdir(args.out):
            os.mkdir(args.out)
        sums = []
        external = {}
        for s in systems:
            spec = ARCHIVES[s]
            top = f"cirka-{args.version}-{spec['suffix']}"
            fname = f"{top}.{spec['ext']}"
            path = os.path.join(args.out, fname)
            written.append(path)
            if spec["ext"] == "zip":
                hashes = write_zip(trees[s], top, path, args.epoch)
            else:
                hashes = write_tar_xz(trees[s], top, path, args.epoch)
            external[s] = external_section(s, trees[s], hashes)
            sha, size = sha256_file(path)
            with open(path + ".sha256", "w", encoding="utf-8") as f:
                f.write(f"{sha}  {fname}\n")
            written.append(path + ".sha256")
            sums.append((fname, sha))
            note(f"{fname}: {size} bytes, sha256 {sha}")
        sums.sort()
        sums_path = os.path.join(args.out, "SHA256SUMS")
        written.append(sums_path)
        with open(sums_path, "w", encoding="utf-8") as f:
            for fname, sha in sums:
                f.write(f"{sha}  {fname}\n")
        if args.external_out is not None:
            # Only a file that this run created is removed on failure: the
            # path is recorded after the exclusive open has succeeded.
            with open(args.external_out, "x", encoding="utf-8") as f:
                written.append(args.external_out)
                f.write(external_text(systems, external))
            note(
                f"the external list: {sum(len(v) for v in external.values())} files in "
                f"{len(external)} section{'' if len(external) == 1 else 's'} ({', '.join(systems)})"
            )
    except BaseException:
        for p in written:
            if os.path.lexists(p):
                os.unlink(p)
        if created_out and os.path.isdir(args.out) and not os.listdir(args.out):
            os.rmdir(args.out)
        raise
    finally:
        shutil.rmtree(work, ignore_errors=True)


def main(argv):
    try:
        args = parse_args(argv)
        check_args(args)
        if "macos" in args.systems:
            resolve_lipo(args)
        run(args)
    except Usage as e:
        print(f"{TAG}{e}", file=sys.stderr)
        return 2
    except Refuse as e:
        print(f"{TAG}{e}", file=sys.stderr)
        return 1
    except OSError as e:
        print(f"{TAG}an input or output error: {e}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
