//! Capture a group member's typed turns from host-checked transcript data
//! (ORB-27707 step 3b): the Claude transcript's new records at a prompt or a
//! Stop, a Codex rollout's typed turns, and a past session's turns when it
//! joins.

use std::path::Path;

use super::HookError;
use super::verb::{GroupVerbs, LostTurn};
use crate::app::entry;
use crate::app::tag::config_and_redactor;
use crate::codex::TypedTurn;
use crate::runtime::audit::HookOutcome;
use crate::runtime::{Ctx, PortError, Unreadable};
use crate::store::NewMessage;
use crate::{Provider, SessionId, transcript};

/// Capture `session`'s new Claude transcript records at `path`, when it is
/// an open group member; one outcome when turns were stored.
///
/// # Errors
///
/// [`HookError`]: a store error, an unreadable transcript, or the redactor.
#[cfg(unix)]
pub fn claude<E: PortError>(
    ctx: &Ctx<'_, E>,
    provider: Provider,
    session: &SessionId,
    path: &Path,
) -> Result<Option<HookOutcome>, HookError<E>> {
    use crate::Redactor;
    use crate::app::entry::ClaudeGroupTurns;
    use crate::runtime::{ClaudeRead, Touched};

    // A concurrent prompt or Stop may commit between the read and write.
    // Retry from its newer snapshot without holding a lock over file I/O.
    for _ in 0..3 {
        let Some(before) = ctx.store.claude_group_capture(session)? else {
            return Ok(None);
        };
        let read = checked(
            ctx.transcripts.claude_window(
                provider,
                path,
                session,
                before.progress(),
                None,
                Touched::ReadAgain,
            ),
            path,
            session,
        )?;
        let window = match read {
            None | Some(ClaudeRead::Window(None)) => return Ok(None),
            Some(ClaudeRead::Retry) => continue,
            Some(ClaudeRead::Window(Some(window))) => window,
        };
        let batch = ClaudeGroupTurns::parse(&window.bytes, session);
        let redactor = if batch.has_user_messages() {
            config_and_redactor(ctx, HookError::Port)?.1
        } else {
            Redactor::default()
        };
        if let Some(inserted) = ctx.store.capture_claude_group_turns(
            &before,
            window.resumed,
            &window.position,
            batch,
            &redactor,
        )? {
            return Ok(captured(session, inserted));
        }
    }
    tracing::debug!(%session, "transcript or group capture progress changed during every attempt");
    Ok(None)
}

/// Capture `session`'s Claude transcript at `path`, when it is an open
/// group member; one outcome when turns were stored.
///
/// # Errors
///
/// [`HookError`]: a store error, an unreadable transcript, or the redactor.
#[cfg(not(unix))]
pub fn claude<E: PortError>(
    ctx: &Ctx<'_, E>,
    provider: Provider,
    session: &SessionId,
    path: &Path,
) -> Result<Option<HookOutcome>, HookError<E>> {
    if !ctx.store.captures_group_turns(session)? {
        return Ok(None);
    }
    let Some(bytes) = checked(
        ctx.transcripts.read_checked(provider, path, session),
        path,
        session,
    )?
    else {
        return Ok(None);
    };
    save(ctx, session, &entry::claude_group_turns(&bytes, session))
}

fn checked<T, E>(
    result: Result<Option<T>, Unreadable>,
    path: &Path,
    session: &SessionId,
) -> Result<Option<T>, HookError<E>> {
    match result {
        Ok(found) => Ok(found),
        Err(Unreadable::Refused(reason)) => {
            tracing::warn!(%session, %reason, "group turn capture refused the transcript");
            Ok(None)
        }
        Err(Unreadable::Io(source)) => Err(HookError::Read {
            what: path.display().to_string(),
            source,
        }),
    }
}

/// Capture `session`'s typed Codex `turns`, when it is an open group
/// member; one outcome when turns were stored.
///
/// # Errors
///
/// [`HookError`]: a store error or the redactor.
pub fn codex<E: PortError>(
    ctx: &Ctx<'_, E>,
    session: &SessionId,
    turns: &[TypedTurn],
) -> Result<Option<HookOutcome>, HookError<E>> {
    if !ctx.store.captures_group_turns(session)? {
        return Ok(None);
    }
    let (kept, excluded) = split_group_messages(session, turns.iter().map(|turn| &turn.message));
    save(ctx, session, &kept, &excluded)
}

/// Capture `session`'s typed `messages` (an Antigravity log's user turns),
/// when it is an open group member; one outcome when turns were stored.
///
/// # Errors
///
/// [`HookError`]: a store error or the redactor.
pub fn messages<E: PortError>(
    ctx: &Ctx<'_, E>,
    _provider: Provider,
    session: &SessionId,
    messages: &[transcript::Message],
    lost: &[LostTurn],
) -> Result<Option<HookOutcome>, HookError<E>> {
    if !ctx.store.captures_group_turns(session)? {
        return Ok(None);
    }
    // A lost turn's place is counted in the log's typed turns; capture
    // counts in the ones it keeps. Verified turns excluded as controls also
    // keep a position marker (without storing their text) so an existing
    // cursor pointing at a previously saved control resumes at the next
    // ordinary turn.
    let (kept, mut excluded) = split_group_messages(session, messages.iter());
    let mut all_lost: Vec<LostTurn> = lost
        .iter()
        .map(|turn| LostTurn {
            message: turn.message.clone(),
            before: group_messages(session, messages.iter().take(turn.before)).len(),
        })
        .collect();
    all_lost.append(&mut excluded);
    save(ctx, session, &kept, &all_lost)
}

/// The messages to keep from a Codex rollout's typed `turns`.
pub fn codex_messages(session: &SessionId, turns: &[TypedTurn]) -> Vec<NewMessage> {
    group_messages(session, turns.iter().map(|turn| &turn.message))
}

/// The messages to keep from typed `messages`, control lines left out.
pub fn group_messages<'a>(
    session: &SessionId,
    messages: impl Iterator<Item = &'a transcript::Message>,
) -> Vec<NewMessage> {
    split_group_messages(session, messages).0
}

fn split_group_messages<'a>(
    session: &SessionId,
    messages: impl Iterator<Item = &'a transcript::Message>,
) -> (Vec<NewMessage>, Vec<LostTurn>) {
    let mut kept = Vec::new();
    let mut excluded = Vec::new();
    for input in messages {
        if input.is_control() {
            excluded.push(LostTurn {
                message: input.uuid.clone(),
                before: kept.len(),
            });
            continue;
        }
        if let Some(message) = transcript::user_turn(input)
            .and_then(|turn| entry::typed_turn(session, input, &turn.own))
        {
            kept.push(message);
        }
    }
    (kept, excluded)
}

/// The typed turns of a past session whose transcript is at `path`, chosen as
/// the capture of a member's own turns chooses them, in transcript order. The
/// file is read through one checked handle. A transcript that is refused or
/// unreadable is an error: it is on disk, so it is not "membership only".
///
/// # Errors
///
/// [`HookError::TranscriptRefused`] or [`HookError::Read`].
pub fn past<E: PortError>(
    ctx: &Ctx<'_, E>,
    provider: Provider,
    session: &SessionId,
    path: &Path,
) -> Result<Option<Vec<NewMessage>>, HookError<E>> {
    let bytes = match ctx.transcripts.read_checked(provider, path, session) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return Ok(None),
        Err(Unreadable::Refused(reason)) => {
            return Err(HookError::TranscriptRefused {
                id: session.clone(),
                reason,
            });
        }
        Err(Unreadable::Io(source)) => {
            return Err(HookError::Read {
                what: path.display().to_string(),
                source,
            });
        }
    };
    typed_turns(provider, session, &bytes).map(Some)
}

/// The typed turns in an already checked transcript of `session`, from its
/// first line, in transcript order. Lines of another session's copied history,
/// harness and `isMeta` lines, peer messages and scheduled prompts are not
/// turns. No model runs.
///
/// # Errors
///
/// [`HookError::TranscriptRefused`] when a Codex rollout does not parse.
pub fn typed_turns<E>(
    provider: Provider,
    session: &SessionId,
    bytes: &[u8],
) -> Result<Vec<NewMessage>, HookError<E>> {
    let refused = |reason| HookError::TranscriptRefused {
        id: session.clone(),
        reason,
    };
    match provider {
        Provider::ClaudeCode => Ok(entry::claude_group_turns(bytes, session)),
        Provider::Codex => {
            let rollout = crate::codex::parse(bytes).map_err(refused)?;
            Ok(codex_messages(session, &rollout.typed))
        }
        Provider::Antigravity => {
            let messages = transcript::antigravity::parse(bytes).map_err(refused)?;
            Ok(group_messages(session, messages.iter()))
        }
    }
}

fn save<E>(
    ctx: &Ctx<'_, E>,
    session: &SessionId,
    messages: &[NewMessage],
    lost: &[LostTurn],
) -> Result<Option<HookOutcome>, HookError<E>> {
    if messages.is_empty() {
        return Ok(None);
    }
    let (_, redactor) = config_and_redactor(ctx, HookError::Port)?;
    let inserted = ctx
        .store
        .capture_group_turns(session, messages, lost, &redactor)?;
    Ok(captured(session, inserted))
}

/// The audit outcome of a save. Its target is not `session:<id>`, which the
/// health check reads as a pass that became due.
fn captured(session: &SessionId, inserted: usize) -> Option<HookOutcome> {
    (inserted > 0).then(|| HookOutcome {
        target: Some(format!("messages:{session}")),
        error_code: None,
    })
}
