<p align="center"><img src="assets/logo.svg" alt="scribe logo" width="96" height="96" /></p>

<h1 align="center"><a href="https://github.com/constellation-works/scribe">scribe</a></h1>

<p align="center">A local record of what you asked to remember.</p>

<p align="center">
  <a href="https://github.com/constellation-works/scribe/releases"><img src="https://img.shields.io/github/v/release/constellation-works/scribe" alt="Release" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="License: MIT" /></a>
  <a href="https://github.com/constellation-works/scribe/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/constellation-works/scribe/ci.yml?branch=agent-main" alt="CI" /></a>
</p>

Scribe keeps the preferences you mark and the chat sessions you choose to catalog on your own machine. Agents can search those records and cite where each one came from with the same command-line tool.

Scribe is pre-1.0. It runs on Linux and macOS; a Windows host is not supported.

## Why

- You mark a sentence in a chat, and scribe stores your words.
- You turn a session on, and scribe writes a record of it.
- An agent searches the records, and each hit cites the record it came from.
- The files stay in one directory on your machine.
- You and an agent read and write them with one command-line tool.

## How it works

```text
You:     Keep the public API stable. #scribe
scribe:  After the reply, stores your sentence and a short statement of it.
You:     /scribe on
scribe:  Marks this session for cataloging.
Agent:   scribe search "stable"
scribe:  Finds the entry, and quotes your sentence.
```

The `#scribe` marker works in Claude Code, Codex and Antigravity. Type `/scribe on` in Claude Code or Antigravity, or the exact `$scribe on` in Codex, to catalog a session. Install each integration from the [guide](docs/guide.md); Antigravity uses a [native plugin](docs/guide.md#antigravity-package). Orbit jobs run session distillation, profile refresh and group summaries.

## Quick start

**You need:** macOS on arm64 or x86_64, or glibc-based Linux on arm64 or x86_64, and Node 18 or later for npm. The Linux release targets are `aarch64-unknown-linux-gnu` and `x86_64-unknown-linux-gnu`.

```sh
npm install -g @orbit-tools/scribe
scribe init --provider claude-code --target /absolute/path/to/project
scribe brief
scribe entry list --tag preferences --status active
```

1. `npm install -g @orbit-tools/scribe` downloads the release binary for your platform, checks its SHA-256 and puts `scribe` on `PATH` ([npm package](npm/README.md)).
2. `scribe init` scaffolds the skill and hooks into a project you already have; use `--provider codex` for Codex. It grants no hook trust: restart the provider and review its hooks, then type `/scribe on` (Claude Code) or `$scribe on` (Codex) to catalog a session. Antigravity uses a [native plugin](docs/guide.md#antigravity-package) instead. To mark a sentence or catalog a session, install the Claude Code, Codex or Antigravity package using the [guide](docs/guide.md).
3. Read the page from `scribe brief`. An empty data directory still prints it.
4. Read `scribe entry list`. It prints a table on a terminal and tab-separated lines in a pipe.
5. Look something up with `scribe search "<words>"`. It ranks entries and sessions with BM25 and calls no model.
6. Later, `scribe update` installs the newest release (through npm when npm installed it, and only over a binary npm or the installer put there) and converges the project's skill and hooks; `scribe update --check` only reports. See the [guide](docs/guide.md#update).

<details>
<summary>Install without npm</summary>

The checksum installer requires `curl`, Perl, and either `sha256sum` or `shasum` (`shasum -a 256`).

```sh
(
  set -eu
  tag=vX.Y.Z
  url="https://github.com/constellation-works/scribe/releases/download/$tag"
  work=$(mktemp -d "${TMPDIR:-/tmp}/scribe-install.XXXXXX")
  trap 'rm -rf "$work"' EXIT
  trap 'exit 1' HUP INT TERM
  curl --disable --fail --silent --show-error --location --proto '=https' --proto-redir '=https' --output "$work/install.sh" "$url/install.sh"
  curl --disable --fail --silent --show-error --location --proto '=https' --proto-redir '=https' --output "$work/install.sh.sha256" "$url/install.sh.sha256"
  if command -v sha256sum >/dev/null 2>&1; then
    actual=$(sha256sum < "$work/install.sh")
  else
    actual=$(shasum -a 256 < "$work/install.sh")
  fi
  expected=$(cat "$work/install.sh.sha256")
  [ "${actual%% *}" = "$expected" ] || { echo 'Installer SHA-256 mismatch' >&2; exit 1; }
  sh "$work/install.sh" "$tag"
)
```

Replace `vX.Y.Z` with a tag from the [releases](https://github.com/constellation-works/scribe/releases) and run the block, then continue with `scribe init` above. Later releases install with `scribe update`. The block keeps the installer and its checksum in a private temporary directory and removes it on exit, so it never touches files in your current directory. The checksum comes from the same release as the installer: it detects corruption but does not independently authenticate a compromised release. The [installer](install.sh) checks the binary's SHA-256 before it replaces anything, then installs `scribe` to `~/.cargo/bin`. Set `SCRIBE_INSTALL_DIR` to choose another directory, and put it on `PATH`. The installer and `scribe update` keep a persistent `.scribe-install.lock` in that directory, beside the install receipt, so the directory must be writable by you; its parent need not be.

To build from a checkout instead, run `make install` with Rust at or above the `rust-version` in [Cargo.toml](Cargo.toml). It copies the `scribe` binary to `~/.cargo/bin`. `scribe update` does not replace a binary `make install` built: it prints the commands to install a release instead.

</details>

## Features

### Session groups

A group links sessions working on the same task and keeps eligible typed turns while it is open. Type `/scribe group <slug>` in Claude Code or Antigravity to open or join a project group; in Codex, type `$scribe group <slug>`. Scribe detects the caller from session environment variables, checking Claude Code, Codex, then Antigravity, so you do not need `--provider` just to identify the current session.

```text
/scribe group release-review
```

Agents can join with `scribe group join <slug> --author <name>`. See the [group controls, transcript checks and refusal rules](docs/guide.md#claude-code-package).

### Terminal output

Terminal lists fit the available width and omit optional columns when needed; the [terminal table spec](docs/design/0-scribe/specs/terminal-tables.md) names them. Detail views wrap long values, and times use a short UTC form: `HH:MM` today and `MM-DD HH:MM` on other days.

### Tags and audit

The shipped tags include `preferences` (alias `preference`), `standard`, and `rule` (alias `rules`). `rule` records operating rules for agents; rules for code or documentation belong under `standard`.

Audited mutating commands that reach admission leave audit lines in `audit.jsonl` beside `scribe.db`, including refusals after admission. Compatibility preflight refusals such as `store_too_new` happen before admission and leave the audit log unchanged. Audit lines record command outcomes, IDs and error codes, not instruction or record text.

## Learn more

- [Guide](docs/guide.md) — Claude Code, Codex, Antigravity and Orbit install, the commands, and the data directory.
- [Development](docs/development.md) — where the repository came from, its layout, and the local gates.
- [Overview](docs/design/0-scribe/1_overview.md) — what scribe is for.
- [Design](docs/design/0-scribe/2_design.md) — how the pieces work.
- [Store and configuration](docs/design/0-scribe/specs/store.md) — directory layout and every config key.
- [Catchers](docs/design/0-scribe/specs/catchers.md) — what a session pass keeps.
- [Output contract](docs/design/0-scribe/specs/output-contract.md) — JSON shapes, streams and exit status.
- [Architecture](ARCHITECTURE.md) — crate layers and what may call what.
- [Architecture spec](docs/design/0-scribe/specs/architecture.md) — the approved layout by app, amended to match the tree as built.
- [Changelog](CHANGELOG.md) — notable changes.
- [Releasing](RELEASING.md) — how a release is prepared, tagged and promoted.
- [Agent skill](skills/scribe/SKILL.md) — how an agent reads and writes the records.
- [Orbit plugin](plugin/.orbit-plugin/README.md) — the routine tools and their install.
- [Codex Orbit package](plugin/orbit-codex/README.md) — the generated variant with additional Codex path settings.

## Contributing

Working rules and gates are in [AGENTS.md](AGENTS.md). Before review, `make ci-fast`, `make ci-lint` and `make goldens` pass; `make ci` is the full run.

## Licence

[MIT](LICENSE).
