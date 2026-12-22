#!/usr/bin/env python3
"""Sets the modification times of the checkout so that cargo does not
rebuild a target/ restored from the cache (10-testing.md §6).

A checkout gives every file the time of the checkout, which is newer than
everything in a restored target/: cargo would recompile it all. This script

 1. sets the mtime of every tracked file to the time of the last commit
    that changed it (needs the whole history: `fetch-depth: 0`), and
 2. when target/ was cached from another commit (the file
    target/.ci-base-commit names it), sets the mtime of the files that
    differ between that commit and HEAD to now, so that whatever changed is
    rebuilt even if its commit is older than the cache. With a base commit
    that is not in this checkout the cache is dropped.
 3. when target/ was cached from this very commit (the test jobs), sets
    the mtime of .git/HEAD and .git/refs/, which the build script of achc
    watches (it embeds the commit), to the time of HEAD: the checkout made
    them new, and achc and the tests would be relinked in every job.

`--mark` writes HEAD to target/.ci-base-commit (the end of the build job).
Standard library only; run from anywhere inside the checkout.
"""

import os
import shutil
import subprocess
import sys
import time

MARKER = "target/.ci-base-commit"


def git(*args):
    return subprocess.run(
        ["git", "-c", "core.quotepath=off", *args],
        check=True,
        capture_output=True,
        text=True,
    ).stdout


def last_commit_times():
    """Path -> time of the newest commit that changed it."""
    times = {}
    now = None
    log = git("log", "--format=%x00%ct", "--name-only", "-m", "--no-renames")
    for line in log.splitlines():
        if line.startswith("\0"):
            now = int(line[1:])
        elif line and now is not None:
            times.setdefault(line, now)
    return times


def main():
    root = git("rev-parse", "--show-toplevel").strip()
    os.chdir(root)
    head = git("rev-parse", "HEAD").strip()
    if "--mark" in sys.argv:
        os.makedirs("target", exist_ok=True)
        with open(MARKER, "w") as f:
            f.write(head + "\n")
        print(f"ci-mtime: target/ is built from {head}")
        return

    base = None
    if os.path.isdir("target"):
        if os.path.exists(MARKER):
            base = open(MARKER).read().strip()
            ok = subprocess.run(
                ["git", "cat-file", "-e", f"{base}^{{commit}}"],
                capture_output=True,
            ).returncode == 0
            if not ok:
                print(f"ci-mtime: the cache was built from {base}, which is not in this checkout: dropping target/")
                shutil.rmtree("target")
                base = None
        else:
            print("ci-mtime: target/ has no base commit: dropping it")
            shutil.rmtree("target")

    times = last_commit_times()
    head_time = int(git("log", "-1", "--format=%ct").strip())
    files = [f for f in git("ls-files").splitlines() if os.path.lexists(f)]
    for f in files:
        t = times.get(f, head_time)
        os.utime(f, (t, t), follow_symlinks=False)
    print(f"ci-mtime: {len(files)} files set to the time of their last commit")

    if base is not None and base != head:
        changed = git("diff", "--name-only", "--no-renames", base, head).splitlines()
        now = time.time()
        n = 0
        for f in changed:
            if os.path.lexists(f):
                os.utime(f, (now, now), follow_symlinks=False)
                n += 1
        print(f"ci-mtime: {n} files changed since the cached build ({base[:10]}) set to now")
    elif base == head:
        git_dir = git("rev-parse", "--git-dir").strip()
        paths = [os.path.join(git_dir, "HEAD")]
        for d, dirs, names in os.walk(os.path.join(git_dir, "refs")):
            paths.append(d)
            paths.extend(os.path.join(d, n) for n in names)
        for f in paths:
            os.utime(f, (head_time, head_time), follow_symlinks=False)
        print(f"ci-mtime: the cache is of this commit; {len(paths)} paths of .git/HEAD and .git/refs set to its time")


if __name__ == "__main__":
    main()
