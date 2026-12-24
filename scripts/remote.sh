#!/usr/bin/env bash
# Remote checks on a macOS / Windows host (FEAT-0052, docs/design/15-gpu-and-remote.md §3.3).
#
#   scripts/remote.sh [--dry-run] <mac|win> check          tools and free space (changes nothing)
#   scripts/remote.sh [--dry-run] <mac|win> sync           copy the git-tracked files into WORKDIR
#   scripts/remote.sh [--dry-run] <mac|win> build [args]   `cargo build` (default `--workspace`) in WORKDIR
#   scripts/remote.sh [--dry-run] <mac|win> run <cmd...>   run a command in WORKDIR, log to _remote/
#   scripts/remote.sh [--dry-run] <mac|win> fetch          copy _remote/ to docs/artifacts/remote/<side>/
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
# sync) inside it. Test overrides (never needed otherwise):
#   CIRKA_ENV_FILE=<file>   read this file instead of .env
#   CIRKA_REMOTE_STAMP=<s>  the time stamp in the names of the logs
#
# Exit status: 0 done or skipped, 1 failed, 2 wrong usage.

set -euo pipefail

# Character classes below are ASCII ranges; not exported, so ssh never sends it.
LC_ALL=C

RR_LOG_DIR=_remote
RR_TAR=cirka-sync.tar
RR_SSH_OPTS=(-o BatchMode=yes -o ConnectTimeout=15)
RR_RSH="ssh -o BatchMode=yes -o ConnectTimeout=15"
# The PATH of a non-interactive session lacks the usual tool directories.
RR_MAC_PRELUDE='PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"; export PATH'
RR_WIN_PRELUDE='set PATH=%USERPROFILE%\.cargo\bin;%PATH%&& '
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

# A word for cmd.exe: bare when it is made of safe characters, else in double quotes.
# Returns 1 for a character that cannot be quoted safely (" % ! ^, newline, a final \).
rr_wq() {
  local s="$1"
  case "$s" in
    '') printf '""'; return 0 ;;
    *[\"%!^$'\n'$'\r']*) return 1 ;;
    *[!A-Za-z0-9_./:=,+@\\-]*)
      case "$s" in *\\) return 1 ;; esac
      printf '"%s"' "$s"
      ;;
    *) printf '%s' "$s" ;;
  esac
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
commands: check | sync | build [cargo args] | run <cmd...> | fetch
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
    rr_ssh_cmd "${RR_WIN_PRELUDE}ver & cargo --version & rustc --version & clang --version & git --version & tar --version & if exist $w\\ (echo workdir: present & dir /-c $w | findstr /c:\"bytes free\") else (echo workdir: absent)"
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

# $1: log kind (build|run); the rest: the command and its arguments.
rr_logged() {
  local kind="$1" log w a words="" part
  shift
  log="$RR_LOG_DIR/$kind-$RR_STAMP.log"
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
set -o pipefail
EOS
      printf '{%s; } 2>&1 | tee "$L"\n' "$words"
    } | rr_ssh_sh
  else
    w="${RR_REL//\//\\}"
    for a in "$@"; do
      part="$(rr_wq "$a")" || rr_die "an argument has a character that cannot be passed to cmd.exe safely (\" % ! ^ or a newline)"
      words="$words $part"
    done
    local wlog="${log//\//\\}"
    rr_ssh_cmd "${RR_WIN_PRELUDE}cd /d $w && (if not exist $RR_LOG_DIR mkdir $RR_LOG_DIR) && (($words) > $wlog 2>&1 && type $wlog || (type $wlog & exit /b 1))"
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
    rr_exec rsync -a -e "$RR_RSH" "$RR_HOST:$RR_REL/$RR_LOG_DIR/" "$out/" \
      || rr_die "fetch failed (is there a $RR_LOG_DIR directory? run a build or a run first)"
  else
    rr_tmpdir
    local stage="$RR_TMP/stage"
    if [ "$RR_DRY" != 1 ]; then mkdir -p "$stage"; fi
    rr_exec scp -q -r "${RR_SSH_OPTS[@]}" "$RR_HOST:$RR_REL/$RR_LOG_DIR" "$stage/" \
      || rr_die "fetch failed (is there a $RR_LOG_DIR directory? run a build or a run first)"
    if [ "$RR_DRY" = 1 ]; then
      echo "+ cp -R $stage/$RR_LOG_DIR/. $out/"
    else
      cp -R "$stage/$RR_LOG_DIR/." "$out/"
    fi
  fi
  echo "fetch: $RR_SIDE -> docs/artifacts/remote/$RR_SIDE/"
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
    run) if [ $# -eq 0 ]; then rr_usage; return 2; fi ;;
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
  esac
}

# Sourcing the file only defines the functions (the tests call the guards).
if [ "${BASH_SOURCE[0]}" = "$0" ]; then
  rr_main "$@"
fi
