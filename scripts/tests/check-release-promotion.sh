#!/usr/bin/env bash
# Exercise the actual documented pre-tag coverage guard and the promotion
# preflight and post-merge guards against local commit graphs (STD-16 R8, R9,
# R10; RELEASING.md step 6).
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# The fixture commits must not inherit the caller's Git configuration or hooks.
for name in ${!GIT_@}; do
  unset "$name"
done
mkdir -p "$work/home" "$work/xdg"
: >"$work/gitconfig"
export HOME="$work/home"
export XDG_CONFIG_HOME="$work/xdg"
export GIT_CONFIG_GLOBAL="$work/gitconfig"
export GIT_CONFIG_NOSYSTEM=1

# Extract only the local preflight; never fetch or push in this test.
awk '/^git merge-base --is-ancestor "\$release" origin\/agent-main &&$/ { found=1 }
     found && /^git push origin / { exit }
     found { sub(/ &&$/, ""); print }' "$root/RELEASING.md" >"$work/lines"
# Restore the AND chain between extracted commands.
sed '$!s/$/ \&\&/' "$work/lines" >"$work/guard"
test "$(wc -l <"$work/guard")" -ge 2
# Bracing ${release} avoids zsh's :r history-modifier expansion in the refspec.
grep -Fxq 'git push origin "${release}:refs/heads/promote/$tag"' "$root/RELEASING.md"

# Extract the post-merge confirmation guard without `git fetch` or placeholder tag.
awk '/^promoted=\$\(git rev-parse --verify '\''origin\/main\^2'\''\) &&$/ { found=1 }
     found && /^```$/ { exit }
     found { print }' "$root/RELEASING.md" >"$work/postcheck"
test "$(wc -l <"$work/postcheck")" -ge 4

# Extract the pre-tag security review coverage guard (step 6) as documented.
printf 'set -eu\n' >"$work/coverage"
awk '/^work=\$\(mktemp -d\)$/ { found=1 }
     found && /^```$/ { exit }
     found { print }' "$root/RELEASING.md" >>"$work/coverage"
grep -Fxq 'echo "security review coverage complete: $range"' "$work/coverage"

git init -q "$work/repo"
cd "$work/repo"
git config user.name Test
git config user.email test@example.invalid
printf 'base\n' >file
git add file
git commit -qm base
base=$(git rev-parse HEAD)
printf 'release\n' >file
git commit -qam release
release=$(git rev-parse HEAD)
git tag -a v0.9.0 -m 'scribe v0.9.0' "$release"
export release
export tag=v0.9.0
git update-ref refs/remotes/origin/agent-main "$release"

check() {
  local expected=$1 label=$2 script=$3 actual=pass
  sh "$script" >"$work/out" 2>&1 || actual=fail
  if [[ "$actual" != "$expected" ]]; then
    echo "release promotion: $label expected $expected, got $actual" >&2
    cat "$work/out" >&2
    exit 1
  fi
}

# R9: A clean fast-forward merge has exactly the release tree.
git update-ref refs/remotes/origin/main "$base"
check pass 'clean equal tree' "$work/guard"

# R9: A clean merge that retains a main-only file has a different tree.
git checkout -q --detach "$base"
printf 'main only\n' >main-only
git add main-only
git commit -qm 'main addition'
git update-ref refs/remotes/origin/main HEAD
check fail 'clean different tree' "$work/guard"

# R9: A modify/delete conflict can still produce the release tree provisionally.
git checkout -q --detach "$base"
git rm -q file
git commit -qm 'main deletion'
git update-ref refs/remotes/origin/main HEAD
if merge_output=$(git merge-tree --write-tree origin/main "$release"); then
  echo 'release promotion: expected a modify/delete conflict' >&2
  exit 1
fi
test "${merge_output%%$'\n'*}" = "$(git rev-parse "$release^{tree}")"
check fail 'conflict with equal provisional tree' "$work/guard"

# R8: A tag commit not on origin/agent-main must be rejected.
git checkout -q --detach "$base"
printf 'unmerged\n' >file
git commit -qam 'off-branch release'
off_branch=$(git rev-parse HEAD)
git update-ref refs/remotes/origin/main "$base"
release="$off_branch" check fail 'tag not on agent-main' "$work/guard"
export release

# R10: Post-merge confirmation passes for a merge commit whose second parent
# is the exact tagged commit and whose tree matches the tag.
git checkout -q --detach "$base"
git merge -q --no-ff --no-edit "$release"
git update-ref refs/remotes/origin/main HEAD
check pass 'merge commit matches tag' "$work/postcheck"

# R10: A squash or fast-forward commit on main has no second parent.
git update-ref refs/remotes/origin/main "$release"
check fail 'non-merge commit on main' "$work/postcheck"

# R10: A merge commit whose second parent is not the tagged commit fails.
git checkout -q --detach "$release"
printf 'later\n' >extra
git add extra
git commit -qm 'later commit'
later=$(git rev-parse HEAD)
git update-ref refs/remotes/origin/agent-main "$later"
git checkout -q --detach "$base"
git merge -q --no-ff --no-edit "$later"
git update-ref refs/remotes/origin/main HEAD
check fail 'merge commit with wrong second parent' "$work/postcheck"

# R10: A merge commit whose tree differs from the tag fails even when the
# second parent equals the tagged commit.
git update-ref refs/remotes/origin/agent-main "$release"
git checkout -q --detach "$base"
printf 'extra\n' >extra-on-main
git add extra-on-main
git commit -qm 'main drift'
git merge -q --no-ff --no-edit "$release"
git update-ref refs/remotes/origin/main HEAD
check fail 'merge commit with differing tree' "$work/postcheck"

# Step 6: security review coverage from a verified baseline to the exact
# candidate. The graph is base - c1 - merge(c2, side) - c3 - c4, where side is
# a manual landing outside any pull request and c4 advances past the candidate.
git checkout -q --detach "$base"
for name in c1 side c2 c3 c4; do
  if [[ "$name" == side ]]; then
    git checkout -q --detach "$c1"
  elif [[ "$name" == c2 ]]; then
    git checkout -q --detach "$c1"
    git merge -q --no-ff --no-edit -m 'manual landing' "$side"
    c2=$(git rev-parse HEAD)
    continue
  fi
  printf '%s\n' "$name" >"$name"
  git add "$name"
  git commit -qm "$name"
  printf -v "$name" '%s' "$(git rev-parse HEAD)"
done
git checkout -q --detach "$c2"
printf 'unrelated\n' >unrelated
git add unrelated
git commit -qm 'off the candidate'
off=$(git rev-parse HEAD)
export candidate baseline ledger
ledger="$work/ledger"

cover() {
  local expected=$1 label=$2
  shift 2
  printf '%s\n' "$@" >"$ledger"
  check "$expected" "coverage: $label" "$work/coverage"
}

candidate=$c3 baseline=$base cover pass 'contiguous ranges' \
  "$base $c1 ORB-1" "$c1 $c3 ORB-2"
candidate=$c3 baseline=$base cover fail 'gap at the manual landing' \
  "$base $c1 ORB-1" "$c2 $c3 ORB-2"
candidate=$c3 baseline=$base cover fail 'unfinished review left out' \
  "$base $c2 ORB-1"
candidate=$c3 baseline='' cover fail 'no baseline with ranges only' \
  "$base $c3 ORB-1"
candidate=$c3 baseline='' cover pass 'no baseline with a full review' \
  "full $c3 ORB-1"
candidate=$c3 baseline=$off cover fail 'baseline off the candidate' \
  "$c2 $c3 ORB-1"
candidate=$c3 baseline=$base cover fail 'review head past the candidate' \
  "$base $c4 ORB-1"
candidate=$c4 baseline=$base cover fail 'advanced head reopens the check' \
  "$base $c3 ORB-1"
candidate=$c4 baseline=$base cover pass 'advanced head reviewed again' \
  "$base $c3 ORB-1" "$c3 $c4 ORB-2"
candidate=$c3 baseline=$base cover fail 'blank ledger' '' ' '

# The last ledger line counts with or without its newline (ORB-40401).
printf '%s\n%s' "$base $c1 ORB-1" "$c1 $c3 ORB-2" >"$ledger"
candidate=$c3 baseline=$base check pass 'coverage: last range has no newline' "$work/coverage"
printf '%s' "full $c3 ORB-1" >"$ledger"
candidate=$c3 baseline='' check pass 'coverage: full line has no newline' "$work/coverage"
: >"$ledger"
candidate=$c3 baseline=$base check fail 'coverage: empty ledger' "$work/coverage"

echo 'release promotion: all cases passed'
