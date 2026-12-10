---
type: policy
summary: Setup prerequisites, required validation gates, regeneration commands, and rules for agent contributors working on scribe.
created_date: 2026-12-09
updated_date: 2026-12-09
---

# Contributing to scribe

Read [the development guide](docs/development.md) for the repository layout and [AGENTS.md](AGENTS.md) for the working rules every change follows.

## Setup

- **Required:** Rust at or above `rust-version` in [Cargo.toml](Cargo.toml) (`1.89`, edition `2024`) with the `rustfmt` and `clippy` components, `bash`, and `python3`.
- **Optional locally (required in CI):** `cargo-nextest` (per-test timeouts and zero-test failure) and `cargo-deny` (supply-chain checks). When missing locally, the Makefile warns and falls back or skips; `CI=true` fails.
- **npm proxy checks:** Node 18 or later and `npm` when modifying `npm/` or `scripts/smoke-npm-install.sh`.

## Required checks

Run these gates before review:

```sh
make ci-fast          # fmt-check, structure gates, link checks, docs-index-check, feature-board-check, standards-check
make ci-lint          # clippy -D warnings and cargo-deny
make goldens          # compare --help and output goldens against the built binary
```

Run `make ci` to execute the full suite including `make test` (`cargo nextest` plus doctests). When editing `npm/` or `scripts/smoke-npm-install.sh`, also pass:

```sh
npm test --prefix npm
scripts/smoke-npm-install.sh --local-package-check
```

Regenerate derived artifacts in the same change when touching their sources (see [the footprint companions map](docs/footprint-companions.md)):

- `make goldens UPDATE=1` after an intentional `--help` or output contract change;
- `make feature-board` after changing `docs/design/*/1_overview.md` frontmatter;
- `make docs-index` after adding or updating §R15 documentation frontmatter;
- `python3 scripts/sync-skills.py` after editing `skills/scribe/`;
- `python3 scripts/sync-orbit-packages.py` after editing `plugin/.orbit-plugin/`.

Never edit `CHANGELOG.md` during task work ([RELEASING.md](RELEASING.md)), and never edit vendored files under `docs/standards/` (`sh docs/standards/check.sh`).

## Agent usage

- [AGENTS.md](AGENTS.md) (and [CLAUDE.md](CLAUDE.md)) defines the binding rules, branching model (`agent-main` integration branch; `main` receives only release promotions and hotfixes), store transaction rules, and adopted standards.
- [skills/scribe/SKILL.md](skills/scribe/SKILL.md) defines how agents read and write scribe records at runtime.
- Work only within authorized scope, preserve existing comments and docstrings, update stale docs in the same PR, and pass all required checks before handoff.
