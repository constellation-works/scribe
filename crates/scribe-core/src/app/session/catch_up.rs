//! `scribe session catch-up`: save the typed messages of every recorded Claude
//! chat to the end of its transcript, and which chats need it
//! (docs/design/worker/2_design.md §1).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use time::{Duration, OffsetDateTime};

use super::typed;
use crate::runtime::error::ReadError;
use crate::runtime::{Ctx, PortError};
use crate::{Provider, SessionId};

/// A chat whose transcript was written within this time is still in use: its
/// own hooks finish it.
#[cfg(unix)]
const IN_USE: Duration = Duration::hours(1);

/// The most transcript bytes `scribe status` reads at once, except that a
/// record longer than this is read whole to its end. A chat with no saved place
/// counts as unfinished after one such read, so status stays quick when many
/// chats were never read, as after an upgrade.
#[cfg(unix)]
const STATUS_BYTES: u64 = 256 * 1024;

/// A chat `catch-up` could not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotCaughtUp {
    /// The chat.
    pub session: SessionId,
    /// The failure's stable code.
    pub code: &'static str,
}

/// What `session catch-up` did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaughtUp {
    /// The recorded Claude chats read to their end.
    pub chats: usize,
    /// The ones that missed messages, with how many were saved.
    pub saved: Vec<(SessionId, usize)>,
    /// Recorded Claude chats with no transcript on this host.
    pub no_transcript: usize,
    /// The ones that failed; the others were still read.
    pub failed: Vec<NotCaughtUp>,
}

/// Run `session catch-up`.
///
/// # Errors
///
/// A store read error, or when the transcripts cannot be listed. A chat that
/// fails is reported in [`CaughtUp::failed`].
pub(super) fn run<E: PortError>(ctx: &Ctx<'_, E>) -> Result<CaughtUp, ReadError<E>> {
    ctx.store.preflight()?;
    let recorded = recorded(&ctx.store.read_snapshot())?;
    let files = transcripts(ctx).map_err(ReadError::Port)?;
    let mut done = CaughtUp::default();
    for session in recorded {
        let Some(path) = files.get(&session) else {
            done.no_transcript += 1;
            continue;
        };
        match typed::read_on(ctx, &session, path, None) {
            Ok(typed::ReadOutcome::Saved(saved)) => {
                done.chats += 1;
                if saved > 0 {
                    done.saved.push((session, saved));
                }
            }
            #[cfg(unix)]
            Ok(typed::ReadOutcome::Changed) => {
                let code = typed::TRANSCRIPT_CHANGED;
                tracing::warn!(%session, code, "the chat was not caught up");
                done.failed.push(NotCaughtUp { session, code });
            }
            Err(error) => {
                let code = code(&error);
                tracing::warn!(%session, code, "the chat was not caught up");
                done.failed.push(NotCaughtUp { session, code });
            }
        }
    }
    Ok(done)
}

fn code<E: PortError>(error: &ReadError<E>) -> &'static str {
    match error {
        ReadError::Core(error) => error.code(),
        ReadError::Port(error) => error.code(),
        ReadError::TranscriptRefused { .. } => "provenance_failed",
        ReadError::Usage(_)
        | ReadError::Read { .. }
        | ReadError::SegmentNotFound { .. }
        | ReadError::TranscriptNotFound { .. } => "io_error",
    }
}

/// How many recorded chats are no longer in use and were never read, or have
/// a typed message that is not saved: after their saved place, or anywhere
/// when the transcript no longer fits that place. Reads only. A transcript
/// that cannot be read counts as finished here, and `session catch-up` says
/// why.
#[cfg(unix)]
pub(super) fn unfinished<E: PortError>(
    ctx: &Ctx<'_, E>,
    store: &scribe_store::Snapshot<'_>,
) -> crate::Result<usize> {
    let recorded = recorded(store)?;
    if recorded.is_empty() {
        return Ok(0);
    }
    let files = transcripts(ctx).unwrap_or_default();
    let now = ctx.clock.now();
    let mut count = 0;
    for session in recorded {
        let Some(path) = files.get(&session) else {
            continue;
        };
        let in_use = ctx
            .transcripts
            .modified(path)
            .is_some_and(|at| now - OffsetDateTime::from(at) < IN_USE);
        if !in_use && is_unfinished(ctx, store, &session, path)? {
            count += 1;
        }
    }
    Ok(count)
}

#[cfg(not(unix))]
pub(super) fn unfinished<E: PortError>(
    _: &Ctx<'_, E>,
    _: &scribe_store::Snapshot<'_>,
) -> crate::Result<usize> {
    Ok(0)
}

/// Whether `session` was never read, or has a typed message that is not saved:
/// after its saved place, or anywhere when the transcript no longer fits that
/// place. A changed file time alone is taken as read: the Claude app changes
/// the times of old chats, and `session catch-up` still reads such a chat
/// again. Each read takes at most [`STATUS_BYTES`], except that a record
/// longer than that is read whole to its end.
#[cfg(unix)]
fn is_unfinished<E: PortError>(
    ctx: &Ctx<'_, E>,
    store: &scribe_store::Snapshot<'_>,
    session: &SessionId,
    path: &Path,
) -> crate::Result<bool> {
    use crate::app::entry::ClaudeGroupTurns;
    use crate::runtime::{ClaudeRead, Touched};
    use crate::store::ClaudeSeen;

    let mut place = store.messages().place(session, typed::READER)?;
    // Only a chat read before may start again from the beginning, and only
    // with its first read: later, the file changed under this walk.
    let mut may_restart = place.is_some();
    // Stored `message_seen` applies only while this walk resumes from the
    // saved place; once the first read restarts from byte 0, the file was
    // replaced or shortened and only what this walk sees counts.
    let mut use_stored_seen = place.is_some();
    let settled = store.messages().settled_ids(session)?;
    // The ids met in earlier reads of this walk, so a record written again is
    // no new turn.
    let mut seen = BTreeMap::new();
    loop {
        let Ok(Some(ClaudeRead::Window(Some(rest)))) = ctx.transcripts.claude_window(
            Provider::ClaudeCode,
            path,
            session,
            place.as_ref(),
            Some(STATUS_BYTES),
            Touched::TakeAsRead,
        ) else {
            return Ok(false);
        };
        if !std::mem::take(&mut may_restart) && !rest.resumed {
            return Ok(true);
        }
        if !rest.resumed {
            use_stored_seen = false;
        }
        let batch = ClaudeGroupTurns::parse(&rest.bytes, session);
        let read = if use_stored_seen {
            store.messages().with_seen(session, |stored| {
                batch.resolve(|id| {
                    if let Some(earlier) = seen.get(id) {
                        Ok(*earlier)
                    } else {
                        stored(id)
                    }
                })
            })?
        } else {
            batch.resolve(|id| {
                Ok::<_, crate::Error>(seen.get(id).copied().unwrap_or_else(ClaudeSeen::default))
            })?
        };
        if read
            .turns
            .iter()
            .any(|turn| !settled.contains(&turn.message))
        {
            return Ok(true);
        }
        seen.extend(read.seen);
        place = Some(rest.position);
    }
}

/// The recorded Claude chats, without the forgotten ones.
fn recorded(store: &scribe_store::Snapshot<'_>) -> crate::Result<Vec<SessionId>> {
    let loaded = store.sessions().loaded()?;
    Ok(loaded
        .control
        .sessions
        .iter()
        .filter(|(id, switch)| {
            switch.on
                && switch.provider == Provider::ClaudeCode
                && !loaded.forgotten.contains_key(*id)
        })
        .map(|(id, _)| id.clone())
        .collect())
}

fn transcripts<E: PortError>(ctx: &Ctx<'_, E>) -> Result<BTreeMap<SessionId, PathBuf>, E> {
    Ok(ctx
        .transcripts
        .listed(Provider::ClaudeCode)?
        .files
        .into_iter()
        .collect())
}
