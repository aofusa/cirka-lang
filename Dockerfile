# aCHC development / build environment (x86_64 Linux, Ubuntu 24.04).
#
#   docker build -t achc-dev .
#   docker run --rm -it -v "$PWD":/work achc-dev
#
# or simply: docker compose run --rm dev
FROM ubuntu:24.04

ARG RUST_TOOLCHAIN=1.99.1
ARG USERNAME=dev
ARG USER_UID=1000
ARG USER_GID=1000

ENV DEBIAN_FRONTEND=noninteractive \
    LANG=C.UTF-8 \
    RUSTUP_HOME=/usr/local/rustup \
    CARGO_HOME=/usr/local/cargo \
    PATH=/usr/local/cargo/bin:$PATH

# - build-essential               : C toolchain (LLVM comes last, see below)
# - ghc / libgmp-dev              : reference implementation for differential tests
# - z3                            : SMT solver for `achc verify` (refinement types)
# - valgrind / hyperfine / time   : memory-safety checks, benchmarks, peak RSS
RUN apt-get update && apt-get install -y --no-install-recommends \
        build-essential ca-certificates curl git pkg-config python3 sudo \
        ghc libgmp-dev \
        z3 \
        valgrind hyperfine time \
    && rm -rf /var/lib/apt/lists/*

# Rust toolchain (pinned; keep in sync with rust-toolchain.toml). rust-src
# is for `scripts/ci.sh runtime-tsan` (-Zbuild-std rebuilds std with
# ThreadSanitizer); it is not in rust-toolchain.toml, so that other trees
# and the cross images do not fetch it.
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
        | sh -s -- -y --no-modify-path --profile minimal \
            --default-toolchain ${RUST_TOOLCHAIN} -c rustfmt -c clippy -c rust-src \
    && rustup target add --toolchain ${RUST_TOOLCHAIN} \
        x86_64-apple-darwin aarch64-apple-darwin x86_64-pc-windows-msvc \
    && chmod -R a+rwX ${RUSTUP_HOME} ${CARGO_HOME}

# Non-root user whose uid/gid match the host user (Ubuntu 24.04 ships a
# default "ubuntu" user with uid 1000, which we remove first).
RUN (userdel -r ubuntu 2>/dev/null || true) \
    && groupadd -g ${USER_GID} ${USERNAME} \
    && useradd -m -u ${USER_UID} -g ${USER_GID} -s /bin/bash ${USERNAME} \
    && echo "${USERNAME} ALL=(ALL) NOPASSWD:ALL" > /etc/sudoers.d/${USERNAME} \
    && mkdir -p /work/target ${CARGO_HOME}/registry \
    && chown ${USER_UID}:${USER_GID} /work/target ${CARGO_HOME}/registry
# (Named volumes mounted on /work/target and the cargo registry inherit the
#  ownership above, so the non-root user can write to them.)

# Vulkan headers and loader: `bindgen` reads vulkan_core.h in its tests
# (FEAT-0048). A separate layer, so that adding it keeps the toolchain
# layers above cached.
RUN apt-get update && apt-get install -y --no-install-recommends \
        libvulkan-dev \
    && rm -rf /var/lib/apt/lists/*

# zlib headers and the link library: the C library that CirkaLang's FFI
# sample wraps (FEAT-0250, spec-v0.0.6.md §1.8).
RUN apt-get update && apt-get install -y --no-install-recommends \
        zlib1g-dev \
    && rm -rf /var/lib/apt/lists/*

# Vulkan compute without a GPU (FEAT-0251, docs/design/15-gpu-and-remote.md
# §2): Mesa's lavapipe (a Vulkan driver running on the CPU), the validation
# layers, vulkaninfo, and glslc / spirv-tools for GLSL compute shaders.
RUN apt-get update && apt-get install -y --no-install-recommends \
        mesa-vulkan-drivers vulkan-tools vulkan-validationlayers glslc spirv-tools \
    && rm -rf /var/lib/apt/lists/*

# Linear algebra (FEAT-0252, docs/design/09-libraries.md §1.5): OpenBLAS
# (CBLAS) and LAPACKE, wrapped by the CirkaLang library `Linalg`.
RUN apt-get update && apt-get install -y --no-install-recommends \
        libopenblas-dev liblapacke-dev \
    && rm -rf /var/lib/apt/lists/*

# LLVM, from apt.llvm.org: the same major version as the LLVM of the pinned
# Rust toolchain (ADR-110, FEAT-1000; Ubuntu 24.04's own packages stop at an
# older one). The last layer, so that changing LLVM_VERSION rebuilds only it.
# - clang / lld             : compile the generated LLVM IR and link it with
#                             libcirka_rt
# - llvm-*-dev / libclang-* : LLVM tools, and libclang for `bindgen`
# - libclang-rt-*-dev       : sanitizer runtimes (ThreadSanitizer for the
#                             concurrency tests, FEAT-0045)
ARG LLVM_VERSION=23
RUN install -d -m 0755 /etc/apt/keyrings \
    && curl -fsSL https://apt.llvm.org/llvm-snapshot.gpg.key -o /etc/apt/keyrings/apt.llvm.org.asc \
    && echo "deb [signed-by=/etc/apt/keyrings/apt.llvm.org.asc] https://apt.llvm.org/noble/ llvm-toolchain-noble-${LLVM_VERSION} main" \
        > /etc/apt/sources.list.d/apt.llvm.org.list \
    && apt-get update && apt-get install -y --no-install-recommends \
        clang-${LLVM_VERSION} llvm-${LLVM_VERSION} llvm-${LLVM_VERSION}-dev \
        lld-${LLVM_VERSION} libclang-${LLVM_VERSION}-dev libclang-rt-${LLVM_VERSION}-dev \
    && rm -rf /var/lib/apt/lists/*
ENV PATH=/usr/lib/llvm-${LLVM_VERSION}/bin:$PATH

# OpenSSL 3 headers and link libraries: `Std.Net.Tls` (FEAT-0334,
# docs/design/20-net-http.md §12.12) links libssl and libcrypto, and the
# TLS tests (`requires: lib:ssl lib:crypto`) make their keys and
# certificates with them. After LLVM, so that the layers above stay cached.
RUN apt-get update && apt-get install -y --no-install-recommends \
        libssl-dev \
    && rm -rf /var/lib/apt/lists/*

# The macOS SDK of the Linux-hosted macOS link (FEAT-0352, ADR-262, ADR-404,
# docs/design/23-distribution.md §5): the Open SDK 11.3 of osxcross-open-sdk,
# pinned in dist/pins.toml ([open-sdk]; tests/macos_link.rs checks that these
# three values are the ones of the pin). It is fetched here, never kept in
# git. The size and the SHA-256 are checked before anything is unpacked. The
# directory of the SDK (the one holding usr/lib/libSystem.B.tbd) is moved to
# the fixed path of CIRKA_OPEN_SDK_DIR, which the tests read; they skip the
# macOS link when it is unset. The list of the archive (and any licence file in
# it) is printed, so that the build log shows it. After LLVM and OpenSSL, so
# that the layers above stay cached.
ARG OPEN_SDK_URL=https://github.com/tpoechtrager/osxcross-open-sdk/releases/download/c5f472a/MacOSX11.3-open-sdk-c5f472a.tar.xz
ARG OPEN_SDK_SIZE=2466832
ARG OPEN_SDK_SHA256=a9b04233059a7b96444553fd5c96095a20fc40a651eebd4351da6d4e4b71e038
ENV CIRKA_OPEN_SDK_DIR=/opt/macos-open-sdk/MacOSX11.3.sdk
RUN set -eu; \
    apt-get update && apt-get install -y --no-install-recommends xz-utils \
    && rm -rf /var/lib/apt/lists/*; \
    work=$(mktemp -d); \
    curl --proto '=https' --tlsv1.2 -fsSL "${OPEN_SDK_URL}" -o "$work/sdk.tar.xz"; \
    size=$(stat -c %s "$work/sdk.tar.xz"); \
    test "$size" = "${OPEN_SDK_SIZE}" \
        || { echo "Open SDK: $size bytes, pinned ${OPEN_SDK_SIZE}" >&2; exit 1; }; \
    echo "${OPEN_SDK_SHA256}  $work/sdk.tar.xz" | sha256sum -c -; \
    tar -tJf "$work/sdk.tar.xz" > "$work/list.txt"; \
    echo "Open SDK archive: $(wc -l < "$work/list.txt") entries; first 30:"; \
    head -n 30 "$work/list.txt"; \
    echo "Open SDK archive: licence files:"; \
    { grep -i 'licen[cs]e' "$work/list.txt" || echo "(none)"; } | head -n 40; \
    mkdir "$work/x"; \
    tar -xJf "$work/sdk.tar.xz" -C "$work/x"; \
    stub=$(find "$work/x" -path '*/usr/lib/libSystem.B.tbd' | head -n 1); \
    test -n "$stub" \
        || { echo "Open SDK: no usr/lib/libSystem.B.tbd in the archive" >&2; exit 1; }; \
    root=$(dirname "$(dirname "$(dirname "$stub")")"); \
    mkdir -p "$(dirname "${CIRKA_OPEN_SDK_DIR}")"; \
    mv "$root" "${CIRKA_OPEN_SDK_DIR}"; \
    chmod -R a+rX "$(dirname "${CIRKA_OPEN_SDK_DIR}")"; \
    echo "Open SDK at ${CIRKA_OPEN_SDK_DIR}:"; ls "${CIRKA_OPEN_SDK_DIR}"; \
    rm -rf "$work"

USER ${USERNAME}
WORKDIR /work
CMD ["bash"]
