//! The group shapes the store keeps and hands its callers: a group with its
//! named seats, a new group's draft, the seat a session holds, and what a
//! member's Claude capture has seen of a message id.

use serde::Serialize;
use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use crate::{Project, Related, SessionId};

/// The group metadata and summary carried by a project brief.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct LastGroup {
    /// Stable group id.
    pub id: String,
    /// Group title.
    pub title: String,
    /// Closing time, if closed.
    pub closed: Option<String>,
    /// Summary produced at close, if still retained.
    pub summary: Option<String>,
}

/// A group and its current roster, in seat-name order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Group {
    /// Stable public id, `g-<n>`.
    pub id: String,
    /// Project group slug, when named by a typed command.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slug: Option<String>,
    /// User-facing name of this piece of work.
    pub title: String,
    /// Free kind label.
    pub kind: String,
    /// Project slug.
    pub project: String,
    /// Opening time in RFC 3339.
    pub opened: String,
    /// Closing time when the group has closed.
    pub closed: Option<String>,
    /// The closing summary, unless still open or erased after source removal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// Provider session in which opening consent was verified.
    pub opener: String,
    /// Task, pull request and repository references in input order.
    pub related: Vec<Related>,
    /// Named seats with at least one member.
    pub seats: Vec<Seat>,
    /// The Formation handoff a linked close, or a later supply, recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub formation_handoff: Option<FormationHandoff>,
}

impl Group {
    /// Resolve the group's transcript ids for record filters.
    #[must_use]
    pub fn members(&self) -> BTreeSet<SessionId> {
        self.seats
            .iter()
            .flat_map(|seat| seat.transcripts.iter().cloned())
            .collect()
    }
}

/// The closing handoff a Formation group froze: the group's id and its final
/// revision, written `<group>@<revision>`. Formation keeps one per closed
/// group and changes neither identifier. Scribe stores the pair as stated: a
/// well-formed one is no proof that Formation closed the group.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FormationHandoff {
    group: String,
    revision: u64,
}

impl FormationHandoff {
    /// The id of the Formation group.
    #[must_use]
    pub fn group(&self) -> &str {
        &self.group
    }
}

impl fmt::Display for FormationHandoff {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{}", self.group, self.revision)
    }
}

impl FromStr for FormationHandoff {
    type Err = InvalidFormationHandoff;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (group, revision) = text.split_once('@').ok_or(InvalidFormationHandoff)?;
        let named = (1..=96).contains(&group.len())
            && group
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
        let handoff = Self {
            group: group.to_owned(),
            revision: revision.parse().map_err(|_| InvalidFormationHandoff)?,
        };
        // One spelling per reference: no sign, leading zero or zero revision.
        if named && handoff.revision > 0 && handoff.to_string() == text {
            Ok(handoff)
        } else {
            Err(InvalidFormationHandoff)
        }
    }
}

/// The text is not a [`FormationHandoff`].
#[derive(Debug)]
pub struct InvalidFormationHandoff;

impl fmt::Display for InvalidFormationHandoff {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "expected <group>@<revision>: the Formation group id and its final revision, such as \
             g-12@7",
        )
    }
}

impl std::error::Error for InvalidFormationHandoff {}

/// The transcript chain of one named member.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Seat {
    /// Name within the group.
    pub name: String,
    /// Free role label.
    pub role: String,
    /// Provider session ids, in join order.
    pub transcripts: Vec<SessionId>,
    /// Newest active handoff entry id across the chain.
    pub newest_handoff: Option<String>,
}

/// The metadata to persist on open.
pub struct NewGroup {
    /// User-facing title.
    pub title: String,
    /// Free kind label.
    pub kind: String,
    /// Project slug.
    pub project: Project,
    /// Task, pull request and repository references.
    pub related: Vec<Related>,
}

/// The open group seat a session holds after start checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeatHold {
    /// Group id (`g-<n>`).
    pub group: String,
    /// Seat name within the group.
    pub seat: String,
    /// Seat role label.
    pub role: String,
}

/// The first origin claim and whether a parseable message has already been
/// seen for an id. These are separate because a metadata line can supply
/// claims even when it does not produce a message.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct ClaudeSeen {
    /// The first origin claim for the id: whether it permits the turn.
    pub permitted: Option<bool>,
    /// Whether a parseable message has been seen for the id.
    pub message: bool,
}

/// Byte progress in a checked Claude transcript. Local file identities
/// and boundary hashes are rebuildable and are excluded from exports.
#[derive(PartialEq, Eq)]
pub struct ClaudeCapturePosition {
    /// Device and inode of the checked file.
    pub file_id: String,
    /// Next byte after the last processed JSONL record.
    pub offset: i64,
    /// Modification time observed while reading the file.
    pub modified: String,
    /// Hash of bounded samples at the start and processed end.
    pub boundary: String,
}

/// The number of a group id `g-<n>`, when it is one exactly.
#[must_use]
pub fn number(id: &str) -> Option<i64> {
    let count = id.strip_prefix("g-")?.parse::<i64>().ok()?;
    (count > 0 && format!("g-{count}") == id).then_some(count)
}
