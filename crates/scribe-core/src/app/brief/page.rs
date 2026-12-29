//! `scribe brief` and the session-start brief (ORB-27707 step 3d): the
//! memory block, then the open items, each open question of this project
//! with the open proposals it links, then the last sessions, this
//! project's first (`crate::brief`). Every open claim, grouped by tag, is
//! carried for `--json` and left out of the text.
//!
//! Model-free and read-only: it reads the memory, the session records and
//! the proposals, takes no lock and writes nothing.

use std::path::Path;
use time::Date;

use super::rule::{self as brief, Brief, DEFAULT_SESSIONS};
use super::subject::one_line;
use crate::app::memory as memory_app;
use crate::app::session;
use crate::runtime::{Ctx, PortError};
use crate::{
    EntryFilter, EntryStatus, MemoryView, Project, Provider, SessionFilter, SessionId, ShortIds,
};

/// What `brief` runs.
pub struct BriefInput<'i> {
    /// List this project's sessions first.
    pub project: Option<&'i Project>,
    /// How many of the last sessions to show.
    pub sessions: usize,
    /// The provider whose transcripts name sessions for short ids.
    pub provider: Provider,
    /// The calling session to exclude from recent history, if known.
    pub caller: Option<&'i SessionId>,
}

/// What `brief` read: the brief, the memory view its block came from, and
/// the short ids to print it with.
#[derive(Debug)]
pub struct BriefPage {
    /// The brief, its memory set to the block's text.
    pub brief: Brief,
    /// The memory as read.
    pub view: MemoryView,
    /// The day the brief was read on, which sets the `## Now` window.
    pub today: Date,
    /// Display names for the brief's ids.
    pub ids: ShortIds,
}

/// Read the brief.
///
/// # Errors
///
/// A store read error.
pub fn run<E: PortError>(ctx: &Ctx<'_, E>, input: &BriefInput<'_>) -> crate::Result<BriefPage> {
    let view = ctx.store.read().memory().view()?;
    let today = ctx.clock.now().date();
    let brief = build(
        ctx,
        Some(memory_app::text(&view, today)),
        input.project,
        input.caller,
        input.sessions,
        today,
    )?;
    let ids = short_ids(ctx, input.provider, &brief);
    Ok(BriefPage {
        brief,
        view,
        today,
        ids,
    })
}

/// The brief for `project` under the `memory` block, leaving out `exclude`
/// (the session starting). Read-only: no lock, no write.
fn build<E: PortError>(
    ctx: &Ctx<'_, E>,
    memory: Option<String>,
    project: Option<&Project>,
    exclude: Option<&SessionId>,
    sessions: usize,
    today: Date,
) -> crate::Result<Brief> {
    let listed = session::list_sessions(
        &ctx.store.read(),
        &SessionFilter {
            include_inactive: true,
            ..SessionFilter::default()
        },
        None,
    )?;
    let handoffs = ctx.store.read().entries().list(&EntryFilter {
        tag: crate::HANDOFF_TAG.parse().ok(),
        status: Some(EntryStatus::Active),
        ..EntryFilter::default()
    })?;
    let proposals = ctx.store.read().proposals().all()?;
    let mut brief = brief::build(
        &listed.listing.items,
        &handoffs.listing.items,
        &proposals,
        project,
        exclude,
        sessions,
        today,
    );
    let items = ctx.store.read().entries().list(&EntryFilter {
        tag: crate::entry::OPEN_ITEM_TAG.parse().ok(),
        status: Some(EntryStatus::Active),
        ..EntryFilter::default()
    })?;
    brief.open_items = brief::open_items(
        &items.listing.items,
        project,
        &brief::open_proposals(&proposals),
    );
    brief.memory = memory;
    // The line is printed as Scribe's own words, outside the derived
    // blocks, and it can name a path: whatever that path holds, it stays
    // one line without control characters.
    brief.warning = session::health(ctx, &ctx.store.read(), false)?
        .warning()
        .map(|line| one_line(&line));
    if let Some(project) = project {
        brief.last_group = ctx.store.read().groups().last(project)?;
    }
    Ok(brief)
}

/// Resolve display names against all known sessions, including the
/// `provider` transcripts on disk.
fn short_ids<E: PortError>(ctx: &Ctx<'_, E>, provider: Provider, brief: &Brief) -> ShortIds {
    let mut extra: Vec<String> = brief
        .sessions
        .iter()
        .map(|session| session.id.to_string())
        .collect();
    extra.extend(
        brief
            .open_items
            .iter()
            .filter_map(|item| item.answer_in.strip_prefix("session:").map(str::to_owned)),
    );
    shorts(ctx, provider, extra)
}

/// The display names over every session the store knows, the `provider`
/// transcripts on disk and `extra` ids: `s-<n>` for a numbered session, else
/// its shortest unique prefix, extended while it parses as a numeric alias
/// (`s-<n>`) until it no longer does or the full id is reached. Both forms
/// resolve in `/scribe on --from`.
fn shorts<E: PortError>(ctx: &Ctx<'_, E>, provider: Provider, extra: Vec<String>) -> ShortIds {
    shorts_with_resolver(ctx, provider, extra).0
}

/// [`shorts`], also giving the store's id universe it was built from, so a
/// caller checking many selectors reads the store and walks the `provider`
/// transcripts once. `None` when the store cannot be read.
pub(crate) fn shorts_with_resolver<E: PortError>(
    ctx: &Ctx<'_, E>,
    provider: Provider,
    extra: Vec<String>,
) -> (ShortIds, Option<scribe_store::SessionResolver>) {
    let transcripts: Vec<String> = ctx
        .transcripts
        .files(provider)
        .unwrap_or_default()
        .into_iter()
        .map(|(id, _)| id.to_string())
        .collect();
    let resolver = ctx.store.read().sessions().resolver(&transcripts).ok();
    let mut ids = resolver
        .as_ref()
        .map_or_else(|| transcripts.clone(), |resolver| resolver.ids().to_vec());
    ids.extend(extra);
    let mut shorts = ShortIds::new(ids);
    if let Some(resolver) = &resolver {
        shorts.set_aliases(
            resolver
                .numbers()
                .iter()
                .map(|(id, number)| (id.to_string(), format!("s-{number}"))),
        );
    }
    (shorts, resolver)
}

/// The memory block's text, or `None` when memory holds nothing or the
/// store cannot be read (logged, so the session still starts).
fn memory_text<E>(ctx: &Ctx<'_, E>) -> Option<String> {
    match ctx.store.read().memory().view() {
        Ok(view) => {
            for warning in memory_app::warnings(&view, ctx.store.root()) {
                tracing::warn!("{warning}");
            }
            let today = ctx.clock.now().date();
            (!memory_app::is_empty(&view, today)).then(|| memory_app::text(&view, today))
        }
        Err(err) => {
            tracing::warn!(%err, "cannot read the memory; not injecting the memory block");
            None
        }
    }
}

/// The session-start brief for `session`'s project, as text, or `None`
/// when it has no memory, last group, session, handoff left out for its
/// age or open item, or the store
/// cannot be read (logged, so the session still starts). An open claim
/// alone injects nothing: the hook's user notice counts it. Memory that
/// cannot be read is left out (logged); the rest is still given. With no
/// `cwd`, every project's sessions by date alone and no review cue.
pub(crate) fn at_start<E: PortError>(
    ctx: &Ctx<'_, E>,
    provider: Provider,
    session: &SessionId,
    cwd: Option<&str>,
) -> Option<String> {
    let project = cwd
        .filter(|cwd| !cwd.trim().is_empty())
        .map(|cwd| ctx.transcripts.project_of(Path::new(cwd)));
    let memory = memory_text(ctx);
    match build(
        ctx,
        memory,
        project.as_ref(),
        Some(session),
        DEFAULT_SESSIONS,
        ctx.clock.now().date(),
    ) {
        Ok(brief)
            if brief.warning.is_none()
                && brief.memory.is_none()
                && brief.last_group.is_none()
                && brief.sessions.is_empty()
                && brief.hidden.is_none()
                && brief.open_items.is_empty() =>
        {
            None
        }
        Ok(brief) => Some(brief.text_with_ids(&short_ids(ctx, provider, &brief))),
        Err(err) => {
            tracing::warn!(%err, "cannot read the sessions or proposals; not injecting the brief");
            None
        }
    }
}
