---
type: design
summary: "Spec: architecture — four crates (scribe, scribe-core, scribe-store, scribe-tools), apps with one exec each, runtime and composition in core, repositories per record, record shapes as store contracts, tools that keep each subject whole (transcript finding, reading and parsing), and the migration from the domain/store/core/CLI split"
created_date: 2026-11-24
updated_date: 2027-01-01
last_validated: 2027-01-01
---

# Spec: Architecture

Scribe is a CLI over one store. Each dispatched command and hook parses its
input, calls one `exec` in `scribe-core` (except `scribe init`, which runs
`init::run` and then calls `work::exec` when summaries apply, including on a
recorded decline), and renders what comes back. `completions <shell>` is
handled by the binary after CLI parsing but before context resolution or app
dispatch; it needs no store. Everything about one
subject (`group`, `entry`, `session`) is in one app folder in the core and one
repository in the store. Scribe starts a model in two commands only, `scribe summary run`
and `scribe status --check`, both in the `work` app ([model calls](#model-calls)).
Other work that needs a model is an Orbit job that reads and writes through
scribe's commands.

Written by 0-chief for Daniel on 2026-11-24 against scribe at `763052c`
(after ORB-27911 removed `ask` and the tmux popup), and approved by him. It
replaces the layer model in `ARCHITECTURE.md` and supersedes the four-crate
decision of ORB-27707; ORB-27921 carries the migration. Rationale and
Daniel's words are in
[4_decisions.md](../4_decisions.md#scribe-is-laid-out-by-app-in-four-crates-scribe-core-store-and-tools).

Amended on 2026-11-25 (ORB-27921 step 6) to describe the tree as built. Each
change is a departure the captain accepted during the migration, and each
is listed under [Amendments](#amendments). The four invariants this spec
sends back to Daniel are unchanged: the crates, one repository per record,
contracts hold shapes only, and the tools' limits. The placement tables
under [Where each current file goes](#where-each-current-file-goes) describe
the tree at `763052c`. They are kept as the migration's plan, with the
amended rows marked.

## Why This Exists

Four failures in the code at `763052c`:

- **One subject is spread over four places.** A group change touches
  `scribe-domain/src/group.rs` and `checks/group.rs`, eleven `group*` files in
  `scribe-core/src/cases/`, `scribe-store/src/db/groups.rs`, and
  `crates/scribe/src/command/group.rs`.
- **`cases/` is flat.** 50 files side by side (`entry`, `entry_cmd`,
  `entry_verify`; `proposal`, `proposal_cmd`, `proposal_command`). The
  refactor that was meant to remove a flat structure rebuilt one.
- **The binary is not just a CLI.** It holds composition (`app.rs`), the
  model adapters and their process supervision (`models.rs`, `models/`), the
  port implementations (`command/ports.rs`) and 25 KB of hook payload
  parsing.
- **The domain's rings follow the imports, not a design.** `ARCHITECTURE.md`
  lists five modules moved to another ring and six more the plan never named,
  each because an import forced it. A layer whose membership is decided by
  imports gives no guidance on where new code goes.

## Crates

```
scribe  ->  scribe-core  ->  scribe-store
                 |                ^
                 +-> scribe-tools-+
```

| Crate | Owns | Internal dependencies | Banned |
|---|---|---|---|
| `scribe` (binary) | Argument declarations, the mapping from arguments to an app command, rendering, exit codes. The only stdout, stderr and terminal access. | `scribe-core` | `rusqlite`, `cw-sqlite`, `scribe-store`, `scribe-tools` |
| `scribe-core` | The apps, the runtime they share, and composition. | `scribe-store`, `scribe-tools` | `clap`, `tracing-subscriber`, any terminal crate, `rusqlite`, `cw-sqlite`, `rustix`, `tempfile` |
| `scribe-store` | The data root and `scribe.db`, one repository per record, and the record shapes (`contracts`). The only crate that touches the data root. | none | `clap`, `tracing-subscriber`, any terminal crate, direct `rusqlite` |
| `scribe-tools` | The functions that hooks and activities need, each subject whole in one place: finding, reading and parsing transcripts, window building, marker and payload parsing, project lookup. It has its own `fs` module and uses `scribe-store` as needed. | `scribe-store` | `clap`, `tracing-subscriber`, any terminal crate, `rusqlite`, `cw-sqlite`, `tempfile`, `std::net`, `std::process`, `std::env` |

`scribe-domain` is deleted. Its contents went to three places by kind
([Where each current file goes](#where-each-current-file-goes)).

The binary names only `scribe-core`. The core re-exports the record shapes
the binary names at its root (`scribe_core::Entry`,
`scribe_core::SessionId`, …), and keeps the moved modules the binary names at
the paths they had in it (`scribe_core::handoff`, `scribe_core::memory`, …),
each listing its items by name. Rendering needs no second dependency. The
core's production root and facade re-exports are public only where the binary
names them (ORB-38705, ORB-40224); root shapes only the core names are
`pub(crate)`. `scribe_core::repository` is a shim that exposes only
`HistoryRow`: no other repository type, and no store transaction or lock
handle, is public. Each app's `rule` module is crate-private.

`#[cfg(any(test, feature = "test-support"))]` gates what only tests name:
the public facades `capture`, `control`, `models` and `text`,
`annotation::MarkState` and `group::Seat`, the `brief` re-exports
`DERIVED_DATA_NOTICE` and `build`, the `search` re-exports `Corpus` and
`search`, the root shapes `AgentEntry`, `ItemAnswer`, `Topics`, `LinkType`,
`SegmentOrigin`, `SegmentState`, `SessionLink`, `Redactor`, `Store` and
`TagTable`, the `testing` module and the `*Verbs` traits. Dev-dependencies
enable `test-support` for the binary's tests and for `scribe-core`'s
integration tests.

`#[cfg(test)]` gates the `pub(crate)` facades `consistency`, `instruction`
and `pass`, which compile only in `scribe-core`'s unit-test build. The
re-exports `origin`, `trigger`, `verbatim`, `transcript` and `codex` are
unconditional `pub(crate) use` declarations.

## `scribe` (binary)

```
main.rs              read selected host, configuration and log values and capture one full terminal environment snapshot (composition), probe help width before parsing, handle completions, decide normal console output from the snapshot, console probe and parsed format, resolve Context, dispatch, map the result to an exit code
cli.rs               clap declarations
command/<noun>.rs   a noun with three or fewer verbs: arguments -> app::<app>::Command; Outcome -> payload
command/<noun>/     nouns with four or more verbs (entry, group, memory, proposal, session): noun dispatch, per-verb arguments and shared rendering
command/hook/       maps the four hook event verbs to app events; sibling modules provide helpers
output/              one file per top-level command (STD-02 R48), shared helpers under output/common/, wiring in output/mod.rs; the sink is the kit's cw-cli
  mod.rs             module wiring, re-exports and dispatch enums (`Output`, `Record`, `Records`)
  <command>.rs       one file per top-level command holding its payloads and rendering
  common/            shared console/sink, record envelopes, table/detail formatting, usage, color and printable helpers
error.rs             app errors -> one-line message and exit code
help.rs
```

`entry tag` is a verb of the `entry` noun, so its arguments and rendering live
in `command/entry/tag/`. `tag` has no folder of its own under `command/`. The
`tag` app that the command runs is listed in the command table below.

A command handler does three things and nothing else:

1. turn parsed arguments into the app's `Command`;
2. call `scribe_core::app::<app>::exec` (`scribe init` is staged: `init::run`
   calls `init::exec`, then `summaries` calls `work::exec` when summaries
   apply, including recording an interactive decline; with `--json` both run
   before the single report, otherwise `after_init` runs after init's report
   and audit settle);
3. turn the `Outcome` into an output payload.

Invariants:

- No handler opens the store, resolves a path, reads a transcript, reads an
  environment variable or decides anything about a record. If a handler needs
  an `if` about a record's state, that branch belongs in the app.
- Composition, the host ports and command audit declarations are
  in the core (see [Composition](#composition), [Orbit activities](#orbit-activities)
  and [Runtime](#runtime)).
- Hook payload parsing is `scribe-tools/src/payload.rs`. Project resolution
  is `scribe-tools/src/project.rs`: it reads git metadata from disk, so it
  is a tool and not part of the `hook` app.
- The binary declares no audit. Each app declares its own (see
  [Apps](#apps)).
- Every top-level app command maps to exactly one app. `completions <shell>` is
  CLI-only and returns before context or app dispatch:

| Command | App |
|---|---|
| `entry` | `entry` |
| `entry supersede` | `proposal` |
| `entry tag` | `tag` |
| `group` | `group` |
| `session` | `session` |
| `status` | `session`, except `status --check`, which runs the `work` app's check |
| `summary`, including `summary run` (old `work` and `summaries` hidden) | `work` |
| `transcript` | `transcript` |
| `entry mark` (old `mark list` hidden) | `mark` |
| `proposal` | `proposal` |
| `memory` | `memory` |
| `tag` | `tag` |
| `search` | `search` |
| `message` | `message` |
| `brief` | `brief` |
| `hook` | `hook` |
| `init` | `init`, then `work` when summaries apply (including a recorded decline) |
| `update` | `update` |
| `store`, `export` | `store` (both act on the one store resource; see the amendment below) |

Four app commands have special dispatch: `status --check` calls `work`; `init`
with summaries reaches `init::run` (`init::exec`) and then `work::exec`
(including when recording a declined interactive prompt); `entry supersede`
runs the `proposal` app; and `entry tag` runs the `tag` app.

A `plugin` routine or workflow tool (`session-pass-prepare`, `session-pass-apply`,
`session-pass-fail`, `session-pass-failover`, `session-catalog-begin`,
`memory-refresh-prepare` and `memory-refresh-apply`) has no flow of its own. The binary's `plugin` handler
resolves the envelope's root (`Context::at`) for tools that need a routine
context and calls the app's `exec` (or command handler) that owns the work.
`session-pass-failover` is context-free and calls its helper directly without
resolving a routine context. `plugin` is the Orbit backend's transport, not a
subject, so it has no app and no row in the table.

## `scribe-core`

```
lib.rs               pub mod app, composition; the store shapes and moved modules the binary names, re-exported
app/
  <app>/
    mod.rs           Command (with audit and subject), Outcome, Error, exec, run: dispatch only
    <flow>.rs        one file per command or hook event
    rule.rs         this app's pure rules (rule/ when it outgrows one file)
    verb.rs         the app's private store verbs
runtime/
  mod.rs             Ctx, the port traits
  resolve.rs         id and session resolution
  error.rs          CommandError, read and write error mapping
  audit.rs           command audit declarations, ordered effects and instruction notes
composition.rs       Env, Context: roots, store and host state; on-demand redactor construction
composition/host/    the runtime port traits implemented on Context: the clock, transcripts, redactor construction
composition/execute.rs  dispatch app operations through the kit and settle them after the output attempt returns, including when `output::finish` returns a write or flush error
config.rs            config.toml shapes and parsing
config/tag.rs       tag and capture config, including the shipped-tag merge
config/voice.rs      the prompt half of voice
```

### Apps

- An app is one subject a user names on the command line. Its public surface
  is `Command`, `Outcome`, `Error` and

  ```rust
  pub fn exec(ctx: &Context, command: Command) -> Result<Outcome, CommandError>
  ```

  `Context` is the composed host (see [Composition](#composition)). The
  binary builds one per process and passes it to every `exec`.
  `CommandError` is the one error every app's `exec` returns. `exec` runs the
  command through `cw_app::exec`, and returns. It contains
  no flow.
- Each app declares its audit beside its `Command`:
  `Command::audit(&self) -> Option<AuditMeta>` gives the command path and
  whether it commits stepwise, or `None` for a read.
  `Command::subject(&self, &Context) -> AuditSubject` gives the record and
  author, resolved before the command runs. Both are exhaustive. `exec`
  builds the `Audit` from them; the binary declares none. The hook app
  declares on its `Event`. The read-only `message` app passes no audit,
  like `search`. It owns visible passage
  resolution and pagination.
- Under it, each app has `pub(crate) fn run(ctx: &Ctx<'_, E>, command: Command)`,
  which is `exec` without surface dispatch. Other apps call `run`. Tests
  reach a flow through `exec`, or through the entry points the crate's
  `test-support` feature exposes (`exec_unaudited`, `hook::group_add`, the
  `*Verbs` traits), as the store's `test-support` does for its helpers.
- A flow has three steps, in this order:
  1. **load** what it needs from one `store.read()` snapshot into a plain
     input value;
  2. **plan** with the app's pure `rule` and with `scribe-tools`;
  3. **commit** in one `store.write(|tx| …)`, re-running inside the closure
     any check that must be atomic with the write.

  A flow never interleaves reads and writes outside one write closure, and
  never holds a snapshot across a write.
- The `*Verbs` extension traits on `Store` (`EntryVerbs`, `GroupVerbs`,
  `SessionVerbs`, …) are private to their app (`app/<app>/verb.rs`). They
  are exported only under `test-support`, for tests. No production code
  outside `app/<app>/` calls them.
- **Apps import other apps only through their `mod.rs` exports.** An app
  calls a lower app's `run` or a function its `mod.rs` re-exports. It never
  imports another app's `rule` or a flow file. Root facades preserve the
  binary's compatibility paths. Apps take store and tools items directly
  or through crate-root shapes. The guard enforces an acyclic app order.
  The order the imports confirmed, lowest first, as `ARCHITECTURE.md` and
  the guard record it:

  ```
  tag < mark < memory < entry < proposal < session < transcript < group < search < message < brief < hook < init < update < work < store
  ```
- There is no `app/common`, `app/shared` or `app/util`. Code two apps need
  goes to the lower of the two in the order above, to `runtime` if it is about
  the context (ids, errors, audit), or to `scribe-tools` if it is about
  transcripts, windows, markers or payloads.

### Runtime

`runtime` is what every app runs against. It is `pub(crate)`: the binary never
sees it.

- Composition's `Context` owns the store and host roots. It implements the
  redaction port by building a redactor from the supplied config and the live
  values of configured `[redact] env` variables. It also reads Scribe's own
  sign-in (`<root>/sign-in/claude-code`) once per context when that file gives
  a secret — an API-key-shaped line is refused as a sign-in but still
  masked — and continues with the existing masks if the file gives no
  secret or is absent or refused unread. An app's `exec` lends a flow the
  `Ctx` built from it.
- `Ctx` is the borrowed view a flow receives: `store`, `clock`, `transcripts`,
  `redaction`, `locale`, `machine`. It has no `config` field. The port traits
  (`Clock`, `Transcripts`, `Redaction`, `Locale`, `AuditNotes`, `Machine`) are
  in `runtime/mod.rs`, so test fakes implement them.
- `composition/host/` implements `runtime`'s ports on `Context`: the clock,
  the provider transcripts on this host, the redactor, the user's known
  names and the machine's UTC offset that the session pass's memory checks
  read once per pass (2_design.md §15.5), and the machine the timer's job is
  looked for on (the home folder and the `SCRIBE_SERVICE_MANAGER` stand-in),
  so `runtime` never
  imports `composition` (STD-02 R42). Transcript discovery and reads
  are `scribe-tools/src/transcript/`, beside the parsing they feed.
- `runtime` holds four subjects and no others: the context, id resolution,
  error mapping and command audit declarations. A function belongs here only if it is
  about one of them. "Two apps use it" is not a reason.

### Composition

`composition.rs` is the one place that resolves anything about the host.

- `Env::from_process()` reads `SCRIBE_ROOT`, `HOME`, `CLAUDE_CONFIG_DIR`,
  `CODEX_HOME`, `ANTIGRAVITY_APP_DATA_DIR`, `CLAUDE_CODE_ENTRYPOINT`,
  `CLAUDE_CODE_SESSION_ID`, `CODEX_THREAD_ID`, `ANTIGRAVITY_CONVERSATION_ID`,
  `SCRIBE_LOG`, `SCRIBE_RELEASE_PUBLIC_KEY_FILE`,
  `SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE` and
  `SCRIBE_SERVICE_MANAGER` individually for
  host context, configuration and logging. The release-key override and its
  acknowledgement are among them: `Context::resolve` carries both into the
  update context, and the override is honored only when the acknowledgement
  is `1`. It also captures the full process
  environment once as `cw_app::Env` for terminal color, width and format; this
  snapshot can include and reread those same variables, as well as configured
  redaction variables present in the process when captured. `main.rs` uses it
  to probe help width before parsing, then `Console::detect` combines the same
  snapshot, a console probe and the parsed requested format for the normal
  console decision. It passes both the selected values and snapshot down, and
  the core does not consult the terminal snapshot. Tests build an `Env` by
  hand. Redactor construction uses a separate source: `Context::redactor` reads
  default and configured `[redact] env` names live from the process environment when it
  builds a redactor. It also reads Scribe's own sign-in file
  (`<root>/sign-in/claude-code`) once per context when that file gives a
  secret — an API-key-shaped line is refused as a sign-in but still
  masked — and continues with the existing masks if the file gives no
  secret or is absent or refused unread.
- `Context::resolve` selects the data directory (`--root` > `SCRIBE_ROOT` >
  `$HOME/.scribe`), opens a `Store` handle and resolves host paths and provider
  state. `Context::at` wraps the root and optional transcript path supplied by
  the plugin. Neither constructor reads the config file; `Store::open` performs
  no I/O. Commands that need configuration load it on demand through the
  store-backed config access (for example, tag configuration parses a supplied
  config file and uses built-in defaults when the file is absent).
  `Context::redactor` builds a redactor
  on demand from the supplied config and live process values for the default and configured
  `[redact] env` names. It also reads Scribe's own sign-in file
  (`<root>/sign-in/claude-code`) once per context when that file gives a
  secret — an API-key-shaped line is refused as a sign-in but still
  masked — and continues with the existing masks if the file gives no
  secret or is absent or refused unread.
- Outside `composition.rs`, nothing in the core reads an environment variable
  or discovers a path. Outside `composition.rs`, nothing in
  the core touches a file: it reaches the data root through the store and
  every other file through `scribe-tools`.

### Orbit activities

Scribe's deterministic commands prepare bounded inputs and apply verified
answers. The request and answer shapes live in `scribe-tools`. Orbit owns
model execution and crew selection for session pass, catalog, and memory
refresh. Group close is a CLI command; its optional `--if-evidence` flag
checks the evidence digest only when supplied. See [design §19](../2_design.md#19-replacing-the-five-model-callers-with-orbit-jobs-and-cli-primitives-approved).

### Model calls

Two commands start a model. Both run in the `work` app (`app/work/`; the worker
and its design are in [worker design](../../worker/2_design.md)), and both use
Scribe's own sign-in, not the user's:

- `scribe summary run` is one worker. It summarises the due chats of a provider whose
  summary switch is on (`scribe summary on`; Claude Code only for now). It
  ends at its deadline, or when the switch changes during a call.
- `scribe status --check` makes one small confined run with an invented request,
  to show that the sign-in, the sandbox and the provider work together. It
  writes nothing to the store.

`scribe summary on` and `off` start no model: they set the provider's
switch in the store and ask the service manager, through
`app/session/timer/manage.rs`, to load or remove the timer's job (the real
`launchctl` or `systemctl`, or the stand-in `SCRIBE_SERVICE_MANAGER` names).
Orbit's jobs are the other model
callers, and a provider's summary switch divides its work between the two. While
a provider's switch was never set, the Orbit session pass and catalog jobs
prepare its windows. Once it is set, they prepare none for that provider. The
Orbit memory refresh runs only while no provider's switch is set.

## `scribe-store`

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
  file.rs           the store's use of cw-fs: caps, root links, directory setup and shared filenames
  sqlite/            connection setup, WAL truncation, error mapping and write scope
    schema/          MIGRATIONS and each step grouped by table family
digest.rs            the content hashes records carry
redact.rs            redaction of persisted free-text fields
error.rs             Error, Result, WriteRefusal, refusal codes and Skipped records
contract/           record shapes
fixture.rs          shared test records
testing.rs           test support
```

The [store layout](store-layout.md) is built. `Store` owns the root, provides
`Snapshot` and `Tx`, and coordinates the write lifecycle and store-wide export.
Its fields are private to `store/`. The crate root re-exports the public types
and record modules. `Store::lock_codex_ingestion` forwards to the session lock
so hooks can acquire it outside a database transaction.

- **One repository per record.** An app composes repositories inside a
  snapshot or write. Each handle holds its access context. Repositories own
  record queries and row mapping, and share the forgotten-session check in
  `repository/tombstone.rs`.
- **Reads.** A `Snapshot` builds a `ReadContext` with the root, lock wait and
  the `NoDatabase` callback supplied by `legacy/refuse.rs`. Each
  `ReadOnly` handle call opens its own read. Inside a write, reads see the
  pending rows on the write's connection.
- **Writes.** A `Tx` builds a `WriteContext` with the read context, the
  write's connection and path, and the `AfterCommit` callback. A
  `ReadWrite` handle's write step is a savepoint on that connection, shared
  across record families. The pending write in `store/tx.rs` records deferred
  journals, format stamps and archive removals. The SQLite write scope
  records requests to truncate the WAL. The kit admits the command's audit
  starts before commit.
- **The write coordinates the import and both halves of a forget.** At the
  first write, the importer uses the open connection and reads tombstones
  and pending archive forgets through `repository/`. It requests
  post-commit archive removals through `WriteContext`. A forget coordinates
  live erasure in the repositories and archive erasure in `legacy/forget.rs`
  using `Tx`. Entry erasure removes cited messages before archive residue.
  Session erasure registers the session if it needs a number, scrubs the
  archives, then erases live session rows, documents and memory in the same
  savepoint.
- **The app owns product rules and use cases.** `CloseGroupOutcome`,
  `PassWrite` and `PassWritten` are in the apps whose flows produce them.
  Each app runs its atomic checks inside the store transaction. Store
  APIs are named for the records they persist. The store owns format and
  persistence checks such as these:
  - `forgotten_refusal` (`error.rs`): a forgotten session is a tombstone,
    and every writer that touches a session refuses it under the write
    lock.
  - `refuse_file_store` (`legacy/refuse.rs`): a file store whose records
    never moved into `scribe.db` is refused as a format.
  - `check_log` (`codec/log.rs`): the codec runs it on every session record it
    reads, and the session writer before a write. A malformed log is
    `store_corrupt`.
  - `validate_entry` (`codec/entry.rs`): entry rows must agree with their
    ids and encode consistent provenance on read and write. The proposal app
    checks approval before materializing the entry in its transaction.
  - `Writer::scrub_journal` (`repository/memory/row.rs`): remove old copies of file
    operations superseded by a replacement or identified by the caller's
    erasure predicate.
  - `export_target_exists` (`store/export.rs::prepare_target`):
    `export` refuses a target that is not an empty, owner-only directory of
    this user. The check is the precondition of the store's own filesystem write, and only the
    store touches the filesystem.
- **`contract/` holds shapes only.** Allowed: type definitions, a
  constructor or parser that enforces the type's own invariant (`EntryId`
  accepts `e-<n>`, `TagName` its character set), serde and `Display`
  implementations, and conversions between two contract types. Not allowed: a
  function that takes two records and decides something, a function named
  `check_*`, a limit or constant that belongs to a flow (window sizes, retry
  counts), or anything that reads the clock.
- **Unit order (STD-02 R39).** Each unit imports only lower units:
  `contract < error < digest, redact < driver < codec < repository < legacy < store`.
  Digest and redaction share a level. Only `driver/sqlite/` uses the SQLite
  libraries. The codec converts records and bytes without I/O. The
  repositories use the driver's types for database access. The legacy importer
  uses repositories for live rows. The store layer supplies inputs through repository contexts.
- Project scaffolding is not persistence. It is the `init` app's
  (`app/init/install.rs`).
- The updater (`app/update/flow.rs`) also uses `cw-fs` for the installation
  lock shared with `install.sh`.

## `scribe-tools`

The functions hooks and activities are built from. One subject is whole in one
place: everything about a transcript (finding the file, reading it, parsing
it, cutting a window from it) is here, not split between a reader in the core
and a parser elsewhere. Daniel, 2026-11-24: "allow tools to have its own fs
module or import from scribe-store as needed. instead of creating logics
spread across multiple places".

```
activity_output.rs               the model's answer inside an Orbit agent activity's step output
fs.rs                            the crate's only file access
host.rs                          the host's node name (`host::name`)
transcript/                      discovery, reads, claude.rs and codex.rs parsing
window.rs                        the turns a pass or a capture looks at
marker.rs, marker/control.rs   `#scribe` markers, settling lines, `/scribe` commands
origin.rs                        whether a prompt was typed by the user
payload.rs                       hook payloads -> typed events
project.rs                       the project a working directory belongs to
memory_refresh.rs                pure memory-refresh request, answer, basis and apply shapes
session_distill.rs               shared inputs, output contracts and prompting rules for session distillation
session_distill/                 the distillation checks (check.rs, check/repair.rs)
voice.rs                         the user noun and configurable instruction text for model requests
text/                            tokens, normalization, whole-word phrase matching, verbatim comparison, claims, triggers
```

Invariants:

- File access goes through `fs.rs`; no other module in the crate names
  `std::fs`. It reads no environment variable and discovers no root: the
  caller passes resolved paths, which composition produced.
- It may use `scribe-store`: the contracts, and a repository where the
  function's job needs one (a transcript cursor, for example). A tool that
  writes takes the caller's `Tx`; it never calls `store.write` itself, so a
  flow still commits in one transaction.
- No clock and no randomness: a function that needs the time takes it as an
  argument.
- A tool is a function an app calls. Which command runs, in what order, and
  what is refused stay in the app: "is this line a marker" and "read this
  transcript from the cursor" are tools; "may this entry be approved" is an
  app rule.
- `text` owns lowercase-first word splitting and contiguous whole-word phrase
  matching. Entry supplies its split-before-lowercasing tokens for instruction
  checks. Memory supplies its policy for unordered membership in a `next` item.
- It never names `scribe-core`. It sits below the core because the Stop and
  capture hooks read transcripts, so that code must be reachable from an
  app. Whatever an Orbit activity calls is an ordinary command mapped to an
  app, and that app uses these functions.
- `session_distill` holds shared window and header requests and answers,
  budgeting, citation validation and repair. The session app builds them
  from the store, applies capture rules and commits the checked windows.

## Where each current file goes

Placement rule, in order. The tables apply it to the tree at `763052c`; where
an import shows a different home, place the file there and say so in the pull
request.

1. A type that is stored or returned as a record is a contract.
2. A function of bytes or text that decides nothing about a record is a tool.
3. A rule belongs to the app whose command it serves. Used by two apps, it
   goes to the lower one in the app order.
4. Anything about the context goes to `runtime`; anything about the host to
   `composition`.

### `scribe-domain`

| Module | Shapes to `store/contract/` | Functions to |
|---|---|---|
| `record`, `provider` | all | — |
| `origin` | — | amended: `tools/origin.rs` (it classifies a prompt's text) |
| `entry`, `entry/record`, `action`, `handoff` | `Entry`, ids, statuses, patches, filters, `Mode` | `app/entry/rule` |
| `session`, `activity`, `control` | `SessionRecord`, ids, `ControlState`, activity shapes | `app/session/rule`; `control::parse` to `tools/marker`; amended: `check_log` to `store/db/log.rs` |
| `proposal`, `pass/candidates` | `Proposal`, ids, states, `EntryCandidate` | `app/proposal/rule` |
| `tag` | `TagName` and tag shapes | `app/tag/rule` |
| `group` | group and seat shapes | `app/group/rule` |
| `memory/mod`, `memory/profile` | memory items, profile shapes | `app/memory/rule` |
| `message` | `Message` rows | `app/session/rule` |
| `transcript`, `transcript/codex` | the parsed message shape | `tools/transcript/` |
| `text`, `verbatim`, `claim`, `trigger` | — | `tools/text` (the hashes to the store's `digest`) |
| `capture` | — | marker scanning to `tools/marker`; settling rules to `app/hook/rule` |
| `annotation` | mark shapes | `app/mark/rule` |
| `pass`, `pass/repair`, `instruction` | — | `app/session/rule/` (window building to `tools/window`) |
| `voice` | — | amended: the prompt half to `core/config/voice.rs`, the entry half to `app/entry/rule/voice.rs` |
| `brief` | — | `app/brief/rule` |
| `consistency` | — | `app/consistency/rule` |
| `search` | — | `app/search/rule`; the tokenizer to `tools/text` |
| `checks/{entry,records}` | — | `app/entry/rule` |
| `checks/{group,memory,tag,admin}` | — | the app of the same name |
| `checks/candidates` | — | `app/proposal/rule` |
| `models` | — | Orbit activity shapes in `scribe-tools`; model adapters deleted in §19.5 |
| `config` | — | `core/config.rs` |
| `error` | — | amended: `store/error.rs` (the store's `Error`, which every store call returns); the apps' `CommandError` is `core/runtime/error.rs` |
| `redact` | — | `store/redact.rs` |
| `fixtures` | — | `store/fixture.rs`, behind `test-support` |

### `scribe-core/src/cases/`

| Files | To |
|---|---|
| `entry`, `entry_cmd`, `entry_verify`, `pickup` | `app/entry/` |
| `group`, `group/capture`, `group/close`, `group_add`, `group_close`, `group_cmd`, `group_join`, `group_leave`, `group_open`, `group_turns` | `app/group/` |
| `session`, `session_activity`, `catalog`, `pass`, `pass/run`, `continuation`, `transcript`, `codex`, `scribe_command` | `app/session/` |
| `mark`, `mark_retry`, `annotation` | `app/mark/` |
| `proposal`, `proposal_cmd`, `proposal_command` | `app/proposal/` |
| `memory`, `memory_block`, `memory_cmd` | `app/memory/` |
| `tag`, `tag_cmd` | `app/tag/` |
| `search` | `app/search/` |
| `brief` | `app/brief/` |
| `consistency_scan` | `app/consistency/` |
| `hook`, `session_start`, `session_end`, `stop`, `user_prompt_submit`, `instruction_check` | `app/hook/` |
| `ctx`, `resolve`, `read_error`, `write_error`, `audit` | `runtime/` |

Inside an app, a `<noun>_cmd` or `<noun>_command` file is the dispatcher and
becomes `mod.rs`; the rest become flow files named for their command
(`app/group/{open,join,leave,add,close,turns}.rs`).

### `scribe-store`

| Files | To |
|---|---|
| `db.rs`, `db/*`, `fsio`, `write`, `codec`, `archive`, `rebuild` | `db/` |
| `repo.rs` | `repository/mod.rs` (`Snapshot`, `Tx`) and one file per record |
| `documents`, `sessions`, `memory`, `tags`, `marks`, `pickups`, `candidates`, `ids` | the repository of that record; id resolution helpers stay beside it |
| command audit | `composition/execute.rs` and the kit audit log |
| `lib.rs` list and view types | `contract/` when a command returns them, else the repository |
| `init` | `scribe-core/src/app/admin/` |
| `seed`, `testing` | unchanged, behind `test-support` |

### `scribe` (binary)

| Files | To |
|---|---|
| `app.rs` | `scribe-core/src/composition.rs` |
| `models.rs`, `models/codex.rs` | Deleted in §19.5 of the design |
| `command/ports.rs` | the clock to `scribe-core/src/runtime/host.rs`; transcript discovery and reads to `scribe-tools/src/transcript/` |
| `audit_middleware.rs` | `scribe-core/src/runtime/audit.rs` |
| `command/hook/payload.rs` | `scribe-tools/src/payload.rs` |
| `command/hook/project.rs`, `group_add.rs`, `group_turns*`, `codex.rs`, `stop.rs`, `session_*.rs`, `user_prompt_submit.rs` | whatever is not argument mapping goes to `app/hook/` |
| `command/session/{pass,catalog,activity}.rs` | whatever is not argument mapping goes to `app/session/` |

## Guards

`scripts/check-architecture-map.sh` checks current crate-section paths (inline and in their fenced file trees), backticked path-like spans in each crate root's leading `//!` header (fenced blocks and placeholders skipped), the component app inventories, and the core audit-method and subject-count claims against the source tree. Historical migration tables are outside that path check.

`clippy.toml` (`clippy::disallowed_types` and `clippy::disallowed_methods`,
denied workspace-wide in `Cargo.toml`) and
`scripts/check-dependency-direction.sh` enforce what a crate edge cannot
(STD-02 R6). The ring map for `scribe-domain` was removed with the crate.

`clippy.toml` holds the path boundaries (resolved regardless of import
spelling), with lint expectations only on boundary owners, each scoped to the
approved operation and never to a whole module. The store file adapter
(`scribe-store/src/driver/file.rs`) scopes its expectations to individual
statements. The host
file-system adapter (`scribe-tools/src/fs.rs`), composition
(`scribe-core/src/composition.rs`) and the console module
(`scribe/src/output/common/console.rs`) scope theirs to the item (a wrapped
handle field or a small helper function) that performs the operation. No owner
uses a module-level `#![expect(...)]`: a module-wide expectation would also
silence every other disallowed path in that module, so a standard stream in
the file or composition adapters or an unbounded channel in the console module
would lint clean. The independent `clippy::exit` lint and the print-macro
bans stay active in every owner. `scripts/tests/check-gate.sh` compiles each
adapter's real expectations and requires an unapproved standard stream, an
unrelated disallowed method and a direct exit to fail. The boundaries:

- `std::fs` I/O types (`File`, `OpenOptions`, `ReadDir`, `DirEntry`,
  `DirBuilder`) and filesystem functions (`read`, `read_to_string`, `write`,
  `remove_*`, `create_dir*`, `rename`, `copy`, `hard_link`, `soft_link`,
  `metadata`, `symlink_metadata`, `set_permissions`, `read_dir`, `read_link`,
  `canonicalize`, `exists`) — only `scribe-store/src/driver/file.rs` beside
  `cw-fs`, `scribe-tools/src/fs.rs` for host files, and
  `scribe-core/src/composition.rs` for `PATH` metadata;
- `std::env` reads and directory discovery (`var`, `var_os`, `vars`,
  `vars_os`, `current_dir`, `home_dir`, `temp_dir`) and the process snapshot
  `cw_app::env::Env::capture` (only `scribe-core/src/composition.rs`; the
  binary has no exemption for environment reads);
- `std::io::{stdout,stderr}` and `std::io::IsTerminal::is_terminal` are listed
  together under the shared `clippy::disallowed_methods` lint. The three
  item-scoped `#[expect(clippy::disallowed_methods)]` helpers in
  `scribe/src/output/common/console.rs` (`stdout_lock`, `stderr_lock`,
  `stderr_handle`) suppress that lint for every matching call in each helper's
  body, not only its intended stream call; other items remain subject to the
  ban. Scribe probes terminal state through the sanctioned
  `cw_cli::Probe::detect` API at the CLI output boundary (STD-02 R15);
  public reexports of `stdout` and `stderr` are separately restricted to
  `scribe/src/output/` by `scripts/check-terminal-guard.sh`;
- Print macros and `dbg!` have separate lints: `main.rs` denies
  `clippy::print_stdout` and `clippy::print_stderr` at the crate root, and
  `Cargo.toml` denies `clippy::dbg_macro`. These independent macro lints remain
  active in the helpers;
- `std::process::Command::{output,status,spawn}` are banned in production code.
  A child runs only through `cw_supervise::run::Run::run`, in `app/update/child.rs`
  (`scribe update`), `app/work/call.rs` (the worker's confined provider calls)
  and `app/session/timer/manage.rs` (the service manager for the worker's timer).
- `std::process::exit` (also denied outside `main` by the independent
  `clippy::exit` lint, including in modules with disallowed-method expectations;
  the disallowed-path lint covers `main`, so commands exit through normal
  error handling and `ExitCode`);
- `std::sync::mpsc::channel` is banned in production code.
- `std::net::{TcpStream, TcpListener, UdpSocket}` are banned in every crate
  through `clippy::disallowed_types`, so no spelling (alias, absolute path,
  grouped import or macro expansion) opens a socket in `scribe-core` or
  `scribe-tools`; `scripts/tests/check-gate.sh` requires each of those
  spellings to fail in both crates.
- `rusqlite::Connection::open` and its `open_with_flags` forms (banned with no
  production exemption since `scribe-store` opens `scribe.db` through
  `cw-sqlite`).

`scripts/check-dependency-direction.sh` holds the crate and module rules:

- the banned crates per crate, from the table above (normal and build
  dependencies across all targets; dev-dependencies are exempt, including
  under `[target.*]`);
- unit import cycles and declared in-layer orders (STD-02 R6, R39): the
  import graph is acyclic between crates, between the top-level modules of
  every crate, and between the sibling modules of every layer and module
  directory. In a module layer, a reference through the parent module
  (`mod.rs`) to a type the parent re-exports from a sibling unit, or to a
  handle whose inherent methods a sibling unit implements (such as the
  `repository/mod.rs` handles), is an edge to that sibling unit. When the parent
  also implements that handle, the edge counts only when the reference names,
  or the file calls, one of the sibling's methods. Test-only code is excluded.
  Every layer with more than about ten units (`app/`, `store/`, `contract/`,
  `repository/`, `scribe-tools`, `command/`, `output/`) obeys its declared
  order in `ARCHITECTURE.md`. In the `repository/` order there, `message` sits
  below `entry`, so a path from `message` to an `entry` unit, direct or
  through the parent, is an order violation;
- the store follows the unit order above, resolving crate-root re-exports
  to their owning units. The repository and legacy units never name `Store`;
- the app order: an app imports only apps below it, and only through
  `app::<app>::` paths that `mod.rs` exports. The guard resolves relative
  `super::` paths and expands root re-exports and facades, including whole
  facade imports, to detect paths into another app's rules or flows;
- the core's root modules are `app`, `composition`, `config` and `runtime`: `lib.rs` declares a file module only for one of them;
- no `app/common`, `app/shared` or `app/util`;
- `composition.rs` imports no app;
- the binary names no `scribe_store`, `scribe_tools` or
  `scribe_core::runtime` path;
- in `scribe-tools`, nothing names `scribe_core`, calls `Store::write`,
  reads the clock or draws randomness;
- in the store, contracts read no clock and have no `fn check_`. Only
  `driver/sqlite/` names `cw_sqlite` or `rusqlite`. Connection setup,
  checkpointing and migrations use `cw-sqlite`; schema-changing SQL lives
  in `driver/sqlite/schema/`. The codec imports no driver and names no
  `cw-fs`. The file driver imports only the store's errors;
- the deleted paths (`scribe-domain`, `cases/`, the retired store database directory and the binary's moved files)
  stay deleted.

## Migration

No step changes behaviour: no CLI, output, help, exit-code, format-version or
schema change. ORB-27911 carries the deletions, and its goldens change there,
not here. Each step compiles and passes CI alone. Existing tests and goldens
move with their code, unmodified in content. No new test cases without
Daniel's approval (his rule of 2026-11-23); guards go in the script.

1. **Land this spec** as `docs/design/0-scribe/specs/architecture.md`, with the
   decision in `4_decisions.md` and the four-crate decision
   marked superseded.
2. **Apps and runtime.** `cases/` becomes `app/<app>/` and `runtime/`. Each
   app gets `Command`, `Outcome`, `Error`, `run` and `exec`. Handlers in the
   binary call `exec`. The app order guard arrives.
3. **Composition out of the binary.** `app.rs`, the port implementations,
   the audit guard moves into the core. The model adapters were moved and later deleted in §19.5. After this
   step the binary depends on nothing but `scribe-core`, and its tiers table
   in `ARCHITECTURE.md` is one row.
4. **Store layout.** `db/`, `repository/` and an empty `contract/`; use-case
   types leave `lib.rs`; `init.rs` moves to `admin`.
5. **Dissolve `scribe-domain`.** Shapes to `contract/`; transcript, window,
   marker and payload code to the new `scribe-tools` crate; rules to their
   apps; `config` and `error` to the core. One record family per pull request (entry, session, proposal, …) so
   each is reviewable; the crate is deleted in the last one.
6. **Docs and guards.** `ARCHITECTURE.md` rewritten from this spec, the
   script updated, `AGENTS.md` pointers and the paths in the other specs
   corrected.

Steps 2 and 3 can run before ORB-27911 finishes; they touch the same files as
its step 2 (the annotation and consistency model judgements), so the captain
sequences them. Step 5 is easier after ORB-27911, since less code moves.

## Amendments

Recorded on 2026-11-25 at the end of ORB-27921. Each is a departure the
captain accepted on the pull request named, and none touches the four
invariants.

- **The app contract is `exec(&Context, Command) -> Result<Outcome,
  CommandError>`**, not `exec(&Env, …) -> Result<…, Error>` (#434, #435).
  The binary holds one composed `Context` per process, and every app
  returns the core's `CommandError`. There is no `Runtime`: the `Context`
  owns what `Runtime::start` was to own.
- **Each app declares its audit beside its `Command`** (`Command::audit`,
  `Command::subject`), and `exec` takes no `Audit` (#470, on Daniel's
  direction). The plugin's routine `memory-refresh-apply` keeps its empty
  subject through `Command::Apply { by: Caller::Routine, .. }`.
- **`run` stays `pub(crate)`.** Tests use `exec`, `exec_unaudited` and the
  `test-support` entry points.
- **The app order is a total order** (`tag < mark < memory < entry <
  proposal < session < group < search < brief < consistency < hook <
  admin`), as the imports set it (#425–#431). ORB-28770 later split
  `admin` into `init` and `store` and added `transcript` (#537); the last
  bullet below has the current order.
- **The store's error is `store/error.rs`**, not `core/runtime/error.rs`
  (#449). Every store call returns it, and the store sits below the core.
- **`voice` is split** (#454): the prompt half is `core/config/voice.rs`,
  the entry half `app/entry/rule/voice.rs`.
- **Storage mechanisms stay in the store**, including the four refusals
  from #440, #444, #468 and #470 and the
  [entry provenance and journal checks](../4_decisions.md#entry-provenance-and-memory-journal-scrubbing-are-storage-mechanisms).
- **`origin` and project lookup are tools** (`tools/origin.rs`, #451;
  `tools/project.rs`, #431, #433). The core re-exports `origin`
  crate-privately (ORB-38705: the binary does not name it).
- **The core re-exports the store's shapes at its root and in modules at
  their old paths**, not as `scribe_core::contracts` (#439–#469). Test
  bodies moved unchanged against those paths. ORB-38705 and ORB-40224
  narrowed the public paths to those the binary names; the rest are
  crate-private or `test-support` only.
- **The plugin's routine tools are dispatched by the binary's handler**, not
  by `admin` (#430, #434). It resolves the envelope's root with
  `Context::at` and calls the owning command's handler. The exception is
  `session-pass-failover`, which is context-free and calls its helper directly
  ([the plugin paragraph](#scribe-binary)).
- **The `*Verbs` traits are exported under `test-support`** for tests, not
  removed (#425–#431).
- **`scribe-tools` bans `tempfile`** as well, and it, like the contracts,
  reads no clock.
- **The `admin` app is split by subject** (ORB-28770; [decision](../4_decisions.md#application-units-are-sliced-by-subject-std-02-r45),
  STD-02@8 §R45). `init` is its own app (`app/init/`, with the scaffold in
  `install.rs`). `store` holds `store migrate` and `export`, which both act on
  the one store resource. `transcript` is its own app (`app/transcript/`) and
  reaches `session` and `tag` only through their public exports. The app order
  in the layer rules is the current one; the total order quoted above is
  ORB-27921's, with `admin` last. `plugin` is no app, so it has no row in the
  command table. The migration tables and steps above describe ORB-27921's
  moves and are unchanged.

## Not decided here

- What the consistency scan
  keeps (open-item-19).

A departure from the crates, from "one repository per record", from
"contracts hold shapes only" or from the tools' limits (a tool that
writes takes the caller's `Tx`; tools never name `scribe-core`) goes back to Daniel
through the captain.
