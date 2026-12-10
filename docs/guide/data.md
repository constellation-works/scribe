---
type: guide
summary: Find where scribe keeps its data, export it, and read its audit log.
created_date: 2026-12-09
updated_date: 2026-12-09
reader: someone who wants to know where scribe keeps its files and how to take them out
question: where does scribe keep my data, and how do I export it or read its audit log?
---

# Data directory

Scribe keeps your records in `scribe.db` in its data directory, `~/.scribe` unless you set another; `scribe export <dir>` writes them out, and `audit.jsonl` beside the database logs each mutating command.

## Where the data lives

`--root <dir>`, else `$SCRIBE_ROOT`, else `~/.scribe`. Entries, proposals,
tags, pickups, annotation marks and session records are rows in
`scribe.db`; the audit log is `audit.jsonl` beside it. Earlier builds moved a
file store in at its first write and kept the old files in `pre-sqlite-<date>/` (and converted issues in
`pre-issue-<date>/`). This build's first write, or `scribe store migrate`,
imports those directories into `scribe.db`'s archive tables and removes
them. It no longer reads a file store: one whose records never moved is
refused, so migrate it with an earlier build first. `scribe export <dir>`
writes the records out as Markdown files, or `--as jsonl` for one file per
table; neither includes the archives. Memory stays files under
`memory/`. `config.toml` holds configured tags, catalog cadence, session age,
redaction and activity instructions. The layout and every key are in the
[store spec](../design/0-scribe/specs/store.md).

## What is refused and what is audited

A store that another user owns or could write, a linked file, and a record
from a newer build are refused. List, show, search, brief and transcript
commands only read: they take no lock and write nothing, including audit
lines. Direct writes, session passes and rebuilds, `session deactivate` and
`session activate`, and consistency scans are audited.

## Store format

The build writes the store format named `FORMAT` in
`crates/scribe-store/src/codec/mod.rs` in exports and stamps, and refuses a
newer one. What each format changed is the store spec.

## The audit log

For a single-record command, the kit writes a `phase: "started"` row to
`audit.jsonl` beside `scribe.db` before it runs, then a `phase: "outcome"`
row after it finishes; both rows share a generated `id`. An itemized command
admits one started row per item in its write transaction, then writes one
outcome row per item after the command finishes. The reader emits a start
without an outcome with `status: "unknown"`. An itemized failure before it
admits an item can be a standalone failure row. The kit reader pairs each
start and outcome into one logical record, which `scribe export` writes once.
Raw rows carry `format`, `phase` and the pairing `id` as well as the record
metadata. The logical record fields are `at`, `surface`,
`self_reported_actor` (including `--author` when supplied), `euid`,
`command`, `status`, `target`, `instruction_session`, `instruction_message`,
`error_code` and `duration_ms`. Exported records omit `phase` and the pairing
`id`, and `scribe export` adds `format` and the `author` compatibility alias.
The audit contains identifiers and audit metadata only: instruction text
and record text are never logged.
