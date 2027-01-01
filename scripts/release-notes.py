#!/usr/bin/env python3
"""Cuts the section of one version out of CHANGELOG.md for the notes of a
Release (FEAT-0347, 23-distribution.md §10.2).

    release-notes.py --changelog CHANGELOG.md --version 0.1.1 --out notes.md

The section is the lines after `## CirkaLang v<version>` up to (not
including) the next line that starts with `## `. Exit 1 when the heading is
missing or the section has no text.
"""

import argparse
import re
import sys

VERSION_RE = re.compile(r"[0-9A-Za-z.+-]+")


def whole(rx, text):
    """rx over all of text: the result of a search for rx anchored at both
    ends (None when the whole text does not fit it)."""
    if isinstance(rx, str):
        rx = re.compile(rx)
    return re.compile(r"\A(?:" + rx.pattern + r")\Z", rx.flags).search(text)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--changelog", required=True)
    p.add_argument("--version", required=True)
    p.add_argument("--out", required=True)
    args = p.parse_args()
    if not whole(VERSION_RE, args.version):
        p.error("--version is not a plain version")
    try:
        with open(args.changelog, encoding="utf-8") as f:
            lines = f.read().splitlines()
    except (OSError, UnicodeDecodeError) as e:
        print(f"release-notes: cannot read {args.changelog}: {e}", file=sys.stderr)
        return 1
    heading = f"## CirkaLang v{args.version}"
    if heading not in lines:
        print(f"release-notes: {args.changelog} has no line {heading!r}", file=sys.stderr)
        return 1
    body = []
    for line in lines[lines.index(heading) + 1 :]:
        if line.startswith("## "):
            break
        body.append(line)
    text = "\n".join(body).strip("\n")
    if not text.strip():
        print(f"release-notes: the section of {heading!r} is empty", file=sys.stderr)
        return 1
    with open(args.out, "w", encoding="utf-8") as f:
        f.write(text + "\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
