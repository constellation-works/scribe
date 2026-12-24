//! Whether session summaries still work (docs/design/worker/2_design.md §7).
//!
//! It only reads: the switches, the records, the last failures, a refused
//! sign-in, the audit log's hook times and the ends of the waiting
//! transcripts. It never needs a pass to have reported anything, because
//! Orbit can refuse a pass before Scribe records a failure.

use scribe_store::HookRun;
use scribe_tools::window;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use time::{Duration, OffsetDateTime};

use crate::runtime::{Ctx, PortError};
use crate::session::Summaries;
use crate::{Provider, SessionId};

/// Activity a chat may wait through before the brief warns.
pub const WAIT_LIMIT: Duration = Duration::hours(2);

/// Failed passes in a row on one chat before the brief warns.
pub const FAILURE_LIMIT: u32 = 3;

/// A longer gap between two signs of the user is time away, not activity.
const IDLE_GAP: Duration = Duration::minutes(30);

/// The most waiting transcripts read for activity, last written first.
const MAX_READ: usize = 8;

/// The provider Scribe's own worker calls, with a sign-in of Scribe's own.
const WORKER: Provider = Provider::ClaudeCode;

/// Why summaries need attention.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// The provider refused Scribe's sign-in, and is paused.
    SignIn,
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
            Self::SignIn => "signin_expired",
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
    /// Its provider.
    pub provider: Provider,
    /// Failed passes in a row.
    pub failures: u32,
    /// The latest failure's code, when the store kept it.
    pub code: Option<String>,
    /// When it last failed.
    pub at: Option<OffsetDateTime>,
}

/// A provider whose chats wait and see activity while nothing succeeds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stall {
    /// The provider.
    pub provider: Provider,
    /// When one of its passes last succeeded.
    pub since: OffsetDateTime,
    /// How many of its chats wait.
    pub waiting: usize,
}

/// A provider that refused Scribe's sign-in. No worker calls it again until
/// the sign-in file is replaced or rewritten, or the user runs `scribe
/// summaries on`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paused {
    /// The provider.
    pub provider: Provider,
    /// When it refused the sign-in.
    pub since: OffsetDateTime,
    /// The step that replaces the sign-in, which ends the pause.
    pub fix: String,
}

impl Paused {
    /// The fix, as a step of `scribe status`.
    #[must_use]
    pub fn step(&self) -> String {
        format!(
            "Replace Scribe's sign-in for {}, refused on {}: {}",
            self.provider,
            short(self.since),
            self.fix
        )
    }
}

/// What the store says about session summaries.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Health {
    /// Chats marked due, of providers whose passes worked before and whose
    /// summaries are not off.
    pub waiting: Vec<SessionId>,
    /// When a pass last succeeded; `None` when none ever did.
    pub last_success: Option<OffsetDateTime>,
    /// Waiting chats whose latest passes failed, most failures first.
    pub failing: Vec<FailingChat>,
    /// The provider whose chats waited past [`WAIT_LIMIT`], the one that
    /// succeeded longest ago first.
    pub stall: Option<Stall>,
    /// When a provider hook last ran, from the audit log. Read for
    /// `scribe status` only.
    pub last_hook: Option<OffsetDateTime>,
    /// Chats no longer in use whose typed messages are not all saved. Counted
    /// for `scribe status` only.
    pub unfinished: usize,
    /// The provider that refused Scribe's sign-in and is paused, while its
    /// summaries are on.
    pub paused: Option<Paused>,
    /// Providers whose summaries are on: Scribe's own worker writes them,
    /// not Orbit's plugin, so a step for one of them names the worker.
    pub own: Vec<Provider>,
}

impl Health {
    /// The one line the brief shows, or `None` when there is no cause. It
    /// holds counts, a time, a code and the sign-in's path only, never a
    /// chat's words.
    #[must_use]
    pub fn warning(&self) -> Option<String> {
        if let Some(paused) = &self.paused {
            return Some(format!(
                "Scribe summaries are paused (signin_expired): the sign-in for {} was refused \
                 on {}. The user's fix: {}.",
                paused.provider,
                short(paused.since),
                paused.fix
            ));
        }
        let chats = |waiting: usize| {
            if waiting == 1 {
                String::from("1 chat waits")
            } else {
                format!("{waiting} chats wait")
            }
        };
        let see = "Run `scribe status` for the cause and the fix.";
        match (self.cause()?, self.stall) {
            (Cause::NoPass, Some(stall)) => Some(format!(
                "Scribe summaries have stopped: {} and none was summarised since {}. {see}",
                chats(stall.waiting),
                short(stall.since),
            )),
            (Cause::NoPass, None) | (Cause::SignIn, _) => None,
            (Cause::Failing, _) => {
                let code = self
                    .failing
                    .first()
                    .and_then(|chat| chat.code.as_deref())
                    .filter(|code| is_code(code))
                    .unwrap_or("unknown");
                Some(format!(
                    "Scribe summaries are failing ({code}): {}. {see}",
                    chats(self.waiting.len()),
                ))
            }
        }
    }

    /// Why the user should be told, or `None` when nothing is wrong or
    /// summaries never worked here.
    #[must_use]
    pub fn cause(&self) -> Option<Cause> {
        if self.paused.is_some() {
            return Some(Cause::SignIn);
        }
        if self
            .failing
            .first()
            .is_some_and(|chat| chat.failures >= FAILURE_LIMIT)
        {
            return Some(Cause::Failing);
        }
        let stall = self.stall?;
        Some(
            if self
                .failing
                .iter()
                .any(|chat| chat.provider == stall.provider)
            {
                Cause::Failing
            } else {
                Cause::NoPass
            },
        )
    }
}

/// One waiting chat.
struct Waiting<'a> {
    id: &'a SessionId,
    provider: Provider,
    /// Its last pass.
    updated: Option<OffsetDateTime>,
    /// When it was switched on, which marks it due at once.
    switched: Option<OffsetDateTime>,
}

/// Read the health of session summaries. `for_status` also fills
/// [`Health::last_hook`] when nothing waits, and [`Health::unfinished`].
///
/// # Errors
///
/// A store read error. A transcript that cannot be read counts no activity.
pub(crate) fn read<E: PortError>(
    ctx: &Ctx<'_, E>,
    store: &scribe_store::Snapshot<'_>,
    for_status: bool,
) -> crate::Result<Health> {
    let loaded = store.sessions().loaded()?;
    let mut updated = BTreeMap::new();
    let mut successes = Vec::new();
    // Where each provider's summaries stand. Off means that nobody
    // summarises its chats, so none of them waits and nothing is wrong
    // (docs/design/worker/2_design.md §9).
    let (mut own, mut off) = (Vec::new(), Vec::new());
    for provider in Provider::ALL {
        match store.sessions().summaries(provider)?.position {
            Summaries::On => own.push(provider),
            Summaries::Off => off.push(provider),
            Summaries::NeverSet => {}
        }
    }
    for provider in Provider::ALL {
        if provider == Provider::Antigravity {
            continue;
        }
        let last = loaded
            .records
            .iter()
            .filter(|record| record.passes > 0 && record.provider.as_str() == provider.as_str())
            .map(|record| record.updated)
            .max();
        successes.extend(last.map(|at| (provider, at)));
    }
    for record in &loaded.records {
        updated.insert(&record.id, record.updated);
    }
    let waiting: Vec<Waiting<'_>> = loaded
        .control
        .sessions
        .iter()
        .filter(|(id, switch)| {
            switch.on
                && switch.due
                && !off.contains(&switch.provider)
                && successes
                    .iter()
                    .any(|(provider, _)| *provider == switch.provider)
                && !loaded.forgotten.contains_key(*id)
        })
        .map(|(id, switch)| Waiting {
            id,
            provider: switch.provider,
            updated: updated.get(id).copied(),
            switched: switch.since,
        })
        .collect();

    let codes = store.sessions().pass_failures()?;
    let mut failing: Vec<FailingChat> = waiting
        .iter()
        .filter_map(|chat| {
            let failures = loaded.control.sessions.get(chat.id)?.consecutive_failures;
            let last = codes.get(chat.id);
            (failures > 0).then(|| FailingChat {
                session: chat.id.clone(),
                provider: chat.provider,
                failures,
                code: last.map(|failure| failure.code.clone()),
                at: last.map(|failure| failure.at),
            })
        })
        .collect();
    failing.sort_by_key(|chat| (std::cmp::Reverse(chat.failures), chat.session.clone()));

    // Most starts stop here: nothing waits, or the last success is recent.
    let now = ctx.clock.now();
    let suspects: Vec<_> = successes
        .iter()
        .filter(|(provider, since)| {
            now - *since > WAIT_LIMIT && waiting.iter().any(|chat| chat.provider == *provider)
        })
        .copied()
        .collect();
    let hooks = if for_status || !suspects.is_empty() {
        ctx.store.hook_runs()?
    } else {
        Vec::new()
    };
    let stall = suspects
        .into_iter()
        .filter_map(|(provider, since)| {
            let chats: Vec<_> = waiting
                .iter()
                .filter(|chat| chat.provider == provider)
                .collect();
            (waited(ctx, provider, since, &chats, &hooks) > WAIT_LIMIT).then_some(Stall {
                provider,
                since,
                waiting: chats.len(),
            })
        })
        .min_by_key(|stall| stall.since);
    Ok(Health {
        waiting: waiting.iter().map(|chat| chat.id.clone()).collect(),
        last_success: successes.iter().map(|(_, at)| *at).max(),
        failing,
        stall,
        last_hook: hooks.iter().map(|run| run.at).max(),
        unfinished: if for_status {
            super::catch_up::unfinished(ctx, store)?
        } else {
            0
        },
        paused: paused(ctx, store)?,
        own,
    })
}

/// The worker's provider, when it refused the sign-in file that is still
/// in place and its summaries are on. Off or never set is no pause to tell
/// of, and a replaced file ends one.
fn paused<E: PortError>(
    ctx: &Ctx<'_, E>,
    store: &scribe_store::Snapshot<'_>,
) -> crate::Result<Option<Paused>> {
    if store.sessions().summaries(WORKER)?.position != Summaries::On {
        return Ok(None);
    }
    let Some(refusal) = store.sessions().sign_in_refusal(WORKER)? else {
        return Ok(None);
    };
    if ctx.store.claude_sign_in_file().as_deref() != Some(refusal.file.as_str()) {
        return Ok(None);
    }
    Ok(Some(Paused {
        provider: WORKER,
        since: refusal.at,
        fix: new_sign_in(&ctx.store.claude_sign_in_path()),
    }))
}

/// The step that replaces Scribe's Claude Code sign-in at `path`.
#[must_use]
pub fn new_sign_in(path: &Path) -> String {
    format!(
        "remove {} and save the token of `claude setup-token` there again",
        path.display()
    )
}

/// What a worker says of the provider it may not call: when the sign-in at
/// `path` was refused, and what ends the pause.
#[must_use]
pub fn sign_in_paused(at: OffsetDateTime, path: &Path) -> String {
    format!(
        "the sign-in was refused on {}, and no call is made until it is replaced or `scribe \
         summaries on` is run: {}",
        short(at),
        new_sign_in(path)
    )
}

/// The user's activity since the first of `chats` began to wait, after
/// `provider`'s last success at `since`.
fn waited<E: PortError>(
    ctx: &Ctx<'_, E>,
    provider: Provider,
    since: OffsetDateTime,
    chats: &[&Waiting<'_>],
    hooks: &[HookRun],
) -> Duration {
    let begun: Vec<_> = chats
        .iter()
        .map(|chat| {
            let due = match chat.updated {
                // Only a chat passed since it was switched on waits for a hook
                // to mark it. Any other is due already, and a later SessionEnd
                // must not restart its wait.
                Some(updated) if chat.switched <= Some(updated) => {
                    marked_due(hooks, chat.id, updated).or(Some(updated))
                }
                Some(_) | None => chat.switched,
            };
            (chat.id, due.map_or(since, |due| due.max(since)))
        })
        .collect();
    let Some(first) = begun.iter().map(|(_, at)| *at).min() else {
        return Duration::ZERO;
    };
    let mut seen: Vec<_> = hooks
        .iter()
        .filter(|run| run.succeeded && run.at >= first)
        .map(|run| run.at)
        .collect();
    let mut paths: Vec<_> = ctx
        .transcripts
        .listed(provider)
        .map(|found| found.files)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(id, path)| {
            let (_, begun) = begun.iter().find(|(chat, _)| **chat == id)?;
            Some((ctx.transcripts.modified(&path), id, path, *begun))
        })
        .collect();
    // The chats in use are the last written ones.
    paths.sort_by_key(|(modified, ..)| std::cmp::Reverse(*modified));
    for (_, id, path, begun) in paths.into_iter().take(MAX_READ) {
        seen.extend(typed_after(ctx, provider, &path, &id, begun));
    }
    activity(seen)
}

/// When a hook marked `session` due after `from`: the first `Stop` or
/// `SessionEnd` that reports the session as its target.
fn marked_due(
    hooks: &[HookRun],
    session: &SessionId,
    from: OffsetDateTime,
) -> Option<OffsetDateTime> {
    let target = format!("session:{session}");
    hooks
        .iter()
        .filter(|run| run.succeeded && run.at > from)
        .filter(|run| matches!(run.event.as_str(), "stop" | "session-end"))
        .filter(|run| run.target.as_deref() == Some(target.as_str()))
        .map(|run| run.at)
        .min()
}

/// Whether `code` reads as a stable error code.
fn is_code(code: &str) -> bool {
    !code.is_empty()
        && code
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

/// When the user typed in `session` from `since` on, from its transcript's end.
fn typed_after<E: PortError>(
    ctx: &Ctx<'_, E>,
    provider: Provider,
    path: &std::path::Path,
    session: &SessionId,
    since: OffsetDateTime,
) -> Vec<OffsetDateTime> {
    let Ok(Some(messages)) = ctx.transcripts.read_tail(provider, path, session) else {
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
