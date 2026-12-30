//! `session catalog` and the `scribe-session-catalog` job's steps with fixed
//! answers (2_design.md §5.8, §19.3.3): a never-switched session is switched
//! on with `cataloged_by`, every window runs, an ended transcript is marked
//! final and off, a live one stays due, and a failure resumes without
//! moving `since`.

use scribe_core::app::session::{self as app, ApplyStatus, Command, Outcome, PassReport};
use scribe_core::composition::Context;
use scribe_core::composition::Env as AppEnv;
use scribe_core::control::{self, Switch};
use scribe_core::models::{
    NewSegmentAnswer, SegmentAnswer, SessionAnswer, SessionHeader, SessionWindowInput, TermAnswer,
};
use scribe_core::testing::StoreTestReads;
use scribe_core::testing::ViewTestReads;
use scribe_core::{AuthorKind, Project, Provider, SessionId, SessionStatus};
use serde_json::json;
use std::cell::RefCell;
use std::os::unix::fs::PermissionsExt;
use time::format_description::well_known::Rfc3339;

use crate::command::session::catalog::{self, CatalogArgs};
use crate::command::tests::fixture::{private_dir_all, private_tempdir};
use crate::output::Output;
use crate::output::pass_failure;

const ID: &str = "0a1b2c3d-0000-4000-8000-0000000000c1";

const DEFINED: &str = "by graduate to level 4 I mean a crew that merges without review";

/// The distill activity's fixed answer, and how many windows asked for it.
struct FakeModels {
    answer: Result<SessionAnswer, (&'static str, &'static str)>,
    asked: RefCell<usize>,
}

impl FakeModels {
    fn session(
        &self,
        request: &SessionWindowInput,
    ) -> Result<SessionAnswer, (&'static str, &'static str)> {
        *self.asked.borrow_mut() += 1;
        self.answer.clone().map(|mut answer| {
            if answer
                .new
                .first()
                .is_some_and(|segment| segment.starts_at == "auto")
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

    fn session_header(&self) -> Result<SessionHeader, (&'static str, &'static str)> {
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
        let root = dir.path().join("root");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
        let ctx = Context::resolve(Some(&root), &env).unwrap();
        let setup = Self { dir, ctx };
        setup.config("[catalog]\nwindow_messages = 1\n");
        setup
    }

    fn config(&self, text: &str) {
        let path = self.ctx.store().root().join("config.toml");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    fn transcript(&self) -> std::path::PathBuf {
        self.dir
            .path()
            .join(format!("home/.claude/projects/-work/{ID}.jsonl"))
    }

    fn codex_transcript(&self) -> std::path::PathBuf {
        self.dir.path().join(format!(
            "home/.codex/sessions/2026/12/10/rollout-2026-12-10T00-00-00-{ID}.jsonl"
        ))
    }

    fn write_at(&self, lines: &[(&str, &str, &str)]) {
        let text = lines
            .iter()
            .map(|(uuid, at, text)| {
                format!(
                    "{}\n",
                    json!({
                        "type": "user",
                        "uuid": uuid,
                        "timestamp": at,
                        "cwd": "/nonexistent/work/scribe",
                        "message": {"role": "user", "content": text}
                    })
                )
            })
            .collect::<String>();
        self.write_transcript_at(&self.transcript(), &text);
    }

    fn write_codex_at(&self, lines: &[(&str, &str, &str)]) {
        let mut rows = vec![json!({
            "type": "session_meta",
            "payload": {
                "id": ID,
                "source": "vscode",
                "thread_source": "user",
                "cwd": "/nonexistent/work/scribe",
            }
        })];
        rows.extend(lines.iter().map(|(uuid, at, text)| {
            json!({
                "timestamp": at,
                "type": "response_item",
                "payload": {
                    "type": "message",
                    "role": "user",
                    "id": uuid,
                    "content": [{"type": "input_text", "text": text}],
                    "internal_chat_message_metadata_passthrough": {
                        "turn_id": "t-1",
                        "content_item_kinds": ["user.text"],
                        "content_item_metadata": [{"provenance": {"type": "user"}}],
                    },
                },
            })
        }));
        let text = rows
            .iter()
            .map(|row| format!("{row}\n"))
            .collect::<String>();
        self.write_transcript_at(&self.codex_transcript(), &text);
    }

    fn write_transcript_at(&self, path: &std::path::Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
        // Owner-only, as Claude Code writes it: the umask must not decide it.
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    fn stamp(&self, ago: time::Duration) -> String {
        (self.ctx.now() - ago).format(&Rfc3339).unwrap()
    }

    fn args_by(&self, author: &str, project: Option<&str>) -> CatalogArgs {
        CatalogArgs {
            id: ID.parse().unwrap(),
            author: author.parse().unwrap(),
            project: project.map(|slug| slug.parse::<Project>().unwrap()),
        }
    }

    fn run(
        &self,
        models: &FakeModels,
        project: Option<&str>,
    ) -> Result<PassReport, crate::error::CliError> {
        self.job(models, "opus", project)
    }

    fn run_by(
        &self,
        models: &FakeModels,
        author: &str,
    ) -> Result<PassReport, crate::error::CliError> {
        self.job(models, author, None)
    }

    /// `session catalog` (the switch), then the `scribe-session-catalog`
    /// job's window loop with `models`' fixed answer, as the job runs it:
    /// prepare, apply, at most one targeted retry, and on an activity
    /// failure the fail step then apply without an answer. One report for
    /// the run, as the in-process catalog returned.
    fn job(
        &self,
        models: &FakeModels,
        author: &str,
        project: Option<&str>,
    ) -> Result<PassReport, crate::error::CliError> {
        let Output::Pass(mut report) =
            catalog::run_unaudited(&self.args_by(author, project), &self.ctx)?
        else {
            panic!("session catalog returns a pass report");
        };
        let step = |command: Command<'_>| app::exec_unaudited(&self.ctx, command).unwrap();
        let host = self.ctx.host();
        let selection = json!({
            "sessions": [report.passes[0].session],
            "catalog": {"author": author, "project": project},
        });
        let mut progress = json!([]);
        let mut pass = report.passes[0].clone();
        let mut windows = 0;
        let mut merge = |next: &scribe_core::app::session::PassPayload| {
            windows += next.windows;
            pass = next.clone();
            pass.windows = windows;
        };
        for _ in 0..25 {
            let mut input = selection.clone();
            input["progress"] = progress.clone();
            let Outcome::PassPrepared(prepared) = step(Command::PassPrepare(
                serde_json::from_value(input).unwrap(),
                host.clone(),
            )) else {
                panic!("a prepared window");
            };
            prepared.settled.iter().for_each(&mut merge);
            if prepared.done {
                break;
            }
            let cursor = json!(prepared.cursor);
            if !prepared.needs_model {
                progress = json!([{"cursor": cursor}]);
                continue;
            }
            let basis = json!(prepared.basis);
            let request: SessionWindowInput =
                serde_json::from_value(prepared.window_request.clone().unwrap()).unwrap();
            let apply = |input: serde_json::Value| {
                let Outcome::PassApplied(applied) = step(Command::PassApply(
                    Box::new(serde_json::from_value(input).unwrap()),
                    host.clone(),
                )) else {
                    panic!("an applied window");
                };
                applied
            };
            let applied = match models.session(&request) {
                Ok(answer) => {
                    let first = json!({"basis": basis, "cursor": cursor, "answer": answer});
                    let applied = apply(first.clone());
                    match applied.status {
                        ApplyStatus::RetryHeader | ApplyStatus::RetryWindow => {
                            let mut last = first;
                            if applied.status == ApplyStatus::RetryHeader {
                                last["header"] = json!(models.session_header().unwrap());
                            } else {
                                last["retry_answer"] = json!(models.session(&request).unwrap());
                            }
                            last["cursor"] = json!(applied.cursor);
                            last["repair"] = json!(true);
                            last["previous_status"] = json!(applied.status);
                            last["correction"] = json!(applied.correction);
                            apply(last)
                        }
                        ApplyStatus::Idle | ApplyStatus::Written | ApplyStatus::Failed => applied,
                    }
                }
                Err((code, reason)) => {
                    let Outcome::PassFailed(failed) = step(Command::PassFail(
                        Box::new(
                            serde_json::from_value(json!({
                                "basis": basis, "error_code": code, "reason": reason,
                            }))
                            .unwrap(),
                        ),
                        host.clone(),
                    )) else {
                        panic!("a failed window");
                    };
                    if let Some(failed) = &failed.pass {
                        merge(failed);
                    }
                    apply(json!({"basis": basis, "cursor": cursor}))
                }
            };
            if let Some(next) = &applied.pass {
                merge(next);
            }
            progress = json!([{"cursor": applied.cursor}]);
        }
        report.passes = vec![pass];
        Ok(report)
    }

    fn id(&self) -> SessionId {
        ID.parse().unwrap()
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
        related: Vec::new(),
        terms: vec![TermAnswer {
            term: String::from("graduate to level 4"),
            said: String::from(DEFINED),
            message: String::from("u-1"),
        }],
    }
}

fn fake(answer: Result<SessionAnswer, (&'static str, &'static str)>) -> FakeModels {
    FakeModels {
        answer,
        asked: RefCell::new(0),
    }
}

#[test]
fn an_ended_transcript_is_cataloged_final_and_off_with_no_entries() {
    let setup = Setup::new();
    let old = setup.stamp(time::Duration::hours(25));
    setup.write_at(&[
        ("u-1", &old, &format!("Crews. {DEFINED}.")),
        ("u-2", &old, "And the second window."),
    ]);
    let models = fake(Ok(answer()));
    let report = setup.run(&models, None).unwrap();
    assert!(report.switch_written);
    assert_eq!(report.passes[0].result, "written");
    assert_eq!(report.passes[0].windows, 2);
    assert!(*models.asked.borrow() >= 2);

    let view = setup.ctx.store().session(&setup.id()).unwrap();
    assert_eq!(view.record.status, SessionStatus::Final);
    assert!(
        view.record
            .log
            .iter()
            .all(|segment| segment.origin == scribe_core::SegmentOrigin::Catalog)
    );
    let by = view.record.cataloged_by.unwrap();
    assert_eq!(by.by.kind, AuthorKind::Agent);
    assert_eq!(by.by.name.as_str(), "opus");
    assert_eq!(view.record.project.as_str(), "scribe");
    assert_eq!(
        view.record.on_since,
        view.control.as_ref().unwrap().since.unwrap()
    );
    let control = view.control.unwrap();
    assert!(!control.on && !control.due);
    assert!(control.cataloged_by.is_some());
    assert!(
        setup
            .ctx
            .store()
            .list_entries(&scribe_core::EntryFilter::default())
            .unwrap()
            .listing
            .items
            .is_empty(),
        "catalog writes no entries to the store"
    );
    assert!(!setup.ctx.store().root().join("entries").exists());

    let again = setup.run(&fake(Ok(answer())), None).unwrap_err();
    assert_eq!(again.code(), "session_cataloged");
}

#[test]
fn a_slash_scribe_on_switch_is_refused_before_any_model_call() {
    let setup = Setup::new();
    let recent = setup.stamp(time::Duration::hours(1));
    setup.write_at(&[("u-1", &recent, "Already switched.")]);
    setup
        .ctx
        .store()
        .update_control(|state| control::switch(state, &setup.id(), &Switch::On, setup.ctx.now()))
        .unwrap();
    let models = fake(Ok(answer()));
    let err = setup.run(&models, None).unwrap_err();
    assert_eq!(err.code(), "session_cataloged");
    assert_eq!(*models.asked.borrow(), 0);
    assert!(setup.ctx.store().session(&setup.id()).is_err());
}

#[test]
fn a_failed_catalog_resumes_without_moving_since_or_who_cataloged_it() {
    let setup = Setup::new();
    let recent = setup.stamp(time::Duration::hours(1));
    setup.write_at(&[("u-1", &recent, &format!("Crews. {DEFINED}."))]);
    let failing = fake(Err(("model_malformed", "not JSON")));
    let failed = setup.run(&failing, None).unwrap();
    assert!(failed.switch_written);
    assert_eq!(failed.passes[0].result, "failed");
    let message = pass_failure(&failed).unwrap().to_string();
    assert!(message.contains("session catalog"), "{message}");
    let control = setup.ctx.store().control().unwrap();
    let first = control.get(&setup.id()).unwrap();
    let since = first.since.unwrap();
    let at = first.cataloged_by.as_ref().unwrap().at;
    assert!(first.on && first.due);
    assert!(first.retry_after.is_some());
    assert!(setup.ctx.store().session(&setup.id()).is_err());

    let models = fake(Ok(answer()));
    let resumed = setup.run(&models, Some("orbit")).unwrap();
    assert!(!resumed.switch_written);
    assert_eq!(resumed.passes[0].result, "written");
    let view = setup.ctx.store().session(&setup.id()).unwrap();
    let control = view.control.unwrap();
    assert_eq!(control.since, Some(since));
    assert_eq!(control.cataloged_by.unwrap().at, at);
    assert!(
        control.on && control.due,
        "a transcript under a day old stays due"
    );
    assert_eq!(control.consecutive_failures, 0);
    assert!(control.retry_after.is_none());
    // The first record did not exist yet, so this run's --project applies.
    assert_eq!(view.record.project.as_str(), "orbit");
    assert_eq!(view.record.cataloged_by.unwrap().at, at);
}

#[test]
fn a_live_catalog_keeps_the_recorded_project_when_resumed_with_another() {
    let setup = Setup::new();
    let recent = setup.stamp(time::Duration::hours(1));
    setup.write_at(&[("u-1", &recent, &format!("Crews. {DEFINED}."))]);
    let models = fake(Ok(answer()));
    setup.run(&models, Some("orbit")).unwrap();
    let mut text = std::fs::read_to_string(setup.transcript()).unwrap();
    text.push_str(&format!(
        "{}\n",
        json!({
            "type": "user",
            "uuid": "u-2",
            "timestamp": recent,
            "cwd": "/nonexistent/work/scribe",
            "message": {"role": "user", "content": "A second window."}
        })
    ));
    std::fs::write(setup.transcript(), text).unwrap();
    std::fs::set_permissions(setup.transcript(), std::fs::Permissions::from_mode(0o600)).unwrap();
    setup.run(&fake(Ok(answer())), Some("scribe")).unwrap();
    let record = setup.ctx.store().session(&setup.id()).unwrap().record;
    assert_eq!(record.project.as_str(), "orbit");
    assert_eq!(record.passes, 2);
    assert!(
        record
            .log
            .iter()
            .all(|segment| segment.origin == scribe_core::SegmentOrigin::Catalog)
    );
    let control = setup.ctx.store().control().unwrap();
    let switch = control.get(&setup.id()).unwrap();
    assert!(switch.on && switch.due);
}

#[test]
fn an_agent_catalog_is_recorded_as_an_agent_and_no_cli_catalog_records_the_user() {
    let setup = Setup::new();
    let old = setup.stamp(time::Duration::hours(25));
    setup.write_at(&[("u-1", &old, &format!("Crews. {DEFINED}."))]);

    // Every reserved name of `AuthorName::is_reserved` is refused before any
    // switch or model call, the legacy `daniel` included; `--author user` has
    // no terminal exception (the user catalogs through `/scribe catalog <id>`
    // in their prompt).
    for name in [
        "user",
        "daniel",
        "scribe",
        "consistency",
        "session-pass",
        "tag-retired",
    ] {
        let models = fake(Ok(answer()));
        let err = setup.run_by(&models, name).unwrap_err();
        assert_eq!(err.code(), "reserved_author", "{name}");
        assert_eq!(*models.asked.borrow(), 0);
    }
    assert!(
        setup
            .ctx
            .store()
            .control()
            .unwrap()
            .get(&setup.id())
            .is_none()
    );

    // The same call under an agent's own name catalogs, recorded as agent.
    let models = fake(Ok(answer()));
    let report = setup.run_by(&models, "opus").unwrap();
    assert!(report.switch_written);
    let by = setup
        .ctx
        .store()
        .session(&setup.id())
        .unwrap()
        .record
        .cataloged_by
        .unwrap()
        .by;
    assert_eq!(by.kind, AuthorKind::Agent);
    assert_eq!(by.name.as_str(), "opus");
}

#[test]
fn a_user_catalog_switch_is_finished_by_session_catalog_and_keeps_user() {
    let setup = Setup::new();
    let old = setup.stamp(time::Duration::hours(25));
    setup.write_at(&[("u-1", &old, &format!("Crews. {DEFINED}."))]);
    // What `/scribe catalog <id>` writes: the switch, no window, stored as the
    // user (the typed hook's `Author::user()`).
    let begun = catalog::begin(&setup.ctx, &setup.id(), scribe_core::Author::user()).unwrap();
    assert!(begun.wrote_switch);
    assert!(setup.ctx.store().session(&setup.id()).is_err());
    let switch = setup
        .ctx
        .store()
        .control()
        .unwrap()
        .get(&setup.id())
        .cloned()
        .unwrap();
    let by = switch.cataloged_by.unwrap().by;
    assert_eq!(by.kind, AuthorKind::User);
    assert_eq!(by.name.as_str(), "user");

    // An agent running the windows resumes it; the attribution stays the user's.
    let report = setup.run(&fake(Ok(answer())), None).unwrap();
    assert!(!report.switch_written);
    let view = setup.ctx.store().session(&setup.id()).unwrap();
    assert_eq!(view.record.status, SessionStatus::Final);
    assert_eq!(view.record.cataloged_by.unwrap().by.kind, AuthorKind::User);
    assert!(!view.control.unwrap().on);
}

#[test]
fn a_user_catalog_switch_is_finished_as_a_catalog_by_an_ordinary_pass() {
    let setup = Setup::new();
    let old = setup.stamp(time::Duration::hours(25));
    setup.write_at(&[("u-1", &old, &format!("Crews. {DEFINED}."))]);
    catalog::begin(&setup.ctx, &setup.id(), scribe_core::Author::user()).unwrap();

    use scribe_core::app::session::{self, Command, Outcome, PrepareInput};
    let Outcome::PassPrepared(prepared) = session::exec_unaudited(
        &setup.ctx,
        Command::PassPrepare(PrepareInput::default(), setup.ctx.host()),
    )
    .unwrap() else {
        panic!("prepared window")
    };
    let mut answer = answer();
    answer.new[0].starts_at = "u-1".into();
    let input = serde_json::from_value(serde_json::json!({
       "basis": prepared.basis, "cursor": prepared.cursor, "answer": answer,
    }))
    .unwrap();
    let Outcome::PassApplied(applied) = session::exec_unaudited(
        &setup.ctx,
        Command::PassApply(Box::new(input), setup.ctx.host()),
    )
    .unwrap() else {
        panic!("applied window")
    };
    assert_eq!(applied.pass.unwrap().result, "written");
    let view = setup.ctx.store().session(&setup.id()).unwrap();
    assert_eq!(view.record.status, SessionStatus::Final);
    assert!(
        view.record
            .log
            .iter()
            .all(|segment| segment.origin == scribe_core::SegmentOrigin::Catalog)
    );
    assert_eq!(view.record.cataloged_by.unwrap().by.kind, AuthorKind::User);
    let control = view.control.unwrap();
    assert!(!control.on && !control.due);
}

#[test]
fn an_empty_transcript_stays_due_and_calls_no_model() {
    let setup = Setup::new();
    std::fs::write(setup.transcript(), "").unwrap();
    std::fs::set_permissions(setup.transcript(), std::fs::Permissions::from_mode(0o600)).unwrap();
    let models = fake(Ok(answer()));
    let report = setup.run(&models, None).unwrap();
    assert!(report.switch_written);
    assert_eq!(report.passes[0].result, "waiting");
    assert_eq!(*models.asked.borrow(), 0);
    assert!(setup.ctx.store().session(&setup.id()).is_err());
    let control = setup.ctx.store().control().unwrap();
    let switch = control.get(&setup.id()).unwrap();
    assert!(switch.on && switch.due);
    assert!(switch.cataloged_by.is_some());
}

#[test]
fn a_slash_scribe_on_that_lands_while_the_catalog_waits_for_the_lock_is_not_overwritten() {
    let setup = Setup::new();
    let recent = setup.stamp(time::Duration::hours(1));
    setup.write_at(&[("u-1", &recent, "A live session.")]);
    let store = setup.ctx.store();
    let setup = &setup;
    let (held_tx, held_rx) = std::sync::mpsc::channel();
    let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();

    let (switched, begun) = std::thread::scope(|scope| {
        // The user's `/scribe on` holds the store lock; the catalog starts
        // while it is held and can only gate once it is released.
        let on = scope.spawn(move || {
            store
                .update_control(|state| {
                    control::switch(state, &setup.id(), &Switch::On, setup.ctx.now());
                    state
                        .sessions
                        .get_mut(&setup.id())
                        .unwrap()
                        .pending_links
                        .push(scribe_core::SessionLink {
                            kind: scribe_core::LinkType::Continues,
                            session: "0a1b2c3d-0000-4000-8000-0000000000c9".parse().unwrap(),
                        });
                    held_tx.send(()).unwrap();
                    go_rx.recv().unwrap();
                })
                .unwrap();
        });
        held_rx.recv().unwrap();
        let catalog = scope.spawn(move || {
            catalog::begin(
                &setup.ctx,
                &setup.id(),
                scribe_core::Author::agent("opus".parse().unwrap()),
            )
        });
        go_tx.send(()).unwrap();
        on.join().unwrap();
        let begun = catalog.join().unwrap();
        (store.control().unwrap().get(&setup.id()).cloned(), begun)
    });

    assert_eq!(
        begun.err().map(|error| error.code()),
        Some("session_cataloged")
    );
    let switch = switched.unwrap();
    assert!(
        switch.cataloged_by.is_none(),
        "the catalog overwrote /scribe on"
    );
    assert_eq!(switch.pending_links.len(), 1);
}

#[test]
fn the_notice_prints_the_job_input_in_the_documented_key_order() {
    // The notice is the text the CLI prints. Its `--input` flags read
    // `session`, `author`, optional `project`, and optional `provider`
    // (2_design.md §19.3.3); Claude Code omits `provider`.
    let notice = |project: Option<&str>| {
        let setup = Setup::new();
        let old = setup.stamp(time::Duration::hours(25));
        setup.write_at(&[("u-1", &old, &format!("Crews. {DEFINED}."))]);
        let Output::Pass(report) =
            catalog::run_unaudited(&setup.args_by("opus", project), &setup.ctx).unwrap()
        else {
            panic!("session catalog returns a pass report");
        };
        report.notices.concat()
    };
    assert_eq!(
        notice(None),
        format!(
            "the catalog switch is on; run orbit run job scribe-session-catalog --input session={ID} --input author=opus to write its windows"
        )
    );
    assert_eq!(
        notice(Some("scribe")),
        format!(
            "the catalog switch is on; run orbit run job scribe-session-catalog --input session={ID} --input author=opus --input project=scribe to write its windows"
        )
    );
}

/// Run the generated command through Bash with `orbit` replaced by a stub
/// that prints its received arguments as NUL-delimited words.
fn parse_orbit_inputs(notice: &str) -> Vec<(String, String)> {
    let command = notice
        .split_once("; run ")
        .map(|(_, command)| command)
        .expect("catalog notice includes the Orbit command")
        .strip_suffix(" to write its windows")
        .expect("catalog notice ends with its instruction");
    let script = format!("orbit() {{ printf '%s\\0' \"$@\"; }}\n{command}");
    let output = std::process::Command::new("bash")
        .arg("-c")
        .arg(script)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{command}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let words: Vec<String> = output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|word| !word.is_empty())
        .map(|word| String::from_utf8(word.to_vec()).unwrap())
        .collect();
    assert_eq!(
        &words[..3],
        ["run", "job", "scribe-session-catalog"],
        "{command}"
    );
    assert_eq!((words.len() - 3) % 2, 0, "{command}");
    words[3..]
        .chunks_exact(2)
        .map(|pair| {
            assert_eq!(pair[0], "--input", "{command}");
            let (key, value) = pair[1]
                .split_once('=')
                .unwrap_or_else(|| panic!("not a key=value Orbit input: {}", pair[1]));
            (key.to_owned(), value.to_owned())
        })
        .collect()
}

#[test]
fn punctuation_bearing_project_round_trips_as_one_orbit_input_in_key_order() {
    let project = "team/release(v2)";
    let notice_for = |provider: Provider| {
        let setup = Setup::new();
        let old = setup.stamp(time::Duration::hours(25));
        let text = format!("Crews. {DEFINED}.");
        let lines = [("u-1", old.as_str(), text.as_str())];
        let ctx = setup.ctx.with_provider(provider);
        match provider {
            Provider::ClaudeCode => setup.write_at(&lines),
            Provider::Codex => setup.write_codex_at(&lines),
            Provider::Antigravity => panic!("catalog notices do not support Antigravity"),
        }
        let Output::Pass(report) =
            catalog::run_unaudited(&setup.args_by("opus", Some(project)), &ctx).unwrap()
        else {
            panic!("session catalog returns a pass report");
        };
        report.notices.concat()
    };

    let claude_notice = notice_for(Provider::ClaudeCode);
    assert!(
        claude_notice.contains("--input 'project=team/release(v2)'"),
        "{claude_notice}"
    );
    assert_eq!(
        parse_orbit_inputs(&claude_notice),
        [
            ("session".to_owned(), ID.to_owned()),
            ("author".to_owned(), "opus".to_owned()),
            ("project".to_owned(), project.to_owned()),
        ]
    );

    let codex_notice = notice_for(Provider::Codex);
    assert_eq!(
        parse_orbit_inputs(&codex_notice),
        [
            ("session".to_owned(), ID.to_owned()),
            ("author".to_owned(), "opus".to_owned()),
            ("project".to_owned(), project.to_owned()),
            ("provider".to_owned(), "codex".to_owned()),
        ]
    );
}
