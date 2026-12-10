---
type: architecture
summary: Component architecture for scribe-core, covering subject apps, runtime ports, host composition, configuration, and intra-crate ordering.
created_date: 2026-12-09
updated_date: 2026-12-09
---

# `scribe-core`

`scribe-core` holds the subject apps, shared runtime ports, host composition, and configuration. For design intent, see [the architecture spec](../design/0-scribe/specs/architecture.md) and [the decisions log](../design/0-scribe/4_decisions.md).

## What it owns

- Subject apps (`apps/<app>/`), each implementing `Command`, `Outcome`, `Error`, `exec`, and `run`.
- Shared runtime context and ports (`runtime/`): `Ctx`, port traits (`Clock`, `Transcripts`, `Redaction`, `Locale`, `AuditNotes`), id/session resolution, `CommandError`, and command audit declarations.
- Host composition (`composition.rs` and `composition/`): `Env::from_process()`, `Context::resolve`, `Context::at`, `Context::redactor`, `cw_app::exec` dispatch (`composition/execute.rs`), and port implementations (`composition/host/`).
- Configuration (`config.rs` and `config/`): store configuration shapes and parsing, tag/capture merge, and voice prompt configuration.
- Crate-root re-exports of `scribe-store` contracts and moved compatibility modules (`lib.rs`).

## Main modules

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

The core's root modules are its places: `apps`, `composition`, `config`, and `runtime`. `lib.rs` declares a file module only for one of them, and `scripts/check-dependency-direction.sh` fails any unlisted root module.

### Apps

An app is one subject a user names on the command line. Its public surface is `Command`, `Outcome`, `Error`, and `pub fn exec(ctx: &Context, command: Command) -> Result<Outcome, CommandError>`.

- **Audit declarations:** Each app's `mod.rs` implements `Command::audit()` and `Command::subject(&Context)`, except that the read-only `brief`, `mark`, and `search` apps have neither (passing no audit to `composition::execute`), and `hook` declares on its `Event` instead. `Command::audit()` gives the command path and whether it commits stepwise, or `None` for a read (STD-01 R31); `Command::subject(&Context)` resolves the record and author before running so refusals are attributable too. Audited `exec` calls pass both to `Audit::declared` and dispatch through `cw_app::exec` in `composition/execute.rs`. Single mutations start before dispatch; itemized commands admit ordered effects inside the store transaction before commit; the binary settles pending outcomes after output. `memory-refresh-apply` keeps its empty subject through `Command::Apply { routine: true, .. }`.
- **Context and `run`:** `composition::Context` holds the opened `Store`, Claude Code / Codex / Antigravity transcript roots, provider, interactivity flag, invocation surface, and kit audit handle. `exec` lends ports to `pub(crate)` `run` as `Ctx<'_, CommandError>` (`ctx.core()`, `composition/host/`).
- **Load, plan, commit:** Each flow reads from one `store.read()` snapshot, plans with its app's rules and `scribe-tools`, and commits in one `store.write(|tx| ...)`. Checks requiring atomicity re-run inside the closure.
- **`*Verbs` traits:** `EntryVerbs`, `GroupVerbs`, `SessionVerbs`, … are private to their app and exported at the crate root under `test-support` only.

Apps import each other strictly in one order, lowest first, and only through the lower app's `mod.rs` (never its flow files); there is no common, shared, or util app:

```
tag < mark < memory < entry < proposal < session < transcript < group < search < brief < consistency < hook < init < update < store
```

- `entry` and `memory` call `tag`; `proposal` calls `entry` and `tag`;
- `session` calls `entry`, `memory`, `proposal`, and `tag`; `transcript` calls `session` and `tag`;
- `group` calls `entry`, `session`, and `tag`; `search` calls `entry`, `session`, and `tag`;
- `brief` calls `memory` and `session`; `consistency` calls `proposal`, `session`, and `tag`;
- `hook` calls `brief`, `entry`, `group`, `mark`, `proposal`, `session`, and `tag`;
- `init`, `update`, `mark`, `store`, and `tag` call no app.

Code shared by two apps goes to the lower app, to `runtime` (ids, errors, audit), or to `scribe-tools` (transcripts, windows, markers, payloads). Relative `super::` and grouped `use` imports resolve to the same order in `scripts/check-dependency-direction.sh`.

### Runtime and composition

- `runtime` is `pub(crate)` (the binary never names it). `composition/host/` implements `runtime`'s ports on `Context` (STD-02 R42) so `runtime` never imports `composition`.
- `composition.rs` is the sole environment reader: `Env::from_process()` reads `SCRIBE_ROOT`, `HOME`, `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `ANTIGRAVITY_APP_DATA_DIR`, `CLAUDE_CODE_ENTRYPOINT`, session IDs (`CLAUDE_CODE_SESSION_ID`, `CODEX_THREAD_ID`, `ANTIGRAVITY_CONVERSATION_ID`), and `SCRIBE_LOG` individually, and separately captures the full process environment once as `cw_app::Env` for help width and `Console::detect`. `Context::redactor` reads default and configured `[redact] env` names live when constructing a redactor.
- `Context::resolve` picks `--root` > `SCRIBE_ROOT` > `$HOME/.scribe` and opens `Store` (no config I/O during construction); `Context::at` wraps a plugin-supplied root and optional transcripts. Configuration is read on demand through store-backed config access.
- `apps/init/install.rs` uses `cw-fs` for scaffold writes and locking; `apps/update/flow.rs` uses its installation lock; only `apps/update/child.rs` spawns child processes (`curl`, `npm`, new-binary `init`), through `cw-supervise`.
- Session pass, catalog, rebuild, group close, and memory refresh use deterministic prepare/apply operations whose request/answer shapes live in `scribe-tools`, while Orbit runs model activities. Group close checks `--if-evidence` when supplied (always required by the plugin).

## Dependencies

- **Internal:** `scribe-store`, `scribe-tools`.
- **Banned:** `clap`, `tracing-subscriber`, any terminal crate, `rusqlite`, `cw-sqlite`, `rustix`, `tempfile` (normal/build dependencies).
- **Guards:** `composition.rs` imports no app; item-scoped `#[expect(clippy::disallowed_methods)]` covers env/cwd/`PATH` helpers in `composition.rs` and `cw_supervise::Run::run` in `apps/update/child.rs`; `std::net` sockets and subprocesses are banned by `clippy.toml` (`scripts/tests/check-gates.sh` verifies boundary leaks fail).
- **Test support:** The `test-support` feature enables `scribe-store`'s `test-support` feature, re-exports `testing`, and exposes `*Verbs` plus unaudited test entry points (`apps::session::exec_unaudited`, `apps::hook::exec_unaudited`, `apps::hook::group_add`). Store tests that call `*Verbs` live in `src/tests/store/`.

## Entry points

- `crates/scribe-core/src/lib.rs`: crate root re-exports and `after_output`.
- `scribe_core::composition::{Env, Context}`: host resolution and context construction.
- `scribe_core::apps::<app>::exec`: public command execution entry point for each of the 15 subject apps.
