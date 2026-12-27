//! `scribe group leave`: remove the calling session from its seat.

use super::verb::GroupVerbs;
use crate::SessionId;
use crate::runtime::Ctx;

/// Remove `session` from its seat and erase its group-only turns; the group it left.
///
/// # Errors
///
/// A store error, or the session has no group membership.
pub fn run<E>(ctx: &Ctx<'_, E>, session: &SessionId) -> crate::Result<String> {
    ctx.store.leave_group(session)
}
