#!/usr/bin/env bash
# scripts/tests/check-cleanup-branches.sh — cases for scripts/cleanup-branches.sh
# (STD-03 R29: destructive cleanup preserves unrecoverable work; STD-04 R2).
# Each case builds a scratch repository with a linked worktree and runs the
# script. Where it removes work, the case rebuilds it from the saved backups and
# refs; where it must not, the case checks that the work is still there.
#
# SCRIPT (default: scripts/cleanup-branches.sh) names the script under test, so
# the cases can be run against an older copy to show they fail.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
SCRIPT="${SCRIPT:-$here/cleanup-branches.sh}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

fail=0
case_count=0

ok() { # ok <what> <command...>
  local what=$1
  shift
  case_count=$((case_count + 1))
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
# removed the worktree and reported a backup directory. Every case here is work
# the script can save, so a refusal is a failure.
confirm_cleanup() {
  local out rc=0
  out=$(cd "$case_dir/repo" && TMPDIR="$case_dir/tmp" "$SCRIPT" --confirm 2>&1) || rc=$?
  patch_dir=$(printf '%s\n' "$out" | sed -n 's/^Worktree backups saved in: //p')
  [[ "$rc" -eq 0 && -n "$patch_dir" && ! -d "$case_dir/wt" ]] || {
    printf '%s\n' "$out" >&2
    return 1
  }
}

# restore: rebuild the removed worktree from the saved patches into $case_dir/restored.
restore() {
  git -C "$case_dir/repo" worktree add -q --detach "$case_dir/restored" agent-main
  local patch
  for patch in "$patch_dir"/*.staged.patch; do
    [[ ! -e "$patch" ]] || git -C "$case_dir/restored" apply --index "$patch" || return 1
  done
  for patch in "$patch_dir"/*.patch; do
    [[ ! -e "$patch" || "$patch" == *.staged.patch ]] ||
      git -C "$case_dir/restored" apply "$patch" || return 1
  done
  return 0
}

# --- staged change reversed in the working tree, beside another edit -------
new_case staged-reversed
printf 'staged\n' >"$case_dir/wt/a"
git -C "$case_dir/wt" add a
printf 'a0\n' >"$case_dir/wt/a"
printf 'b1\n' >"$case_dir/wt/b"
ok "staged-reversed: setup is MM a, M b" test "$(git -C "$case_dir/wt" status --porcelain)" = \
  "$(printf 'MM a\n M b')"
ok "staged-reversed: cleanup saves and removes" confirm_cleanup
if [[ ! -d "$case_dir/wt" ]]; then
  ok "staged-reversed: restore" restore
  ok "staged-reversed: staged content recovered" test "$(git -C "$case_dir/restored" show :a)" = \
    staged
  ok "staged-reversed: working-tree a recovered" test "$(cat "$case_dir/restored/a")" = a0
  ok "staged-reversed: other edit recovered" test "$(cat "$case_dir/restored/b")" = b1
fi

# --- staged change reversed in the working tree, nothing else --------------
new_case staged-only
printf 'staged\n' >"$case_dir/wt/a"
git -C "$case_dir/wt" add a
printf 'a0\n' >"$case_dir/wt/a"
ok "staged-only: cleanup saves and removes" confirm_cleanup
if [[ ! -d "$case_dir/wt" ]]; then
  ok "staged-only: restore" restore
  ok "staged-only: staged content recovered" test "$(git -C "$case_dir/restored" show :a)" = staged
  ok "staged-only: working-tree a recovered" test "$(cat "$case_dir/restored/a")" = a0
fi

# --- staged deletion whose file is kept on disk ------------------------------
# `git rm --cached` leaves the path out of the index but on disk, so `git diff`
# sees nothing; the staged patch must still be saved.
new_case staged-delete-kept
git -C "$case_dir/wt" rm -q --cached a
ok "staged-delete-kept: setup is D a, ?? a" test "$(git -C "$case_dir/wt" status --porcelain)" = \
  "$(printf 'D  a\n?? a')"
ok "staged-delete-kept: cleanup saves and removes" confirm_cleanup
if [[ ! -d "$case_dir/wt" ]]; then
  ok "staged-delete-kept: staged patch saved" test -s "${patch_dir}"/*.staged.patch
  ok "staged-delete-kept: restore" restore
  ok "staged-delete-kept: status recovered" test \
    "$(git -C "$case_dir/restored" status --porcelain)" = "$(printf 'D  a\n?? a')"
  ok "staged-delete-kept: file content recovered" test "$(cat "$case_dir/restored/a")" = a0
fi

# --- staged rename whose old path is recreated on disk -----------------------
new_case staged-rename-kept
git -C "$case_dir/wt" mv a c
printf 'a_new\n' >"$case_dir/wt/a"
ok "staged-rename-kept: setup is R a -> c, ?? a" test \
  "$(git -C "$case_dir/wt" status --porcelain)" = "$(printf 'R  a -> c\n?? a')"
ok "staged-rename-kept: cleanup saves and removes" confirm_cleanup
if [[ ! -d "$case_dir/wt" ]]; then
  ok "staged-rename-kept: restore" restore
  ok "staged-rename-kept: status recovered" test \
    "$(git -C "$case_dir/restored" status --porcelain)" = "$(printf 'R  a -> c\n?? a')"
  ok "staged-rename-kept: file content recovered" test "$(cat "$case_dir/restored/a")" = a_new
fi

# --- ignored file in an otherwise clean worktree ---------------------------
# Ignored files can be user data; the cleanup must save them or keep the tree.
new_case ignored-only
printf '*.local\n' >"$case_dir/repo/.gitignore"
git -C "$case_dir/repo" add .gitignore
git -C "$case_dir/repo" commit -q -m ignore
git -C "$case_dir/wt" merge -q --ff-only agent-main
printf 'unique ignored content\n' >"$case_dir/wt/notes.local"
mkdir "$case_dir/wt/sub"
printf 'nested\n' >"$case_dir/wt/sub/deep.local"
ok "ignored-only: setup is a clean status" test -z "$(git -C "$case_dir/wt" status --porcelain)"
ok "ignored-only: dry run marks IGNORED" grep -q 'IGNORED' < <(cd "$case_dir/repo" && "$SCRIPT")
ok "ignored-only: cleanup saves or refuses" confirm_cleanup
if [[ ! -d "$case_dir/wt" ]]; then
  ok "ignored-only: archive saved" test "$(ls "$patch_dir"/*.ignored.tar | wc -l)" -eq 1
  ok "ignored-only: restore" restore
  ok "ignored-only: extract" tar -xf "$(ls "$patch_dir"/*.ignored.tar)" -C "$case_dir/restored"
  ok "ignored-only: file recovered" test "$(cat "$case_dir/restored/notes.local")" = \
    "unique ignored content"
  ok "ignored-only: nested file recovered" test "$(cat "$case_dir/restored/sub/deep.local")" = \
    nested
fi

# --- ignored file beside a tracked edit ------------------------------------
new_case ignored-dirty
printf '*.local\n' >"$case_dir/repo/.gitignore"
git -C "$case_dir/repo" add .gitignore
git -C "$case_dir/repo" commit -q -m ignore
git -C "$case_dir/wt" merge -q --ff-only agent-main
printf 'a1\n' >"$case_dir/wt/a"
printf 'unique ignored content\n' >"$case_dir/wt/notes.local"
ok "ignored-dirty: cleanup saves or refuses" confirm_cleanup
if [[ ! -d "$case_dir/wt" ]]; then
  ok "ignored-dirty: restore" restore
  ok "ignored-dirty: extract" tar -xf "$(ls "$patch_dir"/*.ignored.tar)" -C "$case_dir/restored"
  ok "ignored-dirty: edit recovered" test "$(cat "$case_dir/restored/a")" = a1
  ok "ignored-dirty: file recovered" test "$(cat "$case_dir/restored/notes.local")" = \
    "unique ignored content"
fi

# --- ignored files over the size limit keep the worktree -------------------
new_case ignored-large
printf '*.local\n' >"$case_dir/repo/.gitignore"
git -C "$case_dir/repo" add .gitignore
git -C "$case_dir/repo" commit -q -m ignore
git -C "$case_dir/wt" merge -q --ff-only agent-main
head -c 20000 /dev/zero >"$case_dir/wt/big.local"

large_cleanup() {
  local rc=0
  (cd "$case_dir/repo" && TMPDIR="$case_dir/tmp" CLEANUP_BRANCHES_IGNORED_MAX_BYTES=1000 "$SCRIPT" \
    --confirm) >/dev/null 2>&1 || rc=$?
  [[ "$rc" -ne 0 && -f "$case_dir/wt/big.local" ]]
}
ok "ignored-large: worktree and file kept, exit nonzero" large_cleanup
# An rm wrapper records the size of each .ignored.tar as the script removes
# it on refusal: the capped write must leave exactly one byte past the
# 1000-byte limit (1001 bytes for this 20000-byte file) before the partial
# archive is removed. Writing the whole archive would record far more, and
# a wrapper that never fires records nothing; both fail below.
real_rm=$(command -v rm)
mkdir "$case_dir/bin"
cat >"$case_dir/bin/rm" <<EOF
#!/usr/bin/env bash
for arg in "\$@"; do
  case "\$arg" in
    *.ignored.tar)
      if [[ -f "\$arg" ]]; then
        wc -c <"\$arg" | tr -d ' ' >>"$case_dir/archive-sizes"
      else
        printf '0\n' >>"$case_dir/archive-sizes"
      fi
      ;;
  esac
done
exec "$real_rm" "\$@"
EOF
chmod +x "$case_dir/bin/rm"
large_out=$(
  cd "$case_dir/repo" &&
    PATH="$case_dir/bin:$PATH" TMPDIR="$case_dir/tmp" CLEANUP_BRANCHES_IGNORED_MAX_BYTES=1000 \
      "$SCRIPT" --confirm 2>&1
) || true
ok "ignored-large: the size limit was what refused it" grep -q \
  'CLEANUP_BRANCHES_IGNORED_MAX_BYTES' <<<"$large_out"
ok "ignored-large: one byte past the limit reached disk at refusal" \
  test "$(cat "$case_dir/archive-sizes" 2>/dev/null)" = 1001
ok "ignored-large: no archive left after refusal" test -z "$(find "$case_dir/tmp" -name '*.tar')"

# --- zero ignored-file size limit is refused -------------------------------
new_case ignored-limit-zero
printf '*.local\n' >"$case_dir/repo/.gitignore"
git -C "$case_dir/repo" add .gitignore
git -C "$case_dir/repo" commit -q -m ignore
git -C "$case_dir/wt" merge -q --ff-only agent-main
printf 'small\n' >"$case_dir/wt/notes.local"
zero_rc=0
zero_out=$(
  cd "$case_dir/repo" &&
    TMPDIR="$case_dir/tmp" CLEANUP_BRANCHES_IGNORED_MAX_BYTES=0 "$SCRIPT" --confirm 2>&1
) || zero_rc=$?
ok "ignored-limit-zero: exit nonzero, worktree and file kept" test "$zero_rc" -ne 0 -a -f \
  "$case_dir/wt/notes.local"
ok "ignored-limit-zero: names the limit variable" grep -q \
  'CLEANUP_BRANCHES_IGNORED_MAX_BYTES' <<<"$zero_out"
ok "ignored-limit-zero: no archive left" test -z "$(find "$case_dir/tmp" -name '*.tar')"

# --- build output: a directory with a valid CACHEDIR.TAG is not saved -------
# Cargo writes CACHEDIR.TAG into target/. Its contents can be rebuilt, so they
# neither fill the archive nor keep the worktree.
cachedir_tag='Signature: 8a477f597d28d172789f06886806bc55'

# ignore_setup <ignore rules>: commit a .gitignore and bring the worktree up to it.
ignore_setup() {
  printf '%s\n' "$@" >"$case_dir/repo/.gitignore"
  git -C "$case_dir/repo" add .gitignore
  git -C "$case_dir/repo" commit -q -m ignore
  git -C "$case_dir/wt" merge -q --ff-only agent-main
}

# limited_cleanup <max bytes>: (tar pads an archive to 10240 bytes) runs the script with a size
# limit; sets $out and $rc.
limited_cleanup() {
  rc=0
  out=$(
    cd "$case_dir/repo" &&
      TMPDIR="$case_dir/tmp" CLEANUP_BRANCHES_IGNORED_MAX_BYTES=$1 "$SCRIPT" --confirm 2>&1
  ) || rc=$?
  patch_dir=$(printf '%s\n' "$out" | sed -n 's/^Worktree backups saved in: //p')
}

# archive_members: the paths in the saved ignored archive.
archive_members() { tar -tf "$(ls "$patch_dir"/*.ignored.tar)"; }

removed_cleanly() { [[ "$rc" -eq 0 && ! -d "$case_dir/wt" ]]; }

new_case build-output-only
ignore_setup 'target/'
mkdir -p "$case_dir/wt/target/debug"
printf '%s\nrest ignored\n' "$cachedir_tag" >"$case_dir/wt/target/CACHEDIR.TAG"
head -c 100000 /dev/zero >"$case_dir/wt/target/debug/big.o"
ok "build-output-only: setup is a clean status" test -z \
  "$(git -C "$case_dir/wt" status --porcelain)"
ok "build-output-only: dry run does not mark IGNORED" test -z \
  "$(cd "$case_dir/repo" && "$SCRIPT" | grep IGNORED || true)"
limited_cleanup 20000
ok "build-output-only: worktree removed over the size limit" removed_cleanly
ok "build-output-only: no archive written" test -z "$(find "$case_dir/tmp" -name '*.tar')"
ok "build-output-only: the skipped directory is reported" grep -q \
  'Not saving build output: .*/wt/target$' <<<"$out"

new_case build-output-beside-data
ignore_setup 'target/' '*.local'
mkdir -p "$case_dir/wt/target/debug" "$case_dir/wt/crate/target"
printf '%s\n' "$cachedir_tag" >"$case_dir/wt/target/CACHEDIR.TAG"
head -c 100000 /dev/zero >"$case_dir/wt/target/debug/big.o"
printf '%s\n' "$cachedir_tag" >"$case_dir/wt/crate/target/CACHEDIR.TAG"
head -c 100000 /dev/zero >"$case_dir/wt/crate/target/big.o"
printf 'unique ignored content\n' >"$case_dir/wt/notes.local"
limited_cleanup 20000
ok "build-output-beside-data: worktree removed" removed_cleanly
if [[ ! -d "$case_dir/wt" ]]; then
  ok "build-output-beside-data: only the data file archived" test "$(archive_members)" = notes.local
  ok "build-output-beside-data: restore" restore
  ok "build-output-beside-data: extract" tar -xf "$(ls "$patch_dir"/*.ignored.tar)" -C \
    "$case_dir/restored"
  ok "build-output-beside-data: file recovered" test "$(cat "$case_dir/restored/notes.local")" = \
    "unique ignored content"
fi

# Other ignored files over the limit still keep the worktree, whatever the build output.
new_case build-output-large-data
ignore_setup 'target/' '*.local'
mkdir -p "$case_dir/wt/target"
printf '%s\n' "$cachedir_tag" >"$case_dir/wt/target/CACHEDIR.TAG"
head -c 20000 /dev/zero >"$case_dir/wt/big.local"
limited_cleanup 1000
ok "build-output-large-data: exit nonzero, worktree and file kept" test "$rc" -ne 0 -a -f \
  "$case_dir/wt/big.local"
ok "build-output-large-data: no archive written" test -z "$(find "$case_dir/tmp" -name '*.tar')"

# A directory named target without a valid tag is user data, whatever it holds.
new_case target-without-tag
ignore_setup 'target/'
mkdir -p "$case_dir/wt/target"
printf 'user data\n' >"$case_dir/wt/target/notes"
limited_cleanup 20000
ok "target-without-tag: worktree removed" removed_cleanly
if [[ ! -d "$case_dir/wt" ]]; then
  ok "target-without-tag: data archived" test "$(archive_members)" = target/notes
fi

new_case target-without-tag-large
ignore_setup 'target/'
mkdir -p "$case_dir/wt/target"
head -c 20000 /dev/zero >"$case_dir/wt/target/notes"
limited_cleanup 1000
ok "target-without-tag-large: exit nonzero, worktree and data kept" test "$rc" -ne 0 -a -f \
  "$case_dir/wt/target/notes"

# A tag that is not valid does not make a directory build output.
new_case invalid-tags
ignore_setup 'target/' 'other/' 'linked/'
mkdir -p "$case_dir/wt/target" "$case_dir/wt/other" "$case_dir/wt/linked"
printf 'Signature: not-the-signature\n' >"$case_dir/wt/target/CACHEDIR.TAG"
printf 'user data\n' >"$case_dir/wt/target/notes"
printf 'short\n' >"$case_dir/wt/other/CACHEDIR.TAG"
printf 'user data\n' >"$case_dir/wt/other/notes"
printf '%s\n' "$cachedir_tag" >"$case_dir/valid-tag"
ln -s "$case_dir/valid-tag" "$case_dir/wt/linked/CACHEDIR.TAG"
printf 'user data\n' >"$case_dir/wt/linked/notes"
# Where macOS tags new files (com.apple.provenance), tar adds an AppleDouble entry
# and a long header per file: 30720 bytes here, not 10240. The limit need only admit them.
limited_cleanup 200000
ok "invalid-tags: worktree removed" removed_cleanly
if [[ ! -d "$case_dir/wt" ]]; then
  ok "invalid-tags: every directory archived" test "$(archive_members | grep -c notes)" -eq 3
fi

# --- control: staged and unstaged edits split into staged and working patches
new_case plain
printf 'a1\n' >"$case_dir/wt/a"
git -C "$case_dir/wt" add a
printf 'b1\n' >"$case_dir/wt/b"
printf 'new\n' >"$case_dir/wt/c"
ok "plain: cleanup saves and removes" confirm_cleanup
if [[ ! -d "$case_dir/wt" ]]; then
  ok "plain: staged and working patches saved" test "$(ls "$patch_dir" | wc -l)" -eq 2
  ok "plain: restore" restore
  ok "plain: staged edit recovered" test "$(git -C "$case_dir/restored" show :a)" = a1
  ok "plain: edits recovered" test \
    "$(cat "$case_dir/restored/a")$(cat "$case_dir/restored/b")$(cat "$case_dir/restored/c")" = \
    "a1b1new"
fi

# --- a worktree the script cannot back up is kept ---------------------------
# An untracked nested repository cannot be saved as a patch.
new_case backup-fails
printf 'a1\n' >"$case_dir/wt/a"
git init -q "$case_dir/wt/nested"
out=""
rc=0
out=$(cd "$case_dir/repo" && TMPDIR="$case_dir/tmp" "$SCRIPT" --confirm 2>&1) || rc=$?
ok "backup-fails: cleanup reports failure" test "$rc" -ne 0
ok "backup-fails: the message names the worktree" grep -q \
  'failed to save uncommitted changes; keeping dirty worktree: .*/wt$' <<<"$out"
ok "backup-fails: worktree and its edit kept" test "$(cat "$case_dir/wt/a")" = a1
ok "backup-fails: no partial patch left" test -z "$(find "$case_dir/tmp" -name '*.patch')"

# --- unmerged commits of a branch restored from the reported ref ------------
new_case unmerged-branch
printf 'branch-work\n' >"$case_dir/wt/feature"
git -C "$case_dir/wt" add feature
git -C "$case_dir/wt" commit -q -m "unmerged worktree branch commit"
branch_sha=$(git -C "$case_dir/wt" rev-parse HEAD)
git -C "$case_dir/repo" checkout -q -b task/solo
printf 'solo-work\n' >"$case_dir/repo/solo"
git -C "$case_dir/repo" add solo
git -C "$case_dir/repo" commit -q -m "unmerged standalone branch commit"
solo_sha=$(git -C "$case_dir/repo" rev-parse HEAD)
git -C "$case_dir/repo" checkout -q agent-main
ok "unmerged-branch: dry run marks UNMERGED" grep -q 'UNMERGED' < <(
  cd "$case_dir/repo" && "$SCRIPT"
)
out=""
rc=0
out=$(cd "$case_dir/repo" && TMPDIR="$case_dir/tmp" "$SCRIPT" --confirm 2>&1) || rc=$?
ok "unmerged-branch: cleanup succeeds and removes worktree" test "$rc" -eq 0 -a ! -d "$case_dir/wt"
ok "unmerged-branch: branches deleted" test -z "$(
  git -C "$case_dir/repo" for-each-ref refs/heads/task/
)"
branch_ref=$(
  printf '%s\n' "$out" |
    sed -n 's/^Preserved unmerged tip: \([^ ]*\) .*branch: task\/x.*/\1/p' |
    head -n 1
)
solo_ref=$(
  printf '%s\n' "$out" |
    sed -n 's/^Preserved unmerged tip: \([^ ]*\) .*branch: task\/solo.*/\1/p' |
    head -n 1
)
ok "unmerged-branch: reports backup namespace" grep -q \
  '^Unmerged tips preserved under: refs/cleanup-backups/' <<<"$out"
ok "unmerged-branch: worktree branch ref reported" test -n "$branch_ref"
ok "unmerged-branch: standalone branch ref reported" test -n "$solo_ref"
if [[ -n "$branch_ref" ]]; then
  ok "unmerged-branch: restore worktree branch" git -C "$case_dir/repo" branch restored-x \
    "$branch_ref"
  ok "unmerged-branch: worktree branch SHA matches" test \
    "$(git -C "$case_dir/repo" rev-parse restored-x)" = "$branch_sha"
  ok "unmerged-branch: worktree branch content recovered" test \
    "$(git -C "$case_dir/repo" show restored-x:feature)" = branch-work
fi
if [[ -n "$solo_ref" ]]; then
  ok "unmerged-branch: restore standalone branch" git -C "$case_dir/repo" branch restored-solo \
    "$solo_ref"
  ok "unmerged-branch: standalone branch SHA matches" test \
    "$(git -C "$case_dir/repo" rev-parse restored-solo)" = "$solo_sha"
  ok "unmerged-branch: standalone branch content recovered" test \
    "$(git -C "$case_dir/repo" show restored-solo:solo)" = solo-work
fi

# --- unmerged commits of a detached worktree restored from the reported ref -
new_case unmerged-detached
git -C "$case_dir/wt" checkout -q --detach HEAD
printf 'detached-work\n' >"$case_dir/wt/orphan"
git -C "$case_dir/wt" add orphan
git -C "$case_dir/wt" commit -q -m "unmerged detached commit"
detached_sha=$(git -C "$case_dir/wt" rev-parse HEAD)
ok "unmerged-detached: dry run marks UNMERGED" grep -q 'branch=detached  \[UNMERGED\]' < <(
  cd "$case_dir/repo" && "$SCRIPT"
)
out=""
rc=0
out=$(cd "$case_dir/repo" && TMPDIR="$case_dir/tmp" "$SCRIPT" --confirm 2>&1) || rc=$?
ok "unmerged-detached: cleanup succeeds and removes worktree" test "$rc" -eq 0 -a ! -d \
  "$case_dir/wt"
detached_ref=$(
  printf '%s\n' "$out" |
    sed -n 's/^Preserved unmerged tip: \([^ ]*\) .*detached HEAD.*/\1/p' |
    head -n 1
)
ok "unmerged-detached: detached ref reported under cleanup-backups" test \
  "${detached_ref#refs/cleanup-backups/}" != "$detached_ref"
if [[ -n "$detached_ref" ]]; then
  ok "unmerged-detached: restore detached commit" git -C "$case_dir/repo" branch \
    restored-detached "$detached_ref"
  ok "unmerged-detached: detached SHA matches" test \
    "$(git -C "$case_dir/repo" rev-parse restored-detached)" = "$detached_sha"
  ok "unmerged-detached: detached content recovered" test \
    "$(git -C "$case_dir/repo" show restored-detached:orphan)" = detached-work
fi

# --- a missing detached worktree is pinned before its registration is pruned -
# Its registration holds the only reference to the detached HEAD.
new_case missing-detached
git -C "$case_dir/wt" checkout -q --detach HEAD
printf 'missing-work\n' >"$case_dir/wt/orphan"
git -C "$case_dir/wt" add orphan
git -C "$case_dir/wt" commit -q -m "unmerged commit of a missing worktree"
missing_sha=$(git -C "$case_dir/wt" rev-parse HEAD)
mv "$case_dir/wt" "$case_dir/wt-moved"
ok "missing-detached: dry run marks MISSING and UNMERGED" grep -q \
  'branch=detached  \[MISSING.*UNMERGED' < <(cd "$case_dir/repo" && "$SCRIPT")
out=""
rc=0
out=$(cd "$case_dir/repo" && TMPDIR="$case_dir/tmp" "$SCRIPT" --confirm 2>&1) || rc=$?
ok "missing-detached: cleanup succeeds" test "$rc" -eq 0
ok "missing-detached: registration pruned" test "$(
  git -C "$case_dir/repo" worktree list --porcelain | grep -c '^worktree '
)" -eq 1
missing_ref=$(
  printf '%s\n' "$out" |
    sed -n 's/^Preserved unmerged tip: \([^ ]*\) .*detached HEAD.*/\1/p' |
    head -n 1
)
ok "missing-detached: detached ref reported under cleanup-backups" test \
  "${missing_ref#refs/cleanup-backups/}" != "$missing_ref"
ok "missing-detached: pin reported before the prune" test "$(
  printf '%s\n' "$out" |
    sed -n -e 's/^Preserved unmerged tip: .*/pin/p' -e 's/^Pruning missing worktree: .*/prune/p'
)" = "$(printf 'pin\nprune')"
if [[ -n "$missing_ref" ]]; then
  ok "missing-detached: pinned SHA matches" test \
    "$(git -C "$case_dir/repo" rev-parse "$missing_ref")" = "$missing_sha"
fi

# --- a worktree kept when it changed after the listing ----------------------
real_git=$(command -v git)

# Changed between initial listing and the first pre-removal recheck (during prune).
new_case changed-after-listing
printf 'keep-me\n' >"$case_dir/wt/keep"
mkdir "$case_dir/bin"
cat >"$case_dir/bin/git" <<EOF
#!/usr/bin/env bash
if [[ "\${1:-}" == "worktree" && "\${2:-}" == "prune" ]]; then
  "$real_git" "\$@"
  prune_rc=\$?
  "$real_git" -C "$case_dir/wt" checkout -q -b task/switched
  exit "\$prune_rc"
fi
exec "$real_git" "\$@"
EOF
chmod +x "$case_dir/bin/git"
out=""
rc=0
out=$(
  cd "$case_dir/repo" &&
    PATH="$case_dir/bin:$PATH" TMPDIR="$case_dir/tmp" "$SCRIPT" --confirm 2>&1
) || rc=$?
ok "changed-after-listing: cleanup reports failure" test "$rc" -ne 0
ok "changed-after-listing: names the changed worktree" grep -q \
  'selected worktree changed since discovery.*keeping: .*/wt$' <<<"$out"
ok "changed-after-listing: worktree and file kept" test "$(cat "$case_dir/wt/keep")" = keep-me
ok "changed-after-listing: switched branch still checked out" test \
  "$(git -C "$case_dir/wt" branch --show-current)" = task/switched

# Changed right before git worktree remove (after the first recheck and pin).
new_case changed-before-remove
printf 'late-work\n' >"$case_dir/wt/late"
git -C "$case_dir/wt" add late
git -C "$case_dir/wt" commit -q -m "unmerged commit before late switch"
mkdir "$case_dir/bin"
cat >"$case_dir/bin/git" <<EOF
#!/usr/bin/env bash
if [[ "\${1:-}" == "update-ref" && ! -e "$case_dir/switched" ]]; then
  "$real_git" "\$@"
  pin_rc=\$?
  : >"$case_dir/switched"
  "$real_git" -C "$case_dir/wt" checkout -q -b task/late
  exit "\$pin_rc"
fi
exec "$real_git" "\$@"
EOF
chmod +x "$case_dir/bin/git"
out=""
rc=0
out=$(
  cd "$case_dir/repo" &&
    PATH="$case_dir/bin:$PATH" TMPDIR="$case_dir/tmp" "$SCRIPT" --confirm 2>&1
) || rc=$?
ok "changed-before-remove: cleanup reports failure" test "$rc" -ne 0
ok "changed-before-remove: names the changed worktree" grep -q \
  'selected worktree changed since discovery.*keeping: .*/wt$' <<<"$out"
ok "changed-before-remove: worktree kept" test "$(cat "$case_dir/wt/late")" = late-work
ok "changed-before-remove: switched branch still checked out" test \
  "$(git -C "$case_dir/wt" branch --show-current)" = task/late

# --- detached worktree whose HEAD moved after the pin is kept --------------
# A tar wrapper on PATH commits in the detached worktree while saving ignored
# files (after the tip pin and before the final selection_unchanged check).
real_tar=$(command -v tar)
new_case detached-moved-after-pin
ignore_setup '*.local'
git -C "$case_dir/wt" checkout -q --detach HEAD
printf 'first-work\n' >"$case_dir/wt/first"
git -C "$case_dir/wt" add first
git -C "$case_dir/wt" commit -q -m "first detached commit"
first_sha=$(git -C "$case_dir/wt" rev-parse HEAD)
printf 'ignored note\n' >"$case_dir/wt/notes.local"
mkdir "$case_dir/bin"
cat >"$case_dir/bin/tar" <<EOF
#!/usr/bin/env bash
if [[ ! -e "$case_dir/committed" ]]; then
  : >"$case_dir/committed"
  printf 'second-work\n' >"$case_dir/wt/second"
  "$real_git" -C "$case_dir/wt" add second
  "$real_git" -C "$case_dir/wt" commit -q -m "second detached commit after pin"
  "$real_git" -C "$case_dir/wt" rev-parse HEAD >"$case_dir/second-sha"
fi
exec "$real_tar" "\$@"
EOF
chmod +x "$case_dir/bin/tar"
out=""
rc=0
out=$(
  cd "$case_dir/repo" &&
    PATH="$case_dir/bin:$PATH" TMPDIR="$case_dir/tmp" "$SCRIPT" --confirm 2>&1
) || rc=$?
second_sha=$(cat "$case_dir/second-sha" 2>/dev/null || true)
ok "detached-moved-after-pin: tar wrapper fired" test -n "$second_sha" -a "$second_sha" != \
  "$first_sha"
ok "detached-moved-after-pin: committed after the pin" grep -q \
  "^Preserved unmerged tip: .* $first_sha .*detached HEAD" <<<"$out"
ok "detached-moved-after-pin: cleanup reports failure" test "$rc" -ne 0
ok "detached-moved-after-pin: names the moved HEAD" grep -q \
  'selected worktree changed since discovery.*HEAD changed.*keeping: .*/wt$' <<<"$out"
ok "detached-moved-after-pin: worktree kept" test -d "$case_dir/wt"
ok "detached-moved-after-pin: new commit still at HEAD" test \
  "$(git -C "$case_dir/wt" rev-parse HEAD 2>/dev/null || true)" = "$second_sha"
ok "detached-moved-after-pin: new commit content kept" test \
  "$(cat "$case_dir/wt/second" 2>/dev/null || true)" = second-work

# --- edits hidden by skip-worktree or assume-unchanged keep the worktree ---
new_case hidden-edit-skip-worktree
git -C "$case_dir/wt" update-index --skip-worktree a
printf 'hidden-skip-worktree\n' >"$case_dir/wt/a"
ok "hidden-edit-skip-worktree: status looks clean" test -z \
  "$(git -C "$case_dir/wt" status --porcelain)"
ok "hidden-edit-skip-worktree: dry run marks HIDDEN_EDITS" grep -q 'HIDDEN_EDITS' < <(
  cd "$case_dir/repo" && "$SCRIPT"
)
out=""
rc=0
out=$(cd "$case_dir/repo" && TMPDIR="$case_dir/tmp" "$SCRIPT" --confirm 2>&1) || rc=$?
ok "hidden-edit-skip-worktree: cleanup reports failure" test "$rc" -ne 0
ok "hidden-edit-skip-worktree: names hidden edit" grep -q \
  'keeping worktree for hidden edit (skip-worktree/assume-unchanged): .*/wt/a$' <<<"$out"
ok "hidden-edit-skip-worktree: worktree and edit kept" test \
  "$(cat "$case_dir/wt/a" 2>/dev/null || true)" = hidden-skip-worktree

new_case hidden-edit-assume-unchanged
git -C "$case_dir/wt" update-index --assume-unchanged a
printf 'hidden-assume-unchanged\n' >"$case_dir/wt/a"
ok "hidden-edit-assume-unchanged: status looks clean" test -z \
  "$(git -C "$case_dir/wt" status --porcelain)"
ok "hidden-edit-assume-unchanged: dry run marks HIDDEN_EDITS" grep -q 'HIDDEN_EDITS' < <(
  cd "$case_dir/repo" && "$SCRIPT"
)
out=""
rc=0
out=$(cd "$case_dir/repo" && TMPDIR="$case_dir/tmp" "$SCRIPT" --confirm 2>&1) || rc=$?
ok "hidden-edit-assume-unchanged: cleanup reports failure" test "$rc" -ne 0
ok "hidden-edit-assume-unchanged: names hidden edit" grep -q \
  'keeping worktree for hidden edit (skip-worktree/assume-unchanged): .*/wt/a$' <<<"$out"
ok "hidden-edit-assume-unchanged: worktree and edit kept" test \
  "$(cat "$case_dir/wt/a" 2>/dev/null || true)" = hidden-assume-unchanged

new_case hidden-edit-assume-unchanged-deleted
git -C "$case_dir/wt" update-index --assume-unchanged a
rm "$case_dir/wt/a"
ok "hidden-edit-assume-unchanged-deleted: status looks clean" test -z \
  "$(git -C "$case_dir/wt" status --porcelain)"
ok "hidden-edit-assume-unchanged-deleted: dry run marks HIDDEN_EDITS" grep -q 'HIDDEN_EDITS' < <(
  cd "$case_dir/repo" && "$SCRIPT"
)
out=""
rc=0
out=$(cd "$case_dir/repo" && TMPDIR="$case_dir/tmp" "$SCRIPT" --confirm 2>&1) || rc=$?
ok "hidden-edit-assume-unchanged-deleted: cleanup reports failure" test "$rc" -ne 0
ok "hidden-edit-assume-unchanged-deleted: worktree kept" test -d "$case_dir/wt"

# Control: an absent skip-worktree file is a sparse checkout, not a hidden edit.
new_case sparse-skip-worktree-absent
git -C "$case_dir/wt" update-index --skip-worktree a
rm "$case_dir/wt/a"
ok "sparse-skip-worktree-absent: dry run omits HIDDEN_EDITS" test -z \
  "$(cd "$case_dir/repo" && "$SCRIPT" | grep HIDDEN_EDITS || true)"
out=""
rc=0
out=$(cd "$case_dir/repo" && TMPDIR="$case_dir/tmp" "$SCRIPT" --confirm 2>&1) || rc=$?
ok "sparse-skip-worktree-absent: cleanup removes worktree" test "$rc" -eq 0 -a ! -d "$case_dir/wt"

# --- a selected worktree containing a kept checkout is kept ----------------
new_case contains-kept-hidden-edit
ignore_setup 'inner/'
git -C "$case_dir/repo" worktree add -q -b task/inner "$case_dir/wt/inner"
git -C "$case_dir/wt/inner" update-index --skip-worktree a
printf 'inner-hidden\n' >"$case_dir/wt/inner/a"
dry_out=$(cd "$case_dir/repo" && "$SCRIPT")
ok "contains-kept-hidden-edit: dry run marks outer CONTAINS_KEPT" grep -q \
  'wt .*CONTAINS_KEPT' <<<"$dry_out"
ok "contains-kept-hidden-edit: dry run marks inner HIDDEN_EDITS" grep -q \
  'wt/inner .*HIDDEN_EDITS' <<<"$dry_out"
out=""
rc=0
out=$(cd "$case_dir/repo" && TMPDIR="$case_dir/tmp" "$SCRIPT" --confirm 2>&1) || rc=$?
ok "contains-kept-hidden-edit: cleanup reports failure" test "$rc" -ne 0
ok "contains-kept-hidden-edit: outer and inner kept" test -d "$case_dir/wt" -a -d \
  "$case_dir/wt/inner"
ok "contains-kept-hidden-edit: inner edit preserved" test \
  "$(cat "$case_dir/wt/inner/a" 2>/dev/null || true)" = inner-hidden
ok "contains-kept-hidden-edit: outer reported as kept" grep -q 'keeping: .*/wt$' <<<"$out"

new_case contains-kept-locked
ignore_setup 'inner/'
git -C "$case_dir/repo" worktree add -q -b task/inner "$case_dir/wt/inner"
git -C "$case_dir/repo" worktree lock "$case_dir/wt/inner"
dry_out=$(cd "$case_dir/repo" && "$SCRIPT")
ok "contains-kept-locked: dry run marks outer CONTAINS_KEPT" grep -q \
  'wt .*CONTAINS_KEPT' <<<"$dry_out"
ok "contains-kept-locked: dry run marks inner LOCKED" grep -q \
  'wt/inner .*LOCKED' <<<"$dry_out"
out=""
rc=0
out=$(cd "$case_dir/repo" && TMPDIR="$case_dir/tmp" "$SCRIPT" --confirm 2>&1) || rc=$?
ok "contains-kept-locked: cleanup reports failure" test "$rc" -ne 0
ok "contains-kept-locked: outer and inner kept" test -d "$case_dir/wt" -a -d \
  "$case_dir/wt/inner"
ok "contains-kept-locked: outer reported as kept" grep -q 'keeping: .*/wt$' <<<"$out"
ok "contains-kept-locked: inner reported as kept" grep -q 'keeping: .*/wt/inner$' <<<"$out"

# Damaged registered worktree inside a selected worktree keeps both.
new_case contains-kept-damaged
ignore_setup 'inner/'
git -C "$case_dir/repo" worktree add -q -b task/inner "$case_dir/wt/inner"
printf 'save-damaged\n' >"$case_dir/wt/inner/keep"
rm "$case_dir/wt/inner/.git"
dry_out=$(cd "$case_dir/repo" && "$SCRIPT")
ok "contains-kept-damaged: dry run marks outer CONTAINS_DAMAGED" grep -q \
  'wt .*CONTAINS_DAMAGED' <<<"$dry_out"
out=""
rc=0
out=$(cd "$case_dir/repo" && TMPDIR="$case_dir/tmp" "$SCRIPT" --confirm 2>&1) || rc=$?
ok "contains-kept-damaged: cleanup reports failure" test "$rc" -ne 0
ok "contains-kept-damaged: outer and inner kept" test -d "$case_dir/wt" -a -f \
  "$case_dir/wt/inner/keep"
ok "contains-kept-damaged: outer reported as kept" grep -q 'keeping: .*/wt$' <<<"$out"

# Invoking checkout inside a selected worktree keeps the outer worktree.
new_case contains-kept-invoking
ignore_setup 'inner/'
git -C "$case_dir/repo" worktree add -q -b task/inner "$case_dir/wt/inner"
printf 'keep-invoking\n' >"$case_dir/wt/inner/keep"
dry_out=$(cd "$case_dir/wt/inner" && "$SCRIPT")
ok "contains-kept-invoking: dry run marks outer CONTAINS_INVOKING" grep -q \
  'wt .*CONTAINS_INVOKING' <<<"$dry_out"
out=""
rc=0
out=$(cd "$case_dir/wt/inner" && TMPDIR="$case_dir/tmp" "$SCRIPT" --confirm 2>&1) || rc=$?
ok "contains-kept-invoking: cleanup reports failure" test "$rc" -ne 0
ok "contains-kept-invoking: outer and invoking checkout kept" test -d "$case_dir/wt" -a -f \
  "$case_dir/wt/inner/keep"
ok "contains-kept-invoking: outer reported as kept" grep -q 'keeping: .*/wt$' <<<"$out"

# A checkout on main inside a selected worktree keeps the outer worktree.
new_case contains-kept-protected
ignore_setup 'inner/'
git -C "$case_dir/repo" worktree add -q -b main "$case_dir/wt/inner"
printf 'keep-protected\n' >"$case_dir/wt/inner/keep"
dry_out=$(cd "$case_dir/repo" && "$SCRIPT")
ok "contains-kept-protected: dry run marks outer CONTAINS_PROTECTED" grep -q \
  'wt .*CONTAINS_PROTECTED' <<<"$dry_out"
out=""
rc=0
out=$(cd "$case_dir/repo" && TMPDIR="$case_dir/tmp" "$SCRIPT" --confirm 2>&1) || rc=$?
ok "contains-kept-protected: cleanup reports failure" test "$rc" -ne 0
ok "contains-kept-protected: outer and protected checkout kept" test -d "$case_dir/wt" -a -f \
  "$case_dir/wt/inner/keep"
ok "contains-kept-protected: outer reported as kept" grep -q 'keeping: .*/wt$' <<<"$out"

# Control: a removable inner worktree is removed before its enclosing worktree.
new_case contains-removable
ignore_setup 'inner/'
git -C "$case_dir/repo" worktree add -q -b task/inner "$case_dir/wt/inner"
dry_out=$(cd "$case_dir/repo" && "$SCRIPT")
ok "contains-removable: dry run omits CONTAINS_ marks" test -z \
  "$(grep 'CONTAINS_' <<<"$dry_out" || true)"
out=""
rc=0
out=$(cd "$case_dir/repo" && TMPDIR="$case_dir/tmp" "$SCRIPT" --confirm 2>&1) || rc=$?
ok "contains-removable: cleanup removes both worktrees" test "$rc" -eq 0 -a ! -d "$case_dir/wt"
ok "contains-removable: both branches deleted" test -z \
  "$(git -C "$case_dir/repo" for-each-ref refs/heads/task/)"

# --- a damaged detached worktree keeps its git directory and commit --------
# Without its .git file the registration looks prunable, and its HEAD is the
# only reference to the commit.
new_case damaged-detached
git -C "$case_dir/wt" checkout -q --detach HEAD
printf 'damaged-work\n' >"$case_dir/wt/orphan"
git -C "$case_dir/wt" add orphan
git -C "$case_dir/wt" commit -q -m "unmerged commit of a damaged worktree"
damaged_sha=$(git -C "$case_dir/wt" rev-parse HEAD)
damaged_git_dir=$(git -C "$case_dir/wt" rev-parse --absolute-git-dir)
rm "$case_dir/wt/.git"
ok "damaged-detached: dry run marks UNREADABLE" grep -q 'UNREADABLE' < <(
  cd "$case_dir/repo" && "$SCRIPT"
)
out=""
rc=0
out=$(cd "$case_dir/repo" && TMPDIR="$case_dir/tmp" "$SCRIPT" --confirm 2>&1) || rc=$?
ok "damaged-detached: cleanup reports failure" test "$rc" -ne 0
ok "damaged-detached: files kept" test "$(cat "$case_dir/wt/orphan" 2>/dev/null || true)" = \
  damaged-work
ok "damaged-detached: git directory still names the commit" test \
  "$(cat "$damaged_git_dir/HEAD" 2>/dev/null || true)" = "$damaged_sha"

# --- intent-to-add files leave patches that still apply --------------------
# `git add -N` must not put the file in both patches, or the second fails.
new_case intent-to-add
printf 'staged\n' >"$case_dir/wt/a"
git -C "$case_dir/wt" add a
printf 'intended\n' >"$case_dir/wt/new"
git -C "$case_dir/wt" add -N new
ok "intent-to-add: cleanup saves and removes" confirm_cleanup
if [[ ! -d "$case_dir/wt" ]]; then
  ok "intent-to-add: restore" restore
  ok "intent-to-add: patches apply and recover the file" test \
    "$(cat "$case_dir/restored/new" 2>/dev/null || true)" = intended
  ok "intent-to-add: staged edit recovered" test "$(git -C "$case_dir/restored" show :a)" = staged
fi

# The same file deleted from disk must not leave a patch that cannot apply.
new_case intent-to-add-deleted
printf 'b1\n' >"$case_dir/wt/b"
printf 'intended\n' >"$case_dir/wt/new"
git -C "$case_dir/wt" add -N new
rm "$case_dir/wt/new"
ok "intent-to-add-deleted: cleanup saves and removes" confirm_cleanup
if [[ ! -d "$case_dir/wt" ]]; then
  ok "intent-to-add-deleted: restore" restore
  ok "intent-to-add-deleted: other edit recovered" test "$(cat "$case_dir/restored/b")" = b1
fi

if [[ "$fail" -ne 0 ]]; then
  exit 1
fi
echo "check-cleanup-branches: $case_count cases passed"
