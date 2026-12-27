// An ended chat whose transcript never comes back stops waiting
// (docs/design/worker/2_design.md §3): a pass that still finds it unread
// seven days or more after the first pass that did settles its switch and
// writes nothing else, and `scribe status` says so for seven days.

/// Say that the `ON` chat was switched on long ago: a look counts only
/// from after its switch was last turned on.
fn on_since_long_ago(setup: &Setup) {
    support::set_switch(&setup.fx.root(), ON, "since", "'2026-01-01T00:00:00Z'");
}

/// Move the folder that holds the transcripts out of the provider's tree,
/// or back into it.
fn move_transcripts(setup: &Setup, back: bool) {
    let folder = setup.transcript(ON).parent().unwrap().to_owned();
    let away = setup.fx.home().join("away");
    if back {
        std::fs::rename(away, folder).unwrap();
    } else {
        std::fs::rename(folder, away).unwrap();
    }
}

/// The `ON` chat switched on long ago, its transcript gone and the chat
/// ended. The fixture's other chat still has its transcript, so the
/// provider's transcripts as a whole are found. Returns what `ON` said.
fn ended_without_a_transcript(setup: &Setup) -> Vec<u8> {
    let said = std::fs::read(setup.transcript(ON)).unwrap();
    setup.scribe("/scribe on");
    on_since_long_ago(setup);
    std::fs::remove_file(setup.transcript(ON)).unwrap();
    setup.hook("session-end", &setup.payload("SessionEnd"));
    assert_eq!(setup.control()["final"], true);
    said
}

/// A time `ago` before now, as the store writes one. The pass's clock
/// counts whole seconds, so this one does too: a pass that runs now is
/// never less than `ago` after it.
fn stamp_ago(ago: time::Duration) -> String {
    let format = time::format_description::well_known::Rfc3339;
    let now = time::OffsetDateTime::now_utc()
        .replace_nanosecond(0)
        .unwrap();
    (now - ago).format(&format).unwrap()
}

/// Say that a pass first found the `ON` chat unread `ago` before now.
fn first_found_unread(setup: &Setup, ago: time::Duration) {
    first_found_unread_in(setup, ON, ago);
}

/// [`first_found_unread`] for `session`.
fn first_found_unread_in(setup: &Setup, session: &str, ago: time::Duration) {
    support::sql(
        &setup.fx.root(),
        &format!(
            "INSERT INTO session_unread (session, since) VALUES ('{session}', '{at}')
             ON CONFLICT (session) DO UPDATE SET since = excluded.since, ended = NULL",
            at = stamp_ago(ago)
        ),
    );
}

/// What the store keeps of the `ON` chat found unread: since when, and
/// when it stopped waiting.
fn kept_unread(setup: &Setup) -> Option<(time::OffsetDateTime, Option<time::OffsetDateTime>)> {
    let format = time::format_description::well_known::Rfc3339;
    let at = |text: String| time::OffsetDateTime::parse(&text, &format).unwrap();
    rusqlite::Connection::open_with_flags(
        setup.fx.root().join("scribe.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap()
    .query_row(
        &format!("SELECT since, ended FROM session_unread WHERE session = '{ON}'"),
        [],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
    )
    .ok()
    .map(|(since, ended)| (at(since), ended.map(at)))
}

/// The next automatic look at the `ON` chat once its wait is over: what the
/// plugin's pass says of it.
fn look(setup: &Setup) -> Value {
    setup.expire_retry();
    let met = plugin_pass(setup, "prepare", json!({}));
    assert_eq!(met["needs_model"], false, "{met}");
    met["settled"][0]["result"].clone()
}

/// Every row of `table`, each column as text: equal lists mean no change.
fn rows_of(setup: &Setup, table: &str) -> Vec<String> {
    let conn = rusqlite::Connection::open_with_flags(
        setup.fx.root().join("scribe.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let mut select = conn
        .prepare(&format!("SELECT * FROM {table} ORDER BY 1, 2"))
        .unwrap();
    let columns = select.column_count();
    select
        .query_map([], |row| {
            (0..columns)
                .map(|column| row.get_ref(column).map(|value| format!("{value:?}")))
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .unwrap()
        .map(|row| row.unwrap().join("|"))
        .collect()
}

/// The line of `scribe status` about chats that stopped waiting, or none.
fn ended_line(setup: &Setup) -> Option<String> {
    text(&setup.run(&["status"], b"").stdout)
        .lines()
        .find(|line| line.starts_with("ended unread:"))
        .map(str::to_owned)
}

/// The first look keeps its time and the chat waits as before. A look less
/// than seven days later keeps that time and waits again. The look seven
/// days after the first ends the wait: the switch is settled and stays on,
/// no record is written, the store keeps when, and the pass says so under
/// its own word. Nothing counts the chat as waiting any more, no automatic
/// pass takes it or names it, and status names it on a line that is no
/// problem and no step. A pass by hand is the way back.
#[test]
fn an_ended_chat_still_unread_seven_days_after_it_was_first_found_so_stops_waiting() {
    let setup = Setup::new();
    let said = ended_without_a_transcript(&setup);
    assert_eq!(kept_unread(&setup), None);

    assert_eq!(look(&setup), "waiting");
    let (first, ended) = kept_unread(&setup).expect("the first look is kept");
    assert_eq!(ended, None);
    assert!((time::OffsetDateTime::now_utc() - first).whole_seconds() < 60);

    let week = time::Duration::days(7);
    first_found_unread(&setup, week - time::Duration::minutes(1));
    let before = kept_unread(&setup);
    assert_eq!(look(&setup), "waiting");
    assert_eq!(kept_unread(&setup), before, "the first look's time stays");
    let switch = setup.control();
    assert_eq!(
        (&switch["due"], &switch["final"]),
        (&json!(true), &json!(true)),
        "{switch}"
    );
    assert_eq!(status(&setup)["ended_unread"], 0);
    assert_eq!(ended_line(&setup), None);

    first_found_unread(&setup, week);
    let lines = setup.audit_lines();
    let steps = status(&setup)["next"].clone();
    assert_eq!(look(&setup), "ended_unread");

    let switch = setup.control();
    assert_eq!(
        (
            &switch["on"],
            &switch["due"],
            &switch["final"],
            &switch["retry_after"],
            &switch["consecutive_failures"]
        ),
        (
            &json!(true),
            &json!(false),
            &json!(false),
            &Value::Null,
            &json!(0)
        ),
        "{switch}"
    );
    let (_, ended) = kept_unread(&setup).expect("the store keeps the reason");
    assert!((time::OffsetDateTime::now_utc() - ended.expect("when it ended")).whole_seconds() < 60);
    assert!(setup.record(ON).is_none());
    assert_eq!(setup.audit_lines(), lines + 1, "the end is audited once");
    let shown = status(&setup);
    assert_eq!(
        (
            &shown["ended_unread"],
            &shown["waiting"],
            &shown["problem"],
            &shown["failing"],
            &shown["next"]
        ),
        (&json!(1), &json!(0), &Value::Null, &json!([]), &steps),
        "{shown}"
    );
    assert_eq!(
        ended_line(&setup).as_deref(),
        Some(
            "ended unread: 1 in the last 7 days: no transcript came back; records and saved \
             messages are as they were"
        )
    );
    // No pass waits for it, and none takes it again.
    let by_hand = setup.run_any(&["session", "pass", "--json"], b"");
    let report: Value = serde_json::from_slice(&by_hand.stdout).unwrap();
    assert_eq!(
        (&report["passes"], &report["remaining"]),
        (&json!([]), &json!(0)),
        "{report}"
    );
    let notice = text(&by_hand.stderr);
    assert!(!notice.contains("waiting"), "{notice}");
    assert!(!notice.contains(ON), "{notice}");

    // It is at rest: with its transcript there again and no hook, no
    // automatic pass takes it. Named by hand it is read at once, and
    // nothing says any longer that it ended unread.
    put_back(&setup, &said);
    let automatic = setup.run_any(&["session", "pass", "--json"], b"");
    let report: Value = serde_json::from_slice(&automatic.stdout).unwrap();
    assert_eq!(report["passes"], json!([]), "{report}");
    let named = setup.pass_session(ON);
    let report: Value = serde_json::from_slice(&named.stdout).unwrap();
    assert_eq!(report["passes"][0]["result"], "written", "{report}");
    assert_eq!(kept_unread(&setup), None);
    assert_eq!(status(&setup)["ended_unread"], 0);
}

/// Only an ended chat with no transcript, or none with a message, where
/// its provider's transcripts are found ends this way. Each row was first
/// found unread 30 days ago, and an automatic look meets it, but for the
/// row named by hand. The last column says what the store then keeps of
/// that time.
#[test]
fn nothing_else_ends_a_chat_that_was_found_unread_long_ago() {
    type Stage = fn(&Setup, &[u8]);
    let long_ago = time::Duration::days(30);
    let rows: [(&str, Stage, &str, &str); 11] = [
        ("no transcript", |_, _| {}, "ended_unread", "ended"),
        (
            "a transcript with no message in it",
            |setup, _| setup.write(ON, &[]),
            "ended_unread",
            "ended",
        ),
        (
            "a chat that has not ended",
            |setup, _| support::set_switch(&setup.fx.root(), ON, "final", "0"),
            "waiting",
            "kept",
        ),
        ("a chat named by hand", |_, _| {}, "waiting by hand", "kept"),
        (
            "a transcript that is there again",
            |setup, said| put_back(setup, said),
            "written",
            "gone",
        ),
        (
            "a switch turned off and on since",
            |setup, _| {
                setup.scribe("/scribe off");
                setup.scribe("/scribe on");
                setup.hook("session-end", &setup.payload("SessionEnd"));
            },
            "waiting",
            "anew",
        ),
        (
            "a folder with no transcript in it",
            |setup, _| std::fs::remove_file(setup.transcript(NEVER)).unwrap(),
            "waiting",
            "gone",
        ),
        (
            "a folder that is not there",
            |setup, _| move_transcripts(setup, false),
            "waiting",
            "gone",
        ),
        (
            "an entry of its name that is no file",
            |setup, _| std::fs::create_dir(setup.transcript(ON)).unwrap(),
            "waiting",
            "gone",
        ),
        (
            "a transcript that others can write",
            |setup, said| {
                use std::os::unix::fs::PermissionsExt as _;
                std::fs::write(setup.transcript(ON), said).unwrap();
                let open = std::fs::Permissions::from_mode(0o666);
                std::fs::set_permissions(setup.transcript(ON), open).unwrap();
            },
            "failed",
            "gone",
        ),
        (
            "a transcript that cannot be opened",
            |setup, said| {
                use std::os::unix::fs::PermissionsExt as _;
                put_back(setup, said);
                let shut = std::fs::Permissions::from_mode(0o000);
                std::fs::set_permissions(setup.transcript(ON), shut).unwrap();
            },
            "failed",
            "gone",
        ),
    ];
    for (case, stage, result, keeps) in rows {
        let setup = Setup::new();
        let said = ended_without_a_transcript(&setup);
        first_found_unread(&setup, long_ago);
        let first = kept_unread(&setup);
        stage(&setup, &said);

        let found = if result == "waiting by hand" {
            let named = setup.pass_session(ON);
            let report: Value = serde_json::from_slice(&named.stdout).unwrap();
            assert_eq!(report["passes"][0]["result"], "waiting", "{case}: {report}");
            String::from(result)
        } else {
            setup.expire_retry();
            let run = plugin_run(&setup);
            results(&run)
                .into_iter()
                .find(|(id, _)| id == ON)
                .map_or_else(|| run.to_string(), |(_, result)| result)
        };

        assert_eq!(found, result, "{case}");
        let kept = kept_unread(&setup);
        match keeps {
            "kept" => assert_eq!(kept, first, "{case}"),
            "gone" => assert_eq!(kept, None, "{case}"),
            "ended" => {
                let (since, ended) = kept.expect(case);
                assert_eq!(Some(since), first.map(|(since, _)| since), "{case}");
                assert!(ended.is_some(), "{case}");
            }
            _ => {
                let (since, ended) = kept.expect(case);
                assert!(since > first.unwrap().0 + long_ago / 2, "{case}");
                assert_eq!(ended, None, "{case}");
            }
        }
        let ends = result == "ended_unread";
        assert_eq!(status(&setup)["ended_unread"], u8::from(ends), "{case}");
        assert_eq!(
            setup.control()["due"],
            json!(!ends && result != "written"),
            "{case}"
        );
    }
}

/// The time does not run while the provider's transcripts as a whole
/// cannot be found. A folder that was away for longer than the seven days
/// ends no wait when it is back: the first look with it back is a first
/// look, and the chat ends seven days after that one. A chat that a
/// hook ends once more after that starts its seven days anew as well.
#[test]
fn the_seven_days_start_again_once_the_transcripts_folder_is_back() {
    let setup = Setup::new();
    ended_without_a_transcript(&setup);
    first_found_unread(&setup, time::Duration::days(30));

    move_transcripts(&setup, false);
    assert_eq!(look(&setup), "waiting");
    assert_eq!(kept_unread(&setup), None);
    move_transcripts(&setup, true);

    assert_eq!(look(&setup), "waiting", "the folder is back");
    let (since, ended) = kept_unread(&setup).expect("a first look");
    assert!((time::OffsetDateTime::now_utc() - since).whole_seconds() < 60);
    assert_eq!(ended, None);
    first_found_unread(&setup, time::Duration::days(7));
    assert_eq!(look(&setup), "ended_unread");

    // A hook ends the chat once more, still without a transcript: the look
    // that ended its wait does not count again.
    setup.hook("session-end", &setup.payload("SessionEnd"));
    assert_eq!(look(&setup), "waiting", "ended once more");
    let (since, ended) = kept_unread(&setup).expect("a first look");
    assert!((time::OffsetDateTime::now_utc() - since).whole_seconds() < 60);
    assert_eq!(ended, None);
}

/// The pass of Scribe's own worker is the same code: a worker that meets
/// such a chat ends its wait and no longer counts it among the waiting,
/// and goes on to the chat behind it.
#[test]
fn a_worker_ends_the_wait_of_such_a_chat_and_no_longer_counts_it() {
    let setup = Setup::new();
    let gone = gone_chats(&setup, 1);
    let mut ended = setup.payload("SessionEnd");
    ended["session_id"] = json!(gone[0]);
    ended["transcript_path"] = json!(setup.transcript(&gone[0]));
    setup.hook("session-end", &ended);
    let since = "'2026-01-01T00:00:00Z'";
    support::set_switch(&setup.fx.root(), &gone[0], "since", since);
    first_found_unread_in(&setup, &gone[0], time::Duration::days(7));
    if !work_ready(&setup) {
        return;
    }
    set_summaries(&setup, &["on"]);
    provider(&setup, &printed(&work_answer()));

    let report = work(&setup);

    assert_eq!(
        (&report["written"], &report["waiting"], &report["code"]),
        (&json!(1), &json!(0), &Value::Null),
        "{report}"
    );
    let switch = setup.switch_of(&gone[0]);
    assert_eq!(
        (&switch["on"], &switch["due"], &switch["final"]),
        (&json!(true), &json!(false), &json!(false)),
        "{switch}"
    );
    let shown = status(&setup);
    assert_eq!(
        (&shown["ended_unread"], &shown["waiting"], &shown["problem"]),
        (&json!(1), &json!(0), &Value::Null),
        "{shown}"
    );
}

/// Nothing recorded changes when a chat stops waiting: its record is not
/// marked complete, and its summary and saved messages stay. A later
/// prompt makes it due as any other chat, and the pass then summarises
/// from where the record stands. That pass read the chat, so nothing says
/// any longer that it ended unread.
#[test]
fn a_chat_that_stopped_waiting_keeps_what_was_saved_and_a_later_prompt_makes_it_due() {
    let setup = Setup::new();
    setup.config("[catalog]\nevery_turns = 1\nevery_minutes = 600\n");
    setup.scribe("/scribe on");
    on_since_long_ago(&setup);
    assert_eq!(setup.pass()["passes"][0]["result"], "written");
    let said = std::fs::read(setup.transcript(ON)).unwrap();
    std::fs::remove_file(setup.transcript(ON)).unwrap();
    setup.hook("session-end", &setup.payload("SessionEnd"));
    let saved = |setup: &Setup| {
        let tables = ["messages", "segments", "message_coverage", "session_terms"];
        (
            setup.record_text(),
            tables.map(|table| rows_of(setup, table)),
        )
    };
    let before = saved(&setup);
    let record = setup.record(ON).unwrap();
    assert_eq!(record["status"], "open", "{record}");

    assert_eq!(look(&setup), "waiting");
    first_found_unread(&setup, time::Duration::days(7));
    assert_eq!(look(&setup), "ended_unread");

    assert_eq!(saved(&setup), before);
    assert_eq!(status(&setup)["ended_unread"], 1);

    // The chat is used again.
    put_back(&setup, &said);
    setup.append(ON, &[line("user", "u-2", "One more turn, much later.")]);
    setup.hook("stop", &setup.payload("Stop"));
    assert_eq!(setup.control()["due"], true);
    assert_eq!(status(&setup)["ended_unread"], 0, "it is due again");
    let calls = setup.prompts().len();

    let report = setup.pass();

    assert_eq!(report["passes"][0]["result"], "written", "{report}");
    let prompts = setup.prompts();
    assert_eq!(prompts.len(), calls + 1);
    let sent = prompts.last().unwrap().to_string();
    assert!(sent.contains("One more turn, much later."), "{sent}");
    let after = setup.record(ON).unwrap();
    assert_eq!(
        (after["passes"].as_u64(), &after["status"]),
        (
            record["passes"].as_u64().map(|passes| passes + 1),
            &json!("open")
        ),
        "{after}"
    );
    assert_eq!(kept_unread(&setup), None);
    assert_eq!(status(&setup)["ended_unread"], 0);
}

/// Status says it for seven days and then no longer, and only of a chat
/// that is still as the end left it: not of one that was switched off or
/// forgotten since. Status and the brief write nothing while they read it.
#[test]
fn status_names_a_chat_that_stopped_waiting_for_seven_days_and_writes_nothing() {
    let ended_at = |setup: &Setup, ago: time::Duration| {
        support::sql(
            &setup.fx.root(),
            &format!(
                "UPDATE session_unread SET ended = '{}' WHERE session = '{ON}'",
                stamp_ago(ago)
            ),
        );
    };
    let stopped = || {
        let setup = Setup::new();
        ended_without_a_transcript(&setup);
        first_found_unread(&setup, time::Duration::days(7));
        assert_eq!(look(&setup), "ended_unread");
        setup
    };
    let week = time::Duration::days(7);

    let setup = stopped();
    ended_at(&setup, week - time::Duration::minutes(1));
    let store = std::fs::read(setup.fx.root().join("scribe.db")).unwrap();
    assert_eq!(status(&setup)["ended_unread"], 1);
    assert!(ended_line(&setup).is_some());
    assert!(!brief(&setup).contains("ended"));
    assert_eq!(
        std::fs::read(setup.fx.root().join("scribe.db")).unwrap(),
        store,
        "a read wrote to the store"
    );
    ended_at(&setup, week + time::Duration::minutes(1));
    assert_eq!(status(&setup)["ended_unread"], 0);
    assert_eq!(ended_line(&setup), None);

    let off = stopped();
    off.scribe("/scribe off");
    assert_eq!(status(&off)["ended_unread"], 0, "switched off since");

    let forgotten = stopped();
    let out = type_settlement(&forgotten, &format!("#scribe forget {ON}"));
    assert!(
        text(&out.stdout).contains("forgot"),
        "{}",
        text(&out.stdout)
    );
    assert_eq!(kept_unread(&forgotten), None, "forgetting keeps no row");
    assert_eq!(status(&forgotten)["ended_unread"], 0);
}

/// A store from before the step, version 36, holds no such time: status
/// reads it as no chat ended this way and leaves the store as it is. The
/// first pass that makes a chat wait upgrades it and keeps the time.
#[test]
fn a_store_from_before_the_step_reads_as_none_and_the_first_write_upgrades_it() {
    let setup = Setup::new();
    ended_without_a_transcript(&setup);
    support::sql(
        &setup.fx.root(),
        "DROP TABLE session_unread; PRAGMA user_version = 36;",
    );
    let version = || -> i64 {
        rusqlite::Connection::open_with_flags(
            setup.fx.root().join("scribe.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap()
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap()
    };

    assert_eq!(status(&setup)["ended_unread"], 0);
    assert_eq!(ended_line(&setup), None);
    assert_eq!(version(), 36, "a read upgraded the store");

    assert_eq!(look(&setup), "waiting");

    assert_eq!(version(), 37);
    assert!(kept_unread(&setup).is_some());
}

/// An end counts only from after the switch was last turned on, as a look
/// does: a chat turned off and on again is no longer at rest and no longer
/// counted, so what it says is caught up without its session-end hook.
#[test]
fn a_chat_switched_on_again_after_it_stopped_waiting_is_caught_up_and_not_counted() {
    let setup = Setup::new();
    let said = ended_without_a_transcript(&setup);
    first_found_unread(&setup, time::Duration::days(7));
    assert_eq!(look(&setup), "ended_unread");
    // The end lies an hour back, so that it is plainly before the switch
    // is turned on again.
    support::sql(
        &setup.fx.root(),
        &format!(
            "UPDATE session_unread SET ended = '{}' WHERE session = '{ON}'",
            stamp_ago(time::Duration::hours(1))
        ),
    );
    assert_eq!(status(&setup)["ended_unread"], 1);

    setup.scribe("/scribe off");
    setup.scribe("/scribe on");
    // Turning a chat on marks it due, and every pass that settles a due
    // chat drops the kept end. The rule is held for a switch that is on
    // again and not due, which no command writes today.
    support::set_switch(&setup.fx.root(), ON, "due", "0");

    assert_eq!(status(&setup)["ended_unread"], 0, "turned on again since");
    let switch = setup.control();
    assert_eq!(
        (&switch["on"], &switch["due"], &switch["final"]),
        (&json!(true), &json!(false), &json!(false)),
        "{switch}"
    );
    // It says something, too little to be due, and closes without a hook.
    put_back(&setup, &said);
    setup.expire_retry();
    let report = setup.pass();
    assert_eq!(report["passes"][0]["session"], ON, "{report}");
    assert_eq!(report["passes"][0]["result"], "written", "{report}");
    assert_eq!(kept_unread(&setup), None);
}
