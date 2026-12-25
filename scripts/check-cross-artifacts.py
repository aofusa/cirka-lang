#!/usr/bin/env python3
"""Checks the files that scripts/build-cross.sh copied out of Docker
(FEAT-0053, FEAT-0054, docs/design/10-testing.md section 6.2). Standard
library only; nothing is executed.

    python3 -I scripts/check-cross-artifacts.py windows DIR [--tests]
    python3 -I scripts/check-cross-artifacts.py macos DIR [--arch universal2|x86_64|aarch64]
    python3 -I scripts/check-cross-artifacts.py --self-test

windows: DIR/cirka.exe and DIR/achc.exe are PE files for x86-64 (machine
0x8664, PE32+), console programs (subsystem 3), whose import tables name no
C runtime DLL (vcruntime*, msvcp*, msvcr*, concrt*, vccorlib*, ucrtbase*,
msvcrt.dll, api-ms-win-crt-*, in any case) and do name KERNEL32.dll: the C
runtime is linked in (`+crt-static`), so the program starts on a Windows that
has no redistributable package. The delay-load table is read too.

macos: DIR/cirka and DIR/achc are Mach-O executables: a fat file with an
x86_64 and an arm64 slice (universal2, the default), or one 64-bit slice of
the architecture given. Every arm64 slice must carry a code signature (an
LC_CODE_SIGNATURE load command; the linker signs ad hoc): arm64 macOS kills
unsigned code when it starts. The x86_64 slices need none.

windows --tests: DIR/tests-win/ (build-cross.sh --tests, ADR-284) has a
manifest.tsv whose lines name files that exist, and every .exe under
DIR/tests-win/bin is checked as above: an x86-64 console PE that imports no
C runtime DLL (VCRUNTIME140, MSVCP140, the debug CRTs `*d.dll`); KERNEL32,
bcrypt and the other system DLLs are fine.

Both: DIR/rt/<triple>/ (the runtime, built only with --runtime; Windows
also has DIR/rt/<triple>/debug/) holds archives that are not empty
(`!<arch>`). A `.lib` archive (Windows) must hold COFF objects for x86-64
(machine 0x8664) and nothing for another machine.

Exit status 0 when everything is as expected; else 1, with a line `FAIL`
for each problem.
"""

import argparse
import os
import re
import struct
import sys

# DLLs that a bare Windows does not have (the Visual C++ redistributable
# package installs them), and the dynamic universal C runtime. The C runtime
# is linked in (`+crt-static`, ADR-283), so none of these may be imported.
# Refused by prefix, case-insensitively, which also covers the debug `...d`
# forms and the `_1`, `_2`, `_threads` and `_atomic_wait` ones:
# vcruntime*, msvcp*, concrt*, vccorlib*, ucrtbase*; every api-ms-win-crt-*
# (the UCRT forwarders; the other api-ms-win-core-* names are Windows' own
# and are fine); and msvcrt.dll. Other names, such as msvcr120.dll, are
# refused too.
FORBIDDEN_PREFIXES = (
    "vcruntime",
    "msvcp",
    "msvcr",
    "concrt",
    "vccorlib",
    "ucrtbase",
    "api-ms-win-crt-",
)
# Every executable of a Windows build imports at least this DLL.
REQUIRED_DLL = "kernel32.dll"


def forbidden_dll(name):
    """Whether the import name is a C runtime DLL that must not be used."""
    low = name.lower()
    return low.startswith(FORBIDDEN_PREFIXES)


def crt_problem(dlls):
    """A message when the import list breaks the static-CRT rules, else None."""
    bad = [d for d in dlls if forbidden_dll(d)]
    if bad:
        return "imports the C runtime DLLs " + ", ".join(bad) + " (link the C runtime statically: +crt-static)"
    if REQUIRED_DLL not in (d.lower() for d in dlls):
        return "does not import KERNEL32.dll (an empty or unexpected import table)"
    return None


PE_MACHINE_X86_64 = 0x8664
PE_SUBSYSTEM_CONSOLE = 3

MACH_MAGIC_64 = 0xFEEDFACF  # little-endian 64-bit header
FAT_MAGIC = 0xCAFEBABE  # big-endian fat header
FAT_MAGIC_64 = 0xCAFEBABF
CPU_X86_64 = 0x01000007
CPU_ARM64 = 0x0100000C
MH_EXECUTE = 2
LC_CODE_SIGNATURE = 0x1D
MAX_LOAD_COMMANDS = 4096
CPU_NAMES = {CPU_X86_64: "x86_64", CPU_ARM64: "arm64"}
ARCH_CPUS = {
    "universal2": {CPU_X86_64, CPU_ARM64},
    "x86_64": {CPU_X86_64},
    "aarch64": {CPU_ARM64},
}


class Bad(Exception):
    """A file that is not what it should be."""


def read(path):
    try:
        with open(path, "rb") as f:
            return f.read()
    except OSError as e:
        raise Bad(f"cannot read: {e.strerror}")


def u16(data, off):
    if off + 2 > len(data):
        raise Bad("truncated")
    return struct.unpack_from("<H", data, off)[0]


def u32(data, off, endian="<"):
    if off + 4 > len(data):
        raise Bad("truncated")
    return struct.unpack_from(endian + "I", data, off)[0]


def pe_info(data):
    """(machine, optional-header magic, subsystem, [imported DLLs])."""
    if data[:2] != b"MZ":
        raise Bad("not a PE file (no MZ)")
    pe = u32(data, 0x3C)
    if data[pe : pe + 4] != b"PE\0\0":
        raise Bad("not a PE file (no PE signature)")
    machine = u16(data, pe + 4)
    nsec = u16(data, pe + 6)
    optsize = u16(data, pe + 20)
    opt = pe + 24
    magic = u16(data, opt)
    subsystem = u16(data, opt + 68)
    # The data directories follow the fixed part of the optional header.
    dirs = opt + (112 if magic == 0x20B else 96)
    sections = []
    for i in range(nsec):
        s = opt + optsize + 40 * i
        if s + 40 > len(data):
            raise Bad("truncated section table")
        vsize, va, rsize, raw = struct.unpack_from("<IIII", data, s + 8)
        sections.append((va, max(vsize, rsize), raw))

    def offset(rva):
        for va, size, raw in sections:
            if va <= rva < va + size:
                return raw + rva - va
        raise Bad(f"RVA {rva:#x} is outside every section")

    def cstring(off):
        end = data.find(b"\0", off)
        if end < 0:
            raise Bad("unterminated name")
        return data[off:end].decode("ascii", "replace")

    names = []
    # Directory 1: imports (20-byte entries, the name RVA at +12). The
    # delay-load directory, 13, has 32-byte entries with the name RVA at +4.
    for index, size, name_at in ((1, 20, 12), (13, 32, 4)):
        entry = dirs + 8 * index
        if entry + 8 > len(data):
            continue
        rva = u32(data, entry)
        if not rva:
            continue
        p = offset(rva)
        while True:
            if p + size > len(data):
                raise Bad("truncated import table")
            if not any(data[p : p + size]):
                break
            names.append(cstring(offset(u32(data, p + name_at))))
            p += size
    return machine, magic, subsystem, names


def check_pe(path):
    data = read(path)
    machine, magic, subsystem, dlls = pe_info(data)
    if machine != PE_MACHINE_X86_64:
        raise Bad(f"machine {machine:#06x}, expected {PE_MACHINE_X86_64:#06x} (x86-64)")
    if magic != 0x20B:
        raise Bad(f"optional header magic {magic:#x}, expected 0x20b (PE32+)")
    if subsystem != PE_SUBSYSTEM_CONSOLE:
        raise Bad(f"subsystem {subsystem}, expected {PE_SUBSYSTEM_CONSOLE} (console)")
    problem = crt_problem(dlls)
    if problem:
        raise Bad(problem)
    return f"PE x86-64 console, {len(dlls)} DLLs ({', '.join(dlls)}), no C runtime DLL"


def macho_slice(data, off):
    """(cputype, filetype, whether it has LC_CODE_SIGNATURE) of the 64-bit
    Mach-O header at `off`. The load commands are walked within the sizes
    the header gives, and within the file."""
    if u32(data, off) != MACH_MAGIC_64:
        raise Bad(f"slice at {off:#x} is not a 64-bit Mach-O (magic {u32(data, off):#x})")
    ncmds = u32(data, off + 16)
    sizeofcmds = u32(data, off + 20)
    if ncmds > MAX_LOAD_COMMANDS:
        raise Bad(f"slice at {off:#x} has {ncmds} load commands")
    pos = off + 32
    end = pos + sizeofcmds
    if end > len(data):
        raise Bad(f"slice at {off:#x}: the load commands end after the file")
    signed = False
    for _ in range(ncmds):
        if pos + 8 > end:
            raise Bad(f"slice at {off:#x}: the load commands are cut short")
        cmd = u32(data, pos)
        size = u32(data, pos + 4)
        if size < 8 or pos + size > end:
            raise Bad(f"slice at {off:#x}: a load command of size {size} at {pos:#x}")
        if cmd == LC_CODE_SIGNATURE:
            signed = True
        pos += size
    return u32(data, off + 4), u32(data, off + 12), signed


def check_macho(path, arch):
    data = read(path)
    if len(data) < 8:
        raise Bad("too short for a Mach-O file")
    slices = []
    magic_be = u32(data, 0, ">")
    if magic_be in (FAT_MAGIC, FAT_MAGIC_64):
        wide = magic_be == FAT_MAGIC_64
        n = u32(data, 4, ">")
        if not 0 < n < 32:
            raise Bad(f"fat header with {n} architectures")
        size = 32 if wide else 20
        for i in range(n):
            e = 8 + size * i
            cpu = u32(data, e, ">")
            if wide:
                off = struct.unpack_from(">Q", data, e + 8)[0]
            else:
                off = u32(data, e + 8, ">")
            slices.append((cpu, macho_slice(data, off)))
        for cpu, (inner, _, _) in slices:
            if cpu != inner:
                raise Bad(f"fat entry for cpu {cpu:#x} holds a slice for cpu {inner:#x}")
        kinds = [(cpu, ftype, signed) for cpu, (_, ftype, signed) in slices]
    elif u32(data, 0) == MACH_MAGIC_64:
        kinds = [macho_slice(data, 0)]
    else:
        raise Bad(f"not a Mach-O file (magic {u32(data, 0):#x})")
    cpus = {c for c, _, _ in kinds}
    want = ARCH_CPUS[arch]
    if cpus != want:
        have = ", ".join(sorted(CPU_NAMES.get(c, hex(c)) for c in cpus))
        need = ", ".join(sorted(CPU_NAMES[c] for c in want))
        raise Bad(f"architectures {have}, expected {need} ({arch})")
    for cpu, ftype, signed in kinds:
        if ftype != MH_EXECUTE:
            raise Bad(f"{CPU_NAMES.get(cpu, hex(cpu))} slice has file type {ftype}, expected {MH_EXECUTE} (executable)")
        if cpu == CPU_ARM64 and not signed:
            raise Bad("the arm64 slice has no code signature (LC_CODE_SIGNATURE): arm64 macOS does not run unsigned code")
    shape = "fat" if magic_be in (FAT_MAGIC, FAT_MAGIC_64) else "thin"
    sig = ", arm64 signed" if CPU_ARM64 in cpus else ""
    return f"Mach-O {shape} executable: " + ", ".join(sorted(CPU_NAMES[c] for c in cpus)) + sig


def archive_members(data):
    """(name, payload) of each member of an `ar` archive (GNU, BSD-less
    and COFF archives share the 60-byte member header)."""
    members = []
    pos = 8
    while pos < len(data):
        if pos + 60 > len(data):
            raise Bad(f"truncated member header at {pos:#x}")
        header = data[pos : pos + 60]
        if header[58:60] != b"`\n":
            raise Bad(f"bad member header at {pos:#x}")
        name = header[:16].decode("ascii", "replace").rstrip()
        try:
            size = int(header[48:58].decode("ascii").strip())
        except ValueError:
            raise Bad(f"bad member size at {pos:#x}")
        start = pos + 60
        if size < 0 or start + size > len(data):
            raise Bad(f"member {name!r} at {pos:#x} runs past the end")
        members.append((name, data[start : start + size]))
        pos = start + size + (size & 1)
    return members


def coff_machine(payload):
    """The Machine of a COFF object: at 0, or at 6 for a bigobj object or a
    short import object (they start with 0x0000 0xFFFF)."""
    if payload[:4] == b"\0\0\xff\xff":
        return u16(payload, 6)
    return u16(payload, 0)


def check_coff_archive(data):
    """The object members of a COFF archive are all for x86-64; the
    linker members (`/`, `//`, `/<ECSYMBOLS>/`) are skipped."""
    machines = {}
    for name, payload in archive_members(data):
        if name in ("/", "//") or name.startswith("/<"):
            continue
        try:
            machines[name] = coff_machine(payload)
        except Bad:
            raise Bad(f"member {name!r} is too short for a COFF header")
    if not machines:
        raise Bad("no object member")
    wrong = {n: m for n, m in machines.items() if m != PE_MACHINE_X86_64}
    if wrong:
        name, machine = sorted(wrong.items())[0]
        raise Bad(
            f"{len(wrong)} members not for x86-64, e.g. {name!r} with machine "
            f"{machine:#06x} (expected {PE_MACHINE_X86_64:#06x})"
        )
    return len(machines)


def check_archive(path):
    data = read(path)
    if not data.startswith(b"!<arch>\n"):
        raise Bad("not an archive (no `!<arch>` header)")
    if len(data) < 100:
        raise Bad("an empty archive")
    if path.endswith(".lib"):
        n = check_coff_archive(data)
        return f"archive, {len(data)} bytes, {n} COFF members for x86-64"
    return f"archive, {len(data)} bytes"


def check_archives(root):
    """The runtime archives under root/rt (when there are any)."""
    results = []
    rt = os.path.join(root, "rt")
    if not os.path.lexists(rt):
        return results
    if not os.path.isdir(rt):
        return [(rt, "not a directory (expected rt/<triple>/)", None)]
    for triple in sorted(os.listdir(rt)):
        d = os.path.join(rt, triple)
        if not os.path.isdir(d):
            results.append((d, "not a directory (expected rt/<triple>/)", None))
            continue
        # The flavours: rt/<triple>/<lib> and rt/<triple>/<flavour>/<lib>.
        for sub, _, names in sorted(os.walk(d)):
            for name in sorted(names):
                path = os.path.join(sub, name)
                try:
                    results.append((path, None, check_archive(path)))
                except Bad as e:
                    results.append((path, str(e), None))
    return results


MANIFEST_COLUMNS = 6


def check_tests(root):
    """DIR/tests-win of `build-cross.sh windows --tests`: (path, error or
    None, note) for the manifest and each executable."""
    results = []
    tests = os.path.join(root, "tests-win")
    manifest = os.path.join(tests, "manifest.tsv")
    try:
        text = read(manifest).decode("utf-8")
    except (Bad, UnicodeDecodeError) as e:
        return [(manifest, f"no manifest: {e}", None)]
    entries = 0
    problems = []
    for n, line in enumerate(text.splitlines(), 1):
        if not line.strip() or line.startswith("#"):
            continue
        cols = line.split("\t")
        if len(cols) != MANIFEST_COLUMNS:
            problems.append(f"line {n}: {len(cols)} columns, expected {MANIFEST_COLUMNS}")
            continue
        name, exe, stdout, code, stdin, _args = cols
        entries += 1
        try:
            int(code)
        except ValueError:
            problems.append(f"line {n} ({name}): exit code {code!r}")
        for rel in (exe, stdout, stdin):
            if rel != "-" and not os.path.isfile(os.path.join(tests, rel)):
                problems.append(f"line {n} ({name}): {rel} is missing")
    if not entries:
        problems.append("no entries")
    if problems:
        results.append((manifest, "; ".join(problems), None))
    else:
        results.append((manifest, None, f"{entries} entries"))
    bin_dir = os.path.join(tests, "bin")
    exes = sorted(
        n for n in (os.listdir(bin_dir) if os.path.isdir(bin_dir) else []) if n.lower().endswith(".exe")
    )
    if not exes:
        results.append((bin_dir, "no .exe", None))
    for name in exes:
        path = os.path.join(bin_dir, name)
        try:
            results.append((path, None, check_pe(path)))
        except Bad as e:
            results.append((path, str(e), None))
    return results


def self_test():
    """The classifier on known names; returns the number of failures."""
    failed = 0

    def expect(label, got, want):
        nonlocal failed
        if got != want:
            failed += 1
            print(f"FAIL self-test {label}: got {got!r}, expected {want!r}")

    for name in (
        "VCRUNTIME140_1.dll",
        "msvcp140d_atomic_wait.dll",
        "api-ms-win-crt-runtime-l1-1-0.dll",
        "ucrtbased.dll",
        "MSVCRT.dll",
        "concrt140.dll",
    ):
        expect(f"refuse {name}", forbidden_dll(name), True)
    for name in (
        "KERNEL32.dll",
        "bcrypt.dll",
        "ntdll.dll",
        "bcryptprimitives.dll",
        "api-ms-win-core-synch-l1-2-0.dll",
    ):
        expect(f"accept {name}", forbidden_dll(name), False)
    expect("empty import list", crt_problem([]) is not None, True)
    expect("no KERNEL32", crt_problem(["ntdll.dll"]) is not None, True)
    expect(
        "usual imports",
        crt_problem(["KERNEL32.dll", "bcrypt.dll", "ntdll.dll", "api-ms-win-core-synch-l1-2-0.dll"]),
        None,
    )
    expect("refused DLL named", "VCRUNTIME140_1.dll" in (crt_problem(["KERNEL32.dll", "VCRUNTIME140_1.dll"]) or ""), True)
    if not failed:
        print("ok   self-test")
    return failed


def main(argv):
    if argv == ["--self-test"]:
        return 1 if self_test() else 0
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("os", choices=["windows", "macos"])
    ap.add_argument("dir")
    ap.add_argument("--arch", choices=sorted(ARCH_CPUS), default="universal2")
    ap.add_argument("--tests", action="store_true", help="also DIR/tests-win (windows)")
    args = ap.parse_args(argv)
    if args.tests and args.os != "windows":
        ap.error("--tests is for windows only")
    if args.os == "windows":
        files = [("cirka.exe", check_pe), ("achc.exe", check_pe)]
    else:
        files = [(n, lambda p: check_macho(p, args.arch)) for n in ("cirka", "achc")]
    failed = 0
    for name, check in files:
        path = os.path.join(args.dir, name)
        try:
            print(f"ok   {path}: {check(path)}")
        except Bad as e:
            failed += 1
            print(f"FAIL {path}: {e}")
    extra = check_tests(args.dir) if args.tests else []
    for path, err, ok in check_archives(args.dir) + extra:
        if err:
            failed += 1
            print(f"FAIL {path}: {err}")
        else:
            print(f"ok   {path}: {ok}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
