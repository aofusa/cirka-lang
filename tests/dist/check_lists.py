#!/usr/bin/env python3
"""The three lists of R7 agree with each other and with the standard library's
roots (FEAT-0347 R7b2; docs/design/23-distribution.md section 10.5). Standard
library only. It reads the lists with the readers of scripts/dist-scan.py,
loaded by path, so that a list this check accepts is one the scan reads.

    check_lists.py DIR ROOT...

DIR holds manifest.txt, external.files.sha256 and licences.txt (dist/ of the
checkout, or a copy of them); each ROOT is the name of one directory of
lib_roots() of crates/cirka (tests/dist.rs passes them). For each of the kinds
linux, windows and macos it checks:

  - each list parses with the scan's reader for the kind;
  - within each section of the manifest and of the licence list, the lines are
    sorted by byte value, with no line twice;
  - every path of the external list's section is allowed by the manifest's;
  - every licence path share/licenses/<p> is allowed by the manifest;
  - every manifest line under share/licenses/ with no `*` is in the licence
    list, except share/licenses/z3/LICENSE.txt and PATCHES.txt of windows (the
    Windows archive may lack z3: its licence list has no z3/ path);
  - the windows licence list has no z3/ path, and the linux and macos ones
    have z3/LICENSE.txt (z3 is always shipped there);
  - the manifest's lines under lib/cirkalang/ are exactly
    lib/cirkalang/<root>/**, one for each ROOT;
  - the only other line with a `*` is the Open SDK line
    lib/cirka/sysroot/macos/MacOSX11.3.sdk/**, which linux and macos have and
    windows does not.

Output: one line `<kind>: <what failed>` per failed check on stdout, and exit 1
when there is any; otherwise one line `ok ...` and exit 0. A usage error is
exit 2, with one line on stderr.
"""

import importlib.util
import os
import sys

sys.dont_write_bytecode = True

KINDS = ("linux", "windows", "macos")
LISTS = ("manifest.txt", "external.files.sha256", "licences.txt")
LIC = "share/licenses/"
LIB = "lib/cirkalang/"
SDK_LINE = "lib/cirka/sysroot/macos/MacOSX11.3.sdk/**"
WINDOWS_Z3_TEXTS = (LIC + "z3/LICENSE.txt", LIC + "z3/PATCHES.txt")


def load_scan():
    """scripts/dist-scan.py, loaded by path: under `python3 -I` neither its
    directory nor this one is on sys.path."""
    here = os.path.dirname(os.path.abspath(__file__))
    path = os.path.join(here, "..", "..", "scripts", "dist-scan.py")
    spec = importlib.util.spec_from_file_location("dist_scan", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def by_bytes(text):
    return text.encode("utf-8", "surrogateescape")


def check_kind(ds, d, kind, roots, out):
    manifest, external, licences = (os.path.join(d, f) for f in LISTS)
    try:
        patterns = ds.read_manifest(manifest, "manifest.txt", kind)
        lines = [line for _n, line in ds.read_sections(manifest, "manifest.txt", kind)[kind]]
        ext = ds.read_external(external, "external.files.sha256", kind)
        lics = ds.read_licences(licences, "licences.txt", kind)
    except ds.Usage as e:
        out.append(f"{kind}: a list does not parse: {e}")
        return

    def allowed(rel):
        return any(ds.whole(p, rel) for p in patterns)

    for what, section in (("manifest", lines), ("licence list", lics)):
        for a, b in zip(section, section[1:]):
            if by_bytes(a) >= by_bytes(b):
                out.append(f"{kind}: the {what} is not sorted by byte value, or has a line twice, at {b}")
                break

    for rel in sorted(ext, key=by_bytes):
        if not allowed(rel):
            out.append(f"{kind}: external path {rel} is not allowed by the manifest")
    for p in lics:
        if not allowed(LIC + p):
            out.append(f"{kind}: licence path {LIC + p} is not allowed by the manifest")
    listed = {LIC + p for p in lics}
    for line in lines:
        if not line.startswith(LIC) or "*" in line:
            continue
        if kind == "windows" and line in WINDOWS_Z3_TEXTS:
            continue
        if line not in listed:
            out.append(f"{kind}: manifest line {line} is not in the licence list")

    z3 = [p for p in lics if p.startswith("z3/")]
    if kind == "windows":
        for p in z3:
            out.append(f"{kind}: the licence list has {p} (the Windows archive may lack z3)")
    elif "z3/LICENSE.txt" not in lics:
        out.append(f"{kind}: the licence list lacks z3/LICENSE.txt (z3 is always shipped)")

    want = {f"{LIB}{r}/**" for r in roots}
    seen = set()
    for line in lines:
        if line.startswith(LIB):
            if line not in want:
                out.append(f"{kind}: manifest line {line} is not lib/cirkalang/<root>/** of a root of lib_roots()")
            seen.add(line)
        elif "*" in line and not (line == SDK_LINE and kind != "windows"):
            out.append(f"{kind}: manifest line {line} has a * (only lib/cirkalang/<root>/** and the Open SDK line may)")
    for line in sorted(want - seen, key=by_bytes):
        out.append(f"{kind}: the manifest has no line {line}")
    if kind != "windows" and SDK_LINE not in lines:
        out.append(f"{kind}: the manifest has no line {SDK_LINE}")


def main(argv):
    if len(argv) < 2:
        print("usage: check_lists.py DIR ROOT...", file=sys.stderr)
        return 2
    d, roots = argv[0], argv[1:]
    for r in roots:
        if r == "" or "/" in r or "*" in r:
            print("check_lists.py: a ROOT is one directory name", file=sys.stderr)
            return 2
    ds = load_scan()
    out = []
    for kind in KINDS:
        check_kind(ds, d, kind, roots, out)
    for line in out:
        print(line)
    if out:
        return 1
    print(f"ok the three lists agree for {', '.join(KINDS)} and the roots {', '.join(roots)}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
