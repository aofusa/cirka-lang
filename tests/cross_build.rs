//! The cross builds of the toolchain for Windows and macOS (FEAT-0053,
//! FEAT-0054, ADR-252 to ADR-254): the Dockerfiles, `scripts/build-cross.sh`
//! (with a fake `docker`), the control line `ci-cross` of
//! `scripts/ci-plan.py` and `scripts/check-cross-artifacts.py` (with PE and
//! Mach-O files made here). Nothing is built; the Docker builds themselves
//! run in CI when the head commit asks (`ci-cross:`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// A fresh, empty directory for one use (the tests run in parallel), which
/// is removed when the guard is dropped.
struct Tmp(PathBuf);

impl std::ops::Deref for Tmp {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fresh(name: &str) -> Tmp {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!("cirka-cross-{name}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

// ---- the Dockerfiles ----

/// The lines that start a stage: `FROM <image> AS <name>`.
fn stages(dockerfile: &str) -> Vec<(String, String)> {
    dockerfile
        .lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            match w.as_slice() {
                ["FROM", image, "AS", name] => Some((image.to_string(), name.to_string())),
                _ => None,
            }
        })
        .collect()
}

#[test]
fn dockerfiles_have_the_stages_and_pins() {
    // The packages of the compilers: macOS builds one per universal2 run
    // (BUG-0203).
    for (file, base, want, packages) in [
        (
            "docker/Dockerfile.windows",
            "messense/cargo-xwin",
            &["tool-builder", "cacher", "builder", "tests", "artifact"][..],
            "-p cirka -p achc",
        ),
        (
            "docker/Dockerfile.macos",
            "messense/cargo-zigbuild",
            &[
                "tool-builder",
                "open-sdk",
                "sdk",
                "cacher",
                "sdl3",
                "moltenvk",
                "builder",
                "artifact",
            ][..],
            "-p \"$p\"",
        ),
    ] {
        let text = read(file);
        let st = stages(&text);
        let names: Vec<&str> = st.iter().map(|(_, n)| n.as_str()).collect();
        assert_eq!(names, want, "{file}");
        // The base image is pinned by digest (the same as veil-proxy's).
        let (image, _) = &st[0];
        let (name, digest) = image
            .split_once("@sha256:")
            .unwrap_or_else(|| panic!("{file}: {image}"));
        assert!(name.starts_with(base), "{file}: {name}");
        assert!(
            digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()),
            "{file}: {digest}"
        );
        // The artifact stage holds only the files.
        assert_eq!(st[st.len() - 1].0, "scratch", "{file}");
        assert!(
            text.contains("ENTRYPOINT"),
            "{file}: docker create needs one on scratch"
        );
        // The runtime is built only when asked (`--runtime`).
        assert!(text.contains("ARG BUILD_RUNTIME=0"), "{file}");
        assert!(text.contains(packages), "{file}");
        assert!(text.contains("--locked"), "{file}");
    }
}

#[test]
fn the_windows_build_links_the_c_runtime_statically() {
    let text = read("docker/Dockerfile.windows");
    assert!(text.contains("target-feature=+crt-static"));
    // The CRT libraries ship without PDBs: LNK4099 for each would bury the
    // real warnings.
    assert!(text.contains("link-arg=/ignore:4099"));
    assert!(text.contains("x86_64-pc-windows-msvc"));
    assert!(text.contains("cargo xwin build"));
    assert!(text.contains("COPY --from=cacher /xwin-cache /xwin-cache"));
}

/// The runtime stage builds both flavours into the layout the driver takes
/// (ADR-283), and the test stage (ADR-284) runs only when asked, with the
/// dev image's LLVM passed in (not written here), xwin's directories in
/// the log, and scripts/build-win-tests.sh.
#[test]
fn the_windows_image_builds_the_runtime_and_the_test_binaries_when_asked() {
    let text = read("docker/Dockerfile.windows");
    for want in [
        "--features debug-rt",
        "/out/rt/$t/cirka_rt.lib",
        "/out/rt/$t/debug/cirka_rt.lib",
        "ARG BUILD_TESTS=0",
        "ARG LLVM_VERSION=\n",
        "if [ \"${BUILD_TESTS}\" = 1 ]; then",
        "find \"$XWIN_CACHE_DIR\" -maxdepth 4 -type d",
        "/etc/os-release",
        "signed-by=/etc/apt/keyrings/apt.llvm.org.asc",
        "\"$llvm/clang\" --version",
        "\"$llvm/lld-link\" --version",
        "rustc --version",
        "scripts/build-win-tests.sh /out/tests-win",
        "CIRKA_WINDOWS_SDK_DIR=",
        "CIRKA_RUNTIME_DIR=/out/rt",
        "COPY --from=tests /out/ /",
    ] {
        assert!(text.contains(want), "Dockerfile.windows lacks {want:?}");
    }
    // The LLVM version is the dev image's, written once.
    let dev = read("Dockerfile");
    let llvm = dev
        .lines()
        .find_map(|l| l.strip_prefix("ARG LLVM_VERSION="))
        .expect("ARG LLVM_VERSION in Dockerfile");
    assert!(!text.contains(&format!("clang-{llvm}")), "{llvm}");
    assert!(!text.contains(&format!("llvm-{llvm}")), "{llvm}");
    let script = read("scripts/build-win-tests.sh");
    for want in [
        "tests/cirkalang/windows-smoke.txt",
        "--runtime=$runtime",
        "cargo xwin test --no-run --release --locked -p cirka-runtime",
        "--message-format=json",
        "--test-threads=1",
        "manifest.tsv",
    ] {
        assert!(script.contains(want), "build-win-tests.sh lacks {want:?}");
    }
}

/// The program list of the Windows test binaries: 15 to 30 programs of
/// tests/cirkalang/run that exist, have an expected output, and use
/// nothing that is not ported or cannot run there (FEAT-1043: sockets,
/// processes; `/tmp`; `-- requires:`; C helpers).
#[test]
fn the_windows_program_list_names_portable_run_tests() {
    let list = read("tests/cirkalang/windows-smoke.txt");
    let entries: Vec<&str> = list
        .lines()
        .map(|l| l.split('#').next().unwrap().trim())
        .filter(|l| !l.is_empty())
        .collect();
    assert!(
        (15..=30).contains(&entries.len()),
        "{} programs",
        entries.len()
    );
    let run = root().join("tests/cirkalang/run");
    for e in &entries {
        let src = std::fs::read_to_string(run.join(format!("{e}.cirka")))
            .unwrap_or_else(|err| panic!("{e}: {err}"));
        assert!(run.join(format!("{e}.stdout")).is_file(), "{e}: no .stdout");
        assert!(!run.join(format!("{e}.c")).exists(), "{e}: a C helper");
        for bad in [
            "/tmp",
            "/proc",
            "Std.Net",
            "Std.Process",
            "Std.Async",
            "-- requires:",
            "-- sockets:",
        ] {
            assert!(!src.contains(bad), "{e} uses {bad}");
        }
    }
    let mut sorted = entries.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), entries.len(), "an entry is listed twice");
}

#[test]
fn the_macos_build_is_universal2() {
    let text = read("docker/Dockerfile.macos");
    assert!(text.contains("universal2-apple-darwin"));
    assert!(text.contains("--target aarch64-apple-darwin"));
    assert!(text.contains("--target x86_64-apple-darwin"));
    assert!(text.contains("cargo zigbuild"));
    // One package per universal2 run: one run of both paired the slices of
    // the two binaries by the order they were built (BUG-0203).
    assert!(text.contains("for p in cirka achc; do"));
    assert!(!text.contains("-p cirka -p achc"));
    // The shipped `cirka` is built without debug info (FEAT-0347 R5b2), and
    // `achc` is not given the variable: the one line outside comments that
    // names it sets it in the `cirka` branch only, and the build takes it
    // through `env $strip`.
    let sets: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#') && l.contains("CARGO_PROFILE_RELEASE_STRIP"))
        .collect();
    assert_eq!(
        sets,
        [
            "if [ \"$p\" = cirka ]; then strip=CARGO_PROFILE_RELEASE_STRIP=debuginfo; else strip=; fi; \\"
        ]
    );
    assert!(text.contains(
        "env $strip cargo zigbuild --release --locked --target universal2-apple-darwin -p \"$p\""
    ));
}

/// The macOS runtime stage builds the four archives (two architectures,
/// release and debug) with the flags of `build-runtime.sh --target` and
/// lays them out as the driver looks for them (ADR-286).
#[test]
fn the_macos_image_builds_the_runtime_for_both_architectures_and_flavours() {
    let text = read("docker/Dockerfile.macos");
    for want in [
        "ARG BUILD_RUNTIME=0",
        "if [ \"${BUILD_RUNTIME}\" = 1 ]; then",
        "for t in aarch64-apple-darwin x86_64-apple-darwin; do",
        "--features debug-rt",
        "export RUSTFLAGS=\"\"",
        "--target-dir \"target/rt-$t\"",
        "--target-dir \"target/rt-debug-$t\"",
        "/out/rt/$t/libcirka_rt.a",
        "/out/rt/$t/debug/libcirka_rt.a",
    ] {
        assert!(text.contains(want), "Dockerfile.macos lacks {want:?}");
    }
    // The flags are those of the script for another target: none.
    let script = read("scripts/build-runtime.sh");
    assert!(
        script.contains("plain=\"\""),
        "build-runtime.sh changed its flags"
    );
    assert!(script.contains(
        "RUSTFLAGS=\"$plain\" cargo build -q -p cirka-runtime --release --target \"$t\""
    ));
}

/// The Rust version is not written twice: `build-cross.sh` reads the
/// channel of rust-toolchain.toml and passes it, the Dockerfiles install it,
/// pin it with `RUSTUP_TOOLCHAIN` (a variable of the base image would
/// override the file) and fail unless `rustc` is that version.
#[test]
fn the_toolchain_is_pinned_and_asserted_from_the_toolchain_file() {
    let toolchain = read("rust-toolchain.toml");
    let channel = toolchain
        .lines()
        .find_map(|l| l.trim().strip_prefix("channel"))
        .and_then(|l| l.split('"').nth(1))
        .expect("a channel in rust-toolchain.toml")
        .to_string();
    let script = read("scripts/build-cross.sh");
    assert!(script.contains("rust-toolchain.toml"));
    assert!(script.contains(r#"--build-arg "RUST_CHANNEL=$channel""#));
    for file in ["docker/Dockerfile.windows", "docker/Dockerfile.macos"] {
        let text = read(file);
        assert!(text.contains("ARG RUST_CHANNEL="), "{file}");
        assert!(
            text.contains("rustup toolchain install \"${RUST_CHANNEL}\""),
            "{file}"
        );
        assert!(
            text.contains("ENV RUSTUP_TOOLCHAIN=${RUST_CHANNEL}"),
            "{file}"
        );
        // The image fails to build unless rustc is the pinned channel (ec1a908:
        // a `case` on the whole version line, not a `grep` of a substring).
        assert!(
            text.contains(r#"RUN case "$(rustc --version)" in "rustc ${RUST_CHANNEL} "*) ;;"#),
            "{file}"
        );
        assert!(text.contains("exit 1 ;; esac"), "{file}");
        let code: String = text
            .lines()
            .filter(|l| !l.trim_start().starts_with('#'))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !code.contains(&channel),
            "{file} repeats the Rust version {channel}"
        );
    }
}

/// The mingw-w64 trial (FEAT-0351, D2; 23-distribution.md §4.2) sees no
/// Microsoft file: its stages start from Ubuntu or from each other, never
/// from the cargo-xwin image, and nothing names xwin's cache. The C side of
/// the link is the llvm-mingw release of dist/pins.toml, checked by size
/// and SHA-256; the Rust version comes from rust-toolchain.toml as in the
/// other cross images. The link lines run clang without its configuration
/// file, with the driver's MINGW_CONFIG_ARGS, and put `-lmingwex -lucrt`
/// before both runtimes (BUG-0028).
#[test]
fn the_mingw_trial_image_uses_no_microsoft_file_and_the_pinned_llvm_mingw() {
    let file = "docker/Dockerfile.windows-mingw-trial";
    let text = read(file);
    let st = stages(&text);
    let names: Vec<&str> = st.iter().map(|(_, n)| n.as_str()).collect();
    assert_eq!(
        names,
        ["tool", "llvm-mingw", "rust", "gnullvm", "trial", "artifact"],
        "{file}"
    );
    for (i, (image, name)) in st.iter().enumerate() {
        let earlier = names[..i].contains(&image.as_str());
        assert!(
            image == "ubuntu:24.04" || earlier || (image == "scratch" && name == "artifact"),
            "{file}: stage {name} starts from {image}"
        );
    }
    let code: String = text
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n");
    let lower = code.to_lowercase();
    for refused in ["xwin", "msvc-crt", "windows sdk", "/sdk/lib", "lib/um/"] {
        assert!(!lower.contains(refused), "{file} names {refused:?}");
    }
    for want in [
        "COPY dist/pins.toml /pins/pins.toml",
        "p[\"llvm-mingw\"]",
        "a = g[\"linux-x86_64\"]",
        "test \"$crt\" = ucrt",
        "test \"$got\" = \"$size\"",
        "sha256sum -c -",
        "ARG RUST_CHANNEL=",
        "ENV RUSTUP_TOOLCHAIN=${RUST_CHANNEL}",
        r#"RUN case "$(rustc --version)" in "rustc ${RUST_CHANNEL} "*) ;;"#,
        "x86_64-pc-windows-gnullvm",
        "--target x86_64-unknown-linux-gnu -p cirka",
        "-p cirka-runtime --features debug-rt",
        "bash scripts/build-mingw-trial.sh /out/mingw-trial",
        "FROM scratch AS artifact",
        "ENTRYPOINT",
    ] {
        assert!(code.contains(want), "{file} lacks {want:?}");
    }
    let toolchain = read("rust-toolchain.toml");
    let channel = toolchain
        .lines()
        .find_map(|l| l.trim().strip_prefix("channel"))
        .and_then(|l| l.split('"').nth(1))
        .expect("a channel in rust-toolchain.toml");
    assert!(!code.contains(channel), "{file} repeats the Rust version");
    // The pin it reads is the UCRT release, with a SHA-256 for Linux.
    let pins = read("dist/pins.toml");
    assert!(pins.contains("[llvm-mingw.linux-x86_64]"));
    assert!(pins.contains("crt = \"ucrt\""));
    // The link lines of the trial script.
    let script = read("scripts/build-mingw-trial.sh");
    let native = read("crates/cirka-driver/src/native.rs");
    let at = native
        .find("pub const MINGW_CONFIG_ARGS")
        .expect("MINGW_CONFIG_ARGS in native.rs");
    let block = &native[at..at + native[at..].find("];").unwrap()];
    let config: Vec<&str> = block.split('"').skip(1).step_by(2).collect();
    assert_eq!(config.len(), 4, "{block}");
    for arg in config {
        assert!(script.contains(arg), "the trial lacks {arg}");
    }
    for want in [
        "--no-default-config",
        "\"--sysroot=$sysroot\"",
        "-lmingwex -lucrt \"$RT_GNU/${sub}libcirka_rt.a\"",
        "-lmingwex -lucrt \"$RT_MSVC/${sub}cirka_rt.lib\"",
        "--emit=obj",
        "-Wl,--subsystem,console",
        "--coff-imports",
        "-Wl,--Map=",
        "unset CIRKA_WINDOWS_SDK_DIR CIRKA_RUNTIME_DIR",
        r"printf '# name\texecutable\tstdout\texitcode\tstdin\targs\n'",
    ] {
        assert!(script.contains(want), "build-mingw-trial.sh lacks {want:?}");
    }
}

#[test]
fn the_build_context_leaves_out_build_output_and_secrets() {
    let ignore = read(".dockerignore");
    let lines: Vec<&str> = ignore.lines().map(str::trim).collect();
    for want in ["target/", "_build/", "docs/artifacts/", ".env", ".git/"] {
        assert!(lines.contains(&want), "{want} is not in .dockerignore");
    }
}

// ---- scripts/build-cross.sh with a fake docker ----

struct Run {
    code: i32,
    stdout: String,
    stderr: String,
    /// The arguments of each call of docker.
    calls: Vec<String>,
}

/// Runs `scripts/build-cross.sh <args>` with a `docker` that logs its
/// arguments, answers `create` with an id and makes the files `cp` copies.
/// `fail_build` makes `docker build` fail. The `z3-build.txt` it copies holds
/// `$FAKE_Z3_STATUS` (default `built`).
fn build_cross(name: &str, args: &[&str], fail_build: bool) -> Run {
    build_cross_env(name, args, fail_build, &[])
}

/// `build_cross` with more variables in the script's environment.
fn build_cross_env(name: &str, args: &[&str], fail_build: bool, env: &[(&str, &str)]) -> Run {
    build_cross_script(
        &root().join("scripts/build-cross.sh"),
        name,
        args,
        fail_build,
        env,
    )
}

/// `build_cross_env` with the script at `script` (a copy in a tree of a
/// test's own, which reads that tree's `dist/pins.toml`).
fn build_cross_script(
    script: &Path,
    name: &str,
    args: &[&str],
    fail_build: bool,
    env: &[(&str, &str)],
) -> Run {
    let dir = fresh(name);
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let log = dir.join("docker.log");
    let fake = bin.join("docker");
    cirka_integration::write_executable(
        &fake,
        r#"#!/bin/sh
echo "$*" >> "$FAKE_DOCKER_LOG"
case "$1" in
    build) if [ -n "$FAKE_DOCKER_FAIL" ]; then echo "build failed" >&2; exit 1; fi ;;
    create) echo fakecid ;;
    cp) case "$2" in *:/rt | *:/tests-win | *:/sdl3 | *:/moltenvk | *:/mingw-trial | *:/maps | *:/lib/cirka/rt) mkdir -p "$3" ;; *:/z3-build.txt) printf '%s\n' "${FAKE_Z3_STATUS-built}" > "$3" ;; *) printf x > "$3" ;; esac ;;
    rm | rmi) ;;
    *) echo "unexpected: docker $*" >&2; exit 9 ;;
esac
"#,
        0o755,
    );
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut cmd = Command::new("bash");
    cmd.arg(script)
        .args(args)
        .env("PATH", path)
        .env("FAKE_DOCKER_LOG", &log);
    for (k, v) in env {
        cmd.env(k, v);
    }
    if fail_build {
        cmd.env("FAKE_DOCKER_FAIL", "1");
    }
    let out = cmd.output().unwrap();
    let calls = std::fs::read_to_string(&log)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect();
    Run {
        code: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        calls,
    }
}

fn first_word(call: &str) -> &str {
    call.split_whitespace().next().unwrap_or("")
}

#[test]
fn build_cross_builds_copies_and_removes_its_own_image() {
    for (os, files) in [
        ("windows", ["cirka.exe", "achc.exe"]),
        ("macos", ["cirka", "achc"]),
    ] {
        let tmp = fresh(&format!("run-{os}"));
        let out = tmp.join("out");
        let run = build_cross(
            &format!("script-{os}"),
            &[os, "--out", out.to_str().unwrap()],
            false,
        );
        assert_eq!(run.code, 0, "{}", run.stderr);
        let words: Vec<&str> = run.calls.iter().map(|c| first_word(c)).collect();
        assert_eq!(
            words,
            ["build", "create", "cp", "cp", "rm", "rmi"],
            "{:?}",
            run.calls
        );
        let build = &run.calls[0];
        assert!(
            build.contains(&format!("-f docker/Dockerfile.{os}")),
            "{build}"
        );
        assert!(build.contains("--target artifact"), "{build}");
        assert!(build.contains("--build-arg BUILD_RUNTIME=0"), "{build}");
        assert!(build.contains("--build-arg RUST_CHANNEL="), "{build}");
        let tag = build
            .split_whitespace()
            .skip_while(|w| *w != "-t")
            .nth(1)
            .unwrap();
        assert!(tag.starts_with(&format!("cirka-cross-{os}:")), "{tag}");
        assert_eq!(run.calls[1], format!("create {tag}"));
        assert_eq!(run.calls[4], "rm fakecid");
        assert_eq!(run.calls[5], format!("rmi {tag}"));
        for (i, f) in files.iter().enumerate() {
            assert!(out.join(f).is_file(), "{f}");
            assert!(
                run.calls[2 + i].starts_with(&format!("cp fakecid:/{f} ")),
                "{:?}",
                run.calls
            );
        }
    }
}

#[test]
fn build_cross_defaults_to_the_ignored_artifacts_directory() {
    // The default directory is in docs/artifacts/, which git ignores.
    let script = read("scripts/build-cross.sh");
    assert!(script.contains(r#"out="$root/docs/artifacts/cross/$os""#));
    assert!(
        read(".gitignore")
            .lines()
            .any(|l| l.trim() == "docs/artifacts/")
    );
}

#[test]
fn build_cross_runtime_passes_the_argument_and_copies_the_archives() {
    let tmp = fresh("runtime-out");
    let out = tmp.join("out");
    let run = build_cross(
        "script-rt",
        &["macos", "--runtime", "--out", out.to_str().unwrap()],
        false,
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(
        run.calls[0].contains("--build-arg BUILD_RUNTIME=1"),
        "{:?}",
        run.calls
    );
    assert!(
        run.calls.iter().any(|c| c.starts_with("cp fakecid:/rt ")),
        "{:?}",
        run.calls
    );
    assert!(out.join("rt").is_dir());
    // The SDL3 of the Mac (FEAT-0335) comes with the runtime, on macOS only.
    assert!(
        run.calls.iter().any(|c| c.starts_with("cp fakecid:/sdl3 ")),
        "{:?}",
        run.calls
    );
    assert!(out.join("sdl3").is_dir());
    // So does MoltenVK's (P4-4f2): the Mac has no Vulkan SDK.
    assert!(
        run.calls
            .iter()
            .any(|c| c.starts_with("cp fakecid:/moltenvk ")),
        "{:?}",
        run.calls
    );
    assert!(out.join("moltenvk").is_dir());
    let win = fresh("runtime-win-out");
    let run = build_cross(
        "script-rt-win",
        &["windows", "--runtime", "--out", win.to_str().unwrap()],
        false,
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(
        !run.calls.iter().any(|c| c.contains(":/sdl3")),
        "{:?}",
        run.calls
    );
    assert!(!win.join("sdl3").exists());
    assert!(!win.join("moltenvk").exists());
}

/// `--tests` (windows only) builds the runtime and the test binaries:
/// `BUILD_TESTS=1`, `BUILD_RUNTIME=1`, the LLVM version of the dev image,
/// and `tests-win/` copied out.
#[test]
fn build_cross_tests_builds_the_windows_test_binaries() {
    let tmp = fresh("tests-out");
    let out = tmp.join("out");
    let run = build_cross(
        "script-tests",
        &["windows", "--tests", "--out", out.to_str().unwrap()],
        false,
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    let build = &run.calls[0];
    let dev = read("Dockerfile");
    let llvm = dev
        .lines()
        .find_map(|l| l.strip_prefix("ARG LLVM_VERSION="))
        .unwrap();
    for want in [
        "--build-arg BUILD_RUNTIME=1".to_string(),
        "--build-arg BUILD_TESTS=1".to_string(),
        format!("--build-arg LLVM_VERSION={llvm}"),
    ] {
        assert!(build.contains(&want), "{want}: {build}");
    }
    for copied in ["cp fakecid:/rt ", "cp fakecid:/tests-win "] {
        assert!(
            run.calls.iter().any(|c| c.starts_with(copied)),
            "{copied}: {:?}",
            run.calls
        );
    }
    assert!(out.join("tests-win").is_dir());
    // Without it, no tests (and the arguments are still passed).
    let run = build_cross(
        "script-no-tests",
        &["windows", "--out", out.to_str().unwrap()],
        false,
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(
        run.calls[0].contains("--build-arg BUILD_TESTS=0"),
        "{:?}",
        run.calls
    );
    assert!(
        !run.calls.iter().any(|c| c.contains(":/tests-win")),
        "{:?}",
        run.calls
    );
    assert!(out.join("tests-win").is_dir(), "an older tests-win stays");
    // macOS has no test binaries.
    let run = build_cross("script-tests-mac", &["macos", "--tests"], false);
    assert_eq!(run.code, 2, "{}", run.stderr);
    assert!(
        run.stderr.contains("--tests is for windows only"),
        "{}",
        run.stderr
    );
    assert!(run.calls.is_empty(), "{:?}", run.calls);
}

/// Only what the script writes is replaced: an `rt/` of the user's in DIR
/// stays without `--runtime`, and the old files of the same names go.
#[test]
fn build_cross_deletes_only_what_it_writes() {
    let tmp = fresh("keep-out");
    let out = tmp.join("out");
    std::fs::create_dir_all(out.join("rt")).unwrap();
    std::fs::create_dir_all(out.join("sdl3")).unwrap();
    std::fs::write(out.join("sdl3/mine.txt"), "mine").unwrap();
    std::fs::create_dir_all(out.join("moltenvk")).unwrap();
    std::fs::write(out.join("moltenvk/mine.txt"), "mine").unwrap();
    std::fs::write(out.join("rt/mine.txt"), "mine").unwrap();
    std::fs::write(out.join("notes.txt"), "mine").unwrap();
    std::fs::write(out.join("cirka"), "old").unwrap();
    let run = build_cross(
        "script-keep",
        &["macos", "--out", out.to_str().unwrap()],
        false,
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(
        std::fs::read_to_string(out.join("rt/mine.txt")).unwrap(),
        "mine"
    );
    assert_eq!(
        std::fs::read_to_string(out.join("sdl3/mine.txt")).unwrap(),
        "mine"
    );
    assert_eq!(
        std::fs::read_to_string(out.join("moltenvk/mine.txt")).unwrap(),
        "mine"
    );
    assert_eq!(
        std::fs::read_to_string(out.join("notes.txt")).unwrap(),
        "mine"
    );
    assert_eq!(
        std::fs::read_to_string(out.join("cirka")).unwrap(),
        "x",
        "replaced"
    );
    // With --runtime the `rt/` is the script's to replace.
    let run = build_cross(
        "script-keep-rt",
        &["macos", "--runtime", "--out", out.to_str().unwrap()],
        false,
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(!out.join("rt/mine.txt").exists());
    assert!(!out.join("sdl3/mine.txt").exists());
    assert!(!out.join("moltenvk/mine.txt").exists());
}

/// A failed build leaves no image behind and never copies anything; and
/// nothing but this run's container and tag is removed (the fake docker
/// refuses any other command).
#[test]
fn build_cross_cleans_up_after_a_failed_build() {
    let tmp = fresh("fail-out");
    let out = tmp.join("out");
    let run = build_cross(
        "script-fail",
        &["windows", "--out", out.to_str().unwrap()],
        true,
    );
    assert_eq!(run.code, 1, "{}", run.stderr);
    let words: Vec<&str> = run.calls.iter().map(|c| first_word(c)).collect();
    assert_eq!(words, ["build", "rmi"], "{:?}", run.calls);
    assert!(!out.exists());
}

#[test]
fn build_cross_refuses_bad_arguments_without_calling_docker() {
    for args in [
        &[][..],
        &["freebsd"],
        &["windows", "macos"],
        &["windows", "--bogus"],
        &["windows", "--out"],
    ] {
        let run = build_cross("script-bad", args, false);
        assert_eq!(run.code, 2, "{args:?}: {}", run.stderr);
        assert!(run.calls.is_empty(), "{args:?}: {:?}", run.calls);
        assert!(run.stderr.contains("usage"), "{args:?}: {}", run.stderr);
    }
}

/// `build-cross.sh windows-mingw-trial` builds the trial's Dockerfile with
/// no LLVM of the dev image and copies `mingw-trial/` out; it takes neither
/// `--runtime` nor `--tests`.
#[test]
fn build_cross_builds_the_mingw_trial() {
    let tmp = fresh("trial-out");
    let out = tmp.join("out");
    let run = build_cross(
        "script-trial",
        &["windows-mingw-trial", "--out", out.to_str().unwrap()],
        false,
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    let words: Vec<&str> = run.calls.iter().map(|c| first_word(c)).collect();
    assert_eq!(
        words,
        ["build", "create", "cp", "rm", "rmi"],
        "{:?}",
        run.calls
    );
    let build = &run.calls[0];
    assert!(
        build.contains("-f docker/Dockerfile.windows-mingw-trial"),
        "{build}"
    );
    assert!(!build.contains("LLVM_VERSION"), "{build}");
    assert!(
        run.calls[2].starts_with("cp fakecid:/mingw-trial "),
        "{:?}",
        run.calls
    );
    assert!(out.join("mingw-trial").is_dir());
    for flag in ["--runtime", "--tests"] {
        let run = build_cross(
            "script-trial-bad",
            &["windows-mingw-trial", flag, "--out", out.to_str().unwrap()],
            false,
        );
        assert_eq!(run.code, 2, "{flag}: {}", run.stderr);
        assert!(run.calls.is_empty(), "{flag}: {:?}", run.calls);
    }
}

// ---- scripts/ci-plan.py ----

/// The outputs of the plan for a head commit message on a branch, or the
/// error message.
fn plan(message: &str, branch: &str) -> Result<HashMap<String, String>, String> {
    let dir = fresh("plan");
    let out = dir.join("github_output");
    std::fs::write(&out, "").unwrap();
    let r = Command::new("python3")
        .arg("-I")
        .arg(root().join("scripts/ci-plan.py"))
        .env("HEAD_MESSAGE", message)
        .env("REF_NAME", branch)
        .env("GITHUB_OUTPUT", &out)
        .output()
        .unwrap();
    if !r.status.success() {
        return Err(String::from_utf8_lossy(&r.stderr).into_owned());
    }
    Ok(std::fs::read_to_string(&out)
        .unwrap()
        .lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect())
}

fn matrix_names(json: &str, key: &str) -> Vec<String> {
    // The matrix is `{"include":[{"name":"unit",...},...]}`: read the
    // values of `key` without a JSON library.
    let pat = format!("\"{key}\":\"");
    json.match_indices(&pat)
        .map(|(i, _)| {
            let rest = &json[i + pat.len()..];
            rest[..rest.find('"').unwrap()].to_string()
        })
        .collect()
}

/// A run without the control line has no cross job and the test jobs it
/// always had.
#[test]
fn a_run_without_ci_cross_is_unchanged() {
    let p = plan("test commit", "ci/lane-x").unwrap();
    assert_eq!(p["cross"], "");
    assert_eq!(p["parallel"], "3");
    assert_eq!(p["tests"], "1");
    assert_eq!(p["early"], "1");
    assert_eq!(matrix_names(&p["matrix"], "name").len(), 12);
    assert_eq!(plan("x", "ci/run").unwrap()["parallel"], "6");
    // Naming no system is no request.
    assert_eq!(plan("ci-cross: none", "ci/run").unwrap()["cross"], "");
}

#[test]
fn ci_cross_asks_for_the_job_and_gives_up_one_test_job() {
    let p = plan("ci-cross: windows", "ci/lane-x").unwrap();
    assert_eq!(p["cross"], "windows");
    assert_eq!(p["parallel"], "2");
    assert_eq!(p["cross_parallel"], "1");
    assert_eq!(matrix_names(&p["cross_matrix"], "os"), ["windows"]);
    assert_eq!(
        matrix_names(&p["matrix"], "name").len(),
        12,
        "every shard still runs"
    );
    let p = plan("ci-cross: macos,windows", "ci/run").unwrap();
    assert_eq!(p["cross"], "macos,windows");
    assert_eq!(p["parallel"], "5");
    assert_eq!(p["cross_parallel"], "1");
    assert_eq!(
        plan("ci-cross: all", "ci/run").unwrap()["cross"],
        "windows,macos"
    );
    // An explicit ci-parallel is the commit's own choice.
    assert_eq!(
        plan("ci-cross: macos\nci-parallel: 3", "ci/run").unwrap()["parallel"],
        "3"
    );
}

#[test]
fn ci_cross_with_a_shard_keeps_the_total_small() {
    let p = plan("ci-cross: windows,macos\nci-shards: misc", "ci/lane-x").unwrap();
    assert_eq!(matrix_names(&p["matrix"], "name"), ["misc"]);
    assert_eq!(p["early"], "0", "no lint without the shard");
    assert_eq!(p["full"], "false");
    // `none`: only the cross builds, which then run side by side up to the
    // lane's limit; no test job, no lint, no image.
    let p = plan("ci-cross: all\nci-shards: none", "ci/lane-x").unwrap();
    assert_eq!((p["tests"].as_str(), p["early"].as_str()), ("0", "0"));
    assert_eq!(p["cross_parallel"], "2");
    assert_eq!(matrix_names(&p["cross_matrix"], "os"), ["windows", "macos"]);
    let p = plan("ci-cross: macos\nci-shards: none", "ci/run").unwrap();
    assert_eq!(p["cross_parallel"], "1");
}

/// `ci-cross: windows-tests` asks for the Windows build with the test
/// binaries (ADR-284): one entry for Windows, with `tests` and a longer
/// timeout; `all` does not include it.
#[test]
fn ci_cross_windows_tests_asks_for_the_test_binaries() {
    let p = plan("ci-cross: windows-tests\nci-shards: none", "ci/run").unwrap();
    assert_eq!(p["cross"], "windows-tests");
    assert_eq!(matrix_names(&p["cross_matrix"], "os"), ["windows"]);
    assert_eq!(matrix_names(&p["cross_matrix"], "tests"), ["1"]);
    assert!(
        p["cross_matrix"].contains("\"timeout\":120"),
        "{}",
        p["cross_matrix"]
    );
    // With `windows` too, one build: the one with the tests.
    let p = plan("ci-cross: windows, windows-tests, macos", "ci/run").unwrap();
    assert_eq!(matrix_names(&p["cross_matrix"], "os"), ["windows", "macos"]);
    assert_eq!(matrix_names(&p["cross_matrix"], "tests"), ["1", "0"]);
    let p = plan("ci-cross: all", "ci/run").unwrap();
    assert_eq!(matrix_names(&p["cross_matrix"], "tests"), ["0", "0"]);
    // The workflow passes it to the build and the check, and uploads the
    // directory on its own.
    let ci = read(".github/workflows/ci.yml");
    assert!(ci.contains("CROSS_TESTS: ${{ matrix.tests }}"));
    assert!(ci.contains("flags+=(--tests)"));
    assert!(ci.contains("name: cross-${{ matrix.os }}-tests"));
    assert!(ci.contains("windows-tests"));
}

/// `ci-cross: macos-runtime` asks for the macOS build with the runtime
/// (ADR-286): one entry for macOS with `runtime`, not `tests`; `all` does
/// not include it, and it replaces `macos` when both are named.
#[test]
fn ci_cross_macos_runtime_asks_for_the_runtime_archives() {
    let p = plan("ci-cross: macos-runtime\nci-shards: none", "ci/run").unwrap();
    assert_eq!(p["cross"], "macos-runtime");
    assert_eq!(matrix_names(&p["cross_matrix"], "os"), ["macos"]);
    assert_eq!(matrix_names(&p["cross_matrix"], "runtime"), ["1"]);
    assert_eq!(matrix_names(&p["cross_matrix"], "tests"), ["0"]);
    assert!(
        p["cross_matrix"].contains("\"timeout\":120"),
        "{}",
        p["cross_matrix"]
    );
    let p = plan("ci-cross: macos, macos-runtime, windows-tests", "ci/run").unwrap();
    assert_eq!(matrix_names(&p["cross_matrix"], "os"), ["macos", "windows"]);
    assert_eq!(matrix_names(&p["cross_matrix"], "runtime"), ["1", "0"]);
    assert_eq!(matrix_names(&p["cross_matrix"], "tests"), ["0", "1"]);
    let p = plan("ci-cross: all", "ci/run").unwrap();
    assert_eq!(matrix_names(&p["cross_matrix"], "runtime"), ["0", "0"]);
    // Two cross builds (macos-runtime and windows-tests) with `none`
    // run side by side up to the lane's limit; with the tests, one.
    let p = plan(
        "ci-cross: macos-runtime,windows-tests\nci-shards: none",
        "ci/lane-x",
    )
    .unwrap();
    assert_eq!(p["cross_parallel"], "2");
    let ci = read(".github/workflows/ci.yml");
    assert!(ci.contains("CROSS_RUNTIME: ${{ matrix.runtime }}"));
    assert!(ci.contains("flags+=(--runtime)"));
    assert!(ci.contains("macos-runtime"));
}

/// `ci-cross: windows-mingw-trial` (FEAT-0351) is a build of its own: its
/// own entry beside `windows-tests`, never in `all`, and the workflow
/// prints its summaries instead of checking it.
#[test]
fn ci_cross_windows_mingw_trial_is_a_build_of_its_own() {
    let p = plan("ci-cross: windows-mingw-trial\nci-shards: none", "ci/run").unwrap();
    assert_eq!(p["cross"], "windows-mingw-trial");
    assert_eq!(
        matrix_names(&p["cross_matrix"], "os"),
        ["windows-mingw-trial"]
    );
    assert_eq!(matrix_names(&p["cross_matrix"], "tests"), ["0"]);
    assert_eq!(matrix_names(&p["cross_matrix"], "runtime"), ["0"]);
    assert!(
        p["cross_matrix"].contains("\"timeout\":120"),
        "{}",
        p["cross_matrix"]
    );
    let p = plan("ci-cross: windows-tests, windows-mingw-trial", "ci/run").unwrap();
    assert_eq!(
        matrix_names(&p["cross_matrix"], "os"),
        ["windows", "windows-mingw-trial"]
    );
    let p = plan("ci-cross: all", "ci/run").unwrap();
    assert_eq!(matrix_names(&p["cross_matrix"], "os"), ["windows", "macos"]);
    let ci = read(".github/workflows/ci.yml");
    assert!(ci.contains("if [ \"$TARGET_OS\" = windows-mingw-trial ]; then"));
    assert!(ci.contains("windows-mingw-trial` (not in `all`)"));
}

#[test]
fn ci_plan_refuses_a_run_with_nothing_to_do_and_unknown_systems() {
    let e = plan("ci-shards: none", "ci/run").unwrap_err();
    assert!(e.contains("without ci-cross"), "{e}");
    let e = plan("ci-cross: freebsd", "ci/run").unwrap_err();
    assert!(e.contains("unknown ci-cross: freebsd"), "{e}");
}

/// The workflow runs the cross job only from the plan's output, and the
/// header documents the line.
#[test]
fn the_workflow_gates_the_cross_job_on_the_plan() {
    let ci = read(".github/workflows/ci.yml");
    assert!(ci.contains("if: needs.plan.outputs.cross != ''"));
    assert!(ci.contains("ci-cross:"));
    assert!(ci.contains("scripts/build-cross.sh"));
    assert!(ci.contains("scripts/check-cross-artifacts.py"));
    assert!(ci.contains("retention-days: 7"));
}

const BENCH_SHA: &str = "7e5b8180d1e2a0a9a3b6e3c0d7d5f3b4a9c8e7f6";

// ---- ci-memcheck and ci-cases (FEAT-1047) ----

/// The entries of the plan's matrix: (name, timeout, valgrind, cases).
fn matrix_entries(json: &str) -> Vec<(String, u32, String, String)> {
    let names = matrix_names(json, "name");
    let valgrind = matrix_names(json, "valgrind");
    let cases = matrix_names(json, "cases");
    let timeouts: Vec<u32> = json
        .match_indices("\"timeout\":")
        .map(|(i, p)| {
            let rest = &json[i + p.len()..];
            rest[..rest.find(',').unwrap()].parse().unwrap()
        })
        .collect();
    (0..names.len())
        .map(|i| {
            (
                names[i].clone(),
                timeouts[i],
                valgrind[i].clone(),
                cases[i].clone(),
            )
        })
        .collect()
}

/// Without the lines a run sets nothing for memcheck or the case filter.
#[test]
fn a_run_without_ci_memcheck_and_ci_cases_is_unchanged() {
    let p = plan("test commit", "ci/run").unwrap();
    assert_eq!(p["memcheck"], "0");
    assert_eq!(p["cases"], "");
    assert_eq!(p["case_timeout"], "");
    assert_eq!(p["full"], "true");
    for (name, _, valgrind, cases) in matrix_entries(&p["matrix"]) {
        assert_eq!((valgrind.as_str(), cases.as_str()), ("", ""), "{name}");
    }
    assert_eq!(plan("ci-memcheck: 0", "ci/run").unwrap()["memcheck"], "0");
}

/// `ci-memcheck: 1` marks the integration shards only, multiplies their
/// timeout by 10 up to 360 minutes and the harness's case timeout by 10.
#[test]
fn ci_memcheck_marks_the_integration_shards_and_scales_the_timeouts() {
    let p = plan("ci-memcheck: 1", "ci/run").unwrap();
    assert_eq!(p["memcheck"], "1");
    assert_eq!(p["case_timeout"], "18000");
    assert_eq!(p["full"], "true");
    let entries = matrix_entries(&p["matrix"]);
    assert_eq!(entries.len(), 12);
    for (name, timeout, valgrind, _) in entries {
        if ["unit", "runtime"].contains(&name.as_str()) {
            assert_eq!((timeout, valgrind.as_str()), (45, ""), "{name}");
        } else if ["apps", "apps-gui-1", "apps-gui-2", "apps-gui-3"].contains(&name.as_str()) {
            // Its own harness runs valgrind: neither the variables nor the
            // longer timeout.
            assert_eq!((timeout, valgrind.as_str()), (60, ""), "{name}");
        } else {
            assert_eq!((timeout, valgrind.as_str()), (360, "1"), "{name}");
        }
    }
    // 60 minutes x 10 is capped at GitHub's 360.
    let p = plan("ci-memcheck: 1\nci-shards: lint,achc-rest", "ci/run").unwrap();
    assert_eq!(
        matrix_entries(&p["matrix"]),
        [("achc-rest".to_string(), 360, "1".to_string(), String::new())]
    );
    // The apps harness always runs valgrind itself: no memcheck variables.
    let p = plan(
        "ci-memcheck: 1\nci-shards: apps,apps-gui-1,apps-gui-2,apps-gui-3",
        "ci/run",
    )
    .unwrap();
    assert_eq!(
        matrix_entries(&p["matrix"]),
        [
            ("apps".to_string(), 60, String::new(), String::new()),
            ("apps-gui-1".to_string(), 60, String::new(), String::new()),
            ("apps-gui-2".to_string(), 60, String::new(), String::new()),
            ("apps-gui-3".to_string(), 60, String::new(), String::new())
        ]
    );
    // The old name of the one shard is no shard any more.
    let e = plan("ci-shards: apps-gui", "ci/run").unwrap_err();
    assert!(e.contains("unknown shard: apps-gui"), "{e}");
}

/// `tests/apps.rs` is split in four shards by test name (FEAT-0339,
/// FEAT-0341, FEAT-0342): `apps` skips `apps_gui_1`, `apps_gui_2` and
/// `apps_gui_3` and nothing else, each GUI shard runs exactly its one, every
/// one of the 8 test functions is in exactly one shard, and every run that
/// selects no shard (a full run, a memcheck run) has all four.
#[test]
fn apps_gui_shards_are_of_their_own_and_apps_skips_only_them() {
    // The test functions of the binary, from the source.
    let src = read("tests/apps.rs");
    let mut tests: Vec<String> = Vec::new();
    let mut lines = src.lines();
    while let Some(l) = lines.next() {
        if l.trim() == "#[test]" {
            let f = lines.next().unwrap_or("");
            let name = f.strip_prefix("fn ").and_then(|r| r.split('(').next());
            tests.push(
                name.unwrap_or_else(|| panic!("no fn after #[test]: {f}"))
                    .to_string(),
            );
        }
    }
    tests.sort();
    assert_eq!(
        tests,
        [
            "apps",
            "apps_gui_1",
            "apps_gui_2",
            "apps_gui_3",
            "apps_harness_machinery",
            "apps_harness_selftest",
            "apps_harness_tests_line",
            "apps_harness_units"
        ]
    );
    let gui_tests = ["apps_gui_1", "apps_gui_2", "apps_gui_3"];
    for msg in ["test commit", "ci-memcheck: 1", "ci-bench: none"] {
        let p = plan(msg, "ci/run").unwrap();
        let names = matrix_names(&p["matrix"], "name");
        let cmds = matrix_names(&p["matrix"], "cmds");
        let cmd_of = |shard: &str| {
            let i = names
                .iter()
                .position(|n| n == shard)
                .unwrap_or_else(|| panic!("{msg}: no shard {shard} in {names:?}"));
            cmds[i].clone()
        };
        // `apps` skips exactly the three GUI functions, and runs selfhost.
        let apps = cmd_of("apps");
        assert!(
            apps.contains(
                "test apps -- --exact --skip apps_gui_1 --skip apps_gui_2 --skip apps_gui_3"
            ),
            "{apps}"
        );
        assert_eq!(apps.matches("--skip").count(), 3, "{apps}");
        assert!(apps.contains("test selfhost"), "{apps}");
        // Each GUI shard runs exactly its one function, and nothing else.
        for (shard, test) in [
            ("apps-gui-1", "apps_gui_1"),
            ("apps-gui-2", "apps_gui_2"),
            ("apps-gui-3", "apps_gui_3"),
        ] {
            let gui = cmd_of(shard);
            assert!(
                gui.contains(&format!("test apps -- --exact {test}")),
                "{gui}"
            );
            for other in gui_tests.iter().filter(|t| **t != test) {
                assert!(!gui.contains(other), "{gui}");
            }
            assert!(
                !gui.contains("--skip") && !gui.contains("selfhost"),
                "{gui}"
            );
        }
        // The old shard is gone.
        assert!(!names.iter().any(|n| n == "apps-gui"), "{names:?}");
        // `--exact --skip apps_gui_1 --skip apps_gui_2 --skip apps_gui_3`
        // leaves out only the three (the other five names are not equal to
        // them); each `--exact apps_gui_<n>` runs only its one. So the 8
        // names are covered once: 5 by `apps`, one by each GUI shard.
        let skipped: Vec<&String> = tests
            .iter()
            .filter(|t| gui_tests.contains(&t.as_str()))
            .collect();
        assert_eq!(skipped.len(), 3);
        assert_eq!(tests.len() - skipped.len(), 5);
        assert_eq!(tests.len(), 8);
    }
}

/// It works with the shards, the filter and the case filter, and the case
/// filter alone makes the run no full run.
#[test]
fn ci_cases_sets_the_case_filter_and_ends_the_full_run() {
    let p = plan(
        "ci-memcheck: 1\nci-cases: net_tls_\nci-shards: cirkalang-run\nci-filter: cirkalang_run --exact",
        "ci/lane-x",
    )
    .unwrap();
    assert_eq!(p["full"], "false");
    assert_eq!(p["cases"], "net_tls_");
    assert_eq!(
        matrix_entries(&p["matrix"]),
        [(
            "cirkalang-run".to_string(),
            360,
            "1".to_string(),
            "net_tls_".to_string()
        )]
    );
    let p = plan("ci-cases: net_tls_", "ci/run").unwrap();
    assert_eq!((p["full"].as_str(), p["memcheck"].as_str()), ("false", "0"));
    for (name, _, valgrind, cases) in matrix_entries(&p["matrix"]) {
        // The plan passes the case filter to the apps shards since FEAT-1054
        // (their entries go through run_suite; it was left out in 9d3100ca):
        // only the shards with no integration binary get none.
        let want = if ["lint", "unit", "runtime"].contains(&name.as_str()) {
            ""
        } else {
            "net_tls_"
        };
        assert_eq!((valgrind.as_str(), cases.as_str()), ("", want), "{name}");
    }
    let e = plan("ci-cases: a;b", "ci/run").unwrap_err();
    assert!(e.contains("ci-cases"), "{e}");
}

/// The shards that must count a native run under valgrind in a memcheck run
/// (and only then).
#[test]
fn ci_memcheck_requires_runs_under_valgrind_in_the_counted_shards() {
    let p = plan("ci-memcheck: 1", "ci/run").unwrap();
    let need = matrix_names(&p["matrix"], "need_runs");
    let names = matrix_names(&p["matrix"], "name");
    for (n, r) in names.iter().zip(&need) {
        let want = ["achc-run", "achc-diff", "cirkalang-run", "misc"].contains(&n.as_str());
        assert_eq!(r == "1", want, "{n}");
    }
    let p = plan("test commit", "ci/run").unwrap();
    assert!(
        matrix_names(&p["matrix"], "need_runs")
            .iter()
            .all(|r| r.is_empty())
    );
}

/// The Counts step's checks: no case ran under `ci-cases`, and no native run
/// under valgrind in a memcheck run (scripts/test-counts.py).
#[test]
fn test_counts_fails_a_run_with_no_cases_or_no_valgrind_runs() {
    let counts = |log: &str, args: &[&str]| {
        let dir = fresh("counts");
        let path = dir.join("shard.log");
        std::fs::write(&path, log).unwrap();
        let r = Command::new("python3")
            .arg("-I")
            .arg(root().join("scripts/test-counts.py"))
            .args(args)
            .arg(&path)
            .output()
            .unwrap();
        (
            r.status.success(),
            String::from_utf8_lossy(&r.stderr).into_owned(),
        )
    };
    let ran = "[cirkalang-run] 2 passed, 0 failed, 0 skipped\n\
               [cirkalang-run] memcheck: left out a: memcheck: skip\n\
               [cirkalang-run] memcheck: 4 native runs under valgrind\n\
               [cirkalang-type-fail] 0 passed, 0 failed, 0 skipped\n";
    let forbid = ["--forbid-skip", "memcheck skipped|tsan"];
    let both = ["--require-cases", "net_tls_", "--require-valgrind"];
    // Suites with 0 cases beside one with cases: the shard counts.
    assert!(counts(ran, &[forbid.as_slice(), both.as_slice()].concat()).0);
    // The left-out line says `memcheck: skip` but is no forbidden skip (above).
    // Nothing matched the filter anywhere in the shard.
    let none = "[cirkalang-run] 0 passed, 0 failed, 0 skipped\n\
                [cirkalang-run] memcheck: 0 native runs under valgrind\n";
    let (ok, err) = counts(none, &["--require-cases", "net_tls_"]);
    assert!(!ok && err.contains("'net_tls_' matched no case"), "{err}");
    // Cases ran, but none through valgrind (all `memcheck: skip`).
    let none = "[cirkalang-run] 3 passed, 0 failed, 0 skipped\n\
                [cirkalang-run] memcheck: left out a: memcheck: skip\n\
                [cirkalang-run] memcheck: 0 native runs under valgrind\n";
    let (ok, err) = counts(none, &["--require-valgrind"]);
    assert!(
        !ok && err.contains("no native run went through valgrind"),
        "{err}"
    );
    // A memcheck run whose logs have no memcheck line at all fails too.
    let (ok, _) = counts(
        "[cirkalang-run] 3 passed, 0 failed, 0 skipped\n",
        &["--require-valgrind"],
    );
    assert!(!ok);
    // The one-line form of a suite with no run under valgrind counts all its
    // cases, and the left-out lines of either form are no skips.
    let all = "[cirkalang-parse] 5 passed, 0 failed, 0 skipped\n\
               [cirkalang-parse] memcheck: left out all 5 cases: no counted native run (interpreter only, or the suite runs its own programs)\n\
               [cirkalang-parse] memcheck: 0 native runs under valgrind\n\
               [cirkalang-run] 1 passed, 0 failed, 0 skipped\n\
               [cirkalang-run] memcheck: 2 native runs under valgrind\n";
    assert!(
        counts(
            all,
            &[forbid.as_slice(), ["--require-valgrind"].as_slice()].concat()
        )
        .0
    );
    let (_, json) = {
        let dir = fresh("counts-left-out");
        let path = dir.join("shard.log");
        std::fs::write(&path, all).unwrap();
        let r = Command::new("python3")
            .arg("-I")
            .arg(root().join("scripts/test-counts.py"))
            .arg(&path)
            .output()
            .unwrap();
        (
            r.status.success(),
            String::from_utf8_lossy(&r.stdout).into_owned(),
        )
    };
    assert!(json.contains("@harness-left-out\t5"), "{json}");
    assert!(json.contains("@harness-valgrind-runs\t2"), "{json}");
    // Without the options, the same logs pass.
    assert!(counts(none, &[]).0);
}

/// A memcheck run is refused beside a bless run and the speed jobs, and a
/// value other than 1 or 0 is refused.
#[test]
fn ci_memcheck_is_refused_with_bless_and_the_speed_jobs() {
    for other in [
        "ci-mode: bless".to_string(),
        format!("ci-bench: {BENCH_SHA}"),
        "ci-bootstrap-measure: 1".to_string(),
        "ci-dense-bench: 1".to_string(),
    ] {
        let e = plan(&format!("ci-memcheck: 1\n{other}"), "ci/run").unwrap_err();
        assert!(e.contains("ci-memcheck cannot be combined"), "{other}: {e}");
    }
    assert!(plan("ci-memcheck: yes", "ci/run").is_err());
    assert!(plan("ci-memcheck: 0\nci-mode: bless", "ci/run").is_ok());
}

/// The workflow passes the variables to the test jobs, and ci-docker.sh
/// on to the container, only when set.
#[test]
fn the_workflow_passes_memcheck_to_the_programs() {
    let ci = read(".github/workflows/ci.yml");
    for v in [
        "CIRKA_ALLOC: ${{ matrix.valgrind == '1' && 'system' || '' }}",
        "CIRKA_VALGRIND: ${{ matrix.valgrind == '1' && '1' || '' }}",
        "CIRKA_TEST_FILTER: ${{ matrix.cases }}",
        "MEMCHECK: ${{ needs.plan.outputs.memcheck }}",
    ] {
        assert!(ci.contains(v), "{v}");
    }
    let docker = read("scripts/ci-docker.sh");
    for v in [
        "CIRKA_ALLOC",
        "CIRKA_VALGRIND",
        "CIRKA_TEST_CASE_TIMEOUT",
        "CIRKA_TEST_FILTER",
    ] {
        assert!(docker.contains(v), "{v}");
    }
    // The apps harness's own rule is unchanged.
    assert!(ci.contains("CIRKA_Z3|memcheck skipped'"));
    assert!(ci.contains("--require-cases"));
    assert!(ci.contains("--require-valgrind"));
}

/// `ci-bench` and `ci-cross` are refused together: the bench job (after
/// `fmt`) and the cross jobs (after the plan) both run beside `clippy` and
/// the build, more than 3 jobs at a time on a lane (FEAT-1046's review).
#[test]
fn ci_bench_and_ci_cross_are_refused_together() {
    for cross in ["windows", "macos", "all", "windows-tests"] {
        for shards in ["", "\nci-shards: misc", "\nci-shards: none"] {
            let msg = format!("ci-bench: {BENCH_SHA}\nci-cross: {cross}{shards}");
            let e = plan(&msg, "ci/lane-s").unwrap_err();
            assert!(e.contains("ci-bench and ci-cross"), "{msg}: {e}");
        }
    }
    // Each alone still plans.
    assert!(plan(&format!("ci-bench: {BENCH_SHA}"), "ci/lane-s").is_ok());
    assert!(plan("ci-cross: all", "ci/lane-s").is_ok());
}

/// `ci-bench` is only asked for: a run without it has no `bench` output, and
/// the line `none` is no request.
#[test]
fn a_run_without_ci_bench_is_unchanged() {
    let p = plan("test commit", "ci/lane-x").unwrap();
    assert_eq!(p["bench"], "");
    assert_eq!(p["full"], "true");
    assert_eq!(matrix_names(&p["matrix"], "name").len(), 12);
    assert_eq!(plan("ci-bench: none", "ci/run").unwrap()["bench"], "");
    assert_eq!(plan("ci-bench:", "ci/run").unwrap()["bench"], "");
}

/// Alone, `ci-bench` is the lint (fmt, then clippy) and the bench job: no
/// test job, and the totals are not checked against the list of tests.
#[test]
fn ci_bench_alone_runs_the_lint_and_the_bench_job() {
    let msg = format!("ci-bench: {BENCH_SHA}");
    let p = plan(&msg, "ci/lane-x").unwrap();
    assert_eq!(p["bench"], BENCH_SHA);
    assert_eq!(p["tests"], "0", "no test job");
    assert_eq!(p["early"], "1", "fmt and clippy stay");
    assert_eq!(p["full"], "false");
    assert_eq!(p["cross"], "");
    // The line may have spaces around its value, like the others.
    let p = plan(
        &format!("subject\n\n  ci-bench:   {BENCH_SHA}  \n"),
        "ci/run",
    )
    .unwrap();
    assert_eq!(p["bench"], BENCH_SHA);
}

/// With shards the bench job takes one job of the lane: the test matrix runs
/// one job fewer (an explicit ci-parallel stays as it is). A cross build
/// beside it is refused (`ci_bench_and_ci_cross_are_refused_together`).
#[test]
fn ci_bench_with_shards_gives_up_one_test_job() {
    let msg = format!("ci-bench: {BENCH_SHA}\nci-shards: misc");
    let p = plan(&msg, "ci/lane-x").unwrap();
    assert_eq!(matrix_names(&p["matrix"], "name"), ["misc"]);
    assert_eq!(p["tests"], "1");
    assert_eq!(p["early"], "0", "no lint without the shard");
    assert_eq!(p["parallel"], "2");
    assert_eq!(plan(&msg, "ci/run").unwrap()["parallel"], "5");
    let both = format!("{msg}\nci-cross: macos");
    assert!(plan(&both, "ci/lane-x").is_err());
    assert!(plan(&both, "ci/run").is_err());
    let own = format!("{msg}\nci-parallel: 3");
    assert_eq!(plan(&own, "ci/lane-x").unwrap()["parallel"], "3");
    // The lint stays in front of the tests when it is asked for.
    let p = plan(
        &format!("ci-bench: {BENCH_SHA}\nci-shards: lint,unit"),
        "ci/lane-x",
    )
    .unwrap();
    assert_eq!((p["early"].as_str(), p["tests"].as_str()), ("1", "1"));
    assert_eq!(matrix_names(&p["matrix"], "name"), ["unit"]);
    // Every shard, with the bench job: the totals are still all of them.
    let p = plan(
        &format!("ci-bench: {BENCH_SHA}\nci-shards: all"),
        "ci/lane-x",
    )
    .unwrap();
    assert_eq!(matrix_names(&p["matrix"], "name").len(), 12);
    assert_eq!(p["parallel"], "2");
}

/// `ci-shards: none` is for a run of the bench job alone: no lint, no test
/// job; it needs a bench job or a cross build.
#[test]
fn ci_bench_with_no_shards_runs_the_job_alone() {
    let p = plan(
        &format!("ci-bench: {BENCH_SHA}\nci-shards: none"),
        "ci/lane-x",
    )
    .unwrap();
    assert_eq!((p["tests"].as_str(), p["early"].as_str()), ("0", "0"));
    assert_eq!(p["bench"], BENCH_SHA);
    let e = plan("ci-shards: none", "ci/run").unwrap_err();
    assert!(e.contains("without ci-cross or ci-bench"), "{e}");
}

/// The base is a full commit SHA: the line goes to `git fetch` and a script.
#[test]
fn ci_bench_wants_a_full_lower_case_sha() {
    let bad: Vec<String> = vec![
        "main".into(),
        "7e5b8180".into(),
        BENCH_SHA[..39].into(),
        format!("{BENCH_SHA}0"),
        BENCH_SHA.to_uppercase(),
        format!("{BENCH_SHA}; rm -rf /"),
        "--upload-pack=x".into(),
    ];
    for bad in &bad {
        let e = plan(&format!("ci-bench: {bad}"), "ci/run").unwrap_err();
        assert!(e.contains("ci-bench"), "{bad}: {e}");
    }
    let e = plan(&format!("ci-bench: {BENCH_SHA}\nci-mode: bless"), "ci/run").unwrap_err();
    assert!(e.contains("no bless mode"), "{e}");
}

/// The workflow runs the bench job from the plan's output only, after fmt,
/// in the image of the tests; the report is an artifact.
#[test]
fn the_workflow_gates_the_bench_job_on_the_plan() {
    let ci = read(".github/workflows/ci.yml");
    assert!(ci.contains("bench: ${{ steps.plan.outputs.bench }}"));
    assert!(ci.contains("needs.plan.outputs.bench != ''"));
    assert!(ci.contains("scripts/bench-compare.sh \"$BENCH_BASE\""));
    assert!(ci.contains("name: bench-compare"));
    assert!(ci.contains("git fetch --no-tags --depth=1 origin \"$BENCH_BASE\""));
    // The image is built for a run that only compares speed.
    let image = &ci[ci.find("  image:").unwrap()..];
    let image = &image[..image.find("steps:").unwrap()];
    assert!(image.contains("needs.plan.outputs.bench != ''"), "{image}");
    let bench = &ci[ci.find("\n  bench:\n").unwrap()..];
    let bench = &bench[..bench.find("steps:").unwrap()];
    assert!(bench.contains("needs: [plan, image, fmt]"), "{bench}");
    // The base commit's text goes through the environment, not into script.
    assert!(ci.contains("BENCH_BASE: ${{ needs.plan.outputs.bench }}"));
    assert!(!ci.contains("run: scripts/bench-compare.sh ${{"));
}

/// `ci-bootstrap-measure: 1` (FEAT-0318) runs the job `bench` with
/// bootstrap/measure.sh: alone (the lint and the job, no test job), or after
/// the comparison of `ci-bench` in the same job; with shards the test matrix
/// gives up one job, as for `ci-bench`. Never in bless mode or beside a
/// cross build, and only `1` or `0`.
#[test]
fn ci_bootstrap_measure_runs_the_bench_job() {
    let p = plan("ci-bootstrap-measure: 1", "ci/lane-x").unwrap();
    assert_eq!(p["bootstrap_measure"], "1");
    assert_eq!(p["bench"], "");
    assert_eq!(p["tests"], "0", "no test job");
    assert_eq!(p["early"], "1", "fmt and clippy stay");
    assert_eq!(p["full"], "false");
    let p = plan("ci-bootstrap-measure: 1\nci-shards: apps", "ci/lane-x").unwrap();
    assert_eq!(matrix_names(&p["matrix"], "name"), ["apps"]);
    assert_eq!(p["parallel"], "2");
    let msg = format!("ci-bench: {BENCH_SHA}\nci-bootstrap-measure: 1\nci-shards: all");
    let p = plan(&msg, "ci/lane-x").unwrap();
    assert_eq!(
        (p["bench"].as_str(), p["bootstrap_measure"].as_str()),
        (BENCH_SHA, "1")
    );
    assert_eq!(p["parallel"], "2", "one job for both");
    let p = plan("ci-bootstrap-measure: 1\nci-shards: none", "ci/run").unwrap();
    assert_eq!((p["tests"].as_str(), p["early"].as_str()), ("0", "0"));
    assert_eq!(
        plan("test commit", "ci/run").unwrap()["bootstrap_measure"],
        "0"
    );
    assert_eq!(
        plan("ci-bootstrap-measure: 0", "ci/run").unwrap()["bootstrap_measure"],
        "0"
    );
    for bad in [
        "ci-bootstrap-measure: yes",
        "ci-bootstrap-measure: 1\nci-mode: bless",
        "ci-bootstrap-measure: 1\nci-cross: macos",
    ] {
        let e = plan(bad, "ci/run").unwrap_err();
        assert!(e.contains("ci-bootstrap-measure"), "{bad}: {e}");
    }
    let ci = read(".github/workflows/ci.yml");
    assert!(ci.contains("bootstrap_measure: ${{ steps.plan.outputs.bootstrap_measure }}"));
    assert!(ci.contains("scripts/ci-docker.sh run bootstrap/measure.sh"));
    assert!(ci.contains("name: bootstrap-measure"));
    let image = &ci[ci.find("  image:").unwrap()..];
    let image = &image[..image.find("steps:").unwrap()];
    assert!(
        image.contains("needs.plan.outputs.bootstrap_measure == '1'"),
        "{image}"
    );
    let bench = &ci[ci.find("\n  bench:\n").unwrap()..];
    let bench = &bench[..bench.find("steps:").unwrap()];
    assert!(
        bench.contains("needs.plan.outputs.bootstrap_measure == '1'"),
        "{bench}"
    );
}

/// `ci-dense-bench: 1` (FEAT-0330) runs the job `bench` with
/// bench/dense/run.sh, with the rules of `ci-bootstrap-measure`: alone (the
/// lint and the job, no test job), with shards (the test matrix gives up one
/// job), and with `ci-bench` and `ci-bootstrap-measure` in the same job (one
/// job for all three). Never in bless mode or beside a cross build, only `1`
/// or `0`, and never without the line.
#[test]
fn ci_dense_bench_runs_the_bench_job() {
    let p = plan("ci-dense-bench: 1", "ci/lane-x").unwrap();
    assert_eq!(p["dense_bench"], "1");
    assert_eq!(
        (p["bench"].as_str(), p["bootstrap_measure"].as_str()),
        ("", "0")
    );
    assert_eq!(p["tests"], "0", "no test job");
    assert_eq!(p["early"], "1", "fmt and clippy stay");
    assert_eq!(p["full"], "false");
    let p = plan("ci-dense-bench: 1\nci-shards: misc", "ci/lane-x").unwrap();
    assert_eq!(matrix_names(&p["matrix"], "name"), ["misc"]);
    assert_eq!(p["tests"], "1");
    assert_eq!(p["parallel"], "2", "one job fewer on a lane");
    assert_eq!(
        plan("ci-dense-bench: 1\nci-shards: misc", "ci/run").unwrap()["parallel"],
        "5"
    );
    let own = plan(
        "ci-dense-bench: 1\nci-shards: misc\nci-parallel: 3",
        "ci/lane-x",
    );
    assert_eq!(own.unwrap()["parallel"], "3");
    // After the comparison, and with the bootstrap measurement: one job.
    let msg = format!("ci-bench: {BENCH_SHA}\nci-dense-bench: 1\nci-shards: all");
    let p = plan(&msg, "ci/lane-x").unwrap();
    assert_eq!(
        (p["bench"].as_str(), p["dense_bench"].as_str()),
        (BENCH_SHA, "1")
    );
    assert_eq!(p["parallel"], "2", "one job for both");
    assert_eq!(p["full"], "false");
    let msg = format!(
        "ci-bench: {BENCH_SHA}\nci-bootstrap-measure: 1\nci-dense-bench: 1\nci-shards: all"
    );
    let p = plan(&msg, "ci/lane-x").unwrap();
    assert_eq!(
        (p["bootstrap_measure"].as_str(), p["dense_bench"].as_str()),
        ("1", "1")
    );
    assert_eq!(p["parallel"], "2", "one job for all three");
    let p = plan("ci-dense-bench: 1\nci-shards: none", "ci/run").unwrap();
    assert_eq!((p["tests"].as_str(), p["early"].as_str()), ("0", "0"));
    // Only a commit with the line runs it.
    for msg in ["test commit", "ci-dense-bench: 0", "ci-dense-bench:"] {
        assert_eq!(plan(msg, "ci/run").unwrap()["dense_bench"], "0", "{msg}");
    }
    let p = plan("ci-bootstrap-measure: 1", "ci/run").unwrap();
    assert_eq!(p["dense_bench"], "0");
    let p = plan(&format!("ci-bench: {BENCH_SHA}"), "ci/run").unwrap();
    assert_eq!(p["dense_bench"], "0");
    for bad in [
        "ci-dense-bench: yes",
        "ci-dense-bench: 1\nci-mode: bless",
        "ci-dense-bench: 1\nci-cross: macos",
        "ci-dense-bench: 1\nci-cross: all\nci-shards: none",
    ] {
        let e = plan(bad, "ci/run").unwrap_err();
        assert!(e.contains("ci-dense-bench"), "{bad}: {e}");
    }
    let e = plan("ci-shards: none", "ci/run").unwrap_err();
    assert!(e.contains("ci-dense-bench"), "{e}");
    let ci = read(".github/workflows/ci.yml");
    assert!(ci.contains("dense_bench: ${{ steps.plan.outputs.dense_bench }}"));
    assert!(ci.contains("scripts/ci-docker.sh run bench/dense/run.sh"));
    assert!(ci.contains("name: dense-bench"));
    assert!(ci.contains("path: docs/artifacts/bench/dense"));
    let image = &ci[ci.find("  image:").unwrap()..];
    let image = &image[..image.find("steps:").unwrap()];
    assert!(
        image.contains("needs.plan.outputs.dense_bench == '1'"),
        "{image}"
    );
    let bench = &ci[ci.find("\n  bench:\n").unwrap()..];
    let (head, steps) = bench.split_at(bench.find("steps:").unwrap());
    assert!(
        head.contains("needs.plan.outputs.dense_bench == '1'"),
        "{head}"
    );
    // After the comparison, before the bootstrap measurement.
    let at = |s: &str| steps.find(s).unwrap_or_else(|| panic!("{s}"));
    assert!(at("scripts/bench-compare.sh") < at("bench/dense/run.sh"));
    assert!(at("bench/dense/run.sh") < at("bootstrap/measure.sh"));
}

// ---- scripts/bench-compare.sh and its report (FEAT-1046) ----

/// Runs `scripts/bench-compare.sh` with `args`; the environment variable
/// CIRKA_ROOT keeps it from reading the .env file.
fn bench_compare(args: &[&str]) -> std::process::Output {
    Command::new("bash")
        .arg(root().join("scripts/bench-compare.sh"))
        .args(args)
        .env("CIRKA_ROOT", root())
        .output()
        .unwrap()
}

#[test]
fn bench_compare_refuses_a_missing_or_unknown_base_before_doing_anything() {
    let sh = root().join("scripts/bench-compare.sh");
    let ok = Command::new("bash").arg("-n").arg(&sh).status().unwrap();
    assert!(ok.success(), "bash -n scripts/bench-compare.sh");
    let r = bench_compare(&[]);
    assert_eq!(r.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&r.stderr).contains("usage"));
    let bad = [
        "main".to_string(),
        "7e5b8180".into(),
        "A".repeat(40),
        format!("{BENCH_SHA}0"),
    ];
    for bad in &bad {
        let r = bench_compare(&[bad.as_str()]);
        assert_eq!(r.status.code(), Some(2), "{bad}");
        let e = String::from_utf8_lossy(&r.stderr);
        assert!(e.contains("not a full 40-hex commit SHA"), "{bad}: {e}");
    }
    // A well-formed SHA that no object has: the script says how to fetch it.
    let r = bench_compare(&["0000000000000000000000000000000000000000"]);
    assert_eq!(r.status.code(), Some(2));
    let e = String::from_utf8_lossy(&r.stderr);
    assert!(e.contains("is not in this repository"), "{e}");
    assert!(e.contains("git fetch --depth=1 origin"), "{e}");
}

/// The two trees never share a target directory, the runtime is built with
/// the flags of the tree's own scripts/build-runtime.sh, and the programs are
/// built with `-O2` by the tree's own compiler.
#[test]
fn bench_compare_keeps_the_two_trees_apart() {
    let sh = read("scripts/bench-compare.sh");
    // No shared target directory: the variable is only ever unset.
    assert!(sh.contains("unset CIRKA_RUNTIME_DIR CARGO_TARGET_DIR"));
    assert!(!sh.contains("export CARGO_TARGET_DIR"));
    assert!(!sh.contains("CARGO_TARGET_DIR="));
    assert!(sh.contains("--target-dir target/rt"));
    assert!(sh.contains("cargo build -q --release -p achc -p cirka"));
    assert!(sh.contains("git archive --format=tar \"$base\""));
    // The flags come from the tree's script, which has the `pie=` line.
    assert!(sh.contains("\"$d/scripts/build-runtime.sh\""));
    let rt = read("scripts/build-runtime.sh");
    assert!(
        rt.lines()
            .any(|l| l.starts_with("pie=\"") && l.ends_with('"')),
        "scripts/build-runtime.sh has no pie=\"...\" line"
    );
    // The programs: each tree's own compiler and runtime, at -O2.
    assert!(sh.contains("\"$d/target/release/$compiler\" build -O2 -o \"$exe\" \"$src\""));
    assert!(sh.contains("CIRKA_RUNTIME_DIR=\"$d/target/rt/release\""));
    // The measurements.
    assert!(sh.contains("--warmup 2"));
    assert!(sh.contains("hf \"$res/pass1.json\" base head"));
    assert!(sh.contains("hf \"$res/pass2.json\" head base"));
    assert!(sh.contains("valgrind --tool=callgrind"));
    // Trees named alike in length: the paths are in the instruction counts.
    assert!(sh.contains("declare -A tree_dir=([base]=\"$base_dir\" [head]=\"$root\")"));
}

/// `bench/<name>/llvm.keep` (bench/sprites): the IR after LLVM's
/// optimization is made with the driver's own flags at `-O2`, so that it is
/// the code that the timed executable runs.
#[test]
fn bench_compare_keeps_the_llvm_ir_with_the_drivers_flags() {
    let sh = read("scripts/bench-compare.sh");
    let flags = cirka_driver::native::llvm_opt_args(2).join(" ");
    assert_eq!(flags, "-O3 -mllvm -force-ordered-reductions");
    assert!(sh.contains(&format!(
        "\"${{CIRKA_CLANG:-clang-23}}\" {flags} -Wno-override-module"
    )));
    assert!(sh.contains("build -O2 --emit=llvm -o \"$dir/$label.ll\" \"$src\""));
    assert!(sh.contains("[ -f \"$root/bench/$name/llvm.keep\" ]"));
    assert!(root().join("bench/sprites/llvm.keep").is_file());
}

/// A directory with a `cirka.toml` (bench/chess-step, 22-games-2d.md
/// §12.1.2) is one program, built as a whole from the directory; the other
/// programs are listed, and so built and reported, from their files as
/// before (`main.cirka`, `direct.cirka`, `own.chs`, and `plain.hs` unless it
/// says `-- achc: skip` in its first 5 lines).
#[test]
fn bench_compare_builds_a_project_directory_and_the_files_as_before() {
    let out = Command::new("bash")
        .arg(root().join("scripts/bench-compare.sh"))
        .arg("--list")
        .env("CIRKA_ROOT", root())
        .env_remove("CIRKA_BENCH_NAMES")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut listed: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_string)
        .collect();
    listed.sort();
    // The same list, worked out here from the files.
    let files = [
        ("main.cirka", "cirka", "cirka"),
        ("direct.cirka", "cirka-direct", "cirka"),
        ("own.chs", "achc-own", "achc"),
        ("plain.hs", "achc-plain", "achc"),
    ];
    let mut want = Vec::new();
    for d in std::fs::read_dir(root().join("bench")).unwrap() {
        let d = d.unwrap().path();
        if !d.is_dir() {
            continue;
        }
        let name = d.file_name().unwrap().to_string_lossy().into_owned();
        if d.join("cirka.toml").is_file() {
            want.push(format!("{name} cirka cirka bench/{name}"));
            continue;
        }
        for (file, imp, compiler) in files {
            let p = d.join(file);
            if !p.is_file() {
                continue;
            }
            let text = std::fs::read_to_string(&p).unwrap();
            if file == "plain.hs" && text.lines().take(5).any(|l| l.starts_with("-- achc: skip")) {
                continue;
            }
            want.push(format!("{name} {imp} {compiler} bench/{name}/{file}"));
        }
    }
    want.sort();
    assert_eq!(listed, want);
    for line in [
        "chess-step cirka cirka bench/chess-step",
        "sprites cirka cirka bench/sprites/main.cirka",
        "n-body cirka cirka bench/n-body/main.cirka",
        "n-body achc-own achc bench/n-body/own.chs",
        "effects cirka-direct cirka bench/effects/direct.cirka",
    ] {
        assert!(listed.iter().any(|l| l == line), "{line} in {listed:?}");
    }
    let projects = listed.iter().filter(|l| l.starts_with("chess-step "));
    assert_eq!(projects.count(), 1, "the project is one program");
    let dir = root().join("bench/chess-step");
    for f in [
        "cirka.toml",
        "src/Main.cirka",
        "expect",
        "args",
        "args.small",
    ] {
        assert!(dir.join(f).is_file(), "bench/chess-step/{f}");
    }
    // The builds take the project directory as the file before.
    let sh = read("scripts/bench-compare.sh");
    assert!(sh.contains("[ -f \"$d/$src\" ] || [ -f \"$d/$src/cirka.toml\" ] || return 3"));
    assert!(sh.contains("done 3< <(bench_programs)"));
    assert!(sh.contains("\"$d/target/release/$compiler\" build -O2 -o \"$exe\" \"$src\""));
}

/// The result of step 4 of `scripts/bench-compare.sh` alone
/// (`--check-outputs`) for one program: its state, its detail and the log.
struct Outputs {
    state: String,
    detail: String,
    log: String,
    dir: Tmp,
}

/// Step 4 for a fake program `prog` whose bench files are `files`
/// (`args` 5, `args.small` 1 and these), the base and the head executables
/// being shell scripts with these bodies (`$1` is the argument). A run of
/// more than `wall_max` seconds takes the shorter arguments.
fn check_outputs(
    tag: &str,
    files: &[(&str, &str)],
    base: &str,
    head: &str,
    wall_max: &str,
) -> Outputs {
    let t = fresh(tag);
    let bench = t.join("bench/prog");
    let mut all = vec![
        ("args", "5\n".to_string()),
        ("args.small", "1\n".to_string()),
    ];
    all.extend(files.iter().map(|(f, x)| (*f, x.to_string())));
    write_texts(&bench, &all);
    for (name, body) in [("base", base), ("head", head)] {
        let exe = t.join(name);
        cirka_integration::write_executable(&exe, format!("#!/bin/sh\n{body}\n"), 0o755);
    }
    let res = t.join("res/prog.cirka");
    let out = Command::new("bash")
        .arg(root().join("scripts/bench-compare.sh"))
        .arg("--check-outputs")
        .arg(&bench)
        .arg(&res)
        .arg(t.join("base"))
        .arg(t.join("head"))
        .env("CIRKA_ROOT", root())
        .env("CIRKA_BENCH_WALL_MAX", wall_max)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let get = |f: &str| {
        std::fs::read_to_string(res.join(f))
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    Outputs {
        state: get("state"),
        detail: get("detail"),
        log: String::from_utf8_lossy(&out.stdout).into_owned(),
        dir: t,
    }
}

/// A fake bench program of `tree`: with the full argument 5 it takes 50 ms
/// and prints `bench: runs 5 <tree>`, with 1 `bench: runs 1 <tree>`; its
/// output is `roots 3` either way.
fn fake_bench(tree: &str) -> String {
    format!(
        "if [ \"$1\" = 5 ]; then sleep 0.05; fi\necho \"bench: runs $1 {tree}\" >&2\necho 'roots 3'"
    )
}

/// The `bench:` lines come from the full arguments even when the
/// wall-clock takes the shorter ones (bench/chess-step's 5 runs), each tree
/// once, with its arguments named; with time to spare, from the one run.
#[test]
fn bench_compare_logs_the_bench_lines_of_the_full_arguments() {
    let expect = [("expect", "roots 3\n")];
    let o = check_outputs(
        "full",
        &expect,
        &fake_bench("base"),
        &fake_bench("head"),
        "0",
    );
    assert_eq!(o.state, "ok", "{}\n{}", o.detail, o.log);
    assert!(
        o.log
            .contains("prog.cirka (base, arguments 5): bench: runs 5 base"),
        "{}",
        o.log
    );
    assert!(
        o.log
            .contains("prog.cirka (head, arguments 5): bench: runs 5 head"),
        "{}",
        o.log
    );
    assert!(!o.log.contains("bench: runs 1"), "{}", o.log);
    // The wall-clock and callgrind take the shorter arguments.
    let wall = std::fs::read_to_string(o.dir.join("res/prog.cirka/args_wall")).unwrap();
    assert_eq!(wall.trim(), "1");
    // A program that is not too long: its lines from its one run.
    let o = check_outputs(
        "full-fast",
        &expect,
        &fake_bench("base"),
        &fake_bench("head"),
        "60",
    );
    assert_eq!(o.state, "ok", "{}\n{}", o.detail, o.log);
    assert!(
        o.log
            .contains("prog.cirka (base, arguments 5): bench: runs 5 base"),
        "{}",
        o.log
    );
    assert!(
        o.log
            .contains("prog.cirka (head, arguments 5): bench: runs 5 head"),
        "{}",
        o.log
    );
    assert!(!o.dir.join("res/prog.cirka/full.head").exists());
    // The head run time of the summary line is that of the wall-clock's
    // arguments, not of the later run with the full arguments (1 s here).
    let slow_head =
        "if [ \"$1\" = 5 ]; then sleep 1; fi\necho \"bench: runs $1 head\" >&2\necho 'roots 3'";
    let o = check_outputs("full-time", &expect, &fake_bench("base"), slow_head, "0");
    assert_eq!(o.state, "ok", "{}\n{}", o.detail, o.log);
    let line = o
        .log
        .lines()
        .find(|l| l.contains("same output"))
        .unwrap_or_else(|| panic!("{}", o.log));
    let ms: u64 = line
        .split("head run ")
        .nth(1)
        .and_then(|r| r.split(" ms").next())
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("{line}"));
    assert!(ms < 900, "{line}");
}

/// A full run that times out (exit 124) or fails gives no `bench:` lines,
/// and the log says why; when base's fails, head's full run is not made.
/// When base's succeeded, head's full run that fails (not 124) is
/// run-failed.
#[test]
fn bench_compare_takes_no_lines_from_a_full_run_that_fails() {
    for (rc, tag) in [(124, "full-timeout"), (3, "full-fails")] {
        let base = format!(
            "if [ \"$1\" = 5 ]; then sleep 0.05; echo 'bench: runs 5 base' >&2; exit {rc}; fi\n{}",
            fake_bench("base")
        );
        let o = check_outputs(tag, &[], &base, &fake_bench("head"), "0");
        assert_eq!(o.state, "ok", "{}\n{}", o.detail, o.log);
        assert!(!o.log.contains("bench: runs"), "{}", o.log);
        let why = format!("no bench: lines from arguments 5 (the base run exits with {rc}");
        assert!(o.log.contains(&why), "{}", o.log);
        assert!(!o.dir.join("res/prog.cirka/full.head").exists());
    }
    // Head's full run times out (124): base's lines are kept, head's are
    // not, and the program is still timed.
    let head = format!(
        "if [ \"$1\" = 5 ]; then echo 'bench: runs 5 head' >&2; exit 124; fi\n{}",
        fake_bench("head")
    );
    let o = check_outputs("full-head-times-out", &[], &fake_bench("base"), &head, "0");
    assert_eq!(o.state, "ok", "{}\n{}", o.detail, o.log);
    assert!(
        o.log.contains("(base, arguments 5): bench: runs 5 base"),
        "{}",
        o.log
    );
    assert!(!o.log.contains("bench: runs 5 head"), "{}", o.log);
    assert!(o.log.contains("the head run exits with 124"), "{}", o.log);
    // Head's full run fails with another code while base's succeeded: a
    // broken head, run-failed, not timed.
    let head = format!(
        "if [ \"$1\" = 5 ]; then echo 'bench: runs 5 head' >&2; exit 7; fi\n{}",
        fake_bench("head")
    );
    let o = check_outputs("full-head-fails", &[], &fake_bench("base"), &head, "0");
    assert_eq!(o.state, "run-failed", "{}\n{}", o.detail, o.log);
    assert!(
        o.detail
            .contains("the head executable exits with 7 (arguments: 5)"),
        "{}",
        o.detail
    );
    assert!(!o.log.contains("bench: runs 5 head"), "{}", o.log);
    assert!(!o.log.contains("same output"), "{}", o.log);
    assert!(!o.dir.join("res/prog.cirka/args_wall").exists());
}

/// With `expect`, head's output with the full arguments must be it too: a
/// program whose 5 runs print other than its 1 run fails.
#[test]
fn bench_compare_checks_the_full_output_against_expect() {
    let head = format!(
        "if [ \"$1\" = 5 ]; then echo 'roots 4'; echo 'bench: runs 5 head' >&2; exit 0; fi\n{}",
        fake_bench("head")
    );
    let o = check_outputs(
        "full-expect",
        &[("expect", "roots 3\n")],
        &fake_bench("base"),
        &head,
        "0",
    );
    assert_eq!(o.state, "mismatch", "{}", o.log);
    assert!(o.detail.contains("expect (arguments: 5)"), "{}", o.detail);
}

/// The sizes of the smaller runs: numbers, shrinking from `args`.
#[test]
fn bench_args_small_and_wall_are_smaller_runs_of_args() {
    let num = |p: &Path| -> Option<u64> {
        let t = std::fs::read_to_string(p).ok()?;
        assert_eq!(t.lines().count(), 1, "{}", p.display());
        Some(
            t.trim()
                .parse()
                .unwrap_or_else(|_| panic!("{}", p.display())),
        )
    };
    let mut seen = 0;
    for d in std::fs::read_dir(root().join("bench")).unwrap() {
        let d = d.unwrap().path();
        let (small, wall) = (num(&d.join("args.small")), num(&d.join("args.wall")));
        if small.is_none() && wall.is_none() {
            continue;
        }
        seen += 1;
        let full = num(&d.join("args")).unwrap_or_else(|| panic!("{} has no args", d.display()));
        // args.wall asks for a short run for the wall-clock only where the
        // callgrind run is shorter still.
        let small =
            small.unwrap_or_else(|| panic!("{}: args.wall without args.small", d.display()));
        assert!(
            small > 0 && small < full,
            "{}: {small} < {full}",
            d.display()
        );
        if let Some(w) = wall {
            assert!(
                small < w && w < full,
                "{}: {small} < {w} < {full}",
                d.display()
            );
        }
    }
    assert!(seen >= 10, "{seen} programs have args.small");
}

fn write_texts(dir: &Path, files: &[(&str, String)]) {
    std::fs::create_dir_all(dir).unwrap();
    for (name, text) in files {
        std::fs::write(dir.join(name), text).unwrap();
    }
}

/// A hyperfine export of two commands with these times (seconds).
fn hyperfine_json(first: (&str, f64), second: (&str, f64)) -> String {
    let one =
        |(n, t): (&str, f64)| format!("{{\"command\":\"{n}\",\"times\":[{t},{t},{t},{t},{t}]}}");
    format!("{{\"results\":[{},{}]}}", one(first), one(second))
}

/// A directory of results of the script's layout, for the report.
fn bench_results(res: &Path) {
    let timed =
        |name: &str, impl_: &str, base: f64, head1: f64, head2: f64, ir: Option<(u64, u64)>| {
            let mut files = vec![
                ("state", "ok".to_string()),
                ("name", name.to_string()),
                ("impl", impl_.to_string()),
                ("args_wall", "100".to_string()),
                ("args_cg", "10".to_string()),
                ("wall", "ok".to_string()),
                (
                    "pass1.json",
                    hyperfine_json(("base", base), ("head", head1)),
                ),
                (
                    "pass2.json",
                    hyperfine_json(("head", head2), ("base", base)),
                ),
            ];
            if let Some((b, h)) = ir {
                files.push(("cg", "ok".to_string()));
                files.push(("ir_base", b.to_string()));
                files.push(("ir_head", h.to_string()));
            } else {
                files.push(("cg", "timeout".to_string()));
            }
            write_texts(&res.join(format!("{name}.{impl_}")), &files);
        };
    // Slower in both passes, and more instructions.
    timed(
        "slow",
        "cirka",
        0.100,
        0.110,
        0.112,
        Some((1_000_000, 1_020_000)),
    );
    // Slower in one pass only: noisy, not slow. Same instructions.
    timed(
        "noisy",
        "cirka",
        0.100,
        0.130,
        0.104,
        Some((1_000_000, 1_000_000)),
    );
    // Faster; the callgrind run timed out.
    timed("fast", "achc-own", 0.100, 0.090, 0.091, None);
    write_texts(
        &res.join("no-base.cirka"),
        &[
            ("state", "no-base".into()),
            (
                "detail",
                "the base commit has no bench/no-base/main.cirka".into(),
            ),
        ],
    );
}

#[test]
fn the_bench_report_flags_slowdowns_and_never_fails_on_them() {
    let dir = fresh("bench-report");
    let (res, out) = (dir.join("res"), dir.join("out"));
    bench_results(&res);
    let run = || {
        Command::new("python3")
            .arg("-I")
            .arg(root().join("scripts/bench-compare-report.py"))
            .arg(&res)
            .arg(&out)
            .args(["--base", BENCH_SHA, "--head", "1234"])
            .output()
            .unwrap()
    };
    let r = run();
    let log = String::from_utf8_lossy(&r.stdout).into_owned();
    assert_eq!(
        r.status.code(),
        Some(0),
        "{log}{}",
        String::from_utf8_lossy(&r.stderr)
    );
    let line = |label: &str| {
        log.lines()
            .find(|l| l.contains(label))
            .unwrap_or_else(|| panic!("{label}: {log}"))
            .to_string()
    };
    let (slow, noisy, fast) = (
        line("slow.cirka"),
        line("noisy.cirka"),
        line("fast.achc-own"),
    );
    assert!(slow.contains("wall 1.110 [1.100-1.120] SLOW"), "{slow}");
    assert!(slow.contains("Ir 1.020 SLOW"), "{slow}");
    assert!(noisy.contains("NOISY"), "{noisy}");
    assert!(!noisy.contains("SLOW"), "{noisy}");
    assert!(!fast.contains("SLOW") && !fast.contains("NOISY"), "{fast}");
    assert!(fast.contains("Ir timeout"), "{fast}");
    assert!(line("no-base.cirka").contains("NO-BASE"), "{log}");
    assert!(log.contains("4 programs, 1 flagged, 0 failed"), "{log}");
    let md = std::fs::read_to_string(out.join("report.md")).unwrap();
    assert!(
        md.contains(BENCH_SHA) && md.contains("- flagged: `slow.cirka`"),
        "{md}"
    );
    let json = std::fs::read_to_string(out.join("report.json")).unwrap();
    assert!(
        json.contains("\"ratio\": 1.1") && json.contains("\"programs\""),
        "{json}"
    );

    // A program whose output differs, or that did not build, fails the run;
    // so does a callgrind error.
    for (state, files) in [
        ("mismatch", vec![("state", "mismatch".to_string())]),
        ("build-failed", vec![("state", "build-failed".to_string())]),
        (
            "callgrind",
            vec![
                ("state", "ok".to_string()),
                ("cg", "error".to_string()),
                ("wall", "skipped: budget".to_string()),
            ],
        ),
    ] {
        write_texts(&res.join("bad.cirka"), &files);
        let r = run();
        assert_eq!(r.status.code(), Some(1), "{state}");
        std::fs::remove_dir_all(res.join("bad.cirka")).unwrap();
    }
}

/// The flag rule of the instruction counts of a noisy program (BUG-0205):
/// the report script's own self-test, and the programs that are marked.
#[test]
fn the_bench_report_ir_flag_rule_self_test() {
    let r = Command::new("python3")
        .arg("-I")
        .arg(root().join("scripts/bench-compare-report.py"))
        .arg("--self-test")
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "{}{}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
    // The session benchmark has threads that hand work over; it is marked.
    assert!(root().join("bench/session/ir.noisy").is_file());
    let sh = read("scripts/bench-compare.sh");
    assert!(sh.contains("bench/$name/ir.noisy"));
}

// ---- scripts/check-cross-artifacts.py ----

fn put16(v: &mut [u8], off: usize, x: u16) {
    v[off..off + 2].copy_from_slice(&x.to_le_bytes());
}

fn put32(v: &mut [u8], off: usize, x: u32) {
    v[off..off + 4].copy_from_slice(&x.to_le_bytes());
}

fn put32_be(v: &mut [u8], off: usize, x: u32) {
    v[off..off + 4].copy_from_slice(&x.to_be_bytes());
}

/// SHA-256 of `data` (FIPS 180-4): the hash of the pages of the Mach-O
/// fixtures' code signatures ([`sign_slice`]).
fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    // The message, a 1 bit, zeros up to 56 bytes past a multiple of 64, and
    // its length in bits (big-endian).
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    // The padding makes the length a multiple of 64: no remainder.
    for block in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, word) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for (k, wi) in K.iter().zip(w.iter()) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(*k)
                .wrapping_add(*wi);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 32];
    for (i, x) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}

/// Where a Mach-O fixture's slice of 0x1000 bytes keeps its code signature
/// ([`sign_slice`]): after the string table (which ends before it), so the
/// signed range is one partial page.
const SIG_AT: usize = 0xF00;

/// The offset, from the slice's start, of the LC_CODE_SIGNATURE command of
/// the 64-bit Mach-O slice `v[at..at + len]`; None when it has none, or when
/// its header or load commands do not hold together (the fixtures of broken
/// files).
fn signature_command(v: &[u8], at: usize, len: usize) -> Option<usize> {
    let word = |off: usize| {
        v.get(at + off..at + off + 4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize)
    };
    if len < 32 || word(0)? != 0xFEED_FACF {
        return None;
    }
    let end = 32 + word(20)?;
    if end > len {
        return None;
    }
    let mut pos = 32;
    for _ in 0..word(16)?.min(4096) {
        let (cmd, size) = (word(pos)?, word(pos + 4)?);
        if pos + 8 > end || size < 8 || pos + size > end {
            return None;
        }
        if cmd == 0x1D {
            return (size >= 16).then_some(pos);
        }
        pos += size;
    }
    None
}

/// Signs the 64-bit Mach-O slice `v[at..at + len]` ad hoc, as ld64 does
/// (FEAT-0347, R5b2; the checker compares every page of a signed slice with
/// its hash): its LC_CODE_SIGNATURE gets the signature's place `sig_at` (from
/// the slice's start) and size, and at `sig_at` goes a SuperBlob with one
/// CodeDirectory (version 0x20400, ad hoc and linker-signed, SHA-256, 4096-byte
/// pages) whose slots hash the pages before `sig_at`, the last one partial.
/// Returns the signature's size; 0, and the slice is left as it is, when it
/// has no such command ([`signature_command`]) or no room for it.
fn sign_slice(v: &mut [u8], at: usize, len: usize, sig_at: usize) -> usize {
    const PAGE: usize = 4096;
    const IDENT: &[u8] = b"cirka\0\0\0";
    let Some(cmd) = signature_command(v, at, len) else {
        return 0;
    };
    let pages = sig_at.div_ceil(PAGE);
    let hash_off = 88 + IDENT.len();
    let cd_len = hash_off + 32 * pages;
    let total = 12 + 8 + cd_len;
    if cmd + 16 > sig_at || sig_at + total > len {
        return 0;
    }
    put32(v, at + cmd + 8, sig_at as u32);
    put32(v, at + cmd + 12, total as u32);
    let mut sig: Vec<u8> = Vec::with_capacity(total);
    // The SuperBlob: magic, length, one blob, the CodeDirectory (type 0) at 20.
    for word in [0xFADE_0CC0u32, total as u32, 1, 0, 20] {
        sig.extend(word.to_be_bytes());
    }
    // magic, length, version, flags, hashOffset, identOffset, nSpecialSlots,
    // nCodeSlots, codeLimit; hashSize, hashType, platform, log2 of the page
    // size; zeros up to execSegFlags (1: the main binary), the identifier.
    let words = [
        0xFADE_0C02u32,
        cd_len as u32,
        0x20400,
        0x20002,
        hash_off as u32,
        88,
        0,
        pages as u32,
        sig_at as u32,
    ];
    for word in words {
        sig.extend(word.to_be_bytes());
    }
    sig.extend([32u8, 2, 0, 12]);
    sig.extend([0u8; 40]);
    sig.extend(1u64.to_be_bytes());
    sig.extend(IDENT);
    for i in 0..pages {
        sig.extend(sha256(&v[at + i * PAGE..at + ((i + 1) * PAGE).min(sig_at)]));
    }
    assert_eq!(sig.len(), total, "the signature's layout");
    v[at + sig_at..at + sig_at + total].copy_from_slice(&sig);
    total
}

/// `data` with each slice of its fat or thin 64-bit Mach-O file that has an
/// LC_CODE_SIGNATURE signed at [`SIG_AT`] ([`sign_slice`]): the fixtures are
/// linked files, which ld64 signs last. Other files, and slices that do not
/// hold together, are left as they are.
fn signed(data: &[u8]) -> Vec<u8> {
    let be32 = |off: usize| {
        data.get(off..off + 4)
            .map(|b| u32::from_be_bytes(b.try_into().unwrap()) as usize)
    };
    let be64 = |off: usize| {
        data.get(off..off + 8)
            .map(|b| u64::from_be_bytes(b.try_into().unwrap()) as usize)
    };
    let mut slices = Vec::new();
    let magic = be32(0);
    if magic == Some(0xCAFE_BABE) || magic == Some(0xCAFE_BABF) {
        let wide = magic == Some(0xCAFE_BABF);
        let size = if wide { 32 } else { 20 };
        for i in 0..be32(4).unwrap_or(0).min(32) {
            let e = 8 + size * i;
            let entry = if wide {
                be64(e + 8).zip(be64(e + 16))
            } else {
                be32(e + 8).zip(be32(e + 12))
            };
            if let Some((off, len)) = entry
                && off.checked_add(len).is_some_and(|end| end <= data.len())
            {
                slices.push((off, len));
            }
        }
    } else {
        slices.push((0, data.len()));
    }
    let mut v = data.to_vec();
    for (at, len) in slices {
        sign_slice(&mut v, at, len, SIG_AT);
    }
    v
}

/// A PE32+ file with only the headers and an import table that names
/// `dlls`.
fn pe(machine: u16, subsystem: u16, dlls: &[&str]) -> Vec<u8> {
    let pe_off = 0x40;
    let optsize = 112 + 16 * 8;
    let mut h = vec![0u8; 0x200];
    h[0..2].copy_from_slice(b"MZ");
    put32(&mut h, 0x3C, pe_off as u32);
    h[pe_off..pe_off + 4].copy_from_slice(b"PE\0\0");
    put16(&mut h, pe_off + 4, machine);
    put16(&mut h, pe_off + 6, 1);
    put16(&mut h, pe_off + 20, optsize as u16);
    let opt = pe_off + 24;
    put16(&mut h, opt, 0x20B);
    put16(&mut h, opt + 68, subsystem);
    let dirs = opt + 112;
    // One section holds the import table at RVA 0x1000, file offset 0x200.
    let mut idata = vec![0u8; 0x400];
    let mut pos = 20 * (dlls.len() + 1);
    for (i, d) in dlls.iter().enumerate() {
        put32(&mut idata, 20 * i + 12, 0x1000 + pos as u32);
        idata[pos..pos + d.len()].copy_from_slice(d.as_bytes());
        pos += d.len() + 1;
    }
    put32(&mut h, dirs + 8, 0x1000);
    put32(&mut h, dirs + 12, (20 * (dlls.len() + 1)) as u32);
    let sec = opt + optsize;
    h[sec..sec + 8].copy_from_slice(b".idata\0\0");
    put32(&mut h, sec + 8, 0x400);
    put32(&mut h, sec + 12, 0x1000);
    put32(&mut h, sec + 16, 0x400);
    put32(&mut h, sec + 20, 0x200);
    h.extend(idata);
    h
}

const CPU_X86_64: u32 = 0x0100_0007;
const CPU_ARM64: u32 = 0x0100_000C;

/// How a Mach-O file or object declares the minimum macOS it runs on
/// (BUG-0349): `minos` of `LC_BUILD_VERSION` (0x32, 24 bytes), `version` of
/// `LC_VERSION_MIN_MACOSX` (0x24, 16 bytes), or nothing. The numbers are
/// the packed `xxxx.yy.zz`.
#[derive(Clone, Copy)]
enum MinOs {
    Build(u32),
    VersionMin(u32),
    Missing,
}

/// 11.0.0 and 13.0.0 packed as Mach-O does (major << 16).
const OS_11: u32 = 11 << 16;
const OS_13: u32 = 13 << 16;
/// 12.0.0 (MoltenVK 1.4.2's minimum) and 10.13.0 (the x86_64 slice of SDL3).
const OS_12: u32 = 12 << 16;
const OS_10_13: u32 = (10 << 16) | (13 << 8);

impl MinOs {
    /// The load command (empty for `Missing`).
    fn command(self) -> Vec<u8> {
        let words: Vec<u32> = match self {
            MinOs::Build(v) => vec![0x32, 24, 1, v, (26 << 16) | (4 << 8), 0],
            MinOs::VersionMin(v) => vec![0x24, 16, v, (26 << 16) | (4 << 8)],
            MinOs::Missing => vec![],
        };
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }
}

/// Writes `min` as the first load command of the 64-bit Mach-O header at
/// `at` (which must have room: 24 bytes after the 32-byte header, and no
/// other command yet), counting it in the header.
fn put_min_os(v: &mut [u8], at: usize, min: MinOs) {
    let cmd = min.command();
    if cmd.is_empty() {
        return;
    }
    v[at + 32..at + 32 + cmd.len()].copy_from_slice(&cmd);
    put32(v, at + 16, 1);
    put32(v, at + 20, cmd.len() as u32);
}

/// What the slices of a Mach-O fixture import (BUG-0349): the dylibs they
/// load (`LC_LOAD_DYLIB`, in order), and the undefined external symbols of
/// their symbol table (`LC_SYMTAB` with `LC_DYSYMTAB`), or neither table.
#[derive(Clone)]
struct Imports {
    dylibs: Vec<String>,
    symbols: Vec<String>,
    tables: bool,
}

/// libSystem, the only dylib that `cirka` and `achc` may load.
const LIBSYSTEM: &str = "/usr/lib/libSystem.B.dylib";

/// Names that are on `tests/macos/compiler-libsystem-symbols.txt`.
const LISTED_IMPORTS: [&str; 3] = ["_malloc", "_free", "_write"];

impl Imports {
    /// libSystem and the three [`LISTED_IMPORTS`].
    fn listed() -> Imports {
        Imports::of(&LISTED_IMPORTS)
    }

    /// libSystem and the undefined symbols `symbols`.
    fn of(symbols: &[&str]) -> Imports {
        Imports {
            dylibs: vec![LIBSYSTEM.to_string()],
            symbols: symbols.iter().map(|s| s.to_string()).collect(),
            tables: true,
        }
    }

    /// The listed imports and one more dylib.
    fn with_dylib(dylib: &str) -> Imports {
        let mut i = Imports::listed();
        i.dylibs.push(dylib.to_string());
        i
    }

    /// No `LC_SYMTAB` and no `LC_DYSYMTAB`.
    fn without_tables() -> Imports {
        Imports {
            tables: false,
            ..Imports::listed()
        }
    }

    /// The load commands, in order: one `LC_LOAD_DYLIB` for each dylib (the
    /// 24 bytes of the command, the name padded to 8), then `LC_SYMTAB` and
    /// `LC_DYSYMTAB`; the tables lie at [`SYMTAB_AT`] and [`STRTAB_AT`] of
    /// the slice. Returns the bytes and the number of commands.
    fn commands(&self) -> (Vec<u8>, u32) {
        let mut out = Vec::new();
        let mut n = 0;
        for d in &self.dylibs {
            let mut name = d.clone().into_bytes();
            name.push(0);
            name.resize(name.len().next_multiple_of(8), 0);
            let words = [0xC, 24 + name.len() as u32, 24, 0, 0, 0];
            out.extend(words.iter().flat_map(|w| w.to_le_bytes()));
            out.extend(name);
            n += 1;
        }
        if self.tables {
            let strings = self.strings();
            // LC_SYMTAB: symoff, nsyms, stroff, strsize.
            let words = [
                0x2,
                24,
                SYMTAB_AT as u32,
                self.symbols.len() as u32,
                STRTAB_AT as u32,
                strings.len() as u32,
            ];
            out.extend(words.iter().flat_map(|w| w.to_le_bytes()));
            // LC_DYSYMTAB: 18 words, of which iundefsym (0) and nundefsym.
            let mut words = [0u32; 20];
            words[0] = 0xB;
            words[1] = 80;
            words[7] = self.symbols.len() as u32;
            out.extend(words.iter().flat_map(|w| w.to_le_bytes()));
            n += 2;
        }
        (out, n)
    }

    /// The string table: a space and a NUL (as ld writes), then the names.
    fn strings(&self) -> Vec<u8> {
        let mut out = b" \0".to_vec();
        for s in &self.symbols {
            out.extend(s.as_bytes());
            out.push(0);
        }
        out
    }

    /// Writes the symbol table and the string table into the slice at `at`.
    fn put_tables(&self, v: &mut [u8], at: usize) {
        if !self.tables {
            return;
        }
        let strings = self.strings();
        assert!(
            STRTAB_AT + strings.len() <= SIG_AT,
            "the strings end before the signature"
        );
        assert!(
            SYMTAB_AT + 16 * self.symbols.len() <= STRTAB_AT,
            "the symbols fit"
        );
        v[at + STRTAB_AT..at + STRTAB_AT + strings.len()].copy_from_slice(&strings);
        let mut strx = 2u32;
        for (i, s) in self.symbols.iter().enumerate() {
            let e = at + SYMTAB_AT + 16 * i;
            put32(v, e, strx);
            // N_UNDF | N_EXT, no section, a library ordinal of 1 (libSystem).
            v[e + 4] = 0x01;
            put16(v, e + 6, 0x0100);
            strx += s.len() as u32 + 1;
        }
    }
}

/// Where each slice of a Mach-O fixture keeps the usage text, its symbol
/// table and its string table. The load commands (the minimum macOS, the
/// signature, the dylibs, the two tables: up to 300 bytes) come first, so
/// the text starts at a fixed offset past them (BUG-0349); each slice's
/// area is 0x1000 bytes.
const USAGE_AT: usize = 0x200;
const SYMTAB_AT: usize = 0x400;
const STRTAB_AT: usize = 0x800;

/// A 64-bit Mach-O header of `ftype` (2: executable) for each cpu, in a
/// fat file when `fat`, declaring `min` as the minimum macOS of every slice
/// and importing `imports`. The load commands are the minimum macOS, the
/// signature, the dylibs, the symbol tables, in that order. An arm64 slice
/// has an `LC_CODE_SIGNATURE` load command when `signed` (the other slices
/// never do: x86_64 needs none); [`write_all`] fills in its signature.
fn macho_imports(
    cpus: &[u32],
    fat: bool,
    ftype: u32,
    signed: bool,
    min: MinOs,
    imports: &Imports,
) -> Vec<u8> {
    let thin = |v: &mut [u8], at: usize, cpu: u32| {
        put32(v, at, 0xFEED_FACF);
        put32(v, at + 4, cpu);
        put32(v, at + 12, ftype);
        let mut cmds = min.command();
        let mut n = u32::from(!cmds.is_empty());
        if signed && cpu == CPU_ARM64 {
            // A load command of 16 bytes after the minimum-macOS one.
            cmds.extend([0x1D, 0, 0, 0, 16, 0, 0, 0]);
            cmds.extend([0u8; 8]);
            n += 1;
        }
        let (more, count) = imports.commands();
        cmds.extend(more);
        assert!(
            32 + cmds.len() <= USAGE_AT,
            "the commands end before the text"
        );
        put32(v, at + 16, n + count);
        put32(v, at + 20, cmds.len() as u32);
        v[at + 32..at + 32 + cmds.len()].copy_from_slice(&cmds);
        imports.put_tables(v, at);
    };
    if !fat {
        let mut v = vec![0u8; 0x1000];
        thin(&mut v, 0, cpus[0]);
        return v;
    }
    let mut v = vec![0u8; 0x1000 * (cpus.len() + 1)];
    put32_be(&mut v, 0, 0xCAFE_BABE);
    put32_be(&mut v, 4, cpus.len() as u32);
    for (i, cpu) in cpus.iter().enumerate() {
        let e = 8 + 20 * i;
        put32_be(&mut v, e, *cpu);
        put32_be(&mut v, e + 8, 0x1000 * (i as u32 + 1));
        put32_be(&mut v, e + 12, 0x1000);
        thin(&mut v, 0x1000 * (i + 1), *cpu);
    }
    v
}

/// The usage text each compiler prints, which the checker looks for in
/// every slice (BUG-0204).
fn usage_of(name: &str) -> &'static [u8] {
    match name {
        "cirka" => b"usage: cirka <build|run>",
        "achc" => b"usage: achc <build|run>",
        _ => panic!("no usage text for {name}"),
    }
}

/// Like [`macho_imports`] declaring macOS 11.0, with `text` planted in every
/// slice (at [`USAGE_AT`] bytes after its start). A fat entry's length covers
/// its whole 0x1000-byte area, as does a thin file.
fn macho_text(text: &[u8], cpus: &[u32], fat: bool, ftype: u32, signed: bool) -> Vec<u8> {
    macho_text_min(text, cpus, fat, ftype, signed, MinOs::Build(OS_11))
}

/// [`macho_text`] declaring `min` as the minimum macOS.
fn macho_text_min(
    text: &[u8],
    cpus: &[u32],
    fat: bool,
    ftype: u32,
    signed: bool,
    min: MinOs,
) -> Vec<u8> {
    macho_text_imports(text, cpus, fat, ftype, signed, min, &Imports::listed())
}

/// [`macho_text_min`] importing `imports`.
fn macho_text_imports(
    text: &[u8],
    cpus: &[u32],
    fat: bool,
    ftype: u32,
    signed: bool,
    min: MinOs,
    imports: &Imports,
) -> Vec<u8> {
    let mut v = macho_imports(cpus, fat, ftype, signed, min, imports);
    if fat {
        for (i, _) in cpus.iter().enumerate() {
            let at = 0x1000 * (i + 1) + USAGE_AT;
            v[at..at + text.len()].copy_from_slice(text);
        }
    } else {
        v[USAGE_AT..USAGE_AT + text.len()].copy_from_slice(text);
    }
    v
}

/// A good Mach-O file of the compiler `name`: its own usage text in each
/// slice.
fn macho_of(name: &str, cpus: &[u32], fat: bool, ftype: u32, signed: bool) -> Vec<u8> {
    macho_text(usage_of(name), cpus, fat, ftype, signed)
}

/// A good fat file of the compiler `name` (both CPUs, signed) importing
/// `imports`.
fn macho_of_imports(name: &str, imports: &Imports) -> Vec<u8> {
    let both = [CPU_X86_64, CPU_ARM64];
    macho_text_imports(
        usage_of(name),
        &both,
        true,
        2,
        true,
        MinOs::Build(OS_11),
        imports,
    )
}

/// [`macho_of`] declaring `min` as the minimum macOS.
fn macho_of_min(name: &str, cpus: &[u32], min: MinOs) -> Vec<u8> {
    macho_text_min(usage_of(name), cpus, true, 2, true, min)
}

/// A 64-bit Mach-O object of `cpu` (a runtime archive's member) declaring
/// `min`: the 32-byte header, then room for one load command.
fn macho_object(cpu: u32, min: MinOs) -> Vec<u8> {
    let mut object = vec![0u8; 64];
    put32(&mut object, 0, 0xFEED_FACF);
    put32(&mut object, 4, cpu);
    put32(&mut object, 12, 1);
    put_min_os(&mut object, 0, min);
    object
}

/// A fat32 file (from [`macho_imports`]) rewritten as a fat64 one: the same slices,
/// 32-byte entries (cpu, subtype, 64-bit offset, 64-bit size, align,
/// reserved), the slices moved to keep their 0x1000 areas.
fn fat64(fat32: &[u8]) -> Vec<u8> {
    let n = u32::from_be_bytes(fat32[4..8].try_into().unwrap()) as usize;
    let mut v = vec![0u8; 0x1000 * (n + 1)];
    v[0..4].copy_from_slice(&0xCAFE_BABFu32.to_be_bytes());
    put32_be(&mut v, 4, n as u32);
    for i in 0..n {
        let e32 = 8 + 20 * i;
        let e = 8 + 32 * i;
        let off = u32::from_be_bytes(fat32[e32 + 8..e32 + 12].try_into().unwrap()) as usize;
        let len = u32::from_be_bytes(fat32[e32 + 12..e32 + 16].try_into().unwrap()) as usize;
        v[e..e + 4].copy_from_slice(&fat32[e32..e32 + 4]);
        v[e + 8..e + 16].copy_from_slice(&(off as u64).to_be_bytes());
        v[e + 16..e + 24].copy_from_slice(&(len as u64).to_be_bytes());
        v[off..off + 0x1000].copy_from_slice(&fat32[off..off + 0x1000]);
    }
    v
}

/// The checker's exit status and output for the files in `dir`, without its
/// check of `commit.txt` (BUG-0351): the files of these tests are made by
/// hand and name no commit. `check_with_commit` is the whole check.
fn check(os: &str, dir: &Path, extra: &[&str]) -> (i32, String) {
    let mut args = vec!["--no-commit-check"];
    args.extend_from_slice(extra);
    check_with_commit(os, dir, &args)
}

/// The checker's exit status and output for the files in `dir`, with every
/// check it makes.
fn check_with_commit(os: &str, dir: &Path, extra: &[&str]) -> (i32, String) {
    let r = Command::new("python3")
        .args(["-I", "-B"])
        .arg(root().join("scripts/check-cross-artifacts.py"))
        .arg(os)
        .arg(dir)
        .args(extra)
        .output()
        .unwrap();
    (
        r.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&r.stdout).into_owned(),
    )
}

/// Writes `files` into `dir`, each Mach-O executable signed as ld64 signs it
/// ([`signed`]: a fixture changed after it was made is signed again, as a
/// file linked again would be). A test of a signature that does not match
/// writes its file itself.
fn write_all(dir: &Path, files: &[(&str, Vec<u8>)]) {
    for (name, data) in files {
        std::fs::write(dir.join(name), signed(data)).unwrap();
    }
}

#[test]
fn the_checker_accepts_a_static_x86_64_console_exe() {
    let d = fresh("pe-ok");
    let good = pe(
        0x8664,
        3,
        &[
            "KERNEL32.dll",
            "ntdll.dll",
            "api-ms-win-core-synch-l1-2-0.dll",
        ],
    );
    write_all(&d, &[("cirka.exe", good.clone()), ("achc.exe", good)]);
    let (code, out) = check("windows", &d, &[]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("ok") && !out.contains("FAIL"), "{out}");
}

#[test]
fn the_checker_rejects_the_wrong_machine_subsystem_and_c_runtime_dlls() {
    let ok = pe(0x8664, 3, &["KERNEL32.dll"]);
    for (bad, why) in [
        (pe(0xAA64, 3, &["KERNEL32.dll"]), "machine 0xaa64"),
        (pe(0x8664, 2, &["KERNEL32.dll"]), "subsystem 2"),
        (
            pe(0x8664, 3, &["KERNEL32.dll", "VCRUNTIME140.dll"]),
            "VCRUNTIME140.dll",
        ),
        (pe(0x8664, 3, &["MSVCP140.dll"]), "MSVCP140.dll"),
        (
            pe(0x8664, 3, &["api-ms-win-crt-runtime-l1-1-0.dll"]),
            "api-ms-win-crt-runtime",
        ),
        (b"not a PE file".to_vec(), "not a PE file"),
    ] {
        let d = fresh("pe-bad");
        write_all(&d, &[("cirka.exe", bad), ("achc.exe", ok.clone())]);
        let (code, out) = check("windows", &d, &[]);
        assert_eq!(code, 1, "{why}: {out}");
        assert!(out.contains("FAIL") && out.contains(why), "{why}: {out}");
        assert!(
            out.contains("ok") && out.contains("achc.exe"),
            "the other file is still checked: {out}"
        );
    }
    // A file that is missing.
    let d = fresh("pe-missing");
    write_all(&d, &[("cirka.exe", ok)]);
    let (code, out) = check("windows", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("FAIL") && out.contains("achc.exe"), "{out}");
}

/// A universal2 compiler whose slice holds the other compiler's usage text
/// is the other program: one universal2 build of both had swapped their
/// arm64 slices, so that `cirka` ran achc on an arm64 Mac (BUG-0203).
#[test]
fn the_checker_finds_a_slice_of_the_other_compiler() {
    let d = fresh("macho-swap");
    let both = [CPU_X86_64, CPU_ARM64];
    write_all(
        &d,
        &[
            ("cirka", macho_of("cirka", &both, true, 2, true)),
            ("achc", macho_of("achc", &both, true, 2, true)),
        ],
    );
    let (code, out) = check("macos", &d, &[]);
    assert_eq!(code, 0, "{out}");
    // As in BUG-0203: the arm64 slice (the second, its text at 0x2000 +
    // USAGE_AT) holds the other compiler's usage text; the x86_64 slice is
    // right.
    let swapped = |name: &str, other: &str| {
        let mut v = macho_of(name, &both, true, 2, true);
        let at = 0x2000 + USAGE_AT;
        v[at..at + 32].fill(0);
        let text = usage_of(other);
        v[at..at + text.len()].copy_from_slice(text);
        v
    };
    write_all(
        &d,
        &[
            ("cirka", swapped("cirka", "achc")),
            ("achc", swapped("achc", "cirka")),
        ],
    );
    let (code, out) = check("macos", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(!out.contains("x86_64 slice"), "{out}");
    assert!(out.contains("the arm64 slice of cirka is achc"), "{out}");
    assert!(out.contains("the arm64 slice of achc is cirka"), "{out}");
    assert!(!out.contains("Traceback"), "{out}");
}

/// A slice must hold its own usage text: one with neither text (a third
/// program) fails, in a fat32, a fat64 and a thin file alike (BUG-0204).
#[test]
fn the_checker_finds_a_slice_with_no_usage_text() {
    let d = fresh("macho-neither");
    let both = [CPU_X86_64, CPU_ARM64];
    let neither = b"some other program";
    write_all(
        &d,
        &[
            ("cirka", macho_text(neither, &both, true, 2, true)),
            ("achc", macho_of("achc", &both, true, 2, true)),
        ],
    );
    let (code, out) = check("macos", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("slice of cirka holds no usage text of cirka"),
        "{out}"
    );
    assert!(out.contains("ok") && out.contains("achc"), "{out}");
    assert!(!out.contains("Traceback"), "{out}");
    // The same in a fat64 file.
    write_all(
        &d,
        &[
            ("cirka", fat64(&macho_text(neither, &both, true, 2, true))),
            ("achc", fat64(&macho_of("achc", &both, true, 2, true))),
        ],
    );
    let (code, out) = check("macos", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("slice of cirka holds no usage text of cirka"),
        "{out}"
    );
    // A thin file: the neither-text one and the other compiler's text.
    write_all(
        &d,
        &[
            ("cirka", macho_text(neither, &[CPU_ARM64], false, 2, true)),
            ("achc", macho_of("cirka", &[CPU_ARM64], false, 2, true)),
        ],
    );
    let (code, out) = check("macos", &d, &["--arch", "aarch64"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("slice of cirka holds no usage text of cirka"),
        "{out}"
    );
    assert!(out.contains("the arm64 slice of achc is cirka"), "{out}");
}

/// A fat entry that runs past the end of the file is a failure, not a
/// silently shortened slice (BUG-0204); fat32 and fat64.
#[test]
fn the_checker_finds_a_fat_entry_past_the_end_of_the_file() {
    let d = fresh("macho-past-end");
    let both = [CPU_X86_64, CPU_ARM64];
    let good = macho_of("cirka", &both, true, 2, true);
    // The arm64 entry (the second) claims one byte more than the file has.
    let mut past32 = good.clone();
    put32_be(&mut past32, 8 + 20 + 12, 0x1001);
    let mut past64 = fat64(&good);
    past64[8 + 32 + 16..8 + 32 + 24].copy_from_slice(&0x1001u64.to_be_bytes());
    // A zero length is refused too.
    let mut zero = good.clone();
    put32_be(&mut zero, 8 + 12, 0);
    for (bad, why) in [
        (past32, "do not fit in the file of 12288 bytes"),
        (past64, "do not fit in the file of"),
        (zero, "length 0 (an empty slice)"),
    ] {
        write_all(
            &d,
            &[
                ("cirka", bad),
                ("achc", macho_of("achc", &both, true, 2, true)),
            ],
        );
        let (code, out) = check("macos", &d, &[]);
        assert_eq!(code, 1, "{why}: {out}");
        assert!(
            out.contains("FAIL") && out.contains("fat entry for cpu") && out.contains(why),
            "{why}: {out}"
        );
        assert!(!out.contains("Traceback"), "{why}: {out}");
    }
}

/// The good fat64 and thin files are accepted (BUG-0204).
#[test]
fn the_checker_accepts_fat64_and_thin_files_with_their_own_text() {
    let d = fresh("macho-shapes");
    let both = [CPU_X86_64, CPU_ARM64];
    write_all(
        &d,
        &[
            ("cirka", fat64(&macho_of("cirka", &both, true, 2, true))),
            ("achc", fat64(&macho_of("achc", &both, true, 2, true))),
        ],
    );
    let (code, out) = check("macos", &d, &[]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("fat") && out.contains("arm64"), "{out}");
    write_all(
        &d,
        &[
            ("cirka", macho_of("cirka", &[CPU_ARM64], false, 2, true)),
            ("achc", macho_of("achc", &[CPU_ARM64], false, 2, true)),
        ],
    );
    let (code, out) = check("macos", &d, &["--arch", "aarch64"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("thin"), "{out}");
}

#[test]
fn the_checker_reads_the_architectures_of_a_mach_o_file() {
    let d = fresh("macho");
    let both = [CPU_X86_64, CPU_ARM64];
    write_all(
        &d,
        &[
            ("cirka", macho_of("cirka", &both, true, 2, true)),
            ("achc", macho_of("achc", &both, true, 2, true)),
        ],
    );
    let (code, out) = check("macos", &d, &[]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("fat") && out.contains("arm64") && out.contains("x86_64"),
        "{out}"
    );
    // Universal2 is the default: a thin arm64 file is not it, but it is the
    // thin file that `--arch aarch64` asks for.
    let thin = |name: &str| macho_of(name, &[CPU_ARM64], false, 2, true);
    write_all(&d, &[("cirka", thin("cirka")), ("achc", thin("achc"))]);
    let (code, out) = check("macos", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("expected arm64, x86_64"), "{out}");
    let (code, out) = check("macos", &d, &["--arch", "aarch64"]);
    assert_eq!(code, 0, "{out}");
    let (code, out) = check("macos", &d, &["--arch", "x86_64"]);
    assert_eq!(code, 1, "{out}");
    // A fat file with one slice, a library (not an executable), a PE file.
    write_all(
        &d,
        &[
            ("cirka", macho_of("cirka", &[CPU_ARM64], true, 2, true)),
            (
                "achc",
                macho_of("achc", &[CPU_X86_64, CPU_ARM64], true, 6, true),
            ),
        ],
    );
    let (code, out) = check("macos", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("file type 6"), "{out}");
    write_all(&d, &[("cirka", pe(0x8664, 3, &[])), ("achc", Vec::new())]);
    let (code, out) = check("macos", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("not a Mach-O"), "{out}");
}

/// arm64 macOS kills unsigned code: every arm64 slice needs a code
/// signature (the linker signs ad hoc), the x86_64 slice does not.
#[test]
fn the_checker_requires_a_code_signature_on_arm64_slices_only() {
    let d = fresh("macho-sig");
    let both = [CPU_X86_64, CPU_ARM64];
    write_all(
        &d,
        &[
            ("cirka", macho_of("cirka", &both, true, 2, false)),
            ("achc", macho_of("achc", &both, true, 2, true)),
        ],
    );
    let (code, out) = check("macos", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("FAIL") && out.contains("cirka:") && out.contains("no code signature"),
        "{out}"
    );
    assert!(out.contains("ok") && out.contains("arm64 signed"), "{out}");
    // A thin x86_64 file needs none.
    write_all(
        &d,
        &[
            ("cirka", macho_of("cirka", &[CPU_X86_64], false, 2, false)),
            ("achc", macho_of("achc", &[CPU_X86_64], false, 2, false)),
        ],
    );
    let (code, out) = check("macos", &d, &["--arch", "x86_64"]);
    assert_eq!(code, 0, "{out}");
    // The walk of the load commands is bounded by the sizes in the header:
    // a command that runs past them, or too many, is a failure, not a hang.
    let mut cut = macho_of("cirka", &[CPU_ARM64], false, 2, true);
    cut[36..40].copy_from_slice(&0x7FFF_0000u32.to_le_bytes());
    let mut many = macho_of("cirka", &[CPU_ARM64], false, 2, true);
    many[16..20].copy_from_slice(&0x0FFF_FFFFu32.to_le_bytes());
    for (bad, why) in [(cut, "a load command of size"), (many, "load commands")] {
        write_all(&d, &[("cirka", bad.clone()), ("achc", bad)]);
        let (code, out) = check("macos", &d, &["--arch", "aarch64"]);
        assert_eq!(code, 1, "{why}: {out}");
        assert!(out.contains("FAIL") && out.contains(why), "{why}: {out}");
    }
}

/// The shipped `cirka` carries no debug information in any slice
/// (FEAT-0347, R5b2): the macOS `cirka` is built with `strip=debuginfo`, and
/// the check guards that the strip took effect, against a debug map (nlist
/// entries with an N_STAB bit in `n_type`), a `__DWARF` segment and a
/// `__debug_` section. The measurement of
/// every slice is printed, on the `ok` line and on the `FAIL` line; `achc` is
/// not held to it (the self-test builds the other two shapes).
#[test]
fn the_checker_refuses_debug_info_in_the_macos_cirka() {
    let d = fresh("macho-debug");
    let both = [CPU_X86_64, CPU_ARM64];
    let achc = macho_of("achc", &both, true, 2, true);
    // The debug map of a slice of the fat fixture (the slices start at
    // 0x1000 and 0x2000): the first `n` symbols become N_FUN (0x24).
    let with_debug_map = |mut v: Vec<u8>, slice_at: usize, n: usize| {
        for k in 0..n {
            v[slice_at + SYMTAB_AT + 16 * k + 4] = 0x24;
        }
        v
    };
    // A clean one passes, and says so for each slice.
    let clean = macho_of("cirka", &both, true, 2, true);
    write_all(&d, &[("cirka", clean.clone()), ("achc", achc.clone())]);
    let (code, out) = check("macos", &d, &[]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("; debug info: x86_64: no debug info; arm64: no debug info"),
        "{out}"
    );
    // A debug map in the second slice only fails, naming that slice, and the
    // measurement of both slices is printed.
    let dirty = with_debug_map(clean.clone(), 0x2000, 3);
    write_all(&d, &[("cirka", dirty), ("achc", achc.clone())]);
    let (code, out) = check("macos", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("FAIL")
            && out.contains("cirka: the arm64 slice has debug information (3 debug-map symbols)"),
        "{out}"
    );
    assert!(!out.contains("the x86_64 slice has debug"), "{out}");
    assert!(
        out.contains("[measured: x86_64: no debug info; arm64: 3 debug-map symbols]"),
        "{out}"
    );
    // Both slices dirty: both are named, in one message.
    let dirty = with_debug_map(with_debug_map(clean.clone(), 0x1000, 1), 0x2000, 2);
    write_all(&d, &[("cirka", dirty), ("achc", achc.clone())]);
    let (code, out) = check("macos", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("the x86_64 slice has debug information (1 debug-map symbol)")
            && out.contains("the arm64 slice has debug information (2 debug-map symbols)"),
        "{out}"
    );
    // `achc` with the debug map passes: only `cirka` is held to it.
    write_all(
        &d,
        &[("cirka", clean), ("achc", with_debug_map(achc, 0x2000, 3))],
    );
    let (code, out) = check("macos", &d, &[]);
    assert_eq!(code, 0, "{out}");
    let line = out.lines().find(|l| l.contains("achc:")).unwrap();
    assert!(!line.contains("debug info"), "{out}");
    // A thin file is measured too.
    let thin = macho_of("cirka", &[CPU_ARM64], false, 2, true);
    write_all(
        &d,
        &[
            ("cirka", thin.clone()),
            ("achc", macho_of("achc", &[CPU_ARM64], false, 2, true)),
        ],
    );
    let (code, out) = check("macos", &d, &["--arch", "aarch64"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("; debug info: arm64: no debug info"), "{out}");
    write_all(&d, &[("cirka", with_debug_map(thin.clone(), 0, 3))]);
    let (code, out) = check("macos", &d, &["--arch", "aarch64"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("the arm64 slice has debug information (3 debug-map symbols)"),
        "{out}"
    );
    // A symbol table that runs past its slice fails as malformed, not
    // silently: LC_SYMTAB (command 2, 24 bytes) says 10000 symbols.
    let mut cut = thin;
    let at = cut
        .windows(8)
        .position(|w| w == [2, 0, 0, 0, 24, 0, 0, 0])
        .unwrap();
    cut[at + 12..at + 16].copy_from_slice(&10000u32.to_le_bytes());
    write_all(&d, &[("cirka", cut)]);
    let (code, out) = check("macos", &d, &["--arch", "aarch64"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("cirka: the arm64 slice has a symbol table that ends after the slice"),
        "{out}"
    );
}

/// Every signed slice's code signature matches its pages (FEAT-0347, R5b2):
/// the macOS `cirka` is built with `strip=debuginfo`, and a strip that
/// rewrote the file after ld64 signed it would leave pages whose hashes are
/// not the CodeDirectory's, which arm64 macOS kills on the first page fault.
/// Signed fixtures pass with the measurement on the `ok` line; a byte changed
/// after signing fails, naming the slice, the pages that differ and the hash,
/// in `cirka`, `achc` and SDL3's library alike. The self-test builds real
/// signatures (SHA-1 with a SHA-256 alternate, the partial last page, the
/// requirements slot) and the malformed ones, and passes.
#[test]
fn the_checker_compares_the_code_signature_with_the_pages() {
    let d = fresh("macho-signature");
    let both = [CPU_X86_64, CPU_ARM64];
    let cirka = signed(&macho_of("cirka", &both, true, 2, true));
    let achc = signed(&macho_of("achc", &both, true, 2, true));
    write_all(&d, &[("cirka", cirka.clone()), ("achc", achc.clone())]);
    let (code, out) = check("macos", &d, &[]);
    assert_eq!(code, 0, "{out}");
    let measured =
        "3 imports from libSystem; arm64 signature: SHA-256, 4096-byte pages, 1 page matches";
    assert!(
        out.lines()
            .filter(|l| l.starts_with("ok") && l.contains(measured))
            .count()
            == 2,
        "{out}"
    );
    // One byte of the arm64 slice (the second, at 0x2000) changed after the
    // signature, between the usage text and the symbol table; the file is
    // written as it is, not signed again.
    let differ = "the arm64 slice's code signature does not match its contents: \
                  1 of 1 pages differ, the first at 0x0 (SHA-256)";
    for name in ["cirka", "achc"] {
        let mut tampered = if name == "cirka" {
            cirka.clone()
        } else {
            achc.clone()
        };
        tampered[0x2000 + USAGE_AT + 0x100] ^= 1;
        write_all(&d, &[("cirka", cirka.clone()), ("achc", achc.clone())]);
        std::fs::write(d.join(name), &tampered).unwrap();
        let (code, out) = check("macos", &d, &[]);
        assert_eq!(code, 1, "{name}: {out}");
        assert!(
            out.contains(&format!("FAIL {}: {differ}", d.join(name).display())),
            "{name}: {out}"
        );
        assert!(!out.contains("Traceback"), "{name}: {out}");
    }
    // A thin file: its one page is partial (the signature begins at SIG_AT).
    let thin = signed(&macho_of("cirka", &[CPU_ARM64], false, 2, true));
    let mut tampered = thin.clone();
    tampered[SIG_AT - 1] ^= 0x80;
    std::fs::write(d.join("cirka"), &tampered).unwrap();
    write_all(
        &d,
        &[("achc", macho_of("achc", &[CPU_ARM64], false, 2, true))],
    );
    let (code, out) = check("macos", &d, &["--arch", "aarch64"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains(differ), "{out}");
    // SDL3's library: the arm64 slice's reserved header word changed after
    // the signature.
    let sdl3 = d.join("sdl3");
    write_sdl3(&sdl3);
    let (code, out) = check("sdl3", &sdl3, &[]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("; arm64 signature: SHA-256, 4096-byte pages, 1 page matches"),
        "{out}"
    );
    let mut arm64 = dylib_slice(CPU_ARM64, SDL3_INSTALL_NAME, true, 6);
    put32(&mut arm64, 28, 1);
    let bad = fat_of(&[
        (
            CPU_X86_64,
            dylib_slice_min(
                CPU_X86_64,
                SDL3_INSTALL_NAME,
                false,
                6,
                MinOs::VersionMin(OS_10_13),
            ),
        ),
        (CPU_ARM64, arm64),
    ]);
    std::fs::write(sdl3.join("SDL3.framework/Versions/A/SDL3"), &bad).unwrap();
    std::fs::write(sdl3.join("libSDL3.dylib"), &bad).unwrap();
    let (code, out) = check("sdl3", &sdl3, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains(differ), "{out}");
    // The signed range covers the slice (fix round 4). The review's forgery,
    // in the fixtures' shape (no segment): a valid signature placed early,
    // at 0x300 (after the usage text, before the symbol table), signs the
    // one page before it, and the tables after it are signed by nothing. The
    // file is written as it is.
    let mut early = macho_of("cirka", &[CPU_ARM64], false, 2, true);
    let len = early.len();
    let size = sign_slice(&mut early, 0, len, 0x300);
    assert!(size > 0, "the early signature fits before the symbol table");
    write_all(
        &d,
        &[("achc", macho_of("achc", &[CPU_ARM64], false, 2, true))],
    );
    std::fs::write(d.join("cirka"), &early).unwrap();
    let (code, out) = check("macos", &d, &["--arch", "aarch64"]);
    assert_eq!(code, 1, "{out}");
    let cut_short = format!(
        "cirka: the arm64 slice's code signature ends at {:#x}, but the slice goes on to 0x1000 with ",
        0x300 + size
    );
    assert!(out.contains(&cut_short), "{out}");
    assert!(!out.contains("Traceback"), "{out}");
    // Junk after a real signature: 4096 bytes after a thin file (its
    // signature ends at SIG_AT + 0x94), and one byte at the end of the
    // arm64 slice of a fat file.
    let mut junk = thin.clone();
    junk.extend(std::iter::repeat_n(0xABu8, 4096));
    std::fs::write(d.join("cirka"), &junk).unwrap();
    let (code, out) = check("macos", &d, &["--arch", "aarch64"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains(&format!(
            "cirka: the arm64 slice's code signature ends at {:#x}, but the slice goes on to 0x2000 \
             with 4096 non-zero bytes (nothing signs them)",
            SIG_AT + 0x94
        )),
        "{out}"
    );
    let mut junk = cirka.clone();
    junk[0x2FFF] = 1;
    write_all(&d, &[("achc", achc.clone())]);
    std::fs::write(d.join("cirka"), &junk).unwrap();
    let (code, out) = check("macos", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains(&format!(
            "cirka: the arm64 slice's code signature ends at {:#x}, but the slice goes on to 0x1000 \
             with 1 non-zero byte (nothing signs them)",
            SIG_AT + 0x94
        )),
        "{out}"
    );
    // Every byte of the signature's range is accounted for (fix round 5):
    // datasize widened to the end of a thin file, over 4 non-zero bytes after
    // the SuperBlob (the review's forgery (a), in the fixtures' shape). The
    // file is written as it is.
    let mut widened = thin.clone();
    let cmd = signature_command(&widened, 0, widened.len()).unwrap();
    let wide = widened.len() - SIG_AT;
    put32(&mut widened, cmd + 12, wide as u32);
    widened[SIG_AT + 0x94..SIG_AT + 0x98].fill(0x55);
    write_all(
        &d,
        &[("achc", macho_of("achc", &[CPU_ARM64], false, 2, true))],
    );
    std::fs::write(d.join("cirka"), &widened).unwrap();
    let (code, out) = check("macos", &d, &["--arch", "aarch64"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains(&format!(
            "cirka: the arm64 slice's code signature has 4 non-zero bytes after its SuperBlob, \
             from {:#x} to 0x1000 inside datasize (nothing signs them)",
            SIG_AT + 0x94
        )),
        "{out}"
    );
    assert!(!out.contains("Traceback"), "{out}");
    // The self-test's cases.
    let script = read("scripts/check-cross-artifacts.py");
    for want in [
        "macos signature: a good thin arm64 executable",
        "macos signature: a good fat file, x86_64 unsigned",
        "macos signature: a SHA-1 directory with a SHA-256 alternate",
        "macos signature: the SHA-256 alternate tampered",
        "macos signature: a byte changed in a middle page",
        "macos signature: a byte changed in the last partial page",
        "macos signature: codeLimit is not dataoff",
        "macos signature: a wrong nCodeSlots",
        "macos signature: an unknown hashType",
        "macos signature: a hashSize that does not fit",
        "macos signature: a bad SuperBlob magic",
        "macos signature: a huge count",
        "macos signature: an index entry outside",
        "macos signature: a CodeDirectory longer than the SuperBlob",
        "macos signature: no CodeDirectory",
        "macos signature: a requirements slot that does not match",
        "macos signature: a signature that ends after the slice",
        "macos signature: a signed SDL3 library, measured",
        "macos signature: a tampered SDL3 library",
        "macos signature: a tampered MoltenVK",
        "macos signature: the measurement on the ok line",
        "macos signature: the fakes end __LINKEDIT with the signature, at the end of the slice",
        "macos signature: the signature in the middle of __TEXT, later code tampered",
        "macos signature: junk after the signature",
        "macos signature: a zero tail after the signature, no segment",
        "macos signature: junk after the signature, no segment",
        "macos signature: a segment that ends past dataoff",
        "macos signature: __LINKEDIT not ending at the end of the signature",
        "macos signature: segments but no __LINKEDIT",
        "macos signature: dataoff inside the load commands",
        "macos signature: a v0x20400 directory whose hash slots overlap the execSeg fields",
        "macos signature: an unknown newer version",
        "macos signature: a non-zero preEncryptOffset",
        "macos signature: a blob present whose slot is not listed",
        "macos signature: overlapping fat entries",
        "macos signature: overlapping fat entries of a dylib",
        "macos signature: a segment command shorter than its shape",
        "macos signature: non-zero bytes after the SuperBlob, inside datasize",
        "macos signature: datasize widened over non-zero bytes after the SuperBlob",
        "macos signature: a blob of type",
        "macos signature: an empty 8-byte CMS wrapper passes",
        "macos signature: a CMS wrapper longer than 8 bytes",
        "blob with a wrong magic",
        "macos signature: two overlapping blobs",
        "macos signature: zero gaps between the blobs pass",
        "macos signature: a non-zero gap between",
        "macos signature: junk in a CodeDirectory",
        "macos signature: an identifier with no NUL",
        "macos signature: a team identifier that overlaps the slots",
        "macos signature: a non-zero linkage",
        "macos signature: an identifier of 1025 bytes",
        "macos signature: an identifier of 1000000 bytes",
        "macos signature: a long identifier in both directories",
        "macos signature: a team identifier of 65 bytes",
        "macos signature: a team identifier of 1000000 bytes",
        "macos signature: 8 special slots",
        "macos signature: 40000 special slots",
        "macos signature: 8 special slots in an alternate directory",
        "macos signature: special slots 1 and 3 hold hashes of files, no blob",
        "macos signature: a hash in special slot",
        "macos signature: a hash in special slot 4 of an alternate directory",
        "macos signature: a SuperBlob shorter than its last blob, last bytes zero",
        "macos signature: a SuperBlob shorter than its last blob, last byte non-zero",
        "macos signature: junk after the slots of an alternate directory",
        "macos signature: an unsorted index with zero gaps passes",
        "macos signature: an identifier that overlaps the slots",
    ] {
        assert!(script.contains(want), "the self-test lacks {want:?}");
    }
    let r = Command::new("python3")
        .args(["-I", "-B"])
        .arg(root().join("scripts/check-cross-artifacts.py"))
        .arg("--self-test")
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stdout));
}

/// The imports of `cirka` and `achc` (BUG-0349): every slice loads only
/// libSystem and leaves only the names of
/// `tests/macos/compiler-libsystem-symbols.txt` undefined; an unlisted name,
/// a second dylib and a slice without a symbol table each fail and are
/// named, and the line of a good file counts the imports.
#[test]
fn the_checker_reads_the_imports_of_the_programs() {
    let list =
        std::fs::read_to_string(root().join("tests/macos/compiler-libsystem-symbols.txt")).unwrap();
    let listed: Vec<&str> = list
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    for name in LISTED_IMPORTS
        .iter()
        .chain(&["_preadv", "dyld_stub_binder"])
    {
        assert!(listed.contains(name), "{name} is on the list");
    }
    assert!(!listed.contains(&"_not_in_libsystem_a"));
    let d = fresh("macho-imports");
    let achc = macho_of("achc", &[CPU_X86_64, CPU_ARM64], true, 2, true);
    let with = |imports: &Imports| {
        write_all(
            &d,
            &[
                ("cirka", macho_of_imports("cirka", imports)),
                ("achc", achc.clone()),
            ],
        );
        check("macos", &d, &[])
    };
    // Listed imports pass, and the line counts them.
    let (code, out) = with(&Imports::listed());
    assert_eq!(code, 0, "{out}");
    let line = "cirka: Mach-O fat executable: arm64, x86_64, arm64 signed, minos 11.0, \
                3 imports from libSystem";
    assert!(out.contains(line), "{out}");
    let (code, out) = with(&Imports::of(&["_preadv", "dyld_stub_binder"]));
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("minos 11.0, 2 imports from libSystem"),
        "{out}"
    );
    assert!(!out.contains("FAIL"), "{out}");
    // An unlisted name fails, with the file, the slice, the count and the names.
    let (code, out) = with(&Imports::of(&[
        "_malloc",
        "_not_in_libsystem_a",
        "_not_in_libsystem_b",
    ]));
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("FAIL ")
            && out.contains(
                "cirka: the x86_64 slice leaves 2 symbols undefined that \
                 tests/macos/compiler-libsystem-symbols.txt does not list: \
                 _not_in_libsystem_a _not_in_libsystem_b"
            ),
        "{out}"
    );
    assert!(
        out.contains("ok   ") && out.contains("achc: Mach-O fat"),
        "{out}"
    );
    assert!(!out.contains("Traceback"), "{out}");
    // Only the first names are shown.
    let many: Vec<String> = (0..9).map(|i| format!("_unlisted_{i}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let (code, out) = with(&Imports::of(&many));
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("leaves 9 symbols undefined") && out.contains("_unlisted_4 ..."),
        "{out}"
    );
    assert!(!out.contains("_unlisted_5"), "{out}");
    // One unlisted name is one symbol.
    let (code, out) = with(&Imports::of(&["_malloc", "_not_in_libsystem_a"]));
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains(
            "cirka: the x86_64 slice leaves 1 symbol undefined that \
             tests/macos/compiler-libsystem-symbols.txt does not list: _not_in_libsystem_a"
        ),
        "{out}"
    );
    // No undefined symbol at all is a table that says nothing, not a pass.
    let (code, out) = with(&Imports::of(&[]));
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("cirka: the x86_64 slice leaves no symbol undefined (LC_DYSYMTAB lists none)"),
        "{out}"
    );
    // A second dylib fails, and is named.
    let (code, out) = with(&Imports::with_dylib("/usr/lib/libc++.1.dylib"));
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains(
            "cirka: the x86_64 slice loads /usr/lib/libc++.1.dylib, not only \
             /usr/lib/libSystem.B.dylib"
        ),
        "{out}"
    );
    assert!(!out.contains("Traceback"), "{out}");
    // A slice with no symbol table is not read as having no imports.
    let (code, out) = with(&Imports::without_tables());
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains(
            "cirka: the x86_64 slice has no LC_SYMTAB or LC_DYSYMTAB (its imports cannot be read)"
        ),
        "{out}"
    );
    assert!(!out.contains("Traceback"), "{out}");
}

/// One member of an `ar` archive: the 60-byte header, the payload, and
/// the padding to an even offset.
fn ar_member(name: &str, payload: &[u8]) -> Vec<u8> {
    let mut m = format!(
        "{name:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
        0,
        0,
        0,
        644,
        payload.len()
    )
    .into_bytes();
    m.extend_from_slice(payload);
    if payload.len() % 2 == 1 {
        m.push(b'\n');
    }
    m
}

/// A COFF archive as rustc writes a staticlib for Windows: the linker
/// members `/` and `//`, then two objects (a short name and a long one)
/// whose COFF headers name `machine`.
fn coff_archive(machine: u16) -> Vec<u8> {
    let mut coff = vec![0u8; 40];
    coff[..2].copy_from_slice(&machine.to_le_bytes());
    let mut lib = b"!<arch>\n".to_vec();
    lib.extend(ar_member("/", &[0u8; 8]));
    lib.extend(ar_member("//", b"cirka_rt-long-name.rcgu.o/\n"));
    lib.extend(ar_member("a.o/", &coff));
    lib.extend(ar_member("/0", &coff));
    lib
}

#[test]
fn the_checker_looks_at_the_runtime_archives_when_there_are_any() {
    let d = fresh("rt");
    let good = pe(0x8664, 3, &["KERNEL32.dll"]);
    write_all(&d, &[("cirka.exe", good.clone()), ("achc.exe", good)]);
    let rt = d.join("rt/x86_64-pc-windows-msvc");
    std::fs::create_dir_all(rt.join("debug")).unwrap();
    std::fs::write(rt.join("cirka_rt.lib"), coff_archive(0x8664)).unwrap();
    std::fs::write(rt.join("debug/cirka_rt.lib"), coff_archive(0x8664)).unwrap();
    let (code, out) = check("windows", &d, &[]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("cirka_rt.lib"), "{out}");
    assert!(out.contains("debug/cirka_rt.lib"), "{out}");
    assert!(out.contains("2 COFF members for x86-64"), "{out}");
    // An object for another machine, an archive with no object, an
    // archive of `!<arch>` and padding only, and a cut member.
    let mut cut = coff_archive(0x8664);
    cut.truncate(cut.len() - 30);
    let mut only_linker = b"!<arch>\n".to_vec();
    only_linker.extend(ar_member("/", &[0u8; 100]));
    let mut spaces = b"!<arch>\n".to_vec();
    spaces.extend(std::iter::repeat_n(b' ', 200));
    for (bad, why) in [
        (coff_archive(0xAA64), "machine 0xaa64"),
        (only_linker, "no object member"),
        (spaces, "bad member header"),
        (cut, "runs past the end"),
    ] {
        std::fs::write(rt.join("debug/cirka_rt.lib"), &bad).unwrap();
        let (code, out) = check("windows", &d, &[]);
        assert_eq!(code, 1, "{why}: {out}");
        assert!(out.contains("FAIL") && out.contains(why), "{why}: {out}");
        assert!(!out.contains("Traceback"), "{out}");
    }
    std::fs::remove_dir_all(rt.join("debug")).unwrap();
    std::fs::write(rt.join("cirka_rt.lib"), b"MZ").unwrap();
    let (code, out) = check("windows", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("not an archive"), "{out}");
    // A file where a directory belongs is a FAIL line, not a traceback.
    std::fs::remove_dir_all(d.join("rt")).unwrap();
    std::fs::write(d.join("rt"), b"x").unwrap();
    let (code, out) = check("windows", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("FAIL") && !out.contains("Traceback"), "{out}");
    std::fs::remove_file(d.join("rt")).unwrap();
    std::fs::create_dir_all(d.join("rt")).unwrap();
    std::fs::write(d.join("rt/stray"), b"x").unwrap();
    let (code, out) = check("windows", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("not a directory") && !out.contains("Traceback"),
        "{out}"
    );
}

/// A Darwin archive as rustc writes a staticlib for macOS: BSD long names
/// `#1/N` (the name, padded with NULs, comes first in the payload), the
/// table of contents `__.SYMDEF SORTED` with the runtime's entry points,
/// then Mach-O objects of `cpu`.
fn darwin_archive(cpu: u32, member: &[u8]) -> Vec<u8> {
    darwin_archive_listing(cpu, member, &["_main", "_cirka_panic"])
}

/// [`darwin_archive`] whose table of contents lists `names`: the size of
/// the entries, the entries (name offset, member offset), the size of the
/// strings, the strings (32-bit little-endian, as LLVM writes it).
fn darwin_archive_listing(cpu: u32, member: &[u8], names: &[&str]) -> Vec<u8> {
    let mut entries = Vec::new();
    let mut strings = Vec::new();
    for name in names {
        entries.extend_from_slice(&(strings.len() as u32).to_le_bytes());
        entries.extend_from_slice(&8u32.to_le_bytes());
        strings.extend_from_slice(name.as_bytes());
        strings.push(0);
    }
    let mut table = (entries.len() as u32).to_le_bytes().to_vec();
    table.extend_from_slice(&entries);
    table.extend_from_slice(&(strings.len() as u32).to_le_bytes());
    table.extend_from_slice(&strings);
    while !table.len().is_multiple_of(8) {
        table.push(0);
    }
    let bsd = |name: &str, payload: &[u8]| {
        let mut raw = name.as_bytes().to_vec();
        raw.push(0);
        while !raw.len().is_multiple_of(8) {
            raw.push(0);
        }
        let header = format!("#1/{}", raw.len());
        raw.extend_from_slice(payload);
        ar_member(&header, &raw)
    };
    let object = macho_object(cpu, MinOs::Build(OS_11));
    let mut lib = b"!<arch>\n".to_vec();
    lib.extend(bsd("__.SYMDEF SORTED", &table));
    lib.extend(bsd("cirka_rt-0123456789abcdef.rcgu.o", &object));
    lib.extend(bsd("second.o", member));
    lib
}

/// The macOS runtime archives (ADR-286): Mach-O objects of the triple's
/// CPU, no ELF or COFF member; `--runtime` requires both triples with
/// both flavours.
#[test]
fn the_checker_reads_the_macos_runtime_archives() {
    let d = fresh("rt-mac");
    let both = [CPU_X86_64, CPU_ARM64];
    write_all(
        &d,
        &[
            ("cirka", macho_of("cirka", &both, true, 2, true)),
            ("achc", macho_of("achc", &both, true, 2, true)),
        ],
    );
    let object = macho_object(0, MinOs::Build(OS_11));
    let arm = {
        let mut o = object.clone();
        put32(&mut o, 4, CPU_ARM64);
        o
    };
    let intel = {
        let mut o = object.clone();
        put32(&mut o, 4, CPU_X86_64);
        o
    };
    for (triple, cpu, member) in [
        ("aarch64-apple-darwin", CPU_ARM64, &arm),
        ("x86_64-apple-darwin", CPU_X86_64, &intel),
    ] {
        std::fs::create_dir_all(d.join(format!("rt/{triple}/debug"))).unwrap();
        for sub in ["", "debug/"] {
            std::fs::write(
                d.join(format!("rt/{triple}/{sub}libcirka_rt.a")),
                darwin_archive(cpu, member),
            )
            .unwrap();
        }
    }
    write_sdl3(&d.join("sdl3"));
    write_moltenvk(&d.join("moltenvk"));
    let (code, out) = check("macos", &d, &["--runtime"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("2 Mach-O objects for arm64"), "{out}");
    assert!(out.contains("2 Mach-O objects for x86_64"), "{out}");
    assert!(out.contains("debug/libcirka_rt.a"), "{out}");
    // Without --runtime, the same files are checked and pass.
    let (code, out) = check("macos", &d, &[]);
    assert_eq!(code, 0, "{out}");
    // An x86-64 object in the arm64 archive, an ELF member and a COFF
    // member (from a wrong build), an executable, a cut name, a file that
    // is not the runtime.
    let arm_lib = d.join("rt/aarch64-apple-darwin/debug/libcirka_rt.a");
    let mut elf = vec![0u8; 64];
    elf[..4].copy_from_slice(b"\x7fELF");
    let mut coff = vec![0u8; 64];
    coff[..2].copy_from_slice(&0x8664u16.to_le_bytes());
    let mut exec = arm.clone();
    put32(&mut exec, 12, 2);
    for (member, why) in [
        (&intel, "expected arm64"),
        (&elf, "an ELF object"),
        (&coff, "a COFF object"),
        (&exec, "expected 1 (object)"),
    ] {
        std::fs::write(&arm_lib, darwin_archive(CPU_ARM64, member)).unwrap();
        let (code, out) = check("macos", &d, &["--runtime"]);
        assert_eq!(code, 1, "{why}: {out}");
        assert!(out.contains("FAIL") && out.contains(why), "{why}: {out}");
        assert!(!out.contains("Traceback"), "{out}");
    }
    // A table of contents without the runtime's entry points (an archive
    // of something else), and none at all (ld64 cannot link it).
    std::fs::write(
        &arm_lib,
        darwin_archive_listing(CPU_ARM64, &arm, &["_other"]),
    )
    .unwrap();
    let (code, out) = check("macos", &d, &["--runtime"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("lacks _main, _cirka_panic: not the runtime"),
        "{out}"
    );
    let mut bare = b"!<arch>\n".to_vec();
    bare.extend(ar_member("a.o/", &arm));
    bare.extend(ar_member("b.o/", &arm));
    std::fs::write(&arm_lib, bare).unwrap();
    let (code, out) = check("macos", &d, &["--runtime"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("no table of contents"), "{out}");
    let mut cut = darwin_archive(CPU_ARM64, &arm);
    cut.truncate(cut.len() - 30);
    std::fs::write(&arm_lib, cut).unwrap();
    let (code, out) = check("macos", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("runs past the end"), "{out}");
    std::fs::write(&arm_lib, darwin_archive(CPU_ARM64, &arm)).unwrap();
    // --runtime asks for all four archives.
    std::fs::remove_file(d.join("rt/x86_64-apple-darwin/debug/libcirka_rt.a")).unwrap();
    let (code, out) = check("macos", &d, &["--runtime"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("x86_64-apple-darwin/debug/libcirka_rt.a: missing"),
        "{out}"
    );
    let (code, _) = check("macos", &d, &[]);
    assert_eq!(
        code, 0,
        "without --runtime a missing flavour is not asked for"
    );
    // A file in rt/<triple>/ that is not the runtime is refused.
    std::fs::write(d.join("rt/aarch64-apple-darwin/stray.a"), b"!<arch>\n").unwrap();
    let (code, out) = check("macos", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("unexpected file"), "{out}");
    // `--runtime` with no rt/ at all.
    std::fs::remove_dir_all(d.join("rt")).unwrap();
    let (code, out) = check("macos", &d, &["--runtime"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("the runtime was asked for"), "{out}");
    // And it is for macos only.
    let (code, _) = check("windows", &d, &["--runtime"]);
    assert_eq!(code, 2);
}

// ---- SDL3 for the Mac (FEAT-0335) ----

const SDL3_INSTALL_NAME: &str = "@rpath/SDL3.framework/Versions/A/SDL3";

/// A 64-bit Mach-O dynamic library slice for `cpu`: LC_ID_DYLIB with
/// `ident`, a minimum macOS of 11.0 and, when `signed`, LC_CODE_SIGNATURE
/// with an ad hoc signature after the commands ([`sign_slice`]).
fn dylib_slice(cpu: u32, ident: &str, signed: bool, ftype: u32) -> Vec<u8> {
    dylib_slice_min(cpu, ident, signed, ftype, MinOs::Build(OS_11))
}

/// [`dylib_slice`] with the minimum macOS `min` (BUG-0350), declared after
/// the install name.
fn dylib_slice_min(cpu: u32, ident: &str, signed: bool, ftype: u32, min: MinOs) -> Vec<u8> {
    let mut name = ident.as_bytes().to_vec();
    name.push(0);
    while !name.len().is_multiple_of(8) {
        name.push(0);
    }
    let mut cmds = Vec::new();
    cmds.extend_from_slice(&0xDu32.to_le_bytes());
    cmds.extend_from_slice(&((24 + name.len()) as u32).to_le_bytes());
    cmds.extend_from_slice(&24u32.to_le_bytes());
    cmds.extend_from_slice(&[0u8; 12]);
    cmds.extend_from_slice(&name);
    let min_cmd = min.command();
    let mut ncmds = 1 + u32::from(!min_cmd.is_empty());
    cmds.extend_from_slice(&min_cmd);
    if signed {
        cmds.extend_from_slice(&0x1Du32.to_le_bytes());
        cmds.extend_from_slice(&16u32.to_le_bytes());
        cmds.extend_from_slice(&[0u8; 8]);
        ncmds += 1;
    }
    let mut v = vec![0u8; 32];
    put32(&mut v, 0, 0xFEED_FACF);
    put32(&mut v, 4, cpu);
    put32(&mut v, 12, ftype);
    put32(&mut v, 16, ncmds);
    put32(&mut v, 20, cmds.len() as u32);
    v.extend_from_slice(&cmds);
    if signed {
        let sig_at = v.len().next_multiple_of(16);
        v.resize(sig_at + 0x100, 0);
        let len = v.len();
        let size = sign_slice(&mut v, 0, len, sig_at);
        assert!(size > 0, "the dylib is signed");
        v.truncate(sig_at + size);
    }
    v
}

/// A fat32 file of `slices` (each `(cpu, bytes)`, in a 0x1000-byte area).
fn fat_of(slices: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut v = vec![0u8; 0x1000 * (slices.len() + 1)];
    put32_be(&mut v, 0, 0xCAFE_BABE);
    put32_be(&mut v, 4, slices.len() as u32);
    for (i, (cpu, bytes)) in slices.iter().enumerate() {
        let e = 8 + 20 * i;
        let at = 0x1000 * (i + 1);
        put32_be(&mut v, e, *cpu);
        put32_be(&mut v, e + 8, at as u32);
        put32_be(&mut v, e + 12, bytes.len() as u32);
        v[at..at + bytes.len()].copy_from_slice(bytes);
    }
    v
}

/// SDL3's binary as the dmg has it: x86_64 and arm64 (signed), both with
/// the install name `ident`, and the minimum macOS the real ones declare
/// (arm64 11.0, x86_64 10.13).
fn sdl3_binary(ident: &str) -> Vec<u8> {
    sdl3_binary_min(ident, MinOs::Build(OS_11), MinOs::VersionMin(OS_10_13))
}

/// [`sdl3_binary`] with the minimum macOS of the arm64 and the x86_64 slice.
fn sdl3_binary_min(ident: &str, arm64: MinOs, x86_64: MinOs) -> Vec<u8> {
    fat_of(&[
        (
            CPU_X86_64,
            dylib_slice_min(CPU_X86_64, ident, false, 6, x86_64),
        ),
        (CPU_ARM64, dylib_slice_min(CPU_ARM64, ident, true, 6, arm64)),
    ])
}

/// The `sdl3/` of the Mac artifact: the framework's binary, its headers and
/// resources, and `libSDL3.dylib` as a copy; no link.
fn write_sdl3(sdl3: &Path) {
    let a = sdl3.join("SDL3.framework/Versions/A");
    std::fs::create_dir_all(a.join("Headers")).unwrap();
    std::fs::create_dir_all(a.join("Resources")).unwrap();
    let binary = sdl3_binary(SDL3_INSTALL_NAME);
    std::fs::write(a.join("SDL3"), &binary).unwrap();
    std::fs::write(sdl3.join("libSDL3.dylib"), &binary).unwrap();
    std::fs::write(a.join("Headers/SDL.h"), "/* SDL */\n").unwrap();
    std::fs::write(a.join("Resources/Info.plist"), "<plist/>\n").unwrap();
}

/// The floor of the macOS binaries (BUG-0349): the checker's constant is the
/// version the driver links users' programs for (`--target=<arch>-apple-
/// macosx<floor>`, in every place `native.rs` names one), and the deployment
/// target that the macOS image builds `cirka`, `achc` and the runtime for
/// (`ENV MACOSX_DEPLOYMENT_TARGET` in `docker/Dockerfile.macos`, major.minor).
#[test]
fn the_checkers_macos_floor_is_the_drivers_target() {
    let script = std::fs::read_to_string(root().join("scripts/check-cross-artifacts.py")).unwrap();
    let floor = script
        .lines()
        .find_map(|l| l.strip_prefix("MACOS_FLOOR = \""))
        .and_then(|l| l.strip_suffix('"'))
        .expect("MACOS_FLOOR in the checker");
    let driver = std::fs::read_to_string(root().join("crates/cirka-driver/src/native.rs")).unwrap();
    let versions: Vec<&str> = driver
        .match_indices("-apple-macosx")
        .map(|(at, m)| {
            let rest = &driver[at + m.len()..];
            let end = rest
                .find(|c: char| !(c.is_ascii_digit() || c == '.'))
                .unwrap_or(rest.len());
            &rest[..end]
        })
        .collect();
    assert!(
        versions.len() >= 2,
        "the driver names its macOS target: {versions:?}"
    );
    for v in versions {
        assert_eq!(
            v, floor,
            "the driver's macOS target and the checker's floor"
        );
    }
    let image = std::fs::read_to_string(root().join("docker/Dockerfile.macos")).unwrap();
    let target = image
        .lines()
        .find_map(|l| l.strip_prefix("ENV MACOSX_DEPLOYMENT_TARGET="))
        .expect("ENV MACOSX_DEPLOYMENT_TARGET in docker/Dockerfile.macos");
    assert_eq!(
        Some(target),
        floor.strip_suffix(".0"),
        "docker/Dockerfile.macos's MACOSX_DEPLOYMENT_TARGET and the checker's floor"
    );
}

/// The minimum macOS (BUG-0349): `cirka`, `achc` (each slice) and the
/// runtime's objects may ask for 11.0 or less (`LC_BUILD_VERSION` or
/// `LC_VERSION_MIN_MACOSX`); more, or no declaration, fails and names the
/// file, the slice or the member and the version.
#[test]
fn the_checker_reads_the_minimum_macos_of_the_programs_and_the_runtime() {
    let both = [CPU_X86_64, CPU_ARM64];
    let d = fresh("min-os");
    write_all(
        &d,
        &[
            ("cirka", macho_of("cirka", &both, true, 2, true)),
            (
                "achc",
                macho_of_min("achc", &both, MinOs::VersionMin((10 << 16) | (12 << 8))),
            ),
        ],
    );
    let (code, out) = check("macos", &d, &[]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("cirka: Mach-O fat executable: arm64, x86_64, arm64 signed, minos 11.0"),
        "{out}"
    );
    assert!(
        out.contains("achc: Mach-O fat executable: arm64, x86_64, arm64 signed, minos 10.12"),
        "{out}"
    );
    for (min, why) in [
        (
            MinOs::Build(OS_13),
            "slice asks for macOS 13.0, above the floor 11.0",
        ),
        (
            MinOs::Build(OS_11 | 1),
            "slice asks for macOS 11.0.1, above the floor 11.0",
        ),
        (
            MinOs::Missing,
            "slice has no LC_BUILD_VERSION or LC_VERSION_MIN_MACOSX",
        ),
    ] {
        write_all(&d, &[("cirka", macho_of_min("cirka", &both, min))]);
        let (code, out) = check("macos", &d, &[]);
        assert_eq!(code, 1, "{why}: {out}");
        assert!(
            out.contains("FAIL") && out.contains("cirka: the x86_64 ") && out.contains(why),
            "{why}: {out}"
        );
        assert!(!out.contains("achc: the"), "{out}");
        assert!(!out.contains("Traceback"), "{out}");
    }
    // The runtime's objects.
    write_all(&d, &[("cirka", macho_of("cirka", &both, true, 2, true))]);
    std::fs::create_dir_all(d.join("rt/aarch64-apple-darwin")).unwrap();
    let lib = d.join("rt/aarch64-apple-darwin/libcirka_rt.a");
    std::fs::write(
        &lib,
        darwin_archive(CPU_ARM64, &macho_object(CPU_ARM64, MinOs::Build(OS_11))),
    )
    .unwrap();
    let (code, out) = check("macos", &d, &[]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("2 Mach-O objects for arm64, minos 11.0"),
        "{out}"
    );
    std::fs::write(
        &lib,
        darwin_archive(
            CPU_ARM64,
            &macho_object(CPU_ARM64, MinOs::VersionMin((10 << 16) | (12 << 8))),
        ),
    )
    .unwrap();
    let (code, out) = check("macos", &d, &[]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("minos 10.12 to 11.0"), "{out}");
    for (min, why) in [
        (
            MinOs::Build(OS_13),
            "second.o' asks for macOS 13.0, above the floor 11.0",
        ),
        (
            MinOs::Missing,
            "second.o' has no LC_BUILD_VERSION or LC_VERSION_MIN_MACOSX",
        ),
    ] {
        std::fs::write(
            &lib,
            darwin_archive(CPU_ARM64, &macho_object(CPU_ARM64, min)),
        )
        .unwrap();
        let (code, out) = check("macos", &d, &[]);
        assert_eq!(code, 1, "{why}: {out}");
        assert!(
            out.contains("FAIL") && out.contains("libcirka_rt.a: member '") && out.contains(why),
            "{why}: {out}"
        );
    }
    // The checker's own self-test covers the same cases.
    let r = Command::new("python3")
        .args(["-I", "-B"])
        .arg(root().join("scripts/check-cross-artifacts.py"))
        .arg("--self-test")
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stdout));
}

/// `sdl3/` of the Mac (FEAT-0335): the install name of both slices, the
/// signature of the arm64 one, `libSDL3.dylib` a copy, the headers, and no
/// symbolic link; `macos --runtime` asks for it.
#[test]
fn the_checker_checks_the_sdl3_directory_of_the_mac() {
    let d = fresh("sdl3-mac");
    let sdl3 = d.join("sdl3");
    write_sdl3(&sdl3);
    let (code, out) = check("sdl3", &sdl3, &[]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains(
            "x86_64 + arm64 (arm64 signed), install name @rpath/SDL3.framework/Versions/A/SDL3"
        ),
        "{out}"
    );
    assert!(
        out.contains("a copy of the framework's binary") && out.contains("Headers/SDL.h: present"),
        "{out}"
    );
    let binary = sdl3.join("SDL3.framework/Versions/A/SDL3");
    let lib = sdl3.join("libSDL3.dylib");
    // Another install name (a different SDL3), in either slice.
    let other = "@rpath/SDL3.framework/Versions/B/SDL3";
    for (bad, why) in [
        (
            sdl3_binary(other),
            "the x86_64 slice's install name is '@rpath/SDL3.framework/Versions/B/SDL3'",
        ),
        (
            fat_of(&[
                (
                    CPU_X86_64,
                    dylib_slice(CPU_X86_64, SDL3_INSTALL_NAME, false, 6),
                ),
                (
                    CPU_ARM64,
                    dylib_slice(CPU_ARM64, "@executable_path/SDL3", true, 6),
                ),
            ]),
            "the arm64 slice's install name is '@executable_path/SDL3'",
        ),
        (
            fat_of(&[
                (
                    CPU_X86_64,
                    dylib_slice(CPU_X86_64, SDL3_INSTALL_NAME, false, 6),
                ),
                (
                    CPU_ARM64,
                    dylib_slice(CPU_ARM64, SDL3_INSTALL_NAME, false, 6),
                ),
            ]),
            "the arm64 slice has no code signature",
        ),
        (
            fat_of(&[(
                CPU_ARM64,
                dylib_slice(CPU_ARM64, SDL3_INSTALL_NAME, true, 6),
            )]),
            "expected arm64, x86_64",
        ),
        (
            fat_of(&[
                (
                    CPU_X86_64,
                    dylib_slice(CPU_X86_64, SDL3_INSTALL_NAME, false, 2),
                ),
                (
                    CPU_ARM64,
                    dylib_slice(CPU_ARM64, SDL3_INSTALL_NAME, true, 2),
                ),
            ]),
            "expected 6 (dynamic library)",
        ),
        (vec![0u8; 64], "not a Mach-O file"),
    ] {
        std::fs::write(&binary, &bad).unwrap();
        std::fs::write(&lib, &bad).unwrap();
        let (code, out) = check("sdl3", &sdl3, &[]);
        assert_eq!(code, 1, "{why}: {out}");
        assert!(out.contains("FAIL") && out.contains(why), "{why}: {out}");
        assert!(!out.contains("Traceback"), "{why}: {out}");
    }
    // The library that `-lSDL3` links is the framework's binary, byte for
    // byte: a good library that differs is refused.
    let good = sdl3_binary(SDL3_INSTALL_NAME);
    std::fs::write(&binary, &good).unwrap();
    let mut differs = good.clone();
    *differs.last_mut().unwrap() = 9;
    std::fs::write(&lib, &differs).unwrap();
    let (code, out) = check("sdl3", &sdl3, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("is not a copy of SDL3.framework"), "{out}");
    std::fs::remove_file(&lib).unwrap();
    let (code, out) = check("sdl3", &sdl3, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("libSDL3.dylib: cannot read"), "{out}");
    std::fs::write(&lib, &good).unwrap();
    // The headers are there, and nothing is a link (an upload keeps none).
    let headers = sdl3.join("SDL3.framework/Versions/A/Headers/SDL.h");
    std::fs::remove_file(&headers).unwrap();
    let (code, out) = check("sdl3", &sdl3, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("Headers/SDL.h: missing"), "{out}");
    std::fs::write(&headers, "/* SDL */\n").unwrap();
    std::os::unix::fs::symlink("A", sdl3.join("SDL3.framework/Versions/Current")).unwrap();
    let (code, out) = check("sdl3", &sdl3, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("Versions/Current: is a symbolic link"),
        "{out}"
    );
    std::fs::remove_file(sdl3.join("SDL3.framework/Versions/Current")).unwrap();
    let (code, out) = check("sdl3", &sdl3, &[]);
    assert_eq!(code, 0, "{out}");
    // No sdl3/ at all, and the options of the other modes.
    std::fs::remove_dir_all(&sdl3).unwrap();
    let (code, out) = check("sdl3", &sdl3, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("missing"), "{out}");
    let (code, _) = check("sdl3", &d, &["--runtime"]);
    assert_eq!(code, 2);
    let (code, _) = check("sdl3", &d, &["--tests"]);
    assert_eq!(code, 2);
}

/// The minimum macOS of SDL3 (BUG-0350): the GUI programs load it, so it
/// keeps the floor of 11.0. arm64 11.0 and x86_64 10.13 (the real ones) pass;
/// 12.0 in either slice, or none declared, fails and the line names the
/// slice, the version and the floor.
#[test]
fn the_checker_keeps_sdl3_within_the_macos_floor() {
    let d = fresh("sdl3-minos");
    let sdl3 = d.join("sdl3");
    write_sdl3(&sdl3);
    let binary = sdl3.join("SDL3.framework/Versions/A/SDL3");
    let lib = sdl3.join("libSDL3.dylib");
    let (code, out) = check("sdl3", &sdl3, &[]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("(arm64 signed), install name @rpath/SDL3.framework/Versions/A/SDL3, minos arm64 11.0, x86_64 10.13"),
        "{out}"
    );
    for (arm64, x86_64, why) in [
        (
            MinOs::Build(OS_12),
            MinOs::VersionMin(OS_10_13),
            "the arm64 slice asks for macOS 12.0, above the floor 11.0",
        ),
        (
            MinOs::Build(OS_11),
            MinOs::Build(OS_12),
            "the x86_64 slice asks for macOS 12.0, above the floor 11.0",
        ),
        (
            MinOs::Missing,
            MinOs::VersionMin(OS_10_13),
            "the arm64 slice has no LC_BUILD_VERSION or LC_VERSION_MIN_MACOSX",
        ),
    ] {
        let bad = sdl3_binary_min(SDL3_INSTALL_NAME, arm64, x86_64);
        std::fs::write(&binary, &bad).unwrap();
        std::fs::write(&lib, &bad).unwrap();
        let (code, out) = check("sdl3", &sdl3, &[]);
        assert_eq!(code, 1, "{why}: {out}");
        assert!(out.contains("FAIL") && out.contains(why), "{why}: {out}");
        assert!(!out.contains("Traceback"), "{why}: {out}");
    }
}

/// `macos --runtime` asks for `sdl3/` and checks it; without `--runtime` it
/// is not looked at.
#[test]
fn the_macos_runtime_check_includes_sdl3() {
    let d = fresh("sdl3-runtime");
    let both = [CPU_X86_64, CPU_ARM64];
    write_all(
        &d,
        &[
            ("cirka", macho_of("cirka", &both, true, 2, true)),
            ("achc", macho_of("achc", &both, true, 2, true)),
        ],
    );
    for (triple, cpu) in [
        ("aarch64-apple-darwin", CPU_ARM64),
        ("x86_64-apple-darwin", CPU_X86_64),
    ] {
        std::fs::create_dir_all(d.join(format!("rt/{triple}/debug"))).unwrap();
        let object = macho_object(cpu, MinOs::Build(OS_11));
        for sub in ["", "debug/"] {
            std::fs::write(
                d.join(format!("rt/{triple}/{sub}libcirka_rt.a")),
                darwin_archive(cpu, &object),
            )
            .unwrap();
        }
    }
    let (code, out) = check("macos", &d, &["--runtime"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("sdl3: missing"), "{out}");
    let (code, out) = check("macos", &d, &[]);
    assert_eq!(code, 0, "{out}");
    write_sdl3(&d.join("sdl3"));
    // MoltenVK's moltenvk/ is asked for as well (P4-4f2).
    let (code, out) = check("macos", &d, &["--runtime"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("moltenvk: missing"), "{out}");
    write_moltenvk(&d.join("moltenvk"));
    let (code, out) = check("macos", &d, &["--runtime"]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("sdl3/libSDL3.dylib: Mach-O dynamic library")
            && out.contains("moltenvk/libMoltenVK.dylib: Mach-O dynamic library"),
        "{out}"
    );
    // A different SDL3 in the artifact fails it.
    let bad = sdl3_binary("@rpath/SDL3.framework/Versions/C/SDL3");
    std::fs::write(d.join("sdl3/SDL3.framework/Versions/A/SDL3"), &bad).unwrap();
    std::fs::write(d.join("sdl3/libSDL3.dylib"), &bad).unwrap();
    let (code, out) = check("macos", &d, &["--runtime"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("install name"), "{out}");
    let (code, out) = check("macos", &d, &[]);
    assert_eq!(code, 0, "without --runtime sdl3/ is not looked at: {out}");
}

// ---- MoltenVK for the Mac (P4-4f2) ----

const MOLTENVK_INSTALL_NAME: &str = "@rpath/libMoltenVK.dylib";
const MOLTENVK_LICENSE: &str =
    "                                 Apache License\n  Version 2.0, January 2004\n";

/// MoltenVK's library as the release has it: x86_64 and arm64 dynamic
/// library slices with the install name `ident`, both for macOS 12.0
/// (MoltenVK 1.4.2).
fn moltenvk_binary(ident: &str) -> Vec<u8> {
    moltenvk_binary_min(ident, MinOs::Build(OS_12), MinOs::Build(OS_12))
}

/// [`moltenvk_binary`] with the minimum macOS of the arm64 and the x86_64
/// slice (BUG-0350).
fn moltenvk_binary_min(ident: &str, arm64: MinOs, x86_64: MinOs) -> Vec<u8> {
    fat_of(&[
        (
            CPU_X86_64,
            dylib_slice_min(CPU_X86_64, ident, false, 6, x86_64),
        ),
        (CPU_ARM64, dylib_slice_min(CPU_ARM64, ident, true, 6, arm64)),
    ])
}

/// The `moltenvk/` of the Mac artifact: the library and the license, and
/// nothing else.
fn write_moltenvk(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        dir.join("libMoltenVK.dylib"),
        moltenvk_binary(MOLTENVK_INSTALL_NAME),
    )
    .unwrap();
    std::fs::write(dir.join("LICENSE"), MOLTENVK_LICENSE).unwrap();
}

/// `moltenvk/` of the Mac: both slices are dynamic libraries with the
/// install name @rpath/libMoltenVK.dylib, the license is Apache's, and the
/// directory has no link and no other file. Each failure names its cause.
#[test]
fn the_checker_checks_the_moltenvk_directory_of_the_mac() {
    let d = fresh("moltenvk-mac");
    let dir = d.join("moltenvk");
    write_moltenvk(&dir);
    let (code, out) = check("moltenvk", &dir, &[]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("libMoltenVK.dylib: Mach-O dynamic library, x86_64 + arm64, install name @rpath/libMoltenVK.dylib")
            && out.contains("LICENSE: present, Apache License"),
        "{out}"
    );
    let lib = dir.join("libMoltenVK.dylib");
    let slice =
        |cpu: u32, ident: &str, ftype: u32| dylib_slice(cpu, ident, cpu == CPU_ARM64, ftype);
    for (bad, why) in [
        (
            fat_of(&[(CPU_ARM64, slice(CPU_ARM64, MOLTENVK_INSTALL_NAME, 6))]),
            "architectures arm64, expected arm64, x86_64",
        ),
        (
            fat_of(&[(CPU_X86_64, slice(CPU_X86_64, MOLTENVK_INSTALL_NAME, 6))]),
            "architectures x86_64, expected arm64, x86_64",
        ),
        (
            moltenvk_binary("@rpath/libvulkan.1.dylib"),
            "the x86_64 slice's install name is '@rpath/libvulkan.1.dylib'",
        ),
        (
            fat_of(&[
                (CPU_X86_64, slice(CPU_X86_64, MOLTENVK_INSTALL_NAME, 6)),
                (
                    CPU_ARM64,
                    slice(CPU_ARM64, "/usr/local/lib/libMoltenVK.dylib", 6),
                ),
            ]),
            "the arm64 slice's install name is '/usr/local/lib/libMoltenVK.dylib'",
        ),
        (
            fat_of(&[
                (CPU_X86_64, slice(CPU_X86_64, MOLTENVK_INSTALL_NAME, 2)),
                (CPU_ARM64, slice(CPU_ARM64, MOLTENVK_INSTALL_NAME, 2)),
            ]),
            "expected 6 (dynamic library)",
        ),
        (vec![0u8; 64], "not a Mach-O file"),
    ] {
        std::fs::write(&lib, &bad).unwrap();
        let (code, out) = check("moltenvk", &dir, &[]);
        assert_eq!(code, 1, "{why}: {out}");
        assert!(out.contains("FAIL") && out.contains(why), "{why}: {out}");
        assert!(!out.contains("Traceback"), "{why}: {out}");
    }
    std::fs::write(&lib, moltenvk_binary(MOLTENVK_INSTALL_NAME)).unwrap();
    // The license: missing, and not Apache's.
    let license = dir.join("LICENSE");
    std::fs::write(&license, "MIT License\n").unwrap();
    let (code, out) = check("moltenvk", &dir, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("holds no 'Apache License'"), "{out}");
    std::fs::remove_file(&license).unwrap();
    let (code, out) = check("moltenvk", &dir, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("LICENSE: cannot read"), "{out}");
    std::fs::write(&license, MOLTENVK_LICENSE).unwrap();
    // A symbolic link (an upload keeps none), also in place of a file, and
    // a file or a directory that is not part of the layout.
    std::os::unix::fs::symlink("libMoltenVK.dylib", dir.join("libvulkan.dylib")).unwrap();
    let (code, out) = check("moltenvk", &dir, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("libvulkan.dylib: is a symbolic link"), "{out}");
    std::fs::remove_file(dir.join("libvulkan.dylib")).unwrap();
    std::fs::write(dir.join("MoltenVK_icd.json"), "{}").unwrap();
    let (code, out) = check("moltenvk", &dir, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("MoltenVK_icd.json: is not part of the layout"),
        "{out}"
    );
    std::fs::remove_file(dir.join("MoltenVK_icd.json")).unwrap();
    std::fs::create_dir(dir.join("extra")).unwrap();
    let (code, out) = check("moltenvk", &dir, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("extra: is not part of the layout"), "{out}");
    std::fs::remove_dir(dir.join("extra")).unwrap();
    std::fs::remove_file(&lib).unwrap();
    std::os::unix::fs::symlink("LICENSE", &lib).unwrap();
    let (code, out) = check("moltenvk", &dir, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("libMoltenVK.dylib: is a symbolic link"),
        "{out}"
    );
    std::fs::remove_file(&lib).unwrap();
    std::fs::write(&lib, moltenvk_binary(MOLTENVK_INSTALL_NAME)).unwrap();
    let (code, out) = check("moltenvk", &dir, &[]);
    assert_eq!(code, 0, "{out}");
    // No moltenvk/ at all, and the options of the other modes.
    std::fs::remove_dir_all(&dir).unwrap();
    let (code, out) = check("moltenvk", &dir, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("missing"), "{out}");
    let (code, _) = check("moltenvk", &d, &["--runtime"]);
    assert_eq!(code, 2);
    let (code, _) = check("moltenvk", &d, &["--tests"]);
    assert_eq!(code, 2);
}

/// The minimum macOS of MoltenVK (BUG-0350): programs that use Vulkan through
/// it need MoltenVK 1.4.2's 12.0 (23 5.4), not the 11.0 of the other
/// binaries. 12.0 passes, and the line says so; 13.0 (or 12.0.1) fails and
/// names the version and the floor 12.0; no declared minimum fails.
#[test]
fn the_checker_keeps_moltenvk_within_its_macos_floor() {
    let d = fresh("moltenvk-minos");
    let dir = d.join("moltenvk");
    write_moltenvk(&dir);
    let lib = dir.join("libMoltenVK.dylib");
    let (code, out) = check("moltenvk", &dir, &[]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("install name @rpath/libMoltenVK.dylib, minos 12.0; arm64 signature: SHA-256, 4096-byte pages, 1 page matches\n"),
        "{out}"
    );
    for (arm64, x86_64, why) in [
        (
            MinOs::Build(OS_13),
            MinOs::Build(OS_12),
            "the arm64 slice asks for macOS 13.0, above the floor 12.0",
        ),
        (
            MinOs::Build(OS_12),
            MinOs::Build(OS_13),
            "the x86_64 slice asks for macOS 13.0, above the floor 12.0",
        ),
        (
            MinOs::Build(OS_12 | 1),
            MinOs::Build(OS_12),
            "the arm64 slice asks for macOS 12.0.1, above the floor 12.0",
        ),
        (
            MinOs::Build(OS_12),
            MinOs::Missing,
            "the x86_64 slice has no LC_BUILD_VERSION or LC_VERSION_MIN_MACOSX",
        ),
    ] {
        std::fs::write(
            &lib,
            moltenvk_binary_min(MOLTENVK_INSTALL_NAME, arm64, x86_64),
        )
        .unwrap();
        let (code, out) = check("moltenvk", &dir, &[]);
        assert_eq!(code, 1, "{why}: {out}");
        assert!(
            out.contains("FAIL") && out.contains("libMoltenVK.dylib") && out.contains(why),
            "{why}: {out}"
        );
        assert!(!out.contains("Traceback"), "{why}: {out}");
    }
    // Below the floor is fine (a MoltenVK built for 11.0 still runs).
    std::fs::write(
        &lib,
        moltenvk_binary_min(
            MOLTENVK_INSTALL_NAME,
            MinOs::Build(OS_11),
            MinOs::VersionMin(OS_10_13),
        ),
    )
    .unwrap();
    let (code, out) = check("moltenvk", &dir, &[]);
    assert_eq!(code, 0, "{out}");
}

// ---- the macOS SDK of the build image (FEAT-0354, D5) ----

/// The value of `key` in the table `[open-sdk.macos-universal]` of
/// `dist/pins.toml`, as the text after `key = ` with the quotes taken off.
fn open_sdk_pin(key: &str) -> String {
    let pins = read("dist/pins.toml");
    let section = pins
        .split("\n[")
        .find(|t| t.starts_with("open-sdk.macos-universal]"))
        .expect("dist/pins.toml has [open-sdk.macos-universal]");
    section
        .lines()
        .find_map(|l| l.strip_prefix(&format!("{key} = ")))
        .unwrap_or_else(|| panic!("`{key}` is missing in [open-sdk.macos-universal]"))
        .trim()
        .trim_matches('"')
        .to_string()
}

/// `ARG MACOS_SDK` chooses the macOS SDK: `bundled` (the default, which
/// leaves the base image's SDK as it is) or `open` (the Open SDK of the pin,
/// which takes the base image's SDK out and stops the build if another is
/// left). The pin is not written in the Dockerfile, and the base image is
/// the one it always was (another project of the owner uses the same pin).
#[test]
fn the_macos_image_chooses_its_sdk_by_an_argument_and_has_two_modes() {
    let text = read("docker/Dockerfile.macos");
    let st = stages(&text);
    let names: Vec<&str> = st.iter().map(|(_, n)| n.as_str()).collect();
    let at = |want: &str| {
        text.find(want)
            .unwrap_or_else(|| panic!("Dockerfile.macos lacks {want:?}"))
    };
    // The base image is the one of veil-proxy, unchanged.
    assert_eq!(
        st[0].0,
        "messense/cargo-zigbuild:latest@sha256:eb5578cfc06e070a09deb7b5852474bd128a4e561f9f123261b5ed2405e478b1"
    );
    // The SDK is chosen once, in the stage `sdk`; the cache stage and the
    // builds start from it, so that none of them reads the other SDK.
    assert_eq!(
        &names[..4],
        ["tool-builder", "open-sdk", "sdk", "cacher"],
        "{names:?}"
    );
    assert_eq!(st[1].0, "ubuntu:24.04");
    assert_eq!(st[2].0, "tool-builder");
    assert_eq!(st[3].0, "sdk");
    assert_eq!(
        st[names.iter().position(|n| *n == "builder").unwrap()].0,
        "sdk"
    );
    // The default keeps today's builds; the three stages that use the
    // argument declare it.
    assert_eq!(
        text.matches("ARG MACOS_SDK=bundled\n").count(),
        3,
        "open-sdk, sdk, builder"
    );
    assert!(!text.contains("ARG MACOS_SDK=open"));
    // The pin's values are passed in, not written here: the arguments are
    // empty, and neither the URL nor the digest of the pin is in the file.
    for arg in ["OPEN_SDK_URL", "OPEN_SDK_SIZE", "OPEN_SDK_SHA256"] {
        assert!(
            text.contains(&format!("ARG {arg}=\n")),
            "{arg} has a default"
        );
    }
    assert!(!text.contains(&open_sdk_pin("sha256")));
    assert!(!text.contains(&open_sdk_pin("url")));
    assert!(!text.contains(&open_sdk_pin("size")));
    // `open` without the pin stops.
    assert!(text.contains(
        "test -n \"${OPEN_SDK_URL}\" && test -n \"${OPEN_SDK_SIZE}\" && test -n \"${OPEN_SDK_SHA256}\""
    ));
    // The fetch: the size and the SHA-256 are checked before anything is
    // unpacked, and a mismatch stops the build.
    let stage = &text[at("FROM ubuntu:24.04 AS open-sdk")..at("FROM tool-builder AS sdk")];
    assert!(
        stage.contains("if [ \"${MACOS_SDK}\" = open ]; then"),
        "fetches only for open"
    );
    let fetch = stage
        .find("curl --proto '=https' --tlsv1.2 -fsSL -o \"$tarball\" \"${OPEN_SDK_URL}\"")
        .unwrap();
    let size = stage.find("test \"$size\" = \"${OPEN_SDK_SIZE}\"").unwrap();
    let sum = stage
        .find("echo \"${OPEN_SDK_SHA256}  $tarball\" | sha256sum -c -")
        .unwrap();
    let unpack = stage.find("tar -xJf \"$tarball\"").unwrap();
    let manifest = stage.find("> /open-sdk/tree.sha256").unwrap();
    assert!(fetch < size && size < sum && sum < unpack && unpack < manifest);
    assert!(stage.contains("does not match the pin"));
    // The stage `sdk`: three modes of the argument.
    let sdk = &text[at("FROM tool-builder AS sdk")..at("FROM sdk AS cacher")];
    for want in [
        "bundled) echo \"macOS SDK: the base image's, as it is\" ;;",
        "open) \\",
        "*) echo \"MACOS_SDK must be bundled or open, not '${MACOS_SDK}'\" >&2; exit 1 ;;",
    ] {
        assert!(sdk.contains(want), "stage sdk lacks {want:?}");
    }
    let bundled = sdk.find("bundled) echo").unwrap();
    let open = sdk.find("open) \\").unwrap();
    // `bundled` changes nothing: no `rm` before the `open` arm.
    assert!(
        !sdk[..open].contains("rm -rf"),
        "the bundled mode removes nothing"
    );
    assert!(bundled < open);
    // `open`: it needs SDKROOT, takes every MacOSX*.sdk out, puts the Open SDK
    // in the base image's place (so that SDKROOT, which cargo-zigbuild reads,
    // stays right), and fails if another SDK or a different tree is left.
    let arm = &sdk[open..];
    let steps = [
        "test -n \"${SDKROOT:-}\" && test -d \"${SDKROOT}\"",
        "find / -xdev -name 'MacOSX*.sdk' -not -path '/open-sdk-in/*' -prune -exec rm -rf {} +",
        "rm -rf \"${SDKROOT}\" \"$base\"",
        "mv /open-sdk-in/tree \"${SDKROOT}\"",
        "another macOS SDK is still on the disk",
        "another MacOSX*.sdk is still on the disk",
        "sha256sum --quiet -c /etc/cirka-open-sdk.sha256",
    ];
    let mut last = 0;
    for step in steps {
        let i = arm
            .find(step)
            .unwrap_or_else(|| panic!("the open arm lacks {step:?}"));
        assert!(i >= last, "{step:?} is out of order");
        last = i;
    }
    assert!(
        arm.contains("find / -xdev -path '*/usr/lib/libSystem.B.tbd' -not -path \"${SDKROOT}/*\"")
    );
    // No ENV sets another SDK path: nothing could still point at the base's.
    assert!(
        !text
            .lines()
            .any(|l| l.trim_start().starts_with("ENV SDKROOT"))
    );
    // The builds check the tree again before they read it: the builder, and
    // the layout check of SDL3's headers (which reads libc's headers).
    assert_eq!(
        text.matches("sha256sum --quiet -c /etc/cirka-open-sdk.sha256")
            .count(),
        3
    );
    let builder = &text[at("FROM sdk AS builder")..];
    assert!(builder.contains("ARG MACOS_SDK=bundled"));
    assert!(builder.contains("MACOS_SDK=open: layout_check.c would read $sdk"));
    // The builds read SDKROOT, as before.
    assert!(builder.contains("sdk=\"${SDKROOT:-}\""));
    // The cache stage and the builder run from the stage `sdk`, so there
    // is no other `FROM tool-builder`.
    assert_eq!(text.matches("FROM tool-builder AS").count(), 1);
}

/// `build-cross.sh macos` builds with the Open SDK by default: it reads the pin
/// in `dist/pins.toml` and passes it, with `MACOS_SDK=open` (`--sdk open` says
/// the same); `--sdk bundled` is the base image's SDK, with `MACOS_SDK=bundled`
/// and no pin; the other systems and values are refused before docker is
/// called.
#[test]
fn build_cross_passes_the_sdk_argument_and_the_pin() {
    let url = open_sdk_pin("url");
    let size = open_sdk_pin("size");
    let sha = open_sdk_pin("sha256");
    assert!(url.starts_with("https://") && size.bytes().all(|b| b.is_ascii_digit()));
    assert_eq!(sha.len(), 64);
    for args in [
        &["macos"][..],
        &["macos", "--runtime"],
        &["macos", "--sdk", "open"],
        &["macos", "--sdk=open", "--runtime"],
        &["--sdk", "open", "macos"],
    ] {
        let tmp = fresh("sdk-open");
        let out = tmp.join("out");
        let mut a: Vec<&str> = args.to_vec();
        a.extend(["--out", out.to_str().unwrap()]);
        let run = build_cross("script-sdk-open", &a, false);
        assert_eq!(run.code, 0, "{args:?}: {}", run.stderr);
        let build = &run.calls[0];
        for want in [
            "--build-arg MACOS_SDK=open".to_string(),
            format!("--build-arg OPEN_SDK_URL={url}"),
            format!("--build-arg OPEN_SDK_SIZE={size}"),
            format!("--build-arg OPEN_SDK_SHA256={sha}"),
            "-f docker/Dockerfile.macos".to_string(),
            "--target artifact".to_string(),
        ] {
            assert!(build.contains(&want), "{args:?}: {build}");
        }
        assert!(out.join("cirka").is_file() && out.join("achc").is_file());
    }
    // `--sdk bundled`: the base image's SDK, with the argument spelled out and
    // no pin.
    for args in [
        &["macos", "--sdk", "bundled"][..],
        &["macos", "--sdk=bundled", "--runtime"],
    ] {
        let tmp = fresh("sdk-bundled");
        let out = tmp.join("out");
        let mut a: Vec<&str> = args.to_vec();
        a.extend(["--out", out.to_str().unwrap()]);
        let run = build_cross("script-sdk-bundled", &a, false);
        assert_eq!(run.code, 0, "{args:?}: {}", run.stderr);
        let build = &run.calls[0];
        assert!(build.contains("--build-arg MACOS_SDK=bundled"), "{build}");
        assert!(!build.contains("OPEN_SDK"), "{build}");
    }
    // Windows has no `--sdk`; a wrong value is an error; docker is not called.
    for (args, why) in [
        (&["windows", "--sdk", "open"][..], "--sdk is for macos only"),
        (&["windows", "--sdk=bundled"], "--sdk is for macos only"),
        (&["macos", "--sdk", "apple"], "--sdk is open or bundled"),
        (&["macos", "--sdk="], "--sdk is open or bundled"),
        (&["macos", "--sdk"], "usage"),
    ] {
        let run = build_cross("script-sdk-bad", args, false);
        assert_eq!(run.code, 2, "{args:?}: {}", run.stderr);
        assert!(run.calls.is_empty(), "{args:?}: {:?}", run.calls);
        assert!(run.stderr.contains(why), "{args:?}: {}", run.stderr);
    }
    // The script reads the pin's table by its name.
    let script = read("scripts/build-cross.sh");
    assert!(script.contains("[open-sdk.macos-universal]"));
    assert!(script.contains("dist/pins.toml"));
}

/// `ci-cross: macos-bundled-sdk` is the macOS build with the runtime and the
/// base image's SDK (`--sdk bundled`), for comparison, beside `macos-runtime`
/// (not instead of it), with an artifact name of its own; `all` does not
/// include it, the check step is the same as the one of `macos-runtime`, and
/// the old value `macos-open-sdk` is unknown (the Open SDK is the default).
#[test]
fn ci_cross_macos_bundled_sdk_builds_with_the_base_sdk_beside_macos_runtime() {
    let p = plan("ci-cross: macos-bundled-sdk\nci-shards: none", "ci/run").unwrap();
    assert_eq!(p["cross"], "macos-bundled-sdk");
    assert_eq!(matrix_names(&p["cross_matrix"], "os"), ["macos"]);
    assert_eq!(matrix_names(&p["cross_matrix"], "runtime"), ["1"]);
    assert_eq!(matrix_names(&p["cross_matrix"], "tests"), ["0"]);
    assert_eq!(matrix_names(&p["cross_matrix"], "sdk"), ["bundled"]);
    assert!(
        p["cross_matrix"].contains("\"timeout\":120"),
        "{}",
        p["cross_matrix"]
    );
    // Both builds of the commit: two entries, one with the base image's SDK.
    // Neither replaces the other (`macos-runtime` and `macos` replace `macos`).
    let p = plan(
        "ci-cross: macos-runtime, macos-bundled-sdk\nci-shards: none",
        "ci/run",
    )
    .unwrap();
    assert_eq!(p["cross"], "macos-runtime,macos-bundled-sdk");
    assert_eq!(matrix_names(&p["cross_matrix"], "os"), ["macos", "macos"]);
    assert_eq!(matrix_names(&p["cross_matrix"], "runtime"), ["1", "1"]);
    assert_eq!(matrix_names(&p["cross_matrix"], "sdk"), ["", "bundled"]);
    let p = plan(
        "ci-cross: macos, macos-bundled-sdk\nci-shards: none",
        "ci/run",
    )
    .unwrap();
    assert_eq!(matrix_names(&p["cross_matrix"], "os"), ["macos", "macos"]);
    assert_eq!(matrix_names(&p["cross_matrix"], "runtime"), ["0", "1"]);
    assert_eq!(matrix_names(&p["cross_matrix"], "sdk"), ["", "bundled"]);
    // `all` and the other values leave the SDK to the script's default (open).
    let p = plan("ci-cross: all", "ci/run").unwrap();
    assert_eq!(p["cross"], "windows,macos");
    assert_eq!(matrix_names(&p["cross_matrix"], "sdk"), ["", ""]);
    let p = plan("ci-cross: macos-runtime", "ci/run").unwrap();
    assert_eq!(matrix_names(&p["cross_matrix"], "sdk"), [""]);
    // A repeated name is one build; the unknown-value message lists it.
    let p = plan(
        "ci-cross: macos-bundled-sdk, macos-bundled-sdk\nci-shards: none",
        "ci/run",
    )
    .unwrap();
    assert_eq!(p["cross"], "macos-bundled-sdk");
    let e = plan("ci-cross: macos-bundled", "ci/run").unwrap_err();
    assert!(e.contains("macos-bundled-sdk"), "{e}");
    // The old value is no longer one, with no alias, and the message lists
    // the known ones.
    for old in ["macos-open-sdk", "macos-runtime, macos-open-sdk"] {
        let e = plan(&format!("ci-cross: {old}\nci-shards: none"), "ci/run").unwrap_err();
        assert!(e.contains("unknown ci-cross: macos-open-sdk"), "{e}");
        assert!(e.contains("macos-bundled-sdk"), "{e}");
    }
    // The workflow passes the choice to the build whenever it is not empty,
    // names the artifacts apart and runs the very checks of `macos-runtime`
    // on the files.
    let ci = read(".github/workflows/ci.yml");
    assert!(ci.contains("CROSS_SDK: ${{ matrix.sdk }}"));
    assert!(ci.contains("if [ -n \"$CROSS_SDK\" ]; then flags+=(--sdk \"$CROSS_SDK\"); fi"));
    assert!(ci.contains(
        "name: cross-${{ matrix.os }}${{ matrix.sdk == 'bundled' && '-bundled-sdk' || '' }}\n"
    ));
    assert!(ci.contains(
        "name: cross-logs-${{ matrix.os }}${{ matrix.sdk == 'bundled' && '-bundled-sdk' || '' }}\n"
    ));
    assert!(ci.contains("${{ matrix.sdk == 'bundled' && ', bundled SDK' || '' }}"));
    let check = {
        let from = ci.find("- name: Check the files").unwrap();
        &ci[from..from + ci[from..].find("- name: Summary").unwrap()]
    };
    assert!(
        !check.contains("SDK"),
        "the checks do not depend on the SDK:\n{check}"
    );
    assert!(check.contains("CROSS_RUNTIME"));
    assert!(ci.contains("macos-bundled-sdk"));
    assert!(!ci.contains("macos-open-sdk"));
}

/// The Mac image fetches MoltenVK's release tar with its size and SHA-256
/// pinned, stops at a mismatch before it unpacks, takes out only the library
/// and the license by their real paths, has the layout checked, and the
/// artifact carries `/moltenvk` beside `/sdl3`.
#[test]
fn the_macos_image_checks_and_unpacks_the_moltenvk_tar() {
    let text = read("docker/Dockerfile.macos");
    let arg = |name: &str| -> String {
        text.lines()
            .find_map(|l| l.strip_prefix(&format!("ARG {name}=")))
            .unwrap_or_else(|| panic!("no ARG {name}"))
            .to_string()
    };
    assert_eq!(arg("MOLTENVK_VERSION"), "1.4.2");
    assert_eq!(arg("MOLTENVK_TAR_BYTES"), "59563008");
    assert_eq!(
        arg("MOLTENVK_TAR_SHA256"),
        "f95765a6229cb7b915990a2890ce12ebe36a730b021545d3d52ae69ce4c4024e"
    );
    let st = stages(&text);
    let names: Vec<&str> = st.iter().map(|(_, n)| n.as_str()).collect();
    let (image, _) = &st[names.iter().position(|n| *n == "moltenvk").unwrap()];
    assert_eq!(image, "ubuntu:24.04");
    let at = |want: &str| {
        text.find(want)
            .unwrap_or_else(|| panic!("Dockerfile.macos lacks {want:?}"))
    };
    let fetch = at("releases/download/v${MOLTENVK_VERSION}/MoltenVK-macos.tar");
    let size = at("test \"$size\" = \"${MOLTENVK_TAR_BYTES}\"");
    let sum = at("echo \"${MOLTENVK_TAR_SHA256}  $tarball\" | sha256sum -c -");
    let unpack = at("tar -xf \"$tarball\" --no-same-owner -C /tmp/mvk");
    let lib = at("cp \"$lib\" /moltenvk/libMoltenVK.dylib");
    let license = at("cp \"$lic\" /moltenvk/LICENSE");
    let check = at("python3 -I /check/check-cross-artifacts.py moltenvk /moltenvk");
    assert!(fetch < size && size < sum && sum < unpack);
    assert!(unpack < lib && lib < license && license < check);
    assert!(text.contains("does not match the pin in this file"));
    // Only the two members, by their real paths (the tar's `dylib` link is
    // not followed), and only real files are laid out.
    assert!(
        text.contains("MoltenVK/MoltenVK/dynamic/dylib/macOS/libMoltenVK.dylib MoltenVK/LICENSE;")
    );
    assert!(!text.contains("ln -s /moltenvk/"));
    assert!(!text.contains("MoltenVK_icd.json /moltenvk"));
    // The stage only works when the runtime is asked for, and it comes
    // before the toolchain stage that copies it.
    let stage = &text[at("FROM ubuntu:24.04 AS moltenvk")..at("FROM sdk AS builder")];
    assert!(stage.contains("if [ \"${BUILD_RUNTIME}\" = 1 ]; then"));
    for want in [
        "COPY --from=moltenvk /moltenvk /moltenvk-in",
        "cp -R /moltenvk-in /out/moltenvk",
    ] {
        assert!(text.contains(want), "Dockerfile.macos lacks {want:?}");
    }
    assert!(at("cp -R /sdl3-in /out/sdl3") < at("cp -R /moltenvk-in /out/moltenvk"));
    // The install name the checker expects is the one the design writes,
    // and the script says the version the Dockerfile pins.
    let checker = read("scripts/check-cross-artifacts.py");
    assert!(checker.contains(&format!(
        "MOLTENVK_INSTALL_NAME = \"{MOLTENVK_INSTALL_NAME}\""
    )));
    assert!(text.contains(MOLTENVK_INSTALL_NAME), "the comment names it");
    assert!(read("scripts/mac-gui-smoke.sh").contains("MoltenVK 1.4.2 from the artifact"));
    // The third-party binaries are in the artifact only, with their licenses
    // named, never in the repository.
    assert!(text.contains("SDL3 (zlib license) and MoltenVK"));
    assert!(text.contains("(Apache-2.0)"));
}

/// The Mac image fetches SDL3's dmg with its size and SHA-256 pinned, stops
/// at a mismatch before it unpacks, unpacks with 7-Zip 23 or later in its own
/// stage, lays out the files with no link, has the install name checked, and
/// compiles layout_check.c for both Mac targets.
#[test]
fn the_macos_image_checks_and_unpacks_the_sdl3_dmg() {
    let text = read("docker/Dockerfile.macos");
    let arg = |name: &str| -> String {
        text.lines()
            .find_map(|l| l.strip_prefix(&format!("ARG {name}=")))
            .unwrap_or_else(|| panic!("no ARG {name}"))
            .to_string()
    };
    assert_eq!(arg("SDL3_VERSION"), "3.2.30");
    assert_eq!(arg("SDL3_DMG_BYTES"), "37513597");
    assert_eq!(
        arg("SDL3_DMG_SHA256"),
        "ec6441cf284a917f7034484e2d41230aae9299f5303cfb3a3affaa83b5fe2fcc"
    );
    // The same release as the Windows package.
    assert_eq!(
        read("docker/Dockerfile.windows")
            .lines()
            .find_map(|l| l.strip_prefix("ARG SDL3_VERSION=")),
        Some("3.2.30")
    );
    let st = stages(&text);
    let names: Vec<&str> = st.iter().map(|(_, n)| n.as_str()).collect();
    let (image, _) = &st[names.iter().position(|n| *n == "sdl3").unwrap()];
    assert_eq!(image, "ubuntu:24.04", "7-Zip 23 needs Ubuntu 24.04");
    let at = |want: &str| {
        text.find(want)
            .unwrap_or_else(|| panic!("Dockerfile.macos lacks {want:?}"))
    };
    let fetch = at("releases/download/release-${SDL3_VERSION}/SDL3-${SDL3_VERSION}.dmg");
    let size = at("test \"$size\" = \"${SDL3_DMG_BYTES}\"");
    let sum = at("echo \"${SDL3_DMG_SHA256}  $dmg\" | sha256sum -c -");
    let seven = at("test \"${ver%%.*}\" -ge 23");
    let unpack = at("\"$z\" x -y -o/tmp/dmg \"$dmg\"");
    let copy =
        at("cp -RL \"$a/SDL3\" \"$a/Headers\" \"$a/Resources\" /sdl3/SDL3.framework/Versions/A/");
    let lib = at("cp \"$a/SDL3\" /sdl3/libSDL3.dylib");
    let check = at("python3 -I /check/check-cross-artifacts.py sdl3 /sdl3");
    assert!(fetch < size && size < sum && sum < seven && seven < unpack);
    assert!(unpack < copy && copy < lib && lib < check);
    assert!(text.contains("does not match the pin in this file"));
    assert!(
        text.contains(
            "apt-get install -y --no-install-recommends ca-certificates curl 7zip python3"
        )
    );
    assert!(!text.contains("p7zip-full"));
    // Nothing is built from source, and only real files are laid out.
    assert!(!text.contains("cmake") && !text.contains("git clone"));
    assert!(!text.contains("ln -s /sdl3/"));
    assert!(text.contains("COPY --from=sdl3 /sdl3 /sdl3-in"));
    // The stage only works when the runtime is asked for.
    let stage = &text[at("FROM ubuntu:24.04 AS sdl3")..at("FROM ubuntu:24.04 AS moltenvk")];
    assert!(stage.contains("if [ \"${BUILD_RUNTIME}\" = 1 ]; then"));
    // The layout check, for both targets, with the framework's headers
    // reached as <SDL3/SDL.h>, and the files copied into the artifact.
    for want in [
        "for t in aarch64-apple-darwin x86_64-apple-darwin; do",
        "clang --target=\"$t\" -isysroot \"$sdk\" -x c -fsyntax-only -I/sdl3-inc",
        "lib/cirkalang/gui/sdl/layout_check.c; \\",
        "ln -s /sdl3-in/SDL3.framework/Versions/A/Headers /sdl3-inc/SDL3",
        "cp -R /sdl3-in /out/sdl3",
    ] {
        assert!(text.contains(want), "Dockerfile.macos lacks {want:?}");
    }
    // The install name the checker expects is the one the design writes.
    let checker = read("scripts/check-cross-artifacts.py");
    assert!(checker.contains(&format!("SDL3_INSTALL_NAME = \"{SDL3_INSTALL_NAME}\"")));
    assert!(text.contains(SDL3_INSTALL_NAME), "the comment names it");
    assert!(checker.contains("a different SDL3") || text.contains("a different SDL3 fails"));
}

/// `tests-win/gui` of the SDL3 samples (FEAT-0335): the three programs,
/// each importing SDL3.dll and vulkan-1.dll, and SDL3.dll beside them.
fn write_gui_samples(tests: &Path) {
    let gui = tests.join("gui");
    std::fs::create_dir_all(&gui).unwrap();
    let exe = pe(0x8664, 3, &["KERNEL32.dll", "SDL3.dll", "vulkan-1.dll"]);
    for name in ["gui_triangle", "gui_input_echo"] {
        std::fs::write(gui.join(format!("{name}.exe")), exe.as_slice()).unwrap();
    }
    // The tone only opens audio: SDL3.dll is all it needs.
    let tone = pe(0x8664, 3, &["KERNEL32.dll", "SDL3.dll"]);
    std::fs::write(gui.join("gui_audio_tone.exe"), tone).unwrap();
    // The games' programs (FEAT-0338, FEAT-0339, FEAT-0340, FEAT-0341,
    // FEAT-0342, FEAT-0343, FEAT-0344) import both, like the triangle.
    std::fs::write(gui.join("solitaire_sdl.exe"), exe.as_slice()).unwrap();
    std::fs::write(gui.join("chess_sdl.exe"), exe.as_slice()).unwrap();
    std::fs::write(gui.join("shooter_sdl.exe"), exe.as_slice()).unwrap();
    std::fs::write(gui.join("dungeon_sdl.exe"), exe.as_slice()).unwrap();
    std::fs::write(gui.join("bullet_hell_sdl.exe"), exe.as_slice()).unwrap();
    std::fs::write(gui.join("platformer_sdl.exe"), exe.as_slice()).unwrap();
    std::fs::write(gui.join("mahjong_sdl.exe"), exe.as_slice()).unwrap();
    std::fs::write(gui.join("SDL3.dll"), pe(0x8664, 2, &["KERNEL32.dll"])).unwrap();
    write_cui_exes(tests);
}

/// The CUI apps of the games (FEAT-0338): `bin/<game>_cui.exe` (release
/// runtime) and `bin/<game>_cui-debug.exe`, each a console PE with no import
/// but KERNEL32.
fn write_cui_exes(tests: &Path) {
    std::fs::create_dir_all(tests.join("bin")).unwrap();
    for game in [
        "solitaire",
        "chess",
        "dungeon",
        "mahjong",
        "shooter",
        "bullet-hell",
        "platformer",
    ] {
        for exe in [format!("{game}_cui.exe"), format!("{game}_cui-debug.exe")] {
            std::fs::write(
                tests.join("bin").join(exe),
                pe(0x8664, 3, &["KERNEL32.dll"]),
            )
            .unwrap();
        }
    }
}

/// `--tests`: the manifest of tests-win names files that exist, and each
/// .exe under tests-win/bin is an x86-64 console PE without the C runtime
/// DLLs, the debug CRTs among them (ADR-284).
#[test]
fn the_checker_checks_the_windows_test_binaries() {
    let d = fresh("tests-win");
    let good = pe(0x8664, 3, &["KERNEL32.dll", "bcrypt.dll"]);
    write_all(
        &d,
        &[("cirka.exe", good.clone()), ("achc.exe", good.clone())],
    );
    let t = d.join("tests-win");
    for sub in ["bin", "expected", "stdin"] {
        std::fs::create_dir_all(t.join(sub)).unwrap();
    }
    std::fs::write(t.join("bin/v001_fib.exe"), &good).unwrap();
    std::fs::write(t.join("bin/runtime-cirka_rt.exe"), &good).unwrap();
    std::fs::write(t.join("expected/v001_fib.stdout"), "55\n").unwrap();
    let manifest = "# name\texecutable\tstdout\texitcode\tstdin\targs\n\
                    v001_fib\tbin/v001_fib.exe\texpected/v001_fib.stdout\t0\t-\t-\n\
                    runtime-cirka_rt\tbin/runtime-cirka_rt.exe\t-\t0\t-\t--test-threads=1\n";
    std::fs::write(t.join("manifest.tsv"), manifest).unwrap();
    write_gui_samples(&t);
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("2 entries"), "{out}");
    assert!(
        out.contains("v001_fib.exe") && out.contains("runtime-cirka_rt.exe"),
        "{out}"
    );
    // Without `--tests` the directory is not looked at.
    std::fs::write(t.join("bin/bad.exe"), b"MZ").unwrap();
    let (code, out) = check("windows", &d, &[]);
    assert_eq!(code, 0, "{out}");
    for (dll, why) in [
        ("VCRUNTIME140.dll", "VCRUNTIME140.dll"),
        ("MSVCP140.dll", "MSVCP140.dll"),
        ("VCRUNTIME140D.dll", "VCRUNTIME140D.dll"),
        ("ucrtbased.dll", "ucrtbased.dll"),
    ] {
        std::fs::write(t.join("bin/bad.exe"), pe(0x8664, 3, &["KERNEL32.dll", dll])).unwrap();
        let (code, out) = check("windows", &d, &["--tests"]);
        assert_eq!(code, 1, "{why}: {out}");
        assert!(out.contains("FAIL") && out.contains(why), "{why}: {out}");
    }
    std::fs::write(t.join("bin/bad.exe"), pe(0x8664, 2, &["KERNEL32.dll"])).unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("subsystem 2"), "{out}");
    std::fs::remove_file(t.join("bin/bad.exe")).unwrap();
    // A manifest line that names a missing file, or has the wrong shape.
    std::fs::write(
        t.join("manifest.tsv"),
        format!("{manifest}v001_io\tbin/v001_io.exe\texpected/v001_io.stdout\t0\tstdin/v001_io.stdin\t-\nshort\tline\n"),
    )
    .unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("bin/v001_io.exe is missing"), "{out}");
    assert!(out.contains("stdin/v001_io.stdin is missing"), "{out}");
    assert!(out.contains("2 columns, expected 6"), "{out}");
    // No tests-win at all, and `--tests` for macOS.
    std::fs::remove_dir_all(&t).unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("no manifest"), "{out}");
    let (code, _) = check("macos", &d, &["--tests"]);
    assert_eq!(code, 2);
}

/// One import of a fake PE: a function by name, or by ordinal.
enum Imp<'a> {
    Name(&'a str),
    Ordinal(u16),
}

/// Like `pe`, with the functions each DLL imports: for each `(dll, imports)`
/// a descriptor whose lookup table (OriginalFirstThunk) holds 64-bit thunks,
/// a hint/name entry for a name and the high bit for an ordinal.
fn pe_funcs(machine: u16, subsystem: u16, dlls: &[(&str, Vec<Imp>)]) -> Vec<u8> {
    let pe_off = 0x40;
    let optsize = 112 + 16 * 8;
    let mut h = vec![0u8; 0x200];
    h[0..2].copy_from_slice(b"MZ");
    put32(&mut h, 0x3C, pe_off as u32);
    h[pe_off..pe_off + 4].copy_from_slice(b"PE\0\0");
    put16(&mut h, pe_off + 4, machine);
    put16(&mut h, pe_off + 6, 1);
    put16(&mut h, pe_off + 20, optsize as u16);
    let opt = pe_off + 24;
    put16(&mut h, opt, 0x20B);
    put16(&mut h, opt + 68, subsystem);
    let mut idata = vec![0u8; 20 * (dlls.len() + 1)];
    for (i, (dll, imports)) in dlls.iter().enumerate() {
        let name_at = idata.len();
        idata.extend_from_slice(dll.as_bytes());
        idata.push(0);
        while !idata.len().is_multiple_of(8) {
            idata.push(0);
        }
        let table = idata.len();
        idata.extend(vec![0u8; 8 * (imports.len() + 1)]);
        for (j, imp) in imports.iter().enumerate() {
            let thunk: u64 = match imp {
                Imp::Ordinal(n) => (1 << 63) | u64::from(*n),
                Imp::Name(n) => {
                    while !idata.len().is_multiple_of(2) {
                        idata.push(0);
                    }
                    let at = idata.len();
                    idata.extend_from_slice(&[0, 0]);
                    idata.extend_from_slice(n.as_bytes());
                    idata.push(0);
                    0x1000 + at as u64
                }
            };
            idata[table + 8 * j..table + 8 * j + 8].copy_from_slice(&thunk.to_le_bytes());
        }
        put32(&mut idata, 20 * i, 0x1000 + table as u32);
        put32(&mut idata, 20 * i + 12, 0x1000 + name_at as u32);
        put32(&mut idata, 20 * i + 16, 0x1000 + table as u32);
    }
    let dirs = opt + 112;
    put32(&mut h, dirs + 8, 0x1000);
    put32(&mut h, dirs + 12, (20 * (dlls.len() + 1)) as u32);
    let sec = opt + optsize;
    h[sec..sec + 8].copy_from_slice(b".idata\0\0");
    put32(&mut h, sec + 8, idata.len() as u32);
    put32(&mut h, sec + 12, 0x1000);
    put32(&mut h, sec + 16, idata.len() as u32);
    put32(&mut h, sec + 20, 0x200);
    h.extend(idata);
    h
}

/// The functions a sample imports from vulkan-1.dll are ones the Windows
/// loader exports: core names (no extension suffix) and the ten of
/// VK_KHR_surface and VK_KHR_swapchain. An extension function (it is reached
/// through vkGetInstanceProcAddr) and an ordinal fail, each with the sample
/// and the name; the line says how many there are.
#[test]
fn the_checker_reads_the_vulkan_imports_of_the_gui_samples() {
    let d = fresh("tests-win-vulkan-imports");
    let good = pe(0x8664, 3, &["KERNEL32.dll", "bcrypt.dll"]);
    write_all(
        &d,
        &[("cirka.exe", good.clone()), ("achc.exe", good.clone())],
    );
    let t = d.join("tests-win");
    std::fs::create_dir_all(t.join("bin")).unwrap();
    std::fs::write(t.join("bin/v001_fib.exe"), &good).unwrap();
    std::fs::write(t.join("expected_fib"), "55\n").unwrap();
    std::fs::write(
        t.join("manifest.tsv"),
        "v001_fib\tbin/v001_fib.exe\texpected_fib\t0\t-\t-\n",
    )
    .unwrap();
    write_gui_samples(&t);
    let gui = t.join("gui");
    let sample = |vulkan: Vec<Imp>| {
        pe_funcs(
            0x8664,
            3,
            &[
                ("KERNEL32.dll", vec![Imp::Name("ExitProcess")]),
                ("SDL3.dll", vec![Imp::Name("SDL_Init")]),
                ("vulkan-1.dll", vulkan),
            ],
        )
    };
    let allowed = vec![
        Imp::Name("vkCreateInstance"),
        Imp::Name("vkCmdDraw"),
        Imp::Name("vkGetDeviceQueue"),
        Imp::Name("vkDestroySurfaceKHR"),
        Imp::Name("vkGetPhysicalDeviceSurfaceSupportKHR"),
        Imp::Name("vkGetPhysicalDeviceSurfaceCapabilitiesKHR"),
        Imp::Name("vkGetPhysicalDeviceSurfaceFormatsKHR"),
        Imp::Name("vkGetPhysicalDeviceSurfacePresentModesKHR"),
        Imp::Name("vkCreateSwapchainKHR"),
        Imp::Name("vkDestroySwapchainKHR"),
        Imp::Name("vkGetSwapchainImagesKHR"),
        Imp::Name("vkAcquireNextImageKHR"),
        Imp::Name("vkQueuePresentKHR"),
    ];
    std::fs::write(gui.join("gui_triangle.exe"), sample(allowed)).unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.lines().any(
            |l| l.contains("gui_triangle.exe") && l.ends_with(", 13 functions of vulkan-1.dll")
        ),
        "{out}"
    );
    // The functions of other extensions, and of a later core version's
    // suffix-less names, are judged by the rule: EXT, other KHR and vendor
    // names fail; a name with no suffix passes.
    for (bad, why) in [
        (
            "vkCreateHeadlessSurfaceEXT",
            "imports vkCreateHeadlessSurfaceEXT from vulkan-1.dll",
        ),
        (
            "vkCmdPushDescriptorSetKHR",
            "imports vkCmdPushDescriptorSetKHR from vulkan-1.dll",
        ),
        (
            "vkGetSwapchainStatusKHR",
            "imports vkGetSwapchainStatusKHR from vulkan-1.dll",
        ),
        (
            "vkCmdDrawMeshTasksNV",
            "imports vkCmdDrawMeshTasksNV from vulkan-1.dll",
        ),
    ] {
        let imports = vec![Imp::Name("vkCreateInstance"), Imp::Name(bad)];
        std::fs::write(gui.join("gui_triangle.exe"), sample(imports)).unwrap();
        let (code, out) = check("windows", &d, &["--tests"]);
        assert_eq!(code, 1, "{bad}: {out}");
        assert!(
            out.contains("FAIL")
                && out.contains("gui_triangle.exe")
                && out.contains(why)
                && out.contains("does not export"),
            "{bad}: {out}"
        );
        assert!(!out.contains("Traceback"), "{bad}: {out}");
    }
    // An ordinal import fails too, in any sample that has the loader.
    let imports = vec![Imp::Name("vkCreateInstance"), Imp::Ordinal(7)];
    std::fs::write(gui.join("gui_input_echo.exe"), sample(imports)).unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("gui_input_echo.exe") && out.contains("by ordinal 7"),
        "{out}"
    );
    std::fs::write(
        gui.join("gui_input_echo.exe"),
        sample(vec![Imp::Name("vkCmdDraw")]),
    )
    .unwrap();
    std::fs::write(
        gui.join("gui_triangle.exe"),
        sample(vec![Imp::Name("vkCmdDraw")]),
    )
    .unwrap();
    // The tone that imports the loader is judged by the same rule.
    std::fs::write(
        gui.join("gui_audio_tone.exe"),
        sample(vec![Imp::Name("vkCreateDebugUtilsMessengerEXT")]),
    )
    .unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("gui_audio_tone.exe") && out.contains("vkCreateDebugUtilsMessengerEXT"),
        "{out}"
    );
    std::fs::write(
        gui.join("gui_audio_tone.exe"),
        sample(vec![Imp::Name("vkCmdDraw")]),
    )
    .unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.lines().any(|l| l.contains("gui_audio_tone.exe")
            && l.contains("also imports vulkan-1.dll (not required): 1 functions of vulkan-1.dll")),
        "{out}"
    );
}

/// The SDL3 samples in `tests-win/gui` (FEAT-0335, 21-gui-input-audio.md
/// §8.2): each program imports SDL3.dll and no C runtime DLL, the triangle
/// and the echo also vulkan-1.dll (the tone needs only SDL3.dll), the three
/// are there, and SDL3.dll is beside them.
#[test]
fn the_checker_checks_the_windows_gui_samples() {
    let d = fresh("tests-win-gui");
    let good = pe(0x8664, 3, &["KERNEL32.dll", "bcrypt.dll"]);
    write_all(
        &d,
        &[("cirka.exe", good.clone()), ("achc.exe", good.clone())],
    );
    let t = d.join("tests-win");
    std::fs::create_dir_all(t.join("bin")).unwrap();
    std::fs::write(t.join("bin/v001_fib.exe"), &good).unwrap();
    std::fs::write(t.join("expected_fib"), "55\n").unwrap();
    std::fs::write(
        t.join("manifest.tsv"),
        "v001_fib\tbin/v001_fib.exe\texpected_fib\t0\t-\t-\n",
    )
    .unwrap();
    write_gui_samples(&t);
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 0, "{out}");
    for name in [
        "gui_triangle",
        "gui_input_echo",
        "gui_audio_tone",
        "solitaire_sdl",
        "chess_sdl",
        "shooter_sdl",
        "dungeon_sdl",
        "bullet_hell_sdl",
        "platformer_sdl",
        "mahjong_sdl",
    ] {
        assert!(out.contains(&format!("{name}.exe")), "{name}: {out}");
    }
    assert!(out.contains("SDL3.dll: PE x86-64 DLL"), "{out}");
    assert!(out.contains("SDL3.dll, vulkan-1.dll"), "{out}");
    assert!(
        out.lines().any(
            |l| l.contains("gui_audio_tone.exe") && l.ends_with("does not import vulkan-1.dll")
        ),
        "the tone's line says it has no Vulkan import: {out}"
    );
    let gui = t.join("gui");
    // The tone may import the Vulkan loader: it is printed, not judged.
    let tone_vk = pe(0x8664, 3, &["KERNEL32.dll", "SDL3.dll", "vulkan-1.dll"]);
    std::fs::write(gui.join("gui_audio_tone.exe"), tone_vk).unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("also imports vulkan-1.dll (not required)"),
        "{out}"
    );
    // But it needs SDL3.dll, and a triangle needs both.
    std::fs::write(
        gui.join("gui_audio_tone.exe"),
        pe(0x8664, 3, &["KERNEL32.dll", "vulkan-1.dll"]),
    )
    .unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("gui_audio_tone.exe") && out.contains("does not import SDL3.dll"),
        "{out}"
    );
    std::fs::write(
        gui.join("gui_audio_tone.exe"),
        pe(0x8664, 3, &["KERNEL32.dll", "SDL3.dll"]),
    )
    .unwrap();
    // A sample that does not import SDL3.dll, or the Vulkan loader (the
    // names are read in any case).
    for (dlls, why) in [
        (
            &["KERNEL32.dll", "vulkan-1.dll"][..],
            "does not import SDL3.dll",
        ),
        (
            &["KERNEL32.dll", "SDL3.dll"][..],
            "does not import vulkan-1.dll",
        ),
        (
            &["KERNEL32.dll"][..],
            "does not import SDL3.dll, vulkan-1.dll",
        ),
    ] {
        std::fs::write(gui.join("gui_triangle.exe"), pe(0x8664, 3, dlls)).unwrap();
        let (code, out) = check("windows", &d, &["--tests"]);
        assert_eq!(code, 1, "{why}: {out}");
        assert!(
            out.contains("FAIL") && out.contains("gui_triangle.exe") && out.contains(why),
            "{why}: {out}"
        );
    }
    let upper = pe(0x8664, 3, &["KERNEL32.dll", "sdl3.DLL", "VULKAN-1.DLL"]);
    std::fs::write(gui.join("gui_triangle.exe"), upper).unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 0, "{out}");
    // The C runtime is still refused, and so is a wrong machine.
    for (exe, why) in [
        (
            pe(
                0x8664,
                3,
                &[
                    "KERNEL32.dll",
                    "SDL3.dll",
                    "vulkan-1.dll",
                    "VCRUNTIME140.dll",
                ],
            ),
            "VCRUNTIME140.dll",
        ),
        (
            pe(0x14C, 3, &["KERNEL32.dll", "SDL3.dll", "vulkan-1.dll"]),
            "machine 0x014c",
        ),
    ] {
        std::fs::write(gui.join("gui_audio_tone.exe"), exe).unwrap();
        let (code, out) = check("windows", &d, &["--tests"]);
        assert_eq!(code, 1, "{why}: {out}");
        assert!(
            out.contains("gui_audio_tone.exe") && out.contains(why),
            "{why}: {out}"
        );
    }
    std::fs::write(
        gui.join("gui_audio_tone.exe"),
        pe(0x8664, 3, &["KERNEL32.dll", "SDL3.dll"]),
    )
    .unwrap();
    // A program of the three that is missing, SDL3.dll missing or not an
    // x86-64 PE, and no gui/ at all.
    std::fs::remove_file(gui.join("gui_input_echo.exe")).unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("gui_input_echo.exe: missing"), "{out}");
    std::fs::write(
        gui.join("gui_input_echo.exe"),
        pe(0x8664, 3, &["KERNEL32.dll", "SDL3.dll", "vulkan-1.dll"]),
    )
    .unwrap();
    // The solitaire's program is required too, with both DLLs (FEAT-0338).
    std::fs::remove_file(gui.join("solitaire_sdl.exe")).unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("solitaire_sdl.exe: missing"), "{out}");
    std::fs::write(
        gui.join("solitaire_sdl.exe"),
        pe(0x8664, 3, &["KERNEL32.dll", "SDL3.dll"]),
    )
    .unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("solitaire_sdl.exe") && out.contains("does not import vulkan-1.dll"),
        "{out}"
    );
    std::fs::write(
        gui.join("solitaire_sdl.exe"),
        pe(0x8664, 3, &["KERNEL32.dll", "SDL3.dll", "vulkan-1.dll"]),
    )
    .unwrap();
    // The chess's program is required too, with both DLLs (FEAT-0339).
    std::fs::remove_file(gui.join("chess_sdl.exe")).unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("chess_sdl.exe: missing"), "{out}");
    std::fs::write(
        gui.join("chess_sdl.exe"),
        pe(0x8664, 3, &["KERNEL32.dll", "SDL3.dll"]),
    )
    .unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("chess_sdl.exe") && out.contains("does not import vulkan-1.dll"),
        "{out}"
    );
    std::fs::write(
        gui.join("chess_sdl.exe"),
        pe(0x8664, 3, &["KERNEL32.dll", "SDL3.dll", "vulkan-1.dll"]),
    )
    .unwrap();
    // And the fixed-screen shooter's, with both DLLs (FEAT-0340).
    std::fs::remove_file(gui.join("shooter_sdl.exe")).unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("shooter_sdl.exe: missing"), "{out}");
    std::fs::write(
        gui.join("shooter_sdl.exe"),
        pe(0x8664, 3, &["KERNEL32.dll", "SDL3.dll"]),
    )
    .unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("shooter_sdl.exe") && out.contains("does not import vulkan-1.dll"),
        "{out}"
    );
    std::fs::write(
        gui.join("shooter_sdl.exe"),
        pe(0x8664, 3, &["KERNEL32.dll", "SDL3.dll", "vulkan-1.dll"]),
    )
    .unwrap();
    // And the roguelike's, with both DLLs (FEAT-0341).
    std::fs::remove_file(gui.join("dungeon_sdl.exe")).unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("dungeon_sdl.exe: missing"), "{out}");
    std::fs::write(
        gui.join("dungeon_sdl.exe"),
        pe(0x8664, 3, &["KERNEL32.dll", "SDL3.dll"]),
    )
    .unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("dungeon_sdl.exe") && out.contains("does not import vulkan-1.dll"),
        "{out}"
    );
    std::fs::write(
        gui.join("dungeon_sdl.exe"),
        pe(0x8664, 3, &["KERNEL32.dll", "SDL3.dll", "vulkan-1.dll"]),
    )
    .unwrap();
    // And the bullet-hell shooter's: the three DLLs, no C runtime DLL, and
    // the count of its vulkan-1.dll functions printed (FEAT-0342).
    std::fs::remove_file(gui.join("bullet_hell_sdl.exe")).unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("bullet_hell_sdl.exe: missing"), "{out}");
    std::fs::write(
        gui.join("bullet_hell_sdl.exe"),
        pe(0x8664, 3, &["KERNEL32.dll", "SDL3.dll"]),
    )
    .unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("bullet_hell_sdl.exe") && out.contains("does not import vulkan-1.dll"),
        "{out}"
    );
    std::fs::write(
        gui.join("bullet_hell_sdl.exe"),
        pe(0x8664, 3, &["KERNEL32.dll", "SDL3.dll", "vulkan-1.dll"]),
    )
    .unwrap();
    // And the side-scrolling platformer's: the three DLLs, no C runtime DLL,
    // and the count of its vulkan-1.dll functions printed (FEAT-0343).
    std::fs::remove_file(gui.join("platformer_sdl.exe")).unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("platformer_sdl.exe: missing"), "{out}");
    std::fs::write(
        gui.join("platformer_sdl.exe"),
        pe(0x8664, 3, &["KERNEL32.dll", "SDL3.dll"]),
    )
    .unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("platformer_sdl.exe") && out.contains("does not import vulkan-1.dll"),
        "{out}"
    );
    std::fs::write(
        gui.join("platformer_sdl.exe"),
        pe(0x8664, 3, &["KERNEL32.dll", "SDL3.dll", "vulkan-1.dll"]),
    )
    .unwrap();
    // And the mahjong's: the same three DLLs and the vulkan-1.dll rule
    // (FEAT-0344).
    std::fs::remove_file(gui.join("mahjong_sdl.exe")).unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("mahjong_sdl.exe: missing"), "{out}");
    std::fs::write(
        gui.join("mahjong_sdl.exe"),
        pe(0x8664, 3, &["KERNEL32.dll", "SDL3.dll"]),
    )
    .unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("mahjong_sdl.exe") && out.contains("does not import vulkan-1.dll"),
        "{out}"
    );
    std::fs::write(
        gui.join("mahjong_sdl.exe"),
        pe(0x8664, 3, &["KERNEL32.dll", "SDL3.dll", "vulkan-1.dll"]),
    )
    .unwrap();
    std::fs::remove_file(gui.join("SDL3.dll")).unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("SDL3.dll") && out.contains("must be beside the samples"),
        "{out}"
    );
    std::fs::write(gui.join("SDL3.dll"), pe(0x14C, 2, &["KERNEL32.dll"])).unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("expected an x86-64 PE32+"), "{out}");
    std::fs::remove_dir_all(&gui).unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("no gui/"), "{out}");
    // Without `--tests` the directory is not looked at.
    let (code, out) = check("windows", &d, &[]);
    assert_eq!(code, 0, "{out}");
}

/// The CUI apps of the games (FEAT-0338, U1b-4): `bin/<game>_cui.exe` and
/// `bin/<game>_cui-debug.exe` of each `apps/games-core/*/cui` must be there,
/// and are checked like every `bin/*.exe` (a console PE, no C runtime DLL).
#[test]
fn the_checker_requires_the_cui_apps_of_the_games() {
    // The checker's list is the list of the projects.
    let mut games: Vec<String> = std::fs::read_dir(root().join("apps/games-core"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.join("cui/cirka.toml").is_file())
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    games.sort();
    let checker = read("scripts/check-cross-artifacts.py");
    let line = checker
        .lines()
        .find_map(|l| l.strip_prefix("CUI_GAMES = ("))
        .expect("CUI_GAMES in the checker");
    let mut listed: Vec<String> = line
        .trim_end_matches(')')
        .split(',')
        .map(|w| w.trim().trim_matches('"').to_string())
        .filter(|w| !w.is_empty())
        .collect();
    listed.sort();
    assert_eq!(listed, games, "CUI_GAMES and apps/games-core/*/cui");

    let d = fresh("tests-win-cui");
    let good = pe(0x8664, 3, &["KERNEL32.dll", "bcrypt.dll"]);
    write_all(
        &d,
        &[("cirka.exe", good.clone()), ("achc.exe", good.clone())],
    );
    let t = d.join("tests-win");
    std::fs::create_dir_all(t.join("bin")).unwrap();
    std::fs::write(t.join("bin/v001_fib.exe"), &good).unwrap();
    std::fs::write(t.join("expected_fib"), "55\n").unwrap();
    std::fs::write(
        t.join("manifest.tsv"),
        "v001_fib\tbin/v001_fib.exe\texpected_fib\t0\t-\t-\n",
    )
    .unwrap();
    write_gui_samples(&t);
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 0, "{out}");
    for game in &games {
        for exe in [format!("{game}_cui.exe"), format!("{game}_cui-debug.exe")] {
            assert!(out.contains(&exe), "{exe}: {out}");
        }
    }
    // A missing one, release or debug, fails, naming the file.
    for game in &games {
        for name in [format!("{game}_cui.exe"), format!("{game}_cui-debug.exe")] {
            let exe = t.join("bin").join(&name);
            let bytes = std::fs::read(&exe).unwrap();
            std::fs::remove_file(&exe).unwrap();
            let (code, out) = check("windows", &d, &["--tests"]);
            assert_eq!(code, 1, "{name}: {out}");
            assert!(
                out.lines()
                    .any(|l| l.contains(&name) && l.contains("missing")),
                "{name}: {out}"
            );
            std::fs::write(&exe, bytes).unwrap();
        }
    }
    // One that imports a C runtime DLL, or is not a console program, fails.
    let exe = t.join("bin/chess_cui-debug.exe");
    std::fs::write(&exe, pe(0x8664, 3, &["KERNEL32.dll", "VCRUNTIME140.dll"])).unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("chess_cui-debug.exe") && out.contains("VCRUNTIME140.dll"),
        "{out}"
    );
    std::fs::write(&exe, pe(0x8664, 2, &["KERNEL32.dll"])).unwrap();
    let (code, out) = check("windows", &d, &["--tests"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("subsystem 2"), "{out}");
}

// ---- the SDL3 samples for Windows (FEAT-0335) ----

/// The Windows image fetches SDL3's MSVC package with its size and SHA-256
/// pinned, stops at a mismatch before it unpacks, and passes the package to
/// the script that links the samples.
#[test]
fn the_windows_image_checks_the_sdl3_package_before_it_unpacks() {
    let text = read("docker/Dockerfile.windows");
    let arg = |name: &str| -> String {
        text.lines()
            .find_map(|l| l.strip_prefix(&format!("ARG {name}=")))
            .unwrap_or_else(|| panic!("no ARG {name}"))
            .to_string()
    };
    assert_eq!(arg("SDL3_VERSION"), "3.2.30");
    assert_eq!(arg("SDL3_WIN_BYTES"), "15471684");
    let sha = arg("SDL3_WIN_SHA256");
    assert!(
        sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()),
        "{sha}"
    );
    assert_eq!(
        sha,
        "3a93c2182ddaf64692a8907928e6a54467f0f7c1caddf3019cfa69fbf1dfe3f2"
    );
    // The pin says whose value it is.
    assert!(text.contains("first download"), "who measured the pin");
    let at = |want: &str| {
        text.find(want)
            .unwrap_or_else(|| panic!("Dockerfile.windows lacks {want:?}"))
    };
    let fetch = at("releases/download/release-${SDL3_VERSION}/SDL3-devel-${SDL3_VERSION}-VC.zip");
    let size = at("test \"$size\" = \"${SDL3_WIN_BYTES}\"");
    let sum = at("echo \"${SDL3_WIN_SHA256}  $zip\" | sha256sum -c -");
    let unzip = at("unzip -q \"$zip\" -d /sdl3");
    let script = at("SDL3_DIR=\"$sdl3\"");
    assert!(fetch < size && size < sum && sum < unzip && unzip < script);
    // Each check ends the build (the RUN has `set -eux`), with a message.
    assert!(text.contains("does not match the pin in this file"));
    assert!(text.contains("expected ${SDL3_WIN_BYTES}"));
    for want in [
        "\"llvm-${LLVM_VERSION}\" unzip",
        "ls -l \"$llvm/llvm-dlltool\"",
        "ls -d \"$sdk/crt/include\" \"$sdk/sdk/include/ucrt\"",
        "ls -l /out/tests-win/gui",
    ] {
        assert!(text.contains(want), "Dockerfile.windows lacks {want:?}");
    }
    assert!(!text.contains("curl -k") && !text.contains("--insecure"));
}

/// `build-win-tests.sh` builds the samples of tests/cirkalang/gui/ with
/// SDL3.lib and a `vulkan.lib` from the generator, puts SDL3.dll beside
/// them, and fails on layout_check.c.
#[test]
fn the_windows_test_script_links_the_sdl3_samples() {
    let script = read("scripts/build-win-tests.sh");
    for want in [
        ": \"${SDL3_DIR:?set SDL3_DIR}\"",
        "sh scripts/gen-vulkan-def.sh >\"$work/vulkan/vulkan.def\"",
        "-m i386:x86-64 -d \"$work/vulkan/vulkan.def\" -D vulkan-1.dll -l \"$work/vulkan/vulkan.lib\"",
        "\"-L$SDL3_DIR/lib/x64\" \"-L$work/vulkan\"",
        "-o \"$gui/$name.exe\"",
        "cp \"$SDL3_DIR/lib/x64/SDL3.dll\" \"$gui/SDL3.dll\"",
        "--target=\"$triple\" -x c -fsyntax-only",
        "-I \"$SDL3_DIR/include\"",
        "lib/cirkalang/gui/sdl/layout_check.c; then",
        "failed+=(\"layout_check.c\")",
        "failed+=(\"gui/$name\")",
    ] {
        assert!(script.contains(want), "build-win-tests.sh lacks {want:?}");
    }
    // The three programs it builds are the files of tests/cirkalang/gui/.
    let mut samples: Vec<String> = std::fs::read_dir(root().join("tests/cirkalang/gui"))
        .unwrap()
        .filter_map(|e| {
            let name = e.unwrap().file_name().into_string().unwrap();
            name.strip_suffix(".cirka").map(str::to_string)
        })
        .collect();
    samples.sort();
    assert_eq!(
        samples,
        ["gui_audio_tone", "gui_input_echo", "gui_triangle"]
    );
    assert!(
        script.contains("for name in gui_triangle gui_input_echo gui_audio_tone; do"),
        "the samples it builds"
    );
    let checker = read("scripts/check-cross-artifacts.py");
    assert!(
        checker
            .contains("GUI_SAMPLES = (\"gui_triangle\", \"gui_input_echo\", \"gui_audio_tone\")")
    );
    // The games' SDL3 programs (FEAT-0338 the solitaire, FEAT-0339 the
    // chess, FEAT-0340 the fixed-screen shooter, FEAT-0341 the roguelike,
    // FEAT-0342 the bullet-hell shooter, FEAT-0343 the side-scrolling
    // platformer, FEAT-0344 the mahjong) are built from projects of apps/
    // the same way, and the checker requires them.
    assert!(script.contains("solitaire_sdl:apps/games-core/solitaire/gui/sdl"));
    assert!(script.contains("chess_sdl:apps/games-core/chess/gui/sdl"));
    assert!(script.contains("shooter_sdl:apps/games-core/shooter/gui/sdl"));
    assert!(script.contains("dungeon_sdl:apps/games-core/dungeon/gui/sdl"));
    assert!(script.contains("bullet_hell_sdl:apps/games-core/bullet-hell/gui/sdl"));
    assert!(script.contains("platformer_sdl:apps/games-core/platformer/gui/sdl"));
    assert!(script.contains("mahjong_sdl:apps/games-core/mahjong/gui/sdl"));
    assert!(script.contains("-o \"$gui/$game.exe\")"));
    for game in [
        "solitaire",
        "chess",
        "shooter",
        "dungeon",
        "bullet-hell",
        "platformer",
        "mahjong",
    ] {
        assert!(
            root()
                .join(format!("apps/games-core/{game}/gui/sdl/cirka.toml"))
                .is_file()
        );
    }
    assert!(checker.contains(
        "GUI_GAMES = (\"solitaire_sdl\", \"chess_sdl\", \"shooter_sdl\", \"dungeon_sdl\", \"bullet_hell_sdl\", \"platformer_sdl\", \"mahjong_sdl\")"
    ));
    // The library's C file it compiles exists; the library links the names
    // the script gives a path to.
    let layout = read("lib/cirkalang/gui/sdl/layout_check.c");
    assert!(layout.contains("#include <SDL3/SDL.h>"));
    assert!(read("lib/cirkalang/gui/Gui/Sdl/Sys.cirka").contains("link \"SDL3\""));
    assert!(read("lib/cirkalang/vulkan/Vulkan/Sys.cirka").contains("link \"vulkan\""));
    let r = Command::new("bash")
        .arg("-n")
        .arg(root().join("scripts/build-win-tests.sh"))
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
}

/// The directories `apps/games-core/<game>/cui` that hold a project.
fn cui_projects() -> Vec<String> {
    let mut games: Vec<String> = std::fs::read_dir(root().join("apps/games-core"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.join("cui/cirka.toml").is_file())
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    games.sort();
    games
}

/// `build-win-tests.sh` builds the CUI app of every game (FEAT-0338, U1b-4):
/// it finds the projects `apps/games-core/*/cui` (no list of games), builds
/// each twice, as `bin/<game>_cui.exe` (release runtime) and
/// `bin/<game>_cui-debug.exe` (debug runtime, the one with the leak check),
/// writes the manifest lines of its cases for each with `win-cui-manifest.sh`,
/// counts the manifest of the game as a whole, and a failure of any fails the
/// script.
#[test]
fn the_windows_test_script_builds_every_cui_app_of_the_games() {
    let script = read("scripts/build-win-tests.sh");
    for want in [
        "for game_dir in apps/games-core/*/cui; do",
        "[ -f \"$game_dir/cirka.toml\" ] || continue",
        "game=$(basename \"$(dirname \"$game_dir\")\")_cui",
        "for runtime in release debug; do",
        "[ \"$runtime\" = release ] || exe=\"$game-debug\"",
        "args=(build \"--target=$triple\" \"--runtime=$runtime\" \"--build-dir=$work/$exe\"",
        "-o \"$out/bin/$exe.exe\")",
        "bash scripts/win-cui-manifest.sh \"$exe\" \"$game_dir/tests/cases\" \"$out\"",
        "failed+=(\"$exe cases\")",
        "failed+=(\"$exe\")",
        "bash scripts/win-cui-manifest.sh --check \"$game\" \"$game_dir/tests/cases\" \"$out\"",
        "failed+=(\"$game manifest\")",
        "no apps/games-core/*/cui project",
    ] {
        assert!(script.contains(want), "build-win-tests.sh lacks {want:?}");
    }
    // The loop does not name a game.
    let at = script.find("for game_dir in").unwrap();
    let end = script[at..]
        .find("# The unit tests of the runtime")
        .unwrap();
    for game in cui_projects() {
        assert!(
            !script[at..at + end].contains(&game),
            "the loop names {game}"
        );
    }
    // There are projects, and each has cases and a `Main.cirka`.
    let games = cui_projects();
    assert!(games.len() >= 4, "{games:?}");
    for game in &games {
        let dir = root().join(format!("apps/games-core/{game}/cui"));
        assert!(dir.join("src/Main.cirka").is_file(), "{game}");
        assert!(dir.join("tests/cases").is_dir(), "{game}");
    }
    for sh in ["scripts/win-cui-manifest.sh", "scripts/build-win-tests.sh"] {
        let r = Command::new("bash")
            .arg("-n")
            .arg(root().join(sh))
            .output()
            .unwrap();
        assert!(
            r.status.success(),
            "{sh}: {}",
            String::from_utf8_lossy(&r.stderr)
        );
    }
}

/// The directories `apps/games-core/<game>/gui/sdl` that hold a project.
fn gui_sdl_projects() -> Vec<String> {
    let mut games: Vec<String> = std::fs::read_dir(root().join("apps/games-core"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.join("gui/sdl/cirka.toml").is_file())
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    games.sort();
    games
}

/// The words of the tuple `NAME = ("a", "b", ...)` that
/// `scripts/check-cross-artifacts.py` defines on one line.
fn checker_tuple(checker: &str, name: &str) -> Vec<String> {
    let line = checker
        .lines()
        .find_map(|l| l.strip_prefix(&format!("{name} = (")))
        .unwrap_or_else(|| panic!("{name} in the checker"));
    line.trim_end_matches(')')
        .split(',')
        .map(|w| w.trim().trim_matches('"').to_string())
        .filter(|w| !w.is_empty())
        .collect()
}

/// Every game found in the checkout is in the cross lists and the Mac smoke
/// (FEAT-0345, U8): a game added later fails here until its programs are in
/// each list, so none is left out of the Windows import check or the Mac's
/// unattended run. The games are found from the directories, not named.
///
/// - Each `apps/games-core/<game>/gui/sdl` (a window app; the names use `_`
///   for `-`) is in `GUI_GAMES` of `check-cross-artifacts.py`, is linked by
///   `build-win-tests.sh` (its `<name>:<directory>` pair), and is built by
///   `mac-gui-smoke.sh` as `<name>_sdl` with its `<name>_reference` (the
///   case labels of `build_sample`, and the list `games` of what can be
///   named).
/// - Each `apps/games-core/<game>/cui` is in `CUI_GAMES`.
///
/// What is not asserted: `build-win-tests.sh` finds the CUI apps itself
/// (`apps/games-core/*/cui`, no list of names; the test above checks that
/// the loop names no game), and `win-run-tests.ps1` runs the manifest that
/// script writes, so neither has a list that could miss a game.
#[test]
fn every_game_is_in_the_cross_lists_and_the_mac_smoke() {
    let checker = read("scripts/check-cross-artifacts.py");
    let win = read("scripts/build-win-tests.sh");
    let mac = read("scripts/mac-gui-smoke.sh");

    let windowed = gui_sdl_projects();
    assert!(!windowed.is_empty(), "no apps/games-core/*/gui/sdl project");
    let listed = checker_tuple(&checker, "GUI_GAMES");

    // The case labels of `build_sample` in the Mac script, and its list of
    // names (`games="..."`).
    let body = mac
        .split_once("build_sample() {")
        .expect("build_sample in mac-gui-smoke.sh")
        .1
        .split_once("\n}\n")
        .expect("the end of build_sample")
        .0;
    let labels: Vec<&str> = body
        .lines()
        .filter_map(|l| l.split_once(") bs_src="))
        .flat_map(|(labels, _)| labels.split('|'))
        .map(str::trim)
        .collect();
    let named: Vec<&str> = mac
        .lines()
        .find_map(|l| l.strip_prefix("games=\""))
        .expect("games in mac-gui-smoke.sh")
        .trim_end_matches('"')
        .split_whitespace()
        .collect();

    for game in &windowed {
        let name = game.replace('-', "_");
        let sdl = format!("{name}_sdl");
        let reference = format!("{name}_reference");
        assert!(
            listed.contains(&sdl),
            "{sdl} is not in GUI_GAMES: {listed:?}"
        );
        let pair = format!("{sdl}:apps/games-core/{game}/gui/sdl");
        assert!(win.contains(&pair), "build-win-tests.sh lacks {pair}");
        for want in [&sdl, &reference] {
            assert!(
                labels.contains(&want.as_str()),
                "build_sample of mac-gui-smoke.sh has no case {want}: {labels:?}"
            );
            assert!(
                named.contains(&want.as_str()),
                "the games list of mac-gui-smoke.sh lacks {want}"
            );
        }
        let dir = format!("=apps/games-core/{game}/gui/sdl");
        assert!(mac.contains(&dir), "mac-gui-smoke.sh lacks {dir}");
    }

    let cui = cui_projects();
    assert!(!cui.is_empty(), "no apps/games-core/*/cui project");
    let cui_listed = checker_tuple(&checker, "CUI_GAMES");
    for game in &cui {
        assert!(
            cui_listed.contains(game),
            "{game} is not in CUI_GAMES: {cui_listed:?}"
        );
    }
}

/// Runs `scripts/win-cui-manifest.sh NAME CASES OUT`: status, stderr.
fn cui_manifest(name: &str, cases: &Path, out: &Path) -> (i32, String) {
    let r = Command::new("bash")
        .arg(root().join("scripts/win-cui-manifest.sh"))
        .arg(name)
        .arg(cases)
        .arg(out)
        .output()
        .unwrap();
    (
        r.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&r.stderr).into_owned(),
    )
}

/// Runs `scripts/win-cui-manifest.sh --check NAME CASES OUT`: status, stderr.
fn cui_check(name: &str, cases: &Path, out: &Path) -> (i32, String) {
    let r = Command::new("bash")
        .arg(root().join("scripts/win-cui-manifest.sh"))
        .arg("--check")
        .arg(name)
        .arg(cases)
        .arg(out)
        .output()
        .unwrap();
    (
        r.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&r.stderr).into_owned(),
    )
}

/// How the cases of a CUI app become manifest lines, on a small fake
/// `tests/cases/` (the expected values are written by hand from the rules in
/// the header of `win-cui-manifest.sh`): the arguments, the stdin, the exit
/// code, a case with no `.stdout` (an empty expected file), the cases left
/// out with a `# skipped` line, and the argument that cannot be written.
#[test]
fn the_cui_manifest_has_a_line_for_each_case() {
    let cases = fresh("cui-cases");
    let out = fresh("cui-out");
    let put = |file: &str, text: &str| {
        let path = cases.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    // Arguments, stdin, an exit code, and the standard error that Windows does not compare.
    put("run.args", "--seed\n7\n--dump-screen\n");
    put("run.stdin", "go\n");
    put("run.stdout", "board\n");
    put("run.stderr", "warning\n");
    put("run.exitcode", "3\n");
    // No arguments, no stdin, no exit code, no stdout.
    put("quiet.args", "");
    // An argument error: no stdout, exit code 2 (as `dungeon/badopt`).
    put("bad.args", "--wat\n");
    put("bad.exitcode", "2\n");
    // Options that change nothing here (a long timeout is noted, kept).
    put("slow.args", "--scenario\ncell\n");
    put("slow.opts", "# a comment\ntimeout: 120\nmemcheck: skip\n");
    put("slow.stdout", "slow\n");
    // The cases that stay out.
    put("env.args", "");
    put("env.environ", "A=1\n");
    put("dir.args", "");
    put("dir.setup/seed.txt", "x\n");
    put("fil.args", "");
    put("fil.files/out.txt", "x\n");
    put("vk.args", "");
    put("vk.opts", "requires: vulkan\n");
    put("sig.args", "");
    put("sig.opts", "signal: ok\n");
    put("ph.args", "${WORK}/x\n");
    std::fs::write(
        out.join("manifest.tsv"),
        "# name\texecutable\tstdout\texitcode\tstdin\targs\n",
    )
    .unwrap();
    let (code, log) = cui_manifest("fake_cui", &cases, &out);
    assert_eq!(code, 0, "{log}");
    let want = "\
# name\texecutable\tstdout\texitcode\tstdin\targs
fake_cui-bad\tbin/fake_cui.exe\texpected/fake_cui-bad.stdout\t2\t-\t--wat
# skipped fake_cui-dir: has a .setup/ (the runner's work directory starts empty)
# skipped fake_cui-env: has an .environ (the runner gives no per-case variables)
# skipped fake_cui-fil: has a .files/ (the runner does not check files)
# skipped fake_cui-ph: has a ${...} placeholder in its arguments or output (paths of the apps harness)
fake_cui-quiet\tbin/fake_cui.exe\texpected/fake_cui-quiet.stdout\t0\t-\t-
fake_cui-run\tbin/fake_cui.exe\texpected/fake_cui-run.stdout\t3\tstdin/fake_cui-run.stdin\t--seed 7 --dump-screen
# skipped fake_cui-sig: `signal: ok` (a crash's exit code differs on Windows)
fake_cui-slow\tbin/fake_cui.exe\texpected/fake_cui-slow.stdout\t0\t-\t--scenario cell
# skipped fake_cui-vk: `requires: vulkan`
";
    assert_eq!(
        std::fs::read_to_string(out.join("manifest.tsv")).unwrap(),
        want
    );
    assert!(
        log.contains("note: fake_cui-slow has timeout: 120 s"),
        "{log}"
    );
    assert!(log.contains("skipped fake_cui-env"), "{log}");
    assert!(
        log.contains("10 cases: 4 in the manifest, 6 skipped"),
        "{log}"
    );
    // The files the lines name: a copy of the output, an empty file where
    // there is none, the input.
    let file = |rel: &str| std::fs::read(out.join(rel)).unwrap();
    assert_eq!(file("expected/fake_cui-run.stdout"), b"board\n");
    assert_eq!(file("expected/fake_cui-slow.stdout"), b"slow\n");
    assert_eq!(file("expected/fake_cui-bad.stdout"), b"");
    assert_eq!(file("expected/fake_cui-quiet.stdout"), b"");
    assert_eq!(file("stdin/fake_cui-run.stdin"), b"go\n");
    assert!(!out.join("stdin/fake_cui-quiet.stdin").exists());
    assert!(!out.join("expected/fake_cui-env.stdout").exists());

    // An argument with a space (and an empty one, a quote, a lone `-`) cannot
    // be written: the script fails after the other cases, and names the case.
    for (args, shown) in [
        ("two words\n", "[two words]"),
        ("--x\n\n", "[]"),
        ("it's\n", "[it's]"),
        ("-\n", "[-]"),
    ] {
        let cases = fresh("cui-cases-bad");
        let out = fresh("cui-out-bad");
        std::fs::write(cases.join("good.args"), "--ok\n").unwrap();
        std::fs::write(cases.join("bad.args"), args).unwrap();
        std::fs::write(out.join("manifest.tsv"), "").unwrap();
        let (code, log) = cui_manifest("fake_cui", &cases, &out);
        assert_eq!(code, 1, "{args:?}: {log}");
        assert!(
            log.contains(&format!(
                "fake_cui-bad: the argument {shown} cannot be written"
            )),
            "{args:?}: {log}"
        );
        assert!(log.contains("failed: fake_cui-bad"), "{args:?}: {log}");
        let manifest = std::fs::read_to_string(out.join("manifest.tsv")).unwrap();
        assert_eq!(
            manifest,
            "fake_cui-good\tbin/fake_cui.exe\texpected/fake_cui-good.stdout\t0\t-\t--ok\n",
            "{args:?}"
        );
    }
    // An `.opts` key or an exit code that the apps harness refuses.
    for (file, text, why) in [
        ("bad.opts", "color: red\n", "unknown option `color`"),
        ("bad.opts", "timeout: soon\n", "not a number of seconds"),
        ("bad.exitcode", "two\n", "not an exit code"),
    ] {
        let cases = fresh("cui-cases-opt");
        let out = fresh("cui-out-opt");
        std::fs::write(cases.join("bad.args"), "").unwrap();
        std::fs::write(cases.join(file), text).unwrap();
        std::fs::write(out.join("manifest.tsv"), "").unwrap();
        let (code, log) = cui_manifest("fake_cui", &cases, &out);
        assert_eq!(code, 1, "{file}: {log}");
        assert!(log.contains(why), "{file}: {log}");
    }
}

/// The manifest lines of the real apps: the lines of each game plus its
/// `# skipped` lines are the cases of `tests/cases/` (counted from the
/// `.args` files, no number written here), a case without `.stdout` has an
/// empty expected file, and the exit code and the arguments are the files'.
#[test]
fn the_cui_manifest_of_the_games_covers_every_case() {
    for game in cui_projects() {
        let cases = root().join(format!("apps/games-core/{game}/cui/tests/cases"));
        let mut names: Vec<String> = std::fs::read_dir(&cases)
            .unwrap()
            .filter_map(|e| {
                let n = e.unwrap().file_name().into_string().unwrap();
                n.strip_suffix(".args").map(str::to_string)
            })
            .collect();
        names.sort();
        assert!(!names.is_empty(), "{game}: no cases");
        let out = fresh("cui-real");
        std::fs::write(out.join("manifest.tsv"), "").unwrap();
        // Both runtimes, into one manifest, as build-win-tests.sh does.
        let release = format!("{game}_cui");
        let debug = format!("{game}_cui-debug");
        for name in [&release, &debug] {
            let (code, log) = cui_manifest(name, &cases, &out);
            assert_eq!(code, 0, "{game}: {log}");
        }
        let (code, log) = cui_check(&release, &cases, &out);
        assert_eq!(code, 0, "{game}: {log}");
        let manifest = std::fs::read_to_string(out.join("manifest.tsv")).unwrap();
        let lines: Vec<Vec<&str>> = manifest
            .lines()
            .filter(|l| !l.starts_with('#'))
            .map(|l| l.split('\t').collect())
            .collect();
        for name in [&release, &debug] {
            // The lines of this runtime: by the executable, not by a prefix of
            // the name (`<game>_cui-` also starts the debug names).
            let mine: Vec<&Vec<&str>> = lines
                .iter()
                .filter(|c| c[1] == format!("bin/{name}.exe"))
                .collect();
            let skipped = names
                .iter()
                .filter(|c| manifest.contains(&format!("\n# skipped {name}-{c}: ")))
                .count();
            assert_eq!(mine.len() + skipped, names.len(), "{name}\n{manifest}");
            for case in &names {
                let base = cases.join(case);
                let Some(cols) = mine.iter().find(|c| c[0] == format!("{name}-{case}")) else {
                    // Left out: the manifest says why.
                    assert!(
                        manifest.contains(&format!("\n# skipped {name}-{case}: ")),
                        "{name}/{case}"
                    );
                    continue;
                };
                assert_eq!(cols.len(), 6, "{name}/{case}");
                let stdout = std::fs::read(base.with_extension("stdout")).unwrap_or_default();
                assert_eq!(
                    std::fs::read(out.join(cols[2])).unwrap(),
                    stdout,
                    "{name}/{case}: expected stdout"
                );
                let code = std::fs::read_to_string(base.with_extension("exitcode"))
                    .map(|t| t.trim().to_string())
                    .unwrap_or_else(|_| "0".to_string());
                assert_eq!(cols[3], code, "{name}/{case}: exit code");
                assert_eq!(
                    cols[4] == "-",
                    !base.with_extension("stdin").exists(),
                    "{name}/{case}: stdin"
                );
                let args = std::fs::read_to_string(base.with_extension("args")).unwrap();
                let want = if args.is_empty() {
                    "-".to_string()
                } else {
                    args.trim_end_matches('\n').replace('\n', " ")
                };
                assert_eq!(cols[5], want, "{name}/{case}: arguments");
            }
        }
        // Every test name is there once: the release and the debug names
        // never meet.
        let mut firsts: Vec<&str> = lines.iter().map(|c| c[0]).collect();
        let total = firsts.len();
        firsts.sort();
        firsts.dedup();
        assert_eq!(firsts.len(), total, "{game}: a name twice");
    }
}

/// The count of the manifest as a whole, for the two runtimes of an app
/// (`win-cui-manifest.sh --check`): the lines named `<game>_cui-<case>`, those
/// named `<game>_cui-debug-<case>` and the `# skipped` lines of either add up to
/// twice the cases, each name matched exactly (the prefix `<game>_cui-` alone
/// also matches the debug names). A missing line, a name twice and a skipped
/// line gone all fail; a case named `debug-...` is refused.
#[test]
fn the_cui_manifest_is_counted_for_both_runtimes() {
    let cases = fresh("cui-both-cases");
    let out = fresh("cui-both-out");
    for (file, text) in [
        ("a.args", "--x\n"),
        ("b.args", ""),
        ("c.args", ""),
        ("c.environ", "A=1\n"),
    ] {
        std::fs::write(cases.join(file), text).unwrap();
    }
    let manifest = out.join("manifest.tsv");
    std::fs::write(
        &manifest,
        "# name\texecutable\tstdout\texitcode\tstdin\targs\n",
    )
    .unwrap();
    for name in ["fake_cui", "fake_cui-debug"] {
        let (code, log) = cui_manifest(name, &cases, &out);
        assert_eq!(code, 0, "{name}: {log}");
    }
    let whole = std::fs::read_to_string(&manifest).unwrap();
    let want = "\
# name\texecutable\tstdout\texitcode\tstdin\targs
fake_cui-a\tbin/fake_cui.exe\texpected/fake_cui-a.stdout\t0\t-\t--x
fake_cui-b\tbin/fake_cui.exe\texpected/fake_cui-b.stdout\t0\t-\t-
# skipped fake_cui-c: has an .environ (the runner gives no per-case variables)
fake_cui-debug-a\tbin/fake_cui-debug.exe\texpected/fake_cui-debug-a.stdout\t0\t-\t--x
fake_cui-debug-b\tbin/fake_cui-debug.exe\texpected/fake_cui-debug-b.stdout\t0\t-\t-
# skipped fake_cui-debug-c: has an .environ (the runner gives no per-case variables)
";
    // The two runs are appended one after the other: sort the lines to compare.
    let sorted = |t: &str| {
        let mut v: Vec<String> = t.lines().map(str::to_string).collect();
        v.sort();
        v
    };
    assert_eq!(sorted(&whole), sorted(want));
    let (code, log) = cui_check("fake_cui", &cases, &out);
    assert_eq!(code, 0, "{log}");
    assert!(
        log.contains("3 cases, 2 runtimes: 6 of the 6 names once, 6 entries"),
        "{log}"
    );
    // Each of these breaks the count: a debug line gone, a release line gone,
    // a skipped line gone, a line twice, and the debug run missing.
    let without = |prefix: &str| {
        whole
            .lines()
            .filter(|l| !l.starts_with(prefix))
            .map(|l| format!("{l}\n"))
            .collect::<String>()
    };
    let twice =
        format!("{whole}fake_cui-b\tbin/fake_cui.exe\texpected/fake_cui-b.stdout\t0\t-\t-\n");
    for (broken, why) in [
        (without("fake_cui-debug-a\t"), "a debug line gone"),
        (without("fake_cui-b\t"), "a release line gone"),
        (
            without("# skipped fake_cui-debug-c: "),
            "a skipped line gone",
        ),
        (twice, "a name twice"),
        (without("fake_cui-debug-"), "no debug lines"),
    ] {
        std::fs::write(&manifest, &broken).unwrap();
        let (code, log) = cui_check("fake_cui", &cases, &out);
        assert_eq!(code, 1, "{why}: {log}");
        assert!(
            log.contains("do not add up to twice the 3 cases"),
            "{why}: {log}"
        );
    }
    // Another app's lines do not count for this one.
    std::fs::write(
        &manifest,
        format!("{whole}other_cui-a\tbin/other_cui.exe\te\t0\t-\t-\n"),
    )
    .unwrap();
    let (code, log) = cui_check("fake_cui", &cases, &out);
    assert_eq!(code, 0, "{log}");
    // A case whose name starts with `debug-` is refused, for either name.
    std::fs::write(cases.join("debug-a.args"), "").unwrap();
    for name in ["fake_cui", "fake_cui-debug"] {
        let (code, log) = cui_manifest(name, &cases, &out);
        assert_eq!(code, 1, "{name}: {log}");
        assert!(
            log.contains("must not start with `debug-`"),
            "{name}: {log}"
        );
    }
}

/// Runs `scripts/gen-vulkan-def.sh` on `src`: status, stdout, stderr.
fn gen_vulkan_def(src: &Path) -> (i32, String, String) {
    let r = Command::new("sh")
        .arg(root().join("scripts/gen-vulkan-def.sh"))
        .arg(src)
        .output()
        .unwrap();
    (
        r.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&r.stdout).into_owned(),
        String::from_utf8_lossy(&r.stderr).into_owned(),
    )
}

/// The `.def` of the Vulkan loader's import library lists the symbol of each
/// `fn` of the `link "vulkan"` blocks (sorted, once), leaves out the
/// callback helpers, other libraries' blocks and the block of no library,
/// and reads a multi-line declaration and a renamed symbol.
#[test]
fn the_vulkan_def_generator_lists_the_functions_of_the_vulkan_block() {
    let d = fresh("vulkan-def");
    let src = d.join("Sys.cirka");
    std::fs::write(
        &src,
        r#"-- Generated.
module Vulkan.Sys;

import Foreign;

extern "C" link "vulkan" {
  const VK_HEADER_VERSION : CInt = 275;

  type VkInstance_T;

  fn dyn_PFN_vkB(PFN_vkB, Ptr ()) -> IO () = "dynamic";

  fn wrap_PFN_vkB(Ptr () -> IO ()) -> IO PFN_vkB = "wrapper";

  fn vkZeta(a : Ptr (), b : CInt) -> IO ();

  fn vkAlpha(
    a : Ptr (),
    b : CInt
  ) -> IO CInt;

  fn renamed(x : CInt) -> IO CInt = "vkRenamedSymbol";

  fn dyn_PFN_vkA(
    PFN_vkA,
    Ptr ()
  ) -> IO () = "dynamic";

  fn wrap_PFN_vkA(
    Ptr () -> IO ()
  ) -> IO PFN_vkA = "wrapper";

  fn vkZeta2() -> IO ();
}

extern "C" link "other" {
  fn notVulkan(x : CInt) -> IO ();
}

extern "C" {
  fn alsoNot() -> IO ();
}

private extern "C" link "vulkan" {
  fn vkPrivate() -> IO ();
  fn vkAlpha(a : Ptr ()) -> IO ();
}

fn vkOutside() -> Int { 1 }
"#,
    )
    .unwrap();
    let (code, out, err) = gen_vulkan_def(&src);
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        out,
        "LIBRARY vulkan-1.dll\nEXPORTS\n    vkAlpha\n    vkPrivate\n    vkRenamedSymbol\n    vkZeta\n    vkZeta2\n"
    );
    // No block of the library, and a block with no function, are errors
    // (a library renamed, or a generator that no longer reads the source).
    std::fs::write(
        &src,
        "extern \"C\" link \"other\" {\n  fn vkNo() -> IO ();\n}\n",
    )
    .unwrap();
    let (code, out, err) = gen_vulkan_def(&src);
    assert_eq!(code, 1, "{out}");
    assert!(
        err.contains("no extern \"C\" link \"vulkan\" block"),
        "{err}"
    );
    std::fs::write(
        &src,
        "extern \"C\" link \"vulkan\" {\n  type VkInstance_T;\n}\n",
    )
    .unwrap();
    let (code, out, err) = gen_vulkan_def(&src);
    assert_eq!(code, 1, "{out}");
    assert!(err.contains("no function in the vulkan block"), "{err}");
    let (code, _, err) = gen_vulkan_def(&d.join("missing.cirka"));
    assert_eq!(code, 1);
    assert!(err.contains("no "), "{err}");
}

/// On the real bindings the list is every `fn vk...` of the block: a function
/// added to `Vulkan.Sys` is in the `.def` without a change here.
#[test]
fn the_vulkan_def_lists_every_function_of_the_real_bindings() {
    let sys = read("lib/cirkalang/vulkan/Vulkan/Sys.cirka");
    let mut want: Vec<&str> = sys
        .lines()
        .filter_map(|l| l.strip_prefix("  fn vk"))
        .map(|rest| rest.split('(').next().unwrap())
        .collect();
    want.sort_unstable();
    let n = want.len();
    want.dedup();
    assert_eq!(want.len(), n, "a function is declared twice");
    assert!(n > 500, "{n} functions");
    let (code, out, err) = gen_vulkan_def(&root().join("lib/cirkalang/vulkan/Vulkan/Sys.cirka"));
    assert_eq!(code, 0, "{err}");
    let mut lines = out.lines();
    assert_eq!(lines.next(), Some("LIBRARY vulkan-1.dll"));
    assert_eq!(lines.next(), Some("EXPORTS"));
    let got: Vec<&str> = lines.map(|l| l.strip_prefix("    ").unwrap()).collect();
    let want: Vec<String> = want.iter().map(|w| format!("vk{w}")).collect();
    assert_eq!(got, want);
    for name in [
        "vkCreateInstance",
        "vkGetInstanceProcAddr",
        "vkCreateSwapchainKHR",
        "vkQueuePresentKHR",
    ] {
        assert!(got.contains(&name), "{name}");
    }
    assert!(!out.contains("dyn_") && !out.contains("wrap_") && !out.contains("PFN_"));
    // The default path (no argument) is the same file.
    let r = Command::new("sh")
        .arg(root().join("scripts/gen-vulkan-def.sh"))
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&r.stdout), out);
}

// ---- scripts/win-run-tests.ps1 ----

/// The runner of the Windows test binaries (ADR-284) cannot run here (no
/// PowerShell on the CI image): its text is checked. It reads the six
/// columns of build-win-tests.sh's manifest, redirects the process's
/// standard streams to files (raw bytes, not PowerShell's pipeline, which
/// decodes with the console's code page), keeps TEMP inside the
/// directory, skips the runtime's "not supported" exit (whose words come
/// from `sys::unsupported`), and writes nothing outside the directory.
#[test]
fn the_windows_runner_redirects_to_files_and_stays_in_its_directory() {
    let ps = read("scripts/win-run-tests.ps1");
    for want in [
        "#Requires -Version 7",
        "RedirectStandardInput",
        "RedirectStandardOutput",
        "RedirectStandardError",
        "$env:TEMP = $temp",
        "$env:TMP = $temp",
        "$env:TMPDIR = $temp",
        "$env:CIRKA_LEAK_CHECK = '1'",
        "[int]$TimeoutSec = 60",
        "$cols.Count -ne 6",
        "summary.tsv",
        "SequenceEqual",
        "is not supported on Windows yet",
        "test result: ",
        "StartsWith($root + $sep",
    ] {
        assert!(ps.contains(want), "win-run-tests.ps1 lacks {want:?}");
    }
    for refused in [
        "Out-File",
        "Set-Content",
        "Add-Content",
        "Install-",
        "Invoke-WebRequest",
        "Invoke-Expression",
        "$env:USERPROFILE",
        "C:\\",
    ] {
        assert!(!ps.contains(refused), "win-run-tests.ps1 uses {refused:?}");
    }
    // The skip matches the runtime's message on Windows.
    let sys = read("crates/cirka-runtime/src/sys/mod.rs");
    assert!(
        sys.contains("b\" is not supported on \""),
        "sys::unsupported changed"
    );
    assert!(sys.contains("pub const OS_NAME: &str = \"Windows\";"));
    assert!(sys.contains("b\" yet\""));
    // The manifest's columns are the ones build-win-tests.sh writes.
    let build = read("scripts/build-win-tests.sh");
    assert!(build.contains(r"printf '# name\texecutable\tstdout\texitcode\tstdin\targs\n'"));
}

/// The runner's options for the mingw-w64 trial (FEAT-0351): another
/// directory of executables for the manifest's `bin/` names, another
/// manifest, and result directories of their own; by default nothing
/// changes.
#[test]
fn the_windows_runner_takes_the_trials_directories() {
    let ps = read("scripts/win-run-tests.ps1");
    for want in [
        "[string]$BinDir = 'bin'",
        "[string]$Manifest = 'manifest.tsv'",
        "$BinDir -notmatch '^[A-Za-z0-9_][A-Za-z0-9_.-]*$'",
        "if ($BinDir -ne 'bin' -and $exeRel.StartsWith('bin/')) {",
        "$results = Fresh (Join-Path $root \"results$suffix\")",
        "$runs = Fresh (Join-Path $root \"runs$suffix\")",
        "$tmp = Fresh (Join-Path $root \"tmp$suffix\")",
        "$manifest = Join-Path $root $Manifest",
    ] {
        assert!(ps.contains(want), "win-run-tests.ps1 lacks {want:?}");
    }
    // The suffix is empty for the defaults.
    let at = ps.find("$suffix = ''").expect("an empty suffix by default");
    assert!(ps[at..].contains("if ($BinDir -ne 'bin' -or $Manifest -ne 'manifest.tsv') {"));
}

/// The leak rule of the apps harness (a `objects leaked` line on standard
/// error fails a case) is in the runner for the games' CUI cases only: the
/// runtime's test executables and the smoke programs keep the results they
/// have (the unit branch comes first and does not look at standard error
/// for it), and the runner still compares only the standard output and the
/// exit code.
#[test]
fn the_windows_runner_applies_the_leak_rule_to_the_cui_cases_only() {
    let ps = read("scripts/win-run-tests.ps1");
    let rule = "if ($name -match '_cui-' -and $stderrText -match '(?m)objects leaked|leak check skipped|caf_held mismatch') {";
    assert_eq!(ps.matches(rule).count(), 1);
    let at = |want: &str| {
        ps.find(want)
            .unwrap_or_else(|| panic!("win-run-tests.ps1 lacks {want:?}"))
    };
    // After the unit branch and the unsupported skip, in the last `else`,
    // before the verdict.
    assert!(at("if ($unit) {") < at(rule));
    assert!(at("-match 'is not supported on Windows yet'") < at(rule));
    assert!(at("$why = \"exit code $code (expected $want)\"") < at(rule));
    assert!(ps[at(rule)..].contains("if ($reason -eq '') { $result = 'pass' }"));
    // The branch for a unit test is as before.
    assert!(ps.contains("if ($code -eq '0') { $result = 'pass' }"));
    assert!(ps.contains("$unit = $name.StartsWith('runtime-')"));
    // The standard error is not compared.
    assert!(!ps.contains("SameBytes $err"));
    assert!(ps.contains("the standard error is not compared"));
}

// ---- the macOS programs and their runner (ADR-286) ----

/// The program list of the Mac's tests: 40 to 60 programs of
/// tests/cirkalang/run that exist, have an expected output (the harness's
/// `<name>.macos.stdout` or `<name>.stdout`), and use nothing that a Mac
/// run here cannot do (`/tmp`, `-- requires:`, C helpers, the programs that
/// codegen refuses on AArch64). It holds every program of the Windows list
/// and the programs of sockets and the event loop that Windows lacks.
#[test]
fn the_macos_program_list_names_portable_run_tests() {
    fn entries(file: &str) -> Vec<String> {
        read(file)
            .lines()
            .map(|l| l.split('#').next().unwrap().trim().to_string())
            .filter(|l| !l.is_empty())
            .collect()
    }
    let list = entries("tests/cirkalang/macos-smoke.txt");
    assert!((40..=80).contains(&list.len()), "{} programs", list.len());
    let run = root().join("tests/cirkalang/run");
    for e in &list {
        let src = std::fs::read_to_string(run.join(format!("{e}.cirka")))
            .unwrap_or_else(|err| panic!("{e}: {err}"));
        assert!(run.join(format!("{e}.stdout")).is_file(), "{e}: no .stdout");
        assert!(!run.join(format!("{e}.c")).exists(), "{e}: a C helper");
        for bad in [
            "/tmp",
            "/proc",
            "Std.Process",
            "Std.Os",
            "-- requires:",
            "-- runtime-env:",
        ] {
            assert!(!src.contains(bad), "{e} uses {bad}");
        }
    }
    let mut sorted = list.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), list.len(), "an entry is listed twice");
    // What the Windows list runs, the Mac's does too, and sockets, the
    // event loop and the session channels are added.
    for e in entries("tests/cirkalang/windows-smoke.txt") {
        assert!(list.contains(&e), "{e} is in the Windows list only");
    }
    for e in [
        "v005/async",
        "v005/async_task",
        "v005/http_echo",
        "v005/net_tcp",
        "v005/net_udp",
        "v007/net_recv_empty",
        "v007/session",
        "v007/session_fork",
    ] {
        assert!(list.iter().any(|l| l == e), "{e} is not in the list");
    }
    // The C callbacks and structs by value are refused for AArch64, and
    // the programs of files, processes and signals write under /tmp.
    for e in [
        "v006/extern_callbacks",
        "v006/extern_records",
        "v006/many_params",
        "v005/os_tool",
        "v002/std_fs",
    ] {
        assert!(
            !list.iter().any(|l| l == e),
            "{e} must stay out of the list"
        );
        assert!(
            read("tests/cirkalang/macos-smoke.txt").contains(e),
            "the header must say why {e} is left out"
        );
    }
}

/// The runner works with the shell of macOS (bash 3.2 as `sh`): no feature
/// of newer bash or of GNU tools, and it parses with `sh` and `bash
/// --posix`.
#[test]
fn the_macos_runner_is_posix_sh_and_stays_in_its_directory() {
    let sh = read("scripts/mac-run-tests.sh");
    assert!(sh.starts_with("#!/bin/sh\n"));
    let code: String = sh
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n");
    for refused in [
        "[[",
        "declare ",
        "typeset ",
        "local ",
        "mapfile",
        "readarray",
        "<<",
        "<(",
        ",,}",
        "^^}",
        "${!",
        "date -d",
        "sed -i",
        "stat -c",
        "readlink -f",
        " timeout ",
        "xargs -r",
        "curl",
        "wget",
        "brew ",
        "rm -rf /",
        "$HOME",
        "~/",
    ] {
        assert!(!code.contains(refused), "mac-run-tests.sh uses {refused:?}");
    }
    for want in [
        "uname -m",
        "aarch64-apple-darwin",
        "x86_64-apple-darwin",
        "CIRKA_CLANG",
        "CIRKA_RUNTIME_DIR=$rt",
        "CIRKA_LIB_DIR=$root/lib/cirkalang",
        "alarm $t",
        "kill 9",
        "cmp -s",
        "CIRKA_LEAK_CHECK=1 CIRKA_STATS=1",
        "a limit of the code generator",
        "objects leaked|cirka debug runtime|leak check skipped|caf_held mismatch",
        "is not supported on macOS yet",
        "\"$root\"/_remote/?*",
        "mac-run-tests: $total run: $passed passed, $failed failed, $skipped skipped",
    ] {
        assert!(sh.contains(want), "mac-run-tests.sh lacks {want:?}");
    }
    for shell in ["sh", "bash"] {
        let mut cmd = Command::new(shell);
        if shell == "bash" {
            cmd.arg("--posix");
        }
        let r = cmd
            .arg("-n")
            .arg(root().join("scripts/mac-run-tests.sh"))
            .output();
        let Ok(r) = r else { continue };
        assert!(
            r.status.success(),
            "{shell} -n: {}",
            String::from_utf8_lossy(&r.stderr)
        );
    }
    // The message the skip and the failures look for are the runtime's and
    // codegen's.
    let sys = read("crates/cirka-runtime/src/sys/mod.rs");
    assert!(sys.contains("pub const OS_NAME: &str = \"macOS\";"));
    assert!(sys.contains("b\" is not supported on \""));
    let codegen = read("crates/cirka-codegen-llvm/src/lib.rs");
    assert!(codegen.contains("(a limit of the code generator"));
}

fn put(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// `put` for a script that a test starts: the test process never opens the
/// file (BUG-0355).
fn put_executable(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    cirka_integration::write_executable(&p, text, 0o755);
}

/// A `cirka` that builds a shell script in place of a program: it prints
/// `<program>.prog` and what it reads, and exits with `<program>.rc`.
const FAKE_CIRKA: &str = r##"#!/bin/sh
if [ "$1" = --version ]; then echo "CirkaLang vfake"; exit 0; fi
[ "$1" = build ] || exit 9
shift
out=; src=; rt=; syn=
while [ $# -gt 0 ]; do
    case $1 in
        -o) out=$2; shift ;;
        --runtime=*) rt=${1#--runtime=} ;;
        --syntax=*) syn=${1#--syntax=} ;;
        --build-dir=*) ;;
        *) src=$1 ;;
    esac
    shift
done
echo "build ${src##*/} rt=$rt syn=$syn cwd=$PWD rtdir=$CIRKA_RUNTIME_DIR clang=$CIRKA_CLANG lib=$CIRKA_LIB_DIR tmp=$TMPDIR" >> "$TMPDIR/fake.log"
case $src in
    *refused*) echo "error: target t: extern x is not supported yet (a limit of the code generator for this target, not an error in the program)" >&2; exit 1 ;;
    *broken*) echo "error[E0001]: bad program" >&2; exit 1 ;;
esac
base=${src%.cirka}
{
    echo '#!/bin/sh'
    echo 'echo "env $CIRKA_LEAK_CHECK $CIRKA_STATS" >&2'
    case $src in
        *leaky* | *panics*) if [ "$rt" = debug ]; then echo 'echo "cirka: 3 objects leaked" >&2'; fi ;;
        *cafmis*) if [ "$rt" = debug ]; then echo 'echo "cirka: caf_held mismatch: walk 3, live objects 5" >&2'; fi ;;
        *hang*) echo '(sleep 3; : > "$TMPDIR/late") & exec sleep 30' ;;
    esac
    echo 'cat'
    echo "cat '$base.prog' 2>/dev/null"
    echo "exit \$(cat '$base.rc' 2>/dev/null || echo 0)"
} > "$out"
chmod +x "$out"
"##;

/// A checkout in a temporary directory for the runner: the runner (with its
/// check for macOS and its time limit of 60 s replaced, so that it runs
/// here and the test of the limit is short), a list of programs and the
/// artifact `cross-macos` with the fake `cirka`.
fn mac_checkout(name: &str) -> Tmp {
    let co = fresh(name);
    let script = read("scripts/mac-run-tests.sh");
    let check = "[ \"$(uname -s)\" = Darwin ] || die \"this runs on macOS only\"";
    assert!(script.contains(check));
    assert!(script.contains("with_timeout 60 env"));
    let script = script
        .replace(check, "true")
        .replace("with_timeout 60 env", "with_timeout 2 env");
    put(&co, "scripts/mac-run-tests.sh", &script);
    std::fs::create_dir_all(co.join("lib/cirkalang")).unwrap();
    let programs: [(&str, &[(&str, &str)]); 13] = [
        (
            "ok",
            &[
                ("cirka", "-- syntax: legacy\nmain\n"),
                ("prog", "hello\n"),
                ("stdout", "hello\n"),
            ],
        ),
        (
            "differ",
            &[("cirka", "x\n"), ("prog", "left\n"), ("stdout", "right\n")],
        ),
        (
            "code",
            &[("cirka", "x\n"), ("rc", "3\n"), ("exitcode", "3\n")],
        ),
        ("code2", &[("cirka", "x\n"), ("rc", "1\n")]),
        (
            "osdep",
            &[
                ("cirka", "x\n"),
                ("prog", "mac\n"),
                ("stdout", "linux\n"),
                ("macos.stdout", "mac\n"),
            ],
        ),
        (
            "stdin",
            &[("cirka", "x\n"), ("stdin", "in\n"), ("stdout", "in\n")],
        ),
        ("refused", &[("cirka", "x\n")]),
        ("broken", &[("cirka", "x\n")]),
        (
            "leaky",
            &[("cirka", "x\n"), ("prog", "x\n"), ("stdout", "x\n")],
        ),
        (
            "cafmis",
            &[("cirka", "x\n"), ("prog", "x\n"), ("stdout", "x\n")],
        ),
        // Ends with 1 (as `panic` does) and reports objects alive: not a
        // leak, as in the harness.
        (
            "panics",
            &[("cirka", "x\n"), ("rc", "1\n"), ("exitcode", "1\n")],
        ),
        ("needs", &[("cirka", "-- requires: z3\nx\n")]),
        ("hang", &[("cirka", "x\n")]),
    ];
    for (name, files) in programs {
        for (ext, text) in files {
            put(&co, &format!("tests/cirkalang/run/v1/{name}.{ext}"), text);
        }
    }
    put(
        &co,
        "tests/list.txt",
        "# a comment\nv1/ok\nv1/differ # trailing\nv1/code\nv1/code2\nv1/osdep\nv1/stdin\n\
         v1/refused\nv1/broken\nv1/leaky\nv1/cafmis\nv1/panics\nv1/needs\nv1/hang\nv1/missing\nv1/bad name\n\
         ../x\nv1/q'uote\n",
    );
    for t in ["aarch64-apple-darwin", "x86_64-apple-darwin"] {
        put(&co, &format!("art/rt/{t}/libcirka_rt.a"), "!<arch>\n");
        put(&co, &format!("art/rt/{t}/debug/libcirka_rt.a"), "!<arch>\n");
    }
    put_executable(&co, "art/cirka", FAKE_CIRKA);
    put_executable(&co, "bin/clang", "#!/bin/sh\necho \"fake clang 1.0\"\n");
    co
}

/// Runs the runner of `co` with `args`: status, stdout, stderr.
fn mac_run(co: &Path, args: &[&str]) -> (i32, String, String) {
    let r = Command::new("sh")
        .arg("scripts/mac-run-tests.sh")
        .args(args)
        .current_dir(co)
        .env("CIRKA_CLANG", co.join("bin/clang"))
        .output()
        .unwrap();
    (
        r.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&r.stdout).into_owned(),
        String::from_utf8_lossy(&r.stderr).into_owned(),
    )
}

/// The runner builds each program with both runtimes, compares the output
/// bytes and the exit code, skips what codegen refuses, fails a leak
/// report, a bad entry and a timeout, and writes only into its directory
/// (checked with a fake `cirka` and `clang`, under `sh` of this host).
#[test]
fn the_macos_runner_builds_runs_compares_and_counts() {
    let co = mac_checkout("mac-runner");
    let (code, out, err) = mac_run(&co, &["_remote/t/", "art", "tests/list.txt"]);
    assert_eq!(code, 1, "{out}\n{err}");
    for want in [
        "pass  v1_ok (0)\n",
        "pass  v1_ok-debug (0)\n",
        "fail  v1_differ (0): stdout differs from tests/cirkalang/run/v1/differ.stdout\n",
        "pass  v1_code (3)\n",
        "fail  v1_code2 (1): exit code 1 (expected 0)\n",
        "pass  v1_osdep (0)\n",
        "pass  v1_stdin (0)\n",
        "skip  v1_refused (build): error: target t: extern x is not supported yet",
        "fail  v1_broken (build): build failed with exit code 1: error[E0001]: bad program\n",
        "pass  v1_leaky (0)\n",
        "fail  v1_leaky-debug (0): runtime report: cirka: 3 objects leaked\n",
        "pass  v1_cafmis (0)\n",
        "fail  v1_cafmis-debug (0): runtime report: cirka: caf_held mismatch: walk 3, live objects 5\n",
        "pass  v1_panics (1)\n",
        "pass  v1_panics-debug (1)\n",
        "fail  v1_needs (none): the program has a -- requires:",
        "fail  v1_hang (142): exit code 142 (timed out) (expected 0)\n",
        "fail  v1_missing (none): the list names v1/missing, but ",
        "fail  v1/bad name (none): bad entry in the list",
        "fail  ../x (none): bad entry in the list",
        "fail  v1/q'uote (none): bad entry in the list",
        "mac-run-tests: 31 run: 12 passed, 17 failed, 2 skipped (results in ",
    ] {
        assert!(out.contains(want), "no {want:?} in\n{out}\n{err}");
    }
    // The watchdog killed the process group of `v1_hang`: the child that
    // the program started does not write its file a second after the
    // time limit (the debug run of the program took 2 s more).
    assert!(
        !co.join("_remote/t/tmp/late").exists(),
        "a child of the program that timed out kept running"
    );
    assert!(out.contains("mac-run-tests: target "), "{out}");
    assert!(out.contains("CirkaLang vfake"), "{out}");
    assert!(out.contains("fake clang 1.0"), "{out}");
    // Where things are: the results, the log of the fake `cirka` (the
    // arguments and the environment it was given), and nothing left of the
    // programs that passed.
    let work = co.join("_remote/t");
    let summary = std::fs::read_to_string(work.join("results/summary.tsv")).unwrap();
    assert!(summary.starts_with("name\texit\tresult\treason\n"));
    assert_eq!(summary.lines().count(), 32, "{summary}");
    assert!(work.join("results/v1_ok.stdout").is_file());
    assert_eq!(
        std::fs::read_to_string(work.join("results/v1_stdin.stdout")).unwrap(),
        "in\n"
    );
    assert!(
        std::fs::read_to_string(work.join("results/v1_ok.stderr"))
            .unwrap()
            .contains("env 1 1"),
        "CIRKA_LEAK_CHECK and CIRKA_STATS"
    );
    assert!(!work.join("bin/v1_ok").exists());
    assert!(work.join("bin/v1_differ").exists());
    let real = co.canonicalize().unwrap();
    let log = std::fs::read_to_string(work.join("tmp/fake.log")).unwrap();
    let work_real = work.canonicalize().unwrap();
    let triple = if std::env::consts::ARCH == "aarch64" {
        "aarch64-apple-darwin"
    } else {
        "x86_64-apple-darwin"
    };
    for want in [
        "build ok.cirka rt=release syn=legacy ".to_string(),
        "build ok.cirka rt=debug syn=legacy ".to_string(),
        "build differ.cirka rt=release syn= ".to_string(),
        format!("cwd={} ", work_real.display()),
        format!("rtdir={}/art/rt/{triple} ", real.display()),
        format!("clang={}/bin/clang ", co.display()),
        format!("lib={}/lib/cirkalang ", real.display()),
        format!("tmp={}/tmp\n", work_real.display()),
    ] {
        assert!(log.contains(&want), "no {want:?} in\n{log}");
    }
    // A filter, and the exit status 0 when everything passes.
    let (code, out, err) = mac_run(&co, &["_remote/f", "art", "tests/list.txt", "v1/ok"]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(out.contains("mac-run-tests: 2 run: 2 passed, 0 failed, 0 skipped"));
    let (code, _, err) = mac_run(&co, &["_remote/f", "art", "tests/list.txt", "nomatch"]);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("nothing ran"), "{err}");
}

/// The runner refuses a work directory outside `_remote/`, a list outside
/// the checkout and an artifact without the runtime, before it builds.
#[test]
fn the_macos_runner_refuses_paths_outside_its_directories() {
    let co = mac_checkout("mac-runner-guards");
    let other = fresh("mac-runner-other");
    put(&other, "list.txt", "v1/ok\n");
    let outside_work = other.join("work");
    let outside_list = other.join("list.txt");
    let cases: [(Vec<&str>, &str); 6] = [
        (
            vec![outside_work.to_str().unwrap(), "art", "tests/list.txt"],
            "must be a directory under",
        ),
        (
            vec!["_remote", "art", "tests/list.txt"],
            "must be a directory under",
        ),
        (vec!["_remote/a/../b", "art", "tests/list.txt"], "has '..'"),
        (
            vec!["_remote/t", "art", outside_list.to_str().unwrap()],
            "must be a file of the checkout",
        ),
        (
            vec!["_remote/t", "no-such-dir", "tests/list.txt"],
            "no artifact directory",
        ),
        (vec!["_remote/t", "art"], "usage:"),
    ];
    for (args, why) in cases {
        let (code, out, err) = mac_run(&co, &args);
        assert_eq!(code, 2, "{args:?}: {out}\n{err}");
        assert!(err.contains(why), "{args:?}: {err}");
        assert!(!out.contains("pass "), "{args:?}: {out}");
    }
    assert!(!other.join("work").exists(), "nothing is made outside");
    std::fs::remove_file(co.join("art/rt/x86_64-apple-darwin/debug/libcirka_rt.a")).unwrap();
    std::fs::remove_file(co.join("art/rt/aarch64-apple-darwin/debug/libcirka_rt.a")).unwrap();
    let (code, _, err) = mac_run(&co, &["_remote/t", "art", "tests/list.txt"]);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("debug/libcirka_rt.a"), "{err}");
}

// ---- the windowed apps of the games (FEAT-0338, 22-games-2d.md §10, §12.1.1) ----

/// Every `Main.cirka` of a `gui/<kind>` app (`sdl` or `headless`) under
/// `apps/`.
fn game_mains(kind: &str) -> Vec<PathBuf> {
    fn walk(dir: &Path, suffix: &str, out: &mut Vec<PathBuf>) {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                walk(&p, suffix, out);
            } else if p.ends_with(suffix) {
                out.push(p);
            }
        }
    }
    let mut mains = Vec::new();
    walk(
        &root().join("apps"),
        &format!("gui/{kind}/src/Main.cirka"),
        &mut mains,
    );
    mains
}

/// Every `Main.cirka` of a `gui/sdl` app under `apps/`.
fn windowed_game_mains() -> Vec<PathBuf> {
    game_mains("sdl")
}

/// The source text without its comment lines (`--`).
fn without_comments(text: &str) -> String {
    text.lines()
        .filter(|l| !l.trim_start().starts_with("--"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Rule 2 of 22-games-2d.md §9.3: a `Main.cirka` of a game's app runs its
/// game through `Game.Run.withEnvironment`, so that `CIRKA_GAME_FRAMES` and
/// `CIRKA_GAME_PNG` work (an unattended run, §10). `None` when it does,
/// else what is wrong.
fn environment_problem(main_text: &str) -> Option<String> {
    let code = without_comments(main_text);
    if !code.contains("R.withEnvironment env") && !code.contains("Run.withEnvironment env") {
        return Some("does not run through Game.Run.withEnvironment".to_string());
    }
    if !code.contains("fn main(env : Cap Environment)") {
        return Some("main does not take the Environment capability".to_string());
    }
    None
}

/// Rule 3 of §9.3: a `gui/headless` app has the `reference` mode, which
/// writes the CPU's reference picture: its `Main.cirka` dispatches the word
/// `reference`, and the module `Headless.Reference` renders with
/// `Game.Test.render` (the CPU, no GPU) and writes a PNG. `None` when it
/// does, else what is wrong.
fn reference_problem(main_text: &str, reference_text: Option<&str>) -> Option<String> {
    let code = without_comments(main_text);
    if !code.contains("\"reference\"") || !code.contains("Reference.reference") {
        return Some("main has no `reference` mode".to_string());
    }
    let Some(reference) = reference_text else {
        return Some("no Headless/Reference.cirka".to_string());
    };
    let module = without_comments(reference);
    if !module.contains("T.render") || !module.contains("I.png") || !module.contains("I.writeBytes")
    {
        return Some("Headless.Reference does not render and write a PNG".to_string());
    }
    None
}

/// A windowed app of the games never asks for the validation layer: MoltenVK
/// and most players' machines have none, and `Vulkan.options` makes the
/// start fail where it is missing. The headless apps validate. A static
/// check of the sources (comments left out): no `gui/sdl` app calls
/// `Vulkan.options`, and each makes its options with `MkOptions ... False`.
#[test]
fn the_windowed_game_apps_never_ask_for_the_validation_layer() {
    let mains = windowed_game_mains();
    assert!(
        mains
            .iter()
            .any(|p| p.ends_with("solitaire/gui/sdl/src/Main.cirka")),
        "the solitaire's windowed app is among {mains:?}"
    );
    assert!(
        mains
            .iter()
            .any(|p| p.ends_with("chess/gui/sdl/src/Main.cirka")),
        "the chess's windowed app is among {mains:?}"
    );
    assert!(
        mains
            .iter()
            .any(|p| p.ends_with("shooter/gui/sdl/src/Main.cirka")),
        "the shooter's windowed app is among {mains:?}"
    );
    assert!(
        mains
            .iter()
            .any(|p| p.ends_with("dungeon/gui/sdl/src/Main.cirka")),
        "the roguelike's windowed app is among {mains:?}"
    );
    assert!(
        mains
            .iter()
            .any(|p| p.ends_with("bullet-hell/gui/sdl/src/Main.cirka")),
        "the bullet-hell shooter's windowed app is among {mains:?}"
    );
    assert!(
        mains
            .iter()
            .any(|p| p.ends_with("platformer/gui/sdl/src/Main.cirka")),
        "the side-scrolling platformer's windowed app is among {mains:?}"
    );
    assert!(
        mains
            .iter()
            .any(|p| p.ends_with("mahjong/gui/sdl/src/Main.cirka")),
        "the mahjong's windowed app is among {mains:?}"
    );
    for m in &mains {
        let text = std::fs::read_to_string(m).unwrap();
        let code: String = text
            .lines()
            .filter(|l| !l.trim_start().starts_with("--"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !code.contains("Vk.options") && !code.contains("Vulkan.options"),
            "{} asks for the validation layer",
            m.display()
        );
        assert!(
            code.lines()
                .any(|l| l.contains("MkOptions") && l.trim_end().ends_with("False;")),
            "{} makes its options with MkOptions ... False",
            m.display()
        );
    }
}

/// Rule 2 of §9.3 for every `gui/sdl` and `gui/headless` app under `apps/`
/// (at least the solitaire's, the chess's, the shooter's, the roguelike's,
/// the bullet-hell shooter's, the side-scrolling platformer's and the
/// mahjong's of each), and the checker itself on samples: a good `main`, one without
/// `withEnvironment`, one that only mentions it in a comment, and one that
/// does not take the capability. A later game cannot forget the environment.
#[test]
fn the_game_apps_run_through_the_environment() {
    let good = "-- a comment\nfn main(env : Cap Environment) -> IO () do {\n  e <- R.withEnvironment env su;\n  pure ()\n}\n";
    assert_eq!(environment_problem(good), None);
    let missing = "fn main(env : Cap Environment) -> IO () do {\n  R.run su a g 1\n}\n";
    assert!(
        environment_problem(missing)
            .unwrap()
            .contains("withEnvironment")
    );
    let commented = "-- R.withEnvironment env su\nfn main(env : Cap Environment) -> IO () do {\n  R.run su a g 1\n}\n";
    assert!(environment_problem(commented).is_some());
    let no_capability = "fn main() -> IO () do {\n  e <- R.withEnvironment env su;\n  pure ()\n}\n";
    assert!(
        environment_problem(no_capability)
            .unwrap()
            .contains("capability")
    );
    for kind in ["sdl", "headless"] {
        let mains = game_mains(kind);
        for game in [
            "solitaire",
            "chess",
            "shooter",
            "dungeon",
            "bullet-hell",
            "platformer",
            "mahjong",
        ] {
            assert!(
                mains
                    .iter()
                    .any(|p| p.ends_with(format!("{game}/gui/{kind}/src/Main.cirka"))),
                "the {game}'s gui/{kind} app is among {mains:?}"
            );
        }
        for m in &mains {
            let text = std::fs::read_to_string(m).unwrap();
            assert_eq!(environment_problem(&text), None, "{}", m.display());
        }
    }
}

/// Rule 3 of §9.3 for every `gui/headless` app under `apps/` (at least the
/// solitaire's, the chess's, the shooter's, the roguelike's, the bullet-hell
/// shooter's, the side-scrolling platformer's and the mahjong's), and the
/// checker on samples: a good pair, a `main` without the mode, a `main` that
/// only names it in a comment, a missing module, and a module that does not
/// write a PNG.
#[test]
fn the_headless_game_apps_have_the_reference_mode() {
    let main = "if (x == \"reference\") {\n  Reference.reference rest\n} else { scripted env }\n";
    let module = "fn picture() { T.render a v sc }\nfn w(pic) { I.writeBytes path (I.png pic) }\n";
    assert_eq!(reference_problem(main, Some(module)), None);
    assert!(
        reference_problem("scripted env\n", Some(module))
            .unwrap()
            .contains("no `reference` mode")
    );
    assert!(
        reference_problem(
            "-- \"reference\" Reference.reference\nscripted env\n",
            Some(module)
        )
        .is_some()
    );
    assert!(
        reference_problem(main, None)
            .unwrap()
            .contains("no Headless/Reference.cirka")
    );
    assert!(
        reference_problem(main, Some("fn picture() { T.render a v sc }\n"))
            .unwrap()
            .contains("write a PNG")
    );
    let mains = game_mains("headless");
    for game in [
        "solitaire",
        "chess",
        "shooter",
        "dungeon",
        "bullet-hell",
        "platformer",
        "mahjong",
    ] {
        assert!(
            mains
                .iter()
                .any(|p| p.ends_with(format!("{game}/gui/headless/src/Main.cirka"))),
            "the {game}'s gui/headless app is among {mains:?}"
        );
    }
    for m in &mains {
        let text = std::fs::read_to_string(m).unwrap();
        let reference = std::fs::read_to_string(m.with_file_name("Headless/Reference.cirka")).ok();
        assert_eq!(
            reference_problem(&text, reference.as_deref()),
            None,
            "{}",
            m.display()
        );
    }
}

// ---- the shooter's replay (FEAT-0340, 22-games-2d.md §12.2.1) ----

/// What the core and the replay app of the shooter, and the two modules of
/// the common layer that they use, must not name outside comments: floating
/// point, the system's random numbers, the clock, the environment and the
/// GPU or window (22-games-2d.md §12.2.1, "the same output on Windows and
/// arm64").
const SHOOTER_FORBIDDEN: [&str; 9] = [
    "Float",
    "toFloat",
    "floor",
    "Std.Random",
    "Std.Time",
    "Std.Env",
    "Cap Clock",
    "Gui",
    "Vulkan",
];

/// The modules that they may import (`Shooter.*` and `Replay.*` too); the
/// replay app may also import `SHOOTER_APP_IMPORTS`.
const SHOOTER_IMPORTS: [&str; 3] = ["Data.String", "Game.Random", "Game.Hash"];
const SHOOTER_APP_IMPORTS: [&str; 2] = ["Std.IO", "Std.Process"];

/// What the sources of one game's replay may name and import: the names it
/// must not have outside comments, the modules it may import, the prefixes
/// of its own modules, and the modules that only its replay app may import.
struct IntegerRules {
    forbidden: &'static [&'static str],
    imports: &'static [&'static str],
    prefixes: &'static [&'static str],
    app_imports: &'static [&'static str],
}

/// The shooter's table (22-games-2d.md §12.2.1).
const SHOOTER_RULES: IntegerRules = IntegerRules {
    forbidden: &SHOOTER_FORBIDDEN,
    imports: &SHOOTER_IMPORTS,
    prefixes: &["Shooter.", "Replay."],
    app_imports: &SHOOTER_APP_IMPORTS,
};

/// The source text with its comments left out: each line up to `--`
/// outside a string literal.
fn code_of(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let mut in_string = false;
        let mut escaped = false;
        let mut prev = ' ';
        let mut cut = line.len();
        for (i, c) in line.char_indices() {
            if in_string {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    in_string = false;
                }
            } else if c == '"' {
                in_string = true;
            } else if c == '-' && prev == '-' {
                cut = i - 1;
                break;
            }
            prev = if in_string { ' ' } else { c };
        }
        out.push_str(&line[..cut]);
        out.push('\n');
    }
    out
}

/// Whether `word` occurs in `code` as a whole name: not inside a longer
/// name (`ShooterGui` does not hold `Gui`, `Gui.Headless` does).
fn names(code: &str, word: &str) -> bool {
    let is_name = |c: char| c.is_alphanumeric() || c == '_' || c == '\'';
    code.match_indices(word).any(|(i, _)| {
        let before = code[..i].chars().next_back();
        let after = code[i + word.len()..].chars().next();
        !before.is_some_and(is_name) && !after.is_some_and(is_name)
    })
}

/// The problems of one source file of a game's replay under the game's
/// `rules` (`app`: of the replay app, which may also import
/// `rules.app_imports`): the forbidden names and the imports outside the
/// allowed table, each as `<what>`. Empty when there are none.
fn integer_only_problems(text: &str, rules: &IntegerRules, app: bool) -> Vec<String> {
    let code = code_of(text);
    let mut problems = Vec::new();
    for w in rules.forbidden {
        if names(&code, w) {
            problems.push(format!("names `{w}`"));
        }
    }
    for line in code.lines() {
        let Some(rest) = line.trim_start().strip_prefix("import ") else {
            continue;
        };
        let module: String = rest
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '.' || *c == '_')
            .collect();
        let allowed = rules.imports.contains(&module.as_str())
            || rules.prefixes.iter().any(|p| module.starts_with(p))
            || (app && rules.app_imports.contains(&module.as_str()));
        if !allowed {
            problems.push(format!("imports `{module}`"));
        }
    }
    problems
}

/// The `.cirka` files under `dir`, sorted.
fn cirka_files(dir: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<PathBuf> = entries.map(|e| e.unwrap().path()).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|e| e == "cirka") {
                out.push(p);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, &mut out);
    out
}

/// The core and the replay app of the shooter compute with integers only,
/// so that a replay prints the same lines and hash on Linux, Windows and
/// arm64 (22-games-2d.md §12.2.1): `apps/games-core/shooter/src/**`,
/// `apps/games-core/shooter/cui/src/**` and `Game/{Random,Hash}.cirka` of
/// the common layer name nothing of `SHOOTER_FORBIDDEN` outside comments
/// and import only the allowed modules. The checker is tried on samples
/// first (a planted violation fails it, one in a comment does not), and
/// the sources must be there: a missing core or app fails the test.
#[test]
fn the_shooter_replay_uses_integers_only() {
    let good = "module Shooter.X;\n\n-- toFloat in a comment, import Gui;\nimport Game.Random as Rnd;\nimport Shooter.Units;\nfn f(s : String) -> String { s ++ \"--\" } -- Float\n";
    assert_eq!(
        integer_only_problems(good, &SHOOTER_RULES, false),
        Vec::<String>::new()
    );
    // A `--` in a string does not start a comment.
    let after_string = "fn f() -> String { \"--\" }\nfn g(s : String) -> String { s ++ \"--\" ++ s } fn h() -> Float { 1.0 }\n";
    assert_eq!(
        integer_only_problems(after_string, &SHOOTER_RULES, false),
        vec!["names `Float`".to_string()]
    );
    let float = "import Shooter.Units;\nfn f(x : Int) -> Float { toFloat x }\n";
    assert_eq!(
        integer_only_problems(float, &SHOOTER_RULES, false),
        vec!["names `Float`".to_string(), "names `toFloat`".to_string()]
    );
    let clock = "fn now(erased c : Cap Clock) -> IO Int { pure 0 }\n";
    assert_eq!(
        integer_only_problems(clock, &SHOOTER_RULES, false),
        vec!["names `Cap Clock`".to_string()]
    );
    let gui = "import Gui.Headless as H;\nimport ShooterGui.Art;\n";
    let problems = integer_only_problems(gui, &SHOOTER_RULES, false);
    assert!(
        problems.contains(&"names `Gui`".to_string()),
        "{problems:?}"
    );
    assert!(
        problems.contains(&"imports `Gui.Headless`".to_string()),
        "{problems:?}"
    );
    assert!(
        problems.contains(&"imports `ShooterGui.Art`".to_string()),
        "{problems:?}"
    );
    assert!(
        !problems.iter().any(|p| p == "names `ShooterGui`"),
        "{problems:?}"
    );
    let io = "import Std.IO (getLine);\nimport Std.Process (exitWith);\n";
    assert_eq!(
        integer_only_problems(io, &SHOOTER_RULES, true),
        Vec::<String>::new()
    );
    assert_eq!(
        integer_only_problems(io, &SHOOTER_RULES, false),
        vec![
            "imports `Std.IO`".to_string(),
            "imports `Std.Process`".to_string()
        ]
    );
    let env = "import Std.Env (args);\n";
    assert_eq!(
        integer_only_problems(env, &SHOOTER_RULES, true),
        vec![
            "names `Std.Env`".to_string(),
            "imports `Std.Env`".to_string()
        ]
    );

    let core = cirka_files(&root().join("apps/games-core/shooter/src"));
    let app = cirka_files(&root().join("apps/games-core/shooter/cui/src"));
    for want in [
        "Shooter/Units.cirka",
        "Shooter/Rules.cirka",
        "Shooter/Digest.cirka",
    ] {
        assert!(
            core.iter().any(|p| p.ends_with(want)),
            "the shooter's core has {want}: {core:?}"
        );
    }
    for want in ["Main.cirka", "Replay/Script.cirka", "Replay/Report.cirka"] {
        assert!(
            app.iter().any(|p| p.ends_with(want)),
            "the shooter's replay app has {want}: {app:?}"
        );
    }
    let game = root().join("lib/cirkalang/game/Game");
    let mut files: Vec<(PathBuf, bool)> = core.into_iter().map(|p| (p, false)).collect();
    files.extend(app.into_iter().map(|p| (p, true)));
    files.push((game.join("Random.cirka"), false));
    files.push((game.join("Hash.cirka"), false));
    for (path, is_app) in &files {
        let text =
            std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(
            integer_only_problems(&text, &SHOOTER_RULES, *is_app),
            Vec::<String>::new(),
            "{}",
            path.display()
        );
    }
}

// ---- the bullet-hell shooter's replay (FEAT-0342, 22-games-2d.md §12.2.2) ----

/// What the core and the replay app of the bullet-hell shooter, and
/// `Game/Hash.cirka`, must not name outside comments: the shooter's list and
/// also `Game.Random` (its patterns and waves are data) and `Data.Array` (its
/// sine table is worked out by a rule).
const BULLET_HELL_FORBIDDEN: [&str; 11] = [
    "Float",
    "toFloat",
    "floor",
    "Std.Random",
    "Std.Time",
    "Std.Env",
    "Cap Clock",
    "Gui",
    "Vulkan",
    "Game.Random",
    "Data.Array",
];

/// The bullet-hell shooter's table (22-games-2d.md §12.2.2): `Data.String`,
/// `Game.Hash`, `BulletHell.*` and `Replay.*`, and `Std.IO` and
/// `Std.Process` in the replay app.
const BULLET_HELL_RULES: IntegerRules = IntegerRules {
    forbidden: &BULLET_HELL_FORBIDDEN,
    imports: &["Data.String", "Game.Hash"],
    prefixes: &["BulletHell.", "Replay."],
    app_imports: &SHOOTER_APP_IMPORTS,
};

/// The core and the replay app of the bullet-hell shooter compute with
/// integers only, so that a replay prints the same lines and hash on Linux,
/// Windows and arm64 (22-games-2d.md §12.2.2): `apps/games-core/bullet-hell/src/**`,
/// `apps/games-core/bullet-hell/cui/src/**` and `Game/Hash.cirka` of the
/// common layer name nothing of `BULLET_HELL_FORBIDDEN` outside comments and
/// import only the allowed modules. The checker is tried on samples first
/// (planted violations fail it, what the shooter may import but this game
/// may not among them), and the sources must be there: a missing module of
/// the core or the app fails the test.
#[test]
fn the_bullet_hell_replay_uses_integers_only() {
    let rules = &BULLET_HELL_RULES;
    let good = "module BulletHell.X;\n\n-- Game.Random and Float in a comment\nimport Data.String as S;\nimport Game.Hash (fnvInts);\nimport BulletHell.Units;\nfn f(s : String) -> String { s ++ \"--\" } -- Data.Array\n";
    assert_eq!(
        integer_only_problems(good, rules, false),
        Vec::<String>::new()
    );
    let random = "import Game.Random as Rnd;\nimport Shooter.Units;\n";
    assert_eq!(
        integer_only_problems(random, rules, false),
        vec![
            "names `Game.Random`".to_string(),
            "imports `Game.Random`".to_string(),
            "imports `Shooter.Units`".to_string()
        ]
    );
    // The shooter's table allows the same import.
    assert_eq!(
        integer_only_problems("import Game.Random as Rnd;\n", &SHOOTER_RULES, false),
        Vec::<String>::new()
    );
    let array = "import Data.Array as A;\nfn f(x : Int) -> Float { toFloat x }\n";
    assert_eq!(
        integer_only_problems(array, rules, false),
        vec![
            "names `Float`".to_string(),
            "names `toFloat`".to_string(),
            "names `Data.Array`".to_string(),
            "imports `Data.Array`".to_string()
        ]
    );
    let gui = "import BulletHellGui.Art;\nimport Vulkan.Sprite;\n";
    assert_eq!(
        integer_only_problems(gui, rules, false),
        vec![
            "names `Vulkan`".to_string(),
            "imports `BulletHellGui.Art`".to_string(),
            "imports `Vulkan.Sprite`".to_string()
        ]
    );
    let io = "import Std.IO (getLine);\nimport Std.Process (exitWith);\n";
    assert_eq!(integer_only_problems(io, rules, true), Vec::<String>::new());
    assert_eq!(
        integer_only_problems(io, rules, false),
        vec![
            "imports `Std.IO`".to_string(),
            "imports `Std.Process`".to_string()
        ]
    );

    let core = cirka_files(&root().join("apps/games-core/bullet-hell/src"));
    let app = cirka_files(&root().join("apps/games-core/bullet-hell/cui/src"));
    for module in [
        "Angle", "Units", "Patterns", "Waves", "World", "Rules", "Setup", "Digest",
    ] {
        let want = format!("BulletHell/{module}.cirka");
        assert!(
            core.iter().any(|p| p.ends_with(&want)),
            "the bullet-hell core has {want}: {core:?}"
        );
    }
    for want in ["Main.cirka", "Replay/Script.cirka", "Replay/Report.cirka"] {
        assert!(
            app.iter().any(|p| p.ends_with(want)),
            "the bullet-hell replay app has {want}: {app:?}"
        );
    }
    let mut files: Vec<(PathBuf, bool)> = core.into_iter().map(|p| (p, false)).collect();
    files.extend(app.into_iter().map(|p| (p, true)));
    files.push((root().join("lib/cirkalang/game/Game/Hash.cirka"), false));
    for (path, is_app) in &files {
        let text =
            std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(
            integer_only_problems(&text, rules, *is_app),
            Vec::<String>::new(),
            "{}",
            path.display()
        );
    }
}

// ---- the side-scrolling platformer's replay (FEAT-0343, 22-games-2d.md §12.2.3) ----

/// What the core and the replay app of the platformer, and the modules of
/// the standard library they use, must not name outside comments: the
/// shooter's list and also `Game.Random` (its levels and enemies are data
/// and rules).
const PLATFORMER_FORBIDDEN: [&str; 10] = [
    "Float",
    "toFloat",
    "floor",
    "Std.Random",
    "Std.Time",
    "Std.Env",
    "Cap Clock",
    "Gui",
    "Vulkan",
    "Game.Random",
];

/// The platformer's table (22-games-2d.md §12.2.3): `Data.String`,
/// `Data.Array` (the boxed grid of the tiles; `Data.Array.Unboxed` is not
/// in it), `Data.Borrow` (which `Data.Array` imports), `Game.Hash`,
/// `Platformer.*` and `Replay.*`, and `Std.IO` and `Std.Process` in the
/// replay app.
const PLATFORMER_RULES: IntegerRules = IntegerRules {
    forbidden: &PLATFORMER_FORBIDDEN,
    imports: &["Data.String", "Data.Array", "Data.Borrow", "Game.Hash"],
    prefixes: &["Platformer.", "Replay."],
    app_imports: &SHOOTER_APP_IMPORTS,
};

/// The core and the replay app of the platformer compute with integers
/// only, so that a replay prints the same lines and hash on Linux, Windows
/// and arm64 (22-games-2d.md §12.2.3): `apps/games-core/platformer/src/**`,
/// `apps/games-core/platformer/cui/src/**`, and `Game/Hash.cirka`,
/// `Data/Array.cirka` and `Data/Borrow.cirka` of the standard library name
/// nothing of `PLATFORMER_FORBIDDEN` outside comments and import only the
/// allowed modules. The checker is tried on samples first (planted
/// violations fail it, `Data.Array.Unboxed` and the bullet-hell's modules
/// among them), and the sources must be there: a missing module of the
/// core or the app fails the test.
#[test]
fn the_platformer_replay_uses_integers_only() {
    let rules = &PLATFORMER_RULES;
    let good = "module Platformer.X;\n\n-- Float and Game.Random in a comment\nimport Data.String as S;\nimport Data.Array as A;\nimport Game.Hash (fnvInts);\nimport Platformer.Units;\nfn f(s : String) -> String { s ++ \"--\" } -- floor\n";
    assert_eq!(
        integer_only_problems(good, rules, false),
        Vec::<String>::new()
    );
    let unboxed = "import Data.Array.Unboxed (UArray, (!));\nimport BulletHell.Units;\n";
    assert_eq!(
        integer_only_problems(unboxed, rules, false),
        vec![
            "imports `Data.Array.Unboxed`".to_string(),
            "imports `BulletHell.Units`".to_string()
        ]
    );
    let random = "import Game.Random as Rnd;\nfn f(x : Int) -> Float { toFloat x }\n";
    assert_eq!(
        integer_only_problems(random, rules, false),
        vec![
            "names `Float`".to_string(),
            "names `toFloat`".to_string(),
            "names `Game.Random`".to_string(),
            "imports `Game.Random`".to_string()
        ]
    );
    let gui = "import PlatformerGui.Art;\nimport Vulkan.Sprite;\nfn now(erased c : Cap Clock) -> IO Int { pure 0 }\n";
    assert_eq!(
        integer_only_problems(gui, rules, false),
        vec![
            "names `Cap Clock`".to_string(),
            "names `Vulkan`".to_string(),
            "imports `PlatformerGui.Art`".to_string(),
            "imports `Vulkan.Sprite`".to_string()
        ]
    );
    let io = "import Std.IO (getLine);\nimport Std.Process (exitWith);\n";
    assert_eq!(integer_only_problems(io, rules, true), Vec::<String>::new());
    assert_eq!(
        integer_only_problems(io, rules, false),
        vec![
            "imports `Std.IO`".to_string(),
            "imports `Std.Process`".to_string()
        ]
    );
    let env = "import Std.Env (args);\n";
    assert_eq!(
        integer_only_problems(env, rules, true),
        vec![
            "names `Std.Env`".to_string(),
            "imports `Std.Env`".to_string()
        ]
    );

    let core = cirka_files(&root().join("apps/games-core/platformer/src"));
    let app = cirka_files(&root().join("apps/games-core/platformer/cui/src"));
    for module in [
        "Units", "Levels", "Tiles", "World", "Rules", "Setup", "Digest",
    ] {
        let want = format!("Platformer/{module}.cirka");
        assert!(
            core.iter().any(|p| p.ends_with(&want)),
            "the platformer core has {want}: {core:?}"
        );
    }
    for want in ["Main.cirka", "Replay/Script.cirka", "Replay/Report.cirka"] {
        assert!(
            app.iter().any(|p| p.ends_with(want)),
            "the platformer replay app has {want}: {app:?}"
        );
    }
    let mut files: Vec<(PathBuf, bool)> = core.into_iter().map(|p| (p, false)).collect();
    files.extend(app.into_iter().map(|p| (p, true)));
    for lib in [
        "game/Game/Hash.cirka",
        "core/Data/Array.cirka",
        "core/Data/Borrow.cirka",
    ] {
        files.push((root().join("lib/cirkalang").join(lib), false));
    }
    for (path, is_app) in &files {
        let text =
            std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(
            integer_only_problems(&text, rules, *is_app),
            Vec::<String>::new(),
            "{}",
            path.display()
        );
    }
}

// ---- scripts/mac-gui-smoke.sh (FEAT-0335) ----

/// The smoke script works with the shell of macOS (bash 3.2 as `sh`): no
/// feature of newer bash or of GNU tools, no network, and it parses with
/// `sh` and `bash --posix`. Its header says that "underrun 0" is not a pass
/// condition (21-gui-input-audio.md §5.5).
#[test]
fn the_macos_smoke_script_is_posix_sh_and_stays_in_its_directory() {
    let sh = read("scripts/mac-gui-smoke.sh");
    assert!(sh.starts_with("#!/bin/sh\n"));
    let code: String = sh
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n");
    for refused in [
        "[[",
        "declare ",
        "typeset ",
        "local ",
        "mapfile",
        "readarray",
        "<<",
        "<(",
        ",,}",
        "^^}",
        "${!",
        "date -d",
        "sed -i",
        "stat -c",
        "readlink -f",
        " timeout ",
        "xargs -r",
        "curl",
        "wget",
        "brew ",
        "rm -rf /",
        "$HOME",
        "~/",
    ] {
        assert!(!code.contains(refused), "mac-gui-smoke.sh uses {refused:?}");
    }
    for want in [
        "uname -m",
        "aarch64-apple-darwin",
        "x86_64-apple-darwin",
        "CIRKA_CLANG",
        "CIRKA_RUNTIME_DIR=$rt",
        "CIRKA_LIB_DIR=$root/lib/cirkalang",
        "\"$root\"/_remote/?*",
        "VULKAN_SDK is not set",
        "SDL_VULKAN_LIBRARY=$work/vulkan/lib/libMoltenVK.dylib",
        "cp \"$mvk_art\" \"$work/vulkan/lib/libMoltenVK.dylib\"",
        "cp \"$mvk_art\" \"$work/vulkan/lib/libvulkan.dylib\"",
        "\"${work:?}/vulkan\"",
        "mac-gui-smoke: Vulkan: $vk_way",
        "\"-L$sdl3\" \"-L$vk_lib\" \"-Wl,-rpath,$sdl3\" \"-Wl,-rpath,$vk_lib\"",
        "CIRKA_LEAK_CHECK=1 CIRKA_STATS=1",
        "run_sample gui_triangle 90 \"$frames\" $no_validation",
        "run_sample gui_audio_tone 30",
        "run_sample gui_input_echo 300",
        "gui_triangle.png",
        "--no-validation",
        "VK_ICD_FILENAMES",
        "VK_LAYER_PATH",
        "alarm $t",
        "kill 9",
        "mac-gui-smoke: built $built of 3; $ran run: $passed passed, $failed failed",
    ] {
        assert!(sh.contains(want), "mac-gui-smoke.sh lacks {want:?}");
    }
    assert!(
        sh.contains("\"underrun 0\" is not a pass\n# condition"),
        "the header says that underrun 0 is not a pass condition"
    );
    for shell in ["sh", "bash"] {
        let mut cmd = Command::new(shell);
        if shell == "bash" {
            cmd.arg("--posix");
        }
        let r = cmd
            .arg("-n")
            .arg(root().join("scripts/mac-gui-smoke.sh"))
            .output();
        let Ok(r) = r else { continue };
        assert!(
            r.status.success(),
            "{shell} -n: {}",
            String::from_utf8_lossy(&r.stderr)
        );
    }
    // The names it builds are the files of tests/cirkalang/gui/, and it
    // links SDL3 and the Vulkan loader by the names the libraries give.
    assert!(sh.contains("samples=\"gui_triangle gui_input_echo gui_audio_tone\""));
    // The solitaire's programs are built and run only when named (FEAT-0338):
    // the windowed app unattended (frames and PNG from the environment), the
    // headless app's reference picture, and the window played by a person.
    // The chess's are the same three under their own names (FEAT-0339); the
    // fixed-screen shooter has its window, its reference and its replay app
    // (FEAT-0340); the roguelike has its window and its reference
    // (FEAT-0341); the bullet-hell shooter has its window, its reference,
    // its replay app and its bench (FEAT-0342); the side-scrolling
    // platformer has its window, its reference and its replay app, and no
    // bench (FEAT-0343); the mahjong has its window and its reference
    // (FEAT-0344).
    assert!(sh.contains(
        "games=\"solitaire_sdl solitaire_reference solitaire_play chess_sdl chess_reference chess_play shooter_sdl shooter_reference shooter_replay dungeon_sdl dungeon_reference bullet_hell_sdl bullet_hell_reference bullet_hell_replay bullet_hell_bench platformer_sdl platformer_reference platformer_replay mahjong_sdl mahjong_reference\""
    ));
    assert!(sh.contains("game_dir=apps/games-core/solitaire/gui/sdl"));
    assert!(sh.contains("ref_dir=apps/games-core/solitaire/gui/headless"));
    assert!(sh.contains("chess_dir=apps/games-core/chess/gui/sdl"));
    assert!(sh.contains("chess_ref_dir=apps/games-core/chess/gui/headless"));
    assert!(sh.contains("game_frames=180"));
    assert!(sh.contains("CIRKA_GAME_PNG=$rs_dir/$rs_name.png"));
    assert!(sh.contains(
        "solitaire_sdl | chess_sdl | shooter_sdl | dungeon_sdl | bullet_hell_sdl | \\\n                platformer_sdl | mahjong_sdl)"
    ));
    assert!(sh.contains("solitaire_sdl) run_sample solitaire_sdl 120 ;;"));
    assert!(sh.contains("solitaire_play) run_sample solitaire_play 300 ;;"));
    assert!(sh.contains("run_sample solitaire_reference 120 reference "));
    assert!(sh.contains("chess_sdl) run_sample chess_sdl 120 ;;"));
    assert!(sh.contains("chess_play) run_sample chess_play 300 ;;"));
    assert!(sh.contains("run_sample chess_reference 120 reference "));
    assert!(sh.contains("shooter_dir=apps/games-core/shooter/gui/sdl"));
    assert!(sh.contains("shooter_ref_dir=apps/games-core/shooter/gui/headless"));
    assert!(sh.contains("shooter_cui_dir=apps/games-core/shooter/cui"));
    assert!(sh.contains("run_sample shooter_sdl 120\n"));
    assert!(sh.contains(
        "run_sample shooter_reference 120 reference \"$work/runs/$name/$name.png\" 1 \"$shooter_steps\""
    ));
    assert!(sh.contains("shooter_replay) run_replay shooter_replay \"$shooter_cui_dir\" ;;"));
    assert!(sh.contains("grep -v '^cirka-stats:'"));
    assert!(sh.contains("rr_tsv=$work/results/$rr_name.tsv"));
    assert!(sh.contains("dungeon_dir=apps/games-core/dungeon/gui/sdl"));
    assert!(sh.contains("dungeon_ref_dir=apps/games-core/dungeon/gui/headless"));
    assert!(sh.contains("dungeon_sdl) run_sample dungeon_sdl 120 ;;"));
    assert!(
        sh.contains("run_sample dungeon_reference 120 reference \"$work/runs/$name/$name.png\"\n")
    );
    // The bullet-hell shooter's: the window and its reference the shooter's
    // way (the steps of the window's last line), the replay app on its cases,
    // and the bench built with -O2, run with 600 frames and, when that
    // fails, with `cpu` (FEAT-0342).
    assert!(sh.contains("bullet_hell_dir=apps/games-core/bullet-hell/gui/sdl"));
    assert!(sh.contains("bullet_hell_ref_dir=apps/games-core/bullet-hell/gui/headless"));
    assert!(sh.contains("bullet_hell_cui_dir=apps/games-core/bullet-hell/cui"));
    assert!(sh.contains("bullet_hell_bench_dir=bench/bullet-hell"));
    assert!(sh.contains("run_sample bullet_hell_sdl 120\n"));
    assert!(sh.contains(
        "run_sample bullet_hell_reference 120 reference \"$work/runs/$name/$name.png\" 1 \"$bullet_hell_steps\""
    ));
    assert!(
        sh.contains(
            "bullet_hell_replay) run_replay bullet_hell_replay \"$bullet_hell_cui_dir\" ;;"
        )
    );
    assert!(sh.contains("bullet_hell_bench) run_bench ;;"));
    assert!(sh.contains("bs_opt=-O2"));
    assert!(sh.contains("\"$work/bin/bullet_hell_bench\" 600 cpu"));
    assert!(sh.contains("$work/results/bullet_hell_bench.txt"));
    // The side-scrolling platformer's: the window and its reference the
    // bullet-hell's way, and the replay app on its cases (FEAT-0343).
    assert!(sh.contains("platformer_dir=apps/games-core/platformer/gui/sdl"));
    assert!(sh.contains("platformer_ref_dir=apps/games-core/platformer/gui/headless"));
    assert!(sh.contains("platformer_cui_dir=apps/games-core/platformer/cui"));
    assert!(sh.contains("run_sample platformer_sdl 120\n"));
    assert!(sh.contains(
        "run_sample platformer_reference 120 reference \"$work/runs/$name/$name.png\" 1 \"$platformer_steps\""
    ));
    assert!(
        sh.contains("platformer_replay) run_replay platformer_replay \"$platformer_cui_dir\" ;;")
    );
    assert!(!sh.contains("platformer_bench"));
    // The mahjong's: the window and its reference the roguelike's way (no
    // steps), and no replay app, bench or name to play (FEAT-0344).
    assert!(sh.contains("mahjong_dir=apps/games-core/mahjong/gui/sdl"));
    assert!(sh.contains("mahjong_ref_dir=apps/games-core/mahjong/gui/headless"));
    assert!(sh.contains("mahjong_sdl) run_sample mahjong_sdl 120 ;;"));
    assert!(
        sh.contains("run_sample mahjong_reference 120 reference \"$work/runs/$name/$name.png\"\n")
    );
    assert!(!sh.contains("mahjong_replay"));
    assert!(!sh.contains("mahjong_play"));
    assert!(!sh.contains("mahjong_bench"));
    for dir in ["gui/sdl", "gui/headless"] {
        assert!(
            root()
                .join(format!("apps/games-core/mahjong/{dir}/cirka.toml"))
                .is_file(),
            "{dir}"
        );
    }
    for dir in ["gui/sdl", "gui/headless", "cui"] {
        assert!(
            root()
                .join(format!("apps/games-core/platformer/{dir}/cirka.toml"))
                .is_file(),
            "{dir}"
        );
    }
    for name in ["gui_triangle", "gui_input_echo", "gui_audio_tone"] {
        assert!(
            root()
                .join(format!("tests/cirkalang/gui/{name}.cirka"))
                .is_file()
        );
    }
    // The frames and the flag it passes are the sample's arguments.
    let triangle = read("tests/cirkalang/gui/gui_triangle.cirka");
    assert!(triangle.contains("\"--no-validation\""));
    assert!(triangle.contains("gui_triangle.png"));
}

/// A `cirka` that builds a shell script in place of a sample: it logs its
/// arguments, fails for the sample named by FAKE_BREAK, and the script it
/// makes logs what it is given and what it must not run, writes the PNG of
/// gui_triangle (not with FAKE_NO_PNG) and exits 3 when FAKE_FAIL names it.
const FAKE_GUI_CIRKA: &str = r##"#!/bin/sh
if [ "$1" = --version ]; then echo "CirkaLang vfake"; exit 0; fi
[ "$1" = build ] || exit 9
shift
echo "build $*" >> "$TMPDIR/fake.log"
out=; src=
while [ $# -gt 0 ]; do
    case $1 in
        -o) out=$2; shift ;;
        -*) ;;
        *) src=$1 ;;
    esac
    shift
done
name=${src##*/}
# A sample is a file of tests/cirkalang/gui/; a project of apps/ is a
# directory, named for the program that it is built to.
case $name in *.cirka) name=${name%.cirka} ;; *) name=${out##*/} ;; esac
if [ "${FAKE_BREAK-}" = "$name" ]; then echo "error[E0001]: bad program" >&2; exit 1; fi
{
    echo '#!/bin/sh'
    echo "[ \"\${FAKE_FAIL-}\" = $name ] && exit 3"
    case $name in
        gui_triangle)
            echo 'echo "frames $*"'
            echo 'echo "args $*" >> "$TMPDIR/prog.log"'
            echo 'echo "sdl=${SDL_VULKAN_LIBRARY-unset} sdk=${VULKAN_SDK-unset} layers=${VK_INSTANCE_LAYERS-unset} mvk=${MVK_CONFIG_LOG_LEVEL-unset} icd=${VK_ICD_FILENAMES-unset}" > "$TMPDIR/env.log"'
            echo 'case ${FAKE_NO_PNG-} in "") printf png > gui_triangle.png ;; esac'
            ;;
        gui_audio_tone)
            echo 'echo "underrun 7"'
            echo 'echo audio >> "$TMPDIR/prog.log"'
            ;;
        gui_input_echo)
            echo 'echo "echo ran" >> "$TMPDIR/prog.log"'
            ;;
        solitaire_sdl | chess_sdl | shooter_sdl | dungeon_sdl | bullet_hell_sdl | platformer_sdl | mahjong_sdl)
            echo 'echo "sdl frames=${CIRKA_GAME_FRAMES-unset} png=${CIRKA_GAME_PNG-unset} args=$*" >> "$TMPDIR/game.log"'
            echo 'case ${FAKE_NO_GAME_PNG-} in "") printf gamepng > "$CIRKA_GAME_PNG" ;; esac'
            if [ "$name" = shooter_sdl ]; then
                echo 'case ${FAKE_NO_STEPS-} in "") echo "shooter-sdl: seed 1, steps 171, score 0" ;; esac'
            fi
            if [ "$name" = bullet_hell_sdl ]; then
                echo 'case ${FAKE_NO_STEPS-} in "") echo "bullet-hell-sdl: wave 1, steps 233, score 0" ;; esac'
            fi
            if [ "$name" = platformer_sdl ]; then
                echo 'case ${FAKE_NO_STEPS-} in "") echo "platformer-sdl: level 1, steps 177, score 0" ;; esac'
            fi
            ;;
        bullet_hell_bench)
            echo 'echo "bench frames=${CIRKA_GAME_FRAMES-unset} args=$*" >> "$TMPDIR/game.log"'
            echo 'case "$*" in *cpu*) ;; *) [ -z "${FAKE_BENCH_NO_GPU-}" ] || { echo "no GPU here" >&2; exit 4; } ;; esac'
            echo 'echo "${FAKE_BENCH_STDOUT-heaviest: fake line}"'
            echo 'echo "bench: bullet-hell total (us): median 1, p99 2, max 3, frames over 8000: 0" >&2'
            ;;
        shooter_replay | bullet_hell_replay | platformer_replay)
            echo 'echo "replay frames=${CIRKA_GAME_FRAMES-unset} args=$*" >> "$TMPDIR/game.log"'
            echo 'cat'
            echo 'echo "args=$*"'
            echo 'echo "cirka-stats: allocs=1" >&2'
            echo 'echo "replay error" >&2'
            echo '[ "$#" = 0 ] || exit 2'
            ;;
        solitaire_play | chess_play)
            echo 'echo "play frames=${CIRKA_GAME_FRAMES-unset} png=${CIRKA_GAME_PNG-unset} args=$*" >> "$TMPDIR/game.log"'
            ;;
        solitaire_reference | chess_reference | shooter_reference | dungeon_reference | bullet_hell_reference | platformer_reference | mahjong_reference)
            echo 'echo "reference frames=${CIRKA_GAME_FRAMES-unset} png=${CIRKA_GAME_PNG-unset} args=$*" >> "$TMPDIR/game.log"'
            echo 'case ${FAKE_NO_GAME_PNG-} in "") printf refpng > "$2" ;; esac'
            ;;
    esac
    echo 'exit 0'
} > "$out"
chmod +x "$out"
"##;

/// A checkout for the smoke script (its check for macOS replaced, so that
/// it runs here): the script, the three samples, the artifact `cross-macos`
/// with the fake `cirka`, the runtime for both triples and `sdl3/`, a fake
/// Vulkan SDK without the validation layer, and a fake `clang`.
fn gui_smoke_checkout(name: &str) -> Tmp {
    let co = fresh(name);
    let script = read("scripts/mac-gui-smoke.sh");
    let check = "[ \"$(uname -s)\" = Darwin ] || die \"this runs on macOS only\"";
    assert!(script.contains(check));
    put(
        &co,
        "scripts/mac-gui-smoke.sh",
        &script.replace(check, "true"),
    );
    std::fs::create_dir_all(co.join("lib/cirkalang")).unwrap();
    for n in ["gui_triangle", "gui_input_echo", "gui_audio_tone"] {
        put(&co, &format!("tests/cirkalang/gui/{n}.cirka"), "x\n");
    }
    for t in ["aarch64-apple-darwin", "x86_64-apple-darwin"] {
        put(&co, &format!("art/rt/{t}/libcirka_rt.a"), "!<arch>\n");
    }
    put_executable(&co, "art/cirka", FAKE_GUI_CIRKA);
    put(&co, "art/sdl3/libSDL3.dylib", "x");
    put(&co, "art/sdl3/SDL3.framework/Versions/A/SDL3", "x");
    put(&co, "vk/lib/libvulkan.1.dylib", "x");
    put(&co, "vk/share/vulkan/icd.d/MoltenVK_icd.json", "{}");
    put_executable(&co, "bin/clang", "#!/bin/sh\necho \"fake clang 1.0\"\n");
    co
}

/// Runs the smoke script of `co` with `args`, with the fake Vulkan SDK
/// unless `sdk` is None, and `env` set: status, stdout, stderr.
fn gui_smoke(
    co: &Path,
    sdk: Option<&str>,
    env: &[(&str, &str)],
    args: &[&str],
) -> (i32, String, String) {
    let mut cmd = Command::new("sh");
    cmd.arg("scripts/mac-gui-smoke.sh")
        .args(args)
        .current_dir(co)
        .env("CIRKA_CLANG", co.join("bin/clang"))
        .env_remove("VULKAN_SDK")
        .env_remove("VK_ICD_FILENAMES")
        .env_remove("VK_DRIVER_FILES")
        .env_remove("VK_LAYER_PATH")
        .env_remove("SDL_VULKAN_LIBRARY")
        .env_remove("CIRKA_GUI_FRAMES");
    if let Some(sdk) = sdk {
        // The script uses the path as it is given: the real one, as the
        // artifact's, so that the log can be compared.
        cmd.env("VULKAN_SDK", co.canonicalize().unwrap().join(sdk));
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    let r = cmd.output().unwrap();
    (
        r.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&r.stdout).into_owned(),
        String::from_utf8_lossy(&r.stderr).into_owned(),
    )
}

/// The smoke script builds the three samples with SDL3 from the artifact and
/// the Vulkan loader of the SDK, runs the triangle and the tone (the echo only
/// when named), judges the exit code and the PNG and never the output
/// (`underrun 7` passes), and keeps its results in its directory.
#[test]
fn the_macos_smoke_script_builds_runs_and_judges_the_exit_codes() {
    let co = gui_smoke_checkout("mac-gui-smoke");
    let real = co.canonicalize().unwrap();
    let (code, out, err) = gui_smoke(&co, Some("vk"), &[], &["_remote/g/", "art"]);
    assert_eq!(code, 0, "{out}\n{err}");
    for want in [
        "pass  gui_triangle (0)\n",
        "pass  gui_audio_tone (0)\n",
        "mac-gui-smoke: built 3 of 3; 2 run: 2 passed, 0 failed",
    ] {
        assert!(out.contains(want), "no {want:?} in\n{out}");
    }
    assert!(
        !out.contains("gui_input_echo ("),
        "the echo is not run: {out}"
    );
    let work = co.join("_remote/g");
    let results = work.join("results");
    // The SDK way: its own loader, nothing of MoltenVK's is copied, and the
    // line and the results name the SDK.
    let sdk_line = format!(
        "mac-gui-smoke: Vulkan: the SDK at {}/vk (no validation layer: --no-validation)\n",
        real.display()
    );
    assert!(out.contains(&sdk_line), "{out}");
    assert!(
        std::fs::read_to_string(results.join("vulkan.txt"))
            .unwrap()
            .starts_with("Vulkan: the SDK at ")
    );
    assert!(!work.join("vulkan").exists());
    assert!(!out.contains("unset inherited"), "{out}");
    let env_log = std::fs::read_to_string(work.join("tmp/env.log")).unwrap();
    assert!(
        env_log.starts_with(&format!(
            "sdl=unset sdk={r}/vk layers=unset mvk=unset icd={r}/vk/share/vulkan/icd.d/MoltenVK_icd.json",
            r = real.display()
        )),
        "{env_log}"
    );
    assert_eq!(
        std::fs::read_to_string(results.join("gui_audio_tone.stdout")).unwrap(),
        "underrun 7\n"
    );
    assert_eq!(
        std::fs::read_to_string(results.join("gui_triangle.exit")).unwrap(),
        "0\n"
    );
    assert_eq!(
        std::fs::read(results.join("gui_triangle.png")).unwrap(),
        b"png"
    );
    let summary = std::fs::read_to_string(results.join("summary.tsv")).unwrap();
    assert!(
        summary.starts_with("name\texit\tresult\treason\n"),
        "{summary}"
    );
    assert!(summary.contains("gui_triangle\t0\tpass\t"), "{summary}");
    // The build: the runtime of this Mac, SDL3 and the loader on `-L` and in
    // the rpath, one build per sample.
    let log = std::fs::read_to_string(work.join("tmp/fake.log")).unwrap();
    assert_eq!(log.lines().count(), 3, "{log}");
    for want in [
        format!("-L{}/art/sdl3 ", real.display()),
        format!("-L{}/vk/lib ", real.display()),
        format!("-Wl,-rpath,{}/art/sdl3 ", real.display()),
        format!("-Wl,-rpath,{}/vk/lib ", real.display()),
        "--runtime=release ".to_string(),
        "tests/cirkalang/gui/gui_triangle.cirka".to_string(),
    ] {
        assert!(log.contains(&want), "no {want:?} in\n{log}");
    }
    // 120 frames, and no validation layer in this SDK; the tone has none.
    let prog = std::fs::read_to_string(work.join("tmp/prog.log")).unwrap();
    assert!(prog.contains("args 120 --no-validation\n"), "{prog}");
    assert!(
        prog.contains("audio\n") && !prog.contains("echo ran"),
        "{prog}"
    );
    // Named: only the echo (built with the others), run once.
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &[],
        &["_remote/g", "art", "gui_input_echo"],
    );
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(
        out.contains("pass  gui_input_echo (0)\n")
            && out.contains("built 3 of 3; 1 run: 1 passed, 0 failed"),
        "{out}"
    );
    let prog = std::fs::read_to_string(work.join("tmp/prog.log")).unwrap();
    assert_eq!(
        prog, "echo ran\n",
        "the results of an older run are replaced"
    );
    assert!(!results.join("gui_triangle.png").exists());
    // The frames, and a validation layer in the SDK.
    put(
        &co,
        "vk/share/vulkan/explicit_layer.d/VkLayer_khronos_validation.json",
        "{}",
    );
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &[("CIRKA_GUI_FRAMES", "7")],
        &["_remote/g", "art", "gui_triangle"],
    );
    assert_eq!(code, 0, "{out}\n{err}");
    let prog = std::fs::read_to_string(work.join("tmp/prog.log")).unwrap();
    assert_eq!(prog, "args 7\n");
    assert!(!out.contains("no validation layer"), "{out}");
    // Nothing is made outside the work directory.
    let mut made: Vec<String> = std::fs::read_dir(&*co)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    made.sort();
    assert_eq!(
        made,
        ["_remote", "art", "bin", "lib", "scripts", "tests", "vk"]
    );
}

/// With no Vulkan SDK and a `moltenvk/` in the artifact, the script links
/// MoltenVK directly (P4-4f2): two real copies of the library in the work
/// directory (`libMoltenVK.dylib` for dyld, `libvulkan.dylib` for `-lvulkan`),
/// `VULKAN_SDK` and `SDL_VULKAN_LIBRARY` set, `--no-validation`, the
/// inherited `VK_*` and `MVK_*` variables unset (their names are printed, not
/// their values), a stale copy replaced, and the way named in the output and
/// in the results. A set `VULKAN_SDK` still wins.
#[test]
fn the_macos_smoke_script_links_moltenvk_from_the_artifact_without_an_sdk() {
    let co = gui_smoke_checkout("mac-gui-smoke-mvk");
    let real = co.canonicalize().unwrap();
    put(&co, "art/moltenvk/libMoltenVK.dylib", "mvk\n");
    put(&co, "art/moltenvk/LICENSE", "Apache License\n");
    // A copy of an older run, which must not stay.
    put(&co, "_remote/g/vulkan/lib/old.dylib", "old");
    let (code, out, err) = gui_smoke(
        &co,
        None,
        &[
            ("VK_ICD_FILENAMES", "/nowhere/icd.json"),
            ("VK_DRIVER_FILES", "/nowhere/driver.json"),
            ("VK_LAYER_PATH", "/nowhere/layers"),
            ("VK_INSTANCE_LAYERS", "secretlayer"),
            ("MVK_CONFIG_LOG_LEVEL", "7"),
        ],
        &["_remote/g/", "art"],
    );
    assert_eq!(code, 0, "{out}\n{err}");
    let work = co.join("_remote/g");
    let lib = work.join("vulkan/lib");
    assert!(!lib.join("old.dylib").exists(), "the directory is replaced");
    let mut names: Vec<String> = std::fs::read_dir(&lib)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, ["libMoltenVK.dylib", "libvulkan.dylib"]);
    for name in &names {
        let path = lib.join(name);
        assert!(
            std::fs::symlink_metadata(&path).unwrap().is_file(),
            "{name} is a real file"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "mvk\n");
    }
    assert!(
        out.contains("mac-gui-smoke: Vulkan: MoltenVK 1.4.2 from the artifact"),
        "{out}"
    );
    let line = out
        .lines()
        .find(|l| l.starts_with("mac-gui-smoke: unset inherited variables:"))
        .unwrap_or_else(|| panic!("no line of unset names in\n{out}"));
    for name in [
        "VK_ICD_FILENAMES",
        "VK_DRIVER_FILES",
        "VK_LAYER_PATH",
        "VK_INSTANCE_LAYERS",
        "MVK_CONFIG_LOG_LEVEL",
    ] {
        assert!(line.contains(&format!(" {name}")), "{name} in {line}");
    }
    for value in ["secretlayer", "/nowhere"] {
        assert!(
            !out.contains(value) && !err.contains(value),
            "a value was printed: {out}\n{err}"
        );
    }
    let vulkan_txt = std::fs::read_to_string(work.join("results/vulkan.txt")).unwrap();
    assert!(
        vulkan_txt.starts_with("Vulkan: MoltenVK 1.4.2 from the artifact")
            && vulkan_txt.contains("unset inherited variables:")
            && vulkan_txt.contains(" MVK_CONFIG_LOG_LEVEL"),
        "{vulkan_txt}"
    );
    // The samples link the copies and load the same file: -L and the rpath
    // are the copies' directory, and the program sees the variables.
    let log = std::fs::read_to_string(work.join("tmp/fake.log")).unwrap();
    for want in [
        format!("-L{}/_remote/g/vulkan/lib ", real.display()),
        format!("-Wl,-rpath,{}/_remote/g/vulkan/lib ", real.display()),
        format!("-L{}/art/sdl3 ", real.display()),
    ] {
        assert!(log.contains(&want), "no {want:?} in\n{log}");
    }
    let env_log = std::fs::read_to_string(work.join("tmp/env.log")).unwrap();
    assert_eq!(
        env_log,
        format!(
            "sdl={r}/_remote/g/vulkan/lib/libMoltenVK.dylib sdk={r}/_remote/g/vulkan layers=unset mvk=unset icd=unset\n",
            r = real.display()
        )
    );
    let prog = std::fs::read_to_string(work.join("tmp/prog.log")).unwrap();
    assert!(prog.contains("args 120 --no-validation\n"), "{prog}");
    assert!(
        out.contains("built 3 of 3; 2 run: 2 passed, 0 failed"),
        "{out}"
    );
    // A set VULKAN_SDK wins: nothing is copied, and the copies of the
    // earlier run are gone.
    let (code, out, err) = gui_smoke(&co, Some("vk"), &[], &["_remote/g", "art"]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(!work.join("vulkan").exists());
    assert!(out.contains("mac-gui-smoke: Vulkan: the SDK at "), "{out}");
    let env_log = std::fs::read_to_string(work.join("tmp/env.log")).unwrap();
    assert!(env_log.starts_with("sdl=unset "), "{env_log}");
    // Nothing is made outside the work directory.
    let mut made: Vec<String> = std::fs::read_dir(&*co)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    made.sort();
    assert_eq!(
        made,
        ["_remote", "art", "bin", "lib", "scripts", "tests", "vk"]
    );
}

/// The solitaire's programs (FEAT-0338, 22-games-2d.md §10): `solitaire_sdl`
/// runs the windowed app unattended, with CIRKA_GAME_FRAMES=180 and
/// CIRKA_GAME_PNG set by the script whatever the caller has, and passes on
/// the exit code and the PNG; naming it also builds and runs the headless
/// app's reference picture (`reference PATH`), with neither variable;
/// `solitaire_play` is the window played by a person, run only when named,
/// with both variables unset. The pictures go to results/; they are not
/// compared.
#[test]
fn the_macos_smoke_script_runs_the_solitaire_unattended_and_plays_only_when_named() {
    let co = gui_smoke_checkout("mac-gui-smoke-game");
    let real = co.canonicalize().unwrap();
    let r = real.display();
    put(&co, "apps/games-core/solitaire/gui/sdl/cirka.toml", "x\n");
    put(
        &co,
        "apps/games-core/solitaire/gui/headless/cirka.toml",
        "x\n",
    );
    let callers = [
        ("CIRKA_GAME_FRAMES", "5"),
        ("CIRKA_GAME_PNG", "/nowhere/x.png"),
    ];
    let work = co.join("_remote/g");
    let results = work.join("results");
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &callers,
        &["_remote/g", "art", "solitaire_sdl"],
    );
    assert_eq!(code, 0, "{out}\n{err}");
    for want in [
        "pass  solitaire_sdl (0)\n",
        "pass  solitaire_reference (0)\n",
        "mac-gui-smoke: built 3 of 3; 2 run: 2 passed, 0 failed",
    ] {
        assert!(out.contains(want), "no {want:?} in\n{out}");
    }
    assert!(!out.contains("solitaire_play ("), "{out}");
    // The windowed run: the script's frames and PNG, not the caller's; the
    // reference run: no variable, the PNG named as its argument.
    let game_log = std::fs::read_to_string(work.join("tmp/game.log")).unwrap();
    assert_eq!(
        game_log,
        format!(
            "sdl frames=180 png={r}/_remote/g/runs/solitaire_sdl/solitaire_sdl.png args=\n\
             reference frames=unset png=unset args=reference {r}/_remote/g/runs/solitaire_reference/solitaire_reference.png\n"
        )
    );
    assert_eq!(
        std::fs::read(results.join("solitaire_sdl.png")).unwrap(),
        b"gamepng"
    );
    assert_eq!(
        std::fs::read(results.join("solitaire_reference.png")).unwrap(),
        b"refpng"
    );
    // Built with the samples' flags, each under its own name: the windowed
    // app from gui/sdl, the reference from gui/headless.
    let build_log = std::fs::read_to_string(work.join("tmp/fake.log")).unwrap();
    for want in [
        format!("-o {r}/_remote/g/bin/solitaire_sdl {r}/apps/games-core/solitaire/gui/sdl"),
        format!(
            "-o {r}/_remote/g/bin/solitaire_reference {r}/apps/games-core/solitaire/gui/headless"
        ),
        format!("-L{r}/art/sdl3 -L{r}/vk/lib "),
    ] {
        assert!(build_log.contains(&want), "no {want:?} in\n{build_log}");
    }
    assert_eq!(build_log.lines().count(), 5, "{build_log}");
    let summary = std::fs::read_to_string(results.join("summary.tsv")).unwrap();
    assert!(summary.contains("solitaire_sdl\t0\tpass\t"), "{summary}");
    assert!(
        summary.contains("solitaire_reference\t0\tpass\t"),
        "{summary}"
    );

    // Named: the window played by a person, alone; the caller's variables
    // are unset, and no picture is judged.
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &callers,
        &["_remote/g", "art", "solitaire_play"],
    );
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(
        out.contains("pass  solitaire_play (0)\n")
            && out.contains("built 3 of 3; 1 run: 1 passed, 0 failed"),
        "{out}"
    );
    assert_eq!(
        std::fs::read_to_string(work.join("tmp/game.log")).unwrap(),
        "play frames=unset png=unset args=\n"
    );
    assert!(!results.join("solitaire_sdl.png").exists());
    let build_log = std::fs::read_to_string(work.join("tmp/fake.log")).unwrap();
    assert!(
        build_log.contains(&format!(
            "-o {r}/_remote/g/bin/solitaire_play {r}/apps/games-core/solitaire/gui/sdl"
        )),
        "{build_log}"
    );

    // The reference alone does not run the window; the samples' own runs
    // have the variables unset too.
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &callers,
        &["_remote/g", "art", "solitaire_reference", "gui_audio_tone"],
    );
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(out.contains("2 run: 2 passed, 0 failed"), "{out}");
    assert!(!out.contains("solitaire_sdl ("), "{out}");

    // Neither PNG written: both runs fail, though their exit codes are 0.
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &[("FAKE_NO_GAME_PNG", "1")],
        &["_remote/g", "art", "solitaire_sdl"],
    );
    assert_eq!(code, 1, "{out}\n{err}");
    for want in [
        "fail  solitaire_sdl (0): no solitaire_sdl.png\n",
        "fail  solitaire_reference (0): no solitaire_reference.png\n",
        "2 run: 0 passed, 2 failed",
    ] {
        assert!(out.contains(want), "no {want:?} in\n{out}");
    }
    // A windowed run with a bad exit code fails; the reference still runs.
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &[("FAKE_FAIL", "solitaire_sdl")],
        &["_remote/g", "art", "solitaire_sdl"],
    );
    assert_eq!(code, 1, "{out}\n{err}");
    assert!(
        out.contains("fail  solitaire_sdl (3): exit code 3; no solitaire_sdl.png\n")
            && out.contains("pass  solitaire_reference (0)\n"),
        "{out}"
    );
}

/// The chess's programs (FEAT-0339) go the same way as the solitaire's:
/// `chess_sdl` runs the windowed app unattended with CIRKA_GAME_FRAMES=180
/// and its own CIRKA_GAME_PNG, whatever the caller has; naming it also runs
/// `chess_reference` (`reference PATH`, no variable) from gui/headless;
/// `chess_play` is run only when named, with both variables unset. The
/// solitaire's programs are neither built nor run for them.
#[test]
fn the_macos_smoke_script_runs_the_chess_unattended_and_plays_only_when_named() {
    let co = gui_smoke_checkout("mac-gui-smoke-chess");
    let real = co.canonicalize().unwrap();
    let r = real.display();
    put(&co, "apps/games-core/chess/gui/sdl/cirka.toml", "x\n");
    put(&co, "apps/games-core/chess/gui/headless/cirka.toml", "x\n");
    let callers = [
        ("CIRKA_GAME_FRAMES", "5"),
        ("CIRKA_GAME_PNG", "/nowhere/x.png"),
    ];
    let work = co.join("_remote/g");
    let results = work.join("results");
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &callers,
        &["_remote/g", "art", "chess_sdl"],
    );
    assert_eq!(code, 0, "{out}\n{err}");
    for want in [
        "pass  chess_sdl (0)\n",
        "pass  chess_reference (0)\n",
        "mac-gui-smoke: built 3 of 3; 2 run: 2 passed, 0 failed",
    ] {
        assert!(out.contains(want), "no {want:?} in\n{out}");
    }
    assert!(!out.contains("chess_play ("), "{out}");
    assert!(!out.contains("solitaire"), "{out}");
    let game_log = std::fs::read_to_string(work.join("tmp/game.log")).unwrap();
    assert_eq!(
        game_log,
        format!(
            "sdl frames=180 png={r}/_remote/g/runs/chess_sdl/chess_sdl.png args=\n\
             reference frames=unset png=unset args=reference {r}/_remote/g/runs/chess_reference/chess_reference.png\n"
        )
    );
    assert_eq!(
        std::fs::read(results.join("chess_sdl.png")).unwrap(),
        b"gamepng"
    );
    assert_eq!(
        std::fs::read(results.join("chess_reference.png")).unwrap(),
        b"refpng"
    );
    let build_log = std::fs::read_to_string(work.join("tmp/fake.log")).unwrap();
    for want in [
        format!("-o {r}/_remote/g/bin/chess_sdl {r}/apps/games-core/chess/gui/sdl"),
        format!("-o {r}/_remote/g/bin/chess_reference {r}/apps/games-core/chess/gui/headless"),
    ] {
        assert!(build_log.contains(&want), "no {want:?} in\n{build_log}");
    }
    assert_eq!(build_log.lines().count(), 5, "{build_log}");

    // Named: the window played by a person, alone, with both unset.
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &callers,
        &["_remote/g", "art", "chess_play"],
    );
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(
        out.contains("pass  chess_play (0)\n") && out.contains("1 run: 1 passed, 0 failed"),
        "{out}"
    );
    assert_eq!(
        std::fs::read_to_string(work.join("tmp/game.log")).unwrap(),
        "play frames=unset png=unset args=\n"
    );
    assert!(!results.join("chess_sdl.png").exists());

    // No picture written: both runs fail, though their exit codes are 0.
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &[("FAKE_NO_GAME_PNG", "1")],
        &["_remote/g", "art", "chess_sdl"],
    );
    assert_eq!(code, 1, "{out}\n{err}");
    for want in [
        "fail  chess_sdl (0): no chess_sdl.png\n",
        "fail  chess_reference (0): no chess_reference.png\n",
        "2 run: 0 passed, 2 failed",
    ] {
        assert!(out.contains(want), "no {want:?} in\n{out}");
    }
}

/// The fixed-screen shooter's window (FEAT-0340, 22-games-2d.md §12.2.1):
/// `shooter_sdl` runs unattended like the other games' windows, and
/// `shooter_reference` runs after it (also when named first) with the steps
/// that the window's last line gives (`reference PATH 1 K`); named alone it
/// draws the first picture (`1 0`); without the line it fails unrun.
#[test]
fn the_macos_smoke_script_runs_the_shooter_and_its_reference_after_the_steps() {
    let co = gui_smoke_checkout("mac-gui-smoke-shooter");
    let real = co.canonicalize().unwrap();
    let r = real.display();
    put(&co, "apps/games-core/shooter/gui/sdl/cirka.toml", "x\n");
    put(
        &co,
        "apps/games-core/shooter/gui/headless/cirka.toml",
        "x\n",
    );
    let callers = [
        ("CIRKA_GAME_FRAMES", "5"),
        ("CIRKA_GAME_PNG", "/nowhere/x.png"),
    ];
    let work = co.join("_remote/g");
    let results = work.join("results");
    let both = format!(
        "sdl frames=180 png={r}/_remote/g/runs/shooter_sdl/shooter_sdl.png args=\n\
         reference frames=unset png=unset args=reference {r}/_remote/g/runs/shooter_reference/shooter_reference.png 1 171\n"
    );
    for args in [
        &["_remote/g", "art", "shooter_sdl"][..],
        &["_remote/g", "art", "shooter_reference", "shooter_sdl"][..],
    ] {
        let (code, out, err) = gui_smoke(&co, Some("vk"), &callers, args);
        assert_eq!(code, 0, "{args:?}: {out}\n{err}");
        for want in [
            "pass  shooter_sdl (0)\n",
            "pass  shooter_reference (0)\n",
            "mac-gui-smoke: built 3 of 3; 2 run: 2 passed, 0 failed",
        ] {
            assert!(out.contains(want), "{args:?}: no {want:?} in\n{out}");
        }
        assert!(!out.contains("shooter_replay"), "{out}");
        let game_log = std::fs::read_to_string(work.join("tmp/game.log")).unwrap();
        assert_eq!(game_log, both, "{args:?}");
        assert_eq!(
            std::fs::read(results.join("shooter_sdl.png")).unwrap(),
            b"gamepng"
        );
        assert_eq!(
            std::fs::read(results.join("shooter_reference.png")).unwrap(),
            b"refpng"
        );
        let build_log = std::fs::read_to_string(work.join("tmp/fake.log")).unwrap();
        for want in [
            format!("-o {r}/_remote/g/bin/shooter_sdl {r}/apps/games-core/shooter/gui/sdl"),
            format!(
                "-o {r}/_remote/g/bin/shooter_reference {r}/apps/games-core/shooter/gui/headless"
            ),
        ] {
            assert!(build_log.contains(&want), "no {want:?} in\n{build_log}");
        }
        assert_eq!(build_log.lines().count(), 5, "{build_log}");
    }

    // The reference alone: the first picture, no window.
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &callers,
        &["_remote/g", "art", "shooter_reference"],
    );
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(out.contains("1 run: 1 passed, 0 failed"), "{out}");
    assert_eq!(
        std::fs::read_to_string(work.join("tmp/game.log")).unwrap(),
        format!(
            "reference frames=unset png=unset args=reference {r}/_remote/g/runs/shooter_reference/shooter_reference.png 1 0\n"
        )
    );

    // A window without its line of steps: the reference fails, unrun.
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &[("FAKE_NO_STEPS", "1")],
        &["_remote/g", "art", "shooter_sdl"],
    );
    assert_eq!(code, 1, "{out}\n{err}");
    for want in [
        "pass  shooter_sdl (0)\n",
        "fail  shooter_reference (none): no line 'shooter-sdl: seed S, steps K, score C' from shooter_sdl\n",
        "1 run: 1 passed, 1 failed",
    ] {
        assert!(out.contains(want), "no {want:?} in\n{out}");
    }
    assert!(!results.join("shooter_reference.png").exists());
}

/// The roguelike's window (FEAT-0341, 22-games-2d.md §12.1.3): `dungeon_sdl`
/// runs the windowed app with no arguments, unattended like the other games'
/// windows (CIRKA_GAME_FRAMES=180 and its own CIRKA_GAME_PNG, whatever the
/// caller has); naming it also runs `dungeon_reference` after it, the
/// headless app's `reference PATH` with the same defaults and no variable.
/// Named alone, the reference runs alone. There is no replay and no name for
/// a person to play.
#[test]
fn the_macos_smoke_script_runs_the_roguelike_and_its_reference() {
    let co = gui_smoke_checkout("mac-gui-smoke-dungeon");
    let real = co.canonicalize().unwrap();
    let r = real.display();
    put(&co, "apps/games-core/dungeon/gui/sdl/cirka.toml", "x\n");
    put(
        &co,
        "apps/games-core/dungeon/gui/headless/cirka.toml",
        "x\n",
    );
    let callers = [
        ("CIRKA_GAME_FRAMES", "5"),
        ("CIRKA_GAME_PNG", "/nowhere/x.png"),
    ];
    let work = co.join("_remote/g");
    let results = work.join("results");
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &callers,
        &["_remote/g", "art", "dungeon_sdl"],
    );
    assert_eq!(code, 0, "{out}\n{err}");
    for want in [
        "pass  dungeon_sdl (0)\npass  dungeon_reference (0)\n",
        "mac-gui-smoke: built 3 of 3; 2 run: 2 passed, 0 failed",
    ] {
        assert!(out.contains(want), "no {want:?} in\n{out}");
    }
    for other in ["solitaire_", "chess_", "shooter_"] {
        assert!(!out.contains(other), "{other}: {out}");
    }
    let game_log = std::fs::read_to_string(work.join("tmp/game.log")).unwrap();
    assert_eq!(
        game_log,
        format!(
            "sdl frames=180 png={r}/_remote/g/runs/dungeon_sdl/dungeon_sdl.png args=\n\
             reference frames=unset png=unset args=reference {r}/_remote/g/runs/dungeon_reference/dungeon_reference.png\n"
        )
    );
    assert_eq!(
        std::fs::read(results.join("dungeon_sdl.png")).unwrap(),
        b"gamepng"
    );
    assert_eq!(
        std::fs::read(results.join("dungeon_reference.png")).unwrap(),
        b"refpng"
    );
    let build_log = std::fs::read_to_string(work.join("tmp/fake.log")).unwrap();
    for want in [
        format!("-o {r}/_remote/g/bin/dungeon_sdl {r}/apps/games-core/dungeon/gui/sdl"),
        format!("-o {r}/_remote/g/bin/dungeon_reference {r}/apps/games-core/dungeon/gui/headless"),
    ] {
        assert!(build_log.contains(&want), "no {want:?} in\n{build_log}");
    }
    assert_eq!(build_log.lines().count(), 5, "{build_log}");

    // Named alone, the reference runs alone, with no variable.
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &callers,
        &["_remote/g", "art", "dungeon_reference"],
    );
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(
        out.contains("pass  dungeon_reference (0)\n") && out.contains("1 run: 1 passed, 0 failed"),
        "{out}"
    );
    assert!(!out.contains("dungeon_sdl ("), "{out}");
    assert_eq!(
        std::fs::read_to_string(work.join("tmp/game.log")).unwrap(),
        format!(
            "reference frames=unset png=unset args=reference {r}/_remote/g/runs/dungeon_reference/dungeon_reference.png\n"
        )
    );
    assert!(!results.join("dungeon_sdl.png").exists());

    // No picture written: both runs fail, though their exit codes are 0.
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &[("FAKE_NO_GAME_PNG", "1")],
        &["_remote/g", "art", "dungeon_sdl"],
    );
    assert_eq!(code, 1, "{out}\n{err}");
    for want in [
        "fail  dungeon_sdl (0): no dungeon_sdl.png\n",
        "fail  dungeon_reference (0): no dungeon_reference.png\n",
        "2 run: 0 passed, 2 failed",
    ] {
        assert!(out.contains(want), "no {want:?} in\n{out}");
    }

    // No replay and no name to play.
    for name in ["dungeon_play", "dungeon_replay"] {
        let (code, out, err) = gui_smoke(&co, Some("vk"), &[], &["_remote/g", "art", name]);
        assert_eq!(code, 2, "{name}: {out}\n{err}");
        assert!(err.contains(&format!("unknown sample {name}")), "{err}");
    }
}

/// The mahjong's window (FEAT-0344, 22-games-2d.md §12.1.4): `mahjong_sdl`
/// runs the windowed app with no arguments, unattended like the other games'
/// windows (CIRKA_GAME_FRAMES=180 and its own CIRKA_GAME_PNG, whatever the
/// caller has); naming it also runs `mahjong_reference` after it, the
/// headless app's `reference PATH` with the same defaults and no variable.
/// Named alone, the reference runs alone. There is no replay and no name for
/// a person to play.
#[test]
fn the_macos_smoke_script_runs_the_mahjong_and_its_reference() {
    let co = gui_smoke_checkout("mac-gui-smoke-mahjong");
    let real = co.canonicalize().unwrap();
    let r = real.display();
    put(&co, "apps/games-core/mahjong/gui/sdl/cirka.toml", "x\n");
    put(
        &co,
        "apps/games-core/mahjong/gui/headless/cirka.toml",
        "x\n",
    );
    let callers = [
        ("CIRKA_GAME_FRAMES", "5"),
        ("CIRKA_GAME_PNG", "/nowhere/x.png"),
    ];
    let work = co.join("_remote/g");
    let results = work.join("results");
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &callers,
        &["_remote/g", "art", "mahjong_sdl"],
    );
    assert_eq!(code, 0, "{out}\n{err}");
    for want in [
        "pass  mahjong_sdl (0)\npass  mahjong_reference (0)\n",
        "mac-gui-smoke: built 3 of 3; 2 run: 2 passed, 0 failed",
    ] {
        assert!(out.contains(want), "no {want:?} in\n{out}");
    }
    for other in [
        "solitaire_",
        "chess_",
        "shooter_",
        "dungeon_",
        "bullet_hell_",
        "platformer_",
    ] {
        assert!(!out.contains(other), "{other}: {out}");
    }
    let game_log = std::fs::read_to_string(work.join("tmp/game.log")).unwrap();
    assert_eq!(
        game_log,
        format!(
            "sdl frames=180 png={r}/_remote/g/runs/mahjong_sdl/mahjong_sdl.png args=\n\
             reference frames=unset png=unset args=reference {r}/_remote/g/runs/mahjong_reference/mahjong_reference.png\n"
        )
    );
    assert_eq!(
        std::fs::read(results.join("mahjong_sdl.png")).unwrap(),
        b"gamepng"
    );
    assert_eq!(
        std::fs::read(results.join("mahjong_reference.png")).unwrap(),
        b"refpng"
    );
    let build_log = std::fs::read_to_string(work.join("tmp/fake.log")).unwrap();
    for want in [
        format!("-o {r}/_remote/g/bin/mahjong_sdl {r}/apps/games-core/mahjong/gui/sdl"),
        format!("-o {r}/_remote/g/bin/mahjong_reference {r}/apps/games-core/mahjong/gui/headless"),
    ] {
        assert!(build_log.contains(&want), "no {want:?} in\n{build_log}");
    }
    assert_eq!(build_log.lines().count(), 5, "{build_log}");

    // Named alone, the reference runs alone, with no variable.
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &callers,
        &["_remote/g", "art", "mahjong_reference"],
    );
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(
        out.contains("pass  mahjong_reference (0)\n") && out.contains("1 run: 1 passed, 0 failed"),
        "{out}"
    );
    assert!(!out.contains("mahjong_sdl ("), "{out}");
    assert_eq!(
        std::fs::read_to_string(work.join("tmp/game.log")).unwrap(),
        format!(
            "reference frames=unset png=unset args=reference {r}/_remote/g/runs/mahjong_reference/mahjong_reference.png\n"
        )
    );
    assert!(!results.join("mahjong_sdl.png").exists());

    // No picture written: both runs fail, though their exit codes are 0.
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &[("FAKE_NO_GAME_PNG", "1")],
        &["_remote/g", "art", "mahjong_sdl"],
    );
    assert_eq!(code, 1, "{out}\n{err}");
    for want in [
        "fail  mahjong_sdl (0): no mahjong_sdl.png\n",
        "fail  mahjong_reference (0): no mahjong_reference.png\n",
        "2 run: 0 passed, 2 failed",
    ] {
        assert!(out.contains(want), "no {want:?} in\n{out}");
    }

    // No replay and no name to play.
    for name in ["mahjong_play", "mahjong_replay"] {
        let (code, out, err) = gui_smoke(&co, Some("vk"), &[], &["_remote/g", "art", name]);
        assert_eq!(code, 2, "{name}: {out}\n{err}");
        assert!(err.contains(&format!("unknown sample {name}")), "{err}");
    }
}

/// The bullet-hell shooter's window (FEAT-0342, 22-games-2d.md §12.2.2):
/// `bullet_hell_sdl` runs unattended like the other games' windows, and
/// `bullet_hell_reference` runs after it (also when named first) with the
/// steps that the window's last line gives (`reference PATH 1 K`); named
/// alone it draws the first picture (`1 0`); without the line it fails
/// unrun.
#[test]
fn the_macos_smoke_script_runs_the_bullet_hell_and_its_reference_after_the_steps() {
    let co = gui_smoke_checkout("mac-gui-smoke-bullet-hell");
    let real = co.canonicalize().unwrap();
    let r = real.display();
    put(&co, "apps/games-core/bullet-hell/gui/sdl/cirka.toml", "x\n");
    put(
        &co,
        "apps/games-core/bullet-hell/gui/headless/cirka.toml",
        "x\n",
    );
    let callers = [
        ("CIRKA_GAME_FRAMES", "5"),
        ("CIRKA_GAME_PNG", "/nowhere/x.png"),
    ];
    let work = co.join("_remote/g");
    let results = work.join("results");
    let both = format!(
        "sdl frames=180 png={r}/_remote/g/runs/bullet_hell_sdl/bullet_hell_sdl.png args=\n\
         reference frames=unset png=unset args=reference {r}/_remote/g/runs/bullet_hell_reference/bullet_hell_reference.png 1 233\n"
    );
    for args in [
        &["_remote/g", "art", "bullet_hell_sdl"][..],
        &[
            "_remote/g",
            "art",
            "bullet_hell_reference",
            "bullet_hell_sdl",
        ][..],
    ] {
        let (code, out, err) = gui_smoke(&co, Some("vk"), &callers, args);
        assert_eq!(code, 0, "{args:?}: {out}\n{err}");
        for want in [
            "pass  bullet_hell_sdl (0)\n",
            "pass  bullet_hell_reference (0)\n",
            "mac-gui-smoke: built 3 of 3; 2 run: 2 passed, 0 failed",
        ] {
            assert!(out.contains(want), "{args:?}: no {want:?} in\n{out}");
        }
        for other in ["shooter_", "bullet_hell_replay", "bullet_hell_bench"] {
            assert!(!out.contains(other), "{other}: {out}");
        }
        let game_log = std::fs::read_to_string(work.join("tmp/game.log")).unwrap();
        assert_eq!(game_log, both, "{args:?}");
        assert_eq!(
            std::fs::read(results.join("bullet_hell_sdl.png")).unwrap(),
            b"gamepng"
        );
        assert_eq!(
            std::fs::read(results.join("bullet_hell_reference.png")).unwrap(),
            b"refpng"
        );
        let build_log = std::fs::read_to_string(work.join("tmp/fake.log")).unwrap();
        for want in [
            format!("-o {r}/_remote/g/bin/bullet_hell_sdl {r}/apps/games-core/bullet-hell/gui/sdl"),
            format!(
                "-o {r}/_remote/g/bin/bullet_hell_reference {r}/apps/games-core/bullet-hell/gui/headless"
            ),
        ] {
            assert!(build_log.contains(&want), "no {want:?} in\n{build_log}");
        }
        assert!(!build_log.contains("-O2"), "{build_log}");
        assert_eq!(build_log.lines().count(), 5, "{build_log}");
    }

    // The reference alone: the first picture, no window.
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &callers,
        &["_remote/g", "art", "bullet_hell_reference"],
    );
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(out.contains("1 run: 1 passed, 0 failed"), "{out}");
    assert_eq!(
        std::fs::read_to_string(work.join("tmp/game.log")).unwrap(),
        format!(
            "reference frames=unset png=unset args=reference {r}/_remote/g/runs/bullet_hell_reference/bullet_hell_reference.png 1 0\n"
        )
    );

    // A window without its line of steps: the reference fails, unrun.
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &[("FAKE_NO_STEPS", "1")],
        &["_remote/g", "art", "bullet_hell_sdl"],
    );
    assert_eq!(code, 1, "{out}\n{err}");
    for want in [
        "pass  bullet_hell_sdl (0)\n",
        "fail  bullet_hell_reference (none): no line 'bullet-hell-sdl: wave W, steps K, score C' from bullet_hell_sdl\n",
        "1 run: 1 passed, 1 failed",
    ] {
        assert!(out.contains(want), "no {want:?} in\n{out}");
    }
    assert!(!results.join("bullet_hell_reference.png").exists());

    // No name for a person to play.
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &[],
        &["_remote/g", "art", "bullet_hell_play"],
    );
    assert_eq!(code, 2, "{out}\n{err}");
    assert!(err.contains("unknown sample bullet_hell_play"), "{err}");
}

/// The bullet-hell shooter's replay app (FEAT-0342) is built from
/// apps/games-core/bullet-hell/cui and run on each case of its tests/cases/
/// as the shooter's is, in its own directory and with its own results file;
/// naming it does not run the shooter's.
#[test]
fn the_macos_smoke_script_replays_the_bullet_hell_cases() {
    let co = gui_smoke_checkout("mac-gui-smoke-bullet-hell-replay");
    let real = co.canonicalize().unwrap();
    let r = real.display();
    put(&co, "apps/games-core/bullet-hell/cui/cirka.toml", "x\n");
    let cases = "apps/games-core/bullet-hell/cui/tests/cases";
    put(&co, &format!("{cases}/plain.args"), "");
    put(&co, &format!("{cases}/plain.stdin"), "hit\n");
    put(&co, &format!("{cases}/plain.stdout"), "hit\nargs=\n");
    put(&co, &format!("{cases}/badargs.args"), "x\n");
    put(&co, &format!("{cases}/badargs.stdout"), "args=x\n");
    put(&co, &format!("{cases}/badargs.exitcode"), "2\n");
    let work = co.join("_remote/g");
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &[("CIRKA_GAME_FRAMES", "5")],
        &["_remote/g", "art", "bullet_hell_replay"],
    );
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(
        out.contains("pass  bullet_hell_replay (0): 2 cases passed\n")
            && out.contains("built 3 of 3; 1 run: 1 passed, 0 failed"),
        "{out}"
    );
    assert!(!out.contains("shooter_replay"), "{out}");
    assert_eq!(
        std::fs::read_to_string(work.join("results/bullet_hell_replay.tsv")).unwrap(),
        "case\tresult\nbadargs\tpass\nplain\tpass\n"
    );
    assert!(!work.join("results/shooter_replay.tsv").exists());
    assert_eq!(
        std::fs::read_to_string(work.join("tmp/game.log")).unwrap(),
        "replay frames=unset args=x\nreplay frames=unset args=\n"
    );
    let build_log = std::fs::read_to_string(work.join("tmp/fake.log")).unwrap();
    assert!(
        build_log.contains(&format!(
            "-o {r}/_remote/g/bin/bullet_hell_replay {r}/apps/games-core/bullet-hell/cui"
        )),
        "{build_log}"
    );
    // A case that differs fails the run.
    put(&co, &format!("{cases}/plain.stdout"), "other\n");
    let (code, out, _) = gui_smoke(
        &co,
        Some("vk"),
        &[],
        &["_remote/g", "art", "bullet_hell_replay"],
    );
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains(
            "fail  bullet_hell_replay (1): 1 of 2 cases failed, the first plain (standard output)"
        ),
        "{out}"
    );
}

/// The bullet-hell shooter's bench (FEAT-0342, 22-games-2d.md §12.2.2):
/// `bullet_hell_bench` builds bench/bullet-hell with -O2 and the release
/// runtime and runs it with `600` and no variable of the game. It passes on
/// exit code 0 and the standard output of `expect`; both streams go to
/// results/bullet_hell_bench.txt. When the first run exits with another
/// code, `600 cpu` runs too and the result is a failure that names the GPU
/// layer's exit code and its first line.
#[test]
fn the_macos_smoke_script_runs_the_bullet_hell_bench_and_falls_back_to_cpu() {
    let co = gui_smoke_checkout("mac-gui-smoke-bullet-hell-bench");
    let real = co.canonicalize().unwrap();
    let r = real.display();
    put(&co, "bench/bullet-hell/cirka.toml", "x\n");
    put(&co, "bench/bullet-hell/expect", "heaviest: fake line\n");
    let callers = [
        ("CIRKA_GAME_FRAMES", "5"),
        ("CIRKA_GAME_PNG", "/nowhere/x.png"),
    ];
    let work = co.join("_remote/g");
    let results = work.join("results");
    let named = &["_remote/g", "art", "bullet_hell_bench"][..];

    // The run passes: one run, with 600 and no variable of the game.
    let (code, out, err) = gui_smoke(&co, Some("vk"), &callers, named);
    assert_eq!(code, 0, "{out}\n{err}");
    for want in [
        "pass  bullet_hell_bench (0): bench: bullet-hell total (us): median 1, p99 2, max 3, frames over 8000: 0\n",
        "built 3 of 3; 1 run: 1 passed, 0 failed",
    ] {
        assert!(out.contains(want), "no {want:?} in\n{out}");
    }
    assert_eq!(
        std::fs::read_to_string(work.join("tmp/game.log")).unwrap(),
        "bench frames=unset args=600\n"
    );
    let build_log = std::fs::read_to_string(work.join("tmp/fake.log")).unwrap();
    assert!(
        build_log.contains(&format!(
            "build -O2 --runtime=release --build-dir={r}/_remote/g/build/bullet_hell_bench"
        )) && build_log.contains(&format!(
            "-o {r}/_remote/g/bin/bullet_hell_bench {r}/bench/bullet-hell"
        )),
        "{build_log}"
    );
    // The other programs are not built with -O2.
    assert_eq!(build_log.matches("-O2").count(), 1, "{build_log}");
    let text = std::fs::read_to_string(results.join("bullet_hell_bench.txt")).unwrap();
    assert!(
        text.starts_with("== bullet_hell_bench 600: exit code 0\n-- standard output\nheaviest: fake line\n-- standard error\nbench: bullet-hell total"),
        "{text}"
    );
    assert!(!text.contains("cpu"), "{text}");

    // Another standard output fails it, with the exit code 0.
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &[("FAKE_BENCH_STDOUT", "heaviest: other")],
        named,
    );
    assert_eq!(code, 1, "{out}\n{err}");
    assert!(
        out.contains(
            "fail  bullet_hell_bench (0): standard output is not bench/bullet-hell/expect\n"
        ),
        "{out}"
    );

    // The GPU layer fails: the cpu run is made and kept, and the result
    // names the failure.
    let (code, out, err) = gui_smoke(&co, Some("vk"), &[("FAKE_BENCH_NO_GPU", "1")], named);
    assert_eq!(code, 1, "{out}\n{err}");
    for want in [
        "fail  bullet_hell_bench (4): the GPU layer failed (exit code 4: no GPU here); with cpu: exit code 0 and the expected standard output\n",
        "1 run: 0 passed, 1 failed",
    ] {
        assert!(out.contains(want), "no {want:?} in\n{out}");
    }
    assert_eq!(
        std::fs::read_to_string(work.join("tmp/game.log")).unwrap(),
        "bench frames=unset args=600\nbench frames=unset args=600 cpu\n"
    );
    let text = std::fs::read_to_string(results.join("bullet_hell_bench.txt")).unwrap();
    for want in [
        "== bullet_hell_bench 600: the GPU layer failed (exit code 4: no GPU here)\n",
        "== bullet_hell_bench 600 cpu: exit code 0\n",
        "-- standard error\nno GPU here\n",
    ] {
        assert!(text.contains(want), "no {want:?} in\n{text}");
    }

    // Both runs fail (here by the exit code 3 of the fake).
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &[("FAKE_FAIL", "bullet_hell_bench")],
        named,
    );
    assert_eq!(code, 1, "{out}\n{err}");
    assert!(
        out.contains("fail  bullet_hell_bench (3): the GPU layer failed (exit code 3); with cpu: exit code 3\n"),
        "{out}"
    );
}

/// The side-scrolling platformer's window (FEAT-0343, 22-games-2d.md
/// §12.2.3): `platformer_sdl` runs unattended like the bullet-hell
/// shooter's window, and `platformer_reference` runs after it (also when
/// named first) with the steps that the window's last line gives
/// (`reference PATH 1 K`); named alone it draws the first picture (`1 0`);
/// without the line it fails unrun. There is no bench name.
#[test]
fn the_macos_smoke_script_runs_the_platformer_and_its_reference_after_the_steps() {
    let co = gui_smoke_checkout("mac-gui-smoke-platformer");
    let real = co.canonicalize().unwrap();
    let r = real.display();
    put(&co, "apps/games-core/platformer/gui/sdl/cirka.toml", "x\n");
    put(
        &co,
        "apps/games-core/platformer/gui/headless/cirka.toml",
        "x\n",
    );
    let callers = [
        ("CIRKA_GAME_FRAMES", "5"),
        ("CIRKA_GAME_PNG", "/nowhere/x.png"),
    ];
    let work = co.join("_remote/g");
    let results = work.join("results");
    let both = format!(
        "sdl frames=180 png={r}/_remote/g/runs/platformer_sdl/platformer_sdl.png args=\n\
         reference frames=unset png=unset args=reference {r}/_remote/g/runs/platformer_reference/platformer_reference.png 1 177\n"
    );
    for args in [
        &["_remote/g", "art", "platformer_sdl"][..],
        &["_remote/g", "art", "platformer_reference", "platformer_sdl"][..],
    ] {
        let (code, out, err) = gui_smoke(&co, Some("vk"), &callers, args);
        assert_eq!(code, 0, "{args:?}: {out}\n{err}");
        for want in [
            "pass  platformer_sdl (0)\n",
            "pass  platformer_reference (0)\n",
            "mac-gui-smoke: built 3 of 3; 2 run: 2 passed, 0 failed",
        ] {
            assert!(out.contains(want), "{args:?}: no {want:?} in\n{out}");
        }
        for other in ["shooter_", "bullet_hell_", "platformer_replay"] {
            assert!(!out.contains(other), "{other}: {out}");
        }
        let game_log = std::fs::read_to_string(work.join("tmp/game.log")).unwrap();
        assert_eq!(game_log, both, "{args:?}");
        assert_eq!(
            std::fs::read(results.join("platformer_sdl.png")).unwrap(),
            b"gamepng"
        );
        assert_eq!(
            std::fs::read(results.join("platformer_reference.png")).unwrap(),
            b"refpng"
        );
        let build_log = std::fs::read_to_string(work.join("tmp/fake.log")).unwrap();
        for want in [
            format!("-o {r}/_remote/g/bin/platformer_sdl {r}/apps/games-core/platformer/gui/sdl"),
            format!(
                "-o {r}/_remote/g/bin/platformer_reference {r}/apps/games-core/platformer/gui/headless"
            ),
        ] {
            assert!(build_log.contains(&want), "no {want:?} in\n{build_log}");
        }
        assert!(!build_log.contains("-O2"), "{build_log}");
        assert_eq!(build_log.lines().count(), 5, "{build_log}");
    }

    // The reference alone: the first picture, no window.
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &callers,
        &["_remote/g", "art", "platformer_reference"],
    );
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(out.contains("1 run: 1 passed, 0 failed"), "{out}");
    assert_eq!(
        std::fs::read_to_string(work.join("tmp/game.log")).unwrap(),
        format!(
            "reference frames=unset png=unset args=reference {r}/_remote/g/runs/platformer_reference/platformer_reference.png 1 0\n"
        )
    );

    // A window without its line of steps: the reference fails, unrun.
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &[("FAKE_NO_STEPS", "1")],
        &["_remote/g", "art", "platformer_sdl"],
    );
    assert_eq!(code, 1, "{out}\n{err}");
    for want in [
        "pass  platformer_sdl (0)\n",
        "fail  platformer_reference (none): no line 'platformer-sdl: level N, steps K, score C' from platformer_sdl\n",
        "1 run: 1 passed, 1 failed",
    ] {
        assert!(out.contains(want), "no {want:?} in\n{out}");
    }
    assert!(!results.join("platformer_reference.png").exists());

    // No name for a person to play, and no bench.
    for name in ["platformer_play", "platformer_bench"] {
        let (code, out, err) = gui_smoke(&co, Some("vk"), &[], &["_remote/g", "art", name]);
        assert_eq!(code, 2, "{name}: {out}\n{err}");
        assert!(err.contains(&format!("unknown sample {name}")), "{err}");
    }
}

/// The side-scrolling platformer's replay app (FEAT-0343) is built from
/// apps/games-core/platformer/cui and run on each case of its tests/cases/
/// as the bullet-hell shooter's is, in its own directory and with its own
/// results file; naming it runs no other replay app.
#[test]
fn the_macos_smoke_script_replays_the_platformer_cases() {
    let co = gui_smoke_checkout("mac-gui-smoke-platformer-replay");
    let real = co.canonicalize().unwrap();
    let r = real.display();
    put(&co, "apps/games-core/platformer/cui/cirka.toml", "x\n");
    let cases = "apps/games-core/platformer/cui/tests/cases";
    put(&co, &format!("{cases}/plain.args"), "");
    put(&co, &format!("{cases}/plain.stdin"), "hold R 3\n");
    put(&co, &format!("{cases}/plain.stdout"), "hold R 3\nargs=\n");
    put(&co, &format!("{cases}/badargs.args"), "x\n");
    put(&co, &format!("{cases}/badargs.stdout"), "args=x\n");
    put(&co, &format!("{cases}/badargs.exitcode"), "2\n");
    let work = co.join("_remote/g");
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &[("CIRKA_GAME_FRAMES", "5")],
        &["_remote/g", "art", "platformer_replay"],
    );
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(
        out.contains("pass  platformer_replay (0): 2 cases passed\n")
            && out.contains("built 3 of 3; 1 run: 1 passed, 0 failed"),
        "{out}"
    );
    assert!(!out.contains("shooter_replay"), "{out}");
    assert!(!out.contains("bullet_hell_replay"), "{out}");
    assert_eq!(
        std::fs::read_to_string(work.join("results/platformer_replay.tsv")).unwrap(),
        "case\tresult\nbadargs\tpass\nplain\tpass\n"
    );
    assert!(!work.join("results/shooter_replay.tsv").exists());
    assert!(!work.join("results/bullet_hell_replay.tsv").exists());
    assert_eq!(
        std::fs::read_to_string(work.join("tmp/game.log")).unwrap(),
        "replay frames=unset args=x\nreplay frames=unset args=\n"
    );
    let build_log = std::fs::read_to_string(work.join("tmp/fake.log")).unwrap();
    assert!(
        build_log.contains(&format!(
            "-o {r}/_remote/g/bin/platformer_replay {r}/apps/games-core/platformer/cui"
        )),
        "{build_log}"
    );
    // A case that differs fails the run.
    put(&co, &format!("{cases}/plain.stdout"), "other\n");
    let (code, out, _) = gui_smoke(
        &co,
        Some("vk"),
        &[],
        &["_remote/g", "art", "platformer_replay"],
    );
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains(
            "fail  platformer_replay (1): 1 of 2 cases failed, the first plain (standard output)"
        ),
        "{out}"
    );
}

/// The shooter's replay app (FEAT-0340, 22-games-2d.md §12.2.1) is built
/// from apps/games-core/shooter/cui and run on each case of its
/// tests/cases/ with the case's standard input and arguments; the standard
/// output and the exit code are compared with `.stdout` and `.exitcode`
/// (empty and 0 without them), and the standard error, without the
/// `cirka-stats:` lines, with `.stderr` when there is one. Each case is a
/// line of results/shooter_replay.tsv; one failing case fails the run.
#[test]
fn the_macos_smoke_script_replays_the_shooter_cases() {
    let co = gui_smoke_checkout("mac-gui-smoke-replay");
    let real = co.canonicalize().unwrap();
    let r = real.display();
    put(&co, "apps/games-core/shooter/cui/cirka.toml", "x\n");
    let cases = "apps/games-core/shooter/cui/tests/cases";
    put(&co, &format!("{cases}/plain.args"), "");
    put(&co, &format!("{cases}/plain.stdin"), "hit\n");
    put(&co, &format!("{cases}/plain.stdout"), "hit\nargs=\n");
    put(&co, &format!("{cases}/badargs.args"), "x\n");
    put(&co, &format!("{cases}/badargs.stdout"), "args=x\n");
    put(&co, &format!("{cases}/badargs.exitcode"), "2\n");
    put(&co, &format!("{cases}/noisy.args"), "");
    put(&co, &format!("{cases}/noisy.stdout"), "args=\n");
    put(&co, &format!("{cases}/noisy.stderr"), "replay error\n");
    put(&co, &format!("{cases}/wrong.args"), "");
    put(&co, &format!("{cases}/wrong.stdout"), "other\n");
    let work = co.join("_remote/g");
    let tsv = work.join("results/shooter_replay.tsv");
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &[("CIRKA_GAME_FRAMES", "5")],
        &["_remote/g", "art", "shooter_replay"],
    );
    assert_eq!(code, 1, "{out}\n{err}");
    for want in [
        "fail  shooter_replay (1): 1 of 4 cases failed, the first wrong (standard output)\n",
        "built 3 of 3; 1 run: 0 passed, 1 failed",
    ] {
        assert!(out.contains(want), "no {want:?} in\n{out}");
    }
    assert_eq!(
        std::fs::read_to_string(&tsv).unwrap(),
        "case\tresult\nbadargs\tpass\nnoisy\tpass\nplain\tpass\nwrong\tfail\n"
    );
    // Each case ran once, with its arguments and no frame limit.
    assert_eq!(
        std::fs::read_to_string(work.join("tmp/game.log")).unwrap(),
        "replay frames=unset args=x\nreplay frames=unset args=\n\
         replay frames=unset args=\nreplay frames=unset args=\n"
    );
    let build_log = std::fs::read_to_string(work.join("tmp/fake.log")).unwrap();
    assert!(
        build_log.contains(&format!(
            "-o {r}/_remote/g/bin/shooter_replay {r}/apps/games-core/shooter/cui"
        )),
        "{build_log}"
    );

    // Without the failing case, the run passes.
    for ext in ["args", "stdout"] {
        std::fs::remove_file(co.join(format!("{cases}/wrong.{ext}"))).unwrap();
    }
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &[],
        &["_remote/g", "art", "shooter_replay"],
    );
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(
        out.contains("pass  shooter_replay (0): 3 cases passed\n")
            && out.contains("1 run: 1 passed, 0 failed"),
        "{out}"
    );

    // A standard error that differs (beyond the stats lines) fails the case.
    put(&co, &format!("{cases}/noisy.stderr"), "another error\n");
    let (code, out, _) = gui_smoke(
        &co,
        Some("vk"),
        &[],
        &["_remote/g", "art", "shooter_replay"],
    );
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("1 of 3 cases failed, the first noisy (standard error)"),
        "{out}"
    );
}

/// A sample that exits with a code, a triangle without its PNG and a build
/// that fails are failures; the other samples still run.
#[test]
fn the_macos_smoke_script_fails_on_a_bad_exit_a_missing_png_and_a_bad_build() {
    let co = gui_smoke_checkout("mac-gui-smoke-fail");
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &[("FAKE_FAIL", "gui_audio_tone")],
        &["_remote/g", "art"],
    );
    assert_eq!(code, 1, "{out}\n{err}");
    assert!(
        out.contains("fail  gui_audio_tone (3): exit code 3\n")
            && out.contains("pass  gui_triangle (0)\n")
            && out.contains("2 run: 1 passed, 1 failed"),
        "{out}"
    );
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &[("FAKE_NO_PNG", "1")],
        &["_remote/g", "art"],
    );
    assert_eq!(code, 1, "{out}\n{err}");
    assert!(
        out.contains("fail  gui_triangle (0): no gui_triangle.png\n"),
        "{out}"
    );
    assert!(!co.join("_remote/g/results/gui_triangle.png").exists());
    let (code, out, err) = gui_smoke(
        &co,
        Some("vk"),
        &[("FAKE_BREAK", "gui_input_echo")],
        &["_remote/g", "art"],
    );
    assert_eq!(code, 1, "{out}\n{err}");
    assert!(
        out.contains("fail  gui_input_echo (build): build failed with exit code 1: error[E0001]: bad program\n")
            && out.contains("built 2 of 3; 2 run: 2 passed, 1 failed"),
        "{out}"
    );
    // A sample that did not build is not run when asked for.
    let (code, out, _) = gui_smoke(
        &co,
        Some("vk"),
        &[("FAKE_BREAK", "gui_input_echo")],
        &["_remote/g", "art", "gui_input_echo"],
    );
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("nothing ran") || out.contains("built 2 of 3; 0 run"),
        "{out}"
    );
}

/// The script stops before it builds when the Vulkan SDK is not named, the
/// artifact has no SDL3, the work directory is outside `_remote/`, the name
/// is not a sample or the frames are not a number.
#[test]
fn the_macos_smoke_script_refuses_what_it_cannot_run() {
    let co = gui_smoke_checkout("mac-gui-smoke-guards");
    let cases: [(Option<&str>, &[(&str, &str)], Vec<&str>, &str); 8] = [
        (None, &[], vec!["_remote/g", "art"], "VULKAN_SDK is not set"),
        (None, &[], vec!["_remote/g", "art"], "the artifact has no "),
        (
            Some("art"),
            &[],
            vec!["_remote/g", "art"],
            "has no lib/libvulkan*.dylib",
        ),
        (
            Some("vk"),
            &[],
            vec!["_remote/g", "art", "gui_other"],
            "unknown sample gui_other",
        ),
        (
            Some("vk"),
            &[],
            vec!["_remote", "art"],
            "must be a directory under",
        ),
        (Some("vk"), &[], vec!["_remote/a/../b", "art"], "has '..'"),
        (
            Some("vk"),
            &[("CIRKA_GUI_FRAMES", "12x")],
            vec!["_remote/g", "art"],
            "must be digits",
        ),
        (Some("vk"), &[], vec!["_remote/g"], "usage:"),
    ];
    for (sdk, env, args, why) in cases {
        let (code, out, err) = gui_smoke(&co, sdk, env, &args);
        assert_eq!(code, 2, "{args:?}: {out}\n{err}");
        assert!(err.contains(why), "{args:?}: {err}");
        assert!(!out.contains("pass "), "{args:?}: {out}");
    }
    assert!(
        !co.join("_remote/g/tmp/fake.log").exists(),
        "nothing was built"
    );
    std::fs::remove_file(co.join("art/sdl3/libSDL3.dylib")).unwrap();
    let (code, _, err) = gui_smoke(&co, Some("vk"), &[], &["_remote/g", "art"]);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("libSDL3.dylib"), "{err}");
    assert!(
        !co.join("_remote/g/tmp/fake.log").exists(),
        "nothing was built"
    );
}

// ---- the mingw form's job and checker (FEAT-0351, D2, unit 2) ----

/// The text of section 4.2 of the distribution design, up to section 4.3.
fn section_4_2() -> String {
    let doc = read("docs/design/23-distribution.md");
    let start = doc.find("### 4.2 ").expect("section 4.2");
    let end = start + doc[start..].find("\n### 4.3 ").expect("section 4.3");
    doc[start..end].to_string()
}

/// The lines of a Dockerfile that are not comments.
fn dockerfile_code(text: &str) -> String {
    text.lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `ci-cross: windows-mingw` is a build of its own, with the entry `tests`
/// 1 (the artifact `cross-windows-mingw-tests`) and `runtime` 1 (FEAT-0347
/// R4 fix 2: `--runtime` outputs the msvc runtime for `dist-products.sh
/// --from`; the checker checks `rt/`), never in
/// `all`, and it may run beside `windows-tests`. The workflow builds it
/// without `--tests` (build-cross.sh refuses it) and checks it with the
/// mingw checker.
#[test]
fn ci_cross_windows_mingw_is_a_build_of_its_own() {
    let p = plan("ci-cross: windows-mingw\nci-shards: none", "ci/run").unwrap();
    assert_eq!(p["cross"], "windows-mingw");
    assert_eq!(matrix_names(&p["cross_matrix"], "os"), ["windows-mingw"]);
    assert_eq!(matrix_names(&p["cross_matrix"], "tests"), ["1"]);
    assert_eq!(matrix_names(&p["cross_matrix"], "runtime"), ["1"]);
    assert!(
        p["cross_matrix"].contains("\"timeout\":120"),
        "{}",
        p["cross_matrix"]
    );
    let p = plan("ci-cross: windows-tests, windows-mingw", "ci/run").unwrap();
    assert_eq!(
        matrix_names(&p["cross_matrix"], "os"),
        ["windows", "windows-mingw"]
    );
    assert_eq!(matrix_names(&p["cross_matrix"], "tests"), ["1", "1"]);
    // windows-tests has the runtime through --tests; windows-mingw through --runtime.
    assert_eq!(matrix_names(&p["cross_matrix"], "runtime"), ["0", "1"]);
    let p = plan("ci-cross: all", "ci/run").unwrap();
    assert_eq!(matrix_names(&p["cross_matrix"], "os"), ["windows", "macos"]);
    let ci = read(".github/workflows/ci.yml");
    // The workflow passes --runtime when the entry says so (every system), and
    // not --tests to windows-mingw.
    assert!(ci.contains("if [ \"$CROSS_RUNTIME\" = 1 ]; then flags+=(--runtime); fi"));
    assert!(ci.contains("windows-mingw --runtime, no Microsoft file"));
    assert!(ci.contains("[ \"$TARGET_OS\" != windows-mingw ]"));
    assert!(ci.contains("if [ \"$TARGET_OS\" = windows-mingw ]; then"));
    assert!(
        ci.contains("check-cross-artifacts.py windows-mingw \"$RUNNER_TEMP/cross/$TARGET_OS\"")
    );
    assert!(ci.contains("--list tests/cirkalang/windows-smoke.txt"));
    assert!(ci.contains("`windows-mingw` (not in `all`"));
    // The tests artifact has the name that the Windows runner is told.
    assert!(ci.contains("name: cross-${{ matrix.os }}-tests"));
}

/// `build-cross.sh windows-mingw` builds the mingw image with the LLVM major
/// version of the dev image (which the image checks the pin against), copies
/// `tests-win/` out, and takes neither `--runtime` nor `--tests`.
#[test]
fn build_cross_builds_the_mingw_form() {
    let tmp = fresh("mingw-out");
    let out = tmp.join("out");
    let run = build_cross(
        "script-mingw",
        &["windows-mingw", "--out", out.to_str().unwrap()],
        false,
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    let words: Vec<&str> = run.calls.iter().map(|c| first_word(c)).collect();
    assert_eq!(
        words,
        ["build", "create", "cp", "cp", "cp", "cp", "rm", "rmi"],
        "{:?}",
        run.calls
    );
    let build = &run.calls[0];
    assert!(
        build.contains("-f docker/Dockerfile.windows-mingw "),
        "{build}"
    );
    assert!(build.contains("--target artifact"), "{build}");
    let dev = read("Dockerfile");
    let llvm = dev
        .lines()
        .find_map(|l| l.strip_prefix("ARG LLVM_VERSION="))
        .unwrap();
    assert!(
        build.contains(&format!("--build-arg LLVM_VERSION={llvm}")),
        "{build}"
    );
    assert!(!build.contains("BUILD_TESTS"), "{build}");
    // The two compilers (unit 3), then the programs, then the link maps of
    // the compilers (unit 4b).
    for (i, what) in [
        "cp fakecid:/cirka.exe ",
        "cp fakecid:/achc.exe ",
        "cp fakecid:/tests-win ",
        "cp fakecid:/maps ",
    ]
    .iter()
    .enumerate()
    {
        assert!(run.calls[2 + i].starts_with(what), "{:?}", run.calls);
    }
    assert!(out.join("tests-win").is_dir());
    assert!(out.join("maps").is_dir());
    for exe in ["cirka.exe", "achc.exe"] {
        assert!(out.join(exe).is_file(), "{exe}");
    }
    // Older files are replaced, and no note says they were left.
    std::fs::write(out.join("tests-win/old"), "x").unwrap();
    std::fs::write(out.join("maps/old.map"), "x").unwrap();
    std::fs::write(out.join("cirka.exe"), "old compiler").unwrap();
    let run = build_cross(
        "script-mingw-again",
        &["windows-mingw", "--out", out.to_str().unwrap()],
        false,
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(!out.join("tests-win/old").exists());
    assert!(!out.join("maps/old.map").exists());
    assert_eq!(std::fs::read_to_string(out.join("cirka.exe")).unwrap(), "x");
    assert!(!run.stderr.contains("left as it is"), "{}", run.stderr);
    // `--tests` stays refused (the tests are what it builds); `--runtime` is
    // accepted (see the next test).
    let flag = "--tests";
    let run = build_cross(
        "script-mingw-bad",
        &["windows-mingw", flag, "--out", out.to_str().unwrap()],
        false,
    );
    assert_eq!(run.code, 2, "{flag}: {}", run.stderr);
    assert!(run.calls.is_empty(), "{flag}: {:?}", run.calls);
    assert!(
        run.stderr.contains("windows-mingw takes no --tests"),
        "{flag}: {}",
        run.stderr
    );
}

/// `build-cross.sh windows-mingw --runtime` (FEAT-0347, R4 fix 1) copies the
/// runtime for the msvc triple out of the image (`/rt`, which its artifact
/// stage carries) to `OUT/rt/`, in the layout `dist-products.sh` reads, and
/// builds with the same arguments as without the flag: the only difference
/// in the Docker calls is the one more `docker cp`. The image's artifact
/// stage carries the stage `rust`'s `/rt/msvc` as `/rt/x86_64-pc-windows-msvc/`.
#[test]
fn build_cross_copies_the_msvc_runtime_of_the_mingw_form_with_runtime() {
    let tmp = fresh("mingw-rt-out");
    let plain = tmp.join("plain");
    let with = tmp.join("with");
    let a = build_cross(
        "script-mingw-plain",
        &["windows-mingw", "--out", plain.to_str().unwrap()],
        false,
    );
    let b = build_cross(
        "script-mingw-rt",
        &[
            "windows-mingw",
            "--runtime",
            "--out",
            with.to_str().unwrap(),
        ],
        false,
    );
    assert_eq!(a.code, 0, "{}", a.stderr);
    assert_eq!(b.code, 0, "{}", b.stderr);
    // The calls before the last copies are the same but for the image tag
    // (it carries the process id) and the directory; then one more copy, of
    // /rt, after the others.
    let words: Vec<&str> = b.calls.iter().map(|c| first_word(c)).collect();
    assert_eq!(
        words,
        ["build", "create", "cp", "cp", "cp", "cp", "cp", "rm", "rmi"],
        "{:?}",
        b.calls
    );
    let strip_tag = |c: &str| {
        c.split_whitespace()
            .filter(|w| !w.starts_with("cirka-cross-windows-mingw:"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert!(
        b.calls[0].contains("--build-arg BUILD_RUNTIME=0"),
        "{}",
        b.calls[0]
    );
    for i in 0..6 {
        assert_eq!(
            strip_tag(&a.calls[i].replace(plain.to_str().unwrap(), "")),
            strip_tag(&b.calls[i].replace(with.to_str().unwrap(), "")),
            "call {i}"
        );
    }
    assert!(b.calls[6].starts_with("cp fakecid:/rt "), "{:?}", b.calls);
    assert!(with.join("rt").is_dir());
    assert!(!plain.join("rt").exists());
    // The files that are always copied are all there.
    for f in ["cirka.exe", "achc.exe", "commit.txt"] {
        assert!(with.join(f).is_file(), "{f}");
    }
    assert!(with.join("tests-win").is_dir() && with.join("maps").is_dir());
    // An older rt/ is replaced, not mixed with the new one.
    std::fs::write(with.join("rt/old"), "x").unwrap();
    let b = build_cross(
        "script-mingw-rt-again",
        &[
            "windows-mingw",
            "--runtime",
            "--out",
            with.to_str().unwrap(),
        ],
        false,
    );
    assert_eq!(b.code, 0, "{}", b.stderr);
    assert!(!with.join("rt/old").exists());
    // Without the flag an older rt/ is left, with a note.
    std::fs::create_dir_all(plain.join("rt")).unwrap();
    let a = build_cross(
        "script-mingw-plain-again",
        &["windows-mingw", "--out", plain.to_str().unwrap()],
        false,
    );
    assert_eq!(a.code, 0, "{}", a.stderr);
    assert!(plain.join("rt").is_dir());
    assert!(a.stderr.contains("left as it is"), "{}", a.stderr);
    // The image: its artifact stage carries the runtime of the stage `rust`.
    let code = dockerfile_code(&read("docker/Dockerfile.windows-mingw"));
    let artifact = &code[code.find("FROM scratch AS artifact").unwrap()..];
    assert!(
        artifact.contains("COPY --from=rust /rt/msvc /rt/x86_64-pc-windows-msvc/"),
        "{artifact}"
    );
    let rust_stage =
        &code[code.find("FROM tool AS rust").unwrap()..code.find("FROM rust AS layout").unwrap()];
    assert!(rust_stage.contains("/rt/msvc/cirka_rt.lib"), "{rust_stage}");
    assert!(
        rust_stage.contains("/rt/msvc/debug/cirka_rt.lib"),
        "{rust_stage}"
    );
}

/// The image of the mingw form: the stages of the trial without its gnullvm
/// and trial stages, then the layout and the links, which start from a bare
/// `ubuntu:24.04` with no LLVM; no xwin or MSVC file anywhere; the pin is
/// checked with its size and SHA-256.
#[test]
fn the_mingw_image_links_from_a_bare_ubuntu_with_the_pinned_llvm_mingw() {
    let file = "docker/Dockerfile.windows-mingw";
    let text = read(file);
    let st = stages(&text);
    let names: Vec<&str> = st.iter().map(|(_, n)| n.as_str()).collect();
    assert_eq!(
        names,
        [
            "tool",
            "llvm-mingw",
            "rust",
            "layout",
            "compilers",
            "maps",
            "link",
            "artifact",
            "z3",
            "z3-artifact"
        ],
        "{file}"
    );
    for (i, (image, name)) in st.iter().enumerate() {
        let earlier = names[..i].contains(&image.as_str());
        assert!(
            image == "ubuntu:24.04"
                || earlier
                || (image == "scratch" && (name == "artifact" || name == "z3-artifact")),
            "{file}: stage {name} starts from {image}"
        );
    }
    assert!(
        st.iter()
            .any(|(image, name)| name == "link" && image == "ubuntu:24.04"),
        "the stage that links starts from a bare ubuntu:24.04: {st:?}"
    );
    let code = dockerfile_code(&text);
    let lower = code.to_lowercase();
    for refused in [
        "xwin",
        "msvc-crt",
        "windows sdk",
        "/sdk/lib",
        "lib/um/",
        "cargo-xwin",
    ] {
        assert!(!lower.contains(refused), "{file} names {refused:?}");
    }
    // gnullvm is the compilers' target (unit 3) and nobody else's.
    let compilers_at = code.find("FROM tool AS compilers").unwrap();
    let artifact_at = code.find("FROM scratch AS artifact").unwrap();
    assert!(
        !code[..compilers_at].to_lowercase().contains("gnullvm")
            && !code[artifact_at..].to_lowercase().contains("gnullvm"),
        "{file}: gnullvm outside the compilers stage"
    );
    for want in [
        "COPY dist/pins.toml /pins/pins.toml",
        "p[\"llvm-mingw\"]",
        "a = g[\"linux-x86_64\"]",
        "test \"$crt\" = ucrt",
        "test \"$got\" = \"$size\"",
        "sha256sum -c -",
        "ARG RUST_CHANNEL=",
        "ENV RUSTUP_TOOLCHAIN=${RUST_CHANNEL}",
        r#"RUN case "$(rustc --version)" in "rustc ${RUST_CHANNEL} "*) ;;"#,
        "--target x86_64-unknown-linux-gnu -p cirka",
        "-p cirka-runtime --features debug-rt",
        "bash scripts/build-mingw-layout.sh /layout",
        "COPY --from=layout /layout /opt/cirka",
        "CIRKA_PREFIX=/opt/cirka RUNTIME_TESTS=/rt-tests bash scripts/build-win-tests-mingw.sh /out/tests-win",
        "COPY --from=compilers /rt-tests /rt-tests",
        "COPY scripts/win-cui-manifest.sh scripts/win-cui-manifest.sh",
        "COPY apps/games-core apps/games-core",
        "FROM scratch AS artifact",
        "COPY --from=link /out/ /",
        "COPY --from=compilers /out/ /",
        "COPY --from=maps /maps/ /maps/",
        "ENTRYPOINT [\"/tests-win/none\"]",
    ] {
        assert!(code.contains(want), "{file} lacks {want:?}");
    }
    // What the tools of the tree need from the system (D1a), and nothing of
    // the compiler's sources or the libraries beside the tree.
    let link = &code[code.find("FROM ubuntu:24.04 AS link").unwrap()..artifact_at];
    assert!(
        compilers_at < code.find("FROM ubuntu:24.04 AS link").unwrap(),
        "the stage compilers is before the stage that copies from it"
    );
    assert!(!link.to_lowercase().contains("gnullvm"), "{link}");
    assert!(link.contains("libstdc++6 zlib1g libzstd1"), "{link}");
    for refused in [
        "llvm",
        "clang",
        "cargo",
        "COPY . ",
        "lib/cirkalang",
        "PATH=",
    ] {
        assert!(!link.contains(refused), "the link stage has {refused:?}");
    }
    // The link job runs with the tree only: none of the three variables.
    for var in ["CIRKA_CLANG", "CIRKA_RUNTIME_DIR", "CIRKA_WINDOWS_SDK_DIR"] {
        assert!(!code.contains(var), "{file} sets {var}");
    }
    let toolchain = read("rust-toolchain.toml");
    let channel = toolchain
        .lines()
        .find_map(|l| l.trim().strip_prefix("channel"))
        .and_then(|l| l.split('"').nth(1))
        .expect("a channel in rust-toolchain.toml");
    assert!(!code.contains(channel), "{file} repeats the Rust version");
}

/// The LLVM major version of the dev image (`ARG LLVM_VERSION` of
/// `./Dockerfile`), of the pinned llvm-mingw release and of the code
/// generator (the driver compares clang's major version with it) are the
/// same, and the mingw image checks the pin against the dev image's.
#[test]
fn the_llvm_majors_of_the_dev_image_the_pin_and_the_driver_are_equal() {
    let dev = read("Dockerfile");
    let image: u32 = dev
        .lines()
        .find_map(|l| l.strip_prefix("ARG LLVM_VERSION="))
        .expect("ARG LLVM_VERSION in Dockerfile")
        .trim()
        .parse()
        .unwrap();
    let pins = read("dist/pins.toml");
    let table = pins
        .split("\n[llvm-mingw]\n")
        .nth(1)
        .expect("the table [llvm-mingw]");
    let pinned = table
        .lines()
        .find_map(|l| l.trim().strip_prefix("llvm_version = \""))
        .expect("llvm_version in [llvm-mingw]");
    let major: u32 = pinned.split('.').next().unwrap().parse().unwrap();
    assert_eq!(major, image, "llvm-mingw {pinned} against the dev image");
    let codegen = read("crates/cirka-codegen-llvm/src/lib.rs");
    let driver: u32 = codegen
        .lines()
        .find_map(|l| l.strip_prefix("pub const CIRKA_LLVM_VERSION: u32 = "))
        .expect("CIRKA_LLVM_VERSION")
        .trim()
        .trim_end_matches(';')
        .parse()
        .unwrap();
    assert_eq!(major, driver, "llvm-mingw {pinned} against the driver");
    let docker = read("docker/Dockerfile.windows-mingw");
    assert!(
        docker.contains("ARG LLVM_VERSION="),
        "the image takes the dev image's major"
    );
    assert!(
        docker.contains(r#"test "${llvm%%.*}" = "${LLVM_VERSION}""#),
        "the image compares the pin's major with it"
    );
}

/// The layout script names D1a's closure of the Linux tools and the
/// builtins, copies `cirka` (a copy, not a link) and puts the standard
/// library where the driver looks for it.
#[test]
fn the_mingw_layout_names_d1as_files_and_the_builtins() {
    let sh = read("scripts/build-mingw-layout.sh");
    for want in [
        "tool_list=dist/llvm-tools.txt",
        "install -m 755 \"$CIRKA_BIN\" \"$prefix/bin/cirka\"",
        "cp -P \"$lm/bin/${l%%:*}\" \"$llvm/bin/${l%%:*}\"",
        "install -m 644 \"$lm/$sysroot_name/lib/$f\" \"$sys_lib/$f\"",
        "sysroot_name=x86_64-w64-mingw32",
        "msvc=x86_64-pc-windows-msvc",
        "\"$prefix/lib/cirka/rt/$msvc/cirka_rt.lib\"",
        "\"$prefix/lib/cirka/rt/$msvc/debug/cirka_rt.lib\"",
        "cp -a lib/cirkalang \"$prefix/lib/cirkalang\"",
        "libexec/llvm/bin holds",
    ] {
        assert!(sh.contains(want), "build-mingw-layout.sh lacks {want:?}");
    }
    assert!(!sh.contains("ln -s"), "bin/cirka is a copy");
    // D1a's closure is in the shared list that the script reads since R5a
    // (`dist/llvm-tools.txt`, which `scripts/dist-archive.sh` reads too).
    let shared = list_file("dist/llvm-tools.txt");
    for want in [
        "tool bin/clang-23",
        "tool bin/lld",
        "tool bin/llvm-ar",
        "tool bin/llvm-nm",
        "tool bin/llvm-objcopy",
        "lib lib/libLLVM.so.23.1",
        "lib lib/libclang-cpp.so.23.1",
        "link bin/clang clang-23",
        "link bin/ld.lld lld",
        "builtins lib/clang/23/lib/windows/libclang_rt.builtins-x86_64.a",
    ] {
        assert!(
            shared.iter().any(|l| l == want),
            "dist/llvm-tools.txt lacks {want:?}"
        );
    }
    // What the script read from that list, exactly as it prints it (the
    // format that scripts/dist-archive.sh parses): D1a's closure, and the
    // sysroot's 13 files as paths below the release's top directory.
    let printed = Command::new("bash")
        .arg(root().join("scripts/build-mingw-layout.sh"))
        .arg("--print-lists")
        .current_dir(root())
        .output()
        .unwrap();
    assert!(
        printed.status.success(),
        "{}",
        String::from_utf8_lossy(&printed.stderr)
    );
    let sysroot: Vec<String> = [
        "crt2.o",
        "crtbegin.o",
        "crtend.o",
        "libmingw32.a",
        "libmingwex.a",
        "libucrt.a",
        "libmoldname.a",
        "libkernel32.a",
        "libbcrypt.a",
        "libadvapi32.a",
        "libshell32.a",
        "libuser32.a",
        "libunwind.a",
    ]
    .iter()
    .map(|f| format!("x86_64-w64-mingw32/lib/{f}"))
    .collect();
    assert_eq!(
        String::from_utf8_lossy(&printed.stdout),
        format!(
            "tools=clang-23 lld llvm-ar llvm-nm llvm-objcopy\n\
             libs=libLLVM.so.23.1 libclang-cpp.so.23.1\n\
             links=clang:clang-23 ld.lld:lld\n\
             builtins=lib/clang/23/lib/windows/libclang_rt.builtins-x86_64.a\n\
             sysroot={}\n",
            sysroot.join(" ")
        )
    );
    // D1a's closure is the one in 23 section 8.1 and in FEAT-0350's memo.
    let design = read("docs/design/23-distribution.md");
    for f in [
        "libLLVM.so.23.1",
        "libclang-cpp.so.23.1",
        "libclang_rt.builtins-x86_64.a",
    ] {
        assert!(design.contains(f), "23-distribution.md does not name {f}");
    }
    // The places that the driver looks in, as the script writes them.
    let lib = read("crates/cirka/src/lib.rs");
    assert!(lib.contains("bin.join(\"../lib/cirkalang\")"));
    assert!(lib.contains("\"Prelude.cirka\""));
    for root_dir in ["core", "std", "vulkan", "linalg", "gui", "game"] {
        assert!(
            lib.contains(&format!("lib_dir().join(\"{root_dir}\")")),
            "lib_roots lacks {root_dir}"
        );
    }
    assert!(
        sh.contains("for d in core std vulkan linalg gui game; do"),
        "the layout script checks the roots of lib_roots"
    );
    let layout = read("crates/cirka-driver/src/layout.rs");
    for want in [
        "\"libexec/llvm/bin\"",
        "\"lib/cirka/rt\"",
        "\"lib/cirka/sysroot\"",
        "MINGW_SYSROOT: &str = \"x86_64-w64-mingw32\"",
    ] {
        assert!(layout.contains(want), "layout.rs lacks {want:?}");
    }
}

// ---- the parts the mingw sysroot ships (FEAT-0351, D2, unit 4b) ----

/// The text of section 4.5 of the distribution design (mingw-w64 parts and
/// their licences), up to section 4.6.
fn section_4_5() -> String {
    let doc = read("docs/design/23-distribution.md");
    let start = doc.find("### 4.5 ").expect("section 4.5");
    let end = start + doc[start..].find("\n### 4.6 ").expect("section 4.6");
    doc[start..end].to_string()
}

/// The words of an array that `name=(` opens in a shell script and `)`
/// closes (it may span lines).
fn shell_array(sh: &str, name: &str) -> Vec<String> {
    let open = format!("{name}=(");
    let start = sh
        .find(&open)
        .unwrap_or_else(|| panic!("{name}=( in the script"))
        + open.len();
    let end = start + sh[start..].find(')').expect("the end of the array");
    sh[start..end]
        .split_whitespace()
        .map(String::from)
        .collect()
}

/// The lines of a list file that are not blank and not comments.
fn list_file(rel: &str) -> Vec<String> {
    read(rel)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(String::from)
        .collect()
}

fn sha256_of(rel: &str) -> String {
    let out = Command::new("sha256sum")
        .arg(root().join(rel))
        .output()
        .expect("sha256sum");
    assert!(out.status.success(), "sha256sum {rel}");
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .next()
        .unwrap()
        .to_string()
}

/// The sysroot of the layout holds the 13 files of the table of 23 section
/// 4.5 (the 14th, the builtins, is in clang's resource directory), and the
/// script refuses `libunwind.dll.a` and anything else in it.
#[test]
fn the_mingw_sysroot_is_the_thirteen_files_of_section_4_5() {
    let sh = read("scripts/build-mingw-layout.sh");
    let mut script = shell_array(&sh, "sysroot_files");
    assert_eq!(script.len(), 13, "{script:?}");
    // The first column of the table of 4.5's "入れるファイル": backticked
    // names, several to a row.
    let sec = section_4_5();
    let from = sec
        .find("| ファイル | バイト | 入れる理由 |")
        .expect("the table");
    let to = from + sec[from..].find("\n\n").expect("the table's end");
    let mut table: Vec<String> = Vec::new();
    for row in sec[from..to].lines().skip(2) {
        let first = row.split('|').nth(1).expect("a first column");
        for part in first.split('`').skip(1).step_by(2) {
            table.push(part.to_string());
        }
    }
    assert_eq!(table.len(), 14, "{table:?}");
    let builtins = "libclang_rt.builtins-x86_64.a";
    assert!(table.iter().any(|f| f == builtins));
    table.retain(|f| f != builtins);
    script.sort();
    table.sort();
    assert_eq!(script, table, "the script's names and the table's");
    assert!(!script.iter().any(|f| f.ends_with(".dll.a")));
    for want in [
        "*.dll.a) die ",
        "[ ! -e \"$sys_lib/libunwind.dll.a\" ] || die ",
        "the sysroot holds [$got], expected [$want]",
    ] {
        assert!(sh.contains(want), "build-mingw-layout.sh lacks {want:?}");
    }
    // Not the whole directory any more.
    assert!(!sh.contains("cp -a \"$lm/$sysroot_name\""));
    assert!(!sh.contains("\"$prefix/lib/cirka/sysroot/$sysroot_name/include\""));
}

/// The list of the removed members of `libmingwex.a` has the 10 Cephes
/// members; the layout script reads it and removes them with `llvm-ar d`;
/// section 4.5 and the notice that ships with the archive name each one.
#[test]
fn the_removed_members_of_libmingwex_are_the_ten_cephes_ones_and_are_named_everywhere() {
    let list = list_file("dist/mingw-w64-removed-members.txt");
    let names = [
        "cbrtl", "coshl", "erfl", "hypotl", "lgamma", "lgammaf", "lgammal", "sinhl", "tanhl",
        "tgammal",
    ];
    let want: Vec<String> = names
        .iter()
        .map(|n| format!("lib64_libmingwex_a-{n}.o"))
        .collect();
    assert_eq!(list, want);
    let sh = read("scripts/build-mingw-layout.sh");
    for line in [
        "removed_list=dist/mingw-w64-removed-members.txt",
        "\"$ar\" d \"$mex\"",
        "ar=$lm/bin/llvm-ar",
        "nm=$lm/bin/llvm-nm",
        "the members that went are not exactly those of $removed_list",
        "cmp -s \"$work/b/$m\" \"$work/a/$m\" || die",
        "libmingwex.a has two members of one name",
    ] {
        assert!(sh.contains(line), "build-mingw-layout.sh lacks {line:?}");
    }
    let sec = section_4_5();
    let notice = read("dist/licenses/mingw-w64/CHANGE-NOTICE-libmingwex.a.txt");
    for (n, member) in names.iter().zip(&want) {
        assert!(sec.contains(&format!("`{n}`")), "4.5 does not name {n}");
        assert!(
            notice.contains(member.as_str()),
            "the change notice does not name {member}"
        );
    }
    assert!(sec.contains("dist/mingw-w64-removed-members.txt"));
    for want in ["2026-12-31", "llvm-ar d", "FEAT-0351", "20261215", "lgamma"] {
        assert!(notice.contains(want), "the change notice lacks {want:?}");
    }
    for want in [
        "cabsl", "ccosl", "clogl", "clog10l", "csinl", "csqrtl", "ctanl",
    ] {
        assert!(notice.contains(want), "the change notice lacks {want:?}");
    }
    for want in ["hypotl", "coshl", "sinhl"] {
        assert!(notice.contains(want), "the change notice lacks {want:?}");
    }
}

/// The 7 members that stay and reference what the removed ones define are
/// the same in the script (which checks them against the archive) and in
/// section 4.5 (which says what is lost).
#[test]
fn the_seven_members_that_reference_removed_symbols_are_in_the_script_and_in_section_4_5() {
    let sh = read("scripts/build-mingw-layout.sh");
    let mut got = shell_array(&sh, "EXPECTED_REFERRERS");
    got.sort();
    let mut want: Vec<String> = [
        "cabsl", "ccosl", "clogl", "clog10l", "csinl", "csqrtl", "ctanl",
    ]
    .iter()
    .map(|n| format!("lib64_libmingwex_a-{n}.o"))
    .collect();
    want.sort();
    assert_eq!(got, want);
    let sec = section_4_5();
    for n in [
        "cabsl", "ccosl", "clogl", "clog10l", "csinl", "csqrtl", "ctanl",
    ] {
        assert!(sec.contains(&format!("`{n}`")), "4.5 does not name {n}");
    }
    for n in ["hypotl", "coshl", "sinhl", "EXPECTED_REFERRERS"] {
        assert!(sec.contains(n), "4.5 does not name {n}");
    }
    assert!(
        sh.contains("a new pin of llvm-mingw must re-examine"),
        "the script says to re-examine the set at a new pin"
    );
}

/// The licence texts that unit 4b adds: the two heads of mingw-w64
/// sources (copied by line range), and the two LLVM files (byte for byte,
/// with the hashes of the coordinator's copies of the pinned tag).
#[test]
fn the_added_licence_texts_exist_with_their_content_and_hashes() {
    let strtok = read("dist/licenses/mingw-w64/head-of-stdio-strtok_r.c.txt");
    assert!(strtok.starts_with("/*-\n * Copyright (c) 1998 Softweyr LLC."));
    assert!(strtok.contains("Neither the name of the University"));
    assert!(strtok.ends_with(" */\n"));
    assert_eq!(strtok.lines().count(), 33);
    let pformat = read("dist/licenses/mingw-w64/head-of-stdio-mingw_pformat.c.txt");
    assert!(pformat.starts_with("/* pformat.c\n"));
    assert!(pformat.contains("Written by Keith Marshall"));
    assert!(
        pformat.contains("This is free software.  You may redistribute and/or modify it as you")
    );
    assert!(pformat.contains("Copyright (C) 1997, 1999, 2001 Lucent Technologies"));
    assert!(pformat.ends_with(" */\n"));
    assert_eq!(pformat.lines().count(), 52);
    assert_eq!(
        sha256_of("dist/licenses/llvm-project/libunwind/LICENSE.TXT"),
        "b5efebcaca80879234098e52d1725e6d9eb8fb96a19fce625d39184b705f7b6d"
    );
    assert_eq!(
        sha256_of("dist/licenses/llvm-project/compiler-rt/LICENSE.TXT"),
        "1a8f1058753f1ba890de984e48f0242a3a5c29a6a8f2ed9fd813f36985387e8d"
    );
    // Section 4.5 says what was copied from where, and the hashes.
    let sec = section_4_5();
    for want in [
        "head-of-stdio-strtok_r.c.txt",
        "head-of-stdio-mingw_pformat.c.txt",
        "1〜33 行目",
        "1〜52 行目",
        "b5efebcaca80879234098e52d1725e6d9eb8fb96a19fce625d39184b705f7b6d",
        "1a8f1058753f1ba890de984e48f0242a3a5c29a6a8f2ed9fd813f36985387e8d",
        "llvmorg-23.1.8",
        "SPDX",
    ] {
        assert!(sec.contains(want), "4.5 lacks {want:?}");
    }
    // The texts are not added to the layout (FEAT-0347's).
    let layout = read("scripts/build-mingw-layout.sh");
    assert!(!layout.contains("dist/licenses"));
    // The review's decisions replace the questions.
    assert!(sec.contains("**レビューの決定"));
    assert!(!sec.contains("**レビューへの問い"));
    // Condition ア is filled in from the compilers' link maps (no Cephes
    // member, libunwind static), and the placeholder is gone.
    assert!(sec.contains("**`cirka.exe`・`achc.exe` の地図 (条件 ア。"));
    assert!(sec.contains("(1) **Cephes: 0。**"));
    assert!(sec.contains("(4) **`libunwind.a` は静的に入る。**"));
    assert!(!sec.contains("部分 2 と CI の結果を待つ"));
    // Condition イ is filled in: no reached header carries LGPL text.
    assert!(sec.contains("**ヘッダの LGPL の調べ (条件 イ。"));
    assert!(sec.contains(
        "LGPL の文 (`Lesser General Public`・`Library General Public`・`LGPL`) を持つものは 0"
    ));
    assert!(!sec.contains("調べの結果を待つ"));
    // FEAT-0347 carries the SPDX check as an item.
    let release = read("docs/tasks/features/FEAT-0347-release-workflow.md");
    assert!(release.contains("SPDX"));
    assert!(release.contains("llvmorg-23.1.8"));
}

/// The link script runs with none of the three variables that would let a
/// fallback pass, links with the tree's own `cirka` after running its clang
/// and ld.lld, and writes the files of `build-win-tests.sh`'s layout under
/// the same names.
#[test]
fn the_mingw_link_script_unsets_the_variables_and_writes_the_tests_win_layout() {
    let sh = read("scripts/build-win-tests-mingw.sh");
    assert!(
        sh.contains("unset CIRKA_CLANG CIRKA_RUNTIME_DIR CIRKA_WINDOWS_SDK_DIR\n"),
        "the three variables are unset"
    );
    assert!(!sh.contains("export CIRKA_CLANG"), "no clang of its own");
    assert!(sh.contains("cirka=$CIRKA_PREFIX/bin/cirka"));
    let version = sh.find("\"$llvm_bin/clang\" --version").unwrap();
    assert!(sh.contains("\"$llvm_bin/ld.lld\" --version"));
    let link = sh.find("if \"$cirka\" \"${args[@]}\" \"$src\"").unwrap();
    assert!(version < link, "the tools run before the first link");
    for want in [
        "triple=x86_64-pc-windows-msvc",
        "list=tests/cirkalang/windows-smoke.txt",
        "args=(build \"--target=$triple\" \"--runtime=$runtime\" \"--build-dir=$work/$exe\"",
        "-o \"$out/bin/$exe.exe\")",
        "name=${entry//\\//_}",
        "[ \"$runtime\" = release ] || exe=\"$name-$runtime\"",
        "printf '# name\\texecutable\\tstdout\\texitcode\\tstdin\\targs\\n'",
        "\"$exe\" \"bin/$exe.exe\" \"expected/$name.stdout\"",
        "expected/$name.stdout",
        "stdin/$name.stdin",
        "(expected $((entries * 2)))",
    ] {
        assert!(sh.contains(want), "build-win-tests-mingw.sh lacks {want:?}");
    }
    // The same names as the msvc form's tests-win/.
    let msvc = read("scripts/build-win-tests.sh");
    for want in [
        "name=${entry//\\//_}",
        "[ \"$runtime\" = release ] || exe=\"$name-$runtime\"",
        "printf '# name\\texecutable\\tstdout\\texitcode\\tstdin\\targs\\n'",
        "\"$exe\" \"bin/$exe.exe\" \"expected/$name.stdout\"",
    ] {
        assert!(msvc.contains(want), "build-win-tests.sh lacks {want:?}");
    }
    // The msvc form's script is not changed to know the mingw form.
    assert!(
        !msvc.contains("mingw"),
        "build-win-tests.sh is for the msvc form"
    );
    // The program list has entries (the checker counts 2 x them).
    let list = read("tests/cirkalang/windows-smoke.txt");
    let entries = list
        .lines()
        .filter(|l| !l.split('#').next().unwrap().trim().is_empty())
        .count();
    assert!(entries > 0);
}

/// The names the checker allows (and the DLLs it names when it refuses)
/// are the ones of 23 section 4.2.
#[test]
fn the_mingw_checkers_dll_lists_are_those_of_section_4_2() {
    let section = section_4_2().to_lowercase();
    let script = read("scripts/check-cross-artifacts.py");
    let quoted = |line: &str| -> Vec<String> {
        line.split('"')
            .skip(1)
            .step_by(2)
            .map(str::to_string)
            .collect()
    };
    let line_of = |prefix: &str| {
        script
            .lines()
            .find(|l| l.starts_with(prefix))
            .unwrap_or_else(|| panic!("check-cross-artifacts.py has no {prefix}"))
            .to_string()
    };
    let mut allowed = quoted(&line_of("MINGW_ALLOWED_DLLS = ("));
    allowed.extend(quoted(&line_of("MINGW_ALLOWED_PREFIXES = (")));
    assert_eq!(
        allowed,
        [
            "kernel32.dll",
            "bcrypt.dll",
            "ucrtbase.dll",
            "api-ms-win-crt-"
        ]
    );
    // The names that are refused with a hint: the first string of each
    // entry of MINGW_REFUSED_HINTS.
    let start = script.find("MINGW_REFUSED_HINTS = (").unwrap();
    let block = &script[start..start + script[start..].find("\n)\n").unwrap()];
    let refused: Vec<String> = block
        .lines()
        .skip(1)
        .filter_map(|l| quoted(l).into_iter().next())
        .collect();
    assert!(refused.len() >= 10, "{refused:?}");
    for name in allowed.iter().chain(refused.iter()) {
        assert!(
            section.contains(&name.to_lowercase()),
            "23-distribution.md section 4.2 does not name {name}"
        );
    }
    // The three rules of the functions.
    for want in [
        "__cxxframehandler3",
        "api-ms-win-crt-private",
        "__chkstk",
        "___chkstk_ms",
    ] {
        assert!(
            section.contains(want)
                || read("docs/design/23-distribution.md")
                    .to_lowercase()
                    .contains(want),
            "{want}"
        );
    }
}

/// An import of a fake mingw-form program: DLLs, each with the names it
/// imports.
fn mingw_pe(dlls: Vec<(&str, Vec<&str>)>) -> Vec<u8> {
    let dlls: Vec<(&str, Vec<Imp>)> = dlls
        .into_iter()
        .map(|(d, f)| (d, f.into_iter().map(Imp::Name).collect()))
        .collect();
    pe_funcs(0x8664, 3, &dlls)
}

/// What a program of the mingw form imports: KERNEL32 and UCRT's
/// forwarders, `__CxxFrameHandler3` from the private one.
fn mingw_good() -> Vec<u8> {
    mingw_pe(vec![
        ("KERNEL32.dll", vec!["ExitProcess", "GetStdHandle"]),
        ("api-ms-win-crt-runtime-l1-1-0.dll", vec!["abort"]),
        (
            "api-ms-win-crt-private-l1-1-0.dll",
            vec!["memcpy", "__CxxFrameHandler3"],
        ),
        ("bcrypt.dll", vec!["BCryptGenRandom"]),
    ])
}

/// The same file with a TLS directory (data directory 9).
fn with_tls(mut pe: Vec<u8>) -> Vec<u8> {
    let dirs = 0x40 + 24 + 112;
    put32(&mut pe, dirs + 8 * 9, 0x1000);
    put32(&mut pe, dirs + 8 * 9 + 4, 40);
    pe
}

/// The games of the checker's `CUI_GAMES`.
fn cui_games() -> Vec<String> {
    checker_tuple(&read("scripts/check-cross-artifacts.py"), "CUI_GAMES")
}

/// The cases of the fake CUI apps of `mingw_tree`.
const CUI_CASES: [&str; 2] = ["new", "play"];

/// A `tests-win/` of the mingw form in `dir` for `programs`, each with the
/// release and the debug executable `exe`; the CUI app of every game of
/// `CUI_GAMES` (both executables `exe`, with the two cases of `CUI_CASES`
/// each) and one `runtime-cirka_rt.exe` (what a gnullvm Rust test
/// executable imports); a manifest of the msvc form's layout, the list
/// `dir/list.txt` (with comments) and good compilers `dir/cirka.exe` and
/// `dir/achc.exe`. Returns the list.
fn mingw_tree(dir: &Path, programs: &[&str], exe: &[u8]) -> PathBuf {
    let t = dir.join("tests-win");
    for sub in ["bin", "expected", "stdin"] {
        std::fs::create_dir_all(t.join(sub)).unwrap();
    }
    let mut manifest = String::from("# name\texecutable\tstdout\texitcode\tstdin\targs\n");
    for p in programs {
        for name in [p.to_string(), format!("{p}-debug")] {
            std::fs::write(t.join(format!("bin/{name}.exe")), exe).unwrap();
            std::fs::write(t.join(format!("expected/{name}.stdout")), "x\n").unwrap();
            manifest.push_str(&format!(
                "{name}\tbin/{name}.exe\texpected/{name}.stdout\t0\t-\t-\n"
            ));
        }
    }
    for game in cui_games() {
        for name in [format!("{game}_cui"), format!("{game}_cui-debug")] {
            std::fs::write(t.join(format!("bin/{name}.exe")), exe).unwrap();
            for case in CUI_CASES {
                std::fs::write(t.join(format!("expected/{name}-{case}.stdout")), "x\n").unwrap();
                manifest.push_str(&format!(
                    "{name}-{case}\tbin/{name}.exe\texpected/{name}-{case}.stdout\t0\t-\targs\n"
                ));
            }
        }
    }
    std::fs::write(t.join("bin/runtime-cirka_rt.exe"), mingw_compiler_good()).unwrap();
    manifest.push_str("runtime-cirka_rt\tbin/runtime-cirka_rt.exe\t-\t0\t-\t--test-threads=1\n");
    std::fs::write(t.join("manifest.tsv"), manifest).unwrap();
    let mut list = String::from("# programs\n\n");
    for (i, p) in programs.iter().enumerate() {
        list.push_str(&format!("{p}{}\n", if i == 0 { "  # a note" } else { "" }));
    }
    let path = dir.join("list.txt");
    std::fs::write(&path, list).unwrap();
    // The compilers of unit 3, beside tests-win/.
    for exe in ["cirka.exe", "achc.exe"] {
        std::fs::write(dir.join(exe), mingw_compiler_good()).unwrap();
    }
    // Their link maps (unit 4b).
    std::fs::create_dir_all(dir.join("maps")).unwrap();
    for map in ["cirka.map", "achc.map"] {
        std::fs::write(dir.join("maps").join(map), mingw_map(&[])).unwrap();
    }
    // And the messages cargo wrote while it linked them (unit 4b).
    for name in ["cirka", "achc"] {
        std::fs::write(
            dir.join("maps").join(format!("{name}.cargo.json")),
            mingw_cargo_json(name, &[]),
        )
        .unwrap();
    }
    path
}

/// One `compiler-artifact` message of cargo, as a line.
fn cargo_unit(name: &str, package: &str, kind: &str, fresh: bool) -> String {
    format!(
        "{{\"reason\":\"compiler-artifact\",\"package_id\":\"{package}\",\"target\":{{\"kind\":[\"{kind}\"],\"name\":\"{name}\"}},\"fresh\":{fresh}}}\n"
    )
}

/// The JSON messages of the stage `maps` for the binary `name`: fresh
/// dependencies (a build script's message, a library of the same name), the
/// binary that is not fresh, and the other messages cargo writes. `extra`
/// are further lines after the dependencies.
fn mingw_cargo_json(name: &str, extra: &[String]) -> String {
    let mut text = String::new();
    text.push_str(&cargo_unit(
        "serde",
        "registry+https://example.invalid/index#serde@1.0.0",
        "lib",
        true,
    ));
    text.push_str("{\"reason\":\"build-script-executed\",\"package_id\":\"x\",\"fresh\":false}\n");
    text.push_str(&cargo_unit(
        name,
        &format!("path+file:///work/crates/{name}#0.0.1"),
        "lib",
        true,
    ));
    for line in extra {
        text.push_str(line);
    }
    text.push_str(&cargo_unit(
        name,
        &format!("path+file:///work/crates/{name}#0.0.1"),
        "bin",
        false,
    ));
    text.push_str("{\"reason\":\"build-finished\",\"success\":true}\n");
    text
}

/// An lld COFF link map of a MinGW link, as the trial's maps are (the `In`
/// column is column 32 of the header, a symbol is in column 40), with the
/// `extra` inputs after the usual ones. An archive member is its name alone,
/// a plain object its path.
fn mingw_map(extra: &[&str]) -> String {
    let mut text = String::from("Address  Size     Align Out     In      Symbol\n");
    text.push_str("00001000 0001b726  4096 .text\n");
    let usual = [
        "/opt/llvm-mingw/x86_64-w64-mingw32/lib/crt2.o:(.text)",
        "/work/cirka.cirka.abc-cgu.0.rcgu.o:(.text)",
        "lib64_libmingwex_a-mingw_cfguard_support.o:(.text)",
        "lib64_libmingwex_a-CRT_fp10.o:(.text)",
        "libunwind.a(Unwind-seh.cpp.obj):(.text)",
    ];
    for entry in usual.iter().chain(extra) {
        text.push_str(&format!("00005430 00000010    16         {entry}\n"));
        text.push_str("00005430 00000000     0                 some_symbol\n");
    }
    text
}

/// A good tree passes, with the counts and the TLS note; each bad file
/// fails with the DLL or the function named, and the others are still
/// checked.
#[test]
fn the_mingw_checker_accepts_a_good_tree_and_names_each_bad_file() {
    let d = fresh("mingw-ok");
    let list = mingw_tree(&d, &["v001_fib", "v002_std_env"], &mingw_good());
    let list = list.to_str().unwrap();
    let t = d.join("tests-win");
    std::fs::write(t.join("bin/v001_fib.exe"), with_tls(mingw_good())).unwrap();
    let (code, out) = check("windows-mingw", &d, &["--list", list]);
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("FAIL"), "{out}");
    let cases = 2 * cui_games().len() * CUI_CASES.len();
    let entries = 4 + cases + 1;
    let executables = 4 + 2 * cui_games().len() + 1;
    assert!(
        out.contains(&format!(
            "{entries} entries, {executables} executables: 2 programs x 2, {} CUI apps x 2 with {cases} case lines, 1 runtime test executable",
            cui_games().len()
        )),
        "{out}"
    );
    assert!(out.contains("has a TLS directory"), "{out}");
    assert!(out.contains("no TLS directory"), "{out}");
    assert!(out.contains("no .dll"), "{out}");
    // A file that does not follow the rules, one at a time.
    let bad_file = t.join("bin/v002_std_env-debug.exe");
    let cases: Vec<(Vec<u8>, &str)> = vec![
        (
            mingw_pe(vec![("KERNEL32.dll", vec!["ExitProcess"])]),
            "no api-ms-win-crt-* DLL",
        ),
        (
            mingw_pe(vec![
                ("KERNEL32.dll", vec!["ExitProcess"]),
                ("api-ms-win-crt-runtime-l1-1-0.dll", vec!["abort"]),
                ("vcruntime140.dll", vec!["memcpy"]),
            ]),
            "vcruntime140.dll",
        ),
        (
            mingw_pe(vec![
                ("KERNEL32.dll", vec!["ExitProcess"]),
                ("api-ms-win-crt-runtime-l1-1-0.dll", vec!["abort"]),
                ("libunwind.dll", vec!["_Unwind_Resume"]),
            ]),
            "libunwind.dll",
        ),
        (
            mingw_pe(vec![
                ("KERNEL32.dll", vec!["ExitProcess"]),
                ("api-ms-win-crt-runtime-l1-1-0.dll", vec!["abort"]),
                (
                    "api-ms-win-core-synch-l1-2-0.dll",
                    vec!["WakeByAddressSingle"],
                ),
            ]),
            "api-ms-win-core-synch-l1-2-0.dll",
        ),
        (
            mingw_pe(vec![
                ("KERNEL32.dll", vec!["ExitProcess"]),
                ("api-ms-win-crt-runtime-l1-1-0.dll", vec!["abort"]),
                ("msvcrt.dll", vec!["malloc"]),
            ]),
            "msvcrt.dll",
        ),
        (
            mingw_pe(vec![
                ("KERNEL32.dll", vec!["ExitProcess"]),
                ("api-ms-win-crt-runtime-l1-1-0.dll", vec!["abort"]),
                ("ntdll.dll", vec!["NtClose"]),
            ]),
            "ntdll.dll",
        ),
        (
            mingw_pe(vec![
                ("KERNEL32.dll", vec!["ExitProcess"]),
                ("api-ms-win-crt-runtime-l1-1-0.dll", vec!["abort"]),
                ("libwinpthread-1.dll", vec!["pthread_create"]),
            ]),
            "libwinpthread-1.dll",
        ),
        (
            mingw_pe(vec![
                ("KERNEL32.dll", vec!["ExitProcess"]),
                (
                    "api-ms-win-crt-runtime-l1-1-0.dll",
                    vec!["abort", "__CxxFrameHandler3"],
                ),
            ]),
            "__CxxFrameHandler3 from api-ms-win-crt-runtime-l1-1-0.dll",
        ),
        (
            mingw_pe(vec![
                ("KERNEL32.dll", vec!["ExitProcess", "__chkstk"]),
                ("api-ms-win-crt-runtime-l1-1-0.dll", vec!["abort"]),
            ]),
            "imports __chkstk",
        ),
        (
            mingw_pe(vec![
                ("KERNEL32.dll", vec!["ExitProcess"]),
                (
                    "api-ms-win-crt-runtime-l1-1-0.dll",
                    vec!["abort", "___chkstk_ms"],
                ),
            ]),
            "imports ___chkstk_ms",
        ),
        (
            pe_funcs(
                0xAA64,
                3,
                &[("KERNEL32.dll", vec![Imp::Name("ExitProcess")])],
            ),
            "machine 0xaa64",
        ),
        (
            pe_funcs(
                0x8664,
                2,
                &[
                    ("KERNEL32.dll", vec![Imp::Name("ExitProcess")]),
                    (
                        "api-ms-win-crt-runtime-l1-1-0.dll",
                        vec![Imp::Name("abort")],
                    ),
                ],
            ),
            "subsystem 2",
        ),
        (b"not a PE file".to_vec(), "not a PE file"),
    ];
    for (bad, why) in cases {
        std::fs::write(&bad_file, bad).unwrap();
        let (code, out) = check("windows-mingw", &d, &["--list", list]);
        assert_eq!(code, 1, "{why}: {out}");
        let fail = out
            .lines()
            .find(|l| l.starts_with("FAIL") && l.contains("v002_std_env-debug.exe"))
            .unwrap_or_else(|| panic!("{why}: no FAIL line for the file: {out}"));
        assert!(fail.contains(why), "{why}: {fail}");
        assert!(
            out.lines()
                .any(|l| l.starts_with("ok") && l.contains("v001_fib.exe")),
            "the other files are still checked: {out}"
        );
    }
    // `__CxxFrameHandler3` from the private forwarder, the shape that the
    // good file has, is the one that passes.
    std::fs::write(&bad_file, mingw_good()).unwrap();
    let (code, out) = check("windows-mingw", &d, &["--list", list]);
    assert_eq!(code, 0, "{out}");
}

/// A `.dll` anywhere under `tests-win/`, a count that differs from the list,
/// a file of `bin/` that the manifest does not name, a file that the
/// manifest names and is missing, and an empty tree each fail.
#[test]
fn the_mingw_checker_counts_the_programs_and_finds_stray_files() {
    // A .dll, in bin/ and in another directory.
    for rel in ["bin/SDL3.dll", "gui/libunwind.DLL"] {
        let d = fresh("mingw-dll");
        let list = mingw_tree(&d, &["v001_fib", "v002_std_env"], &mingw_good());
        let path = d.join("tests-win").join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"MZ").unwrap();
        let (code, out) = check("windows-mingw", &d, &["--list", list.to_str().unwrap()]);
        assert_eq!(code, 1, "{rel}: {out}");
        assert!(
            out.lines()
                .any(|l| l.starts_with("FAIL") && l.contains(rel) && l.contains("ships no DLL")),
            "{rel}: {out}"
        );
    }
    // The list has more programs than the tree: 3 x 2 = 6, not 4.
    let d = fresh("mingw-count");
    let _ = mingw_tree(&d, &["v001_fib", "v002_std_env"], &mingw_good());
    let d3 = fresh("mingw-three");
    let three = mingw_tree(&d3, &["a", "b", "c"], &[]);
    let (code, out) = check("windows-mingw", &d, &["--list", three.to_str().unwrap()]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("counts differ"), "{out}");
    assert!(
        out.contains("4 manifest entries, 4 bin/*.exe files, 3 programs in the list x 2 = 6"),
        "{out}"
    );
    // A program that the list does not have: the other way round.
    let d = fresh("mingw-count2");
    let list = mingw_tree(&d, &["a", "b", "c"], &mingw_good());
    std::fs::write(&list, "a\nb\n").unwrap();
    let (code, out) = check("windows-mingw", &d, &["--list", list.to_str().unwrap()]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("counts differ"), "{out}");
    // An .exe that the manifest does not name (the counts differ too).
    let d = fresh("mingw-extra");
    let list = mingw_tree(&d, &["a", "b"], &mingw_good());
    std::fs::write(d.join("tests-win/bin/extra.exe"), mingw_good()).unwrap();
    let (code, out) = check("windows-mingw", &d, &["--list", list.to_str().unwrap()]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("bin/extra.exe is not named by the manifest"),
        "{out}"
    );
    // An .exe that the manifest names and is missing.
    let d = fresh("mingw-missing");
    let list = mingw_tree(&d, &["a", "b"], &mingw_good());
    std::fs::remove_file(d.join("tests-win/bin/b-debug.exe")).unwrap();
    let (code, out) = check("windows-mingw", &d, &["--list", list.to_str().unwrap()]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("bin/b-debug.exe is missing"), "{out}");
    // A manifest line of the wrong shape.
    let d = fresh("mingw-shape");
    let list = mingw_tree(&d, &["a"], &mingw_good());
    let manifest = d.join("tests-win/manifest.tsv");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, format!("{text}short\tline\n")).unwrap();
    let (code, out) = check("windows-mingw", &d, &["--list", list.to_str().unwrap()]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("2 columns, expected 6"), "{out}");
    // An empty tree: no tests-win, then an empty manifest, then an empty list.
    let d = fresh("mingw-empty");
    let list = d.join("list.txt");
    std::fs::write(&list, "a\n").unwrap();
    let (code, out) = check("windows-mingw", &d, &["--list", list.to_str().unwrap()]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("FAIL") && out.contains("no manifest"), "{out}");
    let t = d.join("tests-win");
    std::fs::create_dir_all(t.join("bin")).unwrap();
    std::fs::write(
        t.join("manifest.tsv"),
        "# name\texecutable\tstdout\texitcode\tstdin\targs\n",
    )
    .unwrap();
    let (code, out) = check("windows-mingw", &d, &["--list", list.to_str().unwrap()]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("0 manifest entries, 0 bin/*.exe files"),
        "{out}"
    );
    std::fs::write(&list, "# nothing\n\n").unwrap();
    let (code, out) = check("windows-mingw", &d, &["--list", list.to_str().unwrap()]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("names no program"), "{out}");
}

/// The msvc runtime that the products ship (`build-cross.sh windows-mingw
/// --runtime`, FEAT-0347 R4): without `rt/` nothing changes; with it, both
/// `cirka_rt.lib` files must be there, archives of COFF objects for x86-64
/// (the regular or the big-object header), and differ.
#[test]
fn the_mingw_checker_checks_the_msvc_runtime_when_there_is_one() {
    let d = fresh("mingw-rt");
    let list = mingw_tree(&d, &["v001_fib", "v002_std_env"], &mingw_good());
    let list = list.to_str().unwrap();
    let (code, out) = check("windows-mingw", &d, &["--list", list]);
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("cirka_rt.lib"), "{out}");
    let base = d.join("rt/x86_64-pc-windows-msvc");
    std::fs::create_dir_all(base.join("debug")).unwrap();
    let release = coff_archive(0x8664);
    // The debug runtime: another archive (one more member, with the big-object header).
    let mut debug = coff_archive(0x8664);
    let mut big = vec![0u8, 0, 0xff, 0xff, 2, 0, 0x64, 0x86];
    big.resize(40, 0);
    debug.extend(ar_member("big.o/", &big));
    std::fs::write(base.join("cirka_rt.lib"), &release).unwrap();
    std::fs::write(base.join("debug/cirka_rt.lib"), &debug).unwrap();
    let (code, out) = check("windows-mingw", &d, &["--list", list]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("release: archive"), "{out}");
    assert!(out.contains("debug: archive"), "{out}");
    // A GNU/ELF archive in place of the debug one.
    let mut gnu = b"!<arch>\n".to_vec();
    gnu.extend(ar_member("/", &[0u8; 4]));
    gnu.extend(ar_member(
        "rt.o/",
        b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0\x01\0>\0",
    ));
    std::fs::write(base.join("debug/cirka_rt.lib"), &gnu).unwrap();
    let (code, out) = check("windows-mingw", &d, &["--list", list]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("debug/cirka_rt.lib: debug: 1 members not for x86-64"),
        "{out}"
    );
    // Identical files.
    std::fs::write(base.join("debug/cirka_rt.lib"), &release).unwrap();
    let (code, out) = check("windows-mingw", &d, &["--list", list]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("debug/cirka_rt.lib: the same bytes as the release runtime"),
        "{out}"
    );
    // A runtime made of import objects (`0x0000 0xFFFF` with version 0 or 1,
    // a short import object or an anonymous object) is no runtime; version 2
    // is the big-object header.
    for (version, what) in [(0u8, "a short import object"), (1, "an anonymous object")] {
        let mut imp = release.clone();
        let mut obj = vec![0u8, 0, 0xff, 0xff, version, 0, 0x64, 0x86];
        obj.resize(40, 0);
        imp.extend(ar_member("imp.o/", &obj));
        std::fs::write(base.join("debug/cirka_rt.lib"), &imp).unwrap();
        let (code, out) = check("windows-mingw", &d, &["--list", list]);
        assert_eq!(code, 1, "{what}: {out}");
        assert!(
            out.contains(&format!(
                "debug: member 'imp.o/' is {what} (version {version})"
            )),
            "{what}: {out}"
        );
    }
    // A missing file.
    std::fs::remove_file(base.join("debug/cirka_rt.lib")).unwrap();
    let (code, out) = check("windows-mingw", &d, &["--list", list]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("missing (the debug msvc runtime)"), "{out}");
}

/// `windows-mingw` needs `--list`, takes no `--tests` or `--runtime`, and
/// `--list` is for it alone; the checker's own self-test covers the
/// classifier (the same names, and an empty import list failing).
#[test]
fn the_mingw_checker_takes_the_list_and_has_a_self_test() {
    let d = fresh("mingw-usage");
    let (code, _) = check("windows-mingw", &d, &[]);
    assert_eq!(code, 2);
    let (code, _) = check("windows-mingw", &d, &["--list", "x", "--tests"]);
    assert_eq!(code, 2);
    let (code, _) = check("windows", &d, &["--list", "x"]);
    assert_eq!(code, 2);
    let script = read("scripts/check-cross-artifacts.py");
    for want in [
        "mingw refuses",
        "mingw allows",
        "mingw: an empty import list",
        "mingw: KERNEL32 only (the msvc form)",
        "mingw: __CxxFrameHandler3 from another DLL",
        "set: a good set",
        "set: a missing CUI executable",
        "set: a CUI line whose executable is missing",
        "set: no runtime executable",
        "runtime test: libunwind named",
        "kind: a runtime test",
    ] {
        assert!(script.contains(want), "the self-test lacks {want:?}");
    }
    let r = Command::new("python3")
        .args(["-I", "-B"])
        .arg(root().join("scripts/check-cross-artifacts.py"))
        .arg("--self-test")
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stdout));
}

// ---- the mingw form's compilers (FEAT-0351, D2, unit 3) ----

/// The text of section 4.4 of the distribution design, up to section 4.5.
fn section_4_4() -> String {
    let doc = read("docs/design/23-distribution.md");
    let start = doc.find("### 4.4 ").expect("section 4.4");
    let end = start + doc[start..].find("\n### 4.5 ").expect("section 4.5");
    doc[start..end].to_string()
}

/// The stage `compilers` of the mingw image builds cirka.exe and achc.exe
/// for Rust's gnullvm target with llvm-mingw's clang as the linker, with
/// `+crt-static` (libunwind static) and `strip=debuginfo`; it starts from
/// `tool` (not from `rust`), has no `-gnu` fallback and no xwin or MSVC
/// file, and the artifact holds the two files beside `/tests-win`.
#[test]
fn the_mingw_compilers_stage_builds_cirka_and_achc_with_gnullvm() {
    let file = "docker/Dockerfile.windows-mingw";
    let text = read(file);
    let st = stages(&text);
    assert!(
        st.contains(&("tool".to_string(), "compilers".to_string())),
        "the stage compilers starts from tool: {st:?}"
    );
    let code = dockerfile_code(&text);
    let from = code.find("FROM tool AS compilers").unwrap();
    let to = code.find("FROM compilers AS maps").unwrap();
    let artifact_at = code.find("FROM scratch AS artifact").unwrap();
    let stage = &code[from..to];
    for want in [
        "COPY --from=llvm-mingw /opt/llvm-mingw /opt/llvm-mingw",
        "rustup target add x86_64-pc-windows-gnullvm",
        "PATH=/opt/llvm-mingw/bin:$PATH",
        "CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER=x86_64-w64-mingw32-clang",
        "CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_RUSTFLAGS=\"-C target-feature=+crt-static -C strip=debuginfo\"",
        "cargo build --release --locked --target x86_64-pc-windows-gnullvm -p cirka -p achc",
        "target/x86_64-pc-windows-gnullvm/release/cirka.exe",
        "target/x86_64-pc-windows-gnullvm/release/achc.exe",
        "/out/",
    ] {
        assert!(
            stage.contains(want),
            "{file}: the compilers stage lacks {want:?}"
        );
    }
    // No fallback to the -gnu target, no Microsoft file, no cache mount (no
    // other stage has one), and no dependence on the stage that builds the
    // runtime.
    // Every `windows-gnu` of the file is the start of `windows-gnullvm`.
    let lower = code.to_lowercase();
    for (at, _) in lower.match_indices("windows-gnu") {
        assert!(
            lower[at..].starts_with("windows-gnullvm"),
            "{file}: a -gnu target near {:?}",
            &lower[at.saturating_sub(20)..(at + 20).min(lower.len())]
        );
    }
    for refused in [
        "xwin",
        "msvc",
        "sdk",
        "--mount",
        "from rust",
        "from layout",
        "--from=rust",
    ] {
        assert!(
            !stage.to_lowercase().contains(refused),
            "{file}: the compilers stage names {refused:?}"
        );
    }
    assert!(!code.contains("--mount=type=cache"), "{file}");
    // The linker is not set for the msvc target or any other.
    assert_eq!(code.matches("_LINKER=").count(), 1, "{file}");
    // The files are in the artifact beside /tests-win (the link stage's).
    let artifact = &code[artifact_at..];
    assert!(artifact.contains("COPY --from=link /out/ /"), "{artifact}");
    assert!(
        artifact.contains("COPY --from=compilers /out/ /"),
        "{artifact}"
    );
}

/// The compilers' list of the checker (unit 3) and section 4.4 name the same
/// DLLs: each name of the checker's list appears in section 4.4, and the
/// list is the one measured for cirka.exe less libunwind.dll, with UCRT's.
#[test]
fn the_mingw_compilers_dll_list_is_that_of_section_4_4() {
    let section = section_4_4().to_lowercase();
    let script = read("scripts/check-cross-artifacts.py");
    let quoted = |text: &str| -> Vec<String> {
        text.split('"')
            .skip(1)
            .step_by(2)
            .map(str::to_string)
            .collect()
    };
    // The text of a tuple: its line, or the lines up to the closing `)`.
    let block = |start: &str| {
        let at = script.find(start).unwrap_or_else(|| panic!("no {start}"));
        let line = script[at..].lines().next().unwrap();
        if line.ends_with('(') {
            let len = script[at..].find("\n)\n").unwrap();
            script[at..at + len].to_string()
        } else {
            line.to_string()
        }
    };
    let allowed = quoted(&block("MINGW_COMPILER_ALLOWED_DLLS = ("));
    assert_eq!(
        allowed,
        [
            "kernel32.dll",
            "ntdll.dll",
            "bcrypt.dll",
            "bcryptprimitives.dll",
            "api-ms-win-core-synch-l1-2-0.dll",
            "ucrtbase.dll"
        ]
    );
    let prefixes = quoted(&block("MINGW_COMPILER_ALLOWED_PREFIXES = ("));
    assert_eq!(prefixes, ["api-ms-win-crt-"]);
    for name in allowed.iter().chain(prefixes.iter()) {
        assert!(
            section.contains(name),
            "23-distribution.md section 4.4 does not name {name}"
        );
    }
    // What section 4.4 says is refused is not on the list.
    for refused in [
        "libunwind.dll",
        "libc++.dll",
        "libwinpthread-1.dll",
        "user32.dll",
    ] {
        assert!(section.contains(refused), "section 4.4 names {refused}");
        assert!(
            !allowed.iter().any(|a| a == refused),
            "{refused} is allowed"
        );
    }
    // The self-test of the checker covers the classifier.
    for want in [
        "compiler allows",
        "compiler refuses",
        "compiler: no api-ms-win-crt-* (the msvc form)",
        "compiler: USER32 named",
        "compiler: libunwind named",
    ] {
        assert!(script.contains(want), "the self-test lacks {want:?}");
    }
    // The reasons of the two flags are written there.
    for want in [
        "+crt-static",
        "strip=debuginfo",
        "x86_64-pc-windows-gnullvm",
    ] {
        assert!(section.contains(want), "section 4.4 lacks {want}");
    }
}

/// A fake compiler of the mingw form: the imports of `mingw_pe`, the
/// sections that `extra` names (each a header entry only), and an optional
/// string table for a long name (`(offset, name)`).
fn mingw_compiler(
    dlls: Vec<(&str, Vec<&str>)>,
    extra: &[&str],
    strings: &[(u32, &str)],
) -> Vec<u8> {
    let mut pe = mingw_pe(dlls);
    let pe_off = 0x40;
    let sec = pe_off + 24 + (112 + 16 * 8);
    // Section 0 is `.idata`; each extra section is another 40-byte header
    // (the first 0x200 bytes are the headers and there is room for them).
    for (i, name) in extra.iter().enumerate() {
        let at = sec + 40 * (i + 1);
        assert!(at + 40 <= 0x200);
        let n = name.len().min(8);
        pe[at..at + n].copy_from_slice(&name.as_bytes()[..n]);
    }
    put16(&mut pe, pe_off + 6, 1 + extra.len() as u16);
    if !strings.is_empty() {
        // A string table at the end of the file, after no symbols.
        let at = pe.len() as u32;
        put32(&mut pe, pe_off + 12, at);
        put32(&mut pe, pe_off + 16, 0);
        let mut table = vec![0u8; 4];
        for (offset, name) in strings {
            while table.len() < *offset as usize {
                table.push(0);
            }
            table.extend_from_slice(name.as_bytes());
            table.push(0);
        }
        pe.extend(table);
    }
    pe
}

/// What a compiler of the mingw form imports: KERNEL32, ntdll, bcrypt, the
/// two other system DLLs of the trial's measure, and UCRT's forwarders.
fn mingw_compiler_good() -> Vec<u8> {
    mingw_compiler(
        vec![
            ("KERNEL32.dll", vec!["ExitProcess", "GetStdHandle"]),
            ("ntdll.dll", vec!["NtWriteFile"]),
            ("bcrypt.dll", vec!["BCryptGenRandom"]),
            ("bcryptprimitives.dll", vec!["ProcessPrng"]),
            (
                "api-ms-win-core-synch-l1-2-0.dll",
                vec!["WakeByAddressSingle"],
            ),
            ("api-ms-win-crt-runtime-l1-1-0.dll", vec!["abort"]),
            (
                "api-ms-win-crt-stdio-l1-1-0.dll",
                vec!["__stdio_common_vfprintf"],
            ),
        ],
        &[],
        &[],
    )
}

/// A `DIR` of the mingw form: the two compilers and the `tests-win/` of two
/// programs, and the list. Returns the list.
fn mingw_dir(name: &str) -> (Tmp, String) {
    let d = fresh(name);
    let list = mingw_tree(&d, &["v001_fib", "v002_std_env"], &mingw_good());
    (d, list.to_str().unwrap().to_string())
}

/// Good compilers pass, and the line gives the size and the number of DLLs.
#[test]
fn the_mingw_checker_accepts_good_compilers() {
    let (d, list) = mingw_dir("mingw-compilers-ok");
    let (code, out) = check("windows-mingw", &d, &["--list", list.as_str()]);
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("FAIL"), "{out}");
    let size = mingw_compiler_good().len();
    for exe in ["cirka.exe", "achc.exe"] {
        let line = out
            .lines()
            .find(|l| l.starts_with("ok") && l.contains(exe))
            .unwrap_or_else(|| panic!("no ok line for {exe}: {out}"));
        assert!(line.contains(&format!("{size} bytes, 7 DLLs")), "{line}");
        assert!(line.contains("no DWARF"), "{line}");
    }
    assert!(out.contains("no .dll beside the compilers"), "{out}");
}

/// Each bad compiler fails with its own line, which names what is wrong, and
/// the other compiler and `tests-win/` are still checked.
#[test]
fn the_mingw_checker_names_what_is_wrong_with_a_compiler() {
    let all = |extra: Vec<(&'static str, Vec<&'static str>)>| {
        let mut dlls = vec![
            ("KERNEL32.dll", vec!["ExitProcess"]),
            ("ntdll.dll", vec!["NtWriteFile"]),
            ("api-ms-win-crt-runtime-l1-1-0.dll", vec!["abort"]),
        ];
        dlls.extend(extra);
        dlls
    };
    let cases: Vec<(&str, Vec<u8>, &str)> = vec![
        (
            "libunwind.dll",
            mingw_compiler(
                all(vec![("libunwind.dll", vec!["_Unwind_RaiseException"])]),
                &[],
                &[],
            ),
            "libunwind.dll",
        ),
        (
            "the msvc form (no UCRT forwarder)",
            mingw_compiler(
                vec![
                    ("KERNEL32.dll", vec!["ExitProcess"]),
                    ("ntdll.dll", vec!["NtWriteFile"]),
                ],
                &[],
                &[],
            ),
            "no api-ms-win-crt-* DLL",
        ),
        (
            "USER32.dll",
            mingw_compiler(all(vec![("USER32.dll", vec!["MessageBoxA"])]), &[], &[]),
            "USER32.dll",
        ),
        (
            "vcruntime140.dll",
            mingw_compiler(all(vec![("vcruntime140.dll", vec!["memcpy"])]), &[], &[]),
            "vcruntime140.dll",
        ),
        (
            "a long section name",
            mingw_compiler(all(vec![]), &["/4"], &[]),
            "a long section name /4",
        ),
        (
            "a long section name that the string table resolves",
            mingw_compiler(all(vec![]), &["/4"], &[(4, ".debug_info")]),
            "/4 = .debug_info",
        ),
        (
            "a .debug_info section",
            mingw_compiler(all(vec![]), &[".text", ".debug_info"], &[]),
            // The header holds 8 bytes of a name.
            "section .debug_i ",
        ),
        (
            "a .debug_line section",
            mingw_compiler(all(vec![]), &[".debug_line"], &[]),
            "section .debug_l ",
        ),
        ("not a PE file", b"not a PE file".to_vec(), "not a PE file"),
    ];
    for exe in ["cirka.exe", "achc.exe"] {
        let other = if exe == "cirka.exe" {
            "achc.exe"
        } else {
            "cirka.exe"
        };
        for (why, bad, want) in &cases {
            let (d, list) = mingw_dir("mingw-compilers-bad");
            std::fs::write(d.join(exe), bad).unwrap();
            let (code, out) = check("windows-mingw", &d, &["--list", list.as_str()]);
            assert_eq!(code, 1, "{exe}: {why}: {out}");
            let fail = out
                .lines()
                .find(|l| l.starts_with("FAIL") && l.contains(exe))
                .unwrap_or_else(|| panic!("{exe}: {why}: no FAIL line: {out}"));
            assert!(fail.contains(want), "{exe}: {why}: {fail}");
            assert_eq!(
                out.lines().filter(|l| l.starts_with("FAIL")).count(),
                1,
                "{exe}: {why}: {out}"
            );
            assert!(
                out.lines()
                    .any(|l| l.starts_with("ok") && l.contains(other)),
                "{exe}: {why}: the other compiler is still checked: {out}"
            );
            assert!(
                out.lines()
                    .any(|l| l.starts_with("ok") && l.contains("v001_fib.exe")),
                "{exe}: {why}: tests-win is still checked: {out}"
            );
        }
    }
}

/// A missing compiler fails and is named; a `.dll` directly in DIR fails
/// (one in `tests-win/` is the other check's); the section `.text` and the
/// like pass.
#[test]
fn the_mingw_checker_wants_both_compilers_and_no_dll_beside_them() {
    for exe in ["cirka.exe", "achc.exe"] {
        let (d, list) = mingw_dir("mingw-compilers-missing");
        std::fs::remove_file(d.join(exe)).unwrap();
        let (code, out) = check("windows-mingw", &d, &["--list", list.as_str()]);
        assert_eq!(code, 1, "{exe}: {out}");
        assert!(
            out.lines()
                .any(|l| l.starts_with("FAIL") && l.contains(exe) && l.contains("cannot read")),
            "{exe}: {out}"
        );
    }
    for dll in ["libunwind.dll", "SDL3.DLL"] {
        let (d, list) = mingw_dir("mingw-compilers-dll");
        std::fs::write(d.join(dll), b"MZ").unwrap();
        let (code, out) = check("windows-mingw", &d, &["--list", list.as_str()]);
        assert_eq!(code, 1, "{dll}: {out}");
        assert!(
            out.lines().any(|l| l.starts_with("FAIL")
                && l.contains(dll)
                && l.contains("the compilers ship no DLL")),
            "{dll}: {out}"
        );
        assert!(!out.contains("no .dll beside the compilers"), "{out}");
    }
    // Usual section names pass.
    let (d, list) = mingw_dir("mingw-compilers-sections");
    let usual = mingw_compiler(
        vec![
            ("KERNEL32.dll", vec!["ExitProcess"]),
            ("api-ms-win-crt-runtime-l1-1-0.dll", vec!["abort"]),
        ],
        &[".text", ".rdata", ".pdata"],
        &[],
    );
    std::fs::write(d.join("cirka.exe"), &usual).unwrap();
    let (code, out) = check("windows-mingw", &d, &["--list", list.as_str()]);
    assert_eq!(code, 0, "{out}");
}

// ---- the link maps of the compilers (FEAT-0351, D2, unit 4b) ----

/// The stage `maps` starts from `compilers` (so its dependencies, `ENV` and
/// target directory are the compilers'), re-links the two binaries with
/// `cargo rustc` and `-Map`, with no other linker or flags, and writes
/// `/maps/{cirka,achc}.map`; the artifact takes the maps from it and the
/// compilers from `compilers`, unchanged.
#[test]
fn the_mingw_maps_stage_relinks_the_compilers_with_a_map() {
    let file = "docker/Dockerfile.windows-mingw";
    let text = read(file);
    let st = stages(&text);
    assert!(
        st.contains(&("compilers".to_string(), "maps".to_string())),
        "the stage maps starts from compilers: {st:?}"
    );
    let code = dockerfile_code(&text);
    let from = code.find("FROM compilers AS maps").unwrap();
    let to = code.find("FROM ubuntu:24.04 AS link").unwrap();
    let artifact_at = code.find("FROM scratch AS artifact").unwrap();
    assert!(from < to && to < artifact_at);
    let stage = &code[from..to];
    for want in [
        "cargo rustc --release --locked --target x86_64-pc-windows-gnullvm -p cirka --bin cirka --message-format=json-render-diagnostics -- -C link-arg=-Wl,--Map=/maps/cirka.map >/maps/cirka.cargo.json;",
        "cargo rustc --release --locked --target x86_64-pc-windows-gnullvm -p achc --bin achc --message-format=json-render-diagnostics -- -C link-arg=-Wl,--Map=/maps/achc.map >/maps/achc.cargo.json;",
        "mkdir -p /maps;",
        "test -s /maps/cirka.map;",
        "test -s /maps/achc.map;",
        "test -s /maps/cirka.cargo.json;",
        "test -s /maps/achc.cargo.json;",
    ] {
        assert!(
            stage.contains(want),
            "the maps stage lacks {want:?}: {stage}"
        );
    }
    // Two links and nothing else: no other linker, flags, target directory,
    // build or copy of the compilers, and no output of this stage in /out.
    assert_eq!(stage.matches("cargo ").count(), 2, "{stage}");
    for refused in [
        "RUSTFLAGS",
        "_LINKER=",
        "ENV ",
        "--target-dir",
        "--features",
        "--mount",
        "cargo build",
        "cargo test",
        "/out",
        "COPY",
        "xwin",
        "msvc",
        "sdk",
    ] {
        assert!(
            !stage.contains(refused),
            "the maps stage has {refused:?}: {stage}"
        );
    }
    assert_eq!(stage.matches("link-arg=").count(), 2, "{stage}");
    // The messages are written by a plain redirection, never a pipe: the
    // shell has no pipefail, and `set -e` must stop on a failing cargo.
    assert_eq!(
        stage
            .matches("--message-format=json-render-diagnostics")
            .count(),
        2,
        "{stage}"
    );
    assert_eq!(stage.matches(".cargo.json;").count(), 4, "{stage}");
    assert!(!stage.contains('|'), "the maps stage has a pipe: {stage}");
    assert!(stage.contains("set -eux;"), "{stage}");
    // The artifact takes the maps from this stage and the compilers from
    // `compilers`; nothing of this stage's relinked executables.
    let artifact = &code[artifact_at..];
    assert!(
        artifact.contains("COPY --from=maps /maps/ /maps/"),
        "{artifact}"
    );
    assert!(
        artifact.contains("COPY --from=compilers /out/ /"),
        "{artifact}"
    );
    assert_eq!(artifact.matches("--from=maps").count(), 1, "{artifact}");
    assert!(!code.contains("--from=maps /app"), "{code}");
}

/// The maps are part of what `build-cross.sh windows-mingw` copies out, and
/// the workflow's upload of `cross-windows-mingw` is the whole output
/// directory (less `tests-win/`, which has its own artifact), so the maps go
/// with the compilers; the checker's call is the one that reads them.
#[test]
fn the_mingw_maps_reach_the_output_directory_and_the_upload() {
    let sh = read("scripts/build-cross.sh");
    assert!(
        sh.contains("docker cp \"$cid:/maps\" \"$out/maps\""),
        "build-cross.sh does not copy /maps"
    );
    assert!(
        sh.contains("rm -rf \"${out:?}/tests-win\" \"${out:?}/maps\""),
        "build-cross.sh does not replace an older maps/"
    );
    let ci = read(".github/workflows/ci.yml");
    let at = ci
        .find("name: cross-${{ matrix.os }}${{ matrix.sdk == 'bundled' && '-bundled-sdk' || '' }}")
        .expect("the upload of the cross artifact");
    let upload = &ci[at..at + 600];
    assert!(
        upload.contains("${{ runner.temp }}/cross/${{ matrix.os }}\n"),
        "{upload}"
    );
    assert!(
        upload.contains("format('!{0}/cross/{1}/tests-win', runner.temp, matrix.os)"),
        "{upload}"
    );
    assert!(
        !upload.contains("maps"),
        "the upload names the maps (it must take them with the rest of the directory): {upload}"
    );
    assert!(
        ci.contains(
            "scripts/check-cross-artifacts.py windows-mingw \"$RUNNER_TEMP/cross/$TARGET_OS\""
        ),
        "the check of the mingw set"
    );
}

/// The checker's list of removed members is the file the layout script reads
/// (by a path relative to the repository), and the checker's note names the
/// number of members of `libmingwex.a` in the map and says that none is on
/// the list. A good tree passes with the maps; a removed member, a missing or
/// empty map, a map that is not lld's or has no crt2.o each fail by name.
#[test]
fn the_mingw_checker_reads_the_link_maps_of_the_compilers() {
    let py = read("scripts/check-cross-artifacts.py");
    assert!(
        py.contains("REMOVED_MEMBERS_REL = \"dist/mingw-w64-removed-members.txt\""),
        "the list is not read from dist/"
    );
    let (d, list) = mingw_dir("mingw-maps-ok");
    let (code, out) = check("windows-mingw", &d, &["--list", list.as_str()]);
    assert_eq!(code, 0, "{out}");
    for map in ["cirka.map", "achc.map"] {
        let line = out
            .lines()
            .find(|l| l.starts_with("ok") && l.contains(&format!("maps/{map}")))
            .unwrap_or_else(|| panic!("no ok line for {map}: {out}"));
        assert!(
            line.contains("lld map of a MinGW link, 5 inputs, 2 distinct lib64_libmingwex_a-*.o members, none is one of the 10 removed members"),
            "{line}"
        );
    }
    let removed: Vec<String> = read("dist/mingw-w64-removed-members.txt")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_string)
        .collect();
    assert_eq!(removed.len(), 10);
    // Each of the 10 fails when the map takes it, and only that map.
    for name in &removed {
        let (d, list) = mingw_dir("mingw-maps-removed");
        let entry = format!("{name}:(.text)");
        std::fs::write(d.join("maps/achc.map"), mingw_map(&[entry.as_str()])).unwrap();
        let (code, out) = check("windows-mingw", &d, &["--list", list.as_str()]);
        assert_eq!(code, 1, "{name}: {out}");
        assert!(
            out.lines().any(|l| l.starts_with("FAIL")
                && l.contains("maps/achc.map")
                && l.contains("takes 1 removed member")
                && l.contains(name.as_str())),
            "{name}: {out}"
        );
        assert!(
            out.contains("ok") && out.contains("maps/cirka.map: lld map"),
            "{out}"
        );
    }
    // A removed name that is a plain object's path, not a member, is not one.
    let (d, list) = mingw_dir("mingw-maps-path");
    let entry = format!("/x/{}:(.text)", removed[0]);
    std::fs::write(d.join("maps/cirka.map"), mingw_map(&[entry.as_str()])).unwrap();
    let (code, out) = check("windows-mingw", &d, &["--list", list.as_str()]);
    assert_eq!(code, 0, "{out}");
}

/// What is wrong with a map is named, and the other map and the rest of the
/// tree are still checked.
#[test]
fn the_mingw_checker_names_what_is_wrong_with_a_link_map() {
    let no_crt2: String = mingw_map(&[]).replace("crt2.o", "crt3.o");
    let elf = mingw_map(&[]).replacen(
        "Address  Size     Align Out     In      Symbol",
        "VMA      LMA      Size Align Out     In      Symbol",
        1,
    );
    let no_member: String = mingw_map(&[])
        .lines()
        .filter(|l| !l.contains("lib64_libmingwex_a-"))
        .map(|l| format!("{l}\n"))
        .collect();
    let cases: Vec<(&str, Option<String>, &str)> = vec![
        ("missing", None, "cannot read the link map"),
        ("empty", Some(String::new()), "is empty"),
        (
            "no crt2.o",
            Some(no_crt2),
            "is not the map of a MinGW link: no input is .../crt2.o",
        ),
        ("not lld's COFF map", Some(elf), "is not an lld map"),
        (
            "no libmingwex member",
            Some(no_member),
            "has no lib64_libmingwex_a-*.o member",
        ),
        (
            "a text that is not a map",
            Some("not a map\n".to_string()),
            "is not an lld map",
        ),
    ];
    for map in ["cirka.map", "achc.map"] {
        for (what, text, want) in &cases {
            let (d, list) = mingw_dir("mingw-maps-bad");
            let path = d.join("maps").join(map);
            match text {
                Some(t) => std::fs::write(&path, t).unwrap(),
                None => std::fs::remove_file(&path).unwrap(),
            }
            let (code, out) = check("windows-mingw", &d, &["--list", list.as_str()]);
            assert_eq!(code, 1, "{map}, {what}: {out}");
            assert!(
                out.lines().any(|l| l.starts_with("FAIL")
                    && l.contains(&format!("maps/{map}"))
                    && l.contains(want)),
                "{map}, {what}: {out}"
            );
            // Exactly one failure: the other map and the compilers pass.
            assert_eq!(
                out.lines().filter(|l| l.starts_with("FAIL")).count(),
                1,
                "{map}, {what}: {out}"
            );
        }
    }
    // No maps/ at all: both fail.
    let (d, list) = mingw_dir("mingw-maps-none");
    std::fs::remove_dir_all(d.join("maps")).unwrap();
    let (code, out) = check("windows-mingw", &d, &["--list", list.as_str()]);
    assert_eq!(code, 1, "{out}");
    assert_eq!(
        out.lines()
            .filter(|l| l.starts_with("FAIL") && l.contains("cannot read the link map"))
            .count(),
        2,
        "{out}"
    );
}

/// The messages of cargo are what shows that the map is of the shipped link:
/// the checker's line says that cargo rebuilt only the binary and how many
/// other units were fresh, for each of the two compilers.
#[test]
fn the_mingw_checker_reads_the_cargo_messages_of_the_maps_stage() {
    let (d, list) = mingw_dir("mingw-cargo-ok");
    let (code, out) = check("windows-mingw", &d, &["--list", list.as_str()]);
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("FAIL"), "{out}");
    for name in ["cirka", "achc"] {
        let line = out
            .lines()
            .find(|l| l.starts_with("ok") && l.contains(&format!("maps/{name}.cargo.json")))
            .unwrap_or_else(|| panic!("no ok line for {name}: {out}"));
        assert!(
            line.contains(&format!(
                "cargo rebuilt only the binary {name}, 2 other units fresh"
            )),
            "{line}"
        );
    }
}

/// achc's build script watches git's files only inside a repository, at the
/// paths git gives. A watched path that does not exist (the trees of the
/// images have no `.git`; a worktree's `.git` is a file) makes cargo run the
/// script on every build and build achc's library again: the stage `maps`
/// then does not relink the shipped achc.exe, and the check of the cargo
/// messages fails (the first CI run of that check found it).
#[test]
fn achc_build_script_watches_git_files_only_inside_a_repository() {
    let script = read("crates/achc/build.rs");
    assert!(script.contains("cargo:rerun-if-changed=build.rs"));
    assert!(script.contains("\"--git-path\""));
    assert!(
        !script.contains(".git/"),
        "a fixed path under .git/ is missing in the images and in worktrees"
    );
    assert!(script.contains("cargo:rustc-env=ACHC_COMMIT=unknown"));
}

/// A unit other than the binary that cargo did not find fresh fails the
/// check and is named by target and package; only that compiler fails. The
/// binary that is missing or fresh (nothing was linked again), a missing or
/// empty file, and a line that is not a JSON object fail by name too.
#[test]
fn the_mingw_checker_names_what_is_wrong_with_the_cargo_messages() {
    let dep = cargo_unit("dep", "path+file:///work/crates/dep#0.1.0", "lib", false);
    let other_bin = cargo_unit("achc", "path+file:///work/crates/achc#0.0.1", "bin", false);
    let same_lib = cargo_unit(
        "cirka",
        "path+file:///work/crates/cirka#0.0.1",
        "lib",
        false,
    );
    let fresh_bin = format!(
        "{}{}",
        cargo_unit(
            "serde",
            "registry+https://example.invalid/index#serde@1.0.0",
            "lib",
            true
        ),
        cargo_unit("cirka", "path+file:///work/crates/cirka#0.0.1", "bin", true)
    );
    let only_lib = cargo_unit("cirka", "path+file:///work/crates/cirka#0.0.1", "lib", true);
    let cases: Vec<(&str, Option<String>, &str)> = vec![
        (
            "a rebuilt dependency",
            Some(mingw_cargo_json("cirka", &[dep])),
            "cargo built 1 unit other than the binary cirka again, so the link map is not that of the shipped link: dep (path+file:///work/crates/dep#0.1.0)",
        ),
        (
            "the other compiler's binary rebuilt",
            Some(mingw_cargo_json("cirka", &[other_bin])),
            "cargo built 1 unit other than the binary cirka again, so the link map is not that of the shipped link: achc (path+file",
        ),
        (
            "the library of the same name rebuilt",
            Some(mingw_cargo_json("cirka", &[same_lib])),
            "cargo built 1 unit other than the binary cirka again, so the link map is not that of the shipped link: cirka (path+file",
        ),
        (
            "the binary is not in the messages",
            Some(only_lib),
            "has no compiler-artifact message of the binary cirka",
        ),
        (
            "the binary is fresh",
            Some(fresh_bin),
            "says the binary cirka is fresh: nothing was linked again",
        ),
        (
            "no compiler-artifact message",
            Some("{\"reason\":\"build-finished\",\"success\":true}\n".to_string()),
            "has 1 message and no compiler-artifact message",
        ),
        ("empty", Some(String::new()), "is empty"),
        ("missing", None, "cannot read the cargo messages"),
        (
            "a line that is not JSON",
            Some(format!(
                "{}warning: unused\n",
                mingw_cargo_json("cirka", &[])
            )),
            "line 6 is not JSON",
        ),
        (
            "a line that is not an object",
            Some(format!("{}[1,2]\n", mingw_cargo_json("cirka", &[]))),
            "line 6 is not a JSON object",
        ),
    ];
    for name in ["cirka", "achc"] {
        for (what, text, want) in &cases {
            // The cases are written for `cirka`; for achc swap the names of
            // the binaries (the other compiler's binary becomes cirka).
            let swap = |t: &str| {
                if name == "cirka" {
                    t.to_string()
                } else {
                    t.replace("cirka", "TMP")
                        .replace("achc", "cirka")
                        .replace("TMP", "achc")
                }
            };
            let (d, list) = mingw_dir("mingw-cargo-bad");
            let path = d.join("maps").join(format!("{name}.cargo.json"));
            match text {
                Some(t) => std::fs::write(&path, swap(t)).unwrap(),
                None => std::fs::remove_file(&path).unwrap(),
            }
            let (code, out) = check("windows-mingw", &d, &["--list", list.as_str()]);
            assert_eq!(code, 1, "{name}, {what}: {out}");
            let want = swap(want);
            assert!(
                out.lines().any(|l| l.starts_with("FAIL")
                    && l.contains(&format!("maps/{name}.cargo.json"))
                    && l.contains(&want)),
                "{name}, {what}: {out}"
            );
            // Exactly one failure: the other file, the maps and the rest pass.
            assert_eq!(
                out.lines().filter(|l| l.starts_with("FAIL")).count(),
                1,
                "{name}, {what}: {out}"
            );
        }
    }
    // No maps/ at all: both messages files fail as well.
    let (d, list) = mingw_dir("mingw-cargo-none");
    std::fs::remove_dir_all(d.join("maps")).unwrap();
    let (code, out) = check("windows-mingw", &d, &["--list", list.as_str()]);
    assert_eq!(code, 1, "{out}");
    assert_eq!(
        out.lines()
            .filter(|l| l.starts_with("FAIL") && l.contains("cannot read the cargo messages"))
            .count(),
        2,
        "{out}"
    );
}

// ---- the mingw set holds every Windows test (FEAT-0351, D2, unit 3b) ----

/// The stage `compilers` also builds the unit tests of `cirka-runtime` for
/// gnullvm, with the stage's own linker and `RUSTFLAGS` (set once, by `ENV`,
/// before both builds), no xwin or MSVC file and no cache mount; the
/// executables go to `/rt-tests`, not to `/out` (which holds the two
/// compilers), and the `link` stage takes them with `COPY --from` and gives
/// the script their directory in `RUNTIME_TESTS`. The artifact does not hold
/// them.
#[test]
fn the_mingw_image_builds_the_runtime_unit_tests_for_gnullvm_and_delivers_them_to_link() {
    let file = "docker/Dockerfile.windows-mingw";
    let code = dockerfile_code(&read(file));
    let from = code.find("FROM tool AS compilers").unwrap();
    let maps_at = code.find("FROM compilers AS maps").unwrap();
    let link_at = code.find("FROM ubuntu:24.04 AS link").unwrap();
    let artifact_at = code.find("FROM scratch AS artifact").unwrap();
    assert!(from < maps_at && maps_at < link_at && link_at < artifact_at);
    let stage = &code[from..maps_at];
    let env_at = stage
        .find("CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_RUSTFLAGS=\"-C target-feature=+crt-static -C strip=debuginfo\"")
        .unwrap();
    let linker_at = stage
        .find("CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER=x86_64-w64-mingw32-clang")
        .unwrap();
    let test_at = stage
        .find("cargo test --no-run --release --locked -p cirka-runtime --target x86_64-pc-windows-gnullvm")
        .expect("the unit tests are built in the compilers stage");
    let build_at = stage
        .find("cargo build --release --locked --target x86_64-pc-windows-gnullvm -p cirka -p achc")
        .unwrap();
    assert!(env_at < build_at && linker_at < build_at && build_at < test_at);
    // The settings are the stage's: no other linker or flags for the tests.
    assert_eq!(stage.matches("_LINKER=").count(), 1);
    assert_eq!(stage.matches("_RUSTFLAGS=").count(), 1);
    let run = &stage[stage[..test_at].rfind("RUN ").unwrap()..];
    for want in [
        // Rendered diagnostics go to the log; only the JSON goes to the file.
        "--message-format=json-render-diagnostics >/tmp/rt-tests.json",
        "\"reason\":\"compiler-artifact\"",
        "\"test\":true",
        "\"executable\":",
        "test -s /tmp/rt-tests.txt",
        "mkdir -p /rt-tests",
        "cp {} /rt-tests/",
        "ls -l /rt-tests",
    ] {
        assert!(run.contains(want), "the test build lacks {want:?}: {run}");
    }
    for refused in [
        "RUSTFLAGS",
        "--target-dir",
        "/out",
        "--mount",
        "xwin",
        "msvc",
        "sdk",
    ] {
        assert!(
            !run.to_lowercase().contains(&refused.to_lowercase()),
            "the test build has {refused:?}: {run}"
        );
    }
    // /out keeps only the two compilers.
    assert!(stage.contains(
        "cp target/x86_64-pc-windows-gnullvm/release/cirka.exe target/x86_64-pc-windows-gnullvm/release/achc.exe /out/;"
    ));
    assert_eq!(stage.matches("/out").count(), 3, "{stage}");
    // The link stage receives them and tells the script where they are.
    let link = &code[link_at..artifact_at];
    assert!(
        link.contains("COPY --from=compilers /rt-tests /rt-tests"),
        "{link}"
    );
    assert!(
        link.contains("RUN CIRKA_PREFIX=/opt/cirka RUNTIME_TESTS=/rt-tests bash scripts/build-win-tests-mingw.sh /out/tests-win"),
        "{link}"
    );
    // What the CUI apps need, and only that.
    for want in [
        "COPY scripts/win-cui-manifest.sh scripts/win-cui-manifest.sh",
        "COPY apps/games-core apps/games-core",
    ] {
        assert!(link.contains(want), "{link}");
    }
    assert!(!link.contains("COPY . "), "{link}");
    assert!(
        !code[artifact_at..].contains("rt-tests"),
        "the artifact has the tests"
    );
    assert!(!code.contains("--mount=type=cache"), "{file}");
}

/// `build-win-tests-mingw.sh` builds the CUI app of every game twice, with
/// the arguments of the smoke programs and the loop of `build-win-tests.sh`
/// (found, not listed), writes the case lines with `win-cui-manifest.sh` and
/// counts them with `--check`; it copies each unit test executable of
/// `$RUNTIME_TESTS` to `bin/runtime-<stem>.exe` with the msvc set's line, and
/// fails when there is no CUI project or no test executable.
#[test]
fn the_mingw_link_script_builds_the_cui_apps_and_places_the_runtime_unit_tests() {
    let sh = read("scripts/build-win-tests-mingw.sh");
    let msvc = read("scripts/build-win-tests.sh");
    for want in [
        ": \"${RUNTIME_TESTS:?set RUNTIME_TESTS}\"",
        "for game_dir in apps/games-core/*/cui; do",
        "[ -f \"$game_dir/cirka.toml\" ] || continue",
        "game=$(basename \"$(dirname \"$game_dir\")\")_cui",
        "bash scripts/win-cui-manifest.sh \"$exe\" \"$game_dir/tests/cases\" \"$out\" || failed+=(\"$exe cases\")",
        "bash scripts/win-cui-manifest.sh --check \"$game\" \"$game_dir/tests/cases\" \"$out\" || failed+=(\"$game manifest\")",
        "no apps/games-core/*/cui project",
        "failed+=(\"cui apps\")",
        "for exe in \"$RUNTIME_TESTS\"/*.exe; do",
        "stem=${stem%-*}",
        "name=\"runtime-$stem\"",
        "cp \"$exe\" \"$out/bin/$name.exe\"",
        "printf '%s\\t%s\\t%s\\t%s\\t%s\\t%s\\n' \"$name\" \"bin/$name.exe\" - 0 - --test-threads=1 >>\"$manifest\"",
        "no test executable of cirka-runtime in $RUNTIME_TESTS",
        "failed+=(\"cirka-runtime tests\")",
    ] {
        assert!(sh.contains(want), "build-win-tests-mingw.sh lacks {want:?}");
    }
    // The CUI loop is the msvc script's, word for word (the same `cirka
    // build` arguments as the smoke programs of this script: no SDK).
    let body = |s: &str| {
        let at = s.find("for game_dir in apps/games-core/*/cui; do").unwrap();
        let end = at + s[at..].find("if [ \"$cui\" = 0 ]; then").unwrap();
        s[at..end].to_string()
    };
    assert_eq!(body(&sh), body(&msvc));
    assert!(body(&sh).contains(
        "args=(build \"--target=$triple\" \"--runtime=$runtime\" \"--build-dir=$work/$exe\""
    ));
    // The runtime's printf line is the msvc script's.
    let line = "printf '%s\\t%s\\t%s\\t%s\\t%s\\t%s\\n' \"$name\" \"bin/$name.exe\" - 0 - --test-threads=1 >>\"$manifest\"";
    assert!(msvc.contains(line));
    // The loop names no game, and the script has no cargo or xwin step.
    for game in cui_projects() {
        assert!(!body(&sh).contains(&game), "the loop names {game}");
    }
    let code: String = sh
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n");
    for refused in ["cargo", "xwin", "export CIRKA_WINDOWS_SDK_DIR"] {
        assert!(!code.contains(refused), "the script runs {refused:?}");
    }
    // The work directory is removed after the CUI builds and before the
    // runtime's tests are placed; the counts of the summary say all three.
    assert!(sh.contains(
        "$programs executables of $entries programs, $cui CUI apps, $units runtime test executables"
    ));
    let r = Command::new("bash")
        .arg("-n")
        .arg(root().join("scripts/build-win-tests-mingw.sh"))
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
}

/// Runs the mingw checker on a tree with a change.
fn mingw_changed(name: &str, change: impl Fn(&Path)) -> (i32, String) {
    let d = fresh(name);
    let list = mingw_tree(&d, &["v001_fib", "v002_std_env"], &mingw_good());
    change(&d.join("tests-win"));
    check("windows-mingw", &d, &["--list", list.to_str().unwrap()])
}

/// Keeps the manifest lines for which `keep` says yes.
fn keep_manifest_lines(tests: &Path, keep: impl Fn(&str) -> bool) {
    let path = tests.join("manifest.tsv");
    let text = std::fs::read_to_string(&path).unwrap();
    let kept: Vec<&str> = text.lines().filter(|l| keep(l)).collect();
    std::fs::write(&path, kept.join("\n") + "\n").unwrap();
}

/// The first `ok` line of the checker's output that names `exe`.
fn ok_line<'a>(out: &'a str, exe: &str) -> &'a str {
    out.lines()
        .find(|l| l.starts_with("ok") && l.contains(exe))
        .unwrap_or_else(|| panic!("no ok line for {exe}: {out}"))
}

/// A tree with the CUI apps of every game and the runtime's test passes, and
/// the `ok` line names the counts of the three kinds. A runtime test is
/// checked by the compilers' rules (its line says `no DWARF`), a CUI app by
/// a program's (its line says whether it has a TLS directory).
#[test]
fn the_mingw_checker_accepts_cui_apps_and_the_runtime_test_and_names_the_counts() {
    let d = fresh("mingw-kinds");
    let list = mingw_tree(&d, &["v001_fib", "v002_std_env"], &mingw_good());
    let (code, out) = check("windows-mingw", &d, &["--list", list.to_str().unwrap()]);
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("FAIL"), "{out}");
    let games = cui_games().len();
    let cases = 2 * games * CUI_CASES.len();
    assert!(
        out.contains(&format!(
            "{} entries, {} executables: 2 programs x 2, {games} CUI apps x 2 with {cases} case lines, 1 runtime test executable",
            4 + cases + 1,
            4 + 2 * games + 1
        )),
        "{out}"
    );
    assert!(ok_line(&out, "runtime-cirka_rt.exe").contains("no DWARF"));
    assert!(ok_line(&out, "chess_cui.exe").contains("no TLS directory"));
    assert!(ok_line(&out, "platformer_cui-debug.exe").contains("no TLS directory"));
    // Two runtime test executables are counted in the plural.
    let d = fresh("mingw-kinds2");
    let list = mingw_tree(&d, &["a"], &mingw_good());
    let t = d.join("tests-win");
    std::fs::write(t.join("bin/runtime-other.exe"), mingw_compiler_good()).unwrap();
    let mut m = std::fs::read_to_string(t.join("manifest.tsv")).unwrap();
    m.push_str("runtime-other\tbin/runtime-other.exe\t-\t0\t-\t--test-threads=1\n");
    std::fs::write(t.join("manifest.tsv"), m).unwrap();
    let (code, out) = check("windows-mingw", &d, &["--list", list.to_str().unwrap()]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("2 runtime test executables"), "{out}");
}

/// Each failure of the self-test's list of sets fails the check, with its
/// own message, and the other files are still checked.
#[test]
fn the_mingw_checker_fails_a_set_that_lacks_a_cui_app_or_the_runtime_test() {
    let first_game = cui_games()[0].clone();
    let release = format!("{first_game}_cui");
    let debug = format!("{first_game}_cui-debug");
    // A missing CUI executable, with its lines.
    let (code, out) = mingw_changed("mingw-nocui", |t| {
        std::fs::remove_file(t.join(format!("bin/{debug}.exe"))).unwrap();
        keep_manifest_lines(t, |l| !l.contains(&format!("bin/{debug}.exe")));
    });
    assert_eq!(code, 1, "{out}");
    assert!(
        out.lines().any(|l| l.starts_with("FAIL")
            && l.contains(&format!(
                "bin/{debug}.exe is missing (the CUI app of a game"
            ))),
        "{out}"
    );
    assert!(
        out.lines()
            .any(|l| l.starts_with("ok") && l.contains(&format!("{release}.exe"))),
        "the other files are still checked: {out}"
    );
    // A CUI line whose executable is missing.
    let (code, out) = mingw_changed("mingw-cuiline", |t| {
        std::fs::remove_file(t.join(format!("bin/{release}.exe"))).unwrap();
    });
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains(&format!(
            "line for {release}-new: bin/{release}.exe is missing"
        )),
        "{out}"
    );
    // A CUI executable that has no line.
    let (code, out) = mingw_changed("mingw-cuinoline", |t| {
        keep_manifest_lines(t, |l| !l.contains(&format!("bin/{release}.exe")));
    });
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains(&format!("bin/{release}.exe is not named by the manifest")),
        "{out}"
    );
    // No runtime test executable, then one without its line.
    let (code, out) = mingw_changed("mingw-noruntime", |t| {
        std::fs::remove_file(t.join("bin/runtime-cirka_rt.exe")).unwrap();
        keep_manifest_lines(t, |l| !l.starts_with("runtime-"));
    });
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("no bin/runtime-*.exe"), "{out}");
    let (code, out) = mingw_changed("mingw-runtimeline", |t| {
        keep_manifest_lines(t, |l| !l.starts_with("runtime-"));
    });
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("bin/runtime-cirka_rt.exe is not named by the manifest"),
        "{out}"
    );
    // A runtime executable that imports libunwind.dll: the compilers'
    // rules name it, and the other files are still checked.
    let (code, out) = mingw_changed("mingw-rtunwind", |t| {
        let bad = mingw_compiler(
            vec![
                ("KERNEL32.dll", vec!["ExitProcess"]),
                ("ntdll.dll", vec!["NtWriteFile"]),
                ("api-ms-win-crt-runtime-l1-1-0.dll", vec!["abort"]),
                ("libunwind.dll", vec!["_Unwind_RaiseException"]),
            ],
            &[],
            &[],
        );
        std::fs::write(t.join("bin/runtime-cirka_rt.exe"), bad).unwrap();
    });
    assert_eq!(code, 1, "{out}");
    let fail = out
        .lines()
        .find(|l| l.starts_with("FAIL") && l.contains("runtime-cirka_rt.exe"))
        .unwrap_or_else(|| panic!("no FAIL line for the runtime test: {out}"));
    assert!(fail.contains("libunwind.dll"), "{fail}");
    assert_eq!(
        out.lines().filter(|l| l.starts_with("FAIL")).count(),
        1,
        "{out}"
    );
    // A runtime executable with DWARF in it, and one that imports a DLL that
    // is not on the compilers' list.
    for (why, bad, want) in [
        (
            "debug section",
            mingw_compiler(
                vec![
                    ("KERNEL32.dll", vec!["ExitProcess"]),
                    ("api-ms-win-crt-runtime-l1-1-0.dll", vec!["abort"]),
                ],
                &[".text", ".debug_info"],
                &[],
            ),
            "section .debug_i ",
        ),
        (
            "USER32.dll",
            mingw_compiler(
                vec![
                    ("KERNEL32.dll", vec!["ExitProcess"]),
                    ("api-ms-win-crt-runtime-l1-1-0.dll", vec!["abort"]),
                    ("USER32.dll", vec!["MessageBoxA"]),
                ],
                &[],
                &[],
            ),
            "USER32.dll",
        ),
    ] {
        let (code, out) = mingw_changed("mingw-rtbad", |t| {
            std::fs::write(t.join("bin/runtime-cirka_rt.exe"), &bad).unwrap();
        });
        assert_eq!(code, 1, "{why}: {out}");
        let fail = out
            .lines()
            .find(|l| l.starts_with("FAIL") && l.contains("runtime-cirka_rt.exe"))
            .unwrap_or_else(|| panic!("{why}: no FAIL line: {out}"));
        assert!(fail.contains(want), "{why}: {fail}");
    }
    // A CUI app is a user's program: ntdll.dll, which a runtime test may
    // import (the compilers' list), fails there.
    let (code, out) = mingw_changed("mingw-cuintdll", |t| {
        std::fs::write(t.join(format!("bin/{release}.exe")), mingw_compiler_good()).unwrap();
    });
    assert_eq!(code, 1, "{out}");
    let fail = out
        .lines()
        .find(|l| l.starts_with("FAIL") && l.contains(&format!("{release}.exe")))
        .unwrap_or_else(|| panic!("no FAIL line for the CUI app: {out}"));
    assert!(fail.contains("ntdll.dll"), "{fail}");
}

// ---- BUG-0351: `achc --version` in the Docker builds ----

/// The build script takes the commit from `CIRKA_COMMIT` before it runs git,
/// treats an empty value as unset, and tells cargo to run it again when the
/// variable changes. D2's rules stay: `build.rs` is always watched, git's
/// paths only from `git rev-parse --git-path`, and nothing missing.
#[test]
fn achc_build_script_reads_the_commit_from_the_environment_before_git() {
    let script = read("crates/achc/build.rs");
    assert!(script.contains("cargo:rerun-if-env-changed=CIRKA_COMMIT"));
    let env_at = script.find("\"CIRKA_COMMIT\"").expect("reads CIRKA_COMMIT");
    let git_at = script
        .find("git(&[\"rev-parse\", \"--short\", \"HEAD\"])")
        .expect("falls back to git");
    let unknown_at = script
        .find("cargo:rustc-env=ACHC_COMMIT=unknown")
        .expect("and then to unknown");
    assert!(
        env_at < git_at && git_at < unknown_at,
        "the order is the variable, git, unknown"
    );
    assert!(
        script.contains(".filter(|s| !s.is_empty())"),
        "an empty CIRKA_COMMIT is not a commit"
    );
    // D2's rules are kept (the test above this section checks them too).
    assert!(script.contains("cargo:rerun-if-changed=build.rs"));
    assert!(script.contains("\"--git-path\""));
    assert!(!script.contains(".git/"));
    // `.env.sample` documents the variable: normally unset.
    let sample = read(".env.sample");
    assert!(
        sample.contains("CIRKA_COMMIT="),
        ".env.sample lacks CIRKA_COMMIT"
    );
}

/// `achc --version` names the commit, which the Docker builds now pass in
/// (BUG-0351), and no version: aCHC has none (ADR-024).
#[test]
fn achc_version_line_names_the_commit_and_no_version() {
    let main = read("crates/achc/src/main.rs");
    assert!(
        main.contains("println!(\"aCHC {}\", env!(\"ACHC_COMMIT\"));"),
        "crates/achc/src/main.rs: the version line"
    );
    assert!(
        !main.contains("CARGO_PKG_VERSION"),
        "crates/achc/src/main.rs: aCHC has no version (ADR-024)"
    );
}

/// The text of each stage of a Dockerfile (comments out), by stage name.
fn stage_codes(file: &str) -> Vec<(String, String)> {
    let code = dockerfile_code(&read(file));
    let mut out: Vec<(String, String)> = Vec::new();
    for line in code.lines() {
        let w: Vec<&str> = line.split_whitespace().collect();
        if let ["FROM", _, "AS", name] = w.as_slice() {
            out.push((name.to_string(), String::new()));
        }
        if let Some((_, text)) = out.last_mut() {
            text.push_str(line);
            text.push('\n');
        }
    }
    out
}

/// Every stage that builds achc declares `ARG CIRKA_COMMIT=` right before the
/// RUN of that cargo build (an ARG is in the environment of the RUNs after
/// it, so cargo and the build script see it), and no other stage has it: a
/// changed value makes every later RUN of its stage miss the cache.
#[test]
fn every_dockerfile_that_builds_achc_passes_the_commit_to_that_build() {
    let mut builds = 0;
    for file in [
        "docker/Dockerfile.windows",
        "docker/Dockerfile.windows-mingw",
        "docker/Dockerfile.macos",
    ] {
        for (name, code) in stage_codes(file) {
            let builds_achc = code.contains("-p achc") || code.contains("in cirka achc");
            let arg_at = code.find("ARG CIRKA_COMMIT=\n");
            if !builds_achc {
                assert!(
                    arg_at.is_none(),
                    "{file}: the stage {name} does not build achc and must not see CIRKA_COMMIT"
                );
                continue;
            }
            builds += 1;
            let arg_at = arg_at
                .unwrap_or_else(|| panic!("{file}: the stage {name} lacks `ARG CIRKA_COMMIT=`"));
            assert_eq!(
                code.matches("ARG CIRKA_COMMIT").count(),
                1,
                "{file}: {name}"
            );
            // The first RUN that names achc, and the instruction right after
            // the ARG: the same one.
            let mark = code
                .find("-p achc")
                .or_else(|| code.find("in cirka achc"))
                .unwrap();
            let run_at = code[..mark].rfind("RUN ").unwrap();
            assert!(
                arg_at < run_at,
                "{file}: {name}: the ARG is after the build"
            );
            assert!(
                !code[arg_at..run_at].contains("RUN "),
                "{file}: {name}: another RUN between the ARG and the build of achc"
            );
            // Nothing in the build hides the variable from cargo.
            let run = &code[run_at..];
            assert!(
                !run.contains("env -i") && !run.contains("unset CIRKA_COMMIT"),
                "{file}: {name}"
            );
        }
    }
    // windows, mingw `compilers`, mingw `maps` and macos.
    assert_eq!(builds, 4);
}

/// The base image and its digest of the macOS Dockerfile are shared with
/// another project: the fix did not touch them.
#[test]
fn the_commit_argument_leaves_the_macos_base_image_alone() {
    let text = read("docker/Dockerfile.macos");
    assert!(text.contains("FROM messense/cargo-zigbuild:latest@sha256:eb5578cfc06e070a09deb7b5852474bd128a4e561f9f123261b5ed2405e478b1 AS tool-builder"));
}

/// `build-cross.sh` passes the commit as a build argument for every system
/// that builds an achc (not `linux`: its image builds none), even empty when
/// git fails (the build goes on), and writes it to `commit.txt` beside the
/// files of every system (`linux` too: `dist-products.sh --from` reads it).
#[test]
fn build_cross_passes_the_commit_and_writes_commit_txt() {
    let script = read("scripts/build-cross.sh");
    assert!(script.contains("git rev-parse --short HEAD"));
    assert!(script.contains("--build-arg \"CIRKA_COMMIT=$commit\""));
    assert!(script.contains("> \"$out/commit.txt\""));
    let want = Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .current_dir(root())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    for os in ["windows", "macos", "windows-mingw", "windows-mingw-trial"] {
        let tmp = fresh(&format!("commit-{os}"));
        let out = tmp.join("out");
        let run = build_cross(
            &format!("script-commit-{os}"),
            &[os, "--out", out.to_str().unwrap()],
            false,
        );
        assert_eq!(run.code, 0, "{os}: {}", run.stderr);
        let build = &run.calls[0];
        let passed = build
            .split_whitespace()
            .find_map(|w| w.strip_prefix("CIRKA_COMMIT="))
            .unwrap_or_else(|| panic!("{os}: no CIRKA_COMMIT in {build}"));
        assert_eq!(passed, want, "{os}: {build}");
        assert!(
            build.contains(&format!("--build-arg CIRKA_COMMIT={want}")),
            "{os}: {build}"
        );
        let file = std::fs::read_to_string(out.join("commit.txt")).unwrap();
        assert_eq!(file.trim_end(), want, "{os}");
    }
    // linux: no CIRKA_COMMIT (no achc), but the commit.txt is written.
    let tmp = fresh("commit-linux");
    let out = tmp.join("out");
    let run = build_cross(
        "script-commit-linux",
        &["linux", "--out", out.to_str().unwrap()],
        false,
    );
    assert_eq!(run.code, 0, "linux: {}", run.stderr);
    assert!(!run.calls[0].contains("CIRKA_COMMIT"), "{}", run.calls[0]);
    let file = std::fs::read_to_string(out.join("commit.txt")).unwrap();
    assert_eq!(file.trim_end(), want, "linux");
}

/// When git fails the build is not stopped: the argument is empty, a note
/// says so, and `commit.txt` is empty (the checker then fails on it).
#[test]
fn build_cross_goes_on_without_a_commit_when_git_fails() {
    let tmp = fresh("commit-nogit");
    let out = tmp.join("out");
    let nowhere = tmp.join("no-repository");
    let run = build_cross_env(
        "script-commit-nogit",
        &["macos", "--out", out.to_str().unwrap()],
        false,
        &[("GIT_DIR", nowhere.to_str().unwrap())],
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(run.stderr.contains("no commit from git"), "{}", run.stderr);
    let build = &run.calls[0];
    assert!(
        build.split_whitespace().any(|w| w == "CIRKA_COMMIT="),
        "{build}"
    );
    assert_eq!(
        std::fs::read_to_string(out.join("commit.txt"))
            .unwrap()
            .trim(),
        ""
    );
    // A commit.txt of an older run is replaced, not kept.
    std::fs::write(out.join("commit.txt"), "deadbee\n").unwrap();
    let run = build_cross_env(
        "script-commit-nogit-2",
        &["macos", "--out", out.to_str().unwrap()],
        false,
        &[("GIT_DIR", nowhere.to_str().unwrap())],
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(
        std::fs::read_to_string(out.join("commit.txt"))
            .unwrap()
            .trim(),
        ""
    );
}

/// The checker looks for the bytes of `commit.txt` in achc: windows, windows
/// (mingw) and both forms of macOS. A binary without them, a missing
/// `commit.txt` and an empty one fail; the ok line names the commit. CI does
/// not skip the check, and its upload takes the whole directory.
#[test]
fn the_checker_finds_the_commit_in_achc() {
    let commit = "a1f231c";
    // A Mach-O achc holds the commit in its data, before the code signature
    // (the checker holds the bytes after a signature to zeros): it goes after
    // the usage text of each slice, and `write_all` signs the file again. A
    // PE file takes it at its end.
    let with = |mut v: Vec<u8>| {
        let mark = format!("\0aCHC \0{commit}\0").into_bytes();
        let usage = usage_of("achc");
        let places: Vec<usize> = v
            .windows(usage.len())
            .enumerate()
            .filter(|(_, w)| *w == usage)
            .map(|(i, _)| i + 0x80)
            .collect();
        if places.is_empty() {
            v.extend_from_slice(&mark);
        }
        for at in places {
            v[at..at + mark.len()].copy_from_slice(&mark);
        }
        v
    };
    let line = format!("achc holds the commit {commit}");
    // (os, arguments, the binary of achc, its file name, the other compiler)
    let pe_exe = pe(0x8664, 3, &["KERNEL32.dll"]);
    let both = [CPU_X86_64, CPU_ARM64];
    let cases: Vec<(&str, Vec<&str>, Vec<u8>, &str, &str, Vec<u8>)> = vec![
        (
            "windows",
            vec![],
            pe_exe.clone(),
            "achc.exe",
            "cirka.exe",
            pe_exe.clone(),
        ),
        (
            "macos",
            vec![],
            macho_of("achc", &both, true, 2, true),
            "achc",
            "cirka",
            macho_of("cirka", &both, true, 2, true),
        ),
        (
            "macos",
            vec!["--arch", "aarch64"],
            macho_of("achc", &[CPU_ARM64], false, 2, true),
            "achc",
            "cirka",
            macho_of("cirka", &[CPU_ARM64], false, 2, true),
        ),
    ];
    for (os, args, achc, achc_name, cirka_name, cirka) in cases {
        let label = format!("{os} {args:?}");
        let d = fresh("commit-check");
        write_all(
            &d,
            &[
                (achc_name, with(achc.clone())),
                (cirka_name, cirka.clone()),
                ("commit.txt", format!("{commit}\n").into_bytes()),
            ],
        );
        let (code, out) = check_with_commit(os, &d, &args);
        assert_eq!(code, 0, "{label}: {out}");
        let ok = out
            .lines()
            .find(|l| l.starts_with("ok") && l.contains("commit.txt"))
            .unwrap_or_else(|| panic!("{label}: no ok line for commit.txt: {out}"));
        assert!(
            ok.contains(&line.replace("achc", achc_name)),
            "{label}: {ok}"
        );
        // A binary without the commit (it says `unknown`, as in the bug).
        write_all(&d, &[(achc_name, achc.clone())]);
        let (code, out) = check_with_commit(os, &d, &args);
        assert_eq!(code, 1, "{label}: {out}");
        assert!(
            out.contains(&format!(
                "FAIL {}: {achc_name} does not hold the commit {commit}",
                d.join("commit.txt").display()
            )),
            "{label}: {out}"
        );
        // An empty commit.txt, then none.
        write_all(
            &d,
            &[
                (achc_name, with(achc.clone())),
                ("commit.txt", b"\n".to_vec()),
            ],
        );
        let (code, out) = check_with_commit(os, &d, &args);
        assert_eq!(code, 1, "{label}: {out}");
        assert!(out.contains("commit.txt: is empty"), "{label}: {out}");
        std::fs::remove_file(d.join("commit.txt")).unwrap();
        let (code, out) = check_with_commit(os, &d, &args);
        assert_eq!(code, 1, "{label}: {out}");
        assert!(
            out.contains("FAIL") && out.contains("commit.txt: cannot read"),
            "{label}: {out}"
        );
        // The other checks do not depend on it: --no-commit-check is theirs.
        let (code, out) = check(os, &d, &args);
        assert_eq!(code, 0, "{label}: {out}");
        assert!(!out.contains("commit.txt"), "{label}: {out}");
    }
    let ci = read(".github/workflows/ci.yml");
    assert!(
        !ci.contains("--no-commit-check"),
        "CI must not skip the check of commit.txt"
    );
    assert!(ci.contains("${{ runner.temp }}/cross/${{ matrix.os }}"));
}

/// The mingw form: `commit.txt` against `achc.exe`, on a whole tree.
#[test]
fn the_mingw_checker_finds_the_commit_in_achc() {
    let commit = "0badf00d";
    let (d, list) = mingw_dir("mingw-commit");
    let mut achc = mingw_compiler_good();
    achc.extend_from_slice(format!("\0aCHC \0{commit}\0").as_bytes());
    write_all(
        &d,
        &[
            ("achc.exe", achc),
            ("commit.txt", format!("{commit}\n").into_bytes()),
        ],
    );
    let (code, out) = check_with_commit("windows-mingw", &d, &["--list", list.as_str()]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains(&format!("commit.txt: achc.exe holds the commit {commit}")),
        "{out}"
    );
    std::fs::remove_file(d.join("commit.txt")).unwrap();
    let (code, out) = check_with_commit("windows-mingw", &d, &["--list", list.as_str()]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("commit.txt: cannot read"), "{out}");
    write_all(&d, &[("commit.txt", b"1234567\n".to_vec())]);
    let (code, out) = check_with_commit("windows-mingw", &d, &["--list", list.as_str()]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("achc.exe does not hold the commit 1234567"),
        "{out}"
    );
}

/// The checker's own self-test covers the same cases.
#[test]
fn the_checker_self_test_covers_the_commit_check() {
    let script = read("scripts/check-cross-artifacts.py");
    for want in [
        "the commit is in achc",
        "the commit is not in achc",
        "no commit.txt",
        "an empty commit.txt",
    ] {
        assert!(script.contains(want), "{want}");
    }
}

/// The mingw form refuses a pseudo relocation (BUG-0352, ADR-429): the stage
/// `link` of the image runs `scripts/check-mingw-pseudo-reloc.sh`, which
/// builds a program with a C file that calls `lgamma` without
/// `__declspec(dllimport)`, first with no extra argument (it must fail with
/// lld's text and the driver's help line) and then with
/// `-Wl,--enable-runtime-pseudo-reloc` (it must build, with lld's warning
/// reported as the driver's). Only the files and the script's conditions are
/// checked here; the image runs in CI.
#[test]
fn the_mingw_image_tests_that_a_pseudo_relocation_is_refused() {
    let file = "docker/Dockerfile.windows-mingw";
    let code = dockerfile_code(&read(file));
    let link_at = code.find("FROM ubuntu:24.04 AS link").unwrap();
    let artifact_at = code.find("FROM scratch AS artifact").unwrap();
    let link = &code[link_at..artifact_at];
    for want in [
        "COPY scripts/check-mingw-pseudo-reloc.sh scripts/check-mingw-pseudo-reloc.sh",
        "COPY tests/cirkalang/windows-link tests/cirkalang/windows-link",
        "RUN CIRKA_PREFIX=/opt/cirka bash scripts/check-mingw-pseudo-reloc.sh",
    ] {
        assert!(link.contains(want), "{file} lacks {want:?}");
    }
    // After the links of the test programs, so that a failure of one of them
    // is seen first.
    assert!(
        link.find("bash scripts/build-win-tests-mingw.sh").unwrap()
            < link
                .find("bash scripts/check-mingw-pseudo-reloc.sh")
                .unwrap(),
        "{link}"
    );
    // The inputs: a C file that calls `lgamma` with a plain declaration (no
    // header, no dllimport), and a program that calls it through FFI.
    let c = read("tests/cirkalang/windows-link/lgamma_call.c");
    assert!(c.contains("double lgamma(double);"), "{c}");
    assert!(c.contains("return lgamma(x);"), "{c}");
    let code_c: String = c
        .lines()
        .filter(|l| !l.trim_start().starts_with('*') && !l.trim_start().starts_with("/*"))
        .collect();
    assert!(!code_c.contains("dllimport"), "{code_c}");
    assert!(!code_c.contains("#include"), "{code_c}");
    let prog = read("tests/cirkalang/windows-link/pseudo_reloc.cirka");
    assert!(
        prog.contains("fn cirka_test_lgamma(Float) -> Float;"),
        "{prog}"
    );
    assert!(c.contains("cirka_test_lgamma"), "{c}");
    // The script: the tree's tools only, the two builds, and what each must
    // show.
    let sh = read("scripts/check-mingw-pseudo-reloc.sh");
    for want in [
        "unset CIRKA_CLANG CIRKA_RUNTIME_DIR CIRKA_WINDOWS_SDK_DIR",
        "$CIRKA_PREFIX/bin/cirka",
        "$CIRKA_PREFIX/libexec/llvm/bin/clang",
        "--target=x86_64-w64-mingw32 -O1 -c",
        "\"--target=$triple\"",
        // Case 1: refused, with lld's text and the help line.
        "|| code=$?",
        "[ \"$code\" != 0 ]",
        "\"requires pseudo relocations\"",
        "declare it with `__declspec(dllimport)`",
        // Case 2: allowed, lld's warning is the driver's.
        "-Wl,--enable-runtime-pseudo-reloc",
        "\"is too narrow\"",
        "warning: the Windows link (mingw form, run 3 of 3, linking) said: ",
    ] {
        assert!(
            sh.contains(want),
            "check-mingw-pseudo-reloc.sh lacks {want:?}"
        );
    }
    assert!(sh.contains("set -euo pipefail"));
    // The two cases run in this order: the refused one, then the allowed one.
    assert!(
        sh.find("# 1. The link is refused.").unwrap() < sh.find("# 2. The user allows it").unwrap()
    );
    // The help line the script looks for is the driver's.
    let native = read("crates/cirka-driver/src/native.rs");
    assert!(
        native.contains("declare it with `__declspec(dllimport)`"),
        "the driver's help line"
    );
    assert!(native.contains("\"requires pseudo relocations\""));
    // The script is executable in the tree (the image runs it with bash, but
    // the mode is what the other scripts have).
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(root().join("scripts/check-mingw-pseudo-reloc.sh"))
            .unwrap()
            .permissions()
            .mode();
        assert!(mode & 0o111 != 0, "{mode:o}");
    }
}

// ---- the Linux image and `build-cross.sh linux` (FEAT-0347, R4) ----

/// The image of the Linux `cirka` (23 section 6.1, 9.1): Ubuntu 22.04 pinned
/// by the digest of its index, Rust from rust-toolchain.toml (pinned and
/// asserted), no LLVM, `cirka` and the four flavours of the runtime with the
/// flags of the driver, and an `artifact` stage with the files of 23 section
/// 8.2. The Docker context keeps `.env` out.
#[test]
fn the_linux_image_is_a_pinned_ubuntu_22_04_with_the_four_runtimes() {
    let file = "docker/Dockerfile.linux";
    let text = read(file);
    let st = stages(&text);
    let names: Vec<&str> = st.iter().map(|(_, n)| n.as_str()).collect();
    assert_eq!(names, ["tool", "build", "artifact"], "{file}");
    // The base image: ubuntu:22.04, by the digest of its index (64 hex).
    let (image, _) = &st[0];
    let (name, digest) = image
        .split_once("@sha256:")
        .unwrap_or_else(|| panic!("{image}"));
    assert_eq!(name, "ubuntu:22.04", "{file}");
    assert!(
        digest.len() == 64
            && digest
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
        "{file}: {digest}"
    );
    assert!(
        text.contains("2027-01-01"),
        "{file} does not date the digest"
    );
    // The other stages start from the first, and the files from scratch.
    assert_eq!(st[1], ("tool".to_string(), "build".to_string()));
    assert_eq!(st[2], ("scratch".to_string(), "artifact".to_string()));
    let code = dockerfile_code(&text);
    // Rust: the channel of rust-toolchain.toml, installed, pinned, asserted.
    for want in [
        "ARG RUST_CHANNEL=",
        "--default-toolchain \"${RUST_CHANNEL}\"",
        "ENV RUSTUP_TOOLCHAIN=${RUST_CHANNEL}",
        r#"RUN case "$(rustc --version)" in "rustc ${RUST_CHANNEL} "*) ;;"#,
        "exit 1 ;; esac",
        "CARGO_HOME=/usr/local/cargo",
        "WORKDIR /work",
        "COPY . /work",
        "cargo build --release --locked -p cirka;",
    ] {
        assert!(code.contains(want), "{file} lacks {want:?}");
    }
    let toolchain = read("rust-toolchain.toml");
    let channel = toolchain
        .lines()
        .find_map(|l| l.trim().strip_prefix("channel"))
        .and_then(|l| l.split('"').nth(1))
        .expect("a channel in rust-toolchain.toml");
    assert!(!code.contains(channel), "{file} repeats the Rust version");
    // The apt packages of a Rust build only: no LLVM, no clang.
    let apt = code
        .lines()
        .find(|l| l.contains("apt-get install"))
        .expect("an apt-get install line");
    for want in ["ca-certificates", "curl", "gcc", "libc6-dev"] {
        assert!(apt.contains(want), "{apt}");
    }
    let lower = code.to_lowercase();
    for refused in ["llvm", "clang", "lld", "xwin", "cargo-zigbuild"] {
        assert!(!lower.contains(refused), "{file} names {refused:?}");
    }
    // The four flavours, with the flags of the driver and of build-runtime.sh.
    let native = read("crates/cirka-driver/src/native.rs");
    let flag = |name: &str| -> String {
        let at = native.find(&format!("const {name}: &str = ")).unwrap();
        native[at..].split('"').nth(1).unwrap().to_string()
    };
    assert_eq!(flag("RUNTIME_RUSTFLAGS"), "-C relocation-model=pie");
    assert_eq!(
        flag("PIC_RUSTFLAGS"),
        "-C relocation-model=pic --cfg cirka_lib"
    );
    for want in [
        r#"pie="-C relocation-model=pie""#,
        r#"pic="-C relocation-model=pic --cfg cirka_lib""#,
        r#"RUSTFLAGS="$pie" cargo build --release --locked -p cirka-runtime --target-dir target/rt;"#,
        r#"RUSTFLAGS="$pie" cargo build --release --locked -p cirka-runtime --features debug-rt --target-dir target/rt-debug;"#,
        r#"RUSTFLAGS="$pic" cargo build --release --locked -p cirka-runtime --target-dir target/rt-pic;"#,
        r#"RUSTFLAGS="$pic" cargo build --release --locked -p cirka-runtime --features debug-rt --target-dir target/rt-pic-debug;"#,
    ] {
        assert!(code.contains(want), "{file} lacks {want:?}");
    }
    assert!(!code.contains("tsan"), "{file} builds the tsan flavour");
    // The files, in the layout of 23 section 8.2 (what find_runtime reads).
    for want in [
        "cp target/release/cirka /out/bin/cirka;",
        "rt=/out/lib/cirka/rt/x86_64-unknown-linux-gnu;",
        r#"cp target/rt/release/libcirka_rt.a "$rt/libcirka_rt.a";"#,
        r#"cp target/rt-debug/release/libcirka_rt.a "$rt/debug/libcirka_rt.a";"#,
        r#"cp target/rt-pic/release/libcirka_rt.a "$rt/pic/libcirka_rt.a";"#,
        r#"cp target/rt-pic-debug/release/libcirka_rt.a "$rt/pic-debug/libcirka_rt.a";"#,
        "COPY --from=build /out/ /",
        "ENTRYPOINT",
    ] {
        assert!(code.contains(want), "{file} lacks {want:?}");
    }
    // No `.env` reaches the image: no COPY names it, and the context leaves it out.
    for line in code
        .lines()
        .filter(|l| l.trim_start().starts_with("COPY") || l.trim_start().starts_with("ADD"))
    {
        assert!(!line.contains(".env"), "{file}: {line}");
    }
    let ignore = read(".dockerignore");
    let lines: Vec<&str> = ignore.lines().map(str::trim).collect();
    for want in [".env", "docs/artifacts/", "target/"] {
        assert!(lines.contains(&want), "{want} is not in .dockerignore");
    }
}

/// `build-cross.sh linux` builds the Linux image with the Rust channel alone
/// (no runtime flag, no commit: there is no achc), copies `bin/cirka` and
/// `lib/cirka/rt/`, and replaces what an earlier run left. It takes none of
/// `--runtime`, `--tests` and `--sdk`.
#[test]
fn build_cross_builds_the_linux_image_and_copies_the_layout() {
    let tmp = fresh("linux-out");
    let out = tmp.join("out");
    let run = build_cross(
        "script-linux",
        &["linux", "--out", out.to_str().unwrap()],
        false,
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    let words: Vec<&str> = run.calls.iter().map(|c| first_word(c)).collect();
    assert_eq!(
        words,
        ["build", "create", "cp", "cp", "rm", "rmi"],
        "{:?}",
        run.calls
    );
    let build = &run.calls[0];
    assert!(build.contains("-f docker/Dockerfile.linux "), "{build}");
    assert!(build.contains("--target artifact"), "{build}");
    assert!(build.contains("--build-arg RUST_CHANNEL="), "{build}");
    for refused in ["BUILD_RUNTIME", "CIRKA_COMMIT", "LLVM_VERSION", "MACOS_SDK"] {
        assert!(!build.contains(refused), "{build}");
    }
    let tag = build
        .split_whitespace()
        .skip_while(|w| *w != "-t")
        .nth(1)
        .unwrap();
    assert!(tag.starts_with("cirka-cross-linux:"), "{tag}");
    assert!(
        run.calls[2].starts_with("cp fakecid:/bin/cirka "),
        "{:?}",
        run.calls
    );
    assert!(
        run.calls[3].starts_with("cp fakecid:/lib/cirka/rt "),
        "{:?}",
        run.calls
    );
    assert_eq!(run.calls[4], "rm fakecid");
    assert_eq!(run.calls[5], format!("rmi {tag}"));
    assert!(out.join("bin/cirka").is_file());
    assert!(out.join("lib/cirka/rt").is_dir());
    assert!(out.join("commit.txt").is_file());
    // Older files are replaced; nothing else in DIR is touched.
    std::fs::write(out.join("bin/cirka"), "old").unwrap();
    std::fs::create_dir_all(out.join("lib/cirka/rt/old-triple")).unwrap();
    std::fs::write(out.join("lib/cirka/keep"), "mine").unwrap();
    let run = build_cross(
        "script-linux-again",
        &["linux", "--out", out.to_str().unwrap()],
        false,
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(std::fs::read_to_string(out.join("bin/cirka")).unwrap(), "x");
    assert!(!out.join("lib/cirka/rt/old-triple").exists());
    assert_eq!(
        std::fs::read_to_string(out.join("lib/cirka/keep")).unwrap(),
        "mine"
    );
    // The flags it refuses, before docker is called.
    for args in [
        &["--runtime"][..],
        &["--tests"],
        &["--sdk", "open"],
        &["--sdk=bundled"],
    ] {
        let mut all = vec!["linux", "--out", out.to_str().unwrap()];
        all.extend_from_slice(args);
        let run = build_cross("script-linux-bad", &all, false);
        assert_eq!(run.code, 2, "{args:?}: {}", run.stderr);
        assert!(run.calls.is_empty(), "{args:?}: {:?}", run.calls);
        assert!(run.stderr.contains("usage"), "{args:?}: {}", run.stderr);
    }
}

// ---- check-cross-artifacts.py linux (FEAT-0347, R4) ----

/// An x86-64 ELF shared object that needs each of `names` (`GLIBC_2.34`, ...),
/// made by the helper of the scan's tests (tests/dist/make_inputs.py).
fn elf_needing(dir: &Path, names: &[&str]) -> Vec<u8> {
    elf_with_sections(dir, names, &[])
}

/// The same, with an empty section `(name, sh_flags)` after `.shstrtab` for
/// each of `sections` (`SHF_ALLOC` is 2).
fn elf_with_sections(dir: &Path, names: &[&str], sections: &[(&str, u32)]) -> Vec<u8> {
    let out = dir.join("elf.bin");
    let mut cmd = Command::new("python3");
    cmd.args(["-I", "-B"])
        .arg(root().join("tests/dist/make_inputs.py"))
        .args(["elf"])
        .arg(&out);
    for (name, flags) in sections {
        cmd.arg("--section").arg(format!("{name}={flags}"));
    }
    cmd.args(names);
    let r = cmd.output().unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    std::fs::read(out).unwrap()
}

/// A relocatable x86-64 ELF object (a member of the runtimes) that defines
/// the global functions `defined` and holds `rodata`.
fn elf_object(dir: &Path, defined: &[&str], rodata: &str) -> Vec<u8> {
    let out = dir.join("rel.bin");
    let r = Command::new("python3")
        .args(["-I", "-B"])
        .arg(root().join("tests/dist/make_inputs.py"))
        .args(["rel"])
        .arg(&out)
        .args(["--rodata", rodata, "--undefined", "malloc"])
        .args(defined)
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    std::fs::read(out).unwrap()
}

/// The text that only the debug flavours of the runtime hold
/// (crates/cirka-runtime/src/debug.rs).
const DEBUG_RUNTIME_TEXT: &str = "cirka debug runtime: ";

/// A Linux runtime archive of the flavour `flavour` (`""` is the release
/// one), with two relocatable ELF objects for `machine` and the symbol table
/// member `/`: the pic flavours define the library API (`cirka_rt_init`,
/// `cirka_rt_shutdown`), the debug flavours hold the debug runtime's text.
fn elf_archive(flavour: &str, machine: u16) -> Vec<u8> {
    let tmp = fresh("linux-obj");
    let pic = flavour.starts_with("pic");
    let debug = flavour.ends_with("debug");
    let mut defined = vec!["cirka_main"];
    if pic {
        defined.extend(["cirka_rt_init", "cirka_rt_shutdown"]);
    }
    let rodata = format!(
        "rodata {flavour}{}",
        if debug { DEBUG_RUNTIME_TEXT } else { "" }
    );
    let mut lib = b"!<arch>\n".to_vec();
    lib.extend(ar_member("/", &[0u8; 4]));
    for (i, obj) in [
        elf_object(&tmp, &defined, &rodata),
        elf_object(&tmp, &["helper"], ""),
    ]
    .into_iter()
    .enumerate()
    {
        let mut obj = obj;
        obj[18..20].copy_from_slice(&machine.to_le_bytes());
        lib.extend(ar_member(&format!("o{i}.o/"), &obj));
    }
    lib
}

/// The tree of `build-cross.sh linux`: `bin/cirka` (an ELF needing `names`)
/// and the four runtimes, except the flavours in `skip`.
fn linux_tree(name: &str, names: &[&str], machine: u16, skip: &[&str]) -> Tmp {
    let d = fresh(name);
    std::fs::create_dir_all(d.join("bin")).unwrap();
    let mut exe = elf_needing(&d, names);
    exe[18..20].copy_from_slice(&machine.to_le_bytes());
    std::fs::write(d.join("bin/cirka"), exe).unwrap();
    std::fs::remove_file(d.join("elf.bin")).unwrap();
    for flavour in ["", "debug", "pic", "pic-debug"] {
        if skip.contains(&flavour) {
            continue;
        }
        let sub = d
            .join("lib/cirka/rt/x86_64-unknown-linux-gnu")
            .join(flavour);
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("libcirka_rt.a"), elf_archive(flavour, 62)).unwrap();
    }
    d
}

/// A good tree passes and prints the measured maximum; a missing flavour, a
/// `cirka` of another machine, a GLIBC or GLIBCXX above the floor of 23
/// section 6.1 and a missing `readelf` fail, each with its own line.
#[test]
fn the_linux_checker_reads_the_layout_and_the_glibc_maximum() {
    let d = linux_tree(
        "linux-ok",
        &["GLIBC_2.4", "GLIBC_2.34", "GLIBCXX_3.4.30"],
        62,
        &[],
    );
    let (code, out) = check("linux", &d, &[]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(out.matches("ok   ").count(), 5, "{out}");
    assert!(
        out.contains("needs at most GLIBC_2.34, GLIBCXX_3.4.30"),
        "{out}"
    );
    for flavour in ["release", "debug", "pic", "pic-debug"] {
        assert!(out.contains(&format!("{flavour}: archive")), "{out}");
    }
    // A flavour that is missing.
    let d = linux_tree("linux-skip", &["GLIBC_2.34"], 62, &["pic-debug"]);
    let (code, out) = check("linux", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("pic-debug/libcirka_rt.a: missing (the pic-debug runtime)"),
        "{out}"
    );
    // `cirka` for another machine (AArch64).
    let d = linux_tree("linux-arm", &["GLIBC_2.34"], 183, &[]);
    let (code, out) = check("linux", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("bin/cirka: ELF for machine 0x00b7"), "{out}");
    // Above the floor: GLIBC_2.35 (glibc of 22.04), GLIBCXX_3.4.31.
    let d = linux_tree("linux-235", &["GLIBC_2.34", "GLIBC_2.35"], 62, &[]);
    let (code, out) = check("linux", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("needs GLIBC_2.35 (the floor is 2.34)")
            && out.contains("[measured: GLIBC_2.35]"),
        "{out}"
    );
    let d = linux_tree("linux-cxx", &["GLIBCXX_3.4.31"], 62, &[]);
    let (code, out) = check("linux", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("needs GLIBCXX_3.4.31 (the floor is 3.4.30)"),
        "{out}"
    );
    // The CXXABI ceiling (GCC 12's libstdc++, CXXABI_1.3.13) and the names that
    // are not numbered: they fail next to a numbered maximum within the floor.
    let d = linux_tree("linux-cxxabi-ok", &["GLIBC_2.34", "CXXABI_1.3.13"], 62, &[]);
    let (code, out) = check("linux", &d, &[]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("needs at most GLIBC_2.34, CXXABI_1.3.13"),
        "{out}"
    );
    for (name, names, want) in [
        (
            "linux-cxxabi",
            &["GLIBC_2.34", "CXXABI_1.3.14"][..],
            "needs CXXABI_1.3.14 (the floor is 1.3.13)",
        ),
        (
            "linux-relr",
            &["GLIBC_2.34", "GLIBC_ABI_DT_RELR"],
            "needs GLIBC_ABI_DT_RELR, which needs glibc 2.36 or later",
        ),
        (
            "linux-private",
            &["GLIBC_2.17", "GLIBC_PRIVATE"],
            "needs GLIBC_PRIVATE, a version name that is not numbered",
        ),
        (
            "linux-tm",
            &["CXXABI_1.3.13", "CXXABI_TM_1"],
            "needs CXXABI_TM_1, a version name that is not numbered",
        ),
    ] {
        let d = linux_tree(name, names, 62, &[]);
        let (code, out) = check("linux", &d, &[]);
        assert_eq!(code, 1, "{name}: {out}");
        assert!(out.contains(want), "{name}: {out}");
        assert!(out.contains("[measured: "), "{name}: {out}");
    }
    // No readelf: the check fails, it does not pass on nothing.
    let d = linux_tree("linux-noreadelf", &["GLIBC_2.34"], 62, &[]);
    let (code, out) = check("linux", &d, &["--readelf", "/nonexistent/readelf"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("cannot read the versions it needs"), "{out}");
    // A runtime that is not an archive of x86-64 ELF objects.
    let d = linux_tree("linux-badrt", &["GLIBC_2.34"], 62, &[]);
    std::fs::write(
        d.join("lib/cirka/rt/x86_64-unknown-linux-gnu/pic/libcirka_rt.a"),
        elf_archive("pic", 183),
    )
    .unwrap();
    std::fs::write(
        d.join("lib/cirka/rt/x86_64-unknown-linux-gnu/debug/libcirka_rt.a"),
        b"not an archive",
    )
    .unwrap();
    let (code, out) = check("linux", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("pic: member 'o0.o/': ELF for machine 0x00b7"),
        "{out}"
    );
    assert!(out.contains("debug: not an archive"), "{out}");
}

/// A tree with a `bin/cirka` that has the empty sections `sections` (and
/// needs `names`).
fn linux_tree_with_exe_sections(name: &str, names: &[&str], sections: &[(&str, u32)]) -> Tmp {
    let d = linux_tree(name, names, 62, &[]);
    let exe = elf_with_sections(&d, names, sections);
    std::fs::write(d.join("bin/cirka"), exe).unwrap();
    std::fs::remove_file(d.join("elf.bin")).unwrap();
    d
}

/// `bin/cirka` with debug information (a `.debug_*` or `.zdebug_*` section
/// that is not loaded) fails the linux check, and the measured versions are
/// printed all the same; a loaded `.debug_gdb_scripts` (rustc puts one into
/// every linux-gnu executable, and `strip=debuginfo` keeps loaded sections)
/// is fine. `Dockerfile.linux` still sets that strip.
#[test]
fn the_linux_checker_refuses_debug_sections_in_cirka() {
    let dockerfile = dockerfile_code(&read("docker/Dockerfile.linux"));
    assert!(
        dockerfile.contains("CARGO_PROFILE_RELEASE_STRIP=debuginfo"),
        "Dockerfile.linux no longer strips the debug information of cirka"
    );
    for (name, section, shown) in [
        ("linux-debug", ".debug_info", ".debug_info"),
        ("linux-zdebug", ".zdebug_info", ".zdebug_info"),
    ] {
        let d = linux_tree_with_exe_sections(
            name,
            &["GLIBC_2.34", "GLIBCXX_3.4.30"],
            &[(section, 0), (".debug_gdb_scripts", 2)],
        );
        let (code, out) = check("linux", &d, &[]);
        assert_eq!(code, 1, "{name}: {out}");
        assert!(
            out.contains(&format!(
                "bin/cirka: has debug information (sections {shown})"
            )),
            "{name}: {out}"
        );
        assert!(
            out.contains("[measured: GLIBC_2.34, GLIBCXX_3.4.30]"),
            "{name}: {out}"
        );
    }
    // The loaded one is not debug information.
    let d = linux_tree_with_exe_sections(
        "linux-gdb-scripts",
        &["GLIBC_2.34"],
        &[(".debug_gdb_scripts", 2)],
    );
    let (code, out) = check("linux", &d, &[]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("no debug sections"), "{out}");
    // Every problem is reported: the debug section and the GLIBC above the floor.
    let d = linux_tree_with_exe_sections("linux-debug-235", &["GLIBC_2.35"], &[(".debug_line", 0)]);
    let (code, out) = check("linux", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("has debug information")
            && out.contains("needs GLIBC_2.35 (the floor is 2.34)")
            && out.contains("[measured: GLIBC_2.35]"),
        "{out}"
    );
    // Without them the note says so.
    let d = linux_tree("linux-nodebug", &["GLIBC_2.34"], 62, &[]);
    let (code, out) = check("linux", &d, &[]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("no debug sections"), "{out}");
    // A section header table past the end of the file.
    let d = linux_tree("linux-badshoff", &["GLIBC_2.34"], 62, &[]);
    let mut exe = std::fs::read(d.join("bin/cirka")).unwrap();
    exe[0x28..0x30].copy_from_slice(&1_000_000u64.to_le_bytes());
    std::fs::write(d.join("bin/cirka"), exe).unwrap();
    let (code, out) = check("linux", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("bin/cirka: a section header table that goes past the end of the file"),
        "{out}"
    );
}

/// The four runtimes are told apart: they are pairwise different, the pic
/// flavours (and only they) define `cirka_rt_init` and `cirka_rt_shutdown`,
/// the debug flavours (and only they) hold the debug runtime's text.
#[test]
fn the_linux_checker_tells_the_four_runtime_flavours_apart() {
    let base = "lib/cirka/rt/x86_64-unknown-linux-gnu";
    // One archive under all four names.
    let d = linux_tree("linux-one-archive", &["GLIBC_2.34"], 62, &[]);
    let one = std::fs::read(d.join(base).join("libcirka_rt.a")).unwrap();
    for flavour in ["debug", "pic", "pic-debug"] {
        std::fs::write(d.join(base).join(flavour).join("libcirka_rt.a"), &one).unwrap();
    }
    let (code, out) = check("linux", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert_eq!(
        out.matches("the same bytes as the release runtime").count(),
        3,
        "{out}"
    );
    assert!(out.contains("pic: does not define cirka_rt_init"), "{out}");
    assert!(
        out.contains("debug: lacks the text 'cirka debug runtime: '"),
        "{out}"
    );
    // A flavour with another flavour's code.
    for (flavour, swapped, want) in [
        (
            "pic",
            "release",
            "pic: does not define cirka_rt_init (the library flavours do)",
        ),
        (
            "debug",
            "pic-debug",
            "debug: defines cirka_rt_init (only the pic flavours do)",
        ),
        (
            "pic-debug",
            "pic",
            "pic-debug: lacks the text 'cirka debug runtime: '",
        ),
        (
            "",
            "debug",
            "release: holds the text 'cirka debug runtime: '",
        ),
    ] {
        let d = linux_tree("linux-swapped", &["GLIBC_2.34"], 62, &[]);
        let mut wrong = elf_archive(swapped, 62);
        // The bytes must not equal another flavour's: name the flavour.
        wrong.extend(ar_member(
            "extra.o/",
            &elf_object(&fresh("linux-extra"), &["extra"], flavour),
        ));
        std::fs::write(d.join(base).join(flavour).join("libcirka_rt.a"), wrong).unwrap();
        let (code, out) = check("linux", &d, &[]);
        assert_eq!(code, 1, "{flavour}: {out}");
        assert!(out.contains(want), "{flavour}: {out}");
    }
}

/// `linux` takes no `--tests` or `--runtime`, `--readelf` is for it alone,
/// and the self-test has the cases for it (and passes).
#[test]
fn the_linux_checker_takes_its_options_and_has_self_test_cases() {
    let d = fresh("linux-usage");
    let (code, _) = check("linux", &d, &["--tests"]);
    assert_eq!(code, 2);
    let (code, _) = check("linux", &d, &["--runtime"]);
    assert_eq!(code, 2);
    let (code, _) = check("windows", &d, &["--readelf", "x"]);
    assert_eq!(code, 2);
    let script = read("scripts/check-cross-artifacts.py");
    for want in [
        "linux good tree",
        "linux prints the measured maximum",
        "linux compares versions by number",
        "linux missing flavour",
        "linux missing release runtime",
        "linux exe for another machine",
        "linux exe is an object",
        "linux exe is no ELF",
        "linux exe needing GLIBC_2.35",
        "linux exe needing GLIBCXX_3.4.31",
        "linux with no readelf",
        "linux runtime of another machine",
        "linux runtime is no archive",
        "linux GLIBC_2.4 and GLIBCXX_3.4.4 are below the floor (numeric order)",
        "linux exe with a bad e_shoff",
        "linux exe with a loaded .debug_gdb_scripts passes",
        "linux exe with an unloaded .debug_info",
        "linux exe with an unloaded .zdebug_info",
        "macos debug: a clean universal binary passes",
        "macos debug: a slice with N_STAB entries fails",
        "macos debug: a __DWARF segment fails",
        "macos debug: a __debug_info section in __TEXT fails",
        "macos debug: only the second slice dirty, named",
        "macos debug: a truncated symbol table fails as malformed",
        "linux one archive under all four names",
        "linux exe at the CXXABI_1.3.13 ceiling",
        "linux CXXABI versions compare by number",
        "linux GLIBC_2.4 with GLIBC_2.34 gives 2.34",
        "linux prints the largest GCC_ as information",
        "linux version definitions do not count",
        "msvc runtime good pair (regular and big-object headers)",
        "msvc runtime as a GNU/ELF archive",
        "msvc runtime identical files",
        "msvc debug runtime made of import objects",
        "linux fails closed on {label}",
        "a Name index line",
        "\"GLIBC_2.17a\"",
        "GLIBCXX_3.4.30 with a fourth number",
    ] {
        assert!(script.contains(want), "the self-test lacks {want:?}");
    }
    // The ELF reader is the scan's, loaded by path and not copied.
    assert!(script.contains("dist-scan.py"));
    assert!(script.contains("readelf.needs(path, data)"));
    assert!(script.contains("ds.elf_shape_problem(data)"));
    // No copy of the reader: the version needs are parsed in dist-scan.py
    // (the self-test's fake readelf output does name the section).
    assert!(!script.contains("class Readelf"));
    assert!(!script.contains("def needs("));
    let r = Command::new("python3")
        .args(["-I", "-B"])
        .arg(root().join("scripts/check-cross-artifacts.py"))
        .arg("--self-test")
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stdout));
}

/// `ci-cross: linux` (FEAT-0347, R4) is a build of its own: its entry has no
/// tests and no runtime flag and a timeout of 60 minutes, `all` does not
/// include it, and it runs beside the other systems. The workflow checks it
/// with the linux checker and uploads `cross-linux`.
#[test]
fn ci_cross_linux_is_a_build_of_its_own_and_not_in_all() {
    let p = plan("ci-cross: linux\nci-shards: none", "ci/run").unwrap();
    assert_eq!(p["cross"], "linux");
    assert_eq!(matrix_names(&p["cross_matrix"], "os"), ["linux"]);
    assert_eq!(matrix_names(&p["cross_matrix"], "tests"), ["0"]);
    assert_eq!(matrix_names(&p["cross_matrix"], "runtime"), ["0"]);
    assert_eq!(matrix_names(&p["cross_matrix"], "sdk"), [""]);
    assert!(
        p["cross_matrix"].contains("\"timeout\":60"),
        "{}",
        p["cross_matrix"]
    );
    // The run of the three systems of the products, in the order given.
    let p = plan(
        "ci-cross: linux,windows-mingw,macos-runtime\nci-shards: misc",
        "ci/run",
    )
    .unwrap();
    assert_eq!(
        matrix_names(&p["cross_matrix"], "os"),
        ["linux", "windows-mingw", "macos"]
    );
    // The full run feeds `dist-products.sh --from`: the windows-mingw job outputs
    // the msvc runtime (rt/) and the macos job the macOS runtimes.
    assert_eq!(matrix_names(&p["cross_matrix"], "runtime"), ["0", "1", "1"]);
    // `all` is the two systems of always.
    let p = plan("ci-cross: all", "ci/run").unwrap();
    assert_eq!(p["cross"], "windows,macos");
    assert_eq!(matrix_names(&p["cross_matrix"], "os"), ["windows", "macos"]);
    let ci = read(".github/workflows/ci.yml");
    assert!(ci.contains("if [ \"$TARGET_OS\" = linux ]; then"));
    assert!(ci.contains("check-cross-artifacts.py linux \"$RUNNER_TEMP/cross/$TARGET_OS\""));
    assert!(ci.contains("`linux` (not in `all`, 60 minutes)"));
    assert!(ci.contains("name: cross-${{ matrix.os }}"));
    // The usage text of the control line names it, and the script says it is
    // not in `all`.
    let planner = read("scripts/ci-plan.py");
    assert!(planner.contains("`linux` builds the Linux cirka"));
    assert!(planner.contains("CROSS_LINUX = {\"linux\": 60}"));
    assert!(planner.contains("`all` leaves it out."));
}

// ---- ci-dist: the `dist` job of ci.yml (FEAT-0347, R5c) ----

/// The outputs of the three products that `ci-dist: archives` needs
/// `ci-cross` to hold (windows-z3, the status of z3 for Windows, since R6c).
const DIST_SYSTEMS: &str = "linux,windows-mingw,windows-z3,macos-runtime";

#[test]
fn ci_dist_archives_with_the_three_systems_gives_the_outputs() {
    let msg = format!("ci-cross: {DIST_SYSTEMS}\nci-dist: archives\nci-shards: misc");
    let p = plan(&msg, "ci/lane-x").unwrap();
    assert_eq!(p["dist"], "archives");
    assert_eq!(p["dist_run"], "");
    assert_eq!(p["cross"], DIST_SYSTEMS);
    assert_eq!(
        matrix_names(&p["cross_matrix"], "os"),
        ["linux", "windows-mingw", "windows-z3", "macos"]
    );
    assert_eq!(p["z3_windows"], "build");
    // The dist job starts after the cross jobs: one job at a time for both.
    assert_eq!(p["parallel"], "2");
    // The word is not case sensitive and the line's white space is ignored;
    // with `ci-shards: none` the run is the cross jobs and the dist job.
    let msg = format!("ci-cross: {DIST_SYSTEMS}\nci-dist:   Archives  \nci-shards: none");
    let p = plan(&msg, "ci/run").unwrap();
    assert_eq!(
        (p["dist"].as_str(), p["dist_run"].as_str()),
        ("archives", "")
    );
    assert_eq!(p["tests"], "0");
    // Without the line there is no dist job, and both outputs are empty.
    for msg in [
        format!("ci-cross: {DIST_SYSTEMS}\nci-shards: misc"),
        "ci-dist: none\nci-shards: misc".to_string(),
        "ci-dist:\nci-shards: misc".to_string(),
        "ci-shards: misc".to_string(),
    ] {
        let p = plan(&msg, "ci/run").unwrap();
        assert_eq!(
            (p["dist"].as_str(), p["dist_run"].as_str()),
            ("", ""),
            "{msg}"
        );
    }
}

#[test]
fn ci_dist_archives_without_a_product_names_the_missing_ones() {
    for (cross, missing) in [
        ("windows-mingw,windows-z3,macos-runtime", "linux"),
        ("linux,windows-z3,macos-runtime", "windows-mingw"),
        ("linux,windows-mingw,windows-z3", "macos-runtime"),
        // `macos` has no runtime, and `windows` is not the mingw form.
        ("linux,windows-mingw,windows-z3,macos", "macos-runtime"),
        ("linux,windows,windows-z3,macos-runtime", "windows-mingw"),
        // The windows product needs the status of z3 for Windows (R6c): the
        // three systems of R5c alone are refused.
        ("linux,windows-mingw,macos-runtime", "windows-z3"),
        ("windows-z3", "linux, windows-mingw, macos-runtime"),
        (
            "windows,macos",
            "linux, windows-mingw, windows-z3, macos-runtime",
        ),
    ] {
        let msg = format!("ci-cross: {cross}\nci-dist: archives\nci-shards: misc");
        let e = plan(&msg, "ci/run").unwrap_err();
        assert!(
            e.contains(&format!("missing: {missing} (or name an earlier run")),
            "{cross}: {e}"
        );
    }
    let e = plan("ci-dist: archives\nci-shards: misc", "ci/run").unwrap_err();
    assert!(
        e.contains("missing: linux, windows-mingw, windows-z3, macos-runtime"),
        "{e}"
    );
    assert!(
        e.contains("ci-dist: archives needs ci-cross to hold linux, windows-mingw, windows-z3, macos-runtime;"),
        "{e}"
    );
    // `all` is windows and macos: neither is a product.
    let e = plan("ci-cross: all\nci-dist: archives", "ci/run").unwrap_err();
    assert!(e.contains("ci-dist: archives needs ci-cross"), "{e}");
}

#[test]
fn ci_dist_from_a_run_gives_the_run_id_and_asks_nothing_of_ci_cross() {
    let p = plan("ci-dist: archives from 123\nci-shards: misc", "ci/run").unwrap();
    assert_eq!(p["dist"], "archives");
    assert_eq!(p["dist_run"], "123");
    assert_eq!(p["cross"], "");
    // 16 digits is the longest; the spacing of the line is free.
    let p = plan(
        "ci-dist: archives  from\t1234567890123456\nci-shards: none",
        "ci/run",
    )
    .unwrap();
    assert_eq!(p["dist_run"], "1234567890123456");
    assert_eq!(p["tests"], "0");
    // Beside a cross build of its own it is the same line.
    let p = plan(
        "ci-cross: linux\nci-dist: archives from 5\nci-shards: misc",
        "ci/run",
    )
    .unwrap();
    assert_eq!(
        (p["cross"].as_str(), p["dist_run"].as_str()),
        ("linux", "5")
    );
}

/// `ci-dist: archives from <run-id>` and `windows-z3` in `ci-cross` are refused
/// together (R6c, fix 1): the job z3-windows would check this run's artifact
/// while dist uses the products of the other run. Without `windows-z3` the line
/// is still accepted.
#[test]
fn ci_dist_from_a_run_is_refused_beside_windows_z3_in_ci_cross() {
    for cross in [
        "windows-z3",
        "linux,windows-z3",
        DIST_SYSTEMS,
        "windows-z3\nci-z3-windows: skip",
    ] {
        let msg = format!("ci-cross: {cross}\nci-dist: archives from 123\nci-shards: misc");
        let e = plan(&msg, "ci/run").unwrap_err();
        assert!(
            e.contains("ci-dist: archives from <run-id>") && e.contains("ci-cross: windows-z3"),
            "{cross}: {e}"
        );
    }
    // The cross systems that are not windows-z3 stay accepted.
    let p = plan(
        "ci-cross: linux,windows-mingw,macos-runtime\nci-dist: archives from 123\nci-shards: misc",
        "ci/run",
    )
    .unwrap();
    assert_eq!(
        (p["dist"].as_str(), p["dist_run"].as_str()),
        ("archives", "123")
    );
    // The products of this run (no `from`) still take windows-z3.
    let msg = format!("ci-cross: {DIST_SYSTEMS}\nci-dist: archives\nci-shards: misc");
    assert_eq!(plan(&msg, "ci/run").unwrap()["dist_run"], "");
    // The refusal is written in the planner's header and in ci.yml.
    let planner = read("scripts/ci-plan.py");
    assert!(planner.contains("must not hold `windows-z3`"));
    let ci = read(".github/workflows/ci.yml");
    assert!(ci.contains("must not hold `windows-z3`"));
}

/// The run id is read as a JavaScript number by download-artifact: 2^53 - 1 is the
/// largest that is exact, and 16 digits is not the limit.
#[test]
fn ci_dist_accepts_a_run_id_up_to_2_pow_53_minus_1_and_refuses_above() {
    let p = plan(
        "ci-dist: archives from 9007199254740991\nci-shards: misc",
        "ci/run",
    )
    .unwrap();
    assert_eq!(p["dist_run"], "9007199254740991");
    for bad in ["9007199254740992", "9999999999999999"] {
        let e = plan(
            &format!("ci-dist: archives from {bad}\nci-shards: misc"),
            "ci/run",
        )
        .unwrap_err();
        assert!(
            e.contains("ci-dist:") && e.contains("9007199254740991"),
            "{bad}: {e}"
        );
    }
}

#[test]
fn ci_dist_refuses_a_line_that_is_not_archives_or_archives_from_digits() {
    for bad in [
        "archives from 12a",
        "archives from",
        "archives from 123456789012345678901",
        // 17 digits (download-artifact reads the id as a JavaScript number), no id
        // of 0 or with a leading zero.
        "archives from 12345678901234567",
        "archives from 12345678901234567890",
        "archives from 0",
        "archives from 007",
        "archives from 0123",
        // The long s is not an `s` (the line is matched in ASCII).
        "archive\u{17f}",
        "archives from 1\u{17f}",
        "archives from -1",
        "archives from 1 2",
        "archives from +1",
        "archives from 0x1f",
        "archives from \u{ff11}\u{ff12}\u{ff13}",
        "archives from 1\u{a0}2",
        "archives 123",
        "archives from from 1",
        "from 123",
        "archive",
        "all",
        "1",
    ] {
        let e = plan(&format!("ci-dist: {bad}\nci-shards: misc"), "ci/run").unwrap_err();
        assert!(e.contains("ci-dist:"), "{bad:?}: {e}");
    }
}

#[test]
fn ci_dist_is_refused_with_bless_and_the_bench_kinds() {
    let bench = format!("ci-bench: {BENCH_SHA}");
    for (other, what) in [
        ("ci-mode: bless", "ci-mode: bless"),
        (bench.as_str(), "ci-bench"),
        ("ci-bootstrap-measure: 1", "ci-bootstrap-measure"),
        ("ci-dense-bench: 1", "ci-dense-bench"),
    ] {
        let msg = format!("ci-dist: archives from 123\n{other}");
        let e = plan(&msg, "ci/run").unwrap_err();
        assert!(
            e.contains(&format!("ci-dist cannot be combined with {what}")),
            "{other}: {e}"
        );
    }
    // The same kinds with a `0` or with nothing are no request.
    let p = plan(
        "ci-dist: archives from 123\nci-bench: none\nci-dense-bench: 0\nci-shards: misc",
        "ci/run",
    )
    .unwrap();
    assert_eq!(p["dist_run"], "123");
}

/// The dist job takes one of the jobs at a time, as the cross job and the
/// bench job do; beside `ci-cross` it starts after the cross jobs, so the two
/// are one job.
#[test]
fn ci_dist_counts_toward_the_job_budget() {
    let p = plan("ci-shards: misc", "ci/lane-x").unwrap();
    assert_eq!(p["parallel"], "3");
    let p = plan("ci-dist: archives from 123\nci-shards: misc", "ci/lane-x").unwrap();
    assert_eq!(p["parallel"], "2");
    let p = plan("ci-dist: archives from 123\nci-shards: misc", "ci/run").unwrap();
    assert_eq!(p["parallel"], "5");
    // Every shard still runs.
    let p = plan("ci-dist: archives from 123", "ci/lane-x").unwrap();
    assert_eq!(p["parallel"], "2");
    assert_eq!(matrix_names(&p["matrix"], "name").len(), 12);
    // An explicit ci-parallel is the commit's own choice.
    let p = plan(
        "ci-dist: archives from 123\nci-parallel: 3\nci-shards: misc",
        "ci/run",
    )
    .unwrap();
    assert_eq!(p["parallel"], "3");
    // Beside the cross jobs: the cross job's one job, not two.
    let msg = format!("ci-cross: {DIST_SYSTEMS}\nci-dist: archives\nci-shards: misc");
    assert_eq!(plan(&msg, "ci/run").unwrap()["parallel"], "5");
    // The dist job alone is a reason to run: `ci-shards: none` keeps the
    // total small, and the run has no test job.
    let p = plan("ci-dist: archives from 123\nci-shards: none", "ci/run").unwrap();
    assert_eq!((p["tests"].as_str(), p["early"].as_str()), ("0", "0"));
    // Nothing to do is still refused.
    let e = plan("ci-shards: none", "ci/run").unwrap_err();
    assert!(e.contains("ci-dist"), "{e}");
}

// ---- the text of ci.yml: the dist job ----

/// The jobs of ci.yml as (name, lines without the comment lines).
fn ci_jobs(ci: &str) -> Vec<(String, Vec<String>)> {
    let mut jobs: Vec<(String, Vec<String>)> = Vec::new();
    let mut in_jobs = false;
    for line in ci.lines() {
        if line == "jobs:" {
            in_jobs = true;
            continue;
        }
        if !in_jobs || line.trim_start().starts_with('#') {
            continue;
        }
        let is_key = line.starts_with("  ") && !line.starts_with("   ") && line.ends_with(':');
        if is_key {
            jobs.push((line.trim().trim_end_matches(':').to_string(), Vec::new()));
        } else if let Some(last) = jobs.last_mut() {
            last.1.push(line.to_string());
        }
    }
    jobs
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// The trimmed lines below `header` (an exact line), down to the first line
/// that is not indented deeper than it.
fn block_under(lines: &[String], header: &str) -> Vec<String> {
    let at = lines
        .iter()
        .position(|l| l == header)
        .unwrap_or_else(|| panic!("no line {header:?}"));
    let base = indent_of(header);
    lines[at + 1..]
        .iter()
        .take_while(|l| l.trim().is_empty() || indent_of(l) > base)
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.trim().to_string())
        .collect()
}

fn dist_job_lines() -> Vec<String> {
    let ci = read(".github/workflows/ci.yml");
    let jobs = ci_jobs(&ci);
    let dist = jobs
        .iter()
        .find(|(n, _)| n == "dist")
        .unwrap_or_else(|| panic!("no job `dist` in ci.yml"));
    dist.1.clone()
}

fn position_of(lines: &[String], needle: &str) -> usize {
    lines
        .iter()
        .position(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("no line with {needle:?}"))
}

/// The permissions of the dist job are exactly `contents: read` and
/// `actions: read`; no other job, and not the top level, has `actions:`;
/// nothing writes; the job has no secret.
#[test]
fn the_dist_job_reads_actions_and_nothing_else_does() {
    let ci = read(".github/workflows/ci.yml");
    let jobs = ci_jobs(&ci);
    let dist = dist_job_lines();
    assert_eq!(
        block_under(&dist, "    permissions:"),
        ["contents: read", "actions: read"]
    );
    for (name, lines) in &jobs {
        if name != "dist" {
            assert!(
                !lines.iter().any(|l| l.trim_start().starts_with("actions:")),
                "job {name} has `actions:`"
            );
        }
        assert!(
            !lines
                .iter()
                .any(|l| l.contains(": write") || l.contains("write-all")),
            "job {name} writes"
        );
    }
    // Only `dist` has a `permissions` key at all (a `read-all` or a flow mapping
    // such as `permissions: { actions: read }` in another job would give it more
    // than the top level), no line of the file says `read-all` or `write-all`, and
    // no `permissions:` is followed by a flow mapping on its line.
    for (name, lines) in &jobs {
        let has = lines
            .iter()
            .any(|l| l.trim_start().starts_with("permissions"));
        assert_eq!(has, name == "dist", "job {name}: permissions");
    }
    for l in ci.lines().filter(|l| !l.trim_start().starts_with('#')) {
        assert!(
            !l.contains("read-all") && !l.contains("write-all"),
            "a blanket permission: {l}"
        );
        if let Some(rest) = l.trim_start().strip_prefix("permissions:") {
            let rest = rest.trim();
            assert!(
                rest.is_empty() || rest.starts_with('#'),
                "`permissions:` with a value on its line (a flow mapping?): {l}"
            );
        }
    }
    let top: Vec<&str> = ci
        .split("\njobs:\n")
        .next()
        .unwrap()
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .collect();
    assert!(!top.iter().any(|l| l.trim_start().starts_with("actions:")));
    let at = top.iter().position(|l| *l == "permissions:").unwrap();
    assert_eq!(top[at + 1], "  contents: read");
    assert!(top.get(at + 2).is_none_or(|l| !l.starts_with(' ')));
    // No secret, no registry, no credential left in the checkout.
    let text = dist.join("\n");
    assert!(!text.contains("secrets."), "a secret");
    assert!(!text.contains("docker push") && !text.contains("docker login"));
    assert!(text.contains("persist-credentials: false"));
    let checkout = position_of(&dist, "actions/checkout@");
    assert!(
        dist[checkout + 1].trim() == "with:"
            && dist[checkout + 2].trim() == "persist-credentials: false"
    );
}

/// What runs the job, and how long it may take.
#[test]
fn the_dist_job_runs_after_the_cross_job_or_from_a_run_and_is_bounded() {
    let dist = dist_job_lines();
    assert!(dist.iter().any(|l| l == "    needs: [plan, cross]"));
    assert!(dist.iter().any(|l| l == "    runs-on: ubuntu-24.04"));
    let timeout: u32 = dist
        .iter()
        .find_map(|l| l.trim().strip_prefix("timeout-minutes: "))
        .expect("a timeout")
        .parse()
        .expect("a number of minutes");
    assert!((1..=90).contains(&timeout), "{timeout}");
    let cond = dist
        .iter()
        .find_map(|l| l.trim().strip_prefix("if: "))
        .expect("an if");
    assert!(cond.contains("needs.plan.outputs.dist != ''"), "{cond}");
    assert!(cond.contains("needs.plan.outputs.dist_run != ''"), "{cond}");
    assert!(cond.contains("needs.cross.result == 'success'"), "{cond}");
    assert!(cond.contains("!cancelled()"), "{cond}");
    // The plan passes both outputs on.
    let ci = read(".github/workflows/ci.yml");
    assert!(ci.contains("      dist: ${{ steps.plan.outputs.dist }}\n"));
    assert!(ci.contains("      dist_run: ${{ steps.plan.outputs.dist_run }}\n"));
}

/// D6: the check of the run is before any download, and it tests the
/// repository, the status and the conclusion; the three artifacts are the
/// ones of the products; the run id and the token reach the download.
#[test]
fn the_dist_job_checks_the_run_before_it_downloads_anything() {
    let dist = dist_job_lines();
    let check = position_of(&dist, "- name: Check the earlier run");
    let first_download = position_of(&dist, "actions/download-artifact@");
    assert!(check < first_download);
    let next_step = dist[check + 1..]
        .iter()
        .position(|l| l.starts_with("      - "))
        .map(|i| check + 1 + i)
        .unwrap();
    assert!(next_step <= first_download);
    let step = dist[check..next_step].join("\n");
    assert!(step.contains("if: ${{ needs.plan.outputs.dist_run != '' }}"));
    assert!(step.contains("GH_TOKEN: ${{ github.token }}"));
    assert!(step.contains("gh api \"repos/$GITHUB_REPOSITORY/actions/runs/$DIST_RUN\""));
    for field in [
        ".repository.full_name",
        ".head_repository.full_name",
        ".status",
        ".conclusion",
        ".head_sha",
        ".head_branch",
        ".workflow_id",
        ".event",
    ] {
        assert!(step.contains(field), "{field}");
    }
    // Both workflow ids are read with `gh api` (the earlier run's and this run's),
    // compared, and the event must be a push; both ids are printed.
    assert!(
        step.contains("gh api \"repos/$GITHUB_REPOSITORY/actions/runs/$GITHUB_RUN_ID\" --jq '.workflow_id | tostring'")
    );
    assert!(step.contains("\"$workflow\" != \"$this_workflow\""));
    assert!(step.contains("\"$event\" != push"));
    assert!(step.contains("workflow $workflow (this run: $this_workflow), event $event"));
    // The run id: 1 to 16 digits, no leading zero.
    assert!(step.contains("^[1-9][0-9]{0,15}$"));
    // ... and at most 2^53 - 1, compared after the pattern.
    assert!(step.contains("[ \"$DIST_RUN\" -gt 9007199254740991 ]"));
    assert!(step.find("^[1-9][0-9]{0,15}$").unwrap() < step.find("-gt 9007199254740991").unwrap());
    assert!(!step.contains("20 digits"));
    assert!(step.contains("\"$repo\" != \"$GITHUB_REPOSITORY\""));
    assert!(step.contains("\"$status\" != completed"));
    assert!(step.contains("\"$conclusion\" != success"));
    assert!(step.contains("head sha $sha, head branch $branch"));
    // No step before the check downloads or builds anything.
    for l in &dist[..check] {
        assert!(
            !l.contains("download-artifact") && !l.contains("dist-products"),
            "{l}"
        );
    }
    // The four artifacts (cross-windows-z3 since R6c, into cross/windows-z3,
    // where dist-products.sh --from looks), each with the run id and the
    // token.
    let text = dist.join("\n");
    assert_eq!(text.matches("actions/download-artifact@").count(), 4);
    for name in [
        "cross-linux",
        "cross-windows-mingw",
        "cross-windows-z3",
        "cross-macos",
    ] {
        let at = position_of(&dist, &format!("name: {name}"));
        assert_eq!(dist[at - 1].trim(), "with:", "{name}");
        let tail = dist[at..at + 4].join("\n");
        assert!(
            tail.contains("run-id: ${{ needs.plan.outputs.dist_run || github.run_id }}"),
            "{name}"
        );
        assert!(tail.contains("github-token: ${{ github.token }}"), "{name}");
    }
}

/// `--allow-commit-mismatch` is only ever given to an earlier run's
/// products: every line of ci.yml (comments apart) that holds it also tests
/// `DIST_RUN`, and the call of dist-products.sh has it only through `flags`.
#[test]
fn the_commit_mismatch_is_allowed_only_for_the_products_of_an_earlier_run() {
    let ci = read(".github/workflows/ci.yml");
    let lines: Vec<&str> = ci
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter(|l| l.contains("--allow-commit-mismatch"))
        .collect();
    assert!(!lines.is_empty());
    for l in &lines {
        assert!(l.contains("if [ -n \"$DIST_RUN\" ]; then"), "{l}");
    }
    let dist = dist_job_lines();
    let call = dist
        .iter()
        .find(|l| l.contains("scripts/dist-products.sh"))
        .unwrap();
    assert!(
        call.contains("--os all --from \"$RUNNER_TEMP/cross\" --out \"$RUNNER_TEMP/products\"")
    );
    assert!(call.contains("${flags[@]+\"${flags[@]}\"}"));
    assert!(!call.contains("--allow-commit-mismatch"));
    // The log says so.
    assert!(lines[0].contains("echo \"the products are those of run $DIST_RUN"));
}

/// Every action of ci.yml is pinned by a 40-digit SHA, and the dist job's are
/// the ones the other jobs pin (one SHA per action, which
/// check-release-workflow.py also needs).
#[test]
fn the_actions_of_ci_yml_are_pinned_by_sha_and_the_dist_job_uses_the_same_ones() {
    let ci = read(".github/workflows/ci.yml");
    let mut pins: HashMap<String, Vec<String>> = HashMap::new();
    for l in ci.lines().filter(|l| !l.trim_start().starts_with('#')) {
        let Some(rest) = l
            .trim_start()
            .trim_start_matches("- ")
            .strip_prefix("uses: ")
        else {
            continue;
        };
        let (action, sha) = rest
            .split_whitespace()
            .next()
            .unwrap()
            .split_once('@')
            .unwrap_or_else(|| panic!("not pinned: {l}"));
        assert!(
            sha.len() == 40
                && sha
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
            "not a SHA: {l}"
        );
        let v = pins.entry(action.to_string()).or_default();
        if !v.contains(&sha.to_string()) {
            v.push(sha.to_string());
        }
    }
    for (action, shas) in &pins {
        assert_eq!(shas.len(), 1, "{action} is pinned twice: {shas:?}");
    }
    let dist = dist_job_lines();
    for l in &dist {
        if let Some(rest) = l
            .trim_start()
            .trim_start_matches("- ")
            .strip_prefix("uses: ")
        {
            let (action, _) = rest
                .split_whitespace()
                .next()
                .unwrap()
                .split_once('@')
                .unwrap();
            assert!(pins.contains_key(action), "{action}");
        }
    }
    for action in [
        "actions/checkout",
        "actions/download-artifact",
        "actions/cache/restore",
        "actions/cache/save",
        "actions/upload-artifact",
    ] {
        assert!(
            dist.iter().any(|l| l.contains(&format!("uses: {action}@"))),
            "{action}"
        );
    }
}

/// The steps of the job, in its design: the archive step runs in the image of
/// docker/Dockerfile.dist-tools with the version of crates/cirka and HEAD's
/// commit time; the scan runs on the three archives; the outputs are the ones
/// of the design.
#[test]
fn the_dist_job_builds_the_archives_in_the_tools_image_and_scans_them() {
    let dist = dist_job_lines();
    let text = dist.join("\n");
    let at = |needle: &str| position_of(&dist, needle);
    // The order.
    let order = [
        "- name: Check the earlier run",
        "actions/download-artifact@",
        "- name: Version and commit time",
        "- name: Install the pinned Rust toolchain",
        "- name: Arrange the products",
        "- name: Build the tools image",
        "actions/cache/restore@",
        "- name: Build the archives",
        "actions/cache/save@",
        "name: dist-archives",
        "name: dist-external",
        "- name: Compare the external list",
        "- name: Scan the archives",
        "- name: Summary",
        "name: dist-logs",
    ];
    let mut last = 0;
    for n in order {
        let i = at(n);
        assert!(i >= last, "{n}");
        last = i;
    }
    // The version of crates/cirka/Cargo.toml, HEAD's commit time.
    assert!(text.contains("crates/cirka/Cargo.toml"));
    assert!(text.contains("git log -1 --format=%ct HEAD"));
    // The image: built here, from the file, pushed nowhere.
    assert!(text.contains(
        "docker build --progress=plain -f docker/Dockerfile.dist-tools -t cirka-dist-tools docker"
    ));
    assert!(text.contains("python3 --version && llvm-lipo --version"));
    // The archive step.
    assert!(text.contains("scripts/dist-archive.sh --products /products --version \"$VERSION\" --out /out --cache /cache --epoch \"$EPOCH\""));
    assert!(text.contains("-v \"$PWD:/work:ro\" -v \"$RUNNER_TEMP/products:/products:ro\""));
    // The external list of the scan (FEAT-0347 R7b1): written by the archive step
    // into $RUNNER_TEMP/dist-external (mounted at /dist-external) and uploaded as
    // dist-external, with the same pinned upload-artifact as the other steps.
    assert!(text.contains("--external-out /dist-external/external.files.sha256"));
    assert!(text.contains("-v \"$RUNNER_TEMP/dist-external:/dist-external\""));
    assert!(text.contains("\"$RUNNER_TEMP/archives\" \"$RUNNER_TEMP/dist-external\""));
    // The upload has an `if:` (R7b2) between its `uses:` and its `with:`.
    let external =
        dist[at("name: dist-external") - 3..at("- name: Compare the external list")].join("\n");
    assert!(
        external.contains("uses: actions/upload-artifact@b7c566a772e6b6bfb58ed0dc250532a479d7789f"),
        "{external}"
    );
    assert!(
        external.contains("path: ${{ runner.temp }}/dist-external"),
        "{external}"
    );
    assert!(external.contains("retention-days: 7"), "{external}");
    assert!(external.contains("if-no-files-found: error"), "{external}");
    assert!(text.contains("VERSION: ${{ steps.ver.outputs.version }}"));
    assert!(text.contains("EPOCH: ${{ steps.ver.outputs.epoch }}"));
    // The cache of the pinned downloads, keyed by the pins file. v2: the early run
    // saved a v1 cache with llvm-mingw only, and the key is immutable; the comment
    // at the key says when to bump it.
    assert_eq!(
        text.matches("key: dist-pins-v2-${{ hashFiles('dist/pins.toml') }}")
            .count(),
        2
    );
    assert!(!text.contains("dist-pins-v1-"));
    // `text` has no comments (`ci_jobs` drops them): the comment is looked for in
    // the file, above the first key.
    let ci = read(".github/workflows/ci.yml");
    let bump = ci
        .find("Bump the version in the key")
        .expect("the comment at the key of the pinned files");
    let key = ci
        .find("key: dist-pins-v2-")
        .expect("the key of the pinned files");
    assert!(bump < key, "the comment comes before the key");
    // The outputs: archives, logs, 7 days; a summary even when a step failed.
    let up = dist[at("name: dist-archives")..].join("\n");
    assert!(up.contains("path: ${{ runner.temp }}/archives"));
    assert!(up.contains("retention-days: 7"));
    let logs = dist[at("name: dist-logs") - 2..].join("\n");
    assert!(logs.contains("if: always()"));
    assert!(logs.contains("retention-days: 7"));
    let summary = dist[at("- name: Summary")..at("name: dist-logs") - 2].join("\n");
    assert!(summary.contains("if: always()"));
    assert!(summary.contains("GITHUB_STEP_SUMMARY"));
    // The kinds and the verdict come from the script's summary file; the head branch
    // is not in a fence (the log keeps it as it is, the summary the cleaned facts).
    assert!(summary.contains("scan-summary.txt"));
    assert!(summary.contains("run-facts.txt"));
    assert!(!summary.contains("run-check.log"));
    let mut fenced = false;
    for l in summary.lines() {
        if l.trim() == "echo '```'" {
            fenced = !fenced;
        }
        if l.contains("run-facts.txt") && !l.trim_start().starts_with('#') {
            assert!(!fenced, "the head branch is inside a code fence: {l}");
        }
    }
    assert!(!fenced, "a code fence is left open");
    let check =
        dist[at("- name: Check the earlier run")..at("actions/download-artifact@")].join("\n");
    assert!(check.contains("tr -c 'A-Za-z0-9._/-' '?'"));
    // The cache is saved even when the build failed, and a failed save is a failure.
    let save = dist[at("actions/cache/save@") - 2..at("name: dist-archives") - 1].join("\n");
    assert!(
        save.contains(
            "if: ${{ !cancelled() && steps.pins.outcome == 'success' && steps.pins.outputs.cache-hit != 'true' }}"
        ),
        "{save}"
    );
    assert!(!save.contains("continue-on-error"));
    assert!(
        !text
            .lines()
            .any(|l| !l.trim_start().starts_with('#') && l.contains("continue-on-error")),
        "continue-on-error"
    );
    // The scan: one call of the script, which scans the three archives (its own tests
    // are in tests/dist.rs); the step has no loop and no exit status of its own.
    let scan = dist[at("- name: Scan the archives")..at("- name: Summary")].join("\n");
    // Strict (FEAT-0347 R7b2): no option, so a finding fails the job.
    assert!(scan.contains(
        "run: |\n          scripts/dist-scan-archives.sh \"$RUNNER_TEMP/archives\" \"$RUNNER_TEMP/dist-logs\" \"$VERSION\""
    ));
    assert!(!scan.contains("--allow"), "{scan}");
    assert!(!scan.contains("for kind"), "the loop is in the script");
    assert!(!scan.contains("dist-scan.py"));
    assert!(scan.contains("VERSION: ${{ steps.ver.outputs.version }}"));
}

/// FEAT-0347 R7b2: after the archives step (and after the upload of the list
/// that it generated), a step compares dist/external.files.sha256 with that
/// list byte for byte; on a difference it prints the diff and an error that
/// says what to do, and fails. The scan still runs whenever the archives step
/// succeeded, whatever the comparison gave, and the generated list is uploaded
/// whatever the comparison gave.
#[test]
fn the_dist_job_compares_the_generated_external_list_and_scans_after_either_result() {
    let dist = dist_job_lines();
    let at = |needle: &str| position_of(&dist, needle);
    let archives = at("- name: Build the archives");
    let upload = at("name: dist-external") - 3;
    let compare = at("- name: Compare the external list");
    let scan = at("- name: Scan the archives");
    let summary = at("- name: Summary");
    assert!(
        archives < upload,
        "the upload comes before the archives step"
    );
    assert!(upload < compare, "the comparison comes before the upload");
    assert!(compare < scan, "the scan comes before the comparison");
    assert!(scan < summary);
    // The archives step has the id that the scan's condition reads.
    assert_eq!(dist[archives + 1].trim(), "id: archives");
    assert_eq!(
        dist.iter().filter(|l| l.trim() == "id: archives").count(),
        1
    );
    // The comparison: the committed list and the generated one, byte for byte;
    // the diff, then the error, then the failure.
    let step = dist[compare..scan].join("\n");
    for want in [
        "set -euo pipefail",
        "generated=\"$RUNNER_TEMP/dist-external/external.files.sha256\"",
        "if cmp -s dist/external.files.sha256 \"$generated\"; then",
        "diff -u dist/external.files.sha256 \"$generated\"",
        "echo \"::error title=external list::",
        "check the artifact dist-external of this run, then copy its external.files.sha256 into dist/",
        "exit 1",
    ] {
        assert!(step.contains(want), "the step lacks {want:?}:\n{step}");
    }
    let pos = |needle: &str| step.find(needle).unwrap_or_else(|| panic!("no {needle:?}"));
    assert!(pos("if cmp -s") < pos("diff -u"));
    assert!(pos("diff -u") < pos("::error"));
    assert!(pos("::error") < pos("exit 1"));
    // It runs when the steps before it succeeded, and it may not fail quietly.
    assert!(!step.contains("if: "), "{step}");
    assert!(!step.contains("continue-on-error"), "{step}");
    // The scan: whenever the archives step succeeded, whatever the comparison gave.
    let scan_step = dist[scan..summary].join("\n");
    assert!(
        scan_step
            .contains("        if: ${{ !cancelled() && steps.archives.outcome == 'success' }}\n"),
        "{scan_step}"
    );
    // The upload of the generated list: whatever the comparison gave.
    let up = dist[upload..compare].join("\n");
    assert!(
        up.starts_with("      - uses: actions/upload-artifact@"),
        "{up}"
    );
    assert!(up.contains("        if: ${{ !cancelled() }}\n"), "{up}");
    assert!(up.contains("if-no-files-found: error"), "{up}");
    // The summary says what the comparison gave.
    let sum = dist[summary..].join("\n");
    assert!(sum.contains("dist-logs/external-compare.txt"), "{sum}");
}

/// dist-products.sh runs `rustc` and `cargo` of the toolchain that
/// rust-toolchain.toml pins (the Rust texts, the registry guard; 23 section
/// 8.4): the job installs it before the step that arranges the products, by
/// the channel that it reads from the file, and a failure of the install stops
/// the job.
#[test]
fn the_dist_job_installs_the_pinned_rust_toolchain_before_it_arranges_the_products() {
    let dist = dist_job_lines();
    let install = position_of(&dist, "- name: Install the pinned Rust toolchain");
    let arrange = position_of(&dist, "- name: Arrange the products");
    assert!(install < arrange, "the install comes after the products");
    let step = dist[install..arrange].join("\n");
    // The channel is read from the file with tomllib, not written out.
    for want in [
        "import tomllib",
        "open(\"rust-toolchain.toml\", \"rb\")",
        "tomllib.load(f)[\"toolchain\"][\"channel\"]",
        "set -euo pipefail",
        "rustup toolchain install \"$channel\" --profile minimal",
    ] {
        assert!(step.contains(want), "the step lacks {want:?}:\n{step}");
    }
    let run = |needle: &str| step.find(needle).unwrap_or_else(|| panic!("no {needle:?}"));
    assert!(run("tomllib.load") < run("rustup toolchain install"));
    assert!(run("rustup toolchain install") < run("rustc --version"));
    assert!(
        !step.contains(&pinned_channel()),
        "the channel is typed in the step"
    );
    // Nothing in the step is a version number (N.N.N).
    for w in step.split(|c: char| !(c.is_ascii_digit() || c == '.')) {
        assert!(w.split('.').filter(|p| !p.is_empty()).count() < 2, "{w}");
    }
    // The step always runs and is never allowed to fail (the file, not the
    // trimmed lines of the job, is looked at: the comments are there too).
    assert!(!step.contains("if:") && !step.contains("continue-on-error"));
    let ci = read(".github/workflows/ci.yml");
    let from = ci
        .find("- name: Install the pinned Rust toolchain")
        .expect("the step");
    let to = from
        + ci[from..]
            .find("- name: Arrange the products")
            .expect("the next step");
    assert!(!ci[from..to].contains("continue-on-error"));
    assert!(!ci[from..to].contains("|| true"));
    // The products script reads the channel with the same tomllib line, not
    // with sed (which reads `'1.99.1'` and a comment after the value wrongly).
    let script = read("scripts/dist-products.sh");
    assert!(script.contains("tomllib.load(f)[\"toolchain\"][\"channel\"]"));
    assert!(script.contains("open(\"rust-toolchain.toml\", \"rb\")"));
    assert!(!script.contains("sed -n 's/^channel"));
    // The release workflow does not call the products script yet (its
    // `products` job is a stub that R8 wires): when it does, it needs the
    // same step.
    let release = read(".github/workflows/release.yml");
    let has = |needle: &str| release.lines().any(|l| l.contains(needle));
    assert!(
        !has("dist-products.sh") || has("rustup toolchain install \"$channel\" --profile minimal"),
        "release.yml runs dist-products.sh without installing the pinned toolchain"
    );
}

/// The script that the step calls reads the lists of the repository, names the three
/// archives and scans each kind with dist-scan.py (tests/dist.rs runs it).
#[test]
fn the_scan_script_of_the_dist_job_names_the_archives_the_lists_and_the_scan() {
    let sh = read("scripts/dist-scan-archives.sh");
    for archive in ["linux-x86_64", "windows-x86_64", "macos-universal"] {
        assert!(sh.contains(&format!("suffix={archive}")), "{archive}");
    }
    for list in [
        "manifest.txt",
        "external.files.sha256",
        "licences.txt",
        "open-sdk.files.sha256",
        "open-sdk.symlinks",
    ] {
        assert!(sh.contains(list), "{list}");
    }
    assert!(sh.contains("python3 -I -B \"$scan_py\" --tree \"$tree\" --kind \"$kind\""));
    assert!(sh.contains("scan_py=\"${DIST_SCAN_PY_FOR_TESTS:-$here/dist-scan.py}\""));
    // No -e: a finding in one kind must not end the script before the others are
    // scanned.
    assert!(sh.contains("\nset -uo pipefail\n"));
    assert!(!sh.contains("set -e") && !sh.contains("set -euo"));
}

/// check-release-workflow.py reads two things of ci.yml: the SHA that each
/// `uses: <action>@<sha>` line names (release.yml's actions must be at those
/// SHAs, and ci.yml must use each of them at one), and nothing of the jobs.
/// The dist job adds uses lines at the same SHAs, so the real pair still
/// passes.
#[test]
fn the_release_workflow_checker_still_passes_with_the_dist_job() {
    let r = Command::new("python3")
        .arg("-I")
        .arg("-B")
        .arg(root().join("scripts/check-release-workflow.py"))
        .arg(root().join(".github/workflows/release.yml"))
        .arg("--ci")
        .arg(root().join(".github/workflows/ci.yml"))
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "{}{}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
}

/// The control line is described at the head of the plan and of the
/// workflow.
#[test]
fn the_ci_dist_line_is_described_in_the_plan_and_the_workflow() {
    let planner = read("scripts/ci-plan.py");
    assert!(planner.contains("    ci-dist: archives        also build the three archives"));
    assert!(planner.contains("    ci-dist: archives from <run-id>"));
    assert!(planner.contains("`dist` (\"archives\" or empty), `dist_run`"));
    assert!(planner.contains(
        "DIST_PRODUCTS = (\"linux\", \"windows-mingw\", \"windows-z3\", \"macos-runtime\")"
    ));
    let ci = read(".github/workflows/ci.yml");
    assert!(ci.contains("#   ci-dist: archives from <run-id>"));
    let testing = read("docs/design/10-testing.md");
    assert!(testing.contains("`ci-dist`"));
}

// ---- docker/Dockerfile.dist-tools ----

/// The image reference of the first `FROM` of a Dockerfile.
fn from_reference(text: &str) -> String {
    let froms: Vec<&str> = text.lines().filter(|l| l.starts_with("FROM ")).collect();
    assert_eq!(froms.len(), 1, "one FROM: {froms:?}");
    froms[0].split_whitespace().nth(1).unwrap().to_string()
}

/// The non-comment lines of a Dockerfile, with the line continuations joined
/// and the runs of white space made one space.
fn docker_instructions(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for l in text.lines() {
        if l.trim_start().starts_with('#') && cur.is_empty() {
            continue;
        }
        let t = l.trim();
        if let Some(head) = t.strip_suffix('\\') {
            cur.push_str(head);
            cur.push(' ');
        } else {
            cur.push_str(t);
            if !cur.trim().is_empty() {
                out.push(cur.split_whitespace().collect::<Vec<_>>().join(" "));
            }
            cur.clear();
        }
    }
    out
}

#[test]
fn the_dist_tools_image_has_the_base_and_the_llvm_of_the_main_dockerfile() {
    let main = read("Dockerfile");
    let tools = read("docker/Dockerfile.dist-tools");
    // The same base reference (the main Dockerfile names no digest today; if
    // it gets one, this file gets the same).
    assert_eq!(from_reference(&tools), from_reference(&main));
    assert!(from_reference(&tools).starts_with("ubuntu:24.04"));
    // LLVM 23 from apt.llvm.org, with the main Dockerfile's key handling and
    // source line.
    let m = docker_instructions(&main).join("\n");
    let t = docker_instructions(&tools).join("\n");
    assert!(t.contains("ARG LLVM_VERSION=23"));
    assert!(m.contains("ARG LLVM_VERSION=23"));
    for piece in [
        "install -d -m 0755 /etc/apt/keyrings",
        "curl -fsSL https://apt.llvm.org/llvm-snapshot.gpg.key -o /etc/apt/keyrings/apt.llvm.org.asc",
        "echo \"deb [signed-by=/etc/apt/keyrings/apt.llvm.org.asc] https://apt.llvm.org/noble/ llvm-toolchain-noble-${LLVM_VERSION} main\" > /etc/apt/sources.list.d/apt.llvm.org.list",
        "ENV PATH=/usr/lib/llvm-${LLVM_VERSION}/bin:$PATH",
    ] {
        assert!(m.contains(piece), "the main Dockerfile lost {piece}");
        assert!(t.contains(piece), "{piece}");
    }
    // Only what the archive step needs: python3, xz-utils, ca-certificates
    // (and curl for the key, removed again), llvm-23 alone; no compiler.
    assert!(t.contains("ca-certificates curl python3 xz-utils"));
    assert!(t.contains("llvm-${LLVM_VERSION} && apt-get purge -y --auto-remove curl"));
    for not in [
        "clang",
        "lld",
        "libclang",
        "-dev",
        "build-essential",
        "git ",
        "COPY ",
        "ADD ",
        "USER ",
        "ENTRYPOINT",
    ] {
        assert!(!t.contains(not), "{not}");
    }
    // The versions are printed.
    assert!(t.contains("RUN python3 --version && llvm-lipo --version"));
}

// ---- scripts/dist-products.sh (FEAT-0347, R4) ----

/// The names of the directories that `lib_roots()` of the driver returns (the
/// script reads them from the source of that function).
fn lib_root_names() -> Vec<String> {
    let mut v: Vec<String> = cirka::lib_roots()
        .iter()
        .map(|p| p.file_name().unwrap().to_str().unwrap().to_string())
        .collect();
    v.sort();
    v
}

/// The standard library of the checkout and the C header, relative to
/// `products/<os>/`: every file of each root under `lib/cirkalang/` of this
/// checkout (the CI checkout is a fresh clone: all of them are tracked).
fn library_product_files() -> Vec<String> {
    let mut v = vec!["lib/cirka/include/cirka_lib.h".to_string()];
    for name in lib_root_names() {
        for f in files_under(&root().join("lib/cirkalang").join(&name)) {
            v.push(format!("lib/cirkalang/{name}/{f}"));
        }
    }
    v
}

/// The files of each product, relative to `products/<os>/` (23 section 8.2).
fn product_files(os: &str) -> Vec<String> {
    let rt = |triple: &str, flavours: &[&str], lib: &str| -> Vec<String> {
        flavours
            .iter()
            .map(|f| format!("lib/cirka/rt/{triple}/{f}{lib}"))
            .collect()
    };
    let mut v = match os {
        "linux" => {
            let mut v = vec!["bin/cirka".to_string()];
            v.extend(rt(
                "x86_64-unknown-linux-gnu",
                &["", "debug/", "pic/", "pic-debug/"],
                "libcirka_rt.a",
            ));
            v
        }
        "windows" => {
            let mut v = vec!["bin/cirka.exe".to_string()];
            v.extend(rt(
                "x86_64-pc-windows-msvc",
                &["", "debug/"],
                "cirka_rt.lib",
            ));
            v
        }
        "macos" => {
            let mut v = vec!["bin/cirka".to_string()];
            for t in ["aarch64-apple-darwin", "x86_64-apple-darwin"] {
                v.extend(rt(t, &["", "debug/"], "libcirka_rt.a"));
            }
            v
        }
        _ => unreachable!(),
    };
    v.extend(library_product_files());
    v.extend(RUST_TEXTS.iter().map(|t| format!("{RUST_TEXT_DIR}{t}")));
    v.sort();
    v
}

/// Where each product holds the Rust texts (23 section 8.4), and their names
/// below the toolchain's `share/doc/rust/`: the script copies them from the
/// toolchain, not from the outputs of `build-cross.sh`.
const RUST_TEXT_DIR: &str = "share/licenses/rust/";
const RUST_TEXTS: [&str; 3] = [
    "COPYRIGHT-library.html",
    "licenses/Apache-2.0.txt",
    "licenses/MIT.txt",
];

/// The path, relative to the output directory of `build-cross.sh`, of the
/// file that becomes the product file `f` (relative to `products/<os>/`) of
/// the system `sys` (`linux`, `windows-mingw` or `macos`).
fn cross_source(sys: &str, f: &str) -> String {
    let rel = match (sys, f) {
        ("linux", _) => f.to_string(),
        ("windows-mingw", "bin/cirka.exe") => "cirka.exe".to_string(),
        ("macos", "bin/cirka") => "cirka".to_string(),
        _ => f.replace("lib/cirka/rt/", "rt/"),
    };
    format!("{sys}/{rel}")
}

/// The three systems and the OS each one is the product of.
const CROSS_SYSTEMS: [(&str, &str); 3] = [
    ("linux", "linux"),
    ("windows-mingw", "windows"),
    ("macos", "macos"),
];

/// The outputs of `build-cross.sh` for the three systems, with what the
/// products must leave out (achc, the test binaries, the maps, SDL3 and
/// MoltenVK), and the runtimes. Each file holds its own path; each system's
/// `commit.txt` holds `commit` (the short commit the build says it is of).
/// (The standard library and the header are not in them: the script takes
/// those from its checkout.) z3 for Windows (R6c) is `windows-z3/` with
/// z3-build.txt `skipped` and its commit.txt, so that the windows product is
/// [`product_files`] (`fake_windows_z3` makes another status).
fn fake_cross_outputs(root: &Path, commit: &str) {
    let mut files: Vec<String> = Vec::new();
    for (sys, os) in CROSS_SYSTEMS {
        for f in product_files(os) {
            if f.starts_with("lib/cirkalang/")
                || f.starts_with("lib/cirka/include/")
                || f.starts_with(RUST_TEXT_DIR)
            {
                continue;
            }
            files.push(cross_source(sys, &f));
        }
    }
    files.extend(
        [
            "windows-mingw/achc.exe",
            "windows-mingw/tests-win/manifest.tsv",
            "windows-mingw/maps/cirka.map",
            "macos/achc",
            "macos/sdl3/libSDL3.dylib",
            "macos/moltenvk/LICENSE",
        ]
        .map(String::from),
    );
    for rel in files {
        let path = root.join(&rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, format!("{rel}\n")).unwrap();
    }
    for (sys, _) in CROSS_SYSTEMS {
        std::fs::write(root.join(sys).join("commit.txt"), format!("{commit}\n")).unwrap();
    }
    fake_windows_z3(root, "skipped\n");
    std::fs::write(root.join("windows-z3/commit.txt"), format!("{commit}\n")).unwrap();
}

/// The files of z3 for Windows in a product (R6c), relative to
/// `products/windows/`, and the file of `windows-z3/` each comes from.
const Z3_PRODUCT_FILES: [(&str, &str); 3] = [
    ("libexec/z3.exe", "windows-z3/z3.exe"),
    ("share/licenses/z3/LICENSE.txt", "windows-z3/LICENSE.txt"),
    ("share/licenses/z3/PATCHES.txt", "windows-z3/z3-patches.txt"),
];

/// `windows-z3/` of the outputs under `root` as `build-cross.sh windows-z3`
/// leaves it for the z3-build.txt `status` (its text as it is): z3.exe,
/// LICENSE.txt and z3-patches.txt (each holding its own path) only when the
/// first line is `built`; its commit.txt is left as it is.
fn fake_windows_z3(root: &Path, status: &str) {
    let d = root.join("windows-z3");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("z3-build.txt"), status).unwrap();
    for (_, src) in Z3_PRODUCT_FILES {
        let path = root.join(src);
        if status.lines().next() == Some("built") {
            std::fs::write(&path, format!("{src}\n")).unwrap();
        } else {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// [`product_files`] of windows with the files of z3 for Windows.
fn windows_product_files_with_z3() -> Vec<String> {
    let mut v = product_files("windows");
    v.extend(Z3_PRODUCT_FILES.iter().map(|(f, _)| f.to_string()));
    v.sort();
    v
}

/// The short commit of the repository `repo`, as `build-cross.sh` writes it.
fn short_head(repo: &Path) -> String {
    git_in(repo, &["rev-parse", "--short", "HEAD"])
}

/// The relative paths of the files under `dir`, sorted.
fn files_under(dir: &Path) -> Vec<String> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(base, &p, out);
            } else {
                out.push(p.strip_prefix(base).unwrap().to_str().unwrap().to_string());
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

/// `git <args>` in `dir` (the identity is given on the command line).
fn git_in(dir: &Path, args: &[&str]) -> String {
    let r = Command::new("git")
        .args([
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&r.stderr)
    );
    String::from_utf8_lossy(&r.stdout).trim().to_string()
}

/// A temporary git repository with what `scripts/dist-products.sh` reads from
/// the checkout it runs in (the tests never run git on the real checkout,
/// which is not a safe git tree in the test container): the script and
/// `build-cross.sh` (copied), `rust-toolchain.toml`, the dev `Dockerfile` and
/// `dist/pins.toml` (which `build-cross.sh` reads), the real
/// `crates/cirka/src/lib.rs`, the real files of each `lib/cirkalang/<root>`
/// and the real header; everything is committed.
fn products_repo(name: &str) -> Tmp {
    let dir = fresh(name);
    let copy = |rel: &str| {
        let to = dir.join(rel);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(root().join(rel), &to).unwrap_or_else(|e| panic!("{rel}: {e}"));
    };
    for rel in [
        "rust-toolchain.toml",
        "Dockerfile",
        "dist/pins.toml",
        "crates/cirka/src/lib.rs",
        "crates/cirka-runtime/include/cirka_lib.h",
    ] {
        copy(rel);
    }
    // The scripts are started by the tests (`dist-products.sh` starts
    // `build-cross.sh`): this process never opens them (BUG-0355).
    for rel in ["scripts/dist-products.sh", "scripts/build-cross.sh"] {
        put_executable(
            &dir,
            rel,
            &std::fs::read_to_string(root().join(rel)).unwrap(),
        );
    }
    for name in lib_root_names() {
        for f in files_under(&root().join("lib/cirkalang").join(&name)) {
            copy(&format!("lib/cirkalang/{name}/{f}"));
        }
    }
    git_in(&dir, &["init", "-q", "-b", "main"]);
    git_in(&dir, &["add", "-A"]);
    git_in(&dir, &["commit", "-q", "-m", "products"]);
    write_fake_rust(&dir);
    dir
}

/// Where the fake Rust toolchain of the products repository `repo` is: inside
/// its `.git`, so that it is no file of the checkout.
fn fake_rust(repo: &Path) -> PathBuf {
    repo.join(".git/fake-rust")
}

/// The channel of `rust-toolchain.toml`, read from the file of the checkout.
fn pinned_channel() -> String {
    read("rust-toolchain.toml")
        .lines()
        .find(|l| l.trim_start().starts_with("channel"))
        .and_then(|l| l.split('"').nth(1))
        .expect("a channel in rust-toolchain.toml")
        .to_string()
}

/// The text of a fake Rust file: `name` is its path below `share/doc/rust/`.
fn fake_rust_text(name: &str) -> String {
    format!("the Rust text {name}\n")
}

/// A fake `rustc` and `cargo` for `dist-products.sh`, which runs them in its
/// checkout: `rustc --version` and `rustc --print sysroot`, and `cargo metadata
/// --locked --offline --format-version 1 --manifest-path FILE`. Everything they
/// say is in files beside them, which a test changes:
///
///   version.txt   what `rustc --version` prints (the pinned channel)
///   sysroot/      the toolchain: share/doc/rust/COPYRIGHT-library.html and
///                 share/doc/rust/licenses/{Apache-2.0.txt,MIT.txt}
///   metadata.json what `cargo metadata` prints (every package a path package)
fn write_fake_rust(repo: &Path) {
    let d = fake_rust(repo);
    std::fs::create_dir_all(d.join("bin")).unwrap();
    // Through the helper: dist-products.sh starts them at once (BUG-0355).
    let tool = |name: &str, text: &str| {
        cirka_integration::write_executable(&d.join("bin").join(name), text, 0o755);
    };
    tool(
        "rustc",
        r#"#!/bin/sh
d="$(cd "$(dirname "$0")/.." && pwd)"
case "$*" in
    "--version") cat "$d/version.txt" ;;
    "--print sysroot") echo "$d/sysroot" ;;
    *) echo "fake rustc: unexpected arguments: $*" >&2; exit 9 ;;
esac
"#,
    );
    tool(
        "cargo",
        r#"#!/bin/sh
d="$(cd "$(dirname "$0")/.." && pwd)"
case "$*" in
    "metadata --locked --offline --format-version 1 --manifest-path "*) cat "$d/metadata.json" ;;
    *) echo "fake cargo: unexpected arguments: $*" >&2; exit 9 ;;
esac
"#,
    );
    std::fs::write(
        d.join("version.txt"),
        format!("rustc {} (0123456789 2026-01-01)\n", pinned_channel()),
    )
    .unwrap();
    for name in RUST_TEXTS {
        let p = d.join("sysroot/share/doc/rust").join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, fake_rust_text(name)).unwrap();
    }
    std::fs::write(
        d.join("metadata.json"),
        r#"{"packages":[{"name":"cirka","version":"0.0.0","id":"path+file:///x#cirka@0.0.0","source":null},{"name":"cirka-runtime","version":"0.0.0","id":"path+file:///y#cirka-runtime@0.0.0","source":null}],"workspace_members":[]}"#,
    )
    .unwrap();
}

/// `PATH` with the fake toolchain of `repo` in front of `rest` (the fakes
/// come first, then `bin` of a test when it has one, then the real PATH).
fn path_with_fake_rust(repo: &Path, bin: Option<&Path>) -> String {
    let mut parts = vec![fake_rust(repo).join("bin").display().to_string()];
    if let Some(bin) = bin {
        parts.push(bin.display().to_string());
    }
    parts.push(std::env::var("PATH").unwrap_or_default());
    parts.join(":")
}

/// Runs `scripts/dist-products.sh` of the repository `repo` with `args` (and
/// `bin` in front of PATH when given): the exit status, stdout and stderr.
fn dist_products_in(repo: &Path, bin: Option<&Path>, args: &[&str]) -> (i32, String, String) {
    dist_products_env(repo, bin, args, &[])
}

/// `dist_products_in` with more variables in the script's environment. Git
/// never climbs out of the temporary directory's parent, so that a test
/// never reaches the real checkout (the temporary directory may be inside it).
fn dist_products_env(
    repo: &Path,
    bin: Option<&Path>,
    args: &[&str],
    env: &[(&str, &Path)],
) -> (i32, String, String) {
    let mut cmd = Command::new("bash");
    cmd.arg(repo.join("scripts/dist-products.sh"))
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env("GIT_CEILING_DIRECTORIES", repo.parent().unwrap());
    for (k, v) in env {
        cmd.env(k, v);
    }
    // The Rust texts and the registry guard run rustc and cargo: the fakes.
    cmd.env("PATH", path_with_fake_rust(repo, bin));
    let r = cmd.output().unwrap();
    (
        r.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&r.stdout).into_owned(),
        String::from_utf8_lossy(&r.stderr).into_owned(),
    )
}

fn dist_products(repo: &Path, args: &[&str]) -> (i32, String, String) {
    dist_products_in(repo, None, args)
}

/// Checks a `SHA256SUMS` in `argv[1]`: the `sha256sum` format, every file but
/// itself, each hash that of the file (hashlib), the paths sorted bytewise.
const SUMS_CHECK: &str = r#"
import hashlib, os, sys
d = sys.argv[1]
data = open(os.path.join(d, "SHA256SUMS"), "rb").read()
assert data.endswith(b"\n"), "no final newline"
paths = []
for line in data[:-1].split(b"\n"):
    h, sep, p = line.partition(b"  ")
    assert sep == b"  " and len(h) == 64 and h == h.lower(), line
    body = open(os.path.join(d, p.decode()), "rb").read()
    assert hashlib.sha256(body).hexdigest().encode() == h, p
    paths.append(p)
assert paths == sorted(paths), "not sorted bytewise"
on_disk = sorted(
    os.path.relpath(os.path.join(r, f), d).encode()
    for r, _, fs in os.walk(d) for f in fs if not (r == d and f == "SHA256SUMS")
)
assert on_disk == paths, (on_disk, paths)
print(len(paths))
"#;

/// Runs `SUMS_CHECK` on `dir`.
fn check_sums(dir: &Path) {
    let r = Command::new("python3")
        .args(["-I", "-B", "-c", SUMS_CHECK])
        .arg(dir)
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "{}: {}",
        dir.display(),
        String::from_utf8_lossy(&r.stderr)
    );
}

/// `--from` arranges the outputs of build-cross.sh into products/<os>/ in the
/// layout of 23 section 8.2, with only what the archives ship (and the
/// standard library and the header of the checkout), and writes SHA256SUMS in
/// the `sha256sum` format: every file but itself, the paths sorted bytewise,
/// each hash that of the file (checked with hashlib).
#[test]
fn dist_products_arranges_the_layout_and_writes_the_sums() {
    let tmp = fresh("products");
    let repo = products_repo("products-repo");
    let cross = tmp.join("cross");
    let out = tmp.join("products");
    fake_cross_outputs(&cross, &short_head(&repo));
    let (code, stdout, stderr) = dist_products(
        &repo,
        &[
            "--os",
            "all",
            "--from",
            cross.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
        ],
    );
    assert_eq!(code, 0, "{stderr}");
    assert!(
        stdout.contains("SHA256SUMS") || stdout.contains("bin/cirka"),
        "{stdout}"
    );
    let mut dirs: Vec<String> = std::fs::read_dir(&out)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    dirs.sort();
    assert_eq!(dirs, ["linux", "macos", "windows"]);
    for os in ["linux", "windows", "macos"] {
        let dir = out.join(os);
        let mut want = product_files(os);
        want.push("SHA256SUMS".to_string());
        want.sort();
        assert_eq!(files_under(&dir), want, "{os}");
        check_sums(&dir);
        // No achc, no test binary, no commit.txt (the standard library is
        // the tree's and may name anything).
        for f in files_under(&dir) {
            if f.starts_with("lib/cirkalang/") {
                continue;
            }
            for refused in [
                "achc",
                "tests-win",
                "commit.txt",
                "sdl3",
                "moltenvk",
                ".map",
            ] {
                assert!(!f.contains(refused), "{os}: {f}");
            }
        }
        // The compiler is executable; the libraries and the sources are not.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for f in product_files(os) {
                let mode = std::fs::metadata(dir.join(&f))
                    .unwrap()
                    .permissions()
                    .mode();
                assert_eq!(
                    mode & 0o777,
                    if f.starts_with("bin/") { 0o755 } else { 0o644 },
                    "{os}: {f}"
                );
            }
        }
        // The content of every file of the build is the file it comes from
        // (each fake file holds its own source path), so that swapped release
        // and debug runtimes, or swapped macOS triples, are caught.
        let sys = CROSS_SYSTEMS.iter().find(|(_, o)| *o == os).unwrap().0;
        for f in product_files(os) {
            if let Some(name) = f.strip_prefix(RUST_TEXT_DIR) {
                // The Rust texts are the toolchain's, not the build's.
                assert_eq!(
                    std::fs::read_to_string(dir.join(&f)).unwrap(),
                    fake_rust_text(name),
                    "{os}: {f}"
                );
                continue;
            }
            if f.starts_with("lib/cirkalang/") || f.starts_with("lib/cirka/include/") {
                continue;
            }
            assert_eq!(
                std::fs::read_to_string(dir.join(&f)).unwrap(),
                format!("{}\n", cross_source(sys, &f)),
                "{os}: {f}"
            );
        }
    }
    // One OS again: that directory is replaced (a stale file goes), the
    // others are left as they are.
    std::fs::write(out.join("linux/stale"), "x").unwrap();
    std::fs::write(out.join("windows/keep"), "x").unwrap();
    let (from_eq, out_eq) = (
        format!("--from={}", cross.display()),
        format!("--out={}", out.display()),
    );
    let (code, _, stderr) =
        dist_products(&repo, &["--os=linux", from_eq.as_str(), out_eq.as_str()]);
    assert_eq!(code, 0, "{stderr}");
    assert!(!out.join("linux/stale").exists());
    assert!(out.join("windows/keep").exists());
}

/// The standard library is what `lib_roots()` of the driver names, not a list
/// of the script: the directories under `lib/cirkalang/` of a product are the
/// file names of `cirka::lib_roots()`, every file is the tracked file of the
/// checkout with the same bytes and mode 644, the header is in
/// `lib/cirka/include/`, and `SHA256SUMS` lists all of them (sorted bytewise,
/// with correct hashes), with and without a build of the runtimes.
#[test]
fn dist_products_ships_the_lib_roots_of_the_driver() {
    let tmp = fresh("products-lib");
    let repo = products_repo("products-lib-repo");
    let cross = tmp.join("cross");
    let out = tmp.join("products");
    fake_cross_outputs(&cross, &short_head(&repo));
    let (code, _, stderr) = dist_products(
        &repo,
        &[
            "--os",
            "linux",
            "--from",
            cross.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
        ],
    );
    assert_eq!(code, 0, "{stderr}");
    let dir = out.join("linux");
    let mut shipped: Vec<String> = std::fs::read_dir(dir.join("lib/cirkalang"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    shipped.sort();
    let names = lib_root_names();
    assert!(names.len() >= 6, "{names:?}");
    assert_eq!(shipped, names);
    for name in &names {
        let src = root().join("lib/cirkalang").join(name);
        let files = files_under(&src);
        assert!(!files.is_empty(), "{name}");
        assert_eq!(files_under(&dir.join("lib/cirkalang").join(name)), files);
        for f in files {
            assert_eq!(
                std::fs::read(dir.join("lib/cirkalang").join(name).join(&f)).unwrap(),
                std::fs::read(src.join(&f)).unwrap(),
                "{name}/{f}"
            );
        }
    }
    let header = "lib/cirka/include/cirka_lib.h";
    assert_eq!(
        std::fs::read(dir.join(header)).unwrap(),
        std::fs::read(root().join("crates/cirka-runtime/include/cirka_lib.h")).unwrap()
    );
    {
        use std::os::unix::fs::PermissionsExt;
        for f in library_product_files() {
            let mode = std::fs::metadata(dir.join(&f))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o644, "{f}");
        }
    }
    // SHA256SUMS lists every one of them (and the check sorts and hashes).
    let sums = std::fs::read_to_string(dir.join("SHA256SUMS")).unwrap();
    let listed: Vec<&str> = sums
        .lines()
        .map(|l| l.split_once("  ").unwrap().1)
        .collect();
    for f in library_product_files() {
        assert!(listed.contains(&f.as_str()), "SHA256SUMS lacks {f}");
    }
    check_sums(&dir);
}

/// Only git-tracked files are shipped: an untracked file under
/// `lib/cirkalang/std/` (and one in a directory of its own that `lib_roots()`
/// does not name) is not, and a commented-out `lib_dir().join("NAME")` is no
/// name.
#[test]
fn dist_products_ships_tracked_files_only() {
    let tmp = fresh("products-untracked");
    let repo = products_repo("products-untracked-repo");
    let cross = tmp.join("cross");
    let out = tmp.join("products");
    std::fs::write(repo.join("lib/cirkalang/std/Untracked.cirka"), "module X\n").unwrap();
    std::fs::create_dir_all(repo.join("lib/cirkalang/ghost")).unwrap();
    std::fs::write(repo.join("lib/cirkalang/ghost/Tracked.cirka"), "module G\n").unwrap();
    git_in(&repo, &["add", "lib/cirkalang/ghost"]);
    git_in(&repo, &["commit", "-q", "-m", "ghost"]);
    // The builds are of the commit the checkout is at.
    fake_cross_outputs(&cross, &short_head(&repo));
    // `ghost` is tracked but named only in a comment of lib_roots().
    let lib_rs = repo.join("crates/cirka/src/lib.rs");
    let text = std::fs::read_to_string(&lib_rs).unwrap();
    let text = text.replacen(
        "        lib_dir().join(\"core\"),\n",
        "        lib_dir().join(\"core\"),\n        // lib_dir().join(\"ghost\"),\n",
        1,
    );
    assert!(text.contains("// lib_dir().join(\"ghost\")"));
    std::fs::write(&lib_rs, text).unwrap();
    let (code, _, stderr) = dist_products(
        &repo,
        &[
            "--os",
            "linux",
            "--from",
            cross.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
        ],
    );
    assert_eq!(code, 0, "{stderr}");
    let dir = out.join("linux");
    assert!(!dir.join("lib/cirkalang/std/Untracked.cirka").exists());
    assert!(!dir.join("lib/cirkalang/ghost").exists());
    assert!(dir.join("lib/cirkalang/std").is_dir());
    let sums = std::fs::read_to_string(dir.join("SHA256SUMS")).unwrap();
    assert!(!sums.contains("Untracked"), "{sums}");
    assert!(!sums.contains("ghost"), "{sums}");
    let mut want = product_files("linux");
    want.push("SHA256SUMS".to_string());
    want.sort();
    assert_eq!(files_under(&dir), want);
    check_sums(&dir);
}

/// A `lib_roots()` that names a directory with no tracked file, or no
/// directory at all, is refused with a message (exit 1), before anything is
/// built and with nothing written.
#[test]
fn dist_products_refuses_lib_roots_it_cannot_ship() {
    let tmp = fresh("products-roots");
    let cross = tmp.join("cross");
    let out = tmp.join("products");
    // The commit is not what the repositories below are at: the library is
    // refused before the commits are read.
    fake_cross_outputs(&cross, "0000000");
    let run = |repo: &Path| {
        dist_products(
            repo,
            &[
                "--os",
                "linux",
                "--from",
                cross.to_str().unwrap(),
                "--out",
                out.to_str().unwrap(),
            ],
        )
    };
    let fixture = |name: &str, edit: &dyn Fn(&str) -> String| {
        let repo = products_repo(name);
        let lib_rs = repo.join("crates/cirka/src/lib.rs");
        let text = std::fs::read_to_string(&lib_rs).unwrap();
        let edited = edit(&text);
        assert_ne!(text, edited);
        std::fs::write(&lib_rs, edited).unwrap();
        repo
    };
    // A name with no directory at all.
    let repo = fixture("roots-nodir", &|t| {
        t.replacen(
            "        lib_dir().join(\"core\"),\n",
            "        lib_dir().join(\"core\"),\n        lib_dir().join(\"nothing\"),\n",
            1,
        )
    });
    let (code, _, stderr) = run(&repo);
    assert_eq!(code, 1, "{stderr}");
    assert!(
        stderr
            .contains("lib_roots() names nothing, but lib/cirkalang/nothing/ has no tracked file"),
        "{stderr}"
    );
    assert!(!out.exists());
    // A directory that holds only an untracked file.
    let repo = fixture("roots-untracked", &|t| {
        t.replacen(
            "        lib_dir().join(\"core\"),\n",
            "        lib_dir().join(\"core\"),\n        lib_dir().join(\"extra\"),\n",
            1,
        )
    });
    std::fs::create_dir_all(repo.join("lib/cirkalang/extra")).unwrap();
    std::fs::write(repo.join("lib/cirkalang/extra/A.cirka"), "module A\n").unwrap();
    let (code, _, stderr) = run(&repo);
    assert_eq!(code, 1, "{stderr}");
    assert!(stderr.contains("lib_roots() names extra, but"), "{stderr}");
    assert!(!out.exists());
    // A tracked file that was deleted from the tree.
    let repo = products_repo("roots-deleted");
    std::fs::remove_file(repo.join("lib/cirkalang/core/Prelude.cirka")).unwrap();
    let (code, _, stderr) = run(&repo);
    assert_eq!(code, 1, "{stderr}");
    assert!(
        stderr.contains("the tracked file lib/cirkalang/core/Prelude.cirka is missing"),
        "{stderr}"
    );
    assert!(!out.exists());
    // No name at all.
    let repo = fixture("roots-none", &|t| {
        let start = t.find("pub fn lib_roots()").unwrap();
        let end = start + t[start..].find("\n}\n").unwrap() + 3;
        format!(
            "{}pub fn lib_roots() -> Vec<PathBuf> {{\n    vec![]\n}}\n{}",
            &t[..start],
            &t[end..]
        )
    });
    let (code, _, stderr) = run(&repo);
    assert_eq!(code, 1, "{stderr}");
    assert!(stderr.contains("names no directory"), "{stderr}");
    assert!(!out.exists());
    // A missing header.
    let repo = products_repo("roots-noheader");
    std::fs::remove_file(repo.join("crates/cirka-runtime/include/cirka_lib.h")).unwrap();
    let (code, _, stderr) = run(&repo);
    assert_eq!(code, 1, "{stderr}");
    assert!(stderr.contains("cirka_lib.h is missing"), "{stderr}");
    assert!(!out.exists());
    // Not a git repository: no tracked file to ship.
    let repo = products_repo("roots-nogit");
    std::fs::remove_dir_all(repo.join(".git")).unwrap();
    let (code, _, stderr) = run(&repo);
    assert_eq!(code, 1, "{stderr}");
    // (A temporary directory inside another repository has no tracked file.)
    assert!(
        stderr.contains("git ls-files failed") || stderr.contains("has no tracked file"),
        "{stderr}"
    );
    assert!(!out.exists());
}

/// It refuses an unknown or missing `--os`, an unknown argument and a
/// `--from` that is not a directory (exit 2), and a build output that lacks a
/// file (exit 1, naming it, and writing nothing for that OS).
#[test]
fn dist_products_refuses_what_it_cannot_arrange() {
    let tmp = fresh("products-bad");
    let repo = products_repo("products-bad-repo");
    let cross = tmp.join("cross");
    let out = tmp.join("products");
    fake_cross_outputs(&cross, &short_head(&repo));
    let (c, o, f) = (
        cross.to_str().unwrap().to_string(),
        out.to_str().unwrap().to_string(),
        tmp.join("nothing").to_str().unwrap().to_string(),
    );
    for args in [
        vec!["--os", "freebsd", "--from", c.as_str(), "--out", o.as_str()],
        vec!["--os", "Linux", "--from", c.as_str(), "--out", o.as_str()],
        vec!["--os", "", "--from", c.as_str(), "--out", o.as_str()],
        vec!["--from", c.as_str(), "--out", o.as_str()],
        vec!["--os"],
        vec!["--os", "linux", "--bogus"],
        vec!["linux"],
        vec!["--os", "linux", "--from", f.as_str(), "--out", o.as_str()],
    ] {
        let (code, _, stderr) = dist_products(&repo, &args);
        assert_eq!(code, 2, "{args:?}: {stderr}");
        assert!(stderr.contains("dist-products"), "{args:?}: {stderr}");
        assert!(!out.exists(), "{args:?} wrote {}", out.display());
    }
    // A missing file: one of the four runtimes of linux.
    std::fs::remove_file(
        cross.join("linux/lib/cirka/rt/x86_64-unknown-linux-gnu/pic/libcirka_rt.a"),
    )
    .unwrap();
    let (code, _, stderr) = dist_products(
        &repo,
        &["--os", "linux", "--from", c.as_str(), "--out", o.as_str()],
    );
    assert_eq!(code, 1, "{stderr}");
    assert!(stderr.contains("pic/libcirka_rt.a"), "{stderr}");
    assert!(!out.join("linux").exists());
    // The windows runtime is the one of windows-mingw/rt/<msvc triple>/.
    std::fs::remove_file(cross.join("windows-mingw/rt/x86_64-pc-windows-msvc/debug/cirka_rt.lib"))
        .unwrap();
    let (code, _, stderr) = dist_products(
        &repo,
        &["--os", "windows", "--from", c.as_str(), "--out", o.as_str()],
    );
    assert_eq!(code, 1, "{stderr}");
    assert!(stderr.contains("debug/cirka_rt.lib"), "{stderr}");
}

/// `--from` and `--out` must not be empty (exit 2), and must not be the same
/// directory or one inside the other, whatever the spelling (`..`, a symlink):
/// `--out` is where a product directory is removed, and the build outputs are
/// not its to replace. The same holds for the default build outputs when there
/// is no `--from`. Nothing is written or removed.
#[test]
fn dist_products_refuses_empty_and_overlapping_from_and_out() {
    let tmp = fresh("products-paths");
    let repo = products_repo("products-paths-repo");
    let cross = tmp.join("cross");
    let out = tmp.join("products");
    fake_cross_outputs(&cross, &short_head(&repo));
    let (c, o) = (cross.to_str().unwrap(), out.to_str().unwrap());
    for args in [
        vec!["--os", "linux", "--from", "", "--out", o],
        vec!["--os", "linux", "--from=", "--out", o],
        vec!["--os", "linux", "--from", c, "--out", ""],
        vec!["--os", "linux", "--from", c, "--out="],
    ] {
        let (code, _, stderr) = dist_products(&repo, &args);
        assert_eq!(code, 2, "{args:?}: {stderr}");
        assert!(stderr.contains("is empty"), "{args:?}: {stderr}");
        assert!(!out.exists(), "{args:?} wrote {}", out.display());
    }
    // The root directory of the file system, as either (nothing is read from or
    // written into it): exit 2, whatever the spelling.
    for args in [
        vec!["--os", "linux", "--from", c, "--out", "/"],
        vec!["--os", "linux", "--from", c, "--out=/"],
        vec!["--os", "linux", "--from", c, "--out", "/tmp/.."],
        vec!["--os", "linux", "--from", "/", "--out", o],
        vec!["--os", "linux", "--from=/", "--out", o],
        vec!["--os", "linux", "--out", "/"],
    ] {
        let (code, _, stderr) = dist_products(&repo, &args);
        assert_eq!(code, 2, "{args:?}: {stderr}");
        assert!(
            stderr.contains("is the root directory of the file system"),
            "{args:?}: {stderr}"
        );
        assert!(!out.exists(), "{args:?} wrote {}", out.display());
    }
    let link = tmp.join("link-to-cross");
    std::os::unix::fs::symlink(&cross, &link).unwrap();
    let dotdot = format!("{c}/linux/..");
    let inside = cross.join("products");
    let parent = tmp.to_str().unwrap().to_string();
    let via_link = link.to_str().unwrap().to_string();
    let below_link = link.join("linux");
    for out_arg in [
        c.to_string(),
        dotdot,
        inside.to_str().unwrap().to_string(),
        parent,
        via_link,
        below_link.to_str().unwrap().to_string(),
    ] {
        let (code, _, stderr) = dist_products(
            &repo,
            &["--os", "linux", "--from", c, "--out", out_arg.as_str()],
        );
        assert_eq!(code, 2, "--out {out_arg}: {stderr}");
        assert!(
            stderr.contains("the same directory or one is inside the other"),
            "--out {out_arg}: {stderr}"
        );
        assert!(
            cross.join("linux/bin/cirka").is_file() && !cross.join("products").exists(),
            "--out {out_arg} changed the build outputs"
        );
    }
    // A sibling directory is fine.
    let (code, _, stderr) = dist_products(&repo, &["--os", "linux", "--from", c, "--out", o]);
    assert_eq!(code, 0, "{stderr}");
    // Without --from the build outputs are docs/artifacts/cross of the checkout.
    let build_outputs = repo.join("docs/artifacts/cross");
    std::fs::create_dir_all(&build_outputs).unwrap();
    for out_arg in [
        build_outputs.to_str().unwrap().to_string(),
        build_outputs.join("linux").to_str().unwrap().to_string(),
        repo.join("docs/artifacts").to_str().unwrap().to_string(),
    ] {
        let (code, _, stderr) = dist_products(&repo, &["--os", "linux", "--out", out_arg.as_str()]);
        assert_eq!(code, 2, "--out {out_arg}: {stderr}");
        assert!(
            stderr.contains("the same directory or one is inside the other"),
            "--out {out_arg}: {stderr}"
        );
    }
}

/// The inputs of every requested system are checked before any `OUT/<os>` is
/// replaced: a missing file of the last system leaves the earlier systems'
/// directories as they were.
#[test]
fn dist_products_checks_every_systems_inputs_before_replacing_any_output() {
    let tmp = fresh("products-all-or-nothing");
    let repo = products_repo("products-all-or-nothing-repo");
    let cross = tmp.join("cross");
    let out = tmp.join("products");
    fake_cross_outputs(&cross, &short_head(&repo));
    let (c, o) = (cross.to_str().unwrap(), out.to_str().unwrap());
    for os in ["linux", "windows", "macos"] {
        std::fs::create_dir_all(out.join(os)).unwrap();
        std::fs::write(out.join(os).join("stale"), "old").unwrap();
    }
    // The last system (macos) lacks a file, and so does the middle one.
    std::fs::remove_file(cross.join("macos/rt/x86_64-apple-darwin/debug/libcirka_rt.a")).unwrap();
    std::fs::remove_file(cross.join("windows-mingw/rt/x86_64-pc-windows-msvc/cirka_rt.lib"))
        .unwrap();
    let (code, _, stderr) = dist_products(&repo, &["--os", "all", "--from", c, "--out", o]);
    assert_eq!(code, 1, "{stderr}");
    assert!(
        stderr.contains("windows: missing") && stderr.contains("macos: missing"),
        "every missing file is named: {stderr}"
    );
    for os in ["linux", "windows", "macos"] {
        assert_eq!(
            files_under(&out.join(os)),
            ["stale"],
            "{os} was touched: {stderr}"
        );
    }
}

/// `SHA256SUMS` leaves out only the top-level one: a file of the same name
/// deeper in the tree (a tracked library file) is listed.
#[test]
fn dist_products_sums_exclude_only_the_top_level_sha256sums() {
    let tmp = fresh("products-nested-sums");
    let repo = products_repo("products-nested-sums-repo");
    let nested = repo.join("lib/cirkalang/std/SHA256SUMS");
    std::fs::write(&nested, "not a list\n").unwrap();
    git_in(&repo, &["add", "lib/cirkalang/std/SHA256SUMS"]);
    git_in(&repo, &["commit", "-q", "-m", "a file named SHA256SUMS"]);
    let cross = tmp.join("cross");
    let out = tmp.join("products");
    fake_cross_outputs(&cross, &short_head(&repo));
    let (code, _, stderr) = dist_products(
        &repo,
        &[
            "--os",
            "linux",
            "--from",
            cross.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
        ],
    );
    assert_eq!(code, 0, "{stderr}");
    let dir = out.join("linux");
    assert!(dir.join("lib/cirkalang/std/SHA256SUMS").is_file());
    let sums = std::fs::read_to_string(dir.join("SHA256SUMS")).unwrap();
    assert!(sums.contains("  lib/cirkalang/std/SHA256SUMS\n"), "{sums}");
    assert!(
        !sums.lines().any(|l| l.ends_with("  SHA256SUMS")),
        "the top-level file lists itself: {sums}"
    );
    check_sums(&dir);
}

/// With `--from`, each system's `commit.txt` is printed next to `git rev-parse
/// HEAD`, and a mismatch, an empty file and a missing one are refused (exit 1,
/// nothing written) unless `--allow-commit-mismatch` is given.
#[test]
fn dist_products_checks_the_commit_of_from_outputs() {
    let tmp = fresh("products-commit");
    let repo = products_repo("products-commit-repo");
    let cross = tmp.join("cross");
    let out = tmp.join("products");
    let head = git_in(&repo, &["rev-parse", "HEAD"]);
    let short = short_head(&repo);
    fake_cross_outputs(&cross, &short);
    let (c, o) = (cross.to_str().unwrap(), out.to_str().unwrap());
    let base = ["--os", "all", "--from", c, "--out", o];
    // The commits match: the run passes and prints both.
    let (code, stdout, stderr) = dist_products(&repo, &base);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains(&head), "{stdout}");
    for dir in ["linux", "windows-mingw", "windows-z3", "macos"] {
        assert!(
            stdout.contains(&format!("{dir}/commit.txt: {short}")),
            "{dir}: {stdout}"
        );
    }
    let allowed = [&base[..], &["--allow-commit-mismatch"]].concat();
    // windows-z3/commit.txt takes part (R6c): a mismatch is refused, with
    // --os windows too, and the flag lets it through.
    let z3_commit = cross.join("windows-z3/commit.txt");
    std::fs::write(&z3_commit, "deadbee\n").unwrap();
    for os in ["all", "windows"] {
        let args = ["--os", os, "--from", c, "--out", o];
        let (code, _, stderr) = dist_products(&repo, &args);
        assert_eq!(code, 1, "{os}: {stderr}");
        assert!(
            stderr.contains("windows: windows-z3/commit.txt is deadbee, but this checkout is at"),
            "{os}: {stderr}"
        );
        let (code, _, stderr) =
            dist_products(&repo, &[&args[..], &["--allow-commit-mismatch"]].concat());
        assert_eq!(code, 0, "{os} with the flag: {stderr}");
        std::fs::remove_dir_all(&out).unwrap();
    }
    std::fs::remove_file(&z3_commit).unwrap();
    let (code, _, stderr) = dist_products(&repo, &base);
    assert_eq!(code, 1, "{stderr}");
    assert!(
        stderr.contains("windows-z3/commit.txt is missing or empty"),
        "{stderr}"
    );
    assert!(!out.exists());
    std::fs::write(&z3_commit, format!("{short}\n")).unwrap();
    // linux alone does not read windows-z3/.
    std::fs::remove_dir_all(cross.join("windows-z3")).unwrap();
    let (code, _, stderr) = dist_products(&repo, &["--os", "linux", "--from", c, "--out", o]);
    assert_eq!(code, 0, "{stderr}");
    // (out/ is there again, as the cases below expect.)
    fake_windows_z3(&cross, "skipped\n");
    std::fs::write(&z3_commit, format!("{short}\n")).unwrap();
    let mac = cross.join("macos/commit.txt");
    for (what, text, want) in [
        (
            "a mismatch",
            Some("deadbee\n"),
            "macos/commit.txt is deadbee, but this checkout is at",
        ),
        ("an empty file", Some(""), "commit.txt is missing or empty"),
        ("a missing file", None, "commit.txt is missing or empty"),
    ] {
        match text {
            Some(t) => std::fs::write(&mac, t).unwrap(),
            None => std::fs::remove_file(&mac).unwrap(),
        }
        std::fs::remove_dir_all(&out).unwrap();
        let (code, stdout, stderr) = dist_products(&repo, &base);
        assert_eq!(code, 1, "{what}: {stderr}");
        assert!(stderr.contains(want), "{what}: {stderr}");
        assert!(stdout.contains(&head), "{what}: {stdout}");
        assert!(!out.exists(), "{what} wrote {}", out.display());
        // The flag lets it through (and the commit is still printed).
        let (code, stdout, stderr) = dist_products(&repo, &allowed);
        assert_eq!(code, 0, "{what} with the flag: {stderr}");
        assert!(stdout.contains(&head), "{what}: {stdout}");
        assert!(out.join("macos/SHA256SUMS").is_file(), "{what}");
    }
    // A commit.txt that is no hash (7 to 40 lowercase hex digits after the white
    // space around it is trimmed) is refused, though it would be a prefix of HEAD
    // once the white space inside it is dropped or when it is one character long.
    let one_char = head[..1].to_string();
    let inner_space = format!("{} {}", &short[..3], &short[3..]);
    for (what, text) in [
        ("a 1-character commit", one_char),
        ("an inner space", inner_space),
        (
            "a text that is no hex at all",
            "Not-A-Hash-Zq9 x".to_string(),
        ),
    ] {
        std::fs::write(&mac, format!("{text}\n")).unwrap();
        let _ = std::fs::remove_dir_all(&out);
        let (code, stdout, stderr) = dist_products(&repo, &base);
        assert_eq!(code, 1, "{what}: {stderr}");
        assert!(stderr.contains("is not a commit hash"), "{what}: {stderr}");
        // A refused file is named, and its text is not printed.
        if text.len() > 1 {
            assert!(
                !stdout.contains(&text) && !stderr.contains(&text),
                "{what}: the refused text was printed: {stdout} {stderr}"
            );
        }
        assert!(!out.exists(), "{what} wrote {}", out.display());
        let (code, _, stderr) = dist_products(&repo, &allowed);
        assert_eq!(code, 0, "{what} with the flag: {stderr}");
    }
    // White space around a good hash is ignored.
    std::fs::write(&mac, format!("  {short}  \n\n")).unwrap();
    let (code, _, stderr) = dist_products(&repo, &base);
    assert_eq!(code, 0, "white space around the hash: {stderr}");
    // The script of the release never passes the flag: ci.yml's trials may.
    assert!(
        !read(".github/workflows/release.yml").contains("allow-commit-mismatch"),
        "release.yml passes --allow-commit-mismatch"
    );
}

/// z3 for Windows in the windows product (R6c): `--from` must hold
/// `windows-z3/` for `--os windows` and `all` (refused, with how to make it,
/// when it is missing: "no z3" is a status, never a missing directory); the
/// first line of its z3-build.txt decides: `built` arranges libexec/z3.exe
/// (755) and share/licenses/z3/{LICENSE.txt,PATCHES.txt} (644), `failed` and
/// `skipped` arrange nothing and say so, anything else is refused before any
/// product is replaced.
#[test]
fn dist_products_arranges_z3_for_windows_by_the_status_of_its_build() {
    let tmp = fresh("products-z3");
    let repo = products_repo("products-z3-repo");
    let cross = tmp.join("cross");
    let out = tmp.join("products");
    fake_cross_outputs(&cross, &short_head(&repo));
    let (c, o) = (cross.to_str().unwrap(), out.to_str().unwrap());
    let run = |os: &str| dist_products(&repo, &["--os", os, "--from", c, "--out", o]);
    let with_sums = |mut v: Vec<String>| {
        v.push("SHA256SUMS".to_string());
        v.sort();
        v
    };
    // built: the three files, with their modes and bytes.
    fake_windows_z3(&cross, "built\n");
    for os in ["windows", "all"] {
        let _ = std::fs::remove_dir_all(&out);
        let (code, stdout, stderr) = run(os);
        assert_eq!(code, 0, "{os}: {stderr}");
        assert!(
            stdout.contains("==> dist-products: windows: z3 for Windows was built: libexec/z3.exe, share/licenses/z3/LICENSE.txt and share/licenses/z3/PATCHES.txt"),
            "{os}: {stdout}"
        );
        let dir = out.join("windows");
        assert_eq!(
            files_under(&dir),
            with_sums(windows_product_files_with_z3()),
            "{os}"
        );
        check_sums(&dir);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for (f, src) in Z3_PRODUCT_FILES {
                let mode = std::fs::metadata(dir.join(f)).unwrap().permissions().mode();
                let want = if f.starts_with("libexec/") {
                    0o755
                } else {
                    0o644
                };
                assert_eq!(mode & 0o777, want, "{f}");
                assert_eq!(
                    std::fs::read_to_string(dir.join(f)).unwrap(),
                    format!("{src}\n"),
                    "{f}"
                );
            }
        }
        if os == "all" {
            for other in ["linux", "macos"] {
                assert_eq!(
                    files_under(&out.join(other)),
                    with_sums(product_files(other)),
                    "{other}"
                );
            }
        }
    }
    // built without one of its files: refused, named.
    std::fs::remove_file(cross.join("windows-z3/z3-patches.txt")).unwrap();
    let _ = std::fs::remove_dir_all(&out);
    let (code, _, stderr) = run("windows");
    assert_eq!(code, 1, "{stderr}");
    assert!(
        stderr.contains("windows: missing") && stderr.contains("windows-z3/z3-patches.txt"),
        "{stderr}"
    );
    assert!(!out.exists());
    // failed (the log after the first line) and skipped: no z3, and the log
    // says so; a z3.exe left in windows-z3/ is not taken.
    for status in ["failed\nerrors:\nx.h:1: error: no member\n", "skipped\n"] {
        fake_windows_z3(&cross, status);
        std::fs::write(cross.join("windows-z3/z3.exe"), "stale\n").unwrap();
        let word = status.lines().next().unwrap();
        for os in ["windows", "all"] {
            let _ = std::fs::remove_dir_all(&out);
            let (code, stdout, stderr) = run(os);
            assert_eq!(code, 0, "{word} {os}: {stderr}");
            assert!(
                stdout.contains(&format!(
                    "windows: z3 for Windows was not built ({word}): the Windows archive has no z3"
                )),
                "{word} {os}: {stdout}"
            );
            assert_eq!(
                files_under(&out.join("windows")),
                with_sums(product_files("windows")),
                "{word} {os}"
            );
        }
    }
    // Any other first line, and no z3-build.txt: refused before any product
    // is replaced.
    for (what, status) in [
        ("an unknown status", Some("done\n")),
        ("capitals", Some("BUILT\n")),
        ("a carriage return", Some("built\r\n")),
        ("an empty file", Some("")),
        ("no z3-build.txt", None),
    ] {
        match status {
            Some(t) => fake_windows_z3(&cross, t),
            None => {
                fake_windows_z3(&cross, "skipped\n");
                std::fs::remove_file(cross.join("windows-z3/z3-build.txt")).unwrap();
            }
        }
        for os in ["windows", "all"] {
            std::fs::remove_dir_all(&out).unwrap();
            for dir in ["linux", "windows", "macos"] {
                std::fs::create_dir_all(out.join(dir)).unwrap();
                std::fs::write(out.join(dir).join("stale"), "old").unwrap();
            }
            let (code, _, stderr) = run(os);
            assert_eq!(code, 1, "{what} {os}: {stderr}");
            assert!(
                stderr.contains("windows-z3/z3-build.txt is not built, failed or skipped"),
                "{what} {os}: {stderr}"
            );
            for dir in ["linux", "windows", "macos"] {
                assert_eq!(files_under(&out.join(dir)), ["stale"], "{what} {os}: {dir}");
            }
        }
    }
    // No windows-z3/ at all: refused with how to make it, for windows and
    // all, before the commits are read; linux and macos do not need it.
    std::fs::remove_dir_all(cross.join("windows-z3")).unwrap();
    for os in ["windows", "all"] {
        let _ = std::fs::remove_dir_all(&out);
        let (code, stdout, stderr) = run(os);
        assert_eq!(code, 1, "{os}: {stderr}");
        for want in [
            "dist-products: windows: ",
            "windows-z3 is missing: make it with scripts/build-cross.sh windows-z3 --out ",
            "(--z3-windows skip when the Windows archive is to have no z3)",
            "ci-cross: windows-z3",
        ] {
            assert!(stderr.contains(want), "{os}: {want}: {stderr}");
        }
        assert!(!stderr.contains("commit.txt"), "{os}: {stderr}");
        assert!(!stdout.contains("commit.txt"), "{os}: {stdout}");
        assert!(!out.exists(), "{os}");
    }
    for os in ["linux", "macos"] {
        let (code, _, stderr) = run(os);
        assert_eq!(code, 0, "{os}: {stderr}");
    }
}

/// In both modes the run is refused when a tracked file under
/// `lib/cirkalang/` or `crates/cirka-runtime/include/` differs from HEAD (the
/// library and the header are copied from the tree), before anything is built
/// or written; the same files committed pass.
#[test]
fn dist_products_refuses_a_library_that_differs_from_head() {
    let tmp = fresh("products-dirty");
    let bin = fake_docker_for_products(&tmp);
    let log = tmp.join("docker.log");
    let out = tmp.join("products");
    let o = out.to_str().unwrap();
    for (name, file, staged) in [
        ("lib", "lib/cirkalang/core/Prelude.cirka", false),
        ("lib-staged", "lib/cirkalang/core/Prelude.cirka", true),
        ("header", "crates/cirka-runtime/include/cirka_lib.h", false),
    ] {
        let repo = products_repo(&format!("products-dirty-{name}"));
        let cross = tmp.join(format!("cross-{name}"));
        fake_cross_outputs(&cross, &short_head(&repo));
        let mut text = std::fs::read_to_string(repo.join(file)).unwrap();
        text.push_str("\n// changed after the commit\n");
        std::fs::write(repo.join(file), text).unwrap();
        if staged {
            git_in(&repo, &["add", file]);
        }
        // With --from.
        let (code, _, stderr) = dist_products(
            &repo,
            &[
                "--os",
                "linux",
                "--from",
                cross.to_str().unwrap(),
                "--out",
                o,
            ],
        );
        assert_eq!(code, 1, "{name}: {stderr}");
        assert!(stderr.contains("differ from HEAD"), "{name}: {stderr}");
        assert!(!out.exists(), "{name} wrote {}", out.display());
        // Without it: no build starts.
        let _ = std::fs::remove_file(&log);
        let (code, _, stderr) = dist_products_env(
            &repo,
            Some(&bin),
            &["--os", "all", "--out", o],
            &[("FAKE_DOCKER_LOG", log.as_path())],
        );
        assert_eq!(code, 1, "{name}: {stderr}");
        assert!(stderr.contains("differ from HEAD"), "{name}: {stderr}");
        assert!(
            std::fs::read_to_string(&log).unwrap_or_default().is_empty(),
            "{name}: docker was called"
        );
        assert!(!out.exists(), "{name} wrote {}", out.display());
        // Committed, the same change passes (with --from, the commit moved on:
        // the outputs are of the new one).
        git_in(&repo, &["add", "-A"]);
        git_in(&repo, &["commit", "-q", "-m", "commit the change"]);
        fake_cross_outputs(&cross, &short_head(&repo));
        let (code, _, stderr) = dist_products(
            &repo,
            &[
                "--os",
                "linux",
                "--from",
                cross.to_str().unwrap(),
                "--out",
                o,
            ],
        );
        assert_eq!(code, 0, "{name}: {stderr}");
        std::fs::remove_dir_all(&out).unwrap();
    }
}

/// The Rust texts are the pinned toolchain's (23 section 8.4): with the fake
/// toolchain the script copies them into each product, prints what it took,
/// and a toolchain that is not the channel of rust-toolchain.toml, or has not
/// the texts, or a crate from a registry or git, stops it with a message,
/// before anything is arranged.
#[test]
fn dist_products_takes_the_rust_texts_from_the_pinned_toolchain_and_refuses_a_registry_crate() {
    let tmp = fresh("products-rust");
    let repo = products_repo("products-rust-repo");
    let cross = tmp.join("cross");
    let out = tmp.join("products");
    fake_cross_outputs(&cross, &short_head(&repo));
    let args = [
        "--os",
        "all",
        "--from",
        cross.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ];
    let channel = pinned_channel();
    let fake = fake_rust(&repo);
    // The good toolchain: the three texts of each product are the fake's, the
    // script says what it took.
    let (code, stdout, stderr) = dist_products(&repo, &args);
    assert_eq!(code, 0, "{stderr}");
    for want in [
        format!("the Rust texts of rustc {channel} "),
        "COPYRIGHT-library.html and 2 licence texts; no registry crate".to_string(),
    ] {
        assert!(stdout.contains(&want), "{want}: {stdout}");
    }
    for os in ["linux", "windows", "macos"] {
        for name in RUST_TEXTS {
            assert_eq!(
                std::fs::read_to_string(out.join(os).join(RUST_TEXT_DIR).join(name)).unwrap(),
                fake_rust_text(name),
                "{os}: {name}"
            );
        }
        check_sums(&out.join(os));
    }
    std::fs::remove_dir_all(&out).unwrap();

    // What stops the script, and the message of each. The output directory is
    // never made. `good` puts the toolchain back after a case.
    let version = std::fs::read_to_string(fake.join("version.txt")).unwrap();
    let copyright = fake.join("sysroot/share/doc/rust/COPYRIGHT-library.html");
    let licences = fake.join("sysroot/share/doc/rust/licenses");
    let metadata = fake.join("metadata.json");
    let good_metadata = std::fs::read_to_string(&metadata).unwrap();
    let not_found = "has no share/doc/rust/COPYRIGHT-library.html or no licence text in share/doc/rust/licenses/";
    let refuse = |what: &str, want: &str| {
        let (code, stdout, stderr) = dist_products(&repo, &args);
        assert_eq!(code, 1, "{what}: {stdout}{stderr}");
        assert!(stderr.contains(want), "{what}: {want}: {stderr}");
        assert!(stderr.contains("dist-products: "), "{what}: {stderr}");
        assert!(!out.exists(), "{what}: the output directory was made");
    };
    // A wrong channel, also one that only starts like the pinned one.
    for (what, v) in [
        (
            "another channel",
            "rustc 1.0.0 (0123456789 2020-01-01)\n".to_string(),
        ),
        (
            "a longer version",
            format!("rustc {channel}0 (0123456789 2026-01-01)\n"),
        ),
        (
            "not rustc",
            format!("cargo {channel} (0123456789 2026-01-01)\n"),
        ),
    ] {
        std::fs::write(fake.join("version.txt"), &v).unwrap();
        refuse(
            what,
            &format!(
                "rustc is not the channel {channel} of rust-toolchain.toml ({})",
                v.trim_end()
            ),
        );
    }
    std::fs::write(fake.join("version.txt"), &version).unwrap();
    // The channel is read as TOML, as ci.yml reads it: single quotes, a comment
    // after the value and another order of keys are all the same channel; a
    // file with no channel, or one that is not TOML, is refused.
    let toolchain = repo.join("rust-toolchain.toml");
    let original = std::fs::read_to_string(&toolchain).unwrap();
    for text in [
        format!("[toolchain]\nchannel = '{channel}'\n"),
        format!("[toolchain]\nchannel = \"{channel}\"  # pinned\n"),
        format!("[toolchain]\ncomponents = []\nchannel=\"{channel}\"\n"),
    ] {
        std::fs::write(&toolchain, &text).unwrap();
        let (code, _, stderr) = dist_products(&repo, &args);
        assert_eq!(code, 0, "{text}: {stderr}");
        std::fs::remove_dir_all(&out).unwrap();
    }
    for text in ["[toolchain]\ncomponents = []\n", "this is not TOML =\n"] {
        std::fs::write(&toolchain, text).unwrap();
        refuse(
            "no channel",
            "dist-products: no channel in rust-toolchain.toml",
        );
    }
    std::fs::write(&toolchain, &original).unwrap();
    // The copyright file: missing, empty, or a link.
    std::fs::remove_file(&copyright).unwrap();
    refuse("no copyright file", not_found);
    std::fs::write(&copyright, b"").unwrap();
    refuse("an empty copyright file", not_found);
    std::fs::remove_file(&copyright).unwrap();
    std::os::unix::fs::symlink("licenses/MIT.txt", &copyright).unwrap();
    refuse("a copyright file that is a link", not_found);
    std::fs::remove_file(&copyright).unwrap();
    std::fs::write(&copyright, fake_rust_text("COPYRIGHT-library.html")).unwrap();
    // The licence texts: none, or only empty ones.
    let keep: Vec<(PathBuf, Vec<u8>)> = std::fs::read_dir(&licences)
        .unwrap()
        .map(|e| {
            let p = e.unwrap().path();
            let b = std::fs::read(&p).unwrap();
            (p, b)
        })
        .collect();
    assert_eq!(keep.len(), 2);
    for (p, _) in &keep {
        std::fs::write(p, b"").unwrap();
    }
    refuse("empty licence texts", not_found);
    for (p, _) in &keep {
        std::fs::remove_file(p).unwrap();
    }
    refuse("no licence text", not_found);
    std::fs::remove_dir(&licences).unwrap();
    refuse("no licence directory", not_found);
    std::fs::create_dir(&licences).unwrap();
    for (p, b) in &keep {
        std::fs::write(p, b).unwrap();
    }
    // An entry of licenses/ that is not a non-empty regular file is named, also
    // when good texts remain: an empty file, a link, a directory.
    let empty = licences.join("Empty.txt");
    let link = licences.join("Link.txt");
    let dir = licences.join("sub");
    std::fs::write(&empty, b"").unwrap();
    refuse(
        "an empty text beside good ones",
        "has entries that are not non-empty regular files: Empty.txt (23 section 8.4)",
    );
    std::fs::remove_file(&empty).unwrap();
    std::os::unix::fs::symlink("MIT.txt", &link).unwrap();
    refuse(
        "a link beside good texts",
        "has entries that are not non-empty regular files: Link.txt (23 section 8.4)",
    );
    std::fs::remove_file(&link).unwrap();
    std::fs::create_dir(&dir).unwrap();
    refuse(
        "a directory beside good texts",
        "has entries that are not non-empty regular files: sub (23 section 8.4)",
    );
    std::fs::write(&empty, b"").unwrap();
    std::os::unix::fs::symlink("MIT.txt", &link).unwrap();
    refuse(
        "all three",
        "has entries that are not non-empty regular files: Empty.txt Link.txt sub (23 section 8.4)",
    );
    std::fs::remove_file(&empty).unwrap();
    std::fs::remove_file(&link).unwrap();
    std::fs::remove_dir(&dir).unwrap();
    // A name that is not plain never goes into a path of the product.
    for name in [".hidden", "a b.txt", "x;y.txt"] {
        let odd = licences.join(name);
        std::fs::write(&odd, b"a text\n").unwrap();
        refuse(
            name,
            "share/doc/rust/licenses/ of the toolchain has a file name that is not plain",
        );
        std::fs::remove_file(&odd).unwrap();
    }
    // A package that is not a path package: named, with its version and source.
    std::fs::write(
        &metadata,
        r#"{"packages":[{"name":"cirka","version":"0.0.0","source":null},{"name":"anyhow","version":"1.2.3","source":"registry+https://example.invalid/index"},{"name":"tool","version":"0.4.0","source":"git+https://example.invalid/tool.git#0123456789"}]}"#,
    )
    .unwrap();
    refuse(
        "a crate from a registry and one from git",
        "packages that are not path packages: anyhow 1.2.3 (registry+https://example.invalid/index); \
         tool 0.4.0 (git+https://example.invalid/tool.git#0123456789). Their licence texts are not collected",
    );
    std::fs::write(&metadata, "this is not JSON").unwrap();
    refuse(
        "metadata that is not JSON",
        "the output of cargo metadata cannot be read",
    );
    std::fs::write(&metadata, r#"{"workspace":[]}"#).unwrap();
    refuse(
        "metadata without packages",
        "the output of cargo metadata cannot be read",
    );
    std::fs::remove_file(&metadata).unwrap();
    refuse(
        "cargo that fails",
        "cargo metadata --locked --offline failed",
    );
    std::fs::write(&metadata, &good_metadata).unwrap();
    // Back to the good toolchain: the run passes again.
    let (code, _, stderr) = dist_products(&repo, &args);
    assert_eq!(code, 0, "{stderr}");
}

/// The Rust texts and the check of the toolchain come before any build: with
/// a wrong channel and no `--from`, a fake `docker` is never called.
#[test]
fn dist_products_checks_the_toolchain_before_it_builds_anything() {
    let tmp = fresh("products-rust-first");
    let repo = products_repo("products-rust-first-repo");
    let bin = fake_docker_for_products(&tmp);
    let log = tmp.join("docker.log");
    let out = tmp.join("products");
    std::fs::write(
        fake_rust(&repo).join("version.txt"),
        "rustc 1.0.0 (0123456789 2020-01-01)\n",
    )
    .unwrap();
    let (code, _, stderr) = dist_products_env(
        &repo,
        Some(&bin),
        &["--os", "all", "--out", out.to_str().unwrap()],
        &[("FAKE_DOCKER_LOG", log.as_path())],
    );
    assert_eq!(code, 1, "{stderr}");
    assert!(stderr.contains("rustc is not the channel"), "{stderr}");
    assert!(!log.exists(), "docker was called");
    assert!(!out.exists());
    // The script reads the channel from the file, and runs the two tools.
    let script = read("scripts/dist-products.sh");
    for want in [
        "rust-toolchain.toml",
        "rustc --version",
        "rustc --print sysroot",
        "cargo metadata --locked --offline --format-version 1",
    ] {
        assert!(script.contains(want), "dist-products.sh lacks {want:?}");
    }
}

/// A `docker` on PATH that logs its arguments and makes what the `docker cp`
/// of the four builds (linux, windows-mingw, macos-runtime and windows-z3)
/// would copy out, windows-mingw's `/rt` included, and windows-z3's
/// z3-build.txt with `$FAKE_Z3_STATUS` (default `built`).
fn fake_docker_for_products(dir: &Path) -> PathBuf {
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let fake = bin.join("docker");
    cirka_integration::write_executable(
        &fake,
        r#"#!/bin/sh
echo "$*" >> "$FAKE_DOCKER_LOG"
case "$1" in
    build) ;;
    create) echo fakecid ;;
    cp) case "$2" in
        *:/rt)
            mkdir -p "$3/x86_64-pc-windows-msvc/debug" "$3/aarch64-apple-darwin/debug" "$3/x86_64-apple-darwin/debug"
            printf x > "$3/x86_64-pc-windows-msvc/cirka_rt.lib"
            printf x > "$3/x86_64-pc-windows-msvc/debug/cirka_rt.lib"
            for t in aarch64-apple-darwin x86_64-apple-darwin; do
                printf x > "$3/$t/libcirka_rt.a"
                printf x > "$3/$t/debug/libcirka_rt.a"
            done ;;
        *:/lib/cirka/rt)
            for f in "" debug/ pic/ pic-debug/; do
                mkdir -p "$3/x86_64-unknown-linux-gnu/$f"
                printf x > "$3/x86_64-unknown-linux-gnu/${f}libcirka_rt.a"
            done ;;
        *:/tests-win | *:/sdl3 | *:/moltenvk | *:/maps) mkdir -p "$3" ;;
        *:/z3-build.txt) printf '%s\n' "${FAKE_Z3_STATUS-built}" > "$3" ;;
        *) printf x > "$3" ;;
    esac ;;
    rm | rmi) ;;
    *) echo "unexpected: docker $*" >&2; exit 9 ;;
esac
"#,
        0o755,
    );
    bin
}

/// Without `--from` it builds through build-cross.sh only: the three systems
/// with the arguments of the plan (R4), the runtime of windows-mingw
/// through `windows-mingw --runtime`, and no Docker call that did not come
/// from build-cross.sh (a fake `docker` logs them).
#[test]
fn dist_products_builds_the_three_systems_through_build_cross() {
    let script = read("scripts/dist-products.sh");
    for want in [
        "build linux --out \"$cross/linux\"",
        "build windows-mingw --runtime --out \"$cross/windows-mingw\"",
        "build windows-z3 --out \"$cross/windows-z3\"",
        "build macos --runtime --sdk open --out \"$cross/macos\"",
        "scripts/build-cross.sh \"$@\"",
        "LC_ALL=C sort",
        "sha256sum -- \"$f\"",
        "cross=\"${from:-$root/docs/artifacts/cross}\"",
        "out=\"$root/docs/artifacts/products\"",
    ] {
        assert!(script.contains(want), "dist-products.sh lacks {want:?}");
    }
    // The scripts of the tree are executable.
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(root().join("scripts/dist-products.sh"))
            .unwrap()
            .permissions()
            .mode();
        assert!(mode & 0o111 != 0, "{mode:o}");
    }
    let tmp = fresh("products-build");
    let repo = products_repo("products-build-repo");
    let bin = fake_docker_for_products(&tmp);
    let log = tmp.join("docker.log");
    let out = tmp.join("products");
    let run = |args: &[&str]| {
        let _ = std::fs::remove_file(&log);
        let mut cmd = Command::new("bash");
        cmd.arg(repo.join("scripts/dist-products.sh"))
            .args(args)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env("GIT_CEILING_DIRECTORIES", repo.parent().unwrap())
            .env("FAKE_DOCKER_LOG", &log)
            .env("PATH", path_with_fake_rust(&repo, Some(&bin)));
        let r = cmd.output().unwrap();
        let calls: Vec<String> = std::fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect();
        (
            r.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&r.stderr).into_owned(),
            calls,
        )
    };
    let (code, stderr, calls) = run(&["--os", "all", "--out", out.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}\n{calls:?}");
    // Four builds of build-cross.sh (windows is windows-mingw, then z3 for
    // Windows, R6c), each `build`, `create`, the copies, `rm` and `rmi`;
    // nothing else (no build of the stage `rust`).
    let groups: Vec<&[String]> = {
        let starts: Vec<usize> = (0..calls.len())
            .filter(|&i| first_word(&calls[i]) == "build")
            .collect();
        assert_eq!(starts.len(), 4, "{calls:?}");
        (0..4)
            .map(|k| &calls[starts[k]..*starts.get(k + 1).unwrap_or(&calls.len())])
            .collect()
    };
    for (g, (dockerfile, rt_copies, target)) in groups.iter().zip([
        ("docker/Dockerfile.linux ", 0, "artifact"),
        ("docker/Dockerfile.windows-mingw ", 1, "artifact"),
        ("docker/Dockerfile.windows-mingw ", 0, "z3-artifact"),
        ("docker/Dockerfile.macos ", 1, "artifact"),
    ]) {
        let build = &g[0];
        assert!(build.contains(&format!("-f {dockerfile}")), "{build}");
        assert!(build.contains(&format!("--target {target} ")), "{build}");
        assert!(!build.contains("--target rust"), "{build}");
        assert_eq!(first_word(&g[1]), "create", "{g:?}");
        let n = g.len();
        assert_eq!(first_word(&g[n - 2]), "rm", "{g:?}");
        assert_eq!(first_word(&g[n - 1]), "rmi", "{g:?}");
        for c in &g[1..n - 2] {
            assert!(
                first_word(c) == "create" || first_word(c) == "cp",
                "{c} in {g:?}"
            );
        }
        assert_eq!(
            g.iter()
                .filter(|c| c.starts_with("cp fakecid:/rt "))
                .count(),
            rt_copies,
            "{dockerfile}: {g:?}"
        );
    }
    assert!(
        calls.iter().all(|c| !c.contains("cirka-products")),
        "{calls:?}"
    );
    // The products are there, for the three systems, complete (the fake z3
    // for Windows was built: its three files are in the windows product).
    for os in ["linux", "windows", "macos"] {
        let dir = out.join(os);
        let mut want = if os == "windows" {
            windows_product_files_with_z3()
        } else {
            product_files(os)
        };
        want.push("SHA256SUMS".to_string());
        want.sort();
        assert_eq!(files_under(&dir), want, "{os}");
        check_sums(&dir);
    }
    // One system: windows-mingw, then windows-z3.
    let (code, stderr, calls) = run(&["--os", "windows", "--out", out.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    let words: Vec<&str> = calls.iter().map(|c| first_word(c)).collect();
    assert_eq!(
        words,
        [
            "build", "create", "cp", "cp", "cp", "cp", "cp", "rm", "rmi", "build", "create", "cp",
            "cp", "cp", "cp", "rm", "rmi"
        ],
        "{calls:?}"
    );
    assert!(
        calls[0].contains("-f docker/Dockerfile.windows-mingw "),
        "{}",
        calls[0]
    );
    assert!(calls[6].starts_with("cp fakecid:/rt "), "{calls:?}");
    assert!(calls[9].contains("--target z3-artifact "), "{}", calls[9]);
    assert!(
        calls[9].contains("--build-arg Z3_WINDOWS=build "),
        "{}",
        calls[9]
    );
    // A z3 for Windows that was skipped: the product has no z3.
    let (code, stdout, calls) = {
        let _ = std::fs::remove_file(&log);
        let r = Command::new("bash")
            .arg(repo.join("scripts/dist-products.sh"))
            .args(["--os", "windows", "--out", out.to_str().unwrap()])
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env("GIT_CEILING_DIRECTORIES", repo.parent().unwrap())
            .env("FAKE_DOCKER_LOG", &log)
            .env("FAKE_Z3_STATUS", "skipped")
            .env("PATH", path_with_fake_rust(&repo, Some(&bin)))
            .output()
            .unwrap();
        (
            r.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&r.stdout).into_owned(),
            std::fs::read_to_string(&log).unwrap_or_default(),
        )
    };
    assert_eq!(code, 0, "{stdout}\n{calls}");
    assert!(
        stdout.contains(
            "windows: z3 for Windows was not built (skipped): the Windows archive has no z3"
        ),
        "{stdout}"
    );
    let mut want = product_files("windows");
    want.push("SHA256SUMS".to_string());
    want.sort();
    assert_eq!(files_under(&out.join("windows")), want);
}

/// The text of `dist-products.sh` runs no `docker` command: only
/// `build-cross.sh` knows the images (its comments may name them).
#[test]
fn dist_products_runs_no_docker_command() {
    let script = read("scripts/dist-products.sh");
    for (n, line) in script.lines().enumerate() {
        if line.trim_start().starts_with('#') {
            continue;
        }
        assert!(
            !line.to_lowercase().contains("docker"),
            "dist-products.sh line {}: {line}",
            n + 1
        );
    }
}

// ---- `ci-z3` (FEAT-0347, unit R6b) ----
//
// The control line `ci-z3: <version>` makes the test jobs use the pinned Linux
// z3 (scripts/ci-z3.py, tests in tests/dist.rs) for the proof tests of the
// `cirkalang-rest` shard (`tests/achc/verify` does not exist yet).

#[test]
fn ci_z3_is_the_version_and_empty_without_the_line() {
    for shards in [
        "ci-shards: lint,misc,unit,cirkalang-rest",
        "ci-shards: cirkalang-rest",
        "ci-shards: all",
        "",
    ] {
        let msg = format!("x\nci-z3: 4.8.16\n{shards}");
        let p = plan(&msg, "ci/lane-x").unwrap_or_else(|e| panic!("{shards}: {e}"));
        assert_eq!(p["z3"], "4.8.16", "{shards}");
        assert_eq!(p["tests"], "1", "{shards}");
    }
    // Spaces around the value do not matter; `none` and an empty value are no
    // request.
    assert_eq!(plan("ci-z3:   4.8.16  ", "ci/run").unwrap()["z3"], "4.8.16");
    for none in ["ci-z3: none", "ci-z3:", "ci-z3: NONE"] {
        assert_eq!(plan(none, "ci/run").unwrap()["z3"], "", "{none}");
    }
    // Without the line the output is there and empty; nothing else changes.
    let p = plan("test commit", "ci/lane-x").unwrap();
    assert_eq!(p["z3"], "");
    assert_eq!(p["parallel"], "3");
    let with = plan("ci-z3: 4.8.16", "ci/lane-x").unwrap();
    for k in [
        "matrix", "parallel", "early", "tests", "full", "cross", "dist",
    ] {
        assert_eq!(with[k], p[k], "{k}");
    }
    // The line is in the run's filter-free plan too: `full` stays true.
    assert_eq!(with["full"], "true");
}

#[test]
fn ci_z3_refuses_a_version_that_is_malformed() {
    // Four numbers are one too many (built here, so that no line of the file
    // holds a dotted quad).
    let four = ["4", "8", "16", "1"].join(".");
    for v in [
        four.as_str(),
        "4.8",
        "4",
        "v4.8.16",
        "4.8.x",
        "04.8.16",
        "4,8,16",
        "latest",
        "4.8.16-1",
        "4.8.16 4.8.15",
        "4..16",
    ] {
        let msg = format!("ci-z3: {v}\nci-shards: cirkalang-rest");
        let e = plan(&msg, "ci/run").unwrap_err();
        assert!(
            e.contains("ci-z3") && e.contains("not a version"),
            "{v}: {e}"
        );
    }
}

#[test]
fn ci_z3_refuses_a_version_without_a_linux_archive_in_the_pins() {
    let pins = read("dist/pins.toml");
    assert!(pins.contains("[z3-4.8.16.linux-x86_64]"));
    // 4.8.12 is the image's, in the group [z3]; 4.8.17 is [z3-complete]: the
    // tables of the form [z3-<version>.linux-x86_64] are the ones that count.
    for v in ["4.8.99", "4.8.15", "4.8.12", "4.8.17", "5.0.0", "0.0.0"] {
        let msg = format!("ci-z3: {v}\nci-shards: cirkalang-rest");
        let e = plan(&msg, "ci/run").unwrap_err();
        assert!(
            e.contains(&format!("[z3-{v}.linux-x86_64]")) && e.contains("dist/pins.toml"),
            "{v}: {e}"
        );
    }
}

#[test]
fn ci_z3_is_refused_with_bless_and_without_a_shard_that_starts_z3() {
    let e = plan(
        "ci-z3: 4.8.16\nci-mode: bless\nci-shards: cirkalang-rest",
        "ci/run",
    )
    .unwrap_err();
    assert!(e.contains("ci-z3") && e.contains("bless"), "{e}");
    // `all` in bless mode has the shard too: the mode is what is refused.
    let e = plan("ci-z3: 4.8.16\nci-mode: bless", "ci/run").unwrap_err();
    assert!(e.contains("ci-z3") && e.contains("bless"), "{e}");
    // A run whose test shards start no z3: the line would do nothing.
    let bench_alone = format!("ci-z3: 4.8.16\nci-bench: {BENCH_SHA}");
    for msg in [
        "ci-z3: 4.8.16\nci-shards: achc-run",
        "ci-z3: 4.8.16\nci-shards: achc-run,achc-diff,achc-rest,runtime,apps",
        "ci-z3: 4.8.16\nci-shards: lint",
        "ci-z3: 4.8.16\nci-shards: none\nci-cross: linux",
        // The speed comparison alone has the lint and nothing else.
        bench_alone.as_str(),
    ] {
        let e = plan(msg, "ci/run").unwrap_err();
        // The message names the four shards that start z3.
        assert!(
            e.contains("ci-z3")
                && ["unit", "misc", "cirkalang-run", "cirkalang-rest"]
                    .iter()
                    .all(|s| e.contains(s)),
            "{msg}: {e}"
        );
    }
    // Each of the four shards alone is enough (`unit` and `misc` start z3
    // through cirka-smt, cirkalang-check, tests/bench.rs and the harness;
    // `cirkalang-run` through the `-- requires: z3` cases and the contracts).
    for shard in ["unit", "misc", "cirkalang-run", "cirkalang-rest"] {
        let p = plan(&format!("ci-z3: 4.8.16\nci-shards: {shard}"), "ci/run").unwrap();
        assert_eq!(p["z3"], "4.8.16", "{shard}");
    }
    // The comparison's shards, and `all`.
    let p = plan(
        "ci-z3: 4.8.16\nci-shards: lint,misc,unit,cirkalang-run,cirkalang-rest",
        "ci/run",
    )
    .unwrap();
    assert_eq!(p["z3"], "4.8.16");
    assert_eq!(plan("ci-z3: 4.8.16", "ci/run").unwrap()["z3"], "4.8.16");
    // With a shard beside the speed comparison it is accepted.
    let p = plan(
        &format!("ci-z3: 4.8.16\nci-bench: {BENCH_SHA}\nci-shards: cirkalang-run"),
        "ci/run",
    )
    .unwrap();
    assert_eq!(p["z3"], "4.8.16");
}

/// Every `.rs` file under `dir` (no link is followed; `target` is skipped).
fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let Ok(t) = e.file_type() else { continue };
        let p = e.path();
        if t.is_dir() && e.file_name() != "target" && e.file_name() != "node_modules" {
            rust_files(&p, out);
        } else if t.is_file() && p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// The text of the step of the workflow that starts at `head` (its `- name:`
/// line): up to the next step of the same job.
fn step_of<'a>(ci: &'a str, head: &str) -> &'a str {
    let at = ci.find(head).unwrap_or_else(|| panic!("no step {head}"));
    let rest = &ci[at + head.len()..];
    let end = rest.find("\n      - ").map_or(rest.len(), |i| i + 1);
    &rest[..end]
}

#[test]
fn the_test_job_fetches_the_pinned_z3_before_it_runs_anything_in_the_container() {
    let ci = read(".github/workflows/ci.yml");
    assert!(ci.contains("z3: ${{ steps.plan.outputs.z3 }}"));
    let head = "      - name: Fetch the pinned z3 (ci-z3)\n";
    assert_eq!(ci.matches(head).count(), 1);
    let step = step_of(&ci, head);
    assert!(step.contains("if: needs.plan.outputs.z3 != ''"), "{step}");
    assert!(step.contains("Z3: ${{ needs.plan.outputs.z3 }}"), "{step}");
    assert!(
        step.contains("python3 -I scripts/ci-z3.py \"$Z3\" \"$RUNNER_TEMP/cirka-z3\""),
        "{step}"
    );
    assert!(
        step.contains("echo \"CIRKA_Z3_DIR=$RUNNER_TEMP/cirka-z3\" >> \"$GITHUB_ENV\""),
        "{step}"
    );
    assert!(!step.contains("continue-on-error"), "{step}");
    // It is a step of the test job, before the first `ci-docker.sh run` and
    // before the steps that check and run.
    let start = ci.find("\n  test:\n").expect("the test job");
    let end = ci[start..].find("\n  cross:\n").expect("the cross job") + start;
    let job = &ci[start..end];
    let at = job.find(head).expect("in the test job");
    let first_run = job.find("scripts/ci-docker.sh run").unwrap();
    assert!(
        at < first_run,
        "the step comes after a run in the container"
    );
    for later in [
        "      - name: Check that nothing is recompiled\n",
        "      - name: Run ${{ matrix.name }}\n",
    ] {
        assert!(at < job.find(later).unwrap(), "{later}");
    }
    // No other step sets CIRKA_Z3_DIR or CIRKA_Z3.
    assert_eq!(ci.matches("CIRKA_Z3_DIR=").count(), 1);
    assert!(!ci.contains("CIRKA_Z3: "), "a job-wide CIRKA_Z3");
    // The step is not continue-on-error, and no step is.
    for line in ci.lines() {
        assert!(
            !line.trim_start().starts_with("continue-on-error"),
            "{line}"
        );
    }
    // The nothing-is-recompiled check runs in the container with CIRKA_Z3
    // set: no Rust source names the variable in `env!`, `option_env!` or
    // `rerun-if-env-changed`, so cargo's fingerprints do not depend on it.
    let mut files = vec![];
    for top in ["crates", "tests", "lib", "examples", "apps", "selfhost"] {
        rust_files(&root().join(top), &mut files);
    }
    assert!(files.len() > 100, "{} files", files.len());
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap_or_default();
        for (n, line) in text.lines().enumerate() {
            if line.contains("CIRKA_Z3") && !line.trim_start().starts_with("//") {
                assert!(
                    !line.contains("env!(") && !line.contains("rerun-if-env-changed"),
                    "{}:{}: {line}",
                    f.display(),
                    n + 1
                );
            }
        }
    }
}

#[test]
fn the_test_step_prints_the_z3_the_tests_use_before_the_commands_of_the_shard() {
    let ci = read(".github/workflows/ci.yml");
    let step = step_of(&ci, "      - name: Run ${{ matrix.name }}\n");
    let print = step
        .find("\"${CIRKA_Z3:-z3}\" --version")
        .expect("the version print");
    assert!(
        step.contains("echo \"ci-z3: CIRKA_Z3=${CIRKA_Z3:-unset,"),
        "{step}"
    );
    // Inside the container, into the shard's log, before the while loop.
    assert!(
        step.contains("scripts/ci-docker.sh run bash -c '"),
        "{step}"
    );
    assert!(
        step.contains("tee -a \"$RUNNER_TEMP/ci-logs/$SHARD.log\""),
        "{step}"
    );
    assert!(
        print < step.find("while IFS= read -r cmd").unwrap(),
        "{step}"
    );
    // With the line, a z3 that does not run fails the step; without it, the
    // print is only information.
    assert!(step.contains("Z3: ${{ needs.plan.outputs.z3 }}"), "{step}");
    assert!(step.contains("if [ -n \"$Z3\" ]; then"), "{step}");
    assert!(step.contains("exit 1"), "{step}");
    // And the version it prints is the one asked for (`Z3 version 4.8.16 - 64
    // bit`), from the same print that goes to the shard's log.
    assert!(
        step.contains("\"$RUNNER_TEMP/ci-logs/$SHARD.log\" \"$z3print\""),
        "{step}"
    );
    assert!(
        step.contains("grep -qF \"Z3 version $Z3 \" \"$z3print\""),
        "{step}"
    );
    assert!(
        step.contains("::error::the z3 of ci-z3 does not print Z3 version $Z3"),
        "{step}"
    );
    // The line the counts step forbids in a skip line is not one: it has no
    // word `skipped`.
    assert!(!step.contains("skipped"), "{step}");
}

/// Runs `scripts/ci-docker.sh run <cmd>` with a `docker` that logs each
/// argument on a line; `env` is set, `unset` removed. Returns the status,
/// stderr and the arguments of the one call of docker (empty when none).
fn ci_docker_run(name: &str, env: &[(&str, &str)], unset: &[&str]) -> (i32, String, Vec<String>) {
    let dir = fresh(name);
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let log = dir.join("docker.log");
    // Started at once by ci-docker.sh: the test process never opens it
    // (BUG-0355).
    cirka_integration::write_executable(
        &bin.join("docker"),
        "#!/bin/sh\nprintf '%s\\n' \"$@\" >> \"$FAKE_DOCKER_LOG\"\n",
        0o755,
    );
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut cmd = Command::new("bash");
    cmd.arg(root().join("scripts/ci-docker.sh"))
        .args(["run", "true"])
        .env("PATH", path)
        .env("FAKE_DOCKER_LOG", &log)
        .env("CI_CARGO_REGISTRY", dir.join("registry"))
        .env_remove("CIRKA_DOCKER_MEMORY")
        .env_remove("CIRKA_Z3")
        .env_remove("CIRKA_Z3_DIR");
    for k in unset {
        cmd.env_remove(k);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    let args = std::fs::read_to_string(&log)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        args,
    )
}

#[test]
fn ci_docker_mounts_the_z3_read_only_and_names_it_only_with_ci_z3_dir() {
    use std::os::unix::fs::PermissionsExt;
    let dir = fresh("z3dir");
    let good = dir.join("cirka-z3");
    std::fs::create_dir_all(&good).unwrap();
    std::fs::write(good.join("z3"), "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(good.join("z3"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let mount = format!("{}:/opt/cirka-z3:ro", good.display());
    let (code, stderr, args) =
        ci_docker_run("z3a", &[("CIRKA_Z3_DIR", good.to_str().unwrap())], &[]);
    assert_eq!(code, 0, "{stderr}");
    let at = args
        .iter()
        .position(|a| *a == mount)
        .unwrap_or_else(|| panic!("{args:?}"));
    assert_eq!(args[at - 1], "-v", "{args:?}");
    let e = args
        .iter()
        .position(|a| a == "CIRKA_Z3=/opt/cirka-z3/z3")
        .expect("the variable");
    assert_eq!(args[e - 1], "-e", "{args:?}");
    // The checkout is still mounted, and the command still runs.
    assert!(args.iter().any(|a| a.ends_with(":/work")), "{args:?}");
    assert_eq!(args.last().map(String::as_str), Some("true"), "{args:?}");
    // Without the variable, and with an empty one: neither the mount nor the
    // name; a CIRKA_Z3 of the host is not passed on either.
    for (what, env) in [
        ("unset", vec![("CIRKA_Z3", "/host/z3")]),
        (
            "empty",
            vec![("CIRKA_Z3_DIR", ""), ("CIRKA_Z3", "/host/z3")],
        ),
    ] {
        let (code, stderr, args) = ci_docker_run("z3b", &env, &[]);
        assert_eq!(code, 0, "{what}: {stderr}");
        assert!(!args.is_empty(), "{what}: docker was not called");
        assert!(
            !args
                .iter()
                .any(|a| a.contains("/opt/cirka-z3") || a.contains("CIRKA_Z3")),
            "{what}: {args:?}"
        );
    }
    // A directory that cannot be mounted as it is, or has no z3: status 2,
    // and docker is not called.
    let empty = dir.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let not_exec = dir.join("not-exec");
    std::fs::create_dir_all(&not_exec).unwrap();
    std::fs::write(not_exec.join("z3"), "x").unwrap();
    std::fs::set_permissions(not_exec.join("z3"), std::fs::Permissions::from_mode(0o644)).unwrap();
    let z3_dir_named_z3 = dir.join("dirz3");
    std::fs::create_dir_all(z3_dir_named_z3.join("z3")).unwrap();
    for (what, value, want) in [
        ("relative", "cirka-z3".to_string(), "absolute"),
        ("colon", format!("{}:/etc", good.display()), "':'"),
        ("comma", format!("{},readonly", good.display()), "','"),
        ("space", format!("{} x", good.display()), "a space"),
        ("no z3", empty.display().to_string(), "no executable z3"),
        (
            "not executable",
            not_exec.display().to_string(),
            "no executable z3",
        ),
        (
            "a directory named z3",
            z3_dir_named_z3.display().to_string(),
            "no executable z3",
        ),
        (
            "absent",
            dir.join("absent").display().to_string(),
            "no executable z3",
        ),
    ] {
        let (code, stderr, args) = ci_docker_run("z3c", &[("CIRKA_Z3_DIR", value.as_str())], &[]);
        assert_eq!(code, 2, "{what}: {stderr}");
        assert!(stderr.contains(want), "{what}: {stderr}");
        assert!(args.is_empty(), "{what}: {args:?}");
    }
}

#[test]
fn ci_docker_sets_ci_z3_only_inside_the_block_of_ci_z3_dir() {
    let docker = read("scripts/ci-docker.sh");
    // The loop of plain variables does not name it.
    let for_line = docker
        .lines()
        .find(|l| l.trim_start().starts_with("for v in CIRKA_TEST_NOCAPTURE"))
        .expect("the loop");
    assert!(!for_line.contains("CIRKA_Z3"), "{for_line}");
    // Each line that names the solver or the mount is inside
    // `if [ -n "${CIRKA_Z3_DIR:-}" ]; then ... fi`.
    let open = docker
        .find("if [ -n \"${CIRKA_Z3_DIR:-}\" ]; then")
        .expect("the block");
    let close = docker[open..].find("\n        fi\n").expect("its end") + open;
    let block = &docker[open..close];
    assert!(
        block.contains("-v \"$CIRKA_Z3_DIR:/opt/cirka-z3:ro\""),
        "{block}"
    );
    assert!(block.contains("-e CIRKA_Z3=/opt/cirka-z3/z3"), "{block}");
    assert_eq!(docker.matches("-v \"$CIRKA_Z3_DIR").count(), 1);
    let outside = format!("{}{}", &docker[..open], &docker[close..]);
    for line in outside.lines() {
        assert!(
            line.trim_start().starts_with('#') || !line.contains("CIRKA_Z3"),
            "{line}"
        );
    }
    // It is a variable of CI only, like CIRKA_TEST_FILTER: not in the sample.
    assert!(!read(".env.sample").contains("CIRKA_Z3_DIR"));
    // The header says what it does.
    assert!(docker.contains("CIRKA_Z3_DIR"));
    assert!(docker.contains("read-only at /opt/cirka-z3"));
    // And names every character it refuses (the case of the block does).
    let header = &docker[..docker.find("set -euo pipefail").unwrap()];
    assert!(header.contains("`:`, a `,` or white space"), "{header}");
}

#[test]
fn the_docs_name_the_ci_z3_line_and_the_missing_achc_verify() {
    let testing = read("docs/design/10-testing.md");
    assert!(testing.contains("ci-z3: 4.8.16"));
    // The sentences of the first fix round: the key of the on-disk cache is
    // the query text, the comparison covers the four shards that start z3,
    // and a local comparison deletes `_build/` between the runs.
    assert!(testing.contains("`tests/achc/verify` はまだない"));
    assert!(testing.contains("鍵は問い合わせの文だけ"));
    assert!(testing.contains("2 回目の前に `_build/` を消す"));
    assert!(testing.contains("`ci-shards: lint,misc,unit,cirkalang-run,cirkalang-rest`"));
    assert!(!testing.contains("ソルバーのパス・大きさ・更新時刻・inode が入る"));
    assert!(testing.contains("`cirkalang_verify_libraries` (`lib/cirkalang` を証明する)"));
    let dist = read("docs/design/23-distribution.md");
    assert!(dist.contains("ci-z3: 4.8.16"));
    assert!(dist.contains("`-- requires: z3` のケースと契約の義務を持つ走らせるケース"));
    assert!(!dist.contains("今の証明の試験は `tests/cirkalang/verify` のものだけ"));
    assert!(dist.contains("`ci-shards: lint,misc,unit,cirkalang-run,cirkalang-rest`"));
    let planner = read("scripts/ci-plan.py");
    assert!(planner.contains("ci-z3: <version>"));
    assert!(planner.contains("the query text, not by the solver"));
    // The header of ci.yml lists the line like the others.
    let ci = read(".github/workflows/ci.yml");
    let header = &ci[..ci.find("\nname:").expect("the header ends at `name:`")];
    assert!(header.contains("#   ci-z3: <version>"), "{header}");
}

// ---- z3 for Windows (FEAT-0347, R6a) ----

/// The text of the stage `z3` of the mingw image (comments out): from its
/// `FROM` line to the one of `z3-artifact`.
fn z3_stage() -> String {
    let code = dockerfile_code(&read("docker/Dockerfile.windows-mingw"));
    let from = code.find("FROM llvm-mingw AS z3\n").expect("the stage z3");
    let to = code
        .find("FROM scratch AS z3-artifact\n")
        .expect("the stage z3-artifact");
    assert!(from < to, "z3 comes before z3-artifact");
    code[from..to].to_string()
}

/// The value of `key` in the table `[z3-4.8.16-source]` of `dist/pins.toml`,
/// as the text after `key = ` with the quotes taken off.
fn z3_source_pin(key: &str) -> String {
    let pins = read("dist/pins.toml");
    let section = pins
        .split("\n[")
        .find(|t| t.starts_with("z3-4.8.16-source]"))
        .expect("dist/pins.toml has [z3-4.8.16-source]");
    section
        .lines()
        .find_map(|l| l.strip_prefix(&format!("{key} = ")))
        .unwrap_or_else(|| panic!("`{key}` is missing in [z3-4.8.16-source]"))
        .trim()
        .trim_matches('"')
        .to_string()
}

fn is_lower_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The source pin (R6a): GitHub's archive of the tag, with the names that
/// GitHub gives it (`z3-<tag>.tar.gz`, one top directory `z3-<tag>`), the
/// size, the SHA-256 and the commit of the tag; a source pin has no
/// `<os>-<cpu>` table. The values are written in dist/pins.toml only.
#[test]
fn the_z3_source_pin_is_the_tag_archive_with_its_size_digest_and_commit() {
    let version = z3_source_pin("version");
    let release = z3_source_pin("release");
    assert_eq!(release, format!("z3-{version}"));
    let url = z3_source_pin("url");
    assert_eq!(
        url,
        format!("https://github.com/Z3Prover/z3/archive/refs/tags/{release}.tar.gz")
    );
    assert_eq!(z3_source_pin("file"), format!("z3-{release}.tar.gz"));
    assert_eq!(z3_source_pin("top"), format!("z3-{release}"));
    let size = z3_source_pin("size");
    assert!(
        !size.is_empty() && size.bytes().all(|b| b.is_ascii_digit()),
        "{size}"
    );
    let sha = z3_source_pin("sha256");
    assert!(is_lower_hex(&sha, 64), "{sha}");
    let commit = z3_source_pin("commit");
    assert!(is_lower_hex(&commit, 40), "{commit}");
    let pins = read("dist/pins.toml");
    assert!(
        !pins.contains("\n[z3-4.8.16-source."),
        "a source pin has no <os>-<cpu> table"
    );
    // The format comment says what a source pin is and how it reads in TOML.
    assert!(pins.contains("#   [<group>-source]"));
    assert!(pins.contains("`z3-4` -> `8` -> `16-source`"));
    // The image gets the values from build-cross.sh; they are not repeated.
    let docker = read("docker/Dockerfile.windows-mingw");
    for value in [&url, &sha, &commit] {
        assert!(
            !docker.contains(value.as_str()),
            "the image repeats {value}"
        );
    }
}

/// The stage `z3` (R6a) starts from llvm-mingw and comes after `artifact`,
/// and no stage up to `artifact` names z3, so `--target artifact`
/// (windows-mingw) builds and outputs what it did. The archive is fetched
/// over https only, and its size and SHA-256 are checked before anything
/// reads or unpacks it; the compilers are llvm-mingw's alone, with z3's
/// CMake options and `-static`; no Microsoft path; z3-build.txt has the three
/// statuses, and a failed configure or build does not stop the image.
#[test]
fn the_z3_stage_builds_z3_from_the_pinned_source_with_llvm_mingw_alone() {
    let file = "docker/Dockerfile.windows-mingw";
    let text = read(file);
    let st = stages(&text);
    let n = st.len();
    assert!(n >= 3, "{st:?}");
    assert_eq!(st[n - 3], ("scratch".to_string(), "artifact".to_string()));
    assert_eq!(st[n - 2], ("llvm-mingw".to_string(), "z3".to_string()));
    assert_eq!(
        st[n - 1],
        ("scratch".to_string(), "z3-artifact".to_string())
    );
    for (name, code) in stage_codes(file) {
        if name != "z3" && name != "z3-artifact" {
            assert!(
                !code.to_lowercase().contains("z3"),
                "{file}: the stage {name} names z3"
            );
        }
    }
    let stage = z3_stage();
    for want in [
        "ARG Z3_WINDOWS=build",
        "ARG Z3_SOURCE_URL=",
        "ARG Z3_SOURCE_SIZE=",
        "ARG Z3_SOURCE_SHA256=",
        "ARG Z3_SOURCE_TOP=",
        "ARG Z3_SOURCE_COMMIT=",
        r#"*) echo "Z3_WINDOWS is build or skip, not '${Z3_WINDOWS}'" >&2; exit 1 ;;"#,
        // Ubuntu's cmake, ninja and python3, installed as the other stages do.
        "&& apt-get install -y --no-install-recommends cmake ninja-build python3 \\",
        // The members: plain directories and files under the one top
        // directory, with LICENSE.txt, of the pinned commit.
        "m.isdir() or m.isfile()",
        "tops == [top] or sys.exit(",
        r#"lic = [m.name for m in ms if m.isfile() and m.name == top + "/LICENSE.txt"]"#,
        r#"got = t.pax_headers.get("comment")"#,
        "got == commit or sys.exit(",
        // The toolchain file: llvm-mingw's compilers, the sysroot's
        // libraries and headers, the system's programs.
        "'set(CMAKE_SYSTEM_NAME Windows)'",
        "'set(CMAKE_SYSTEM_PROCESSOR x86_64)'",
        "'set(CMAKE_C_COMPILER /opt/llvm-mingw/bin/x86_64-w64-mingw32-clang)'",
        "'set(CMAKE_CXX_COMPILER /opt/llvm-mingw/bin/x86_64-w64-mingw32-clang++)'",
        "'set(CMAKE_RC_COMPILER /opt/llvm-mingw/bin/x86_64-w64-mingw32-windres)'",
        "'set(CMAKE_FIND_ROOT_PATH /opt/llvm-mingw/x86_64-w64-mingw32)'",
        "'set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)'",
        "'set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)'",
        "'set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE ONLY)'",
        // z3's own build, of the executable alone.
        r#"if ( cmake -S "/z3/${Z3_SOURCE_TOP}" -B /z3/build -G Ninja \"#,
        "-DCMAKE_TOOLCHAIN_FILE=/z3/toolchain.cmake",
        "-DCMAKE_BUILD_TYPE=Release",
        "-DCMAKE_POLICY_VERSION_MINIMUM=3.5",
        "-DCMAKE_EXE_LINKER_FLAGS=-static",
        "-DZ3_BUILD_LIBZ3_SHARED=OFF",
        "-DZ3_ENABLE_EXAMPLE_TARGETS=OFF",
        "-DZ3_BUILD_DOCUMENTATION=OFF",
        "-DZ3_INCLUDE_GIT_HASH=OFF",
        "-DZ3_INCLUDE_GIT_DESCRIBE=OFF",
        "-DZ3_USE_LIB_GMP=OFF",
        "-DWARNINGS_AS_ERRORS=OFF",
        // libc++ of LLVM 23 keeps its transitive includes only on request.
        "-DCMAKE_CXX_FLAGS=-D_LIBCPP_KEEP_TRANSITIVE_INCLUDES_LLVM23 \\",
        // Ninja goes on past a failed job (`-k0`, no space), so that one run
        // shows every file that fails.
        "&& cmake --build /z3/build --target shell -- -k0 \\",
        "&& /opt/llvm-mingw/bin/x86_64-w64-mingw32-strip -o /z3/z3.exe /z3/build/z3.exe ) \\",
        "> /z3/build.log 2>&1; then \\",
        // The three statuses; the files only for `built`.
        "printf 'skipped\\n' > /out/z3-build.txt; \\",
        "cp /z3/z3.exe /out/z3.exe; \\",
        r#"cp "/z3/${Z3_SOURCE_TOP}/LICENSE.txt" /out/LICENSE.txt; \"#,
        // The patch note (R6c) beside them, for `built` only.
        "cp /z3/z3-patches.txt /out/z3-patches.txt; \\",
        "printf 'built\\n' > /out/z3-build.txt; \\",
        // The failed file: `failed`, `errors:`, the distinct error lines
        // (at most 300), the tail; the same lines in the image's log.
        "grep -E 'error:|^FAILED:|CMake Error' /z3/build.log | awk '!seen[$0]++' | head -n 300 > /z3/errors.txt; \\",
        "{ printf 'failed\\nerrors:\\n'; cat /z3/errors.txt; tail -n 200 /z3/build.log; } > /out/z3-build.txt; \\",
        "echo \"z3 build errors:\"; \\",
        "cat /z3/errors.txt; \\",
        // The patch step: four exact replacements, each old text once, each
        // entry (path, old, new, what) since R6c.
        "python3 -I -B -c 'import pathlib, sys; \\",
        r#"root, commit = pathlib.Path(sys.argv[1]), sys.argv[2]; \"#,
        r##"("src/math/lp/tail_matrix.h", pre + blk, pre + b"#ifdef Z3DEBUG\n" + blk + b"\n#endif", "ref_row and operator[] under #ifdef Z3DEBUG"), \"##,
        r#"("src/math/lp/static_matrix.h", b"v.m_matrix.get(v.m_row, v.m_col)", b"v.m_matrix.get_elem(v.m_row, v.m_col)", "get( -> get_elem("), \"#,
        r#"("src/math/lp/column_info.h", b"c.m_low_bound)", b"c.m_lower_bound)", "m_low_bound -> m_lower_bound"), \"#,
        r#"("src/math/lp/static_matrix_def.h", b"A.get_value_of_column_cell(col)", b"A.get_val(col)", "get_value_of_column_cell( -> get_val(")]; \"#,
        r#"for d, (p, o, n, w) in zip(data, patches) if d.count(o) != 1]; \"#,
        r#"bad and sys.exit("z3 source patch: " + "; ".join(bad)); \"#,
        r#"[(root / p).write_bytes(d.replace(o, n)) for d, (p, o, n, w) in zip(data, patches)]; \"#,
        // The note: the header with the commit and the number of entries,
        // then one line per entry, next to the source, not in /out.
        r#"(commit " + commit + ")."#,
        r#""The build used exactly " + str(len(patches)) + " replacements in that source, listed below.""#,
        "that no build instantiates and that newer clang rejects",
        r#""when the template is defined, so the program is what the source means.""#,
        r#""Every other file is unchanged. LICENSE.txt is the licence of z3.""#,
        r#"(root.parent / "z3-patches.txt").write_text("\n".join(head + ["  " + p + ": " + w for p, o, n, w in patches]) + "\n", encoding="utf-8"); \"#,
        r#"print("z3 source: " + str(len(patches)) + " patches applied")' \"#,
        r#""/z3/${Z3_SOURCE_TOP}" "${Z3_SOURCE_COMMIT}""#,
    ] {
        assert!(stage.contains(want), "the z3 stage lacks {want:?}");
    }
    assert_eq!(stage.matches("> /out/z3-build.txt").count(), 3, "{stage}");
    // Each of the four entries has its description: four 4-tuples.
    assert_eq!(stage.matches("(\"src/math/lp/").count(), 4, "{stage}");
    // The note is written once, by the patch step, and copied once, in the
    // `built` branch: after LICENSE.txt, before the status, before `else`.
    assert_eq!(stage.matches("z3-patches.txt").count(), 3, "{stage}");
    assert_eq!(stage.matches("/out/z3-patches.txt").count(), 1, "{stage}");
    let built = [
        stage.find("cp /z3/z3.exe /out/z3.exe;").unwrap(),
        stage
            .find(r#"cp "/z3/${Z3_SOURCE_TOP}/LICENSE.txt" /out/LICENSE.txt;"#)
            .unwrap(),
        stage
            .find("cp /z3/z3-patches.txt /out/z3-patches.txt;")
            .unwrap(),
        stage
            .find("printf 'built\\n' > /out/z3-build.txt;")
            .unwrap(),
        stage.find("    else \\\n").expect("the else of the build"),
    ];
    assert!(built.windows(2).all(|w| w[0] < w[1]), "{built:?}");
    // In the patch step: the check, the replacements, the note, the print.
    let patch = [
        stage
            .find("bad and sys.exit(\"z3 source patch: \"")
            .unwrap(),
        stage
            .find("[(root / p).write_bytes(d.replace(o, n))")
            .unwrap(),
        stage
            .find("(root.parent / \"z3-patches.txt\").write_text(")
            .unwrap(),
        stage
            .find("print(\"z3 source: \" + str(len(patches)) + \" patches applied\")")
            .unwrap(),
    ];
    assert!(patch.windows(2).all(|w| w[0] < w[1]), "{patch:?}");
    assert_eq!(stage.matches("apt-get install").count(), 1, "{stage}");
    // Two inline Pythons: the header check and the patch step.
    assert_eq!(stage.matches("python3 -I -B -c '").count(), 2, "{stage}");
    // The order of the fetch: https only, then the size, then the SHA-256,
    // then the members, then tar; `skip` leaves before any of it.
    let at = |s: &str| {
        stage
            .find(s)
            .unwrap_or_else(|| panic!("the z3 stage lacks {s:?}"))
    };
    let order = [
        at(r#"if [ "${Z3_WINDOWS}" = skip ]; then exit 0; fi;"#),
        at(r#"case "${Z3_SOURCE_URL}" in https://*) ;;"#),
        at(
            r#"curl --proto '=https' --proto-redir '=https' --tlsv1.2 -fsSL --retry 3 -o /z3/source.tar.gz "${Z3_SOURCE_URL}";"#,
        ),
        at(r#"test "$got" = "${Z3_SOURCE_SIZE}""#),
        at(r#"echo "${Z3_SOURCE_SHA256}  /z3/source.tar.gz" | sha256sum -c -"#),
        at(r#"t = tarfile.open(path, "r:gz")"#),
        at("tar -xzf /z3/source.tar.gz -C /z3 --no-same-owner --no-same-permissions;"),
        // The patches are made in the unpacked source, before the configure.
        at("python3 -I -B -c 'import pathlib, sys;"),
        at("cmake -S "),
    ];
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}");
    assert_eq!(stage.matches("curl ").count(), 1, "{stage}");
    assert_eq!(stage.matches("tar -x").count(), 1, "{stage}");
    for refused in [
        "wget",
        "git clone",
        "http://",
        "ADD ",
        "--insecure",
        " -k ",
        // No flag that changes how every template is parsed, and no -w.
        "-fdelayed-template-parsing",
        " -w ",
        "CMAKE_CXX_FLAGS=-w",
    ] {
        assert!(!stage.contains(refused), "the z3 stage has {refused:?}");
    }
    // Only llvm-mingw's compilers: every clang is its own, and no other is
    // named (the patch note's header says once, in prose, why a newer clang
    // needs the replacements).
    assert_eq!(stage.matches("newer clang rejects").count(), 1, "{stage}");
    assert_eq!(
        stage.matches("clang").count() - 1,
        stage
            .matches("/opt/llvm-mingw/bin/x86_64-w64-mingw32-clang")
            .count(),
        "{stage}"
    );
    for refused in [
        "gcc",
        "mingw32-g++",
        "-DCMAKE_C_COMPILER",
        "-DCMAKE_CXX_COMPILER",
        "CC=",
        "CXX=",
    ] {
        assert!(!stage.contains(refused), "the z3 stage has {refused:?}");
    }
    // No Microsoft toolchain, path or file.
    let lower = stage.to_lowercase();
    for refused in [
        "xwin",
        "msvc",
        "windows sdk",
        "windows kits",
        "/sdk",
        "vcruntime",
        "msvcp",
        "visual studio",
        "vcvars",
        "cl.exe",
        "link.exe",
        "lld-link",
    ] {
        assert!(!lower.contains(refused), "the z3 stage names {refused:?}");
    }
    // The artifact holds the outputs alone.
    let code = dockerfile_code(&text);
    let artifact = &code[code.find("FROM scratch AS z3-artifact\n").unwrap()..];
    assert!(artifact.contains("COPY --from=z3 /out/ /"), "{artifact}");
    assert_eq!(artifact.matches("COPY").count(), 1, "{artifact}");
    assert!(artifact.contains("ENTRYPOINT ["), "{artifact}");
}

/// The inline Python of the patch step of the stage `z3` (fix 1), cut out of
/// the Dockerfile the way Docker and the shell pass it: the text between the
/// single quotes after `-c`, with the line continuations joined.
fn z3_patch_python() -> String {
    let stage = z3_stage();
    let from = stage
        .find("python3 -I -B -c 'import pathlib, sys;")
        .expect("the patch step");
    let code = &stage[from + "python3 -I -B -c '".len()..];
    let end = code.find('\'').expect("the closing quote");
    code[..end].replace("\\\n", "")
}

/// The commit the patch step is given in the tests (as the stage passes
/// Z3_SOURCE_COMMIT): forty hex digits.
const Z3_TEST_COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

/// Runs the patch step on the tree `root` (which has `src/math/lp/...`;
/// the note goes to its parent, as /z3/z3-patches.txt beside /z3/<top>):
/// the exit code, stdout and stderr.
fn run_z3_patches(root: &Path) -> (i32, String, String) {
    let r = Command::new("python3")
        .args(["-I", "-B", "-c"])
        .arg(z3_patch_python())
        .arg(root)
        .arg(Z3_TEST_COMMIT)
        .output()
        .unwrap();
    (
        r.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&r.stdout).into_owned(),
        String::from_utf8_lossy(&r.stderr).into_owned(),
    )
}

/// The patch step of the stage `z3` (fixes 1 and 2) on excerpts of the four
/// files of z3 4.8.16: it makes the four replacements and says so; a second run finds
/// none of the old texts and fails with each path and its count; a file whose
/// old text occurs twice fails the step and changes no file. Since R6c it
/// writes the patch note beside the source (the header with the commit and
/// the number 4, then one line per entry), which the windows-z3 checker
/// accepts; a step that fails writes none.
#[test]
fn the_z3_patch_step_makes_four_exact_replacements_and_counts_them() {
    let tail_matrix = r##"#include "math/lp/lp_settings.h"
namespace lp {
template <typename T, typename X>
class tail_matrix
#ifdef Z3DEBUG
    : public matrix<T, X>
#endif
{
public:
    virtual ~tail_matrix() {}
    virtual bool is_dense() const = 0;
    struct ref_row {
        const tail_matrix & m_A;
        unsigned m_row;
        ref_row(const tail_matrix& m, unsigned row): m_A(m), m_row(row) {}
        T operator[](unsigned j) const { return m_A.get_elem(m_row, j);}
    };
    ref_row operator[](unsigned i) const { return ref_row(*this, i);}
};
}
"##;
    let static_matrix = "x = v.m_matrix.get(v.m_row, v.m_col);\n";
    let column_info = "m_lower_bound == c.m_low_bound) &&\n";
    let static_matrix_def = "            set(col.var(), m, A.get_value_of_column_cell(col));\n";
    let write_tree = |dir: &Path, static_matrix: &str| {
        let lp = dir.join("src/math/lp");
        std::fs::create_dir_all(&lp).unwrap();
        std::fs::write(lp.join("tail_matrix.h"), tail_matrix).unwrap();
        std::fs::write(lp.join("static_matrix.h"), static_matrix).unwrap();
        std::fs::write(lp.join("column_info.h"), column_info).unwrap();
        std::fs::write(lp.join("static_matrix_def.h"), static_matrix_def).unwrap();
    };
    let tmp = fresh("z3-patch");
    let src = tmp.join("z3-z3-4.8.16");
    write_tree(&src, static_matrix);
    let (code, out, err) = run_z3_patches(&src);
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, "z3 source: 4 patches applied\n");
    // The note: the header, a blank line, one line per entry in the order of
    // the list; nothing else is written next to the source.
    let note_path = tmp.join("z3-patches.txt");
    let note = std::fs::read_to_string(&note_path).unwrap();
    let want_note = format!(
        "libexec/z3.exe was built by this project from the source archive of the tag z3-4.8.16 of z3 (commit {Z3_TEST_COMMIT}).\n\
         The build used exactly 4 replacements in that source, listed below.\n\
         Each is in template code that no build instantiates and that newer clang rejects\n\
         when the template is defined, so the program is what the source means.\n\
         Every other file is unchanged. LICENSE.txt is the licence of z3.\n\
         \n  src/math/lp/tail_matrix.h: ref_row and operator[] under #ifdef Z3DEBUG\n  \
         src/math/lp/static_matrix.h: get( -> get_elem(\n  \
         src/math/lp/column_info.h: m_low_bound -> m_lower_bound\n  \
         src/math/lp/static_matrix_def.h: get_value_of_column_cell( -> get_val(\n"
    );
    assert_eq!(note, want_note);
    let entries: Vec<&str> = note.lines().filter(|l| l.starts_with("  ")).collect();
    assert_eq!(entries.len(), 4, "{note}");
    assert!(note.contains(&format!("exactly {} replacements", entries.len())));
    let mut names: Vec<String> = std::fs::read_dir(&*tmp)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["z3-patches.txt", "z3-z3-4.8.16"]);
    // The checker takes the note the step wrote.
    let d = fresh("z3-patch-check");
    std::fs::write(d.join("z3-build.txt"), "built\n").unwrap();
    std::fs::write(
        d.join("z3.exe"),
        pe(
            0x8664,
            3,
            &["KERNEL32.dll", "api-ms-win-crt-runtime-l1-1-0.dll"],
        ),
    )
    .unwrap();
    std::fs::write(d.join("LICENSE.txt"), "Z3\n\nMIT License\n").unwrap();
    std::fs::copy(&note_path, d.join("z3-patches.txt")).unwrap();
    let (code, out) = check_with_commit("windows-z3", &d, &[]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("z3-patches.txt: 4 replacements: src/math/lp/tail_matrix.h, "),
        "{out}"
    );
    let lp = src.join("src/math/lp");
    let got = std::fs::read_to_string(lp.join("tail_matrix.h")).unwrap();
    let (open, close) = ("    struct ref_row {", "return ref_row(*this, i);}\n");
    let want = tail_matrix.replace(open, &format!("#ifdef Z3DEBUG\n{open}"));
    let want = want.replace(close, &format!("{close}#endif\n"));
    assert_eq!(got, want);
    assert_eq!(
        std::fs::read_to_string(lp.join("static_matrix.h")).unwrap(),
        static_matrix.replace("v.m_matrix.get(", "v.m_matrix.get_elem(")
    );
    assert_eq!(
        std::fs::read_to_string(lp.join("column_info.h")).unwrap(),
        column_info.replace("c.m_low_bound", "c.m_lower_bound")
    );
    assert_eq!(
        std::fs::read_to_string(lp.join("static_matrix_def.h")).unwrap(),
        static_matrix_def.replace("A.get_value_of_column_cell(", "A.get_val(")
    );
    // A second run: the old texts are gone, and the note is not rewritten.
    std::fs::remove_file(&note_path).unwrap();
    let (code, out, err) = run_z3_patches(&src);
    assert_ne!(code, 0, "{out}");
    assert!(!note_path.exists());
    for f in [
        "tail_matrix.h",
        "static_matrix.h",
        "column_info.h",
        "static_matrix_def.h",
    ] {
        assert!(
            err.contains(&format!(
                "src/math/lp/{f}: the old text occurs 0 times, not once"
            )),
            "{err}"
        );
    }
    // An old text that occurs twice: nothing is written.
    let twice_tmp = fresh("z3-patch-twice");
    let twice = twice_tmp.join("z3-z3-4.8.16");
    write_tree(&twice, &format!("{static_matrix}{static_matrix}"));
    let (code, _, err) = run_z3_patches(&twice);
    assert_ne!(code, 0);
    assert!(!twice_tmp.join("z3-patches.txt").exists());
    assert!(
        err.contains("src/math/lp/static_matrix.h: the old text occurs 2 times, not once"),
        "{err}"
    );
    assert!(!err.contains("tail_matrix.h"), "{err}");
    assert_eq!(
        std::fs::read_to_string(twice.join("src/math/lp/tail_matrix.h")).unwrap(),
        tail_matrix
    );
    assert_eq!(
        std::fs::read_to_string(twice.join("src/math/lp/column_info.h")).unwrap(),
        column_info
    );
    assert_eq!(
        std::fs::read_to_string(twice.join("src/math/lp/static_matrix_def.h")).unwrap(),
        static_matrix_def
    );
}

/// `build-cross.sh windows-z3` (R6a) builds the stage `z3-artifact` of the
/// mingw image with the values of `[z3-4.8.16-source]`, the LLVM major and
/// the Rust channel (no commit, no runtime flag), and copies z3-build.txt,
/// then z3.exe, LICENSE.txt and z3-patches.txt (R6c) when it says `built`.
/// `--z3-windows skip`
/// reaches the build; `failed` and `skipped` copy z3-build.txt alone and
/// remove the files of an older run; another first line is an error.
#[test]
fn build_cross_builds_z3_for_windows_with_the_pin() {
    let tmp = fresh("z3-run");
    let out = tmp.join("out");
    let o = out.to_str().unwrap();
    let run = build_cross("script-z3", &["windows-z3", "--out", o], false);
    assert_eq!(run.code, 0, "{}", run.stderr);
    let words: Vec<&str> = run.calls.iter().map(|c| first_word(c)).collect();
    assert_eq!(
        words,
        ["build", "create", "cp", "cp", "cp", "cp", "rm", "rmi"],
        "{:?}",
        run.calls
    );
    let build = &run.calls[0];
    for want in [
        "-f docker/Dockerfile.windows-mingw ".to_string(),
        "--target z3-artifact ".to_string(),
        "--build-arg RUST_CHANNEL=".to_string(),
        "--build-arg LLVM_VERSION=".to_string(),
        "--build-arg Z3_WINDOWS=build ".to_string(),
        format!("--build-arg Z3_SOURCE_URL={} ", z3_source_pin("url")),
        format!("--build-arg Z3_SOURCE_SIZE={} ", z3_source_pin("size")),
        format!("--build-arg Z3_SOURCE_SHA256={} ", z3_source_pin("sha256")),
        format!("--build-arg Z3_SOURCE_TOP={} ", z3_source_pin("top")),
        format!("--build-arg Z3_SOURCE_COMMIT={} ", z3_source_pin("commit")),
    ] {
        assert!(build.contains(&want), "{want}: {build}");
    }
    for refused in ["CIRKA_COMMIT", "BUILD_RUNTIME", "--target artifact "] {
        assert!(!build.contains(refused), "{refused}: {build}");
    }
    let tag = build
        .split_whitespace()
        .skip_while(|w| *w != "-t")
        .nth(1)
        .unwrap();
    assert!(tag.starts_with("cirka-cross-windows-z3:"), "{tag}");
    for (i, f) in ["z3-build.txt", "z3.exe", "LICENSE.txt", "z3-patches.txt"]
        .iter()
        .enumerate()
    {
        assert!(
            run.calls[2 + i].starts_with(&format!("cp fakecid:/{f} ")),
            "{:?}",
            run.calls
        );
        assert!(out.join(f).is_file(), "{f}");
    }
    assert!(out.join("commit.txt").is_file());
    // windows-z3 passes no CIRKA_COMMIT and says nothing of a commit (fix 1),
    // also when git fails; linux passes none either and still says it.
    assert!(!run.stdout.contains("CIRKA_COMMIT"), "{}", run.stdout);
    assert!(
        !run.stdout.contains("build-cross: commit "),
        "{}",
        run.stdout
    );
    let nowhere = tmp.join("no-repository");
    let run = build_cross_env(
        "script-z3-nogit",
        &["windows-z3", "--out", o],
        false,
        &[("GIT_DIR", nowhere.to_str().unwrap())],
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(!run.stderr.contains("no commit from git"), "{}", run.stderr);
    assert!(
        !run.stderr.contains("achc will say unknown"),
        "{}",
        run.stderr
    );
    let linux = tmp.join("out-linux");
    let run = build_cross(
        "script-linux-commit",
        &["linux", "--out", linux.to_str().unwrap()],
        false,
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(
        run.stdout.contains("build-cross: commit "),
        "{}",
        run.stdout
    );
    assert!(run.stdout.contains(" (CIRKA_COMMIT)\n"), "{}", run.stdout);
    for args in [
        &["windows-z3", "--z3-windows", "skip"][..],
        &["--z3-windows=skip", "windows-z3"],
    ] {
        let mut a = args.to_vec();
        a.extend(["--out", o]);
        let run = build_cross_env(
            "script-z3-skip",
            &a,
            false,
            &[("FAKE_Z3_STATUS", "skipped")],
        );
        assert_eq!(run.code, 0, "{args:?}: {}", run.stderr);
        assert!(
            run.calls[0].contains("--build-arg Z3_WINDOWS=skip "),
            "{}",
            run.calls[0]
        );
        let words: Vec<&str> = run.calls.iter().map(|c| first_word(c)).collect();
        assert_eq!(
            words,
            ["build", "create", "cp", "rm", "rmi"],
            "{:?}",
            run.calls
        );
        assert!(
            run.stderr
                .contains("note: z3 for Windows was not built (skipped)"),
            "{}",
            run.stderr
        );
        assert!(out.join("z3-build.txt").is_file());
        // The files of the earlier `built` run are removed, the note too.
        for f in ["z3.exe", "LICENSE.txt", "z3-patches.txt"] {
            assert!(!out.join(f).exists(), "{f}");
        }
    }
    let run = build_cross_env(
        "script-z3-failed",
        &["windows-z3", "--out", o],
        false,
        &[("FAKE_Z3_STATUS", "failed")],
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(
        run.stderr
            .contains("note: z3 for Windows was not built (failed)"),
        "{}",
        run.stderr
    );
    assert_eq!(
        std::fs::read_to_string(out.join("z3-build.txt")).unwrap(),
        "failed\n"
    );
    let run = build_cross_env(
        "script-z3-odd",
        &["windows-z3", "--out", o],
        false,
        &[("FAKE_Z3_STATUS", "done")],
    );
    assert_eq!(run.code, 1, "{}", run.stderr);
    assert!(
        run.stderr
            .contains("the first line of z3-build.txt is 'done', not built, failed or skipped"),
        "{}",
        run.stderr
    );
}

/// `--z3-windows` takes build or skip, and only beside windows-z3, which
/// takes none of --runtime, --tests and --sdk: each is a usage error (2)
/// before docker is called.
#[test]
fn build_cross_refuses_bad_z3_windows_arguments() {
    for (args, why) in [
        (
            &["windows-z3", "--z3-windows", "maybe"][..],
            "--z3-windows is build or skip, not 'maybe'",
        ),
        (
            &["windows-z3", "--z3-windows="],
            "--z3-windows is build or skip, not ''",
        ),
        (
            &["windows-z3", "--z3-windows=BUILD"],
            "--z3-windows is build or skip, not 'BUILD'",
        ),
        (&["windows-z3", "--z3-windows"], "usage"),
        (
            &["windows-mingw", "--z3-windows", "skip"],
            "--z3-windows is for windows-z3 only",
        ),
        (
            &["linux", "--z3-windows=build"],
            "--z3-windows is for windows-z3 only",
        ),
        (
            &["windows-z3", "--runtime"],
            "windows-z3 takes neither --runtime nor --tests",
        ),
        (
            &["windows-z3", "--tests"],
            "windows-z3 takes neither --runtime nor --tests",
        ),
        (&["windows-z3", "--sdk", "open"], "--sdk is for macos only"),
    ] {
        let run = build_cross("script-z3-bad", args, false);
        assert_eq!(run.code, 2, "{args:?}: {}", run.stderr);
        assert!(run.calls.is_empty(), "{args:?}: {:?}", run.calls);
        assert!(run.stderr.contains(why), "{args:?}: {}", run.stderr);
    }
}

/// A tree of a test's own for build-cross.sh: the script, and
/// rust-toolchain.toml and the dev Dockerfile (the channel and the LLVM major
/// it reads) copied, with `pins` as its dist/pins.toml.
fn build_cross_tree(name: &str, pins: &str) -> Tmp {
    let dir = fresh(name);
    for rel in [
        "scripts/build-cross.sh",
        "rust-toolchain.toml",
        "Dockerfile",
    ] {
        let to = dir.join(rel);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(root().join(rel), &to).unwrap_or_else(|e| panic!("{rel}: {e}"));
    }
    std::fs::create_dir_all(dir.join("dist")).unwrap();
    std::fs::write(dir.join("dist/pins.toml"), pins).unwrap();
    dir
}

/// build-cross.sh windows-z3 stops before docker, with a message that names
/// the table, when `[z3-4.8.16-source]` is missing or one of its values is
/// malformed; the same tree with the real pin builds.
#[test]
fn build_cross_fails_on_a_missing_or_malformed_z3_pin() {
    let pins = read("dist/pins.toml");
    let at = pins
        .find("\n[z3-4.8.16-source]\n")
        .expect("the table [z3-4.8.16-source]")
        + 1;
    let end = at + pins[at..].find("\n\n").expect("the end of the table");
    let table = &pins[at..end];
    let with = |from: &str, to: &str| -> String {
        assert!(table.contains(from), "{from}");
        format!(
            "{}{}{}",
            &pins[..at],
            table.replacen(from, to, 1),
            &pins[end..]
        )
    };
    let url = z3_source_pin("url");
    let size = z3_source_pin("size");
    let sha = z3_source_pin("sha256");
    let commit = z3_source_pin("commit");
    let top = z3_source_pin("top");
    let cases = [
        (
            format!("{}{}", &pins[..at - 1], &pins[end..]),
            "no https url in [z3-4.8.16-source] of dist/pins.toml",
        ),
        (
            with(
                &format!("url = \"{url}\""),
                &format!("url = \"{}\"", url.replacen("https://", "http://", 1)),
            ),
            "no https url in [z3-4.8.16-source] of dist/pins.toml",
        ),
        (
            with(&format!("size = {size}"), "size = \"many\""),
            "no size in [z3-4.8.16-source] of dist/pins.toml",
        ),
        (
            with(
                &format!("sha256 = \"{sha}\""),
                &format!("sha256 = \"{}\"", &sha[1..]),
            ),
            "the sha256 in [z3-4.8.16-source] of dist/pins.toml is not 64 hex digits",
        ),
        (
            with(
                &format!("sha256 = \"{sha}\""),
                &format!("sha256 = \"{}\"", sha.to_uppercase()),
            ),
            "no sha256 in [z3-4.8.16-source] of dist/pins.toml",
        ),
        (
            with(
                &format!("commit = \"{commit}\""),
                &format!("commit = \"{}\"", &commit[..39]),
            ),
            "the commit in [z3-4.8.16-source] of dist/pins.toml is not 40 hex digits",
        ),
        (
            with(&format!("commit = \"{commit}\""), "commit = \"z3-4.8.16\""),
            "no commit in [z3-4.8.16-source] of dist/pins.toml",
        ),
        (
            with(&format!("top = \"{top}\""), "top = \"../z3\""),
            "no top (a plain directory name) in [z3-4.8.16-source] of dist/pins.toml",
        ),
    ];
    for (text, why) in cases {
        let tree = build_cross_tree("z3-pin", &text);
        let out = tree.join("out");
        let run = build_cross_script(
            &tree.join("scripts/build-cross.sh"),
            "script-z3-pin",
            &["windows-z3", "--out", out.to_str().unwrap()],
            false,
            &[],
        );
        assert_eq!(run.code, 1, "{why}: {}", run.stderr);
        assert!(run.calls.is_empty(), "{why}: {:?}", run.calls);
        assert!(run.stderr.contains(why), "{why}: {}", run.stderr);
    }
    let tree = build_cross_tree("z3-pin-ok", &pins);
    let out = tree.join("out");
    let run = build_cross_script(
        &tree.join("scripts/build-cross.sh"),
        "script-z3-pin-ok",
        &["windows-z3", "--out", out.to_str().unwrap()],
        false,
        &[],
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert!(
        run.calls[0].contains(&format!("--build-arg Z3_SOURCE_SHA256={sha} ")),
        "{}",
        run.calls[0]
    );
}

/// `ci-cross: windows-z3` (R6a) is a build of its own: no tests, no runtime,
/// 120 minutes, not in `all`. The workflow checks it with the windows-z3
/// checker with --allow-missing (R6c: a failed or skipped build is an error
/// annotation and a line of the summary, and the job succeeds so that the
/// dist job runs) and uploads `cross-windows-z3`, which the dist job reads.
#[test]
fn ci_cross_windows_z3_is_a_build_of_its_own_checked_with_allow_missing() {
    let p = plan("ci-cross: windows-z3\nci-shards: none", "ci/run").unwrap();
    assert_eq!(p["cross"], "windows-z3");
    assert_eq!(matrix_names(&p["cross_matrix"], "os"), ["windows-z3"]);
    assert_eq!(matrix_names(&p["cross_matrix"], "tests"), ["0"]);
    assert_eq!(matrix_names(&p["cross_matrix"], "runtime"), ["0"]);
    assert_eq!(matrix_names(&p["cross_matrix"], "sdk"), [""]);
    assert!(
        p["cross_matrix"].contains("\"timeout\":120"),
        "{}",
        p["cross_matrix"]
    );
    let p = plan(
        "ci-cross: windows-mingw, windows-z3\nci-shards: none",
        "ci/run",
    )
    .unwrap();
    assert_eq!(
        matrix_names(&p["cross_matrix"], "os"),
        ["windows-mingw", "windows-z3"]
    );
    let p = plan("ci-cross: all", "ci/run").unwrap();
    assert_eq!(p["cross"], "windows,macos");
    let planner = read("scripts/ci-plan.py");
    assert!(planner.contains("CROSS_Z3 = {\"windows-z3\": 120}"));
    assert!(planner.contains("`windows-z3` builds z3 for Windows"));
    let ci = read(".github/workflows/ci.yml");
    assert!(ci.contains("if [ \"$TARGET_OS\" = windows-z3 ]; then"));
    assert!(ci.contains("`windows-z3` (not in `all`, 120 minutes)"));
    assert!(ci.contains("name: cross-${{ matrix.os }}"));
    // The check step: the checker with --allow-missing, then the status; a
    // build that is not `built` is an error annotation and a line of the
    // step summary, and the step does not fail on it.
    let step_at = ci
        .find("      - name: Check the files\n")
        .expect("the check step");
    let step_end = step_at
        + ci[step_at..]
            .find("      - name: Summary\n")
            .expect("the step after it");
    let step: Vec<&str> = ci[step_at..step_end]
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .collect();
    let step = step.join("\n");
    let z3_at = step
        .find("if [ \"$TARGET_OS\" = windows-z3 ]; then")
        .unwrap();
    let z3 = &step[z3_at..z3_at + step[z3_at..].find("\n          fi\n").unwrap()];
    let want = [
        "python3 -I scripts/check-cross-artifacts.py windows-z3 \"$RUNNER_TEMP/cross/$TARGET_OS\" --allow-missing 2>&1 \\",
        "| tee \"$RUNNER_TEMP/cross-logs/check-$TARGET_OS.log\"",
        "z3_status=\"$(sed -n 1p \"$RUNNER_TEMP/cross/$TARGET_OS/z3-build.txt\")\"",
        "if [ \"$z3_status\" != built ]; then",
        "z3_line=\"z3 for Windows was not built ($z3_status); the Windows archive has no z3\"",
        "echo \"::error title=z3 for Windows::$z3_line\"",
        "echo \"$z3_line\" >> \"$GITHUB_STEP_SUMMARY\"",
        "exit",
    ];
    let at: Vec<usize> = want
        .iter()
        .map(|w| z3.find(w).unwrap_or_else(|| panic!("{w}: {z3}")))
        .collect();
    assert!(at.windows(2).all(|w| w[0] < w[1]), "{z3}");
    assert_eq!(z3.matches("--allow-missing").count(), 1, "{z3}");
    assert!(!z3.contains("exit 1"), "{z3}");
    // The step runs with pipefail: a checker that fails still fails it.
    assert!(step.contains("set -o pipefail"), "{step}");
    // The build step passes --z3-windows from the plan to the windows-z3 entry.
    assert!(ci.contains("      z3_windows: ${{ steps.plan.outputs.z3_windows }}\n"));
    assert!(ci.contains("      Z3_WINDOWS: ${{ needs.plan.outputs.z3_windows }}\n"));
    assert!(ci.contains(
        "          if [ \"$TARGET_OS\" = windows-z3 ]; then flags+=(--z3-windows \"$Z3_WINDOWS\"); fi\n"
    ));
    // The dist job reads cross-windows-z3 into cross/windows-z3.
    let dist = dist_job_lines().join("\n");
    assert!(
        dist.contains(
            "name: cross-windows-z3\n          path: ${{ runner.temp }}/cross/windows-z3\n"
        ),
        "{dist}"
    );
}

/// `ci-z3-windows: build|skip` (R6c): the output `z3_windows`, `build`
/// without the line; a bad value, and the line without `windows-z3` in
/// ci-cross, are refused. `skip` with `ci-dist: archives` is the skip path
/// end to end.
#[test]
fn ci_z3_windows_is_build_or_skip_and_only_beside_windows_z3() {
    for (msg, want) in [
        ("ci-cross: windows-z3\nci-shards: none", "build"),
        (
            "ci-cross: windows-z3\nci-z3-windows: build\nci-shards: none",
            "build",
        ),
        (
            "ci-cross: windows-z3\nci-z3-windows: skip\nci-shards: none",
            "skip",
        ),
        (
            "ci-cross: windows-z3\nci-z3-windows:   Skip  \nci-shards: none",
            "skip",
        ),
        (
            "ci-cross: windows-z3\nci-z3-windows:\nci-shards: none",
            "build",
        ),
        // Without windows-z3 and without the line: the default, unused.
        ("ci-shards: misc", "build"),
        ("ci-cross: linux\nci-shards: none", "build"),
    ] {
        let p = plan(msg, "ci/run").unwrap();
        assert_eq!(p["z3_windows"], want, "{msg}");
    }
    for bad in ["maybe", "builds", "skip build", "none", "0"] {
        let msg = format!("ci-cross: windows-z3\nci-z3-windows: {bad}\nci-shards: none");
        let e = plan(&msg, "ci/run").unwrap_err();
        assert!(
            e.contains(&format!("ci-z3-windows: '{bad}' (build or skip)")),
            "{bad}: {e}"
        );
    }
    for msg in [
        "ci-z3-windows: skip\nci-shards: misc",
        "ci-z3-windows: build\nci-shards: misc",
        "ci-cross: windows-mingw\nci-z3-windows: skip\nci-shards: none",
        "ci-cross: all\nci-z3-windows: skip",
        "ci-dist: archives from 123\nci-z3-windows: skip\nci-shards: misc",
    ] {
        let e = plan(msg, "ci/run").unwrap_err();
        assert!(
            e.contains("ci-z3-windows needs windows-z3 in ci-cross"),
            "{msg}: {e}"
        );
    }
    // The skip path, end to end: the four systems, the archives, skip.
    let msg = format!(
        "ci-cross: {DIST_SYSTEMS}\nci-dist: archives\nci-z3-windows: skip\nci-shards: none"
    );
    let p = plan(&msg, "ci/run").unwrap();
    assert_eq!(
        (p["dist"].as_str(), p["z3_windows"].as_str()),
        ("archives", "skip")
    );
    let planner = read("scripts/ci-plan.py");
    assert!(planner.contains("    ci-z3-windows: build|skip"));
    assert!(planner.contains("Z3_WINDOWS_VALUES = (\"build\", \"skip\")"));
    let ci = read(".github/workflows/ci.yml");
    assert!(ci.contains("#   ci-z3-windows: build|skip"));
}

/// The job `z3-windows` ("z3 for Windows", R6c) makes a run whose ci-cross
/// holds windows-z3 end red unless z3 for Windows was built: after the plan,
/// the cross job and the dist job, always, it downloads `cross-windows-z3`
/// and fails when the artifact is missing or its z3-build.txt does not say
/// `built`; a few minutes at most.
#[test]
fn the_z3_windows_job_fails_the_run_unless_z3_for_windows_was_built() {
    let ci = read(".github/workflows/ci.yml");
    let jobs = ci_jobs(&ci);
    let names: Vec<&str> = jobs.iter().map(|(n, _)| n.as_str()).collect();
    let at = names
        .iter()
        .position(|n| *n == "z3-windows")
        .expect("the job z3-windows");
    assert!(names.iter().position(|n| *n == "dist").unwrap() < at);
    let job = &jobs[at].1;
    let text = job.join("\n");
    for want in [
        "    name: z3 for Windows",
        "    needs: [plan, cross, dist]",
        "    if: ${{ always() && contains(format(',{0},', needs.plan.outputs.cross), ',windows-z3,') }}",
        "    runs-on: ubuntu-24.04",
        "    timeout-minutes: 5",
    ] {
        assert!(job.iter().any(|l| l == want), "{want}: {text}");
    }
    // A missing artifact fails the download step itself: no step of the
    // workflow is continue-on-error (the_test_job_fetches_the_pinned_z3_...).
    let get = position_of(job, "actions/download-artifact@");
    assert_eq!(job[get - 1].trim(), "- id: get");
    assert!(!text.contains("continue-on-error"), "{text}");
    assert_eq!(job[get + 1].trim(), "with:");
    assert_eq!(job[get + 2].trim(), "name: cross-windows-z3");
    assert_eq!(job[get + 3].trim(), "path: ${{ runner.temp }}/z3-windows");
    let check = position_of(job, "- name: Check that z3 for Windows was built");
    assert!(get < check);
    // It runs after a failed download too (not after a cancel), to name the cause.
    assert_eq!(job[check + 1].trim(), "if: ${{ !cancelled() }}");
    let step = job[check..].join("\n");
    let want = [
        "f=\"$RUNNER_TEMP/z3-windows/z3-build.txt\"",
        "if [ ! -f \"$f\" ]; then",
        "echo \"::error title=z3 for Windows::the artifact cross-windows-z3 (or its z3-build.txt) is missing: z3 for Windows was not built\"",
        "exit 1",
        "z3_status=\"$(sed -n 1p \"$f\")\"",
        "z3_status=\"$(printf '%s' \"$z3_status\" | tr -c 'A-Za-z0-9._-' '?' | cut -c1-40)\"",
        "if [ \"$z3_status\" != built ]; then",
        "echo \"::error title=z3 for Windows::z3 for Windows was not built ($z3_status); the Windows archive has no z3\"",
        "exit 1",
        "echo \"z3 for Windows was built\"",
    ];
    let mut from = 0;
    for w in want {
        let i = step[from..]
            .find(w)
            .unwrap_or_else(|| panic!("{w}: {step}"));
        from += i + w.len();
    }
    // Nothing else: no checkout, no cache, no Docker, no permissions.
    for refused in [
        "actions/checkout@",
        "actions/cache",
        "docker ",
        "permissions",
    ] {
        assert!(!text.contains(refused), "{refused}: {text}");
    }
    assert_eq!(text.matches("uses: ").count(), 1, "{text}");
    // The same SHA of download-artifact as the other jobs (one per action).
    let sha = |t: &str| -> Vec<String> {
        t.lines()
            .filter_map(|l| l.split("actions/download-artifact@").nth(1))
            .map(|r| r.split_whitespace().next().unwrap().to_string())
            .collect()
    };
    let mut all = sha(&ci);
    all.sort();
    all.dedup();
    assert_eq!(all.len(), 1, "{all:?}");
    // The docs: the job and the line in 10-testing section 6, the contract
    // of the release for R8 in 23 section 7.
    let testing = read("docs/design/10-testing.md");
    for want in [
        "**制御行 `ci-z3-windows: build|skip`**",
        "**ジョブ `z3-windows`** (「z3 for Windows」",
        "4 つの成果物 `linux`・`windows-mingw`・`windows-z3`・`macos-runtime`",
    ] {
        assert!(testing.contains(want), "10-testing.md lacks {want}");
    }
    let dist = read("docs/design/23-distribution.md");
    for want in [
        "公開のジョブは z3 の門 (上の `z3-windows` にあたるもの) に依存しない",
        "そのことをリリースノートに書き、`CIRKA_Z3`",
        "| `z3/PATCHES.txt` |",
    ] {
        assert!(dist.contains(want), "23-distribution.md lacks {want}");
    }
}

/// The checker's windows-z3 (R6a): its self-test cases (pinned here and run),
/// its options, and its lines on files made here.
#[test]
fn the_windows_z3_checker_checks_the_status_the_pe_and_the_license() {
    let script = read("scripts/check-cross-artifacts.py");
    for want in [
        "windows-z3 clean PE passes",
        "windows-z3 prints the sorted DLL list",
        "windows-z3 allows ucrtbase.dll and bcrypt.dll",
        "windows-z3 refuses MSVCP140.dll",
        "windows-z3 refuses VCRUNTIME140.dll",
        "windows-z3 refuses msvcrt.dll",
        "windows-z3 refuses libwinpthread-1.dll",
        "windows-z3 refuses libc++.dll",
        "windows-z3 refuses libunwind.dll",
        "windows-z3 refuses ucrtbased.dll",
        "windows-z3 refuses msvcr120.dll",
        "windows-z3 names a DLL outside the lists",
        "windows-z3 refuses a GUI program",
        "windows-z3 refuses an i386 PE",
        "windows-z3 needs KERNEL32.dll",
        "windows-z3 needs a UCRT DLL",
        "windows-z3 z3.exe that is no PE",
        "windows-z3 built without z3.exe fails",
        "windows-z3 built without LICENSE.txt fails",
        "windows-z3 LICENSE.txt without MIT License fails",
        "windows-z3 empty LICENSE.txt fails",
        // The patch note (R6c).
        "windows-z3 built prints the replacements of the note",
        "windows-z3 built without z3-patches.txt fails",
        "windows-z3 empty z3-patches.txt fails",
        "windows-z3 z3-patches.txt whose number disagrees with its lines fails",
        "windows-z3 z3-patches.txt with a larger number fails",
        "windows-z3 z3-patches.txt without the number fails",
        "windows-z3 z3-patches.txt without entries fails",
        "windows-z3 z3-patches.txt with a path outside src/ fails",
        "windows-z3 z3-patches.txt with .. in a path fails",
        "windows-z3 z3-patches.txt with an entry without a description fails",
        "windows-z3 z3-patches.txt that is not UTF-8 fails",
        "windows-z3 z3-patches.txt that is a link fails",
        "windows-z3 skipped with z3-patches.txt present fails",
        "windows-z3 failed with z3-patches.txt present fails",
        "windows-z3 failed fails without --allow-missing",
        "windows-z3 failed prints the stored log lines",
        "windows-z3 failed passes with --allow-missing",
        "windows-z3 skipped fails without --allow-missing",
        "windows-z3 skipped passes with --allow-missing",
        "windows-z3 failed with z3.exe present fails",
        "windows-z3 skipped with LICENSE.txt present fails",
        "windows-z3 bad status line fails",
        "windows-z3 status line with a carriage return fails",
        "windows-z3 status in capitals fails",
        "windows-z3 empty status file fails",
        "windows-z3 without z3-build.txt fails",
        "windows-z3 extra DLL {name!r} is a lower-case DLL name",
        "windows-z3 extra DLL {name!r} is not refused",
    ] {
        assert!(script.contains(want), "the self-test lacks {want:?}");
    }
    // The list of the extra DLLs starts empty: the first CI build measures them.
    assert!(script.contains("Z3_WINDOWS_EXTRA_DLLS = ()"));
    let r = Command::new("python3")
        .args(["-I", "-B"])
        .arg(root().join("scripts/check-cross-artifacts.py"))
        .arg("--self-test")
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stdout));
    let license = "Z3\nCopyright (c) Microsoft Corporation\nAll rights reserved.\n\nMIT License\n";
    let d = fresh("z3-check");
    std::fs::write(d.join("z3-build.txt"), "built\n").unwrap();
    std::fs::write(
        d.join("z3.exe"),
        pe(
            0x8664,
            3,
            &["KERNEL32.dll", "api-ms-win-crt-runtime-l1-1-0.dll"],
        ),
    )
    .unwrap();
    std::fs::write(d.join("LICENSE.txt"), license).unwrap();
    // Without the note (R6c) a `built` directory fails, naming it.
    let (code, out) = check_with_commit("windows-z3", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("z3-patches.txt: cannot read: missing"),
        "{out}"
    );
    let note = "exactly 2 replacements\n\n  src/a.h: x -> y\n  src/b/c.h: p( -> q(\n";
    std::fs::write(d.join("z3-patches.txt"), note).unwrap();
    let (code, out) = check_with_commit("windows-z3", &d, &[]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("2 DLLs: api-ms-win-crt-runtime-l1-1-0.dll, KERNEL32.dll"),
        "{out}"
    );
    assert!(
        out.contains("z3-patches.txt: 2 replacements: src/a.h, src/b/c.h"),
        "{out}"
    );
    // A number that disagrees with the lines.
    std::fs::write(
        d.join("z3-patches.txt"),
        note.replace("exactly 2", "exactly 3"),
    )
    .unwrap();
    let (code, out) = check_with_commit("windows-z3", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("the header says exactly 3 replacements, and 2 lines name one"),
        "{out}"
    );
    std::fs::write(d.join("z3-patches.txt"), note).unwrap();
    std::fs::write(
        d.join("z3.exe"),
        pe(
            0x8664,
            3,
            &[
                "KERNEL32.dll",
                "api-ms-win-crt-runtime-l1-1-0.dll",
                "VCRUNTIME140.dll",
            ],
        ),
    )
    .unwrap();
    let (code, out) = check_with_commit("windows-z3", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("VCRUNTIME140.dll: the Visual C++ runtime"),
        "{out}"
    );
    std::fs::write(
        d.join("z3.exe"),
        pe(
            0x8664,
            2,
            &["KERNEL32.dll", "api-ms-win-crt-runtime-l1-1-0.dll"],
        ),
    )
    .unwrap();
    let (code, out) = check_with_commit("windows-z3", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("subsystem 2, expected 3 (console)"), "{out}");
    let f = fresh("z3-check-failed");
    std::fs::write(
        f.join("z3-build.txt"),
        "failed\nninja: build stopped: subcommand failed.\n",
    )
    .unwrap();
    let (code, out) = check_with_commit("windows-z3", &f, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("failed: z3 for Windows was not built")
            && out.contains("\n  | ninja: build stopped: subcommand failed."),
        "{out}"
    );
    let (code, out) = check_with_commit("windows-z3", &f, &["--allow-missing"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("the Windows archive will have no z3"), "{out}");
    for (os, extra) in [
        ("linux", "--allow-missing"),
        ("windows-z3", "--tests"),
        ("windows-z3", "--runtime"),
    ] {
        let (code, _) = check_with_commit(os, &f, &[extra]);
        assert_eq!(code, 2, "{os} {extra}");
    }
}
