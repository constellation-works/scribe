//! `scribe proposal settle` (ORB-27707 step 3d): an agent settling a
//! proposal on the user's instruction.

use super::verb::{ProposalChangeInput, ProposalVerbs};
use crate::app::entry::{self, Instruction};
use crate::app::entry::{Act, Target};
use crate::app::tag::check_agent_author;
use crate::app::tag::redactor;
use crate::runtime::error::WriteError;
use crate::runtime::{Ctx, PortError};
use crate::{AuthorName, Proposal, ProposalChange};

/// What `proposal settle` runs.
pub struct ProposalSettleInput<'i> {
    /// The proposal id or unique prefix.
    pub id: &'i str,
    /// Approve (apply) or reject (close without applying).
    pub approve: bool,
    /// A replacement explanation for the settlement.
    pub reason: Option<&'i str>,
    /// The agent.
    pub author: AuthorName,
    /// `--session` and `--instruction`.
    pub instruction: Instruction<'i>,
}

/// `proposal settle`: approve or reject the proposal `id`, on the user's
/// instruction when one is given. The instruction's session is noted first,
/// then the author, the reason and the proposal are checked; the instruction
/// is checked before the store lock, so a refusal changes nothing. A passing
/// check lets settle accept a candidate (2_design.md §12.1); a proposal about
/// The user retains authorship of the entry.
///
/// # Errors
///
/// [`WriteError`]: a refusal, the instruction check, the redactor, or a
/// store error.
pub fn settle<E: PortError>(
    ctx: &Ctx<'_, E>,
    input: ProposalSettleInput<'_>,
) -> Result<(Proposal, bool), WriteError<E>> {
    entry::note_instruction(ctx, &input.instruction);
    check_agent_author(&input.author)?;
    if let Some(reason) = input.reason {
        entry::check_reason(reason)?;
    }
    let target = ctx.store.resolve_proposal(input.id)?;
    let instructed = entry::check_instruction(
        ctx,
        &input.instruction,
        if input.approve {
            Act::Approve
        } else {
            Act::Reject
        },
        &Target::new(target.id.to_string(), input.id),
    )?;
    let redactor = redactor(ctx)?;
    Ok(ctx.store.change_agent_proposal(
        ProposalChangeInput {
            id: input.id,
            change: if input.approve {
                ProposalChange::Approve
            } else {
                ProposalChange::Reject
            },
            reason: input.reason,
            instruction: instructed.as_ref(),
            author: input.author,
        },
        ctx.clock.now(),
        &redactor,
    )?)
}
