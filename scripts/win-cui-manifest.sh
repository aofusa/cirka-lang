#!/usr/bin/env bash
# The manifest lines of the cases of one CUI app, for the Windows test set
# (FEAT-0338 U1b-4, docs/design/22-games-2d.md section 10, item 1). Run by
# scripts/build-win-tests.sh after it has built the app as bin/NAME.exe; it
# builds nothing and runs nothing, so it can be tested on a fake directory.
#
#   scripts/win-cui-manifest.sh NAME CASES_DIR OUT
#
#   NAME       the executable's name (`solitaire_cui`): OUT/bin/NAME.exe
#   CASES_DIR  the app's tests/cases/ (the files of a case are described in
#              the header of tests/apps.rs)
#   OUT        the directory of build-win-tests.sh, with its manifest.tsv
#
# For each case (a file `<case>.args`) it appends one line to
# OUT/manifest.tsv (name `NAME-<case>`, tab separated as the manifest says:
# name, executable, expected stdout file, exit code, stdin file, arguments)
# and writes the files that line names:
#   OUT/expected/NAME-<case>.stdout  a copy of `<case>.stdout`; the file of
#       a case that has none is empty: the apps harness reads a missing
#       `.stdout` as "the output is empty" (check_expect_with), and
#       win-run-tests.ps1 always reads the expected-output file
#   OUT/stdin/NAME-<case>.stdin      a copy of `<case>.stdin`, if there is one
# The exit code is the number in `<case>.exitcode`, else 0. The arguments are
# the lines of `<case>.args`, one each, joined with spaces. win-run-tests.ps1
# splits the column at spaces and does not quote, so an argument that is
# empty, holds a space or another white space, a quote, or is `-` (the
# column's "none") cannot be written: the case fails the script (after the
# others are done), it is not left out. No case has such an argument today.
#
# The script is run twice for an app: for NAME `<game>_cui` (the release
# runtime) and for `<game>_cui-debug` (the debug runtime, the one with the
# leak check, as the apps harness runs its cases), into the same manifest.
# The names `<game>_cui-<case>` and `<game>_cui-debug-<case>` cannot be the
# same, so a case name that starts with `debug-` is refused (it could collide
# with the debug run of another case).
#
#   scripts/win-cui-manifest.sh --check NAME CASES_DIR OUT
#
# The second form changes nothing: after both runs for NAME `<game>_cui` it
# checks the manifest as a whole. Each case must be there once for `NAME` and
# once for `NAME-debug`, as a line or a `# skipped` line, each name matched
# exactly (the prefix `NAME-` alone also matches the debug names), and
# nothing else of that set may be there (a name twice): the sum of the lines
# and the skipped lines is twice the number of `<case>.args` files. A
# mismatch fails.
#
# Windows compares only the standard output and the exit code. A case that
# has a `<case>.stderr` is still run, but its standard error is not compared
# by the runner (the parent compares it from results/).
#
# A case that cannot run the same way on Windows is not in the manifest. In
# its place the manifest has a comment line `# skipped NAME-<case>: <reason>`
# (and the log says it): `<case>.environ` (the runner gives no per-case
# variables), `<case>.setup/` and `<case>.files/` (the runner's work
# directory is empty and its files are not checked), `requires:` and
# `signal: ok` in `<case>.opts`, and a `${...}` placeholder in the arguments
# or the expected output (the apps harness expands and collapses paths).
# `timeout:` and `memcheck:` in `.opts` do not make a case differ: `timeout:`
# above the runner's 60 s is noted in the log (the case is kept; measured in
# CI's full run 52280359725, the longest valgrind run of a CUI case is 4.4 s and
# every debug run takes 0.0 to 0.1 s, `dungeon/starve` 0.0 s and 1.9 s). Any other
# `.opts` key fails the script, as the apps harness refuses it.
#
# At the end the script counts again, from the manifest it wrote: the lines
# of the app plus its `# skipped` lines must equal the number of
# `<case>.args` files; the number is never written here.
set -euo pipefail

if [ "${1:-}" = --check ]; then
    name=${2:?usage: scripts/win-cui-manifest.sh --check NAME CASES_DIR OUT}
    cases=${3:?usage: scripts/win-cui-manifest.sh --check NAME CASES_DIR OUT}
    out=${4:?usage: scripts/win-cui-manifest.sh --check NAME CASES_DIR OUT}
    names=$(mktemp)
    trap 'rm -f "$names"' EXIT
    n=0
    while IFS= read -r argsfile; do
        c=$(basename "$argsfile" .args)
        printf '%s\n%s\n' "$name-$c" "$name-debug-$c" >>"$names"
        n=$((n + 1))
    done < <(find "$cases" -maxdepth 1 -type f -name '*.args' | LC_ALL=C sort)
    want=$((2 * n))
    # `ok` is the number of expected names that are there exactly once, `all`
    # the number of entries (lines and skipped lines) with an expected name.
    read -r ok all < <(awk -F'\t' '
        NR == FNR { want[$0] = 1; next }
        NF == 6 && ($1 in want) { seen[$1]++; next }
        /^# skipped / {
            t = $0
            sub(/^# skipped /, "", t)
            sub(/: .*/, "", t)
            if (t in want) seen[t]++
        }
        END {
            for (k in want) if (seen[k] == 1) ok++
            for (k in seen) all += seen[k]
            print ok + 0, all + 0
        }' "$names" "$out/manifest.tsv")
    echo "win-cui-manifest: $name: $n cases, 2 runtimes: $ok of the $want names once, $all entries" >&2
    if [ "$ok" != "$want" ] || [ "$all" != "$want" ]; then
        echo "win-cui-manifest: $name: the manifest lines, the debug lines and the skipped lines do not add up to twice the $n cases" >&2
        exit 1
    fi
    exit 0
fi

name=${1:?usage: scripts/win-cui-manifest.sh NAME CASES_DIR OUT}
cases=${2:?usage: scripts/win-cui-manifest.sh NAME CASES_DIR OUT}
out=${3:?usage: scripts/win-cui-manifest.sh NAME CASES_DIR OUT}
manifest="$out/manifest.tsv"
runner_limit=60
[ -d "$cases" ] || {
    echo "win-cui-manifest: no $cases" >&2
    exit 1
}
[ -f "$manifest" ] || {
    echo "win-cui-manifest: no $manifest" >&2
    exit 1
}
mkdir -p "$out/expected" "$out/stdin"

failed=()
kept=0
skipped=0
total=0

skip() { # CASE REASON
    echo "win-cui-manifest: skipped $name-$1: $2" >&2
    printf '# skipped %s-%s: %s\n' "$name" "$1" "$2" >>"$manifest"
    skipped=$((skipped + 1))
}

# Prints the reason a case is left out, or nothing; fails (return 2, with
# the message on stderr) on an `.opts` that the apps harness refuses.
opts_verdict() { # CASE
    local file="$cases/$1.opts" line key val
    [ -f "$file" ] || return 0
    while IFS= read -r line || [ -n "$line" ]; do
        line=$(printf '%s' "$line" | sed 's/^[[:space:]]*//; s/[[:space:]]*$//')
        case "$line" in '' | '#'*) continue ;; esac
        case "$line" in
        *:*) ;;
        *)
            echo "win-cui-manifest: $1.opts: \`$line\` is not \`key: value\`" >&2
            return 2
            ;;
        esac
        key=$(printf '%s' "${line%%:*}" | sed 's/[[:space:]]*$//')
        val=$(printf '%s' "${line#*:}" | sed 's/^[[:space:]]*//')
        case "$key" in
        timeout)
            case "$val" in '' | *[!0-9]* | 0)
                echo "win-cui-manifest: $1.opts: timeout \`$val\` is not a number of seconds" >&2
                return 2
                ;;
            esac
            if [ "$val" -gt "$runner_limit" ]; then
                echo "win-cui-manifest: note: $name-$1 has timeout: $val s on Linux; the runner's limit is $runner_limit s" >&2
            fi
            ;;
        memcheck) ;;
        signal)
            echo "\`signal: $val\` (a crash's exit code differs on Windows)"
            return 0
            ;;
        requires)
            echo "\`requires: $val\`"
            return 0
            ;;
        *)
            echo "win-cui-manifest: $1.opts: unknown option \`$key\`" >&2
            return 2
            ;;
        esac
    done <"$file"
}

while IFS= read -r argsfile; do
    cname=$(basename "$argsfile" .args)
    [ -n "$cname" ] || continue
    total=$((total + 1))
    test_name="$name-$cname"
    case "$test_name" in *[!A-Za-z0-9_.-]*)
        echo "win-cui-manifest: $test_name is not a name win-run-tests.ps1 takes (letters, digits, _ . -)" >&2
        failed+=("$test_name")
        continue
        ;;
    esac
    base="$cases/$cname"
    case "$cname" in debug-*)
        echo "win-cui-manifest: $test_name: a case name must not start with \`debug-\` (it could collide with the debug run of a case)" >&2
        failed+=("$test_name")
        continue
        ;;
    esac

    # What the Windows runner cannot do.
    reason=""
    if [ -e "$base.environ" ]; then
        reason="has an .environ (the runner gives no per-case variables)"
    elif [ -e "$base.setup" ]; then
        reason="has a .setup/ (the runner's work directory starts empty)"
    elif [ -e "$base.files" ]; then
        reason="has a .files/ (the runner does not check files)"
    elif grep -qF '${' "$argsfile" || { [ -f "$base.stdout" ] && grep -qF '${' "$base.stdout"; }; then
        reason='has a ${...} placeholder in its arguments or output (paths of the apps harness)'
    else
        rc=0
        reason=$(opts_verdict "$cname") || rc=$?
        if [ "$rc" -ne 0 ]; then
            failed+=("$test_name")
            continue
        fi
    fi
    if [ -n "$reason" ]; then
        skip "$cname" "$reason"
        continue
    fi

    # The arguments: one per line (an empty file: none, as the harness reads it).
    mapfile -t argv <"$argsfile"
    joined=-
    bad=""
    for a in ${argv[@]+"${argv[@]}"}; do
        case "$a" in '' | *[[:space:]]* | *\"* | *\'* | -)
            bad="[$a]"
            break
            ;;
        esac
    done
    if [ -z "$bad" ] && [ "${#argv[@]}" -gt 0 ]; then
        joined=$(IFS=' '; printf '%s' "${argv[*]}")
    fi
    if [ -n "$bad" ]; then
        echo "win-cui-manifest: $test_name: the argument $bad cannot be written in the manifest (empty, a white space, a quote, or \`-\`)" >&2
        failed+=("$test_name")
        continue
    fi

    # The exit code.
    code=0
    if [ -f "$base.exitcode" ]; then
        code=$(tr -d '[:space:]' <"$base.exitcode")
        case "$code" in '' | -* | *[!0-9-]*)
            echo "win-cui-manifest: $test_name: $cname.exitcode holds \`$code\`, not an exit code" >&2
            failed+=("$test_name")
            continue
            ;;
        esac
    fi

    # The expected output (empty for a case without .stdout) and the input.
    if [ -f "$base.stdout" ]; then
        cp "$base.stdout" "$out/expected/$test_name.stdout"
    else
        : >"$out/expected/$test_name.stdout"
    fi
    stdin=-
    if [ -f "$base.stdin" ]; then
        cp "$base.stdin" "$out/stdin/$test_name.stdin"
        stdin="stdin/$test_name.stdin"
    fi
    printf '%s\t%s\t%s\t%s\t%s\t%s\n' "$test_name" "bin/$name.exe" "expected/$test_name.stdout" \
        "$code" "$stdin" "$joined" >>"$manifest"
    kept=$((kept + 1))
done < <(find "$cases" -maxdepth 1 -type f -name '*.args' | LC_ALL=C sort)

# The count again, from the manifest: each case of the app is there, as a line
# (its name in the first column, and no other app's) or as a `# skipped` line.
lines=0
skips=0
while IFS= read -r argsfile; do
    t="$name-$(basename "$argsfile" .args)"
    if awk -F'\t' -v n="$t" '$1 == n && NF == 6 { found = 1 } END { exit !found }' "$manifest"; then
        lines=$((lines + 1))
    elif awk -v n="# skipped $t: " 'index($0, n) == 1 { found = 1 } END { exit !found }' "$manifest"; then
        skips=$((skips + 1))
    fi
done < <(find "$cases" -maxdepth 1 -type f -name '*.args' | LC_ALL=C sort)
cases_n=$(find "$cases" -maxdepth 1 -type f -name '*.args' | wc -l)
echo "win-cui-manifest: $name: $cases_n cases: $lines in the manifest, $skips skipped" >&2
if [ "$((lines + skips + ${#failed[@]}))" != "$cases_n" ] || [ "$total" != "$cases_n" ]; then
    echo "win-cui-manifest: $name: the manifest lines ($lines) and the skipped ones ($skips) do not add up to the $cases_n cases" >&2
    exit 1
fi
if [ "${#failed[@]}" -gt 0 ]; then
    echo "win-cui-manifest: failed: ${failed[*]}" >&2
    exit 1
fi
