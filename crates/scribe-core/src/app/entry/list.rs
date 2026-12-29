//! `scribe entry list`. Read-only: no lock, no audit, no write.

use crate::app::tag::ConfigReads;
use crate::runtime::error::ReadError;
use crate::runtime::resolve;
use crate::store::Group;

/// What `entry list` reads: the filter with its tag and `--related` still to
/// resolve, and `--since`/`--until` still to check.
pub struct ListInput {
    /// The filter; its `tag`, `related` and `dates` are resolved.
    pub filter: crate::EntryFilter,
    /// `--since`.
    pub since: Option<time::Date>,
    /// `--until`.
    pub until: Option<time::Date>,
    /// `--group`: a group id, unique prefix or project group slug.
    pub group: Option<String>,
    /// The project for review cues.
    pub cue_project: Option<crate::Project>,
    /// The provider whose transcripts resolve session prefixes.
    pub provider: crate::Provider,
}

/// What `entry list` found.
pub struct Listed {
    /// The entries.
    pub found: crate::EntryList,
    /// The filter as applied.
    pub filter: crate::EntryFilter,
    /// The group it was scoped to.
    pub group: Option<crate::store::Group>,
    /// The action state of each entry.
    pub actions: super::written::Actions,
    /// The selected project for review cues.
    pub cue_project: Option<crate::Project>,
    /// The open proposals, for each open question's review cue
    /// ([`crate::brief::review_proposals`]).
    pub open_proposals: std::collections::BTreeSet<crate::ProposalId>,
}

/// `entry list`: resolve `--related` keeping each reference as given, check
/// the dates, then read the group, the entries and their action state.
///
/// # Errors
///
/// [`ReadError`](crate::runtime::error::ReadError): an ambiguous
/// prefix, a range that ends before it starts, or a store error.
pub fn list<E: crate::runtime::PortError>(
    ctx: &crate::runtime::Ctx<'_, E>,
    input: ListInput,
) -> std::result::Result<Listed, ReadError<E>> {
    use crate::runtime::error::ReadError;
    let mut filter = input.filter;
    if let Some(tag) = filter.tag.clone() {
        let config = ctx.store.read().tags().config()?;
        if let Some(definition) = config.tags.resolve(tag.as_str()) {
            filter.tag = Some(definition.name.clone());
        }
    }
    filter.related = resolve::relateds_preserving_input(ctx, input.provider, &filter.related)?;
    filter.dates = crate::DateRange::checked(input.since, input.until).map_err(ReadError::Usage)?;
    let group = input
        .group
        .as_deref()
        .map(|id| ctx.store.read().groups().get(id))
        .transpose()?;
    let members = group.as_ref().map(Group::members);
    let mut unlimited = filter.clone();
    unlimited.limit = None;
    let mut found = ctx
        .store
        .read()
        .entries()
        .list_where(&unlimited, super::of_members(members.as_ref()))?;
    found.listing.items.sort_by(|left, right| {
        right
            .created
            .cmp(&left.created)
            .then_with(|| left.id.cmp(&right.id))
    });
    if let Some(limit) = filter.limit {
        found.listing.items.truncate(limit.get());
    }
    let actions = super::written::Actions::load(ctx)?;
    let ids: std::collections::BTreeSet<crate::ProposalId> = found
        .listing
        .items
        .iter()
        .filter(|entry| input.cue_project.as_ref() == Some(&entry.project) && links_proposal(entry))
        .flat_map(|entry| &entry.related)
        .filter(|related| related.kind() == crate::RelatedKind::Proposal)
        .filter_map(|related| related.target().parse().ok())
        .collect();
    let mut open_proposals = std::collections::BTreeSet::new();
    for id in ids {
        if let Some(proposal) = ctx.store.read().proposals().get(id)?
            && proposal.state == crate::ProposalState::Open
        {
            open_proposals.insert(id);
        }
    }
    Ok(Listed {
        found,
        filter,
        group,
        actions,
        cue_project: input.cue_project,
        open_proposals,
    })
}

/// Whether `entry` could take a review cue: an open question that relates a
/// proposal, the case [`crate::brief::review_proposals`] looks up.
fn links_proposal(entry: &crate::Entry) -> bool {
    crate::ItemState::of(entry) == Some(crate::ItemState::Open)
        && entry
            .related
            .iter()
            .any(|related| related.kind() == crate::RelatedKind::Proposal)
}
