//! Session group contracts exercised through the installed command surface.
#![allow(clippy::unwrap_used, clippy::expect_used)]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "integration tests stage files, databases, environment and child processes directly"
)]

#[path = "support/group.rs"]
mod subject;
mod support;

use scribe_core::SessionVerbs;
use scribe_core::testing::StoreTestReads;
use serde_json::{Value, json};
use std::io::Write;

use crate::support::command::Exit::Code;
use crate::support::command::Input::Cli;
use crate::support::command::Text;
use crate::support::command::with_env;
use subject::*;
use support::command::Exit::{Capture, Success};
use support::{Fixture, text};

#[test]
fn member_capture_is_model_free_and_leave_and_forget_erase_its_turns() {
    let fixture = Fixture::new();
    let opener = transcript(&fixture, SESSION_A, &[row(SESSION_A, "u", "user", QUOTE)]);
    open(&fixture);
    join(&fixture, SESSION_B, "g-1", &[], 0);
    let mut before_join = row(SESSION_B, "pre", "user", "prejoinorchid");
    before_join["timestamp"] = json!("2000-01-01T00:00:00Z");
    let mut injected = row(SESSION_B, "injected", "user", "agentorchid");
    injected["turnOrigin"] = json!("agent");
    let turns = [
        before_join,
        row(
            SESSION_B,
            "typed",
            "user",
            "Keep the violetorchid with groupsecretvalue\n<pasted_content>pasteorchid</pasted_content>\n```\nfenceorchid\n```",
        ),
        row(
            SESSION_B,
            "finance",
            "user",
            "Save my bank account financeorchid",
        ),
        row(
            SESSION_B,
            "control",
            "user",
            "/scribe status\ncontrolorchid",
        ),
        row(SESSION_B, "assistant", "assistant", "assistantorchid"),
        row(
            SESSION_B,
            "synthetic",
            "user",
            "<task-notification>syntheticorchid</task-notification>",
        ),
        row(SESSION_A, "copied", "user", "copiedorchid"),
        injected,
    ];
    let member = transcript(&fixture, SESSION_B, &turns);
    fixture.config("[redact]\nenv = [\"GROUP_SECRET\"]\n[catalog]\nevery_turns = 1\n");
    let path = fixture.fake_program(
        "claude",
        "#!/bin/sh\ntouch \"$HOME/model-called\"\nexit 1\n",
    );
    let env = [
        ("GROUP_SECRET", "groupsecretvalue"),
        ("PATH", path.to_str().unwrap()),
    ];
    let audit_before = support::audit_lines(&fixture.root());
    stop(&fixture, SESSION_B, &member, &env);
    let after_first = support::audit_lines(&fixture.root());
    assert_eq!(after_first.len(), audit_before.len() + 1, "{after_first:?}");
    let capture_line = after_first.last().unwrap();
    assert_eq!(capture_line["command"], "hook stop");
    assert_eq!(capture_line["status"], "success");
    assert_eq!(capture_line["target"], format!("messages:{SESSION_B}"));
    assert!(capture_line["error_code"].is_null());
    let log_text = support::audit_text(&fixture.root());
    assert!(!log_text.contains("violetorchid"));
    assert!(!log_text.contains("groupsecretvalue"));
    assert!(!log_text.contains("GROUP_SECRET"));

    stop(&fixture, SESSION_B, &member, &env);
    assert_eq!(support::audit_lines(&fixture.root()), after_first);
    assert!(!fixture.home().join("model-called").exists());
    assert!(support::control(&fixture.root())["sessions"][SESSION_B].is_null());
    assert_eq!(
        invoke(
            &fixture,
            SESSION_B,
            &["session", "list", "--group", "g-1"],
            0
        )["total"],
        0
    );
    let messages = |term| {
        invoke(
            &fixture,
            SESSION_B,
            &["search", term, "--kind", "message", "--group", "g-1"],
            0,
        )
    };
    let hit = messages("violetorchid");
    assert_eq!(hit["total"], 1);
    assert_eq!(hit["hits"][0]["cite"], format!("session:{SESSION_B}"));
    let snippet = hit["hits"][0]["snippet"].as_str().unwrap();
    assert!(snippet.contains("[redacted:GROUP_SECRET]"), "{snippet}");
    for word in [
        "prejoinorchid",
        "pasteorchid",
        "fenceorchid",
        "financeorchid",
        "controlorchid",
        "assistantorchid",
        "syntheticorchid",
        "copiedorchid",
        "agentorchid",
        "groupsecretvalue",
    ] {
        assert_eq!(messages(word)["total"], 0, "{word}");
    }

    invoke(&fixture, SESSION_B, &["group", "leave"], 0);
    assert_eq!(
        invoke(
            &fixture,
            SESSION_B,
            &["search", "violetorchid", "--kind", "message"],
            0
        )["total"],
        0
    );
    // A second member has no catalog record either, and the existing forget
    // still erases the data and prevents the next Stop from restoring it.
    fixture.config("");
    join(&fixture, SESSION_C, "g-1", &[], 0);
    let member = transcript(
        &fixture,
        SESSION_C,
        &[row(SESSION_C, "c", "user", "remember cobaltazalea")],
    );
    stop(&fixture, SESSION_C, &member, &env);
    assert_eq!(messages("cobaltazalea")["total"], 1);
    let out = hook(
        &fixture,
        &["hook", "user-prompt-submit"],
        json!({
            "session_id": SESSION_A, "transcript_path": opener, "cwd": fixture.home(),
            "prompt": format!("#scribe forget {SESSION_C}")
        }),
        &env,
    );
    assert!(
        text(&out.stdout).contains("forgot"),
        "{}",
        text(&out.stdout)
    );
    stop(&fixture, SESSION_C, &member, &env);
    assert_eq!(messages("cobaltazalea")["total"], 0);
}

#[test]
fn group_filters_apply_before_limits_ranking_and_lookups() {
    const MEMBER: &str = "7c2b9d14-8e5f-4a3b-b1c6-2f9e8d7a6b02";
    let fixture = Fixture::seeded();
    fixture.config("");
    let entry = support::exported(&fixture.root(), "entries/decisions/decisions-2.md").unwrap();
    let entry = entry.replace(
        &format!("  session: {MEMBER}\n  message: null"),
        &format!("  session: {SESSION_C}\n  message: null"),
    );
    assert!(entry.contains(&format!("  session: {SESSION_C}\n  message: null")));
    support::seed_records(&fixture.root(), &[&entry]);
    transcript(&fixture, SESSION_A, &[row(SESSION_A, "u", "user", QUOTE)]);
    open(&fixture);
    join(&fixture, MEMBER, "g-1", &[], 0);
    invoke(
        &fixture,
        MEMBER,
        &[
            "entry",
            "update",
            "decisions-2",
            "--author",
            "aide",
            "--add-related",
            &format!("session:{MEMBER}"),
        ],
        0,
    );
    let entries = invoke(
        &fixture,
        SESSION_A,
        &["entry", "list", "--limit", "1", "--group", "g-1"],
        0,
    );
    assert_eq!(entries["total"], 1);
    assert_eq!(entries["entries"][0]["id"], "decisions-2");
    let sessions = invoke(
        &fixture,
        SESSION_A,
        &["session", "list", "--limit", "1", "--group", "g-1"],
        0,
    );
    assert_eq!(sessions["total"], 1);
    assert_eq!(sessions["sessions"][0]["id"], MEMBER);
    let found = invoke(
        &fixture,
        SESSION_A,
        &["search", "merge", "--group", "g-1", "--include-hidden"],
        0,
    );
    assert!(found["total"].as_u64().unwrap() > 1);
    assert!(found["hits"].as_array().unwrap().iter().all(|hit| {
        hit["cite"] == "decisions-2"
            || hit["cite"]
                .as_str()
                .unwrap()
                .starts_with(&format!("session:{MEMBER}"))
    }));
    assert!(
        found["hits"]
            .as_array()
            .unwrap()
            .iter()
            .all(|hit| hit["cite"] != "decisions-1")
    );
    assert_eq!(
        invoke(
            &fixture,
            SESSION_A,
            &["search", "merge", "--group", "g-99"],
            1
        )["code"],
        "group_not_found"
    );
}

#[test]
fn leaving_preserves_a_turn_independently_written_by_a_pass() {
    const MEMBER: &str = "7c2b9d14-8e5f-4a3b-b1c6-2f9e8d7a6b02";
    let fixture = Fixture::seeded();
    fixture.config("");
    transcript(&fixture, SESSION_A, &[row(SESSION_A, "u", "user", QUOTE)]);
    open(&fixture);
    join(&fixture, MEMBER, "g-1", &[], 0);
    let member = transcript(
        &fixture,
        MEMBER,
        &[
            row(MEMBER, "kept", "user", "preserve copperlilac"),
            row(MEMBER, "erased", "user", "erase copperlilac"),
        ],
    );
    // Not a recorded chat, so the group's consent is its only one.
    support::set_switch(&fixture.root(), MEMBER, "on", "0");
    stop(&fixture, MEMBER, &member, &[]);
    let search = |extra: &[&str]| {
        let args = [&["search", "copperlilac", "--kind", "message"][..], extra].concat();
        invoke(&fixture, SESSION_A, &args, 0)
    };
    assert_eq!(search(&["--group", "g-1"])["total"], 2);
    scribe_core::Store::open(fixture.root())
        .write_messages(
            &[scribe_core::message::NewMessage {
                session: MEMBER.parse().unwrap(),
                message: "kept".into(),
                role: scribe_core::Speaker::User,
                at: time::macros::datetime!(2090-11-20 1:00 UTC),
                source_order: None,
                text: "preserve copperlilac".into(),
            }],
            &scribe_core::Redactor::default(),
        )
        .unwrap();
    invoke(&fixture, MEMBER, &["group", "leave"], 0);
    assert_eq!(search(&["--group", "g-1"])["total"], 0);
    let independent = search(&[]);
    assert_eq!(independent["total"], 1);
    assert_eq!(independent["hits"][0]["message"], "kept");
}

include!("group/close.rs");

include!("group/close_effect.rs");

include!("group/seat.rs");

include!("group/clear_recovery.rs");

include!("group/turn_capture.rs");

include!("group/group_add.rs");

include!("group/backfill.rs");

include!("group/label.rs");

include!("group/linked_close.rs");
