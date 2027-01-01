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
     the root directory and must not contain --products or be inside it.
  2. Checks each products/<os>/ it needs: `sha256sum -c --strict` of its
     SHA256SUMS, and every file below it (but the top SHA256SUMS) is listed
     there; a symbolic link or a special file is refused.
  3. Finds each pinned archive in --cache by its `file` name (it is fetched
     into the cache by its `url` only when absent and --offline is not
     given) and checks its size and SHA-256 before any use. Nothing is
     copied from the pins file but the four fields it holds.
  4. Unpacks them safely (see `unpack`): a member that is an absolute name,
     has a .. component, is a hard link, a device, a fifo or another special
     member, is a symbolic link to a place outside the tree, or has a name
     that an earlier member has, is refused with the archive and the member
     named. Symbolic links that stay inside the tree are kept. Only the files
     that are needed are written to the disk.
  5. Takes the files of dist/llvm-tools.txt (the list that
     scripts/build-mingw-layout.sh reads too), and the mingw sysroot from
     `build-mingw-layout.sh --sysroot-only` run on the Linux llvm-mingw, so
     the code that makes libmingwex.a is not copied here.
  6. Writes the archives (deterministic: see `write_tar_xz`, `write_zip`).

Exit codes: 0 done; 1 a check failed (the message names the file and, where
there are two, both values); 2 a wrong argument or an unreadable input.
"""

import argparse
import hashlib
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
import urllib.error
import urllib.request
import zipfile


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

SYSROOT_PREFIX = "x86_64-w64-mingw32/lib/"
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


def download(pin, dest):
    url = pin["url"]
    if not url.startswith("https://"):
        raise Refuse(f"{pin['file']}: the url is not https, and the file is not in the cache")
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    part = dest + ".part"
    note(f"downloading {pin['file']}")
    req = urllib.request.Request(url, headers={"User-Agent": "dist-archive"})
    total = 0
    try:
        with urllib.request.urlopen(req, timeout=120) as r, open(part, "wb") as out:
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
    except (urllib.error.URLError, OSError, TimeoutError) as e:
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
                    target = zf.read(info).decode("utf-8", "replace")
                elif info.is_dir() or fmt == stat.S_IFDIR:
                    kind = "dir"
                elif fmt in (0, stat.S_IFREG):
                    kind = "file"
                else:
                    kind = "special"
                yield info.filename, kind, mode, target, (lambda info=info: zf.open(info))
    except (zipfile.BadZipFile, OSError, NotImplementedError, RuntimeError) as e:
        raise Refuse(f"{label}: cannot be read as a zip archive: {e}")


def unpack(archive, label, dest, wanted):
    """Unpacks the members of `archive` (a tar.xz or a zip) for which
    `wanted(relative path)` is true, below `dest`, after the top directory
    that all members share. Refuses, naming `label` and the member: an
    absolute name or one with a .. component, a hard link, a device, a fifo or
    another special member, a symbolic link whose target leaves the tree (or is
    absolute), a name that an earlier member has, a member that is below a
    symbolic link or a file, and a second top directory. Symbolic links that
    stay in the tree are kept (only the wanted ones are made)."""
    members = zip_members(archive, label) if archive.endswith(".zip") else tar_members(archive, label)
    ex = Extracted(dest, label)
    top = None
    kinds = {}
    below = set()
    for raw, kind, mode, target, opener in members:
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
        kinds[rel] = kind
        if kind == "link":
            if target == "" or "\0" in target or "\\" in target or target.startswith("/"):
                raise Refuse(f"{what}: is a symbolic link to {ascii(target)}, which is empty or absolute")
            res = posixpath.normpath(posixpath.join(posixpath.dirname(rel), target))
            if res == ".." or res.startswith("../"):
                raise Refuse(f"{what}: is a symbolic link to {ascii(target)}, which leaves the tree")
        if kind not in ("file", "link") or not wanted(rel):
            continue
        out = os.path.join(dest, *rel_parts)
        os.makedirs(os.path.dirname(out), exist_ok=True)
        if kind == "link":
            os.symlink(target, out)
            ex.links[rel] = target
        else:
            with opener() as src, open(out, "wb") as dst:
                shutil.copyfileobj(src, dst, 1 << 20)
            os.chmod(out, 0o755 if mode & 0o111 else 0o644)
            ex.files[rel] = out
    if top is None:
        raise Refuse(f"{label}: the archive is empty")
    return ex


# ------------------------------------------------------------------- the tree


class Tree:
    """The entries of one archive, by path below the top directory."""

    def __init__(self):
        self.nodes = {}

    def _parents(self, rel):
        parts = rel.split("/")[:-1]
        for i in range(1, len(parts) + 1):
            d = "/".join(parts[:i])
            if d in self.nodes and self.nodes[d][0] != "dir":
                raise Refuse(f"the archive would hold {d} as a file and as a directory")
            self.nodes.setdefault(d, ("dir",))

    def _add(self, rel, node):
        if rel in self.nodes:
            raise Refuse(f"two sources for {rel} in one archive")
        self._parents(rel)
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


def add_llvm(tree, ex, section):
    """libexec/llvm/...: the files as copies, the links of the release and the
    links that are made here."""
    for p in section["tool"] + section["lib"]:
        tree.add_file(f"{LLVM_DIR}/{p}", ex.files[p], 0o755)
    for p in section["builtins"]:
        tree.add_file(f"{LLVM_DIR}/{p}", ex.files[p], 0o644)
    for p, target in section["link"] + section["made-link"]:
        d = posixpath.dirname(p)
        dest = posixpath.join(d, target) if d else target
        if dest not in section["tool"] and dest not in ex.files:
            raise Refuse(f"{LIST_FILE}: the link {p} points to {target}, which is not a listed file")
        tree.add_link(f"{LLVM_DIR}/{p}", target)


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
    add_llvm(tree, host, ctx["lists"][spec["host"]])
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

    work = tempfile.mkdtemp(prefix="cirka-dist-archive-")
    created_out = not os.path.lexists(args.out)
    written = []
    try:
        # 4. Unpack, and check the list against the release.
        unpacked = {}
        for h in hosts:
            want = wanted_paths(lists[h])
            if h == "linux-x86_64" and any(ARCHIVES[s]["sysroot"] for s in systems):
                def wanted(rel, want=want):
                    return rel in want or rel.startswith(SYSROOT_PREFIX)
            else:
                def wanted(rel, want=want):
                    return rel in want
            ex = unpack(paths[h], pin_of[h]["file"], os.path.join(work, "llvm-mingw-" + h), wanted)
            verify_section(ex, lists[h], pin_of[h]["file"])
            unpacked[h] = ex
            note(f"{pin_of[h]['file']}: unpacked {len(ex.files)} files and {len(ex.links)} links")

        # 5. The sysroot, made by build-mingw-layout.sh.
        sysroot = None
        if any(ARCHIVES[s]["sysroot"] for s in systems):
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
        os.makedirs(args.out, exist_ok=True)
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
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
