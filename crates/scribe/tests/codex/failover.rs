//! Session-pass timeouts and the cross-crew failover over synthetic long
//! Codex histories, driven step by step as the `scribe-session-pass` job runs
//! them (`plugin/.orbit-plugin/jobs/session_pass.yaml`). A deterministic
//! model stands in for each activity: it answers a synthetic reference or
//! fails with Orbit's wall-clock timeout. The durations it reports stand in
//! for the clock, so no test waits and no live model or transcript is used.

use serde_json::{Value, json};
use std::collections::BTreeSet;

use super::subject::{Codex, ID};
use crate::support::command::Exit::{Capture, Success};
use crate::support::command::Input::Cli;
use crate::support::command::{Json, with_env};
use crate::support::{self, Fixture, text};

/// A second, healthy session beside the stalled one.
const HEALTHY: &str = "22222222-3333-4444-8555-666666666666";

/// What Orbit reports for an agent activity that ran out of its wall clock.
const TIMEOUT: &str = "cli subprocess exceeded 300s wall-clock timeout";

/// An opt-in `write` tag that catches "what if we ..." ideas.
const IDEA_TAG: &str = concat!(
    r#"[tags.idea]
action = true
description = "a future consideration worth revisiting"
[tags.idea.capture]
from = "user"
route = "write"
triggers = ["what if we"]
criteria = "The user proposes something that could be built, changed or tried, "#,
    r#"and the session does not carry it out."
not = "A direction to act now; a preference; a question of fact."
"#,
);

/// How one model attempt ends.
enum Reply {
    /// A valid answer after this many milliseconds.
    Answer(Value, u64),
    /// The activity's wall clock ran out.
    Timeout,
}

/// One loop iteration of the job: each step's output and the model calls.
struct Iteration {
    prepare: Value,
    failover: Value,
    apply: Value,
    carry: Value,
    fail: Option<Value>,
    /// `(crew, stage)` for each activity started.
    calls: Vec<(String, &'static str)>,
}

impl Iteration {
    fn written(&self) -> bool {
        self.apply["status"] == "written" || self.carry["status"] == "written"
    }

    fn session(&self) -> Option<&str> {
        self.prepare["basis"]["session_id"].as_str()
    }

    /// The window's message ids.
    fn messages(&self) -> Vec<String> {
        self.prepare["window_request"]["messages"]
            .as_array()
            .map(|messages| {
                messages
                    .iter()
                    .map(|message| message["uuid"].as_str().unwrap().to_owned())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Every model attempt the job's steps reported for this window.
    fn attempts(&self) -> Vec<Value> {
        let mut all = Vec::new();
        for output in [Some(&self.apply), Some(&self.carry), self.fail.as_ref()]
            .into_iter()
            .flatten()
        {
            all.extend(output["attempts"].as_array().cloned().unwrap_or_default());
        }
        all
    }
}

/// The plugin config, with the crew pool `crews`.
fn config(fixture: &Fixture, crews: &[&str]) -> Value {
    json!({
        "root": fixture.root(),
        "codex_home": fixture.home().join(".codex"),
        "transcripts": "",
        "session_distill_crew": "haiku",
        "session_distill_crews": crews,
    })
}

fn tool(fixture: &Fixture, config: &Value, name: &str, input: Value) -> Value {
    support::pass::plugin_tool(fixture, &[], name, input, config)
        .unwrap_or_else(|out| panic!("{name}: {}", text(&out.stdout)))
}

/// The provider each synthetic crew runs on.
fn provider(crew: &str) -> &'static str {
    match crew {
        "haiku" => "claude",
        "luna" => "codex",
        _ => "other",
    }
}

/// One activity worker and its skipped twin: the fan-in output and errors.
/// `required` is the activity's `required_provider`: like Orbit 0.61.0 and
/// later, the stand-in refuses a crew on another provider before launch.
fn activity(
    model: &mut impl FnMut(&str, &Value) -> Reply,
    calls: &mut Vec<(String, &'static str)>,
    (crew, required): (&str, &Value),
    request: &Value,
    stage: &'static str,
) -> (Value, Value) {
    if let Some(required) = required.as_str() {
        assert_eq!(
            provider(crew),
            required,
            "Orbit refuses {stage} on crew {crew}: it requires provider {required}"
        );
    }
    calls.push((crew.to_owned(), stage));
    match model(crew, request) {
        Reply::Answer(answer, ms) => {
            let mut output = support::pass::orbit_output(&answer);
            output["provider"] = json!(provider(crew));
            output["duration_ms"] = json!(ms);
            (json!([output, null]), json!([null, null]))
        }
        Reply::Timeout => (json!([null, null]), json!([TIMEOUT, null])),
    }
}

/// Run the job's loop as `session_pass.yaml` orders its steps.
fn job(
    fixture: &Fixture,
    config: &Value,
    selection: Value,
    model: impl FnMut(&str, &Value) -> Reply,
) -> Vec<Iteration> {
    job_with_draw(fixture, config, selection, None, model)
}

/// Optionally control the two-crew draw to exercise each routing direction.
fn job_with_draw(
    fixture: &Fixture,
    config: &Value,
    selection: Value,
    draw: Option<(&str, &str)>,
    mut model: impl FnMut(&str, &Value) -> Reply,
) -> Vec<Iteration> {
    let skipped = || (json!([null, null]), json!([null, null]));
    let none = json!([null, null]);
    let mut progress = json!([]);
    let mut iterations = Vec::new();
    for _ in 0..25 {
        let mut input = selection.clone();
        input["progress"] = progress.clone();
        let mut prepare = tool(fixture, config, "session-pass-prepare", input);
        if prepare["done"] == true {
            break;
        }
        if let Some((first, other)) = draw {
            prepare["session_distill_crew"] = json!(first);
            prepare["session_distill_alternate_crew"] = json!(other);
        }
        let needs_model = prepare["needs_model"] == true;
        let mut calls = Vec::new();
        let crew = prepare["session_distill_crew"].as_str().unwrap().to_owned();
        let required = prepare["session_required_provider"].clone();
        let (distill, distill_errors) = if needs_model {
            activity(
                &mut model,
                &mut calls,
                (&crew, &required),
                &prepare["window_request"],
                "first",
            )
        } else {
            skipped()
        };
        let failover = tool(
            fixture,
            config,
            "session-pass-failover",
            json!({"errors": distill_errors, "crew": prepare["session_distill_alternate_crew"]}),
        );
        let (alternate, alternate_errors) = if failover["retry"] == true {
            activity(
                &mut model,
                &mut calls,
                (failover["crew"].as_str().unwrap(), &required),
                &prepare["window_request"],
                "alternate",
            )
        } else {
            skipped()
        };
        let mut fail = (needs_model && distill == none && alternate == none).then(|| {
            tool(
                fixture,
                config,
                "session-pass-fail",
                json!({
                    "basis": prepare["basis"], "errors": distill_errors,
                    "alternate_errors": alternate_errors,
                    "crew": prepare["session_distill_crew"], "alternate_crew": failover["crew"],
                }),
            )
        });
        let routed = json!({
            "basis": prepare["basis"], "cursor": prepare["cursor"],
            "answer": distill, "alternate_answer": alternate,
            "crew": prepare["session_distill_crew"], "alternate_crew": failover["crew"],
        });
        let apply = tool(fixture, config, "session-pass-apply", routed.clone());
        let (header, header_errors) = if apply["status"] == "retry_header" {
            let crew = prepare["session_header_crew"].as_str().unwrap().to_owned();
            activity(
                &mut model,
                &mut calls,
                (&crew, &required),
                &apply["header_request"],
                "header",
            )
        } else {
            skipped()
        };
        let (retry, retry_errors) = if apply["status"] == "retry_window" {
            let crew = apply["answered_by"].as_str().unwrap().to_owned();
            activity(
                &mut model,
                &mut calls,
                (&crew, &required),
                &apply["window_request"],
                "correction",
            )
        } else {
            skipped()
        };
        for (status, output, errors) in [
            ("retry_header", &header, &header_errors),
            ("retry_window", &retry, &retry_errors),
        ] {
            if apply["status"] == status && *output == none {
                fail = Some(tool(
                    fixture,
                    config,
                    "session-pass-fail",
                    json!({"basis": prepare["basis"], "errors": errors}),
                ));
            }
        }
        let mut last = routed;
        last["cursor"] = apply["cursor"].clone();
        last["retry_answer"] = retry;
        last["header"] = header;
        last["header_crew"] = prepare["session_header_crew"].clone();
        last["correction"] = apply["correction"].clone();
        last["repair"] = json!(true);
        last["previous_status"] = apply["status"].clone();
        let carry = tool(fixture, config, "session-pass-apply", last);
        progress = json!([{"cursor": carry["cursor"]}]);
        iterations.push(Iteration {
            prepare,
            failover,
            apply,
            carry,
            fail,
            calls,
        });
    }
    iterations
}

/// A user turn of the synthetic history: a decision, an open question or a
/// correction, in turn.
fn user_text(turn: usize) -> String {
    match turn % 3 {
        0 => format!("Decision {turn}: keep widget-{turn} compact."),
        1 => format!("Open question {turn}: should widget-{turn} ship first?"),
        _ => format!("Correction {turn}: widget-{turn} is blue, not red."),
    }
}

/// A long synthetic Codex history for session `id`: `/scribe on`, then
/// `turns` answered user turns, switched on by its Stop hook. Returns its
/// message ids in order.
fn history(fixture: &Fixture, id: &str, prefix: &str, turns: usize) -> Vec<String> {
    let mut codex = Codex::new(fixture);
    if id != ID {
        codex.path = codex
            .path
            .with_file_name(format!("rollout-2026-11-12T00-00-00-{id}.jsonl"));
        codex.rows[0]["payload"]["id"] = json!(id);
    }
    let mut ids = vec![format!("{prefix}-on")];
    codex.typed(&ids[0], "t", "/scribe on");
    for turn in 0..turns {
        let (user, reply) = (
            format!("{prefix}-u{turn:02}"),
            format!("{prefix}-a{turn:02}"),
        );
        codex.typed(&user, "t", &user_text(turn));
        codex.reply(&reply, &format!("Noted item {turn}."));
        ids.extend([user, reply]);
    }
    codex.write();
    let mut payload = codex.payload("Stop", "t", "");
    payload["session_id"] = json!(id);
    fixture.check(
        with_env(
            &["--provider", "codex", "hook", "stop"],
            "GITHUB_TOKEN",
            "synthetic-fixture-token-value",
        ),
        Success.stdin(payload.to_string().as_bytes()),
    );
    ids
}

/// Six messages a window, so a long history takes many windows.
fn small_windows(fixture: &Fixture) {
    fixture.create_private_dir_all(&fixture.root());
    let path = fixture.root().join("config.toml");
    std::fs::write(&path, "[catalog]\nwindow_messages=6\n").unwrap();
    support::make_private(&path);
}

/// The user's own turns in a window request.
fn user_turns(request: &Value) -> Vec<(String, String)> {
    request["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|message| message["role"] == "user")
        .map(|message| {
            (
                message["uuid"].as_str().unwrap().to_owned(),
                message["text"].as_str().unwrap().to_owned(),
            )
        })
        .filter(|(_, text)| !text.starts_with("/scribe"))
        .collect()
}

/// The synthetic reference answer for a window: its decisions and
/// corrections in a new segment from its first message, its open questions
/// as next steps, and one term quoting its first user turn by id.
fn reference(request: &Value) -> Value {
    let turns = user_turns(request);
    let settled: Vec<&str> = turns
        .iter()
        .map(|(_, text)| text.as_str())
        .filter(|text| text.starts_with("Decision") || text.starts_with("Correction"))
        .collect();
    let open: Vec<&str> = turns
        .iter()
        .map(|(_, text)| text.as_str())
        .filter(|text| text.starts_with("Open question"))
        .collect();
    let first = request["messages"][0]["uuid"].clone();
    let terms: Vec<Value> = turns
        .first()
        .map(|(id, said)| {
            let term = said
                .split_whitespace()
                .find(|word| word.starts_with("widget-"));
            json!({"term": term.unwrap().trim_end_matches(['.', '?']), "said": said, "message": id})
        })
        .into_iter()
        .collect();
    let text = if settled.is_empty() {
        "No decision in this window.".to_owned()
    } else {
        settled.join(" ")
    };
    json!({
        "title": "Widget plan",
        "summary": "The user settled the widget plan window by window.",
        "goals": "Settle the widget plan",
        "next": open,
        "topics": ["widgets"],
        "related": [],
        "terms": terms,
        "new": [{
            "heading": format!("From {}", first.as_str().unwrap()),
            "text": text,
            "topics": ["widgets"],
            "related": [],
            "starts_at": first,
        }],
    })
}

/// The committed windows' messages, in order.
fn committed(iterations: &[&Iteration], session: &str) -> Vec<String> {
    iterations
        .iter()
        .filter(|iteration| iteration.written() && iteration.session() == Some(session))
        .flat_map(|iteration| iteration.messages())
        .collect()
}

/// Minutes from the stalled session's last failure to its next retry.
fn backoff_minutes(fixture: &Fixture) -> i64 {
    let conn = rusqlite::Connection::open(fixture.root().join("scribe.db")).unwrap();
    let (code, at): (String, String) = conn
        .query_row(
            "SELECT code, at FROM pass_failures WHERE session = ?1",
            [ID],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(code, "model_timeout");
    let parse = |at: &str| {
        time::OffsetDateTime::parse(at, &time::format_description::well_known::Rfc3339).unwrap()
    };
    let switch = &support::control(&fixture.root())["sessions"][ID];
    (parse(switch["retry_after"].as_str().unwrap()) - parse(&at)).whole_minutes()
}

fn show(fixture: &Fixture, id: &str) -> Value {
    fixture.check(Cli(&["session", "show", id, "--log", "--json"]), Json)
}

/// The committed windows hold every message of the history once, in order,
/// and the record matches the reference: each window's decisions and
/// corrections in its segment, each term quoted from its own message, and
/// the last window's open questions as next steps.
fn assert_complete_and_matches_reference(
    fixture: &Fixture,
    ids: &[String],
    iterations: &[&Iteration],
    session: &str,
) {
    let messages = committed(iterations, session);
    let unique: BTreeSet<&String> = messages.iter().collect();
    assert_eq!(
        unique.len(),
        messages.len(),
        "a message was distilled twice"
    );
    let start = ids.iter().position(|id| *id == messages[0]).unwrap();
    assert_eq!(messages, ids[start..], "a message was skipped or reordered");
    assert!(
        start <= 1,
        "the history's turns were all distilled: {start}"
    );
    let record = show(fixture, session);
    assert_eq!(record["scribed_through"], json!(ids.last().unwrap()));
    let windows: Vec<&Iteration> = iterations
        .iter()
        .copied()
        .filter(|iteration| iteration.written() && iteration.session() == Some(session))
        .collect();
    let log = record["log"].as_array().unwrap();
    assert_eq!(log.len(), windows.len(), "{record}");
    for (segment, window) in log.iter().zip(&windows) {
        let expected = reference(&window.prepare["window_request"]);
        assert_eq!(segment["text"], expected["new"][0]["text"], "{segment}");
        assert_eq!(
            segment["first_message"],
            window.prepare["window_request"]["messages"][0]["uuid"]
        );
    }
    let terms: Vec<(String, String)> = record["terms"]
        .as_array()
        .unwrap()
        .iter()
        .map(|term| {
            (
                term["said"].as_str().unwrap().to_owned(),
                term["message"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    for window in &windows {
        if let Some((id, said)) = user_turns(&window.prepare["window_request"]).first() {
            assert!(
                terms.contains(&(said.clone(), id.clone())),
                "{said} from {id}: {terms:?}"
            );
        }
    }
    let last = reference(&windows.last().unwrap().prepare["window_request"]);
    let next: Vec<String> = last["next"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| format!("- {}", item.as_str().unwrap()))
        .collect();
    assert_eq!(record["next"], json!(next.join("\n")));
}

#[test]
fn a_timed_out_first_attempt_commits_on_the_other_crew_in_both_directions() {
    // Drive both legal draws explicitly: the first crew times out on every
    // window and the other one answers, regardless of the actual draw.
    for (first, other) in [("haiku", "luna"), ("luna", "haiku")] {
        let fixture = Fixture::new();
        small_windows(&fixture);
        let ids = history(&fixture, ID, "s", 12);
        let config = config(&fixture, &["haiku:50", "luna:50"]);
        let iterations = job_with_draw(
            &fixture,
            &config,
            json!({}),
            Some((first, other)),
            |crew, request| {
                if crew == first {
                    Reply::Timeout
                } else {
                    Reply::Answer(reference(request), 290_000)
                }
            },
        );
        let windows: Vec<&Iteration> = iterations.iter().filter(|it| it.written()).collect();
        assert!(windows.len() >= 4, "a long history takes many windows");
        for window in &windows {
            assert_eq!(window.prepare["session_distill_crew"], first);
            assert_eq!(window.prepare["session_distill_alternate_crew"], other);
            assert_eq!(
                window.failover,
                json!({"retry": true, "crew": other, "error_code": "model_timeout"})
            );
            assert_eq!(
                window.calls,
                [(first.to_owned(), "first"), (other.to_owned(), "alternate")]
            );
            assert!(window.fail.is_none(), "a window the alternate answered");
            assert_eq!(window.apply["answered_by"], other);
            assert_eq!(
                window.attempts(),
                [
                    json!({"stage": "first", "crew": first, "provider": null,
                        "duration_ms": null, "outcome": "model_timeout"}),
                    json!({"stage": "alternate", "crew": other, "provider": provider(other),
                        "duration_ms": 290_000, "outcome": "written"}),
                ]
            );
        }
        let all: Vec<&Iteration> = iterations.iter().collect();
        assert_complete_and_matches_reference(&fixture, &ids, &all, ID);
        let record = show(&fixture, ID);
        assert_eq!(record["failures"], 0);
        assert_eq!(record["last_error"], Value::Null);
        assert_eq!(record["retry_after"], Value::Null);
    }
}

#[test]
fn equal_weights_draw_both_crews_and_each_window_fails_over_to_the_other() {
    let fixture = Fixture::new();
    small_windows(&fixture);
    let ids = history(&fixture, ID, "s", 18);
    let config = config(&fixture, &["haiku:50", "luna:50"]);
    // The first attempt of every window times out, whichever crew drew it.
    let mut firsts = Vec::new();
    let iterations = job(&fixture, &config, json!({}), |crew, request| {
        let window = request["messages"][0]["uuid"].clone();
        if firsts.last() == Some(&window) {
            Reply::Answer(
                reference(request),
                if crew == "luna" { 140_000 } else { 130_000 },
            )
        } else {
            firsts.push(window);
            Reply::Timeout
        }
    });
    let windows: Vec<&Iteration> = iterations.iter().filter(|it| it.written()).collect();
    assert!(windows.len() >= 6, "{}", windows.len());
    for window in &windows {
        let first = window.prepare["session_distill_crew"].as_str().unwrap();
        let other = window.prepare["session_distill_alternate_crew"]
            .as_str()
            .unwrap();
        assert_ne!(first, other);
        assert!(["haiku", "luna"].contains(&first) && ["haiku", "luna"].contains(&other));
        assert_eq!(window.calls[1], (other.to_owned(), "alternate"));
        assert_eq!(window.apply["answered_by"], other);
    }
    let all: Vec<&Iteration> = iterations.iter().collect();
    assert_complete_and_matches_reference(&fixture, &ids, &all, ID);
}

#[test]
fn both_crews_timing_out_back_off_once_while_the_healthy_session_is_written() {
    let fixture = Fixture::new();
    small_windows(&fixture);
    let stalled = history(&fixture, ID, "s", 9);
    let healthy = history(&fixture, HEALTHY, "h", 3);
    let config = config(&fixture, &["haiku:50", "luna:50"]);
    // Every attempt at the stalled session times out on either crew; the
    // healthy session answers.
    let stalls = |_: &str, request: &Value| {
        if request["messages"][0]["uuid"]
            .as_str()
            .unwrap()
            .starts_with("s-")
        {
            Reply::Timeout
        } else {
            Reply::Answer(reference(request), 4_000)
        }
    };
    let run = job(&fixture, &config, json!({}), stalls);
    let failed: Vec<&Iteration> = run
        .iter()
        .filter(|it| it.session() == Some(ID) && it.fail.is_some())
        .collect();
    assert_eq!(failed.len(), 1, "one failure record per window");
    let window = failed[0];
    assert_eq!(
        window.calls.len(),
        2,
        "one alternate attempt, then back off"
    );
    let fail = window.fail.as_ref().unwrap();
    assert_eq!(fail["pass"]["error_code"], "model_timeout");
    let first = window.prepare["session_distill_crew"].clone();
    let other = window.prepare["session_distill_alternate_crew"].clone();
    assert_eq!(
        fail["attempts"],
        json!([
            {"stage": "first", "crew": first, "provider": null, "duration_ms": null,
                "outcome": "model_timeout"},
            {"stage": "alternate", "crew": other, "provider": null, "duration_ms": null,
                "outcome": "model_timeout"},
        ])
    );
    assert!(fail["pass"]["retry_after"].is_string(), "{fail}");
    // The apply after the fallback moves on without a second backoff.
    assert_eq!(window.apply["status"], "failed");
    assert_eq!(window.apply["pass"], Value::Null);
    // The healthy session's whole history is written in the same run.
    let all: Vec<&Iteration> = run.iter().collect();
    assert_complete_and_matches_reference(&fixture, &healthy, &all, HEALTHY);
    // The stalled session keeps its due switch, with no record or cursor.
    let switch = &support::control(&fixture.root())["sessions"][ID];
    assert_eq!(switch["due"], true);
    assert_eq!(switch["consecutive_failures"], 1);
    let shown = fixture.check(Cli(&["session", "show", ID, "--json"]), Capture);
    assert_ne!(shown.status.code(), Some(0), "no record before a commit");

    // Repeated timeouts back off for 5, 10, 20, 40, then at most 60 minutes.
    let mut gaps = vec![backoff_minutes(&fixture)];
    let mut counts = Vec::new();
    for _ in 0..6 {
        support::set_switch(&fixture.root(), ID, "retry_after", "'2026-01-01T00:00:00Z'");
        let run = job(&fixture, &config, json!({}), stalls);
        let fail = run
            .iter()
            .find_map(|it| it.fail.clone())
            .expect("the stalled window failed again");
        let switch = &support::control(&fixture.root())["sessions"][ID];
        let retry = time::OffsetDateTime::parse(
            switch["retry_after"].as_str().unwrap(),
            &time::format_description::well_known::Rfc3339,
        )
        .unwrap();
        let reported = time::OffsetDateTime::parse(
            fail["pass"]["retry_after"].as_str().unwrap(),
            &time::format_description::well_known::Rfc3339,
        )
        .unwrap();
        assert_eq!(retry, reported);
        counts.push(switch["consecutive_failures"].as_u64().unwrap());
        gaps.push(backoff_minutes(&fixture));
        // The deferred session is named, with its last error and retry time,
        // by the run that skips it.
        let skipped = job(&fixture, &config, json!({}), stalls);
        assert!(skipped.iter().all(|it| it.session() != Some(ID)));
        let preview = fixture.check(Cli(&["session", "pass", "--json"]), Capture);
        let notice = text(&preview.stderr);
        assert!(
            notice.contains(&format!("{ID} model_timeout after")) && notice.contains("retry at"),
            "{notice}"
        );
    }
    assert_eq!(counts, [2, 3, 4, 5, 6, 7]);
    assert_eq!(gaps, [5, 10, 20, 40, 60, 60, 60], "bounded at an hour");

    // A success clears the backoff and the last error, and the cursor
    // advances through the whole history.
    support::set_switch(&fixture.root(), ID, "retry_after", "'2026-01-01T00:00:00Z'");
    let recovered = job(&fixture, &config, json!({}), |_, request| {
        Reply::Answer(reference(request), 200_000)
    });
    let all: Vec<&Iteration> = recovered.iter().collect();
    assert_complete_and_matches_reference(&fixture, &stalled, &all, ID);
    let record = show(&fixture, ID);
    assert_eq!(record["failures"], 0);
    assert_eq!(record["last_error"], Value::Null);
    assert_eq!(record["retry_after"], Value::Null);
    let switch = &support::control(&fixture.root())["sessions"][ID];
    assert_eq!(switch["consecutive_failures"], 0);
    assert_eq!(switch["due"], false);
}

#[test]
fn a_failing_session_shows_its_last_error_and_retry_time() {
    let fixture = Fixture::new();
    small_windows(&fixture);
    history(&fixture, ID, "s", 6);
    let config = config(&fixture, &["haiku:50", "luna:50"]);
    // The first window commits; the second times out on both crews.
    let mut answered = 0;
    let run = job(&fixture, &config, json!({}), |_, request| {
        if answered == 0 {
            answered += 1;
            Reply::Answer(reference(request), 4_000)
        } else {
            Reply::Timeout
        }
    });
    assert_eq!(run.iter().filter(|it| it.written()).count(), 1);
    let record = show(&fixture, ID);
    assert_eq!(record["failures"], 1, "{record}");
    assert_eq!(record["last_error"], "model_timeout");
    assert!(record["last_failed"].is_string());
    assert!(record["retry_after"].is_string());
    let listed: Value = fixture.check(Cli(&["session", "list", "--json"]), Json);
    assert_eq!(listed["sessions"][0]["last_error"], "model_timeout");
}

#[test]
fn slow_answers_past_the_old_budget_commit_on_the_primary_correction_and_deadline_paths() {
    let fixture = Fixture::new();
    small_windows(&fixture);
    let ids = history(&fixture, ID, "s", 12);
    let config = config(&fixture, &[]);
    // A deadline already past stands in for the clock: only the run's first
    // window starts, and it may run long and still commit.
    let past = time::OffsetDateTime::now_utc().unix_timestamp() - 1;
    let mut calls = 0;
    let first_run = job(
        &fixture,
        &config,
        json!({"deadline_epoch_s": past}),
        |_, request| {
            calls += 1;
            Reply::Answer(reference(request), 295_000)
        },
    );
    assert_eq!(calls, 1);
    assert_eq!(first_run.len(), 1);
    assert!(first_run[0].written());
    assert_eq!(
        first_run[0].attempts(),
        [
            json!({"stage": "first", "crew": "haiku", "provider": "claude",
            "duration_ms": 295_000, "outcome": "written"})
        ]
    );
    // With no pool, the single crew is drawn and there is no failover.
    assert_eq!(
        first_run[0].prepare["session_distill_alternate_crew"],
        Value::Null
    );
    // The rest commit on later runs: the first answer of the next window is
    // refused, and the correction goes to the crew that answered.
    let mut refused = false;
    let rest = job(&fixture, &config, json!({}), |_, request| {
        let mut answer = reference(request);
        if !refused && request["correction"].is_null() {
            refused = true;
            answer["new"][0]["starts_at"] = json!("not-a-window-message");
            return Reply::Answer(answer, 130_000);
        }
        Reply::Answer(answer, 250_000)
    });
    let corrected = rest
        .iter()
        .find(|it| it.apply["status"] == "retry_window")
        .expect("a refused first answer");
    assert_eq!(corrected.calls[1], ("haiku".to_owned(), "correction"));
    assert_eq!(corrected.carry["status"], "written");
    assert_eq!(
        corrected.attempts(),
        [
            json!({"stage": "first", "crew": "haiku", "provider": "claude",
                "duration_ms": 130_000, "outcome": "retry_window"}),
            json!({"stage": "correction", "crew": "haiku", "provider": "claude",
                "duration_ms": 250_000, "outcome": "written"}),
        ]
    );
    let all: Vec<&Iteration> = first_run.iter().chain(&rest).collect();
    assert_complete_and_matches_reference(&fixture, &ids, &all, ID);
}

/// A header-only refusal and the carry that settles it, as the job runs
/// `compress` and `carry`: the answer is `header` after `ms`, or none.
fn header_retry(header: Option<u64>) -> (Value, Value) {
    let fixture = Fixture::new();
    small_windows(&fixture);
    history(&fixture, ID, "s", 6);
    let mut config = config(&fixture, &["haiku:50", "luna:50"]);
    config["session_header_crew"] = json!("sonnet");
    let prepare = tool(&fixture, &config, "session-pass-prepare", json!({}));
    let crews = [
        prepare["session_distill_crew"].clone(),
        prepare["session_distill_alternate_crew"].clone(),
    ];
    assert!(
        !crews.contains(&json!("sonnet")),
        "the header crew is distinct"
    );
    assert_eq!(prepare["session_header_crew"], "sonnet");
    let answer = reference(&prepare["window_request"]);
    let mut over = answer.clone();
    over["summary"] = json!("s".repeat(1201));
    let mut input = json!({
        "basis": prepare["basis"], "cursor": prepare["cursor"],
        "answer": [support::pass::orbit_output(&over), null],
        "crew": prepare["session_distill_crew"], "alternate_crew": Value::Null,
    });
    let first = tool(&fixture, &config, "session-pass-apply", input.clone());
    assert_eq!(first["status"], "retry_header", "{first}");
    let mut output = json!(null);
    if let Some(ms) = header {
        output = support::pass::orbit_output(&support::pass::header(&answer));
        output["provider"] = json!("codex");
        output["duration_ms"] = json!(ms);
    }
    input["header"] = json!([output, null]);
    // The job's carry forwards the configured header crew, not a distillation crew.
    input["header_crew"] = prepare["session_header_crew"].clone();
    input["cursor"] = first["cursor"].clone();
    input["correction"] = first["correction"].clone();
    input["repair"] = json!(true);
    input["previous_status"] = first["status"].clone();
    let carry = tool(&fixture, &config, "session-pass-apply", input);
    (first, carry)
}

#[test]
fn the_header_attempt_names_its_configured_crew_on_success_and_on_no_answer() {
    let (first, carry) = header_retry(Some(3_000));
    assert_eq!(carry["status"], "written", "{carry}");
    // The first apply settles no header attempt; the carry reports it once.
    assert_eq!(first["attempts"].as_array().unwrap().len(), 1);
    assert_eq!(
        carry["attempts"],
        json!([{"stage": "header", "crew": "sonnet", "provider": "codex",
            "duration_ms": 3_000, "outcome": "written"}])
    );
    let (_, carry) = header_retry(None);
    assert_eq!(
        carry["attempts"],
        json!([{"stage": "header", "crew": "sonnet", "provider": null,
            "duration_ms": null, "outcome": "no_answer"}]),
        "{carry}"
    );
}

#[test]
fn a_window_commits_at_most_once_whatever_answers_arrive() {
    let fixture = Fixture::new();
    small_windows(&fixture);
    history(&fixture, ID, "s", 6);
    let config = config(&fixture, &["haiku:50", "luna:50"]);
    let prepare = tool(&fixture, &config, "session-pass-prepare", json!({}));
    let request = &prepare["window_request"];
    let output = |crew: &str| {
        let mut output = support::pass::orbit_output(&reference(request));
        output["provider"] = json!(provider(crew));
        json!([output, null])
    };
    let first = prepare["session_distill_crew"].clone();
    let other = prepare["session_distill_alternate_crew"].clone();
    // A first answer that arrives late beside the alternate's: the first
    // model's is checked, never both.
    let both = json!({
        "basis": prepare["basis"], "cursor": prepare["cursor"],
        "answer": output(first.as_str().unwrap()),
        "alternate_answer": output(other.as_str().unwrap()),
        "crew": first, "alternate_crew": other,
    });
    let applied = tool(&fixture, &config, "session-pass-apply", both.clone());
    assert_eq!(applied["status"], "written");
    assert_eq!(applied["answered_by"], first);
    assert_eq!(applied["attempts"].as_array().unwrap().len(), 1);
    let record = show(&fixture, ID);
    assert_eq!(record["passes"], 1);
    // Replaying the window, with either answer, writes nothing more.
    for replay in [
        both.clone(),
        json!({
            "basis": prepare["basis"], "cursor": prepare["cursor"], "answer": [null, null],
            "alternate_answer": output(other.as_str().unwrap()),
            "crew": first, "alternate_crew": other,
        }),
    ] {
        let again = tool(&fixture, &config, "session-pass-apply", replay);
        assert_eq!(again["status"], "failed", "{again}");
        assert_eq!(again["error_code"], "record_changed", "{again}");
    }
    let after = show(&fixture, ID);
    assert_eq!(after["passes"], 1);
    assert_eq!(after["log"], record["log"]);
    assert_eq!(after["updated"], record["updated"]);
}

#[test]
fn each_crew_alone_matches_the_same_reference_before_weights_change() {
    // The same history through each crew alone: the records match each
    // other and the reference, and each run's attempts name its provider.
    let mut records = Vec::new();
    for crew in ["haiku", "luna"] {
        let fixture = Fixture::new();
        small_windows(&fixture);
        let ids = history(&fixture, ID, "s", 9);
        let config = config(&fixture, &[crew]);
        let run = job(&fixture, &config, json!({}), |_, request| {
            Reply::Answer(reference(request), 60_000)
        });
        for window in run.iter().filter(|it| it.written()) {
            assert_eq!(window.prepare["session_distill_crew"], crew);
            assert_eq!(
                window.attempts()[0]["provider"],
                json!(provider(crew)),
                "{crew}"
            );
        }
        let all: Vec<&Iteration> = run.iter().collect();
        assert_complete_and_matches_reference(&fixture, &ids, &all, ID);
        let record = show(&fixture, ID);
        records.push(json!({
            "log": record["log"].as_array().unwrap().iter().map(|segment| json!({
                "text": segment["text"], "first": segment["first_message"],
            })).collect::<Vec<_>>(),
            "terms": record["terms"], "next": record["next"],
            "scribed_through": record["scribed_through"],
        }));
    }
    assert_eq!(records[0], records[1]);
}

#[test]
fn only_a_timeout_with_an_alternate_crew_fails_over() {
    let fixture = Fixture::new();
    let config = config(&fixture, &[]);
    for (errors, crew, retry, code) in [
        (
            json!([TIMEOUT, null]),
            json!("luna"),
            true,
            json!("model_timeout"),
        ),
        (
            json!([TIMEOUT, null]),
            json!(null),
            false,
            json!("model_timeout"),
        ),
        (
            json!([TIMEOUT, null]),
            json!("  "),
            false,
            json!("model_timeout"),
        ),
        (
            json!(["[provider_unavailable] provider=claude not logged in", null]),
            json!("luna"),
            false,
            json!("model_unavailable"),
        ),
        (
            json!(["[provider_capacity] request timeout", null]),
            json!("luna"),
            false,
            json!("model_unavailable"),
        ),
        (
            json!(["invalid timeout configuration", null]),
            json!("luna"),
            false,
            json!("model_failed"),
        ),
        (
            json!(["request timed out", null]),
            json!("luna"),
            false,
            json!("model_failed"),
        ),
        (
            json!(["exit status 1", null]),
            json!("luna"),
            false,
            json!("model_failed"),
        ),
        (json!([null, null]), json!("luna"), false, Value::Null),
    ] {
        let decided = tool(
            &fixture,
            &config,
            "session-pass-failover",
            json!({"errors": errors, "crew": crew}),
        );
        let expected_crew = if retry { crew.clone() } else { Value::Null };
        assert_eq!(
            decided,
            json!({"retry": retry, "crew": expected_crew, "error_code": code}),
            "{errors} {crew}"
        );
    }
}

#[test]
fn an_invalid_crew_pool_is_refused_before_any_write() {
    let fixture = Fixture::new();
    history(&fixture, ID, "s", 3);
    for crews in [
        json!(["haiku:50", "luna"]),
        json!(["haiku:0"]),
        json!("haiku"),
    ] {
        let mut config = config(&fixture, &[]);
        config["session_distill_crews"] = crews.clone();
        let reply =
            support::pass::plugin_tool(&fixture, &[], "session-pass-prepare", json!({}), &config)
                .unwrap_err();
        let reply: Value = serde_json::from_slice(&reply.stdout).unwrap();
        assert_eq!(reply["error"]["code"], "not_configured", "{crews} {reply}");
    }
    assert_eq!(
        support::control(&fixture.root())["sessions"][ID]["due"],
        true
    );
}

/// The provider binding as the shipped manifest defaults it, over a crew
/// pool and a header crew that would otherwise route elsewhere: Claude Code
/// windows to `haiku`, Codex windows to `luna`.
fn bound(fixture: &Fixture) -> Value {
    let mut config = config(fixture, &["haiku:50", "sonnet:50"]);
    config["transcripts"] = json!(fixture.home().join(".claude/projects"));
    config["session_header_crew"] = json!("sonnet");
    config["session_provider_only"] = json!(true);
    config["session_claude_code_crew"] = json!("haiku");
    config["session_codex_crew"] = json!("luna");
    config["session_antigravity_crew"] = json!("");
    config
}

/// A synthetic Claude Code session beside the Codex one: `turns` answered
/// user turns, switched on with `/scribe on`. Its message ids start `c-`.
fn claude_history(fixture: &Fixture, id: &str, turns: usize) {
    let path = fixture
        .home()
        .join(format!(".claude/projects/-synthetic/{id}.jsonl"));
    fixture.create_private_dir_all(path.parent().unwrap());
    let row = |kind: &str, uuid: &str, content: Value| {
        json!({
            "type": kind, "uuid": uuid, "timestamp": "2026-11-12T00:00:00Z",
            "cwd": "/synthetic", "sessionId": id,
            "message": {"role": kind, "content": content},
        })
        .to_string()
    };
    let mut rows = vec![row("user", "c-on", json!("/scribe on"))];
    for turn in 0..turns {
        rows.push(row(
            "user",
            &format!("c-u{turn:02}"),
            json!(user_text(turn)),
        ));
        rows.push(row(
            "assistant",
            &format!("c-a{turn:02}"),
            json!([{"type": "text", "text": format!("Noted item {turn}.")}]),
        ));
    }
    std::fs::write(&path, rows.join("\n") + "\n").unwrap();
    support::make_private(&path);
    fixture.check(
        Cli(&["hook", "user-prompt-submit"]),
        Success.stdin(
            json!({"session_id": id, "transcript_path": path, "cwd": "/synthetic",
                "prompt": "/scribe on"})
            .to_string()
            .as_bytes(),
        ),
    );
}

#[test]
fn a_bound_window_keeps_its_provider_crew_through_timeout_and_correction() {
    let fixture = Fixture::new();
    small_windows(&fixture);
    let ids = history(&fixture, ID, "s", 12);
    let config = bound(&fixture);
    // The first attempt times out: no alternate crew, so the window backs off.
    let stalled = job(&fixture, &config, json!({}), |_, _| Reply::Timeout);
    assert_eq!(stalled.len(), 1);
    assert_eq!(stalled[0].prepare["session_distill_crew"], "luna");
    assert_eq!(stalled[0].prepare["session_header_crew"], "luna");
    assert_eq!(stalled[0].prepare["session_required_provider"], "codex");
    assert_eq!(
        stalled[0].prepare["session_distill_alternate_crew"],
        Value::Null
    );
    assert_eq!(stalled[0].failover["retry"], false);
    assert_eq!(stalled[0].failover["crew"], Value::Null);
    assert!(stalled[0].fail.is_some());
    // Named, the session runs again; one refused answer is corrected on the
    // crew that answered.
    let mut refused = false;
    let rest = job(
        &fixture,
        &config,
        json!({"sessions": [ID]}),
        |_, request| {
            let mut answer = reference(request);
            if !refused && request["correction"].is_null() {
                refused = true;
                answer["new"][0]["starts_at"] = json!("not-a-window-message");
            }
            Reply::Answer(answer, 4_000)
        },
    );
    assert!(rest.iter().any(|it| it.apply["status"] == "retry_window"));
    for iteration in stalled.iter().chain(&rest) {
        for (crew, stage) in &iteration.calls {
            assert_eq!(crew, "luna", "{stage} left the Codex crew");
            assert_ne!(*stage, "alternate");
        }
    }
    let all: Vec<&Iteration> = rest.iter().collect();
    assert_complete_and_matches_reference(&fixture, &ids, &all, ID);
}

#[test]
fn a_mixed_queue_sends_each_window_to_its_own_transcript_provider() {
    const CLAUDE: &str = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
    let fixture = Fixture::new();
    small_windows(&fixture);
    history(&fixture, ID, "s", 6);
    claude_history(&fixture, CLAUDE, 6);
    let config = bound(&fixture);
    let mut seen = BTreeSet::new();
    let run = job(
        &fixture,
        &config,
        json!({"sessions": [ID, CLAUDE]}),
        |crew, request| {
            let first = request["messages"][0]["uuid"].as_str().unwrap();
            let expected = if first.starts_with("c-") {
                "haiku"
            } else {
                "luna"
            };
            assert_eq!(crew, expected, "window at {first}");
            seen.insert(crew.to_owned());
            Reply::Answer(reference(request), 4_000)
        },
    );
    assert_eq!(
        seen,
        BTreeSet::from(["haiku".to_owned(), "luna".to_owned()])
    );
    // Each window names its transcript's provider for Orbit to check the
    // crew against (ORB-37945).
    let mut required = BTreeSet::new();
    for iteration in &run {
        let prepare = &iteration.prepare;
        assert_eq!(
            prepare["session_header_crew"],
            prepare["session_distill_crew"]
        );
        let crew = prepare["session_distill_crew"].as_str().unwrap();
        assert_eq!(prepare["session_required_provider"], provider(crew));
        required.insert(provider(crew));
    }
    assert_eq!(required, BTreeSet::from(["claude", "codex"]));
}

#[test]
fn a_bound_apply_refuses_another_providers_crew_before_writing() {
    let fixture = Fixture::new();
    small_windows(&fixture);
    history(&fixture, ID, "s", 6);
    let config = bound(&fixture);
    let prepare = tool(&fixture, &config, "session-pass-prepare", json!({}));
    assert_eq!(prepare["session_distill_crew"], "luna");
    let answer = support::pass::orbit_output(&reference(&prepare["window_request"]));
    let input = json!({
        "basis": prepare["basis"], "cursor": prepare["cursor"],
        "answer": [answer, null], "crew": "luna", "alternate_crew": null,
    });
    let before = support::snapshot(&fixture.root());
    for (key, crew) in [
        ("crew", json!("haiku")),
        ("crew", json!("")),
        ("crew", Value::Null),
        ("alternate_crew", json!("haiku")),
        ("header_crew", json!("sonnet")),
        ("header_crew", json!("")),
    ] {
        let mut foreign = input.clone();
        foreign[key] = crew;
        let refused =
            support::pass::plugin_tool(&fixture, &[], "session-pass-apply", foreign, &config)
                .unwrap_err();
        let reply: Value = serde_json::from_slice(&refused.stdout).unwrap();
        assert_eq!(reply["error"]["code"], "invalid_input", "{key}: {reply}");
    }
    assert_eq!(support::snapshot(&fixture.root()), before);
    let applied = tool(&fixture, &config, "session-pass-apply", input);
    assert_eq!(applied["status"], "written", "{applied}");
    assert_eq!(applied["answered_by"], "luna");
}

#[test]
fn an_unbound_provider_or_misbound_crews_stop_before_any_model_call() {
    let fixture = Fixture::new();
    small_windows(&fixture);
    history(&fixture, ID, "s", 6);
    let refused = |change: &dyn Fn(&mut Value)| {
        let mut config = bound(&fixture);
        change(&mut config);
        let named = json!({"sessions": [ID]});
        let out = support::pass::plugin_tool(&fixture, &[], "session-pass-prepare", named, &config)
            .unwrap_err();
        let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert!(reply.get("output").is_none(), "{reply}");
        reply["error"]["code"].as_str().unwrap().to_owned()
    };
    // No crew for a named session's provider.
    assert_eq!(
        refused(&|config| config["session_codex_crew"] = json!("")),
        "not_configured"
    );
    // The automatic pass leaves that session waiting instead.
    let mut uncrewed = bound(&fixture);
    uncrewed["session_codex_crew"] = json!("");
    let waiting = tool(&fixture, &uncrewed, "session-pass-prepare", json!({}));
    assert_eq!(waiting["done"], true, "{waiting}");
    assert_eq!(waiting["needs_model"], false, "{waiting}");
    assert_eq!(waiting["cursor"]["remaining"], 1, "{waiting}");
    // One crew named for two providers cannot run as both.
    assert_eq!(
        refused(&|config| config["session_claude_code_crew"] = json!("luna")),
        "not_configured"
    );
    // A switch that is not a boolean is refused, not read as on or off.
    assert_eq!(
        refused(&|config| config["session_provider_only"] = json!("yes")),
        "not_configured"
    );
    // Turned off, the crew settings route as before.
    let mut off = bound(&fixture);
    off["session_provider_only"] = json!(false);
    let prepare = tool(&fixture, &off, "session-pass-prepare", json!({}));
    assert_eq!(prepare["needs_model"], true);
    assert_eq!(prepare["session_header_crew"], "sonnet");
    // No provider is required of Orbit: the crew settings may name any.
    assert_eq!(prepare["session_required_provider"], Value::Null);
    assert!(["haiku", "sonnet"].contains(&prepare["session_distill_crew"].as_str().unwrap()));
}

/// One Claude Code session whose single user turn is `said`, switched on
/// with `/scribe on`.
fn claude_said(fixture: &Fixture, id: &str, said: &str) {
    let path = fixture
        .home()
        .join(format!(".claude/projects/-synthetic/{id}.jsonl"));
    fixture.create_private_dir_all(path.parent().unwrap());
    let row = |kind: &str, uuid: &str, content: Value| {
        json!({
            "type": kind, "uuid": uuid, "timestamp": "2026-11-12T00:00:00Z",
            "cwd": "/synthetic", "sessionId": id,
            "message": {"role": kind, "content": content},
        })
        .to_string()
    };
    let rows = [
        row("user", "c-on", json!("/scribe on")),
        row("user", "c-u00", json!(said)),
        row(
            "assistant",
            "c-a00",
            json!([{"type": "text", "text": "Noted."}]),
        ),
    ];
    std::fs::write(&path, rows.join("\n") + "\n").unwrap();
    support::make_private(&path);
    fixture.check(
        Cli(&["hook", "user-prompt-submit"]),
        Success.stdin(
            json!({"session_id": id, "transcript_path": path, "cwd": "/synthetic",
                "prompt": "/scribe on"})
            .to_string()
            .as_bytes(),
        ),
    );
}

#[test]
fn a_bound_window_carries_no_words_recorded_through_another_provider() {
    const CLAUDE: &str = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
    const IDEA: &str = "What if we sharded widget-0 storage by month from 2027-01-04?";
    // The Claude Code record's own topic, coined term and open `now` title.
    const TOPIC: &str = "monthly-shards";
    const TERM: &str = "sharded";
    const NOW: &str = "Shard widget storage by month";
    // The Codex session's plan for the same date, under a title of the same
    // stem, and its own words.
    const CODEX_NOW: &str = "SHARD widget storage, by month";
    const CODEX_TEXT: &str = "The user plans monthly shards on disk-7.";
    const CODEX_SAID: &str = "I will shard widget-0 storage by month from 2027-01-04 on disk-7.";
    let fixture = Fixture::new();
    small_windows(&fixture);
    let path = fixture.root().join("config.toml");
    let base = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, format!("{base}\n{IDEA_TAG}")).unwrap();
    support::make_private(&path);
    // The Claude Code session records the idea, in the user's words.
    claude_said(&fixture, CLAUDE, IDEA);
    let config = bound(&fixture);
    job(
        &fixture,
        &config,
        json!({"sessions": [CLAUDE]}),
        |crew, request| {
            assert_eq!(crew, "haiku");
            let mut answer = reference(request);
            answer["candidates"] = json!([{"quote": IDEA, "message": "c-u00", "tag": "idea",
            "context": concat!("The user and the agent were planning widget storage. ",
                "The user suggested sharding it by month."),
            "subject": "widget storage", "outcome": "open"}]);
            answer["topics"] = json!([TOPIC]);
            answer["terms"] = json!([{"term": TERM, "said": IDEA, "message": "c-u00"}]);
            answer["memory"] = json!([{"kind": "now", "title": NOW,
                "text": "The user may shard widget storage by month.", "quote": IDEA,
                "message": "c-u00", "date": "2027-01-04", "now_kind": "plan", "update": null,
                "completes": null, "owner": "user"}]);
            answer["signal"] = json!(2);
            Reply::Answer(answer, 4_000)
        },
    );
    let listed = fixture.check(Cli(&["entry", "list", "--json"]), Json);
    assert_eq!(listed["entries"][0]["quote"], IDEA, "{listed}");
    let memory = fixture.check(Cli(&["memory", "show", "--json"]), Json);
    assert_eq!(memory["now"][0]["title"], NOW, "{memory}");
    // A Codex session in the same project raises a similar idea.
    let mut codex = Codex::new(&fixture);
    codex.rows[0]["payload"]["cwd"] = json!("/synthetic");
    codex.typed("s-on", "t", "/scribe on");
    codex.typed(
        "s-u00",
        "t",
        "What if we kept widget-0 storage on one disk?",
    );
    codex.reply("s-a00", "Noted.");
    codex.write();
    let mut payload = codex.payload("Stop", "t", "");
    payload["session_id"] = json!(ID);
    fixture.check(
        Cli(&["--provider", "codex", "hook", "stop"]),
        Success.stdin(payload.to_string().as_bytes()),
    );
    let window = |config: &Value| {
        let prepare = tool(
            &fixture,
            config,
            "session-pass-prepare",
            json!({"sessions": [ID]}),
        );
        assert_eq!(prepare["needs_model"], true, "{prepare}");
        prepare["window_request"].clone()
    };
    // Unbound, the Codex window lists the recorded idea so the model leaves
    // it out, and reuses the store's topics, terms and open `now` titles;
    // bound, none of the Claude session's words reach the Codex crew.
    let mut unbound = config.clone();
    unbound["session_provider_only"] = json!(false);
    let listed = |request: &Value, field: &str, key: Option<&str>| -> Vec<String> {
        request[field]
            .as_array()
            .unwrap_or_else(|| panic!("{field}: {request}"))
            .iter()
            .map(|item| key.map_or(item, |key| &item[key]))
            .map(|item| item.as_str().unwrap().to_owned())
            .collect()
    };
    for (request, bound) in [(window(&unbound), false), (window(&config), true)] {
        assert_eq!(!request.to_string().contains(IDEA), bound, "{request}");
        for (field, key, shared) in [
            ("topics", None, TOPIC),
            ("terms", None, TERM),
            ("memory_now", Some("title"), NOW),
        ] {
            assert_eq!(
                !listed(&request, field, key).contains(&shared.to_owned()),
                bound,
                "{field}: {request}"
            );
        }
    }
    // The Codex session states the plan too: the store keeps one item, its
    // sources both sessions and its words the last writer's, Codex's.
    codex.typed("s-u01", "t2", CODEX_SAID);
    codex.reply("s-a01", "Noted.");
    codex.write();
    let mut stop = codex.payload("Stop", "t2", "");
    stop["session_id"] = json!(ID);
    fixture.check(
        Cli(&["--provider", "codex", "hook", "stop"]),
        Success.stdin(stop.to_string().as_bytes()),
    );
    job(
        &fixture,
        &config,
        json!({"sessions": [ID]}),
        |crew, request| {
            assert_eq!(crew, "luna");
            let mut answer = reference(request);
            if user_turns(request).iter().any(|(id, _)| id == "s-u01") {
                answer["memory"] = json!([{"kind": "now", "title": CODEX_NOW,
                "text": CODEX_TEXT, "quote": CODEX_SAID, "message": "s-u01",
                "date": "2027-01-04", "now_kind": "plan", "update": null,
                "completes": null, "owner": "user"}]);
            }
            Reply::Answer(answer, 4_000)
        },
    );
    let item = "now/2027-01-04-shard-widget-storage-by-month";
    let shared = fixture.check(Cli(&["memory", "show", item, "--json"]), Json);
    assert_eq!(shared["title"], CODEX_NOW, "{shared}");
    assert_eq!(shared["sources"], json!([CLAUDE, ID]), "{shared}");
    // A later Claude Code window, bound: the shared item, whose sources span
    // providers, is not listed; once the Codex session is forgotten, none of
    // its words are left anywhere in the store to list.
    let claude = fixture
        .home()
        .join(format!(".claude/projects/-synthetic/{CLAUDE}.jsonl"));
    let mut rows = std::fs::read_to_string(&claude).unwrap();
    rows.push_str(
        &json!({"type": "user", "uuid": "c-u01", "timestamp": "2026-11-12T00:01:00Z",
            "cwd": "/synthetic", "sessionId": CLAUDE,
            "message": {"role": "user", "content": "Decision 1: keep widget-0 compact."}})
        .to_string(),
    );
    rows.push('\n');
    std::fs::write(&claude, rows).unwrap();
    let claude_window = || {
        let prepare = tool(
            &fixture,
            &config,
            "session-pass-prepare",
            json!({"sessions": [CLAUDE]}),
        );
        assert_eq!(prepare["needs_model"], true, "{prepare}");
        prepare["window_request"].to_string()
    };
    assert!(!claude_window().contains(CODEX_NOW));
    let short: Value = fixture.check(Cli(&["session", "show", ID, "--json"]), Json);
    let forget = format!("#scribe forget {}", short["short_id"].as_str().unwrap());
    codex.typed("s-u02", "t3", &forget);
    codex.write();
    let mut stop = codex.payload("Stop", "t3", "");
    stop["session_id"] = json!(ID);
    fixture.check(
        Cli(&["--provider", "codex", "hook", "stop"]),
        Success.stdin(stop.to_string().as_bytes()),
    );
    let forgotten: Value = fixture.check(Cli(&["session", "show", ID, "--json"]), Json);
    assert!(forgotten["forgotten"].is_string(), "{forgotten}");
    let request = claude_window();
    for words in [CODEX_NOW, CODEX_TEXT, "disk-7"] {
        assert!(!request.contains(words), "{words}: {request}");
    }
    let mut stack = vec![fixture.root()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let bytes = std::fs::read(&path).unwrap();
            for words in [CODEX_NOW, CODEX_TEXT, CODEX_SAID, "disk-7"] {
                assert!(
                    !bytes
                        .windows(words.len())
                        .any(|window| window == words.as_bytes()),
                    "{words} left in {}",
                    path.display()
                );
            }
        }
    }
}

#[test]
fn a_bound_window_lists_no_linked_session_of_another_provider() {
    const CLAUDE: &str = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
    // The Claude Code record a Codex window linked to it would carry to the
    // Codex crew.
    const TITLE: &str = "Claude Code widget plan";
    const SUMMARY: &str = "The user settled widget storage in Claude Code.";
    let fixture = Fixture::new();
    small_windows(&fixture);
    claude_said(&fixture, CLAUDE, "Decision 1: keep widget-0 compact.");
    let config = bound(&fixture);
    job(
        &fixture,
        &config,
        json!({"sessions": [CLAUDE]}),
        |crew, request| {
            assert_eq!(crew, "haiku");
            let mut answer = reference(request);
            answer["title"] = json!(TITLE);
            answer["summary"] = json!(SUMMARY);
            Reply::Answer(answer, 4_000)
        },
    );
    // The Codex session links to the Claude Code session in its first turn.
    let mut codex = Codex::new(&fixture);
    codex.rows[0]["payload"]["cwd"] = json!("/synthetic");
    codex.typed("s-on", "t", &format!("/scribe on --from {CLAUDE}"));
    codex.typed("s-u00", "t", "Keep widget-0 storage on one disk.");
    codex.reply("s-a00", "Noted.");
    codex.write();
    let mut payload = codex.payload("Stop", "t", "");
    payload["session_id"] = json!(ID);
    fixture.check(
        Cli(&["--provider", "codex", "hook", "stop"]),
        Success.stdin(payload.to_string().as_bytes()),
    );
    let window = |config: &Value| {
        let prepare = tool(
            &fixture,
            config,
            "session-pass-prepare",
            json!({"sessions": [ID]}),
        );
        assert_eq!(prepare["needs_model"], true, "{prepare}");
        prepare["window_request"].clone()
    };
    // Unbound, the Codex window carries the linked record's title and summary;
    // bound, neither reaches the Codex crew.
    let mut unbound = config.clone();
    unbound["session_provider_only"] = json!(false);
    let request = window(&unbound);
    assert_eq!(request["linked"][0]["session"], CLAUDE, "{request}");
    assert_eq!(request["linked"][0]["title"], TITLE, "{request}");
    assert_eq!(request["linked"][0]["summary"], SUMMARY, "{request}");
    let request = window(&config);
    assert!(!request.to_string().contains(TITLE), "{request}");
    assert!(!request.to_string().contains(SUMMARY), "{request}");
    // The pass the bound crew answers: its model requests leave both out.
    job(
        &fixture,
        &config,
        json!({"sessions": [ID]}),
        |crew, request| {
            assert_eq!(crew, "luna");
            assert!(!request.to_string().contains(TITLE), "{request}");
            assert!(!request.to_string().contains(SUMMARY), "{request}");
            Reply::Answer(reference(request), 4_000)
        },
    );
}

#[test]
fn a_provider_without_a_crew_waits_without_holding_back_the_others() {
    const CLAUDE: &str = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
    let fixture = Fixture::new();
    small_windows(&fixture);
    claude_said(&fixture, CLAUDE, "Decision 0: keep widget-0 compact.");
    let claude = fixture
        .home()
        .join(format!(".claude/projects/-synthetic/{CLAUDE}.jsonl"));
    fixture.check(
        Cli(&["hook", "stop"]),
        Success.stdin(
            json!({"session_id": CLAUDE, "cwd": "/synthetic", "transcript_path": claude})
                .to_string()
                .as_bytes(),
        ),
    );
    let ids = history(&fixture, ID, "s", 6);
    let mut config = bound(&fixture);
    config["session_claude_code_crew"] = json!("");
    // The automatic pass skips the uncrewed Claude session, run after run,
    // and the Codex session behind it is written.
    for _ in 0..2 {
        let run = job(&fixture, &config, json!({}), |crew, request| {
            assert_eq!(crew, "luna");
            Reply::Answer(reference(request), 4_000)
        });
        assert!(run.iter().all(|it| it.session() != Some(CLAUDE)));
    }
    assert_eq!(
        show(&fixture, ID)["scribed_through"],
        json!(ids.last().unwrap())
    );
    // It is still due, with no failure or backoff recorded, and runs once its
    // provider has a crew.
    let switch = &support::control(&fixture.root())["sessions"][CLAUDE];
    assert_eq!(switch["on"], true, "{switch}");
    assert!(switch["retry_after"].is_null(), "{switch}");
    config["session_claude_code_crew"] = json!("haiku");
    let run = job(&fixture, &config, json!({}), |crew, request| {
        assert_eq!(crew, "haiku");
        Reply::Answer(reference(request), 4_000)
    });
    assert!(
        run.iter()
            .any(|it| it.session() == Some(CLAUDE) && it.written())
    );
}

#[test]
fn a_bound_window_keeps_cli_entries_recorded_from_its_own_providers_sessions() {
    const CLAUDE: &str = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
    let fixture = Fixture::new();
    small_windows(&fixture);
    let path = fixture.root().join("config.toml");
    let base = std::fs::read_to_string(&path).unwrap();
    std::fs::write(
        &path,
        format!(
            "{base}\n[tags.preferences.capture]\nroute = \"write\"\ntriggers = [\"Decision\"]\n"
        ),
    )
    .unwrap();
    support::make_private(&path);
    claude_said(&fixture, CLAUDE, "Decision 0: keep widget-0 compact.");
    history(&fixture, ID, "s", 6);
    let own = format!("session:{ID}");
    let other = format!("session:{CLAUDE}");
    // Each note is added without `--provider`, so the CLI defaults to Claude
    // Code; `from_codex` runs it inside the Codex session. Neither decides
    // which window sees it: only the providers of the sessions it names.
    // (marker, related, from_codex, in the Codex window, in the Claude window)
    let cases = [
        ("codexcompanion", vec![own.as_str()], false, true, false),
        (
            "non_session_companion",
            vec![own.as_str(), "task:ORB-1"],
            false,
            true,
            false,
        ),
        ("claudecompanion", vec![other.as_str()], false, false, true),
        ("untiedcompanion", vec![], false, false, false),
        (
            "mixedcompanion",
            vec![own.as_str(), other.as_str()],
            false,
            false,
            false,
        ),
        (
            "unknowncompanion",
            vec![own.as_str(), "session:unknown-session"],
            false,
            false,
            false,
        ),
        (
            "invalidcompanion",
            vec![own.as_str(), "session:other/source"],
            false,
            false,
            false,
        ),
        (
            "codexcallercompanion",
            vec![own.as_str()],
            true,
            true,
            false,
        ),
        ("codexcalleruntied", vec![], true, false, false),
    ];
    for (marker, related, from_codex, _, _) in &cases {
        let content = format!("Decision 0: keep widget-0 compact, per the {marker} rule.");
        let mut args = vec![
            "entry",
            "add",
            "--tag",
            "preferences",
            "--author",
            "opus",
            "--project",
            "home",
        ];
        for reference in related {
            args.extend(["--related", reference]);
        }
        args.push(&content);
        if *from_codex {
            fixture.check(with_env(&args, "CODEX_THREAD_ID", ID), Success);
        } else {
            fixture.check(Cli(&args), Success);
        }
    }
    let window = |config: &Value, session: &str| {
        let prepare = tool(
            &fixture,
            config,
            "session-pass-prepare",
            json!({"sessions": [session]}),
        );
        assert_eq!(prepare["needs_model"], true, "{prepare}");
        prepare["window_request"].clone()
    };
    // Unbound, each window lists every recorded entry so the model leaves
    // them out.
    let mut unbound = bound(&fixture);
    unbound["session_provider_only"] = json!(false);
    // The write exclusions keep the window's project's entries, `home`, so
    // the Claude Code session (project `synthetic`) is checked on the other.
    let both = ["write_exclusions", "candidate_exclusions"];
    for (session, codex, fields) in [(ID, true, &both[..]), (CLAUDE, false, &both[1..])] {
        let all = window(&unbound, session);
        let bound_window = window(&bound(&fixture), session);
        for field in fields {
            let unbound_list = all[field].to_string();
            let bound_list = bound_window[field].to_string();
            for (marker, _, _, in_codex, in_claude) in &cases {
                assert!(unbound_list.contains(marker), "{field}: {marker}: {all}");
                assert_eq!(
                    bound_list.contains(marker),
                    if codex { *in_codex } else { *in_claude },
                    "{session}: {field}: {marker}: {bound_window}"
                );
            }
        }
    }
}

#[test]
fn an_uncrewed_provider_counts_only_its_due_sessions_as_remaining() {
    const CLAUDE: &str = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
    let fixture = Fixture::new();
    small_windows(&fixture);
    let ids = history(&fixture, ID, "s", 6);
    let mut config = bound(&fixture);
    // The Codex session is written through to its last message: on, not due.
    job(&fixture, &config, json!({}), |_, request| {
        Reply::Answer(reference(request), 4_000)
    });
    assert_eq!(
        show(&fixture, ID)["scribed_through"],
        json!(ids.last().unwrap())
    );
    assert_eq!(
        support::control(&fixture.root())["sessions"][ID]["due"],
        false
    );
    config["session_codex_crew"] = json!("");
    let waiting = tool(&fixture, &config, "session-pass-prepare", json!({}));
    assert_eq!(waiting["cursor"]["remaining"], 0, "{waiting}");
    // A due session of the same uncrewed provider is counted.
    let more = history(&fixture, "bbbbbbbb-bbbb-4ccc-8ddd-eeeeeeeeeeee", "t", 2);
    assert!(!more.is_empty());
    let waiting = tool(&fixture, &config, "session-pass-prepare", json!({}));
    assert_eq!(waiting["cursor"]["remaining"], 1, "{waiting}");
    // Claude Code's crew is configured, so its session is not waiting.
    claude_said(&fixture, CLAUDE, "Decision 0: keep widget-0 compact.");
    let waiting = tool(&fixture, &config, "session-pass-prepare", json!({}));
    assert_eq!(waiting["cursor"]["remaining"], 1, "{waiting}");
}

#[test]
fn uncrewed_tail_scan_rotates_without_displacing_crewed_work() {
    const CLAUDE: &str = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
    let fixture = Fixture::new();
    small_windows(&fixture);
    for index in 0..65 {
        let id = format!("{index:08x}-bbbb-4ccc-8ddd-eeeeeeeeeeee");
        history(&fixture, &id, "s", usize::from(index == 64));
        support::set_switch(&fixture.root(), &id, "due", "0");
    }
    claude_said(&fixture, CLAUDE, "Decision 0: keep widget-0 compact.");
    support::set_switch(&fixture.root(), CLAUDE, "due", "0");
    let mut config = bound(&fixture);
    config["session_codex_crew"] = json!("");
    for expected in [0, 1, 1] {
        let prepare = tool(&fixture, &config, "session-pass-prepare", json!({}));
        assert_eq!(prepare["basis"]["session_id"], CLAUDE, "{prepare}");
        assert_eq!(prepare["session_distill_crew"], "haiku", "{prepare}");
        assert_eq!(prepare["cursor"]["remaining"], expected, "{prepare}");
    }
}
