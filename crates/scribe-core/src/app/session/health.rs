//! Whether session summaries still work (docs/design/worker/2_design.md §7).
//!
//! It only reads: the switches, the records, the last failures, a refused
//! sign-in, the audit log's hook times and the ends of the waiting
//! transcripts. It never needs a pass to have reported anything, because
//! Orbit can refuse a pass before Scribe records a failure.
//!
//! Where a provider's summaries are on it also reads who writes the
//! profile (§6): the user's choice, and while there is none, whose words a
//! profile request could hold.
//!
//! Where summaries are on for the worker's provider it also reads the
//! timer's job files, the record in the worker's lock file, the worker's
//! last end and the day's calls. It asks no service manager and takes no
//! lock, so it notices a worker that never starts.

use scribe_store::HookRun;
use scribe_tools::window;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use time::{Date, Duration, OffsetDateTime, UtcOffset};

use super::own_sign_in::{SIGN_IN_MISSING, SignInFault, new_sign_in, usable_sign_in};
use super::timer::{self, TimerState};
use crate::app::memory::{NotNow, Words, refused, since};
use crate::app::session::control;
use crate::entry::Speaker;
use crate::runtime::{Ctx, PortError};
use crate::session::{ProfileWriter, Summaries};
use crate::{Provider, SessionId};

/// A worker makes no call and writes nothing once it has run this long,
/// by the wall clock (docs/design/worker/2_design.md §2).
pub const WORKER_DEADLINE: std::time::Duration = std::time::Duration::from_secs(30 * 60);

/// How long after summaries were turned on an installed job may go without
/// a worker that ended a run: one whole run and the timer's next start.
const FIRST_RUN: Duration = Duration::minutes(35);

/// For how long `scribe status` says that a chat stopped waiting for a
/// transcript ([`Health::ended_unread`]).
pub const ENDED_SHOWN: Duration = Duration::days(7);

/// The ends of a worker that say nothing is wrong: it ran out of work or
/// time, was told to stop, or met a pause that the health check reads for
/// itself.
const ORDINARY_ENDS: &[&str] = &[
    "window_limit",
    "start_limit",
    "step_limit",
    "worker_deadline",
    "summaries_changed",
    "call_stopped",
    "signin_expired",
];

/// The ends that every later worker meets until the user changes
/// something, each under its own code. Any other end that is not ordinary
/// is `worker_failed`.
const BLOCKING_ENDS: &[&str] = &[
    "daily_limit",
    "config_invalid",
    "signin_missing",
    "signin_empty",
    "signin_malformed",
    "signin_api_key",
    "signin_permissions",
    "signin_link",
    "signin_owner",
    "signin_not_regular",
    "signin_unreadable",
    "sandbox_unavailable",
    "provider_missing",
    "call_not_started",
    "provider_failing",
    "redact_env_unset",
];

/// Activity a chat may wait through before the brief warns.
pub const WAIT_LIMIT: Duration = Duration::hours(2);

/// Failed passes in a row on one chat before the brief warns.
pub const FAILURE_LIMIT: u32 = 3;

/// A longer gap between two signs of the user is time away, not activity.
const IDLE_GAP: Duration = Duration::minutes(30);

/// The most waiting transcripts read for activity, last written first.
const MAX_READ: usize = 8;

/// The command that answers who writes the profile.
pub const PROFILE_COMMAND: &str = "scribe summary profile";

/// A profile renewed longer ago than this is reported by `scribe status`
/// where a refresh is expected ([`StaleProfile`]): two weeks, the weekly
/// refresh's cadence and one more.
pub const PROFILE_STALE: Duration = Duration::days(14);

/// The provider Scribe's own worker calls, with a sign-in of Scribe's own.
const WORKER: Provider = Provider::ClaudeCode;

/// Why summaries need attention.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// The provider refused Scribe's sign-in, and is paused.
    SignIn,
    /// A worker has held the worker's lock for longer than a worker may
    /// run.
    Stuck,
    /// Summaries are on and the timer's job is not there as this scribe
    /// writes it, or no worker has ended a run since they were turned on
    /// or the worker's setup was recorded.
    Timer,
    /// Summaries are on and the config is refused, under the refusal's
    /// code: no worker can read its limit, and none summarises.
    Config(&'static str),
    /// Passes ran and failed.
    Failing,
    /// The worker last ended for a reason that every later worker meets,
    /// under this code.
    Ended(&'static str),
    /// Chats waited and nothing succeeded or failed: no pass reached Scribe.
    NoPass,
    /// Nobody writes the profile until the user says who may: it could
    /// hold words of a provider other than the one that would write it.
    Profile,
}

impl Cause {
    /// The stable code `--json` carries.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::SignIn => "signin_expired",
            Self::Stuck => "worker_stuck",
            Self::Timer => "timer_missing",
            Self::Config(code) => code,
            Self::Failing => "passes_failing",
            Self::Ended(code) => code,
            Self::NoPass => "no_pass_ran",
            Self::Profile => "profile_paused",
        }
    }
}

/// A worker that holds the worker's lock, as the lock file's record says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Running {
    /// Its process id.
    pub pid: u32,
    /// When it took the lock.
    pub since: OffsetDateTime,
    /// Whether that is longer ago than a worker may run.
    pub stuck: bool,
}

/// How the worker last ended, since summaries were last turned on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ended {
    /// The end's code as the worker gave it, or `None` for an end without
    /// one: no chat it could summarise was left.
    pub code: Option<String>,
    /// The first of the ends in a row that had this code.
    pub since: OffsetDateTime,
    /// The code this end is a problem under, when every later worker
    /// meets it too.
    pub blocks: Option<&'static str>,
}

/// A config that cannot be read. The worker's limit is in it, so nothing
/// says what the limit is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigFault {
    /// The refusal's code, `config_invalid` for a bad key or value.
    pub code: &'static str,
    /// The file, and what is wrong with it, with the line where known.
    pub detail: String,
}

/// Scribe's own worker, where its provider's summaries were ever set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worker {
    /// The provider whose chats it summarises.
    pub provider: Provider,
    /// Whether that provider's summaries are on; they are off otherwise.
    pub on: bool,
    /// When they were last turned on or off.
    pub since: Option<OffsetDateTime>,
    /// The timer's job, read while summaries are on.
    pub timer: Option<TimerState>,
    /// The worker that runs now.
    pub running: Option<Running>,
    /// How a worker last ended, while summaries are on.
    pub ended: Option<Ended>,
    /// Calls counted today, by every worker.
    pub calls_today: u32,
    /// The most calls in a day: the limit in force, or `None` while the
    /// config that sets it is refused. No limit is in force then, and
    /// none is shown.
    pub daily_limit: Option<u32>,
    /// Why the config is refused, where it is.
    pub config: Option<ConfigFault>,
}

impl Worker {
    /// What stands in the worker's way by itself, whether or not a chat
    /// waits: it is stuck, or it has no timer.
    fn cause(&self) -> Option<Cause> {
        if self.running.is_some_and(|running| running.stuck) {
            return Some(Cause::Stuck);
        }
        if let Some(fault) = self.config.as_ref().filter(|_| self.on) {
            return Some(Cause::Config(fault.code));
        }
        let missing = |timer: &TimerState| timer.code == Some(timer::MISSING);
        self.timer
            .as_ref()
            .is_some_and(missing)
            .then_some(Cause::Timer)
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
    /// When one of its passes last succeeded, or, where none ever did,
    /// when its summaries were turned on.
    pub since: OffsetDateTime,
    /// How many of its chats wait.
    pub waiting: usize,
}

/// A provider that refused Scribe's sign-in. No worker calls it again until
/// the sign-in file is replaced or rewritten, or the user runs `scribe
/// summary on`.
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
            short_utc(self.since),
            self.fix
        )
    }
}

/// Who writes the profile, while a provider's summaries are on (§6).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileState {
    /// The user's answer to `scribe summary profile`, or `None` while
    /// the question was never answered.
    pub choice: Option<ProfileWriter>,
    /// Whether the profile waits for that answer: there is none, and the
    /// profile could hold words that are not all of the provider whose
    /// worker would write it.
    pub paused: bool,
    /// The chosen provider, where nothing writes the profile for it now:
    /// it has no run of Scribe's own yet, or its summaries are not on.
    pub waits_for: Option<Provider>,
    /// When a worker's profile run last finished.
    pub ran: Option<OffsetDateTime>,
    /// The last profile run that failed since one finished: when, and the
    /// failure's code.
    pub failed: Option<(OffsetDateTime, String)>,
}

/// Who renews the profile, where a refresh is expected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Renewer {
    /// Orbit's weekly job, which writes the profile while no provider's
    /// summaries were ever set.
    Orbit,
    /// Scribe's own worker, which writes it once a week while summaries are
    /// on and the profile is its to write.
    Worker,
}

/// A profile not renewed for longer than [`PROFILE_STALE`], where a refresh
/// is expected. `scribe status` says so; the brief does not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StaleProfile {
    /// The day it was last renewed: its last revision, or the last worker
    /// run that finished, whichever is later.
    pub since: Date,
    /// Who renews it.
    pub renewer: Renewer,
}

/// What the store says about session summaries.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Health {
    /// Chats marked due, of providers whose passes worked before or whose
    /// summaries are on, and whose summaries are not off.
    pub waiting: Vec<SessionId>,
    /// When a pass last succeeded; `None` when none ever did.
    pub last_success: Option<OffsetDateTime>,
    /// Whether a pass succeeded for a provider whose summaries are not
    /// off: with every such provider off, nobody summarises.
    pub works: bool,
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
    /// Chats that ended, were never read, and stopped waiting for a
    /// transcript within the last [`ENDED_SHOWN`]. No problem and no step.
    /// Counted for `scribe status` only.
    pub ended_unread: usize,
    /// The provider that refused Scribe's sign-in and is paused, while its
    /// summaries are on.
    pub paused: Option<Paused>,
    /// Providers whose summaries are on: Scribe's own worker writes them,
    /// not Orbit's plugin, so a step for one of them names the worker.
    pub own: Vec<Provider>,
    /// Scribe's own worker, where its provider's summaries were ever set.
    pub worker: Option<Worker>,
    /// What is wrong with Scribe's own sign-in file, where there is one and
    /// it gives no sign-in: what is saved is then masked without its
    /// value. Read for `scribe status` only.
    pub sign_in: Option<SignInFault>,
    /// Who writes the profile, while a provider's summaries are on.
    pub profile: Option<ProfileState>,
    /// The profile, where it is older than [`PROFILE_STALE`] since its
    /// renewal and a refresh is expected. Read for `scribe status` only; it
    /// is no cause and no warning.
    pub stale_profile: Option<StaleProfile>,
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
                short_utc(paused.since),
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
        // The profile's pause is the last cause, and is also said where a
        // cause before it has no line of its own.
        let profile = || {
            self.profile_paused().then(|| {
                format!(
                    "Scribe's profile is paused (profile_paused): it could hold another \
                     provider's words, and nobody was chosen to write it. The user's fix: \
                     `{PROFILE_COMMAND}`."
                )
            })
        };
        let line = match (self.cause()?, self.stall) {
            (Cause::Stuck, _) => Some(format!(
                "Scribe's worker is stuck (worker_stuck): it has run for longer than a worker \
                 may, and no other can start. {see}"
            )),
            (Cause::Timer, _) => Some(format!(
                "Scribe summaries are on, but no timer starts their worker (timer_missing). \
                 {see}"
            )),
            (Cause::Config(code), _) => Some(format!(
                "Scribe summaries are on, but Scribe's config is refused ({code}), so no \
                 worker summarises. {see}"
            )),
            (Cause::NoPass, Some(stall)) => Some(format!(
                "Scribe summaries have stopped: {} and none was summarised since {}. {see}",
                chats(stall.waiting),
                short_utc(stall.since),
            )),
            // The worker's own end is the cause that is named, once chats
            // have waited through the user's activity.
            (Cause::Ended(code), Some(stall)) => Some(format!(
                "Scribe summaries have stopped ({code}): {} and none was summarised since {}. \
                 {see}",
                chats(stall.waiting),
                short_utc(stall.since),
            )),
            (Cause::NoPass | Cause::Ended(_), None) | (Cause::SignIn | Cause::Profile, _) => None,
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
        };
        line.or_else(profile)
    }

    /// Whether the profile waits for the user's choice of a writer.
    #[must_use]
    pub fn profile_paused(&self) -> bool {
        self.profile.as_ref().is_some_and(|profile| profile.paused)
    }

    /// Why the user should be told, or `None` when nothing is wrong or
    /// summaries never worked here.
    #[must_use]
    pub fn cause(&self) -> Option<Cause> {
        if self.paused.is_some() {
            return Some(Cause::SignIn);
        }
        if let Some(cause) = self.worker.as_ref().and_then(Worker::cause) {
            return Some(cause);
        }
        if self
            .failing
            .first()
            .is_some_and(|chat| chat.failures >= FAILURE_LIMIT)
        {
            return Some(Cause::Failing);
        }
        let ended = self
            .worker
            .as_ref()
            .and_then(|worker| worker.ended.as_ref()?.blocks);
        if let Some(code) = ended {
            return Some(Cause::Ended(code));
        }
        // Everything above stops summaries; the profile's pause stops
        // only the profile, and comes last.
        let Some(stall) = self.stall else {
            return self.profile_paused().then_some(Cause::Profile);
        };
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

/// How many chats stopped waiting for a transcript within [`ENDED_SHOWN`]
/// before `now`, and have not been made due, switched off, switched on
/// again or forgotten since.
fn ended_unread(
    loaded: &scribe_store::LoadedSessions,
    store: &scribe_store::Snapshot<'_>,
    now: OffsetDateTime,
) -> crate::Result<usize> {
    let ended = store.sessions().unread()?;
    Ok(ended
        .iter()
        .filter(|(id, unread)| {
            !loaded.forgotten.contains_key(*id)
                && loaded.control.get(id).is_some_and(|switch| {
                    switch.on
                        && !switch.due
                        && control::unread_end(switch, unread)
                            .is_some_and(|at| now - at < ENDED_SHOWN)
                })
        })
        .count())
}

/// Read the health of session summaries. `for_status` also fills
/// [`Health::last_hook`] when nothing waits, [`Health::unfinished`] and
/// [`Health::ended_unread`].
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
    // What a provider's chats have waited since: its last success, and
    // where summaries are on and none ever succeeded, the time they were
    // turned on. A provider with neither should not work, and none of
    // its chats waits.
    let mut bases = successes.clone();
    for provider in &own {
        if !successes.iter().any(|(known, _)| known == provider) {
            let since = store.sessions().summaries_since(*provider)?;
            bases.extend(since.map(|since| (*provider, since)));
        }
    }
    let waiting: Vec<Waiting<'_>> = loaded
        .control
        .sessions
        .iter()
        .filter(|(id, switch)| {
            switch.on
                && switch.due
                && !off.contains(&switch.provider)
                && bases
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
    let suspects: Vec<_> = bases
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
    let profile = profile(store, &loaded, &own)?;
    let stale_profile = if for_status {
        let never_set = own.is_empty() && off.is_empty();
        stale_profile(store, now, profile.as_ref(), &own, never_set)?
    } else {
        None
    };
    Ok(Health {
        waiting: waiting.iter().map(|chat| chat.id.clone()).collect(),
        last_success: successes.iter().map(|(_, at)| *at).max(),
        works: successes
            .iter()
            .any(|(provider, _)| !off.contains(provider)),
        failing,
        stall,
        last_hook: hooks.iter().map(|run| run.at).max(),
        unfinished: if for_status {
            super::catch_up::unfinished(ctx, store)?
        } else {
            0
        },
        ended_unread: if for_status {
            ended_unread(&loaded, store, now)?
        } else {
            0
        },
        paused: paused(ctx, store)?,
        own,
        worker: worker(ctx, store, now)?,
        sign_in: if for_status {
            usable_sign_in(ctx.store)
                .err()
                .filter(|fault| fault.code != SIGN_IN_MISSING)
        } else {
            None
        },
        profile,
        stale_profile,
    })
}

/// When the profile was last renewed, where it is older than
/// [`PROFILE_STALE`] and a refresh is expected, and who renews it. Orbit's
/// job is expected while no provider's summaries were ever set (the
/// routine does nothing once one was). Scribe's own worker is expected
/// while it is the profile's writer: summaries are on, and the user chose
/// it or never answered, and nothing is paused or chosen away. Otherwise
/// nothing is expected, and nothing is said.
fn stale_profile(
    store: &scribe_store::Snapshot<'_>,
    now: OffsetDateTime,
    profile: Option<&ProfileState>,
    own: &[Provider],
    never_set: bool,
) -> crate::Result<Option<StaleProfile>> {
    let Some(file) = store.memory().view()?.profile else {
        return Ok(None);
    };
    let renewer = match profile {
        Some(state)
            if own.contains(&WORKER)
                && !state.paused
                && state.waits_for.is_none()
                && matches!(state.choice, None | Some(ProfileWriter::Provider(WORKER))) =>
        {
            Renewer::Worker
        }
        None if never_set => Renewer::Orbit,
        Some(_) | None => return Ok(None),
    };
    let ran = store.sessions().profile_turn()?.ran;
    let renewed = [
        file.as_of,
        ran.map(|at| at.to_offset(UtcOffset::UTC).date()),
    ]
    .into_iter()
    .flatten()
    .max();
    let Some(since) = renewed else {
        return Ok(None);
    };
    let today = now.to_offset(UtcOffset::UTC).date();
    Ok((today - since > PROFILE_STALE).then_some(StaleProfile { since, renewer }))
}

/// Who writes the profile, while one of the providers in `own` has its
/// summaries on: the profile is Scribe's to write only then. Whose words a
/// request could hold is read only while the user has not chosen, and by
/// the rule the worker itself decides by.
fn profile(
    store: &scribe_store::Snapshot<'_>,
    loaded: &scribe_store::LoadedSessions,
    own: &[Provider],
) -> crate::Result<Option<ProfileState>> {
    if own.is_empty() {
        return Ok(None);
    }
    let turn = store.sessions().profile_turn()?;
    let paused = if turn.choice.is_none() {
        let (entries, _) = store.entries().all()?;
        let memory = store.memory();
        let first = memory.profile_since()?;
        let since = since(first, memory.view()?.profile.is_some());
        let words = Words::of(
            &entries,
            &loaded.records,
            &loaded.control,
            &loaded.forgotten,
            since,
            first.is_none() && memory.hints()?,
        );
        own.iter()
            .all(|provider| refused(*provider, &turn, &words) == Some(NotNow::Paused))
    } else {
        false
    };
    let waits_for = match turn.choice {
        Some(ProfileWriter::Provider(chosen))
            if !super::Writer::has_own_run(chosen) || !own.contains(&chosen) =>
        {
            Some(chosen)
        }
        Some(ProfileWriter::Provider(_) | ProfileWriter::Nobody) | None => None,
    };
    Ok(Some(ProfileState {
        choice: turn.choice,
        paused,
        waits_for,
        ran: turn.ran,
        failed: turn.failed,
    }))
}

/// Scribe's own worker: its switch, its timer's job, the worker that runs
/// and how the last one ended. `None` where its provider's summaries were
/// never set: there is no worker to speak of.
fn worker<E: PortError>(
    ctx: &Ctx<'_, E>,
    store: &scribe_store::Snapshot<'_>,
    now: OffsetDateTime,
) -> crate::Result<Option<Worker>> {
    let sessions = store.sessions();
    let switch = sessions.summaries(WORKER)?;
    if switch.position == Summaries::NeverSet {
        return Ok(None);
    }
    let since = sessions.summaries_since(WORKER)?;
    let calls_today = sessions.summary_calls(now.date())?;
    // The limit in force: the one a worker reads when it counts a call.
    // A config that is refused stops neither `scribe status` nor the
    // brief: it is what they have to say.
    let config = store.tags().config_text().and_then(crate::config::load);
    let (daily_limit, config) = match config {
        Ok(config) => (Some(config.daily_limit.get()), None),
        Err(error) => (
            None,
            Some(ConfigFault {
                code: error.code(),
                detail: with_sources(&error),
            }),
        ),
    };
    let mut worker = Worker {
        provider: WORKER,
        on: switch.position == Summaries::On,
        since,
        timer: None,
        running: None,
        ended: None,
        calls_today,
        daily_limit,
        config,
    };
    if !worker.on {
        return Ok(Some(worker));
    }
    worker.running = ctx.store.worker_running()?.map(|running| Running {
        pid: running.pid,
        since: running.since,
        stuck: now - running.since > WORKER_DEADLINE,
    });
    // An end kept from before summaries were last turned on says nothing
    // of the worker now.
    let ended = sessions
        .worker_end(WORKER)?
        .filter(|end| end.changes == switch.changes);
    let stands = timer::stands(ctx.machine, ctx.store.root(), &sessions.worker_paths()?);
    // An installed job says nothing of whether the service manager runs
    // it. What can be read is that no worker has ended a run since the
    // later of when summaries were turned on and when the worker's setup
    // was recorded, long after one should have.
    let never_ran = if ended.is_none() && worker.running.is_none() {
        let recorded = sessions.worker_setup(WORKER)?.map(|setup| setup.recorded);
        since.max(recorded).filter(|at| now - *at > FIRST_RUN)
    } else {
        None
    };
    worker.timer = Some(timer::found(stands, never_ran));
    worker.ended = ended.map(|end| Ended {
        blocks: blocks(end.code.as_deref(), calls_today, daily_limit),
        ..Ended {
            code: end.code,
            since: end.since,
            blocks: None,
        }
    });
    Ok(Some(worker))
}

/// An error with what caused it, in one line.
fn with_sources(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut cause = error.source();
    while let Some(source) = cause {
        text.push_str(": ");
        text.push_str(&source.to_string());
        cause = source.source();
    }
    text
}

/// The code an end with `code` is a problem under, or `None` for an end
/// that says nothing is wrong. A day's limit that the worker met is over
/// once the day's count is below it again; a refused config is over once
/// the current config can be read again.
fn blocks(code: Option<&str>, calls_today: u32, daily_limit: Option<u32>) -> Option<&'static str> {
    let code = code?;
    let below = daily_limit.is_some_and(|limit| calls_today < limit);
    let config_readable = daily_limit.is_some();
    if ORDINARY_ENDS.contains(&code)
        || (code == "daily_limit" && below)
        || (code == "config_invalid" && config_readable)
    {
        return None;
    }
    Some(
        BLOCKING_ENDS
            .iter()
            .find(|known| **known == code)
            .copied()
            .unwrap_or("worker_failed"),
    )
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

/// What a worker says of the provider it may not call: when the sign-in at
/// `path` was refused, and what ends the pause.
#[must_use]
pub fn sign_in_paused(at: OffsetDateTime, path: &Path) -> String {
    format!(
        "the sign-in was refused on {}, and no call is made until it is replaced or `scribe \
         summary on` is run: {}",
        short_utc(at),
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
            message.role == Speaker::User && message.at > since && typed.contains(&message.uuid)
        })
        .map(|message| message.at)
        .collect()
}

/// `2026-11-21 18:04Z`: `at` in UTC, to the minute, or `-` when conversion
/// leaves the supported range.
pub fn short_utc(at: OffsetDateTime) -> String {
    let Some(at) = at.checked_to_offset(UtcOffset::UTC) else {
        return String::from("-");
    };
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
