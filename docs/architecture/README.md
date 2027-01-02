---
type: architecture
summary: End-to-end data flow across scribe's four crates, test-support layout, and links to each component page.
created_date: 2026-12-09
updated_date: 2027-01-01
last_validated: 2027-01-02
---

# Architecture overview

This page traces how a CLI command, provider hook, or Orbit plugin call flows through Scribe's four crates, maps each crate to its component page, and explains how test support is wired.

## End-to-end data flow

Scribe is a CLI and hook binary backed by one local SQLite store. Shared kit crates (`cw-app`, `cw-base`, `cw-cli`, `cw-fs`, `cw-sandbox`, `cw-sqlite`, `cw-supervise`) supply process snapshots, terminal sinks, audit execution, the shared command error type, private files, SQLite setup, provider confinement, and supervised child runs.

| Step | Layer | What happens |
|---|---|---|
| 1. Setup and parse | `scribe` -> `scribe-core::composition` | `main` captures host/config/log env values plus one terminal snapshot via `Env::from_process`, probes help width, and parses `clap` args. `completions <shell>` is handled from the parsed CLI before context resolution or app dispatch; normal commands then choose console mode, start stderr logging, and build `Context`. |
| 2. Dispatch | `scribe` -> `scribe-core::app` | Each noun handler in `crates/scribe/src/command/` maps args into an app's `Command` and calls `scribe_core::app::<app>::exec`, running through `cw_app::exec` in `composition/execute.rs` (`scribe init` is staged: `init::run` calls `init::exec`, then `summaries` calls `work::exec` when summaries apply, including a recorded decline). |
| 3. Load, plan, commit | `scribe-core` -> `scribe-tools`, `scribe-store` | `exec` lends runtime ports (`Ctx`) to `run`, reads a `Snapshot` (`store.read()`), runs app rules and `scribe-tools` helpers, and commits via `store.write` or `store.transaction`. |
| 4. Render and settle | `scribe` | `crates/scribe/src/output/` renders the returned `Output` via the `cw-cli` sink (table, plain TSV, JSON, or machine hook/plugin JSON); `scribe_core::after_output` settles pending audit outcomes after the output attempt returns, including when a write or flush error is returned. |
| 5. Orbit plugin routines | `plugin/.orbit-plugin/` -> `scribe plugin call` | Orbit invokes `scribe plugin call`; routine tools that need context resolve `Context::at` from the envelope and delegate deterministic prepare, apply, or scan steps to the owning app while Orbit runs model activities. `session-pass-failover` is context-free and calls its helper directly. |

Three details sit beside that main path:

- **Context construction:** Normal CLI and hook runs build `Context` with `Context::resolve` (`--root` > `SCRIBE_ROOT` > `$HOME/.scribe`); `completions <shell>` returns before that step. `plugin call` builds its own `Context::at` from the Orbit envelope's root and transcript settings for context-using tools, while `session-pass-failover` calls its helper directly.
- **Audit admission:** Mutating apps declare `Command::audit` and `Command::subject` (`hook` declares on `Event`; read-only `brief`, `mark`, `message`, and `search` declare neither). Itemized commands admit kit audit start records inside the transaction before commit.
- **Served plugin tools:** `scribe plugin call` handles `session-pass-*`, `session-catalog-begin`, and `memory-refresh-*`.

## Components

Each component page lists what its crate owns, its module tree, its dependency guards, and its entry points.

| Component | Summary | Page |
|---|---|---|
| `scribe` | CLI binary: argument parsing, help, command-to-app mapping, rendering, and exit codes. | [scribe.md](scribe.md) |
| `scribe-core` | Subject apps, runtime ports, host composition, and configuration. | [scribe-core.md](scribe-core.md) |
| `scribe-store` | Data root, SQLite persistence, repositories, codec, legacy archive import, and record contracts. | [scribe-store.md](scribe-store.md) |
| `scribe-tools` | Stateless host, transcript, marker, window, payload, project, and text utilities. | [scribe-tools.md](scribe-tools.md) |

## Test support

`scribe-core`, `scribe-store`, and `scribe-tools` each declare a `test-support` Cargo feature enabled only by dev-dependencies, so a shipped binary never compiles test helpers.

| Crate | Feature | What it provides for tests |
|---|---|---|
| `scribe-store` | `test-support` | Exposes `fixture`, `Store::seed_records`, and `testing`. |
| `scribe-core` | `test-support` | Enables `scribe-store`'s and `scribe-tools`'s `test-support`, re-exports `testing`, and exposes `*Verbs` traits plus `app::session::exec_unaudited`, `app::hook::exec_unaudited`, and `app::hook::group_add`. |
| `scribe-tools` | `test-support` | Gates the session-distill prompt builders, prompt constants, and `Voice::instructions`. Its dev-dependency still turns on `scribe-store`'s `test-support`. |
| `scribe` | None | Integration tests in `crates/scribe/tests/` load `support/<subject>.rs` with isolated fixtures and use `include!` for large groups so exact libtest filters remain callable. |

Store tests that call `*Verbs` traits live in `crates/scribe-core/src/tests/store/`, because `scribe-store` cannot depend on `scribe-core` apps.

## Background and design links

This directory holds the per-component pages referenced by [ARCHITECTURE.md](../../ARCHITECTURE.md). For product design and rationale, see [the architecture spec](../design/0-scribe/specs/architecture.md) and [the decisions log](../design/0-scribe/4_decisions.md).
