//! Who may write the profile (docs/design/worker/2_design.md §6): whose
//! words a profile request can hold, the rule that decides whether a
//! provider's worker sends them, and when a worker's profile run is due.
//!
//! The rule is one function over what one read of the store found, so the
//! worker's request, the write of its answer and the health check decide
//! alike.

use std::collections::BTreeMap;
use time::{Duration, OffsetDateTime};

use crate::Provider;
use crate::entry::{Entry, EntryStatus};
use crate::session::{
    ProfileTurn, ProfileWriter, SessionId, SessionRecord, Summaries, SummarySwitch,
};
use crate::{ControlState, RelatedKind};

/// A worker writes the profile once in this long.
pub const PROFILE_EVERY: Duration = Duration::days(7);

/// After a profile run that failed, the next is tried this much later.
pub const PROFILE_RETRY: Duration = Duration::days(1);

/// The provider label of a note `scribe entry add` wrote without a checked
/// quote, and of every entry it stored before a quote kept its provider.
const TYPED: &str = "cli";

/// Who runs `memory prepare` and `memory apply`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caller {
    /// Someone at the command line. Nothing of the summary switches or the
    /// profile's writer is checked.
    Hand,
    /// The plugin's routine tool: it has nothing to do, and its answer is
    /// refused, once any provider's summary switch has been set.
    Routine,
    /// Scribe's own worker for a provider.
    Worker(WriterTurn),
}

/// What a worker's profile run began with. A request is prepared, a call
/// is sent and an answer is written only while all of it still stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriterTurn {
    /// The provider whose worker it is.
    pub provider: Provider,
    /// Its summary switch's counter.
    pub switch: u32,
    /// The counter of the user's choice of a profile writer.
    pub choice: u32,
}

/// Why a worker writes no profile now. Nothing of a request was prepared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotNow {
    /// The switch or the choice is not what the run began with.
    Changed,
    /// The profile could hold another provider's words, and the user has
    /// not said who may read them.
    Paused,
    /// The user chose another writer, or nobody.
    Chosen(ProfileWriter),
    /// The profile was written, or a worker's run finished, within the week.
    Young,
}

/// The providers whose words a profile request can hold.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Words {
    /// Each provider a text came from, once.
    pub providers: Vec<Provider>,
    /// Whether a text says no provider the store knows: a chat that was
    /// forgotten after a profile was there, which may still hold its
    /// words, a preference whose chat was forgotten or has no switch, one
    /// that names no chat and quotes the user or was forgotten since, or
    /// a line of what an old store kept of its profile.
    pub unknown: bool,
}

impl Words {
    /// Whose words the request can hold, from every chat on record, every
    /// preference the user backs, the switch of every chat, when each
    /// forgotten chat was forgotten, `since` when a profile has been
    /// there (`None` for none), and whether the request carries `hints`:
    /// lines of what an old store kept of the profile it wrote, sent
    /// while no revision has been written. They say nobody's name.
    ///
    /// A preference counts for the provider it is stored with, whatever
    /// chats it names now: `scribe entry add` keeps the provider whose
    /// transcript it found the quote in, which no update changes. One
    /// stored as `cli`, without a quote or from before a quote kept its
    /// provider, belongs to the provider of the chats it names, by their
    /// switches: a chat need not have a record for its words to be in a
    /// preference. One that names a chat the store knows no provider of
    /// says nobody's name: forgetting a chat leaves the preferences it is
    /// the source of and puts a marker where they named it. One that names
    /// no chat was typed at the command line and counts for no provider,
    /// unless it quotes the user: a quote is of a chat, and `scribe entry
    /// update --remove-related` can take that chat's name away, so it says
    /// nobody's name either. Nor does a forgotten one that names no chat:
    /// forgetting erased the quote that would tell the two apart.
    ///
    /// A chat counts whether or not it is still active. The profile is
    /// rebuilt from the one before it and may hold what an earlier
    /// request held, so what was forgotten after a profile was there
    /// counts too: a preference as before, since forgetting erases its
    /// words and keeps its label and the chats it names, and a chat as
    /// nobody's, since it no longer says whose it was. Forgetting a chat
    /// erases its record, messages and memory, so one forgotten before
    /// the first profile is in no request. `now` items and milestones
    /// come from chats on record.
    #[must_use]
    pub fn of(
        entries: &[Entry],
        chats: &[SessionRecord],
        control: &ControlState,
        forgotten: &BTreeMap<SessionId, OffsetDateTime>,
        since: Option<OffsetDateTime>,
        hints: bool,
    ) -> Self {
        let held = |at: OffsetDateTime| since.is_some_and(|since| at >= since);
        let mut words = Self {
            providers: Vec::new(),
            unknown: hints || forgotten.values().any(|at| held(*at)),
        };
        let preferences = entries.iter().filter(|entry| {
            entry.tag.as_str() == "preferences"
                && match entry.status {
                    EntryStatus::Forgotten => held(entry.updated),
                    EntryStatus::Active | EntryStatus::Superseded | EntryStatus::Retired => {
                        entry.is_user_backed()
                    }
                }
        });
        for entry in preferences {
            let label = entry.provider.as_str();
            if label != TYPED {
                words.add(provider(label));
                continue;
            }
            let mut named = entry
                .related
                .iter()
                .filter(|related| related.kind() == RelatedKind::Session)
                .peekable();
            let forgotten = entry.status == EntryStatus::Forgotten;
            if named.peek().is_none() && (entry.quote.is_some() || forgotten) {
                words.unknown = true;
            }
            for chat in named {
                let switch = chat.target().parse().ok().and_then(|id| control.get(&id));
                words.add(switch.map(|switch| switch.provider));
            }
        }
        for chat in chats
            .iter()
            .filter(|chat| !forgotten.contains_key(&chat.id))
        {
            words.add(provider(chat.provider.as_str()));
        }
        words
    }

    /// Whether every text came from `provider`, or from none.
    #[must_use]
    pub fn only(&self, provider: Provider) -> bool {
        !self.unknown && self.providers.iter().all(|from| *from == provider)
    }

    /// Count a text of `provider`, or of nobody the store can name.
    fn add(&mut self, provider: Option<Provider>) {
        match provider {
            Some(provider) if self.providers.contains(&provider) => {}
            Some(provider) => self.providers.push(provider),
            None => self.unknown = true,
        }
    }
}

/// Since when a profile has been there, from its first revision and
/// whether its file is there: `None` for no profile at all. A profile
/// file that no revision accounts for has been there for ever. Whatever
/// was forgotten then counts, so a worker writes the first revision only
/// where nothing was forgotten or the user has chosen: only a profile
/// written by hand or by the plugin's routine can move this time past
/// something forgotten that the file may hold.
#[must_use]
pub fn since(first: Option<OffsetDateTime>, file: bool) -> Option<OffsetDateTime> {
    first.or_else(|| file.then_some(OffsetDateTime::UNIX_EPOCH))
}

/// Why `provider`'s worker does not write the profile, or `None` when it
/// does: the user chose it, or never answered and every text is its own.
#[must_use]
pub fn refused(provider: Provider, turn: &ProfileTurn, words: &Words) -> Option<NotNow> {
    match turn.choice {
        Some(ProfileWriter::Provider(chosen)) if chosen == provider => None,
        Some(chosen) => Some(NotNow::Chosen(chosen)),
        None if words.only(provider) => None,
        None => Some(NotNow::Paused),
    }
}

/// Whether what a worker's profile run began with still stands: the
/// provider's summaries are on with the same counter, and the choice has
/// the same counter.
#[must_use]
pub fn stands(began: &WriterTurn, switch: SummarySwitch, turn: &ProfileTurn) -> bool {
    switch.position == Summaries::On
        && switch.changes == began.switch
        && turn.changes == began.choice
}

/// Whether a worker's profile run is due at `now`: no worker's run
/// finished and no profile revision was written within the week, whoever
/// wrote it, and no run failed within the day. A time ahead of the clock
/// holds nothing back: the clock was set back.
#[must_use]
pub fn due(now: OffsetDateTime, turn: &ProfileTurn, written: Option<OffsetDateTime>) -> bool {
    let within = |at: OffsetDateTime, span: Duration| at <= now && now - at < span;
    let young = [turn.ran, written]
        .into_iter()
        .flatten()
        .any(|at| within(at, PROFILE_EVERY));
    let tried = turn
        .failed
        .as_ref()
        .is_some_and(|(at, _)| within(*at, PROFILE_RETRY));
    !young && !tried
}

fn provider(label: &str) -> Option<Provider> {
    Provider::ALL
        .into_iter()
        .find(|provider| provider.as_str() == label)
}
