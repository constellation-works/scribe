---
type: guide
summary: Repository layout, local and CI gate targets, formatter tools, npm package checks, and background for scribe contributors.
created_date: 2026-12-09
updated_date: 2027-01-01
reader: a contributor making a change to scribe
question: where are the files, what checks do I run, and what tools do those checks need?
---

# Developing scribe

Run `make ci-fast`, `make ci-lint`, `make check-bin`, and `make goldens` from the repository root after editing crates under `crates/`, plugins under `plugin/`, or gates under `scripts/`.

This page is for contributors. The [documentation](README.md) is for people who use scribe, [CONTRIBUTING.md](../CONTRIBUTING.md) lists prerequisites, and [AGENTS.md](../AGENTS.md) holds the rules every change follows.

## Contents

- [Run the checks](#run-the-checks)
- [GitHub CI behavior](#github-ci-behavior)
- [Repository layout](#repository-layout)
- [Checks for the npm package](#checks-for-the-npm-package)
- [The timer's job with a real service manager](#the-timers-job-with-a-real-service-manager)
- [Documented command checks](#documented-command-checks)
- [How the structure fixtures work](#how-the-structure-fixtures-work)
- [Where this repository came from](#where-this-repository-came-from)

## Run the checks

Run the local gates from the repository root:

```sh
make ci-fast
make ci-lint
make check-bin
make goldens
```

Each Makefile target covers one slice of CI:

| Target | What it runs |
| --- | --- |
| `make ci-fast` | `fmt-check`, `structure`, `readme-links`, `docs-index-check`, `feature-board-check`, and `standards-check`. Checks Rust, Python, and shell formatting, but builds no scribe crate; compiles the Clippy and rustc gate fixtures. |
| `make ci-lint` | `clippy -D warnings` across the workspace, plus `cargo-deny` supply-chain checks. |
| `make check-bin` | `cargo check --locked -p scribe --bin scribe`: the binary alone, with production features only. |
| `make test` | `cargo nextest` when installed, else `cargo test`, followed by doctests. |
| `make goldens` | Compares `--help` and CLI output goldens (saved expected outputs) against the built binary. |
| `make goldens UPDATE=1` | Regenerates the golden files after an intended surface change. |
| `make docs-index` | Regenerates [docs/INDEX.md](INDEX.md) from document frontmatter. |
| `make feature-board` | Regenerates [docs/design/FEATURES.md](design/FEATURES.md) from feature overview frontmatter. |
| `make standards-check` | Runs `docs/standards/check.sh` against the vendored standards. |
| `make validate-plugin` | Runs `claude plugin validate plugin/claude-code`. A local release-preparation step ([RELEASING.md](../RELEASING.md) step 4), not part of `make ci`: it needs the `claude` program on `PATH` and fails with a clear message when the program is missing. |
| `make ci` | Runs `ci-fast`, `ci-lint`, `check-bin`, `test`, and `goldens`, matching CI. |

`clippy` is required, not optional. A missing component fails `make ci-fast` and `make ci-lint` rather than skipping (STD-04 R10); install it with `rustup component add clippy`.

`make check-bin` builds only the `scribe` binary target, with production features, so the dev-dependencies stay out and their `test-support` features are not unified into `scribe-core`. The gates that compile scribe also build test targets, where those dev-dependency features are on: `make ci-lint` (`clippy --all-targets`), `make test` and `make goldens`. `make ci-fast` builds no scribe crate.

Without this check, binary code that names something public only under `test-support` passes `ci-lint`, `test` and `goldens` and fails first at a release build or `cargo install`. CI reaches it through `make ci` (`.github/test-cost.sh` runs that target), so no workflow change is needed.

`cargo-deny`, `cargo-nextest`, `ruff`, and `shfmt` are optional locally: the Makefile warns and skips or falls back. CI installs them at pinned versions; it runs Ruff through `uvx` and installs `shfmt`. A missing tool fails in CI.

The tests of one of Scribe's own confined provider runs need a machine that can confine: Bubblewrap with unprivileged user namespaces on Linux, `sandbox-exec` on macOS. Where the machine cannot, each such test prints `SKIPPED` and passes locally. With `CI=true` it fails instead, so a hosted run cannot pass without having confined a run (STD-04 R10).

`make fmt-check` also checks Python and shell scripts (STD-12 R3): `ruff format --check` with [ruff.toml](../ruff.toml) and `shfmt -d` with [.editorconfig](../.editorconfig). CI uses `uvx ruff@0.17.6` and `shfmt` 3.15.0. `make fmt` rewrites the files. Set `RUFF` or `SHFMT` to use another command.

## GitHub CI behavior

For a pull request or an `agent-main` push, Linux CI skips compilation when the entire diff qualifies under [the prose allowlist](../.github/ci_docs.py). Examples include design notes, the documentation index and Markdown pages directly under `wiki/`. The check inspects both sides of moves and rejects binary files, symlinks and executable modes.

This shortcut runs `make doc-updated-date readme-links docs-index-check feature-board-check standards-check`. The full `make structure` gate also runs [the date check](../scripts/check-doc-updated-date.py). Both paths compare the checkout with the pull request base or the branch tip before the push, covering all commits in the push.

A manual run or a push that creates a branch has no previous tip, so a clean checkout uses the merge base with `agent-main`. That comparison is empty when the checkout is already at the integration tip.

The gate checks changed Markdown files at the repository root and under `docs/`, excluding vendored `docs/standards/`. Files under `wiki/` are outside its scope.

[STD-09 §R29](standards/STD-09-project-docs/STD-09.md) requires both `created_date` and `updated_date` in `YYYY-MM-DD` format on every project document with YAML frontmatter. Add both when creating a page. The target enforces only part of this rule.

- For a new path or a base version missing either date key, the check only flags the legacy keys `created`, `updated` and `last_updated`. A new page with frontmatter but no dates passes.
- If the same path already had both keys at the base, the check also requires both to remain, preserves `created_date` and rejects an invalid or earlier `updated_date`. The comparison ignores the `updated_date` and `last_validated` frontmatter lines.
- When content changes and `updated_date` equals the base date, the gate compares that date against the content-edit day rather than the runner's UTC day. Same-day edits keep that date even when verification runs after UTC midnight.

| Situation | Content-edit day source | Limitation or fallback |
| --- | --- | --- |
| Committed change in `base..HEAD` | Latest recorded author calendar date (`%aI`) among commits changing non-ignored content. | Ignores later metadata-only commits and `CommitDate` from rebases or delayed merges. |
| Clean merge or 3-way auto-merge | Skips merge commits whose combined diff (`diff-tree --cc`) adds no content. | Still checks manual conflict resolutions that introduce non-ignored content. |
| Squash merge preserving author date | Uses the squash commit's recorded `%aI` date. | Only applies when the integrating tool preserves the branch commit's author date (not GitHub's default squash merge). |
| GitHub squash merge | Records the merge time as both `%aI` and committer date, discarding branch commits (so `#1707` passed within its author-local day). | A same-day re-edit squash-merged on a later author-local day passes the PR run and fails the `agent-main` push run. |
| Commit with no usable parent | Counts its `%aI` author date as an edit date. | Covers a parentless or shallow-boundary commit and a commit whose parent is unavailable or binary, so a metadata-only shallow tip can fail. |
| Uncommitted edit | Falls back to `--today` (defaulting to today in UTC). | Also used when `git log` fails or finds no content-changing commit with a parseable `%aI` date. |

Because GitHub squash merges record the merge time as `%aI`, a re-edit of a document already dated the edit day at base passes the PR run but fails the `agent-main` push run with `stale updated_date` when squash-merged on a later author-local day. Before merging, bump `updated_date` to the merge day, or integrate with a rebase or merge commit that keeps the branch commit's author date.

If such a merge has already landed and failed the push run, bump `updated_date` in a follow-up commit.

A push needs a successful run of the same workflow at the previous branch tip to qualify. Missing evidence keeps the full push checks. Manual runs keep full coverage. Before tagging, dispatch full CI on the exact release commit.

The README, guides under `docs/guide/` and tested design inputs still run `make ci`. These inputs include the architecture spec (crate paths), store spec (store-format markers), `catchers.md`, the design overview `2_design.md`, `docs/README.md`, the glossary (provider names) and the design entry template (a `check-gate.sh` fixture).

[CI](../.github/workflows/ci.yml) reports `ci (macos-latest)` as skipped on branch pushes and ordinary pull requests. Add the `mac-ci` label to a release-prep PR or to check a Mac-specific change. Labels alone start no jobs. Push to the labeled PR or reopen it to run both jobs. For an immediate check, dispatch CI on the branch.

For a release, [dispatch CI on a temporary tag](../RELEASING.md#5-merge-the-release-prep-pr) at the exact merged commit and wait for both full jobs to succeed. A skipped macOS job provides no release evidence. The separate release-binary workflow still filters pull requests for packaging inputs, so a source-only change may first run its four-target build matrix at tag time.

To check Windows compilation, open [Windows compile](../.github/workflows/windows-compile.yml) in GitHub Actions and choose **Run workflow**. It runs `cargo check` for all workspace targets on `windows-latest` with `x86_64-pc-windows-msvc`. Download the `windows-compile` artifact from the run summary for the compiler log, even when the check fails. This manual check does not gate pull requests or releases.

## Repository layout

[ARCHITECTURE.md](../ARCHITECTURE.md) gives the crate layers and dependency rules. The top of the tree holds:

| Path | What it holds |
| --- | --- |
| `crates/scribe/` | The `scribe` binary crate. |
| `crates/scribe-core/` | Subject apps, runtime ports, and host composition. |
| `crates/scribe-store/` | `scribe.db`, repositories, and record contracts. |
| `crates/scribe-tools/` | Transcript, marker, payload, and window functions for hooks and activities. |
| `plugin/claude-code/` | Claude Code hooks and the `/scribe` command. |
| `plugin/codex/` | Codex plugin. |
| `plugin/antigravity/` | Native Antigravity plugin and hook wrapper. |
| `plugin/.orbit-plugin/` | Canonical Orbit plugin. |
| `plugin/orbit-codex/` | Generated Orbit plugin with additional Codex path settings. |
| `npm/` | npm proxy that downloads and verifies a release binary. |
| `skills/scribe/` | Canonical agent skill, embedded by `scribe init`. |
| `docs/design/0-scribe/` | Product design, decisions, and specifications. |
| `scripts/` | Gates run by `make ci-fast` (structure, links, docs index, feature board) plus install, sync, and cleanup scripts. |

## Checks for the npm package

The [npm package](../npm/README.md) has its own checks that need Node and npm and are not part of `make ci`:

| Command | What it checks |
| --- | --- |
| `npm test --prefix npm` | Runs the npm package fixture tests. |
| `scripts/smoke-npm-install.sh --local-package-check` | Packs the package and drives it offline with a fixture binary. |
| `scripts/smoke-npm-install.sh --local-binary-check target/release/scribe` | Packs and drives the package offline with a built release binary. |

The `smoke npm install` workflow runs the first two checks on pull requests that change the package, and verifies a published version on request. See [Releasing](../RELEASING.md#publish-to-npm) for publication.

## The timer's job with a real service manager

No test of `make ci` loads the timer's job: each asks a stand-in for the service manager. `scripts/timer-real-load.sh target/release/scribe` loads it with the real launchd or systemd, as an installed scribe on a throwaway store with a shell script in the provider's place, and removes everything again. It refuses to start anywhere but a GitHub-hosted runner's own account (`scripts/tests/check-timer-real-load.sh`, part of `make structure`), so do not try it on your machine.

For pull requests that change the timer's files, `timer real load` checks Linux and adds macOS with the `mac-ci` label. Manual dispatch runs both. [The worker's design](design/worker/2_design.md) says what the runs showed.

## Documented command checks

Every line starting with `scribe ` in the root [README](../README.md), [guide](guide.md), and [guide pages](guide/README.md) is parsed by `every_documented_command_line_parses` (`crates/scribe/src/tests/cli.rs`), alongside `--help` examples. Keep every documented command line a real, parseable command.

## How the structure fixtures work

`make ci-fast` runs `make structure`, which executes fixture test scripts without building the Scribe crates. The `scripts/check-script-style.py` gate checks script style not covered by the formatters: one-letter names (STD-12 R2), blank lines around Python functions and classes and before shell functions (R4), and the 100-character width rule (R5).

For R5, a line consisting of one string literal or a comment holding one URL is exempt. Python in a shell script's heredoc is checked as Python for these rules when a Python command on the same line reads a quoted delimiter, such as `<<'PY'`.

### Gate fixtures (`scripts/tests/check-gate.sh`)

Clippy boundary fixtures run `cargo clippy` and require the `clippy` component. They first fetch the locked kit dependencies, so a cold Cargo cache needs network for that step; CI installs `clippy` with its pinned toolchain.

Terminal-guard alias-scoping fixtures compile with `rustc --edition=2024 --emit=metadata` and need only `rustc`. Neither group builds the Scribe crate; `scripts/tests/check-gate.sh` holds the individual cases.

### Install-target fixtures (`scripts/tests/check-make-install.sh`)

The `make install` checks compile a one-file fixture crate named `scribe`, not the Scribe crate itself.

### Branch-cleanup fixtures (`scripts/tests/check-cleanup-branches.sh`)

This script builds scratch repositories and verifies `make cleanup-branches` and `make cleanup-branches CONFIRM=1`. The script, [`scripts/cleanup-branches.sh`](../scripts/cleanup-branches.sh), is a byte-for-byte copy of Canon's: report a fault in it to Canon and take the repaired file, rather than editing this copy. Its `--help` is the full contract. The points that matter here:

- Uncommitted changes are saved before a dirty worktree is removed: staged changes (`HEAD` to index) go into a `.staged.patch`, and unstaged and untracked changes go into a `.patch`, in a backup directory created outside every selected worktree and reported on the `Worktree backups saved in:` line.
- Ignored files are archived beside the patches as `.ignored.tar`. Directories holding a valid `CACHEDIR.TAG` (a cache-directory marker that Cargo writes in `target/`) are reported as build output and not saved; a `target` directory without a valid tag counts as user data.
- Cleanup keeps a worktree whose uncommitted changes or saveable ignored files cannot be saved, or whose `.ignored.tar` would exceed `CLEANUP_BRANCHES_IGNORED_MAX_BYTES` (default `268435456`; must be a positive byte count, so `0` is refused). Writing is capped at one byte past the limit and the partial archive is removed on refusal.
- Unmerged commits of removed worktrees (including detached worktrees, and missing worktrees whose registration is about to be pruned) and deleted local branches are pinned under `refs/cleanup-backups/<run>/` and reported before removal so they can be restored with `git branch <name> <ref>`; a worktree or branch whose tip cannot be pinned is kept.
- Tracked edits hidden by `skip-worktree` or `assume-unchanged` (and deletions of files marked only `assume-unchanged`) cannot be captured by a patch: the dry run marks the worktree `HIDDEN_EDITS` and `--confirm` keeps it. An absent `skip-worktree` file is a sparse checkout, not an edit.
- Each selected worktree is rechecked against Git's current registration before saving and again right before removal; one whose registration, checked-out branch or pinned `HEAD` commit (detached or on a branch) changed is kept.
- A worktree whose directory is missing is inspected and pruned on its own, after its unmerged tip is pinned; the dry run marks it `MISSING`. A directory without a valid `.git` link to its own git directory is marked `UNREADABLE` and kept with that git directory. A locked worktree, present or missing, is marked `LOCKED` and kept without writing backups.
- Removable selected worktrees nested inside another are backed up and removed first. A selected worktree that still contains a registered worktree is kept; the dry run marks it `CONTAINS_DAMAGED`, `CONTAINS_PRIMARY`, `CONTAINS_INVOKING`, `CONTAINS_PROTECTED` or `CONTAINS_KEPT`.
- A branch that a kept worktree holds, checked out or through an in-progress rebase or bisect, is kept; the dry run marks it `IN_KEPT_WORKTREE`, also when it cannot establish whether a worktree holds it. The dry run marks a worktree whose backup cannot be saved `UNSAVABLE`.
- Submodule content is never saved: a worktree, present, damaged or missing, is kept when a submodule holds files (including hidden edits) or commits that removal would lose.

## Where this repository came from

This repository was created from the constellation Rust CLI template, either via GitHub's "Use this template" on `constellation-works/rust-cli-template` followed by `scripts/init.sh <name>`, or inside the constellation umbrella via `operations/scripts/new-rust-cli.sh`.

The template's note example was replaced by scribe's domain. The structure, gates, and tests follow the adopted standards (STD-01 CLI surface, STD-02 Rust architecture, STD-03 concurrency and process safety, STD-04 testing and verification, STD-05 security boundaries), vendored under [docs/standards/](standards/README.md).
