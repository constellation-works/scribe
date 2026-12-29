/// The chat's stored messages, as (id, text), oldest first.
fn stored(setup: &Setup) -> Vec<(String, String)> {
    let conn = rusqlite::Connection::open(setup.fx.root().join("scribe.db")).unwrap();
    let mut read = conn
        .prepare(
            "SELECT message, text FROM messages
             WHERE session = ?1 AND role = 'user' AND group_only = 0 ORDER BY id",
        )
        .unwrap();
    read.query_map([ON], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn stored_ids(setup: &Setup) -> Vec<String> {
    stored(setup).into_iter().map(|(id, _)| id).collect()
}

/// How many rows the chat's saved place and its seen ids have.
fn place_rows(setup: &Setup) -> (i64, i64) {
    let conn = rusqlite::Connection::open(setup.fx.root().join("scribe.db")).unwrap();
    let count = |table: &str| {
        conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .unwrap()
    };
    (count("message_places"), count("message_seen"))
}

fn stop_hook(setup: &Setup) {
    setup.hook("stop", &setup.payload("Stop"));
}

fn prompt_hook(setup: &Setup, prompt: &str) {
    let mut payload = setup.payload("UserPromptSubmit");
    payload["prompt"] = json!(prompt);
    setup.hook("user-prompt-submit", &payload);
}

#[test]
fn a_typed_message_is_saved_by_the_next_hook_without_a_summary() {
    let setup = Setup::new();
    // Not recorded: nothing is read or kept.
    stop_hook(&setup);
    assert!(!setup.fx.root().join("scribe.db").exists());

    setup.scribe("/scribe on");
    stop_hook(&setup);
    assert_eq!(stored_ids(&setup), ["u-1"]);

    // The transcript already holds the prompt, or only the turn's end does.
    setup.append(ON, &[line("user", "u-2", "Keep the queue short.")]);
    prompt_hook(&setup, "Keep the queue short.");
    assert_eq!(stored_ids(&setup), ["u-1", "u-2"]);
    prompt_hook(&setup, "And the notes.");
    setup.append(ON, &[line("user", "u-3", "And the notes.")]);
    stop_hook(&setup);
    assert_eq!(stored_ids(&setup), ["u-1", "u-2", "u-3"]);
    assert!(setup.record(ON).is_none(), "no summary was written");

    // One line for each hook that saved, by a name of its own: the health
    // check takes `session:<id>` for a summary that became due.
    let saves: Vec<_> = audit_log(&setup)
        .into_iter()
        .filter(|line| line["target"] == format!("messages:{ON}"))
        .collect();
    assert_eq!(saves.len(), 3, "{saves:?}");
    assert!(saves.iter().all(|line| line["status"] == "success"));

    // Off: nothing is saved and the place stays. On again reads on from it.
    setup.scribe("/scribe off");
    let place = place_rows(&setup);
    setup.append(ON, &[line("user", "u-4", "While it is off.")]);
    stop_hook(&setup);
    assert_eq!(stored_ids(&setup).len(), 3);
    assert_eq!(place_rows(&setup), place);
}

/// `Stop`'s path check accepts a transcript reached through a symlinked
/// project directory inside the transcripts root, but the typed save's
/// checked read refuses it: Stop skips cite filling and the marker hand-off
/// and must say so, with the one `provenance_failed` line the save already
/// wrote.
#[cfg(unix)]
#[test]
fn stop_tells_the_user_when_the_typed_save_refuses_a_linked_transcript() {
    let setup = Setup::new();
    setup.scribe("/scribe on");
    setup.append(ON, &[line("user", "u-2", "Use tabs here #scribe")]);
    let sha = scribe_core::capture::prompt_sha256("Use tabs here #scribe");
    let entry = support::entry_text(1, "Use tabs here")
        .replace("session: s-1", &format!("session: {ON}"))
        .replace(&"0".repeat(64), &sha);
    support::seed_records(&setup.fx.root(), &[&entry]);
    let linked_project = setup.project.parent().unwrap().join("-work-scribe-link");
    std::os::unix::fs::symlink(&setup.project, &linked_project).unwrap();
    let mut payload = setup.payload("Stop");
    payload["transcript_path"] = json!(linked_project.join(format!("{ON}.jsonl")));
    let before = audit_log(&setup).len();

    let out = setup.hook("stop", &payload);
    assert!(out.status.success(), "{out:?}");
    let shown = support::text(&out.stdout);
    assert!(
        shown.contains("scribe: could not check for #scribe markers — "),
        "{shown}"
    );
    assert!(shown.contains("not a regular file"), "{shown}");
    assert!(!shown.contains("entry add"), "{shown}");
    assert_eq!(
        setup.entry_json("preferences-1")["cite"]["message"],
        Value::Null
    );
    let lines = audit_log(&setup);
    let refusals: Vec<_> = lines[before..]
        .iter()
        .filter(|line| line["error_code"] == "provenance_failed")
        .collect();
    assert_eq!(refusals.len(), 1, "{lines:?}");
    assert_eq!(refusals[0]["target"], json!(format!("messages:{ON}")));
    assert!(
        !refusals[0].to_string().contains("Use tabs here"),
        "{refusals:?}"
    );
}

/// A chat closed before its turn ended meets no `Stop`, and a `/scribe` line
/// ends the prompt hook before a prompt's save: both save all the same.
#[test]
fn the_end_of_a_chat_and_a_scribe_line_save_what_was_typed() {
    let setup = Setup::new();
    let end_hook = || setup.hook("session-end", &setup.payload("SessionEnd"));
    // Not recorded: the end of the chat keeps nothing.
    end_hook();
    assert!(!setup.fx.root().join("scribe.db").exists());

    setup.scribe("/scribe on");
    stop_hook(&setup);
    setup.append(ON, &[line("user", "u-2", "Typed, then the chat closed.")]);
    let out = end_hook();
    assert!(out.stdout.is_empty(), "{}", support::text(&out.stdout));
    assert_eq!(stored_ids(&setup), ["u-1", "u-2"]);
    let saves: Vec<_> = audit_log(&setup)
        .into_iter()
        .filter(|line| line["command"] == "hook session-end")
        .map(|line| (line["target"].clone(), line["status"].clone()))
        .collect();
    assert_eq!(
        saves,
        [
            (json!(format!("session:{ON}")), json!("success")),
            (json!(format!("messages:{ON}")), json!("success")),
        ]
    );

    setup.append(ON, &[line("user", "u-3", "Typed before a status.")]);
    setup.scribe("/scribe status");
    assert_eq!(stored_ids(&setup), ["u-1", "u-2", "u-3"]);
    setup.append(ON, &[line("user", "u-4", "Typed before a group line.")]);
    setup.scribe("/scribe group levels");
    assert_eq!(stored_ids(&setup), ["u-1", "u-2", "u-3", "u-4"]);

    // A line that switches the chat off saves nothing, nor does anything after.
    setup.append(ON, &[line("user", "u-5", "Typed before the switch off.")]);
    setup.scribe("/scribe off");
    end_hook();
    assert_eq!(stored_ids(&setup), ["u-1", "u-2", "u-3", "u-4"]);
}

/// A hook reads up to its limit, keeps that place, and the next hook goes on
/// from it: a prompt stops at 32 MB, the end of a turn or a chat reads on.
#[test]
fn a_hook_that_stops_at_its_limit_leaves_the_rest_to_the_next() {
    let filler = |count: usize| line("assistant", &format!("f-{count}"), &"x".repeat(1 << 20));
    // The next prompt reads no further than 32 MB either, so it reaches the
    // rest only by going on from the saved place.
    for (event, payload_event) in [
        ("user-prompt-submit", "UserPromptSubmit"),
        ("stop", "Stop"),
        ("session-end", "SessionEnd"),
    ] {
        let setup = Setup::new();
        let mut lines = vec![line("user", "u-1", "Before the limit.")];
        lines.extend((0..33).map(filler));
        lines.push(line("user", "u-2", "Past the limit."));
        setup.write(ON, &lines);
        setup.scribe("/scribe on");
        assert_eq!(stored_ids(&setup), ["u-1"], "a prompt stops at its limit");
        let place = || -> u64 {
            let conn = rusqlite::Connection::open(setup.fx.root().join("scribe.db")).unwrap();
            conn.query_row("SELECT offset FROM message_places", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap()
            .try_into()
            .unwrap()
        };
        let size = std::fs::metadata(setup.transcript(ON)).unwrap().len();
        assert!(place() <= 32 << 20, "{}", place());
        assert!(place() > 30 << 20, "{}", place());

        let mut payload = setup.payload(payload_event);
        payload["prompt"] = json!("Go on.");
        setup.hook(event, &payload);
        assert_eq!(stored_ids(&setup), ["u-1", "u-2"], "{event}");
        assert_eq!(place(), size, "{event}");
    }
}

/// Records Claude Code and other agents write around a user's own words.
fn awkward() -> Vec<Value> {
    let mut claim = line("user", "claim", "said by a script first");
    claim["entrypoint"] = json!("sdk-cli");
    let mut agent = line("user", "agent", "an agent's turn");
    agent["source"] = json!("agent");
    let mut foreign = line("user", "copied", "from another chat");
    foreign["sessionId"] = json!(NEVER);
    vec![
        line("user", "u-1", "The first request."),
        claim,
        agent,
        line("assistant", "a-1", "Noted."),
        line("user", "code", "Run this:\n```\nrm notes\n```\nthen stop."),
        foreign,
        // Written again on resume, now without the sign of who sent it.
        line("user", "agent", "an agent's turn"),
        line("user", "claim", "said by a script first"),
        replayed("user", "u-1", "The first request."),
        line("user", "money", "My salary is 100 a month."),
        line("user", "u-2", "The last request."),
    ]
}

#[test]
fn any_split_into_hooks_saves_what_one_read_saves() {
    let lines = awkward();
    let whole = Setup::new();
    whole.write(ON, &lines);
    whole.scribe("/scribe on");
    stop_hook(&whole);
    let expected = stored(&whole);
    let ids: Vec<_> = expected.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, ["u-1", "code", "u-2"], "{expected:?}");
    assert_eq!(expected[1].1, "Run this:\nthen stop.");

    for split in 1..lines.len() {
        let setup = Setup::new();
        setup.write(ON, &lines[..split]);
        setup.scribe("/scribe on");
        stop_hook(&setup);
        setup.append(ON, &lines[split..]);
        stop_hook(&setup);
        assert_eq!(stored(&setup), expected, "split after {split}");
    }
    let setup = Setup::new();
    setup.write(ON, &[]);
    setup.scribe("/scribe on");
    for line in &lines {
        setup.append(ON, std::slice::from_ref(line));
        stop_hook(&setup);
    }
    assert_eq!(stored(&setup), expected, "one hook for each record");
}

/// A hook is stricter than a summary about whose words they are, and never
/// keeps what a summary would not.
#[test]
fn a_summary_keeps_every_message_a_hook_saved_and_the_same_words() {
    let hooks = Setup::new();
    hooks.write(ON, &awkward());
    hooks.scribe("/scribe on");
    stop_hook(&hooks);
    let saved = stored(&hooks);

    let summary = Setup::new();
    summary.write(ON, &awkward());
    summary.scribe("/scribe on");
    let mut body = answer();
    body["terms"] = json!([]);
    summary.answer(&body);
    summary.pass_session(ON);
    let kept = stored(&summary);
    for message in &saved {
        assert!(kept.contains(message), "{message:?} is not in {kept:?}");
    }
    let only: Vec<_> = kept
        .iter()
        .filter(|message| !saved.contains(message))
        .map(|(id, _)| id.as_str())
        .collect();
    assert_eq!(only, ["claim", "copied"], "{kept:?}");
}

#[test]
fn a_hook_save_during_a_summary_changes_neither() {
    let setup = Setup::new();
    // Longer than one summary request may be: the request is cut, the
    // stored message is not.
    let long = "Keep every word of this. ".repeat(1_000).trim().to_owned();
    setup.write(ON, &[line("user", "u-1", &long)]);
    setup.scribe("/scribe on");
    stop_hook(&setup);
    assert_eq!(stored(&setup), [(String::from("u-1"), long.clone())]);

    let path = setup.transcript(ON);
    let mut late = std::fs::read_to_string(&path).unwrap();
    late.push_str(&format!("{}\n", line("user", "u-2", "Typed meanwhile.")));
    let mut hook = setup.fx.cmd(&["hook", "stop"]);
    let payload = setup.payload("Stop").to_string();
    let mut body = answer();
    body["terms"] = json!([]);
    setup.answer(&body);
    setup.before_answer.replace(Some(Box::new(move || {
        use std::io::Write;
        std::fs::write(&path, late).unwrap();
        make_private(&path);
        let mut child = hook
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        input.write_all(payload.as_bytes()).unwrap();
        drop(input);
        assert!(child.wait().unwrap().success());
    })));
    setup.pass_session(ON);
    // The first window was accepted, not refused and asked again, and the
    // same run went on to the new message.
    assert_eq!(setup.prompts().len(), 2);
    let record = setup.record(ON).unwrap();
    assert_eq!(record["scribed_through"], "u-2");
    assert_eq!(record["passes"], 2);
    let both = [
        (String::from("u-1"), long),
        (String::from("u-2"), String::from("Typed meanwhile.")),
    ];
    assert_eq!(stored(&setup), both);
}

#[test]
fn a_new_reader_starts_again_and_brings_back_nothing_forgotten() {
    let setup = Setup::new();
    setup.write(
        ON,
        &[
            line("user", "u-1", "Kept."),
            line("user", "u-2", "Missed by an earlier version."),
            line("user", "u-3", "Forgotten."),
        ],
    );
    setup.scribe("/scribe on");
    stop_hook(&setup);
    let root = setup.fx.root();
    support::sql(
        &root,
        &format!(
            "DELETE FROM messages WHERE message IN ('u-2', 'u-3');
             INSERT INTO forgotten_messages (session, message) VALUES ('{ON}', 'u-3');"
        ),
    );
    stop_hook(&setup);
    assert_eq!(stored_ids(&setup), ["u-1"], "the same reader has read them");
    support::sql(&root, "UPDATE message_places SET reader = 99");
    stop_hook(&setup);
    assert_eq!(stored_ids(&setup), ["u-1", "u-2"]);

    // A replaced file is read from its start too.
    setup.write(
        ON,
        &[
            line(
                "user",
                "u-0",
                "A new beginning, longer than the one before it.",
            ),
            line("user", "u-4", "The end."),
        ],
    );
    stop_hook(&setup);
    assert_eq!(stored_ids(&setup), ["u-1", "u-2", "u-0", "u-4"]);

    let (places, seen) = place_rows(&setup);
    assert!(places == 1 && seen > 0);
    setup.pass_session(ON);
    type_settlement(&setup, "#scribe forget s-1");
    assert_eq!(place_rows(&setup), (0, 0));
    stop_hook(&setup);
    assert_eq!(place_rows(&setup), (0, 0));
    assert!(stored_ids(&setup).is_empty());
}

#[test]
fn a_store_from_before_saved_places_is_upgraded_by_the_first_save() {
    let setup = Setup::new();
    setup.scribe("/scribe on");
    stop_hook(&setup);
    support::sql(
        &setup.fx.root(),
        "DROP TABLE message_places; DROP TABLE message_seen; PRAGMA user_version = 31;",
    );
    let before = stored(&setup);
    setup.append(ON, &[line("user", "u-2", "After the upgrade.")]);
    stop_hook(&setup);
    let after = stored(&setup);
    assert_eq!(after[..1], before);
    assert_eq!(after[1].1, "After the upgrade.");
    assert_eq!(place_rows(&setup).0, 1);
}

/// Make the chat's transcript look `hours` old.
fn age(setup: &Setup, session: &str, hours: u64) {
    age_minutes(setup, session, hours * 60);
}

fn age_minutes(setup: &Setup, session: &str, minutes: u64) {
    let file = std::fs::File::options()
        .append(true)
        .open(setup.transcript(session))
        .unwrap();
    file.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(minutes * 60))
        .unwrap();
}

fn catch_up(setup: &Setup) -> Value {
    let out = setup.run(&["session", "catch-up", "--json"], b"");
    assert!(out.status.success(), "{}", support::text(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn catch_up_finishes_a_chat_that_gets_no_more_hooks() {
    let whole = Setup::new();
    whole.write(ON, &awkward());
    whole.scribe("/scribe on");
    stop_hook(&whole);
    let expected = stored(&whole);

    // The chat was summarised by a version that skipped a message, ended, and
    // its last turns met no hook.
    let setup = Setup::new();
    setup.write(ON, &awkward()[..5]);
    setup.scribe("/scribe on");
    setup.answer(&answer());
    setup.pass_session(ON);
    let root = setup.fx.root();
    support::sql(
        &root,
        "DELETE FROM messages WHERE message IN ('claim', 'code');
         DELETE FROM message_places;
         DELETE FROM message_seen;",
    );
    setup.append(ON, &awkward()[5..]);
    assert_eq!(status(&setup)["unfinished"], 0, "still in use");
    // A chat is in use for an hour after its last write.
    age_minutes(&setup, ON, 59);
    assert_eq!(status(&setup)["unfinished"], 0, "written within the hour");
    age_minutes(&setup, ON, 61);
    assert_eq!(status(&setup)["unfinished"], 1, "not written for an hour");
    age(&setup, ON, 2);
    let before = support::snapshot(&root);
    let shown = status(&setup);
    assert!(support::snapshot(&root) == before, "status wrote");
    assert_eq!(shown["unfinished"], 1);
    assert_eq!(shown["problem"], Value::Null);
    assert!(
        shown["next"]
            .to_string()
            .contains("scribe session catch-up"),
        "{shown}"
    );

    let done = catch_up(&setup);
    assert_eq!(
        done,
        json!({"chats": 1, "saved": [{"session": ON, "messages": 2}], "no_transcript": 0,
               "failed": []})
    );
    let mut found = stored(&setup);
    found.sort();
    let mut sorted = expected;
    sorted.sort();
    assert_eq!(found, sorted);
    let lines: Vec<_> = audit_log(&setup)
        .into_iter()
        .filter(|line| line["command"] == "session catch-up")
        .map(|line| line["target"].clone())
        .collect();
    assert_eq!(lines, [json!(format!("messages:{ON}"))]);
    assert_eq!(status(&setup)["unfinished"], 0);
    assert_eq!(catch_up(&setup)["saved"], json!([]));

    // Off is off, also for the count.
    setup.append(ON, &[line("user", "u-9", "While it is off.")]);
    setup.scribe("/scribe off");
    age(&setup, ON, 2);
    assert_eq!(status(&setup)["unfinished"], 0);
    assert_eq!(catch_up(&setup)["chats"], 0);
}

/// `status` takes a changed file time alone as read, and `catch-up` reads the
/// chat again. A replaced or shortened transcript is still checked to its end,
/// over more than one of `status`'s reads.
#[test]
fn status_takes_a_changed_file_time_alone_as_read() {
    let filler = |uuid: &str| line("assistant", uuid, &"x".repeat(100 * 1024));
    let mut agent = line("user", "agent", "an agent's turn");
    agent["source"] = json!("agent");
    let setup = Setup::new();
    setup.write(
        ON,
        &[
            line("user", "u-1", "The first request."),
            agent,
            filler("a-1"),
            filler("a-2"),
            filler("a-3"),
            // Written again, without the sign of who sent it.
            line("user", "agent", "an agent's turn"),
            line("user", "u-2", "The last request."),
            line("assistant", "a-4", &"Noted. ".repeat(100)),
        ],
    );
    setup.scribe("/scribe on");
    stop_hook(&setup);
    assert_eq!(stored_ids(&setup), ["u-1", "u-2"]);
    age(&setup, ON, 2);
    assert_eq!(status(&setup)["unfinished"], 0);

    // Edited in place to the same size, away from the file's start and end:
    // only a read of the whole file finds it.
    let path = setup.transcript(ON);
    let text = std::fs::read_to_string(&path).unwrap();
    let edited = text.replace("\"u-2\"", "\"u-3\"");
    assert!(edited != text && edited.len() == text.len());
    std::fs::write(&path, &edited).unwrap();
    age(&setup, ON, 2);
    assert_eq!(status(&setup)["unfinished"], 0);

    // The same file, cut short of the saved place.
    let kept = edited.trim_end().rfind('\n').unwrap() + 1;
    std::fs::write(&path, &edited[..kept]).unwrap();
    age(&setup, ON, 2);
    assert_eq!(status(&setup)["unfinished"], 1);

    // Another file at the same path, with the same size and samples.
    // A copy keeps the permissions the transcript check asks for.
    let other = path.with_extension("new");
    std::fs::copy(&path, &other).unwrap();
    std::fs::write(&other, &edited).unwrap();
    std::fs::rename(&other, &path).unwrap();
    age(&setup, ON, 2);
    assert_eq!(status(&setup)["unfinished"], 1);

    // Edited in place again: `catch-up` finds what `status` left to it.
    std::fs::write(&path, &text).unwrap();
    assert_eq!(catch_up(&setup)["saved"], json!([]));
    std::fs::write(&path, &edited).unwrap();
    age(&setup, ON, 2);
    assert_eq!(status(&setup)["unfinished"], 0);
    assert_eq!(
        catch_up(&setup)["saved"],
        json!([{"session": ON, "messages": 1}])
    );
    assert_eq!(stored_ids(&setup), ["u-1", "u-2", "u-3"]);
}

#[test]
fn catch_up_leaves_forgotten_and_stored_messages_alone() {
    let setup = Setup::new();
    setup.write(ON, &[]);
    setup.scribe("/scribe on");
    setup.write(
        ON,
        &[
            line("user", "u-1", "Kept."),
            line("user", "u-2", "Forgotten."),
        ],
    );
    support::sql(
        &setup.fx.root(),
        &format!("INSERT INTO forgotten_messages (session, message) VALUES ('{ON}', 'u-2');"),
    );
    catch_up(&setup);
    let first = stored(&setup);
    assert_eq!(first, [(String::from("u-1"), String::from("Kept."))]);
    support::sql(
        &setup.fx.root(),
        "UPDATE messages SET text = 'As stored.'; DELETE FROM message_places;",
    );
    age(&setup, ON, 2);
    assert_eq!(status(&setup)["unfinished"], 1, "never read");
    assert_eq!(catch_up(&setup)["saved"], json!([]));
    assert_eq!(status(&setup)["unfinished"], 0);
    assert_eq!(stored(&setup)[0].1, "As stored.");
    assert_eq!(stored(&setup).len(), 1);
}

/// One chat that cannot be read is named with its code; the others are read.
#[cfg(unix)]
#[test]
fn catch_up_reports_the_chat_it_cannot_read_and_reads_the_others() {
    use std::os::unix::fs::PermissionsExt;

    let other = "0b0b0b0b-0000-4000-8000-000000000001";
    let gone = "0c0c0c0c-0000-4000-8000-000000000001";
    let setup = Setup::new();
    setup.write(ON, &[]);
    setup.scribe("/scribe on");
    setup.append(ON, &[line("user", "u-1", "In the unreadable chat.")]);
    copied(&setup, other, "sw_due = 0");
    copied(&setup, gone, "sw_due = 0");
    let mut turn = line("user", "o-1", "In the other chat.");
    turn["sessionId"] = json!(other);
    setup.write(other, &[turn]);
    let path = setup.transcript(ON);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    let out = setup.run_any(&["session", "catch-up", "--json"], b"");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();

    assert_eq!(out.status.code(), Some(1));
    let done: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(done["chats"], 1);
    assert_eq!(done["saved"], json!([{"session": other, "messages": 1}]));
    assert_eq!(done["no_transcript"], 1);
    assert_eq!(
        done["failed"],
        json!([{"session": ON, "error_code": "io_error"}])
    );
    let error = support::text(&out.stderr);
    assert!(error.contains("session_catch_up_failed"), "{error}");
    assert!(stored(&setup).is_empty());
}

/// With summaries on, the worker does what `scribe session catch-up` does:
/// it saves the typed messages of a chat that gets no more hooks, to the
/// end of its transcript in one go (§1). It does so once an hour, so of the
/// timer's twelve workers an hour eleven leave the transcripts alone (§2).
/// It needs no provider for it: this worker makes no call.
#[test]
fn the_worker_finishes_unsaved_typed_messages_once_an_hour() {
    let whole = Setup::new();
    whole.write(ON, &awkward());
    whole.scribe("/scribe on");
    stop_hook(&whole);
    let expected = stored(&whole);

    let setup = Setup::new();
    setup.write(ON, &awkward()[..5]);
    setup.scribe("/scribe on");
    stop_hook(&setup);
    set_summaries(&setup, &["on"]);
    // The chat's last turns met no hook.
    setup.append(ON, &awkward()[5..]);
    let missing = expected.len() - stored(&setup).len();
    assert!(missing > 0, "{expected:?}");
    let caught_up = |messages: usize| json!({"chats": 1, "messages": messages, "failed": 0});
    let looked = |sqlite_time: &str| {
        support::sql(
            &setup.fx.root(),
            &format!(
                "UPDATE summary_looks
                 SET looked = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '{sqlite_time}')"
            ),
        );
    };
    let late = |id: &str| setup.append(ON, &[line("user", id, "One more thing about the levels.")]);

    let first = work(&setup);

    assert_eq!(first["caught_up"], caught_up(missing), "{first}");
    assert_eq!(first["calls"], 0, "{first}");
    assert_eq!(stored(&setup), expected);
    // It is that command, audited as it.
    let lines: Vec<_> = audit_log(&setup)
        .into_iter()
        .filter(|line| line["command"] == "session catch-up")
        .map(|line| line["target"].clone())
        .collect();
    assert_eq!(lines, [json!(format!("messages:{ON}"))]);

    // Within the hour a worker reads no transcript on.
    late("u-late-1");
    let within = work(&setup);
    assert_eq!(within["caught_up"], Value::Null, "{within}");
    assert_eq!(stored(&setup), expected);
    looked("-59 minutes");
    assert_eq!(work(&setup)["caught_up"], Value::Null);
    assert_eq!(stored(&setup), expected);

    // After it the next worker does, once.
    looked("-61 minutes");
    let next = work(&setup);
    assert_eq!(next["caught_up"], caught_up(1), "{next}");
    assert_eq!(stored_ids(&setup).last().unwrap(), "u-late-1");
    assert_eq!(work(&setup)["caught_up"], Value::Null);

    // A time ahead of the clock, as after the clock was set back, holds
    // nothing back.
    late("u-late-2");
    looked("+2 hours");
    assert_eq!(work(&setup)["caught_up"], caught_up(1));
    assert_eq!(stored_ids(&setup).last().unwrap(), "u-late-2");

    // With summaries off a worker reads nothing.
    set_summaries(&setup, &["off"]);
    late("u-late-3");
    looked("-2 hours");
    assert_eq!(work(&setup)["caught_up"], Value::Null);
    assert_eq!(stored_ids(&setup).last().unwrap(), "u-late-2");
}

/// A hook save (`hook user-prompt-submit`, `hook stop`) and
/// `scribe session catch-up` each mask a value named in `[redact] env` before
/// storing it, and each saves nothing and records `redact_env_unset` when that
/// name is unset.
#[test]
fn a_hook_save_and_catch_up_mask_configured_redact_env_and_stop_when_unset() {
    const NAME: &str = "SCRIBE_TEST_REDACT_VALUE";
    const SECRET: &str = "invented-configured-secret-42819";

    // Hook saves: unset stops without storing or advancing the place; set
    // masks the value before it is stored.
    let hooks = Setup::new();
    hooks.write(ON, &[]);
    hooks.scribe("/scribe on");
    hooks.config(&format!("[redact]\nenv = [\"{NAME}\"]\n"));
    hooks.append(
        ON,
        &[line("user", "u-1", &format!("Keep token {SECRET} safe."))],
    );
    let before = audit_log(&hooks).len();
    let mut prompt_payload = hooks.payload("UserPromptSubmit");
    prompt_payload["prompt"] = json!("Keep going.");
    let prompt_unset = hooks.hook("user-prompt-submit", &prompt_payload);
    let stop_unset = hooks.hook("stop", &hooks.payload("Stop"));
    assert!(stored(&hooks).is_empty(), "nothing stored while unset");
    assert_eq!(place_rows(&hooks), (0, 0), "place not saved while unset");
    let failures: Vec<_> = audit_log(&hooks)[before..]
        .iter()
        .filter(|entry| entry["target"] == format!("messages:{ON}"))
        .map(|entry| {
            (
                entry["command"].clone(),
                entry["status"].clone(),
                entry["error_code"].clone(),
            )
        })
        .collect();
    assert_eq!(
        failures,
        [
            (
                json!("hook user-prompt-submit"),
                json!("failure"),
                json!("redact_env_unset"),
            ),
            (
                json!("hook stop"),
                json!("failure"),
                json!("redact_env_unset"),
            ),
        ]
    );
    let prompt_set = hooks.hook_with_env("user-prompt-submit", &prompt_payload, NAME, SECRET);
    assert!(prompt_set.status.success(), "{}", text(&prompt_set.stderr));
    hooks.append(
        ON,
        &[line("user", "u-2", &format!("Second copy {SECRET} here."))],
    );
    let stop_set = hooks.hook_with_env("stop", &hooks.payload("Stop"), NAME, SECRET);
    assert!(stop_set.status.success(), "{}", text(&stop_set.stderr));
    assert_eq!(
        stored(&hooks),
        [
            (
                String::from("u-1"),
                format!("Keep token [redacted:{NAME}] safe."),
            ),
            (
                String::from("u-2"),
                format!("Second copy [redacted:{NAME}] here."),
            ),
        ]
    );
    for out in [&prompt_unset, &stop_unset, &prompt_set, &stop_set] {
        assert!(!text(&out.stdout).contains(SECRET));
        assert!(!text(&out.stderr).contains(SECRET));
    }
    assert!(!kept(&hooks).contains(SECRET));

    // `scribe session catch-up`: unset exits 1 with `redact_env_unset` and
    // saves nothing; set succeeds and stores the masked value.
    let caught = Setup::new();
    caught.write(ON, &[]);
    caught.scribe("/scribe on");
    caught.config(&format!("[redact]\nenv = [\"{NAME}\"]\n"));
    caught.append(
        ON,
        &[line("user", "u-1", &format!("Catch-up token {SECRET}."))],
    );
    let before = audit_log(&caught).len();
    let unset = caught.run_any(&["session", "catch-up", "--json"], b"");
    assert_eq!(unset.status.code(), Some(1), "{}", text(&unset.stderr));
    let unset_json: Value = serde_json::from_slice(&unset.stdout).unwrap();
    assert_eq!(
        unset_json,
        json!({
            "chats": 0,
            "saved": [],
            "no_transcript": 0,
            "failed": [{"session": ON, "error_code": "redact_env_unset"}],
        })
    );
    assert!(
        text(&unset.stderr).contains("session_catch_up_failed"),
        "{}",
        text(&unset.stderr)
    );
    assert!(!text(&unset.stderr).contains(SECRET));
    assert!(stored(&caught).is_empty(), "nothing stored while unset");
    assert_eq!(place_rows(&caught), (0, 0), "place not saved while unset");
    let lines: Vec<_> = audit_log(&caught)[before..]
        .iter()
        .filter(|entry| entry["command"] == "session catch-up")
        .map(|entry| {
            (
                entry["target"].clone(),
                entry["status"].clone(),
                entry["error_code"].clone(),
            )
        })
        .collect();
    assert_eq!(
        lines,
        [(
            json!(format!("messages:{ON}")),
            json!("failure"),
            json!("redact_env_unset"),
        )]
    );

    let set = caught.fx.check(
        caught
            .fx
            .cmd(&["session", "catch-up", "--json"])
            .env("PATH", &caught.path)
            .env(NAME, SECRET),
        Capture,
    );
    assert_eq!(set.status.code(), Some(0), "{}", text(&set.stderr));
    let set_json: Value = serde_json::from_slice(&set.stdout).unwrap();
    assert_eq!(
        set_json,
        json!({
            "chats": 1,
            "saved": [{"session": ON, "messages": 1}],
            "no_transcript": 0,
            "failed": [],
        })
    );
    assert_eq!(
        stored(&caught),
        [(
            String::from("u-1"),
            format!("Catch-up token [redacted:{NAME}]."),
        )]
    );
    assert!(!text(&set.stdout).contains(SECRET));
    assert!(!text(&set.stderr).contains(SECRET));
    assert!(!kept(&caught).contains(SECRET));
}

/// A record written again after the saved place under an id that was refused
/// earlier (`source: "agent"` or `entrypoint: "sdk-cli"`) must not count as
/// unfinished in `scribe status`. Replacing the transcript still restarts from
/// byte 0 without reusing the old file's seen ids.
#[test]
fn status_does_not_count_a_replayed_refused_id_as_unfinished() {
    let mut agent = line("user", "agent", "an agent's turn");
    agent["source"] = json!("agent");
    let mut claim = line("user", "claim", "said by a script first");
    claim["entrypoint"] = json!("sdk-cli");

    let setup = Setup::new();
    setup.write(
        ON,
        &[line("user", "u-1", "The first request."), agent, claim],
    );
    setup.scribe("/scribe on");
    stop_hook(&setup);
    assert_eq!(stored_ids(&setup), ["u-1"]);

    // Written again after the saved place without the marker of who sent it.
    setup.append(
        ON,
        &[
            line("user", "agent", "an agent's turn"),
            line("user", "claim", "said by a script first"),
        ],
    );
    age(&setup, ON, 2);
    let before = support::snapshot(&setup.fx.root());
    let shown = status(&setup);
    assert!(
        support::snapshot(&setup.fx.root()) == before,
        "status wrote"
    );
    assert_eq!(shown["unfinished"], 0, "{shown}");
    assert_eq!(catch_up(&setup)["saved"], json!([]));
    assert_eq!(stored_ids(&setup), ["u-1"]);

    // A genuine new turn after the place still counts as unfinished.
    setup.append(ON, &[line("user", "u-2", "A genuine later turn.")]);
    age(&setup, ON, 2);
    assert_eq!(status(&setup)["unfinished"], 1);
    assert_eq!(
        catch_up(&setup)["saved"],
        json!([{"session": ON, "messages": 1}])
    );
    assert_eq!(status(&setup)["unfinished"], 0);

    // Replacing the transcript with a new file (new inode) resets seen ids:
    // a clean `agent` record there has never been refused in this file.
    let path = setup.transcript(ON);
    let replacement = path.with_extension("new");
    let body = [
        line("user", "u-1", "The first request."),
        line("user", "agent", "now a genuine first copy."),
    ]
    .iter()
    .map(|row| format!("{row}\n"))
    .collect::<String>();
    std::fs::write(&replacement, body).unwrap();
    make_private(&replacement);
    std::fs::rename(&replacement, &path).unwrap();
    age(&setup, ON, 2);
    assert_eq!(status(&setup)["unfinished"], 1);
}
