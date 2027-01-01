#!/usr/bin/env python3
"""The pinned Linux z3 of the control line `ci-z3` (FEAT-0347, R6b;
10-testing.md section 6, 23-distribution.md section 8.3). Standard library
only (Python 3.11 or later: tomllib). Run by the test job of
.github/workflows/ci.yml:

    ci-z3.py VERSION DEST-DIR [--pins FILE] [--zip FILE]

VERSION is three dot-separated numbers; the pin is the table
[z3-VERSION.linux-x86_64] of --pins (default dist/pins.toml next to this
script), which has a `url` (https), a `size` (a whole number of bytes) and a
`sha256` (64 lower-case hex digits). With the dotted keys of TOML that table
is the chain z3-4 -> 8 -> 16 -> linux-x86_64 of the parsed file, which is how
it is read here (`pin_entry`).

The zip is downloaded over https (a redirect is followed only to https) into
a temporary file inside DEST-DIR, or, with --zip, taken from a local file (for
tests). Its size and then its SHA-256 are checked against the pin BEFORE the
zip is opened. The zip must hold exactly one member TOP/bin/z3 (one top
directory for every member of the zip, no other depth), a regular file and not
a link. Only that member is
written, as DEST-DIR/z3 with the mode 0755; the solver is linked from the
library's objects, so the file runs alone (23-distribution.md 8.3 puts the
same file in the archives as libexec/z3). The line it prints:

    ci-z3: z3 VERSION (SIZE bytes, sha256 HEX) at DEST-DIR/z3

Exit status: 0 done; 1 the zip is refused (size, SHA-256, members, download);
2 usage, or the pin is missing or malformed (the message names the table).
An older DEST-DIR/z3 is removed first, before any other check, so that no
DEST-DIR/z3 is left on any refusal or usage error (exit 1 or 2). A damaged zip
(a corrupt deflate or LZMA member, a name flagged UTF-8 that is not UTF-8, ...)
is a refusal that names the zip and the member, not a traceback.
"""

import argparse
import hashlib
import http.client
import os
import re
import stat
import sys
import time
import tomllib
import urllib.error
import urllib.parse
import urllib.request
import zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.realpath(__file__)))
DEFAULT_PINS = os.path.join(ROOT, "dist", "pins.toml")
# One number of a version: no sign, no leading zero.
NUMBER = r"(?:0|[1-9][0-9]{0,3})"
VERSION = re.compile(rf"({NUMBER})\.({NUMBER})\.({NUMBER})", re.A)
SHA256 = re.compile(r"[0-9a-f]{64}", re.A)
# The pin's url: https, no space or control character.
URL = re.compile(r"https://[^\s\x00-\x1f\x7f]+", re.A)
HOST = "linux-x86_64"
# A size above this is not a z3 (the zips are about 45 MB).
SIZE_MAX = 1 << 30
# The z3 binary inside the zip is about 40 MB; nothing above this is read.
MEMBER_MAX = 1 << 30
ATTEMPTS = 3
# Seconds between two attempts of the download (tests set it to 0).
RETRY_WAIT = 5


def whole(rx, text, flags=0):
    """rx over all of text: the result of a search for rx anchored at both
    ends (None when the whole text does not fit it). `$` alone would let a
    trailing newline through."""
    if isinstance(rx, str):
        rx = re.compile(rx, flags)
    return re.compile(r"\A(?:" + rx.pattern + r")\Z", rx.flags).search(text)


class Usage(Exception):
    """A usage or pin error: exit 2."""


class Refuse(Exception):
    """The zip or the download is refused: exit 1."""


def pin_entry(pins, version, where="pins"):
    """The entry of [z3-VERSION.linux-x86_64] in the parsed pins: {url, size,
    sha256}. TOML reads `[z3-4.8.16.linux-x86_64]` as the keys z3-4, 8, 16 and
    linux-x86_64, one inside the other."""
    m = whole(VERSION, version)
    if not m:
        raise Usage(f"{version!r} is not a version: three dot-separated numbers")
    table = f"[z3-{version}.{HOST}]"
    node = pins
    for key in (f"z3-{m.group(1)}", m.group(2), m.group(3)):
        if not isinstance(node, dict) or not isinstance(node.get(key), dict):
            raise Usage(f"{where}: no table [z3-{version}] with the archive {table}")
        node = node[key]
    group = node
    entry = group.get(HOST)
    if not isinstance(entry, dict):
        raise Usage(f"{where}: no table {table}")
    if "version" in group and group["version"] != version:
        raise Usage(f"{where}: the table [z3-{version}] says version {group['version']!r}")
    url, size, sha = entry.get("url"), entry.get("size"), entry.get("sha256")
    if not isinstance(url, str) or not whole(URL, url):
        raise Usage(f"{where}: {table} has no https `url`")
    if type(size) is not int or not 0 < size <= SIZE_MAX:
        raise Usage(f"{where}: {table} `size` is not a whole number of bytes (1 to {SIZE_MAX})")
    if not isinstance(sha, str) or not whole(SHA256, sha):
        raise Usage(f"{where}: {table} `sha256` is not 64 lower-case hex digits")
    return {"url": url, "size": size, "sha256": sha}


class HttpsOnlyRedirects(urllib.request.HTTPRedirectHandler):
    """A redirect is followed only to an https URL: the first URL is https,
    and a server must not send the download to http or ftp."""

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if urllib.parse.urlsplit(newurl).scheme.lower() != "https":
            raise Refuse(f"the download is redirected to {ascii(newurl)}, which is not https")
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def make_opener():
    return urllib.request.build_opener(HttpsOnlyRedirects())


def is_real_dir(path):
    """A directory that is not a link to one."""
    return os.path.isdir(path) and not os.path.islink(path)


def create_new(path, mode):
    """A new file `path` opened for writing: a stale file or link of that name
    is removed (a link is not followed), and the open itself refuses one that
    appears meanwhile (O_EXCL, O_NOFOLLOW). A directory of that name is
    refused by name and never removed."""
    if is_real_dir(path):
        raise Refuse(f"{path} is a directory, not a file this script writes: remove it")
    if os.path.lexists(path):
        os.unlink(path)
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_NOFOLLOW", 0), mode)
    return os.fdopen(fd, "wb")


def download(url, size, part, opener=None):
    """The file at `url` into `part`, at most `size` bytes plus one (the
    caller compares the size it got). Up to ATTEMPTS attempts, each from the
    start; after the last one failed `part` is removed. `opener` has the
    `open(request, timeout=...)` of urllib's (tests pass a fake one)."""
    req = urllib.request.Request(url, headers={"User-Agent": "ci-z3"})
    if opener is None:
        opener = make_opener()
    last = None
    for attempt in range(ATTEMPTS):
        if attempt:
            time.sleep(RETRY_WAIT)
        total = 0
        try:
            with opener.open(req, timeout=120) as r, create_new(part, 0o600) as out:
                while total <= size:
                    b = r.read(min(1 << 20, size + 1 - total))
                    if not b:
                        break
                    total += len(b)
                    out.write(b)
            return
        except Refuse:
            raise
        except (urllib.error.URLError, http.client.HTTPException, OSError, TimeoutError, ValueError) as e:
            last = e
    if os.path.lexists(part) and not is_real_dir(part):
        os.unlink(part)
    raise Refuse(f"the download of {url} failed: {last}")


def sha256_file(path):
    h = hashlib.sha256()
    n = 0
    with open(path, "rb") as f:
        while True:
            b = f.read(1 << 20)
            if not b:
                break
            n += len(b)
            h.update(b)
    return h.hexdigest(), n


def check_pinned(path, pin):
    """The size, and then the SHA-256, of the file against the pin."""
    try:
        size = os.stat(path).st_size
    except OSError as e:
        raise Refuse(f"{path}: {e}")
    if size != pin["size"]:
        raise Refuse(f"the zip is {size} bytes, the pin says {pin['size']}")
    sha, n = sha256_file(path)
    if n != pin["size"]:
        raise Refuse(f"the zip is {n} bytes when read, the pin says {pin['size']}")
    if sha != pin["sha256"]:
        raise Refuse(f"the zip's sha256 is {sha}, the pin says {pin['sha256']}")


def find_solver(zf):
    """The one member TOP/bin/z3 of the zip, as a ZipInfo."""
    found = []
    for info in zf.infolist():
        parts = info.filename.split("/")
        if len(parts) >= 2 and parts[-2:] == ["bin", "z3"]:
            found.append(info)
    if not found:
        raise Refuse("the zip has no member TOP/bin/z3")
    if len(found) > 1:
        names = ", ".join(ascii(i.filename) for i in found)
        raise Refuse(f"the zip has {len(found)} members named bin/z3: {names}")
    info = found[0]
    parts = info.filename.split("/")
    if len(parts) != 3 or not parts[0] or parts[0] in (".", ".."):
        raise Refuse(f"the member {ascii(info.filename)} is not of the form TOP/bin/z3 under one top directory")
    tops = sorted({i.filename.split("/")[0] for i in zf.infolist()})
    if len(tops) != 1:
        names = ", ".join(ascii(t) for t in tops[:5])
        raise Refuse(f"the zip has {len(tops)} top directories ({names}), not one")
    mode = info.external_attr >> 16
    kind = stat.S_IFMT(mode)
    if info.is_dir() or (kind and not stat.S_ISREG(kind)):
        raise Refuse(f"the member {ascii(info.filename)} is not a regular file (a link, a directory or a special file)")
    if info.flag_bits & 0x1:
        raise Refuse(f"the member {ascii(info.filename)} is encrypted")
    if not 0 < info.file_size <= MEMBER_MAX:
        raise Refuse(f"the member {ascii(info.filename)} is {info.file_size} bytes")
    return info


def write_solver(zf, info, dest):
    """The member into DEST/z3 with the mode 0755, through a file of its own
    name in DEST that is renamed when complete."""
    part = os.path.join(dest, ".z3.part")
    final = os.path.join(dest, "z3")
    try:
        with create_new(part, 0o755) as out:
            os.fchmod(out.fileno(), 0o755)
            total = 0
            with zf.open(info) as src:
                while True:
                    b = src.read(1 << 20)
                    if not b:
                        break
                    total += len(b)
                    if total > info.file_size:
                        raise Refuse(f"the member {ascii(info.filename)} is larger than its header says")
                    out.write(b)
            if total != info.file_size:
                raise Refuse(f"the member {ascii(info.filename)} is {total} bytes, its header says {info.file_size}")
        os.replace(part, final)
    except Refuse:
        raise
    except Exception as e:
        # Also zlib.error, lzma.LZMAError and the rest of what a damaged
        # member raises: a refusal that names the zip and the member.
        raise Refuse(
            f"the member {ascii(info.filename)} of {os.path.basename(zf.filename or '')} "
            f"cannot be read or written: {type(e).__name__}: {e}"
        )
    finally:
        if os.path.lexists(part) and not is_real_dir(part):
            os.unlink(part)


def remove_z3(dest):
    path = os.path.join(dest, "z3")
    if os.path.lexists(path):
        if os.path.isdir(path) and not os.path.islink(path):
            raise Usage(f"{path} is a directory")
        os.unlink(path)


def run(args):
    # First of all: an older solver is never left, whatever is wrong below.
    remove_z3(args.dest)
    if not whole(VERSION, args.version):
        raise Usage(f"{args.version!r} is not a version: three dot-separated numbers")
    try:
        with open(args.pins, "rb") as f:
            pins = tomllib.load(f)
    except (OSError, tomllib.TOMLDecodeError) as e:
        raise Usage(f"{args.pins}: cannot be read: {e}")
    pin = pin_entry(pins, args.version, args.pins)
    dest = args.dest
    try:
        os.makedirs(dest, exist_ok=True)
    except OSError as e:
        raise Usage(f"{dest}: {e}")
    temp = None
    try:
        if args.zip:
            path = args.zip
            if not os.path.isfile(path):
                raise Refuse(f"{path}: not a file")
        else:
            temp = os.path.join(dest, ".z3-download.part")
            download(pin["url"], pin["size"], temp)
            path = temp
        check_pinned(path, pin)
        try:
            with zipfile.ZipFile(path) as zf:
                write_solver(zf, find_solver(zf), dest)
        except Refuse:
            raise
        except (zipfile.BadZipFile, OSError) as e:
            raise Refuse(f"{os.path.basename(path)} is not a readable zip: {e}")
        except Exception as e:
            # A name flagged UTF-8 that is not, and the like, raised while the
            # directory of the zip is read.
            raise Refuse(f"{os.path.basename(path)} cannot be read: {type(e).__name__}: {e}")
    except BaseException:
        try:
            remove_z3(dest)
        except Usage:
            pass
        raise
    finally:
        if temp and os.path.lexists(temp) and not is_real_dir(temp):
            os.unlink(temp)
    print(f"ci-z3: z3 {args.version} ({pin['size']} bytes, sha256 {pin['sha256']}) at {os.path.join(dest, 'z3')}")


def main():
    ap = argparse.ArgumentParser(prog="ci-z3.py", description="The pinned Linux z3 of `ci-z3`.")
    ap.add_argument("version")
    ap.add_argument("dest")
    ap.add_argument("--pins", default=DEFAULT_PINS)
    ap.add_argument("--zip")
    args = ap.parse_args()
    try:
        run(args)
    except Usage as e:
        print(f"ci-z3: {e}", file=sys.stderr)
        sys.exit(2)
    except Refuse as e:
        print(f"ci-z3: refused: {e}", file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    main()
