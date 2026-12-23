//! Deterministic checks for transcript provenance and bounded reads.

#![expect(
    clippy::disallowed_types,
    reason = "transcript unit tests open temporary files directly to count read syscalls"
)]

mod antigravity;
mod claude;
mod codex;
mod listing;
mod tail;
mod timestamp;
