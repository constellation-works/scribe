//! `scribe group open` (ORB-27707 step 3c): open a group on a verbatim quote
//! the user typed in the calling session.

use super::rule::GroupConsent;
use super::verb::GroupVerbs;
use super::{Error as GroupError, resolve_relateds, typed_turns};
use crate::app::tag::config_and_redactor;
use crate::runtime::{Ctx, PortError, resolve};
use crate::store::NewGroup;
use crate::{Project, Provider, Related, SessionId, WriteRefusal};

/// What `group open` runs.
pub struct GroupOpenInput {
    /// The calling session, from the provider's session variable
    /// ([`Context::caller`](crate::composition::Context::caller)); `None`
    /// refuses the command as a usage error.
    pub session: Option<SessionId>,
    /// Title of the work.
    pub title: String,
    /// Free label for the kind of work.
    pub kind: String,
    /// Project slug.
    pub project: Project,
    /// Task, PR or repository references.
    pub related: Vec<Related>,
    /// Words the user typed in this session.
    pub quote: Option<String>,
    /// The provider whose session calls.
    pub provider: Provider,
}

/// What `group open` did: the group, and a warning per group still open in
/// the project.
#[derive(Debug)]
pub struct GroupOpened {
    /// The new group's id.
    pub id: String,
    /// One notice per group still open in this project.
    pub notices: Vec<String>,
}

/// Open the group.
///
/// # Errors
///
/// [`GroupError`]: a refused quote or consent, a store error, or a port.
pub fn run<E: PortError>(
    ctx: &Ctx<'_, E>,
    input: GroupOpenInput,
) -> Result<GroupOpened, GroupError<E>> {
    let GroupOpenInput {
        session,
        title,
        kind,
        project,
        related,
        quote,
        provider,
    } = input;
    let session = super::calling(session, provider)?;
    let store = ctx.store;
    let mut notices = Vec::new();
    // The provider identifies the caller independently of transcript availability.
    ctx.notes.session(session.as_str());
    let quote = quote
        .filter(|quote| !quote.trim().is_empty())
        .ok_or_else(|| crate::Error::AgentWrite {
            kind: WriteRefusal::QuoteRequired,
            message: "pass --quote with the user's own words from this session".into(),
        })?;
    let path = resolve::transcript_path(ctx, provider, &session).map_err(GroupError::Port)?;
    let bytes = path
        .and_then(|path| {
            ctx.transcripts
                .read_checked(provider, &path, &session)
                .ok()
                .flatten()
        })
        .ok_or_else(|| crate::Error::AgentWrite {
            kind: WriteRefusal::QuoteNotFound,
            message: format!("cannot verify a typed quote in session {session} on this host"),
        })?;
    let consent = GroupConsent::verify(session, provider, &bytes, &quote)?;
    ctx.notes.message(consent.message());
    let draft = NewGroup {
        title,
        kind,
        project,
        related: resolve_relateds(ctx, provider, &related)?,
    };
    // The opener's earlier typed turns are group record from its first
    // line. A transcript that cannot be read as turns stores none.
    let earlier = typed_turns(provider, consent.session(), &bytes)?;
    let opened = store.open_group(
        draft,
        &consent,
        &earlier,
        ctx.clock.now(),
        &config_and_redactor(ctx, GroupError::Port)?.1,
    )?;
    notices.push(
        "Opening permits Scribe to save eligible typed messages, including the opener's earlier \
         turns. Join separately for ongoing capture, which lasts until a member leaves or the \
         group closes."
            .into(),
    );
    for id in opened.still_open {
        notices.push(format!("warning: group {id} is still open in this project"));
    }
    Ok(GroupOpened {
        id: opened.id,
        notices,
    })
}
