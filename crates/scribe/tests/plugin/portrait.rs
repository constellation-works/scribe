// The scribe-portrait job's tools against a store and Claude transcripts
// (docs/design/portrait/2_design.md §1, §3, §4): the floor, the sample, a
// refusal's retry, a second refusal, and the written file.

/// The plugin config for a portrait run over this fixture.
fn portrait_config(s: &Setup) -> serde_json::Value {
    json!({
        "root": s.fx.root(),
        "transcripts": s.fx.home().join(".claude/projects"),
    })
}

/// A session id for the `n`th fixture session.
fn portrait_session(n: usize) -> String {
    format!("5e551000-0000-4000-8000-00000000000{n}")
}

/// Store `turns` `(message id, text)` of session `n` as typed user turns,
/// and write its Claude transcript: `reply` before each turn when it is
/// given, so a turn with none is the first line or follows another turn.
fn portrait_turns(s: &Setup, n: usize, turns: &[(String, String, Option<String>)]) {
    let session = portrait_session(n);
    let now = time::OffsetDateTime::now_utc();
    use scribe_core::testing::StoreTestInternals as _;
    let store = scribe_core::Store::open(s.fx.root());
    let messages: Vec<_> = turns
        .iter()
        .enumerate()
        .map(|(i, (id, text, _))| scribe_core::message::NewMessage {
            session: session.parse().unwrap(),
            message: id.clone(),
            role: scribe_core::Speaker::User,
            at: now - time::Duration::minutes(i64::try_from(1000 - i).unwrap()),
            text: text.clone(),
        })
        .collect();
    store
        .write_messages(&messages, &scribe_core::Redactor::default())
        .unwrap();
    let stamp = now
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap();
    let mut lines = String::new();
    for (id, text, reply) in turns {
        if let Some(reply) = reply {
            let line = json!({"type": "assistant", "uuid": format!("a-{id}"),
                "sessionId": session, "cwd": "/work/scribe", "timestamp": stamp,
                "message": {"role": "assistant", "content": [{"type": "text", "text": reply}]}});
            lines.push_str(&format!("{line}\n"));
        }
        let line = json!({"type": "user", "uuid": id, "sessionId": session,
            "cwd": "/work/scribe", "timestamp": stamp,
            "message": {"role": "user", "content": text}});
        lines.push_str(&format!("{line}\n"));
    }
    let dir = s.fx.home().join(".claude/projects/-work-scribe");
    s.fx.create_private_dir_all(&dir);
    let path = dir.join(format!("{session}.jsonl"));
    std::fs::write(&path, lines).unwrap();
    support::make_private(&path);
}

fn portrait_apply(
    s: &Setup,
    prepared: &serde_json::Value,
    answer: serde_json::Value,
    retry: bool,
) -> serde_json::Value {
    s.reply(
        "scribe.portrait-apply",
        json!({
            "window": prepared["window"], "count": prepared["count"],
            "no_reply": prepared["no_reply"], "refs": prepared["refs"],
            "crew": prepared["crew"], "answer": answer, "allow_retry": retry,
        }),
        portrait_config(s),
    )
}

#[test]
fn the_portrait_tools_draw_a_sample_check_the_answer_and_write_the_file() {
    let s = Setup::new();
    let file = s.fx.root().join("memory/portrait.md");
    // Too little to read: nothing is drawn.
    let empty = s.reply("scribe.portrait-prepare", json!({}), portrait_config(&s));
    assert_eq!(empty["ok"], true, "{empty}");
    assert_eq!(empty["output"]["too_little"], true, "{empty}");
    assert_eq!(
        empty["output"]["sample"],
        serde_json::Value::Null,
        "{empty}"
    );
    assert_eq!(empty["output"]["crew"], "sonnet", "{empty}");
    assert!(
        empty["output"]["summary"]
            .as_str()
            .unwrap()
            .starts_with("too little to read")
    );

    for n in 0..3 {
        let mut turns: Vec<(String, String, Option<String>)> = (0..70)
            .map(|i| {
                (
                    format!("u-{n}-{i}"),
                    format!("please rename module {i} and keep the tests green"),
                    Some(format!("Shall I go ahead with step {i} of {n}?")),
                )
            })
            .collect();
        // The first turn of the transcript has no reply.
        turns.insert(
            0,
            (
                format!("u-{n}-first"),
                "start the work on scribe now".into(),
                None,
            ),
        );
        // Bare approvals, under 20 characters.
        turns.extend((0..5).map(|i| {
            (
                format!("u-{n}-ok-{i}"),
                "yes go".into(),
                Some("Ready?".into()),
            )
        }));
        // Pasted material, over 500 characters, is never counted.
        turns.push((
            format!("u-{n}-paste"),
            "x".repeat(501),
            Some("Paste the log?".into()),
        ));
        portrait_turns(&s, n, &turns);
    }

    let prepared = s.reply(
        "scribe.portrait-prepare",
        json!({}),
        json!({"root": s.fx.root(), "transcripts": s.fx.home().join(".claude/projects"),
               "portrait_crew": "opus"}),
    );
    assert_eq!(prepared["ok"], true, "{prepared}");
    let out = &prepared["output"];
    assert_eq!(out["too_little"], false, "{out}");
    assert_eq!(out["eligible"], 210, "{out}");
    assert_eq!(out["count"], 210, "{out}");
    assert_eq!(out["too_short"], 15, "{out}");
    assert_eq!(out["no_reply"], 3, "{out}");
    assert_eq!(out["crew"], "opus", "{out}");
    let sample = out["sample"].as_str().unwrap();
    assert!(
        sample.starts_with(
            "Left out as too short (under 20 characters): 7% of the 225 messages that otherwise qualify.\n"
        ),
        "{sample}"
    );
    assert!(
        sample.contains("agent: …Shall I go ahead with step"),
        "{sample}"
    );
    assert!(!sample.contains("start the work") && !sample.contains("yes go"));
    assert_eq!(out["refs"].as_array().unwrap().len(), 210);

    // A refusal returns its reason once, and writes nothing.
    let bad = json!({"portrait": "The user renames things [999].", "lines": []});
    let retry = portrait_apply(&s, out, bad.clone(), true);
    assert_eq!(retry["ok"], true, "{retry}");
    assert_eq!(retry["output"]["status"], "retry", "{retry}");
    assert_eq!(retry["output"]["code"], "portrait_unknown_cite", "{retry}");
    assert!(
        retry["output"]["correction"]
            .as_str()
            .unwrap()
            .contains("portrait_unknown_cite")
    );
    let thin =
        json!({"portrait": "Renames [1].", "lines": [{"text": "Ask first.", "cites": [1, 2]}]});
    assert_eq!(
        portrait_apply(&s, out, thin, true)["output"]["code"],
        "portrait_thin_line"
    );
    // A second refusal fails and changes nothing.
    let failed = portrait_apply(&s, out, bad, false);
    assert_eq!(error_code(&failed), "portrait_unknown_cite", "{failed}");
    assert!(!file.exists());

    let mut answer = support::pass::orbit_output(&json!({
        "portrait": "## How they work\nThe user renames modules often [1, 2].",
        "lines": [{"text": "Keep the tests green when renaming.", "cites": [1, 2, 3]}],
    }));
    answer["model"] = json!("claude-opus-5-5");
    let written = portrait_apply(&s, out, answer.clone(), true);
    assert_eq!(written["ok"], true, "{written}");
    assert_eq!(written["output"]["status"], "written", "{written}");
    assert_eq!(written["output"]["count"], 210, "{written}");
    assert_eq!(written["output"]["lines"], 1, "{written}");
    let kept = std::fs::read_to_string(&file).unwrap();
    let first = &out["refs"][0];
    let cite = format!(
        "session:{} message:{}",
        first["session"].as_str().unwrap(),
        first["message"].as_str().unwrap()
    );
    assert!(kept.starts_with("# Portrait\n\n- date: "), "{kept}");
    assert!(
        kept.contains(
            "- messages read: 210\n- left out for no reply: 3\n- model: claude-opus-5-5\n"
        ),
        "{kept}"
    );
    assert!(
        kept.contains(&format!("The user renames modules often [{cite}; ")),
        "{kept}"
    );
    assert!(
        kept.contains("\n## Lines\n\n- Keep the tests green when renaming. ["),
        "{kept}"
    );
    let audit = support::audit_text(&s.fx.root());
    assert!(audit.contains("memory:portrait"), "{audit}");
    assert!(!audit.contains("renames modules"), "{audit}");

    // Refuse the audit start after a valid replacement was staged.
    let audit_path = s.fx.root().join("audit.jsonl");
    let saved_audit = s.fx.root().join("saved-audit.jsonl");
    std::fs::rename(&audit_path, &saved_audit).unwrap();
    s.fx.create_private_dir_all(&audit_path);
    answer["portrait"] = json!("Different text [1].");
    let rejected = portrait_apply(&s, out, answer, true);
    assert_eq!(error_code(&rejected), "audit_start_failed", "{rejected}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), kept);
    std::fs::remove_dir(&audit_path).unwrap();
    std::fs::rename(&saved_audit, &audit_path).unwrap();

    // `memory show portrait` prints it, as text and as JSON.
    let shown =
        s.fx.cmd(&["memory", "show", "portrait", "--json"])
            .output()
            .unwrap();
    assert!(shown.status.success(), "{}", text(&shown.stderr));
    let shown: serde_json::Value = serde_json::from_slice(&shown.stdout).unwrap();
    assert_eq!(shown["id"], "portrait", "{shown}");
    assert_eq!(shown["kind"], "portrait", "{shown}");
    assert_eq!(shown["text"], kept.as_str(), "{shown}");
    let plain = s.fx.cmd(&["memory", "show", "portrait"]).output().unwrap();
    assert!(plain.status.success(), "{}", text(&plain.stderr));
    assert!(text(&plain.stdout).contains("text\t- model: claude-opus-5-5"));
}

#[test]
fn memory_show_portrait_says_when_there_is_none() {
    let s = Setup::new();
    let out = s.fx.cmd(&["memory", "show", "portrait"]).output().unwrap();
    assert!(!out.status.success());
    let stderr = text(&out.stderr);
    assert!(stderr.contains("there is no portrait yet"), "{stderr}");
    assert!(stderr.contains("orbit job run scribe-portrait"), "{stderr}");
}
