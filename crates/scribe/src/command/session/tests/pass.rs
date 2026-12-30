//! Session pass prepare and apply with fixed answers (2_design.md §5.3): one record per
//! due session, `scribed_through` advanced, no entries, the previous record
//! kept when the answer is invalid, terms kept only when verbatim from
//! the user's turns, and a session never switched on never read.

use scribe_core::PassVerbs;
use scribe_core::app::session::{
    self, ApplyInput, ApplyStatus, Command, FailInput, Outcome, PassReport, PrepareInput,
};
use scribe_core::composition::Context;
use scribe_core::composition::Env as AppEnv;
use scribe_core::control::{self, Switch};
use scribe_core::models::{
    NewSegmentAnswer, SegmentAnswer, SessionAnswer, SessionHeader, SessionHeaderRequest,
    SessionWindowInput, TermAnswer,
};
use scribe_core::testing::StoreTestReads;
use scribe_core::testing::ViewTestReads;
use scribe_core::{Redactor, SessionId};
use serde_json::json;
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::util::SubscriberInitExt;

use crate::command::session::pass::short_reason;
use crate::command::tests::fixture::{private_dir_all, private_tempdir};
use crate::output::PassPayload;

const ON: &str = "0a1b2c3d-0000-4000-8000-00000000000a";

const NEVER: &str = "0a1b2c3d-0000-4000-8000-00000000000b";

const DEFINED: &str = "by graduate to level 4 I mean a crew that merges without review";

const ASSISTANT: &str = "Level 4 crews merge their own pull requests after green CI.";

const NEVER_SAID: &str = "this session was never switched on and must stay unread";

/// Fixed responses, answering the first session request with `first`, when set,
/// and every other with `answer`, keeping each request.
struct Answers {
    first: RefCell<Option<Result<SessionAnswer, (&'static str, &'static str)>>>,
    answer: Result<SessionAnswer, (&'static str, &'static str)>,
    asked: RefCell<Vec<SessionWindowInput>>,
    compressed: RefCell<Vec<SessionHeaderRequest>>,
}

impl Answers {
    fn window(
        &self,
        request: &SessionWindowInput,
    ) -> Result<SessionAnswer, (&'static str, &'static str)> {
        self.asked.borrow_mut().push(request.clone());
        self.first
            .take()
            .unwrap_or_else(|| self.answer.clone())
            .map(|mut answer| {
                if answer
                    .new
                    .first()
                    .is_some_and(|answer| answer.starts_at == "auto")
                {
                    if request
                        .previous
                        .as_ref()
                        .and_then(|previous| previous.open.as_ref())
                        .is_some()
                    {
                        let segment = answer.new.remove(0);
                        answer.open = Some(SegmentAnswer {
                            heading: segment.heading,
                            text: segment.text,
                            topics: segment.topics,
                            related: segment.related,
                        });
                    } else {
                        answer.new[0].starts_at = request.messages[0].uuid.clone();
                    }
                }
                answer
            })
    }

    fn header(
        &self,
        request: &SessionHeaderRequest,
    ) -> Result<SessionHeader, (&'static str, &'static str)> {
        self.compressed.borrow_mut().push(request.clone());
        self.answer.clone().map(|answer| SessionHeader {
            title: answer.title,
            summary: answer.summary,
            goals: answer.goals,
            next: answer.next,
        })
    }
}

struct Setup {
    dir: tempfile::TempDir,
    ctx: Context,
}

impl Setup {
    fn new() -> Self {
        let dir = private_tempdir();
        let home = dir.path().join("home");
        private_dir_all(&home.join(".claude/projects/-work"));
        let env = AppEnv {
            root: None,
            home: Some(home.into_os_string()),
            claude_config_dir: None,
            codex_home: None,
            claude_entrypoint: None,
            ..Default::default()
        };
        let ctx = Context::resolve(Some(&dir.path().join("root")), &env).unwrap();
        let setup = Self { dir, ctx };
        setup.write(
            ON,
            &[
                line("user", "u-1", &format!("Crews. {DEFINED}.")),
                line("assistant", "a-1", ASSISTANT),
            ],
        );
        setup.write(NEVER, &[line("user", "n-1", NEVER_SAID)]);
        setup
    }

    fn transcript(&self, session: &str) -> PathBuf {
        self.dir
            .path()
            .join(format!("home/.claude/projects/-work/{session}.jsonl"))
    }

    fn write(&self, session: &str, lines: &[serde_json::Value]) {
        use std::os::unix::fs::PermissionsExt;
        let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
        let path = self.transcript(session);
        std::fs::write(&path, text).unwrap();
        // Owner-only, as Claude Code writes it: the umask must not decide it.
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    fn append(&self, lines: &[serde_json::Value]) {
        let mut text = std::fs::read_to_string(self.transcript(ON)).unwrap();
        text.extend(lines.iter().map(|line| format!("{line}\n")));
        std::fs::write(self.transcript(ON), text).unwrap();
    }

    fn switch_on(&self) {
        let id: SessionId = ON.parse().unwrap();
        self.ctx
            .store()
            .update_control(|state| control::switch(state, &id, &Switch::On, self.ctx.now()))
            .unwrap();
    }

    fn mark_due(&self) {
        let id: SessionId = ON.parse().unwrap();
        self.ctx
            .store()
            .update_control(|state| state.sessions.get_mut(&id).unwrap().due = true)
            .unwrap();
    }

    fn run(&self, models: &Answers) -> Vec<PassPayload> {
        drive(&self.ctx, models, &[], false).passes
    }

    /// The `ON` record as its file reads (`scribe export`).
    fn record_text(&self) -> String {
        let target = private_tempdir();
        let dir = target.path().join("export");
        self.ctx
            .store()
            .export(&dir, scribe_core::ExportFormat::Markdown)
            .unwrap();
        std::fs::read_to_string(dir.join(format!("sessions/2026/11/{ON}.md"))).unwrap()
    }

    fn due(&self) -> bool {
        let id: SessionId = ON.parse().unwrap();
        self.ctx.store().control().unwrap().get(&id).unwrap().due
    }
}

/// The warnings a run logs, one line each.
#[derive(Clone, Default)]
struct Logged(Arc<Mutex<Vec<u8>>>);

impl Logged {
    fn count(&self, text: &str) -> usize {
        String::from_utf8_lossy(&self.0.lock().unwrap())
            .matches(text)
            .count()
    }
}

impl std::io::Write for Logged {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl MakeWriter<'_> for Logged {
    type Writer = Self;

    fn make_writer(&self) -> Self {
        self.clone()
    }
}

fn drive(
    ctx: &Context,
    responses: &Answers,
    sessions: &[SessionId],
    expire_after_window: bool,
) -> PassReport {
    let mut progress = json!([]);
    let mut deadline = None;
    let mut passes: Vec<PassPayload> = Vec::new();
    let remaining =
        loop {
            let input: PrepareInput = serde_json::from_value(json!({
                "sessions": sessions, "progress": progress, "deadline_epoch_s": deadline,
            }))
            .unwrap();
            let Outcome::PassPrepared(prepared) =
                session::exec_unaudited(ctx, Command::PassPrepare(input, ctx.host())).unwrap()
            else {
                panic!("prepared window");
            };
            let cursor = serde_json::to_value(&prepared.cursor).unwrap();
            if prepared.done {
                break usize::try_from(cursor["remaining"].as_u64().unwrap()).unwrap()
                    + cursor["sessions"].as_array().unwrap().len().saturating_sub(
                        usize::try_from(cursor["next"].as_u64().unwrap()).unwrap(),
                    );
            }
            progress = json!([{"cursor": cursor}]);
            if !prepared.needs_model {
                passes.extend(prepared.settled);
                continue;
            }
            let request = serde_json::from_value(prepared.window_request.clone().unwrap()).unwrap();
            let answered = responses.window(&request);
            let on_failure = |(code, reason): (&str, &str)| {
                let failure = FailInput {
                    basis: prepared.basis.clone(),
                    error_code: Some(code.into()),
                    reason: Some(reason.into()),
                    errors: Vec::new(),
                    alternate_errors: Vec::new(),
                    crew: None,
                    alternate_crew: None,
                };
                let Outcome::PassFailed(report) =
                    session::exec_unaudited(ctx, Command::PassFail(Box::new(failure), ctx.host()))
                        .unwrap()
                else {
                    panic!("failure backoff");
                };
                report.pass.expect("failure backoff")
            };
            let answer = match answered {
                Ok(answer) => answer,
                Err(err) => {
                    passes.push(on_failure(err));
                    break 1;
                }
            };
            let apply = |input| {
                let input: ApplyInput = serde_json::from_value(input).unwrap();
                let Outcome::PassApplied(applied) =
                    session::exec_unaudited(ctx, Command::PassApply(Box::new(input), ctx.host()))
                        .unwrap()
                else {
                    panic!("applied answer");
                };
                applied
            };
            let mut input = json!({"cursor": cursor, "basis": prepared.basis, "answer": answer});
            let mut applied = apply(input.clone());
            match applied.status {
                ApplyStatus::RetryHeader => {
                    let request =
                        serde_json::from_value(applied.header_request.take().unwrap()).unwrap();
                    match responses.header(&request) {
                        Ok(header) => input["header"] = json!(header),
                        Err(err) => {
                            passes.push(on_failure(err));
                            break 1;
                        }
                    }
                }
                ApplyStatus::RetryWindow => {
                    let request =
                        serde_json::from_value(applied.window_request.take().unwrap()).unwrap();
                    match responses.window(&request) {
                        Ok(answer) => input["retry_answer"] = json!(answer),
                        Err(err) => {
                            passes.push(on_failure(err));
                            break 1;
                        }
                    }
                }
                ApplyStatus::Idle | ApplyStatus::Written | ApplyStatus::Failed => {}
            }
            if matches!(
                applied.status,
                ApplyStatus::RetryHeader | ApplyStatus::RetryWindow
            ) {
                input["previous_status"] = json!(applied.status);
                input["repair"] = json!(true);
                applied = apply(input);
            }
            if let Some(mut payload) = applied.pass {
                if let Some(index) = passes
                    .iter()
                    .position(|previous| previous.session == payload.session)
                {
                    let previous = passes.remove(index);
                    payload.windows += previous.windows;
                    payload.dropped_terms += previous.dropped_terms;
                    payload.segments_sealed += previous.segments_sealed;
                    payload.warnings.splice(..0, previous.warnings);
                }
                passes.push(payload);
            }
            progress = json!([{"cursor": applied.cursor}]);
            if expire_after_window {
                deadline = Some(ctx.now().unix_timestamp());
            }
        };
    PassReport {
        passes,
        remaining,
        notices: Vec::new(),
        catalog: false,
        switch_written: false,
        persisted_targets: Vec::new(),
        memory_targets: Vec::new(),
        writer: scribe_core::app::session::Writer::default(),
    }
}

fn answer() -> SessionAnswer {
    SessionAnswer {
        candidates: Vec::new(),
        memory: Vec::new(),
        signal: None,
        title: String::from("Defining crew levels"),
        summary: String::from("Daniel defined what level 4 means for crews."),
        goals: String::from("Name the crew levels."),
        open: None,
        new: vec![NewSegmentAnswer {
            starts_at: String::from("auto"),
            heading: String::from("Crew levels"),
            text: String::from("Level 4 is defined."),
            topics: Vec::new(),
            related: Vec::new(),
        }],
        next: vec![String::from("write it into the routing doc")],
        topics: vec![String::from("crew-routing")],
        related: vec![String::from("task:ORB-7")],
        terms: vec![
            TermAnswer {
                term: String::from("graduate to level 4"),
                said: String::from(DEFINED),
                message: String::from("u-1"),
            },
            TermAnswer {
                term: String::from("level 4 crew"),
                said: String::from("Level 4 crews merge their own pull requests"),
                message: String::from("a-1"),
            },
        ],
    }
}

fn line(kind: &str, uuid: &str, text: &str) -> serde_json::Value {
    json!({"type": kind, "uuid": uuid, "timestamp": "2026-11-03T06:00:00Z",
           "cwd": "/nonexistent/work/scribe",
           "message": {"role": kind, "content": text}})
}

fn fixed(answer: Result<SessionAnswer, (&'static str, &'static str)>) -> Answers {
    Answers {
        first: RefCell::new(None),
        answer,
        asked: RefCell::new(Vec::new()),
        compressed: RefCell::new(Vec::new()),
    }
}

#[test]
fn a_due_session_gets_one_record_and_its_terms_are_daniels_words_only() {
    let setup = Setup::new();
    setup.switch_on();
    let never_before = std::fs::read(setup.transcript(NEVER)).unwrap();
    let models = fixed(Ok(answer()));

    let passes = setup.run(&models);
    assert_eq!(passes.len(), 1);
    assert_eq!(passes[0].session, ON);
    assert_eq!(passes[0].result, "written");
    assert_eq!(passes[0].passes, Some(1));
    assert_eq!(passes[0].dropped_terms, 1, "the assistant's term");

    let view = setup.ctx.store().session(&ON.parse().unwrap()).unwrap();
    let record = view.record;
    assert_eq!(record.scribed_through.as_deref(), Some("a-1"));
    assert_eq!(record.passes, 1);
    assert_eq!(record.cwd, "/nonexistent/work/scribe");
    assert_eq!(record.project.as_str(), "scribe");
    assert_eq!(record.next, "- write it into the routing doc");
    assert_eq!(record.terms.len(), 1);
    assert_eq!(record.terms[0].term, "graduate to level 4");
    assert_eq!(record.terms[0].said, DEFINED);
    assert_eq!(record.terms[0].message, "u-1");
    assert!(!view.control.unwrap().due, "due is cleared");
    assert!(
        setup
            .ctx
            .store()
            .list_entries(&scribe_core::EntryFilter::default())
            .unwrap()
            .listing
            .items
            .is_empty(),
        "a pass writes no entries to the store"
    );
    assert!(
        !setup.dir.path().join("root/entries").exists(),
        "a pass writes no legacy entries directory"
    );

    // The never-on session: not asked about, not recorded, untouched.
    let asked = models.asked.borrow();
    assert_eq!(asked.len(), 1);
    assert!(!asked[0].prompt().contains(NEVER_SAID));
    assert!(setup.ctx.store().session(&NEVER.parse().unwrap()).is_err());
    assert_eq!(
        std::fs::read(setup.transcript(NEVER)).unwrap(),
        never_before
    );
    drop(asked);

    // Nothing due: the model is not asked again.
    assert!(setup.run(&models).is_empty());
    assert_eq!(models.asked.borrow().len(), 1);
}

#[test]
fn the_next_pass_reads_only_what_came_after_scribed_through() {
    let setup = Setup::new();
    setup.switch_on();
    setup.run(&fixed(Ok(answer())));
    setup.append(&[
        line("user", "u-2", "Next, the release crew."),
        line("assistant", "a-2", "Noted, the release crew next."),
    ]);
    assert!(!setup.due(), "no hook marked the appended turns due");
    let models = fixed(Ok(answer()));
    let passes = setup.run(&models);
    assert_eq!(passes[0].passes, Some(2));
    let asked = models.asked.borrow();
    let ids: Vec<&str> = asked[0]
        .messages
        .iter()
        .map(|message| message.uuid.as_str())
        .collect();
    assert_eq!(ids, ["u-2", "a-2"]);
    assert!(asked[0].previous.is_some());
    let record = setup
        .ctx
        .store()
        .session(&ON.parse().unwrap())
        .unwrap()
        .record;
    assert_eq!(record.scribed_through.as_deref(), Some("a-2"));
    assert_eq!(record.terms.len(), 1, "the known term is not repeated");

    // Due again with nothing new: settled without asking the model.
    drop(asked);
    setup.mark_due();
    let idle = fixed(Ok(answer()));
    let passes = setup.run(&idle);
    assert_eq!(passes[0].result, "unchanged");
    assert!(idle.asked.borrow().is_empty());
    assert!(!setup.due());
}

#[test]
fn catch_up_isolates_duplicate_transcript_ids() {
    let setup = Setup::new();
    setup.switch_on();
    setup.run(&fixed(Ok(answer())));
    setup.append(&[line("user", "u-2", "A new unmarked turn.")]);
    let duplicate_dir = setup.dir.path().join("home/.claude/projects/-other");
    private_dir_all(&duplicate_dir);
    std::fs::copy(
        setup.transcript(NEVER),
        duplicate_dir.join(format!("{NEVER}.jsonl")),
    )
    .unwrap();

    let models = fixed(Ok(answer()));
    let passes = setup.run(&models);
    assert_eq!(passes.len(), 1);
    assert_eq!(passes[0].result, "written", "{:?}", passes[0]);
    assert_eq!(models.asked.borrow()[0].messages[0].uuid, "u-2");

    // The duplicate itself remains ineligible, even when switched on.
    let other: SessionId = NEVER.parse().unwrap();
    setup
        .ctx
        .store()
        .update_control(|state| {
            control::switch(state, &other, &Switch::On, setup.ctx.now());
            state.sessions.get_mut(&other).unwrap().due = false;
        })
        .unwrap();
    let skipped = fixed(Ok(answer()));
    assert!(setup.run(&skipped).is_empty());
    assert!(skipped.asked.borrow().is_empty());
    assert!(setup.ctx.store().session(&other).is_err());
    let explicit = drive(&setup.ctx, &skipped, &[other], false);
    assert_eq!(explicit.passes[0].result, "failed");
    assert!(
        explicit.passes[0]
            .error
            .as_deref()
            .unwrap()
            .contains("duplicate")
    );
    assert!(skipped.asked.borrow().is_empty());
}

/// Run `models` with warnings captured.
fn run_logged(setup: &Setup, models: &Answers) -> (Vec<PassPayload>, Logged) {
    let logged = Logged::default();
    // While only one scoped dispatcher is registered, tracing-core computes a
    // callsite's interest from the registering thread's default alone. Another
    // test thread that first reaches a warning would then cache "never" for it
    // and this run would miss its own warning (ORB-38085). A second registered
    // dispatcher, here a silent one, makes registration consult both.
    let _silent = tracing_subscriber::fmt()
        .with_max_level(tracing_subscriber::filter::LevelFilter::OFF)
        .finish()
        .set_default();
    let _guard = tracing_subscriber::fmt()
        .with_writer(logged.clone())
        .with_ansi(false)
        .with_max_level(tracing_subscriber::filter::LevelFilter::WARN)
        .finish()
        .set_default();
    (setup.run(models), logged)
}

/// Switch on `count` more sessions with an unmarked turn each and nothing due.
fn switch_on_more(setup: &Setup, count: u128) {
    for count in 0..count {
        let id = format!("0a1b2c3d-0000-4000-8000-0000000001{count:02}");
        setup.write(&id, &[line("user", "x-1", "An unmarked turn.")]);
        let id: SessionId = id.parse().unwrap();
        setup
            .ctx
            .store()
            .update_control(|state| {
                control::switch(state, &id, &Switch::On, setup.ctx.now());
                state.sessions.get_mut(&id).unwrap().due = false;
            })
            .unwrap();
    }
}

#[test]
fn catch_up_lists_once_when_one_unrelated_id_is_duplicated() {
    let setup = Setup::new();
    setup.switch_on();
    setup.run(&fixed(Ok(answer())));
    setup.append(&[line("user", "u-2", "A new unmarked turn.")]);
    switch_on_more(&setup, 5);
    let duplicate_dir = setup.dir.path().join("home/.claude/projects/-other");
    private_dir_all(&duplicate_dir);
    std::fs::copy(
        setup.transcript("0a1b2c3d-0000-4000-8000-000000000103"),
        duplicate_dir.join("0a1b2c3d-0000-4000-8000-000000000103.jsonl"),
    )
    .unwrap();

    let models = fixed(Ok(answer()));
    let (passes, logged) = run_logged(&setup, &models);
    let mut written: Vec<&str> = passes.iter().map(|pass| pass.session.as_str()).collect();
    written.sort_unstable();
    let expected = [
        ON,
        "0a1b2c3d-0000-4000-8000-000000000100",
        "0a1b2c3d-0000-4000-8000-000000000101",
        "0a1b2c3d-0000-4000-8000-000000000102",
        "0a1b2c3d-0000-4000-8000-000000000104",
    ];
    assert_eq!(written, expected, "{passes:?}");
    for pass in &passes {
        assert_eq!(pass.result, "written", "{pass:?}");
        assert!(
            setup
                .ctx
                .store()
                .session(&pass.session.parse().unwrap())
                .is_ok(),
            "missing stored record for {}",
            pass.session
        );
    }
    let ambiguous: SessionId = "0a1b2c3d-0000-4000-8000-000000000103".parse().unwrap();
    assert!(
        setup.ctx.store().session(&ambiguous).is_err(),
        "ambiguous session must not be written"
    );
    // The ambiguous session alone is skipped, from the one listing.
    assert_eq!(logged.count("catch-up skipped the transcript"), 1);
    assert_eq!(logged.count("ambiguous_transcript"), 1);
    assert_eq!(logged.count("could not list transcripts"), 0);
}

#[test]
fn catch_up_skips_the_provider_once_when_the_listing_fails() {
    use std::os::unix::fs::PermissionsExt;
    let setup = Setup::new();
    setup.switch_on();
    setup.run(&fixed(Ok(answer())));
    setup.append(&[line("user", "u-2", "A new unmarked turn.")]);
    switch_on_more(&setup, 5);
    // A directory that cannot be read fails the walk for every session alike.
    let locked = setup.dir.path().join("home/.claude/projects/-locked");
    private_dir_all(&locked);
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read_dir(&locked).is_ok() {
        return; // permissions are not enforced for this user
    }

    let models = fixed(Ok(answer()));
    let (passes, logged) = run_logged(&setup, &models);
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(passes.is_empty(), "{passes:?}");
    assert!(models.asked.borrow().is_empty());
    // One warning for the provider; no probe was looked up on its own.
    assert_eq!(logged.count("could not list transcripts"), 1);
    assert_eq!(logged.count("catch-up skipped the transcript"), 0);
}

#[test]
fn catch_up_admits_the_oldest_progress_before_a_growing_hook_marked_session() {
    let setup = Setup::new();
    setup.switch_on();
    setup.run(&fixed(Ok(answer())));
    setup.append(&[line("user", "u-2", "A new turn in the live session.")]);
    setup.mark_due();

    let other: SessionId = NEVER.parse().unwrap();
    setup
        .ctx
        .store()
        .update_control(|state| {
            control::switch(
                state,
                &other,
                &Switch::On,
                setup.ctx.now() - time::Duration::days(1),
            );
            state.sessions.get_mut(&other).unwrap().due = false;
        })
        .unwrap();

    let prepared = prepare_step(&setup.ctx, json!({"max_sessions": 1}));
    assert_eq!(prepared["basis"]["session_id"], NEVER);
    assert_eq!(prepared["cursor"]["remaining"], 1);
    assert!(setup.due(), "the hook-marked session remains eligible");
}

#[test]
fn catch_up_finds_a_new_turn_when_the_checkpoint_is_outside_the_tail() {
    let setup = Setup::new();
    setup.switch_on();
    setup.run(&fixed(Ok(answer())));
    setup.append(&[json!({"type": "tool", "output": "x".repeat(256 * 1024)})]);
    let no_turn = prepare_step(&setup.ctx, json!({}));
    assert_eq!(no_turn["done"], true, "{no_turn}");

    let mut fresh = line(
        "user",
        "fresh",
        "A new turn after the oversized tool output.",
    );
    fresh["timestamp"] = json!("2026-11-03T06:01:00Z");
    setup.append(&[fresh]);
    let prepared = prepare_step(&setup.ctx, json!({}));
    assert_eq!(
        prepared["window_request"]["messages"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(prepared["window_request"]["messages"][0]["uuid"], "fresh");
}

#[test]
fn catch_up_rotates_past_a_full_batch_of_caught_up_sessions() {
    let setup = Setup::new();
    let ids: Vec<SessionId> = (1..=65)
        .map(|index| {
            format!("9a1b2c3d-0000-4000-8000-{index:012x}")
                .parse()
                .unwrap()
        })
        .collect();
    let later = ids.last().unwrap();
    for id in &ids {
        setup.write(id.as_str(), &[]);
    }
    setup
        .ctx
        .store()
        .update_control(|state| {
            for id in &ids {
                control::switch(state, id, &Switch::On, setup.ctx.now());
                state.sessions.get_mut(id).unwrap().due = false;
            }
        })
        .unwrap();
    setup.write(
        later.as_str(),
        &[line("user", "n-1", "Only this session has a turn.")],
    );

    let first = prepare_step(&setup.ctx, json!({}));
    assert_eq!(first["done"], true, "{first}");
    let second = prepare_step(&setup.ctx, json!({}));
    assert_eq!(second["basis"]["session_id"], later.as_str());
}

#[test]
fn catch_up_backoff_keeps_the_session_unmarked_and_checks_its_tail_again() {
    let setup = Setup::new();
    setup.switch_on();
    setup.run(&fixed(Ok(answer())));
    setup.append(&[line("user", "u-2", "A turn after the last pass.")]);
    let prepared = prepare_step(&setup.ctx, json!({}));
    assert_eq!(prepared["needs_model"], true);
    let failed = apply_step(
        &setup.ctx,
        json!({"basis": prepared["basis"], "cursor": prepared["cursor"], "answer": null}),
    )
    .unwrap();
    assert_eq!(failed["status"], "failed");
    let switch = switch_of(&setup);
    assert!(!switch.due);
    assert_eq!(switch.consecutive_failures, 1);
    assert!(switch.retry_after.unwrap() > setup.ctx.now());
    assert_eq!(prepare_step(&setup.ctx, json!({}))["done"], true);

    let id: SessionId = ON.parse().unwrap();
    setup
        .ctx
        .store()
        .update_control(|state| {
            state.sessions.get_mut(&id).unwrap().retry_after =
                Some(time::OffsetDateTime::UNIX_EPOCH);
        })
        .unwrap();
    assert_eq!(prepare_step(&setup.ctx, json!({}))["needs_model"], true);
}

#[test]
fn an_invalid_answer_keeps_the_previous_record_and_the_pass_due() {
    let setup = Setup::new();
    setup.switch_on();
    setup.run(&fixed(Ok(answer())));
    let before = setup.record_text();
    setup.append(&[line("user", "u-2", "More on levels.")]);
    setup.mark_due();

    let mut over = answer();
    over.summary = format!("{}\n## Injected", "s".repeat(1201));
    for bad in [
        Ok(over),
        Err(("model_timeout", "activity timed out")),
        Err(("model_malformed", "not JSON")),
    ] {
        setup
            .ctx
            .store()
            .update_control(|state| {
                state
                    .sessions
                    .get_mut(&ON.parse().unwrap())
                    .unwrap()
                    .retry_after = None
            })
            .unwrap();
        let passes = setup.run(&fixed(bad));
        assert_eq!(passes[0].result, "failed");
        assert!(passes[0].error_code.is_some());
        assert_eq!(setup.record_text(), before);
        assert!(setup.due(), "left due for the next run");
    }
}

#[test]
fn an_over_budget_header_is_compressed_once_without_resending_the_window() {
    // ORB-21800: a 626-character summary refused the whole pass.
    let setup = Setup::new();
    setup.switch_on();
    let mut over = answer();
    over.summary = "s".repeat(1201);
    let models = fixed(Ok(answer()));
    *models.first.borrow_mut() = Some(Ok(over));

    let passes = setup.run(&models);

    assert_eq!(passes[0].result, "written");
    let asked = models.asked.borrow();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].correction, None);
    let compressed = models.compressed.borrow();
    assert_eq!(compressed.len(), 1);
    let correction = &compressed[0].correction;
    assert!(correction.contains("Summary has 1201 characters; the budget is 1200"));
    assert!(compressed[0].prompt().contains(correction));
    assert_eq!(compressed[0].header.summary, "s".repeat(1201));
    assert!(!compressed[0].prompt().contains(DEFINED));
    assert!(!setup.due());
}

#[test]
fn repeated_header_misses_are_repaired_after_the_fixed_retry() {
    for field in ["summary", "goals", "next", "title"] {
        let setup = Setup::new();
        setup.switch_on();
        let mut session_answer = answer();
        match field {
            "summary" => session_answer.summary = format!("A sentence. {}", "é".repeat(1200)),
            "goals" => session_answer.goals = format!("A sentence. {}", "é".repeat(600)),
            "next" => {
                session_answer.next = vec![String::from("Keep this bullet"), "é".repeat(1000)]
            }
            "title" => session_answer.title = format!("A sentence. {}", "é".repeat(120)),
            _ => unreachable!(),
        }
        let models = fixed(Ok(session_answer));

        let passes = setup.run(&models);

        assert_eq!(passes[0].result, "written", "{field}: {passes:?}");
        assert_eq!(models.asked.borrow().len(), 1);
        assert_eq!(models.compressed.borrow().len(), 1);
        let report = serde_json::to_value(&passes[0]).unwrap();
        assert!(report["warnings"][0].as_str().unwrap().contains(field));
        let record = setup
            .ctx
            .store()
            .session(&ON.parse().unwrap())
            .unwrap()
            .record;
        assert_eq!(
            match field {
                "summary" => record.summary,
                "goals" => record.goals,
                "next" => record.next,
                "title" => record.title,
                _ => unreachable!(),
            },
            if field == "next" {
                "- Keep this bullet"
            } else {
                "A sentence."
            }
        );
        assert!(!setup.due());
    }
}

#[test]
fn repeated_segment_misses_are_repaired_without_changing_sealed_history() {
    for case in [
        "open-length",
        "new-length",
        "old-start",
        "overlap-start",
        "outside-start",
        "overflow-start",
    ] {
        let setup = Setup::new();
        setup.switch_on();
        let mut first = answer();
        first.new[0].starts_at = String::from("u-1");
        let mut second = first.new[0].clone();
        second.starts_at = String::from("a-1");
        first.new.push(second);
        setup.run(&fixed(Ok(first)));
        let id = ON.parse().unwrap();
        let before = setup.ctx.store().session(&id).unwrap().record;
        assert_eq!(before.log[0].state, scribe_core::SegmentState::Sealed);
        if case == "overlap-start" {
            // A retained range ahead of the cursor puts a named start inside
            // the window but not after the open segment's last message.
            let mut overlap = before.clone();
            overlap.scribed_through = Some(String::from("u-1"));
            setup
                .ctx
                .store()
                .settle_pass(
                    &id,
                    Some(overlap),
                    false,
                    Some(before.updated),
                    &Redactor::new([]),
                )
                .unwrap();
        }
        setup.append(&[
            line("user", "u-2", "More."),
            line("assistant", "a-2", "Done."),
        ]);
        setup.mark_due();
        let mut session_answer = answer();
        session_answer.new[0].starts_at = String::from("u-2");
        match case {
            "open-length" => {
                let segment = session_answer.new.remove(0);
                session_answer.open = Some(SegmentAnswer {
                    heading: segment.heading,
                    text: format!("Keep this sentence. {}", "é".repeat(900)),
                    topics: segment.topics,
                    related: segment.related,
                });
            }
            "new-length" => {
                session_answer.new[0].text = format!("Keep this sentence. {}", "é".repeat(900))
            }
            "old-start" | "overlap-start" => session_answer.new[0].starts_at = String::from("a-1"),
            "outside-start" => session_answer.new[0].starts_at = String::from("missing"),
            "overflow-start" => {
                session_answer.new[0].starts_at = String::from("a-1");
                session_answer.new[0].text = "é".repeat(890);
            }
            _ => unreachable!(),
        }
        let models = fixed(Ok(session_answer));

        let passes = setup.run(&models);

        assert_eq!(passes[0].result, "written", "{case}: {passes:?}");
        assert_eq!(models.asked.borrow().len(), 2, "one retry: {case}");
        assert!(models.compressed.borrow().is_empty());
        let report = serde_json::to_value(&passes[0]).unwrap();
        let warning = report["warnings"][0].as_str().unwrap();
        assert!(
            warning.contains(if case.ends_with("length") {
                "text"
            } else {
                "starts_at"
            }),
            "{warning}"
        );
        let record = setup.ctx.store().session(&id).unwrap().record;
        assert_eq!(record.log[0], before.log[0], "sealed history: {case}");
        assert_eq!(record.scribed_through.as_deref(), Some("a-2"));
        match case {
            "open-length" => {
                assert_eq!(record.log.len(), 2);
                assert_eq!(record.log[1].text, "Keep this sentence.");
                assert_eq!(record.log[1].state, scribe_core::SegmentState::Sealed);
            }
            "new-length" | "overflow-start" => {
                assert_eq!(record.log.len(), 3, "never drop a new segment");
                assert_eq!(record.log[2].first_message.as_deref(), Some("u-2"));
                assert_eq!(
                    record.log[2].text,
                    if case == "new-length" {
                        "Keep this sentence.".to_owned()
                    } else {
                        "é".repeat(890)
                    }
                );
            }
            "old-start" | "overlap-start" | "outside-start" => {
                assert_eq!(record.log.len(), 2);
                assert_eq!(
                    record.log[1].text,
                    "Level 4 is defined.\n\nLevel 4 is defined."
                );
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn a_fixed_answer_can_omit_open_without_changing_its_content() {
    let setup = Setup::new();
    setup.switch_on();
    setup.run(&fixed(Ok(answer())));
    let id = ON.parse().unwrap();
    let before = setup.ctx.store().session(&id).unwrap().record.log[0].clone();
    setup.append(&[line("user", "u-2", "More on levels.")]);
    setup.mark_due();
    let mut session_answer = answer();
    session_answer.open = None;
    session_answer.new.clear();
    let models = fixed(Ok(session_answer));

    assert_eq!(setup.run(&models)[0].result, "written");

    let record = setup.ctx.store().session(&id).unwrap().record;
    assert_eq!(record.log[0].text, before.text);
    assert_eq!(record.log[0].heading, before.heading);
    assert_eq!(record.log[0].last_message.as_deref(), Some("u-2"));
    assert_eq!(models.asked.borrow().len(), 1);
    assert!(models.compressed.borrow().is_empty());
}

#[test]
fn session_end_with_nothing_new_marks_the_record_final_without_a_model() {
    let setup = Setup::new();
    setup.switch_on();
    setup.run(&fixed(Ok(answer())));
    let id: SessionId = ON.parse().unwrap();
    setup
        .ctx
        .store()
        .update_control(|state| control::mark_final(state, &id))
        .unwrap();
    let models = fixed(Ok(answer()));
    let passes = setup.run(&models);
    assert_eq!(passes[0].result, "written");
    assert!(models.asked.borrow().is_empty());
    let view = setup.ctx.store().session(&id).unwrap();
    assert_eq!(view.record.status, scribe_core::SessionStatus::Final);
    let switch = view.control.unwrap();
    assert!(!switch.due && !switch.final_pass);
    setup.append(&[line(
        "user",
        "u-2",
        "The finalized session never catches up.",
    )]);
    assert!(setup.run(&models).is_empty());
    assert!(models.asked.borrow().is_empty());
}

#[test]
fn a_plugin_deadline_between_windows_preserves_the_checkpoint_for_the_next_run() {
    for hook_marked in [true, false] {
        check_interrupted_pass(hook_marked);
    }
}

fn check_interrupted_pass(hook_marked: bool) {
    let setup = Setup::new();
    setup.write(
        ON,
        &(0..41)
            .map(|count| line("user", &format!("u-{count}"), "Another turn."))
            .collect::<Vec<_>>(),
    );
    setup.switch_on();
    let id = ON.parse().unwrap();
    setup
        .ctx
        .store()
        .update_control(|state| {
            state.sessions.get_mut(&id).unwrap().due = hook_marked;
        })
        .unwrap();
    let models = fixed(Ok(answer()));
    let report = drive(&setup.ctx, &models, &[], true);
    assert_eq!(report.remaining, 1);
    assert_eq!(report.passes[0].windows, 1);
    assert_eq!(models.asked.borrow().len(), 1);
    assert_eq!(setup.due(), hook_marked);
    assert_eq!(
        setup
            .ctx
            .store()
            .session(&id)
            .unwrap()
            .record
            .scribed_through
            .as_deref(),
        Some("u-39")
    );
    let passes = setup.run(&models);
    assert_eq!(passes[0].windows, 1);
    assert_eq!(models.asked.borrow()[1].messages[0].uuid, "u-40");
    assert!(!setup.due());
}

#[test]
fn surfaced_failure_reason_is_redacted_flattened_and_limited() {
    let secret = String::from("sensitive-value-123");
    let redactor = Redactor::new([(String::from("TEST_SECRET"), secret.clone())]);
    let message = format!("model refused {secret}\n{}", "x".repeat(400));

    let reason = short_reason(&redactor, &message);

    assert!(reason.contains("[redacted:TEST_SECRET]"), "{reason}");
    assert!(!reason.contains(&secret), "{reason}");
    assert!(!reason.contains('\n'), "{reason}");
    assert_eq!(reason.chars().count(), 300, "{reason}");
}

#[test]
fn invalid_segment_answers_retry_once_with_the_refusal_and_preserve_the_record() {
    let setup = Setup::new();
    setup.switch_on();
    setup.run(&fixed(Ok(answer())));
    let before = setup.record_text();
    setup.append(&[
        line("user", "u-2", "New thread."),
        line("assistant", "a-2", "Another message."),
    ]);
    let valid = || {
        let mut session_answer = answer();
        let answer = session_answer.new.remove(0);
        session_answer.open = Some(SegmentAnswer {
            heading: answer.heading,
            text: answer.text,
            topics: answer.topics,
            related: answer.related,
        });
        session_answer
    };
    let new = |id: &str| NewSegmentAnswer {
        starts_at: id.to_owned(),
        heading: String::from("New thread"),
        text: String::from("Built it."),
        topics: Vec::new(),
        related: Vec::new(),
    };
    let mut cases = Vec::new();
    let mut invalid = valid();
    invalid.open.as_mut().unwrap().text = format!("{}\n# Injected", "é".repeat(901));
    cases.push((invalid, "seal it and start a new segment"));
    let mut invalid = valid();
    invalid.open.as_mut().unwrap().heading = "h".repeat(81);
    cases.push((invalid, "segment heading"));
    let mut invalid = valid();
    invalid.new = vec![new("outside")];
    invalid.new[0].topics = vec![String::from("Invalid Topic")];
    cases.push((invalid, "outside the window"));
    let mut invalid = valid();
    invalid.new = vec![new("outside"), new("outside")];
    cases.push((invalid, "outside the window"));
    let mut invalid = valid();
    invalid.new = vec![new("a-2"), new("u-2")];
    cases.push((invalid, "transcript order"));
    let mut invalid = valid();
    invalid.new = vec![new("u-2"), new("u-2")];
    cases.push((invalid, "distinct"));
    let mut invalid = valid();
    invalid.summary = format!("{}\n## Injected", "s".repeat(1201));
    cases.push((invalid, "Summary"));
    let mut invalid = valid();
    invalid.goals = format!("{}\n## Injected", "g".repeat(601));
    cases.push((invalid, "Goals"));
    let mut invalid = valid();
    invalid.next = vec!["n".repeat(999)];
    invalid.topics = vec![String::from("Invalid Topic")];
    cases.push((invalid, "next"));
    let mut invalid = valid();
    invalid.open.as_mut().unwrap().text.clear();
    cases.push((invalid, "1-900"));
    let mut invalid = valid();
    invalid.open.as_mut().unwrap().text = String::from("# Injected heading");
    cases.push((invalid, "heading line"));
    let mut invalid = valid();
    invalid.new = vec![new("u-2"); 4];
    cases.push((invalid, "at most 3"));
    for (bad, reason) in cases {
        let models = fixed(Ok(bad));
        let report = drive(&setup.ctx, &models, &[ON.parse().unwrap()], false);
        assert_eq!(report.passes[0].error_code, Some("session_answer_invalid"));
        let asked = models.asked.borrow();
        let compressed = models.compressed.borrow();
        assert_eq!(asked.len() + compressed.len(), 2);
        let correction = compressed.first().map_or_else(
            || asked[1].correction.as_deref().unwrap(),
            |request| request.correction.as_str(),
        );
        assert!(correction.contains(reason), "{correction}");
        assert_eq!(setup.record_text(), before);
        assert!(setup.due());
    }
}

#[test]
fn new_segments_derive_ranges_and_sealed_text_is_absent_from_later_requests() {
    let setup = Setup::new();
    setup.switch_on();
    setup.run(&fixed(Ok(answer())));
    let mut turns = vec![
        line("user", "u-2", "Finish first thread."),
        line("assistant", "a-2", "Second thread."),
        line("user", "u-3", "Third thread."),
    ];
    for (index, turn) in turns.iter_mut().enumerate() {
        turn["timestamp"] = json!(format!("2026-11-03T06:0{}:00Z", index + 1));
    }
    setup.append(&turns);
    setup.mark_due();
    let mut session_answer = answer();
    session_answer.new.clear();
    session_answer.open = Some(SegmentAnswer {
        heading: String::from("First thread"),
        text: String::from("UNIQUE SEALED FIRST TEXT"),
        topics: Vec::new(),
        related: Vec::new(),
    });
    session_answer.new = ["a-2", "u-3"]
        .map(|id| NewSegmentAnswer {
            starts_at: id.to_owned(),
            heading: format!("Thread {id}"),
            text: format!("Body {id}"),
            topics: vec![String::from("ci")],
            related: vec![String::from("repo:scribe")],
        })
        .to_vec();
    assert_eq!(setup.run(&fixed(Ok(session_answer)))[0].result, "written");
    let record = setup
        .ctx
        .store()
        .session(&ON.parse().unwrap())
        .unwrap()
        .record;
    assert_eq!(record.log.len(), 3);
    assert_eq!(record.log[0].last_message.as_deref(), Some("u-2"));
    assert_eq!(record.log[0].windows.get(), 2);
    assert_eq!(record.log[1].first_message.as_deref(), Some("a-2"));
    assert_eq!(record.log[1].last_message.as_deref(), Some("a-2"));
    assert_eq!(record.log[1].windows.get(), 1);
    assert_eq!(
        record.log[1].from,
        time::macros::datetime!(2026-11-03 06:02 UTC)
    );
    assert_eq!(
        record.log[0].to,
        time::macros::datetime!(2026-11-03 06:01 UTC)
    );
    let file_before = setup.record_text();
    let sealed_body = file_before
        .split("## Log\n")
        .nth(1)
        .unwrap()
        .split("### 3.")
        .next()
        .unwrap();
    setup.append(&[line("assistant", "a-3", "Continue third thread.")]);
    setup.mark_due();
    let models = fixed(Ok(answer()));
    setup.run(&models);
    let asked = models.asked.borrow();
    let record = asked[0].previous.as_ref().unwrap();
    assert_eq!(record.sealed.len(), 2);
    assert_eq!(record.open.as_ref().unwrap().text, "Body u-3");
    assert!(!asked[0].prompt().contains("UNIQUE SEALED FIRST TEXT"));
    assert!(!asked[0].prompt().contains("Body a-2"));
    assert!(asked[0].prompt().contains("First thread"));
    let after = setup.record_text();
    assert_eq!(
        after
            .split("## Log\n")
            .nth(1)
            .unwrap()
            .split("### 3.")
            .next()
            .unwrap(),
        sealed_body
    );
}

#[test]
fn windows_seal_at_the_configured_limit_and_the_last_final_window() {
    for (limit, final_pass) in [(3, false), (2, false), (3, true)] {
        let setup = Setup::new();
        setup.write(
            ON,
            &(0..7)
                .map(|index| line("user", &format!("m-{index}"), "Work."))
                .collect::<Vec<_>>(),
        );
        setup.switch_on();
        let config = setup.ctx.store().root().join("config.toml");
        std::fs::write(
            &config,
            format!("[catalog]\nwindow_messages = 1\nsegment_windows = {limit}\n"),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        if final_pass {
            setup
                .ctx
                .store()
                .update_control(|state| control::mark_final(state, &ON.parse().unwrap()))
                .unwrap();
        }
        let models = fixed(Ok(answer()));
        let report = setup.run(&models);
        let record = setup
            .ctx
            .store()
            .session(&ON.parse().unwrap())
            .unwrap()
            .record;
        assert_eq!(record.log.len(), if limit == 3 { 3 } else { 4 });
        for segment in &record.log[..record.log.len() - 1] {
            assert_eq!(segment.windows.get(), limit);
            assert_eq!(segment.state, scribe_core::SegmentState::Sealed);
        }
        assert_eq!(
            record.log.last().unwrap().state,
            if final_pass {
                scribe_core::SegmentState::Sealed
            } else {
                scribe_core::SegmentState::Open
            }
        );
        assert_eq!(
            report[0].segments_sealed,
            record
                .log
                .iter()
                .filter(|segment| segment.state == scribe_core::SegmentState::Sealed)
                .count()
        );
        assert_eq!(models.asked.borrow().len(), 7);
        assert_eq!(models.asked.borrow()[6].final_pass, final_pass);
    }
}

fn prepare_step(ctx: &Context, input: serde_json::Value) -> serde_json::Value {
    let input: PrepareInput = serde_json::from_value(input).unwrap();
    let Outcome::PassPrepared(prepared) =
        session::exec_unaudited(ctx, Command::PassPrepare(input, ctx.host())).unwrap()
    else {
        panic!("prepared window");
    };
    serde_json::to_value(&*prepared).unwrap()
}

/// One apply, or the refusal's debug text.
fn apply_step(ctx: &Context, input: serde_json::Value) -> Result<serde_json::Value, String> {
    let input: ApplyInput = serde_json::from_value(input).unwrap();
    match session::exec_unaudited(ctx, Command::PassApply(Box::new(input), ctx.host())) {
        Ok(Outcome::PassApplied(applied)) => Ok(serde_json::to_value(&*applied).unwrap()),
        Ok(_) => panic!("applied answer"),
        Err(err) => Err(format!("{err:?}")),
    }
}

fn switch_of(setup: &Setup) -> scribe_core::SessionControl {
    let id: SessionId = ON.parse().unwrap();
    setup
        .ctx
        .store()
        .control()
        .unwrap()
        .get(&id)
        .unwrap()
        .clone()
}

#[test]
fn a_forged_cursor_tally_basis_or_status_is_refused_before_any_write() {
    let setup = Setup::new();
    setup.switch_on();
    let prepared = prepare_step(&setup.ctx, json!({}));
    assert_eq!(prepared["needs_model"], true);
    let cursor = prepared["cursor"].clone();
    let basis = prepared["basis"].clone();
    let switch = switch_of(&setup);
    let mut fill = answer();
    fill.new[0].starts_at = String::from("u-1");

    // A raised slot count in the tally.
    let mut forged = cursor.clone();
    forged["tally"]["candidates"] = json!(99);
    let err = apply_step(
        &setup.ctx,
        json!({"basis": basis, "cursor": forged, "answer": fill}),
    )
    .unwrap_err();
    assert!(err.contains("cursor was changed"), "{err}");

    // More sessions than the run admitted, or a lowered remaining count.
    for (field, value) in [("sessions", json!([ON, NEVER])), ("remaining", json!(5))] {
        let mut forged = cursor.clone();
        forged[field] = value;
        let input: PrepareInput =
            serde_json::from_value(json!({"progress": [{"cursor": forged}]})).unwrap();
        let err =
            session::exec_unaudited(&setup.ctx, Command::PassPrepare(input, setup.ctx.host()))
                .map(|_| ())
                .unwrap_err();
        assert!(
            format!("{err:?}").contains("cursor was changed"),
            "{field}: {err:?}"
        );
    }

    // A flipped final-window flag in the basis.
    let mut forged = basis.clone();
    forged["last_window"] = json!(!basis["last_window"].as_bool().unwrap());
    let err = apply_step(
        &setup.ctx,
        json!({"basis": forged, "cursor": cursor, "answer": fill}),
    )
    .unwrap_err();
    assert!(err.contains("basis was changed"), "{err}");

    // A final retry whose first answer was valid: the forwarded status
    // does not match the recomputed one, so the retry answer is not used.
    let err = apply_step(
        &setup.ctx,
        json!({
            "basis": basis, "cursor": cursor, "answer": fill, "retry_answer": fill,
            "repair": true, "previous_status": "retry_window",
        }),
    )
    .unwrap_err();
    assert!(err.contains("previous_status"), "{err}");

    assert_eq!(
        switch_of(&setup),
        switch,
        "no refusal backs the session off"
    );

    // The unchanged request still commits: no refusal wrote a record.
    let applied = apply_step(
        &setup.ctx,
        json!({"basis": basis, "cursor": cursor, "answer": fill}),
    )
    .unwrap();
    assert_eq!(applied["status"], "written", "{applied}");
}

#[test]
fn a_transcript_error_between_prepare_and_apply_fails_the_pass_and_backs_off() {
    use std::os::unix::fs::PermissionsExt;
    let setup = Setup::new();
    setup.switch_on();
    let prepared = prepare_step(&setup.ctx, json!({}));
    let mut fill = answer();
    fill.new[0].starts_at = String::from("u-1");
    // A group-writable transcript fails its provenance check.
    std::fs::set_permissions(setup.transcript(ON), std::fs::Permissions::from_mode(0o620)).unwrap();
    let before = setup.ctx.now();
    let applied = apply_step(
        &setup.ctx,
        json!({"basis": prepared["basis"], "cursor": prepared["cursor"], "answer": fill}),
    )
    .unwrap();
    let after = setup.ctx.now();
    assert_eq!(applied["status"], "failed", "{applied}");
    assert_eq!(applied["error_code"], "provenance_failed", "{applied}");
    assert_eq!(applied["pass"]["result"], "failed");
    assert_eq!(applied["cursor"]["next"], 1, "the run moves on");
    assert_eq!(applied["cursor"]["remaining"], 1);
    let switch = switch_of(&setup);
    assert!(switch.due);
    assert_eq!(switch.consecutive_failures, 1);
    let retry_after = switch.retry_after.unwrap();
    let five = time::Duration::minutes(5);
    assert!(before + five <= retry_after && retry_after <= after + five);
    // The next run waits out the backoff instead of failing on it again.
    let next = prepare_step(&setup.ctx, json!({}));
    assert_eq!(next["done"], true, "{next}");
    assert_eq!(next["cursor"]["remaining"], 1);
}

#[test]
fn a_failed_activity_moves_the_run_on_with_the_failure_code() {
    let setup = Setup::new();
    setup.switch_on();
    let prepared = prepare_step(&setup.ctx, json!({}));
    let failure = FailInput {
        basis: serde_json::from_value(prepared["basis"].clone()).unwrap(),
        error_code: None,
        reason: None,
        errors: vec![
            Some(String::from(
                "cli subprocess exceeded 120s wall-clock timeout",
            )),
            None,
        ],
        alternate_errors: Vec::new(),
        crew: None,
        alternate_crew: None,
    };
    let Outcome::PassFailed(report) = session::exec_unaudited(
        &setup.ctx,
        Command::PassFail(Box::new(failure), setup.ctx.host()),
    )
    .unwrap() else {
        panic!("failure backoff");
    };
    let payload = report.pass.expect("failure backoff");
    assert_eq!(payload.error_code, Some("model_timeout"));
    assert_eq!(switch_of(&setup).consecutive_failures, 1);

    // The job's apply after the fallback: no answer, no second backoff.
    let applied = apply_step(
        &setup.ctx,
        json!({"basis": prepared["basis"], "cursor": prepared["cursor"], "answer": [null, null]}),
    )
    .unwrap();
    assert_eq!(applied["status"], "failed", "{applied}");
    assert_eq!(applied["pass"], json!(null));
    assert_eq!(applied["cursor"]["next"], 1);
    assert_eq!(applied["cursor"]["remaining"], 1);
    assert_eq!(switch_of(&setup).consecutive_failures, 1);

    // The fallback's carry step passes the moved cursor through.
    let carried = apply_step(
        &setup.ctx,
        json!({
            "basis": prepared["basis"], "cursor": applied["cursor"], "answer": [null, null],
            "repair": true, "previous_status": "failed",
        }),
    )
    .unwrap();
    assert_eq!(carried["status"], "idle");
    let done = prepare_step(
        &setup.ctx,
        json!({"progress": [{"cursor": carried["cursor"]}]}),
    );
    assert_eq!(done["done"], true, "{done}");

    // Provider markers name an unavailable model.
    setup
        .ctx
        .store()
        .update_control(|state| {
            state
                .sessions
                .get_mut(&ON.parse().unwrap())
                .unwrap()
                .retry_after = None;
        })
        .unwrap();
    let prepared = prepare_step(&setup.ctx, json!({}));
    let failure = FailInput {
        basis: serde_json::from_value(prepared["basis"].clone()).unwrap(),
        error_code: None,
        reason: None,
        errors: vec![
            None,
            Some(String::from(
                "[provider_unavailable] provider=claude not logged in",
            )),
        ],
        alternate_errors: Vec::new(),
        crew: None,
        alternate_crew: None,
    };
    let Outcome::PassFailed(report) = session::exec_unaudited(
        &setup.ctx,
        Command::PassFail(Box::new(failure), setup.ctx.host()),
    )
    .unwrap() else {
        panic!("failure backoff");
    };
    let payload = report.pass.expect("failure backoff");
    assert_eq!(payload.error_code, Some("model_unavailable"));
}

#[test]
fn the_first_window_starts_after_the_deadline_and_no_later_session_does() {
    let setup = Setup::new();
    setup.write(NEVER, &[line("user", "n-1", "Second session turn.")]);
    setup.switch_on();
    let other: SessionId = NEVER.parse().unwrap();
    setup
        .ctx
        .store()
        .update_control(|state| control::switch(state, &other, &Switch::On, setup.ctx.now()))
        .unwrap();
    let past = setup.ctx.now().unix_timestamp() - 1;
    let prepared = prepare_step(&setup.ctx, json!({"deadline_epoch_s": past}));
    assert_eq!(
        prepared["needs_model"], true,
        "the run's first window starts"
    );
    let mut fill = answer();
    fill.new[0].starts_at = prepared["window_request"]["messages"][0]["uuid"]
        .as_str()
        .unwrap()
        .to_owned();
    fill.terms.clear();
    let applied = apply_step(
        &setup.ctx,
        json!({"basis": prepared["basis"], "cursor": prepared["cursor"], "answer": fill}),
    )
    .unwrap();
    assert_eq!(applied["status"], "written", "{applied}");
    let next = prepare_step(
        &setup.ctx,
        json!({"deadline_epoch_s": past, "progress": [{"cursor": applied["cursor"]}]}),
    );
    assert_eq!(next["done"], true, "no later session starts: {next}");
    assert_eq!(next["cursor"]["remaining"], 0);
    assert_eq!(next["cursor"]["sessions"].as_array().unwrap().len(), 2);
    assert_eq!(
        next["cursor"]["next"], 1,
        "the second session is left for the next run"
    );

    // The job's own cutoff is 50 seconds after its first prepare.
    let before = setup.ctx.now().unix_timestamp();
    let fresh = prepare_step(&setup.ctx, json!({}));
    let after = setup.ctx.now().unix_timestamp();
    let start_by = fresh["cursor"]["start_by"].as_i64().unwrap();
    let cutoff = scribe_core::app::session::PASS_START_BY_SECONDS;
    assert!(before + cutoff <= start_by && start_by <= after + cutoff);
}
