#!/usr/bin/env python3
"""Inputs of the tests of scripts/dist-scan-archives.sh (FEAT-0347, R5c).

    make_scan_inputs.py archives DIR VERSION    the three archives, each with one file
    make_scan_inputs.py fake DIR                a fake scripts/dist-scan.py
    make_scan_inputs.py odd DIR VERSION KIND WHAT
                                                replace the archive of KIND by an odd one:
                                                `extra` (a second top-level member) or
                                                `topdir` (a tar whose first member is the top
                                                directory itself) or
                                                `toplink` (a tar whose top directory is a
                                                link to `.`)

The fake scan takes the verdict of each kind from FAKE_SCAN (for example
`linux:pass,windows:fail,macos:crash`), appends the name of the kind and its
arguments to the file FAKE_SCAN_CALLS (and, when FAKE_SCAN_LISTS is set, one line
`KIND OPTION LINE...` per list of --manifest, --external and --licences to that
file, with the list's lines joined by `|`), and behaves as the real scan does for the
four cases: `pass` (exit 0), `fail` (a finding, exit 1), `crash` (a traceback, exit 1)
and `two` (an input error, exit 2). `nosummary` exits 0 without the summary line and
`badsummary` exits 1 with the summary line of `0 failures`.
"""

import io
import os
import sys
import tarfile
import time
import zipfile

TOPS = {
    "linux": ("linux-x86_64", "tar.xz"),
    "windows": ("windows-x86_64", "zip"),
    "macos": ("macos-universal", "tar.xz"),
}

FAKE = '''import os
import sys

kind = sys.argv[sys.argv.index("--kind") + 1]
with open(os.environ["FAKE_SCAN_CALLS"], "a") as f:
    f.write(kind + " " + " ".join(sys.argv[1:]) + "\\n")
if os.environ.get("FAKE_SCAN_LISTS"):
    with open(os.environ["FAKE_SCAN_LISTS"], "a") as f:
        for opt in ("--manifest", "--external", "--licences"):
            with open(sys.argv[sys.argv.index(opt) + 1]) as g:
                lines = g.read().splitlines()
            f.write(kind + " " + opt + " " + "|".join(lines) + "\\n")
plan = dict(x.split(":") for x in os.environ["FAKE_SCAN"].split(","))
what = plan[kind]
if what == "pass":
    print("ok 1")
    print(f"scan {kind}: 3 entries, 0 failures")
elif what == "fail":
    print("FAIL 1 a/b: not in the manifest")
    print(f"scan {kind}: 3 entries, 1 failures")
    sys.exit(1)
elif what == "crash":
    raise RuntimeError("a bug in the scan")
elif what == "two":
    print("dist-scan: a list is malformed", file=sys.stderr)
    sys.exit(2)
elif what == "nosummary":
    print("ok 1")
elif what == "badsummary":
    print(f"scan {kind}: 3 entries, 0 failures")
    sys.exit(1)
else:
    raise SystemExit("unknown plan " + what)
'''


def archives(out, version):
    for kind, (suffix, ext) in TOPS.items():
        top = f"cirka-{version}-{suffix}"
        path = os.path.join(out, f"{top}.{ext}")
        body = f"content of the {kind} archive\n".encode()
        if ext == "zip":
            with zipfile.ZipFile(path, "w") as z:
                z.writestr(f"{top}/bin/tool.txt", body)
        else:
            with tarfile.open(path, "w:xz") as t:
                info = tarfile.TarInfo(f"{top}/bin/tool.txt")
                info.size = len(body)
                info.mtime = int(time.time())
                t.addfile(info, io.BytesIO(body))


def odd(out, version, kind, what):
    suffix, ext = TOPS[kind]
    top = f"cirka-{version}-{suffix}"
    path = os.path.join(out, f"{top}.{ext}")
    body = f"content of the {kind} archive\n".encode()
    if what == "extra" and ext == "zip":
        with zipfile.ZipFile(path, "w") as z:
            z.writestr(f"{top}/bin/tool.txt", body)
            z.writestr("extra.txt", body)
    elif what == "extra":
        with tarfile.open(path, "w:xz") as t:
            for name in (f"{top}/bin/tool.txt", "extra.txt"):
                info = tarfile.TarInfo(name)
                info.size = len(body)
                info.mtime = int(time.time())
                t.addfile(info, io.BytesIO(body))
    elif what == "topdir" and ext == "tar.xz":
        with tarfile.open(path, "w:xz") as t:
            d = tarfile.TarInfo(top)
            d.type = tarfile.DIRTYPE
            d.mode = 0o755
            d.mtime = int(time.time())
            t.addfile(d)
            info = tarfile.TarInfo(f"{top}/bin/tool.txt")
            info.size = len(body)
            info.mtime = int(time.time())
            t.addfile(info, io.BytesIO(body))
    elif what == "toplink" and ext == "tar.xz":
        with tarfile.open(path, "w:xz") as t:
            link = tarfile.TarInfo(top)
            link.type = tarfile.SYMTYPE
            link.linkname = "."
            link.mtime = int(time.time())
            t.addfile(link)
            info = tarfile.TarInfo(f"{top}/bin/tool.txt")
            info.size = len(body)
            info.mtime = int(time.time())
            t.addfile(info, io.BytesIO(body))
    else:
        raise SystemExit(__doc__)


def main(argv):
    if argv[:1] == ["archives"] and len(argv) == 3:
        archives(argv[1], argv[2])
    elif argv[:1] == ["odd"] and len(argv) == 5:
        odd(argv[1], argv[2], argv[3], argv[4])
    elif argv[:1] == ["fake"] and len(argv) == 2:
        with open(os.path.join(argv[1], "fake-dist-scan.py"), "w") as f:
            f.write(FAKE)
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
