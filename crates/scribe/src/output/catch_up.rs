//! Payload and rendering for `scribe session catch-up`.

use cw_cli::Mode;
use scribe_core::app::session::CaughtUp;
use serde::Serialize;
use std::fmt::Write as _;
use std::io::Write;
use time::OffsetDateTime;

use super::common::console::Sink;
use super::common::detail::emit_detail;
use super::common::table::Result;
use crate::error::CliError;

/// A chat that missed messages.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct SavedPayload {
    session: String,
    /// How many messages were saved.
    messages: usize,
}

/// A chat that could not be read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct FailedPayload {
    session: String,
    error_code: &'static str,
}

/// `scribe session catch-up`. Field names are a contract.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct CatchUpPayload {
    /// Recorded Claude Code chats read to their end.
    chats: usize,
    /// Those that missed messages.
    saved: Vec<SavedPayload>,
    /// Recorded chats with no transcript on this host.
    no_transcript: usize,
    /// Those that could not be read.
    failed: Vec<FailedPayload>,
}

impl CatchUpPayload {
    /// The payload of `done`.
    pub(crate) fn new(done: &CaughtUp) -> Self {
        Self {
            chats: done.chats,
            saved: done
                .saved
                .iter()
                .map(|(session, messages)| SavedPayload {
                    session: session.to_string(),
                    messages: *messages,
                })
                .collect(),
            no_transcript: done.no_transcript,
            failed: done
                .failed
                .iter()
                .map(|chat| FailedPayload {
                    session: chat.session.to_string(),
                    error_code: chat.code,
                })
                .collect(),
        }
    }

    /// The run's error when a chat could not be read.
    pub(crate) fn failure(&self) -> Option<CliError> {
        let failed: Vec<_> = self
            .failed
            .iter()
            .map(|chat| format!("{} {}", chat.session, chat.error_code))
            .collect();
        (!failed.is_empty()).then(|| {
            CliError::CatchUpFailed(format!(
                "{} chat(s) could not be read: {}; run 'scribe session catch-up' again to retry",
                failed.len(),
                failed.join(", ")
            ))
        })
    }
}

/// Render `scribe session catch-up`.
pub(crate) fn emit<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    now: OffsetDateTime,
    done: &CatchUpPayload,
) -> Result {
    emit_detail(sink, now, done, |out, mode| {
        if mode == Mode::Json {
            return Ok(());
        }
        let messages: usize = done.saved.iter().map(|chat| chat.messages).sum();
        writeln!(out, "chats read:     {}", done.chats)?;
        writeln!(out, "messages saved: {messages}")?;
        writeln!(out, "no transcript:  {}", done.no_transcript)?;
        for chat in &done.saved {
            writeln!(out, "saved:          {} · {}", chat.session, chat.messages)?;
        }
        for chat in &done.failed {
            writeln!(
                out,
                "failed:         {} · {}",
                chat.session, chat.error_code
            )?;
        }
        Ok(())
    })
}
