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
# removed the worktree and reported a patch directory. Every case here is work
# the script can save, so a refusal is a failure.
confirm_cleanup() {
  local out rc=0
  out=$(cd "$case_dir/repo" && TMPDIR="$case_dir/tmp" "$SCRIPT" --confirm 2>&1) || rc=$?
  patch_dir=$(printf '%s\n' "$out" | sed -n 's/^Dirty worktree patches saved in: //p')
  [[ "$rc" -eq 0 && -n "$patch_dir" && ! -d "$case_dir/wt" ]] || {
    printf '%s\n' "$out" >&2; return 1
  }
}

# restore: rebuild the removed worktree from the saved patches into $case_dir/restored.
restore() {
  git -C "$case_dir/repo" worktree add -q --detach "$case_dir/restored" agent-main
  local patch
  for patch in "$patch_dir"/*.patch; do
    [[ "$patch" == *.index.patch ]] || git -C "$case_dir/restored" apply "$patch"
  done
  for patch in "$patch_dir"/*.index.patch; do
    [[ ! -e "$patch" ]] || git -C "$case_dir/restored" apply --cached "$patch"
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
  ok "staged-only: staged content recovered" test "$(cat "$case_dir/restored/a")" = staged
fi

# --- staged deletion whose file is kept on disk ------------------------------
# `git rm --cached` leaves the path out of the index but on disk, so `git diff`
# sees nothing; the index patch must still be saved.
new_case staged-delete-kept
git -C "$case_dir/wt" rm -q --cached a
ok "staged-delete-kept: setup is D a, ?? a" test "$(git -C "$case_dir/wt" status --porcelain)" = \
  "$(printf 'D  a\n?? a')"
ok "staged-delete-kept: cleanup saves and removes" confirm_cleanup
if [[ ! -d "$case_dir/wt" ]]; then
  ok "staged-delete-kept: index patch saved" test -s "${patch_dir}"/*.index.patch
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
# A tar wrapper that records every call that writes an archive file (-cf to
# anything but stdout): the refusal has to come before any such call.
real_tar=$(command -v tar)
mkdir "$case_dir/bin"
printf '%s\n' '#!/usr/bin/env bash' \
  "[[ \"\$1\" == -cf && \"\$2\" != - ]] && echo \"\$2\" >>\"$case_dir/tar-writes\"" \
  "exec \"$real_tar\" \"\$@\"" >"$case_dir/bin/tar"
chmod +x "$case_dir/bin/tar"
large_out=$(
  cd "$case_dir/repo" &&
    PATH="$case_dir/bin:$PATH" TMPDIR="$case_dir/tmp" CLEANUP_BRANCHES_IGNORED_MAX_BYTES=1000 \
      "$SCRIPT" --confirm 2>&1
) || true
ok "ignored-large: the size limit was what refused it" grep -q \
  'CLEANUP_BRANCHES_IGNORED_MAX_BYTES' <<<"$large_out"
ok "ignored-large: no archive written before the refusal" test ! -e "$case_dir/tar-writes"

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
  patch_dir=$(printf '%s\n' "$out" | sed -n 's/^Dirty worktree patches saved in: //p')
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
  'Not saving rebuildable build output (CACHEDIR.TAG): .*/wt/target$' <<<"$out"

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
limited_cleanup 0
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
limited_cleanup 0
ok "invalid-tags: worktree removed" removed_cleanly
if [[ ! -d "$case_dir/wt" ]]; then
  ok "invalid-tags: every directory archived" test "$(archive_members | grep -c notes)" -eq 3
fi

# --- control: plain staged and unstaged edits stay one patch ----------------
new_case plain
printf 'a1\n' >"$case_dir/wt/a"
git -C "$case_dir/wt" add a
printf 'b1\n' >"$case_dir/wt/b"
printf 'new\n' >"$case_dir/wt/c"
ok "plain: cleanup saves and removes" confirm_cleanup
if [[ ! -d "$case_dir/wt" ]]; then
  ok "plain: single patch" test "$(ls "$patch_dir" | wc -l)" -eq 1
  ok "plain: restore" restore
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

if [[ "$fail" -ne 0 ]]; then
  exit 1
fi
echo "check-cleanup-branches: $case_count cases passed"
