#!/usr/bin/env python3
"""Small inputs for the tests of scripts/dist-scan.py (tests/dist.rs,
FEAT-0347 unit R2). Standard library only. Each command writes files that
the tests then put into dummy trees; none of them holds a real program.

    make_inputs.py elf OUT NAME...
        A minimal ELF64 (shared object, x86-64) whose `.gnu.version_r` needs
        each NAME (`GLIBC_2.34`, `GLIBCXX_3.4.30`, ...): what `readelf -V`
        reads. Layout (ELF-64 object file format, System V ABI):

          0x00  ELF header (64 bytes)
          0x40  .dynstr           the strings of the version needs
                .gnu.version_r    SHT_GNU_verneed: per needed file one Verneed
                                  (16 bytes) followed by its Vernaux (16 bytes
                                  each), 8-aligned
                .shstrtab         the names of the sections
                section headers   4 x 64 bytes, 8-aligned:
                                  0 null, 1 .dynstr, 2 .gnu.version_r
                                  (sh_link = 1, sh_info = number of Verneed),
                                  3 .shstrtab (e_shstrndx)

    make_inputs.py elf OUT [--section NAME=FLAGS]... NAME...
        The same, with an empty section NAME and the sh_flags FLAGS (a number,
        `0x2` is SHF_ALLOC) after `.shstrtab` for each --section: e.g.
        `--section .debug_info=0` (debug information) or
        `--section .debug_gdb_scripts=2` (the loaded one of every rustc build).

    make_inputs.py rel OUT [--rodata TEXT] [--undefined NAME]... NAME...
        A minimal ELF64 relocatable object (x86-64), a member of the runtime
        archives: `.rodata` holding TEXT, and a symbol table that defines the
        global functions NAME... (and lists the --undefined ones as undefined).

    make_inputs.py pe OUT DLL...
        A minimal PE32+ (x86-64) with one section that holds an import
        directory naming each DLL (no thunks: only the names are read).

    make_inputs.py ar OUT NAME=FILE...
        An `ar` archive (the GNU form, as the COFF `.lib` and the `.a` files
        are) whose members are the files; a name that is long or holds a
        `/` goes to the `//` name table.

    make_inputs.py sdk TREE HASHES --files LIST --symlinks LIST
        The Open SDK tree of the two lists of dist/ (open-sdk.files.sha256,
        open-sdk.symlinks) under TREE/lib/cirka/sysroot/macos/MacOSX11.3.sdk/,
        with dummy contents (one line per file), and in HASHES the sha256sum
        list (`./<path>`) of those contents.
"""

import hashlib
import os
import struct
import sys


def elf_hash(name):
    """The System V ELF hash of a symbol or version name."""
    h = 0
    for c in name.encode():
        h = ((h << 4) + c) & 0xFFFFFFFF
        g = h & 0xF0000000
        if g:
            h ^= g >> 24
        h &= ~g & 0xFFFFFFFF
    return h


def align(n, to):
    return (n + to - 1) // to * to


def make_elf(names, extra=()):
    """`extra`: [(section name, sh_flags)], empty PROGBITS sections that come
    after `.shstrtab` (e.g. (".debug_info", 0), or (".debug_gdb_scripts", 2),
    the loaded one that rustc puts into every linux-gnu executable)."""
    groups = {}
    for n in names:
        lib = "libstdc++.so.6" if n.startswith(("GLIBCXX_", "CXXABI_")) else "libc.so.6"
        groups.setdefault(lib, []).append(n)

    dynstr = bytearray(b"\0")

    def add(text):
        off = len(dynstr)
        dynstr.extend(text.encode() + b"\0")
        return off

    need = bytearray()
    other = 2  # version indexes 0 and 1 are reserved
    files = list(groups.items())
    for i, (lib, versions) in enumerate(files):
        file_off = add(lib)
        size = 16 + 16 * len(versions)
        vn_next = 0 if i == len(files) - 1 else size
        # Elf64_Verneed: vn_version u16, vn_cnt u16, vn_file u32, vn_aux u32, vn_next u32
        need += struct.pack("<HHIII", 1, len(versions), file_off, 16, vn_next)
        for j, v in enumerate(versions):
            vna_next = 0 if j == len(versions) - 1 else 16
            # Elf64_Vernaux: vna_hash u32, vna_flags u16, vna_other u16, vna_name u32, vna_next u32
            need += struct.pack("<IHHII", elf_hash(v), 0, other, add(v), vna_next)
            other += 1

    shstr = bytearray(b"\0")
    names_at = {}
    for s in (".dynstr", ".gnu.version_r", ".shstrtab") + tuple(n for n, _f in extra):
        names_at[s] = len(shstr)
        shstr.extend(s.encode() + b"\0")

    dynstr_off = 64
    need_off = align(dynstr_off + len(dynstr), 8)
    shstr_off = need_off + len(need)
    sh_off = align(shstr_off + len(shstr), 8)

    ident = b"\x7fELF" + bytes([2, 1, 1, 0, 0]) + bytes(7)  # 64-bit, little-endian, version 1
    header = ident + struct.pack(
        "<HHIQQQIHHHHHH",
        3,  # e_type: ET_DYN
        62,  # e_machine: EM_X86_64
        1,  # e_version
        0,  # e_entry
        0,  # e_phoff
        sh_off,  # e_shoff
        0,  # e_flags
        64,  # e_ehsize
        56,  # e_phentsize
        0,  # e_phnum
        64,  # e_shentsize
        4 + len(extra),  # e_shnum
        3,  # e_shstrndx
    )
    assert len(header) == 64

    def shdr(name, typ, flags, off, size, link, info, alignment):
        return struct.pack("<IIQQQQIIQQ", name, typ, flags, 0, off, size, link, info, alignment, 0)

    sections = (
        bytes(64)
        + shdr(names_at[".dynstr"], 3, 2, dynstr_off, len(dynstr), 0, 0, 1)  # SHT_STRTAB, SHF_ALLOC
        + shdr(names_at[".gnu.version_r"], 0x6FFFFFFE, 2, need_off, len(need), 1, len(files), 8)
        + shdr(names_at[".shstrtab"], 3, 0, shstr_off, len(shstr), 0, 0, 1)
        + b"".join(shdr(names_at[n], 1, f, shstr_off, 0, 0, 0, 1) for n, f in extra)  # SHT_PROGBITS, no bytes
    )
    assert len(sections) == 256 + 64 * len(extra)

    out = bytearray(header)
    out += dynstr
    out += bytes(need_off - len(out))
    out += need
    out += shstr
    out += bytes(sh_off - len(out))
    out += sections
    return bytes(out)


def make_rel(defined=(), undefined=(), rodata=b""):
    """A minimal ELF64 relocatable object (ET_REL, x86-64), as the members of
    the `libcirka_rt.a` archives are: `.rodata` holding `rodata`, and a symbol
    table (`.symtab` with `.strtab`) that defines each global function of
    `defined` and lists each of `undefined` as undefined."""
    strtab = bytearray(b"\0")
    symtab = bytearray(24)  # the null symbol
    for i, (name, shndx) in enumerate([(n, 1) for n in defined] + [(n, 0) for n in undefined]):
        # Elf64_Sym: st_name u32, st_info u8, st_other u8, st_shndx u16, st_value u64, st_size u64
        symtab += struct.pack("<IBBHQQ", len(strtab), 0x12, 0, shndx, 0, 0)  # STB_GLOBAL, STT_FUNC
        strtab.extend(name.encode() + b"\0")
    shstr = bytearray(b"\0")
    names_at = {}
    for s in (".rodata", ".symtab", ".strtab", ".shstrtab"):
        names_at[s] = len(shstr)
        shstr.extend(s.encode() + b"\0")
    ro_off = 64
    str_off = ro_off + len(rodata)
    sym_off = align(str_off + len(strtab), 8)
    shstr_off = sym_off + len(symtab)
    sh_off = align(shstr_off + len(shstr), 8)
    ident = b"\x7fELF" + bytes([2, 1, 1, 0, 0]) + bytes(7)
    header = ident + struct.pack(
        "<HHIQQQIHHHHHH",
        1,  # e_type: ET_REL
        62,  # e_machine: EM_X86_64
        1,  # e_version
        0,  # e_entry
        0,  # e_phoff
        sh_off,  # e_shoff
        0,  # e_flags
        64,  # e_ehsize
        0,  # e_phentsize
        0,  # e_phnum
        64,  # e_shentsize
        5,  # e_shnum
        4,  # e_shstrndx
    )
    assert len(header) == 64

    def shdr(name, typ, flags, off, size, link, info, alignment, entsize=0):
        return struct.pack("<IIQQQQIIQQ", name, typ, flags, 0, off, size, link, info, alignment, entsize)

    sections = (
        bytes(64)
        + shdr(names_at[".rodata"], 1, 2, ro_off, len(rodata), 0, 0, 1)  # SHT_PROGBITS, SHF_ALLOC
        + shdr(names_at[".symtab"], 2, 0, sym_off, len(symtab), 3, 1, 8, 24)  # link = .strtab, info = first global
        + shdr(names_at[".strtab"], 3, 0, str_off, len(strtab), 0, 0, 1)
        + shdr(names_at[".shstrtab"], 3, 0, shstr_off, len(shstr), 0, 0, 1)
    )
    out = bytearray(header)
    out += rodata
    out += strtab
    out += bytes(sym_off - len(out))
    out += symtab
    out += shstr
    out += bytes(sh_off - len(out))
    out += sections
    return bytes(out)


def make_pe(dlls):
    """A PE32+ with the import directory of `dlls` in the section `.idata`
    (virtual address 0x1000, at file offset 0x200)."""
    section_va = 0x1000
    raw_off = 0x200
    table = 20 * (len(dlls) + 1)  # the descriptors, then an all-zero one
    body = bytearray(table)
    for i, dll in enumerate(dlls):
        name_rva = section_va + len(body)
        body += dll.encode() + b"\0"
        # IMAGE_IMPORT_DESCRIPTOR: OriginalFirstThunk, TimeDateStamp, ForwarderChain, Name, FirstThunk
        struct.pack_into("<IIIII", body, 20 * i, 0, 0, 0, name_rva, 0)
    raw_size = align(len(body), 0x200)
    body += bytes(raw_size - len(body))

    dos = bytearray(64)
    dos[0:2] = b"MZ"
    struct.pack_into("<I", dos, 0x3C, 0x40)  # e_lfanew
    coff = struct.pack(
        "<HHIIIHH",
        0x8664,  # Machine: x86-64
        1,  # NumberOfSections
        0,
        0,
        0,
        240,  # SizeOfOptionalHeader (PE32+, 16 data directories)
        0x22,  # executable, large address aware
    )
    opt = bytearray(240)
    struct.pack_into("<H", opt, 0, 0x20B)  # magic: PE32+
    struct.pack_into("<I", opt, 32, 0x1000)  # SectionAlignment
    struct.pack_into("<I", opt, 36, 0x200)  # FileAlignment
    struct.pack_into("<I", opt, 56, 0x2000)  # SizeOfImage
    struct.pack_into("<I", opt, 60, 0x200)  # SizeOfHeaders
    struct.pack_into("<H", opt, 68, 3)  # Subsystem: console
    struct.pack_into("<I", opt, 108, 16)  # NumberOfRvaAndSizes
    struct.pack_into("<II", opt, 112 + 8, section_va, table)  # directory 1: imports
    sect = bytearray(40)
    sect[0:8] = b".idata\0\0"
    struct.pack_into("<IIII", sect, 8, raw_size, section_va, raw_size, raw_off)
    struct.pack_into("<I", sect, 36, 0xC0000040)  # initialized data, readable, writable
    head = bytes(dos) + b"PE\0\0" + coff + bytes(opt) + bytes(sect)
    assert len(head) <= raw_off
    return head + bytes(raw_off - len(head)) + bytes(body)


def make_ar(members):
    """members: [(name, bytes)]."""
    table = bytearray()
    names = []
    for name, _ in members:
        if len(name) <= 15 and "/" not in name:
            names.append(name + "/")
        else:
            names.append("/%d" % len(table))
            table += name.encode() + b"/\n"

    def member(name, payload):
        head = "%-16s%-12d%-6d%-6d%-8s%-10d`\n" % (name, 0, 0, 0, "100644", len(payload))
        assert len(head) == 60
        pad = b"\n" if len(payload) % 2 else b""
        return head.encode() + payload + pad

    out = bytearray(b"!<arch>\n")
    if table:
        out += member("//", bytes(table))
    for label, (_, payload) in zip(names, members):
        out += member(label, payload)
    return bytes(out)


def make_sdk(tree, hashes, files, symlinks):
    base = os.path.join(tree, "lib", "cirka", "sysroot", "macos", "MacOSX11.3.sdk")
    lines = []
    with open(files, encoding="utf-8") as f:
        for line in f.read().split("\n"):
            if not line:
                continue
            path = line.split("  ", 1)[1]
            assert path.startswith("./")
            dest = os.path.join(base, *path[2:].split("/"))
            os.makedirs(os.path.dirname(dest), exist_ok=True)
            body = ("dummy " + path + "\n").encode()
            with open(dest, "wb") as out:
                out.write(body)
            lines.append("%s  %s\n" % (hashlib.sha256(body).hexdigest(), path))
    with open(symlinks, encoding="utf-8") as f:
        for line in f.read().split("\n"):
            if not line:
                continue
            path, target = line.split(" -> ", 1)
            dest = os.path.join(base, *path[2:].split("/"))
            os.makedirs(os.path.dirname(dest), exist_ok=True)
            os.symlink(target, dest)
    with open(hashes, "w", encoding="utf-8") as out:
        out.writelines(lines)


def main(argv):
    if len(argv) >= 3 and argv[0] in ("elf", "rel"):
        names, extra, undefined, rodata = [], [], [], b""
        rest = iter(argv[2:])
        for arg in rest:
            if arg == "--section" and argv[0] == "elf":
                name, _, flags = next(rest).partition("=")
                extra.append((name, int(flags, 0)))
            elif arg == "--rodata" and argv[0] == "rel":
                rodata = next(rest).encode()
            elif arg == "--undefined" and argv[0] == "rel":
                undefined.append(next(rest))
            else:
                names.append(arg)
        data = make_elf(names, extra) if argv[0] == "elf" else make_rel(names, undefined, rodata)
    elif len(argv) >= 3 and argv[0] == "pe":
        data = make_pe(argv[2:])
    elif len(argv) >= 2 and argv[0] == "ar":
        members = []
        for spec in argv[2:]:
            name, _, path = spec.partition("=")
            with open(path, "rb") as f:
                members.append((name, f.read()))
        data = make_ar(members)
    elif len(argv) == 7 and argv[0] == "sdk" and argv[3] == "--files" and argv[5] == "--symlinks":
        make_sdk(argv[1], argv[2], argv[4], argv[6])
        return 0
    else:
        print(__doc__, file=sys.stderr)
        return 2
    with open(argv[1], "wb") as f:
        f.write(data)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
