// A long typed message that `transcript.jsonl` holds with its middle cut out
// (ORB-42425): the full log is read while it is within the bound, and past it
// no part of the cut text counts as typed.

/// A message over Antigravity's limit: `first`, then `middle`, which the
/// plain log leaves out, then an end.
fn long(first: &str, middle: &str) -> String {
    let filler = "We go over the widget notes again. ".repeat(80);
    format!("{first}\n{filler}\n{middle}\n{filler}\nThat is all.")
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
fn a_shortened_text_of_a_step_written_twice_is_not_saved_either() {
    let fixture = support::Fixture::new();
    let mut agy = chat_with_a_handled_turn(&fixture);
    agy.typed(&long("Ship the widgets.", "Nothing here."));
    agy.typed_at(5, "Ship them later.");
    agy.write_plain();
    agy.write_oversize_full();
    let next = agy.invocation("Ship them later.", 1);
    let reply = Agy::hook(&fixture, "user-prompt-submit", &next);
    assert_eq!(injected_system(&reply).matches(TWICE).count(), 1, "{reply}");
    let ids: Vec<String> = saved(&fixture).into_iter().map(|(id, _)| id).collect();
    assert!(!ids.contains(&"antigravity-5".to_owned()), "{ids:?}");
    assert!(ids.contains(&"antigravity-5-2".to_owned()), "{ids:?}");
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
