#!/usr/bin/env python3
"""The scan before a Release is published (docs/design/23-distribution.md
section 10.5, FEAT-0347, unit R2). Standard library only (and `readelf` for
check 6b); nothing in the tree is executed.

    python3 -I -B scripts/dist-scan.py --tree DIR --kind linux|windows|macos|light|full \\
        --manifest FILE --external FILE --open-sdk FILE --open-sdk-symlinks FILE \\
        --licences FILE [--z3-version N.N.N] [--apple-sdk FILE] [--readelf PATH]

--z3-version is the pinned z3 version (dist/pins.toml; scripts/dist-scan-
archives.sh reads it there). It is required for the archive kinds (linux,
windows, macos): check 3 allows z3's version text in the z3 binaries.

--tree is an unpacked archive, or the install prefix of an image unpacked to a
directory (how an image becomes a tree is FEAT-0348's). The walk never follows
a symlink.

Output: one line `FAIL <check> <path>: <reason>` per failure (at most 100 per
check, then one line `FAIL <check> -: <n> more not listed`), then one line
`note <check> [<path>]: <text>` per note (a rule that applied, such as the
rule for binaries, which is always noted, or an allowance with its count;
never a failure), then one line `ok <check>` per check that passed and
`skip <check>` per check that did not apply, then one summary line. The
checks are named 1, 2, 3, 4a, 4b, 4c, 4d, 5, 6, 6a, 6b and links. **The scan
never prints what it matched**: a failure says the check, the path (control and
non-ASCII characters are escaped), the kind of match and the byte offset. The
output goes to public CI logs, and a printed match would publish the very path
or secret it found.

Exit codes: 0 when every check passed; 1 on any failure; 2 on a usage or input
error (a missing or malformed list or manifest, a tree that is not a
directory, no `readelf` when the tree holds an ELF file).

The checks (the numbers are those of section 10.5):

  1      every file and symlink matches the manifest section of --kind.
  2      no forbidden name: .env and .env.* (.env.sample too), .git, the
         directories docs/artifacts, target and _build, *.pem, id_*, and the
         credential files .netrc, .git-credentials, .npmrc, .pypirc, .ssh,
         .aws, .docker/config.json, *.key, *.p12, *.pfx. Each path component
         is compared in lower case and without trailing dots and spaces (as
         Windows unpacks it): `.ENV`, `Id_rsa`, `.env ` and `k.PEM.` fail.
  3      the content of every file that is neither in --external nor passed by
         4b (binaries are read as bytes), and the target text of every
         symlink, has none of the forms of item 3: a home directory path, the
         macOS and Windows user directory forms, an IPv4 address (four parts,
         each 1 to 3 digits with leading zeros allowed, value 0 to 255, not
         inside a longer run of digits and dots), an ssh login@host form:
         (a) login@host followed by `:` and a character that is not white
         space, `@` or `:`; (b) login@host later on the same line (at most
         200 bytes) than the word ssh, scp, sftp or rsync (ssh:// and
         sftp:// included); (c) a standalone lower-case login@host whose host
         has no dot (neighbours: the start, white space, a quote, ( = , on
         the left; the end, white space, a quote, ) , ; on the right). An
         email with a dotted domain outside (a) and (b) passes. In the home
         and user directory forms each separator is one or more of `\\` and
         `/` (escaped literals, JSON's `\\/`). In a PE file the UTF-16LE
         strings (runs of at least 4 printable ASCII characters, each
         followed by a NUL byte, at any offset) are checked too, by checks 3
         and 5; the offset is the byte offset in the file. A binary (by its
         first bytes: ELF, Mach-O thin or fat in either byte order with a
         plausible header (`is_macho`; a Java class file starts with the fat
         magic and is text), PE, or an `ar` archive) is searched for the ssh
         form's case (b) only, in its bytes and in a PE's UTF-16LE strings
         (cases (a) and (c) match machine code and Objective-C type
         encodings); every other form applies to it. Each member of an `ar`
         that is not itself a binary (`is_binary_member`: ELF, Mach-O, COFF
         object, short import object, LLVM bitcode, the symbol and long-name
         tables) also gets all three cases on its own bytes (`archive member
         N`). A text file (and a symlink's target text) gets all three
         cases. Only the ssh form is exempt under share/licenses/ and
         share/examples/. In the archive kinds, three allowances for the z3
         binaries (each match judged alone; every other match of the form
         still fails; the report notes the count, never the text): in
         libexec/z3 and libexec/z3.exe, an IPv4-form match whose whole text
         is the --z3-version followed by `.0` (z3's version text; bytes and
         UTF-16LE); in libexec/z3.exe, ASCII only, a home directory path
         match that is exactly one of the two directories of the upstream
         llvm-mingw CI's work directory under the runner's home
         (`work/llvm-mingw/llvm-mingw/llvm-project/libcxxabi/src/` and its
         `demangle/`; the assertion strings of the static libc++abi that the
         z3 build links), then one file name ([A-Za-z0-9_.-]+, not `.`, no
         `..`), then the end of the string (a zero byte, or the end of the
         file); the byte before the match is a zero byte, or the match is at
         the start of the file (C strings, as measured in the real file). A
         file that starts with the magic of gzip, zip, xz, bzip2, zstd, 7z,
         lz4, rar, compress or lzip, and an ELF file with a SHF_COMPRESSED
         section or a section named .zdebug*, fail 3: their content cannot
         be checked. A file listed in the --kind section of --external is
         checked by hash only: a mismatch is `FAIL 3`; a listed path that is
         missing from the tree, or is not a regular file (a link, a
         directory), fails 3 (the list has one section per archive kind, so
         it is exact).
  4a     no Microsoft or Apple name: libcmt*.lib, libucrt*.lib,
         libvcruntime*.lib, kernel32.lib, msvcrt*.lib, vcruntime*.dll,
         msvcp*.dll, *.sdk, MacOSX*, *.tbd (any case, and without trailing
         dots and spaces). The last three are allowed for the entries that
         4b passes.
  4b     every entry under lib/cirka/sysroot/macos/ is MacOSX11.3.sdk itself,
         a directory below it, a regular file listed in --open-sdk with the
         same hash, or a symlink listed in --open-sdk-symlinks with the same
         target text. A symlink of that tree that is not so listed fails 4b
         and links.
  4c     a regular file (not empty) that 4b does not pass, and whose hash is
         in --apple-sdk, fails. Without --apple-sdk the check is skipped.
  4d     every *.lib, *.a and PE file, and every file that starts with
         `!<arch>\n` (external ones included), has no archive member whose
         name is a Microsoft CRT object (an .obj member whose name holds
         vctools, crts, libcmt, libvcruntime, libucrt, vcruntime or msvcrt),
         no Microsoft copyright string ("copyright", "(c)" or the sign, then
         the name; ASCII, UTF-8 or UTF-16LE, any case) in a member or a PE
         (in the archive kinds, libexec/z3.exe may hold z3's own banner,
         the exact ASCII bytes of src/shell/main.cpp line 78 of the pinned
         source, followed by a newline, a zero byte or the end of the file:
         each match is judged alone, the banner is noted, any other match
         fails), and no PE import of VCRUNTIME*, MSVCP* or msvcrt.dll. A GNU `/N`
         member name with no `//` table, or with an offset past it, fails
         (unreadable member name); a long name ends at the first NUL or at
         `/` and a newline. A thin archive (`!<thin>\n`) fails. The member
         rule is narrow on purpose: mingw-w64's own import libraries (.a
         with .o members) do not fail by name.
  5      the forms of secrets in the files that check 3 string-checks:
         private key headers, GitHub tokens (ghp_ and its kin, github_pat_),
         cloud access key ids (AWS, Google API), Slack tokens.
  6      every path of --licences is a non-empty regular file of
         share/licenses/. For the archive kinds (linux, windows, macos) it
         also requires, whatever --licences says (FEAT-0347 R7a; 23
         sections 5.6, 8.2, 8.4), each of these as a non-empty regular file:
         README.txt; share/licenses/cirka/LICENSE-MIT and LICENSE-APACHE;
         share/licenses/rust/COPYRIGHT-library.html and at least one file
         in share/licenses/rust/licenses/; share/licenses/llvm-project/
         <part>/LICENSE.TXT for llvm, clang and lld (and compiler-rt and
         libunwind for linux and windows, and libcxx and libcxxabi for
         windows); the six texts of share/licenses/mingw-w64/ for linux and
         windows (and whenever lib/cirka/sysroot/x86_64-w64-mingw32 is
         there); share/licenses/z3/LICENSE.txt whenever libexec/ holds an
         entry whose name starts with z3, and share/licenses/z3/PATCHES.txt
         (the note on the replacements in z3's source, R6c) whenever it
         holds libexec/z3.exe; and, for linux and macos (and
         whenever lib/cirka/sysroot/macos is there), the Open SDK's
         share/licenses/open-sdk/SOURCE-OFFER.txt, README.LICENSE.txt,
         LICENSE, LICENSES.md, libiconv/COPYING.LIB, the three
         libiconv/head-of-*.h.txt and ncurses/head-of-curses.h.in.txt. Also
         (FEAT-0347 R7a fix 1): share/licenses/zig/LICENSE and
         share/licenses/zig/musl-COPYRIGHT for macos, and for any archive kind
         whose tree has a regular file below bin/ or libexec/ with a name of
         zig's compiler_rt in it (the bytes `compiler_rt.<module>.<function>`:
         lower-case letters, digits and `_` in the module, then `.` and a
         letter or `_`; the path of that file is never printed); and, when
         lib/cirka/sysroot/macos/MacOSX11.3.sdk/usr/share/licenses/open-sdk/
         is in the tree, share/licenses/open-sdk/<rel> for each of its regular
         files, a regular file with the same bytes. Each
         missing path is one failure, named. An archive kind whose
         share/licenses/z3/ holds anything while libexec/ holds no z3 fails
         (texts of something it does not ship), and so does one with
         share/licenses/z3/PATCHES.txt and a libexec/ z3 that is not z3.exe.
         The light and full kinds (the images, FEAT-0348) have only
         --licences.
  6a     --kind light only: no cross part (anything under lib/cirka/sysroot/,
         a windows or macos runtime of lib/cirka/rt/, a windows or darwin
         directory of the clang resource directory, any name with mingw, the
         Open SDK (MacOSX*, *.sdk, *.tbd, open-sdk), ld64.lld, lld-link).
  6b     every ELF file (by its magic), external ones included: the versions
         it needs (the entries of `.gnu.version_r` that `readelf -V --wide`
         prints after `Version needs section`; the versions it defines do not
         count) give a largest GLIBC_2.x of at most 2.34, a largest
         GLIBCXX_3.4.x of at most 3.4.30 and a largest CXXABI_1.3.x of at most
         1.3.13 (GCC 12's libstdc++), compared numerically component by
         component. Any other name that starts with GLIBC_, GLIBCXX_ or
         CXXABI_ fails, named: GLIBC_ABI_DT_RELR (glibc 2.36 or later: the
         linker's -z pack-relative-relocs), GLIBC_PRIVATE, CXXABI_TM_1, ...
         Names of other libraries (GCC_*) are not held to a floor. It also
         fails when readelf writes anything
         to stderr or exits non-zero, and (checked in Python first) when an
         executable or shared object has no section headers or a section
         header table that goes past the end of the file. A missing readelf
         is exit 2, never a skip.
  links  no device, FIFO or socket; no symlink that is empty or absolute, or
         whose target leaves the tree. The target is resolved component by
         component against the tree on disk (lstat of each component; a
         symlink component is replaced by the components of its own target,
         relative to its directory; the OS never follows a link). It fails
         after 40 hops (a loop), when `..` leaves the root, when a link on
         the way is absolute, and when a component does not exist.

The three lists of R7 (--manifest, --external, --licences) have one format:
sections [linux], [windows], [macos], [light] and [full]; a line that starts
with `#` and a blank line are ignored; only the section of --kind is used; a
line before the first section, an unknown section, a section given twice and
a missing section for --kind are usage errors (exit 2). (One path can hold
different files in two archives: libexec/llvm/bin/clang is the Linux build in
one and the macOS build in the other.)

The manifest (--manifest): one pattern per line; a line is the whole pattern
(names may hold spaces). A pattern is a path relative to the
tree root: `*` matches within one path component, a final `/**` matches
everything below a directory; there is no other wildcard.

The hash lists (--external, --open-sdk, --apple-sdk) are in the `sha256sum`
format: 64 lower-case hex digits, two spaces, the path (which may hold
spaces). --external paths are relative to the tree root, each at most once in
a section (scripts/dist-archive.py --external-out writes the list). --open-sdk paths are
`./<path>` relative to lib/cirka/sysroot/macos/MacOSX11.3.sdk/, as
dist/open-sdk.files.sha256 has them. --apple-sdk uses only the hashes.
--open-sdk-symlinks has one line `./<path> -> <target text>` per symlink,
as dist/open-sdk.symlinks has them. --licences has one path per line,
relative to share/licenses/; a section of an archive kind must list at least
one, a section of light or full may be empty.

The scan builds the strings it looks for from pieces, so that this file holds
none of them (our own pre-push scan reads the lines we add).
"""

import argparse
import bisect
import collections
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

# The scan loads scripts/check-cross-artifacts.py by path: nothing may leave a
# __pycache__ in the checkout.
sys.dont_write_bytecode = True

KINDS = ("linux", "windows", "macos", "light", "full")
CHECKS = ("1", "2", "3", "4a", "4b", "4c", "4d", "5", "6", "6a", "6b", "links")
MAC_SYSROOT = "lib/cirka/sysroot/macos"
SDK_NAME = "MacOSX11.3.sdk"
GLIBC_MAX = (2, 34)
GLIBCXX_MAX = (3, 4, 30)
CXXABI_MAX = (1, 3, 13)  # GCC 12's libstdc++ (the Ubuntu 22.04 build image)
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

_USERS = "Users"
_SEP = rb"[\\/]+"  # one or more separators: escaped literals (doubled backslashes) and JSON's \/
_OCT = rb"(?:25[0-5]|2[0-4][0-9]|[01]?[0-9]?[0-9])"  # 1 to 3 digits, leading zeros allowed
_LOGIN = rb"[A-Za-z_][A-Za-z0-9._-]{0,31}"
_HOST_LABEL = rb"[A-Za-z0-9][A-Za-z0-9-]*"
_HOST_ANY = _HOST_LABEL + rb"(?:\.[A-Za-z0-9-]+)*"
_LEFT = rb"(?<![A-Za-z0-9._@-])"
# The ssh form (three cases, see the header), one regex per case:
# (a) login@host followed by : and a character that is not white space, @ or :;
# (b) login@host later on the same line (at most 200 bytes) than the word ssh,
# scp, sftp or rsync (ssh:// and sftp:// included); (c) a standalone lower-case
# login@host without a dot. _SSH is their union: a text file is searched for
# all three, a binary for (b) only (BINARY_FORMS).
_SSH_A = _LEFT + _LOGIN + rb"@" + _HOST_ANY + rb":[^\s@:]"
_SSH_B = rb"\b(?:ssh|scp|sftp|rsync)\b[^\n]{0,200}" + _LEFT + _LOGIN + rb"@" + _HOST_LABEL
_SSH_C = rb"(?<![^\s\"'(=,])[a-z_][a-z0-9_-]*@[a-z0-9][a-z0-9-]*(?![^\s\"'),;])"
_SSH = _SSH_A + rb"|" + _SSH_B + rb"|" + _SSH_C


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

    def _starts(self, data):
        """The candidates: the offsets of the cheap regex's matches, or of
        every anchor's occurrences, in order."""
        if self.cand is not None:
            return [m.start() for m in self.cand.finditer(data)]
        out = []
        for anchor in self.anchors:
            i = data.find(anchor)
            while i >= 0:
                out.append(i)
                i = data.find(anchor, i + 1)
        return sorted(out)

    def matches(self, data):
        """Every match, as sorted (start, end) pairs: for each candidate at i,
        the matches of its window that hold i (a match that the window cut,
        with `strict_end`, is not taken). Slower than `first`: the scan uses
        it only where each match is judged alone (the z3 allowances)."""
        found = set()
        for i in self._starts(data):
            hi = i + self.after
            for m in self.rx.finditer(data, max(0, i - self.before), hi):
                if self.strict_end and not (m.end() < hi or hi >= len(data)):
                    continue
                if m.start() <= i < m.end():
                    found.add((m.start(), m.end()))
        return sorted(found)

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
        _SEP + b"home" + _SEP + rb"[A-Za-z0-9_]",
        anchors=(b"home",),
        before=64,
        after=64,
    ),
    Form(
        "macOS user directory",
        _SEP + _USERS.encode() + _SEP,
        anchors=(_USERS.encode(),),
        before=64,
        after=64,
    ),
    Form(
        "Windows user directory",
        rb"[A-Za-z]:" + _SEP + rb"[Uu][Ss][Ee][Rr][Ss]" + _SEP,
        anchors=(b":" + b"\\", b":/"),
        before=1,
        after=64,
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
        _SSH,
        cand=rb"[A-Za-z0-9_.-]@[A-Za-z0-9]",
        before=260,
        after=300,
        strict_end=True,
    ),
)
HOME_LABEL = "home directory path"
IPV4_LABEL = "IPv4 address"

# The forms of check 3 in a binary (ELF, Mach-O, PE, ar; `is_binary`): the same,
# but the ssh form is its case (b) only, with the same label, candidates, window
# and strict end. Cases (a) and (c) match machine code and Objective-C type
# encodings in binaries; case (b) needs the word ssh, scp, sftp or rsync first.
SSH_B_FORM = Form(
    SSH_LABEL,
    _SSH_B,
    cand=rb"[A-Za-z0-9_.-]@[A-Za-z0-9]",
    before=260,
    after=300,
    strict_end=True,
)
BINARY_FORMS = tuple(SSH_B_FORM if f.label == SSH_LABEL else f for f in FORMS)
BINARY_NOTE = "binaries (ELF, Mach-O, PE, ar) are searched for the ssh form's case (b) only"

# The z3 binaries of the archive kinds (FEAT-0347 R7b1): scanned like our
# files, with three allowances, each for one exact text and judged match by
# match (every other match of the same form still fails):
#   check 3, IPv4: in libexec/z3 and libexec/z3.exe, a match whose whole text
#     is the pinned z3 version followed by `.0` (--z3-version; z3's version
#     text), in the bytes and in a PE's UTF-16LE strings;
#   check 3, home directory path: in libexec/z3.exe only, ASCII, a match that is
#     one of LLVM_MINGW_DIRS, then one file name, then the end of the string
#     (the assertion strings of the static libc++abi of the pinned llvm-mingw,
#     built in the upstream CI's work directory under the runner's home);
#   check 4d: in libexec/z3.exe only, a copyright match that is z3's own banner,
#     ASCII (src/shell/main.cpp line 78 of the pinned source; z3 is MIT
#     licensed and Microsoft is its copyright holder).
Z3_BINARIES = ("libexec/z3", "libexec/z3.exe")
_LLVM_MINGW_SRC = b"/" + b"home" + b"/runner/work/llvm-mingw/llvm-mingw/llvm-project/libcxxabi/src/"
LLVM_MINGW_DIRS = (_LLVM_MINGW_SRC, _LLVM_MINGW_SRC + b"demangle/")
_FILE_NAME = re.compile(rb"[A-Za-z0-9_.-]+")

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

# The copyright string of check 4d: the word "copyright", "(c)" or the sign
# (UTF-8 or Latin-1: its last byte is enough), then up to 40 characters, then
# the company name; as ASCII or UTF-8, or as UTF-16LE. Any case.
_MS = b"micro" + b"soft"
_MS_WIDE = b"\x00".join(bytes([c]) for c in _MS) + b"\x00"
COPYRIGHT = re.compile(
    rb"(?:copyright|\(c\)|\xa9)[^\n\x00]{0,40}" + _MS
    + rb"|(?:"
    + b"".join(c.encode() + rb"\x00" for c in "copyright")
    + rb"|\(\x00c\x00\)\x00|\xa9\x00)(?:[^\n\x00]\x00){0,40}"
    + b"".join(bytes([c]) + rb"\x00" for c in _MS),
    re.I,
)


def find_copyrights(data):
    """Every copyright string in `data`, as sorted (start, end) pairs: for
    each place of the company name (found in a lower-case copy, any case),
    the matches near it that hold it. Slower than `find_copyright`: check 4d
    uses it only for the file with an allowance (libexec/z3.exe)."""
    low = data.lower()
    found = set()
    for anchor in (_MS, _MS_WIDE):
        i = low.find(anchor)
        while i >= 0:
            for m in COPYRIGHT.finditer(data, max(0, i - 120), i + 24):
                if m.start() <= i < m.end():
                    found.add((m.start(), m.end()))
            i = low.find(anchor, i + 1)
    return sorted(found)


# z3's own banner (check 4d's allowance in libexec/z3.exe, see Z3_BINARIES):
# the ASCII bytes of line 78 of src/shell/main.cpp of the pinned source.
Z3_BANNER = b"(C) Copyright 2006-2016 " + b"Micro" + b"soft" + b" Corp."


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

# Check 6 of the archive kinds (FEAT-0347 R7a): the texts that every archive of
# the kind holds, whatever --licences lists (23 sections 5.6, 8.2 and 8.4).
ARCHIVE_KINDS = ("linux", "windows", "macos")
# z3's texts (check 6): the Windows z3 is built from source, with the note on
# its replacements beside z3's licence (FEAT-0347 R6c).
Z3_TEXT_DIR = "share/licenses/z3"
Z3_PATCHES = "share/licenses/z3/PATCHES.txt"
WINDOWS_Z3 = "libexec/z3.exe"
LLVM_PARTS = {
    "linux": ("llvm", "clang", "lld", "compiler-rt", "libunwind"),
    "windows": ("llvm", "clang", "lld", "compiler-rt", "libunwind", "libcxx", "libcxxabi"),
    "macos": ("llvm", "clang", "lld"),
}
MINGW_TEXTS = (
    "CHANGE-NOTICE-libmingwex.a.txt",
    "COPYING.MinGW-w64-runtime.txt",
    "DISCLAIMER",
    "DISCLAIMER.PD",
    "head-of-stdio-mingw_pformat.c.txt",
    "head-of-stdio-strtok_r.c.txt",
)
OPEN_SDK_TEXTS = (
    "SOURCE-OFFER.txt",
    "README.LICENSE.txt",
    "LICENSE",
    "LICENSES.md",
    "libiconv/COPYING.LIB",
    "libiconv/head-of-iconv.h.txt",
    "libiconv/head-of-libcharset.h.txt",
    "libiconv/head-of-localcharset.h.txt",
    "ncurses/head-of-curses.h.in.txt",
)
RUST_TEXT_DIR = "share/licenses/rust/licenses"
# zig's texts (FEAT-0347 R7a fix 1; 23 section 8.4): the macOS cirka is linked
# by zig and holds modules of zig's compiler_rt (each named
# `compiler_rt.<module>.<function>` in the symbols). The macos kind needs the
# texts; so does any archive kind with such a name in a file of bin/ or libexec/.
ZIG_TEXTS = ("LICENSE", "musl-COPYRIGHT")
ZIG_RT_NAME = re.compile(rb"compiler_rt\.[a-z0-9_]+\.[A-Za-z_]")
ZIG_RT_DIRS = ("bin/", "libexec/")
# The Open SDK's own licence tree, and where an archive copies it.
SDK_LICENCE_TREE = MAC_SYSROOT + "/" + SDK_NAME + "/usr/share/licenses/open-sdk/"
SDK_LICENCE_COPY = "share/licenses/open-sdk/"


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


def read_sections(path, what, kind):
    """The sections of a list (--manifest, --external, --licences): {section:
    [(line number, line)]}. The sections are [linux], [windows], [macos],
    [light] and [full]; a line that starts with `#` and a blank line are
    ignored. A line before the first section, an unknown section, a section
    given twice and no section for --kind are usage errors."""
    sections = {}
    current = None
    for n, line in enumerate(read_text(path, what).split("\n"), 1):
        if line.strip() == "" or line.startswith("#"):
            continue
        if line.startswith("[") and line.endswith("]"):
            current = line[1:-1]
            if current not in KINDS:
                raise Usage(f"{what}, line {n}: an unknown section")
            if current in sections:
                raise Usage(f"{what}, line {n}: a section given twice")
            sections[current] = []
            continue
        if current is None:
            raise Usage(f"{what}, line {n}: a line before the first section")
        sections[current].append((n, line))
    if kind not in sections:
        raise Usage(f"{what} has no section for --kind {kind}")
    return sections


def hash_entries(lines, what, dot_slash=False, check_paths=True):
    """{path: hash} of [(line number, line)] in the sha256sum form. With
    dot_slash, each path starts with `./`, which is cut off. Without
    check_paths only the hashes matter (the list of an Apple SDK): a path is
    any text, and a hash listed twice is kept."""
    out = {}
    for n, line in lines:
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


def read_hashes(path, what, dot_slash=False, check_paths=True):
    """{path: hash} of a sha256sum list with no sections (--open-sdk,
    --apple-sdk); see hash_entries."""
    lines = [(n, line) for n, line in enumerate(read_text(path, what).split("\n"), 1) if line != ""]
    return hash_entries(lines, what, dot_slash, check_paths)


def read_external(path, what, kind):
    """{path: hash} of the --kind section of the external list. Every
    section is read and checked (the sha256sum form, a path at most once in
    a section); one path may have another hash in another section (the
    Linux and the macOS clang are different files at the same path)."""
    sections = read_sections(path, what, kind)
    parsed = {k: hash_entries(v, what) for k, v in sections.items()}
    return parsed[kind]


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


def read_licences(path, what, kind):
    """The paths of the --kind section of the licence list, relative to
    share/licenses/. Every section is checked; a section of an archive kind
    (linux, windows, macos) must list at least one text, a section of light
    or full may be empty."""
    sections = read_sections(path, what, kind)
    out = {}
    for k, lines in sections.items():
        paths = []
        for n, line in lines:
            problem = relative_path_problem(line)
            if problem:
                raise Usage(f"{what}, line {n}: the path has {problem}")
            paths.append(line)
        if not paths and k in ARCHIVE_KINDS:
            raise Usage(f"{what}: the section [{k}] lists no licence text")
        out[k] = paths
    return out[kind]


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
    sections = read_sections(path, what, kind)
    compiled = {k: [compile_pattern(line, what, n) for n, line in v] for k, v in sections.items()}
    return compiled[kind]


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
        self.notes = []

    def fail(self, check, path, reason):
        self.fails[check].append((path, reason))

    def note(self, check, path, text):
        """A line `note <check> <path>: <text>` (or `note <check>: <text>` with
        no path): what a rule did, never a failure and never a matched text."""
        self.notes.append((check, path, text))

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
        for c, path, text in self.notes:
            out.append(f"note {c} {esc(path)}: {text}" if path else f"note {c}: {text}")
        for c in CHECKS:
            if c in self.skipped:
                out.append(f"skip {c}: {self.skipped[c]}")
            elif not self.fails[c]:
                out.append(f"ok {c}")
        out.append(f"scan {kind}: {entries} entries, {self.total()} failures")
        return out


# ------------------------------------------------------------ the checks


def norm(component):
    """A path component as Windows unpacks it: case-insensitive, without
    trailing dots and spaces (so `.ENV`, `Id_rsa`, `.env ` and `k.PEM.` are
    the names they look like)."""
    return component.lower().rstrip(" .")


def forbidden_name(rel, name, kind):
    """Check 2: the reason, or None. Each component is compared as norm()."""
    parts = [norm(c) for c in rel.split("/")]
    low = parts[-1]
    if low == ".env" or low.startswith(".env."):
        return "an .env file"
    if low == ".git":
        return "a .git entry"
    if kind == "dir" and low in ("target", "_build"):
        return "a build directory"
    if kind == "dir" and parts[-2:] == ["docs", "artifacts"]:
        return "docs/artifacts"
    if low in (".ssh", ".aws"):
        return "a credential directory"
    if parts[-2:] == [".docker", "config.json"]:
        return "a credential file"
    if low in CRED_FILES:
        return "a credential file"
    if low.endswith(CRED_SUFFIXES) or low.startswith("id_"):
        return "a key or certificate file"
    return None


def name_rule(name):
    low = norm(name)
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


MAX_HOPS = 40


def link_problem(tree, rel, target):
    """Check links: why a symlink target is not allowed (None when it is).
    The target is resolved component by component against the tree on disk
    (`lstat` of each component); a symlink component is replaced by the
    components of its own target, relative to its directory. The OS never
    follows a link: only real directories go into the path being built."""
    if target == "":
        return "an empty target"
    if target.startswith("/"):
        return "an absolute target"
    path = rel.split("/")[:-1]  # real directories: the walk does not enter links
    todo = target.split("/")
    hops = 0
    while todo:
        comp = todo.pop(0)
        if comp in ("", "."):
            continue
        if comp == "..":
            if not path:
                return "a target that leaves the tree"
            path.pop()
            continue
        try:
            mode = os.lstat(os.path.join(tree, *path, comp)).st_mode
        except (FileNotFoundError, NotADirectoryError):
            return "a target with a component that does not exist"
        except (OSError, ValueError):
            return "a target that cannot be resolved"
        if stat.S_ISLNK(mode):
            hops += 1
            if hops > MAX_HOPS:
                return "a loop of symlinks"
            try:
                inner = os.fsdecode(os.readlink(os.path.join(tree, *path, comp)))
            except OSError:
                return "a target that cannot be resolved"
            if inner.startswith("/"):
                return "a target through an absolute symlink"
            todo = inner.split("/") + todo
        elif stat.S_ISDIR(mode):
            path.append(comp)
        elif todo:
            return "a target through something that is not a directory"
    return None


def string_forms(data, ssh_exempt, binary=False, allow=None, allowed=None):
    """Check 3 on bytes: [(label, offset)], the first match of each form. A
    binary gets BINARY_FORMS (the ssh form is its case (b) only). `allow` maps
    a label to a judge(data, start, end) that allows one match: such a form is
    looked at match by match, it fails at its first match that is not allowed,
    and the allowed ones are counted in `allowed` (label -> number)."""
    found = []
    for form in BINARY_FORMS if binary else FORMS:
        if ssh_exempt and form.label == SSH_LABEL:
            continue
        judge = (allow or {}).get(form.label)
        if judge is None:
            at = form.first(data)
            if at is not None:
                found.append((form.label, at))
            continue
        bad = None
        n = 0
        for start, end in form.matches(data):
            if judge(data, start, end):
                n += 1
            elif bad is None:
                bad = start
        if bad is not None:
            found.append((form.label, bad))
        if n and allowed is not None:
            allowed[form.label] = allowed.get(form.label, 0) + n
    return found


def z3_version_text(version):
    """The judge of check 3's IPv4 allowance: the match's whole text is the
    pinned z3 version followed by `.0`."""
    text = (version + ".0").encode("ascii")

    def judge(data, start, end):
        return data[start:end] == text

    return judge


def llvm_mingw_build_dir(data, start, end):
    """The judge of check 3's home directory path allowance in libexec/z3.exe:
    at the match, exactly one of LLVM_MINGW_DIRS, then one file name
    (`[A-Za-z0-9_.-]+`, not `.` and without `..`), then the end of the string
    (a zero byte, or the end of the file). The string starts at the match: the
    byte before it is a zero byte, or the match is at the start of the file.
    These are C strings, as measured in the real file."""
    if start > 0 and data[start - 1] != 0:
        return False
    for prefix in LLVM_MINGW_DIRS:
        if not data.startswith(prefix, start):
            continue
        m = _FILE_NAME.match(data, start + len(prefix))
        if m is None:
            continue
        name = m.group()
        if name == b"." or b".." in name:
            continue
        if m.end() >= len(data) or data[m.end()] == 0:
            return True
    return False


def z3_allowances(rel, kind, version):
    """Check 3's allowances for one file: (for its bytes, for its UTF-16LE
    strings), each a label -> judge map, or None."""
    if kind not in ARCHIVE_KINDS or rel not in Z3_BINARIES:
        return None, None
    wide = {IPV4_LABEL: z3_version_text(version)}
    narrow = dict(wide)
    if rel == WINDOWS_Z3:
        narrow[HOME_LABEL] = llvm_mingw_build_dir
    return narrow, wide


def secret_forms(data):
    found = []
    for form in SECRETS:
        at = form.first(data)
        if at is not None:
            found.append((form.label, at))
    return found


WIDE_RUN = re.compile(rb"(?:[\x20-\x7e]\x00){4,}")


def wide_strings(data):
    """The UTF-16LE strings of `data`: runs of at least 4 printable ASCII
    characters, each followed by a NUL byte, at any offset, taken as ASCII.
    Returns (text, starts): the runs joined by newlines, and for each run
    (its offset in text, its offset in the file)."""
    parts = []
    starts = []
    size = 0
    for m in WIDE_RUN.finditer(data):
        run = m.group()[::2]
        starts.append((size, m.start()))
        parts.append(run)
        size += len(run) + 1
    return b"\n".join(parts), starts


def wide_offset(starts, at):
    """The file offset of offset `at` of the joined text of wide_strings."""
    i = bisect.bisect_right(starts, (at, float("inf"))) - 1
    joined, start = starts[i]
    return start + 2 * (at - joined)


def wide_forms(data, ssh_exempt, forms=None, binary=False, allow=None, allowed=None):
    """string_forms (or, with forms=SECRETS, secret_forms) on the UTF-16LE
    strings of a PE; the offset is the byte offset in the file."""
    text, starts = wide_strings(data)
    if not starts:
        return []
    if forms is None:
        found = string_forms(text, ssh_exempt, binary, allow, allowed)
    else:
        found = secret_forms(text)
    return [(label + " (UTF-16LE)", wide_offset(starts, at)) for label, at in found]


def ssh_exempt_path(rel):
    return rel.startswith(("share/licenses/", "share/examples/"))


COMPRESSED_MAGICS = (
    b"\x1f\x8b",  # gzip
    b"PK\x03\x04",  # zip
    b"PK\x05\x06",
    b"PK\x07\x08",
    b"\xfd7zXZ\x00",  # xz
    b"\x28\xb5\x2f\xfd",  # zstd
    b"7z\xbc\xaf\x27\x1c",  # 7z
    b"\x04\x22\x4d\x18",  # lz4
    b"\x02\x21\x4c\x18",  # lz4 (legacy)
    b"Rar!\x1a\x07",  # rar
    b"\x1f\x9d",  # compress
    b"LZIP",  # lzip
)
BZIP2 = re.compile(rb"BZh[0-9]")
SHF_COMPRESSED = 0x800


def elf_header(data):
    """(class, byte order, e_type, e_shoff, e_shentsize, e_shnum,
    e_shstrndx) of an ELF file, or None when the header is cut short or has
    an unknown class or byte order."""
    if len(data) < 0x34 or data[:4] != b"\x7fELF" or data[4] not in (1, 2) or data[5] not in (1, 2):
        return None
    cls = data[4]
    e = "<" if data[5] == 1 else ">"
    try:
        (etype,) = struct.unpack_from(e + "H", data, 16)
        if cls == 2:
            (shoff,) = struct.unpack_from(e + "Q", data, 0x28)
            shentsize, shnum, shstrndx = struct.unpack_from(e + "HHH", data, 0x3A)
        else:
            (shoff,) = struct.unpack_from(e + "I", data, 0x20)
            shentsize, shnum, shstrndx = struct.unpack_from(e + "HHH", data, 0x2E)
    except struct.error:
        return None
    return cls, e, etype, shoff, shentsize, shnum, shstrndx


def elf_shape_problem(data):
    """Check 6b, before readelf: why an ELF file cannot be judged (None when
    it can). An executable or shared object must have a section header table
    that lies inside the file."""
    h = elf_header(data)
    if h is None:
        return "the ELF header is cut short or invalid"
    cls, _e, etype, shoff, shentsize, shnum, _strndx = h
    if etype not in (2, 3):  # ET_EXEC, ET_DYN
        return None
    if shnum == 0:
        return "an executable or shared object with no section headers"
    if shentsize < (64 if cls == 2 else 40):
        return "section header entries that are too small"
    if shoff + shnum * shentsize > len(data):
        return "a section header table that goes past the end of the file"
    return None


def elf_sections(data):
    """[(name, flags)] of an ELF file, or [] when its section headers cannot
    be read (6b reports the shapes that matter)."""
    h = elf_header(data)
    if h is None:
        return []
    cls, e, _etype, shoff, shentsize, shnum, shstrndx = h
    fields = "IIQQQQ" if cls == 2 else "IIIIII"  # name, type, flags, addr, offset, size
    fmt = e + fields
    need = struct.calcsize(fmt)
    if shoff == 0 or shentsize < need or shoff + shentsize > len(data):
        return []

    def header(i):
        return struct.unpack_from(fmt, data, shoff + i * shentsize)

    if shnum == 0:  # the count is in the size of section 0
        shnum = header(0)[5]
    if shoff + shnum * shentsize > len(data):
        return []
    if shstrndx == 0xFFFF:  # the index is in the link of section 0
        link_at = 40 if cls == 2 else 24
        (shstrndx,) = struct.unpack_from(e + "I", data, shoff + link_at)
    strtab = b""
    if 0 < shstrndx < shnum:
        _n, _t, _f, _a, off, size = header(shstrndx)
        strtab = data[off : off + size]
    out = []
    for i in range(shnum):
        name, _typ, flags, _addr, _off, _size = header(i)
        end = strtab.find(b"\0", name)
        text = strtab[name : end if end >= 0 else len(strtab)]
        out.append((text, flags))
    return out


SHT_GNU_VERNEED = 0x6FFFFFFE


def elf_has_verneed(data):
    """True when an ELF file has a section of type SHT_GNU_verneed
    (`.gnu.version_r`): the file needs versions, so that the output of
    `readelf -V` must show them. False when it has none or when its section
    headers cannot be read (6b reports the shapes that matter)."""
    h = elf_header(data)
    if h is None:
        return False
    cls, e, _etype, shoff, shentsize, shnum, _strndx = h
    if shoff == 0 or shentsize < (64 if cls == 2 else 40):
        return False
    try:
        if shnum == 0:  # the count is in the size of section 0
            if shoff + shentsize > len(data):
                return False
            size_at = 32 if cls == 2 else 20
            fmt = "Q" if cls == 2 else "I"
            (shnum,) = struct.unpack_from(e + fmt, data, shoff + size_at)
        if shoff + shnum * shentsize > len(data):
            return False
        return any(
            struct.unpack_from(e + "I", data, shoff + i * shentsize + 4)[0] == SHT_GNU_VERNEED
            for i in range(shnum)
        )
    except (struct.error, OverflowError):
        return False


def compressed_problem(data):
    """Check 3: why a file's content cannot be checked because it is
    compressed (None when it is not)."""
    if data.startswith(COMPRESSED_MAGICS) or BZIP2.match(data):
        return "compressed; its content cannot be checked"
    if data[:4] == b"\x7fELF":
        try:
            sections = elf_sections(data)
        except (struct.error, ValueError, OverflowError):
            return None
        for name, flags in sections:
            if flags & SHF_COMPRESSED or name.startswith(b".zdebug"):
                return "an ELF section is compressed; its content cannot be checked"
    return None


def is_pe(data):
    if data[:2] != b"MZ" or len(data) < 0x40:
        return False
    (pe,) = struct.unpack_from("<I", data, 0x3C)
    return data[pe : pe + 4] == b"PE\0\0"


# The Mach-O magics: thin (32 and 64 bit) and fat (32 and 64 bit), each with the
# byte order of the file's numbers and the size of its header or table entry.
MACHO_THIN = {
    b"\xfe\xed\xfa\xce": (">", 28),  # 32 bit, big-endian
    b"\xfe\xed\xfa\xcf": (">", 32),  # 64 bit, big-endian
    b"\xce\xfa\xed\xfe": ("<", 28),  # 32 bit, little-endian
    b"\xcf\xfa\xed\xfe": ("<", 32),  # 64 bit, little-endian
}
MACHO_FAT = {
    b"\xca\xfe\xba\xbe": (">", 20, False),  # 32 bit
    b"\xca\xfe\xba\xbf": (">", 32, True),  # 64 bit
    b"\xbe\xba\xfe\xca": ("<", 20, False),  # 32 bit, little-endian
    b"\xbf\xba\xfe\xca": ("<", 32, True),  # 64 bit, little-endian
}
FAT_ARCH_MAX = 32


def is_macho(data):
    """A Mach-O binary: a magic and a plausible header. Some text files start
    with the same four bytes (a Java class file starts with the fat magic and
    has a version of 45 or more where a fat file has its number of slices).
      thin  at least one load command, and the commands fit in the file after
            the header;
      fat   1 to FAT_ARCH_MAX slices, the table fits in the file, and every
            slice (offset and size) is inside the file."""
    magic = data[:4]
    thin = MACHO_THIN.get(magic)
    if thin is not None:
        order, size = thin
        if len(data) < size:
            return False
        ncmds, sizeofcmds = struct.unpack_from(order + "II", data, 16)
        return ncmds >= 1 and sizeofcmds <= len(data) - size
    fat = MACHO_FAT.get(magic)
    if fat is None or len(data) < 8:
        return False
    order, entry, wide = fat
    (n,) = struct.unpack_from(order + "I", data, 4)
    if not 1 <= n <= FAT_ARCH_MAX or 8 + n * entry > len(data):
        return False
    for k in range(n):
        offset, size = struct.unpack_from(order + ("QQ" if wide else "II"), data, 8 + k * entry + 8)
        if offset + size > len(data):
            return False
    return True


def is_binary(data):
    """A binary, by its first bytes: ELF, Mach-O (`is_macho`: thin or fat, 32
    or 64 bit, either byte order, with a plausible header), PE (`is_pe`) or an
    `ar` archive. Check 3 searches a binary for the ssh form's case (b) only
    (and each member of an `ar` that is not a binary for all of it);
    scripts/dist-local-check.py uses the same test."""
    return data[:4] == b"\x7fELF" or is_macho(data) or is_pe(data) or data[:8] == b"!<arch>\n"


# The machines of a COFF object (x86-64, x86, ARM64, ARM64EC, ARM).
COFF_MACHINES = (0x8664, 0x014C, 0xAA64, 0xA641, 0x01C4)
# The `ar` members that are tables, not files: the symbol tables (GNU, COFF,
# BSD) and the long-name table. The two ARM64EC and ARM64X tables of
# SPECIAL_MEMBERS (`/<ECSYMBOLS>/`, `/<HYBRIDMAP>/`) are left out of this
# list on purpose: a member with one of those names is scanned as text, the
# stricter choice. The classes of members go by name and first bytes; see
# section 10.5 of docs/design/23-distribution.md for what that does not cover.
TABLE_MEMBERS = (
    "/",
    "//",
    "/SYM64/",
    "__.SYMDEF",
    "__.SYMDEF SORTED",
    "__.SYMDEF_64",
    "__.SYMDEF_64 SORTED",
)


def is_binary_member(name, payload):
    """A member of an `ar` archive that is a binary: ELF, a plausible Mach-O,
    a COFF object or short import object, LLVM bitcode (plain or in its
    wrapper), or one of the tables. Any other member is text."""
    if name in TABLE_MEMBERS:
        return True
    if payload[:4] == b"\x7fELF" or is_macho(payload):
        return True
    if len(payload) >= 2 and struct.unpack_from("<H", payload, 0)[0] in COFF_MACHINES:
        return True
    return payload[:4] in (b"\x00\x00\xff\xff", b"BC\xc0\xde", b"\xde\xc0\x17\x0b")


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


class NameBad(Exception):
    """A member name that cannot be read."""


# The members of an `ar` archive whose names start with `/` and are not a
# long name: the symbol tables (GNU `/` and `/SYM64/`, the two COFF linker
# members `/`), the long-name table `//`, and the COFF tables of ARM64EC and
# ARM64X. Any other name that starts with `/` is unreadable (fail closed).
SPECIAL_MEMBERS = ("/", "//", "/SYM64/", "/<ECSYMBOLS>/", "/<HYBRIDMAP>/")


def archive_members(ck, data):
    """[(name, payload)] of an `ar` archive, the names resolved: a GNU or COFF
    long name (`/<offset>` into the `//` member; it ends at the first NUL, or
    at `/` and a newline), a BSD long name (`#1/<n>`) or a name ending in `/`.
    Raises ck.Bad, or NameBad for a long name that cannot be read."""
    raw = ck.archive_members(data)
    table = next((p for n, p in raw if n == "//"), None)
    out = []
    for name, payload in raw:
        if name.startswith("#1/"):
            name, payload = ck.bsd_member(name, payload)
        elif name in SPECIAL_MEMBERS:
            pass
        elif whole(r"/[0-9]+", name):
            start = int(name[1:])
            if table is None or start >= len(table):
                raise NameBad
            stops = [i for i in (table.find(b"\0", start), table.find(b"/\n", start)) if i >= 0]
            end = min(stops) if stops else len(table)
            name = table[start:end].decode("latin-1")
        elif name.startswith("/"):
            # Not a special member and not `/<offset>`: no ar writes it.
            raise NameBad
        elif name.endswith("/"):
            name = name[:-1]
        out.append((name, payload))
    return out


def z3_banner_at(data, start):
    """The bytes at `start` are exactly z3's banner, and the next byte is a
    newline, a zero byte or the end of the file (the banner is one string)."""
    end = start + len(Z3_BANNER)
    return data.startswith(Z3_BANNER, start) and (end >= len(data) or data[end] in (0x0A, 0))


def pe_copyright(rel, data, rep, banner_allowed):
    """Check 4d's copyright string in a PE: the first match fails. With
    `banner_allowed` (libexec/z3.exe of an archive kind) each match is judged
    alone: one whose bytes are exactly Z3_BANNER and then a newline, a zero
    byte or the end of the file is allowed and counted in a note, and the
    first other one fails."""
    if not banner_allowed:
        at = find_copyright(data)
        if at is not None:
            rep.fail("4d", rel, f"PE: Microsoft copyright string at offset {at}")
        return
    bad = None
    n = 0
    for start, _end in find_copyrights(data):
        if z3_banner_at(data, start):
            n += 1
        elif bad is None:
            bad = start
    if bad is not None:
        rep.fail("4d", rel, f"PE: Microsoft copyright string at offset {bad}")
    if n:
        rep.note("4d", rel, f"{n} Microsoft copyright {'match is' if n == 1 else 'matches are'} z3's own banner (allowed)")


def check_4d(rel, data, rep, banner_allowed=False):
    ck = checker()
    low = rel.lower()
    archive = data[:8] == b"!<arch>\n"
    if data[:8] == b"!<thin>\n":
        rep.fail("4d", rel, "thin archive: its members are not in the file")
    if archive:
        try:
            members = archive_members(ck, data)
        except NameBad:
            rep.fail("4d", rel, "unreadable member name")
            members = []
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
        pe_copyright(rel, data, rep, banner_allowed)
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

    def needs(self, path, data=None):
        """Needs(...) of an ELF file: the largest GLIBC_, GLIBCXX_ and CXXABI_
        versions it needs (tuples or None), the largest GCC_ one (information
        only), the names that start with GLIBC_, GLIBCXX_ or CXXABI_ but are
        not numbered versions (`refused`), or the error text.

        Only the version needs are read: the entries of `.gnu.version_r`, which
        `readelf -V` prints after the line `Version needs section ...` as
        `<offset>: Version: 1  File: libc.so.6  Cnt: 2` and, under it, one
        `<offset>:   Name: GLIBC_2.34  Flags: none  Version: 3` line per needed
        version (the `Name:` of each entry under a `File:` line). The version
        definitions (`Version definition section ...`, what the file itself
        defines) and the symbol versions do not count.

        The reader fails closed: when the file has a section of type
        SHT_GNU_verneed, the output must have the `Version needs section`
        header, the `Name:` lines under each `File:` line must be as many as
        its `Cnt:`, and a `Name index:` line (binutils prints it for an
        invalid name offset) is an error. The header's own count (`contains N
        entry/entries:`) must be there and equal the number of `File:` lines
        under it (`contains 0 entries` with no `File:` line passes). A file
        without that section needs no version, and its output is not held to
        any of this.

        `data` is the content of the file when the caller has it (it is then
        not read a second time); with None the file is read here."""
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
            return Needs(None, None, None, None, (), "readelf did not finish")
        except OSError as e:
            raise Usage(f"cannot run readelf: {e.strerror}")
        if r.returncode != 0:
            return Needs(None, None, None, None, (), f"readelf failed (exit {r.returncode})")
        if r.stderr:
            return Needs(None, None, None, None, (), "readelf reported a problem with the file")
        if data is None:
            try:
                with open(path, "rb") as f:
                    data = f.read()
            except OSError as e:
                return Needs(None, None, None, None, (), f"cannot read the file: {e.strerror}")
        has_verneed = elf_has_verneed(data)
        maxima = {"GLIBC": None, "GLIBCXX": None, "CXXABI": None, "GCC": None}
        refused = []
        in_needs = False
        in_file = False
        saw_header = False
        declared = None  # the `Cnt:` of the `File:` line being read
        counted = 0  # the `Name:` lines under it
        entries = None  # the count of the header of the section being read
        files = 0  # the `File:` lines under that header

        def section_unfinished():
            # The error of a section whose `File:` lines are not its header's count.
            if in_needs and has_verneed and entries is not None and files != entries:
                return (
                    f"readelf's version needs are not recognised: the header says "
                    f"{entries} entries and the section has {files} File lines"
                )
            return None

        def unfinished():
            # The error of a `File:` line whose `Name:` lines are not `Cnt:`.
            if declared is not None and has_verneed and counted != declared:
                return (
                    f"readelf's version needs are not recognised: a File line says "
                    f"Cnt: {declared} and has {counted} Name lines"
                )
            return None

        for line in r.stdout.decode("ascii", "replace").split("\n"):
            if line.startswith("Version needs section"):
                problem = unfinished() or section_unfinished()
                if problem:
                    return Needs(None, None, None, None, (), problem)
                in_needs = True
                in_file = False
                saw_header = True
                declared = None
                files = 0
                count = re.search(r"\bcontains ([0-9]+) entr(?:y|ies):\s*$", line)
                entries = int(count.group(1)) if count else None
                if has_verneed and entries is None:
                    return Needs(
                        None,
                        None,
                        None,
                        None,
                        (),
                        "readelf's version needs are not recognised: the 'Version needs section' header has no entry count",
                    )
                continue
            if line.startswith("Version "):  # another section: definitions, symbols
                problem = unfinished() or section_unfinished()
                if problem:
                    return Needs(None, None, None, None, (), problem)
                in_needs = False
                declared = None
                continue
            if not in_needs:
                continue
            if re.search(r"\bName index: ", line):
                return Needs(
                    None, None, None, None, (), "readelf's version needs are not recognised: a Name index line (an invalid name offset)"
                )
            if re.search(r"\bFile: ", line):
                problem = unfinished()
                if problem:
                    return Needs(None, None, None, None, (), problem)
                in_file = True
                files += 1
                cnt = re.search(r"\bCnt: ([0-9]+)\s*$", line)
                declared = int(cnt.group(1)) if cnt else None
                counted = 0
                if has_verneed and declared is None:
                    return Needs(
                        None, None, None, None, (), "readelf's version needs are not recognised: a File line has no Cnt"
                    )
                continue
            m = re.search(r"\bName: (\S+)", line)
            if not (in_file and m):
                continue
            counted += 1
            name = m.group(1)
            v = whole(r"(GLIBC|GLIBCXX|CXXABI|GCC)_([0-9]+(?:\.[0-9]+)*)", name)
            if v:
                ver = tuple(int(x) for x in v.group(2).split("."))
                old = maxima[v.group(1)]
                maxima[v.group(1)] = ver if old is None or ver > old else old
            elif name.startswith(("GLIBC_", "GLIBCXX_", "CXXABI_")) and name not in refused:
                refused.append(name)
        problem = unfinished() or section_unfinished()
        if problem:
            return Needs(None, None, None, None, (), problem)
        if has_verneed and not saw_header:
            return Needs(
                None,
                None,
                None,
                None,
                (),
                "readelf's version needs are not recognised: the file has a .gnu.version_r section, "
                "but the output has no 'Version needs section' header (a translated readelf?)",
            )
        return Needs(maxima["GLIBC"], maxima["GLIBCXX"], maxima["CXXABI"], maxima["GCC"], tuple(refused), None)


Needs = collections.namedtuple("Needs", "glibc glibcxx cxxabi gcc refused error")


def dotted(v):
    return ".".join(str(x) for x in v)


def refused_text(name):
    """Why a version name that is not a numbered GLIBC_, GLIBCXX_ or CXXABI_
    version fails 6b."""
    # The name is the file's own text: only plain characters, and not too long.
    name = re.sub(r"[^A-Za-z0-9_.+-]", "?", name)[:64]
    if name == "GLIBC_ABI_DT_RELR":
        return (
            f"needs {name}, which needs glibc 2.36 or later (the linker's "
            "-z pack-relative-relocs); the floor is glibc " + dotted(GLIBC_MAX)
        )
    return f"needs {name}, a version name that is not numbered, so that it cannot be held to the floor"


def needs_problems(n):
    """[(kind, text)] for a Needs result that has no error: the versions above
    the floors (kind `glibc`, `glibcxx` or `cxxabi`) and the refused names
    (kind `refused`). The floors are GLIBC_2.34, GLIBCXX_3.4.30 and
    CXXABI_1.3.13."""
    out = []
    for kind, found, limit in (
        ("glibc", n.glibc, GLIBC_MAX),
        ("glibcxx", n.glibcxx, GLIBCXX_MAX),
        ("cxxabi", n.cxxabi, CXXABI_MAX),
    ):
        if found is not None and found > limit:
            out.append((kind, f"needs {kind.upper()}_{dotted(found)} (the floor is {dotted(limit)})"))
    for name in n.refused:
        out.append(("refused", refused_text(name)))
    return out


def check_6b(rel, path, data, readelf, rep):
    problem = elf_shape_problem(data)
    if problem:
        rep.fail("6b", rel, problem)
        return
    n = readelf.needs(path, data)
    if n.error:
        rep.fail("6b", rel, n.error)
        return
    for _kind, text in needs_problems(n):
        rep.fail("6b", rel, text)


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


def archive_texts(kind, entries, zig_rt=False):
    """Check 6 of an archive kind: the paths it must hold, each with the
    reason that a failure gives; the directory that must hold a text.
    `zig_rt`: a file of bin/ or libexec/ holds a name of zig's compiler_rt."""
    if kind not in ARCHIVE_KINDS:
        return [], None
    rels = {e.rel for e in entries}
    lic = "a licence text of every archive of this kind, 23 section 8.4"
    out = [("README.txt", "every archive has README.txt, 23 section 8.2")]
    out += [(f"share/licenses/cirka/{f}", lic) for f in ("LICENSE-MIT", "LICENSE-APACHE")]
    out.append(("share/licenses/rust/COPYRIGHT-library.html", lic))
    out += [(f"share/licenses/llvm-project/{p}/LICENSE.TXT", lic) for p in LLVM_PARTS[kind]]
    if kind in ("linux", "windows") or "lib/cirka/sysroot/x86_64-w64-mingw32" in rels:
        out += [(f"share/licenses/mingw-w64/{t}", "a text of the mingw-w64 files, 23 section 4.5") for t in MINGW_TEXTS]
    if kind in ("linux", "macos") or MAC_SYSROOT in rels:
        out += [
            (f"share/licenses/open-sdk/{t}", "a text or the source offer of the Open SDK, 23 section 5.6")
            for t in OPEN_SDK_TEXTS
        ]
    if kind == "macos" or zig_rt:
        out += [
            (f"share/licenses/zig/{t}", "zig's compiler_rt is in the archive (the macos kind, or a file of bin/ or libexec/ has its names), 23 section 8.4")
            for t in ZIG_TEXTS
        ]
    if libexec_z3(rels):
        out.append(("share/licenses/z3/LICENSE.txt", "libexec/ holds z3, 23 section 8.4"))
    if WINDOWS_Z3 in rels:
        out.append((Z3_PATCHES, f"{WINDOWS_Z3} is built from z3's source with replacements, 23 sections 3 and 8.4"))
    return out, (RUST_TEXT_DIR, lic)


def libexec_z3(rels):
    """The entries of libexec/ (directly in it) whose name starts with z3."""
    return [r for r in rels if r.startswith("libexec/") and "/" not in r[8:] and r[8:].lower().startswith("z3")]


def check_z3_texts(entries, rep):
    """Check 6 of an archive kind (FEAT-0347 R6c): share/licenses/z3/ holds the
    texts of the z3 that libexec/ ships, and nothing when it ships none; the
    patch note PATCHES.txt belongs to libexec/z3.exe alone (the Windows z3,
    built from source; the other archives take z3's own builds)."""
    rels = {e.rel for e in entries}
    texts = [e.rel for e in entries if e.rel.startswith(Z3_TEXT_DIR + "/") and e.kind != "dir"]
    z3 = libexec_z3(rels)
    if texts and not z3:
        rep.fail("6", Z3_TEXT_DIR, f"holds {len(texts)} text(s) of z3, but libexec/ has no z3: texts of something the archive does not ship")
    elif z3 and WINDOWS_Z3 not in rels and Z3_PATCHES in rels:
        rep.fail("6", Z3_PATCHES, f"is there, but libexec/ has no z3.exe (the note is on the replacements in the source of {WINDOWS_Z3})")


def check_text_file(tree, rel, reason, rep):
    """Check 6 of one path: a non-empty regular file (a link is not one)."""
    try:
        st = os.lstat(os.path.join(tree, *rel.split("/")))
    except FileNotFoundError:
        rep.fail("6", rel, f"missing ({reason})" if reason else "missing")
        return
    except NotADirectoryError:
        rep.fail("6", rel, f"missing ({reason})" if reason else "missing")
        return
    except OSError as ex:
        raise Usage(f"cannot look at a licence text: {ex.strerror}")
    if not stat.S_ISREG(st.st_mode):
        rep.fail("6", rel, "not a regular file")
    elif st.st_size == 0:
        rep.fail("6", rel, "empty")


def check_sdk_licence_copies(tree, entries, seen, rep):
    """Check 6, the Open SDK's licence tree: when the tree holds
    lib/cirka/sysroot/macos/<sdk>/usr/share/licenses/open-sdk/, every regular
    file of it is also a regular file of share/licenses/open-sdk/ with the same
    bytes (23 sections 8.2 and 8.4). A path that the scan has already asked for
    (`seen`) and found missing is not named twice."""
    for e in entries:
        if e.kind != "file" or not e.rel.startswith(SDK_LICENCE_TREE):
            continue
        rel = SDK_LICENCE_COPY + e.rel[len(SDK_LICENCE_TREE) :]
        try:
            st = os.lstat(os.path.join(tree, *rel.split("/")))
        except (FileNotFoundError, NotADirectoryError):
            if rel not in seen:
                rep.fail("6", rel, "missing (the Open SDK's licence tree is copied whole, 23 section 8.4)")
            continue
        except OSError as ex:
            raise Usage(f"cannot look at a licence text: {ex.strerror}")
        if not stat.S_ISREG(st.st_mode):
            if rel not in seen:
                rep.fail("6", rel, "not a regular file")
        elif read_bytes(os.path.join(tree, *rel.split("/"))) != read_bytes(e.path):
            rep.fail("6", rel, "differs from the Open SDK's own copy")


def member_ssh_forms(ck, rel, data, rep):
    """Check 3 in an `ar` file: each member that is not itself a binary
    (`is_binary_member`) gets the full ssh form on its own bytes, as a text
    file does. A file that cannot be read is a failure of check 4d, not
    repeated here. A finding names the member by its number."""
    try:
        members = archive_members(ck, data)
    except (NameBad, ck.Bad, ValueError, struct.error):
        return
    ssh = next(f for f in FORMS if f.label == SSH_LABEL)
    for i, (name, payload) in enumerate(members, 1):
        if is_binary_member(name, payload):
            continue
        at = ssh.first(payload)
        if at is not None:
            rep.fail("3", rel, f"archive member {i}: {SSH_LABEL} at offset {at}")


def allowance_notes(rel, allowed, rep):
    """The notes of check 3's allowances in one file (counts, never a text)."""
    n = allowed.get(IPV4_LABEL, 0)
    if n:
        rep.note("3", rel, f"{n} IPv4-form {'match is' if n == 1 else 'matches are'} z3's pinned version text (allowed)")
    n = allowed.get(HOME_LABEL, 0)
    if n:
        rep.note(
            "3",
            rel,
            f"{n} home-directory-path {'match is a file name' if n == 1 else 'matches are file names'} in llvm-mingw's build directory (allowed)",
        )


def scan(args):
    tree = os.path.abspath(args.tree)
    if not os.path.isdir(tree):
        raise Usage("--tree is not a directory")
    if args.z3_version is not None and not whole(r"[0-9]+\.[0-9]+\.[0-9]+", args.z3_version):
        raise Usage("--z3-version is not three numbers separated by dots")
    if args.kind in ARCHIVE_KINDS and args.z3_version is None:
        raise Usage(f"--z3-version is required for --kind {args.kind} (the pinned z3 version, dist/pins.toml)")
    patterns = read_manifest(args.manifest, "--manifest", args.kind)
    external = read_external(args.external, "--external", args.kind)
    open_sdk = read_hashes(args.open_sdk, "--open-sdk", dot_slash=True)
    open_links = read_symlinks(args.open_sdk_symlinks, "--open-sdk-symlinks")
    licences = read_licences(args.licences, "--licences", args.kind)
    zig_rt = False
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
    rep.note("3", None, BINARY_NOTE)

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
            why = link_problem(tree, rel, target)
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

        if e.kind != "file" and rel in external:
            rep.fail("3", rel, "listed in the external list but not a regular file")
        if e.kind == "link" and not passes_4b:
            forms = string_forms(target.encode("utf-8", "surrogateescape"), ssh_exempt_path(rel))
            for label, _off in forms:
                rep.fail("3", rel, f"symlink target text: {label}")

        if e.kind != "file":
            continue

        pinned = external.get(rel)
        if pinned is not None and pinned != digest:
            rep.fail("3", rel, "the hash differs from the external list")
        if pinned is None and not passes_4b:
            exempt = ssh_exempt_path(rel)
            binary = is_binary(data)
            narrow, wide = z3_allowances(rel, args.kind, args.z3_version)
            allowed = {}
            why = compressed_problem(data)
            if why:
                rep.fail("3", rel, why)
            for label, off in string_forms(data, exempt, binary, narrow, allowed):
                rep.fail("3", rel, f"{label} at offset {off}")
            for label, off in secret_forms(data):
                rep.fail("5", rel, f"{label} at offset {off}")
            if is_pe(data):
                for label, off in wide_forms(data, exempt, None, binary, wide, allowed):
                    rep.fail("3", rel, f"{label} at offset {off}")
                for label, off in wide_forms(data, exempt, SECRETS):
                    rep.fail("5", rel, f"{label} at offset {off}")
            allowance_notes(rel, allowed, rep)
            if binary and not exempt and data[:8] == b"!<arch>\n":
                member_ssh_forms(checker(), rel, data, rep)
        if apple is not None and not passes_4b and data and digest in apple:
            rep.fail("4c", rel, "the same bytes as a file of an Apple SDK")
        low = name.lower()
        if low.endswith((".lib", ".a")) or is_pe(data) or data[:8] in (b"!<arch>\n", b"!<thin>\n"):
            check_4d(rel, data, rep, args.kind in ARCHIVE_KINDS and rel == WINDOWS_Z3)
        if data[:4] == b"\x7fELF":
            check_6b(rel, e.path, data, readelf, rep)
        if not zig_rt and rel.startswith(ZIG_RT_DIRS) and ZIG_RT_NAME.search(data):
            zig_rt = True

    # A listed external path must be in the tree (a regular file, checked
    # above): the list has one section per archive kind, so it is exact.
    present = {e.rel for e in entries}
    for rel in sorted(external, key=lambda r: r.encode("utf-8", "surrogateescape")):
        if rel not in present:
            rep.fail("3", rel, "listed in the external list but not in the tree")

    wanted, text_dir = archive_texts(args.kind, entries, zig_rt)
    seen = set()
    for lic in licences:
        rel = "share/licenses/" + lic
        seen.add(rel)
        check_text_file(tree, rel, None, rep)
    for rel, reason in wanted:
        if rel not in seen:
            seen.add(rel)
            check_text_file(tree, rel, reason, rep)
    if args.kind in ARCHIVE_KINDS:
        check_sdk_licence_copies(tree, entries, seen, rep)
        check_z3_texts(entries, rep)
    if text_dir:
        d, reason = text_dir
        found = [
            e
            for e in entries
            if e.kind == "file" and e.rel.startswith(d + "/") and "/" not in e.rel[len(d) + 1 :]
            and os.lstat(e.path).st_size > 0
        ]
        if not found:
            rep.fail("6", d, f"holds no licence text ({reason})")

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
    ap.add_argument(
        "--z3-version",
        help="the pinned z3 version (N.N.N), required for the archive kinds: check 3 allows its version text in libexec/z3 and libexec/z3.exe",
    )
    args = ap.parse_args(argv)
    try:
        return scan(args)
    except Usage as e:
        print(f"dist-scan: {e}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
