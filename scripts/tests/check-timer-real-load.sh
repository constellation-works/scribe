#!/usr/bin/env bash
# scripts/tests/check-timer-real-load.sh — cases for the refusal of
# scripts/timer-real-load.sh, which loads a real timer job and so starts only
# on a GitHub-hosted runner, as that runner's own account, with nothing of
# Scribe's in it (STD-04 R2, R25). Each case runs the script with an
# environment of its own and a home folder made for it. The script must exit
# 2, say why, and write nothing into that home folder.
#
# No case can load a job. Where the cases run as a hosted runner's account,
# the one that names a hosted runner has a store in its home folder, and the
# script refuses an account that is in use.
#
# SCRIPT (default: scripts/timer-real-load.sh) names the script under test.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
SCRIPT="${SCRIPT:-$here/timer-real-load.sh}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

if [[ ! -x "$SCRIPT" ]]; then
  echo "check-timer-real-load: script is missing or not executable: $SCRIPT" >&2
  exit 1
fi

fail=0
case_count=0

# refused <what> <said> [NAME=value ...]: with only those variables, the
# script exits 2, its message holds <said>, and the home folder holds what
# it held before.
refused() {
  case_count=$((case_count + 1))
  local what=$1 said=$2 home="$work/home-$case_count" code=0 before
  shift 2
  mkdir -p "$home/.scribe"
  before="$(find "$home" | sort)"
  env -i PATH=/usr/bin:/bin HOME="$home" "$@" "$SCRIPT" /usr/bin/true \
    >"$work/out" 2>&1 || code=$?
  if [[ $code -ne 2 ]]; then
    echo "check-timer-real-load: FAIL: $what: expected exit 2, got $code" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
    return
  fi
  if ! grep -Eq -- "$said" "$work/out"; then
    echo "check-timer-real-load: FAIL: $what: the refusal does not say '$said'" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
  if [[ "$(find "$home" | sort)" != "$before" ]]; then
    echo "check-timer-real-load: FAIL: $what: the home folder was written to" >&2
    fail=1
  fi
}

hosted="runs only on a GitHub-hosted runner"
refused "no runner at all" "$hosted"
refused "GitHub Actions, no kind of runner" "$hosted" GITHUB_ACTIONS=true
refused "a self-hosted runner" "$hosted" GITHUB_ACTIONS=true RUNNER_ENVIRONMENT=self-hosted
refused "a hosted runner's name without GitHub Actions" "$hosted" RUNNER_ENVIRONMENT=github-hosted
refused "GitHub Actions switched off" "$hosted" GITHUB_ACTIONS=false \
  RUNNER_ENVIRONMENT=github-hosted
# A hosted runner by its variables. Another account is refused as such; a
# hosted runner's own account is refused for the store in its home folder.
refused "a hosted runner whose account is another's or in use" \
  "not a hosted runner's|\.scribe exists already" \
  GITHUB_ACTIONS=true RUNNER_ENVIRONMENT=github-hosted

if [[ $fail -ne 0 ]]; then
  exit 1
fi
echo "check-timer-real-load: ok ($case_count cases)"
