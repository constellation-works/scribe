//! `scribe group join` (ORB-27707 step 3c): add the calling session to a
//! group under its own author name.

use super::rule::JoinGroup;
use super::verb::GroupVerbs;
use super::{Error as GroupError, earlier_turns};
use crate::app::session::{self, ClearedPredecessor};
use crate::app::tag::config_and_redactor;
use crate::runtime::{Ctx, PortError};
use crate::{AuthorName, Label, Provider, Role, SessionId};

/// What a member agrees to, told on every join.
const SCOPE: &str = "Scribe saves eligible typed messages from this session, including earlier \
     turns, until it runs `scribe group leave` or the group closes. Handing its work to another \
     chat does not stop this.";

/// What `group join` runs.
pub struct GroupJoinInput {
    /// The calling session, from the provider's session variable
    /// ([`Context::caller`](crate::composition::Context::caller)); `None`
    /// refuses the command as a usage error.
    pub session: Option<SessionId>,
    /// Group id, unique prefix, or project group slug.
    pub id: String,
    /// A seat name an older caller passes. It changes nothing.
    pub seat: Option<Label>,
    /// The caller's agent author name.
    pub author: AuthorName,
    /// A role an older caller passes. It changes nothing.
    pub role: Option<Role>,
    /// An older caller's request to replace a holder. It changes nothing.
    pub replace: bool,
    /// The provider whose session calls.
    pub provider: Provider,
}

/// What `group join` did.
#[derive(Debug)]
pub struct GroupJoined {
    /// The group's canonical id.
    pub id: String,
    /// Whether the join changed the store.
    pub changed: bool,
    /// Notices for the user.
    pub notices: Vec<String>,
}

/// Join the group.
///
/// # Errors
///
/// [`GroupError`]: a usage error, a store refusal, a transcript read, or a
/// port.
pub fn run<E: PortError>(
    ctx: &Ctx<'_, E>,
    input: GroupJoinInput,
) -> Result<GroupJoined, GroupError<E>> {
    let GroupJoinInput {
        session: caller,
        id,
        seat,
        author,
        role,
        replace,
        provider,
    } = input;
    let caller = super::calling(caller, provider)?;
    let store = ctx.store;
    let mut notices = Vec::new();
    let group = store.read().groups().get(&id)?;
    if seat.is_none() && group.slug.is_none() && group.id != id {
        return Err(GroupError::Usage(
            "use the full group id to join without --as".into(),
        ));
    }
    let predecessor = if provider == Provider::ClaudeCode {
        let path = ctx
            .transcripts
            .locate_own(provider, &caller)
            .map_err(GroupError::Port)?;
        match session::cleared_predecessor(ctx, provider, path.as_deref(), &caller) {
            ClearedPredecessor::One(parent) => Some(parent),
            ClearedPredecessor::None | ClearedPredecessor::Multiple(_) => None,
        }
    } else {
        None
    };
    // Taken before the transcript is read, so a first turn appended
    // after an empty snapshot is not dated before the membership.
    let snapshot_at = ctx.clock.now();
    let earlier = earlier_turns(ctx, provider, &caller)?;
    let join = JoinGroup {
        group: &group.id,
        session: &caller,
        author: &author,
        predecessor: predecessor.as_ref(),
        earlier_turns: &earlier,
        snapshot_at,
    };
    let changed = store.join_group(join, &config_and_redactor(ctx, GroupError::Port)?.1)?;
    notices.push(SCOPE.into());
    if seat.is_some() || role.is_some() {
        notices.push(
            "--as and --role are ignored: a group no longer has named seats. Use the full group \
             id without them."
                .into(),
        );
    }
    if replace {
        notices.push(
            "--replace is ignored: no other session was removed, and a member that handed its \
             work to this one keeps being saved."
                .into(),
        );
    }
    if !changed {
        notices.push("session is already a member of this group".into());
    }
    Ok(GroupJoined {
        id: group.id,
        changed,
        notices,
    })
}
