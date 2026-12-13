//! `scribe entry show`. Read-only: no lock, no audit, no write.

use super::verb::EntryVerbs;

/// What `entry show` found.
pub struct Shown {
    /// The entry.
    pub entry: crate::Entry,
    /// Its action state.
    pub actions: super::written::Actions,
    /// For an entry approved from a pass claim, what admitted the claim.
    pub admitted: Option<crate::Admitted>,
    /// The open proposals, for an open question's review cue
    /// ([`crate::brief::review_proposals`]).
    pub open_proposals: std::collections::BTreeSet<crate::ProposalId>,
}

/// `entry show`: the entry, its action state, and, for an entry approved
/// from a pass claim, what admitted the claim: the approved candidate
/// proposal that reserved its id.
///
/// # Errors
///
/// An unknown or ambiguous id, or a store error.
pub fn show<E>(ctx: &crate::runtime::Ctx<'_, E>, id: &str) -> crate::Result<Shown> {
    let entry = ctx.store.resolve_entry(id)?;
    let actions = super::written::Actions::load(ctx)?;
    let proposals = ctx.store.read().proposals().all()?;
    let open_proposals = proposals
        .iter()
        .filter(|proposal| proposal.state == crate::ProposalState::Open)
        .map(|proposal| proposal.id)
        .collect();
    let admitted = proposals
        .into_iter()
        .find(|proposal| {
            proposal.kind == crate::ProposalKind::Candidate
                && proposal.state == crate::ProposalState::Approved
                && proposal.older == entry.id
        })
        .and_then(|proposal| proposal.candidate.and_then(|candidate| candidate.admitted));
    Ok(Shown {
        entry,
        actions,
        admitted,
        open_proposals,
    })
}
