---
type: guide
summary: Find where scribe keeps its data, export it, and read its audit log.
created_date: 2026-12-09
updated_date: 2026-12-28
reader: someone who wants to know where scribe keeps its files and how to take them out
question: where does scribe keep my data, and how do I export it or read its audit log?
---

# Data directory

Scribe keeps your records in `scribe.db` in its data directory, `~/.scribe` unless you set another; `scribe export <dir>` writes them out, and `audit.jsonl` beside the database logs each mutating command.

## Where the data lives

Scribe picks its data directory in this order: `--root <dir>`, else `$SCRIBE_ROOT`, else `~/.scribe`. Inside that directory, scribe keeps five main paths:

| Path | What it holds |
| --- | --- |
| `scribe.db` | SQLite database holding entries, proposals, tags, pickups, annotation marks, and session records. |
| `audit.jsonl` | Write-ahead audit log of mutating commands, kept beside `scribe.db`. |
| `memory/` | Memory files, kept on disk rather than in the database. |
| `sign-in/` | Scribe's own sign-in for its summaries, which you create. It stays on this machine: an export never includes it, and you make a new one on another machine. `scribe summaries off --forget-sign-in` deletes it; that does not cancel the token. |
| `config.toml` | Configured tags, catalog cadence, the daily limit of summaries, redaction, and activity instructions. The `[sessions]` `inactive_after_days` key is accepted and ignored since 0.8.0. |

The full directory layout and every config key are documented in the [store spec](../design/0-scribe/specs/store.md).

## Export your data

Run `scribe export <dir>` to write your records out as Markdown (the default, `--as markdown`), or pass `--as jsonl`:

- `markdown`: writes the old store's files (`sessions/`, `entries/`, `control.json`, `proposals.json`, `tags.json`, `marks.json`, `pickups.json`, `audit.jsonl`).
- `jsonl`: writes one line per row, `<table>.jsonl` per table.

Neither export includes the legacy archive tables.

Scribe creates `<dir>` owner-only. An existing directory must be empty, belong to you and be owner-only (`chmod 700 <dir>`); any other is refused and nothing is written. A path that goes back up with `..` from a directory that does not exist is refused too.

On macOS, a shared folder can have an access control list whose entries new files inherit. Scribe does not detect that, whether it creates `<dir>` inside such a folder or `<dir>` is owner-only and has such a list itself. Export to a new directory inside a folder that is not shared. [SECURITY.md](../../SECURITY.md#known-limits) describes this limit.

## Migrating older file stores

Earlier builds moved a file store into SQLite at its first write and kept the old files in `pre-sqlite-<date>/` (and converted issues in `pre-issue-<date>/`). This build's first write, or `scribe store migrate`, imports those directories into `scribe.db`'s archive tables and removes them.

This build no longer reads an unmigrated file store: one whose records never moved is refused, so migrate it with an earlier build first.

## What is refused and what is audited

Scribe refuses to open a store in three cases:

- Another user owns the store, or a group or other permission bit is set on it.
- A store file is a symbolic link.
- A record was written by a newer build.

Read commands (`list`, `show`, `search`, `brief`, `transcript`, and `export`) only read: they take no lock and write nothing, including audit lines. Direct writes, [session passes](sessions.md) and memory refreshes, and `session deactivate` and `session activate` are audited.

## Store format

Each build writes the store format named `FORMAT` in `crates/scribe-store/src/codec/mod.rs` in exports and database stamps, and refuses any newer format. The [store spec](../design/0-scribe/specs/store.md) lists what each format changed.

## The audit log

Scribe's audit kit (its shared CLI audit runtime) writes mutating commands to `audit.jsonl` beside `scribe.db` in two phases:

- For a single-record command, the kit writes a `phase: "started"` row before it runs and a `phase: "outcome"` row after it finishes; both rows share a generated pairing `id`.
- An itemized command admits one `started` row per item inside its write transaction, then writes one `outcome` row per item after it finishes. An itemized failure before admitting an item can appear as a standalone failure row.
- The kit reader pairs each start and outcome into one logical record, which `scribe export` writes once. A start row without an outcome is emitted with `status: "unknown"`.

Each representation carries these fields:

| Form | Fields |
| --- | --- |
| Raw row in `audit.jsonl` | `format`, `phase`, the pairing `id`, and the logical record metadata. |
| Logical record | `at`, `surface`, `self_reported_actor` (includes `--author` when supplied), `euid`, `command`, `status`, `target`, `instruction_session`, `instruction_message`, `error_code`, and `duration_ms`. |
| Exported record (`scribe export`) | Omits `phase` and the pairing `id`; adds `format` and the `author` compatibility alias. |

The audit log contains identifiers and audit metadata only: instruction text and record text are never logged.

Audited mutating commands that reach admission leave audit lines in `audit.jsonl`, including refusals after admission. Compatibility preflight refusals such as `store_too_new` happen before admission and leave the audit log unchanged.
