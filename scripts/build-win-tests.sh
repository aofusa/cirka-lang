#!/usr/bin/env bash
# Builds the Windows test binaries (FEAT-0054, ADR-284,
# docs/design/15-gpu-and-remote.md §3.3): run by the `tests` stage of
# docker/Dockerfile.windows (scripts/build-cross.sh windows --tests), on
# Linux. Nothing here runs a Windows program; scripts/win-run-tests.ps1
# runs them on the Windows host.
#
#   scripts/build-win-tests.sh OUT
#
# Needs (the stage sets them):
#   CIRKA_CLANG            clang of the LLVM of the generated IR
#   CIRKA_WINDOWS_SDK_DIR  the MSVC CRT and the Windows SDK (xwin's layout)
#   CIRKA_RUNTIME_DIR      the runtime: x86_64-pc-windows-msvc/cirka_rt.lib
#                          and .../debug/cirka_rt.lib
#   CIRKA_BIN              the Linux `cirka` (default target/release/cirka)
#   SDL3_DIR               SDL3's MSVC development package, unpacked: its
#                          include/SDL3/ and lib/x64/SDL3.{dll,lib}
#                          (the stage fetches and checks SDL3-devel-<version>-VC.zip)
#
# Writes OUT (removed first):
#   bin/<name>.exe          each program of tests/cirkalang/windows-smoke.txt
#                           with the release runtime, and <name>-debug.exe
#                           with the debug runtime; bin/runtime-<crate>.exe,
#                           the unit tests of cirka-runtime
#   expected/<name>.stdout  the expected standard output (the run harness's
#                           file: <name>.windows.stdout if it exists, else
#                           <name>.stdout)
#   stdin/<name>.stdin      the standard input, for the programs with one
#   manifest.tsv            one line per executable, tab separated: name,
#                           executable, expected stdout file, expected exit
#                           code, stdin file, arguments (space separated);
#                           `-` for none. Paths are relative to OUT. Lines
#                           starting with `#` are comments
#   bin/<game>_cui.exe      the CUI app of each game under apps/games-core/*/cui
#                           (solitaire, chess, dungeon, mahjong, shooter, bullet-hell,
#                           platformer; found,
#                           not listed here), built with the release runtime,
#                           and bin/<game>_cui-debug.exe with the debug runtime
#                           (the leak report is the debug runtime's; each case
#                           runs on both) (FEAT-0338, 22-games-2d.md section 10, item 1: the
#                           rules and the state print the same output on
#                           Windows as on Linux). Each case of the app's
#                           tests/cases/ is one manifest line for each runtime, `<game>_cui-<case>` and
#                           `<game>_cui-debug-<case>`,
#                           written by scripts/win-cui-manifest.sh (its header
#                           says how a case becomes a line, which cases are
#                           left out with a `# skipped` comment, and what
#                           Windows does not compare: a case's .stderr)
#   gui/<name>.exe          the SDL3 samples of tests/cirkalang/gui/
#                           (gui_triangle, gui_input_echo, gui_audio_tone;
#                           FEAT-0335, 21-gui-input-audio.md §8.2) and
#                           gui/SDL3.dll beside them. They open a window,
#                           so the manifest does not list them: the main
#                           session starts them in an interactive session.
#                           They link `SDL3.lib` of the package and a
#                           `vulkan.lib` made here by `llvm-dlltool` from
#                           scripts/gen-vulkan-def.sh (an import library for
#                           vulkan-1.dll). gui/solitaire_sdl.exe is the
#                           solitaire's SDL3 program (FEAT-0338), built from
#                           apps/games-core/solitaire/gui/sdl the same way,
#                           gui/chess_sdl.exe the chess's (FEAT-0339,
#                           apps/games-core/chess/gui/sdl),
#                           gui/shooter_sdl.exe the fixed-screen shooter's
#                           (FEAT-0340, apps/games-core/shooter/gui/sdl),
#                           gui/dungeon_sdl.exe the roguelike's (FEAT-0341,
#                           apps/games-core/dungeon/gui/sdl),
#                           gui/bullet_hell_sdl.exe the bullet-hell
#                           shooter's (FEAT-0342,
#                           apps/games-core/bullet-hell/gui/sdl),
#                           gui/platformer_sdl.exe the side-scrolling
#                           platformer's (FEAT-0343,
#                           apps/games-core/platformer/gui/sdl) and
#                           gui/mahjong_sdl.exe the mahjong's (FEAT-0344,
#                           apps/games-core/mahjong/gui/sdl)
#                           layout_check.c is compiled
#                           against SDL3's headers (syntax only: its
#                           `_Static_assert`s check the numbers the library
#                           uses), and a failure fails the script
#
# The programs of the smoke list get no arguments, as in the run harness; a
# CUI app's cases have the arguments of their .args, which must not hold a
# space (scripts/win-cui-manifest.sh fails the build on one); the runner sets
# CIRKA_LEAK_CHECK=1 and CIRKA_STATS=1 as the harness does. A program that
# fails to build is reported, the others are still built, and the script
# then fails.
set -euo pipefail
cd "$(dirname "$0")/.."

out=${1:?usage: scripts/build-win-tests.sh OUT}
triple=x86_64-pc-windows-msvc
list=tests/cirkalang/windows-smoke.txt
cirka=${CIRKA_BIN:-target/release/cirka}
: "${CIRKA_CLANG:?set CIRKA_CLANG}"
: "${CIRKA_WINDOWS_SDK_DIR:?set CIRKA_WINDOWS_SDK_DIR}"
: "${CIRKA_RUNTIME_DIR:?set CIRKA_RUNTIME_DIR}"
: "${SDL3_DIR:?set SDL3_DIR}"
export CIRKA_CLANG CIRKA_WINDOWS_SDK_DIR CIRKA_RUNTIME_DIR
for f in include/SDL3/SDL.h lib/x64/SDL3.dll lib/x64/SDL3.lib; do
    [ -f "$SDL3_DIR/$f" ] || {
        echo "build-win-tests: no $SDL3_DIR/$f (SDL3's MSVC development package)" >&2
        exit 1
    }
done

rm -rf "$out"
mkdir -p "$out/bin" "$out/expected" "$out/stdin"
work=$(mktemp -d)
manifest="$out/manifest.tsv"
printf '# name\texecutable\tstdout\texitcode\tstdin\targs\n' >"$manifest"

# The value of the header line `-- syntax:` of a program (the comment
# lines before the code), as the run harness reads it.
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

failed=()
programs=0
while IFS= read -r line || [ -n "$line" ]; do
    entry=$(printf '%s' "$line" | sed 's/#.*//; s/^[[:space:]]*//; s/[[:space:]]*$//')
    [ -n "$entry" ] || continue
    base="tests/cirkalang/run/$entry"
    src="$base.cirka"
    if [ ! -f "$src" ]; then
        echo "build-win-tests: $list names $entry, but $src does not exist" >&2
        failed+=("$entry")
        continue
    fi
    name=${entry//\//_}
    stdout=$(expect_file "$base" stdout)
    if [ ! -f "$stdout" ]; then
        echo "build-win-tests: $entry has no $stdout" >&2
        failed+=("$entry")
        continue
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
        [ "$runtime" = release ] || exe="$name-$runtime"
        args=(build "--target=$triple" "--runtime=$runtime" "--build-dir=$work/$exe"
            -o "$out/bin/$exe.exe")
        [ -z "$syntax" ] || args+=("--syntax=$syntax")
        echo "==> $exe: $cirka ${args[*]} $src"
        if "$cirka" "${args[@]}" "$src"; then
            printf '%s\t%s\t%s\t%s\t%s\t%s\n' "$exe" "bin/$exe.exe" "expected/$name.stdout" \
                "$code" "$stdin" - >>"$manifest"
            programs=$((programs + 1))
        else
            failed+=("$exe")
        fi
    done
done <"$list"

# The SDL3 samples (FEAT-0335): the headers check, the Vulkan loader's
# import library, and the three programs linked against SDL3.lib and
# vulkan.lib, with SDL3.dll beside them.
gui="$out/gui"
mkdir -p "$gui" "$work/vulkan"
sdk=$CIRKA_WINDOWS_SDK_DIR
echo "==> layout_check.c against $SDL3_DIR/include"
if "$CIRKA_CLANG" --target="$triple" -x c -fsyntax-only \
    -I "$SDL3_DIR/include" \
    -isystem "$sdk/crt/include" -isystem "$sdk/sdk/include/ucrt" \
    -isystem "$sdk/sdk/include/um" -isystem "$sdk/sdk/include/shared" \
    lib/cirkalang/gui/sdl/layout_check.c; then
    echo "layout_check.c: every check holds"
else
    echo "build-win-tests: layout_check.c fails against SDL3's headers" >&2
    failed+=("layout_check.c")
fi
dlltool=${LLVM_DLLTOOL:-$(dirname "$CIRKA_CLANG")/llvm-dlltool}
sh scripts/gen-vulkan-def.sh >"$work/vulkan/vulkan.def"
grep -q '^    vkCreateInstance$' "$work/vulkan/vulkan.def" || {
    echo "build-win-tests: vulkan.def lacks vkCreateInstance" >&2
    exit 1
}
echo "==> vulkan.lib: $(($(wc -l <"$work/vulkan/vulkan.def") - 2)) functions of vulkan-1.dll"
"$dlltool" -m i386:x86-64 -d "$work/vulkan/vulkan.def" -D vulkan-1.dll -l "$work/vulkan/vulkan.lib"
for name in gui_triangle gui_input_echo gui_audio_tone; do
    args=(build "--target=$triple" --runtime=release "--build-dir=$work/$name"
        "-L$SDL3_DIR/lib/x64" "-L$work/vulkan" -o "$gui/$name.exe")
    echo "==> gui/$name: $cirka ${args[*]} tests/cirkalang/gui/$name.cirka"
    "$cirka" "${args[@]}" "tests/cirkalang/gui/$name.cirka" || failed+=("gui/$name")
done
# The SDL3 programs of the games (FEAT-0338 the solitaire, FEAT-0339 the
# chess, FEAT-0340 the fixed-screen shooter, FEAT-0341 the roguelike,
# FEAT-0342 the bullet-hell shooter, FEAT-0343 the side-scrolling
# platformer, FEAT-0344 the mahjong; 22-games-2d.md section 10):
# projects of apps/, linked like the
# samples. The Windows window is not checked, only what the file imports
# (check-cross-artifacts.py, GUI_GAMES). A later game is added to this list
# and to GUI_GAMES.
for entry in solitaire_sdl:apps/games-core/solitaire/gui/sdl chess_sdl:apps/games-core/chess/gui/sdl \
    shooter_sdl:apps/games-core/shooter/gui/sdl dungeon_sdl:apps/games-core/dungeon/gui/sdl \
    bullet_hell_sdl:apps/games-core/bullet-hell/gui/sdl \
    platformer_sdl:apps/games-core/platformer/gui/sdl \
    mahjong_sdl:apps/games-core/mahjong/gui/sdl; do
    game=${entry%%:*}
    game_dir=${entry#*:}
    args=(build "--target=$triple" --runtime=release "--build-dir=$work/$game"
        "-L$SDL3_DIR/lib/x64" "-L$work/vulkan" -o "$gui/$game.exe")
    echo "==> gui/$game: $cirka ${args[*]} $game_dir"
    "$cirka" "${args[@]}" "$game_dir" || failed+=("gui/$game")
done
cp "$SDL3_DIR/lib/x64/SDL3.dll" "$gui/SDL3.dll"

# The CUI app of each game (FEAT-0338, 22-games-2d.md section 10, item 1):
# every project apps/games-core/*/cui, built twice as the smoke programs are:
# bin/<game>_cui.exe with the release runtime (the output of the optimised
# code) and bin/<game>_cui-debug.exe with the debug runtime (the one with the
# leak check, as the apps harness runs its cases), and the manifest line of
# each case for each (names <game>_cui-<case> and <game>_cui-debug-<case>).
# The games are found, not listed: a new game's CUI app is built by being
# there. After both, the manifest is counted as a whole.
cui=0
for game_dir in apps/games-core/*/cui; do
    [ -f "$game_dir/cirka.toml" ] || continue
    game=$(basename "$(dirname "$game_dir")")_cui
    cui=$((cui + 1))
    built=1
    for runtime in release debug; do
        exe=$game
        [ "$runtime" = release ] || exe="$game-debug"
        args=(build "--target=$triple" "--runtime=$runtime" "--build-dir=$work/$exe"
            -o "$out/bin/$exe.exe")
        echo "==> $exe: $cirka ${args[*]} $game_dir"
        if "$cirka" "${args[@]}" "$game_dir"; then
            bash scripts/win-cui-manifest.sh "$exe" "$game_dir/tests/cases" "$out" || failed+=("$exe cases")
        else
            failed+=("$exe")
            built=0
        fi
    done
    if [ "$built" = 1 ]; then
        bash scripts/win-cui-manifest.sh --check "$game" "$game_dir/tests/cases" "$out" || failed+=("$game manifest")
    fi
done
if [ "$cui" = 0 ]; then
    echo "build-win-tests: no apps/games-core/*/cui project" >&2
    failed+=("cui apps")
fi

# The unit tests of the runtime, built as Windows executables with the
# image's +crt-static (`--message-format=json` gives their paths). Each is
# run with `--test-threads=1` (the tests that use descriptors take a lock,
# and the console is shared).
echo "==> cargo xwin test --no-run --release -p cirka-runtime --target $triple"
cargo xwin test --no-run --release --locked -p cirka-runtime --target "$triple" \
    --message-format=json >"$work/rt-tests.json"
units=0
while IFS= read -r exe; do
    [ -n "$exe" ] || continue
    stem=$(basename "$exe" .exe)
    stem=${stem%-*}
    name="runtime-$stem"
    [ ! -e "$out/bin/$name.exe" ] || name="$name-$units"
    cp "$exe" "$out/bin/$name.exe"
    printf '%s\t%s\t%s\t%s\t%s\t%s\n' "$name" "bin/$name.exe" - 0 - --test-threads=1 >>"$manifest"
    units=$((units + 1))
done < <(grep '"reason":"compiler-artifact"' "$work/rt-tests.json" | grep '"test":true' |
    sed -n 's/.*"executable":"\([^"]*\)".*/\1/p')
rm -rf "$work"

echo "==> $out: $programs programs, $cui CUI apps, $units runtime test executables"
if [ "$units" = 0 ]; then
    echo "build-win-tests: no test executable of cirka-runtime in cargo's output" >&2
    failed+=("cirka-runtime tests")
fi
if [ "${#failed[@]}" -gt 0 ]; then
    echo "build-win-tests: failed: ${failed[*]}" >&2
    exit 1
fi
