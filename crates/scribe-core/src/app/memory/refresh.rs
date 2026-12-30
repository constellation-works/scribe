//! `scribe memory refresh` / `prepare` / `apply` (2_design.md §15.6, §19.3.5):
//! deterministic preparation and verified, journaled commit for the
//! `scribe-memory-refresh` Orbit job and interactive agents.

use scribe_tools::memory_refresh::{PROFILE_CHARS, bounded};
use scribe_tools::memory_refresh::{PassedItem, ProfileSession};
use scribe_tools::session_distill::MemoryContext;
use scribe_tools::window::PROMPT_MESSAGE_CHARS;
use time::Date;

use super::Error;
use super::verb::MemoryVerbs;
use super::writer::{Caller, NotNow};
use crate::WriteRefusal;
use crate::app::tag::{ConfigReads, config_and_redactor};
use crate::config::voice::ModelUse;
use crate::runtime::{Ctx, PortError};
use crate::store::Stem;

pub use super::verb::{
    ProfileInputs, REFRESH_SESSIONS, REFRESH_SUMMARY_CHARS, REFRESH_VERBATIM_CHARS,
    REFRESH_VERBATIM_SESSIONS, RefreshWritten,
};
pub use scribe_tools::memory_refresh::{
    ApplyRefreshRequest, Basis, PreparedProfileInputs, PreparedRefresh, RefreshCursor,
};

/// Result of `memory apply` / `scribe.memory-refresh-apply`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApplyRefreshOutcome {
    /// The rebuilt profile, milestones, removals and cursor committed.
    Written(RefreshWritten),
    /// A `profile_*` validation refusal when `allow_retry` is true: nothing was
    /// written and the Orbit job may run one conditional retry with `correction`.
    Retry {
        /// Stable `profile_*` refusal code.
        code: &'static str,
        /// Actionable correction for the retry prompt.
        correction: String,
    },
}

/// What `memory prepare` came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Prepared {
    /// The request, or that nothing is new.
    Request(Box<PreparedRefresh>),
    /// A worker writes no profile now, and nothing was prepared.
    NotNow(NotNow),
}

/// Prepare bounded inputs and optimistic [`Basis`] for `scribe_profile_refresh`
/// (2_design.md §19.3.5). Replays any open `memory_journal` first and returns
/// `{nothing_new: true}` when there is nothing to refresh.
///
/// Every free-text input passes the store's redactor before it is bounded,
/// so a configured secret value or credential shape never reaches the model
/// or the run record, even where a bound cuts through it (STD-05 R13, R14).
/// The project label and the user noun are masked too; identifiers, stems
/// and dates are not free text and are left alone. The
/// redactor fails closed: an unset `[redact] env` name refuses the prepare
/// before it reads anything.
///
/// For the plugin's routine there is nothing to do once any provider's
/// summary switch has been set (docs/design/worker/2_design.md §9): the
/// profile is then Scribe's own to write, and nothing is read for Orbit to
/// send. For Scribe's own worker the request is prepared only while its
/// turn stands, the rule of §6 names its provider and a run is due, all
/// decided in the write that reads the inputs.
///
/// # Errors
///
/// [`Error`]: the config, the redactor, or the store.
pub fn prepare<E: PortError>(ctx: &Ctx<'_, E>, by: Caller) -> Result<Prepared, Error<E>> {
    if by == Caller::Routine && ctx.store.read().sessions().summaries_set()? {
        return Ok(Prepared::Request(Box::new(PreparedRefresh::nothing_new())));
    }
    let (config, redactor) = config_and_redactor(ctx, Error::Port)?;
    let now = ctx.clock.now();
    let inputs = match by {
        Caller::Worker(turn) => match ctx.store.profile_inputs_for(now, &redactor, &turn)? {
            Ok(inputs) => inputs,
            Err(not_now) => return Ok(Prepared::NotNow(not_now)),
        },
        Caller::Hand | Caller::Routine => ctx.store.profile_inputs(now, &redactor)?,
    };
    if inputs.nothing_new() {
        return Ok(Prepared::Request(Box::new(PreparedRefresh::nothing_new())));
    }
    let mask = |text: &str| redactor.mask(text);
    let item_ctx = |stem: &Stem, date: Date, title: &str| MemoryContext {
        stem: stem.to_string(),
        date: scribe_store::record::nullable_date::format(date),
        title: mask(title),
    };
    let session_ids = inputs
        .sessions
        .iter()
        .map(|session| session.id.clone())
        .collect();
    let passed_stems = inputs.passed.iter().map(|item| item.stem.clone()).collect();
    let cursor_to = inputs.cursor_to.map(|(at, session)| RefreshCursor {
        at,
        session: session.to_string(),
    });
    let prepared_inputs = PreparedProfileInputs {
        // Mask, then bound the profile and hints sent to the activity
        // (STD-08 R1), so no cut splits a value the redactor would mask.
        profile: bounded(&mask(&inputs.profile), PROFILE_CHARS),
        // The store diffed the masked documents.
        corrections: inputs.corrections,
        hints: inputs
            .hints
            .iter()
            .map(|hint| bounded(&mask(hint), PROMPT_MESSAGE_CHARS))
            .collect(),
        // The store masked each summary, verbatim turn set and preference
        // before cutting it.
        sessions: inputs
            .sessions
            .into_iter()
            .map(|session| ProfileSession {
                title: mask(&session.title),
                project: mask(&session.project),
                ..session
            })
            .collect(),
        now: inputs
            .now
            .iter()
            .map(|item| item_ctx(&item.stem, item.date, &item.title))
            .collect(),
        passed: inputs
            .passed
            .iter()
            .map(|item| PassedItem {
                stem: item.stem.to_string(),
                date: scribe_store::record::nullable_date::format(item.date),
                title: mask(&item.title),
                outcome: item.closed.as_ref().map(|closed| closed.outcome),
            })
            .collect(),
        milestones: inputs
            .milestones
            .iter()
            .map(|milestone| item_ctx(&milestone.stem, milestone.date, &milestone.title))
            .collect(),
        preferences: inputs.preferences,
        user_noun: mask(config.user.noun()),
        instructions: config
            .instructions
            .get(ModelUse::Profile)
            .map(|text| mask(&config.user.fill(text))),
    };
    Ok(Prepared::Request(Box::new(PreparedRefresh {
        nothing_new: false,
        basis: Some(inputs.basis),
        cursor_to,
        session_ids,
        backlog: inputs.backlog,
        passed_stems,
        inputs: Some(prepared_inputs),
    })))
}

/// A `memory apply` request parse failure with credential values masked
/// (STD-05 R13): the redactor over the store config's secret names and
/// credential shapes, as `entry add` masks the same values before they reach
/// output. `serde` type-mismatch errors quote the offending value, so the
/// raw error must never reach stderr or a plugin reply. When the redactor
/// cannot be built (an unreadable config or an unset `[redact] env` name),
/// fail closed to line and column only.
#[must_use]
pub fn masked_parse_error(ctx: &crate::composition::Context, err: &serde_json::Error) -> String {
    match ctx
        .store()
        .read()
        .tags()
        .config()
        .ok()
        .and_then(|config| ctx.redactor(&config).ok())
    {
        Some(redactor) => redactor.mask(&err.to_string()),
        None => format!(
            "invalid JSON at line {} column {}",
            err.line(),
            err.column()
        ),
    }
}

/// Validate and commit a rebuilt profile answer against its prepared [`Basis`]
/// (2_design.md §19.3.5).
///
/// The plugin's routine is refused with `summaries_changed` once any
/// provider's summary switch has been set, and a worker once its turn no
/// longer stands or the rule of §6 no longer names its provider. Both are
/// checked inside the write, so an answer that was out when that changed
/// is not stored.
///
/// # Errors
///
/// [`Error`]: `memory_changed`, `summaries_changed`, a `profile_*` refusal
/// (when `allow_retry` is false), the config, the redactor, or the store.
pub fn apply<E: PortError>(
    ctx: &Ctx<'_, E>,
    request: &ApplyRefreshRequest,
    by: Caller,
) -> Result<ApplyRefreshOutcome, Error<E>> {
    let (config, redactor) = config_and_redactor(ctx, Error::Port)?;
    let now = ctx.clock.now();
    let guard = super::rule::Guard::new(
        ctx.locale.user_names(&config, None),
        ctx.locale.local_offset(now),
    );
    match ctx
        .store
        .write_refresh_prepared(request, &redactor, &guard, now, by)
    {
        Ok(written) => Ok(ApplyRefreshOutcome::Written(written)),
        Err(err) => {
            if request.allow_retry
                && let Some((code, correction)) = retry_correction(&err)
            {
                return Ok(ApplyRefreshOutcome::Retry { code, correction });
            }
            Err(Error::Core(err))
        }
    }
}

/// Deterministic `scribe memory refresh` (2_design.md §19.3.5, §19.4): replays
/// any open `memory_journal` and archives legacy format-24 items; succeeds with
/// nothing new when no model step is needed, and otherwise directs the caller
/// to `orbit run job scribe-memory-refresh` (or `prepare`/`apply`).
///
/// # Errors
///
/// [`Error::NeedsOrbit`] when sessions, hand edits or passed `now` items need
/// a model rebuild, or a store error.
pub fn refresh_deterministic<E: PortError>(ctx: &Ctx<'_, E>) -> Result<(), Error<E>> {
    check_deterministic(ctx, &due(ctx)?)
}

/// What a deterministic refresh found to rebuild. It replays any open
/// `memory_journal` first, as [`prepare`] does, but only counts the inputs
/// and sends nothing, so it needs no configured `[redact] env` value.
pub(super) fn due<E: PortError>(ctx: &Ctx<'_, E>) -> Result<ProfileInputs, Error<E>> {
    Ok(ctx
        .store
        .profile_inputs(ctx.clock.now(), &crate::Redactor::default())?)
}

pub(super) fn check_deterministic<E: PortError>(
    ctx: &Ctx<'_, E>,
    inputs: &ProfileInputs,
) -> Result<(), Error<E>> {
    if inputs.nothing_new() {
        return Ok(());
    }
    Err(Error::NeedsOrbit {
        sessions: inputs.sessions.len(),
        corrections: inputs.corrections.is_some(),
        passed: inputs.passed.len(),
        // Once a provider's summary switch has been set, Orbit's job
        // answers that there is nothing to do ([`prepare`]).
        switched: ctx.store.read().sessions().summaries_set()?,
    })
}

fn retry_correction(err: &crate::Error) -> Option<(&'static str, String)> {
    let crate::Error::AgentWrite { kind, .. } = err else {
        return None;
    };
    let correction = match kind {
        WriteRefusal::ProfileShape => format!(
            "Your previous answer was refused (profile_shape): the whole profile must have exactly the seven '## ' headings in order ({}) with nothing before the first heading.",
            scribe_tools::memory_refresh::HEADINGS.join(", ")
        ),
        WriteRefusal::ProfilePinned => String::from(
            "Your previous answer was refused (profile_pinned): copy the Pinned section byte for byte from the input profile without adding, removing or editing any line.",
        ),
        WriteRefusal::ProfileTooLong => format!(
            "Your previous answer was refused (profile_too_long): shorten the profile to at most {} characters in all while keeping all seven headings and Pinned intact.",
            scribe_tools::memory_refresh::PROFILE_CHARS
        ),
        WriteRefusal::ProfileUnknownLink => String::from(
            "Your previous answer was refused (profile_unknown_link): remove or fix any <tag>-<n> reference that is not an existing entry id in the supplied preferences list.",
        ),
        WriteRefusal::ProfileSensitive => String::from(
            "Your previous answer was refused (profile_sensitive): remove any credential, financial detail or sensitive-event wording outside Pinned and from every milestone.",
        ),
        WriteRefusal::ProfileNamed => String::from(
            "Your previous answer was refused (profile_named): write the user as 'the user' and never by a personal name, in every section except Pinned and in every milestone, and have each milestone's text say 'the user'.",
        ),
        WriteRefusal::ProfileMilestone => format!(
            "Your previous answer was refused (profile_milestone): every milestone must have a valid YYYY-MM-DD date within bounds, a non-empty title (<= {} chars), non-empty text (<= {} chars), and any non-null `now` must match a stem in passed_now.",
            crate::store::TITLE_CHARS,
            crate::store::TEXT_CHARS,
        ),
        WriteRefusal::GroupNotFound
        | WriteRefusal::GroupMembership
        | WriteRefusal::GroupEvidenceChanged
        | WriteRefusal::GroupHandoffConflict
        | WriteRefusal::SeatOccupied
        | WriteRefusal::UserOnly
        | WriteRefusal::ReservedAuthor
        | WriteRefusal::InvalidText
        | WriteRefusal::InvalidTopics
        | WriteRefusal::TagNotFound
        | WriteRefusal::TagConflict
        | WriteRefusal::TagConfigured
        | WriteRefusal::ProposalInvalid
        | WriteRefusal::ProposalSettled
        | WriteRefusal::ProposalNotAgent
        | WriteRefusal::EntryNotActive
        | WriteRefusal::EntryNotFound
        | WriteRefusal::ProposalNotFound
        | WriteRefusal::IdAmbiguous
        | WriteRefusal::InvalidId
        | WriteRefusal::QuoteRequired
        | WriteRefusal::QuoteNotFound
        | WriteRefusal::NotActionTag
        | WriteRefusal::CancelWindow
        | WriteRefusal::EvidenceRequired
        | WriteRefusal::FindingCap
        | WriteRefusal::InstructionNotFound
        | WriteRefusal::InstructionStale
        | WriteRefusal::InstructionMismatch
        | WriteRefusal::NotInteractive
        | WriteRefusal::AlreadyCovered
        | WriteRefusal::MemoryNotFound
        | WriteRefusal::MemoryNotNow
        | WriteRefusal::MemoryChanged
        | WriteRefusal::ProfileEdited
        | WriteRefusal::RevisionNotFound
        | WriteRefusal::MigrateBlocked
        | WriteRefusal::ExportTargetExists
        | WriteRefusal::SessionForgotten
        | WriteRefusal::HandoffShape
        | WriteRefusal::HandoffTooLong
        | WriteRefusal::HandoffSession
        | WriteRefusal::NotMemoryTag
        | WriteRefusal::NeedsRedaction
        | WriteRefusal::NotAgentNote
        | WriteRefusal::DecidedByRequired
        | WriteRefusal::AskedByRequired
        | WriteRefusal::RecordFields
        | WriteRefusal::InvalidOptions
        | WriteRefusal::InvalidRecommendation
        | WriteRefusal::RecommendationWhy
        | WriteRefusal::RecordRequired
        | WriteRefusal::DecisionTooLong
        | WriteRefusal::DecisionSession
        | WriteRefusal::DecisionQuoteNotAllowed
        | WriteRefusal::RationaleNotAllowed
        | WriteRefusal::RationaleRequired
        | WriteRefusal::InvalidSettles
        | WriteRefusal::InvalidSupersedes
        | WriteRefusal::SupersedeUserDecision
        | WriteRefusal::NotOpenItem
        | WriteRefusal::ItemSettled
        | WriteRefusal::NotAnswered
        | WriteRefusal::InvalidDecision => return None,
    };
    Some((kind.code(), correction))
}
