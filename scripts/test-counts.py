#!/usr/bin/env python3
"""Normalized test counts from `cargo test` logs (10-testing.md §6).

    scripts/test-counts.py [options] LOG...

Reads the logs (also of several shards of one test binary: the counts of
the same binary are added up) and prints, per test binary, the tests
passed, failed and ignored, then the harness lines (the logs need
`--nocapture`, which scripts/ci.sh does with CIRKA_TEST_NOCAPTURE=1):

    <binary>            <passed> <failed> <ignored>
    @harness-skip-lines <n>
    @harness-cases      <passed> <failed> <skipped>

The same log of a local run and the logs of the CI shards give the same
output (`--plain`, the default), which `diff` compares. A binary is named
by its source file and, for the optimized runtime tests, its profile, and
`[tsan]` when it was built in a ThreadSanitizer target directory
(`target/rt-tsan-test`, `scripts/ci.sh runtime-tsan`); the hash of its
file name is dropped.

Options:
    --markdown         a table for $GITHUB_STEP_SUMMARY
    --json FILE        every count, with the tests filtered out, as JSON
    --expect LIST      a log of `scripts/ci.sh list`: every test the list
                       shows ran in exactly one place (passed + failed +
                       ignored of each listed binary equals the list)
    --forbid-skip RE   fail when a harness `skipped` line matches RE (the
                       tsan, vulkan, glslc, BLAS and Z3 configurations that
                       CI requires)
    --require-passed RE
                       fail unless a binary whose name matches RE passed at
                       least one test (`scripts/ci.sh runtime-tsan`: a run
                       that ran no test is not green)
Exit status: 1 when a test failed, an expectation or a forbidden skip does
not hold.
"""

import argparse
import json
import re
import sys

RUNNING = re.compile(r"^\s*Running (?P<what>.*?) \((?P<path>[^)]*?)\)\s*$")
DOCTESTS = re.compile(r"^\s*Doc-tests (?P<name>\S+)\s*$")
RESULT = re.compile(
    r"^test result: (?P<status>ok|FAILED)\. (?P<passed>\d+) passed; "
    r"(?P<failed>\d+) failed; (?P<ignored>\d+) ignored; \d+ measured; "
    r"(?P<filtered>\d+) filtered out"
)
# The harness's summary of a suite: `[achc-run] 237 passed, 0 failed, 3 skipped`.
CASES = re.compile(r"^\[[^\]]+\] (\d+) passed, (\d+) failed, (\d+) skipped\s*$")
LIST_TEST = re.compile(r": (test|benchmark)$")
# libtest writes `test NAME ... `, the result word and the newline separately,
# so with `--nocapture` a line of the harness can follow that prefix on one
# line, before or after the result word (`test x ... ok[suite] 2 passed, ...`,
# BUG-0151).
TEST_PREFIX = re.compile(r"^test \S+ \.\.\. (?:[A-Za-z]+)?(?P<rest>\[.*)$")
ANSI = re.compile(r"\x1b\[[0-9;]*m")


# A target directory of ThreadSanitizer builds: `target/rt-tsan-test/...`.
TSAN_DIR = re.compile(r"(^|/)rt-tsan[^/]*/")


def binary_key(what, path):
    """`unittests src/lib.rs`, `target/debug/deps/cirka_rt-0123abcd` ->
    `cirka_rt <src/lib.rs>`; the optimized profile is `[release]`, and a
    binary of a ThreadSanitizer target directory
    (`target/rt-tsan-test/x86_64-unknown-linux-gnu/debug/deps/...`) is
    `[tsan]`, apart from the debug run of the same tests."""
    m = re.search(r"/(?P<profile>[^/]+)/deps/(?P<name>[^/]+?)(-[0-9a-f]{8,})?$", path)
    name = m.group("name") if m else path
    profile = m.group("profile") if m else "debug"
    src = what.removeprefix("unittests").strip() or what
    key = f"{name} <{src}>"
    if profile not in ("debug",):
        key += f" [{profile}]"
    if TSAN_DIR.search(path):
        key += " [tsan]"
    return key


class Counts:
    def __init__(self):
        self.bins = {}  # key -> [passed, failed, ignored, filtered]
        self.skip_lines = []
        self.cases = [0, 0, 0]

    def add(self, key, passed, failed, ignored, filtered):
        c = self.bins.setdefault(key, [0, 0, 0, 0])
        for i, v in enumerate((passed, failed, ignored, filtered)):
            c[i] += v


def read_log(path, counts, skip_lines):
    current = None
    with open(path, errors="replace") as f:
        for raw in f:
            line = ANSI.sub("", raw.rstrip("\n"))
            m = RUNNING.match(line)
            if m:
                current = binary_key(m.group("what"), m.group("path"))
                continue
            m = DOCTESTS.match(line)
            if m:
                current = f"doc-tests {m.group('name')}"
                continue
            m = RESULT.match(line)
            if m and current is not None:
                counts.add(
                    current,
                    int(m.group("passed")),
                    int(m.group("failed")),
                    int(m.group("ignored")),
                    int(m.group("filtered")),
                )
                current = None
                continue
            m = TEST_PREFIX.match(line)
            if m:
                line = m.group("rest")
            m = CASES.match(line)
            if m:
                for i in range(3):
                    counts.cases[i] += int(m.group(i + 1))
                continue
            # A line the harness (or a test) prints to say it skipped
            # something: `[suite] skipped name: why`, `skipped: why`, ...
            # Not the summaries above and not cargo's own lines.
            if re.search(r"\bskipped\b", line) and not line.startswith(
                ("test result:", "test ")
            ):
                skip_lines.append(f"{path}: {line.strip()}")


def read_list(path):
    """Tests per binary of a `scripts/ci.sh list` log."""
    out = {}
    current = None
    with open(path, errors="replace") as f:
        for raw in f:
            line = ANSI.sub("", raw.rstrip("\n"))
            m = RUNNING.match(line)
            if m:
                current = binary_key(m.group("what"), m.group("path"))
                out.setdefault(current, 0)
            elif current is not None and LIST_TEST.search(line):
                out[current] += 1
    return out


def render_plain(counts):
    rows = []
    for key in sorted(counts.bins):
        p, f, i, _ = counts.bins[key]
        rows.append(f"{key}\t{p}\t{f}\t{i}")
    rows.append(f"@harness-skip-lines\t{len(counts.skip_lines)}")
    rows.append("@harness-cases\t%d\t%d\t%d" % tuple(counts.cases))
    return "\n".join(rows) + "\n"


def render_markdown(counts, problems):
    out = ["| test binary | passed | failed | ignored |", "|---|--:|--:|--:|"]
    tp = tf = ti = 0
    for key in sorted(counts.bins):
        p, f, i, _ = counts.bins[key]
        tp, tf, ti = tp + p, tf + f, ti + i
        out.append(f"| `{key}` | {p} | {f} | {i} |")
    out.append(f"| **total** | **{tp}** | **{tf}** | **{ti}** |")
    out.append("")
    out.append(
        "Harness cases: %d passed, %d failed, %d skipped; skip lines: %d"
        % (*counts.cases, len(counts.skip_lines))
    )
    for s in counts.skip_lines[:20]:
        out.append(f"- `{s}`")
    for p in problems:
        out.append(f"- **{p}**")
    return "\n".join(out) + "\n"


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("logs", nargs="+")
    ap.add_argument("--plain", action="store_true")
    ap.add_argument("--markdown", action="store_true")
    ap.add_argument("--json")
    ap.add_argument("--expect")
    ap.add_argument("--forbid-skip")
    ap.add_argument("--require-passed")
    a = ap.parse_args()

    counts = Counts()
    for log in a.logs:
        read_log(log, counts, counts.skip_lines)

    problems = []
    for key, (p, f, i, _) in sorted(counts.bins.items()):
        if f:
            problems.append(f"{key}: {f} tests failed")
    if a.forbid_skip:
        pat = re.compile(a.forbid_skip, re.I)
        for s in counts.skip_lines:
            if pat.search(s):
                problems.append(f"forbidden skip: {s}")
    if a.require_passed:
        pat = re.compile(a.require_passed)
        if not any(v[0] > 0 for k, v in counts.bins.items() if pat.search(k)):
            problems.append(f"no binary matching {a.require_passed} passed a test")
    if a.expect:
        for key, n in sorted(read_list(a.expect).items()):
            p, f, i, _ = counts.bins.get(key, [0, 0, 0, 0])
            if p + f + i != n:
                problems.append(
                    f"{key}: the list has {n} tests, the shards ran {p + f + i}"
                    " (a test no shard covers, or one that two shards ran)"
                )

    if a.json:
        with open(a.json, "w") as f:
            json.dump(
                {
                    "binaries": {
                        k: dict(zip(("passed", "failed", "ignored", "filtered"), v))
                        for k, v in sorted(counts.bins.items())
                    },
                    "harness_skip_lines": counts.skip_lines,
                    "harness_cases": dict(zip(("passed", "failed", "skipped"), counts.cases)),
                    "problems": problems,
                },
                f,
                indent=2,
            )
    if a.markdown:
        sys.stdout.write(render_markdown(counts, problems))
    else:
        sys.stdout.write(render_plain(counts))
        for p in problems:
            print(f"test-counts: {p}", file=sys.stderr)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
