#!/usr/bin/env python3
"""The `plan` of .github/workflows/release.yml (23-distribution.md §10.1, §10.7,
FEAT-0347, unit R1).

Tag mode (a push of a tag `cirkalang-v0.x.y`):

    release-plan.py --tag TAG --cargo Cargo.toml --changelog CHANGELOG.md \\
        --tags FILE --releases FILE --commit SHA --main-ref REF \\
        [--github-output PATH]

  1. the tag matches ^cirkalang-v0\\.(0|[1-9][0-9]*)\\.(0|[1-9][0-9]*)$
     (`cirkalang-v1.0.0` is refused, and so is a leading zero);
  2. the version (the tag without `cirkalang-v`) is exactly the
     `[workspace.package] version` of Cargo.toml (a `-dev` version is
     refused: the release commit bumps it);
  3. CHANGELOG.md has a line exactly `## CirkaLang v<version>`;
  4. the commit of the tag is an ancestor of REF (`origin/main`); SHA may be
     a commit id or the object id of an annotated tag (it is resolved with
     `git rev-parse --verify --quiet SHA^{commit}`; if that fails the plan
     stops);
  5. no Release of that version exists (FILE of --releases): a Release is
     never overwritten;
  6. `latest=true` only when the version is higher, numerically, than every
     other version in --tags and --releases.

Dispatch mode (`--dispatch`, no tag): `version` is the Cargo.toml version as
it is (it may end in `-dev`); the output has `latest=false` and
`publish=false`, and the tag checks are skipped.

The output is `version=`, `tag=`, `latest=` and `publish=` lines on stdout,
appended to --github-output too when it is given. Exit 1 with one line on
stderr (`release-plan: <check>: <detail>`) when a check fails; 2 for a usage
error. FILE holds one tag per line; a line that is not a tag of the pattern
is ignored and named on stderr.
"""

import argparse
import re
import subprocess
import sys
import tomllib

TAG_RE = re.compile(r"cirkalang-v0\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)")
SHA_RE = re.compile(r"[0-9a-f]{40}")
VERSION_RE = re.compile(r"[0-9A-Za-z.+-]+")
PREFIX = "cirkalang-v"


def whole(rx, text):
    """rx over all of text: the result of a search for rx anchored at both
    ends (None when the whole text does not fit it)."""
    if isinstance(rx, str):
        rx = re.compile(rx)
    return re.compile(r"\A(?:" + rx.pattern + r")\Z", rx.flags).search(text)


class Refused(Exception):
    """A failed check: exit 1 with `release-plan: <check>: <detail>`."""

    def __init__(self, check, detail):
        super().__init__(f"{check}: {detail}")


def version_key(tag):
    """(major, minor, patch) of a tag that matches TAG_RE."""
    return tuple(int(p) for p in tag[len(PREFIX):].split("."))


def read_lines(path, what):
    try:
        with open(path, encoding="utf-8") as f:
            return f.read().splitlines()
    except (OSError, UnicodeDecodeError) as e:
        raise Refused(what, f"cannot read {path}: {e}")


def read_tag_file(path, what):
    """The tags of a list file. Lines that are not tags are named, ignored."""
    tags = set()
    for line in read_lines(path, what):
        line = line.strip()
        if not line:
            continue
        if whole(TAG_RE, line):
            tags.add(line)
        else:
            print(f"release-plan: {what}: ignored line {line!r} of {path}", file=sys.stderr)
    return tags


def cargo_version(path):
    try:
        with open(path, "rb") as f:
            data = tomllib.load(f)
    except (OSError, tomllib.TOMLDecodeError) as e:
        raise Refused("cargo-version", f"cannot read {path}: {e}")
    try:
        version = data["workspace"]["package"]["version"]
    except (KeyError, TypeError):
        raise Refused("cargo-version", f"{path} has no [workspace.package] version")
    if not isinstance(version, str) or not whole(VERSION_RE, version):
        raise Refused("cargo-version", f"{path}: the version {version!r} is not a plain version")
    return version


def check_ancestor(commit, main_ref):
    if not whole(SHA_RE, commit):
        raise Refused("ancestor", f"the commit {commit!r} is not a 40-digit lower-case hex id")
    if not main_ref or main_ref.startswith("-"):
        raise Refused("ancestor", f"the ref {main_ref!r} is not a ref")
    try:
        # A commit id, or the object id of an annotated tag: peel it first.
        p = subprocess.run(
            ["git", "rev-parse", "--verify", "--quiet", f"{commit}^{{commit}}"],
            capture_output=True,
            text=True,
            check=False,
        )
    except OSError as e:
        raise Refused("ancestor", f"cannot run git: {e}")
    resolved = p.stdout.strip()
    if p.returncode != 0 or not whole(SHA_RE, resolved):
        raise Refused("ancestor", f"the value {commit!r} is not a commit (git rev-parse failed)")
    named = commit if resolved == commit else f"{resolved} (of {commit})"
    try:
        r = subprocess.run(
            ["git", "merge-base", "--is-ancestor", resolved, main_ref],
            capture_output=True,
            text=True,
            check=False,
        )
    except OSError as e:
        raise Refused("ancestor", f"cannot run git: {e}")
    if r.returncode == 0:
        return
    if r.returncode == 1:
        raise Refused("ancestor", f"the commit {named} of the tag is not an ancestor of {main_ref}")
    raise Refused(
        "ancestor",
        f"git could not compare {named} with {main_ref} (exit {r.returncode}): {r.stderr.strip()}",
    )


def plan_tag(args):
    tag = args.tag
    if not whole(TAG_RE, tag):
        raise Refused("tag-pattern", f"{tag!r} is not cirkalang-v0.<x>.<y> (no leading zeros)")
    version = tag[len(PREFIX):]
    cargo = cargo_version(args.cargo)
    if cargo != version:
        raise Refused(
            "cargo-version",
            f"the tag is {version} but {args.cargo} has {cargo} (they must be equal)",
        )
    heading = f"## CirkaLang v{version}"
    if heading not in read_lines(args.changelog, "changelog"):
        raise Refused("changelog", f"{args.changelog} has no line {heading!r}")
    check_ancestor(args.commit, args.main_ref)
    tags = read_tag_file(args.tags, "tags") - {tag}
    releases = read_tag_file(args.releases, "releases")
    if tag in releases:
        raise Refused("already-released", f"a Release of {tag} exists (never overwritten)")
    mine = version_key(tag)
    latest = all(mine > version_key(t) for t in tags | releases)
    return {
        "version": version,
        "tag": tag,
        "latest": "true" if latest else "false",
        "publish": "true",
    }


def plan_dispatch(args):
    return {
        "version": cargo_version(args.cargo),
        "tag": "",
        "latest": "false",
        "publish": "false",
    }


def main():
    p = argparse.ArgumentParser(description="The plan of release.yml (FEAT-0347).")
    p.add_argument("--tag")
    p.add_argument("--dispatch", action="store_true")
    p.add_argument("--cargo", required=True)
    p.add_argument("--changelog")
    p.add_argument("--tags")
    p.add_argument("--releases")
    p.add_argument("--commit")
    p.add_argument("--main-ref")
    p.add_argument("--github-output")
    args = p.parse_args()
    if args.dispatch == (args.tag is not None):
        p.error("give exactly one of --tag and --dispatch")
    if args.tag is not None:
        for name in ("changelog", "tags", "releases", "commit", "main_ref"):
            if getattr(args, name) is None:
                p.error(f"--tag needs --{name.replace('_', '-')}")
    try:
        out = plan_dispatch(args) if args.dispatch else plan_tag(args)
    except Refused as e:
        print(f"release-plan: {e}", file=sys.stderr)
        return 1
    text = "".join(f"{k}={v}\n" for k, v in out.items())
    sys.stdout.write(text)
    if args.github_output:
        with open(args.github_output, "a", encoding="utf-8") as f:
            f.write(text)
    return 0


if __name__ == "__main__":
    sys.exit(main())
