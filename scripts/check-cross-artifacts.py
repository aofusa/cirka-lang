#!/usr/bin/env python3
"""Checks the files that scripts/build-cross.sh copied out of Docker
(FEAT-0053, FEAT-0054, docs/design/10-testing.md section 6.2). Standard
library only; nothing is executed.

    python3 -I scripts/check-cross-artifacts.py windows DIR
    python3 -I scripts/check-cross-artifacts.py macos DIR [--arch universal2|x86_64|aarch64]

windows: DIR/cirka.exe and DIR/achc.exe are PE files for x86-64 (machine
0x8664, PE32+), console programs (subsystem 3), whose import tables name no
C runtime DLL of Visual C++ (VCRUNTIME, MSVCP, api-ms-win-crt-*): the C
runtime is linked in (`+crt-static`), so the program starts on a Windows that
has no redistributable package. The delay-load table is read too.

macos: DIR/cirka and DIR/achc are Mach-O executables: a fat file with an
x86_64 and an arm64 slice (universal2, the default), or one 64-bit slice of
the architecture given. Every arm64 slice must carry a code signature (an
LC_CODE_SIGNATURE load command; the linker signs ad hoc): arm64 macOS kills
unsigned code when it starts. The x86_64 slices need none.

Both: DIR/rt/<triple>/ (the runtime, built only with --runtime) holds an
archive that is not empty (`!<arch>`).

Exit status 0 when everything is as expected; else 1, with a line `FAIL`
for each problem.
"""

import argparse
import os
import re
import struct
import sys

# DLLs that a bare Windows does not have (the Visual C++ redistributable
# package installs them). api-ms-win-crt-* are the forwarders of the
# universal C runtime: Windows 10 has them, but a statically linked
# program does not import them, so one that does was linked dynamically.
FORBIDDEN = re.compile(
    r"^(vcruntime\d+(_\d+)?|msvcp\d+(_\w+)?|concrt\d+|vccorlib\d+|ucrtbased?|api-ms-win-crt-.*)\.dll$",
    re.I,
)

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
    bad = [d for d in dlls if FORBIDDEN.match(d)]
    if bad:
        raise Bad(
            "imports the C runtime DLLs "
            + ", ".join(bad)
            + " (link the C runtime statically: +crt-static)"
        )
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
        for name in sorted(os.listdir(d)):
            path = os.path.join(d, name)
            try:
                data = read(path)
                if not data.startswith(b"!<arch>\n"):
                    raise Bad("not an archive (no `!<arch>` header)")
                if len(data) < 100:
                    raise Bad("an empty archive")
                results.append((path, None, f"archive, {len(data)} bytes"))
            except Bad as e:
                results.append((path, str(e), None))
    return results


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("os", choices=["windows", "macos"])
    ap.add_argument("dir")
    ap.add_argument("--arch", choices=sorted(ARCH_CPUS), default="universal2")
    args = ap.parse_args(argv)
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
    for path, err, ok in check_archives(args.dir):
        if err:
            failed += 1
            print(f"FAIL {path}: {err}")
        else:
            print(f"ok   {path}: {ok}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
