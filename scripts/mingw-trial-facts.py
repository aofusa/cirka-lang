#!/usr/bin/env python3
"""Summarises the facts of one form of the mingw-w64 link trial (FEAT-0351,
D2; docs/design/23-distribution.md section 4.2). Run by
scripts/build-mingw-trial.sh; standard library only; nothing is executed.

    python3 -I -B scripts/mingw-trial-facts.py FORM FACTS_DIR MAPS_DIR

FORM is `i` (windows-gnu) or `ii` (msvc objects with mingw-w64's libraries).
FACTS_DIR holds status.tsv (exe, result, attempt, log) and, for each linked
executable, <exe>.imports.txt (the output of `llvm-readobj --coff-imports`,
or of `llvm-objdump -p` when the release has no llvm-readobj).
MAPS_DIR holds the link maps <exe>.map (lld's map of `--Map=`, in lld's own
layout or in link.exe's).

For each linked executable it writes FACTS_DIR/<exe>.origins.tsv: every
symbol of INTEREST that the map defines, with the input it came from
(`archive(member):(section)`), and the symbols of INTEREST that the import
table names, with their DLL. A symbol that comes from a DLL is reached
through an import thunk, which lld's map does not list as an input.

It prints the summary: the counts, the DLLs imported (with the number of
executables), the judgement of each DLL against the list of 23 section 4.2
(allowed: api-ms-win-crt-*, ucrtbase.dll, kernel32.dll, bcrypt.dll; refused:
vcruntime*, msvcp*, msvcrt.dll, libgcc_s_*, libwinpthread-*, libstdc++-*;
anything else is `to decide`), the origins of the symbols of INTEREST over
all executables, and the first error lines of each failed link. The
judgement is information for the reviewer, not a test: the exit status is
0 unless the arguments are wrong.
"""

import os
import re
import sys

FORMS = {"i": "(i) windows-gnu", "ii": "(ii) msvc objects and runtime, mingw-w64 libraries"}

# The symbols whose origin the trial must show (23 section 4.2): the memory
# functions, the stack probe, the TLS pieces, the unwinder and the
# personality, the start-up code, and the C library's math functions
# (BUG-0028).
INTEREST = frozenset(
    """
    memcpy memmove memset memcmp strlen
    __chkstk ___chkstk ___chkstk_ms __chkstk_ms __alloca _alloca _fltused
    _tls_index _tls_used _tls_start _tls_end __dyn_tls_init_callback __xl_a __xl_z
    __emutls_get_address
    __gxx_personality_seh0 __gxx_personality_v0 __C_specific_handler
    __CxxFrameHandler3 __CxxFrameHandler4 cirka_personality
    mainCRTStartup main __main _pei386_runtime_relocator __security_cookie
    sin cos tan asin acos atan atan2 sinh cosh tanh exp exp2 expm1 log log2
    log10 log1p pow sqrt cbrt hypot fma floor ceil trunc round fmod
    """.split()
)
INTEREST_PREFIXES = ("__emutls_v.", "__emutls_t.", "_Unwind_")

ALLOWED_PREFIXES = ("api-ms-win-crt-",)
ALLOWED = frozenset(("ucrtbase.dll", "kernel32.dll", "bcrypt.dll"))
REFUSED_PREFIXES = ("vcruntime", "msvcp", "libgcc_s_", "libwinpthread-", "libstdc++-")
REFUSED = frozenset(("msvcrt.dll",))

# lld's own map: "<addr> <size> <align> " and then 0, 8 or 16 spaces for an
# output section, an input section and a symbol.
LLD_LINE = re.compile(r"^\s*([0-9a-fA-F]+)\s+([0-9a-fA-F]+)\s+(\d+) ( *)(\S.*?)\s*$")
# link.exe's map: " 0001:00000000       name   0000000140001000 f   lib:object".
MS_LINE = re.compile(r"^\s*[0-9a-fA-F]{4}:[0-9a-fA-F]{8}\s+(\S+)\s+[0-9a-fA-F]+\s+(?:[fi]\s+)*(\S+)\s*$")


def interesting(sym):
    return sym in INTEREST or sym.startswith(INTEREST_PREFIXES)


def judge(dll):
    low = dll.lower()
    if low in ALLOWED or low.startswith(ALLOWED_PREFIXES):
        return "allowed"
    if low in REFUSED or low.startswith(REFUSED_PREFIXES):
        return "REFUSED"
    return "to decide"


def read_text(path):
    try:
        with open(path, encoding="utf-8", errors="replace") as f:
            return f.read()
    except OSError:
        return None


def parse_imports(text):
    """{dll: [symbol, ...]} of `llvm-readobj --coff-imports` (delay-loaded
    DLLs too, marked with ` (delay)`), or of `llvm-objdump -p` (its
    `DLL Name:` lines and the `<hint> <name>` lines under them)."""
    dlls = {}
    current = None
    delay = False
    if "DLL Name:" in text:
        for line in text.splitlines():
            s = line.strip()
            if s.startswith("DLL Name:"):
                current = s[len("DLL Name:") :].strip()
                dlls.setdefault(current, [])
            elif current is not None and re.match(r"^\d+\s+\S+$", s):
                dlls[current].append(s.split()[1])
            elif not s and current is not None and dlls[current]:
                current = None
        return dlls
    for line in text.splitlines():
        s = line.strip()
        if s.startswith("Import {"):
            delay = False
        elif s.startswith("DelayImport {"):
            delay = True
        elif s.startswith("Name:") and current is None:
            current = s[len("Name:") :].strip() + (" (delay)" if delay else "")
            dlls.setdefault(current, [])
        elif s.startswith("Symbol:") and current is not None:
            name = s[len("Symbol:") :].strip()
            name = re.sub(r"\s*\(\d+\)$", "", name)
            dlls[current].append(name)
        elif s == "}":
            current = None
    return dlls


def parse_map(text):
    """{symbol: origin} for the symbols of INTEREST that the map defines."""
    found = {}
    current = "?"
    for line in text.splitlines():
        m = LLD_LINE.match(line)
        if m:
            level = len(m.group(4)) // 8
            rest = m.group(5)
            if level == 1 or ":(" in rest:
                current = rest
            elif level >= 2 and interesting(rest):
                found.setdefault(rest, current)
            continue
        m = MS_LINE.match(line)
        if m and interesting(m.group(1)):
            found.setdefault(m.group(1), m.group(2))
    return found


def first_errors(path, limit=4):
    text = read_text(path) or ""
    lines = [l.strip() for l in text.splitlines() if re.search(r"error|undefined", l, re.I)]
    if not lines:
        lines = [l.strip() for l in text.splitlines() if l.strip()][-limit:]
    return lines[:limit]


def main(argv):
    if len(argv) != 3 or argv[0] not in FORMS:
        print("usage: mingw-trial-facts.py <i|ii> FACTS_DIR MAPS_DIR", file=sys.stderr)
        return 2
    form, facts, maps = argv
    status = []
    text = read_text(os.path.join(facts, "status.tsv")) or ""
    for line in text.splitlines():
        if not line.strip() or line.startswith("#"):
            continue
        cols = line.split("\t")
        if len(cols) == 4:
            status.append(cols)
    linked = [c for c in status if c[1] == "linked"]
    failed = [c for c in status if c[1] == "failed"]
    no_ir = [c for c in status if c[1] == "no-ir"]
    shim = [c for c in linked if c[2] == "shim"]
    dll_count = {}
    origin_count = {}
    no_map = []
    for exe, _, _, _ in linked:
        imports = parse_imports(read_text(os.path.join(facts, exe + ".imports.txt")) or "")
        for dll in imports:
            dll_count[dll] = dll_count.get(dll, 0) + 1
        maptext = read_text(os.path.join(maps, exe + ".map"))
        origins = parse_map(maptext) if maptext is not None else {}
        if maptext is None:
            no_map.append(exe)
        rows = sorted(origins.items())
        for dll, syms in sorted(imports.items()):
            for s in syms:
                if interesting(s) and s not in origins:
                    rows.append((s, "dll:" + dll))
        with open(os.path.join(facts, exe + ".origins.tsv"), "w", encoding="utf-8") as f:
            f.write("# symbol\torigin\n")
            for sym, origin in rows:
                f.write(f"{sym}\t{origin}\n")
                key = (sym, re.sub(r"^.*[/\\]", "", origin))
                origin_count[key] = origin_count.get(key, 0) + 1
    out = []
    out.append(f"# {FORMS[form]}")
    out.append(
        f"executables: {len(linked)} linked ({len(shim)} with the shim of __chkstk/_fltused), "
        f"{len(failed)} failed, {len(no_ir)} without IR"
    )
    out.append("")
    out.append("## DLLs imported (executables; judgement against 23 section 4.2)")
    for dll, n in sorted(dll_count.items(), key=lambda kv: (-kv[1], kv[0].lower())):
        out.append(f"{n:5d}  {dll}  [{judge(dll.replace(' (delay)', ''))}]")
    refused = sorted(d for d in dll_count if judge(d.replace(" (delay)", "")) == "REFUSED")
    decide = sorted(d for d in dll_count if judge(d.replace(" (delay)", "")) == "to decide")
    out.append("refused: " + (", ".join(refused) or "none"))
    out.append("to decide: " + (", ".join(decide) or "none"))
    out.append("")
    out.append("## Where the symbols come from (symbol, origin, executables)")
    for (sym, origin), n in sorted(origin_count.items()):
        out.append(f"{sym}\t{origin}\t{n}")
    if no_map:
        out.append("no map for: " + ", ".join(no_map))
    if failed or no_ir:
        out.append("")
        out.append("## Failures")
        for exe, result, attempt, log in failed + no_ir:
            out.append(f"{exe}: {result} ({attempt}), log {log}")
            for l in first_errors(os.path.join(os.path.dirname(os.path.dirname(facts)), log)):
                out.append(f"    {l}")
    if shim:
        out.append("")
        out.append("## Linked only with the shim (the first attempt's errors)")
        for exe, _, _, log in shim:
            out.append(f"{exe}: log {log}")
            for l in first_errors(os.path.join(os.path.dirname(os.path.dirname(facts)), log)):
                out.append(f"    {l}")
    print("\n".join(out))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
