//! `scribe hook session-end` (ORB-27707 step 3c): the session ended, so its
//! last pass is due and final (docs/design/0-scribe/2_design.md §5.2).
//!
//! Model-free and cheap: it reads `control.json` and, only for a session
//! that is on, sets `due` and `final` under the store lock. A session that
//! was never switched on, or is off, is left alone: nothing is read beyond
//! `control.json`, nothing is written and nothing is audited. The pass
//! itself runs later from `scribe session pass`. It prints nothing.
//!
//! A chat can end before its turn does, so no `Stop` saves what was typed
//! last: for a session that is on, this hook then makes the same save, with
//! the same limit (docs/design/worker/2_design.md §1). It saves after the
//! pass is marked, so a slow or failed save does not lose the mark.

use std::path::Path;

use super::reply::HookReply;
use crate::SessionId;
use crate::app::group::HookError;
use crate::app::session::{self, typed};
use crate::runtime::audit::HookOutcome;
use crate::runtime::{Ctx, PortError};

/// The hook event this runs for.
const EVENT: &str = "SessionEnd";

/// What `hook session-end` runs on: its parsed payload.
pub struct SessionEndInput<'i> {
    /// The session.
    pub session: &'i SessionId,
    /// Its Claude Code transcript, to save from; `None` where the payload
    /// names none, and under Codex, whose adapter saves from the rollout.
    pub transcript_path: Option<&'i Path>,
}

/// Run the hook on its parsed payload.
///
/// # Errors
///
/// [`HookError::Core`]: the store could not be read or written. A failed save
/// is an outcome, not an error.
pub fn run<E: PortError>(
    ctx: &Ctx<'_, E>,
    input: &SessionEndInput<'_>,
) -> Result<HookReply, HookError<E>> {
    let SessionEndInput {
        session,
        transcript_path,
    } = *input;
    let on = ctx
        .store
        .read()
        .sessions()
        .control()?
        .get(session)
        .is_some_and(|control| control.on);
    let marked = on
        && ctx.store.write(|tx| {
            tx.sessions()
                .change_control(|state| session::mark_final(state, session))
        })?;
    let mut outcomes = if marked {
        vec![HookOutcome {
            target: Some(format!("session:{session}")),
            error_code: None,
        }]
    } else {
        Vec::new()
    };
    if let Some(path) = transcript_path.filter(|_| on) {
        outcomes.extend(typed::claude(ctx, session, path, typed::STOP_BYTES).outcome);
    }
    Ok(HookReply {
        event: EVENT,
        message: None,
        context: None,
        block: None,
        outcomes,
    })
}
