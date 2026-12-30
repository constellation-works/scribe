---
type: architecture
summary: Component architecture for scribe-tools, covering host transcript discovery and parsing, markers, payloads, activity contracts, and module ordering.
reader: a contributor adding or changing a transcript, marker, payload, activity, or text utility
question: what does scribe-tools own, how are its modules ordered, and what rules keep it stateless?
created_date: 2026-12-09
updated_date: 2026-12-30
last_validated: 2026-12-28
---

# `scribe-tools`

`scribe-tools` holds the stateless host-file, transcript, marker, window, payload, project, Orbit activity-shape, and text utilities shared by hooks and routines, ordered strictly across 13 modules and depending only on `scribe-store`.

## What it owns

A **tool** here is a pure or host helper that decides no product policy and never writes the store; filesystem helpers handle both read-only opens and staged host-file updates outside the store. Callers pass resolved roots, timestamps, and capture positions as explicit arguments. Staged host-file writes also use the process ID to choose a temporary name.

- **Host filesystem and naming (`fs.rs`, `host.rs`):** `fs.rs` is the crate's sole production `std::fs` user, handling read-only host opens (beneath a root or without following links) and staged host-file writes, replacements, and removals (`write_file`, `replace_file`, `remove_file`); `host.rs` provides only the host's node name (`host::name`).
- **Provider transcripts (`transcript/`):** Discovery, provenance-checked reading, provider parsing, and project attribution.
- **Turn and hook parsing (`window.rs`, `marker.rs`, `marker/control.rs`, `origin.rs`, `payload.rs`, `project.rs`):** Pass window slicing, `#scribe` markers and `/scribe` control lines, user-origin checks, hook payload decoding, and git-based project lookup.
- **Orbit activity shapes (`memory_refresh.rs`, `session_distill.rs`, `session_distill/check.rs`, `activity_output.rs`, `voice.rs`):** Pure request/answer contracts and validation for Orbit agent activities.
- **Text primitives (`text/`):** Tokens, normalization, verbatim matching, claims, triggers, Markdown code fences (`Fence`), and POSIX shell-word quoting (`shell_word`, and `replay_word` and `printf_word` for a printed command that must survive output escaping).
  `folded_words` lowercases before splitting on non-alphanumeric characters. `has_token_phrase` compares literal space-delimited phrase parts with consecutive prepared tokens. `has_phrase` composes the two.

## Main modules

```text
lib.rs                           crate root declarations and compatibility imports
fs.rs                            the crate's only file access
activity_output.rs               the model's answer inside an Orbit agent activity's step output
host.rs                          the host's node name (host::name)
transcript/                      discovery, provenance-checked reads, provider parsing and project attribution
window.rs                        a pass's window over a transcript, and its limits
marker.rs, marker/control.rs     `#scribe` markers, settling lines, `/scribe` control lines
origin.rs                        whether a prompt was typed by the user
payload.rs                       hook payloads -> typed events
project.rs                       a working directory's project, from git's own files
memory_refresh.rs                pure memory-refresh request, answer, basis and apply shapes
session_distill.rs               shared inputs, output contracts and prompting rules for session distillation
session_distill/                 the distillation checks (check.rs, check/repair.rs)
voice.rs                         the user noun and configurable instruction text for model requests
text/                            tokens, normalization, whole-word phrase matching, verbatim comparison, claims, triggers, shell-word quoting
```

### In-layer module order

The 13 top-level modules import only strictly earlier modules in this declared order so utilities stay acyclic (STD-02 R39):

```text
activity_output < fs < host < origin < text < voice < marker < project < payload < transcript < window < memory_refresh < session_distill
```

## Dependencies

- **Internal:** `scribe-store` (for record contracts, `ClaudeCapturePosition`, and `digest` helpers).
- **Banned:** `clap`, `tracing-subscriber`, terminal crates, `rusqlite`, `cw-sqlite`, and `tempfile` in normal and build dependencies.

### Guards

| Rule | How it is enforced | Why |
|---|---|---|
| No `scribe_core` import | `scripts/check-dependency-direction.sh` | The core calls tools; tools never call back up. |
| No `Store::write` calls | `scripts/check-dependency-direction.sh` | Tools never mutate persisted state. |
| No clock or randomness | `scripts/check-dependency-direction.sh` | Callers pass timestamps and random seeds explicitly so tools stay deterministic. |
| No env reads, subprocesses, or sockets | `clippy.toml` (`std::env`, `std::process`, `std::net`) | Keeps host configuration and process lifecycles in `scribe-core`. |
| Single file-access adapter | `fs.rs` holds item-scoped `#[expect(clippy::disallowed_types)]` and `#[expect(clippy::disallowed_methods)]` on wrapped handles, open/stat helpers, and write/staging helpers (`replace_file`, `write_file`, `remove_file`, `stage_and_rename`). | Centralizes host-file opens (no-follow and ownership checks where bounded) and staged updates outside the store. |
| No stdout/stderr prints | `lib.rs` denies `clippy::print_stdout` and `clippy::print_stderr`. | Keeps output in `scribe`. |

### Test support

The `test-support` feature gates prompt text and prompt builders that only tests read: `SessionWindowInput::prompt` and its prompt-only helpers, `SessionHeaderRequest::prompt`, `SESSION_INSTRUCTIONS`, `SEGMENT_TARGET`, `SESSION_HEADER_INSTRUCTIONS`, and `Voice::instructions`. Production builds still serialize `SessionWindowInput` and `SessionHeaderRequest` and supply the model prompt via Orbit activity YAML or `scribe-core`'s `crates/scribe-core/src/app/work/prompt.rs` (which embeds the session, header, and profile prompt text). The feature enables no extra dependencies. This crate's dev-dependency on `scribe-store` still enables that crate's `test-support`, and `scribe-core`'s `test-support` forwards this feature.

The schema constants (`SESSION_SCHEMA`, `SESSION_HEADER_SCHEMA`) and `session_schema_with_memory` are not gated. The function combines `SESSION_SCHEMA` with the private `MEMORY_PROPERTY`; `scribe-core`'s work app sends the result and `SESSION_HEADER_SCHEMA` in production (`crates/scribe-core/src/app/work/run.rs`).

## Entry points

- `crates/scribe-tools/src/lib.rs`: exports all 13 tool modules (`activity_output`, `fs`, `host`, `marker`, `memory_refresh`, `origin`, `payload`, `project`, `session_distill`, `text`, `transcript`, `voice`, `window`).

For design intent, see [the architecture spec](../design/0-scribe/specs/architecture.md) and [the catchers spec](../design/0-scribe/specs/catchers.md).
