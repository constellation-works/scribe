//! Link an existing entry to its replacement.

use super::Outcome;
use crate::app::entry::{Act, Target};
use crate::app::entry::{
    Instruction, check_instruction, note_instruction, required_message, resolve_entry, written,
};
use crate::app::tag::check_agent_author;
use crate::app::tag::redactor;
use crate::runtime::error::WriteError;
use crate::runtime::{Ctx, PortError};
use crate::store::refusal;
use crate::{Author, AuthorKind, AuthorName, Decision, EntryStatus, ProposalKind, WriteRefusal};

pub(super) fn supersede<E: PortError>(
    ctx: &Ctx<'_, E>,
    id: &str,
    by: &str,
    reason: &str,
    author: AuthorName,
    instruction: &Instruction<'_>,
) -> Result<Outcome, WriteError<E>> {
    note_instruction(ctx, instruction);
    check_agent_author(&author)?;
    crate::app::entry::check_reason(reason)?;
    let older = resolve_entry(ctx.store, id)?;
    let newer = resolve_entry(ctx.store, by)?;
    let instructed = check_instruction(
        ctx,
        instruction,
        Act::Supersede,
        &Target::new(older.id.to_string(), id),
    )?;
    if instructed.is_some() {
        check_instruction(
            ctx,
            instruction,
            Act::Supersede,
            &Target::new(newer.id.to_string(), by),
        )?;
    }
    if older.author.kind != AuthorKind::Agent && instructed.is_none() {
        let input = super::ProposalAddInput {
            kind: ProposalKind::Supersedes,
            older: id,
            newer: Some(by),
            reason,
            author,
        };
        let (proposal, changed) = super::add::add(ctx, input)?;
        return Ok(Outcome::Written(Box::new(proposal), changed));
    }
    let redactor = redactor(ctx)?;
    let (entry, changed) = ctx.store.write(|tx| {
        let mut older = tx.entries().resolve(id)?;
        let newer = tx.entries().resolve(by)?;
        if older.id == newer.id {
            return Err(refusal(
                WriteRefusal::ProposalInvalid,
                "older and newer must differ",
            ));
        }
        if newer.status != EntryStatus::Active {
            return Err(refusal(
                WriteRefusal::EntryNotActive,
                "the replacement entry must be active",
            ));
        }
        if older.author.kind != AuthorKind::Agent && instructed.is_none() {
            return Err(refusal(
                WriteRefusal::UserOnly,
                "superseding a user entry requires their instruction",
            ));
        }
        if older.status != EntryStatus::Active
            && !(older.status == EntryStatus::Retired && older.author.kind == AuthorKind::Agent)
        {
            return Err(refusal(
                WriteRefusal::EntryNotActive,
                "the older entry must be active or an agent-retired entry",
            ));
        }
        let older_is_user_decision = older.tag.as_str() == crate::entry::DECISION_TAG
            && older.decision.as_ref().is_none_or(Decision::by_user);
        let newer_is_user_decision = newer.tag.as_str() == crate::entry::DECISION_TAG
            && newer.decision.as_ref().is_some_and(Decision::by_user);
        if older_is_user_decision && !newer_is_user_decision && instructed.is_none() {
            return Err(refusal(
                WriteRefusal::SupersedeUserDecision,
                "only a user decision or the user's instruction may supersede a user decision or a trial decision with no typed decider",
            ));
        }
        let (status, replacement) =
            super::rule::status_for(ProposalKind::Supersedes, Some(newer.id));
        older.status = status;
        older.superseded_by = replacement;
        older.retirement_reason = Some(redactor.mask(reason));
        older.updated = ctx.clock.now();
        older.inactive_since = Some(ctx.clock.now());
        older.updated_by = Some(Author::agent(author));
        if let Some(instructed) = &instructed {
            required_message(instructed)?;
            older.removal_instruction = Some(instructed.record(|text| redactor.mask(text)));
        }
        tx.entries().put(&older, false)?;
        Ok((older, true))
    })?;
    Ok(Outcome::EntryWritten(Box::new(written::written(
        ctx, entry, changed,
    )?)))
}
