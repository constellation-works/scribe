#!/usr/bin/env bash
# scripts/tests/check-cleanup-branches.sh — cases for scripts/cleanup-branches.sh
# (STD-03 R29: destructive cleanup preserves unrecoverable work; STD-04 R2).
# Each case builds a scratch repository with a linked worktree, runs the script
# with --confirm from the primary checkout, then rebuilds the worktree from the
# saved patches in a fresh checkout and compares index and working tree.
#
# SCRIPT (default: scripts/cleanup-branches.sh) names the script under test, so
# the cases can be run against an older copy to show they fail.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
SCRIPT="${SCRIPT:-$here/cleanup-branches.sh}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

fail=0
n=0
ok() { # ok <what> <command...>
  local what=$1
  shift
  n=$((n + 1))
  if ! "$@" >/dev/null 2>&1; then
    echo "check-cleanup-branches: FAIL: $what" >&2
    fail=1
  fi
}

# new_case <name>: repository $case/repo on agent-main, linked worktree $case/wt.
new_case() {
  case_dir="$work/$1"
  mkdir -p "$case_dir/tmp"
  git init -q -b agent-main "$case_dir/repo"
  git -C "$case_dir/repo" config user.email t@example.invalid
  git -C "$case_dir/repo" config user.name t
  printf 'a0\n' >"$case_dir/repo/a"
  printf 'b0\n' >"$case_dir/repo/b"
  git -C "$case_dir/repo" add a b
  git -C "$case_dir/repo" commit -q -m base
  git -C "$case_dir/repo" worktree add -q -b task/x "$case_dir/wt"
}

# confirm_cleanup: runs the script; sets $patch_dir. Fails unless the script
# either kept the worktree (refused) or reported a patch directory.
confirm_cleanup() {
  local out rc=0
  out=$(cd "$case_dir/repo" && TMPDIR="$case_dir/tmp" "$SCRIPT" --confirm 2>&1) || rc=$?
  patch_dir=$(printf '%s\n' "$out" | sed -n 's/^Dirty worktree patches saved in: //p')
  if [[ -d "$case_dir/wt" ]]; then
    return 0 # refused removal: the work is still there
  fi
  [[ "$rc" -eq 0 && -n "$patch_dir" ]] || { printf '%s\n' "$out" >&2; return 1; }
}

# restore: rebuild the removed worktree from the saved patches into $case_dir/restored.
restore() {
  git -C "$case_dir/repo" worktree add -q --detach "$case_dir/restored" agent-main
  local p
  for p in "$patch_dir"/*.patch; do
    [[ "$p" == *.index.patch ]] || git -C "$case_dir/restored" apply "$p"
  done
  for p in "$patch_dir"/*.index.patch; do
    [[ ! -e "$p" ]] || git -C "$case_dir/restored" apply --cached "$p"
  done
  return 0
}

# --- staged change reversed in the working tree, beside another edit -------
new_case staged-reversed
printf 'staged\n' >"$case_dir/wt/a"
git -C "$case_dir/wt" add a
printf 'a0\n' >"$case_dir/wt/a"
printf 'b1\n' >"$case_dir/wt/b"
ok "staged-reversed: setup is MM a, M b" test "$(git -C "$case_dir/wt" status --porcelain)" = "$(printf 'MM a\n M b')"
ok "staged-reversed: cleanup saves or refuses" confirm_cleanup
if [[ ! -d "$case_dir/wt" ]]; then
  ok "staged-reversed: restore" restore
  ok "staged-reversed: staged content recovered" test "$(git -C "$case_dir/restored" show :a)" = staged
  ok "staged-reversed: working-tree a recovered" test "$(cat "$case_dir/restored/a")" = a0
  ok "staged-reversed: other edit recovered" test "$(cat "$case_dir/restored/b")" = b1
fi

# --- staged change reversed in the working tree, nothing else --------------
new_case staged-only
printf 'staged\n' >"$case_dir/wt/a"
git -C "$case_dir/wt" add a
printf 'a0\n' >"$case_dir/wt/a"
ok "staged-only: cleanup saves or refuses" confirm_cleanup
if [[ ! -d "$case_dir/wt" ]]; then
  ok "staged-only: restore" restore
  ok "staged-only: staged content recovered" test "$(cat "$case_dir/restored/a")" = staged
fi

# --- control: plain staged and unstaged edits stay one patch ----------------
new_case plain
printf 'a1\n' >"$case_dir/wt/a"
git -C "$case_dir/wt" add a
printf 'b1\n' >"$case_dir/wt/b"
printf 'new\n' >"$case_dir/wt/c"
ok "plain: cleanup saves or refuses" confirm_cleanup
if [[ ! -d "$case_dir/wt" ]]; then
  ok "plain: single patch" test "$(ls "$patch_dir" | wc -l)" -eq 1
  ok "plain: restore" restore
  ok "plain: edits recovered" test "$(cat "$case_dir/restored/a")$(cat "$case_dir/restored/b")$(cat "$case_dir/restored/c")" = "a1b1new"
fi

if [[ "$fail" -ne 0 ]]; then
  exit 1
fi
echo "check-cleanup-branches: $n cases passed"
