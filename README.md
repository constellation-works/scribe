<p align="center"><a href="https://scribe.constellation-works.com"><img src="docs/assets/logo.svg" alt="scribe" width="96" height="96" /></a></p>

<h1 align="center"><a href="https://scribe.constellation-works.com">scribe</a></h1>

<p align="center">A local record of what you asked to remember.</p>

<p align="center">
  <a href="https://github.com/constellation-works/scribe/releases"><img src="https://img.shields.io/github/v/release/constellation-works/scribe" alt="Release" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="License: MIT" /></a>
  <a href="https://github.com/constellation-works/scribe/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/constellation-works/scribe/ci.yml?branch=agent-main" alt="CI" /></a>
</p>

Scribe keeps the preferences you mark and the chat sessions you choose to catalog on your own machine. Agents search those records and cite where each one came from with the same command-line tool.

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

The `#scribe` marker works in Claude Code, Codex and Antigravity. Type `/scribe on` in Claude Code or Antigravity, or `$scribe on` in Codex, to catalog a session. Install each integration from the [documentation](docs/README.md); Antigravity uses a [native plugin](docs/guide/antigravity.md#antigravity-package). Orbit jobs run session distillation, profile refresh and group summaries. For Claude Code, `scribe summaries on` lets Scribe summarise recorded chats and refresh the profile itself, without Orbit ([commands](docs/guide/commands.md)).

## Quick start

**You need:** macOS on arm64 or x86_64, or glibc-based Linux on arm64 or x86_64 (`aarch64-unknown-linux-gnu` or `x86_64-unknown-linux-gnu`), and Node 18 or later for npm.

```sh
npm install -g @orbit-tools/scribe
scribe init --provider claude-code --target /absolute/path/to/project
scribe brief
scribe entry list --tag preferences --status active --user-backed
```

1. `npm install -g @orbit-tools/scribe` downloads the release binary for your platform, checks its SHA-256 and puts `scribe` on `PATH` ([npm package](npm/README.md)).
2. `scribe init` writes the skill and hooks into an existing project (use `--provider codex` for Codex); restart the provider and review its hooks ([project init](docs/guide/project-init.md)). For Claude Code it then asks once, at a terminal, whether Scribe may summarise the chats you record; only a yes turns that on.
3. Read the page from `scribe brief`. An empty data directory still prints it.
4. Read `scribe entry list`. It prints a table on a terminal and tab-separated lines in a pipe.
5. Look something up with `scribe search "<words>"`. It ranks entries and sessions with BM25 and calls no model.

Shell completions come from scribe itself. To load them in zsh, add this line to your `.zshrc`:

```sh
eval "$(scribe completions zsh)"
```

The other shells print with `scribe completions bash` and `scribe completions fish`.

To mark a sentence or catalog a session in chat, install the Claude Code, Codex or Antigravity package from the [documentation](docs/README.md). Antigravity uses a [native plugin](docs/guide/antigravity.md#antigravity-package) instead of `scribe init`.

<details>
<summary>Install without npm</summary>

Start with an independently trusted checkout of Scribe. Set `SCRIBE_BOOTSTRAP_KEY` to the absolute path of its `release-signing.pub`. Use the block below from that trusted checkout. Stop if you cannot establish trust in the key. Choose a release with a signed tag in its checksum list. Older lists without a tag are refused.

The checksum installer requires `curl`, `openssl`, Perl, and either `sha256sum` or `shasum` (`shasum -a 256`).

```sh
(
  set -eu
  : "${SCRIBE_BOOTSTRAP_KEY:?Set the path to an independently trusted release key}"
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
  for file in scribe-checksums.txt scribe-checksums.txt.sig; do
    curl --disable --fail --silent --show-error --location --proto '=https' --proto-redir '=https' --output "$work/$file" "$url/$file"
  done
  openssl dgst -sha256 -verify "$SCRIBE_BOOTSTRAP_KEY" -signature "$work/scribe-checksums.txt.sig" "$work/scribe-checksums.txt"
  awk -v tag="$tag" '
    /^# scribe-release / { count++; valid = ($0 == "# scribe-release " tag) }
    END { exit !(count == 1 && valid) }
  ' "$work/scribe-checksums.txt" || { echo 'Missing or mismatched signed release tag' >&2; exit 1; }
  signed=$(awk -v asset=install.sh '
    /^# scribe-release / { next }
    NF != 2 || length($1) != 64 || $1 !~ /^[0-9a-f]+$/ ||
      $2 !~ /^[A-Za-z0-9._-]+$/ || $0 != ($1 "  " $2) || seen[$2]++ { bad = 1 }
    $2 == asset { digest = $1 }
    END { if (bad || digest == "") exit 1; print digest }
  ' "$work/scribe-checksums.txt") || { echo 'Invalid signed installer identity' >&2; exit 1; }
  [ "${actual%% *}" = "$signed" ] || { echo 'Installer signed digest mismatch' >&2; exit 1; }
  sh "$work/install.sh" "$tag"
)
```

Replace `vX.Y.Z` with a tag from [releases](https://github.com/constellation-works/scribe/releases) and run the block, then continue with `scribe init` above. Later releases install with `scribe update`. The block stages the installer and checksum in a private temporary directory and removes it on exit, leaving your current directory untouched.

The bootstrap checks the installer against the signed list before execution. It requires exactly one signed tag matching the requested release. The [installer](install.sh) verifies the release's signed checksum list (`scribe-checksums.txt.sig`, key `release-signing.pub`) with `openssl` before trusting the binary's SHA-256, and checks that digest before replacing anything, then installs `scribe` to `~/.cargo/bin` (or `SCRIBE_INSTALL_DIR`, put on `PATH`). Both keep a persistent `.scribe-install.lock` beside the install receipt, so that directory must be writable by you; its parent need not be ([update guide](docs/guide/update.md#checksum-installer-and-locks)).

To build from a checkout instead, run `make install` with Rust at or above `rust-version` in [Cargo.toml](Cargo.toml). It copies `scribe` to `~/.cargo/bin`. `scribe update` does not replace a binary `make install` built: it prints the commands to install a release instead.

</details>

## Learn more

- **[Documentation](docs/README.md)** — the place to begin reading: installs, marks, sessions, groups, commands, your data and settings (also at [scribe.constellation-works.com](https://scribe.constellation-works.com)).

### Reference and design

- [Store and configuration](docs/design/0-scribe/specs/store.md) — directory layout and every `config.toml` key.
- [Overview](docs/design/0-scribe/1_overview.md) and [design](docs/design/0-scribe/2_design.md) — what scribe is for and how the pieces work.
- [Architecture](ARCHITECTURE.md) — crate layers, dependency rules and component pages.
- [Changelog](CHANGELOG.md) — notable changes across releases.
- [Documentation index](docs/INDEX.md) — every repository document and its summary.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for setup and required checks, and [AGENTS.md](AGENTS.md) for agent rules. Report security issues through [SECURITY.md](SECURITY.md).

## Licence

[MIT](LICENSE).
