//! `scribe entry list`. Read-only: no lock, no audit, no write.

use crate::apps::tag::ConfigReads;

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
    pub group: Option<crate::group::Group>,
    /// The action state of each entry.
    pub actions: super::written::Actions,
    /// The open proposals, for each open question's review cue
    /// ([`crate::brief::review_proposals`]).
    pub open_proposals: std::collections::BTreeSet<crate::ProposalId>,
}

/// `entry list`: resolve `--related` keeping each reference as given, check
/// the dates, then read the group, the entries and their action state.
///
/// # Errors
///
/// [`ReadError`](crate::runtime::errors::ReadError): an ambiguous
/// prefix, a range that ends before it starts, or a store error.
pub fn list<E: crate::runtime::PortError>(
    ctx: &crate::runtime::Ctx<'_, E>,
    input: ListInput,
) -> std::result::Result<Listed, crate::runtime::errors::ReadError<E>> {
    use crate::runtime::errors::ReadError;
    let mut filter = input.filter;
    if let Some(tag) = filter.tag.clone() {
        let config = ctx.store.read().tags().config()?;
        if let Some(definition) = config.tags.resolve(tag.as_str()) {
            filter.tag = Some(definition.name.clone());
        }
    }
    filter.related =
        crate::runtime::resolve::relateds_preserving_input(ctx, input.provider, &filter.related)?;
    filter.dates = crate::DateRange::checked(input.since, input.until).map_err(ReadError::Usage)?;
    let group = input
        .group
        .as_deref()
        .map(|id| ctx.store.read().groups().get(id))
        .transpose()?;
    let members = group.as_ref().map(crate::group::Group::members);
    let mut unlimited = filter.clone();
    unlimited.limit = None;
    let mut found = ctx
        .store
        .read()
        .entries()
        .list_where(&unlimited, super::of_members(members.as_ref()))?;
    found
        .listing
        .items
        .sort_by(|a, b| b.created.cmp(&a.created).then_with(|| a.id.cmp(&b.id)));
    if let Some(limit) = filter.limit {
        found.listing.items.truncate(limit.get());
    }
    let actions = super::written::Actions::load(ctx)?;
    // Read the claims only when a listed item could cue one, so an
    // undecodable claim cannot fail a listing that shows no cue. The project
    // the output cues for is its own to select, so it is not checked here.
    let open_proposals = if found.listing.items.iter().any(links_proposal) {
        ctx.store
            .read()
            .proposals()
            .all()?
            .into_iter()
            .filter(|p| p.state == crate::ProposalState::Open)
            .map(|p| p.id)
            .collect()
    } else {
        std::collections::BTreeSet::new()
    };
    Ok(Listed {
        found,
        filter,
        group,
        actions,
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
            .any(|r| r.kind() == crate::record::RelatedKind::Proposal)
}
