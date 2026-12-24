#!/usr/bin/env bash
# Remote checks on a macOS / Windows host (FEAT-0052, docs/design/15-gpu-and-remote.md §3.3).
#
#   scripts/remote.sh [--dry-run] <mac|win> check          tools and free space (changes nothing)
#   scripts/remote.sh [--dry-run] <mac|win> sync           copy the git-tracked files into WORKDIR
#   scripts/remote.sh [--dry-run] <mac|win> build [args]   `cargo build` (default `--workspace`) in WORKDIR
#   scripts/remote.sh [--dry-run] <mac|win> run <cmd...>   run a command in WORKDIR, log to _remote/
#   scripts/remote.sh [--dry-run] <mac|win> fetch          copy _remote/ (not _remote/in/) to docs/artifacts/remote/<side>/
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
# changed; the only removals are the fixed names `cirka-sync.tar` (Windows
# sync) and `cirka-fetch.tar` (Windows fetch), both in its root. Toolchains
# and cargo caches stay inside it too: `build` and `run` set RUSTUP_HOME and
# CARGO_HOME to _remote/rustup and _remote/cargo, install the toolchain that
# rust-toolchain.toml pins there when its cargo is missing (the first time:
# several hundred MB; rustup 1.28 or later), put that toolchain's own bin
# directory first in PATH (the rustup proxies refuse to run with this
# CARGO_HOME) and set RUSTUP_AUTO_INSTALL=0; `check` sets only the latter. The default shell of the Windows OpenSSH server may be
# cmd.exe or PowerShell (`check` prints the registry value; empty means
# cmd.exe): every Windows line is `cmd /c "<line>"` and is built to mean the
# same under both, so arguments are limited to letters, digits and
# `. _ / : = , + @ \ -`. cmd.exe's own messages arrive in the code page of the
# host; they are passed through unchanged. Windows `build` and `run` print
# their log only when the command ends. Test overrides (never needed otherwise):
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
# The PATH of a non-interactive session lacks the usual tool directories.
RR_MAC_PRELUDE='PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"; export PATH'
# check runs in the home directory, where no toolchain file applies: it must never install one.
RR_WIN_CHECK_PRELUDE='set RUSTUP_AUTO_INSTALL=0&& set PATH=%USERPROFILE%\.cargo\bin;%PATH%&& '
RR_MAC_CHECK_PRELUDE='RUSTUP_AUTO_INSTALL=0; export RUSTUP_AUTO_INSTALL'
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

# A word for the Windows command line, or return 1. The line is `cmd /c "<line>"`, run by the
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

# Paths that are never sent (generated by builds and by the agents).
rr_is_generated() {
  case "$1" in
    target/* | _build/* | docs/artifacts/* | _remote/*) return 0 ;;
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

# ---- helpers ----------------------------------------------------------------------------------

rr_usage() {
  cat >&2 <<'EOF'
usage: scripts/remote.sh [--dry-run] <mac|win> <command> [args...]
commands: check | sync | build [cargo args] | run <cmd...> | fetch | put <file...>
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

# Runs one command line of cmd.exe on the Windows host, through an explicit `cmd /c`
# (the default shell of OpenSSH there may be cmd.exe or PowerShell).
rr_ssh_cmd() {
  rr_exec ssh "${RR_SSH_OPTS[@]}" "$RR_HOST" "cmd /c \"$1\""
}

rr_cleanup() {
  [ -n "$RR_TMP" ] || return 0
  rm -f -- "$RR_TMP/all.lst" "$RR_TMP/filt.lst" "$RR_TMP/files.lst" "$RR_TMP/$RR_TAR"
  rm -rf -- "$RR_TMP/stage"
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
  # Belt and braces: the list that is sent has no environment file.
  local listing
  listing="$(tr '\0' '\n' <"$RR_TMP/files.lst")"
  case $'\n'"$listing"$'\n' in
    *$'\n'.env$'\n'* | */.env$'\n'*) rr_die "refusing to sync: an environment file is in the list" ;;
  esac
}

# ---- commands ---------------------------------------------------------------------------------

rr_check() {
  if [ "$RR_SIDE" = mac ]; then
    {
      printf '%s\n' "$RR_MAC_PRELUDE"
      printf '%s\n' "$RR_MAC_CHECK_PRELUDE"
      printf 'W=%s\n' "$(rr_sq "$RR_REL")"
      cat <<'EOS'
uname -srm
for t in cargo rustc clang git; do
  if command -v "$t" >/dev/null 2>&1; then "$t" --version 2>&1 | head -n 1; else echo "$t: not found"; fi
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
    local w="${RR_REL//\//\\}"
    # No quotes inside, so the whole line stays in the quotes of the outer cmd.exe. The free
    # space comes from PowerShell (bytes), because `dir` prints its summary in the language of
    # the system. It is the drive of the work directory (or of the home before the first sync).
    rr_ssh_cmd "${RR_WIN_CHECK_PRELUDE}ver & echo sshd default shell, empty means cmd.exe: & reg query HKLM\\SOFTWARE\\OpenSSH /v DefaultShell 2>nul & cargo --version & rustc --version & clang --version & git --version & tar --version & (if exist $w\\ (echo workdir: present & cd /d $w) else (echo workdir: absent)) & echo free bytes: & powershell -NoProfile -Command (Get-Item .).PSDrive.Free"
  fi
}

rr_sync() {
  rr_make_list
  echo "sync: $RR_COUNT tracked files -> $RR_SIDE"
  if [ "$RR_SIDE" = mac ]; then
    {
      printf 'W=%s\n' "$(rr_sq "$RR_REL")"
      echo 'mkdir -p "$W"'
    } | rr_ssh_sh
    if [ "$RR_DRY" = 1 ]; then
      rr_show rsync -a --files-from=- --from0 -e "$RR_RSH" ./ "$RR_HOST:$RR_REL/"
      echo "  (the list of $RR_COUNT files is read from stdin)"
    else
      rsync -a --files-from=- --from0 -e "$RR_RSH" ./ "$RR_HOST:$RR_REL/" <"$RR_TMP/files.lst"
    fi
  else
    local w="${RR_REL//\//\\}" tar="$RR_TMP/$RR_TAR"
    if [ "$RR_DRY" = 1 ]; then
      rr_show tar --null --no-recursion -T - -cf "$tar"
      echo "  (the list of $RR_COUNT files is read from stdin)"
    else
      tar --null --no-recursion -T - -cf "$tar" <"$RR_TMP/files.lst"
    fi
    rr_ssh_cmd "if not exist $w\\ mkdir $w"
    rr_exec scp -q "${RR_SSH_OPTS[@]}" "$tar" "$RR_HOST:$RR_REL/$RR_TAR"
    rr_ssh_cmd "cd /d $w && tar -xf $RR_TAR && del $RR_TAR"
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
# Rust state stays in the work directory (RUSTUP_HOME, CARGO_HOME in _remote/). A rustup proxy
# (cargo, rustc in ~/.cargo/bin) installs the toolchain that rust-toolchain.toml pins on first
# use, which without these variables would be the user's own rustup home (an incident of
# 2026-12-24, FEAT-0052); and with CARGO_HOME elsewhere a proxy refuses to run ("rustup is not
# installed at ..."). So the toolchain's own bin directory comes first in PATH, the proxies are
# not used, and RUSTUP_AUTO_INSTALL=0 stops a stray one from installing anything.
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
mkdir -p _remote
RUSTUP_HOME="$PWD/_remote/rustup"; CARGO_HOME="$PWD/_remote/cargo"
export RUSTUP_HOME CARGO_HOME
RUSTUP_AUTO_INSTALL=0; export RUSTUP_AUTO_INSTALL
EOS
      if [ -n "$ch" ]; then
        printf 'CH=%s\n' "$(rr_sq "$ch")"
        cat <<'EOS'
case "$(uname -m)" in arm64 | aarch64) T=aarch64-apple-darwin ;; x86_64) T=x86_64-apple-darwin ;; *) echo "toolchain: unsupported CPU" >&2; exit 1 ;; esac
TB="$RUSTUP_HOME/toolchains/$CH-$T/bin"
PATH="$TB:$PATH"; export PATH
EOS
      fi
      echo 'set -o pipefail'
      echo '{'
      if [ "$tc" = 1 ]; then
        cat <<'EOS'
if [ ! -x "$TB/cargo" ]; then
  if [ ! -f rust-toolchain.toml ]; then echo "toolchain: rust-toolchain.toml is missing (run sync first)" >&2; exit 1; fi
  echo "toolchain: installing the pinned toolchain under _remote/rustup (first time only)"
  rustup toolchain install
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
    # and fixed text go into the line, so it means the same to cmd.exe and PowerShell.
    local wlog="${log//\//\\}" state="%USERPROFILE%\\$w\\$RR_LOG_DIR" install="" path rel_tb
    path="%USERPROFILE%\\.cargo\\bin;%PATH%"
    if [ -n "$ch" ]; then
      rel_tb="$RR_LOG_DIR\\rustup\\toolchains\\$ch-x86_64-pc-windows-msvc\\bin"
      path="$state\\rustup\\toolchains\\$ch-x86_64-pc-windows-msvc\\bin;$path"
    fi
    if [ "$tc" = 1 ]; then
      install=" && (if not exist $rel_tb\\cargo.exe (if exist rust-toolchain.toml ((echo toolchain: installing the pinned toolchain under $RR_LOG_DIR/rustup, first time only) & rustup toolchain install)))"
    fi
    rr_ssh_cmd "set RUSTUP_HOME=$state\\rustup&& set CARGO_HOME=$state\\cargo&& set RUSTUP_AUTO_INSTALL=0&& set PATH=$path&& cd /d $w && (if not exist $RR_LOG_DIR mkdir $RR_LOG_DIR)$install && (($words) > $wlog 2>&1 && type $wlog || (type $wlog & exit /b 1))"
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
    rr_exec rsync -rt --exclude=/in/ --exclude=/rustup/ --exclude=/cargo/ -e "$RR_RSH" "$RR_HOST:$RR_REL/$RR_LOG_DIR/" "$out/" \
      || rr_die "fetch failed (is there a $RR_LOG_DIR directory? run a build or a run first)"
  else
    # A tar of _remote/ is made in the work directory (not inside _remote/, or it would archive
    # itself), copied, and removed there. The top-level in/ (the inputs of `put`), rustup/ and
    # cargo/ (the toolchain and the cargo caches, hundreds of MB) are left out. The members are
    # named ./<name>, so `--exclude=./in` is anchored: bsdtar matches a pattern against the
    # member name from its start (the pattern needs the leading ./) and up to a / (libarchive's
    # pathmatch with NO_ANCHOR_END), so it also covers ./in/..., but not ./input or ./a/in.
    rr_tmpdir
    local stage="$RR_TMP/stage" w="${RR_REL//\//\\}" rc=0 msg prob
    msg="fetch failed (is there a $RR_LOG_DIR directory? run a build or a run first)"
    if [ "$RR_DRY" != 1 ]; then mkdir -p "$stage/x"; fi
    rr_ssh_cmd "cd /d $w && tar -cf $RR_FETCH_TAR -C $RR_LOG_DIR --exclude=./in --exclude=./rustup --exclude=./cargo ." || rc=$?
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
      rm -rf -- "${stage:?}/x/in" "${stage:?}/x/rustup" "${stage:?}/x/cargo"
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
