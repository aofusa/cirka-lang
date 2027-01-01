#!/usr/bin/env python3
"""Inputs of the tests of scripts/dist-archive.sh (FEAT-0347, units R5a and
R5b1), and a reader of its outputs. Standard library only; run as `python3 -I -B`. Nothing
here is real: every file holds its own path, and the three "llvm-mingw
releases" hold the files that dist/llvm-tools.txt names with dummy content
(llvm-ar and llvm-nm of the Linux one are small Python scripts that read a text
"archive" instead of a real one).

    products OUT ROOTS          OUT/<os>/ (linux, windows, macos) as
                                scripts/dist-products.sh writes them (the Rust
                                texts under share/licenses/rust/ too), with a
                                SHA256SUMS; ROOTS is the comma-separated
                                names of lib_roots()
    sums DIR                    (re)writes DIR/SHA256SUMS
    llvm-mingw OUT LIST REMOVED [KIND]
                                OUT/cache/<the three archives>, the three z3
                                zips and the Open SDK (see write_z3_and_sdk),
                                OUT/pins.toml with their sizes and hashes,
                                OUT/open-sdk.files.sha256 and
                                OUT/open-sdk.symlinks (the lists of the good
                                Open SDK) and the fake lipos OUT/lipo,
                                OUT/lipo-bad-slice, OUT/lipo-bad-archs and
                                OUT/lipo-no-version;
                                LIST is dist/llvm-tools.txt, REMOVED is
                                dist/mingw-w64-removed-members.txt; KIND adds
                                one unsafe member (see BAD_TAR and BAD_ZIP) or
                                changes one input (Z3_KINDS, SDK_KINDS)
    list ARCHIVE                one line per member: TYPE MODE UID GID MTIME
                                NAME TARGET-OR-SHA256 (TYPE d, f or l)
    cat ARCHIVE MEMBER          the content of one member
    sha256 ARCHIVE MEMBER       the SHA-256 of one member
    fat-sha256 ARCHIVE MEMBER   one line `ARCH SHA-256` per slice of a member
                                that is a fat file of the fake lipo
    unpack ARCHIVE DEST         every member of an archive of dist-archive.py
                                below DEST (directories, files with their
                                modes, symbolic links), for the scan
    release-tree OUT LIST REMOVED KIND
                                OUT/release/: the unpacked Linux fake release
                                (KIND plain, inside, escape or escape-ar: see
                                cmd_release_tree) and OUT/secret.txt
    redirect SCRIPT URL         what the redirect handler of dist-archive.py
                                does with a redirect to URL
    long-name SCRIPT OUT        `unpack` of dist-archive.py on a member whose
                                name is 300 characters long
"""

import calendar
import hashlib
import importlib.util
import io
import os
import stat
import struct
import sys
import tarfile
import urllib.request
import zipfile

OS_NAMES = ["linux", "windows", "macos"]

RT = {
    "linux": {
        "x86_64-unknown-linux-gnu": ["libcirka_rt.a", "debug/libcirka_rt.a", "pic/libcirka_rt.a", "pic-debug/libcirka_rt.a"]
    },
    "windows": {"x86_64-pc-windows-msvc": ["cirka_rt.lib", "debug/cirka_rt.lib"]},
    "macos": {
        "aarch64-apple-darwin": ["libcirka_rt.a", "debug/libcirka_rt.a"],
        "x86_64-apple-darwin": ["libcirka_rt.a", "debug/libcirka_rt.a"],
    },
}

# The 13 files of the sysroot's lib/ of 23 section 4.5 (the script that makes
# it fails when this differs from its own list).
SYSROOT_FILES = [
    "crt2.o",
    "crtbegin.o",
    "crtend.o",
    "libmingw32.a",
    "libmingwex.a",
    "libucrt.a",
    "libmoldname.a",
    "libkernel32.a",
    "libbcrypt.a",
    "libadvapi32.a",
    "libshell32.a",
    "libuser32.a",
    "libunwind.a",
]
EXTRA_SYSROOT_FILES = ["libc++.a", "libunwind.dll.a", "libwinpthread.a"]
REFERRERS = ["cabsl", "ccosl", "clogl", "clog10l", "csinl", "csqrtl", "ctanl"]

TOPS = {
    "linux-x86_64": "llvm-mingw-20261215-ucrt-ubuntu-22.04-x86_64",
    "windows-x86_64": "llvm-mingw-20261215-ucrt-x86_64",
    "macos-universal": "llvm-mingw-20261215-ucrt-macos-universal",
}
FILES = {
    "linux-x86_64": TOPS["linux-x86_64"] + ".tar.xz",
    "windows-x86_64": TOPS["windows-x86_64"] + ".zip",
    "macos-universal": TOPS["macos-universal"] + ".tar.xz",
}

# Unsafe members added to the macOS tar.xz (the kinds of the tar ones) and to
# the Windows zip (the `zip-` ones).
BAD_TAR = [
    "abs-name",
    "dotdot",
    "link-out",
    "link-abs",
    "hardlink",
    "device",
    "fifo",
    "duplicate",
    "below-link",
    "case-dup",
    "nfc-dup",
]
BAD_ZIP = ["zip-abs-name", "zip-dotdot", "zip-link-out", "zip-duplicate", "zip-device", "zip-case-dup"]
# Changes to the members of one release (applied to the lists of files and
# links before the archive is written): chains of links that the unpacking
# must follow through the members (23 section 8.3). The Linux release's
# wanted sysroot file crt2.o, or one of its tools, or the Windows zip's
# llvm-nm.exe, is replaced by a link.
#   chain-40 / chain-41: a linear chain of 40 (accepted) or 41 (refused) links,
#     the wanted crt2.o being the first;
#   chain-farm: directory links d0 -> ., d_n -> d_(n-1)/d_(n-1), n = 20: 2^n
#     steps for a lookup that does not count the links followed;
#   chain-dotdot: `..` after a directory link whose target is two components
#     (d -> store/sub, crt2.o -> d/../crt.real: store/crt.real, not the
#     lib/crt.real that the text of the target names), store/sub holding a
#     file that is not written;
#   chain-subdir: the same, store/sub being an empty directory member;
#   chain-dotfile: `r/lnk -> ../out` (out is a file), `d -> r/lnk/..`,
#     crt2.o -> d/out: the `..` comes after a file (ENOTDIR on the disk);
#   chain-dotmissing: the same with `r/lnk -> ../nothing`, which is not in the
#     archive (ENOENT on the disk);
#   zip-corrupt: a wanted zip member whose data does not match its CRC;
#   zip-lzma-link: a link member of the zip that is LZMA-compressed and corrupt;
#   zip-method / zip-encrypted: a wanted zip member whose method is not one
#     that Python reads (both headers patched) / whose flag bit 0 is set;
#   zip-bz2-link / zip-bz2-file: a link member / a wanted regular member of the
#     zip that is bzip2-compressed and corrupt (Python raises OSError, not
#     BadZipFile, for a bad bzip2 stream).
# (A good chain in a zip is the command `zip-chain`: no wanted member of the
# Windows zip is a link, so the script cannot be made to resolve one.)
CHAIN_LINUX = [
    "chain-out",
    "chain-loop",
    "chain-file",
    "chain-missing",
    "chain-ok",
    "chain-40",
    "chain-41",
    "chain-farm",
    "chain-dotdot",
    "chain-subdir",
    "chain-dotfile",
    "chain-dotmissing",
]
CHAIN_ZIP = ["zip-chain-out"]
CORRUPT_ZIP = ["zip-corrupt", "zip-lzma-link", "zip-method", "zip-encrypted", "zip-bz2-link", "zip-bz2-file"]
CORRUPT_MEMBER = "bin/ld.lld.exe"
# The Windows zip holds the same builtins as the Linux release.
OTHER = ["same-builtins"]

# Real (tiny) Mach-O files for the bin/z3 of the macOS zips: the archives
# check them with the code of scripts/check-cross-artifacts.py (thin, of the
# zip's architecture, the arm64 one signed ad hoc with pages that match).
# A thin executable of two segments, __TEXT (the first 4096 bytes, with the
# header and the load commands in them) and __LINKEDIT (16 bytes, then the
# signature of an arm64 one at the end of it, as ld64 puts it).
MACHO_CPU = {"x86_64": 0x01000007, "arm64": 0x0100000C}
MACHO_PAGE = 4096
MACHO_LINKEDIT = b"z3-linkedit-data\0"[:16]
LC_SEGMENT_64 = 0x19
LC_CODE_SIGNATURE = 0x1D
CS_MAGIC_EMBEDDED_SIGNATURE = 0xFADE0CC0
CS_MAGIC_CODEDIRECTORY = 0xFADE0C02
CS_IDENT = b"z3\0"


def macho_segment(name, fileoff, filesize):
    return struct.pack("<II16sQQQQIIII", LC_SEGMENT_64, 72, name, fileoff, MACHO_PAGE, fileoff, filesize, 7, 5, 0, 0)


def ad_hoc_signature(body):
    """The ad hoc signature of `body` (the whole slice before it): a
    SuperBlob of one CodeDirectory of version 0x20400 (SHA-256, 4096-byte
    pages, a short identifier, no special slot), as ld64 writes it."""
    ncode = -(-len(body) // MACHO_PAGE)
    head_len = 88
    hash_off = head_len + len(CS_IDENT)
    cd_len = hash_off + 32 * ncode
    cd = struct.pack(
        ">9IBBBBIIIIQQQQ",
        CS_MAGIC_CODEDIRECTORY, cd_len, 0x20400, 0x20002, hash_off, head_len, 0, ncode, len(body),
        32, 2, 0, 12, 0, 0, 0, 0, 0, 0, 0, 1,
    )
    assert len(cd) == head_len
    cd += CS_IDENT
    for k in range(ncode):
        cd += hashlib.sha256(body[k * MACHO_PAGE : (k + 1) * MACHO_PAGE]).digest()
    assert len(cd) == cd_len
    return struct.pack(">III", CS_MAGIC_EMBEDDED_SIGNATURE, 20 + cd_len, 1) + struct.pack(">II", 0, 20) + cd


def macho_z3(arch, signed, bad_page=False):
    """A thin 64-bit Mach-O executable for `arch`. `signed`: it has an
    LC_CODE_SIGNATURE and the ad hoc signature (arm64 only, as ld64 signs);
    `bad_page`: a byte of its first page is changed after the signing."""
    limit = MACHO_PAGE + len(MACHO_LINKEDIT)
    sig_len = len(ad_hoc_signature(bytes(limit))) if signed else 0
    cmds = macho_segment(b"__TEXT", 0, MACHO_PAGE)
    cmds += macho_segment(b"__LINKEDIT", MACHO_PAGE, len(MACHO_LINKEDIT) + sig_len)
    if signed:
        cmds += struct.pack("<IIII", LC_CODE_SIGNATURE, 16, limit, sig_len)
    head = struct.pack("<IIIIIIII", 0xFEEDFACF, MACHO_CPU[arch], 0, 2, 3 if signed else 2, len(cmds), 0, 0)
    text = (head + cmds + f"z3 4.8.16 for macos-{arch}\n".encode()).ljust(MACHO_PAGE, b"\0")
    body = text + MACHO_LINKEDIT
    data = body + ad_hoc_signature(body) if signed else body
    if bad_page:
        data = data[:3000] + bytes([data[3000] ^ 1]) + data[3001:]
    return data


def macho_fat(*slices):
    """A fat file (32-bit entries, big-endian) of the thin files `slices`."""
    n = len(slices)
    out = struct.pack(">II", 0xCAFEBABE, n)
    body = b""
    off = 0x4000
    for data in slices:
        cpu = struct.unpack_from("<I", data, 4)[0]
        out += struct.pack(">IIIII", cpu, 0, off + len(body), len(data), 14)
        body += data.ljust(-(-len(data) // 0x4000) * 0x4000, b"\0")
    return out.ljust(off, b"\0") + body


# The z3 zips of [z3-4.8.16] (the names of the real pins; the content is
# fake): the key of the pin, the top directory (the zip is TOP.zip), the
# content of bin/z3. A macOS bin/z3 is a real thin Mach-O file (see above),
# which the fake lipo reads as the real one reads the Mach-O header.
Z3_ZIPS = {
    "linux-x86_64": ("z3-4.8.16-x64-glibc-2.31", b"fake-elf\nz3 4.8.16 for linux-x86_64\n"),
    "macos-x86_64": ("z3-4.8.16-x64-osx-10.16", macho_z3("x86_64", False)),
    "macos-arm64": ("z3-4.8.16-arm64-osx-10.16", macho_z3("arm64", True)),
}
Z3_LICENCE_TEXT = b"z3: MIT License (fake)\n"
# Changes to the z3 zips:
#   z3-no-bin: the Linux zip has no bin/z3;
#   z3-two-bin: the Linux zip has bin/z3 twice;
#   z3-bin-link: the Linux zip's bin/z3 is a symbolic link;
#   z3-no-licence: the macOS x86_64 zip has no LICENSE.txt;
#   z3-licence-differs: the macOS arm64 zip's LICENSE.txt is another text;
#   z3-arm-unsigned: the arm64 zip's bin/z3 has no code signature;
#   z3-arm-bad-page: its signature is there, but a page differs from its hash;
#   z3-arm-is-x86: it is an x86_64 executable;
#   z3-arm-fat: it is a fat file (a signed arm64 slice and an x86_64 one);
#   z3-x86-is-arm: the x86_64 zip's bin/z3 is an arm64 executable;
#   z3-x86-fat: it is a fat file.
Z3_KINDS = [
    "z3-no-bin",
    "z3-two-bin",
    "z3-bin-link",
    "z3-no-licence",
    "z3-licence-differs",
    "z3-arm-unsigned",
    "z3-arm-bad-page",
    "z3-arm-is-x86",
    "z3-arm-fat",
    "z3-x86-is-arm",
    "z3-x86-fat",
]
Z3_BAD_BIN = {
    ("macos-arm64", "z3-arm-unsigned"): lambda: macho_z3("arm64", False),
    ("macos-arm64", "z3-arm-bad-page"): lambda: macho_z3("arm64", True, bad_page=True),
    ("macos-arm64", "z3-arm-is-x86"): lambda: macho_z3("x86_64", False),
    ("macos-arm64", "z3-arm-fat"): lambda: macho_fat(macho_z3("arm64", True), macho_z3("x86_64", False)),
    ("macos-x86_64", "z3-x86-is-arm"): lambda: macho_z3("arm64", True),
    ("macos-x86_64", "z3-x86-fat"): lambda: macho_fat(macho_z3("arm64", True), macho_z3("x86_64", False)),
}

# The fake Open SDK: its top directory, files, links (one to a directory,
# one through it) and an empty directory (the real one has two).
SDK_FILE = "MacOSX11.3-open-sdk-c5f472a.tar.xz"
SDK_TOP = "MacOSX11.3.sdk"
SDK_FRAMEWORK = "System/Library/Frameworks/Foo.framework"
SDK_FILES = {
    "SDKSettings.json": b'{"Version": "11.3"}\n',
    "usr/lib/libSystem.B.tbd": b"--- fake tbd of libSystem\n",
    "usr/include/stdio.h": b"/* fake stdio.h */\n",
    f"{SDK_FRAMEWORK}/Versions/A/Foo.tbd": b"--- fake tbd of Foo\n",
    f"{SDK_FRAMEWORK}/Versions/A/Headers/Foo.h": b"/* fake Foo.h */\n",
    "usr/share/licenses/open-sdk/A licence.txt": b"a licence with a space in its name\n",
    # The two texts that the archives copy into share/licenses/open-sdk/ (R7a).
    "usr/share/licenses/open-sdk/LICENSES.md": b"| fake | LICENSES.md of the Open SDK |\n",
    "README.LICENSE.txt": b"the fake README.LICENSE.txt of the Open SDK\n",
}
SDK_LINKS = {
    f"{SDK_FRAMEWORK}/Versions/Current": "A",
    f"{SDK_FRAMEWORK}/Foo.tbd": "Versions/Current/Foo.tbd",
    f"{SDK_FRAMEWORK}/Headers": "Versions/Current/Headers",
    "usr/lib/libc.tbd": "libSystem.B.tbd",
}
SDK_EMPTY_DIRS = ["usr/share/licenses/open-sdk/libiconv"]
# Changes to the Open SDK archive (the lists stay those of the good one):
#   sdk-changed-file: usr/include/stdio.h has other bytes;
#   sdk-missing-file: usr/include/stdio.h is not there;
#   sdk-extra-file: usr/include/extra.h is there too;
#   sdk-link-target: usr/lib/libc.tbd points to ../include/stdio.h;
#   sdk-extra-link: usr/lib/libm.tbd -> libSystem.B.tbd is there too;
#   sdk-hardlink: a hard link member (another member kind);
#   sdk-top: the top directory is Other.sdk;
#   sdk-link-empty-dir: a link to the empty directory (it would dangle in the
#     archive, which drops empty directories).
SDK_KINDS = [
    "sdk-changed-file",
    "sdk-missing-file",
    "sdk-extra-file",
    "sdk-link-target",
    "sdk-extra-link",
    "sdk-hardlink",
    "sdk-top",
    "sdk-link-empty-dir",
]

# A fake llvm-lipo with a fat format of its own: the line `!<fakefat>`, then
# per slice the line `ARCH SIZE` and SIZE bytes; the inputs of -create are
# thin Mach-O files, whose cpu type names the architecture. It takes -create
# IN... -output OUT, OUT -archs, OUT -thin ARCH -output FILE and --version
# (like the real one, its first line is its name alone, and the version is
# on the second). MODE: good; bad-slice (-thin arm64 gives the slice with its
# last byte changed); bad-archs (-archs names the first slice only);
# no-version (--version has no line with "version").
FAKE_LIPO = """#!/usr/bin/env python3
import sys
MODE = "@MODE@"
MAGIC = b"!<fakefat>\\n"
CPUS = {0x01000007: "x86_64", 0x0100000C: "arm64"}
def arch_of(data):
    if data[:4] != b"\\xcf\\xfa\\xed\\xfe" or int.from_bytes(data[4:8], "little") not in CPUS:
        sys.exit("fake lipo: not a thin x86_64 or arm64 Mach-O file")
    return CPUS[int.from_bytes(data[4:8], "little")]
def slices(path):
    data = open(path, "rb").read()
    if not data.startswith(MAGIC):
        sys.exit("fake lipo: not a fake fat file")
    i, out = len(MAGIC), []
    while i < len(data):
        j = data.index(b"\\n", i)
        arch, size = data[i:j].decode().split()
        out.append((arch, data[j + 1 : j + 1 + int(size)]))
        i = j + 1 + int(size)
    return out
a = sys.argv[1:]
if a == ["--version"]:
    print("fake-lipo")
    if MODE == "no-version":
        print("nothing else")
    else:
        print("  fake llvm-lipo version 23, mode " + MODE)
        print("a third line")
elif a[:1] == ["-create"] and len(a) >= 5 and a[-2] == "-output":
    parts, seen = [], set()
    for p in a[1:-2]:
        data = open(p, "rb").read()
        arch = arch_of(data)
        if arch in seen:
            sys.exit("fake lipo: two slices of " + arch)
        seen.add(arch)
        parts.append(f"{arch} {len(data)}\\n".encode() + data)
    open(a[-1], "wb").write(MAGIC + b"".join(parts))
elif len(a) == 2 and a[1] == "-archs":
    archs = [s[0] for s in slices(a[0])]
    print(" ".join(archs[:1] if MODE == "bad-archs" else archs))
elif len(a) == 5 and a[1] == "-thin" and a[3] == "-output":
    for arch, data in slices(a[0]):
        if arch == a[2]:
            if MODE == "bad-slice" and arch == "arm64":
                data = data[:-1] + bytes([data[-1] ^ 1])
            open(a[4], "wb").write(data)
            break
    else:
        sys.exit("fake lipo: no slice " + a[2])
else:
    sys.exit("fake lipo: " + " ".join(a))
"""
LIPOS = {"lipo": "good", "lipo-bad-slice": "bad-slice", "lipo-bad-archs": "bad-archs", "lipo-no-version": "no-version"}


def sha256_bytes(b):
    return hashlib.sha256(b).hexdigest()


def write(path, data, mode=0o644):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(data)
    os.chmod(path, mode)


def write_sums(base):
    lines = []
    for dirpath, dirnames, filenames in os.walk(base):
        dirnames.sort()
        for f in sorted(filenames):
            rel = os.path.relpath(os.path.join(dirpath, f), base).replace(os.sep, "/")
            if rel != "SHA256SUMS":
                lines.append(rel)
    lines.sort()
    with open(os.path.join(base, "SHA256SUMS"), "w") as out:
        for rel in lines:
            with open(os.path.join(base, rel), "rb") as f:
                out.write(f"{sha256_bytes(f.read())}  {rel}\n")


def cmd_products(out, roots):
    for name in OS_NAMES:
        base = os.path.join(out, name)
        files = {"bin/cirka.exe" if name == "windows" else "bin/cirka": 0o755}
        for triple, flavours in RT[name].items():
            for f in flavours:
                files[f"lib/cirka/rt/{triple}/{f}"] = 0o644
        for r in roots.split(","):
            files[f"lib/cirkalang/{r}/Main.cirka"] = 0o644
            files[f"lib/cirkalang/{r}/sub/More.cirka"] = 0o644
        files["lib/cirka/include/cirka_lib.h"] = 0o644
        # The Rust texts that dist-products.sh copies from the toolchain (R7a).
        for rel in ("COPYRIGHT-library.html", "licenses/Apache-2.0.txt", "licenses/MIT.txt"):
            files[f"share/licenses/rust/{rel}"] = 0o644
        for rel, mode in files.items():
            text = f"{name}:{rel}\n"
            if name == "macos" and rel == "bin/cirka":
                # The real macOS cirka is linked by zig and holds names of zig's
                # compiler_rt (`compiler_rt.<module>.<function>`); the scan asks
                # for zig's texts because of them (R7a, 23 section 8.4).
                text += "compiler_rt.cos.cos\n"
            write(os.path.join(base, rel), text.encode(), mode)
        write_sums(base)


# ---------------------------------------------------------------- the releases


def read_list(path):
    parts = {}
    cur = None
    for line in open(path).read().split("\n"):
        w = line.split()
        if not w or w[0].startswith("#"):
            continue
        if w[0].startswith("["):
            cur = parts.setdefault(w[0][1:-1], {"tool": [], "lib": [], "link": [], "made-link": [], "builtins": []})
        elif w[0] in ("link", "made-link"):
            cur[w[0]].append((w[1], w[2]))
        else:
            cur[w[0]].append(w[1])
    return parts


FAKE_AR = """#!/usr/bin/env python3
import sys
def load(p):
    lines = open(p).read().split("\\n")
    assert lines[0] == "!<fakear>", p
    return [l for l in lines[1:] if l]
def name(l):
    return l.split("\\t")[0]
cmd = sys.argv[1]
if cmd == "t":
    for l in load(sys.argv[2]):
        print(name(l))
elif cmd == "d":
    drop = set(sys.argv[3:])
    keep = [l for l in load(sys.argv[2]) if name(l) not in drop]
    open(sys.argv[2], "w").write("\\n".join(["!<fakear>"] + keep) + "\\n")
elif cmd == "x":
    for l in load(sys.argv[2]):
        open(name(l), "w").write(l + "\\n")
else:
    sys.exit("fake llvm-ar: " + cmd)
"""

FAKE_NM = """#!/usr/bin/env python3
import sys
args = sys.argv[1:]
assert args[:2] == ["-A", "-g"], args
mode, path = args[2], args[3]
lines = [l for l in open(path).read().split("\\n")[1:] if l]
for l in lines:
    member, d, u = l.split("\\t")
    if mode == "--defined-only":
        for s in [x for x in d[2:].split(",") if x]:
            print(f"{path}:{member}: 0000000000000000 T {s}")
    elif mode == "-u":
        for s in [x for x in u[2:].split(",") if x]:
            print(f"{path}:{member}:                  U {s}")
    else:
        sys.exit("fake llvm-nm: " + mode)
"""


def fake_mingwex(removed):
    """A text "archive": the removed members define a symbol each (their name
    without the prefix); seven that stay reference the symbols of hypotl,
    coshl and sinhl."""
    rows = []
    for m in removed:
        sym = m[len("lib64_libmingwex_a-") : -2]
        rows.append(f"{m}\tD:{sym}\tU:")
    for r in REFERRERS:
        rows.append(f"lib64_libmingwex_a-{r}.o\tD:{r}\tU:hypotl,coshl,sinhl")
    for n in ["fabs", "sqrt", "floor"]:
        rows.append(f"lib64_libmingwex_a-{n}.o\tD:{n}\tU:")
    return ("!<fakear>\n" + "\n".join(rows) + "\n").encode()


def release_files(host, lst, removed):
    """{path: (content, mode)} and {path: target} of one fake release."""
    part = lst[host]
    files = {}
    links = {}
    for p in part["tool"] + part["lib"] + part["builtins"]:
        files[p] = (f"{host}:{p}\n".encode(), 0o755 if p in part["tool"] or p in part["lib"] else 0o644)
    for p, t in part["link"]:
        links[p] = t
    if host == "linux-x86_64":
        files["bin/llvm-ar"] = (FAKE_AR.encode(), 0o755)
        files["bin/llvm-nm"] = (FAKE_NM.encode(), 0o755)
        links["bin/lld-link"] = "lld"
        files["lib/clang/23/lib/linux/libclang_rt.builtins-x86_64.a"] = (b"not wanted\n", 0o644)
        for f in SYSROOT_FILES + EXTRA_SYSROOT_FILES:
            data = fake_mingwex(removed) if f == "libmingwex.a" else f"{host}:sysroot:{f}\n".encode()
            files[f"x86_64-w64-mingw32/lib/{f}"] = (data, 0o644)
        files["generic-w64-mingw32/include/stdio.h"] = (b"not wanted\n", 0o644)
        links["x86_64-w64-mingw32/include"] = "../generic-w64-mingw32/include"
    elif host == "windows-x86_64":
        # A different sysroot: the archives take the Linux release's.
        files["x86_64-w64-mingw32/lib/crt2.o"] = (b"windows host crt2\n", 0o644)
        files["bin/lld-link.exe"] = (b"not wanted\n", 0o755)
    else:
        links["bin/lld-link"] = "lld"
        files["lib/clang/23/lib/windows/libclang_rt.builtins-x86_64.a"] = (b"not wanted on macos\n", 0o644)
    return files, links


def mutate(host, files, links, kind, linux_files):
    """Applies one of CHAIN_LINUX, CHAIN_ZIP or OTHER to the release of `host`.
    Returns the directory members (empty ones) to add."""
    lib = "x86_64-w64-mingw32/lib"
    empty_dirs = []
    if host == "linux-x86_64" and kind == "chain-out":
        # d is the root of the tree, so d/.. leaves it; the text of the target
        # stays inside the tree.
        del files[f"{lib}/crt2.o"]
        links[f"{lib}/d"] = "../.."
        links[f"{lib}/crt2.o"] = "d/../../../secret.txt"
    elif host == "linux-x86_64" and kind == "chain-loop":
        del files["bin/llvm-objcopy"]
        links["bin/llvm-objcopy"] = "loop-b"
        links["bin/loop-b"] = "llvm-objcopy"
    elif host == "linux-x86_64" and kind == "chain-file":
        del files["bin/llvm-objcopy"]
        links["bin/llvm-objcopy"] = "lld/x"
    elif host == "linux-x86_64" and kind == "chain-missing":
        del files["bin/llvm-objcopy"]
        links["bin/llvm-objcopy"] = "nowhere"
    elif host == "linux-x86_64" and kind == "chain-ok":
        # Inside the tree: a link to a directory link, and the file behind.
        del files[f"{lib}/crt2.o"]
        links[f"{lib}/alias"] = "store"
        links[f"{lib}/crt2.o"] = "alias/crt2.real"
        files[f"{lib}/store/crt2.real"] = (b"behind two links\n", 0o644)
    elif host == "linux-x86_64" and kind in ("chain-40", "chain-41"):
        # crt2.o -> l1 -> ... -> the file: 40 or 41 links in all.
        total = 40 if kind == "chain-40" else 41
        del files[f"{lib}/crt2.o"]
        names = ["crt2.o"] + [f"l{i}" for i in range(1, total)]
        for a, b in zip(names, names[1:] + ["crt2.real"]):
            links[f"{lib}/{a}"] = b
        files[f"{lib}/crt2.real"] = (b"behind a long chain\n", 0o644)
    elif host == "linux-x86_64" and kind == "chain-farm":
        del files[f"{lib}/crt2.o"]
        links[f"{lib}/d0"] = "."
        for n in range(1, 21):
            links[f"{lib}/d{n}"] = f"d{n - 1}/d{n - 1}"
        links[f"{lib}/crt2.o"] = "d20/crt2.real"
        files[f"{lib}/crt2.real"] = (b"behind a farm\n", 0o644)
    elif host == "linux-x86_64" and kind in ("chain-dotdot", "chain-subdir"):
        del files[f"{lib}/crt2.o"]
        links[f"{lib}/d"] = "store/sub"
        links[f"{lib}/crt2.o"] = "d/../crt.real"
        files[f"{lib}/store/crt.real"] = (b"the right one\n", 0o644)
        files[f"{lib}/crt.real"] = (b"the one that the text names\n", 0o644)
        if kind == "chain-dotdot":
            files[f"{lib}/store/sub/unused"] = (b"not written\n", 0o644)
        else:
            empty_dirs.append(f"{lib}/store/sub")
    elif host == "linux-x86_64" and kind in ("chain-dotfile", "chain-dotmissing"):
        del files[f"{lib}/crt2.o"]
        links[f"{lib}/r/lnk"] = "../out" if kind == "chain-dotfile" else "../nothing"
        links[f"{lib}/d"] = "r/lnk/.."
        links[f"{lib}/crt2.o"] = "d/out"
        files[f"{lib}/out"] = (b"a file\n", 0o644)
    elif host == "windows-x86_64" and kind == "zip-chain-out":
        del files["bin/llvm-nm.exe"]
        links["lib/x/d"] = "../.."
        links["bin/llvm-nm.exe"] = "../lib/x/d/../../../secret.txt"
    elif host == "windows-x86_64" and kind == "same-builtins":
        for p, (data, mode) in list(files.items()):
            if p in linux_files and p.endswith("libclang_rt.builtins-x86_64.a"):
                files[p] = (linux_files[p][0], mode)
    return empty_dirs


def tar_file(tf, name, data, mode):
    ti = tarfile.TarInfo(name)
    ti.size = len(data)
    ti.mode = mode
    ti.mtime = 1000000000
    tf.addfile(ti, io.BytesIO(data))


def tar_link(tf, name, target):
    ti = tarfile.TarInfo(name)
    ti.type = tarfile.SYMTYPE
    ti.linkname = target
    ti.mode = 0o777
    ti.mtime = 1000000000
    tf.addfile(ti)


def tar_dir(tf, name):
    ti = tarfile.TarInfo(name)
    ti.type = tarfile.DIRTYPE
    ti.mode = 0o755
    ti.mtime = 1000000000
    tf.addfile(ti)


def add_bad_tar(tf, top, kind):
    if kind == "abs-name":
        tar_file(tf, "/tmp-evil/x", b"x", 0o644)
    elif kind == "dotdot":
        tar_file(tf, f"{top}/../evil", b"x", 0o644)
    elif kind == "link-out":
        tar_link(tf, f"{top}/lib/evil", "../../outside")
    elif kind == "link-abs":
        tar_link(tf, f"{top}/lib/evil", "/etc/passwd")
    elif kind == "hardlink":
        ti = tarfile.TarInfo(f"{top}/bin/hard")
        ti.type = tarfile.LNKTYPE
        ti.linkname = f"{top}/bin/lld"
        tf.addfile(ti)
    elif kind == "device":
        ti = tarfile.TarInfo(f"{top}/dev/null")
        ti.type = tarfile.CHRTYPE
        ti.devmajor, ti.devminor = 1, 3
        tf.addfile(ti)
    elif kind == "fifo":
        ti = tarfile.TarInfo(f"{top}/dev/pipe")
        ti.type = tarfile.FIFOTYPE
        tf.addfile(ti)
    elif kind == "duplicate":
        tar_file(tf, f"{top}/bin/lld", b"again", 0o755)
    elif kind == "below-link":
        tar_link(tf, f"{top}/bin2", "bin")
        tar_file(tf, f"{top}/bin2/evil", b"x", 0o644)
    elif kind == "case-dup":
        tar_file(tf, f"{top}/Bin/lld", b"x", 0o755)
    elif kind == "nfc-dup":
        tar_file(tf, f"{top}/lib/caf\u00e9", b"x", 0o644)
        tar_file(tf, f"{top}/lib/cafe\u0301", b"x", 0o644)
    else:
        raise SystemExit(f"unknown kind {kind}")


def build_tar(path, top, files, links, bad, empty_dirs=()):
    dirs = set(empty_dirs)
    for d in empty_dirs:
        parts = d.split("/")
        for i in range(1, len(parts)):
            dirs.add("/".join(parts[:i]))
    for p in list(files) + list(links):
        parts = p.split("/")[:-1]
        for i in range(1, len(parts) + 1):
            dirs.add("/".join(parts[:i]))
    with tarfile.open(path, "w:xz") as tf:
        tar_dir(tf, top)
        for d in sorted(dirs):
            tar_dir(tf, f"{top}/{d}")
        for p in sorted(files):
            tar_file(tf, f"{top}/{p}", files[p][0], files[p][1])
        for p in sorted(links):
            tar_link(tf, f"{top}/{p}", links[p])
        if bad:
            add_bad_tar(tf, top, bad)


def zip_add(zf, name, data, mode, fmt=stat.S_IFREG, compress=zipfile.ZIP_DEFLATED):
    zi = zipfile.ZipInfo(name, (2020, 1, 2, 3, 4, 6))
    zi.create_system = 3
    zi.external_attr = (fmt | mode) << 16
    zi.compress_type = compress
    zf.writestr(zi, data)


def build_zip(path, top, files, links, bad, empty_dirs=()):
    with zipfile.ZipFile(path, "w") as zf:
        for p in sorted(files):
            # zip-corrupt: one wanted member is stored, so that its bytes can
            # be changed in the file (below) without changing its CRC.
            stored = zipfile.ZIP_STORED if bad == "zip-corrupt" and p == CORRUPT_MEMBER else zipfile.ZIP_DEFLATED
            if bad == "zip-bz2-file" and p == CORRUPT_MEMBER:
                stored = zipfile.ZIP_BZIP2
            zip_add(zf, f"{top}/{p}", files[p][0], files[p][1], compress=stored)
        for d in sorted(empty_dirs):
            zf.writestr(f"{top}/{d}/", b"")
        for p in sorted(links):
            zip_add(zf, f"{top}/{p}", links[p].encode(), 0o777, stat.S_IFLNK)
        if bad == "zip-abs-name":
            zip_add(zf, "/tmp-evil/x", b"x", 0o644)
        elif bad == "zip-dotdot":
            zip_add(zf, f"{top}/../evil", b"x", 0o644)
        elif bad == "zip-link-out":
            zip_add(zf, f"{top}/lib/evil", b"../../outside", 0o777, stat.S_IFLNK)
        elif bad == "zip-duplicate":
            zip_add(zf, f"{top}/bin/ld.lld.exe", b"again", 0o755)
        elif bad == "zip-device":
            zip_add(zf, f"{top}/dev/null", b"", 0o644, stat.S_IFCHR)
        elif bad == "zip-case-dup":
            zip_add(zf, f"{top}/BIN/ld.lld.exe", b"x", 0o755)
        elif bad == "zip-lzma-link":
            zip_add(zf, f"{top}/lib/lzlink", b"bin/ld.lld.exe", 0o777, stat.S_IFLNK, compress=zipfile.ZIP_LZMA)
        elif bad == "zip-bz2-link":
            zip_add(zf, f"{top}/lib/bzlink", b"../bin/ld.lld.exe", 0o777, stat.S_IFLNK, compress=zipfile.ZIP_BZIP2)
        elif bad and bad not in CORRUPT_ZIP:
            raise SystemExit(f"unknown kind {bad}")


def corrupt_zip(path, data):
    """Changes one byte of the stored member whose bytes are `data`."""
    raw = open(path, "rb").read()
    at = raw.find(data)
    if at < 0 or raw.find(data, at + 1) >= 0:
        raise SystemExit("zip-corrupt: the stored member is not found once")
    raw = raw[:at] + bytes([raw[at] ^ 0x01]) + raw[at + 1 :]
    open(path, "wb").write(raw)


def patch_zip(path, member, method=None, flag=None):
    """Patches the local and the central header of `member` (by name): the
    compression method, or flag bit 0 (encrypted)."""
    raw = bytearray(open(path, "rb").read())
    with zipfile.ZipFile(path) as zf:
        info = zf.getinfo(member)
    local = info.header_offset
    name = member.encode()
    central = -1
    at = raw.find(b"PK\x01\x02")
    while at >= 0:
        n = int.from_bytes(raw[at + 28 : at + 30], "little")
        if bytes(raw[at + 46 : at + 46 + n]) == name:
            central = at
            break
        at = raw.find(b"PK\x01\x02", at + 1)
    if central < 0 or raw[local : local + 4] != b"PK\x03\x04":
        raise SystemExit(f"patch_zip: {member} not found")
    if method is not None:
        raw[local + 8 : local + 10] = method.to_bytes(2, "little")
        raw[central + 10 : central + 12] = method.to_bytes(2, "little")
    if flag is not None:
        raw[local + 6] |= flag
        raw[central + 8] |= flag
    open(path, "wb").write(bytes(raw))


def corrupt_lzma(path, member):
    """Overwrites the first byte of the raw LZMA stream of `member` with 0xff
    (the range coder's first byte must be 0)."""
    raw = bytearray(open(path, "rb").read())
    with zipfile.ZipFile(path) as zf:
        info = zf.getinfo(member)
    local = info.header_offset
    n = int.from_bytes(raw[local + 26 : local + 28], "little")
    m = int.from_bytes(raw[local + 28 : local + 30], "little")
    raw[local + 30 + n + m + 4 + 5] = 0xFF
    open(path, "wb").write(bytes(raw))


def corrupt_bz2(path, member):
    """Changes the first byte after the `BZh9` header of the bzip2 stream of
    `member` (the block magic): Python raises OSError("Invalid data stream")."""
    raw = bytearray(open(path, "rb").read())
    with zipfile.ZipFile(path) as zf:
        info = zf.getinfo(member)
    local = info.header_offset
    n = int.from_bytes(raw[local + 26 : local + 28], "little")
    m = int.from_bytes(raw[local + 28 : local + 30], "little")
    at = local + 30 + n + m
    if bytes(raw[at : at + 3]) != b"BZh":
        raise SystemExit(f"corrupt_bz2: {member} is not bzip2")
    raw[at + 4] ^= 0xFF
    open(path, "wb").write(bytes(raw))


def pin_lines(group, key, path, name):
    data = open(path, "rb").read()
    return [
        f"[{group}.{key}]",
        f'file = "{name}"',
        f'url = "https://example.invalid/{name}"',
        f"size = {len(data)}",
        f'sha256 = "{sha256_bytes(data)}"',
        "",
    ]


def z3_zip(path, top, key, bad):
    with zipfile.ZipFile(path, "w") as zf:
        zip_add(zf, f"{top}/", b"", 0o755, stat.S_IFDIR)
        zip_add(zf, f"{top}/bin/", b"", 0o755, stat.S_IFDIR)
        data = Z3_ZIPS[key][1]
        if (key, bad) in Z3_BAD_BIN:
            data = Z3_BAD_BIN[(key, bad)]()
        if key == "linux-x86_64" and bad == "z3-bin-link":
            zip_add(zf, f"{top}/bin/z3", b"libz3.so", 0o777, stat.S_IFLNK)
        elif not (key == "linux-x86_64" and bad == "z3-no-bin"):
            zip_add(zf, f"{top}/bin/z3", data, 0o755)
        lib = "libz3.so" if key == "linux-x86_64" else "libz3.dylib"
        zip_add(zf, f"{top}/bin/{lib}", f"fake {lib} of {key}\n".encode(), 0o755)
        zip_add(zf, f"{top}/include/z3.h", b"/* fake z3.h */\n", 0o644)
        if key == "linux-x86_64" and bad == "z3-two-bin":
            zip_add(zf, f"{top}/bin/z3", b"another z3\n", 0o755)
        licence = Z3_LICENCE_TEXT
        if key == "macos-arm64" and bad == "z3-licence-differs":
            licence = b"z3: another licence text (fake)\n"
        if not (key == "macos-x86_64" and bad == "z3-no-licence"):
            zip_add(zf, f"{top}/LICENSE.txt", licence, 0o644)


def write_z3_and_sdk(out, cache, bad):
    """The three z3 zips, the Open SDK tar.xz (changed by a Z3_KINDS or
    SDK_KINDS kind), the two lists of the good Open SDK and the fake lipos.
    Returns the lines of pins.toml."""
    pins = ["[z3-4.8.16]", 'version = "4.8.16"', ""]
    for key, (top, _) in Z3_ZIPS.items():
        path = os.path.join(cache, top + ".zip")
        z3_zip(path, top, key, bad)
        pins += pin_lines("z3-4.8.16", key, path, top + ".zip")
    # The lists of the good tree, in the form of dist/open-sdk.*: sorted by
    # bytes, `./` before each path.
    with open(os.path.join(out, "open-sdk.files.sha256"), "w") as f:
        for p in sorted(SDK_FILES, key=lambda p: p.encode()):
            f.write(f"{sha256_bytes(SDK_FILES[p])}  ./{p}\n")
    with open(os.path.join(out, "open-sdk.symlinks"), "w") as f:
        for p in sorted(SDK_LINKS, key=lambda p: p.encode()):
            f.write(f"./{p} -> {SDK_LINKS[p]}\n")
    files = {p: (d, 0o644) for p, d in SDK_FILES.items()}
    links = dict(SDK_LINKS)
    top = SDK_TOP
    if bad == "sdk-changed-file":
        files["usr/include/stdio.h"] = (b"/* another stdio.h */\n", 0o644)
    elif bad == "sdk-missing-file":
        del files["usr/include/stdio.h"]
    elif bad == "sdk-extra-file":
        files["usr/include/extra.h"] = (b"/* not in the list */\n", 0o644)
    elif bad == "sdk-link-target":
        links["usr/lib/libc.tbd"] = "../include/stdio.h"
    elif bad == "sdk-extra-link":
        links["usr/lib/libm.tbd"] = "libSystem.B.tbd"
    elif bad == "sdk-top":
        top = "Other.sdk"
    elif bad == "sdk-link-empty-dir":
        links["usr/lib/empty"] = "../" + SDK_EMPTY_DIRS[0].replace("usr/", "", 1)
    path = os.path.join(cache, SDK_FILE)
    build_tar(path, top, files, links, "hardlink" if bad == "sdk-hardlink" else None, SDK_EMPTY_DIRS)
    pins += ["[open-sdk]", 'sdk_version = "11.3"', ""]
    pins += pin_lines("open-sdk", "macos-universal", path, SDK_FILE)
    for name, mode in LIPOS.items():
        write(os.path.join(out, name), FAKE_LIPO.replace("@MODE@", mode).encode(), 0o755)
    return pins


def cmd_llvm_mingw(out, list_path, removed_path, bad=None):
    lst = read_list(list_path)
    removed = [
        l.strip() for l in open(removed_path).read().split("\n") if l.strip() and not l.strip().startswith("#")
    ]
    if bad is not None and bad not in BAD_TAR + BAD_ZIP + CHAIN_LINUX + CHAIN_ZIP + CORRUPT_ZIP + OTHER + Z3_KINDS + SDK_KINDS:
        raise SystemExit(f"unknown kind {bad}")
    cache = os.path.join(out, "cache")
    os.makedirs(cache, exist_ok=True)
    pins = ["[llvm-mingw]", 'release = "fake"', ""]
    hosts = ("linux-x86_64", "windows-x86_64", "macos-universal")
    releases = {host: release_files(host, lst, removed) for host in hosts}
    for host in hosts:
        files, links = releases[host]
        empty_dirs = []
        if bad in CHAIN_LINUX + CHAIN_ZIP + OTHER:
            empty_dirs = mutate(host, files, links, bad, releases["linux-x86_64"][0])
        path = os.path.join(cache, FILES[host])
        if host == "windows-x86_64":
            build_zip(path, TOPS[host], files, links, bad if bad in BAD_ZIP + CORRUPT_ZIP else None, empty_dirs)
            if bad == "zip-corrupt":
                corrupt_zip(path, files[CORRUPT_MEMBER][0])
            elif bad == "zip-lzma-link":
                corrupt_lzma(path, f"{TOPS[host]}/lib/lzlink")
            elif bad == "zip-method":
                patch_zip(path, f"{TOPS[host]}/{CORRUPT_MEMBER}", method=99)
            elif bad == "zip-encrypted":
                patch_zip(path, f"{TOPS[host]}/{CORRUPT_MEMBER}", flag=1)
            elif bad == "zip-bz2-link":
                corrupt_bz2(path, f"{TOPS[host]}/lib/bzlink")
            elif bad == "zip-bz2-file":
                corrupt_bz2(path, f"{TOPS[host]}/{CORRUPT_MEMBER}")
        else:
            tar_bad = bad if (host == "macos-universal" and bad in BAD_TAR) else None
            build_tar(path, TOPS[host], files, links, tar_bad, empty_dirs)
        data = open(path, "rb").read()
        pins += [
            f"[llvm-mingw.{host}]",
            f'file = "{FILES[host]}"',
            f'url = "https://example.invalid/{FILES[host]}"',
            f"size = {len(data)}",
            f'sha256 = "{sha256_bytes(data)}"',
            "",
        ]
    pins += write_z3_and_sdk(out, cache, bad)
    with open(os.path.join(out, "pins.toml"), "w") as f:
        f.write("\n".join(pins))


def cmd_release_tree(out, list_path, removed_path, kind):
    """OUT/release/ is the Linux fake release as a directory. KIND:
    plain     as it is;
    inside    the sysroot's crt2.o is a link to a file inside the release;
    escape    crt2.o is a link to OUT/secret.txt, outside the release;
    escape-ar bin/llvm-ar is a link to a file outside the release."""
    lst = read_list(list_path)
    removed = [
        l.strip() for l in open(removed_path).read().split("\n") if l.strip() and not l.strip().startswith("#")
    ]
    files, links = release_files("linux-x86_64", lst, removed)
    lib = "x86_64-w64-mingw32/lib"
    if kind == "inside":
        del files[f"{lib}/crt2.o"]
        links[f"{lib}/crt2.o"] = "../../real-crt2.o"
        files["real-crt2.o"] = (b"inside the release\n", 0o644)
    elif kind == "escape":
        del files[f"{lib}/crt2.o"]
        links[f"{lib}/crt2.o"] = "../../../secret.txt"
    elif kind == "escape-ar":
        ar = files.pop("bin/llvm-ar")
        write(os.path.join(out, "secret-ar"), ar[0], 0o755)
        links["bin/llvm-ar"] = "../../secret-ar"
    elif kind != "plain":
        raise SystemExit(f"unknown kind {kind}")
    write(os.path.join(out, "secret.txt"), b"outside the release\n")
    base = os.path.join(out, "release")
    for p, (data, mode) in files.items():
        write(os.path.join(base, p), data, mode)
    for p, target in links.items():
        os.makedirs(os.path.dirname(os.path.join(base, p)), exist_ok=True)
        os.symlink(target, os.path.join(base, p))


def load_script(path):
    spec = importlib.util.spec_from_file_location("dist_archive", path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def cmd_redirect(script, url):
    mod = load_script(script)
    handler = mod.HttpsOnlyRedirects("the-pinned-file.tar.xz")
    req = urllib.request.Request("https://example.invalid/a")
    try:
        new = handler.redirect_request(req, None, 302, "Found", {}, url)
    except mod.Refuse as e:
        print(f"refused: {e}")
        return
    print(f"followed: {new.full_url}")


def cmd_long_name(script, out):
    mod = load_script(script)
    os.makedirs(out, exist_ok=True)
    path = os.path.join(out, "long.tar.xz")
    with tarfile.open(path, "w:xz") as tf:
        tar_dir(tf, "top")
        tar_dir(tf, "top/bin")
        tar_file(tf, "top/bin/" + "a" * 300, b"x", 0o644)
    try:
        mod.unpack(path, "long.tar.xz", os.path.join(out, "dest"), lambda rel: True)
    except mod.Refuse as e:
        print(f"refused: {e}")
        return
    print("not refused")


def cmd_zip_chain(script, out):
    """A good chain in a zip, unpacked by the script's `unpack` (every member
    wanted): w.exe -> alias/w.real, alias -> ../lib/store (a link to a
    directory), lib/store/w.real the file. Prints the links and files that
    were written, and the text of w.exe read through the links."""
    mod = load_script(script)
    os.makedirs(out, exist_ok=True)
    path = os.path.join(out, "chain.zip")
    with zipfile.ZipFile(path, "w") as zf:
        zip_add(zf, "top/lib/store/w.real", b"behind two links in a zip\n", 0o755)
        zip_add(zf, "top/bin/alias", b"../lib/store", 0o777, stat.S_IFLNK)
        zip_add(zf, "top/bin/w.exe", b"alias/w.real", 0o777, stat.S_IFLNK)
    dest = os.path.join(out, "dest")
    try:
        ex = mod.unpack(path, "chain.zip", dest, lambda rel: rel == "bin/w.exe")
    except mod.Refuse as e:
        print(f"refused: {e}")
        return
    print("files:", ",".join(sorted(ex.files)))
    print("links:", ",".join(sorted(ex.links)))
    print("text:", open(os.path.join(dest, "bin/w.exe")).read().strip())


# -------------------------------------------------------------------- readers


def members(path):
    """(type, mode, uid, gid, mtime, name, data-or-target) per member."""
    if path.endswith(".zip"):
        with zipfile.ZipFile(path) as zf:
            for info in zf.infolist():
                mode = (info.external_attr >> 16) & 0o7777
                mtime = calendar.timegm(info.date_time + (0, 0, 0))
                fmt = stat.S_IFMT(info.external_attr >> 16)
                name = info.filename.rstrip("/")
                if info.is_dir():
                    yield "d", mode, 0, 0, mtime, name, ""
                elif fmt == stat.S_IFLNK:
                    yield "l", mode, 0, 0, mtime, name, zf.read(info).decode()
                else:
                    yield "f", mode, 0, 0, mtime, name, zf.read(info)
    else:
        with tarfile.open(path, "r:xz") as tf:
            for m in tf:
                name = m.name.rstrip("/")
                if m.isdir():
                    yield "d", m.mode, m.uid, m.gid, m.mtime, name, ""
                elif m.issym():
                    yield "l", m.mode, m.uid, m.gid, m.mtime, name, m.linkname
                else:
                    yield "f", m.mode, m.uid, m.gid, m.mtime, name, tf.extractfile(m).read()


def cmd_list(path):
    for kind, mode, uid, gid, mtime, name, data in members(path):
        last = sha256_bytes(data) if kind == "f" else (data or "-")
        print(f"{kind} {mode:04o} {uid} {gid} {mtime} {name} {last}")


def cmd_cat(path, member):
    for kind, _, _, _, _, name, data in members(path):
        if name == member and kind == "f":
            sys.stdout.buffer.write(data)
            return
    raise SystemExit(f"no member {member}")


def member_data(path, member):
    for kind, _, _, _, _, name, data in members(path):
        if name == member and kind == "f":
            return data
    raise SystemExit(f"no member {member}")


def cmd_sha256(path, member):
    print(sha256_bytes(member_data(path, member)))


def cmd_unpack(path, dest):
    for kind, mode, _, _, _, name, data in members(path):
        if name.startswith("/") or ".." in name.split("/"):
            raise SystemExit(f"a member outside DEST: {name}")
        out = os.path.join(dest, *name.split("/"))
        if kind == "d":
            os.makedirs(out, exist_ok=True)
            continue
        os.makedirs(os.path.dirname(out), exist_ok=True)
        if kind == "l":
            os.symlink(data, out)
        else:
            with open(out, "wb") as f:
                f.write(data)
            os.chmod(out, mode & 0o777)


def cmd_fat_sha256(path, member):
    data = member_data(path, member)
    magic = b"!<fakefat>\n"
    if not data.startswith(magic):
        raise SystemExit(f"{member} is not a fake fat file")
    i = len(magic)
    while i < len(data):
        j = data.index(b"\n", i)
        arch, size = data[i:j].decode().split()
        print(arch, sha256_bytes(data[j + 1 : j + 1 + int(size)]))
        i = j + 1 + int(size)


def main(argv):
    cmd = argv[0]
    if cmd == "products":
        cmd_products(argv[1], argv[2])
    elif cmd == "sums":
        write_sums(argv[1])
    elif cmd == "llvm-mingw":
        cmd_llvm_mingw(argv[1], argv[2], argv[3], argv[4] if len(argv) > 4 else None)
    elif cmd == "release-tree":
        cmd_release_tree(argv[1], argv[2], argv[3], argv[4])
    elif cmd == "redirect":
        cmd_redirect(argv[1], argv[2])
    elif cmd == "long-name":
        cmd_long_name(argv[1], argv[2])
    elif cmd == "zip-chain":
        cmd_zip_chain(argv[1], argv[2])
    elif cmd == "list":
        cmd_list(argv[1])
    elif cmd == "cat":
        cmd_cat(argv[1], argv[2])
    elif cmd == "sha256":
        cmd_sha256(argv[1], argv[2])
    elif cmd == "fat-sha256":
        cmd_fat_sha256(argv[1], argv[2])
    elif cmd == "unpack":
        cmd_unpack(argv[1], argv[2])
    else:
        raise SystemExit(f"unknown command {cmd}")


if __name__ == "__main__":
    main(sys.argv[1:])
