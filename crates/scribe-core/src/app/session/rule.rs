//! The session app's rules. Pure functions over loaded records: no I/O
//! (STD-02 R5).
//!
//! - [`activity`]: whether a session record still describes something
//!   current, and who cataloged it;
//! - [`control`]: the `/scribe` switch transitions;
//! - [`message`]: the messages a pass keeps from its window;
//! - [`pass`]: a session pass, from a switched-on session's transcript to
//!   its distilled record;
//! - [`session`]: the session records' rules: a new link's check, the
//!   children and tree derived from links, and the cadence's due rule;
//! - here: the checks of a session write, a hand-set field, an activity
//!   change by an agent, and a rebuild while a pass owns the session.

pub mod activity;
pub mod control;
pub mod message;
pub mod pass;
pub mod session;

use crate::app::entry::check_content;
use crate::app::tag::check_agent_author;
use crate::store::refusal;
use crate::{Error, Result, WriteRefusal};

/// The routine's own routes carry a scribe author; an agent author here
/// is a CLI write verb, which may not use a reserved name.
pub fn check_active_author(request: &activity::SetActive) -> Result<()> {
    let by = match request {
        activity::SetActive::Deactivate { by, .. } | activity::SetActive::Activate { by, .. } => by,
    };
    if by.kind == crate::AuthorKind::Agent {
        check_agent_author(&by.name)?;
    }
    Ok(())
}

/// Refuse a rebuild write while `id` is on and due: a pass owns it.
pub fn refuse_busy(control: &crate::ControlState, id: &crate::SessionId) -> Result<()> {
    if control
        .get(id)
        .is_some_and(|control| control.on && control.due)
    {
        return Err(Error::SessionBusy(id.clone()));
    }
    Ok(())
}

/// A hand-set session field: content, and either a valid project or a
/// one-line title. `value` is already trimmed.
pub fn check_session_field(
    field: &str,
    value: &str,
) -> Result<scribe_store::session::SessionField> {
    check_content(value)?;
    if field == "project" {
        value
            .parse::<crate::Project>()
            .map_err(|_| refusal(WriteRefusal::InvalidText, "invalid project"))?;
        return Ok(scribe_store::session::SessionField::Project);
    } else if field != "title" || value.contains(['\n', '\r']) {
        return Err(refusal(
            WriteRefusal::InvalidText,
            "invalid session field or title",
        ));
    }
    Ok(scribe_store::session::SessionField::Title)
}

/// `value` as one POSIX shell word, retaining a bare form for shell-safe
/// input. A command Scribe suggests puts outside text, such as a project
/// name, through this.
pub fn shell_word(value: &str) -> String {
    let plain = !value.is_empty()
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || "_@%+=:,./-".contains(ch));
    if plain {
        value.to_owned()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}
