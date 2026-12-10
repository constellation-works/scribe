---
type: architecture
summary: Slim architecture overview holding scribe's layering rules, component dependency table, cross-crate guard rules, and links to per-component pages.
created_date: 2026-11-02
updated_date: 2026-12-09
---

# Architecture

Scribe is a CLI over one store. Every command and hook parses its input,
calls one `exec` in `scribe-core`, and renders what comes back. Everything
about one subject (`group`, `entry`, `session`) is in one app folder in the
core and one repository per record in the store.

This file is the slim overview required by STD-09 §R21; end-to-end data flow
and per-component module maps live in [`docs/architecture/`](docs/architecture/README.md).
Its design source is [the architecture spec](docs/design/0-scribe/specs/architecture.md)
([decision](docs/design/0-scribe/4_decisions.md#scribe-is-laid-out-by-app-in-four-crates-scribe-core-store-and-tools)),
amended at the end of ORB-27921 to the tree that migration produced.
[`scripts/check-dependency-direction.sh`](scripts/check-dependency-direction.sh)
enforces crate and module edges ([STD-02](docs/standards/STD-02-architecture-and-errors/STD-02.md)
R1–R6, R39), and [`scripts/check-architecture-map.sh`](scripts/check-architecture-map.sh)
verifies this map and `docs/architecture/` against `cargo metadata` and the
source tree (STD-02 R43). A new crate, edge, app or guard updates this file,
the affected `docs/architecture/` page, the spec, and those scripts in the same
commit. Other decisions are in [4_decisions.md](docs/design/0-scribe/4_decisions.md).

## Layering rules

```
scribe  ->  scribe-core  ->  scribe-store
                 |                ^
                 +-> scribe-tools-+
```

- `scribe` (binary) handles CLI argument parsing, help, and rendering through `scribe-core` only; it never opens the store, reads environment variables directly, or names `scribe_store`, `scribe_tools`, or `scribe_core::runtime`.
- `scribe-core` owns subject apps (`apps/<app>/`), shared runtime ports (`runtime/`), host composition (`composition.rs`), and config (`config.rs`). Apps call lower apps only through `mod.rs` in their declared order; `runtime` never imports `composition` outside its tests.
- `scribe-store` is the sole owner of the data root and `scribe.db`, layered internally as `contracts < error < digest, redact < driver < codec < repository < legacy < store`.
- `scribe-tools` holds stateless host, transcript, marker, window, payload, project, activity-shape, and text utilities; it never names `scribe_core`, calls `Store::write`, reads env/clock/randomness, or spawns processes.

## Crates

| Crate | Owns | Internal dependencies | Banned | Page |
|---|---|---|---|---|
| `scribe` | CLI arguments, grouped root help, command-to-app mapping, rendering (`cw-cli`), exit codes, and post-output audit settlement. | `scribe-core` | `rusqlite`, `cw-sqlite`, `scribe-store`, `scribe-tools` | [docs/architecture/scribe.md](docs/architecture/scribe.md) |
| `scribe-core` | Subject apps (`apps/<app>/`), `runtime/` ports, host `composition`, `config`, and `cw-supervise` child runs in `apps/update/child.rs`. | `scribe-store`, `scribe-tools` | `clap`, `tracing-subscriber`, terminal crates, `rusqlite`, `cw-sqlite`, `rustix`, `tempfile` | [docs/architecture/scribe-core.md](docs/architecture/scribe-core.md) |
| `scribe-store` | Data root, `scribe.db` (`cw-sqlite`), `cw-fs` file layer, one repository per record, `contracts/`, `codec/`, and `legacy/`. | — | `clap`, `tracing-subscriber`, terminal crates, direct `rusqlite` | [docs/architecture/scribe-store.md](docs/architecture/scribe-store.md) |
| `scribe-tools` | Stateless transcript discovery/parsing, pass windows, `#scribe` markers, hook payloads, project lookup, activity shapes, and text primitives. | `scribe-store` | `clap`, `tracing-subscriber`, terminal crates, `rusqlite`, `cw-sqlite`, `tempfile` | [docs/architecture/scribe-tools.md](docs/architecture/scribe-tools.md) |

The banned crates are normal and build dependencies across all targets (`[dependencies]`, `[build-dependencies]`, `[target.<cfg>.dependencies]`, `[target.<cfg>.build-dependencies]`). Dev-dependencies are exempt: `scribe-core` and `scribe` tests stage database states with `rusqlite` and use `tempfile`, and `scribe` renderer tests check display widths with `unicode-width`.

## Guards

- **Clippy disallowed paths (`clippy.toml`):** Lists `std::fs` I/O types and functions, `std::env` reads and directory discovery, `cw_app::env::Env::capture`, `std::process::Command::{output,status,spawn}`, `cw_supervise::run::Run::run`, `std::process::exit`, `std::sync::mpsc::channel`, `std::net::{TcpStream, TcpListener, UdpSocket}`, `rusqlite::Connection::open*`, `std::io::{stdout,stderr}`, and `IsTerminal::is_terminal`; `Cargo.toml` sets `disallowed_methods` and `disallowed_types` to deny across the workspace. Narrowly scoped `#[expect]` attributes for `clippy::disallowed_methods` and `clippy::disallowed_types`, each with a reason, sit on specific production boundary items only (`scribe-store/src/driver/files.rs`, `scribe-tools/src/fs.rs`, `scribe-core/src/composition.rs`, `scribe-core/src/apps/update/child.rs`, `scribe/src/output/common/console.rs`), never module-wide. Test code is the exception: test modules and `scribe-store`'s test-support `testing.rs` carry module-wide `#![expect]`s.
- **Parameter count and independent lints:** `clippy.toml` caps parameters at seven including the receiver (STD-02 R51); `Cargo.toml` denies `clippy::exit` and `clippy::dbg_macro`; `crates/scribe/src/main.rs` denies `clippy::print_stdout` and `clippy::print_stderr`.
- **Dependency direction and terminal guards:** `scripts/check-dependency-direction.sh` enforces crate allowlists/banlists, acyclic module graphs, and strict in-layer module orders across every crate and layer (`commands/`, `output/`, `apps/`, `store/`, `contracts/`, `repository/`, `scribe-tools`). `scripts/check-terminal-guard.sh` confines `std::io::{stdout,stderr}` re-exports and terminal/probe calls to `output/` and terminal/log env names to `composition.rs`. `scripts/tests/check-gates.sh` verifies that boundary leaks fail.
- **Architecture map (`scripts/check-architecture-map.sh`):** Ensures every workspace crate has a page in `docs/architecture/` linked here and in `docs/architecture/README.md`, every top-level module is documented, every path span resolves, and every crate root and top-level module opens with `//!`.
- **History and upgrade boundary:** A persisted timestamp never defaults to the current time (STD-02 R16), and retired paths (`scribe-domain`, the flat cases directory, and the retired core module names) remain absent (STD-02 R17). The STD-02 R44 upgrade boundary across `legacy/` and `store/` is documented in [docs/architecture/scribe-store.md](docs/architecture/scribe-store.md#upgrade-boundary).
