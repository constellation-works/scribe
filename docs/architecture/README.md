---
type: architecture
summary: End-to-end data flow across scribe's four crates, test-support layout, and links to each component page.
created_date: 2026-12-09
updated_date: 2026-12-09
---

# Architecture overview

This directory holds the per-component architecture pages deferred to by [ARCHITECTURE.md](../../ARCHITECTURE.md). For product design and rationale, see [the architecture spec](../design/0-scribe/specs/architecture.md) and [the decisions log](../design/0-scribe/4_decisions.md).

## End-to-end data flow

Scribe is a CLI and hook binary backed by one local store:

1. **Process setup and parsing (`scribe` -> `scribe-core::composition`):** `main` captures selected host, configuration, and log environment values plus one full terminal environment snapshot via `scribe_core::composition::Env::from_process`. It probes help width, parses CLI arguments with `clap`, resolves the console output mode, initializes stderr logging, and builds a `Context` (`Context::resolve` for CLI/hook runs, or `Context::at` for `plugin call`).
2. **Command dispatch (`scribe` -> `scribe-core::apps`):** Every CLI noun handler in `crates/scribe/src/commands/` maps parsed arguments into an app's `Command` and calls `scribe_core::apps::<app>::exec`. Each app declares its audit metadata (`Command::audit`, `Command::subject`, or `Event` for `hook`) and executes through `cw_app::exec` in `composition/execute.rs`.
3. **Load, plan, commit (`scribe-core` -> `scribe-tools`, `scribe-store`):** Inside `exec`, the app lends borrowed runtime ports (`Ctx`) to `run`, reads a consistent `Snapshot` (`store.read()`), applies pure app rules and stateless host/transcript/text helpers from `scribe-tools`, and commits mutations atomically through `store.write` or `store.transaction` (`scribe-store`), admitting kit audit start records before commit.
4. **Rendering and audit settlement (`scribe`):** `crates/scribe/src/output/` formats the returned `Output` payload through the `cw-cli` sink (table, plain TSV, JSON, or machine hook/plugin JSON) and `scribe_core::after_output` settles pending audit outcomes after output flushes.
5. **Orbit plugin routines (`plugin/.orbit-plugin/` -> `scribe plugin call`):** Routine and workflow tools (`session-pass-*`, `session-rebuild-*`, `consistency-scan`, `memory-refresh-*`, `group-close-*`) invoke `scribe plugin call`, which delegates to the owning app's deterministic prepare/apply/scan path while Orbit schedules and executes any model activity.

## Test support

`scribe-core` and `scribe-store` each declare a `test-support` feature that only dev-dependencies enable, so a shipped build never compiles it.

- `scribe-store` exposes `fixtures`, `Store::seed_records`, and `testing`.
- `scribe-core` enables `scribe-store`'s `test-support`, re-exports `testing`, and exposes the `*Verbs` traits and unaudited entry points (`apps::session::exec_unaudited`, `apps::hook::exec_unaudited`, `apps::hook::group_add`). Store tests that call `*Verbs` live in `crates/scribe-core/src/tests/store/`, because the store cannot see the apps.
- `scribe-tools` declares no feature of its own; its dev-dependency enables `scribe-store`'s `test-support`.
- `scribe` integration tests live in `crates/scribe/tests/`, loading `support/<subject>.rs` with isolated home and store fixtures, and using `include!` for large test groups so exact libtest filter names remain callable.

## Components

| Component | Summary | Page |
|---|---|---|
| `scribe` | CLI binary: argument parsing, help, command-to-app mapping, rendering, and exit codes. | [scribe.md](scribe.md) |
| `scribe-core` | Subject apps, runtime ports, host composition, and configuration. | [scribe-core.md](scribe-core.md) |
| `scribe-store` | Data root, SQLite persistence, repositories, codec, legacy archive import, and record contracts. | [scribe-store.md](scribe-store.md) |
| `scribe-tools` | Stateless host, transcript, marker, window, payload, project, and text utilities. | [scribe-tools.md](scribe-tools.md) |
