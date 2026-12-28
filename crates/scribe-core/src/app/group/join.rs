//! `scribe group join` (ORB-27707 step 3c): seat the calling session in a
//! group under its own author name.

use super::rule::{JoinGroup, automatic_seat};
use super::verb::GroupVerbs;
use super::{Error as GroupError, earlier_turns, ended};
use crate::app::session::{self, ClearedPredecessor};
use crate::app::tag::config_and_redactor;
use crate::runtime::{Ctx, PortError};
use crate::{AuthorName, Label, Provider, Role, SessionId};

/// What `group join` runs.
pub struct GroupJoinInput {
    /// The calling session, from the provider's session variable
    /// ([`Context::caller`](crate::composition::Context::caller)); `None`
    /// refuses the command as a usage error.
    pub session: Option<SessionId>,
    /// Group id, unique prefix, or project group slug.
    pub id: String,
    /// An omitted seat reuses the caller's membership or allocates a free name.
    pub seat: Option<Label>,
    /// The caller's agent author name.
    pub author: AuthorName,
    /// Role; `None` keeps an existing seat's role.
    pub role: Option<Role>,
    /// Replace the newest holder of an occupied seat.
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
    let automatic = seat.is_none();
    let legacy_flags = !automatic || role.is_some();
    if automatic && replace {
        return Err(GroupError::Usage("pass --as with --replace".into()));
    }
    let seat = match seat {
        Some(seat) => seat,
        None if group.slug.is_some() || group.id == id => {
            // A retry keeps the seat this session already holds, even
            // when the short name it first missed has since been freed.
            match group
                .seats
                .iter()
                .find(|seat| seat.transcripts.contains(&caller))
            {
                Some(held) => Label::sanitized(&held.name, "member"),
                None => automatic_seat(&caller, |name| {
                    Ok::<_, std::convert::Infallible>(
                        group.seats.iter().any(|seat| seat.name == name),
                    )
                })
                .unwrap_or_else(|infallible| match infallible {}),
            }
        }
        None => {
            return Err(GroupError::Usage(
                "use the full group id to join without --as".into(),
            ));
        }
    };
    let seat_exists = group
        .seats
        .iter()
        .any(|other_seat| other_seat.name == seat.as_str());
    let role = role.or_else(|| {
        ((automatic || group.slug.is_some()) && !seat_exists)
            .then(|| "member".parse::<Role>().ok())
            .flatten()
    });
    let latest = group
        .seats
        .iter()
        .find(|other_seat| other_seat.name == seat.as_str())
        .and_then(|seat| seat.transcripts.last());
    let (ended, predecessor) = match latest {
        Some(previous) if !replace && previous != &caller => {
            let predecessor = if provider == Provider::ClaudeCode {
                let path = ctx
                    .transcripts
                    .locate_own(provider, &caller)
                    .map_err(GroupError::Port)?;
                match session::cleared_predecessor(ctx, provider, path.as_deref(), &caller) {
                    ClearedPredecessor::One(parent) if &parent == previous => Some(parent),
                    ClearedPredecessor::None
                    | ClearedPredecessor::One(_)
                    | ClearedPredecessor::Multiple(_) => None,
                }
            } else {
                None
            };
            let ended = if predecessor.is_none() && ended(ctx, previous)? {
                Some(previous)
            } else {
                None
            };
            (ended, predecessor)
        }
        _ => (None, None),
    };
    // Taken before the transcript is read, so a first turn appended
    // after an empty snapshot is not dated before the membership.
    let snapshot_at = ctx.clock.now();
    let earlier = earlier_turns(ctx, provider, &caller)?;
    let join = JoinGroup {
        group: &group.id,
        seat: &seat,
        role: role.as_ref(),
        session: &caller,
        author: &author,
        replace,
        ended,
        predecessor: predecessor.as_ref(),
        earlier_turns: &earlier,
        snapshot_at,
    };
    let changed = store.join_group(join, &config_and_redactor(ctx, GroupError::Port)?.1)?;
    notices.push(
        "Scribe saves eligible typed messages from this session, including earlier turns. \
         Ongoing capture follows the current seat holder while the group is open."
            .into(),
    );
    if legacy_flags {
        notices.push(
            "Named seats are being retired. Use the full group id without --as or --role \
             for new joins."
                .into(),
        );
    }
    if !changed {
        notices.push("session already holds this seat".into());
    }
    Ok(GroupJoined {
        id: group.id,
        changed,
        notices,
    })
}
