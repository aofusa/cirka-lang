#!/usr/bin/env python3
"""The count-only check of the remote values before a Release is published
(FEAT-0347 R7b1; docs/design/23-distribution.md section 10.5). Standard library
only; nothing in the archives is executed and nothing is extracted to disk.

    python3 -I -B scripts/dist-local-check.py --env FILE [--pinned LIST]... ARCHIVE_OR_DIR...

The supervisor runs it on the host that has the real env file, on the archives
to publish, before they are published (R8's runbook calls it). CI never runs it
with real values: the tests give it a fake env file.

The values. From the env file, only the keys that start with CIRKA_REMOTE_, in
the file's order: `KEY=VALUE` lines, with one pair of surrounding quotes
stripped from the value; comments, blank lines and other keys are ignored.

What is searched: every regular file of each argument, and every entry's path.
An argument is an archive (.tar.xz, .tar.gz, .zip), read in memory, or an
unpacked directory, walked without following links. A link's target text is
searched as text.

A match: the value, case-insensitively, as a whole token (the character before
and the character after, where there is one, is not an ASCII letter or digit);
in a file's bytes as UTF-8 and as UTF-16LE, and in an entry's path; for a value
with backslashes, also with each backslash turned into a slash, and with each
backslash doubled (escaped strings). One rule for every value, whatever it is.

Three kinds of file. A binary is recognised by its first bytes, with the test
of scripts/dist-scan.py (`is_binary`: ELF, Mach-O, PE, ar).
  tolerant binaries  a binary whose SHA-256 is in a --pinned list (sha256sum
                     lines; sections and comments allowed; only the hashes are
                     used), and the z3 binaries: the path is <top>/libexec/z3
                     or <top>/libexec/z3.exe with exactly one component <top>
                     (the archive's top directory; for a directory argument,
                     the path relative to it, the directory the archive was
                     unpacked into)
  our binaries       every other binary (cirka, the runtimes, ...)
  text files         everything else

A string is a run of 8 or more string characters, the match included. String
characters are the printable ASCII bytes (0x20 to 0x7E) and the bytes from
0x80 on (UTF-8); in UTF-16LE, the code units from 0x20 on, except 0x7F to 0x9F.

What fails (the key's count): every match in a text file, in a path and in a
link target; every match in our binaries, inside a string or not; a match
inside a string in a tolerant binary. So a match that fills a string by itself
fails in every file. What does not fail: a match outside strings in a
tolerant binary (a coincidence of the bytes of upstream machine code or data);
it is counted on the binary-data line.

Output, and nothing else: one line per key, `<KEY>: <n> files` (the entries
with a failing match of that key), or `<KEY>: empty, not searched`; then
`binary data outside strings in pinned files and z3: <b> files` (the tolerant
binaries with a match of any value outside strings; not a failure); then
`checked: <files> files, <entries> entries in <k> arguments`. It never prints a
value, a path, a file name or any context, in the output or in an error
message: a usage error names the argument, not its content.

Exit status: 0 when every count is 0; 1 when any is not; 2 on a usage error
(no env file, no argument, an argument that cannot be read).
"""

import hashlib
import importlib.util
import os
import re
import stat
import sys
import tarfile
import zipfile

sys.dont_write_bytecode = True

KEY_PREFIX = "CIRKA_REMOTE_"
STRING_MIN = 8
Z3_NAMES = ("z3", "z3.exe")


class Usage(Exception):
    """A usage error: exit 2, one line that names the argument."""


def whole(rx, text, flags=0):
    """rx over all of text: the result of a search for rx anchored at both
    ends (None when the whole text does not fit it), as in scripts/dist-scan.py."""
    if isinstance(rx, (str, bytes)):
        rx = re.compile(rx, flags)
    start, end = (r"\A(?:", r")\Z") if isinstance(rx.pattern, str) else (rb"\A(?:", rb")\Z")
    return re.compile(start + rx.pattern + end, rx.flags).search(text)


def is_token_char(b):
    """A byte that a whole-token match may not touch: an ASCII letter or digit."""
    return whole(rb"[A-Za-z0-9]", bytes([b])) is not None


_scan = []


def dist_scan():
    """scripts/dist-scan.py, loaded by path for its `is_binary`."""
    if not _scan:
        here = os.path.dirname(os.path.abspath(__file__))
        spec = importlib.util.spec_from_file_location("dist_scan", os.path.join(here, "dist-scan.py"))
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        _scan.append(module)
    return _scan[0]


# ------------------------------------------------------------------ inputs


def read_env(path):
    """[(key, value)] of the CIRKA_REMOTE_ keys, in the file's order (a key
    given twice keeps its first place and its last value)."""
    try:
        with open(path, "rb") as f:
            text = f.read().decode("utf-8")
    except (OSError, UnicodeDecodeError):
        raise Usage("--env: the file cannot be read as UTF-8 text")
    values = {}
    for raw in text.split("\n"):
        # As scripts/env.sh reads the file: leading white space and `export `
        # dropped, the key up to the first `=`, the value after it.
        line = raw.lstrip()
        if line == "" or line.startswith("#"):
            continue
        if line.startswith("export "):
            line = line[len("export ") :]
        key, sep, value = line.partition("=")
        if not sep or whole(r"[A-Za-z0-9_]+", key) is None or not key.startswith(KEY_PREFIX):
            continue
        value = value.strip()
        if len(value) >= 2 and value[0] == value[-1] and value[0] in "\"'":
            value = value[1:-1]
        values[key] = value
    return list(values.items())


def read_pinned(path, n):
    """The hashes of a --pinned list (the paths are not used)."""
    try:
        with open(path, "rb") as f:
            text = f.read().decode("utf-8")
    except (OSError, UnicodeDecodeError):
        raise Usage(f"--pinned list {n}: cannot be read as UTF-8 text")
    out = set()
    for i, line in enumerate(text.split("\n"), 1):
        if line.strip() == "" or line.startswith("#"):
            continue
        if line.startswith("[") and line.endswith("]"):
            continue
        m = whole(r"([0-9a-f]{64})  (.+)", line, re.S)
        if m is None:
            raise Usage(f"--pinned list {n}, line {i}: not a sha256sum line")
        out.add(m.group(1))
    return out


def parse_args(argv):
    env = None
    pinned = []
    targets = []
    i = 0
    while i < len(argv):
        a = argv[i]
        if a in ("--env", "--pinned"):
            if i + 1 >= len(argv):
                raise Usage(f"{a} needs a file")
            if a == "--env":
                if env is not None:
                    raise Usage("--env is given twice")
                env = argv[i + 1]
            else:
                pinned.append(argv[i + 1])
            i += 2
        elif a == "--":
            targets.extend(argv[i + 1 :])
            break
        elif a.startswith("-"):
            raise Usage(f"argument {i + 1}: an unknown option")
        else:
            targets.append(a)
            i += 1
    if env is None:
        raise Usage("no --env file")
    if not targets:
        raise Usage("no archive or directory to check")
    return env, pinned, targets


# ----------------------------------------------------------------- entries


class Entry:
    """One entry of an argument: its path (relative, `/`-separated), its kind
    (dir, file, link, other) and its data (the bytes of a file, the target
    text of a link as UTF-8 bytes)."""

    __slots__ = ("path", "kind", "data")

    def __init__(self, path, kind, data=b""):
        self.path = path
        self.kind = kind
        self.data = data


def archive_entries(path, n):
    """The entries of an archive, read in memory."""
    low = path.lower()
    try:
        if low.endswith(".zip"):
            with zipfile.ZipFile(path) as z:
                for info in z.infolist():
                    name = info.filename.rstrip("/")
                    if info.is_dir():
                        yield Entry(name, "dir")
                    elif stat.S_ISLNK(info.external_attr >> 16):
                        yield Entry(name, "link", z.read(info))
                    else:
                        yield Entry(name, "file", z.read(info))
            return
        mode = "r:xz" if low.endswith(".tar.xz") else "r:gz"
        with tarfile.open(path, mode) as t:
            for m in t:
                name = m.name.rstrip("/")
                if m.isdir():
                    yield Entry(name, "dir")
                elif m.issym() or m.islnk():
                    yield Entry(name, "link", m.linkname.encode("utf-8", "surrogateescape"))
                elif m.isreg():
                    f = t.extractfile(m)
                    yield Entry(name, "file", f.read() if f is not None else b"")
                else:
                    yield Entry(name, "other")
    except Exception:  # a corrupt or unreadable archive: never a traceback
        raise Usage(f"argument {n}: the archive cannot be read")


def dir_entries(root, n):
    """The entries below a directory, never following a link."""
    stack = [("", root)]
    while stack:
        rel, d = stack.pop()
        try:
            with os.scandir(d) as it:
                items = sorted(it, key=lambda e: e.name)
        except OSError:
            raise Usage(f"argument {n}: a directory of it cannot be read")
        for de in items:
            r = de.name if not rel else rel + "/" + de.name
            try:
                mode = de.stat(follow_symlinks=False).st_mode
                if stat.S_ISLNK(mode):
                    yield Entry(r, "link", os.fsencode(os.readlink(de.path)))
                elif stat.S_ISDIR(mode):
                    yield Entry(r, "dir")
                    stack.append((r, de.path))
                elif stat.S_ISREG(mode):
                    with open(de.path, "rb") as f:
                        yield Entry(r, "file", f.read())
                else:
                    yield Entry(r, "other")
            except OSError:
                raise Usage(f"argument {n}: an entry of it cannot be read")


def entries_of(target, n):
    low = target.lower()
    if os.path.isdir(target) and not os.path.islink(target):
        return dir_entries(target, n)
    if low.endswith((".tar.xz", ".tar.gz", ".zip")) and os.path.isfile(target):
        return archive_entries(target, n)
    raise Usage(f"argument {n}: not an archive (.tar.xz, .tar.gz, .zip) or a directory")


# ----------------------------------------------------------------- matching


class Value:
    """One value: its needles, lower-cased bytes, with their encodings."""

    def __init__(self, text):
        forms = [text]
        if "\\" in text:
            forms += [text.replace("\\", "/"), text.replace("\\", "\\\\")]
        self.narrow = []
        self.wide = []
        for f in dict.fromkeys(forms):
            self.narrow.append(f.encode("utf-8").lower())
            self.wide.append(f.encode("utf-16-le").lower())


def narrow_string(data, start, end):
    """The match [start, end) of UTF-8 bytes is inside a string: its bytes
    are string characters, and so are enough of its neighbours to make a run
    of STRING_MIN."""

    def ch(b):
        return 0x20 <= b <= 0x7E or b >= 0x80

    if not all(ch(b) for b in data[start:end]):
        return False
    run = end - start
    i = start
    while run < STRING_MIN and i > 0 and ch(data[i - 1]):
        i -= 1
        run += 1
    j = end
    while run < STRING_MIN and j < len(data) and ch(data[j]):
        j += 1
        run += 1
    return run >= STRING_MIN


def wide_string(data, start, end):
    """The same for a match of UTF-16LE code units at [start, end)."""

    def unit(k):
        u = data[k] | (data[k + 1] << 8)
        return u >= 0x20 and not 0x7F <= u <= 0x9F

    if not all(unit(k) for k in range(start, end - 1, 2)):
        return False
    run = (end - start) // 2
    i = start
    while run < STRING_MIN and i >= 2 and unit(i - 2):
        i -= 2
        run += 1
    j = end
    while run < STRING_MIN and j + 1 < len(data) and unit(j):
        j += 2
        run += 1
    return run >= STRING_MIN


def token_matches(data, low, needle, wide):
    """The offsets of the whole-token matches of `needle` (lower-case) in
    `data` (`low` is its lower-case copy). In UTF-16LE a neighbour is the
    code unit before or after."""
    out = []
    size = len(needle)
    if size == 0:
        return out
    i = low.find(needle)
    while i >= 0:
        end = i + size
        if wide:
            before = i >= 2 and data[i - 1] == 0 and is_token_char(data[i - 2])
            after = end + 1 < len(data) and data[end + 1] == 0 and is_token_char(data[end])
        else:
            before = i > 0 and is_token_char(data[i - 1])
            after = end < len(data) and is_token_char(data[end])
        if not before and not after:
            out.append((i, end))
        i = low.find(needle, i + 1)
    return out


def file_result(data, value, tolerant):
    """(fails, outside) for one value in the bytes of a file: whether a match
    fails, and whether a tolerated match (outside strings, in a tolerant
    binary) was seen."""
    low = data.lower()
    fails = outside = False
    for needles, wide, inside in ((value.narrow, False, narrow_string), (value.wide, True, wide_string)):
        for needle in needles:
            for start, end in token_matches(data, low, needle, wide):
                if not tolerant or inside(data, start, end):
                    fails = True
                else:
                    outside = True
    return fails, outside


def text_result(data, value):
    """A match anywhere in a text (a path, a link target, a text file)."""
    return file_result(data, value, False)[0]


# ------------------------------------------------------------------ the run


def z3_path(path):
    parts = path.split("/")
    return len(parts) == 3 and parts[1] == "libexec" and parts[2] in Z3_NAMES


def run(argv):
    env, pinned_lists, targets = parse_args(argv)
    values = read_env(env)
    pinned = set()
    for i, p in enumerate(pinned_lists, 1):
        pinned |= read_pinned(p, i)
    is_binary = dist_scan().is_binary
    searched = [(key, Value(v)) for key, v in values if v != ""]
    counts = {key: 0 for key, v in values if v != ""}
    binary_data = 0
    files = 0
    entries = 0
    for n, target in enumerate(targets, 1):
        for e in entries_of(target, n):
            entries += 1
            hit = set()
            outside_any = False
            path = e.path.encode("utf-8", "surrogateescape")
            for key, value in searched:
                if text_result(path, value):
                    hit.add(key)
            if e.kind == "link":
                for key, value in searched:
                    if text_result(e.data, value):
                        hit.add(key)
            elif e.kind == "file":
                files += 1
                data = e.data
                tolerant = False
                if is_binary(data):
                    tolerant = z3_path(e.path) or hashlib.sha256(data).hexdigest() in pinned
                for key, value in searched:
                    fails, outside = file_result(data, value, tolerant)
                    if fails:
                        hit.add(key)
                    if outside:
                        outside_any = True
            for key in hit:
                counts[key] += 1
            if outside_any:
                binary_data += 1
    out = []
    for key, v in values:
        out.append(f"{key}: empty, not searched" if v == "" else f"{key}: {counts[key]} files")
    out.append(f"binary data outside strings in pinned files and z3: {binary_data} files")
    out.append(f"checked: {files} files, {entries} entries in {len(targets)} arguments")
    print("\n".join(out))
    return 1 if any(counts.values()) else 0


def main(argv):
    try:
        return run(argv)
    except Usage as e:
        print(f"dist-local-check: {e}", file=sys.stderr)
        return 2
    except MemoryError:
        print("dist-local-check: out of memory", file=sys.stderr)
        return 2
    except Exception as e:  # never a traceback: it could print a path or a value
        print(f"dist-local-check: an internal error ({type(e).__name__})", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
