//! scribe's tools: functions of host files, bytes and text that decide
//! nothing about a record (docs/design/0-scribe/specs/architecture.md).
//!
//! - [`transcript`]: provider transcripts on this host, found under the
//!   transcript roots and read under the provenance checks;
//! - [`project`]: the project a working directory belongs to, from git's own
//!   files;
//! - [`host`]: this host's name;
//! - [`marker`]: the `#scribe` markers and settling lines of a typed turn,
//!   and the `/scribe` control line ([`marker::control`]);
//! - [`origin`]: the origin guard, whether a turn was plainly typed;
//! - [`window`]: the messages a session pass reads and the window it sends;
//! - [`portrait`]: the portrait's sample, checks and file, pure;
//! - [`activity_output`]: the model's answer inside an Orbit agent activity's
//!   step output;
//! - [`anchor`]: fixed-rule passage spans and explicitly named structural manifests;
//! - [`fs`]: the crate's file-system access, the only module naming
//!   `std::fs`.
//!
//! The crate names no `scribe_core`, never calls `Store::write`, and reads
//! no environment variable and spawns no process: the caller passes the
//! resolved roots (`clippy.toml` and `scripts/check-dependency-direction.sh`).

// Library code never prints; diagnostics go through `tracing` (STD-02 R15).
#![deny(clippy::print_stderr, clippy::print_stdout)]
// Unit tests use unwrap/expect for fixture setup; production call sites remain linted.
#![cfg_attr(test, allow(clippy::expect_used, clippy::unwrap_used))]

pub mod activity_output;
pub mod anchor;
pub mod fs;
pub mod group_close;
pub mod host;
pub mod marker;
pub mod memory_refresh;
pub mod origin;
pub mod payload;
pub mod portrait;
pub mod project;
pub mod session_distill;
#[cfg(test)]
mod tests;
pub mod text;
pub mod transcript;
pub mod voice;
pub mod window;

use scribe_store::entry::{self, Speaker};
use scribe_store::record;
use scribe_store::session::{self, SessionId};

// The domain's modules and names at the paths the transcript parser,
// `codex`, `markers` and `control` name them by, and the control parser and
// Codex rollout at the root paths they had in the domain.
use marker::control;
use transcript::codex;
