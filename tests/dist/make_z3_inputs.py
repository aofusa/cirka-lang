#!/usr/bin/env python3
"""Inputs of the tests of scripts/ci-z3.py (FEAT-0347, unit R6b). Standard
library only; run as `python3 -I -B make_z3_inputs.py OUT`. Nothing here is
real: the "z3" is a few bytes of text.

OUT/<name>.zip         the fake releases (see ZIPS)
OUT/<name>.pins.toml   a pins file whose table [z3-4.8.16.linux-x86_64] has the
                       size and the SHA-256 of OUT/<name>.zip
OUT/<name>.<why>.pins.toml
                       the same with one field wrong: `size` (one more byte),
                       `sha` (the first digit changed) or `http` (an http url)
OUT/solver.bin         the bytes of the member that the good zips hold

The zips with a damaged member are made by `damaged` below: `corrupt-deflate`,
`corrupt-lzma` and `bad-utf8-name` (each has a pins file that fits it).

    make_z3_inputs.py redirect SCRIPT URL
                           what the redirect handler of SCRIPT (ci-z3.py) does
                           with a redirect to URL: `refused: ...` or
                           `followed: URL`
    make_z3_inputs.py download SCRIPT MODE DIR
                           `run` of SCRIPT with a fake opener, no network
                           (MODE: cap, retry, fail, midread, symlink); prints
                           the result and what the fake opener saw
"""

import hashlib
import importlib.util
import io
import os
import stat
import struct
import sys
import urllib.request
import warnings
import zipfile

SOLVER = b"#!/bin/sh\necho fake z3\n" + b"0123456789abcdef" * 64
TOP = "z3-4.8.16-x64-glibc-2.31"
# Mac-made and Linux-made zips say the file type in the high 16 bits of the
# external attributes, with the system byte 3 (Unix).
REG = (stat.S_IFREG | 0o755) << 16
LNK = (stat.S_IFLNK | 0o777) << 16
DIR = (stat.S_IFDIR | 0o755) << 16


def member(zf, name, data, attr=REG, compress=zipfile.ZIP_DEFLATED):
    info = zipfile.ZipInfo(name, date_time=(2021, 11, 5, 0, 0, 0))
    info.create_system = 3
    info.external_attr = attr
    info.compress_type = compress
    zf.writestr(info, data)


def make(path, members, compress=zipfile.ZIP_DEFLATED):
    with warnings.catch_warnings():
        # A name twice is what the test wants.
        warnings.simplefilter("ignore")
        with zipfile.ZipFile(path, "w") as zf:
            for name, data, attr in members:
                member(zf, name, data, attr, compress)


def zip_bytes(members, compress=zipfile.ZIP_DEFLATED):
    buf = io.BytesIO()
    make(buf, members, compress)
    return buf.getvalue()


ZIPS = {
    # What the release has: the library and the solver under one top directory.
    "good": [
        (f"{TOP}/LICENSE.txt", b"MIT\n", REG),
        (f"{TOP}/bin/libz3.a", b"not a library", REG),
        (f"{TOP}/bin/z3", SOLVER, REG),
    ],
    "two-tops": [(f"a/bin/z3", SOLVER, REG), (f"b/bin/z3", SOLVER, REG)],
    # One bin/z3, but a member under another top directory.
    "other-top": [("a/bin/z3", SOLVER, REG), ("b/README", b"x", REG)],
    "twice": [(f"{TOP}/bin/z3", SOLVER, REG), (f"{TOP}/bin/z3", SOLVER + b"x", REG)],
    "link": [(f"{TOP}/bin/z3", b"libz3.so", LNK)],
    "none": [(f"{TOP}/bin/z3.txt", SOLVER, REG), (f"{TOP}/bin/other", SOLVER, REG)],
    "deep": [(f"{TOP}/x/bin/z3", SOLVER, REG)],
    "no-top": [("bin/z3", SOLVER, REG)],
    "dir": [(f"{TOP}/bin/z3/", b"", DIR)],
    "empty-member": [(f"{TOP}/bin/z3", b"", REG)],
}


def data_offset(raw, name):
    """Where the stored bytes of the member `name` start in the zip `raw`."""
    at = raw.index(b"PK\x03\x04")
    while True:
        n, e = struct.unpack("<HH", raw[at + 26 : at + 30])
        if raw[at + 30 : at + 30 + n] == name.encode():
            return at + 30 + n + e
        at = raw.index(b"PK\x03\x04", at + 4)


def damaged():
    """name -> bytes of the zips whose solver member cannot be read."""
    out = {}
    name = f"{TOP}/bin/z3"
    # A deflate stream that starts with a reserved block type: zlib.error.
    raw = bytearray(zip_bytes([(name, SOLVER, REG)]))
    at = data_offset(raw, name)
    raw[at : at + 8] = b"\xff" * 8
    out["corrupt-deflate"] = bytes(raw)
    # An LZMA member (4 bytes of header, 5 of properties, then the stream)
    # whose stream is not one: lzma.LZMAError.
    raw = bytearray(zip_bytes([(name, SOLVER, REG)], zipfile.ZIP_LZMA))
    at = data_offset(raw, name) + 9
    raw[at : at + 8] = b"\xff" * 8
    out["corrupt-lzma"] = bytes(raw)
    # A name flagged UTF-8 (bit 11 of the flags, in the local header and in
    # the directory) that is not UTF-8: UnicodeDecodeError.
    raw = zip_bytes([("a/bin/z3", SOLVER, REG)])
    raw = raw.replace(b"a/bin/z3", b"\xff/bin/z3")
    raw = bytearray(raw)
    for sig, off in ((b"PK\x03\x04", 6), (b"PK\x01\x02", 8)):
        at = raw.index(sig)
        flags = struct.unpack("<H", raw[at + off : at + off + 2])[0] | 0x800
        raw[at + off : at + off + 2] = struct.pack("<H", flags)
    out["bad-utf8-name"] = bytes(raw)
    return out


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def pins(path, data, size=None, sha=None, url="https://example.invalid/z3-4.8.16.zip"):
    size = len(data) if size is None else size
    sha = sha256(data) if sha is None else sha
    text = (
        "[z3-4.8.16]\n"
        'version = "4.8.16"\n'
        "\n"
        "[z3-4.8.16.linux-x86_64]\n"
        'file = "z3-4.8.16-x64-glibc-2.31.zip"\n'
        f'url = "{url}"\n'
        f"size = {size}\n"
        f'sha256 = "{sha}"\n'
    )
    with open(path, "w") as f:
        f.write(text)


def cmd_redirect(script, url):
    spec = importlib.util.spec_from_file_location("ci_z3_under_test", script)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    req = urllib.request.Request("https://example.invalid/a")
    try:
        new = mod.HttpsOnlyRedirects().redirect_request(req, None, 302, "Found", {}, url)
    except mod.Refuse as e:
        print(f"refused: {e}")
        return
    print(f"followed: {new.full_url}")


class FakeResponse:
    """What opener.open returns: a context manager with read(n)."""

    def __init__(self, opener, data, fail_after=None):
        self.opener, self.data, self.pos, self.fail_after = opener, data, 0, fail_after

    def __enter__(self):
        return self

    def __exit__(self, *a):
        return False

    def read(self, n):
        if self.fail_after is not None and self.pos >= self.fail_after:
            raise OSError("connection reset")
        if self.data is None:
            chunk = b"a" * n  # endless
        else:
            chunk = self.data[self.pos : self.pos + n]
        if self.fail_after is not None:
            chunk = chunk[: self.fail_after - self.pos]
        self.pos += len(chunk)
        self.opener.served += len(chunk)
        return chunk


class FakeOpener:
    """`plan` says what each call of open does, in order: "error" (URLError),
    "midread" (some bytes, then an error), "endless", or bytes (the body)."""

    def __init__(self, plan):
        self.plan, self.calls, self.served = list(plan), 0, 0

    def open(self, req, timeout=None):
        import urllib.error

        what = self.plan[min(self.calls, len(self.plan) - 1)]
        self.calls += 1
        if what == "error":
            raise urllib.error.URLError("no route")
        if what == "midread":
            return FakeResponse(self, b"b" * 100, fail_after=5)
        if what == "endless":
            return FakeResponse(self, None)
        return FakeResponse(self, what)


def cmd_download(script, mode, work):
    """ci-z3.py's `run` with no network. Prints `result: ...`, `opens: N`,
    `served: N` and `left: [names of DEST]`."""
    import argparse

    spec = importlib.util.spec_from_file_location("ci_z3_under_test", script)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    mod.RETRY_WAIT = 0
    os.makedirs(work, exist_ok=True)
    good = zip_bytes(ZIPS["good"])
    dest = os.path.join(work, "dest")
    os.makedirs(dest)
    pins_path = os.path.join(work, "x.pins.toml")
    size = len(good)
    plan = [good]
    victim = os.path.join(work, "victim.txt")
    if mode == "cap":
        # The pin says 10 bytes; the server never stops. Only 11 are read.
        size, plan = 10, ["endless"]
    elif mode == "retry":
        plan = ["error", "midread", good]
    elif mode == "fail":
        plan = ["error"]
    elif mode == "midread":
        plan = ["midread"]
    elif mode == "symlink":
        with open(victim, "wb") as f:
            f.write(b"precious")
        os.symlink(victim, os.path.join(dest, ".z3-download.part"))
    elif mode == "partdir":
        # A directory where the download is written: refused by name before
        # anything is read, and kept.
        plan = ["endless"]
        os.makedirs(os.path.join(dest, ".z3-download.part"))
    else:
        raise SystemExit(f"unknown mode {mode}")
    pins(pins_path, good, size=size, sha=sha256(good) if size == len(good) else "0" * 64)
    opener = FakeOpener(plan)
    mod.make_opener = lambda: opener
    args = argparse.Namespace(version="4.8.16", dest=dest, pins=pins_path, zip=None)
    try:
        mod.run(args)
        print("result: ok")
    except (mod.Refuse, mod.Usage) as e:
        print(f"result: {type(e).__name__}: {e}")
    print(f"opens: {opener.calls}")
    # The size of the zip depends on the zlib that made it: say "+zip".
    if good in plan:
        print(f"served: {opener.served - len(good)}+zip")
    else:
        print(f"served: {opener.served}")
    print(f"left: {sorted(os.listdir(dest))}")
    if os.path.exists(victim):
        with open(victim, "rb") as f:
            print(f"victim: {f.read().decode()}")


def main():
    if sys.argv[1] == "redirect":
        cmd_redirect(sys.argv[2], sys.argv[3])
        return
    if sys.argv[1] == "download":
        cmd_download(sys.argv[2], sys.argv[3], sys.argv[4])
        return
    out = sys.argv[1]
    os.makedirs(out, exist_ok=True)
    with open(os.path.join(out, "solver.bin"), "wb") as f:
        f.write(SOLVER)
    zips = dict(ZIPS)
    for name, members in zips.items():
        make(os.path.join(out, name + ".zip"), members)
    # Bytes that are no zip: a refusal on size or SHA-256 must come before
    # the zip is opened, and the message shows which one it was.
    with open(os.path.join(out, "garbage.zip"), "wb") as f:
        f.write(b"this is not a zip file at all\n" * 8)
    bad = damaged()
    for name, raw in bad.items():
        with open(os.path.join(out, name + ".zip"), "wb") as f:
            f.write(raw)
    for name in list(zips) + list(bad) + ["garbage"]:
        with open(os.path.join(out, name + ".zip"), "rb") as f:
            data = f.read()
        pins(os.path.join(out, name + ".pins.toml"), data)
        pins(os.path.join(out, name + ".size.pins.toml"), data, size=len(data) + 1)
        flipped = ("0" if sha256(data)[0] != "0" else "1") + sha256(data)[1:]
        pins(os.path.join(out, name + ".sha.pins.toml"), data, sha=flipped)
        pins(os.path.join(out, name + ".http.pins.toml"), data, url="http://example.invalid/z3.zip")


if __name__ == "__main__":
    main()
