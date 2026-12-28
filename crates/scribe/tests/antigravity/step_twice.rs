// A step number that stands on two rows of the log (ORB-41309): both texts
// are kept, neither counts as typed, and the agent is told once.

/// The chat's saved messages as `(id, text)`.
fn saved(fixture: &support::Fixture) -> Vec<(String, String)> {
    let listed: Value = fixture.check(&["message", "list", "--session", ID, "--json"][..], Json);
    let mut saved: Vec<(String, String)> = listed["messages"]
        .as_array()
        .unwrap_or_else(|| panic!("{listed}"))
        .iter()
        .map(|item| {
            (
                item["message"].as_str().unwrap().to_owned(),
                item["text"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    saved.sort();
    saved
}

fn cursor(fixture: &support::Fixture) -> Value {
    support::control(&fixture.root())["codex_cursors"][ID].clone()
}

fn is_on(fixture: &support::Fixture) -> Value {
    support::control(&fixture.root())["sessions"][ID]["on"].clone()
}

/// Whether `entry add` takes `quote` as words the user typed in the chat.
fn quote_verifies(fixture: &support::Fixture, quote: &str) -> bool {
    let related = format!("session:{ID}");
    let body = format!(
        "## State\nHeard: {quote}.\n## In flight\n(none)\n## Next\n(none)\n\
         ## Waiting on you\n(none)\n## Do not touch\n(none)\n## Pointers\n(none)"
    );
    let out = fixture.check(
        &[
            "entry",
            "add",
            "--tag",
            "handoff",
            "--author",
            "antigravity-test",
            "--project",
            "scribe",
            "--related",
            related.as_str(),
            "--quote",
            quote,
            body.as_str(),
        ][..],
        Capture,
    );
    out.status.success()
}

/// A chat switched on, with one plain turn handled and saved at step 3.
fn chat_with_a_handled_turn(fixture: &support::Fixture) -> Agy {
    let mut agy = Agy::new(fixture);
    set_agy_switch(fixture, &mut agy, true);
    agy.reply("On.");
    agy.typed("We keep the widgets compact.");
    agy.write();
    let handled = Agy::hook(
        fixture,
        "user-prompt-submit",
        &agy.invocation("We keep the widgets compact.", 1),
    );
    assert_eq!(handled, json!({}));
    agy.reply("Compact it is.");
    assert_eq!(cursor(fixture), "antigravity-3");
    agy
}

fn proposal_state(fixture: &support::Fixture) -> Value {
    support::proposals_doc(&fixture.root())["proposals"][0]["state"].clone()
}

/// A chat switched on whose step 3 holds two texts that no hook has passed:
/// a settling line, then a line that would switch the chat off.
fn chat_with_an_unhandled_step_twice(fixture: &support::Fixture) -> Agy {
    open_proposal(fixture);
    let mut agy = Agy::new(fixture);
    set_agy_switch(fixture, &mut agy, true);
    agy.reply("On.");
    agy.typed("#scribe reject p-1");
    agy.reply("Rejected.");
    agy.typed_at(3, "/scribe off");
    agy.write();
    agy
}

#[test]
fn a_later_text_under_a_handled_step_runs_no_line_and_the_agent_is_told_once() {
    // Each line has its effect when it is typed in a turn of its own, the
    // last step of the loop; under the used number it has none.
    let echo = "record nothing for it before then";
    for line in ["/scribe off", "#scribe reject p-1", MARKED] {
        let fixture = support::Fixture::new();
        open_proposal(&fixture);
        let mut agy = chat_with_a_handled_turn(&fixture);
        agy.typed_at(3, line);
        agy.write();
        let reply = Agy::hook(&fixture, "user-prompt-submit", &agy.invocation(line, 1));
        // The prompt goes on to the agent, with the notice and nothing else.
        assert!(
            reply.get("terminationBehavior").is_none(),
            "{line}: {reply}"
        );
        let told = injected_system(&reply);
        assert_eq!(told.matches(TWICE).count(), 1, "{line}: {told}");
        assert!(told.contains("step 3 of this chat"), "{line}: {told}");
        for text in [line, "widgets", echo] {
            assert!(!told.contains(text), "{line}: {told}");
        }
        assert_eq!(is_on(&fixture), true, "{line}");
        assert_eq!(proposal_state(&fixture), "open", "{line}");
        assert_eq!(cursor(&fixture), "antigravity-3-2", "{line}");
        // What the first text did stays: it is saved under its id.
        assert!(
            saved(&fixture).contains(&(
                "antigravity-3".to_owned(),
                "We keep the widgets compact.".to_owned()
            )),
            "{line}"
        );

        // Told once: no later hook says it again, and Stop hands nothing over.
        let before = support::snapshot(&fixture.root());
        let again = Agy::hook(&fixture, "user-prompt-submit", &agy.invocation(line, 2));
        assert_eq!(again, json!({}), "{line}");
        agy.reply("Understood.");
        agy.write();
        assert_eq!(
            Agy::hook(&fixture, "stop", &agy.stop(line, false)),
            json!({}),
            "{line}"
        );
        assert!(marks_json(&fixture).is_empty(), "{line}");
        assert_eq!(support::snapshot(&fixture.root()), before, "{line}");

        // The same line in a turn of its own works.
        agy.typed(line);
        agy.write();
        let own = Agy::hook(&fixture, "user-prompt-submit", &agy.invocation(line, 1));
        assert!(!own.to_string().contains(TWICE), "{line}: {own}");
        match line {
            "/scribe off" => assert_eq!(is_on(&fixture), false),
            "#scribe reject p-1" => assert_eq!(proposal_state(&fixture), "rejected"),
            _ => assert!(injected_system(&own).contains(echo), "{own}"),
        }
    }
}

#[test]
fn both_texts_are_saved_and_neither_is_proof_of_what_the_user_typed() {
    let fixture = support::Fixture::new();
    let mut agy = chat_with_a_handled_turn(&fixture);
    agy.write();
    // While it stands alone the first text is the user's word, and an entry
    // quotes it.
    assert!(quote_verifies(&fixture, "keep the widgets compact"));

    agy.typed_at(3, "Make the widgets large instead.");
    agy.write();
    let line = "Make the widgets large instead.";
    let reply = Agy::hook(&fixture, "user-prompt-submit", &agy.invocation(line, 1));
    assert!(injected_system(&reply).contains(TWICE), "{reply}");
    assert_eq!(
        saved(&fixture),
        [
            (
                "antigravity-3".to_owned(),
                "We keep the widgets compact.".to_owned()
            ),
            ("antigravity-3-2".to_owned(), line.to_owned()),
        ]
    );
    // Saved, and no proof: a quote of either is refused from now on.
    assert!(!quote_verifies(&fixture, "keep the widgets compact"));
    assert!(!quote_verifies(&fixture, "widgets large instead"));

    // A turn of its own counts as before.
    agy.reply("Which is it?");
    agy.typed("Ship the small ones first.");
    agy.write();
    let later = Agy::hook(
        &fixture,
        "user-prompt-submit",
        &agy.invocation("Ship the small ones first.", 1),
    );
    assert_eq!(later, json!({}));
    assert!(quote_verifies(&fixture, "Ship the small ones first"));
    assert_eq!(saved(&fixture).len(), 3);
}

#[test]
fn stop_tells_it_once_and_a_stop_that_may_not_ask_leaves_it_to_the_next_hook() {
    for next in ["stop", "user-prompt-submit"] {
        let fixture = support::Fixture::new();
        let mut agy = chat_with_an_unhandled_step_twice(&fixture);
        // A continuation's Stop may not ask again: it stops before the text
        // that closes the step and says nothing.
        let continuing = Agy::hook(&fixture, "stop", &agy.stop("/scribe off", true));
        assert_eq!(continuing, json!({}), "{next}");
        assert_eq!(cursor(&fixture), "antigravity-3", "{next}");

        let told = if next == "stop" {
            let stop = Agy::hook(&fixture, "stop", &agy.stop("/scribe off", false));
            assert_eq!(stop["decision"], "continue", "{stop}");
            assert!(stop.get("injectSteps").is_none(), "{stop}");
            stop["reason"].as_str().unwrap().to_owned()
        } else {
            agy.reply("Still here.");
            agy.typed("What is next?");
            agy.write();
            let prompt = Agy::hook(
                &fixture,
                "user-prompt-submit",
                &agy.invocation("What is next?", 1),
            );
            assert!(prompt.get("terminationBehavior").is_none(), "{prompt}");
            injected_system(&prompt).to_owned()
        };
        assert_eq!(told.matches(TWICE).count(), 1, "{next}: {told}");
        assert!(told.contains("step 3 of this chat"), "{next}: {told}");
        // Neither line ran.
        assert_eq!(proposal_state(&fixture), "open", "{next}");
        assert_eq!(is_on(&fixture), true, "{next}");

        let before = support::snapshot(&fixture.root());
        assert_eq!(
            Agy::hook(&fixture, "stop", &agy.stop("/scribe off", false)),
            json!({}),
            "{next}"
        );
        assert_eq!(support::snapshot(&fixture.root()), before, "{next}");
    }
}

#[test]
fn a_prompt_that_a_scribe_line_ends_shows_the_notice_to_the_user() {
    let fixture = support::Fixture::new();
    let mut agy = chat_with_an_unhandled_step_twice(&fixture);
    agy.reply("Still here.");
    agy.typed("/scribe status");
    agy.write();
    let status = Agy::hook(
        &fixture,
        "user-prompt-submit",
        &agy.invocation("/scribe status", 1),
    );
    assert_eq!(status["terminationBehavior"], "terminate", "{status}");
    let shown = user_message(&status);
    assert!(shown.contains("scribe:"), "{shown}");
    assert_eq!(shown.matches(TWICE).count(), 1, "{shown}");
    assert_eq!(proposal_state(&fixture), "open");
    assert_eq!(is_on(&fixture), true);
    let again = Agy::hook(
        &fixture,
        "user-prompt-submit",
        &agy.invocation("/scribe status", 2),
    );
    assert_eq!(again, json!({}));
}

#[test]
fn an_agent_row_without_text_under_a_typed_step_takes_its_standing() {
    // The step was handled before the number came again: nothing was
    // refused, no hook passes it again and nobody is told.
    let fixture = support::Fixture::new();
    let mut agy = chat_with_a_handled_turn(&fixture);
    agy.write();
    assert!(quote_verifies(&fixture, "keep the widgets compact"));
    agy.blank_at(3);
    agy.typed("And keep them small.");
    agy.write();
    let later = Agy::hook(
        &fixture,
        "user-prompt-submit",
        &agy.invocation("And keep them small.", 1),
    );
    assert_eq!(later, json!({}));
    assert_eq!(cursor(&fixture), "antigravity-6");
    agy.reply("Small.");
    agy.write();
    assert_eq!(
        Agy::hook(&fixture, "stop", &agy.stop("And keep them small.", false)),
        json!({})
    );
    assert_eq!(
        saved(&fixture),
        [
            (
                "antigravity-3".to_owned(),
                "We keep the widgets compact.".to_owned()
            ),
            (
                "antigravity-6".to_owned(),
                "And keep them small.".to_owned()
            ),
        ]
    );
    assert!(!quote_verifies(&fixture, "keep the widgets compact"));
    assert!(quote_verifies(&fixture, "keep them small"));

    // Not handled before: the hook that passes it runs no line and tells.
    let fixture = support::Fixture::new();
    open_proposal(&fixture);
    let mut agy = Agy::new(&fixture);
    set_agy_switch(&fixture, &mut agy, true);
    agy.reply("On.");
    agy.typed("#scribe reject p-1");
    agy.blank_at(3);
    agy.typed("What is next?");
    agy.write();
    let prompt = Agy::hook(
        &fixture,
        "user-prompt-submit",
        &agy.invocation("What is next?", 1),
    );
    assert_eq!(
        injected_system(&prompt).matches(TWICE).count(),
        1,
        "{prompt}"
    );
    assert_eq!(proposal_state(&fixture), "open");
}

#[test]
fn a_session_start_anchors_after_a_text_without_standing() {
    let fixture = support::Fixture::new();
    let mut agy = Agy::new(&fixture);
    agy.typed("/scribe on");
    agy.reply("On.");
    agy.typed_at(1, "/scribe on");
    agy.write();
    assert_eq!(
        Agy::hook(&fixture, "session-start", &agy.payload("SessionStart", "")),
        json!({})
    );
    // What stood before the start is never replayed, so nobody is told.
    assert_eq!(cursor(&fixture), "antigravity-1-2");
    agy.reply("Hello.");
    agy.typed("continue");
    agy.write();
    let later = Agy::hook(
        &fixture,
        "user-prompt-submit",
        &agy.invocation("continue", 1),
    );
    assert_eq!(later, json!({}));
    assert!(
        support::control(&fixture.root())["sessions"]
            .get(ID)
            .is_none()
    );
}

#[test]
fn a_pass_resumes_after_a_last_summarised_message_that_lost_its_standing() {
    let fixture = support::Fixture::new();
    let mut agy = Agy::new(&fixture);
    set_agy_switch(&fixture, &mut agy, true);
    agy.typed("We choose compact widgets.");
    agy.reply("Noted.");
    agy.typed("And keep them small.");
    agy.write();
    let sent = support::pass::window_after_a_change(&fixture, ID, || {
        // The last message the first pass summarised is step 4.
        agy.typed_at(4, "Round ones.");
        agy.reply("Which?");
        agy.typed("Fresh work after the change.");
        agy.write();
    });
    // Neither text of step 4 is shown to the model.
    assert_eq!(sent, ["antigravity-6", "antigravity-7"]);
}

#[test]
fn stop_counts_only_fresh_turns_after_a_last_summarised_message_that_lost_its_standing() {
    let fixture = support::Fixture::new();
    fixture.config("[catalog]\nevery_turns = 2\nevery_minutes = 600\n");
    let mut agy = Agy::new(&fixture);
    set_agy_switch(&fixture, &mut agy, true);
    agy.typed("We choose compact widgets.");
    agy.reply("Noted.");
    agy.typed("Make them round.");
    agy.reply("Round.");
    agy.typed("And keep them small.");
    agy.write();
    let stop = |agy: &Agy| Agy::hook(&fixture, "stop", &agy.stop("", false));
    let due = || support::control(&fixture.root())["sessions"][ID]["due"].clone();
    assert_eq!(stop(&agy), json!({}));
    let sent = support::pass::summarise(&fixture, ID);
    assert_eq!(sent.last(), Some(&json!("antigravity-6")));
    assert_eq!(due(), false);

    // The last summarised step comes again. The turns before it are read
    // already, so none of them counts towards the next pass.
    agy.blank_at(6);
    agy.write();
    assert_eq!(stop(&agy), json!({}));
    assert_eq!(due(), false, "no fresh turn");

    agy.typed("Fresh work after the change.");
    agy.reply("Going.");
    agy.write();
    assert_eq!(stop(&agy), json!({}));
    assert_eq!(due(), false, "one fresh turn of two");

    agy.typed("And some more of it.");
    agy.reply("More.");
    agy.write();
    assert_eq!(stop(&agy), json!({}));
    assert_eq!(due(), true, "two fresh turns");
}

#[test]
fn what_a_text_did_before_the_number_came_again_stays_done() {
    // A marked preference: echoed, handed over at Stop and recorded by the
    // agent, with its mark, entry and saved message.
    let fixture = support::Fixture::new();
    let mut agy = Agy::new(&fixture);
    set_agy_switch(&fixture, &mut agy, true);
    agy.reply("On.");
    agy.typed(MARKED);
    agy.write();
    Agy::hook(&fixture, "user-prompt-submit", &agy.invocation(MARKED, 1));
    agy.reply("Short updates it is.");
    agy.write();
    let stop = Agy::hook(&fixture, "stop", &agy.stop(MARKED, false));
    record_marked_preference(&fixture, stop["reason"].as_str().unwrap());
    // The entry, the mark, and the saved message with its links to both.
    let kept = |fixture: &support::Fixture| -> (Value, Vec<Value>, Value) {
        let entry = fixture.check(&["entry", "show", "preferences-1", "--json"][..], Json);
        let listed: Value =
            fixture.check(&["message", "list", "--session", ID, "--json"][..], Json);
        let message = listed["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|message| message["message"] == "antigravity-3")
            .unwrap_or_else(|| panic!("{listed}"))
            .clone();
        (entry, marks_json(fixture), message)
    };
    let before = kept(&fixture);
    assert_eq!(before.1.len(), 1);
    assert_eq!(saved(&fixture).len(), 1);

    let line = "Forget what I said about updates. #scribe preferences";
    agy.typed_at(3, line);
    agy.write();
    let reply = Agy::hook(&fixture, "user-prompt-submit", &agy.invocation(line, 1));
    assert_eq!(injected_system(&reply).matches(TWICE).count(), 1, "{reply}");
    agy.reply("Understood.");
    agy.write();
    assert_eq!(
        Agy::hook(&fixture, "stop", &agy.stop(line, false)),
        json!({})
    );
    // The switch, the entry with its citation, the mark and the saved
    // message are as they were; the later text is saved beside it.
    assert_eq!(is_on(&fixture), true);
    assert_eq!(kept(&fixture), before);
    assert_eq!(
        saved(&fixture)
            .iter()
            .map(|(id, _)| id.as_str())
            .collect::<Vec<_>>(),
        ["antigravity-3", "antigravity-3-2"]
    );
}

#[test]
fn a_group_member_goes_on_capturing_after_its_last_captured_step_came_again() {
    let fixture = support::Fixture::new();
    let mut agy = Agy::new(&fixture);
    agy.typed("Please open our release review");
    agy.write();
    let run = |args: &[&str]| {
        let args = [args, &["--json"]].concat();
        let out = fixture.check(
            support::command::with_env(&args, "ANTIGRAVITY_CONVERSATION_ID", ID),
            Capture,
        );
        assert!(out.status.success(), "{args:?}: {}", text(&out.stderr));
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    run(&[
        "group",
        "open",
        "--kind",
        "review",
        "--title",
        "Release",
        "--quote",
        "open our release review",
    ]);
    run(&[
        "group", "join", "g-1", "--as", "reviewer", "--author", "aide",
    ]);
    let captured = |query: &str| -> Value {
        run(&["search", query, "--kind", "message", "--group", "g-1"])["total"].clone()
    };
    agy.reply("Opened.");
    agy.typed("The orchid build goes first.");
    agy.write();
    let line = "The orchid build goes first.";
    Agy::hook(&fixture, "user-prompt-submit", &agy.invocation(line, 1));
    assert_eq!(captured("orchid"), 1);

    // The step of the member's last captured turn comes again. Neither text
    // is captured from now on, and the turns after them are.
    agy.reply("First.");
    agy.typed_at(3, "The walnut build goes first.");
    agy.write();
    let line = "The walnut build goes first.";
    let reply = Agy::hook(&fixture, "user-prompt-submit", &agy.invocation(line, 1));
    assert_eq!(injected_system(&reply).matches(TWICE).count(), 1, "{reply}");
    agy.reply("Which one?");
    agy.typed("The maple build goes last.");
    agy.write();
    let line = "The maple build goes last.";
    Agy::hook(&fixture, "user-prompt-submit", &agy.invocation(line, 1));
    assert_eq!(captured("walnut"), 0);
    assert_eq!(captured("maple"), 1);
    // What was captured before stays.
    assert_eq!(captured("orchid"), 1);
}
