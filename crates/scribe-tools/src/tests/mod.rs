//! Unit tests for the top-level modules, one file per source file (STD-02 R19).

#![expect(
    clippy::disallowed_methods,
    reason = "unit tests stage temporary files and synchronization channels directly"
)]

mod activity_output;
mod anchor;
mod claim;
mod control;
mod marker;
mod portrait;
mod project;
mod transcript;
mod trigger;
mod verbatim;
