#!/usr/bin/env bash
# The small trial of the two mingw-w64 (UCRT) link forms (FEAT-0351, D2;
# docs/design/23-distribution.md §4.2). Run by the `trial` stage of
# docker/Dockerfile.windows-mingw-trial (scripts/build-cross.sh
# windows-mingw-trial), on Linux, with the pinned llvm-mingw release of
# dist/pins.toml and no Microsoft file. Nothing here runs a Windows program;
# scripts/win-run-tests.ps1 runs them on the Windows host (-BinDir bin-i,
# -BinDir bin-ii).
#
#   scripts/build-mingw-trial.sh OUT
#
# Needs (the stage sets them):
#   LLVM_MINGW     the unpacked llvm-mingw release ([llvm-mingw] of
#                  dist/pins.toml, UCRT): bin/clang, bin/llvm-readobj (or
#                  bin/llvm-objdump), bin/llvm-nm and the sysroot
#                  x86_64-w64-mingw32/
#   CIRKA_BIN      the Linux `cirka`
#   RT_MSVC        the runtime for x86_64-pc-windows-msvc, as today:
#                  cirka_rt.lib and debug/cirka_rt.lib
#   RT_GNU         the runtime for RT_GNU_TRIPLE: libcirka_rt.a and
#                  debug/libcirka_rt.a
#   RT_GNU_TRIPLE  the Rust triple of RT_GNU (x86_64-pc-windows-gnullvm, or
#                  x86_64-pc-windows-gnu when rustup has no gnullvm std)
#   GNULLVM_DIR    optional: what the stage `gnullvm` made (cirka.exe,
#                  units/*.exe, status.txt and logs)
# They are inputs of the Docker stage and are not for .env (.env.sample lists
# them, commented out).
#
# For each program of tests/cirkalang/windows-smoke.txt and each runtime
# flavour (release, debug), `cirka build --target=x86_64-pc-windows-msvc
# --emit=obj` gives the msvc object and, in its build directory, the msvc IR
# (out.ll). Then:
#
#   (i)  windows-gnu: the msvc IR with its `target triple` line changed to
#        x86_64-w64-windows-gnu (the data layout is the same text; nothing
#        else in the generated IR depends on the environment part of the
#        triple, see FEAT-0351's memo), compiled and linked by llvm-mingw's
#        clang for x86_64-w64-mingw32 with the runtime of RT_GNU_TRIPLE: the
#        link line of 23 §4.3.
#   (ii) the msvc object and cirka_rt.lib (msvc) as today, linked by the
#        same clang for x86_64-w64-mingw32, that is, against mingw-w64's
#        libraries and start-up code (crt2.o) instead of the MSVC CRT. When
#        that fails, a second attempt adds a small object of weak
#        definitions (`__chkstk` as a jump to `___chkstk_ms`, `_fltused`),
#        the two symbols that only the MSVC CRT defines and that msvc code
#        may reference; the summary says which attempt linked.
#
# Both lines put `-lmingwex -lucrt` before the runtime (BUG-0028), and clang
# runs with --no-default-config and the arguments that the driver's
# MINGW_CONFIG_ARGS names (crates/cirka-driver/src/native.rs).
#
# Writes OUT (removed first):
#   bin-i/<name>.exe, bin-ii/<name>.exe
#                       the programs, with the names of build-win-tests.sh's
#                       bin/ (<name>.exe with the release runtime,
#                       <name>-debug.exe with the debug runtime); bin-i also
#                       holds the runtime's unit tests (runtime-<crate>.exe)
#                       when GNULLVM_DIR has them
#   expected/, stdin/   as build-win-tests.sh writes them
#   manifest-i.tsv, manifest-ii.tsv
#                       one manifest per form, with only the programs that
#                       linked in that form, executables named
#                       bin/<name>.exe (the runner's -BinDir picks bin-i or
#                       bin-ii: -BinDir bin-i -Manifest manifest-i.tsv)
#   manifest-units-i.tsv
#                       the runtime's unit tests of bin-i (bin/ names too)
#   gnullvm/cirka.exe   the Linux-built cirka.exe of the stage `gnullvm`, kept
#                       for its import table only (facts/gnullvm/
#                       cirka.exe.imports.txt, 23 §4.4); it is not meant to
#                       be run on the Windows host and no manifest names it
#   facts/              what each executable comes with (read with
#                       llvm-readobj, llvm-nm and the link maps; nothing is
#                       run): facts/<form>/<exe>.imports.txt (the import
#                       table), <exe>.origins.tsv (where memcpy, the stack
#                       probe, the TLS pieces, the unwinder and the math
#                       functions come from), status.tsv, the logs of failed
#                       links, link-line.txt (the clang command and the
#                       ld.lld line it runs, `clang -###`: the BUG-0028 order
#                       as linked),
#                       the full maps of a few programs (maps/*.map.gz), the
#                       TLS directory and the object's directives of the
#                       first program; facts/rt-*.txt (the runtimes'
#                       undefined symbols and their own definitions of the
#                       symbols above); facts/gnullvm/ (cirka.exe's import
#                       table and the logs of the stage `gnullvm`);
#                       facts/summary-i.txt, facts/summary-ii.txt and
#                       facts/summary.txt (scripts/mingw-trial-facts.py);
#                       facts/shipped-dlls.tsv (the llvm-mingw DLLs that an
#                       executable imports, such as libunwind.dll, copied
#                       beside it in bin-i/, bin-ii/ and gnullvm/; the
#                       import itself stays a fact)
#
# A program whose link fails is recorded and the others are still built;
# the script fails only when its inputs are missing or no IR was made at
# all, so that the facts of a failed form still leave the image.
set -euo pipefail
cd "$(dirname "$0")/.."

out=${1:?usage: scripts/build-mingw-trial.sh OUT}
: "${LLVM_MINGW:?set LLVM_MINGW}"
: "${CIRKA_BIN:?set CIRKA_BIN}"
: "${RT_MSVC:?set RT_MSVC}"
: "${RT_GNU:?set RT_GNU}"
: "${RT_GNU_TRIPLE:?set RT_GNU_TRIPLE}"
lm=$LLVM_MINGW
clang="$lm/bin/clang"
readobj="$lm/bin/llvm-readobj"
nm="$lm/bin/llvm-nm"
sysroot="$lm/x86_64-w64-mingw32"
msvc=x86_64-pc-windows-msvc
gnu=x86_64-w64-mingw32
gnu_module=x86_64-w64-windows-gnu
list=tests/cirkalang/windows-smoke.txt
# llvm-objdump -p reads the import table when the release has no
# llvm-readobj (the summary reads both layouts).
if [ -x "$readobj" ]; then
    imports=("$readobj" --coff-imports)
else
    imports=("$lm/bin/llvm-objdump" -p)
fi
for f in "$clang" "${imports[0]}" "$nm" "$CIRKA_BIN" "$RT_MSVC/cirka_rt.lib" "$RT_MSVC/debug/cirka_rt.lib" \
    "$RT_GNU/libcirka_rt.a" "$RT_GNU/debug/libcirka_rt.a" "$sysroot/lib/crt2.o"; do
    [ -e "$f" ] || {
        echo "build-mingw-trial: no $f" >&2
        exit 1
    }
done
# Only llvm-mingw's clang: no SDK, no other clang, no other runtime.
unset CIRKA_WINDOWS_SDK_DIR CIRKA_RUNTIME_DIR
export CIRKA_CLANG="$clang"

rm -rf "$out"
mkdir -p "$out/bin-i" "$out/bin-ii" "$out/expected" "$out/stdin" \
    "$out/facts/i/maps" "$out/facts/ii/maps" "$out/facts/gnullvm"
work=$(mktemp -d)
mkdir -p "$work/maps/i" "$work/maps/ii"
# One manifest per form (manifest-i.tsv, manifest-ii.tsv), with only the
# executables that linked in that form.
for form in i ii; do
    printf '# name\texecutable\tstdout\texitcode\tstdin\targs\n' >"$out/manifest-$form.tsv"
    printf '# exe\tresult\tattempt\tlog\n' >"$out/facts/$form/status.tsv"
done
# The manifest line of the program being linked (set before its links).
mline=""
# The programs whose full link maps are kept (compressed): a small one,
# threads (TLS) and the math functions (BUG-0028).
keep_maps=" v001_fib v001_fib-debug v005_threads v005_threads-debug v006_libm_link v006_libm_link-debug "

# The value of the header line `-- syntax:` of a program, as the run
# harness reads it (the same as build-win-tests.sh).
syntax_of() {
    awk '/^[[:space:]]*$/ { next }
         /^[[:space:]]*--/ { if (sub(/^[[:space:]]*--[[:space:]]*syntax:[[:space:]]*/, "")) { sub(/[[:space:]]+$/, ""); print; exit } next }
         { exit }' "$1"
}

# The expectation file `ext` of a test on Windows: the per-OS file first.
expect_file() {
    if [ -f "$1.windows.$2" ]; then
        echo "$1.windows.$2"
    else
        echo "$1.$2"
    fi
}

# The tools and the pinned release, for the summary.
{
    echo "llvm-mingw: $lm"
    cat "$lm/PINNED" 2>/dev/null || echo "(no PINNED file)"
    "$clang" --version 2>&1 | sed -n 1p
    echo "runtime (i): $RT_GNU_TRIPLE"
    echo "runtime (ii): $msvc (cirka_rt.lib)"
    echo "sysroot: $sysroot"
} >"$out/facts/tools.txt"

# The arguments of llvm-mingw's configuration file that the driver names
# itself (MINGW_CONFIG_ARGS), with no configuration file read.
mingw=(--no-default-config "--target=$gnu" -rtlib=compiler-rt -unwindlib=libunwind -stdlib=libc++
    -fuse-ld=lld "--sysroot=$sysroot")
# The system libraries of the runtime (sys/windows.rs) and the options of
# 23 §4.3.
system=(-lkernel32 -lbcrypt -Wl,--gc-sections -Wl,--subsystem,console)
# The driver's optimisation arguments of `cirka build` (-O2: LLVM -O3).
opt=(-O3 -mllvm -force-ordered-reductions)

# The weak definitions of the second attempt of (ii): only the MSVC CRT
# defines `__chkstk` (mingw's stack probe is `___chkstk_ms`, which probes
# the same way and leaves rsp unchanged) and `_fltused` (a marker that msvc
# code using floating point references).
cat >"$work/msvc-shim.s" <<'EOF'
	.text
	.weak	__chkstk
__chkstk:
	jmp	___chkstk_ms
	.data
	.weak	_fltused
_fltused:
	.long	0x9875
EOF
shim=""
if "$clang" --no-default-config "--target=$gnu" -c "$work/msvc-shim.s" -o "$work/msvc-shim.o" \
    2>"$out/facts/ii/shim-build.log"; then
    shim="$work/msvc-shim.o"
fi

# Records one link: the status line, the log of a failure, the map, and the
# import table of a linked executable.
record() {
    local form=$1 exe=$2 result=$3 attempt=$4 log=$5
    printf '%s\t%s\t%s\t%s\n' "$exe" "$result" "$attempt" "$log" >>"$out/facts/$form/status.tsv"
    if [ "$result" = linked ]; then
        printf '%s\n' "$mline" >>"$out/manifest-$form.tsv"
        "${imports[@]}" "$out/bin-$form/$exe.exe" >"$out/facts/$form/$exe.imports.txt" 2>&1 || true
    fi
}

# facts/<form>/link-line.txt: the clang command, then the ld.lld line that
# clang runs for it (`clang -###` of the same link: the libraries clang adds
# after the user's, such as -lmingw32, the builtins and -lunwind, are only
# there), so that the order as linked can be read from the file.
link_line() {
    local form=$1
    shift
    {
        echo "# clang"
        printf '%q ' "$@"
        echo
        echo "# the same link under -### (clang's own lines: the ld.lld line is the last)"
        "$@" -### 2>&1 </dev/null || true
    } >"$out/facts/$form/link-line.txt"
}

programs=0
first=""
while IFS= read -r line || [ -n "$line" ]; do
    entry=$(printf '%s' "$line" | sed 's/#.*//; s/^[[:space:]]*//; s/[[:space:]]*$//')
    [ -n "$entry" ] || continue
    base="tests/cirkalang/run/$entry"
    src="$base.cirka"
    name=${entry//\//_}
    stdout=$(expect_file "$base" stdout)
    if [ ! -f "$src" ] || [ ! -f "$stdout" ]; then
        echo "build-mingw-trial: $list names $entry, but $src or $stdout does not exist" >&2
        exit 1
    fi
    cp "$stdout" "$out/expected/$name.stdout"
    code=0
    codefile=$(expect_file "$base" exitcode)
    if [ -f "$codefile" ]; then
        code=$(tr -d '[:space:]' <"$codefile")
    fi
    stdin=-
    if [ -f "$base.stdin" ]; then
        cp "$base.stdin" "$out/stdin/$name.stdin"
        stdin="stdin/$name.stdin"
    fi
    syntax=$(syntax_of "$src")
    for runtime in release debug; do
        exe=$name
        sub=""
        [ "$runtime" = release ] || {
            exe="$name-$runtime"
            sub=debug/
        }
        dir="$work/$exe"
        args=(build "--target=$msvc" --emit=obj "--runtime=$runtime" "--build-dir=$dir" -o "$dir/out.obj")
        [ -z "$syntax" ] || args+=("--syntax=$syntax")
        echo "==> $exe: cirka ${args[*]} $src"
        if ! "$CIRKA_BIN" "${args[@]}" "$src" </dev/null >"$work/$exe.cirka.log" 2>&1; then
            cp "$work/$exe.cirka.log" "$out/facts/$exe.cirka.log"
            record i "$exe" no-ir - "facts/$exe.cirka.log"
            record ii "$exe" no-ir - "facts/$exe.cirka.log"
            continue
        fi
        [ -n "$first" ] || first=$exe
        programs=$((programs + 1))
        mline=$(printf '%s\t%s\t%s\t%s\t%s\t%s' "$exe" "bin/$exe.exe" "expected/$name.stdout" \
            "$code" "$stdin" -)

        # (i): the IR for x86_64-w64-windows-gnu, compiled and linked in one
        # clang run as the driver links today.
        sed "s/^target triple = \"$msvc\"\$/target triple = \"$gnu_module\"/" "$dir/out.ll" >"$dir/out-gnu.ll"
        if [ "$(grep -c "^target triple = \"$gnu_module\"\$" "$dir/out-gnu.ll")" != 1 ]; then
            echo "build-mingw-trial: $exe: no line 'target triple = \"$msvc\"' in the IR" >&2
            exit 1
        fi
        cmd=("$clang" "${opt[@]}" "${mingw[@]}" -Wno-override-module "$dir/out-gnu.ll"
            -lmingwex -lucrt "$RT_GNU/${sub}libcirka_rt.a" "${system[@]}"
            "-Wl,--Map=$work/maps/i/$exe.map" -o "$out/bin-i/$exe.exe")
        [ "$exe" != "$first" ] || {
            link_line i "${cmd[@]}"
            diff "$dir/out.ll" "$dir/out-gnu.ll" >"$out/facts/i/retarget.diff" || true
        }
        if "${cmd[@]}" </dev/null >"$work/$exe.i.log" 2>&1; then
            record i "$exe" linked plain -
        else
            cp "$work/$exe.i.log" "$out/facts/i/$exe.link.log"
            record i "$exe" failed plain "facts/i/$exe.link.log"
        fi

        # (ii): the msvc object and runtime, mingw-w64's libraries and
        # start-up code.
        cmd=("$clang" "${mingw[@]}" "$dir/out.obj" -lmingwex -lucrt "$RT_MSVC/${sub}cirka_rt.lib"
            "${system[@]}" "-Wl,--Map=$work/maps/ii/$exe.map" -o "$out/bin-ii/$exe.exe")
        [ "$exe" != "$first" ] || {
            link_line ii "${cmd[@]}"
            "$readobj" --coff-directives "$dir/out.obj" >"$out/facts/ii/$exe.obj-directives.txt" 2>&1 || true
            "$nm" --undefined-only "$dir/out.obj" >"$out/facts/ii/$exe.obj-undefined.txt" 2>&1 || true
        }
        if "${cmd[@]}" </dev/null >"$work/$exe.ii.log" 2>&1; then
            record ii "$exe" linked plain -
        else
            cp "$work/$exe.ii.log" "$out/facts/ii/$exe.link-plain.log"
            if [ -n "$shim" ] && "${cmd[@]:0:$((${#cmd[@]} - 2))}" "$shim" -o "$out/bin-ii/$exe.exe" \
                </dev/null >"$work/$exe.ii-shim.log" 2>&1; then
                record ii "$exe" linked shim "facts/ii/$exe.link-plain.log"
            else
                tried=plain
                if [ -n "$shim" ]; then
                    tried=plain+shim
                    cp "$work/$exe.ii-shim.log" "$out/facts/ii/$exe.link-shim.log"
                fi
                rm -f "$out/bin-ii/$exe.exe"
                record ii "$exe" failed "$tried" "facts/ii/$exe.link-plain.log"
            fi
        fi
    done
done <"$list"

if [ "$programs" = 0 ]; then
    echo "build-mingw-trial: cirka made no IR" >&2
    exit 1
fi

# The TLS directory of the first program of each form.
for form in i ii; do
    if [ -f "$out/bin-$form/$first.exe" ]; then
        "$readobj" --coff-tls-directory "$out/bin-$form/$first.exe" \
            >"$out/facts/$form/$first.tls.txt" 2>&1 || true
    fi
done

# The runtimes' undefined symbols, their directives (msvc), and their own
# definitions of the symbols the summary looks for.
interest='(^|[^A-Za-z0-9_])(_*chkstk[A-Za-z_]*|_fltused|memcpy|memmove|memset|memcmp|strlen|_tls_index|_tls_used|__emutls[A-Za-z_]*|_Unwind_[A-Za-z_]*|__gxx_personality[A-Za-z0-9_]*|__C_specific_handler|__CxxFrameHandler[0-9]*|cbrt|fma|floor|ceil|trunc|round|sqrt|sin|cos|tan|exp|log|pow|fmod)$'
for rt in "msvc:$RT_MSVC/cirka_rt.lib" "msvc-debug:$RT_MSVC/debug/cirka_rt.lib" \
    "gnu:$RT_GNU/libcirka_rt.a" "gnu-debug:$RT_GNU/debug/libcirka_rt.a"; do
    tag=${rt%%:*}
    file=${rt#*:}
    "$nm" --undefined-only --no-sort "$file" 2>/dev/null | awk 'NF == 2 && $1 == "U" { print $2 }' | sort -u \
        >"$out/facts/rt-$tag.undefined.txt" || true
    "$nm" --defined-only --no-sort "$file" 2>/dev/null | awk 'NF >= 3 { print $2 "\t" $3 }' |
        grep -E "$interest" | sort -u >"$out/facts/rt-$tag.defines.txt" || true
done
"$readobj" --coff-directives "$RT_MSVC/cirka_rt.lib" 2>/dev/null | grep -i -E 'defaultlib|directive|/[a-z]+:' |
    sort | uniq -c >"$out/facts/rt-msvc.directives.txt" || true
"$readobj" --coff-directives "$RT_GNU/libcirka_rt.a" 2>/dev/null | grep -i -E 'defaultlib|directive|-[a-z]+:' |
    sort | uniq -c >"$out/facts/rt-gnu.directives.txt" || true

# The runtime's unit tests and cirka.exe of the stage `gnullvm` (optional,
# 23 §4.4).
units=0
manifest_units="$out/manifest-units-i.tsv"
printf '# name\texecutable\tstdout\texitcode\tstdin\targs\n' >"$manifest_units"
if [ -n "${GNULLVM_DIR:-}" ] && [ -d "$GNULLVM_DIR" ]; then
    cp "$GNULLVM_DIR"/*.txt "$GNULLVM_DIR"/*.log "$out/facts/gnullvm/" 2>/dev/null || true
    if [ -f "$GNULLVM_DIR/cirka.exe" ]; then
        mkdir -p "$out/gnullvm"
        cp "$GNULLVM_DIR/cirka.exe" "$out/gnullvm/cirka.exe"
        "${imports[@]}" "$GNULLVM_DIR/cirka.exe" >"$out/facts/gnullvm/cirka.exe.imports.txt" 2>&1 || true
    fi
    for exe in "$GNULLVM_DIR"/units/*.exe; do
        [ -f "$exe" ] || continue
        stem=$(basename "$exe" .exe)
        stem=${stem%-*}
        name="runtime-$stem"
        [ ! -e "$out/bin-i/$name.exe" ] || name="$name-$units"
        cp "$exe" "$out/bin-i/$name.exe"
        "${imports[@]}" "$exe" >"$out/facts/gnullvm/$name.imports.txt" 2>&1 || true
        printf '%s\t%s\t%s\t%s\t%s\t%s\n' "$name" "bin/$name.exe" - 0 - --test-threads=1 >>"$manifest_units"
        units=$((units + 1))
    done
fi

# The DLLs of llvm-mingw that an executable imports (libunwind.dll, for one)
# are copied beside it, so that the Windows run does not stop at 0xC0000135
# (DLL not found) and the two forms can be compared. The import itself stays
# a fact: <exe>.imports.txt and the summaries still list it. System DLLs
# (kernel32, the UCRT's api-ms-win-*) are not in the release and not copied.
ship_dlls() {
    local file=$1 dest=$2 who=$3 dll src dir cand
    while IFS= read -r dll; do
        [ -n "$dll" ] || continue
        src=""
        for dir in "$sysroot/bin" "$lm/bin"; do
            for cand in "$dir/$dll" "$dir/${dll,,}"; do
                if [ -f "$cand" ]; then
                    src=$cand
                    break 2
                fi
            done
        done
        [ -n "$src" ] || continue
        mkdir -p "$out/$dest"
        cp "$src" "$out/$dest/$dll"
        printf '%s\t%s\t%s\t%s\n' "$dest" "$dll" "${src#"$lm"/}" "$who" >>"$work/dlls.raw"
    done < <(grep -E '^[[:space:]]*(DLL )?Name:' "$file" 2>/dev/null |
        sed -E 's/^[[:space:]]*(DLL )?Name:[[:space:]]*//; s/[[:space:]]+$//' | sort -u)
}
: >"$work/dlls.raw"
for form in i ii; do
    for f in "$out/facts/$form"/*.imports.txt; do
        [ -f "$f" ] || continue
        ship_dlls "$f" "bin-$form" "$(basename "$f" .imports.txt)"
    done
done
for f in "$out/facts/gnullvm"/*.imports.txt; do
    [ -f "$f" ] || continue
    exe=$(basename "$f" .imports.txt)
    if [ "$exe" = cirka.exe ]; then dest=gnullvm; else dest=bin-i; fi
    ship_dlls "$f" "$dest" "$exe"
done
{
    printf '# DLLs copied from the llvm-mingw tree beside the executables that import them (Windows run: no 0xC0000135).\n'
    printf '# The import is still a fact: see <exe>.imports.txt and facts/summary-*.txt.\n'
    printf '# dest\tdll\tfrom the llvm-mingw tree\timporters\tfirst importer\n'
    awk -F '\t' '{ k = $1 FS $2 FS $3; n[k]++; if (!(k in f)) f[k] = $4 }
        END { for (k in n) print k "\t" n[k] "\t" f[k] }' "$work/dlls.raw" | sort
} >"$out/facts/shipped-dlls.tsv"

# The summaries, then the full maps of the programs of `keep_maps` only.
for form in i ii; do
    python3 -I -B scripts/mingw-trial-facts.py "$form" "$out/facts/$form" "$work/maps/$form" \
        >"$out/facts/summary-$form.txt"
    for map in "$work/maps/$form"/*.map; do
        [ -f "$map" ] || continue
        exe=$(basename "$map" .map)
        case "$keep_maps" in
            *" $exe "*) gzip -9 -c "$map" >"$out/facts/$form/maps/$exe.map.gz" ;;
        esac
    done
done
{
    cat "$out/facts/tools.txt"
    echo
    echo "programs with IR: $programs; runtime unit tests for (i): $units"
    for form in i ii; do
        echo "($form) linked: $(awk -F '\t' '$2 == "linked"' "$out/facts/$form/status.tsv" | wc -l)," \
            "failed: $(awk -F '\t' '$2 == "failed"' "$out/facts/$form/status.tsv" | wc -l)," \
            "with the shim: $(awk -F '\t' '$2 == "linked" && $3 == "shim"' "$out/facts/$form/status.tsv" | wc -l)"
    done
    echo
    echo "DLLs copied from llvm-mingw (facts/shipped-dlls.tsv): $(grep -vc '^#' "$out/facts/shipped-dlls.tsv" || true)"
    grep -v '^#' "$out/facts/shipped-dlls.tsv" | cut -f1-2 | tr '\t' '/' | sort -u | sed 's/^/  /' || true
    if [ -f "$out/facts/gnullvm/status.txt" ]; then
        echo
        echo "stage gnullvm:"
        cat "$out/facts/gnullvm/status.txt"
    fi
    for f in "$out/facts/gnullvm"/*.imports.txt; do
        [ -f "$f" ] || continue
        echo "$(basename "$f" .imports.txt) imports:" \
            "$(grep -E '^[[:space:]]*(DLL )?Name:' "$f" | sed -E 's/^[[:space:]]*(DLL )?Name:[[:space:]]*//' | sort -u | tr '\n' ' ' || true)"
    done
} >"$out/facts/summary.txt"
rm -rf "$work"
cat "$out/facts/summary.txt"
