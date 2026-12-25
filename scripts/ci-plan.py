#!/usr/bin/env python3
"""Plans the test jobs of .github/workflows/ci.yml (10-testing.md §6).

Reads the message of the head commit of the pushed ref from $HEAD_MESSAGE
(the control lines, each on a line of its own):

    ci-mode: test|bless      bless: run with CIRKA_BLESS=1 / ACHC_BLESS=1
    ci-shards: a,b | all     run only these test jobs (`--list` prints them)
    ci-filter: <arguments>   the arguments of `cargo test` of the integration
                             shards, instead of their own selection of
                             tests: libtest arguments (test names,
                             `--exact`), or `<cargo args> -- <libtest args>`

and writes `mode`, `bless`, `full`, `filter`, `early`, `tests`, `parallel`
and `matrix` (the JSON of `strategy.matrix`) to $GITHUB_OUTPUT. Standard
library only.

Lint first (FEAT-1037): in test mode a selected `lint` leaves the matrix
(`early=1`) and runs as the jobs `fmt`, first (when it fails nothing else
runs), and `clippy`, beside the build; the test jobs start when both have
passed. In bless mode lint stays in the matrix after the build (`fmt-fix`
makes the formatting patch). `tests=0` when no test job is left (only lint
was selected); the matrix then holds a placeholder, since GitHub refuses an
empty one.

Every test function of an integration binary runs in exactly one shard:
a binary split by test names has a last shard that runs "all the others"
with `--skip`; the report job checks the totals against `scripts/ci.sh list`.
"""

import json
import os
import re
import sys

# name -> (timeout in minutes, commands). A command is the arguments of
# scripts/ci.sh. The integration shards start with the checks that the test
# harness would otherwise skip silently (TSan, Vulkan, BLAS).
CHECKS = "env-checks"
SHARDS = {
    "lint": (45, ["lint"]),
    "unit": (45, ["unit"]),
    "runtime": (45, [CHECKS, "runtime"]),
    # achc: 14 test functions, two of which (the run and the differential
    # corpus) take almost all the time.
    "achc-run": (90, [CHECKS, "test achc -- --exact achc_run"]),
    "achc-diff": (90, [CHECKS, "test achc -- --exact achc_diff"]),
    "achc-rest": (
        60,
        [CHECKS, "test achc -- --exact --skip achc_run --skip achc_diff"],
    ),
    # cirkalang: 43 test functions. The guide's doctest (FEAT-0308, about a
    # minute for the full programs) is in `cirkalang-rest`, the shorter one.
    "cirkalang-run": (
        75,
        [CHECKS, "test cirkalang -- --exact cirkalang_run cirkalang_type_errors"],
    ),
    "cirkalang-rest": (
        75,
        [
            CHECKS,
            "test cirkalang -- --exact --skip cirkalang_run --skip cirkalang_type_errors",
            "test guide",
        ],
    ),
    # The other binaries of tests/ (a few minutes each).
    "misc": (
        75,
        [
            CHECKS,
            "test core",
            "test mir",
            "test driver",
            "test harness_selftest",
            "test workspace",
            "test achc_compat",
            "test bench",
            "test bindgen",
            "test remote_script",
            # The bidirectional FFI examples (FEAT-1041).
            "test ffi_examples",
            # An ignored test: it only runs with the control lines of
            # 10-testing.md §6.2 (FEAT-1042).
            "test ir_hashes",
        ],
    ),
}
# Nothing to bless in these.
NO_BLESS = {"runtime"}
# The commands of a shard in bless mode, where they differ: lint formats
# the sources (its patch carries the formatting) and still runs clippy.
BLESS_CMDS = {"lint": ["fmt-fix", "clippy"]}
FILTER_OK = re.compile(r"^[A-Za-z0-9_:.,=/+ -]*$")
# The test jobs pass --nocapture themselves (CIRKA_TEST_NOCAPTURE), and
# libtest refuses an option given twice, so a filter's own is dropped.
NOCAPTURE = "--nocapture"
# Test jobs at once. GitHub's budget of this repository is 6 jobs at a time
# in all, so a lane branch `ci/lane-<name>` (two lanes run side by side)
# gets 3, any other ci/** branch 6; `ci-parallel: <1-6>` overrides.
JOBS_IN_ALL = 6
JOBS_PER_LANE = 3


def control(message, key):
    m = re.search(rf"^[ \t]*{key}:[ \t]*(.*?)[ \t]*$", message, re.I | re.M)
    return m.group(1) if m else None


def fail(msg):
    print(f"ci-plan: {msg}", file=sys.stderr)
    sys.exit(1)


def with_filter(cmd, flt):
    """The command of an integration shard with the extra arguments, which
    replace the shard's own selection of tests (libtest ORs the names, so
    the shard's would run too): the arguments before a `--` are cargo's,
    the others libtest's."""
    if not flt or not cmd.startswith("test "):
        return cmd
    toks = flt.split()
    if "--" in toks:
        i = toks.index("--")
        cargo, lt = toks[:i], toks[i + 1:]
    else:
        cargo, lt = [], toks
    binary = cmd.split()[1]
    return " ".join(["test", binary] + cargo + (["--"] + lt if lt else []))


def main():
    if "--list" in sys.argv:
        for name, (timeout, cmds) in SHARDS.items():
            print(f"{name}\t{timeout} min\t{'; '.join(cmds)}")
        return
    message = os.environ.get("HEAD_MESSAGE", "")
    mode = (control(message, "ci-mode") or "test").lower()
    if mode not in ("test", "bless"):
        fail(f"unknown ci-mode: {mode} (test or bless)")
    ref = os.environ.get("REF_NAME", "")
    par = control(message, "ci-parallel")
    if par:
        if not par.isdigit() or not 1 <= int(par) <= JOBS_IN_ALL:
            fail(f"ci-parallel: {par} (1 to {JOBS_IN_ALL})")
        parallel = int(par)
    else:
        parallel = JOBS_PER_LANE if ref.startswith("ci/lane-") else JOBS_IN_ALL
    shards = control(message, "ci-shards")
    flt = control(message, "ci-filter") or ""
    if not FILTER_OK.match(flt):
        fail("ci-filter has characters other than letters, digits and _:.,=/+- ")
    if NOCAPTURE in flt.split():
        print(f"ci-plan: ci-filter: dropped {NOCAPTURE} (the test jobs pass it)")
        flt = " ".join(t for t in flt.split() if t != NOCAPTURE)
    if shards and shards.lower() != "all":
        names = [s.strip() for s in shards.split(",") if s.strip()]
        for s in names:
            if s not in SHARDS:
                fail(f"unknown shard: {s} (one of {', '.join(SHARDS)})")
    else:
        names = [
            s for s in SHARDS if not (mode == "bless" and s in NO_BLESS)
        ]
        shards = None
    if not names:
        fail("no shard selected")
    early = mode == "test" and "lint" in names
    if early:
        names = [n for n in names if n != "lint"]
    include = [
        {
            "name": n,
            "timeout": SHARDS[n][0],
            "cmds": "\n".join(
                with_filter(c, flt)
                for c in (
                    BLESS_CMDS.get(n, SHARDS[n][1])
                    if mode == "bless"
                    else SHARDS[n][1]
                )
            ),
        }
        for n in names
    ]
    tests = bool(include)
    if not tests:
        include = [{"name": "none", "timeout": 5, "cmds": ""}]
    # Totals can be checked against the list of all tests only when every
    # shard runs unfiltered.
    full = shards is None and not flt and mode == "test"
    outputs = {
        "mode": mode,
        "bless": "1" if mode == "bless" else "0",
        "full": "true" if full else "false",
        "filter": flt,
        "early": "1" if early else "0",
        "tests": "1" if tests else "0",
        "matrix": json.dumps({"include": include}, separators=(",", ":")),
        "parallel": str(parallel),
    }
    print(
        f"ci-plan: mode={mode} full={full} filter={flt!r} parallel={parallel}"
        f" early={early} tests={tests}"
    )
    for i in include if tests else []:
        print(f"ci-plan: shard {i['name']}: " + "; ".join(i["cmds"].split("\n")))
    out = os.environ.get("GITHUB_OUTPUT")
    if out:
        with open(out, "a") as f:
            for k, v in outputs.items():
                f.write(f"{k}={v}\n")


if __name__ == "__main__":
    main()
