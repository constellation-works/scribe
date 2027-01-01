---
type: architecture
summary: Component architecture for the scribe binary crate, covering CLI parsing, command-to-app mapping, rendering layers, and binary boundaries.
reader: a contributor changing a CLI command, flag, help page, or output format
question: what does the scribe binary own, where does each command or renderer live, and what may it depend on?
created_date: 2026-12-09
updated_date: 2027-01-01
last_validated: 2027-01-01
---

# `scribe` (binary)

The `scribe` binary is the CLI, hook, and Orbit-plugin frontend over `scribe-core`: it parses arguments in `cli.rs`, maps app commands in `command/` to `scribe-core` apps, handles CLI-only completions before context or app dispatch, renders outcomes in `output/`, and depends only on `scribe-core`.

## What it owns

An **app** is a subject folder under `scribe-core` that owns one user-facing noun's rules and store writes. The **kit** (`cw-cli`, `cw-app`) provides the shared terminal sink and process environment snapshot.

- **CLI declarations and help:** `clap` argument types (`cli.rs`) and grouped root help (`help.rs`).
- **Command-to-app mapping (`command/`):** Translates parsed arguments into each `scribe-core` app's `Command` and wraps returned `Outcome` values into output payloads.
- **Rendering and terminal decisions (`output/`):** Drives the `cw-cli` sink—startup help and version to locked stdout, usage errors and logging to stderr, and post-parse console selection from the captured `cw-app` snapshot and terminal probe.
- **Error mapping (`error.rs`):** Turns `CommandError` and `scribe_core::Error` values into one-line messages, hints, and exit codes.
- **Post-output audit settlement (`main.rs`):** Runs `scribe_core::after_output` to settle pending kit audit outcomes after the output attempt returns, including when writing or flushing reports an error.

Command handlers declare no audit, read no environment variables directly, open no store, read no transcript, and branch on no record state. Keeping handlers thin guarantees every surface enforces `scribe-core`'s single set of rules.

## Main modules

```text
main.rs              capture env and terminal snapshot (composition), probe help width, parse, handle completions, detect console, resolve Context for normal commands, run, render, map exit code, settle audit
cli.rs               clap declarations
help.rs              the grouped root help
command/<noun>.rs    a noun with three or fewer verbs: arguments -> app::<app>::Command; Outcome -> payload
command/<noun>/      nouns with four or more verbs (entry, group, memory, proposal, session): noun dispatch, per-verb arguments and shared rendering
command/hook/        maps the four hook event verbs to app events; sibling modules provide helpers
output/              CLI output layer (STD-02 R48); the sink itself is the kit's `cw-cli`
  mod.rs             module wiring, re-exports and dispatch enums (`Output`, `Record`, `Records`)
  <command>.rs       one file per top-level command holding its payloads and rendering
  common/            shared console/sink, record envelopes, table/detail formatting, usage, color and printable helpers
error.rs             app errors -> one-line message and exit code
tests/               the binary's own tests (cfg(test))
```

### Command-to-app mapping

`scripts/check-architecture-map.sh` checks the app column against the core app directories and requires the `message` command row to map to `message`.

Every app command maps to one `scribe-core` app (`store` and `export` both route to the `store` app, `status` to `session` except `status --check` to `work`, and `summary` to `work`). `completions <shell>` is CLI-only: `Cli::from_matches` returns it as `Parsed::Completions`, and `main` handles it before resolving a context or dispatching an app. It needs no store or root. `init` is the one command that calls two apps: its own app, and then the `work` app for what it does about summaries. That second step runs from `main` once init's report is out and its audit line is settled; with `--json` it runs before the one report. Both are in the `summaries` command module.

| Command | App |
|---|---|
| `entry` | `entry` (`supersede` -> `proposal`, `tag` -> `tag`) |
| `group` | `group` |
| `session` | `session` |
| `status` | `session` (`status --check` -> `work`) |
| `summary` (old `summaries` and `work` hidden) | `work` (including `work::run`) |
| `transcript` | `transcript` |
| `entry mark` (old `mark list` hidden) | `mark` |
| `proposal` | `proposal` |
| `memory` | `memory` |
| `tag` (deprecated) | `tag` |
| `search` | `search` |
| `message` | `message` |
| `brief` | `brief` |
| `hook` | `hook` |
| `init` | `init`, then `work` for summaries |
| `update` | `update` |
| `store`, `export` | `store` |

### Orbit plugin transport (`plugin call`)

`plugin` is the Orbit backend's stdin/stdout transport, not a user subject, so it has no app of its own. `command/plugin.rs` resolves the envelope's root with `Context::at` for routine tools that need a context and calls the owning app's `exec` (or command handler). The `session-pass-failover` arm is context-free: it calls the failover helper directly without resolving a routine context.

| Routine family | Tools served by `scribe plugin call` |
|---|---|
| Session pass | `session-pass-prepare`, `session-pass-apply`, `session-pass-fail`, `session-pass-failover` |
| Session catalog | `session-catalog-begin` |
| Memory refresh | `memory-refresh-prepare`, `memory-refresh-apply` |

### In-layer module orders

Both `command/` and `output/` declare a strict one-way import order so sibling modules cannot form cycles (STD-02 R39). Each module may import only modules earlier in its list.

`command/` (20 modules):

```text
instruction < store < brief < mark < entry < export < group < hook < init < update < memory < proposal < search < message < session < status < summaries < work < transcript < plugin
```

`output/` (20 modules: `common/` plus one file per top-level command, STD-02 R48):

```text
common < entry < export < group < hook < init < update < mark < memory < proposal < search < message < session < catch_up < status < store < tag < transcript < brief < plugin
```

## Dependencies

- **Internal:** `scribe-core` only. `scribe-core` re-exports the `scribe-store` record shapes the binary names at its root (`scribe_core::Entry`, `scribe_core::SessionId`, …) and keeps root facades for the concerns the binary renders (`scribe_core::handoff`, `scribe_core::memory`, `scribe_core::brief`, …) so rendering needs no dependency on `scribe-store` or `scribe-tools`. `scribe_core::repository` is a shim that exposes only `HistoryRow`, for archived memory items. The binary's tests also name `scribe_core::capture`, `control`, `models`, `text` and root shapes such as `Store` and `Redactor`, which are public only under `test-support` ([the full list](scribe-core.md#crate-root-re-exports)).
- **Normal external:** `cw-app`, `cw-cli`, `clap`, `serde`, `serde_json`, `thiserror`, `time`, `tracing-subscriber`, and `nix` (Unix only). `scribe` is the only crate that declares `clap` or `tracing-subscriber`.
- **Banned:** `rusqlite`, `cw-sqlite`, `scribe-store`, and `scribe-tools` in normal and build dependencies. Dev-dependencies are exempt: integration tests stage database states with `rusqlite`, use `tempfile`, and measure display widths with `unicode-width`.

### Guards

| Guard | Rule | Why |
|---|---|---|
| Lower-crate ban | The binary never names `scribe_store`, `scribe_tools`, or `scribe_core::runtime`. | Keeps persistence, host utilities, and internal ports behind `scribe-core`. |
| Output isolation | `output/` never imports `crate::app`, `crate::cli`, or `crate::command`. | Stops rendering from pulling in CLI parsing or command logic. |
| Stream boundary | `clippy.toml` denies `std::io::{stdout,stderr}` and `IsTerminal::is_terminal`; only `stdout_lock`, `stderr_lock`, `asks_a_person`, and `stderr_handle` in `output/common/console.rs` carry item-scoped `#[expect(clippy::disallowed_methods)]`. | Guarantees closed pipes are handled cleanly and terminal detection goes through `cw_cli::Probe::detect`. |
| Terminal guard | `scripts/check-terminal-guard.sh` confines public stream re-exports and `Terminal::(decide|detect)` / `Probe::detect` to `output/`. | Prevents a second, disagreeing terminal decision elsewhere. |
| Macro lints | `main.rs` denies `clippy::print_stdout` and `clippy::print_stderr`; `Cargo.toml` denies `clippy::dbg_macro`. | Prevents panicking print macros or stray debug output on stdout/stderr. |

## Entry points

- `crates/scribe/src/main.rs` (`main`, `run`): builds `Env`, parses `Cli`, handles completions before context resolution, then builds `Context` for normal app dispatch, computes `command::short_ids`, emits output, and settles the audit outcome after the output attempt returns.
- Integration test targets live in `crates/scribe/tests/`, loading `support/<subject>.rs` fixtures and `include!` case files.

For design intent, see [the architecture spec](../design/0-scribe/specs/architecture.md), [the output contract](../design/0-scribe/specs/output-contract.md), and [the terminal tables spec](../design/0-scribe/specs/terminal-tables.md).
