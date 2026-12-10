---
type: architecture
summary: Component architecture for the scribe binary crate, covering CLI parsing, command-to-app mapping, rendering layers, and binary boundaries.
created_date: 2026-12-09
updated_date: 2026-12-09
---

# `scribe` (binary)

The `scribe` binary is the CLI, hook, and Orbit-plugin frontend over `scribe-core`. For design intent, see [the architecture spec](../design/0-scribe/specs/architecture.md), [the output contract](../design/0-scribe/specs/output-contract.md), and [the terminal tables spec](../design/0-scribe/specs/terminal-tables.md).

## What it owns

- Clap argument declarations (`cli.rs`) and grouped root help (`help.rs`).
- Mapping parsed arguments to each `scribe-core` app's `Command` and translating returned `Outcome` values into output payloads (`commands/`).
- Output rendering and terminal decisions (`output/`) using the kit's `cw-cli` sink: startup help and version to locked stdout, usage errors and logging to stderr, and post-parse console selection from the captured `cw-app` process snapshot and terminal probe.
- Mapping `CommandError` values into one-line error messages and exit codes (`error.rs`).
- Settling pending kit audit outcomes after output (`main.rs` via `scribe_core::after_output`).

Command handlers declare no audit, read no environment variables directly, open no store, read no transcript, and branch on no record state.

## Main modules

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

### Command-to-app mapping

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

`plugin call` serves the Orbit plugin's tools. Its routine and workflow tools (`session-pass-prepare`, `session-pass-apply`, `session-pass-fail`, `session-catalog-begin`, `session-rebuild-prepare`, `session-rebuild-apply`, `session-rebuild-finish`, `consistency-scan`, `memory-refresh-prepare`, `memory-refresh-apply`, `group-close-prepare`, `group-close-apply`) have no flow of their own: the handler resolves the envelope's root with `Context::at` and calls the app's `exec` (or command handler that owns the work). `plugin` is the Orbit backend's transport, not a subject, so it has no app of its own.

### In-layer module orders

The `commands/` layer (18 modules) imports only strictly earlier modules in this order (STD-02 R39):

```
instruction < store < brief < consistency < entry < export < group < hook < init < update < mark < memory < proposal < search < session < tag < transcript < plugin
```

The `output/` layer (18 modules: `common/` plus one file per top-level command, STD-02 R48) imports only strictly earlier modules in this order (STD-02 R39):

```
common < entry < export < group < hook < init < update < mark < memory < proposal < search < session < store < tag < transcript < brief < consistency < plugin
```

## Dependencies

- **Internal:** `scribe-core` only. `scribe-core` re-exports `scribe-store` record shapes at its root (`scribe_core::Entry`, `scribe_core::SessionId`, …) and moved modules (`scribe_core::handoff`, `scribe_core::capture`, `scribe_core::origin`, …) so rendering needs no direct dependency on `scribe-store` or `scribe-tools`.
- **Normal external:** `cw-app`, `cw-cli`, `clap`, `serde`, `serde_json`, `thiserror`, `time`, `tracing-subscriber`. `scribe` is the only crate that declares `clap` or `tracing-subscriber`.
- **Banned:** `rusqlite`, `cw-sqlite` (in normal and build dependencies; dev-dependencies may stage test databases with `rusqlite`, use `tempfile`, and measure display widths with `unicode-width`).
- **Guards:** The binary never names `scribe_store`, `scribe_tools`, or `scribe_core::runtime`, and `output/` never imports `app`, `cli`, or `commands`. `clippy.toml` denies `std::io::{stdout,stderr}` and `IsTerminal::is_terminal` workspace-wide; only the three item-scoped `#[expect(clippy::disallowed_methods)]` helpers in `output/common/console.rs` (`stdout_lock`, `stderr_lock`, `stderr_handle`) access streams directly, while terminal detection uses `cw_cli::Probe::detect`. `main.rs` denies `clippy::print_stdout` and `clippy::print_stderr`, `Cargo.toml` denies `clippy::dbg_macro`, and `scripts/check-terminal-guard.sh` keeps stream re-exports and `Terminal::(decide|detect)` / `Probe::detect` inside `output/`.

## Entry points

- `crates/scribe/src/main.rs` (`main`, `run`): builds `Env` and `Context`, parses `Cli`, runs `commands::run`, computes `commands::short_ids`, emits output, and settles the audit outcome.
- Integration test targets live in `crates/scribe/tests/` (`support/<subject>.rs` and `include!` case files).
