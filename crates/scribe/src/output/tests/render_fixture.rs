use cw_app::Env;
use cw_cli::{Format, Mode, Probe, Sink, Terminal};
use scribe_core::ShortIds;
use time::OffsetDateTime;
use time::macros::datetime;

use crate::output::common::record::{
    AuthorPayload, CitePayload, InstructionPayload, WarningPayload,
};
use crate::output::entry::{ContentFromPayload, EntryPayload};
use crate::output::proposal::ProposalPayload;
use crate::output::search::HitPayload;
use crate::output::session::{SessionPayload, TreeRow};
use crate::output::tag::TagPayload;
use crate::output::transcript::TranscriptPayload;
use crate::output::{Record, Records, list, show};

/// A project of 26 characters, the width the spec's fit is stated for.
const LONG_PROJECT: &str = "constellation-works/scribe";

/// The fixed invocation time every render in this file reads "today" from.
pub(super) const NOW: OffsetDateTime = datetime!(2026-11-23 12:00:00 UTC);

pub(super) const PROSE: &str =
    "alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima mike";

/// A heart and its emoji selector: two display columns as a sequence, though
/// the kit once counted each scalar alone and fitted too many on a line.
pub(super) const HEART: &str = "\u{2764}\u{FE0F}";

pub(super) const SESSION_A: &str = "7c2b9d14-8e5f-4a3b-b1c6-2f9e8d7a6b02";

const SESSION_B: &str = "0f8e7a52-3c1d-4b6e-9a2f-5d4c3b2a1e01";

/// One list with fixture-like data: its records, the shorts it renders with,
/// how many lines its table has, and its optional columns in the order they
/// go.
pub(super) struct Fit {
    pub(super) name: &'static str,
    pub(super) records: Records,
    pub(super) shorts: ShortIds,
    pub(super) lines: usize,
    pub(super) optional: &'static [&'static str],
}

pub(super) fn entry(id: &str, content: &str) -> EntryPayload {
    let at = datetime!(2026-01-02 03:04:05 UTC);
    EntryPayload {
        id: id.to_owned(),
        tag: String::from("preferences"),
        status: "active",
        project: String::from("scribe"),
        topics: vec![String::from("ci"), String::from("release")],
        related: Vec::new(),
        provider: String::from("claude-code"),
        host: String::from("host"),
        created: at,
        updated: at,
        said: String::from("#scribe preferences: x"),
        content: content.to_owned(),
        content_from: ContentFromPayload {
            kind: "instruction",
            role: None,
            message: None,
            at: None,
        },
        cite: Some(CitePayload {
            session: String::from("s-1"),
            message: None,
            at,
            prompt_sha256: "0".repeat(64),
            line: 1,
            cwd: String::from("/work"),
        }),
        superseded_by: None,
        review_after: None,
        author: AuthorPayload {
            kind: "user",
            name: String::from("user"),
        },
        updated_by: None,
        retirement_reason: None,
        quote: None,
        evidence: None,
        as_of: None,
        window_turns: None,
        window: None,
        window_requested: false,
        action: None,
        admitted: None,
        approved_by: None,
        instruction: None,
        stated_by: None,
        outcome: None,
        handoff_mode: None,
        decision: None,
        item: None,
        state: None,
        removal_instruction: None,
        review_proposals: None,
    }
}

/// A sink on in-memory buffers, deciding as a pipe (or a terminal `width`
/// columns wide, in a table) would.
pub(super) fn sink_at(mode: Mode, width: Option<usize>) -> Sink<Vec<u8>, Vec<u8>> {
    let format = match mode {
        Mode::Table => Format::Table,
        Mode::Plain => Format::Auto,
        Mode::Json => Format::Json,
    };
    let probe = width.map_or_else(Probe::piped, |width| Probe::terminal(Some(width)));
    let terminal = Terminal::decide(
        &Env::from_vars([("NO_COLOR", "1")]),
        "scribe",
        probe,
        Some(format),
    );
    Sink::new(terminal, Vec::new(), Vec::new())
}

fn sink(mode: Mode) -> Sink<Vec<u8>, Vec<u8>> {
    sink_at(mode, None)
}

/// What a sink wrote to stdout.
pub(super) fn written(mut sink: Sink<Vec<u8>, Vec<u8>>) -> String {
    sink.finish().unwrap();
    String::from_utf8(sink.into_parts().0).unwrap()
}

pub(super) fn render_list(
    mode: Mode,
    records: &Records,
    total: usize,
    warnings: &[WarningPayload],
) -> String {
    let mut sink = sink(mode);
    list(
        &mut sink,
        &ShortIds::default(),
        NOW,
        records,
        total,
        warnings,
        None,
    )
    .unwrap();
    written(sink)
}

pub(super) fn render_show_at(mode: Mode, width: Option<usize>, record: &Record) -> String {
    let mut sink = sink_at(mode, width);
    show(&mut sink, &ShortIds::default(), NOW, record).unwrap();
    written(sink)
}

pub(super) fn render_show(mode: Mode, record: &Record) -> String {
    render_show_at(mode, None, record)
}

pub(super) fn entries(items: Vec<EntryPayload>) -> Records {
    Records::Entries(items)
}

pub(super) fn group(id: &str, summary: Option<&str>) -> scribe_core::group::Group {
    let session = |id: &str| scribe_core::SessionId::try_from(id.to_owned()).unwrap();
    let seat = |name: &str, chain: &[&str]| scribe_core::group::Seat {
        name: name.to_owned(),
        role: String::from("reviewer"),
        transcripts: chain.iter().map(|id| session(id)).collect(),
        newest_handoff: None,
    };
    scribe_core::group::Group {
        id: id.to_owned(),
        slug: None,
        title: String::from("Release review"),
        kind: String::from("review"),
        project: String::from("scribe"),
        opened: String::from("2026-11-22T09:00:00Z"),
        closed: None,
        summary: summary.map(str::to_owned),
        opener: String::from("5d1c0b7e-2f4a-4c39-8e61-0a9b8c7d6e5f"),
        related: Vec::new(),
        seats: vec![
            seat("editor", &["first-session", "second-session"]),
            seat("checker", &["third-session"]),
        ],
    }
}

// Terminal tables (docs/design/0-scribe/specs/terminal-tables.md): every list
// fits the terminal, shares the width between its prose columns and leaves
// out its optional columns in the order the spec's section 2 gives.

/// What a sink at terminal `width` wrote to stdout and to stderr.
pub(super) fn at_width(width: usize, records: &Records, shorts: &ShortIds) -> (String, String) {
    let mut sink = sink_at(Mode::Table, Some(width));
    list(&mut sink, shorts, NOW, records, records.len(), &[], None).unwrap();
    sink.finish().unwrap();
    let (out, err) = sink.into_parts();
    (
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

/// The headers the kit's stderr notice names.
pub(super) fn left_out(stderr: &str) -> Vec<String> {
    stderr
        .lines()
        .find_map(|line| line.split_once("left out to fit the terminal: "))
        .map(|(_, names)| names.split(", ").map(str::to_owned).collect())
        .unwrap_or_default()
}

/// The headers of a table, split on the two-space gutter.
pub(super) fn headers(stdout: &str) -> Vec<String> {
    stdout
        .lines()
        .next()
        .unwrap_or_default()
        .split("  ")
        .map(str::trim)
        .filter(|heading| !heading.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The display columns `from..to` of a line of narrow characters, trimmed;
/// `to` past the end takes the rest.
pub(super) fn columns_of(line: &str, from: usize, to: usize) -> String {
    let taken: String = line
        .chars()
        .skip(from)
        .take(to.saturating_sub(from))
        .collect();
    taken.trim_end().to_owned()
}

pub(super) fn session_payload(id: &str, title: &str, topics: &[&str]) -> SessionPayload {
    let at = datetime!(2026-11-02 19:40:00 UTC);
    SessionPayload {
        id: id.to_owned(),
        short_id: None,
        status: "open",
        forgotten: None,
        project: String::from(LONG_PROJECT),
        topics: topics.iter().map(|topic| (*topic).to_owned()).collect(),
        related: Vec::new(),
        links: Vec::new(),
        children: Vec::new(),
        terms: Vec::new(),
        provider: String::from("claude-code"),
        host: String::from("host"),
        created: at,
        updated: at,
        title: title.to_owned(),
        cwd: String::from("/work"),
        started: at,
        on_since: at,
        scribed_through: None,
        passes: 1,
        next_open: 0,
        summary: String::new(),
        goals: String::new(),
        outcome: String::new(),
        next: String::new(),
        on: true,
        due: true,
        failures: 0,
        last_error: None,
        last_failed: None,
        retry_after: None,
        active: true,
        keep_active: false,
        active_change: None,
        cataloged_by: None,
        rebuilt_by: None,
        log: None,
        handoffs: None,
        log_text: false,
    }
}

fn fixture_sessions() -> Vec<SessionPayload> {
    let mut parent = session_payload(SESSION_B, "Scribe store layout", &["design"]);
    parent.status = "final";
    parent.due = false;
    vec![
        session_payload(
            SESSION_A,
            "Merge policy for agent PRs",
            &["release", "merge-policy"],
        ),
        parent,
    ]
}

pub(super) fn session_shorts() -> ShortIds {
    let mut shorts = ShortIds::new([SESSION_A, SESSION_B]);
    shorts.set_aliases([
        (SESSION_A.to_owned(), String::from("s-3")),
        (SESSION_B.to_owned(), String::from("s-1")),
    ]);
    shorts
}

pub(super) fn proposal(id: &str, kind: &'static str, reason: &str) -> ProposalPayload {
    ProposalPayload {
        candidate: None,
        id: id.to_owned(),
        kind,
        older: String::from("decisions-1"),
        newer: None,
        reason: reason.to_owned(),
        quotes: Vec::new(),
        state: "open",
        opened_at: datetime!(2026-11-15 10:00:00 UTC),
        settled_at: None,
        settled_by: None,
        author: AuthorPayload {
            kind: "agent",
            name: String::from("opus"),
        },
        settled_author: None,
        updated_by: None,
        closed_reason: None,
        instruction: None,
    }
}

/// A candidate claim admitted by a trigger, stated by scribe beside the
/// user's words, and settled on the user's instruction: its table shows two
/// continuation rows under it.
pub(super) fn instructed_candidate(id: &str) -> ProposalPayload {
    let candidate: scribe_core::EntryCandidate = serde_json::from_value(serde_json::json!({
        "tag": "preferences",
        "role": "user",
        "quote":
            "ok that makes sense. then let's keep the whole history in an append-only log, not one rewritten outcome.",
        "context": null,
        "statement":
            "The user prefers that session records keep the whole session's history in an append-only log rather than one rewritten outcome.",
        "subject": null,
        "evidence": null,
        "cite": {
            "session": "9a8b7c6d-5e4f-4a3b-8c2d-1e0f9a8b7c03",
            "message": "m-1",
            "at": "2026-11-15T10:00:00Z",
            "prompt_sha256": "0".repeat(64),
            "line": 1,
            "cwd": "/work"
        },
        "project": LONG_PROJECT,
        "provider": "claude-code",
        "host": "host",
        "admitted": {
            "trigger": "let's keep",
            "matched": "let's keep",
            "criteria": "A standing rule from the user that applies beyond the work at hand."
        }
    }))
    .unwrap();
    ProposalPayload {
        candidate: Some(candidate),
        older: String::from("preferences-2"),
        state: "rejected",
        settled_author: Some(AuthorPayload {
            kind: "agent",
            name: String::from("opus"),
        }),
        closed_reason: Some("instructed"),
        instruction: Some(InstructionPayload {
            session: String::from("9a8b7c6d-5e4f-4a3b-8c2d-1e0f9a8b7c03"),
            message: String::from("m-2"),
            at: datetime!(2026-11-15 10:05:00 UTC),
            quote: Some(String::from("reject p-6, the popup can list more")),
        }),
        ..proposal(id, "candidate", "")
    }
}

fn hit(kind: &'static str, cite: &str, title: &str, snippet: &str) -> HitPayload {
    HitPayload {
        kind,
        cite: cite.to_owned(),
        id: cite.to_owned(),
        segment: None,
        message: None,
        other_matching_segments: 0,
        score: serde_json::Number::from_f64(2.548).unwrap(),
        term_coverage: serde_json::Number::from(1),
        title: title.to_owned(),
        snippet: snippet.to_owned(),
        project: String::from(LONG_PROJECT),
        topics: Vec::new(),
        author: None,
        active: Some(true),
        updated: datetime!(2026-11-02 19:40:00 UTC),
        status: "active",
        evidence: None,
        as_of: None,
    }
}

fn tag(name: &str, description: Option<&str>) -> TagPayload {
    TagPayload {
        author: None,
        source: Some("config"),
        name: name.to_owned(),
        aliases: vec![format!("{name}s")],
        description: description.map(str::to_owned),
        stale_after_days: Some(180),
        configured: true,
        entries: 2,
        action: None,
        route: None,
    }
}

pub(super) fn transcript(session: &str, prompt: &str) -> TranscriptPayload {
    TranscriptPayload {
        session: session.to_owned(),
        project: String::from(LONG_PROJECT),
        project_mentions: std::collections::BTreeMap::new(),
        cwd: String::from("/work"),
        started: Some(datetime!(2026-10-15 09:00:00 UTC)),
        ended: Some(datetime!(2026-10-16 09:00:00 UTC)),
        bytes: 372_000,
        user_turns: 12,
        first_prompt: prompt.to_owned(),
        user_first_turns: None,
    }
}

fn mark(session: &str, message: &str) -> scribe_core::annotation::MarkRecord {
    scribe_core::annotation::MarkRecord {
        session: scribe_core::SessionId::try_from(session.to_owned()).unwrap(),
        message: message.to_owned(),
        prompt_sha256: "0".repeat(64),
        marker: 1,
        outcome: scribe_core::annotation::MarkState::Refused,
        entry: None,
        code: Some(String::from("agent_handoff")),
        attempts: 2,
        at: datetime!(2026-11-15 10:00:00 UTC),
    }
}

/// Every list the spec's section 2 names, with fixture-like data and a
/// 26-character project.
pub(super) fn fits() -> Vec<Fit> {
    let mut first = entry(
        "decisions-2",
        "squash-merge agent PRs; keep merge commits for releases",
    );
    first.project = String::from(LONG_PROJECT);
    first.topics = vec![String::from("merge-policy"), String::from("release")];
    let mut second = entry("preferences-1", "short commit subjects, imperative mood");
    second.project = String::from("global");
    second.author.kind = "agent";
    second.author.name = String::from("opus");
    let entries_fit = Fit {
        name: "entry list",
        records: entries(vec![first, second]),
        shorts: ShortIds::default(),
        lines: 3,
        optional: &["TOPICS", "PROJECT", "AUTHOR"],
    };
    let sessions = fixture_sessions();
    let tree = |active_column| Records::SessionTree {
        rows: vec![
            TreeRow {
                depth: 0,
                parent: None,
                session: sessions[1].clone(),
            },
            TreeRow {
                depth: 1,
                parent: Some(SESSION_B.to_owned()),
                session: sessions[0].clone(),
            },
        ],
        active_column,
    };
    let mut superseded = proposal(
        "p-1",
        "supersedes",
        "The newer decision replaces merge commits with squash merges for agent PRs.",
    );
    superseded.newer = Some(String::from("decisions-2"));
    let mut admin = tag("decision", Some("A decision that outlives its task."));
    admin.action = Some(crate::output::tag::TagActionPayload {
        mode: "free",
        require_quote: true,
        retired: 1,
        rejected: 2,
    });
    admin.route = Some("propose");
    let mut grouped = group("g-1", None);
    grouped.project = String::from(LONG_PROJECT);
    grouped.title = String::from("Formation g-7 review of the release crew's merge policy");
    vec![
        entries_fit,
        Fit {
            name: "session list",
            records: Records::Sessions {
                items: sessions.clone(),
                active_column: false,
            },
            shorts: session_shorts(),
            lines: 3,
            optional: &["TOPICS", "PROJECT", "DUE"],
        },
        Fit {
            name: "session list --tree",
            records: tree(false),
            shorts: session_shorts(),
            lines: 3,
            optional: &["TOPICS", "PROJECT", "DUE"],
        },
        Fit {
            name: "session list --tree --include-inactive",
            records: tree(true),
            shorts: session_shorts(),
            lines: 3,
            optional: &["TOPICS", "PROJECT", "DUE"],
        },
        Fit {
            name: "proposal list",
            records: Records::Proposals(vec![superseded, instructed_candidate("p-6")]),
            shorts: ShortIds::default(),
            lines: 5,
            optional: &["ADMITTED", "CLOSED REASON", "NEWER", "KIND"],
        },
        Fit {
            name: "search",
            records: Records::Hits(vec![
                hit(
                    "entry",
                    "decisions-2",
                    "decisions-2 (decisions)",
                    "squash-merge agent PRs; keep merge commits for releases",
                ),
                hit(
                    "session",
                    &format!("session:{SESSION_A}#1"),
                    "Session ids, lost #scribe lines and short ids in tables",
                    "Discussed how agent PRs are merged and recorded the decision. Agree a merge policy.",
                ),
            ]),
            shorts: session_shorts(),
            lines: 3,
            optional: &["SCORE", "KIND", "UPDATED"],
        },
        Fit {
            name: "tag list",
            records: Records::Tags(vec![
                admin,
                tag(
                    "handoff",
                    Some("An agent-written session handoff, recorded at the end of a session."),
                ),
            ]),
            shorts: ShortIds::default(),
            lines: 3,
            optional: &[
                "ROUTE", "REJECTED", "RETIRED", "ACTION", "SOURCE", "ALIASES",
            ],
        },
        Fit {
            name: "group list",
            records: Records::Groups(vec![grouped, group("g-2", Some("Done."))]),
            shorts: ShortIds::default(),
            lines: 3,
            optional: &["KIND", "PROJECT"],
        },
        Fit {
            name: "transcript list",
            records: Records::Transcripts(vec![transcript(
                "c0ffee00-1111-4222-8333-444455556666",
                "Backfill the orbit work in codebases/orbit and again codebases/orbit.",
            )]),
            shorts: ShortIds::new(["c0ffee00-1111-4222-8333-444455556666"]),
            lines: 2,
            optional: &["BYTES", "ENDED", "USER TURNS", "PROJECT"],
        },
        Fit {
            name: "mark list",
            records: Records::Marks(vec![mark(
                SESSION_A,
                "5d1c0b7e-2f4a-4c39-8e61-0a9b8c7d6e5f",
            )]),
            shorts: session_shorts(),
            lines: 2,
            optional: &["ATTEMPTS", "MARKER"],
        },
    ]
}
