#!/usr/bin/env bash
# Load the timer's job with the real launchd or systemd and report what the
# service manager does with it (docs/design/worker/2_design.md §2).
#
#   scripts/timer-real-load.sh SCRIBE
#       SCRIBE is a release build of scribe. It is copied out of its build
#       folder and run as an installed scribe: with the account's own HOME, a
#       throwaway store under /tmp, an invented sign-in and a shell script in
#       the provider's place. No provider is called.
#
# The cases. What each one saw is printed as a SEEN line and appended to
# $GITHUB_STEP_SUMMARY, because the design quotes it:
#   A  `summaries on` has the job loaded, and the service manager starts the
#      worker at the next fifth minute with HOME, the recorded paths and the
#      stop signal not ignored.
#   B  `summaries on` again while a worker is in a call: ten times with
#      launchd, which once refused the job right after it had answered the
#      unloading, and three times with systemd.
#   C  `scribe init` that finds another version's job while a worker is in a
#      call, and then `summaries off` and at once `summaries on` while a
#      worker is in a call.
#   D  `summaries off` while a worker is in a call.
#   E  `summaries on` once more: a worker that the job starts writes the
#      summaries, and `summaries off` leaves nothing.
#   F  Nothing of Scribe's is loaded or left, also when a step failed.
# B, C and D each say what became of the worker, its counted call, its
# provider and its working folder.
#
# It starts only on a GitHub-hosted runner, as that runner's own account and
# with nothing of Scribe's or Claude Code's in it: it loads a real job into
# the account's session, and a developer's machine is no place for that.
#
# Pass: exit 0 and a final PASS line. Fail: non-zero with the failing check.
# A refusal to start exits 2.
set -euo pipefail

LABEL="works.constellation.scribe.work"
CHATS=(
  "5d1c0b7e-2f4a-4c39-8e61-0a9b8c7d6e01"
  "5d1c0b7e-2f4a-4c39-8e61-0a9b8c7d6e02"
  "5d1c0b7e-2f4a-4c39-8e61-0a9b8c7d6e03"
)
# An invented sign-in: the shape of a token, and no account behind it.
TOKEN="sk-ant-oat01-invented-for-tests-0123456789abcdefghij"
DEFINED="by graduate to level 4 I mean a crew that merges without review"
MERGES="Level 4 crews merge their own pull requests"
ANSWERED="$MERGES after green CI."
# How long the stand-in for the provider holds a call: shorter than the five
# minutes a worker gives one, and a number no other process sleeps for.
HELD=241
SIGTERM_BIT=$((1 << 14))

refuse() {
  echo "timer-real-load: $*" >&2
  exit 2
}

# Never on a developer's machine. A hosted runner says so in ways that no
# shell has by accident, and its account has no Scribe and no Claude Code.
if [[ "${GITHUB_ACTIONS:-}" != true || "${RUNNER_ENVIRONMENT:-}" != github-hosted ]]; then
  refuse "this loads a real timer job; it runs only on a GitHub-hosted runner"
fi
if [[ "$(id -un)" != runner ]]; then
  refuse "the account is not a hosted runner's"
fi
if [[ $# -ne 1 || ! -x "$1" ]]; then
  refuse "usage: $0 SCRIBE"
fi

case "$(uname -s)" in
  Darwin)
    KIND=launchd
    JOB_FILES=("$HOME/Library/LaunchAgents/$LABEL.plist")
    STAMP=""
    ;;
  Linux)
    KIND=systemd
    JOB_FILES=(
      "$HOME/.config/systemd/user/scribe-work.service"
      "$HOME/.config/systemd/user/scribe-work.timer"
    )
    STAMP="$HOME/.local/share/systemd/timers/stamp-scribe-work.timer"
    ;;
  *)
    refuse "no service manager is known here"
    ;;
esac

ACCOUNT="$(id -u)"
NAME="$(id -un)"
PROJECT="$HOME/.claude/projects/-scribe-real-load"
for path in "${JOB_FILES[@]}" "$HOME/.scribe" "$HOME/.claude"; do
  if [[ -e "$path" || -L "$path" ]]; then
    refuse "$path exists already; this account is in use"
  fi
done

# Under /tmp: outside the home folder, which a run must not see. The
# physical path, since macOS reaches /tmp through a link.
TOP="$(cd "$(mktemp -d /tmp/scribe-real-load.XXXXXX)" && pwd -P)"
SCRIBE="$TOP/installed/scribe"
ROOT="$TOP/store"
PROVIDER="$TOP/provider/claude"
TRUSTED="$TOP/trust/invented.pem"
LINGERED=0
ANSWER=""

# What a user's shell gives scribe: who they are and, on Linux, where
# systemd's user manager is reached.
SHELL_ENV=("HOME=$HOME" "USER=$NAME" "LOGNAME=$NAME" "SCRIBE_ROOT=$ROOT")
if [[ "$KIND" == systemd ]]; then
  export XDG_RUNTIME_DIR="/run/user/$ACCOUNT"
  export DBUS_SESSION_BUS_ADDRESS="unix:path=$XDG_RUNTIME_DIR/bus"
  SHELL_ENV+=(
    "XDG_RUNTIME_DIR=$XDG_RUNTIME_DIR"
    "DBUS_SESSION_BUS_ADDRESS=$DBUS_SESSION_BUS_ADDRESS"
  )
fi

# One line of what was seen, for the log and for the run's summary.
seen() {
  echo "SEEN: $*"
  if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
    echo "- $*" >>"$GITHUB_STEP_SUMMARY"
  fi
}

heading() {
  echo
  echo "== $*"
  if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
    printf '\n### %s\n\n' "$*" >>"$GITHUB_STEP_SUMMARY"
  fi
}

# The installed scribe as a user's shell runs it, with the provider's
# stand-in on PATH. Its stdin is this function's.
scribe_reading() {
  env -i "${SHELL_ENV[@]}" PATH="$TOP/provider:/usr/bin:/bin" SSL_CERT_FILE="$TRUSTED" \
    "$SCRIBE" "$@"
}

scribe() {
  scribe_reading "$@" </dev/null
}

# One field of the JSON on stdin, by its path: `field worker.calls_today`.
field() {
  python3 -c '
import json
import sys

try:
    found = json.load(sys.stdin)
except ValueError:
    print("unreadable")
    sys.exit(0)
for name in sys.argv[1].split("."):
    found = found.get(name) if isinstance(found, dict) else None
print(found if isinstance(found, str) else json.dumps(found))
' "$1"
}

loaded() {
  if [[ "$KIND" == launchd ]]; then
    launchctl print "gui/$ACCOUNT/$LABEL" >/dev/null 2>&1
  else
    systemctl --user is-active --quiet scribe-work.timer
  fi
}

# Whether a time of day (HH:MM:SS) is a fifth minute as a service manager
# keeps one: from 5 seconds before it, because ps reckons a start from the
# boot time and can give it a second early, to 65 seconds after it, because
# systemd starts a timer's unit within a minute of its time.
at_a_fifth_minute() {
  local clock="$1" minute second offset
  minute="${clock#*:}"
  minute="${minute%%:*}"
  second="${clock##*:}"
  offset=$(((10#$minute * 60 + 10#$second) % 300))
  ((offset >= 295 || offset <= 65))
}

# The process id of the worker that the service manager runs, or nothing.
worker() {
  local found
  if [[ "$KIND" == launchd ]]; then
    found="$(launchctl print "gui/$ACCOUNT/$LABEL" 2>/dev/null |
      awk '$1 == "pid" && $2 == "=" { print $3 }' || true)"
  else
    found="$(systemctl --user show scribe-work.service -p MainPID --value 2>/dev/null || true)"
  fi
  if [[ -n "$found" && "$found" != 0 ]]; then
    echo "$found"
  fi
}

# The processes of the provider's stand-in, on one line.
providers() {
  pgrep -f "$PROVIDER" | tr '\n' ' ' || true
}

alive() {
  kill -0 "$1" 2>/dev/null
}

gone() {
  ! alive "$1"
}

in_a_call() {
  [[ -n "$(worker)" && -n "$(providers)" ]]
}

no_worker() {
  [[ -z "$(worker)" ]]
}

no_provider() {
  [[ -z "$(providers)" ]]
}

# No worker runs and no chat waits for its summary.
nothing_waits() {
  no_worker && [[ "$(scribe status --json | field waiting)" == 0 ]]
}

# Whether a call was counted since the day's count was the one given.
called_since() {
  [[ "$(scribe status --json | field worker.calls_today)" != "$1" ]]
}

# Wait until the command holds, at most so many seconds.
wait_for() {
  local limit=$1
  shift
  local waited=0
  until "$@"; do
    if ((waited >= limit)); then
      return 1
    fi
    sleep 1
    waited=$((waited + 1))
  done
}

# What the service manager and scribe say of the job, for a failure's log.
diagnose() {
  set +e
  echo "-- status"
  scribe status --json
  echo "-- the job"
  if [[ "$KIND" == launchd ]]; then
    launchctl print "gui/$ACCOUNT/$LABEL"
  else
    systemctl --user status scribe-work.timer scribe-work.service --no-pager
    journalctl --user -u scribe-work.service -n 60 --no-pager
  fi
  echo "-- processes"
  pgrep -fl "scribe-real-load"
  set -e
}

fail() {
  echo "FAIL: $*" >&2
  diagnose >&2
  exit 1
}

# The stand-in: it reads the request, holds the call so many seconds and
# answers as `claude --output-format json` does.
provider_answers_after() {
  cat >"$PROVIDER.next" <<EOF
#!/bin/sh
request=\$(cat)
sleep $1
printf '%s\n' '$ANSWER'
EOF
  chmod 700 "$PROVIDER.next"
  mv "$PROVIDER.next" "$PROVIDER"
}

# End what is left of a stand-in whose worker is gone: its shell and the
# sleep under it. A provider runs in a group of its own; this script's group
# is never signalled.
end_providers() {
  local own group
  own="$(ps -o pgid= -p $$ | tr -d ' ')"
  for process in $(providers); do
    group="$(ps -o pgid= -p "$process" 2>/dev/null | tr -d ' ')"
    if [[ -n "$group" && "$group" != "$own" ]]; then
      kill -KILL -- "-$group" 2>/dev/null || true
    fi
    kill -KILL "$process" 2>/dev/null || true
  done
  pkill -KILL -f "^sleep $HELD\$" 2>/dev/null || true
}

# Have the service manager start the loaded job now, as it does at a fifth
# minute.
start_now() {
  if [[ "$KIND" == launchd ]]; then
    launchctl kickstart "gui/$ACCOUNT/$LABEL" || true
  else
    systemctl --user start --no-block scribe-work.service
  fi
}

# Have a worker in a call: the stand-in holding, the job started by the
# service manager. A worker that is in one already is taken as it is.
worker_in_a_call() {
  provider_answers_after "$HELD"
  if [[ -n "$(worker)" ]] && wait_for 30 in_a_call; then
    return
  fi
  wait_for 30 no_worker || fail "a worker runs and reaches no call"
  end_providers
  start_now
  wait_for 90 in_a_call || fail "no worker reached a call within 90s of its start"
}

# The working folders on record, and whether each is still there.
folders() {
  local records=0 folder
  for record in "$ROOT"/runs/*; do
    if [[ ! -e "$record" ]]; then
      continue
    fi
    records=$((records + 1))
    folder="$(field path <"$record")"
    if [[ -e "$folder" ]]; then
      seen "a working folder is on record and exists: $folder"
    else
      seen "a working folder is on record and is gone: $folder"
    fi
  done
  if ((records == 0)); then
    seen "no working folder is on record"
  fi
}

# What became, within so many seconds, of the worker and the provider that
# were in a call, and of what the worker keeps: the day's calls, its last
# end, the folders on record.
what_became_of() {
  local was=$1 running=$2 limit=$3 waited=0 left="" status
  LEFT=""
  while ((waited < limit)) && alive "$was"; do
    sleep 1
    waited=$((waited + 1))
  done
  if alive "$was"; then
    seen "the worker (process $was) still runs ${limit}s later"
  else
    seen "the worker (process $was) ended within ${waited}s"
  fi
  for process in $running; do
    if alive "$process"; then
      left="$left $process"
    fi
  done
  LEFT="$left"
  if [[ -n "$left" ]]; then
    seen "of the provider's processes ($running) these still run:$left"
  else
    seen "none of the provider's processes ($running) is left"
  fi
  status="$(scribe status --json)"
  seen "calls counted today: $(field worker.calls_today <<<"$status")"
  seen "the last end on record: $(field worker.last_end <<<"$status")"
  folders
  if gone "$was"; then
    end_providers
  fi
}

# What a load did to the worker that was in a call, as section 2 of the
# worker's design says it for each service manager: launchd ends the worker
# and its provider, and the working folder stays on record; systemd leaves
# both running. On both the call stays counted and no other is.
after_a_load() {
  local was=$1 running=$2 counted=$3 now
  if [[ "$KIND" == launchd ]]; then
    gone "$was" || fail "launchd left the worker running through the load"
    [[ -z "$LEFT" ]] || fail "the provider outlived the worker that launchd ended:$LEFT"
    compgen -G "$ROOT/runs/*" >/dev/null ||
      fail "no working folder is on record after launchd ended its worker"
  else
    alive "$was" || fail "systemd ended the worker at the load"
    [[ "$LEFT" == " ${running% }" ]] || fail "a process of the provider ended at the load"
  fi
  now="$(scribe status --json | field worker.calls_today)"
  [[ "$now" == "$counted" ]] || fail "the day's count went from $counted to $now at the load"
}

# The ignored signals of a process, as a number.
ignored() {
  if [[ "$KIND" == systemd ]]; then
    echo $((16#$(awk '$1 == "SigIgn:" { print $2 }' "/proc/$1/status")))
  else
    echo $((16#$("$TOP/sigstate" "$1")))
  fi
}

# One variable of a process's environment.
variable() {
  if [[ "$KIND" == systemd ]]; then
    tr '\0' '\n' <"/proc/$1/environ" | sed -n "s/^$2=//p"
  else
    ps eww -o command= -p "$1" | tr ' ' '\n' | sed -n "s/^$2=//p"
  fi
}

# What systemd still holds of the job once scribe has removed it.
systemd_keeps() {
  local units
  units="$(systemctl --user list-units --all --no-legend --plain 'scribe-work*' |
    awk '{ print $1 "(" $3 "/" $4 ")" }' | tr '\n' ' ')"
  if [[ -n "$units" ]]; then
    seen "systemd still lists in memory: $units"
  fi
  if [[ -e "$STAMP" ]]; then
    seen "systemd keeps the timer's stamp file: $STAMP," \
      "$(stat -c '%s bytes, modified %y' "$STAMP")"
  fi
}

# Whatever happened: nothing of Scribe's stays loaded or written. The
# program's own `summaries off` first, then by hand, so that a fault in
# either leaves nothing behind.
cleanup() {
  local status=$? left=0
  set +e
  trap - EXIT
  heading "F: nothing is loaded or left"
  if [[ -x "$SCRIBE" && -d "$ROOT" ]]; then
    scribe summaries off >/dev/null 2>&1
    for record in "$ROOT"/runs/*; do
      if [[ -e "$record" ]]; then
        folder="$(field path <"$record")"
        if [[ "$(basename "$folder")" == scribe-run-* ]]; then
          rm -rf "$folder"
        fi
      fi
    done
  fi
  if [[ "$KIND" == launchd ]]; then
    launchctl bootout "gui/$ACCOUNT/$LABEL" 2>/dev/null
  else
    systemctl --user disable --now scribe-work.timer 2>/dev/null
    systemctl --user stop scribe-work.service 2>/dev/null
  fi
  rm -f "${JOB_FILES[@]}"
  if [[ "$KIND" == systemd ]]; then
    if [[ -e "$STAMP" ]]; then
      rm -f "$STAMP"
      seen "this script removed the stamp file that systemd keeps: $STAMP"
    fi
    systemctl --user daemon-reload
    systemctl --user reset-failed 'scribe-work*' 2>/dev/null
  fi
  end_providers
  pkill -KILL -f "$SCRIBE" 2>/dev/null
  rm -rf "$TOP" "$HOME/.claude"

  if loaded; then
    echo "FAIL: the job is still loaded" >&2
    left=1
  fi
  if [[ "$KIND" == systemd ]]; then
    if systemctl --user list-unit-files --no-legend 'scribe-work*' | grep -q .; then
      echo "FAIL: systemd still knows a unit file of Scribe's" >&2
      left=1
    fi
    if ((LINGERED == 1)); then
      sudo loginctl disable-linger "$NAME"
    fi
  fi
  for path in "${JOB_FILES[@]}" "$STAMP" "$TOP" "$HOME/.claude" "$HOME/.scribe"; do
    if [[ -n "$path" && (-e "$path" || -L "$path") ]]; then
      echo "FAIL: $path is left" >&2
      left=1
    fi
  done
  if compgen -G "${TMPDIR:-/tmp}/scribe-run-*" >/dev/null ||
    compgen -G "/tmp/scribe-run-*" >/dev/null; then
    echo "FAIL: a working folder is left" >&2
    left=1
  fi
  if pgrep -f "scribe-real-load" >/dev/null; then
    echo "FAIL: a process of this run is left" >&2
    left=1
  fi
  if ((left == 0)); then
    seen "no job is loaded; no job file, store, transcript, working folder or process is left"
  fi
  if ((status == 0 && left == 0)); then
    echo "PASS"
    exit 0
  fi
  exit $((status == 0 ? 1 : status))
}
trap cleanup EXIT

heading "Setup"
mkdir -p "$TOP/installed" "$TOP/provider" "$TOP/trust" "$TOP/work" "$TOP/project" "$TOP/init"
cp "$1" "$SCRIBE"
printf 'invented\n' >"$TRUSTED"
printf '#!/bin/sh\nexit 0\n' >"$TOP/init/claude"
chmod 700 "$TOP/init/claude"
if [[ "$KIND" == launchd ]]; then
  # macOS shows no ignored signals through ps; the kernel's own table does.
  cat >"$TOP/sigstate.c" <<'C'
#include <stdio.h>
#include <stdlib.h>
#include <sys/sysctl.h>

int main(int argc, char **argv) {
    if (argc != 2) {
        return 2;
    }
    int mib[4] = {CTL_KERN, KERN_PROC, KERN_PROC_PID, atoi(argv[1])};
    struct kinfo_proc found;
    size_t size = sizeof found;
    if (sysctl(mib, 4, &found, &size, NULL, 0) != 0 || size == 0) {
        return 1;
    }
    printf("%08x\n", found.kp_proc.p_sigignore);
    return 0;
}
C
  cc -o "$TOP/sigstate" "$TOP/sigstate.c"
else
  # A hosted runner's account has no session of its own. Lingering gives it
  # systemd's user manager, as a login would.
  if [[ ! -e "/var/lib/systemd/linger/$NAME" ]]; then
    sudo loginctl enable-linger "$NAME"
    LINGERED=1
  fi
  wait_for 60 systemctl --user show-environment >/dev/null 2>&1 ||
    fail "systemd's user manager does not answer"
fi
seen "$(uname -sr), $KIND, $("$SCRIBE" --version)"

ANSWER="$(
  python3 - "$DEFINED" "$MERGES" <<'PY'
import json
import sys

body = {
    "title": "Defining crew levels",
    "summary": "The operator defined what level 4 means for crews.",
    "goals": "Name the crew levels.",
    "open": None,
    "new": [
        {
            "starts_at": "u-1",
            "heading": "Crew levels",
            "text": "Level 4 is defined.",
            "topics": [],
            "related": [],
        }
    ],
    "next": ["write it into the routing doc"],
    "topics": ["crew-routing"],
    "related": [],
    "terms": [
        {"term": "graduate to level 4", "said": sys.argv[1], "message": "u-1"},
        {"term": "level 4 crew", "said": sys.argv[2], "message": "a-1"},
    ],
}
record = {
    "type": "result",
    "subtype": "success",
    "is_error": False,
    "result": "",
    "structured_output": body,
}
printed = json.dumps(record)
if "'" in printed:
    sys.exit("the answer holds a quote the stand-in cannot print")
print(printed)
PY
)"
provider_answers_after "$HELD"

# Three recorded chats, each due a summary: a worker that is ended in a call
# leaves its chat due, and one whose call is answered goes on to the next.
mkdir -p "$PROJECT"
for chat in "${CHATS[@]}"; do
  python3 - "$PROJECT/$chat.jsonl" "Crews. $DEFINED." "$ANSWERED" <<'PY'
import json
import sys

with open(sys.argv[1], "w") as out:
    for kind, name, text in [("user", "u-1", sys.argv[2]), ("assistant", "a-1", sys.argv[3])]:
        line = {
            "type": kind,
            "uuid": name,
            "timestamp": "2026-11-03T06:00:00Z",
            "cwd": "/nonexistent/work/scribe",
            "message": {"role": kind, "content": text},
        }
        out.write(json.dumps(line) + "\n")
PY
  chmod 600 "$PROJECT/$chat.jsonl"
  python3 -c '
import json
import sys

print(json.dumps({
    "session_id": sys.argv[1],
    "transcript_path": sys.argv[2],
    "cwd": sys.argv[3],
    "permission_mode": "default",
    "hook_event_name": "UserPromptSubmit",
    "prompt": "/scribe on",
}))
' "$chat" "$PROJECT/$chat.jsonl" "$TOP/work" | scribe_reading hook user-prompt-submit
  echo
done
mkdir -m 700 "$ROOT/sign-in"
(umask 077 && printf '%s\n' "$TOKEN" >"$ROOT/sign-in/claude-code")

heading "A: summaries on, and the worker the service manager starts"
switched="$(scribe summaries on --yes --json)" || fail "summaries on failed: $switched"
echo "$switched"
[[ "$(field timer.state <<<"$switched")" == loaded ]] || fail "the job was not loaded"
[[ "$(field recorded.launcher <<<"$switched")" == "$PROVIDER" ]] ||
  fail "the recorded launcher is not the stand-in"
loaded || fail "the service manager does not have the job"
for path in "${JOB_FILES[@]}"; do
  [[ -f "$path" ]] || fail "$path was not written"
  echo "-- $path"
  cat "$path"
done
code=0
if [[ "$KIND" == launchd ]]; then
  plutil -lint "${JOB_FILES[0]}" || code=$?
  seen "plutil -lint exits $code on the job's file"
else
  systemd-analyze --user verify "${JOB_FILES[@]}" || code=$?
  seen "systemd-analyze verify exits $code on the units"
  systemctl --user is-enabled --quiet scribe-work.timer || fail "the timer is not enabled"
  systemctl --user list-timers scribe-work.timer --no-pager
fi
seen "summaries on exits 0 and the job is loaded, at $(date -u +%H:%M:%S)"
# A job that started its worker at the load would not wait for a fifth
# minute. In a fifth minute itself the two cannot be told apart.
sleep 3
if [[ -n "$(worker)" ]] && ! at_a_fifth_minute "$(date +%H:%M:%S)"; then
  fail "a worker runs right after the load, outside a fifth minute"
fi

echo "waiting for the next fifth minute, at $(date -u +%H:%M:%S)Z"
wait_for 400 in_a_call || fail "no worker was in a call within 400s of the load"
first="$(worker)"
started="$(ps -ww -o lstart= -p "$first" | awk '{ print $4 }')"
seen "the service manager started the worker (process $first) at $started"
if [[ "$KIND" == systemd ]]; then
  seen "systemd: $(systemctl --user show scribe-work.service -p ExecMainStartTimestamp)"
  seen "systemd: $(systemctl --user show scribe-work.timer -p LastTriggerUSec)"
fi
at_a_fifth_minute "$started" || fail "the worker did not start at a fifth minute"

line="$(ps -ww -o args= -p "$first")"
[[ "$line" == "$SCRIBE --root $ROOT work"* ]] || fail "the worker runs as: $line"
home="$(variable "$first" HOME)"
[[ "$home" == "$HOME" ]] || fail "the worker's HOME is '$home', not $HOME"
[[ "$(variable "$first" SSL_CERT_FILE)" == "$TRUSTED" ]] ||
  fail "the worker lacks the recorded SSL_CERT_FILE"
[[ "$(variable "$first" PATH)" == /usr/bin:/bin ]] ||
  fail "the worker's PATH is '$(variable "$first" PATH)'"
seen "the worker runs this scribe on this store with HOME=$home," \
  "the recorded SSL_CERT_FILE and PATH=/usr/bin:/bin"
if (($(ignored "$first") & SIGTERM_BIT)); then
  fail "the worker was started with the stop signal ignored"
fi
seen "the stop signal is not ignored in the worker"
status="$(scribe status --json)"
echo "$status"
[[ "$(field worker.running <<<"$status")" != null ]] || fail "status shows no running worker"
[[ "$(field worker.timer.state <<<"$status")" == installed ]] ||
  fail "status does not show the job as installed"

# launchd answers an unloading before the old job is gone and refuses the
# new one until then. One run in thirteen loads showed it, so the load is
# repeated often enough to meet it again.
if [[ "$KIND" == launchd ]]; then
  ROUNDS=10
else
  ROUNDS=3
fi
for ((round = 1; round <= ROUNDS; round++)); do
  heading "B$round: summaries on again while a worker is in a call"
  worker_in_a_call
  was="$(worker)"
  running="$(providers)"
  counted="$(scribe status --json | field worker.calls_today)"
  code=0
  again="$(scribe summaries on --yes --json 2>"$TOP/told")" || code=$?
  echo "$again"
  cat "$TOP/told"
  seen "summaries on exits $code, timer: $(field timer <<<"$again")"
  what_became_of "$was" "$running" 15
  ((code == 0)) || fail "summaries on again failed while a worker was in a call"
  [[ "$(field timer.state <<<"$again")" == loaded ]] || fail "the job was not loaded again"
  loaded || fail "the job is not loaded after summaries on again"
  seen "the job is loaded afterwards"
  after_a_load "$was" "$running" "$counted"
done

heading "C: an init that finds another version's job while a worker is in a call"
worker_in_a_call
was="$(worker)"
running="$(providers)"
counted="$(scribe status --json | field worker.calls_today)"
if [[ "$KIND" == launchd ]]; then
  echo "<!-- another version -->" >>"${JOB_FILES[0]}"
else
  echo "# another version" >>"${JOB_FILES[0]}"
fi
code=0
init="$(env -i "${SHELL_ENV[@]}" PATH="$TOP/init:/usr/bin:/bin" "$SCRIBE" \
  --provider claude-code --json init --target "$TOP/project" </dev/null 2>"$TOP/told")" || code=$?
echo "$init"
cat "$TOP/told"
seen "init exits $code, timer: $(field timer <<<"$init")"
what_became_of "$was" "$running" 15
((code == 0)) || fail "init failed"
[[ "$(field timer.state <<<"$init")" == loaded ]] || fail "init did not load the job again"
if grep -q "another version" "${JOB_FILES[0]}"; then
  fail "the job's file was not written again"
fi
loaded || fail "the job is not loaded after init"
seen "the job's file is this scribe's again and the job is loaded"
after_a_load "$was" "$running" "$counted"

heading "C2: summaries off and at once on again while a worker is in a call"
worker_in_a_call
was="$(worker)"
running="$(providers)"
code=0
scribe summaries off --json >"$TOP/off" 2>"$TOP/told" || code=$?
# No command and no wait between the two: the job that off unloaded may
# still be ending when on offers the new one.
again_code=0
again="$(scribe summaries on --yes --json 2>>"$TOP/told")" || again_code=$?
cat "$TOP/off"
echo "$again"
cat "$TOP/told"
seen "summaries off exits $code, and summaries on right behind it exits $again_code," \
  "timer: $(field timer <<<"$again")"
what_became_of "$was" "$running" 30
((code == 0)) || fail "summaries off failed before the on"
((again_code == 0)) || fail "summaries on failed right after summaries off"
[[ "$(field timer.state <<<"$again")" == loaded ]] ||
  fail "the job was not loaded right after summaries off"
loaded || fail "the job is not loaded after summaries off and on"
seen "the job is loaded afterwards"

heading "D: summaries off while a worker is in a call"
worker_in_a_call
was="$(worker)"
running="$(providers)"
code=0
off="$(scribe summaries off --json 2>"$TOP/told")" || code=$?
echo "$off"
cat "$TOP/told"
seen "summaries off exits $code, timer: $(field timer <<<"$off")"
what_became_of "$was" "$running" 30
((code == 0)) || fail "summaries off failed"
wait_for 20 no_provider || fail "the provider still runs after summaries off"
gone "$was" || fail "the worker still runs after summaries off"
if loaded; then
  fail "the job is still loaded after summaries off"
fi
for path in "${JOB_FILES[@]}"; do
  [[ ! -e "$path" ]] || fail "$path is left after summaries off"
done
if compgen -G "$ROOT/runs/*" >/dev/null; then
  fail "a working folder is still on record after summaries off"
fi
seen "no job, no job file, no provider, no worker and no working folder on record is left"
if [[ "$KIND" == systemd ]]; then
  systemd_keeps
fi

heading "E: summaries on once more, and the summaries a worker of the job writes"
provider_answers_after 1
if [[ "$KIND" == systemd && -e "$STAMP" ]]; then
  # systemd kept the timer's stamp through the off: the time the timer last
  # ran out. Let a fifth minute pass with the job removed, so that the timer
  # has missed one when it is loaded again.
  past=$((300 - $(date +%s) % 300 + 5))
  echo "waiting ${past}s for a fifth minute to pass with the job removed"
  sleep "$past"
  seen "a fifth minute passed with the job removed and the stamp kept," \
    "at $(date -u +%H:%M:%S)"
fi
switched="$(scribe summaries on --yes --json)" || fail "summaries on failed: $switched"
[[ "$(field timer.state <<<"$switched")" == loaded ]] || fail "the job was not loaded"
counted="$(scribe status --json | field worker.calls_today)"
if wait_for 20 called_since "$counted"; then
  seen "a worker made a call by itself within 20s of the load, at $(date -u +%H:%M:%S)"
else
  seen "no worker made a call by itself within 20s of the load, at $(date -u +%H:%M:%S)"
fi
for attempt in 1 2 3 4 5 6; do
  if nothing_waits; then
    break
  fi
  if no_worker; then
    start_now
  fi
  wait_for 60 nothing_waits || echo "attempt $attempt: a chat still waits"
done
status="$(scribe status --json)"
echo "$status"
[[ "$(field problem <<<"$status")" == null ]] || fail "status reports a problem"
[[ "$(field last_success <<<"$status")" != null ]] || fail "no summary was written"
[[ "$(field waiting <<<"$status")" == 0 ]] || fail "a chat still waits for its summary"
seen "the job's worker wrote every chat's summary;" \
  "calls counted today: $(field worker.calls_today <<<"$status")"
folders
code=0
off="$(scribe summaries off --json 2>"$TOP/told")" || code=$?
echo "$off"
cat "$TOP/told"
((code == 0)) || fail "the last summaries off failed"
if loaded; then
  fail "the job is still loaded after the last summaries off"
fi
seen "summaries off exits 0 and the job is unloaded and removed"
if [[ "$KIND" == systemd ]]; then
  systemd_keeps
fi
