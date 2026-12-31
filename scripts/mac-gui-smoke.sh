#!/bin/sh
# Builds and runs the SDL3 samples on a Mac (FEAT-0335, docs/design/
# 21-gui-input-audio.md §8.2 and §8.3, 15-gpu-and-remote.md §3.2.5). CI does
# not run it (it opens a window): the main session runs it on the Mac, in the
# session of a logged-in user, through `scripts/remote.sh mac run`.
#
#   sh scripts/mac-gui-smoke.sh WORK ARTIFACT [NAME...]
#
#   WORK      the work directory, under the repository's `_remote/` (made
#             if it is missing; its results/, runs/, bin/, build/, tmp/ and
#             vulkan/ are replaced). Nothing is written outside it,
#             the ARTIFACT directory (only `chmod u+x` on its `cirka`) and
#             the checkout
#   ARTIFACT  the unpacked artifact `cross-macos` (`scripts/build-cross.sh
#             macos --runtime`): `cirka`, `rt/<triple>/libcirka_rt.a` and
#             `sdl3/` (`SDL3.framework` and `libSDL3.dylib`) and `moltenvk/`
#             (`libMoltenVK.dylib` and its LICENSE)
#   NAME...   the samples to run, of gui_triangle, gui_input_echo and
#             gui_audio_tone, or the solitaire's programs solitaire_sdl,
#             solitaire_reference and solitaire_play (FEAT-0338, below: built
#             and run only when named), or the chess's programs chess_sdl,
#             chess_reference and chess_play (FEAT-0339, the same way), or
#             the fixed-screen shooter's shooter_sdl, shooter_reference and
#             shooter_replay (FEAT-0340, the same way), or the roguelike's
#             dungeon_sdl and dungeon_reference (FEAT-0341, the same way),
#             or the bullet-hell shooter's bullet_hell_sdl,
#             bullet_hell_reference, bullet_hell_replay and
#             bullet_hell_bench (FEAT-0342, the same way), or the
#             side-scrolling platformer's platformer_sdl,
#             platformer_reference and platformer_replay (FEAT-0343, the
#             same way), or the mahjong's mahjong_sdl and mahjong_reference
#             (FEAT-0344, the same way).
#             Without any: gui_triangle, then
#             gui_audio_tone. gui_input_echo is interactive (it prints events
#             until its window is closed): it is built always and run only
#             when named
#
# The Mac needs Apple's clang (the Command Line Tools) and perl (the time
# limits). Neither SDL3 nor Vulkan has to be installed on it; nothing is
# fetched (no network). SDL3 comes from ARTIFACT/sdl3. Vulkan comes one of
# two ways:
# - VULKAN_SDK is set (the directory of the Vulkan SDK for macOS, with
#   lib/libvulkan.dylib): the samples use that SDK's loader and MoltenVK, as
#   they always did;
# - VULKAN_SDK is empty and ARTIFACT/moltenvk/libMoltenVK.dylib exists: the
#   samples link MoltenVK directly, with no loader. The script copies the
#   library twice into <WORK>/vulkan/lib/, as libMoltenVK.dylib (the name dyld
#   looks up through the rpath, from the install name @rpath/libMoltenVK.dylib)
#   and as libvulkan.dylib (so that `-lvulkan` links), sets VULKAN_SDK to
#   <WORK>/vulkan and SDL_VULKAN_LIBRARY to the absolute path of the first
#   copy (SDL opens the file the program linked, so the instance and the
#   surface come from one image), and runs gui_triangle with
#   `--no-validation` (there is no validation layer). The results do not
#   depend on the Mac's environment: every inherited variable whose name
#   starts with VK_ or MVK_ (VK_ICD_FILENAMES, VK_DRIVER_FILES, VK_LAYER_PATH
#   ...) is unset, and the script prints the names, never the values.
# When neither exists, the script stops with a message naming both.
# The line `Vulkan: ...` of the output (and <WORK>/results/vulkan.txt) says
# which way was taken.
#
# Each sample of tests/cirkalang/gui/ is built with the universal2 `cirka`
# of the artifact, as scripts/mac-run-tests.sh builds a program (the runtime
# `rt/<triple>` of this Mac, CIRKA_CLANG=clang, CIRKA_LIB_DIR=<checkout>/lib/
# cirkalang), with `-L` and an rpath for ARTIFACT/sdl3 and for
# $VULKAN_SDK/lib (<WORK>/vulkan/lib on the MoltenVK way), so that `-lSDL3`
# and `-lvulkan` link and both load at run time. SDL3's install name is
# @rpath/SDL3.framework/Versions/A/SDL3.
#
# Runs, each in <WORK>/runs/<name> with no standard input, CIRKA_LEAK_CHECK=1
# and CIRKA_STATS=1, TMPDIR in <WORK>/tmp:
# - gui_triangle: 120 frames (CIRKA_GUI_FRAMES, digits only, sets another
#   number), `--no-validation` when the Vulkan SDK has no validation layer;
#   time limit 90 s. It passes when the exit code is 0 and it wrote
#   gui_triangle.png (copied to <WORK>/results/)
# - gui_audio_tone: time limit 30 s; it passes when the exit code is 0
# - gui_input_echo (only when named): time limit 300 s; it passes when the
#   exit code is 0 (the window was closed)
# - solitaire_sdl (only when named; FEAT-0338, 22-games-2d.md section 10):
#   the windowed solitaire (apps/games-core/solitaire/gui/sdl), unattended:
#   CIRKA_GAME_FRAMES=180 closes the window after 180 drawn frames and
#   CIRKA_GAME_PNG=<its run directory>/solitaire_sdl.png makes it write the
#   last frame's picture, read back from the render target, before the window
#   closes (Game.Run); time limit 120 s. It passes when the exit code is 0
#   and it wrote solitaire_sdl.png (copied to <WORK>/results/). The program
#   never asks for the validation layer, so it needs no flag here. Naming
#   solitaire_sdl also runs solitaire_reference
# - solitaire_reference (run after solitaire_sdl, or when named): the headless
#   app (apps/games-core/solitaire/gui/headless) with `reference PATH`, the
#   CPU's reference picture of the first position (the sdl app's default seed
#   and draw), at the scale 1 and the logical size; no GPU; time limit 120 s.
#   It passes when the exit code is 0 and it wrote solitaire_reference.png
#   (copied to <WORK>/results/). The script does not compare the two
#   pictures: that is done afterwards, off the Mac. The window's picture is
#   the render target (the window's size in pixels), not the screen: whether
#   the window was visible, and whether it can be played with the mouse, this
#   run does not show
# - solitaire_play (only when named): the same windowed program built under
#   this name, with CIRKA_GAME_FRAMES and CIRKA_GAME_PNG unset, played until
#   its window is closed by a person: time limit 300 s; it passes when the
#   exit code is 0. CIRKA_GAME_FRAMES and CIRKA_GAME_PNG are unset for every
#   other run, too
# - chess_sdl, chess_reference, chess_play (only when named; FEAT-0339,
#   22-games-2d.md sections 10 and 12.1.2): the same three for the chess
#   (apps/games-core/chess/gui/sdl and gui/headless), with the same frames,
#   time limits and rules. chess_sdl is the window with its default start
#   (white below, depth 3: nothing moves while nobody plays, so its last
#   frame is the first position), chess_reference is the headless app's
#   `reference PATH` of the same start; naming chess_sdl also runs
#   chess_reference
# - shooter_sdl, shooter_reference (only when named; FEAT-0340,
#   22-games-2d.md section 12.2.1): the fixed-screen shooter's window
#   (apps/games-core/shooter/gui/sdl, seed 1 by default) the same way as
#   solitaire_sdl (180 frames, its PNG, 120 s; exit code 0 and the PNG).
#   The window steps in real time, so the number of steps of 180 frames
#   depends on the machine: its last line `shooter-sdl: seed S, steps K,
#   score C` gives K, and shooter_reference (the headless app,
#   apps/games-core/shooter/gui/headless) then draws `reference PATH 1 K`,
#   the CPU's picture after K steps with nothing pressed from seed 1, the
#   same state. Naming shooter_sdl also runs shooter_reference, after it;
#   without a line of steps, shooter_reference fails without running.
#   shooter_reference named alone draws `reference PATH 1 0` (the first
#   picture). The pictures are not compared here either; whether the sound
#   was heard is not checked
# - shooter_replay (only when named; FEAT-0340, 22-games-2d.md section
#   12.2.1): the shooter's replay app (apps/games-core/shooter/cui, no
#   window and no Vulkan) built for this Mac, run on each case of its
#   tests/cases/ (a file <case>.args) in <WORK>/runs/shooter_replay, with
#   its .stdin (else no input) and the lines of its .args as arguments,
#   time limit 120 s each. A case passes when the standard output is its
#   .stdout (empty without one) and the exit code its .exitcode (0
#   without one), and, for a case with a .stderr, the standard error
#   without the `cirka-stats:` lines is that too. Writes
#   <WORK>/results/shooter_replay.tsv (case, pass|fail); the run passes
#   when every case does (and there is at least one)
# - dungeon_sdl, dungeon_reference (only when named; FEAT-0341,
#   22-games-2d.md section 12.1.3): the roguelike's window
#   (apps/games-core/dungeon/gui/sdl) with no arguments (seed 1, 5 floors,
#   monsters) the same way as solitaire_sdl (180 frames, its PNG, 120 s;
#   exit code 0 and the PNG), and dungeon_reference, the headless app's
#   (apps/games-core/dungeon/gui/headless) `reference PATH` of the same
#   defaults: the CPU's 480 x 270 picture of the start. A game of turns
#   does not change while nothing is pressed, so the window's last frame is
#   the start too. Naming dungeon_sdl also runs dungeon_reference, after
#   it. The pictures are not compared here either. There is no replay and
#   no name for a person to play
# - bullet_hell_sdl, bullet_hell_reference (only when named; FEAT-0342,
#   22-games-2d.md section 12.2.2): the bullet-hell shooter's window
#   (apps/games-core/bullet-hell/gui/sdl, wave 1 by default) the same way as
#   shooter_sdl (180 frames, its PNG, 120 s; exit code 0 and the PNG). The
#   window steps in real time, so the number of steps of 180 frames depends
#   on the machine: its last line `bullet-hell-sdl: wave W, steps K, score
#   C` gives K, and bullet_hell_reference (the headless app,
#   apps/games-core/bullet-hell/gui/headless) then draws `reference PATH 1
#   K`, the CPU's picture after K steps with nothing pressed from wave 1,
#   the same state. Naming bullet_hell_sdl also runs bullet_hell_reference,
#   after it; without a line of steps, bullet_hell_reference fails without
#   running. bullet_hell_reference named alone draws `reference PATH 1 0`
#   (the first picture). The pictures are not compared here either; whether
#   the sound was heard is not checked
# - bullet_hell_replay (only when named; FEAT-0342): the bullet-hell
#   shooter's replay app (apps/games-core/bullet-hell/cui, no window and no
#   Vulkan) built for this Mac and run on each case of its tests/cases/ as
#   shooter_replay is, in <WORK>/runs/bullet_hell_replay; writes
#   <WORK>/results/bullet_hell_replay.tsv. It is integers only, so its
#   output is the same on arm64 as on x86-64
# - bullet_hell_bench (only when named; FEAT-0342, 22-games-2d.md section
#   12.2.2): the frame-time bench bench/bullet-hell (a project) built with
#   -O2 and the release runtime, and run with `600` (frames) under 300 s. It
#   passes when the exit code is 0 and its standard output is the file
#   bench/bullet-hell/expect. When the exit code is not 0 it runs again
#   with `600 cpu` (no GPU: only the step and the scene are timed), and the
#   result is a failure that names the GPU layer's exit code and its first
#   line of standard error (a bug to file); the cpu run's lines are kept
#   all the same. Writes <WORK>/results/bullet_hell_bench.txt: the
#   standard output and the standard error of each run (the `bench:` lines
#   are the times)
# - platformer_sdl, platformer_reference (only when named; FEAT-0343,
#   22-games-2d.md section 12.2.3): the side-scrolling platformer's window
#   (apps/games-core/platformer/gui/sdl, level 1 by default) the same way
#   as bullet_hell_sdl (180 frames, its PNG, 120 s; exit code 0 and the
#   PNG). Its last line `platformer-sdl: level N, steps K, score C` gives
#   K, and platformer_reference (the headless app,
#   apps/games-core/platformer/gui/headless) then draws `reference PATH 1
#   K`, the CPU's picture after K steps with nothing pressed from level 1,
#   the same state (the enemies walk, and the hero dies when one meets it
#   and starts the level again). Naming platformer_sdl also runs
#   platformer_reference, after it; without a line of steps,
#   platformer_reference fails without running. platformer_reference named
#   alone draws `reference PATH 1 0` (the first picture). The pictures are
#   not compared here either; whether the sound was heard is not checked
# - platformer_replay (only when named; FEAT-0343): the platformer's replay
#   app (apps/games-core/platformer/cui, no window and no Vulkan) built for
#   this Mac and run on each case of its tests/cases/ as shooter_replay is,
#   in <WORK>/runs/platformer_replay; writes
#   <WORK>/results/platformer_replay.tsv. It is integers only, so its
#   output is the same on arm64 as on x86-64. There is no bench name: the
#   design has no bench for this game
# - mahjong_sdl, mahjong_reference (only when named; FEAT-0344,
#   22-games-2d.md section 12.1.4): the mahjong's window
#   (apps/games-core/mahjong/gui/sdl) with no arguments (seed 1, dealer
#   seat 0) the same way as dungeon_sdl (180 frames, its PNG, 120 s; exit
#   code 0 and the PNG; it prints nothing at its end), and
#   mahjong_reference, the headless app's
#   (apps/games-core/mahjong/gui/headless) `reference PATH` of the same
#   defaults: the CPU's 480 x 270 picture of the start. With the dealer on
#   seat 0 the hand starts on the player's turn and does not change while
#   nothing is pressed, so the window's last frame is the start too (only
#   when no pointer rests on a tile of the window: the mark would move).
#   Naming mahjong_sdl also runs mahjong_reference, after it; naming
#   mahjong_reference alone runs only that. The pictures are not compared
#   here either. There is no replay and no name for a person to play
# On the SDK way, MoltenVK's ICD file and the SDK's layers are put in
# VK_ICD_FILENAMES, VK_DRIVER_FILES and VK_LAYER_PATH when they are not set
# already.
#
# A sample passes on its exit code (and the PNG): nothing here reads what it
# printed. In particular the audio sample's "underrun 0" is not a pass
# condition: the device's clock and the program's push are not tied, so the
# count of underruns is a measurement, not a result (21-gui-input-audio.md
# §5.5). A leak report of the runtime in the standard error is shown with the
# result but does not fail it (the Vulkan loader and MoltenVK own memory the
# runtime does not see).
#
# Writes <WORK>/results/<name>.build.out, .build.err, .stdout, .stderr and
# .exit, <WORK>/results/gui_triangle.png, solitaire_sdl.png,
# solitaire_reference.png, chess_sdl.png, chess_reference.png,
# shooter_sdl.png and shooter_reference.png, shooter_replay.tsv,
# dungeon_sdl.png and dungeon_reference.png, bullet_hell_sdl.png,
# bullet_hell_reference.png, bullet_hell_replay.tsv,
# bullet_hell_bench.txt, platformer_sdl.png, platformer_reference.png,
# platformer_replay.tsv, mahjong_sdl.png and mahjong_reference.png,
# <WORK>/results/vulkan.txt (the Vulkan way, as the
# `Vulkan:` line says) and <WORK>/results/summary.tsv
# (name, exit code, pass|fail, reason). The last line is `mac-gui-smoke:
# built B of 3; N run: P passed, F failed (results in DIR)` (the games'
# programs are not counted in the 3 builds); the exit status
# is 1 when a build or a run failed, 2 for a wrong use or a missing tool,
# else 0.
#
# Written for macOS's /bin/sh (bash 3.2 in POSIX mode): no arrays, no
# here-documents, no `local`, no GNU options of date, stat, sed or timeout.

LC_ALL=C
export LC_ALL
NO_COLOR=1
export NO_COLOR

usage() {
    echo "usage: sh scripts/mac-gui-smoke.sh WORK ARTIFACT [NAME...]" >&2
}

die() {
    echo "mac-gui-smoke: $*" >&2
    exit 2
}

[ "$#" -ge 2 ] || {
    usage
    exit 2
}
work_arg=$1
art_arg=$2
shift 2

samples="gui_triangle gui_input_echo gui_audio_tone"
# The solitaire (FEAT-0338, 22-games-2d.md section 10): projects of apps/,
# built with the samples' flags and run only when named, like gui_input_echo.
# solitaire_sdl and solitaire_play are the windowed app (gui/sdl) under two
# names, solitaire_reference is the headless app (gui/headless). They are not
# counted in the "of 3" of the last line. The chess (FEAT-0339) is the same
# three under its own names. The fixed-screen shooter (FEAT-0340) has its
# window and its reference, and its replay app run on its cases. The
# roguelike (FEAT-0341) has its window and its reference. The bullet-hell
# shooter (FEAT-0342) has its window, its reference, its replay app and its
# bench. The side-scrolling platformer (FEAT-0343) has its window, its
# reference and its replay app. The mahjong (FEAT-0344) has its window and
# its reference.
games="solitaire_sdl solitaire_reference solitaire_play chess_sdl chess_reference chess_play shooter_sdl shooter_reference shooter_replay dungeon_sdl dungeon_reference bullet_hell_sdl bullet_hell_reference bullet_hell_replay bullet_hell_bench platformer_sdl platformer_reference platformer_replay mahjong_sdl mahjong_reference"
game_dir=apps/games-core/solitaire/gui/sdl
ref_dir=apps/games-core/solitaire/gui/headless
chess_dir=apps/games-core/chess/gui/sdl
chess_ref_dir=apps/games-core/chess/gui/headless
shooter_dir=apps/games-core/shooter/gui/sdl
shooter_ref_dir=apps/games-core/shooter/gui/headless
shooter_cui_dir=apps/games-core/shooter/cui
dungeon_dir=apps/games-core/dungeon/gui/sdl
dungeon_ref_dir=apps/games-core/dungeon/gui/headless
bullet_hell_dir=apps/games-core/bullet-hell/gui/sdl
bullet_hell_ref_dir=apps/games-core/bullet-hell/gui/headless
bullet_hell_cui_dir=apps/games-core/bullet-hell/cui
bullet_hell_bench_dir=bench/bullet-hell
platformer_dir=apps/games-core/platformer/gui/sdl
platformer_ref_dir=apps/games-core/platformer/gui/headless
platformer_cui_dir=apps/games-core/platformer/cui
mahjong_dir=apps/games-core/mahjong/gui/sdl
mahjong_ref_dir=apps/games-core/mahjong/gui/headless
# The steps of the shooter's reference picture: 0 unless shooter_sdl runs,
# whose output gives them.
shooter_steps=0
# The same for the bullet-hell shooter's reference picture.
bullet_hell_steps=0
# And for the side-scrolling platformer's.
platformer_steps=0
# The frames of the unattended windowed run.
game_frames=180
if [ "$#" = 0 ]; then
    to_run="gui_triangle gui_audio_tone"
else
    to_run=
    for want in "$@"; do
        case " $samples $games " in
            *" $want "*) to_run="$to_run $want" ;;
            *) die "unknown sample $want (one of $samples $games)" ;;
        esac
    done
    # The reference picture is made after the window's, to be compared with it.
    case "$to_run " in
        *" solitaire_sdl "*)
            case "$to_run " in
                *" solitaire_reference "*) ;;
                *) to_run="$to_run solitaire_reference" ;;
            esac
            ;;
    esac
    case "$to_run " in
        *" chess_sdl "*)
            case "$to_run " in
                *" chess_reference "*) ;;
                *) to_run="$to_run chess_reference" ;;
            esac
            ;;
    esac
    case "$to_run " in
        *" dungeon_sdl "*)
            case "$to_run " in
                *" dungeon_reference "*) ;;
                *) to_run="$to_run dungeon_reference" ;;
            esac
            ;;
    esac
    case "$to_run " in
        *" mahjong_sdl "*)
            case "$to_run " in
                *" mahjong_reference "*) ;;
                *) to_run="$to_run mahjong_reference" ;;
            esac
            ;;
    esac
    # The shooter's reference takes the window's steps: it runs after it.
    case "$to_run " in
        *" shooter_sdl "*)
            kept=
            for want in $to_run; do
                [ "$want" = shooter_reference ] || kept="$kept $want"
            done
            to_run="$kept shooter_reference"
            shooter_steps=
            ;;
    esac
    # So is the bullet-hell shooter's.
    case "$to_run " in
        *" bullet_hell_sdl "*)
            kept=
            for want in $to_run; do
                [ "$want" = bullet_hell_reference ] || kept="$kept $want"
            done
            to_run="$kept bullet_hell_reference"
            bullet_hell_steps=
            ;;
    esac
    # And the side-scrolling platformer's.
    case "$to_run " in
        *" platformer_sdl "*)
            kept=
            for want in $to_run; do
                [ "$want" = platformer_reference ] || kept="$kept $want"
            done
            to_run="$kept platformer_reference"
            platformer_steps=
            ;;
    esac
fi

# is_game NAME: whether NAME is one of the games' programs.
is_game() {
    case " $games " in
        *" $1 "*) return 0 ;;
    esac
    return 1
}

[ "$(uname -s)" = Darwin ] || die "this runs on macOS only"
case $(uname -m) in
    arm64 | aarch64) triple=aarch64-apple-darwin ;;
    x86_64) triple=x86_64-apple-darwin ;;
    *) die "unknown machine: $(uname -m)" ;;
esac

case $0 in
    */*) script_dir=${0%/*} ;;
    *) script_dir=. ;;
esac
root=$(cd "$script_dir/.." && pwd -P) || die "cannot find the checkout"
cwd=$(pwd -P)

# The work directory: lexically inside <checkout>/_remote/, below it. A
# leading `./` and a trailing `/` are taken off.
while :; do
    case $work_arg in
        ./?*) work_arg=${work_arg#./} ;;
        ?*/) work_arg=${work_arg%/} ;;
        *) break ;;
    esac
done
case $work_arg in
    /*) work=$work_arg ;;
    *) work=$cwd/$work_arg ;;
esac
case $work in
    *..* | *//* | */) die "the work directory has '..', '//' or a trailing '/': $work_arg" ;;
esac
case $work in
    "$root"/_remote/?*) ;;
    *) die "the work directory must be a directory under $root/_remote/" ;;
esac
mkdir -p "$work" || die "cannot make the work directory"
work=$(cd "$work" && pwd -P) || die "cannot enter the work directory"
case $work in
    "$root"/_remote/?*) ;;
    *) die "the work directory resolves outside $root/_remote/" ;;
esac

# From here on, every temporary file is inside the work directory.
rm -rf "${work:?}/results" "${work:?}/runs" "${work:?}/bin" "${work:?}/build" "${work:?}/tmp" "${work:?}/vulkan"
mkdir -p "$work/results" "$work/runs" "$work/bin" "$work/build" "$work/tmp" ||
    die "cannot make the directories of the work directory"
TMPDIR=$work/tmp
export TMPDIR

art=$(cd "$art_arg" 2>/dev/null && pwd -P) || die "no artifact directory: $art_arg"
cirka=$art/cirka
rt=$art/rt/$triple
sdl3=$art/sdl3
[ -f "$cirka" ] || die "no $cirka (the artifact cross-macos, unpacked)"
[ -x "$cirka" ] || chmod u+x "$cirka" || die "cannot make $cirka executable"
[ -f "$rt/libcirka_rt.a" ] || die "no $rt/libcirka_rt.a (build-cross.sh macos --runtime)"
[ -f "$sdl3/libSDL3.dylib" ] || die "no $sdl3/libSDL3.dylib (build-cross.sh macos --runtime)"
[ -f "$sdl3/SDL3.framework/Versions/A/SDL3" ] || die "no $sdl3/SDL3.framework/Versions/A/SDL3 (build-cross.sh macos --runtime)"

# The Vulkan to link and to load: the SDK named by VULKAN_SDK when it is set
# (nothing changes then), else MoltenVK from the artifact, linked directly.
mvk_art=$art/moltenvk/libMoltenVK.dylib
mvk_way=0
unset_names=
if [ -z "${VULKAN_SDK-}" ]; then
    [ -f "$mvk_art" ] ||
        die "VULKAN_SDK is not set and the artifact has no $mvk_art: either install the Vulkan SDK for macOS (it has MoltenVK) and set VULKAN_SDK to its macOS directory (the one with lib/libvulkan.dylib), as its setup-env.sh does, or use an artifact built with build-cross.sh macos --runtime (it has moltenvk/)"
    mvk_way=1
    # Two real copies of the library in a directory of the work directory:
    # libMoltenVK.dylib is the name its install name gives dyld through the
    # rpath, libvulkan.dylib is what `-lvulkan` links.
    mkdir -p "$work/vulkan/lib" || die "cannot make $work/vulkan/lib"
    cp "$mvk_art" "$work/vulkan/lib/libMoltenVK.dylib" || die "cannot copy $mvk_art"
    cp "$mvk_art" "$work/vulkan/lib/libvulkan.dylib" || die "cannot copy $mvk_art"
    VULKAN_SDK=$work/vulkan
    export VULKAN_SDK
    SDL_VULKAN_LIBRARY=$work/vulkan/lib/libMoltenVK.dylib
    export SDL_VULKAN_LIBRARY
    # Nothing of the Mac's own Vulkan setup reaches the samples. Only the
    # names are kept for the output, never the values.
    for var in $(env | sed -n -e 's/^\(VK_[A-Za-z0-9_]*\)=.*/\1/p' -e 's/^\(MVK_[A-Za-z0-9_]*\)=.*/\1/p'); do
        unset "$var"
        unset_names="$unset_names $var"
    done
fi
vk=$VULKAN_SDK
vk_found=
for lib in "$vk"/lib/libvulkan*.dylib; do
    [ -e "$lib" ] && vk_found=$lib
done
[ -n "$vk_found" ] || die "VULKAN_SDK is $vk, which has no lib/libvulkan*.dylib"
vk_lib=$vk/lib
# The paths go into `-Wl,-rpath,...`: no comma.
case "$sdl3$vk_lib" in
    *,*) die "a path with a comma cannot go into an rpath: $sdl3 $vk_lib" ;;
esac
no_validation=
if [ "$mvk_way" = 1 ]; then
    no_validation=--no-validation
elif [ -f "$vk/share/vulkan/explicit_layer.d/VkLayer_khronos_validation.json" ]; then
    :
elif [ -f "$vk/etc/vulkan/explicit_layer.d/VkLayer_khronos_validation.json" ]; then
    :
else
    no_validation=--no-validation
fi
if [ "$mvk_way" = 1 ]; then
    vk_way="MoltenVK 1.4.2 from the artifact ($mvk_art, copied to $vk_lib, linked directly: no Vulkan loader; --no-validation)"
else
    icd=$vk/share/vulkan/icd.d/MoltenVK_icd.json
    if [ -f "$icd" ]; then
        : "${VK_ICD_FILENAMES:=$icd}"
        : "${VK_DRIVER_FILES:=$icd}"
        export VK_ICD_FILENAMES VK_DRIVER_FILES
    fi
    if [ -d "$vk/share/vulkan/explicit_layer.d" ]; then
        : "${VK_LAYER_PATH:=$vk/share/vulkan/explicit_layer.d}"
        export VK_LAYER_PATH
    fi
    vk_way="the SDK at $VULKAN_SDK${no_validation:+ (no validation layer: --no-validation)}"
fi

frames=${CIRKA_GUI_FRAMES:-120}
case $frames in
    "" | *[!0-9]*) die "CIRKA_GUI_FRAMES must be digits, not '$frames'" ;;
esac

command -v perl >/dev/null 2>&1 || die "perl is needed for the time limits"
: "${CIRKA_CLANG:=clang}"
command -v "$CIRKA_CLANG" >/dev/null 2>&1 || die "no $CIRKA_CLANG (install the Command Line Tools)"
unset CIRKA_TARGET
CIRKA_RUNTIME_DIR=$rt
CIRKA_LIB_DIR=$root/lib/cirkalang
export CIRKA_CLANG CIRKA_RUNTIME_DIR CIRKA_LIB_DIR

echo "mac-gui-smoke: target $triple"
echo "mac-gui-smoke: work $work"
echo "mac-gui-smoke: artifact $art"
echo "mac-gui-smoke: Vulkan: $vk_way"
if [ -n "$unset_names" ]; then
    echo "mac-gui-smoke: unset inherited variables:$unset_names"
fi
{
    echo "Vulkan: $vk_way"
    [ -z "$unset_names" ] || echo "unset inherited variables:$unset_names"
} >"$work/results/vulkan.txt"
"$cirka" --version </dev/null || die "$cirka does not run"
"$CIRKA_CLANG" --version </dev/null 2>&1 | sed -n '1p'

passed=0
failed=0
built=0
ran=0
summary=$work/results/summary.tsv
printf 'name\texit\tresult\treason\n' >"$summary"

# with_timeout SECONDS COMMAND ARGS...: runs the command (exec'd, without a
# shell) in a process group of its own, under a watchdog that kills the
# group with SIGKILL (which no program can block) after the time and ends
# with status 142: the compiler and the linker that `cirka build` starts
# go too. Else the status of the command, or 128 plus its signal, as sh
# reports them. A HUP, INT or TERM of the watchdog (a session that drops)
# kills the group as well; only a SIGKILL of perl leaves the command.
with_timeout() {
    wt_secs=$1
    shift
    perl -e 'my $t = shift;
my $pid = fork;
defined $pid or die "fork: $!";
if (!$pid) { setpgrp(0, 0); exec { $ARGV[0] } @ARGV; print STDERR "exec: $!\n"; exit 127 }
sub stop { kill -9, $pid; kill 9, $pid; waitpid $pid, 0; exit $_[0] }
$SIG{ALRM} = sub { stop(142) };
$SIG{HUP} = sub { stop(129) };
$SIG{INT} = sub { stop(130) };
$SIG{TERM} = sub { stop(143) };
alarm $t;
waitpid $pid, 0;
my $s = $?;
exit($s & 127 ? 128 + ($s & 127) : $s >> 8);' "$wt_secs" "$@"
}

# record NAME EXIT RESULT REASON: one line of the summary and of the output.
record() {
    rc_reason=$(printf '%s' "$4" | tr '\t\r\n' '   ' | cut -c1-300)
    printf '%s\t%s\t%s\t%s\n' "$1" "$2" "$3" "$rc_reason" >>"$summary"
    if [ -n "$rc_reason" ]; then
        printf '%-5s %s (%s): %s\n' "$3" "$1" "$2" "$rc_reason"
    else
        printf '%-5s %s (%s)\n' "$3" "$1" "$2"
    fi
}

# first_error FILE: the first error line of a diagnostic output, in $first.
first_error() {
    first=$(grep -E -m 1 '^(error|Error|cirka|clang|ld)' "$1" 2>/dev/null | cut -c1-200)
    [ -n "$first" ] || first=$(sed -n '1p' "$1" 2>/dev/null | cut -c1-200)
}

# exit_note CODE: " (timed out)" for 142 (the watchdog's), " (signal N)" for
# another code above 128.
exit_note() {
    note=
    if [ "$1" = 142 ]; then
        note=" (timed out)"
    elif [ "$1" -gt 128 ] 2>/dev/null; then
        note=" (signal $(($1 - 128)))"
    fi
}

# build_sample NAME: builds the sample with the runtime of this Mac, SDL3
# from the artifact and the Vulkan loader of the SDK. Sets $built_ok.
build_sample() {
    bs_name=$1
    bs_src=$root/tests/cirkalang/gui/$bs_name.cirka
    bs_opt=
    case $bs_name in
        solitaire_sdl | solitaire_play) bs_src=$root/$game_dir ;;
        solitaire_reference) bs_src=$root/$ref_dir ;;
        chess_sdl | chess_play) bs_src=$root/$chess_dir ;;
        chess_reference) bs_src=$root/$chess_ref_dir ;;
        shooter_sdl) bs_src=$root/$shooter_dir ;;
        shooter_reference) bs_src=$root/$shooter_ref_dir ;;
        shooter_replay) bs_src=$root/$shooter_cui_dir ;;
        dungeon_sdl) bs_src=$root/$dungeon_dir ;;
        dungeon_reference) bs_src=$root/$dungeon_ref_dir ;;
        bullet_hell_sdl) bs_src=$root/$bullet_hell_dir ;;
        bullet_hell_reference) bs_src=$root/$bullet_hell_ref_dir ;;
        bullet_hell_replay) bs_src=$root/$bullet_hell_cui_dir ;;
        bullet_hell_bench)
            bs_src=$root/$bullet_hell_bench_dir
            bs_opt=-O2
            ;;
        platformer_sdl) bs_src=$root/$platformer_dir ;;
        platformer_reference) bs_src=$root/$platformer_ref_dir ;;
        platformer_replay) bs_src=$root/$platformer_cui_dir ;;
        mahjong_sdl) bs_src=$root/$mahjong_dir ;;
        mahjong_reference) bs_src=$root/$mahjong_ref_dir ;;
    esac
    bs_res=$work/results/$bs_name
    built_ok=0
    if [ ! -f "$bs_src" ] && [ ! -d "$bs_src" ]; then
        failed=$((failed + 1))
        record "$bs_name" none fail "no $bs_src"
        return
    fi
    (cd "$work" && with_timeout 600 "$cirka" build $bs_opt --runtime=release \
        "--build-dir=$work/build/$bs_name" \
        "-L$sdl3" "-L$vk_lib" "-Wl,-rpath,$sdl3" "-Wl,-rpath,$vk_lib" \
        -o "$work/bin/$bs_name" "$bs_src") </dev/null >"$bs_res.build.out" 2>"$bs_res.build.err"
    bs_code=$?
    if [ "$bs_code" != 0 ]; then
        first_error "$bs_res.build.err"
        exit_note "$bs_code"
        failed=$((failed + 1))
        record "$bs_name" build fail "build failed with exit code $bs_code$note: $first"
        return
    fi
    if [ ! -x "$work/bin/$bs_name" ]; then
        failed=$((failed + 1))
        record "$bs_name" build fail "the build made no executable"
        return
    fi
    is_game "$bs_name" || built=$((built + 1))
    built_ok=1
}

# run_sample NAME SECONDS [ARGUMENT...]: runs the built sample under the time
# limit and judges its exit code (and the PNG of gui_triangle, solitaire_sdl,
# solitaire_reference, chess_sdl, chess_reference, shooter_sdl,
# shooter_reference, dungeon_sdl, dungeon_reference, bullet_hell_sdl,
# bullet_hell_reference, platformer_sdl, platformer_reference, mahjong_sdl
# and mahjong_reference). Only solitaire_sdl, chess_sdl, shooter_sdl,
# dungeon_sdl, bullet_hell_sdl, platformer_sdl and mahjong_sdl get
# CIRKA_GAME_FRAMES and CIRKA_GAME_PNG; the others have them unset.
run_sample() {
    rs_name=$1
    rs_secs=$2
    shift 2
    rs_res=$work/results/$rs_name
    rs_dir=$work/runs/$rs_name
    mkdir -p "$rs_dir"
    ran=$((ran + 1))
    (
        cd "$rs_dir" || exit 1
        case $rs_name in
            solitaire_sdl | chess_sdl | shooter_sdl | dungeon_sdl | bullet_hell_sdl | \
                platformer_sdl | mahjong_sdl)
                CIRKA_GAME_FRAMES=$game_frames
                CIRKA_GAME_PNG=$rs_dir/$rs_name.png
                export CIRKA_GAME_FRAMES CIRKA_GAME_PNG
                ;;
            *) unset CIRKA_GAME_FRAMES CIRKA_GAME_PNG ;;
        esac
        with_timeout "$rs_secs" env CIRKA_LEAK_CHECK=1 CIRKA_STATS=1 "$work/bin/$rs_name" "$@"
    ) </dev/null >"$rs_res.stdout" 2>"$rs_res.stderr"
    rs_code=$?
    printf '%s\n' "$rs_code" >"$rs_res.exit"
    rs_result=pass
    rs_reason=
    if [ "$rs_code" != 0 ]; then
        rs_result=fail
        exit_note "$rs_code"
        rs_reason="exit code $rs_code$note"
    fi
    case $rs_name in
        gui_triangle | solitaire_sdl | solitaire_reference | chess_sdl | chess_reference | \
            shooter_sdl | shooter_reference | dungeon_sdl | dungeon_reference | \
            bullet_hell_sdl | bullet_hell_reference | platformer_sdl | platformer_reference | \
            mahjong_sdl | mahjong_reference)
            if [ -s "$rs_dir/$rs_name.png" ]; then
                cp "$rs_dir/$rs_name.png" "$work/results/$rs_name.png"
            else
                rs_result=fail
                rs_reason="${rs_reason:+$rs_reason; }no $rs_name.png"
            fi
            ;;
    esac
    if grep -E -q 'objects leaked|cirka debug runtime|leak check skipped|caf_held mismatch' "$rs_res.stderr"; then
        rs_leak=$(grep -E -m 1 'objects leaked|cirka debug runtime|leak check skipped|caf_held mismatch' "$rs_res.stderr" | cut -c1-120)
        rs_reason="${rs_reason:+$rs_reason; }runtime report (not judged): $rs_leak"
    fi
    if [ "$rs_result" = pass ]; then
        passed=$((passed + 1))
    else
        failed=$((failed + 1))
    fi
    record "$rs_name" "$rs_code" "$rs_result" "$rs_reason"
}

# run_replay NAME DIR: runs the built replay app NAME (shooter_replay,
# bullet_hell_replay or platformer_replay) on each case of the tests/cases/
# of its project DIR (a file <case>.args), as the header says: one line of
# results/NAME.tsv a case, and one result for all of them.
run_replay() {
    rr_name=$1
    rr_cases=$root/$2/tests/cases
    rr_dir=$work/runs/$rr_name
    rr_tsv=$work/results/$rr_name.tsv
    mkdir -p "$rr_dir"
    ran=$((ran + 1))
    printf 'case\tresult\n' >"$rr_tsv"
    rr_n=0
    rr_bad=0
    rr_first=
    for rr_args in "$rr_cases"/*.args; do
        [ -f "$rr_args" ] || continue
        rr_case=${rr_args##*/}
        rr_case=${rr_case%.args}
        rr_base=$rr_cases/$rr_case
        rr_out=$rr_dir/$rr_case
        rr_in=/dev/null
        [ -f "$rr_base.stdin" ] && rr_in=$rr_base.stdin
        (
            cd "$rr_dir" || exit 1
            unset CIRKA_GAME_FRAMES CIRKA_GAME_PNG
            set --
            while IFS= read -r rr_a || [ -n "$rr_a" ]; do
                set -- "$@" "$rr_a"
            done <"$rr_args"
            with_timeout 120 env CIRKA_LEAK_CHECK=1 CIRKA_STATS=1 "$work/bin/$rr_name" "$@"
        ) <"$rr_in" >"$rr_out.stdout" 2>"$rr_out.stderr"
        rr_code=$?
        rr_want=0
        if [ -f "$rr_base.exitcode" ]; then
            rr_want=$(tr -d ' \t\r\n' <"$rr_base.exitcode")
        fi
        rr_why=
        [ "$rr_code" = "$rr_want" ] || rr_why="exit code $rr_code, not $rr_want"
        if [ -f "$rr_base.stdout" ]; then
            cmp -s "$rr_out.stdout" "$rr_base.stdout" || rr_why="${rr_why:+$rr_why; }standard output"
        elif [ -s "$rr_out.stdout" ]; then
            rr_why="${rr_why:+$rr_why; }standard output (expected none)"
        fi
        if [ -f "$rr_base.stderr" ]; then
            grep -v '^cirka-stats:' "$rr_out.stderr" >"$rr_out.stderr.seen"
            cmp -s "$rr_out.stderr.seen" "$rr_base.stderr" || rr_why="${rr_why:+$rr_why; }standard error"
        fi
        rr_n=$((rr_n + 1))
        if [ -z "$rr_why" ]; then
            printf '%s\tpass\n' "$rr_case" >>"$rr_tsv"
        else
            printf '%s\tfail\n' "$rr_case" >>"$rr_tsv"
            rr_bad=$((rr_bad + 1))
            [ -n "$rr_first" ] || rr_first="$rr_case ($rr_why)"
        fi
    done
    if [ "$rr_n" = 0 ]; then
        failed=$((failed + 1))
        record "$rr_name" none fail "no case in $rr_cases"
    elif [ "$rr_bad" = 0 ]; then
        passed=$((passed + 1))
        record "$rr_name" 0 pass "$rr_n cases passed"
    else
        failed=$((failed + 1))
        record "$rr_name" 1 fail "$rr_bad of $rr_n cases failed, the first $rr_first"
    fi
}

# run_bench: the bench bench/bullet-hell, as the header says: `600` frames,
# and when that exits with a code other than 0 `600 cpu` too (the GPU
# layer's failure is the result). It passes when the exit code is 0 and the
# standard output is the file `expect` of the bench. The standard output
# and the standard error of each run go to results/bullet_hell_bench.txt.
run_bench() {
    rb_dir=$work/runs/bullet_hell_bench
    rb_res=$work/results/bullet_hell_bench
    rb_want=$root/$bullet_hell_bench_dir/expect
    mkdir -p "$rb_dir"
    ran=$((ran + 1))
    (
        cd "$rb_dir" || exit 1
        unset CIRKA_GAME_FRAMES CIRKA_GAME_PNG
        with_timeout 300 "$work/bin/bullet_hell_bench" 600
    ) </dev/null >"$rb_res.stdout" 2>"$rb_res.stderr"
    rb_code=$?
    rb_exit=$rb_code
    rb_gpu=
    rb_mode=
    if [ "$rb_code" != 0 ]; then
        exit_note "$rb_code"
        rb_line=$(grep -v '^cirka-stats:' "$rb_res.stderr" | sed -n '1p' | cut -c1-120)
        rb_gpu="the GPU layer failed (exit code $rb_code$note${rb_line:+: $rb_line})"
        mv "$rb_res.stdout" "$rb_res.gpu.stdout"
        mv "$rb_res.stderr" "$rb_res.gpu.stderr"
        (
            cd "$rb_dir" || exit 1
            unset CIRKA_GAME_FRAMES CIRKA_GAME_PNG
            with_timeout 300 "$work/bin/bullet_hell_bench" 600 cpu
        ) </dev/null >"$rb_res.stdout" 2>"$rb_res.stderr"
        rb_code=$?
        rb_mode=" cpu"
    fi
    {
        if [ -n "$rb_gpu" ]; then
            echo "== bullet_hell_bench 600: $rb_gpu"
            echo "-- standard output"
            cat "$rb_res.gpu.stdout"
            echo "-- standard error"
            cat "$rb_res.gpu.stderr"
        fi
        echo "== bullet_hell_bench 600$rb_mode: exit code $rb_code"
        echo "-- standard output"
        cat "$rb_res.stdout"
        echo "-- standard error"
        cat "$rb_res.stderr"
    } >"$work/results/bullet_hell_bench.txt"
    rb_why=
    if [ "$rb_code" != 0 ]; then
        exit_note "$rb_code"
        rb_why="exit code $rb_code$note"
    elif cmp -s "$rb_res.stdout" "$rb_want"; then
        rb_why=
    else
        rb_why="standard output is not bench/bullet-hell/expect"
    fi
    if [ -n "$rb_gpu" ]; then
        if [ -n "$rb_why" ]; then
            rb_why="with cpu: $rb_why"
        else
            rb_why="with cpu: exit code 0 and the expected standard output"
        fi
        failed=$((failed + 1))
        record bullet_hell_bench "$rb_exit" fail "$rb_gpu; $rb_why"
    elif [ -n "$rb_why" ]; then
        failed=$((failed + 1))
        record bullet_hell_bench "$rb_exit" fail "$rb_why"
    else
        rb_total=$(grep -m 1 '^bench: bullet-hell total' "$rb_res.stderr" | cut -c1-150)
        passed=$((passed + 1))
        record bullet_hell_bench "$rb_exit" pass "$rb_total"
    fi
}

start=$(date +%s)
for name in $samples; do
    build_sample "$name"
done
for name in $to_run; do
    if is_game "$name"; then
        build_sample "$name"
        [ "$built_ok" = 1 ] || continue
    fi
    [ -x "$work/bin/$name" ] || continue
    case $name in
        gui_triangle) run_sample gui_triangle 90 "$frames" $no_validation ;;
        gui_audio_tone) run_sample gui_audio_tone 30 ;;
        gui_input_echo) run_sample gui_input_echo 300 ;;
        solitaire_sdl) run_sample solitaire_sdl 120 ;;
        solitaire_reference)
            run_sample solitaire_reference 120 reference "$work/runs/$name/$name.png"
            ;;
        solitaire_play) run_sample solitaire_play 300 ;;
        chess_sdl) run_sample chess_sdl 120 ;;
        chess_reference)
            run_sample chess_reference 120 reference "$work/runs/$name/$name.png"
            ;;
        chess_play) run_sample chess_play 300 ;;
        shooter_sdl)
            run_sample shooter_sdl 120
            shooter_steps=$(sed -n 's/^shooter-sdl: seed [0-9][0-9]*, steps \([0-9][0-9]*\), score [0-9][0-9]*$/\1/p' \
                "$work/results/shooter_sdl.stdout" | sed -n '1p')
            ;;
        shooter_reference)
            if [ -n "$shooter_steps" ]; then
                run_sample shooter_reference 120 reference "$work/runs/$name/$name.png" 1 "$shooter_steps"
            else
                failed=$((failed + 1))
                record shooter_reference none fail "no line 'shooter-sdl: seed S, steps K, score C' from shooter_sdl"
            fi
            ;;
        shooter_replay) run_replay shooter_replay "$shooter_cui_dir" ;;
        dungeon_sdl) run_sample dungeon_sdl 120 ;;
        dungeon_reference)
            run_sample dungeon_reference 120 reference "$work/runs/$name/$name.png"
            ;;
        bullet_hell_sdl)
            run_sample bullet_hell_sdl 120
            bullet_hell_steps=$(sed -n 's/^bullet-hell-sdl: wave [0-9][0-9]*, steps \([0-9][0-9]*\), score [0-9][0-9]*$/\1/p' \
                "$work/results/bullet_hell_sdl.stdout" | sed -n '1p')
            ;;
        bullet_hell_reference)
            if [ -n "$bullet_hell_steps" ]; then
                run_sample bullet_hell_reference 120 reference "$work/runs/$name/$name.png" 1 "$bullet_hell_steps"
            else
                failed=$((failed + 1))
                record bullet_hell_reference none fail "no line 'bullet-hell-sdl: wave W, steps K, score C' from bullet_hell_sdl"
            fi
            ;;
        bullet_hell_replay) run_replay bullet_hell_replay "$bullet_hell_cui_dir" ;;
        bullet_hell_bench) run_bench ;;
        platformer_sdl)
            run_sample platformer_sdl 120
            platformer_steps=$(sed -n 's/^platformer-sdl: level [0-9][0-9]*, steps \([0-9][0-9]*\), score [0-9][0-9]*$/\1/p' \
                "$work/results/platformer_sdl.stdout" | sed -n '1p')
            ;;
        platformer_reference)
            if [ -n "$platformer_steps" ]; then
                run_sample platformer_reference 120 reference "$work/runs/$name/$name.png" 1 "$platformer_steps"
            else
                failed=$((failed + 1))
                record platformer_reference none fail "no line 'platformer-sdl: level N, steps K, score C' from platformer_sdl"
            fi
            ;;
        platformer_replay) run_replay platformer_replay "$platformer_cui_dir" ;;
        mahjong_sdl) run_sample mahjong_sdl 120 ;;
        mahjong_reference)
            run_sample mahjong_reference 120 reference "$work/runs/$name/$name.png"
            ;;
    esac
done
end=$(date +%s)

echo "mac-gui-smoke: built $built of 3; $ran run: $passed passed, $failed failed (results in $work/results, $((end - start)) s)"
if [ "$failed" != 0 ]; then
    exit 1
fi
if [ "$ran" = 0 ]; then
    echo "mac-gui-smoke: nothing ran (no sample was built that was asked for)" >&2
    exit 1
fi
exit 0
