//! Save what the user types in a recorded chat, without a model, as the hooks
//! run or by `session catch-up` (docs/design/worker/2_design.md §1). A hook
//! that fails or never runs loses nothing: the next read goes on from the same
//! place.

use std::path::Path;

#[cfg(not(unix))]
use crate::app::entry;
#[cfg(unix)]
use crate::app::entry::ClaudeGroupTurns;
use crate::app::tag::config_and_redactor;
use crate::runtime::audit::HookOutcome;
use crate::runtime::error::ReadError;
use crate::runtime::{Ctx, PortError, Unreadable};
#[cfg(unix)]
use crate::store::ClaudeSeen;
use crate::store::NewMessage;
use crate::{Provider, Redactor, SessionId, Store};

/// The version of what a hook keeps from a transcript. Raise it when the
/// parser or the typed-turn rule starts to keep messages it left out before:
/// every recorded chat is then read again from its beginning.
pub(super) const READER: u32 = 1;

/// The most transcript bytes a prompt waits for. A full read of an 80 MB chat
/// took 0.27 s on a busy Mac (ORB-40708), so this stays within 200 ms. A
/// longer rest is left to the hook at the turn's end.
pub(crate) const PROMPT_BYTES: u64 = 32 * 1024 * 1024;

/// The most transcript bytes the hook at a turn's end reads.
pub(crate) const STOP_BYTES: u64 = 256 * 1024 * 1024;

/// The code of a save that failed outside the store and is left to the next hook.
const SAVE_FAILED: &str = "message_save_failed";

/// The code of a save whose every attempt found the transcript or its saved
/// place changed.
pub(super) const TRANSCRIPT_CHANGED: &str = "transcript_changed";

/// The code of a save that refused the transcript.
const PROVENANCE_FAILED: &str = "provenance_failed";

/// What [`read_on`] did for one chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReadOutcome {
    /// Read to the requested limit (or the end when unlimited) and saved this
    /// many missing typed messages.
    Saved(usize),
    /// Every attempt found the transcript or its saved place changed before the
    /// write could commit.
    #[cfg(unix)]
    Changed,
}

/// What [`claude`] did: its audit outcome, and the reason when the save
/// refused the transcript. A hook that reports that refusal to the user
/// (Stop) needs the reason; the outcome alone is what the audit log records.
pub(crate) struct ClaudeSave {
    /// The save's audit outcome; none when it wrote nothing.
    pub outcome: Option<HookOutcome>,
    /// Why the transcript was refused, when it was.
    pub refusal: Option<String>,
}

/// Save the typed messages of the Claude transcript at `path` after the saved
/// place, reading at most `limit` bytes, when `session` is recorded. A save
/// that fails is one outcome with its code.
pub(crate) fn claude<E: PortError>(
    ctx: &Ctx<'_, E>,
    session: &SessionId,
    path: &Path,
    limit: u64,
) -> ClaudeSave {
    let (outcome, refusal) = match read_on(ctx, session, path, Some(limit)) {
        Ok(ReadOutcome::Saved(saved)) => settled::<E>(session, Ok(saved)),
        #[cfg(unix)]
        Ok(ReadOutcome::Changed) => (Some(outcome(session, Some(TRANSCRIPT_CHANGED))), None),
        Err(error) => settled(session, Err(error)),
    };
    ClaudeSave { outcome, refusal }
}

/// Save the ones of `typed`, a whole transcript's typed messages, that are
/// not stored yet, when `session` is recorded.
pub(crate) fn whole<E: PortError>(
    ctx: &Ctx<'_, E>,
    provider: Provider,
    session: &SessionId,
    typed: Vec<NewMessage>,
) -> Option<HookOutcome> {
    settled(session, save_missing(ctx, provider, session, typed)).0
}

/// Whether `outcome` is [`claude`] refusing the transcript, which a hook that
/// has already reported that refusal leaves out.
pub(crate) fn is_refusal(outcome: &HookOutcome) -> bool {
    outcome.error_code == Some(PROVENANCE_FAILED)
}

/// The audit outcome of a save. Its target is not `session:<id>`, which the
/// health check reads as a pass that became due.
fn outcome(session: &SessionId, error_code: Option<&'static str>) -> HookOutcome {
    HookOutcome {
        target: Some(format!("messages:{session}")),
        error_code,
    }
}

/// The audit outcome of a save that wrote or failed; none when it wrote
/// nothing. A refusal also gives its reason, for the hook that reports it.
fn settled<E: PortError>(
    session: &SessionId,
    saved: Result<usize, ReadError<E>>,
) -> (Option<HookOutcome>, Option<String>) {
    let (error_code, refusal) = match saved {
        Ok(0) => return (None, None),
        Ok(_) => (None, None),
        Err(ReadError::TranscriptRefused { reason, .. }) => {
            tracing::warn!(%session, %reason, "not saving typed messages");
            (Some(PROVENANCE_FAILED), Some(reason))
        }
        Err(error) => {
            let code = match &error {
                ReadError::Core(error) => error.code(),
                ReadError::Port(error) => error.code(),
                ReadError::Read { .. }
                | ReadError::TranscriptRefused { .. }
                | ReadError::TranscriptNotFound { .. }
                | ReadError::SegmentNotFound { .. }
                | ReadError::Usage(_) => SAVE_FAILED,
            };
            tracing::warn!(%session, code, "typed messages wait for the next hook");
            (Some(code), None)
        }
    };
    (Some(outcome(session, error_code)), refusal)
}

/// Save the typed messages after the saved place, reading at most `limit`
/// bytes: how many were missing, or [`ReadOutcome::Changed`] when every attempt
/// saw the transcript or its saved place move before the write committed.
#[cfg(unix)]
pub(super) fn read_on<E: PortError>(
    ctx: &Ctx<'_, E>,
    session: &SessionId,
    path: &Path,
    limit: Option<u64>,
) -> Result<ReadOutcome, ReadError<E>> {
    use crate::runtime::{ClaudeRead, Touched};

    // A concurrent hook may commit between the read and the write. Read again
    // from its place without holding a lock over the file.
    for _ in 0..3 {
        if !recorded(ctx.store, Provider::ClaudeCode, session)? {
            return Ok(ReadOutcome::Saved(0));
        }
        let before = ctx.store.read().messages().place(session, READER)?;
        let window = match ctx.transcripts.claude_window(
            Provider::ClaudeCode,
            path,
            session,
            before.as_ref(),
            limit,
            Touched::ReadAgain,
        ) {
            Ok(None | Some(ClaudeRead::Window(None))) => return Ok(ReadOutcome::Saved(0)),
            Ok(Some(ClaudeRead::Retry)) => continue,
            Ok(Some(ClaudeRead::Window(Some(window)))) => window,
            Err(error) => return Err(unreadable(session, path, error)),
        };
        let batch = ClaudeGroupTurns::parse(&window.bytes, session);
        let redactor = if batch.has_user_messages() {
            config_and_redactor(ctx, ReadError::Port)?.1
        } else {
            Redactor::default()
        };
        let saved = ctx.store.write(|tx| {
            if !recorded(ctx.store, Provider::ClaudeCode, session)? {
                return Ok(Some(0));
            }
            let messages = tx.messages();
            if messages.place(session, READER)? != before {
                return Ok(None);
            }
            let resolved = messages.with_seen(session, |seen| {
                batch.resolve(|id| {
                    if window.resumed {
                        seen(id)
                    } else {
                        Ok(ClaudeSeen::default())
                    }
                })
            })?;
            let settled = messages.settled_ids(session)?;
            let missing = missing(resolved.turns, &settled);
            let saved = messages.put(&missing, &redactor)?;
            messages.keep_place(
                session,
                READER,
                window.resumed,
                &window.position,
                &resolved.seen,
            )?;
            Ok::<_, crate::Error>(Some(saved))
        })?;
        if let Some(saved) = saved {
            return Ok(ReadOutcome::Saved(saved));
        }
    }
    tracing::debug!(%session, "the transcript or its saved place changed during every attempt");
    Ok(ReadOutcome::Changed)
}

#[cfg(not(unix))]
pub(super) fn read_on<E: PortError>(
    ctx: &Ctx<'_, E>,
    session: &SessionId,
    path: &Path,
    _limit: Option<u64>,
) -> Result<ReadOutcome, ReadError<E>> {
    if !recorded(ctx.store, Provider::ClaudeCode, session)? {
        return Ok(ReadOutcome::Saved(0));
    }
    match ctx
        .transcripts
        .read_checked(Provider::ClaudeCode, path, session)
    {
        Ok(None) => Ok(ReadOutcome::Saved(0)),
        Ok(Some(bytes)) => save_missing(
            ctx,
            Provider::ClaudeCode,
            session,
            entry::claude_group_turns(&bytes, session),
        )
        .map(ReadOutcome::Saved),
        Err(error) => Err(unreadable(session, path, error)),
    }
}

fn unreadable<E>(session: &SessionId, path: &Path, error: Unreadable) -> ReadError<E> {
    match error {
        Unreadable::Refused(reason) => ReadError::TranscriptRefused {
            id: session.clone(),
            reason,
        },
        Unreadable::Io(source) => ReadError::Read {
            what: path.display().to_string(),
            source,
        },
    }
}

fn save_missing<E: PortError>(
    ctx: &Ctx<'_, E>,
    provider: Provider,
    session: &SessionId,
    typed: Vec<NewMessage>,
) -> Result<usize, ReadError<E>> {
    if typed.is_empty() || !recorded(ctx.store, provider, session)? {
        return Ok(0);
    }
    let waiting = missing(typed, &ctx.store.read().messages().settled_ids(session)?);
    if waiting.is_empty() {
        return Ok(0);
    }
    let (_, redactor) = config_and_redactor(ctx, ReadError::Port)?;
    Ok(ctx.store.write(|tx| {
        if !recorded(ctx.store, provider, session)? {
            return Ok(0);
        }
        let messages = tx.messages();
        let settled = messages.settled_ids(session)?;
        messages.put(&missing(waiting, &settled), &redactor)
    })?)
}

/// The messages to write: a stored one is never written again, and a
/// forgotten one never returns.
fn missing(
    turns: Vec<NewMessage>,
    settled: &std::collections::BTreeSet<String>,
) -> Vec<NewMessage> {
    turns
        .into_iter()
        .filter(|turn| !settled.contains(&turn.message))
        .collect()
}

/// Whether the user has `session` switched on, as `provider`'s chat.
pub(crate) fn recorded(
    store: &Store,
    provider: Provider,
    session: &SessionId,
) -> crate::Result<bool> {
    Ok(store
        .read()
        .sessions()
        .control()?
        .get(session)
        .is_some_and(|control| control.on && control.provider == provider))
}
