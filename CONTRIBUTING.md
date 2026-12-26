---
type: policy
summary: Setup prerequisites, required validation gates, regeneration commands, and rules for agent contributors working on scribe.
created_date: 2026-12-09
updated_date: 2026-12-26
---

# Contributing to scribe

Install Rust 1.89 or newer with `rustfmt` and `clippy`, make your change on `agent-main`, and run `make ci-fast`, `make ci-lint`, `make check-bin`, and `make goldens` before review.

Read [the development guide](docs/development.md) for repository layout and gate details, and [AGENTS.md](AGENTS.md) for the working rules every change follows.

## Setup

Install these tools before building or running the gates:

| Tool | When needed | Notes |
| --- | --- | --- |
| Rust (at or above `rust-version` in [Cargo.toml](Cargo.toml): `1.89`, edition `2024`) | Always | Include the `rustfmt` and `clippy` components. |
| `bash` and `python3` | Always | Used by the structure, link, and index gates. |
| `cargo-nextest` and `cargo-deny` | Required in CI; optional locally | Provide per-test timeouts, zero-test failure, and supply-chain checks. Missing locally warns and falls back or skips; `CI=true` fails. |
| `ruff`, `shfmt`, and `uv` | Required in CI; optional locally | Format Python and shell scripts. CI installs pinned versions; missing local tools warn and skip, while `CI=true` fails. |
| Node 18 or later and `npm` | Editing `npm/` or `scripts/smoke-npm-install.sh` | Needed only for the npm proxy package tests. |

## Required checks

Run these four gates before review:

```sh
make ci-fast          # format checks, structure gates, links, docs index, feature board, standards
make ci-lint          # clippy -D warnings and cargo-deny
make check-bin        # cargo check of the scribe binary alone, production features only
make goldens          # compare --help and output goldens against the built binary
```

Run `make ci` for the full suite, including `make test` (`cargo nextest` plus doctests).

When editing `npm/` or `scripts/smoke-npm-install.sh`, also run:

```sh
npm test --prefix npm
scripts/smoke-npm-install.sh --local-package-check
```

## Regenerate derived files

When you change a canonical source, regenerate its derived files in the same commit (see [the footprint companions map](docs/footprint-companions.md)):

| When you change | Run |
| --- | --- |
| `--help` text or CLI output contract (goldens are saved expected outputs) | `make goldens UPDATE=1` |
| `docs/design/*/1_overview.md` frontmatter | `make feature-board` |
| STD-09 §R15 documentation frontmatter (YAML headers on root and `docs/` pages) | `make docs-index` |
| `skills/scribe/` | `python3 scripts/sync-skill.py` |
| `plugin/.orbit-plugin/` | `python3 scripts/sync-orbit-package.py` |

## Files not to edit directly

Never edit `CHANGELOG.md` during task work; release preparation compiles it ([RELEASING.md](RELEASING.md)). Never edit vendored files under `docs/standards/` (checked by `sh docs/standards/check.sh`).

## Agent usage

- [AGENTS.md](AGENTS.md) (symlinked as [CLAUDE.md](CLAUDE.md)) defines binding rules, the branching model (`agent-main` is the integration branch; `main` receives only release promotions and hotfixes), store transaction rules, and adopted standards.
- [skills/scribe/SKILL.md](skills/scribe/SKILL.md) defines how agents read and write scribe records at runtime.
- Work only within authorized scope, preserve existing comments and docstrings, update stale docs in the same PR, and pass all required checks before handoff.
