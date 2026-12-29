//! SessionStart (ORB-27707 step 3c) reports open proposals and unpicked
//! actions to the user.
//! An interactive session also receives the ordinary brief
//! ([`crate::app::brief`]) after the rest of [`run`]'s context. A clear
//! with a continue handoff restores it before the brief (§16.7). On other
//! starts the same-project reminder is advisory and changes no switch.

use std::collections::BTreeMap;
use std::path::Path;
use time::OffsetDateTime;

use super::continuation;
use super::reply::HookReply;
use crate::app::brief;
use crate::app::group;
use crate::app::group::SeatStart;
use crate::app::session::{self, ClearedPredecessor};
use crate::app::tag::ConfigReads;
use crate::runtime::audit::HookOutcome;
use crate::runtime::{Ctx, PortError, TranscriptState};
use crate::{ProposalState, Provider, SessionFilter, SessionId, TagName};

/// The hook event this runs for.
const EVENT: &str = "SessionStart";

/// How recently a session record must have been updated to count as the
/// one a new session may continue. A day covers a same-day resume and a
/// next-morning continuation, and stays quiet about older work.
const RECENT_SECS: i64 = 24 * 60 * 60;

/// The most predecessors the continuation line names; the rest stay behind
/// `scribe session list`.
const MAX_CHOICES: usize = 6;

/// The longest title the continuation line shows, in characters.
const TITLE_CHARS: usize = 60;

/// What `SessionStart` runs on: its parsed payload.
pub struct SessionStartInput<'i> {
    /// The session.
    pub session: &'i SessionId,
    /// Its transcript, when the payload names one.
    pub transcript_path: Option<&'i Path>,
    /// Why the session started (`startup`, `clear`, `resume`, ...).
    pub source: Option<&'i str>,
    /// The working directory, when the harness sends one.
    pub cwd: Option<&'i str>,
    /// Whether this runs under an interactive Claude Code session.
    pub interactive: bool,
    /// The provider whose hook this is.
    pub provider: Provider,
}

/// What a session's group seat at its start adds to the hook's reply.
#[derive(Debug, Default)]
pub struct SeatReply {
    /// For the agent.
    pub context: Option<String>,
    /// For the user.
    pub message: Option<String>,
    /// For the audit log.
    pub outcomes: Vec<HookOutcome>,
}

/// Where a recorded session sat in a group: its seat, role and group.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    /// Group id (`g-<n>`).
    group: String,
    /// Seat name within the group.
    seat: String,
    /// The seat's role label, possibly empty.
    role: String,
}

/// One recorded session the new one may continue.
struct Choice {
    id: SessionId,
    title: String,
    updated: OffsetDateTime,
    place: Option<Place>,
}

/// Run the hook on its parsed payload. The reply's context is the
/// restored handoff and the seat; the CLI appends the brief.
#[must_use]
pub fn run<E: PortError>(ctx: &Ctx<'_, E>, input: &SessionStartInput<'_>) -> HookReply {
    let SessionStartInput {
        session,
        transcript_path,
        source,
        cwd,
        interactive,
        provider,
    } = *input;
    let session = session.clone();
    let open = match ctx.store.read().proposals().all() {
        Ok(proposals) => proposals
            .iter()
            .filter(|proposal| proposal.state == ProposalState::Open)
            .count(),
        Err(err) => {
            tracing::warn!(%err, "cannot read the proposals; not reporting them");
            0
        }
    };
    let proposals = match open {
        0 => None,
        1 => Some(String::from(
            "scribe: 1 proposal to review — scribe proposal list",
        )),
        count => Some(format!(
            "scribe: {count} proposals to review — scribe proposal list"
        )),
    };
    let items = match ctx.store.read().entries().list(&crate::EntryFilter {
        tag: crate::entry::OPEN_ITEM_TAG.parse().ok(),
        status: Some(crate::EntryStatus::Active),
        ..crate::EntryFilter::default()
    }) {
        Ok(listed) => {
            let count = brief::open_items(&listed.listing.items, None, &Default::default()).len();
            (count > 0).then(|| {
                format!(
                    "scribe: {count} open {} for you",
                    if count == 1 { "item" } else { "items" }
                )
            })
        }
        Err(err) => {
            tracing::warn!(%err, "cannot read open items; not reporting them");
            None
        }
    };
    let stuck = match stuck_actions(&ctx.store.read(), ctx.clock.now()) {
        Ok(counts) => stuck_line(&counts),
        Err(err) => {
            tracing::warn!(%err, "cannot read the action entries; not reporting them");
            None
        }
    };
    let start_ancestry = interactive
        && provider == Provider::ClaudeCode
        && matches!(source, None | Some("startup" | "clear"));
    let missing = start_ancestry
        && transcript_path.is_some_and(|path| {
            matches!(
                ctx.transcripts.check(provider, path, &session),
                Ok(TranscriptState::Missing)
            )
        });
    // A marker that cannot be recorded is reported, not fatal: the start
    // still prints its brief, memory, proposals and handoff.
    let deferral = missing.then(|| group::defer_ancestry(ctx.store, &session));
    if let Some(Err(err)) = &deferral {
        tracing::warn!(%err, "cannot record the deferred ancestry check");
    }
    let predecessor = if start_ancestry && !missing {
        session::cleared_predecessor(ctx, provider, transcript_path, &session)
    } else {
        ClearedPredecessor::None
    };
    let baseline = if provider == Provider::Antigravity {
        transcript_path.and_then(|path| antigravity_baseline(ctx, &session, path))
    } else {
        None
    };
    let refresh = continuation::at_start(ctx, &session, &predecessor, provider);
    let (continuation, handoff, mut outcomes) = match refresh {
        Some(reply) => (reply.message, reply.context, reply.outcomes),
        None => {
            let reminder = (source != Some("clear"))
                .then(|| continuation_line(ctx, &session, cwd, provider))
                .flatten();
            (reminder, None, Vec::new())
        }
    };
    outcomes.extend(baseline);
    if matches!(deferral, Some(Ok(true))) {
        outcomes.push(HookOutcome {
            target: Some(format!("session:{session}")),
            error_code: None,
        });
    }
    let seat = match deferral {
        Some(Ok(_)) => SeatReply {
            context: Some(
                "scribe: transcript not written yet; ancestry checked at the first prompt".into(),
            ),
            ..SeatReply::default()
        },
        Some(Err(err)) => deferral_failure(&session, &err),
        None if start_ancestry => seat_at_start(ctx, &session, &predecessor),
        None => SeatReply::default(),
    };
    outcomes.extend(seat.outcomes);
    let lines: Vec<String> = proposals
        .into_iter()
        .chain(items)
        .chain(stuck)
        .chain(continuation)
        .chain(seat.message)
        .collect();
    let message = (!lines.is_empty()).then(|| lines.join("\n"));
    let brief = interactive
        .then(|| brief::at_start(ctx, provider, &session, cwd))
        .flatten();
    let context_parts: Vec<String> = handoff
        .into_iter()
        .chain(seat.context)
        .chain(brief)
        .collect();
    let context = (!context_parts.is_empty()).then(|| context_parts.join("\n\n"));
    HookReply {
        event: EVENT,
        message,
        context,
        block: None,
        outcomes,
    }
}

/// Anchor a new Antigravity session without replaying existing history.
fn antigravity_baseline<E: PortError>(
    ctx: &Ctx<'_, E>,
    session: &SessionId,
    path: &Path,
) -> Option<HookOutcome> {
    let result = (|| -> Result<bool, String> {
        let _ingestion = ctx
            .store
            .lock_codex_ingestion(session)
            .map_err(|err| err.to_string())?;
        let state = ctx
            .store
            .read()
            .sessions()
            .control()
            .map_err(|err| err.to_string())?;
        if state.codex_cursors.contains_key(session)
            || state
                .sessions
                .get(session)
                .is_some_and(|control| control.provider != Provider::Antigravity)
        {
            return Ok(false);
        }
        let bytes = ctx
            .transcripts
            .read_checked(Provider::Antigravity, path, session)
            .map_err(|err| format!("{err:?}"))?;
        let cursor = match bytes {
            None => String::new(),
            // The last typed input, also one kept without standing: what
            // stands before this session start is never replayed.
            Some(bytes) => crate::transcript::antigravity::read(&bytes)?
                .inputs()
                .last()
                .map_or_else(String::new, |input| input.id().to_owned()),
        };
        ctx.store
            .write(|tx| {
                tx.sessions().change_control(|state| {
                    state.codex_cursors.entry(session.clone()).or_insert(cursor);
                })
            })
            .map_err(|err| err.to_string())?;
        Ok(true)
    })();
    match result {
        Ok(true) => Some(HookOutcome {
            target: Some(format!("session:{session}")),
            error_code: None,
        }),
        Ok(false) => None,
        Err(err) => {
            tracing::warn!(%err, "cannot anchor Antigravity ingestion cursor");
            None
        }
    }
}

/// The reply when the deferred check could not be recorded. No marker exists,
/// so the first prompt will not check this start's predecessor; no seat is
/// inherited here.
fn deferral_failure(child: &SessionId, err: &crate::Error) -> SeatReply {
    SeatReply {
        context: Some(format!(
            "scribe: could not record the deferred ancestry check ({err}) — re-run `scribe group join` if your brief names a group"
        )),
        message: Some(format!(
            "scribe: could not record the deferred ancestry check — {err}"
        )),
        outcomes: vec![HookOutcome {
            target: Some(format!("session:{child}")),
            error_code: Some(err.code()),
        }],
    }
}

/// Seat `child` at its start: keep the membership it has, or continue its one
/// cleared predecessor's, and say which, and what is saved from then on. The
/// seat and role are stated on one line, so a role stored before roles were bounded cannot add a line.
#[must_use]
pub fn seat_at_start<E>(
    ctx: &Ctx<'_, E>,
    child: &SessionId,
    predecessor: &ClearedPredecessor,
) -> SeatReply {
    let parent = match predecessor {
        ClearedPredecessor::One(parent) => Some(parent),
        ClearedPredecessor::None | ClearedPredecessor::Multiple(_) => None,
    };
    match group::inherit_seat(ctx.store, child, parent) {
        Ok(SeatStart::NoOpenGroups) => SeatReply::default(),
        Ok(SeatStart::AlreadySeated(hold)) => SeatReply {
            context: Some(format!(
                "scribe: session {child} holds seat {} ({}) in {}",
                one_line(&hold.seat),
                one_line(&hold.role),
                hold.group
            )),
            message: None,
            outcomes: Vec::new(),
        },
        Ok(SeatStart::Replaced) => SeatReply {
            context: Some(format!(
                "scribe: session {child} was replaced on its group seat and holds none now; \
                 nothing inherited, and its typed messages are not saved to a group"
            )),
            message: None,
            outcomes: Vec::new(),
        },
        Ok(SeatStart::Inherited { hold, from }) => SeatReply {
            context: Some(format!(
                "scribe: session {child} holds seat {} ({}) in {} (inherited from {from})\n\
                 scribe: typed messages here are saved to {} from now until \
                 `scribe group leave` runs here or the group closes; earlier ones here were not \
                 added, and {from} saves no more there",
                one_line(&hold.seat),
                one_line(&hold.role),
                hold.group,
                hold.group
            )),
            message: None,
            outcomes: vec![HookOutcome {
                target: Some(hold.group),
                error_code: None,
            }],
        },
        Ok(SeatStart::Unjoined) => {
            let reason = match predecessor {
                ClearedPredecessor::None => {
                    "scribe: no predecessor line in this transcript; no group seat was inherited — re-run `scribe group join` if your brief names a group"
                        .to_owned()
                }
                ClearedPredecessor::One(parent) => format!(
                    "scribe: predecessor {parent} holds no open group seat; nothing inherited — re-run `scribe group join` if your brief names a group"
                ),
                ClearedPredecessor::Multiple(_) => {
                    "scribe: multiple cleared predecessors in this transcript; no group seat was inherited — re-run `scribe group join` if your brief names a group"
                        .to_owned()
                }
            };
            SeatReply {
                context: Some(reason),
                message: None,
                outcomes: Vec::new(),
            }
        }
        Err(err) => {
            tracing::warn!(%err, "cannot inherit group seat");
            SeatReply {
                context: Some(format!(
                    "scribe: could not inherit group seat ({err}) — re-run `scribe group join` if your brief names a group"
                )),
                message: Some(format!("scribe: could not inherit group seat — {err}")),
                outcomes: vec![HookOutcome {
                    target: Some(format!("session:{child}")),
                    error_code: Some(err.code()),
                }],
            }
        }
    }
}

/// The continuation line, or `None` when this session should not be reminded.
///
/// Only active records in the project within [`RECENT_SECS`] are suggested.
/// A session whose switch is on, or that already has a record, is already
/// opted in. Each choice carries its title and, when the group records know
/// it, its seat role; the starting session's own open seat, when it holds
/// one, puts the same seat and role first. The selector shown is the one
/// `/scribe on --from` resolves: a short name when it resolves to the choice,
/// otherwise the full provider id. The line only suggests; it enables nothing.
/// No `cwd`, no such record, or a store that cannot be listed: nothing.
pub(super) fn continuation_line<E: PortError>(
    ctx: &Ctx<'_, E>,
    session: &SessionId,
    cwd: Option<&str>,
    provider: Provider,
) -> Option<String> {
    let cwd = cwd.filter(|cwd| !cwd.trim().is_empty())?;
    let project = ctx.transcripts.project_of(Path::new(cwd));
    let listed = match crate::app::session::list_sessions(
        &ctx.store.read(),
        &SessionFilter {
            include_inactive: true,
            ..SessionFilter::default()
        },
        None,
    ) {
        Ok(listed) => listed,
        Err(err) => {
            tracing::warn!(%err, "cannot read the sessions; not suggesting a continuation");
            return None;
        }
    };
    if listed
        .control
        .get(session)
        .is_some_and(|control| control.on)
        || listed
            .listing
            .items
            .iter()
            .any(|record| &record.id == session)
    {
        return None;
    }
    let now = ctx.clock.now();
    let places = places(ctx);
    let own = current_open_place(ctx, session);
    let mut choices: Vec<Choice> = listed
        .listing
        .items
        .into_iter()
        .filter(|record| record.active && record.project == project && recent(now, record.updated))
        .map(|record| {
            let place = places.get(&record.id).cloned();
            Choice {
                id: record.id,
                title: record.title,
                updated: record.updated,
                place,
            }
        })
        .collect();
    if choices.is_empty() {
        return None;
    }
    let same_seat = |choice: &Choice| {
        own.as_ref().is_some_and(|own| {
            choice
                .place
                .as_ref()
                .is_some_and(|place| place.group == own.group && place.seat == own.seat)
        })
    };
    let same_role = |choice: &Choice| {
        own.as_ref().is_some_and(|own| {
            !own.role.is_empty()
                && choice
                    .place
                    .as_ref()
                    .is_some_and(|place| place.role == own.role)
        })
    };
    choices.sort_by_key(|choice| {
        (
            !same_seat(choice),
            !same_role(choice),
            std::cmp::Reverse(choice.updated),
        )
    });
    let (shorts, resolver) = crate::app::brief::shorts_with_resolver(
        ctx,
        provider,
        choices.iter().map(|choice| choice.id.to_string()).collect(),
    );
    let describe = |choice: &Choice| {
        let short = shorts.display(choice.id.as_str());
        let id = short
            .parse::<SessionId>()
            .ok()
            .and_then(|selector| resolver.as_ref()?.resolve(&selector).ok().flatten())
            .filter(|resolved| resolved == &choice.id)
            .map_or(choice.id.as_str(), |_| short);
        let title = title_text(&choice.title);
        let mut notes: Vec<String> = Vec::new();
        if let Some(place) = &choice.place {
            let role = one_line(&place.role);
            notes.push(if role.is_empty() {
                one_line(&place.seat)
            } else {
                role
            });
            notes.push(one_line(&place.group));
        }
        if same_seat(choice) {
            notes.push(String::from("same seat"));
        } else if same_role(choice) {
            notes.push(String::from("same role"));
        }
        let notes = if notes.is_empty() {
            String::new()
        } else {
            format!(" ({})", notes.join(", "))
        };
        (id.to_owned(), format!("{id} {title}{notes}"))
    };
    if let [choice] = choices.as_slice() {
        let (id, text) = describe(choice);
        return Some(format!(
            "scribe: this may continue {text} (recorded) — type /scribe on --from {id} to keep recording"
        ));
    }
    let total = choices.len();
    let mut out = String::from(
        "scribe: possible recorded predecessors — type /scribe on --from <id> to choose one:",
    );
    for choice in choices.iter().take(MAX_CHOICES) {
        out.push_str("\n- ");
        out.push_str(&describe(choice).1);
    }
    if total > MAX_CHOICES {
        out.push_str(&format!(
            "\n- (+{} more: scribe session list)",
            total - MAX_CHOICES
        ));
    }
    Some(out)
}

/// The open seat the starting session holds now, if any. A replaced member
/// keeps its chain row but holds nothing, so its old seat gives no priority.
/// The authoritative rule is the newest chain position (the open-seat holder
/// check the seat notice uses); the candidate labels in `places` stay
/// historical.
fn current_open_place<E: PortError>(ctx: &Ctx<'_, E>, session: &SessionId) -> Option<Place> {
    match ctx
        .store
        .read()
        .groups()
        .read_rows(|rows| rows.newest_open_seat(session))
    {
        Ok(Some((group, seat, role, _))) => Some(Place {
            group: format!("g-{group}"),
            seat,
            role,
        }),
        Ok(None) => None,
        Err(err) => {
            tracing::warn!(%err, "cannot read the held seat; suggesting without seat priority");
            None
        }
    }
}

/// The seat each grouped session sat in, open groups first. Labels stay
/// historical so a replaced member still names its old seat and role; ranking
/// uses `current_open_place`, not this map. A store that cannot be read
/// names no roles; the suggestion still stands.
fn places<E: PortError>(ctx: &Ctx<'_, E>) -> BTreeMap<SessionId, Place> {
    let mut groups = match ctx.store.read().groups().all() {
        Ok(groups) => groups,
        Err(err) => {
            tracing::warn!(%err, "cannot read the groups; naming no roles");
            return BTreeMap::new();
        }
    };
    groups.sort_by_key(|group| group.closed.is_some());
    let mut places = BTreeMap::new();
    for group in groups {
        for seat in &group.seats {
            for transcript in &seat.transcripts {
                places.entry(transcript.clone()).or_insert_with(|| Place {
                    group: group.id.clone(),
                    seat: seat.name.clone(),
                    role: seat.role.clone(),
                });
            }
        }
    }
    places
}

/// A record's title on one line, without control characters and cut at
/// [`TITLE_CHARS`] with `…` last, quoted; `(untitled)` when it has none.
fn title_text(title: &str) -> String {
    let line = title
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect::<String>();
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        return String::from("(untitled)");
    }
    if line.chars().count() > TITLE_CHARS {
        let mut cut: String = line.chars().take(TITLE_CHARS - 1).collect();
        cut.push('…');
        return format!("\"{cut}\"");
    }
    format!("\"{line}\"")
}

/// A seat, role or group label on one line, without control characters.
/// Control characters become spaces and whitespace runs collapse, so one
/// choice stays one line. Empty stays empty and the caller falls back to
/// the seat.
fn one_line(text: &str) -> String {
    text.chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether `updated` is within [`RECENT_SECS`] of `now`. A record stamped
/// after `now` still counts: the clock moved, and the session was just written.
fn recent(now: OffsetDateTime, updated: OffsetDateTime) -> bool {
    now.unix_timestamp()
        .saturating_sub(updated.unix_timestamp())
        <= RECENT_SECS
}

/// The stuck-entries line, or `None` when there are none.
/// Active action entries older than [`crate::app::entry::STUCK_AFTER`] at
/// `now` with no pickup, counted per tag. Reads only.
fn stuck_actions(
    read: &crate::Snapshot<'_>,
    now: time::OffsetDateTime,
) -> crate::Result<BTreeMap<TagName, usize>> {
    if !read.exists()? {
        return Ok(BTreeMap::new());
    }
    let config = read.tags().config()?;
    let (entries, _) = read.entries().all()?;
    Ok(crate::app::entry::stuck(
        &entries,
        &config.tags,
        &read.pickups().all()?,
        now,
    ))
}

fn stuck_line(counts: &BTreeMap<TagName, usize>) -> Option<String> {
    let total: usize = counts.values().sum();
    if total == 0 {
        return None;
    }
    let hours = crate::app::entry::STUCK_AFTER.whole_hours();
    let age = if hours == 1 {
        String::from("1 hour")
    } else {
        format!("{hours} hours")
    };
    let per_tag: Vec<String> = counts
        .iter()
        .map(|(tag, count)| format!("{tag} {count}"))
        .collect();
    let noun = if total == 1 { "entry" } else { "entries" };
    Some(format!(
        "scribe: {total} action {noun} not picked up after {age} ({}) — scribe entry list --tag <tag> --status active",
        per_tag.join(", ")
    ))
}
