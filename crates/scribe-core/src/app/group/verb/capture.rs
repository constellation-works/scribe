//! Group turn capture: a member's typed turns reach the group
//! only while it holds its seat in an open group, within its consent window,
//! and each write rechecks the membership the hook read.

use crate::app::entry::ClaudeGroupTurns;
use crate::app::group::rule::check_capture_turns;
use crate::store::ClaudeSeen;
use crate::store::NewMessage;
use crate::store::repository::CaptureState;
use crate::{ClaudeCapturePosition, ClaudeGroupCapture, Redactor, Result, SessionId, Store};

/// A turn that capture may have stored and that is no longer among a
/// transcript's typed turns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LostTurn {
    /// The message id it had.
    pub message: String,
    /// How many of the transcript's turns stand before it.
    pub before: usize,
}

pub(super) fn captures_group_turns(store: &Store, session: &SessionId) -> Result<bool> {
    store
        .read()
        .groups()
        .read_rows(|rows| Ok(rows.capture_state(session)?.is_some()))
}

pub(super) fn capture_group_turns(
    store: &Store,
    session: &SessionId,
    messages: &[NewMessage],
    lost: &[LostTurn],
    redactor: &Redactor,
) -> Result<usize> {
    check_capture_turns(session, messages)?;
    let Some(before) = store
        .read()
        .groups()
        .read_rows(|rows| rows.capture_state(session))?
    else {
        return Ok(0);
    };
    if !before.holds {
        return skip_displaced_turns(store, session, &before, messages);
    }
    if next_turns(&before, messages, lost).is_empty() {
        return Ok(0);
    }
    store.write(|tx| {
        tx.groups().rows("store group turns in", |rows| {
            let Some(state) = rows.capture_state(session)? else {
                return Ok(0);
            };
            if state.position != before.position || !state.holds {
                return Ok(0);
            }
            let turns = next_turns(&state, messages, lost);
            let Some(last) = turns.last().copied() else {
                return Ok(0);
            };
            let inserted = rows.store_selected(session, turns, redactor)?;
            rows.set_cursor_at(state.position, &last.message)?;
            rows.clear_progress(state.position)?;
            Ok(inserted)
        })
    })
}

/// Move a displaced member's cursor past the turns it typed while a later
/// member held its seat, storing none of them, so they stay out of the
/// group if the seat comes back to it.
fn skip_displaced_turns(
    store: &Store,
    session: &SessionId,
    before: &CaptureState,
    messages: &[NewMessage],
) -> Result<usize> {
    let Some(last) = messages.last() else {
        return Ok(0);
    };
    if before.cursor.as_deref() == Some(last.message.as_str()) {
        return Ok(0);
    }
    store.write(|tx| {
        tx.groups().rows("skip displaced group turns in", |rows| {
            let Some(state) = rows.capture_state(session)? else {
                return Ok(0);
            };
            if state.position == before.position && !state.holds {
                rows.set_cursor_at(state.position, &last.message)?;
                rows.clear_progress(state.position)?;
            }
            Ok(0)
        })
    })
}

pub(super) fn claude_group_capture(
    store: &Store,
    session: &SessionId,
) -> Result<Option<ClaudeGroupCapture>> {
    store
        .read()
        .groups()
        .read_rows(|rows| rows.claude_snapshot(session))
}

pub(super) fn capture_claude_group_turns(
    store: &Store,
    before: &ClaudeGroupCapture,
    resumed: bool,
    position: &ClaudeCapturePosition,
    batch: ClaudeGroupTurns,
    redactor: &Redactor,
) -> Result<Option<usize>> {
    store.write(|tx| {
        tx.groups().rows("store Claude group progress in", |rows| {
            let session = batch.session().clone();
            if rows.claude_snapshot(&session)?.as_ref() != Some(before) {
                return Ok(None);
            }
            let member = before.member();
            // Resolve the batch against the ids the member has seen, reading
            // them only when `resumed`.
            let mut seen = rows.seen(member.position)?;
            let resolved = batch.resolve(|id| {
                if resumed {
                    seen.get(id)
                } else {
                    Ok(ClaudeSeen::default())
                }
            })?;

            let after = if resumed {
                Some(resolved.turns.as_slice())
            } else {
                after_cursor(member, &resolved.turns, &[])
            };
            let skipped = (!member.holds).then(|| resolved.turns.last()).flatten();
            if after.is_none() && skipped.is_none() {
                // A replacement transcript without the old cursor does not
                // establish continuity. Wait for a replay that contains it.
                return Ok(Some(0));
            }
            let turns = if member.holds {
                turns_since(member, after.unwrap_or_default())
            } else {
                Vec::new()
            };
            let last = skipped.or_else(|| turns.last().copied());
            let inserted = rows.store_selected(&session, turns, redactor)?;
            if let Some(last) = last {
                rows.set_cursor_at(member.position, &last.message)?;
            }
            if !resumed {
                rows.clear_progress(member.position)?;
            }
            rows.save_progress(member.position, position)?;
            rows.save_seen(member.position, resolved.seen)?;
            Ok(Some(inserted))
        })
    })
}

fn next_turns<'a>(
    state: &CaptureState,
    messages: &'a [NewMessage],
    lost: &[LostTurn],
) -> Vec<&'a NewMessage> {
    turns_since(
        state,
        after_cursor(state, messages, lost).unwrap_or_default(),
    )
}

/// The turns after the cursor. A cursor on a turn that is no longer among
/// them resumes at that turn's place.
fn after_cursor<'a>(
    state: &CaptureState,
    messages: &'a [NewMessage],
    lost: &[LostTurn],
) -> Option<&'a [NewMessage]> {
    let Some(cursor) = &state.cursor else {
        return Some(messages);
    };
    let found = messages
        .iter()
        .position(|message| &message.message == cursor)
        .map(|index| index + 1);
    let place = || {
        lost.iter()
            .find(|turn| &turn.message == cursor)
            .map(|turn| turn.before)
    };
    messages.get(found.or_else(place)?..)
}

/// The turns a member's capture may store. A member with no cursor holds its
/// join time as a cutoff, so older turns stay out. Once a cursor is set (by a
/// backfill or an earlier capture) it is the continuity point: every turn after
/// it is new whatever its timestamp, since a turn appended while the cursor's
/// snapshot was being read can be dated before the membership was committed.
/// Restoring a displaced holder's seat clears its cursor (`leave_group`,
/// `scribe_store::Tx::erase_session`), so the new join time cuts off the turns
/// typed during the displacement.
fn turns_since<'a>(state: &CaptureState, messages: &'a [NewMessage]) -> Vec<&'a NewMessage> {
    if state.cursor.is_some() {
        return messages.iter().collect();
    }
    messages
        .iter()
        .filter(|message| message.at >= state.since)
        .collect()
}
