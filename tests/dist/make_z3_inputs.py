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

    make_z3_inputs.py redirect SCRIPT URL
                           what the redirect handler of SCRIPT (ci-z3.py) does
                           with a redirect to URL: `refused: ...` or
                           `followed: URL`
"""

import hashlib
import importlib.util
import os
import stat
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


def member(zf, name, data, attr=REG):
    info = zipfile.ZipInfo(name, date_time=(2021, 11, 5, 0, 0, 0))
    info.create_system = 3
    info.external_attr = attr
    info.compress_type = zipfile.ZIP_DEFLATED
    zf.writestr(info, data)


def make(path, members):
    with warnings.catch_warnings():
        # A name twice is what the test wants.
        warnings.simplefilter("ignore")
        with zipfile.ZipFile(path, "w") as zf:
            for name, data, attr in members:
                member(zf, name, data, attr)


ZIPS = {
    # What the release has: the library and the solver under one top directory.
    "good": [
        (f"{TOP}/LICENSE.txt", b"MIT\n", REG),
        (f"{TOP}/bin/libz3.a", b"not a library", REG),
        (f"{TOP}/bin/z3", SOLVER, REG),
    ],
    "two-tops": [(f"a/bin/z3", SOLVER, REG), (f"b/bin/z3", SOLVER, REG)],
    "twice": [(f"{TOP}/bin/z3", SOLVER, REG), (f"{TOP}/bin/z3", SOLVER + b"x", REG)],
    "link": [(f"{TOP}/bin/z3", b"libz3.so", LNK)],
    "none": [(f"{TOP}/bin/z3.txt", SOLVER, REG), (f"{TOP}/bin/other", SOLVER, REG)],
    "deep": [(f"{TOP}/x/bin/z3", SOLVER, REG)],
    "no-top": [("bin/z3", SOLVER, REG)],
    "dir": [(f"{TOP}/bin/z3/", b"", DIR)],
    "empty-member": [(f"{TOP}/bin/z3", b"", REG)],
}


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


def main():
    if sys.argv[1] == "redirect":
        cmd_redirect(sys.argv[2], sys.argv[3])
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
    for name in list(zips) + ["garbage"]:
        with open(os.path.join(out, name + ".zip"), "rb") as f:
            data = f.read()
        pins(os.path.join(out, name + ".pins.toml"), data)
        pins(os.path.join(out, name + ".size.pins.toml"), data, size=len(data) + 1)
        flipped = ("0" if sha256(data)[0] != "0" else "1") + sha256(data)[1:]
        pins(os.path.join(out, name + ".sha.pins.toml"), data, sha=flipped)
        pins(os.path.join(out, name + ".http.pins.toml"), data, url="http://example.invalid/z3.zip")


if __name__ == "__main__":
    main()
