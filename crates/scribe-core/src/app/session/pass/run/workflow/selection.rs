//! The first prepare's automatic selection and model-free transcript probes.

use scribe_tools::transcript::Message;
use scribe_tools::window;
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroI64;

use super::Cursor;
use crate::app::session::control;
use crate::runtime::{Ctx, PortError, Unreadable};
use crate::{Provider, SessionControl, SessionId, SessionRecord, SessionStatus};

/// At most this many unmarked sessions get a tail probe per queue in one job
/// run (crewed and uncrewed queues each, up to 128 combined).
const MAX_TAIL_PROBES: usize = 64;

#[derive(Clone, Copy)]
pub(super) enum ProbeMode {
    Preview,
    Advance,
}

/// Which providers' sessions an automatic selection takes.
pub(super) struct Providers<'a> {
    /// The providers whose chats are this caller's to summarise now. The
    /// others' sessions are left out whole.
    pub(super) ours: &'a [Provider],
    /// The providers that have a crew, when windows are bound to their
    /// transcript's provider. The others' sessions wait.
    pub(super) bound: Option<&'a [Provider]>,
}

struct Probe<'a> {
    id: &'a SessionId,
    switch: &'a SessionControl,
    record: Option<&'a SessionRecord>,
    number: NonZeroI64,
}

pub(super) fn automatic<E: PortError>(
    ctx: &Ctx<'_, E>,
    max: usize,
    mode: ProbeMode,
    providers: Providers<'_>,
    cursor: &mut Cursor,
) -> crate::Result<()> {
    let Providers { ours, bound } = providers;
    let loaded = ctx.store.read().sessions().loaded()?;
    let records: BTreeMap<_, _> = loaded
        .records
        .iter()
        .map(|record| (&record.id, record))
        .collect();
    let skipped: BTreeSet<_> = loaded
        .skipped
        .iter()
        .filter_map(|(id, _)| id.as_ref())
        .collect();
    // An ended session that stopped waiting for its transcript is at rest
    // until a hook marks it due, a pass by hand reads it or its switch is
    // turned on again: it is not probed, which would warn of its missing
    // transcript in every run.
    let unread = ctx.store.read().sessions().unread()?;
    let rested = |id: &SessionId, switch: &SessionControl| {
        unread
            .get(id)
            .is_some_and(|kept| control::unread_end(switch, kept).is_some())
    };
    let now = ctx.clock.now();
    let priority = |id, switch: &SessionControl, record: Option<&SessionRecord>| {
        (record.map(|record| record.updated).or(switch.since), id)
    };
    let mut ready = Vec::new();
    let mut probes = Vec::new();
    // Sessions of a provider with no crew: counted only when due.
    let mut waiting = Vec::new();
    for (id, switch) in &loaded.control.sessions {
        if !switch.on || loaded.forgotten.contains_key(id) || !ours.contains(&switch.provider) {
            continue;
        }
        let record = records.get(id).copied();
        if !switch.due && (switch.final_pass || is_final(record) || rested(id, switch)) {
            continue;
        }
        // Bound to providers: a session whose provider has no crew waits,
        // counted as remaining only when due, and never holds the others back.
        let uncrewed = bound.is_some_and(|providers| !providers.contains(&switch.provider));
        if uncrewed && switch.due {
            cursor.remaining += 1;
            continue;
        }
        if !uncrewed && switch.retry_after.is_some_and(|at| now < at) {
            cursor.remaining += 1;
        } else if !uncrewed && switch.due {
            ready.push(priority(id, switch, record));
        } else if max != 0 {
            if skipped.contains(id) {
                report_probe_skip(id, "store_corrupt");
                continue;
            }
            if let Some(number) = loaded
                .numbers
                .get(id)
                .and_then(|number| i64::try_from(number.get()).ok())
                .and_then(NonZeroI64::new)
            {
                let probe = Probe {
                    id,
                    switch,
                    record,
                    number,
                };
                if uncrewed {
                    waiting.push(probe);
                } else {
                    probes.push(probe);
                }
            }
        }
    }

    let mut advance = None;
    if probes.len() > MAX_TAIL_PROBES {
        let previous = ctx.store.read().sessions().pass_scan_after()?;
        // Wrapping by short id gives each session a turn even if the first
        // batch contains only caught-up sessions or unavailable files.
        probes.sort_unstable_by_key(|probe| (Some(probe.number) <= previous, probe.number));
        probes.truncate(MAX_TAIL_PROBES);
        advance = probes.last().map(|probe| (previous, probe.number));
    }

    ready.extend(
        probe_due(ctx, &probes)
            .into_iter()
            .map(|probe| priority(probe.id, probe.switch, probe.record)),
    );
    if let (ProbeMode::Advance, Some((previous, through))) = (mode, advance) {
        ctx.store
            .write(|tx| tx.sessions().advance_pass_scan(previous, through))?;
    }

    // The uncrewed sessions are probed apart, so they never use the crewed
    // sessions' probe budget or move their scan cursor.
    let mut waiting_advance = None;
    if waiting.len() > MAX_TAIL_PROBES {
        let previous = ctx.store.read().sessions().pass_waiting_scan_after()?;
        waiting.sort_unstable_by_key(|probe| (Some(probe.number) <= previous, probe.number));
        waiting.truncate(MAX_TAIL_PROBES);
        waiting_advance = waiting.last().map(|probe| (previous, probe.number));
    }
    cursor.remaining += probe_due(ctx, &waiting).len();
    if let (ProbeMode::Advance, Some((previous, through))) = (mode, waiting_advance) {
        ctx.store
            .write(|tx| tx.sessions().advance_pass_waiting_scan(previous, through))?;
    }

    ready.sort_unstable();
    cursor.remaining += ready.len().saturating_sub(max);
    cursor.sessions = ready
        .into_iter()
        .take(max)
        .map(|(_, id)| id.clone())
        .collect();
    Ok(())
}

pub(super) fn is_final(record: Option<&SessionRecord>) -> bool {
    record.is_some_and(|record| record.status == SessionStatus::Final)
}

fn probe_due<'a, E: PortError>(ctx: &Ctx<'_, E>, probes: &'a [Probe<'a>]) -> Vec<&'a Probe<'a>> {
    let mut due = Vec::new();
    for provider in Provider::ALL {
        let mut same_provider = probes
            .iter()
            .filter(|probe| probe.switch.provider == provider);
        let Some(first) = same_provider.next() else {
            continue;
        };
        // Antigravity has a direct per-id path. Claude and Codex share one
        // directory walk for this batch instead of walking once per probe; a
        // failed walk (a cap, a read error) would fail for every probe alike,
        // so it skips the provider rather than repeating the walk per session.
        let listing = if provider == Provider::Antigravity {
            None
        } else {
            match ctx.transcripts.listed(provider) {
                Ok(found) => Some((
                    found
                        .refused
                        .into_iter()
                        .chain(found.files)
                        .collect::<BTreeMap<_, _>>(),
                    found.ambiguous,
                )),
                Err(err) => {
                    tracing::warn!(
                        %provider,
                        error_code = err.code(),
                        "session pass catch-up could not list transcripts; skipping the provider"
                    );
                    continue;
                }
            }
        };
        for probe in std::iter::once(first).chain(same_provider) {
            let path = match &listing {
                Some((_, ambiguous)) if ambiguous.contains(probe.id) => {
                    report_probe_skip(probe.id, "ambiguous_transcript");
                    continue;
                }
                Some((paths, _)) => paths.get(probe.id).cloned(),
                None => match ctx.transcripts.locate_own(provider, probe.id) {
                    Ok(path) => path,
                    Err(err) => {
                        report_probe_skip(probe.id, err.code());
                        continue;
                    }
                },
            };
            let tail = path.as_deref().map_or(Ok(None), |path| {
                ctx.transcripts.read_tail(provider, path, probe.id)
            });
            match tail {
                Ok(Some(messages)) => {
                    if has_unscribed_tail(messages, probe.record) {
                        due.push(probe);
                    }
                }
                Ok(None) => report_probe_skip(probe.id, "transcript_missing"),
                Err(Unreadable::Refused(_)) => report_probe_skip(probe.id, "provenance_failed"),
                Err(Unreadable::Io(_)) => report_probe_skip(probe.id, "io_error"),
            }
        }
    }
    due
}

fn has_unscribed_tail(mut messages: Vec<Message>, record: Option<&SessionRecord>) -> bool {
    if let Some((record, through)) = record.and_then(|record| {
        record
            .scribed_through
            .as_ref()
            .map(|through| (record, through))
    }) {
        if let Some(at) = messages.iter().position(|message| &message.uuid == through) {
            return !window::conversation(&messages[at + 1..]).is_empty();
        }
        let through_at = record
            .log
            .last()
            .map_or(record.updated, |segment| segment.to);
        messages.retain(|message| message.at > through_at);
    }
    !window::conversation(&messages).is_empty()
}

pub(super) fn report_probe_skip(id: &SessionId, error_code: &str) {
    tracing::warn!(session = %id, error_code, "session pass catch-up skipped the transcript");
}
