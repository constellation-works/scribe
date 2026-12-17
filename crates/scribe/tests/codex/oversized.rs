//! A Codex rollout past the 64 MiB whole-read bound (ORB-37612): Codex hooks
//! keep recording its typed turns, an oversized session resumes from its
//! cursor, and the session pass reads it. The rollouts are synthetic: filler
//! tool output stands in for a long session's tool traffic.

use serde_json::{Value, json};

use super::subject::{Codex, ID, cli_pass, marks_json, model_calls, widget_answer};
use crate::support::command::Input::Cli;
use crate::support::command::Json;
use crate::support::{self, Fixture, text};

/// The bound a Codex rollout was read whole within, and refused past.
const LIMIT: u64 = 64 * 1024 * 1024;

/// The largest filler record written; the record bound is 64 MiB.
const CHUNK: u64 = 8 * 1024 * 1024;

impl Codex {
    fn len(&self) -> u64 {
        self.rows.iter().map(line_len).sum()
    }

    /// Append tool output, then a typed turn `id` whose line opens with a
    /// `#scribe` marker, so the rollout is exactly `total` bytes.
    fn grow_to(&mut self, total: u64, id: &str) {
        let mut turn = Codex {
            path: self.path.clone(),
            rows: Vec::new(),
        };
        turn.typed(id, id, &marker(id));
        let mut left = total - self.len() - turn.len();
        let base = line_len(&filler(0, 0));
        while left > 0 {
            assert!(left >= base, "room for one more filler record");
            // The last record takes what is left; any other leaves room for one.
            let len = if left <= CHUNK + base {
                left - base
            } else {
                CHUNK.min(left - 2 * base)
            };
            self.rows.push(filler(self.rows.len(), len));
            left -= base + len;
        }
        self.rows.extend(turn.rows);
        self.write();
        assert_eq!(std::fs::metadata(&self.path).unwrap().len(), total);
    }
}

fn line_len(row: &Value) -> u64 {
    u64::try_from(row.to_string().len() + 1).unwrap()
}

fn filler(call: usize, len: u64) -> Value {
    json!({
        "type":"response_item",
        "timestamp":"2026-11-12T00:00:00Z",
        "payload":{
            "type":"function_call_output",
            "call_id":format!("call-{call:06}"),
            "output":"x".repeat(usize::try_from(len).unwrap()),
        },
    })
}

fn marker(id: &str) -> String {
    format!("#scribe preferences: We keep the {id} widgets compact.")
}

fn stop(fixture: &Fixture, codex: &Codex, turn: &str) -> String {
    text(&codex.hook(fixture, "Stop", turn, "").stdout)
}

fn cursor(fixture: &Fixture) -> Value {
    support::control(&fixture.root())["codex_cursors"][ID].clone()
}

/// Each marker turn's mark, in the order written; a turn handed over twice
/// would appear twice.
fn marked(fixture: &Fixture) -> Vec<String> {
    marks_json(fixture)
        .iter()
        .map(|mark| {
            assert_eq!(mark["code"], "agent_handoff", "{mark}");
            mark["message"].as_str().unwrap().to_owned()
        })
        .collect()
}

#[test]
fn codex_turns_keep_recording_below_at_and_past_the_64_mib_bound() {
    let fixture = Fixture::new();
    let mut codex = Codex::new(&fixture);
    codex.typed("on", "on", "/scribe on");
    codex.write();
    stop(&fixture, &codex, "on");
    assert_eq!(cursor(&fixture), "on");

    let mut recorded = Vec::new();
    for (total, id) in [
        (LIMIT - 64 * 1024, "below"),
        (LIMIT, "at"),
        (LIMIT + 64 * 1024, "past"),
    ] {
        codex.grow_to(total, id);
        let submitted = codex.hook(&fixture, "UserPromptSubmit", id, &marker(id));
        let submitted = text(&submitted.stdout);
        assert!(!submitted.contains("not recorded"), "{id}: {submitted}");
        let out = stop(&fixture, &codex, id);
        assert!(!out.contains("not recorded"), "{id}: {out}");
        assert!(out.contains(&marker(id)), "{id} handed to the agent: {out}");
        recorded.push(id.to_owned());
        assert_eq!(cursor(&fixture), id, "{id}");
        assert_eq!(marked(&fixture), recorded, "{id}");
    }

    // The session pass reads the oversized rollout through to its last turn.
    let passed = cli_pass(&fixture);
    assert_eq!(passed["passes"][0]["result"], "written", "{passed}");
    let record: Value = fixture.check(Cli(&["session", "show", ID, "--json"]), Json);
    assert_eq!(record["provider"], "codex");
    assert_eq!(record["scribed_through"], "past", "{record}");

    // Turns no hook has seen: the catch-up probe reads the oversized
    // rollout's tail, finds them unscribed and passes them.
    codex.typed("late", "late", "One more ordinary turn.");
    codex.reply("late-reply", "Noted.");
    codex.write();
    let caught_up = support::pass::run(
        |step, input| support::pass::cli_step(&fixture, &[], step, input),
        json!({}),
        widget_answer,
    )
    .unwrap();
    assert_eq!(caught_up["passes"][0]["result"], "written", "{caught_up}");
    let record: Value = fixture.check(Cli(&["session", "show", ID, "--json"]), Json);
    assert_eq!(record["scribed_through"], "late-reply", "{record}");
    assert_eq!(model_calls(&fixture), 0);
}

#[test]
fn an_oversized_codex_session_resumes_from_its_cursor_once_and_waits_for_a_partial_record() {
    let fixture = Fixture::new();
    let mut codex = Codex::new(&fixture);
    codex.typed("on", "on", "/scribe on");
    codex.write();
    stop(&fixture, &codex, "on");
    assert_eq!(cursor(&fixture), "on");

    // Turns written while the rollout was refused as too large: the cursor
    // still names the last one recorded.
    codex.grow_to(LIMIT + 1024 * 1024, "missed-1");
    codex.typed("missed-2", "missed-2", &marker("missed-2"));
    codex.write();
    codex.typed("partial", "partial", &marker("partial"));
    let partial = codex.rows.pop().unwrap().to_string();
    let whole = std::fs::read(&codex.path).unwrap();
    let mut cut = whole.clone();
    cut.extend_from_slice(&partial.as_bytes()[..partial.len() / 2]);
    std::fs::write(&codex.path, &cut).unwrap();

    let out = stop(&fixture, &codex, "missed-2");
    assert!(!out.contains("not recorded"), "{out}");
    assert_eq!(cursor(&fixture), "missed-2", "{out}");
    assert_eq!(marked(&fixture), ["missed-1", "missed-2"]);

    // A retry, in a new process as every hook is, recovers nothing twice.
    let before = support::snapshot(&fixture.root());
    stop(&fixture, &codex, "missed-2");
    assert_eq!(
        support::snapshot(&fixture.root()),
        before,
        "a retry is a no-op"
    );

    // A rollout this user's group may write is refused at any length, and
    // the cursor stays.
    std::fs::set_permissions(
        &codex.path,
        <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o620),
    )
    .unwrap();
    let out = stop(&fixture, &codex, "missed-2");
    assert!(out.contains("writable by another user"), "{out}");
    support::make_private(&codex.path);

    // The partial record, once whole, is recorded.
    let mut done = whole.clone();
    done.extend_from_slice(format!("{partial}\n").as_bytes());
    std::fs::write(&codex.path, &done).unwrap();
    let out = stop(&fixture, &codex, "partial");
    assert!(out.contains(&marker("partial")), "{out}");
    assert_eq!(cursor(&fixture), "partial");
    assert_eq!(marked(&fixture), ["missed-1", "missed-2", "partial"]);

    // A complete record that is not JSON is refused, never stepped over.
    codex.typed("after", "after", &marker("after"));
    let after = codex.rows.pop().unwrap();
    let clean = done.clone();
    done.extend_from_slice(format!("{{\"type\":\n{after}\n").as_bytes());
    std::fs::write(&codex.path, &done).unwrap();
    let out = stop(&fixture, &codex, "after");
    assert!(
        out.contains("not recorded") && out.contains("malformed JSONL"),
        "{out}"
    );
    assert_eq!(cursor(&fixture), "partial");
    assert_eq!(marked(&fixture), ["missed-1", "missed-2", "partial"]);

    // A newline-terminated discarded tool-output record the whole-file
    // parser refuses also refuses the streamed read: the projection must
    // not step over it to a later turn. Both rows are ones `Head` skips
    // without decoding: raw invalid UTF-8, and an unpaired surrogate
    // escape, in the skipped `output` string.
    let line = filler(codex.rows.len(), 64).to_string();
    let mut raw = line.clone().into_bytes();
    let at = raw.iter().position(|byte| *byte == b'x').unwrap();
    raw[at] = 0xFF;
    raw.push(b'\n');
    let surrogate = format!(
        "{}\n",
        line.replacen("output\":\"x", "output\":\"\\ud800", 1)
    );
    assert!(surrogate.contains("\\ud800"), "escape was spliced in");
    for (case, bad) in [
        ("invalid UTF-8", raw),
        ("unpaired surrogate", surrogate.into_bytes()),
    ] {
        let mut bytes = clean.clone();
        bytes.extend_from_slice(&bad);
        std::fs::write(&codex.path, &bytes).unwrap();
        let out = stop(&fixture, &codex, "after");
        assert!(
            out.contains("not recorded") && out.contains("malformed JSONL"),
            "{case}: {out}"
        );
        assert_eq!(cursor(&fixture), "partial", "{case}");
        assert_eq!(
            marked(&fixture),
            ["missed-1", "missed-2", "partial"],
            "{case}"
        );
    }
}
