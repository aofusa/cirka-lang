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
# above the runner's 60 s is noted in the log (the case is kept). Any other
# `.opts` key fails the script, as the apps harness refuses it.
#
# At the end the script counts again, from the manifest it wrote: the lines
# of the app plus its `# skipped` lines must equal the number of
# `<case>.args` files; the number is never written here.
set -euo pipefail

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

# The count again, from the manifest: the cases of the app are all there.
lines=$(awk -F'\t' -v p="$name-" 'substr($1, 1, length(p)) == p && NF == 6' "$manifest" | wc -l)
skips=$(grep -c "^# skipped $name-" "$manifest" || true)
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
