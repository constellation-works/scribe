//! `scribe proposal update` (ORB-27707 step 3d): an agent's proposal's
//! reason. Arguments are refused before an unset `[redact]` env name is
//! reported.

use super::verb::{ProposalChangeInput, ProposalVerbs};
use crate::app::tag::check_agent_author;
use crate::app::tag::redactor;
use crate::runtime::Ctx;
use crate::runtime::error::WriteError;
use crate::{AuthorName, Proposal, ProposalChange};

/// `proposal update`: change the reason of the proposal `id`.
///
/// # Errors
///
/// [`WriteError`]: a refusal, the redactor, or a store error.
pub fn update<E>(
    ctx: &Ctx<'_, E>,
    id: &str,
    reason: &str,
    author: AuthorName,
) -> Result<(Proposal, bool), WriteError<E>> {
    check_agent_author(&author)?;
    crate::app::entry::check_reason(reason)?;
    ctx.store.resolve_proposal(id)?;
    let redactor = redactor(ctx)?;
    Ok(ctx.store.change_agent_proposal(
        ProposalChangeInput {
            id,
            change: ProposalChange::Update,
            reason: Some(reason),
            instruction: None,
            author,
        },
        ctx.clock.now(),
        &redactor,
    )?)
}
