//! The second guard of `summaries off` (docs/design/worker/2_design.md §9):
//! `apply` looks at the provider's summary switch again inside its write,
//! under the store lock. Through the built binary a switch can only be
//! changed before `apply` starts or while a call waits, and `apply`'s first
//! look refuses both, so no test there would notice the loss of the second.
//! Here a port that `apply` asks between its two looks turns summaries off
//! at that moment. It is the last thing that keeps a summary from being
//! stored after an off (STD-04 R23, R25).

use serde_json::{Value, json};
use std::cell::Cell;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use crate::app::session::{self, ApplyInput, Command, Outcome, PrepareInput};
use crate::composition::{Context, Env};
use crate::control::{self, Switch};
use crate::runtime::error::CommandError;
use crate::runtime::{Ctx, Redaction};
use crate::testing::{StoreTestReads as _, ViewTestReads as _, private_tempdir};
use crate::{Config, Provider, Redactor, SessionId};

const PROVIDER: Provider = Provider::ClaudeCode;

/// The context's own redaction, which turns summaries off the first time
/// it is asked once it is armed.
struct TurnsOff<'a> {
    ctx: &'a Context,
    armed: Cell<bool>,
    turned: Cell<bool>,
}

impl Redaction for TurnsOff<'_> {
    type Error = CommandError;

    fn redactor(&self, config: &Config) -> Result<Redactor, CommandError> {
        if self.armed.replace(false) {
            summaries(self.ctx, false);
            self.turned.set(true);
        }
        Redaction::redactor(self.ctx, config)
    }
}

fn summaries(ctx: &Context, on: bool) {
    ctx.store()
        .write(|tx| tx.sessions().set_summaries(PROVIDER, on, ctx.now()))
        .unwrap();
}

fn private_dir_all(base: &Path, below: &str) {
    let mut dir = base.to_path_buf();
    for part in below.split('/') {
        dir.push(part);
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
}

/// A store with summaries on and one recorded chat that is due, and the
/// chat's id.
fn staged(dir: &Path) -> (Context, SessionId) {
    private_dir_all(dir, "home/.claude/projects/-work");
    let env = Env {
        home: Some(dir.join("home").into_os_string()),
        ..Default::default()
    };
    let ctx = Context::resolve(Some(&dir.join("root")), &env).unwrap();
    let id: SessionId = "0a1b2c3d-0000-4000-8000-000000000000".parse().unwrap();
    let transcript = dir.join(format!("home/.claude/projects/-work/{id}.jsonl"));
    let line = json!({
        "type": "user", "uuid": "u-0", "timestamp": "2026-11-03T06:00:00Z",
        "cwd": "/nonexistent/work/scribe",
        "message": {"role": "user", "content": "Invented words of one chat."},
    });
    std::fs::write(&transcript, format!("{line}\n")).unwrap();
    std::fs::set_permissions(&transcript, std::fs::Permissions::from_mode(0o600)).unwrap();
    ctx.store()
        .update_control(|state| {
            control::switch(state, &id, &Switch::On, ctx.now());
            state.sessions.get_mut(&id).unwrap().due = true;
        })
        .unwrap();
    summaries(&ctx, true);
    (ctx, id)
}

/// Prepare the chat's window as a worker does, then `apply` an answer for
/// it, with `turns` armed in between. Returns what `apply` said.
fn prepare_and_apply(ctx: &Context, turns: &TurnsOff<'_>, arm: bool) -> Value {
    let ported = Ctx {
        redaction: turns,
        ..ctx.core()
    };
    let mut input: PrepareInput = serde_json::from_value(json!({})).unwrap();
    input.selection.worker = Some(PROVIDER);
    let prepare = Command::PassPrepare(input, ctx.host());
    let Ok(Outcome::PassPrepared(prepared)) = session::run(&ported, PROVIDER, prepare) else {
        panic!("prepare gave no window");
    };
    let prepared = serde_json::to_value(&prepared).unwrap();
    assert!(prepared["window_request"].is_object(), "{prepared}");
    let answer = json!({
        "title": "An invented chat", "summary": "Invented words were said.",
        "goals": "None.", "open": null, "next": [], "topics": [], "related": [],
        "terms": [],
        "new": [{
            "starts_at": "u-0", "heading": "Words", "text": "Invented words.",
            "topics": [], "related": [],
        }],
    });
    let input: ApplyInput = serde_json::from_value(json!({
        "basis": prepared["basis"], "cursor": prepared["cursor"], "answer": answer,
    }))
    .unwrap();

    turns.armed.set(arm);
    let apply = Command::PassApply(Box::new(input), ctx.host());
    let Ok(Outcome::PassApplied(applied)) = session::run(&ported, PROVIDER, apply) else {
        panic!("apply failed");
    };
    serde_json::to_value(&applied).unwrap()
}

#[test]
fn summaries_turned_off_after_apply_looked_once_store_nothing() {
    // With the switch left alone the answer is stored.
    let dir = private_tempdir();
    let (ctx, id) = staged(dir.path());
    let turns = TurnsOff {
        ctx: &ctx,
        armed: Cell::new(false),
        turned: Cell::new(false),
    };
    let applied = prepare_and_apply(&ctx, &turns, false);
    assert_eq!(applied["error_code"], Value::Null, "{applied}");
    assert!(ctx.store().session(&id).is_ok(), "{applied}");

    // Turned off between the two looks, the same answer is not.
    let dir = private_tempdir();
    let (ctx, id) = staged(dir.path());
    let turns = TurnsOff {
        ctx: &ctx,
        armed: Cell::new(false),
        turned: Cell::new(false),
    };

    let applied = prepare_and_apply(&ctx, &turns, true);

    assert!(turns.turned.get(), "apply never asked for the redactor");
    assert_eq!(applied["error_code"], "summaries_changed", "{applied}");
    assert!(ctx.store().session(&id).is_err());
    let state = ctx.store().control().unwrap();
    assert_eq!(state.sessions[&id].retry_after, None, "the chat backed off");
}
