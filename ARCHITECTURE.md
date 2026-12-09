# Architecture

Scribe is a CLI over one store. Every command and hook parses its input,
calls one `exec` in `scribe-core`, and renders what comes back. Everything
about one subject (`group`, `entry`, `session`) is in one app folder in the
core and one repository per record in the store.

This file is the layout as built. Its source is
[the architecture spec](docs/design/0-scribe/specs/architecture.md)
([decision](docs/design/0-scribe/4_decisions.md#scribe-is-laid-out-by-app-in-four-crates-scribe-core-store-and-tools)),
amended at the end of ORB-27921 to the tree that migration produced.
[`scripts/check-dependency-direction.sh`](scripts/check-dependency-direction.sh)
enforces it ([STD-02](docs/standards/STD-02-architecture-and-errors/STD-02.md)
R1–R6, R39). Every crate and top-level module has its place here, and every path
written in code formatting exists
([`scripts/check-architecture-map.sh`](scripts/check-architecture-map.sh),
STD-02 R43). A new crate, edge, app or guard changes this file, the spec and
those scripts in the same commit. Other decisions are in
[4_decisions.md](docs/design/0-scribe/4_decisions.md).

## Crates

```
scribe  ->  scribe-core  ->  scribe-store
                 |                ^
                 +-> scribe-tools-+
```

| Crate | Owns | Internal dependencies | Banned |
|-------|------|-----------------------|--------|
| `scribe` (binary) | Argument declarations, the grouped root help, the mapping from arguments to an app's `Command`, rendering and exit codes. Rendered command payloads use the kit's `cw-cli` sink. Scribe writes startup help and version to locked stdout, usage errors to stderr, and logging to stderr; the kit's terminal probe supplies help width and the post-parse console decision. It reads no environment variable: composition reads selected host, configuration and log values and passes them alongside a `cw-app` process snapshot for the terminal decision. It declares no audit and decides nothing about a record. | `scribe-core` only | `rusqlite`, `cw-sqlite` |
| `scribe-core` | The apps (`apps/<app>/`), the `runtime/` they run against, composition (`composition.rs`, which reads selected host, configuration and log variables and separately captures the full process environment as the terminal snapshot, and declares fixed variables in the environment usage table as `cw-app` `EnvVar`s) and the config (`config.rs`). Configured redaction variables are read live when composition builds the redactor. `apps/init/install.rs` uses `cw-fs` for scaffold writes and locking; `apps/update/flow.rs` uses its installation lock. Only `apps/update/child.rs` runs a child process, through the kit's `cw-supervise` (`scribe update`'s `curl`, `npm` and new-binary `init`). | `scribe-store`, `scribe-tools` | `clap`, `tracing-subscriber`, any terminal crate, `rusqlite`, `cw-sqlite`, `rustix`, `tempfile` |
| `scribe-store` | The data root and `scribe.db`, one repository per record, and the record shapes (`contracts/`). The only crate that touches the data root. Its file layer is the kit's `cw-fs` (durable writes, owner-only checks, capped reads, the advisory lock) and its SQLite open, configuration, migration and WAL-checkpoint layer is the kit's `cw-sqlite` (using `cw-sqlite`'s re-exported `rusqlite`); the store keeps no copy. | — | `clap`, `tracing-subscriber`, any terminal crate, direct `rusqlite` |
| `scribe-tools` | The functions hooks and activities are built from, each subject whole in one place: transcripts found, read and parsed, the pass window, `#scribe` markers and control lines, hook payloads, project lookup, the origin guard, the answer inside an Orbit activity's step output and the text primitives. Its own `fs.rs` is its only file access. | `scribe-store` | `clap`, `tracing-subscriber`, any terminal crate, `rusqlite`, `cw-sqlite`, `tempfile` |

The banned crates are normal and build dependencies across all targets.
Dev-dependencies are exempt: the tests of `scribe-core` and `scribe` stage
database states with `rusqlite`, use `tempfile` for their roots, and `scribe`'s
renderer tests check display widths with `unicode-width`. The script checks
`[dependencies]`, `[build-dependencies]`,
`[target.<cfg>.dependencies]` and `[target.<cfg>.build-dependencies]`, never
`[dev-dependencies]` or `[target.<cfg>.dev-dependencies]`.

The binary's normal dependencies are `scribe-core`, the kit's `cw-app` and
`cw-cli`, `clap`, `serde`, `serde_json`, `thiserror`, `time` and
`tracing-subscriber`. It is the only crate that declares `clap` or
`tracing-subscriber`.

The binary names only `scribe-core`. The core re-exports the store's record
shapes at its root (`scribe_core::Entry`, `scribe_core::SessionId`, …) and
the moved modules at the paths they had in it (`scribe_core::handoff`,
`scribe_core::capture`, `scribe_core::origin`, …), so rendering needs no
second dependency.

## `scribe` (binary)

```
main.rs              read selected host, configuration and log values and capture one full terminal environment snapshot (composition), probe help width before parsing, decide console output from the snapshot, console probe and parsed format, resolve Context, run, render, map the result to an exit code
cli.rs               clap declarations
help.rs              the grouped root help
commands/<noun>.rs   a noun with three or fewer verbs: arguments -> apps::<app>::Command; Outcome -> payload
commands/<noun>/     nouns with four or more verbs (entry, group, memory, proposal, session, tag): noun dispatch, per-verb arguments and shared rendering
commands/hook/       maps the four hook event verbs to app events; sibling modules provide helpers
output/              CLI output layer (STD-02 R48); the sink itself is the kit's `cw-cli`
  mod.rs             module wiring, re-exports and dispatch enums (`Output`, `Record`, `Records`)
  <command>.rs       one file per top-level command holding its payloads and rendering
  common/            shared console/sink, record envelopes, table/detail formatting, usage, color and printable helpers
error.rs             app errors -> one-line message and exit code
tests/               the binary's own tests (cfg(test))
```

A command handler turns parsed arguments into the app's `Command`, calls
`scribe_core::apps::<app>::exec`, and turns the `Outcome` into an output
payload. Nothing else. No handler opens the store, reads a transcript or an
environment variable, or branches on a record's state.

| Command | App |
|---|---|
| `entry` | `entry` |
| `group` | `group` |
| `session` | `session` |
| `transcript` | `transcript` |
| `mark` | `mark` |
| `proposal` | `proposal` |
| `memory` | `memory` |
| `tag` | `tag` |
| `search` | `search` |
| `brief` | `brief` |
| `consistency` | `consistency` |
| `hook` | `hook` |
| `init` | `init` |
| `update` | `update` |
| `store`, `export` | `store` |

`plugin call` serves the Orbit plugin's tools. Its routine and workflow tools
(`session-pass-prepare`, `session-pass-apply`, `session-pass-fail`,
`session-catalog-begin`, `session-rebuild-prepare`, `session-rebuild-apply`,
`session-rebuild-finish`, `consistency-scan`, `memory-refresh-prepare`,
`memory-refresh-apply`, `group-close-prepare`, `group-close-apply`) have no
flow of their own. The handler resolves the envelope's root with `Context::at`
and calls the app's `exec` (or command handler that owns the work). `plugin` is
the Orbit backend's transport, not a subject, so it has no app of its own.

The `commands/` layer (18 modules) imports only strictly earlier modules in
this order (STD-02 R39):

```
instruction < store < brief < consistency < entry < export < group < hook < init < update < mark < memory < proposal < search < session < tag < transcript < plugin
```

The `output/` layer (18 modules: `common/` plus one file per top-level command,
STD-02 R48) imports only strictly earlier modules in this order (STD-02 R39):

```
common < entry < export < group < hook < init < update < mark < memory < proposal < search < session < store < tag < transcript < brief < consistency < plugin
```

## `scribe-core`

```
lib.rs               pub mod apps, composition; the store's shapes and the moved modules re-exported
apps/<app>/
  mod.rs             Command (audit and subject, see below), Outcome, Error, exec, run: dispatch only
  <flow>.rs          one file per command or hook event
  rules.rs, rules/   the app's pure rules
  verbs.rs           the app's private store verbs (*Verbs)
runtime/
  mod.rs             Ctx, the port traits (Clock, Transcripts, Redaction, Locale, AuditNotes)
  resolve.rs         id and session resolution
  errors.rs          CommandError, read and write error mapping
  audit.rs           command audit declarations, ordered effects and instruction notes
composition.rs       Env, Context: selected configuration and log values, the separate process snapshot the terminal decision reads, and the resolved roots, store, provider and audit state
composition/host/    the runtime port traits implemented on Context
config.rs            config.toml shapes and parsing
config/tags.rs       tag and capture config, including the shipped-tag merge
config/voice.rs      the prompt half of voice
```

The core's root modules are its places: `apps`, `composition`, `config`,
and `runtime`. `lib.rs` declares a file module only for one of
them, and the guard fails a new one until it is given a place here and in
[the script](scripts/check-dependency-direction.sh).

### Apps

An app is one subject a user names on the command line. Its public surface is
`Command`, `Outcome`, `Error` and

```rust
pub fn exec(ctx: &Context, command: Command) -> Result<Outcome, CommandError>
```

- **The audit is declared beside the `Command`.** Each app's `mod.rs`
  implements `Command::audit()` and `Command::subject(&Context)`, except that
  the read-only `brief`, `mark` and `search` apps have neither (their `exec`
  passes no audit to `composition::execute`), and `hook` declares on its
  `Event` instead, below. `Command::audit()` gives the command path and whether
  it commits stepwise, or `None` for a read (STD-01 R31), and
  `Command::subject(&Context)` gives the record and author, resolved before the
  command runs so a refusal is attributable too. Both are exhaustive matches. An
  audited `exec` passes both to `Audit::declared` and dispatches through
  `cw_app::exec` in `composition/execute.rs`. Single mutations start before dispatch.
  Itemized commands admit their ordered effects inside the store transaction before commit.
  The surface settles pending outcomes after output. The hook app
  declares on its `Event`, and `HookEvent` names the four events for Claude
  Code and Codex alike. The plugin's routine `memory-refresh-apply` keeps its empty
  subject through `Command::Apply { routine: true, .. }`.
- **The context is `composition::Context`.** The binary builds it once with
  `Context::resolve(root, &Env::from_process())` and `with_provider`. It holds
  the opened `Store`, the Claude Code, Codex and Antigravity transcript roots, the provider,
  whether the process is interactive, and the invocation surface. The kit audit handle
  belongs to one invocation. `exec` lends the ports to `run` as a
  `Ctx<'_, CommandError>` (`ctx.core()`, `composition/host/`): the store, the
  clock, the transcripts and the redactor, all implemented on the `Context`.
  Only `composition.rs` reads the environment.
- **`run` is `exec` without surface dispatch,** `pub(crate)`, on the `Ctx` that
  `exec` lends. Other apps call it.
- **A flow loads, plans, commits:** it reads what it needs from one
  `store.read()` snapshot, plans with its app's rules and the tools, and
  commits in one `store.write(|tx| …)`. Any check that must be atomic with
  the write runs again inside the closure.
- **The `*Verbs` traits** (`EntryVerbs`, `GroupVerbs`, `SessionVerbs`, …) are
  private to their app. The crate root exports them under `test-support`
  only.

Apps import each other in one order, lowest first, and only through what the
lower app's `mod.rs` exports, never one of its flow files:

```
tag < mark < memory < entry < proposal < session < transcript < group < search < brief < consistency < hook < init < update < store
```

`entry` and `memory` call `tag`; `proposal` calls `entry` and `tag`;
`session` calls `entry`, `memory`, `proposal` and `tag`; `transcript` calls
`session` and `tag`; `group` calls `entry`, `session` and `tag`; `search` calls
`entry`, `session` and `tag`; `brief` calls `memory` and `session`;
`consistency` calls `proposal`, `session` and `tag`; `hook` calls `brief`,
`entry`, `group`, `mark`, `proposal`, `session` and `tag`; `init`, `update`,
`mark`, `store` and `tag` call no app. Code two apps need goes to the lower
one, to `runtime` if it is about the context (ids, errors, audit), or to
`scribe-tools` if it is about transcripts, windows, markers or payloads.
There is no common, shared or util app. A relative `super::`
import is read as the `crate::` path it names, and a grouped import is read
as the paths it names (`crate::{apps::entry::X}`, `crate::apps::{entry::X}`),
so the guard holds each to the same order.

### Runtime and composition

- `runtime` is `pub(crate)`: the binary never names it. It holds four
  subjects: the context (`Ctx` and its ports), id resolution, error mapping
  (`CommandError`, the one error every `exec` returns) and command audit declarations.
  `Ctx` is the borrowed view of `store`, `clock`, `transcripts` and `redaction`
  that a flow receives.
- `composition.rs` is the one place that resolves anything about the host.
  `Env::from_process()` reads `SCRIBE_ROOT`, `HOME`, `CLAUDE_CONFIG_DIR`,
  `CODEX_HOME`, `ANTIGRAVITY_APP_DATA_DIR`, `CLAUDE_CODE_ENTRYPOINT`, the
  caller's session ids (`CLAUDE_CODE_SESSION_ID`, `CODEX_THREAD_ID` and
  `ANTIGRAVITY_CONVERSATION_ID`) and `SCRIBE_LOG` individually for host
  context, configuration and logging. It also captures the full process
  environment once as `cw_app::Env`. The binary probes help width from this
  snapshot before parsing; after parsing, `Console::detect` uses the same
  snapshot, a console probe and the parsed format to decide console output.
  The snapshot can include and reread those same variables, as well as
  configured redaction variables present in the process when captured.
  Redactor construction uses a separate source: `Context::redactor` reads the
  default and configured `[redact] env` names live when it builds a redactor. `Context::resolve` selects the data directory
  (`--root` > `SCRIBE_ROOT` > `$HOME/.scribe`), opens a `Store` handle and
  resolves the transcript roots and provider state. `Context::at` wraps the
  root and optional transcripts supplied by the plugin. Neither constructor
  reads the config file; `Store::open` performs no I/O. Commands that need
  configuration read it on demand through the store-backed config access
  (for example, tag configuration parses a supplied config file and uses
  built-in defaults when the file is absent).
  `composition/host/` implements `runtime`'s ports on the `Context` (STD-02
  R42), so `runtime` never imports `composition`.
- Session pass, catalog, rebuild, group close and memory refresh use deterministic
  prepare and apply operations. The request and answer shapes live in
  `scribe-tools`. Orbit runs the activities and chooses their crews. Group
  close commits a supplied summary atomically. The CLI checks the evidence
  digest when `--if-evidence` is supplied, and the plugin always requires it.

## `scribe-store`

```
lib.rs               Store::open, read() -> Snapshot, write(|tx| …); the public contract modules
driver/              the storage mechanisms; imports nothing of db/, repository/, codec/ or Store:
  sqlite/            the connection, WAL truncation and error mapping (through `cw-sqlite`), the write scope (scope.rs)
    schema/          MIGRATIONS (mod.rs) and every step, in the file of the table family it creates
  files.rs           the store's use of the kit's cw-fs: read caps, the root link
legacy/              file-store archives, import, erasure and refusal
codec/               the record formats, bytes in and a record out, no I/O; the log check (log.rs)
db/                  the store-wide export (export.rs, mod.rs, documents.rs) and
                     write coordination (write.rs) until slice 10 moves them
repository/          one per record: entries, sessions, messages, proposals, tags,
                     groups (groups/), memory (memory/), marks, pickups, and id resolution (ids.rs); the
                     documents' shared SQL and row mapping (documents.rs) and the
                     format stamps (stamps.rs)
contracts/           record shapes
error.rs             Error, Result, WriteRefusal and the refusal codes
digest.rs            the content hashes records carry
redact.rs            the Redactor every persisted free-text field passes
fixtures.rs          shared test records (test-support)
seed.rs              seed records for tests (test-support)
testing.rs           test support (test-support)
```

- **One repository per record, never per app.** An app composes repositories
  inside one snapshot or one write.
- **A handle holds a context.** A `ReadOnly` handle holds a
  `ReadContext` (the root, the lock wait and the `NoDatabase` port a `Snapshot`
  supplies); a `ReadWrite` handle holds a `WriteContext` (the write's
  connection and path, and the `AfterCommit` port for journals, stamps and
  archive removals). Both are defined in `repository/mod.rs`, name none of
  `Store`, `legacy/` and `db/write.rs`; the messages, entries, proposals, tags,
  groups, marks, pickups, sessions and memory handles use theirs. A write step
  is a savepoint on the write's connection (`WriteContext::step`). Session
  writes build a memory handle from the same context to stage or erase memory
  alongside their own rows.
- **A snapshot only reads.** `read()` hands out `ReadOnly` repositories;
  only a `write(|tx| …)`'s `ReadWrite` repositories write, inside that
  transaction. The kit admits the command’s audit starts before commit.
- **`contracts/` holds shapes only:** type definitions, a constructor or
  parser that enforces the type's own invariant, serde and `Display`, and
  own-shape methods. It imports nothing from `db/` or `repository/`, has no
  `check_*` function and reads no clock.
- **The layout is moving.** [The store layout](docs/design/0-scribe/specs/store-layout.md)
  and its [governing decision](docs/design/0-scribe/4_decisions.md#scribe-store-is-laid-out-by-what-each-unit-holds-driver-codec-repository-legacy-store)
  take `db/` apart in ten slices; slice 1 moved the mechanism to `driver/`
  and the record formats to `codec/`, and slice 2 gathered the file-store
  code in `legacy/`, slice 3 gave each handle a context, and slice 4 folded messages and its FTS index into `repository/messages.rs`, and slice 5
  folded the entry, proposal, tag, mark and pickup SQL into `repository/documents.rs`
  and their handles, and the format stamps into `repository/stamps.rs`. Slice 6
  folded the group handle, roster and membership rows, close evidence and Claude
  capture into `repository/groups/`. Slice 7 folded the session handle, record
  and control rows, selector resolution, checkpoints, locks and live erasure
  into `repository/sessions/`. The shared forgotten-session check lives in
  `repository/tombstone.rs`. `Store::lock_codex_ingestion` forwards to the
  session lock so the hooks can acquire it outside a database transaction.
  Slice 8 folded the memory handle and reads into `repository/memory/mod.rs`,
  SQL and row mapping into `rows.rs`, file handling into `files.rs`, and writes
  and journal recovery into `write.rs`. Memory and sessions share tombstone
  reads from `repository/tombstone.rs`.
  Slice 9 made the importer and refusal functions of the root and their
  read or write inputs. Store-wide export now lives entirely in `db/`.
  `db/` can call into `legacy/` and `repository/`, and the importer uses
  `repository/` for live rows.
- **In-layer orders (STD-02 R39):** the three multi-module layers in
  `scribe-store` import only strictly earlier units in these orders:
  - `db/`:
    `write < documents < export`
  - `contracts/`:
    `provider < record < session < entry < handoff < tag < action < group < mark < memory < message < proposal`
  - `repository/`:
    `sealed < ids < tombstone < stamps < documents < messages < memory < entries < groups < marks < pickups < proposals < sessions < tags`
- **The app owns product rules.** The calling app evaluates a rule requiring
  atomicity inside the store's transaction. The store owns format and
  persistence checks such as these:
  - `forgotten_refusal` (defined in `error.rs`): a forgotten session is a
    tombstone, and every writer that touches a session refuses it under the
    write lock. The store's session writers (`db/`) and the core's session
    verbs (`crates/scribe-core/src/apps/session/verbs.rs`) make that check and call the helper.
  - `refuse_file_store` (`legacy/refuse.rs`): a file store whose records never
    moved into `scribe.db` is refused as a format.
  - `check_log` (`codec/log.rs`): the codec runs it when it decodes and encodes a
    session record (`encode_session` refuses a write that would not read
    back), and the session row reader runs it on each row; a malformed log is
    `store_corrupt`.
  - `validate_entry` (`codec/entry.rs`): entry rows must agree with their
    ids and encode consistent provenance on read and write. The proposal app
    checks approval before materializing the entry in its transaction.
  - `Writer::scrub_journal` (`repository/memory/rows.rs`): remove copies of superseded
    file operations and copies matching an erasure predicate supplied by
    the caller. See the
    [entry and journal decision](docs/design/0-scribe/4_decisions.md#entry-provenance-and-memory-journal-scrubbing-are-storage-mechanisms).
  - `export_target_exists` (`db/export.rs::prepare_target`):
    `export` refuses a target that is not an empty directory. The check is
    the precondition of the store's own filesystem write, and only the store
    touches the filesystem.

### Upgrade boundary

STD-02 R44 asks for the superseded readers, the migrations and the importer
to sit in one unit. The current [store layout decision](docs/design/0-scribe/4_decisions.md#scribe-store-is-laid-out-by-what-each-unit-holds-driver-codec-repository-legacy-store)
governs the ten-slice migration and records each retained boundary and when
to reassess it. Slices 1 and 2 moved storage mechanisms to `driver/`, record formats to
`codec/`, and the file-store importer, refusal and archive erasure to `legacy/`.
`MIGRATIONS` lives in `driver/sqlite/schema/` as the live schema. Slice 9
moved the remaining legacy methods off `Store`. The guards enforce the
dependencies of `legacy/`; the R44 deviation still covers live archive erasure.

- **Schema.** `MIGRATIONS` in `driver/sqlite/schema/mod.rs` lists the
  cw-sqlite steps in order. Each step sits in the file of the table family it
  creates or alters (`meta.rs`, `memory.rs`, `sessions.rs`, `documents.rs`,
  `groups.rs`, `archive.rs` under `driver/sqlite/schema/`), the only place a
  statement that changes the schema appears. cw-sqlite applies them when a
  writer opens `scribe.db`, and every reader refuses a newer schema.
- **Legacy detection.** `legacy/refuse.rs` decides whether the root holds a file
  store whose records never moved (`file_store_items`, `refuse_file_store`).
  `import_at_write` checks at the start of every write transaction.
  `Snapshot` supplies the refusal through the read context's `NoDatabase`
  port for reads of record sets outside `scribe.db`.
- **Archive importer.** `legacy/import.rs` imports the `pre-sqlite-*` and
  `pre-issue-*` directories and any leftover files into the tables in
  `legacy/archive.rs`, on the write's connection. It reads tombstones and
  pending archive forgets through `repository/` and requests removals through
  `WriteContext`. `after_commit` removes the files.
- **Forget.** `Tx` runs the repositories' live erasure and
  `legacy/forget.rs`'s archive erasure in one write. An entry forget deletes
  cited messages before scrubbing archive rows. A session forget registers
  the session if needed, scrubs archive rows, then erases live session rows,
  documents and memory in the same savepoint.
- **Core adapter.** `scribe store migrate` is the `Migrate` command of the
  `store` app. `crates/scribe-core/src/apps/store/migrate.rs` supplies the refusals (`check_migrate`)
  and calls `Store::import_file_store`, which runs them inside its write, under
  the lock, before anything is imported. The same write stages unverified
  now items in memory history and commits their file removals through the
  memory journal. The host adapter supplies configured, OS and Git names
  for the text replacement. `scribe store export` calls
  `Store::export`.

### Public API

What the core and the tools import from `scribe_store`:

- **Contract modules:** `entry` (with `entry::records`), `handoff`, `record`,
  `provider`, and `session` (the shapes, with `codec::log`'s `check_log` and
  `LogError`).
- **Root shapes:** `Provider`; `Pickup`; `ClaudeSeen`, `Group`, `LastGroup`,
  `NewGroup`, `Seat`, `SeatHold`; `MarkRecord`, `MarkState` and their codes;
  the memory, message, proposal and tag shapes.
- **The store:** `Store`, `Snapshot`, `Tx`, the repositories (`repository`),
  `SessionLock`, `ImportFacts`, `Imported`, `ClaudeCapturePosition`,
  `ClaudeGroupCapture`, `DB_FILE`, `digest`, `Redactor`,
  `REDACTED_FIELDS`, `MIN_SECRET_CHARS`.
- **Errors and refusals:** `error`, `Error`, `Result`, `WriteRefusal`,
  `refusal`, `forgotten_refusal`.
- **Ids:** `group_number`; `EntryList` and the session and memory read
  results.

## `scribe-tools`

```
fs.rs                            the crate's only file access
activity_output.rs               the model's answer inside an Orbit agent activity's step output
host.rs                          the host's name and the host-file reads the tools share
transcript/                      discovery, provenance-checked reads, provider parsing and project attribution
window.rs                        a pass's window over a transcript, and its limits
markers.rs, markers/control.rs   `#scribe` markers, settling lines, `/scribe` control lines
origin.rs                        whether a prompt was typed by the user
payload.rs                       hook payloads -> typed events
project.rs                       a working directory's project, from git's own files
group_close.rs                   pure group-close request and answer shapes
memory_refresh.rs                pure memory-refresh request, answer, basis and apply shapes
session_distill.rs               shared inputs, output contracts and prompting rules for session distillation
session_distill/                 the distillation checks (check.rs, check/repair.rs)
voice.rs                         the user noun and configurable instruction text for model requests
text/                            tokens, normalization, verbatim comparison, claims, triggers
```

A tool is a function an app calls. Which command runs, in what order, and
what is refused stay in the app. The tools may use the store's contracts and
a repository, but a tool that writes takes the caller's `Tx` and never calls
`Store::write`. They take every root and every time as an argument.

The top-level modules of `scribe-tools` (14 modules) import only strictly
earlier modules in this order (STD-02 R39):

```
activity_output < fs < host < origin < text < voice < markers < project < payload < transcript < window < group_close < memory_refresh < session_distill
```

## Test support

`scribe-core` and `scribe-store` each declare a `test-support` feature that
only dev-dependencies turn on, so a shipped build never compiles it:

- `scribe-store`: `fixtures` (`entry`, `session`, `segment`, `T0`),
  `Store::seed_records` (`seed.rs`), and `testing`. `testing` holds
  `StoreTestReads`, the shared helpers, and the store internals the core's
  store tests reach: `StoreTestInternals` and modules named after the store's
  own (`codec`, `db`, `memory`, `redact`).
- `scribe-core`: turns on the store's, re-exports `testing`, and exposes the
  `*Verbs` traits and the unaudited entry points tests drive
  (`apps::session::exec_unaudited`, `apps::hook::exec_unaudited`,
  `apps::hook::group_add`).
- `scribe-tools`: declares no feature of its own. Its dev-dependency on
  `scribe-store` turns on the store's `test-support` feature.

The store's tests that call the `*Verbs` are in `scribe-core`
(`src/tests/store/`), because the store cannot see the apps.

The binary's integration tests live in `crates/scribe/tests/`. Each target
loads its own `support/<subject>.rs`, where a caller-tracked `check` drives
the subject. The shared fixture supplies an isolated home and store.
Checks accept subject arguments, a full command via `Cli`, or an explicit
environment or launcher when the case exercises one. A case can keep the
fixture between commands to inspect changes to the same store. Expectations
check the exit code and can return the decoded JSON or UTF-8 stdout.

Large targets use `include!` for groups of related cases. This keeps their
existing libtest names available to exact filters, including the replay
script. The Makefile formats these files alongside Cargo's module tree.

## Guards

Checked across the workspace by `clippy.toml` (`clippy::disallowed_types` and
`clippy::disallowed_methods`, denied workspace-wide in `Cargo.toml`, with
narrowly scoped `#[expect(..., reason = "...")]` attributes on boundary
owners for approved operations),
the independent `clippy::exit` lint for calls outside `main`,
`scripts/check-dependency-direction.sh`, and (for the terminal)
`scripts/check-terminal-guard.sh` (STD-02 R6): what a crate edge cannot
express. "Module" includes any file added later.

- **Clippy disallowed paths (`clippy.toml`):** bans the `std::fs` I/O types
  (`File`, `OpenOptions`, `ReadDir`, `DirEntry`, `DirBuilder`) and filesystem
  functions (`read`, `read_to_string`, `write`, `remove_*`, `create_dir*`,
  `rename`, `copy`, `hard_link`, `soft_link`, `metadata`, `symlink_metadata`,
  `set_permissions`, `read_dir`, `read_link`, `canonicalize`, `exists`),
  `std::env` reads and directory discovery (`var`, `var_os`, `vars`,
  `vars_os`, `current_dir`, `home_dir`, `temp_dir`), the process snapshot
  `cw_app::env::Env::capture`,
  `std::process::Command::{output,status,spawn}`, `std::process::exit`,
  `std::sync::mpsc::channel`, `rusqlite::Connection::open` (including its
  `open_with_flags` forms), and `std::io::{stdout,stderr}` plus
  `std::io::IsTerminal::is_terminal` regardless of how a path is imported or
  aliased.
  Production expectations sit on boundary items, not modules. An item-scoped
  `#[expect(clippy::disallowed_methods)]` suppresses that lint for every matching
  call in the annotated item's body, not just its intended operation; other items
  in the same module remain subject to the ban. No owner carries a module-wide
  `#![expect]`, so paths outside the annotated items stay banned within their
  owner's module (a standard stream or unbounded channel outside the console
  helpers, or an environment read outside the composition helpers):
  `scribe-store/src/driver/files.rs` (individual `std::fs` operations beside `cw-fs`),
  `scribe-tools/src/fs.rs` (host `std::fs` adapter; item-scoped on its wrapped
  handle types and on each `std::fs` operation it forwards),
  `scribe-core/src/composition.rs` (item-scoped on the helpers that read an
  environment variable, resolve the working directory, take the `cw-app`
  snapshot and read `PATH` metadata), and `scribe/src/output/common/console.rs` (item-scoped on the helpers that
  return the locked or raw `std::io::{stdout,stderr}` handles, STD-02 R15; `main`
  and the rest of the binary have no exemption and receive captured values).
  `scripts/tests/check-gates.sh` compiles each adapter with its real
  expectations and requires an appended standard-stream access, an unrelated
  disallowed method or a direct exit to fail.
  `std::process::exit` calls outside `main` are also denied by `clippy::exit`,
  which remains active in the exempt modules, as do `print!`/`eprint!` and the
  other macro bans, which no expectation touches; the disallowed-path lint covers
  `main` (commands return errors or `ExitCode` instead). `rusqlite::Connection::open*` has no production
  exemption (`scribe-store` opens `scribe.db` only through `cw-sqlite`).
  `std::sync::mpsc::channel` has no production exemption.
- **Parameter count (STD-02 R51):** `clippy.toml` sets a seven-parameter
  limit, including the receiver. The Clippy gate used by `make ci-lint` and
  `make ci` fails on parameter-count warnings across workspace targets.
- **Crate edges:** each crate's internal allowlist and banned crates, from the
  table above. A crate without a policy fails.
- **Import cycles and in-layer orders (STD-02 R6, R39):** the import graph
  must be acyclic between workspace crates, between the top-level modules of
  every crate, and between the sibling modules of every layer and module
  directory (resolving `super::`, `self::`, grouped `use` trees and root
  re-exports while ignoring comments and string literals). Every layer with
  more than about ten units (`apps/`, `db/`, `contracts/`, `repository/`,
  `scribe-tools`, `commands/`, `output/`) obeys its declared order above; an unlisted
  module or upward import fails. Inline modules count as units; root modules
  containing only public re-exports are treated as compatibility facades
  outside declared orders. A facade is no node, but a path through it
  (`crate::facade::item`, named or glob) is followed through any further
  re-exports to the module that defines the item, so the dependency edge and
  any cycle it closes are kept. In a module layer, a reference through the
  parent module to a type re-exported from a sibling unit or a handle whose
  inherent methods are implemented in a sibling unit (such as `repository/mod.rs`
  handles) resolves to that sibling unit.
  Test-only and test-support modules are excluded.
- **App order:** every directory under `apps/` is in the order above; an app
  imports only lower apps, through their `mod.rs`; no common, shared
  or util app.
- **The host and sockets, in the core:** `composition.rs` imports no app,
  `rustix` and `tempfile` are banned in production core dependencies, and
  Clippy bans `std::net::{TcpStream, TcpListener, UdpSocket}` (`clippy.toml`,
  denied workspace-wide, so spelling and aliasing do not matter). Clippy also
  bans subprocess execution across production code.
- **The store:** only `driver/sqlite/` and `db/` name `cw_sqlite` or
  `rusqlite` (through `cw_sqlite::rusqlite`), and no scribe source sets
  journal mode, `synchronous`, `busy_timeout`, `user_version`,
  `secure_delete`, `PersistWal` or `wal_checkpoint` itself; a statement that
  changes the schema (`CREATE`, `ALTER` or `DROP` of a table, index, trigger
  or view) appears only under `driver/sqlite/schema/`; `driver/` imports none
  of `db/`, `repository/`, `codec/` and `Store`; `driver/files.rs` names
  nothing of the store but its error; no module of the store re-implements a
  file mechanism: `cw-fs` is the file layer, and only the store,
  `apps/init/install.rs` and `apps/update/flow.rs` name it; `driver/`, `codec/` and `contracts/` import nothing from `legacy/`; `codec/` does no
  I/O (it imports none of `db/`, `repository/`, `driver/` and `Store`, and
  never names `cw-fs` or `cw-sqlite`); `legacy/` imports neither `db/` nor
  `Store`; `repository/` imports neither `db/` nor `legacy/` and only
  `repository/mod.rs` names `Store` for access composition.
  `contracts/` imports no `db` or
  `repository`, has no `check_*` function and reads no clock. A path is
  resolved through the crate root's re-exports.
- **The tools:** nothing names `scribe_core`, calls `Store::write`, reads the
  clock or draws randomness; Clippy bans `std::net` socket types here as in
  the core.
- **The binary:** names no `scribe_store`, `scribe_tools` or
  `scribe_core::runtime` path; `output/` imports no `app`, `cli` or
  `commands`; `clippy.toml` lists `std::io::{stdout,stderr}` and
  `IsTerminal::is_terminal` under the shared `clippy::disallowed_methods` lint,
  denied workspace-wide in `Cargo.toml`. The three item-scoped
  `#[expect(clippy::disallowed_methods)]` helpers in
  `output/common/console.rs` (`stdout_lock`, `stderr_lock`, `stderr_handle`)
  suppress that lint throughout each helper's body, not only for its intended
  stream call; every other item remains subject to the ban. Scribe probes
  terminal state through the sanctioned `cw_cli::Probe::detect` API.
  Separately, `main.rs` denies `clippy::print_stdout` and
  `clippy::print_stderr` at the crate root, and `Cargo.toml` denies
  `clippy::dbg_macro`; these independent macro lints remain active in the
  helpers. Meanwhile, `scripts/check-terminal-guard.sh` keeps public
  `std::io::{stdout,stderr}` reexports and
  `Terminal::(decide|detect)` and `Probe::detect` in `output/` and the
  color, width, format and log environment names in `composition.rs` (where
  the terminal variables come through the full process snapshot and
  `SCRIBE_LOG` is read separately and passed to logging).
- **Upgrade boundary (STD-02 R44):** no gate. No `legacy` or `migrate` unit
  exists for a check to hold, so the rule is review-only; see
  [the upgrade boundary](#upgrade-boundary).
- **History:** a persisted timestamp never defaults to the current time
  (R16), and the deleted paths (`scribe-domain`, cases, the binary's moved
  files, the core's retired module names) stay deleted (R17).
