#!/usr/bin/env python3
"""The scan before a Release is published (docs/design/23-distribution.md
section 10.5, FEAT-0347, unit R2). Standard library only (and `readelf` for
check 6b); nothing in the tree is executed.

    python3 -I -B scripts/dist-scan.py --tree DIR --kind linux|windows|macos|light|full \\
        --manifest FILE --external FILE --open-sdk FILE --open-sdk-symlinks FILE \\
        --licences FILE [--apple-sdk FILE] [--readelf PATH]

--tree is an unpacked archive, or the install prefix of an image unpacked to a
directory (how an image becomes a tree is FEAT-0348's). The walk never follows
a symlink.

Output: one line `FAIL <check> <path>: <reason>` per failure (at most 100 per
check, then one line `FAIL <check> -: <n> more not listed`), then one line
`ok <check>` per check that passed and `skip <check>` per check that did not
apply, then one summary line. The checks are named 1, 2, 3, 4a, 4b, 4c, 4d, 5,
6, 6a, 6b and links. **The scan never prints what it matched**: a failure says
the check, the path (control and non-ASCII characters are escaped), the kind of
match and the byte offset. The output goes to public CI logs, and a printed
match would publish the very path or secret it found.

Exit codes: 0 when every check passed; 1 on any failure; 2 on a usage or input
error (a missing or malformed list or manifest, a tree that is not a
directory, no `readelf` when the tree holds an ELF file).

The checks (the numbers are those of section 10.5):

  1      every file and symlink matches the manifest section of --kind.
  2      no forbidden name: .env and .env.* (.env.sample too), .git, the
         directories docs/artifacts, target and _build, *.pem, id_*, and the
         credential files .netrc, .git-credentials, .npmrc, .pypirc, .ssh,
         .aws, .docker/config.json, *.key, *.p12, *.pfx.
  3      the content of every file that is neither in --external nor passed by
         4b (binaries are read as bytes), and the target text of every
         symlink, has none of the forms of item 3: a home directory path, the
         macOS and Windows user directory forms, an IPv4 address (four parts,
         each 0 to 255, not inside a longer run of digits and dots), an ssh
         user@host form (an address user@host.tld, ssh [options] user@host,
         user@host:path). Files under share/licenses/ and any directory
         named examples are exempt from the user@host form only. A file
         listed in --external is checked by hash only: a mismatch is
         `FAIL 3`; a listed path that is absent is no failure (one list
         covers several archives); a listed path that is not a regular file
         fails.
  4a     no Microsoft or Apple name: libcmt*.lib, libucrt*.lib,
         libvcruntime*.lib, kernel32.lib, msvcrt*.lib, vcruntime*.dll,
         msvcp*.dll, *.sdk, MacOSX*, *.tbd (any case). The last three are
         allowed for the entries that 4b passes.
  4b     every entry under lib/cirka/sysroot/macos/ is MacOSX11.3.sdk itself,
         a directory below it, a regular file listed in --open-sdk with the
         same hash, or a symlink listed in --open-sdk-symlinks with the same
         target text. A symlink of that tree that is not so listed fails 4b
         and links.
  4c     a regular file (not empty) that 4b does not pass, and whose hash is
         in --apple-sdk, fails. Without --apple-sdk the check is skipped.
  4d     every *.lib, *.a and PE file (external ones included) has no archive
         member whose name is a Microsoft CRT object (an .obj member whose
         name holds vctools, crts, libcmt, libvcruntime, libucrt, vcruntime
         or msvcrt), no Microsoft copyright string (ASCII or UTF-16LE) in a
         member or a PE, and no PE import of VCRUNTIME*, MSVCP* or
         msvcrt.dll. The member rule is narrow on purpose: mingw-w64's own
         import libraries (.a with .o members) do not fail by name.
  5      the forms of secrets in the files that check 3 string-checks:
         private key headers, GitHub tokens (ghp_ and its kin, github_pat_),
         cloud access key ids (AWS, Google API), Slack tokens.
  6      every path of --licences is a non-empty regular file of
         share/licenses/.
  6a     --kind light only: no cross part (anything under lib/cirka/sysroot/,
         a windows or macos runtime of lib/cirka/rt/, a windows or darwin
         directory of the clang resource directory, any name with mingw, the
         Open SDK (MacOSX*, *.sdk, *.tbd, open-sdk), ld64.lld, lld-link).
  6b     every ELF file (by its magic), external ones included: `readelf -V
         --wide` gives a largest GLIBC_2.x of at most 2.34 and a largest
         GLIBCXX_3.4.x of at most 3.4.30 among the versions it needs
         (compared numerically). A missing readelf is exit 2, never a skip.
  links  no device, FIFO or socket; no symlink that is absolute, empty, or
         whose target, resolved lexically from its directory, leaves the
         tree.

The manifest (--manifest): sections [linux], [windows], [macos], [light] and
[full]; one pattern per line; a line that starts with `#` and a blank line are
ignored; a line is the whole pattern (names may hold spaces). Only the section
of --kind applies (and it must exist). A pattern is a path relative to the
tree root: `*` matches within one path component, a final `/**` matches
everything below a directory; there is no other wildcard.

The hash lists (--external, --open-sdk, --apple-sdk) are in the `sha256sum`
format: 64 lower-case hex digits, two spaces, the path (which may hold
spaces). --external paths are relative to the tree root. --open-sdk paths are
`./<path>` relative to lib/cirka/sysroot/macos/MacOSX11.3.sdk/, as
dist/open-sdk.files.sha256 has them. --apple-sdk uses only the hashes.
--open-sdk-symlinks has one line `./<path> -> <target text>` per symlink,
as dist/open-sdk.symlinks has them. --licences has one path per line,
relative to share/licenses/ (`#` comments and blank lines are ignored).

The scan builds the strings it looks for from pieces, so that this file holds
none of them (our own pre-push scan reads the lines we add).
"""

import argparse
import fnmatch
import hashlib
import importlib.util
import os
import re
import shutil
import stat
import struct
import subprocess
import sys

KINDS = ("linux", "windows", "macos", "light", "full")
CHECKS = ("1", "2", "3", "4a", "4b", "4c", "4d", "5", "6", "6a", "6b", "links")
MAC_SYSROOT = "lib/cirka/sysroot/macos"
SDK_NAME = "MacOSX11.3.sdk"
GLIBC_MAX = (2, 34)
GLIBCXX_MAX = (3, 4, 30)
LIST_LIMIT = 100
READELF_TIMEOUT = 300


def whole(rx, text, flags=0):
    """rx over all of text: the result of a search for rx anchored at both
    ends (None when the whole text does not fit it)."""
    if isinstance(rx, str):
        rx = re.compile(rx, flags)
    return re.compile(r"\A(?:" + rx.pattern + r")\Z", rx.flags).search(text)


class Usage(Exception):
    """A usage or input error: exit 2, one line on stderr."""


# ---------------------------------------------------------------- the forms
#
# The strings of the checks are built from pieces (see the header).

_HOME = "/" + "home" + "/"
_USERS = "Users"
_OCT = rb"(?:25[0-5]|2[0-4][0-9]|1[0-9][0-9]|[1-9]?[0-9])"
_USER = rb"[A-Za-z_][A-Za-z0-9._-]{0,31}"
_HOST_LABEL = rb"[A-Za-z0-9][A-Za-z0-9-]*"
_HOST_DOT = _HOST_LABEL + rb"(?:\.[A-Za-z0-9-]+)*\.[A-Za-z][A-Za-z0-9-]*"


class Form:
    """A form to look for in bytes. A regex run over a whole binary is slow
    (a lookbehind at every byte: minutes for 100 MB), so the scan first finds
    the candidates, the places where the form can be, and runs the regex only
    on a window around each: anchors are byte strings to find, `cand` is a
    cheap regex whose matches are the candidates. The window of a candidate at
    i is [i - before, i + after). With `strict_end` a match that reaches the
    end of the window (and not of the data) is not taken: the window cut it."""

    def __init__(self, label, rx, anchors=(), cand=None, before=0, after=0, strict_end=False):
        self.label = label
        self.rx = re.compile(rx)
        self.anchors = anchors
        self.cand = re.compile(cand) if cand else None
        self.before = before
        self.after = after
        self.strict_end = strict_end

    def _at(self, data, i):
        hi = i + self.after
        m = self.rx.search(data, max(0, i - self.before), hi)
        if m and (not self.strict_end or m.end() < hi or hi >= len(data)):
            return m.start()
        return None

    def first(self, data):
        """The offset of the first match (the least offset of an anchor's
        first match), or None."""
        if self.cand is not None:
            for m in self.cand.finditer(data):
                at = self._at(data, m.start())
                if at is not None:
                    return at
            return None
        best = None
        for anchor in self.anchors:
            i = data.find(anchor)
            while i >= 0:
                at = self._at(data, i)
                if at is not None:
                    best = at if best is None else min(best, at)
                    break
                i = data.find(anchor, i + 1)
        return best


# The forms of check 3. The last one is the only one that is exempt for the
# licence texts and the examples.
SSH_LABEL = "ssh user@host form"
FORMS = (
    Form(
        "home directory path",
        re.escape(_HOME.encode()) + rb"[A-Za-z0-9_]",
        anchors=(_HOME.encode(),),
        after=len(_HOME) + 1,
    ),
    Form(
        "macOS user directory",
        re.escape(("/" + _USERS + "/").encode()),
        anchors=(("/" + _USERS + "/").encode(),),
        after=len(_USERS) + 2,
    ),
    Form(
        "Windows user directory",
        rb"[A-Za-z]:[\\/][Uu][Ss][Ee][Rr][Ss][\\/]",
        anchors=(b":" + b"\\", b":/"),
        before=1,
        after=len(_USERS) + 3,
    ),
    Form(
        "IPv4 address",
        rb"(?<![0-9])(?<![0-9]\.)" + _OCT + rb"(?:\." + _OCT + rb"){3}(?![0-9])(?!\.[0-9])",
        cand=rb"[0-9]\.[0-9]",
        before=11,
        after=17,
        strict_end=True,
    ),
    Form(
        SSH_LABEL,
        rb"(?<![A-Za-z0-9._@-])" + _USER + rb"@" + _HOST_DOT + rb"(?![A-Za-z0-9@-])"
        + rb"|\bssh[ \t]+(?:[^\s@]+[ \t]+){0,6}" + _USER + rb"@" + _HOST_LABEL
        + rb"|\bssh://" + _USER + rb"@" + _HOST_LABEL
        + rb"|(?<![A-Za-z0-9._@-])" + _USER + rb"@" + _HOST_LABEL + rb"(?:\.[A-Za-z0-9-]+)*:[/~.]",
        cand=rb"[A-Za-z0-9_.-]@[A-Za-z0-9]",
        before=260,
        after=300,
        strict_end=True,
    ),
)

# The forms of check 5: each starts at its anchor.
SECRETS = (
    Form(
        "private key header",
        b"-----" + b"BEGIN" + rb" (?:[A-Z0-9]+ )*" + b"PRIVATE" + b" KEY" + rb"(?: BLOCK)?-----",
        anchors=(b"-----" + b"BEGIN",),
        after=120,
    ),
    Form(
        "GitHub token",
        rb"(?<![A-Za-z0-9_])(?:gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{30,})",
        anchors=(b"ghp_", b"gho_", b"ghu_", b"ghs_", b"ghr_", b"github_pat_"),
        after=300,
    ),
    Form(
        "cloud access key id",
        rb"(?<![A-Za-z0-9])(?:(?:AKIA|ASIA|AGPA|AIDA|AIPA|ANPA|ANVA|AROA|A3T[A-Z0-9])"
        rb"[A-Z0-9]{16}|AIza[0-9A-Za-z_-]{35})(?![A-Za-z0-9])",
        anchors=(b"AKIA", b"ASIA", b"AGPA", b"AIDA", b"AIPA", b"ANPA", b"ANVA", b"AROA", b"A3T", b"AIza"),
        after=60,
    ),
    Form(
        "Slack token",
        rb"(?<![A-Za-z0-9])(?:xox[abposr]-[0-9A-Za-z-]{10,}|xapp-[0-9]-[0-9A-Za-z-]{10,})",
        anchors=(b"xox", b"xapp-"),
        after=300,
    ),
)

# The copyright string of check 4d: the word "copyright" or the sign, then up
# to 40 characters, then the company name; as ASCII or UTF-8, or as UTF-16LE.
_MS = b"micro" + b"soft"
_MS_WIDE = b"\x00".join(bytes([c]) for c in _MS) + b"\x00"
COPYRIGHT = re.compile(
    rb"(?:copyright|\xa9)[^\n\x00]{0,40}" + _MS
    + rb"|(?:"
    + b"".join(c.encode() + rb"\x00" for c in "copyright")
    + rb"|\xa9\x00)(?:[^\n\x00]\x00){0,40}"
    + b"".join(bytes([c]) + rb"\x00" for c in _MS),
    re.I,
)


def find_copyright(data):
    """The offset of the copyright string in `data`, or None. The company
    name is found in a lower-case copy (any case), the regex runs near it."""
    low = data.lower()
    best = None
    for anchor in (_MS, _MS_WIDE):
        i = low.find(anchor)
        while i >= 0:
            m = COPYRIGHT.search(data, max(0, i - 120), i + 24)
            if m:
                best = m.start() if best is None else min(best, m.start())
                break
            i = low.find(anchor, i + 1)
    return best


CRT_TOKENS = ("vctools", "crts", "libcmt", "libvcruntime", "libucrt", "vcruntime", "msvcrt")

# Names of check 4a, lower case. The last three are allowed for the entries
# that check 4b passes.
NAME_RULES = (
    "libcmt*.lib",
    "libucrt*.lib",
    "libvcruntime*.lib",
    "kernel32.lib",
    "msvcrt*.lib",
    "vcruntime*.dll",
    "msvcp*.dll",
    "*.sdk",
    "macosx*",
    "*.tbd",
)

SDK_NAME_RULES = ("*.sdk", "macosx*", "*.tbd")
CRED_FILES = (".netrc", ".git-credentials", ".npmrc", ".pypirc")
CRED_SUFFIXES = (".pem", ".key", ".p12", ".pfx")
CROSS_LINKERS = ("ld64.lld", "lld-link", "lld-link.exe")


# ------------------------------------------------------------ reading lists


def read_text(path, what):
    try:
        with open(path, "rb") as f:
            raw = f.read()
    except OSError as e:
        raise Usage(f"cannot read {what}: {e.strerror}")
    try:
        return raw.decode("utf-8")
    except UnicodeDecodeError:
        raise Usage(f"{what} is not UTF-8")


def relative_path_problem(path):
    """Why `path` is not a path relative to a root (None when it is)."""
    if path.startswith("/") or path.endswith("/") or path == "":
        return "an absolute path or a path with an empty end"
    if any(ord(c) < 0x20 for c in path):
        return "a control character"
    if any(part in ("", ".", "..") for part in path.split("/")):
        return "an empty, . or .. component"
    return None


def read_hashes(path, what, dot_slash=False, check_paths=True):
    """{path: hash} of a sha256sum list. With dot_slash, each path starts with
    `./`, which is cut off. Without check_paths only the hashes matter (the
    list of an Apple SDK): a path is any text, and a hash listed twice is kept."""
    out = {}
    for n, line in enumerate(read_text(path, what).split("\n"), 1):
        if line == "":
            continue
        m = whole(r"([0-9a-f]{64})  (.+)", line, re.S)
        if not m:
            raise Usage(f"{what}, line {n}: not the sha256sum form (64 hex digits, two spaces, a path)")
        digest, name = m.groups()
        if not check_paths:
            out[f"{n}:{name}"] = digest
            continue
        if dot_slash:
            if not name.startswith("./"):
                raise Usage(f"{what}, line {n}: the path does not start with ./")
            name = name[2:]
        problem = relative_path_problem(name)
        if problem:
            raise Usage(f"{what}, line {n}: the path has {problem}")
        if name in out:
            raise Usage(f"{what}, line {n}: a path listed twice")
        out[name] = digest
    return out


def read_symlinks(path, what):
    """{path: target text} of an `./<path> -> <target>` list."""
    out = {}
    for n, line in enumerate(read_text(path, what).split("\n"), 1):
        if line == "":
            continue
        name, sep, target = line.partition(" -> ")
        if not sep or not name.startswith("./") or target == "":
            raise Usage(f"{what}, line {n}: not the form ./<path> -> <target>")
        name = name[2:]
        problem = relative_path_problem(name)
        if problem:
            raise Usage(f"{what}, line {n}: the path has {problem}")
        if name in out:
            raise Usage(f"{what}, line {n}: a path listed twice")
        out[name] = target
    return out


def read_licences(path, what):
    out = []
    for n, line in enumerate(read_text(path, what).split("\n"), 1):
        if line == "" or line.startswith("#"):
            continue
        problem = relative_path_problem(line)
        if problem:
            raise Usage(f"{what}, line {n}: the path has {problem}")
        out.append(line)
    if not out:
        raise Usage(f"{what} lists no licence text")
    return out


def compile_pattern(text, what, n):
    """The regex of one manifest line: `*` is within one component, a final
    `/**` is everything below."""
    problem = relative_path_problem(text)
    if problem or "\\" in text:
        raise Usage(f"{what}, line {n}: the pattern has {problem or 'a backslash'}")
    parts = text.split("/")
    below = parts[-1] == "**"
    if below:
        parts = parts[:-1]
        if not parts:
            raise Usage(f"{what}, line {n}: ** needs a directory before it")
    if any("**" in p for p in parts):
        raise Usage(f"{what}, line {n}: ** is only allowed as the last component")
    rx = "/".join(re.escape(p).replace(r"\*", "[^/]*") for p in parts)
    if below:
        rx += "/.+"
    return re.compile(rx, re.S)


def read_manifest(path, what, kind):
    sections = {}
    current = None
    for n, line in enumerate(read_text(path, what).split("\n"), 1):
        if line.strip() == "" or line.startswith("#"):
            continue
        if line.startswith("[") and line.endswith("]"):
            current = line[1:-1]
            if current not in KINDS:
                raise Usage(f"{what}, line {n}: an unknown section")
            sections.setdefault(current, [])
            continue
        if current is None:
            raise Usage(f"{what}, line {n}: a pattern before the first section")
        sections[current].append(compile_pattern(line, what, n))
    if kind not in sections:
        raise Usage(f"{what} has no section for --kind {kind}")
    return sections[kind]


# ----------------------------------------------------------------- the tree


class Entry:
    __slots__ = ("rel", "kind", "path")

    def __init__(self, rel, kind, path):
        self.rel = rel
        self.kind = kind
        self.path = path


def walk(root):
    """Every entry below `root`, sorted, never following a symlink. kind is
    dir, file, link or other (a device, FIFO or socket)."""
    out = []

    def go(directory, rel):
        try:
            with os.scandir(directory) as it:
                items = sorted(it, key=lambda e: e.name)
        except OSError as e:
            raise Usage(f"cannot read a directory of the tree: {e.strerror}")
        for de in items:
            r = de.name if not rel else rel + "/" + de.name
            try:
                mode = de.stat(follow_symlinks=False).st_mode
            except OSError as e:
                raise Usage(f"cannot look at an entry of the tree: {e.strerror}")
            if stat.S_ISLNK(mode):
                kind = "link"
            elif stat.S_ISDIR(mode):
                kind = "dir"
            elif stat.S_ISREG(mode):
                kind = "file"
            else:
                kind = "other"
            out.append(Entry(r, kind, de.path))
            if kind == "dir":
                go(de.path, r)

    go(root, "")
    return out


def read_bytes(path):
    try:
        with open(path, "rb") as f:
            return f.read()
    except OSError as e:
        raise Usage(f"cannot read a file of the tree: {e.strerror}")


def esc(text):
    """ASCII-only text: a path from the tree cannot forge a line of the log."""
    out = []
    for ch in text:
        o = ord(ch)
        if ch == "\\":
            out.append("\\\\")
        elif 0x20 <= o < 0x7F:
            out.append(ch)
        elif o < 0x10000:
            out.append("\\u%04x" % o)
        else:
            out.append("\\U%08x" % o)
    return "".join(out)


class Report:
    def __init__(self):
        self.fails = {c: [] for c in CHECKS}
        self.skipped = {}

    def fail(self, check, path, reason):
        self.fails[check].append((path, reason))

    def total(self):
        return sum(len(v) for v in self.fails.values())

    def lines(self, kind, entries):
        out = []
        for c in CHECKS:
            items = self.fails[c]
            for path, reason in items[:LIST_LIMIT]:
                out.append(f"FAIL {c} {esc(path)}: {reason}")
            if len(items) > LIST_LIMIT:
                out.append(f"FAIL {c} -: {len(items) - LIST_LIMIT} more not listed")
        for c in CHECKS:
            if c in self.skipped:
                out.append(f"skip {c}: {self.skipped[c]}")
            elif not self.fails[c]:
                out.append(f"ok {c}")
        out.append(f"scan {kind}: {entries} entries, {self.total()} failures")
        return out


# ------------------------------------------------------------ the checks


def forbidden_name(rel, name, kind):
    """Check 2: the reason, or None."""
    low = name.lower()
    if name == ".env" or name.startswith(".env."):
        return "an .env file"
    if name == ".git":
        return "a .git entry"
    if kind == "dir" and name in ("target", "_build"):
        return "a build directory"
    if kind == "dir" and (rel == "docs/artifacts" or rel.endswith("/docs/artifacts")):
        return "docs/artifacts"
    if name in (".ssh", ".aws"):
        return "a credential directory"
    if rel == ".docker/config.json" or rel.endswith("/.docker/config.json"):
        return "a credential file"
    if name in CRED_FILES:
        return "a credential file"
    if low.endswith(CRED_SUFFIXES) or name.startswith("id_"):
        return "a key or certificate file"
    return None


def name_rule(name):
    low = name.lower()
    for rule in NAME_RULES:
        if fnmatch.fnmatchcase(low, rule):
            return rule
    return None


def cross_part(rel, name):
    """Check 6a: the reason, or None."""
    parts = rel.split("/")
    low = [p.lower() for p in parts]
    if rel == "lib/cirka/sysroot" or rel.startswith("lib/cirka/sysroot/"):
        return "under lib/cirka/sysroot"
    if rel.startswith("lib/cirka/rt/") and len(parts) > 3:
        if any(w in low[3] for w in ("windows", "darwin", "apple", "macos")):
            return "a windows or macos runtime"
    if rel.startswith("libexec/llvm/lib/clang/") and any(p in ("windows", "darwin") for p in low[4:]):
        return "a windows or darwin part of the clang resource directory"
    if any("mingw" in p for p in low):
        return "mingw-w64"
    if any(p.startswith("macosx") or p.endswith((".sdk", ".tbd")) or p == "open-sdk" for p in low):
        return "the Open SDK"
    if low[-1] in CROSS_LINKERS:
        return "a cross-only linker"
    return None


def lexical_escape(rel, target):
    """Check links: why a symlink target is not allowed (None when it is)."""
    if target == "":
        return "an empty target"
    if target.startswith("/"):
        return "an absolute target"
    parts = rel.split("/")[:-1]
    for comp in target.split("/"):
        if comp in ("", "."):
            continue
        if comp == "..":
            if not parts:
                return "a target that leaves the tree"
            parts.pop()
        else:
            parts.append(comp)
    return None


def string_forms(data, ssh_exempt):
    """Check 3 on bytes: [(label, offset)], the first match of each form."""
    found = []
    for form in FORMS:
        if ssh_exempt and form.label == SSH_LABEL:
            continue
        at = form.first(data)
        if at is not None:
            found.append((form.label, at))
    return found


def secret_forms(data):
    found = []
    for form in SECRETS:
        at = form.first(data)
        if at is not None:
            found.append((form.label, at))
    return found


def ssh_exempt_path(rel):
    parts = rel.split("/")
    return rel.startswith("share/licenses/") or "examples" in parts[:-1]


def is_pe(data):
    if data[:2] != b"MZ" or len(data) < 0x40:
        return False
    (pe,) = struct.unpack_from("<I", data, 0x3C)
    return data[pe : pe + 4] == b"PE\0\0"


_checker = []


def checker():
    """scripts/check-cross-artifacts.py, loaded by path: under `python3 -I`
    the directory of this script is not on sys.path."""
    if not _checker:
        here = os.path.dirname(os.path.abspath(__file__))
        spec = importlib.util.spec_from_file_location(
            "check_cross_artifacts", os.path.join(here, "check-cross-artifacts.py")
        )
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        _checker.append(module)
    return _checker[0]


def archive_members(ck, data):
    """[(name, payload)] of an `ar` archive, the names resolved: a GNU long
    name (`/<offset>` into the `//` member), a BSD long name (`#1/<n>`) or a
    name ending in `/`. Raises ck.Bad."""
    raw = ck.archive_members(data)
    table = next((p for n, p in raw if n == "//"), None)
    out = []
    for name, payload in raw:
        if name.startswith("#1/"):
            name, payload = ck.bsd_member(name, payload)
        elif table is not None and whole(r"/[0-9]+", name):
            start = int(name[1:])
            end = table.find(b"\n", start)
            if start > len(table) or end < 0:
                raise ck.Bad("a long name outside the name table")
            name = table[start:end].decode("latin-1")
            if name.endswith("/"):
                name = name[:-1]
        elif name.endswith("/") and name not in ("/", "//"):
            name = name[:-1]
        out.append((name, payload))
    return out


def check_4d(rel, data, rep):
    ck = checker()
    low = rel.lower()
    archive = data[:8] == b"!<arch>\n"
    if low.endswith((".lib", ".a")) and data[:7] == b"!<thin>":
        rep.fail("4d", rel, "a thin archive cannot be read")
    if archive:
        try:
            members = archive_members(ck, data)
        except (ck.Bad, ValueError, struct.error):
            rep.fail("4d", rel, "the archive cannot be read")
            members = []
        for i, (name, payload) in enumerate(members, 1):
            lname = name.lower()
            if lname.endswith(".obj") and any(t in lname for t in CRT_TOKENS):
                rep.fail("4d", rel, f"archive member {i}: the name of a Microsoft CRT object")
            at = find_copyright(payload)
            if at is not None:
                rep.fail("4d", rel, f"archive member {i}: Microsoft copyright string at offset {at}")
    elif low.endswith((".lib", ".a")):
        at = find_copyright(data)
        if at is not None:
            rep.fail("4d", rel, f"Microsoft copyright string at offset {at}")
    if is_pe(data):
        at = find_copyright(data)
        if at is not None:
            rep.fail("4d", rel, f"PE: Microsoft copyright string at offset {at}")
        try:
            names = ck.pe_info(data)[3]
        except (ck.Bad, ValueError, struct.error):
            rep.fail("4d", rel, "PE: the import table cannot be read")
            names = []
        for dll in names:
            d = dll.lower()
            if d.startswith("vcruntime"):
                rep.fail("4d", rel, "PE imports VCRUNTIME*")
            elif d.startswith("msvcp"):
                rep.fail("4d", rel, "PE imports MSVCP*")
            elif d == "msvcrt.dll":
                rep.fail("4d", rel, "PE imports msvcrt.dll")


class Readelf:
    """`readelf`, looked for the first time an ELF file is seen."""

    def __init__(self, given):
        self.given = given
        self.path = None

    def resolve(self):
        if self.path is None:
            if self.given:
                if not (os.path.isfile(self.given) and os.access(self.given, os.X_OK)):
                    raise Usage("--readelf is not an executable file, and the tree holds an ELF file")
                self.path = self.given
            else:
                self.path = shutil.which("readelf")
                if self.path is None:
                    raise Usage("readelf (binutils) is not found, and the tree holds an ELF file")
        return self.path

    def needs(self, path):
        """(GLIBC max, GLIBCXX max, error): the largest versions the ELF
        needs (tuples or None), or the error text."""
        readelf = self.resolve()
        env = {"LC_ALL": "C", "PATH": os.environ.get("PATH", "")}
        try:
            r = subprocess.run(
                [readelf, "-V", "--wide", path],
                stdin=subprocess.DEVNULL,
                capture_output=True,
                env=env,
                timeout=READELF_TIMEOUT,
            )
        except subprocess.TimeoutExpired:
            return None, None, "readelf did not finish"
        except OSError as e:
            raise Usage(f"cannot run readelf: {e.strerror}")
        if r.returncode != 0:
            return None, None, f"readelf failed (exit {r.returncode})"
        glibc = glibcxx = None
        in_needs = False
        for line in r.stdout.decode("ascii", "replace").split("\n"):
            if line.startswith("Version needs section"):
                in_needs = True
                continue
            if line.startswith("Version "):
                in_needs = False
                continue
            if not in_needs:
                continue
            for m in re.finditer(r"Name: (GLIBC|GLIBCXX)_([0-9]+(?:\.[0-9]+)*)(?=\s|$)", line):
                v = tuple(int(x) for x in m.group(2).split("."))
                if m.group(1) == "GLIBC":
                    glibc = v if glibc is None or v > glibc else glibc
                else:
                    glibcxx = v if glibcxx is None or v > glibcxx else glibcxx
        return glibc, glibcxx, None


def dotted(v):
    return ".".join(str(x) for x in v)


def check_6b(rel, path, readelf, rep):
    glibc, glibcxx, err = readelf.needs(path)
    if err:
        rep.fail("6b", rel, err)
        return
    if glibc is not None and glibc > GLIBC_MAX:
        rep.fail("6b", rel, f"needs GLIBC_{dotted(glibc)} (the floor is {dotted(GLIBC_MAX)})")
    if glibcxx is not None and glibcxx > GLIBCXX_MAX:
        rep.fail("6b", rel, f"needs GLIBCXX_{dotted(glibcxx)} (the floor is {dotted(GLIBCXX_MAX)})")


def sdk_status(rel, kind, digest, target, open_sdk, open_links):
    """Check 4b for one entry: (under lib/cirka/sysroot/macos/, reason). The
    reason is None when 4b passes the entry."""
    if not rel.startswith(MAC_SYSROOT + "/"):
        return False, None
    sub = rel[len(MAC_SYSROOT) + 1 :]
    inside = sub.startswith(SDK_NAME + "/")
    if kind == "dir":
        if sub == SDK_NAME or inside:
            return True, None
        return True, "not part of the Open SDK tree"
    if not inside:
        return True, "outside MacOSX11.3.sdk"
    name = sub[len(SDK_NAME) + 1 :]
    if kind == "file":
        want = open_sdk.get(name)
        if want is None:
            return True, "not in the Open SDK list"
        if want != digest:
            return True, "the hash differs from the Open SDK list"
        return True, None
    if kind == "link":
        want = open_links.get(name)
        if want is None:
            return True, "a symlink that is not in the Open SDK symlink list"
        if want != target:
            return True, "the target text differs from the Open SDK symlink list"
        return True, None
    return True, "not a file, a directory or a symlink"


# ------------------------------------------------------------------ the scan


def scan(args):
    tree = os.path.abspath(args.tree)
    if not os.path.isdir(tree):
        raise Usage("--tree is not a directory")
    patterns = read_manifest(args.manifest, "--manifest", args.kind)
    external = read_hashes(args.external, "--external")
    open_sdk = read_hashes(args.open_sdk, "--open-sdk", dot_slash=True)
    open_links = read_symlinks(args.open_sdk_symlinks, "--open-sdk-symlinks")
    licences = read_licences(args.licences, "--licences")
    apple = None
    if args.apple_sdk:
        apple = set(read_hashes(args.apple_sdk, "--apple-sdk", check_paths=False).values())
    readelf = Readelf(args.readelf)
    entries = walk(tree)
    rep = Report()
    if apple is None:
        rep.skipped["4c"] = "no --apple-sdk list"
    if args.kind != "light":
        rep.skipped["6a"] = "the kind is not light"

    for e in entries:
        rel = e.rel
        name = rel.rsplit("/", 1)[-1]
        data = digest = target = None
        if e.kind == "file":
            data = read_bytes(e.path)
            digest = hashlib.sha256(data).hexdigest()
        elif e.kind == "link":
            try:
                target = os.fsdecode(os.readlink(e.path))
            except OSError as ex:
                raise Usage(f"cannot read a symlink of the tree: {ex.strerror}")

        if e.kind in ("file", "link") and not any(whole(p, rel) for p in patterns):
            rep.fail("1", rel, "not in the manifest section of this kind")
        why = forbidden_name(rel, name, e.kind)
        if why:
            rep.fail("2", rel, why)
        if args.kind == "light":
            why = cross_part(rel, name)
            if why:
                rep.fail("6a", rel, why)

        if e.kind == "other":
            rep.fail("links", rel, "a device, FIFO or socket")
        if e.kind == "link":
            why = lexical_escape(rel, target)
            if why:
                rep.fail("links", rel, why)

        area, reason = sdk_status(rel, e.kind, digest, target, open_sdk, open_links)
        passes_4b = area and reason is None
        if area and reason:
            rep.fail("4b", rel, reason)
            if e.kind == "link" and rel.startswith(MAC_SYSROOT + "/" + SDK_NAME + "/"):
                rep.fail("links", rel, "a symlink of the Open SDK tree that is not as the list has it")
        rule = name_rule(name)
        if rule and not (passes_4b and rule in SDK_NAME_RULES):
            rep.fail("4a", rel, "a Microsoft or Apple name")

        if e.kind == "link":
            if rel in external:
                rep.fail("3", rel, "listed in the external list but not a regular file")
            if not passes_4b:
                forms = string_forms(target.encode("utf-8", "surrogateescape"), ssh_exempt_path(rel))
                for label, _off in forms:
                    rep.fail("3", rel, f"symlink target text: {label}")
        elif e.kind == "dir" and rel in external:
            rep.fail("3", rel, "listed in the external list but not a regular file")

        if e.kind != "file":
            continue

        pinned = external.get(rel)
        if pinned is not None and pinned != digest:
            rep.fail("3", rel, "the hash differs from the external list")
        if pinned is None and not passes_4b:
            for label, off in string_forms(data, ssh_exempt_path(rel)):
                rep.fail("3", rel, f"{label} at offset {off}")
            for label, off in secret_forms(data):
                rep.fail("5", rel, f"{label} at offset {off}")
        if apple is not None and not passes_4b and data and digest in apple:
            rep.fail("4c", rel, "the same bytes as a file of an Apple SDK")
        low = name.lower()
        if low.endswith((".lib", ".a")) or is_pe(data):
            check_4d(rel, data, rep)
        if data[:4] == b"\x7fELF":
            check_6b(rel, e.path, readelf, rep)

    for lic in licences:
        rel = "share/licenses/" + lic
        try:
            st = os.lstat(os.path.join(tree, *rel.split("/")))
        except FileNotFoundError:
            rep.fail("6", rel, "missing")
            continue
        except OSError as ex:
            raise Usage(f"cannot look at a licence text: {ex.strerror}")
        if not stat.S_ISREG(st.st_mode):
            rep.fail("6", rel, "not a regular file")
        elif st.st_size == 0:
            rep.fail("6", rel, "empty")

    for line in rep.lines(args.kind, len(entries)):
        print(line)
    return 1 if rep.total() else 0


def main(argv):
    ap = argparse.ArgumentParser(
        prog="dist-scan.py",
        description="The scan before a Release is published (23-distribution.md section 10.5).",
    )
    ap.add_argument("--tree", required=True, help="an unpacked archive or image prefix")
    ap.add_argument("--kind", required=True, choices=KINDS)
    ap.add_argument("--manifest", required=True, help="the allowed paths, by kind")
    ap.add_argument("--external", required=True, help="sha256sum list of the pinned external files")
    ap.add_argument("--open-sdk", required=True, help="sha256sum list of the Open SDK files")
    ap.add_argument("--open-sdk-symlinks", required=True, help="the Open SDK symlinks: ./<path> -> <target>")
    ap.add_argument("--licences", required=True, help="the licence texts, relative to share/licenses/")
    ap.add_argument("--apple-sdk", help="sha256sum list of the files of an Apple SDK (only the hashes are used)")
    ap.add_argument("--readelf", help="the readelf to use (default: the one on PATH)")
    args = ap.parse_args(argv)
    try:
        return scan(args)
    except Usage as e:
        print(f"dist-scan: {e}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
