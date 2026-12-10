---
type: architecture
summary: Component architecture for scribe-tools, covering host transcript discovery and parsing, markers, payloads, activity contracts, and module ordering.
created_date: 2026-12-09
updated_date: 2026-12-09
---

# `scribe-tools`

`scribe-tools` holds the stateless host, transcript, marker, window, payload, project, activity-shape, and text primitives shared by hooks and Orbit routines. For design intent, see [the architecture spec](../design/0-scribe/specs/architecture.md) and [the catchers spec](../design/0-scribe/specs/catchers.md).

## What it owns

- Host filesystem adapter (`fs.rs`, the crate's sole `std::fs` user) and host naming (`host.rs`).
- Provider transcript discovery, provenance-checked reading, parsing, and project attribution (`transcript/`).
- Pass window slicing (`window.rs`), `#scribe` markers and `/scribe` control lines (`markers.rs`, `markers/control.rs`), user-origin verification (`origin.rs`), hook payload decoding (`payload.rs`), and git-based project lookup (`project.rs`).
- Pure request/answer shapes and validation for Orbit activities: `group_close.rs`, `memory_refresh.rs`, `session_distill.rs` (`session_distill/check.rs`), `activity_output.rs`, and `voice.rs`.
- Text primitives (`text/`): tokens, normalization, verbatim matching, claims, and triggers.

Tools decide no product policy and never call `Store::write`; callers pass every resolved root, timestamp, and `Tx` as explicit arguments.

## Main modules

```
lib.rs                           crate root declarations and compatibility imports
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

### In-layer module order

The top-level modules of `scribe-tools` (14 modules) import only strictly earlier modules in this order (STD-02 R39):

```
activity_output < fs < host < origin < text < voice < markers < project < payload < transcript < window < group_close < memory_refresh < session_distill
```

## Dependencies

- **Internal:** `scribe-store` (for record contracts and capture position / repository reads).
- **Banned:** `clap`, `tracing-subscriber`, any terminal crate, `rusqlite`, `cw-sqlite`, `tempfile` (normal/build dependencies).
- **Guards:** `scribe-tools` never names `scribe_core`, never calls `Store::write`, never reads environment variables, never spawns subprocesses, never reads the clock or draws randomness, and is barred from `std::net` socket types via `clippy.toml`. `fs.rs` holds item-scoped `#[expect(clippy::disallowed_methods)]` attributes on its wrapped handle types and forwarded `std::fs` operations.
- **Test support:** Declares no feature of its own; its dev-dependency on `scribe-store` turns on `scribe-store`'s `test-support` feature.

## Entry points

- `crates/scribe-tools/src/lib.rs`: exports all 14 tool modules (`activity_output`, `fs`, `group_close`, `host`, `markers`, `memory_refresh`, `origin`, `payload`, `project`, `session_distill`, `text`, `transcript`, `voice`, `window`).
