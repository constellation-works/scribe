//! `scribe group leave`: remove the calling session from its seat.

use super::verbs::GroupVerbs;
use crate::SessionId;
use crate::runtime::Ctx;

/// Remove `session` from its seat; the group it left.
///
/// # Errors
///
/// A store error, or the session has no group membership.
pub fn run<E>(ctx: &Ctx<'_, E>, session: &SessionId) -> crate::Result<String> {
    ctx.store.leave_group(session)
}
