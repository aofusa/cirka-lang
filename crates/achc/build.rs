use std::process::Command;

/// The trimmed standard output of a successful `git` run, when not empty.
fn git(args: &[&str]) -> Option<String> {
    Command::new("git")
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
}

/// The commit the build is told about (`CIRKA_COMMIT`), when not empty.
fn commit_from_env() -> Option<String> {
    std::env::var("CIRKA_COMMIT")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // The Docker builds have no `.git` (`.dockerignore` excludes it), so
    // scripts/build-cross.sh passes the commit in (BUG-0351). It comes first;
    // git is the fallback, and `unknown` the last resort.
    println!("cargo:rerun-if-env-changed=CIRKA_COMMIT");
    if let Some(commit) = commit_from_env() {
        println!("cargo:rustc-env=ACHC_COMMIT={commit}");
        return;
    }
    let Some(hash) = git(&["rev-parse", "--short", "HEAD"]) else {
        // No repository (a tree without `.git`, as in the Docker builds):
        // nothing to watch. Cargo runs a build script again on every build
        // while a path it watches does not exist, and then builds this
        // package's library again too (FEAT-0351: the link map of achc.exe
        // must come from the link that is shipped). So a repository made
        // later is seen only after `cargo clean` or a change of this file.
        println!("cargo:rustc-env=ACHC_COMMIT=unknown");
        return;
    };
    println!("cargo:rustc-env=ACHC_COMMIT={hash}");
    // HEAD and the refs where git keeps them: a worktree has its own HEAD
    // (its `.git` is a file) and shares the refs of the main checkout.
    for name in ["HEAD", "refs"] {
        if let Some(path) = git(&["rev-parse", "--git-path", name]) {
            println!("cargo:rerun-if-changed={path}");
        }
    }
}
