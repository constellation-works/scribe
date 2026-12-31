// A long typed message that `transcript.jsonl` holds with its middle cut out
// (ORB-42425): the full log is read while it is within the bound, and past it
// no part of the cut text counts as typed.

/// A message over Antigravity's limit: `first`, then `middle`, which the
/// plain log leaves out, then an end.
fn long(first: &str, middle: &str) -> String {
    let filler = "We go over the widget notes again. ".repeat(80);
    format!("{first}\n{filler}\n{middle}\n{filler}\nThat is all.")
}

/// A typed request as Antigravity writes it: the newlines it wraps around the
/// text stay in the retained text (ORB-44531).
fn wrapped(text: &str) -> String {
    format!("\n{text}\n")
}

#[test]
fn a_shortened_message_runs_no_line_is_not_saved_and_is_told_once() {
    // Each line has its effect in a message the log holds whole.
    for line in ["/scribe off", "#scribe reject p-1", MARKED] {
        for stop in [false, true] {
            let case = format!("{line}, stop={stop}");
            let fixture = support::Fixture::new();
            open_proposal(&fixture);
            let mut agy = chat_with_a_handled_turn(&fixture);
            let whole = long(line, "Nothing here.");
            agy.typed(&whole);
            agy.write_plain();
            agy.write_oversize_full();

            let told = if stop {
                let reply = Agy::hook(&fixture, "stop", &agy.stop(&whole, false));
                assert_eq!(reply["decision"], "continue", "{case}: {reply}");
                reply["reason"].as_str().unwrap().to_owned()
            } else {
                let reply = Agy::hook(&fixture, "user-prompt-submit", &agy.invocation(&whole, 1));
                assert!(
                    reply.get("terminationBehavior").is_none(),
                    "{case}: {reply}"
                );
                reply["injectSteps"].to_string()
            };

            assert!(told.contains("step 5 of this chat"), "{case}: {told}");
            assert!(told.contains(CUT), "{case}: {told}");
            for text in [line, "widget"] {
                assert!(!told.contains(text), "{case}: {told}");
            }
            assert_eq!(is_on(&fixture), true, "{case}");
            assert_eq!(proposal_state(&fixture), "open", "{case}");
            assert!(marks_json(&fixture).is_empty(), "{case}");
            assert!(
                saved(&fixture).iter().all(|(id, _)| id != "antigravity-5"),
                "{case}"
            );
            assert_eq!(cursor(&fixture), "antigravity-5", "{case}");

            // Told once, and what comes after it counts as before.
            let again = Agy::hook(&fixture, "user-prompt-submit", &agy.invocation(&whole, 2));
            assert_eq!(again, json!({}), "{case}");
            agy.typed("Short again.");
            agy.write_plain();
            let next = agy.invocation("Short again.", 1);
            assert_eq!(
                Agy::hook(&fixture, "user-prompt-submit", &next),
                json!({}),
                "{case}"
            );
            assert!(
                saved(&fixture).contains(&("antigravity-6".to_owned(), "Short again.".to_owned())),
                "{case}"
            );
            assert_eq!(provenance_failures(&fixture), 0, "{case}");
        }
    }
}

#[test]
fn an_unrecorded_chat_hears_of_a_shortened_message_only_with_a_scribe_line() {
    // The line stands in the part that was cut out: only the prompt the host
    // passes shows it, which runs nothing.
    for (middle, heard) in [("Nothing here.", false), (MARKED, true)] {
        let fixture = support::Fixture::new();
        let mut agy = Agy::new(&fixture);
        let whole = long("Please read this.", middle);
        agy.typed(&whole);
        agy.write_plain();
        agy.write_oversize_full();
        let reply = Agy::hook(&fixture, "user-prompt-submit", &agy.invocation(&whole, 1));
        assert_eq!(reply.to_string().contains(CUT), heard, "{middle}: {reply}");
        if !heard {
            assert_eq!(reply, json!({}));
        }
        let again = Agy::hook(&fixture, "user-prompt-submit", &agy.invocation(&whole, 2));
        assert_eq!(again, json!({}), "{middle}");
        assert!(marks_json(&fixture).is_empty(), "{middle}");
    }
}

#[test]
fn an_unrecorded_stop_hears_of_a_shortened_message_only_when_its_claim_corresponds_to_it() {
    // A Scribe line in a claim that does not correspond to the shortened last
    // input does not qualify it. Only the full form of that input, with the
    // line cut out of its middle, does. Each claim has its own chat: a Stop
    // that passes the shortened input moves the cursor past it.
    let whole = long("Please read this.", MARKED);
    for (claim, heard) in [
        ("/scribe status", false),
        (MARKED, false),
        (whole.as_str(), true),
    ] {
        let fixture = support::Fixture::new();
        let mut agy = Agy::new(&fixture);
        agy.write();
        assert_eq!(
            Agy::hook(&fixture, "session-start", &agy.payload("SessionStart", "")),
            json!({})
        );
        agy.typed(&whole);
        agy.write_plain();
        agy.write_oversize_full();

        let reply = Agy::hook(&fixture, "stop", &agy.stop(claim, false));
        if heard {
            assert_eq!(reply["decision"], "continue", "{claim}: {reply}");
            assert!(
                reply["reason"].as_str().unwrap().contains(CUT),
                "{claim}: {reply}"
            );
        } else {
            assert_eq!(reply, json!({}), "{claim}: {reply}");
        }
        assert!(marks_json(&fixture).is_empty(), "{claim}");
        assert!(
            saved(&fixture).iter().all(|(id, _)| id != "antigravity-1"),
            "{claim}"
        );
        assert_eq!(cursor(&fixture), "antigravity-1", "{claim}");
    }
}

// A `/scribe` line that opens a cut message, between the newlines Antigravity
// wraps a request in. The chat is unrecorded on purpose: a recorded chat
// qualifies every cut whatever its text says, so it hides the line check.

#[test]
fn a_newline_wrapped_control_in_a_cut_message_is_heard_when_replayed_before_a_later_turn() {
    // Only a control on the first line counts, as it does for a typed turn.
    let later_line = format!(
        "{}\n/scribe off",
        long("Please read this.", "Nothing here.")
    );
    for (text, heard) in [
        (long("/scribe off", "Nothing here."), true),
        (later_line, false),
    ] {
        let fixture = support::Fixture::new();
        let mut agy = Agy::new(&fixture);
        agy.write();
        assert_eq!(
            Agy::hook(&fixture, "session-start", &agy.payload("SessionStart", "")),
            json!({})
        );
        agy.typed(&wrapped(&text));
        agy.typed("Short again.");
        agy.write_plain();
        agy.write_oversize_full();

        // The cut is not the last input, so only its own text can qualify it.
        let reply = Agy::hook(
            &fixture,
            "user-prompt-submit",
            &agy.invocation("Short again.", 1),
        );
        if heard {
            let told = injected_system(&reply);
            assert!(told.contains("step 1 of this chat"), "{reply}");
            assert!(told.contains(CUT), "{reply}");
            assert!(!told.contains("/scribe off"), "{reply}");
        } else {
            assert_eq!(reply, json!({}), "{reply}");
        }
        assert!(saved(&fixture).iter().all(|(id, _)| id != "antigravity-1"));
        assert_eq!(cursor(&fixture), "antigravity-2");
    }
}

#[test]
fn a_newline_wrapped_control_in_a_cut_message_is_heard_by_a_stop_whose_claim_differs() {
    let fixture = support::Fixture::new();
    let mut agy = Agy::new(&fixture);
    agy.write();
    assert_eq!(
        Agy::hook(&fixture, "session-start", &agy.payload("SessionStart", "")),
        json!({})
    );
    agy.typed(&wrapped(&long("/scribe off", "Nothing here.")));
    agy.write_plain();
    agy.write_oversize_full();

    // The claim does not correspond to the cut, so only its own text can
    // qualify it.
    let reply = Agy::hook(&fixture, "stop", &agy.stop("Ship them later.", false));
    assert_eq!(reply["decision"], "continue", "{reply}");
    let reason = reply["reason"].as_str().unwrap();
    assert!(reason.contains(CUT), "{reply}");
    assert!(!reason.contains("/scribe off"), "{reply}");
    assert!(saved(&fixture).iter().all(|(id, _)| id != "antigravity-1"));
    assert_eq!(cursor(&fixture), "antigravity-1");
}

#[test]
fn a_newline_wrapped_control_in_a_step_written_twice_is_heard_when_replay_closes_the_step() {
    let fixture = support::Fixture::new();
    let mut agy = Agy::new(&fixture);
    agy.write();
    assert_eq!(
        Agy::hook(&fixture, "session-start", &agy.payload("SessionStart", "")),
        json!({})
    );
    agy.typed(&wrapped(&long("/scribe off", "Nothing here.")));
    agy.typed_at(1, "Ship them later.");
    agy.write_plain();
    agy.write_oversize_full();

    // Replay visits the cut before the repeated copy closes step 1.
    let reply = Agy::hook(
        &fixture,
        "user-prompt-submit",
        &agy.invocation("Ship them later.", 1),
    );
    let told = injected_system(&reply);
    assert_eq!(told.matches(TWICE).count(), 1, "{reply}");
    assert_eq!(told.matches(CUT).count(), 1, "{reply}");
    assert!(!told.contains("/scribe off"), "{reply}");
    assert_eq!(cursor(&fixture), "antigravity-1-2");
}

#[test]
fn a_newline_wrapped_control_skipped_before_the_cursor_is_heard_when_its_step_closes() {
    let fixture = support::Fixture::new();
    let mut agy = Agy::new(&fixture);
    agy.typed(&wrapped(&long("/scribe off", "Nothing here.")));
    agy.typed("Nothing else.");
    agy.write_plain();
    agy.write_oversize_full();
    // Anchoring after the cut skips it, so only `skipped_shortening` can see it.
    Agy::hook(&fixture, "session-start", &agy.payload("SessionStart", ""));
    assert_eq!(cursor(&fixture), "antigravity-2");

    agy.typed_at(1, "Ship them later.");
    agy.write_plain();
    agy.write_oversize_full();
    let reply = Agy::hook(
        &fixture,
        "user-prompt-submit",
        &agy.invocation("Ship them later.", 1),
    );
    let told = injected_system(&reply);
    assert_eq!(told.matches(TWICE).count(), 1, "{reply}");
    assert_eq!(told.matches(CUT).count(), 1, "{reply}");
    assert!(!told.contains("/scribe off"), "{reply}");
    assert_eq!(cursor(&fixture), "antigravity-1-2");
}

/// A recorded chat opened mid-conversation, with an earlier cut at step 5.
/// Replaying the intervening turn to find the cut would switch the chat off.
fn skip_cut_at_startup(fixture: &support::Fixture, agy: &mut Agy, anchor: bool) {
    support::sql(
        &fixture.root(),
        &format!("DELETE FROM codex_cursors WHERE session = '{ID}'"),
    );
    agy.typed("/scribe off");
    if anchor {
        agy.write_plain();
        agy.write_oversize_full();
        Agy::hook(fixture, "session-start", &agy.payload("SessionStart", ""));
    }
}

#[test]
fn a_shortened_text_of_a_step_written_twice_is_not_saved_either() {
    for (order, deferred_cursor) in [
        ("shortened_first", json!("antigravity-3")),
        ("no_cursor", Value::Null),
        ("anchored_later", json!("antigravity-6")),
        ("short_first", json!("antigravity-5")),
        ("blank_duplicate", json!("antigravity-3")),
    ] {
        for stop in [false, true] {
            let case = format!("{order}, stop={stop}");
            let fixture = support::Fixture::new();
            open_proposal(&fixture);
            let mut agy = chat_with_a_handled_turn(&fixture);
            let whole = long("/scribe off", "#scribe reject p-1");
            let last_input = match order {
                "shortened_first" | "no_cursor" | "anchored_later" => {
                    agy.typed(&whole);
                    if order != "shortened_first" {
                        skip_cut_at_startup(&fixture, &mut agy, order == "anchored_later");
                        assert_eq!(cursor(&fixture), deferred_cursor, "{case}");
                    }
                    agy.typed_at(5, "Ship them later.");
                    "Ship them later."
                }
                "short_first" => {
                    agy.typed("Ship them later.");
                    agy.typed_at(5, &whole);
                    whole.as_str()
                }
                "blank_duplicate" => {
                    agy.typed(&whole);
                    agy.blank_at(5);
                    whole.as_str()
                }
                _ => unreachable!(),
            };
            agy.write_plain();
            agy.write_oversize_full();

            let told = if stop {
                // A Stop that may not ask leaves the combined notice to the
                // next hook, stopping before the row that would give notice.
                let continuing = Agy::hook(&fixture, "stop", &agy.stop(last_input, true));
                assert_eq!(continuing, json!({}), "{case}: {continuing}");
                assert_eq!(cursor(&fixture), deferred_cursor, "{case}");
                let reply = Agy::hook(&fixture, "stop", &agy.stop(last_input, false));
                assert_eq!(
                    reply,
                    json!({"decision": "continue", "reason": reply["reason"]}),
                    "{case}"
                );
                reply["reason"].as_str().unwrap().to_owned()
            } else {
                let reply = Agy::hook(
                    &fixture,
                    "user-prompt-submit",
                    &agy.invocation(last_input, 1),
                );
                let notice = injected_system(&reply);
                assert_eq!(
                    reply,
                    json!({"injectSteps": [{"systemMessage": {"systemMessage": notice}}]}),
                    "{case}"
                );
                notice.to_owned()
            };

            assert_eq!(told.matches("scribe:").count(), 1, "{case}: {told}");
            assert!(told.contains("step 5 of this chat"), "{case}: {told}");
            assert_eq!(told.matches(TWICE).count(), 1, "{case}: {told}");
            assert_eq!(told.matches(CUT).count(), 1, "{case}: {told}");
            for secret in [
                "/scribe off",
                "#scribe reject p-1",
                "widget",
                "Ship them later.",
            ] {
                assert!(!told.contains(secret), "{case}: {told}");
            }
            assert_eq!(is_on(&fixture), true, "{case}");
            assert_eq!(proposal_state(&fixture), "open", "{case}");
            let ids: Vec<String> = saved(&fixture).into_iter().map(|(id, _)| id).collect();
            match order {
                "shortened_first" | "no_cursor" | "anchored_later" => {
                    assert!(
                        !ids.contains(&"antigravity-5".to_owned()),
                        "{case}: {ids:?}"
                    );
                    assert!(
                        ids.contains(&"antigravity-5-2".to_owned()),
                        "{case}: {ids:?}"
                    );
                    assert_eq!(cursor(&fixture), "antigravity-5-2", "{case}");
                }
                "short_first" => {
                    assert!(ids.contains(&"antigravity-5".to_owned()), "{case}: {ids:?}");
                    assert!(
                        !ids.contains(&"antigravity-5-2".to_owned()),
                        "{case}: {ids:?}"
                    );
                    assert_eq!(cursor(&fixture), "antigravity-5-2", "{case}");
                }
                "blank_duplicate" => {
                    assert!(
                        !ids.contains(&"antigravity-5".to_owned()),
                        "{case}: {ids:?}"
                    );
                    assert_eq!(cursor(&fixture), "antigravity-5", "{case}");
                }
                _ => unreachable!(),
            }
            assert!(!quote_verifies(&fixture, "That is all."), "{case}");
            assert!(!quote_verifies(&fixture, "Ship them later."), "{case}");

            let again = if stop {
                Agy::hook(&fixture, "stop", &agy.stop(last_input, false))
            } else {
                Agy::hook(
                    &fixture,
                    "user-prompt-submit",
                    &agy.invocation(last_input, 2),
                )
            };
            assert_eq!(again, json!({}), "{case}: {again}");
        }
    }
}

#[test]
fn a_terminating_prompt_shows_the_combined_notice_and_unrelated_cases_keep_their_behavior() {
    // A terminating /scribe line after a repeated+shortened step carries the
    // single combined notice in the user-visible errorMessage.
    for anchored_later in [false, true] {
        let fixture = support::Fixture::new();
        let mut agy = chat_with_a_handled_turn(&fixture);
        agy.typed(&long("/scribe off", "Nothing here."));
        if anchored_later {
            skip_cut_at_startup(&fixture, &mut agy, true);
        }
        agy.typed_at(5, "Ship them later.");
        agy.reply("Still here.");
        agy.typed("/scribe status");
        agy.write_plain();
        agy.write_oversize_full();
        let status = Agy::hook(
            &fixture,
            "user-prompt-submit",
            &agy.invocation("/scribe status", 1),
        );
        let shown = user_message(&status);
        assert_eq!(
            status,
            json!({
                "terminationBehavior": "terminate",
                "injectSteps": [{"errorMessage": {"userMessage": shown}}],
            })
        );
        assert!(shown.contains("scribe: on"), "{shown}");
        assert_eq!(shown.matches(TWICE).count(), 1, "{shown}");
        assert_eq!(shown.matches(CUT).count(), 1, "{shown}");
        for secret in ["/scribe off", "widget", "Ship them later."] {
            assert!(!shown.contains(secret), "{shown}");
        }
        assert_eq!(is_on(&fixture), true);

        if anchored_later {
            // A third row after the cursor moved to the status turn
            // must not reopen the combined notice.
            agy.typed_at(5, "Another copy.");
            agy.write_plain();
            let third = Agy::hook(
                &fixture,
                "user-prompt-submit",
                &agy.invocation("Another copy.", 1),
            );
            let told = injected_system(&third);
            assert_eq!(told.matches(TWICE).count(), 1, "{told}");
            assert!(!told.contains(CUT), "{told}");
        }
    }

    // Anchor the unrecorded chat before step 1 so replay visits the cut.
    // Both prompts leave the earlier cut with only the repeated-step notice.
    for later_status in [false, true] {
        let fixture = support::Fixture::new();
        let mut agy = Agy::new(&fixture);
        agy.write();
        assert_eq!(
            Agy::hook(&fixture, "session-start", &agy.payload("SessionStart", "")),
            json!({})
        );
        assert_eq!(cursor(&fixture), "");
        agy.typed(&long("Please read this.", "Nothing here."));
        agy.typed_at(1, "Ship them later.");
        let prompt = if later_status {
            agy.typed("/scribe status");
            "/scribe status"
        } else {
            "Ship them later."
        };
        agy.write_plain();
        agy.write_oversize_full();
        let reply = Agy::hook(&fixture, "user-prompt-submit", &agy.invocation(prompt, 1));
        let told = if later_status {
            assert_eq!(reply["terminationBehavior"], "terminate", "{reply}");
            let shown = user_message(&reply);
            assert!(shown.contains("scribe: off"), "{shown}");
            shown
        } else {
            injected_system(&reply)
        };
        assert_eq!(told.matches(TWICE).count(), 1, "{prompt}: {told}");
        assert!(!told.contains(CUT), "{prompt}: {told}");
    }

    // Paired positive control, shortened first: the same anchored unrecorded
    // chat, but row 0 holds a scribe line, so the single notice combines the
    // repeated-step and shortened guidance.
    let fixture = support::Fixture::new();
    let mut agy = Agy::new(&fixture);
    agy.write();
    assert_eq!(
        Agy::hook(&fixture, "session-start", &agy.payload("SessionStart", "")),
        json!({})
    );
    assert_eq!(cursor(&fixture), "");
    agy.typed(&long("/scribe off", "Nothing here."));
    agy.typed_at(1, "Ship them later.");
    agy.write_plain();
    agy.write_oversize_full();
    let reply = Agy::hook(
        &fixture,
        "user-prompt-submit",
        &agy.invocation("Ship them later.", 1),
    );
    let told = injected_system(&reply);
    assert_eq!(told.matches(TWICE).count(), 1, "{told}");
    assert_eq!(told.matches(CUT).count(), 1, "{told}");
    assert!(!told.contains("/scribe off"), "{told}");
    assert!(marks_json(&fixture).is_empty());

    // Unrecorded chat where a scribe line sits inside the cut middle of a
    // repeated+shortened step receives the combined notice once.
    let fixture = support::Fixture::new();
    let mut agy = Agy::new(&fixture);
    let whole = long("Please read this.", MARKED);
    agy.typed(&whole);
    agy.blank_at(1);
    agy.write_plain();
    agy.write_oversize_full();
    let reply = Agy::hook(&fixture, "user-prompt-submit", &agy.invocation(&whole, 1));
    let told = injected_system(&reply);
    assert_eq!(told.matches(TWICE).count(), 1, "{told}");
    assert_eq!(told.matches(CUT).count(), 1, "{told}");
    assert!(marks_json(&fixture).is_empty());

    // A later copy of an already reported cut gets shortening advice only
    // when that copy is itself shortened and qualifies in the recorded chat.
    for shortened in [false, true] {
        let fixture = support::Fixture::new();
        let mut agy = chat_with_a_handled_turn(&fixture);
        let whole = long("Ship the widgets.", "Nothing here.");
        agy.typed(&whole);
        agy.write_plain();
        agy.write_oversize_full();
        let first = Agy::hook(&fixture, "user-prompt-submit", &agy.invocation(&whole, 1));
        assert!(injected_system(&first).contains(CUT), "{first}");
        assert!(!injected_system(&first).contains(TWICE), "{first}");
        let copy = if shortened {
            long("Ship them later.", "Nothing here.")
        } else {
            "Ship them later.".to_owned()
        };
        agy.typed_at(5, &copy);
        agy.write_plain();
        let second = Agy::hook(&fixture, "user-prompt-submit", &agy.invocation(&copy, 1));
        let told = injected_system(&second);
        assert_eq!(told.matches(TWICE).count(), 1, "{shortened}: {told}");
        assert_eq!(told.matches(CUT).count(), usize::from(shortened), "{told}");
    }
}

#[test]
fn a_long_message_is_quoted_from_the_full_log_and_never_from_a_shortened_one() {
    let middle = "The blue widgets ship before the red ones.";
    let start = "Please keep the release notes short.";
    let fixture = support::Fixture::new();
    let mut agy = Agy::new(&fixture);
    agy.typed(&long(start, middle));
    agy.write();
    agy.write_plain();
    assert!(
        quote_verifies(&fixture, middle),
        "the full log was not read"
    );

    agy.write_oversize_full();
    for quote in [start, middle] {
        assert!(!quote_verifies(&fixture, quote), "{quote}");
    }
}
