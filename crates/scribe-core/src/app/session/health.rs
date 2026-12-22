//! Whether session summaries still work (docs/design/worker/2_design.md §7).
//!
//! It only reads: the switches, the records, the last failures, the audit
//! log's hook times and the ends of the waiting transcripts. It never needs a pass to have reported
//! anything, because Orbit can refuse a pass before Scribe records a failure.

use scribe_tools::window;
use std::collections::BTreeSet;
use time::{Duration, OffsetDateTime};

use crate::runtime::{Ctx, PortError};
use crate::{Provider, SessionId};

/// Activity a chat may wait through before the brief warns.
pub const WAIT_LIMIT: Duration = Duration::hours(2);

/// Failed passes in a row on one chat before the brief warns.
pub const FAILURE_LIMIT: u32 = 3;

/// A longer gap between two signs of the user is time away, not activity.
const IDLE_GAP: Duration = Duration::minutes(30);

/// The most waiting transcripts read for activity, oldest wait first.
const MAX_READ: usize = 8;

/// Why summaries need attention.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// Passes ran and failed.
    Failing,
    /// Chats waited and nothing succeeded or failed: no pass reached Scribe.
    NoPass,
}

impl Cause {
    /// The stable code `--json` carries.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Failing => "passes_failing",
            Self::NoPass => "no_pass_ran",
        }
    }
}

/// A chat whose latest passes failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FailingChat {
    /// The chat.
    pub session: SessionId,
    /// Failed passes in a row.
    pub failures: u32,
    /// The latest failure's code, when the store kept it.
    pub code: Option<String>,
    /// When it last failed.
    pub at: Option<OffsetDateTime>,
}

/// What the store says about session summaries.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Health {
    /// Chats marked due, of providers whose passes worked before.
    pub waiting: Vec<SessionId>,
    /// When a pass last succeeded; `None` when none ever did.
    pub last_success: Option<OffsetDateTime>,
    /// Waiting chats whose latest passes failed, most failures first.
    pub failing: Vec<FailingChat>,
    /// The user's activity since the last success, while chats waited: when
    /// hooks ran and when the user typed in the waiting chats.
    pub waited: Duration,
    /// When a provider hook last ran, from the audit log. Read for
    /// `scribe status` only.
    pub last_hook: Option<OffsetDateTime>,
}

impl Health {
    /// The one line the brief shows, or `None` when there is no cause. It
    /// holds counts, a time and a code only, never a chat's words.
    #[must_use]
    pub fn warning(&self) -> Option<String> {
        let waiting = self.waiting.len();
        let chats = if waiting == 1 {
            "chat waits"
        } else {
            "chats wait"
        };
        let since = self.last_success.map(short).unwrap_or_default();
        Some(match self.cause()? {
            Cause::NoPass => format!(
                "Scribe summaries have stopped: {waiting} {chats} and none was summarised since {since}. Run `scribe status` for the cause and the fix."
            ),
            Cause::Failing => {
                let code = self
                    .failing
                    .first()
                    .and_then(|chat| chat.code.as_deref())
                    .unwrap_or("unknown");
                format!(
                    "Scribe summaries are failing ({code}): {waiting} {chats}. Run `scribe status` for the cause and the fix."
                )
            }
        })
    }

    /// Why the user should be told, or `None` when nothing is wrong or
    /// summaries never worked here.
    #[must_use]
    pub fn cause(&self) -> Option<Cause> {
        self.last_success?;
        if self
            .failing
            .first()
            .is_some_and(|chat| chat.failures >= FAILURE_LIMIT)
        {
            return Some(Cause::Failing);
        }
        if self.waiting.is_empty() || self.waited <= WAIT_LIMIT {
            return None;
        }
        Some(if self.failing.is_empty() {
            Cause::NoPass
        } else {
            Cause::Failing
        })
    }
}

/// Read the health of session summaries.
///
/// # Errors
///
/// A store read error. A transcript that cannot be read counts no activity.
pub(crate) fn read<E: PortError>(
    ctx: &Ctx<'_, E>,
    sessions: &scribe_store::Snapshot<'_>,
) -> crate::Result<Health> {
    let loaded = sessions.sessions().loaded()?;
    let succeeded = || loaded.records.iter().filter(|record| record.passes > 0);
    let worked = |provider: Provider| {
        provider != Provider::Antigravity
            && succeeded().any(|record| record.provider.as_str() == provider.as_str())
    };
    let last_success = succeeded().map(|record| record.updated).max();
    let mut waiting: Vec<_> = loaded
        .control
        .sessions
        .iter()
        .filter(|(id, switch)| {
            switch.on
                && switch.due
                && worked(switch.provider)
                && !loaded.forgotten.contains_key(*id)
        })
        .collect();
    let updated = |id: &SessionId| {
        loaded
            .records
            .iter()
            .find(|record| &record.id == id)
            .map(|record| record.updated)
    };
    waiting.sort_by_key(|(id, switch)| (updated(id).or(switch.since), (*id).clone()));

    let codes = sessions.sessions().pass_failures()?;
    let mut failing: Vec<FailingChat> = waiting
        .iter()
        .filter(|(_, switch)| switch.consecutive_failures > 0)
        .map(|(id, switch)| {
            let last = codes.get(*id);
            FailingChat {
                session: (*id).clone(),
                failures: switch.consecutive_failures,
                code: last.map(|failure| failure.code.clone()),
                at: last.map(|failure| failure.at),
            }
        })
        .collect();
    failing.sort_by_key(|chat| (std::cmp::Reverse(chat.failures), chat.session.clone()));

    // Most starts stop here: nothing waits, or the last success is recent.
    let waited = match last_success {
        Some(since) if !waiting.is_empty() && ctx.clock.now() - since > WAIT_LIMIT => {
            let mut seen = ctx.store.hook_times()?;
            seen.retain(|at| *at > since);
            for (id, switch) in waiting.iter().take(MAX_READ) {
                seen.extend(typed_after(ctx, switch.provider, id, since));
            }
            activity(seen)
        }
        Some(_) | None => Duration::ZERO,
    };
    Ok(Health {
        waiting: waiting.into_iter().map(|(id, _)| id.clone()).collect(),
        last_success,
        failing,
        waited,
        last_hook: None,
    })
}

/// When the user typed in `session` after `since`, from its transcript's end.
fn typed_after<E: PortError>(
    ctx: &Ctx<'_, E>,
    provider: Provider,
    session: &SessionId,
    since: OffsetDateTime,
) -> Vec<OffsetDateTime> {
    let Ok(Some(path)) = ctx.transcripts.locate_own(provider, session) else {
        return Vec::new();
    };
    let Ok(Some(messages)) = ctx.transcripts.read_tail(provider, &path, session) else {
        return Vec::new();
    };
    let typed: BTreeSet<String> = window::conversation(&messages)
        .into_iter()
        .map(|message| message.uuid)
        .collect();
    messages
        .iter()
        .filter(|message| {
            message.role == crate::entry::Speaker::User
                && message.at > since
                && typed.contains(&message.uuid)
        })
        .map(|message| message.at)
        .collect()
}

/// `at` in UTC, to the minute.
fn short(at: OffsetDateTime) -> String {
    let at = at.checked_to_offset(time::UtcOffset::UTC).unwrap_or(at);
    format!("{} {:02}:{:02}Z", at.date(), at.hour(), at.minute())
}

/// The time spent between `times`, leaving out gaps of time away.
fn activity(mut times: Vec<OffsetDateTime>) -> Duration {
    times.sort_unstable();
    times
        .windows(2)
        .map(|pair| pair[1] - pair[0])
        .filter(|gap| *gap <= IDLE_GAP)
        .sum()
}
