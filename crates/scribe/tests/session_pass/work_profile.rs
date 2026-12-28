// The weekly profile run of Scribe's own worker
// (docs/design/worker/2_design.md §6), through `scribe work`, `scribe
// summaries profile` and a substitute `claude` on PATH. The sign-in and
// every text are invented, and no test reaches a real provider.

/// Put a substitute `claude` on PATH that runs `profile` for a profile
/// request and `window` for any other. A profile request is told by the
/// schema of its answer.
fn provider_of_both(setup: &Setup, window: &str, profile: &str) {
    provider(
        setup,
        &format!(
            "schema=\n\
             while [ $# -gt 0 ]; do\n\
             if [ \"$1\" = --json-schema ]; then schema=$2; fi\n\
             shift\n\
             done\n\
             case \"$schema\" in\n*milestones*)\n{profile}\n;;\n*)\n{window}\n;;\nesac"
        ),
    );
}

/// A substitute `claude` that answers a profile request with `projects`
/// under Projects and fails any other request.
fn profile_provider(setup: &Setup, projects: &str) {
    provider_of_both(setup, "exit 9", &printed(&profile_answer(projects)));
}

/// A store whose `ON` chat has a record and memory to refresh, a sign-in,
/// and Claude Code's summaries on. Nobody has said who writes the
/// profile. `None`, after saying so, when this machine cannot confine a
/// run: there is nothing to run.
#[expect(clippy::print_stderr, reason = "a test that could not run says so")]
fn profile_setup() -> Option<Setup> {
    if !support::confines() {
        eprintln!("SKIPPED: this machine cannot confine a run (sandbox_unavailable)");
        return None;
    }
    Some(profile_store())
}

/// The store of [`profile_setup`], on any machine: enough to ask whether
/// the profile is paused, which takes no confined run.
fn profile_store() -> Setup {
    let setup = memory_setup();
    setup.scribe("/scribe on");
    pass_on(&setup);
    let sign_in = setup.fx.root().join("sign-in/claude-code");
    support::private_dir_all(sign_in.parent().unwrap());
    std::fs::write(&sign_in, format!("{}\n", work_token())).unwrap();
    make_private(&sign_in);
    support::private_dir_all(&setup.fx.elsewhere("tmp"));
    set_summaries(&setup, &["on"]);
    setup
}

/// Set every time kept in `column` of `table` to `days` days ago: the
/// worker goes by the times the store keeps.
fn days_ago(setup: &Setup, table: &str, column: &str, days: u32) {
    support::sql(
        &setup.fx.root(),
        &format!(
            "UPDATE {table} SET {column} = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-{days} days')
             WHERE {column} IS NOT NULL;"
        ),
    );
}

/// What a worker reports of the profile and how many calls it made.
fn profile_run(setup: &Setup) -> (Value, Value) {
    let report = work(setup);
    (report["profile"].clone(), report["calls"].clone())
}

/// Summarise the Codex chat through Orbit's plugin, whose switch nobody
/// set: the chat then has a record.
fn codex_record(setup: &Setup) -> &'static str {
    let codex = codex_chat(setup);
    let config = json!({
        "root": setup.fx.root(), "codex_home": setup.fx.home().join(".codex"),
        "transcripts": "",
    });
    let passed = pass::run(
        |step, input| pass::plugin_step(&setup.fx, &[], step, input, &config),
        json!({}),
        |_, _| {
            Ok(json!({
                "title": "Compact widgets", "summary": "Chose compact widgets.",
                "goals": "Choose widgets", "next": [], "topics": ["widgets"],
                "related": [], "terms": [],
                "open": {
                    "heading": "Widget choice", "text": "Chose compact widgets.",
                    "topics": ["widgets"], "related": [],
                },
                "new": [],
            }))
        },
    )
    .unwrap();
    assert_eq!(passed["passes"][0]["result"], "written", "{passed}");
    codex
}

/// Forget the chat `chat` as the user does, with a typed line. The chat
/// need not have a record.
fn forget_chat(setup: &Setup, chat: &str) {
    let row = |column: &str| -> Option<String> {
        rusqlite::Connection::open_with_flags(
            setup.fx.root().join("scribe.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap()
        .query_row(
            &format!("SELECT {column} FROM sessions WHERE provider_session = ?1"),
            [chat],
            |row| row.get(0),
        )
        .unwrap()
    };
    let number = row("CAST(id AS TEXT)").unwrap();
    type_settlement(setup, &format!("#scribe forget s-{number}"));
    assert!(row("forgotten").is_some(), "s-{number} was not forgotten");
}

/// A preference the user stated in a Codex chat that has no record, as
/// the Codex agent records it for the line its Stop hook handed it.
/// Returns the chat and how the entry names it.
fn codex_preference(setup: &Setup) -> (&'static str, String) {
    let home = setup.fx.home();
    let said = "#scribe preferences: We prefer compact widgets.";
    let codex = codex_chat_saying(setup, home.to_str().unwrap(), &[("c-1", said)]);
    let related = format!("session:{codex}");
    let added = setup.run_any(
        &[
            "--provider",
            "codex",
            "entry",
            "add",
            "--tag",
            "preferences",
            "--author",
            "gpt",
            "--related",
            &related,
            "--quote",
            "We prefer compact widgets.",
            "--spoken",
            "We prefer compact widgets.",
        ],
        b"",
    );
    assert!(added.status.success(), "{}", text(&added.stderr));
    assert!(setup.record(codex).is_none());
    (codex, related)
}

/// The same preference for Claude Code: stated in a chat that has no
/// record and whose summaries nobody switched.
fn claude_preference(setup: &Setup) -> String {
    let said = "We prefer compact widgets.";
    setup.write(UNKNOWN, &[line("user", "q-1", said)]);
    let related = format!("session:{UNKNOWN}");
    let added = setup.run_any(
        &[
            "entry",
            "add",
            "--tag",
            "preferences",
            "--author",
            "opus",
            "--related",
            &related,
            "--quote",
            said,
            "--spoken",
            said,
        ],
        b"",
    );
    assert!(added.status.success(), "{}", text(&added.stderr));
    assert!(setup.record(UNKNOWN).is_none());
    related
}

/// Change which chats the one preference names.
fn rename_chats(setup: &Setup, change: &[&str]) {
    let args = ["entry", "update", "preferences-1", "--author", "gpt"];
    let updated = setup.run_any(&[&args[..], change].concat(), b"");
    assert!(updated.status.success(), "{}", text(&updated.stderr));
}

/// Leave the one entry as `entry add` stored it before a checked quote
/// kept its provider.
fn stored_as_cli(setup: &Setup) {
    support::sql(&setup.fx.root(), "UPDATE entries SET provider = 'cli';");
}

/// A preference stored as `cli` whose chat's name was taken off: its quote
/// stays, and nothing says whose chat it is of.
fn unnamed_stored_preference(setup: &Setup) {
    let (_, related) = codex_preference(setup);
    stored_as_cli(setup);
    rename_chats(setup, &["--remove-related", &related]);
    assert_eq!(the_entry(setup), (json!("cli"), json!([])));
}

/// The one entry of the store: the provider it says, and what it names.
fn the_entry(setup: &Setup) -> (Value, Value) {
    let entries = setup.run(&["entry", "list", "--json"], b"");
    let listed: Value = serde_json::from_slice(&entries.stdout).unwrap();
    assert_eq!(listed["total"], 1, "{listed}");
    let kept = &listed["entries"][0];
    (kept["provider"].clone(), kept["related"].clone())
}

/// Keep a line of the profile an old store wrote, as its upgrade left
/// it in history: it names no chat and no provider.
fn old_profile_line(setup: &Setup) {
    support::sql(
        &setup.fx.root(),
        "INSERT INTO memory_history (item, kind, text, sources, removed_at)
         VALUES ('profile', 'profile', 'Prefers compact widgets.', '[]', '2026-01-03T00:00:00Z');",
    );
}

/// The profile is paused: a worker makes no call for it, and `scribe
/// status` and the brief say so and name the command that asks.
fn assert_paused(setup: &Setup, case: &str) {
    assert_eq!(profile_run(setup), (Value::Null, json!(0)), "{case}");
    let shown = status(setup);
    assert_eq!(shown["profile"]["paused"], true, "{case}: {shown}");
    assert_eq!(shown["profile"]["writer"], Value::Null, "{case}: {shown}");
    let next = shown["next"].to_string();
    assert!(next.contains("scribe summaries profile"), "{case}: {shown}");
    let before = support::snapshot(&setup.fx.root());
    let told = brief(setup);
    assert!(
        told.contains("profile_paused") && told.contains("scribe summaries profile"),
        "{case}: {told}"
    );
    status(setup);
    assert!(
        support::snapshot(&setup.fx.root()) == before,
        "{case}: a read wrote to the store"
    );
}

/// A worker whose summaries are on writes the profile after its windows,
/// with one call, as long as every text it would send is its own
/// provider's. It does so once a week: not again while a worker's run or
/// the newest revision of the profile is younger than seven days.
#[test]
fn a_worker_writes_the_profile_once_a_week() {
    let Some(setup) = profile_setup() else {
        return;
    };
    profile_provider(&setup, "scribe, a memory store.");
    assert!(!memory_text(&setup).contains("a memory store"));

    let report = work(&setup);

    assert_eq!(
        (&report["profile"], &report["calls"], &report["code"]),
        (&json!("written"), &json!(1), &Value::Null),
        "{report}"
    );
    assert!(memory_text(&setup).contains("a memory store"));
    let shown = status(&setup);
    assert_eq!(shown["profile"]["paused"], false, "{shown}");
    assert_eq!(shown["profile"]["writer"], Value::Null, "{shown}");
    assert!(shown["profile"]["last_run"].is_string(), "{shown}");
    assert_eq!(shown["profile"]["last_failure"], Value::Null, "{shown}");
    assert!(!brief(&setup).contains("profile_paused"));
    // The run is audited as the plugin's was.
    let audited = support::audit_lines(&setup.fx.root())
        .iter()
        .filter(|line| line["command"] == "memory refresh")
        .count();
    assert_eq!(audited, 1);

    // Within the week no worker makes another.
    assert_eq!(profile_run(&setup), (Value::Null, json!(0)));
    // A run that finished eight days ago does not hold the next one back
    // while the profile itself is younger: whoever wrote it.
    days_ago(&setup, "summary_profile", "ran", 8);
    assert_eq!(profile_run(&setup), (Value::Null, json!(0)));
    // Nor does an old profile while a run finished within the week.
    days_ago(&setup, "profile_revisions", "created", 8);
    support::sql(
        &setup.fx.root(),
        "UPDATE summary_profile SET ran = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 days');",
    );
    assert_eq!(profile_run(&setup), (Value::Null, json!(0)));

    // Both a week old: the next worker makes the run. Nothing was said
    // since, so there is nothing to send, and the week counts from here.
    days_ago(&setup, "summary_profile", "ran", 8);
    assert_eq!(profile_run(&setup), (json!("nothing_new"), json!(0)));
    assert_eq!(profile_run(&setup), (Value::Null, json!(0)));
}

/// Whose words a profile request can hold decides whether the worker
/// sends it unasked. A chat of another provider on record pauses the
/// profile; so does a preference from another provider's chat that was
/// never recorded, in a store with only Claude Code chats on record, also
/// once that chat was forgotten and the preference names none, or once
/// the chat's name was taken off the preference and its quote stays; and so
/// does a chat that was forgotten while a profile is there, which may
/// still hold its words and no longer says whose they were, and a
/// preference forgotten then, which still names its chat, or names none
/// and no longer says whether it quoted one; and so does a line an old
/// store kept of the profile it wrote, which the first request carries
/// and which says nobody's name. The answer to `scribe summaries
/// profile` ends the pause.
#[test]
fn the_profile_waits_for_a_choice_where_its_words_are_not_one_providers() {
    for case in [
        "a Codex chat on record",
        "a Codex preference",
        "a Codex preference whose chat was forgotten",
        "a Codex preference that no longer names its chat",
        "a Codex preference that now names a Claude Code chat",
        "a Codex preference stored as cli",
        "a preference stored as cli whose chat was forgotten",
        "a preference stored as cli that no longer names its chat",
        "a forgotten Codex chat and a profile",
        "a Codex preference forgotten since a profile",
        "a preference that names no chat, forgotten since a profile",
        "a line of an old store's profile and no profile yet",
    ] {
        let Some(setup) = profile_setup() else {
            return;
        };
        profile_provider(&setup, "scribe, a memory store.");
        match case {
            "a Codex chat on record" => {
                codex_record(&setup);
            }
            "a Codex preference" => {
                // The chat has no record; the entry says whose it is.
                let (_, related) = codex_preference(&setup);
                assert_eq!(the_entry(&setup), (json!("codex"), json!([related])));
            }
            "a Codex preference whose chat was forgotten" => {
                // The preference stays, and no longer names the chat.
                let (codex, _) = codex_preference(&setup);
                forget_chat(&setup, codex);
                assert_eq!(
                    the_entry(&setup),
                    (json!("codex"), json!(["session:deleted"]))
                );
            }
            "a Codex preference that no longer names its chat" => {
                let (_, related) = codex_preference(&setup);
                rename_chats(&setup, &["--remove-related", &related]);
                assert_eq!(the_entry(&setup), (json!("codex"), json!([])));
            }
            "a Codex preference that now names a Claude Code chat" => {
                // The name is another's now; the quote is still Codex's.
                let (_, related) = codex_preference(&setup);
                let claude = format!("session:{ON}");
                rename_chats(
                    &setup,
                    &["--remove-related", &related, "--add-related", &claude],
                );
                assert_eq!(the_entry(&setup), (json!("codex"), json!([claude])));
            }
            "a Codex preference stored as cli" => {
                // It goes by the switch of the chat it names.
                codex_preference(&setup);
                stored_as_cli(&setup);
            }
            "a preference stored as cli whose chat was forgotten" => {
                // The preference stays, and no longer names the chat.
                let (codex, _) = codex_preference(&setup);
                stored_as_cli(&setup);
                forget_chat(&setup, codex);
                assert_eq!(
                    the_entry(&setup),
                    (json!("cli"), json!(["session:deleted"]))
                );
            }
            "a preference stored as cli that no longer names its chat" => {
                // The quote stays, and nothing says whose chat it is of.
                unnamed_stored_preference(&setup);
                let shown = setup.run(&["entry", "show", "preferences-1", "--json"], b"");
                let shown: Value = serde_json::from_slice(&shown.stdout).unwrap();
                assert_eq!(shown["quote"], "We prefer compact widgets.", "{shown}");
            }
            "a forgotten Codex chat and a profile" => {
                // The profile is written first, from Claude Code's chat.
                assert_eq!(profile_run(&setup), (json!("written"), json!(1)), "{case}");
                let codex = codex_record(&setup);
                forget_chat(&setup, codex);
                days_ago(&setup, "summary_profile", "ran", 8);
                days_ago(&setup, "profile_revisions", "created", 8);
            }
            "a Codex preference forgotten since a profile" => {
                // Forgetting erases the preference's words and keeps the
                // chat it named: the profile before it may hold them.
                assert_eq!(profile_run(&setup), (json!("written"), json!(1)), "{case}");
                let (_, related) = codex_preference(&setup);
                type_settlement(&setup, "#scribe forget preferences-1");
                let shown = setup.run(&["entry", "show", "preferences-1", "--json"], b"");
                let shown: Value = serde_json::from_slice(&shown.stdout).unwrap();
                assert_eq!(
                    (&shown["status"], &shown["related"], &shown["quote"]),
                    (&json!("forgotten"), &json!([related]), &Value::Null),
                    "{shown}"
                );
                days_ago(&setup, "summary_profile", "ran", 8);
                days_ago(&setup, "profile_revisions", "created", 8);
            }
            "a preference that names no chat, forgotten since a profile" => {
                // Forgetting erases the quote as well, which alone told it
                // from one typed at the command line, where the entry kept
                // no provider.
                assert_eq!(profile_run(&setup), (json!("written"), json!(1)), "{case}");
                unnamed_stored_preference(&setup);
                type_settlement(&setup, "#scribe forget preferences-1");
                let shown = setup.run(&["entry", "show", "preferences-1", "--json"], b"");
                let shown: Value = serde_json::from_slice(&shown.stdout).unwrap();
                assert_eq!(
                    (&shown["status"], &shown["related"], &shown["quote"]),
                    (&json!("forgotten"), &json!([]), &Value::Null),
                    "{shown}"
                );
                days_ago(&setup, "summary_profile", "ran", 8);
                days_ago(&setup, "profile_revisions", "created", 8);
            }
            "a line of an old store's profile and no profile yet" => {
                // The first request would carry it as a hint.
                old_profile_line(&setup);
            }
            other => panic!("no such case: {other}"),
        }

        assert_paused(&setup, case);

        // The user's answer ends the pause, for the provider it names.
        profile_writer(&setup, "claude-code");
        let (profile, calls) = profile_run(&setup);
        assert!(
            profile == "written" || profile == "unchanged" || profile == "nothing_new",
            "{case}: {profile}"
        );
        assert!(calls == 1 || profile == "nothing_new", "{case}: {calls}");
        let shown = status(&setup);
        assert_eq!(shown["profile"]["paused"], false, "{case}: {shown}");
        assert_eq!(shown["profile"]["writer"], "claude-code", "{case}: {shown}");
        assert!(!brief(&setup).contains("profile_paused"), "{case}");
    }
}

/// A preference counts for the provider whose chat its quote was checked
/// in, whether that chat was ever recorded and whatever the entry names
/// afterwards: Claude Code's leaves Claude Code writing the profile
/// unasked, and Codex's pauses it. One stored as `cli` goes by the switch
/// of the chat it names, as before. Only the worker's own call needs a
/// confined run, so the pause is asked on every machine.
#[test]
fn a_checked_quote_counts_for_the_provider_of_its_chat() {
    let confines = support::confines();
    for (case, paused) in [
        ("a Claude Code chat with no record", false),
        ("a Claude Code chat whose name was taken off", false),
        ("stored as cli, naming a Claude Code chat", false),
        ("a Codex chat with no record", true),
        (
            "a Codex chat whose name gave way to a Claude Code one",
            true,
        ),
    ] {
        let setup = profile_store();
        let switched_on = format!("session:{ON}");
        match case {
            "a Claude Code chat with no record" => {
                let related = claude_preference(&setup);
                assert_eq!(the_entry(&setup), (json!("claude-code"), json!([related])));
            }
            "a Claude Code chat whose name was taken off" => {
                let related = claude_preference(&setup);
                rename_chats(&setup, &["--remove-related", &related]);
                assert_eq!(the_entry(&setup), (json!("claude-code"), json!([])));
            }
            "stored as cli, naming a Claude Code chat" => {
                let related = claude_preference(&setup);
                stored_as_cli(&setup);
                rename_chats(
                    &setup,
                    &["--remove-related", &related, "--add-related", &switched_on],
                );
                assert_eq!(the_entry(&setup), (json!("cli"), json!([switched_on])));
            }
            "a Codex chat with no record" => {
                let (_, related) = codex_preference(&setup);
                assert_eq!(the_entry(&setup), (json!("codex"), json!([related])));
            }
            "a Codex chat whose name gave way to a Claude Code one" => {
                let (_, related) = codex_preference(&setup);
                rename_chats(
                    &setup,
                    &["--remove-related", &related, "--add-related", &switched_on],
                );
                assert_eq!(the_entry(&setup), (json!("codex"), json!([switched_on])));
            }
            other => panic!("no such case: {other}"),
        }

        assert_eq!(status(&setup)["profile"]["paused"], paused, "{case}");
        assert_eq!(brief(&setup).contains("profile_paused"), paused, "{case}");
        if confines {
            profile_provider(&setup, "scribe, a memory store.");
            let expected = if paused {
                (Value::Null, json!(0))
            } else {
                (json!("written"), json!(1))
            };
            assert_eq!(profile_run(&setup), expected, "{case}");
        }
    }
}

/// What pauses nothing: a chat that was forgotten before any profile was
/// written, since no profile holds its words, a note typed at the
/// command line, which came from no provider's chat, and a line of an
/// old store's profile once a profile is there, since only the first
/// request carries it.
#[test]
fn the_profile_is_not_paused_by_words_no_request_can_hold() {
    let Some(setup) = profile_setup() else {
        return;
    };
    profile_provider(&setup, "scribe, a memory store.");
    let codex = codex_record(&setup);
    forget_chat(&setup, codex);
    // The store keeps times to the second, and a chat forgotten in the
    // second the first profile was written counts as held by it.
    days_ago(&setup, "sessions", "forgotten", 1);
    setup.fx.check(
        Cli(&[
            "entry",
            "add",
            "--tag",
            "preferences",
            "--author",
            "opus",
            "Progress updates go in every message.",
        ]),
        Success,
    );

    assert_eq!(status(&setup)["profile"]["paused"], false);
    assert_eq!(profile_run(&setup), (json!("written"), json!(1)));
    // Nor is it paused once the profile is there: that chat was gone
    // before the first one was written.
    assert_eq!(status(&setup)["profile"]["paused"], false);
    // A week on, with that chat still gone before the first profile, a
    // line of an old store's profile is in no request either.
    old_profile_line(&setup);
    days_ago(&setup, "sessions", "forgotten", 9);
    days_ago(&setup, "summary_profile", "ran", 8);
    days_ago(&setup, "profile_revisions", "created", 8);
    assert_eq!(status(&setup)["profile"]["paused"], false);
    let (profile, _) = profile_run(&setup);
    assert!(
        profile == "written" || profile == "nothing_new",
        "{profile}"
    );
}

/// Every file of an export of the store but the audit log, by its path
/// in the export.
fn exported_but_the_audit(setup: &Setup, to: &str) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let target = setup.fx.elsewhere(to);
    setup.run(&["export", target.to_str().unwrap()], b"");
    support::snapshot(&target)
        .into_iter()
        .map(|(path, bytes, _)| (path.strip_prefix(&target).unwrap().to_owned(), bytes))
        .filter(|(path, _)| !path.ends_with("audit.jsonl"))
        .collect()
}

/// Who was chosen writes the profile and nobody else does, whatever the
/// store holds. With `none`, and with a provider that has no run of
/// Scribe's own yet, chats are still summarised and the profile stays as
/// it is; the answer for such a provider says so at once. A choice is
/// audited with the writer's name, the same answer again changes
/// nothing, and an export does not carry the choice, as it does not
/// carry the switch.
#[test]
fn the_chosen_writer_writes_the_profile_and_nobody_else() {
    for (writer, runs) in [("claude-code", true), ("codex", false), ("none", false)] {
        let Some(setup) = profile_setup() else {
            return;
        };
        // The chosen writer's request holds the other provider's chat.
        provider_of_both(
            &setup,
            "exit 9",
            &format!(
                "case \"$request\" in *'Chose compact widgets.'*) ;; *) exit 4 ;; esac\n{}",
                printed(&profile_answer("scribe, a memory store."))
            ),
        );
        codex_record(&setup);
        let before = memory_text(&setup);
        let exported = exported_but_the_audit(&setup, "export-before");

        let out = switched(
            &setup,
            &["summaries", "profile", "--writer", writer, "--json"],
        );

        assert!(out.status.success(), "{writer}: {}", text(&out.stderr));
        assert!(
            exported_but_the_audit(&setup, "export-after") == exported,
            "{writer}: the export changed with the choice"
        );
        let chosen: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(
            (&chosen["profile"], &chosen["changed"]),
            (&json!(writer), &json!(true)),
            "{chosen}"
        );
        let detail = chosen["detail"].as_str().unwrap_or_default();
        assert_eq!(
            detail.contains("has no run of Scribe's own yet"),
            writer == "codex",
            "{chosen}"
        );
        let again = switched(
            &setup,
            &["summaries", "profile", "--writer", writer, "--json"],
        );
        let same: Value = serde_json::from_slice(&again.stdout).unwrap();
        assert_eq!(same["changed"], false, "{same}");
        let audited: Vec<_> = switch_audit(&setup)
            .into_iter()
            .filter(|(command, _, _)| command == "summaries profile")
            .collect();
        assert_eq!(
            audited,
            [(
                String::from("summaries profile"),
                String::from(writer),
                String::new()
            )]
        );

        let (profile, calls) = profile_run(&setup);
        assert_eq!(profile == "written", runs, "{writer}: {profile}");
        assert_eq!(calls, json!(u8::from(runs)), "{writer}");
        assert_eq!(memory_text(&setup) == before, !runs, "{writer}");
        let shown = status(&setup);
        assert_eq!(shown["profile"]["writer"], writer, "{shown}");
        assert_eq!(shown["profile"]["paused"], false, "{shown}");
        assert_eq!(
            shown["profile"]["waits_for"],
            if writer == "codex" {
                json!("codex")
            } else {
                Value::Null
            },
            "{shown}"
        );
        assert!(!brief(&setup).contains("profile_paused"), "{writer}");
    }
}

/// `scribe summaries profile` changes nothing without the user's answer:
/// with no terminal to ask on it exits 2 and names `--writer`, and a
/// writer that is none of the three is refused. `--provider` does not
/// choose the writer, and `claude` is taken as the question says it.
#[test]
fn only_an_answer_chooses_the_profiles_writer() {
    let setup = Setup::new();
    let chosen = || status_writer(&setup);
    let refused = switched(&setup, &["summaries", "profile"]);
    assert_eq!(refused.status.code(), Some(2), "{}", text(&refused.stderr));
    assert!(text(&refused.stderr).contains("--writer"));
    let unknown = switched(&setup, &["summaries", "profile", "--writer", "gemini"]);
    assert_eq!(unknown.status.code(), Some(2), "{}", text(&unknown.stderr));
    assert_eq!(chosen(), None);

    let out = switched(
        &setup,
        &[
            "--provider",
            "codex",
            "summaries",
            "profile",
            "--writer",
            "claude",
        ],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(chosen().as_deref(), Some("claude-code"));
}

/// The writer the store has on record, read from the database.
fn status_writer(setup: &Setup) -> Option<String> {
    let db = setup.fx.root().join("scribe.db");
    if !db.exists() {
        return None;
    }
    rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .unwrap()
        .query_row("SELECT choice FROM summary_profile", [], |row| row.get(0))
        .ok()
        .flatten()
}

/// A worker whose provider's summaries are off makes no profile call,
/// also where its provider was chosen, and no other provider's worker
/// writes the profile in its place: the profile stays as it is.
#[test]
fn a_chosen_writer_whose_summaries_are_off_writes_nothing() {
    let Some(setup) = profile_setup() else {
        return;
    };
    profile_provider(&setup, "scribe, a memory store.");
    profile_writer(&setup, "claude-code");
    set_summaries(&setup, &["off"]);
    let before = memory_text(&setup);

    let report = work(&setup);

    assert_eq!(
        (&report["status"], &report["calls"], &report["profile"]),
        (&json!("off"), &json!(0), &Value::Null),
        "{report}"
    );
    assert_eq!(memory_text(&setup), before);
    // Scribe writes the profile only while a provider's summaries are on.
    assert_eq!(status(&setup)["profile"], Value::Null);

    set_summaries(&setup, &["on"]);
    assert_eq!(profile_run(&setup), (json!("written"), json!(1)));
}

/// A profile run that fails is kept with its code and time, shown by
/// `scribe status`, and tried again a day later, once a day. Here the
/// answer is refused twice: the run costs its call and the correction's.
#[test]
fn a_failed_profile_run_is_shown_and_tried_again_a_day_later() {
    let Some(setup) = profile_setup() else {
        return;
    };
    let mut refused = profile_answer("scribe, a memory store.");
    refused["profile"] = json!("no headings here");
    provider_of_both(&setup, "exit 9", &printed(&refused));
    let before = memory_text(&setup);

    let report = work(&setup);

    assert_eq!(
        (&report["profile"], &report["calls"], &report["code"]),
        (&json!("failed"), &json!(2), &Value::Null),
        "{report}"
    );
    assert_eq!(memory_text(&setup), before);
    let shown = status(&setup);
    let failure = &shown["profile"]["last_failure"];
    assert!(
        failure["code"].as_str().unwrap().starts_with("profile_"),
        "{shown}"
    );
    assert!(failure["at"].is_string(), "{shown}");
    assert_eq!(shown["profile"]["last_run"], Value::Null, "{shown}");
    let plain = support::text(&setup.run(&["status"], b"").stdout);
    assert!(plain.contains("profile run:  failed (profile_"), "{plain}");
    // Not in the brief: a failing profile is no warning to an agent.
    assert!(!brief(&setup).contains("profile_"));

    // The same day: no further call.
    assert_eq!(profile_run(&setup), (Value::Null, json!(0)));
    // A day later it is tried again, and a run that succeeds clears it.
    days_ago(&setup, "summary_profile", "failed", 2);
    profile_provider(&setup, "scribe, a memory store.");
    assert_eq!(profile_run(&setup), (json!("written"), json!(1)));
    let shown = status(&setup);
    assert_eq!(shown["profile"]["last_failure"], Value::Null, "{shown}");
    assert!(shown["profile"]["last_run"].is_string(), "{shown}");
}

/// A day whose calls the chats used up makes no profile call, and that
/// is no failure of the profile: the next worker with a call to spend
/// makes the run.
#[test]
fn a_day_used_up_by_chats_makes_no_profile_call() {
    let Some(setup) = profile_setup() else {
        return;
    };
    profile_provider(&setup, "scribe, a memory store.");
    let config = setup.fx.root().join("config.toml");
    let limit = |calls: u32| {
        std::fs::write(&config, format!("[summaries]\ndaily_limit = {calls}\n")).unwrap();
        make_private(&config);
    };
    support::sql(
        &setup.fx.root(),
        &format!(
            "INSERT INTO summary_calls (day, calls) VALUES ('{}', 3)",
            time::OffsetDateTime::now_utc().date()
        ),
    );
    let before = memory_text(&setup);

    limit(3);
    let report = work(&setup);

    assert_eq!(
        (&report["code"], &report["calls"], &report["profile"]),
        (&json!("daily_limit"), &json!(0), &Value::Null),
        "{report}"
    );
    assert_eq!(memory_text(&setup), before);
    let shown = status(&setup);
    assert_eq!(shown["profile"]["last_failure"], Value::Null, "{shown}");
    assert_eq!(shown["profile"]["last_run"], Value::Null, "{shown}");

    limit(4);
    assert_eq!(profile_run(&setup), (json!("written"), json!(1)));
}

/// By hand the profile is written as before: nothing is asked, whatever
/// the store holds and whoever was or was not chosen. A profile written
/// so counts for the week as a worker's does: no worker follows it with
/// another until it is seven days old.
#[test]
fn a_profile_written_by_hand_is_not_asked_for_and_counts_for_the_week() {
    let Some(setup) = profile_setup() else {
        return;
    };
    profile_provider(&setup, "from the worker.");
    codex_record(&setup);
    assert_paused(&setup, "two providers on record");

    let prepared = memory_json(&setup, &["prepare"]);
    assert_eq!(prepared["nothing_new"], false, "{prepared}");
    assert_eq!(prepared["session_ids"].as_array().unwrap().len(), 2);
    let request = json!({
        "basis": prepared["basis"], "cursor_to": prepared["cursor_to"],
        "session_ids": prepared["session_ids"], "backlog": prepared["backlog"],
        "passed_stems": prepared["passed_stems"],
        "answer": profile_answer("written by hand."), "allow_retry": false,
    });
    let applied = setup.run(
        &["memory", "apply", "--json"],
        request.to_string().as_bytes(),
    );
    let refreshed: Value = serde_json::from_slice(&applied.stdout).unwrap();
    assert_eq!(refreshed["result"], "written", "{refreshed}");
    assert!(memory_text(&setup).contains("written by hand."));
    // It was not the worker's run.
    assert_eq!(status(&setup)["profile"]["last_run"], Value::Null);

    profile_writer(&setup, "claude-code");
    assert_eq!(profile_run(&setup), (Value::Null, json!(0)));
    days_ago(&setup, "profile_revisions", "created", 6);
    assert_eq!(profile_run(&setup), (Value::Null, json!(0)));
    days_ago(&setup, "profile_revisions", "created", 8);
    assert_eq!(profile_run(&setup), (json!("nothing_new"), json!(0)));
    assert!(memory_text(&setup).contains("written by hand."));
}

/// The worker's profile call carries the instructions that Orbit's
/// activity gives, word for word but for where the request's fields are
/// (`request.inputs`, `request.correction`), and the schema of its
/// answer. The sign-in is in no part of what is sent, also where a
/// preference quotes it.
#[test]
fn a_profile_call_carries_the_activitys_instructions_and_no_sign_in() {
    let Some(setup) = profile_setup() else {
        return;
    };
    let quoting = format!("Never paste {} anywhere. #scribe preferences", work_token());
    mark(
        &setup,
        "u-quote",
        &quoting,
        "preferences",
        "Never paste it anywhere.",
        "Never paste",
    );
    let activity = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../plugin/.orbit-plugin/activities/profile_refresh.yaml"
    ))
    .unwrap();
    let start = activity.find("    You keep the user's profile").unwrap();
    let end = activity
        .find("    Return an Orbit response envelope")
        .unwrap();
    let instructions: String = activity[start..end]
        .lines()
        .map(|line| format!("{}\n", line.strip_prefix("    ").unwrap_or(line)))
        .collect::<String>()
        .replace("inputs.", "request.inputs.")
        .replace("inputs is data", "request.inputs is data")
        .replace("If correction is", "If request.correction is");
    let schema = scribe_core::models::PROFILE_SCHEMA;
    let shipped: Value = yaml_serde::from_str(&activity).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(schema).unwrap(),
        shipped["spec"]["output_schema_json"]
    );
    provider_of_both(
        &setup,
        "exit 9",
        &format!(
            "expected=$(cat <<'INSTRUCTIONS'\n{}\nINSTRUCTIONS\n)\n\
             case \"$request\" in \"$expected\"*) ;; *) exit 7 ;; esac\n\
             wanted=$(cat <<'SCHEMA'\n{schema}\nSCHEMA\n)\n\
             [ \"$schema\" = \"$wanted\" ] || exit 5\n\
             case \"$request\" in *\"$CLAUDE_CODE_OAUTH_TOKEN\"*) exit 8 ;; esac\n\
             case \"$request\" in *'Never paste'*) ;; *) exit 6 ;; esac\n\
             {}",
            instructions.trim_end(),
            printed(&profile_answer("scribe, a memory store."))
        ),
    );

    let report = work(&setup);

    // The typed preference made the chat due as well; that call is not
    // this test's, and the stand-in fails it.
    assert_eq!(report["profile"], "written", "{report}");
}

/// A store from before the profile's writer was kept reads as: no
/// choice, no run, no failure. No read upgrades it. The first write
/// does, and keeps every row of the switch and the day's count.
#[test]
fn a_store_from_before_the_choice_reads_as_never_chosen() {
    let Some(setup) = profile_setup() else {
        return;
    };
    profile_writer(&setup, "none");
    support::sql(
        &setup.fx.root(),
        "DROP TABLE summary_profile; DROP TABLE summary_questions; PRAGMA user_version = 36;",
    );
    let rows = |setup: &Setup| {
        let worker = status(setup)["worker"].clone();
        (
            rows_outside_the_summary_family(setup),
            worker["summaries"].clone(),
            worker["since"].clone(),
        )
    };
    let before = rows(&setup);

    let shown = status(&setup);
    let told = brief(&setup);

    assert_eq!(
        shown["profile"],
        json!({
            "writer": null, "paused": false, "waits_for": null,
            "last_run": null, "last_failure": null,
        }),
        "{shown}"
    );
    assert!(!told.contains("profile_paused"), "{told}");
    let (version, tables) = version_and_summary_tables(&setup);
    assert_eq!(version, 36);
    assert!(
        !tables.contains(&String::from("summary_profile")),
        "{tables:?}"
    );

    profile_writer(&setup, "none");

    let (version, tables) = version_and_summary_tables(&setup);
    assert_eq!(version, 39);
    assert!(
        tables.contains(&String::from("summary_profile")),
        "{tables:?}"
    );
    assert!(rows(&setup) == before, "the upgrade changed a row");
    assert_eq!(status(&setup)["profile"]["writer"], "none");
}
