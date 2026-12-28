---
type: design
summary: "Spec (built; all ten slices complete): scribe-store's db/ is split into driver/, codec/, repository/, legacy/ and store/, following the store layout of rust-cli-template; each record's SQL joins its handle and the methods of Store behind it fold in, leaving Store, Snapshot and Tx; the file-by-file mapping, the import order and the ten slices"
created_date: 2026-12-05
updated_date: 2026-12-27
last_validated: 2026-12-05
---

# Spec: Store layout

> **Status: built.** Written for the operator on 2026-12-05 against
> scribe at `33b0a664` [ORB-32340], and approved by merging it on 2026-12-06 with both
> recommended choices. It replaces the store section of [architecture.md](architecture.md)
> slice by slice and supersedes two decisions ([below](#decisions-this-supersedes)). The
> [slice table](#slices) records all ten built slices. Amended on 2026-12-08
> for slice 2, with the operator's approval: [the import types](#slice-2-and-the-import-types)
> [ORB-33736].

`crates/scribe-store/src/db/` goes away. The storage mechanism moves to `driver/`, the
record formats to `codec/` and the file store's leftovers to `legacy/`. Each record's SQL
joins its handle in `repository/`, and the methods of `Store` behind that handle fold into
it. What is left of `Store` is `store/`: `Store`, `Snapshot`, `Tx` and the export. No
persisted byte changes.

**Contents**

- [Why This Exists](#why-this-exists)
- [Target tree](#target-tree)
- [Unit rules](#unit-rules)
- [Where each current file goes](#where-each-current-file-goes)
- [Slices](#slices)
- [What this does not do](#what-this-does-not-do)
- [Decisions this supersedes](#decisions-this-supersedes)
- [Checks before a slice is filed](#checks-before-a-slice-is-filed)
- [Choices for the operator](#choices-for-the-operator)
- [Task References](#task-references)

## Why This Exists

`db/` is 19 files and 8,714 lines, and it holds five different things:

| What | Files in `db/` | Lines |
|---|---|---|
| The mechanism: opening `scribe.db`, the migration list, the write scope, the file layer | `mod.rs`, `scope.rs`, `files.rs` | 1,185 |
| The record formats | `codec.rs`, `codec/entry.rs`, `log.rs` | 1,147 |
| SQL and row mapping per table family | `sessions.rs`, `groups.rs`, `groups/claude.rs`, `groups/rows.rs`, `memory.rs`, `messages.rs`, `docs.rs` | 4,303 |
| The file store's leftovers: archive tables, the importer, erasure from archives | `archive.rs`, `import.rs`, `import/forget.rs` | 1,224 |
| Methods of `Store`: the write transaction, locks, the documents as a whole | `write.rs`, `locks.rs`, `documents.rs` | 855 |

Three things follow from that.

- **The name says nothing.** STD-02 R43 asks that a unit say what it owns. `db/` owns
  "everything that touches `scribe.db`", which is most of the crate.
- **`repository/` holds no SQL.** In
  [rust-cli-template](https://github.com/constellation-works/rust-cli-template) a
  repository is the SQL and row mapping of one record, and there is no `db` module.
  Scribe's record handles hold a `&Store` and forward to its methods; every statement is
  in `db/`.
- **`Store` is implemented in 21 places.** Its `impl` blocks hold 2,624 lines across
  `lib.rs`, ten `repository/` files, six `db/` files and `seed.rs`. The handles
  themselves are 1,461 lines. A reader cannot find a method of `Store` by its unit.

The layout was a decision, not an accident. [ORB-27707] and [ORB-27921] settled `db/`,
`repository/` and `contract/` before the template had a store layout to follow.
`repository/mod.rs` already says where it is headed: the verbs still on `Store` "move
onto this surface in the steps that follow, and are then removed".

## Target tree

```
crates/scribe-store/src/
  lib.rs            the public face: re-exports only
  store/            the store as a caller holds it
    mod.rs          Store: open, preflight, the data root and advisory lock
    snapshot.rs     Snapshot: the read context and each record's read handle
    tx.rs           Tx: one write, each record's handle, the write under way, after-commit work
    export.rs       scribe export: every record family written out as files
    seed.rs         seed records (test-support)
  legacy/           the file store's leftovers (STD-02 R44)
    archive.rs      rows of the archive tables
    import.rs       reading pre-sqlite-* and pre-issue-* directories; the import at the first write
    forget.rs       erasure from imported archive rows
    refuse.rs       refusing a root that still holds a file store
  repository/       one module per record: its handle, its SQL, its row mapping
    mod.rs          Access, ReadOnly, ReadWrite, and what a handle holds
    ids.rs          an exact id or a unique prefix, for any record
    tombstone.rs    the forgotten-session check every family's writers run
    stamps.rs       the format stamps an older build reads
    documents.rs    the row shape entries, claims, tags, marks and pickups share
    entries.rs  proposals.rs  tags.rs  marks.rs  pickups.rs  messages.rs
    sessions/  groups/  memory/
  codec/            the record formats: bytes in, a record out, no I/O
    mod.rs  entry.rs  log.rs
  driver/           one module per storage mechanism
    mod.rs
    files.rs        cw-fs, directory helpers and shared filenames
    sqlite/
      mod.rs        DB_FILE, database(), the writers, WAL truncation, error mapping, meta, schema(), stamp
      scope.rs      the write scope and its nested transaction
      column.rs     how a record field is stored as a column: the kinds, the JSON and SQLite conversion, column quoting
      schema/
        mod.rs      MIGRATIONS, the one ordered list, and nothing else
        meta.rs  memory.rs  session.rs  document.rs  group.rs  archive.rs
  error.rs (including Skipped)
  digest.rs  redact.rs  fixture.rs  testing.rs
  contract/  record shapes
```

`schema/` sits beside the `mod.rs` that opens the database it migrates. Scribe has one
database, so there is one `schema/`, directly under `driver/sqlite/`. It holds only
schema: the step list, each step's statements, and a helper that only a step calls.

A record family past 800 lines is a directory split along its responsibilities
(STD-02 R18). `sessions/`, `groups/` and `memory/` are; the slice that builds each
chooses its files.

## Unit rules

The top-level units import only earlier ones (STD-02 R39):

`contract < error < digest, redact < driver < codec < repository < legacy < store`

- **`driver/`** sets a storage mechanism up and returns a handle. It holds no record query.
  Only `driver/sqlite/` names `cw_sqlite` or `rusqlite`, and a statement that changes the
  schema appears only under `driver/sqlite/schema/`.
- **`codec/`** converts bytes and records. It opens no file and no database.
- **`repository/`** holds, per record, the handle a caller uses and every `SELECT`,
  `INSERT`, `UPDATE` and `DELETE` behind it. It names neither `Store` nor `legacy/`.
- **`legacy/`** holds what exists only because a file store once did. It reads live rows
  through `repository/` and never names `Store`.
- **`store/`** holds `Store`, `Snapshot` and `Tx`, the write they run and the export.
  `Store` has no method for a single record. Its fields are private to `store/`, so one
  written elsewhere does not compile (STD-02 R6).

### What a handle holds

A handle holds a context that `repository/mod.rs` defines and `Snapshot` or
`Tx` builds:

- **For a read:** the root, and what to do when there is no database. The second is a
  port (STD-02 R42): `repository/` declares it and `store/snapshot.rs` supplies
  `legacy::refuse`. Six reads call that refusal today.
- **For a write:** the connection of the write under way, and a place to ask for work
  after the commit. `Store::write` begins the transaction before its closure runs, and
  `open_writer` returns the write under way for a root, so a `Tx` has the connection to
  hand out.

The SQL functions already take a root and a lock wait, or a connection and a path. None
takes a `Store`.

### Why `Snapshot` and `Tx` are in `store/`

The template keeps them in `repository/mod.rs`. Scribe cannot, because two things a `Tx`
or a `Snapshot` does reach `legacy/`, which is above `repository/`:

- a forget erases from the archive rows (`legacy::forget::scrub_entry` and
  `legacy::forget::scrub_session`);
- a read of a root with no database asks whether a file store is still there.

`legacy/` cannot go below `repository/` either: the importer reads tombstones and the
pending archive forgets from live tables. So the live half of a forget is the handle's,
the archive half is `legacy::forget`, and `store/tx.rs` runs both in the one write.

## Where each current file goes

A private helper follows its one caller.

| Today | Goes to |
|---|---|
| `db/mod.rs`: `DB_FILE`, `Conn`, `database`, `open_writer`, `open_new_writer`, `truncate_wal`, `truncate_wal_of`, `from_sqlite_error`, `write_error`, `db_error`, `meta`, `execute`, `schema`, `stamp` | `driver/sqlite/mod.rs` |
| `db/mod.rs`: `MIGRATIONS` | `driver/sqlite/schema/mod.rs` |
| `db/mod.rs`: the step constants, `migrate_v1`, and `store_id` and `now`, which only `migrate_v1` calls | `driver/sqlite/schema/<family>.rs` ([below](#schema-steps)) |
| `db/mod.rs`: `is_forgotten` | `repository/tombstone.rs`, in the fold that takes its last `db/` caller ([decision](../4_decisions.md#scribe-store-is-laid-out-by-what-each-unit-holds-driver-codec-repository-legacy-store)) |
| `db/mod.rs`: `read_export`, `DbExport` | `store/export.rs`, its one caller |
| `db/scope.rs` | `driver/sqlite/scope.rs` |
| `db/files.rs`; `lib.rs`: `prepare_dir`, `prepare_subdir`, `root_exists` | `driver/file.rs`, as functions of a root |
| `db/codec.rs`, `db/codec/entry.rs`, `db/log.rs` | `codec/mod.rs`, `codec/entry.rs`, `codec/log.rs` |
| `db/messages.rs` and the `Store` methods in `repository/message.rs` | `repository/message.rs` |
| `db/docs.rs` | `repository/document.rs`; `V14` to `schema/document.rs` |
| The `Store` methods in `repository/entry.rs`, `proposals.rs`, `tags.rs`, `marks.rs`, `pickups.rs` | the handle in the same file |
| `db/sessions.rs`, `db/locks.rs` and the `Store` methods in `repository/session.rs` | `repository/session/` |
| `db/groups.rs`, `db/groups/claude.rs`, `db/groups/rows.rs` | `repository/group/`; the step constants to `schema/group.rs` |
| `db/memory.rs` and the `Store` methods in `repository/memory.rs` | `repository/memory/` |
| `db/archive.rs` | `legacy/archive.rs`; `V20` to `schema/archive.rs` |
| `db/import.rs` | `legacy/import.rs` |
| `db/import/forget.rs` | `legacy/forget.rs` |
| `db/documents.rs`: `import_at_write` | `legacy/import.rs` |
| `db/documents.rs`: `file_store_items`, `refuse_file_store`, `file_store_error`, `document_has_content`, `LEGACY_MEMORY_PREFIX` | `legacy/refuse.rs` |
| `db/documents.rs`: `read_db`, `read_or_empty`, `documents_moved` | the read context in `repository/mod.rs`; the moved check is part of `legacy/refuse.rs` in slice 9 |
| `db/documents.rs`: `stamp_format`, `write_stamps`; `Store::check_stamp` | `repository/stamp.rs` |
| `db/documents.rs`: `export_documents`; `db/export.rs` (from `repository/session/export.rs` in slice 9) | `store/export.rs` |
| `db/write.rs`: the pending write, `transaction`, `step`, `begin`, `after_commit`, `After` | `store/tx.rs` |
| `db/write.rs`: `Imported`, `Move`, `ImportCheck`, `ImportFacts` and `archives_pending` | `legacy/import.rs` in slice 9 ([below](#slice-2-and-the-import-types)) |
| `db/write.rs`: `Store::migration_pending` and `Store::import_file_store` | store-wide methods in `db/write.rs` in slice 9, calling `legacy/import.rs`; move with `Store` in slice 10 |
| `lib.rs`: `Store`, `open`, `preflight` | `store/mod.rs` |
| `lib.rs`: the shared filenames, default lock wait, `Skipped` | `driver/file.rs`, `driver/sqlite/mod.rs`, `error.rs` respectively |
| `lib.rs`: `resolve_id_index`, `resolve_prefix`, `ambiguous_id` | `repository/id.rs` |
| `repository/mod.rs`: `Snapshot`, `Tx`, `read`, `write`, `write_with_cleanup` | `store/snapshot.rs`, `store/tx.rs` |
| `repository/mod.rs`: `Access`, `ReadOnly`, `ReadWrite`, the handle types | stay |
| `seed.rs` | `store/seed.rs` |

The items of `db/documents.rs` and `db/locks.rs` are placed by name. Their bodies were
not read. `db/write.rs`, `db/archive.rs`, `db/import.rs` and `db/import/forget.rs` were
read at `fc3aee21` for the slice-2 amendment.

### Schema steps

A step moves as the same bytes, and `MIGRATIONS` keeps its order, so no shipped step is
renumbered (STD-03 R23). A step lives in the file of the first table it creates, or of the
table it alters when it creates none. Scribe's steps create several tables of one family
at once, so the files are per family, not per table.

| File | Steps |
|---|---|
| `schema/meta.rs` | `V1` (it also creates `messages` and the first memory tables), `migrate_v1`, `store_id`, `now` |
| `schema/memory.rs` | `V2` |
| `schema/session.rs` | `V3`, `V4`, `V8`, `V10`, `V38` (`session_unread`) |
| `schema/document.rs` | `V5`, `V7`, `V14`, `V17`, and step 21 (today an unnamed string) as `V21` |
| `schema/group.rs` | `V9`, `V11`, `V12`, `V13`, `V15`, `V18`, `V19`, `REMOVE_GROUP_CAPTURE_SCHEMA` |
| `schema/archive.rs` | `V6`, `V16`, `V20` |

The later message catalog step lives in
`schema/message.rs` (`migrate_v26`); the anchor generation step appends
`schema/catalog.rs` (`migrate_v27`, `migrate_v28`, `migrate_v29`, and `V33`, which drops it), and the saved
places `schema/place.rs` (`V32`), and the summary switches and refused
sign-ins, the worker's records, the profile's writer and init's question
`schema/summary.rs` (`V34` to `V37`, and `V39`). The times of ended sessions that stay unread are in
`schema/session.rs` (`V38`), beside its earlier steps.
The [store schema](./store.md#tables-version-39) lists the current tables
and their owners.

## Slices

Two kinds. A **move** carries whole items and whole `impl` blocks and widens visibility
to `pub(crate)` only where the move needs it. It changes no body, except that a path
written inline that names a moved item is retargeted, as a `use` line is. An item that a
body left behind names stays where it is when the unit it would move to imports the unit
it leaves (STD-02 R39), and moves in the slice that takes its last such caller. A
**fold** takes one
record family: its SQL file moves into `repository/`, the body of each `Store` method
behind its handle becomes the handle's own, and the `Store` method is deleted. A fold
changes signatures, so its review is not a diff of moved lines.

| # | Slice | Kind | What | About | State |
|---|---|---|---|---|---|
| 1 | `driver/` and `codec/` | move | `db/mod.rs`, `scope.rs`, `files.rs`, `codec.rs`, `codec/entry.rs`, `log.rs` | 2,300 lines | built [ORB-32790] |
| 2 | `legacy/` | move | `db/archive.rs`, `import.rs`, `import/forget.rs`, and the file-store items of `db/documents.rs` and `db/write.rs`; the four import type definitions stay | 1,400 lines | built [ORB-32791] |
| 3 | The handle context | change | `repository/mod.rs` gains the read and write contexts and the missing-database port; each handle holds its context beside `&Store` | new code, under 200 lines | built [ORB-32792] |
| 4 | messages | fold | `db/messages.rs` | 72 lines of `Store` methods | built [ORB-32793] |
| 5 | documents | fold | `db/docs.rs`; entries, proposals, tags, marks, pickups | 321 | built [ORB-32794] |
| 6 | groups | fold | `db/groups.rs`, `groups/claude.rs`, `groups/rows.rs` | 173 | built [ORB-32795] |
| 7 | sessions | fold | `db/sessions.rs`, `db/locks.rs` | 569 | built [ORB-32796] |
| 8 | memory | fold | `db/memory.rs` | 600 | built [ORB-32797] |
| 9 | `legacy/` off `Store` | fold | the importer and refusal become functions; `Tx` coordinates the two halves of a forget; the import types leave `db/write.rs` and the store-wide exporter joins `db/` | 300 | built [ORB-32798] |
| 10 | `store/` | move | `Store`, `Snapshot`, `Tx`, the write, the export and `seed.rs`; `db/` is deleted | 1,300 lines | built [ORB-32799] |

Slice 1 comes first because every other unit imports it. Until slice 10, `db/mod.rs`
re-exports what a move took out under the `db::` names the unmoved bodies call, where
the unit that received it does not import `db/`. Slice 4 is the smallest fold
and proves the context of slice 3 before a large family depends on it. Slices 4 to 8
can run in any order after slice 3, one at a time: each touches `repository/mod.rs`,
the gate script and the architecture pages. `Store` stays at the crate root until
slice 10, when nothing below it names it.

The five small records of slice 5 share one SQL file, `db/docs.rs`, so they fold
together. Slice 7 also moves the shared forgotten-session check to
`repository/tombstone.rs`, as its last caller in `db/` moved with the sessions.
`Store::lock_codex_ingestion` remains the public entry point for a hook's
advisory file lock outside the write transaction and forwards to the session
checkpoint module.

### Slice 2 and the import types

`legacy/` imports `db/` until the folds: the importer reads tombstones and pending
archive forgets from the live tables, and the archive erasure reads `db/docs.rs`. So
`db/` names nothing in `legacy/`, and re-exports nothing of it (STD-02 R39). The slice
as first written closed the cycle `db -> legacy -> db` in two places [ORB-32791]:

- **The pending write holds the import types.** `Pending` in `db/write.rs` has a
  `Move`, an `ImportCheck` and an `Imported`. Their definitions and that of
  `ImportFacts` stay in `db/write.rs`, the lower unit, as `is_forgotten` stayed in
  slice 1. The `impl ImportFacts` block goes to `legacy/import.rs` with
  `archives_pending`, which it calls and which reads the archive rows, and with
  `Store::migration_pending` and `Store::import_file_store`, which the mapping had not
  placed.
- **Three bodies name a moved module by its path.** `archives_pending` calls
  `db::archive::imported`, and `repository/entry.rs` and `repository/session.rs`
  call `crate::db::import::scrub_entry` and `scrub_session`. A re-export under the old
  `db::` name would be an import of `legacy/` by `db/`, so slice 2 retargets those
  three paths and nothing else in a body.

Slice 9 moved those definitions into `legacy/import.rs`. The write passes the
root and its write context to `import_at_write`; the legacy importer calls the
repository directly for live rows. The exporter joined the rest of the store-wide
code in `db/` so the write can call `legacy/` without an import cycle. Slice 10
moves that store-wide code to `store/`.

Each slice leaves the gates green and updates what names the paths it moved:
`ARCHITECTURE.md`, [architecture.md](architecture.md),
`scripts/check-dependency-direction.sh`, the agent guide (`AGENTS.md` points at
`store/tx.rs`, `codec/mod.rs` and `driver/sqlite/schema/`) and `docs/footprint-companions.md`.

No path outside the crate changes in slices 1 to 8. `scribe-core` and `scribe-tools`
name no `scribe_store::repository::…` path today; they use the crate root's re-exports
and the handles' methods. Slice 9 changes the three forget call sites to
`tx.erase_session` and `tx.erase_entry_residue`.

## What this does not do

- **A snapshot does not pin one read.** Each handle call opens its own read of the
  database, as today. Pinning one is a behaviour change.
- **The live path still calls `legacy/`.** A forget erases from the archive rows, so
  `legacy/` is not called only at open and upgrade, which is what STD-02 R44 asks.
- **The export stays in the store.** STD-02 R40 puts a flow that spans records in the
  calling app. `store/export.rs` is one.

Also left alone: the layout of the
test-support modules other than the seed move. The group
`migration_tests` module stays inline in `repository/group/membership.rs`
(STD-02 R19).

## Decisions this supersedes

- [Scribe is laid out by app, in four crates](../4_decisions.md#scribe-is-laid-out-by-app-in-four-crates-scribe-core-store-and-tools):
  only its store layout (`db/`, `repository/`, `contract/`). The four crates, one
  repository per record and shapes-only contracts stand.
- [Legacy readers, migrations and the importer stay spread (STD-02 R44)](../4_decisions.md#legacy-readers-migrations-and-the-importer-stay-spread-std-02-r44),
  taken at the operator's direction on 2026-11-26 [ORB-28767]. Slices 2 and 9 gather the
  importer and the archive erasure into `legacy/`. The migration steps go to
  `driver/sqlite/schema/` and not to `legacy/`, because they are the live schema. The
  deviation shrinks to the forget's call into `legacy/`.

[The decision entry](../4_decisions.md#scribe-store-is-laid-out-by-what-each-unit-holds-driver-codec-repository-legacy-store) records both, and why `is_forgotten` stays in `db/` after
slice 1: moving it while its callers are in `db/` closes an import cycle (STD-02 R39).

## Checks before a slice is filed

All ten slices are built, so these checks are kept as the record of what the spec assumed before the build. Each is an assumption this spec makes and did not verify.

- **Steps are identified by position.** A search of `cw-sqlite` found no checksum of a
  step's text. If one exists, slice 1 must keep each step's bytes and nothing else.
- **After-commit work.** Six places asked for it through `Store::after`, which wrote to a
  thread-local in `db/write.rs`: the memory journal once, the stamps and the importer
  five times. `Store::after` and `db/` are gone: pending writes are a thread-local in
  `store/tx.rs`, and a handle asks for after-commit work through the `AfterCommit` port
  that `WriteContext` holds (`repository/mod.rs`). Slice 3 had to give the write context
  the same request without `repository/` importing `store/`.
- **The forget's order.** Slice 9 keeps the archive scrub between session
  registration and live erasure. `Tx::erase_session` runs all three on the same
  connection inside one savepoint.
- **Methods of `Store` that call each other across records.** `export_documents` calls
  `load_entries`, and `erase_session` calls `erase_session_memory`. Each fold turns such
  a call into one between handles; the full list was not made.
- **The gate between slices.** The order above holds from slice 10. Until then `impl
  Store` blocks sit in several units, and the gate keeps its present rules plus those
  the finished units already meet. Whether it reads `crate::Store` as an edge was not
  checked.
- **Nothing was compiled.** The mapping comes from each file's item list, its import
  lines and the bodies of `db/write.rs`, `repository/mod.rs`, `repository/message.rs`
  and `repository/pickup.rs`. The slice-2 amendment was not compiled either, and the
  gate was not run on its layout: its list of edges comes from a search of
  `crates/scribe-store/src` at `fc3aee21`. That `db/` imports nothing from
  `repository/` is taken from the decision entry.

## Choices for the operator

1. **Whether `legacy/` is gathered now.** Slices 2 and 9 reverse the direction of
   2026-11-26. The alternative leaves the importer beside the rows it reads.
   Recommended: gather it, since the importer and the archive erasure are 1,200 lines
   that no live record needs.
2. **Where `Snapshot` and `Tx` live.** `store/`, as above, or `repository/mod.rs` as in
   the template. The template's place needs `legacy/` below `repository/`, which means
   moving the tombstone and pending-forget queries into `legacy/`. Recommended:
   `store/`.

## Task References

- [ORB-32340] — the advisor record in which the operator asked for this design
- [ORB-32790] — slice 1: `driver/` and `codec/`, and the decision entry
- [ORB-32799] — slice 10: the store facade, read view, writes and export
- [ORB-32791] — slice 2: `legacy/`; its first run stopped on the import cycle
- [ORB-33736] — the advisor record of the slice-2 amendment
- [ORB-27707] — split scribe into four crates and settled `db/` and `repository/`
- [ORB-27921] — carried the migration to the layout by app
- [ORB-28767] — recorded that legacy readers, migrations and the importer stay spread
