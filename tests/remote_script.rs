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
/// transfer would leave (the tar that `scp` was given, the files that a fetch brings) and what
/// the host prints when sync reads the list of the previous sync (`$FAKE_DIR/synced.lst`, after a
/// line that a shell startup file could print; Windows lines end in CR LF). `rsync` keeps a copy
/// of the list that macOS sync sends (`$FAKE_DIR/sent-synced.new`). `FAKE_RSYNC_FAIL=all` fails
/// every `rsync`, `=list` only the one that sends that list; `FAKE_SCP_FAIL` fails every `scp`.
const FAKE: &str = r#"#!/bin/bash
name="$(basename "$0")"
{ printf 'CALL\t%s' "$name"; for a in "$@"; do printf '\t%s' "$a"; done; printf '\n'; } >> "$FAKE_LOG"
stdin_copy="$FAKE_DIR/stdin.$$"
: > "$stdin_copy"
if [ ! -t 0 ]; then
  cat > "$stdin_copy"
  tr '\0' '\n' < "$stdin_copy" | sed 's/^/IN\t/' >> "$FAKE_LOG"
fi
last="${!#}"
case "$name" in
  ssh)
    case "$*" in *"tar -cf"*) if [ -n "${FAKE_TAR_FAIL:-}" ]; then rm -f "$stdin_copy"; exit 1; fi ;; esac
    if grep -q 'cirka-synced-list' "$stdin_copy" || [[ "$*" == *cirka-synced-list* ]]; then
      echo "a line that a shell startup file printed"
      if [ -f "$FAKE_DIR/synced.lst" ]; then
        echo "cirka-synced-list: present"; cat "$FAKE_DIR/synced.lst"
      else
        echo "cirka-synced-list: none"
      fi | if [[ "$*" == *"cmd /d /v:off /c"* ]]; then sed 's/$/\r/'; else cat; fi
    fi
    ;;
esac
rm -f "$stdin_copy"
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
        mkdir -p "$FAKE_DIR/payload/tmp"
        echo tmp > "$FAKE_DIR/payload/tmp/t"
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
    case "${FAKE_RSYNC_FAIL:-}:$last" in all:* | list:*synced.new) exit 1 ;; esac
    for a in "$@"; do
      case "$a" in */synced.new) if [ -f "$a" ]; then cp "$a" "$FAKE_DIR/sent-synced.new"; fi ;; esac
    done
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
        "target",
        "_build",
        "_remote",
        "docs/artifacts",
        "targetx",
        // Without regard to case, as on a case-insensitive host.
        "Target/x",
        "_REMOTE/synced.lst",
        "Docs/Artifacts/x",
        "_Build/y",
        "TARGET",
        "Targetx/y",
    ]);
    assert_eq!(code, Some(0));
    assert_eq!(
        out,
        "a.rs\n.env.sample\nsp ace\nt/target/keep\ntargetx\nTargetx/y\n"
    );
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
    assert_eq!(names(&calls), ["ssh", "rsync", "rsync", "ssh"]);
    assert!(
        text(&out.stdout).contains("the first sync of this work directory"),
        "{}",
        text(&out.stdout)
    );

    // The directory is made inside the home, by a fixed script on stdin, which also prints the
    // list of the previous sync.
    assert_eq!(calls[0].args.last().map(String::as_str), Some("-s"));
    assert!(
        calls[0]
            .stdin
            .iter()
            .any(|l| l.contains("cat _remote/synced.lst")),
        "{:?}",
        calls[0].stdin
    );
    assert!(
        calls[0].stdin.contains(&"W='work/proj'".to_string()),
        "{:?}",
        calls[0].stdin
    );
    let mk = calls[0].stdin.iter().position(|l| l == "mkdir -p \"$W\"");
    let cd = calls[0].stdin.iter().position(|l| l == "cd \"$W\"");
    assert!(mk.is_some() && mk < cd, "{:?}", calls[0].stdin);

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
    // The first sync removes nothing and keeps the list of the files it sent.
    let (removed, listed) = mac_removal(&sb, &calls);
    assert!(removed.is_empty(), "{removed:?}");
    assert_eq!(listed, tracked());
    assert_eq!(sb.leftovers(), 0);
}

/// The paths that the removal script of macOS sync removes, and the list that it keeps. The
/// calls are those of one sync: read the old list, send the files, send the new list (as a file,
/// into `_remote/`), and run the removal script.
fn mac_removal(sb: &Sandbox, calls: &[Call]) -> (Vec<String>, BTreeSet<String>) {
    assert_eq!(names(calls), ["ssh", "rsync", "rsync", "ssh"]);
    let list = &calls[2];
    let n = list.args.len();
    assert!(list.args.iter().any(|a| a == "-t"), "{:?}", list.args);
    assert!(
        list.args[n - 2].ends_with("/sync/_remote/synced.new"),
        "{:?}",
        list.args
    );
    assert_eq!(
        list.args[n - 1],
        "fake-mac-host:work/proj/_remote/synced.new"
    );
    let call = &calls[3];
    let lines = &call.stdin;
    assert_eq!(call.args.last().map(String::as_str), Some("-s"));
    assert!(lines.contains(&"W='work/proj'".to_string()), "{lines:?}");
    let cd = lines.iter().position(|l| l == "cd \"$W\"").unwrap();
    assert!(lines[..cd].contains(&"set -e".to_string()), "{lines:?}");
    assert_eq!(lines[cd + 1], "mkdir -p _remote/tmp", "{lines:?}");
    assert_eq!(
        lines[cd + 2],
        "TMPDIR=\"$PWD/_remote/tmp\"; export TMPDIR",
        "{lines:?}"
    );
    assert!(!lines.iter().any(|l| l.contains("<<")), "{lines:?}");
    let removed: Vec<String> = lines
        .iter()
        .filter_map(|l| l.strip_prefix("rr_rm '"))
        .map(|l| l.strip_suffix('\'').unwrap().to_string())
        .collect();
    let n = lines.len();
    assert_eq!(
        lines[n - 2..],
        [
            "if [ ! -f _remote/synced.new ]; then echo \"sync: _remote/synced.new is missing, so the old list is kept\" >&2; exit 1; fi".to_string(),
            "mv -f _remote/synced.new _remote/synced.lst".to_string(),
        ]
    );
    let listed = fs::read_to_string(sb.fake.join("sent-synced.new"))
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    (removed, listed)
}

#[test]
fn win_sync_builds_a_tar_of_the_tracked_files() {
    let sb = Sandbox::new("win_sync");
    let out = sb.run(&["win", "sync"]);
    assert!(ok(&out), "{}", text(&out.stderr));
    let calls = sb.calls();
    assert_eq!(names(&calls), ["ssh", "scp", "ssh"]);
    assert!(
        text(&out.stdout).contains("the first sync of this work directory"),
        "{}",
        text(&out.stdout)
    );

    let cmd_of = |c: &Call| c.args.last().cloned().unwrap();
    assert_eq!(cmd_of(&calls[0]), WIN_READ_LIST);
    assert_eq!(cmd_of(&calls[2]), WIN_UNPACK);
    assert_eq!(cmd_of(&calls[1]), "fake-win-host:work/proj/cirka-sync.tar");

    let listing = Command::new("tar")
        .arg("-tf")
        .arg(sb.fake.join("sent.tar"))
        .output()
        .unwrap();
    assert!(ok(&listing), "{}", text(&listing.stderr));
    let in_tar: Vec<String> = text(&listing.stdout).lines().map(str::to_string).collect();
    let set: BTreeSet<String> = in_tar.iter().cloned().collect();
    let mut want = tracked();
    want.extend(WIN_SYNC_FILES.iter().map(|f| f.to_string()));
    assert_eq!(set, want);
    assert_eq!(in_tar.len(), set.len(), "no duplicates and no directories");
    // The first sync removes nothing and keeps the list of the files it sent.
    assert_eq!(member(&sb, "_remote/sync-remove.lst"), "");
    assert_eq!(member(&sb, "_remote/sync-parents.lst"), "");
    let listed: BTreeSet<String> = member(&sb, "_remote/synced.new")
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(listed, tracked());
    assert_eq!(sb.leftovers(), 0, "the local tar is removed");
}

/// The command that makes the Windows work directory and prints the previous sync's list.
const WIN_READ_LIST: &str = "cmd /d /v:off /c \"(if not exist work\\proj\\ mkdir work\\proj) && (if exist work\\proj\\_remote\\synced.lst (echo cirka-synced-list: present& type work\\proj\\_remote\\synced.lst) else (echo cirka-synced-list: none))\"";
/// The command that unpacks the Windows tar and removes the files of the previous sync.
const WIN_UNPACK: &str = "cmd /d /v:off /c \"cd /d work\\proj && tar -xf cirka-sync.tar && del cirka-sync.tar && call _remote\\cirka-sync.cmd\"";
/// The files that Windows sync adds to its tar, besides the tracked ones.
const WIN_SYNC_FILES: [&str; 5] = [
    "_remote/synced.new",
    "_remote/sync-remove.lst",
    "_remote/sync-parents.lst",
    "_remote/cirka-sync.cmd",
    "_remote/cirka-toolchain.cmd",
];

/// A member of the tar that the last Windows sync sent.
fn member(sb: &Sandbox, name: &str) -> String {
    let out = Command::new("tar")
        .arg("-xOf")
        .arg(sb.fake.join("sent.tar"))
        .arg(name)
        .output()
        .unwrap();
    assert!(ok(&out), "{name}: {}", text(&out.stderr));
    text(&out.stdout)
}

/// `_remote/cirka-sync.cmd`, byte for byte (CR LF), as every Windows sync writes it.
const WIN_SYNC_CMD: &str = concat!(
    "@echo off\r\n",
    "rem Written by scripts/remote.sh (sync); run there after the files are unpacked. BUG-0178.\r\n",
    "rem Removes the files of the previous sync that this one did not send, then keeps the new list.\r\n",
    "setlocal EnableExtensions DisableDelayedExpansion\r\n",
    "if not exist \"_remote\\tmp\\\" mkdir \"_remote\\tmp\"\r\n",
    "del /f /q \"_remote\\tmp\\sync-links.lst\" \"_remote\\tmp\\sync-failed.lst\" 2>nul\r\n",
    "for /f \"usebackq eol=| delims=\" %%d in (\"_remote\\sync-parents.lst\") do for %%A in (\"%%d\") do (\r\n",
    "  if not \"%%~aA\"==\"\" (\r\n",
    "    echo %%~aA| findstr /l \"l\" >nul\r\n",
    "    if not errorlevel 1 (>>\"_remote\\tmp\\sync-links.lst\" echo %%d)\r\n",
    "  )\r\n",
    ")\r\n",
    "if exist \"_remote\\tmp\\sync-links.lst\" (\r\n",
    "  echo sync: refusing to remove anything, so the old list is kept: these parent directories are links or junctions: 1>&2\r\n",
    "  type \"_remote\\tmp\\sync-links.lst\" 1>&2\r\n",
    "  exit /b 1\r\n",
    ")\r\n",
    "for /f \"usebackq eol=| delims=\" %%p in (\"_remote\\sync-remove.lst\") do (\r\n",
    "  if exist \"%%p\\\" (\r\n",
    "    echo sync: kept %%p, it is a directory now\r\n",
    "  ) else if exist \"%%p\" (\r\n",
    "    del /f /q /a \"%%p\" 2>nul\r\n",
    "    if exist \"%%p\" (>>\"_remote\\tmp\\sync-failed.lst\" echo %%p) else echo sync: removed %%p\r\n",
    "  )\r\n",
    ")\r\n",
    "if exist \"_remote\\tmp\\sync-failed.lst\" (\r\n",
    "  echo sync: these files could not be removed, so the old list is kept: 1>&2\r\n",
    "  type \"_remote\\tmp\\sync-failed.lst\" 1>&2\r\n",
    "  exit /b 1\r\n",
    ")\r\n",
    "del /f /q \"_remote\\sync-remove.lst\" \"_remote\\sync-parents.lst\"\r\n",
    "move /y \"_remote\\synced.new\" \"_remote\\synced.lst\" >nul || exit /b 1\r\n",
);

/// `_remote/cirka-toolchain.cmd`, byte for byte (CR LF), as every Windows sync writes it.
const WIN_TOOLCHAIN_CMD: &str = concat!(
    "@echo off\r\n",
    "rem Written by scripts/remote.sh (sync); called by build and run when the toolchain is missing.\r\n",
    "rem Installs a private rustup and the pinned toolchain under _remote. BUG-0176.\r\n",
    "setlocal EnableExtensions DisableDelayedExpansion\r\n",
    "set \"CH=%~1\"\r\n",
    "set \"T=x86_64-pc-windows-msvc\"\r\n",
    "set \"U=https://static.rust-lang.org/rustup/dist/%T%/rustup-init.exe\"\r\n",
    "set \"D=_remote\\tmp\\rustup-init.exe\"\r\n",
    "if \"%CH%\"==\"\" (echo toolchain: no channel was given 1>&2 & exit /b 1)\r\n",
    "if not defined RUSTUP_HOME (echo toolchain: RUSTUP_HOME is not set 1>&2 & exit /b 1)\r\n",
    "if not defined CARGO_HOME (echo toolchain: CARGO_HOME is not set 1>&2 & exit /b 1)\r\n",
    "set \"R=%CARGO_HOME%\\bin\\rustup.exe\"\r\n",
    "if exist \"%R%\" goto toolchain\r\n",
    "if not exist \"_remote\\tmp\\\" mkdir \"_remote\\tmp\"\r\n",
    "echo toolchain: downloading rustup-init.exe into _remote\\tmp, first time only\r\n",
    "curl.exe -q --ssl-no-revoke --proto =https --tlsv1.2 -fsSL -o \"%D%\" \"%U%\" || exit /b 1\r\n",
    "curl.exe -q --ssl-no-revoke --proto =https --tlsv1.2 -fsSL -o \"%D%.sha256\" \"%U%.sha256\" || exit /b 1\r\n",
    "certutil -hashfile \"%D%\" SHA256 >\"%D%.hash\" || goto badsum\r\n",
    "set \"WANT=\"\r\n",
    "for /f \"usebackq tokens=1\" %%h in (\"%D%.sha256\") do if not defined WANT set \"WANT=%%h\"\r\n",
    "set \"GOT=\"\r\n",
    "for /f \"usebackq skip=1 delims=\" %%h in (\"%D%.hash\") do if not defined GOT set \"GOT=%%h\"\r\n",
    "if not defined WANT goto badsum\r\n",
    "if not defined GOT goto badsum\r\n",
    "set \"GOT=%GOT: =%\"\r\n",
    "if /i not \"%WANT%\"==\"%GOT%\" goto badsum\r\n",
    "echo toolchain: rustup-init.exe matches its published SHA-256\r\n",
    "if not exist \"%CARGO_HOME%\\bin\\\" mkdir \"%CARGO_HOME%\\bin\"\r\n",
    "move /y \"%D%\" \"%R%\" >nul || exit /b 1\r\n",
    "del /f /q \"%D%.sha256\" \"%D%.hash\"\r\n",
    ":toolchain\r\n",
    "\"%R%\" set auto-self-update disable || exit /b 1\r\n",
    "\"%R%\" set profile minimal || exit /b 1\r\n",
    "echo toolchain: installing the pinned toolchain under _remote/rustup, first time only\r\n",
    "\"%R%\" toolchain install || exit /b 1\r\n",
    "if not exist \"%RUSTUP_HOME%\\toolchains\\%CH%-%T%\\bin\\cargo.exe\" (echo toolchain: the install did not produce the cargo of %CH%-%T% 1>&2 & exit /b 1)\r\n",
    "exit /b 0\r\n",
    ":badsum\r\n",
    "echo toolchain: the SHA-256 of rustup-init.exe does not match the published one, so it is not run 1>&2\r\n",
    "del /f /q \"%D%\" \"%D%.sha256\" \"%D%.hash\" 2>nul\r\n",
    "exit /b 1\r\n",
);

#[test]
fn windows_batch_files_are_written_byte_for_byte() {
    let sb = Sandbox::new("win_batch_bytes");
    old_list(&sb, &["old/gone.rs", "a&b (1)/c.txt"]);
    let out = sb.run(&["win", "sync"]);
    assert!(ok(&out), "{}", text(&out.stderr));
    assert_eq!(member(&sb, "_remote/cirka-sync.cmd"), WIN_SYNC_CMD);
    assert_eq!(
        member(&sb, "_remote/cirka-toolchain.cmd"),
        WIN_TOOLCHAIN_CMD
    );
    assert_eq!(
        member(&sb, "_remote/sync-remove.lst"),
        "old\\gone.rs\r\na&b (1)\\c.txt\r\n"
    );
    assert_eq!(
        member(&sb, "_remote/sync-parents.lst"),
        "a&b (1)\r\nold\r\n"
    );
    // Delayed expansion is off before anything else, the parents are checked before anything is
    // removed, and a failure leaves before the old list is replaced.
    let at = |w: &str| {
        WIN_SYNC_CMD
            .find(w)
            .unwrap_or_else(|| panic!("{w}: {WIN_SYNC_CMD}"))
    };
    let order = [
        "setlocal EnableExtensions DisableDelayedExpansion",
        "in (\"_remote\\sync-parents.lst\") do",
        "if exist \"_remote\\tmp\\sync-links.lst\" (",
        "in (\"_remote\\sync-remove.lst\") do",
        "if exist \"_remote\\tmp\\sync-failed.lst\" (",
        "move /y \"_remote\\synced.new\" \"_remote\\synced.lst\"",
    ];
    let pos: Vec<usize> = order.iter().map(|&w| at(w)).collect();
    assert!(pos.windows(2).all(|w| w[0] < w[1]), "{pos:?}");
    // Every curl.exe call skips the revocation check (Schannel writes CryptnetUrlCache under the
    // user's profile for it); the download is checked against its SHA-256 instead.
    let curls: Vec<&str> = WIN_TOOLCHAIN_CMD
        .lines()
        .filter(|l| l.contains("curl.exe"))
        .collect();
    assert_eq!(curls.len(), 2);
    assert!(curls.iter().all(|l| l.contains(" -q --ssl-no-revoke ")));
    for batch in [WIN_SYNC_CMD, WIN_TOOLCHAIN_CMD] {
        assert!(batch.contains("\r\nsetlocal EnableExtensions DisableDelayedExpansion\r\n"));
        assert!(!batch.contains('!'), "{batch}");
        assert!(
            !batch.to_ascii_lowercase().contains("enabledelayed"),
            "{batch}"
        );
    }
}

#[test]
fn mac_rr_rm_removes_files_and_links_only() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("remote_script_rr_rm");
    if dir.exists() {
        fs::remove_dir_all(&dir).unwrap();
    }
    let w = dir.join("w");
    let outside = dir.join("outside");
    for d in [w.join("d"), w.join("a"), outside.clone()] {
        fs::create_dir_all(d).unwrap();
    }
    for f in [
        outside.join("f"),
        w.join("d/in"),
        w.join("a/-x"),
        w.join("plain.txt"),
    ] {
        fs::write(f, "x\n").unwrap();
    }
    // A link to a directory, and links as the parent of a path (at the top and deeper).
    for link in ["ld", "l", "a/l2"] {
        std::os::unix::fs::symlink(&outside, w.join(link)).unwrap();
    }
    let (code, func) = guard("rr_mac_rm_fn", &[]);
    assert_eq!(code, Some(0));
    let script = format!(
        "set -e\n{func}rr_rm d\nrr_rm ld\nrr_rm l/f\nrr_rm a/l2/f\nrr_rm a/-x\nrr_rm plain.txt\nrr_rm missing\n"
    );
    let out = Command::new("sh")
        .arg("-c")
        .arg(&script)
        .current_dir(&w)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(ok(&out), "{}", text(&out.stderr));
    assert_eq!(
        text(&out.stdout),
        "sync: kept d, it is a directory now\n\
         sync: removed ld\n\
         sync: kept l/f, a parent directory is a link\n\
         sync: kept a/l2/f, a parent directory is a link\n\
         sync: removed a/-x\n\
         sync: removed plain.txt\n"
    );
    assert!(w.join("d/in").exists(), "a directory is kept");
    assert!(fs::symlink_metadata(w.join("ld")).is_err(), "the link goes");
    assert!(outside.join("f").exists(), "nothing behind a link goes");
    assert!(fs::symlink_metadata(w.join("l")).is_ok());
    assert!(fs::symlink_metadata(w.join("a/l2")).is_ok());
    assert!(!w.join("a/-x").exists() && !w.join("plain.txt").exists());
}

#[test]
fn a_failed_transfer_keeps_the_old_list() {
    let cases: [(&str, &str, &str, &[&str]); 3] = [
        ("mac", "FAKE_RSYNC_FAIL", "all", &["ssh", "rsync"]),
        ("mac", "FAKE_RSYNC_FAIL", "list", &["ssh", "rsync", "rsync"]),
        ("win", "FAKE_SCP_FAIL", "1", &["ssh", "scp"]),
    ];
    for (side, var, value, want) in cases {
        let sb = Sandbox::new(&format!("sync_fail_{side}_{value}"));
        old_list(&sb, &["old/gone.rs"]);
        let out = sb
            .command(&[side, "sync"])
            .env(var, value)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{side} {var}={value}");
        // The removal (and the replacement of the old list) never runs.
        assert_eq!(names(&sb.calls()), want, "{side} {var}={value}");
        assert!(!text(&out.stdout).contains("sync: done"), "{side}");
        assert_eq!(sb.leftovers(), 0, "{side} {var}={value}");
    }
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
            // in/, rustup/, cargo/ and tmp/ are not brought back; a deeper in/ is kept.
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
            for ex in [
                "--exclude=/in/",
                "--exclude=/rustup/",
                "--exclude=/cargo/",
                "--exclude=/tmp/",
            ] {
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
                "cmd /d /v:off /c \"cd /d work\\proj && tar -cf cirka-fetch.tar -C _remote --exclude=./in --exclude=./rustup --exclude=./cargo --exclude=./tmp .\""
            );
            let scp = &calls[1].args;
            assert!(!scp.iter().any(|a| a == "-r"), "{scp:?}");
            assert_eq!(
                scp[scp.len() - 2],
                "fake-win-host:work/proj/cirka-fetch.tar"
            );
            assert_eq!(
                calls[2].args.last().unwrap(),
                "cmd /d /v:off /c \"cd /d work\\proj && del cirka-fetch.tar\""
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
            so.contains("\"$R\" toolchain install") || so.contains("cirka-toolchain.cmd\\ 1.99.1"),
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
            "cmd /d /v:off /c \"cd /d work\\proj && del cirka-fetch.tar\"",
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
    assert!(pos(mac_check, "toolchain install").is_none());
    assert!(pos(mac_check, "\"$R\"").is_none());
    let win_check = calls[4].args.last().unwrap();
    assert!(
        win_check.starts_with("cmd /d /v:off /c \"set RUSTUP_AUTO_INSTALL=0&& set PATH="),
        "{win_check}"
    );
    assert!(!win_check.contains("RUSTUP_HOME") && !win_check.contains("CARGO_HOME"));
    // check downloads nothing, so it has no setting for the revocation check.
    assert!(
        !win_check.contains("CARGO_HTTP_CHECK_REVOKE"),
        "{win_check}"
    );
    assert!(!win_check.contains("toolchain install") && !win_check.contains("cirka-toolchain"));
    assert!(
        !win_check.contains("rustup ")
            && !win_check.contains("rustup.exe")
            && !win_check.contains("rustup-init"),
        "{win_check}"
    );
    assert!(
        win_check.contains("\\rustup\\toolchains\\")
            && win_check.contains("-x86_64-pc-windows-msvc\\bin\\cargo.exe --version"),
        "{win_check}"
    );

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
        match pos(lines, "\"$R\" toolchain install") {
            Some(t) => {
                assert!(installs, "{lines:?}");
                assert!(at < t && t < tee, "{lines:?}");
                assert!(pos(lines, "first time only").is_some());
                assert!(pos(lines, "rust-toolchain").is_some());
            }
            None => assert!(!installs, "{lines:?}"),
        }
        assert!(at < tee);
        // The toolchain's own bin directory and the private rustup come first in PATH, the
        // proxies are not used, and a stray proxy cannot install anything.
        let auto = pos(lines, "RUSTUP_AUTO_INSTALL=0; export RUSTUP_AUTO_INSTALL").unwrap();
        let ch = pos(lines, "CH='1.99.1'").unwrap();
        let tb = pos(lines, "TB=\"$RUSTUP_HOME/toolchains/$CH-$T/bin\"").unwrap();
        let path = pos(lines, "PATH=\"$TB:$CARGO_HOME/bin:$PATH\"; export PATH").unwrap();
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
        "cmd /d /v:off /c \"set RUSTUP_HOME={state}\\rustup&& set CARGO_HOME={state}\\cargo&& set TEMP={state}\\tmp&& set TMP={state}\\tmp&& set RUSTUP_AUTO_INSTALL=0&& set CARGO_HTTP_CHECK_REVOKE=false&& set PATH={state}\\rustup\\toolchains\\1.99.1-x86_64-pc-windows-msvc\\bin;{state}\\cargo\\bin;{WIN_PATH_REST}&& cd /d work\\proj && (if not exist _remote\\tmp mkdir _remote\\tmp)"
    );
    for (i, installs) in [(5, true), (6, false), (7, true)] {
        let line = calls[i].args.last().unwrap();
        assert!(line.starts_with(&want_start), "{line}");
        // Cargo's downloads do not check certificate revocation (Schannel would write a cache under
        // the user's profile); the crate checksums of Cargo.lock protect them (ADR-272).
        assert!(
            line.contains("&& set CARGO_HTTP_CHECK_REVOKE=false&& "),
            "{line}"
        );
        assert_eq!(line.contains("cirka-toolchain.cmd"), installs, "{line}");
        if installs {
            assert!(
                line.contains(" && (if not exist _remote\\rustup\\toolchains\\1.99.1-x86_64-pc-windows-msvc\\bin\\cargo.exe (if exist rust-toolchain.toml (if exist _remote\\cirka-toolchain.cmd (call _remote\\cirka-toolchain.cmd 1.99.1) else (echo toolchain: _remote\\cirka-toolchain.cmd is missing. Run sync first. & exit /b 1)))) && (("),
                "{line}"
            );
        }
        // rustup is never run by its name (only the private one, from the batch file).
        assert!(!line.contains(" rustup"), "{line}");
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
    for tool in [
        "uname",
        "cargo",
        "rustc",
        "clang",
        "git",
        "df -k",
        "xcode-select -p",
    ] {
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
    assert!(win.starts_with("cmd /d /v:off /c \""), "{win}");
    for tool in [
        "ver",
        "(if exist work\\proj\\_remote\\rustup\\toolchains\\1.99.1-x86_64-pc-windows-msvc\\bin\\cargo.exe (work\\proj\\_remote\\rustup\\toolchains\\1.99.1-x86_64-pc-windows-msvc\\bin\\cargo.exe --version & work\\proj\\_remote\\rustup\\toolchains\\1.99.1-x86_64-pc-windows-msvc\\bin\\rustc.exe --version) else (echo cargo and rustc: no toolchain under _remote yet))",
        "clang --version",
        "git --version",
        "reg query",
        // The whole `if` is closed before the free space, or the else branch swallows it. The free
        // space is the last line of `dir`, which is printed as it is (its words depend on the
        // language of the system).
        "(if exist work\\proj\\ (echo workdir: present & cd /d work\\proj) else (echo workdir: absent)) & echo free space is on the last line of dir: & dir /-c /a:d\"",
    ] {
        assert!(win.contains(tool), "{tool}: {win}");
    }
    for word in ["mkdir", "del ", "rmdir", "move", "copy", "> "] {
        assert!(!win.contains(word), "{word}: {win}");
    }
    // No PowerShell, whose first use writes caches under %LOCALAPPDATA%, and no `for /f` over a
    // command, which would start a cmd.exe without /d.
    let lower = win.to_ascii_lowercase();
    assert!(
        !lower.contains("powershell") && !lower.contains("pwsh") && !lower.contains("for /f"),
        "{win}"
    );
    // No proxy runs: cargo and rustc are those of the private toolchain, when it is there.
    assert!(
        !win.contains("& cargo --version") && !win.contains("& rustc --version"),
        "{win}"
    );
    for want in [
        "TB=\"$W/_remote/rustup/toolchains/$CH-$T/bin\"",
        "  \"$TB/cargo\" --version 2>&1 | head -n 1",
        "  \"$TB/rustc\" --version 2>&1 | head -n 1",
        "  echo \"cargo and rustc: no toolchain under _remote yet\"",
        "DEV=\"$(xcode-select -p 2>/dev/null)\" || DEV=",
        "for t in clang git; do",
        "  for c in \"$DEV/usr/bin/$t\" \"$DEV/Toolchains/XcodeDefault.xctoolchain/usr/bin/$t\"; do",
        "  if [ -n \"$X\" ]; then \"$X\" --version 2>&1 | head -n 1; else echo \"$t: not found under the developer directory\"; fi",
    ] {
        assert!(calls[0].stdin.contains(&want.to_string()), "{want}: {mac}");
    }
    assert!(!mac.contains("for t in cargo"), "{mac}");
    // No shim of /usr/bin (clang, git, cc, xcrun run xcrun, which may write its cache outside the
    // work directory): the tools are found by path under the developer directory, never by name.
    assert!(
        !mac.contains("command -v") && !mac.contains("xcrun") && !mac.contains("/usr/bin/cc"),
        "{mac}"
    );
    for line in &calls[0].stdin {
        for shim in ["/usr/bin/clang", "/usr/bin/git"] {
            if line.contains(shim) {
                assert!(line.contains(&format!("$DEV{shim}")), "{line}");
            }
        }
        // The loop header and the messages name the tools; no other line has one as a word.
        if line.starts_with("for t in ") || line.contains("echo") {
            continue;
        }
        let words: Vec<&str> = line
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '/' || c == '-'))
            .collect();
        for tool in ["clang", "git", "cc", "xcrun"] {
            assert!(!words.contains(&tool), "{tool}: {line}");
        }
    }
    // Without a usable channel, check says so and still runs.
    fs::write(sb.repo.join("rust-toolchain.toml"), "[toolchain]\n").unwrap();
    for side in ["mac", "win"] {
        assert!(ok(&sb.run(&[side, "check"])), "{side}");
    }
    let calls = sb.calls();
    assert!(calls[2].stdin.contains(&"CH=''".to_string()));
    assert!(
        calls[3]
            .args
            .last()
            .unwrap()
            .contains("& echo cargo and rustc: rust-toolchain.toml has no usable channel &"),
        "{:?}",
        calls[3].args
    );
}

/// What follows the private directories in the Windows PATH of build, run and check: the
/// inherited PATH, with every `\.cargo\bin` entry pointed at a directory that does not exist.
const WIN_PATH_REST: &str = "%PATH:\\.cargo\\bin=\\.cargo\\bin\\cirka-remote-unused%";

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

    // Windows: one cmd.exe command line, through an explicit `cmd /d /v:off /c`.
    let sb = Sandbox::new("run_win");
    let out = sb.run(&["win", "run", "cargo", "test", "x=y"]);
    assert!(ok(&out), "{}", text(&out.stderr));
    let calls = sb.calls();
    assert_eq!(names(&calls), ["ssh"]);
    let line = calls[0].args.last().unwrap();
    assert!(
        line.starts_with("cmd /d /v:off /c \"") && line.ends_with('"'),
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

/// Every command line that goes to the Windows host is `cmd /d /v:off /c "<line>"`, whose meaning must be
/// the same under cmd.exe and PowerShell 7 (the sshd default shell is one of them): ASCII only,
/// no inner quote, no `$` and no backtick (PowerShell would expand or escape).
fn assert_same_under_both_shells(line: &str) {
    assert!(
        line.starts_with("cmd /d /v:off /c \"") && line.ends_with('"'),
        "not a cmd /d /v:off /c line: {line}"
    );
    let inner = &line["cmd /d /v:off /c \"".len()..line.len() - 1];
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
    for line in &lines {
        assert_same_under_both_shells(line);
        // Nothing starts PowerShell (its first use writes caches under %LOCALAPPDATA%), and no
        // `for /f` runs a command (that would start a cmd.exe with its AutoRun).
        let lower = line.to_ascii_lowercase();
        assert!(
            !lower.contains("powershell") && !lower.contains("pwsh"),
            "{line}"
        );
        assert!(!lower.contains("for /f"), "{line}");
    }
    for name in ["_remote/cirka-sync.cmd", "_remote/cirka-toolchain.cmd"] {
        let lower = member(&sb, name).to_ascii_lowercase();
        assert!(
            !lower.contains("powershell") && !lower.contains("pwsh"),
            "{name}"
        );
        // In the batch files a `for /f` reads a file (usebackq and a quoted name), never a command.
        for l in lower.lines().filter(|l| l.contains("for /f")) {
            assert!(l.contains("usebackq") && !l.contains("('"), "{name}: {l}");
        }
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
        "cmd /d /v:off /c \"if not exist work\\proj\\_remote\\in\\ mkdir work\\proj\\_remote\\in\""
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
fn remove_path_guard() {
    for p in [
        "a.rs",
        "old/gone.rs",
        "docs/x (1).md",
        "sp ace.txt",
        ".gitignore",
        "a/.b/c",
        "a/-b",
        "target2/x",
        "x/target/y",
        "_remotex/y",
        "docs/artifactsx",
        // `&` and parentheses are plain characters in a FOR variable of cmd.exe.
        "a&b",
        "x (1)&y.txt",
        "console.txt",
        "com10",
        "x~1/y",
    ] {
        for side in ["mac", "win"] {
            assert_eq!(
                guard("rr_remove_path_problem", &[side, p]).0,
                Some(0),
                "{side} {p}"
            );
        }
    }
    for p in [
        "",
        "/etc/passwd",
        "-rf",
        "../x",
        "a/../../b",
        "a/..",
        "./a",
        "a/./b",
        "a//b",
        "a/",
        "a\\b",
        "a\\..\\..\\b",
        "a\tb",
        "a\u{1b}b",
        "_remote",
        "_remote/in/a",
        "_REMOTE/x",
        "target/debug/x",
        "Target/x",
        "_build/y",
        "docs/artifacts/x",
        // Compared without case, like the others: on the hosts this is the generated directory.
        "Docs/Artifacts/x",
        "DOCS/ARTIFACTS/y/z",
        ".git/config",
        ".GIT/x",
        "CON",
        "nul.txt",
        "a/Com1.c/x",
        "lpt9",
        "x/aux.tar.gz",
    ] {
        for side in ["mac", "win"] {
            let (code, why) = guard("rr_remove_path_problem", &[side, p]);
            assert_eq!(code, Some(1), "{side} {p:?}");
            assert!(!why.is_empty(), "{side} {p:?}");
        }
    }
    // Names that Windows cannot have (del would read * and ? as wildcards).
    for p in [
        "a:b",
        "C:x",
        "a*b",
        "a?b",
        "a\"b",
        "a<b",
        "a>b",
        "a|b",
        "x.",
        "d./x",
        "x ",
        "\u{e9}.txt",
        "a!b",
        "!USERPROFILE!\\notes.txt",
        "!USERPROFILE!/notes.txt",
        "a%b",
        "%USERPROFILE%/x",
        "a^b",
    ] {
        assert_eq!(
            guard("rr_remove_path_problem", &["win", p]).0,
            Some(1),
            "{p:?}"
        );
    }
    for p in ["a:b", "a*b", "x.", "\u{e9}.txt", "a!b", "a%b", "a^b"] {
        assert_eq!(
            guard("rr_remove_path_problem", &["mac", p]).0,
            Some(0),
            "{p:?}"
        );
    }
}

#[test]
fn ancestors_are_unique_and_shortest_first() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("remote_script_ancestors");
    fs::create_dir_all(&dir).unwrap();
    let list = dir.join("paths.lst");
    fs::write(
        &list,
        "z/q\nold/gone.rs\ndocs/x (1).md\nb/c/d/e\nb/c/x\nit.txt\nA/b\n",
    )
    .unwrap();
    let (code, out) = guard("rr_ancestors", &[list.to_str().unwrap()]);
    assert_eq!(code, Some(0));
    assert_eq!(out, "A\nb\ndocs\nold\nz\nb/c\nb/c/d\n");
    fs::write(&list, "a.txt\n").unwrap();
    assert_eq!(guard("rr_ancestors", &[list.to_str().unwrap()]).1, "");
}

/// The list of a previous sync: what is tracked now, plus `extra`.
fn old_list(sb: &Sandbox, extra: &[&str]) {
    let mut lines: Vec<String> = tracked().into_iter().collect();
    lines.extend(extra.iter().map(|s| s.to_string()));
    fs::write(sb.fake.join("synced.lst"), lines.join("\n") + "\n").unwrap();
}

#[test]
fn sync_removes_what_the_previous_sync_copied() {
    // Gone from git: removed. A path that differs from a sent one only in case, a duplicate and
    // an empty line: not removed twice, or at all (both hosts ignore case).
    let extra = [
        "old/gone.rs",
        "README.MD",
        "",
        "docs/x (1).md",
        "old/gone.rs",
        "it's.txt",
    ];
    let sb = Sandbox::new("sync_remove_mac");
    old_list(&sb, &extra);
    let out = sb.run(&["mac", "sync"]);
    assert!(ok(&out), "{}", text(&out.stderr));
    assert!(
        text(&out.stdout).contains("sync: removing 3 file(s) that the previous sync copied"),
        "{}",
        text(&out.stdout)
    );
    let calls = sb.calls();
    let (removed, listed) = mac_removal(&sb, &calls);
    assert_eq!(
        removed,
        ["old/gone.rs", "docs/x (1).md", "it'\\''s.txt"],
        "in the order of the old list, quoted for sh"
    );
    assert_eq!(listed, tracked());
    // A removal is a file only: a directory, or a path under a link, is kept.
    let script = calls[3].stdin.join("\n");
    for want in [
        "if [ -L \"$d\" ]; then",
        "if [ -d \"$1\" ] && [ ! -L \"$1\" ]; then",
        "rm -f -- \"$1\"",
    ] {
        assert!(script.contains(want), "{want}: {script}");
    }
    assert!(
        !script.contains("rm -r") && !script.contains("rmdir"),
        "{script}"
    );
    assert_eq!(sb.leftovers(), 0);

    // Nothing to remove.
    let sb = Sandbox::new("sync_remove_mac_none");
    old_list(&sb, &["README.md"]);
    let out = sb.run(&["mac", "sync"]);
    assert!(ok(&out), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("sync: no file of the previous sync is to be removed"));
    assert!(mac_removal(&sb, &sb.calls()).0.is_empty());

    // Windows: the paths go in the tar, with backslashes and CR LF, for the batch file that the
    // unpacking command calls. The old list arrives with CR LF too.
    let sb = Sandbox::new("sync_remove_win");
    old_list(&sb, &extra);
    let out = sb.run(&["win", "sync"]);
    assert!(ok(&out), "{}", text(&out.stderr));
    assert!(
        text(&out.stdout).contains("sync: removing 3 file(s)"),
        "{}",
        text(&out.stdout)
    );
    let calls = sb.calls();
    assert_eq!(names(&calls), ["ssh", "scp", "ssh"]);
    assert_eq!(calls[0].args.last().unwrap(), WIN_READ_LIST);
    assert_eq!(calls[2].args.last().unwrap(), WIN_UNPACK);
    assert_eq!(
        member(&sb, "_remote/sync-remove.lst"),
        "old\\gone.rs\r\ndocs\\x (1).md\r\nit's.txt\r\n"
    );
    // Their parent directories, once each and the shortest first, which the batch file checks
    // for links and junctions before it removes anything.
    assert_eq!(member(&sb, "_remote/sync-parents.lst"), "docs\r\nold\r\n");
    let batch = member(&sb, "_remote/cirka-sync.cmd");
    assert!(crlf_only(&batch), "CR LF: {batch:?}");
    for want in [
        "for /f \"usebackq eol=| delims=\" %%p in (\"_remote\\sync-remove.lst\") do (",
        "  if exist \"%%p\\\" (",
        "  ) else if exist \"%%p\" (",
        "    del /f /q /a \"%%p\" 2>nul",
        "    if exist \"%%p\" (>>\"_remote\\tmp\\sync-failed.lst\" echo %%p) else echo sync: removed %%p",
        "    echo %%~aA| findstr /l \"l\" >nul",
        "    if not errorlevel 1 (>>\"_remote\\tmp\\sync-links.lst\" echo %%d)",
        "move /y \"_remote\\synced.new\" \"_remote\\synced.lst\" >nul || exit /b 1",
    ] {
        assert!(batch.contains(&format!("{want}\r\n")), "{want}: {batch}");
    }
    assert!(
        !batch.contains("rmdir") && !batch.contains("rd "),
        "{batch}"
    );
    assert_eq!(sb.leftovers(), 0);
}

/// The paths that the last sync of `side` removes, and the list that it keeps.
fn removed_and_listed(sb: &Sandbox, side: &str) -> (Vec<String>, BTreeSet<String>) {
    if side == "mac" {
        mac_removal(sb, &sb.calls())
    } else {
        let removed = member(sb, "_remote/sync-remove.lst")
            .lines()
            .map(|l| l.replace('\\', "/"))
            .collect();
        let listed = member(sb, "_remote/synced.new")
            .lines()
            .map(str::to_string)
            .collect();
        (removed, listed)
    }
}

#[test]
fn sync_keeps_a_bad_old_path_and_goes_on() {
    // An old path that cannot be removed (not valid, or a name that Windows or cmd.exe reads
    // another way) is reported and kept in the new list; the files around it are still copied and
    // the normal ones removed. It never stops the sync, which would copy nothing until someone
    // edits the list on the host.
    let both = [
        "../outside",
        "a/../../b",
        "/etc/passwd",
        "-rf",
        "_remote/in/a",
        "_REMOTE/x",
        "target/debug/x",
        "_build/y",
        "docs/artifacts/z",
        "Docs/Artifacts/z",
        ".git/config",
        "a//b",
        "./a",
        "a\\..\\b",
        ".GIT/x",
        "Target/x",
        "CON",
        "nul.txt",
        "aux.rs",
    ];
    let win_only = ["a:b", "a*b", "x.", "a!b", "a%b", "a^b"];
    for side in ["mac", "win"] {
        let bad: Vec<&str> = if side == "win" {
            both.iter().chain(win_only.iter()).copied().collect()
        } else {
            both.to_vec()
        };
        for p in bad {
            let sb = Sandbox::new(&format!("sync_bad_{side}"));
            old_list(&sb, &["old/fine.rs", p]);
            let out = sb.run(&[side, "sync"]);
            assert!(ok(&out), "{side} {p:?}: {}", text(&out.stderr));
            let so = text(&out.stdout);
            assert!(
                so.contains("sync: removing 1 file(s)"),
                "{side} {p:?}: {so}"
            );
            assert_eq!(so.matches("sync: kept ").count(), 1, "{side} {p:?}: {so}");
            assert!(so.contains("sync: done"), "{side} {p:?}: {so}");
            let (removed, listed) = removed_and_listed(&sb, side);
            // Only the normal file goes; the bad one stays in the list and is reported again.
            assert_eq!(removed, ["old/fine.rs"], "{side} {p:?}");
            let mut want = tracked();
            want.insert(p.to_string());
            assert_eq!(listed, want, "{side} {p:?}");
            assert_eq!(sb.leftovers(), 0, "{side} {p:?}");
        }
    }
}

#[test]
fn names_that_the_other_side_made_do_not_stop_the_sync() {
    // `aux.rs` is a device name on Windows, and `!` and `%` are read by cmd.exe: names that macOS
    // can have. Windows keeps all three; macOS removes the last two (`aux.rs` is a device name
    // for both guards).
    let extra = ["old/gone.rs", "aux.rs", "a!b", "p%q"];
    for (side, removed, kept) in [
        ("win", vec!["old/gone.rs"], 3),
        ("mac", vec!["old/gone.rs", "a!b", "p%q"], 1),
    ] {
        let sb = Sandbox::new(&format!("sync_other_side_{side}"));
        old_list(&sb, &extra);
        let out = sb.run(&[side, "sync"]);
        assert!(ok(&out), "{side}: {}", text(&out.stderr));
        let so = text(&out.stdout);
        assert_eq!(so.matches("sync: kept ").count(), kept, "{side}: {so}");
        let (got, listed) = removed_and_listed(&sb, side);
        assert_eq!(got, removed, "{side}");
        let mut want = tracked();
        want.extend(
            ["aux.rs", "a!b", "p%q"]
                .map(String::from)
                .into_iter()
                .filter(|p| !removed.contains(&p.as_str())),
        );
        assert_eq!(listed, want, "{side}");
        // The list that was sent is the old list of the next sync: it reports the kept paths
        // again and removes nothing.
        let sb2 = Sandbox::new(&format!("sync_other_side_again_{side}"));
        let lines: Vec<String> = listed.iter().cloned().collect();
        fs::write(sb2.fake.join("synced.lst"), lines.join("\n") + "\n").unwrap();
        let out = sb2.run(&[side, "sync"]);
        assert!(ok(&out), "{side}: {}", text(&out.stderr));
        let so = text(&out.stdout);
        assert_eq!(
            so.matches("sync: kept ").count(),
            kept,
            "{side} again: {so}"
        );
        assert!(
            so.contains("sync: no file of the previous sync is to be removed"),
            "{side}: {so}"
        );
    }
}

#[test]
fn sync_keeps_non_ascii_names_and_short_names() {
    // rr_removals compares case only for ASCII, and `~1` can be a Windows 8.3 short name of a file
    // that is sent now: such old paths are never removed, only reported.
    let kept = ["\u{e9}t\u{e9}.txt", "PROGRA~1/x", "x~1/y"];
    assert_eq!(guard("rr_kept_reason", &[kept[0]]).0, Some(0));
    assert_eq!(guard("rr_kept_reason", &[kept[2]]).0, Some(0));
    for p in ["a.txt", "a~b", "~x", "a\tb"] {
        assert_eq!(guard("rr_kept_reason", &[p]).0, Some(1), "{p:?}");
    }
    for side in ["mac", "win"] {
        let sb = Sandbox::new(&format!("sync_kept_{side}"));
        let mut extra = vec!["old/gone.rs"];
        extra.extend(kept);
        old_list(&sb, &extra);
        let out = sb.run(&[side, "sync"]);
        assert!(ok(&out), "{side}: {}", text(&out.stderr));
        let so = text(&out.stdout);
        assert!(so.contains("sync: removing 1 file(s)"), "{side}: {so}");
        assert_eq!(so.matches("sync: kept ").count(), 3, "{side}: {so}");
        assert!(so.contains("by hand"), "{side}: {so}");
        let (removed, listed) = removed_and_listed(&sb, side);
        assert_eq!(removed, ["old/gone.rs"], "{side}");
        // They stay in the new list, so the next sync reports them again.
        let mut want = tracked();
        want.extend(kept.iter().map(|k| k.to_string()));
        assert_eq!(listed, want, "{side}");
        if side == "win" {
            assert_eq!(member(&sb, "_remote/sync-parents.lst"), "old\r\n");
        }
    }
}

#[test]
fn a_tracked_path_with_a_line_break_stops_the_sync() {
    let sb = Sandbox::new("line_break");
    fs::write(sb.repo.join("a\nb"), "x\n").unwrap();
    sb.git(&["add", "-A"]);
    for side in ["mac", "win"] {
        let out = sb.run(&[side, "sync"]);
        assert_eq!(out.status.code(), Some(1), "{side}");
        assert!(
            text(&out.stderr).contains("line break"),
            "{}",
            text(&out.stderr)
        );
    }
    assert!(sb.calls().is_empty());
    assert_eq!(sb.leftovers(), 0);
}

#[test]
fn the_private_rustup_is_downloaded_and_checked() {
    let sb = Sandbox::new("private_rustup");
    let out = sb.run(&["mac", "build"]);
    assert!(ok(&out), "{}", text(&out.stderr));
    let calls = sb.calls();
    let lines = &calls[0].stdin;
    let at = |what: &str| {
        lines
            .iter()
            .position(|l| l.trim_start() == what)
            .unwrap_or_else(|| panic!("{what}: {lines:?}"))
    };
    let order = [
        "if [ ! -x \"$TB/cargo\" ]; then",
        "R=\"$CARGO_HOME/bin/rustup\"",
        "if [ ! -x \"$R\" ]; then",
        "U=\"https://static.rust-lang.org/rustup/dist/$T/rustup-init\"",
        "curl -q --proto '=https' --tlsv1.2 -fsSL -o _remote/tmp/rustup-init \"$U\"",
        "curl -q --proto '=https' --tlsv1.2 -fsSL -o _remote/tmp/rustup-init.sha256 \"$U.sha256\"",
        "WANT=\"$(awk 'NR == 1 { print $1 }' _remote/tmp/rustup-init.sha256)\"",
        "GOT=\"$(shasum -a 256 _remote/tmp/rustup-init | awk '{ print $1 }')\"",
        "if [ -z \"$WANT\" ] || [ \"$WANT\" != \"$GOT\" ]; then",
        "rm -f _remote/tmp/rustup-init _remote/tmp/rustup-init.sha256",
        "exit 1",
        "mkdir -p \"$CARGO_HOME/bin\"",
        "mv -f _remote/tmp/rustup-init \"$R\"",
        "\"$R\" set auto-self-update disable",
        "\"$R\" set profile minimal",
        "\"$R\" toolchain install",
        "if [ ! -x \"$TB/cargo\" ]; then echo \"toolchain: the install did not produce the cargo of $CH-$T\" >&2; exit 1; fi",
        "'cargo' 'build' '--workspace'; } 2>&1 | tee \"$L\"",
    ];
    let pos: Vec<usize> = order.iter().map(|&w| at(w)).collect();
    assert!(pos.windows(2).all(|w| w[0] < w[1]), "{pos:?}: {lines:?}");
    // The installer of rustup-init is never run, and rustup is never found by its name.
    for l in lines {
        let t = l.trim_start();
        assert!(
            !t.contains("--no-modify-path") && !t.contains("rustup-init -y"),
            "{l}"
        );
        assert!(!t.starts_with("rustup "), "{l}");
    }

    // Windows: the same steps, in the batch file that sync writes (CR LF).
    let sb = Sandbox::new("private_rustup_win");
    assert!(ok(&sb.run(&["win", "sync"])));
    let batch = member(&sb, "_remote/cirka-toolchain.cmd");
    assert!(crlf_only(&batch), "CR LF: {batch:?}");
    let lines: Vec<&str> = batch.lines().map(|l| l.trim_end_matches('\r')).collect();
    let at = |what: &str| {
        lines
            .iter()
            .position(|l| *l == what)
            .unwrap_or_else(|| panic!("{what}: {lines:?}"))
    };
    let order = [
        "set \"CH=%~1\"",
        "set \"U=https://static.rust-lang.org/rustup/dist/%T%/rustup-init.exe\"",
        "set \"D=_remote\\tmp\\rustup-init.exe\"",
        "set \"R=%CARGO_HOME%\\bin\\rustup.exe\"",
        "if exist \"%R%\" goto toolchain",
        "if not exist \"_remote\\tmp\\\" mkdir \"_remote\\tmp\"",
        "curl.exe -q --ssl-no-revoke --proto =https --tlsv1.2 -fsSL -o \"%D%\" \"%U%\" || exit /b 1",
        "curl.exe -q --ssl-no-revoke --proto =https --tlsv1.2 -fsSL -o \"%D%.sha256\" \"%U%.sha256\" || exit /b 1",
        "certutil -hashfile \"%D%\" SHA256 >\"%D%.hash\" || goto badsum",
        "for /f \"usebackq tokens=1\" %%h in (\"%D%.sha256\") do if not defined WANT set \"WANT=%%h\"",
        "for /f \"usebackq skip=1 delims=\" %%h in (\"%D%.hash\") do if not defined GOT set \"GOT=%%h\"",
        "if not defined WANT goto badsum",
        "if not defined GOT goto badsum",
        "set \"GOT=%GOT: =%\"",
        "if /i not \"%WANT%\"==\"%GOT%\" goto badsum",
        "move /y \"%D%\" \"%R%\" >nul || exit /b 1",
        ":toolchain",
        "\"%R%\" set auto-self-update disable || exit /b 1",
        "\"%R%\" set profile minimal || exit /b 1",
        "\"%R%\" toolchain install || exit /b 1",
        "exit /b 0",
        ":badsum",
        "del /f /q \"%D%\" \"%D%.sha256\" \"%D%.hash\" 2>nul",
        "exit /b 1",
    ];
    let pos: Vec<usize> = order.iter().map(|&w| at(w)).collect();
    assert!(pos.windows(2).all(|w| w[0] < w[1]), "{pos:?}: {lines:?}");
    assert!(
        !batch.contains("--no-modify-path") && !batch.contains("rustup-init.exe -y"),
        "{batch}"
    );
    // No PowerShell, whose start writes caches under %LOCALAPPDATA%.
    assert!(
        !batch.to_ascii_lowercase().contains("powershell"),
        "{batch}"
    );
    // The same text comes from the function, so the line of build and run calls what sync wrote.
    let (_, from_fn) = guard("rr_win_toolchain_cmd", &[]);
    assert_eq!(batch.replace('\r', ""), from_fn);
}

/// What the Windows batch file does with certutil's output, step by step (no cmd.exe here):
/// `for /f "skip=1 delims="` takes the second non-empty line (a CR before the LF is dropped), the
/// first one that is set wins, `%GOT: =%` removes every space, and `if /i` compares without case.
fn certutil_hash(output: &str) -> Option<String> {
    let got = output
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .filter(|l| !l.is_empty())
        .nth(1)?;
    Some(got.replace(' ', ""))
}

#[test]
fn the_certutil_hash_is_read_in_any_language_and_spacing() {
    let want = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    // Windows 10 and later: the hash without spaces, in lower case.
    let new = format!(
        "SHA256 hash of _remote\\tmp\\rustup-init.exe:\r\n{want}\r\nCertUtil: -hashfile command completed successfully.\r\n"
    );
    // Older Windows, in another language: a space between the bytes, in upper case.
    let spaced: Vec<String> = want
        .as_bytes()
        .chunks(2)
        .map(|c| String::from_utf8(c.to_vec()).unwrap().to_ascii_uppercase())
        .collect();
    let old = format!(
        "SHA256-Hash von Datei _remote\\tmp\\rustup-init.exe:\r\n{}\r\nCertUtil: -hashfile-Befehl wurde erfolgreich ausgef\u{fc}hrt.\r\n",
        spaced.join(" ")
    );
    for out in [new, old] {
        let got = certutil_hash(&out).unwrap();
        assert!(got.eq_ignore_ascii_case(want), "{got}: {out}");
    }
    assert!(certutil_hash("only one line\r\n").is_none());
    // The batch file does exactly these steps.
    let (_, batch) = guard("rr_win_toolchain_cmd", &[]);
    for want in [
        "for /f \"usebackq skip=1 delims=\" %%h in (\"%D%.hash\") do if not defined GOT set \"GOT=%%h\"\n",
        "set \"GOT=%GOT: =%\"\n",
        "if /i not \"%WANT%\"==\"%GOT%\" goto badsum\n",
    ] {
        assert!(batch.contains(want), "{want}: {batch}");
    }
}

#[test]
fn no_cargo_bin_of_the_owner_in_path() {
    let sb = Sandbox::new("owner_path");
    for args in [
        &["mac", "check"][..],
        &["mac", "build"],
        &["mac", "run", "echo", "x"],
        &["win", "check"],
        &["win", "build"],
        &["win", "run", "ver"],
    ] {
        assert!(ok(&sb.run(args)), "{args:?}");
    }
    let calls = sb.calls();
    let filter = "for d in $PATH; do case \"$d\" in \"\" | */.cargo/bin | */.cargo/bin/) ;; *) P=\"${P:+$P:}$d\" ;; esac; done";
    let mac_path = "PATH=\"${P:+$P:}/opt/homebrew/bin:/usr/local/bin\"; export PATH";
    for c in &calls[..3] {
        let lines = &c.stdin;
        assert_eq!(lines[1], filter, "{lines:?}");
        assert_eq!(lines[3], mac_path, "{lines:?}");
        for l in lines {
            assert!(
                !l.contains("$HOME/.cargo") && !l.contains("~/.cargo"),
                "{l}"
            );
        }
    }
    // build and run: the private directories go before everything else.
    for c in &calls[1..3] {
        let p = c
            .stdin
            .iter()
            .position(|l| l == "PATH=\"$TB:$CARGO_HOME/bin:$PATH\"; export PATH")
            .unwrap();
        assert!(p > 3, "{:?}", c.stdin);
    }
    for c in &calls[3..] {
        let line = c.args.last().unwrap();
        assert!(!line.contains("%USERPROFILE%\\.cargo"), "{line}");
        assert!(line.contains(&format!("{WIN_PATH_REST}&& ")), "{line}");
        // The only `.cargo\bin` is the one that the expansion replaces.
        assert_eq!(line.matches(".cargo\\bin").count(), 2, "{line}");
        assert_same_under_both_shells(line);
    }

    // The Mac filter, run here: every entry that ends in .cargo/bin goes, the rest stays in order.
    let script = format!("{}\nprintf '%s' \"$PATH\"", calls[0].stdin[..4].join("\n"));
    let out = Command::new("sh")
        .arg("-c")
        .arg(script)
        .env(
            "PATH",
            "/u/.cargo/bin:/usr/bin::/bin:/x/.cargo/bin/:/y/cargo/bin:~/.cargo/bin",
        )
        .output()
        .unwrap();
    assert_eq!(
        text(&out.stdout),
        "/usr/bin:/bin:/y/cargo/bin:/opt/homebrew/bin:/usr/local/bin"
    );
}

#[test]
fn temporary_files_stay_in_the_work_directory() {
    let sb = Sandbox::new("tmp");
    for args in [
        &["mac", "build"][..],
        &["mac", "run", "echo", "x"],
        &["win", "build"],
        &["win", "run", "ver"],
        &["mac", "check"],
        &["win", "check"],
    ] {
        assert!(ok(&sb.run(args)), "{args:?}");
    }
    let calls = sb.calls();
    for c in &calls[..2] {
        let lines = &c.stdin;
        let at = |w: &str| lines.iter().position(|l| l == w).unwrap();
        let cd = at("cd \"$W\"");
        let mk = at("mkdir -p _remote/tmp");
        let tmp = at("TMPDIR=\"$PWD/_remote/tmp\"; export TMPDIR");
        let tee = lines.iter().position(|l| l.contains("| tee")).unwrap();
        assert!(cd < mk && mk < tmp && tmp < tee, "{lines:?}");
    }
    let tmp = "%USERPROFILE%\\work\\proj\\_remote\\tmp";
    for c in &calls[2..4] {
        let line = c.args.last().unwrap();
        assert!(
            line.contains(&format!("&& set TEMP={tmp}&& set TMP={tmp}&& ")),
            "{line}"
        );
        assert!(
            line.contains("&& cd /d work\\proj && (if not exist _remote\\tmp mkdir _remote\\tmp)"),
            "{line}"
        );
    }
    // check changes nothing, not even the temporary directory.
    assert!(!calls[4].stdin.join("\n").contains("TMPDIR"));
    assert!(!calls[5].args.last().unwrap().contains("TEMP"));
}

/// The remote /bin/sh of macOS (bash 3.2) writes every here-document to a file under $TMPDIR,
/// else /tmp. So every macOS script that enters the work directory points TMPDIR inside it right
/// after its `cd`, no script has a `<<` before that, and `check` has none at all (BUG-0177).
#[test]
fn mac_scripts_write_no_temporary_file_outside_the_work_directory() {
    let sb = Sandbox::new("mac_tmpdir_scan");
    let files = put_files(&sb, &["tool"]);
    assert!(ok(&sb.run(&["mac", "check"])));
    let n_check = sb.calls().len();
    old_list(&sb, &["old/gone.rs"]);
    for args in [
        &["mac", "sync"][..],
        &["mac", "build"],
        &["mac", "build", "--release"],
        &["mac", "run", "echo", "x"],
        &["mac", "run", "cargo", "--version"],
        &["mac", "fetch"],
        &["mac", "put", files[0].as_str()],
    ] {
        let out = sb.run(args);
        assert!(ok(&out), "{args:?}: {}", text(&out.stderr));
    }
    let calls = sb.calls();
    let scripts: Vec<(usize, &Vec<String>)> = calls
        .iter()
        .enumerate()
        .filter(|(_, c)| c.name == "ssh" && c.args.last().map(String::as_str) == Some("-s"))
        .map(|(i, c)| (i, &c.stdin))
        .collect();
    // check; sync (read, remove); build twice; run twice; put.
    assert_eq!(scripts.len(), 8, "{:?}", names(&calls));
    let tmp = "TMPDIR=\"$PWD/_remote/tmp\"; export TMPDIR";
    for (i, lines) in scripts {
        let here = lines.iter().position(|l| l.contains("<<"));
        if i < n_check {
            assert!(here.is_none(), "a here-document in check: {lines:?}");
            assert!(!lines.iter().any(|l| l.contains("TMPDIR")), "{lines:?}");
            continue;
        }
        let at = lines.iter().position(|l| l == tmp);
        if let Some(h) = here {
            assert!(at.is_some_and(|t| t < h), "a `<<` before TMPDIR: {lines:?}");
        }
        if let Some(cd) = lines.iter().position(|l| l == "cd \"$W\"") {
            assert_eq!(lines[cd + 1], "mkdir -p _remote/tmp", "{lines:?}");
            assert_eq!(at, Some(cd + 2), "{lines:?}");
        }
    }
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

/// Whether every line of `s` ends with CR LF: no LF without a CR before it, no CR alone, and
/// a CR LF at the end. (`str::lines` drops the CR of a CR LF, so it cannot tell.)
fn crlf_only(s: &str) -> bool {
    s.ends_with("\r\n") && !s.replace("\r\n", "").contains(['\r', '\n'])
}
