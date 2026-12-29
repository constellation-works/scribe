//! The exact bytes of the session pass (docs/design/0-scribe/2_design.md §15.7,
//! docs/design/worker/2_design.md §9): every reply of prepare, apply and
//! fail, and the rows each step leaves, for both drivers.
//!
//! A run lives longer than one process: Orbit's job and Scribe's worker hand
//! a reply's cursor and basis back to a later one, which may be a newer
//! build. So every step here opens the store afresh and takes its cursor and
//! basis from the checked-in fixture, never from the reply this build just
//! made. A build that cannot continue from the saved bytes, or that answers
//! with other ones, fails (STD-04 R23: a format contract with no other guard).
//!
//! `UPDATE_GOLDENS=1` rewrites the fixtures instead of comparing. Such a diff
//! is a contract change: runs in flight and stored rows carry the old bytes.

use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use time::macros::datetime;
use time::{Duration, OffsetDateTime, UtcOffset};

use crate::app::session::{self, Command, Outcome};
use crate::composition::{Context, Env};
use crate::control::{self, Switch};
use crate::runtime::error::CommandError;
use crate::runtime::{Clock, Ctx, Locale, Redaction};
use crate::testing::{StoreTestInternals as _, private_tempdir};
use crate::{Config, Label, Provider, Redactor, SessionId};

const PROVIDER: Provider = Provider::ClaudeCode;

const CHAT: &str = "0a1b2c3d-0000-4000-8000-000000000000";

const CODEX_CHAT: &str = "0d1e2f3a-0000-4000-8000-000000000000";

const START: OffsetDateTime = datetime!(2026-11-03 06:00 UTC);

/// The rows a pass may write, by table and column, the first two giving the
/// order. The store's own id, its search index and its audit are left out, so
/// nothing here differs by run, and a migration that adds a column leaves the
/// saved rows as they are.
const STORED: &[(&str, &str)] = &[
    (
        "sessions",
        "id, provider_session, has_record, has_switch, provider, host, project, cwd, created, \
         updated, started, on_since, title, summary, goals, next, next_open, topics, related, \
         status, passes, scribed_through, active, active_change, keep_active, rebuilt_by, \
         cataloged_by, forgotten, sw_provider, sw_on, sw_since, sw_due, sw_final, \
         sw_consecutive_failures, sw_retry_after, sw_pending_links, sw_cataloged_by",
    ),
    (
        "segments",
        "session, n, state, origin, heading, text, topics, related, first_message, last_message, \
         \"from\", \"to\", windows",
    ),
    ("session_terms", "session, position, term, said, message"),
    (
        "messages",
        "id, session, message, role, at, source_order, text, sha256, revision, fidelity",
    ),
    (
        "message_coverage",
        "session, start, \"end\", source_revision, text_unavailable, order_unavailable",
    ),
    (
        "claims",
        "n, kind, older, newer, reason, quotes, state, opened_at, settled_at, settled_by, \
         author, updated_by, settled_author, closed_reason, instruction, has_candidate, \
         c_tag, c_role, c_quote, c_context, c_statement, c_subject, c_evidence, c_cite, \
         c_project, c_provider, c_host, c_admitted",
    ),
    (
        "entries",
        "id, tag, n, status, project, topics, related, provider, host, author, updated_by, \
         created, updated, inactive_since, said, content_from, cite, retirement_reason, \
         superseded_by, review_after, quote, window, evidence, as_of, approved_by, \
         instruction, removal_instruction, stated_by, outcome, content, handoff_mode, \
         decision, item",
    ),
    ("pass_failures", "session, code, at"),
    ("session_unread", "session, since, ended"),
    ("pass_signals", "session, through, signal"),
    ("memory_journal", "id, created, ops, done, revision"),
    ("memory_messages", "item, session, message"),
    (
        "now_pending",
        "id, session, message, subject, text, created",
    ),
    ("summary_switches", "provider, state, changes, changed"),
    (
        "meta",
        "id, message_generation, pass_scan_after, pass_waiting_scan_after",
    ),
];

/// Every port that reads the machine, answering the same everywhere.
struct Fixed(OffsetDateTime);

impl Clock for Fixed {
    fn now(&self) -> OffsetDateTime {
        self.0
    }

    fn now_precise(&self) -> OffsetDateTime {
        self.0
    }
}

impl Locale for Fixed {
    fn user_names(&self, _config: &Config, _cwd: Option<&Path>) -> Vec<String> {
        vec![String::from("Zelda")]
    }

    fn local_offset(&self, _at: OffsetDateTime) -> UtcOffset {
        UtcOffset::UTC
    }
}

impl Redaction for Fixed {
    type Error = CommandError;

    fn redactor(&self, _config: &Config) -> Result<Redactor, CommandError> {
        Ok(Redactor::default())
    }
}

/// One scenario against its fixture: a store, a clock and the saved lines.
struct Replay {
    dir: tempfile::TempDir,
    fixture: PathBuf,
    saved: Option<Vec<String>>,
    lines: Vec<String>,
    stored: BTreeMap<String, Value>,
    now: OffsetDateTime,
}

impl Replay {
    fn new(name: &str) -> Self {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/app/session/tests/fixtures/pass")
            .join(format!("{name}.jsonl"));
        let update = std::env::var_os("UPDATE_GOLDENS").is_some_and(|value| value == "1");
        let saved = (!update).then(|| {
            let text = std::fs::read_to_string(&fixture).unwrap();
            text.lines().map(str::to_owned).collect()
        });
        let dir = private_tempdir();
        let mut path = dir.path().to_path_buf();
        for part in ["home", ".claude", "projects", "-work"] {
            path.push(part);
            std::fs::create_dir(&path).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        Self {
            dir,
            fixture,
            saved,
            lines: Vec::new(),
            stored: BTreeMap::new(),
            now: START,
        }
    }

    /// A context of its own for each use, as a new process has.
    fn context(&self) -> Context {
        let env = Env {
            home: Some(self.dir.path().join("home").into_os_string()),
            ..Default::default()
        };
        Context::resolve(Some(&self.dir.path().join("root")), &env).unwrap()
    }

    fn transcript(&self) -> PathBuf {
        self.dir
            .path()
            .join(format!("home/.claude/projects/-work/{CHAT}.jsonl"))
    }

    /// Append the chat's turns `from..to`, one a minute.
    fn chat(&self, from: usize, to: usize) {
        let path = self.transcript();
        let mut text = std::fs::read_to_string(&path).unwrap_or_default();
        for turn in from..to {
            text.push_str(&turn_line(turn));
            text.push('\n');
        }
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    /// Turn `id`'s switch on for `provider`, with a pass due or not.
    fn switch(&self, id: &str, provider: Provider, due: bool) {
        let id: SessionId = id.parse().unwrap();
        self.context()
            .store()
            .update_control(|state| {
                control::switch(state, &id, &Switch::On, self.now);
                let switch = state.sessions.get_mut(&id).unwrap();
                switch.provider = provider;
                switch.due = due;
            })
            .unwrap();
    }

    fn later(&mut self, by: Duration) {
        self.now += by;
    }

    /// Run `command` and compare its reply, then the rows it left. Returns
    /// the saved reply: what an earlier build would have handed on.
    fn step(&mut self, label: &str, command: Command<'static>) -> Value {
        let ctx = self.context();
        let fixed = Fixed(self.now);
        let ported = Ctx {
            clock: &fixed,
            redaction: &fixed,
            locale: &fixed,
            ..ctx.core()
        };
        let reply = match session::run(&ported, PROVIDER, command) {
            Ok(Outcome::PassPrepared(prepared)) => serde_json::to_value(prepared).unwrap(),
            Ok(Outcome::PassApplied(applied)) => serde_json::to_value(applied).unwrap(),
            Ok(Outcome::CatalogBegun(begun)) => serde_json::to_value(begun).unwrap(),
            Ok(Outcome::PassFailed(report)) => serde_json::to_value(report).unwrap(),
            Ok(_) => panic!("{label}: not a pass step"),
            Err(error) => {
                let error = CommandError::from(error);
                json!({"code": error.code(), "message": error.to_string()})
            }
        };
        let saved = self.line(&json!({"step": label, "reply": reply}));
        let stored = stored(&self.dir.path().join("root"));
        let changed: Map<String, Value> = stored
            .iter()
            .filter(|(table, rows)| self.stored.get(*table) != Some(rows))
            .map(|(table, rows)| (table.clone(), rows.clone()))
            .collect();
        self.line(&json!({"step": label, "changed": changed}));
        self.stored = stored;
        saved["reply"].clone()
    }

    /// Compare one line, and return the saved one.
    fn line(&mut self, value: &Value) -> Value {
        let line = value.to_string();
        let at = self.lines.len();
        self.lines.push(line.clone());
        let Some(saved) = &self.saved else {
            return value.clone();
        };
        let expected = saved.get(at).map_or("", String::as_str);
        if line != expected {
            let same = line
                .chars()
                .zip(expected.chars())
                .take_while(|(new, old)| new == old)
                .count();
            let from = same.saturating_sub(80);
            let part = |text: &str| text.chars().skip(from).take(240).collect::<String>();
            panic!(
                "{} line {} changed at character {same}:\n saved: …{}\n   now: …{}",
                self.fixture.display(),
                at + 1,
                part(expected),
                part(&line),
            );
        }
        serde_json::from_str(expected).unwrap()
    }

    fn prepare(&mut self, label: &str, driver: Driver, input: Value) -> Value {
        let mut input: session::PrepareInput = serde_json::from_value(input).unwrap();
        match driver {
            Driver::Worker => input.selection.worker = Some(PROVIDER),
            Driver::Orbit => input.selection.bound_providers = Some(vec![PROVIDER]),
        }
        self.step(label, Command::PassPrepare(input, host()))
    }

    fn apply(&mut self, label: &str, input: Value) -> Value {
        let input: session::ApplyInput = serde_json::from_value(input).unwrap();
        self.step(label, Command::PassApply(Box::new(input), host()))
    }

    fn fail(&mut self, label: &str, input: Value) -> Value {
        let input: session::FailInput = serde_json::from_value(input).unwrap();
        self.step(label, Command::PassFail(Box::new(input), host()))
    }

    /// Every saved line was reached, or the new ones are written.
    fn finish(self) {
        match self.saved {
            Some(saved) => assert_eq!(self.lines.len(), saved.len(), "a saved step is missing"),
            None => {
                std::fs::create_dir_all(self.fixture.parent().unwrap()).unwrap();
                std::fs::write(&self.fixture, self.lines.join("\n") + "\n").unwrap();
            }
        }
    }
}

/// Who runs the pass: Scribe's worker, or Orbit's job bound to the
/// providers that have a crew.
#[derive(Clone, Copy)]
enum Driver {
    Worker,
    Orbit,
}

/// The host a record names: never this machine's.
fn host() -> Label {
    Label::sanitized("host", "host")
}

/// The rows of every [`STORED`] table that has any, and the memory files.
fn stored(root: &Path) -> BTreeMap<String, Value> {
    let conn = rusqlite::Connection::open_with_flags(
        root.join("scribe.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let mut found = BTreeMap::new();
    for (table, columns) in STORED {
        let mut query = conn
            .prepare(&format!("SELECT {columns} FROM {table} ORDER BY 1, 2"))
            .unwrap();
        let columns: Vec<String> = query.column_names().map(str::to_owned).collect();
        let rows: Vec<Value> = query
            .query_map([], |row| {
                columns
                    .iter()
                    .enumerate()
                    .map(|(at, column)| Ok((column.clone(), cell(row.get_ref(at)?))))
                    .collect::<rusqlite::Result<Map<_, _>>>()
                    .map(Value::Object)
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        found.insert((*table).to_owned(), Value::Array(rows));
    }
    let now = root.join("memory/now");
    let files: Map<String, Value> = std::fs::read_dir(&now)
        .into_iter()
        .flatten()
        .map(|file| file.unwrap())
        .map(|file| {
            let text = std::fs::read_to_string(file.path()).unwrap();
            (file.file_name().into_string().unwrap(), json!(text))
        })
        .collect();
    found.insert(String::from("memory/now"), Value::Object(files));
    found
}

fn cell(value: rusqlite::types::ValueRef<'_>) -> Value {
    use rusqlite::types::ValueRef;
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(number) => json!(number),
        ValueRef::Real(number) => json!(number),
        ValueRef::Text(text) => json!(std::str::from_utf8(text).unwrap()),
        ValueRef::Blob(bytes) => json!({"blob": bytes}),
    }
}

/// Turn `turn` of the invented chat. Two of them carry words a pass may
/// keep: a dated event and a preference.
fn turn_line(turn: usize) -> String {
    let (role, text) = match turn {
        2 => (
            "user",
            String::from("My harvest fair is on 2026-12-12 and I'm still on the stalls."),
        ),
        4 => (
            "user",
            String::from("I always choose smaller pull requests for easier review."),
        ),
        _ if turn.is_multiple_of(2) => ("user", format!("Invented question {turn}.")),
        _ => ("assistant", format!("Invented answer {turn}.")),
    };
    let at = (START - Duration::hours(3) + Duration::minutes(i64::try_from(turn).unwrap()))
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap();
    let content = if role == "user" {
        json!(text)
    } else {
        json!([{"type": "text", "text": text}])
    };
    json!({
        "type": role, "uuid": format!("m-{turn}"), "timestamp": at,
        "cwd": "/nonexistent/work/scribe", "message": {"role": role, "content": content},
    })
    .to_string()
}

/// An acceptable answer whose new segment starts at `starts_at`.
fn answer(starts_at: &str) -> Value {
    json!({
        "title": "An invented chat", "summary": "Invented words were said.",
        "goals": "None.", "open": null, "next": ["Say more."],
        "topics": ["words"], "related": ["task:ORB-1"], "terms": [],
        "new": [{
            "starts_at": starts_at, "heading": format!("Words from {starts_at}"),
            "text": "Invented words.", "topics": ["words"], "related": [],
        }],
    })
}

/// `answer` for the first window, with a dated memory item and a candidate.
fn first_answer() -> Value {
    let mut body = answer("m-0");
    body["memory"] = json!([{
        "kind": "now", "title": "Harvest fair", "text": "Harvest fair, as the user said.",
        "quote": "My harvest fair is on 2026-12-12", "message": "m-2",
        "date": "2026-12-12", "now_kind": "event", "update": null, "completes": null,
        "owner": "user",
    }]);
    body["candidates"] = json!([{
        "quote": "I always choose smaller pull requests for easier review.", "message": "m-4",
        "tag": "preferences",
        "context": "A large change was up for review. The user asked for several small ones.",
        "subject": "pull request size",
    }]);
    body
}

/// `answer` with a summary over its budget, and nothing else wrong.
fn overlong(starts_at: &str) -> Value {
    let mut body = answer(starts_at);
    body["summary"] = json!("Invented words were said. ".repeat(60));
    body
}

fn header() -> Value {
    json!({"title": "An invented chat", "summary": "Shorter words.", "goals": "None.",
           "next": ["Say more."]})
}

/// An Orbit activity's fan-in result: the answer's own fields among Orbit's
/// record of the invocation, then the skipped worker.
fn activity(answer: &Value) -> Value {
    let mut output = answer.clone();
    let fields: Vec<_> = answer.as_object().unwrap().keys().collect();
    output["response_result_fields"] = json!(fields);
    output["provider"] = json!("claude");
    output["duration_ms"] = json!(1500);
    json!([output, null])
}

/// What a final apply sends after the first one's reply asked for more.
fn corrected(first: &Value, reply: &Value, field: &str, second: Value) -> Value {
    let mut input = first.clone();
    input[field] = second;
    input["previous_status"] = reply["status"].clone();
    input["correction"] = reply["correction"].clone();
    input["repair"] = json!(true);
    input
}

fn going_on(reply: &Value) -> Value {
    json!({"progress": [{"cursor": reply["cursor"]}]})
}

fn window(prepared: &Value, answer: &Value) -> Value {
    json!({"basis": prepared["basis"], "cursor": prepared["cursor"], "answer": answer})
}

#[test]
fn a_worker_run_continues_from_saved_replies_through_both_corrections() {
    let mut run = Replay::new("worker");
    run.chat(0, 90);
    run.switch(CHAT, PROVIDER, true);
    run.context()
        .store()
        .write(|tx| tx.sessions().set_summaries(PROVIDER, true, START))
        .unwrap();

    let first = run.prepare("prepare window 1", Driver::Worker, json!({}));
    run.later(Duration::minutes(1));
    let written = run.apply("apply window 1", window(&first, &first_answer()));

    let second = run.prepare("prepare window 2", Driver::Worker, going_on(&written));
    let refused = window(&second, &answer("not-in-the-window"));
    run.later(Duration::minutes(1));
    let retry = run.apply("apply window 2, refused whole", refused.clone());
    assert_eq!(retry["status"], "retry_window");
    let written = run.apply(
        "apply window 2, corrected",
        corrected(&refused, &retry, "retry_answer", answer("m-40")),
    );

    let third = run.prepare("prepare window 3", Driver::Worker, going_on(&written));
    let long = window(&third, &overlong("m-80"));
    run.later(Duration::minutes(1));
    let retry = run.apply("apply window 3, refused header", long.clone());
    assert_eq!(retry["status"], "retry_header");
    let written = run.apply(
        "apply window 3, shorter header",
        corrected(&long, &retry, "header", header()),
    );
    let done = run.prepare(
        "prepare after the last window",
        Driver::Worker,
        going_on(&written),
    );
    assert_eq!(done["done"], true);
    run.finish();
}

#[test]
fn an_orbit_run_lost_in_a_middle_window_resumes_from_the_stored_mark() {
    let mut run = Replay::new("orbit");
    run.chat(0, 90);
    run.switch(CHAT, PROVIDER, true);
    // Due, but its provider has no crew: it waits and is counted.
    run.switch(CODEX_CHAT, Provider::Codex, true);

    let first = run.prepare("run 1: prepare window 1", Driver::Orbit, json!({}));
    run.later(Duration::seconds(20));
    let mut input = window(&first, &activity(&first_answer()));
    input["crew"] = json!("crew-a");
    let written = run.apply("run 1: apply window 1", input);
    let lost = run.prepare("run 1: prepare window 2", Driver::Orbit, going_on(&written));

    // The run ends here. The next one starts from the store alone, and both
    // of its models run out of time.
    run.later(Duration::hours(1));
    let second = run.prepare("run 2: prepare window 2", Driver::Orbit, json!({}));
    let expired = "cli subprocess exceeded 300s wall-clock timeout";
    run.fail(
        "run 2: both models timed out",
        json!({
            "basis": second["basis"], "errors": [expired, null],
            "alternate_errors": [expired, null], "crew": "crew-a", "alternate_crew": "crew-b",
        }),
    );
    let moved = run.apply(
        "run 2: apply without an answer",
        json!({"basis": second["basis"], "cursor": second["cursor"]}),
    );
    run.prepare(
        "run 2: prepare after the failure",
        Driver::Orbit,
        going_on(&moved),
    );
    run.prepare(
        "run 3: prepare during the backoff",
        Driver::Orbit,
        json!({}),
    );

    // After the backoff the alternate model answers window 2.
    run.later(Duration::days(1));
    let third = run.prepare("run 4: prepare window 2", Driver::Orbit, json!({}));
    assert_eq!(third["basis"]["digest"], lost["basis"]["digest"]);
    run.later(Duration::seconds(10));
    let mut input = window(&third, &json!([null, null]));
    input["alternate_answer"] = activity(&answer("m-40"));
    input["crew"] = json!("crew-a");
    input["alternate_crew"] = json!("crew-b");
    let written = run.apply("run 4: apply the alternate answer", input);

    // The lost run's basis comes back after its window was written.
    run.apply(
        "run 1: late answer to window 2",
        window(&lost, &answer("m-40")),
    );

    // Window 3 is refused twice, beyond what a repair may settle.
    let last = run.prepare("run 4: prepare window 3", Driver::Orbit, going_on(&written));
    let mut crowded = answer("m-80");
    crowded["new"] = ["m-80", "m-82", "m-84", "m-86"]
        .iter()
        .map(|turn| answer(turn)["new"][0].clone())
        .collect();
    let refused = window(&last, &crowded);
    let retry = run.apply("run 4: apply window 3, refused", refused.clone());
    assert_eq!(retry["status"], "retry_window");
    let failed = run.apply(
        "run 4: apply window 3, refused again",
        corrected(&refused, &retry, "retry_answer", crowded),
    );
    assert_eq!(failed["error_code"], "session_answer_invalid");
    run.finish();
}

#[test]
fn a_chat_no_hook_marked_due_is_caught_up_and_fails_without_a_due_mark() {
    let mut run = Replay::new("catch-up");
    run.chat(0, 6);
    run.switch(CHAT, PROVIDER, false);

    let found = run.prepare("prepare a chat not due", Driver::Orbit, json!({}));
    assert_eq!(found["basis"]["catch_up"], true);
    run.fail(
        "the model failed",
        json!({"basis": found["basis"], "error_code": "model_failed", "reason": "no reply"}),
    );
    run.later(Duration::days(1));
    let found = run.prepare("prepare it again", Driver::Orbit, json!({}));
    run.apply("apply the catch-up", window(&found, &first_answer()));
    run.prepare("prepare with nothing new", Driver::Orbit, json!({}));

    run.chat(6, 8);
    let more = run.prepare("prepare two more turns", Driver::Orbit, json!({}));
    // With no new segment the open one goes on.
    let mut same = answer("m-6");
    same["new"] = json!([]);
    run.apply("apply them", window(&more, &same));
    run.finish();
}

#[test]
fn a_catalog_run_keeps_its_author_and_project() {
    let mut run = Replay::new("catalog");
    run.chat(0, 6);
    let begin = json!({"session": CHAT, "author": "aide", "project": "garden"});
    let begun = run.step(
        "begin",
        Command::CatalogBegin(serde_json::from_value(begin).unwrap(), PROVIDER),
    );
    let selection = json!({"sessions": begun["sessions"], "catalog": begun["catalog"]});
    let prepared = run.prepare("prepare", Driver::Orbit, selection.clone());
    let written = run.apply("apply", window(&prepared, &first_answer()));
    let mut next = selection;
    next["progress"] = json!([{"cursor": written["cursor"]}]);
    run.prepare("prepare after it", Driver::Orbit, next);
    run.finish();
}

#[test]
fn changed_or_swapped_saved_inputs_are_refused_and_write_nothing() {
    let mut run = Replay::new("refused");
    run.chat(0, 90);
    run.switch(CHAT, PROVIDER, true);
    let first = run.prepare("prepare window 1", Driver::Orbit, json!({}));
    let written = run.apply("apply window 1", window(&first, &first_answer()));
    let second = run.prepare("prepare window 2", Driver::Orbit, going_on(&written));

    let mut swapped = window(&second, &answer("m-40"));
    swapped["cursor"] = first["cursor"].clone();
    run.apply("another window's cursor", swapped);
    let mut changed = window(&second, &answer("m-40"));
    changed["cursor"]["remaining"] = json!(7);
    run.apply("a changed cursor", changed);
    let mut changed = window(&second, &answer("m-40"));
    changed["basis"]["last_window"] = json!(true);
    run.apply("a changed basis", changed);
    let mut unstemmed = second["basis"].clone();
    unstemmed["memory_stems"] = json!([]);
    run.fail(
        "a basis without its memory stems",
        json!({"basis": unstemmed}),
    );
    let mut claimed = window(&second, &answer("m-40"));
    claimed["previous_status"] = json!("retry_window");
    claimed["repair"] = json!(true);
    claimed["retry_answer"] = answer("m-40");
    run.apply("a retry its first answer did not need", claimed);
    run.apply("window 1 again", window(&first, &first_answer()));
    run.finish();
}
