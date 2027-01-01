#!/usr/bin/env bash
# scripts/tests/check-gate.sh — cases for the repository gates and clippy boundaries
# (STD-04 R2: each gate fix comes with a case that fails without it). Each
# case builds a small fixture tree in a temporary directory and runs a gate
# on it with the tree as its root: a broken tree must fail and its clean twin
# must pass, so a case cannot pass on a gate that refuses everything.
#
# GATES (default: scripts/) names the directory holding the gates under
# test, so the cases can be run against an older copy to show they fail.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
GATES="${GATES:-$here}"
REPO_ROOT="${REPO_ROOT:-$(cd "$GATES/.." && pwd)}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

fail=0
case_count=0

# expect <pass|fail> <gate> <tree> <what>
expect() {
  case_count=$((case_count + 1))
  local got=pass
  "$GATES/$2" "$3" >"$work/out" 2>&1 || got=fail
  if [[ "$got" != "$1" ]]; then
    echo "check-gate: FAIL: $2 on $4: expected $1, got $got" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
}

# The date guard compares real Git trees with a fixed UTC day.
# Full CI exports a SHA from the outer checkout, absent in the fixture.
unset DOC_UPDATED_DATE_BASE
date_tree="$work/doc-dates"
mkdir -p "$date_tree/docs"
git -C "$date_tree" init -q
git -C "$date_tree" config user.email fixture@example.invalid
git -C "$date_tree" config user.name Fixture
cat >"$date_tree/docs/example.md" <<'DOC'
---
type: guide
created_date: 2026-01-01
updated_date: 2026-01-02
last_validated: 2026-01-02
---
Original.
DOC
mkdir -p "$date_tree/docs/standards/example"
cp "$date_tree/docs/example.md" "$date_tree/docs/standards/example/STD.md"
git -C "$date_tree" add .
git -C "$date_tree" commit -qm base

date_expect() { # date_expect <pass|fail> <description> [diagnostic]
  local got=pass
  case_count=$((case_count + 1))
  local date_args=(--today "${date_today:-2026-01-03}")
  if [[ -z "${DOC_UPDATED_DATE_BASE+x}" ]]; then
    date_args+=(--base HEAD)
  fi
  (cd "$date_tree" && python3 -I "$GATES/check-doc-updated-date.py" \
    "${date_args[@]}") >"$work/out" 2>&1 || got=fail
  if [[ "$got" != "$1" ]] || { [[ -n "${3:-}" ]] && ! grep -Fq "$3" "$work/out"; }; then
    echo "check-gate: FAIL: doc date $2: expected $1 and ${3:-no diagnostic}, got $got" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
}

date_expect pass "unchanged document"
printf 'Edit.\n' >>"$date_tree/docs/example.md"
date_expect fail "stale content" \
  "docs/example.md: stale updated_date (base 2026-01-02, current 2026-01-02)"
sed -i.bak 's/updated_date: 2026-01-02/updated_date: 2026-01-03/' "$date_tree/docs/example.md"
date_expect pass "advanced date"
date_today=2026-01-04 date_expect pass "date advanced before UTC midnight"
sed -i.bak 's/updated_date: 2026-01-03/updated_date: 2026-01-01/' "$date_tree/docs/example.md"
date_expect fail "backwards date" "docs/example.md: stale updated_date"
sed -i.bak 's/updated_date: 2026-01-01/updated_date: 2026-01-03/' "$date_tree/docs/example.md"
git -C "$date_tree" add docs/example.md
git -C "$date_tree" commit -qm advance
printf 'Same day.\n' >>"$date_tree/docs/example.md"
date_expect pass "same-day re-edit"
git -C "$date_tree" checkout -- docs/example.md
sed -i.bak 's/last_validated: 2026-01-02/last_validated: 2026-01-03/' "$date_tree/docs/example.md"
date_today=2026-01-04 date_expect pass "validation date only"
sed -i.bak 's/created_date: 2026-01-01/created_date: 2026-01-02/' "$date_tree/docs/example.md"
date_expect fail "changed creation date" "docs/example.md: created_date"
git -C "$date_tree" checkout -- docs/example.md
for legacy in created updated last_updated; do
  {
    printf '%s\n' '---' "$legacy: 2026-01-03"
    git -C "$date_tree" show HEAD:docs/example.md | tail -n +2
  } >"$date_tree/docs/example.md"
  date_expect fail "legacy $legacy" "docs/example.md: legacy frontmatter key $legacy"
  git -C "$date_tree" checkout -- docs/example.md
  printf '%s\n' '---' "$legacy: 2026-01-03" '---' >"$date_tree/legacy.md"
  date_expect fail "legacy $legacy alone" "legacy.md: legacy frontmatter key $legacy"
done
rm "$date_tree/legacy.md"
sed -i.bak 's/^updated_date:/updated:/' "$date_tree/docs/example.md"
date_expect fail "renamed date" "docs/example.md: legacy frontmatter key updated"
git -C "$date_tree" checkout -- docs/example.md
sed -i.bak '/^created_date:/d' "$date_tree/docs/example.md"
date_expect fail "removed created_date" \
  "docs/example.md: missing frontmatter key created_date"
git -C "$date_tree" checkout -- docs/example.md
sed -i.bak '/^updated_date:/d' "$date_tree/docs/example.md"
date_expect fail "removed updated_date" \
  "docs/example.md: missing frontmatter key updated_date"
git -C "$date_tree" checkout -- docs/example.md
printf 'Original.\n' >"$date_tree/docs/example.md"
date_expect fail "removed frontmatter" \
  "docs/example.md: missing frontmatter key created_date"
date_expect fail "removed frontmatter names updated_date" \
  "docs/example.md: missing frontmatter key updated_date"
git -C "$date_tree" checkout -- docs/example.md
printf 'Vendor edit.\n' >>"$date_tree/docs/standards/example/STD.md"
date_expect pass "vendored standards keep upstream dates"
git -C "$date_tree" checkout -- docs/standards/example/STD.md
printf '%s\n' '---' 'type: guide' '---' 'No dates.' >"$date_tree/docs/no-dates.md"
date_expect pass "document without date frontmatter"

# Check the full CI step itself. The docs-only step also sets this variable.
case_count=$((case_count + 1))
full_step=$(sed -n '/^      - run: bash \.github\/test-cost\.sh$/,/^      - /p' \
  "$REPO_ROOT/.github/workflows/ci.yml")
event_base='${{ github.event.pull_request.base.sha || github.event.before }}'
if ! grep -Fxq "          DOC_UPDATED_DATE_BASE: $event_base" <<<"$full_step"; then
  echo "check-gate: FAIL: full CI must pass the event base to the date guard" >&2
  fail=1
fi

ci_date_expect() { # ci_date_expect <event> <base> <pass|fail> <description> [diagnostic]
  CI=true GITHUB_EVENT_NAME="$1" GITHUB_BASE_REF="" DOC_UPDATED_DATE_BASE="$2" \
    date_today=2026-01-04 date_expect "${@:3}"
}

# The first commit edits a dated document. The Rust change in the second
# forces full CI, where the remote tracking ref already names HEAD.
push_base=$(git -C "$date_tree" rev-parse HEAD)
printf 'Earlier edit.\n' >>"$date_tree/docs/example.md"
GIT_AUTHOR_DATE="2026-01-04T02:00:00Z" GIT_COMMITTER_DATE="2026-01-04T02:00:00Z" \
  git -C "$date_tree" commit -qm edit -- docs/example.md
printf 'fn main() {}\n' >"$date_tree/build.rs"
git -C "$date_tree" add .
GIT_AUTHOR_DATE="2026-01-04T03:00:00Z" GIT_COMMITTER_DATE="2026-01-04T03:00:00Z" \
  git -C "$date_tree" commit -qm second
git -C "$date_tree" update-ref refs/remotes/origin/agent-main HEAD
stale_date="docs/example.md: stale updated_date"
ci_date_expect push "$push_base" fail "push with stale first edit" "$stale_date"
ci_date_expect push invalid fail "invalid push base" \
  "DOC_UPDATED_DATE_BASE must name a nonzero commit SHA"
invalid_base="DOC_UPDATED_DATE_BASE must name a nonzero commit SHA"
ci_date_expect push "" fail "push with empty base" "$invalid_base"
ci_date_expect pull_request "" fail "pull request with empty base" "$invalid_base"
ci_date_expect pull_request "$(printf '%040d' 0)" fail "pull request with zero base" \
  "$invalid_base"
ci_date_expect workflow_dispatch "$(printf '%040d' 0)" fail "manual run with zero base" \
  "$invalid_base"

# With no prior tip, compare a branch ahead of agent-main to its merge base.
git -C "$date_tree" update-ref refs/remotes/origin/agent-main "$push_base"
ci_date_expect push "$(printf '%040d' 0)" fail "new branch" "$stale_date"
ci_date_expect workflow_dispatch "" fail "manual run" "$stale_date"

sed -i.bak 's/updated_date: 2026-01-03/updated_date: 2026-01-04/' "$date_tree/docs/example.md"
git -C "$date_tree" add .
GIT_AUTHOR_DATE="2026-01-04T04:00:00Z" GIT_COMMITTER_DATE="2026-01-04T04:00:00Z" \
  git -C "$date_tree" commit -qm corrected
git -C "$date_tree" update-ref refs/remotes/origin/agent-main HEAD
ci_date_expect push "$push_base" pass "push with current date"

# Controlled invalid date check.
sed -i.bak 's/updated_date: 2026-01-04/updated_date: not-a-date/' "$date_tree/docs/example.md"
date_expect fail "invalid updated_date" \
  "docs/example.md: invalid updated_date (base '2026-01-04', current 'not-a-date')"
git -C "$date_tree" checkout -- docs/example.md

# Content-edit evidence across UTC midnight, squash integration, merges, and metadata edits.
midnight_expect() { # midnight_expect <repo> <base> <today> <pass|fail> <desc> [diagnostic]
  local got=pass
  case_count=$((case_count + 1))
  (cd "$1" && python3 -I "$GATES/check-doc-updated-date.py" \
    --base "$2" --today "$3") >"$work/out" 2>&1 || got=fail
  if [[ "$got" != "$4" ]] || { [[ -n "${6:-}" ]] && ! grep -Fq "$6" "$work/out"; }; then
    echo "check-gate: FAIL: midnight doc date $5: expected $4 and ${6:-no diagnostic}, got $got" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
}

new_date_repo() { # new_date_repo <dir>
  mkdir -p "$1/docs"
  git -C "$1" init -q -b main
  git -C "$1" config user.email fixture@example.invalid
  git -C "$1" config user.name Fixture
  cat >"$1/docs/page.md" <<'DOC'
---
type: guide
created_date: 2026-12-01
updated_date: 2026-12-30
last_validated: 2026-12-30
---
Line one.
Line two.
Line three.
Line four.
DOC
  git -C "$1" add docs/page.md
  GIT_AUTHOR_DATE="2026-12-30T15:00:00-08:00" GIT_COMMITTER_DATE="2026-12-30T15:00:00-08:00" \
    git -C "$1" commit -qm base
}

# Same Dec 30 edit checked before and after UTC midnight, plus metadata-only follow-up.
dec_repo="$work/doc-dates-midnight"
new_date_repo "$dec_repo"
dec_base=$(git -C "$dec_repo" rev-parse HEAD)
sed -i.bak 's/Line one\./Line one edited./' "$dec_repo/docs/page.md"
GIT_AUTHOR_DATE="2026-12-30T23:30:00Z" GIT_COMMITTER_DATE="2026-12-30T23:30:00Z" \
  git -C "$dec_repo" commit -qm "dec 30 edit" -- docs/page.md
midnight_expect "$dec_repo" "$dec_base" 2026-12-30 pass "Dec 30 commit checked Dec 30"
midnight_expect "$dec_repo" "$dec_base" 2026-12-31 pass "Dec 30 commit checked Dec 31"
midnight_expect "$dec_repo" "$dec_base" 2027-01-05 pass "Dec 30 commit checked days later"

# Dec 31 metadata-only edit (uncommitted and committed) preserves the Dec 30 edit date.
sed -i.bak 's/last_validated: 2026-12-30/last_validated: 2026-12-31/' "$dec_repo/docs/page.md"
midnight_expect "$dec_repo" "$dec_base" 2026-12-31 pass \
  "Dec 30 content edit with uncommitted Dec 31 metadata-only edit"
GIT_AUTHOR_DATE="2026-12-31T02:00:00Z" GIT_COMMITTER_DATE="2026-12-31T02:00:00Z" \
  git -C "$dec_repo" commit -qm "dec 31 metadata" -- docs/page.md
midnight_expect "$dec_repo" "$dec_base" 2026-12-31 pass \
  "Dec 30 content edit with committed Dec 31 metadata-only edit"

# Uncommitted Dec 31 content edit on top of committed Dec 30 edit falls back to --today.
printf 'Uncommitted Dec 31.\n' >>"$dec_repo/docs/page.md"
midnight_expect "$dec_repo" "$dec_base" 2026-12-31 fail \
  "Dec 31 uncommitted content edit on top of Dec 30 commit" \
  "docs/page.md: stale updated_date (base 2026-12-30, current 2026-12-30)"
git -C "$dec_repo" checkout -- docs/page.md

# Committed Dec 31 content edit retaining Dec 30 fails even if checked with --today 2026-12-30.
printf 'Committed Dec 31.\n' >>"$dec_repo/docs/page.md"
GIT_AUTHOR_DATE="2026-12-31T00:15:00Z" GIT_COMMITTER_DATE="2026-12-31T00:15:00Z" \
  git -C "$dec_repo" commit -qm "dec 31 edit" -- docs/page.md
midnight_expect "$dec_repo" "$dec_base" 2026-12-31 fail \
  "Dec 31 commit retaining Dec 30 fails on Dec 31" \
  "docs/page.md: stale updated_date (base 2026-12-30, current 2026-12-30)"
midnight_expect "$dec_repo" "$dec_base" 2026-12-30 fail \
  "Dec 31 commit retaining Dec 30 fails regardless of --today" \
  "docs/page.md: stale updated_date (base 2026-12-30, current 2026-12-30)"

# Shallow clone: the Dec 31 metadata-only tip is a shallow boundary commit with
# no parents in the log, so the gate counts its author date conservatively
# instead of falling back to --today, and fails; the full-history twin passes.
shallow_repo="$work/doc-dates-shallow"
new_date_repo "$shallow_repo"
shallow_base=$(git -C "$shallow_repo" rev-parse HEAD)
sed -i.bak 's/Line one\./Line one shallow./' "$shallow_repo/docs/page.md"
GIT_AUTHOR_DATE="2026-12-30T23:30:00Z" GIT_COMMITTER_DATE="2026-12-30T23:30:00Z" \
  git -C "$shallow_repo" commit -qm "dec 30 edit" -- docs/page.md
sed -i.bak 's/last_validated: 2026-12-30/last_validated: 2026-12-31/' \
  "$shallow_repo/docs/page.md"
GIT_AUTHOR_DATE="2026-12-31T02:00:00Z" GIT_COMMITTER_DATE="2026-12-31T02:00:00Z" \
  git -C "$shallow_repo" commit -qm "dec 31 metadata" -- docs/page.md
midnight_expect "$shallow_repo" "$shallow_base" 2026-12-30 pass \
  "full history ignores Dec 31 metadata-only commit in shallow twin"
shallow_clone="$work/doc-dates-shallow-clone"
git clone -q --depth 1 "file://$shallow_repo" "$shallow_clone"
git -C "$shallow_clone" fetch -q --depth 1 origin "$shallow_base"
midnight_expect "$shallow_clone" "$shallow_base" 2026-12-30 fail \
  "shallow boundary commit counts its Dec 31 author date" \
  "docs/page.md: stale updated_date (base 2026-12-30, current 2026-12-30)"

# Squash integration preserving the Dec 30 author date (not GitHub's default squash dates)
# passes when committed on Dec 31.
squash_repo="$work/doc-dates-squash"
new_date_repo "$squash_repo"
squash_base=$(git -C "$squash_repo" rev-parse HEAD)
git -C "$squash_repo" checkout -q -b topic
sed -i.bak 's/Line one\./Line one squashed./' "$squash_repo/docs/page.md"
GIT_AUTHOR_DATE="2026-12-30T23:00:00Z" GIT_COMMITTER_DATE="2026-12-30T23:00:00Z" \
  git -C "$squash_repo" commit -qm "topic edit" -- docs/page.md
git -C "$squash_repo" checkout -q main
git -C "$squash_repo" merge -q --squash topic
GIT_AUTHOR_DATE="2026-12-30T23:00:00Z" GIT_COMMITTER_DATE="2026-12-31T01:00:00Z" \
  git -C "$squash_repo" commit -qm "squash integration"
midnight_expect "$squash_repo" "$squash_base" 2026-12-31 pass \
  "Dec 30 squash integration preserving author date"

# GitHub squash merge on a later author-local day records the merge time as both author and
# committer date and discards branch commits. A same-day re-edit of a document already dated
# Dec 30 passes on the PR branch and fails the push run on main conservatively.
gh_squash_repo="$work/doc-dates-gh-squash"
new_date_repo "$gh_squash_repo"
gh_squash_base=$(git -C "$gh_squash_repo" rev-parse HEAD)
git -C "$gh_squash_repo" checkout -q -b topic
sed -i.bak 's/Line one\./Line one gh squash./' "$gh_squash_repo/docs/page.md"
GIT_AUTHOR_DATE="2026-12-30T15:42:16-08:00" GIT_COMMITTER_DATE="2026-12-30T15:42:16-08:00" \
  git -C "$gh_squash_repo" commit -qm "topic dec 30 edit" -- docs/page.md
midnight_expect "$gh_squash_repo" "$gh_squash_base" 2026-12-31 pass \
  "PR branch of Dec 30 re-edit checked on Dec 31"
git -C "$gh_squash_repo" checkout -q main
git -C "$gh_squash_repo" merge -q --squash topic
GIT_COMMITTER_NAME="GitHub" GIT_COMMITTER_EMAIL="noreply@github.com" \
  GIT_AUTHOR_DATE="2026-12-31T15:53:44-08:00" GIT_COMMITTER_DATE="2026-12-31T15:53:44-08:00" \
  git -C "$gh_squash_repo" commit -qm "github squash merge (#1721)"
midnight_expect "$gh_squash_repo" "$gh_squash_base" 2026-12-31 fail \
  "GitHub squash merge on later author-local day fails conservatively" \
  "docs/page.md: stale updated_date (base 2026-12-30, current 2026-12-30)"

# Timezone-crossing squash commit matching #1707 (Dec 30 PST == Dec 31 UTC).
tz_repo="$work/doc-dates-tz-squash"
new_date_repo "$tz_repo"
tz_base=$(git -C "$tz_repo" rev-parse HEAD)
sed -i.bak 's/Line one\./Line one tz squash./' "$tz_repo/docs/page.md"
GIT_AUTHOR_DATE="2026-12-30T16:13:20-08:00" GIT_COMMITTER_DATE="2026-12-30T16:13:20-08:00" \
  git -C "$tz_repo" commit -qm "tz squash (#1707)" -- docs/page.md
midnight_expect "$tz_repo" "$tz_base" 2026-12-31 pass \
  "Dec 30 author-local squash commit after UTC midnight"

# Squash commit whose author date itself is Dec 31 fails conservatively.
squash_late_repo="$work/doc-dates-squash-late"
new_date_repo "$squash_late_repo"
squash_late_base=$(git -C "$squash_late_repo" rev-parse HEAD)
sed -i.bak 's/Line one\./Line one dec 31./' "$squash_late_repo/docs/page.md"
GIT_AUTHOR_DATE="2026-12-31T10:00:00Z" GIT_COMMITTER_DATE="2026-12-31T10:00:00Z" \
  git -C "$squash_late_repo" commit -qm "late squash" -- docs/page.md
midnight_expect "$squash_late_repo" "$squash_late_base" 2026-12-31 fail \
  "Dec 31 author-dated squash commit fails conservatively" \
  "docs/page.md: stale updated_date (base 2026-12-30, current 2026-12-30)"

# Clean --no-ff merge and clean 3-way auto-merge on Dec 31 pass; manual conflict edit fails.
merge_repo="$work/doc-dates-merge"
new_date_repo "$merge_repo"
merge_base=$(git -C "$merge_repo" rev-parse HEAD)
git -C "$merge_repo" checkout -q -b branch-a
sed -i.bak 's/Line one\./Line one from A./' "$merge_repo/docs/page.md"
GIT_AUTHOR_DATE="2026-12-30T22:00:00Z" GIT_COMMITTER_DATE="2026-12-30T22:00:00Z" \
  git -C "$merge_repo" commit -qm "branch-a dec 30" -- docs/page.md
git -C "$merge_repo" checkout -q main
GIT_AUTHOR_DATE="2026-12-31T01:00:00Z" GIT_COMMITTER_DATE="2026-12-31T01:00:00Z" \
  git -C "$merge_repo" merge -q --no-ff -m "clean merge" branch-a
midnight_expect "$merge_repo" "$merge_base" 2026-12-31 pass \
  "clean --no-ff merge on Dec 31 of Dec 30 edit"

auto_merge_repo="$work/doc-dates-auto-merge"
new_date_repo "$auto_merge_repo"
auto_merge_base=$(git -C "$auto_merge_repo" rev-parse HEAD)
git -C "$auto_merge_repo" checkout -q -b side
sed -i.bak 's/Line four\./Line four from side./' "$auto_merge_repo/docs/page.md"
GIT_AUTHOR_DATE="2026-12-30T22:00:00Z" GIT_COMMITTER_DATE="2026-12-30T22:00:00Z" \
  git -C "$auto_merge_repo" commit -qm "side dec 30" -- docs/page.md
git -C "$auto_merge_repo" checkout -q main
sed -i.bak 's/Line one\./Line one from main./' "$auto_merge_repo/docs/page.md"
GIT_AUTHOR_DATE="2026-12-30T22:30:00Z" GIT_COMMITTER_DATE="2026-12-30T22:30:00Z" \
  git -C "$auto_merge_repo" commit -qm "main dec 30" -- docs/page.md
GIT_AUTHOR_DATE="2026-12-31T01:00:00Z" GIT_COMMITTER_DATE="2026-12-31T01:00:00Z" \
  git -C "$auto_merge_repo" merge -q --no-ff -m "auto merge" side
midnight_expect "$auto_merge_repo" "$auto_merge_base" 2026-12-31 pass \
  "clean 3-way auto-merge on Dec 31 of two Dec 30 edits"

conflict_repo="$work/doc-dates-conflict-merge"
new_date_repo "$conflict_repo"
conflict_base=$(git -C "$conflict_repo" rev-parse HEAD)
git -C "$conflict_repo" checkout -q -b conflict-side
sed -i.bak 's/Line one\./Line one side./' "$conflict_repo/docs/page.md"
GIT_AUTHOR_DATE="2026-12-30T22:00:00Z" GIT_COMMITTER_DATE="2026-12-30T22:00:00Z" \
  git -C "$conflict_repo" commit -qm "side dec 30" -- docs/page.md
git -C "$conflict_repo" checkout -q main
sed -i.bak 's/Line one\./Line one main./' "$conflict_repo/docs/page.md"
GIT_AUTHOR_DATE="2026-12-30T22:30:00Z" GIT_COMMITTER_DATE="2026-12-30T22:30:00Z" \
  git -C "$conflict_repo" commit -qm "main dec 30" -- docs/page.md
git -C "$conflict_repo" merge -q --no-commit conflict-side >/dev/null 2>&1 || true
cat >"$conflict_repo/docs/page.md" <<'DOC'
---
type: guide
created_date: 2026-12-01
updated_date: 2026-12-30
last_validated: 2026-12-30
---
Line one resolved dec 31.
Line two.
Line three.
Line four.
DOC
git -C "$conflict_repo" add docs/page.md
GIT_AUTHOR_DATE="2026-12-31T01:00:00Z" GIT_COMMITTER_DATE="2026-12-31T01:00:00Z" \
  git -C "$conflict_repo" commit -qm "resolve conflict dec 31"
midnight_expect "$conflict_repo" "$conflict_base" 2026-12-31 fail \
  "merge commit introducing new content on Dec 31 fails" \
  "docs/page.md: stale updated_date (base 2026-12-30, current 2026-12-30)"

meta_merge_repo="$work/doc-dates-meta-merge"
new_date_repo "$meta_merge_repo"
meta_merge_base=$(git -C "$meta_merge_repo" rev-parse HEAD)
git -C "$meta_merge_repo" checkout -q -b meta-side
sed -i.bak 's/last_validated: 2026-12-30/last_validated: 2026-12-29/' \
  "$meta_merge_repo/docs/page.md"
sed -i.bak 's/Line four\./Line four meta-side./' "$meta_merge_repo/docs/page.md"
GIT_AUTHOR_DATE="2026-12-30T22:00:00Z" GIT_COMMITTER_DATE="2026-12-30T22:00:00Z" \
  git -C "$meta_merge_repo" commit -qm "meta-side dec 30" -- docs/page.md
git -C "$meta_merge_repo" checkout -q main
sed -i.bak 's/last_validated: 2026-12-30/last_validated: 2026-12-30a/' \
  "$meta_merge_repo/docs/page.md"
sed -i.bak 's/Line one\./Line one meta-main./' "$meta_merge_repo/docs/page.md"
GIT_AUTHOR_DATE="2026-12-30T22:30:00Z" GIT_COMMITTER_DATE="2026-12-30T22:30:00Z" \
  git -C "$meta_merge_repo" commit -qm "meta-main dec 30" -- docs/page.md
git -C "$meta_merge_repo" merge -q --no-commit meta-side >/dev/null 2>&1 || true
cat >"$meta_merge_repo/docs/page.md" <<'DOC'
---
type: guide
created_date: 2026-12-01
updated_date: 2026-12-30
last_validated: 2026-12-31
---
Line one meta-main.
Line two.
Line three.
Line four meta-side.
DOC
git -C "$meta_merge_repo" add docs/page.md
GIT_AUTHOR_DATE="2026-12-31T01:00:00Z" GIT_COMMITTER_DATE="2026-12-31T01:00:00Z" \
  git -C "$meta_merge_repo" commit -qm "resolve metadata only dec 31"
midnight_expect "$meta_merge_repo" "$meta_merge_base" 2026-12-31 pass \
  "merge commit resolving only last_validated on Dec 31 passes"

# --- check-architecture-map.sh: STD-02 R43 survives a non-bash invocation --
architecture_map_tree() { # architecture_map_tree <root>
  mkdir -p "$1/scripts" "$1/crates/fixture/src"
  cp "$GATES/check-architecture-map.sh" "$1/scripts/"
  cat >"$1/Cargo.toml" <<'TOML'
[workspace]
members = ["crates/fixture"]
resolver = "2"
TOML
  cat >"$1/crates/fixture/Cargo.toml" <<'TOML'
[package]
name = "fixture"
version = "0.1.0"
edition = "2024"
TOML
  printf '//! Fixture crate.\n' >"$1/crates/fixture/src/lib.rs"
}

architecture_map_expect() { # architecture_map_expect <pass|fail> <shell> <root> <what>
  case_count=$((case_count + 1))
  local got=pass
  "$2" "$3/scripts/check-architecture-map.sh" >"$work/out" 2>&1 || got=fail
  if [[ "$got" != "$1" ]]; then
    echo "check-gate: FAIL: check-architecture-map.sh via $2 on $4: expected $1, got $got" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
}

architecture_map_bad="$work/architecture-map-bad"
architecture_map_tree "$architecture_map_bad"
printf '# Architecture map fixture\n' >"$architecture_map_bad/ARCHITECTURE.md"
architecture_map_expect fail bash "$architecture_map_bad" "a broken map under bash"
if ! grep -Fq 'crate `fixture`' "$work/out"; then
  echo "check-gate: FAIL: architecture-map broken fixture lacks its missing-crate diagnostic" >&2
  fail=1
fi
architecture_map_expect fail sh "$architecture_map_bad" "a broken map under sh"
if grep -Fq 'architecture-map: no crates' "$work/out" ||
  grep -Fq 'architecture-map: ok' "$work/out"; then
  echo "check-gate: FAIL: architecture-map via sh reported success without checking the fixture" >&2
  fail=1
fi
architecture_map_non_bash_shell=
for candidate in /bin/dash /usr/bin/dash /bin/zsh /usr/bin/zsh; do
  if [[ -x "$candidate" ]] && "$candidate" -c 'test -z "${BASH_VERSION:-}"'; then
    architecture_map_non_bash_shell="$candidate"
    break
  fi
done
if [[ -z "$architecture_map_non_bash_shell" ]]; then
  echo "check-gate: FAIL: no non-Bash shell available to verify architecture-map bash guard" >&2
  fail=1
else
  case_count=$((case_count + 1))
  architecture_map_no_bash=pass
  /usr/bin/env -u BASH_VERSION PATH="$work/no-bash" "$architecture_map_non_bash_shell" \
    "$architecture_map_bad/scripts/check-architecture-map.sh" >"$work/out" 2>&1 ||
    architecture_map_no_bash=fail
  if [[ "$architecture_map_no_bash" != fail ]] ||
    ! grep -Fq 'architecture-map: cannot run: bash not found' "$work/out"; then
    echo "check-gate: FAIL: architecture-map reported success when bash re-exec was unavailable" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
fi

architecture_map_clean="$work/architecture-map-clean"
architecture_map_tree "$architecture_map_clean"
printf '## `fixture` — Fixture crate\n' >"$architecture_map_clean/ARCHITECTURE.md"
architecture_map_expect pass bash "$architecture_map_clean" "a clean map under bash"
architecture_map_expect pass sh "$architecture_map_clean" "a clean map under sh"

# Crate-root leading //! headers: path spans must resolve. Fences, placeholders
# and lines after the header are not claims.
root_docs_ok="$work/architecture-map-root-docs-ok"
architecture_map_tree "$root_docs_ok"
mkdir -p "$root_docs_ok/crates/fixture/src/store"
printf 'kept\n' >"$root_docs_ok/crates/fixture/only-crate.toml"
printf '//! Store module.\n' >"$root_docs_ok/crates/fixture/src/store/mod.rs"
cat >"$root_docs_ok/ARCHITECTURE.md" <<'MD'
## `fixture` — Fixture crate

`store/`
MD
cat >"$root_docs_ok/crates/fixture/src/lib.rs" <<'RS'
//! Fixture crate. See `lib.rs`, `store/` and `only-crate.toml`.
//!
//! ```text
//! `db/memory`
//! `db/archive`
//! ```
//!
//! Placeholders `<missing>/gone.rs`, `db/*` and `$root/store.rs` stay unchecked.
//! The repo root holds `ARCHITECTURE.md`.

// Later comments are outside the header: `db/memory`.
//! `db/archive`
RS
printf '//! Binary. See `main.rs` and `crates/fixture/src/lib.rs`.\n' \
  >"$root_docs_ok/crates/fixture/src/main.rs"
architecture_map_expect pass bash "$root_docs_ok" \
  "crate-root //! headers whose paths exist"
if grep -Fq 'db/memory' "$work/out" || grep -Fq 'db/archive' "$work/out"; then
  echo "check-gate: FAIL: crate-root doc check reported a fenced or non-leading path" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

root_docs_bad="$work/architecture-map-root-docs-bad"
architecture_map_tree "$root_docs_bad"
printf '## `fixture` — Fixture crate\n' >"$root_docs_bad/ARCHITECTURE.md"
cat >"$root_docs_bad/crates/fixture/src/lib.rs" <<'RS'
//! Fixture crate. See `lib.rs`.
//! Rows live in `db/memory`.
RS
cat >"$root_docs_bad/crates/fixture/src/main.rs" <<'RS'
//! Binary. See `main.rs`.
//! Archives live in `db/archive`.
RS
architecture_map_expect fail bash "$root_docs_bad" \
  "crate-root //! headers naming db/memory and db/archive"
root_docs_lib='crates/fixture/src/lib.rs:2: crate root names `db/memory`, which does not exist'
root_docs_main='crates/fixture/src/main.rs:2: crate root names `db/archive`, which does not exist'
if ! grep -Fq "$root_docs_lib" "$work/out"; then
  echo "check-gate: FAIL: crate-root doc check lacks the lib.rs db/memory diagnostic" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi
if ! grep -Fq "$root_docs_main" "$work/out"; then
  echo "check-gate: FAIL: crate-root doc check lacks the main.rs db/archive diagnostic" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi
if grep -Fq 'names `lib.rs`' "$work/out" || grep -Fq 'names `main.rs`' "$work/out"; then
  echo "check-gate: FAIL: crate-root doc check rejected a path that exists" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

# Crate-root fences: a closing fence must match the opening character, be at
# least as long, and carry no info string (STD-04 R13). Absent paths inside
# backtick, tilde, and longer fenced examples stay unchecked.
root_docs_fences_ok="$work/architecture-map-root-docs-fences-ok"
architecture_map_tree "$root_docs_fences_ok"
printf '## `fixture` — Fixture crate\n' >"$root_docs_fences_ok/ARCHITECTURE.md"
cat >"$root_docs_fences_ok/crates/fixture/src/lib.rs" <<'RS'
//! Fixture crate. See `lib.rs`.
//! ~~~text
//! `examples/missing.rs`
//! ~~~
//! ~~~~
//! ```
//! `examples/missing.rs`
//! ~~~~
//! ````text
//! ```
//! `examples/missing.rs`
//! ````
//! ```text
//! ```text
//! `examples/missing.rs`
//! ```
//! The root holds `lib.rs`.
RS
architecture_map_expect pass bash "$root_docs_fences_ok" \
  "crate-root //! headers with tilde, longer, and info-string fence cases"
if grep -Fq 'examples/missing.rs' "$work/out"; then
  echo "check-gate: FAIL: crate-root fence check reported a path inside a fenced example" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

# A shorter delimiter inside a longer fence does not close it, so prose after
# the real closing fence is checked again and names its file and line.
root_docs_fences_bad="$work/architecture-map-root-docs-fences-bad"
architecture_map_tree "$root_docs_fences_bad"
printf '## `fixture` — Fixture crate\n' >"$root_docs_fences_bad/ARCHITECTURE.md"
cat >"$root_docs_fences_bad/crates/fixture/src/lib.rs" <<'RS'
//! Fixture crate. See `lib.rs`.
//! ````text
//! ```
//! `examples/missing.rs`
//! ````
//! Rows live in `db/memory.rs`.
RS
architecture_map_expect fail bash "$root_docs_fences_bad" \
  "crate-root //! prose after a longer fence naming db/memory.rs"
root_docs_fences_diag='crates/fixture/src/lib.rs:6: crate root names `db/memory.rs`,'
root_docs_fences_diag+=" which does not exist"
if ! grep -Fq "$root_docs_fences_diag" "$work/out"; then
  echo "check-gate: FAIL: crate-root fence check lacks the db/memory.rs diagnostic" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi
if grep -Fq 'examples/missing.rs' "$work/out"; then
  echo "check-gate: FAIL: crate-root fence check reported a path inside the longer fence" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

# Multi-crate split architecture map (STD-09 R21, R23): root ARCHITECTURE.md
# defers to docs/architecture/README.md and docs/architecture/<crate>.md.
arch_split_tree() { # arch_split_tree <name>
  local root="$work/$1"
  mkdir -p "$root/scripts" "$root/docs/architecture" \
    "$root/crates/alpha/src" "$root/crates/beta/src"
  cp "$GATES/check-architecture-map.sh" "$root/scripts/"
  cat >"$root/Cargo.toml" <<'TOML'
[workspace]
members = ["crates/alpha", "crates/beta"]
resolver = "2"
TOML
  printf '[package]\nname = "alpha"\nversion = "0.1.0"\nedition = "2024"\n' \
    >"$root/crates/alpha/Cargo.toml"
  printf '[package]\nname = "beta"\nversion = "0.1.0"\nedition = "2024"\n' \
    >"$root/crates/beta/Cargo.toml"
  printf '//! Alpha crate.\npub mod core;\n' >"$root/crates/alpha/src/lib.rs"
  printf '//! Alpha core module.\n' >"$root/crates/alpha/src/core.rs"
  printf '//! Beta crate.\n' >"$root/crates/beta/src/lib.rs"
  cat >"$root/ARCHITECTURE.md" <<'MD'
# Architecture
- [alpha](docs/architecture/alpha.md)
- [beta](docs/architecture/beta.md)
MD
  cat >"$root/docs/architecture/README.md" <<'MD'
# Architecture overview
- [alpha](alpha.md)
- [beta](beta.md)
MD
  cat >"$root/docs/architecture/alpha.md" <<'MD'
# alpha
## What it owns
Alpha.
## Main modules
```
core.rs  alpha core
```
## Dependencies
None.
## Entry points
`crates/alpha/src/lib.rs`
MD
  cat >"$root/docs/architecture/beta.md" <<'MD'
# beta
## What it owns
Beta.
## Main modules
`lib.rs`
## Dependencies
None.
## Entry points
`crates/beta/src/lib.rs`
MD
}

arch_split_tree arch-split-clean
architecture_map_expect pass bash "$work/arch-split-clean" \
  "a clean split multi-crate architecture map"

arch_split_tree arch-split-no-page
rm "$work/arch-split-no-page/docs/architecture/beta.md"
architecture_map_expect fail bash "$work/arch-split-no-page" "a split map missing a component page"

arch_split_tree arch-split-no-link
printf '# Architecture\n- [alpha](docs/architecture/alpha.md)\n' \
  >"$work/arch-split-no-link/ARCHITECTURE.md"
architecture_map_expect fail bash "$work/arch-split-no-link" \
  "a split map whose ARCHITECTURE.md omits a component link"

arch_split_tree arch-split-no-readme
rm "$work/arch-split-no-readme/docs/architecture/README.md"
architecture_map_expect fail bash "$work/arch-split-no-readme" \
  "a multi-crate split map missing docs/architecture/README.md"

arch_split_tree arch-split-missing-section
printf '# alpha\n## What it owns\nAlpha.\n## Main modules\n`core.rs`\n' \
  >"$work/arch-split-missing-section/docs/architecture/alpha.md"
architecture_map_expect fail bash "$work/arch-split-missing-section" \
  "a component page missing required STD-09 R23 sections"

arch_split_tree arch-split-missing-mod
sed -i.bak 's/core\.rs/other/' "$work/arch-split-missing-mod/docs/architecture/alpha.md"
architecture_map_expect fail bash "$work/arch-split-missing-mod" \
  "a component page omitting a top-level module"

# Scribe app and current-spec contracts use isolated, minimal workspace fixtures.
arch_scribe_tree() { # arch_scribe_tree <name>
  local root="$work/$1"
  mkdir -p "$root/scripts" "$root/docs/architecture" "$root/docs/design/0-scribe/specs" \
    "$root/crates/scribe/src" "$root/crates/scribe-core/src/app/alpha" \
    "$root/crates/scribe-core/src/app/beta"
  cp "$GATES/check-architecture-map.sh" "$GATES/direction_lex.py" "$root/scripts/"
  printf '[workspace]\nmembers = ["crates/scribe", "crates/scribe-core"]\nresolver = "2"\n' \
    >"$root/Cargo.toml"
  for crate in scribe scribe-core; do
    printf '[package]\nname = "%s"\nversion = "0.1.0"\nedition = "2024"\n' "$crate" \
      >"$root/crates/$crate/Cargo.toml"
    printf '//! Fixture.\n' >"$root/crates/$crate/src/lib.rs"
  done
  printf '//! Apps.\n' >"$root/crates/scribe-core/src/app/mod.rs"
  cat >"$root/crates/scribe-core/src/app/alpha/mod.rs" <<'RS'
pub enum Command {
    One,
}

impl Command {
    pub fn audit(&self) {}
}
RS
  cat >"$root/crates/scribe-core/src/app/beta/mod.rs" <<'RS'
pub enum Command {
    Two,
}

pub fn run() {}
RS
  printf '# Architecture\n%s\n%s\n' '[scribe](docs/architecture/scribe.md)' \
    '[core](docs/architecture/scribe-core.md)' \
    >"$root/ARCHITECTURE.md"
  printf '[scribe](scribe.md)\n[core](scribe-core.md)\n' >"$root/docs/architecture/README.md"
  for crate in scribe scribe-core; do
    printf '## What it owns\nFixture.\n## Main modules\n' >"$root/docs/architecture/$crate.md"
    if [[ "$crate" == scribe-core ]]; then
      printf '`app/`\n' >>"$root/docs/architecture/$crate.md"
    fi
    printf '## Dependencies\nNone.\n## Entry points\nNone.\n' >>"$root/docs/architecture/$crate.md"
  done
  cat >>"$root/docs/architecture/scribe.md" <<'MD'
### Command-to-app mapping
| Command | App |
|---|---|
| `one` | `alpha` |
| `two` | `beta` |
MD
  cat >>"$root/docs/architecture/scribe-core.md" <<'MD'
2 subject apps
| Apps without command audit methods (`beta`) | No audit. |
### App import order
| App | Lower apps it calls |
|---|---|
| `alpha`, `beta` | None |
MD
  cat >"$root/docs/design/0-scribe/specs/architecture.md" <<'MD'
## Crates
`crates/scribe-core/src/app/alpha/mod.rs` and `scribe-core/src/app/beta/mod.rs`.
`app/alpha/mod.rs::run` and `<root>/runtime/path`.
There is no `app/common`, `app/shared` or `app/util`.
## `scribe-core`
```
lib.rs            the crate root
app/              apps, listed (historical_note.rs) in prose
  <app>/          a placeholder directory
    mod.rs        under the placeholder
  alpha/          one app
    mod.rs        its dispatch
  alpha/mod.rs, beta/mod.rs   two entries in one row
  <noun>.rs       a placeholder file
```
```rust
schematic/absent.rs  // code, not a file tree
```
```
alpha  <  beta
```
## Where each current file goes
## `scribe-core`
```
historical.rs     the tree before the move
```
`crates/scribe-core/src/app/historical.rs`
MD
}

arch_scribe_tree arch-scribe
arch_scribe="$work/arch-scribe"
architecture_map_expect pass bash "$arch_scribe" "current paths and matching app inventory"

# Mutate one contract at a time, restoring the fixture after each check.
arch_scribe_case() { # arch_scribe_case <file> <old> <new> <description> [diagnostic]
  local file="$arch_scribe/$1"
  cp "$file" "$work/arch-scribe-original"
  python3 - "$file" "$2" "$3" <<'PYCASE'
import pathlib, sys

path = pathlib.Path(sys.argv[1])
text = path.read_text()
assert sys.argv[2] in text
path.write_text(text.replace(sys.argv[2], sys.argv[3], 1))
PYCASE
  architecture_map_expect fail bash "$arch_scribe" "$4"
  if [[ -n "${5:-}" ]] && ! grep -Fq -- "$5" "$work/out"; then
    echo "check-gate: FAIL: architecture-map on $4: missing diagnostic: $5" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
  cp "$work/arch-scribe-original" "$file"
}
arch_scribe_case docs/design/0-scribe/specs/architecture.md 'app/alpha/mod.rs' 'app/removed.rs' \
  'a stale current spec path'
arch_scribe_case docs/design/0-scribe/specs/architecture.md '## Crates' '## Former crates' \
  'a missing spec boundary'
# Each stale fenced-tree entry names the spec line it is on.
arch_scribe_spec=docs/design/0-scribe/specs/architecture.md

arch_scribe_line() { # arch_scribe_line <text>
  grep -nF -m1 -- "$1" "$arch_scribe/$arch_scribe_spec" | cut -d: -f1
}
for spec in 'lib.rs            the|missing.rs        the|missing.rs' \
  'app/              apps|gone/             apps|gone/' \
  '    mod.rs        its|    gone.rs       its|app/alpha/gone.rs' \
  'alpha/mod.rs, beta|alpha/gone.rs, beta|app/alpha/gone.rs'; do
  IFS='|' read -r old new named <<<"$spec"
  arch_scribe_case "$arch_scribe_spec" "$old" "$new" "a stale spec tree entry $named" \
    "$arch_scribe_spec:$(arch_scribe_line "$old"): \`scribe-core\`: the tree names \`$named\`"
done
arch_scribe_case docs/architecture/scribe.md '| `two` | `beta` |' '| `two` | `alpha` |' \
  'an app missing from the binary mapping'
arch_scribe_case docs/architecture/scribe-core.md '`alpha`, `beta` | None' '`alpha` | None' \
  'an app missing from the core mapping'
arch_scribe_case docs/architecture/scribe.md '| `two` | `beta` |' '| `two` | `removed` |' \
  'a removed app in the binary mapping'
arch_scribe_case docs/architecture/scribe-core.md '`alpha`, `beta` | None' \
  '`alpha`, `beta`, `removed` | None' \
  'a removed app in the core mapping'
arch_scribe_case docs/architecture/scribe-core.md '2 subject apps' '3 subject apps' \
  'a stale subject count'
arch_scribe_case docs/architecture/scribe-core.md 'methods (`beta`)' 'methods (`alpha`)' \
  'a misclassified audit list'

# Source-level audit declaration distinctions on Command: comments, free
# functions, unrelated types, trait impls, and test-only impls do not classify
# a read-only app as audited; a real inherent Command::audit does.
arch_scribe_source_expect() { # arch_scribe_source_expect <pass|fail> <file> <content> <what> [diag]
  local file="$arch_scribe/$2"
  cp "$file" "$work/arch-scribe-source-original"
  printf '%s\n' "$3" >>"$file"
  architecture_map_expect "$1" bash "$arch_scribe" "$4"
  if [[ -n "${5:-}" ]] && ! grep -Fq -- "$5" "$work/out"; then
    echo "check-gate: FAIL: architecture-map on $4: missing diagnostic: $5" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
  cp "$work/arch-scribe-source-original" "$file"
}
arch_scribe_source_expect pass crates/scribe-core/src/app/beta/mod.rs \
  '// There is no fn audit() declaration on this read-only command.' \
  'a read-only app mentioning fn audit() in a comment'
arch_scribe_source_expect pass crates/scribe-core/src/app/beta/mod.rs \
  'pub fn audit() {}' \
  'a read-only app with an unrelated free fn audit()'
arch_scribe_source_expect pass crates/scribe-core/src/app/beta/mod.rs \
  $'struct Helper;\nimpl Helper {\n    pub fn audit(&self) {}\n}' \
  'a read-only app with an audit method on another type'
arch_scribe_source_expect pass crates/scribe-core/src/app/beta/mod.rs \
  $'trait Audit {\n    fn audit(&self);\n}\nimpl Audit for Command {\n    fn audit(&self) {}\n}' \
  'a read-only app with a trait impl audit method on Command'
arch_scribe_source_expect pass crates/scribe-core/src/app/beta/mod.rs \
  $'#[cfg(test)]\nimpl Command {\n    pub fn audit(&self) {}\n}' \
  'a read-only app with a test-only Command::audit impl'
arch_scribe_source_expect pass crates/scribe-core/src/app/beta/mod.rs \
  $'mod inner {\n    struct Command;\n    impl Command {\n        pub fn audit(&self) {}\n    }\n}' \
  'a read-only app with Command::audit inside a nested module'
arch_scribe_source_expect fail crates/scribe-core/src/app/beta/mod.rs \
  $'impl Command {\n    pub fn audit(&self) {}\n}' \
  'a read-only app declaring an inherent Command::audit method' \
  "expected [], found ['beta']"

# Verify an audited app without a real inherent Command::audit fails even when
# a comment or free function mentions fn audit().
arch_scribe_case crates/scribe-core/src/app/alpha/mod.rs \
  $'impl Command {\n    pub fn audit(&self) {}\n}' \
  '// There is no fn audit() declaration here.' \
  'an audited app whose Command::audit was replaced with a comment' \
  "expected ['alpha', 'beta'], found ['beta']"
arch_scribe_case crates/scribe-core/src/app/alpha/mod.rs \
  $'impl Command {\n    pub fn audit(&self) {}\n}' \
  'pub fn audit() {}' \
  'an audited app whose Command::audit was replaced with a free function' \
  "expected ['alpha', 'beta'], found ['beta']"

# Verify the documented hook exception is checked against Event::audit in
# crates/scribe-core/src/app/hook/stdin.rs.
arch_scribe_tree arch-scribe-hook
arch_scribe_hook="$work/arch-scribe-hook"
mkdir -p "$arch_scribe_hook/crates/scribe-core/src/app/hook"
cat >"$arch_scribe_hook/crates/scribe-core/src/app/hook/mod.rs" <<'RS'
pub enum Command {
    Run,
}

pub fn run() {}
RS
cat >"$arch_scribe_hook/crates/scribe-core/src/app/hook/stdin.rs" <<'RS'
pub enum Event<'a> {
    Ping(&'a str),
}

impl Event<'_> {
    pub fn audit(&self) {}
}

pub enum HookEvent {
    Ping,
}
RS
python3 - "$arch_scribe_hook" <<'PYHOOK'
import pathlib, sys

root = pathlib.Path(sys.argv[1])
scribe = root / "docs/architecture/scribe.md"
scribe.write_text(scribe.read_text() + "| `hook` | `hook` |\n")
core = root / "docs/architecture/scribe-core.md"
text = core.read_text()
text = text.replace("2 subject apps", "3 subject apps", 1)
text = text.replace(
    "| Apps without command audit methods (`beta`) | No audit. |",
    "| Apps without command audit methods (`beta`) | No audit. |\n"
    "| `hook` | Declares `audit()` and `subject(&Context)` on `Event` in `app/hook/stdin.rs`. |",
    1,
)
text = text.replace("| `alpha`, `beta` | None |", "| `alpha`, `beta`, `hook` | None |", 1)
core.write_text(text)
PYHOOK
architecture_map_expect pass bash "$arch_scribe_hook" "a clean hook Event::audit exception"

arch_scribe_hook_case() { # arch_scribe_hook_case <old> <new> <description>
  local file="$arch_scribe_hook/crates/scribe-core/src/app/hook/stdin.rs"
  cp "$file" "$work/arch-scribe-hook-original"
  python3 - "$file" "$1" "$2" <<'PYHOOKCASE'
import pathlib, sys

path = pathlib.Path(sys.argv[1])
text = path.read_text()
assert sys.argv[2] in text
path.write_text(text.replace(sys.argv[2], sys.argv[3], 1))
PYHOOKCASE
  architecture_map_expect fail bash "$arch_scribe_hook" "$3"
  local expected_diag="crates/scribe-core/src/app/hook/stdin.rs:"
  expected_diag+=" documented hook exception is missing \`Event::audit\`"
  if ! grep -Fq "$expected_diag" "$work/out"; then
    echo "check-gate: FAIL: architecture-map on $3: missing Event::audit diagnostic" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
  cp "$work/arch-scribe-hook-original" "$file"
}
arch_scribe_hook_case 'pub fn audit(&self) {}' 'pub fn audit_renamed(&self) {}' \
  'a hook fixture with renamed Event::audit'
arch_scribe_hook_case 'pub fn audit(&self) {}' '// pub fn audit(&self) {}' \
  'a hook fixture with Event::audit only in a comment'
arch_scribe_hook_case \
  $'impl Event<\'_> {\n    pub fn audit(&self) {}\n}' \
  $'impl HookEvent {\n    pub fn audit(&self) {}\n}' \
  'a hook fixture declaring audit on HookEvent instead of Event'
arch_scribe_hook_case \
  $'impl Event<\'_> {\n    pub fn audit(&self) {}\n}' \
  $'#[cfg(test)]\nimpl Event<\'_> {\n    pub fn audit(&self) {}\n}' \
  'a hook fixture declaring Event::audit only under cfg(test)'

cp "$arch_scribe_hook/crates/scribe-core/src/app/hook/stdin.rs" "$work/arch-scribe-hook-original"
rm "$arch_scribe_hook/crates/scribe-core/src/app/hook/stdin.rs"
architecture_map_expect fail bash "$arch_scribe_hook" "a hook fixture missing app/hook/stdin.rs"
if ! grep -Fq 'crates/scribe-core/src/app/hook/stdin.rs: hook stdin module is missing' \
  "$work/out"; then
  echo "check-gate: FAIL: architecture-map on missing hook/stdin.rs: bad diagnostic" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi
cp "$work/arch-scribe-hook-original" "$arch_scribe_hook/crates/scribe-core/src/app/hook/stdin.rs"

# Verify a comment mentioning fn audit() in message/mod.rs leaves the clean map passing.
arch_scribe_tree arch-scribe-message
arch_scribe_message="$work/arch-scribe-message"
mkdir -p "$arch_scribe_message/crates/scribe-core/src/app/message"
cat >"$arch_scribe_message/crates/scribe-core/src/app/message/mod.rs" <<'RS'
// There is no fn audit() declaration on this read-only command.
pub fn run() {}
RS
python3 - "$arch_scribe_message" <<'PYMSG'
import pathlib, sys

root = pathlib.Path(sys.argv[1])
scribe = root / "docs/architecture/scribe.md"
scribe.write_text(scribe.read_text() + "| `message` | `message` |\n")
core = root / "docs/architecture/scribe-core.md"
text = core.read_text()
text = text.replace("2 subject apps", "3 subject apps", 1)
text = text.replace("methods (`beta`)", "methods (`beta`, `message`)", 1)
text = text.replace("| `alpha`, `beta` | None |", "| `alpha`, `beta`, `message` | None |", 1)
core.write_text(text)
PYMSG
architecture_map_expect pass bash "$arch_scribe_message" "a clean message command mapping"

arch_scribe_message_case() { # arch_scribe_message_case <old> <new> <description> <diagnostic>
  local file="$arch_scribe_message/docs/architecture/scribe.md"
  cp "$file" "$work/arch-scribe-message-original"
  python3 - "$file" "$1" "$2" <<'PYMSGCASE'
import pathlib, sys

path = pathlib.Path(sys.argv[1])
text = path.read_text()
assert sys.argv[2] in text
path.write_text(text.replace(sys.argv[2], sys.argv[3], 1))
PYMSGCASE
  architecture_map_expect fail bash "$arch_scribe_message" "$3"
  if ! grep -Fq -- "$4" "$work/out" || grep -Eq 'IndexError|Traceback' "$work/out"; then
    echo "check-gate: FAIL: architecture-map on $3: bad diagnostic (expected: $4)" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
  cp "$work/arch-scribe-message-original" "$file"
}
arch_scribe_message_lineno="$(grep -nF -m1 -- '| `message` | `message` |' \
  "$arch_scribe_message/docs/architecture/scribe.md" | cut -d: -f1)"
arch_scribe_message_case '| `message` | `message` |' '| `messages` | `message` |' \
  'a stale message command spelling with the same app' \
  'docs/architecture/scribe.md: missing catalog app `message` command mapping'
arch_scribe_message_case '| `message` | `message` |' \
  '| `message` | `alpha` |'$'\n''| `other` | `message` |' \
  'a missing message command mapping while another row names message' \
  'docs/architecture/scribe.md: missing catalog app `message` command mapping'
arch_scribe_message_case '| `message` | `message` |' '| `message`' \
  'a compact incomplete mapping row missing its app cell' \
  "docs/architecture/scribe.md:$arch_scribe_message_lineno: malformed row in Command-to-app mapping table: | \`message\`"
arch_scribe_message_case '| `message` | `message` |' '| `message` |' \
  'a trailing-pipe mapping row with an empty app cell' \
  "docs/architecture/scribe.md:$arch_scribe_message_lineno: malformed row in Command-to-app mapping table: | \`message\` |"

# --- check-source-style.sh: STD-12 R26 ----------------------------------
style_one_level="$work/style-one-level"
mkdir -p "$style_one_level/crates/scribe-core/src/app/session"
printf 'use super::entry::Entry;\n' >"$style_one_level/crates/scribe-core/src/app/session/mod.rs"
expect pass check-source-style.sh "$style_one_level" "a one-level super path"

style_multi_level="$work/style-multi-level"
mkdir -p "$style_multi_level/crates/scribe-core/src/app/session/tests"
printf '//! See [`super::super::catalog`].\n' \
  >"$style_multi_level/crates/scribe-core/src/app/session/tests/mod.rs"
expect fail check-source-style.sh "$style_multi_level" "a multi-level path in a rustdoc link"
if ! grep -Fq "STD-12 R26 forbids multi-level super paths" "$work/out"; then
  echo "check-gate: FAIL: source-style R26 fixture lacks its diagnostic" >&2
  fail=1
fi

# Fail closed when there is nothing to scan or enumeration/read fails
# (STD-04 R10): an empty crates/ tree, an unreadable Rust source (grep
# exits > 1), and an unreadable directory (find exits non-zero) must fail
# with a cannot-scan diagnostic and never print ok. The one-level clean
# tree above is the passing twin, so a gate that refuses everything cannot
# pass these cases.
style_empty="$work/style-empty"
mkdir -p "$style_empty/crates"
expect fail check-source-style.sh "$style_empty" "a crates tree with no Rust sources"
if ! grep -Fq "source-style: cannot scan" "$work/out" ||
  grep -Fq "source-style: ok" "$work/out"; then
  echo "check-gate: FAIL: empty crates/ did not report cannot-scan without ok" >&2
  fail=1
fi

style_unreadable_file="$work/style-unreadable-file"
mkdir -p "$style_unreadable_file/crates/scribe/src"
printf 'use super::super::foo;\n' >"$style_unreadable_file/crates/scribe/src/lib.rs"
chmod 000 "$style_unreadable_file/crates/scribe/src/lib.rs"
expect fail check-source-style.sh "$style_unreadable_file" "an unreadable Rust source"
if ! grep -Fq "source-style: cannot scan" "$work/out" ||
  grep -Fq "source-style: ok" "$work/out"; then
  echo "check-gate: FAIL: unreadable file did not report cannot-scan without ok" >&2
  fail=1
fi
chmod 644 "$style_unreadable_file/crates/scribe/src/lib.rs"

style_unreadable_dir="$work/style-unreadable-dir"
mkdir -p "$style_unreadable_dir/crates/scribe/src"
printf 'use super::super::foo;\n' >"$style_unreadable_dir/crates/scribe/src/lib.rs"
chmod 000 "$style_unreadable_dir/crates/scribe/src"
expect fail check-source-style.sh "$style_unreadable_dir" "an unreadable source directory"
if ! grep -Fq "source-style: cannot scan" "$work/out" ||
  grep -Fq "source-style: ok" "$work/out"; then
  echo "check-gate: FAIL: unreadable directory did not report cannot-scan without ok" >&2
  fail=1
fi
chmod 755 "$style_unreadable_dir/crates/scribe/src"

# The plugin conformance test compiles into crates/scribe/tests/plugin.rs
# via #[path], so a multi-level path there fails the same R26 rule while
# its clean twin passes.
style_plugin_bad="$work/style-plugin-bad"
mkdir -p "$style_plugin_bad/crates/scribe/src" "$style_plugin_bad/plugin/.orbit-plugin/tests"
printf 'fn main() {}\n' >"$style_plugin_bad/crates/scribe/src/main.rs"
printf 'use super::super::x;\n' >"$style_plugin_bad/plugin/.orbit-plugin/tests/conformance.rs"
expect fail check-source-style.sh "$style_plugin_bad" "a multi-level path in plugin conformance.rs"
if ! grep -Fq "STD-12 R26 forbids multi-level super paths" "$work/out"; then
  echo "check-gate: FAIL: plugin conformance fixture lacks its R26 diagnostic" >&2
  fail=1
fi
if ! grep -Fq "plugin/.orbit-plugin/tests/conformance.rs" "$work/out"; then
  echo "check-gate: FAIL: plugin conformance fixture does not name the offending file" >&2
  fail=1
fi

style_plugin_clean="$work/style-plugin-clean"
mkdir -p "$style_plugin_clean/crates/scribe/src" "$style_plugin_clean/plugin/.orbit-plugin/tests"
printf 'fn main() {}\n' >"$style_plugin_clean/crates/scribe/src/main.rs"
printf 'use crate::x;\n' >"$style_plugin_clean/plugin/.orbit-plugin/tests/conformance.rs"
expect pass check-source-style.sh "$style_plugin_clean" \
  "a clean plugin conformance.rs beside a clean crates/"

# --- check-source-style.sh: STD-12 R12 and R27 ---------------------------
style_layout="$work/style-layout"
mkdir -p "$style_layout/crates/scribe/src"
layout_file="$style_layout/crates/scribe/src/lib.rs"
cat >"$layout_file" <<'RS'
//! Module documentation.
#![allow(unused_imports)]

mod child;
/// Documentation belongs to the declaration.
#[cfg(
    unix
)]
pub(crate) mod platform;

#[cfg(test)]
mod tests;

use std::fmt;
// An ordinary comment stays inside the external group.
use ::other::Item;

#[cfg(unix)]
use child::{Error, Result};
use crate::Thing;
use self::platform::Path;
use super::Parent;

/// A documented re-export with a multiline use tree.
pub use other::{
    A,
    B,
};
pub(crate) use other::C;

#[cfg(any(test, feature = "test-support"))]
pub use other::Fixture;
#[cfg(feature = "test-support")]
pub(crate) use other::Helper;

mod inline {
    use super::Parent;

    pub use other::Exported;
}

const EXAMPLE: &str = r#"
mod not_a_declaration;
use self::wrong_order;
use std::fmt;
"#;
RS
expect pass check-source-style.sh "$style_layout" "four use groups and an attributed mod block"

cat >"$layout_file" <<'RS'
//! Module documentation.
#![allow(unused_imports)]

mod child;
mod other;

use std::fmt;
use ::other::Item;

/// A documented constant.
const FIRST: u8 = 1;

struct Record;

impl Record {
    /// A documented method.
    fn first(&self) {}

    #[inline]
    fn second(&self) {}
    // An ordinary comment belongs to the method below it.

    fn third(&self) {}
}

impl fmt::Debug for Record {}

mod inline {
    struct Inner;

    impl Inner {
        fn one(&self) {}

        fn two(&self) {}
    }
}

fn last() {}
RS
expect pass check-source-style.sh "$style_layout" \
  "blank lines between header docs, mod and use blocks, items and impl methods"

# Assert the diagnosis as well as the exit code so each case exercises its rule.
reject_layout() {
  local rule="$1" what="$2"
  cat >"$layout_file"
  expect fail check-source-style.sh "$style_layout" "$what"
  if ! grep -Fq "lib.rs:" "$work/out" || ! grep -Fq "STD-12 $rule" "$work/out"; then
    echo "check-gate: FAIL: $what did not report a file and the $rule diagnostic" >&2
    fail=1
  fi
}

reject_layout R12 "module docs adjacent to a mod attribute" <<'RS'
/*! Module documentation. */
#[cfg(test)]

mod tests;
RS

reject_layout R12 "a mod block adjacent to a documented use" <<'RS'
mod child;
/// Documentation belongs to the re-export.
pub use child::A;
RS

reject_layout R12 "a mod block adjacent to an ordinary item" <<'RS'
mod child;
// A comment alone does not provide a blank line.
fn next() {}
RS

reject_layout R12 "an inline module adjacent to a file module" <<'RS'
mod inline {}
mod child;
RS

reject_layout R12 "module docs adjacent to a use block" <<'RS'
//! Module documentation.
use std::fmt;
RS

reject_layout R12 "a use block adjacent to a function" <<'RS'
use std::fmt;
fn next() {}
RS

reject_layout R12 "two top-level items with no blank line" <<'RS'
fn first() {}
fn second() {}
RS

reject_layout R12 "two constants with no blank line" <<'RS'
const FIRST: u8 = 1;
const SECOND: u8 = 2;
RS

reject_layout R12 "an inline module adjacent to an item" <<'RS'
mod inline {}
struct Record;
RS

reject_layout R12 "two methods inside an impl with no blank line" <<'RS'
struct Record;

impl Record {
    fn first(&self) {}
    fn second(&self) {}
}
RS

reject_layout R12 "two methods inside a trait impl with no blank line" <<'RS'
struct Record;

impl std::fmt::Debug for Record {
    /// Documented.
    fn fmt(&self) {}
    #[inline]
    fn other(&self) {}
}
RS

reject_layout R12 "two methods inside an impl in an inline module" <<'RS'
mod inline {
    struct Record;

    impl Record {
        fn first(&self) {}
        fn second(&self) {}
    }
}
RS

reject_layout R27 "internal imports before external imports" <<'RS'
mod child;

#[cfg(feature = "test-support")]
use child::Fixture;

use other::Item;
RS

reject_layout R27 "merged external and internal groups" <<'RS'
use std::fmt;
/* A blank line inside this comment is not a group boundary.

*/
#[cfg(
    unix
)]
use crate::Item;
RS

reject_layout R27 "one group split by a blank line" <<'RS'
use std::fmt;

// A blank before a comment still splits the rustfmt run.
use other::Item;
RS

reject_layout R27 "ordinary re-exports after feature-gated re-exports" <<'RS'
#[cfg(feature = "test-support")]
pub(crate) use other::Fixture;

pub use other::Item;
RS

reject_layout R27 "one use tree mixing external and internal imports" <<'RS'
use {crate::Item, other::Fixture};
RS

reject_layout R27 "two use blocks in one module" <<'RS'
use other::Fixture;

fn separate() {}

use self::child::Item;
RS

# STD-12@11 R12: a run of `mod x;` declarations has no blank line inside it.
reject_layout R12 "a blank line between two mod declarations" <<'RS'
pub mod profile;

mod when;
RS
if ! grep -Fq "R12 forbids a blank line inside a run of mod declarations" "$work/out"; then
  echo "check-gate: FAIL: the spaced mod run did not report its R12 diagnostic" >&2
  fail=1
fi

reject_layout R12 "a blank line before an attributed mod declaration" <<'RS'
mod child;

/// Documentation and attributes belong to the declaration they precede.
#[cfg(unix)]
mod platform;
RS

cat >"$layout_file" <<'RS'
pub mod profile;
mod when;
RS
expect pass check-source-style.sh "$style_layout" "a run of mod declarations with no blank line"

cat >"$layout_file" <<'RS'
mod child;
#[cfg(unix)]
mod platform;

mod inline {}

#[cfg(test)]
mod tests;
RS
expect pass check-source-style.sh "$style_layout" \
  "an inline module after a blank line ends the mod run"

cat >"$layout_file" <<'RS'
mod child;
mod platform;

#[cfg(test)]
mod tests;
RS
expect pass check-source-style.sh "$style_layout" \
  "a test module after the mod run and one blank line"

printf 'use std::fmt;\nuse crate::Item;\n' \
  >"$style_plugin_clean/plugin/.orbit-plugin/tests/conformance.rs"
expect fail check-source-style.sh "$style_plugin_clean" "merged use groups in plugin conformance.rs"
if ! grep -Fq "plugin/.orbit-plugin/tests/conformance.rs:2: source-style: STD-12 R27" \
  "$work/out"; then
  echo "check-gate: FAIL: plugin conformance fixture lacks its R27 diagnostic" >&2
  fail=1
fi

# --- check-source-style.sh: STD-12 R21 ----------------------------------
style_r21="$work/style-r21"
mkdir -p "$style_r21/crates/example/src"
r21_file="$style_r21/crates/example/src/lib.rs"
cat >"$r21_file" <<'RS'
use std::fmt;

struct Record<T>(T);

impl<T> Record<T> {}

impl<T> fmt::Display for Record<T> {}

impl<T> From<Record<T>> for foreign::Value {}

impl<T> project::Trait for Record<T> {}

struct Other;

impl Other {}

impl project::Trait for foreign::Record {}
RS
expect pass check-source-style.sh "$style_r21" "adjacent inherent, standard and project impls"
cat >"$r21_file" <<'RS'
struct Record;

struct Other;

impl Record {}
RS
expect fail check-source-style.sh "$style_r21" "an item between a type and its impl"
if ! grep -Fq "STD-12 R21" "$work/out"; then
  echo "check-gate: FAIL: source-style R21 fixture lacks its diagnostic" >&2
  fail=1
fi
cat >"$r21_file" <<'RS'
struct Record;

impl project::Trait for Record {}

impl std::fmt::Display for Record {}

impl Record {}
RS
expect fail check-source-style.sh "$style_r21" "impl categories in reverse order"
if ! grep -Fq "STD-12 R21" "$work/out"; then
  echo "check-gate: FAIL: source-style R21 order fixture lacks its diagnostic" >&2
  fail=1
fi

# A return arrow inside generic bounds is not a closing delimiter: the bound
# `Fn() -> i32` keeps `Foo` as the impl target and keeps `for` at depth zero.
cat >"$r21_file" <<'RS'
struct Foo;

impl<F: Fn() -> i32> Foo<F> {}
RS
expect pass check-source-style.sh "$style_r21" \
  "an inherent impl with a return-arrow bound adjacent to its type"
cat >"$r21_file" <<'RS'
struct Foo;

struct Other;

impl<F: Fn() -> i32> Foo<F> {}
RS
expect fail check-source-style.sh "$style_r21" \
  "an impl with a return-arrow bound separated from its type"
if ! grep -Fq "STD-12 R21" "$work/out"; then
  echo "check-gate: FAIL: source-style R21 return-arrow fixture lacks its diagnostic" >&2
  fail=1
fi
cat >"$r21_file" <<'RS'
struct Foo;

impl Foo {}

impl Trait<dyn Fn() -> i32> for Foo {}
RS
expect pass check-source-style.sh "$style_r21" \
  "a trait impl with a return-arrow argument after its inherent impl"

# A comparison inside a function pointer's array length is not an opening
# generic delimiter: the trait impl stays adjacent to its target, and a
# separated one still draws R21.
cat >"$r21_file" <<'RS'
trait Trait<T> {}

struct Foo;

impl Trait<fn([u8; (0 < 1) as usize]) -> i32> for Foo {}
RS
expect pass check-source-style.sh "$style_r21" \
  "a trait impl with an array-length comparison adjacent to its type"
cat >"$r21_file" <<'RS'
trait Trait<T> {}

struct Foo;

struct Other;

impl Trait<fn([u8; (0 < 1) as usize]) -> i32> for Foo {}
RS
expect fail check-source-style.sh "$style_r21" \
  "a trait impl with an array-length comparison separated from its type"
if ! grep -Fq "STD-12 R21" "$work/out"; then
  echo "check-gate: FAIL: source-style R21 array-length fixture lacks its diagnostic" >&2
  fail=1
fi

# A braced const argument in trait arguments belongs to the impl header, not
# its body: the impl stays one item adjacent to its target, a separated one
# still draws R21, and member checks read the real body.
cat >"$r21_file" <<'RS'
trait Trait<const N: usize> {}

struct Foo;

impl Trait<{ 1 + 1 }> for Foo {}
RS
expect pass check-source-style.sh "$style_r21" \
  "a trait impl with a braced const argument adjacent to its type"
cat >"$r21_file" <<'RS'
trait Trait<const N: usize> {}

struct Foo;

struct Other;

impl Trait<{ 1 + 1 }> for Foo {}
RS
expect fail check-source-style.sh "$style_r21" \
  "a trait impl with a braced const argument separated from its type"
if ! grep -Fq "STD-12 R21" "$work/out" || grep -Fq "STD-12 R12" "$work/out"; then
  echo "check-gate: FAIL: source-style braced const fixture lacks R21 or reports a spurious R12" >&2
  fail=1
fi
cat >"$r21_file" <<'RS'
trait Trait<const N: usize> {
    fn first(&self);

    fn second(&self);
}

struct Foo;

impl Trait<{ 1 + 1 }> for Foo {
    fn first(&self) {}
    fn second(&self) {}
}
RS
expect fail check-source-style.sh "$style_r21" \
  "a braced const trait impl body with no blank line between methods"
if ! grep -Fq "lib.rs:11:" "$work/out" || ! grep -Fq "STD-12 R12" "$work/out"; then
  echo "check-gate: FAIL: source-style braced const body fixture lacks its R12 diagnostic" >&2
  fail=1
fi
cat >"$r21_file" <<'RS'
struct Foo<const N: usize>;

impl Foo<{ 1 + 1 }> {
    pub fn len(&self) -> usize {
        0
    }

    pub fn new() -> Self {
        Self
    }
}
RS
expect fail check-source-style.sh "$style_r21" \
  "a braced const inherent impl body ordered against R22"
if ! grep -Fq "STD-12 R22" "$work/out"; then
  echo "check-gate: FAIL: source-style braced const body fixture lacks its R22 diagnostic" >&2
  fail=1
fi

# --- check-source-style.sh: STD-12 R22 ----------------------------------
# R22 orders an inherent impl: associated consts and types; receiverless
# functions, constructors first; `with_*` methods; `&self`; `&mut self`;
# `self` by value; within each group the visible members before the private
# ones. Trait impls are out of scope.
style_r22="$work/style-r22"
mkdir -p "$style_r22/crates/example/src"
r22_file="$style_r22/crates/example/src/lib.rs"
cat >"$r22_file" <<'RS'
struct Record;

impl Record {
    const LIMIT: usize = 1;

    type Alias = u8;

    pub fn new() -> Self {
        Self
    }

    pub(crate) fn parse(text: &str) -> Option<Self> {
        None
    }

    fn private_new() -> Record {
        Record
    }

    pub fn count() -> usize {
        0
    }

    fn helper() {}

    pub fn with_limit(self, limit: usize) -> Self {
        self
    }

    fn with_hidden(&self) {}

    pub fn len(&self) -> usize {
        0
    }

    pub fn generic_array<T: Trait<[u8; 1 < 2]>>(&self) {}

    pub(crate) fn peek<'a>(&'a self) -> &'a Self {
        self
    }

    pub(self) fn raw(&self) {}

    fn scan(self: &Self) {}

    pub fn push(&mut self) {}

    fn grow(&mut self) {}

    pub fn into_inner(self) {}

    pub async fn finish(mut self) {}

    fn close(self: Box<Self>) {}
}

impl Default for Record {
    fn default() -> Self {
        Record
    }

    const NAME: &'static str = "record";

    fn clone_it(&self) {}

    fn new() -> Self {
        Record
    }
}

mod inline {
    pub struct Other;

    impl Other {
        pub fn view(&self) {}

        // Macro invocations have no receiver the gate can read; it skips them.
        accessors! {}

        fn hidden(&self) {}
    }
}
RS
expect pass check-source-style.sh "$style_r22" \
  "ordered inherent impl, unordered trait impl and skipped macro"

style_r22_with_constructor="$work/style-r22-with-constructor"
mkdir -p "$style_r22_with_constructor/crates/example/src"
cat >"$style_r22_with_constructor/crates/example/src/lib.rs" <<'RS'
struct Record;

impl Record {
    pub fn new() -> Self {
        Self
    }

    pub fn with_dir_prefix(prefix: &str) -> Self {
        Self
    }

    pub fn helper() -> usize {
        0
    }
}
RS
expect pass check-source-style.sh "$style_r22_with_constructor" \
  "receiverless with_ constructor before a plain associated function"

style_r22_explicit_receiver="$work/style-r22-explicit-receiver"
mkdir -p "$style_r22_explicit_receiver/crates/example/src"
cat >"$style_r22_explicit_receiver/crates/example/src/lib.rs" <<'RS'
struct Record;

impl Record {
    pub fn edit(&mut self) {}

    pub fn push<'a>(self: &'a mut Self) {}

    pub fn into_inner(self) {}
}
RS
expect pass check-source-style.sh "$style_r22_explicit_receiver" \
  "&mut self, then an explicit &'a mut Self receiver, then a self method"

# A return arrow in trait arguments does not turn the trait impl into an
# inherent one: R22 skips the disordered trait body instead of flagging it.
style_r22_arrow_trait="$work/style-r22-arrow-trait"
mkdir -p "$style_r22_arrow_trait/crates/example/src"
cat >"$style_r22_arrow_trait/crates/example/src/lib.rs" <<'RS'
struct Foo;

impl Trait<dyn Fn() -> i32> for Foo {
    fn len(&self) {}

    fn new() -> Self {
        Foo
    }
}
RS
expect pass check-source-style.sh "$style_r22_arrow_trait" \
  "a return-arrow trait impl skipped by R22 rather than an inherent impl"

# An array-length comparison in trait arguments likewise keeps the impl a
# trait impl, so R22 skips the constructor after an `&self` method.
style_r22_array_trait="$work/style-r22-array-trait"
mkdir -p "$style_r22_array_trait/crates/example/src"
cat >"$style_r22_array_trait/crates/example/src/lib.rs" <<'RS'
trait Trait<T> {
    fn len(&self);

    fn new() -> Self;
}

struct Foo;

impl Trait<fn([u8; (0 < 1) as usize]) -> i32> for Foo {
    fn len(&self) {}

    fn new() -> Self {
        Foo
    }
}
RS
expect pass check-source-style.sh "$style_r22_array_trait" \
  "an array-length comparison trait impl skipped by R22 rather than an inherent impl"

reject_r22() {
  local what="$1"
  cat >"$r22_file"
  expect fail check-source-style.sh "$style_r22" "$what"
  if ! grep -Fq "lib.rs:" "$work/out" || ! grep -Fq "STD-12 R22" "$work/out"; then
    echo "check-gate: FAIL: $what did not report a file and the R22 diagnostic" >&2
    fail=1
  fi
}

# A method's generic bound can contain a braced const before its parameter
# list. The blank line makes a prematurely split header visible to R12 too.
cat >"$r22_file" <<'RS'
#![allow(dead_code)]

trait Trait<const N: usize> {}

struct Record;

impl Record {
    pub fn new() -> Self {
        Self
    }

    pub fn generic<T: Trait<{ 1 + 1 }

    >>(&self) {}
}
RS
case_count=$((case_count + 1))
if ! rustc --edition=2024 --crate-type lib --emit=metadata \
  -o "$work/r22-const-generic.rmeta" "$r22_file" >"$work/out" 2>&1; then
  echo "check-gate: FAIL: ordered braced method bound fixture did not compile" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi
expect pass check-source-style.sh "$style_r22" \
  "an ordered impl with a braced const method bound"
cat >"$r22_file" <<'RS'
#![allow(dead_code)]

trait Trait<const N: usize> {}

struct Record;

impl Record {
    pub fn generic<T: Trait<{ 1 + 1 }

    >>(&self) {}

    pub fn new() -> Self {
        Self
    }
}
RS
case_count=$((case_count + 1))
if ! rustc --edition=2024 --crate-type lib --emit=metadata \
  -o "$work/r22-const-generic.rmeta" "$r22_file" >"$work/out" 2>&1; then
  echo "check-gate: FAIL: reordered braced method bound fixture did not compile" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi
expect fail check-source-style.sh "$style_r22" \
  "a constructor after a method with a braced const bound"
if ! grep -Fq "STD-12 R22" "$work/out" || grep -Eq 'Traceback|STD-12 R12' "$work/out"; then
  echo "check-gate: FAIL: braced method bound lacks R22 or reports a traceback or R12" >&2
  fail=1
fi

reject_r22 "a constructor after a &self method" <<'RS'
struct Record;

impl Record {
    pub fn len(&self) -> usize {
        0
    }

    pub fn new() -> Self {
        Self
    }
}
RS

reject_r22 "an associated constant after a function" <<'RS'
struct Record;

impl Record {
    pub fn new() -> Self {
        Self
    }

    const LIMIT: usize = 1;
}
RS

reject_r22 "a plain associated function before a constructor" <<'RS'
struct Record;

impl Record {
    pub fn count() -> usize {
        0
    }

    pub fn new() -> Self {
        Self
    }
}
RS

reject_r22 "a receiverless with_ constructor after a plain associated function" <<'RS'
struct Record;

impl Record {
    pub fn helper() -> usize {
        0
    }

    pub fn with_dir_prefix(prefix: &str) -> Self {
        Self
    }
}
RS

reject_r22 "a with_ method after a &self method" <<'RS'
struct Record;

impl Record {
    pub fn len(&self) -> usize {
        0
    }

    pub fn with_limit(self, limit: usize) -> Self {
        self
    }
}
RS

reject_r22 "a &self method after a &mut self method" <<'RS'
struct Record;

impl Record {
    pub fn push(&mut self) {}

    pub fn len(&self) -> usize {
        0
    }
}
RS

reject_r22 "a &mut self method after a self method" <<'RS'
struct Record;

impl Record {
    pub fn into_inner(self) {}

    pub fn push(&mut self) {}
}
RS

reject_r22 "a &self method after an explicit &'a mut Self receiver" <<'RS'
struct Record;

impl Record {
    pub fn push<'a>(self: &'a mut Self) {}

    pub fn len(&self) -> usize {
        0
    }
}
RS

reject_r22 "an explicit &'a mut Self receiver after a self method" <<'RS'
struct Record;

impl Record {
    pub fn into_inner(self) {}

    pub fn push<'a>(self: &'a mut Self) {}
}
RS
if ! grep -Fq "&mut self method follows self method" "$work/out"; then
  echo "check-gate: FAIL: explicit &'a mut Self after self fixture lacks its R22 ordering" >&2
  fail=1
fi

reject_r22 "a private method before a visible one in the same group" <<'RS'
struct Record;

impl Record {
    fn hidden(&self) {}

    pub(crate) fn shown(&self) {}
}
RS

reject_r22 "an out-of-order impl in an inline module" <<'RS'
mod inline {
    pub struct Record;

    impl Record {
        pub fn push(&mut self) {}

        pub fn new() -> Self {
            Self
        }
    }
}
RS

# --- check-source-style.sh: STD-12 R19 and R16 ---
# R19 fails a `#[rustfmt::skip]` without a comment naming alignment or
# generation on the line before it; R16 fails a `use` brace group holding
# `::`. Each broken tree must fail with its diagnostic and its clean twin
# must pass, so a gate that refuses everything cannot pass.
style_r19_accept="$work/style-r19-accept"
mkdir -p "$style_r19_accept/crates/scribe/src"
cat >"$style_r19_accept/crates/scribe/src/lib.rs" <<'RS'
// alignment: hand-aligned table
#[rustfmt::skip]
fn table() {}

// generated code
#[rustfmt::skip]
fn generated() {}
RS
expect pass check-source-style.sh "$style_r19_accept" \
  "rustfmt::skip with alignment and generation comments"

reject_layout R19 "rustfmt::skip without its comment" <<'RS'
#[rustfmt::skip]
fn bad() {}
RS

reject_layout R19 "rustfmt::skip with a comment naming neither alignment nor generation" <<'RS'
// nice table
#[rustfmt::skip]
fn bad() {}
RS

style_r16_accept="$work/style-r16-accept"
mkdir -p "$style_r16_accept/crates/scribe/src"
cat >"$style_r16_accept/crates/scribe/src/lib.rs" <<'RS'
use foo::bar::{Baz, Qux};
use std::fmt;

use crate::Item;
RS
expect pass check-source-style.sh "$style_r16_accept" \
  "one module per use with a nested single-module group"

reject_layout R16 "a use brace group holding a second module" <<'RS'
use crate::{error::CliError, output::Output};
RS

# --- check-source-style.sh: STD-12 R13 ---
# R13 fails a line longer than `max_width` from rustfmt.toml, apart from a
# line that is one string literal or one URL. Each broken tree must fail
# with its diagnostic and its clean twin must pass.
r13_fill() { printf 'x%.0s' $(seq 1 "$1"); }
r13_root="$work/style-r13"
mkdir -p "$r13_root/crates/scribe/src"
printf 'edition = "2024"\nmax_width = 100\n' >"$r13_root/rustfmt.toml"
r13_file="$r13_root/crates/scribe/src/lib.rs"

# A 100-character code line is the widest that passes.
{
  printf 'fn exact() { let _ = "%s"; }\n' "$(r13_fill 74)"
} >"$r13_file"
if [[ $(awk '{ print length($0) }' "$r13_file") -ne 100 ]]; then
  echo "check-gate: FAIL: R13 boundary fixture is not 100 characters wide" >&2
  fail=1
fi
expect pass check-source-style.sh "$r13_root" "a code line of exactly max_width characters"

# Exemption one: a line that is one string literal, bare or with a trailing , or ;.
{
  printf 'const BARE: &str =\n    "%s";\n\n' "$(r13_fill 120)"
  printf 'const LIST: [&str; 1] = [\n    "%s",\n];\n' "$(r13_fill 120)"
} >"$r13_file"
expect pass check-source-style.sh "$r13_root" "a line that is one string literal"

# Exemption two: a line that is one URL in a line comment.
{
  printf '/// https://example.com/%s\n' "$(r13_fill 120)"
  printf '// [docs]: https://example.com/%s\n' "$(r13_fill 120)"
  printf 'fn documented() {}\n'
} >"$r13_file"
expect pass check-source-style.sh "$r13_root" "a line that is one URL"

reject_r13() {
  local what="$1"
  expect fail check-source-style.sh "$r13_root" "$what"
  if ! grep -Fq "lib.rs:" "$work/out" || ! grep -Fq "STD-12 R13" "$work/out"; then
    echo "check-gate: FAIL: $what did not report a file and the R13 diagnostic" >&2
    fail=1
  fi
}

printf 'fn wide() { let _ = "%s"; }\n' "$(r13_fill 76)" >"$r13_file"
reject_r13 "a code line of 101 characters"

printf 'fn bound() {\n    let text = "%s";\n}\n' "$(r13_fill 120)" >"$r13_file"
reject_r13 "a string literal bound in a statement"

printf 'const MANY: [&str; 2] = ["%s", "%s"];\n' "$(r13_fill 60)" "$(r13_fill 60)" >"$r13_file"
reject_r13 "two string literals on one line"

printf '// see the docs at https://example.com/%s\nfn documented() {}\n' "$(r13_fill 120)" \
  >"$r13_file"
reject_r13 "a URL after prose in a comment"

printf '// %s\nfn documented() {}\n' "$(r13_fill 120)" >"$r13_file"
reject_r13 "a long comment that is not a URL"

# Unicode line separators stay inside a Rust line comment; they must not
# split a short comment or shift the physical line number of a later token.
r13_unicode_labels=(U+2028 U+2029 U+0085 U+000B U+000C)
for label in "${r13_unicode_labels[@]}"; do
  case "$label" in
    U+2028) r13_unicode_separator=$'\xe2\x80\xa8' ;;
    U+2029) r13_unicode_separator=$'\xe2\x80\xa9' ;;
    U+0085) r13_unicode_separator=$'\xc2\x85' ;;
    U+000B) r13_unicode_separator=$'\x0b' ;;
    U+000C) r13_unicode_separator=$'\x0c' ;;
  esac
  printf '// aaaaaaaaaaaaaaaaaaaa%sbbbbbbbbbbbbbbbbbbbb\nfn clean() {}\n' \
    "$r13_unicode_separator" >"$r13_file"
  expect pass check-source-style.sh "$r13_root" \
    "a short comment containing $label"
  printf '// %s%s%s\n\nfn wide() { let _ = "%s"; }\n\nfn following() {}\n' \
    "$(r13_fill 58)" "$r13_unicode_separator" "$(r13_fill 58)" "$(r13_fill 76)" >"$r13_file"
  expect fail check-source-style.sh "$r13_root" \
    "a 120-character comment containing $label and a later wide token line"
  if ! grep -Fq "lib.rs:1: source-style: STD-12 R13 limits a line to 100 characters, found 120" \
    "$work/out"; then
    echo "check-gate: FAIL: $label fixture lacks R13 (found 120) on physical line 1" >&2
    fail=1
  fi
  if ! grep -Fq "lib.rs:3: source-style: STD-12 R13 limits a line to 100 characters, found 101" \
    "$work/out"; then
    echo "check-gate: FAIL: $label fixture lacks R13 (found 101) on physical line 3" >&2
    fail=1
  fi
  if grep -Fq "lib.rs:4: source-style: STD-12 R13" "$work/out"; then
    echo "check-gate: FAIL: $label shifted the later R13 diagnostic away from Rust token line 3" >&2
    fail=1
  fi
done

printf 'const TEXT: &str = "first\n%s\nlast";\n' "$(r13_fill 120)" >"$r13_file"
reject_r13 "a line inside a multi-line string literal"

# max_width is read from rustfmt.toml, not fixed at 100.
printf 'fn narrow() { let _ = "%s"; }\n' "$(r13_fill 34)" >"$r13_file"
expect pass check-source-style.sh "$r13_root" "a 61-character line under max_width 100"
printf 'edition = "2024"\nmax_width = 60\n' >"$r13_root/rustfmt.toml"
reject_r13 "a 61-character line under max_width 60"

# A relative root spelling must read the same rustfmt.toml as the absolute one.
# The gate changes into the root, so the lookup has to use the resolved root;
# the 61-character line above fails and an exact 60-character line passes under
# max_width 60 for either spelling.
gate_abs="$(cd "$GATES" && pwd)/check-source-style.sh"
case_count=$((case_count + 1))
got=pass
(cd "$work" && "$gate_abs" "$(basename "$r13_root")") >"$work/out" 2>&1 || got=fail
if [[ "$got" != fail ]] || ! grep -Fq "STD-12 R13" "$work/out"; then
  echo "check-gate: FAIL: a relative root under max_width 60: expected an R13 failure, got $got" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

printf 'fn ok() { let _ = "%s"; }\n' "$(r13_fill 37)" >"$r13_file"
if [[ $(awk '{ print length($0) }' "$r13_file") -ne 60 ]]; then
  echo "check-gate: FAIL: relative-root R13 boundary fixture is not 60 characters wide" >&2
  fail=1
fi
case_count=$((case_count + 1))
got=pass
(cd "$work" && "$gate_abs" "$(basename "$r13_root")") >"$work/out" 2>&1 || got=fail
if [[ "$got" != pass ]] || ! grep -Fq "source-style: ok" "$work/out"; then
  echo "check-gate: FAIL: a relative root of exact max_width 60: expected pass, got $got" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

# tree <name>: a fresh fixture root holding a minimal two-crate workspace.
tree() {
  local root="$work/$1"
  mkdir -p "$root/crates/scribe-core/src" "$root/crates/scribe/src"
  printf '[workspace]\nresolver = "2"\nmembers = ["crates/*"]\n' >"$root/Cargo.toml"
  printf '[package]\nname = "scribe-core"\nversion = "0.1.0"\n' \
    >"$root/crates/scribe-core/Cargo.toml"
  printf \
    '[package]\nname = "scribe"\nversion = "0.1.0"\n\n[dependencies]\nscribe-core = { path = "../scribe-core" }\n' \
    >"$root/crates/scribe/Cargo.toml"
  printf '//! core\npub mod app;\n' >"$root/crates/scribe-core/src/lib.rs"
  printf '//! config\nuse std::fmt;\n' >"$root/crates/scribe-core/src/config.rs"
  printf 'fn main() {}\n' >"$root/crates/scribe/src/main.rs"
  echo "$root"
}

# --- check-test-module.sh: a tests/ directory its parent never declares ----
clean=$(tree modules-clean)
mkdir -p "$clean/crates/scribe-core/src/tests"
printf 'mod entry;\n' >"$clean/crates/scribe-core/src/tests/mod.rs"
printf '#[test]\nfn t() {}\n' >"$clean/crates/scribe-core/src/tests/entry.rs"
printf '#[cfg(test)]\nmod tests;\n' >>"$clean/crates/scribe-core/src/lib.rs"
expect pass check-test-module.sh "$clean" "a declared tests/ directory"

orphan=$(tree modules-orphan)
mkdir -p "$orphan/crates/scribe-core/src/tests"
printf 'mod entry;\n' >"$orphan/crates/scribe-core/src/tests/mod.rs"
printf '#[test]\nfn t() {}\n' >"$orphan/crates/scribe-core/src/tests/entry.rs"
expect fail check-test-module.sh "$orphan" "src/tests/ with no \`mod tests;\` in lib.rs"

nested=$(tree modules-nested)
mkdir -p "$nested/crates/scribe-core/src/store/tests"
printf 'mod fsio;\n' >"$nested/crates/scribe-core/src/store/tests/mod.rs"
printf '#[test]\nfn t() {}\n' >"$nested/crates/scribe-core/src/store/tests/fsio.rs"
printf '//! store\n' >"$nested/crates/scribe-core/src/store/mod.rs"
expect fail check-test-module.sh "$nested" "store/tests/ with no \`mod tests;\` in store/mod.rs"
printf '#[cfg(test)]\nmod tests;\n' >>"$nested/crates/scribe-core/src/store/mod.rs"
expect pass check-test-module.sh "$nested" "store/tests/ declared in store/mod.rs"

# tests/mod.rs is wiring only: tests, helpers and re-exports are refused, while
# comments, blank lines, `mod` lines and a module-level `#![expect(...)]` pass.
wiring=$(tree modules-wiring)
mkdir -p "$wiring/crates/scribe-core/src/tests"
printf '#[cfg(test)]\nmod tests;\n' >>"$wiring/crates/scribe-core/src/lib.rs"
printf '#[test]\nfn t() {}\n' >"$wiring/crates/scribe-core/src/tests/entry.rs"
printf \
  '//! Unit tests.\n\n#![expect(\n    clippy::disallowed_methods,\n    reason = "stages files"\n)]\n\n// wiring\nmod entry;\n' \
  >"$wiring/crates/scribe-core/src/tests/mod.rs"
expect pass check-test-module.sh "$wiring" \
  "a tests/mod.rs of comments, an expectation and mod lines"
printf '#![expect(clippy::disallowed_methods, reason = "stages files")] // wiring\nmod entry;\n' \
  >"$wiring/crates/scribe-core/src/tests/mod.rs"
expect pass check-test-module.sh "$wiring" "a single-line expectation with a trailing comment"
printf 'pub(crate) mod entry;\n' >"$wiring/crates/scribe-core/src/tests/mod.rs"
expect pass check-test-module.sh "$wiring" "a tests/mod.rs declaring a pub(crate) mod"

for body in \
  $'mod entry;\n#[test]\nfn t() {}' \
  $'mod entry;\nfn helper() {}' \
  $'mod entry;\nconst T: u8 = 1;' \
  $'mod entry;\npub(crate) use scribe_store::fixture::T0;' \
  $'mod entry;\nuse crate::store::db;' \
  $'mod entry {\n    fn t() {}\n}' \
  $'#![allow(clippy::disallowed_methods)]\nmod entry;' \
  $'#![expect(clippy::disallowed_methods)] fn helper() {}\nmod entry;' \
  $'#![expect(\n    clippy::disallowed_methods\n)] fn helper() {}\nmod entry;'; do
  bad=$(tree "modules-items-$case_count")
  mkdir -p "$bad/crates/scribe-core/src/tests"
  printf '#[cfg(test)]\nmod tests;\n' >>"$bad/crates/scribe-core/src/lib.rs"
  printf '#[test]\nfn t() {}\n' >"$bad/crates/scribe-core/src/tests/entry.rs"
  printf '%s\n' "$body" >"$bad/crates/scribe-core/src/tests/mod.rs"
  expect fail check-test-module.sh "$bad" \
    "a tests/mod.rs holding $(echo "$body" | tail -n +2 | tr -s '\n ' ' ')"
  if ! grep -Fq "holds more than \`mod\` declarations" "$work/out" ||
    ! grep -Fq "tests/mod.rs" "$work/out"; then
    echo "check-gate: FAIL: test-modules fixture $bad lacks its wiring-only diagnostic" >&2
    fail=1
  fi
done

# Failing any of the three `find` searches exits nonzero and says on stderr
# that the files could not be listed; a tree with `crates/` and no `tests/`
# directories still passes.
no_crates="$work/modules-no-crates"
mkdir -p "$no_crates"
case_count=$((case_count + 1))
got=pass
"$GATES/check-test-module.sh" "$no_crates" >"$work/out" 2>"$work/err" || got=fail
if [[ "$got" != fail ]] || ! grep -Fq "could not list files" "$work/err"; then
  echo \
    "check-gate: FAIL: missing crates/: expected fail with stderr diagnostic, got $got" \
    >&2
  sed 's/^/  stdout| /' "$work/out" >&2
  sed 's/^/  stderr| /' "$work/err" >&2
  fail=1
fi

no_tests=$(tree modules-no-tests)
expect pass check-test-module.sh "$no_tests" "a crates/ directory with no tests/ directories"

fake_find_bin="$work/modules-fake-find"
mkdir -p "$fake_find_bin"
cat >"$fake_find_bin/find" <<'SH'
#!/usr/bin/env bash
count=0
if [[ -f "$FAKE_FIND_STATE" ]]; then
  read -r count <"$FAKE_FIND_STATE"
fi
count=$((count + 1))
printf '%s\n' "$count" >"$FAKE_FIND_STATE"
if [[ "$count" -eq "$FAKE_FIND_FAIL_ON" ]]; then
  echo "find: injected failure on search $count" >&2
  exit 1
fi
exec "$REAL_FIND" "$@"
SH
chmod +x "$fake_find_bin/find"
real_find="$(command -v find)"
for search_n in 1 2 3; do
  state="$work/modules-find-state-$search_n"
  case_count=$((case_count + 1))
  got=pass
  PATH="$fake_find_bin:$PATH" REAL_FIND="$real_find" \
    FAKE_FIND_STATE="$state" FAKE_FIND_FAIL_ON="$search_n" \
    "$GATES/check-test-module.sh" "$clean" >"$work/out" 2>"$work/err" || got=fail
  if [[ "$got" != fail ]] || ! grep -Fq "could not list files" "$work/err"; then
    echo \
      "check-gate: FAIL: search #$search_n failure: expected fail with stderr diagnostic, got $got" \
      >&2
    sed 's/^/  stdout| /' "$work/out" >&2
    sed 's/^/  stderr| /' "$work/err" >&2
    fail=1
  fi
done

# --- check-dependency-direction.sh: a clean core module -----------------------
deps=$(tree deps-clean)
expect pass check-dependency-direction.sh "$deps" "a core module with use std::fmt"

update_lock=$(tree deps-update-lock)
mkdir -p "$update_lock/crates/scribe-core/src/app/update"
printf 'use cw_fs::Lock;\n' >"$update_lock/crates/scribe-core/src/app/update/flow.rs"
expect pass check-dependency-direction.sh "$update_lock" "the updater may use cw-fs for its lock"
other_lock=$(tree deps-other-lock)
printf 'use cw_fs::Lock;\n' >>"$other_lock/crates/scribe-core/src/composition.rs"
expect fail check-dependency-direction.sh "$other_lock" "another core module may not use cw-fs"

# A relative import (`super::`) is the crate path it names: it meets the app
# order and the port's rules as the `crate::` spelling does, and lib.rs may
# declare a file module only for a root place (ORB-28114). The clean twins
# are legal relative imports within an app and the root places.
rel=$(tree deps-rel-clean)
mkdir -p "$rel/crates/scribe-core/src/app/entry/rule" "$rel/crates/scribe-core/src/app/session"
printf 'use super::entry::Entry;\n' >"$rel/crates/scribe-core/src/app/session/mod.rs"
printf 'use super::rule::Rule;\n' >"$rel/crates/scribe-core/src/app/entry/flow.rs"
printf 'use super::super::Command;\n' >"$rel/crates/scribe-core/src/app/entry/rule/check.rs"
printf \
  '//! core\npub mod app;\npub mod composition;\npub(crate) mod config;\npub(crate) mod runtime;\n#[cfg(test)]\nmod extra;\n' \
  >"$rel/crates/scribe-core/src/lib.rs"
expect pass check-dependency-direction.sh "$rel" \
  "legal relative imports within an app, and the root places"

for spec in \
  'app/message/mod.rs|use super::context::Command;' \
  'app/entry/mod.rs|use super::session::Entry;' \
  'app/entry/flow.rs|use super::super::session::Entry;' \
  'app/entry/mod.rs|use super::{session::Entry};' \
  $'app/entry/mod.rs|use super::{\n    session::Entry,\n};' \
  'app/tag/mod.rs|use super::entry::Command;' \
  'app/tag/flow.rs|use super::super::entry::Command;' \
  'app/tag/mod.rs|use crate::{app::entry::Command};' \
  'app/tag/mod.rs|use crate::{config, app::entry::Command};' \
  'app/tag/mod.rs|use crate::{app::{entry::Command}};' \
  'app/tag/mod.rs|use crate::{app::{mark::Mark, entry::{Command, Outcome}}};' \
  'app/tag/mod.rs|use crate::app::{mark::Mark, entry::{Command, Outcome}};' \
  'app/tag/mod.rs|use super::super::{app::entry::Command};' \
  $'app/tag/mod.rs|use crate::{\n    config,\n    app::entry::Command,\n};' \
  'app/mark/mod.rs|use crate::{app::entry::flow::Step};' \
  'app/mark/mod.rs|use crate::app::{entry::{flow::Step}};' \
  'app/entry/mod.rs|use super::tag::rule::helper;' \
  'app/entry/mod.rs|use super::tag::{rule::helper};' \
  'app/entry/flow.rs|use super::super::tag::{rule::helper};' \
  'app/entry/mod.rs|use super::{tag::{rule::helper}};' \
  'app/entry/mod.rs|use super::tag::{helper, rule::{self, sub::helper}};' \
  'app/entry/mod.rs|use crate::app::tag::{rule::helper};' \
  'app/entry/mod.rs|use crate::app::tag::rule::{helper};' \
  'app/entry/mod.rs|use super::tag::rule::*;' \
  'app/entry/mod.rs|use super::tag::{rule::*};' \
  $'app/entry/mod.rs|use super::tag::{\n    helper, // ok\n    rule::helper,\n};' \
  'app/tag/mod.rs|use crate::{app::nosuch::Command};'; do
  bad=$(tree "rel-up-$case_count")
  mkdir -p "$bad/crates/scribe-core/src/$(dirname "${spec%%|*}")"
  printf '%s\n' "${spec#*|}" >"$bad/crates/scribe-core/src/${spec%%|*}"
  expect fail check-dependency-direction.sh "$bad" \
    "an upward or reaching import in ${spec%%|*}: $(echo "${spec#*|}" | tr -s '\n ' ' ')"
done

# The downward twins of the grouped and relative spellings above are legal.
for spec in \
  'app/brief/mod.rs|use super::message::Command;' \
  'app/entry/mod.rs|use super::tag::Command;' \
  'app/entry/mod.rs|use super::tag::helper;' \
  'app/entry/mod.rs|use super::tag::{helper, Other};' \
  'app/entry/flow.rs|use super::super::tag::Command;' \
  'app/entry/flow.rs|use super::super::tag::{self, helper};' \
  'app/entry/mod.rs|use super::{tag::{helper, Other}};' \
  'app/entry/mod.rs|use crate::{app::tag::Command};' \
  'app/entry/mod.rs|use crate::{app::tag::{helper, Other}};' \
  'app/entry/mod.rs|use crate::app::tag::{helper, Other};' \
  'app/entry/mod.rs|use crate::{config, app::{tag::Command, mark::{Mark, Outcome}}};' \
  'app/entry/mod.rs|use crate::app::{tag::Command, mark::{Mark, Outcome}};' \
  $'app/entry/mod.rs|use crate::{\n    config,\n    app::tag::Command,\n};' \
  'app/entry/mod.rs|use super::tag::*;' \
  'app/entry/mod.rs|use crate::{config, runtime::Ctx};'; do
  ok=$(tree "rel-down-$case_count")
  mkdir -p "$ok/crates/scribe-core/src/$(dirname "${spec%%|*}")"
  printf '%s\n' "${spec#*|}" >"$ok/crates/scribe-core/src/${spec%%|*}"
  expect pass check-dependency-direction.sh "$ok" \
    "a downward import in ${spec%%|*}: $(echo "${spec#*|}" | tr -s '\n ' ' ')"
done

# The binary's compatibility paths cannot bypass an app's mod.rs. Keep the
# facade and its two glob sources in the fixture to exercise name resolution.
for spec in \
  'fail|brief/scan.rs|use crate::legacy::Draft;' \
  'fail|session/x.rs|use crate::check_agent_author;' \
  'fail|session/x.rs|use crate::{legacy as alias};' \
  'fail|session/x.rs|fn f() { crate::legacy_flow::step(); }' \
  'fail|session/x.rs|use crate::LegacyDraft;' \
  'pass|hook/x.rs|use crate::text::bytes_sha256;' \
  'pass|brief/scan.rs|use crate::app::proposal::Draft;' \
  'pass|brief/scan.rs|use crate::legacy::stale;' \
  'pass|session/x.rs|use crate::legacy::StoreItem;'; do
  fixture=$(tree "app-facade-$case_count")
  core="$fixture/crates/scribe-core/src"
  path=${spec#*|}
  mkdir -p "$core/app/"{proposal,brief,session,tag,hook}
  cat >>"$core/lib.rs" <<'RS'
pub mod legacy {
    pub use crate::app::brief::rule::*;
    pub use crate::app::proposal::rule::*;
    pub use scribe_store::StoreItem;
}
pub mod text { pub use scribe_store::digest::bytes_sha256; }
pub use legacy::Draft as LegacyDraft;
pub use app::tag::rule::check_agent_author;
pub use app::proposal::flow as legacy_flow;
RS
  printf 'pub struct Draft;\n' >"$core/app/proposal/rule.rs"
  printf 'pub fn stale() {}\n' >"$core/app/brief/rule.rs"
  printf '%s\n' "${spec##*|}" >"$core/app/${path%%|*}"
  expect "${spec%%|*}" check-dependency-direction.sh "$fixture" "app import $path"
  if [[ $spec == fail* ]] && ! grep -Fq 'reaches into' "$work/out"; then
    echo "check-gate: FAIL: missing app reach-in diagnostic for $path" >&2
    fail=1
  fi
done

for decl in 'mod extra;' 'pub mod extra;' 'mod r#extra;' 'pub mod r#extra;'; do
  bad=$(tree "root-$case_count")
  printf '//! core\npub mod app;\n%s\n' "$decl" >"$bad/crates/scribe-core/src/lib.rs"
  printf 'fn extra() {}\n' >"$bad/crates/scribe-core/src/extra.rs"
  expect fail check-dependency-direction.sh "$bad" "a root module declared \`$decl\` with no place"
done

# A raw identifier names the same root module as its plain spelling (ORB-28902):
# an unlisted raw root module fails with the canonical name in its diagnostic,
# and a raw spelling of a listed place still passes.
raw_root=$(tree root-raw-diagnostic)
printf '//! core\npub mod app;\npub mod r#extra;\n' >"$raw_root/crates/scribe-core/src/lib.rs"
printf 'fn extra() {}\n' >"$raw_root/crates/scribe-core/src/extra.rs"
expect fail check-dependency-direction.sh "$raw_root" \
  "a root module declared \`pub mod r#extra;\` with no place"
if ! grep -Fq "lib.rs declares the root module extra, which is not one of the places" \
  "$work/out"; then
  echo "check-gate: FAIL: raw root module lacks the canonical diagnostic" >&2
  fail=1
fi
raw_place=$(tree root-raw-place)
printf '//! core\npub mod app;\npub mod r#config;\n' >"$raw_place/crates/scribe-core/src/lib.rs"
expect pass check-dependency-direction.sh "$raw_place" \
  "a raw spelling of a listed root place \`pub mod r#config;\`"

# Inside scribe-store, codec/ converts bytes and does no I/O, and driver/ sets a
# storage mechanism up: codec/ imports neither the driver nor higher
# units and names neither cw-fs nor cw-sqlite. The driver imports only lower
# units. Clippy enforces the std::fs boundary.
store_tree() {
  local root
  root=$(tree "$1")
  mkdir -p "$root/crates/scribe-store/src/store" "$root/crates/scribe-store/src/repository" \
    "$root/crates/scribe-store/src/codec" "$root/crates/scribe-store/src/driver/sqlite/schema"
  printf '[package]\nname = "scribe-store"\nversion = "0.1.0"\n' \
    >"$root/crates/scribe-store/Cargo.toml"
  printf '//! store\n' >"$root/crates/scribe-store/src/lib.rs"
  printf '//! codec\n' >"$root/crates/scribe-store/src/codec/mod.rs"
  printf '//! driver\npub(crate) mod file;\npub(crate) mod sqlite;\n' \
    >"$root/crates/scribe-store/src/driver/mod.rs"
  printf '//! files\nuse crate::error::Result;\n' >"$root/crates/scribe-store/src/driver/file.rs"
  printf '//! sqlite\npub(crate) mod schema;\nuse cw_sqlite::Db;\n' \
    >"$root/crates/scribe-store/src/driver/sqlite/mod.rs"
  printf '//! schema\nconst V1: &str = "CREATE TABLE t (a TEXT) STRICT;";\n' \
    >"$root/crates/scribe-store/src/driver/sqlite/schema/mod.rs"
  echo "$root"
}
store=$(store_tree store-clean)
expect pass check-dependency-direction.sh "$store" \
  "a store whose codec does no I/O and whose driver imports nothing above it"
missing=$(store_tree store-codec-missing)
mv "$missing/crates/scribe-store/src/codec/mod.rs" "$missing/crates/scribe-store/src/codec/other.rs"
expect fail check-dependency-direction.sh "$missing" "a store without codec/mod.rs"

# Lower units cannot import the file-store legacy unit.
for file in driver/mod.rs codec/mod.rs contract/entry.rs; do
  for import in 'use crate::legacy::import;' 'use crate::{legacy::archive, error::Error};' \
    'fn f() { crate::legacy::forget::scrub(); }'; do
    bad=$(store_tree "store-legacy-$case_count")
    mkdir -p "$bad/crates/scribe-store/src/contract"
    printf '%s\n' "$import" >"$bad/crates/scribe-store/src/$file"
    expect fail check-dependency-direction.sh "$bad" \
      "lower store unit $file importing legacy: $import"
  done
done

# Cover the levels added to the store order, including the shared level.
for edge in contract:error error:digest error:redact digest:redact redact:digest \
  digest:driver redact:driver repository:legacy legacy:store; do
  lower=${edge%:*}
  higher=${edge#*:}
  bad=$(store_tree "store-order-$case_count")
  mkdir -p "$bad/crates/scribe-store/src/contract" "$bad/crates/scribe-store/src/legacy"
  case "$lower" in
    contract | repository | legacy) file="$lower/mod.rs" ;;
    *) file="$lower.rs" ;;
  esac
  printf 'use crate::%s;\n' "$higher" >"$bad/crates/scribe-store/src/$file"
  expect fail check-dependency-direction.sh "$bad" "store order rejects $lower -> $higher"
  if ! grep -Fq "$lower/ cannot import $higher/ under the store unit rules" "$work/out"; then
    echo "check-gate: FAIL: missing store order diagnostic for $lower -> $higher" >&2
    fail=1
  fi
done

ok=$(store_tree store-order-downward)
printf 'use crate::contract::entry;\n' >"$ok/crates/scribe-store/src/error.rs"
printf 'use crate::error::Error;\n' >"$ok/crates/scribe-store/src/digest.rs"
printf 'use crate::redact::Redactor;\n' >>"$ok/crates/scribe-store/src/driver/mod.rs"
printf 'use crate::codec::FORMAT;\n' >"$ok/crates/scribe-store/src/repository/mod.rs"
expect pass check-dependency-direction.sh "$ok" "downward imports in the store order"

# codec/: each import fails in any file of the unit, through direct, relative,
# grouped, inline and root-alias paths.
for file in codec/mod.rs codec/entry.rs; do
  for import in 'use crate::driver::files;' 'use cw_fs::Cap;' \
    'use cw_sqlite::Db;' 'use crate::store::export;' 'use crate::repository::ids;' \
    'use crate::Store;' \
    'use crate::{error::Error, driver::{files, sqlite}};' \
    'fn f() { crate::driver::file::read(); }' \
    $'use crate::{\n    error::Error,\n    store::export,\n};' \
    'pub (crate) use crate::driver::{files};' \
    'fn f(s: &crate::Store) {}'; do
    bad=$(store_tree "store-codec-$case_count")
    printf '%s\n' "$import" >"$bad/crates/scribe-store/src/$file"
    expect fail check-dependency-direction.sh "$bad" \
      "a store $file with: $(echo "$import" | tr -s '\n ' ' ')"
  done
done
for clean_import in 'use crate::error::{Error, Result};' \
  'use crate::{error::Error, session::SessionRecord};' \
  'use super::log::check_log;' 'use crate::StoreTag;' $'/*\nuse crate::driver::files;\n*/' \
  '// use crate::store::export;' 'const TEXT: &str = "use crate::Store;";' \
  'struct Example { files: Vec<String> }' 'fn f(files: usize) { let files = files + 1; }'; do
  ok=$(store_tree "store-codec-near-$case_count")
  printf '%s\n' "$clean_import" >"$ok/crates/scribe-store/src/codec/mod.rs"
  expect pass check-dependency-direction.sh "$ok" "a store codec with: $clean_import"
done

# Delimiters in line comments and literals cannot hide a later live import.
# Check the diagnostic as well as the exit status: blanking must keep lines.
for prefix in '// glob dir/*' 'const P: &str = "/*";' \
  'const P: &str = r#"/*"#;' 'const P: &str = "escaped \" /*";'; do
  bad=$(store_tree "store-lex-$case_count")
  printf '%s\nuse crate::{error::Error, driver::files};\n/* trailing note */\n' "$prefix" \
    >"$bad/crates/scribe-store/src/codec/mod.rs"
  expect fail check-dependency-direction.sh "$bad" "a live import after $prefix"
  if ! grep -Fq "crates/scribe-store/src/codec/mod.rs:2:" "$work/out"; then
    echo "check-gate: FAIL: missing line 2 diagnostic for codec/mod.rs after $prefix" >&2
    fail=1
  fi
done
ok=$(store_tree "store-nested-lex-$case_count")
printf '%s\n' '/* outer /* inner */' 'use crate::{error::Error, driver::files};' '*/' \
  >"$ok/crates/scribe-store/src/codec/mod.rs"
expect pass check-dependency-direction.sh "$ok" "a grouped import inside nested block comments"
printf '%s\n' 'const TEXT: &str = r#"' 'use crate::{error::Error, driver::files};' '"#;' \
  >"$ok/crates/scribe-store/src/codec/mod.rs"
expect pass check-dependency-direction.sh "$ok" "a grouped import inside a raw string"

# A relative path resolves from the file it is in.
for spec in 'codec/mod.rs|use super::driver::files;' \
  'codec/entry.rs|use super::super::driver::files;' \
  'codec/entry.rs|use super::super::Store;'; do
  bad=$(store_tree "store-codec-rel-$case_count")
  printf '%s\n' "${spec#*|}" >"$bad/crates/scribe-store/src/${spec%%|*}"
  expect fail check-dependency-direction.sh "$bad" "a store ${spec%%|*} with: ${spec#*|}"
  if ! grep -Fq "codec/ converts bytes and does no I/O" "$work/out"; then
    echo "check-gate: FAIL: missing codec/ diagnostic for ${spec%%|*} with ${spec#*|}" >&2
    fail=1
  fi
done

# A root re-export resolves to the unit it names: codec/ reaching store/ or Store
# through one fails.
alias_bad=$(store_tree store-codec-alias)
printf '//! store\nmod store;\npub use crate::store::tx::FixtureRow;\n' \
  >"$alias_bad/crates/scribe-store/src/lib.rs"
printf '//! transaction\npub struct FixtureRow;\n' >"$alias_bad/crates/scribe-store/src/store/tx.rs"
printf 'use crate::FixtureRow;\n' >"$alias_bad/crates/scribe-store/src/codec/mod.rs"
expect fail check-dependency-direction.sh "$alias_bad" \
  "a store codec importing store/ through a root re-export"
if ! grep -Fq "codec/ converts bytes and does no I/O" "$work/out"; then
  echo "check-gate: FAIL: missing codec/ diagnostic through a root re-export" >&2
  fail=1
fi

# driver/: each import fails in any file of the unit.
for file in driver/mod.rs driver/sqlite/mod.rs driver/sqlite/schema/mod.rs; do
  for import in 'use crate::store::export;' 'use crate::repository::ids;' \
    'use crate::codec::FORMAT;' \
    'use crate::Store;' 'use crate::{error::Result, codec::encode_entry};' \
    'fn f() { crate::store::export::put(); }' 'fn f(s: &crate::Store) {}'; do
    bad=$(store_tree "store-driver-$case_count")
    printf '%s\n' "$import" >>"$bad/crates/scribe-store/src/$file"
    expect fail check-dependency-direction.sh "$bad" "a store $file with: $import"
    if ! grep -Fq "driver/ sets a storage mechanism up" "$work/out"; then
      echo "check-gate: FAIL: missing driver/ diagnostic for $file with $import" >&2
      fail=1
    fi
  done
done
for clean_import in 'use crate::error::{Error, Result};' \
  'use crate::driver::sqlite::DEFAULT_LOCK_WAIT;' \
  'use super::files;' '// use crate::store::export;' 'struct StoreRoot;'; do
  ok=$(store_tree "store-driver-near-$case_count")
  printf '%s\n' "$clean_import" >>"$ok/crates/scribe-store/src/driver/sqlite/mod.rs"
  expect pass check-dependency-direction.sh "$ok" "a store driver/sqlite with: $clean_import"
done

# A repository handle cannot depend on store/, legacy/ or Store.
for file in mod.rs message.rs document.rs stamp.rs tombstone.rs entry.rs proposal.rs tag.rs \
  mark.rs pickup.rs \
  group/mod.rs group/membership.rs group/nested/row.rs \
  session/mod.rs session/row.rs session/nested/row.rs \
  memory/mod.rs memory/row.rs memory/nested/row.rs; do
  for import in 'use crate::store::export;' 'use crate::{store, error::Error};' \
    'use crate::Store;' 'fn f(s: &Store) {}'; do
    bad=$(store_tree "store-folded-$case_count")
    path="$bad/crates/scribe-store/src/repository/$file"
    mkdir -p "$(dirname "$path")"
    printf '%s\n' "$import" >"$path"
    expect fail check-dependency-direction.sh "$bad" "repository/$file with: $import"
  done
  ok=$(store_tree "store-folded-clean-$case_count")
  path="$ok/crates/scribe-store/src/repository/$file"
  mkdir -p "$(dirname "$path")"
  printf '%s\n' 'use crate::driver::sqlite::Conn;' \
    '// Store and crate::store are mentions in a comment' >"$path"
  expect pass check-dependency-direction.sh "$ok" "repository/$file using the driver"
done
for import in 'use crate::legacy::forget;' 'use crate::{legacy as old, error::Error};' \
  'use super::super::legacy::forget;' 'fn f() { crate::legacy::forget::scrub_entry(); }'; do
  bad=$(store_tree "store-repository-legacy-$case_count")
  printf '%s\n' "$import" >"$bad/crates/scribe-store/src/repository/entry.rs"
  expect fail check-dependency-direction.sh "$bad" "a repository handle with: $import"
done
for import in 'impl Store {}' 'use crate::Store as Root;' 'use crate::store::tx::ImportFacts;'; do
  bad=$(store_tree "store-legacy-dependency-$case_count")
  mkdir -p "$bad/crates/scribe-store/src/legacy"
  printf '%s\n' "$import" >"$bad/crates/scribe-store/src/legacy/import.rs"
  expect fail check-dependency-direction.sh "$bad" "legacy import with: $import"
done
ok=$(store_tree "store-legacy-repository-$case_count")
mkdir -p "$ok/crates/scribe-store/src/legacy"
printf '%s\n' 'use crate::repository::documents;' >"$ok/crates/scribe-store/src/legacy/import.rs"
printf '%s\n' 'use crate::legacy::import;' >"$ok/crates/scribe-store/src/store/tx.rs"
expect pass check-dependency-direction.sh "$ok" \
  "write composition using legacy and legacy using a repository"

for path in repository/sessions.rs repository/sessions/export.rs repository/memory.rs; do
  bad=$(store_tree "store-retired-store-path-$case_count")
  mkdir -p "$(dirname "$bad/crates/scribe-store/src/$path")"
  touch "$bad/crates/scribe-store/src/$path"
  expect fail check-dependency-direction.sh "$bad" "a retired repository path $path"
done

# Store-wide code may use folded repositories.
ok=$(store_tree "store-export-leaf-$case_count")
printf 'use crate::driver::sqlite::Conn;\n' >"$ok/crates/scribe-store/src/repository/document.rs"
printf 'pub(crate) use crate::repository::document::moved;\n' \
  >"$ok/crates/scribe-store/src/store/mod.rs"
expect pass check-dependency-direction.sh "$ok" "store/ re-exporting a repository leaf"

# Only driver/sqlite/ names cw-sqlite and rusqlite.
for file in driver/file.rs driver/mod.rs codec/mod.rs repository/id.rs legacy/import.rs \
  store/tx.rs; do
  bad=$(store_tree "store-sqlite-$case_count")
  mkdir -p "$(dirname "$bad/crates/scribe-store/src/$file")"
  printf 'use cw_sqlite::rusqlite::Connection;\n' >>"$bad/crates/scribe-store/src/$file"
  expect fail check-dependency-direction.sh "$bad" "rusqlite named in $file"
done
for file in driver/sqlite/scope.rs driver/sqlite/mod.rs; do
  ok=$(store_tree "store-sqlite-ok-$case_count")
  printf 'use cw_sqlite::rusqlite::Connection;\n' >"$ok/crates/scribe-store/src/$file"
  expect pass check-dependency-direction.sh "$ok" "rusqlite named in $file"
done

# A statement that changes the schema appears only under driver/sqlite/schema/,
# in any keyword case, with whitespace in the decoded SQL, including escaped
# newlines and a space preserved before a Rust line continuation.
# Check the key spellings against rustc's values as well as the gate below.
cat >"$work/schema-values.rs" <<'RS'
fn main() {
    assert_eq!("SELECT create\
    table FROM t;", "SELECT createtable FROM t;");
    assert_eq!("DROP \
    INDEX t_a;", "DROP INDEX t_a;");
    assert_eq!("create\x0atable t (a TEXT);", "create\ntable t (a TEXT);");
}
RS
rustc "$work/schema-values.rs" -o "$work/schema-values"
"$work/schema-values"
for stmt in 'CREATE TABLE t (a TEXT) STRICT;' 'ALTER TABLE t ADD COLUMN b TEXT;' 'DROP TABLE t;' \
  'CREATE INDEX t_a ON t (a);' 'CREATE UNIQUE INDEX t_a ON t (a);' 'DROP INDEX t_a;' \
  'CREATE TRIGGER t_ai AFTER INSERT ON t BEGIN SELECT 1; END;' 'DROP TRIGGER t_ai;' \
  'CREATE VIRTUAL TABLE f USING fts5(a);' 'CREATE VIEW v AS SELECT 1;' \
  'create table t (a text) strict;' 'Alter Table t add column b TEXT;' 'drop TABLE t;' \
  'create index t_a on t (a);' 'create UNIQUE index t_a on t (a);' 'DROP index t_a;' \
  'create virtual table f using fts5(a);' 'create View v as select 1;' \
  'Create Temp Table t2 (a text);' 'create temporary view v2 as select 1;' \
  $'CREATE\n    TABLE t (a TEXT);' 'CREATE\nTABLE t (a TEXT);' 'ALTER\tTABLE t ADD COLUMN b TEXT;' \
  $'DROP \\\n    INDEX t_a;' 'create\x0atable t (a TEXT);' \
  'select 1;\nCREATE TABLE t (a TEXT);' 'select 1;\tdrop table t;'; do
  bad=$(store_tree "store-schema-$case_count")
  printf 'const S: &str = "%s";\n' "$stmt" >"$bad/crates/scribe-store/src/store/tx.rs"
  expect fail check-dependency-direction.sh "$bad" "store/tx.rs holding: $stmt"
  if ! grep -Fq "belongs in a step under scribe-store's driver/sqlite/schema/" "$work/out"; then
    echo "check-gate: FAIL: missing schema-statement diagnostic for $stmt" >&2
    fail=1
  fi
  if ! grep -Fq "store/tx.rs:1:const S: &str = \"${stmt%%$'\n'*}" "$work/out"; then
    echo "check-gate: FAIL: missing offending source line for $stmt" >&2
    fail=1
  fi
  ok=$(store_tree "store-schema-ok-$case_count")
  printf 'pub(super) const S: &str = "%s";\n' "$stmt" \
    >"$ok/crates/scribe-store/src/driver/sqlite/schema/docs.rs"
  expect pass check-dependency-direction.sh "$ok" "driver/sqlite/schema/docs.rs holding: $stmt"
done
# A single-quoted value is data, but DDL around one is still DDL.
for stmt in "SELECT 'x'; create table t (a text);" "SELECT 'it''s'; DROP TABLE t;" \
  "SELECT '''' ; Create Table t (a text);" "-- it's\nCREATE TABLE t (a TEXT);" \
  "SELECT 'create table'; ALTER TABLE t ADD COLUMN b TEXT;"; do
  bad=$(store_tree "store-schema-quoted-$case_count")
  printf 'const S: &str = "%s";\n' "$stmt" >"$bad/crates/scribe-store/src/store/tx.rs"
  expect fail check-dependency-direction.sh "$bad" \
    "store/tx.rs holding DDL beside a quoted value: $stmt"
done
# An apostrophe inside a double-quoted identifier must not start a single-
# quoted value that hides later DDL. Keep the same SQL allowed in migrations.
identifier_stmt=$'SELECT 1 AS \\"it\'s\\"; CREATE TABLE t (value TEXT DEFAULT \'hello\');'
bad=$(store_tree "store-schema-quoted-identifier-$case_count")
printf 'const S: &str = "%s";\n' "$identifier_stmt" >"$bad/crates/scribe-store/src/store/tx.rs"
expect fail check-dependency-direction.sh "$bad" "DDL after an apostrophe-bearing quoted identifier"
if ! grep -Fq "belongs in a step under scribe-store's driver/sqlite/schema/" "$work/out"; then
  echo "check-gate: FAIL: quoted-identifier fixture lacks the schema-statement diagnostic" >&2
  fail=1
fi
ok=$(store_tree "store-schema-quoted-identifier-ok-$case_count")
printf 'const S: &str = "SELECT '\''create table'\'';";\n' \
  >"$ok/crates/scribe-store/src/store/tx.rs"
expect pass check-dependency-direction.sh "$ok" "a schema keyword inside a single-quoted value"
ok=$(store_tree "store-schema-quoted-identifier-migration-$case_count")
printf 'pub(super) const S: &str = "%s";\n' "$identifier_stmt" \
  >"$ok/crates/scribe-store/src/driver/sqlite/schema/docs.rs"
expect pass check-dependency-direction.sh "$ok" \
  "DDL after an apostrophe-bearing quoted identifier in a migration"
bad=$(store_tree "store-schema-source-line")
printf 'const S: &str = "select 1;\nCREATE TABLE t (a TEXT);";\n' \
  >"$bad/crates/scribe-store/src/store/tx.rs"
expect fail check-dependency-direction.sh "$bad" "DDL on the second line of a literal"
if ! grep -Fq 'store/tx.rs:2:CREATE TABLE t (a TEXT);";' "$work/out"; then
  echo "check-gate: FAIL: schema diagnostic did not retain the offending source line" >&2
  fail=1
fi
for text in '// CREATE TABLE t (a TEXT);' '// create table t (a text);' \
  'const S: &str = "SELECT created FROM t; DELETE FROM t";' \
  'const S: &str = "INSERT INTO t (a) VALUES (1)";' \
  'const S: &str = "select created, dropped from t where tablet = 1";' \
  'const S: &str = "update t set index_no = 2 where drop_at is null";' \
  'const S: &str = "create a table of contents";' \
  'const S: &str = r"create\ntable t (a TEXT);";' \
  $'const S: &str = "select drop\n    tablet from t";' \
  $'const S: &str = "SELECT create\\\n    table FROM t;";' \
  "const S: &str = \"SELECT 'create table';\";" \
  "const S: &str = \"select 'CREATE  TABLE t (a TEXT)' as v;\";" \
  "const S: &str = \"SELECT 'it''s a create table' FROM t;\";" \
  "const S: &str = \"SELECT '''drop table''' FROM t;\";" \
  "const S: &str = r#\"SELECT 'alter table x' FROM t;\"#;" \
  $'const S: &str = "SELECT \'create\\ntable\' FROM t;";' \
  "const S: &str = \"SELECT 'x' FROM t WHERE a = 'create table';\";"; do
  ok=$(store_tree "store-schema-near-$case_count")
  printf '%s\n' "$text" >"$ok/crates/scribe-store/src/store/tx.rs"
  expect pass check-dependency-direction.sh "$ok" "store/tx.rs holding: $text"
done

# scribe-store opens, configures and migrates scribe.db only through cw-sqlite.
for pragma in 'PRAGMA journal_mode = WAL' 'PRAGMA synchronous = FULL' 'PRAGMA user_version = 1' \
  'conn.busy_timeout(wait)'; do
  bad=$(store_tree "store-pragma-$case_count")
  printf '//! store\nlet _ = "%s";\n' "$pragma" >"$bad/crates/scribe-store/src/store/mod.rs"
  expect fail check-dependency-direction.sh "$bad" \
    "scribe-store store/mod.rs setting $pragma directly"
done

# --- check-dependency-direction.sh: unit import cycles & in-layer order (STD-02 R6, R39) ---
# The directory itself is retired, along with the flat db and seed files.
for retired in crates/scribe-store/src/db crates/scribe-store/src/db.rs \
  crates/scribe-store/src/seed.rs; do
  bad=$(store_tree "store-retired-$case_count")
  if [[ "$retired" == */db ]]; then
    mkdir "$bad/$retired"
  else
    printf '//! retired module\n' >"$bad/$retired"
  fi
  expect fail check-dependency-direction.sh "$bad" "retired store path $retired"
  if ! grep -Fq "retired path exists again: $retired" "$work/out"; then
    echo "check-gate: FAIL: missing retired-path diagnostic for $retired" >&2
    fail=1
  fi
done

# 1. Crate-level cycle (two crates mutually depending in [dependencies]).
cyc_crate=$(tree cycle-crate-bad)
printf '[package]\nname = "scribe-core"\n\n[dependencies]\nscribe = { path = "../scribe" }\n' \
  >"$cyc_crate/crates/scribe-core/Cargo.toml"
expect fail check-dependency-direction.sh "$cyc_crate" \
  "a crate-level import cycle (scribe <-> scribe-core)"
if ! grep -Fq "crate import cycle:" "$work/out"; then
  echo "check-gate: FAIL: missing crate import cycle diagnostic" >&2
  fail=1
fi

# Cargo resolves a dependency by its `package`, not its table key, and accepts
# the same dependency as an inline entry, a dotted key or a subtable. Mix the
# forms on both sides of the cycle: each pair must still report it.
n_scribe=0
for scribe_dep in \
  $'[dependencies]\nrenamed-core = { path = "../scribe-core", package = "scribe-core" }\n' \
  $'[dependencies]\nrenamed-core.path = "../scribe-core"\nrenamed-core.package = "scribe-core"\n' \
  $'[dependencies.renamed-core]\npath = "../scribe-core"\npackage = "scribe-core"\n' \
  $'[dependencies]\nrenamed-core.workspace = true\n'; do
  for core_dep in \
    $'[dependencies]\nback = { path = "../scribe", package = "scribe" }\n' \
    $'[dependencies]\nback.path = "../scribe"\nback.package = "scribe"\n' \
    $'[dependencies.back]\npath = "../scribe"\npackage = "scribe"\n' \
    $'[target.\'cfg(unix)\'.dependencies.back]\npackage = "scribe"\npath = "../scribe"\n' \
    $'[build-dependencies]\nscribe = { path = "../scribe" }\n'; do
    n_scribe=$((n_scribe + 1))
    mixed=$(tree "cycle-crate-mixed-$n_scribe")
    printf \
      '[workspace]\nmembers = ["crates/scribe", "crates/scribe-core"]\n\n[workspace.dependencies]\nrenamed-core = { path = "crates/scribe-core", package = "scribe-core" }\n' \
      >"$mixed/Cargo.toml"
    printf '[package]\nname = "scribe"\nversion = "0.1.0"\n\n%s' "$scribe_dep" \
      >"$mixed/crates/scribe/Cargo.toml"
    printf '[package]\nname = "scribe-core"\nversion = "0.1.0"\n\n%s' "$core_dep" \
      >"$mixed/crates/scribe-core/Cargo.toml"
    expect fail check-dependency-direction.sh "$mixed" \
      "a crate cycle through mixed dependency forms ($n_scribe)"
    if ! grep -Fq "crate import cycle:" "$work/out"; then
      echo "check-gate: FAIL: missing crate import cycle diagnostic for mixed forms ($n_scribe)" >&2
      cat "$work/out" >&2
      fail=1
    fi
  done
done

# Quoted structural keys, whitespace in target headers and root workspace
# dotted declarations resolve to the same package as their conventional forms.
for form in quoted-inline quoted-dotted quoted-top-dotted quoted-subtable quoted-attr-subkey \
  spaced-target workspace-dotted workspace-top-dotted workspace-table; do
  for package in rusqlite serde; do
    fixture=$(tree "dependency-spelling-$form-$package")
    case "$form" in
      quoted-inline) decl="[dependencies]
sql = { version = '1', 'package' = '$package' }" ;;
      quoted-dotted) decl="[dependencies]
sql.\"package\" = '$package'
sql.version = '1'" ;;
      quoted-top-dotted) decl="'dependencies' . sql = { version = '1', package = '$package' }" ;;
      quoted-subtable) decl="[\"dependencies\" . sql]
'package' = '$package'
version = '1'" ;;
      quoted-attr-subkey) decl="[dependencies]
$package.\"version\" = '1'" ;;
      spaced-target) decl="[target . 'cfg(unix)' . \"dependencies\"]
$package = '1'" ;;
      workspace-top-dotted)
        printf \
          'workspace.members = ["crates/scribe", "crates/scribe-core"]\nworkspace.dependencies.sql = { version = "1", package = "%s" }\n' \
          "$package" >"$fixture/Cargo.toml"
        decl="[dependencies]
sql.'workspace' = true"
        ;;
      workspace-dotted | workspace-table)
        if [[ "$form" == workspace-dotted ]]; then
          printf \
            '[workspace]\nmembers = ["crates/scribe", "crates/scribe-core"]\ndependencies.sql = { version = "1", package = "%s" }\n' \
            "$package" >"$fixture/Cargo.toml"
        else
          printf \
            '[workspace]\nmembers = ["crates/scribe", "crates/scribe-core"]\n[workspace.dependencies]\nsql = { version = "1", package = "%s" }\n' \
            "$package" >"$fixture/Cargo.toml"
        fi
        decl="[dependencies]
sql.'workspace' = true"
        ;;
    esac
    if [[ "$form" == quoted-top-dotted ]]; then
      printf '%s\n\n[package]\nname = "scribe"\nversion = "0.1.0"\n' "$decl" \
        >"$fixture/crates/scribe/Cargo.toml"
    else
      printf '[package]\nname = "scribe"\nversion = "0.1.0"\n\n%s\n' "$decl" \
        >"$fixture/crates/scribe/Cargo.toml"
    fi
    if [[ "$package" == rusqlite ]]; then
      expect fail check-dependency-direction.sh "$fixture" "$form resolves banned rusqlite"
      if ! grep -Fq "must not depend on rusqlite" "$work/out"; then
        echo "check-gate: FAIL: missing rusqlite diagnostic for $form" >&2
        fail=1
      fi
    else
      expect pass check-dependency-direction.sh "$fixture" "$form resolves allowed serde"
    fi
  done
done

# A quoted dotted subkey declares its dependency as the bare spelling does: the
# `scribe."path"` back edge closes the crate cycle, and its acyclic twin passes.
# A root `workspace.dependencies.<alias>` written as top-level dotted keys
# (no [workspace] header) names the package a member inherits (ORB-29129).
cyc_quoted=$(tree cycle-crate-quoted-subkey)
printf \
  '[package]\nname = "scribe-core"\nversion = "0.1.0"\n\n[dependencies]\nscribe."path" = "../scribe"\n' \
  >"$cyc_quoted/crates/scribe-core/Cargo.toml"
expect fail check-dependency-direction.sh "$cyc_quoted" \
  "a crate cycle closed by a quoted dotted subkey"
if ! grep -Fq "crate import cycle:" "$work/out"; then
  echo "check-gate: FAIL: missing crate import cycle diagnostic for a quoted dotted subkey" >&2
  fail=1
fi
cyc_quoted_ok=$(tree cycle-crate-quoted-subkey-clean)
printf \
  '[package]\nname = "scribe-core"\nversion = "0.1.0"\n\n[dependencies]\nserde."version" = "1"\n' \
  >"$cyc_quoted_ok/crates/scribe-core/Cargo.toml"
expect pass check-dependency-direction.sh "$cyc_quoted_ok" "an acyclic quoted dotted subkey"

cyc_ws_top=$(tree cycle-workspace-top-dotted)
printf \
  'workspace.members = ["crates/scribe", "crates/scribe-core"]\nworkspace.dependencies.back = { path = "crates/scribe", package = "scribe" }\n' \
  >"$cyc_ws_top/Cargo.toml"
printf \
  '[package]\nname = "scribe-core"\nversion = "0.1.0"\n\n[dependencies]\nback.workspace = true\n' \
  >"$cyc_ws_top/crates/scribe-core/Cargo.toml"
expect fail check-dependency-direction.sh "$cyc_ws_top" \
  "a crate cycle through a top-level workspace.dependencies alias"
if ! grep -Fq "crate import cycle:" "$work/out"; then
  echo "check-gate: FAIL: missing crate import cycle diagnostic for a top-level workspace alias" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

# A dotted `workspace.dependencies.*` line under [workspace.metadata] or
# [package.metadata] is metadata, not a workspace dependency (ORB-29133): it
# must neither mask a banned crate / cycle edge nor taint a clean alias.
meta_masked=$(tree cycle-workspace-metadata-masked)
printf \
  '[workspace]\nmembers = ["crates/scribe", "crates/scribe-core"]\n\n[workspace.dependencies]\nback = { path = "crates/scribe", package = "scribe" }\n\n[workspace.metadata]\nworkspace.dependencies.back = { package = "serde" }\n' \
  >"$meta_masked/Cargo.toml"
printf \
  '[package]\nname = "scribe-core"\nversion = "0.1.0"\n\n[dependencies]\nback.workspace = true\n' \
  >"$meta_masked/crates/scribe-core/Cargo.toml"
expect fail check-dependency-direction.sh "$meta_masked" \
  "a crate cycle masked by [workspace.metadata] still fails"
if ! grep -Fq "crate import cycle:" "$work/out"; then
  echo "check-gate: FAIL: missing crate import cycle diagnostic for a [workspace.metadata] mask" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

meta_clean=$(tree workspace-metadata-clean)
printf \
  '[workspace]\nmembers = ["crates/scribe", "crates/scribe-core"]\n\n[workspace.dependencies]\nmydep = { path = "crates/scribe-core", package = "scribe-core" }\n\n[workspace.metadata]\nworkspace.dependencies.mydep = { package = "rusqlite" }\n' \
  >"$meta_clean/Cargo.toml"
printf '[package]\nname = "scribe"\nversion = "0.1.0"\n\n[dependencies]\nmydep.workspace = true\n' \
  >"$meta_clean/crates/scribe/Cargo.toml"
expect pass check-dependency-direction.sh "$meta_clean" \
  "a clean alias with a [workspace.metadata] rusqlite mask"

pkgmeta_masked=$(tree cycle-package-metadata-masked)
rm -rf "$pkgmeta_masked/crates/scribe"
mkdir -p "$pkgmeta_masked/src"
printf 'fn main() {}\n' >"$pkgmeta_masked/src/main.rs"
printf \
  '[package]\nname = "scribe"\nversion = "0.1.0"\n\n[dependencies]\nscribe-core = { path = "crates/scribe-core" }\n\n[workspace]\nmembers = ["crates/scribe-core"]\n\n[workspace.dependencies]\nback = { path = ".", package = "scribe" }\n\n[package.metadata]\nworkspace.dependencies.back = { package = "serde" }\n' \
  >"$pkgmeta_masked/Cargo.toml"
printf \
  '[package]\nname = "scribe-core"\nversion = "0.1.0"\n\n[dependencies]\nback.workspace = true\n' \
  >"$pkgmeta_masked/crates/scribe-core/Cargo.toml"
expect fail check-dependency-direction.sh "$pkgmeta_masked" \
  "a crate cycle masked by [package.metadata] still fails"
if ! grep -Fq "crate import cycle:" "$work/out"; then
  echo "check-gate: FAIL: missing crate import cycle diagnostic for a [package.metadata] mask" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

pkgmeta_clean=$(tree package-metadata-clean)
rm -rf "$pkgmeta_clean/crates/scribe"
mkdir -p "$pkgmeta_clean/src"
printf 'fn main() {}\n' >"$pkgmeta_clean/src/main.rs"
printf \
  '[package]\nname = "scribe"\nversion = "0.1.0"\n\n[dependencies]\nmydep.workspace = true\n\n[workspace]\nmembers = ["crates/scribe-core"]\n\n[workspace.dependencies]\nmydep = { path = "crates/scribe-core", package = "scribe-core" }\n\n[package.metadata]\nworkspace.dependencies.mydep = { package = "rusqlite" }\n' \
  >"$pkgmeta_clean/Cargo.toml"
expect pass check-dependency-direction.sh "$pkgmeta_clean" \
  "a clean alias with a [package.metadata] rusqlite mask"

# Top-level multiline arrays and multiline strings whose continuation lines
# begin with `[` must not clear top-level state (`top`) before subsequent
# `workspace.dependencies.*` declarations (ORB-29207).
for ml_kind in array basic-str literal-str; do
  case "$ml_kind" in
    array)
      ml_val=$'workspace.metadata.grid = [\n  ["a"],\n]'
      ;;
    basic-str)
      ml_val=$'workspace.metadata.note = """\n[note]\n'
      ml_val+=$'workspace.dependencies.clean = { package = "rusqlite" }\n"""'
      ;;
    literal-str)
      ml_val=$'workspace.metadata.note = \x27\x27\x27\n[note]\n'
      ml_val+=$'workspace.dependencies.clean = { package = "rusqlite" }\n\x27\x27\x27'
      ;;
  esac

  ml_bad=$(tree "multiline-$ml_kind-bad")
  printf \
    'workspace.members = ["crates/scribe", "crates/scribe-core"]\n%s\nworkspace.dependencies.bad = { path = "crates/scribe", package = "scribe" }\n' \
    "$ml_val" >"$ml_bad/Cargo.toml"
  printf \
    '[package]\nname = "scribe-core"\nversion = "0.1.0"\n\n[dependencies]\nbad.workspace = true\n' \
    >"$ml_bad/crates/scribe-core/Cargo.toml"
  expect fail check-dependency-direction.sh "$ml_bad" \
    "a crate cycle after a top-level multiline $ml_kind starting with ["
  if ! grep -Fq "crate import cycle:" "$work/out"; then
    echo "check-gate: FAIL: missing crate import cycle diagnostic after multiline $ml_kind" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi

  ml_banned=$(tree "multiline-$ml_kind-banned")
  printf \
    'workspace.members = ["crates/scribe", "crates/scribe-core"]\n%s\nworkspace.dependencies.sql = { version = "0.43", package = "rusqlite" }\n' \
    "$ml_val" >"$ml_banned/Cargo.toml"
  printf \
    '[package]\nname = "scribe"\nversion = "0.1.0"\n\n[dependencies]\nscribe-core = { path = "../scribe-core" }\nsql.workspace = true\n' \
    >"$ml_banned/crates/scribe/Cargo.toml"
  expect fail check-dependency-direction.sh "$ml_banned" \
    "a banned crate after a top-level multiline $ml_kind starting with ["
  if ! grep -Fq "must not depend on rusqlite" "$work/out"; then
    echo "check-gate: FAIL: missing rusqlite diagnostic after multiline $ml_kind" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi

  ml_clean=$(tree "multiline-$ml_kind-clean")
  printf \
    'workspace.members = ["crates/scribe", "crates/scribe-core"]\n%s\nworkspace.dependencies.clean = { path = "crates/scribe-core", package = "scribe-core" }\n' \
    "$ml_val" >"$ml_clean/Cargo.toml"
  printf \
    '[package]\nname = "scribe"\nversion = "0.1.0"\n\n[dependencies]\nclean.workspace = true\n' \
    >"$ml_clean/crates/scribe/Cargo.toml"
  expect pass check-dependency-direction.sh "$ml_clean" \
    "a clean alias after a top-level multiline $ml_kind starting with ["
done

# Member top-level dotted `dependencies.*` after a multiline array starting with
# `[` stays enforced, while `[package.metadata]` dotted keys stay ignored.
member_ml_bad=$(tree member-multiline-bad)
printf \
  'package.name = "scribe"\npackage.version = "0.1.0"\npackage.metadata.grid = [\n  ["a"],\n]\ndependencies.sql = { version = "0.43", package = "rusqlite" }\n' \
  >"$member_ml_bad/crates/scribe/Cargo.toml"
expect fail check-dependency-direction.sh "$member_ml_bad" \
  "member top-level dotted dependency after multiline array starting with ["
if ! grep -Fq "must not depend on rusqlite" "$work/out"; then
  echo "check-gate: FAIL: missing rusqlite diagnostic for member top-level multiline array" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

member_meta_clean=$(tree member-metadata-clean)
printf \
  '[package]\nname = "scribe"\nversion = "0.1.0"\n\n[dependencies]\nscribe-core = { path = "../scribe-core" }\n\n[package.metadata]\ndependencies.rusqlite = "0.43"\n' \
  >"$member_meta_clean/crates/scribe/Cargo.toml"
expect pass check-dependency-direction.sh "$member_meta_clean" \
  "member [package.metadata] dotted dependencies.rusqlite is ignored"

# The same forms without a back edge are legal: an aliased scribe -> scribe-core
# edge, and an alias that merely reuses an internal crate's name for an
# external package, are not cycles.
for scribe_dep in \
  $'[dependencies]\nrenamed-core = { path = "../scribe-core", package = "scribe-core" }\n' \
  $'[dependencies.renamed-core]\npath = "../scribe-core"\npackage = "scribe-core"\n'; do
  for core_dep in \
    $'[dependencies]\nscribe = { version = "1", package = "serde" }\n' \
    $'[dependencies.scribe]\nversion = "1"\npackage = "serde"\n' \
    $'[dev-dependencies]\nback = { path = "../scribe", package = "scribe" }\n' \
    $'[dev-dependencies.back]\npath = "../scribe"\npackage = "scribe"\n'; do
    n_scribe=$((n_scribe + 1))
    legal=$(tree "cycle-crate-aliased-clean-$n_scribe")
    printf '[package]\nname = "scribe"\n\n%s' "$scribe_dep" >"$legal/crates/scribe/Cargo.toml"
    printf '[package]\nname = "scribe-core"\n\n%s' "$core_dep" \
      >"$legal/crates/scribe-core/Cargo.toml"
    expect pass check-dependency-direction.sh "$legal" "an acyclic aliased dependency ($n_scribe)"
  done
done

# The allowlist reads the package too: an alias cannot hide a banned crate.
for banned_dep in \
  $'sql = { version = "0.43", package = "rusqlite" }\n' \
  $'\n[dependencies.sql]\nversion = "0.43"\npackage = "rusqlite"\n'; do
  n_scribe=$((n_scribe + 1))
  hidden=$(tree "banned-aliased-$n_scribe")
  printf \
    '[package]\nname = "scribe"\n\n[dependencies]\nscribe-core = { path = "../scribe-core" }\n%s' \
    "$banned_dep" >"$hidden/crates/scribe/Cargo.toml"
  expect fail check-dependency-direction.sh "$hidden" "a banned crate behind an alias ($n_scribe)"
  if ! grep -Fq "must not depend on rusqlite" "$work/out"; then
    echo "check-gate: FAIL: missing banned-crate diagnostic for the alias ($n_scribe)" >&2
    fail=1
  fi
done

# A TOML comment is not part of a declaration: a `package = ...` after a `#`
# names no package. The legal serde dependency passes with a banned name in its
# comment; the banned rusqlite dependency fails with a legal name in its comment.
for comment_legal in \
  $'[dependencies]\nserde = "1" # package = "rusqlite"\n' \
  $'[dependencies]\nserde = { version = "1" } # package = "rusqlite"\n' \
  $'[dependencies.serde]\nversion = "1" # package = "rusqlite"\n'; do
  n_scribe=$((n_scribe + 1))
  legal=$(tree "comment-legal-$n_scribe")
  printf '[package]\nname = "scribe"\n\n%s' "$comment_legal" >"$legal/crates/scribe/Cargo.toml"
  expect pass check-dependency-direction.sh "$legal" \
    "a legal dependency with a banned name in its comment ($n_scribe)"
  if grep -Fq "rusqlite" "$work/out"; then
    echo "check-gate: FAIL: a banned name in a trailing comment was reported ($n_scribe)" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
done
for comment_banned in \
  $'[dependencies]\nrusqlite = "0.43" # package = "serde"\n' \
  $'[dependencies]\nrusqlite = { version = "0.43" } # package = "serde"\n' \
  $'[dependencies.rusqlite]\nversion = "0.43" # package = "serde"\n'; do
  n_scribe=$((n_scribe + 1))
  commented=$(tree "comment-banned-$n_scribe")
  printf '[package]\nname = "scribe"\n\n%s' "$comment_banned" >"$commented/crates/scribe/Cargo.toml"
  expect fail check-dependency-direction.sh "$commented" \
    "a banned dependency with a legal name in its comment ($n_scribe)"
  if ! grep -Fq "must not depend on rusqlite" "$work/out"; then
    echo \
      "check-gate: FAIL: missing banned-crate diagnostic for a commented dependency ($n_scribe)" \
      >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
done

# Cargo keys each declaration by its table as well as by its name: the same key
# in [dependencies], [build-dependencies] or two target tables is two dependencies
# (ORB-28908). A banned package fails wherever its declaration sits, in either
# order; legal reuse passes; a crate cycle closed only by a reused key is cited
# at the declaration that closes it.
n_reuse=0
banned_reuses=(
  $'[dependencies]\nrusqlite = "0.43"\n\n[build-dependencies]\nrusqlite = { version = "1", package = "serde" }\n'
  $'[build-dependencies]\nrusqlite = { version = "1", package = "serde" }\n\n[dependencies]\nrusqlite = "0.43"\n'
  $'[target.\'cfg(unix)\'.dependencies]\nrusqlite = "0.43"\n\n[target.\'cfg(windows)\'.dependencies]\nrusqlite = { version = "1", package = "serde" }\n'
  $'[target.\'cfg(windows)\'.dependencies]\nrusqlite = { version = "1", package = "serde" }\n\n[target.\'cfg(unix)\'.dependencies]\nrusqlite = "0.43"\n'
  $'[dependencies.rusqlite]\nversion = "0.43"\n\n[build-dependencies.rusqlite]\nversion = "1"\npackage = "serde"\n'
  $'[build-dependencies]\nrusqlite = { version = "1", package = "serde" }\n\n[dependencies.rusqlite]\nversion = "0.43"\n'
  $'[dependencies]\nrusqlite = { version = "1", package = "serde" }\n\n[target.\'cfg(unix)\'.dependencies]\nrusqlite = "0.43"\n'
)
for banned_reuse in "${banned_reuses[@]}"; do
  n_reuse=$((n_reuse + 1))
  reused=$(tree "reuse-banned-$n_reuse")
  printf '[package]\nname = "scribe"\n\n%s' "$banned_reuse" >"$reused/crates/scribe/Cargo.toml"
  expect fail check-dependency-direction.sh "$reused" \
    "a banned package under a reused key ($n_reuse)"
  if ! grep -Fq "must not depend on rusqlite" "$work/out"; then
    echo "check-gate: FAIL: missing banned-crate diagnostic for a reused key ($n_reuse)" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
done
for legal_reuse in \
  $'[dependencies]\nserde = "1"\n\n[build-dependencies]\nserde = { version = "1", package = "serde_json" }\n' \
  $'[dependencies.serde]\nversion = "1"\n\n[build-dependencies.serde]\nversion = "1"\npackage = "serde_json"\n' \
  $'[target.\'cfg(unix)\'.dependencies]\nserde = "1"\n\n[target.\'cfg(windows)\'.dependencies]\nserde = { version = "1", package = "serde_json" }\n' \
  $'[dependencies]\nserde = { version = "1", package = "serde_json" }\n\n[target.\'cfg(unix)\'.dependencies]\nserde = "1"\n' \
  $'[dependencies]\nserde = "1"\n\n[dev-dependencies]\nrusqlite = "0.43"\n'; do
  n_reuse=$((n_reuse + 1))
  legal=$(tree "reuse-legal-$n_reuse")
  printf '[package]\nname = "scribe"\n\n%s' "$legal_reuse" >"$legal/crates/scribe/Cargo.toml"
  expect pass check-dependency-direction.sh "$legal" \
    "a reused key with legal packages, or a dev-only banned one ($n_reuse)"
done
core_reuses=(
  $'[dev-dependencies]\nback = { path = "../scribe", package = "scribe" }\n\n[build-dependencies]\nback = { path = "../scribe", package = "scribe" }\n'
  $'[target.\'cfg(windows)\'.dev-dependencies]\nback = { path = "../scribe", package = "scribe" }\n\n[target.\'cfg(unix)\'.build-dependencies]\nback = { path = "../scribe", package = "scribe" }\n'
)
for core_reuse in "${core_reuses[@]}"; do
  n_reuse=$((n_reuse + 1))
  cyc_reuse=$(tree "cycle-reused-$n_reuse")
  printf '[package]\nname = "scribe-core"\nversion = "0.1.0"\n\n%s' "$core_reuse" \
    >"$cyc_reuse/crates/scribe-core/Cargo.toml"
  expect fail check-dependency-direction.sh "$cyc_reuse" \
    "a crate cycle closed by a reused key ($n_reuse)"
  if ! grep -Fq "crate import cycle:" "$work/out" || ! grep -Fq "crates/scribe/Cargo.toml" \
    "$work/out" || ! grep -Fq "crates/scribe-core/Cargo.toml" "$work/out" ||
    grep -Eq 'Cargo\.toml:[0-9]+' "$work/out"; then
    echo \
      "check-gate: FAIL: the cycle diagnostic does not cite both manifest paths without line numbers ($n_reuse)" \
      >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
done

# Nonmember packages that happen to share a workspace member's name (registry
# dependencies or excluded path packages) do not close a crate cycle, even when
# the internal-name rule independently rejects the dependency. A real back edge
# to the workspace member still reports the cycle with both manifest locations.
nonmember_regs=(
  $'[dependencies]\nscribe = { version = "1", package = "serde" }\n\n[build-dependencies]\nscribe = { version = "0.1.0" }\n'
  $'[target.\'cfg(windows)\'.dependencies]\nscribe = { version = "1", package = "serde" }\n\n[target.\'cfg(unix)\'.dependencies]\nscribe = { version = "0.1.0" }\n'
)
for nonmember_reg in "${nonmember_regs[@]}"; do
  n_reuse=$((n_reuse + 1))
  reg_same_name=$(tree "nonmember-reg-$n_reuse")
  printf '[package]\nname = "scribe-core"\nversion = "0.1.0"\n\n%s' "$nonmember_reg" \
    >"$reg_same_name/crates/scribe-core/Cargo.toml"
  expect fail check-dependency-direction.sh "$reg_same_name" \
    "a registry dependency sharing a member name ($n_reuse)"
  if ! grep -Fq "scribe-core must not depend on internal crate scribe" "$work/out" ||
    grep -Fq "crate import cycle:" "$work/out"; then
    echo \
      "check-gate: FAIL: registry dependency sharing a member name reported wrong diagnostic ($n_reuse)" \
      >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
done

excluded_same_name=$(tree "excluded-same-name")
mkdir -p "$excluded_same_name/external/src"
printf '[workspace]\nresolver = "2"\nmembers = ["crates/*"]\nexclude = ["external"]\n' \
  >"$excluded_same_name/Cargo.toml"
printf '[package]\nname = "scribe"\nversion = "0.2.0"\n' >"$excluded_same_name/external/Cargo.toml"
printf 'pub fn ext() {}\n' >"$excluded_same_name/external/src/lib.rs"
printf \
  '[package]\nname = "scribe-core"\nversion = "0.1.0"\n\n[dependencies]\nback = { path = "../../external", package = "scribe" }\n' \
  >"$excluded_same_name/crates/scribe-core/Cargo.toml"
expect fail check-dependency-direction.sh "$excluded_same_name" \
  "an excluded path package sharing a member name"
if ! grep -Fq "scribe-core must not depend on internal crate scribe" "$work/out" ||
  grep -Fq "crate import cycle:" "$work/out"; then
  echo "check-gate: FAIL: excluded same-name package reported wrong diagnostic" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

real_back_edge=$(tree "real-back-edge")
printf \
  '[package]\nname = "scribe-core"\nversion = "0.1.0"\n\n[dependencies]\nback = { path = "../scribe", package = "scribe" }\n' \
  >"$real_back_edge/crates/scribe-core/Cargo.toml"
expect fail check-dependency-direction.sh "$real_back_edge" \
  "a real aliased back edge to the workspace member"
if ! grep -Fq "crate import cycle: scribe -> scribe-core -> scribe" "$work/out" ||
  ! grep -Fq "crates/scribe/Cargo.toml" "$work/out" ||
  ! grep -Fq "crates/scribe-core/Cargo.toml" "$work/out" ||
  grep -Eq 'Cargo\.toml:[0-9]+' "$work/out"; then
  echo \
    "check-gate: FAIL: real aliased back edge did not cite both manifest paths without line numbers" \
    >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

# Forbidden crate edges declared under a quoted key, under [workspace.dependencies],
# after a # comment, and across a multiline array each fail naming the manifest
# path and dependency name (never a manifest line number), and clean twins pass.
assert_edge_form() {
  local name="$1" manifest="$2" dep="$3" bad_root="$4" good_root="$5"
  expect fail check-dependency-direction.sh "$bad_root" "forbidden crate edge ($name)"
  if ! grep -Fq "$manifest" "$work/out" || ! grep -Fq "$dep" "$work/out" ||
    grep -Eq 'Cargo\.toml:[0-9]+' "$work/out"; then
    echo "check-gate: FAIL: $name diagnostic must name $manifest and $dep without a line number" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
  expect pass check-dependency-direction.sh "$good_root" "clean twin ($name)"
}

edge_quoted_bad=$(tree edge-form-quoted-bad)
printf \
  '[package]\nname = "scribe-core"\nversion = "0.1.0"\n\n["dependencies"]\n"back" = { path = "../scribe", "package" = "scribe" }\n' \
  >"$edge_quoted_bad/crates/scribe-core/Cargo.toml"
edge_quoted_good=$(tree edge-form-quoted-good)
printf \
  '[package]\nname = "scribe-core"\nversion = "0.1.0"\n\n["dependencies"]\n"ok" = { version = "1", "package" = "serde" }\n' \
  >"$edge_quoted_good/crates/scribe-core/Cargo.toml"
assert_edge_form "quoted key" "crates/scribe-core/Cargo.toml" "scribe" "$edge_quoted_bad" \
  "$edge_quoted_good"

edge_ws_bad=$(tree edge-form-ws-bad)
printf \
  '[workspace]\nresolver = "2"\nmembers = ["crates/*"]\n\n[workspace.dependencies]\nsql = { version = "0.43", package = "rusqlite" }\n' \
  >"$edge_ws_bad/Cargo.toml"
printf \
  '[package]\nname = "scribe"\nversion = "0.1.0"\n\n[dependencies]\nscribe-core = { path = "../scribe-core" }\nsql.workspace = true\n' \
  >"$edge_ws_bad/crates/scribe/Cargo.toml"
edge_ws_good=$(tree edge-form-ws-good)
printf \
  '[workspace]\nresolver = "2"\nmembers = ["crates/*"]\n\n[workspace.dependencies]\nsql = { version = "1", package = "serde" }\n' \
  >"$edge_ws_good/Cargo.toml"
printf \
  '[package]\nname = "scribe"\nversion = "0.1.0"\n\n[dependencies]\nscribe-core = { path = "../scribe-core" }\nsql.workspace = true\n' \
  >"$edge_ws_good/crates/scribe/Cargo.toml"
assert_edge_form "[workspace.dependencies]" "crates/scribe/Cargo.toml" "rusqlite" "$edge_ws_bad" \
  "$edge_ws_good"

edge_comment_bad=$(tree edge-form-comment-bad)
printf \
  '[package]\nname = "scribe"\nversion = "0.1.0"\n\n[dependencies]\nscribe-core = { path = "../scribe-core" }\n# comment before dependency\nrusqlite = "0.43" # package = "serde"\n' \
  >"$edge_comment_bad/crates/scribe/Cargo.toml"
edge_comment_good=$(tree edge-form-comment-good)
printf \
  '[package]\nname = "scribe"\nversion = "0.1.0"\n\n[dependencies]\nscribe-core = { path = "../scribe-core" }\n# comment before dependency\nserde = "1" # package = "rusqlite"\n' \
  >"$edge_comment_good/crates/scribe/Cargo.toml"
assert_edge_form "after # comment" "crates/scribe/Cargo.toml" "rusqlite" "$edge_comment_bad" \
  "$edge_comment_good"

edge_ml_bad=$(tree edge-form-multiline-array-bad)
printf \
  '[package]\nname = "scribe"\nversion = "0.1.0"\n\n[dependencies.scribe-core]\npath = "../scribe-core"\n\n[dependencies.sql]\nversion = "0.43"\nfeatures = [\n  "bundled",\n  "blob",\n]\npackage = "rusqlite"\n' \
  >"$edge_ml_bad/crates/scribe/Cargo.toml"
edge_ml_good=$(tree edge-form-multiline-array-good)
printf \
  '[package]\nname = "scribe"\nversion = "0.1.0"\n\n[dependencies.scribe-core]\npath = "../scribe-core"\n\n[dependencies.sql]\nversion = "1"\nfeatures = [\n  "derive",\n]\npackage = "serde"\n' \
  >"$edge_ml_good/crates/scribe/Cargo.toml"
assert_edge_form "across multiline array" "crates/scribe/Cargo.toml" "rusqlite" "$edge_ml_bad" \
  "$edge_ml_good"

# 2. Top-level module cycles inside a crate (direct, relative super::, grouped, 3-node)
#    plus clean acyclic twins and comment/string non-cycles.
cyc_top_ok=$(tree cycle-top-clean)
printf '//! config\n' >"$cyc_top_ok/crates/scribe-core/src/config.rs"
printf '//! composition\nuse crate::config;\n' >"$cyc_top_ok/crates/scribe-core/src/composition.rs"
expect pass check-dependency-direction.sh "$cyc_top_ok" \
  "acyclic top-level modules (composition -> config)"

for import in 'use crate::composition;' 'use super::composition;' 'use crate::{composition};'; do
  cyc_top_bad=$(tree "cycle-top-$case_count")
  printf '//! config\n%s\n' "$import" >"$cyc_top_bad/crates/scribe-core/src/config.rs"
  printf '//! composition\nuse crate::config;\n' \
    >"$cyc_top_bad/crates/scribe-core/src/composition.rs"
  expect fail check-dependency-direction.sh "$cyc_top_bad" \
    "top-level module cycle config <-> composition via $import"
  if ! grep -Fq "scribe-core import cycle:" "$work/out"; then
    echo "check-gate: FAIL: missing scribe-core import cycle diagnostic for $import" >&2
    fail=1
  fi
done

# Re-exports retain their public binding, and adjacent use statements must each
# be scanned. Check the full cycle and both source locations.
for case in alias grouped; do
  cyc=$(tree "cycle-regression-$case")
  printf 'use crate::config::Config;\n' >"$cyc/crates/scribe-core/src/composition.rs"
  if [ "$case" = alias ]; then
    printf 'pub use composition::HostValue as RuntimeValue;\n' >"$cyc/crates/scribe-core/src/lib.rs"
    printf 'use crate::RuntimeValue;\n' >"$cyc/crates/scribe-core/src/config.rs"
  else
    printf 'use std::fmt; use crate::{composition::HostValue};\n' \
      >"$cyc/crates/scribe-core/src/config.rs"
  fi
  expect fail check-dependency-direction.sh "$cyc" "cycle through $case import"
  for evidence in 'scribe-core import cycle: composition -> config -> composition' \
    'crates/scribe-core/src/config.rs:1' 'crates/scribe-core/src/composition.rs:1'; do
    if ! grep -Fq "$evidence" "$work/out"; then
      echo "check-gate: FAIL: missing $evidence for $case cycle" >&2
      fail=1
    fi
  done
  printf 'struct HostValue;\n' >"$cyc/crates/scribe-core/src/composition.rs"
  expect pass check-dependency-direction.sh "$cyc" "acyclic control for $case import"
done

# A root facade is no unit, but a path through it still reaches what it
# re-exports: a consumer calling crate::facade::item() depends on backing, and
# backing calling the consumer back is a cycle (ORB-28903).
for reexport in 'pub use crate::backing::item;' 'pub use crate::backing::*;' \
  'pub use crate::backing::item as item;' 'pub use crate::{backing::item};'; do
  fac=$(tree "cycle-facade-$case_count")
  printf '//! app\nmod backing;\nmod consumer;\npub mod facade { %s }\nfn main() {}\n' "$reexport" \
    >"$fac/crates/scribe/src/main.rs"
  printf '//! consumer\npub fn helper() { crate::facade::item(); }\n' \
    >"$fac/crates/scribe/src/consumer.rs"
  printf '//! backing\npub fn item() { crate::consumer::helper(); }\n' \
    >"$fac/crates/scribe/src/backing.rs"
  expect fail check-dependency-direction.sh "$fac" "a cycle through the facade re-export $reexport"
  if ! grep -Fq "scribe import cycle: backing -> consumer -> backing" "$work/out"; then
    echo "check-gate: FAIL: missing the facade cycle diagnostic for $reexport" >&2
    fail=1
  fi
  printf '//! consumer\nuse crate::facade::item;\npub fn helper() { item(); }\n' \
    >"$fac/crates/scribe/src/consumer.rs"
  expect fail check-dependency-direction.sh "$fac" \
    "a cycle through a use of the facade re-export $reexport"
  printf '//! backing\npub fn item() {}\n' >"$fac/crates/scribe/src/backing.rs"
  expect pass check-dependency-direction.sh "$fac" \
    "an acyclic control for the facade re-export $reexport"
done

# A facade with several globs sends a name to the glob that defines it, a name
# another crate defines carries no edge, and a facade that goes through
# another re-export is followed to the module that defines the item.
fac_globs=$(tree cycle-facade-globs)
printf \
  '//! app\nmod backing;\nmod consumer;\nmod other;\npub mod facade { pub use crate::backing::*; pub use crate::other::*; }\nfn main() {}\n' \
  >"$fac_globs/crates/scribe/src/main.rs"
printf '//! consumer\npub fn helper() { crate::facade::item(); }\n' \
  >"$fac_globs/crates/scribe/src/consumer.rs"
printf '//! backing\npub fn item() {}\n' >"$fac_globs/crates/scribe/src/backing.rs"
printf '//! other\npub fn unrelated() { crate::consumer::helper(); }\n' \
  >"$fac_globs/crates/scribe/src/other.rs"
expect pass check-dependency-direction.sh "$fac_globs" "a facade glob that does not define the name"
printf '//! other\npub fn item() { crate::consumer::helper(); }\n' \
  >"$fac_globs/crates/scribe/src/other.rs"
expect fail check-dependency-direction.sh "$fac_globs" "a facade glob that does define the name"

fac_ext=$(tree cycle-facade-external)
printf \
  '//! app\nmod backing;\nmod consumer;\npub mod facade { pub use other_crate::item; pub use crate::backing::*; }\nfn main() {}\n' \
  >"$fac_ext/crates/scribe/src/main.rs"
printf '//! consumer\npub fn helper() { crate::facade::item(); }\n' \
  >"$fac_ext/crates/scribe/src/consumer.rs"
printf '//! backing\npub fn unrelated() { crate::consumer::helper(); }\n' \
  >"$fac_ext/crates/scribe/src/backing.rs"
expect pass check-dependency-direction.sh "$fac_ext" "a facade name another crate defines"

fac_chain=$(tree cycle-facade-chain)
printf \
  '//! app\nmod backing;\nmod consumer;\nmod real;\npub mod facade { pub use crate::backing::*; }\nfn main() {}\n' \
  >"$fac_chain/crates/scribe/src/main.rs"
printf '//! consumer\npub fn helper() { crate::facade::item(); }\n' \
  >"$fac_chain/crates/scribe/src/consumer.rs"
printf '//! backing\npub use crate::real::item;\n' >"$fac_chain/crates/scribe/src/backing.rs"
printf '//! real\npub fn item() { crate::consumer::helper(); }\n' \
  >"$fac_chain/crates/scribe/src/real.rs"
expect fail check-dependency-direction.sh "$fac_chain" \
  "a cycle through a facade and a further re-export"
if ! grep -Fq "scribe import cycle: consumer -> real -> consumer" "$work/out"; then
  echo "check-gate: FAIL: missing the diagnostic for a facade and a further re-export" >&2
  fail=1
fi

cyc_three_ok=$(tree cycle-three-clean)
printf '//! error\n' >"$cyc_three_ok/crates/scribe/src/error.rs"
printf '//! help\nuse crate::error;\n' >"$cyc_three_ok/crates/scribe/src/help.rs"
printf '//! cli\nuse crate::help;\n' >"$cyc_three_ok/crates/scribe/src/cli.rs"
expect pass check-dependency-direction.sh "$cyc_three_ok" \
  "acyclic 3-module chain (cli -> help -> error)"

cyc_three_bad=$(tree cycle-three-bad)
printf '//! error\nuse crate::cli;\n' >"$cyc_three_bad/crates/scribe/src/error.rs"
printf '//! help\nuse crate::error;\n' >"$cyc_three_bad/crates/scribe/src/help.rs"
printf '//! cli\nuse crate::help;\n' >"$cyc_three_bad/crates/scribe/src/cli.rs"
expect fail check-dependency-direction.sh "$cyc_three_bad" \
  "3-node top-level cycle cli -> help -> error -> cli"
if ! grep -Fq "scribe import cycle:" "$work/out"; then
  echo "check-gate: FAIL: missing 3-node cycle diagnostic" >&2
  fail=1
fi

cyc_comment=$(tree cycle-comment-clean)
printf \
  '// use crate::composition;\n/* use crate::composition; */\nconst S: &str = r#"use crate::composition;"#;\n' \
  >"$cyc_comment/crates/scribe-core/src/config.rs"
printf '//! composition\nuse crate::config;\n' >"$cyc_comment/crates/scribe-core/src/composition.rs"
expect pass check-dependency-direction.sh "$cyc_comment" \
  "commented and raw-string cycle-like imports"

# 3. Module cycles inside a layer without a declared order (scribe::output::common)
#    and inside declared ordered layers (scribe::output, scribe-store::store).
cyc_out_ok=$(tree cycle-output-clean)
mkdir -p "$cyc_out_ok/crates/scribe/src/output/common"
printf '//! color\n' >"$cyc_out_ok/crates/scribe/src/output/common/color.rs"
printf '//! table\nuse super::color;\n' >"$cyc_out_ok/crates/scribe/src/output/common/table.rs"
expect pass check-dependency-direction.sh "$cyc_out_ok" "acyclic scribe::output::common modules"

cyc_out_bad=$(tree cycle-output-bad)
mkdir -p "$cyc_out_bad/crates/scribe/src/output/common"
printf '//! color\nuse super::table;\n' >"$cyc_out_bad/crates/scribe/src/output/common/color.rs"
printf '//! table\nuse super::color;\n' >"$cyc_out_bad/crates/scribe/src/output/common/table.rs"
expect fail check-dependency-direction.sh "$cyc_out_bad" \
  "in-layer module cycle in scribe::output::common (color <-> table)"
if ! grep -Fq "scribe::output::common import cycle:" "$work/out"; then
  echo "check-gate: FAIL: missing scribe::output::common cycle diagnostic" >&2
  fail=1
fi

ord_out_ok=$(tree order-output-clean)
mkdir -p "$ord_out_ok/crates/scribe/src/output/common"
printf '//! common\n' >"$ord_out_ok/crates/scribe/src/output/common/mod.rs"
printf '//! entry\nuse super::common;\n' >"$ord_out_ok/crates/scribe/src/output/entry.rs"
expect pass check-dependency-direction.sh "$ord_out_ok" \
  "acyclic scribe::output downward edge (entry -> common)"

ord_out_bad=$(tree order-output-upward)
mkdir -p "$ord_out_bad/crates/scribe/src/output/common"
printf '//! common\nuse super::entry;\n' >"$ord_out_bad/crates/scribe/src/output/common/mod.rs"
printf '//! entry\n' >"$ord_out_bad/crates/scribe/src/output/entry.rs"
expect fail check-dependency-direction.sh "$ord_out_bad" \
  "upward edge in scribe::output (common -> entry)"
if ! grep -Fq "scribe::output: common imports entry, which is not lower" "$work/out"; then
  echo "check-gate: FAIL: missing scribe::output declared order diagnostic" >&2
  fail=1
fi

ord_out_unlisted=$(tree order-output-unlisted)
mkdir -p "$ord_out_unlisted/crates/scribe/src/output"
printf '//! extra\n' >"$ord_out_unlisted/crates/scribe/src/output/extra.rs"
expect fail check-dependency-direction.sh "$ord_out_unlisted" \
  "unlisted module in scribe::output (extra)"
if ! grep -Fq "scribe::output: module 'extra' has no place in the declared order" "$work/out"; then
  echo "check-gate: FAIL: missing scribe::output unlisted-module diagnostic" >&2
  fail=1
fi

# Contracts and repositories are declared units, including their order.
unit_store=$(store_tree unit-store-order)
mkdir -p "$unit_store/crates/scribe-store/src/contract"
printf '//! record contracts\n' >"$unit_store/crates/scribe-store/src/contract/record.rs"
printf '//! document repository\nuse crate::contract::record;\n' \
  >"$unit_store/crates/scribe-store/src/repository/document.rs"
expect pass check-dependency-direction.sh "$unit_store" \
  "a repository imports its lower contract"
printf '//! document repository\nuse super::message;\n' \
  >"$unit_store/crates/scribe-store/src/repository/document.rs"
printf '//! message repository\n' >"$unit_store/crates/scribe-store/src/repository/message.rs"
expect fail check-dependency-direction.sh "$unit_store" \
  "a repository cannot import the higher message repository"

cyc_store_ok=$(store_tree cycle-store-clean)
printf '//! tx\n' >"$cyc_store_ok/crates/scribe-store/src/store/tx.rs"
printf '//! export\nuse super::tx;\n' >"$cyc_store_ok/crates/scribe-store/src/store/export.rs"
expect pass check-dependency-direction.sh "$cyc_store_ok" \
  "acyclic scribe-store::store downward edge (export -> tx)"

cyc_store_bad=$(store_tree cycle-store-bad)
printf '//! tx\nuse super::export;\n' >"$cyc_store_bad/crates/scribe-store/src/store/tx.rs"
printf '//! export\nuse super::tx;\n' >"$cyc_store_bad/crates/scribe-store/src/store/export.rs"
expect fail check-dependency-direction.sh "$cyc_store_bad" \
  "in-layer module cycle in scribe-store::store (tx <-> export)"
if ! grep -Fq "scribe-store::store import cycle:" "$work/out"; then
  echo "check-gate: FAIL: missing scribe-store::store cycle diagnostic" >&2
  fail=1
fi

# 4. In-layer order enforcement without a cycle (upward edge and unlisted module).
ord_store_bad=$(store_tree order-store-upward)
printf '//! tx\nuse super::export;\n' >"$ord_store_bad/crates/scribe-store/src/store/tx.rs"
printf '//! export\n' >"$ord_store_bad/crates/scribe-store/src/store/export.rs"
expect fail check-dependency-direction.sh "$ord_store_bad" \
  "upward edge in scribe-store::store (tx -> export)"
if ! grep -Fq "not lower in the declared order" "$work/out"; then
  echo "check-gate: FAIL: missing declared order diagnostic" >&2
  fail=1
fi

ord_store_unlisted=$(store_tree order-store-unlisted)
printf '//! extra\n' >"$ord_store_unlisted/crates/scribe-store/src/store/extra.rs"
expect fail check-dependency-direction.sh "$ord_store_unlisted" \
  "unlisted module in scribe-store::store (extra)"
if ! grep -Fq "has no place in the declared order" "$work/out"; then
  echo "check-gate: FAIL: missing unlisted-module order diagnostic" >&2
  fail=1
fi

# Inline siblings have the same order and edge rules as file modules.
ord_inline=$(store_tree order-store-inline)
cat >"$ord_inline/crates/scribe-store/src/store/mod.rs" <<'EOF'
mod tx {}
mod export { use super::tx; }
EOF
expect pass check-dependency-direction.sh "$ord_inline" \
  "listed inline siblings with a downward edge"
cat >"$ord_inline/crates/scribe-store/src/store/mod.rs" <<'EOF'
mod tx { use super::export; }
mod export {}
EOF
expect fail check-dependency-direction.sh "$ord_inline" "inline sibling upward edge (tx -> export)"
if ! grep -Fq "scribe-store::store: tx imports export, which is not lower" "$work/out"; then
  echo "check-gate: FAIL: missing inline upward-edge diagnostic" >&2
  fail=1
fi
cat >"$ord_inline/crates/scribe-store/src/store/mod.rs" <<'EOF'
// mod decoy {}
const TEXT: &str = "mod decoy {}";
#[cfg(test)]
mod tests { mod decoy {} }
#[cfg(any(test, feature = "test-support"))]
mod support { use super::inline_extra; }
pub(crate) mod inline_extra {}
EOF
expect fail check-dependency-direction.sh "$ord_inline" \
  "unlisted inline module in scribe-store::store"
if ! grep -Fq "scribe-store::store: module 'inline_extra' has no place in the declared order" \
  "$work/out"; then
  echo "check-gate: FAIL: missing inline unlisted-module diagnostic" >&2
  fail=1
fi
if grep -Eq "module '(decoy|tests|support)' has no place" "$work/out"; then
  echo "check-gate: FAIL: comment, string, or test module counted as a unit" >&2
  fail=1
fi

# Raw identifiers (r#name) name the same inline module as the plain spelling
# (ORB-28902). A permitted edge stays permitted in every spelling; an upward edge
# fails in every spelling, and its diagnostic names the canonical module.
raw_ok=$(store_tree order-store-raw-permitted)
cat >"$raw_ok/crates/scribe-store/src/store/mod.rs" <<'EOF'
mod r#tx {}
mod r#export { use super::r#tx; }
EOF
expect pass check-dependency-direction.sh "$raw_ok" "raw inline siblings with a downward edge"

mixed_ok=$(store_tree order-store-mixed-permitted)
cat >"$mixed_ok/crates/scribe-store/src/store/mod.rs" <<'EOF'
mod tx {}
mod r#export { use super::tx; fn f() { super::r#tx::g(); } }
EOF
expect pass check-dependency-direction.sh "$mixed_ok" \
  "downward edges in plain and raw spellings, use and path"

for body in \
  $'mod r#tx { use super::export; }\nmod export {}' \
  $'mod tx { use super::r#export; }\nmod r#export {}' \
  $'mod r#tx { use super::r#export; }\nmod r#export {}' \
  $'mod tx { fn f() { super::r#export::g(); } }\nmod r#export {}'; do
  bad=$(store_tree "order-store-raw-upward-$case_count")
  printf '%s\n' "$body" >"$bad/crates/scribe-store/src/store/mod.rs"
  expect fail check-dependency-direction.sh "$bad" \
    "raw upward edge: $(echo "$body" | tr -s '\n ' ' ')"
  if ! grep -Fq "scribe-store::store: tx imports export, which is not lower" "$work/out"; then
    echo "check-gate: FAIL: raw upward edge lacks the canonical diagnostic" >&2
    fail=1
  fi
done

unlisted_raw=$(store_tree order-store-raw-unlisted)
printf 'pub(crate) mod r#inline_extra {}\n' >"$unlisted_raw/crates/scribe-store/src/store/mod.rs"
expect fail check-dependency-direction.sh "$unlisted_raw" \
  "raw-spelled unlisted inline module in scribe-store::store"
if ! grep -Fq "scribe-store::store: module 'inline_extra' has no place in the declared order" \
  "$work/out"; then
  echo "check-gate: FAIL: raw unlisted module lacks the canonical diagnostic" >&2
  fail=1
fi

# A root re-export names its target through a raw path; the alias resolves to the
# canonical module, so an upward edge through it fails and a downward one passes.
alias_up=$(store_tree order-store-raw-alias-upward)
printf 'pub use crate::store::r#export as enc;\n' >"$alias_up/crates/scribe-store/src/lib.rs"
printf '//! tx\nuse crate::enc::Thing;\n' >"$alias_up/crates/scribe-store/src/store/tx.rs"
printf '//! export\n' >"$alias_up/crates/scribe-store/src/store/export.rs"
expect fail check-dependency-direction.sh "$alias_up" \
  "upward edge through a root alias of a raw path"
if ! grep -Fq "scribe-store::store: tx imports export, which is not lower" "$work/out"; then
  echo "check-gate: FAIL: root alias of a raw path lacks the canonical diagnostic" >&2
  fail=1
fi
alias_down=$(store_tree order-store-raw-alias-downward)
printf 'pub use crate::store::r#tx as lg;\n' >"$alias_down/crates/scribe-store/src/lib.rs"
printf '//! export\nuse crate::lg::Thing;\n' >"$alias_down/crates/scribe-store/src/store/export.rs"
expect pass check-dependency-direction.sh "$alias_down" \
  "downward edge through a root alias of a raw path"

# A parent-defined repository handle whose methods are implemented in a sibling
# module carries that sibling dependency: upward fails, corrected order passes,
# and a parent-implemented type creates no edge.
repo_handle_tree() {
  local root
  root=$(store_tree "$1")
  cat >"$root/crates/scribe-store/src/repository/mod.rs" <<'EOF'
macro_rules! repositories {
    ($($repo:ident),* $(,)?) => {
        $(pub struct $repo;)*
    };
}
repositories!(Entries, Messages);

pub struct Shared;
impl Shared {
    pub fn ok(&self) {}
}

pub struct Dual;
impl Dual {
    pub fn core_only(&self) {}
}
EOF
  printf '//! entry\nuse super::Entries;\nimpl Entries {\n    pub(crate) fn erase(&self) {}\n}\n' \
    >"$root/crates/scribe-store/src/repository/entry.rs"
  printf \
    '//! message\nuse super::Messages;\nimpl Messages {\n    pub(crate) fn forget_cited(&self) {}\n}\n' \
    >"$root/crates/scribe-store/src/repository/message.rs"
  echo "$root"
}

repo_handle_up=$(repo_handle_tree order-repo-handle-upward)
cat >>"$repo_handle_up/crates/scribe-store/src/repository/message.rs" <<'EOF'
use super::Entries;
pub fn run(entry: Entries) {
    entry.erase();
}
EOF
expect fail check-dependency-direction.sh "$repo_handle_up" \
  "upward repository handle-method edge (message -> Entries::erase)"
if ! grep -Fq "scribe-store::repository: message imports entry, which is not lower" \
  "$work/out"; then
  echo "check-gate: FAIL: upward repository handle-method edge lacks the canonical diagnostic" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

repo_handle_ok=$(repo_handle_tree order-repo-handle-clean)
cat >>"$repo_handle_ok/crates/scribe-store/src/repository/entry.rs" <<'EOF'
use super::{Messages, Shared};
pub fn erase_residue(message: Messages, shared: Shared) {
    shared.ok();
    message.forget_cited();
}
EOF
expect pass check-dependency-direction.sh "$repo_handle_ok" \
  "downward repository handle-method edge (entry -> Messages::forget_cited) and parent-implemented Shared"

repo_handle_inline_up=$(repo_handle_tree order-repo-handle-inline-upward)
cat >>"$repo_handle_inline_up/crates/scribe-store/src/repository/message.rs" <<'EOF'
pub fn run() {
    super::Entries.erase();
}
EOF
expect fail check-dependency-direction.sh "$repo_handle_inline_up" \
  "upward inline repository handle-method edge (message -> super::Entries.erase)"
if ! grep -Fq "scribe-store::repository: message imports entry, which is not lower" \
  "$work/out"; then
  echo \
    "check-gate: FAIL: upward inline repository handle-method edge lacks the canonical diagnostic" \
    >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

repo_handle_test=$(repo_handle_tree order-repo-handle-cfg-test)
cat >>"$repo_handle_test/crates/scribe-store/src/repository/message.rs" <<'EOF'
#[cfg(test)]
use super::Entries;
#[cfg(test)]
fn check(entry: Entries) {
    entry.erase();
}
EOF
expect pass check-dependency-direction.sh "$repo_handle_test" \
  "test-only upward repository handle-method edge"

repo_dual_ok=$(repo_handle_tree order-repo-dual-parent-method)
cat >>"$repo_dual_ok/crates/scribe-store/src/repository/entry.rs" <<'EOF'
use super::Dual;
impl Dual {
    pub(crate) fn sibling_only(&self) {}
}
EOF
cat >>"$repo_dual_ok/crates/scribe-store/src/repository/message.rs" <<'EOF'
use super::Dual;
pub fn run(dual: Dual) {
    dual.core_only();
}
EOF
expect pass check-dependency-direction.sh "$repo_dual_ok" \
  "parent-implemented method on dual type creates no sibling edge"

repo_dual_bad=$(repo_handle_tree order-repo-dual-sibling-method)
cat >>"$repo_dual_bad/crates/scribe-store/src/repository/entry.rs" <<'EOF'
use super::Dual;
impl Dual {
    pub(crate) fn sibling_only(&self) {}
}
EOF
cat >>"$repo_dual_bad/crates/scribe-store/src/repository/message.rs" <<'EOF'
use super::Dual;
pub fn run(dual: Dual) {
    dual.sibling_only();
}
EOF
expect fail check-dependency-direction.sh "$repo_dual_bad" \
  "sibling-implemented method on dual type catches upward edge"
if ! grep -Fq "scribe-store::repository: message imports entry, which is not lower" \
  "$work/out"; then
  echo "check-gate: FAIL: dual-type sibling method lacks the canonical diagnostic" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

repo_dual_test_only=$(repo_handle_tree order-repo-dual-test-only-sibling-method)
cat >>"$repo_dual_test_only/crates/scribe-store/src/repository/entry.rs" <<'EOF'
use super::Dual;
impl Dual {
    pub(crate) fn sibling_only(&self) {}
}
EOF
cat >>"$repo_dual_test_only/crates/scribe-store/src/repository/message.rs" <<'EOF'
use super::Dual;
pub fn run(dual: Dual) {
    dual.core_only();
}
#[cfg(test)]
#[test]
fn test_sibling_method_is_excluded() {
    let dual = Dual;
    dual.sibling_only();
}
EOF
expect pass check-dependency-direction.sh "$repo_dual_test_only" \
  "a test-only sibling method call does not create an edge beside a parent method call"

# A same-named method on an unrelated local receiver is not a call on the
# parent handle; a real `Dual::run` call (method or path form) still is.
repo_dual_same_name_ok=$(repo_handle_tree order-repo-dual-same-name-local)
cat >>"$repo_dual_same_name_ok/crates/scribe-store/src/repository/entry.rs" <<'EOF'
use super::Dual;
impl Dual {
    pub(crate) fn run(&self) {}
}
EOF
cat >>"$repo_dual_same_name_ok/crates/scribe-store/src/repository/message.rs" <<'EOF'
use super::Dual;
pub struct Local;
impl Local {
    pub fn run(&self) {}
}
pub fn run() {}
const TEXT: &str = "dual.run()"; // dual.run()
pub fn go(dual: Dual) {
    dual.core_only();
    Local.run();
    Local::run(&Local);
    self::Local::run(&Local);
    r#Local::run(&Local);
    run();
    let _ = dual.run;
}
EOF
expect pass check-dependency-direction.sh "$repo_dual_same_name_ok" \
  "unrelated same-named receivers, a free function, a field read and quoted text create no edge"

repo_dual_same_name_bad=$(repo_handle_tree order-repo-dual-same-name-handle)
cat >>"$repo_dual_same_name_bad/crates/scribe-store/src/repository/entry.rs" <<'EOF'
use super::Dual;
impl Dual {
    pub(crate) fn run(&self) {}
}
EOF
cat >>"$repo_dual_same_name_bad/crates/scribe-store/src/repository/message.rs" <<'EOF'
use super::Dual;
pub struct Local;
impl Local {
    pub fn run(&self) {}
}
pub fn go(dual: Dual) {
    Local.run();
    dual.run();
}
EOF
expect fail check-dependency-direction.sh "$repo_dual_same_name_bad" \
  "Dual::run call beside an unrelated same-named receiver catches upward edge"
if ! grep -Fq "scribe-store::repository: message imports entry, which is not lower" \
  "$work/out"; then
  echo "check-gate: FAIL: dual-type same-name method lacks the canonical diagnostic" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

repo_dual_path_bad=$(repo_handle_tree order-repo-dual-path-call)
cat >>"$repo_dual_path_bad/crates/scribe-store/src/repository/entry.rs" <<'EOF'
use super::Dual;
impl Dual {
    pub(crate) fn run(&self) {}
}
EOF
cat >>"$repo_dual_path_bad/crates/scribe-store/src/repository/message.rs" <<'EOF'
use super::Dual as Handle;
pub fn go(dual: Handle) {
    Handle::run(&dual);
}
EOF
expect fail check-dependency-direction.sh "$repo_dual_path_bad" \
  "aliased Dual::run path call catches upward edge"

# A local `type` alias or a chained `use` alias of the parent handle is still
# the handle, in either declaration order, and so is a receiver that is not
# another named type. A test-only alias does not rename an unrelated production
# type. repo_dual_alias_tree <name> <message.rs body>: entry implements Dual::run.
repo_dual_alias_tree() {
  local root
  root=$(repo_handle_tree "$1")
  cat >>"$root/crates/scribe-store/src/repository/entry.rs" <<'EOF2'
use super::Dual;
impl Dual {
    pub(crate) fn run(&self) {}
}
EOF2
  printf '%s\n' "$2" >>"$root/crates/scribe-store/src/repository/message.rs"
  echo "$root"
}

repo_dual_call_cases=(
  "path|use super::Dual; pub fn go(dual: Dual) { Dual::run(&dual); }"
  "turbofish|use super::Dual; pub fn go(dual: Dual) { dual.run::<u8>(); }"
  "self|use super::Dual; pub trait Go { fn go(&self); } impl Go for Dual { fn go(&self) { Self::run(self); } }"
  "call-result|use super::Dual; fn open() -> Dual { Dual } pub fn go() { open().run(); }"
  "constant|use super::Dual; const SHARED: Dual = Dual; pub fn go() { SHARED.run(); }"
  "type-use|use super::Dual; type Handle = Dual; pub fn go(dual: Handle) { Handle::run(&dual); }"
  "type-path|type Handle = super::Dual; pub fn go(dual: Handle) { Handle::run(&dual); }"
  "chained-use|use super::Dual as First; use self::First as Second; pub fn go(dual: Second) { Second::run(&dual); }"
  "chained-use-reversed|use self::First as Second; use super::Dual as First; pub fn go(dual: Second) { Second::run(&dual); }"
  "type-chain-reversed|type Third = Second; type Second = First; use super::Dual as First; pub fn go(dual: Third) { Third::run(&dual); }"
  "type-chain|use super::Dual as First; type Handle = First; pub fn go(dual: Handle) { Handle::run(&dual); }"
  "type-lifetime|type Handle<'s> = super::Dual<'s>; pub fn go(dual: Handle<'_>) { Handle::run(&dual); }"
  "type-default-arg|type Handle<'s, A = super::ReadOnly> = super::Dual<'s, A>; pub fn go(dual: Handle<'_>) { Handle::run(&dual); }"
  "type-default-arrow|type Handle<'s, F = fn() -> u8> = super::Dual<'s>; pub fn go(dual: Handle<'_>) { Handle::run(&dual); }"
  "type-default-nested|type Handle<'s, A = Vec<Option<u8>>> = super::Dual<'s, A>; pub fn go(dual: Handle<'_>) { Handle::run(&dual); }"
  "type-default-const-block|type Handle<'s, const B: bool = { 1 >= 0 }> = super::Dual<'s>; pub fn go(dual: Handle<'_>) { Handle::run(&dual); }"
  "type-generic-import|use super::Dual; type Handle<T> = Dual<T>; pub fn go(dual: Handle<u8>) { Handle::run(&dual); }"
  "type-generic-chain|type First<'s> = super::Dual<'s>; type Handle<'s> = First<'s>; pub fn go(dual: Handle<'_>) { Handle::run(&dual); }"
)
for call_case in "${repo_dual_call_cases[@]}"; do
  call_name=${call_case%%|*}
  call_body=${call_case#*|}
  call_bad=$(repo_dual_alias_tree "order-repo-dual-call-$call_name" "$call_body")
  expect fail check-dependency-direction.sh "$call_bad" \
    "Dual::run through a $call_name spelling catches upward edge"
  if ! grep -Fq "scribe-store::repository: message imports entry, which is not lower" \
    "$work/out"; then
    echo "check-gate: FAIL: $call_name call on the dual handle lacks the canonical diagnostic" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
done

repo_dual_alias_unrelated=$(repo_dual_alias_tree order-repo-dual-alias-unrelated \
  'use super::Dual; pub struct Local; impl Local { pub fn run(&self) {} } type Other = Local; pub fn go(dual: Dual) { dual.core_only(); Other::run(&Local); Local.run(); }')
expect pass check-dependency-direction.sh "$repo_dual_alias_unrelated" \
  "type alias of an unrelated local type creates no sibling edge"

repo_dual_alias_test_only=$(repo_dual_alias_tree order-repo-dual-alias-test-only \
  'use super::Dual; pub struct Local; impl Local { pub fn run(&self) {} } pub fn go(dual: Dual) { dual.core_only(); Local.run(); } #[cfg(test)] use super::super::Dual as Local; #[cfg(test)] type Other = Dual;')
expect pass check-dependency-direction.sh "$repo_dual_alias_test_only" \
  "a test-only as/type alias does not leak into production receiver filtering"

# A generic alias keeps its parameters, so a constructor call through it still
# reaches the parent handle; a test-only generic alias and a generic alias of an
# unrelated type do not reach it.
repo_dual_alias_ctor=$(repo_dual_alias_tree order-repo-dual-alias-ctor \
  "type Handle<'s> = super::Dual<'s>; pub fn go(u: &()) -> Handle<'_> { Handle::from_unit(u) }")
cat >>"$repo_dual_alias_ctor/crates/scribe-store/src/repository/entry.rs" <<'EOF2'
impl Dual {
    pub(crate) fn from_unit(_u: &()) {}
}
EOF2
expect fail check-dependency-direction.sh "$repo_dual_alias_ctor" \
  "Dual::from_unit through a generic alias catches upward edge"
if ! grep -Fq "scribe-store::repository: message imports entry, which is not lower" \
  "$work/out"; then
  echo "check-gate: FAIL: generic alias constructor lacks the canonical diagnostic" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

repo_dual_alias_test_only_generic=$(repo_dual_alias_tree order-repo-dual-alias-test-only-generic \
  "use super::Dual; pub struct Local; impl Local { pub fn run(&self) {} } pub fn go(dual: Dual) { dual.core_only(); Local.run(); } #[cfg(test)] type Local<'s> = super::Dual<'s>;")
expect pass check-dependency-direction.sh "$repo_dual_alias_test_only_generic" \
  "a test-only generic alias does not leak into production receiver filtering"

repo_dual_alias_unrelated_generic=$(repo_dual_alias_tree order-repo-dual-alias-unrelated-generic \
  "use super::Dual; pub struct Local<'s>(core::marker::PhantomData<&'s ()>); impl Local<'_> { pub fn run(&self) {} } type Other<'s> = Local<'s>; pub fn go(dual: Dual) { dual.core_only(); Other::run(&Local(core::marker::PhantomData)); }")
expect pass check-dependency-direction.sh "$repo_dual_alias_unrelated_generic" \
  "a generic type alias of an unrelated local type creates no sibling edge"

# --- test cfg attributes are read as attributes (ORB-28901) ------------------
# A test-only cfg is read from the attribute itself. Text that only looks like
# one (a doc string, a comment) is not a cfg, a comment inside a cfg is ignored,
# and any(test, feature = "test-support") counts in either operand order.
# commands_tree <name>: a scribe::command fixture whose brief.rs store imports.
commands_tree() {
  local root
  root=$(tree "$1")
  mkdir -p "$root/crates/scribe/src/command"
  printf '//! brief\n' >"$root/crates/scribe/src/command/brief.rs"
  echo "$root"
}

# Production: store imports the later sibling brief, and no cfg excuses it.
doc_bad=$(commands_tree cfg-doc-upward)
printf '//! store\n#[doc = "#[cfg(test)]"]\nuse super::brief::Brief;\n' \
  >"$doc_bad/crates/scribe/src/command/store.rs"
expect fail check-dependency-direction.sh "$doc_bad" \
  "upward import under a doc attribute that says #[cfg(test)]"
if ! grep -Fq "scribe::command: store imports brief, which is not lower" "$work/out"; then
  echo "check-gate: FAIL: missing upward-import diagnostic under a doc attribute" >&2
  fail=1
fi
comment_bad=$(commands_tree cfg-comment-upward)
printf '//! store\n#[doc = "x"]\n// #[cfg(test)]\nuse super::brief::Brief;\n' \
  >"$comment_bad/crates/scribe/src/command/store.rs"
expect fail check-dependency-direction.sh "$comment_bad" \
  "upward import after a line comment that says #[cfg(test)]"

# Test-only controls: a comment inside the cfg is ignored, so the import is test-only.
comment_ok=$(commands_tree cfg-comment-test-only)
printf '//! store\n#[cfg(test /* fixture */)]\nuse super::brief::Brief;\n' \
  >"$comment_ok/crates/scribe/src/command/store.rs"
expect pass check-dependency-direction.sh "$comment_ok" \
  "test-only upward import with a comment inside its cfg"

# A string with a line continuation keeps the raw offsets, so the cfg after it
# is still read at its own place (the attribute ends at the use, no space).
cont_ok=$(commands_tree cfg-string-continuation)
printf '//! store\nconst S: &str = "a\\\nb";\n#[cfg(test)]use super::brief::Brief;\n' \
  >"$cont_ok/crates/scribe/src/command/store.rs"
expect pass check-dependency-direction.sh "$cont_ok" \
  "test-only import after a string with a line continuation"

# Inline test-support modules are test-only in either operand order. Without
# the cfg, the same module is a production unit with no place in the order.
support_fwd=$(store_tree cfg-support-forward)
printf '#[cfg(any(test, feature = "test-support"))]\nmod support { use super::codec; }\n' \
  >"$support_fwd/crates/scribe-store/src/store/mod.rs"
expect pass check-dependency-direction.sh "$support_fwd" \
  "test-support module under any(test, feature = ...)"
support_rev=$(store_tree cfg-support-reversed)
printf '#[cfg(any(feature = "test-support", test))]\nmod support { use super::codec; }\n' \
  >"$support_rev/crates/scribe-store/src/store/mod.rs"
expect pass check-dependency-direction.sh "$support_rev" \
  "test-support module under any(feature = ..., test)"
support_plain=$(store_tree cfg-support-plain)
printf 'mod support { use super::codec; }\n' >"$support_plain/crates/scribe-store/src/store/mod.rs"
expect fail check-dependency-direction.sh "$support_plain" \
  "the same module without a test cfg is a production unit"

# lib.rs reads its root modules' cfgs the same way: a comment inside the cfg is
# ignored, and a doc string or a comment that says #[cfg(test)] is not one.
root_test=$(tree cfg-root-comment-test-only)
printf '//! core\npub mod app;\n#[cfg(test /* fixture */)]\nmod extra;\n' \
  >"$root_test/crates/scribe-core/src/lib.rs"
printf 'fn extra() {}\n' >"$root_test/crates/scribe-core/src/extra.rs"
expect pass check-dependency-direction.sh "$root_test" \
  "root test module with a comment inside its cfg"
root_any=$(tree cfg-root-any)
printf '//! core\npub mod app;\n#[cfg(any(feature = "test-support", test))]\nmod extra;\n' \
  >"$root_any/crates/scribe-core/src/lib.rs"
printf 'fn extra() {}\n' >"$root_any/crates/scribe-core/src/extra.rs"
expect pass check-dependency-direction.sh "$root_any" \
  "root test-support module under any(feature = ..., test)"
root_doc=$(tree cfg-root-doc)
printf '//! core\npub mod app;\n#[doc = "#[cfg(test)]"]\nmod extra;\n' \
  >"$root_doc/crates/scribe-core/src/lib.rs"
printf 'fn extra() {}\n' >"$root_doc/crates/scribe-core/src/extra.rs"
expect fail check-dependency-direction.sh "$root_doc" \
  "root module under a doc attribute that says #[cfg(test)]"
if ! grep -Fq "lib.rs declares the root module extra" "$work/out"; then
  echo "check-gate: FAIL: missing root-module diagnostic under a doc attribute" >&2
  fail=1
fi
root_comment=$(tree cfg-root-comment)
printf '//! core\npub mod app;\n// #[cfg(test)]\nmod extra;\n' \
  >"$root_comment/crates/scribe-core/src/lib.rs"
printf 'fn extra() {}\n' >"$root_comment/crates/scribe-core/src/extra.rs"
expect fail check-dependency-direction.sh "$root_comment" \
  "root module after a line comment that says #[cfg(test)]"

# --- ORB-29106: cargo metadata oracle agreement & shared direction_lex.py ----
# Verify the gate agrees directly with `cargo metadata --offline --no-deps
# --format-version 1` across TOML comments, reused keys in [dependencies]/
# [build-dependencies] and two cfg target tables, quoted/single-quoted keys
# including 'package', workspace-inherited aliases in dotted and subtable form,
# and target-scoped dev-dependencies (exempt) vs build-dependencies (checked).
assert_agrees_with_metadata() {
  local root="$1" what="$2" want_banned="$3"
  local meta_has_rusqlite
  meta_has_rusqlite=$(
    cd "$root" && cargo metadata --offline --no-deps --format-version 1 |
      python3 -I -c '
import json, sys
meta = json.load(sys.stdin)
found = any(
    dep["name"] == "rusqlite" and dep.get("kind") != "dev"
    for pkg in meta["packages"] if pkg["name"] == "scribe"
    for dep in pkg.get("dependencies", [])
)
print("yes" if found else "no")
'
  )
  if [[ "$meta_has_rusqlite" != "$want_banned" ]]; then
    echo \
      "check-gate: FAIL: cargo metadata oracle disagreed with fixture $what (expected $want_banned, got $meta_has_rusqlite)" \
      >&2
    fail=1
  fi
  if [[ "$want_banned" == "yes" ]]; then
    expect fail check-dependency-direction.sh "$root" "cargo metadata agreement ($what)"
    if ! grep -Fq "must not depend on rusqlite" "$work/out"; then
      echo "check-gate: FAIL: missing rusqlite diagnostic for metadata agreement ($what)" >&2
      sed 's/^/  | /' "$work/out" >&2
      fail=1
    fi
  else
    expect pass check-dependency-direction.sh "$root" "cargo metadata agreement ($what)"
  fi
}

# Workspace-inherited aliases in subtable form ([workspace.dependencies.sql])
# and dotted form (workspace.dependencies.sql / [workspace] dependencies.sql),
# consumed via both `[dependencies.sql] workspace = true` and `sql.workspace = true`.
for form in ws-subtable-dotted-use ws-subtable-subtable-use ws-dotted-subtable-use; do
  for pkg in rusqlite serde; do
    meta_tree=$(tree "meta-$form-$pkg")
    case "$form" in
      ws-subtable-dotted-use)
        printf \
          '[workspace]\nmembers = ["crates/scribe", "crates/scribe-core"]\n\n[workspace.dependencies.sql]\nversion = "0.43"\npackage = "%s"\n' \
          "$pkg" >"$meta_tree/Cargo.toml"
        printf \
          '[package]\nname = "scribe"\nversion = "0.1.0"\n\n[dependencies]\nsql.workspace = true\n' \
          >"$meta_tree/crates/scribe/Cargo.toml"
        ;;
      ws-subtable-subtable-use)
        printf \
          '[workspace]\nmembers = ["crates/scribe", "crates/scribe-core"]\n\n[workspace.dependencies.sql]\nversion = "0.43"\n'\''package'\'' = "%s"\n' \
          "$pkg" >"$meta_tree/Cargo.toml"
        printf \
          '[package]\nname = "scribe"\nversion = "0.1.0"\n\n[dependencies.sql]\nworkspace = true\n' \
          >"$meta_tree/crates/scribe/Cargo.toml"
        ;;
      ws-dotted-subtable-use)
        printf \
          '[workspace]\nmembers = ["crates/scribe", "crates/scribe-core"]\ndependencies.sql.version = "0.43"\ndependencies.sql."package" = "%s"\n' \
          "$pkg" >"$meta_tree/Cargo.toml"
        printf \
          '[package]\nname = "scribe"\nversion = "0.1.0"\n\n[dependencies.sql]\nworkspace = true\n' \
          >"$meta_tree/crates/scribe/Cargo.toml"
        ;;
    esac
    if [[ "$pkg" == rusqlite ]]; then
      assert_agrees_with_metadata "$meta_tree" "$form ($pkg)" yes
    else
      assert_agrees_with_metadata "$meta_tree" "$form ($pkg)" no
    fi
  done
done

# Oracle agreement for TOML comments, key reuse across normal/build and two cfg
# tables, quoted/single-quoted 'package', and target dev vs build dependencies.
meta_comment_ok=$(tree meta-comment-ok)
printf \
  '[package]\nname = "scribe"\nversion = "0.1.0"\n\n[dependencies]\nserde = "1" # package = "rusqlite"\n' \
  >"$meta_comment_ok/crates/scribe/Cargo.toml"
assert_agrees_with_metadata "$meta_comment_ok" "TOML comment no false refusal" no

meta_comment_bad=$(tree meta-comment-bad)
printf \
  '[package]\nname = "scribe"\nversion = "0.1.0"\n\n[dependencies]\nrusqlite = "0.43" # package = "serde"\n' \
  >"$meta_comment_bad/crates/scribe/Cargo.toml"
assert_agrees_with_metadata "$meta_comment_bad" "TOML comment no missed dependency" yes

meta_reuse_build=$(tree meta-reuse-build)
printf \
  '[package]\nname = "scribe"\nversion = "0.1.0"\n\n[dependencies]\nsql = { version = "1", package = "serde" }\n\n[build-dependencies]\nsql = { version = "0.43", '\''package'\'' = '\''rusqlite'\'' }\n' \
  >"$meta_reuse_build/crates/scribe/Cargo.toml"
assert_agrees_with_metadata "$meta_reuse_build" "same key in dependencies and build-dependencies" \
  yes

meta_reuse_cfg=$(tree meta-reuse-cfg)
printf \
  '[package]\nname = "scribe"\nversion = "0.1.0"\n\n[target.'\''cfg(unix)'\''.dependencies]\nsql = { version = "1", "package" = "serde" }\n\n[target.'\''cfg(windows)'\''.dependencies]\nsql = { version = "0.43", '\''package'\'' = '\''rusqlite'\'' }\n' \
  >"$meta_reuse_cfg/crates/scribe/Cargo.toml"
assert_agrees_with_metadata "$meta_reuse_cfg" "same key in two cfg target tables" yes

meta_target_dev=$(tree meta-target-dev-exempt)
printf \
  '[package]\nname = "scribe"\nversion = "0.1.0"\n\n[target.'\''cfg(unix)'\''.dev-dependencies]\nrusqlite = "0.43"\n' \
  >"$meta_target_dev/crates/scribe/Cargo.toml"
assert_agrees_with_metadata "$meta_target_dev" "target dev-dependency stays exempt" no

meta_target_build=$(tree meta-target-build-banned)
printf \
  '[package]\nname = "scribe"\nversion = "0.1.0"\n\n[target.'\''cfg(unix)'\''.build-dependencies]\nrusqlite = "0.43"\n' \
  >"$meta_target_build/crates/scribe/Cargo.toml"
assert_agrees_with_metadata "$meta_target_build" "target build-dependency is enforced" yes

# --- ORB-29295: a warning from a successful cargo metadata stays out of the JSON
# A virtual workspace on edition 2024 with no `resolver` makes cargo print a
# resolver advisory on stderr while `cargo metadata` succeeds. The clean one
# must pass, the banned one must still fail with its own diagnostic, and a
# member cargo cannot load must fail with cargo's diagnostic.
advisory_tree() { # advisory_tree <name>: two-member virtual workspace, no resolver
  local root="$work/$1"
  mkdir -p "$root/crates/scribe-core/src" "$root/crates/scribe-tools/src"
  printf '[workspace]\nmembers = ["crates/scribe-core", "crates/scribe-tools"]\n' \
    >"$root/Cargo.toml"
  printf '[package]\nname = "scribe-core"\nversion = "0.1.0"\nedition = "2024"\n' \
    >"$root/crates/scribe-core/Cargo.toml"
  printf '[package]\nname = "scribe-tools"\nversion = "0.1.0"\nedition = "2024"\n' \
    >"$root/crates/scribe-tools/Cargo.toml"
  : >"$root/crates/scribe-core/src/lib.rs"
  : >"$root/crates/scribe-tools/src/lib.rs"
  echo "$root"
}

advisory_clean=$(advisory_tree advisory-clean)
if ! (cd "$advisory_clean" &&
  cargo metadata --offline --no-deps --format-version 1 >/dev/null 2>"$work/advisory.err") ||
  ! grep -Fq "virtual workspace defaulting to" "$work/advisory.err"; then
  echo "check-gate: FAIL: the advisory fixture no longer makes cargo metadata print its advisory" \
    >&2
  fail=1
fi
expect pass check-dependency-direction.sh "$advisory_clean" \
  "a clean virtual workspace whose cargo metadata prints a resolver advisory"

advisory_banned=$(advisory_tree advisory-banned)
printf \
  '[package]\nname = "scribe-tools"\nversion = "0.1.0"\nedition = "2024"\n\n[dependencies]\nrusqlite = "0.43"\n' \
  >"$advisory_banned/crates/scribe-tools/Cargo.toml"
expect fail check-dependency-direction.sh "$advisory_banned" \
  "a banned dependency beside a resolver advisory"
if ! grep -Fq "scribe-tools must not depend on rusqlite" "$work/out"; then
  echo "check-gate: FAIL: banned dependency beside a resolver advisory lacks its diagnostic" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

advisory_broken=$(advisory_tree advisory-broken)
printf '[workspace]\nmembers = ["crates/scribe-core", "crates/scribe-tools", "crates/missing"]\n' \
  >"$advisory_broken/Cargo.toml"
expect fail check-dependency-direction.sh "$advisory_broken" "a workspace member cargo cannot load"
if ! grep -Fq "cannot run: cargo metadata failed" "$work/out" ||
  ! grep -Fq "failed to load manifest for workspace member" "$work/out"; then
  echo "check-gate: FAIL: unloadable workspace member lacks the cargo diagnostic" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

# Shared Rust lexer (`scripts/direction_lex.py`): `mod r#store {`, `mod r#name;`,
# `#[doc = "#[cfg(test)]"]`, `#[cfg(test /* fixture */)]`, and
# `#[cfg(any(feature = "test-support", test))]` behave as rustc reads them.
mod_rstore_bad=$(commands_tree lex-mod-rstore-upward)
cat >"$mod_rstore_bad/crates/scribe/src/command/mod.rs" <<'EOF'
#[doc = "#[cfg(test)]"]
mod r#store {
    use super::brief::Brief;
}
EOF
expect fail check-dependency-direction.sh "$mod_rstore_bad" \
  "mod r#store { under #[doc = \"#[cfg(test)]\"] with upward import"
if ! grep -Fq "scribe::command: store imports brief, which is not lower" "$work/out"; then
  echo "check-gate: FAIL: mod r#store { lacks canonical upward-order diagnostic" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

mod_rstore_ok=$(commands_tree lex-mod-rstore-clean)
cat >"$mod_rstore_ok/crates/scribe/src/command/mod.rs" <<'EOF'
mod instruction {}
mod r#store {
    use super::instruction;
}
#[cfg(test /* fixture */)]
mod r#test_helper {
    use super::brief::Brief;
}
#[cfg(any(feature = "test-support", test))]
mod r#support_helper {
    use super::brief::Brief;
}
EOF
expect pass check-dependency-direction.sh "$mod_rstore_ok" \
  "mod r#store { downward edge and test-cfg raw inline modules"

mod_rname_doc=$(tree lex-mod-rname-doc)
printf '//! core\npub mod app;\n#[doc = "#[cfg(test)]"]\nmod r#name;\n' \
  >"$mod_rname_doc/crates/scribe-core/src/lib.rs"
printf 'fn name() {}\n' >"$mod_rname_doc/crates/scribe-core/src/name.rs"
expect fail check-dependency-direction.sh "$mod_rname_doc" \
  "mod r#name; under #[doc = \"#[cfg(test)]\"]"
if ! grep -Fq "lib.rs declares the root module name, which is not one of the places" \
  "$work/out"; then
  echo "check-gate: FAIL: mod r#name; lacks canonical root-module diagnostic" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

mod_rname_cfg_comment=$(tree lex-mod-rname-cfg-comment)
printf '//! core\npub mod app;\n#[cfg(test /* fixture */)]\nmod r#name;\n' \
  >"$mod_rname_cfg_comment/crates/scribe-core/src/lib.rs"
printf 'fn name() {}\n' >"$mod_rname_cfg_comment/crates/scribe-core/src/name.rs"
expect pass check-dependency-direction.sh "$mod_rname_cfg_comment" \
  "mod r#name; under #[cfg(test /* fixture */)]"

mod_rname_cfg_any=$(tree lex-mod-rname-cfg-any)
printf '//! core\npub mod app;\n#[cfg(any(feature = "test-support", test))]\nmod r#name;\n' \
  >"$mod_rname_cfg_any/crates/scribe-core/src/lib.rs"
printf 'fn name() {}\n' >"$mod_rname_cfg_any/crates/scribe-core/src/name.rs"
expect pass check-dependency-direction.sh "$mod_rname_cfg_any" \
  "mod r#name; under #[cfg(any(feature = \"test-support\", test))]"

# Section 2 guards also scan through direction_lex.py: block comments, raw
# strings, test-only cfgs, and raw identifiers are handled uniformly.
lex_sec2_clean=$(store_tree lex-sec2-clean)
mkdir -p "$lex_sec2_clean/crates/scribe-core/src/app/entry" \
  "$lex_sec2_clean/crates/scribe-store/src/contract"
cat >"$lex_sec2_clean/crates/scribe-core/src/app/entry/mod.rs" <<'EOF'
/* use super::session::Entry; */
const S: &str = "use crate::app::session::Entry;";
#[cfg(any(feature = "test-support", test))]
use super::session::Entry;
EOF
cat >"$lex_sec2_clean/crates/scribe-store/src/contract/entry.rs" <<'EOF'
/* use crate::{store, repository}; */
EOF
cat >"$lex_sec2_clean/crates/scribe-store/src/store/mod.rs" <<'EOF'
//! store
/* PRAGMA journal_mode = WAL */
EOF
cat >"$lex_sec2_clean/crates/scribe-store/src/driver/file.rs" <<'EOF'
use crate::error::Error;
/* use crate::store::export; */
EOF
expect pass check-dependency-direction.sh "$lex_sec2_clean" \
  "section 2 guards ignore comments, strings and test-only cfgs via shared lexer"

lex_sec2_app=$(tree lex-sec2-app-raw)
mkdir -p "$lex_sec2_app/crates/scribe-core/src/app/entry"
printf '#[doc = "#[cfg(test)]"]\nuse super::r#session::Entry;\n' \
  >"$lex_sec2_app/crates/scribe-core/src/app/entry/mod.rs"
expect fail check-dependency-direction.sh "$lex_sec2_app" \
  "app order catches raw-ident upward import under doc attr"

lex_sec2_contracts=$(store_tree lex-sec2-contracts)
mkdir -p "$lex_sec2_contracts/crates/scribe-store/src/contract"
printf 'use crate::{ /* note */ store };\n' \
  >"$lex_sec2_contracts/crates/scribe-store/src/contract/entry.rs"
expect fail check-dependency-direction.sh "$lex_sec2_contracts" \
  "contracts grouped import catches store after inner comment"

lex_sec2_files=$(store_tree lex-sec2-files)
printf 'use crate::{error::Error, store::export};\n' \
  >"$lex_sec2_files/crates/scribe-store/src/driver/file.rs"
expect fail check-dependency-direction.sh "$lex_sec2_files" \
  "driver/file.rs catches non-error import in same grouped use"
if ! grep -Fq "the cw-fs adapter imports nothing of the store but its error" "$work/out"; then
  echo "check-gate: FAIL: missing driver/file.rs diagnostic" >&2
  fail=1
fi

# --- check-readme-link.py: README links, anchors and paths (STD-09 R12) -----
# readme <name>: a fixture root whose README.md is read from stdin, with the
# files the clean README below names. A broken case appends one reference to it.
readme() {
  local root
  root=$(tree "$1")
  mkdir -p "$root/docs" "$root/img"
  printf '## Install\n' >"$root/docs/guide.md"
  printf 'png\n' >"$root/img/logo.png"
  printf 'MIT\n' >"$root/LICENSE"
  cat >"$root/README.md"
  echo "$root"
}
readme_clean=$(cat <<'EOF'
# scribe

<a href="LICENSE">Licence</a> and <a href="https://example.com/">site</a>.

<h1 align="center"><img src="img/logo.png" alt="logo" /></h1>

## Install

Read the [guide](docs/guide.md#install), [the top](#scribe) or [the licence](LICENSE).

<a id="setup"></a>
Set up with [setup](#setup) and ![logo](img/logo.png).

<img src="img/logo.png" srcset="img/logo.png 1x, img/logo.png 2x" alt="logo">

<img alt="a src=img/missing.png inside a value" src="img/logo.png">

[external](https://example.com/missing.md) and [guide by reference][g].

[g]: docs/guide.md

```markdown
[never checked](docs/missing.md)
```
EOF
)

# readme_with <name> <text>: the clean README with <text> appended.
readme_with() {
  local root
  root=$(readme "$1" <<<"$readme_clean")
  printf '%s\n' "$2" >>"$root/README.md"
  echo "$root"
}
printf 'outside\n' >"$work/outside-target.md"

clean=$(readme readme-clean <<<"$readme_clean")
expect pass check-readme-link.py "$clean" \
  "a README whose links, anchors, images and HTML attributes resolve"

expect fail check-readme-link.py "$(readme_with readme-link-missing '[x](docs/missing.md)')" \
  "a Markdown link to a missing file"
expect fail check-readme-link.py "$(readme_with readme-anchor-own '[x](#no-such-heading)')" \
  "a heading anchor that is not in the README"
expect fail check-readme-link.py \
  "$(readme_with readme-anchor-other '[x](docs/guide.md#no-such-heading)')" \
  "a heading anchor that is not in the file it names"
expect fail check-readme-link.py "$(readme_with readme-image-missing '![x](img/missing.png)')" \
  "a Markdown image path that does not resolve"
expect fail check-readme-link.py \
  "$(readme_with readme-html-src '<img src="img/missing.png" alt="x">')" \
  "an HTML img src that does not resolve"
srcset_img='<img src="img/logo.png" srcset="img/logo.png 1x, img/missing.png 2x" alt="x">'
expect fail check-readme-link.py "$(readme_with readme-html-srcset "$srcset_img")" \
  "an HTML srcset candidate that does not resolve"
expect fail check-readme-link.py \
  "$(readme_with readme-html-href '<a href="docs/missing.md">x</a>')" \
  "an HTML href that does not resolve"
expect fail check-readme-link.py \
  "$(readme_with readme-html-quoted-gt '<a title="a > b" href="docs/missing.md">x</a>')" \
  "an HTML href after a > inside a quoted attribute value"
expect fail check-readme-link.py \
  "$(readme_with readme-reference-missing $'[x][bad]\n\n[bad]: docs/missing.md')" \
  "a reference definition whose target does not resolve"
expect fail check-readme-link.py "$(readme_with readme-case-differs '[x](docs/Guide.md)')" \
  "a link whose case differs from the file on disk"
expect fail check-readme-link.py "$(readme_with readme-escapes-root '[x](../outside-target.md)')" \
  "a link that leaves the repository, even to a file that exists beside it"
expect fail check-readme-link.py \
  "$(readme_with readme-live-after-code-span '```x``` [y](docs/missing.md)')" \
  "a live link after a triple-backtick code span on the same line"
expect fail check-readme-link.py "$(tree readme-absent)" "a repository with no README.md"

# STD-09 R17: extend link and anchor checks to covered root and docs/ Markdown.
docs_clean=$(readme docs-links-clean <<<"$readme_clean")
mkdir -p "$docs_clean/docs/design/0-scribe" "$docs_clean/docs/standards/STD-09" \
  "$docs_clean/docs/design/_templates"
printf -- \
  '---\ntype: policy\nsummary: Contributing.\ncreated_date: 2026-12-09\nupdated_date: 2026-12-09\n---\n\nSee [guide](docs/guide.md#install) and [README](README.md#scribe).\n' \
  >"$docs_clean/CONTRIBUTING.md"
printf \
  '## Install\n\nBack to [README](../README.md#scribe) and [design](design/0-scribe/1_overview.md#overview).\n' \
  >"$docs_clean/docs/guide.md"
printf '# Overview\n\nUp to [guide](../../guide.md#install).\n' \
  >"$docs_clean/docs/design/0-scribe/1_overview.md"
# Excluded files (CHANGELOG without frontmatter, docs/standards/, docs/design/_templates/) do
# not fail.
printf '# Changelog\n\n[frozen](docs/missing.md)\n' >"$docs_clean/CHANGELOG.md"
printf '[waived](missing.md)\n' >"$docs_clean/docs/standards/STD-09/STD-09.md"
printf '[template](../../../crates/missing)\n' >"$docs_clean/docs/design/_templates/1_overview.md"
expect pass check-readme-link.py "$docs_clean" \
  "covered root and docs files whose relative links and anchors resolve"

docs_bad_link=$(readme docs-bad-link <<<"$readme_clean")
printf '## Install\n\nBroken [link](missing.md).\n' >"$docs_bad_link/docs/guide.md"
expect fail check-readme-link.py "$docs_bad_link" "a broken relative link inside docs/"

docs_bad_anchor=$(readme docs-bad-anchor <<<"$readme_clean")
printf '## Install\n\nBroken [anchor](../README.md#no-such-anchor).\n' \
  >"$docs_bad_anchor/docs/guide.md"
expect fail check-readme-link.py "$docs_bad_anchor" "a broken heading anchor inside docs/"

docs_escapes=$(readme docs-escapes <<<"$readme_clean")
printf '## Install\n\nEscape [outside](../../outside-target.md).\n' >"$docs_escapes/docs/guide.md"
expect fail check-readme-link.py "$docs_escapes" "a link in docs/ that escapes the repository root"

docs_root_bad=$(readme docs-root-bad <<<"$readme_clean")
printf '# Contributing\n\nBroken [link](docs/missing.md).\n' >"$docs_root_bad/CONTRIBUTING.md"
expect fail check-readme-link.py "$docs_root_bad" "a broken relative link in a covered root doc"

# --- generate-docs-index.py: STD-09 R15, R16, R29 ------------------------
docs_index_tree() { # docs_index_tree <name>
  local root="$work/$1"
  mkdir -p "$root/docs/design/0-scribe" "$root/docs/standards/STD-09" "$root/docs/design/_templates"
  printf '# README\n' >"$root/README.md"
  printf '# AGENTS\n' >"$root/AGENTS.md"
  printf '# Changelog\n' >"$root/CHANGELOG.md"
  printf -- \
    '---\ntype: policy\nsummary: Contributing rules.\ncreated_date: 2026-12-09\nupdated_date: 2026-12-09\n---\n\n# Contributing\n' \
    >"$root/CONTRIBUTING.md"
  printf -- \
    '---\ntype: design\nsummary: Feature board.\ncreated_date: 2026-12-09\nupdated_date: 2026-12-09\n---\n\n# Feature board\n' \
    >"$root/docs/design/FEATURES.md"
  printf -- \
    '---\ntype: guide\nsummary: Using the tool.\ncreated_date: 2026-12-09\nupdated_date: 2026-12-09\n---\n\n# Guide\n' \
    >"$root/docs/guide.md"
  printf -- \
    '---\ntype: design\nsummary: Feature doc omitted from index.\ncreated_date: 2026-12-09\nupdated_date: 2026-12-09\n---\n\n# Feature\n' \
    >"$root/docs/design/0-scribe/1_overview.md"
  printf '# Standard\n' >"$root/docs/standards/STD-09/STD-09.md"
  python3 "$GATES/generate-docs-index.py" "$root"
}

expect_docs_index() { # expect_docs_index <pass|fail> <tree> <what>
  case_count=$((case_count + 1))
  local got=pass
  python3 "$GATES/generate-docs-index.py" --check "$2" >"$work/out" 2>&1 || got=fail
  if [[ "$got" != "$1" ]]; then
    echo "check-gate: FAIL: generate-docs-index.py --check on $3: expected $1, got $got" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
}

docs_index_tree docs-index-clean
expect_docs_index pass "$work/docs-index-clean" "a freshly generated docs/INDEX.md"
if grep -Fq "0-scribe" "$work/docs-index-clean/docs/INDEX.md"; then
  echo "check-gate: FAIL: generated docs/INDEX.md included a feature design folder" >&2
  fail=1
fi
if [ "$(grep -c "FEATURES.md" "$work/docs-index-clean/docs/INDEX.md")" -ne 1 ]; then
  echo "check-gate: FAIL: generated docs/INDEX.md did not link FEATURES.md exactly once" >&2
  fail=1
fi

docs_index_tree docs-index-stale
printf '\n# Extra\n' >>"$work/docs-index-stale/docs/INDEX.md"
expect_docs_index fail "$work/docs-index-stale" "a stale docs/INDEX.md"

docs_index_tree docs-index-missing-fm
printf '# No frontmatter\n' >"$work/docs-index-missing-fm/docs/guide.md"
expect_docs_index fail "$work/docs-index-missing-fm" "a covered doc missing frontmatter"

docs_index_tree docs-index-legacy-key
printf -- \
  '---\ntype: guide\nsummary: Guide.\ncreated_date: 2026-12-09\nupdated_date: 2026-12-09\nlast_updated: 2026-12-09\n---\n\n# Guide\n' \
  >"$work/docs-index-legacy-key/docs/guide.md"
expect_docs_index fail "$work/docs-index-legacy-key" "a covered doc carrying legacy last_updated"

docs_index_tree docs-index-two-sentences
printf -- \
  '---\ntype: guide\nsummary: First sentence. Second sentence.\ncreated_date: 2026-12-09\nupdated_date: 2026-12-09\n---\n\n# Guide\n' \
  >"$work/docs-index-two-sentences/docs/guide.md"
expect_docs_index fail "$work/docs-index-two-sentences" "a covered doc with a two-sentence summary"

# --- check-store-format-claim.py: marked current-format claims in the store spec ---
# format_tree <name> <FORMAT>: a fixture root whose codec/mod.rs declares FORMAT
# and whose store spec is read from stdin.
format_tree() {
  local root
  root=$(tree "$1")
  mkdir -p "$root/crates/scribe-store/src/codec" "$root/docs/design/0-scribe/specs"
  printf 'pub(super) const FORMAT: u32 = %s;\n' "$2" >"$root/crates/scribe-store/src/codec/mod.rs"
  cat >"$root/docs/design/0-scribe/specs/store.md"
  echo "$root"
}
claims_clean=$(printf '%s\n' \
  'The code writes format <!-- current-format -->30 and reads formats 1–<!-- current-format -->30.' \
  'Format 29 adds groups. The format-28 release stamped `control.json` at 28.' \
  'The current format-<!-- current-format -->30 build stamps `control.json` at <!-- current-stamp -->30.')
# The markers each case below rewrites in claims_clean.
format_claim='writes format <!-- current-format -->'
stamp_claim='at <!-- current-stamp -->'
expect pass check-store-format-claim.py "$(format_tree claims-clean 30 <<<"$claims_clean")" \
  "marked claims that match FORMAT beside historical format statements"
expect fail check-store-format-claim.py "$(format_tree claims-bumped 31 <<<"$claims_clean")" \
  "marked claims left at 30 after FORMAT moved to 31"
expect fail check-store-format-claim.py \
  "$(format_tree claims-stale-format 30 <<<"${claims_clean/${format_claim}30/${format_claim}29}")" \
  "a marked current-format claim that differs from FORMAT"
expect fail check-store-format-claim.py \
  "$(format_tree claims-stale-stamp 30 <<<"${claims_clean/${stamp_claim}30/${stamp_claim}28}")" \
  "a marked current control-stamp claim that differs from FORMAT"
claims=${claims_clean/${stamp_claim}30/${stamp_claim}thirty}
expect fail check-store-format-claim.py "$(format_tree claims-no-number 30 <<<"$claims")" \
  "a marker not followed by a number"
claims=${claims_clean/${stamp_claim}30/at <!-- current-stmap -->30}
expect fail check-store-format-claim.py "$(format_tree claims-bad-kind 30 <<<"$claims")" \
  "a marker of an unknown kind"
claims=${claims_clean/${format_claim}30/${format_claim}30.1}
expect fail check-store-format-claim.py "$(format_tree claims-fraction-format 30 <<<"$claims")" \
  "a marked current-format claim that is a fraction (30.1) of FORMAT"
claims=${claims_clean/${stamp_claim}30/${stamp_claim}30.1}
expect fail check-store-format-claim.py "$(format_tree claims-fraction-stamp 30 <<<"$claims")" \
  "a marked current-stamp claim that is a fraction (30.1) of FORMAT"
claims_punctuated=$(printf '%s\n' \
  'The code writes format <!-- current-format -->30. Reads formats 1–<!-- current-format -->30.' \
  'Stamps `control.json` at <!-- current-stamp -->30-build.')
expect pass check-store-format-claim.py \
  "$(format_tree claims-punctuated 30 <<<"$claims_punctuated")" \
  "marked claims followed by sentence punctuation or a build hyphen"
expect fail check-store-format-claim.py \
  "$(format_tree claims-unmarked 30 <<<'The code writes format 30.')" \
  "a spec with no marked claim"
expect fail check-store-format-claim.py "$(tree claims-absent)" \
  "a tree with no codec.rs or store spec"

# The published session-ID tables must match the same matrix as CLI tests.
outcomes=$(tree outcomes)
mkdir -p "$outcomes/scripts" "$outcomes/docs/guide" "$outcomes/docs/design/0-scribe"
cp "$here/session-id-outcomes.json" "$outcomes/scripts/"
cp "$here/../docs/guide/commands.md" "$outcomes/docs/guide/commands.md"
cp "$here/../docs/design/0-scribe/2_design.md" "$outcomes/docs/design/0-scribe/2_design.md"
expect pass check-session-id-outcome.py "$outcomes" "matching session-ID outcome tables"
sed -i.bak 's/Refused as not switched on/Stale outcome/' "$outcomes/docs/guide/commands.md"
expect fail check-session-id-outcome.py "$outcomes" "a stale session-ID outcome table"

# --- check-terminal-guard.sh: one terminal decision, and its environment names --
# Composition captures the log and terminal names; the output module decides
# the terminal; any other module that decides, probes or names one fails
# (STD-01 R17, STD-02 R3, R15). Standard stream calls and print macros are
# enforced by Clippy (`clippy.toml` and `Cargo.toml`); this guard also rejects
# public stdout/stderr reexports outside the output boundary. A doc comment or
# a test names one harmlessly.
guard_tree() {
  local root="$work/$1"
  mkdir -p "$root/crates/scribe-core/src" "$root/crates/scribe/src/output/tests" \
    "$root/crates/scribe/src/command"
  printf '//! composition\npub const LOG_ENV: &str = "SCRIBE_LOG";\n' \
    >"$root/crates/scribe-core/src/composition.rs"
  printf \
    '//! output\npub(crate) fn decide() -> bool {\n    cw_cli::Probe::detect().is_some() && cw_cli::Terminal::detect(&env, "scribe", None).is_some()\n}\n' \
    >"$root/crates/scribe/src/output/mod.rs"
  printf '#[test]\nfn no_color() {\n    let _ = Env::from_vars([("NO_COLOR", "1")]);\n}\n' \
    >"$root/crates/scribe/src/output/tests/render.rs"
  printf '/// Output format [default: $SCRIBE_FORMAT, else auto]\npub(crate) fn run() {}\n' \
    >"$root/crates/scribe/src/command/entry.rs"
  printf 'pub(crate) fn cli() {}\n' >"$root/crates/scribe/src/cli.rs"
  echo "$root"
}

clean=$(guard_tree guard-clean)
expect pass check-terminal-guard.sh "$clean" \
  "composition captures the log name, output decides, a doc comment and a test name a variable"

stream_call=$(guard_tree guard-stream-call)
printf 'pub(crate) fn write() { let _ = std::io::stdout(); }\n' \
  >>"$stream_call/crates/scribe/src/command/entry.rs"
expect pass check-terminal-guard.sh "$stream_call" \
  "ordinary stdout calls remain for Clippy to reject"

stream_owner=$(guard_tree guard-stream-owner)
printf 'pub use std::io::stdout as output_stdout;\n' \
  >>"$stream_owner/crates/scribe/src/output/mod.rs"
expect pass check-terminal-guard.sh "$stream_owner" \
  "the output boundary may reexport its owned stdout handle"

# Each alias-scoping fixture is compiled by rustc before the guard is checked,
# so these cases exercise valid Rust source rather than lexer-only fragments.
rustc_fixture() {
  local source="$1" name="$2"
  shift 2
  if ! rustc --edition=2024 --crate-type lib --emit=metadata "$@" \
    -o "$work/$name.rmeta" "$source" >"$work/rustc.out" 2>&1; then
    echo "check-gate: FAIL: rustc rejected $name" >&2
    sed 's/^/  | /' "$work/rustc.out" >&2
    fail=1
  fi
}

# A named type re-exported by repository/mod.rs carries the same sibling edge
# as importing that type from its owning module. Compile both fixtures first so
# the gate sees valid Rust 2024 module trees.
repo_reexport_tree() {
  local root
  root=$(store_tree "$1")
  printf 'pub mod repository;\n' >"$root/crates/scribe-store/src/lib.rs"
  cat >"$root/crates/scribe-store/src/repository/mod.rs" <<'EOF'
pub mod entry;
pub mod message;
EOF
  echo "$root"
}

# The declaration may name the child module unqualified, through self::, or
# through crate::; all three resolve to the same sibling edge (STD-02 R6).
for reexport_form in "entry" "self::entry" "crate::repository::entry"; do
  reexport_tag=${reexport_form//:/_}
  repo_reexport_up=$(repo_reexport_tree "order-repo-named-reexport-upward-$reexport_tag")
  printf 'pub use %s::Record;\n' "$reexport_form" \
    >>"$repo_reexport_up/crates/scribe-store/src/repository/mod.rs"
  printf 'pub struct Record;\n' \
    >"$repo_reexport_up/crates/scribe-store/src/repository/entry.rs"
  cat >"$repo_reexport_up/crates/scribe-store/src/repository/message.rs" <<'EOF'
use super::Record;
pub fn consume(_: Record) {}
EOF
  rustc_fixture "$repo_reexport_up/crates/scribe-store/src/lib.rs" \
    "order-repo-named-reexport-upward-$reexport_tag"
  expect fail check-dependency-direction.sh "$repo_reexport_up" \
    "upward repository dependency through a named parent re-export via $reexport_form (message -> entry)"
  if ! grep -Fq "scribe-store::repository: message imports entry, which is not lower" \
    "$work/out"; then
    echo \
      "check-gate: FAIL: named parent re-export via $reexport_form lacks the canonical upward diagnostic" \
      >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi

  reexport_down_form=${reexport_form//entry/message}
  repo_reexport_down=$(repo_reexport_tree "order-repo-named-reexport-downward-$reexport_tag")
  printf 'pub use %s::Record;\n' "$reexport_down_form" \
    >>"$repo_reexport_down/crates/scribe-store/src/repository/mod.rs"
  printf 'pub struct Record;\n' \
    >"$repo_reexport_down/crates/scribe-store/src/repository/message.rs"
  cat >"$repo_reexport_down/crates/scribe-store/src/repository/entry.rs" <<'EOF'
use super::Record;
pub fn consume(_: Record) {}
EOF
  rustc_fixture "$repo_reexport_down/crates/scribe-store/src/lib.rs" \
    "order-repo-named-reexport-downward-$reexport_tag"
  expect pass check-dependency-direction.sh "$repo_reexport_down" \
    "downward repository dependency through a named parent re-export via $reexport_down_form (entry -> message)"
done

# An anonymous import (`use ... as _;`) in the parent binds no name there, so an
# independently defined parent item of the same spelling belongs to the parent,
# not the later sibling. Direct anonymous imports in an earlier sibling and
# named parent re-exports still create the sibling edge (STD-02 R39).
for anon_form in "entry::Record as _" "self::entry::Record as _" \
  "crate::repository::entry::Record as _" "entry::{Record as _}"; do
  anon_tag=$(printf '%s' "$anon_form" | tr -c 'A-Za-z0-9' '_')
  repo_anon=$(repo_reexport_tree "order-repo-anon-parent-$anon_tag")
  cat >>"$repo_anon/crates/scribe-store/src/repository/mod.rs" <<EOF
pub use $anon_form;
pub struct Record;
EOF
  printf 'pub trait Record {}\n' \
    >"$repo_anon/crates/scribe-store/src/repository/entry.rs"
  cat >"$repo_anon/crates/scribe-store/src/repository/message.rs" <<'EOF'
use super::Record;
pub fn consume(_: Record) {}
EOF
  rustc_fixture "$repo_anon/crates/scribe-store/src/lib.rs" \
    "order-repo-anon-parent-$anon_tag"
  expect pass check-dependency-direction.sh "$repo_anon" \
    "anonymous parent trait import via $anon_form alongside parent struct Record"
done

repo_anon_named_up=$(repo_reexport_tree "order-repo-anon-plus-named-upward")
cat >>"$repo_anon_named_up/crates/scribe-store/src/repository/mod.rs" <<'EOF'
pub use entry::Record as _;
pub use entry::Other as Renamed;
pub struct Record;
EOF
cat >"$repo_anon_named_up/crates/scribe-store/src/repository/entry.rs" <<'EOF'
pub trait Record {}
pub struct Other;
EOF
cat >"$repo_anon_named_up/crates/scribe-store/src/repository/message.rs" <<'EOF'
use super::Renamed;
pub fn consume(_: Renamed) {}
EOF
rustc_fixture "$repo_anon_named_up/crates/scribe-store/src/lib.rs" \
  "order-repo-anon-plus-named-upward"
expect fail check-dependency-direction.sh "$repo_anon_named_up" \
  "renamed sibling re-export beside anonymous trait import still catches upward edge (message -> entry)"
if ! grep -Fq "scribe-store::repository: message imports entry, which is not lower" \
  "$work/out"; then
  echo \
    "check-gate: FAIL: named re-export beside anonymous import lacks canonical upward diagnostic" \
    >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

for anon_direct in "super::entry::Record as _" "super::entry as _"; do
  anon_tag=$(printf '%s' "$anon_direct" | tr -c 'A-Za-z0-9' '_')
  repo_anon_direct_up=$(repo_reexport_tree "order-repo-anon-direct-upward-$anon_tag")
  cat >>"$repo_anon_direct_up/crates/scribe-store/src/repository/mod.rs" <<'EOF'
pub use entry::Record as _;
pub struct Record;
EOF
  printf 'pub trait Record {}\n' \
    >"$repo_anon_direct_up/crates/scribe-store/src/repository/entry.rs"
  cat >"$repo_anon_direct_up/crates/scribe-store/src/repository/message.rs" <<EOF
use $anon_direct;
use super::Record;
pub fn consume(_: Record) {}
EOF
  rustc_fixture "$repo_anon_direct_up/crates/scribe-store/src/lib.rs" \
    "order-repo-anon-direct-upward-$anon_tag"
  expect fail check-dependency-direction.sh "$repo_anon_direct_up" \
    "direct anonymous import from later sibling via $anon_direct rejects upward edge (message -> entry)"
  if ! grep -Fq "scribe-store::repository: message imports entry, which is not lower" \
    "$work/out"; then
    echo "check-gate: FAIL: direct anonymous import via $anon_direct lacks canonical diagnostic" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
done

root_anon_clean=$(store_tree "root-anon-parent")
cat >"$root_anon_clean/crates/scribe-store/src/lib.rs" <<'EOF'
pub mod store;
pub mod driver;
pub use store::Handle as _;
pub struct Handle;
EOF
printf 'pub trait Handle {}\n' \
  >"$root_anon_clean/crates/scribe-store/src/store/mod.rs"
cat >"$root_anon_clean/crates/scribe-store/src/driver/mod.rs" <<'EOF'
use crate::Handle;
pub fn open(_: Handle) {}
EOF
rustc_fixture "$root_anon_clean/crates/scribe-store/src/lib.rs" \
  "root-anon-parent"
expect pass check-dependency-direction.sh "$root_anon_clean" \
  "crate-root anonymous import alongside parent struct Handle"

# Rust 2024 resolves `::entry` and `::{entry::Record}` from the extern
# prelude, not from a same-named child module `repository::entry` (STD-02 R39).
# Using `record.ext` in `message.rs` proves rustc resolved `super::Record` to
# the external crate rather than local `repository::entry::Record`.
cat >"$work/extern-entry.rs" <<'EOF'
pub struct Record {
    pub ext: u8,
}
EOF
rustc_fixture "$work/extern-entry.rs" libentries --crate-name entry

for abs_form in "::entry::Record" "::{entry::Record}" "::entry::{Record}"; do
  abs_tag=$(printf '%s' "$abs_form" | tr -c 'A-Za-z0-9' '_')
  repo_abs_ext=$(repo_reexport_tree "order-repo-abs-extern-$abs_tag")
  printf 'pub use %s;\n' "$abs_form" \
    >>"$repo_abs_ext/crates/scribe-store/src/repository/mod.rs"
  cat >"$repo_abs_ext/crates/scribe-store/src/repository/entry.rs" <<'EOF'
pub struct Record {
    pub local: u8,
}
EOF
  cat >"$repo_abs_ext/crates/scribe-store/src/repository/message.rs" <<'EOF'
use super::Record;
pub fn consume(record: Record) -> u8 {
    record.ext
}
pub fn consume_direct(record: ::entry::Record) -> u8 {
    record.ext
}
use ::entry::Record as Direct;
pub fn consume_imported(record: Direct) -> u8 {
    record.ext
}
EOF
  rustc_fixture "$repo_abs_ext/crates/scribe-store/src/lib.rs" \
    "order-repo-abs-extern-$abs_tag" \
    --extern entry="$work/libentries.rmeta"
  expect pass check-dependency-direction.sh "$repo_abs_ext" \
    "absolute extern parent re-export via $abs_form and direct import beside same-named child entry"
done

# An unqualified parent re-export names a child module only when the child is
# in the normal build. With `#[cfg(test)] pub mod entry;` the head `entry`
# is the extern crate, so `message` has no edge to the test-only sibling. A
# production `entry` sibling (cases above) still yields the upward edge, and
# a test-only sibling of another name leaves that edge in place, and so does a
# child declared once under each cfg.
repo_test_child_ext=$(repo_reexport_tree "order-repo-test-child-extern")
cat >"$repo_test_child_ext/crates/scribe-store/src/repository/mod.rs" <<'EOF'
#[cfg(test)]
pub mod entry;
pub mod message;
pub use entry::Record;
EOF
cat >"$repo_test_child_ext/crates/scribe-store/src/repository/entry.rs" <<'EOF'
pub struct Record {
    pub local: u8,
}
EOF
cat >"$repo_test_child_ext/crates/scribe-store/src/repository/message.rs" <<'EOF'
use super::Record;
pub fn consume(record: Record) -> u8 {
    record.ext
}
EOF
rustc_fixture "$repo_test_child_ext/crates/scribe-store/src/lib.rs" \
  "order-repo-test-child-extern" --extern entry="$work/libentries.rmeta"
expect pass check-dependency-direction.sh "$repo_test_child_ext" \
  "unqualified extern parent re-export beside a cfg(test)-only child entry"

repo_test_other_up=$(repo_reexport_tree "order-repo-test-other-upward")
cat >"$repo_test_other_up/crates/scribe-store/src/repository/mod.rs" <<'EOF'
#[cfg(test)]
pub mod entry;
#[cfg(not(test))]
pub mod entry;
pub mod message;
#[cfg(test)]
pub mod fixture;
pub use entry::Record;
EOF
printf 'pub struct Record;\n' \
  >"$repo_test_other_up/crates/scribe-store/src/repository/entry.rs"
printf 'pub struct Fixture;\n' \
  >"$repo_test_other_up/crates/scribe-store/src/repository/fixture.rs"
cat >"$repo_test_other_up/crates/scribe-store/src/repository/message.rs" <<'EOF'
use super::Record;
pub fn consume(_: Record) {}
EOF
rustc_fixture "$repo_test_other_up/crates/scribe-store/src/lib.rs" \
  "order-repo-test-other-upward"
expect fail check-dependency-direction.sh "$repo_test_other_up" \
  "upward re-export of an entry sibling declared under both cfgs, beside a cfg(test)-only one"
if ! grep -Fq "scribe-store::repository: message imports entry, which is not lower" \
  "$work/out"; then
  echo \
    "check-gate: FAIL: production sibling re-export beside a test-only child lacks the canonical upward diagnostic" \
    >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

# The same Rust 2024 extern-prelude rule holds at the crate root: `pub use ::store::Handle;`
# does not turn `crate::Handle` into an alias of the local `store` unit.
cat >"$work/extern-store.rs" <<'EOF'
pub struct Handle {
    pub ext: u8,
}
EOF
rustc_fixture "$work/extern-store.rs" libstore --crate-name store

for abs_root_form in "::store::Handle" "::{store::Handle}"; do
  abs_root_tag=$(printf '%s' "$abs_root_form" | tr -c 'A-Za-z0-9' '_')
  root_abs_ext=$(store_tree "root-abs-extern-$abs_root_tag")
  cat >"$root_abs_ext/crates/scribe-store/src/lib.rs" <<EOF
pub mod store;
pub mod driver;
pub use $abs_root_form;
EOF
  cat >"$root_abs_ext/crates/scribe-store/src/store/mod.rs" <<'EOF'
pub struct Handle {
    pub local: u8,
}
EOF
  cat >"$root_abs_ext/crates/scribe-store/src/driver/mod.rs" <<'EOF'
use crate::Handle;
pub fn open(handle: Handle) -> u8 {
    handle.ext
}
EOF
  rustc_fixture "$root_abs_ext/crates/scribe-store/src/lib.rs" \
    "root-abs-extern-$abs_root_tag" \
    --extern store="$work/libstore.rmeta"
  expect pass check-dependency-direction.sh "$root_abs_ext" \
    "crate-root absolute extern re-export via $abs_root_form beside same-named store unit"
done

self_alias_bad=$(guard_tree guard-stream-self-alias-bad)
cat >>"$self_alias_bad/crates/scribe/src/command/entry.rs" <<'EOF'
use std::io as host_io;
pub use self::host_io::stdout as handle;
EOF
rustc_fixture "$self_alias_bad/crates/scribe/src/command/entry.rs" \
  guard-stream-self-alias-bad
expect fail check-terminal-guard.sh "$self_alias_bad" \
  "a self::-prefixed module-local stream alias reexport outside output"
if ! grep -Fq 'terminal-guard: public standard stream reexports belong' "$work/out"; then
  echo "check-gate: FAIL: self::-prefixed stream reexport lacks its diagnostic" >&2
  fail=1
fi

self_alias_owner=$(guard_tree guard-stream-self-alias-owner)
cat >"$self_alias_owner/crates/scribe/src/output/self_alias.rs" <<'EOF'
use std::io as host_io;
pub use self::host_io::stdout as handle;
EOF
rustc_fixture "$self_alias_owner/crates/scribe/src/output/self_alias.rs" \
  guard-stream-self-alias-owner
expect pass check-terminal-guard.sh "$self_alias_owner" \
  "the output boundary may reexport stdout through a self::-prefixed alias"

# super:: and crate:: name a module, and an alias resolves through that module
# (ORB-29686). A super:: or crate:: path from a file's top level names a module
# outside the file, so an alias of this file does not resolve it.
super_alias_bad=$(guard_tree guard-stream-super-alias-bad)
cat >>"$super_alias_bad/crates/scribe/src/command/entry.rs" <<'EOF'
mod a {
    use std::io as h;
    pub mod b { pub use super::h::stdout; }
}
EOF
rustc_fixture "$super_alias_bad/crates/scribe/src/command/entry.rs" \
  guard-stream-super-alias-bad
expect fail check-terminal-guard.sh "$super_alias_bad" \
  "a super::-prefixed module-local stream alias reexport outside output"
if ! grep -Fq 'terminal-guard: public standard stream reexports belong' "$work/out"; then
  echo "check-gate: FAIL: super::-prefixed stream reexport lacks its diagnostic" >&2
  fail=1
fi

super_alias_owner=$(guard_tree guard-stream-super-alias-owner)
cat >"$super_alias_owner/crates/scribe/src/output/super_alias.rs" <<'EOF'
mod a {
    use std::io as h;
    pub mod b { pub use super::h::stdout; }
}
EOF
rustc_fixture "$super_alias_owner/crates/scribe/src/output/super_alias.rs" \
  guard-stream-super-alias-owner
expect pass check-terminal-guard.sh "$super_alias_owner" \
  "the output boundary may reexport stdout through a super::-prefixed alias"

crate_alias_bad=$(guard_tree guard-stream-crate-alias-bad)
cat >>"$crate_alias_bad/crates/scribe/src/main.rs" <<'EOF'
use std::io as h;
pub use crate::h::stdout;
EOF
rustc_fixture "$crate_alias_bad/crates/scribe/src/main.rs" guard-stream-crate-alias-bad
expect fail check-terminal-guard.sh "$crate_alias_bad" \
  "a crate::-prefixed root alias reexport in a crate root outside output"
if ! grep -Fq 'terminal-guard: public standard stream reexports belong' "$work/out"; then
  echo "check-gate: FAIL: crate::-prefixed stream reexport lacks its diagnostic" >&2
  fail=1
fi

crate_walk_bad=$(guard_tree guard-stream-crate-walk-bad)
cat >>"$crate_walk_bad/crates/scribe/src/main.rs" <<'EOF'
mod a {
    pub(crate) use std::io as h;
}
pub use crate::a::h::stdout;
EOF
rustc_fixture "$crate_walk_bad/crates/scribe/src/main.rs" guard-stream-crate-walk-bad
expect fail check-terminal-guard.sh "$crate_walk_bad" \
  "a crate::-prefixed stream reexport through a child module's alias"

# Rust 2024 resolves `::elsewhere` from the extern prelude, not from the local
# module of the same name (ORB-29922). The local `h` alias of std::io must not
# make that reexport look like std::io::stdout. `const _: fn() = stdout`
# type-checks only the external function: std::io::stdout returns Stdout.
extern_absolute=$(guard_tree guard-stream-extern-absolute)
cat >"$work/elsewhere-stdout.rs" <<'EOF'
pub mod h {
    pub fn stdout() {}
}
EOF
if ! rustc --edition=2024 --crate-type lib --crate-name elsewhere --emit=metadata \
  -o "$work/libelsewhere.rmeta" "$work/elsewhere-stdout.rs" >"$work/rustc.out" 2>&1; then
  echo "check-gate: FAIL: rustc rejected the elsewhere crate" >&2
  sed 's/^/  | /' "$work/rustc.out" >&2
  fail=1
else
  cat >"$extern_absolute/crates/scribe/src/main.rs" <<'EOF'
mod elsewhere {
    pub(crate) use std::io as h;
}
pub use ::elsewhere::h::stdout;
pub use ::elsewhere::{h::stdout as grouped_stdout};
pub use ::{elsewhere::h::stdout as rooted_stdout};
const _: fn() = stdout;
const _: fn() = grouped_stdout;
const _: fn() = rooted_stdout;
fn main() {}
EOF
  if ! rustc --edition=2024 --emit=metadata \
    --extern elsewhere="$work/libelsewhere.rmeta" \
    -o "$work/guard-stream-extern-absolute.rmeta" \
    "$extern_absolute/crates/scribe/src/main.rs" >"$work/rustc.out" 2>&1; then
    echo "check-gate: FAIL: rustc rejected guard-stream-extern-absolute" >&2
    sed 's/^/  | /' "$work/rustc.out" >&2
    fail=1
  else
    expect pass check-terminal-guard.sh "$extern_absolute" \
      "an absolute extern-prelude path is not the same-named local std::io alias"
    if grep -Fq 'public standard stream reexport' "$work/out"; then
      echo "check-gate: FAIL: absolute extern path produced a stream reexport diagnostic" >&2
      fail=1
    fi
  fi
fi

# The same local child alias, reached by its bare path, is still std::io::stdout.
extern_local=$(guard_tree guard-stream-extern-local)
cat >"$extern_local/crates/scribe/src/main.rs" <<'EOF'
mod elsewhere {
    pub(crate) use std::io as h;
}
pub use elsewhere::h::stdout;
fn main() {}
EOF
rustc_fixture "$extern_local/crates/scribe/src/main.rs" guard-stream-extern-local
expect fail check-terminal-guard.sh "$extern_local" \
  "a bare reexport through the local child alias still names std::io::stdout"
if ! grep -Fq 'terminal-guard: public standard stream reexports belong' "$work/out"; then
  echo "check-gate: FAIL: local child alias reexport lacks its diagnostic" >&2
  fail=1
fi
if ! grep -Fq 'crates/scribe/src/main.rs:' "$work/out" ||
  ! grep -Fq 'public standard stream reexport' "$work/out"; then
  echo "check-gate: FAIL: local child alias diagnostic is not on main.rs outside output" >&2
  fail=1
fi

# rustc compiles command/mod.rs as the crate root, so it is entry's parent and
# declares the h that super:: and crate:: reach. entry.rs has its own std::io h
# that neither path may reach: entry is not a crate root, so its top level has
# no parent or crate root of its own to match.
outside_prefix=$(guard_tree guard-stream-outside-prefix)
printf 'pub mod entry;\npub mod h { pub fn stdout() {} }\n' \
  >"$outside_prefix/crates/scribe/src/command/mod.rs"
cat >>"$outside_prefix/crates/scribe/src/command/entry.rs" <<'EOF'
use std::io as h;
pub use super::h::stdout;
pub use crate::h::stdout as crate_stdout;
EOF
rustc_fixture "$outside_prefix/crates/scribe/src/command/mod.rs" guard-stream-outside-prefix
expect pass check-terminal-guard.sh "$outside_prefix" \
  "a file's own alias does not resolve super:: or crate:: paths that name modules outside it"

block_local_alias=$(guard_tree guard-stream-block-local-alias)
cat >>"$block_local_alias/crates/scribe/src/command/entry.rs" <<'EOF'
pub mod host_io { pub fn stdout() {} }
pub use host_io::stdout as local_handle;
pub fn f() { use std::io as host_io; let _ = host_io::stdout; }
EOF
rustc_fixture "$block_local_alias/crates/scribe/src/command/entry.rs" \
  guard-stream-block-local-alias
expect pass check-terminal-guard.sh "$block_local_alias" \
  "a function-local std::io alias does not change a module-local reexport"

test_only_alias=$(guard_tree guard-stream-test-only-alias)
cat >>"$test_only_alias/crates/scribe/src/command/entry.rs" <<'EOF'
#[cfg(test)]
use std::io as host_io;
pub mod host_io { pub fn stdout() {} }
pub use host_io::stdout as local_handle;
EOF
rustc_fixture "$test_only_alias/crates/scribe/src/command/entry.rs" \
  guard-stream-test-only-alias
expect pass check-terminal-guard.sh "$test_only_alias" \
  "a test-only std::io alias does not change a non-test module reexport"

module_level_alias=$(guard_tree guard-stream-module-level-alias)
cat >>"$module_level_alias/crates/scribe/src/command/entry.rs" <<'EOF'
use std::io as host_io;
pub use host_io::stdout as handle;
EOF
rustc_fixture "$module_level_alias/crates/scribe/src/command/entry.rs" \
  guard-stream-module-level-alias
expect fail check-terminal-guard.sh "$module_level_alias" \
  "a module-level std::io alias still resolves to a public stream reexport"
if ! grep -Fq 'terminal-guard: public standard stream reexports belong' "$work/out"; then
  echo "check-gate: FAIL: module-level alias reexport lacks its diagnostic" >&2
  fail=1
fi

variant=0
for reexport in \
  'pub use std::io::stdout as handle;' \
  'pub use ::std::io::stdout as handle;' \
  'pub use std::io::stderr as handle;' \
  'pub use std::io::{stdout as handle};' \
  'pub use std::io::{Write, stderr as handle};'; do
  variant=$((variant + 1))
  stream_reexport=$(guard_tree "guard-stream-reexport-$variant")
  printf '%s\n' "$reexport" \
    >>"$stream_reexport/crates/scribe/src/command/entry.rs"
  expect fail check-terminal-guard.sh "$stream_reexport" \
    "a public stdout/stderr reexport outside output, without a local call: $reexport"
  if ! grep -Fq "terminal-guard: public standard stream reexports belong" "$work/out"; then
    echo "check-gate: FAIL: public stream reexport lacks its diagnostic: $reexport" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
done

# Exercise the Rust lexer and alias resolution, including independent statements
# on one line and whitespace or comments between visibility and use.
variant=0
for reexport in \
  'pub use std::{io::stdout as handle};' \
  'pub use ::std::{io::stdout as handle};' \
  'pub use ::std::io::*;' \
  'pub use std::{fmt::Debug, io::{Write, stderr as handle}};' \
  'pub use std::io::*;' \
  'pub use std::io::stdout as r#handle;' \
  'pub use std::io::r#stdout as handle;' \
  $'pub use std::fmt::Display; pub use std::io::{\n stdout as handle,\n};' \
  $'pub\nuse std::io::stdout as handle;' \
  'pub /* ok */ use std::io::stdout as handle;' \
  'use std::io as host_io; pub use host_io::stdout as handle;' \
  'use std as host; use host::io as host_io; pub use host_io::*;'; do
  variant=$((variant + 1))
  fixture=$(guard_tree "guard-stream-tree-$variant")
  printf '%s\n' "$reexport" >>"$fixture/crates/scribe/src/command/entry.rs"
  expect fail check-terminal-guard.sh "$fixture" "parsed public stream reexport: $reexport"
  if ! grep -Fq 'terminal-guard: public standard stream reexports belong' "$work/out"; then
    echo "check-gate: FAIL: parsed reexport lacks its diagnostic: $reexport" >&2
    fail=1
  fi
done

stream_literals=$(guard_tree guard-stream-literals)
cat >>"$stream_literals/crates/scribe/src/command/entry.rs" <<'EOF'
pub const DOC: &str = "pub use std::io::stdout as handle;";
/* pub use std::io::stdout as handle; */
pub use std::io::Write;
use std::io as host_io;
mod other { pub use host_io::stdout as handle; }
EOF
expect pass check-terminal-guard.sh "$stream_literals" \
  "strings, block comments, unrelated imports and another module's alias are not reexports"

stream_reexport_multiline=$(guard_tree guard-stream-reexport-multiline)
printf 'pub use std::io::{\n    stdout as multiline_handle,\n};\n' \
  >>"$stream_reexport_multiline/crates/scribe/src/command/entry.rs"
expect fail check-terminal-guard.sh "$stream_reexport_multiline" \
  "a multiline public stdout reexport outside output, without a local call"
if ! grep -Fq "terminal-guard: public standard stream reexports belong" "$work/out"; then
  echo "check-gate: FAIL: multiline public stream reexport lacks its diagnostic" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

decision=$(guard_tree guard-second-decision)
printf \
  'pub(crate) fn f() -> bool {\n    cw_cli::Terminal::detect(&env, "scribe", None).is_some()\n}\n' \
  >>"$decision/crates/scribe/src/command/entry.rs"
expect fail check-terminal-guard.sh "$decision" "a second terminal decision in a command module"

probe=$(guard_tree guard-probe)
printf 'pub(crate) fn g() {\n    let _ = cw_cli::Probe::detect();\n}\n' \
  >>"$probe/crates/scribe/src/cli.rs"
expect fail check-terminal-guard.sh "$probe" "a terminal probe in the CLI outside output"

raw=$(guard_tree guard-raw-color)
printf 'pub(crate) fn k() -> bool {\n    std::env::var_os("NO_COLOR").is_some()\n}\n' \
  >>"$raw/crates/scribe/src/command/entry.rs"
expect fail check-terminal-guard.sh "$raw" "a raw NO_COLOR read in a command module"

log=$(guard_tree guard-log-output)
printf 'pub(crate) fn log_name() -> &'\''static str {\n    "SCRIBE_LOG"\n}\n' \
  >>"$log/crates/scribe/src/output/mod.rs"
expect fail check-terminal-guard.sh "$log" "the output module naming SCRIBE_LOG itself"

core=$(guard_tree guard-core-format)
printf 'pub fn format_name() -> &'\''static str {\n    "SCRIBE_FORMAT"\n}\n' \
  >"$core/crates/scribe-core/src/format_name.rs"
expect fail check-terminal-guard.sh "$core" "a core module naming SCRIBE_FORMAT"

# An unusable root scans nothing, so the guard must fail closed (STD-04
# R10): no crates tree, a file named crates, or no Rust sources under
# crates/. A valid clean tree still passes (guard-clean above); grep's
# ordinary no-match stays a pass.
empty_root="$work/guard-no-crates"
mkdir -p "$empty_root"
expect fail check-terminal-guard.sh "$empty_root" "a root with no crates tree"
if ! grep -Fq "terminal-guard: cannot scan" "$work/out"; then
  echo "check-gate: FAIL: missing cannot-scan diagnostic for a root with no crates" >&2
  fail=1
fi

file_root="$work/guard-crates-file"
mkdir -p "$file_root"
printf 'not a directory\n' >"$file_root/crates"
expect fail check-terminal-guard.sh "$file_root" "a root where crates is a plain file"
if ! grep -Fq "terminal-guard: cannot scan" "$work/out"; then
  echo "check-gate: FAIL: missing cannot-scan diagnostic for a crates file" >&2
  fail=1
fi

norust_root="$work/guard-no-rust"
mkdir -p "$norust_root/crates/scribe/src"
printf '[package]\nname = "scribe"\n' >"$norust_root/crates/scribe/Cargo.toml"
expect fail check-terminal-guard.sh "$norust_root" "a crates tree with no Rust sources"
if ! grep -Fq "terminal-guard: cannot scan" "$work/out"; then
  echo "check-gate: FAIL: missing cannot-scan diagnostic for a crates tree with no Rust" >&2
  fail=1
fi

# Scan files come from mktemp. With TMPDIR absent none can be created, and a
# redirection into a missing file exits 1, the status of a clean no-match. So
# the guard must fail with its cannot-scan diagnostic and never print ok, for
# a tree with a violation and for a clean one (STD-04 R10). The usable-TMPDIR
# controls show the same trees decide on their content, so the absent
# directory is the only cause of the failure.
absent_tmp="$work/absent-tmpdir"
guard_violation=$(guard_tree guard-violation-tmp)
printf 'pub(crate) fn h() {\n    let _ = cw_cli::Probe::detect();\n}\n' \
  >>"$guard_violation/crates/scribe/src/command/entry.rs"
guard_clean=$(guard_tree guard-clean-tmp)

for tree in "$guard_violation" "$guard_clean"; do
  TMPDIR="$absent_tmp" expect fail check-terminal-guard.sh "$tree" \
    "a tree with TMPDIR absent, so no scan file can be created"
  if ! grep -Fq "terminal-guard: cannot scan" "$work/out" ||
    grep -Fq "terminal-guard: ok" "$work/out"; then
    echo "check-gate: FAIL: $tree with TMPDIR absent did not report cannot-scan without ok" >&2
    fail=1
  fi
done
TMPDIR="$work" expect pass check-terminal-guard.sh "$guard_clean" \
  "a clean readable tree with a usable TMPDIR has no matches and passes"
TMPDIR="$work" expect fail check-terminal-guard.sh "$guard_violation" \
  "a terminal violation with a usable TMPDIR still fails"

# A root whose only Rust sources sit under excluded `tests/` directories scans
# zero eligible files, so it must fail closed with an actionable diagnostic
# (STD-04 R10) rather than reporting ok. Adding an eligible non-test source
# lets the same root pass.
tests_only="$work/guard-tests-only"
mkdir -p "$tests_only/crates/scribe/tests"
printf '#[test]\nfn example() { let _ = cw_cli::Probe::detect(); }\n' \
  >"$tests_only/crates/scribe/tests/example.rs"
expect fail check-terminal-guard.sh "$tests_only" \
  "a root containing only crates/scribe/tests/*.rs (excluded from scan)"
if ! grep -Fq "terminal-guard: cannot scan" "$work/out" ||
  ! grep -Fq "tests" "$work/out" ||
  grep -Fq "terminal-guard: ok" "$work/out"; then
  echo \
    "check-gate: FAIL: $tests_only did not report an actionable cannot-scan diagnostic mentioning tests/" \
    >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

nested_tests_only="$work/guard-nested-tests-only"
mkdir -p "$nested_tests_only/crates/scribe/src/output/tests"
printf '#[test]\nfn render() { let _ = cw_cli::Probe::detect(); }\n' \
  >"$nested_tests_only/crates/scribe/src/output/tests/render.rs"
expect fail check-terminal-guard.sh "$nested_tests_only" \
  "a root containing only nested src/.../tests/*.rs (excluded from scan)"
if ! grep -Fq "terminal-guard: cannot scan" "$work/out" ||
  grep -Fq "terminal-guard: ok" "$work/out"; then
  echo "check-gate: FAIL: $nested_tests_only did not report cannot-scan without ok" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

mkdir -p "$tests_only/crates/scribe/src"
printf 'pub fn eligible() {}\n' >"$tests_only/crates/scribe/src/lib.rs"
expect pass check-terminal-guard.sh "$tests_only" \
  "the same root passes once an eligible non-test Rust source exists"

# A deterministic grep wrapper returning 2 for each filtering kind (comment
# filter in scan(), terminal or stream allowlist filter, env allowlist filter)
# must fail nonzero rather than masking the error behind `|| true` and passing a
# tree with a violation or a clean eligible tree (STD-04 R10).
real_grep=$(command -v grep)
grep_wrap_dir="$work/grep-wrapper"
mkdir -p "$grep_wrap_dir"
cat >"$grep_wrap_dir/grep" <<EOF
#!/usr/bin/env bash
case "\${FAIL_FILTER_KIND:-}" in
  comment)
    for arg in "\$@"; do
      if [[ "\$arg" == "-vE" ]]; then
        echo "grep: simulated comment filter failure" >&2
        exit 2
      fi
    done
    ;;
  terminal-allow)
    for arg in "\$@"; do
      if [[ "\$arg" == "^crates/scribe/src/output/" ]]; then
        echo "grep: simulated terminal allowlist filter failure" >&2
        exit 2
      fi
    done
    ;;
  stream-allow)
    # check-terminal-guard.sh runs the terminal allowlist filter before the
    # stream one, both with this prefix. Call 1 passes so the run reaches
    # stream_hits; only call 2 fails.
    for arg in "\$@"; do
      if [[ "\$arg" == "^crates/scribe/src/output/" ]]; then
        calls=\$(( \$(cat "$grep_wrap_dir/allow-calls" 2>/dev/null || echo 0) + 1 ))
        echo "\$calls" >"$grep_wrap_dir/allow-calls"
        if [[ "\$calls" -eq 2 ]]; then
          echo "grep: simulated stream allowlist filter failure" >&2
          exit 2
        fi
      fi
    done
    ;;
  env-allow)
    for arg in "\$@"; do
      if [[ "\$arg" == "^crates/scribe-core/src/composition.rs:" ]]; then
        echo "grep: simulated env allowlist filter failure" >&2
        exit 2
      fi
    done
    ;;
esac
exec "$real_grep" "\$@"
EOF
chmod +x "$grep_wrap_dir/grep"

guard_env_violation=$(guard_tree guard-env-violation-filter)
printf 'pub(crate) fn f() -> &'\''static str {\n    "SCRIBE_FORMAT"\n}\n' \
  >>"$guard_env_violation/crates/scribe/src/command/entry.rs"
guard_stream_violation=$(guard_tree guard-stream-violation-filter)
printf 'pub use std::io::stderr as handle;\n' \
  >>"$guard_stream_violation/crates/scribe/src/command/entry.rs"
guard_stream_allowed=$(guard_tree guard-stream-allowed-filter)
printf 'pub use std::io::stderr as handle;\n' \
  >>"$guard_stream_allowed/crates/scribe/src/output/mod.rs"

for kind in comment terminal-allow stream-allow env-allow; do
  # guard_clean has an empty stream_raw, so the stream filter never runs on it;
  # stream-allow uses the two trees that reach stream_hits instead.
  case "$kind" in
    comment | terminal-allow) targets=("$guard_violation" "$guard_clean") ;;
    stream-allow) targets=("$guard_stream_violation" "$guard_stream_allowed") ;;
    env-allow) targets=("$guard_env_violation" "$guard_clean") ;;
  esac
  for target_tree in "${targets[@]}"; do
    printf '0\n' >"$grep_wrap_dir/allow-calls"
    FAIL_FILTER_KIND="$kind" PATH="$grep_wrap_dir:$PATH" \
      expect fail check-terminal-guard.sh "$target_tree" \
      "filter failure ($kind) on $target_tree must exit nonzero"
    if grep -Fq "terminal-guard: ok" "$work/out"; then
      echo "check-gate: FAIL: filter failure ($kind) printed terminal-guard: ok" >&2
      sed 's/^/  | /' "$work/out" >&2
      fail=1
    fi
    if ! grep -Fq "terminal-guard: scan failed" "$work/out"; then
      echo "check-gate: FAIL: filter failure ($kind) missing scan-failed diagnostic" >&2
      sed 's/^/  | /' "$work/out" >&2
      fail=1
    fi
    if [[ "$kind" == stream-allow ]] &&
      ! grep -Fq "simulated stream allowlist filter failure" "$work/out"; then
      echo \
        "check-gate: FAIL: stream-allow failure on $target_tree did not come from the stream filter" \
        >&2
      sed 's/^/  | /' "$work/out" >&2
      fail=1
    fi
  done
done

expect pass check-terminal-guard.sh "$guard_clean" \
  "ordinary filter no-match on a clean eligible tree still passes"
expect fail check-terminal-guard.sh "$guard_env_violation" \
  "an env violation with ordinary grep still fails"

# --- clippy.toml: disallowed host operations in scribe-core (STD-02 R6) ----
# Build a minimal workspace inheriting [workspace.lints] and clippy.toml so
# every host operation banned in scribe-core fails regardless of path spelling
# (qualified or imported by name), while a clean twin passes. These cases compile
# small fixture crates, so make ci-fast (through structure) needs clippy; a
# missing clippy fails here rather than skipping (STD-04 R10).
if ! command -v cargo >/dev/null 2>&1 || ! cargo clippy --version >/dev/null 2>&1; then
  echo "check-gate: FAIL: cargo clippy is required for clippy boundary cases" >&2
  exit 2
fi

clippy_lints=$(awk '
  /^\[workspace\.lints\.clippy\]$/ { on = 1 }
  on { print }
' "$REPO_ROOT/Cargo.toml")

# clippy_tree <name> [crate]: a fixture workspace holding one library crate
# (scribe-core by default) whose `config` module is read from stdin.
clippy_tree() {
  local root="$work/$1" crate="${2:-scribe-core}"
  mkdir -p "$root/crates/$crate/src"
  cp "$REPO_ROOT/clippy.toml" "$root/clippy.toml"
  cat >"$root/Cargo.toml" <<EOF
[workspace]
resolver = "3"
members = ["crates/$crate"]

[workspace.package]
version = "0.3.0"
edition = "2024"
rust-version = "1.89"

$clippy_lints
EOF
  cat >"$root/crates/$crate/Cargo.toml" <<EOF
[package]
name = "$crate"
version.workspace = true
edition.workspace = true
rust-version.workspace = true

[lints]
workspace = true
EOF
  printf '//! Fixture.\npub mod config;\n' >"$root/crates/$crate/src/lib.rs"
  cat >"$root/crates/$crate/src/config.rs"
  echo "$root"
}

expect_clippy() {
  local want="$1" root="$2" lint="$3" what="$4" got=pass
  case_count=$((case_count + 1))
  (
    cd "$root" &&
      CARGO_TARGET_DIR="$root/target" CLIPPY_CONF_DIR="$root" \
        cargo clippy --workspace --all-targets --offline -- -D warnings
  ) >"$work/out" 2>&1 || got=fail
  if [[ "$got" != "$want" ]]; then
    echo "check-gate: FAIL: clippy.toml on $what: expected $want, got $got" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  elif [[ -n "$lint" ]] && ! grep -Fq "$lint" "$work/out"; then
    echo "check-gate: FAIL: clippy.toml on $what: missing diagnostic $lint" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
}

expect_lib_clippy() {
  local want="$1" root="$2" lint="$3" what="$4" got=pass
  case_count=$((case_count + 1))
  (
    cd "$root" &&
      CARGO_TARGET_DIR="$root/target" CLIPPY_CONF_DIR="$root" \
        cargo clippy --lib --offline -- -D warnings
  ) >"$work/out" 2>&1 || got=fail
  if [[ "$got" != "$want" ]]; then
    echo "check-gate: FAIL: clippy.toml on $what: expected $want, got $got" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  elif [[ -n "$lint" ]] && ! grep -Fq "$lint" "$work/out"; then
    echo "check-gate: FAIL: clippy.toml on $what: missing diagnostic $lint" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
}

clippy_clean=$(clippy_tree clippy-clean <<'EOF'
//! Clean core config fixture.

/// Returns a constant without touching host I/O, environment or process exit.
pub fn ok() -> usize {
    1
}
EOF
)
expect_clippy pass "$clippy_clean" "" "a clean scribe-core config module"

expect_clippy fail "$(clippy_tree clippy-dirbuilder-qualified <<'EOF'
//! Core config fixture.

/// Creates a directory directly via qualified std::fs::DirBuilder.
pub fn make_dir(path: &std::path::Path) -> std::io::Result<()> {
    std::fs::DirBuilder::new().create(path)
}
EOF
)" "clippy::disallowed-types" "scribe-core calling std::fs::DirBuilder::new().create"

expect_clippy fail "$(clippy_tree clippy-dirbuilder-named <<'EOF'
//! Core config fixture.

use std::fs::DirBuilder;

/// Creates a directory directly via named DirBuilder import.
pub fn make_dir(path: &std::path::Path) -> std::io::Result<()> {
    DirBuilder::new().create(path)
}
EOF
)" "clippy::disallowed-types" "scribe-core importing std::fs::DirBuilder by name"

expect_clippy fail "$(clippy_tree clippy-dirbuilder-grouped <<'EOF'
//! Core config fixture.

use std::fs::{self, DirBuilder};

/// Creates a directory directly via grouped DirBuilder import.
pub fn make_dir(path: &std::path::Path) -> std::io::Result<()> {
    let _ = fs::DirBuilder::new();
    DirBuilder::new().create(path)
}
EOF
)" "clippy::disallowed-types" "scribe-core importing std::fs::DirBuilder in a group"

expect_clippy fail "$(clippy_tree clippy-temp-dir-qualified <<'EOF'
//! Core config fixture.

/// Discovers the host temp directory via qualified std::env::temp_dir.
pub fn tmp() -> std::path::PathBuf {
    std::env::temp_dir()
}
EOF
)" "clippy::disallowed-methods" "scribe-core calling std::env::temp_dir()"

expect_clippy fail "$(clippy_tree clippy-temp-dir-named <<'EOF'
//! Core config fixture.

use std::env::temp_dir;

/// Discovers the host temp directory via named temp_dir import.
pub fn tmp() -> std::path::PathBuf {
    temp_dir()
}
EOF
)" "clippy::disallowed-methods" "scribe-core importing std::env::temp_dir by name"

expect_clippy fail "$(clippy_tree clippy-exit-qualified <<'EOF'
//! Core config fixture.

/// Terminates the process directly via qualified std::process::exit.
pub fn bail() -> ! {
    std::process::exit(1)
}
EOF
)" "clippy::disallowed-methods" "scribe-core calling std::process::exit(1)"

expect_clippy fail "$(clippy_tree clippy-exit-named <<'EOF'
//! Core config fixture.

use std::process::exit;

/// Terminates the process directly via named exit import.
pub fn bail() -> ! {
    exit(1)
}
EOF
)" "clippy::disallowed-methods" "scribe-core importing std::process::exit by name"

expect_clippy fail "$(clippy_tree clippy-stdout-qualified <<'EOF'
//! Core config fixture.

/// Reaches stdout directly via qualified std::io::stdout.
pub fn out() -> std::io::Stdout {
    std::io::stdout()
}
EOF
)" "clippy::disallowed-methods" "scribe-core calling std::io::stdout()"

expect_clippy fail "$(clippy_tree clippy-stdout-named <<'EOF'
//! Core config fixture.

use std::io::stdout;

/// Reaches stdout directly via named stdout import.
pub fn out() -> std::io::Stdout {
    stdout()
}
EOF
)" "clippy::disallowed-methods" "scribe-core importing std::io::stdout by name"

expect_clippy fail "$(clippy_tree clippy-stderr-qualified <<'EOF'
//! Core config fixture.

/// Reaches stderr directly via qualified std::io::stderr.
pub fn err() -> std::io::Stderr {
    std::io::stderr()
}
EOF
)" "clippy::disallowed-methods" "scribe-core calling std::io::stderr()"

expect_clippy fail "$(clippy_tree clippy-stderr-named <<'EOF'
//! Core config fixture.

use std::io::stderr;

/// Reaches stderr directly via named stderr import.
pub fn err() -> std::io::Stderr {
    stderr()
}
EOF
)" "clippy::disallowed-methods" "scribe-core importing std::io::stderr by name"

expect_clippy fail "$(clippy_tree clippy-is-terminal <<'EOF'
//! Core config fixture.

use std::io::IsTerminal;

/// Probes terminal state directly via std::io::IsTerminal::is_terminal.
pub fn tty(stream: &impl IsTerminal) -> bool {
    stream.is_terminal()
}
EOF
)" "clippy::disallowed-methods" "scribe-core calling std::io::IsTerminal::is_terminal"

expect_clippy fail "$(clippy_tree clippy-print-stdout <<'EOF'
//! Core config fixture.

/// Prints to stdout directly via println!.
pub fn speak() {
    println!("hi");
}
EOF
)" "clippy::print-stdout" "scribe-core calling println!"

expect_clippy fail "$(clippy_tree clippy-print-stderr <<'EOF'
//! Core config fixture.

/// Prints to stderr directly via eprintln!.
pub fn warn() {
    eprintln!("hi");
}
EOF
)" "clippy::print-stderr" "scribe-core calling eprintln!"

# STD-02 R6: scribe-core and scribe-tools open no socket. Clippy resolves the
# type whatever its spelling, so each form below fails in both crates and the
# clean twin passes. The `stringify` macro is a local one that expands to a
# socket type: a source scan cannot tell it from the builtin, Clippy can.
socket_case() {
  local verdict="$1" crate="$2" form="$3" lint="clippy::disallowed-types"
  [[ "$verdict" == pass ]] && lint=""
  expect_clippy "$verdict" "$(clippy_tree "clippy-socket-$crate-$form" "$crate")" "$lint" \
    "$crate with a socket case: $form"
}

for socket_crate in scribe-core scribe-tools; do
  socket_case pass "$socket_crate" clean <<'EOF'
//! Config fixture.

/// Opens no socket.
pub fn ok() -> usize {
    1
}
EOF

  socket_case fail "$socket_crate" plain <<'EOF'
//! Config fixture.

use std::net::TcpStream;

/// Names a TCP stream by an imported path.
pub fn stream(_: Option<TcpStream>) {}
EOF

  socket_case fail "$socket_crate" qualified <<'EOF'
//! Config fixture.

/// Names a TCP listener by its qualified path.
pub fn listener(_: Option<std::net::TcpListener>) {}
EOF

  socket_case fail "$socket_crate" alias <<'EOF'
//! Config fixture.

use std::net::TcpStream as Connection;

/// Names a TCP stream through an alias.
pub fn stream(_: Option<Connection>) {}
EOF

  socket_case fail "$socket_crate" absolute <<'EOF'
//! Config fixture.

/// Names a TCP stream by its absolute path.
pub fn stream(_: Option<::std::net::TcpStream>) {}
EOF

  socket_case fail "$socket_crate" grouped <<'EOF'
//! Config fixture.

use std::{net::UdpSocket};

/// Names a UDP socket through a grouped import.
pub fn datagrams(_: Option<UdpSocket>) {}
EOF

  socket_case fail "$socket_crate" constructor <<'EOF'
//! Config fixture.

/// Binds a UDP socket without naming its type.
pub fn bind() -> std::io::Result<()> {
    std::net::UdpSocket::bind("127.0.0.1:0").map(|_| ())
}
EOF

  socket_case fail "$socket_crate" stringify-macro <<'EOF'
//! Config fixture.

macro_rules! stringify {
    ($name:ident) => {
        /// Names a TCP stream inside a local macro called stringify.
        pub fn $name(_: Option<::std::net::TcpStream>) {}
    };
}

stringify!(stream);
EOF
done

# Compile the actual store file adapter with the pinned kit dependencies. The
# bad twin appends a raw open to that same module; both run the real lint
# configuration, without ever executing the open. The fixture resolves offline
# from the repository lock, so fetch that locked graph first: a cold cargo cache
# (CI runs this gate before any build) cannot check out the git kit offline.
if ! cargo fetch --locked --manifest-path "$REPO_ROOT/Cargo.toml" >"$work/fetch.out" 2>&1; then
  echo "check-gate: FAIL: cannot fetch the locked kit dependencies" >&2
  sed 's/^/  | /' "$work/fetch.out" >&2
  exit 1
fi

# The host adapters' expectations are scoped to their approved operations, so
# the same disallowed paths stay banned in the rest of each adapter module.
# Each fixture compiles the production code under the real lint configuration:
# fs.rs whole, and the expectation-carrying helpers of composition.rs and
# console.rs (the rest of those modules needs their crates), preceded by any
# module-level `#![expect(...)]` or `#![allow(...)]` from the adapter so a
# future module-wide weakening still weakens the fixture. A forbidden call
# appended to the module must fail, as must a direct exit, which the
# independent `clippy::exit` lint bans in every exempt module.
adapter_clippy() {
  local name="$1" root="$work/clippy-adapter-$1"
  mkdir -p "$root/src"
  cp "$REPO_ROOT/clippy.toml" "$root/clippy.toml"
  cp "$REPO_ROOT/Cargo.lock" "$root/Cargo.lock"
  {
    printf \
      '[workspace]\nresolver = "3"\n\n[package]\nname = "adapter-%s-fixture"\nversion = "0.1.0"\nedition = "2024"\n\n[dependencies]\n' \
      "$name"
    grep -E '^cw-app = ' "$REPO_ROOT/Cargo.toml"
    printf "\n[target.'cfg(unix)'.dependencies]\n"
    printf \
      'rustix = { version = "1", default-features = false, features = ["std", "process", "fs"] }\n'
    printf '\n[lints]\nworkspace = true\n\n%s\n' "$clippy_lints"
  } >"$root/Cargo.toml"
  echo "$root"
}

# The top-level items of $1 that carry an `#[expect(` attribute.
expect_items() {
  awk '/^#\[expect\(/ { on = 1 } on { print } on && /^}/ { on = 0 }' "$1"
}

# The module-level inner attributes of $1 (`#![expect(...)]`, `#![allow(...)]`,
# or `#![cfg_attr(...)]` — including conditional `#![cfg_attr(not(test), ...)]`
# forms — single- or multi-line). The adapter fixtures inline module bodies at
# their crate root, so these must be emitted before any item for the weakening
# they express to reach the fixture.
expect_inner() {
  awk \
    '/^#![[]expect\(/ || /^#![[]allow\(/ || /^#![[]cfg_attr\(/ { on = 1 } on { print } on && /\)\]/ { on = 0 }' \
    "$1"
}

fs_clippy=$(adapter_clippy fs)
cp "$REPO_ROOT/crates/scribe-tools/src/fs.rs" "$fs_clippy/src/lib.rs"
expect_clippy pass "$fs_clippy" "" \
  "the production file-system adapter with item-scoped expectations"
fs_good=$(cat "$fs_clippy/src/lib.rs")
printf '%s\n' "$fs_good" >"$fs_clippy/src/lib.rs"
cat >>"$fs_clippy/src/lib.rs" <<'EOF'

/// A stream handle the adapter has no business taking.
pub fn leak() -> std::io::Stderr { std::io::stderr() }
EOF
expect_clippy fail "$fs_clippy" "clippy::disallowed-methods" \
  "std::io::stderr in the file-system adapter"
printf '%s\n' "$fs_good" >"$fs_clippy/src/lib.rs"
cat >>"$fs_clippy/src/lib.rs" <<'EOF'

/// A file read outside the approved operations.
pub fn raw(path: &str) -> std::io::Result<Vec<u8>> { std::fs::read(path) }
EOF
expect_clippy fail "$fs_clippy" "clippy::disallowed-methods" \
  "an unapproved std::fs::read in the file-system adapter"
printf '%s\n' "$fs_good" >"$fs_clippy/src/lib.rs"
cat >>"$fs_clippy/src/lib.rs" <<'EOF'

/// A direct exit.
pub fn bail() -> ! { std::process::exit(1) }
EOF
expect_clippy fail "$fs_clippy" "clippy::exit" "direct exit in the file-system adapter"

composition_clippy=$(adapter_clippy composition)
{
  printf '//! Composition adapter fixture.\n#![allow(dead_code)]\n'
  expect_inner "$REPO_ROOT/crates/scribe-core/src/composition.rs"
  printf 'use std::ffi::OsString;\nuse std::path::{Path, PathBuf};\n\n'
  expect_items "$REPO_ROOT/crates/scribe-core/src/composition.rs"
} >"$composition_clippy/src/lib.rs"
if ! grep -Fq 'std::env::var(' "$composition_clippy/src/lib.rs"; then
  echo "check-gate: FAIL: the composition adapter fixture holds no environment read" >&2
  fail=1
fi
expect_clippy pass "$composition_clippy" "" \
  "the production composition adapter's scoped expectations"

# The non-Unix host_name branch is not compiled on Unix CI. Extract its actual
# body, omit only the target cfg, and compile it under the repository lint
# configuration so this host-independent fixture covers the Windows path.
non_unix_host_name=$(awk '
  /^#\[cfg\(not\(unix\)\)\]$/ { seek = 1; next }
  seek && /^fn host_name\(/ { capture = 1; seek = 0 }
  seek { seek = 0 }
  capture { print }
  capture && /^}/ { exit }
' "$REPO_ROOT/crates/scribe-core/src/composition.rs")
if [[ -z "$non_unix_host_name" ]]; then
  echo "check-gate: FAIL: cannot find the non-Unix host_name implementation" >&2
  fail=1
else
  host_name_clippy=$(adapter_clippy composition-host-name)
  {
    printf '//! Non-Unix composition host-name fixture.\n#![allow(dead_code)]\n'
    expect_inner "$REPO_ROOT/crates/scribe-core/src/composition.rs"
    printf 'use std::ffi::OsString;\nuse std::path::{Path, PathBuf};\n\n'
    cat <<'EOF'
const APP: &str = "scribe";
const COMPUTERNAME: FixtureEnvVar = FixtureEnvVar;

struct FixtureEnvVar;

impl FixtureEnvVar {
    fn name_for(&self, _: &str) -> &'static str {
        "COMPUTERNAME"
    }
}

EOF
    expect_items "$REPO_ROOT/crates/scribe-core/src/composition.rs"
    printf '\n%s\n' "$non_unix_host_name"
  } >"$host_name_clippy/src/lib.rs"
  expect_clippy pass "$host_name_clippy" "" "the production non-Unix host_name implementation"
  host_name_good=$(cat "$host_name_clippy/src/lib.rs")
  host_name_bad=$(printf '%s\n' "$host_name_good" | sed \
    's/env_var(COMPUTERNAME.name_for(APP))/std::env::var(COMPUTERNAME.name_for(APP)).ok()/')
  if [[ "$host_name_good" == "$host_name_bad" ]]; then
    echo "check-gate: FAIL: cannot build the raw-read host_name twin" >&2
    fail=1
  else
    printf '%s\n' "$host_name_bad" >"$host_name_clippy/src/lib.rs"
    expect_clippy fail "$host_name_clippy" "clippy::disallowed-methods" \
      "a raw environment read in the non-Unix host_name implementation"
  fi
fi

composition_good=$(cat "$composition_clippy/src/lib.rs")
printf '%s\n' "$composition_good" >"$composition_clippy/src/lib.rs"
cat >>"$composition_clippy/src/lib.rs" <<'EOF'

/// A stream handle composition has no business taking.
pub fn leak() -> std::io::Stdout { std::io::stdout() }
EOF
expect_clippy fail "$composition_clippy" "clippy::disallowed-methods" \
  "std::io::stdout in the composition adapter"
printf '%s\n' "$composition_good" >"$composition_clippy/src/lib.rs"
cat >>"$composition_clippy/src/lib.rs" <<'EOF'

/// An unbounded channel.
pub fn queue() { let _ = std::sync::mpsc::channel::<u8>(); }
EOF
expect_clippy fail "$composition_clippy" "clippy::disallowed-methods" \
  "an unbounded channel in the composition adapter"
printf '%s\n' "$composition_good" >"$composition_clippy/src/lib.rs"
cat >>"$composition_clippy/src/lib.rs" <<'EOF'

/// A direct exit.
pub fn bail() -> ! { std::process::exit(1) }
EOF
expect_clippy fail "$composition_clippy" "clippy::exit" "direct exit in the composition adapter"

# A module-wide expectation would widen the boundary beyond the approved
# operations, so the fixture carries it: a weakened twin with a crate-level
# `#![expect(clippy::disallowed_methods)]` must fail (no disallowed call is
# left for it to fulfill once every approved operation carries its own).
weakened_src="$work/composition-weakened.rs"
{
  printf '#![expect(clippy::disallowed_methods, reason = "test")]\n'
  cat "$REPO_ROOT/crates/scribe-core/src/composition.rs"
} >"$weakened_src"
weakened_clippy=$(adapter_clippy composition-weakened)
{
  printf '//! Composition adapter fixture.\n#![allow(dead_code)]\n'
  expect_inner "$weakened_src"
  printf 'use std::ffi::OsString;\nuse std::path::{Path, PathBuf};\n\n'
  expect_items "$weakened_src"
} >"$weakened_clippy/src/lib.rs"
expect_clippy fail "$weakened_clippy" "unfulfilled" \
  "a module-wide expectation in the composition adapter"

# Conditional module-level weakening via `#![cfg_attr(...)]` must also reach
# the fixture (single- or multi-line, `allow` or `expect`): a future weakening
# written as `#![cfg_attr(not(test), allow(...))]` silences library builds
# while `#![cfg_attr(..., expect(...))]` is unfulfilled there, so the fixture
# must carry both for the boundary to hold.
cfgattr_expect_src="$work/composition-weakened-cfg-expect.rs"
{
  printf '#![cfg_attr(not(test), expect(clippy::disallowed_methods, reason = "test"))]\n'
  cat "$REPO_ROOT/crates/scribe-core/src/composition.rs"
} >"$cfgattr_expect_src"
if ! expect_inner "$cfgattr_expect_src" | grep -Fq \
  'cfg_attr(not(test), expect(clippy::disallowed_methods'; then
  echo "check-gate: FAIL: the composition fixture drops conditional module-level expect" >&2
  fail=1
fi
cfgattr_expect_clippy=$(adapter_clippy composition-weakened-cfg-expect)
{
  printf '//! Composition adapter fixture.\n#![allow(dead_code)]\n'
  expect_inner "$cfgattr_expect_src"
  printf 'use std::ffi::OsString;\nuse std::path::{Path, PathBuf};\n\n'
  expect_items "$cfgattr_expect_src"
} >"$cfgattr_expect_clippy/src/lib.rs"
expect_clippy fail "$cfgattr_expect_clippy" "unfulfilled" \
  "a conditional module-wide expectation in the composition adapter"

cfgattr_allow_src="$work/composition-weakened-cfg-allow.rs"
{
  printf '#![cfg_attr(not(test), allow(clippy::disallowed_methods))]\n'
  cat "$REPO_ROOT/crates/scribe-core/src/composition.rs"
} >"$cfgattr_allow_src"
if ! expect_inner "$cfgattr_allow_src" | grep -Fq \
  'cfg_attr(not(test), allow(clippy::disallowed_methods))'; then
  echo "check-gate: FAIL: the composition fixture drops conditional module-level allow" >&2
  fail=1
fi
# The multi-line conditional form must survive as well.
cfgattr_allow_multi_src="$work/composition-weakened-cfg-allow-multi.rs"
{
  printf '#![cfg_attr(\n  not(test),\n  allow(clippy::disallowed_methods)\n)]\n'
  cat "$REPO_ROOT/crates/scribe-core/src/composition.rs"
} >"$cfgattr_allow_multi_src"
if ! expect_inner "$cfgattr_allow_multi_src" | grep -Fq 'allow(clippy::disallowed_methods)'; then
  echo "check-gate: FAIL: the composition fixture drops multi-line conditional module-level allow" \
    >&2
  fail=1
fi
# A conditional allow weakens library builds: a leak appended to the
# allow-weakened fixture must pass `cargo clippy --lib` (silenced), while the
# same leak on the clean fixture must fail it. Together they prove the
# preserved attribute reaches the lib boundary check that `--all-targets`
# would otherwise mask via its test target.
cfgattr_allow_clippy=$(adapter_clippy composition-weakened-cfg-allow)
{
  printf '//! Composition adapter fixture.\n#![allow(dead_code)]\n'
  expect_inner "$cfgattr_allow_src"
  printf 'use std::ffi::OsString;\nuse std::path::{Path, PathBuf};\n\n'
  expect_items "$cfgattr_allow_src"
  printf \
    '\n/// A stream handle composition has no business taking.\npub fn leak() -> std::io::Stdout { std::io::stdout() }\n'
} >"$cfgattr_allow_clippy/src/lib.rs"
case_count=$((case_count + 1))
if (cd "$cfgattr_allow_clippy" && CARGO_TARGET_DIR="$cfgattr_allow_clippy/target" \
  CLIPPY_CONF_DIR="$cfgattr_allow_clippy" cargo clippy --lib --offline -- -D warnings) \
  >"$work/out" 2>&1; then
  : # weakened lib passes: the conditional allow reached the fixture, as required
else
  echo \
    "check-gate: FAIL: conditional module-level allow did not weaken the composition lib fixture" \
    >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi
cfgattr_allow_clean_clippy=$(adapter_clippy composition-weakened-cfg-allow-clean)
{
  printf '//! Composition adapter fixture.\n#![allow(dead_code)]\n'
  expect_inner "$REPO_ROOT/crates/scribe-core/src/composition.rs"
  printf 'use std::ffi::OsString;\nuse std::path::{Path, PathBuf};\n\n'
  expect_items "$REPO_ROOT/crates/scribe-core/src/composition.rs"
  printf \
    '\n/// A stream handle composition has no business taking.\npub fn leak() -> std::io::Stdout { std::io::stdout() }\n'
} >"$cfgattr_allow_clean_clippy/src/lib.rs"
expect_lib_clippy fail "$cfgattr_allow_clean_clippy" "clippy::disallowed-methods" \
  "a stream handle in the composition adapter at the lib boundary"

console_clippy=$(adapter_clippy console)
{
  printf '//! Console adapter fixture.\n#![allow(dead_code)]\n'
  expect_inner "$REPO_ROOT/crates/scribe/src/output/common/console.rs"
  printf 'use std::io;\n\n'
  expect_items "$REPO_ROOT/crates/scribe/src/output/common/console.rs"
} >"$console_clippy/src/lib.rs"
if ! grep -Fq 'io::stdout()' "$console_clippy/src/lib.rs"; then
  echo "check-gate: FAIL: the console adapter fixture holds no stream handle" >&2
  fail=1
fi
expect_clippy pass "$console_clippy" "" "the production console adapter's scoped expectations"
console_good=$(cat "$console_clippy/src/lib.rs")

# Exercise the production-only lib target as well as --all-targets: its test
# target can otherwise report a disallowed call that a not(test) allow has
# silenced for production. The weakened twin must pass with a leak, while the
# clean adapter plus the same leak must fail with the specific lint diagnostic.
console_cfgattr_allow_src="$work/console-weakened-cfg-allow.rs"
{
  printf '#![cfg_attr(not(test), allow(clippy::disallowed_methods))]\n'
  cat "$REPO_ROOT/crates/scribe/src/output/common/console.rs"
} >"$console_cfgattr_allow_src"
if ! expect_inner "$console_cfgattr_allow_src" | grep -Fq \
  'cfg_attr(not(test), allow(clippy::disallowed_methods))'; then
  echo "check-gate: FAIL: the console fixture drops conditional module-level allow" >&2
  fail=1
fi
console_weakened_lib=$(adapter_clippy console-weakened-cfg-allow)
{
  printf '//! Console adapter fixture.\n#![allow(dead_code)]\n'
  expect_inner "$console_cfgattr_allow_src"
  printf 'use std::io;\n\n'
  expect_items "$console_cfgattr_allow_src"
  printf \
    '\n/// An unbounded channel.\npub fn queue() { let _ = std::sync::mpsc::channel::<u8>(); }\n'
} >"$console_weakened_lib/src/lib.rs"
expect_lib_clippy pass "$console_weakened_lib" "" \
  "an unbounded channel under the console adapter's conditional lib allow"

printf '%s\n' "$console_good" >"$console_clippy/src/lib.rs"
cat >>"$console_clippy/src/lib.rs" <<'EOF'

/// An unbounded channel, unrelated to the stream boundary.
pub fn queue() { let _ = std::sync::mpsc::channel::<u8>(); }
EOF
expect_clippy fail "$console_clippy" "clippy::disallowed-methods" \
  "an unbounded channel in the console module"
expect_lib_clippy fail "$console_clippy" "clippy::disallowed-methods" \
  "an unbounded channel at the console adapter lib boundary"
printf '%s\n' "$console_good" >"$console_clippy/src/lib.rs"
cat >>"$console_clippy/src/lib.rs" <<'EOF'

/// An environment read, unrelated to the stream boundary.
pub fn home() -> Option<String> { std::env::var("HOME").ok() }
EOF
expect_clippy fail "$console_clippy" "clippy::disallowed-methods" \
  "an environment read in the console module"
printf '%s\n' "$console_good" >"$console_clippy/src/lib.rs"
cat >>"$console_clippy/src/lib.rs" <<'EOF'

/// A direct exit.
pub fn bail() -> ! { std::process::exit(1) }
EOF
expect_clippy fail "$console_clippy" "clippy::exit" "direct exit in the console module"

store_clippy="$work/clippy-store-files"
mkdir -p "$store_clippy/src/driver"
cp "$REPO_ROOT/clippy.toml" "$store_clippy/clippy.toml"
cp "$REPO_ROOT/crates/scribe-store/src/driver/file.rs" "$store_clippy/src/driver/file.rs"
{
  printf \
    '[workspace]\nresolver = "3"\n\n[package]\nname = "store-files-fixture"\nversion = "0.1.0"\nedition = "2024"\n\n[dependencies]\n'
  grep -E '^(cw-(fs|sqlite)|tempfile) = ' "$REPO_ROOT/Cargo.toml"
  printf "\n[target.'cfg(unix)'.dependencies]\n"
  printf \
    'rustix = { version = "1", default-features = false, features = ["std", "process", "fs"] }\n'
  printf '\n[lints]\nworkspace = true\n\n%s\n' "$clippy_lints"
} >"$store_clippy/Cargo.toml"
cp "$REPO_ROOT/Cargo.lock" "$store_clippy/Cargo.lock"
cat >"$store_clippy/src/lib.rs" <<'EOF'
//! Store file adapter fixture.
#![allow(dead_code)]
mod error {
    use std::path::{Path, PathBuf};
    pub enum Error {
        Symlink { path: PathBuf },
        ForeignOwner { path: PathBuf, owner: u32, uid: u32 },
        Permissions { path: PathBuf, mode: u32, fix: &'static str },
        Other,
    }
    pub type Result<T> = std::result::Result<T, Error>;
    impl Error {
        pub fn io(_: &str, _: &Path, _: std::io::Error) -> Self { Self::Other }
    }
    impl From<cw_fs::Error> for Error {
        fn from(_: cw_fs::Error) -> Self { Self::Other }
    }
}
mod driver { mod file; }
EOF
expect_clippy pass "$store_clippy" "" \
  "the production file adapter with scoped filesystem expectations"
cat >>"$store_clippy/src/driver/file.rs" <<'EOF'

fn forbidden_exit() -> ! { std::process::exit(1) }
EOF
expect_clippy fail "$store_clippy" "clippy::exit" "direct exit in the production file adapter"
# Restore the adapter before testing the separate SQLite boundary.
cp "$REPO_ROOT/crates/scribe-store/src/driver/file.rs" "$store_clippy/src/driver/file.rs"
cat >>"$store_clippy/src/driver/file.rs" <<'EOF'

fn forbidden_open(
    path: &std::path::Path,
) -> cw_sqlite::rusqlite::Result<cw_sqlite::rusqlite::Connection> {
    cw_sqlite::rusqlite::Connection::open(path)
}
EOF
expect_clippy fail "$store_clippy" "clippy::disallowed-methods" \
  "a raw SQLite open through the cw-sqlite re-export in the file adapter"
if ! grep -Fq "open scribe.db through cw-sqlite" "$work/out"; then
  echo "check-gate: FAIL: missing raw SQLite open diagnostic" >&2
  fail=1
fi

# --- check-footprint-companion.sh: the companions map matches the tree ---
fp_clean="$work/fp-clean"
mkdir -p "$fp_clean/docs"
printf -- '- path: `ARCHITECTURE.md`\n- make-target: `goldens`\n' \
  >"$fp_clean/docs/footprint-companions.md"
printf 'map\n' >"$fp_clean/ARCHITECTURE.md"
printf 'goldens:\n\ttrue\n' >"$fp_clean/Makefile"
expect pass check-footprint-companion.sh "$fp_clean" "a companions map whose entry all exist"

fp_double_colon="$work/fp-double-colon"
mkdir -p "$fp_double_colon/docs"
printf -- '- make-target: `goldens`\n' >"$fp_double_colon/docs/footprint-companions.md"
printf 'goldens::\n\ttrue\n' >"$fp_double_colon/Makefile"
expect pass check-footprint-companion.sh "$fp_double_colon" \
  "a companions map whose target has a genuine double-colon rule"

fp_missing="$work/fp-missing"
mkdir -p "$fp_missing/docs"
printf -- '- path: `ARCHITECTURE.md`\n- make-target: `goldens`\n' \
  >"$fp_missing/docs/footprint-companions.md"
printf 'goldens:\n\ttrue\n' >"$fp_missing/Makefile"
expect fail check-footprint-companion.sh "$fp_missing" \
  "a companions map naming a path that does not exist"
if ! grep -Fq 'names `ARCHITECTURE.md`, which does not exist' "$work/out"; then
  echo "check-gate: FAIL: footprint fixture lacks its missing-path diagnostic" >&2
  fail=1
fi

fp_target="$work/fp-target"
mkdir -p "$fp_target/docs"
printf -- '- path: `ARCHITECTURE.md`\n- make-target: `nosuch`\n' \
  >"$fp_target/docs/footprint-companions.md"
printf 'map\n' >"$fp_target/ARCHITECTURE.md"
printf 'goldens:\n\ttrue\n' >"$fp_target/Makefile"
expect fail check-footprint-companion.sh "$fp_target" \
  "a companions map naming a target the Makefile does not define"
if ! grep -Fq 'names make target `nosuch`, which is not a Makefile target' "$work/out"; then
  echo "check-gate: FAIL: footprint fixture lacks its unknown-target diagnostic" >&2
  fail=1
fi

fp_target_assign="${work}/fp-target-assign"
mkdir -p "$fp_target_assign/docs"
printf -- '- make-target: `LOCKED`\n' >"$fp_target_assign/docs/footprint-companions.md"
printf 'LOCKED:=--locked\n' >"$fp_target_assign/Makefile"
expect fail check-footprint-companion.sh "$fp_target_assign" \
  "a companions map naming a target that appears only as a := variable assignment"
if ! grep -Fq 'names make target `LOCKED`, which is not a Makefile target' "$work/out"; then
  echo "check-gate: FAIL: := assignment fixture lacks its unknown-target diagnostic" >&2
  fail=1
fi

fp_target_double_colon_assign="${work}/fp-target-double-colon-assign"
mkdir -p "$fp_target_double_colon_assign/docs"
printf -- '- make-target: `LOCKED`\n' >"$fp_target_double_colon_assign/docs/footprint-companions.md"
printf 'LOCKED::=--locked\n' >"$fp_target_double_colon_assign/Makefile"
expect fail check-footprint-companion.sh "$fp_target_double_colon_assign" \
  "a companions map naming a target that appears only as a ::= variable assignment"
if ! grep -Fq 'names make target `LOCKED`, which is not a Makefile target' "$work/out"; then
  echo "check-gate: FAIL: ::= assignment fixture lacks its unknown-target diagnostic" >&2
  fail=1
fi

fp_target_immediate_assign="${work}/fp-target-immediate-assign"
mkdir -p "$fp_target_immediate_assign/docs"
printf -- '- make-target: `LOCKED`\n' >"$fp_target_immediate_assign/docs/footprint-companions.md"
printf 'LOCKED:::=--locked\n' >"$fp_target_immediate_assign/Makefile"
expect fail check-footprint-companion.sh "$fp_target_immediate_assign" \
  "a companions map naming a target that appears only as a :::= variable assignment"
if ! grep -Fq 'names make target `LOCKED`, which is not a Makefile target' "$work/out"; then
  echo "check-gate: FAIL: :::= assignment fixture lacks its unknown-target diagnostic" >&2
  fail=1
fi

fp_target_specific_assign="${work}/fp-target-specific-assign"
mkdir -p "$fp_target_specific_assign/docs"
printf -- '- make-target: `LOCKED`\n' >"$fp_target_specific_assign/docs/footprint-companions.md"
printf 'LOCKED: VALUE = --locked\n' >"$fp_target_specific_assign/Makefile"
expect fail check-footprint-companion.sh "$fp_target_specific_assign" \
  "a companions map naming a target that appears only in a target-specific assignment"
if ! grep -Fq 'names make target `LOCKED`, which is not a Makefile target' "$work/out"; then
  echo "check-gate: FAIL: target-specific assignment fixture lacks its unknown-target diagnostic" \
    >&2
  fail=1
fi

fp_target_regex="${work}/fp-target-regex"
mkdir -p "$fp_target_regex/docs"
printf -- '- make-target: `g.ldens`\n' >"$fp_target_regex/docs/footprint-companions.md"
printf 'goldens:\n\ttrue\n' >"$fp_target_regex/Makefile"
expect fail check-footprint-companion.sh "$fp_target_regex" \
  "a companions map whose regex metacharacter target name does not match goldens"
if ! grep -Fq 'names make target `g.ldens`, which is not a Makefile target' "$work/out"; then
  echo "check-gate: FAIL: literal target fixture lacks its unknown-target diagnostic" >&2
  fail=1
fi

fp_target_comment_cont="${work}/fp-target-comment-cont"
mkdir -p "$fp_target_comment_cont/docs"
printf -- '- make-target: `ghost`\n' >"$fp_target_comment_cont/docs/footprint-companions.md"
printf '# disabled \\\nghost:\n\ttrue\n' >"$fp_target_comment_cont/Makefile"
expect fail check-footprint-companion.sh "$fp_target_comment_cont" \
  "a companions map naming a target that appears only on a comment continuation"
if ! grep -Fq 'names make target `ghost`, which is not a Makefile target' "$work/out"; then
  echo "check-gate: FAIL: comment continuation fixture lacks its unknown-target diagnostic" >&2
  fail=1
fi

fp_target_header_space="${work}/fp-target-header-space"
mkdir -p "$fp_target_header_space/docs"
printf -- '- make-target: `ghost`\n' >"$fp_target_header_space/docs/footprint-companions.md"
printf 'ghost :\n\t@true\n' >"$fp_target_header_space/Makefile"
expect pass check-footprint-companion.sh "$fp_target_header_space" \
  "a companions map whose target has whitespace before the rule colon"

fp_target_header_space_assign="${work}/fp-target-header-space-assign"
mkdir -p "$fp_target_header_space_assign/docs"
printf -- '- make-target: `LOCKED`\n' >"$fp_target_header_space_assign/docs/footprint-companions.md"
printf 'LOCKED :=--locked\n' >"$fp_target_header_space_assign/Makefile"
expect fail check-footprint-companion.sh "$fp_target_header_space_assign" \
  "a companions map naming a target that appears only as a spaced := assignment"

# A line inside a define/endef variable body is the variable's value, not a
# rule, so it never satisfies the map. Each body below leaves ghost without a
# rule, which GNU Make reports as "No rule to make target 'ghost'" (ORB-29451).
n_define=0
for body in \
  $'define VARIABLE\n  ghost :\nendef\n' \
  $'define VARIABLE\nghost :\nendef\n' \
  $'override define VARIABLE\n  ghost :\nendef\n' \
  $'export define VARIABLE\n  ghost :\nendef\n' \
  $'define OUTER\ndefine INNER\nendef\n  ghost :\nendef\n' \
  $'define VARIABLE\n\tendef\n  ghost :\nendef\n'; do
  n_define=$((n_define + 1))
  fp_define="$work/fp-define-body-$n_define"
  mkdir -p "$fp_define/docs"
  printf -- '- make-target: `ghost`\n' >"$fp_define/docs/footprint-companions.md"
  printf '%s' "$body" >"$fp_define/Makefile"
  expect fail check-footprint-companion.sh "$fp_define" \
    "a companions map naming a target that appears only in a define body ($n_define)"
  if ! grep -Fq 'names make target `ghost`, which is not a Makefile target' "$work/out"; then
    echo "check-gate: FAIL: define body fixture ($n_define) lacks its unknown-target diagnostic" >&2
    fail=1
  fi
done

fp_target_indented_rule="${work}/fp-target-indented-rule"
mkdir -p "$fp_target_indented_rule/docs"
printf -- '- make-target: `ghost`\n' >"$fp_target_indented_rule/docs/footprint-companions.md"
printf '  ghost :\n\t@true\n' >"$fp_target_indented_rule/Makefile"
expect pass check-footprint-companion.sh "$fp_target_indented_rule" \
  "a companions map whose target is an indented real rule"

fp_target_after_define="${work}/fp-target-after-define"
mkdir -p "$fp_target_after_define/docs"
printf -- '- make-target: `ghost`\n' >"$fp_target_after_define/docs/footprint-companions.md"
printf 'define VARIABLE\n  other :\nendef # done\n  ghost :\n\t@true\n' \
  >"$fp_target_after_define/Makefile"
expect pass check-footprint-companion.sh "$fp_target_after_define" \
  "a companions map whose target is a real rule after a define closed with a comment"

# A CRLF Makefile reads as its LF twin does (ORB-29452): GNU Make joins a
# backslash-CRLF continuation, so a comment or recipe that continues onto a
# target name does not define it, and a CRLF endef closes its define body.
fp_crlf_comment="$work/fp-crlf-comment"
mkdir -p "$fp_crlf_comment/docs"
printf -- '- make-target: `ghost`\n' >"$fp_crlf_comment/docs/footprint-companions.md"
printf '# disabled \\\r\nghost:\r\n\ttrue\r\n' >"$fp_crlf_comment/Makefile"
expect fail check-footprint-companion.sh "$fp_crlf_comment" \
  "a companions map naming a target that appears only on a CRLF comment continuation"
if ! grep -Fq 'names make target `ghost`, which is not a Makefile target' "$work/out"; then
  echo "check-gate: FAIL: CRLF comment continuation fixture lacks its unknown-target diagnostic" >&2
  fail=1
fi

fp_crlf_recipe="$work/fp-crlf-recipe"
mkdir -p "$fp_crlf_recipe/docs"
printf -- '- make-target: `ghost`\n' >"$fp_crlf_recipe/docs/footprint-companions.md"
printf 'goldens:\r\n\t@echo hi \\\r\nghost:\r\n\ttrue\r\n' >"$fp_crlf_recipe/Makefile"
expect fail check-footprint-companion.sh "$fp_crlf_recipe" \
  "a companions map naming a target that appears only on a CRLF recipe continuation"
if ! grep -Fq 'names make target `ghost`, which is not a Makefile target' "$work/out"; then
  echo "check-gate: FAIL: CRLF recipe continuation fixture lacks its unknown-target diagnostic" >&2
  fail=1
fi

fp_crlf_define_body="$work/fp-crlf-define-body"
mkdir -p "$fp_crlf_define_body/docs"
printf -- '- make-target: `ghost`\n' >"$fp_crlf_define_body/docs/footprint-companions.md"
printf 'define VARIABLE\r\n  ghost :\r\nendef\r\n' >"$fp_crlf_define_body/Makefile"
expect fail check-footprint-companion.sh "$fp_crlf_define_body" \
  "a companions map naming a target that appears only in a CRLF define body"
if ! grep -Fq 'names make target `ghost`, which is not a Makefile target' "$work/out"; then
  echo "check-gate: FAIL: CRLF define body fixture lacks its unknown-target diagnostic" >&2
  fail=1
fi

fp_crlf_define_after="$work/fp-crlf-define-after"
mkdir -p "$fp_crlf_define_after/docs"
printf -- '- make-target: `ghost`\n' >"$fp_crlf_define_after/docs/footprint-companions.md"
printf 'define VARIABLE\r\n  other :\r\nendef\r\n  ghost :\r\n\t@true\r\n' \
  >"$fp_crlf_define_after/Makefile"
expect pass check-footprint-companion.sh "$fp_crlf_define_after" \
  "a companions map whose target is a real CRLF rule after a CRLF define"

fp_crlf_target="$work/fp-crlf-target"
mkdir -p "$fp_crlf_target/docs"
printf -- '- make-target: `ghost`\n' >"$fp_crlf_target/docs/footprint-companions.md"
printf 'ghost:\r\n\t@true\r\n' >"$fp_crlf_target/Makefile"
expect pass check-footprint-companion.sh "$fp_crlf_target" \
  "a companions map whose target is a genuine CRLF rule"

fp_crlf_continued_comment="$work/fp-crlf-continued-comment"
mkdir -p "$fp_crlf_continued_comment/docs"
printf -- '- make-target: `ghost`\n' >"$fp_crlf_continued_comment/docs/footprint-companions.md"
printf '# disabled \\\r\n  more\r\nghost:\r\n\t@true\r\n' >"$fp_crlf_continued_comment/Makefile"
expect pass check-footprint-companion.sh "$fp_crlf_continued_comment" \
  "a companions map whose target is a real CRLF rule after a continued comment ends"

fp_relative_parent="$work/fp-relative-parent"
fp_relative="$fp_relative_parent/review=tree"
mkdir -p "$fp_relative/docs"
printf -- '- make-target: `goldens`\n' >"$fp_relative/docs/footprint-companions.md"
printf 'goldens:\n\ttrue\n' >"$fp_relative/Makefile"
if ! (cd "$fp_relative_parent" &&
  "$GATES/check-footprint-companion.sh" review=tree </dev/null) \
  >"$work/out" 2>&1; then
  echo "check-gate: FAIL: check-footprint-companion.sh rejected a relative root containing '='" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

# --- generate-feature-board.py: the entry template parses once scaffolded (STD-06 R5, R6) ---
# The board generator skips _-prefixed folders, so no gate reads the template
# itself. Scaffold a feature from it the way CONVENTIONS.md tells authors to,
# with the stage set, and render the board: the generator raises on any key it
# requires that the template lacks, before it writes anything.
board_template="$REPO_ROOT/docs/design/_templates/1_overview.md"

# board_scaffold <tree> <template>: the generator plus one feature folder built from <template>
# The scaffold also takes the first feature id, DS-01 (STD-06 R18), as CONVENTIONS.md asks.
board_scaffold() {
  mkdir -p "$1/scripts" "$1/docs/design/feature-x"
  cp "$GATES/generate-feature-board.py" "$GATES/generated_document.py" "$1/scripts/"
  sed -e 's/^stage: .*/stage: idea/' -e 's/^id: .*/id: DS-01/' "$2" \
    >"$1/docs/design/feature-x/1_overview.md"
}

# board_project <tree> <folder> <id>: a project folder with its entry doc and a vision (STD-06 R18)
board_project() {
  mkdir -p "$1/docs/design/$2"
  printf 'codebase: fixture\n' >"$1/about.md"
  sed -e 's/^stage: .*/stage: building/' -e "s/^id: .*/id: $3/" "$board_template" \
    >"$1/docs/design/$2/1_overview.md"
  touch "$1/docs/design/$2/3_vision.md"
}

# expect_board <pass|fail> <tree> <what>: render the board in <tree>
expect_board() {
  case_count=$((case_count + 1))
  local got=pass
  python3 "$2/scripts/generate-feature-board.py" >"$work/out" 2>&1 || got=fail
  if [[ "$got" != "$1" ]]; then
    echo "check-gate: FAIL: generate-feature-board.py on $3: expected $1, got $got" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
}

# expect_board_check <pass|fail> <tree> <what>: check, without rewriting, the board in <tree>
expect_board_check() {
  case_count=$((case_count + 1))
  local got=pass
  python3 "$2/scripts/generate-feature-board.py" --check >"$work/out" 2>&1 || got=fail
  if [[ "$got" != "$1" ]]; then
    echo "check-gate: FAIL: generate-feature-board.py --check on $3: expected $1, got $got" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
}

board_clean="$work/board-clean"
board_scaffold "$board_clean" "$board_template"
expect_board pass "$board_clean" "a feature scaffolded from the entry template"

# Run the real entry point with a fixed calendar date for this invocation.
generate_on_date() { # generate_on_date <date> <script> [arguments...]
  python3 - "$@" <<'PY'
from datetime import date
from pathlib import Path
import runpy
import sys

day, script, *arguments = sys.argv[1:]
sys.path.insert(0, str(Path(script).resolve().parent))
import generated_document


class FixtureDate(date):
    @classmethod
    def today(cls):
        return date.fromisoformat(day)


generated_document.date = FixtureDate
sys.argv = [script, *arguments]
runpy.run_path(script, run_name="__main__")
PY
}

# Exercise date handling through both generator entry points across midnight.
check_generated_dates() { # check_generated_dates <output> <script> [root]
  local output="$1" script="$2"
  local creation_day=2026-12-19 change_day=2026-12-20 unchanged_day=2026-12-21
  shift 2
  rm -f "$output"
  case_count=$((case_count + 1))
  if ! generate_on_date "$creation_day" "$script" "$@" >"$work/out" 2>&1; then
    echo "check-gate: FAIL: $script could not generate a new document" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
    return
  fi
  if ! grep -Fxq "created_date: $creation_day" "$output" ||
    ! grep -Fxq "updated_date: $creation_day" "$output"; then
    echo "check-gate: FAIL: $script did not date a new document" >&2
    fail=1
  fi
  printf '\nchanged\n' >>"$output"
  generate_on_date "$change_day" "$script" "$@" >"$work/out" 2>&1 || fail=1
  if ! grep -Fxq "created_date: $creation_day" "$output" ||
    ! grep -Fxq "updated_date: $change_day" "$output"; then
    echo "check-gate: FAIL: $script did not refresh the changed body's date" >&2
    fail=1
  fi
  generate_on_date "$unchanged_day" "$script" "$@" >"$work/out" 2>&1 || fail=1
  if ! grep -Fxq "created_date: $creation_day" "$output" ||
    ! grep -Fxq "updated_date: $change_day" "$output"; then
    echo "check-gate: FAIL: $script changed dates for an unchanged body" >&2
    fail=1
  fi
}

check_generated_dates "$work/docs-index-clean/docs/INDEX.md" \
  "$GATES/generate-docs-index.py" "$work/docs-index-clean"
check_generated_dates "$board_clean/docs/design/FEATURES.md" \
  "$board_clean/scripts/generate-feature-board.py"

board_no_next="$work/board-no-next"
sed '/^next:/d' "$board_template" >"$work/template-no-next.md"
board_scaffold "$board_no_next" "$work/template-no-next.md"
expect_board fail "$board_no_next" "an entry template without a next line"
if ! grep -Fq "missing next" "$work/out"; then
  echo "check-gate: FAIL: board fixture lacks its missing-next diagnostic" >&2
  fail=1
fi

# STD-06 R2, R5: 1_overview.md is the entry, and a retired 1_scope.md is refused, never rendered.
board_four="$work/board-four"
board_scaffold "$board_four" "$board_template"
touch "$board_four/docs/design/feature-x/2_design.md" \
  "$board_four/docs/design/feature-x/3_vision.md" \
  "$board_four/docs/design/feature-x/4_decisions.md"
expect_board pass "$board_four" "a feature with all four permitted numbered docs"

board_scope_only="$work/board-scope-only"
board_scaffold "$board_scope_only" "$board_template"
mv "$board_scope_only/docs/design/feature-x/1_overview.md" \
  "$board_scope_only/docs/design/feature-x/1_scope.md"
expect_board fail "$board_scope_only" "a feature whose only entry is a retired 1_scope.md"
if ! grep -Fq "feature-x/1_scope.md" "$work/out"; then
  echo "check-gate: FAIL: board fixture lacks its 1_scope.md diagnostic" >&2
  fail=1
fi

board_scope_beside="$work/board-scope-beside"
board_scaffold "$board_scope_beside" "$board_template"
cp "$board_scope_beside/docs/design/feature-x/1_overview.md" \
  "$board_scope_beside/docs/design/feature-x/1_scope.md"
expect_board fail "$board_scope_beside" "a stray 1_scope.md beside a 1_overview.md"
if ! grep -Fq "feature-x/1_scope.md" "$work/out"; then
  echo "check-gate: FAIL: board fixture lacks its stray 1_scope.md diagnostic" >&2
  fail=1
fi

board_no_overview="$work/board-no-overview"
board_scaffold "$board_no_overview" "$board_template"
mv "$board_no_overview/docs/design/feature-x/1_overview.md" \
  "$board_no_overview/docs/design/feature-x/2_design.md"
expect_board fail "$board_no_overview" "a feature with no 1_overview.md"
if ! grep -Fq "missing 1_overview.md" "$work/out"; then
  echo "check-gate: FAIL: board fixture lacks its missing-overview diagnostic" >&2
  fail=1
fi

# STD-06 R18: every entry doc carries a permanent id, DS-nn, unique across the designs.
board_no_id="$work/board-no-id"
board_scaffold "$board_no_id" "$board_template"
# sed -i takes a backup suffix on BSD (macOS) and GNU alike; the backup is removed,
# because the generator refuses any numbered file in a feature folder it does not permit.
sed -i.bak '/^id:/d' "$board_no_id/docs/design/feature-x/1_overview.md"
rm "$board_no_id/docs/design/feature-x/1_overview.md.bak"
expect_board fail "$board_no_id" "an entry doc with no id"
if ! grep -Fq "missing id" "$work/out"; then
  echo "check-gate: FAIL: board fixture lacks its missing-id diagnostic" >&2
  fail=1
fi

board_bad_id="$work/board-bad-id"
board_scaffold "$board_bad_id" "$board_template"
sed -i.bak 's/^id: .*/id: DS-1/' "$board_bad_id/docs/design/feature-x/1_overview.md"
rm "$board_bad_id/docs/design/feature-x/1_overview.md.bak"
expect_board fail "$board_bad_id" "an entry doc with a malformed id"
if ! grep -Fq "malformed id 'DS-1'" "$work/out"; then
  echo "check-gate: FAIL: board fixture lacks its malformed-id diagnostic" >&2
  fail=1
fi

board_dup_id="$work/board-dup-id"
board_scaffold "$board_dup_id" "$board_template"
mkdir -p "$board_dup_id/docs/design/feature-y"
cp "$board_dup_id/docs/design/feature-x/1_overview.md" "$board_dup_id/docs/design/feature-y/"
expect_board fail "$board_dup_id" "two features with the same id"
if ! grep -Fq "duplicate id DS-01" "$work/out"; then
  echo "check-gate: FAIL: board fixture lacks its duplicate-id diagnostic" >&2
  fail=1
fi

board_ds00_feature="$work/board-ds00-feature"
board_scaffold "$board_ds00_feature" "$board_template"
sed -i.bak 's/^id: .*/id: DS-00/' "$board_ds00_feature/docs/design/feature-x/1_overview.md"
rm "$board_ds00_feature/docs/design/feature-x/1_overview.md.bak"
expect_board fail "$board_ds00_feature" "a feature that carries the project id DS-00"
if ! grep -Fq "belongs to the project folder" "$work/out"; then
  echo "check-gate: FAIL: board fixture lacks its project-id diagnostic" >&2
  fail=1
fi

# The id is canonical (STD-06 R18): no zero padding beyond two digits, so DS-001 cannot
# stand in for DS-01 and slip past the duplicate check.
board_ds000_feature="$work/board-ds000-feature"
board_scaffold "$board_ds000_feature" "$board_template"
sed -i.bak 's/^id: .*/id: DS-000/' "$board_ds000_feature/docs/design/feature-x/1_overview.md"
rm "$board_ds000_feature/docs/design/feature-x/1_overview.md.bak"
expect_board fail "$board_ds000_feature" "an entry doc with the id DS-000"
if ! grep -Fq "malformed id 'DS-000'" "$work/out"; then
  echo "check-gate: FAIL: board fixture lacks its DS-000 diagnostic" >&2
  fail=1
fi

board_ds001_feature="$work/board-ds001-feature"
board_scaffold "$board_ds001_feature" "$board_template"
sed -i.bak 's/^id: .*/id: DS-001/' "$board_ds001_feature/docs/design/feature-x/1_overview.md"
rm "$board_ds001_feature/docs/design/feature-x/1_overview.md.bak"
expect_board fail "$board_ds001_feature" "an entry doc with the zero-padded id DS-001"
if ! grep -Fq "malformed id 'DS-001'" "$work/out"; then
  echo "check-gate: FAIL: board fixture lacks its zero-padded-id diagnostic" >&2
  fail=1
fi

board_dup_padded="$work/board-dup-padded"
board_scaffold "$board_dup_padded" "$board_template"
mkdir -p "$board_dup_padded/docs/design/feature-y"
cp "$board_dup_padded/docs/design/feature-x/1_overview.md" \
  "$board_dup_padded/docs/design/feature-y/"
sed -i.bak 's/^id: .*/id: DS-001/' "$board_dup_padded/docs/design/feature-y/1_overview.md"
rm "$board_dup_padded/docs/design/feature-y/1_overview.md.bak"
expect_board fail "$board_dup_padded" "DS-001 beside DS-01, a duplicate in zero-padded form"
if ! grep -Fq "malformed id 'DS-001'" "$work/out"; then
  echo "check-gate: FAIL: board fixture lacks the zero-padded duplicate diagnostic" >&2
  fail=1
fi

# The check compares the whole board, frontmatter included: a stale summary fails it, and
# regenerating an unchanged board leaves it byte-identical (dates kept).
board_summary="$work/board-summary"
board_scaffold "$board_summary" "$board_template"
python3 "$board_summary/scripts/generate-feature-board.py" >"$work/out" 2>&1 || {
  echo "check-gate: FAIL: the board fixture did not generate" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
}
cp "$board_summary/docs/design/FEATURES.md" "$work/board-summary-before.md"
python3 "$board_summary/scripts/generate-feature-board.py" >"$work/out" 2>&1
if ! cmp -s "$work/board-summary-before.md" "$board_summary/docs/design/FEATURES.md"; then
  echo "check-gate: FAIL: regenerating an unchanged board rewrote it" >&2
  fail=1
fi
expect_board_check pass "$board_summary" "a board generated from the current entry docs"
stale_summary="summary: Every feature under docs/design/ by stage and by id,"
stale_summary+=" with its owner and next step."
sed -i.bak "s|^summary: .*|$stale_summary|" "$board_summary/docs/design/FEATURES.md"
rm "$board_summary/docs/design/FEATURES.md.bak"
expect_board_check fail "$board_summary" "a board whose frontmatter summary went stale"
if ! grep -Fq "is stale" "$work/out"; then
  echo "check-gate: FAIL: board fixture lacks its stale-board diagnostic" >&2
  fail=1
fi

# STD-06 R18: the project folder is 0-<repository>, carries DS-00 and holds 3_vision.md.
board_project_ok="$work/board-project-ok"
board_scaffold "$board_project_ok" "$board_template"
board_project "$board_project_ok" 0-fixture DS-00
expect_board pass "$board_project_ok" "a project folder for the repository, with DS-00 and a vision"
by_id="$(sed -n '/^## By id/,$p' "$board_project_ok/docs/design/FEATURES.md" |
  grep '^| DS-' | cut -d'|' -f2 | tr -d ' ')"
if [[ "$by_id" != $'DS-00\nDS-01' ]]; then
  echo "check-gate: FAIL: board fixture's by-id view is not in id order: $by_id" >&2
  fail=1
fi

board_project_no_vision="$work/board-project-no-vision"
board_scaffold "$board_project_no_vision" "$board_template"
board_project "$board_project_no_vision" 0-fixture DS-00
rm "$board_project_no_vision/docs/design/0-fixture/3_vision.md"
expect_board fail "$board_project_no_vision" "a project folder without its 3_vision.md"
if ! grep -Fq "missing 3_vision.md" "$work/out"; then
  echo "check-gate: FAIL: board fixture lacks its missing-vision diagnostic" >&2
  fail=1
fi

board_project_misnamed="$work/board-project-misnamed"
board_scaffold "$board_project_misnamed" "$board_template"
board_project "$board_project_misnamed" 0-other DS-00
expect_board fail "$board_project_misnamed" "a project folder not named for the repository"
if ! grep -Fq "misnamed project folder" "$work/out"; then
  echo "check-gate: FAIL: board fixture lacks its misnamed-folder diagnostic" >&2
  fail=1
fi

board_project_id="$work/board-project-id"
board_scaffold "$board_project_id" "$board_template"
board_project "$board_project_id" 0-fixture DS-01
expect_board fail "$board_project_id" "a project folder that does not carry DS-00"
if ! grep -Fq "must carry DS-00" "$work/out"; then
  echo "check-gate: FAIL: board fixture lacks its project-folder-id diagnostic" >&2
  fail=1
fi

# --- sync-skill.py --check: provider-enumerating documents -------------
# The provider list is read from PROVIDERS in sync-skill.py, so a fixture that
# adds a fourth provider there is held to the same documents.
# Split on whitespace, newline included.
provider_docs="README.md docs/README.md docs/guide/README.md
docs/design/0-scribe/references/glossary.md docs/design/0-scribe/2_design.md"

provider_tree() { # provider_tree <name>: mirrors and documents naming all three providers
  local tree_dir="$work/$1" mirror doc
  mkdir -p "$tree_dir/scripts" "$tree_dir/skills/scribe"
  cp "$GATES/sync-skill.py" "$tree_dir/scripts/sync-skill.py"
  printf 'skill\n' >"$tree_dir/skills/scribe/SKILL.md"
  for mirror in claude-code codex antigravity; do
    mkdir -p "$tree_dir/plugin/$mirror/skills/scribe"
    cp "$tree_dir/skills/scribe/SKILL.md" "$tree_dir/plugin/$mirror/skills/scribe/SKILL.md"
  done
  for doc in $provider_docs; do
    mkdir -p "$tree_dir/$(dirname "$doc")"
    printf 'Claude Code, Codex and Antigravity\n' >"$tree_dir/$doc"
  done
}

sync_skills_check() { # sync_skills_check <pass|fail> <tree> <what>
  case_count=$((case_count + 1))
  local got=pass
  python3 "$2/scripts/sync-skill.py" --check >"$work/out" 2>&1 || got=fail
  if [[ "$got" != "$1" ]]; then
    echo "check-gate: FAIL: sync-skill.py --check on $3: expected $1, got $got" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
}
provider_tree provider-ok
sync_skills_check pass "$work/provider-ok" "documents naming every mirrored provider"

provider_tree provider-readme
printf 'Claude Code and Codex\n' >"$work/provider-readme/README.md"
sync_skills_check fail "$work/provider-readme" "a README.md without Antigravity"
if ! grep -Fq "README.md: Antigravity" "$work/out"; then
  echo "check-gate: FAIL: sync-skill.py lacks its README.md Antigravity diagnostic" >&2
  fail=1
fi

for doc in $provider_docs; do
  tree_name="provider-missing-$(printf '%s' "$doc" | tr '/.' '--')"
  provider_tree "$tree_name"
  printf 'Claude Code and Codex\n' >"$work/$tree_name/$doc"
  sync_skills_check fail "$work/$tree_name" "$doc without Antigravity"
done

provider_four="provider-four"
provider_tree "$provider_four"
sed -i.bak 's/^PROVIDERS = .*/PROVIDERS = ("claude-code", "codex", "antigravity", "gemini-cli")/' \
  "$work/$provider_four/scripts/sync-skill.py"
mkdir -p "$work/$provider_four/plugin/gemini-cli/skills/scribe"
cp "$work/$provider_four/skills/scribe/SKILL.md" \
  "$work/$provider_four/plugin/gemini-cli/skills/scribe/SKILL.md"
sync_skills_check fail "$work/$provider_four" "a fourth provider tuple entry no document names"
if ! grep -Fq "Gemini Cli" "$work/out"; then
  echo "check-gate: FAIL: sync-skill.py did not name the fourth provider" >&2
  fail=1
fi
for doc in $provider_docs; do
  printf 'Claude Code, Codex, Antigravity and Gemini Cli\n' >"$work/$provider_four/$doc"
done
sync_skills_check pass "$work/$provider_four" "a fourth provider every document names"

# --- check-script-style.py: STD-12 R2, R4, R5 on Python and shell --------
# script_tree <name>: a fixture root holding a clean Python and shell script, a
# shebang-only launcher, and lines the width check exempts: a string literal,
# a shell word of quoted parts, a URL comment and the vendored docs/standards/.
script_tree() {
  local root="$work/$1"
  mkdir -p "$root/scripts" "$root/bin" "$root/docs/standards"
  cat >"$root/scripts/clean.py" <<'EOF'
"""A clean fixture."""

import os

MESSAGE = (
EOF
  printf '    "%s"\n)\n' "$(r13_fill 110)" >>"$root/scripts/clean.py"
  cat >>"$root/scripts/clean.py" <<'EOF'


def walk(path):
    for _ in os.listdir(path):
        pass
    return [name for name in os.listdir(path)]


class Holder:
    def first(self):
        return 1

    def second(self):
        return 2
EOF
  cat >"$root/scripts/clean.sh" <<'EOF'
#!/usr/bin/env bash
count=0
for name in a b; do
  count=$((count + 1))
done

helper() {
  local value=$1
  echo "$value"
}

# Quoted text and a heredoc's body are not bindings: x=1
echo 'for f in a b; do :; done'
cat <<'TEXT'
x=1
TEXT
EOF
  printf "echo \\\\\n  '%s'\\\\''%s'\n" "$(r13_fill 60)" "$(r13_fill 60)" >>"$root/scripts/clean.sh"
  printf '# see https://example.com/%s\n' "$(r13_fill 110)" >>"$root/scripts/clean.sh"
  printf '#!/bin/sh\nexec "$@"\n' >"$root/bin/launcher"
  printf 'x = "%s" + y\n' "$(r13_fill 110)" >"$root/docs/standards/vendored.py"
  echo "$root"
}

# script_style <pass|fail> <root> <what> [diagnostic]: the gate's verdict and,
# when given, the diagnostic it must print.
script_style() {
  expect "$1" check-script-style.py "$2" "$3"
  local expected
  for expected in "${@:4}"; do
    if ! grep -Fq -- "$expected" "$work/out"; then
      echo "check-gate: FAIL: check-script-style.py on $3 lacks: $expected" >&2
      sed 's/^/  | /' "$work/out" >&2
      fail=1
    fi
  done
}
script_style pass "$(script_tree script-clean)" "clean scripts with exempt long lines"

root=$(script_tree script-py-letter)
printf '\n\nfor i in range(3):\n    pass\n' >>"$root/scripts/clean.py"
script_style fail "$root" "a one-letter Python loop variable" \
  "scripts/clean.py:24: script-style: STD-12 R2 names a binding for what it holds, not one letter"
root=$(script_tree script-py-lambda)
printf '\n\nKEY = sorted([], key=lambda p: p)\n' >>"$root/scripts/clean.py"
script_style fail "$root" "a one-letter lambda parameter" "not one letter: \`p\`"
root=$(script_tree script-py-import-alias)
printf '\n\nimport math as x\n' >>"$root/scripts/clean.py"
script_style fail "$root" "a one-letter import alias" \
  "scripts/clean.py:24: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`x\`"
root=$(script_tree script-py-import-alias-clean)
printf '\n\nimport math as helper\n' >>"$root/scripts/clean.py"
script_style pass "$root" "a descriptive import alias"
root=$(script_tree script-py-match-rest)
printf '\n\nmatch {}:\n    case {**x}:\n        pass\n' >>"$root/scripts/clean.py"
script_style fail "$root" "a one-letter mapping-rest capture" \
  "scripts/clean.py:25: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`x\`"
root=$(script_tree script-py-match-rest-clean)
printf '\n\nmatch {}:\n    case {**rest}:\n        pass\n' >>"$root/scripts/clean.py"
script_style pass "$root" "a descriptive mapping-rest capture"
for binding in \
  'for f in a b; do :; done' \
  'local n=1' \
  'x=1' \
  'read -r l <"$0"' \
  'export d=1' \
  'read -r first x last <<< "1 2 3"' \
  'read -r x first last <<< "1 2 3"' \
  'read -r -a x <<< "1 2"'; do
  root=$(script_tree "script-sh-letter-$case_count")
  printf '%s\n' "$binding" >>"$root/scripts/clean.sh"
  script_style fail "$root" "a one-letter shell binding: $binding" \
    "scripts/clean.sh:20: script-style: STD-12 R2"
done
root=$(script_tree script-sh-for-line-end)
cat >>"$root/scripts/clean.sh" <<'EOF'
for x in \
  one two; do :; done
EOF
bash -n "$root/scripts/clean.sh"
script_style fail "$root" "a one-letter loop variable before a continued word list" \
  "scripts/clean.sh:20: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`x\`"

root=$(script_tree script-sh-for-continued-in)
cat >>"$root/scripts/clean.sh" <<'EOF'
for x \
  in one two; do :; done
EOF
bash -n "$root/scripts/clean.sh"
script_style fail "$root" "a one-letter loop variable continued before in" \
  "scripts/clean.sh:20: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`x\`"

root=$(script_tree script-sh-for-continued-var)
cat >>"$root/scripts/clean.sh" <<'EOF'
for \
  x \
  in one two; do :; done
EOF
bash -n "$root/scripts/clean.sh"
script_style fail "$root" "a continued one-letter loop variable before in" \
  "scripts/clean.sh:21: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`x\`"
root=$(script_tree script-sh-indented-assign)
printf '\nindented_assign() {\n  x=1\n}\n' >>"$root/scripts/clean.sh"
script_style fail "$root" "an indented standalone shell assignment" \
  "scripts/clean.sh:22: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`x\`"
root=$(script_tree script-sh-indented-local)
printf '\nindented_local() {\n  local whole=1 x=2\n}\n' >>"$root/scripts/clean.sh"
script_style fail "$root" "an indented multi-name local binding" \
  "scripts/clean.sh:22: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`x\`"
root=$(script_tree script-sh-continued-clean)
cat >>"$root/scripts/clean.sh" <<'EOF'
case "${1:-x=1}" in
  x=* | y=*) echo ok ;;
  (other) echo other ;;
esac
printf "%s\n" \
  x=1
items=(
  x=1
  "another ) value"
)
EOF
script_style pass "$root" "case patterns, continued arguments and array elements"

root=$(script_tree script-sh-case-body)
cat >>"$root/scripts/clean.sh" <<'EOF'
case "${1:-x=1}" in
  x=* | y=*) y=1 ;;
esac
EOF
script_style fail "$root" "a binding in a case arm body" \
  "scripts/clean.sh:21: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`y\`"

root=$(script_tree script-sh-test-case-operand)
cat >>"$root/scripts/clean.sh" <<'EOF'
[[ -n "$value" && case == "$value" ]]
whole=1
x=1
y=2
EOF
script_style fail "$root" "assignments after a test command with a case operand" \
  "scripts/clean.sh:22: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`x\`" \
  "scripts/clean.sh:23: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`y\`"

root=$(script_tree script-sh-test-case-pattern)
cat >>"$root/scripts/clean.sh" <<'EOF'
[[ -n "$value" && case == "$value" ]]
case "$value" in
  x=* | y=*) whole=1 ;;
esac
EOF
script_style pass "$root" "case patterns after a test command with a case operand"

root=$(script_tree script-sh-case-extglob-clean)
cat >>"$root/scripts/clean.sh" <<'EOF'
case word in
  @(*|other)x=1) : ;;
  (@(a|+(b|c))x=1|!(esac|other)y=2) : ;;
  ?(x=1|y=2)) : ;;
esac
echo @(*|other) x=1
EOF
bash -O extglob -n "$root/scripts/clean.sh"
script_style pass "$root" "extended glob case patterns and arguments"

root=$(script_tree script-sh-case-extglob-body)
cat >>"$root/scripts/clean.sh" <<'EOF'
case word in
  @(*|other)x=1) y=2 ;;
esac
EOF
bash -O extglob -n "$root/scripts/clean.sh"
script_style fail "$root" "a binding after an extended glob case pattern delimiter" \
  "scripts/clean.sh:21: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`y\`"
if grep -Fq "not one letter: \`x\`" "$work/out"; then
  echo "check-gate: FAIL: extglob case pattern suffix \`x\` was falsely reported" >&2
  sed 's/^/  | /' "$work/out" >&2
  fail=1
fi

root=$(script_tree script-sh-case-extglob-body-next-line)
cat >>"$root/scripts/clean.sh" <<'EOF'
case word in
  (@(a|+(b|c))x=1|!(esac|other)y=2)
    z=3
    ;;
esac
EOF
bash -O extglob -n "$root/scripts/clean.sh"
script_style fail "$root" "a binding on the body line after a nested extended glob case pattern" \
  "scripts/clean.sh:22: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`z\`"

for time_option in -p --; do
  root=$(script_tree "script-sh-time-negated-subshell-${time_option//-/d}")
  cat >>"$root/scripts/clean.sh" <<SH
time $time_option !(x=1)
SH
  if [[ "$time_option" == -- ]]; then
    # Keep the exact spelling in the checker fixture. macOS CI Bash rejects
    # negated pipelines after `time --`, so syntax-check the same subshell
    # body with the portable `time -p` option.
    printf '%s\n' 'time -p ! (x=1)' >"$work/time-negated-subshell-syntax.sh"
    bash -n "$work/time-negated-subshell-syntax.sh"
  else
    bash -n "$root/scripts/clean.sh"
  fi
  script_style fail "$root" "a binding in a negated subshell after time $time_option" \
    "scripts/clean.sh:20: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`x\`"
done

root=$(script_tree script-sh-time-negated-python-heredoc)
cat >>"$root/scripts/clean.sh" <<'SH'
time -p !(python3 - <<'PY'
x = 1
PY
)
SH
bash -n "$root/scripts/clean.sh"
script_style fail "$root" "embedded Python in a negated subshell after time -p" \
  "scripts/clean.sh:21: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`x\`"

root=$(script_tree script-sh-time-negated-plain-heredoc)
cat >>"$root/scripts/clean.sh" <<'SH'
time -p !(cat <<'EOF'
)
x=1
it's ok
EOF
)
SH
bash -n "$root/scripts/clean.sh"
script_style pass "$root" "a plain heredoc in a negated subshell after time -p"

root=$(script_tree script-sh-time-negated-plain-heredoc-quote)
cat >>"$root/scripts/clean.sh" <<'SH'
time -- !(cat <<'EOF'
it's ok
EOF
)
y=2
SH
cat >"$work/time-negated-heredoc-syntax.sh" <<'SH'
time -p ! (cat <<'EOF'
it's ok
EOF
)
y=2
SH
bash -n "$work/time-negated-heredoc-syntax.sh"
script_style fail "$root" "a binding after a plain heredoc in a negated subshell after time --" \
  "scripts/clean.sh:24: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`y\`"

root=$(script_tree script-sh-continued-local)
cat >>"$root/scripts/clean.sh" <<'EOF'

probe() {
  local \
    x
}
EOF
bash -n "$root/scripts/clean.sh"
script_style fail "$root" "a continued local operand" \
  "scripts/clean.sh:23: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`x\`"

root=$(script_tree script-sh-adjoining-local)
cat >>"$root/scripts/clean.sh" <<'EOF'

probe_adjoining() {
  local\
    x
}
EOF
bash -n "$root/scripts/clean.sh"
script_style fail "$root" "an adjoining backslash-continued local operand" \
  "scripts/clean.sh:23: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`x\`"

root=$(script_tree script-sh-continued-joined-clean)
cat >>"$root/scripts/clean.sh" <<'EOF'

probe_joined() {
  local x\
y=1
  local >\
    x
}
EOF
bash -n "$root/scripts/clean.sh"
script_style pass "$root" "continued two-letter identifier and continued redirection target"

root=$(script_tree script-sh-continued-read)
cat >>"$root/scripts/clean.sh" <<'EOF'
read -r \
  x <<< "1"
EOF
script_style fail "$root" "a continued read operand" \
  "scripts/clean.sh:21: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`x\`"

root=$(script_tree script-sh-continued-prefix)
cat >>"$root/scripts/clean.sh" <<'EOF'
if \
  x=1; then :; fi
EOF
script_style fail "$root" "an assignment after a continued prefix" \
  "scripts/clean.sh:21: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`x\`"

root=$(script_tree script-sh-array-after)
cat >>"$root/scripts/clean.sh" <<'EOF'
items=(
  x=1
)
x=1
EOF
script_style fail "$root" "an assignment after a multiline array" \
  "scripts/clean.sh:23: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`x\`"

root=$(script_tree script-sh-array-clean-sub)
cat >>"$root/scripts/clean.sh" <<'EOF'
items=(
  x=1
  $(descriptive=1; printf '%s' value)
  <(descriptive=2; printf '%s' value)
)
EOF
script_style pass "$root" "literal x=1 and descriptive substitutions in a multiline array"

root=$(script_tree script-sh-array-cmdsub)
cat >>"$root/scripts/clean.sh" <<'EOF'
items=(
  x=1
  $(x=1; printf '%s' value)
)
EOF
script_style fail "$root" "a one-letter binding inside a multiline array command substitution" \
  "scripts/clean.sh:22: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`x\`"

root=$(script_tree script-sh-array-cmdsub-multiline)
cat >>"$root/scripts/clean.sh" <<'EOF'
items=(
  x=1
  $(
    descriptive=1
    y=2
  )
)
EOF
script_style fail "$root" "a multiline binding inside a multiline array command substitution" \
  "scripts/clean.sh:24: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`y\`"

root=$(script_tree script-sh-array-procsub-in)
cat >>"$root/scripts/clean.sh" <<'EOF'
items=(
  x=1
  <(x=1)
)
EOF
script_style fail "$root" "a one-letter binding inside a multiline array <(...) element" \
  "scripts/clean.sh:22: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`x\`"

root=$(script_tree script-sh-array-procsub-out)
cat >>"$root/scripts/clean.sh" <<'EOF'
items=(
  x=1
  >(x=1)
)
EOF
script_style fail "$root" "a one-letter binding inside a multiline array >(...) element" \
  "scripts/clean.sh:22: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`x\`"

root=$(script_tree script-sh-array-append-cmdsub)
cat >>"$root/scripts/clean.sh" <<'EOF'
items+=(
  x=1
  $(x=1)
)
EOF
script_style fail "$root" "a one-letter binding inside an appended array command substitution" \
  "scripts/clean.sh:22: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`x\`"
root=$(script_tree script-sh-amper-read)
printf '\nread -r &>/dev/null x <<< "hello"\n' >>"$root/scripts/clean.sh"
script_style fail "$root" "a one-letter read operand after &>" \
  "scripts/clean.sh:21: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`x\`"
root=$(script_tree script-sh-amper-read-append)
printf '\nread -r &>>/dev/null x <<< "hello"\n' >>"$root/scripts/clean.sh"
script_style fail "$root" "a one-letter read operand after &>>" \
  "scripts/clean.sh:21: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`x\`"
root=$(script_tree script-sh-amper-local)
printf '\nprobe_amper() {\n  local &>/dev/null x\n}\n' >>"$root/scripts/clean.sh"
script_style fail "$root" "a one-letter local operand after &>" \
  "scripts/clean.sh:22: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`x\`"
root=$(script_tree script-sh-procsub-local)
printf '\nprobe_procsub() {\n  local whole=<(echo hi) x\n}\n' >>"$root/scripts/clean.sh"
script_style fail "$root" "a one-letter local operand after a <(...) value" \
  "scripts/clean.sh:22: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`x\`"
root=$(script_tree script-sh-procsub-inner)
printf '%s\n' 'cat <(x=1)' >>"$root/scripts/clean.sh"
script_style fail "$root" "a one-letter binding inside a <(...) argument" \
  "scripts/clean.sh:20: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`x\`"
root=$(script_tree script-sh-procsub-inner-out)
printf '%s\n' 'echo hi > >(x=1)' >>"$root/scripts/clean.sh"
script_style fail "$root" "a one-letter binding inside a >(...) redirection target" \
  "scripts/clean.sh:20: script-style: STD-12 R2 names a binding for what it holds, not one letter: \`x\`"
root=$(script_tree script-sh-amper-clean)
printf '%s\n' 'printf "%s\n" &>/dev/null x=1' >>"$root/scripts/clean.sh"
script_style pass "$root" "a non-binding argument after &>"
root=$(script_tree script-sh-amper-append-clean)
printf '%s\n' 'printf "%s\n" &>>/dev/null x=1' >>"$root/scripts/clean.sh"
script_style pass "$root" "a non-binding argument after &>>"
root=$(script_tree script-sh-procsub-clean)
printf '%s\n' 'printf "%s %s\n" <(echo hi) x=1' >>"$root/scripts/clean.sh"
script_style pass "$root" "a non-binding argument after a <(...) argument"
root=$(script_tree script-sh-procsub-out-clean)
printf '%s\n' 'printf "%s %s\n" >(echo hi) x=1' >>"$root/scripts/clean.sh"
script_style pass "$root" "a non-binding argument after a >(...) argument"
root=$(script_tree script-sh-multi-clean)
cat >>"$root/scripts/clean.sh" <<'EOF'

clean_multi() {
  local whole=1 second=2
  local hyphen=a-b && echo x
  whole=3
  read -r first middle last <<< "1 2 3"
  read -r -d a delim_rest <<< "1a2"
  echo "  x=1" '  local whole=1 x=2' "read -r first x last <<< \"1 2 3\""
}
EOF
script_style pass "$root" \
  "indented descriptive bindings, multi-name local/read and quoted bindings"
root=$(script_tree script-embedded-py)
printf "python3 - <<'PY'\nfor k in []:\n    pass\nPY\n" >>"$root/scripts/clean.sh"
script_style fail "$root" "a one-letter binding in an embedded <<'PY' heredoc" \
  "scripts/clean.sh:21: script-style: STD-12 R2"

root=$(script_tree script-heredoc-indented-delimiter)
cat >>"$root/scripts/clean.sh" <<'EOF'
python3 - <<'PY'
if False:
    PY
PY
printf python3 <<'PAYLOAD'
payload with spaces
PAYLOAD
EOF
if ! bash "$root/scripts/clean.sh" >"$work/out" 2>&1; then
  echo "check-gate: FAIL: valid heredoc fixture did not execute" >&2
  fail=1
fi
script_style pass "$root" "indented delimiter text and python3 as an argument"

root=$(script_tree script-heredoc-indented-violation)
cat >>"$root/scripts/clean.sh" <<'EOF'
python3 - 0<<'PY'
if True:
    PY
    x = 1
PY
EOF
script_style fail "$root" "a binding after indented delimiter text" \
  "scripts/clean.sh:23: script-style: STD-12 R2"

root=$(script_tree script-heredoc-tabs)
printf "python3 - <<-'PY'\n\tif True:\n\t    value = 1\n\tPY\n" >>"$root/scripts/clean.sh"
script_style pass "$root" "tab-stripped Python heredoc"

root=$(script_tree script-heredoc-tabs-violation)
printf "python3 - <<-'PY'\n\tif True:\n\t    x = 1\n\tPY\n" >>"$root/scripts/clean.sh"
script_style fail "$root" "a Python binding violation after tab stripping" \
  "scripts/clean.sh:22: script-style: STD-12 R2"

root=$(script_tree script-heredoc-command-separators)
cat >>"$root/scripts/clean.sh" <<'EOF'
printf python3; cat <<'TEXT'
not valid Python
TEXT
cat <<'FIRST'; python3 - <<'SECOND'
not valid Python
FIRST
value = 1
SECOND
python3 - 3<<'DATA' <<'SOURCE'
not valid Python
DATA
value = 1
SOURCE
EOF
script_style pass "$root" "heredocs belong to their own commands"

root=$(script_tree script-heredoc-substitution-clean)
cat >>"$root/scripts/clean.sh" <<'END_FIXTURE'
value=$(cat <<'TEXT'
it's fine
x=1
TEXT
)
echo "hello
world" && cat <<'TEXT'
x=1
TEXT
END_FIXTURE
script_style pass "$root" "non-Python substitution and multiline quote heredocs"

root=$(script_tree script-heredoc-substitution-later-binding)
cat >>"$root/scripts/clean.sh" <<'END_FIXTURE'
value=$(cat <<'TEXT'
it's fine
TEXT
)
x=1
END_FIXTURE
script_style fail "$root" "binding after a substitution heredoc" \
  'scripts/clean.sh:24: script-style: STD-12 R2'

root=$(script_tree script-heredoc-quote-later-binding)
cat >>"$root/scripts/clean.sh" <<'END_FIXTURE'
echo "hello
world" && cat <<'TEXT'
it's fine
TEXT
x=1
END_FIXTURE
script_style fail "$root" "binding after a multiline quote heredoc" \
  'scripts/clean.sh:24: script-style: STD-12 R2'

root=$(script_tree script-heredoc-quote-python)
cat >>"$root/scripts/clean.sh" <<'END_FIXTURE'
echo "hello
world" && python3 - <<'PY'
x = 1
PY
END_FIXTURE
script_style fail "$root" "Python after a closing multiline quote" \
  'scripts/clean.sh:22: script-style: STD-12 R2'

bash_syntax_clean() { # bash_syntax_clean <script> <what>
  case_count=$((case_count + 1))
  if ! bash -n "$1" >"$work/out" 2>&1 || [[ -s "$work/out" ]]; then
    echo "check-gate: FAIL: bash -n warned or failed on $2" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
}

root=$(script_tree script-heredoc-quote-python-argument)
cat >>"$root/scripts/clean.sh" <<'END_FIXTURE'
printf '%s\n' 'first
second' python3 <<'TEXT'
ordinary text that is not Python
TEXT
END_FIXTURE
bash_syntax_clean "$root/scripts/clean.sh" "python3 as an argument after a multiline quote"
script_style pass "$root" "python3 as an argument on the line closing a multiline quote"

root=$(script_tree script-heredoc-quote-python-argument-then-command)
cat >>"$root/scripts/clean.sh" <<'END_FIXTURE'
printf '%s\n' 'first
second' python3 && python3 - <<'PY'
x = 1
PY
END_FIXTURE
script_style fail "$root" "a Python command after an argument python3 on a closing quote line" \
  'scripts/clean.sh:22: script-style: STD-12 R2'

root=$(script_tree script-heredoc-nested-clean)
cat >>"$root/scripts/clean.sh" <<'END_FIXTURE'

INNER() {
  :
}

result=$(cat <<'OUTER' <(python3 - <<'INNER'
print("inner body")
INNER
)
plain outer body
OUTER
)
printf '%s\n' "$result"
INNER
END_FIXTURE
bash_syntax_clean "$root/scripts/clean.sh" "nested inner and outer heredocs (clean)"
case_count=$((case_count + 1))
if ! bash "$root/scripts/clean.sh" >"$work/out" 2>"$work/err" ||
  [[ -s "$work/err" ]] ||
  ! grep -Fqx 'inner body' "$work/out"; then
  echo "check-gate: FAIL: nested heredoc clean fixture did not run cleanly" >&2
  sed 's/^/  | /' "$work/out" >&2
  sed 's/^/  | /' "$work/err" >&2
  fail=1
fi
script_style pass "$root" "nested inner and outer heredocs with clean Python"

root=$(script_tree script-heredoc-nested-violation)
cat >>"$root/scripts/clean.sh" <<'END_FIXTURE'

INNER() {
  :
}

result=$(cat <<'OUTER' <(python3 - <<'INNER'
x = 1
INNER
)
plain outer body
OUTER
)
printf '%s\n' "$result"
INNER
END_FIXTURE
bash_syntax_clean "$root/scripts/clean.sh" "nested inner and outer heredocs (R2 violation)"
script_style fail "$root" "nested inner Python binding before outer heredoc" \
  'scripts/clean.sh:26: script-style: STD-12 R2'

root=$(script_tree script-heredoc-nested-subsequent-shell)
cat >>"$root/scripts/clean.sh" <<'END_FIXTURE'
result=$(cat <<'OUTER' <(python3 - <<'INNER'
print("inner body")
INNER
)
plain outer body
OUTER
)
y=1
END_FIXTURE
bash_syntax_clean "$root/scripts/clean.sh" "nested heredocs with subsequent shell binding"
script_style fail "$root" "subsequent shell binding after nested heredocs" \
  'scripts/clean.sh:27: script-style: STD-12 R2'

root=$(script_tree script-heredoc-nested-multi)
cat >>"$root/scripts/clean.sh" <<'END_FIXTURE'
cat <<'OUTER' <(python3 - <<'FIRST'
print("first")
FIRST
) <(python3 - <<'SECOND'
k = 2
SECOND
)
plain outer body
OUTER
END_FIXTURE
bash_syntax_clean "$root/scripts/clean.sh" \
  "multiple nested process substitutions before outer heredoc"
script_style fail "$root" "second nested process substitution Python binding" \
  'scripts/clean.sh:24: script-style: STD-12 R2'

root=$(script_tree script-heredoc-nested-redir-target-clean)
cat >>"$root/scripts/clean.sh" <<'END_FIXTURE'
result=$(cat <<'OUTER' >$(cat <<'VALUE'
generated descriptive value
VALUE
)
plain outer body
OUTER
)
END_FIXTURE
bash_syntax_clean "$root/scripts/clean.sh" \
  "a nested heredoc in a command-substitution redirection target (clean)"
script_style pass "$root" "nested redirection-target heredoc with descriptive values"

root=$(script_tree script-heredoc-nested-redir-target-violation)
cat >>"$root/scripts/clean.sh" <<'END_FIXTURE'
result=$(cat <<'OUTER' >$(python3 <<'PY'
x = 1
PY
)
plain outer body
OUTER
)
END_FIXTURE
bash_syntax_clean "$root/scripts/clean.sh" \
  "a nested Python heredoc in a command-substitution redirection target"
script_style fail "$root" "Python binding in a command-substitution redirection target" \
  'scripts/clean.sh:21: script-style: STD-12 R2'

root=$(script_tree script-heredoc-nested-redir-target-spaced-reversed)
cat >>"$root/scripts/clean.sh" <<'END_FIXTURE'
result=$(cat > $(python3 <<'PY'
x = 1
PY
) <<'OUTER'
plain outer body
OUTER
)
END_FIXTURE
bash_syntax_clean "$root/scripts/clean.sh" \
  "a spaced redirection target before the outer heredoc"
script_style fail "$root" "Python binding in a spaced reversed redirection target" \
  'scripts/clean.sh:21: script-style: STD-12 R2'

root=$(script_tree script-heredoc-nested-redir-target-resumes)
cat >>"$root/scripts/clean.sh" <<'END_FIXTURE'
result=$(cat <<'OUTER' >$(cat <<'VALUE'
generated descriptive value
VALUE
)
plain outer body
OUTER
)
python3 - <<'PY'
x = 1
PY
END_FIXTURE
bash_syntax_clean "$root/scripts/clean.sh" \
  "scanning after a command-substitution redirection-target heredoc"
script_style fail "$root" "Python binding after the outer redirection-target heredoc" \
  'scripts/clean.sh:28: script-style: STD-12 R2'

root=$(script_tree script-heredoc-command-substitution)
cat >>"$root/scripts/clean.sh" <<'END_FIXTURE'
value=$(python3 - <<'PY'
x = 1
PY
)
END_FIXTURE
script_style fail "$root" "Python in a command substitution" \
  'scripts/clean.sh:21: script-style: STD-12 R2'

root=$(script_tree script-heredoc-input-substitution)
cat >>"$root/scripts/clean.sh" <<'END_FIXTURE'
while IFS= read -r line; do :; done < <(python3 -IB - <<'PY' 3<<<"$metadata"
x = 1
PY
)
END_FIXTURE
script_style fail "$root" "Python in an input process substitution" \
  'scripts/clean.sh:21: script-style: STD-12 R2'

root=$(script_tree script-heredoc-output-substitution)
cat >>"$root/scripts/clean.sh" <<'END_FIXTURE'
cat > >(python3 - <<'PY'
x = 1
PY
)
END_FIXTURE
script_style fail "$root" "Python in an output process substitution" \
  'scripts/clean.sh:21: script-style: STD-12 R2'

root=$(script_tree script-heredoc-substitution-r4)
cat >>"$root/scripts/clean.sh" <<'END_FIXTURE'
value=$(python3 - <<'PY'
def first():
    pass
def second():
    pass
PY
)
END_FIXTURE
script_style fail "$root" "Python spacing in a substitution" \
  'scripts/clean.sh:23: script-style: STD-12 R4'

root=$(script_tree script-heredoc-substitution-r5)
printf "value=\$(python3 - <<'PY'\n" >>"$root/scripts/clean.sh"
printf 'descriptive = "%s" + "suffix"\n' "$(r13_fill 100)" >>"$root/scripts/clean.sh"
printf 'PY\n)\n' >>"$root/scripts/clean.sh"
script_style fail "$root" "Python width in a substitution" \
  'scripts/clean.sh:21: script-style: STD-12 R5'

root=$(script_tree script-py-blank)
printf 'def third():\n    return 3\n' >>"$root/scripts/clean.py"
printf 'def fourth():\n    return 4\n' >>"$root/scripts/clean.py"
script_style fail "$root" "Python functions without blank lines between them" "STD-12 R4"
root=$(script_tree script-py-import)
printf 'import os\nVALUE = 1\n' >"$root/scripts/imports.py"
script_style fail "$root" "no blank line after the import block" \
  "scripts/imports.py:2: script-style: STD-12 R4"
root=$(script_tree script-sh-blank)
printf 'done_now=1\nlater() {\n  :\n}\n' >>"$root/scripts/clean.sh"
script_style fail "$root" "a shell function without a blank line before it" \
  "scripts/clean.sh:21: script-style: STD-12 R4 needs a blank line before this function"
root=$(script_tree script-sh-blank-comment)
printf '\n# later: a comment block above the function is part of it.\nlater() {\n  :\n}\n' \
  >>"$root/scripts/clean.sh"
script_style pass "$root" "a blank line before a shell function's comment block"
root=$(script_tree script-sh-blank-brace-comment)
printf 'long_name=1\nhelper() { # report\n  :\n}\n' >>"$root/scripts/clean.sh"
script_style fail "$root" "a shell function with a comment after its brace, no blank line" \
  "scripts/clean.sh:21: script-style: STD-12 R4 needs a blank line before this function"
root=$(script_tree script-sh-blank-brace-comment-ok)
printf 'long_name=1\n\nhelper() { # report\n  :\n}\n' >>"$root/scripts/clean.sh"
script_style pass "$root" "a blank line before a shell function with a comment after its brace"
root=$(script_tree script-sh-blank-keyword)
printf 'long_name=1\nfunction helper {\n  :\n}\n' >>"$root/scripts/clean.sh"
script_style fail "$root" "a function keyword declaration with no blank line before it" \
  "scripts/clean.sh:21: script-style: STD-12 R4 needs a blank line before this function"
root=$(script_tree script-sh-blank-keyword-ok)
printf 'long_name=1\n\nfunction helper {\n  :\n}\n' >>"$root/scripts/clean.sh"
script_style pass "$root" "a blank line before a function keyword declaration"
root=$(script_tree script-sh-blank-continuation-ok)
printf "\nprintf '%%s\\n' \\\nfunction helper # argument words\n" >>"$root/scripts/clean.sh"
bash -n "$root/scripts/clean.sh"
script_style pass "$root" "definition-shaped words on a continued command line"
root=$(script_tree script-sh-blank-continuation-definition)
printf "\nprintf '%%s\\n' \\\nfunction helper # argument words\n" >>"$root/scripts/clean.sh"
printf 'long_name=1\nfunction helper {\n  :\n}\n' >>"$root/scripts/clean.sh"
script_style fail "$root" "a real function definition after a continued command line" \
  "scripts/clean.sh:24: script-style: STD-12 R4 needs a blank line before this function"
root=$(script_tree script-sh-blank-continuation-separator)
printf 'long_name=1\n:; \\\nfunction helper {\n  :\n}\n' >>"$root/scripts/clean.sh"
bash -n "$root/scripts/clean.sh"
script_style fail "$root" "a function declaration after a continued command separator" \
  "scripts/clean.sh:22: script-style: STD-12 R4 needs a blank line before this function"
root=$(script_tree script-sh-blank-continuation-alone)
printf 'long_name=1\n\\\nhelper() {\n  :\n}\n' >>"$root/scripts/clean.sh"
bash -n "$root/scripts/clean.sh"
script_style fail "$root" "a function declaration after a standalone continuation" \
  "scripts/clean.sh:22: script-style: STD-12 R4 needs a blank line before this function"
root=$(script_tree script-sh-blank-continuation-escaped-semicolon)
cat >>"$root/scripts/clean.sh" <<'EOF'

printf '%s\n' \; \
function helper # argument words
EOF
bash -n "$root/scripts/clean.sh"
script_style pass "$root" "an escaped semicolon argument before continued function-shaped words"
root=$(script_tree script-sh-blank-continuation-escaped-amp)
cat >>"$root/scripts/clean.sh" <<'EOF'

printf '%s\n' \& \
function helper # argument words
EOF
bash -n "$root/scripts/clean.sh"
script_style pass "$root" "an escaped ampersand argument before continued function-shaped words"
root=$(script_tree script-sh-blank-continuation-escaped-pipe)
cat >>"$root/scripts/clean.sh" <<'EOF'

printf '%s\n' \| \
function helper # argument words
EOF
bash -n "$root/scripts/clean.sh"
script_style pass "$root" "an escaped pipe argument before continued function-shaped words"
root=$(script_tree script-sh-blank-continuation-redir-noclobber)
cat >>"$root/scripts/clean.sh" <<'EOF'

echo hi >| \
function helper
EOF
bash -n "$root/scripts/clean.sh"
script_style pass "$root" "a noclobber redirection before continued function-shaped words"
root=$(script_tree script-sh-blank-continuation-redir-stderr)
cat >>"$root/scripts/clean.sh" <<'EOF'

echo hi >& \
function helper
EOF
bash -n "$root/scripts/clean.sh"
script_style pass "$root" "a descriptor redirection before continued function-shaped words"
root=$(script_tree script-sh-blank-continuation-even-backslash)
cat >>"$root/scripts/clean.sh" <<'EOF'
long_name=1
echo hi \\; \
function helper {
  :
}
EOF
bash -n "$root/scripts/clean.sh"
script_style fail "$root" "a function declaration after an even-backslash separator" \
  "scripts/clean.sh:" "STD-12 R4 needs a blank line before this function"
root=$(script_tree script-sh-blank-subshell)
printf 'whole=1\nhelper() (\n  :\n)\n' >>"$root/scripts/clean.sh"
bash -n "$root/scripts/clean.sh"
script_style fail "$root" "a subshell function without a blank line before it" \
  "scripts/clean.sh:21: script-style: STD-12 R4 needs a blank line before this function"
root=$(script_tree script-sh-blank-subshell-ok)
printf 'whole=1\n\nhelper() (\n  :\n)\n' >>"$root/scripts/clean.sh"
bash -n "$root/scripts/clean.sh"
script_style pass "$root" "a blank line before a subshell function"
root=$(script_tree script-sh-blank-inline)
printf 'whole=1\nhelper() { :; }\n' >>"$root/scripts/clean.sh"
bash -n "$root/scripts/clean.sh"
script_style fail "$root" "a single-line function without a blank line before it" \
  "scripts/clean.sh:21: script-style: STD-12 R4 needs a blank line before this function"
root=$(script_tree script-sh-blank-inline-ok)
printf 'whole=1\n\nhelper() { :; }\n' >>"$root/scripts/clean.sh"
bash -n "$root/scripts/clean.sh"
script_style pass "$root" "a blank line before a single-line function"

root=$(script_tree script-py-width)
printf '\n\nVALUE = "%s" + "tail"\n' "$(r13_fill 100)" >>"$root/scripts/clean.py"
script_style fail "$root" "a long Python expression line" \
  "scripts/clean.py:24: script-style: STD-12 R5"
root=$(script_tree script-sh-width)
printf 'echo %s\n' "$(r13_fill 100)" >>"$root/scripts/clean.sh"
script_style fail "$root" "a long shell command line" \
  "scripts/clean.sh:20: script-style: STD-12 R5"
root=$(script_tree script-launcher-width)
printf 'echo %s\n' "$(r13_fill 100)" >>"$root/bin/launcher"
script_style fail "$root" "a long line in an extensionless shebang script" \
  "bin/launcher:3: script-style: STD-12 R5"

script_style fail "$work/script-missing-root" "a missing root" "script-style: cannot scan"
mkdir -p "$work/script-empty"
script_style fail "$work/script-empty" "a root with no Python or shell source" \
  "script-style: cannot scan"
root=$(script_tree script-list)
case_count=$((case_count + 1))
listed=$("$GATES/check-script-style.py" --list shell "$root" | tr '\0' ' ')
if [[ "$listed" != "bin/launcher scripts/clean.sh " ]]; then
  echo "check-gate: FAIL: check-script-style.py --list shell printed '$listed'" >&2
  fail=1
fi

# Make's formatter recipes must fail closed if source enumeration fails:
# partial output must not reach the formatter through xargs.
format_fixture="$work/format-enumeration"
mkdir -p "$format_fixture/bin"
cat >"$format_fixture/list-sources" <<'SH'
#!/bin/sh
if [ "$1" = "$FAIL_LANGUAGE" ]; then
  if [ "$FAIL_OUTPUT" = partial ]; then
    printf 'partial-source\0'
  fi
  exit 17
fi
printf '%s-source\0' "$1"
SH
cat >"$format_fixture/bin/cargo" <<'SH'
#!/bin/sh
exit 0
SH
cat >"$format_fixture/bin/rustfmt" <<'SH'
#!/bin/sh
exit 0
SH
cat >"$format_fixture/bin/record-formatter" <<'SH'
#!/bin/sh
printf '%s\n' "$1" >>"$FMT_LOG"
exit 0
SH
chmod +x "$format_fixture/list-sources" "$format_fixture/bin/"*

format_listing_failure() { # format_listing_failure <target> <language> <formatter> <output>
  local target=$1
  local language=$2
  local formatter=$3
  local failure_output=$4
  local invocation_log="$work/formatter-invocations"
  local got=pass
  case_count=$((case_count + 1))
  : >"$invocation_log"
  FAIL_LANGUAGE="$language" FAIL_OUTPUT="$failure_output" \
    FMT_LOG="$invocation_log" CI=true \
    PATH="$format_fixture/bin:$PATH" \
    make -f "$REPO_ROOT/Makefile" "$target" \
    CARGO="$format_fixture/bin/cargo" \
    RUFF="$format_fixture/bin/record-formatter ruff" \
    SHFMT="$format_fixture/bin/record-formatter shfmt" \
    SCRIPT_SOURCES="$format_fixture/list-sources" TEST_CASES= \
    >"$work/out" 2>&1 || got=fail
  if [[ "$got" != fail ]]; then
    echo "check-gate: FAIL: make $target passed when $language enumeration failed" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
  if grep -Fxq "$formatter" "$invocation_log"; then
    echo "check-gate: FAIL: make $target invoked $formatter after $language listing failed" >&2
    sed 's/^/  | /' "$invocation_log" >&2
    fail=1
  fi
}

for failure_output in partial empty; do
  for target in fmt fmt-check; do
    format_listing_failure "$target" python ruff "$failure_output"
    format_listing_failure "$target" shell shfmt "$failure_output"
  done
done

if [[ "$fail" -eq 0 ]]; then
  echo "check-gate: ok ($case_count cases)"
fi
exit "$fail"
