---
type: architecture
summary: Component architecture for scribe-store, covering SQLite persistence, repository handles, record contracts, upgrade boundary, and storage guards.
created_date: 2026-12-09
updated_date: 2026-12-09
---

# `scribe-store`

`scribe-store` is the sole owner of the data root and `scribe.db`. For design intent, see [the store layout spec](../design/0-scribe/specs/store-layout.md), [the store spec](../design/0-scribe/specs/store.md), and [the store layout decision](../design/0-scribe/4_decisions.md#scribe-store-is-laid-out-by-what-each-unit-holds-driver-codec-repository-legacy-store).

## What it owns

- Data root directory and `scribe.db` management (`store/`, `driver/`).
- One repository module per record family (`repository/`), composing reads (`Snapshot`) and writes (`Tx`).
- Pure record shapes (`contracts/`), serialization/validation (`codec/`), content digests (`digest.rs`), free-text redaction (`redact.rs`), and store errors/refusals (`error.rs`).
- Pre-SQLite file-store archive detection, import, refusal, and erasure (`legacy/`).

## Main modules

```
lib.rs               module declarations and crate-root re-exports
store/               Store (mod.rs), Snapshot (snapshot.rs), Tx and writes (tx.rs),
                     store-wide export (export.rs), and test seeding (seed.rs)
legacy/              file-store archive rows, import, erasure and refusal
repository/          contexts and handles for entries, sessions, messages, proposals,
                     tags, groups, memory, marks and pickups; id resolution, format
                     stamps, tombstones and the documents' shared SQL and row mapping
codec/               record formats, bytes in and a record out, and the log check
driver/              storage mechanisms
  files.rs           the store's use of cw-fs: caps, root links, directory setup and shared filenames
  sqlite/            connection setup, WAL truncation, error mapping and write scope
    schema/          MIGRATIONS and each step grouped by table family
digest.rs            the content hashes records carry
redact.rs            redaction of persisted free-text fields
error.rs             Error, Result, WriteRefusal, refusal codes and Skipped records
contracts/           record shapes
fixtures.rs          shared test records
testing.rs           test support
```

### Repositories, reads, and writes

- **One repository per record:** Apps compose repositories through a `Snapshot` (`ReadOnly` handles with a `NoDatabase` callback when `scribe.db` is absent) or `Tx` (`ReadWrite` handles carrying the active connection and database path). Each write step runs in a SQLite savepoint, with an `AfterCommit` callback queuing journal updates, format stamps, and archive file removals; `Store::transaction` admits kit audit starts before commit.
- **Import order (STD-02 R39):** Each store unit imports only lower units:
  `contracts < error < digest, redact < driver < codec < repository < legacy < store`.
  `digest` and `redact` share a level; `codec` performs no I/O and imports no `driver`. Within declared layers:
  - `store/`: `snapshot < tx < export < seed`
  - `contracts/`: `provider < record < session < entry < handoff < tag < action < group < mark < memory < message < proposal`
  - `repository/`: `sealed < ids < tombstone < stamps < documents < messages < memory < entries < groups < marks < pickups < proposals < sessions < tags`
- **Format and persistence invariants:** While calling apps enforce atomic product rules, the store enforces persistence checks: `forgotten_refusal` (`error.rs`, `repository/sessions/`, and `crates/scribe-core/src/apps/session/verbs.rs`), `refuse_file_store` (`legacy/refuse.rs`), `check_log` (`codec/log.rs`), `validate_entry` (`codec/entry.rs`), `Writer::scrub_journal` (`repository/memory/rows.rs`), and `export_target_exists` (`store/export.rs::prepare_target`).

### Upgrade boundary

Slices 1–10 migrated the old database directory into `driver/`, `codec/`, `repository/`, `legacy/`, and `store/`, keeping a scoped STD-02 R44 deviation for live archive erasure in `legacy/forget.rs`.

- **Schema:** `MIGRATIONS` in `driver/sqlite/schema/mod.rs` orders `cw-sqlite` steps grouped by table family (`meta.rs`, `memory.rs`, `sessions.rs`, `documents.rs`, `groups.rs`, `archive.rs` under `driver/sqlite/schema/`). Writers apply pending steps on open; readers refuse any newer schema version.
- **Legacy detection and archive import:** `legacy/refuse.rs` checks for unmigrated file stores (`file_store_items`, `refuse_file_store`) at write start (`import_at_write`) and via `Snapshot`'s `NoDatabase` port. `legacy/import.rs` imports `pre-sqlite-*` and `pre-issue-*` directories into `legacy/archive.rs` tables and removes the files via `after_commit`.
- **Forget and core adapter:** `Tx` coordinates live repository erasure with `legacy/forget.rs` archive erasure. `crates/scribe-core/src/apps/store/migrate.rs` runs `check_migrate` and `Store::import_file_store` under lock; `scribe store export` calls `Store::export`.

### Public API

`scribe-core` and `scribe-tools` import from `scribe_store`:

- Contract modules: `entry` (with `entry::records`), `handoff`, `record`, `provider`, `session` (with `codec::log::{check_log, LogError}`).
- Root shapes: `Provider`, `Pickup`, `ClaudeSeen`, `Group`, `LastGroup`, `NewGroup`, `Seat`, `SeatHold`, `MarkRecord`, `MarkState` and codes, plus memory, message, proposal, and tag shapes.
- Store and utilities: `Store`, `Snapshot`, `Tx`, `repository`, `SessionLock`, `ImportFacts`, `Imported`, `ClaudeCapturePosition`, `ClaudeGroupCapture`, `DB_FILE`, `digest`, `Redactor`, `REDACTED_FIELDS`, `MIN_SECRET_CHARS`.
- Errors and IDs: `error`, `Error`, `Result`, `WriteRefusal`, `refusal`, `forgotten_refusal`, `group_number`, `EntryList`, and session/memory read results.

## Dependencies

- **Internal:** None.
- **Banned:** `clap`, `tracing-subscriber`, any terminal crate, direct `rusqlite` (`driver/sqlite/` uses `cw-sqlite`'s re-exported `rusqlite` only).
- **Guards:** Only `driver/sqlite/` names `cw_sqlite` or `rusqlite`; SQLite setup, checkpointing, and migrations go through `cw-sqlite` with schema-changing SQL restricted to `driver/sqlite/schema/`. `codec` never imports `driver` or `cw-fs`; `driver/files.rs` imports only `error` and holds item-scoped `#[expect(clippy::disallowed_methods)]` beside `cw-fs`. `repository/` and `legacy/` never name `Store`; `contracts/` have no `check_*` functions and read no clock.
- **Test support:** The `test-support` feature exposes `fixtures`, `Store::seed_records` (`seed.rs`), and `testing` (`StoreTestReads`, `StoreTestInternals`, and `codec`/`db`/`memory`/`redact` helpers).

## Entry points

- `crates/scribe-store/src/lib.rs`: crate root re-exports.
- `Store::open`, `Store::read`, `Store::write`, `Store::transaction`, `Store::lock_codex_ingestion`, `Store::import_file_store`, and `Store::export` in `crates/scribe-store/src/store/mod.rs`.
