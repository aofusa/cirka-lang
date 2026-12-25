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
            &["tool-builder", "cacher", "builder", "artifact"][..],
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
    stderr: String,
    /// The arguments of each call of docker.
    calls: Vec<String>,
}

/// Runs `scripts/build-cross.sh <args>` with a `docker` that logs its
/// arguments, answers `create` with an id and makes the files `cp` copies.
/// `fail_build` makes `docker build` fail.
fn build_cross(name: &str, args: &[&str], fail_build: bool) -> Run {
    let dir = fresh(name);
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let log = dir.join("docker.log");
    let fake = bin.join("docker");
    std::fs::write(
        &fake,
        r#"#!/bin/sh
echo "$*" >> "$FAKE_DOCKER_LOG"
case "$1" in
    build) if [ -n "$FAKE_DOCKER_FAIL" ]; then echo "build failed" >&2; exit 1; fi ;;
    create) echo fakecid ;;
    cp) case "$2" in *:/rt | *:/tests-win) mkdir -p "$3" ;; *) printf x > "$3" ;; esac ;;
    rm | rmi) ;;
    *) echo "unexpected: docker $*" >&2; exit 9 ;;
esac
"#,
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut cmd = Command::new("bash");
    cmd.arg(root().join("scripts/build-cross.sh"))
        .args(args)
        .env("PATH", path)
        .env("FAKE_DOCKER_LOG", &log);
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
        &["linux"],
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
    assert_eq!(matrix_names(&p["matrix"], "name").len(), 8);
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
        8,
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

/// A 64-bit Mach-O header of `ftype` (2: executable) for each cpu, in a
/// fat file when `fat`. An arm64 slice has an `LC_CODE_SIGNATURE` load
/// command when `signed` (the other slices never do: x86_64 needs none).
fn macho(cpus: &[u32], fat: bool, ftype: u32, signed: bool) -> Vec<u8> {
    let thin = |v: &mut [u8], at: usize, cpu: u32| {
        put32(v, at, 0xFEED_FACF);
        put32(v, at + 4, cpu);
        put32(v, at + 12, ftype);
        if signed && cpu == CPU_ARM64 {
            // One load command of 16 bytes after the 32-byte header.
            put32(v, at + 16, 1);
            put32(v, at + 20, 16);
            put32(v, at + 32, 0x1D);
            put32(v, at + 36, 16);
        }
    };
    if !fat {
        let mut v = vec![0u8; 48];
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
        put32_be(&mut v, e + 12, 32);
        thin(&mut v, 0x1000 * (i + 1), *cpu);
    }
    v
}

/// The checker's exit status and output for the files in `dir`.
fn check(os: &str, dir: &Path, extra: &[&str]) -> (i32, String) {
    let r = Command::new("python3")
        .arg("-I")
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

fn write_all(dir: &Path, files: &[(&str, Vec<u8>)]) {
    for (name, data) in files {
        std::fs::write(dir.join(name), data).unwrap();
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
    // The usage text in the arm64 slice (at 0x2000, after its header and
    // load command), with the fat entry's size made to cover it.
    let with_usage = |text: &[u8]| {
        let mut v = macho(&[CPU_X86_64, CPU_ARM64], true, 2, true);
        v[0x2000 + 64..0x2000 + 64 + text.len()].copy_from_slice(text);
        put32_be(&mut v, 8 + 20 + 12, 0x1000);
        v
    };
    write_all(
        &d,
        &[
            ("cirka", with_usage(b"usage: cirka <build|run")),
            ("achc", with_usage(b"usage: achc <build|run")),
        ],
    );
    let (code, out) = check("macos", &d, &[]);
    assert_eq!(code, 0, "{out}");
    write_all(
        &d,
        &[
            ("cirka", with_usage(b"usage: achc <build|run")),
            ("achc", with_usage(b"usage: cirka <build|run")),
        ],
    );
    let (code, out) = check("macos", &d, &[]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("the arm64 slice of cirka is achc"), "{out}");
    assert!(out.contains("the arm64 slice of achc is cirka"), "{out}");
    assert!(!out.contains("Traceback"), "{out}");
}

#[test]
fn the_checker_reads_the_architectures_of_a_mach_o_file() {
    let d = fresh("macho");
    let fat = macho(&[CPU_X86_64, CPU_ARM64], true, 2, true);
    write_all(&d, &[("cirka", fat.clone()), ("achc", fat)]);
    let (code, out) = check("macos", &d, &[]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("fat") && out.contains("arm64") && out.contains("x86_64"),
        "{out}"
    );
    // Universal2 is the default: a thin arm64 file is not it, but it is the
    // thin file that `--arch aarch64` asks for.
    let thin = macho(&[CPU_ARM64], false, 2, true);
    write_all(&d, &[("cirka", thin.clone()), ("achc", thin)]);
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
            ("cirka", macho(&[CPU_ARM64], true, 2, true)),
            ("achc", macho(&[CPU_X86_64, CPU_ARM64], true, 6, true)),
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
            ("cirka", macho(&both, true, 2, false)),
            ("achc", macho(&both, true, 2, true)),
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
            ("cirka", macho(&[CPU_X86_64], false, 2, false)),
            ("achc", macho(&[CPU_X86_64], false, 2, false)),
        ],
    );
    let (code, out) = check("macos", &d, &["--arch", "x86_64"]);
    assert_eq!(code, 0, "{out}");
    // The walk of the load commands is bounded by the sizes in the header:
    // a command that runs past them, or too many, is a failure, not a hang.
    let mut cut = macho(&[CPU_ARM64], false, 2, true);
    cut[36..40].copy_from_slice(&0x7FFF_0000u32.to_le_bytes());
    let mut many = macho(&[CPU_ARM64], false, 2, true);
    many[16..20].copy_from_slice(&0x0FFF_FFFFu32.to_le_bytes());
    for (bad, why) in [(cut, "a load command of size"), (many, "load commands")] {
        write_all(&d, &[("cirka", bad.clone()), ("achc", bad)]);
        let (code, out) = check("macos", &d, &["--arch", "aarch64"]);
        assert_eq!(code, 1, "{why}: {out}");
        assert!(out.contains("FAIL") && out.contains(why), "{why}: {out}");
    }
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
    let mut object = vec![0u8; 64];
    put32(&mut object, 0, 0xFEED_FACF);
    put32(&mut object, 4, cpu);
    put32(&mut object, 12, 1);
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
    let cli = macho(&[CPU_X86_64, CPU_ARM64], true, 2, true);
    write_all(&d, &[("cirka", cli.clone()), ("achc", cli)]);
    let mut object = vec![0u8; 64];
    put32(&mut object, 0, 0xFEED_FACF);
    put32(&mut object, 12, 1);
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
    assert!((40..=60).contains(&list.len()), "{} programs", list.len());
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
        "objects leaked|cirka debug runtime|leak check skipped",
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

fn make_executable(p: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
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
    let programs: [(&str, &[(&str, &str)]); 12] = [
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
         v1/refused\nv1/broken\nv1/leaky\nv1/panics\nv1/needs\nv1/hang\nv1/missing\nv1/bad name\n\
         ../x\nv1/q'uote\n",
    );
    for t in ["aarch64-apple-darwin", "x86_64-apple-darwin"] {
        put(&co, &format!("art/rt/{t}/libcirka_rt.a"), "!<arch>\n");
        put(&co, &format!("art/rt/{t}/debug/libcirka_rt.a"), "!<arch>\n");
    }
    put(&co, "art/cirka", FAKE_CIRKA);
    make_executable(&co.join("art/cirka"));
    put(&co, "bin/clang", "#!/bin/sh\necho \"fake clang 1.0\"\n");
    make_executable(&co.join("bin/clang"));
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
        "pass  v1_panics (1)\n",
        "pass  v1_panics-debug (1)\n",
        "fail  v1_needs (none): the program has a -- requires:",
        "fail  v1_hang (142): exit code 142 (timed out) (expected 0)\n",
        "fail  v1_missing (none): the list names v1/missing, but ",
        "fail  v1/bad name (none): bad entry in the list",
        "fail  ../x (none): bad entry in the list",
        "fail  v1/q'uote (none): bad entry in the list",
        "mac-run-tests: 29 run: 11 passed, 16 failed, 2 skipped (results in ",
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
    assert_eq!(summary.lines().count(), 30, "{summary}");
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
