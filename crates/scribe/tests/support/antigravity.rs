//! Synthetic Antigravity conversation logs and the plugin's hook payloads.

use serde_json::{Value, json};
use std::path::PathBuf;

use crate::support;
use crate::support::Fixture;
use crate::support::command::Exit::Success;
use crate::support::command::{Expectation, Input};

pub(super) const ID: &str = "c0ffee00-2222-4333-8444-555555555555";

pub(super) const MARKED: &str = "I always want short status updates #scribe preferences";

impl Fixture {
    #[track_caller]
    pub(crate) fn check<'a, E: Expectation>(
        &self,
        input: impl Into<Input<'a>>,
        expect: E,
    ) -> E::Output {
        input
            .into()
            .run(self, &["--provider", "antigravity"], expect)
    }
}

/// One conversation log under the default `~/.gemini/antigravity` root.
pub(super) struct Agy {
    id: String,
    pub(super) path: PathBuf,
    pub(super) cwd: PathBuf,
    rows: Vec<Value>,
}

impl Agy {
    pub(super) fn new(fixture: &Fixture) -> Self {
        Self::new_for_session(fixture, ID)
    }

    pub(super) fn new_for_session(fixture: &Fixture, id: &str) -> Self {
        let dir = fixture
            .home()
            .join(".gemini/antigravity/brain")
            .join(id)
            .join(".system_generated/logs");
        fixture.create_private_dir_all(&dir);
        let cwd = fixture.elsewhere("work/scribe");
        std::fs::create_dir_all(&cwd).unwrap();
        Self {
            id: id.to_owned(),
            path: dir.join("transcript_full.jsonl"),
            cwd,
            rows: Vec::new(),
        }
    }

    /// Run `hook <verb>` on `payload`; its stdout is always one JSON object.
    pub(super) fn hook(fixture: &Fixture, verb: &str, payload: &Value) -> Value {
        let out = fixture.check(
            &["hook", verb],
            Success.stdin(payload.to_string().as_bytes()),
        );
        let text = support::text(&out.stdout);
        assert_eq!(text.lines().count(), 1, "{text}");
        serde_json::from_str(&text).unwrap_or_else(|error| panic!("{error}: {text}"))
    }

    pub(super) fn write(&self) {
        let body: String = self.rows.iter().map(|row| format!("{row}\n")).collect();
        std::fs::write(&self.path, body).unwrap();
        support::make_private(&self.path);
    }

    /// The `transcript.jsonl` beside this conversation's full log.
    pub(super) fn plain_path(&self) -> PathBuf {
        self.path.with_file_name("transcript.jsonl")
    }

    /// Write the same rows as the plain log beside the full log, each long
    /// text cut in its middle and named, as Antigravity does.
    pub(super) fn write_plain(&self) {
        let mut rows = self.rows.clone();
        for row in &mut rows {
            let text = row["content"].as_str().unwrap_or_default();
            if text.len() > 4096 {
                let cut = format!("{} ... {}", &text[..1000], &text[text.len() - 1000..]);
                row["content"] = json!(cut);
                row["truncated_fields"] = json!(["content"]);
            }
        }
        let body: String = rows.iter().map(|row| format!("{row}\n")).collect();
        let plain = self.plain_path();
        std::fs::write(&plain, body).unwrap();
        support::make_private(&plain);
    }

    /// Make the full log a sparse file past the 64 MiB bound.
    pub(super) fn write_oversize_full(&self) {
        let file = std::fs::File::create(&self.path).unwrap();
        file.set_len(64 * 1024 * 1024 + 1).unwrap();
        drop(file);
        support::make_private(&self.path);
    }

    /// The payload every Antigravity hook receives, for `event`.
    pub(super) fn payload(&self, event: &str, last: &str) -> Value {
        json!({
            "conversationId": self.id,
            "workspacePaths": [self.cwd],
            "transcriptPath": self.path,
            "artifactDirectoryPath": self.cwd.join("artifacts"),
            "modelName": "synthetic-model",
            "lastUserInput": last,
            "hookEventName": event,
            "cwd": self.cwd,
        })
    }

    /// A `PreInvocation` payload for invocation `n` of the turn.
    pub(super) fn invocation(&self, last: &str, count: u64) -> Value {
        let mut payload = self.payload("PreInvocation", last);
        payload["invocationNum"] = json!(count);
        payload["initialNumSteps"] = json!(self.rows.len());
        payload
    }

    /// A `Stop` payload.
    pub(super) fn stop(&self, last: &str, continuation_active: bool) -> Value {
        let mut payload = self.payload("Stop", last);
        payload["executionNum"] = json!(1);
        payload["terminationReason"] = json!("TERMINATION_REASON_COMPLETED");
        payload["error"] = json!("");
        payload["fullyIdle"] = json!(true);
        payload["continuationActive"] = json!(continuation_active);
        payload
    }

    /// A typed turn: a top-level `<USER_REQUEST>`.
    pub(super) fn typed(&mut self, text: &str) {
        self.push(
            "USER_EXPLICIT",
            "USER_INPUT",
            format!("<USER_REQUEST>{text}</USER_REQUEST>"),
        );
    }

    /// A request nested in a skill wrapper: never typed.
    pub(super) fn injected(&mut self, text: &str) {
        self.push(
            "USER_EXPLICIT",
            "USER_INPUT",
            format!("<SKILL><USER_REQUEST>{text}</USER_REQUEST></SKILL>"),
        );
    }

    pub(super) fn reply(&mut self, text: &str) {
        self.push("MODEL", "PLANNER_RESPONSE", text.to_owned());
    }

    /// A typed turn under a step number the log has used: it went back and
    /// wrote the number again.
    pub(super) fn typed_at(&mut self, step: usize, text: &str) {
        self.push_at(
            step,
            "USER_EXPLICIT",
            "USER_INPUT",
            json!(format!("<USER_REQUEST>{text}</USER_REQUEST>")),
        );
    }

    /// An agent row without text under a step number the log has used.
    pub(super) fn blank_at(&mut self, step: usize) {
        self.push_at(step, "MODEL", "PLANNER_RESPONSE", Value::Null);
    }

    fn push(&mut self, source: &str, kind: &str, content: String) {
        self.push_at(self.rows.len() + 1, source, kind, json!(content));
    }

    fn push_at(&mut self, step: usize, source: &str, kind: &str, content: Value) {
        self.rows.push(json!({
            "step_index": step, "source": source, "type": kind, "status": "DONE",
            "created_at": "2026-11-28T10:00:00Z", "content": content
        }));
    }
}

/// The text the reply injects for the model.
pub(super) fn injected_system(reply: &Value) -> &str {
    reply["injectSteps"][0]["systemMessage"]["systemMessage"]
        .as_str()
        .unwrap_or_else(|| panic!("{reply}"))
}

/// The text the reply shows the user: an `errorMessage` step.
pub(super) fn user_message(reply: &Value) -> &str {
    reply["injectSteps"][0]["errorMessage"]["userMessage"]
        .as_str()
        .unwrap_or_else(|| panic!("{reply}"))
}

pub(super) fn marks_json(fixture: &Fixture) -> Vec<Value> {
    match support::exported(&fixture.root(), "marks.json") {
        Some(doc) => serde_json::from_str::<Value>(&doc).unwrap()["marks"]
            .as_array()
            .unwrap()
            .clone(),
        None => Vec::new(),
    }
}

pub(super) fn open_proposal(fixture: &Fixture) {
    support::seed_records(
        &fixture.root(),
        &[r#"{
  "format": 35,
  "proposals": [
    {
      "id": "p-1",
      "kind": "stale",
      "older": "rituals-1",
      "candidate": null,
      "newer": null,
      "reason": "Past its review date.",
      "quotes": [{"entry": "rituals-1", "text": "run the full gate"}],
      "state": "open",
      "opened_at": "2026-11-16T12:00:00Z",
      "settled_at": null,
      "settled_by": null,
      "author": {"kind": "scribe", "name": "consistency"},
      "updated_by": null,
      "settled_author": null,
      "closed_reason": null,
      "instruction": null
    }
  ]
}"#],
    );
}
