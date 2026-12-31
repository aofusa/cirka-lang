#!/bin/sh
# Runs the programs of a list on a Mac with the toolchain that was
# cross-built in Docker (FEAT-0053, ADR-286, docs/design/15-gpu-and-remote.md
# §3.2.5). CI does not run it; the main session runs it on the Mac through
# `scripts/remote.sh mac run`.
#
#   sh scripts/mac-run-tests.sh WORK ARTIFACT LIST [FILTER]
#
#   WORK      the work directory, under the repository's `_remote/` (made
#             if it is missing; its results/, runs/, bin/, build/ and tmp/
#             are replaced). Nothing is written outside it, the ARTIFACT
#             directory (only `chmod u+x` on its `cirka`) and the checkout
#   ARTIFACT  the unpacked artifact `cross-macos` (`scripts/build-cross.sh
#             macos --runtime`): `cirka`, `achc` and
#             `rt/<triple>/libcirka_rt.a` with `rt/<triple>/debug/...`
#   LIST      tests/cirkalang/macos-smoke.txt, a file of the checkout
#   FILTER    only the entries that contain this text (optional)
#
# The Mac needs Apple's clang (the Command Line Tools) and perl (the time
# limit). It builds nothing of Rust: each program is built with the
# universal2 `cirka`, with CIRKA_RUNTIME_DIR=ARTIFACT/rt/<triple> and
# CIRKA_CLANG=clang (Apple's; set CIRKA_CLANG first to name another),
# CIRKA_LIB_DIR=<checkout>/lib/cirkalang, for the target of this Mac
# (`uname -m`: arm64 is aarch64-apple-darwin, x86_64 is x86_64-apple-darwin),
# once with the release and once with the debug runtime
# (`<name>` and `<name>-debug`, `v001/fib` is `v001_fib`).
#
# For each build, as the run harness (tests/cirkalang.rs, cirkalang_run)
# compiles and runs a program:
# - the program's `-- syntax:` header is `--syntax=<value>`; a program with
#   `-- requires:` or `-- runtime-env:` or a `.c` helper beside it is a
#   failure (the runner does not support them);
# - it runs in <WORK>/runs/<name> with the standard input of `<name>.stdin`
#   (else none), no arguments, CIRKA_LEAK_CHECK=1 and CIRKA_STATS=1, TMPDIR
#   in <WORK>/tmp, and a time limit of 60 s (build: 600 s);
# - it passes when its standard output is, byte for byte, `<name>.macos.stdout`
#   (else `<name>.stdout`; none: empty) and its exit code is that of
#   `<name>.macos.exitcode` (else `<name>.exitcode`, else 0), and, when that
#   code is 0, its standard error has no leak report ("objects leaked",
#   "cirka debug runtime", "leak check skipped", "caf_held mismatch"). That is the run harness's
#   rule without the interpreter: `panic` and `exit` end the process
#   without unwinding, so what is alive then is not a leak (05-runtime.md
#   §6.1), though the runtime still reports it.
# A build that the code generator refuses for this target ("a limit of the
# code generator", `check_target`) is a skip with the reason. Any other
# build error is a failure, and so is a program that ends with "... is not
# supported on macOS yet".
#
# Writes <WORK>/results/<name>.build.out, .build.err, .stdout, .stderr and
# .exit, and <WORK>/results/summary.tsv (name, exit code, pass|fail|skip,
# reason). The files of a passing program are removed from bin/, build/ and
# runs/. The last line is `mac-run-tests: N run: P passed, F failed, S
# skipped (results in DIR)`; the exit status is 1 when something failed,
# 2 for a wrong use or a missing tool, else 0.
#
# Written for macOS's /bin/sh (bash 3.2 in POSIX mode): no arrays, no
# here-documents, no `local`, no GNU options of date, stat, sed or timeout.

LC_ALL=C
export LC_ALL
NO_COLOR=1
export NO_COLOR

usage() {
    echo "usage: sh scripts/mac-run-tests.sh WORK ARTIFACT LIST [FILTER]" >&2
}

die() {
    echo "mac-run-tests: $*" >&2
    exit 2
}

[ "$#" -ge 3 ] && [ "$#" -le 4 ] || {
    usage
    exit 2
}
work_arg=$1
art_arg=$2
list_arg=$3
filter=${4-}

[ "$(uname -s)" = Darwin ] || die "this runs on macOS only"
case $(uname -m) in
    arm64 | aarch64) triple=aarch64-apple-darwin ;;
    x86_64) triple=x86_64-apple-darwin ;;
    *) die "unknown machine: $(uname -m)" ;;
esac

case $0 in
    */*) script_dir=${0%/*} ;;
    *) script_dir=. ;;
esac
root=$(cd "$script_dir/.." && pwd -P) || die "cannot find the checkout"
cwd=$(pwd -P)

# The work directory: lexically inside <checkout>/_remote/, below it. A
# leading `./` and a trailing `/` are taken off.
while :; do
    case $work_arg in
        ./?*) work_arg=${work_arg#./} ;;
        ?*/) work_arg=${work_arg%/} ;;
        *) break ;;
    esac
done
case $work_arg in
    /*) work=$work_arg ;;
    *) work=$cwd/$work_arg ;;
esac
case $work in
    *..* | *//* | */) die "the work directory has '..', '//' or a trailing '/': $work_arg" ;;
esac
case $work in
    "$root"/_remote/?*) ;;
    *) die "the work directory must be a directory under $root/_remote/" ;;
esac
mkdir -p "$work" || die "cannot make the work directory"
work=$(cd "$work" && pwd -P) || die "cannot enter the work directory"
case $work in
    "$root"/_remote/?*) ;;
    *) die "the work directory resolves outside $root/_remote/" ;;
esac

# From here on, every temporary file is inside the work directory.
rm -rf "${work:?}/results" "${work:?}/runs" "${work:?}/bin" "${work:?}/build" "${work:?}/tmp"
mkdir -p "$work/results" "$work/runs" "$work/bin" "$work/build" "$work/tmp" ||
    die "cannot make the directories of the work directory"
TMPDIR=$work/tmp
export TMPDIR

art=$(cd "$art_arg" 2>/dev/null && pwd -P) || die "no artifact directory: $art_arg"
cirka=$art/cirka
rt=$art/rt/$triple
[ -f "$cirka" ] || die "no $cirka (the artifact cross-macos, unpacked)"
[ -x "$cirka" ] || chmod u+x "$cirka" || die "cannot make $cirka executable"
[ -f "$rt/libcirka_rt.a" ] || die "no $rt/libcirka_rt.a (build-cross.sh macos --runtime)"
[ -f "$rt/debug/libcirka_rt.a" ] || die "no $rt/debug/libcirka_rt.a (build-cross.sh macos --runtime)"

# The list: a file of the checkout.
list_dir=$(cd "$(dirname "$list_arg")" 2>/dev/null && pwd -P) || die "no list: $list_arg"
list=$list_dir/$(basename "$list_arg")
case $list in
    "$root"/*) ;;
    *) die "the list must be a file of the checkout $root" ;;
esac
[ -f "$list" ] || die "no list: $list_arg"

command -v perl >/dev/null 2>&1 || die "perl is needed for the time limit"
: "${CIRKA_CLANG:=clang}"
command -v "$CIRKA_CLANG" >/dev/null 2>&1 || die "no $CIRKA_CLANG (install the Command Line Tools)"
unset CIRKA_TARGET
CIRKA_RUNTIME_DIR=$rt
CIRKA_LIB_DIR=$root/lib/cirkalang
export CIRKA_CLANG CIRKA_RUNTIME_DIR CIRKA_LIB_DIR

echo "mac-run-tests: target $triple"
echo "mac-run-tests: work $work"
echo "mac-run-tests: artifact $art"
"$cirka" --version </dev/null || die "$cirka does not run"
"$CIRKA_CLANG" --version </dev/null 2>&1 | sed -n '1p'

cr=$(printf '\r')
passed=0
failed=0
skipped=0
summary=$work/results/summary.tsv
printf 'name\texit\tresult\treason\n' >"$summary"

# trim TEXT: leading and trailing blanks off, in $trimmed.
trim() {
    trimmed=$1
    trimmed=${trimmed#"${trimmed%%[![:space:]]*}"}
    trimmed=${trimmed%"${trimmed##*[![:space:]]}"}
}

# header_value KEY FILE: the value of the line `-- KEY: value` among the
# leading comment lines of FILE (the run harness's header), in $header_val.
header_value() {
    hv_key=$1
    header_val=
    while IFS= read -r hv_line || [ -n "$hv_line" ]; do
        hv_line=${hv_line%"$cr"}
        trim "$hv_line"
        hv_line=$trimmed
        case $hv_line in
            "") continue ;;
            "{-#"*"#-}") continue ;;
            "--"*) hv_body=${hv_line#--} ;;
            *) break ;;
        esac
        trim "$hv_body"
        hv_body=$trimmed
        case $hv_body in
            "$hv_key":*)
                trim "${hv_body#"$hv_key":}"
                header_val=$trimmed
                break
                ;;
        esac
    done <"$2"
}

# with_timeout SECONDS COMMAND ARGS...: runs the command (exec'd, without a
# shell) in a process group of its own, under a watchdog that kills the
# group with SIGKILL (which no program can block) after the time and ends
# with status 142: the compiler and the linker that `cirka build` starts
# go too. Else the status of the command, or 128 plus its signal, as sh
# reports them. A HUP, INT or TERM of the watchdog (a session that drops)
# kills the group as well; only a SIGKILL of perl leaves the command.
with_timeout() {
    wt_secs=$1
    shift
    perl -e 'my $t = shift;
my $pid = fork;
defined $pid or die "fork: $!";
if (!$pid) { setpgrp(0, 0); exec { $ARGV[0] } @ARGV; print STDERR "exec: $!\n"; exit 127 }
sub stop { kill -9, $pid; kill 9, $pid; waitpid $pid, 0; exit $_[0] }
$SIG{ALRM} = sub { stop(142) };
$SIG{HUP} = sub { stop(129) };
$SIG{INT} = sub { stop(130) };
$SIG{TERM} = sub { stop(143) };
alarm $t;
waitpid $pid, 0;
my $s = $?;
exit($s & 127 ? 128 + ($s & 127) : $s >> 8);' "$wt_secs" "$@"
}

# record NAME EXIT RESULT REASON: one line of the summary and of the output.
record() {
    rc_reason=$(printf '%s' "$4" | tr '\t\r\n' '   ' | cut -c1-300)
    printf '%s\t%s\t%s\t%s\n' "$1" "$2" "$3" "$rc_reason" >>"$summary"
    case $3 in
        pass) passed=$((passed + 1)) ;;
        fail) failed=$((failed + 1)) ;;
        *) skipped=$((skipped + 1)) ;;
    esac
    if [ -n "$rc_reason" ]; then
        printf '%-5s %s (%s): %s\n' "$3" "$1" "$2" "$rc_reason"
    else
        printf '%-5s %s (%s)\n' "$3" "$1" "$2"
    fi
}

# first_error FILE: the first error line of a diagnostic output, in $first.
first_error() {
    first=$(grep -E -m 1 '^(error|Error|cirka|clang|ld)' "$1" 2>/dev/null | cut -c1-200)
    [ -n "$first" ] || first=$(sed -n '1p' "$1" 2>/dev/null | cut -c1-200)
}

# exit_note CODE: " (timed out)" for 142 (the watchdog's), " (signal N)" for
# another code above 128.
exit_note() {
    note=
    if [ "$1" = 142 ]; then
        note=" (timed out)"
    elif [ "$1" -gt 128 ] 2>/dev/null; then
        note=" (signal $(($1 - 128)))"
    fi
}

# run_program ENTRY RUNTIME: builds and runs one program with the runtime.
run_program() {
    rp_entry=$1
    rp_rt=$2
    rp_name=$(printf '%s' "$rp_entry" | tr '/' '_')
    rp_exe=$rp_name
    [ "$rp_rt" = release ] || rp_exe=$rp_name-$rp_rt
    rp_base=$root/tests/cirkalang/run/$rp_entry
    rp_src=$rp_base.cirka
    rp_res=$work/results/$rp_exe
    rp_bin=$work/bin/$rp_exe

    if [ ! -f "$rp_src" ]; then
        record "$rp_exe" none fail "the list names $rp_entry, but $rp_src does not exist"
        return
    fi
    header_value requires "$rp_src"
    rp_requires=$header_val
    header_value runtime-env "$rp_src"
    rp_env=$header_val
    if [ -n "$rp_requires" ] || [ -n "$rp_env" ] || [ -f "$rp_base.c" ]; then
        record "$rp_exe" none fail "the program has a -- requires: or -- runtime-env: header or a C helper, which this runner does not handle"
        return
    fi
    header_value syntax "$rp_src"
    rp_syntax=$header_val

    if [ -f "$rp_base.macos.stdout" ]; then
        rp_want_out=$rp_base.macos.stdout
    elif [ -f "$rp_base.stdout" ]; then
        rp_want_out=$rp_base.stdout
    else
        rp_want_out=/dev/null
    fi
    rp_want_code=0
    if [ -f "$rp_base.macos.exitcode" ]; then
        rp_want_code=$(tr -d '[:space:]' <"$rp_base.macos.exitcode")
    elif [ -f "$rp_base.exitcode" ]; then
        rp_want_code=$(tr -d '[:space:]' <"$rp_base.exitcode")
    fi
    case $rp_want_code in
        "" | *[!0-9]*)
            record "$rp_exe" none fail "bad exit code file for $rp_entry: $rp_want_code"
            return
            ;;
    esac
    rp_stdin=/dev/null
    [ ! -f "$rp_base.stdin" ] || rp_stdin=$rp_base.stdin

    # Build.
    set -- build "--runtime=$rp_rt" "--build-dir=$work/build/$rp_exe" -o "$rp_bin"
    if [ -n "$rp_syntax" ]; then
        set -- "$@" "--syntax=$rp_syntax"
    fi
    set -- "$@" "$rp_src"
    (cd "$work" && with_timeout 600 "$cirka" "$@") </dev/null >"$rp_res.build.out" 2>"$rp_res.build.err"
    rp_bcode=$?
    if [ "$rp_bcode" != 0 ]; then
        if grep -q 'a limit of the code generator' "$rp_res.build.err"; then
            first_error "$rp_res.build.err"
            record "$rp_exe" build skip "$first"
        else
            first_error "$rp_res.build.err"
            exit_note "$rp_bcode"
            record "$rp_exe" build fail "build failed with exit code $rp_bcode$note: $first"
        fi
        return
    fi
    if [ ! -x "$rp_bin" ]; then
        record "$rp_exe" build fail "the build made no executable"
        return
    fi

    # Run.
    rp_dir=$work/runs/$rp_exe
    mkdir -p "$rp_dir"
    (cd "$rp_dir" && with_timeout 60 env CIRKA_LEAK_CHECK=1 CIRKA_STATS=1 "$rp_bin") \
        <"$rp_stdin" >"$rp_res.stdout" 2>"$rp_res.stderr"
    rp_code=$?
    printf '%s\n' "$rp_code" >"$rp_res.exit"

    rp_result=pass
    rp_reason=
    if ! cmp -s "$rp_res.stdout" "$rp_want_out"; then
        rp_result=fail
        rp_reason="stdout differs from ${rp_want_out#"$root"/}"
    fi
    if [ "$rp_code" != "$rp_want_code" ]; then
        rp_result=fail
        exit_note "$rp_code"
        rp_reason="${rp_reason:+$rp_reason; }exit code $rp_code$note (expected $rp_want_code)"
    fi
    # Leaks count only for a run that should end with 0 (the header: the
    # harness's rule; v001/panic, v001/exit and v002/array_bounds end
    # otherwise, by design).
    if [ "$rp_want_code" = 0 ] &&
        grep -E -q 'objects leaked|cirka debug runtime|leak check skipped|caf_held mismatch' "$rp_res.stderr"; then
        rp_result=fail
        rp_leak=$(grep -E -m 1 'objects leaked|cirka debug runtime|leak check skipped|caf_held mismatch' "$rp_res.stderr" | cut -c1-120)
        rp_reason="${rp_reason:+$rp_reason; }runtime report: $rp_leak"
    fi
    if grep -q 'is not supported on macOS yet' "$rp_res.stderr"; then
        rp_result=fail
        rp_uns=$(grep -m 1 'is not supported on macOS yet' "$rp_res.stderr" | cut -c1-120)
        rp_reason="${rp_reason:+$rp_reason; }unsupported: $rp_uns"
    fi
    record "$rp_exe" "$rp_code" "$rp_result" "$rp_reason"
    if [ "$rp_result" = pass ]; then
        rm -rf "${work:?}/bin/$rp_exe" "${work:?}/build/$rp_exe" "${work:?}/runs/$rp_exe"
    fi
}

start=$(date +%s)
while IFS= read -r line || [ -n "$line" ]; do
    line=${line%"$cr"}
    line=${line%%#*}
    trim "$line"
    entry=$trimmed
    [ -n "$entry" ] || continue
    # The filter comes first: a run of a few programs reports only them.
    if [ -n "$filter" ]; then
        case $entry in
            *"$filter"*) ;;
            *) continue ;;
        esac
    fi
    # An entry is a path under tests/cirkalang/run, without `.cirka`: no
    # space, quote or other character that the commands could not take as
    # one word.
    case $entry in
        *[!A-Za-z0-9_/.-]* | /* | *..* | */)
            record "$entry" none fail "bad entry in the list (only letters, digits, _ - . and / are allowed)"
            continue
            ;;
    esac
    run_program "$entry" release
    run_program "$entry" debug
done <"$list"
end=$(date +%s)

total=$((passed + failed + skipped))
echo "mac-run-tests: $total run: $passed passed, $failed failed, $skipped skipped (results in $work/results, $((end - start)) s)"
if [ "$total" = 0 ]; then
    echo "mac-run-tests: nothing ran (an empty list or a filter that matches nothing)" >&2
    exit 2
fi
[ "$failed" = 0 ] || exit 1
exit 0
