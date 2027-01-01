#!/usr/bin/env bash
# Builds the toolchain (cirka, achc) for Windows or macOS in Docker and copies
# it out (FEAT-0053, FEAT-0054, ADR-252, docs/design/15-gpu-and-remote.md
# §3.2). Run on the host (Docker is needed; not inside the dev container).
#
#   scripts/build-cross.sh <windows|macos|windows-mingw-trial|windows-mingw|windows-z3|linux> [--out DIR] [--runtime] [--tests]
#                          [--sdk open|bundled] [--z3-windows build|skip]
#
#   windows   docker/Dockerfile.windows (cargo-xwin):
#             cirka.exe achc.exe
#   macos     docker/Dockerfile.macos (cargo-zigbuild, universal2):
#             cirka achc
#   windows-mingw-trial
#             docker/Dockerfile.windows-mingw-trial (FEAT-0351, D2): the
#             trial of the two mingw-w64 link forms, with the pinned
#             llvm-mingw release and no Microsoft file: mingw-trial/
#             (bin-i/, bin-ii/, expected/, stdin/, manifest-i.tsv,
#             manifest-ii.tsv, manifest-units-i.tsv, facts/, gnullvm/cirka.exe
#             for its import table only; scripts/build-mingw-trial.sh).
#             Takes neither --runtime nor --tests
#   windows-mingw
#             docker/Dockerfile.windows-mingw (FEAT-0351, D2, unit 2): real
#             Windows programs linked in the mingw form by the real driver,
#             from an installation tree made of the pinned llvm-mingw
#             (scripts/build-mingw-layout.sh) and with no Microsoft file:
#             tests-win/ (bin/*.exe, expected/, stdin/, manifest.tsv, the
#             layout of `windows --tests`; scripts/build-win-tests-mingw.sh)
#             and, since unit 3, the compilers cirka.exe achc.exe, built
#             with Rust's x86_64-pc-windows-gnullvm (23 section 4.4), and,
#             since unit 4b, maps/cirka.map and maps/achc.map: lld's link maps
#             of the two compilers (the checker looks in them for the Cephes
#             members of libmingwex.a that the sysroot of users' programs
#             lacks; the maps are not part of what is shipped), with
#             maps/cirka.cargo.json and maps/achc.cargo.json, cargo's messages
#             of that re-link (the checker requires that only the binary
#             itself was built again).
#             Takes no --tests (the tests are what it builds); check it with
#             check-cross-artifacts.py windows-mingw. With --runtime it also
#             copies /rt out as rt/x86_64-pc-windows-msvc/cirka_rt.lib and
#             debug/cirka_rt.lib: the runtime for the target the programs
#             that cirka.exe links are for, which the image's stage `rust`
#             builds in any case (scripts/dist-products.sh reads it there;
#             without --runtime the calls and the files are the same as
#             before)
#   windows-z3
#             the stages `z3` and `z3-artifact` of docker/Dockerfile.windows-mingw
#             (FEAT-0347 R6a; 23-distribution.md 3, 8.3), after its `artifact`
#             (windows-mingw builds none of them): z3 for Windows, built from
#             the source archive of [z3-4.8.16-source] in dist/pins.toml with the
#             pinned llvm-mingw and no Microsoft file. This script reads the
#             url, size, sha256, top and commit of that table and passes them
#             as Z3_SOURCE_URL, Z3_SOURCE_SIZE, Z3_SOURCE_SHA256, Z3_SOURCE_TOP
#             and Z3_SOURCE_COMMIT (the image checks the archive against them
#             before it unpacks it), with the LLVM major of windows-mingw.
#             Outputs z3-build.txt, whose first line is built, failed or
#             skipped (a failed configure or build does not fail the image: the
#             file then holds the end of its log), and z3.exe, LICENSE.txt
#             (z3's) and z3-patches.txt (the note the stage writes on the
#             replacements it made in the source, R6c) when it is `built`.
#             Takes none of --runtime, --tests and
#             --sdk; check it with check-cross-artifacts.py windows-z3
#             [--allow-missing]
#   linux     docker/Dockerfile.linux (FEAT-0347, R4; 23-distribution.md 6.1):
#             the Linux cirka and the runtime for x86_64-unknown-linux-gnu,
#             built on ubuntu:22.04 (the floor of glibc 2.34 the Linux
#             archive promises), in the layout of 23 section 8.2: bin/cirka
#             and lib/cirka/rt/x86_64-unknown-linux-gnu/{libcirka_rt.a,
#             debug/, pic/, pic-debug/} (no tsan). It has no achc (it is not
#             released) and always builds the runtimes: it takes none of
#             --runtime, --tests and --sdk. Check it with
#             check-cross-artifacts.py linux
#   --out     where the files go (default docs/artifacts/cross/<os>/, not
#             in git)
#   --runtime also build the runtime library (windows-mingw: copy out the one
#             that the image always builds, see above): for windows
#             rt/x86_64-pc-windows-msvc/cirka_rt.lib and .../debug/cirka_rt.lib
#             (release and debug, the layout CIRKA_RUNTIME_DIR takes,
#             07-backend.md §4.2); for macos rt/<triple>/libcirka_rt.a and
#             rt/<triple>/debug/libcirka_rt.a for aarch64-apple-darwin and
#             x86_64-apple-darwin (set CIRKA_RUNTIME_DIR=rt/<triple> on the
#             Mac; scripts/mac-run-tests.sh, ADR-286; FEAT-0053/0054); for
#             macos also sdl3/ (SDL3.framework and libSDL3.dylib: SDL3's
#             official dmg, checked and unpacked in Docker, with no symbolic
#             link; scripts/mac-gui-smoke.sh builds the SDL3 samples with it
#             on the Mac, FEAT-0335, 21-gui-input-audio.md §8.2) and
#             moltenvk/ (libMoltenVK.dylib and its LICENSE: MoltenVK's
#             official release tar, checked and unpacked in Docker; the
#             samples link it directly, so that a Mac with no Vulkan SDK
#             runs them)
#   --sdk <open|bundled>
#             macos only (FEAT-0354, docs/design/23-distribution.md 5.8):
#             which macOS SDK the build reads. `open` (the default) is the
#             Open SDK 11.3 of dist/pins.toml ([open-sdk.macos-universal]:
#             this script reads the URL, the size and the SHA-256 there and
#             passes them as OPEN_SDK_URL, OPEN_SDK_SIZE and OPEN_SDK_SHA256;
#             the image checks them before unpacking). With `open` the image
#             takes the base image's SDK out and the build stops if it would
#             read it. `bundled` is the one the base image ships, kept to
#             compare against (ci-cross: macos-bundled-sdk). The image's own
#             ARG MACOS_SDK stays `bundled`: this script always passes it
#   --tests   windows only, implies --runtime: also the Windows test binaries
#             tests-win/ (bin/*.exe, expected/, stdin/, manifest.tsv), linked
#             in Docker with the Linux cirka, clang and lld-link of the dev
#             image's LLVM (ARG LLVM_VERSION of ./Dockerfile, passed as
#             LLVM_VERSION; ADR-284), and the SDL3 samples tests-win/gui/
#             (the .exe files with SDL3.dll beside them) and the solitaire,
#             tests-win/gui/solitaire_sdl.exe (FEAT-0338). scripts/win-run-tests.ps1
#             runs the first on the Windows host (15-gpu-and-remote.md §3.3)
#   --z3-windows <build|skip>
#             windows-z3 only, passed as Z3_WINDOWS: `build` (the default)
#             fetches the source and builds z3.exe; `skip` neither fetches
#             the z3 source nor builds z3 (the llvm-mingw stage under it still
#             is built, as the build of the stage `z3-artifact` needs it), and
#             the only output is z3-build.txt (`skipped`)
#
# Every run also writes DIR/commit.txt: the short commit of this tree
# (`git rev-parse --short HEAD`), which it passes to the build as
# CIRKA_COMMIT so that `achc --version` names it (BUG-0351; the images have no
# .git). check-cross-artifacts.py looks for these bytes in achc's binary (the
# systems with an achc), and dist-products.sh --from compares the file with
# the HEAD of the checkout it runs in (all three systems; linux has no achc
# and takes no CIRKA_COMMIT, nor does windows-z3). The file is empty when git
# failed.
#
# `docker build --target artifact` (windows-z3: `--target z3-artifact`), then `docker create`, `docker cp` and
# `docker rm`: `--output type=local` fails on snap Docker (`lchownat:
# operation not permitted`). The image this run tags is removed at the end;
# nothing else is pruned or removed (the build cache and the other images
# are the user's).
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

usage() {
    echo "usage: scripts/build-cross.sh <windows|macos|windows-mingw-trial|windows-mingw|windows-z3|linux> [--out DIR] [--runtime] [--tests] [--sdk open|bundled] [--z3-windows build|skip]" >&2
}

os=""
out=""
runtime=0
tests=0
sdk=""
sdk_given=0
z3_windows=""
z3_given=0
while [ "$#" -gt 0 ]; do
    case "$1" in
        windows | macos | windows-mingw-trial | windows-mingw | windows-z3 | linux)
            [ -z "$os" ] || { usage; exit 2; }
            os="$1"
            ;;
        --out)
            [ "$#" -ge 2 ] || { usage; exit 2; }
            out="$2"
            shift
            ;;
        --out=*) out="${1#--out=}" ;;
        --runtime) runtime=1 ;;
        --sdk)
            [ "$#" -ge 2 ] || { usage; exit 2; }
            sdk="$2"
            sdk_given=1
            shift
            ;;
        --sdk=*)
            sdk="${1#--sdk=}"
            sdk_given=1
            ;;
        --z3-windows)
            [ "$#" -ge 2 ] || { usage; exit 2; }
            z3_windows="$2"
            z3_given=1
            shift
            ;;
        --z3-windows=*)
            z3_windows="${1#--z3-windows=}"
            z3_given=1
            ;;
        --tests)
            tests=1
            runtime=1
            ;;
        -h | --help)
            usage
            exit 0
            ;;
        *)
            echo "build-cross: unknown argument: $1" >&2
            usage
            exit 2
            ;;
    esac
    shift
done
[ -n "$os" ] || { usage; exit 2; }
if [ "$os" = windows-mingw-trial ] && { [ "$runtime" = 1 ] || [ "$tests" = 1 ]; }; then
    echo "build-cross: windows-mingw-trial takes neither --runtime nor --tests" >&2
    usage
    exit 2
fi
if [ "$os" = windows-mingw ] && [ "$tests" = 1 ]; then
    echo "build-cross: windows-mingw takes no --tests (the tests are what it builds)" >&2
    usage
    exit 2
fi
if [ "$os" = linux ] && { [ "$runtime" = 1 ] || [ "$tests" = 1 ]; }; then
    echo "build-cross: linux takes neither --runtime nor --tests (its runtimes are always built)" >&2
    usage
    exit 2
fi
if [ "$os" = windows-z3 ] && { [ "$runtime" = 1 ] || [ "$tests" = 1 ]; }; then
    echo "build-cross: windows-z3 takes neither --runtime nor --tests (it builds z3.exe alone)" >&2
    usage
    exit 2
fi
# z3 for Windows (FEAT-0347 R6a): `build` unless --z3-windows says `skip`.
if [ "$z3_given" = 1 ] && [ "$os" != windows-z3 ]; then
    echo "build-cross: --z3-windows is for windows-z3 only" >&2
    usage
    exit 2
fi
[ "$z3_given" = 1 ] || z3_windows=build
case "$z3_windows" in
    build | skip) ;;
    *)
        echo "build-cross: --z3-windows is build or skip, not '$z3_windows'" >&2
        usage
        exit 2
        ;;
esac
if [ "$tests" = 1 ] && [ "$os" != windows ]; then
    echo "build-cross: --tests is for windows only" >&2
    usage
    exit 2
fi
[ -n "$out" ] || out="$root/docs/artifacts/cross/$os"

case "$os" in
    windows | windows-mingw) files=(cirka.exe achc.exe) ;;
    macos) files=(cirka achc) ;;
    windows-mingw-trial) files=() ;;
    linux) files=() ;;
    # z3-build.txt first, then z3.exe and LICENSE.txt if it says `built`.
    windows-z3) files=() ;;
esac

# The Rust version is written once, in rust-toolchain.toml; the Dockerfiles
# install it, pin it and check it (ARG RUST_CHANNEL).
channel="$(sed -n 's/^channel *= *"\(.*\)"/\1/p' rust-toolchain.toml)"
[ -n "$channel" ] || { echo "build-cross: no channel in rust-toolchain.toml" >&2; exit 1; }

# The LLVM of the Windows test binaries is the dev image's: its version is
# CIRKA_LLVM_VERSION when set, else `ARG LLVM_VERSION=` of ./Dockerfile. The
# mingw form takes no LLVM of the dev image (its clang is llvm-mingw's), but
# its image checks that the pinned release has this major version, which the
# driver compares. windows-z3 builds on the same stage of that image, with
# the same check.
extra=()
if [ "$os" = windows ] || [ "$os" = windows-mingw ] || [ "$os" = windows-z3 ]; then
    # CIRKA_LLVM_VERSION (as compose.yaml and the CI scripts read it) when
    # set and not empty; else the default of the Dockerfile.
    llvm="${CIRKA_LLVM_VERSION:-}"
    if [ -z "$llvm" ]; then
        llvm="$(sed -n 's/^ARG LLVM_VERSION=\([0-9][0-9]*\)$/\1/p' Dockerfile)"
        [ -n "$llvm" ] || { echo "build-cross: no ARG LLVM_VERSION in Dockerfile" >&2; exit 1; }
    fi
    case "$llvm" in
        *[!0-9]*) echo "build-cross: CIRKA_LLVM_VERSION must be a number, got '$llvm'" >&2; exit 1 ;;
    esac
    if [ "$os" = windows ]; then
        echo "build-cross: LLVM $llvm for the Windows test binaries"
        extra=(--build-arg "BUILD_TESTS=$tests" --build-arg "LLVM_VERSION=$llvm")
    else
        echo "build-cross: LLVM $llvm: the major version the pinned llvm-mingw must have"
        extra=(--build-arg "LLVM_VERSION=$llvm")
    fi
fi

# The value of `key` in the table [`table`] of dist/pins.toml (a string in
# double quotes, or a number): `pin open-sdk.macos-universal url`. The table
# is found by the text of its header line, so a dotted name such as
# z3-4.8.16-source is read as it is written.
pin() {
    awk -v table="[$1]" -v key="$2" '
        /^\[/ { in_table = ($0 == table); next }
        in_table && $1 == key && $2 == "=" {
            v = $0
            sub(/^[^=]*=[ \t]*/, "", v)
            gsub(/^"|"[ \t]*$/, "", v)
            print v
            exit
        }' dist/pins.toml
}

# The macOS SDK of the build (FEAT-0354). `open` takes the Open SDK of the
# pin in dist/pins.toml: the fetch is checked in the image against these three
# values, which are written there and nowhere else.
if [ -n "$sdk" ] || [ "$sdk_given" = 1 ]; then
    if [ "$os" != macos ]; then
        echo "build-cross: --sdk is for macos only" >&2
        echo "usage: scripts/build-cross.sh macos --sdk <open|bundled> [--out DIR] [--runtime]" >&2
        exit 2
    fi
    case "$sdk" in
        bundled | open) ;;
        *)
            echo "build-cross: --sdk is open or bundled, not '$sdk'" >&2
            echo "usage: scripts/build-cross.sh macos --sdk <open|bundled> [--out DIR] [--runtime]" >&2
            exit 2
            ;;
    esac
fi
if [ "$os" = macos ]; then
    [ -n "$sdk" ] || sdk=open
    extra=(--build-arg "MACOS_SDK=$sdk")
    if [ "$sdk" = open ]; then
        # The table [open-sdk.macos-universal] of dist/pins.toml.
        sdk_url="$(pin open-sdk.macos-universal url)"
        sdk_size="$(pin open-sdk.macos-universal size)"
        sdk_sha256="$(pin open-sdk.macos-universal sha256)"
        case "$sdk_url" in
            https://*) ;;
            *) echo "build-cross: no https url in [open-sdk.macos-universal] of dist/pins.toml" >&2; exit 1 ;;
        esac
        case "$sdk_size" in
            "" | *[!0-9]*) echo "build-cross: no size in [open-sdk.macos-universal] of dist/pins.toml" >&2; exit 1 ;;
        esac
        case "$sdk_sha256" in
            *[!0-9a-f]* | "") echo "build-cross: no sha256 in [open-sdk.macos-universal] of dist/pins.toml" >&2; exit 1 ;;
        esac
        [ "${#sdk_sha256}" = 64 ] || { echo "build-cross: the sha256 in dist/pins.toml is not 64 hex digits" >&2; exit 1; }
        echo "build-cross: macOS SDK: the Open SDK of dist/pins.toml ($sdk_size bytes, sha256 $sdk_sha256)"
        extra+=(--build-arg "OPEN_SDK_URL=$sdk_url" --build-arg "OPEN_SDK_SIZE=$sdk_size" --build-arg "OPEN_SDK_SHA256=$sdk_sha256")
    else
        echo "build-cross: macOS SDK: the base image's"
    fi
fi

# The source of z3 for Windows (FEAT-0347 R6a): the table [z3-4.8.16-source]
# of dist/pins.toml, read and checked here as the Open SDK's is (also with
# --z3-windows skip, which fetches nothing: a broken pin is seen at once).
# The image checks the archive against these values before it unpacks it.
if [ "$os" = windows-z3 ]; then
    z3_url="$(pin z3-4.8.16-source url)"
    z3_size="$(pin z3-4.8.16-source size)"
    z3_sha256="$(pin z3-4.8.16-source sha256)"
    z3_commit="$(pin z3-4.8.16-source commit)"
    z3_top="$(pin z3-4.8.16-source top)"
    case "$z3_url" in
        https://*) ;;
        *) echo "build-cross: no https url in [z3-4.8.16-source] of dist/pins.toml" >&2; exit 1 ;;
    esac
    case "$z3_size" in
        "" | *[!0-9]*) echo "build-cross: no size in [z3-4.8.16-source] of dist/pins.toml" >&2; exit 1 ;;
    esac
    case "$z3_sha256" in
        *[!0-9a-f]* | "") echo "build-cross: no sha256 in [z3-4.8.16-source] of dist/pins.toml" >&2; exit 1 ;;
    esac
    [ "${#z3_sha256}" = 64 ] || { echo "build-cross: the sha256 in [z3-4.8.16-source] of dist/pins.toml is not 64 hex digits" >&2; exit 1; }
    case "$z3_commit" in
        *[!0-9a-f]* | "") echo "build-cross: no commit in [z3-4.8.16-source] of dist/pins.toml" >&2; exit 1 ;;
    esac
    [ "${#z3_commit}" = 40 ] || { echo "build-cross: the commit in [z3-4.8.16-source] of dist/pins.toml is not 40 hex digits" >&2; exit 1; }
    case "$z3_top" in
        "" | .* | -* | *[!A-Za-z0-9._-]*) echo "build-cross: no top (a plain directory name) in [z3-4.8.16-source] of dist/pins.toml" >&2; exit 1 ;;
    esac
    echo "build-cross: z3 for Windows: $z3_windows (the source of [z3-4.8.16-source] in dist/pins.toml: $z3_size bytes, sha256 $z3_sha256)"
    extra+=(
        --build-arg "Z3_WINDOWS=$z3_windows"
        --build-arg "Z3_SOURCE_URL=$z3_url"
        --build-arg "Z3_SOURCE_SIZE=$z3_size"
        --build-arg "Z3_SOURCE_SHA256=$z3_sha256"
        --build-arg "Z3_SOURCE_TOP=$z3_top"
        --build-arg "Z3_SOURCE_COMMIT=$z3_commit"
    )
fi

# The commit that `achc --version` prints (BUG-0351). The images have no .git
# (.dockerignore), so the build gets it as CIRKA_COMMIT, for every system that
# builds an achc (not linux: its image builds none and takes no CIRKA_COMMIT;
# it only gets commit.txt below). It is empty when git fails (not a repository,
# no git): the build goes on and achc says `unknown`; check-cross-artifacts.py
# then fails on the empty commit.txt of the systems with an achc, and
# dist-products.sh --from refuses an empty commit.txt of any system, so the
# gap is seen.
commit="$(git rev-parse --short HEAD 2>/dev/null || true)"
# windows-z3 builds no achc and passes no CIRKA_COMMIT: it says nothing of it
# (it still writes commit.txt at the end).
if [ "$os" = windows-z3 ]; then
    :
elif [ -n "$commit" ]; then
    echo "build-cross: commit $commit (CIRKA_COMMIT)"
else
    echo "build-cross: no commit from git: achc will say unknown (commit.txt is left empty)" >&2
fi

export DOCKER_BUILDKIT=1
tag="cirka-cross-$os:$$"
cid=""
cleanup() {
    if [ -n "$cid" ]; then
        docker rm "$cid" >/dev/null 2>&1 || true
    fi
    docker rmi "$tag" >/dev/null 2>&1 || true
}
trap cleanup EXIT

# linux builds no achc and always builds its runtimes: its image takes only the
# Rust channel. windows-z3 builds neither achc nor a runtime: the same (its
# LLVM major and its pin are in `extra`).
if [ "$os" = linux ] || [ "$os" = windows-z3 ]; then
    common=(--build-arg "RUST_CHANNEL=$channel")
else
    # windows-mingw builds its runtime in any case (the stage `rust`): its
    # build arguments do not depend on --runtime, which only copies it out.
    build_runtime="$runtime"
    [ "$os" != windows-mingw ] || build_runtime=0
    common=(--build-arg "RUST_CHANNEL=$channel" --build-arg "BUILD_RUNTIME=$build_runtime" --build-arg "CIRKA_COMMIT=$commit")
fi

# z3 for Windows is two stages of the mingw image (after its `artifact`).
dockerfile="docker/Dockerfile.$os"
target=artifact
if [ "$os" = windows-z3 ]; then
    dockerfile=docker/Dockerfile.windows-mingw
    target=z3-artifact
fi
echo "==> docker build $dockerfile (target $target)"
docker build \
    -f "$dockerfile" \
    --target "$target" \
    "${common[@]}" \
    ${extra[@]+"${extra[@]}"} \
    -t "$tag" \
    "$root"

# The files of an older run are replaced, not mixed with the new ones. Only
# the files this script is about to write are removed (`rt/` only with
# --runtime): DIR may be a directory of the user's.
mkdir -p "$out"
for f in ${files[@]+"${files[@]}"}; do
    rm -f "${out:?}/$f"
done
rm -f "${out:?}/commit.txt"
if [ "$runtime" = 1 ]; then
    rm -rf "${out:?}/rt"
elif [ -e "$out/rt" ]; then
    echo "note: $out/rt is from an earlier run with --runtime and was left as it is" >&2
fi
if [ "$os" = macos ]; then
    if [ "$runtime" = 1 ]; then
        rm -rf "${out:?}/sdl3" "${out:?}/moltenvk"
    else
        for d in sdl3 moltenvk; do
            if [ -e "$out/$d" ]; then
                echo "note: $out/$d is from an earlier run with --runtime and was left as it is" >&2
            fi
        done
    fi
fi
if [ "$tests" = 1 ]; then
    rm -rf "${out:?}/tests-win"
elif [ "$os" != windows-mingw ] && [ -e "$out/tests-win" ]; then
    echo "note: $out/tests-win is from an earlier run with --tests and was left as it is" >&2
fi
if [ "$os" = windows-mingw-trial ]; then
    rm -rf "${out:?}/mingw-trial"
fi
if [ "$os" = windows-mingw ]; then
    rm -rf "${out:?}/tests-win" "${out:?}/maps"
fi
if [ "$os" = linux ]; then
    rm -f "${out:?}/bin/cirka"
    rm -rf "${out:?}/lib/cirka/rt"
fi
if [ "$os" = windows-z3 ]; then
    rm -f "${out:?}/z3-build.txt" "${out:?}/z3.exe" "${out:?}/LICENSE.txt" "${out:?}/z3-patches.txt"
fi
cid="$(docker create "$tag")"
for f in ${files[@]+"${files[@]}"}; do
    docker cp "$cid:/$f" "$out/$f"
done
if [ "$os" = windows-mingw-trial ]; then
    docker cp "$cid:/mingw-trial" "$out/mingw-trial"
fi
if [ "$os" = windows-mingw ]; then
    docker cp "$cid:/tests-win" "$out/tests-win"
    # The link maps of cirka.exe and achc.exe (unit 4b): the checker reads them.
    docker cp "$cid:/maps" "$out/maps"
fi
if [ "$os" = linux ]; then
    # 23 section 8.2: bin/cirka and lib/cirka/rt/<triple>/. The destination
    # of `docker cp` of a directory must not exist (the old rt/ was removed).
    mkdir -p "$out/bin" "$out/lib/cirka"
    docker cp "$cid:/bin/cirka" "$out/bin/cirka"
    docker cp "$cid:/lib/cirka/rt" "$out/lib/cirka/rt"
fi
if [ "$os" = windows-z3 ]; then
    # What the stage did is the first line of z3-build.txt: z3.exe, z3's
    # LICENSE.txt and the patch note are in the image only when it is
    # `built`. `failed` and
    # `skipped` are not errors of this script (the checker decides); any other
    # line is.
    docker cp "$cid:/z3-build.txt" "$out/z3-build.txt"
    z3_status="$(sed -n 1p "$out/z3-build.txt")"
    case "$z3_status" in
        built)
            docker cp "$cid:/z3.exe" "$out/z3.exe"
            docker cp "$cid:/LICENSE.txt" "$out/LICENSE.txt"
            docker cp "$cid:/z3-patches.txt" "$out/z3-patches.txt"
            ;;
        failed | skipped)
            echo "note: z3 for Windows was not built ($z3_status): $out/z3-build.txt" >&2
            ;;
        *)
            echo "build-cross: the first line of z3-build.txt is '$z3_status', not built, failed or skipped" >&2
            exit 1
            ;;
    esac
fi
if [ "$runtime" = 1 ]; then
    docker cp "$cid:/rt" "$out/rt"
    if [ "$os" = macos ]; then
        docker cp "$cid:/sdl3" "$out/sdl3"
        docker cp "$cid:/moltenvk" "$out/moltenvk"
    fi
fi
if [ "$tests" = 1 ]; then
    docker cp "$cid:/tests-win" "$out/tests-win"
fi

# The commit this run passed, for the checker (it looks for these bytes in
# achc). Empty when git failed.
printf '%s\n' "$commit" > "$out/commit.txt"

echo "==> $out"
ls -l "$out"
