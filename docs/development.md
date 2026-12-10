---
type: guide
summary: For contributors, this covers where the repository came from, its layout, the gate targets with their optional local tools, and the checks for the npm package.
created_date: 2026-12-09
updated_date: 2026-12-09
---

# Developing scribe

For contributors. The [documentation](README.md) is for people who use scribe; the
[agent guide](../AGENTS.md) holds the rules every change follows.

## Where this repository came from

This repository was created from the constellation Rust CLI template, either
with GitHub's "Use this template" on `constellation-works/rust-cli-template`
followed by `scripts/rename-template.sh <name>`, or inside the constellation
umbrella by `operations/scripts/new-rust-cli.sh`. The template's note example
has been replaced by scribe's domain. The structure, gates and tests remain
the pattern (STD-01 CLI surface, STD-02 Rust architecture, STD-03 concurrency
and process safety, STD-04 testing and verification, STD-05 security
boundaries), vendored under [docs/standards/](standards/README.md).

## Layout

[ARCHITECTURE.md](../ARCHITECTURE.md) is the layer list and the dependency
rules. The top of the tree:

```text
crates/scribe/         the scribe binary
crates/scribe-core/    apps, runtime and composition
crates/scribe-store/   scribe.db, repositories and record contracts
crates/scribe-tools/   transcript, marker, payload and window functions for hooks and activities
plugin/claude-code/    Claude Code hooks and the /scribe command
plugin/codex/          Codex plugin
plugin/.orbit-plugin/  Orbit plugin
plugin/orbit-codex/    generated Orbit plugin with additional Codex path settings
npm/                   npm proxy that downloads and verifies a release binary
skills/scribe/         canonical skill, embedded by scribe init
docs/design/0-scribe/    design, decisions and specs
scripts/               gates run by make ci-fast (structure, README links, feature board)
```

## Development

```sh
make ci-fast          # fmt, structure checks, README links, feature-board check, standards-check; builds no scribe crate, but compiles the Clippy and rustc fixtures
make ci-lint          # clippy -D warnings, plus cargo-deny
make test             # nextest when installed, else cargo test; then doctests
make goldens          # compare help and output with the built binary
make goldens UPDATE=1 # regenerate after an intended surface change
make feature-board    # regenerate docs/design/FEATURES.md
make ci               # all of the above; what CI runs
```

`cargo-deny` and `cargo-nextest` are optional locally (the Makefile warns and
skips or falls back). CI installs both at pinned versions, and there a missing
tool fails. `make standards-check` runs `docs/standards/check.sh`.

The [npm package](../npm/README.md) has its own checks, which need Node and npm
and are not part of `make ci`: `npm test --prefix npm` runs the fixture tests,
and `scripts/smoke-npm-install.sh --local-package-check` packs the package and
drives it offline. `--local-binary-check target/release/scribe` does the same
with a built binary. The `smoke npm install` workflow runs the first two on pull
requests that change the package, and checks a published version on request.
[Releasing](../RELEASING.md#publish-to-npm) covers publication.

`clippy` is required, not optional. `make ci-fast` compiles the fixtures that
`structure` runs (`scripts/tests/check-gate.sh`): Clippy boundary fixtures use
`cargo clippy` and need the `clippy` component, while terminal-guard
alias-scoping fixtures compile with `rustc --edition=2024 --emit=metadata` and
need only `rustc`. Neither fixture group builds the Scribe crate; the script
holds the individual cases. The install-target checks in
`scripts/tests/check-make-install.sh` also compile a one-file fixture crate
named `scribe`, not the Scribe crate. `scripts/tests/check-cleanup-branches.sh`
builds scratch repositories and checks that `make cleanup-branches CONFIRM=1`
saves staged and working-tree changes (a second `.index.patch` when they differ)
and ignored files (a `.ignored.tar`) before removing a worktree. Ignored files
under a directory holding a valid `CACHEDIR.TAG` (Cargo's `target/`) are
rebuildable output and are not saved; a directory named `target` without a valid
tag is user data. The script keeps a worktree whose other ignored files exceed
`CLEANUP_BRANCHES_IGNORED_MAX_BYTES` (default 268435456; `0` means no limit) or
cannot be saved, and measures that size before it writes the archive.
`make ci-lint` runs `clippy`. A missing component fails the gate rather than
skipping it (STD-04 R10); add it with `rustup component add clippy`. The Clippy
fixtures first fetch the locked kit dependencies, so a cold cargo cache needs
network for that step. CI installs `clippy` with its pinned toolchain.

Every line in the root [README](../README.md) and every command example in the
[guide](guide.md) and the [guide pages](guide/README.md) that starts with `scribe ` is parsed by
`every_documented_command_line_parses` (`crates/scribe/src/tests/cli.rs`), so
those lines have to stay real commands. The same test parses the examples in
`--help`.
