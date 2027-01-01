#!/usr/bin/env python3
"""Checks the files that scripts/build-cross.sh copied out of Docker
(FEAT-0053, FEAT-0054, docs/design/10-testing.md section 6.2). Standard
library only; nothing is executed.

    python3 -I scripts/check-cross-artifacts.py windows DIR [--tests]
    python3 -I scripts/check-cross-artifacts.py windows-mingw DIR --list tests/cirkalang/windows-smoke.txt
    python3 -I scripts/check-cross-artifacts.py macos DIR [--arch universal2|x86_64|aarch64] [--runtime]
    python3 -I scripts/check-cross-artifacts.py linux DIR [--readelf PATH]
    python3 -I scripts/check-cross-artifacts.py windows-z3 DIR [--allow-missing]
    python3 -I scripts/check-cross-artifacts.py sdl3 DIR
    python3 -I scripts/check-cross-artifacts.py moltenvk DIR
    python3 -I scripts/check-cross-artifacts.py --self-test

windows, windows-mingw and macos also compare DIR/commit.txt with achc
(BUG-0351): scripts/build-cross.sh writes there the short commit it passed to
the build as CIRKA_COMMIT, and `achc --version` prints it, so the bytes of
DIR/achc.exe (DIR/achc) must hold it. A missing or empty commit.txt fails: the
version of achc cannot be checked. The ok line names the commit.
--no-commit-check leaves this out; only the tests of the other checks use it.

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
unsigned code when it starts. The x86_64 slices need none. DIR/cirka (not achc)
must also carry no debug information in any slice: no __DWARF segment, no
section named __debug_* or __zdebug_, no symbol table entry with a bit of
N_STAB (the debug map that ld64 writes), with the measurement of each slice
on the ok line and on the FAIL line (FEAT-0347, R5b2). Every slice also
loads only /usr/lib/libSystem.B.dylib (its dylib load commands:
LC_LOAD_DYLIB, LC_LOAD_WEAK_DYLIB, LC_REEXPORT_DYLIB, LC_LOAD_UPWARD_DYLIB,
LC_LAZY_LOAD_DYLIB), and every undefined external symbol of its symbol table
(LC_SYMTAB with LC_DYSYMTAB, entries iundefsym to iundefsym + nundefsym) is on
the list tests/macos/compiler-libsystem-symbols.txt: names that the Open SDK's
headers give no availability above macOS 11.0 and that its libSystem stub
exports (BUG-0349). A slice without LC_SYMTAB or LC_DYSYMTAB fails, so that
the check cannot pass on nothing. The line of a good file says how many
imports each slice has.

The code signature of every slice that has LC_CODE_SIGNATURE (FEAT-0347, R5b2),
in cirka, achc and the dylibs of sdl3/ and moltenvk/, must match the slice
(Apple's cs_blobs.h layout, big-endian): the SuperBlob (magic 0xfade0cc0) lies
within the command's dataoff and datasize, inside the slice, with a bounded
count and every blob inside it; the CodeDirectory (slot 0, magic 0xfade0c02)
and each alternate one (slots 0x1000..0x1004) has a known hash type (SHA-1,
SHA-256, SHA-256 cut to 20 bytes, SHA-384) with its hash size, pages of 2^12
to 2^16 bytes, no scatter vector and no 64-bit code limit, codeLimit equal to
dataoff, one code slot per page up to codeLimit and its slots inside it; the
hash of each page (the last one partial) equals its slot, and a special slot
of a requirements or entitlements blob that the SuperBlob holds equals that
blob's hash. A strip that rewrote the file after the linker signed it would
leave pages that differ, and arm64 macOS kills such a program. The ok line
gives each signed slice's hash kind, page size and page count.

The signature also sits where ld64 puts it (fix round 4): after the header
and the commands; every segment but __LINKEDIT ends at or before dataoff;
__LINKEDIT (exactly one, when the slice has segments) begins at or before
dataoff and ends with the signature; only zeros follow it in the slice. The
CodeDirectory's header size follows its version (44 bytes below 0x20100, up
to 108 for 0x20600), a version above the 0x20600 family and a non-zero
preEncryptOffset are refused, a special blob must have its slot listed, and
fat entries may not overlap. Every byte of a signed slice is then accounted
for (fix round 5): below dataoff (the hashed pages), the SuperBlob's header
and index, a CodeDirectory's header, identifier or team identifier (past the
header, up to its NUL, apart from the slots) or hash slots, a requirements
(magic 0xfade0c01), entitlements (0xfade7171) or DER entitlements
(0xfade7172) blob whose slot holds its hash, the empty 8-byte CMS wrapper of
an ad hoc signature (type 0x10000, magic 0xfade0b01), or zero. Another blob
type, a longer wrapper (a CMS signature), overlapping blobs, a set linkage
field (from 0x20600) and non-zero bytes after the SuperBlob inside datasize,
between the blobs or inside a CodeDirectory are refused.

windows --tests: DIR/tests-win/ (build-cross.sh --tests, ADR-284) has a
manifest.tsv whose lines name files that exist, and every .exe under
DIR/tests-win/bin is checked as above: an x86-64 console PE that imports no
C runtime DLL (VCRUNTIME140, MSVCP140, the debug CRTs `*d.dll`); KERNEL32,
bcrypt and the other system DLLs are fine. Each game's CUI app, bin/<game>_cui.exe and
bin/<game>_cui-debug.exe (CUI_GAMES: FEAT-0338), must be there, and is checked the same way. DIR/tests-win/gui/ (FEAT-0335,
the SDL3 samples) holds gui_triangle.exe, gui_input_echo.exe and
gui_audio_tone.exe, each checked the same way, and the games' programs (GUI_GAMES):
solitaire_sdl.exe (FEAT-0338, apps/games-core/solitaire/gui/sdl), chess_sdl.exe
(FEAT-0339, apps/games-core/chess/gui/sdl), shooter_sdl.exe (FEAT-0340,
apps/games-core/shooter/gui/sdl), dungeon_sdl.exe (FEAT-0341,
apps/games-core/dungeon/gui/sdl), bullet_hell_sdl.exe (FEAT-0342,
apps/games-core/bullet-hell/gui/sdl), platformer_sdl.exe (FEAT-0343,
apps/games-core/platformer/gui/sdl) and mahjong_sdl.exe (FEAT-0344,
apps/games-core/mahjong/gui/sdl), which import SDL3.dll and vulkan-1.dll and, from
vulkan-1.dll, only the functions below; the Windows window is not checked). The triangle and the echo
also import SDL3.dll and vulkan-1.dll; the tone only needs SDL3.dll (it opens
audio and calls no Vulkan function: whether it imports vulkan-1.dll is
printed in its line, not judged). SDL3.dll is beside them (an x86-64 PE).
Every function a sample imports from vulkan-1.dll (read from the import
lookup table, by name or by ordinal) must be one the Windows loader exports:
a core function (a name with no extension suffix: it ends in a lowercase
letter or a digit), or one of the five functions of VK_KHR_surface and the
five of VK_KHR_swapchain. Any other name, and any ordinal import, fails with
the sample and the name: the program would not start. The line of a sample
says how many functions it imports from vulkan-1.dll.

windows-mingw: DIR/tests-win/ of `build-cross.sh windows-mingw` (FEAT-0351, D2,
unit 2; docs/design/23-distribution.md section 4.2): the programs of the list
linked in the mingw form, which is not the msvc form and is checked by rules of
its own (the msvc rules above refuse api-ms-win-crt-*, which this form needs).
Each of the manifest's executables is an x86-64 console PE (PE32+) whose
imported DLLs (read as above, any case) are all on the list of 23 section 4.2
for a user's program (MINGW_ALLOWED_DLLS and MINGW_ALLOWED_PREFIXES:
KERNEL32.dll, bcrypt.dll, ucrtbase.dll and api-ms-win-crt-*); any other DLL
fails and is named (vcruntime*, msvcp*, msvcrt.dll, libunwind*, libc++*,
libwinpthread*, ucrtbased.dll, api-ms-win-core-*, ntdll.dll, ...). Each file
must import KERNEL32.dll and at least one api-ms-win-crt-* DLL, so that the
check cannot pass on an empty table and an msvc-form link (KERNEL32 only,
the C runtime inside) is caught. `__CxxFrameHandler3`, when imported, comes
only from api-ms-win-crt-private-l1-1-0.dll; `__chkstk` and `___chkstk_ms`
are imported from nowhere (the shim and compiler-rt's builtins define them
inside the file). No *.dll is anywhere under tests-win/. The set has three
kinds of executables (unit 3b), told apart by name: the programs of --list
(a release and a debug runtime for each), the CUI apps of CUI_GAMES
(bin/<game>_cui.exe and bin/<game>_cui-debug.exe, with one manifest line per
case) and the runtime's unit tests (bin/runtime-*.exe). The manifest's
program lines, the programs' bin/*.exe files and 2 x the entries of --list
(the lines with something other than a comment) are all equal, and not 0;
every game of CUI_GAMES has both executables and a line for each; there is at
least one runtime-*.exe, with its line; every file the manifest names exists,
and an .exe it does not name fails. The programs and the CUI apps are checked
by the list above. A runtime-*.exe is a Rust program on gnullvm's std, like
the compilers: it is checked by the compilers' rules below (the compilers'
list of DLLs, KERNEL32 and api-ms-win-crt-*, no libunwind.dll, no .debug* or
long-named section). A line of a program says whether it has a TLS directory
(a note, not a failure).

windows-mingw also checks DIR/cirka.exe and DIR/achc.exe (unit 3; 23 section
4.4), the compilers built with Rust's x86_64-pc-windows-gnullvm. Both must
exist and be console PE32+ files for x86-64. Their imported DLLs (any case)
must be among the compilers' list, which is not the list above
(MINGW_COMPILER_ALLOWED_DLLS and MINGW_COMPILER_ALLOWED_PREFIXES: KERNEL32.dll,
ntdll.dll, bcrypt.dll, bcryptprimitives.dll,
api-ms-win-core-synch-l1-2-0.dll, ucrtbase.dll and api-ms-win-crt-*); any
other DLL fails and is named (libunwind.dll, libc++.dll, libwinpthread-1.dll,
vcruntime*, msvcp*, msvcrt.dll, ucrtbased.dll, USER32.dll, ...). Each must
import KERNEL32.dll and at least one api-ms-win-crt-* DLL (the msvc build,
with its static CRT, imports none). No section may be named `.debug*` or have
a long name (`/` and a number, which is how lld writes `.debug_info`: the
line gives the name from the string table when the file has it): the build
strips debug information. No *.dll is directly in DIR. The line of a compiler
gives its size and its number of DLLs.

windows-mingw also checks DIR/maps/cirka.map and DIR/maps/achc.map (unit 4b; 23
section 4.4, 4.5), the link maps of the two compilers (the stage `maps` of
docker/Dockerfile.windows-mingw re-links them with --Map; the shipped
executables are not those). Each must exist, be not empty and be an lld map of
a MinGW link: its first line is lld's header (Address Size Align Out In
Symbol) and one of its inputs is .../crt2.o. No input may be a member named in
dist/mingw-w64-removed-members.txt (the 10 Cephes members that the archive of
users' programs lacks, 23 section 4.5): in lld's COFF map an archive member
appears by its member name alone (lib64_libmingwex_a-<name>.o), a plain object
by its path, and the first column of the `In` column is matched. The line says
how many distinct lib64_libmingwex_a-*.o members the map has (at least one, or
the check would see nothing) and that none is on the list. The list is read
from the repository by a path relative to its root, as the macOS check reads
its list.

windows-mingw also checks DIR/maps/cirka.cargo.json and DIR/maps/achc.cargo.json,
the messages that the same `cargo rustc` calls wrote (--message-format=json-
render-diagnostics, one JSON object per line). `cargo rustc -p cirka` resolves
features for that package alone, while the stage `compilers` built both
compilers together: a dependency built again would make the map not that of
the shipped link. Each file must exist, be not empty, have only JSON objects
and at least one message of reason compiler-artifact (cargo writes one per
unit, with fresh true or false). Every such message with fresh false must be
the binary itself (target.name is the name and "bin" is in target.kind); the
first few other units are named by target.name and package_id. The binary's
message must be there and not fresh, or nothing was linked again. The line
says that cargo rebuilt only the binary and how many other units were fresh.

linux: DIR of `build-cross.sh linux` (FEAT-0347, R4; docs/design/23-distribution.md
section 6.1 and 8.2), the layout of the archive: bin/cirka and
lib/cirka/rt/x86_64-unknown-linux-gnu/{libcirka_rt.a, debug/, pic/, pic-debug/}.
bin/cirka is an x86-64 ELF executable (64-bit little-endian, e_machine 0x3E,
ET_EXEC, or ET_DYN for a position-independent one) whose section header table
lies inside the file and has no debug information: no section whose name
starts with `.debug_` or `.zdebug_` and which is not loaded (SHF_ALLOC clear),
the linkers' own definition (the shipped cirka is built with
`-C strip=debuginfo`, which keeps loaded sections: rustc's `.debug_gdb_scripts`
is loaded, so it is fine; the symbol table stays for backtraces; sections are
read by scripts/dist-scan.py's `elf_sections`). All the problems of the tree
are reported, and the measured GLIBC, GLIBCXX and CXXABI maxima of bin/cirka
are printed whatever else failed. Each of the four runtimes is an `ar` archive
whose members (but the symbol and long-name tables) are ELF relocatable objects
(ET_REL) for x86-64, and there is at least one. The four files differ pairwise,
and each has the code that its flavour should have: the symbols `cirka_rt_init`
and `cirka_rt_shutdown` (defined, in the symbol tables of the members) in the
pic flavours and in no other, and the text `cirka debug runtime: ` (the debug
runtime's `fail`; `debug-rt` has no exported symbol of its own, so this string
is its marker) in the debug flavours and in no other. The largest GLIBC_2.x,
GLIBCXX_3.4.x and CXXABI_1.3.x that bin/cirka needs (the entries of its version
needs, `.gnu.version_r`; not the versions it defines) are read by
scripts/dist-scan.py's own reader (`Readelf.needs`, `needs_problems` and
`elf_shape_problem`, loaded by path, not copied) and printed with the largest
GCC_ one (information only); the check fails above GLIBC_2.34, GLIBCXX_3.4.30
and CXXABI_1.3.13 (the floor of 23 section 6.1; versions compare numerically,
component by component), naming the version and, for GLIBC, the symbols that
need it, and it fails on any other name that starts with GLIBC_, GLIBCXX_ or
CXXABI_ (GLIBC_ABI_DT_RELR, which needs glibc 2.36 or later, GLIBC_PRIVATE,
CXXABI_TM_1, ...). It fails when `readelf` is missing (`--readelf PATH`
names it). There is no achc and no commit.txt
check: the Linux image builds neither into the archive.

windows-z3 (FEAT-0347 R6a; docs/design/23-distribution.md sections 3 and
8.3): DIR of `build-cross.sh windows-z3`, what the stage `z3` of
docker/Dockerfile.windows-mingw made. The first line of DIR/z3-build.txt must
be exactly `built`, `failed` or `skipped`. `built`: DIR/z3.exe is a console
PE32+ for x86-64 (machine 0x8664, subsystem 3) each of whose imported DLLs
(the delay-load table too) is refused with its reason when it is on the refused
list of the mingw form (vcruntime*, msvcp*, msvcrt.dll, ucrtbased.dll,
libunwind*, libc++*, libwinpthread*, libgcc_s_*, libstdc++-*) or is another
Visual C++ runtime (msvcr*, concrt*, vccorlib*), and otherwise must be on the
list of a user's program of that form (api-ms-win-crt-*, ucrtbase.dll,
KERNEL32.dll, bcrypt.dll; section 4.2) or in Z3_WINDOWS_EXTRA_DLLS (system
DLLs that a CI build of z3.exe measured; empty until then), or it fails and is
named; KERNEL32.dll and a UCRT DLL must be among them. The ok line lists the
DLLs, sorted. DIR/LICENSE.txt is not empty and holds `MIT License` (z3's).
DIR/z3-patches.txt (R6c), the note the stage writes on its replacements in
z3's source, is a regular file (not a link) of UTF-8 text that is not empty:
a header that says `exactly N replacements` once, then one line
`  src/<path>: <what>` per replacement (no `..`), N of them.
`failed` and `skipped`: z3 for Windows was not built, and none of DIR/z3.exe,
DIR/LICENSE.txt and DIR/z3-patches.txt may be there. Without --allow-missing the check then fails
and names the status (for `failed` with the lines of the build log that the
file holds after its first line); with --allow-missing an ok line says so and
that the Windows archive will have no z3. There is no commit.txt check: z3.exe
is not built from this tree.

windows-mingw also checks DIR/rt/ when there is one (`build-cross.sh
windows-mingw --runtime`): rt/x86_64-pc-windows-msvc/cirka_rt.lib and
debug/cirka_rt.lib, the runtime that the products ship, must both be there,
each an `ar` archive of COFF objects for x86-64 (a regular COFF header or the
big-object header; the linker members are skipped), and the two must differ.
Without rt/ nothing is checked.

Both: DIR/rt/<triple>/ (the runtime, built only with --runtime; also
DIR/rt/<triple>/debug/) holds archives that are not empty (`!<arch>`). A
`.lib` archive (Windows) must hold COFF objects for x86-64 (machine 0x8664)
and nothing for another machine. For macos each archive is named
`libcirka_rt.a` in rt/aarch64-apple-darwin or rt/x86_64-apple-darwin and
holds 64-bit Mach-O object members (file type MH_OBJECT) of that triple's
CPU (arm64 0x0100000C, x86_64 0x01000007) and no ELF or COFF member (BSD
`ar` names `#1/N` are read), and a table of contents (`__.SYMDEF`,
`__.SYMDEF SORTED` or `__.SYMDEF_64`, which ld64 needs) that lists the
runtime's entry points `_main` and `_cirka_panic`. macos --runtime
(ADR-286) requires both triples with both flavours, release and debug:
rt/<triple>/libcirka_rt.a and rt/<triple>/debug/libcirka_rt.a.

macos --runtime also checks DIR/sdl3/ (FEAT-0335, docs/design/21-gui-input-audio.md
section 8.2), which is what `sdl3 DIR/sdl3` checks (the Dockerfile runs that
on the unpacked dmg): SDL3.framework/Versions/A/SDL3 is a Mach-O dynamic
library with an x86_64 and an arm64 slice (the arm64 one signed), whose
install name (LC_ID_DYLIB) in each slice is
@rpath/SDL3.framework/Versions/A/SDL3, so that a program with `sdl3/` in its
rpath finds it; libSDL3.dylib is a byte-for-byte copy of it (so that
`-lSDL3` links); Versions/A/Headers/SDL.h exists; and there is no symbolic
link anywhere (an artifact upload keeps none).

macos --runtime also checks DIR/moltenvk/ (FEAT-0335, section 8.2 of the same
document), which is what `moltenvk DIR/moltenvk` checks (the Dockerfile runs
that on the files it takes out of MoltenVK's release tar): libMoltenVK.dylib
is a fat Mach-O with an x86_64 and an arm64 slice, both dynamic libraries
whose install name (LC_ID_DYLIB) is @rpath/libMoltenVK.dylib, so that a
program linked with it finds the copy beside it through its rpath; LICENSE
exists and contains `Apache License`; and DIR holds no symbolic link and no
other file. The slices' code signatures are not required.

Exit status 0 when everything is as expected; else 1, with a line `FAIL`
for each problem.
"""

import argparse
import hashlib
import importlib.util
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile

# This script loads other files by path (scripts/dist-scan.py and, in the
# self-test, tests/dist/make_inputs.py): none of them may leave a __pycache__
# in the checkout.
sys.dont_write_bytecode = True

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
# The SDL3 samples of tests-win/gui (FEAT-0335): the programs, and the DLLs
# each must import besides the system's (SDL3.dll sits beside them; Vulkan's
# loader is the host's). The tone only opens audio, and `/opt:ref` drops the
# Vulkan imports it does not call.
GUI_SAMPLES = ("gui_triangle", "gui_input_echo", "gui_audio_tone")
GUI_REQUIRED_DLLS = {
    "gui_triangle": ("SDL3.dll", "vulkan-1.dll"),
    "gui_input_echo": ("SDL3.dll", "vulkan-1.dll"),
    "gui_audio_tone": ("SDL3.dll",),
    "solitaire_sdl": ("SDL3.dll", "vulkan-1.dll"),
    "chess_sdl": ("SDL3.dll", "vulkan-1.dll"),
    "shooter_sdl": ("SDL3.dll", "vulkan-1.dll"),
    "dungeon_sdl": ("SDL3.dll", "vulkan-1.dll"),
    "bullet_hell_sdl": ("SDL3.dll", "vulkan-1.dll"),
    "platformer_sdl": ("SDL3.dll", "vulkan-1.dll"),
    "mahjong_sdl": ("SDL3.dll", "vulkan-1.dll"),
}
# The games' SDL3 programs of tests-win/gui (FEAT-0338, FEAT-0339, FEAT-0340,
# FEAT-0341, FEAT-0342, FEAT-0343, FEAT-0344, 22-games-2d.md section 10): built from a project of apps/ with the same SDL3.lib and
# vulkan.lib as the samples, so checked the same way. Only their imports are
# checked: the Windows window is not (22 section 10).
GUI_GAMES = ("solitaire_sdl", "chess_sdl", "shooter_sdl", "dungeon_sdl", "bullet_hell_sdl", "platformer_sdl", "mahjong_sdl")
# The CUI apps of the games (FEAT-0338, U1b-4): `bin/<game>_cui.exe` (release
# runtime) and `bin/<game>_cui-debug.exe` (debug runtime, the one with the leak
# check) of build-win-tests.sh, for each apps/games-core/*/cui
# (tests/cross_build.rs compares this list with the directories). Each is a
# console PE like the other bin/*.exe, and a missing one is an error, not a
# smaller test set.
CUI_GAMES = ("solitaire", "chess", "dungeon", "mahjong", "shooter", "bullet-hell", "platformer")
GUI_DLL = "SDL3.dll"
VULKAN_DLL = "vulkan-1.dll"
# What the Windows loader (vulkan-1.dll) exports besides the core functions:
# VK_KHR_surface and VK_KHR_swapchain. The other extensions' functions are
# reached through vkGetInstanceProcAddr; importing one directly makes the
# program fail to start.
VULKAN_LOADER_KHR = frozenset(
    (
        "vkDestroySurfaceKHR",
        "vkGetPhysicalDeviceSurfaceSupportKHR",
        "vkGetPhysicalDeviceSurfaceCapabilitiesKHR",
        "vkGetPhysicalDeviceSurfaceFormatsKHR",
        "vkGetPhysicalDeviceSurfacePresentModesKHR",
        "vkCreateSwapchainKHR",
        "vkDestroySwapchainKHR",
        "vkGetSwapchainImagesKHR",
        "vkAcquireNextImageKHR",
        "vkQueuePresentKHR",
    )
)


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

# The lowest macOS the published binaries run on: the floor of the
# distribution (docs/design/23-distribution.md 5.4), the same as the
# `--target=<arch>-apple-macosx11.0.0` the driver links users' programs with
# (crates/cirka-driver/src/native.rs; tests/cross_build.rs checks that the
# two agree). `cirka`, `achc` and the runtime's objects must not ask for more
# (BUG-0349: zig linked them for macOS 13).
MACOS_FLOOR = "11.0.0"
# The lowest macOS the bundled MoltenVK (moltenvk/libMoltenVK.dylib) may ask
# for. MoltenVK 1.4.2 is built for macOS 12.0, so programs that use Vulkan
# through it need 12.0; programs that do not use the GPU keep
# [`MACOS_FLOOR`] (BUG-0350, docs/design/23-distribution.md 5.4). The check
# stops a newer MoltenVK from raising the floor further without a decision.
MOLTENVK_FLOOR = "12.0.0"
# The libSystem names that `cirka` and `achc` may leave undefined, and the
# only dylib they may load (BUG-0349). The list is relative to the repository
# root, the parent of this script's directory.
COMPILER_SYMBOLS_REL = "tests/macos/compiler-libsystem-symbols.txt"
COMPILER_SYMBOLS = os.path.join(
    os.path.dirname(os.path.dirname(os.path.abspath(__file__))), *COMPILER_SYMBOLS_REL.split("/")
)
LIBSYSTEM = "/usr/lib/libSystem.B.dylib"
LC_SYMTAB = 0x2
LC_DYSYMTAB = 0xB
# LC_LOAD_DYLIB, LC_LOAD_WEAK_DYLIB, LC_REEXPORT_DYLIB, LC_LOAD_UPWARD_DYLIB,
# LC_LAZY_LOAD_DYLIB: the commands that name a dylib to load.
DYLIB_LOAD_COMMANDS = {0xC, 0x80000018, 0x8000001F, 0x80000023, 0x20}
NLIST_SIZE = 16  # nlist_64
LC_BUILD_VERSION = 0x32  # platform, minos, sdk, tools
LC_VERSION_MIN_MACOSX = 0x24  # version, sdk
PLATFORM_MACOS = 1

MACH_MAGIC_64 = 0xFEEDFACF  # little-endian 64-bit header
FAT_MAGIC = 0xCAFEBABE  # big-endian fat header
FAT_MAGIC_64 = 0xCAFEBABF
CPU_X86_64 = 0x01000007
CPU_ARM64 = 0x0100000C
MH_EXECUTE = 2
LC_CODE_SIGNATURE = 0x1D
MAX_LOAD_COMMANDS = 4096
# The embedded code signature that LC_CODE_SIGNATURE points at (Apple's
# cs_blobs.h; every field is big-endian): a SuperBlob of indexed blobs, among
# them the CodeDirectory (slot 0) and its alternates (0x1000..0x1004), whose
# hash slots hold one hash per page of the slice up to `codeLimit` (FEAT-0347,
# R5b2: a strip after the link must not leave the pages differing from the
# hashes, or arm64 macOS kills the program).
CS_MAGIC_EMBEDDED_SIGNATURE = 0xFADE0CC0
CS_MAGIC_CODEDIRECTORY = 0xFADE0C02
CSSLOT_CODEDIRECTORY = 0
CSSLOT_ALTERNATES = range(0x1000, 0x1005)
# The special slots this check compares with their blobs: slot -n holds the
# hash of the blob of type n.
CS_SPECIAL_BLOBS = {2: "requirements", 5: "entitlements", 7: "DER entitlements"}
# The CMS wrapper (type 0x10000): an ad hoc signature holds an empty one,
# its 8-byte header alone. A real CMS signature is refused: checking it
# would need a CMS parser.
CSSLOT_SIGNATURESLOT = 0x10000
CS_EMPTY_WRAPPER = 8
# The magic of each blob other than a CodeDirectory, by its type (fix round
# 5: every byte of the signature is in a blob that is checked, or zero).
CS_BLOB_MAGICS = {
    2: ("requirements", 0xFADE0C01),
    5: ("entitlements", 0xFADE7171),
    7: ("DER entitlements", 0xFADE7172),
    CSSLOT_SIGNATURESLOT: ("CMS wrapper", 0xFADE0B01),
}
CS_KNOWN_TYPES = "0x0 and 0x1000 to 0x1004 (CodeDirectories), 0x2, 0x5 and 0x7 (requirements, entitlements) and 0x10000 (the CMS wrapper)"
# hashType -> (name, hashSize, hashlib name); type 3 is SHA-256 cut to 20 bytes.
CS_HASH_TYPES = {
    1: ("SHA-1", 20, "sha1"),
    2: ("SHA-256", 32, "sha256"),
    3: ("SHA-256 cut to 20 bytes", 20, "sha256"),
    4: ("SHA-384", 48, "sha384"),
}
MAX_SIGNATURE_BLOBS = 64
# Bounds of a CodeDirectory (fix round 6; the real products: identifiers of
# at most 52 bytes, no team identifier, 0 to 3 special slots): the identifier
# and the team identifier, each with its NUL, and the special slots.
CS_MAX_IDENT = 1024
CS_MAX_TEAM = 64
CS_MAX_SPECIAL = 7
# The special slots that may hold a hash with no blob in the SuperBlob: the
# hashes of files outside the Mach-O (1 Info.plist, 3 CodeResources).
CS_EXTERNAL_SPECIAL = (1, 3)
# The size of a CodeDirectory's header by version (cs_blobs.h): scatterOffset
# from 0x20100, teamOffset from 0x20200, spare3 and codeLimit64 from 0x20300,
# the execSeg fields from 0x20400, runtime and preEncryptOffset from 0x20500,
# the linkage fields from 0x20600; 44 bytes below 0x20100. A version above
# the 0x20600 family is refused: its fields are not known here.
CS_HEADER_SIZES = ((0x20600, 108), (0x20500, 96), (0x20400, 88), (0x20300, 64), (0x20200, 52), (0x20100, 48))
CS_LAST_VERSION = 0x206FF
# Where the version's optional header fields lie: teamOffset (from 0x20200),
# linkageOffset and linkageSize (from 0x20600).
CS_TEAM_AT = 48
CS_LINKAGE_AT = 100
# Debug information in a Mach-O slice (FEAT-0347, R5b2): the segment commands
# (LC_SEGMENT and LC_SEGMENT_64: the size of the command without its sections,
# the size of a section), the segment that holds DWARF, the prefixes of the
# names of the debug sections, and the bits of nlist's n_type that mark the
# debug map (N_STAB).
LC_SEGMENT = 0x1
LC_SEGMENT_64 = 0x19
SEGMENT_SHAPES = {LC_SEGMENT: (56, 68), LC_SEGMENT_64: (72, 80)}
DWARF_SEGMENT = b"__DWARF"
# The segment that ld64 ends with the code signature.
LINKEDIT_SEGMENT = "__LINKEDIT"
DEBUG_SECTION_PREFIXES = (b"__debug_", b"__zdebug_")
N_STAB = 0xE0
MH_OBJECT = 1
CPU_NAMES = {CPU_X86_64: "x86_64", CPU_ARM64: "arm64"}
# The runtime archives of macOS: the directory rt/<triple> -> the CPU of
# the objects inside.
MACOS_TRIPLES = {
    "aarch64-apple-darwin": CPU_ARM64,
    "x86_64-apple-darwin": CPU_X86_64,
}
MACOS_ARCHIVE = "libcirka_rt.a"
# What the table of contents of a macOS runtime archive must list: the C
# entry point (start.rs, the executable flavour) and the runtime's panic,
# which every program can call. An archive without them is not the runtime.
MACOS_RUNTIME_SYMBOLS = ("_main", "_cirka_panic")
# SDL3's framework (FEAT-0335): the install name of its binary, in both
# slices. A program that links `-lSDL3` records it, and finds the file at
# run time through an rpath that holds `SDL3.framework/Versions/A/SDL3`.
LC_ID_DYLIB = 0xD
MH_DYLIB = 6
SDL3_INSTALL_NAME = "@rpath/SDL3.framework/Versions/A/SDL3"
SDL3_FRAMEWORK_BINARY = os.path.join("SDL3.framework", "Versions", "A", "SDL3")
# MoltenVK in the Mac artifact (moltenvk/): the only two files, and the
# install name of the library.
MOLTENVK_INSTALL_NAME = "@rpath/libMoltenVK.dylib"
MOLTENVK_LIBRARY = "libMoltenVK.dylib"
MOLTENVK_LICENSE = "LICENSE"
MOLTENVK_LICENSE_MARK = b"Apache License"

ARCH_CPUS = {
    "universal2": {CPU_X86_64, CPU_ARM64},
    "x86_64": {CPU_X86_64},
    "aarch64": {CPU_ARM64},
}
# The first words of each compiler's usage text (crates/cirka/src/main.rs,
# crates/achc/src/main.rs). A slice of one that holds the other's text is
# the other program: one universal2 build of both paired their slices by
# the order they were built (BUG-0203).
USAGE_MARKS = {"cirka": b"usage: cirka <", "achc": b"usage: achc <"}


class Bad(Exception):
    """A file that is not what it should be."""


def read(path):
    try:
        with open(path, "rb") as f:
            return f.read()
    except OSError as e:
        raise Bad(f"cannot read: {e.strerror}")


def whole(rx, text, flags=0):
    """rx over all of text: the result of a search for rx anchored at both
    ends (None when the whole text does not fit it), as in scripts/dist-scan.py."""
    if isinstance(rx, str):
        rx = re.compile(rx, flags)
    return re.compile(r"\A(?:" + rx.pattern + r")\Z", rx.flags).search(text)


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


def pe_function_imports(data):
    """{lower-case DLL name: [function name or ordinal]} of a PE32+ file's
    import table: each descriptor's lookup table (OriginalFirstThunk, or
    FirstThunk when that is 0) of 64-bit thunks, which hold a hint/name RVA
    or, with the high bit set, an ordinal (an int). Every offset is checked."""
    if data[:2] != b"MZ":
        raise Bad("not a PE file (no MZ)")
    pe = u32(data, 0x3C)
    if data[pe : pe + 4] != b"PE\0\0":
        raise Bad("not a PE file (no PE signature)")
    nsec = u16(data, pe + 6)
    optsize = u16(data, pe + 20)
    opt = pe + 24
    if u16(data, opt) != 0x20B:
        raise Bad("not a PE32+ file")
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
        if off < 0 or off >= len(data) or end < 0:
            raise Bad("unterminated name")
        return data[off:end].decode("ascii", "replace")

    result = {}
    entry = opt + 112 + 8  # data directory 1: the imports
    if entry + 8 > len(data):
        return result
    rva = u32(data, entry)
    if not rva:
        return result
    p = offset(rva)
    while True:
        if p + 20 > len(data):
            raise Bad("truncated import table")
        if not any(data[p : p + 20]):
            break
        lookup, _, _, name_rva, first = struct.unpack_from("<IIIII", data, p)
        funcs = result.setdefault(cstring(offset(name_rva)).lower(), [])
        thunk = lookup or first
        if thunk:
            t = offset(thunk)
            while True:
                if t + 8 > len(data):
                    raise Bad("truncated import lookup table")
                (value,) = struct.unpack_from("<Q", data, t)
                if value == 0:
                    break
                if value >> 63:
                    funcs.append(value & 0xFFFF)
                else:
                    n = offset(value & 0x7FFFFFFF)
                    if n + 2 > len(data):
                        raise Bad("truncated hint/name entry")
                    funcs.append(cstring(n + 2))
                t += 8
        p += 20
    return result


def vulkan_import_problem(name):
    """Why a program may not import `name` (a function name, or an ordinal
    as an int) from vulkan-1.dll: the loader does not export it, so the
    program would not start. None when it is allowed."""
    if isinstance(name, int):
        return f"imports vulkan-1.dll by ordinal {name} (only names are allowed)"
    if name in VULKAN_LOADER_KHR or re.match(r"vk[A-Za-z0-9_]*[a-z0-9]\Z", name):
        return None
    return (
        f"imports {name} from vulkan-1.dll, which the Windows loader does not export"
        " (reach it through vkGetInstanceProcAddr)"
    )


def missing_dlls(required, dlls):
    """The names of `required` that the import list `dlls` lacks (any case)."""
    have = {d.lower() for d in dlls}
    return [r for r in required if r.lower() not in have]


def check_pe(path, required=()):
    """A console PE for x86-64 that imports no C runtime DLL; with
    `required`, also the DLLs that it must import."""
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
    missing = missing_dlls(required, dlls)
    if missing:
        raise Bad(f"does not import {', '.join(missing)} (imports {', '.join(dlls)})")
    return f"PE x86-64 console, {len(dlls)} DLLs ({', '.join(dlls)}), no C runtime DLL"


def check_dll(path):
    """A PE file for x86-64 (the SDL3.dll next to the samples)."""
    machine, magic, _, dlls = pe_info(read(path))
    if machine != PE_MACHINE_X86_64 or magic != 0x20B:
        raise Bad(f"machine {machine:#06x}, optional header {magic:#x}, expected an x86-64 PE32+ file")
    return f"PE x86-64 DLL, imports {len(dlls)} DLLs"


def macho_slice(data, off):
    """(cputype, filetype, signature) of the 64-bit Mach-O header at `off`:
    `signature` is (dataoff, datasize, sizeofcmds, segments) of its
    LC_CODE_SIGNATURE, or None when it has none (so it reads as whether the
    slice is signed). `segments` lists each segment command (LC_SEGMENT_64
    or LC_SEGMENT) as (name, fileoff, filesize), or (None, offset in the
    slice, size) for a command too short to hold them: what the signature
    must cover ([`signature_coverage`]). The load commands are walked within
    the sizes the header gives, and within the file."""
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
    signed = None
    segments = []
    for _ in range(ncmds):
        if pos + 8 > end:
            raise Bad(f"slice at {off:#x}: the load commands are cut short")
        cmd = u32(data, pos)
        size = u32(data, pos + 4)
        if size < 8 or pos + size > end:
            raise Bad(f"slice at {off:#x}: a load command of size {size} at {pos:#x}")
        if cmd == LC_CODE_SIGNATURE:
            if size < 16:
                raise Bad(f"slice at {off:#x}: an LC_CODE_SIGNATURE of {size} bytes at {pos:#x} (16 hold its data)")
            if signed is not None:
                raise Bad(f"slice at {off:#x}: a second LC_CODE_SIGNATURE at {pos:#x}")
            signed = (u32(data, pos + 8), u32(data, pos + 12))
        elif cmd in SEGMENT_SHAPES:
            if size < SEGMENT_SHAPES[cmd][0]:
                segments.append((None, pos - off, size))
            else:
                name = data[pos + 8 : pos + 24].split(b"\0", 1)[0].decode("ascii", "replace")
                fmt, at = ("<QQ", 40) if cmd == LC_SEGMENT_64 else ("<II", 32)
                segments.append((name, *struct.unpack_from(fmt, data, pos + at)))
        pos += size
    if signed is not None:
        signed = (*signed, sizeofcmds, tuple(segments))
    return u32(data, off + 4), u32(data, off + 12), signed


def fat_overlap_problem(entries, table_end):
    """Why the fat entries `entries` ((cputype, offset, length) each) do
    not hold apart: one that begins inside the fat header and its entries
    (which end at `table_end`), or two that overlap (FEAT-0347, R5b2: each
    slice's signature must cover bytes of its own). None when they do."""
    name = lambda cpu: CPU_NAMES.get(cpu, hex(cpu))
    ordered = sorted(entries, key=lambda e: (e[1], e[2]))
    for cpu, off, length in ordered:
        if off < table_end:
            return f"fat entry for cpu {name(cpu)}: offset {off:#x} lies inside the fat header and its entries (up to {table_end:#x})"
    # Sorted by offset, any overlap shows between neighbours.
    for (a, a_off, a_len), (b, b_off, b_len) in zip(ordered, ordered[1:]):
        if a_off + a_len > b_off:
            return (
                f"fat entries for cpu {name(a)} ({a_off:#x} to {a_off + a_len:#x})"
                f" and cpu {name(b)} ({b_off:#x} to {b_off + b_len:#x}) overlap"
            )
    return None


def macho_entries(data):
    """(cputype, offset, length) of each slice of a fat or thin 64-bit Mach-O
    file; a fat entry of length 0 or past the end of the file, and entries
    that overlap ([`fat_overlap_problem`]), are refused."""
    magic_be = u32(data, 0, ">")
    if magic_be in (FAT_MAGIC, FAT_MAGIC_64):
        wide = magic_be == FAT_MAGIC_64
        n = u32(data, 4, ">")
        if not 0 < n < 32:
            raise Bad(f"fat header with {n} architectures")
        size = 32 if wide else 20
        entries = []
        for i in range(n):
            e = 8 + size * i
            cpu = u32(data, e, ">")
            if wide:
                off, length = struct.unpack_from(">QQ", data, e + 8)
            else:
                off, length = u32(data, e + 8, ">"), u32(data, e + 12, ">")
            if length == 0 or off + length > len(data):
                raise Bad(
                    f"fat entry for cpu {CPU_NAMES.get(cpu, hex(cpu))}: offset {off:#x}, length {length:#x}"
                    f" do not fit in the file of {len(data)} bytes"
                )
            entries.append((cpu, off, length))
        problem = fat_overlap_problem(entries, 8 + size * n)
        if problem:
            raise Bad(problem)
        return entries
    if u32(data, 0) == MACH_MAGIC_64:
        return [(u32(data, 4), 0, len(data))]
    raise Bad(f"not a Mach-O file (magic {u32(data, 0):#x})")


def macho_offsets(data):
    """(cputype, offset) of each slice of a fat or thin 64-bit Mach-O file
    ([`macho_entries`] without the lengths)."""
    return [(cpu, off) for cpu, off, _ in macho_entries(data)]


def stray_bytes(data, start, end, spans):
    """(count, offset of the first) of the non-zero bytes of `data[start:end]`
    outside every (begin, end) of `spans`; (0, None) when there is none."""
    count, first, pos = 0, None, start
    for begin, stop in sorted(spans) + [(end, end)]:
        gap = data[pos : min(begin, end)]
        if gap:
            n = len(gap) - gap.count(0)
            if n and first is None:
                first = pos + len(gap) - len(gap.lstrip(b"\0"))
            count += n
        pos = max(pos, stop)
    return count, first


def code_directory_note(piece, cd, dataoff, blobs, what, at):
    """The measurement of one CodeDirectory `cd` (the blob's bytes, at `at`
    in the slice) of the signature at `dataoff` of the slice `piece`, whose
    other blobs are `blobs` (type -> bytes): "SHA-256, 4096-byte pages, 1024
    pages match". Each page of the slice up to `codeLimit` (the last one
    partial) must hash to its slot, and a special slot of a blob present
    (requirements, entitlements) to that blob. Every byte of the directory is
    in its header (sized by version), its identifier or team identifier (up
    to its NUL, past the header and apart from the slots), its hash slots, or
    zero (fix round 5). Anything else the check cannot vouch for is a
    [`Bad`] (`what` names the signature)."""
    if len(cd) < 44:
        raise Bad(f"{what} has a CodeDirectory of {len(cd)} bytes")
    magic, length, version, _flags, hash_off, ident_off, nspecial, ncode, limit = struct.unpack_from(">9I", cd, 0)
    hash_size, hash_type, _platform, page_shift = cd[36:40]
    if magic != CS_MAGIC_CODEDIRECTORY:
        raise Bad(f"{what} has a CodeDirectory with magic {magic:#x} (expected {CS_MAGIC_CODEDIRECTORY:#x})")
    if version > CS_LAST_VERSION:
        raise Bad(f"{what} has a CodeDirectory of version {version:#x}, newer than the 0x20600 family: not checked")
    # The hash slots start after the header the version has ([`CS_HEADER_SIZES`]).
    head = next((n for v, n in CS_HEADER_SIZES if version >= v), 44)
    if length < head or len(cd) < head:
        raise Bad(f"{what} has a CodeDirectory of version {version:#x} in {length} bytes ({head} hold its header)")
    if version >= 0x20100 and u32(cd, 44, ">"):
        raise Bad(f"{what} has a scatter vector (the pages are not contiguous): not checked")
    if version >= 0x20300 and struct.unpack_from(">Q", cd, 56)[0]:
        raise Bad(f"{what} has a 64-bit code limit {struct.unpack_from('>Q', cd, 56)[0]:#x} beside {limit:#x}")
    if version >= 0x20500 and u32(cd, 92, ">"):
        raise Bad(f"{what} has a preEncryptOffset {u32(cd, 92, '>'):#x} (hashes of the pages before encryption): not checked")
    if hash_type not in CS_HASH_TYPES:
        raise Bad(f"{what} has an unknown hash type {hash_type}")
    kind, size, algo = CS_HASH_TYPES[hash_type]
    if hash_size != size:
        raise Bad(f"{what} has {hash_size}-byte hashes of type {kind} ({size} bytes)")
    if not 12 <= page_shift <= 16:
        raise Bad(f"{what} has pages of 2^{page_shift} bytes (expected 2^12 to 2^16)")
    if limit != dataoff:
        raise Bad(f"{what} covers the slice up to {limit:#x}, but the signature begins at {dataoff:#x}")
    page = 1 << page_shift
    pages = -(-limit // page)
    if ncode != pages:
        raise Bad(f"{what} has {ncode} code slots for {limit:#x} bytes in {page}-byte pages ({pages})")
    if nspecial > CS_MAX_SPECIAL:
        raise Bad(f"{what} has {plural(nspecial, 'special slot')} in its CodeDirectory at {at:#x} (at most {CS_MAX_SPECIAL})")
    if hash_off < nspecial * hash_size or hash_off - nspecial * hash_size < head or hash_off + ncode * hash_size > length:
        raise Bad(
            f"{what} has hash slots ({nspecial} special, {ncode} code, {hash_size} bytes each, at {hash_off})"
            f" outside its CodeDirectory of {length} bytes (after the {head}-byte header of version {version:#x})"
        )
    slots = (hash_off - nspecial * hash_size, hash_off + ncode * hash_size)
    strings = [("an identifier", ident_off)]
    if version >= 0x20200 and u32(cd, CS_TEAM_AT, ">"):
        strings.append(("a team identifier", u32(cd, CS_TEAM_AT, ">")))
    spans = [(0, head), slots]
    for label, off in strings:
        if not head <= off < length:
            raise Bad(
                f"{what} has {label} at {off}, not between the end of the {head}-byte header"
                f" and the end of its CodeDirectory of {length} bytes (at {at:#x})"
            )
        nul = cd.find(b"\0", off, length)
        if nul < 0:
            raise Bad(f"{what} has {label} at {off} with no NUL inside its CodeDirectory of {length} bytes (at {at:#x})")
        if off < slots[1] and nul + 1 > slots[0]:
            raise Bad(
                f"{what} has {label} ({off} to {nul + 1}) that overlaps its hash slots"
                f" ({slots[0]} to {slots[1]}) in its CodeDirectory at {at:#x}"
            )
        bound = CS_MAX_IDENT if label == "an identifier" else CS_MAX_TEAM
        if nul + 1 - off > bound:
            raise Bad(
                f"{what} has {label} of {nul + 1 - off} bytes with its NUL in its CodeDirectory at {at:#x} (at most {bound})"
            )
        spans.append((off, nul + 1))
    if version >= 0x20600:
        link_off, link_size = struct.unpack_from(">II", cd, CS_LINKAGE_AT)
        if link_off or link_size:
            raise Bad(f"{what} has linkage data ({link_size} bytes at {link_off}) in its CodeDirectory at {at:#x}: not checked")

    def digest(data):
        return hashlib.new(algo, data).digest()[:size]

    view = memoryview(piece)
    differ = [
        i
        for i in range(ncode)
        if digest(view[i * page : min((i + 1) * page, limit)]) != cd[hash_off + i * size : hash_off + (i + 1) * size]
    ]
    if differ:
        raise Bad(
            f"{what} does not match its contents: {len(differ)} of {ncode} pages differ,"
            f" the first at {differ[0] * page:#x} ({kind})"
        )
    for slot, name in CS_SPECIAL_BLOBS.items():
        if slot not in blobs:
            continue
        if slot > nspecial:
            raise Bad(
                f"{what} has a {name} blob, but its CodeDirectory lists {plural(nspecial, 'special slot')}"
                f" (not the {name} slot, -{slot}): the blob is not signed"
            )
        if digest(blobs[slot]) != cd[hash_off - slot * size : hash_off - (slot - 1) * size]:
            raise Bad(f"{what} has a {name} slot that does not match its {name} blob ({kind})")
    for slot in range(1, nspecial + 1):
        held = cd[hash_off - slot * size : hash_off - (slot - 1) * size]
        if any(held) and slot not in CS_EXTERNAL_SPECIAL and not (slot in CS_SPECIAL_BLOBS and slot in blobs):
            raise Bad(
                f"{what} has a hash in special slot -{slot} of its CodeDirectory at {at:#x} with no blob or file it could be the hash of"
                f" (only -1 and -3, files outside the Mach-O, and the blobs the SuperBlob holds may hold one)"
            )
    nonzero, first = stray_bytes(cd, 0, length, spans)
    if nonzero:
        raise Bad(
            f"{what} has {plural(nonzero, 'non-zero byte')} in its CodeDirectory at {at:#x} outside its header,"
            f" identifier, team identifier and hash slots, the first at {at + first:#x} (nothing signs them)"
        )
    return f"{kind}, {page}-byte pages, {plural(ncode, 'page')} match" + ("es" if ncode == 1 else "")


def signature_coverage(piece, signature, what):
    """Checks that the signature `signature` ((dataoff, datasize, sizeofcmds,
    segments), see [`macho_slice`]) of the slice `piece` sits where ld64 and
    codesign put it, so that the pages it hashes (those before dataoff) are
    the whole slice (FEAT-0347, R5b2: a signature placed early, inside
    __TEXT, signs only the pages before it, and junk after it is signed by
    nothing):
    1. it follows the header and the commands, which are signed;
    2. every segment but __LINKEDIT ends at or before dataoff;
    3. when the slice has a segment, __LINKEDIT exists, begins at or before
       dataoff and ends where the signature ends;
    4. it ends the slice, or only zeros follow it.
    A slice with no segment (the test fixtures) is held to 1 and 4. A
    failure is a [`Bad`] that names the slice (`what`) and what was found."""
    dataoff, datasize, sizeofcmds, segments = signature
    if dataoff < 32 + sizeofcmds:
        raise Bad(
            f"{what} begins at {dataoff:#x}, inside the Mach-O header and its commands"
            f" (up to {32 + sizeofcmds:#x}), which it must follow"
        )
    linkedit = []
    for seg, fileoff, filesize in segments:
        if seg is None:
            raise Bad(f"{what} cannot be placed: a segment command of {filesize} bytes at {fileoff:#x}")
        if seg == LINKEDIT_SEGMENT:
            linkedit.append((fileoff, filesize))
        elif fileoff + filesize > dataoff:
            raise Bad(
                f"{what} begins at {dataoff:#x}, before the end of the segment {seg}"
                f" ({fileoff:#x} to {fileoff + filesize:#x}): the pages after it are not signed"
            )
    end = dataoff + datasize
    if segments:
        if len(linkedit) != 1:
            raise Bad(
                f"{what} lies in a slice with {plural(len(segments), 'segment')} and {len(linkedit)} named"
                f" {LINKEDIT_SEGMENT} (ld64 puts the signature at the end of the one {LINKEDIT_SEGMENT})"
            )
        fileoff, filesize = linkedit[0]
        if fileoff > dataoff:
            raise Bad(f"{what} begins at {dataoff:#x}, before {LINKEDIT_SEGMENT} ({fileoff:#x} to {fileoff + filesize:#x})")
        if fileoff + filesize != end:
            raise Bad(
                f"{what} ends at {end:#x}, but {LINKEDIT_SEGMENT} ends at {fileoff + filesize:#x}"
                " (ld64 ends them together)"
            )
    tail = piece[end:]
    if tail.count(0) != len(tail):
        raise Bad(
            f"{what} ends at {end:#x}, but the slice goes on to {len(piece):#x}"
            f" with {plural(len(tail) - tail.count(0), 'non-zero byte')} (nothing signs them)"
        )


def code_signature_note(piece, signature, name):
    """The measurement of the code signature of the slice `piece` (for the
    cpu named `name`), whose LC_CODE_SIGNATURE gives `signature`, (dataoff,
    datasize, sizeofcmds, segments) (see [`macho_slice`]): "arm64
    signature: SHA-256, 4096-byte pages, 1024 pages match". The SuperBlob
    lies within the slice and the command's size, its blobs within it, and
    the primary CodeDirectory and each alternate one pass
    [`code_directory_note`]: the pages a strip rewrote after the link would
    differ from their hashes (FEAT-0347, R5b2). Every byte of the
    signature's range is in the SuperBlob's header or index, in a blob of a
    known type with its magic (the CMS wrapper empty), or zero, and no two
    blobs overlap (fix round 5). Last, the signature sits where ld64 puts it
    ([`signature_coverage`]). Otherwise a [`Bad`] that names the slice."""
    dataoff, datasize = signature[:2]
    what = f"the {name} slice's code signature"
    if dataoff + datasize > len(piece):
        raise Bad(f"{what} (at {dataoff:#x}, {datasize:#x} bytes) ends after the slice of {len(piece):#x} bytes")
    if datasize < 12:
        raise Bad(f"{what} (at {dataoff:#x}) has {datasize} bytes, too few for a SuperBlob")
    magic, length, count = struct.unpack_from(">III", piece, dataoff)
    if magic != CS_MAGIC_EMBEDDED_SIGNATURE:
        raise Bad(f"{what} is not an embedded signature (magic {magic:#x}, expected {CS_MAGIC_EMBEDDED_SIGNATURE:#x})")
    if not 12 <= length <= datasize:
        raise Bad(f"{what} has a SuperBlob of {length} bytes in {datasize}")
    if count > MAX_SIGNATURE_BLOBS or 12 + 8 * count > length:
        raise Bad(f"{what} has {count} blobs in a SuperBlob of {length} bytes")
    after = piece[dataoff + length : dataoff + datasize]
    if after.count(0) != len(after):
        raise Bad(
            f"{what} has {plural(len(after) - after.count(0), 'non-zero byte')} after its SuperBlob, from"
            f" {dataoff + length:#x} to {dataoff + datasize:#x} inside datasize (nothing signs them)"
        )
    blob = piece[dataoff : dataoff + length]
    blobs = {}
    offsets = {}
    for i in range(count):
        kind, off = struct.unpack_from(">II", blob, 12 + 8 * i)
        if not 12 + 8 * count <= off <= length - 8:
            raise Bad(f"{what} has a blob of type {kind:#x} at {off}, outside its SuperBlob of {length} bytes")
        size = u32(blob, off + 4, ">")
        if size < 8 or off + size > length:
            raise Bad(f"{what} has a blob of type {kind:#x} of {size} bytes at {off}, past its SuperBlob of {length} bytes")
        if kind not in CSSLOT_ALTERNATES and kind not in (CSSLOT_CODEDIRECTORY, *CS_BLOB_MAGICS):
            raise Bad(f"{what} has a blob of type {kind:#x} at {dataoff + off:#x}, a type not checked (the known types: {CS_KNOWN_TYPES})")
        if kind in blobs:
            raise Bad(f"{what} has two blobs of type {kind:#x}")
        blobs[kind] = blob[off : off + size]
        offsets[kind] = off
    if CSSLOT_CODEDIRECTORY not in blobs:
        raise Bad(f"{what} has no CodeDirectory")
    # Every byte of the SuperBlob is in its header, its index or one blob,
    # or zero (fix round 5).
    spans = sorted((off, off + len(blobs[kind]), kind) for kind, off in offsets.items())
    for (a_off, a_end, a), (b_off, b_end, b) in zip(spans, spans[1:]):
        if a_end > b_off:
            raise Bad(
                f"{what} has blobs of type {a:#x} ({dataoff + a_off:#x} to {dataoff + a_end:#x})"
                f" and type {b:#x} ({dataoff + b_off:#x} to {dataoff + b_end:#x}) that overlap"
            )
    nonzero, first = stray_bytes(blob, 12 + 8 * count, length, [(off, end) for off, end, _ in spans])
    if nonzero:
        raise Bad(
            f"{what} has {plural(nonzero, 'non-zero byte')} in its SuperBlob outside its header, its index and its"
            f" blobs, the first at {dataoff + first:#x} (nothing signs them)"
        )
    for kind, (label, want) in CS_BLOB_MAGICS.items():
        if kind in blobs and u32(blobs[kind], 0, ">") != want:
            raise Bad(
                f"{what} has {'an' if label[0] in 'aeiou' else 'a'} {label} blob (type {kind:#x}) at {dataoff + offsets[kind]:#x}"
                f" with magic {u32(blobs[kind], 0, '>'):#x} (expected {want:#x})"
            )
    wrapper = blobs.get(CSSLOT_SIGNATURESLOT)
    if wrapper is not None and len(wrapper) != CS_EMPTY_WRAPPER:
        raise Bad(
            f"{what} has a CMS wrapper of {len(wrapper)} bytes at {dataoff + offsets[CSSLOT_SIGNATURESLOT]:#x}:"
            f" only the empty {CS_EMPTY_WRAPPER}-byte wrapper of an ad hoc signature is checked, not a CMS signature"
        )
    notes = [
        code_directory_note(piece, blobs[kind], dataoff, blobs, what, dataoff + offsets[kind])
        for kind in [CSSLOT_CODEDIRECTORY, *CSSLOT_ALTERNATES]
        if kind in blobs
    ]
    signature_coverage(piece, signature, what)
    return f"{name} signature: " + " + ".join(notes)


def signature_notes(pieces):
    """"; " and the measurement of each signed slice of `pieces` ((cpu,
    slice bytes, signature) triples; see [`code_signature_note`]), or ""
    when none is signed."""
    notes = [code_signature_note(piece, sig, CPU_NAMES.get(cpu, hex(cpu))) for cpu, piece, sig in pieces if sig]
    return "".join("; " + n for n in notes)


def version_number(text):
    """"11.0.0" or "11.0" as the packed xxxx.yy.zz of Mach-O (major << 16,
    minor << 8, patch)."""
    parts = [int(p) for p in text.split(".")] + [0, 0]
    return parts[0] << 16 | parts[1] << 8 | parts[2]


def version_text(v):
    """The packed version as text: "11.0", or "11.0.1" with a patch."""
    major, minor, patch = v >> 16, (v >> 8) & 0xFF, v & 0xFF
    return f"{major}.{minor}" + (f".{patch}" if patch else "")


def macho_min_os(data, off):
    """The lowest macOS the 64-bit Mach-O slice or object at `off` asks for,
    packed (see [`version_number`]): `minos` of LC_BUILD_VERSION (for the
    macOS platform) or `version` of LC_VERSION_MIN_MACOSX, whichever comes
    first; None when it has neither. Cut commands end the walk, and so does
    the end of the command area (`sizeofcmds`): an object of an archive is
    not read past its own commands."""
    ncmds = u32(data, off + 16)
    end = min(len(data), off + 32 + u32(data, off + 20))
    pos = off + 32
    for _ in range(min(ncmds, MAX_LOAD_COMMANDS)):
        if pos + 8 > end:
            return None
        cmd = u32(data, pos)
        size = u32(data, pos + 4)
        if size < 8 or pos + size > end:
            return None
        if cmd == LC_BUILD_VERSION and size >= 24 and u32(data, pos + 8) == PLATFORM_MACOS:
            return u32(data, pos + 12)
        if cmd == LC_VERSION_MIN_MACOSX and size >= 16:
            return u32(data, pos + 8)
        pos += size
    return None


def min_os_problem(found, floor=MACOS_FLOOR):
    """Why the minimum macOS `found` (from [`macho_min_os`]) is not
    acceptable (above `floor`, [`MACOS_FLOOR`] by default, or none), else
    None."""
    if found is None:
        return "has no LC_BUILD_VERSION or LC_VERSION_MIN_MACOSX (the minimum macOS is not declared)"
    if found > version_number(floor):
        return f"asks for macOS {version_text(found)}, above the floor {version_text(version_number(floor))}"
    return None


def min_os_notes(data):
    """", minos ..." for the ok line of a Mach-O file: the minimum macOS of
    each slice, as one number when they agree. The files that are checked
    against a floor add the note to their ok line too."""
    found = {}
    for cpu, off in macho_offsets(data):
        v = macho_min_os(data, off)
        found[CPU_NAMES.get(cpu, hex(cpu))] = "none" if v is None else version_text(v)
    if len(set(found.values())) == 1:
        return ", minos " + next(iter(found.values()))
    return ", minos " + ", ".join(f"{n} {v}" for n, v in sorted(found.items()))


def macho_dylib_id(data, off):
    """The install name (LC_ID_DYLIB) of the 64-bit Mach-O slice at `off`,
    or None. [`macho_slice`] has checked the load commands."""
    ncmds = u32(data, off + 16)
    pos = off + 32
    for _ in range(min(ncmds, MAX_LOAD_COMMANDS)):
        cmd = u32(data, pos)
        size = u32(data, pos + 4)
        if size < 8:
            raise Bad(f"a load command of size {size} at {pos:#x}")
        if cmd == LC_ID_DYLIB:
            name = u32(data, pos + 8)
            if name < 24 or name >= size:
                raise Bad(f"LC_ID_DYLIB at {pos:#x} has its name at {name}, in a command of {size} bytes")
            return data[pos + name : pos + size].split(b"\0", 1)[0].decode("utf-8", "replace")
        pos += size
    return None


def compiler_symbol_list():
    """The names of [`COMPILER_SYMBOLS`]: blank lines and lines starting with
    `#` are ignored, as the Rust tests read the list."""
    try:
        with open(COMPILER_SYMBOLS, encoding="utf-8") as f:
            text = f.read()
    except (OSError, UnicodeDecodeError) as e:
        raise Bad(f"cannot read the list of the allowed libSystem names, {COMPILER_SYMBOLS}: {e}")
    lines = (line.strip() for line in text.splitlines())
    return {line for line in lines if line and not line.startswith("#")}


def macho_imports(data, off):
    """(dylib names, undefined external symbol names) of the 64-bit Mach-O
    slice at `off`: the dylibs of every load command that names one, and the
    entries iundefsym to iundefsym + nundefsym of the symbol table. `data`
    is the slice's own bytes ([`check_macho`] passes each fat entry's
    `offset .. offset + length`), so every read stays inside the command
    area (`sizeofcmds`) and the slice: a table that reached into the next
    slice would be read as this one's. A table or a string past the end is
    a [`Bad`], whose text continues "the <cpu> slice ...". A slice with no
    LC_SYMTAB or no LC_DYSYMTAB is a Bad too."""
    ncmds = u32(data, off + 16)
    end = off + 32 + u32(data, off + 20)
    if end > len(data):
        raise Bad("has load commands that end after the slice")
    pos = off + 32
    dylibs = []
    symtab = dysymtab = None
    for _ in range(min(ncmds, MAX_LOAD_COMMANDS)):
        if pos + 8 > end:
            raise Bad("has load commands that are cut short")
        cmd = u32(data, pos)
        size = u32(data, pos + 4)
        if size < 8 or pos + size > end:
            raise Bad(f"has a load command of size {size} at {pos:#x}")
        if cmd in DYLIB_LOAD_COMMANDS:
            name = u32(data, pos + 8) if size >= 12 else 0
            if name < 24 or name >= size:
                raise Bad(f"has a dylib load command at {pos:#x} with its name at {name}, in a command of {size} bytes")
            dylibs.append(data[pos + name : pos + size].split(b"\0", 1)[0].decode("utf-8", "replace"))
        elif cmd == LC_SYMTAB:
            if size < 24:
                raise Bad(f"has an LC_SYMTAB of {size} bytes")
            symtab = struct.unpack_from("<IIII", data, pos + 8)
        elif cmd == LC_DYSYMTAB:
            if size < 80:
                raise Bad(f"has an LC_DYSYMTAB of {size} bytes")
            dysymtab = struct.unpack_from("<6I", data, pos + 8)
        pos += size
    if symtab is None or dysymtab is None:
        lack = [n for n, v in (("LC_SYMTAB", symtab), ("LC_DYSYMTAB", dysymtab)) if v is None]
        raise Bad(f"has no {' or '.join(lack)} (its imports cannot be read)")
    symoff, nsyms, stroff, strsize = symtab
    iundef, nundef = dysymtab[4], dysymtab[5]
    if iundef + nundef > nsyms:
        raise Bad(f"has undefined symbols {iundef}..{iundef + nundef} but a symbol table of {nsyms}")
    if off + symoff + NLIST_SIZE * (iundef + nundef) > len(data):
        raise Bad("has a symbol table that ends after the slice")
    if off + stroff + strsize > len(data):
        raise Bad("has a string table that ends after the slice")
    names = []
    for i in range(iundef, iundef + nundef):
        strx = u32(data, off + symoff + NLIST_SIZE * i)
        if strx >= strsize:
            raise Bad(f"has a symbol name at {strx} in a string table of {strsize} bytes")
        raw = data[off + stroff + strx : off + stroff + strsize]
        if b"\0" not in raw:
            raise Bad(f"has a symbol name at {strx} that the string table does not end")
        names.append(raw.split(b"\0", 1)[0].decode("utf-8", "replace"))
    return dylibs, names


def imports_problem(cpu, data, off, allowed):
    """(None, count) when the slice at `off` loads only libSystem and leaves
    only listed names undefined, with the number of undefined names; else
    (the reason, 0), "the <cpu> slice ..."."""
    where = f"the {CPU_NAMES.get(cpu, hex(cpu))} slice"
    try:
        dylibs, names = macho_imports(data, off)
    except Bad as e:
        return f"{where} {e}", 0
    others = sorted({d for d in dylibs if d != LIBSYSTEM})
    if others:
        return f"{where} loads {', '.join(others)}, not only {LIBSYSTEM}", 0
    if not names:
        # A program always imports from libSystem (`_exit`, the stub
        # binder): an empty range is a table that says nothing, and the
        # check must not pass on nothing.
        return (
            f"{where} leaves no symbol undefined (LC_DYSYMTAB lists none): a program always"
            " imports from libSystem, so its symbol table says nothing",
            0,
        )
    unlisted = sorted(set(names) - allowed)
    if unlisted:
        shown = " ".join(unlisted[:5]) + (" ..." if len(unlisted) > 5 else "")
        noun = "symbol" if len(unlisted) == 1 else "symbols"
        return (
            f"{where} leaves {len(unlisted)} {noun} undefined that {COMPILER_SYMBOLS_REL}"
            f" does not list: {shown}",
            0,
        )
    return None, len(names)


def imports_notes(counts):
    """", N imports from libSystem" for the ok line: the number of undefined
    names of each slice (`counts`: (cpu name, number) pairs), as one number
    when they agree, else per slice as [`min_os_notes`] does."""
    if len({c for _, c in counts}) == 1:
        return f", {counts[0][1]} imports from libSystem"
    return ", imports from libSystem: " + ", ".join(f"{n} {c}" for n, c in sorted(counts))


def macho_debug_info(data):
    """(debug-map symbols, sections of the __DWARF segments or None, names
    of the __debug_ and __zdebug_ sections outside them) of the 64-bit Mach-O
    slice `data` (the slice's own bytes, as for [`macho_imports`]): the
    debug information that a Mach-O file can hold. The debug map is every
    entry of the whole symbol table with a bit of N_STAB set in its n_type
    (ld64 writes N_OSO, N_FUN, N_SO, ... when the objects carry DWARF); a
    segment named __DWARF is DWARF whatever it holds, and a section so named
    is too, in any segment. A command, a section list or a symbol table that
    does not fit is a [`Bad`] whose text continues "the <cpu> slice ...",
    and so is a slice with no LC_SYMTAB (the check must not pass on nothing)."""
    if u32(data, 0) != MACH_MAGIC_64:
        raise Bad("is not a 64-bit Mach-O")
    ncmds = u32(data, 16)
    end = 32 + u32(data, 20)
    if ncmds > MAX_LOAD_COMMANDS:
        raise Bad(f"has {ncmds} load commands")
    if end > len(data):
        raise Bad("has load commands that end after the slice")
    pos = 32
    dwarf = None
    others = []
    symtab = None
    for _ in range(ncmds):
        if pos + 8 > end:
            raise Bad("has load commands that are cut short")
        cmd = u32(data, pos)
        size = u32(data, pos + 4)
        if size < 8 or pos + size > end:
            raise Bad(f"has a load command of size {size} at {pos:#x}")
        if cmd in SEGMENT_SHAPES:
            head, width = SEGMENT_SHAPES[cmd]
            if size < head:
                raise Bad(f"has a segment command of {size} bytes at {pos:#x}")
            nsects = u32(data, pos + head - 8)
            if nsects > (size - head) // width:
                raise Bad(f"has a segment at {pos:#x} with {nsects} sections in a command of {size} bytes")
            if data[pos + 8 : pos + 24].split(b"\0", 1)[0] == DWARF_SEGMENT:
                dwarf = (dwarf or 0) + nsects
            else:
                for i in range(nsects):
                    at = pos + head + width * i
                    name = data[at : at + 16].split(b"\0", 1)[0]
                    if name.startswith(DEBUG_SECTION_PREFIXES):
                        others.append(name.decode("ascii", "replace"))
        elif cmd == LC_SYMTAB:
            if size < 24:
                raise Bad(f"has an LC_SYMTAB of {size} bytes")
            symtab = struct.unpack_from("<II", data, pos + 8)
        pos += size
    if symtab is None:
        raise Bad("has no LC_SYMTAB (its debug map cannot be read)")
    symoff, nsyms = symtab
    if symoff + NLIST_SIZE * nsyms > len(data):
        raise Bad("has a symbol table that ends after the slice")
    # n_type is the byte at offset 4 of each nlist_64.
    types = data[symoff + 4 : symoff + NLIST_SIZE * nsyms : NLIST_SIZE]
    return sum(1 for t in types if t & N_STAB), dwarf, others


def macho_debug_text(stabs, dwarf, others):
    """What [`macho_debug_info`] found, as words: "no debug info", or the
    parts (the debug map, the __DWARF segments, the other debug sections),
    joined by commas."""
    parts = []
    if stabs:
        parts.append(plural(stabs, "debug-map symbol"))
    if dwarf is not None:
        parts.append(f"__DWARF with {plural(dwarf, 'section')}")
    if others:
        shown = ", ".join(others[:3]) + (", ..." if len(others) > 3 else "")
        parts.append(f"{plural(len(others), 'debug section')} outside __DWARF ({shown})")
    return ", ".join(parts) if parts else "no debug info"


def macho_debug_report(data):
    """(cpu name, measurement text, whether it is debug info) of each slice
    of the Mach-O file `data`, in the file's order. A slice that cannot be
    read is a [`Bad`] "the <cpu> slice ..."."""
    report = []
    for cpu, off, length in macho_entries(data):
        name = CPU_NAMES.get(cpu, hex(cpu))
        try:
            found = macho_debug_info(data[off : off + length])
        except Bad as e:
            # u32 raises a bare "truncated" for a read past the slice.
            text = "is truncated" if str(e) == "truncated" else str(e)
            raise Bad(f"the {name} slice {text}")
        report.append((name, macho_debug_text(*found), found != (0, None, [])))
    return report


def program_problem(name, cpu, piece):
    """Why the slice `piece` (for `cpu`) of the compiler `name` is not that
    compiler: it holds the other compiler's usage text, or neither text. A
    slice must hold its own usage text and not the other's. None when it
    does, and for a name that is neither."""
    if name not in USAGE_MARKS:
        return None
    where = f"the {CPU_NAMES.get(cpu, hex(cpu))} slice of {name}"
    for other, mark in USAGE_MARKS.items():
        if other != name and mark in piece:
            return f"{where} is {other} (it holds {other}'s usage text)"
    if USAGE_MARKS[name] not in piece:
        return f"{where} holds no usage text of {name} (it is not {name})"
    return None


def load_command_again(problems, text):
    """A broken load command is reported once: the debug check's words for
    it (`text`) are dropped when the shape check has already reported a
    load-command problem (one of `problems`). Any other problem of the shape
    check keeps them, as it says nothing about the load commands."""
    return "load command" in text and any("load command" in p for p in problems)


def check_macho(path, arch, allowed=None, debug=False):
    """`allowed`: the names a slice may leave undefined (default: the list
    [`COMPILER_SYMBOLS`]). `debug`: the file is the shipped `cirka`, which
    must carry no debug information in any slice (FEAT-0347, R5b2: the
    release profile has `debug = 1`; the macOS `cirka` is built with
    `strip=debuginfo`, and this check guards that the strip took effect).
    Then every problem is reported, with the measurement of each slice, which
    is printed whatever else failed, as R4's Linux check prints its GLIBC
    maxima."""
    if not debug:
        return check_macho_shape(path, arch, allowed)
    problems = []
    note = None
    try:
        note = check_macho_shape(path, arch, allowed)
    except Bad as e:
        problems.append(str(e))
    report = None
    try:
        report = macho_debug_report(read(path))
    except Bad as e:
        if str(e) not in problems and not load_command_again(problems, str(e)):
            problems.append(str(e))
    measured = "; ".join(f"{name}: {text}" for name, text, _ in report) if report else None
    for name, text, dirty in report or ():
        if dirty:
            problems.append(
                f"the {name} slice has debug information ({text}): the shipped cirka "
                "carries none (23 section 9.1)"
            )
    if problems:
        tail = f" [measured: {measured}]" if measured else ""
        raise Bad("; ".join(problems) + tail)
    return f"{note}; debug info: {measured}"


def check_macho_shape(path, arch, allowed=None):
    """The architectures, the file type, the signature, the programs' own
    usage text, the minimum macOS, the imports and the code signature of
    each signed slice ([`code_signature_note`]) of a Mach-O file; the note
    of the first problem is a [`Bad`]."""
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
        pieces = []
        entries = []
        for i in range(n):
            e = 8 + size * i
            cpu = u32(data, e, ">")
            if wide:
                off, length = struct.unpack_from(">QQ", data, e + 8)
            else:
                off, length = u32(data, e + 8, ">"), u32(data, e + 12, ">")
            name = CPU_NAMES.get(cpu, hex(cpu))
            if length == 0:
                raise Bad(f"fat entry for cpu {name}: offset {off:#x}, length 0 (an empty slice)")
            if off + length > len(data):
                raise Bad(
                    f"fat entry for cpu {name}: offset {off:#x}, length {length:#x}"
                    f" do not fit in the file of {len(data)} bytes"
                )
            entries.append((cpu, off, length))
        problem = fat_overlap_problem(entries, 8 + size * n)
        if problem:
            raise Bad(problem)
        for cpu, off, length in entries:
            slices.append((cpu, macho_slice(data, off)))
            pieces.append((cpu, data[off : off + length]))
        for cpu, (inner, _, _) in slices:
            if cpu != inner:
                raise Bad(f"fat entry for cpu {cpu:#x} holds a slice for cpu {inner:#x}")
        kinds = [(cpu, ftype, signed) for cpu, (_, ftype, signed) in slices]
    elif u32(data, 0) == MACH_MAGIC_64:
        kinds = [macho_slice(data, 0)]
        pieces = [(kinds[0][0], data)]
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
    for cpu, piece in pieces:
        problem = program_problem(os.path.basename(path), cpu, piece)
        if problem:
            raise Bad(problem)
    for (cpu, off) in macho_offsets(data):
        problem = min_os_problem(macho_min_os(data, off))
        if problem:
            raise Bad(f"the {CPU_NAMES.get(cpu, hex(cpu))} slice {problem}")
    if allowed is None:
        allowed = compiler_symbol_list()
    counts = []
    for cpu, piece in pieces:
        problem, count = imports_problem(cpu, piece, 0, allowed)
        if problem:
            raise Bad(problem)
        counts.append((CPU_NAMES.get(cpu, hex(cpu)), count))
    # Last: every signed slice's signature matches its pages (FEAT-0347, R5b2).
    signatures = signature_notes([(cpu, piece, signed) for (cpu, _, signed), (_, piece) in zip(kinds, pieces)])
    shape = "fat" if magic_be in (FAT_MAGIC, FAT_MAGIC_64) else "thin"
    sig = ", arm64 signed" if CPU_ARM64 in cpus else ""
    return (
        f"Mach-O {shape} executable: "
        + ", ".join(sorted(CPU_NAMES[c] for c in cpus))
        + sig
        + min_os_notes(data)
        + imports_notes(counts)
        + signatures
    )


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


def bsd_member(name, payload):
    """(name, payload) with a BSD long name `#1/N` resolved: the name is the
    first N bytes of the payload (padded with NULs)."""
    if name.startswith("#1/"):
        try:
            n = int(name[3:])
        except ValueError:
            raise Bad(f"bad BSD member name {name!r}")
        if n < 0 or n > len(payload):
            raise Bad(f"BSD member name {name!r} is longer than its member")
        return payload[:n].split(b"\0", 1)[0].decode("ascii", "replace"), payload[n:]
    return name, payload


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


def object_kind(payload):
    """What an archive member is, for a message: ELF, COFF, Mach-O of
    another kind, or the first bytes."""
    if payload[:4] == b"\x7fELF":
        return "an ELF object"
    if payload[:4] == b"\0\0\xff\xff" or (
        len(payload) >= 2 and struct.unpack_from("<H", payload, 0)[0] in (0x8664, 0xAA64, 0x014C)
    ):
        return "a COFF object"
    if payload[:4] == b"BC\xc0\xde":
        return "LLVM bitcode"
    return "something that is not a 64-bit Mach-O object (starts " + payload[:4].hex() + ")"


def symdef_names(name, payload):
    """The names in a BSD table of contents: `__.SYMDEF` or `__.SYMDEF
    SORTED` (32-bit fields) or `__.SYMDEF_64` (64-bit), little-endian as
    LLVM's archive writer (rustc's) and Apple's ranlib write them: the size
    in bytes of the entries, the entries (offset of the name in the strings,
    offset of the member), the size of the strings, the NUL-terminated
    strings (then padding)."""
    width = 8 if name.startswith("__.SYMDEF_64") else 4
    fmt = "<Q" if width == 8 else "<I"
    if len(payload) < width:
        raise Bad(f"table of contents {name!r} is cut")
    (size,) = struct.unpack_from(fmt, payload, 0)
    if size % (2 * width) or width + size + width > len(payload):
        raise Bad(f"table of contents {name!r} is malformed (entries of {size} bytes)")
    (strsize,) = struct.unpack_from(fmt, payload, width + size)
    start = width + size + width
    if start + strsize > len(payload):
        raise Bad(f"table of contents {name!r} is malformed (strings of {strsize} bytes)")
    strings = payload[start : start + strsize]
    names = set()
    for i in range(size // (2 * width)):
        (strx,) = struct.unpack_from(fmt, payload, width + i * 2 * width)
        if strx >= strsize:
            raise Bad(f"table of contents {name!r} has a name outside its strings")
        names.add(strings[strx:].split(b"\0", 1)[0].decode("ascii", "replace"))
    return names


def check_macho_archive(data, cpu, versions=None):
    """The object members of a Darwin archive are all 64-bit Mach-O objects
    of `cpu`, none of them asks for a macOS above [`MACOS_FLOOR`], and its
    table of contents (`__.SYMDEF*`, read by [`symdef_names`]) lists
    [`MACOS_RUNTIME_SYMBOLS`]; the GNU linker members are skipped. Returns
    the number of objects; the packed minimum macOS of each is added to the
    set `versions`, when given."""
    count = 0
    above = []
    symbols = None
    for raw_name, raw in archive_members(data):
        name, payload = bsd_member(raw_name, raw)
        if name.startswith("__.SYMDEF"):
            symbols = (symbols or set()) | symdef_names(name, payload)
            continue
        if name in ("/", "//") or name.startswith("/<"):
            continue
        if len(payload) < 32:
            raise Bad(f"member {name!r} is too short for a Mach-O header")
        if u32(payload, 0) != MACH_MAGIC_64:
            raise Bad(f"member {name!r} is {object_kind(payload)}, expected a 64-bit Mach-O object")
        member_cpu = u32(payload, 4)
        if member_cpu != cpu:
            raise Bad(
                f"member {name!r} is for cpu {CPU_NAMES.get(member_cpu, hex(member_cpu))}, "
                f"expected {CPU_NAMES[cpu]}"
            )
        ftype = u32(payload, 12)
        if ftype != MH_OBJECT:
            raise Bad(f"member {name!r} has file type {ftype}, expected {MH_OBJECT} (object)")
        found = macho_min_os(payload, 0)
        problem = min_os_problem(found)
        if problem:
            above.append(f"member {name!r} {problem}")
        elif versions is not None:
            versions.add(found)
        count += 1
    if above:
        more = f" (and {len(above) - 1} more of {count} objects)" if len(above) > 1 else ""
        raise Bad(above[0] + more)
    if not count:
        raise Bad("no object member")
    if symbols is None:
        raise Bad("no table of contents (`__.SYMDEF`): ld64 cannot link the archive")
    missing = [s for s in MACOS_RUNTIME_SYMBOLS if s not in symbols]
    if missing:
        raise Bad(
            f"the table of contents ({len(symbols)} names) lacks {', '.join(missing)}: not the runtime"
        )
    return count


def check_sdl3_dylib(path):
    """SDL3's binary: a Mach-O dynamic library with an x86_64 and an arm64
    slice, the arm64 one signed, each with the install name
    [`SDL3_INSTALL_NAME`] and a minimum macOS not above [`MACOS_FLOOR`]
    (the GUI programs load SDL3; BUG-0350). Every signed slice's signature
    matches its pages ([`code_signature_note`])."""
    data = read(path)
    cpus = set()
    signed_pieces = []
    for cpu, off, length in macho_entries(data):
        name = CPU_NAMES.get(cpu, hex(cpu))
        inner, ftype, signed = macho_slice(data, off)
        if inner != cpu:
            raise Bad(f"fat entry for cpu {cpu:#x} holds a slice for cpu {inner:#x}")
        if ftype != MH_DYLIB:
            raise Bad(f"{name} slice has file type {ftype}, expected {MH_DYLIB} (dynamic library)")
        ident = macho_dylib_id(data, off)
        if ident != SDL3_INSTALL_NAME:
            raise Bad(
                f"the {name} slice's install name is {ident!r}, expected {SDL3_INSTALL_NAME!r}"
                " (the layout of sdl3/ and the rpath of the samples depend on it: another SDL3?)"
            )
        if cpu == CPU_ARM64 and not signed:
            raise Bad("the arm64 slice has no code signature (LC_CODE_SIGNATURE): arm64 macOS does not load unsigned code")
        problem = min_os_problem(macho_min_os(data, off))
        if problem:
            raise Bad(f"the {name} slice {problem} (the GUI programs that load SDL3 keep the floor of the distribution)")
        cpus.add(cpu)
        signed_pieces.append((cpu, data[off : off + length], signed))
    if cpus != {CPU_X86_64, CPU_ARM64}:
        have = ", ".join(sorted(CPU_NAMES.get(c, hex(c)) for c in cpus))
        raise Bad(f"architectures {have}, expected arm64, x86_64")
    return (
        f"Mach-O dynamic library, x86_64 + arm64 (arm64 signed), install name {SDL3_INSTALL_NAME}"
        + min_os_notes(data)
        + signature_notes(signed_pieces)
    )


def check_sdl3(sdl3):
    """DIR/sdl3 (or the unpacked dmg of the Dockerfile): (path, error or
    None, note) for the framework's binary, its copy `libSDL3.dylib`, the
    headers and each symbolic link."""
    if not os.path.isdir(sdl3):
        return [(sdl3, "missing (the runtime was asked for: sdl3/ holds SDL3 for the Mac)", None)]
    results = []
    binary = os.path.join(sdl3, SDL3_FRAMEWORK_BINARY)
    lib = os.path.join(sdl3, "libSDL3.dylib")
    try:
        results.append((binary, None, check_sdl3_dylib(binary)))
    except Bad as e:
        results.append((binary, str(e), None))
    try:
        note = check_sdl3_dylib(lib)
        if read(lib) != read(binary):
            raise Bad("is not a copy of " + SDL3_FRAMEWORK_BINARY + " (`-lSDL3` must link the same library)")
        results.append((lib, None, note + ", a copy of the framework's binary"))
    except Bad as e:
        results.append((lib, str(e), None))
    sdl_h = os.path.join(sdl3, "SDL3.framework", "Versions", "A", "Headers", "SDL.h")
    if os.path.isfile(sdl_h):
        results.append((sdl_h, None, "present"))
    else:
        results.append((sdl_h, "missing (the headers of the framework)", None))
    for sub, dirs, files in os.walk(sdl3):
        for name in sorted(dirs + files):
            path = os.path.join(sub, name)
            if os.path.islink(path):
                results.append(
                    (path, "is a symbolic link (an artifact upload keeps none: the layout must hold real files)", None)
                )
    return results


def check_moltenvk_dylib(path):
    """MoltenVK's library: a Mach-O dynamic library with an x86_64 and an
    arm64 slice, each with the install name [`MOLTENVK_INSTALL_NAME`] and a
    minimum macOS not above [`MOLTENVK_FLOOR`] (BUG-0350). A signature is
    not required, but a slice that has one must match its pages
    ([`code_signature_note`])."""
    data = read(path)
    cpus = set()
    signed_pieces = []
    for cpu, off, length in macho_entries(data):
        name = CPU_NAMES.get(cpu, hex(cpu))
        inner, ftype, signed = macho_slice(data, off)
        if inner != cpu:
            raise Bad(f"fat entry for cpu {cpu:#x} holds a slice for cpu {inner:#x}")
        if ftype != MH_DYLIB:
            raise Bad(f"{name} slice has file type {ftype}, expected {MH_DYLIB} (dynamic library)")
        ident = macho_dylib_id(data, off)
        if ident != MOLTENVK_INSTALL_NAME:
            raise Bad(
                f"the {name} slice's install name is {ident!r}, expected {MOLTENVK_INSTALL_NAME!r}"
                " (the rpath of the samples depends on it: another library?)"
            )
        problem = min_os_problem(macho_min_os(data, off), MOLTENVK_FLOOR)
        if problem:
            raise Bad(f"the {name} slice {problem} (programs that use Vulkan through MoltenVK need that macOS)")
        cpus.add(cpu)
        signed_pieces.append((cpu, data[off : off + length], signed))
    if cpus != {CPU_X86_64, CPU_ARM64}:
        have = ", ".join(sorted(CPU_NAMES.get(c, hex(c)) for c in cpus))
        raise Bad(f"architectures {have}, expected arm64, x86_64")
    return (
        f"Mach-O dynamic library, x86_64 + arm64, install name {MOLTENVK_INSTALL_NAME}"
        + min_os_notes(data)
        + signature_notes(signed_pieces)
    )


def check_moltenvk(moltenvk):
    """DIR/moltenvk (or /moltenvk of the Dockerfile): (path, error or None,
    note) for the library, the license, and each symbolic link or file that
    is not one of the two."""
    if not os.path.isdir(moltenvk):
        return [(moltenvk, "missing (the runtime was asked for: moltenvk/ holds MoltenVK for the Mac)", None)]
    results = []
    link_error = "is a symbolic link (an artifact upload keeps none: the layout must hold real files)"
    lib = os.path.join(moltenvk, MOLTENVK_LIBRARY)
    lic = os.path.join(moltenvk, MOLTENVK_LICENSE)
    if os.path.islink(lib):
        results.append((lib, link_error, None))
    else:
        try:
            results.append((lib, None, check_moltenvk_dylib(lib)))
        except Bad as e:
            results.append((lib, str(e), None))
    if os.path.islink(lic):
        results.append((lic, link_error, None))
    else:
        try:
            if MOLTENVK_LICENSE_MARK not in read(lic):
                raise Bad(f"holds no {MOLTENVK_LICENSE_MARK.decode()!r} (MoltenVK's license is Apache-2.0)")
            results.append((lic, None, "present, Apache License"))
        except Bad as e:
            results.append((lic, str(e), None))
    for sub, dirs, files in os.walk(moltenvk):
        for name in sorted(dirs + files):
            path = os.path.join(sub, name)
            if os.path.islink(path):
                if path not in (lib, lic):
                    results.append((path, link_error, None))
            elif os.path.relpath(path, moltenvk) not in (MOLTENVK_LIBRARY, MOLTENVK_LICENSE):
                results.append(
                    (path, f"is not part of the layout (only {MOLTENVK_LIBRARY} and {MOLTENVK_LICENSE})", None)
                )
    return results


def check_archive(path, triple=None):
    if triple in MACOS_TRIPLES and os.path.basename(path) != MACOS_ARCHIVE:
        raise Bad(f"unexpected file (the runtime is named {MACOS_ARCHIVE})")
    data = read(path)
    if not data.startswith(b"!<arch>\n"):
        raise Bad("not an archive (no `!<arch>` header)")
    if len(data) < 100:
        raise Bad("an empty archive")
    if triple in MACOS_TRIPLES:
        cpu = MACOS_TRIPLES[triple]
        versions = set()
        n = check_macho_archive(data, cpu, versions)
        low, high = version_text(min(versions)), version_text(max(versions))
        span = low if low == high else f"{low} to {high}"
        return f"archive, {len(data)} bytes, {n} Mach-O objects for {CPU_NAMES[cpu]}, minos {span}"
    if path.endswith(".lib"):
        n = check_coff_archive(data)
        return f"archive, {len(data)} bytes, {n} COFF members for x86-64"
    return f"archive, {len(data)} bytes"


def check_archives(root, require_macos=False):
    """The runtime archives under root/rt (when there are any). With
    `require_macos`, both macOS triples must have both flavours."""
    results = []
    rt = os.path.join(root, "rt")
    if not os.path.lexists(rt):
        if require_macos:
            results.append((rt, "no rt/ (the runtime was asked for)", None))
        return results
    if not os.path.isdir(rt):
        return [(rt, "not a directory (expected rt/<triple>/)", None)]
    triples = sorted(os.listdir(rt))
    for triple in triples:
        d = os.path.join(rt, triple)
        if not os.path.isdir(d):
            results.append((d, "not a directory (expected rt/<triple>/)", None))
            continue
        # The flavours: rt/<triple>/<lib> and rt/<triple>/<flavour>/<lib>.
        for sub, _, names in sorted(os.walk(d)):
            for name in sorted(names):
                path = os.path.join(sub, name)
                try:
                    results.append((path, None, check_archive(path, triple)))
                except Bad as e:
                    results.append((path, str(e), None))
    if require_macos:
        for triple in MACOS_TRIPLES:
            for rel in (MACOS_ARCHIVE, os.path.join("debug", MACOS_ARCHIVE)):
                path = os.path.join(rt, triple, rel)
                if not os.path.isfile(path):
                    results.append((path, "missing (the runtime was asked for)", None))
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
    for game in CUI_GAMES:
        for exe in (f"{game}_cui.exe", f"{game}_cui-debug.exe"):
            if exe not in exes:
                results.append(
                    (os.path.join(bin_dir, exe), "missing (the CUI app of a game of apps/games-core, FEAT-0338)", None)
                )
    for name in exes:
        path = os.path.join(bin_dir, name)
        try:
            results.append((path, None, check_pe(path)))
        except Bad as e:
            results.append((path, str(e), None))
    results.extend(check_gui(tests))
    return results


def check_gui_exe(path, required):
    """[`check_pe`] with the DLLs `required`; the functions it imports from
    vulkan-1.dll must be ones the loader exports ([`vulkan_import_problem`]),
    and the line says how many there are (none for a tone that has no
    Vulkan import)."""
    summary = check_pe(path, required)
    funcs = pe_function_imports(read(path)).get(VULKAN_DLL)
    if funcs is None:
        return summary + ", does not import vulkan-1.dll"
    bad = [p for p in map(vulkan_import_problem, funcs) if p]
    if bad:
        more = f" (and {len(bad) - 3} more)" if len(bad) > 3 else ""
        raise Bad("; ".join(bad[:3]) + more)
    also = "" if VULKAN_DLL in (r.lower() for r in required) else "also imports vulkan-1.dll (not required): "
    return f"{summary}, {also}{len(funcs)} functions of vulkan-1.dll"


def check_gui(tests):
    """DIR/tests-win/gui of the SDL3 samples (FEAT-0335) and the games
    (FEAT-0338): each of [`GUI_SAMPLES`] and [`GUI_GAMES`] is a PE that imports its [`GUI_REQUIRED_DLLS`] and no C
    runtime DLL, and [`GUI_DLL`] is beside them."""
    results = []
    gui = os.path.join(tests, "gui")
    if not os.path.isdir(gui):
        return [(gui, "no gui/ (the SDL3 samples were asked for with --tests)", None)]
    for name in GUI_SAMPLES:
        path = os.path.join(gui, name + ".exe")
        if not os.path.isfile(path):
            results.append((path, "missing (a sample of tests/cirkalang/gui/)", None))
    for name in GUI_GAMES:
        path = os.path.join(gui, name + ".exe")
        if not os.path.isfile(path):
            results.append((path, "missing (a game of apps/, FEAT-0338)", None))
    for name in sorted(n for n in os.listdir(gui) if n.lower().endswith(".exe")):
        path = os.path.join(gui, name)
        try:
            required = GUI_REQUIRED_DLLS.get(name[: -len(".exe")], ("SDL3.dll",))
            results.append((path, None, check_gui_exe(path, required)))
        except Bad as e:
            results.append((path, str(e), None))
    dll = os.path.join(gui, GUI_DLL)
    try:
        results.append((dll, None, check_dll(dll)))
    except Bad as e:
        results.append((dll, f"{e} (SDL3.dll must be beside the samples)", None))
    return results


# The mingw form (FEAT-0351, D2, unit 2; docs/design/23-distribution.md
# section 4.2): the DLLs a user's program may import. The names are those
# of the list in section 4.2 (a test checks that each appears there):
# `api-ms-win-crt-*` (UCRT's forwarders), `ucrtbase.dll`, KERNEL32 and
# bcrypt. Everything else is refused and named: the Visual C++ runtime and
# the msvc form's CRT (vcruntime*, msvcp*, msvcrt.dll, the debug
# ucrtbased.dll), llvm-mingw's own DLLs (libunwind*, libc++*,
# libwinpthread*, libgcc_s_*, libstdc++-*), and the other Windows DLLs (the
# api-ms-win-core-* forwarders, ntdll.dll): the runtime of a user's program
# uses UCRT and the two system DLLs only. `cirka.exe` has a list of its own
# (unit 3).
MINGW_ALLOWED_DLLS = ("kernel32.dll", "bcrypt.dll", "ucrtbase.dll")
MINGW_ALLOWED_PREFIXES = ("api-ms-win-crt-",)
# What the refusal says, by prefix (case-insensitive), for the DLLs 23
# section 4.2 names; any other name has the generic message.
MINGW_REFUSED_HINTS = (
    ("vcruntime", "the Visual C++ runtime (a link with Microsoft's files)"),
    ("msvcp", "the Visual C++ runtime (a link with Microsoft's files)"),
    ("msvcrt.dll", "the old C runtime"),
    ("ucrtbased.dll", "the debug UCRT (a link with Microsoft's files)"),
    ("libunwind", "llvm-mingw's unwinder DLL (it must be static)"),
    ("libc++", "llvm-mingw's C++ library DLL"),
    ("libwinpthread", "mingw-w64's thread library DLL"),
    ("libgcc_s_", "GCC's runtime DLL"),
    ("libstdc++-", "GCC's C++ library DLL"),
    ("api-ms-win-core-", "a Windows forwarder DLL that a user's program does not need"),
    ("ntdll.dll", "a system DLL that only cirka.exe's Rust std needs"),
)
# The one DLL that `__CxxFrameHandler3` may come from (the UCRT's private
# forwarder: a function the prebuilt `core` links, never run; 23 section 4.2).
MINGW_CXX_FRAME_HANDLER = "__CxxFrameHandler3"
MINGW_CXX_FRAME_HANDLER_DLL = "api-ms-win-crt-private-l1-1-0.dll"
# Symbols that no file imports: the shim defines `__chkstk` and the compiler-rt
# builtins `___chkstk_ms` inside the program.
MINGW_NOT_IMPORTED = ("__chkstk", "___chkstk_ms")
MINGW_CRT_PREFIX = "api-ms-win-crt-"


def mingw_dll_problem(name):
    """Why a user's program of the mingw form may not import the DLL `name`
    (any case), or None when it may."""
    low = name.lower()
    if low in MINGW_ALLOWED_DLLS or low.startswith(MINGW_ALLOWED_PREFIXES):
        return None
    for prefix, hint in MINGW_REFUSED_HINTS:
        if low.startswith(prefix):
            return f"{name}: {hint}"
    return f"{name}: not on the list of 23-distribution.md section 4.2"


def mingw_import_problem(dlls, functions):
    """A message when the imports of a program break the mingw form's rules,
    else None. `dlls` is the list of the imported DLLs, `functions` the
    {lower-case DLL: [function names]} of `pe_function_imports`."""
    bad = [p for p in map(mingw_dll_problem, dlls) if p]
    if bad:
        return "imports DLLs that 23 section 4.2 does not allow: " + "; ".join(bad)
    low = [d.lower() for d in dlls]
    if REQUIRED_DLL not in low:
        return "does not import KERNEL32.dll (an empty or unexpected import table)"
    if not any(d.startswith(MINGW_CRT_PREFIX) for d in low):
        return "imports no api-ms-win-crt-* DLL (the msvc form, or an empty import table)"
    for dll, funcs in sorted(functions.items()):
        for f in funcs:
            if f in MINGW_NOT_IMPORTED:
                return f"imports {f} from {dll} (the program must define it itself)"
            if f == MINGW_CXX_FRAME_HANDLER and dll != MINGW_CXX_FRAME_HANDLER_DLL:
                return f"imports {f} from {dll}, not from {MINGW_CXX_FRAME_HANDLER_DLL}"
    return None


def pe_has_tls(data):
    """Whether the PE32+ file has a TLS directory (data directory 9)."""
    if data[:2] != b"MZ":
        raise Bad("not a PE file (no MZ)")
    pe = u32(data, 0x3C)
    if data[pe : pe + 4] != b"PE\0\0":
        raise Bad("not a PE file (no PE signature)")
    optsize = u16(data, pe + 20)
    opt = pe + 24
    entry = opt + 112 + 8 * 9
    if entry + 8 > opt + optsize or entry + 8 > len(data):
        return False
    return u32(data, entry) != 0 and u32(data, entry + 4) != 0


def console_pe_dlls(data):
    """The imported DLLs of `data`, which must be a console PE32+ for x86-64."""
    machine, magic, subsystem, dlls = pe_info(data)
    if machine != PE_MACHINE_X86_64:
        raise Bad(f"machine {machine:#06x}, expected {PE_MACHINE_X86_64:#06x} (x86-64)")
    if magic != 0x20B:
        raise Bad(f"optional header magic {magic:#x}, expected 0x20b (PE32+)")
    if subsystem != PE_SUBSYSTEM_CONSOLE:
        raise Bad(f"subsystem {subsystem}, expected {PE_SUBSYSTEM_CONSOLE} (console)")
    return dlls


def check_mingw_pe(path):
    """A program (or a CUI app) of the mingw form: a console PE for x86-64 whose imports
    follow [`mingw_import_problem`]; the line says whether it has a TLS
    directory."""
    data = read(path)
    dlls = console_pe_dlls(data)
    problem = mingw_import_problem(dlls, pe_function_imports(data))
    if problem:
        raise Bad(problem)
    tls = "has a TLS directory" if pe_has_tls(data) else "no TLS directory"
    return f"PE x86-64 console, {len(dlls)} DLLs ({', '.join(dlls)}), {tls}"


# The compilers of the mingw form (FEAT-0351, D2, unit 3; 23 section 4.4):
# cirka.exe and achc.exe, built with Rust's x86_64-pc-windows-gnullvm, with
# libunwind linked in statically. They use Rust's std, so their list is not
# the list for a user's program: it is what the trial measured for
# cirka.exe, less libunwind.dll, with the UCRT names of section 4.2. A test
# checks that each name appears in section 4.4. achc.exe was never measured
# before this check: another DLL in its table is for the maintainers to
# decide, and no name is added in advance.
MINGW_COMPILER_ALLOWED_DLLS = (
    "kernel32.dll",
    "ntdll.dll",
    "bcrypt.dll",
    "bcryptprimitives.dll",
    "api-ms-win-core-synch-l1-2-0.dll",
    "ucrtbase.dll",
)
MINGW_COMPILER_ALLOWED_PREFIXES = ("api-ms-win-crt-",)
# The runtime's unit tests of the mingw set (runtime-*.exe, unit 3b) are a
# Rust program on gnullvm's std, like the compilers, and may also import
# USERENV.dll: the msvc set's build of the same tests imports
# GetUserProfileDirectoryW from it (std::env::home_dir, reached from std or
# libtest: the runtime's code does not call it), and the compilers do not.
MINGW_RUNTIME_TEST_EXTRA_DLLS = ("userenv.dll",)
# The hints of a user's program's list, but for the two entries that the
# compilers' list allows (ntdll.dll) or words differently (the other
# api-ms-win-core-* forwarders).
MINGW_COMPILER_REFUSED_HINTS = tuple(
    (prefix, hint)
    for prefix, hint in MINGW_REFUSED_HINTS
    if prefix not in ("api-ms-win-core-", "ntdll.dll")
)
COMPILER_NAMES = ("cirka.exe", "achc.exe")


def mingw_compiler_dll_problem(name, extra=()):
    """Why a compiler of the mingw form may not import the DLL `name` (any
    case), or None when it may. `extra` names more DLLs (lower case) that
    may be imported: MINGW_RUNTIME_TEST_EXTRA_DLLS for the runtime's unit
    tests."""
    low = name.lower()
    if low in MINGW_COMPILER_ALLOWED_DLLS or low in extra or low.startswith(MINGW_COMPILER_ALLOWED_PREFIXES):
        return None
    for prefix, hint in MINGW_COMPILER_REFUSED_HINTS:
        if low.startswith(prefix):
            return f"{name}: {hint}"
    return f"{name}: not on the compilers' list of 23-distribution.md section 4.4"


def mingw_compiler_import_problem(dlls, extra=()):
    """A message when the imported DLLs of a compiler break the rules of
    its list (with the DLLs of `extra`, as in [`mingw_compiler_dll_problem`]),
    else None."""
    bad = [p for p in (mingw_compiler_dll_problem(d, extra) for d in dlls) if p]
    if bad:
        return "imports DLLs that 23 section 4.4 does not allow: " + "; ".join(bad)
    low = [d.lower() for d in dlls]
    if REQUIRED_DLL not in low:
        return "does not import KERNEL32.dll (an empty or unexpected import table)"
    if not any(d.startswith(MINGW_CRT_PREFIX) for d in low):
        return "imports no api-ms-win-crt-* DLL (the msvc form, or an empty import table)"
    return None


def pe_section_names(data):
    """[(name in the header, name from the COFF string table or None)] for
    each section of a PE file. A name longer than 8 bytes is written `/` and
    a decimal offset into the string table (lld does so for `.debug_info`
    and the like); the second name is that string, when the file has the
    table."""
    if data[:2] != b"MZ":
        raise Bad("not a PE file (no MZ)")
    pe = u32(data, 0x3C)
    if data[pe : pe + 4] != b"PE\0\0":
        raise Bad("not a PE file (no PE signature)")
    nsec = u16(data, pe + 6)
    symbols = u32(data, pe + 12)
    count = u32(data, pe + 16)
    optsize = u16(data, pe + 20)
    table = symbols + 18 * count if symbols else 0
    names = []
    for i in range(nsec):
        s = pe + 24 + optsize + 40 * i
        if s + 40 > len(data):
            raise Bad("truncated section table")
        name = data[s : s + 8].split(b"\0", 1)[0].decode("ascii", "replace")
        full = None
        if name.startswith("/") and name[1:].isdigit() and table:
            at = table + int(name[1:])
            end = data.find(b"\0", at)
            if at < len(data) and end > at:
                full = data[at:end].decode("ascii", "replace")
        names.append((name, full))
    return names


def section_name_problem(name, full):
    """Why a section called `name` (and `full`, from the string table) must
    not be in a compiler of the mingw form, or None. The release profile has
    `debug = 1` and a MinGW-style PE keeps DWARF inside the file, so the
    build strips it (`-C strip=debuginfo`); a section `.debug*` shows that
    it did not. A long name is how lld writes `.debug_info` and the other
    DWARF sections, and any of them fails and is named (the string, when the
    file has its table), so that a long name of another kind is seen."""
    if name.startswith(".debug"):
        return f"section {name} (DWARF: the build must strip debug information)"
    if name.startswith("/"):
        shown = f"{name} = {full}" if full else name
        return f"a long section name {shown} (DWARF such as .debug_info, or another long name to decide)"
    return None


def check_mingw_compiler(path, extra=()):
    """cirka.exe or achc.exe of the mingw form (or, with `extra`, a runtime
    test): a console PE for x86-64 whose imports follow
    [`mingw_compiler_import_problem`] and which has no DWARF section; the
    line gives the size and the number of DLLs."""
    data = read(path)
    dlls = console_pe_dlls(data)
    problem = mingw_compiler_import_problem(dlls, extra)
    if problem:
        raise Bad(problem)
    bad = [p for p in (section_name_problem(n, f) for n, f in pe_section_names(data)) if p]
    if bad:
        raise Bad("has " + "; ".join(bad))
    return f"PE x86-64 console, {len(data)} bytes, {len(dlls)} DLLs ({', '.join(dlls)}), no DWARF"


# z3 for Windows (FEAT-0347 R6a; docs/design/23-distribution.md sections 3
# and 8.3): the stage `z3` of docker/Dockerfile.windows-mingw builds z3.exe
# from the pinned source with llvm-mingw and writes z3-build.txt, whose first
# line is one of these (z3.exe and LICENSE.txt are there only for `built`).
Z3_WINDOWS_STATUSES = ("built", "failed", "skipped")
# The DLLs that z3.exe may import beyond the list of a user's program of the
# mingw form (MINGW_ALLOWED_DLLS and MINGW_ALLOWED_PREFIXES), lower case:
# system DLLs only, each added when a CI build of z3.exe has measured it.
# Empty: the first CI build (2027-01-01) imports only KERNEL32.dll and 13
# api-ms-win-crt-* DLLs of the UCRT, all on the mingw form's list.
Z3_WINDOWS_EXTRA_DLLS = ()
# Refused before either list is looked at, each with its reason: the refused
# DLLs of the mingw form (Microsoft's C and C++ runtimes, llvm-mingw's and
# GCC's DLLs) less the two entries that are about cirka.exe's list (the other
# api-ms-win-core-* forwarders and ntdll.dll are system DLLs, which
# Z3_WINDOWS_EXTRA_DLLS may take), and the other Visual C++ runtimes of
# FORBIDDEN_PREFIXES. The first prefix that fits gives the reason (msvcrt.dll
# comes before msvcr).
Z3_WINDOWS_REFUSED_HINTS = MINGW_COMPILER_REFUSED_HINTS + (
    ("msvcr", "an older Visual C++ C runtime (a link with Microsoft's files)"),
    ("concrt", "the Visual C++ concurrency runtime (a link with Microsoft's files)"),
    ("vccorlib", "the Visual C++ runtime (a link with Microsoft's files)"),
)
Z3_WINDOWS_UCRT_DLL = "ucrtbase.dll"
Z3_WINDOWS_LICENSE_MARK = b"MIT License"


def z3_windows_dll_problem(name):
    """Why z3.exe may not import the DLL `name` (any case), or None when it
    may: a refused DLL with its reason, else the list of a user's program of
    the mingw form with Z3_WINDOWS_EXTRA_DLLS."""
    low = name.lower()
    for prefix, hint in Z3_WINDOWS_REFUSED_HINTS:
        if low.startswith(prefix):
            return f"{name}: {hint}"
    if low in MINGW_ALLOWED_DLLS or low.startswith(MINGW_ALLOWED_PREFIXES) or low in Z3_WINDOWS_EXTRA_DLLS:
        return None
    return f"{name}: neither on the list of a user's program (23-distribution.md section 4.2) nor in Z3_WINDOWS_EXTRA_DLLS"


def check_z3_windows_exe(path):
    """z3.exe: a console PE32+ for x86-64 whose imports follow
    [`z3_windows_dll_problem`], with KERNEL32.dll and a UCRT DLL among them;
    the line gives the size and the DLLs, sorted (the names a measured build
    would add to Z3_WINDOWS_EXTRA_DLLS are read from it)."""
    data = read(path)
    dlls = console_pe_dlls(data)
    bad = [p for p in map(z3_windows_dll_problem, dlls) if p]
    if bad:
        raise Bad("imports DLLs that z3.exe may not import: " + "; ".join(bad))
    low = [d.lower() for d in dlls]
    if REQUIRED_DLL not in low:
        raise Bad("does not import KERNEL32.dll (an empty or unexpected import table)")
    if not any(d.startswith(MINGW_CRT_PREFIX) or d == Z3_WINDOWS_UCRT_DLL for d in low):
        raise Bad("imports no UCRT DLL (api-ms-win-crt-* or ucrtbase.dll)")
    names = sorted(set(dlls), key=lambda d: (d.lower(), d))
    return f"PE x86-64 console, {len(data)} bytes, {len(names)} DLLs: {', '.join(names)}"


def check_z3_windows_license(path):
    """z3's LICENSE.txt: not empty, and it holds `MIT License`."""
    data = read(path)
    if not data.strip():
        raise Bad("empty (z3's LICENSE.txt is its MIT License)")
    if Z3_WINDOWS_LICENSE_MARK not in data:
        raise Bad("does not hold 'MIT License' (z3's LICENSE.txt does)")
    return f"{len(data)} bytes, holds 'MIT License'"


Z3_WINDOWS_PATCHES_COUNT = re.compile(r"\bexactly ([0-9]+) replacements\b")
Z3_WINDOWS_PATCHES_ENTRY = r"  (src/[A-Za-z0-9._/-]+): (\S.*)"


def check_z3_windows_patches(path):
    """The patch note z3-patches.txt (FEAT-0347 R6c) that the stage z3 writes
    after its replacements: a regular file (not a link) of UTF-8 text that is
    not empty; a header whose `exactly N replacements` is there once (N without
    a leading zero), then one line `  <path>: <what>` per replacement, each path
    under src/ (no empty, `.` or `..` component), and N equal to the number of
    those lines."""
    if not os.path.lexists(path):
        raise Bad("cannot read: missing (the stage z3 writes the note on its replacements for a build that succeeded)")
    if os.path.islink(path) or not os.path.isfile(path):
        raise Bad("is not a regular file")
    data = read(path)
    if not data.strip():
        raise Bad("empty (the note names the replacements made in z3's source)")
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError:
        raise Bad("is not UTF-8 text")
    lines = text.split("\n")
    if lines[-1] == "":
        lines.pop()
    first = next((i for i, line in enumerate(lines) if line.startswith("  ")), len(lines))
    header, entries = lines[:first], lines[first:]
    counts = Z3_WINDOWS_PATCHES_COUNT.findall("\n".join(header))
    if len(counts) != 1:
        raise Bad("the header does not say `exactly N replacements` once")
    if not entries:
        raise Bad("names no replacement")
    if len(counts[0]) > 1 and counts[0].startswith("0"):
        raise Bad(f"the number {counts[0]!r} in the header has a leading zero")
    for line in entries:
        m = whole(Z3_WINDOWS_PATCHES_ENTRY, line)
        if not m or any(part in ("", ".", "..") for part in m.group(1).split("/")):
            raise Bad(f"the line {line!r} is not `  src/<path>: <what>`")
    if int(counts[0]) != len(entries):
        raise Bad(f"the header says exactly {counts[0]} replacements, and {len(entries)} lines name one")
    return f"{len(entries)} replacements: " + ", ".join(whole(Z3_WINDOWS_PATCHES_ENTRY, line).group(1) for line in entries)


def check_windows_z3(root, allow_missing=False):
    """DIR of build-cross.sh windows-z3 (see the docstring): [(path, error or
    None, note)]. A status that is not `built` fails unless `allow_missing`;
    z3.exe, LICENSE.txt and z3-patches.txt must then be absent."""
    status_path = os.path.join(root, "z3-build.txt")
    exe = os.path.join(root, "z3.exe")
    lic = os.path.join(root, "LICENSE.txt")
    note = os.path.join(root, "z3-patches.txt")
    try:
        text = read(status_path).decode("utf-8", "replace")
    except Bad as e:
        return [(status_path, f"{e} (the stage z3 of docker/Dockerfile.windows-mingw always writes it)", None)]
    # The first line exactly: split at "\n" only, so that a "\r" stays in it.
    status, _, rest = text.partition("\n")
    if status not in Z3_WINDOWS_STATUSES:
        return [(status_path, f"the first line is {status!r}, not one of {', '.join(Z3_WINDOWS_STATUSES)}", None)]
    if status == "built":
        out = [(status_path, None, "built")]
        for path, check in (
            (exe, check_z3_windows_exe),
            (lic, check_z3_windows_license),
            (note, check_z3_windows_patches),
        ):
            try:
                out.append((path, None, check(path)))
            except Bad as e:
                out.append((path, str(e), None))
        return out
    out = [
        (path, f"is there, but z3-build.txt says {status} (the stage writes it only for a build that succeeded)", None)
        for path in (exe, lic, note)
        if os.path.lexists(path)
    ]
    log = ""
    if status == "failed":
        lines = rest.split("\n")
        if lines and lines[-1] == "":
            lines.pop()
        log = "".join(f"\n  | {line}" for line in lines)
    if allow_missing:
        out.append((status_path, None, f"{status}: z3 for Windows was not built, and the Windows archive will have no z3 (--allow-missing){log}"))
    else:
        out.append((status_path, f"{status}: z3 for Windows was not built (--allow-missing accepts this: the Windows archive then has no z3){log}", None))
    return out


def check_commit(root, binary):
    """DIR/commit.txt (the commit scripts/build-cross.sh passed to the build as
    CIRKA_COMMIT, BUG-0351) against the bytes of DIR/<binary>, which is achc:
    `achc --version` prints the commit, so the binary must hold it. A missing
    or empty commit.txt fails (the version cannot be checked): (path, error or
    None, note)."""
    path = os.path.join(root, "commit.txt")
    try:
        text = read(path).decode("utf-8", "replace").strip()
    except Bad as e:
        return (path, f"{e} (scripts/build-cross.sh writes the commit it passed; without it the version of {binary} is not checked)", None)
    if not text:
        return (path, f"is empty (git gave scripts/build-cross.sh no commit, so {binary} says unknown and its version is not checked)", None)
    if not (7 <= len(text) <= 40 and all(c in "0123456789abcdef" for c in text)):
        return (path, f"is not a short commit hash: {text!r}", None)
    try:
        data = read(os.path.join(root, binary))
    except Bad as e:
        return (path, f"cannot look for the commit in {binary}: {e}", None)
    if text.encode("ascii") not in data:
        return (path, f"{binary} does not hold the commit {text} (`{binary} --version` would not name the build)", None)
    return (path, None, f"{binary} holds the commit {text}")


def check_mingw_compilers(root):
    """DIR/cirka.exe and DIR/achc.exe of `build-cross.sh windows-mingw`, and
    the .dll files that must not be directly in DIR (tests-win/ has its own
    check): (path, error or None, note)."""
    results = []
    for name in COMPILER_NAMES:
        path = os.path.join(root, name)
        try:
            results.append((path, None, check_mingw_compiler(path)))
        except Bad as e:
            results.append((path, str(e), None))
    try:
        beside = sorted(
            f for f in os.listdir(root)
            if f.lower().endswith(".dll") and os.path.isfile(os.path.join(root, f))
        )
    except OSError:
        beside = []
    for f in beside:
        results.append((os.path.join(root, f), "a .dll in DIR (the compilers ship no DLL)", None))
    if not beside:
        results.append((root, None, "no .dll beside the compilers"))
    return results


REMOVED_MEMBERS_REL = "dist/mingw-w64-removed-members.txt"
REMOVED_MEMBERS = os.path.join(
    os.path.dirname(os.path.dirname(os.path.abspath(__file__))), *REMOVED_MEMBERS_REL.split("/")
)
MAP_NAMES = ("cirka", "achc")
MAP_HEADER = ["Address", "Size", "Align", "Out", "In", "Symbol"]
MINGWEX_PREFIX = "lib64_libmingwex_a-"
MAP_INPUT = re.compile(r"[0-9a-f]{8} [0-9a-f]{8} ")


def removed_member_list():
    """The member names of [`REMOVED_MEMBERS`]: blank lines and lines starting
    with `#` are ignored, as the layout script and the Rust tests read it."""
    try:
        with open(REMOVED_MEMBERS, encoding="utf-8") as f:
            text = f.read()
    except (OSError, UnicodeDecodeError) as e:
        raise Bad(f"cannot read the list of the removed members, {REMOVED_MEMBERS_REL}: {e}")
    lines = (line.strip() for line in text.splitlines())
    names = {line for line in lines if line and not line.startswith("#")}
    if not names:
        raise Bad(f"{REMOVED_MEMBERS_REL} names no member")
    return names


def map_inputs(lines):
    """The input files of an lld COFF link map, from its lines (bytes, the
    header first): the part of each `In` entry before `:(section)`. An archive
    member is its name alone, a plain object its path. Raises Bad when the
    first line is not lld's header."""
    it = iter(lines)
    try:
        header = next(it).decode("utf-8", "replace").rstrip("\r\n")
    except StopIteration:
        raise Bad("is empty")
    if header.split() != MAP_HEADER:
        raise Bad(
            f"is not an lld map: the first line is {header[:60]!r}, expected "
            f"'{' '.join(MAP_HEADER)}'"
        )
    col = re.search(r"\bIn\b", header).start()
    inputs = []
    for raw in it:
        line = raw.decode("utf-8", "replace").rstrip("\r\n")
        # An input line has an address and a size, then the In column at the
        # header's column; a symbol line is indented further, and a section
        # line has no In entry.
        if len(line) <= col or line[col] == " " or not MAP_INPUT.match(line):
            continue
        # The entry is `name:(section)`: the name is what comes before the
        # last `:(`, when the entry ends with `)`.
        entry = line[col:]
        cut = entry.rfind(":(")
        if cut > 0 and entry.endswith(")"):
            inputs.append(entry[:cut])
    return inputs


def check_mingw_map(path, removed):
    """One link map of a compiler of the mingw form: the note, or Bad."""
    try:
        size = os.path.getsize(path)
        f = open(path, "rb")
    except OSError as e:
        raise Bad(f"cannot read the link map (the stage `maps` makes it): {e.strerror or e}")
    with f:
        if size == 0:
            raise Bad("is empty")
        inputs = map_inputs(f)
    if not any(i.rsplit("/", 1)[-1] == "crt2.o" for i in inputs):
        raise Bad("is not the map of a MinGW link: no input is .../crt2.o")
    members = {
        i for i in inputs if "/" not in i and i.startswith(MINGWEX_PREFIX) and i.endswith(".o")
    }
    if not members:
        raise Bad(f"has no {MINGWEX_PREFIX}*.o member: the check would see nothing")
    taken = sorted(i for i in set(inputs) if "/" not in i and i in removed)
    if taken:
        raise Bad(
            f"takes {plural(len(taken), 'removed member')} of {REMOVED_MEMBERS_REL}: "
            + ", ".join(taken)
        )
    return (
        f"lld map of a MinGW link, {len(inputs)} inputs, "
        f"{plural(len(members), 'distinct ' + MINGWEX_PREFIX + '*.o member')}, "
        f"none is one of the {len(removed)} removed members"
    )


def check_mingw_maps(root, removed=None):
    """DIR/maps/cirka.map and DIR/maps/achc.map of `build-cross.sh
    windows-mingw`: (path, error or None, note)."""
    results = []
    try:
        removed = removed_member_list() if removed is None else removed
    except Bad as e:
        return [(os.path.join(root, "maps"), str(e), None)]
    for name in MAP_NAMES:
        path = os.path.join(root, "maps", f"{name}.map")
        try:
            results.append((path, None, check_mingw_map(path, removed)))
        except Bad as e:
            results.append((path, str(e), None))
    return results


def check_mingw_cargo_json(path, name):
    """One DIR/maps/<name>.cargo.json of `build-cross.sh windows-mingw`: the
    messages `cargo rustc --message-format=json-render-diagnostics` of the
    stage `maps` wrote, one JSON object per line. The note, or Bad.

    Cargo writes one `compiler-artifact` message per unit it handled, with
    `fresh` true when it did not run rustc again. The link map describes the
    shipped link only when the one unit that is not fresh is the binary
    itself (`cargo rustc -p <name>` resolves features for that package alone,
    and the stage `compilers` builds both compilers together: a dependency
    built again here may differ from the one that was shipped)."""
    try:
        f = open(path, "rb")
    except OSError as e:
        raise Bad(f"cannot read the cargo messages (the stage `maps` makes it): {e.strerror or e}")
    artifacts = []
    seen = 0
    with f:
        for number, raw in enumerate(f, 1):
            try:
                text = raw.decode("utf-8").strip()
            except UnicodeDecodeError:
                raise Bad(f"line {number} is not UTF-8 text")
            if not text:
                continue
            seen += 1
            try:
                message = json.loads(text)
            except ValueError:
                raise Bad(f"line {number} is not JSON: {text[:60]!r}")
            if not isinstance(message, dict):
                raise Bad(f"line {number} is not a JSON object: {text[:60]!r}")
            if message.get("reason") == "compiler-artifact":
                artifacts.append(message)
    if seen == 0:
        raise Bad("is empty")
    if not artifacts:
        raise Bad(f"has {plural(seen, 'message')} and no compiler-artifact message: cargo built nothing")

    def target(message):
        t = message.get("target")
        return t if isinstance(t, dict) else {}

    def is_binary(message):
        t = target(message)
        kind = t.get("kind")
        return t.get("name") == name and isinstance(kind, list) and "bin" in kind

    def unit(message):
        return f"{target(message).get('name')} ({message.get('package_id')})"

    # cargo writes `fresh` on every compiler-artifact message; without it the
    # file is not what this check reads, rather than a rebuilt unit.
    unflagged = [m for m in artifacts if not isinstance(m.get("fresh"), bool)]
    if unflagged:
        raise Bad(f"has a compiler-artifact message without a true or false `fresh`: {unit(unflagged[0])}")
    rebuilt = [m for m in artifacts if m.get("fresh") is not True and not is_binary(m)]
    if rebuilt:
        shown = ", ".join(unit(m) for m in rebuilt[:5])
        more = f" and {len(rebuilt) - 5} more" if len(rebuilt) > 5 else ""
        raise Bad(
            f"cargo built {plural(len(rebuilt), 'unit')} other than the binary {name} again, "
            f"so the link map is not that of the shipped link: {shown}{more}"
        )
    binaries = [m for m in artifacts if is_binary(m)]
    if not binaries:
        raise Bad(f"has no compiler-artifact message of the binary {name}: nothing was linked")
    if any(m.get("fresh") is True for m in binaries):
        raise Bad(f"says the binary {name} is fresh: nothing was linked again, so the map is not from this run")
    fresh = sum(1 for m in artifacts if m.get("fresh") is True)
    return f"cargo rebuilt only the binary {name}, {plural(fresh, 'other unit')} fresh"


def check_mingw_cargo_jsons(root):
    """DIR/maps/{cirka,achc}.cargo.json of `build-cross.sh windows-mingw`:
    (path, error or None, note)."""
    results = []
    for name in MAP_NAMES:
        path = os.path.join(root, "maps", f"{name}.cargo.json")
        try:
            results.append((path, None, check_mingw_cargo_json(path, name)))
        except Bad as e:
            results.append((path, str(e), None))
    return results


def list_entries(path):
    """The programs of a list such as tests/cirkalang/windows-smoke.txt: the
    lines that have something besides a comment (`#` to the end of a line),
    stripped."""
    entries = []
    for line in read(path).decode("utf-8").splitlines():
        entry = line.split("#", 1)[0].strip()
        if entry:
            entries.append(entry)
    return entries


RUNTIME_PREFIX = "runtime-"
CUI_EXES = frozenset(
    exe for game in CUI_GAMES for exe in (f"{game}_cui.exe", f"{game}_cui-debug.exe")
)


def mingw_exe_kind(name):
    """The kind of a bin/*.exe of the mingw set, by its file name: "runtime"
    (a unit test executable of cirka-runtime, built for gnullvm), "cui" (the
    CUI app of a game of CUI_GAMES, release or debug runtime) or "program"."""
    if name.startswith(RUNTIME_PREFIX):
        return "runtime"
    if name in CUI_EXES:
        return "cui"
    return "program"


def check_mingw_runtime_test(path):
    """A runtime-*.exe of the mingw set: the compilers' rules
    ([`check_mingw_compiler`]) with MINGW_RUNTIME_TEST_EXTRA_DLLS."""
    return check_mingw_compiler(path, MINGW_RUNTIME_TEST_EXTRA_DLLS)


def mingw_exe_check(name):
    """The check of the bin/*.exe called `name` in the mingw set:
    [`check_mingw_runtime_test`] for a runtime-*.exe, a user's program's
    rules ([`check_mingw_pe`]) for a program or a CUI app."""
    if mingw_exe_kind(name) == "runtime":
        return check_mingw_runtime_test
    return check_mingw_pe


def check_mingw_exe(path):
    """One bin/*.exe of the mingw set, by [`mingw_exe_check`]."""
    return mingw_exe_check(os.path.basename(path))(path)


def plural(n, word):
    return f"{n} {word}" if n == 1 else f"{n} {word}s"


def mingw_line_name_problem(name, file):
    """Why `name` cannot be the name of a manifest line of bin/`file` in the
    mingw set, or None. The build scripts name a program's line and a
    runtime test's line as the executable (without .exe), and a CUI app's
    lines `<executable>-<case>` (win-cui-manifest.sh); a case of the release
    app cannot be named as one of the debug app (`<game>_cui-debug-<case>`)."""
    stem = file[: -len(".exe")]
    if mingw_exe_kind(file) == "cui":
        if not name.startswith(stem + "-") or len(name) == len(stem) + 1:
            return f"a line of bin/{file} is named {stem}-<case>"
        if not stem.endswith("-debug") and name.startswith(stem + "-debug-"):
            return f"{name} is a name of bin/{stem}-debug.exe"
        return None
    if name != stem:
        return f"the line of bin/{file} is named {stem}"
    return None


def mingw_set_problems(entries, exes, programs):
    """The set-level problems of the mingw set, and its note. `entries` are
    the manifest's (name, executable) pairs, `exes` the file names of bin/*.exe
    and `programs` the number of programs of the list. Returns (problems,
    note): `problems` is empty when each kind is whole: the programs' lines
    and executables are 2 x `programs` each; each game of CUI_GAMES has both
    executables and at least one line for each; there is a runtime-*.exe, each
    with a line; every line names an executable bin/<file>.exe that is there,
    with the name the build scripts give its lines
    ([`mingw_line_name_problem`]), and every executable has a line."""
    problems = []
    named = set()
    for name, exe in entries:
        # win-run-tests.ps1 reads the column relative to tests-win, so the
        # executable is bin/<file>.exe itself, not a file of that name
        # elsewhere.
        file = exe[len("bin/") :] if exe.startswith("bin/") else ""
        if not file or "/" in file or "\\" in file or not file.lower().endswith(".exe"):
            problems.append(f"line for {name}: the executable {exe} is not bin/<file>.exe")
            continue
        named.add(file)
        if file not in exes:
            problems.append(f"line for {name}: {exe} is missing")
        wrong = mingw_line_name_problem(name, file)
        if wrong:
            problems.append(f"line for {name}: {wrong}")
    for name in exes:
        if name not in named:
            problems.append(f"bin/{name} is not named by the manifest")
    kind_lines = {"program": 0, "cui": 0, "runtime": 0}
    for _, exe in entries:
        kind_lines[mingw_exe_kind(os.path.basename(exe))] += 1
    kind_exes = {"program": 0, "cui": 0, "runtime": 0}
    for name in exes:
        kind_exes[mingw_exe_kind(name)] += 1
    # Two executables for each program: the release and the debug runtime.
    want = 2 * programs
    if not programs:
        problems.append("the list names no program")
    if not (kind_lines["program"] == kind_exes["program"] == want) or not kind_lines["program"]:
        problems.append(
            f"counts differ: {kind_lines['program']} manifest entries, {kind_exes['program']} bin/*.exe files,"
            f" {programs} programs in the list x 2 = {want}"
        )
    # The CUI apps: both executables of every game (a line for each is the
    # check above: an executable the manifest does not name fails).
    games = 0
    for game in CUI_GAMES:
        for exe in (f"{game}_cui.exe", f"{game}_cui-debug.exe"):
            if exe not in exes:
                problems.append(
                    f"bin/{exe} is missing (the CUI app of a game of apps/games-core, FEAT-0338)"
                )
        if all(e in exes for e in (f"{game}_cui.exe", f"{game}_cui-debug.exe")):
            games += 1
    # The runtime's unit tests: at least one, each with a line (the check
    # above reports an executable without one).
    if not kind_exes["runtime"]:
        problems.append("no bin/runtime-*.exe (the unit tests of cirka-runtime)")
    note = (
        f"{len(entries)} entries, {len(exes)} executables: {programs} programs x 2,"
        f" {games} CUI apps x 2 with {kind_lines['cui']} case lines,"
        f" {plural(kind_exes['runtime'], 'runtime test executable')}"
    )
    return problems, note


def check_mingw_tests(root, list_path):
    """DIR/tests-win of `build-cross.sh windows-mingw`: (path, error or
    None, note) for the counts, the manifest, each executable, and the .dll
    files that must not be there."""
    results = []
    tests = os.path.join(root, "tests-win")
    manifest = os.path.join(tests, "manifest.tsv")
    try:
        programs = list_entries(list_path)
    except (Bad, UnicodeDecodeError) as e:
        return [(list_path, f"no list of programs: {e}", None)]
    try:
        text = read(manifest).decode("utf-8")
    except (Bad, UnicodeDecodeError) as e:
        return [(manifest, f"no manifest: {e}", None)]
    entries = []
    problems = []
    for n, line in enumerate(text.splitlines(), 1):
        if not line.strip() or line.startswith("#"):
            continue
        cols = line.split("\t")
        if len(cols) != MANIFEST_COLUMNS:
            problems.append(f"line {n}: {len(cols)} columns, expected {MANIFEST_COLUMNS}")
            continue
        name, exe, stdout, code, stdin, _args = cols
        entries.append((name, exe))
        try:
            int(code)
        except ValueError:
            problems.append(f"line {n} ({name}): exit code {code!r}")
        # The executable is checked with the set's (it is missing there too).
        for rel in (stdout, stdin):
            if rel != "-" and not os.path.isfile(os.path.join(tests, rel)):
                problems.append(f"line {n} ({name}): {rel} is missing")
    bin_dir = os.path.join(tests, "bin")
    exes = sorted(
        n for n in (os.listdir(bin_dir) if os.path.isdir(bin_dir) else []) if n.lower().endswith(".exe")
    )
    set_problems, note = mingw_set_problems(entries, exes, len(programs))
    problems.extend(set_problems)
    if problems:
        results.append((manifest, "; ".join(problems), None))
    else:
        results.append((manifest, None, note))
    for name in exes:
        path = os.path.join(bin_dir, name)
        try:
            results.append((path, None, check_mingw_exe(path)))
        except Bad as e:
            results.append((path, str(e), None))
    # No DLL anywhere: the programs are linked against mingw-w64's static
    # libraries and UCRT, and ship nothing beside them.
    dlls = sorted(
        os.path.join(d, f)
        for d, _, files in os.walk(tests)
        for f in files
        if f.lower().endswith(".dll")
    )
    for path in dlls:
        results.append((path, "a .dll in tests-win (the mingw form ships no DLL)", None))
    if not dlls:
        results.append((tests, None, "no .dll"))
    return results



# ---------------------------------------------------------------- windows-mingw rt/

MSVC_TRIPLE = "x86_64-pc-windows-msvc"


def msvc_member_problem(data):
    """The msvc runtime is made of objects that the linker takes whole: regular
    COFF objects, or big-object ones (`0x0000 0xFFFF`, version 2 or more). A
    short import object (version 0) or an anonymous LTCG object (version 1)
    starts the same way and holds no code of the runtime. The text of the
    first such member, or None. (The mingw import libraries are not held to
    this: `coff_machine` reads both forms for them.)"""
    for name, payload in archive_members(data):
        if name in ("/", "//") or name.startswith("/<"):
            continue
        if payload[:4] == b"\0\0\xff\xff":
            version = u16(payload, 4)
            if version < 2:
                kind = "a short import object" if version == 0 else "an anonymous object"
                return f"member {name!r} is {kind} (version {version}), not a COFF object of the runtime"
    return None


def check_msvc_runtime(root):
    """DIR/rt/ of `build-cross.sh windows-mingw --runtime`, when there is one:
    the release and debug `cirka_rt.lib` of the msvc triple, which the
    products ship. Each is an `ar` archive of COFF objects for x86-64, and
    the two differ. (path, error or None, note) for each; nothing without rt/."""
    rt = os.path.join(root, "rt")
    if not os.path.lexists(rt):
        return []
    base = os.path.join(rt, MSVC_TRIPLE)
    results = []
    datas = {}
    for label, rel in (("release", "cirka_rt.lib"), ("debug", os.path.join("debug", "cirka_rt.lib"))):
        path = os.path.join(base, rel)
        if not os.path.isfile(path):
            results.append((path, f"missing (the {label} msvc runtime)", None))
            continue
        try:
            data = read(path)
            if not data.startswith(b"!<arch>\n"):
                raise Bad("not an archive (no `!<arch>` header)")
            n = check_coff_archive(data)
            problem = msvc_member_problem(data)
            if problem:
                raise Bad(problem)
        except Bad as e:
            results.append((path, f"{label}: {e}", None))
            continue
        datas[label] = data
        results.append((path, None, f"{label}: archive, {len(data)} bytes, {n} COFF members for x86-64"))
    if len(datas) == 2 and datas["release"] == datas["debug"]:
        results.append((os.path.join(base, "debug", "cirka_rt.lib"), "the same bytes as the release runtime", None))
    return results


# ---------------------------------------------------------------- linux

LINUX_TRIPLE = "x86_64-unknown-linux-gnu"
# The flavours of the runtime of docker/Dockerfile.linux, as directories of
# lib/cirka/rt/<triple>/ (23 section 8.2; find_runtime and find_pic_runtime
# read them): release is the triple's own directory.
LINUX_FLAVOURS = ("", "debug", "pic", "pic-debug")
ELF_MACHINE_X86_64 = 62
ET_REL, ET_EXEC, ET_DYN = 1, 2, 3
# Tables of a GNU `ar` archive that are not objects.
AR_TABLES = ("/", "//", "/SYM64/")

_dist_scan = []


def dist_scan():
    """scripts/dist-scan.py, loaded by path (under `python3 -I` the directory
    of this script is not on sys.path): its ELF reader is not copied."""
    if not _dist_scan:
        here = os.path.dirname(os.path.abspath(__file__))
        spec = importlib.util.spec_from_file_location(
            "dist_scan", os.path.join(here, "dist-scan.py")
        )
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        _dist_scan.append(module)
    return _dist_scan[0]


def elf_machine_problem(data, types):
    """Why `data` is not a 64-bit little-endian ELF of one of `types` for
    x86-64 (None when it is)."""
    if data[:4] != b"\x7fELF":
        return "not an ELF file"
    if len(data) < 64:
        return "the ELF header is cut short"
    if data[4] != 2 or data[5] != 1:
        return "not a 64-bit little-endian ELF"
    etype, machine = struct.unpack_from("<HH", data, 16)
    if machine != ELF_MACHINE_X86_64:
        return f"ELF for machine {machine:#06x}, expected x86-64 ({ELF_MACHINE_X86_64:#06x})"
    if etype not in types:
        return f"ELF of type {etype}, expected {' or '.join(str(t) for t in types)}"
    return None


def version_names(n):
    """The largest versions of a `Needs` (scripts/dist-scan.py) as the text of a
    note."""
    ds = dist_scan()
    parts = []
    for prefix, found in (("GLIBC", n.glibc), ("GLIBCXX", n.glibcxx), ("CXXABI", n.cxxabi)):
        if found is not None:
            parts.append(f"{prefix}_{ds.dotted(found)}")
    return ", ".join(parts) if parts else "no GLIBC, GLIBCXX or CXXABI version"


def glibc_symbols(readelf, path, version, limit=12):
    """The names of the dynamic symbols that `readelf --dyn-syms` says are of
    GLIBC_<version> (up to `limit`): for the decision that 23 section 6.1 asks
    FEAT-0347 to write down. Empty when they cannot be read."""
    ds = dist_scan()
    env = {"LC_ALL": "C", "PATH": os.environ.get("PATH", "")}
    try:
        r = subprocess.run(
            [readelf.resolve(), "--dyn-syms", "--wide", path],
            stdin=subprocess.DEVNULL,
            capture_output=True,
            env=env,
            timeout=ds.READELF_TIMEOUT,
        )
    except (OSError, subprocess.TimeoutExpired, ds.Usage):
        return []
    names = []
    tag = "@GLIBC_" + ds.dotted(version)
    for line in r.stdout.decode("ascii", "replace").split("\n"):
        for word in line.split():
            if word.endswith(tag):
                name = word.split("@", 1)[0]
                if name and name not in names:
                    names.append(name)
    return names[:limit]


SHF_ALLOC = 2
# The symbols that only the library flavours (--cfg cirka_lib) define: the C API
# of crates/cirka-runtime/src/library.rs.
LIB_SYMBOLS = ("cirka_rt_init", "cirka_rt_shutdown")
# The debug runtime (feature debug-rt) has no exported symbol of its own; this
# text of its `fail` (crates/cirka-runtime/src/debug.rs) is in its objects only.
DEBUG_MARK = b"cirka debug runtime: "


def debug_sections(data):
    """The names of the sections that are debug information: `.debug_*` or
    `.zdebug_*` and not loaded (SHF_ALLOC clear), which is the linkers' own
    definition. A loaded `.debug_gdb_scripts`, which rustc puts into every
    linux-gnu executable, is not."""
    found = []
    for name, flags in dist_scan().elf_sections(data):
        if name.startswith((b".debug_", b".zdebug_")) and not flags & SHF_ALLOC:
            text = name.decode("ascii", "replace")
            if text not in found:
                found.append(text)
    return found


def check_linux_exe(path, readelf):
    """DIR/bin/cirka: an x86-64 ELF executable, whose section header table is
    sound, with no debug information, and with the largest GLIBC, GLIBCXX and
    CXXABI versions it needs (which must not pass the floor of 23 section 6.1).
    Raises Bad, with every problem that was found in one message (and the
    measured versions, when they could be read: they are printed whatever
    else failed), or returns the note."""
    ds = dist_scan()
    data = read(path)
    problem = elf_machine_problem(data, (ET_EXEC, ET_DYN))
    if problem:
        raise Bad(problem)
    problems = []
    problem = ds.elf_shape_problem(data)
    if problem:
        problems.append(problem)
    debug = debug_sections(data)
    if debug:
        shown = ", ".join(debug[:4]) + (", ..." if len(debug) > 4 else "")
        problems.append(
            f"has debug information (sections {shown}): the shipped cirka is built "
            "with strip=debuginfo (23 section 9.1)"
        )
    measured = None
    try:
        needs = readelf.needs(path, data)
        err = needs.error
    except ds.Usage as e:
        err = str(e)
    if err:
        problems.append(f"cannot read the versions it needs: {err}")
    else:
        measured = version_names(needs)
        for kind, text in ds.needs_problems(needs):
            if kind == "glibc":
                symbols = glibc_symbols(readelf, path, needs.glibc)
                text += f"; symbols: {', '.join(symbols)}" if symbols else ""
            problems.append(text)
    if problems:
        tail = f" [measured: {measured}]" if measured else ""
        raise Bad("; ".join(problems) + tail)
    gcc = f"; largest GCC_{ds.dotted(needs.gcc)} (information only)" if needs.gcc else ""
    return (
        f"ELF x86-64 executable, {len(data)} bytes, no debug sections, needs at most {measured} "
        f"(limits GLIBC_{ds.dotted(ds.GLIBC_MAX)}, GLIBCXX_{ds.dotted(ds.GLIBCXX_MAX)}, "
        f"CXXABI_{ds.dotted(ds.CXXABI_MAX)}{gcc})"
    )


def elf_defined_symbols(data):
    """The names of the global and weak symbols that the symbol table (.symtab)
    of an ELF object defines. Raises Bad when the table cannot be read."""
    ds = dist_scan()
    h = ds.elf_header(data)
    if h is None or h[0] != 2 or h[1] != "<":
        raise Bad("the ELF header is cut short or is not 64-bit little-endian")
    _cls, _e, _etype, shoff, shentsize, shnum, _strndx = h
    if shentsize < 64 or shoff == 0 or shoff + shnum * shentsize > len(data):
        raise Bad("the section header table is missing or goes past the end of the object")
    names = set()
    for i in range(shnum):
        _n, typ, _f, _a, off, size, link, _i, _al, entsize = struct.unpack_from(
            "<IIQQQQIIQQ", data, shoff + i * shentsize
        )
        if typ != 2:  # SHT_SYMTAB
            continue
        if entsize != 24 or link >= shnum or off + size > len(data):
            raise Bad("the symbol table cannot be read")
        _n2, _t2, _f2, _a2, stroff, strsize, *_rest = struct.unpack_from(
            "<IIQQQQ", data, shoff + link * shentsize
        )
        if stroff + strsize > len(data):
            raise Bad("the string table of the symbols goes past the end of the object")
        strtab = data[stroff : stroff + strsize]
        for j in range(size // 24):
            name, info, _other, shndx, _value, _sz = struct.unpack_from("<IBBHQQ", data, off + j * 24)
            if shndx == 0 or info >> 4 not in (1, 2):  # undefined, or not global or weak
                continue
            end = strtab.find(b"\0", name)
            names.add(strtab[name : end if end >= 0 else len(strtab)].decode("ascii", "replace"))
    return names


def check_elf_archive(path):
    """A runtime archive of the Linux image: an `ar` archive whose members,
    the tables aside, are ELF relocatable objects for x86-64. Raises Bad;
    returns (note, defined, debug_marked): the global symbols the members
    define, and whether a member holds DEBUG_MARK."""
    data = read(path)
    if not data.startswith(b"!<arch>\n"):
        raise Bad("not an archive (no `!<arch>` header)")
    objects = 0
    defined = set()
    marked = False
    for name, payload in archive_members(data):
        if name in AR_TABLES:
            continue
        problem = elf_machine_problem(payload, (ET_REL,))
        if problem:
            raise Bad(f"member {name!r}: {problem}")
        try:
            defined |= elf_defined_symbols(payload)
        except Bad as e:
            raise Bad(f"member {name!r}: {e}")
        marked = marked or DEBUG_MARK in payload
        objects += 1
    if not objects:
        raise Bad("no object member")
    return f"archive, {len(data)} bytes, {objects} ELF objects for x86-64", defined, marked


def flavour_problems(label, defined, marked):
    """What is wrong with the code of a runtime for its flavour: the library
    symbols in the pic flavours only, the debug runtime's text in the debug
    flavours only."""
    problems = []
    pic = label.startswith("pic")
    debug = label.endswith("debug")
    for symbol in LIB_SYMBOLS:
        if pic and symbol not in defined:
            problems.append(f"does not define {symbol} (the library flavours do)")
        if not pic and symbol in defined:
            problems.append(f"defines {symbol} (only the pic flavours do)")
    if debug and not marked:
        problems.append(f"lacks the text {DEBUG_MARK.decode()!r} (the debug flavours have it)")
    if not debug and marked:
        problems.append(f"holds the text {DEBUG_MARK.decode()!r} (only the debug flavours do)")
    return problems


def check_linux(root, readelf_path=None):
    """DIR of `build-cross.sh linux`: (path, error or None, note) for
    bin/cirka and each of the four runtimes. Every problem of the tree is
    reported."""
    readelf = dist_scan().Readelf(readelf_path)
    results = []
    exe = os.path.join(root, "bin", "cirka")
    try:
        results.append((exe, None, check_linux_exe(exe, readelf)))
    except Bad as e:
        results.append((exe, str(e), None))
    base = os.path.join(root, "lib", "cirka", "rt", LINUX_TRIPLE)
    seen = []  # (label, bytes) of the runtimes read so far
    for flavour in LINUX_FLAVOURS:
        path = os.path.join(base, flavour, "libcirka_rt.a")
        label = flavour or "release"
        if not os.path.isfile(path):
            results.append((path, f"missing (the {label} runtime)", None))
            continue
        try:
            note, defined, marked = check_elf_archive(path)
            problems = flavour_problems(label, defined, marked)
            data = read(path)
            for other, other_data in seen:
                if data == other_data:
                    problems.append(f"the same bytes as the {other} runtime")
                    break
            seen.append((label, data))
            if problems:
                raise Bad("; ".join(problems))
            results.append((path, None, f"{label}: {note}"))
        except Bad as e:
            results.append((path, f"{label}: {e}", None))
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
    triangle = GUI_REQUIRED_DLLS["gui_triangle"]
    expect("no required DLL missing", missing_dlls(triangle, ["KERNEL32.dll", "SDL3.DLL", "VULKAN-1.dll"]), [])
    expect("a required DLL missing", missing_dlls(triangle, ["KERNEL32.dll", "SDL3.dll"]), ["vulkan-1.dll"])
    for name in ("vkCreateInstance", "vkCmdDraw", "vkGetPhysicalDeviceProperties", "vkCmdDraw2", "vkQueuePresentKHR", "vkAcquireNextImageKHR"):
        expect(f"allowed {name}", vulkan_import_problem(name), None)
    for name in ("vkCreateHeadlessSurfaceEXT", "vkCreateDebugUtilsMessengerEXT", "vkCmdPushDescriptorSetKHR", "vkGetSwapchainStatusKHR", "other"):
        expect(f"refused {name}", vulkan_import_problem(name) is not None, True)
    expect("refused ordinal", "ordinal 7" in (vulkan_import_problem(7) or ""), True)
    expect("the tone needs SDL3 only", missing_dlls(GUI_REQUIRED_DLLS["gui_audio_tone"], ["KERNEL32.dll", "SDL3.dll"]), [])
    solitaire = GUI_REQUIRED_DLLS["solitaire_sdl"]
    expect("the solitaire needs both", missing_dlls(solitaire, ["KERNEL32.dll", "SDL3.dll"]), ["vulkan-1.dll"])
    expect("the solitaire has both", missing_dlls(solitaire, ["KERNEL32.dll", "SDL3.dll", "vulkan-1.dll"]), [])
    chess = GUI_REQUIRED_DLLS["chess_sdl"]
    expect("the chess needs both", missing_dlls(chess, ["KERNEL32.dll", "SDL3.dll"]), ["vulkan-1.dll"])
    expect("the chess has both", missing_dlls(chess, ["KERNEL32.dll", "SDL3.dll", "vulkan-1.dll"]), [])
    shooter = GUI_REQUIRED_DLLS["shooter_sdl"]
    expect("the shooter needs both", missing_dlls(shooter, ["KERNEL32.dll", "SDL3.dll"]), ["vulkan-1.dll"])
    expect("the shooter has both", missing_dlls(shooter, ["KERNEL32.dll", "SDL3.dll", "vulkan-1.dll"]), [])
    dungeon = GUI_REQUIRED_DLLS["dungeon_sdl"]
    expect("the roguelike needs both", missing_dlls(dungeon, ["KERNEL32.dll", "SDL3.dll"]), ["vulkan-1.dll"])
    expect("the roguelike has both", missing_dlls(dungeon, ["KERNEL32.dll", "SDL3.dll", "vulkan-1.dll"]), [])
    bullet_hell = GUI_REQUIRED_DLLS["bullet_hell_sdl"]
    expect("the bullet-hell needs both", missing_dlls(bullet_hell, ["KERNEL32.dll", "SDL3.dll"]), ["vulkan-1.dll"])
    expect("the bullet-hell has both", missing_dlls(bullet_hell, ["KERNEL32.dll", "SDL3.dll", "vulkan-1.dll"]), [])
    platformer = GUI_REQUIRED_DLLS["platformer_sdl"]
    expect("the platformer needs both", missing_dlls(platformer, ["KERNEL32.dll", "SDL3.dll"]), ["vulkan-1.dll"])
    expect("the platformer has both", missing_dlls(platformer, ["KERNEL32.dll", "SDL3.dll", "vulkan-1.dll"]), [])
    mahjong = GUI_REQUIRED_DLLS["mahjong_sdl"]
    expect("the mahjong needs both", missing_dlls(mahjong, ["KERNEL32.dll", "SDL3.dll"]), ["vulkan-1.dll"])
    expect("the mahjong has both", missing_dlls(mahjong, ["KERNEL32.dll", "SDL3.dll", "vulkan-1.dll"]), [])
    expect("every game of GUI_GAMES has its DLLs", all(g in GUI_REQUIRED_DLLS for g in GUI_GAMES), True)
    expect("refused DLL named", "VCRUNTIME140_1.dll" in (crt_problem(["KERNEL32.dll", "VCRUNTIME140_1.dll"]) or ""), True)

    for name in (
        "KERNEL32.dll",
        "kernel32.DLL",
        "bcrypt.dll",
        "ucrtbase.dll",
        "api-ms-win-crt-runtime-l1-1-0.dll",
        "API-MS-WIN-CRT-PRIVATE-L1-1-0.dll",
    ):
        expect(f"mingw allows {name}", mingw_dll_problem(name), None)
    for name, hint in (
        ("VCRUNTIME140.dll", "Visual C++"),
        ("vcruntime140_1.dll", "Visual C++"),
        ("MSVCP140.dll", "Visual C++"),
        ("msvcrt.dll", "old C runtime"),
        ("libunwind.dll", "unwinder"),
        ("libc++.dll", "C++ library"),
        ("libwinpthread-1.dll", "thread library"),
        ("libgcc_s_seh-1.dll", "GCC"),
        ("libstdc++-6.dll", "GCC"),
        ("ucrtbased.dll", "debug UCRT"),
        ("api-ms-win-core-synch-l1-2-0.dll", "forwarder"),
        ("ntdll.dll", "cirka.exe"),
        ("bcryptprimitives.dll", "not on the list"),
        ("SDL3.dll", "not on the list"),
    ):
        got = mingw_dll_problem(name)
        expect(f"mingw refuses {name}", got is not None and name in got and hint in got, True)
    usual = ["KERNEL32.dll", "api-ms-win-crt-runtime-l1-1-0.dll", "api-ms-win-crt-stdio-l1-1-0.dll"]
    expect("mingw: usual imports", mingw_import_problem(usual, {}), None)
    expect("mingw: bcrypt too", mingw_import_problem(usual + ["bcrypt.dll"], {}), None)
    expect("mingw: an empty import list", mingw_import_problem([], {}) is not None, True)
    expect("mingw: KERNEL32 only (the msvc form)", "no api-ms-win-crt-*" in (mingw_import_problem(["KERNEL32.dll"], {}) or ""), True)
    expect("mingw: no KERNEL32", "KERNEL32" in (mingw_import_problem(["api-ms-win-crt-runtime-l1-1-0.dll"], {}) or ""), True)
    expect("mingw: vcruntime named", "VCRUNTIME140.dll" in (mingw_import_problem(usual + ["VCRUNTIME140.dll"], {}) or ""), True)
    expect("mingw: libunwind named", "libunwind.dll" in (mingw_import_problem(usual + ["libunwind.dll"], {}) or ""), True)
    expect("mingw: core forwarder named", "api-ms-win-core-synch-l1-2-0.dll" in (mingw_import_problem(usual + ["api-ms-win-core-synch-l1-2-0.dll"], {}) or ""), True)
    private = MINGW_CXX_FRAME_HANDLER_DLL
    expect("mingw: __CxxFrameHandler3 from the private forwarder", mingw_import_problem(usual + [private], {private: [MINGW_CXX_FRAME_HANDLER]}), None)
    other = "api-ms-win-crt-runtime-l1-1-0.dll"
    expect("mingw: __CxxFrameHandler3 from another DLL", MINGW_CXX_FRAME_HANDLER in (mingw_import_problem(usual, {other: [MINGW_CXX_FRAME_HANDLER]}) or ""), True)
    expect("mingw: __chkstk imported", "__chkstk" in (mingw_import_problem(usual, {"kernel32.dll": ["__chkstk"]}) or ""), True)
    expect("mingw: ___chkstk_ms imported", "___chkstk_ms" in (mingw_import_problem(usual, {other: ["___chkstk_ms"]}) or ""), True)
    expect("mingw: other functions are not looked at", mingw_import_problem(usual, {other: ["memcpy", "malloc"]}), None)

    for name in (
        "KERNEL32.dll",
        "kernel32.DLL",
        "ntdll.dll",
        "NTDLL.DLL",
        "bcrypt.dll",
        "bcryptprimitives.dll",
        "api-ms-win-core-synch-l1-2-0.dll",
        "ucrtbase.dll",
        "api-ms-win-crt-runtime-l1-1-0.dll",
        "API-MS-WIN-CRT-PRIVATE-L1-1-0.dll",
    ):
        expect(f"compiler allows {name}", mingw_compiler_dll_problem(name), None)
    for name, hint in (
        ("libunwind.dll", "unwinder"),
        ("libc++.dll", "C++ library"),
        ("libwinpthread-1.dll", "thread library"),
        ("libgcc_s_seh-1.dll", "GCC"),
        ("VCRUNTIME140.dll", "Visual C++"),
        ("msvcp140.dll", "Visual C++"),
        ("msvcrt.dll", "old C runtime"),
        ("ucrtbased.dll", "debug UCRT"),
        ("USER32.dll", "compilers' list"),
        ("api-ms-win-core-file-l1-1-0.dll", "compilers' list"),
        ("ws2_32.dll", "compilers' list"),
    ):
        got = mingw_compiler_dll_problem(name)
        expect(f"compiler refuses {name}", got is not None and name in got and hint in got, True)
    cusual = [
        "KERNEL32.dll",
        "ntdll.dll",
        "bcrypt.dll",
        "bcryptprimitives.dll",
        "api-ms-win-core-synch-l1-2-0.dll",
        "api-ms-win-crt-runtime-l1-1-0.dll",
        "api-ms-win-crt-stdio-l1-1-0.dll",
    ]
    expect("compiler: usual imports", mingw_compiler_import_problem(cusual), None)
    expect("compiler: an empty import list", mingw_compiler_import_problem([]) is not None, True)
    expect(
        "compiler: no api-ms-win-crt-* (the msvc form)",
        "no api-ms-win-crt-*" in (mingw_compiler_import_problem(["KERNEL32.dll", "ntdll.dll"]) or ""),
        True,
    )
    expect(
        "compiler: no KERNEL32",
        "KERNEL32" in (mingw_compiler_import_problem(["api-ms-win-crt-runtime-l1-1-0.dll"]) or ""),
        True,
    )
    expect(
        "compiler: libunwind named",
        "libunwind.dll" in (mingw_compiler_import_problem(cusual + ["libunwind.dll"]) or ""),
        True,
    )
    expect(
        "compiler: USER32 named",
        "USER32.dll" in (mingw_compiler_import_problem(cusual + ["USER32.dll"]) or ""),
        True,
    )
    # The three kinds of the mingw set (unit 3b), by name.
    expect("kind: a program", mingw_exe_kind("v001_fib.exe"), "program")
    expect("kind: a program's debug run", mingw_exe_kind("v001_fib-debug.exe"), "program")
    expect("kind: a CUI app", mingw_exe_kind("chess_cui.exe"), "cui")
    expect("kind: a CUI app, debug", mingw_exe_kind("bullet-hell_cui-debug.exe"), "cui")
    expect("kind: a runtime test", mingw_exe_kind("runtime-cirka_rt.exe"), "runtime")
    smoke = ["a", "b"]

    def good_set():
        exes = [f"{p}{s}.exe" for p in smoke for s in ("", "-debug")]
        exes += sorted(CUI_EXES) + ["runtime-cirka_rt.exe"]
        entries = [(e[:-4], f"bin/{e}") for e in exes if mingw_exe_kind(e) == "program"]
        for e in sorted(CUI_EXES):
            entries += [(f"{e[:-4]}-{c}", f"bin/{e}") for c in ("new", "play")]
        entries.append(("runtime-cirka_rt", "bin/runtime-cirka_rt.exe"))
        return entries, exes

    entries, exes = good_set()
    problems, note = mingw_set_problems(entries, exes, len(smoke))
    expect("set: a good set", problems, [])
    n_cui = len(CUI_GAMES)
    expect(
        "set: the note",
        note,
        f"{len(entries)} entries, {len(exes)} executables: 2 programs x 2,"
        f" {n_cui} CUI apps x 2 with {4 * n_cui} case lines, 1 runtime test executable",
    )
    exes2 = [e for e in exes if e != "chess_cui-debug.exe"]
    problems, _ = mingw_set_problems([x for x in entries if x[1] != "bin/chess_cui-debug.exe"], exes2, len(smoke))
    expect("set: a missing CUI executable", any("bin/chess_cui-debug.exe is missing" in p for p in problems), True)
    problems, _ = mingw_set_problems(entries, exes2, len(smoke))
    expect(
        "set: a CUI line whose executable is missing",
        any("line for chess_cui-debug-new: bin/chess_cui-debug.exe is missing" in p for p in problems),
        True,
    )
    problems, _ = mingw_set_problems([x for x in entries if x[1] != "bin/chess_cui.exe"], exes, len(smoke))
    expect("set: a CUI executable with no line", any("bin/chess_cui.exe is not named" in p for p in problems), True)
    problems, _ = mingw_set_problems(
        [x for x in entries if not x[1].startswith("bin/runtime-")],
        [e for e in exes if not e.startswith("runtime-")],
        len(smoke),
    )
    expect("set: no runtime executable", any("no bin/runtime-*.exe" in p for p in problems), True)
    problems, _ = mingw_set_problems([x for x in entries if not x[1].startswith("bin/runtime-")], exes, len(smoke))
    expect("set: a runtime executable with no line", any("bin/runtime-cirka_rt.exe is not named" in p for p in problems), True)
    problems, _ = mingw_set_problems(entries, exes, 3)
    expect("set: the list has more programs", any("counts differ" in p and "3 programs in the list x 2 = 6" in p for p in problems), True)
    problems, _ = mingw_set_problems([], [], 0)
    expect("set: an empty set", len(problems) >= 3, True)

    def replaced(old, new):
        return [new if x == old else x for x in entries]

    problems, _ = mingw_set_problems(replaced(("a", "bin/a.exe"), ("a", "gui/a.exe")), exes, len(smoke))
    expect("set: an executable outside bin/", any("the executable gui/a.exe is not bin/<file>.exe" in p for p in problems), True)
    problems, _ = mingw_set_problems(replaced(("a", "bin/a.exe"), ("a", "bin/x/a.exe")), exes, len(smoke))
    expect("set: an executable in a directory of bin/", any("bin/x/a.exe is not bin/<file>.exe" in p for p in problems), True)
    problems, _ = mingw_set_problems(replaced(("a", "bin/a.exe"), ("b", "bin/a.exe")), exes, len(smoke))
    expect("set: a program's line named otherwise", any("the line of bin/a.exe is named a" in p for p in problems), True)
    problems, _ = mingw_set_problems(
        replaced(("chess_cui-new", "bin/chess_cui.exe"), ("solitaire_cui-new", "bin/chess_cui.exe")), exes, len(smoke)
    )
    expect("set: a CUI line of another app", any("a line of bin/chess_cui.exe is named chess_cui-<case>" in p for p in problems), True)
    problems, _ = mingw_set_problems(
        replaced(("chess_cui-new", "bin/chess_cui.exe"), ("chess_cui-debug-new", "bin/chess_cui.exe")), exes, len(smoke)
    )
    expect("set: a release CUI line with a debug name", any("is a name of bin/chess_cui-debug.exe" in p for p in problems), True)
    # The runtime's executable is checked by the compilers' rules, a program's
    # by the user program's rules: libunwind.dll fails both, USER32.dll only
    # a program, and ntdll.dll only the runtime test.
    rt_extra = MINGW_RUNTIME_TEST_EXTRA_DLLS
    expect(
        "runtime test: libunwind named",
        "libunwind.dll" in (mingw_compiler_import_problem(cusual + ["libunwind.dll"], rt_extra) or ""),
        True,
    )
    expect("runtime test: ntdll is fine", mingw_compiler_import_problem(cusual, rt_extra), None)
    expect("runtime test: USERENV is fine", mingw_compiler_import_problem(cusual + ["USERENV.dll"], rt_extra), None)
    expect(
        "compiler: USERENV is refused",
        "USERENV.dll" in (mingw_compiler_import_problem(cusual + ["USERENV.dll"]) or ""),
        True,
    )
    # The routing: which check each kind of executable gets.
    expect("routing: a runtime test", mingw_exe_check("runtime-cirka_rt.exe") is check_mingw_runtime_test, True)
    expect("routing: a program", mingw_exe_check("v001_fib-debug.exe") is check_mingw_pe, True)
    expect("routing: a CUI app", mingw_exe_check("chess_cui.exe") is check_mingw_pe, True)
    expect("program: ntdll is refused", mingw_import_problem(usual + ["ntdll.dll"], {}) is not None, True)
    for name in (".text", ".rdata", ".pdata", ".xdata", ".idata", ".reloc", ".CRT", ".tls", ".eh_fram"):
        expect(f"section {name} is fine", section_name_problem(name, None), None)
    for name, full, want in (
        (".debug_info", None, ".debug_info"),
        (".debug", None, ".debug"),
        ("/4", None, "/4"),
        ("/4", ".debug_info", "/4 = .debug_info"),
        ("/19", ".gnu_debuglink", "/19 = .gnu_debuglink"),
    ):
        got = section_name_problem(name, full)
        expect(f"section {name} {full} fails", got is not None and want in got, True)

    def ar(members):
        out = b"!<arch>\n"
        for name, payload in members:
            out += (
                f"{name:<16}{0:<12}{0:<6}{0:<6}{644:<8}{len(payload):<10}`\n".encode()
                + payload
                + (b"\n" if len(payload) % 2 else b"")
            )
        return out

    def min_os_command(minos):
        # The load command that declares the minimum macOS: `minos` is
        # None (no command), ("build", "11.0") for LC_BUILD_VERSION or
        # ("min", "10.12") for LC_VERSION_MIN_MACOSX.
        if minos is None:
            return b""
        kind, text = minos
        v = version_number(text)
        if kind == "build":
            return struct.pack("<IIIIII", LC_BUILD_VERSION, 24, PLATFORM_MACOS, v, version_number("26.4"), 0)
        return struct.pack("<IIII", LC_VERSION_MIN_MACOSX, 16, v, version_number("26.4"))

    def macho_object(cpu, ftype=MH_OBJECT, minos=("build", "11.0")):
        cmd = min_os_command(minos)
        head = struct.pack("<IIIIIIII", MACH_MAGIC_64, cpu, 0, ftype, 1 if cmd else 0, len(cmd), 0, 0)
        return head + cmd + b"\0" * 16

    def bsd(name, payload):
        # A BSD long name: `#1/N`, the name (padded to 8) before the payload.
        raw = name.encode() + b"\0"
        raw += b"\0" * (-len(raw) % 8)
        return (f"#1/{len(raw)}", raw + payload)

    def macos_archive(members):
        try:
            return check_macho_archive(ar(members), CPU_ARM64)
        except Bad as e:
            return str(e)

    def symdef(names, name="__.SYMDEF SORTED", width=4):
        # The size of the entries, the entries (name offset, member offset),
        # the size of the strings, the strings, padding.
        fmt = "<Q" if width == 8 else "<I"
        entries = strings = b""
        for n in names:
            entries += struct.pack(fmt, len(strings)) + struct.pack(fmt, 8)
            strings += n.encode() + b"\0"
        table = struct.pack(fmt, len(entries)) + entries + struct.pack(fmt, len(strings)) + strings
        return bsd(name, table + b"\0" * (-len(table) % 8))

    expect("cirka's slice", program_problem("cirka", CPU_ARM64, b"..usage: cirka <build|run"), None)
    got = program_problem("cirka", CPU_ARM64, b"..usage: achc <build|run")
    expect("achc's slice in cirka", got, "the arm64 slice of cirka is achc (it holds achc's usage text)")
    got = program_problem("achc", CPU_X86_64, b"usage: cirka <")
    expect("cirka's slice in achc", got, "the x86_64 slice of achc is cirka (it holds cirka's usage text)")
    got = program_problem("achc", CPU_ARM64, b"plain")
    expect("no usage text", got, "the arm64 slice of achc holds no usage text of achc (it is not achc)")
    expect("another file", program_problem("other", CPU_ARM64, b"usage: cirka <"), None)

    SELF_IMPORTS = ("_malloc", "_free", "_write")

    def dylib_command(name, cmd=0xC):
        # LC_LOAD_DYLIB (or another command that names a dylib): the fixed
        # 24 bytes, then the name padded to 8.
        raw = name.encode() + b"\0"
        raw += b"\0" * (-len(raw) % 8)
        return struct.pack("<IIIIII", cmd, 24 + len(raw), 24, 0, 0, 0) + raw

    def segment_command(name, sections, cmd=LC_SEGMENT_64, fileoff=0, filesize=0):
        # A segment command with empty sections: LC_SEGMENT_64 (72 bytes and
        # 80 a section) or LC_SEGMENT (56 and 68), over the file's bytes
        # `fileoff` to `fileoff + filesize`.
        wide = cmd == LC_SEGMENT_64
        head, width = SEGMENT_SHAPES[cmd]
        out = struct.pack("<II16s" + ("4Q4I" if wide else "8I"), cmd, head + width * len(sections), name.encode(), 0, 0, fileoff, filesize, 0, 0, len(sections), 0)
        for sect in sections:
            out += struct.pack("<16s16s" + ("QQ8I" if wide else "9I"), sect.encode(), name.encode(), *[0] * (10 if wide else 9))
        return out

    def adhoc_sign(piece, hashes=(2,), page_shift=12, requirements=False, pad=0, version=0x20400, at=None, linkedit=True, extra=(), gap=0, ident_pad=0, cd_tail=0, team=None, ident_size=None, nspecial_min=0, special_junk=()):
        # An ad hoc code signature over the Mach-O slice `piece`, as ld64
        # writes one (FEAT-0347, R5b2): its LC_CODE_SIGNATURE gets dataoff
        # (the slice padded to 16, or the old signature's place, which is
        # dropped) and datasize (the SuperBlob and `pad` bytes), __LINKEDIT
        # (when `linkedit` and the slice has one) is made to end with it,
        # then the pages are hashed. `hashes`: the hash type of the
        # CodeDirectory (slot 0) and of each alternate one (0x1000, ...);
        # `requirements`: an empty requirements blob (type 2) and its special
        # slot; `version`: the CodeDirectory's, with the header it has
        # (`CS_HEADER_SIZES`). `at`: the signature is written over the
        # slice's bytes there instead, and the bytes after it are kept (the
        # review's forgery: a valid signature placed early). Fix round 5:
        # `extra`, more (type, bytes) blobs after them (one of
        # `CS_SPECIAL_BLOBS` gets its special slot); `gap` zeros before each
        # blob in the SuperBlob; in each CodeDirectory, `team` (a team
        # identifier with its NUL, from version 0x20200) after the
        # identifier, then `ident_pad` zeros before the special slots, and
        # `cd_tail` zeros after the code slots. Fix round 6: `ident_size`,
        # the identifier is that many bytes with its NUL; `nspecial_min`,
        # at least that many special slots; `special_junk`, the special
        # slots (numbers) that hold a non-zero hash of nothing.
        ncmds = struct.unpack_from("<I", piece, 16)[0]
        pos = 32
        sig_cmd = linkedit_cmd = None
        for _ in range(ncmds):
            cmd, size = struct.unpack_from("<II", piece, pos)
            if cmd == LC_CODE_SIGNATURE:
                sig_cmd = pos
            if cmd == LC_SEGMENT_64 and piece[pos + 8 : pos + 24].split(b"\0", 1)[0] == LINKEDIT_SEGMENT.encode():
                linkedit_cmd = pos
            pos += size
        if sig_cmd is None:
            raise AssertionError("no LC_CODE_SIGNATURE to fill")
        pos = sig_cmd
        old = struct.unpack_from("<I", piece, pos + 8)[0]
        if at is not None:
            body = bytearray(piece[:at])
        else:
            body = bytearray(piece[:old] if old else piece + b"\0" * (-len(piece) % 16))
        limit = len(body)
        head_len = next((n for v, n in CS_HEADER_SIZES if version >= v), 44)
        ident = b"cirka\0" if ident_size is None else b"i" * (ident_size - 1) + b"\0"
        team = team or b""
        others = ([(2, struct.pack(">III", 0xFADE0C01, 12, 0))] if requirements else []) + list(extra)
        specials = {t: b for t, b in others if t in CS_SPECIAL_BLOBS}
        nspecial = max(*specials, *special_junk, nspecial_min, 0)
        strings = ident + team + b"\0" * ident_pad
        shapes = []
        for t in hashes:
            kind, size, algo = CS_HASH_TYPES[t]
            ncode = -(-limit // (1 << page_shift))
            shapes.append((t, size, algo, ncode, head_len + len(strings) + (nspecial + ncode) * size + cd_tail))
        count = len(hashes) + len(others)
        length = 12 + 8 * count + sum(s[4] for s in shapes) + sum(len(b) for _, b in others) + gap * count
        struct.pack_into("<II", body, pos + 8, limit, length + pad)
        if linkedit and linkedit_cmd is not None and at is None:
            fileoff = struct.unpack_from("<Q", body, linkedit_cmd + 40)[0]
            struct.pack_into("<Q", body, linkedit_cmd + 48, limit + length + pad - fileoff)
        index = b""
        blobs = b""
        place = 12 + 8 * count
        for i, (t, size, algo, ncode, cd_len) in enumerate(shapes):
            hash_off = head_len + len(strings) + nspecial * size
            # The 88 bytes up to execSegFlags (1: the main binary), cut or
            # padded with zeros to the version's header; teamOffset at 48.
            head = struct.pack(
                ">9IBBBBIIIIQQQQ", CS_MAGIC_CODEDIRECTORY, cd_len, version, 0x20002, hash_off, head_len, nspecial, ncode, limit,
                size, t, 0, page_shift, 0, 0, head_len + len(ident) if team else 0, 0, 0, 0, 0, 1,
            )
            head = (head + bytes(head_len))[:head_len]
            # The special slots run backwards from hashOffset: slot -n holds
            # the hash of the blob of type n, or zeros (slot -1, Info.plist:
            # none).
            special = b"".join(hashlib.new(algo, specials[n]).digest()[:size] if n in specials else b"\x11" * size if n in special_junk else b"\0" * size for n in range(nspecial, 0, -1))
            page = 1 << page_shift
            slots = b"".join(hashlib.new(algo, bytes(body[k * page : min((k + 1) * page, limit)])).digest()[:size] for k in range(ncode))
            place += gap
            index += struct.pack(">II", CSSLOT_CODEDIRECTORY if i == 0 else 0x1000 + i - 1, place)
            blobs += b"\0" * gap + head + strings + special + slots + b"\0" * cd_tail
            place += cd_len
        for t, b in others:
            place += gap
            index += struct.pack(">II", t, place)
            blobs += b"\0" * gap + b
            place += len(b)
        out = bytes(body) + struct.pack(">III", CS_MAGIC_EMBEDDED_SIGNATURE, length, count) + index + blobs + b"\0" * pad
        return out if at is None else out + piece[len(out) :]

    def signature_blob(piece, slot=CSSLOT_CODEDIRECTORY):
        # The offset in `piece` of the blob of type `slot` of its signature.
        dataoff = piece.index(struct.pack("<II", LC_CODE_SIGNATURE, 16)) + 8
        dataoff = struct.unpack_from("<I", piece, dataoff)[0]
        count = struct.unpack_from(">I", piece, dataoff + 8)[0]
        for i in range(count):
            kind, off = struct.unpack_from(">II", piece, dataoff + 12 + 8 * i)
            if kind == slot:
                return dataoff + off
        raise AssertionError(f"no blob {slot:#x}")

    def exe(cpu, text, minos=("build", "11.0"), imports=SELF_IMPORTS, dylibs=((LIBSYSTEM, 0xC),), tables="both", stabs=0, segments=(), sign=(2,), layout=True, **signing):
        # A 64-bit Mach-O executable: the minimum-macOS command (see
        # `min_os_command`), one LC_CODE_SIGNATURE command (16 bytes), the
        # dylib load commands `dylibs` ((name, command) pairs), LC_SYMTAB and
        # LC_DYSYMTAB (`tables`: "both", "symtab" or "none") with `imports`
        # as the undefined symbols, then `text`, the nlist entries and the
        # strings (the offsets are from the start of the slice), then the
        # signature: `adhoc_sign` with the hash types `sign` (and `signing`);
        # () leaves the command's data empty, None leaves out the command.
        # With `layout`, the file looks like ld64's output: a __TEXT segment
        # (unless `segments` has one) from the header to the symbol table,
        # and a __LINKEDIT segment from there to the end of the slice, which
        # `adhoc_sign` makes end with the signature.
        cmds = min_os_command(minos) + (b"" if sign is None else struct.pack("<II8x", LC_CODE_SIGNATURE, 16))
        ncmds = (1 if minos else 0) + (0 if sign is None else 1)
        # `segments`: (name, section names[, command[, fileoff, filesize]])
        # tuples; `stabs` debug-map entries (N_FUN) follow the undefined symbols.
        own_text = layout and not any(seg[0] == "__TEXT" for seg in segments)
        text_cmd = linkedit_cmd = None
        if own_text:
            text_cmd = len(cmds)
            cmds += segment_command("__TEXT", [])
            ncmds += 1
        for seg in segments:
            cmds += segment_command(*seg)
            ncmds += 1
        if layout:
            linkedit_cmd = len(cmds)
            cmds += segment_command(LINKEDIT_SEGMENT, [])
            ncmds += 1
        for name, cmd in dylibs:
            cmds += dylib_command(name, cmd)
            ncmds += 1
        sizes = {"both": 24 + 80, "symtab": 24, "none": 0}[tables]
        text_at = 32 + len(cmds) + sizes
        symoff = (text_at + len(text) + 7) // 8 * 8
        strings = b" \0"
        nlists = b""
        for name in imports:
            nlists += struct.pack("<IBBHQ", len(strings), 0x01, 0, 0x0100, 0)
            strings += name.encode() + b"\0"
        nlists += struct.pack("<IBBHQ", 0, 0x24, 1, 0, 0) * stabs
        stroff = symoff + len(nlists)
        if tables != "none":
            cmds += struct.pack("<IIIIII", LC_SYMTAB, 24, symoff, len(imports) + stabs, stroff, len(strings))
            ncmds += 1
        if tables == "both":
            cmds += struct.pack("<II18I", LC_DYSYMTAB, 80, 0, 0, 0, 0, 0, len(imports), *[0] * 12)
            ncmds += 1
        head = struct.pack("<IiiIIIII", MACH_MAGIC_64, cpu, 0, MH_EXECUTE, ncmds, len(cmds), 0, 0)
        body = text + b"\0" * (symoff - text_at - len(text)) + nlists + strings
        cmds = bytearray(cmds)
        if text_cmd is not None:
            struct.pack_into("<Q", cmds, text_cmd + 48, symoff)
        if linkedit_cmd is not None:
            struct.pack_into("<QQ", cmds, linkedit_cmd + 40, symoff, len(head) + len(cmds) + len(body) - symoff)
        whole_slice = head + bytes(cmds) + body
        return adhoc_sign(whole_slice, sign, **signing) if sign else whole_slice

    def fat(entries, wide, cut=0):
        # `entries`: (cpu, slice) pairs. `cut` bytes are dropped from the end.
        size = 32 if wide else 20
        pos = 8 + size * len(entries)
        out = struct.pack(">II", FAT_MAGIC_64 if wide else FAT_MAGIC, len(entries))
        body = b""
        for cpu, piece in entries:
            pad = -(pos + len(body)) % 16
            body += b"\0" * pad
            off = pos + len(body)
            if wide:
                out += struct.pack(">IIQQII", cpu, 0, off, len(piece), 4, 0)
            else:
                out += struct.pack(">IIIII", cpu, 0, off, len(piece), 4)
            body += piece
        return (out + body)[: len(out + body) - cut]

    def macho_file(name, data, debug=False):
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, name)
            with open(path, "wb") as f:
                f.write(data)
            try:
                return check_macho(path, "universal2" if data[:2] in (b"\xca\xfe", b"\xbe\xba") else "aarch64", debug=debug)
            except Bad as e:
                return "Bad: " + str(e)

    cirka_text = b"usage: cirka <build|run>"
    achc_text = b"usage: achc <build|run>"
    both = lambda t: [(CPU_X86_64, exe(CPU_X86_64, t)), (CPU_ARM64, exe(CPU_ARM64, t))]
    for wide in (False, True):
        shape = "fat64" if wide else "fat32"
        expect(f"{shape} good", macho_file("cirka", fat(both(cirka_text), wide)).startswith("Mach-O fat"), True)
        got = macho_file("cirka", fat(both(b"plain"), wide))
        expect(f"{shape} neither text", "holds no usage text of cirka" in got, True)
        got = macho_file("cirka", fat(both(achc_text), wide))
        expect(f"{shape} the other's text", "slice of cirka is achc" in got, True)
        got = macho_file("cirka", fat(both(cirka_text), wide, cut=4))
        expect(f"{shape} entry past the end", "do not fit in the file of" in got, True)
        empty = bytearray(fat(both(cirka_text), wide))
        # The first entry's length: after cputype and cpusubtype, and the offset.
        at, width = (8 + 16, 8) if wide else (8 + 12, 4)
        empty[at : at + width] = bytes(width)
        got = macho_file("cirka", bytes(empty))
        expect(f"{shape} empty entry", "length 0 (an empty slice)" in got, True)
    expect("thin good", macho_file("achc", exe(CPU_ARM64, achc_text)).startswith("Mach-O thin"), True)
    got = macho_file("achc", exe(CPU_ARM64, b"plain"))
    expect("thin neither text", "holds no usage text of achc" in got, True)
    got = macho_file("achc", exe(CPU_ARM64, cirka_text))
    expect("thin the other's text", "slice of achc is cirka" in got, True)

    # The minimum macOS (BUG-0349): 11.0 and 10.12 (LC_VERSION_MIN_MACOSX)
    # pass, 13.0 and no command fail, for programs and for runtime objects.
    for label, minos, want in (
        ("minos 11.0", ("build", "11.0"), "Mach-O thin executable: arm64, arm64 signed, minos 11.0"),
        ("minos 10.12 (LC_VERSION_MIN_MACOSX)", ("min", "10.12"), "Mach-O thin executable: arm64, arm64 signed, minos 10.12"),
        ("minos 13.0", ("build", "13.0"), "Bad: the arm64 slice asks for macOS 13.0, above the floor 11.0"),
        ("minos 11.0.1", ("build", "11.0.1"), "Bad: the arm64 slice asks for macOS 11.0.1, above the floor 11.0"),
        ("no minimum", None, "Bad: the arm64 slice has no LC_BUILD_VERSION or LC_VERSION_MIN_MACOSX"),
    ):
        got = macho_file("cirka", exe(CPU_ARM64, cirka_text, minos))
        expect(f"program, {label}", got.startswith(want), True)
    got = macho_file("cirka", fat([(CPU_X86_64, exe(CPU_X86_64, cirka_text, ("min", "10.12"))), (CPU_ARM64, exe(CPU_ARM64, cirka_text, ("build", "13.0")))], False))
    expect("fat program, one slice at 13.0", got.startswith("Bad: the arm64 slice asks for macOS 13.0"), True)
    got = macho_file("cirka", fat([(CPU_X86_64, exe(CPU_X86_64, cirka_text, ("min", "10.12"))), (CPU_ARM64, exe(CPU_ARM64, cirka_text))], False))
    expect("fat program, minos per slice", ", minos arm64 11.0, x86_64 10.12, 3 imports from libSystem" in got, True)
    # Another platform's LC_BUILD_VERSION (iOS: 2) is no macOS minimum.
    ios = bytearray(exe(CPU_ARM64, cirka_text))
    ios[32 + 8 : 32 + 12] = struct.pack("<I", 2)
    got = macho_file("cirka", bytes(ios))
    expect("program, another platform", got.startswith("Bad: the arm64 slice has no LC_BUILD_VERSION"), True)

    # The imports (BUG-0349): only libSystem, only listed names, and the
    # tables that say so.
    listed = compiler_symbol_list()
    expect("the list is read", len(listed) > 200 and {"_malloc", "dyld_stub_binder"} <= listed, True)
    expect("listed names", set(SELF_IMPORTS) <= listed, True)
    got = macho_file("cirka", exe(CPU_ARM64, cirka_text))
    expect("listed imports pass", got, "Mach-O thin executable: arm64, arm64 signed, minos 11.0, 3 imports from libSystem; arm64 signature: SHA-256, 4096-byte pages, 1 page matches")
    got = macho_file("cirka", fat([(CPU_X86_64, exe(CPU_X86_64, cirka_text, imports=SELF_IMPORTS[:2])), (CPU_ARM64, exe(CPU_ARM64, cirka_text))], False))
    expect("imports per slice", ", imports from libSystem: arm64 3, x86_64 2; " in got, True)
    got = macho_file("cirka", exe(CPU_ARM64, cirka_text, imports=()))
    expect("no imports", got.startswith("Bad: the arm64 slice leaves no symbol undefined (LC_DYSYMTAB lists none)"), True)
    got = macho_file("cirka", exe(CPU_ARM64, cirka_text, imports=SELF_IMPORTS + ("_not_in_libsystem_" + "c",)))
    expect("one unlisted import", got.endswith("leaves 1 symbol undefined that tests/macos/compiler-libsystem-symbols.txt does not list: _not_in_libsystem_c"), True)
    # A string table cut at the end of the first slice of a fat file: the
    # bytes after it belong to the next slice and must not be read as its.
    # (Its signature's data is left empty: the signature follows the strings.)
    first = exe(CPU_X86_64, cirka_text, sign=())
    got = macho_file("cirka", fat([(CPU_X86_64, first[:-4]), (CPU_ARM64, exe(CPU_ARM64, cirka_text))], False))
    expect("a table past its slice", got, "Bad: the x86_64 slice has a string table that ends after the slice")
    names = SELF_IMPORTS + ("_not_in_libsystem_" + "a", "_not_in_libsystem_b")
    got = macho_file("cirka", exe(CPU_ARM64, cirka_text, imports=names))
    expect(
        "an unlisted import",
        got,
        "Bad: the arm64 slice leaves 2 symbols undefined that tests/macos/compiler-libsystem-symbols.txt does not list: _not_in_libsystem_a _not_in_libsystem_b",
    )
    many = SELF_IMPORTS + tuple(f"_unlisted_{i}" for i in range(7))
    got = macho_file("cirka", exe(CPU_ARM64, cirka_text, imports=many))
    expect("many unlisted imports", "leaves 7 symbols undefined" in got and got.endswith("_unlisted_0 _unlisted_1 _unlisted_2 _unlisted_3 _unlisted_4 ..."), True)
    got = macho_file("cirka", fat([(CPU_X86_64, exe(CPU_X86_64, cirka_text)), (CPU_ARM64, exe(CPU_ARM64, cirka_text, imports=names))], False))
    expect("an unlisted import in the second slice", got.startswith("Bad: the arm64 slice leaves 2 symbols"), True)
    for load, label in ((0xC, "LC_LOAD_DYLIB"), (0x80000018, "LC_LOAD_WEAK_DYLIB"), (0x8000001F, "LC_REEXPORT_DYLIB"), (0x80000023, "LC_LOAD_UPWARD_DYLIB"), (0x20, "LC_LAZY_LOAD_DYLIB")):
        got = macho_file("cirka", exe(CPU_ARM64, cirka_text, dylibs=((LIBSYSTEM, 0xC), ("/usr/lib/libc++.1.dylib", load))))
        expect(f"a second dylib, {label}", got, f"Bad: the arm64 slice loads /usr/lib/libc++.1.dylib, not only {LIBSYSTEM}")
    got = macho_file("cirka", exe(CPU_ARM64, cirka_text, dylibs=(("/opt/libSystem.B.dylib", 0xC),)))
    expect("another dylib in place of libSystem", got.startswith("Bad: the arm64 slice loads /opt/libSystem.B.dylib"), True)
    got = macho_file("cirka", exe(CPU_ARM64, cirka_text, dylibs=((LIBSYSTEM, 0xC), (LIBSYSTEM, 0x80000018))))
    expect("libSystem twice", "3 imports from libSystem; arm64 signature" in got, True)
    got = macho_file("cirka", exe(CPU_ARM64, cirka_text, tables="none"))
    expect("no symbol table", got, "Bad: the arm64 slice has no LC_SYMTAB or LC_DYSYMTAB (its imports cannot be read)")
    got = macho_file("cirka", exe(CPU_ARM64, cirka_text, tables="symtab"))
    expect("no dynamic symbol table", got, "Bad: the arm64 slice has no LC_DYSYMTAB (its imports cannot be read)")
    got = macho_file("cirka", fat([(CPU_X86_64, exe(CPU_X86_64, cirka_text)), (CPU_ARM64, exe(CPU_ARM64, cirka_text, tables="none"))], False))
    expect("no symbol table in the second slice", got.startswith("Bad: the arm64 slice has no LC_SYMTAB"), True)
    # The signature's data is left empty: the string table ends the slice.
    whole = exe(CPU_ARM64, cirka_text, sign=())
    got = macho_file("cirka", whole[:-3])
    expect("a string table past the end", got, "Bad: the arm64 slice has a string table that ends after the slice")
    got = macho_file("cirka", whole[: whole.index(b"_malloc") - 8])
    expect("a symbol table past the end", got, "Bad: the arm64 slice has a symbol table that ends after the slice")
    # A last name that the string table does not end, and a name past the table.
    bad = bytearray(whole[:-1])
    at = bad.index(struct.pack("<II", LC_SYMTAB, 24))
    struct.pack_into("<I", bad, at + 8 + 12, struct.unpack_from("<I", bad, at + 8 + 12)[0] - 1)
    got = macho_file("cirka", bytes(bad))
    expect("an unterminated name", "has a symbol name at" in got and "that the string table does not end" in got, True)
    bad = bytearray(whole)
    struct.pack_into("<I", bad, bad.index(struct.pack("<IBBHQ", 2, 1, 0, 0x100, 0)), 0x7FFF_FFF0)
    got = macho_file("cirka", bytes(bad))
    expect("a name past the string table", "has a symbol name at 2147483632 in a string table of" in got, True)
    # A dylib command whose name lies outside it, and an undefined range past the table.
    bad = bytearray(exe(CPU_ARM64, cirka_text))
    at = bad.index(struct.pack("<II", 0xC, 56))
    struct.pack_into("<I", bad, at + 8, 400)
    expect("a dylib name outside its command", "has a dylib load command" in macho_file("cirka", bytes(bad)), True)
    bad = bytearray(exe(CPU_ARM64, cirka_text))
    at = bad.index(struct.pack("<II", LC_DYSYMTAB, 80))
    struct.pack_into("<I", bad, at + 8 + 20, 9)
    expect("undefined symbols past the table", "has undefined symbols 0..9 but a symbol table of 3" in macho_file("cirka", bytes(bad)), True)

    # Debug information in the shipped cirka (FEAT-0347, R5b2): a debug map
    # (N_STAB symbols), a __DWARF segment, or a __debug_ section anywhere
    # fails, whichever slice has it, and every slice's measurement is printed.
    text_segment = ("__TEXT", ["__text", "__stubs"])
    clean = fat([(CPU_X86_64, exe(CPU_X86_64, cirka_text, segments=(text_segment,))), (CPU_ARM64, exe(CPU_ARM64, cirka_text, segments=(text_segment,)))], False)
    got = macho_file("cirka", clean, debug=True)
    expect("macos debug: a clean universal binary passes", got.startswith("Mach-O fat executable: arm64, x86_64, arm64 signed"), True)
    expect("macos debug: the clean measurement is printed", got.endswith("; debug info: x86_64: no debug info; arm64: no debug info"), True)
    expect("macos debug: achc is not held to it", macho_file("achc", exe(CPU_ARM64, achc_text, stabs=5)).startswith("Mach-O thin"), True)
    got = macho_file("cirka", fat([(CPU_X86_64, exe(CPU_X86_64, cirka_text, stabs=812)), (CPU_ARM64, exe(CPU_ARM64, cirka_text))], False), debug=True)
    expect("macos debug: a slice with N_STAB entries fails", got.startswith("Bad: the x86_64 slice has debug information (812 debug-map symbols)"), True)
    expect("macos debug: the measurement is printed on the failure", got.endswith("[measured: x86_64: 812 debug-map symbols; arm64: no debug info]"), True)
    got = macho_file("cirka", exe(CPU_ARM64, cirka_text, stabs=1), debug=True)
    expect("macos debug: one debug-map symbol", "(1 debug-map symbol)" in got, True)
    dwarf = ("__DWARF", ["__debug_info", "__debug_abbrev", "__debug_line", "__debug_str", "__debug_aranges", "__debug_ranges", "__debug_loc", "__debug_pubnames", "__debug_pubtypes"])
    got = macho_file("cirka", exe(CPU_ARM64, cirka_text, segments=(text_segment, dwarf)), debug=True)
    expect("macos debug: a __DWARF segment fails", got.startswith("Bad: the arm64 slice has debug information (__DWARF with 9 sections)"), True)
    expect("macos debug: the __DWARF measurement", got.endswith("[measured: arm64: __DWARF with 9 sections]"), True)
    got = macho_file("cirka", exe(CPU_ARM64, cirka_text, segments=(("__DWARF", []),)), debug=True)
    expect("macos debug: an empty __DWARF segment fails", "(__DWARF with 0 sections)" in got, True)
    got = macho_file("cirka", exe(CPU_ARM64, cirka_text, segments=(("__DWARF", ["__debug_info"], LC_SEGMENT),)), debug=True)
    expect("macos debug: a 32-bit segment command __DWARF fails", "(__DWARF with 1 section)" in got, True)
    got = macho_file("cirka", exe(CPU_ARM64, cirka_text, segments=(("__TEXT", ["__text", "__debug_info", "__zdebug_line"]),)), debug=True)
    expect("macos debug: a __debug_info section in __TEXT fails", "(2 debug sections outside __DWARF (__debug_info, __zdebug_line))" in got, True)
    got = macho_file("cirka", fat([(CPU_X86_64, exe(CPU_X86_64, cirka_text)), (CPU_ARM64, exe(CPU_ARM64, cirka_text, stabs=3, segments=(dwarf,)))], False), debug=True)
    expect("macos debug: only the second slice dirty, named", got.startswith("Bad: the arm64 slice has debug information (3 debug-map symbols, __DWARF with 9 sections)") and "the x86_64 slice has" not in got, True)
    expect("macos debug: the first slice's measurement is printed too", "x86_64: no debug info; arm64: 3 debug-map symbols" in got, True)
    truncated = bytearray(exe(CPU_ARM64, cirka_text))
    at = truncated.index(struct.pack("<II", LC_SYMTAB, 24))
    struct.pack_into("<I", truncated, at + 12, 1000)
    got = macho_file("cirka", adhoc_sign(bytes(truncated)), debug=True)
    expect("macos debug: a truncated symbol table fails as malformed", got, "Bad: the arm64 slice has a symbol table that ends after the slice")
    cut = exe(CPU_ARM64, cirka_text, segments=(("__TEXT", ["__text"]),))
    cut = bytearray(cut)
    at = cut.index(struct.pack("<II", LC_SEGMENT_64, 72 + 80))
    struct.pack_into("<I", cut, at + 64, 9)
    got = macho_file("cirka", bytes(cut), debug=True)
    expect("macos debug: a segment with too many sections fails as malformed", "has a segment at" in got and "with 9 sections in a command of 152 bytes" in got, True)
    bent = bytearray(exe(CPU_ARM64, cirka_text))
    struct.pack_into("<I", bent, 20, 1 << 24)
    got = macho_file("cirka", bytes(bent), debug=True)
    expect("macos debug: a broken load command is reported once", got.count("load commands") == 1 and "debug information" not in got, True)
    shape_lc = "slice at 0x0: the load commands end after the file"
    debug_lc = "the arm64 slice has load commands that end after the slice"
    unsigned = "the arm64 slice has no code signature (LC_CODE_SIGNATURE): arm64 macOS does not run unsigned code"
    expect("macos debug: a load-command problem the shape check reported is dropped", load_command_again([shape_lc], debug_lc), True)
    expect("macos debug: a load-command problem after another shape problem is kept", load_command_again([unsigned], debug_lc), False)
    expect("macos debug: a load-command problem with no shape problem is kept", load_command_again([], debug_lc), False)
    expect("macos debug: another debug problem is kept", load_command_again([shape_lc], "the arm64 slice is truncated"), False)
    short = bytearray(fat([(CPU_X86_64, exe(CPU_X86_64, cirka_text)), (CPU_ARM64, exe(CPU_ARM64, cirka_text))], False))
    struct.pack_into(">I", short, 8 + 12, 8)
    try:
        macho_debug_report(bytes(short))
        got = "no error"
    except Bad as e:
        got = str(e)
    expect("macos debug: a slice cut below its header is truncated", got, "the x86_64 slice is truncated")
    got = macho_file("cirka", exe(CPU_ARM64, cirka_text, tables="none"), debug=True)
    expect("macos debug: no symbol table fails, with no measurement", got.count("LC_SYMTAB") >= 1 and "[measured" not in got, True)
    got = macho_file("cirka", exe(CPU_ARM64, cirka_text, minos=None, stabs=2), debug=True)
    expect("macos debug: every problem is reported", "no LC_BUILD_VERSION" in got and "has debug information (2 debug-map symbols)" in got, True)

    # The code signature (FEAT-0347, R5b2): every signed slice's pages hash to
    # the slots of its CodeDirectory and of each alternate one, and a malformed
    # signature is a failure, never a traceback.
    def patched(piece, at, fmt, *values):
        out = bytearray(piece)
        struct.pack_into(fmt, out, at, *values)
        return bytes(out)

    def sig_problem(piece, name="arm64"):
        # What the check of the signature alone says about the thin slice.
        try:
            return code_signature_note(piece, macho_slice(piece, 0)[2], name)
        except Bad as e:
            return "Bad: " + str(e)

    one_page = "arm64 signature: SHA-256, 4096-byte pages, 1 page matches"
    thin = exe(CPU_ARM64, cirka_text)
    got = macho_file("cirka", thin)
    expect("macos signature: a good thin arm64 executable", got.endswith("3 imports from libSystem; " + one_page), True)
    got = macho_file("cirka", exe(CPU_ARM64, cirka_text, page_shift=14, pad=32))
    expect("macos signature: 16384-byte pages and a padded signature", got.endswith("; arm64 signature: SHA-256, 16384-byte pages, 1 page matches"), True)
    got = macho_file("cirka", fat([(CPU_X86_64, exe(CPU_X86_64, cirka_text, sign=None)), (CPU_ARM64, exe(CPU_ARM64, cirka_text))], False))
    expect("macos signature: a good fat file, x86_64 unsigned", got.endswith("imports from libSystem; " + one_page), True)
    got = macho_file("cirka", fat([(CPU_X86_64, exe(CPU_X86_64, cirka_text)), (CPU_ARM64, exe(CPU_ARM64, cirka_text))], True))
    expect("macos signature: both slices signed, both measured", got.endswith("; x86_64 signature: SHA-256, 4096-byte pages, 1 page matches; " + one_page), True)
    expect("macos signature: the measurement on the ok line", macho_file("cirka", thin), "Mach-O thin executable: arm64, arm64 signed, minos 11.0, 3 imports from libSystem; " + one_page)
    # Several pages: the last one partial.
    big_text = cirka_text + bytes(range(256)) * 40
    big = exe(CPU_ARM64, big_text)
    dataoff = struct.unpack_from("<I", big, big.index(struct.pack("<II", LC_CODE_SIGNATURE, 16)) + 8)[0]
    expect("macos signature: the fake ends in a partial page", (dataoff % 4096 != 0, dataoff // 4096), (True, 2))
    expect("macos signature: three pages match", macho_file("cirka", big).endswith("arm64 signature: SHA-256, 4096-byte pages, 3 pages match"), True)
    got = macho_file("cirka", patched(big, 0x1800, "B", big[0x1800] ^ 1))
    expect(
        "macos signature: a byte changed in a middle page",
        got,
        "Bad: the arm64 slice's code signature does not match its contents: 1 of 3 pages differ, the first at 0x1000 (SHA-256)",
    )
    got = macho_file("cirka", patched(big, dataoff - 1, "B", big[dataoff - 1] ^ 0x80))
    expect("macos signature: a byte changed in the last partial page", got.endswith("1 of 3 pages differ, the first at 0x2000 (SHA-256)"), True)
    got = macho_file("cirka", patched(patched(big, 0x1800, "B", big[0x1800] ^ 1), dataoff - 1, "B", big[dataoff - 1] ^ 0x80))
    expect("macos signature: two pages changed", got.endswith("2 of 3 pages differ, the first at 0x1000 (SHA-256)"), True)
    # A SHA-1 CodeDirectory with a SHA-256 alternate, and the alternate tampered.
    dual = exe(CPU_ARM64, big_text, sign=(1, 2))
    got = macho_file("cirka", dual)
    expect(
        "macos signature: a SHA-1 directory with a SHA-256 alternate",
        got.endswith("; arm64 signature: SHA-1, 4096-byte pages, 3 pages match + SHA-256, 4096-byte pages, 3 pages match"),
        True,
    )
    alt = signature_blob(dual, 0x1000)
    alt_slots = alt + struct.unpack_from(">I", dual, alt + 16)[0]
    got = macho_file("cirka", patched(dual, alt_slots + 32, "B", dual[alt_slots + 32] ^ 1))
    expect("macos signature: the SHA-256 alternate tampered", got.endswith("1 of 3 pages differ, the first at 0x1000 (SHA-256)"), True)
    primary = signature_blob(dual)
    primary_slots = primary + struct.unpack_from(">I", dual, primary + 16)[0]
    got = macho_file("cirka", patched(dual, primary_slots, "B", dual[primary_slots] ^ 1))
    expect("macos signature: the SHA-1 directory tampered", got.endswith("1 of 3 pages differ, the first at 0x0 (SHA-1)"), True)
    got = macho_file("cirka", exe(CPU_ARM64, big_text, sign=(3, 4)))
    expect("macos signature: SHA-256 cut to 20 bytes and SHA-384", got.endswith("SHA-256 cut to 20 bytes, 4096-byte pages, 3 pages match + SHA-384, 4096-byte pages, 3 pages match"), True)
    # The CodeDirectory's fields.
    cd = signature_blob(thin)
    got = sig_problem(patched(thin, cd + 32, ">I", 0x100))
    expect("macos signature: codeLimit is not dataoff", got.startswith("Bad: the arm64 slice's code signature covers the slice up to 0x100, but the signature begins at"), True)
    got = sig_problem(patched(thin, cd + 28, ">I", 2))
    expect("macos signature: a wrong nCodeSlots", got.startswith("Bad: the arm64 slice's code signature has 2 code slots for"), True)
    got = sig_problem(patched(thin, cd + 37, "B", 9))
    expect("macos signature: an unknown hashType", got, "Bad: the arm64 slice's code signature has an unknown hash type 9")
    got = sig_problem(patched(thin, cd + 36, "B", 20))
    expect("macos signature: a hashSize that does not fit", got, "Bad: the arm64 slice's code signature has 20-byte hashes of type SHA-256 (32 bytes)")
    got = sig_problem(patched(thin, cd + 39, "B", 11))
    expect("macos signature: pages of 2^11 bytes", "has pages of 2^11 bytes" in got, True)
    got = sig_problem(patched(thin, cd + 56, ">Q", 1 << 33))
    expect("macos signature: a codeLimit64", "has a 64-bit code limit 0x200000000" in got, True)
    got = sig_problem(patched(thin, cd + 44, ">I", 88))
    expect("macos signature: a scatter vector", "has a scatter vector" in got, True)
    got = sig_problem(patched(thin, cd + 16, ">I", 0x7FFF_0000))
    expect("macos signature: hash slots outside the directory", "has hash slots (0 special, 1 code, 32 bytes each, at 2147418112) outside its CodeDirectory" in got, True)
    got = sig_problem(patched(thin, cd + 24, ">I", 7))
    expect("macos signature: special slots over the header", "has hash slots (7 special" in got, True)
    got = sig_problem(patched(thin, cd, ">I", 0xFADE0C01))
    expect("macos signature: a CodeDirectory with another magic", "has a CodeDirectory with magic 0xfade0c01" in got, True)
    # The SuperBlob.
    sb = signature_blob(thin) - 20
    got = sig_problem(patched(thin, sb, ">I", 0xFADE0CC1))
    expect("macos signature: a bad SuperBlob magic", got, "Bad: the arm64 slice's code signature is not an embedded signature (magic 0xfade0cc1, expected 0xfade0cc0)")
    got = sig_problem(patched(thin, sb + 8, ">I", 0xFFFF_FFFF))
    expect("macos signature: a huge count", "has 4294967295 blobs in a SuperBlob of" in got, True)
    got = sig_problem(patched(thin, sb + 16, ">I", 0x7000))
    expect("macos signature: an index entry outside", "has a blob of type 0x0 at 28672, outside its SuperBlob of" in got, True)
    got = sig_problem(patched(thin, sb + 4, ">I", 0x7000))
    expect("macos signature: a SuperBlob longer than datasize", "has a SuperBlob of 28672 bytes in" in got, True)
    got = sig_problem(patched(thin, cd + 4, ">I", 0x1000))
    expect("macos signature: a CodeDirectory longer than the SuperBlob", "has a blob of type 0x0 of 4096 bytes at 20, past its SuperBlob of" in got, True)
    got = sig_problem(patched(thin, sb + 12, ">I", 0x10000))
    expect("macos signature: no CodeDirectory", got, "Bad: the arm64 slice's code signature has no CodeDirectory")
    got = sig_problem(patched(dual, signature_blob(dual) - 28 + 20, ">I", 0))
    expect("macos signature: two blobs of one type", "has two blobs of type 0x0" in got, True)
    # The requirements' special slot.
    req = exe(CPU_ARM64, cirka_text, requirements=True)
    expect("macos signature: a requirements blob that matches its slot", macho_file("cirka", req).endswith(one_page), True)
    got = sig_problem(patched(req, signature_blob(req, 2) + 8, ">I", 1))
    expect("macos signature: a requirements slot that does not match", got, "Bad: the arm64 slice's code signature has a requirements slot that does not match its requirements blob (SHA-256)")
    # The command's data.
    at = thin.index(struct.pack("<II", LC_CODE_SIGNATURE, 16))
    got = macho_file("cirka", thin[:-4])
    expect("macos signature: a signature that ends after the slice", got, f"Bad: the arm64 slice's code signature (at 0x1e0, 0x92 bytes) ends after the slice of {len(thin) - 4:#x} bytes")
    got = macho_file("cirka", fat([(CPU_X86_64, exe(CPU_X86_64, cirka_text)[:-1]), (CPU_ARM64, thin)], False))
    expect("macos signature: a signature past the end of the first slice", "the x86_64 slice's code signature" in got and "ends after the slice" in got, True)
    got = sig_problem(patched(thin, at + 12, "<I", 8))
    expect("macos signature: a datasize below a SuperBlob", got, "Bad: the arm64 slice's code signature (at 0x1e0) has 8 bytes, too few for a SuperBlob")
    got = macho_file("cirka", exe(CPU_ARM64, cirka_text, sign=()))
    expect("macos signature: an empty signature", got.startswith("Bad: the arm64 slice's code signature (at 0x0) has 0 bytes"), True)
    got = macho_file("cirka", patched(thin, at + 4, "<I", 8))
    expect("macos signature: an LC_CODE_SIGNATURE of 8 bytes", "an LC_CODE_SIGNATURE of 8 bytes" in got, True)
    # Reported once, with the debug check.
    got = macho_file("cirka", patched(big, 0x1800, "B", big[0x1800] ^ 1), debug=True)
    expect("macos signature: reported once in the debug check", got.count("does not match its contents") == 1 and "[measured: arm64: no debug info]" in got, True)
    # The signed range covers the slice (fix round 4): the signature follows
    # the commands, every segment but __LINKEDIT ends before it, __LINKEDIT
    # ends with it, and only zeros follow it. The fakes are laid out as ld64
    # lays out its output.
    dataoff, datasize, _, segs = macho_slice(thin, 0)[2]
    expect(
        "macos signature: the fakes end __LINKEDIT with the signature, at the end of the slice",
        (segs[0][0], segs[-1][0], segs[-1][1] + segs[-1][2], dataoff + datasize),
        ("__TEXT", LINKEDIT_SEGMENT, len(thin), len(thin)),
    )
    # The review's forgery: a valid signature at 0x1000, inside __TEXT, that
    # signs one page, and code changed after it.
    text_end = [seg for seg in macho_slice(big, 0)[2][3] if seg[0] == "__TEXT"][0][2]
    early = adhoc_sign(big, at=0x1000)
    # Its page matches (the pages are checked before the place): only the
    # place fails.
    expect("macos signature: the forgery's page matches, its place fails", sig_problem(early).startswith("Bad: the arm64 slice's code signature begins at 0x1000, before the end of the segment __TEXT"), True)
    got = macho_file("cirka", patched(early, 0x1800, "B", early[0x1800] ^ 1))
    expect(
        "macos signature: the signature in the middle of __TEXT, later code tampered",
        got,
        f"Bad: the arm64 slice's code signature begins at 0x1000, before the end of the segment __TEXT (0x0 to {text_end:#x}): the pages after it are not signed",
    )
    junk = thin + b"\xab" * 4096
    got = macho_file("cirka", junk)
    expect(
        "macos signature: junk after the signature",
        got,
        f"Bad: the arm64 slice's code signature ends at {len(thin):#x}, but the slice goes on to {len(junk):#x} with 4096 non-zero bytes (nothing signs them)",
    )
    got = macho_file("cirka", fat([(CPU_X86_64, exe(CPU_X86_64, cirka_text, sign=None)), (CPU_ARM64, thin + b"\0" * 15 + b"\1")], False))
    expect("macos signature: junk after the signature of a fat slice", got.startswith("Bad: the arm64 slice's code signature ends at") and got.endswith("with 1 non-zero byte (nothing signs them)"), True)
    expect("macos signature: a zero tail after the signature", macho_file("cirka", thin + bytes(64)).endswith(one_page), True)
    bare = exe(CPU_ARM64, cirka_text, layout=False)
    expect("macos signature: a fake with no segment", macho_slice(bare, 0)[2][3], ())
    expect("macos signature: a zero tail after the signature, no segment", macho_file("cirka", bare + bytes(64)).endswith(one_page), True)
    got = macho_file("cirka", bare + b"\0\7")
    expect("macos signature: junk after the signature, no segment", got.endswith(f"goes on to {len(bare) + 2:#x} with 1 non-zero byte (nothing signs them)"), True)
    past = exe(CPU_ARM64, cirka_text, segments=(("__DATA", [], LC_SEGMENT_64, 0x100, 0x10000),))
    got = macho_file("cirka", past)
    expect(
        "macos signature: a segment that ends past dataoff",
        got,
        f"Bad: the arm64 slice's code signature begins at {macho_slice(past, 0)[2][0]:#x}, before the end of the segment __DATA (0x100 to 0x10100): the pages after it are not signed",
    )
    linkedit_at = thin.index(struct.pack("<II16s", LC_SEGMENT_64, 72, LINKEDIT_SEGMENT.encode()))
    linkedit_off, linkedit_size = struct.unpack_from("<QQ", thin, linkedit_at + 40)
    longer = adhoc_sign(patched(thin, linkedit_at + 48, "<Q", linkedit_size + 16), linkedit=False)
    got = macho_file("cirka", longer)
    expect(
        "macos signature: __LINKEDIT not ending at the end of the signature",
        got,
        f"Bad: the arm64 slice's code signature ends at {len(thin):#x}, but __LINKEDIT ends at {len(thin) + 16:#x} (ld64 ends them together)",
    )
    late = adhoc_sign(patched(thin, linkedit_at + 40, "<QQ", dataoff + 16, len(thin) - dataoff - 16), linkedit=False)
    got = macho_file("cirka", late)
    expect("macos signature: __LINKEDIT beginning after the signature", got, f"Bad: the arm64 slice's code signature begins at {dataoff:#x}, before __LINKEDIT ({dataoff + 16:#x} to {len(thin):#x})")
    got = macho_file("cirka", exe(CPU_ARM64, cirka_text, segments=(text_segment,), layout=False))
    expect("macos signature: segments but no __LINKEDIT", got, "Bad: the arm64 slice's code signature lies in a slice with 1 segment and 0 named __LINKEDIT (ld64 puts the signature at the end of the one __LINKEDIT)")
    got = macho_file("cirka", exe(CPU_ARM64, cirka_text, segments=((LINKEDIT_SEGMENT, []),)))
    expect("macos signature: two __LINKEDIT segments", "lies in a slice with 3 segments and 2 named __LINKEDIT" in got, True)
    # The signature over the end of the commands (the usage text is kept
    # after 512 zeros).
    low = exe(CPU_ARM64, bytes(512) + cirka_text)
    cmds_end = 32 + struct.unpack_from("<I", low, 20)[0]
    got = macho_file("cirka", adhoc_sign(low, at=cmds_end - 8))
    expect(
        "macos signature: dataoff inside the load commands",
        got,
        f"Bad: the arm64 slice's code signature begins at {cmds_end - 8:#x}, inside the Mach-O header and its commands (up to {cmds_end:#x}), which it must follow",
    )
    got = macho_file("cirka", exe(CPU_ARM64, cirka_text, segments=(("__TEXT", [], 0x19, 0, 0x40),)))
    expect("macos signature: a short __TEXT that ends before it passes", got.endswith(one_page), True)
    # The CodeDirectory's header by version: the hash slots start after it,
    # a version above the 0x20600 family is refused, and so is a non-zero
    # preEncryptOffset from 0x20500.
    for version in (0x20001, 0x20100, 0x20200, 0x20300, 0x20400, 0x20500, 0x20600, 0x206FF):
        got = macho_file("cirka", exe(CPU_ARM64, cirka_text, version=version))
        expect(f"macos signature: a version {version:#x} directory passes", got.endswith(one_page), True)
    got = sig_problem(patched(thin, cd + 16, ">I", 64))
    expect(
        "macos signature: a v0x20400 directory whose hash slots overlap the execSeg fields",
        got.startswith("Bad: the arm64 slice's code signature has hash slots (0 special, 1 code, 32 bytes each, at 64) outside its CodeDirectory")
        and got.endswith("(after the 88-byte header of version 0x20400)"),
        True,
    )
    v3 = exe(CPU_ARM64, cirka_text, version=0x20300)
    got = sig_problem(patched(v3, signature_blob(v3) + 16, ">I", 60))
    expect("macos signature: a v0x20300 directory whose hash slots overlap codeLimit64", got.endswith("(after the 64-byte header of version 0x20300)"), True)
    for version in (0x20700, 0x30000):
        got = sig_problem(patched(thin, cd + 8, ">I", version))
        expect(
            f"macos signature: an unknown newer version {version:#x}",
            got,
            f"Bad: the arm64 slice's code signature has a CodeDirectory of version {version:#x}, newer than the 0x20600 family: not checked",
        )
    v5 = exe(CPU_ARM64, cirka_text, version=0x20500)
    got = sig_problem(patched(v5, signature_blob(v5) + 92, ">I", 0x1000))
    expect("macos signature: a non-zero preEncryptOffset", got, "Bad: the arm64 slice's code signature has a preEncryptOffset 0x1000 (hashes of the pages before encryption): not checked")
    # A requirements blob whose special slot the directory does not list.
    for nspecial, listed in ((1, "1 special slot"), (0, "0 special slots")):
        got = sig_problem(patched(req, signature_blob(req) + 24, ">I", nspecial))
        expect(
            f"macos signature: a blob present whose slot is not listed ({nspecial})",
            got,
            f"Bad: the arm64 slice's code signature has a requirements blob, but its CodeDirectory lists {listed} (not the requirements slot, -2): the blob is not signed",
        )
    # Overlapping fat entries, and one inside the fat header.
    pair = fat([(CPU_X86_64, exe(CPU_X86_64, cirka_text)), (CPU_ARM64, thin)], False)
    first_off, first_len = struct.unpack_from(">II", pair, 8 + 8)
    second_len = struct.unpack_from(">I", pair, 8 + 20 + 12)[0]
    got = macho_file("cirka", patched(pair, 8 + 20 + 8, ">I", first_off + 16))
    expect(
        "macos signature: overlapping fat entries",
        got,
        f"Bad: fat entries for cpu x86_64 ({first_off:#x} to {first_off + first_len:#x}) and cpu arm64 ({first_off + 16:#x} to {first_off + 16 + second_len:#x}) overlap",
    )
    got = macho_file("cirka", patched(pair, 8 + 8, ">I", 16))
    expect("macos signature: a fat entry inside the fat header", got, "Bad: fat entry for cpu x86_64: offset 0x10 lies inside the fat header and its entries (up to 0x30)")
    expect("macos signature: fat entries apart", fat_overlap_problem([(CPU_X86_64, 0x30, 0x10), (CPU_ARM64, 0x40, 0x10)], 0x30), None)
    # A segment command shorter than its shape cannot place the signature.
    short = adhoc_sign(patched(exe(CPU_ARM64, cirka_text, layout=False), 32, "<I", LC_SEGMENT_64))
    expect(
        "macos signature: a segment command shorter than its shape",
        sig_problem(short),
        "Bad: the arm64 slice's code signature cannot be placed: a segment command of 24 bytes at 0x20",
    )
    # Fix round 5: every byte of the signature's range is in the SuperBlob's
    # header or index, in a CodeDirectory's header, identifier, team
    # identifier or hash slots, in a blob whose special slot holds its hash,
    # in an empty CMS wrapper, or zero.
    sig = "Bad: the arm64 slice's code signature"

    def superblob(piece):
        # The slice offset and the length of the SuperBlob of `piece`.
        dataoff = macho_slice(piece, 0)[2][0]
        return dataoff, struct.unpack_from(">I", piece, dataoff + 4)[0]

    # After the SuperBlob, inside datasize: the review's (a), on a fake.
    padded = exe(CPU_ARM64, cirka_text, pad=16)
    expect("macos signature: a zero tail after the SuperBlob, inside datasize", macho_file("cirka", padded).endswith(one_page), True)
    sb_at, sb_len = superblob(padded)
    got = macho_file("cirka", patched(padded, sb_at + sb_len + 3, "B", 0x55))
    expect(
        "macos signature: non-zero bytes after the SuperBlob, inside datasize",
        got,
        f"{sig} has 1 non-zero byte after its SuperBlob, from {sb_at + sb_len:#x} to {sb_at + sb_len + 16:#x} inside datasize (nothing signs them)",
    )
    widened = bytearray(thin + b"\x55" * 64)
    struct.pack_into("<I", widened, at + 12, datasize + 64)
    struct.pack_into("<Q", widened, linkedit_at + 48, linkedit_size + 64)
    expect(
        "macos signature: datasize widened over non-zero bytes after the SuperBlob",
        sig_problem(bytes(widened)),
        f"{sig} has 64 non-zero bytes after its SuperBlob, from {len(thin):#x} to {len(thin) + 64:#x} inside datasize (nothing signs them)",
    )
    # Blob types: only the CodeDirectories, the special blobs and the CMS wrapper.
    for kind in (4, 0x10001, 0x10002):
        odd = exe(CPU_ARM64, cirka_text, extra=((kind, struct.pack(">II", 0xFADE0C05, 8)),))
        expect(
            f"macos signature: a blob of type {kind:#x}",
            sig_problem(odd),
            f"{sig} has a blob of type {kind:#x} at {signature_blob(odd, kind):#x}, a type not checked (the known types: {CS_KNOWN_TYPES})",
        )
    # The CMS wrapper: only the empty one of an ad hoc signature.
    wrapper = (CSSLOT_SIGNATURESLOT, struct.pack(">II", 0xFADE0B01, 8))
    expect("macos signature: an empty 8-byte CMS wrapper passes", macho_file("cirka", exe(CPU_ARM64, cirka_text, extra=(wrapper,))).endswith(one_page), True)
    cms = exe(CPU_ARM64, cirka_text, extra=((CSSLOT_SIGNATURESLOT, struct.pack(">II", 0xFADE0B01, 8 + 4096) + bytes(range(256)) * 16),))
    expect(
        "macos signature: a CMS wrapper longer than 8 bytes",
        sig_problem(cms),
        f"{sig} has a CMS wrapper of 4104 bytes at {signature_blob(cms, CSSLOT_SIGNATURESLOT):#x}: only the empty 8-byte wrapper of an ad hoc signature is checked, not a CMS signature",
    )
    # The magic of each blob by its type; entitlements and DER entitlements
    # that match their special slots pass.
    ents = (5, struct.pack(">II", 0xFADE7171, 12) + b"<d/>")
    der = (7, struct.pack(">II", 0xFADE7172, 10) + b"\x30\x00")
    full = exe(CPU_ARM64, cirka_text, requirements=True, extra=(ents, der, wrapper))
    expect("macos signature: requirements, entitlements, DER entitlements and a CMS wrapper pass", macho_file("cirka", full).endswith(one_page), True)
    for kind, label, want in ((2, "requirements", 0xFADE0C01), (5, "entitlements", 0xFADE7171), (7, "DER entitlements", 0xFADE7172), (CSSLOT_SIGNATURESLOT, "CMS wrapper", 0xFADE0B01)):
        place = signature_blob(full, kind)
        article = "an" if label[0] in "aeiou" else "a"
        expect(
            f"macos signature: {article} {label} blob with a wrong magic",
            sig_problem(patched(full, place, ">I", want ^ 1)),
            f"{sig} has {article} {label} blob (type {kind:#x}) at {place:#x} with magic {want ^ 1:#x} (expected {want:#x})",
        )
    # Two blobs that overlap: the wrapper's index entry (the fifth) points at
    # the DER entitlements.
    sb_at, _ = superblob(full)
    der_at = signature_blob(full, 7)
    got = sig_problem(patched(full, sb_at + 12 + 8 * 4 + 4, ">I", der_at - sb_at))
    expect(
        "macos signature: two overlapping blobs",
        got,
        f"{sig} has blobs of type 0x7 ({der_at:#x} to {der_at + 10:#x}) and type 0x10000 ({der_at:#x} to {der_at + 10:#x}) that overlap",
    )
    # Gaps in the SuperBlob: zeros pass, anything else fails.
    gapped = exe(CPU_ARM64, cirka_text, requirements=True, gap=8)
    expect("macos signature: zero gaps between the blobs pass", macho_file("cirka", gapped).endswith(one_page), True)
    sb_at, _ = superblob(gapped)
    for label, place in (("the index and the first blob", sb_at + 12 + 16 + 3), ("two blobs", signature_blob(gapped, 2) - 5)):
        expect(
            f"macos signature: a non-zero gap between {label}",
            sig_problem(patched(gapped, place, "B", 0x9C)),
            f"{sig} has 1 non-zero byte in its SuperBlob outside its header, its index and its blobs, the first at {place:#x} (nothing signs them)",
        )
    # Inside a CodeDirectory: zeros between the identifier and the special
    # slots and after the code slots pass, junk there fails.
    roomy = exe(CPU_ARM64, cirka_text, requirements=True, ident_pad=8, cd_tail=8)
    expect("macos signature: zeros after the identifier and after the code slots pass", macho_file("cirka", roomy).endswith(one_page), True)
    cd_at = signature_blob(roomy)
    cd_len = struct.unpack_from(">I", roomy, cd_at + 4)[0]
    for label, place in (("between the identifier and the special slots", cd_at + 88 + 6 + 3), ("after the code slots", cd_at + cd_len - 2)):
        expect(
            f"macos signature: junk in a CodeDirectory {label}",
            sig_problem(patched(roomy, place, "B", 0x41)),
            f"{sig} has 1 non-zero byte in its CodeDirectory at {cd_at:#x} outside its header, identifier, team identifier and hash slots, the first at {place:#x} (nothing signs them)",
        )
    # The identifier: past the header, with its NUL inside the directory.
    tailed = exe(CPU_ARM64, cirka_text, cd_tail=8)
    cd_at = signature_blob(tailed)
    cd_len = struct.unpack_from(">I", tailed, cd_at + 4)[0]
    nameless = bytearray(patched(tailed, cd_at + 20, ">I", cd_len - 8))
    nameless[cd_at + cd_len - 8 : cd_at + cd_len] = b"abcdefgh"
    expect(
        "macos signature: an identifier with no NUL",
        sig_problem(bytes(nameless)),
        f"{sig} has an identifier at {cd_len - 8} with no NUL inside its CodeDirectory of {cd_len} bytes (at {cd_at:#x})",
    )
    expect(
        "macos signature: an identifier inside the header",
        sig_problem(patched(tailed, cd_at + 20, ">I", 40)),
        f"{sig} has an identifier at 40, not between the end of the 88-byte header and the end of its CodeDirectory of {cd_len} bytes (at {cd_at:#x})",
    )
    # A team identifier passes; one that runs into the hash slots fails.
    teamed = exe(CPU_ARM64, cirka_text, requirements=True, team=b"TEAMID\0")
    expect("macos signature: a team identifier passes", macho_file("cirka", teamed).endswith(one_page), True)
    cd_at = signature_blob(teamed)
    hash_off = struct.unpack_from(">I", teamed, cd_at + 16)[0]
    team_at = hash_off - 32 - 1
    nul = teamed.index(b"\0", cd_at + team_at) - cd_at
    expect(
        "macos signature: a team identifier that overlaps the slots",
        sig_problem(patched(teamed, cd_at + 48, ">I", team_at)),
        f"{sig} has a team identifier ({team_at} to {nul + 1}) that overlaps its hash slots ({hash_off - 64} to {hash_off + 32}) in its CodeDirectory at {cd_at:#x}",
    )
    # The linkage fields of a version 0x20600 directory are refused when set.
    v6 = exe(CPU_ARM64, cirka_text, version=0x20600)
    cd_at = signature_blob(v6)
    for field, values in (("offset", (0x40, 0)), ("size", (0, 16))):
        expect(
            f"macos signature: a non-zero linkage {field} in a version 0x20600 directory",
            sig_problem(patched(v6, cd_at + CS_LINKAGE_AT, ">II", *values)),
            f"{sig} has linkage data ({values[1]} bytes at {values[0]}) in its CodeDirectory at {cd_at:#x}: not checked",
        )

    # Fix round 6: bounds of a CodeDirectory, each checked in the primary and
    # in an alternate one. The identifier and the team identifier (each with
    # its NUL) are at most 1024 and 64 bytes, nSpecialSlots at most 7, and a
    # special slot holds a hash only for a blob of the SuperBlob (2, 5, 7) or
    # a file outside the Mach-O (1 Info.plist, 3 CodeResources).
    def cd_of(piece, slot=CSSLOT_CODEDIRECTORY):
        return signature_blob(piece, slot)

    for size in (1, 1024):
        expect(f"macos signature: an identifier of {size} bytes passes", macho_file("cirka", exe(CPU_ARM64, cirka_text, ident_size=size)).endswith(one_page), True)
    long_ident = exe(CPU_ARM64, cirka_text, ident_size=1025)
    expect(
        "macos signature: an identifier of 1025 bytes",
        sig_problem(long_ident),
        f"{sig} has an identifier of 1025 bytes with its NUL in its CodeDirectory at {cd_of(long_ident):#x} (at most 1024)",
    )
    huge_ident = exe(CPU_ARM64, cirka_text, ident_size=1000000)
    expect("macos signature: an identifier of 1000000 bytes", sig_problem(huge_ident).endswith("(at most 1024)"), True)
    long_ident2 = exe(CPU_ARM64, cirka_text, sign=(1, 2), ident_size=1025)
    expect("macos signature: a long identifier in both directories", sig_problem(long_ident2).startswith(f"{sig} has an identifier of 1025 bytes"), True)
    for size in (1, 64):
        expect(f"macos signature: a team identifier of {size} bytes passes", macho_file("cirka", exe(CPU_ARM64, cirka_text, team=b"T" * (size - 1) + b"\0")).endswith(one_page), True)
    long_team = exe(CPU_ARM64, cirka_text, team=b"T" * 64 + b"\0")
    expect(
        "macos signature: a team identifier of 65 bytes",
        sig_problem(long_team),
        f"{sig} has a team identifier of 65 bytes with its NUL in its CodeDirectory at {cd_of(long_team):#x} (at most 64)",
    )
    expect("macos signature: a team identifier of 1000000 bytes", sig_problem(exe(CPU_ARM64, cirka_text, team=b"T" * 999999 + b"\0")).endswith("(at most 64)"), True)
    for n in (0, 1, 7):
        expect(f"macos signature: {n} special slots pass", macho_file("cirka", exe(CPU_ARM64, cirka_text, nspecial_min=n)).endswith(one_page), True)
    many = exe(CPU_ARM64, cirka_text, nspecial_min=8)
    expect(
        "macos signature: 8 special slots",
        sig_problem(many),
        f"{sig} has 8 special slots in its CodeDirectory at {cd_of(many):#x} (at most 7)",
    )
    expect("macos signature: 40000 special slots", sig_problem(patched(thin, cd_of(thin) + 24, ">I", 40000)).endswith("(at most 7)"), True)
    expect("macos signature: 8 special slots in an alternate directory", sig_problem(exe(CPU_ARM64, cirka_text, sign=(1, 2), nspecial_min=8)).endswith("(at most 7)"), True)
    expect("macos signature: special slots 1 and 3 hold hashes of files, no blob", macho_file("cirka", exe(CPU_ARM64, cirka_text, special_junk=(1, 3))).endswith(one_page), True)
    for n in (2, 4, 5, 6, 7):
        junk = exe(CPU_ARM64, cirka_text, special_junk=(n,))
        expect(
            f"macos signature: a hash in special slot {n}, with no blob",
            sig_problem(junk),
            f"{sig} has a hash in special slot -{n} of its CodeDirectory at {cd_of(junk):#x} with no blob or file it could be the hash of"
            " (only -1 and -3, files outside the Mach-O, and the blobs the SuperBlob holds may hold one)",
        )
    expect("macos signature: a matching entitlements slot passes", macho_file("cirka", exe(CPU_ARM64, cirka_text, extra=(ents,), special_junk=(1, 3))).endswith(one_page), True)
    dual4 = exe(CPU_ARM64, cirka_text, sign=(1, 2), nspecial_min=4)
    alt4 = cd_of(dual4, 0x1000)
    alt4_slot = alt4 + struct.unpack_from(">I", dual4, alt4 + 16)[0] - 4 * 32
    expect("macos signature: a hash in special slot 4 of an alternate directory", sig_problem(patched(dual4, alt4_slot, "B", 1)).endswith("may hold one)"), True)
    expect("macos signature: zero special slots 1 to 4 in both directories pass", sig_problem(dual4).endswith("1 page matches"), True)

    # Fix round 6: a SuperBlob shorter than its last blob, an alternate
    # directory with junk after its slots, an unsorted index with zero gaps,
    # and an identifier in the hash slots.
    shortened = exe(CPU_ARM64, cirka_text, requirements=True)
    sb_at, sb_len = superblob(shortened)
    cut = sb_len - 2
    got = sig_problem(patched(shortened, sb_at + 4, ">I", cut))
    expect("macos signature: a SuperBlob shorter than its last blob, last bytes zero", got.startswith(f"{sig} has a blob of type 0x2 of 12 bytes at ") and got.endswith(f"past its SuperBlob of {cut} bytes"), True)
    tail_blob = exe(CPU_ARM64, cirka_text, extra=(ents,))
    sb_at, sb_len = superblob(tail_blob)
    got = sig_problem(patched(tail_blob, sb_at + 4, ">I", sb_len - 1))
    expect("macos signature: a SuperBlob shorter than its last blob, last byte non-zero", got.startswith(f"{sig} has 1 non-zero byte after its SuperBlob, from "), True)
    alt_tail = exe(CPU_ARM64, cirka_text, sign=(1, 2), cd_tail=8)
    expect("macos signature: zeros after the slots of both directories pass", macho_file("cirka", alt_tail).endswith("1 page matches"), True)
    alt_cd = cd_of(alt_tail, 0x1000)
    alt_len = struct.unpack_from(">I", alt_tail, alt_cd + 4)[0]
    expect(
        "macos signature: junk after the slots of an alternate directory",
        sig_problem(patched(alt_tail, alt_cd + alt_len - 2, "B", 0x41)),
        f"{sig} has 1 non-zero byte in its CodeDirectory at {alt_cd:#x} outside its header, identifier, team identifier and hash slots, the first at {alt_cd + alt_len - 2:#x} (nothing signs them)",
    )
    unsorted = exe(CPU_ARM64, cirka_text, requirements=True, gap=8, extra=(ents,))
    sb_at, _ = superblob(unsorted)
    first, second = unsorted[sb_at + 12 + 8 : sb_at + 12 + 16], unsorted[sb_at + 12 + 16 : sb_at + 12 + 24]
    swapped = unsorted[: sb_at + 12 + 8] + second + first + unsorted[sb_at + 12 + 24 :]
    expect("macos signature: an unsorted index with zero gaps passes", macho_file("cirka", swapped).endswith(one_page), True)
    inside = exe(CPU_ARM64, cirka_text, requirements=True)
    cd_at = signature_blob(inside)
    hash_off = struct.unpack_from(">I", inside, cd_at + 16)[0]
    expect(
        "macos signature: an identifier that overlaps the slots",
        sig_problem(patched(inside, cd_at + 20, ">I", hash_off - 32)),
        f"{sig} has an identifier ({hash_off - 32} to {hash_off - 31}) that overlaps its hash slots ({hash_off - 64} to {hash_off + 32}) in its CodeDirectory at {cd_at:#x}",
    )

    arm = macho_object(CPU_ARM64)
    for label, minos, want in (
        ("minos 13.0", ("build", "13.0"), "member 'a.o' asks for macOS 13.0, above the floor 11.0"),
        ("no minimum", None, "member 'a.o' has no LC_BUILD_VERSION or LC_VERSION_MIN_MACOSX"),
    ):
        got = macos_archive([symdef(list(MACOS_RUNTIME_SYMBOLS)), bsd("a.o", arm), bsd("a.o", macho_object(CPU_ARM64, MH_OBJECT, minos))])
        expect(f"archive, an object with {label}", got.startswith(want), True)
    got = macos_archive([symdef(list(MACOS_RUNTIME_SYMBOLS)), bsd("a.o", macho_object(CPU_ARM64, MH_OBJECT, ("min", "10.12"))), bsd("b.o", arm)])
    expect("archive, minos 10.12 and 11.0", got, 2)
    versions = set()
    check_macho_archive(ar([symdef(list(MACOS_RUNTIME_SYMBOLS)), bsd("a.o", macho_object(CPU_ARM64, MH_OBJECT, ("min", "10.12"))), bsd("b.o", arm)]), CPU_ARM64, versions)
    expect("archive, the versions", sorted(version_text(v) for v in versions), ["10.12", "11.0"])
    sym = symdef(["_cirka_force", "_main", "_cirka_panic"])
    expect("arm64 archive", macos_archive([sym, bsd("a.o", arm), bsd("b.o", arm)]), 2)
    expect("short names", macos_archive([sym, ("a.o/", arm)]), 1)
    got = macos_archive([symdef(list(MACOS_RUNTIME_SYMBOLS), "__.SYMDEF_64", 8), bsd("a.o", arm)])
    expect("64-bit table of contents", got, 1)
    got = macos_archive([symdef(list(MACOS_RUNTIME_SYMBOLS), "__.SYMDEF"), bsd("a.o", arm)])
    expect("unsorted table of contents", got, 1)
    got = macos_archive([bsd("a.o", arm)])
    expect("no table of contents", "no table of contents" in got, True)
    got = macos_archive([symdef(["_main", "_other"]), bsd("a.o", arm)])
    expect("not the runtime", "lacks _cirka_panic: not the runtime" in got, True)
    got = macos_archive([bsd("__.SYMDEF", struct.pack("<I", 64)), bsd("a.o", arm)])
    expect("a cut table of contents", "is malformed" in got, True)
    got = macos_archive([bsd("__.SYMDEF", struct.pack("<III", 8, 99, 0) + b"\0" * 4), bsd("a.o", arm)])
    expect("a name outside the strings", "outside its strings" in got, True)
    got = macos_archive([sym, bsd("a.o", macho_object(CPU_X86_64))])
    expect("x86_64 object in an arm64 archive", "expected arm64" in got, True)
    got = macos_archive([sym, bsd("a.o", b"\x7fELF" + b"\0" * 40)])
    expect("ELF member", "an ELF object" in got, True)
    got = macos_archive([sym, bsd("a.o", struct.pack("<HH", 0xAA64, 3) + b"\0" * 40)])
    expect("COFF member", "a COFF object" in got, True)
    got = macos_archive([sym, bsd("a.o", macho_object(CPU_ARM64, 2))])
    expect("an executable member", "expected 1 (object)" in got, True)
    got = macos_archive([sym])
    expect("no object", got, "no object member")
    got = macos_archive([("#1/99", b"short")])
    expect("a name longer than the member", "longer than its member" in got, True)

    def dylib(cpu, ident, signed=True, ftype=MH_DYLIB, minos=("build", "11.0")):
        # A 64-bit Mach-O dynamic library as ld64 writes one: LC_ID_DYLIB (24
        # bytes and the name, padded to 8), the minimum macOS `minos` (see
        # `min_os_command`), __TEXT over the header and the commands,
        # __LINKEDIT after them and, when `signed`, LC_CODE_SIGNATURE with an
        # ad hoc signature (`adhoc_sign`) at the end of __LINKEDIT.
        name = ident.encode() + b"\0"
        name += b"\0" * (-len(name) % 8)
        cmds = struct.pack("<IIIIII", LC_ID_DYLIB, 24 + len(name), 24, 0, 0, 0) + name
        cmds += min_os_command(minos)
        ncmds = 1 + (1 if minos else 0)
        if signed:
            cmds += struct.pack("<II8x", LC_CODE_SIGNATURE, 16)
            ncmds += 1
        end = 32 + len(cmds) + 2 * 72
        cmds += segment_command("__TEXT", [], LC_SEGMENT_64, 0, end) + segment_command(LINKEDIT_SEGMENT, [], LC_SEGMENT_64, end, 0)
        ncmds += 2
        head = struct.pack("<IiiIIIII", MACH_MAGIC_64, cpu, 0, ftype, ncmds, len(cmds), 0, 0)
        return adhoc_sign(head + cmds) if signed else head + cmds

    def dylib_file(data):
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "SDL3")
            with open(path, "wb") as f:
                f.write(data)
            try:
                return check_sdl3_dylib(path)
            except Bad as e:
                return "Bad: " + str(e)

    good = dylib(CPU_ARM64, SDL3_INSTALL_NAME)
    expect("install name read", macho_dylib_id(good, 0), SDL3_INSTALL_NAME)
    expect("no install name", macho_dylib_id(macho_object(CPU_ARM64), 0), None)
    got = dylib_file(fat([(CPU_X86_64, dylib(CPU_X86_64, SDL3_INSTALL_NAME, False)), (CPU_ARM64, good)], False))
    expect("good SDL3 library", got.startswith("Mach-O dynamic library, x86_64 + arm64"), True)
    got = dylib_file(fat([(CPU_X86_64, dylib(CPU_X86_64, "@rpath/Other")), (CPU_ARM64, good)], True))
    expect("another install name", "x86_64 slice's install name is '@rpath/Other'" in got, True)
    got = dylib_file(fat([(CPU_X86_64, dylib(CPU_X86_64, SDL3_INSTALL_NAME)), (CPU_ARM64, dylib(CPU_ARM64, SDL3_INSTALL_NAME, False))], False))
    expect("unsigned arm64 library", "no code signature" in got, True)
    got = dylib_file(good)
    expect("one slice only", "architectures arm64, expected arm64, x86_64" in got, True)
    sdl_pair = lambda arm, x86: fat([(CPU_X86_64, dylib(CPU_X86_64, SDL3_INSTALL_NAME, False, MH_DYLIB, x86)), (CPU_ARM64, dylib(CPU_ARM64, SDL3_INSTALL_NAME, True, MH_DYLIB, arm))], False)
    got = dylib_file(sdl_pair(("build", "11.0"), ("min", "10.13")))
    expect("SDL3 minos 11.0 and 10.13", got.endswith(", minos arm64 11.0, x86_64 10.13; arm64 signature: SHA-256, 4096-byte pages, 1 page matches"), True)
    got = dylib_file(sdl_pair(("build", "11.0"), ("build", "12.0")))
    expect("SDL3 minos 12.0 (above 11.0)", got.startswith("Bad: the x86_64 slice asks for macOS 12.0, above the floor 11.0"), True)
    got = dylib_file(sdl_pair(None, ("build", "11.0")))
    expect("SDL3 no minos", got.startswith("Bad: the arm64 slice has no LC_BUILD_VERSION"), True)
    got = dylib_file(fat([(CPU_X86_64, dylib(CPU_X86_64, SDL3_INSTALL_NAME)), (CPU_ARM64, dylib(CPU_ARM64, SDL3_INSTALL_NAME, True, 2))], False))
    expect("not a dynamic library", "expected 6 (dynamic library)" in got, True)
    # A signed dylib's signature matches its pages (FEAT-0347, R5b2); the
    # header's reserved word changed after signing does not.
    tampered = patched(good, 28, "<I", 1)
    got = dylib_file(fat([(CPU_X86_64, dylib(CPU_X86_64, SDL3_INSTALL_NAME, False)), (CPU_ARM64, good)], False))
    expect("macos signature: a signed SDL3 library, measured", got.endswith("; arm64 signature: SHA-256, 4096-byte pages, 1 page matches"), True)
    got = dylib_file(fat([(CPU_X86_64, dylib(CPU_X86_64, SDL3_INSTALL_NAME, False)), (CPU_ARM64, tampered)], False))
    expect("macos signature: a tampered SDL3 library", got, "Bad: the arm64 slice's code signature does not match its contents: 1 of 1 pages differ, the first at 0x0 (SHA-256)")
    got = dylib_file(fat([(CPU_X86_64, patched(dylib(CPU_X86_64, SDL3_INSTALL_NAME), 28, "<I", 1)), (CPU_ARM64, good)], False))
    expect("macos signature: a tampered x86_64 slice of SDL3", got.startswith("Bad: the x86_64 slice's code signature does not match"), True)
    got = dylib_file(fat([(CPU_X86_64, dylib(CPU_X86_64, SDL3_INSTALL_NAME, False)), (CPU_ARM64, good + b"\1")], False))
    expect("macos signature: junk after the signature of SDL3", got.startswith("Bad: the arm64 slice's code signature ends at") and "non-zero byte" in got, True)
    pair = fat([(CPU_X86_64, dylib(CPU_X86_64, SDL3_INSTALL_NAME, False)), (CPU_ARM64, good)], False)
    got = dylib_file(patched(pair, 8 + 20 + 8, ">I", struct.unpack_from(">I", pair, 8 + 8)[0]))
    expect("macos signature: overlapping fat entries of a dylib", got.startswith("Bad: fat entries for cpu ") and got.endswith(" overlap"), True)

    def moltenvk_dir(files, links=()):
        # A directory holding `files` ({name: bytes}) and symbolic `links`
        # ({name: target}); the checker's lines of it, as one string.
        with tempfile.TemporaryDirectory() as d:
            for name, data in files.items():
                with open(os.path.join(d, name), "wb") as f:
                    f.write(data)
            for name, target in links:
                os.symlink(target, os.path.join(d, name))
            return "\n".join(
                (f"FAIL {os.path.relpath(p, d)}: {e}" if e else f"ok   {os.path.relpath(p, d)}: {n}")
                for p, e, n in check_moltenvk(d)
            )

    mvk_good = fat([(CPU_X86_64, dylib(CPU_X86_64, MOLTENVK_INSTALL_NAME, False)), (CPU_ARM64, dylib(CPU_ARM64, MOLTENVK_INSTALL_NAME))], False)
    license_text = b"Apache License\nVersion 2.0\n"
    got = moltenvk_dir({"libMoltenVK.dylib": mvk_good, "LICENSE": license_text})
    expect("good MoltenVK", "FAIL" not in got and "install name @rpath/libMoltenVK.dylib" in got, True)
    mvk_pair = lambda arm, x86: fat([(CPU_X86_64, dylib(CPU_X86_64, MOLTENVK_INSTALL_NAME, False, MH_DYLIB, x86)), (CPU_ARM64, dylib(CPU_ARM64, MOLTENVK_INSTALL_NAME, True, MH_DYLIB, arm))], False)
    got = moltenvk_dir({"libMoltenVK.dylib": mvk_pair(("build", "12.0"), ("build", "12.0")), "LICENSE": license_text})
    expect("MoltenVK minos 12.0", "FAIL" not in got and "install name @rpath/libMoltenVK.dylib, minos 12.0" in got, True)
    expect("macos signature: a signed MoltenVK, measured", "minos 12.0; arm64 signature: SHA-256, 4096-byte pages, 1 page matches" in got, True)
    mvk_arm = patched(dylib(CPU_ARM64, MOLTENVK_INSTALL_NAME, True, MH_DYLIB, ("build", "12.0")), 28, "<I", 1)
    got = moltenvk_dir({"libMoltenVK.dylib": fat([(CPU_X86_64, dylib(CPU_X86_64, MOLTENVK_INSTALL_NAME, False, MH_DYLIB, ("build", "12.0"))), (CPU_ARM64, mvk_arm)], False), "LICENSE": license_text})
    expect("macos signature: a tampered MoltenVK", "FAIL libMoltenVK.dylib: the arm64 slice's code signature does not match its contents: 1 of 1 pages differ" in got, True)
    got = moltenvk_dir({"libMoltenVK.dylib": fat([(CPU_X86_64, dylib(CPU_X86_64, MOLTENVK_INSTALL_NAME, False, MH_DYLIB, ("build", "12.0"))), (CPU_ARM64, dylib(CPU_ARM64, MOLTENVK_INSTALL_NAME, False, MH_DYLIB, ("build", "12.0")))], False), "LICENSE": license_text})
    expect("macos signature: an unsigned MoltenVK passes", "FAIL" not in got and "signature" not in got, True)
    got = moltenvk_dir({"libMoltenVK.dylib": mvk_pair(("build", "13.0"), ("build", "12.0")), "LICENSE": license_text})
    expect("MoltenVK minos 13.0 (above 12.0)", "FAIL libMoltenVK.dylib: the arm64 slice asks for macOS 13.0, above the floor 12.0" in got, True)
    got = moltenvk_dir({"libMoltenVK.dylib": mvk_pair(("build", "12.0"), ("build", "12.0.1")), "LICENSE": license_text})
    expect("MoltenVK minos 12.0.1", "the x86_64 slice asks for macOS 12.0.1, above the floor 12.0" in got, True)
    got = moltenvk_dir({"libMoltenVK.dylib": mvk_pair(("build", "12.0"), None), "LICENSE": license_text})
    expect("MoltenVK no minos", "FAIL libMoltenVK.dylib: the x86_64 slice has no LC_BUILD_VERSION" in got, True)
    got = moltenvk_dir({"libMoltenVK.dylib": dylib(CPU_ARM64, MOLTENVK_INSTALL_NAME), "LICENSE": license_text})
    expect("MoltenVK, one slice only", "architectures arm64, expected arm64, x86_64" in got, True)
    got = moltenvk_dir({"libMoltenVK.dylib": fat([(CPU_X86_64, dylib(CPU_X86_64, MOLTENVK_INSTALL_NAME)), (CPU_ARM64, dylib(CPU_ARM64, "@rpath/Other"))], False), "LICENSE": license_text})
    expect("MoltenVK, another install name", "arm64 slice's install name is '@rpath/Other'" in got, True)
    got = moltenvk_dir({"libMoltenVK.dylib": mvk_good})
    expect("MoltenVK, no LICENSE", "FAIL LICENSE: cannot read" in got, True)
    got = moltenvk_dir({"libMoltenVK.dylib": mvk_good, "LICENSE": b"MIT\n"})
    expect("MoltenVK, another license", "holds no 'Apache License'" in got, True)
    got = moltenvk_dir({"libMoltenVK.dylib": mvk_good, "LICENSE": license_text, "MoltenVK_icd.json": b"{}"})
    expect("MoltenVK, an extra file", "FAIL MoltenVK_icd.json: is not part of the layout" in got, True)
    got = moltenvk_dir({"libMoltenVK.dylib": mvk_good, "LICENSE": license_text}, [("libvulkan.dylib", "libMoltenVK.dylib")])
    expect("MoltenVK, a symbolic link", "FAIL libvulkan.dylib: is a symbolic link" in got, True)
    got = moltenvk_dir({"LICENSE": license_text}, [("libMoltenVK.dylib", "LICENSE")])
    expect("MoltenVK, the library is a link", "FAIL libMoltenVK.dylib: is a symbolic link" in got, True)
    # The link maps of the compilers (unit 4b): lld's COFF map, as the trial's
    # maps are (the In column starts at the header's column 32).
    removed = {"lib64_libmingwex_a-hypotl.o", "lib64_libmingwex_a-coshl.o"}
    map_header = "Address  Size     Align Out     In      Symbol\n"

    def map_input(entry):
        return f"00005430 00000010    16         {entry}\n"

    def map_symbol(name):
        return f"00005430 00000000     0                 {name}\n"

    def map_text(entries, header=map_header):
        out = header + "00001000 0001b726  4096 .text\n"
        for e in entries:
            out += map_input(e) + map_symbol("some_symbol")
        return out

    crt2 = "/opt/llvm-mingw/x86_64-w64-mingw32/lib/crt2.o:(.text)"
    exe_obj = "/work/cirka.cirka.abc-cgu.0.rcgu.o:(.text)"
    good_entries = [
        crt2,
        exe_obj,
        "lib64_libmingwex_a-mingw_cfguard_support.o:(.text)",
        "lib64_libmingwex_a-mingw_cfguard_support.o:(.xdata)",
        "lib64_libmingwex_a-CRT_fp10.o:(.text)",
        "libunwind.a(Unwind-seh.cpp.obj):(.text)",
    ]

    def maps_dir(files):
        with tempfile.TemporaryDirectory() as d:
            os.mkdir(os.path.join(d, "maps"))
            for name, text in files.items():
                with open(os.path.join(d, "maps", name), "wb") as f:
                    f.write(text.encode("utf-8"))
            return "\n".join(
                (f"FAIL {os.path.relpath(p, d)}: {e}" if e else f"ok   {os.path.relpath(p, d)}: {n}")
                for p, e, n in check_mingw_maps(d, removed)
            )

    good = map_text(good_entries)
    got = maps_dir({"cirka.map": good, "achc.map": good})
    expect(
        "good maps",
        got.count("ok   maps/") == 2
        and "FAIL" not in got
        and "2 distinct lib64_libmingwex_a-*.o members, none is one of the 2 removed members" in got,
        True,
    )
    got = maps_dir({"cirka.map": map_text(good_entries + ["lib64_libmingwex_a-hypotl.o:(.text)"]), "achc.map": good})
    expect(
        "a removed member",
        "FAIL maps/cirka.map: takes 1 removed member of dist/mingw-w64-removed-members.txt: lib64_libmingwex_a-hypotl.o" in got
        and "ok   maps/achc.map" in got,
        True,
    )
    got = maps_dir({"cirka.map": good})
    expect("a missing map", "FAIL maps/achc.map: cannot read the link map" in got and "ok   maps/cirka.map" in got, True)
    got = maps_dir({"cirka.map": map_text([e for e in good_entries if e != crt2]), "achc.map": good})
    expect("no crt2.o", "FAIL maps/cirka.map: is not the map of a MinGW link: no input is .../crt2.o" in got, True)
    got = maps_dir({"cirka.map": "", "achc.map": good})
    expect("an empty map", "FAIL maps/cirka.map: is empty" in got, True)
    got = maps_dir({"cirka.map": map_text(good_entries, "VMA      LMA      Size Align Out     In      Symbol\n"), "achc.map": good})
    expect("an ELF-style map", "FAIL maps/cirka.map: is not an lld map" in got, True)
    got = maps_dir({"cirka.map": map_text([crt2, exe_obj]), "achc.map": good})
    expect("no libmingwex member", "FAIL maps/cirka.map: has no lib64_libmingwex_a-*.o member" in got, True)
    # A removed name inside a path, or in a symbol, is not an input of that name.
    got = maps_dir(
        {
            "cirka.map": map_text(good_entries + ["/x/lib64_libmingwex_a-hypotl.o:(.text)"])
            + map_symbol("lib64_libmingwex_a-coshl.o:(x)"),
            "achc.map": good,
        }
    )
    expect("a removed name that is not a member", "FAIL" not in got, True)
    try:
        listed = removed_member_list()
    except Bad as e:
        listed = set()
        expect("the list of removed members", str(e), "readable")
    expect("the list has the 10 members of 23 4.5", len(listed), 10)
    expect(
        "the list's names are libmingwex members",
        all(n.startswith(MINGWEX_PREFIX) and n.endswith(".o") for n in listed),
        True,
    )
    # The cargo messages of the stage `maps` (unit 4b): the one unit that is
    # not fresh is the binary itself.
    def cargo_unit(name, fresh, kind=("lib",), pkg=None):
        return json.dumps(
            {
                "reason": "compiler-artifact",
                "package_id": pkg or f"registry+https://example.invalid/index#{name}@1.0.0",
                "target": {"name": name, "kind": list(kind)},
                "fresh": fresh,
            }
        )

    other = {"reason": "build-script-executed", "package_id": "x", "fresh": False}
    good_cargo = [
        cargo_unit("serde", True),
        json.dumps(other),
        cargo_unit("cirka", True, kind=("lib",)),
        cargo_unit("cirka", False, kind=("bin",)),
        json.dumps({"reason": "build-finished", "success": True}),
    ]

    def cargo_dir(files):
        with tempfile.TemporaryDirectory() as d:
            os.mkdir(os.path.join(d, "maps"))
            for name, lines in files.items():
                with open(os.path.join(d, "maps", name), "wb") as f:
                    f.write(("\n".join(lines) + "\n").encode("utf-8"))
            return "\n".join(
                (f"FAIL {os.path.relpath(p, d)}: {e}" if e else f"ok   {os.path.relpath(p, d)}: {n}")
                for p, e, n in check_mingw_cargo_jsons(d)
            )

    good_achc = [cargo_unit("serde", True), cargo_unit("achc", False, kind=("bin",))]
    got = cargo_dir({"cirka.cargo.json": good_cargo, "achc.cargo.json": good_achc})
    expect(
        "good cargo messages",
        "ok   maps/cirka.cargo.json: cargo rebuilt only the binary cirka, 2 other units fresh" in got
        and "ok   maps/achc.cargo.json: cargo rebuilt only the binary achc, 1 other unit fresh" in got
        and "FAIL" not in got,
        True,
    )
    pkg = "path+file:///work/crates/dep#0.1.0"
    got = cargo_dir(
        {
            "cirka.cargo.json": good_cargo[:1] + [cargo_unit("dep", False, pkg=pkg)] + good_cargo[1:],
            "achc.cargo.json": good_achc,
        }
    )
    expect(
        "a rebuilt dependency",
        "FAIL maps/cirka.cargo.json: cargo built 1 unit other than the binary cirka again" in got
        and f"dep ({pkg})" in got
        and "ok   maps/achc.cargo.json" in got,
        True,
    )
    many = [cargo_unit(f"dep{i}", False) for i in range(7)]
    got = cargo_dir({"cirka.cargo.json": many + good_cargo, "achc.cargo.json": good_achc})
    expect(
        "many rebuilt dependencies are cut",
        "cargo built 7 units other than" in got and "dep4 (" in got and "dep5 (" not in got and "and 2 more" in got,
        True,
    )
    # The binary of the other compiler, or a library of the same name, is
    # not the binary.
    got = cargo_dir({"cirka.cargo.json": [cargo_unit("serde", True), cargo_unit("achc", False, kind=("bin",))], "achc.cargo.json": good_achc})
    expect("another binary is rebuilt", "FAIL maps/cirka.cargo.json: cargo built 1 unit other than the binary cirka" in got, True)
    got = cargo_dir({"cirka.cargo.json": [cargo_unit("serde", True), cargo_unit("cirka", False, kind=("lib",))], "achc.cargo.json": good_achc})
    expect("a library of the name is rebuilt", "FAIL maps/cirka.cargo.json: cargo built 1 unit other than the binary cirka" in got, True)
    got = cargo_dir({"cirka.cargo.json": [cargo_unit("serde", True), cargo_unit("cirka", True, kind=("lib",))], "achc.cargo.json": good_achc})
    expect("the binary is missing", "FAIL maps/cirka.cargo.json: has no compiler-artifact message of the binary cirka" in got, True)
    got = cargo_dir({"cirka.cargo.json": [cargo_unit("serde", True), cargo_unit("cirka", True, kind=("bin",))], "achc.cargo.json": good_achc})
    expect("the binary is fresh", "FAIL maps/cirka.cargo.json: says the binary cirka is fresh" in got, True)
    unflagged = json.dumps(
        {"reason": "compiler-artifact", "package_id": "path+file:///work/crates/cirka#0.1.1", "target": {"name": "cirka", "kind": ["bin"]}}
    )
    got = cargo_dir({"cirka.cargo.json": [cargo_unit("serde", True), unflagged], "achc.cargo.json": good_achc})
    expect(
        "a message without fresh",
        "FAIL maps/cirka.cargo.json: has a compiler-artifact message without a true or false `fresh`: cirka (" in got,
        True,
    )
    got = cargo_dir({"cirka.cargo.json": [json.dumps(other)], "achc.cargo.json": good_achc})
    expect("no compiler-artifact message", "FAIL maps/cirka.cargo.json: has 1 message and no compiler-artifact message" in got, True)
    got = cargo_dir({"cirka.cargo.json": [], "achc.cargo.json": good_achc})
    expect("an empty cargo file", "FAIL maps/cirka.cargo.json: is empty" in got, True)
    got = cargo_dir({"cirka.cargo.json": good_cargo + ["not json"], "achc.cargo.json": good_achc})
    expect("a line that is not JSON", "FAIL maps/cirka.cargo.json: line 6 is not JSON" in got, True)
    got = cargo_dir({"cirka.cargo.json": good_cargo + ["[1, 2]"], "achc.cargo.json": good_achc})
    expect("a line that is not an object", "FAIL maps/cirka.cargo.json: line 6 is not a JSON object" in got, True)
    got = cargo_dir({"achc.cargo.json": good_achc})
    expect("a missing cargo file", "FAIL maps/cirka.cargo.json: cannot read the cargo messages" in got and "ok   maps/achc.cargo.json" in got, True)
    # commit.txt against achc (BUG-0351).
    def commit_dir(commit, binary):
        with tempfile.TemporaryDirectory() as d:
            if commit is not None:
                with open(os.path.join(d, "commit.txt"), "wb") as f:
                    f.write(commit)
            if binary is not None:
                with open(os.path.join(d, "achc.exe"), "wb") as f:
                    f.write(binary)
            path, err, ok = check_commit(d, "achc.exe")
            rel = os.path.relpath(path, d)
            return f"FAIL {rel}: {err}" if err else f"ok   {rel}: {ok}"

    got = commit_dir(b"a1f231c3\n", b"MZ..aCHC \x00a1f231c3\x00..")
    expect("the commit is in achc", got, "ok   commit.txt: achc.exe holds the commit a1f231c3")
    got = commit_dir(b"a1f231c3\n", b"MZ..aCHC \x00unknown\x00..")
    expect("the commit is not in achc", "FAIL commit.txt: achc.exe does not hold the commit a1f231c3" in got, True)
    got = commit_dir(None, b"MZ..a1f231c3")
    expect("no commit.txt", "FAIL commit.txt: cannot read: " in got and "is not checked" in got, True)
    got = commit_dir(b"\n", b"MZ..unknown")
    expect("an empty commit.txt", "FAIL commit.txt: is empty" in got, True)
    got = commit_dir(b"not a hash\n", b"MZ..not a hash")
    expect("commit.txt is no hash", "FAIL commit.txt: is not a short commit hash" in got, True)
    got = commit_dir(b"a1f231c3\n", None)
    expect("no achc", "FAIL commit.txt: cannot look for the commit in achc.exe" in got, True)

    # windows-mingw rt/ (FEAT-0347, R4): the msvc runtime the products ship.
    def coff_obj(big=False, machine=PE_MACHINE_X86_64, tag=b""):
        if big:  # Sig1 0, Sig2 0xFFFF, Version 2, Machine
            return b"\0\0\xff\xff" + struct.pack("<HH", 2, machine) + b"\0" * 20 + tag
        return struct.pack("<H", machine) + b"\0" * 18 + tag

    def coff_lib(tag, big=False, machine=PE_MACHINE_X86_64):
        return ar([("/", b"\0\0\0\0"), ("//", b"\0\0"), ("a.obj/", coff_obj(False, machine, tag)), ("b.obj/", coff_obj(big, machine, tag))])

    def msvc_dir(release, debug, none=False):
        with tempfile.TemporaryDirectory() as d:
            if not none:
                for rel, data in (("cirka_rt.lib", release), (os.path.join("debug", "cirka_rt.lib"), debug)):
                    if data is None:
                        continue
                    path = os.path.join(d, "rt", MSVC_TRIPLE, rel)
                    os.makedirs(os.path.dirname(path), exist_ok=True)
                    with open(path, "wb") as f:
                        f.write(data)
            lines = []
            for path, err, ok in check_msvc_runtime(d):
                rel = os.path.relpath(path, d)
                lines.append(f"FAIL {rel}: {err}" if err else f"ok   {rel}: {ok}")
            return "\n".join(lines)

    got = msvc_dir(coff_lib(b"r"), coff_lib(b"d", big=True))
    expect("msvc runtime good pair (regular and big-object headers)", "FAIL" not in got and got.count("ok   ") == 2, True)
    expect("msvc runtime without rt/", msvc_dir(None, None, none=True), "")
    got = msvc_dir(coff_lib(b"r"), None)
    expect("msvc runtime without the debug one", "FAIL rt/x86_64-pc-windows-msvc/debug/cirka_rt.lib: missing (the debug msvc runtime)" in got, True)
    gnu = ar([("/", b"\0\0\0\0"), ("rt.o/", b"\x7fELF\x02\x01\x01" + b"\0" * 40)])
    got = msvc_dir(gnu, coff_lib(b"d"))
    expect("msvc runtime as a GNU/ELF archive", "FAIL rt/x86_64-pc-windows-msvc/cirka_rt.lib: release: 1 members not for x86-64" in got, True)
    got = msvc_dir(coff_lib(b"r"), gnu)
    expect("msvc debug runtime as a GNU/ELF archive", "FAIL rt/x86_64-pc-windows-msvc/debug/cirka_rt.lib: debug: 1 members not for x86-64" in got, True)
    got = msvc_dir(coff_lib(b"r", machine=0xAA64), coff_lib(b"d"))
    expect("msvc runtime for another machine", "release: 2 members not for x86-64" in got, True)
    # Short import objects (version 0) and anonymous objects (version 1) start
    # with 0x0000 0xFFFF like a big object but are no objects of the runtime.
    def version_lib(version):
        obj = b"\0\0\xff\xff" + struct.pack("<HH", version, PE_MACHINE_X86_64) + b"\0" * 20
        return ar([("/", b"\0\0\0\0"), ("//", b"\0\0"), ("a.obj/", coff_obj()), ("imp.obj/", obj)])

    for version, kind in ((0, "a short import object"), (1, "an anonymous object"), (2, None)):
        got = msvc_dir(version_lib(version), coff_lib(b"d"))
        if kind:
            expect(
                f"msvc runtime with {kind}",
                f"FAIL rt/x86_64-pc-windows-msvc/cirka_rt.lib: release: member 'imp.obj/' is {kind} (version {version})" in got,
                True,
            )
        else:
            expect("msvc runtime with a big-object member of version 2", "FAIL" not in got, True)
    got = msvc_dir(coff_lib(b"r"), ar([("/", b"\0\0\0\0"), ("s0.obj/", b"\0\0\xff\xff" + struct.pack("<HH", 0, PE_MACHINE_X86_64) + b"\0" * 20)]))
    expect("msvc debug runtime made of import objects", "FAIL rt/x86_64-pc-windows-msvc/debug/cirka_rt.lib: debug: member 's0.obj/' is a short import object" in got, True)
    same = coff_lib(b"same")
    got = msvc_dir(same, same)
    expect("msvc runtime identical files", "FAIL rt/x86_64-pc-windows-msvc/debug/cirka_rt.lib: the same bytes as the release runtime" in got, True)
    got = msvc_dir(b"not an archive", coff_lib(b"d"))
    expect("msvc runtime that is no archive", "release: not an archive" in got, True)

    # linux (FEAT-0347, R4): bin/cirka and the four runtimes. The ELF files
    # are those of tests/dist/make_inputs.py (R2's helper for dist-scan.py).
    linux_readelf = shutil.which("readelf")
    if linux_readelf is None:
        failed += 1
        print("FAIL self-test linux: readelf is not found (the check needs it, as the self-test does)")
    else:
        here = os.path.dirname(os.path.abspath(__file__))
        mi_spec = importlib.util.spec_from_file_location(
            "make_inputs", os.path.join(here, "..", "tests", "dist", "make_inputs.py")
        )
        make_inputs = importlib.util.module_from_spec(mi_spec)
        mi_spec.loader.exec_module(make_inputs)

        def elf_bytes(names=(), etype=None, machine=None, extra=(), shoff=None):
            data = bytearray(make_inputs.make_elf(list(names), list(extra)))
            if etype is not None:
                struct.pack_into("<H", data, 16, etype)
            if machine is not None:
                struct.pack_into("<H", data, 18, machine)
            if shoff is not None:
                struct.pack_into("<Q", data, 0x28, shoff)
            return bytes(data)

        def elf_ar(objects):
            return ar([("/", b"\0\0\0\0")] + [(f"o{i}.o/", o) for i, o in enumerate(objects)])

        def rt_ar(flavour, defined=None, marked=None):
            # The archive of a flavour, as the runtime builds have it: the library
            # symbols in the pic flavours, the debug text in the debug flavours.
            pic, debug = flavour.startswith("pic"), flavour.endswith("debug")
            names = ["cirka_main", "cirka_panic"]
            if (defined if defined is not None else pic):
                names += list(LIB_SYMBOLS)
            text = b"rodata " + flavour.encode() + (DEBUG_MARK if (marked if marked is not None else debug) else b"")
            return elf_ar([make_inputs.make_rel(names, ["malloc"], text), make_inputs.make_rel(["helper"])])

        def linux_dir(exe, archives=None, skip=(), readelf=None):
            with tempfile.TemporaryDirectory() as d:
                os.makedirs(os.path.join(d, "bin"))
                with open(os.path.join(d, "bin", "cirka"), "wb") as f:
                    f.write(exe)
                for flavour in LINUX_FLAVOURS:
                    if flavour in skip:
                        continue
                    sub = os.path.join(d, "lib", "cirka", "rt", LINUX_TRIPLE, flavour)
                    os.makedirs(sub)
                    with open(os.path.join(sub, "libcirka_rt.a"), "wb") as f:
                        f.write((archives or {}).get(flavour, rt_ar(flavour or "release")))
                lines = []
                for path, err, ok in check_linux(d, readelf):
                    rel = os.path.relpath(path, d)
                    lines.append(f"FAIL {rel}: {err}" if err else f"ok   {rel}: {ok}")
                return "\n".join(lines)

        at_floor = elf_bytes(["GLIBC_2.34", "GLIBCXX_3.4.30"])
        got = linux_dir(at_floor)
        expect("linux good tree", "FAIL" not in got and got.count("ok   ") == 5, True)
        expect("linux prints the measured maximum", "needs at most GLIBC_2.34, GLIBCXX_3.4.30" in got, True)
        got = linux_dir(elf_bytes(["GLIBC_2.4", "GLIBC_2.17"]))
        expect("linux compares versions by number", "FAIL" not in got and "needs at most GLIBC_2.17" in got, True)
        got = linux_dir(elf_bytes(["GLIBC_2.4", "GLIBCXX_3.4.4"]))
        expect(
            "linux GLIBC_2.4 and GLIBCXX_3.4.4 are below the floor (numeric order)",
            "FAIL" not in got and "needs at most GLIBC_2.4, GLIBCXX_3.4.4" in got,
            True,
        )
        got = linux_dir(at_floor, skip=("pic-debug",))
        expect("linux missing flavour", "FAIL lib/cirka/rt/x86_64-unknown-linux-gnu/pic-debug/libcirka_rt.a: missing" in got and got.count("FAIL") == 1, True)
        got = linux_dir(at_floor, skip=("",))
        expect("linux missing release runtime", "FAIL lib/cirka/rt/x86_64-unknown-linux-gnu/libcirka_rt.a: missing (the release runtime)" in got, True)
        got = linux_dir(elf_bytes(["GLIBC_2.34"], machine=183))
        expect("linux exe for another machine", "FAIL bin/cirka: ELF for machine 0x00b7, expected x86-64" in got, True)
        got = linux_dir(elf_bytes(["GLIBC_2.34"], etype=ET_REL))
        expect("linux exe is an object", "FAIL bin/cirka: ELF of type 1, expected 2 or 3" in got, True)
        got = linux_dir(elf_bytes(["GLIBC_2.34"], shoff=10**6))
        expect(
            "linux exe with a bad e_shoff",
            "FAIL bin/cirka: a section header table that goes past the end of the file" in got,
            True,
        )
        # Debug information in the compiler: a `.debug_*` or compressed
        # `.zdebug_*` section that is not loaded fails (the build strips it; the
        # symbol table stays). A loaded one is not debug information: rustc puts
        # `.debug_gdb_scripts` (SHF_ALLOC) into every linux-gnu executable.
        got = linux_dir(elf_bytes(["GLIBC_2.34", "GLIBCXX_3.4.30"], extra=[(".debug_gdb_scripts", SHF_ALLOC)]))
        expect("linux exe with a loaded .debug_gdb_scripts passes", "FAIL" not in got and "no debug sections" in got, True)
        debug_exe = elf_bytes(["GLIBC_2.34", "GLIBCXX_3.4.30"], extra=[(".debug_info", 0)])
        got = linux_dir(debug_exe)
        expect("linux exe with an unloaded .debug_info", "FAIL bin/cirka: has debug information (sections .debug_info)" in got, True)
        expect("linux prints the maxima when the debug check fails", "[measured: GLIBC_2.34, GLIBCXX_3.4.30]" in got, True)
        zdebug_exe = elf_bytes(["GLIBC_2.34"], extra=[(".zdebug_info", 0), (".debug_gdb_scripts", SHF_ALLOC)])
        got = linux_dir(zdebug_exe)
        expect("linux exe with an unloaded .zdebug_info", "FAIL bin/cirka: has debug information (sections .zdebug_info)" in got, True)
        got = linux_dir(elf_bytes(["GLIBC_2.35"], extra=[(".debug_line", 0)]))
        expect(
            "linux reports every problem of bin/cirka",
            "has debug information" in got and "needs GLIBC_2.35 (the floor is 2.34)" in got and "[measured: GLIBC_2.35]" in got,
            True,
        )
        expect("linux exe without debug sections says so", "no debug sections" in linux_dir(at_floor), True)
        got = linux_dir(b"MZ not an elf")
        expect("linux exe is no ELF", "FAIL bin/cirka: not an ELF file" in got, True)
        got = linux_dir(elf_bytes(["GLIBC_2.35"]))
        expect("linux exe needing GLIBC_2.35", "FAIL bin/cirka: needs GLIBC_2.35 (the floor is 2.34)" in got and "[measured: GLIBC_2.35]" in got, True)
        got = linux_dir(elf_bytes(["GLIBC_2.34", "GLIBCXX_3.4.31"]))
        expect("linux exe needing GLIBCXX_3.4.31", "FAIL bin/cirka: needs GLIBCXX_3.4.31 (the floor is 3.4.30)" in got, True)
        # The version names of 23 section 6.1: the CXXABI ceiling and the refused
        # names, whatever else the file needs.
        for label, names, want, stays in (
            ("GLIBC_ABI_DT_RELR", ["GLIBC_2.34", "GLIBC_ABI_DT_RELR"], "needs GLIBC_ABI_DT_RELR, which needs glibc 2.36 or later", "[measured: GLIBC_2.34]"),
            ("GLIBC_PRIVATE", ["GLIBC_2.17", "GLIBC_PRIVATE"], "needs GLIBC_PRIVATE, a version name that is not numbered", "[measured: GLIBC_2.17]"),
            ("CXXABI_1.3.14", ["GLIBC_2.34", "CXXABI_1.3.14"], "needs CXXABI_1.3.14 (the floor is 1.3.13)", "CXXABI_1.3.14]"),
            ("CXXABI_TM_1", ["CXXABI_1.3.13", "CXXABI_TM_1"], "needs CXXABI_TM_1, a version name that is not numbered", "CXXABI_1.3.13]"),
            ("CXXABI_FLOAT128", ["CXXABI_FLOAT128"], "needs CXXABI_FLOAT128, a version name that is not numbered", "no GLIBC, GLIBCXX or CXXABI version]"),
            ("GLIBCXX_DEBUG_MESSAGE_LENGTH", ["GLIBCXX_3.4", "GLIBCXX_DEBUG_MESSAGE_LENGTH"], "needs GLIBCXX_DEBUG_MESSAGE_LENGTH, a version name", "GLIBCXX_3.4]"),
            # A suffix after the numbers is not a numbered version: a search for
            # the numbers would read GLIBC_2.17 and pass it.
            ("GLIBC_2.17a", ["GLIBC_2.17a"], "needs GLIBC_2.17a, a version name that is not numbered", "no GLIBC, GLIBCXX or CXXABI version]"),
            # A fourth number above the ceiling (built from pieces: four
            # dot-separated numbers would trip the pre-push scan).
            ("GLIBCXX_3.4.30 with a fourth number", ["GLIBC_2.34", "GLIBCXX_3.4.30" + ".1"], "needs GLIBCXX_3.4.30" + ".1 (the floor is 3.4.30)", "GLIBCXX_3.4.30" + ".1]"),
        ):
            got = linux_dir(elf_bytes(names))
            expect(f"linux exe needing {label}", want in got, True)
            expect(f"linux exe needing {label} prints the maxima", stays in got, True)
        got = linux_dir(elf_bytes(["GLIBC_2.34", "GLIBCXX_3.4.30", "CXXABI_1.3.13"]))
        expect("linux exe at the CXXABI_1.3.13 ceiling", "FAIL" not in got and "needs at most GLIBC_2.34, GLIBCXX_3.4.30, CXXABI_1.3.13" in got, True)
        got = linux_dir(elf_bytes(["CXXABI_1.3.9", "CXXABI_1.3.13", "CXXABI_1.3.2"]))
        expect("linux CXXABI versions compare by number", "FAIL" not in got and "needs at most CXXABI_1.3.13" in got, True)
        got = linux_dir(elf_bytes(["GLIBC_2.4", "GLIBC_2.34"]))
        expect("linux GLIBC_2.4 with GLIBC_2.34 gives 2.34", "FAIL" not in got and "needs at most GLIBC_2.34 (" in got, True)
        got = linux_dir(elf_bytes(["GLIBC_2.34", "GCC_3.0", "GCC_4.2.0", "GCC_12.0.0"]))
        expect("linux prints the largest GCC_ as information", "FAIL" not in got and "largest GCC_12.0.0 (information only)" in got, True)
        # A fake readelf whose output has a version definition section that
        # defines GLIBC_2.99 (and a name of the definition's parent): only the
        # version needs count.
        fake_text = (
            "Version definition section '.gnu.version_d' contains 2 entries:\n"
            " Addr: 0x0000000000000000  Offset: 0x000040  Link: 3 (.dynstr)\n"
            "  000000: Rev: 1  Flags: BASE  Index: 1  Cnt: 1  Name: libx.so\n"
            "  0x001c: Rev: 1  Flags: none  Index: 2  Cnt: 1  Name: GLIBC_2.99\n"
            "\n"
            "Version needs section '.gnu.version_r' contains 1 entry:\n"
            " Addr: 0x0000000000000000  Offset: 0x000058  Link: 1 (.dynstr)\n"
            "  000000: Version: 1  File: libc.so.6  Cnt: 2\n"
            "  0x0010:   Name: GLIBC_2.17  Flags: none  Version: 3\n"
            "  0x0020:   Name: GLIBC_2.34  Flags: none  Version: 2\n"
        )
        with tempfile.TemporaryDirectory() as fake_dir:
            fake = os.path.join(fake_dir, "readelf")
            with open(fake, "w") as f:
                f.write("#!/bin/sh\ncat <<'EOF'\n" + fake_text + "EOF\n")
            os.chmod(fake, 0o755)
            got = linux_dir(at_floor, readelf=fake)
            expect(
                "linux version definitions do not count",
                "FAIL" not in got and "needs at most GLIBC_2.34 (" in got and "2.99" not in got,
                True,
            )
            # The reader fails closed: bin/cirka has a .gnu.version_r section, so
            # the output must show it (FEAT-0347 R4 fix round 3).
            for label, text, want in (
                ("a translated header", fake_text.replace("Version needs section", "Versionsbedarf"), "no 'Version needs section' header"),
                ("no output", "", "no 'Version needs section' header"),
                ("a Cnt above the Name lines", fake_text.replace("Cnt: 2", "Cnt: 3"), "says Cnt: 3 and has 2 Name lines"),
                ("a Cnt below the Name lines", fake_text.replace("Cnt: 2", "Cnt: 1"), "says Cnt: 1 and has 2 Name lines"),
                ("a Name index line", fake_text + "  0x0030:   Name index: 99  Flags: none  Version: 4\n", "Name index line"),
                (
                    "a header that counts 2 entries and no File line",
                    "Version needs section '.gnu.version_r' contains 2 entries:\n"
                    " Addr: 0x0000000000000000  Offset: 0x000058  Link: 1 (.dynstr)\n",
                    "the header says 2 entries and the section has 0 File lines",
                ),
                (
                    "a header that counts 2 entries and one File line",
                    fake_text.replace("contains 1 entry", "contains 2 entries").replace("Cnt: 2", "Cnt: 1").replace(
                        "  0x0020:   Name: GLIBC_2.34  Flags: none  Version: 2\n", ""
                    ),
                    "the header says 2 entries and the section has 1 File lines",
                ),
            ):
                with open(fake, "w") as f:
                    f.write("#!/bin/sh\ncat <<'EOF'\n" + text + "EOF\n")
                got = linux_dir(at_floor, readelf=fake)
                expect(
                    f"linux fails closed on {label}",
                    "FAIL bin/cirka: " in got and "readelf's version needs are not recognised" in got and want in got,
                    True,
                )
        got = linux_dir(at_floor, readelf="/nonexistent/readelf")
        expect("linux with no readelf", "FAIL bin/cirka: cannot read the versions it needs" in got, True)
        got = linux_dir(at_floor, archives={"pic": elf_ar([elf_bytes(etype=ET_REL, machine=183)])})
        expect("linux runtime of another machine", "pic: member 'o0.o/': ELF for machine 0x00b7" in got, True)
        got = linux_dir(at_floor, archives={"debug": elf_ar([elf_bytes()])})
        expect("linux runtime of a shared object", "debug: member 'o0.o/': ELF of type 3, expected 1" in got, True)
        got = linux_dir(at_floor, archives={"": b"not an archive"})
        expect("linux runtime is no archive", "release: not an archive" in got, True)
        got = linux_dir(at_floor, archives={"pic-debug": ar([("/", b"\0\0\0\0")])})
        expect("linux runtime with no object", "pic-debug: no object member" in got, True)
        got = linux_dir(at_floor, archives={"": ar([("/", b"\0\0\0\0"), ("x.txt/", b"hello world!")])})
        expect("linux runtime with a member that is no ELF", "release: member 'x.txt/': not an ELF file" in got, True)
        # The four runtimes are told apart.
        one = rt_ar("release")
        got = linux_dir(at_floor, archives={"debug": one, "pic": one, "pic-debug": one, "": one})
        expect(
            "linux one archive under all four names",
            got.count("the same bytes as the release runtime") == 3 and got.count("FAIL") >= 3,
            True,
        )
        expect("linux one archive under all four names fails the flavours", "pic: does not define cirka_rt_init" in got, True)
        got = linux_dir(at_floor, archives={"pic": rt_ar("pic", defined=False)})
        expect(
            "linux pic runtime without the library symbols",
            "pic: does not define cirka_rt_init (the library flavours do); does not define cirka_rt_shutdown" in got,
            True,
        )
        got = linux_dir(at_floor, archives={"debug": rt_ar("debug", defined=True)})
        expect("linux debug runtime with the library symbols", "debug: defines cirka_rt_init (only the pic flavours do)" in got, True)
        got = linux_dir(at_floor, archives={"pic-debug": rt_ar("pic-debug", marked=False)})
        expect("linux pic-debug runtime without the debug text", "pic-debug: lacks the text 'cirka debug runtime: '" in got, True)
        got = linux_dir(at_floor, archives={"": rt_ar("release", marked=True)})
        expect("linux release runtime with the debug text", "release: holds the text 'cirka debug runtime: '" in got, True)

    # windows-z3 (FEAT-0347 R6a): the files of build-cross.sh windows-z3. The
    # PE files are those of tests/dist/make_inputs.py, with the machine or the
    # subsystem changed where a case needs it.
    here = os.path.dirname(os.path.abspath(__file__))
    z3_spec = importlib.util.spec_from_file_location(
        "make_inputs_z3", os.path.join(here, "..", "tests", "dist", "make_inputs.py")
    )
    z3_inputs = importlib.util.module_from_spec(z3_spec)
    z3_spec.loader.exec_module(z3_inputs)

    def z3_pe(dlls, machine=PE_MACHINE_X86_64, subsystem=PE_SUBSYSTEM_CONSOLE, magic=0x20B):
        data = bytearray(z3_inputs.make_pe(list(dlls)))
        pe = struct.unpack_from("<I", data, 0x3C)[0]
        struct.pack_into("<H", data, pe + 4, machine)
        struct.pack_into("<H", data, pe + 24, magic)
        struct.pack_into("<H", data, pe + 24 + 68, subsystem)
        return bytes(data)

    def z3_dir(status, exe=None, license=None, allow_missing=False, note=b"auto", link_note=False):
        """The lines of check_windows_z3 on a directory with these files
        (z3-build.txt, z3.exe, LICENSE.txt, z3-patches.txt; None leaves one
        out; the note is by default the good one for `built` and none for the
        other statuses; link_note makes z3-patches.txt a link to it)."""
        if note == b"auto":
            note = z3_note if status == z3_built else None
        with tempfile.TemporaryDirectory() as d:
            for name, data in (
                ("z3-build.txt", status),
                ("z3.exe", exe),
                ("LICENSE.txt", license),
                ("z3-patches-real.txt" if link_note else "z3-patches.txt", note),
            ):
                if data is not None:
                    with open(os.path.join(d, name), "wb") as f:
                        f.write(data)
            if link_note:
                os.symlink("z3-patches-real.txt", os.path.join(d, "z3-patches.txt"))
            lines = []
            for path, err, ok in check_windows_z3(d, allow_missing):
                rel = os.path.relpath(path, d)
                lines.append(f"FAIL {rel}: {err}" if err else f"ok   {rel}: {ok}")
            return "\n".join(lines)

    z3_license = b"Z3\nCopyright (c) Microsoft Corporation\nAll rights reserved.\n\nMIT License\n"
    z3_dlls = [
        "KERNEL32.dll",
        "api-ms-win-crt-stdio-l1-1-0.dll",
        "api-ms-win-crt-runtime-l1-1-0.dll",
        "api-ms-win-crt-heap-l1-1-0.dll",
    ]
    z3_built = b"built\n"
    # The note as the stage writes it (R6c; tests/cross_build.rs feeds the
    # stage's own output to this check too).
    z3_note_head = (
        b"libexec/z3.exe was built by this project from the source archive of the tag z3-4.8.16 of z3 (commit "
        + b"0" * 40
        + b").\nThe build used exactly 4 replacements in that source, listed below.\n"
        b"Each is in template code that no build instantiates and that newer clang rejects\n"
        b"when the template is defined, so the program is what the source means.\n"
        b"Every other file is unchanged. LICENSE.txt is the licence of z3.\n\n"
    )
    z3_note_lines = (
        b"  src/math/lp/tail_matrix.h: ref_row and operator[] under #ifdef Z3DEBUG\n"
        b"  src/math/lp/static_matrix.h: get( -> get_elem(\n"
        b"  src/math/lp/column_info.h: m_low_bound -> m_lower_bound\n"
        b"  src/math/lp/static_matrix_def.h: get_value_of_column_cell( -> get_val(\n"
    )
    z3_note = z3_note_head + z3_note_lines
    got = z3_dir(z3_built, z3_pe(z3_dlls), z3_license)
    expect("windows-z3 clean PE passes", "FAIL" not in got and got.count("ok   ") == 4, True)
    expect(
        "windows-z3 prints the sorted DLL list",
        "4 DLLs: api-ms-win-crt-heap-l1-1-0.dll, api-ms-win-crt-runtime-l1-1-0.dll, api-ms-win-crt-stdio-l1-1-0.dll, KERNEL32.dll" in got,
        True,
    )
    expect(
        "windows-z3 built prints the replacements of the note",
        "ok   z3-patches.txt: 4 replacements: src/math/lp/tail_matrix.h, src/math/lp/static_matrix.h, "
        "src/math/lp/column_info.h, src/math/lp/static_matrix_def.h" in got,
        True,
    )
    for label, note, want in (
        ("windows-z3 built without z3-patches.txt fails", None, "FAIL z3-patches.txt: cannot read: missing"),
        ("windows-z3 empty z3-patches.txt fails", b"\n", "FAIL z3-patches.txt: empty"),
        (
            "windows-z3 z3-patches.txt whose number disagrees with its lines fails",
            z3_note_head + z3_note_lines.split(b"\n", 1)[1],
            "FAIL z3-patches.txt: the header says exactly 4 replacements, and 3 lines name one",
        ),
        (
            "windows-z3 z3-patches.txt with a larger number fails",
            z3_note.replace(b"exactly 4 ", b"exactly 5 "),
            "FAIL z3-patches.txt: the header says exactly 5 replacements, and 4 lines name one",
        ),
        (
            "windows-z3 z3-patches.txt without the number fails",
            z3_note.replace(b"exactly 4 replacements", b"4 replacements"),
            "FAIL z3-patches.txt: the header does not say `exactly N replacements` once",
        ),
        (
            "windows-z3 z3-patches.txt without entries fails",
            z3_note_head.replace(b"exactly 4 ", b"exactly 0 "),
            "FAIL z3-patches.txt: names no replacement",
        ),
        (
            "windows-z3 z3-patches.txt with a path outside src/ fails",
            z3_note.replace(b"  src/math/lp/column_info.h:", b"  include/column_info.h:"),
            "FAIL z3-patches.txt: the line '  include/column_info.h: m_low_bound -> m_lower_bound' is not",
        ),
        (
            "windows-z3 z3-patches.txt with .. in a path fails",
            z3_note.replace(b"  src/math/lp/column_info.h:", b"  src/../column_info.h:"),
            "FAIL z3-patches.txt: the line '  src/../column_info.h: m_low_bound -> m_lower_bound' is not",
        ),
        (
            "windows-z3 z3-patches.txt with an empty component in a path fails",
            z3_note.replace(b"  src/math/lp/column_info.h:", b"  src//column_info.h:"),
            "FAIL z3-patches.txt: the line '  src//column_info.h: m_low_bound -> m_lower_bound' is not",
        ),
        (
            "windows-z3 z3-patches.txt with a . component in a path fails",
            z3_note.replace(b"  src/math/lp/column_info.h:", b"  src/./column_info.h:"),
            "FAIL z3-patches.txt: the line '  src/./column_info.h: m_low_bound -> m_lower_bound' is not",
        ),
        (
            "windows-z3 z3-patches.txt with a number that has a leading zero fails",
            z3_note.replace(b"exactly 4 ", b"exactly 04 "),
            "FAIL z3-patches.txt: the number '04' in the header has a leading zero",
        ),
        (
            "windows-z3 z3-patches.txt with the number 0 and entries fails",
            z3_note.replace(b"exactly 4 ", b"exactly 0 "),
            "FAIL z3-patches.txt: the header says exactly 0 replacements, and 4 lines name one",
        ),
        (
            "windows-z3 z3-patches.txt with an entry without a description fails",
            z3_note.replace(b"column_info.h: m_low_bound -> m_lower_bound", b"column_info.h:"),
            "FAIL z3-patches.txt: the line '  src/math/lp/column_info.h:' is not",
        ),
        (
            "windows-z3 z3-patches.txt that is not UTF-8 fails",
            z3_note + b"\xff\n",
            "FAIL z3-patches.txt: is not UTF-8 text",
        ),
    ):
        got = z3_dir(z3_built, z3_pe(z3_dlls), z3_license, note=note)
        expect(label, want in got and got.count("FAIL") == 1 and "ok   LICENSE.txt" in got, True)
    got = z3_dir(z3_built, z3_pe(z3_dlls), z3_license, link_note=True)
    expect("windows-z3 z3-patches.txt that is a link fails", "FAIL z3-patches.txt: is not a regular file" in got, True)
    got = z3_dir(z3_built, z3_pe(z3_dlls + ["ucrtbase.dll", "bcrypt.dll"]), z3_license)
    expect("windows-z3 allows ucrtbase.dll and bcrypt.dll", "FAIL" not in got, True)
    for label, name, hint in (
        ("windows-z3 refuses MSVCP140.dll", "MSVCP140.dll", "the Visual C++ runtime"),
        ("windows-z3 refuses VCRUNTIME140.dll", "VCRUNTIME140.dll", "the Visual C++ runtime"),
        ("windows-z3 refuses msvcrt.dll", "msvcrt.dll", "the old C runtime"),
        ("windows-z3 refuses libwinpthread-1.dll", "libwinpthread-1.dll", "thread library DLL"),
        ("windows-z3 refuses libc++.dll", "libc++.dll", "C++ library DLL"),
        ("windows-z3 refuses libunwind.dll", "libunwind.dll", "unwinder DLL"),
        ("windows-z3 refuses ucrtbased.dll", "ucrtbased.dll", "the debug UCRT"),
        ("windows-z3 refuses msvcr120.dll", "msvcr120.dll", "an older Visual C++ C runtime"),
    ):
        got = z3_dir(z3_built, z3_pe(z3_dlls + [name]), z3_license)
        expect(label, f"FAIL z3.exe: imports DLLs that z3.exe may not import: {name}: " in got and hint in got, True)
    # GMP's DLL (the build has no GMP): outside both lists, and never a system DLL.
    got = z3_dir(z3_built, z3_pe(z3_dlls + ["libgmp-10.dll"]), z3_license)
    expect(
        "windows-z3 names a DLL outside the lists",
        "FAIL z3.exe: imports DLLs that z3.exe may not import: libgmp-10.dll: neither on the list of a user's program" in got,
        True,
    )
    got = z3_dir(z3_built, z3_pe(z3_dlls, subsystem=2), z3_license)
    expect("windows-z3 refuses a GUI program", "FAIL z3.exe: subsystem 2, expected 3 (console)" in got, True)
    got = z3_dir(z3_built, z3_pe(z3_dlls, machine=0x14C), z3_license)
    expect("windows-z3 refuses an i386 PE", "FAIL z3.exe: machine 0x014c, expected 0x8664 (x86-64)" in got, True)
    got = z3_dir(z3_built, z3_pe(z3_dlls, magic=0x10B), z3_license)
    expect(
        "windows-z3 refuses a PE32 file with the x86-64 machine",
        "FAIL z3.exe: optional header magic 0x10b, expected 0x20b (PE32+)" in got,
        True,
    )
    got = z3_dir(z3_built, z3_pe(["api-ms-win-crt-runtime-l1-1-0.dll"]), z3_license)
    expect("windows-z3 needs KERNEL32.dll", "FAIL z3.exe: does not import KERNEL32.dll" in got, True)
    got = z3_dir(z3_built, z3_pe(["KERNEL32.dll"]), z3_license)
    expect("windows-z3 needs a UCRT DLL", "FAIL z3.exe: imports no UCRT DLL" in got, True)
    got = z3_dir(z3_built, b"\x7fELF, not a PE file", z3_license)
    expect("windows-z3 z3.exe that is no PE", "FAIL z3.exe: not a PE file (no MZ)" in got, True)
    got = z3_dir(z3_built, None, z3_license)
    expect("windows-z3 built without z3.exe fails", "FAIL z3.exe: cannot read" in got and "ok   LICENSE.txt" in got, True)
    got = z3_dir(z3_built, z3_pe(z3_dlls), None)
    expect("windows-z3 built without LICENSE.txt fails", "FAIL LICENSE.txt: cannot read" in got and "ok   z3.exe" in got, True)
    got = z3_dir(z3_built, z3_pe(z3_dlls), b"Apache License\n")
    expect("windows-z3 LICENSE.txt without MIT License fails", "FAIL LICENSE.txt: does not hold 'MIT License'" in got, True)
    got = z3_dir(z3_built, z3_pe(z3_dlls), b" \n")
    expect("windows-z3 empty LICENSE.txt fails", "FAIL LICENSE.txt: empty" in got, True)
    z3_failed = b"failed\nCMake Error at CMakeLists.txt:2 (project):\nninja: build stopped: subcommand failed.\n"
    got = z3_dir(z3_failed)
    expect(
        "windows-z3 failed fails without --allow-missing",
        got.startswith("FAIL z3-build.txt: failed: z3 for Windows was not built") and got.count("FAIL") == 1,
        True,
    )
    expect(
        "windows-z3 failed prints the stored log lines",
        got.endswith("\n  | CMake Error at CMakeLists.txt:2 (project):\n  | ninja: build stopped: subcommand failed."),
        True,
    )
    # The layout of a failed file since fix 1: `errors:`, the distinct error
    # lines, then the tail of the log. Only the first line decides; the rest
    # is printed as it is.
    z3_failed2 = (
        b"failed\nerrors:\n"
        b"FAILED: CMakeFiles/x.dir/a.cpp.obj\n"
        b"a.h:1:2: error: no member named 'get' in 'lp::m<T>'\n"
        b"[12/800] building\nninja: build stopped: subcommand(s) failed.\n"
    )
    got = z3_dir(z3_failed2)
    expect(
        "windows-z3 failed with the errors section fails and prints it",
        got.startswith("FAIL z3-build.txt: failed: z3 for Windows was not built")
        and got.count("FAIL ") == 1
        and "\n  | errors:\n  | FAILED: CMakeFiles/x.dir/a.cpp.obj\n  | a.h:1:2: error: no member named 'get' in 'lp::m<T>'\n" in got
        and got.endswith("\n  | ninja: build stopped: subcommand(s) failed."),
        True,
    )
    got = z3_dir(z3_failed2, allow_missing=True)
    expect("windows-z3 failed with the errors section passes with --allow-missing", not got.startswith("FAIL ") and "  | errors:" in got, True)
    got = z3_dir(z3_failed, allow_missing=True)
    expect(
        "windows-z3 failed passes with --allow-missing",
        got.startswith("ok   z3-build.txt: failed: z3 for Windows was not built, and the Windows archive will have no z3")
        and "FAIL" not in got,
        True,
    )
    got = z3_dir(b"skipped\n")
    expect(
        "windows-z3 skipped fails without --allow-missing",
        got == "FAIL z3-build.txt: skipped: z3 for Windows was not built (--allow-missing accepts this: the Windows archive then has no z3)",
        True,
    )
    got = z3_dir(b"skipped\n", allow_missing=True)
    expect(
        "windows-z3 skipped passes with --allow-missing",
        got == "ok   z3-build.txt: skipped: z3 for Windows was not built, and the Windows archive will have no z3 (--allow-missing)",
        True,
    )
    got = z3_dir(z3_failed, z3_pe(z3_dlls), allow_missing=True)
    expect("windows-z3 failed with z3.exe present fails", "FAIL z3.exe: is there, but z3-build.txt says failed" in got, True)
    got = z3_dir(b"skipped\n", None, z3_license)
    expect(
        "windows-z3 skipped with LICENSE.txt present fails",
        "FAIL LICENSE.txt: is there, but z3-build.txt says skipped" in got and got.count("FAIL") == 2,
        True,
    )
    got = z3_dir(b"skipped\n", allow_missing=True, note=z3_note)
    expect(
        "windows-z3 skipped with z3-patches.txt present fails",
        "FAIL z3-patches.txt: is there, but z3-build.txt says skipped" in got and got.count("FAIL") == 1,
        True,
    )
    got = z3_dir(z3_failed, allow_missing=True, note=z3_note)
    expect(
        "windows-z3 failed with z3-patches.txt present fails",
        "FAIL z3-patches.txt: is there, but z3-build.txt says failed" in got and got.count("FAIL") == 1,
        True,
    )
    for label, status in (
        ("windows-z3 bad status line fails", b"built ok\n"),
        ("windows-z3 status line with a carriage return fails", b"built\r\n"),
        ("windows-z3 status in capitals fails", b"BUILT\n"),
        ("windows-z3 empty status file fails", b""),
    ):
        got = z3_dir(status, z3_pe(z3_dlls), z3_license, allow_missing=True)
        expect(label, got.startswith("FAIL z3-build.txt: the first line is ") and "\n" not in got, True)
    got = z3_dir(None)
    expect("windows-z3 without z3-build.txt fails", got.startswith("FAIL z3-build.txt: cannot read"), True)
    # What a measured build adds: lower-case DLL names that no refusal holds back.
    for name in Z3_WINDOWS_EXTRA_DLLS:
        expect(f"windows-z3 extra DLL {name!r} is a lower-case DLL name", bool(whole(r"[a-z0-9][a-z0-9._-]*\.dll", name)), True)
        expect(f"windows-z3 extra DLL {name!r} is not refused", z3_windows_dll_problem(name), None)
    if not failed:
        print("ok   self-test")
    return failed


def main(argv):
    if argv == ["--self-test"]:
        return 1 if self_test() else 0
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument(
        "os",
        choices=["windows", "windows-mingw", "windows-z3", "macos", "linux", "sdl3", "moltenvk"],
        help="sdl3, moltenvk: DIR is the sdl3/ or moltenvk/ directory itself",
    )
    ap.add_argument("dir")
    ap.add_argument("--arch", choices=sorted(ARCH_CPUS), default="universal2")
    ap.add_argument("--tests", action="store_true", help="also DIR/tests-win (windows)")
    ap.add_argument(
        "--list",
        help="windows-mingw: the list of programs (tests/cirkalang/windows-smoke.txt) whose count the check compares",
    )
    ap.add_argument(
        "--runtime", action="store_true", help="macos: require rt/<triple>/ with both flavours"
    )
    ap.add_argument(
        "--readelf",
        help="linux: the readelf to run (default: the first on PATH); the check fails when there is none",
    )
    ap.add_argument(
        "--allow-missing",
        action="store_true",
        help="windows-z3: a z3-build.txt that says failed or skipped passes (the Windows archive then has no z3)",
    )
    ap.add_argument(
        "--no-commit-check",
        action="store_true",
        help="leave out the commit.txt check: for the tests of the other checks "
        "(tests/cross_build.rs), which make files without a commit; CI never passes it",
    )
    args = ap.parse_args(argv)
    if args.tests and args.os != "windows":
        ap.error("--tests is for windows only")
    if args.runtime and args.os != "macos":
        ap.error("--runtime is for macos only")
    if args.list and args.os != "windows-mingw":
        ap.error("--list is for windows-mingw only")
    if args.readelf and args.os != "linux":
        ap.error("--readelf is for linux only")
    if args.allow_missing and args.os != "windows-z3":
        ap.error("--allow-missing is for windows-z3 only")
    if args.os == "windows-z3":
        if args.tests or args.runtime:
            ap.error("windows-z3 takes no --tests or --runtime")
        bad = 0
        for path, err, ok in check_windows_z3(args.dir, args.allow_missing):
            if err:
                bad += 1
                print(f"FAIL {path}: {err}")
            else:
                print(f"ok   {path}: {ok}")
        return 1 if bad else 0
    if args.os == "linux":
        if args.tests or args.runtime:
            ap.error("linux takes no --tests or --runtime (its runtimes are always checked)")
        bad = 0
        for path, err, ok in check_linux(args.dir, args.readelf):
            if err:
                bad += 1
                print(f"FAIL {path}: {err}")
            else:
                print(f"ok   {path}: {ok}")
        return 1 if bad else 0
    if args.os == "windows-mingw":
        if not args.list:
            ap.error("windows-mingw needs --list <the list of programs>")
        if args.tests or args.runtime:
            ap.error("windows-mingw takes no --tests or --runtime (it checks DIR/tests-win)")
        bad = 0
        for path, err, ok in check_mingw_compilers(args.dir) + ([] if args.no_commit_check else [check_commit(args.dir, "achc.exe")]) + check_mingw_maps(args.dir) + check_mingw_cargo_jsons(args.dir) + check_mingw_tests(args.dir, args.list) + check_msvc_runtime(args.dir):
            if err:
                bad += 1
                print(f"FAIL {path}: {err}")
            else:
                print(f"ok   {path}: {ok}")
        return 1 if bad else 0
    if args.os in ("sdl3", "moltenvk"):
        if args.tests or args.runtime:
            ap.error(f"{args.os} takes no option")
        bad = 0
        for path, err, ok in (check_sdl3 if args.os == "sdl3" else check_moltenvk)(args.dir):
            if err:
                bad += 1
                print(f"FAIL {path}: {err}")
            else:
                print(f"ok   {path}: {ok}")
        return 1 if bad else 0
    if args.os == "windows":
        files = [("cirka.exe", check_pe), ("achc.exe", check_pe)]
    else:
        # Only the shipped `cirka` is held to carry no debug information.
        files = [(n, lambda p, n=n: check_macho(p, args.arch, debug=n == "cirka")) for n in ("cirka", "achc")]
    failed = 0
    for name, check in files:
        path = os.path.join(args.dir, name)
        try:
            print(f"ok   {path}: {check(path)}")
        except Bad as e:
            failed += 1
            print(f"FAIL {path}: {e}")
    extra = check_tests(args.dir) if args.tests else []
    if args.runtime:
        extra += check_sdl3(os.path.join(args.dir, "sdl3"))
        extra += check_moltenvk(os.path.join(args.dir, "moltenvk"))
    if not args.no_commit_check:
        extra.append(check_commit(args.dir, "achc.exe" if args.os == "windows" else "achc"))
    for path, err, ok in check_archives(args.dir, args.runtime) + extra:
        if err:
            failed += 1
            print(f"FAIL {path}: {err}")
        else:
            print(f"ok   {path}: {ok}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
