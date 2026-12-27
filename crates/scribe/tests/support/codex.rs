use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::Output;

use crate::support;
use crate::support::Fixture;
use crate::support::command::Exit::{Capture, Success};
use crate::support::command::Input::Cli;
use crate::support::command::Json;
use crate::support::command::with_env;
use crate::support::command::{Expectation, Input};

pub(super) const ID: &str = "11111111-2222-4333-8444-555555555555";

pub(super) const MARKED: &str = "I always want short status updates #scribe preferences";

impl Fixture {
    #[track_caller]
    pub(crate) fn check<'a, E: Expectation>(
        &self,
        input: impl Into<Input<'a>>,
        expect: E,
    ) -> E::Output {
        input.into().run(self, &["--provider", "codex"], expect)
    }
}

pub(super) struct Codex {
    pub(super) path: PathBuf,
    pub(super) rows: Vec<Value>,
}

impl Codex {
    pub(super) fn new(fixture: &Fixture) -> Self {
        let dir = fixture.home().join(".codex/sessions/2026/11/12");
        fixture.create_private_dir_all(&dir);
        let path = dir.join(format!("rollout-2026-11-12T00-00-00-{ID}.jsonl"));
        Self {
            path,
            rows: vec![json!({
                "type":"session_meta",
                "payload":{"id":ID,"source":"vscode","thread_source":"user","cwd":fixture.home()},
            })],
        }
    }

    /// Run the `event` hook on `payload` as it is.
    pub(super) fn send(fixture: &Fixture, event: &str, payload: &Value) -> Output {
        let verb = match event {
            "UserPromptSubmit" => "user-prompt-submit",
            "Stop" => "stop",
            "SessionEnd" => "session-end",
            _ => panic!("fixture event"),
        };
        fixture.check(
            with_env(
                &["--provider", "codex", "hook", verb],
                "GITHUB_TOKEN",
                "synthetic-fixture-token-value",
            ),
            Success.stdin(payload.to_string().as_bytes()),
        )
    }

    pub(super) fn write(&self) {
        std::fs::write(
            &self.path,
            self.rows
                .iter()
                .map(|row| format!("{row}\n"))
                .collect::<String>(),
        )
        .unwrap();
        support::make_private(&self.path);
    }

    pub(super) fn payload(&self, event: &str, turn: &str, prompt: &str) -> Value {
        json!({
            "hook_event_name":event,
            "session_id":ID,
            "transcript_path":self.path,
            "turn_id":turn,
            "cwd":"/synthetic/project",
            "prompt":prompt,
        })
    }

    pub(super) fn hook(&self, fixture: &Fixture, event: &str, turn: &str, prompt: &str) -> Output {
        Self::send(fixture, event, &self.payload(event, turn, prompt))
    }

    /// Mark the rollout as a Codex Desktop tab another thread created.
    pub(super) fn agent_created(&mut self) {
        self.rows[0]["payload"]["thread_source"] = json!("agent_created_thread");
    }

    /// A `create_thread` or `send_message_to_thread` delegation, which Codex
    /// records as a tool output, never as a host-attributed user message.
    pub(super) fn delegation(&mut self, call: &str, body: &str) {
        self.rows.push(json!({
            "type":"response_item",
            "timestamp":"2026-11-12T00:00:00Z",
            "payload":{
                "type":"function_call_output",
                "call_id":call,
                "output":format!("<codex_delegation>{body}</codex_delegation>"),
            },
        }));
    }

    pub(super) fn typed(&mut self, id: &str, turn: &str, body: &str) {
        self.rows.push(json!({
            "type":"response_item",
            "timestamp":"2026-11-12T00:00:00Z",
            "payload":{
                "type":"message",
                "id":id,
                "role":"user",
                "content":[{"type":"input_text","text":body}],
                "internal_chat_message_metadata_passthrough":{
                    "turn_id":turn,
                    "content_item_kinds":["user.text"],
                    "content_item_metadata":[{"provenance":{"type":"user"}}],
                },
            },
        }));
    }
}

impl Codex {
    /// [`Codex::hook`] with `PATH` set to `path`, where a fake `codex`
    /// logs any model call.
    pub(super) fn hook_with(
        &self,
        fixture: &Fixture,
        event: &str,
        turn: &str,
        prompt: &str,
        path: &std::ffi::OsStr,
    ) -> Output {
        let verb = match event {
            "UserPromptSubmit" => "user-prompt-submit",
            "Stop" => "stop",
            _ => panic!("fixture event"),
        };
        fixture.check(
            fixture
                .cmd(&["--provider", "codex", "hook", verb])
                .env("GITHUB_TOKEN", "synthetic-fixture-token-value")
                .env("PATH", path),
            Success.stdin(self.payload(event, turn, prompt).to_string().as_bytes()),
        )
    }

    /// An assistant reply in the rollout.
    pub(super) fn reply(&mut self, id: &str, body: &str) {
        self.rows.push(json!({
            "type":"response_item",
            "timestamp":"2026-11-12T00:00:01Z",
            "payload":{
                "type":"message",
                "id":id,
                "role":"assistant",
                "content":[{"type":"output_text","text":body}],
            },
        }));
    }
}

pub(super) fn entries(fixture: &Fixture) -> Vec<Value> {
    fixture.check(Cli(&["entry", "list", "--json"]), Json)["entries"]
        .as_array()
        .unwrap()
        .clone()
}

pub(super) fn fake_model(fixture: &Fixture) -> std::ffi::OsString {
    fixture.fake_program(
        "codex",
        r##"#!/usr/bin/python3
import json,sys,pathlib,os
h=pathlib.Path(os.environ['HOME'])
args=sys.argv[1:]
with (h/'model-calls.jsonl').open('a') as out:
    out.write(json.dumps({'args':args,'env':dict(os.environ),'cwd':os.getcwd()})+'\n')
schema=json.loads(pathlib.Path(args[args.index('--output-schema')+1]).read_text())
assert 'open' in schema.get('required',[]) or 'open' not in schema.get('properties',{})
sys.stdin.read()
answer={'title':'Compact widgets','summary':'Chose compact widgets.','goals':'Choose widgets',
  'next':[],'topics':['widgets'],'related':[],'terms':[],
  'open':{'heading':'Widget choice','text':'Chose compact widgets.','topics':['widgets'],
    'related':[]},
  'new':[]}
print(json.dumps({'type':'thread.started','thread_id':'synthetic'}))
print(json.dumps({'type':'item.completed',
  'item':{'type':'agent_message','text':json.dumps(answer)}}))
print(json.dumps({'type':'turn.completed','usage':{}}))
"##,
    )
}

pub(super) fn widget_answer(_: &Value, _: bool) -> Result<Value, support::pass::ActivityFailure> {
    Ok(json!({
        "title":"Compact widgets", "summary":"Chose compact widgets.", "goals":"Choose widgets",
        "next":[], "topics":["widgets"], "related":[], "terms":[],
        "open":{
            "heading":"Widget choice",
            "text":"Chose compact widgets.",
            "topics":["widgets"],
            "related":[],
        },
        "new":[]
    }))
}

pub(super) fn cli_pass(fixture: &Fixture) -> Value {
    support::pass::run(
        |step, input| support::pass::cli_step(fixture, &[], step, input),
        json!({"sessions": [ID]}),
        widget_answer,
    )
    .unwrap()
}

pub(super) fn plugin_pass(fixture: &Fixture) -> Value {
    let config = json!({
        "root": fixture.root(),
        "codex_home": fixture.home().join(".codex"),
        "transcripts": "",
    });
    support::pass::run(
        |step, input| support::pass::plugin_step(fixture, &[], step, input, &config),
        json!({}),
        widget_answer,
    )
    .unwrap()
}

/// A fake `codex` whose every call fails, logging each call.
pub(super) fn failing_codex(fixture: &Fixture) -> std::ffi::OsString {
    fixture.fake_program(
        "codex",
        "#!/bin/sh\necho '{}' >> \"$HOME/model-calls.jsonl\"\ncat >/dev/null\nexit 1\n",
    )
}

pub(super) fn model_calls(fixture: &Fixture) -> usize {
    std::fs::read_to_string(fixture.home().join("model-calls.jsonl"))
        .map(|text| text.lines().count())
        .unwrap_or(0)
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

pub(super) fn hook_reply(out: &Output) -> Value {
    serde_json::from_slice(&out.stdout).unwrap_or(Value::Null)
}

pub(super) fn packaged_stop(fixture: &Fixture, payload: &Value) -> Output {
    let bin = fixture.home().join(".cargo/bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::os::unix::fs::symlink(support::BIN, bin.join("scribe")).unwrap();
    let script =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugin/codex/bin/scribe-hook");
    fixture.check(
        std::process::Command::new("/bin/sh")
            .arg(script)
            .arg("stop")
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", fixture.home())
            .env("SCRIBE_ROOT", fixture.root()),
        Capture.stdin(payload.to_string().as_bytes()),
    )
}
