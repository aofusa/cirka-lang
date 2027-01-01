#!/usr/bin/env python3
"""The count-only check of the remote values before a Release is published
(FEAT-0347 R7b1; docs/design/23-distribution.md section 10.5). Standard library
only; nothing in the archives is executed and nothing is extracted to disk.

    python3 -I -B scripts/dist-local-check.py --env FILE [--pinned LIST]... ARCHIVE_OR_DIR...

The supervisor runs it on the host that has the real env file, on the archives
to publish, before they are published (R8's runbook calls it). CI never runs it
with real values: the tests give it a fake env file.

The values. From the env file, only the keys that start with CIRKA_REMOTE_, in
the order of their first line. The file is UTF-8 text (a BOM on its first line
is dropped), split into lines at CR LF, CR or LF. A comment line (its first
character after leading white space is `#`) is ignored. Any other line that
holds CIRKA_REMOTE_ anywhere must read as `KEY=VALUE` with a CIRKA_REMOTE_ key
(white space around the `=` is allowed, and an `export ` in front is dropped):
a line that does not (a zero-width space or a quote before the key, `readonly
KEY=`, another key whose value mentions the prefix) is a usage error (exit 2)
that names only its line number, never its content. An env file with no
CIRKA_REMOTE_ key is a usage error too. Lines without the prefix (other keys,
blank lines) are ignored. One pair of surrounding quotes is stripped from a
value. A key may be given on several lines: every distinct non-empty value of
every line is searched, not only the last. The inline comment of a line is cut
from the raw text after the `=`, at the first `#` that is at the start or
follows white space, and only then is the rest stripped and unquoted:
`KEY=   # set me` is an empty value. A value with such a comment is searched
both with the comment cut off and as given; when the cut leaves an open quote
(`KEY="  #abc"`), only the uncut form is searched. This is what the script
does; it does not claim to read the file as scripts/env.sh does.

What is searched: every regular file of each argument, and every entry's path.
An argument is an archive (.tar.xz, .tar.gz, .zip), read in memory, or an
unpacked directory, walked without following links. A link's target text is
searched as text. The metadata of an archive is searched as text too: of a tar
member its user and group names and every key and value of its PAX headers (the
global ones count once for the archive); of a zip the archive comment and each
entry's comment, central extra field and local-header extra field; of a
.tar.gz the file name, comment and extra field of the header of every gzip
member; of a tar the bytes from the end of its last member to the end of the
decompressed stream (so the end marker and the block that tarfile took when it
looked for a next header are searched too); of a zip every byte that no part of
its structure covers (a prefix before the first local header, a gap between
entries, the bytes after the end record). The structure of a zip: each entry's
local header, name, extra field, compressed data and data descriptor (flag bit
3, with or without the signature, 32-bit or ZIP64 sizes), the central
directory, the ZIP64 end record with its locator, and the end record with its
comment; a zip whose structure overlaps itself or points outside the file is
a usage error, as a zip that cannot be read. A match in a member's metadata
counts that member as a file; a match in the zip's archive comment or in its
uncovered bytes, the tar's global PAX headers, a gzip header or the bytes after
the tar's last member counts one file for the archive. An unpacked directory
has none.

A match: the value, case-insensitively, as a whole token (the character before
and the character after, where there is one, is not an ASCII letter or digit);
in a file's bytes as UTF-8 and as UTF-16LE, and in an entry's path; for a value
with a separator (`\\` or `/`, mixed or not), also in three forms that turn
every separator into one form: all `/`, all `\\`, and all doubled backslashes
(escaped strings). One rule for every value, whatever it is.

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

A string is a run of 8 or more string characters, the match included; the
characters are counted, not the bytes. A string character in UTF-8 is a
printable ASCII byte (0x20 to 0x7E) or a well-formed sequence of a non-ASCII
character (what Python's strict decoder accepts: no overlong form, no
surrogate, at most U+10FFFF) that is not a C1 control (U+0080 to U+009F) and
not a noncharacter (U+FDD0 to U+FDEF, U+xxFFFE, U+xxFFFF); such a sequence is
one character. Any other byte ends the run: a stray continuation byte, a lead
byte without its continuations, C0, C1, F5 to FF, 0x7F. In UTF-16LE a string
character is a code unit 0x0020 to 0x007E, a non-ASCII BMP code point that is
not a C1 control, a noncharacter or a surrogate, or a valid surrogate pair (one
character); a lone surrogate ends the run. The characters of the match must be
string characters for the match to be inside a string (machine code is full of
bytes from 0x80 on that are not well-formed text).

What fails (the key's count): every match in a text file, in a path and in a
link target; every match in our binaries, inside a string or not; a match
inside a string in a tolerant binary. So a match that fills a string by itself
fails in every file. What does not fail: a match outside strings in a
tolerant binary (a coincidence of the bytes of upstream machine code or data);
it is counted on the binary-data line.

Output, and nothing else: one line per key, `<KEY>: <n> files` (the entries
with a failing match of any value of that key), or `<KEY>: empty, not searched`
(every line for the key is empty); then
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
import struct
import sys
import tarfile
import zipfile
import zlib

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


def unquote(value):
    """One pair of surrounding quotes stripped."""
    if len(value) >= 2 and value[0] == value[-1] and value[0] in "\"'":
        return value[1:-1]
    return value


def cut_comment(raw):
    """The raw text after the `=` with its inline comment removed: cut at the
    first `#` that is at the start or follows white space (the cut is before
    that white space). Nothing is stripped or unquoted here."""
    m = re.search(r"(?:^|\s)#", raw)
    return raw if m is None else raw[: m.start()]


def open_quote(text):
    """A text that starts with a quote and does not end with the same quote
    (a cut that left an open quote)."""
    return text[:1] in ("\"", "'") and not (len(text) >= 2 and text[-1] == text[0])


# A line of the env file that sets a CIRKA_REMOTE_ key: optional white space
# and `export `, the key, optional white space, `=`, the rest.
KEY_LINE = r"[ \t]*(?:export[ \t]+)?(CIRKA_REMOTE_[A-Za-z0-9_]*)[ \t]*=(.*)"
COMMENT_LINE = r"[ \t]*#.*"
LINE_END = re.compile(r"\r\n|\r|\n")


def read_env(path):
    """[(key, [value, ...])] of the CIRKA_REMOTE_ keys, in the order of their
    first line. The file is UTF-8 text (a BOM on the first line is dropped),
    split into lines at CR LF, CR or LF. A line is a comment when its first
    character after leading white space is `#`: it is ignored. Any other line
    that holds CIRKA_REMOTE_ anywhere must read as a CIRKA_REMOTE_ key with `=`
    (after an optional `export `); a line that does not is a usage error that
    names its line number only. A file with no CIRKA_REMOTE_ key is a usage
    error too. The values of a key are every distinct non-empty value that a
    line gives it: the raw text after the `=` with its inline comment cut off
    (then stripped and unquoted; not searched when the cut leaves an open
    quote), and the value as given; the list is empty when every line for the
    key is empty."""
    try:
        with open(path, "rb") as f:
            text = f.read().decode("utf-8-sig")
    except (OSError, UnicodeDecodeError):
        raise Usage("--env: the file cannot be read as UTF-8 text")
    values = {}
    for number, line in enumerate(LINE_END.split(text), 1):
        if whole(COMMENT_LINE, line, re.S) is not None or KEY_PREFIX not in line:
            continue
        m = whole(KEY_LINE, line, re.S)
        if m is None:
            raise Usage(f"--env: line {number} cannot be read as KEY=VALUE")
        key, value = m.group(1), m.group(2)
        given = values.setdefault(key, {})
        cut = cut_comment(value).strip()
        if unquote(cut) == "":
            continue  # the whole value is a comment (or empty)
        forms = [unquote(value.strip())]
        if not open_quote(cut):
            forms.insert(0, unquote(cut))
        for v in forms:
            if v != "":
                given[v] = None
    if not values:
        raise Usage("--env: no CIRKA_REMOTE_ key")
    return [(key, list(given)) for key, given in values.items()]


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
    (dir, file, link, other), its data (the bytes of a file, the target text of
    a link as UTF-8 bytes) and its metadata (the texts that an archive holds
    about it besides its path and data; empty for a directory's entry)."""

    __slots__ = ("path", "kind", "data", "meta")

    def __init__(self, path, kind, data=b"", meta=()):
        self.path = path
        self.kind = kind
        self.data = data
        self.meta = meta


def text_bytes(text):
    return text.encode("utf-8", "surrogateescape")


def tar_meta(m, global_headers):
    """The metadata of a tar member: its user and group names and every key
    and value of its PAX headers, apart from the global ones (tarfile merges
    those into each member; they count once for the archive)."""
    out = [text_bytes(m.uname or ""), text_bytes(m.gname or "")]
    for key, value in m.pax_headers.items():
        if global_headers.get(key) != value:
            out += [text_bytes(str(key)), text_bytes(str(value))]
    return out


def gzip_header(data, pos):
    """([extra, name, comment], the offset of the deflate stream) of the gzip
    member header at `pos` (RFC 1952: FLG bits FEXTRA, FNAME, FCOMMENT, and the
    two bytes of FHCRC are skipped). Raises ValueError when it is not one."""
    head = data[pos : pos + 10]
    if len(head) != 10 or head[:2] != b"\x1f\x8b" or head[2] != 8:
        raise ValueError("not a gzip member")
    flags = head[3]
    p = pos + 10
    out = []
    if flags & 0x04:  # FEXTRA: a 2-byte little-endian length, then that many bytes
        if p + 2 > len(data):
            raise ValueError("short gzip header")
        size = data[p] | (data[p + 1] << 8)
        p += 2
        if p + size > len(data):
            raise ValueError("short gzip header")
        out.append(data[p : p + size])
        p += size
    for bit in (0x08, 0x10):  # FNAME, FCOMMENT: zero-terminated
        if flags & bit:
            z = data.find(b"\x00", p)
            if z < 0:
                raise ValueError("short gzip header")
            out.append(data[p:z])
            p = z + 1
    if flags & 0x02:  # FHCRC
        p += 2
    if p > len(data):
        raise ValueError("short gzip header")
    return out, p


def gzip_header_texts(data):
    """The texts of the headers of every member of a gzip file: the extra
    field, file name and comment of each. Each member is parsed, inflated
    (the output is dropped) to find where it ends, and its 8-byte trailer
    skipped; zero bytes after the last member are allowed, anything else that
    is not a gzip member raises ValueError."""
    out = []
    pos = 0
    while True:
        texts, p = gzip_header(data, pos)
        out.extend(texts)
        inflate = zlib.decompressobj(-zlib.MAX_WBITS)
        while not inflate.eof:
            if p >= len(data):
                raise ValueError("truncated gzip member")
            chunk = data[p : p + 65536]
            inflate.decompress(chunk)
            p += len(chunk)
        pos = p - len(inflate.unused_data) + 8
        if pos > len(data):
            raise ValueError("truncated gzip trailer")
        if pos == len(data):
            return out
        if data[pos : pos + 2] != b"\x1f\x8b":
            if data.count(0, pos) != len(data) - pos:
                raise ValueError("not a gzip member")
            return out


def zip_descriptor_len(raw, at, info):
    """The length of the data descriptor at `at` (flag bit 3): with or without
    the `PK\\x07\\x08` signature, with 32-bit or ZIP64 sizes; its sizes must
    be the entry's own."""
    raw.seek(at)
    block = raw.read(28)
    for sig in (4, 0):
        if sig and block[:4] != b"PK\x07\x08":
            continue
        for fmt in ("<LLL", "<LQQ"):
            size = struct.calcsize(fmt)
            fields = block[sig : sig + size]
            if len(fields) == size:
                _, compressed, plain = struct.unpack(fmt, fields)
                if compressed == info.compress_size and plain == info.file_size:
                    return sig + size
    raise ValueError("bad data descriptor")


def zip_layout(raw, infos):
    """([the extra field of each entry's local header], [the bytes that no
    part of the zip's structure covers]). The structure: each entry's local
    header (30 bytes, name, extra), compressed data and data descriptor, the
    central directory, the ZIP64 end record with its locator when present, and
    the end record with its comment. Raises ValueError when the structure
    overlaps itself or points outside the file."""
    raw.seek(0, 2)
    size = raw.tell()
    base = max(0, size - 0xFFFF - 22)
    raw.seek(base)
    tail = raw.read()
    k = tail.rfind(b"PK\x05\x06")  # the last end record, as zipfile finds it
    if k < 0 or k + 22 > len(tail):
        raise ValueError("no end record")
    eocd = base + k
    _, _, _, _, _, cd_size, _, comment_len = struct.unpack("<4sHHHHIIH", tail[k : k + 22])
    if eocd + 22 + comment_len > size:
        raise ValueError("the end record's comment runs past the file")
    spans = [(eocd, eocd + 22 + comment_len)]
    cd_end = eocd
    if eocd >= 76:
        raw.seek(eocd - 76)
        block = raw.read(76)
        if block[:4] == b"PK\x06\x06" and block[56:60] == b"PK\x06\x07":
            _, rest, _, _, _, _, _, _, cd_size, _ = struct.unpack("<4sQHHIIQQQQ", block[:56])
            if rest != 44:
                raise ValueError("a ZIP64 end record with extensible data")
            spans.append((eocd - 76, eocd))
            cd_end = eocd - 76
    if cd_size > cd_end:
        raise ValueError("the central directory starts before the file")
    spans.append((cd_end - cd_size, cd_end))
    extras = []
    for info in infos:
        at = info.header_offset
        raw.seek(at)
        head = raw.read(30)
        if len(head) != 30 or head[:4] != b"PK\x03\x04":
            raise ValueError("bad local header")
        flags = head[6] | (head[7] << 8)
        name_len = head[26] | (head[27] << 8)
        extra_len = head[28] | (head[29] << 8)
        raw.seek(at + 30 + name_len)
        extras.append(raw.read(extra_len))
        end = at + 30 + name_len + extra_len + info.compress_size
        if flags & 0x08:
            end += zip_descriptor_len(raw, end, info)
        spans.append((at, end))
    spans.sort()
    gaps = []
    done = 0
    for start, end in spans:
        if start < done or end < start or end > size:
            raise ValueError("the zip's structure overlaps or leaves the file")
        if start > done:
            gaps.append((done, start))
        done = end
    if done < size:
        gaps.append((done, size))
    texts = []
    for start, end in gaps:
        raw.seek(start)
        texts.append(raw.read(end - start))
    return extras, texts


def archive_entries(path, n, archive_meta):
    """The entries of an archive, read in memory. The metadata of the archive
    itself (a zip's comment and the bytes of the zip that no part of its
    structure covers, a tar's global PAX headers, the headers of every member
    of a .tar.gz, the bytes after the last tar member) is appended to
    `archive_meta`, complete once the entries have been read."""
    low = path.lower()
    try:
        if low.endswith(".zip"):
            with zipfile.ZipFile(path) as z, open(path, "rb") as raw:
                archive_meta.append(z.comment)
                infos = z.infolist()
                extras, gaps = zip_layout(raw, infos)
                archive_meta.extend(gaps)
                for info, extra in zip(infos, extras):
                    name = info.filename.rstrip("/")
                    meta = (info.comment, info.extra, extra)
                    if info.is_dir():
                        yield Entry(name, "dir", b"", meta)
                    elif stat.S_ISLNK(info.external_attr >> 16):
                        yield Entry(name, "link", z.read(info), meta)
                    else:
                        yield Entry(name, "file", z.read(info), meta)
            return
        if not low.endswith(".tar.xz"):
            with open(path, "rb") as raw:
                archive_meta.extend(gzip_header_texts(raw.read()))
        mode = "r:xz" if low.endswith(".tar.xz") else "r:gz"
        with tarfile.open(path, mode) as t:
            for m in t:
                name = m.name.rstrip("/")
                meta = tar_meta(m, t.pax_headers)
                if m.isdir():
                    yield Entry(name, "dir", b"", meta)
                elif m.issym() or m.islnk():
                    yield Entry(name, "link", text_bytes(m.linkname), meta)
                elif m.isreg():
                    f = t.extractfile(m)
                    yield Entry(name, "file", f.read() if f is not None else b"", meta)
                else:
                    yield Entry(name, "other", b"", meta)
            for key, value in t.pax_headers.items():
                archive_meta.extend((text_bytes(str(key)), text_bytes(str(value))))
            # What follows the end of the last member, to the end of the
            # decompressed stream (the end marker and anything after it): read
            # from `t.offset`, so the block that tarfile took when it looked
            # for the next header is searched too. A backward seek in a
            # compressed stream reads it again from the start.
            t.fileobj.seek(t.offset)
            archive_meta.append(t.fileobj.read())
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


def entries_of(target, n, archive_meta):
    low = target.lower()
    if os.path.isdir(target) and not os.path.islink(target):
        return dir_entries(target, n)
    if low.endswith((".tar.xz", ".tar.gz", ".zip")) and os.path.isfile(target):
        return archive_entries(target, n, archive_meta)
    raise Usage(f"argument {n}: not an archive (.tar.xz, .tar.gz, .zip) or a directory")


# ----------------------------------------------------------------- matching


class Value:
    """The values of one key: their needles, lower-cased bytes, with their
    encodings."""

    def __init__(self, texts):
        forms = []
        for text in texts:
            forms.append(text)
            if re.search(r"[\\/]", text):
                # Every separator, `\` or `/`, into one form: all `/`, all
                # `\`, all doubled backslashes (mixed values included).
                for sep in ("/", "\\", "\\\\"):
                    forms.append("".join(sep if c in "\\/" else c for c in text))
        self.narrow = []
        self.wide = []
        for f in dict.fromkeys(forms):
            self.narrow.append(f.encode("utf-8").lower())
            self.wide.append(f.encode("utf-16-le").lower())


def text_code_point(cp):
    """A code point that may be a string character: not a C1 control (U+0080
    to U+009F) and not a noncharacter (U+FDD0 to U+FDEF, U+xxFFFE, U+xxFFFF)."""
    return not (0x80 <= cp <= 0x9F or 0xFDD0 <= cp <= 0xFDEF or (cp & 0xFFFE) == 0xFFFE)


def utf8_char(data, i):
    """The length in bytes of the string character that starts at data[i]
    (UTF-8), or 0 when none does: a printable ASCII byte (0x20 to 0x7E), or a
    well-formed sequence (what Python's strict decoder accepts: no overlong
    form, no surrogate, at most U+10FFFF) of a code point that is a string
    character. A stray continuation byte, a lead byte without its
    continuations, C0, C1, F5 to FF and 0x7F are none."""
    b = data[i]
    if 0x20 <= b <= 0x7E:
        return 1
    if not 0xC2 <= b <= 0xF4:
        return 0
    size = 2 if b < 0xE0 else 3 if b < 0xF0 else 4
    try:
        ch = data[i : i + size].decode("utf-8")
    except UnicodeDecodeError:
        return 0
    return size if len(ch) == 1 and text_code_point(ord(ch)) else 0


def utf8_char_before(data, i):
    """The length of the string character that ends right before data[i]:
    the first of 1, 2, 3 and 4 bytes back that is a whole character ending
    exactly there; 0 when none."""
    for size in (1, 2, 3, 4):
        if i - size < 0:
            break
        if utf8_char(data, i - size) == size:
            return size
    return 0


def narrow_string(data, start, end):
    """The match [start, end) of UTF-8 bytes is inside a string: its own
    characters are string characters, and so are enough of its neighbours to
    make a run of STRING_MIN characters (a non-ASCII character is one)."""
    run = 0
    k = start
    while k < end:
        size = utf8_char(data, k)
        if size == 0 or k + size > end:
            return False
        k += size
        run += 1
    i = start
    while run < STRING_MIN:
        size = utf8_char_before(data, i)
        if size == 0:
            break
        i -= size
        run += 1
    j = end
    while run < STRING_MIN and j < len(data):
        size = utf8_char(data, j)
        if size == 0:
            break
        j += size
        run += 1
    return run >= STRING_MIN


def unit_at(data, k):
    return data[k] | (data[k + 1] << 8)


def wide_char(data, k):
    """The number of code units (1 or 2) of the string character that starts
    at the byte offset k (UTF-16LE), or 0 when none does: a code unit 0x0020
    to 0x007E, a non-ASCII BMP code point that is not a C1 control, a
    noncharacter or a surrogate, or a valid surrogate pair. A lone surrogate
    is none."""
    if k < 0 or k + 1 >= len(data):
        return 0
    u = unit_at(data, k)
    if 0x20 <= u <= 0x7E:
        return 1
    if u < 0xA0:
        return 0
    if 0xD800 <= u <= 0xDBFF:
        return 2 if k + 3 < len(data) and 0xDC00 <= unit_at(data, k + 2) <= 0xDFFF else 0
    if 0xDC00 <= u <= 0xDFFF:
        return 0
    return 1 if text_code_point(u) else 0


def wide_char_before(data, i):
    """The number of code units of the string character that ends right
    before the byte offset i, or 0."""
    if i < 2 or i > len(data):
        return 0
    if 0xDC00 <= unit_at(data, i - 2) <= 0xDFFF:  # a low surrogate: a pair or nothing
        return 2 if i >= 4 and wide_char(data, i - 4) == 2 else 0
    return wide_char(data, i - 2)


def wide_string(data, start, end):
    """The same for a match of UTF-16LE code units at [start, end)."""
    run = 0
    k = start
    while k < end:
        units = wide_char(data, k)
        if units == 0 or k + 2 * units > end:
            return False
        k += 2 * units
        run += 1
    i = start
    while run < STRING_MIN:
        units = wide_char_before(data, i)
        if units == 0:
            break
        i -= 2 * units
        run += 1
    j = end
    while run < STRING_MIN:
        units = wide_char(data, j)
        if units == 0:
            break
        j += 2 * units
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
    searched = [(key, Value(v)) for key, v in values if v]
    counts = {key: 0 for key, v in values if v}
    binary_data = 0
    files = 0
    entries = 0
    for n, target in enumerate(targets, 1):
        archive_meta = []
        for e in entries_of(target, n, archive_meta):
            entries += 1
            hit = set()
            outside_any = False
            path = e.path.encode("utf-8", "surrogateescape")
            for key, value in searched:
                if text_result(path, value) or any(text_result(t, value) for t in e.meta):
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
        # The archive's own metadata, known once its entries have been read.
        for key, value in searched:
            if any(text_result(t, value) for t in archive_meta):
                counts[key] += 1
    out = []
    for key, v in values:
        out.append(f"{key}: {counts[key]} files" if v else f"{key}: empty, not searched")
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
