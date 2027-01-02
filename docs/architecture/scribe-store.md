---
type: architecture
summary: Component architecture for scribe-store, covering SQLite persistence, repository handles, record contracts, upgrade boundary, and storage guards.
reader: a contributor changing persistence, a record shape, a migration, or legacy archive handling
question: what does scribe-store own, how are its storage layers ordered, and what may each layer import?
created_date: 2026-12-09
updated_date: 2026-12-30
last_validated: 2027-01-02
---

# `scribe-store`

`scribe-store` is the sole owner of the data root and `scribe.db`, layered internally from pure record contracts up to `Store` with no internal workspace dependencies.

**Contents**

- [What it owns](#what-it-owns)
- [Main modules](#main-modules)
- [Dependencies](#dependencies)
- [Entry points](#entry-points)

## What it owns

A **contract** (`contract/`) is a pure record type with no I/O. A **driver** (`driver/`) wraps a low-level storage mechanism (`cw-sqlite` or `cw-fs`). A **codec** (`codec/`) converts records to and from bytes without I/O. A **repository** (`repository/`) owns SQL and row mapping for one record family.

- **Data root and database lifecycle (`store/`, `driver/`):** Manages the data directory, locks, transactions, export, and `scribe.db`.
- **Per-record repositories (`repository/`):** Composes reads (`Snapshot`) and writes (`Tx`), one module per record family.
- **Shapes, codecs, and utilities (`contract/`, `codec/`, `digest.rs`, `redact.rs`, `printable.rs`, `error.rs`):** Owns pure record shapes, serialization checks, content digests, free-text redaction, the characters printed output escapes, and store errors/refusals.
- **Legacy file-store handling (`legacy/`):** Detects unmigrated file stores, imports archive directories, and handles legacy archive erasure.

## Main modules

```text
lib.rs               module declarations and crate-root re-exports
store/               Store (mod.rs), Snapshot (snapshot.rs), Tx and writes (tx.rs),
                     store-wide export (export.rs), provider sign-in (sign_in.rs),
                     worker lock and recorded workdirs (worker.rs), and test seeding (seed.rs)
legacy/              file-store archive rows, import, erasure and refusal
repository/          contexts and handles for entries, sessions, messages, proposals,
                     tags, groups, memory, marks, pickups and init targets; id resolution, format
                     stamps, tombstones and the documents' shared SQL and row mapping
codec/               record formats, bytes in and a record out, and the log check
driver/              storage mechanisms
  file.rs            the store's use of cw-fs: caps, root links, directory setup and shared filenames
  sqlite/            connection setup, WAL truncation, error mapping and write scope
    schema/          MIGRATIONS and each step grouped by table family
digest.rs            the content hashes records carry
redact.rs            redaction of persisted free-text fields
printable.rs         the characters printed output writes as escapes
error.rs             Error, Result, WriteRefusal, refusal codes and Skipped records
contract/            record shapes
fixture.rs           shared test records
testing.rs           test support
```

### Repositories, reads, and writes

Apps compose repositories through a `Snapshot` (`ReadOnly` handles with a `NoDatabase` callback when `scribe.db` is absent) or a `Tx` (`ReadWrite` handles carrying the active connection and database path).

Each write step runs inside a SQLite savepoint, so a refusal rolls back cleanly. While the transaction is open, the `request_after_commit` callback queues memory journal updates, format stamps, and archive file removals (`Later` work) on the pending write. Only after `commit_outer` succeeds does `Store::after_commit` consume and execute that queued work; a cleanup failure there does not roll the commit back — `Store::transaction_and_cleanup` returns it separately from the committed result, so the caller's audit outcome for the committed effects stands. Kit audit starts are not admitted by `Store::transaction` itself: the itemized app wrapper in `crates/scribe-core/src/composition/execute.rs` admits them (`handle.admit`) inside its `transaction_and_cleanup` closure, before that transaction commits.

### Layer and module orders

Top-level units import only strictly lower units so storage mechanisms stay decoupled from higher coordination (STD-02 R39):

```text
contract, printable < error < digest, redact < driver < codec < repository < legacy < store
```

`contract` and `printable` share the lowest level, and `digest` and `redact` the one above `error`; modules on one level may not import each other. `codec` performs no I/O and imports no `driver`. Three layers also declare strict internal orders:

| Layer | Declared import order (lowest first) |
|---|---|
| `store/` | `snapshot < tx < export < seed < sign_in < worker` |
| `contract/` | `provider < record < session < entry < handoff < tag < action < group < mark < memory < message < proposal` |
| `repository/` | `sealed < id < init_target < tombstone < stamp < document < message < memory < entry < group < mark < pickup < proposal < session < tag` |

### Persistence invariants

Calling apps enforce atomic product rules; the store enforces these persistence checks directly.

| Check | Location | What it protects |
|---|---|---|
| `forgotten_refusal` | `error.rs`, `repository/session/`, `repository/message.rs`, `crates/scribe-core/src/app/session/verb.rs` | Blocks writes, switches, or links on a forgotten session. |
| `refuse_file_store` | `legacy/refuse.rs` | Refuses an unmigrated pre-SQLite file store. |
| `check_log` | `codec/log.rs` | Validates session record log structure on read and write. |
| `validate_entry` | `codec/entry.rs` | Validates entry format and fields during serialization. |
| `Writer::scrub_journal` | `repository/memory/row.rs` | Scrubs erased sources from open memory journals. |
| `export_target_exists` | `store/export.rs::prepare_target` | Refuses an existing target that is not an empty, owner-only directory of this user. |

### Message catalog

`contract/message.rs` names message identities, stored byte revisions,
fidelity, coverage and the listing cursor. `repository/message.rs`
writes eligible messages through the existing pass and group paths.
`repository/message/read.rs` checks passage boundaries against the
retained revision and exposes catalog listing and neighbors. A page
shares one SQLite read snapshot with its generation check and binds
continuation to the store, scope and filters.

`driver/sqlite/schema/message.rs` appends V26 after the existing
pass-failure migration. Session deactivation removes coverage. Deletion paths
optimize the search index in the write transaction. Entry and memory erasure
reserve message keys, and session erasure keeps the session tombstone.

`driver/sqlite/schema/catalog.rs` holds V27 to V29, the anchor index of the
removed `scribe context`, and V33, which drops it with the stemmed message index
and rewrites the message triggers to keep only coverage and the generation.

`driver/sqlite/schema/session.rs` adds the catalog project override in V42.
`repository/session/row.rs` reads a missing override as null on earlier
schemas. The first write migrates the table. Export format 36 includes the
new column in JSONL and an explicit override in the control document.

### Upgrade boundary

Slices 1–10 migrated the old database directory into `driver/`, `codec/`, `repository/`, `legacy/`, and `store/`, keeping a scoped STD-02 R44 deviation for live archive erasure in `legacy/forget.rs`.

| Area | How it works |
|---|---|
| Schema migrations | `MIGRATIONS` in `driver/sqlite/schema/mod.rs` orders `cw-sqlite` steps across `meta.rs`, `memory.rs`, `session.rs`, `message.rs`, `catalog.rs`, `document.rs`, `group.rs`, `archive.rs`, `init_target.rs`, `place.rs`, and `summary.rs`. The group and session migrations share the replay check in `column.rs`. Writers apply pending steps on open. Readers refuse newer versions. |
| Legacy detection | `legacy/refuse.rs` (`file_store_items`, `refuse_file_store`, `refuse_before_write`) checks for unmigrated file stores before a writer is opened (`refuse_before_write`, via `Store::preflight_write` and `Store::begin`) and at write start (`import_at_write`), and via `Snapshot`'s `NoDatabase` port. |
| Archive import | `legacy/import.rs` imports `pre-sqlite-*` and `pre-issue-*` directories into `legacy/archive.rs` tables, queues their removal via `request_after_commit`, and `Store::after_commit` removes the files after commit. |
| Forget and core adapter | `Tx` coordinates live repository erasure with `legacy/forget.rs` archive erasure. `crates/scribe-core/src/app/store/migrate.rs` runs `check_migrate` and `Store::import_file_store` under lock; `scribe export` calls `Store::export`. |

### Public API

`scribe-core` and `scribe-tools` import these surfaces from `scribe_store`:

| Group | Exported items |
|---|---|
| Contract modules | `entry` (re-exporting its private `entry/record.rs`), `handoff`, `record`, `provider`, `session` (re-exporting `codec::log::{check_log, LogError}`). |
| Root shapes | `Provider`, `Pickup`, `ClaudeSeen`, `FormationHandoff`, `Group`, `LastGroup`, `NewGroup`, `Seat`, `SeatHold`, `MarkRecord`, `MarkState` and codes, plus memory, message, proposal, and tag shapes. |
| Store and utilities | `Store`, `Snapshot`, `Tx`, `repository`, `SessionLock`, `ImportFacts`, `Imported`, `HookRun`, `Running`, `SIGN_IN_DIR`, `SignIn`, `SignInFile`, `Swept`, `WorkerLock`, `WorkerTurn`, `ClaudeCapturePosition`, `ClaudeGroupCapture`, `DB_FILE`, `digest`, `Redactor`, `REDACTED_FIELDS`, `MIN_SECRET_CHARS`, `output_escapes`. |
| Errors and IDs | `error`, `Error`, `Result`, `WriteRefusal`, `refusal`, `forgotten_refusal`, `group_number`, `EntryList`, and session/memory read results. |

## Dependencies

- **Internal:** None.
- **Banned:** `clap`, `tracing-subscriber`, terminal crates, and direct `rusqlite` (`driver/sqlite/` uses `cw-sqlite`'s re-exported `rusqlite` only).

### Guards

| Guard | Rule | Why |
|---|---|---|
| SQLite confinement | Only `driver/sqlite/` names `cw_sqlite` or `rusqlite`; setup, checkpointing, and migrations go through `cw-sqlite`. | Keeps database driver coupling in one module. |
| Schema SQL boundary | Schema-changing SQL (`CREATE`, `ALTER`, `DROP`) is restricted to `driver/sqlite/schema/`. | Ensures every schema change goes through versioned `MIGRATIONS`. |
| Codec purity | `codec/` never imports `driver` or `cw-fs`. | Keeps serialization pure and testable without disk I/O. |
| File driver boundary | `driver/file.rs` imports only `error` and holds statement- and item-scoped `#[expect(clippy::disallowed_methods)]` and statement-scoped `#[expect(clippy::disallowed_types)]` beside `cw-fs`. | Prevents file utilities from pulling in higher store layers. |
| Lower-unit isolation | `repository/` and `legacy/` never name `Store`; `contract/` holds no `check_*` functions and reads no clock. | Prevents upward cycles and keeps record shapes pure. |
| Print and test-support lints | `lib.rs` denies `clippy::print_stdout` and `clippy::print_stderr`; `testing.rs` carries a module-wide `#![expect(clippy::disallowed_methods)]`. | Keeps production stdout clean while letting test helpers stage disk state. |

### Test support

The `test-support` feature exposes `fixture`, `Store::seed_records` (`seed.rs`), and `testing` (`StoreTestReads`, `StoreTestInternals`, and `codec`/`db`/`memory`/`redact` helpers).

## Entry points

- `crates/scribe-store/src/lib.rs`: crate root re-exports.

| File | `Store` entry points |
|---|---|
| `crates/scribe-store/src/store/mod.rs` | `Store::open`, `Store::lock_codex_ingestion`, `Store::audit_root`, `Store::preflight`, `Store::preflight_write` |
| `crates/scribe-store/src/store/snapshot.rs` | `Store::read`, `Store::read_snapshot` |
| `crates/scribe-store/src/store/tx.rs` | `Store::write`, `Store::write_with_cleanup`, `Store::transaction`, `Store::transaction_and_cleanup`, `Store::migration_pending`, `Store::import_file_store` |
| `crates/scribe-store/src/store/export.rs` | `Store::export`, `Store::hook_runs` |
| `crates/scribe-store/src/store/sign_in.rs` | `Store::claude_sign_in_path`, `Store::claude_sign_in_file`, `Store::claude_sign_in`, `Store::claude_sign_in_with_path`, `Store::save_claude_sign_in`, `Store::save_claude_sign_in_with_path`, `Store::forget_claude_sign_in` |
| `crates/scribe-store/src/store/worker.rs` | `Store::with_recorded_workdir`, `Store::lock_worker`, `Store::lock_worker_within`, `Store::workdirs_recorded`, `Store::worker_running` |
| `crates/scribe-store/src/store/seed.rs` | `Store::seed_records` (`test-support` only) |

For design intent, see [the store layout spec](../design/0-scribe/specs/store-layout.md), [the store spec](../design/0-scribe/specs/store.md), and [the store layout decision](../design/0-scribe/4_decisions.md#scribe-store-is-laid-out-by-what-each-unit-holds-driver-codec-repository-legacy-store).
