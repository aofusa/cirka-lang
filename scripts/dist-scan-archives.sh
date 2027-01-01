#!/usr/bin/env bash
# The scan of the three archives of a Release (FEAT-0347, R5c; docs/design/
# 23-distribution.md section 10.2): unpack cirka-VER-linux-x86_64.tar.xz,
# cirka-VER-windows-x86_64.zip and cirka-VER-macos-universal.tar.xz, and run
# scripts/dist-scan.py on each. The `dist` job of ci.yml calls this script, and so
# will release.yml's `scan` job (R8).
#
#   scripts/dist-scan-archives.sh [--allow-stand-ins] [--lists DIR] [--pins FILE] ARCHIVES LOGS VERSION
#
# ARCHIVES is the directory of the archives, LOGS the directory that gets the
# output, and VERSION is N.N.N or N.N.N-dev. --lists is the directory of the lists
# (default: dist/ of this checkout). --pins is the pins file (default:
# dist/pins.toml of this checkout): the scan gets the pinned z3 version from it
# (`--z3-version`; check 3 allows z3's version text in the z3 binaries), the
# `version` of [z3-4.8.16] (the group of the z3 zips, Z3_GROUP of
# scripts/dist-archive.py) and of [z3-4.8.16-source] (the Windows z3, built from
# source), read with Python's tomllib. The two must be equal and N.N.N, or the
# script stops with exit 2 before any scan.
#
# All three kinds are scanned every time, whatever the first one said: a scan that
# finds a failure does not stop the others (this script does not run with -e, which
# the steps of the workflows do). It writes to LOGS:
#   scan-linux.log, scan-windows.log, scan-macos.log   the output of each scan
#   scan-lists.log                                     where each list came from
#   verdicts                                           one line per kind: `linux pass`,
#                                                      `windows FAIL` or `macos error`
#   scan-summary.txt                                   the verdicts and one verdict line
#                                                      (what the job's summary prints)
# A verdict is `pass` (exit 0), `FAIL` (exit 1: a finding) or `error`. An exit of 1 is
# a finding only when the log ends with the scan's own summary line (`scan <kind>: N
# entries, M failures`, M at least 1); any other exit of 1 (a traceback), an exit of 2,
# any other exit, a missing summary line after an exit of 0, and an archive that cannot
# be unpacked are `error`.
#
# The lists are the three of R7: dist/manifest.txt, dist/external.files.sha256 and
# dist/licences.txt (and dist/open-sdk.files.sha256 and dist/open-sdk.symlinks, which
# are always read).
#   all three present          strict mode
#   none present               an error, unless --allow-stand-ins: then stand-in mode,
#                              with lists made from the unpacked tree, each with the one
#                              section of its kind (check 1 passes by construction, the
#                              external list is an empty section, so the pinned LLVM
#                              files are read as ours, the licence list is what the tree
#                              holds; a tree with no licence text gets a line that fails
#                              check 6, on purpose)
#   one or two present         an error before any scan
# --allow-stand-ins is for ci.yml only, until R7's lists are in the tree: release.yml
# must never use stand-ins (scripts/check-release-workflow.py refuses the option in its
# text). The script also refuses the option itself (exit 2) when GITHUB_REF starts with
# refs/tags/ or GITHUB_WORKFLOW_REF names .github/workflows/release.yml, so a wrapper
# script that passes it on cannot scan a Release with stand-ins. R8's release.yml calls
# this script directly, with no wrapper and no option.
#
# Each archive must unpack to exactly one entry, the top directory cirka-VERSION-SUFFIX,
# which is not a link: another top-level member, or a top directory that is a link, is
# an `error` of that kind.
#
# Exit status (decided after all three kinds are scanned):
#   strict mode     0 when all three pass, 1 when any is FAIL and none is error,
#                   2 when any is error
#   stand-in mode   0 unless any is error, then 2 (a FAIL is printed, not a failure)
#   a usage error, or lists that are not all or none: 2
#
# For tests only: DIST_SCAN_PY_FOR_TESTS names another script to run in place of
# scripts/dist-scan.py (tests/dist.rs uses a fake that prints what it is told to); the
# path is then printed and written to scan-lists.log.
# Needs `bash`, python3 (3.12: the archives are unpacked with its tarfile `data` filter
# and zipfile) and `readelf` for the scan of the ELF files.
# No -e, even when a caller runs `bash -e this-script` (a scan that exits 1 must not stop the rest).
set +e
set -uo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
lists_dir="$here/../dist"
pins="$here/../dist/pins.toml"
allow_stand_ins=0
pos=()
while [ "$#" -gt 0 ]; do
  case "$1" in
    --allow-stand-ins) allow_stand_ins=1; shift ;;
    --lists)
      if [ "$#" -lt 2 ]; then echo "dist-scan-archives: --lists needs a directory" >&2; exit 2; fi
      lists_dir="$2"; shift 2 ;;
    --pins)
      if [ "$#" -lt 2 ]; then echo "dist-scan-archives: --pins needs a file" >&2; exit 2; fi
      pins="$2"; shift 2 ;;
    --) shift; while [ "$#" -gt 0 ]; do pos+=("$1"); shift; done ;;
    -*) echo "dist-scan-archives: unknown option $1" >&2; exit 2 ;;
    *) pos+=("$1"); shift ;;
  esac
done
if [ "$allow_stand_ins" = 1 ]; then
  case "${GITHUB_REF:-}" in
    refs/tags/*)
      echo "dist-scan-archives: --allow-stand-ins is refused on a tag (GITHUB_REF is ${GITHUB_REF}): a Release is scanned strictly" >&2
      exit 2 ;;
  esac
  case "${GITHUB_WORKFLOW_REF:-}" in
    *.github/workflows/release.yml*)
      echo "dist-scan-archives: --allow-stand-ins is refused in release.yml (GITHUB_WORKFLOW_REF is ${GITHUB_WORKFLOW_REF}): a Release is scanned strictly" >&2
      exit 2 ;;
  esac
fi
if [ "${#pos[@]}" != 3 ]; then
  echo "usage: dist-scan-archives.sh [--allow-stand-ins] [--lists DIR] [--pins FILE] ARCHIVES LOGS VERSION" >&2
  exit 2
fi
archives="${pos[0]}"
logs="${pos[1]}"
version="${pos[2]}"
if ! [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-dev)?$ ]]; then
  echo "dist-scan-archives: the version is not N.N.N or N.N.N-dev" >&2
  exit 2
fi
if [ ! -d "$archives" ]; then echo "dist-scan-archives: $archives is not a directory" >&2; exit 2; fi
mkdir -p "$logs" || exit 2
scan_py="${DIST_SCAN_PY_FOR_TESTS:-$here/dist-scan.py}"

kinds=(linux windows macos)
rm -f "$logs/verdicts" "$logs/scan-summary.txt" "$logs/scan-lists.log" "$logs/scan-linux.log" "$logs/scan-windows.log" "$logs/scan-macos.log"
if [ -n "${DIST_SCAN_PY_FOR_TESTS:-}" ]; then
  echo "the scan is $scan_py (DIST_SCAN_PY_FOR_TESTS, for tests), not scripts/dist-scan.py" | tee "$logs/scan-lists.log"
fi

# The summary when no scan runs: an error before any of them.
refuse() {
  echo "dist-scan-archives: $1" >&2
  { echo "scan error: $1"; } > "$logs/scan-summary.txt"
  exit 2
}

# ---- the lists
present=()
missing=()
for f in manifest.txt external.files.sha256 licences.txt; do
  if [ -f "$lists_dir/$f" ]; then present+=("$f"); else missing+=("$f"); fi
done
if [ "${#present[@]}" = 3 ]; then
  mode=strict
  echo "the lists of R7 are in the tree (${present[*]}): strict mode" | tee -a "$logs/scan-lists.log"
elif [ "${#present[@]}" = 0 ]; then
  if [ "$allow_stand_ins" != 1 ]; then
    refuse "none of the lists (${missing[*]}) is in $lists_dir, and --allow-stand-ins is not given"
  fi
  mode=standin
  echo "none of the lists of R7 (${missing[*]}) is in the tree: stand-in lists made from each unpacked tree" | tee -a "$logs/scan-lists.log"
else
  refuse "only some of the lists are in $lists_dir (present: ${present[*]}; missing: ${missing[*]}): all three or none"
fi
for f in open-sdk.files.sha256 open-sdk.symlinks; do
  if [ ! -f "$lists_dir/$f" ]; then refuse "$lists_dir/$f is missing"; fi
done

# ---- the pinned z3 version (the scan's --z3-version): the version of the group of the
# z3 zips and of the group of the Windows z3's source, which must be the same.
z3_version="$(python3 -I -B - "$pins" <<'PY'
import re
import sys
import tomllib

# The groups of dist/pins.toml: Z3_GROUP of scripts/dist-archive.py (the z3 zips of
# the Linux and macOS archives) and the source of the Windows z3 (R6a).
GROUPS = ("z3-4.8.16", "z3-4.8.16-source")


def whole(rx, text):
    """rx over all of text (None when the whole text does not fit it)."""
    return re.compile(r"\A(?:" + rx + r")\Z").search(text)


try:
    with open(sys.argv[1], "rb") as f:
        pins = tomllib.load(f)
except (OSError, tomllib.TOMLDecodeError) as e:
    sys.exit(f"the pins file cannot be read: {type(e).__name__}")
found = []
for group in GROUPS:
    # A dot in a bare TOML key separates tables: [z3-4.8.16] is z3-4 -> 8 -> 16.
    t = pins
    for part in group.split("."):
        t = t.get(part) if isinstance(t, dict) else None
    v = t.get("version") if isinstance(t, dict) else None
    if not isinstance(v, str) or not whole(r"[0-9]+\.[0-9]+\.[0-9]+", v):
        sys.exit(f"[{group}] has no version of three numbers")
    found.append(v)
if found[0] != found[1]:
    sys.exit(f"the versions of [{GROUPS[0]}] and [{GROUPS[1]}] differ")
print(found[0])
PY
)" || refuse "the pinned z3 version cannot be read from $pins (see the line above)"
echo "the pinned z3 version is $z3_version ([z3-4.8.16] and [z3-4.8.16-source] of $pins)" | tee -a "$logs/scan-lists.log"

work="$(mktemp -d "${TMPDIR:-/tmp}/dist-scan-archives.XXXXXX")" || refuse "cannot make a work directory"
trap 'rm -rf "$work"' EXIT

# Unpack one archive (a .tar.xz or a .zip) into a directory: no absolute path, no `..`,
# no link to outside the directory (tarfile's data filter), and no symbolic link in a zip.
unpack() {
  python3 -I -B - "$1" "$2" <<'PY'
import sys
import tarfile
import zipfile

src, dest = sys.argv[1], sys.argv[2]
try:
    if src.endswith(".zip"):
        with zipfile.ZipFile(src) as z:
            for info in z.infolist():
                if (info.external_attr >> 28) == 0xA:
                    raise ValueError("a symbolic link in a zip archive")
            z.extractall(dest)
    else:
        with tarfile.open(src, "r:xz") as t:
            t.extractall(dest, filter="data")
except Exception as e:
    print(f"cannot unpack {src}: {type(e).__name__}: {e}", file=sys.stderr)
    sys.exit(1)
PY
}

# The verdict of one scan from its exit status and its log: pass, FAIL or error.
classify() {
  local kind="$1" rc="$2" log="$3" last n
  last="$(grep -v '^[[:space:]]*$' "$log" | tail -n 1)"
  if [[ "$last" =~ ^scan\ $kind:\ [0-9]+\ entries,\ ([0-9]+)\ failures$ ]]; then
    n="${BASH_REMATCH[1]}"
    if [ "$rc" = 0 ] && [ "$n" = 0 ]; then echo pass; return; fi
    if [ "$rc" = 1 ] && [ "$n" != 0 ]; then echo FAIL; return; fi
  fi
  echo error
}

for kind in "${kinds[@]}"; do
  case "$kind" in
    linux) suffix=linux-x86_64; ext=tar.xz ;;
    windows) suffix=windows-x86_64; ext=zip ;;
    macos) suffix=macos-universal; ext=tar.xz ;;
  esac
  top="cirka-$version-$suffix"
  log="$logs/scan-$kind.log"
  echo "== scan $kind ($top.$ext) =="
  mkdir -p "$work/$kind"
  tree="$work/$kind/$top"
  ok=1
  if ! unpack "$archives/$top.$ext" "$work/$kind" > "$log" 2>&1; then
    ok=0
  fi
  # The kind's directory holds exactly the top directory, which is not a link.
  entries="$(find "$work/$kind" -mindepth 1 -maxdepth 1 -printf '%f\n' | LC_ALL=C sort)"
  if [ -L "$tree" ]; then
    echo "$top is a link, not a directory" >> "$log"; ok=0
  elif [ ! -d "$tree" ]; then
    echo "the archive has no directory $top" >> "$log"; ok=0
  elif [ "$entries" != "$top" ]; then
    echo "the archive holds entries other than $top: $(printf '%s' "$entries" | tr '\n' ' ')" >> "$log"; ok=0
  fi
  if [ "$ok" != 1 ]; then
    cat "$log"
    echo "$kind error" >> "$logs/verdicts"
    continue
  fi
  manifest="$lists_dir/manifest.txt"
  external="$lists_dir/external.files.sha256"
  licences="$lists_dir/licences.txt"
  if [ "$mode" = standin ]; then
    mkdir -p "$work/lists"
    manifest="$work/lists/manifest-$kind.txt"
    external="$work/lists/external-$kind.txt"
    licences="$work/lists/licences-$kind.txt"
    { echo "[$kind]"; (cd "$tree" && find . -mindepth 1 \( -type f -o -type l \) -printf '%P\n' | LC_ALL=C sort); } > "$manifest"
    echo "[$kind]" > "$external"
    texts="$(cd "$tree" && if [ -d share/licenses ]; then find share/licenses -type f -printf '%P\n'; fi | LC_ALL=C sort)"
    # The scan refuses an empty section of an archive kind: this line is a check 6
    # failure, on purpose.
    if [ -z "$texts" ]; then texts="no-licence-texts-in-the-tree"; fi
    printf '[%s]\n%s\n' "$kind" "$texts" > "$licences"
  fi
  python3 -I -B "$scan_py" --tree "$tree" --kind "$kind" \
    --manifest "$manifest" --external "$external" \
    --open-sdk "$lists_dir/open-sdk.files.sha256" --open-sdk-symlinks "$lists_dir/open-sdk.symlinks" \
    --licences "$licences" --z3-version "$z3_version" > "$log" 2>&1
  rc=$?
  cat "$log"
  verdict="$(classify "$kind" "$rc" "$log")"
  echo "scan $kind: exit $rc, verdict $verdict"
  echo "$kind $verdict" >> "$logs/verdicts"
done

# ---- the verdict of the job
n_fail="$(grep -c ' FAIL$' "$logs/verdicts")"
n_error="$(grep -c ' error$' "$logs/verdicts")"
if [ "$n_error" != 0 ]; then
  status=2
  line="scan error: the job fails"
elif [ "$n_fail" != 0 ] && [ "$mode" = strict ]; then
  status=1
  line="scan FAIL: the job fails"
elif [ "$n_fail" != 0 ]; then
  status=0
  line="scan FAIL: not a job failure (stand-ins: R7's lists are missing)"
else
  status=0
  line="scan pass"
  if [ "$mode" = standin ]; then line="scan pass (stand-ins: R7's lists are missing)"; fi
fi
{ cat "$logs/verdicts"; echo "$line"; } > "$logs/scan-summary.txt"
cat "$logs/scan-summary.txt"
exit "$status"
