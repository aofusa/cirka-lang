#!/usr/bin/env bash
# CI entry point (10-testing.md §6). Run inside the Docker container:
#   docker compose run --rm dev scripts/ci.sh [stage ...]
# Without arguments every stage runs, in the order below, and the script
# exits non-zero on the first failure. The GitHub Actions workflow
# (.github/workflows/ci.yml) runs the stages in separate jobs:
#
#   scripts/ci.sh                         everything (the local reference run)
#   scripts/ci.sh lint                    fmt, clippy
#   scripts/ci.sh fmt | clippy
#   scripts/ci.sh fmt-fix                 cargo fmt (the lint job of a bless
#                                         run, whose patch carries it)
#   scripts/ci.sh build-runtime           the five flavours of libcirka_rt.a
#   scripts/ci.sh runtime-targets         the runtime for the macOS targets:
#                                         clippy, release and debug builds
#                                         (compile only, ADR-262)
#   scripts/ci.sh env-checks              TSan, Vulkan, BLAS (never skipped)
#   scripts/ci.sh tsan | vulkan-headers | vulkan-compute | blas
#   scripts/ci.sh tests                   cargo test --workspace
#   scripts/ci.sh runtime-release         cirka-runtime unit tests, optimized
#   scripts/ci.sh unit                    unit, doc and integration tests of
#                                         every crate except cirka-runtime
#                                         (not the tests/ binaries)
#   scripts/ci.sh runtime                 cirka-runtime unit tests, debug and
#                                         optimized, then runtime-tsan
#   scripts/ci.sh runtime-tsan            the main_thread:: unit tests of
#                                         cirka-runtime under ThreadSanitizer
#   scripts/ci.sh test <binary> [cargo args] [-- libtest args]
#                                         one integration test binary of
#                                         tests/ (core, mir, achc, guide, ...)
#   scripts/ci.sh build                   compile everything the tests use
#   scripts/ci.sh list                    list the tests of the binaries
#   scripts/ci.sh fresh                   report what would be recompiled
#
# Several stages can be given in one call (`scripts/ci.sh lint env-checks`);
# `test` takes the rest of the arguments. With CIRKA_TEST_NOCAPTURE=1 the
# tests run with `--nocapture`, which makes the harness's `skipped` lines
# and per-suite summaries appear in the log (scripts/test-counts.py).
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/env.sh

stage() { echo; echo "==> $*"; }

# The integration tests of the crates (crates/*/tests/), outside tests/.
crate_tests=(--workspace --exclude cirka-runtime --exclude cirka-integration --test '*')

# The libtest arguments every run of the tests gets.
nocapture=()
if [ "${CIRKA_TEST_NOCAPTURE:-0}" = 1 ]; then
    nocapture=(--nocapture)
fi

# Runs `cargo test <cargo args> -- [--nocapture] <libtest args>`.
cargo_test() {
    local cargo_args=() lt_args=() seen=0 a
    for a in "$@"; do
        if [ "$a" = -- ] && [ "$seen" = 0 ]; then
            seen=1
        elif [ "$seen" = 1 ]; then
            lt_args+=("$a")
        else
            cargo_args+=("$a")
        fi
    done
    if [ "${#nocapture[@]}" = 0 ] && [ "${#lt_args[@]}" = 0 ]; then
        cargo test "${cargo_args[@]}"
    else
        cargo test "${cargo_args[@]}" -- "${nocapture[@]}" "${lt_args[@]}"
    fi
}

st_fmt() {
    stage "cargo fmt --check"
    cargo fmt --all -- --check
}

st_fmt_fix() {
    stage "cargo fmt"
    cargo fmt --all
}

st_clippy() {
    stage "cargo clippy"
    cargo clippy --workspace --all-targets -- -D warnings
}

st_build_runtime() {
    stage "build runtime (release + debug + tsan + pic + pic-debug)"
    scripts/build-runtime.sh
}

# The runtime compiled for the macOS and Windows targets (FEAT-0053,
# FEAT-0054, ADR-262): clippy with warnings as errors, then the release
# and debug flavours (scripts/build-runtime.sh --target). Nothing links
# them here; the remote hosts run them (15-gpu-and-remote.md §3.2).
st_runtime_targets() {
    local t start
    for t in x86_64-apple-darwin aarch64-apple-darwin x86_64-pc-windows-msvc; do
        stage "runtime for $t (clippy, release, debug)"
        start=$SECONDS
        # rust-toolchain.toml lists only the host target (ADR-262); the
        # image has these already, so this only checks.
        rustup target add "$t" >/dev/null
        cargo clippy -q -p cirka-runtime --target "$t" -- -D warnings
        # Windows: the unit tests are type-checked too (the Unix-only ones
        # are left out of that build); they run on the remote host
        # (FEAT-0054). Checking only: nothing is linked.
        if [ "$t" = x86_64-pc-windows-msvc ]; then
            cargo clippy -q -p cirka-runtime --target "$t" --tests -- -D warnings
        fi
        scripts/build-runtime.sh --target "$t"
        echo "runtime for $t: $((SECONDS - start)) s"
    done
}

st_tsan() {
    stage "ThreadSanitizer"
    # The tests with `tsan: 1` also run under ThreadSanitizer (05-runtime.md
    # §9.7). With high-entropy ASLR it re-executes the program with ASLR
    # disabled through personality(2), which the container's seccomp profile
    # allows (docker/seccomp.json). The test harness skips the tsan
    # configurations where TSan cannot run; CI requires them.
    probe=$(mktemp -d)
    if printf 'int main(void) { return 0; }\n' > "$probe/p.c" \
        && "${CIRKA_CLANG:-clang}" -fsanitize=thread "$probe/p.c" -o "$probe/p" 2>/dev/null \
        && "$probe/p" 2>/dev/null; then
        echo "ci: ThreadSanitizer runs here: the tsan test configurations run"
        rm -rf "$probe"
    else
        rm -rf "$probe"
        echo "ci: ERROR: ThreadSanitizer cannot run here; run CI in the container of"
        echo "ci:        compose.yaml, whose seccomp profile allows it (docker/README.md)"
        exit 1
    fi
}

st_vulkan_headers() {
    stage "Vulkan headers"
    # The bindgen tests read vulkan_core.h (FEAT-0048) and skip without it;
    # CI requires it (libvulkan-dev in the Dockerfile).
    if printf '#include <vulkan/vulkan_core.h>\n' \
        | "${CIRKA_CLANG:-clang}" -fsyntax-only -x c - 2>/dev/null; then
        echo "ci: vulkan_core.h is installed: the Vulkan bindgen tests run"
    else
        echo "ci: ERROR: vulkan/vulkan_core.h is not installed; rebuild the image"
        echo "ci:        (docker compose build) to get libvulkan-dev"
        exit 1
    fi
}

st_vulkan_compute() {
    stage "Vulkan compute"
    # The tests with `requires: vulkan` (spec-v0.0.6.md §3, FEAT-0251) compile
    # GLSL shaders with glslc and run them on a Vulkan device with the
    # validation layer, and skip when either is missing; CI requires them (Mesa
    # lavapipe, the validation layers and glslc in the Dockerfile).
    # (The summary is read whole: `grep -q` in a pipe could end vulkaninfo
    # with SIGPIPE, which pipefail reports.)
    summary=$(vulkaninfo --summary 2>/dev/null) || summary=""
    if ! "${CIRKA_GLSLC:-glslc}" --version >/dev/null 2>&1; then
        echo "ci: ERROR: glslc (CIRKA_GLSLC) is not installed; rebuild the image"
        exit 1
    elif [ -z "$summary" ]; then
        echo "ci: ERROR: no Vulkan device (vulkaninfo --summary); rebuild the image"
        echo "ci:        to get Mesa lavapipe (mesa-vulkan-drivers)"
        exit 1
    elif ! grep -q VK_LAYER_KHRONOS_validation <<<"$summary"; then
        echo "ci: ERROR: the validation layer VK_LAYER_KHRONOS_validation is not installed"
        exit 1
    else
        echo "ci: a Vulkan device, the validation layer and glslc are installed: the Vulkan tests run"
    fi
}

st_blas() {
    stage "BLAS and LAPACK"
    # The tests with `requires: lib:openblas lib:lapacke` (spec-v0.0.6.md §4.2,
    # FEAT-0252) skip when a library is missing; CI requires them
    # (libopenblas-dev and liblapacke-dev in the Dockerfile).
    cache=$(ldconfig -p 2>/dev/null) || cache=""
    for lib in libopenblas.so liblapacke.so; do
        if ! grep -q "[[:space:]]$lib (" <<<"$cache"; then
            echo "ci: ERROR: $lib is not installed; rebuild the image"
            exit 1
        fi
    done
    echo "ci: OpenBLAS and LAPACKE are installed: the linear algebra tests run"
}

st_env_checks() {
    st_tsan
    st_vulkan_headers
    st_vulkan_compute
    st_blas
}

st_tests() {
    stage "cargo test"
    cargo_test --workspace
}

st_runtime_release() {
    stage "runtime unit tests (optimized)"
    # Programs link the optimized runtime. Inlining changes stack layouts, so a
    # C call overrunning a buffer may only show up here (BUG-0025).
    cargo_test --release -p cirka-runtime --lib
}

# The unit, doc and integration tests of every crate but cirka-runtime,
# whose unit tests are the `runtime` stage. (The integration tests of tests/,
# the package cirka-integration, are `test`.)
st_unit() {
    stage "unit tests"
    cargo_test --workspace --exclude cirka-runtime --lib --bins
    stage "integration tests of the crates"
    cargo_test "${crate_tests[@]}"
    stage "doc tests"
    # cirka-bigint has `doctest = false`, which `cargo test` respects and
    # `--doc` does not.
    cargo_test --workspace --exclude cirka-runtime --exclude cirka-bigint --doc
}

st_runtime() {
    stage "runtime unit tests (debug)"
    cargo_test -p cirka-runtime --lib
    st_runtime_release
    st_runtime_tsan
}

# The unit tests of the queue of calls on the first thread (main_thread.rs:
# cirka_main_thread_call and the copies within a request, BUG-0322) under
# ThreadSanitizer (05-runtime.md §9.7, 21-gui-input-audio.md §6.1). They
# race threads on purpose, and only TSan sees a string read outside the
# request that owns it. scripts/test-counts.py names the binary by its
# target directory (`[tsan]`), apart from the debug run's.
st_runtime_tsan() {
    stage "runtime unit tests under ThreadSanitizer (main_thread::)"
    (
        # Stable Rust has no sanitizers and no -Zbuild-std: cargo and rustc
        # take -Z flags with RUSTC_BOOTSTRAP=1.
        export RUSTC_BOOTSTRAP=1
        # -Zsanitizer=thread instruments every crate built here; --cfg
        # cirka_tsan makes the runtime call libc's I/O functions, as the
        # tsan flavour does (scripts/build-runtime.sh). No
        # -Cunsafe-allow-abi-mismatch=sanitizer: std is rebuilt with the
        # same flags, so nothing mixes.
        export RUSTFLAGS="-Zsanitizer=thread --cfg cirka_tsan"
        # Fail at the first report (TSan's exit code fails the test binary),
        # with both stacks of a lock-order inversion.
        export TSAN_OPTIONS="halt_on_error=1 second_deadlock_stack=1"
        # A test binary unwinds, and with -Zbuild-std a profile that says
        # `panic = "abort"` (Cargo.toml's dev, which test inherits) builds
        # core twice, once for each strategy: `duplicate lang item in crate
        # core: sized` (CI run 52141553590). These builds unwind.
        export CARGO_PROFILE_DEV_PANIC=unwind
        # -Zbuild-std rebuilds core, alloc, std and the panic runtimes from
        # the rust-src component (the Dockerfile), and libtest too, which
        # cargo adds for a test harness. Without an instrumented std, TSan
        # reports false races in std's own synchronization (mpsc, thread
        # join) and in Arc's fence. -Zbuild-std needs an explicit --target,
        # which also keeps RUSTFLAGS off host code. The target directory of
        # its own keeps these artifacts apart from the uninstrumented ones.
        # std's crates.io dependencies (rust-src's library/Cargo.lock) are
        # fetched here, at run time, into the cargo registry: the job's
        # container has the network (scripts/ci-docker.sh), and CI mounts
        # its own registry over the image's, so a `cargo fetch` in the
        # Dockerfile would be hidden.
        log=$(mktemp)
        if ! cargo_test -Zbuild-std --target x86_64-unknown-linux-gnu \
            --target-dir target/rt-tsan-test -p cirka-runtime --lib -- main_thread:: 2>&1 \
            | tee "$log"; then
            rm -f "$log"
            exit 1
        fi
        # Never green with no test run (a filter that matches nothing, a
        # binary that was not found): the `[tsan]` binary passed tests.
        rc=0
        python3 -I scripts/test-counts.py --require-passed '\[tsan\]$' "$log" >/dev/null || rc=$?
        rm -f "$log"
        exit "$rc"
    )
}

# One integration test binary of tests/ (the [[test]] names of
# tests/Cargo.toml).
st_test() {
    local bin=${1:?usage: scripts/ci.sh test <binary> [cargo args] [-- libtest args]}
    shift
    stage "cargo test --test $bin $*"
    cargo_test -p cirka-integration --test "$bin" "$@"
}

# Compiles everything the other stages run, for the build job of the
# workflow: the runtimes (which the tests find in target/), the CLIs
# (`cli_bins` and tests/workspace.rs build or run them), the test binaries
# and the optimized runtime tests.
st_build() {
    st_build_runtime
    stage "cargo build -p achc -p cirka"
    cargo build -q -p achc -p cirka
    stage "cargo run -p achc / -p cirka (tests/workspace.rs)"
    cargo build -q -p achc
    cargo build -q -p cirka
    stage "cargo test --workspace --no-run"
    cargo test --workspace --no-run
    stage "cargo test --release -p cirka-runtime --lib --no-run"
    cargo test --release -p cirka-runtime --lib --no-run
}

# The tests of the integration test binaries, as `--list` prints them, for
# scripts/test-counts.py --expect.
st_list() {
    local bin
    stage "list the integration tests"
    for bin in $(awk '/^\[\[test\]\]/{f=1;next} f&&/^name/{gsub(/[" ]/,"",$3);print $3;f=0}' tests/Cargo.toml); do
        cargo test -p cirka-integration --test "$bin" -- --list 2>&1
    done
    cargo test "${crate_tests[@]}" -- --list 2>&1
}

# What cargo would compile now: after the build job, nothing. A warning, not
# a failure: a rebuild only makes the job slower.
st_fresh() {
    stage "freshness of the build"
    local log n
    log=$(mktemp)
    {
        cargo test --workspace --no-run -v
        cargo test --release -p cirka-runtime --lib --no-run -v
        cargo build -p achc -p cirka -v
    } >"$log" 2>&1 || { cat "$log"; rm -f "$log"; return 1; }
    n=$(grep -c '^ *Compiling ' "$log" || true)
    if [ "$n" = 0 ]; then
        echo "ci: fresh: nothing is recompiled"
    else
        echo "ci: WARNING: $n crates are recompiled (the restored target/ is stale):"
        grep '^ *Compiling ' "$log" | head -30
        echo "::warning::$n crates are recompiled; the restored target/ is stale"
    fi
    rm -f "$log"
}

run_stage() {
    case "$1" in
        fmt) st_fmt ;;
        fmt-fix) st_fmt_fix ;;
        clippy) st_clippy ;;
        lint) st_fmt; st_clippy ;;
        build-runtime) st_build_runtime ;;
        runtime-targets) st_runtime_targets ;;
        tsan) st_tsan ;;
        vulkan-headers) st_vulkan_headers ;;
        vulkan-compute) st_vulkan_compute ;;
        blas) st_blas ;;
        env-checks) st_env_checks ;;
        tests) st_tests ;;
        runtime-release) st_runtime_release ;;
        unit) st_unit ;;
        runtime) st_runtime ;;
        runtime-tsan) st_runtime_tsan ;;
        build) st_build ;;
        list) st_list ;;
        fresh) st_fresh ;;
        all)
            st_fmt
            st_clippy
            st_build_runtime
            st_runtime_targets
            st_env_checks
            st_tests
            st_runtime_release
            st_runtime_tsan
            ;;
        *) echo "ci: unknown stage: $1" >&2; exit 2 ;;
    esac
}

if [ "$#" = 0 ]; then
    set -- all
fi
while [ "$#" -gt 0 ]; do
    if [ "$1" = test ]; then
        shift
        st_test "$@"
        break
    fi
    run_stage "$1"
    shift
done

echo
echo "ci: all stages passed"
