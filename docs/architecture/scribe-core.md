---
type: architecture
summary: Component architecture for scribe-core, covering subject apps, runtime ports, host composition, configuration, and intra-crate ordering.
reader: a contributor adding or changing a subject app, runtime port, host setting, or config rule
question: what does scribe-core own, how are apps and ports laid out, and which imports are allowed?
created_date: 2026-12-09
updated_date: 2026-12-30
last_validated: 2026-12-30
---

# `scribe-core`

`scribe-core` owns Scribe's 16 subject apps, shared runtime ports, host composition, and configuration, allowing apps to import only lower apps through `mod.rs` and depending only on `scribe-store` and `scribe-tools`.

**On this page**

- [What it owns](#what-it-owns)
- [Main modules](#main-modules)
- [Dependencies](#dependencies)
- [Entry points](#entry-points)

## What it owns

An **app** is a folder under `app/` that owns one user-facing subject (`entry`, `group`, `session`, …). A **port** is a trait in `runtime/` that abstracts an external effect (clock, transcripts, redaction, locale, audit notes, machine). **Composition** (`composition.rs`) wires real host inputs onto those ports.

- **Subject apps (`app/<app>/`):** Implement `Command`, `Outcome`, `Error`, `exec`, and (for all apps except `init`, `update`, and `store`) a `run` helper: `pub(crate)`, except `transcript`'s (private to its module) and `work`'s (`pub fn run`, taking a warning callback). `work` is the one app with no `Error` type or alias: its `exec` and `run` return `Result<_, CommandError>` directly, and it re-exports `call::Failed` instead.
- **Shared runtime context and ports (`runtime/`):** Holds `Ctx`, port traits (`Clock`, `Transcripts`, `Redaction`, `Locale`, `AuditNotes`, `Machine`), id/session resolution, `CommandError`, and audit declarations.
- **Host composition (`composition.rs`, `composition/`):** Owns `Env::from_process()`, `Context::resolve`, `Context::at`, `Context::redactor`, `cw_app::exec` dispatch (`composition/execute.rs`), and port implementations (`composition/host/`).
- **Configuration (`config.rs`, `config/`):** Store configuration shapes and parsing, shipped-tag/capture merge, and voice prompt configuration.

Entry owns instruction authority, act vocabulary, and reply checks. It splits words before lowercasing and passes the prepared tokens to `scribe_tools::text::has_token_phrase`. Memory uses `scribe_tools::text::folded_words` for `next` routing and owns the unordered comparison within each item, the budget, and the masking policy.

### Crate-root re-exports

In a production build, the root and facade re-exports that `lib.rs` makes public are the ones the binary names: `app`, `composition`, `after_output`, the record shapes (`Entry`, `SessionId`, `Proposal`, …), `Error` and `CommandError`, and the root facades `action`, `annotation`, `brief`, `group`, `handoff`, `memory`, `message`, `search` and `voice` with the re-export `activity` and the `scribe-tools` text primitives `output_escapes`, `printf_word`, `replay_word` and `shell_word` (re-exported so the binary never names `scribe-tools` directly). Each facade keeps a path the binary names and lists by name what it renders for one concern, so the binary does not depend on which app or crate defines an item. Root shapes that only this crate names are `pub(crate)`.

`repository` is a shim for one path: it makes only `HistoryRow` public, the row the binary renders for an archived memory item. The crate reaches the other repository types at `store::repository`; they, the store's transaction and lock handles (`Snapshot`, `Tx`, `SessionLock`), the audit types and the rule validators are not public. A facade holds only `pub use` statements, so the dependency-direction guard can expand it.

`#[cfg(any(test, feature = "test-support"))]` gates what only tests name: the public facades `capture`, `control`, `models` and `text`; `annotation::MarkState` and `group::Seat`; the `brief` re-exports `DERIVED_DATA_NOTICE` and `build`; the `search` re-exports `Corpus` and `search`; the root shapes `AgentEntry`, `ItemAnswer`, `Topics`, `LinkType`, `SegmentOrigin`, `SegmentState`, `SessionLink`, `Redactor`, `Store` and `TagTable` (`pub(crate)` otherwise); the `testing` module and the `*Verbs` traits. The verb methods and proposal recovery rules that no command calls compile under the same gate. Dev-dependencies enable `test-support` for the binary's tests and `scribe-core`'s integration tests. The [paraphrase evaluation](../../crates/scribe-core/tests/paraphrase_eval.rs) uses `search::Corpus` and `search::search`.

`#[cfg(test)]` gates the `pub(crate)` facades `consistency`, `instruction` and `pass`, and, inside the other facades, the items only the moved unit tests name; all of these compile only in `scribe-core`'s unit-test build. The re-exports `origin`, `claim`, `trigger`, `verbatim`, `transcript` and `codex` are unconditional `pub(crate) use` declarations.

Apps use the lower app’s `mod.rs` exports for cross-app imports. They never use root facades or root re-exports to reach another app.

## Main modules

```text
lib.rs                   pub mod app, composition; root shapes and the facades the binary names
app/<app>/
  mod.rs                 Command (audit and subject), Outcome, Error (except work), exec, and (where used) run: dispatch only
  <flow>.rs              one file per command or hook event
  rule.rs, rule/         the app's pure rules (crate-private; reached through mod.rs or a root facade)
  verb.rs                the app's private store verbs (*Verbs)
runtime/
  mod.rs                 Ctx, the port traits (Clock, Transcripts, Redaction, Locale, AuditNotes, Machine)
  resolve.rs             id, session and transcript path resolution
  error.rs               CommandError, read and write error mapping
  audit.rs               command audit declarations, ordered effects and instruction notes
composition.rs           Env, Context: selected config/log values, process snapshot for terminal decisions, resolved roots, store, provider, caller sessions, and interactivity
composition/execute.rs   cw_app::exec dispatch, audit admission, and after_output settlement
composition/host/        runtime port traits implemented on Context
config.rs                config.toml shapes and parsing
config/tag.rs            tag and capture config, including the shipped-tag merge
config/voice.rs          the prompt half of voice
```

The core's four root modules are its places: `app`, `composition`, `config`, and `runtime`. `lib.rs` may declare a file module only for one of them; `scripts/check-dependency-direction.sh` fails any unlisted root module so new code lands in a defined place.

### Subject apps

Each app's public surface is `Command`, `Outcome`, `Error`, and `pub fn exec(ctx: &Context, command: Command) -> Result<Outcome, CommandError>` (`hook::exec` takes `Event` instead of `Command`; `work` has no `Error` type or alias, returning `CommandError` directly and re-exporting `call::Failed`).

- **Load, plan, commit:** A write flow reads through `store.read()` snapshots, plans with pure rules and `scribe-tools`, and commits through `store.write(|tx| ...)` or `store.transaction`. A flow may take several snapshots, so checks requiring atomicity re-run inside the write closure. Read-only command paths are `brief`, `search`, `message`, `transcript`, and `mark::Command::List`. The `mark` app also exposes `mark::record_marks`, a write helper used by `hook` to persist marker outcomes.
- **Context and `run`:** `composition::Context` holds the opened `Store`, Claude Code / Codex / Antigravity transcript roots, provider, caller session state, interactivity flag, and invocation surface. `exec` lends ports to the app's `run` as `Ctx<'_, CommandError>` via `ctx.core()` (implemented in `composition/host/`).
- **`*Verbs` traits.** `EntryVerbs`, `PickupVerbs`, `GroupVerbs`, `MarkVerbs`, `MemoryVerbs`, `ProposalVerbs`, `SessionVerbs`, `PassVerbs`, and `TagVerbs` are internal app traits with [test-gated crate-root re-exports](#crate-root-re-exports).

### Audit declarations

Mutating operations declare their audit metadata up front so refusals and partial batches are recorded reliably.

| App category | How audit metadata is declared |
|---|---|
| Standard apps | `mod.rs` implements `Command::audit()` (command path and commit mode, or `None` for reads; STD-01 R31) and `Command::subject(&Context)` (resolves record and author before running). |
| Apps without command audit methods (`brief`, `mark`, `search`, `message`) | Declare neither method and pass `None` to `composition::execute`. `mark::Command::List` is read-only; `mark::record_marks` is a write helper called by `hook`. |
| `hook` | Declares `audit()` and `subject(&Context)` on `Event` in `app/hook/stdin.rs`. |
| `memory-refresh-apply` | Keeps an empty subject through `Command::Apply { by: Caller::Routine, .. }`. |

Audited `exec` calls pass metadata and subject to `Audit::declared` and dispatch through `cw_app::exec` in `composition/execute.rs`. Single mutations start before dispatch, itemized commands admit ordered effects inside the store transaction before commit, and the binary settles pending outcomes after output.

### App import order

Apps import each other in one strict order, lowest first, and only through the lower app's `mod.rs` exports. Import store and tools items directly or through crate-root shapes. There is no `common`, `shared`, or `util` app, preventing hidden cycles.

```text
tag < mark < memory < entry < proposal < session < transcript < group < search < message < brief < hook < init < update < work < store
```

| App | Lower apps it calls |
|---|---|
| `tag`, `mark`, `store` | None |
| `init`, `update` | `session` |
| `memory`, `entry` | `tag` |
| `proposal` | `entry`, `tag` |
| `session` | `entry`, `memory`, `proposal`, `tag` |
| `transcript` | `session`, `tag` |
| `group`, `search` | `entry`, `session`, `tag` |
| `message` | `session`, `tag` |
| `brief` | `entry`, `memory`, `session` |
| `hook` | `brief`, `entry`, `group`, `mark`, `proposal`, `session`, `tag` |
| `work` | `memory`, `session` |

Code shared by two apps moves to the lower app, to `runtime` (ids, errors, audit), or to `scribe-tools` (transcripts, windows, markers, payloads). `scripts/check-dependency-direction.sh` checks relative `super::` paths and grouped `use` imports against this order. It expands root facades and re-exports to catch imports of another app’s `rule` module or flow files.

### Runtime and composition

`runtime` is `pub(crate)` so the binary never names it. `composition/host/` implements `runtime`'s ports on `Context` (STD-02 R42), so `runtime` never imports `composition` outside its tests.

`composition.rs` is the sole environment reader. `Env::from_process()` first reads the selected configuration and log values individually — `SCRIBE_ROOT`, `HOME`, `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `ANTIGRAVITY_APP_DATA_DIR`, `CLAUDE_CODE_ENTRYPOINT`, `CLAUDE_CODE_SESSION_ID`, `CODEX_THREAD_ID`, `ANTIGRAVITY_CONVERSATION_ID`, `SCRIBE_LOG`, `SCRIBE_RELEASE_PUBLIC_KEY_FILE`, `SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE`, and `SCRIBE_SERVICE_MANAGER` — then captures one separate full `cw_app::Env` snapshot for the terminal decision (help width and `Console::detect`). The individual reads include the release-key override and its acknowledgement, which `Context::resolve` carries into the update context (the override is honored only when the acknowledgement is `1`); the later snapshot is for the binary's terminal decision, is not consulted by the core, and may include values already read individually.

- **Redaction:** `Context::redactor` reads default and configured `[redact] env` names live and fails closed if a configured name is unset. It also reads Scribe's own sign-in (`<root>/sign-in/claude-code`) once per context when that file gives a secret — an API-key-shaped line is refused as a sign-in but still masked — and continues with the existing masks if the file is absent or refused unread.
- **Root resolution:** `Context::resolve` picks `--root` > `SCRIBE_ROOT` > `$HOME/.scribe` and opens `Store` with no config I/O; `Context::at` wraps a plugin-supplied root and optional transcripts. Config loads on demand through the store.

### Side-effect exceptions and Orbit activities

| Area | Location | Behavior |
|---|---|---|
| Scaffold and updater locks | `app/init/install.rs`, `app/update/flow.rs` | Use `cw-fs` for project scaffold writes, init locking, and the updater installation lock. |
| Supervised child runs | `app/update/child.rs` | Spawns `curl`, `npm` and the new binary's `init` or `summary refresh`, each through `cw-supervise`. |
| Confined provider runs | `app/work/call.rs`, `app/work/confine/` | Spawns the provider for Scribe's own runs: confined by `cw-sandbox` (Seatbelt on macOS, Bubblewrap on Linux), supervised by `cw-supervise`, with Scribe's own sign-in as one variable. No run starts where the sandbox cannot be applied. |
| Timer service-manager requests | `app/session/timer/manage.rs` | Spawns `launchctl` or `systemctl` (or the stand-in `SCRIBE_SERVICE_MANAGER` names) through `cw-supervise` to load and unload the job that starts `scribe summary run`; each request is one fixed argument list under a deadline. |
| Orbit activities | `session`, `memory`, `scribe-tools` | Session pass, catalog, and memory refresh use deterministic prepare/apply shapes in `scribe-tools` while Orbit runs model calls. Group close is a CLI command; its optional `--if-evidence` flag checks the evidence digest only when supplied. |

## Dependencies

- **Internal:** `scribe-store`, `scribe-tools`.
- **Banned:** `clap`, `tracing-subscriber`, terminal crates, `rusqlite`, `cw-sqlite`, `rustix`, and `tempfile` in normal and build dependencies.

### Guards

`scripts/check-architecture-map.sh` checks the app table, audit-method list, and subject-app counts against the app directories and their modules.

| Guard | Rule | Why |
|---|---|---|
| Composition isolation | `composition.rs` imports no app. | Keeps host wiring below all subject apps so apps can depend on `Context`. |
| Disallowed method expects | Item-scoped `#[expect(clippy::disallowed_methods)]` on the env/cwd/`PATH` helper functions in `composition.rs`; statement-scoped expects on `let outcome = run.run();` for `cw_supervise::Run::run` in `app/update/child.rs`, `app/work/call.rs` and `app/session/timer/manage.rs`. | Confines env reads and supervised child runs to exact boundary functions. |
| Sockets and subprocesses | `clippy.toml` bans `std::net` sockets and the `std::process::Command` run methods (`spawn`, `status`, `output`); `scripts/tests/check-gate.sh` proves boundary leaks fail. | Prevents unapproved network calls or unsupervised subprocesses. |
| No stdout/stderr prints | `lib.rs` denies `clippy::print_stdout` and `clippy::print_stderr`. | Keeps library diagnostics on `tracing` and output in `scribe`. |

### Test support

The `test-support` feature enables `scribe-store`'s and `scribe-tools`'s `test-support`, re-exports `testing`, and exposes `*Verbs` plus unaudited test entry points (`app::session::exec_unaudited`, `app::hook::exec_unaudited`, `app::hook::group_add`). Store tests that call `*Verbs` live in `src/tests/store/`.

## Entry points

| Entry point | Purpose |
|---|---|
| `crates/scribe-core/src/lib.rs` | Crate root re-exports and `after_output`. |
| `scribe_core::composition::{Env, Context}` | Host resolution and context construction. |
| `scribe_core::app::<app>::exec` | Public command execution entry point for each of the 16 subject apps. |

For design intent, see [the architecture spec](../design/0-scribe/specs/architecture.md) and [the decisions log](../design/0-scribe/4_decisions.md).
