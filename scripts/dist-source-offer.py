#!/usr/bin/env python3
"""SOURCE-OFFER.txt of the Open SDK (FEAT-0347 R7a; docs/design/23-distribution.md
section 5.6). Standard library only.

    python3 -I -B scripts/dist-source-offer.py [--root DIR] [--out FILE]

It prints the text (or writes it to FILE) that the archives with the Open SDK
carry as share/licenses/open-sdk/SOURCE-OFFER.txt. The committed copy is
dist/licenses/open-sdk/SOURCE-OFFER.txt; a test of tests/dist.rs runs this script
and compares the two, so a change of the pins or of the table forces a new
copy (and a new entry in dist/licenses/SOURCES.toml).

It reads, from the checkout (--root, default the one this script is in):
  dist/pins.toml            [open-sdk]: release, commit, sdk_version, release_url;
                            and [open-sdk.macos-universal]: file, url, size, sha256.
                            The generator's repository (in 1. of the text) is the
                            release_url without `/releases/tag/<release>`: it is not
                            typed here
  dist/open-sdk.projects.toml  our own table of facts about where the files of the
                            SDK come from: `sdk_release` (checked against the
                            release of [open-sdk] in the pins), the `[[git]]`
                            entries (name, tag, commit, repository; sorted by name,
                            case-insensitively), [sqlite] and [opengl-registry].
                            Every [[git]] entry is rendered or refused: one in
                            apple-oss-distributions has exactly that repository
                            with its name, and only llvm-project,
                            swift-corelibs-foundation and xz are outside it,
                            each in a repository named after it.
                            The SDK's own record, OpenSDK.json, names the same
                            projects; the table's header says how it was made
  Cargo.toml                the workspace's `repository` (the issue tracker is
                            `<repository>/issues`); no URL of ours is typed here
No tag, commit or URL of a source is typed in this script: the LLVM and
swift-corelibs-foundation entries, xz, sqlite and the OpenGL Registry all come
from the table.

Exit codes: 0 done; 2 an input that cannot be read or is not in its form
(the message names the file and what is wrong), which includes an --out file that
cannot be written.
"""

import argparse
import os
import re
import sys
import tomllib

ROOT = os.path.dirname(os.path.dirname(os.path.realpath(__file__)))
TAG = "dist-source-offer: "

TREE_URL = "{repository}/tree/{tag}"
APPLE_OWNER = "apple-oss-distributions"
APPLE_REPOSITORY = f"https://github.com/{APPLE_OWNER}/"
GITHUB_REPOSITORY = r"https://github\.com/[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+"

HEX40 = re.compile(r"[0-9a-f]{40}")
HEX64 = re.compile(r"[0-9a-f]{64}")
PROJECT = re.compile(r"[A-Za-z0-9][A-Za-z0-9_.+-]*")
COMPONENT = re.compile(r"[A-Za-z0-9._-]+")
# The projects that are not in apple-oss-distributions: the offer names each of them.
NAMED = ("llvm-project", "swift-corelibs-foundation", "xz")


def whole(rx, text, flags=0):
    """rx over all of text: the result of a search for rx anchored at both
    ends (None when the whole text does not fit it)."""
    if isinstance(rx, str):
        rx = re.compile(rx, flags)
    return re.compile(r"\A(?:" + rx.pattern + r")\Z", rx.flags).search(text)


class Usage(Exception):
    pass


def load_toml(path):
    try:
        with open(path, "rb") as f:
            return tomllib.load(f)
    except (OSError, tomllib.TOMLDecodeError) as e:
        raise Usage(f"{path}: cannot be read: {e}")


def component(text):
    """True for one path component: of [A-Za-z0-9._-], and not . or .."""
    return bool(whole(COMPONENT, text)) and text not in (".", "..")


def github_parts(url):
    """(owner, repository) of https://github.com/<owner>/<repository>, each one
    component; None when the URL is not of that form."""
    m = whole(GITHUB_REPOSITORY, url)
    if not m:
        return None
    owner, repo = url[len("https://github.com/"):].split("/")
    return (owner, repo) if component(owner) and component(repo) else None


def text_field(table, key, where, rx=None):
    v = table.get(key)
    if not isinstance(v, str) or not v or (rx is not None and not whole(rx, v)):
        raise Usage(f"{where}: `{key}` is missing or not in its form")
    return v


def read_pins(path):
    pins = load_toml(path)
    sdk = pins.get("open-sdk")
    if not isinstance(sdk, dict):
        raise Usage(f"{path}: no [open-sdk]")
    archive = sdk.get("macos-universal")
    if not isinstance(archive, dict):
        raise Usage(f"{path}: no [open-sdk.macos-universal]")
    out = {
        "release": text_field(sdk, "release", f"{path} [open-sdk]", r"[0-9a-f]{7,40}"),
        "commit": text_field(sdk, "commit", f"{path} [open-sdk]", HEX40),
        "release_url": text_field(sdk, "release_url", f"{path} [open-sdk]", r"https://\S+"),
        "sdk_version": text_field(sdk, "sdk_version", f"{path} [open-sdk]", r"[0-9]+(\.[0-9]+)*"),
        "file": text_field(archive, "file", f"{path} [open-sdk.macos-universal]", r"\S+"),
        "url": text_field(archive, "url", f"{path} [open-sdk.macos-universal]", r"https://\S+"),
        "sha256": text_field(archive, "sha256", f"{path} [open-sdk.macos-universal]", HEX64),
    }
    size = archive.get("size")
    if not isinstance(size, int) or isinstance(size, bool) or size <= 0:
        raise Usage(f"{path} [open-sdk.macos-universal]: `size` is not a positive number")
    out["size"] = size
    if not out["commit"].startswith(out["release"]):
        raise Usage(f"{path} [open-sdk]: the release {out['release']} is not the start of the commit")
    tag_url = whole(
        r"(https://github\.com/[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+)/releases/tag/" + re.escape(out["release"]),
        out["release_url"],
    )
    if not tag_url:
        raise Usage(f"{path} [open-sdk]: `release_url` is not <repository>/releases/tag/<release> on github.com")
    out["repo"] = tag_url.group(1)
    if not out["url"].startswith(f"{out['repo']}/releases/download/{out['release']}/"):
        raise Usage(f"{path} [open-sdk.macos-universal]: `url` is not below {out['repo']}/releases/download/<release>/")
    return out


def read_projects(path, pins):
    """(git, sqlite, gl) of dist/open-sdk.projects.toml: git is
    {name: (tag, commit, repository)} in the table's order, sqlite is
    (version, url, sha256) and gl is (repository, file). The table's
    `sdk_release` must be the release of [open-sdk] in dist/pins.toml."""
    t = load_toml(path)
    if text_field(t, "sdk_release", path, r"[0-9a-f]{7,40}") != pins["release"]:
        raise Usage(f"{path}: `sdk_release` is not {pins['release']}, the release of [open-sdk] in dist/pins.toml")
    rows = t.get("git")
    if not isinstance(rows, list) or not rows:
        raise Usage(f"{path}: there is no [[git]] entry")
    git = {}
    previous = None
    for n, row in enumerate(rows, 1):
        where = f"{path} [[git]] #{n}"
        if not isinstance(row, dict) or set(row) != {"name", "tag", "commit", "repository"}:
            raise Usage(f"{where}: not exactly name, tag, commit and repository")
        name = text_field(row, "name", where, PROJECT)
        where = f"{path} [[git]] {name}"
        tag = text_field(row, "tag", where, PROJECT)
        commit = text_field(row, "commit", where, HEX40)
        repository = text_field(row, "repository", where, GITHUB_REPOSITORY)
        parts = github_parts(repository)
        if parts is None:
            raise Usage(f"{where}: `repository` is missing or not in its form: https://github.com/<owner>/<name>")
        if name in NAMED:
            if parts[0].lower() == APPLE_OWNER:
                raise Usage(f"{where}: `repository` is in {APPLE_OWNER}, but {name} is not one of Apple's")
            if parts[1] != name:
                raise Usage(
                    f"{where}: `repository` is not https://github.com/<owner>/{name}: its last component must be the name"
                )
        elif repository != APPLE_REPOSITORY + name:
            raise Usage(
                f"{where}: `repository` is not {APPLE_REPOSITORY}{name}: "
                f"only {', '.join(NAMED)} may be outside {APPLE_OWNER}, and the offer would not name this entry"
            )
        if name in git:
            raise Usage(f"{where}: the name is listed twice")
        if previous is not None and previous.lower() > name.lower():
            raise Usage(f"{where}: the list is not sorted by name (case-insensitively): {name} comes after {previous}")
        previous = name
        git[name] = (tag, commit, repository)
    sq = t.get("sqlite")
    if not isinstance(sq, dict) or set(sq) != {"version", "url", "sha256"}:
        raise Usage(f"{path}: [sqlite] is not exactly version, url and sha256")
    sqlite = (
        text_field(sq, "version", f"{path} [sqlite]", r"[0-9]+(\.[0-9]+)*"),
        text_field(sq, "url", f"{path} [sqlite]", r"https://\S+"),
        text_field(sq, "sha256", f"{path} [sqlite]", HEX64),
    )
    g = t.get("opengl-registry")
    if not isinstance(g, dict) or set(g) != {"repository", "file"}:
        raise Usage(f"{path}: [opengl-registry] is not exactly repository and file")
    gl = (
        text_field(g, "repository", f"{path} [opengl-registry]", GITHUB_REPOSITORY),
        text_field(g, "file", f"{path} [opengl-registry]", r"[A-Za-z0-9._-]+(/[A-Za-z0-9._-]+)*"),
    )
    if github_parts(gl[0]) is None:
        raise Usage(f"{path} [opengl-registry]: `repository` is missing or not in its form: https://github.com/<owner>/<name>")
    if not all(component(c) for c in gl[1].split("/")):
        raise Usage(f"{path} [opengl-registry]: `file` is missing or not in its form: a relative path with no . or .. component")
    for need in NAMED:
        if need not in git:
            raise Usage(f"{path}: there is no [[git]] entry named {need}")
    return git, sqlite, gl


def read_repository(path):
    cargo = load_toml(path)
    pkg = cargo.get("workspace", {}).get("package", {})
    repo = pkg.get("repository") if isinstance(pkg, dict) else None
    if not isinstance(repo, str) or not whole(r"https://\S+", repo):
        raise Usage(f"{path}: [workspace.package] has no https `repository`")
    return repo.rstrip("/")


def render(pins, git, sqlite, gl, repo):
    sdk_repo = pins["repo"]
    sdk_dir = f"MacOSX{pins['sdk_version']}.sdk"
    apple = {n: v for n, v in git.items() if v[2].startswith(APPLE_REPOSITORY)}
    llvm, swift, xz = git["llvm-project"], git["swift-corelibs-foundation"], git["xz"]
    width = max(len(p) for p in apple)
    out = [
        "SOURCE OFFER: the Open SDK in this archive",
        "",
        f"This archive holds a macOS SDK, the Open SDK {pins['sdk_version']} of osxcross-open-sdk, in",
        f"lib/cirka/sysroot/macos/{sdk_dir}/. cirka links programs for macOS with it.",
        "It holds headers and stub libraries (.tbd) made from open source only, and",
        "no SDK made by Apple. Its files keep the licences of the projects they come",
        "from, most of them the Apple Public Source License 2.0 (APSL 2.0). The licence",
        "texts are in this directory: start with README.LICENSE.txt and LICENSES.md,",
        "and read ADDED.txt for the texts that this archive adds to the SDK's own.",
        "",
        "1. The Open SDK and its generator",
        "",
        f"The SDK is the release {pins['release']} of osxcross-open-sdk (the generator",
        "make-open-sdk.sh, GPL-2.0-only, is not in this archive; its licence is",
        "LICENSE in this directory):",
        f"  generator: {sdk_repo}/tree/{pins['commit']}",
        f"  release:   {pins['release_url']}",
        f"  archive:   {pins['url']}",
        f"             ({pins['size']} bytes, SHA-256 {pins['sha256']})",
        "",
        "2. The sources of the files in the SDK",
        "",
        "Apple's open source releases. The list is the SDK's own record of them",
        "(OpenSDK.json in the SDK, under 0BSD); each commit is the one that the tag",
        "points to in the project's repository:",
    ]
    for name, (tag, commit, repository) in apple.items():
        out.append(f"  {name:<{width}}  {tag}  (commit {commit})")
        out.append(f"    {TREE_URL.format(repository=repository, tag=tag)}")
    out += [
        "",
        f"LLVM, the tag {llvm[0]} (the libc++ headers, and the libc++ and libc++abi",
        f"symbol lists), commit {llvm[1]}:",
        f"  {TREE_URL.format(repository=llvm[2], tag=llvm[0])}",
        "",
        f"swift-corelibs-foundation, the tag {swift[0]} (the CoreFoundation",
        f"declarations of the full SDK), commit {swift[1]}:",
        f"  {TREE_URL.format(repository=swift[2], tag=swift[0])}",
        "",
        f"The OpenGL Registry (Khronos, Apache-2.0), the file {gl[1]}: row 65 of",
        "LICENSES.md in this directory names it as the source of OpenGL.framework's",
        "gl.h, gl3.h, glext.h, gl3ext.h and gltypes.h, and of the names in",
        "OpenGL.tbd. The SDK records no tag and no commit of it:",
        f"  {gl[0]}",
        "",
        f"xz (liblzma), the tag {xz[0]}, commit {xz[1]}:",
        f"  {TREE_URL.format(repository=xz[2], tag=xz[0])}",
        "",
        f"sqlite, the version {sqlite[0]} (the amalgamation):",
        f"  {sqlite[1]}",
        f"  (SHA-256 {sqlite[2]})",
        "",
        "3. Availability",
        "",
        "For as long as this archive is distributed, and for at least 12 months after",
        "its last distribution, these sources can be obtained from the places named",
        "above. If a place stops serving one of them, ask through the issue tracker at",
        f"  {repo}/issues",
        "and the source will be provided.",
        "",
        "4. The SDK in this archive is unmodified",
        "",
        f"The tree lib/cirka/sysroot/macos/{sdk_dir}/ is the tree of the archive named",
        "in 1., unmodified: when this archive is made, every file and symbolic link of",
        "the SDK is compared with the SHA-256 and the link targets of the pinned",
        "archive's tree. The texts that this archive adds are in this directory only.",
        "",
        "This file states where the sources are. It is a statement of facts, not legal",
        "advice.",
        "",
    ]
    return "\n".join(out)


def main(argv):
    ap = argparse.ArgumentParser(prog="dist-source-offer.py", allow_abbrev=False)
    ap.add_argument("--root", default=ROOT, help="the checkout to read the inputs from")
    ap.add_argument("--out", help="write the text to this file instead of stdout")
    args = ap.parse_args(argv)
    try:
        pins = read_pins(os.path.join(args.root, "dist", "pins.toml"))
        git, sqlite, gl = read_projects(os.path.join(args.root, "dist", "open-sdk.projects.toml"), pins)
        repo = read_repository(os.path.join(args.root, "Cargo.toml"))
    except Usage as e:
        print(TAG + str(e), file=sys.stderr)
        return 2
    text = render(pins, git, sqlite, gl, repo)
    if args.out:
        try:
            with open(args.out, "w", encoding="utf-8", newline="\n") as f:
                f.write(text)
        except OSError as e:
            print(f"{TAG}{args.out}: cannot be written: {e}", file=sys.stderr)
            return 2
    else:
        sys.stdout.write(text)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
