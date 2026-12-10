//! Payloads and rendering for `scribe memory`.

use cw_cli::{Column, Mode, Table};
use serde::Serialize;
use std::fmt::{self, Write as _};
use std::io::Write;
use time::OffsetDateTime;

use super::common::console::{Sink, notice};
use super::common::detail::{Detail, emit_detail, field, or_none};
use super::common::record::{OriginPayload, Timestamp, origin_text};
use super::common::table::{Cell, Result, cut, left, one_line, plain_line, table, yes_no};

/// One memory file (`memory show <id>`, and the writes on one;
/// docs/design/0-scribe/specs/output-contract.md). Field names are a
/// contract.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct MemoryPayload {
    /// `profile`, `portrait`, or the file stem of a `now` item or milestone.
    pub(crate) id: String,
    /// `profile`, `portrait`, `now` or `milestone`.
    pub(crate) kind: &'static str,
    /// The event date or deadline, `YYYY-MM-DD`; `null` for the profile and
    /// the portrait.
    pub(crate) date: Option<String>,
    /// `now` only: `deadline`, `event` or `plan`; `null` otherwise.
    pub(crate) now_kind: Option<&'static str>,
    /// The title; `null` for the profile and the portrait.
    pub(crate) title: Option<String>,
    /// The prose, or the whole profile or portrait file.
    pub(crate) text: String,
    /// The sessions it came from; empty for the profile and the portrait.
    pub(crate) sources: Vec<String>,
    /// When it last changed; `null` for the profile and the portrait.
    #[serde(with = "time::serde::rfc3339::option")]
    pub(crate) updated: Option<Timestamp>,
    /// `now` only: when an agent last raised it; `null` when never.
    pub(crate) raised: Option<scribe_core::memory::Raised>,
    /// The profile only: the date of its last revision; `null` otherwise.
    pub(crate) as_of: Option<String>,
}

impl MemoryPayload {
    /// The payload of a shown file.
    pub(crate) fn from_shown(shown: &scribe_core::MemoryShown) -> Self {
        match shown {
            scribe_core::MemoryShown::Profile(view) => Self::profile(view),
            scribe_core::MemoryShown::Now(item) => Self::now(item),
            scribe_core::MemoryShown::Milestone(milestone) => Self::milestone(milestone),
            scribe_core::MemoryShown::Archived(row) => Self::archived(row),
        }
    }

    pub(crate) fn profile(view: &scribe_core::memory::ProfileView) -> Self {
        Self {
            id: String::from("profile"),
            kind: "profile",
            date: None,
            now_kind: None,
            title: None,
            text: view.text.clone(),
            sources: Vec::new(),
            updated: None,
            raised: None,
            as_of: view.as_of.map(day),
        }
    }

    /// `memory/portrait.md` (docs/design/portrait/2_design.md §4): its
    /// header carries its date, so no field repeats it.
    pub(crate) fn portrait(text: String) -> Self {
        Self {
            id: String::from("portrait"),
            kind: "portrait",
            date: None,
            now_kind: None,
            title: None,
            text,
            sources: Vec::new(),
            updated: None,
            raised: None,
            as_of: None,
        }
    }

    pub(crate) fn now(item: &scribe_core::memory::NowItem) -> Self {
        Self {
            id: item.stem.to_string(),
            kind: "now",
            date: Some(day(item.date)),
            now_kind: Some(item.kind.as_str()),
            title: Some(item.title.clone()),
            text: item.text.clone(),
            sources: item.sources.iter().map(ToString::to_string).collect(),
            updated: Some(item.updated),
            raised: item.raised.clone(),
            as_of: None,
        }
    }

    /// A retired item known only from its history row: the date, the
    /// `now` kind and the raise state are not kept.
    pub(crate) fn archived(row: &scribe_core::repository::HistoryRow) -> Self {
        let (title, text) = row.text.split_once('\n').unwrap_or((&row.text, ""));
        Self {
            id: row.item.clone(),
            kind: if row.kind == "milestones" {
                "milestone"
            } else {
                "now"
            },
            date: None,
            now_kind: None,
            title: Some(title.to_owned()),
            text: text.to_owned(),
            sources: row.sources.clone(),
            updated: Some(row.removed_at),
            raised: None,
            as_of: None,
        }
    }

    pub(crate) fn milestone(milestone: &scribe_core::memory::Milestone) -> Self {
        Self {
            id: milestone.stem.to_string(),
            kind: "milestone",
            date: Some(day(milestone.date)),
            now_kind: None,
            title: Some(milestone.title.clone()),
            text: milestone.text.clone(),
            sources: milestone.sources.iter().map(ToString::to_string).collect(),
            updated: Some(milestone.updated),
            raised: None,
            as_of: None,
        }
    }
}

/// The profile in the memory block.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ProfileBlockPayload {
    /// `profile.md`, or its committed revision while a journal is open.
    pub(crate) text: String,
    /// The date of its last revision; `null` for a file no revision wrote.
    pub(crate) as_of: Option<String>,
}

/// One line of the memory block's Now or Milestones part.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct MemoryLinePayload {
    /// The file stem.
    pub(crate) id: String,
    /// `YYYY-MM-DD`.
    pub(crate) date: String,
    /// Its title.
    pub(crate) title: String,
}

/// The memory block (2_design.md §15.4): `memory show` with no id prints
/// it, and `scribe brief` embeds it. `--json` prints `{profile, now,
/// milestones}`. Field names are a contract.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct MemoryBlockPayload {
    /// The profile; `null` when there is none.
    pub(crate) profile: Option<ProfileBlockPayload>,
    /// Every `now` item, nearest date first.
    pub(crate) now: Vec<MemoryLinePayload>,
    /// The last five milestones, newest first.
    pub(crate) milestones: Vec<MemoryLinePayload>,
    /// The block as text.
    #[serde(skip)]
    pub(crate) text: String,
    /// Warning codes and lines for stderr: `memory_pending`, a read-only
    /// copy, files that did not parse, items not yet migrated.
    #[serde(skip)]
    pub(crate) warnings: Vec<String>,
}

impl MemoryBlockPayload {
    /// The block of `view` read on `today`, with the root it was read from
    /// for notices.
    pub(crate) fn from_view(
        view: &scribe_core::MemoryView,
        today: time::Date,
        root: &std::path::Path,
    ) -> Self {
        let now = scribe_core::memory::shown_now(&view.now, today);
        let warnings = scribe_core::app::memory::warnings(view, root);
        Self {
            profile: view.profile.as_ref().map(|profile| ProfileBlockPayload {
                text: profile.text.clone(),
                as_of: profile.as_of.map(day),
            }),
            now: now
                .iter()
                .map(|item| MemoryLinePayload {
                    id: item.stem.to_string(),
                    date: day(item.date),
                    title: item.title.clone(),
                })
                .collect(),
            milestones: scribe_core::memory::newest_milestones(&view.milestones)
                .into_iter()
                .map(|milestone| MemoryLinePayload {
                    id: milestone.stem.to_string(),
                    date: day(milestone.date),
                    title: milestone.title.clone(),
                })
                .collect(),
            text: scribe_core::app::memory::text(view, today),
            warnings,
        }
    }
}

/// One rule.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct MemoryRulePayload {
    /// Its name.
    pub(crate) rule: &'static str,
    /// Its value: a number or the list of phrases.
    pub(crate) value: serde_json::Value,
    /// Where it came from: always shipped, as memory has no switches.
    pub(crate) origin: OriginPayload,
    /// What it does, in one line.
    pub(crate) meaning: &'static str,
}

/// `memory rules`: the fixed memory rules (2_design.md §15.5). Field names
/// are a contract.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct MemoryRulesPayload {
    /// In a fixed order.
    pub(crate) rules: Vec<MemoryRulePayload>,
}

impl MemoryRulesPayload {
    /// The fixed rules.
    pub(crate) fn new() -> Self {
        use scribe_core::memory;
        let rule = |rule, value, meaning| MemoryRulePayload {
            rule,
            value,
            origin: OriginPayload::SHIPPED,
            meaning,
        };
        Self {
            rules: vec![
                rule(
                    "max_per_pass",
                    serde_json::Value::from(memory::MAX_PER_PASS),
                    "the most now and milestone elements one pass invocation writes per session",
                ),
                rule(
                    "max_pending",
                    serde_json::Value::from(memory::MAX_PENDING),
                    "the most undated now candidates a session holds until a later turn dates one; dropped when the session ends",
                ),
                rule(
                    "now_keep_days",
                    serde_json::Value::from(memory::NOW_KEEP_DAYS),
                    "a now item stays this many days after its date, then the weekly refresh makes it a milestone or history",
                ),
                rule(
                    "now_shown_days",
                    serde_json::Value::from(memory::NOW_SHOWN_DAYS),
                    "the memory block shows an open now item until this many days after its date, as due, then passed; a closed item is never shown",
                ),
                rule(
                    "milestone_lines",
                    serde_json::Value::from(memory::MILESTONE_LINES),
                    "the memory block shows this many milestones, newest first",
                ),
                rule(
                    "profile_chars",
                    serde_json::Value::from(memory::profile::PROFILE_CHARS),
                    "the longest profile the weekly refresh writes",
                ),
                rule(
                    "user_says",
                    serde_json::Value::from(
                        memory::USER_SAYS
                            .iter()
                            .map(|phrase| (*phrase).to_owned())
                            .collect::<Vec<_>>(),
                    ),
                    "one of these phrases in the user's turn makes the event a milestone",
                ),
            ],
        }
    }
}

/// `memory refresh`: what the weekly profile job did. Field names are a
/// contract.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct RefreshPayload {
    /// `written`, or `nothing_new` when nothing changed since the last run
    /// and no model was called.
    pub(crate) result: &'static str,
    /// The new profile revision; `null` when the profile did not change.
    pub(crate) revision: Option<i64>,
    /// Sessions read.
    pub(crate) sessions: usize,
    /// Sessions after the cursor left for the next run.
    pub(crate) backlog: usize,
    /// Milestones written, by stem.
    pub(crate) milestones: Vec<String>,
    /// Passed `now` items removed, by stem.
    pub(crate) removed: Vec<String>,
}

/// `memory apply` when `allow_retry` is true and a `profile_*` check refused
/// the rebuilt answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct RefreshRetryPayload {
    /// Always `"retry"`.
    pub(crate) status: &'static str,
    /// Stable `profile_*` refusal code.
    pub(crate) code: &'static str,
    /// Actionable correction for the retry prompt.
    pub(crate) correction: String,
}

/// `memory show --revision <n>`: one profile revision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct RevisionPayload {
    /// Its number.
    pub(crate) revision: i64,
    /// When it was committed.
    #[serde(with = "time::serde::rfc3339")]
    pub(crate) created: Timestamp,
    /// The profile's text.
    pub(crate) text: String,
}

/// Render a single memory item (`memory show <id>` and write verbs).
pub(crate) fn show<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    now: OffsetDateTime,
    item: &MemoryPayload,
) -> Result {
    emit_detail(sink, now, item, |out, mode| match mode {
        Mode::Json => Ok(()),
        Mode::Plain => {
            writeln!(
                out,
                "{}",
                plain_line(&[
                    Cell::plain(item.id.clone()),
                    Cell::plain(item.kind.to_owned()),
                    Cell::plain(item.date.clone().unwrap_or_else(|| String::from("-"))),
                    Cell::plain(item.title.clone().unwrap_or_else(|| String::from("-"))),
                ])
            )?;
            for line in item.text.lines() {
                writeln!(out, "text\t{line}")?;
            }
            Ok(())
        }
        Mode::Table => memory_detail(out, item),
    })
}

/// Render the memory block (`memory show` with no id), emitting its warnings
/// to stderr first.
pub(crate) fn show_block<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    now: OffsetDateTime,
    block: &MemoryBlockPayload,
) -> Result {
    for warning in &block.warnings {
        notice(sink, warning);
    }
    emit_detail(sink, now, block, |out, mode| match mode {
        Mode::Json => Ok(()),
        Mode::Plain | Mode::Table => write!(out, "{}", block.text),
    })
}

/// Render a profile revision (`memory show --revision <n>`).
pub(crate) fn show_revision<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    now: OffsetDateTime,
    revision: &RevisionPayload,
) -> Result {
    emit_detail(sink, now, revision, |out, mode| match mode {
        Mode::Json => Ok(()),
        Mode::Plain | Mode::Table => {
            write!(out, "{}", revision.text)?;
            if !revision.text.ends_with('\n') {
                writeln!(out)?;
            }
            Ok(())
        }
    })
}

/// Render a `memory refresh` or `memory apply` written result.
pub(crate) fn show_refresh<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    now: OffsetDateTime,
    refresh: &RefreshPayload,
) -> Result {
    emit_detail(sink, now, refresh, |out, mode| match mode {
        Mode::Json => Ok(()),
        Mode::Plain => writeln!(
            out,
            "{}\t{}\t{}\t{}\t{}\t{}",
            refresh.result,
            refresh
                .revision
                .map_or_else(|| String::from("-"), |count| count.to_string()),
            refresh.sessions,
            refresh.backlog,
            refresh.milestones.len(),
            refresh.removed.len()
        ),
        Mode::Table => {
            field(out, "result", refresh.result)?;
            field(
                out,
                "revision",
                &refresh
                    .revision
                    .map_or_else(|| String::from("-"), |count| count.to_string()),
            )?;
            field(out, "sessions", &refresh.sessions.to_string())?;
            field(out, "backlog", &refresh.backlog.to_string())?;
            field(out, "milestones", &or_none(&refresh.milestones))?;
            field(out, "removed", &or_none(&refresh.removed))
        }
    })
}

/// Render a `memory prepare` result.
pub(crate) fn show_prepare<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    now: OffsetDateTime,
    prepared: &scribe_core::app::memory::PreparedRefresh,
) -> Result {
    emit_detail(sink, now, prepared, |out, mode| match mode {
        Mode::Json => Ok(()),
        Mode::Plain => writeln!(
            out,
            "{}\t{}\t{}\t{}",
            prepared.nothing_new,
            prepared.session_ids.len(),
            prepared.backlog,
            prepared.passed_stems.len()
        ),
        Mode::Table => {
            field(
                out,
                "nothing_new",
                if prepared.nothing_new {
                    "true"
                } else {
                    "false"
                },
            )?;
            field(out, "sessions", &prepared.session_ids.len().to_string())?;
            field(out, "backlog", &prepared.backlog.to_string())?;
            field(out, "passed", &prepared.passed_stems.len().to_string())?;
            field(
                out,
                "corrections",
                yes_no(
                    prepared
                        .inputs
                        .as_ref()
                        .is_some_and(|inputs| inputs.corrections.is_some()),
                ),
            )
        }
    })
}

/// Render a `memory apply` retry refusal.
pub(crate) fn show_refresh_retry<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    now: OffsetDateTime,
    retry: &RefreshRetryPayload,
) -> Result {
    emit_detail(sink, now, retry, |out, mode| match mode {
        Mode::Json => Ok(()),
        Mode::Plain => writeln!(
            out,
            "{}\t{}\t{}",
            retry.status,
            retry.code,
            one_line(&retry.correction)
        ),
        Mode::Table => {
            field(out, "status", retry.status)?;
            field(out, "code", retry.code)?;
            field(out, "correction", &retry.correction)
        }
    })
}

/// Render `memory rules`.
pub(crate) fn show_rules<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    rules: &MemoryRulesPayload,
) -> Result {
    let mode = sink.terminal().mode();
    sink.emit(rules, |_| memory_rules(mode, rules))
}

fn memory_detail(out: &mut Detail, payload: &MemoryPayload) -> fmt::Result {
    let or_dash = |value: Option<&str>| value.unwrap_or("-").to_owned();
    let clock = out.clock();
    field(out, "id", &payload.id)?;
    field(out, "kind", payload.kind)?;
    if payload.kind == "profile" {
        field(out, "as_of", &or_dash(payload.as_of.as_deref()))?;
        return writeln!(out, "\n{}", payload.text.trim_end());
    }
    // The portrait's header carries its date, window and model.
    if payload.kind == "portrait" {
        return writeln!(out, "\n{}", payload.text.trim_end());
    }
    field(out, "date", &or_dash(payload.date.as_deref()))?;
    if let Some(kind) = payload.now_kind {
        field(out, "now_kind", kind)?;
    }
    field(out, "title", &or_dash(payload.title.as_deref()))?;
    field(out, "text", &payload.text)?;
    field(out, "sources", &or_none(&payload.sources))?;
    if let Some(updated) = payload.updated {
        field(out, "updated", &clock.time(updated))?;
    }
    if payload.kind == "now" {
        field(
            out,
            "raised",
            &payload.raised.as_ref().map_or_else(
                || String::from("-"),
                |raised| format!("{} in {}", clock.time(raised.at), raised.session),
            ),
        )?;
    }
    Ok(())
}

/// `VALUE` and `MEANING` share the width. On a terminal the kit leaves out
/// `MEANING`, then `ORIGIN`, while they would be cut below their readable
/// width; `--json` carries both whole. `RULE` never goes.
fn memory_rule_columns() -> Vec<Column> {
    vec![
        left("RULE"),
        cut("VALUE"),
        left("ORIGIN").optional(1),
        cut("MEANING").optional(0),
    ]
}

/// `memory rules`: plain is `<rule>\t<value>\t<origin>` lines, like `tag
/// show`; the table adds each rule's meaning, cut to fit (`--json` keeps
/// it whole).
fn memory_rules(mode: Mode, rules: &MemoryRulesPayload) -> Table {
    let rows: Vec<Vec<Cell>> = rules
        .rules
        .iter()
        .map(|rule| {
            let value = rule.value.as_array().map_or_else(
                || rule.value.to_string(),
                |list| {
                    list.iter()
                        .map(|value| format!("{:?}", value.as_str().unwrap_or_default()))
                        .collect::<Vec<_>>()
                        .join(", ")
                },
            );
            let mut row = vec![
                Cell::plain(rule.rule),
                Cell::plain(value),
                Cell::plain(origin_text(&rule.origin)),
            ];
            if mode == Mode::Table {
                row.push(Cell::plain(rule.meaning));
            }
            row
        })
        .collect();
    let mut columns = memory_rule_columns();
    columns.truncate(rows.first().map_or(0, Vec::len));
    table(mode, columns, rows)
}

fn day(date: time::Date) -> String {
    date.format(time::macros::format_description!("[year]-[month]-[day]"))
        .unwrap_or_default()
}

/// The step output of `scribe.portrait-prepare`
/// (`schemas/portrait-prepare.output.json`) without its `crew`, which is the
/// plugin's setting.
pub(crate) fn portrait_prepared(
    prepared: &scribe_core::app::memory::PreparedPortrait,
) -> serde_json::Value {
    let refs: Vec<serde_json::Value> = prepared
        .refs
        .iter()
        .map(|reference| {
            serde_json::json!({
                "n": reference.number,
                "session": reference.session,
                "message": reference.message,
            })
        })
        .collect();
    serde_json::json!({
        "too_little": prepared.too_little,
        "summary": prepared.summary,
        "window": {"from": prepared.window.from, "to": prepared.window.to},
        "eligible": prepared.eligible,
        "too_short": prepared.too_short,
        "no_reply": prepared.no_reply,
        "count": prepared.count,
        "sample": prepared.sample,
        "refs": refs,
    })
}

/// The step output of `scribe.portrait-apply`
/// (`schemas/portrait-apply.output.json`): `written`, or `retry` with the
/// refusal's code and correction.
pub(crate) fn portrait_applied(
    applied: &scribe_core::app::memory::PortraitApplied,
) -> serde_json::Value {
    use scribe_core::app::memory::PortraitApplied;
    match applied {
        PortraitApplied::Written { count, lines } => serde_json::json!({
            "status": "written", "count": count, "lines": lines,
            "code": null, "correction": null,
        }),
        PortraitApplied::Retry { code, correction } => serde_json::json!({
            "status": "retry", "count": 0, "lines": 0,
            "code": code, "correction": correction,
        }),
    }
}
