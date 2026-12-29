#![expect(
    clippy::disallowed_methods,
    reason = "session unit tests stage temporary transcript fixtures on disk"
)]

mod activity;
mod catalog;
mod control;
mod message;
mod pass;
mod pass_bytes;
mod session;
mod summaries_gate;
mod timer;
mod voice;
mod writer;
