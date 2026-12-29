//! `scribe session show`. Read-only: no lock, no audit, no write.

use crate::SessionId;
use crate::app::entry;
use crate::runtime::error::ReadError;

/// What `session show` found.
pub enum Shown {
    /// The session record, with the handoffs that name it.
    Record {
        /// The record and what is read with it.
        view: Box<crate::SessionView>,
        /// The active handoffs that reference it, newest first.
        handoffs: Vec<crate::Entry>,
    },
    /// No record, only the handoffs that name the session.
    Handoffs {
        /// The session.
        id: SessionId,
        /// Its switch, when it has one.
        control: Option<crate::SessionControl>,
        /// The active handoffs that reference it, newest first.
        handoffs: Vec<crate::Entry>,
    },
}

/// `session show`: resolve `id` (a session or a handoff's session), read
/// the handoffs that name it, then its record. A session with handoffs but
/// no record shows the handoffs; `segment`, when given, must be in the
/// record's log.
///
/// # Errors
///
/// [`ReadError::SegmentNotFound`](crate::runtime::error::ReadError),
/// an unknown or ambiguous id, or a store error.
pub fn show<E>(
    ctx: &crate::runtime::Ctx<'_, E>,
    id: &SessionId,
    segment: Option<std::num::NonZeroU32>,
) -> std::result::Result<Shown, ReadError<E>> {
    use crate::runtime::error::ReadError;
    // Refuse a newer store before the first reader opens, then read through
    // `read_snapshot` so supported checkpointed stores create no `-wal`/`-shm`.
    ctx.store.preflight()?;
    let read = ctx.store.read_snapshot();
    let id = read.sessions().resolve_or_handoff(id)?;
    let handoffs = entry::handoffs_for_session(&read, &id)?;
    let view = match super::session_view(&read, &id) {
        Ok(view) => view,
        Err(crate::Error::SessionNotFound { .. }) if !handoffs.is_empty() => {
            if let Some(other_count) = segment {
                return Err(ReadError::SegmentNotFound {
                    session: id,
                    number: other_count.get(),
                    count: 0,
                });
            }
            let control = read.sessions().control()?;
            let control = control.get(&id).cloned();
            return Ok(Shown::Handoffs {
                id,
                control,
                handoffs,
            });
        }
        Err(err) => return Err(err.into()),
    };
    if let Some(other_count) = segment
        && view.record.segment(other_count.get()).is_none()
    {
        return Err(ReadError::SegmentNotFound {
            session: view.record.id.clone(),
            number: other_count.get(),
            count: view.record.log.len(),
        });
    }
    Ok(Shown::Record {
        view: Box::new(view),
        handoffs,
    })
}
