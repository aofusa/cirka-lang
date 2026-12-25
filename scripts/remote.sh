#!/usr/bin/env bash
# Remote checks on a macOS / Windows host (FEAT-0052, docs/design/15-gpu-and-remote.md §3.3).
#
#   scripts/remote.sh [--dry-run] <mac|win> check          tools and free space (changes nothing)
#   scripts/remote.sh [--dry-run] <mac|win> sync           copy the git-tracked files into WORKDIR,
#                                                          remove those of the previous sync that are gone
#   scripts/remote.sh [--dry-run] <mac|win> build [args]   `cargo build` (default `--workspace`) in WORKDIR
#   scripts/remote.sh [--dry-run] <mac|win> run <cmd...>   run a command in WORKDIR, log to _remote/
#   scripts/remote.sh [--dry-run] <mac|win> fetch          copy _remote/ (not in/ rustup/ cargo/ tmp/) to docs/artifacts/remote/<side>/
#   scripts/remote.sh [--dry-run] <mac|win> put <file...>  copy local files into WORKDIR's _remote/in/
#
# Run it on the host (where the ssh configuration and keys are), not in the
# container. The connection and the directory come only from the variables
# CIRKA_REMOTE_{MAC,WIN}_{HOST,WORKDIR} (.env, read through scripts/env.sh;
# the values already in the environment win). When one of the two is empty
# the side is skipped (exit 0). No error message prints a value.
#
# WORKDIR is `~/<path>` (or `<path>`): a directory relative to the remote home,
# where ssh and scp start. `~` is never expanded locally. Nothing outside it is
# changed. The removals are: the fixed names `cirka-sync.tar` (Windows sync)
# and `cirka-fetch.tar` (Windows fetch) in its root; files under _remote/ that
# this script wrote (the download of rustup-init, the lists of sync); and the
# files that the previous sync copied and this one does not (the list in
# _remote/synced.lst; each path is checked first, files only, never a
# directory). Toolchains and cargo caches stay inside it too: `build` and `run`
# set RUSTUP_HOME and CARGO_HOME to _remote/rustup and _remote/cargo, TMPDIR
# (Windows: TEMP and TMP) to _remote/tmp, drop every `.cargo/bin` (the owner's
# rustup and its proxies) from PATH and put the pinned toolchain's own bin
# directory and _remote/cargo/bin first, and set RUSTUP_AUTO_INSTALL=0. When
# that toolchain's cargo is missing, they install it with a private rustup:
# rustup-init for the host, downloaded from static.rust-lang.org into _remote/,
# checked against its published SHA-256 and copied to _remote/cargo/bin/rustup
# (its installer is not run; the first time: several hundred MB). No command
# names the owner's rustup. Programs that `run` starts can still write anywhere
# the host lets them (/tmp included): do not run tests that write outside the
# work directory on the hosts. The default shell of the Windows OpenSSH server may be
# cmd.exe or PowerShell (`check` prints the registry value; empty means
# cmd.exe): every Windows line is `cmd /d /v:off /c "<line>"` (no AutoRun of
# the registry, no delayed expansion) and is built to mean the same under both,
# so arguments are limited to letters, digits and `. _ / : = , + @ \ -`. What
# needs quotes there is in two batch files that sync writes to _remote/
# (cirka-sync.cmd, cirka-toolchain.cmd; both turn delayed expansion off). Every
# macOS script that enters the work directory first points TMPDIR at
# _remote/tmp, because the remote /bin/sh (bash 3.2) writes each here-document
# to a file there; `check` has no here-document and creates nothing. cmd.exe's own
# messages arrive in the code page of the host; they are passed through
# unchanged. Windows `build` and `run` print their log only when the command
# ends. Test overrides (never needed otherwise):
#   CIRKA_ENV_FILE=<file>   read this file instead of .env
#   CIRKA_REMOTE_STAMP=<s>  the time stamp in the names of the logs
#
# Exit status: 0 done or skipped, 1 a check or a failed step of this script
# (the guards, a failed `fetch`), 2 wrong usage. The status of a failed ssh
# (255: no connection), rsync or scp in the other commands, and of the remote
# command of `run` and `build` (Windows: only 0 or 1), is passed through.

set -euo pipefail

# Makes the character ranges below ASCII. (When the caller had exported
# LC_ALL, the new value is exported too, which is harmless.)
LC_ALL=C

RR_LOG_DIR=_remote
RR_IN_DIR=_remote/in
RR_TAR=cirka-sync.tar
RR_FETCH_TAR=cirka-fetch.tar
RR_SSH_OPTS=(-o BatchMode=yes -o ConnectTimeout=15 -o ServerAliveInterval=30)
RR_RSH="ssh -o BatchMode=yes -o ConnectTimeout=15 -o ServerAliveInterval=30"
# The PATH of a non-interactive session lacks the usual tool directories, and the owner's shell
# startup files may have put ~/.cargo/bin (the owner's rustup and its proxies) in it. Every entry
# that ends in .cargo/bin is dropped (BUG-0176, BUG-0177). Homebrew's directories are appended,
# after the system ones, for the tools that only Homebrew provides (an LLVM's clang for the run
# tests of the macOS port, the Vulkan SDK's tools); build and run put the private Rust
# directories before all of them, so a Homebrew cargo never shadows them.
RR_MAC_PRELUDE='P=; OIFS=$IFS; IFS=:; set -f
for d in $PATH; do case "$d" in "" | */.cargo/bin | */.cargo/bin/) ;; *) P="${P:+$P:}$d" ;; esac; done
set +f; IFS=$OIFS
PATH="${P:+$P:}/opt/homebrew/bin:/usr/local/bin"; export PATH'
# The same for Windows, in one cmd.exe expansion (no quotes, no `!`): every PATH entry that has
# `\.cargo\bin` (case-insensitive; rustup-init adds %USERPROFILE%\.cargo\bin to the user's PATH)
# is pointed at a subdirectory that does not exist, so nothing is found there.
RR_WIN_PATH='%PATH:\.cargo\bin=\.cargo\bin\cirka-remote-unused%'
# check runs in the home directory, where no toolchain file applies: it must never install one.
RR_WIN_CHECK_PRELUDE="set RUSTUP_AUTO_INSTALL=0&& set PATH=$RR_WIN_PATH&& "
RR_MAC_CHECK_PRELUDE='RUSTUP_AUTO_INSTALL=0; export RUSTUP_AUTO_INSTALL'
# The first lines of every macOS script that enters the work directory, right after its `cd`.
# The remote /bin/sh of macOS is bash 3.2, which writes every here-document to a file under
# $TMPDIR (else /tmp); this keeps those files, and those of every program after them, inside the
# work directory (BUG-0177). No macOS script has a here-document before these lines, and `check`
# (which runs in the home directory and creates nothing) has none at all.
RR_MAC_TMP='mkdir -p _remote/tmp
TMPDIR="$PWD/_remote/tmp"; export TMPDIR'
# Every Windows line: cmd.exe without the AutoRun commands of the registry (/d) and with delayed
# expansion off (/v:off), whatever the registry says, so `!` and `^` mean nothing more.
RR_WIN_CMD='cmd /d /v:off /c'
RR_DRY=0
RR_TMP=""

# ---- guards (pure functions; tests/remote_script.rs) --------------------------------------------

# Trims blanks and one pair of surrounding quotes from a value of .env.
rr_clean() {
  local v="$1"
  v="${v//$'\r'/}"
  v="${v#"${v%%[![:space:]]*}"}"
  v="${v%"${v##*[![:space:]]}"}"
  case "$v" in
    \"*\") v="${v#\"}"; v="${v%\"}" ;;
    \'*\') v="${v#\'}"; v="${v%\'}" ;;
  esac
  printf '%s' "$v"
}

# Prints why a host is refused (never the value) and returns 1; returns 0 when it is fine.
rr_host_problem() {
  local v="$1"
  if [ -z "$v" ]; then echo "is empty"; return 1; fi
  case "$v" in
    -*) echo "starts with a dash"; return 1 ;;
    *[!A-Za-z0-9._@-]*) echo "has a character that is not allowed (letters, digits, . _ @ -)"; return 1 ;;
  esac
  return 0
}

# Prints why a work directory is refused (never the value) and returns 1; returns 0 when it is fine.
# Accepted: `~/<dir>[/<dir>...]` or `<dir>[/<dir>...]`, relative to the remote home. The
# directories use only letters, digits, `.`, `_` and `-`, and do not start with `-`; the first
# one does not start with `.` (no `~/.ssh`); none is `.` or `..`. Everything else (absolute
# paths, `~user`, spaces, quotes, `$`, backticks, `;`, `&`, `|`, `*`, newlines, backslashes,
# drive letters) is refused.
rr_workdir_problem() {
  local v="$1" rel comp first=1
  if [ -z "$v" ]; then echo "is empty"; return 1; fi
  case "$v" in
    '~' | '~/') echo "is the home directory itself"; return 1 ;;
    '~/'*) rel="${v:2}" ;;
    '~'*) echo "uses ~name, which is not supported (use ~/<dir>)"; return 1 ;;
    /*) echo "is an absolute path (only ~/<dir> under the home directory is accepted)"; return 1 ;;
    *) rel="$v" ;;
  esac
  while [ "${rel%/}" != "$rel" ]; do rel="${rel%/}"; done
  if [ -z "$rel" ]; then echo "is the home directory itself"; return 1; fi
  case "$rel" in
    *[!A-Za-z0-9._/-]*)
      echo "has a character that is not allowed (letters, digits, . _ - and / only)"
      return 1
      ;;
  esac
  local IFS=/
  # shellcheck disable=SC2086 # split on / on purpose; the characters are checked above
  for comp in $rel; do
    if [ -z "$comp" ]; then echo "has an empty path component"; return 1; fi
    if [ -z "${comp//./}" ]; then echo "has a . or .. component"; return 1; fi
    case "$comp" in -*) echo "has a component that starts with a dash"; return 1 ;; esac
    if [ "$first" = 1 ]; then
      case "$comp" in .*) echo "starts with a hidden directory of the home"; return 1 ;; esac
    fi
    first=0
  done
  return 0
}

# The work directory relative to the home (`~/a/b/` -> `a/b`). Only for a value that passed.
rr_workdir_rel() {
  local v="$1"
  case "$v" in '~/'*) v="${v:2}" ;; esac
  while [ "${v%/}" != "$v" ]; do v="${v%/}"; done
  printf '%s' "$v"
}

# A word for a POSIX shell: single quotes.
rr_sq() {
  local s="$1" q="'" esc="'\\''"
  printf "'%s'" "${s//$q/$esc}"
}

# A word for the Windows command line, or return 1. The line is `cmd /d /v:off /c "<line>"`, run by the
# SSH default shell, which is cmd.exe or PowerShell (PowerShell expands `$x` and `$(...)` inside
# the outer quotes, treats a backtick as an escape and ends the string at an inner quote; the
# outer cmd.exe flips its quote state at every quote, so `& | < > ( )` would act there). So an
# argument is passed only when it is made of letters, digits and `. _ / : = , + @ \ -`: no
# quote is ever added, and nothing is left for either shell to interpret.
rr_wq() {
  local s="$1"
  case "$s" in
    '' | *[!A-Za-z0-9_./:=,+@\\-]*) return 1 ;;
  esac
  printf '%s' "$s"
}

# Is this tracked path an environment file (`.env`, `.env.*` except the samples)?
rr_is_env_file() {
  local b="${1##*/}"
  case "$b" in
    .env.sample | .env.example) return 1 ;;
    .env | .env.*) return 0 ;;
  esac
  return 1
}

# Paths that are never sent (generated by builds and by the agents). Compared without regard to
# ASCII case, as the removal guard compares them: on a case-insensitive host `Target/x` is
# `target/x`, and `_REMOTE/synced.lst` is the sync state (BUG-0178).
rr_is_generated() {
  case "${1,,}" in
    target | target/* | _build | _build/* | docs/artifacts | docs/artifacts/* | _remote | _remote/*) return 0 ;;
  esac
  return 1
}

# stdin: a NUL-separated list of paths (git ls-files -z); stdout: the list without the generated
# paths. Returns 1, writing the list no further, when an environment file is in it.
rr_filter_list() {
  local f
  while IFS= read -r -d '' f; do
    if rr_is_env_file "$f"; then
      echo "remote.sh: refusing to sync: an environment file is tracked by git" >&2
      return 1
    fi
    if rr_is_generated "$f"; then continue; fi
    printf '%s\0' "$f"
  done
}

# stdin/stdout: the same list, without the paths that do not exist (deleted but not committed).
rr_existing_only() {
  local f
  while IFS= read -r -d '' f; do
    if [ -e "$f" ] || [ -L "$f" ]; then printf '%s\0' "$f"; fi
  done
}

# Prints why a path of the previous sync's list (_remote/synced.lst, read from the host) cannot be
# removed there, and returns 1; returns 0 when it can. $1 is the side (mac|win). A path is removed
# only when it is relative, has no empty, `.` or `..` component, no backslash and no control
# character, does not start with `-`, is not under _remote/, target/, _build/, .git/ or
# docs/artifacts/ (compared without case: the file systems of both hosts ignore it, so a tracked
# `Docs/Artifacts/x` is the same file as the generated `docs/artifacts/x`), and has
# no Windows device name as a component (CON, PRN, AUX, NUL, COM1-9, LPT1-9, with or without an
# extension, in any case: such a name means the device there). For Windows it also
# has none of `: * ? " < > |` (not names there) and none of `! % ^` (cmd.exe could expand them:
# `%` at parse time, `!` and `^` under delayed expansion, which the batch file turns off anyway),
# only ASCII, and no component that ends in a dot or a space. `&` and the parentheses are allowed:
# the batch file reads each path into a FOR variable, which cmd.exe expands after it has parsed
# the line, so they are plain characters there. A path that fails here is not removed: sync keeps
# it, reports it and leaves it in the new list (rr_sync_read_old).
rr_remove_path_problem() {
  local side="$1" p="$2" rest comp stem
  if [ -z "$p" ]; then echo "is empty"; return 1; fi
  case "$p" in
    /*) echo "is an absolute path"; return 1 ;;
    -*) echo "starts with a dash"; return 1 ;;
    *\\*) echo "has a backslash"; return 1 ;;
    *[[:cntrl:]]*) echo "has a control character"; return 1 ;;
  esac
  case "${p,,}/" in
    _remote/* | target/* | _build/* | .git/*)
      echo "is under _remote/, target/, _build/ or .git/"
      return 1
      ;;
  esac
  case "${p,,}/" in
    docs/artifacts/*) echo "is under docs/artifacts/"; return 1 ;;
  esac
  if [ "$side" = win ]; then
    case "$p" in
      *[*?:\"\<\>\|]*) echo "has a character that Windows does not allow in a name"; return 1 ;;
      *[%^!]*) echo "has ! % or ^, which cmd.exe could expand"; return 1 ;;
      *[!\ -~]*) echo "is not ASCII"; return 1 ;;
    esac
  fi
  rest="$p"
  while :; do
    comp="${rest%%/*}"
    case "$comp" in
      '' | . | ..) echo "has an empty, . or .. component"; return 1 ;;
    esac
    stem="${comp%%.*}"
    case "${stem^^}" in
      CON | PRN | AUX | NUL | COM[1-9] | LPT[1-9]) echo "has a Windows device name as a component"; return 1 ;;
    esac
    if [ "$side" = win ]; then
      case "$comp" in *. | *' ') echo "has a component that ends in a dot or a space"; return 1 ;; esac
    fi
    [ "$rest" = "$comp" ] && break
    rest="${rest#*/}"
  done
  return 0
}

# Prints why an old path is kept on the host (never removed; a user may remove it by hand) and
# returns 0; returns 1 when it may be removed. rr_removals compares names without case for ASCII
# only, and the hosts may store another Unicode form, so a name with a byte that is not ASCII could
# be a file that is sent now. A `~` and a digit can be a Windows 8.3 short name (`PROGRA~1`), which
# is another name of a file that may be sent now.
rr_kept_reason() {
  case "$1" in
    *[![:print:][:cntrl:]]*) echo "has a byte that is not ASCII"; return 0 ;;
    *~[0-9]*) echo "may be a Windows 8.3 short name (a ~ and a digit)"; return 0 ;;
  esac
  return 1
}

# $1: the paths that this sync sends (NUL-separated); $2: the paths of the previous sync (one per
# line). Prints, one per line and in the order of $2, the old paths that are not sent now. A path
# is kept when it differs from a sent one only in case (both hosts ignore case by default).
rr_removals() {
  local f k
  local -A sent=() seen=()
  while IFS= read -r -d '' f; do sent["k:${f,,}"]=1; done <"$1"
  while IFS= read -r f || [ -n "$f" ]; do
    [ -n "$f" ] || continue
    k="k:${f,,}"
    if [ -n "${sent[$k]:-}" ] || [ -n "${seen[$k]:-}" ]; then continue; fi
    seen[$k]=1
    printf '%s\n' "$f"
  done <"$2"
}

# $1: paths, one per line. Prints every parent directory of them (`a` and `a/b` for `a/b/c`), once
# each, the shortest first (fewer components, then in byte order).
rr_ancestors() {
  local p d
  while IFS= read -r p || [ -n "$p" ]; do
    d="$p"
    while :; do
      case "$d" in */*) d="${d%/*}" ;; *) break ;; esac
      printf '%s\n' "$d"
    done
  done <"$1" | awk '!seen[$0]++ { n = gsub(/\//, "/"); printf "%d\t%s\n", n, $0 }' \
    | sort -t "$(printf '\t')" -k1,1n -k2 | cut -f2-
}

# stdin: what the host printed for the previous sync's list (see rr_sync); writes the paths to $1,
# one per line, and prints `present` or `none`; prints nothing when the marker is missing.
rr_parse_old_list() {
  local line state=""
  : >"$1"
  while IFS= read -r line || [ -n "$line" ]; do
    line="${line%$'\r'}"
    if [ -z "$state" ]; then
      case "$line" in
        'cirka-synced-list: present'*) state=present ;;
        'cirka-synced-list: none'*) state=none ;;
      esac
    elif [ "$state" = present ] && [ -n "$line" ]; then
      printf '%s\n' "$line" >>"$1"
    fi
  done
  printf '%s' "$state"
}

# ---- helpers ----------------------------------------------------------------------------------

rr_usage() {
  cat >&2 <<'EOF'
usage: scripts/remote.sh [--dry-run] <mac|win> <command> [args...]
commands: check | sync | build [cargo args] | run <cmd...> | fetch | put <file...>
build and run keep rustup, cargo and the temporary files under WORKDIR/_remote, but the programs
that run starts can still write anywhere the host lets them (/tmp included): do not run tests that
write outside the work directory on the hosts.
EOF
}

rr_die() {
  printf 'remote.sh: %s\n' "$*" >&2
  exit 1
}

# Prints a command the way a shell would read it back.
rr_show() {
  local a
  printf '+'
  for a in "$@"; do printf ' %q' "$a"; done
  printf '\n'
}

# Runs a command, or only prints it in a dry run.
rr_exec() {
  if [ "$RR_DRY" = 1 ]; then rr_show "$@"; else "$@"; fi
}

# Runs `ssh <host> sh -s` with the script on stdin (a script needs no quoting of its own).
rr_ssh_sh() {
  local script
  script="$(cat)"
  if [ "$RR_DRY" = 1 ]; then
    rr_show ssh "${RR_SSH_OPTS[@]}" "$RR_HOST" sh -s
    printf '%s\n' "$script" | sed 's/^/    | /'
  else
    printf '%s\n' "$script" | ssh "${RR_SSH_OPTS[@]}" "$RR_HOST" sh -s
  fi
}

# Runs one command line of cmd.exe on the Windows host, through an explicit `cmd /d /v:off /c`
# (the default shell of OpenSSH there may be cmd.exe or PowerShell).
rr_ssh_cmd() {
  rr_exec ssh "${RR_SSH_OPTS[@]}" "$RR_HOST" "$RR_WIN_CMD \"$1\""
}

rr_cleanup() {
  [ -n "$RR_TMP" ] || return 0
  rm -f -- "$RR_TMP/all.lst" "$RR_TMP/filt.lst" "$RR_TMP/files.lst" "$RR_TMP/$RR_TAR" \
    "$RR_TMP/old.lst" "$RR_TMP/gone.lst" "$RR_TMP/remove.lst" "$RR_TMP/parents.lst" \
    "$RR_TMP/kept.lst"
  rm -rf -- "$RR_TMP/stage" "$RR_TMP/sync"
  rmdir -- "$RR_TMP" 2>/dev/null || true
}

rr_tmpdir() {
  [ -n "$RR_TMP" ] && return 0
  RR_TMP="$(mktemp -d "${TMPDIR:-/tmp}/cirka-remote.XXXXXX")" || rr_die "cannot create a temporary directory"
  trap rr_cleanup EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM
}

# The tracked files to send: $RR_TMP/files.lst (NUL-separated); sets RR_COUNT.
rr_make_list() {
  rr_tmpdir
  git rev-parse --is-inside-work-tree >/dev/null 2>&1 || rr_die "$CIRKA_ROOT is not a git work tree"
  git ls-files -z >"$RR_TMP/all.lst" || rr_die "git ls-files failed"
  rr_filter_list <"$RR_TMP/all.lst" >"$RR_TMP/filt.lst" || rr_die "the file list was refused"
  rr_existing_only <"$RR_TMP/filt.lst" >"$RR_TMP/files.lst"
  RR_COUNT="$(tr -cd '\0' <"$RR_TMP/files.lst" | wc -c | tr -d ' ')"
  [ "$RR_COUNT" -gt 0 ] || rr_die "no tracked files to send"
  # The list is kept on the host one path per line (_remote/synced.lst), and cmd.exe cannot
  # read a name with a line break.
  if [ "$(tr -cd '\n\r' <"$RR_TMP/files.lst" | wc -c | tr -d ' ')" != 0 ]; then
    rr_die "refusing to sync: a tracked path has a line break"
  fi
  # Belt and braces: the list that is sent has no environment file.
  local listing
  listing="$(tr '\0' '\n' <"$RR_TMP/files.lst")"
  case $'\n'"$listing"$'\n' in
    *$'\n'.env$'\n'* | */.env$'\n'*) rr_die "refusing to sync: an environment file is in the list" ;;
  esac
}

# ---- commands ---------------------------------------------------------------------------------

# The channel of rust-toolchain.toml when it can be used in a remote line; empty otherwise.
rr_usable_channel() {
  local ch
  ch="$(rr_read_channel rust-toolchain.toml)"
  if rr_channel_problem "$ch" >/dev/null; then printf '%s' "$ch"; fi
}

# check runs no rustup and no proxy: the versions of cargo and rustc are those of the private
# toolchain under _remote/rustup, when it is there (BUG-0176). On macOS, clang and git are the real
# binaries under the developer directory (`xcode-select -p` only reads a link), never the shims
# in /usr/bin, which run xcrun and may write its cache outside the work directory; when the
# directory has none, check says so (BUG-0177).
rr_check() {
  local ch
  ch="$(rr_usable_channel)"
  if [ "$RR_SIDE" = mac ]; then
    {
      printf '%s\n' "$RR_MAC_PRELUDE"
      printf '%s\n' "$RR_MAC_CHECK_PRELUDE"
      printf 'W=%s\n' "$(rr_sq "$RR_REL")"
      printf 'CH=%s\n' "$(rr_sq "$ch")"
      cat <<'EOS'
uname -srm
case "$(uname -m)" in arm64 | aarch64) T=aarch64-apple-darwin ;; x86_64) T=x86_64-apple-darwin ;; *) T= ;; esac
TB="$W/_remote/rustup/toolchains/$CH-$T/bin"
if [ -z "$CH" ]; then
  echo "cargo and rustc: rust-toolchain.toml has no usable channel"
elif [ -n "$T" ] && [ -x "$TB/cargo" ]; then
  "$TB/cargo" --version 2>&1 | head -n 1
  "$TB/rustc" --version 2>&1 | head -n 1
else
  echo "cargo and rustc: no toolchain under _remote yet"
fi
DEV="$(xcode-select -p 2>/dev/null)" || DEV=
for t in clang git; do
  X=
  for c in "$DEV/usr/bin/$t" "$DEV/Toolchains/XcodeDefault.xctoolchain/usr/bin/$t"; do
    if [ -n "$DEV" ] && [ -x "$c" ]; then X="$c"; break; fi
  done
  if [ -n "$X" ]; then "$X" --version 2>&1 | head -n 1; else echo "$t: not found under the developer directory"; fi
done
if [ -d "$W" ]; then
  echo "workdir: present"
  df -k "$W"
else
  echo "workdir: absent (sync creates it)"
fi
EOS
    } | rr_ssh_sh
  else
    local w="${RR_REL//\//\\}" tc tb
    if [ -n "$ch" ]; then
      tb="$w\\$RR_LOG_DIR\\rustup\\toolchains\\$ch-x86_64-pc-windows-msvc\\bin"
      tc="(if exist $tb\\cargo.exe ($tb\\cargo.exe --version & $tb\\rustc.exe --version) else (echo cargo and rustc: no toolchain under $RR_LOG_DIR yet))"
    else
      tc="echo cargo and rustc: rust-toolchain.toml has no usable channel"
    fi
    # No quotes inside, so the whole line stays in the quotes of the outer cmd.exe. The free
    # space is the last line of `dir` (in bytes: /-c), which is printed as it is, because its
    # wording depends on the language of the system. It is the drive of the work directory (or of
    # the home before the first sync). Nothing starts PowerShell, whose first use writes caches
    # under %LOCALAPPDATA%.
    rr_ssh_cmd "${RR_WIN_CHECK_PRELUDE}ver & echo sshd default shell, empty means cmd.exe: & reg query HKLM\\SOFTWARE\\OpenSSH /v DefaultShell 2>nul & $tc & clang --version & git --version & tar --version & (if exist $w\\ (echo workdir: present & cd /d $w) else (echo workdir: absent)) & echo free space is on the last line of dir: & dir /-c /a:d"
  fi
}

# The batch file that Windows sync runs after it unpacks the files: it removes the files of
# _remote\sync-remove.lst (the old paths that are not sent now, checked here by
# rr_remove_path_problem, with backslashes) and keeps the new list as _remote\synced.lst. A
# directory (a path that became one, or a link or junction to one) is kept. First, every parent
# directory of those paths (_remote\sync-parents.lst, from rr_ancestors) is checked: when one is a
# link or a junction (the reparse-point flag `l` of its attributes), which could point outside the
# work directory, nothing is removed. A file that is still there after `del` (which often exits 0
# when it fails) is reported, and the old list is kept, so the next sync tries again. The FOR
# variables are expanded after the line is parsed, so `& ( )` in a name are not interpreted, and
# delayed expansion is off, so `!` is not either (`! % ^` are refused here anyway). The failures
# go to marker files under _remote\tmp, because a variable set in the loop could not be read back
# without delayed expansion.
rr_win_sync_cmd() {
  cat <<'EOS'
@echo off
rem Written by scripts/remote.sh (sync); run there after the files are unpacked. BUG-0178.
rem Removes the files of the previous sync that this one did not send, then keeps the new list.
setlocal EnableExtensions DisableDelayedExpansion
if not exist "_remote\tmp\" mkdir "_remote\tmp"
del /f /q "_remote\tmp\sync-links.lst" "_remote\tmp\sync-failed.lst" 2>nul
for /f "usebackq eol=| delims=" %%d in ("_remote\sync-parents.lst") do for %%A in ("%%d") do (
  if not "%%~aA"=="" (
    echo %%~aA| findstr /l "l" >nul
    if not errorlevel 1 (>>"_remote\tmp\sync-links.lst" echo %%d)
  )
)
if exist "_remote\tmp\sync-links.lst" (
  echo sync: refusing to remove anything, so the old list is kept: these parent directories are links or junctions: 1>&2
  type "_remote\tmp\sync-links.lst" 1>&2
  exit /b 1
)
for /f "usebackq eol=| delims=" %%p in ("_remote\sync-remove.lst") do (
  if exist "%%p\" (
    echo sync: kept %%p, it is a directory now
  ) else if exist "%%p" (
    del /f /q /a "%%p" 2>nul
    if exist "%%p" (>>"_remote\tmp\sync-failed.lst" echo %%p) else echo sync: removed %%p
  )
)
if exist "_remote\tmp\sync-failed.lst" (
  echo sync: these files could not be removed, so the old list is kept: 1>&2
  type "_remote\tmp\sync-failed.lst" 1>&2
  exit /b 1
)
del /f /q "_remote\sync-remove.lst" "_remote\sync-parents.lst"
move /y "_remote\synced.new" "_remote\synced.lst" >nul || exit /b 1
EOS
}

# The batch file that Windows build and run call when the pinned toolchain's cargo is missing
# ($1: the channel, checked by rr_channel_problem; RUSTUP_HOME and CARGO_HOME are set by the
# line). It downloads rustup-init.exe with curl.exe into _remote\tmp (which fetch leaves out),
# checks it against the published SHA-256 and copies it to %CARGO_HOME%\bin\rustup.exe, without
# running its installer: on Windows the installer also writes an uninstall entry for rustup to the
# registry, outside the work directory. The hash comes from certutil, not PowerShell, whose start
# writes caches under %LOCALAPPDATA%. certutil prints a line in the language of the system, the
# hash on the second line (with a space between the bytes on older Windows), and a last line; the
# output goes to a file (a `for /f` over a command would start a cmd.exe that runs AutoRun), the
# second line is taken, its spaces are removed, and it is compared without case. rustup.exe then
# installs, with the minimal profile, the toolchain that rust-toolchain.toml pins (and the
# components it lists) under %RUSTUP_HOME%. A rustup that is already there is used as it is.
# curl.exe runs with --ssl-no-revoke: its Schannel would check the certificate's revocation and
# write the CryptnetUrlCache under the user's profile. The download is trusted by the SHA-256
# check above, not by revocation. (build and run set CARGO_HTTP_CHECK_REVOKE=false for cargo's own
# downloads, which rest on the checksums of Cargo.lock.)
rr_win_toolchain_cmd() {
  cat <<'EOS'
@echo off
rem Written by scripts/remote.sh (sync); called by build and run when the toolchain is missing.
rem Installs a private rustup and the pinned toolchain under _remote. BUG-0176.
setlocal EnableExtensions DisableDelayedExpansion
set "CH=%~1"
set "T=x86_64-pc-windows-msvc"
set "U=https://static.rust-lang.org/rustup/dist/%T%/rustup-init.exe"
set "D=_remote\tmp\rustup-init.exe"
if "%CH%"=="" (echo toolchain: no channel was given 1>&2 & exit /b 1)
if not defined RUSTUP_HOME (echo toolchain: RUSTUP_HOME is not set 1>&2 & exit /b 1)
if not defined CARGO_HOME (echo toolchain: CARGO_HOME is not set 1>&2 & exit /b 1)
set "R=%CARGO_HOME%\bin\rustup.exe"
if exist "%R%" goto toolchain
if not exist "_remote\tmp\" mkdir "_remote\tmp"
echo toolchain: downloading rustup-init.exe into _remote\tmp, first time only
curl.exe -q --ssl-no-revoke --proto =https --tlsv1.2 -fsSL -o "%D%" "%U%" || exit /b 1
curl.exe -q --ssl-no-revoke --proto =https --tlsv1.2 -fsSL -o "%D%.sha256" "%U%.sha256" || exit /b 1
certutil -hashfile "%D%" SHA256 >"%D%.hash" || goto badsum
set "WANT="
for /f "usebackq tokens=1" %%h in ("%D%.sha256") do if not defined WANT set "WANT=%%h"
set "GOT="
for /f "usebackq skip=1 delims=" %%h in ("%D%.hash") do if not defined GOT set "GOT=%%h"
if not defined WANT goto badsum
if not defined GOT goto badsum
set "GOT=%GOT: =%"
if /i not "%WANT%"=="%GOT%" goto badsum
echo toolchain: rustup-init.exe matches its published SHA-256
if not exist "%CARGO_HOME%\bin\" mkdir "%CARGO_HOME%\bin"
move /y "%D%" "%R%" >nul || exit /b 1
del /f /q "%D%.sha256" "%D%.hash"
:toolchain
"%R%" set auto-self-update disable || exit /b 1
"%R%" set profile minimal || exit /b 1
echo toolchain: installing the pinned toolchain under _remote/rustup, first time only
"%R%" toolchain install || exit /b 1
if not exist "%RUSTUP_HOME%\toolchains\%CH%-%T%\bin\cargo.exe" (echo toolchain: the install did not produce the cargo of %CH%-%T% 1>&2 & exit /b 1)
exit /b 0
:badsum
echo toolchain: the SHA-256 of rustup-init.exe does not match the published one, so it is not run 1>&2
del /f /q "%D%" "%D%.sha256" "%D%.hash" 2>nul
exit /b 1
EOS
}

# Reads the list of the previous sync from the host, checks the old paths that are not sent now,
# and writes those that may go to $RR_TMP/remove.lst; sets RR_OLD (present|none|unknown) and
# RR_NREMOVE. An old path that is not to be removed (a name that rr_kept_reason or
# rr_remove_path_problem refuses) is reported and written to $RR_TMP/kept.lst, which rr_sync
# appends to the new list, so it is reported again next time and the sync goes on (a name such as
# `aux.rs` from the other side must not stop every later sync). The same remote command makes the
# work directory. A dry run reads nothing (RR_OLD=unknown).
rr_sync_read_old() {
  local out p prob w="${RR_REL//\//\\}"
  RR_NREMOVE=0
  : >"$RR_TMP/remove.lst"
  : >"$RR_TMP/parents.lst"
  : >"$RR_TMP/kept.lst"
  if [ "$RR_SIDE" = mac ]; then
    local script
    script="$(
      printf 'W=%s\n' "$(rr_sq "$RR_REL")"
      echo 'mkdir -p "$W"'
      echo 'cd "$W"'
      printf '%s\n' "$RR_MAC_TMP"
      echo 'if [ -f _remote/synced.lst ]; then echo "cirka-synced-list: present"; cat _remote/synced.lst; else echo "cirka-synced-list: none"; fi'
    )"
    if [ "$RR_DRY" = 1 ]; then
      printf '%s\n' "$script" | rr_ssh_sh
    else
      out="$(printf '%s\n' "$script" | rr_ssh_sh)"
    fi
  else
    local line="(if not exist $w\\ mkdir $w) && (if exist $w\\$RR_LOG_DIR\\synced.lst (echo cirka-synced-list: present& type $w\\$RR_LOG_DIR\\synced.lst) else (echo cirka-synced-list: none))"
    if [ "$RR_DRY" = 1 ]; then
      rr_ssh_cmd "$line"
    else
      out="$(rr_ssh_cmd "$line")"
    fi
  fi
  if [ "$RR_DRY" = 1 ]; then
    RR_OLD=unknown
    return 0
  fi
  RR_OLD="$(printf '%s\n' "$out" | rr_parse_old_list "$RR_TMP/old.lst")"
  case "$RR_OLD" in
    present | none) ;;
    *) rr_die "sync: could not read the list of the previous sync on $RR_SIDE" ;;
  esac
  [ "$RR_OLD" = present ] || return 0
  rr_removals "$RR_TMP/files.lst" "$RR_TMP/old.lst" >"$RR_TMP/gone.lst"
  local why
  while IFS= read -r p; do
    if why="$(rr_kept_reason "$p")" || ! why="$(rr_remove_path_problem "$RR_SIDE" "$p")"; then
      echo "sync: kept $(printf '%q' "$p") on $RR_SIDE: it $why. It stays in $RR_LOG_DIR/synced.lst; remove it in the work directory by hand if it is stale"
      printf '%s\n' "$p" >>"$RR_TMP/kept.lst"
      continue
    fi
    printf '%s\n' "$p" >>"$RR_TMP/remove.lst"
    RR_NREMOVE=$((RR_NREMOVE + 1))
  done <"$RR_TMP/gone.lst"
  # The parent directories, which Windows checks for links before it removes anything. They are
  # parts of paths that passed, so this only guards against a mistake here.
  rr_ancestors "$RR_TMP/remove.lst" >"$RR_TMP/parents.lst"
  while IFS= read -r p; do
    prob="$(rr_remove_path_problem "$RR_SIDE" "$p")" \
      || rr_die "sync: refusing to remove anything: a parent directory of a path in $RR_LOG_DIR/synced.lst on $RR_SIDE $prob; nothing was copied"
  done <"$RR_TMP/parents.lst"
}

rr_sync_report_old() {
  case "$RR_OLD" in
    none) echo "sync: the first sync of this work directory (no $RR_LOG_DIR/synced.lst there): nothing is removed" ;;
    unknown) echo "sync: (dry run: the list of the previous sync is not read, so the files to remove are not known)" ;;
    *)
      if [ "$RR_NREMOVE" = 0 ]; then
        echo "sync: no file of the previous sync is to be removed"
      else
        echo "sync: removing $RR_NREMOVE file(s) that the previous sync copied and this one does not"
      fi
      ;;
  esac
}

# The function of the macOS removal script (POSIX sh; tests/remote_script.rs runs it): removes one
# old path, a file or a link, and nothing else. It keeps a directory, and a path whose parent (or
# any ancestor) is a link, which could point outside the work directory. A failed `rm` stops the
# script (`set -e`), so the old list is kept.
rr_mac_rm_fn() {
  cat <<'EOS'
rr_rm() {
  d="$1"
  while :; do
    case "$d" in */*) d="${d%/*}" ;; *) break ;; esac
    if [ -L "$d" ]; then printf 'sync: kept %s, a parent directory is a link\n' "$1"; return 0; fi
  done
  if [ -d "$1" ] && [ ! -L "$1" ]; then printf 'sync: kept %s, it is a directory now\n' "$1"; return 0; fi
  if [ -e "$1" ] || [ -L "$1" ]; then rm -f -- "$1"; printf 'sync: removed %s\n' "$1"; fi
}
EOS
}

# Copies the tracked files, then removes those of the previous sync that are not sent now (files
# only, each path checked by rr_remove_path_problem; one that fails is kept and reported, and the
# others still go), and keeps the list of the files sent, and of the paths kept, as
# _remote/synced.lst for the next sync (BUG-0178).
rr_sync() {
  rr_make_list
  echo "sync: $RR_COUNT tracked files -> $RR_SIDE"
  local stage="$RR_TMP/sync"
  rr_sync_read_old
  rr_sync_report_old
  if [ "$RR_DRY" != 1 ]; then
    # The new list: what is sent now, then the old paths that were kept (not removed).
    mkdir -p "$stage/$RR_LOG_DIR"
    { tr '\0' '\n' <"$RR_TMP/files.lst"; cat "$RR_TMP/kept.lst"; } >"$stage/$RR_LOG_DIR/synced.new"
  fi
  if [ "$RR_SIDE" = mac ]; then
    if [ "$RR_DRY" = 1 ]; then
      rr_show rsync -a --files-from=- --from0 -e "$RR_RSH" ./ "$RR_HOST:$RR_REL/"
      echo "  (the list of $RR_COUNT files is read from stdin)"
    else
      rsync -a --files-from=- --from0 -e "$RR_RSH" ./ "$RR_HOST:$RR_REL/" <"$RR_TMP/files.lst"
    fi
    # The new list goes as a file too (a here-document would be a temporary file of the remote
    # shell, outside the work directory before TMPDIR is set). rr_sync_read_old made _remote/.
    rr_exec rsync -t -e "$RR_RSH" "$stage/$RR_LOG_DIR/synced.new" \
      "$RR_HOST:$RR_REL/$RR_LOG_DIR/synced.new"
    {
      printf 'W=%s\n' "$(rr_sq "$RR_REL")"
      echo 'set -e'
      echo 'cd "$W"'
      printf '%s\n' "$RR_MAC_TMP"
      rr_mac_rm_fn
      local p
      while IFS= read -r p; do printf 'rr_rm %s\n' "$(rr_sq "$p")"; done <"$RR_TMP/remove.lst"
      echo 'if [ ! -f _remote/synced.new ]; then echo "sync: _remote/synced.new is missing, so the old list is kept" >&2; exit 1; fi'
      echo 'mv -f _remote/synced.new _remote/synced.lst'
    } | rr_ssh_sh
  else
    local w="${RR_REL//\//\\}" tar="$RR_TMP/$RR_TAR" s="$stage/$RR_LOG_DIR"
    if [ "$RR_DRY" = 1 ]; then
      rr_show tar --null --no-recursion -T - -cf "$tar"
      echo "  (the list of $RR_COUNT files is read from stdin)"
    else
      sed 's|/|\\|g; s/$/\r/' "$RR_TMP/remove.lst" >"$s/sync-remove.lst"
      sed 's|/|\\|g; s/$/\r/' "$RR_TMP/parents.lst" >"$s/sync-parents.lst"
      rr_win_sync_cmd | sed 's/$/\r/' >"$s/cirka-sync.cmd"
      rr_win_toolchain_cmd | sed 's/$/\r/' >"$s/cirka-toolchain.cmd"
      tar --null --no-recursion -T - -cf "$tar" <"$RR_TMP/files.lst"
    fi
    # The new list, the old paths to remove, their parent directories and the two batch files go
    # to _remote/ in the same tar.
    rr_exec tar -rf "$tar" -C "$stage" "$RR_LOG_DIR/synced.new" "$RR_LOG_DIR/sync-remove.lst" \
      "$RR_LOG_DIR/sync-parents.lst" "$RR_LOG_DIR/cirka-sync.cmd" "$RR_LOG_DIR/cirka-toolchain.cmd"
    rr_exec scp -q "${RR_SSH_OPTS[@]}" "$tar" "$RR_HOST:$RR_REL/$RR_TAR"
    rr_ssh_cmd "cd /d $w && tar -xf $RR_TAR && del $RR_TAR && call $RR_LOG_DIR\\cirka-sync.cmd"
  fi
  echo "sync: done"
}

# Does this command need the pinned toolchain? `build` always; `run` when the command is a Rust
# tool (a cargo or rustup proxy would otherwise install it on its own, as a side effect).
rr_wants_toolchain() {
  local kind="$1" b="${2##*/}"
  [ "$kind" = build ] && return 0
  b="${b##*\\}"
  case "$b" in
    cargo | cargo.exe | cargo-* | rustc | rustc.exe | rustdoc | rustdoc.exe | rustfmt | rustfmt.exe | rustup | rustup.exe) return 0 ;;
  esac
  return 1
}

# The `channel = "..."` of a rust-toolchain.toml (the first one), unvalidated; empty when there is none.
rr_read_channel() {
  [ -f "$1" ] || return 0
  sed -n 's/^[[:space:]]*channel[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p' "$1" | head -n 1
}

# Why a channel cannot be used in a path and in a command line; returns 1 then. It is built
# into remote lines (also Windows ones, which cmd.exe and PowerShell both read), so only
# [0-9A-Za-z._-] is accepted, and not a leading dash or dot.
rr_channel_problem() {
  case "$1" in
    '') echo "is empty"; return 1 ;;
    -* | .*) echo "starts with a dash or a dot"; return 1 ;;
    *[!0-9A-Za-z._-]*) echo "has a character that is not allowed (letters, digits, . _ - only)"; return 1 ;;
  esac
  return 0
}

# $1: log kind (build|run); the rest: the command and its arguments.
# Rust state stays in the work directory (RUSTUP_HOME, CARGO_HOME in _remote/), and so do the
# temporary files of cargo, rustc, the linker and the C compiler (TMPDIR; Windows TEMP and TMP in
# _remote/tmp). A rustup proxy installs the toolchain that rust-toolchain.toml pins on first use,
# which without these variables would be the user's own rustup home (an incident of 2026-12-24,
# FEAT-0052); with CARGO_HOME elsewhere the owner's proxies and rustup refuse to run, and the
# owner's rustup still touched its own directory before it did (BUG-0176). So no `.cargo/bin` of
# the owner is in PATH, the toolchain's own bin directory and the private _remote/cargo/bin come
# first, rustup is only ever the private one (by its path), and RUSTUP_AUTO_INSTALL=0 stops a
# stray proxy from installing anything.
rr_logged() {
  local kind="$1" log w a words="" part tc=0 ch prob
  if rr_wants_toolchain "$kind" "$2"; then tc=1; fi
  shift
  log="$RR_LOG_DIR/$kind-$RR_STAMP.log"
  ch="$(rr_read_channel rust-toolchain.toml)"
  if [ -n "$ch" ]; then
    prob="$(rr_channel_problem "$ch")" || rr_die "rust-toolchain.toml: the channel $prob"
  elif [ "$tc" = 1 ]; then
    rr_die "rust-toolchain.toml with a channel = \"...\" line is needed to find the pinned toolchain"
  fi
  if [ "$RR_SIDE" = mac ]; then
    for a in "$@"; do words="$words $(rr_sq "$a")"; done
    {
      printf '%s\n' "$RR_MAC_PRELUDE"
      printf 'W=%s\n' "$(rr_sq "$RR_REL")"
      printf 'L=%s\n' "$(rr_sq "$log")"
      cat <<'EOS'
set -e
cd "$W"
EOS
      printf '%s\n' "$RR_MAC_TMP"
      cat <<'EOS'
RUSTUP_HOME="$PWD/_remote/rustup"; CARGO_HOME="$PWD/_remote/cargo"
export RUSTUP_HOME CARGO_HOME
RUSTUP_AUTO_INSTALL=0; export RUSTUP_AUTO_INSTALL
EOS
      if [ -n "$ch" ]; then
        printf 'CH=%s\n' "$(rr_sq "$ch")"
        cat <<'EOS'
case "$(uname -m)" in arm64 | aarch64) T=aarch64-apple-darwin ;; x86_64) T=x86_64-apple-darwin ;; *) echo "toolchain: unsupported CPU" >&2; exit 1 ;; esac
TB="$RUSTUP_HOME/toolchains/$CH-$T/bin"
PATH="$TB:$CARGO_HOME/bin:$PATH"; export PATH
EOS
      else
        echo 'PATH="$CARGO_HOME/bin:$PATH"; export PATH'
      fi
      echo 'set -o pipefail'
      echo '{'
      if [ "$tc" = 1 ]; then
        # rustup-init is copied, not run as an installer, so that macOS and Windows do the same
        # (the Windows installer writes to the registry); `rustup` is the same binary.
        cat <<'EOS'
if [ ! -x "$TB/cargo" ]; then
  if [ ! -f rust-toolchain.toml ]; then echo "toolchain: rust-toolchain.toml is missing (run sync first)" >&2; exit 1; fi
  R="$CARGO_HOME/bin/rustup"
  if [ ! -x "$R" ]; then
    echo "toolchain: downloading rustup-init into _remote/tmp (first time only)"
    U="https://static.rust-lang.org/rustup/dist/$T/rustup-init"
    curl -q --proto '=https' --tlsv1.2 -fsSL -o _remote/tmp/rustup-init "$U"
    curl -q --proto '=https' --tlsv1.2 -fsSL -o _remote/tmp/rustup-init.sha256 "$U.sha256"
    WANT="$(awk 'NR == 1 { print $1 }' _remote/tmp/rustup-init.sha256)"
    GOT="$(shasum -a 256 _remote/tmp/rustup-init | awk '{ print $1 }')"
    if [ -z "$WANT" ] || [ "$WANT" != "$GOT" ]; then
      echo "toolchain: the SHA-256 of rustup-init does not match the published one, so it is not run" >&2
      rm -f _remote/tmp/rustup-init _remote/tmp/rustup-init.sha256
      exit 1
    fi
    echo "toolchain: rustup-init matches its published SHA-256"
    mkdir -p "$CARGO_HOME/bin"
    chmod 755 _remote/tmp/rustup-init
    mv -f _remote/tmp/rustup-init "$R"
    rm -f _remote/tmp/rustup-init.sha256
  fi
  "$R" set auto-self-update disable
  "$R" set profile minimal
  echo "toolchain: installing the pinned toolchain under _remote/rustup (first time only)"
  "$R" toolchain install
  if [ ! -x "$TB/cargo" ]; then echo "toolchain: the install did not produce the cargo of $CH-$T" >&2; exit 1; fi
fi
EOS
      fi
      printf '%s; } 2>&1 | tee "$L"\n' "${words# }"
    } | rr_ssh_sh
  else
    w="${RR_REL//\//\\}"
    for a in "$@"; do
      part="$(rr_wq "$a")" || rr_die "Windows: an argument is empty or has a character that cmd.exe or PowerShell would interpret (only letters, digits and . _ / : = , + @ \\ - are passed)"
      words="$words $part"
    done
    # Windows (x86-64 only; ARM64 is not supported yet). Only the validated WORKDIR and channel
    # and fixed text go into the line, so it means the same to cmd.exe and PowerShell. The install
    # is in _remote\cirka-toolchain.cmd, which sync writes (rr_win_toolchain_cmd).
    local wlog="${log//\//\\}" state="%USERPROFILE%\\$w\\$RR_LOG_DIR" install="" path rel_tb
    local tcmd="$RR_LOG_DIR\\cirka-toolchain.cmd"
    path="$state\\cargo\\bin;$RR_WIN_PATH"
    if [ -n "$ch" ]; then
      rel_tb="$RR_LOG_DIR\\rustup\\toolchains\\$ch-x86_64-pc-windows-msvc\\bin"
      path="$state\\rustup\\toolchains\\$ch-x86_64-pc-windows-msvc\\bin;$path"
    fi
    if [ "$tc" = 1 ]; then
      install=" && (if not exist $rel_tb\\cargo.exe (if exist rust-toolchain.toml (if exist $tcmd (call $tcmd $ch) else (echo toolchain: $tcmd is missing. Run sync first. & exit /b 1))))"
    fi
    rr_ssh_cmd "set RUSTUP_HOME=$state\\rustup&& set CARGO_HOME=$state\\cargo&& set TEMP=$state\\tmp&& set TMP=$state\\tmp&& set RUSTUP_AUTO_INSTALL=0&& set CARGO_HTTP_CHECK_REVOKE=false&& set PATH=$path&& cd /d $w && (if not exist $RR_LOG_DIR\\tmp mkdir $RR_LOG_DIR\\tmp)$install && (($words) > $wlog 2>&1 && type $wlog || (type $wlog & exit /b 1))"
  fi
  echo "log: $log (in the work directory of $RR_SIDE; fetch copies it)"
}

rr_build() {
  if [ $# -eq 0 ]; then set -- --workspace; fi
  rr_logged build cargo build "$@"
}

rr_run() {
  rr_logged run "$@"
}

rr_fetch() {
  local out="$CIRKA_ROOT/docs/artifacts/remote/$RR_SIDE"
  if [ "$RR_DRY" != 1 ]; then mkdir -p "$out"; fi
  if [ "$RR_SIDE" = mac ]; then
    # -rt, not -a: remote symlinks are skipped, so nothing linked from the host lands here.
    rr_exec rsync -rt --exclude=/in/ --exclude=/rustup/ --exclude=/cargo/ --exclude=/tmp/ -e "$RR_RSH" "$RR_HOST:$RR_REL/$RR_LOG_DIR/" "$out/" \
      || rr_die "fetch failed (is there a $RR_LOG_DIR directory? run a build or a run first)"
  else
    # A tar of _remote/ is made in the work directory (not inside _remote/, or it would archive
    # itself), copied, and removed there. The top-level in/ (the inputs of `put`), rustup/ and
    # cargo/ (the toolchain and the cargo caches, hundreds of MB) and tmp/ (the temporary files of
    # build and run) are left out. The members are
    # named ./<name>, so `--exclude=./in` is anchored: bsdtar matches a pattern against the
    # member name from its start (the pattern needs the leading ./) and up to a / (libarchive's
    # pathmatch with NO_ANCHOR_END), so it also covers ./in/..., but not ./input or ./a/in.
    rr_tmpdir
    local stage="$RR_TMP/stage" w="${RR_REL//\//\\}" rc=0 msg prob
    msg="fetch failed (is there a $RR_LOG_DIR directory? run a build or a run first)"
    if [ "$RR_DRY" != 1 ]; then mkdir -p "$stage/x"; fi
    rr_ssh_cmd "cd /d $w && tar -cf $RR_FETCH_TAR -C $RR_LOG_DIR --exclude=./in --exclude=./rustup --exclude=./cargo --exclude=./tmp ." || rc=$?
    if [ "$rc" = 0 ]; then
      rr_exec scp -q "${RR_SSH_OPTS[@]}" "$RR_HOST:$RR_REL/$RR_FETCH_TAR" "$stage/" || rc=$?
    fi
    # Removed in every case, also when the archive is partial.
    rr_ssh_cmd "cd /d $w && del $RR_FETCH_TAR" \
      || echo "remote.sh: warning: could not remove $RR_FETCH_TAR in the work directory of $RR_SIDE" >&2
    if [ "$rc" != 0 ]; then rr_die "$msg"; fi
    if [ "$RR_DRY" = 1 ]; then
      echo "+ tar -tvf $stage/$RR_FETCH_TAR   (refused unless every member is a regular file or a directory with a relative path)"
      echo "+ tar -xf $stage/$RR_FETCH_TAR -C $stage/x"
      echo "+ cp -R $stage/x/. $out/"
    else
      prob="$(rr_tar_problem "$stage/$RR_FETCH_TAR")" || rr_die "fetch refused the archive: it $prob"
      tar -xf "$stage/$RR_FETCH_TAR" -C "$stage/x" || rr_die "fetch failed (cannot unpack the archive)"
      # Belt and braces, in case the remote tar did not leave these out.
      rm -rf -- "${stage:?}/x/in" "${stage:?}/x/rustup" "${stage:?}/x/cargo" "${stage:?}/x/tmp"
      cp -R "$stage/x/." "$out/"
    fi
  fi
  echo "fetch: $RR_SIDE -> docs/artifacts/remote/$RR_SIDE/"
}

# Prints why a tar archive from the host is refused, returns 1; returns 0 when every member is a
# regular file or a directory (no links, devices) with a relative path and no .. component.
rr_tar_problem() {
  local f="$1" types names line p
  types="$(tar -tvf "$f" 2>/dev/null)" || { echo "cannot be listed"; return 1; }
  names="$(tar -tf "$f" 2>/dev/null)" || { echo "cannot be listed"; return 1; }
  while IFS= read -r line; do
    [ -n "$line" ] || continue
    case "${line:0:1}" in
      - | d) ;;
      *) echo "has a member that is not a regular file or a directory"; return 1 ;;
    esac
  done <<<"$types"
  while IFS= read -r p; do
    case "$p" in
      /* | .. | ../* | */../* | */..) echo "has an absolute path or a .. component"; return 1 ;;
    esac
  done <<<"$names"
  return 0
}

# Why a local file name (the base name) cannot go to the remote side; empty output when it can.
rr_put_name_problem() {
  local b="$1"
  if [ -z "$b" ]; then echo "is empty"; return 1; fi
  case "$b" in
    -*) echo "starts with a dash"; return 1 ;;
    .env | .env.*) echo "is an environment file"; return 1 ;;
    *[!A-Za-z0-9._-]*) echo "has a character that is not allowed (letters, digits, . _ - only)"; return 1 ;;
    *.) echo "ends with a dot"; return 1 ;;
  esac
  # A Windows device name (with or without an extension), so that a file can go to either side.
  local stem
  stem="$(printf '%s' "${b%%.*}" | tr 'a-z' 'A-Z')"
  case "$stem" in
    CON | PRN | AUX | NUL | COM[1-9] | LPT[1-9]) echo "is a Windows device name"; return 1 ;;
  esac
  return 0
}

# Copies local regular files, by base name, into <WORKDIR>/_remote/in/ (nothing else is written).
rr_put() {
  local f base prob seen=" " files=()
  for f in "$@"; do
    base="${f##*/}"
    prob="$(rr_put_name_problem "$base")" || rr_die "put: a file name $prob"
    if [ ! -f "$f" ] || [ -L "$f" ]; then rr_die "put: an argument is not a regular file"; fi
    case "$seen" in *" $base "*) rr_die "put: two files have the same base name" ;; esac
    seen="$seen$base "
    # A path like host:x would be read as a remote one by rsync and scp.
    case "$f" in /* | ./*) ;; *) f="./$f" ;; esac
    files+=("$f")
  done
  local dest="$RR_HOST:$RR_REL/$RR_IN_DIR/"
  if [ "$RR_SIDE" = mac ]; then
    {
      printf 'W=%s\n' "$(rr_sq "$RR_REL")"
      echo 'mkdir -p "$W/_remote/in"'
    } | rr_ssh_sh
    # -p keeps the executable bit.
    rr_exec rsync -tp -e "$RR_RSH" "${files[@]}" "$dest"
  else
    local w="${RR_REL//\//\\}"
    rr_ssh_cmd "if not exist $w\\${RR_IN_DIR//\//\\}\\ mkdir $w\\${RR_IN_DIR//\//\\}"
    rr_exec scp -q "${RR_SSH_OPTS[@]}" "${files[@]}" "$dest"
  fi
  echo "put: ${#files[@]} file(s) -> $RR_SIDE:$RR_IN_DIR/"
}

# ---- main -------------------------------------------------------------------------------------

rr_main() {
  local dir_here hvar dvar host dir prob cmd
  while [ $# -gt 0 ]; do
    case "$1" in
      --dry-run) RR_DRY=1; shift ;;
      -h | --help) rr_usage; return 0 ;;
      --) shift; break ;;
      -*) rr_usage; return 2 ;;
      *) break ;;
    esac
  done
  if [ $# -lt 2 ]; then rr_usage; return 2; fi
  RR_SIDE="$1"
  cmd="$2"
  shift 2
  case "$RR_SIDE" in
    mac) hvar=CIRKA_REMOTE_MAC_HOST; dvar=CIRKA_REMOTE_MAC_WORKDIR ;;
    win) hvar=CIRKA_REMOTE_WIN_HOST; dvar=CIRKA_REMOTE_WIN_WORKDIR ;;
    *) rr_usage; return 2 ;;
  esac
  case "$cmd" in
    check | sync | fetch) if [ $# -ne 0 ]; then rr_usage; return 2; fi ;;
    build) ;;
    run | put) if [ $# -eq 0 ]; then rr_usage; return 2; fi ;;
    *) rr_usage; return 2 ;;
  esac

  dir_here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
  # shellcheck source=scripts/env.sh
  source "$dir_here/env.sh" || rr_die "cannot read the environment file"
  host="$(rr_clean "${!hvar:-}")"
  dir="$(rr_clean "${!dvar:-}")"
  if [ -z "$host" ]; then echo "skip: $hvar is empty"; return 0; fi
  if [ -z "$dir" ]; then echo "skip: $dvar is empty"; return 0; fi
  prob="$(rr_host_problem "$host")" || rr_die "$hvar $prob"
  prob="$(rr_workdir_problem "$dir")" || rr_die "$dvar $prob"
  RR_HOST="$host"
  RR_REL="$(rr_workdir_rel "$dir")"
  RR_STAMP="${CIRKA_REMOTE_STAMP:-$(date -u +%Y%m%dT%H%M%SZ)}"
  case "$RR_STAMP" in
    '' | *[!A-Za-z0-9]*) rr_die "CIRKA_REMOTE_STAMP must be letters and digits" ;;
  esac
  cd "$CIRKA_ROOT"

  case "$cmd" in
    check) rr_check ;;
    sync) rr_sync ;;
    build) rr_build "$@" ;;
    run) rr_run "$@" ;;
    fetch) rr_fetch ;;
    put) rr_put "$@" ;;
  esac
}

# Sourcing the file only defines the functions (the tests call the guards).
if [ "${BASH_SOURCE[0]}" = "$0" ]; then
  rr_main "$@"
fi
