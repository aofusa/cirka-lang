#!/usr/bin/env python3
"""The three archives of a Release (FEAT-0347, unit R5a; docs/design/
23-distribution.md sections 8.1 to 8.3). Standard library only. It is run by
scripts/dist-archive.sh, which takes the same arguments:

    scripts/dist-archive.sh --products DIR --version VER --out DIR
        [--os linux|windows|macos|all] [--pins FILE] [--cache DIR]
        [--offline] [--epoch SECONDS]

Input: products/<os>/ of scripts/dist-products.sh (each with its SHA256SUMS)
and the pinned llvm-mingw archives of dist/pins.toml ([llvm-mingw]). Output:
cirka-VER-linux-x86_64.tar.xz, cirka-VER-windows-x86_64.zip and
cirka-VER-macos-universal.tar.xz in --out, each with a NAME.sha256 and one
SHA256SUMS over the archives. z3, the Open SDK and the licence texts other
than mingw-w64's are not here (R5b, R7).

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
  6. Writes the archives (deterministic: see `write_tar_xz`, `write_zip`).

Exit codes: 0 done; 1 a check failed (the message names the file and, where
there are two, both values); 2 a wrong argument or an unreadable input.
"""

import argparse
import hashlib
import http.client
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
    },
    "windows": {
        "suffix": "windows-x86_64",
        "ext": "zip",
        "host": "windows-x86_64",
        "triples": [MSVC_RT],
        "sysroot": True,
        "licences": True,
        "exe": "bin/cirka.exe",
    },
    "macos": {
        "suffix": "macos-universal",
        "ext": "tar.xz",
        "host": "macos-universal",
        "triples": [ARM_RT, X86_RT],
        "sysroot": False,
        "licences": False,
        "exe": "bin/cirka",
    },
}
ORDER = ["linux", "windows", "macos"]

MAX_LINK_DEPTH = 40
LLVM_DIR = "libexec/llvm"
LICENCE_SRC = "dist/licenses/mingw-w64"
LICENCE_DST = "share/licenses/mingw-w64"
LIST_FILE = "dist/llvm-tools.txt"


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
    for name in ("products", "out", "pins", "cache"):
        if getattr(args, name) == "":
            raise Usage(f"--{name} needs a path, and is empty")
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


# --------------------------------------------------------------------- pins


def load_pin(pins, group, key, path):
    try:
        e = pins[group][key]
    except (KeyError, TypeError):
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
    def __init__(self, root, label):
        self.root = root
        self.label = label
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


def unpack(archive, label, dest, wanted):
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
    it."""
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
        if end_kind == "dir":
            raise Refuse(f"{what}: is a symbolic link to {ascii(links[rel])}, which is a directory")
        need |= via
        need.add(end)
        need_dirs |= dirs

    ex = Extracted(dest, label)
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

    def add_file(self, rel, src, mode):
        self._add(rel, ("file", src, mode))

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


def write_tar_xz(tree, top, path, epoch):
    """Entries sorted by name, time `epoch`, owner and group 0 with no names,
    modes 0755 (directories, executables, links) and 0644; PAX format; xz at
    preset 6 with CRC64, single-threaded: the same input gives the same
    bytes."""
    entries = [(top, ("dir",))] + [(f"{top}/{r}", n) for r, n in tree.nodes.items()]
    entries.sort(key=lambda e: e[0])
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
                        tf.addfile(ti, f)


def write_zip(tree, top, path, epoch):
    """Entries sorted by name, time `epoch` (UTC), Unix modes in the external
    attributes (0755 and 0644), deflate at level 9. A zip has no links."""
    entries = [(top, ("dir",))] + [(f"{top}/{r}", n) for r, n in tree.nodes.items()]
    entries.sort(key=lambda e: e[0])
    when = time.gmtime(epoch)[:6]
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
                    zf.writestr(zi, f.read(), zipfile.ZIP_DEFLATED, 9)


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
        tree.add_file(f"{LLVM_DIR}/{p}", ex.files[p], 0o755)
    for p in section["builtins"]:
        src = (builtins_from or ex).files[p]
        tree.add_file(f"{LLVM_DIR}/{p}", src, 0o644)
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


def assemble(name, ctx):
    spec = ARCHIVES[name]
    tree = Tree()
    own_rels = ctx["rels"][name]
    for rel in own_rels:
        src = os.path.join(ctx["products"], name, rel)
        tree.add_file(rel, src, file_mode(src))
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
    add_llvm(tree, host, ctx["lists"][spec["host"]], linux)
    if spec["sysroot"]:
        base = os.path.join(ctx["sysroot"], "lib", "cirka", "sysroot")
        for rel in walk_files(base):
            src = os.path.join(base, rel)
            tree.add_file(f"lib/cirka/sysroot/{rel}", src, file_mode(src))
    if spec["licences"]:
        src_dir = os.path.join(ROOT, *LICENCE_SRC.split("/"))
        files = walk_files(src_dir) if os.path.isdir(src_dir) else []
        if not files:
            raise Refuse(f"{LICENCE_SRC} has no file")
        for rel in files:
            tree.add_file(f"{LICENCE_DST}/{rel}", os.path.join(src_dir, rel), 0o644)
    return tree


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

    # 3. The pinned archives: checked by size and hash before any use.
    pin_of = {h: load_pin(pins, "llvm-mingw", h, args.pins) for h in hosts}
    paths = {h: fetch_pinned(pin_of[h], args.cache, args.offline) for h in hosts}
    for h in hosts:
        note(f"{pin_of[h]['file']}: size and sha256 are the pin's")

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

        ctx = {
            "products": args.products,
            "rels": rels,
            "lists": lists,
            "unpacked": unpacked,
            "sysroot": sysroot,
        }
        trees = {s: assemble(s, ctx) for s in systems}

        # 6. Write.
        if not os.path.isdir(args.out):
            os.mkdir(args.out)
        sums = []
        for s in systems:
            spec = ARCHIVES[s]
            top = f"cirka-{args.version}-{spec['suffix']}"
            fname = f"{top}.{spec['ext']}"
            path = os.path.join(args.out, fname)
            written.append(path)
            if spec["ext"] == "zip":
                write_zip(trees[s], top, path, args.epoch)
            else:
                write_tar_xz(trees[s], top, path, args.epoch)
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
