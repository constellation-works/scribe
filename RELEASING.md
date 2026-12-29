---
type: guide
summary: How to prepare a scribe release, check its security review coverage, tag, verify and promote it, publish @orbit-tools/scribe to npm, and handle hotfixes.
created_date: 2026-11-29
updated_date: 2026-12-29
last_validated: 2026-12-13
---

# Releasing scribe

How to cut a scribe release. Release preparation (steps 1–7) is ordinary work an authorized task can do. Tagging, publishing and promoting to `main` (steps 8–11) and [publishing to npm](#publish-to-npm) belong to Daniel alone; an agent never runs them.

## Branches

- `agent-main` is the development branch. Releases are prepared and tagged here.
- `main` is the production branch. It receives only release promotions and hotfixes.
- Every release ends with a pull request that merges the tagged `agent-main` commit into `main` with a merge commit, never a squash or rebase, and a check that `main` holds exactly that tree.

## Versioning

Pre-1.0 semver, `0.<minor>.<patch>`. A breaking change bumps minor (`0.3.1 → 0.4.0`); anything else bumps patch (`0.3.0 → 0.3.1`). The first release was `0.3.0`; the current workspace version is in `Cargo.toml`.

**Breaking:**

- Removing or renaming a CLI command, flag or possible value.
- Changing a `--json` field, the list envelope, or the piped output shape: the tab-separated lines the default `--format auto` writes when stdout is not a terminal ([STD-01 §R9](docs/standards/STD-01-cli-surface/STD-01.md), and [§R10](docs/standards/STD-01-cli-surface/STD-01.md) for machine output).
- A store format or SQLite migration that an older build cannot read (`FORMAT` in [codec/mod.rs](crates/scribe-store/src/codec/mod.rs), or a migration in [driver/sqlite/schema/](crates/scribe-store/src/driver/sqlite/schema/mod.rs)).
- A change to the plugin hook payload, the Orbit plugin tool schemas under `plugin/`, or the CLI calls they make, that an installed older plugin cannot absorb.
- Rejecting a `config.toml` key or value that was valid before.
- Removing a shipped tag, skill or Orbit routine.

**Not breaking:** internal refactors, new optional fields and flags, new tags, wording changes in help and prose, and rejecting input that was already invalid by spec. When in doubt, ask Daniel; do not promote a change to breaking on your own.

## Release checklist

### 1. Survey the merged work

```sh
git fetch origin --tags
git log v<prev>..HEAD --pretty='%h%x09%s' --no-merges   # first release: git log --no-merges
git log v<prev>..HEAD --pretty='%s' --no-merges | grep -oE '\[ORB-[0-9]+\]' | sort -u
```

Use the last tag whose version files match it. Wait until in-flight feature work has landed, or Daniel says the queue is settled. List the breaking candidates from the definition above and have Daniel confirm them; the bump follows his answer.

### 2. Compile `CHANGELOG.md`

Task work never edits `CHANGELOG.md` ([AGENTS.md](AGENTS.md)). A release-preparation task Daniel authorizes (tagged `release`, titled `Prepare … v<X.Y.Z>`) compiles it:

- Rename the content of `## Unreleased` into `## <X.Y.Z> - <YYYY-MM-DD>` (the planned tag date) and keep an empty `## Unreleased` heading above it (STD-09 §R18).
- Under it, `### Breaking` (minor bumps and the first release; one line each, ending in its migration as `X -> do Y`, STD-09 §R19) and `### Highlights` (3 to 6 user-facing items). Sections released before 0.4.0 keep their older headings.
- It is a short consumer-facing note, not a commit log. Entries carry no tracker ids: the project site's build refuses a page that has one, so keep them out of headings, lists and prose.
- Released sections are frozen; never reflow them.

### 3. Align versions

`Cargo.toml` `[workspace.package].version` is the source. Every other file carries the same version:

| File | Field |
|---|---|
| `Cargo.toml` | `[workspace.package].version` |
| `Cargo.lock` | the four `scribe*` packages; run `cargo update --workspace`, which must move no third-party crate |
| `npm/package.json` | `version`; it names the release tag the npm package downloads from |
| `plugin/antigravity/plugin.json` | `version` |
| `plugin/claude-code/.claude-plugin/plugin.json` | `version` |
| `plugin/codex/plugin.json` | `version` |
| `plugin/.claude-plugin/marketplace.json` | the plugin entry's `version` |
| `plugin/.orbit-plugin/plugin.yaml` | `version` |
| `plugin/orbit-codex/.orbit-plugin/plugin.yaml` | `version` (generated; see `scripts/sync-orbit-package.py`) |

Check for drift before committing:

```sh
python3 scripts/check-release-version.py
```

The gate compares each version in the Cargo.lock and manifest rows above with `[workspace.package].version` for exact equality. It prints `release-versions: ok` only when every one matches. A missing key, an unreadable file, a different value or a prefix match such as `0.3.01` fails, and the diagnostic names the file or lockfile package. Its regression cases are in `scripts/tests/check-release-version.sh`. `make ci-fast` runs both.

`plugin/orbit-tool-sets.yaml` records the Orbit plugin's tool contract for each version: the tool names, each tool's declaration (every field but `name` and `description`; for `input_schema` and `output_schema`, the `$ref` and the SHA-256 of the parsed JSON schema it names) and the tool names its jobs and activities call. A task that changes that contract, including a tool's schema document, bumps the version in every file above and adds an entry for the new version; the plugin tests (`make test`) fail when the manifest's tool contract differs from the entry for its version. Before release, fetch all tags and run `cargo test --locked -p scribe --test plugin released_tool_sets_match_tagged_packages -- --ignored` (the test is ignored in a plain run, which reports it skipped); CI and the release build run this check against both packages in each release tag. Never edit the entry of a released version. Without the bump, an installed plugin of that version looks current while its routines call tools the updated binary no longer serves, or serves with another schema.

Leave other `0.X.Y` strings alone.

### 4. Run the validation gate

```sh
make ci          # ci-fast, ci-lint, check-bin, test, goldens
sh docs/standards/check.sh
```

`make ci` includes `standards-check`, `fmt-check`, `readme-links` and the feature-board check. After a help or output change, review `make goldens UPDATE=1` as a contract change.

### 5. Merge the release-prep PR

Open the release-prep PR against `agent-main` and merge it. Before tagging, the exact merged commit on `agent-main` needs two completed, green results: `ci (ubuntu-latest)` from a full run, not the documentation-only subset, and `ci (macos-latest)`. A result for the pull request's head commit counts only when that commit is the merged commit. Do not tag before both are complete and green.

The pull request's own `ci (macos-latest)` job may be skipped. The `changes` job skips it on a pull request to any branch, including `agent-main`, only when that job succeeds and its `portable` output is `true`. That output is `true` when the `scope` step's `docs` output is `true`, which holds when the whole diff qualifies under the docs allowlist of [ci_docs.py](.github/ci_docs.py), including Markdown directly under `wiki/` such as `wiki/Home.md`. Otherwise every changed path must be portable under the `detect` step in [ci.yml](.github/workflows/ci.yml): Markdown at the repository root, directly under `npm/`, or anywhere under `docs/`, or a core source or test Rust file that `detect` admits, with no risky term. A pull request that pairs a `wiki/` page with any path outside the `ci_docs.py` allowlist fails the `scope` check, and `detect` does not admit `wiki/` pages, so its macOS job runs. A release-prep pull request that changes a version file from step 3, such as `Cargo.toml`, `Cargo.lock`, `npm/package.json` or a plugin manifest, is outside both allowlists, so its macOS job runs. A skipped pull-request macOS job does not stand in for the merged commit's result.

A push to `agent-main` skips `ci (macos-latest)` only when all of these hold: the `changes` job succeeds; the previous `agent-main` tip has a successful push run of `ci.yml`, which the `previous` step checks; and every changed path is a prose document accepted by the docs allowlist of [ci_docs.py](.github/ci_docs.py) and is not in that script's `TESTED` set. The allowlist covers `docs/design/**/*.md`, `docs/INDEX.md`, `docs/README.md`, `docs/development.md` and Markdown directly under `wiki/` (`wiki/[\w.-]+\.md`, such as `wiki/Home.md`); `docs/README.md` is in `TESTED`, so it cannot qualify. Push runs never reach the `detect` step, so the Markdown and Rust allowlists do not apply to them: a push that changes `RELEASING.md`, `CHANGELOG.md` or any Rust file runs macOS. The same push also narrows Linux to the documentation checks when its diff qualifies, which does not verify the build or tests. After merge, the macOS job for a branch push shares the `native-ci-<ref>` concurrency group, which keeps only one run in progress and one pending. A newer push can replace and cancel the pending run, so a later green branch run does not prove macOS passed for this commit ([GitHub concurrency behavior](https://docs.github.com/en/actions/how-tos/write-workflows/choose-when-workflows-run/control-workflow-concurrency)).

If the merged commit has no completed macOS result, or its Linux job ran only the documentation checks, dispatch CI against a temporary tag pointing to that SHA. A manual run bypasses the change classifier, so both jobs run their full checks on the pinned commit. `workflow_dispatch` uses the commit at its selected branch or tag ref ([GitHub event reference](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows)), so the tag pins the requested commit even if `agent-main` has advanced:

```sh
set -eu
sha=0123456789abcdef0123456789abcdef01234567 # replace with the full merged commit SHA
tag="ci-exact-${sha}"
git tag "$tag" "$sha"
git push origin "refs/tags/$tag"
gh workflow run ci.yml --ref "$tag"
```

Wait for that CI run and verify its commit SHA matches `$sha`, and that both `ci (ubuntu-latest)` and `ci (macos-latest)` completed successfully. Remove the temporary tag after recording the result with `git push origin --delete "$tag"` and `git tag -d "$tag"`. A raw SHA or the current `agent-main` ref is not a substitute for the pinned tag when the branch has moved.

### 6. Check security review coverage

Tag only a candidate that completed security reviews cover without a gap from a verified baseline. Green CI, delivery code reviews and QA sweeps are not security coverage. An independent scan is recorded on its own and fills no gap.

- **Candidate:** the full merged commit SHA from step 5. The check covers that commit and no other.
- **Verified baseline:** the candidate of the previous release whose check passed, as recorded on its release-preparation task. When there is none, or it is not an ancestor of the candidate, only a full review covers the candidate: one security review of its whole tree.
- **Ledger:** one line per completed security review, `<from-exclusive> <through-inclusive> <review>`, or `full <commit> <review>` for a full review, which covers that commit and its history. A review counts only when it records its exact base and head, the trust boundaries the changes touch, evidence or an explicit gap for each applicable guarantee, and its decision. Scribe's boundaries are those [SECURITY.md](SECURITY.md) scopes: store authority and privacy, redaction, filesystem containment, installer and update provenance, commands the CLI renders for a user to run, and model-derived context that hooks inject into later sessions. Leave out a skipped, failed, unfinished or superseded review; its commits stay unreviewed.
- **Review checks by failure class:** a review whose range touches one of these surfaces records evidence or an explicit gap for its check. Each class comes from a published advisory or from a fix already public on `agent-main`; add a class when a fixed finding is disclosed (STD-05 R30).
  - *Commands rendered for a person or agent to run* (hook and skill suggestions, update and recovery text): every value from outside the program, such as a project name or path, renders as one literal argument in the intended shell, or stays out of the runnable command. Test awkward names through a real POSIX shell. STD-05 R28, R26.
  - *Installer and update code* (the bootstrap script, npm install and first use, npm-owned upgrades): no downloaded code runs, package lifecycle scripts included, before it is authenticated against a trust anchor not taken from the same download, and a failed verification stops. Check every entry point and every printed recovery path. STD-05 R29, R23.
  - *Signed release identity:* the signed list binds the exact tag and each artifact's name and digest, and every verifier refuses a missing, repeated, ambiguous or other-version entry before replacing anything. STD-16 R12, STD-05 R29.
  - *Generated context read by later sessions:* model- or agent-written text injected at session start stays framed as untrusted data with its delimiters neutralized, in every provider's hook output, and carries no instruction or approval authority. STD-05 R27, R26.
  - *Transcript provenance:* only lines the origin guard admits count as the user's own words, in every consumer of the parse. STD-05 R27, R26.
  - *Redaction before storage and model input:* live secret values and credential shapes within the documented [redaction scope](SECURITY.md#known-limits) are masked before text is shortened, compared, stored or sent to a model; parse and provider errors pass through the same redactor; an unset name in `[redact] env` stops the command. STD-05 R13, R14.
  - *Project enrolment:* `scribe update` runs `init` only for projects the user's own data directory records. A receipt or any other file committed in a repository never enrols it. STD-05 R1.
  - *Release signing and version choice:* the signing key reaches only the signing step, in the protected `release` environment and behind the branch-ancestry gate, and `scribe update` without `--version` refuses an older release. STD-05 R12, R23, R29.
  - *Files and identity Scribe did not create:* reads of workspace and host metadata are bounded and follow no final symlink; a transcript is checked for owner and mode on the open handle, and refused when others can write it; an agent write cannot claim a reserved author name. STD-05 R1, R6–R9.
  - *Directories a person names for output* (`scribe export <dir>`): an existing directory is accepted only when it is empty, this user's and owner-only. The check runs on the directory that is written to, whatever the spelling: `..`, a trailing slash or a link never leads around it. A new directory is made owner-only in one step that fails if anything is already there. Rules a macOS folder passes on to new files stay a documented [limit](SECURITY.md#known-limits). STD-05 R6–R9.
  - *Provider-bound session windows:* with `session_provider_only` on, Scribe names a crew for the transcript's provider and leaves other providers' transcript text, recorded statements, topics, terms and `now` items out of the window's request. Orbit 0.61.0 and later refuse a crew that runs on another provider. The compatibility requirements and the exception for linked sessions' titles and summaries are in [SECURITY.md](SECURITY.md#known-limits). STD-05 R26.
  - For each fixed finding, name the public-boundary regression test for each entry point, and show that it fails on the pre-fix revision and passes on the fix. STD-05 R30.
- **Scope:** every commit counts, whether it landed by pull request, by direct commit or from an advisory's private fork, whose merge skips pull-request review and CI. Every changed path counts, including `install.sh`, `npm/`, `plugin/`, `skills/`, `scripts/` and `.github/`, not only `crates/`.
- **Privacy:** keep the ledger as an artifact on the release-preparation task, never in the repository, a pull request or a CI log. A review can cite a finding that is not yet disclosed. The guard prints only commit IDs.

Set the inputs:

```sh
set -eu
candidate=0123456789abcdef0123456789abcdef01234567 # the full merged commit SHA from step 5
baseline= # the verified baseline commit; leave empty when there is none
ledger=/path/to/coverage.txt # the ledger, kept outside the checkout
```

Then the guard. Run both blocks together as one script with `sh`, not in an interactive shell, since the guard exits on failure:

```sh
work=$(mktemp -d)
trap 'rm -r "$work"' EXIT
while read -r from through _ || [ -n "$from" ]; do
  [ -n "$from" ] || continue
  if ! git merge-base --is-ancestor "$through" "$candidate"; then
    echo "not counted: review head $through is not on the candidate" >&2
    continue
  fi
  if [ "$from" = full ]; then
    git rev-list "$through"
  else
    git merge-base --is-ancestor "$from" "$through" ||
      { echo "review base $from is not an ancestor of $through" >&2; exit 1; }
    git rev-list "$from..$through"
  fi
done <"$ledger" >"$work/reviewed"
if [ -n "$baseline" ] && git merge-base --is-ancestor "$baseline" "$candidate"; then
  range="$baseline..$candidate"
else
  echo "no verified baseline on the candidate's history: only a full review covers it" >&2
  range=$candidate
fi
git rev-list "$range" >"$work/range"
sort "$work/range" >"$work/expected"
sort -u "$work/reviewed" >"$work/covered"
comm -23 "$work/expected" "$work/covered" >"$work/missing"
if [ -s "$work/missing" ]; then
  echo "security review coverage incomplete; unreviewed commits:" >&2
  cat "$work/missing" >&2
  exit 1
fi
echo "security review coverage complete: $range"
```

It prints `security review coverage complete` only when a reviewed range on the candidate's history holds every commit in the range. Otherwise it names the unreviewed commits: have them reviewed, add their lines and run it again. Then confirm on the task that no release-blocking finding from these reviews is still open. Record the verdict, the baseline, the candidate and the ledger on the release-preparation task; once tagged, the candidate is the next release's verified baseline.

**An advanced head reopens the check.** The verdict holds only for `$candidate`. When the commit to tag changes, because the release gains a commit or `agent-main` moves and the release should include it, repeat step 5 for the new commit and this step with it as the candidate. The commits after the old candidate need their own reviewed ranges. The guard does not count a reviewed range whose head is not on the candidate's history, such as one that reaches past it: a later fix can hide the state the tag ships.

`scripts/tests/check-release-promotion.sh` runs this guard on local fixture graphs.

### 7. Hand off to Daniel

Report the proposed version, what ships, the breaking changes and the coverage verdict with its candidate SHA. Stop here; the rest is Daniel's.

### 8. Tag and automatic publication (Daniel only)

Tag the candidate whose coverage check passed in step 6, by its full SHA. Tagging any other commit reopens step 6.

```sh
git tag -a v<X.Y.Z> -m "scribe v<X.Y.Z>" <candidate>
git push origin v<X.Y.Z>
```

Tags are annotated. Never force-push a release commit or move a tag.

The tag push starts the `release binaries` workflow ([release.yml](.github/workflows/release.yml)). Its publish job runs in the protected `release` environment (see [Release environment](#release-environment)) and waits there after the build: check that the run is for the tag and candidate SHA you pushed, then approve the deployment under **Review deployments**. Wait for that run on the tag to finish green. Pull requests, manual `workflow_dispatch` runs and `main` merges never publish a release.

On an upstream `v*` tag push, the workflow runs all gates before publication:

- Checks released Orbit tool contracts (`released_tool_sets_match_tagged_packages`) and version parity (`scripts/check-release-version.py`).
- Builds locked native binaries for `aarch64-apple-darwin`, `x86_64-apple-darwin`, `aarch64-unknown-linux-gnu` and `x86_64-unknown-linux-gnu`, confirms `scribe --version` matches the tag, and smoke-tests `install.sh` offline against each candidate binary and checksum.
- Before it downloads or signs anything, refuses a tag whose commit is on neither `agent-main` nor `main` (`git merge-base --is-ancestor` against both fetched branches).
- Extracts the compiled `## <X.Y.Z>` section from `CHANGELOG.md` (`scripts/extract-release-note.py`), re-verifies all required assets (`install.sh`, `install.sh.sha256`, the versioned npm archive, four binaries and four `.sha256` sidecars), writes `scribe-checksums.txt` (`sha256sum` lines for `install.sh`, `scribe-npm-<version>.tgz` and the four binaries followed by one `# scribe-release <tag>` line), signs it and verifies the signature against the committed public key (see [Release signing key](#release-signing-key)), confirms the tag still points to the built commit, and automatically publishes the public GitHub Release with those notes and all thirteen assets.

A failed build or verification check publishes nothing. A retry refuses if a release already exists for the tag or if the release lookup fails, so published assets are never overwritten. The pull-request trigger in [release.yml](.github/workflows/release.yml) filters for packaging and release inputs and does not include ordinary `crates/**` or `Cargo.lock` changes; those changes may first exercise the four-target build matrix on the release tag. Fix any failure on `agent-main` and cut a new patch tag rather than moving a tag.

### 9. Verify the published GitHub Release (Daniel only)

After the tag workflow finishes green, verify the public release independently. Do not create or edit releases by hand. Check that it is public (`isDraft` is `false`) and holds:

- `install.sh` and `install.sh.sha256`;
- `scribe-<target>` and `scribe-<target>.sha256` for each of the four targets;
- `scribe-npm-<version>.tgz`, `scribe-checksums.txt` and `scribe-checksums.txt.sig`, thirteen files in all;
- compiled release notes matching the `## <X.Y.Z>` section of `CHANGELOG.md`;
- checksums that match the installer, npm archive and all four binaries:

  ```sh
  set -eu
  tag=vX.Y.Z # Replace with the exact published release tag.
  assets_dir=$(mktemp -d)
  trap 'rm -r "$assets_dir"' EXIT

  draft=$(gh release view "$tag" --repo constellation-works/scribe --json isDraft --jq .isDraft)
  test "$draft" = false
  gh release download "$tag" --repo constellation-works/scribe --dir "$assets_dir"

  if command -v sha256sum >/dev/null 2>&1; then
    checksum() { sha256sum; }
  elif command -v shasum >/dev/null 2>&1; then
    checksum() { shasum -a 256; }
  else
    echo "sha256sum or shasum is required" >&2
    exit 1
  fi

  # Match both the checksum and the installer in the tagged source tree.
  git show "$tag:install.sh" > "$assets_dir/tagged-install.sh"
  cmp "$assets_dir/tagged-install.sh" "$assets_dir/install.sh"
  test -s "$assets_dir/install.sh.sha256"
  actual=$(checksum < "$assets_dir/install.sh")
  test "${actual%% *}" = "$(cat "$assets_dir/install.sh.sha256")"
  echo "verified install.sh"

  # The signed list authenticates every payload digest below: verify its
  # signature against the tagged public key before trusting it.
  git show "$tag:release-signing.pub" > "$assets_dir/release-signing.pub"
  test -s "$assets_dir/scribe-checksums.txt"
  test -s "$assets_dir/scribe-checksums.txt.sig"
  openssl dgst -sha256 -verify "$assets_dir/release-signing.pub" \
    -signature "$assets_dir/scribe-checksums.txt.sig" \
    "$assets_dir/scribe-checksums.txt"
  # Require exactly one signed release tag. Older lists without a tag cannot
  # be used by these installers or updaters. Stop if the tag check fails.
  # Keep the signed original intact. macOS strict mode rejects comments.
  (
    cd "$assets_dir"
    awk -v tag="$tag" -v archive="scribe-npm-${tag#v}.tgz" '
      BEGIN {
        need[archive] = need["install.sh"] = 1
        need["scribe-aarch64-apple-darwin"] = need["scribe-x86_64-apple-darwin"] = 1
        need["scribe-aarch64-unknown-linux-gnu"] = need["scribe-x86_64-unknown-linux-gnu"] = 1
      }
      /^# scribe-release / { count++; valid = ($0 == "# scribe-release " tag); next }
      NF != 2 || !need[$2] || length($1) != 64 || $1 !~ /^[0-9a-f]+$/ ||
        $0 != ($1 "  " $2) { bad = 1; next }
      { need[$2] = 0; checked++; print }
      END { exit !(count == 1 && valid && !bad && checked == 6) }
    ' scribe-checksums.txt > payload-checksums.txt || exit 1
    if command -v sha256sum >/dev/null 2>&1; then
      sha256sum --check --strict payload-checksums.txt
    else
      shasum -a 256 --check payload-checksums.txt
    fi
  )
  archive="scribe-npm-${tag#v}.tgz"
  test -s "$assets_dir/$archive"
  awk -v file="$archive" '$2 == file { n++ } END { exit n != 1 }' "$assets_dir/scribe-checksums.txt"
  echo "verified scribe-checksums.txt"

  for target in aarch64-apple-darwin x86_64-apple-darwin aarch64-unknown-linux-gnu x86_64-unknown-linux-gnu; do
    asset="scribe-$target"
    binary="$assets_dir/$asset"
    checksum_file="$binary.sha256"
    if [ ! -s "$binary" ] || [ ! -s "$checksum_file" ]; then
      echo "missing release asset pair for $asset" >&2
      exit 1
    fi
    expected=$(cat "$checksum_file")
    actual=$(checksum < "$binary")
    actual=${actual%% *}
    test "$actual" = "$expected" || {
      echo "SHA-256 mismatch: $asset" >&2
      exit 1
    }
    echo "verified $asset"
  done
  ```

  Any missing pair, mismatch or difference from the tagged installer stops the check. The README's "Install without npm" block installs from this release; its Quick start installs through npm, which downloads this release's binary.

The release also carries `scribe-npm-<version>.tgz`. Verify its SHA-256 against the signed list before testing npm-owned upgrades. The npm package downloads them from the published release; publish it afterwards, as in [Publish to npm](#publish-to-npm). A Homebrew formula is deferred.

### 10. Promote to `main` (Daniel only)

Promote the tagged commit, never the `agent-main` tip:

```sh
git fetch origin &&
tag=v<X.Y.Z> &&
release=$(git rev-parse --verify "refs/tags/$tag^{commit}") &&
git merge-base --is-ancestor "$release" origin/agent-main &&
merge_tree=$(git merge-tree --write-tree origin/main "$release") &&
test "$merge_tree" = "$(git rev-parse "$release^{tree}")" &&
git push origin "${release}:refs/heads/promote/$tag"
```

Then `gh pr create --base main --head promote/v<X.Y.Z>` and merge it with **Create a merge commit**. The gate needs Git 2.38 or later. If it stops, nothing was pushed: a failed ancestor check means the tag is not on `agent-main`; a merge conflict must be resolved before promotion, and a clean tree mismatch means `main` holds content the release lacks, usually a hotfix to back-port first.

Confirm in the same session:

```sh
git fetch origin &&
tag=v<X.Y.Z> &&
promoted=$(git rev-parse --verify 'origin/main^2') &&
test "$promoted" = "$(git rev-parse --verify "refs/tags/$tag^{commit}")" &&
git merge-base --is-ancestor "$promoted" origin/agent-main &&
git diff --quiet "$promoted" origin/main &&
echo "promoted $promoted"
```

`promoted` must equal the tagged commit, and `origin/main` must hold its exact tree. Never force-push `main`, and never substitute a conflict-resolution commit for the tag.

### 11. Refresh operator machines (as needed)

```sh
make install && make update-plugins
```

Restart each harness afterwards.

## Release signing key

Every release publishes one signed checksum list, as Orbit does: `scribe-checksums.txt` (`sha256sum` lines for `install.sh`, `scribe-npm-<version>.tgz` and the four `scribe-<target>` binaries; the per-file `.sha256` sidecars stay for existing consumers) and `scribe-checksums.txt.sig`, a detached RSA PKCS#1 v1.5 signature over SHA-256 (`openssl dgst -sha256 -sign`). The publish job verifies the signature against the committed public key before creating the release, and `install.sh` and `scribe update` verify it before trusting any digest in the list. A release whose signature does not verify is refused, never installed. Releases before this scheme carry no signed list, so the current installer and updater refuse them; install those by hand only from a tag you have checked yourself.

- **Key ID:** `scribe-release-key-2` (a generation label, following Orbit's `orbit-release-key-N`).
- **Public key:** [`release-signing.pub`](release-signing.pub) at the repository root. The same PEM is embedded in `install.sh`, shipped separately as `npm/scripts/release-signing.pub`, and compiled into `scribe update` from the root file ([release.rs](crates/scribe-core/src/app/update/release.rs)). Keep both checked-in copies byte-identical to the root key.
- **Private key:** secret `SCRIBE_RELEASE_SIGNING_KEY_PEM` of the `release` environment on `constellation-works/scribe` (never a repository secret), a PEM private key whose public half is `release-signing.pub`. Only the signing step receives it. Bash passes it to OpenSSL on standard input and removes it from the exported environment before running any child process. One key per tool: Scribe's key signs only Scribe's releases, so a leaked secret signs nothing else's.
- **Test override:** `install.sh` and `scribe update` can use
  `SCRIBE_RELEASE_PUBLIC_KEY_FILE` with
  `SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE=1` to replace the
  key that verifies `scribe-checksums.txt.sig` for that run. `scribe update`
  reads the override for installer-owned and npm-owned updates that need
  a new release. On that path, a missing acknowledgement or unreadable key is
  refused before the checksum list or binary is fetched; when `--version` is
  omitted, latest-release metadata may already have been fetched. `--check`,
  an already-current install and unowned binaries do not
  read the override. It exists for the offline installer harness and
  key-transition drills, never for normal installs.

### Release environment

Only a job in the `release` environment receives the signing key, and only the publish job names it. The environment is a repository setting and its configuration is Daniel's; no task or workflow changes it:

- **Required reviewer:** Daniel, with self-review allowed (he pushes the tag he approves) and administrator bypass off.
- **Deployment tags:** selected tags only, pattern `v*`; no branch may deploy.
- **Secret:** `SCRIBE_RELEASE_SIGNING_KEY_PEM`, stored as an environment secret.

A `v*` tag ruleset lets only Daniel create release tags and blocks moving or deleting them.

### Set up the signing key (one-time, operator only)

Generating the key pair and storing the private key as a `release` environment secret is the operator's act; no task or workflow does it. The current key, `scribe-release-key-2`, was generated on 2026-12-19 and replaced `scribe-release-key-1` (generated 2026-12-13).

```sh
# N is the next unused generation; the current key is generation 2.
openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:3072 -out scribe-release-key-N.pem
openssl pkey -in scribe-release-key-N.pem -pubout -out release-signing.pub
gh secret set SCRIBE_RELEASE_SIGNING_KEY_PEM --repo constellation-works/scribe --env release < scribe-release-key-N.pem
# Commit release-signing.pub, keep the private key in operator custody
# offline, and delete every working copy.
```

### Rotate or revoke the key

Scribe trusts one key at a time, so rotation is a cutover, not an overlap:

1. Generate the successor pair offline as above, with the next generation (`scribe-release-key-3` after the current `scribe-release-key-2`), and keep its private half in custody independent from the current key.
2. Commit the successor as `release-signing.pub`, update the embedded copy in `install.sh` and the packaged copy in `npm/scripts/release-signing.pub`, update `RELEASE_KEY_ID` in [release.rs](crates/scribe-core/src/app/update/release.rs), and set the `release` environment's `SCRIBE_RELEASE_SIGNING_KEY_PEM` to the successor private key. The workflow signs with the secret and verifies against the committed root key, so a mismatch fails the release instead of publishing it.
3. Before release, check that the installer and npm copies match the root key, then run the npm package tests (including the packaged-key equality test):

   ```sh
   sed -n '/^-----BEGIN PUBLIC KEY-----$/,/^-----END PUBLIC KEY-----$/p' install.sh | cmp - release-signing.pub
   cmp release-signing.pub npm/scripts/release-signing.pub
   npm test --prefix npm
   ```

4. Cut the first successor-signed release. Installers and updaters shipped before it trust only the old key and refuse that release (fail closed, nothing replaced); affected users reinstall with the new release's `install.sh`, which carries the successor key. Announce that in the release notes.
5. Revocation is the same cutover done urgently: rotate, publish a patch signed by the successor, and announce the required reinstall. Already-installed binaries keep trusting the revoked key until replaced, which is why the announcement matters.

## Publish to npm

`@orbit-tools/scribe` ([npm/](npm/README.md)) is a proxy: it carries no binary. Publish only with the matching installer that verifies the signed checksum list using the packaged public key. Its postinstall requires a signed tag matching `v` plus the package version and a signed digest matching the platform sidecar. It verifies the downloaded binary against that digest before installation. Publication is Daniel's; no workflow publishes, and an agent never runs `npm publish`.

You need publish rights on the `@orbit-tools` npm scope and its one-time password. The manifest sets `publishConfig.access` to `public`, which a scoped package needs. npm versions are immutable.

Each step follows the previous one.

### 1. Align versions on the reviewed commit

Use a clean checkout of the release's tagged commit. It carries `npm/` and a workspace version equal to the release's; the tags from `v0.4.0` on do, and the `v0.3.0` tag predates `npm/`.

```sh
git status --short                        # prints nothing
python3 scripts/check-release-version.py # includes npm/package.json
```

### 2. Verify the published release and its checksums

The release for the package's exact version must be public, not a draft, with the signed list, signature, versioned npm archive, all four binaries and their sidecars. npm must never be ahead of its release. This is the same signed-asset verification as [step 9](#9-verify-the-published-github-release-daniel-only): the installer and updater trust only digests in the signed list (`npm/scripts/install-binary.js` refuses an unsigned or mismatched list, and `scribe update` upgrades npm-owned installs only from the authenticated archive), so the four sidecar comparisons at the end of the script below alone are never sufficient. Run this full check for the same tag and stop on any failure. From the repository root:

```sh
(
  set -eu
  tag="v$(node -p 'require("./npm/package.json").version')"
  assets_dir=$(mktemp -d)
  trap 'rm -r "$assets_dir"' EXIT

  draft=$(gh release view "$tag" --repo constellation-works/scribe --json isDraft --jq .isDraft)
  test "$draft" = false
  gh release download "$tag" --repo constellation-works/scribe --dir "$assets_dir"

  if command -v sha256sum >/dev/null 2>&1; then
    checksum() { sha256sum; }
  elif command -v shasum >/dev/null 2>&1; then
    checksum() { shasum -a 256; }
  else
    echo "sha256sum or shasum is required" >&2
    exit 1
  fi

  # Match both the checksum and the installer in the tagged source tree.
  git show "$tag:install.sh" > "$assets_dir/tagged-install.sh"
  cmp "$assets_dir/tagged-install.sh" "$assets_dir/install.sh"
  test -s "$assets_dir/install.sh.sha256"
  actual=$(checksum < "$assets_dir/install.sh")
  test "${actual%% *}" = "$(cat "$assets_dir/install.sh.sha256")"
  echo "verified install.sh"

  # The signed list authenticates every payload digest below: verify its
  # signature against the tagged public key before trusting it.
  git show "$tag:release-signing.pub" > "$assets_dir/release-signing.pub"
  test -s "$assets_dir/scribe-checksums.txt"
  test -s "$assets_dir/scribe-checksums.txt.sig"
  openssl dgst -sha256 -verify "$assets_dir/release-signing.pub" \
    -signature "$assets_dir/scribe-checksums.txt.sig" \
    "$assets_dir/scribe-checksums.txt"
  # Require exactly one signed release tag. Older lists without a tag cannot
  # be used by these installers or updaters. Stop if the tag check fails.
  # Keep the signed original intact. macOS strict mode rejects comments.
  (
    cd "$assets_dir"
    awk -v tag="$tag" -v archive="scribe-npm-${tag#v}.tgz" '
      BEGIN {
        need[archive] = need["install.sh"] = 1
        need["scribe-aarch64-apple-darwin"] = need["scribe-x86_64-apple-darwin"] = 1
        need["scribe-aarch64-unknown-linux-gnu"] = need["scribe-x86_64-unknown-linux-gnu"] = 1
      }
      /^# scribe-release / { count++; valid = ($0 == "# scribe-release " tag); next }
      NF != 2 || !need[$2] || length($1) != 64 || $1 !~ /^[0-9a-f]+$/ ||
        $0 != ($1 "  " $2) { bad = 1; next }
      { need[$2] = 0; checked++; print }
      END { exit !(count == 1 && valid && !bad && checked == 6) }
    ' scribe-checksums.txt > payload-checksums.txt || exit 1
    if command -v sha256sum >/dev/null 2>&1; then
      sha256sum --check --strict payload-checksums.txt
    else
      shasum -a 256 --check payload-checksums.txt
    fi
  )
  archive="scribe-npm-${tag#v}.tgz"
  test -s "$assets_dir/$archive"
  awk -v file="$archive" '$2 == file { n++ } END { exit n != 1 }' "$assets_dir/scribe-checksums.txt"
  echo "verified scribe-checksums.txt"

  for target in aarch64-apple-darwin x86_64-apple-darwin aarch64-unknown-linux-gnu x86_64-unknown-linux-gnu; do
    asset="scribe-$target"
    binary="$assets_dir/$asset"
    checksum_file="$binary.sha256"
    if [ ! -s "$binary" ] || [ ! -s "$checksum_file" ]; then
      echo "missing release asset pair for $asset" >&2
      exit 1
    fi
    expected=$(cat "$checksum_file")
    actual=$(checksum < "$binary")
    actual=${actual%% *}
    test "$actual" = "$expected" || {
      echo "SHA-256 mismatch: $asset" >&2
      exit 1
    }
    echo "verified $asset"
  done
)
```

It must print `verified install.sh`, `verified scribe-checksums.txt`, and four `verified scribe-<target>` lines and exit 0. A missing or mismatched archive, signature, or signed tag, or any digest mismatch, stops publication: do not run `npm publish`.

### 3. Run the local smoke

None of this needs the npm package to exist in the registry:

```sh
npm test --prefix npm
scripts/smoke-npm-install.sh --local-package-check
cargo build --locked --release --bin scribe
scripts/smoke-npm-install.sh --local-binary-check target/release/scribe
(cd npm && npm publish --dry-run)
```

Each smoke mode ends with a `PASS:` line naming `@orbit-tools/scribe@<version>`:

```text
PASS: local package check (@orbit-tools/scribe@0.3.0)
PASS: local binary check (<checkout>/target/release/scribe through @orbit-tools/scribe@0.3.0)
```

The dry run must list six files: `LICENSE`, `README.md`, `bin/scribe.js`, `package.json`, `scripts/install-binary.js` and `scripts/release-signing.pub`.

### 4. Publish (Daniel only)

```sh
(cd npm && npm publish)
```

Supply the one-time password when prompted.

### 5. Verify the published package

Run Actions → `smoke npm install` → **Run workflow** with the version, or:

```sh
gh workflow run smoke-npm-install.yml --repo constellation-works/scribe --ref agent-main -f version=0.3.0
```

It installs the published package on macOS and Linux, arm64 and x86_64, and checks that the package holds no binary, that the downloaded binary matches the release's sidecar and reports the version, and that it runs. All four jobs must be green. Then check one machine by hand:

```sh
npm install -g --allow-scripts=@orbit-tools/scribe @orbit-tools/scribe@0.3.0
command -v scribe   # the npm command, not an older install earlier on PATH
scribe --version    # scribe 0.3.0
```

`scripts/smoke-npm-install.sh 0.3.0` runs the workflow's check on the current machine. Replace `0.3.0` with the version published. If a check fails, never republish the version: fix forward with a patch release and `npm deprecate` the broken one.

## Hotfixes

Fix on `agent-main` first, release a patch from there, and promote it like any release. A fix that must reach `main` sooner goes through a pull request to `main` and is back-ported to `agent-main` before the next promotion.
