---
type: design
summary: "Spec (proposed, not built): scribe-store's db/ is split into driver/, codec/, repository/, legacy/ and store/, following the store layout of rust-cli-template; the file-by-file mapping, the import order, the slices, and what a second stage would still owe"
last_validated: 2026-12-05
---

# Spec: Store layout

> **Status: proposal.** Nothing here is built and no task is filed. It was written for the
> operator on 2026-12-05 against scribe at `33b0a664` [ORB-32340]. If approved it replaces
> the store section of [architecture.md](architecture.md) and supersedes two decisions
> ([below](#decisions-this-supersedes)).

`crates/scribe-store/src/db/` goes away. Each thing it holds moves to a unit named for it:
the storage mechanism to `driver/`, the record formats to `codec/`, the SQL of each record
family to `repository/`, the file store's leftovers to `legacy/`, and everything implemented
on `Store` to `store/`. The moves change no behaviour and no persisted byte.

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
- **`repository/` holds no SQL.** Its 3,260 lines are the record handles and the methods of
  `Store` behind them. Every statement is in `db/`. In
  [rust-cli-template](https://github.com/constellation-works/rust-cli-template) a
  repository is the SQL and row mapping of one record, and there is no `db` module.
- **`Store` is implemented in 21 places.** `impl Store` blocks sit in `lib.rs`, in ten
  `repository/` files, in six `db/` files and in `seed.rs`. A reader cannot find a
  method of `Store` by its unit.

The layout was a decision, not an accident. [ORB-27707] and [ORB-27921] settled `db/`,
`repository/` and `contracts/` before the template had a store layout to follow.

## Target tree

```
crates/scribe-store/src/
  lib.rs            the public face: re-exports only
  store/            Store and everything implemented on it
    mod.rs          Store (root, lock wait), open, preflight, the root layout, Skipped
    access.rs       Snapshot, Tx, ReadOnly, ReadWrite and the record handles' wiring
    write.rs        a store write as one transaction, and its after-commit work
    locks.rs        the session lock, rebuild checkpoints, the Codex-ingestion lock
    documents.rs    the documents as a whole: whether they moved in, stamps, export
    legacy.rs       the calls into legacy/: the import at the first write, the refusal
    ids.rs entries.rs proposals.rs tags.rs marks.rs pickups.rs
    groups.rs memory.rs messages.rs
    sessions/       mod.rs, export.rs
    seed.rs         seed records (test-support)
  legacy/           the file store's leftovers (STD-02 R44)
    archive.rs      rows of the archive tables
    import.rs       reading pre-sqlite-* and pre-issue-* directories
    forget.rs       erasure from imported archive rows
  repository/       SQL and row mapping, one module per record family
    tombstone.rs    the forgotten-session check every family's writers run
    memory.rs  messages.rs  sessions.rs  documents.rs
    groups/         mod.rs, claude.rs, close.rs
  codec/            the record formats: bytes in, a record out, no I/O
    mod.rs  entry.rs  log.rs
  driver/           one module per storage mechanism
    mod.rs
    files.rs        the store's use of cw-fs
    sqlite/
      mod.rs        DB_FILE, database(), the writers, WAL truncation, error mapping, meta
      scope.rs      the write scope and its nested transaction
      schema/
        mod.rs      MIGRATIONS, the one ordered list, and schema()
        meta.rs  memory.rs  sessions.rs  documents.rs  groups.rs  archive.rs
  contracts/  error.rs  digest.rs  redact.rs  fixtures.rs  testing.rs    unchanged
```

`schema/` sits beside the `mod.rs` that opens the database it migrates. Scribe has one
database, so there is one `schema/`, directly under `driver/sqlite/`.

## Unit rules

The top-level units import only earlier ones (STD-02 R39):

`contracts < error < digest, redact < driver < codec < repository < legacy < store`

- **`driver/`** sets a storage mechanism up and returns a handle. It holds no record query.
  Only `driver/sqlite/` names `cw_sqlite` or `rusqlite`, and a statement that changes the
  schema appears only under `driver/sqlite/schema/`.
- **`codec/`** converts bytes and records. It opens no file and no database.
- **`repository/`** holds every `SELECT`, `INSERT`, `UPDATE` and `DELETE` on a live table,
  with the mapping between a row and a contract type. Its functions take a connection or a
  root path. It never names `Store`.
- **`legacy/`** holds what exists only because a file store once did. It reads rows through
  `repository/` and never names `Store`.
- **`store/`** defines `Store` and holds every `impl Store` block. `Store`'s fields are
  private to it, so a method of `Store` written anywhere else does not compile. Visibility
  holds the rule (STD-02 R6); no grep repeats it.

Why the SQL and the record handles cannot share one unit yet: the importer in `legacy/`
reads session and document rows, and the forget of a session or an entry calls the
archive erasure in `legacy/`. The rows are below `legacy/` and the forget is above it.
One unit holding both would import `legacy/` and be imported by it.

## Where each current file goes

Whole files move unless the row lists items. A private helper follows its one caller.

| Today | Goes to |
|---|---|
| `db/mod.rs`: `DB_FILE`, `Conn`, `database`, `open_writer`, `open_new_writer`, `truncate_wal`, `truncate_wal_of`, `from_sqlite_error`, `write_error`, `db_error`, `meta`, `execute` | `driver/sqlite/mod.rs` |
| `db/mod.rs`: `MIGRATIONS`, `schema` | `driver/sqlite/schema/mod.rs` |
| `db/mod.rs`: the step constants, `migrate_v1`, `store_id`, `stamp`, `now` | `driver/sqlite/schema/<family>.rs` ([below](#schema-steps)) |
| `db/mod.rs`: `is_forgotten` | `repository/tombstone.rs` |
| `db/mod.rs`: `read_export`, `DbExport` | `store/sessions/export.rs`, its one caller |
| `db/scope.rs` | `driver/sqlite/scope.rs` |
| `db/files.rs` | `driver/files.rs` |
| `db/codec.rs`, `db/codec/entry.rs`, `db/log.rs` | `codec/mod.rs`, `codec/entry.rs`, `codec/log.rs` |
| `db/memory.rs`, `db/messages.rs` | `repository/memory.rs`, `repository/messages.rs` |
| `db/sessions.rs` | `repository/sessions.rs`; its `impl Store` block to `store/sessions/mod.rs` |
| `db/groups.rs`, `db/groups/claude.rs`, `db/groups/rows.rs` | `repository/groups/mod.rs`, `claude.rs`, `close.rs`; the `impl Store` block of `groups.rs` to `store/groups.rs`; the step constants to `schema/groups.rs` |
| `db/docs.rs` | `repository/documents.rs`; `V14` to `schema/documents.rs` |
| `db/archive.rs` | `legacy/archive.rs`; `V20` to `schema/archive.rs` |
| `db/import.rs` | `legacy/import.rs`; its `impl Store` block to `store/legacy.rs` |
| `db/import/forget.rs` | `legacy/forget.rs` |
| `db/documents.rs` | `store/documents.rs`; `import_at_write`, `file_store_items`, `refuse_file_store`, `file_store_error` and `LEGACY_MEMORY_PREFIX` to `store/legacy.rs` |
| `db/write.rs`, `db/locks.rs` | `store/write.rs`, `store/locks.rs` |
| `lib.rs`: `Store`, its `impl`, the layout constants, `Skipped` | `store/mod.rs` |
| `lib.rs`: `resolve_id_index`, `resolve_prefix`, `ambiguous_id` | `store/ids.rs`, with `repository/ids.rs` |
| `repository/mod.rs` | `store/access.rs` |
| `repository/<record>.rs`, `repository/sessions/export.rs` | `store/<record>.rs`, `store/sessions/export.rs` |
| `seed.rs` | `store/seed.rs` |

The placement of the items of `db/documents.rs` is by name. Their bodies were not read.

### Schema steps

A step moves as the same bytes, and `MIGRATIONS` keeps its order, so no shipped step is
renumbered (STD-03 R23). A step lives in the file of the first table it creates, or of the
table it alters when it creates none. Scribe's steps create several tables of one family
at once, so the files are per family, not per table.

| File | Steps |
|---|---|
| `schema/meta.rs` | `V1` (it also creates `messages` and the first memory tables), `migrate_v1`, `store_id` |
| `schema/memory.rs` | `V2` |
| `schema/sessions.rs` | `V3`, `V4`, `V8`, `V10` |
| `schema/documents.rs` | `V5`, `V7`, `V14`, `V17`, and step 21 (today an unnamed string) as `V21` |
| `schema/groups.rs` | `V9`, `V11`, `V12`, `V13`, `V15`, `V18`, `V19`, `REMOVE_GROUP_CAPTURE_SCHEMA` |
| `schema/archive.rs` | `V6`, `V16`, `V20` |

## Slices

Each slice is move-only: whole items and whole `impl` blocks move, bodies do not change,
and visibility widens to `pub(crate)` only where a move needs it. Each leaves the gates
green and updates what names the moved paths: `ARCHITECTURE.md`,
[architecture.md](architecture.md), `scripts/check-dependency-direction.sh`, the agent
guide (`AGENTS.md` points at `db/write.rs`, `db/codec.rs` and `db/mod.rs`) and
`docs/footprint-companions.md`.

| # | Slice | Moves | About |
|---|---|---|---|
| 1 | `driver/` and `codec/` | `db/mod.rs`, `scope.rs`, `files.rs`, `codec.rs`, `codec/entry.rs`, `log.rs` | 2,300 lines |
| 2 | `store/` | `lib.rs`'s `Store`, all of today's `repository/`, `db/write.rs`, `db/locks.rs`, `db/documents.rs`, and every `impl Store` block left in `db/` | 4,600 lines |
| 3 | `repository/` | the table files of `db/` into the name slice 2 freed | 4,300 lines |
| 4 | `legacy/` | `db/archive.rs`, `db/import.rs`, `db/import/forget.rs`; `db/` is deleted | 1,200 lines |

Slice 1 comes first because every other unit imports it. Slice 2 comes before slice 3
because slice 3 reuses the name `repository/`. Slices 3 and 4 can run in either order.
The four touch the same gate script and architecture pages, so they run one at a time.

No path outside the crate changes. `scribe-core` and `scribe-tools` name no
`scribe_store::repository::…` path today; they use the crate root's re-exports, which
each slice keeps.

## What this does not do

These are the differences from the template that a move cannot close. They need a design
of their own, and nothing here plans them.

- **The handles do not hold the SQL.** In the template a caller reaches a record only
  through `snapshot.<record>()` and `tx.<record>()`, and the repository behind them is
  private. Scribe's handles hold a `&Store` and forward to its methods, so after these
  slices the SQL (`repository/`) and the handles (`store/`) are still two units.
- **A snapshot does not pin one read.** Each repository call opens its own read of the
  database.
- **Forget, export and the file-store import are store operations.** STD-02 R40 puts a
  flow that spans records in the calling app, with the store supplying the transaction.
- **The live path still calls `legacy/`.** A forget erases from the archive rows, so
  `legacy/` is not called only at open and upgrade, which is what R44 asks.
- **`Store` hides edges.** `store/write.rs` calls `Store::import_at_write`, a method call
  that no import line shows. Slice 2 puts both ends in `store/`, so the edge is inside one
  unit; it is still a call from the write path into the legacy import.

Also left alone: `contracts/` (the template says `contract/`), the three test-support
files (the template has one `test_support.rs`), the `migration_tests` module written
inline in `db/groups.rs` (STD-02 R19), and the files past 800 lines (`groups.rs`,
`sessions.rs`, `repository/memory.rs`, `repository/sessions.rs`; STD-02 R18).

## Decisions this supersedes

- [Scribe is laid out by app, in four crates](../4_decisions.md#scribe-is-laid-out-by-app-in-four-crates-scribe-core-store-and-tools):
  only its store layout (`db/`, `repository/`, `contracts/`). The four crates, one
  repository per record and shapes-only contracts stand.
- [Legacy readers, migrations and the importer stay spread (STD-02 R44)](../4_decisions.md#legacy-readers-migrations-and-the-importer-stay-spread-std-02-r44),
  taken at the operator's direction on 2026-11-26 [ORB-28767]. Slice 4 gathers the
  importer and the archive erasure into `legacy/`. The migration steps go to
  `driver/sqlite/schema/` and not to `legacy/`, because they are the live schema. The
  deviation shrinks to the forget's call into `legacy/`.

A decision entry recording both is written when the operator approves this spec.

## Checks before a slice is filed

Each is an assumption this spec makes and did not verify.

- **Steps are identified by position.** A search of `cw-sqlite` found no checksum of a
  step's text. If one exists, slice 1 must keep each step's bytes and nothing else.
- **`Store`'s fields.** Six expressions outside a method of `Store` read `store.root` or
  `store.lock_wait`. Slice 2 moves their files into `store/`; any that stay outside need
  an accessor.
- **The cycle gate and the crate root.** Moved files name `Store` as `crate::Store`. The
  gate must see that path as an edge to `store/`, or the order above is not checked.
- **`repository/` after slice 2.** Between slices 2 and 3 there is no `repository/` unit,
  and the gate's rules that name it must not fail on its absence.
- **Nothing was compiled.** The mapping comes from each file's item list and import
  lines, not from a trial move.

## Choices for the operator

1. **The names.** Today's `repository/` becomes `store/` and the name `repository/` goes
   to the SQL, which is what the template means by it. The alternative keeps `repository/`
   as it is and gives the SQL a new name (`table/`), with less churn and a vocabulary the
   template does not have. Recommended: the template's names.
2. **Whether `legacy/` is gathered now.** Slice 4 reverses the direction of 2026-11-26.
   The alternative leaves the importer in `repository/` beside the rows it reads.
   Recommended: gather it, since the importer and the archive erasure are 1,200 lines that
   no live record needs.
3. **Whether to stop here.** The second stage under
   [What this does not do](#what-this-does-not-do) is the larger half of the distance to
   the template. Recommended: decide after these four slices land.

## Task References

- [ORB-32340] — the advisor record in which the operator asked for this design
- [ORB-27707] — split scribe into four crates and settled `db/` and `repository/`
- [ORB-27921] — carried the migration to the layout by app
- [ORB-28767] — recorded that legacy readers, migrations and the importer stay spread
