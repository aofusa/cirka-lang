#!/usr/bin/env python3
"""Plans the test jobs of .github/workflows/ci.yml (10-testing.md §6).

Reads the message of the head commit of the pushed ref from $HEAD_MESSAGE
(the control lines, each on a line of its own):

    ci-mode: test|bless      bless: run with CIRKA_BLESS=1 / ACHC_BLESS=1
    ci-shards: a,b | all | none
                             run only these test jobs (`--list` prints them);
                             `none` runs no test job (with `ci-cross`)
    ci-filter: <arguments>   the arguments of `cargo test` of the integration
                             shards, instead of their own selection of
                             tests: libtest arguments (test names,
                             `--exact`), or `<cargo args> -- <libtest args>`
    ci-cross: a,b | all      also cross-build the toolchain in Docker for
                             `windows` and/or `macos` (FEAT-0053/0054,
                             10-testing.md §6.3); never without this line.
                             `windows-tests` is `windows` with the runtime
                             and the Windows test binaries
                             (build-cross.sh --tests, ADR-284), uploaded
                             as `cross-windows-tests`; `all` does not
                             include it. `macos-runtime` is `macos` with
                             the runtime (build-cross.sh macos --runtime,
                             ADR-286): rt/<triple>/libcirka_rt.a, release
                             and debug, in the artifact `cross-macos`, for
                             scripts/mac-run-tests.sh; not in `all` either.
                             `windows-mingw-trial` is the trial of the two
                             mingw-w64 link forms (FEAT-0351, D2:
                             docker/Dockerfile.windows-mingw-trial, with no
                             Microsoft file), a build of its own, uploaded
                             as `cross-windows-mingw-trial`; not in `all`.
                             `windows-mingw` links the 30 programs of
                             tests/cirkalang/windows-smoke.txt in the mingw
                             form (FEAT-0351, D2, unit 2:
                             docker/Dockerfile.windows-mingw, the real
                             driver in an installation tree, no Microsoft
                             file), builds cirka.exe and achc.exe with
                             gnullvm (unit 3) and checks the files; uploaded
                             as `cross-windows-mingw-tests` (tests-win/) and
                             `cross-windows-mingw` (the two compilers); not
                             in `all`, and it may run beside `windows-tests`
                             `linux` builds the Linux cirka and the runtime
                             for x86_64-unknown-linux-gnu (release, debug,
                             pic, pic-debug) on ubuntu:22.04 (FEAT-0347, R4:
                             docker/Dockerfile.linux, build-cross.sh linux),
                             measures the glibc it needs
                             (check-cross-artifacts.py linux) and uploads
                             `cross-linux`; 60 minutes; not in `all`.
                             `windows-z3` builds z3 for Windows from the
                             pinned source with llvm-mingw (FEAT-0347, R6a:
                             the stages z3 and z3-artifact of
                             docker/Dockerfile.windows-mingw, build-cross.sh
                             windows-z3), checks it with
                             check-cross-artifacts.py windows-z3
                             --allow-missing (R6c: a build that failed or was
                             skipped is an `::error` annotation and a line of
                             the step summary, and the job succeeds, so that
                             the dist job makes the Windows archive without
                             z3; the job `z3-windows`, "z3 for Windows", then
                             fails the run) and uploads `cross-windows-z3`;
                             120 minutes; not in `all`
    ci-z3-windows: build|skip
                             what the `windows-z3` entry of ci-cross does
                             (R6c): `build` (the default) builds z3 for
                             Windows, `skip` passes `--z3-windows skip` to
                             build-cross.sh (nothing is fetched or built;
                             the way a failed z3 goes through dist, end to
                             end). Refused without `windows-z3` in ci-cross
    ci-dist: archives        also build the three archives of a Release from
                             the products of this run in the job `dist`
                             (FEAT-0347, R5c; scripts/dist-products.sh,
                             scripts/dist-archive.sh and scripts/dist-scan.py
                             in docker/Dockerfile.dist-tools, 23 section
                             10.2). Needs `ci-cross` to hold `linux`,
                             `windows-mingw`, `windows-z3` and
                             `macos-runtime`, the outputs of the three
                             products (the plan names the missing ones; R6c:
                             the windows product needs the status of z3 for
                             Windows, which `ci-z3-windows: skip` decides
                             without a build)
    ci-dist: archives from <run-id>
                             the same, with the products of the earlier run
                             <run-id> (1 to 16 digits, no leading zero, at most
                             9007199254740991 and nothing else: download-artifact
                             reads it as a number): the
                             job downloads its `cross-linux`,
                             `cross-windows-mingw`, `cross-windows-z3` and
                             `cross-macos` artifacts (kept 7 days) after checking that the
                             run is of this repository, completed and
                             successful, is of the same workflow as this run
                             and was started by a push, and passes
                             `--allow-commit-mismatch` to dist-products.sh;
                             no condition on `ci-cross` (D6), except that it
                             must not hold `windows-z3` (refused: the job
                             `z3-windows` would check this run's artifact
                             while `dist` uses the products of <run-id>, and a
                             run whose z3 for Windows failed or was skipped
                             ends red, so it cannot be <run-id>). Refused with
                             `ci-mode: bless`, `ci-bench`,
                             `ci-bootstrap-measure` and `ci-dense-bench`
    ci-bench: <sha>          compare the native speed of this commit with the
                             commit <sha> (a full 40-hex SHA) in the job
                             `bench` (scripts/bench-compare.sh, FEAT-1046,
                             10-testing.md §6.4). Without `ci-shards` the run
                             has lint and this job only; with `ci-shards` the
                             test jobs run beside it, one job fewer
    ci-bootstrap-measure: 1  also measure Stage 0 against Stage 1 of the
                             selfhost compiler in the job `bench`
                             (bootstrap/measure.sh, FEAT-0318, 17-selfhost.md
                             §10.3), after the comparison of `ci-bench` when
                             both are given; alone, the job does only this
    ci-dense-bench: 1        also run the dense kernel benchmarks in the job
                             `bench` (bench/dense/run.sh, FEAT-0330,
                             19-dense-simd.md §10.3): CirkaLang against
                             Rust and C, uploaded as `dense-bench`. The same
                             rules as `ci-bootstrap-measure` (no bless, not
                             with `ci-cross`, one job of the six); after the
                             comparison of `ci-bench` and before the
                             measurement of `ci-bootstrap-measure` when
                             those are given too (one job runs them all, one
                             after the other, each also when an earlier one
                             failed); alone, the job does only this. Never
                             without the line
    ci-memcheck: 1           run the native programs of the integration shards
                             under valgrind's memcheck, as scripts/memcheck.sh
                             does (FEAT-1047, 10-testing.md §6.5):
                             CIRKA_ALLOC=system, CIRKA_VALGRIND=1 and
                             CIRKA_TEST_CASE_TIMEOUT x10; those shards' timeouts
                             x10 (at most 360 minutes). Refused with
                             `ci-mode: bless`, `ci-bench`,
                             `ci-bootstrap-measure` and `ci-dense-bench`
    ci-z3: <version>         run every test job with the pinned Linux z3 of
                             that version (FEAT-0347, R6b; scripts/ci-z3.py,
                             10-testing.md §6): the test job fetches the zip
                             `[z3-<version>.linux-x86_64]` of dist/pins.toml
                             (the archives' z3, 4.8.16, ADR-422), checks its
                             size and SHA-256 and sets CIRKA_Z3 to it inside
                             the container (scripts/ci-docker.sh,
                             CIRKA_Z3_DIR); CIRKA_VERIFY_RLIMIT keeps its
                             development value. It is to compare the
                             results of the shards that start z3 (`unit`,
                             `misc`, `cirkalang-run`, `cirkalang-rest`) with
                             those of the image's z3 (23-distribution.md §14,
                             item 18): the proof tests `cirkalang_verify` and
                             `cirkalang_verify_libraries` are in
                             `cirkalang-rest`, the `-- requires: z3` cases
                             and the contracts of the run cases in
                             `cirkalang-run` (tests/achc/verify does not
                             exist yet). The version must be three
                             dot-separated numbers and have a linux-x86_64
                             archive in dist/pins.toml, read here; refused
                             with `ci-mode: bless` (expected outputs must not
                             be blessed with another z3) and when the run's
                             test shards hold none of those four (the line
                             would do nothing). The answers of the on-disk
                             cache of verification (`_build/`) are keyed by
                             the query text, not by the solver: CI never
                             restores `_build/`, so a run starts empty; a
                             comparison on a local tree must delete
                             `_build/` before the second run. Without the
                             line the image's z3 (the
                             development one) is used; `ci-z3: 4.8.12` is
                             refused (its group [z3] is not of this form)
    ci-cases: <substring>    CIRKA_TEST_FILTER of the integration shards, the
                             apps shards too (their entries go through the
                             same filter, FEAT-1054): the
                             harness runs only the cases whose name contains
                             it (not a full run); a shard in which no case
                             ran fails (the Counts step), e.g. `ci-cases: net_tls_`
                             with `ci-memcheck: 1` and
                             `ci-shards: cirkalang-run`

and writes `mode`, `bless`, `full`, `filter`, `early`, `tests`, `parallel`,
`matrix` (the JSON of `strategy.matrix`), `memcheck` ("1" or "0"), `cases`, `z3` (the version of `ci-z3`, or empty), `bench` (the base commit of
`ci-bench`, or empty), `bootstrap_measure` and `dense_bench` ("1" or "0"; the job `bench`
runs when `bench` is not empty or one of these is "1"), `cross` (the requested systems,
comma separated, or empty), `cross_matrix` (entries `os`, `timeout` and
`tests`, "1" for windows-tests, `runtime`, "1" for macos-runtime, macos-bundled-sdk and windows-mingw, and
`sdk`, "bundled" for macos-bundled-sdk and "" otherwise: build-cross.sh then uses its
default, the Open SDK; `os` is `windows-mingw-trial` for the trial and `windows-mingw` for
the mingw form, whose `tests` is "1" but which build-cross.sh builds with no `--tests`
(its `runtime` is "1": `--runtime` copies out the msvc-triple runtime, rt/);
`linux` is the Linux image of FEAT-0347 and `windows-z3` z3 for Windows, R6a) and
`cross_parallel`, `dist` ("archives" or empty), `dist_run` (the digits of
`ci-dist: archives from <run-id>`, or empty) and `z3_windows` (`build` or
`skip`, from `ci-z3-windows`) to $GITHUB_OUTPUT. Standard library only.

The cross job, the bench job and the dist job count toward the 6 jobs at a
time of the repository: each runs one at a time, and while they run the test
matrix gets one job less for each (unless `ci-parallel` says otherwise). The
dist job of a run with `ci-cross` starts after the cross jobs, so the two
share one job. `ci-shards: misc`
or `ci-shards: none` with `ci-cross` or `ci-bench` keeps the total small.
`ci-bench` and `ci-cross` are refused together: both jobs run beside the
lint and the build, which would make four jobs at a time on a lane.

Lint first (FEAT-1037): in test mode a selected `lint` leaves the matrix
(`early=1`) and runs as the jobs `fmt`, first (when it fails nothing else
runs), and `clippy`, beside the build; the test jobs start when both have
passed. In bless mode lint stays in the matrix after the build (`fmt-fix`
makes the formatting patch). `tests=0` when no test job is left (only lint
was selected); the matrix then holds a placeholder, since GitHub refuses an
empty one.

The shards `apps`, `apps-gui-1`, `apps-gui-2` and `apps-gui-3` (FEAT-0326,
FEAT-0339, FEAT-0341, FEAT-0342) run `tests/apps.rs`: the build, the
formatting, the Linter and the cases of the projects under `apps/` and
`selfhost/`, and the self-test of that harness. `apps-gui-1`, `apps-gui-2`
and `apps-gui-3` are the tests `apps_gui_1`, `apps_gui_2` and `apps_gui_3`:
the projects `apps/games-core/<game>/gui` and under it, each game in the one
of them that the table `GUI_SHARDS` of `tests/apps.rs` says (about half of
the valgrind time together, 2097 s of 3988 s in run 52318771023; at the speed
of run 52449117851 the case lines of the three sum to about 1605 s, 1057 s
and 596 s, the third being the one that takes the next games); `apps` is the
rest of the binary and `selfhost`, with the projects that are no game's GUI.
A run that wants only these says
`ci-shards: lint,apps,apps-gui-1,apps-gui-2,apps-gui-3` (without `lint` it
skips fmt and clippy). They start at once up to the `parallel` jobs of the run: the split
adds jobs to the queue, not to the jobs at a time (the limit of 6 is
`max-parallel`, 3 on a lane).

Every test function of an integration binary runs in exactly one shard:
a binary split by test names has a last shard that runs "all the others"
with `--skip`; the report job checks the totals against `scripts/ci.sh list`.
"""

import json
import os
import re
import sys
import tomllib


def whole(rx, text, flags=0):
    """rx over all of text: the result of a search for rx anchored at both
    ends (None when the whole text does not fit it). `$` alone would let a
    trailing newline through."""
    if isinstance(rx, str):
        rx = re.compile(rx, flags)
    return re.compile(r"\A(?:" + rx.pattern + r")\Z", rx.flags).search(text)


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
            "test cross_build",
            # The Release workflow (FEAT-0347, unit R1): release-plan.py,
            # release-notes.py and the static checks of release.yml.
            "test dist",
            "test targets",
            # Linking macOS programs on Linux with the Open SDK (FEAT-0352).
            "test macos_link",
            "test remote_script",
            # The bidirectional FFI examples (FEAT-1041).
            "test ffi_examples",
            # An ignored test: it only runs with the control lines of
            # 10-testing.md §6.2 (FEAT-1042).
            "test ir_hashes",
        ],
    ),
    # The tests of apps/ and selfhost/ (FEAT-0326, 18-apps.md §1.2): the
    # harness of the Phase 3 projects, with its self-test, and the checks of
    # the selfhost compiler's library (FEAT-0314). Their own shards, so that
    # a unit of Phase 3 can run `ci-shards: apps,apps-gui-1,apps-gui-2,apps-gui-3`
    # alone. tests/apps.rs has 8 test functions: `apps_gui_1`, `apps_gui_2`
    # and `apps_gui_3` (the projects of the games' GUIs, about half of the
    # time, split by the table GUI_SHARDS of tests/apps.rs, FEAT-0339,
    # FEAT-0341, FEAT-0342) are the shards `apps-gui-1`, `apps-gui-2` and
    # `apps-gui-3`; the other 5 (the other projects and the harness's
    # self-tests) are `apps`, with selfhost.
    "apps": (
        60,
        [
            CHECKS,
            "test apps -- --exact --skip apps_gui_1 --skip apps_gui_2 --skip apps_gui_3",
            "test selfhost",
        ],
    ),
    "apps-gui-1": (60, [CHECKS, "test apps -- --exact apps_gui_1"]),
    "apps-gui-2": (60, [CHECKS, "test apps -- --exact apps_gui_2"]),
    "apps-gui-3": (60, [CHECKS, "test apps -- --exact apps_gui_3"]),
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
# Shards whose native programs the harness's suites run (`run_suite`), and
# so count the runs under valgrind: a memcheck run must have at least one
# per shard (scripts/test-counts.py --require-valgrind). `apps` and
# `apps-gui-1` to `apps-gui-3` have their own harness, which always runs
# valgrind (tests/apps.rs); the guide's programs
# (`cirkalang-rest`) and `achc-rest` do not go through the counted suites.
NO_VALGRIND = {"apps", "apps-gui-1", "apps-gui-2", "apps-gui-3"}
COUNTS_VALGRIND = {"achc-run", "achc-diff", "cirkalang-run", "misc"}
# Under memcheck the programs run tens of times slower (BUG-0041): the
# harness's case timeout (its default is 1800 seconds, as in memcheck.sh) and
# the timeout of the integration shards are multiplied, the latter up to
# GitHub's limit of a job.
MEMCHECK_FACTOR = 10
CASE_TIMEOUT_DEFAULT = 1800
JOB_TIMEOUT_MAX = 360
# Test jobs at once. GitHub's budget of this repository is 6 jobs at a time
# in all, so a lane branch `ci/lane-<name>` (two lanes run side by side)
# gets 3, any other ci/** branch 6; `ci-parallel: <1-6>` overrides.
JOBS_IN_ALL = 6
JOBS_PER_LANE = 3
# `ci-bench` takes a full commit SHA (lower-case hex): the control line is
# passed to `git fetch` and to a script, and a branch name or a short SHA
# could name a different commit tomorrow.
BENCH_SHA = re.compile(r"^[0-9a-f]{40}$")
# The systems of the cross job (docker/Dockerfile.<name>) and its timeout in
# minutes (the download of the SDK and the build take about 30).
CROSS = {"windows": 90, "macos": 90}
# Values of `ci-cross` that build with the macOS SDK the base image ships
# instead of the Open SDK, which `build-cross.sh macos` uses by default
# (FEAT-0354, D5; build-cross.sh macos --sdk bundled). Each is also a key of
# CROSS_MORE, which gives its system, timeout and `runtime`. It is a build
# beside `macos-runtime`, for comparison, not a replacement: the matrix entry
# has `sdk` "bundled" and the workflow names its artifact
# `cross-macos-bundled-sdk`, so that one commit can run both and the two can
# be compared. The old value `macos-open-sdk` is gone, with no alias.
CROSS_BUNDLED_SDK = ("macos-bundled-sdk",)
# Values of `ci-cross` that build more than the toolchain: name -> (system,
# timeout, tests, runtime). The runtime and the test binaries add about half
# an hour. `tests` ("1") is build-cross.sh --tests (windows; it builds the
# runtime too); `runtime` ("1") is build-cross.sh --runtime alone (macos:
# the runtime is the whole of what the Mac needs besides the compilers).
CROSS_MORE = {
    "windows-tests": ("windows", 120, "1", "0"),
    "macos-runtime": ("macos", 120, "0", "1"),
    "macos-bundled-sdk": ("macos", 120, "0", "1"),
}
# Values of `ci-cross` that are a build of their own (docker/Dockerfile.<name>,
# build-cross.sh <name>) and that `all` leaves out: name -> timeout. The
# mingw-w64 trial (FEAT-0351) builds the runtimes, cirka.exe for gnullvm and
# the smoke programs twice.
CROSS_TRIAL = {"windows-mingw-trial": 120}
# The mingw form's own build (FEAT-0351, D2, unit 2; docker/Dockerfile.windows-
# mingw, build-cross.sh windows-mingw): name -> timeout. It makes `tests-win/`
# (so `tests` is "1" for the artifact `cross-windows-mingw-tests`) without
# `--tests`: the workflow does not pass that flag to it. Its `runtime` is "1"
# (FEAT-0347, R4 fix 2): the workflow passes `--runtime`, which copies the
# runtime for the msvc triple out as `rt/`, so that the one full run of the three
# systems can feed `dist-products.sh --from` (R5); the checker then checks `rt/`.
# Since unit 3 it also
# builds cirka.exe and achc.exe with gnullvm (a second release build of the
# two compilers, in a stage that BuildKit runs beside the Linux cirka and the
# runtimes, on the same cores): 120 minutes, the limit of the trial, which did
# comparable work, and not the 90 of unit 2's guess. The limit is still a
# guess, to be checked on the first run. `all` leaves it out.
CROSS_MINGW = {"windows-mingw": 120}
# The Linux image (FEAT-0347, R4; docker/Dockerfile.linux, build-cross.sh
# linux): name -> timeout. It builds `cirka` and the four flavours of the
# runtime on ubuntu:22.04, with no achc and no LLVM: about half an hour, and
# the limit is 60 minutes. The first run measures it. `all` leaves it out.
CROSS_LINUX = {"linux": 60}
# z3 for Windows (FEAT-0347, R6a; the stages z3 and z3-artifact of
# docker/Dockerfile.windows-mingw, build-cross.sh windows-z3): name -> timeout.
# It builds the image's tool and llvm-mingw stages and then z3 with CMake and
# ninja (about a thousand C++ files, Release) on the runner's cores: 120
# minutes, a guess that the first run measures. No tests, no runtime: the
# workflow checks it with check-cross-artifacts.py windows-z3 --allow-missing
# and uploads `cross-windows-z3`, which the dist job reads (R6c). `all` leaves
# it out.
CROSS_Z3 = {"windows-z3": 120}
# `ci-z3-windows: build|skip` (R6c): passed as build-cross.sh --z3-windows.
Z3_WINDOWS_VALUES = ("build", "skip")
# The outputs of the three products of the `dist` job (FEAT-0347, R5c; R6c
# adds windows-z3, the status of z3 for Windows that the windows product
# needs): what `ci-dist: archives` without a run needs `ci-cross` to hold. The
# artifacts they upload are cross-linux, cross-windows-mingw, cross-windows-z3
# and cross-macos (the name of `macos-runtime` is `macos`).
DIST_PRODUCTS = ("linux", "windows-mingw", "windows-z3", "macos-runtime")
# `ci-dist: archives [from <run-id>]`: the run id is 1 to 16 digits with no
# leading zero, at most 9007199254740991 (2^53 - 1), ASCII only, and nothing else
# (it reaches `gh api` and a download, as data; download-artifact reads `run-id`
# as a JavaScript number, which rounds above 2^53: a real id has 11 digits today).
DIST_RUN_MAX = 9007199254740991
DIST_LINE = re.compile(r"archives(?:[ \t]+from[ \t]+([1-9][0-9]{0,15}))?", re.I | re.A)


# `ci-z3: <version>` (FEAT-0347, R6b): three dot-separated numbers, and the
# Linux archive of that version in dist/pins.toml, whose table
# `[z3-<version>.linux-x86_64]` TOML reads as the keys z3-<major>, <minor>,
# <patch> and linux-x86_64, one in the next (scripts/ci-z3.py reads it the same
# way; `python3 -I` cannot import it).
Z3_VERSION = re.compile(r"(0|[1-9][0-9]{0,3})\.(0|[1-9][0-9]{0,3})\.(0|[1-9][0-9]{0,3})", re.A)
PINS_FILE = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "dist", "pins.toml")
# The shards whose test binaries start z3 (the solver of the proofs): `unit`
# (cirka-smt and cirkalang-check), `misc` (tests/bench.rs and the harness of
# tests/), `cirkalang-run` (the `-- requires: z3` cases of
# tests/cirkalang/run, `fail/fixable/contracts.cirka`, and every case whose
# obligations the default contracts mode proves) and `cirkalang-rest`
# (`cirkalang_verify`, `cirkalang_verify_libraries` and the guide). A `ci-z3`
# line does something only when the run has one of them.
Z3_SHARDS = ("unit", "misc", "cirkalang-run", "cirkalang-rest")


def control(message, key):
    m = re.search(rf"^[ \t]*{key}:[ \t]*(.*?)[ \t]*$", message, re.I | re.M)
    return m.group(1) if m else None


def bench_base(value):
    """The base commit of a `ci-bench` line: a full SHA, or empty (none)."""
    if value is None or value.strip().lower() in ("", "none"):
        return ""
    v = value.strip()
    if not BENCH_SHA.match(v):
        fail(f"ci-bench: {v!r} is not a full 40-hex commit SHA (lower case)")
    return v


def z3_version(value):
    """The version of a `ci-z3` line, or empty (none). It must have the
    linux-x86_64 archive of [z3-<version>] in dist/pins.toml."""
    if value is None or value.strip().lower() in ("", "none"):
        return ""
    v = value.strip()
    m = whole(Z3_VERSION, v)
    if not m:
        fail(f"ci-z3: {v!r} is not a version (three dot-separated numbers)")
    try:
        with open(PINS_FILE, "rb") as f:
            pins = tomllib.load(f)
    except (OSError, tomllib.TOMLDecodeError) as e:
        fail(f"ci-z3: dist/pins.toml cannot be read: {e}")
    node = pins
    for key in (f"z3-{m.group(1)}", m.group(2), m.group(3), "linux-x86_64"):
        if not isinstance(node, dict) or not isinstance(node.get(key), dict):
            fail(f"ci-z3: dist/pins.toml has no table [z3-{v}.linux-x86_64]")
        node = node[key]
    if not all(k in node for k in ("url", "size", "sha256")):
        fail(f"ci-z3: the table [z3-{v}.linux-x86_64] of dist/pins.toml has no url, size and sha256")
    return v


def one_flag(name, value):
    """The value of a `ci-bootstrap-measure` or `ci-dense-bench` line: 1 (run
    it) or 0."""
    if value is None or value.strip() in ("", "0"):
        return False
    if value.strip() == "1":
        return True
    fail(f"{name}: {value.strip()!r} (1 or 0)")


def memcheck_flag(value):
    """The value of a `ci-memcheck` line: 1 (memcheck) or 0."""
    if value is None or value.strip() in ("", "0"):
        return False
    if value.strip() == "1":
        return True
    fail(f"ci-memcheck: {value.strip()!r} (1 or 0)")


def is_integration(cmds):
    """Whether a shard runs integration binaries (`test <name>`): only
    those run native programs, and only they take CIRKA_ALLOC,
    CIRKA_VALGRIND and CIRKA_TEST_FILTER (scripts/memcheck.sh runs
    `cargo test --test '*'` alone)."""
    return any(c.startswith("test ") for c in cmds)


def cross_list(value):
    """The systems of a `ci-cross` line: names, or `all`, or `none`."""
    if value is None or value.strip().lower() in ("", "none"):
        return []
    if value.strip().lower() == "all":
        return list(CROSS)
    names = []
    for n in (t.strip().lower() for t in value.split(",")):
        if n not in CROSS and n not in CROSS_MORE and n not in CROSS_TRIAL and n not in CROSS_MINGW and n not in CROSS_LINUX and n not in CROSS_Z3:
            known = ", ".join(list(CROSS) + list(CROSS_MORE) + list(CROSS_TRIAL) + list(CROSS_MINGW) + list(CROSS_LINUX) + list(CROSS_Z3))
            fail(f"unknown ci-cross: {n} ({known}, all, none)")
        if n not in names:
            names.append(n)
    # One build per system: `windows-tests` also builds what `windows` does.
    for n, (system, *_) in CROSS_MORE.items():
        if n in names and system in names and n not in CROSS_BUNDLED_SDK:
            names.remove(system)
    return names


def cross_entry(name):
    """The cross job's matrix entry of a `ci-cross` value."""
    if name in CROSS_MORE:
        system, timeout, tests, runtime = CROSS_MORE[name]
        return {"os": system, "timeout": timeout, "tests": tests, "runtime": runtime}
    if name in CROSS_TRIAL:
        return {"os": name, "timeout": CROSS_TRIAL[name], "tests": "0", "runtime": "0"}
    if name in CROSS_MINGW:
        return {"os": name, "timeout": CROSS_MINGW[name], "tests": "1", "runtime": "1"}
    if name in CROSS_LINUX:
        return {"os": name, "timeout": CROSS_LINUX[name], "tests": "0", "runtime": "0"}
    if name in CROSS_Z3:
        return {"os": name, "timeout": CROSS_Z3[name], "tests": "0", "runtime": "0"}
    return {"os": name, "timeout": CROSS[name], "tests": "0", "runtime": "0"}


def dist_request(value, cross):
    """The `ci-dist` line: (`archives` or empty, the run id or empty). With no
    run id the products of this run are used, so `ci-cross` must hold all of
    DIST_PRODUCTS; with a run id `ci-cross` must not hold `windows-z3`."""
    if value is None or value.strip().lower() in ("", "none"):
        return "", ""
    m = whole(DIST_LINE, value.strip())
    if not m:
        fail(
            f"ci-dist: {value.strip()!r} (archives, or archives from <run-id>:"
            f" 1 to 16 digits, no leading zero, at most {DIST_RUN_MAX})"
        )
    run = m.group(1) or ""
    if m.group(1) and "windows-z3" in cross:
        fail(
            "ci-dist: archives from <run-id> cannot be combined with ci-cross: windows-z3"
            " (the job z3-windows would check the artifact of this run, while dist would use"
            " the products of the earlier run; a run whose z3 for Windows failed or was"
            " skipped ends red, so it cannot be the earlier run either)"
        )
    if run and int(run) > DIST_RUN_MAX:
        fail(
            f"ci-dist: the run id {run} is above {DIST_RUN_MAX} (2^53 - 1):"
            " download-artifact would round it"
        )
    if not run:
        missing = [p for p in DIST_PRODUCTS if p not in cross]
        if missing:
            fail(
                "ci-dist: archives needs ci-cross to hold "
                + ", ".join(DIST_PRODUCTS)
                + "; missing: "
                + ", ".join(missing)
                + " (or name an earlier run: ci-dist: archives from <run-id>)"
            )
    return "archives", run


def z3_windows_request(value, cross):
    """The `ci-z3-windows` line (R6c): `build` (also without the line) or
    `skip`, and only beside `windows-z3` in ci-cross."""
    if value is None or value.strip() == "":
        return "build"
    v = value.strip().lower()
    if v not in Z3_WINDOWS_VALUES:
        fail(f"ci-z3-windows: {value.strip()!r} (build or skip)")
    if "windows-z3" not in cross:
        fail("ci-z3-windows needs windows-z3 in ci-cross (it is passed to build-cross.sh windows-z3)")
    return v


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
    cross = cross_list(control(message, "ci-cross"))
    bench = bench_base(control(message, "ci-bench"))
    measure = one_flag("ci-bootstrap-measure", control(message, "ci-bootstrap-measure"))
    dense = one_flag("ci-dense-bench", control(message, "ci-dense-bench"))
    dist, dist_run = dist_request(control(message, "ci-dist"), cross)
    z3_windows = z3_windows_request(control(message, "ci-z3-windows"), cross)
    z3 = z3_version(control(message, "ci-z3"))
    # The job `bench` runs for any of the three (FEAT-0318, FEAT-0330).
    bench_job = bool(bench or measure or dense)
    flt = control(message, "ci-filter") or ""
    if not FILTER_OK.match(flt):
        fail("ci-filter has characters other than letters, digits and _:.,=/+- ")
    cases = (control(message, "ci-cases") or "").strip()
    if not FILTER_OK.match(cases):
        fail("ci-cases has characters other than letters, digits and _:.,=/+- ")
    memcheck = memcheck_flag(control(message, "ci-memcheck"))
    if NOCAPTURE in flt.split():
        print(f"ci-plan: ci-filter: dropped {NOCAPTURE} (the test jobs pass it)")
        flt = " ".join(t for t in flt.split() if t != NOCAPTURE)
    if bench and mode == "bless":
        fail("ci-bench compares speed: it has no bless mode")
    if measure and mode == "bless":
        fail("ci-bootstrap-measure measures speed: it has no bless mode")
    if dense and mode == "bless":
        fail("ci-dense-bench measures speed: it has no bless mode")
    if z3 and mode == "bless":
        fail("ci-z3 cannot be combined with ci-mode: bless (expected outputs must not be blessed with another z3)")
    if dist:
        for why, on in (
            ("ci-mode: bless (it builds archives, it has no bless mode)", mode == "bless"),
            ("ci-bench", bool(bench)),
            ("ci-bootstrap-measure", measure),
            ("ci-dense-bench", dense),
        ):
            if on:
                fail(f"ci-dist cannot be combined with {why}")
    if memcheck:
        for why, on in (
            ("ci-mode: bless (a bless run has no memcheck)", mode == "bless"),
            ("ci-bench (speed under valgrind means nothing)", bool(bench)),
            ("ci-bootstrap-measure (speed under valgrind means nothing)", measure),
            ("ci-dense-bench (speed under valgrind means nothing)", dense),
        ):
            if on:
                fail(f"ci-memcheck cannot be combined with {why}")
    if bench and cross:
        # The bench job starts after fmt and the cross jobs after the plan:
        # beside clippy and the build they make more than JOBS_PER_LANE.
        fail(
            "ci-bench and ci-cross in one run would take more than "
            f"{JOBS_PER_LANE} jobs at a time on a lane: ask for them in separate runs"
        )
    if measure and cross:
        # The same job as ci-bench.
        fail(
            "ci-bootstrap-measure and ci-cross in one run would take more than "
            f"{JOBS_PER_LANE} jobs at a time on a lane: ask for them in separate runs"
        )
    if dense and cross:
        # The same job as ci-bench.
        fail(
            "ci-dense-bench and ci-cross in one run would take more than "
            f"{JOBS_PER_LANE} jobs at a time on a lane: ask for them in separate runs"
        )
    # What else the run does besides the tests: `ci-shards: none` is for it.
    extra = bool(cross or bench_job or dist)
    if shards and shards.lower() == "none":
        if not extra:
            fail(
                "ci-shards: none runs nothing without ci-cross or ci-bench"
                " (or ci-bootstrap-measure, ci-dense-bench or ci-dist)"
            )
        names = []
    elif bench_job and not shards:
        # The speed comparison alone, after the lint: no test job.
        names = ["lint"]
    elif shards and shards.lower() != "all":
        names = [s.strip() for s in shards.split(",") if s.strip()]
        for s in names:
            if s not in SHARDS:
                fail(f"unknown shard: {s} (one of {', '.join(SHARDS)})")
    else:
        names = [
            s for s in SHARDS if not (mode == "bless" and s in NO_BLESS)
        ]
        shards = None
    if not names and not (extra and shards and shards.lower() == "none"):
        fail("no shard selected")
    if z3 and not any(n in Z3_SHARDS for n in names):
        fail(
            f"ci-z3: {z3} does nothing without a shard that starts z3"
            f" ({', '.join(Z3_SHARDS)}): add one to ci-shards, or drop the line"
        )
    early = mode == "test" and "lint" in names
    if early:
        names = [n for n in names if n != "lint"]
    include = [
        {
            "name": n,
            "timeout": SHARDS[n][0],
            "valgrind": "1"
            if memcheck and is_integration(SHARDS[n][1]) and n not in NO_VALGRIND
            else "",
            "need_runs": "1" if memcheck and n in COUNTS_VALGRIND else "",
            # Every integration shard gets the case filter, apps and
            # apps-gui-1 to apps-gui-3 too: their entries go through
            # run_suite and run_cases like those of the other harnesses
            # (tests/apps.rs, FEAT-1054). They are not run under memcheck
            # (NO_VALGRIND), so only `valgrind` leaves them out.
            "cases": cases if is_integration(SHARDS[n][1]) else "",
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
    for i in include:
        if i["valgrind"]:
            i["timeout"] = min(JOB_TIMEOUT_MAX, i["timeout"] * MEMCHECK_FACTOR)
    tests = bool(include)
    if not tests:
        include = [
            {
                "name": "none",
                "timeout": 5,
                "valgrind": "",
                "need_runs": "",
                "cases": "",
                "cmds": "",
            }
        ]
    # The cross job and the bench job take one of the jobs at a time each:
    # the tests give them up, unless the commit says how many test jobs to
    # run. So does the dist job, except that with `ci-cross` it needs the
    # cross jobs and starts only after them: they share the one job.
    if tests and not par:
        parallel = max(1, parallel - bool(cross) - bench_job - (1 if dist and not cross else 0))
    cross_include = [
        dict(cross_entry(n), sdk="bundled" if n in CROSS_BUNDLED_SDK else "") for n in cross
    ] or [
        {"os": "none", "timeout": 5, "tests": "0", "runtime": "0"}
    ]
    cross_parallel = 1 if tests else min(len(cross_include), parallel)
    # Totals can be checked against the list of all tests only when every
    # shard runs unfiltered.
    full = shards is None and not flt and not cases and mode == "test" and not bench_job
    outputs = {
        "mode": mode,
        "bless": "1" if mode == "bless" else "0",
        "full": "true" if full else "false",
        "filter": flt,
        "memcheck": "1" if memcheck else "0",
        "cases": cases,
        "case_timeout": str(CASE_TIMEOUT_DEFAULT * MEMCHECK_FACTOR) if memcheck else "",
        "early": "1" if early else "0",
        "tests": "1" if tests else "0",
        "matrix": json.dumps({"include": include}, separators=(",", ":")),
        "parallel": str(parallel),
        "z3": z3,
        "bench": bench,
        "bootstrap_measure": "1" if measure else "0",
        "dense_bench": "1" if dense else "0",
        "cross": ",".join(cross),
        "cross_matrix": json.dumps({"include": cross_include}, separators=(",", ":")),
        "cross_parallel": str(cross_parallel),
        "dist": dist,
        "dist_run": dist_run,
        "z3_windows": z3_windows,
    }
    print(
        f"ci-plan: mode={mode} full={full} filter={flt!r} parallel={parallel}"
        f" early={early} tests={tests} cross={','.join(cross) or '-'}"
        f" memcheck={int(memcheck)} cases={cases!r}"
        f" bench={bench or '-'} bootstrap-measure={int(measure)}"
        f" dense-bench={int(dense)}"
        f" dist={dist or '-'}"
        f" z3={z3 or '-'}"
        f" z3-windows={z3_windows}"
        + (f" dist-run={dist_run}" if dist_run else "")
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
