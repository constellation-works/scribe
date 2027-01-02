---
type: architecture
summary: Slim architecture overview holding scribe's layering rules, component dependency table, cross-crate guard rules, and links to per-component pages.
created_date: 2026-11-02
updated_date: 2026-12-31
last_validated: 2027-01-02
---

# Architecture

Scribe splits its code across four crates—CLI surface, subject apps, persistence, and stateless tools—with imports allowed only downward from `scribe` toward `scribe-store`.

Every CLI command and provider hook parses input in `scribe`, calls one `exec` function in a `scribe-core` app (a folder owning one user-facing subject such as `message` for evidence inspection), and renders what comes back—except `scribe init`, which runs `init::run` (`init::exec`) and then invokes `work::exec` when summaries apply (including recording an interactive decline). Persisted data lives in `scribe-store`, organized as one repository (a record-family handle) per record kind.

## Layering rules

```text
scribe  ->  scribe-core  ->  scribe-store
                 |                ^
                 +-> scribe-tools-+
```

- **`scribe` (binary):** Parses CLI arguments, renders help and command output, and settles audit outcomes through `scribe-core` only; it never opens the store, reads environment variables directly, or names `scribe_store`, `scribe_tools`, or `scribe_core::runtime`, keeping terminal code out of the core.
- **`scribe-core`:** Owns subject apps (`app/<app>/`), shared runtime ports (traits abstracting host effects in `runtime/`), host composition (wiring host inputs in `composition.rs`), and `config.rs`; apps call lower apps only through their `mod.rs` exports in declared order. Root facades preserve compatibility for the binary. The `runtime` module never imports `composition` outside tests.
- **`scribe-store`:** Sole owner of the data root and `scribe.db`, isolating storage behind the internal order `contract, printable < error < digest, redact < driver < codec < repository < legacy < store`, where a driver wraps SQLite or filesystem mechanisms.
- **`scribe-tools`:** Holds stateless utilities for host files, transcripts, `#scribe` markers, pass windows, hook payloads, project lookup, Orbit activity shapes, and text; it never names `scribe_core`, calls `Store::write`, reads env/clock/randomness, or spawns processes.

## Crates

| Crate | Owns | Internal dependencies | Banned | Page |
|---|---|---|---|---|
| `scribe` | CLI arguments, grouped root help, command-to-app mapping, `cw-cli` rendering, exit codes, and post-output audit settlement. | `scribe-core` | `rusqlite`, `cw-sqlite`, `scribe-store`, `scribe-tools` | [docs/architecture/scribe.md](docs/architecture/scribe.md) |
| `scribe-core` | Subject apps (`app/<app>/`), `runtime/` ports, host `composition`, `config`, `cw-supervise` child runs for `update`, and `work`'s confined provider runs (`cw-sandbox`, `cw-supervise`). | `scribe-store`, `scribe-tools` | `clap`, `tracing-subscriber`, terminal crates, `rusqlite`, `cw-sqlite`, `rustix`, `tempfile` | [docs/architecture/scribe-core.md](docs/architecture/scribe-core.md) |
| `scribe-store` | Data root, `scribe.db` (`cw-sqlite`), `cw-fs` file layer, one repository per record, `contract/`, `codec/`, and `legacy/`. | — | `clap`, `tracing-subscriber`, terminal crates, direct `rusqlite` | [docs/architecture/scribe-store.md](docs/architecture/scribe-store.md) |
| `scribe-tools` | Stateless transcript discovery and parsing, pass windows, `#scribe` markers, hook payloads, project lookup, activity shapes, and text primitives. | `scribe-store` | `clap`, `tracing-subscriber`, terminal crates, `rusqlite`, `cw-sqlite`, `tempfile` | [docs/architecture/scribe-tools.md](docs/architecture/scribe-tools.md) |

Banned crates apply to normal and build dependencies across all targets (`[dependencies]`, `[build-dependencies]`, `[target.<cfg>.dependencies]`, `[target.<cfg>.build-dependencies]`). Dev-dependencies are exempt: `scribe-core` and `scribe` tests stage database states with `rusqlite` and use `tempfile`, and `scribe` renderer tests check display widths with `unicode-width`.

## Guards

Automated checks keep these crate boundaries and lints from eroding over time.

| Mechanism | What it enforces | Why |
|---|---|---|
| `clippy.toml` and `Cargo.toml` | Denies `disallowed_methods`, `disallowed_types`, `clippy::exit`, and `clippy::dbg_macro` workspace-wide; caps parameters at seven including receiver (STD-02 R51); all four crate roots deny `clippy::print_stdout` and `clippy::print_stderr`. | Confines I/O, environment reads, processes, and stream writes to approved boundary items. |
| `scripts/check-dependency-direction.sh` | Enforces crate allowlists and banlists, acyclic module graphs, and declared in-layer orders across `command/`, `output/`, `app/`, `store/`, `contract/`, `repository/`, and `scribe-tools` (STD-02 R1–R6, R39). | Prevents upward imports, import cycles, and undeclared module dependencies. Checks root facades and re-exports for paths into another app’s rules or flows. |
| `scripts/check-terminal-guard.sh` | Confines `std::io::{stdout,stderr}` public re-exports and terminal/probe calls to `output/`, and terminal/log env variable names to `composition.rs`. | Ensures only one layer decides terminal format, color, and width. |
| `scripts/check-architecture-map.sh` | Checks every crate has a linked page in `docs/architecture/`, every top-level module is named, component paths, current spec paths, and path spans in crate-root `//!` headers exist, app inventories and audit/count claims match the tree, and crate roots and top-level modules open with `//!` (STD-02 R43). | Stops architecture docs and crate-root rustdoc paths from drifting behind the source tree. |
| `scripts/tests/check-gate.sh` | Runs fixture cases against the structure, Clippy, and terminal guards. | Proves boundary leaks actually fail the gates. |

### Disallowed paths in `clippy.toml`

`clippy.toml` bans these paths across the workspace so callers route host side effects through the single owning boundary.

| Category | Disallowed paths |
|---|---|
| Filesystem | `std::fs` I/O types and functions |
| Environment | `std::env` reads and directory discovery, `cw_app::env::Env::capture` |
| Processes | `std::process::Command::{output,status,spawn}`, `cw_supervise::run::Run::run` (three callers: `app/update/child.rs`, `app/work/call.rs` and `app/session/timer/manage.rs`), `std::process::exit` |
| Channels and sockets | `std::sync::mpsc::channel`, `std::net::{TcpStream, TcpListener, UdpSocket}` |
| Database and streams | `rusqlite::Connection::open*`, `std::io::{stdout,stderr}`, `IsTerminal::is_terminal` |

Production code may override these bans only with narrowly item- or statement-scoped `#[expect]` attributes carrying a reason on approved boundary items—never module-wide. Each component page names its approved boundary items. Test modules and `scribe-store`'s test-support module are the only exception and carry module-wide `#![expect]` attributes.

### History and upgrade rules

| Rule | Detail |
|---|---|
| No fabricated timestamps (STD-02 R16) | A persisted timestamp never defaults to the current time on read. |
| Retired paths stay absent (STD-02 R17) | `scripts/check-dependency-direction.sh` fails if `scribe-domain`, the flat cases directory, or retired core module names reappear. |
| Upgrade boundary (STD-02 R44) | Legacy archive handling and migrations across `legacy/` and `store/` live in [docs/architecture/scribe-store.md](docs/architecture/scribe-store.md#upgrade-boundary). |

## How to update this map

This file is the slim overview required by STD-09 §R21. End-to-end data flow lives in [`docs/architecture/`](docs/architecture/README.md), and per-component module trees live in the linked component pages.

A new crate, dependency edge, app, or guard updates this file, the affected `docs/architecture/` page, [the architecture spec](docs/design/0-scribe/specs/architecture.md), and the gate scripts in the same commit.

For design rationale, see [the four-crate decision](docs/design/0-scribe/4_decisions.md#scribe-is-laid-out-by-app-in-four-crates-scribe-core-store-and-tools) (amended at the end of ORB-27921 to the tree that migration produced) and [4_decisions.md](docs/design/0-scribe/4_decisions.md).
