//! Tests of `scripts/remote.sh` (FEAT-0052, docs/design/15-gpu-and-remote.md §3.3).
//!
//! No test reads the real `.env` or contacts a host. Each test makes a temporary git repository
//! with tracked files, an ignored `.env` and a `target/`, copies the script into it, puts fake
//! `ssh`, `rsync` and `scp` commands first on `PATH` (they record their arguments and stdin),
//! and runs the script with a fake environment file (`CIRKA_ENV_FILE`).

use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const STAMP: &str = "20260101T000000Z";

/// The fake `ssh`, `rsync` and `scp`: record the call, then imitate the files that a real
/// transfer would leave (the tar that `scp` was given, the files that a fetch brings).
const FAKE: &str = r#"#!/bin/bash
name="$(basename "$0")"
{ printf 'CALL\t%s' "$name"; for a in "$@"; do printf '\t%s' "$a"; done; printf '\n'; } >> "$FAKE_LOG"
if [ ! -t 0 ]; then tr '\0' '\n' | sed 's/^/IN\t/' >> "$FAKE_LOG"; fi
last="${!#}"
case "$name" in
  ssh) case "$*" in *"tar -cf"*) if [ -n "${FAKE_TAR_FAIL:-}" ]; then exit 1; fi ;; esac ;;
esac
case "$name" in
  scp)
    if [ -n "${FAKE_SCP_FAIL:-}" ]; then exit 1; fi
    for a in "$@"; do
      case "$a" in *.tar) if [ -f "$a" ]; then cp "$a" "$FAKE_DIR/sent.tar"; fi ;; esac
    done
    case " $* " in
      *cirka-fetch.tar*)
        mkdir -p "$FAKE_DIR/payload/in"
        echo log > "$FAKE_DIR/payload/x.log"
        echo big > "$FAKE_DIR/payload/in/big"
        mkdir -p "$FAKE_DIR/payload/rustup" "$FAKE_DIR/payload/cargo" "$FAKE_DIR/payload/deep/in"
        echo tc > "$FAKE_DIR/payload/rustup/f"
        echo reg > "$FAKE_DIR/payload/cargo/g"
        echo kept > "$FAKE_DIR/payload/deep/in/k"
        extra=()
        case "${FAKE_PAYLOAD:-ok}" in
          link) ln -sf /etc/passwd "$FAKE_DIR/payload/link" ;;
          dotdot) extra=(-P --transform 's,^\./x\.log$,../x.log,') ;;
        esac
        tar -cf "${last}cirka-fetch.tar" "${extra[@]}" -C "$FAKE_DIR/payload" .
        ;;
    esac
    ;;
  rsync)
    case "$last" in *:*) ;; *) echo log > "${last}x.log" ;; esac
    ;;
esac
exit 0
"#;

const ENV_FILLED: &str = "\
CIRKA_REMOTE_MAC_HOST=fake-mac-host
CIRKA_REMOTE_MAC_WORKDIR=~/work/proj
CIRKA_REMOTE_WIN_HOST=fake-win-host
CIRKA_REMOTE_WIN_WORKDIR=~/work/proj
";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

struct Call {
    name: String,
    args: Vec<String>,
    stdin: Vec<String>,
}

struct Sandbox {
    /// The fake repository (the working directory of the script).
    repo: PathBuf,
    /// Fake commands, their log, the environment file and the temporary directory.
    fake: PathBuf,
}

impl Sandbox {
    fn new(name: &str) -> Sandbox {
        let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join("remote_script");
        let top = base.join(name);
        if top.exists() {
            fs::remove_dir_all(&top).unwrap();
        }
        let repo = top.join("repo");
        let fake = top.join("fake");
        fs::create_dir_all(repo.join("scripts")).unwrap();
        fs::create_dir_all(repo.join("docs")).unwrap();
        fs::create_dir_all(repo.join("target")).unwrap();
        fs::create_dir_all(fake.join("bin")).unwrap();
        fs::create_dir_all(fake.join("tmp")).unwrap();
        let sb = Sandbox { repo, fake };

        for f in ["remote.sh", "env.sh"] {
            fs::copy(
                root().join("scripts").join(f),
                sb.repo.join("scripts").join(f),
            )
            .unwrap();
        }
        let files = [
            (
                ".gitignore",
                ".env\ntarget/\nignored.txt\ndocs/artifacts/\n",
            ),
            ("README.md", "readme\n"),
            ("docs/a.md", "doc\n"),
            ("rust-toolchain.toml", "[toolchain]\nchannel = \"1.99.1\"\n"),
            ("sp ace.txt", "a name with a space\n"),
            (".env", "CIRKA_REMOTE_MAC_HOST=never-read\n"),
            ("ignored.txt", "ignored\n"),
            ("target/t.bin", "build output\n"),
        ];
        for (path, text) in files {
            fs::write(sb.repo.join(path), text).unwrap();
        }
        sb.git(&["init", "-q", "."]);
        sb.git(&["add", "-A"]);

        let fake_cmd = sb.fake.join("bin/fake");
        fs::write(&fake_cmd, FAKE).unwrap();
        fs::set_permissions(&fake_cmd, fs::Permissions::from_mode(0o755)).unwrap();
        for n in ["ssh", "rsync", "scp"] {
            std::os::unix::fs::symlink("fake", sb.fake.join("bin").join(n)).unwrap();
        }
        sb.set_env(ENV_FILLED);
        sb
    }

    fn git(&self, args: &[&str]) {
        let out = Command::new("git")
            .args(args)
            .current_dir(&self.repo)
            .env("HOME", &self.fake)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", text(&out.stderr));
    }

    fn set_env(&self, content: &str) {
        fs::write(self.fake.join("env"), content).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        let path = format!(
            "{}:{}",
            self.fake.join("bin").display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let mut c = Command::new("bash");
        c.arg("scripts/remote.sh")
            .args(args)
            .current_dir(&self.repo)
            .env_clear()
            .env("PATH", path)
            .env("HOME", &self.fake)
            .env("TMPDIR", self.fake.join("tmp"))
            .env("FAKE_LOG", self.fake.join("log"))
            .env("FAKE_DIR", &self.fake)
            .env("CIRKA_ENV_FILE", self.fake.join("env"))
            .env("CIRKA_REMOTE_STAMP", STAMP)
            .stdin(Stdio::null());
        c
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn calls(&self) -> Vec<Call> {
        let log = fs::read_to_string(self.fake.join("log")).unwrap_or_default();
        let mut out: Vec<Call> = Vec::new();
        for line in log.lines() {
            if let Some(rest) = line.strip_prefix("CALL\t") {
                let mut parts = rest.split('\t').map(str::to_string);
                let name = parts.next().unwrap_or_default();
                out.push(Call {
                    name,
                    args: parts.collect(),
                    stdin: Vec::new(),
                });
            } else if let Some(rest) = line.strip_prefix("IN\t")
                && let Some(last) = out.last_mut()
            {
                last.stdin.push(rest.to_string());
            }
        }
        out
    }

    /// Every file of the repository (not `.git`), relative to it.
    fn tree(&self) -> BTreeSet<String> {
        fn walk(dir: &Path, base: &Path, out: &mut BTreeSet<String>) {
            for e in fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                if p.file_name().is_some_and(|n| n == ".git") {
                    continue;
                }
                if p.is_dir() {
                    walk(&p, base, out);
                } else {
                    out.insert(p.strip_prefix(base).unwrap().display().to_string());
                }
            }
        }
        let mut out = BTreeSet::new();
        walk(&self.repo, &self.repo, &mut out);
        out
    }

    /// Entries left in the temporary directory (the script cleans up after itself).
    fn leftovers(&self) -> usize {
        fs::read_dir(self.fake.join("tmp")).unwrap().count()
    }
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn ok(out: &Output) -> bool {
    out.status.code() == Some(0)
}

fn names(calls: &[Call]) -> Vec<&str> {
    calls.iter().map(|c| c.name.as_str()).collect()
}

/// The files that git tracks in the fake repository.
fn tracked() -> BTreeSet<String> {
    [
        ".gitignore",
        "README.md",
        "docs/a.md",
        "rust-toolchain.toml",
        "scripts/env.sh",
        "scripts/remote.sh",
        "sp ace.txt",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// Runs a function of the script (the file only defines them when it is sourced).
fn guard(func: &str, args: &[&str]) -> (Option<i32>, String) {
    let out = Command::new("bash")
        .arg("-c")
        .arg("source scripts/remote.sh; \"$@\"")
        .arg("_")
        .arg(func)
        .args(args)
        .current_dir(root())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    (out.status.code(), text(&out.stdout))
}

#[test]
fn scripts_are_valid_bash() {
    for f in ["scripts/remote.sh", "scripts/env.sh"] {
        let out = Command::new("bash")
            .args(["-n", f])
            .current_dir(root())
            .output()
            .unwrap();
        assert!(ok(&out), "bash -n {f}: {}", text(&out.stderr));
    }
}

#[test]
fn workdir_guard() {
    for (value, rel) in [
        ("~/unleash/rust/cirka-lang", "unleash/rust/cirka-lang"),
        ("~/a/.b/c_d-e", "a/.b/c_d-e"),
        ("~/proj/", "proj"),
        ("work/proj", "work/proj"),
        ("~/p", "p"),
    ] {
        let (code, _) = guard("rr_workdir_problem", &[value]);
        assert_eq!(code, Some(0), "{value} should be accepted");
        let (_, got) = guard("rr_workdir_rel", &[value]);
        assert_eq!(got, rel, "{value}");
    }
    for value in [
        "",
        "/",
        "~",
        "~/",
        "//",
        "/etc",
        "/home/x/proj",
        "~root/x",
        "~/../x",
        "~/a/../b",
        "~/..",
        "..",
        ".",
        "~/./a",
        "~/a//b",
        "~/.ssh",
        "~/-rf",
        "~/a b",
        "~/a;b",
        "~/a&b",
        "~/a|b",
        "~/a*b",
        "~/a$b",
        "~/a`b",
        "~/a\"b",
        "~/a'b",
        "~/a\nb",
        "~/a\\b",
        "C:/x",
        "~/a>b",
        "~/a(b",
        "~/a~b",
    ] {
        let (code, reason) = guard("rr_workdir_problem", &[value]);
        assert_eq!(code, Some(1), "{value:?} should be refused");
        assert!(!reason.is_empty(), "{value:?}: a reason is printed");
    }
}

#[test]
fn host_guard() {
    for value in ["fake-host", "user@host.example", "a_b.c-d"] {
        assert_eq!(guard("rr_host_problem", &[value]).0, Some(0), "{value}");
    }
    for value in ["", "-oProxyCommand=x", "a b", "h;x", "h:22", "h\nx", "h$x"] {
        assert_eq!(guard("rr_host_problem", &[value]).0, Some(1), "{value:?}");
    }
}

#[test]
fn quoting() {
    assert_eq!(guard("rr_sq", &["a b'c"]).1, "'a b'\\''c'");
    assert_eq!(guard("rr_sq", &["x"]).1, "'x'");
    // Windows: an argument is passed as it is, or refused. No quote is ever added.
    for arg in [
        "abc",
        "x=y,z",
        "C:\\x\\y",
        "--features=a,b",
        "-p",
        "a/b.c_d+e@f",
    ] {
        let (code, out) = guard("rr_wq", &[arg]);
        assert_eq!((code, out.as_str()), (Some(0), arg), "{arg:?}");
    }
    // Both shells would interpret these: PowerShell `$` and the backtick, a space (it would
    // need quotes), `& | < > ( )` for the outer cmd.exe, and the rest; also non-ASCII.
    for arg in [
        "",
        "a b",
        "a\tb",
        "a\"b",
        "a'b",
        "a%b",
        "a!b",
        "a^b",
        "a\nb",
        "a\rb",
        "a&b",
        "a b&c",
        "x>y",
        "x<y",
        "a|b",
        "a(b",
        "a)b",
        "(a)",
        "a;b",
        "$x",
        "$(id)",
        "a`b",
        "a*b",
        "\u{e9}",
        "\u{2018}x\u{2019}",
        "\u{201c}x\u{201d}",
    ] {
        assert_eq!(guard("rr_wq", &[arg]).0, Some(1), "{arg:?}");
    }
}

#[test]
fn file_list_filter() {
    let filter = |files: &[&str]| {
        let out = Command::new("bash")
            .arg("-c")
            .arg(
                "source scripts/remote.sh; printf '%s\\0' \"$@\" | rr_filter_list | tr '\\0' '\\n'",
            )
            .arg("_")
            .args(files)
            .current_dir(root())
            .stdin(Stdio::null())
            .output()
            .unwrap();
        (out.status.code(), text(&out.stdout), text(&out.stderr))
    };
    let (code, out, _) = filter(&[
        "a.rs",
        ".env.sample",
        "target/x",
        "_build/y",
        "docs/artifacts/z",
        "sp ace",
        "t/target/keep",
    ]);
    assert_eq!(code, Some(0));
    assert_eq!(out, "a.rs\n.env.sample\nsp ace\nt/target/keep\n");
    for bad in [".env", "x/.env", ".env.local"] {
        let (code, _, err) = filter(&["a.rs", bad]);
        assert_eq!(code, Some(1), "{bad}");
        assert!(err.contains("environment file"), "{bad}: {err}");
    }
}

#[test]
fn empty_variables_skip() {
    let sb = Sandbox::new("skip");
    let cmds: [&[&str]; 5] = [
        &["check"],
        &["sync"],
        &["build"],
        &["run", "echo", "x"],
        &["fetch"],
    ];
    // Empty values, variables missing from the file, and a host without a directory.
    for (content, side, var) in [
        (
            "CIRKA_REMOTE_MAC_HOST=\nCIRKA_REMOTE_MAC_WORKDIR=\n",
            "mac",
            "CIRKA_REMOTE_MAC_HOST",
        ),
        ("", "win", "CIRKA_REMOTE_WIN_HOST"),
        (
            "CIRKA_REMOTE_WIN_HOST=h\nCIRKA_REMOTE_WIN_WORKDIR=\n",
            "win",
            "CIRKA_REMOTE_WIN_WORKDIR",
        ),
        (
            "CIRKA_REMOTE_MAC_HOST=\nCIRKA_REMOTE_MAC_WORKDIR=~/x\n",
            "mac",
            "CIRKA_REMOTE_MAC_HOST",
        ),
    ] {
        sb.set_env(content);
        for cmd in cmds {
            let mut args = vec![side];
            args.extend_from_slice(cmd);
            let out = sb.run(&args);
            assert!(ok(&out), "{args:?}: {}", text(&out.stderr));
            let line = format!("skip: {var} is empty\n");
            assert_eq!(text(&out.stdout), line, "{args:?}");
        }
    }
    assert!(
        sb.calls().is_empty(),
        "nothing is invoked when a side is skipped"
    );
    assert!(!sb.repo.join("docs/artifacts").exists());
}

#[test]
fn dry_run_invokes_nothing() {
    let sb = Sandbox::new("dry");
    let before = sb.tree();
    let cmds: [&[&str]; 5] = [
        &["check"],
        &["sync"],
        &["build", "--release"],
        &["run", "echo", "a,b"],
        &["fetch"],
    ];
    for side in ["mac", "win"] {
        for cmd in cmds {
            let mut args = vec!["--dry-run", side];
            args.extend_from_slice(cmd);
            let out = sb.run(&args);
            assert!(ok(&out), "{args:?}: {}", text(&out.stderr));
            let so = text(&out.stdout);
            assert!(
                so.contains("+ ssh") || so.contains("+ rsync") || so.contains("+ scp"),
                "{args:?}: {so}"
            );
        }
    }
    assert!(
        sb.calls().is_empty(),
        "a dry run invokes no ssh, rsync or scp"
    );
    assert_eq!(
        sb.tree(),
        before,
        "a dry run writes nothing (not even docs/artifacts)"
    );
    assert_eq!(sb.leftovers(), 0, "the temporary files are removed");
    // The commands are printed as they would run.
    let out = sb.run(&["--dry-run", "mac", "sync"]);
    let so = text(&out.stdout);
    assert!(so.contains("--files-from=- --from0"), "{so}");
    assert!(so.contains("fake-mac-host:work/proj/"), "{so}");
}

#[test]
fn usage_errors() {
    let sb = Sandbox::new("usage");
    let cases: [&[&str]; 8] = [
        &[],
        &["mac"],
        &["linux", "check"],
        &["mac", "frobnicate"],
        &["mac", "run"],
        &["mac", "sync", "extra"],
        &["mac", "put"],
        &["--bogus", "mac", "check"],
    ];
    for args in cases {
        let out = sb.run(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
    }
    assert!(sb.calls().is_empty());
}

#[test]
fn mac_sync_sends_tracked_files_only() {
    let sb = Sandbox::new("mac_sync");
    let out = sb.run(&["mac", "sync"]);
    assert!(ok(&out), "{}", text(&out.stderr));
    let calls = sb.calls();
    assert_eq!(names(&calls), ["ssh", "rsync"]);

    // The directory is made inside the home, by a fixed script on stdin.
    assert_eq!(calls[0].args.last().map(String::as_str), Some("-s"));
    assert!(
        calls[0].stdin.contains(&"W='work/proj'".to_string()),
        "{:?}",
        calls[0].stdin
    );
    assert!(calls[0].stdin.contains(&"mkdir -p \"$W\"".to_string()));

    let rsync = &calls[1];
    assert!(calls[0].args.iter().any(|a| a == "ServerAliveInterval=30"));
    assert!(
        rsync
            .args
            .iter()
            .any(|a| a.contains("ServerAliveInterval=30"))
    );
    for want in ["-a", "--files-from=-", "--from0"] {
        assert!(
            rsync.args.iter().any(|a| a == want),
            "{want}: {:?}",
            rsync.args
        );
    }
    let n = rsync.args.len();
    assert_eq!(rsync.args[n - 2], "./");
    assert_eq!(rsync.args[n - 1], "fake-mac-host:work/proj/");
    assert!(
        !rsync.args.iter().any(|a| a == "--delete"),
        "no --delete (15 §3.3)"
    );
    let sent: BTreeSet<String> = rsync.stdin.iter().cloned().collect();
    assert_eq!(sent, tracked());
    assert_eq!(rsync.stdin.len(), sent.len(), "no duplicates");
    for never in [".env", "ignored.txt", "target/t.bin"] {
        assert!(!sent.contains(never), "{never} is not sent");
    }
    assert_eq!(sb.leftovers(), 0);
}

#[test]
fn win_sync_builds_a_tar_of_the_tracked_files() {
    let sb = Sandbox::new("win_sync");
    let out = sb.run(&["win", "sync"]);
    assert!(ok(&out), "{}", text(&out.stderr));
    let calls = sb.calls();
    assert_eq!(names(&calls), ["ssh", "scp", "ssh"]);

    let cmd_of = |c: &Call| c.args.last().cloned().unwrap();
    assert_eq!(
        cmd_of(&calls[0]),
        "cmd /c \"if not exist work\\proj\\ mkdir work\\proj\""
    );
    assert_eq!(
        cmd_of(&calls[2]),
        "cmd /c \"cd /d work\\proj && tar -xf cirka-sync.tar && del cirka-sync.tar\""
    );
    assert_eq!(cmd_of(&calls[1]), "fake-win-host:work/proj/cirka-sync.tar");

    let listing = Command::new("tar")
        .arg("-tf")
        .arg(sb.fake.join("sent.tar"))
        .output()
        .unwrap();
    assert!(ok(&listing), "{}", text(&listing.stderr));
    let in_tar: Vec<String> = text(&listing.stdout).lines().map(str::to_string).collect();
    let set: BTreeSet<String> = in_tar.iter().cloned().collect();
    assert_eq!(set, tracked());
    assert_eq!(in_tar.len(), set.len(), "no duplicates and no directories");
    assert_eq!(sb.leftovers(), 0, "the local tar is removed");
}

#[test]
fn bad_work_directories_invoke_nothing() {
    let sb = Sandbox::new("bad_workdir");
    let values = [
        "/",
        "~",
        "~/",
        "/etc",
        "/home/someone/proj",
        "~/../outside",
        "~/a/../../b",
        "~/a b",
        "~/a;touch x",
        "~/a&&b",
        "~/a|b",
        "~/a*",
        "~/$HOME",
        "~/`id`",
        "~/a\"b",
        "~/a'b",
        "~/a\nb",
        "~/.ssh",
        "C:/Users/x",
    ];
    for side in ["mac", "win"] {
        let var = format!("CIRKA_REMOTE_{}_WORKDIR", side.to_uppercase());
        for value in values {
            for cmd in [&["sync"][..], &["build"], &["fetch"]] {
                let mut args = vec![side];
                args.extend_from_slice(cmd);
                let out = sb.command(&args).env(&var, value).output().unwrap();
                assert_eq!(out.status.code(), Some(1), "{side} {cmd:?} {value:?}");
                let err = text(&out.stderr);
                assert!(err.contains(&var), "the message names the variable: {err}");
                if value.len() >= 4 {
                    assert!(!err.contains(value), "the message prints the value: {err}");
                }
            }
        }
    }
    // A host that looks like an option is refused too.
    for host in ["-oProxyCommand=x", "a b", "h;x"] {
        let out = sb
            .command(&["mac", "check"])
            .env("CIRKA_REMOTE_MAC_HOST", host)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{host:?}");
        assert!(!text(&out.stderr).contains(host));
    }
    assert!(
        sb.calls().is_empty(),
        "nothing is invoked for a refused value"
    );
    assert!(
        sb.tree().iter().all(|f| !f.starts_with("docs/artifacts")),
        "nothing is created"
    );
}

#[test]
fn a_tracked_env_file_stops_the_sync() {
    let sb = Sandbox::new("env_tracked");
    sb.git(&["add", "-f", ".env"]);
    for side in ["mac", "win"] {
        let out = sb.run(&[side, "sync"]);
        assert_eq!(out.status.code(), Some(1), "{side}");
        assert!(
            text(&out.stderr).contains("environment file"),
            "{}",
            text(&out.stderr)
        );
        // Even a dry run refuses.
        let out = sb.run(&["--dry-run", side, "sync"]);
        assert_eq!(out.status.code(), Some(1), "{side}");
    }
    assert!(sb.calls().is_empty());
    assert_eq!(sb.leftovers(), 0);
}

#[test]
fn deleted_but_tracked_files_are_not_sent() {
    let sb = Sandbox::new("deleted");
    fs::remove_file(sb.repo.join("docs/a.md")).unwrap();
    let out = sb.run(&["mac", "sync"]);
    assert!(ok(&out), "{}", text(&out.stderr));
    let calls = sb.calls();
    let sent: BTreeSet<String> = calls[1].stdin.iter().cloned().collect();
    assert!(!sent.contains("docs/a.md"));
    assert_eq!(sent.len(), tracked().len() - 1);
}

#[test]
fn fetch_writes_only_under_the_artifacts_directory() {
    for side in ["mac", "win"] {
        let sb = Sandbox::new(&format!("fetch_{side}"));
        let before = sb.tree();
        let out = sb.run(&[side, "fetch"]);
        assert!(ok(&out), "{side}: {}", text(&out.stderr));
        let after = sb.tree();
        let prefix = format!("docs/artifacts/remote/{side}/");
        let new: Vec<&String> = after.difference(&before).collect();
        if side == "mac" {
            assert_eq!(new, [&format!("{prefix}x.log")], "{side}");
        } else {
            // in/, rustup/ and cargo/ are not brought back; a deeper in/ is kept.
            let want = [format!("{prefix}x.log"), format!("{prefix}deep/in/k")];
            assert_eq!(new, [&want[1], &want[0]], "{side}");
        }
        assert!(
            before.is_subset(&after),
            "nothing is removed or changed: {side}"
        );
        let calls = sb.calls();
        let args = &calls[0].args;
        if side == "mac" {
            assert_eq!(calls.len(), 1, "{side}");
            assert_eq!(calls[0].name, "rsync");
            // Remote symlinks are not kept, and the inputs of `put` are not brought back.
            assert!(args.iter().any(|a| a == "-rt"), "{args:?}");
            for ex in ["--exclude=/in/", "--exclude=/rustup/", "--exclude=/cargo/"] {
                assert!(args.iter().any(|a| a == ex), "{ex}: {args:?}");
            }
            assert!(!args.iter().any(|a| a == "-a"), "{args:?}");
            assert_eq!(args[args.len() - 2], "fake-mac-host:work/proj/_remote/");
            assert!(args[args.len() - 1].ends_with(&prefix), "{args:?}");
        } else {
            // A tar of _remote/ without in/ is made there, copied and removed there.
            assert_eq!(names(&calls), ["ssh", "scp", "ssh"], "{side}");
            assert_eq!(
                args.last().unwrap(),
                "cmd /c \"cd /d work\\proj && tar -cf cirka-fetch.tar -C _remote --exclude=./in --exclude=./rustup --exclude=./cargo .\""
            );
            let scp = &calls[1].args;
            assert!(!scp.iter().any(|a| a == "-r"), "{scp:?}");
            assert_eq!(
                scp[scp.len() - 2],
                "fake-win-host:work/proj/cirka-fetch.tar"
            );
            assert_eq!(
                calls[2].args.last().unwrap(),
                "cmd /c \"cd /d work\\proj && del cirka-fetch.tar\""
            );
        }
        assert_eq!(sb.leftovers(), 0, "{side}");
    }
}

#[test]
fn fetch_refuses_an_archive_with_links_or_parent_paths() {
    for payload in ["link", "dotdot"] {
        let sb = Sandbox::new(&format!("fetch_bad_{payload}"));
        let before = sb.tree();
        let out = sb
            .command(&["win", "fetch"])
            .env("FAKE_PAYLOAD", payload)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{payload}");
        assert!(
            text(&out.stderr).contains("refused the archive"),
            "{payload}: {}",
            text(&out.stderr)
        );
        assert_eq!(sb.tree(), before, "nothing is written: {payload}");
        // The archive is removed on the host even so.
        assert_eq!(names(&sb.calls()), ["ssh", "scp", "ssh"], "{payload}");
        assert_eq!(sb.leftovers(), 0, "{payload}");
    }
}

#[test]
fn tar_guard() {
    let sb = Sandbox::new("tar_guard");
    let dir = sb.fake.join("tars");
    let src = dir.join("src");
    fs::create_dir_all(src.join("sub")).unwrap();
    fs::write(src.join("a.log"), "a").unwrap();
    fs::write(src.join("sub/b.log"), "b").unwrap();
    std::os::unix::fs::symlink("a.log", src.join("link")).unwrap();
    let tar = |name: &str, extra: &[&str], files: &[&str]| -> String {
        let path = dir.join(name);
        let out = Command::new("tar")
            .arg("-cf")
            .arg(&path)
            .args(extra)
            .arg("-C")
            .arg(&src)
            .args(files)
            .output()
            .unwrap();
        assert!(ok(&out), "tar {name}: {}", text(&out.stderr));
        path.display().to_string()
    };
    let good = tar("good.tar", &[], &["a.log", "sub"]);
    assert_eq!(guard("rr_tar_problem", &[&good]).0, Some(0));
    let link = tar("link.tar", &[], &["a.log", "link"]);
    assert_eq!(guard("rr_tar_problem", &[&link]).0, Some(1));
    let dotdot = tar(
        "dotdot.tar",
        &["-P", "--transform", "s,^a\\.log$,../a.log,"],
        &["a.log"],
    );
    assert_eq!(guard("rr_tar_problem", &[&dotdot]).0, Some(1));
    let abs = tar(
        "abs.tar",
        &["-P", "--transform", "s,^a\\.log$,/tmp/a.log,"],
        &["a.log"],
    );
    assert_eq!(guard("rr_tar_problem", &[&abs]).0, Some(1));
    let missing = dir.join("missing.tar").display().to_string();
    assert_eq!(guard("rr_tar_problem", &[&missing]).0, Some(1));
}

#[test]
fn toolchain_guard() {
    for (kind, cmd, want) in [
        ("build", "cargo", 0),
        ("run", "cargo", 0),
        ("run", "/usr/bin/cargo", 0),
        ("run", "C:\\x\\cargo.exe", 0),
        ("run", "rustc", 0),
        ("run", "rustup", 0),
        ("run", "cargo-fmt", 0),
        ("run", "echo", 1),
        ("run", "ver", 1),
        ("run", "uname", 1),
        ("run", "./target/debug/x", 1),
        ("run", "cargo2", 1),
    ] {
        assert_eq!(
            guard("rr_wants_toolchain", &[kind, cmd]).0,
            Some(want),
            "{kind} {cmd}"
        );
    }
}

#[test]
fn channel_guard() {
    for ch in ["1.99.1", "stable", "nightly-2026-01-01", "1.99", "a_b.c-d"] {
        assert_eq!(guard("rr_channel_problem", &[ch]).0, Some(0), "{ch}");
    }
    for ch in [
        "", "a b", "a&b", "$x", "$(id)", "-x", ".x", "a;b", "a\"b", "a'b", "a|b", "a`b", "a%b",
        "\u{e9}", "a\nb", "a/b", "a\\b",
    ] {
        assert_eq!(guard("rr_channel_problem", &[ch]).0, Some(1), "{ch:?}");
    }
}

#[test]
fn a_crafted_toolchain_file_is_refused() {
    let sb = Sandbox::new("crafted_channel");
    let toml = sb.repo.join("rust-toolchain.toml");
    for ch in ["1.99.1&calc", "a b", "$x", "1.0\\x", "-x", "a;b"] {
        fs::write(&toml, format!("[toolchain]\nchannel = \"{ch}\"\n")).unwrap();
        for args in [
            &["mac", "build"][..],
            &["win", "build"],
            &["mac", "run", "echo", "x"],
            &["win", "run", "ver"],
        ] {
            let out = sb.run(args);
            assert_eq!(out.status.code(), Some(1), "{ch:?} {args:?}");
            assert!(
                text(&out.stderr).contains("channel"),
                "{}",
                text(&out.stderr)
            );
        }
    }
    // No channel at all: only the commands that need the toolchain are refused.
    fs::write(&toml, "[toolchain]\ncomponents = [\"clippy\"]\n").unwrap();
    for args in [&["mac", "build"][..], &["win", "run", "cargo", "--version"]] {
        assert_eq!(sb.run(args).status.code(), Some(1), "{args:?}");
    }
    assert!(
        sb.calls().is_empty(),
        "nothing is invoked for a refused file"
    );
    for args in [&["mac", "run", "echo", "x"][..], &["win", "run", "ver"]] {
        assert!(ok(&sb.run(args)), "{args:?}");
    }
    assert_eq!(sb.calls().len(), 2);
}

#[test]
fn dry_run_shows_the_toolchain_setup() {
    let sb = Sandbox::new("dry_toolchain");
    for side in ["mac", "win"] {
        let out = sb.run(&["--dry-run", side, "build"]);
        assert!(ok(&out), "{side}: {}", text(&out.stderr));
        let so = text(&out.stdout);
        for want in [
            "RUSTUP_AUTO_INSTALL=0",
            "RUSTUP_HOME",
            "CARGO_HOME",
            "toolchains",
            "1.99.1",
        ] {
            assert!(so.contains(want), "{side}: {want}: {so}");
        }
        assert!(
            so.contains("cargo.exe") || so.contains("$TB/cargo"),
            "{side}: {so}"
        );
        assert!(
            so.contains("rustup toolchain install") || so.contains("rustup\\ toolchain\\ install"),
            "{side}: {so}"
        );
    }
    assert!(sb.calls().is_empty());
}

#[test]
fn a_failed_fetch_removes_the_partial_archive_on_the_host() {
    for (var, expected) in [
        ("FAKE_TAR_FAIL", vec!["ssh", "ssh"]),
        ("FAKE_SCP_FAIL", vec!["ssh", "scp", "ssh"]),
    ] {
        let sb = Sandbox::new(&format!("fetch_fail_{var}"));
        let before = sb.tree();
        let out = sb
            .command(&["win", "fetch"])
            .env(var, "1")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{var}");
        let calls = sb.calls();
        assert_eq!(names(&calls), expected, "{var}");
        assert_eq!(
            calls.last().unwrap().args.last().unwrap(),
            "cmd /c \"cd /d work\\proj && del cirka-fetch.tar\"",
            "{var}"
        );
        assert_eq!(sb.tree(), before, "{var}");
        assert_eq!(sb.leftovers(), 0, "{var}");
    }
}

#[test]
fn rust_state_stays_in_the_work_directory() {
    let sb = Sandbox::new("rust_state");
    for args in [
        &["mac", "check"][..],
        &["mac", "build"],
        &["mac", "run", "echo", "x"],
        &["mac", "run", "cargo", "--version"],
        &["win", "check"],
        &["win", "build"],
        &["win", "run", "ver"],
        &["win", "run", "cargo", "--version"],
    ] {
        let out = sb.run(args);
        assert!(ok(&out), "{args:?}: {}", text(&out.stderr));
    }
    let calls = sb.calls();
    assert_eq!(calls.len(), 8);
    let pos = |lines: &[String], what: &str| lines.iter().position(|l| l.contains(what));

    // check never installs a toolchain and sets no state directory.
    let mac_check = &calls[0].stdin;
    assert!(mac_check.contains(&"RUSTUP_AUTO_INSTALL=0; export RUSTUP_AUTO_INSTALL".to_string()));
    assert!(pos(mac_check, "RUSTUP_HOME").is_none() && pos(mac_check, "CARGO_HOME").is_none());
    assert!(pos(mac_check, "rustup toolchain").is_none());
    let win_check = calls[4].args.last().unwrap();
    assert!(
        win_check.starts_with("cmd /c \"set RUSTUP_AUTO_INSTALL=0&& set PATH="),
        "{win_check}"
    );
    assert!(!win_check.contains("RUSTUP_HOME") && !win_check.contains("CARGO_HOME"));
    assert!(!win_check.contains("toolchain"));

    // build and run set both directories under _remote/ before anything else.
    let env_line =
        "RUSTUP_HOME=\"$PWD/_remote/rustup\"; CARGO_HOME=\"$PWD/_remote/cargo\"".to_string();
    for (i, installs) in [(1, true), (2, false), (3, true)] {
        let lines = &calls[i].stdin;
        let at = lines
            .iter()
            .position(|l| *l == env_line)
            .unwrap_or_else(|| panic!("{lines:?}"));
        assert!(at > pos(lines, "cd \"$W\"").unwrap(), "{lines:?}");
        assert!(at > pos(lines, "mkdir -p _remote").unwrap());
        assert_eq!(lines[at + 1], "export RUSTUP_HOME CARGO_HOME");
        let tee = pos(lines, "| tee").unwrap();
        match pos(lines, "rustup toolchain install") {
            Some(t) => {
                assert!(installs, "{lines:?}");
                assert!(at < t && t < tee, "{lines:?}");
                assert!(pos(lines, "first time only").is_some());
                assert!(pos(lines, "rust-toolchain").is_some());
            }
            None => assert!(!installs, "{lines:?}"),
        }
        assert!(at < tee);
        // The toolchain's own bin directory comes first in PATH, the proxies are not used, and
        // a stray proxy cannot install anything.
        let auto = pos(lines, "RUSTUP_AUTO_INSTALL=0; export RUSTUP_AUTO_INSTALL").unwrap();
        let ch = pos(lines, "CH='1.99.1'").unwrap();
        let tb = pos(lines, "TB=\"$RUSTUP_HOME/toolchains/$CH-$T/bin\"").unwrap();
        let path = pos(lines, "PATH=\"$TB:$PATH\"; export PATH").unwrap();
        assert!(
            at < auto && auto < ch && ch < tb && tb < path && path < tee,
            "{lines:?}"
        );
        assert!(
            pos(lines, "aarch64-apple-darwin").is_some()
                && pos(lines, "x86_64-apple-darwin").is_some()
        );
        // The install runs only while the toolchain's cargo is missing.
        assert_eq!(
            pos(lines, "if [ ! -x \"$TB/cargo\" ]; then").is_some(),
            installs,
            "{lines:?}"
        );
        if installs {
            assert!(path < pos(lines, "if [ ! -x").unwrap());
        }
    }
    let state = "%USERPROFILE%\\work\\proj\\_remote";
    let want_start = format!(
        "cmd /c \"set RUSTUP_HOME={state}\\rustup&& set CARGO_HOME={state}\\cargo&& set RUSTUP_AUTO_INSTALL=0&& set PATH={state}\\rustup\\toolchains\\1.99.1-x86_64-pc-windows-msvc\\bin;%USERPROFILE%\\.cargo\\bin;%PATH%&& "
    );
    for (i, installs) in [(5, true), (6, false), (7, true)] {
        let line = calls[i].args.last().unwrap();
        assert!(line.starts_with(&want_start), "{line}");
        assert_eq!(
            line.contains("rustup toolchain install"),
            installs,
            "{line}"
        );
        if installs {
            assert!(
                line.contains("(if not exist _remote\\rustup\\toolchains\\1.99.1-x86_64-pc-windows-msvc\\bin\\cargo.exe (if exist rust-toolchain.toml ((echo toolchain:"),
                "{line}"
            );
        }
    }
    // The other Windows commands do not touch it at all.
    let sb = Sandbox::new("rust_state_other");
    for cmd in [&["sync"][..], &["fetch"]] {
        let mut args = vec!["win"];
        args.extend_from_slice(cmd);
        assert!(ok(&sb.run(&args)));
    }
    for c in sb.calls() {
        let all = c.args.join(" ");
        assert!(
            !all.contains("RUSTUP") && !all.contains("CARGO_HOME"),
            "{all}"
        );
    }
}

#[test]
fn check_changes_nothing() {
    let sb = Sandbox::new("check");
    let out = sb.run(&["mac", "check"]);
    assert!(ok(&out), "{}", text(&out.stderr));
    let out = sb.run(&["win", "check"]);
    assert!(ok(&out), "{}", text(&out.stderr));
    let calls = sb.calls();
    assert_eq!(names(&calls), ["ssh", "ssh"]);
    let mac = calls[0].stdin.join("\n");
    for tool in ["uname", "cargo", "rustc", "clang", "git", "df -k"] {
        assert!(mac.contains(tool), "{tool}: {mac}");
    }
    for line in &calls[0].stdin {
        let first = line.split_whitespace().next().unwrap_or("");
        assert!(
            !["mkdir", "rm", "mv", "cp", "tee", "touch"].contains(&first),
            "{line}"
        );
    }
    let win = calls[1].args.last().unwrap();
    assert!(win.starts_with("cmd /c \""), "{win}");
    for tool in [
        "ver",
        "cargo --version",
        "rustc --version",
        "clang --version",
        "git --version",
        "reg query",
        "Get-Item",
        "PSDrive.Free",
        // The whole `if` is closed before the free space, or the else branch swallows it.
        "(if exist work\\proj\\ (echo workdir: present & cd /d work\\proj) else (echo workdir: absent)) & echo free bytes: & powershell",
    ] {
        assert!(win.contains(tool), "{tool}: {win}");
    }
    for word in ["mkdir", "del ", "rmdir", "move", "copy", "> "] {
        assert!(!win.contains(word), "{word}: {win}");
    }
}

#[test]
fn build_and_run_log_inside_the_work_directory() {
    let sb = Sandbox::new("run");
    let log = format!("_remote/run-{STAMP}.log");

    let out = sb.run(&["mac", "run", "echo", "a b", "it's"]);
    assert!(ok(&out), "{}", text(&out.stderr));
    let out = sb.run(&["mac", "build"]);
    assert!(ok(&out), "{}", text(&out.stderr));
    let out = sb.run(&["mac", "build", "--release", "-p", "x"]);
    assert!(ok(&out), "{}", text(&out.stderr));
    let calls = sb.calls();
    assert_eq!(names(&calls), ["ssh", "ssh", "ssh"]);
    let run = &calls[0].stdin;
    assert!(run.contains(&format!("L='{log}'")), "{run:?}");
    assert!(run.contains(&"cd \"$W\"".to_string()));
    assert!(run.contains(&"W='work/proj'".to_string()));
    assert!(
        run.contains(&"'echo' 'a b' 'it'\\''s'; } 2>&1 | tee \"$L\"".to_string()),
        "{run:?}"
    );
    let build = &calls[1].stdin;
    assert!(
        build.contains(&"'cargo' 'build' '--workspace'; } 2>&1 | tee \"$L\"".to_string()),
        "{build:?}"
    );
    assert!(build.contains(&format!("L='_remote/build-{STAMP}.log'")));
    let build2 = &calls[2].stdin;
    assert!(
        build2.contains(&"'cargo' 'build' '--release' '-p' 'x'; } 2>&1 | tee \"$L\"".to_string()),
        "{build2:?}"
    );

    // Windows: one cmd.exe command line, through an explicit `cmd /c`.
    let sb = Sandbox::new("run_win");
    let out = sb.run(&["win", "run", "cargo", "test", "x=y"]);
    assert!(ok(&out), "{}", text(&out.stderr));
    let calls = sb.calls();
    assert_eq!(names(&calls), ["ssh"]);
    let line = calls[0].args.last().unwrap();
    assert!(
        line.starts_with("cmd /c \"") && line.ends_with('"'),
        "{line}"
    );
    assert!(line.contains("cd /d work\\proj"), "{line}");
    assert!(line.contains("cargo test x=y"), "{line}");
    assert!(
        line.contains(&format!("_remote\\run-{STAMP}.log")),
        "{line}"
    );

    // An argument that cmd.exe cannot be given safely is refused before anything runs.
    let sb = Sandbox::new("run_win_bad");
    for bad in [
        "a\"b",
        "%PATH%",
        "a^b",
        "a&b",
        "x>y",
        "a|b",
        "(",
        "a)",
        "a b&c",
        "x<y",
        "a b",
        "$x",
        "$(id)",
        "a`b",
        "\u{e9}",
        "\u{201c}x",
    ] {
        for cmd in [&["run", "echo"][..], &["build"]] {
            let mut args = vec!["win"];
            args.extend_from_slice(cmd);
            args.push(bad);
            let out = sb.run(&args);
            assert_eq!(out.status.code(), Some(1), "{args:?}");
        }
    }
    assert!(sb.calls().is_empty());
}

/// Every command line that goes to the Windows host is `cmd /c "<line>"`, whose meaning must be
/// the same under cmd.exe and PowerShell 7 (the sshd default shell is one of them): ASCII only,
/// no inner quote, no `$` and no backtick (PowerShell would expand or escape).
fn assert_same_under_both_shells(line: &str) {
    assert!(
        line.starts_with("cmd /c \"") && line.ends_with('"'),
        "not a cmd /c line: {line}"
    );
    let inner = &line["cmd /c \"".len()..line.len() - 1];
    for bad in ['"', '$', '`', '\'', '\n', '\r'] {
        assert!(!inner.contains(bad), "{bad:?} in: {line}");
    }
    assert!(line.is_ascii(), "non-ASCII in: {line}");
}

#[test]
fn windows_lines_mean_the_same_under_cmd_and_powershell() {
    let sb = Sandbox::new("win_lines");
    let files = put_files(&sb, &["tool.exe"]);
    let cmds: Vec<Vec<&str>> = vec![
        vec!["check"],
        vec!["sync"],
        vec!["build"],
        vec!["build", "--release", "-p", "x=y,z"],
        vec!["run", "cargo", "--version"],
        vec!["run", "C:\\a\\b.exe", "-x", "a/b"],
        vec!["fetch"],
        vec!["put", files[0].as_str()],
    ];
    for cmd in &cmds {
        let mut args = vec!["win"];
        args.extend_from_slice(cmd);
        let out = sb.run(&args);
        assert!(ok(&out), "{args:?}: {}", text(&out.stderr));
    }
    let calls = sb.calls();
    let lines: Vec<&String> = calls
        .iter()
        .filter(|c| c.name == "ssh")
        .map(|c| c.args.last().unwrap())
        .collect();
    assert!(lines.len() >= 10, "{lines:?}");
    for line in lines {
        assert_same_under_both_shells(line);
    }

    // The dry run prints the same lines (shell-escaped by `printf %q`: the two outer quotes
    // are the only `\"`, and nothing needs `$` or a backtick).
    for cmd in &cmds {
        let mut args = vec!["--dry-run", "win"];
        args.extend_from_slice(cmd);
        let out = sb.run(&args);
        assert!(ok(&out), "{args:?}: {}", text(&out.stderr));
        for line in text(&out.stdout).lines().filter(|l| l.starts_with("+ ssh")) {
            assert_eq!(line.matches("\\\"").count(), 2, "{line}");
            assert!(!line.contains('$') && !line.contains('`'), "{line}");
            assert!(line.is_ascii(), "{line}");
        }
    }
}

#[test]
fn put_name_guard() {
    for name in [
        "hello",
        "a.bin",
        "app-v1_2.exe",
        "x",
        "console.txt",
        "com10",
        "com0",
        "nul-x",
        "lpt",
        "con_x.bin",
    ] {
        assert_eq!(guard("rr_put_name_problem", &[name]).0, Some(0), "{name}");
    }
    for name in [
        "",
        "-x",
        ".env",
        ".env.local",
        ".env.sample",
        "a b",
        "a;b",
        "a$b",
        "a\"b",
        "a'b",
        "a\nb",
        "a:b",
        "a*b",
        "CON",
        "con.txt",
        "Nul.bin",
        "aux",
        "PRN.x.y",
        "COM1",
        "com9.exe",
        "LPT1",
        "lpt9.a",
        "a.",
    ] {
        assert_eq!(guard("rr_put_name_problem", &[name]).0, Some(1), "{name:?}");
    }
}

/// Untracked files to send, in a directory outside the repository.
fn put_files(sb: &Sandbox, names: &[&str]) -> Vec<String> {
    let dir = sb.fake.join("cross");
    fs::create_dir_all(&dir).unwrap();
    names
        .iter()
        .map(|n| {
            fs::write(dir.join(n), "binary\n").unwrap();
            dir.join(n).display().to_string()
        })
        .collect()
}

#[test]
fn put_copies_files_into_the_inputs_directory() {
    let sb = Sandbox::new("put_mac");
    let before = sb.tree();
    let files = put_files(&sb, &["hello", "a.bin"]);
    let out = sb.run(&["mac", "put", &files[0], &files[1]]);
    assert!(ok(&out), "{}", text(&out.stderr));
    let calls = sb.calls();
    assert_eq!(names(&calls), ["ssh", "rsync"]);
    assert!(calls[0].stdin.contains(&"W='work/proj'".to_string()));
    assert!(
        calls[0]
            .stdin
            .contains(&"mkdir -p \"$W/_remote/in\"".to_string())
    );
    let args = &calls[1].args;
    let n = args.len();
    assert_eq!(args[n - 1], "fake-mac-host:work/proj/_remote/in/");
    assert_eq!(args[n - 3..n - 1], files[..]);
    assert!(args.iter().any(|a| a == "-tp"), "{args:?}");
    assert_eq!(sb.tree(), before, "nothing is written in the repository");

    let sb = Sandbox::new("put_win");
    let files = put_files(&sb, &["hello.exe"]);
    let out = sb.run(&["win", "put", &files[0]]);
    assert!(ok(&out), "{}", text(&out.stderr));
    let calls = sb.calls();
    assert_eq!(names(&calls), ["ssh", "scp"]);
    assert_eq!(
        calls[0].args.last().unwrap(),
        "cmd /c \"if not exist work\\proj\\_remote\\in\\ mkdir work\\proj\\_remote\\in\""
    );
    let args = &calls[1].args;
    assert_eq!(args[args.len() - 1], "fake-win-host:work/proj/_remote/in/");
    assert_eq!(args[args.len() - 2], files[0]);

    // A relative path is passed as ./path, so that it is never read as host:path.
    let sb = Sandbox::new("put_rel");
    put_files(&sb, &["rel.bin"]);
    let out = sb
        .command(&["mac", "put", "../fake/cross/rel.bin"])
        .output()
        .unwrap();
    assert!(ok(&out), "{}", text(&out.stderr));
    let calls = sb.calls();
    let args = &calls[1].args;
    assert_eq!(args[args.len() - 2], "./../fake/cross/rel.bin");

    // A dry run prints and invokes nothing.
    let sb = Sandbox::new("put_dry");
    let files = put_files(&sb, &["hello"]);
    for side in ["mac", "win"] {
        let out = sb.run(&["--dry-run", side, "put", &files[0]]);
        assert!(ok(&out), "{}", text(&out.stderr));
        assert!(
            text(&out.stdout).contains("_remote/in/"),
            "{}",
            text(&out.stdout)
        );
    }
    assert!(sb.calls().is_empty());
}

#[test]
fn put_refuses_what_is_not_a_plain_file() {
    let sb = Sandbox::new("put_bad");
    let dir = sb.fake.join("cross");
    let good = put_files(&sb, &["good", ".env", ".env.local", "-dash", "a b", "a;b"]);
    fs::create_dir_all(dir.join("sub")).unwrap();
    std::os::unix::fs::symlink("good", dir.join("link")).unwrap();
    fs::create_dir_all(dir.join("other")).unwrap();
    fs::write(dir.join("other/good"), "x").unwrap();
    let path = |n: &str| dir.join(n).display().to_string();
    for (what, args) in [
        (".env", vec![path(".env")]),
        (".env.*", vec![path(".env.local")]),
        ("dash", vec![path("-dash")]),
        ("space", vec![path("a b")]),
        ("semicolon", vec![path("a;b")]),
        ("directory", vec![path("sub")]),
        ("symlink", vec![path("link")]),
        ("missing", vec![path("missing")]),
        ("one bad among good", vec![good[0].clone(), path(".env")]),
        ("same base name", vec![good[0].clone(), path("other/good")]),
    ] {
        for side in ["mac", "win"] {
            let mut argv: Vec<&str> = vec![side, "put"];
            argv.extend(args.iter().map(String::as_str));
            let out = sb.run(&argv);
            assert_eq!(out.status.code(), Some(1), "{side}: {what}");
        }
    }
    assert!(
        sb.calls().is_empty(),
        "nothing is invoked for a refused file"
    );
}

#[test]
fn repository_files_name_no_host_or_path() {
    // The values live only in .env, so the test cannot look for them. It checks that the files
    // that talk about the remote hosts have only variable names: no `user@host`, no IPv4
    // address, no home directory path, and no `ssh <word>` that names a host.
    let files = [
        "scripts/remote.sh",
        "scripts/env.sh",
        ".env.sample",
        "docs/design/15-gpu-and-remote.md",
        "docs/tasks/features/FEAT-0052-remote-scripts.md",
    ];
    // Words that can follow `ssh` in the prose of these files without naming a host.
    let prose = [
        "to", "and", "or", "for", "is", "the", "a", "that", "in", "with", "from", "starts", "runs",
        "never",
    ];
    for f in files {
        let body = fs::read_to_string(root().join(f)).unwrap();
        for (n, line) in body.lines().enumerate() {
            let at = format!("{f}:{}: {line}", n + 1);
            assert!(!has_ipv4(line), "an IPv4 address: {at}");
            assert!(!has_user_at_host(line), "user@host: {at}");
            for home in ["/Users/", "/home/", "C:\\Users", "C:/Users"] {
                assert!(!line.contains(home), "a home directory path: {at}");
            }
            // Prose or a comment may say "ssh config" or "ssh alias"; code may not name a host.
            let prose_line = line.trim_start().starts_with('#') || f.ends_with(".md");
            for (i, _) in line.match_indices("ssh ") {
                let standalone = i == 0 || !line.as_bytes()[i - 1].is_ascii_alphanumeric();
                let word: String = line[i + 4..]
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.'))
                    .collect();
                if standalone && !word.is_empty() && !prose.contains(&word.as_str()) {
                    assert!(
                        prose_line && !word.contains('.'),
                        "`ssh {word}` names a host? {at}"
                    );
                }
            }
        }
    }
}

fn has_ipv4(line: &str) -> bool {
    line.split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .any(|tok| {
            let parts: Vec<&str> = tok.split('.').collect();
            parts.len() == 4
                && parts
                    .iter()
                    .all(|p| !p.is_empty() && p.len() <= 3 && p.chars().all(|c| c.is_ascii_digit()))
        })
}

/// `name@host.tld` in a line (an e-mail address or an ssh target).
fn has_user_at_host(line: &str) -> bool {
    line.split_whitespace().any(|tok| {
        tok.split_once('@').is_some_and(|(user, host)| {
            !user.is_empty()
                && user
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
                && host.contains('.')
                && host
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphanumeric())
        })
    })
}
