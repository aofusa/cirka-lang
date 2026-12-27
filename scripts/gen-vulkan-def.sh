#!/bin/sh
# Writes the module-definition file of the Vulkan loader's import library
# for Windows (FEAT-0335, docs/design/21-gui-input-audio.md §8.2): the
# `.def` that `llvm-dlltool` turns into `vulkan.lib`, so that the programs
# that `link "vulkan"` link against `vulkan-1.dll` (xwin's Windows SDK has
# no Vulkan). Run by scripts/build-win-tests.sh in the `tests` stage of
# docker/Dockerfile.windows; nothing here runs a Windows program.
#
#   sh scripts/gen-vulkan-def.sh [SYS] > vulkan.def
#
# SYS is the bindings (default lib/cirkalang/vulkan/Vulkan/Sys.cirka). The
# list comes from the source, so that a function added to the bindings
# cannot be forgotten: the symbol of each `fn` of an `extern "C" link
# "vulkan"` block, which is its name or, with `= "symbol"`, that symbol.
# The callback helpers (`= "dynamic"` and `= "wrapper"`) are not symbols of
# the library and are left out. The names are sorted and unique; the exit
# status is 1 (with a message) when there is no such block or no function.
#
# The import library lists every function of the bindings, also the
# extension functions that the loader does not export (it only names the
# DLL; the linker records an import only for a function a program calls).
set -eu

if [ "$#" -ge 1 ]; then
    src=$1
else
    src=$(dirname "$0")/../lib/cirkalang/vulkan/Vulkan/Sys.cirka
fi
[ -f "$src" ] || {
    echo "gen-vulkan-def: no $src" >&2
    exit 1
}

names=$(awk '
function finish(d,    name, sym, s) {
    name = d
    sub(/^[ \t]+fn[ \t]+/, "", name)
    sub(/[ \t]*\(.*/, "", name)
    sym = name
    if (match(d, /=[ \t]*"[^"]*"[ \t]*;[ \t]*$/)) {
        s = substr(d, RSTART, RLENGTH)
        sub(/^=[ \t]*"/, "", s)
        sub(/"[ \t]*;[ \t]*$/, "", s)
        sym = s
    }
    if (sym == "dynamic" || sym == "wrapper") {
        return
    }
    print sym
}
BEGIN { inblock = 0; seen = 0; decl = "" }
/^(private[ \t]+)?extern[ \t]+"C"/ {
    inblock = ($0 ~ /link[ \t]+"vulkan"/)
    if (inblock) {
        seen = 1
    }
    decl = ""
    next
}
/^\}/ {
    inblock = 0
    decl = ""
    next
}
inblock {
    if (decl == "") {
        if ($0 !~ /^[ \t]+fn[ \t]+[A-Za-z_][A-Za-z0-9_]*[ \t]*\(/) {
            next
        }
        decl = $0
    } else {
        decl = decl " " $0
    }
    if (decl ~ /;[ \t]*$/) {
        finish(decl)
        decl = ""
    }
}
END {
    if (!seen) {
        print "gen-vulkan-def: no extern \"C\" link \"vulkan\" block in " FILENAME > "/dev/stderr"
        exit 1
    }
}
' "$src") || exit 1

[ -n "$names" ] || {
    echo "gen-vulkan-def: no function in the vulkan block of $src" >&2
    exit 1
}

printf 'LIBRARY vulkan-1.dll\nEXPORTS\n'
printf '%s\n' "$names" | LC_ALL=C sort -u | sed 's/^/    /'
