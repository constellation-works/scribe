//! `scribe group close` (ORB-27707 step 3c): close a group from its opener, the
//! session that continued it after a clear or a typed quote, with a summary or
//! the Formation handoff it is linked to.

use super::rule::{GroupCloser, GroupConsent};
use super::verb::close::{self as flow, CloseRecord};
use super::{Error as GroupError, checked_transcript};
use crate::app::tag::ConfigReads;
use crate::runtime::audit::Admission;
use crate::runtime::{Ctx, PortError};
use crate::{Provider, SessionId, WriteRefusal};

/// The audited command name.
pub const CLOSE_COMMAND: &str = "group close";

/// What `group close` runs.
pub struct GroupCloseInput {
    /// The calling session, from the provider's session variable
    /// ([`Context::caller`](crate::composition::Context::caller)); `None`
    /// refuses the command as a usage error.
    pub session: Option<SessionId>,
    /// Group id, unique prefix, or project group slug.
    pub id: String,
    /// Words the user typed in this session naming the group.
    pub quote: Option<String>,
    /// The provider whose session calls.
    pub provider: Provider,
    /// What the close keeps: a summary or a Formation handoff.
    pub record: CloseRecord,
}

/// What `group close` did.
#[derive(Debug)]
pub struct GroupClosed {
    /// The group's canonical id.
    pub id: String,
    /// Whether this close changed the store.
    pub changed: bool,
    /// Notices for the user.
    pub notices: Vec<String>,
}

/// Close the group.
///
/// # Errors
///
/// [`GroupError`]: a refused quote or membership, a model failure, a store
/// error, or a port.
pub fn run<E: PortError>(
    ctx: &Ctx<'_, E>,
    input: GroupCloseInput,
    handle: &Admission<'_>,
) -> Result<GroupClosed, GroupError<E>> {
    let GroupCloseInput {
        session,
        id,
        quote,
        provider,
        record,
    } = input;
    let session = super::calling(session, provider)?;
    let store = ctx.store;
    let mut notices = Vec::new();
    // The provider identifies the caller independently of transcript availability.
    ctx.notes.session(session.as_str());
    let now = ctx.clock.now();
    let config = store.read().tags().config()?;
    // Resolve the alias once: consent, close and audit all bind to this
    // canonical id, so a slug reused after a close cannot redirect them.
    let group = store.read().groups().get(&id)?;
    let consent = consent(ctx, provider, &session, quote, &group.id)?;
    if let Some(consent) = &consent {
        ctx.notes.message(consent.message());
    }
    let closer = consent
        .as_ref()
        .map_or(GroupCloser::Session(&session), GroupCloser::Quoted);
    if consent.is_none() && flow::authorized_write(store, &group.id, closer, &record)? {
        transcript_guard(ctx, provider, &session)?;
    }
    let redactor = ctx.redaction.redactor(&config).map_err(GroupError::Port)?;
    let mut batch = None;
    let outcome = flow::apply(
        store,
        &group.id,
        closer,
        now,
        &redactor,
        &record,
        |group_id| {
            let item = cw_app::Item::wrote(Some(group_id.to_owned())).on_instruction(
                Some(session.to_string()),
                consent.as_ref().map(|consent| consent.message().to_owned()),
            );
            batch = Some(handle.admit([item])?);
            Ok(())
        },
    )?;
    if let Some(batch) = batch {
        batch.committed();
    }
    let (id, changed) = outcome.into_result()?;
    if !changed {
        notices.push("group is already closed".into());
    } else if group.closed.is_some() {
        notices.push("group was already closed; its Formation handoff is now recorded".into());
    }
    Ok(GroupClosed {
        id,
        changed,
        notices,
    })
}

/// The accident guard against closing from the wrong session: without a
/// quote, the closer's own provider transcript must verify on this host, so
/// a session variable that names the opener from elsewhere cannot close the
/// group. A quote is checked against the transcript by [`consent`] instead.
fn transcript_guard<E: PortError>(
    ctx: &Ctx<'_, E>,
    provider: Provider,
    session: &SessionId,
) -> Result<(), GroupError<E>> {
    if checked_transcript(ctx, provider, session)?.is_none() {
        return Err(crate::Error::AgentWrite {
            kind: WriteRefusal::GroupMembership,
            message: format!("cannot verify the transcript of session {session} on this host"),
        }
        .into());
    }
    Ok(())
}

fn consent<E: PortError>(
    ctx: &Ctx<'_, E>,
    provider: Provider,
    session: &SessionId,
    quote: Option<String>,
    id: &str,
) -> Result<Option<GroupConsent>, GroupError<E>> {
    match quote {
        None => Ok(None),
        Some(quote) if quote.trim().is_empty() => Err(crate::Error::AgentWrite {
            kind: WriteRefusal::QuoteRequired,
            message: "pass --quote with the user's own words from this session".into(),
        }
        .into()),
        Some(quote) => {
            let bytes = checked_transcript(ctx, provider, session)?.ok_or_else(|| {
                crate::Error::AgentWrite {
                    kind: WriteRefusal::QuoteNotFound,
                    message: format!(
                        "cannot verify a typed quote in session {session} on this host"
                    ),
                }
            })?;
            Ok(Some(GroupConsent::verify_close(
                session.clone(),
                provider,
                &bytes,
                &quote,
                id,
            )?))
        }
    }
}

/// Read the authorized, bounded close evidence without writing an audit row.
pub(super) fn evidence<E: PortError>(
    ctx: &Ctx<'_, E>,
    session: Option<SessionId>,
    provider: Provider,
    id: String,
    quote: Option<String>,
) -> Result<serde_json::Value, GroupError<E>> {
    let session = super::calling(session, provider)?;
    let group = ctx.store.read().groups().get(&id)?;
    let consent = consent(ctx, provider, &session, quote, &group.id)?;
    let closer = consent
        .as_ref()
        .map_or(GroupCloser::Session(&session), GroupCloser::Quoted);
    // An already closed group has nothing to summarize: like `group close`,
    // it ends without error, so a rerun of the close job ends clean.
    let Some(snapshot) = flow::evidence(ctx.store, &group.id, closer)? else {
        return Ok(serde_json::json!({"id": group.id, "closed": true}));
    };
    if consent.is_none() {
        transcript_guard(ctx, provider, &session)?;
    }
    let config = ctx.store.read().tags().config()?;
    let instructions = config.instructions.group_summary();
    Ok(serde_json::json!({
        "id": group.id,
        "closed": false,
        "evidence": snapshot.evidence,
        "related": snapshot.related,
        "evidence_sha256": snapshot.digest(),
        "instructions": instructions,
    }))
}
