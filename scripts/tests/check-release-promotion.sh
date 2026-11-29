#!/usr/bin/env bash
# Exercise the actual documented guard against local commit graphs.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
work="$(mktemp -d)"
trap 'rm -r "$work"' EXIT

# The fixture commits must not inherit the caller's Git configuration or hooks.
for name in ${!GIT_@}; do
  unset "$name"
done
mkdir -p "$work/home" "$work/xdg"
: > "$work/gitconfig"
export HOME="$work/home"
export XDG_CONFIG_HOME="$work/xdg"
export GIT_CONFIG_GLOBAL="$work/gitconfig"
export GIT_CONFIG_NOSYSTEM=1

# Extract only the local preflight; never fetch or push in this test.
awk '/^git merge-base --is-ancestor "\$release" origin\/agent-main &&$/ { found=1 }
     found && /^git push origin / { exit }
     found { sub(/ &&$/, ""); print }' "$root/RELEASING.md" > "$work/lines"
# Restore the AND chain between extracted commands.
sed '$!s/$/ \&\&/' "$work/lines" > "$work/guard"
test "$(wc -l < "$work/guard")" -ge 2

git init -q "$work/repo"
cd "$work/repo"
git config user.name Test
git config user.email test@example.invalid
printf 'base\n' > file
git add file
git commit -qm base
base=$(git rev-parse HEAD)
printf 'release\n' > file
git commit -qam release
release=$(git rev-parse HEAD)
export release
git update-ref refs/remotes/origin/agent-main "$release"

check() {
  local expected=$1 label=$2 actual=pass
  sh "$work/guard" > "$work/out" 2>&1 || actual=fail
  if [[ "$actual" != "$expected" ]]; then
    echo "release promotion: $label expected $expected, got $actual" >&2
    cat "$work/out" >&2
    exit 1
  fi
}

# A clean fast-forward merge has exactly the release tree.
git update-ref refs/remotes/origin/main "$base"
check pass 'clean equal tree'

# A clean merge that retains a main-only file has a different tree.
git checkout -q --detach "$base"
printf 'main only\n' > main-only
git add main-only
git commit -qm 'main addition'
git update-ref refs/remotes/origin/main HEAD
check fail 'clean different tree'

# A modify/delete conflict can still produce the release tree provisionally.
git checkout -q --detach "$base"
git rm -q file
git commit -qm 'main deletion'
git update-ref refs/remotes/origin/main HEAD
if merge_output=$(git merge-tree --write-tree origin/main "$release"); then
  echo 'release promotion: expected a modify/delete conflict' >&2
  exit 1
fi
test "${merge_output%%$'\n'*}" = "$(git rev-parse "$release^{tree}")"
check fail 'conflict with equal provisional tree'
echo 'release promotion: all cases passed'
