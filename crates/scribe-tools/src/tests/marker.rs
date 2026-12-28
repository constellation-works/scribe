use scribe_store::ProposalId;
use scribe_store::TagTable;
use scribe_store::entry::EntryId;

use crate::marker as annotation;
use crate::marker::MarkProblem;
use crate::marker::Settle;
use crate::marker::{self as capture, Parsed, Refusal};

/// `(line, code)` of each settling line of `prompt`: `settle`,
/// or the refusal's code.
fn parse(prompt: &str) -> Vec<(u32, &'static str)> {
    capture::scan(prompt)
        .into_iter()
        .map(|parsed| match parsed {
            Parsed::Settle(settling) => (settling.line, "settle"),
            Parsed::Refused(refused) => (refused.line, refused.reason.code()),
        })
        .collect()
}

#[test]
fn a_capture_line_is_a_marker_not_a_command() {
    // Forms 1-3 folded into the marker (2_design.md §14.6): the prompt
    // hook parses none of them, and `annotation::marks` has each.
    for prompt in [
        "#scribe idea: a dry-run flag for prune",
        "#scribe preferences: squash-merge agent PRs #ci",
        "#scribe add short commit subjects to my preferences",
        "#scribe add this to preferences",
        "#scribe/global preferences: squash-merge agent PRs",
        "#scribe rituals: stand-up at nine",
        "#scribe",
    ] {
        assert!(parse(prompt).is_empty(), "{prompt}");
        assert!(!capture::settles(prompt), "{prompt}");
        assert_eq!(capture::lines(prompt).len(), 1, "{prompt}");
    }
    assert!(capture::settles("#scribe approve p-4"));
    assert!(capture::settles("#scribe forget preferences"));
}

#[test]
fn each_settling_line_is_numbered_within_the_prompt() {
    let prompt = "first a question\n#scribe idea: one\n  #scribe approve p-2\r\nthe end";
    assert_eq!(parse(prompt), [(3, "settle")]);
}

#[test]
fn lines_in_fences_and_blockquotes_are_not_instructions_but_pasted_lines_are() {
    let prompt = "\
```
#scribe approve p-1
```
```make ci``` before each push
#scribe approve p-8
~~~~
#scribe approve p-2
```
#scribe approve p-3
~~~~
> #scribe approve p-4
<pasted_content id=\"1\">
#scribe approve p-5
</pasted_content>
<pasted_content>#scribe approve p-6</pasted_content>
#scribe approve p-7";
    assert_eq!(
        parse(prompt),
        [
            (5, "settle"),
            (13, "settle"),
            (15, "settle"),
            (16, "settle"),
        ]
    );
}

#[test]
fn a_turn_he_pasted_whole_settles_every_line_the_desktop_app_wrapped() {
    // The desktop app's wrapping, ids on both tags, as recorded 2026-12-08.
    let prompt = concat!(
        "\n\n<pasted_content id=\"454a\">\n#scribe approve p-33\n",
        "#scribe reject p-38\n</pasted_content id=\"454a\">\n",
    );
    assert_eq!(parse(prompt), [(4, "settle"), (5, "settle")]);
}

#[test]
fn bare_hashtags_and_lookalikes_are_not_instructions() {
    for prompt in [
        "#preference squash-merge",
        "#preferences: squash-merge",
        "#preferences tabs",
        "#scribes preferences: no",
        "text then #scribe approve p-4",
    ] {
        assert!(capture::lines(prompt).is_empty(), "{prompt}");
    }
}

/// The settling action of each `#scribe` line of `prompt`.
fn settles(prompt: &str) -> Vec<Settle> {
    capture::scan(prompt)
        .into_iter()
        .filter_map(|parsed| match parsed {
            Parsed::Settle(settling) => Some(settling.action),
            Parsed::Refused(_) => None,
        })
        .collect()
}

fn proposal(id: &str) -> ProposalId {
    ProposalId::try_from(id.to_owned()).unwrap()
}

fn entry(id: &str) -> EntryId {
    EntryId::try_from(id.to_owned()).unwrap()
}

#[test]
fn form_four_takes_a_settling_verb_and_one_id() {
    assert_eq!(
        settles(
            "#scribe approve p-4\n#scribe reject p-12.\n#scribe retire preferences-2\n#scribe forget rituals-7! #tidy"
        ),
        [
            Settle::Approve(proposal("p-4")),
            Settle::Reject(proposal("p-12")),
            Settle::Retire(entry("preferences-2")),
            Settle::Forget(entry("rituals-7")),
        ]
    );
}

#[test]
fn a_settling_verb_without_its_kind_of_id_is_refused() {
    for prompt in [
        "#scribe approve preferences-2",
        "#scribe reject",
        "#scribe forget preferences",
        "#scribe retire preferences-2 preferences-3",
        "#scribe approve p-4 and p-5",
    ] {
        assert_eq!(parse(prompt), [(1, "unparsed_instruction")], "{prompt}");
    }
    let refused = capture::scan("#scribe approve preferences-2");
    let [Parsed::Refused(refused)] = refused.as_slice() else {
        panic!("{refused:?}");
    };
    assert!(
        refused.message().contains("approve takes"),
        "{}",
        refused.message()
    );
}

#[test]
fn the_global_opener_on_a_settling_line_is_refused_and_teaches_the_opener() {
    let settle = capture::scan("#scribe/global approve p-4");
    let [Parsed::Refused(settle)] = settle.as_slice() else {
        panic!("a marker does not settle: {settle:?}");
    };
    assert_eq!(settle.reason, Refusal::MarkerNotOnEntry);
    assert!(settle.message().contains(capture::GLOBAL_OPENER));
}

#[test]
fn forget_issue_n_names_the_entry_an_issue_became_and_an_occurrence_is_refused() {
    // Issue records are `issue` entries since 2_design.md §15.9 phase 2,
    // so `issue-3` is an entry id and `#<n>` an occurrence no longer.
    assert_eq!(
        settles("#scribe forget issue-3"),
        [Settle::Forget(
            EntryId::try_from(String::from("issue-3")).unwrap()
        )]
    );
    assert_eq!(
        parse("#scribe forget issue-3#2\n#scribe retire issue-3#2"),
        [(1, "unparsed_instruction"), (2, "unparsed_instruction")]
    );
}

#[test]
fn forget_takes_a_printed_session_prefix_before_an_entry_id() {
    let session = |id: &str| Settle::ForgetSession(id.parse().unwrap());
    // The first group of a UUID, as a table prints it, with a trailing stop.
    assert_eq!(
        settles("#scribe forget 7c2b9d14."),
        [Settle::ForgetSessionDotted(
            "7c2b9d14.".parse().unwrap(),
            "7c2b9d14".parse().unwrap()
        )]
    );
    assert_eq!(settles("#scribe forget 7c2b"), [session("7c2b")]);
    // A longer prefix that ends in digits would read as an entry id.
    for prefix in [
        "7c2b9d14-1234",
        "7c2b9d14-8e5f",
        "7c2b9d14-8e5f-4a3b-1234",
        "7c2b9d14-8e5f-4a3b-b1c6-2026",
    ] {
        assert_eq!(
            settles(&format!("#scribe forget {prefix}")),
            [session(prefix)]
        );
    }
    // Entry ids keep their meaning, and retire never takes a session.
    assert_eq!(
        settles("#scribe forget preferences-12"),
        [Settle::Forget(
            EntryId::try_from(String::from("preferences-12")).unwrap()
        )]
    );
    assert_eq!(
        settles("#scribe forget beef-12"),
        [Settle::Forget(
            EntryId::try_from(String::from("beef-12")).unwrap()
        )]
    );
    // Too short, not hex, or not shaped like a UUID cut short.
    assert_eq!(
        parse(
            "#scribe forget 7c2\n#scribe forget zzzzzzzz\n#scribe forget 7c2b9d14-\n#scribe forget 7c2b9d14-8e5f1\n#scribe retire 7c2b9d14"
        ),
        [
            (1, "unparsed_instruction"),
            (2, "unparsed_instruction"),
            (3, "unparsed_instruction"),
            (4, "unparsed_instruction"),
            (5, "unparsed_instruction"),
        ]
    );
}

#[test]
fn forget_takes_the_table_prefix_of_a_numeric_prefixed_session_id() {
    // The store's ShortIds regression proves this provider id displays as
    // this selector; the typed marker must preserve it as a session id.
    let selector = "s-100000-";
    assert_eq!(
        settles(&format!("#scribe forget {selector}")),
        [Settle::ForgetSession(selector.parse().unwrap())]
    );
}

#[test]
fn forget_takes_a_session_as_s_n_or_its_uuid_before_an_entry_id() {
    let session = |id: &str| Settle::ForgetSession(id.parse().unwrap());
    assert_eq!(settles("#scribe forget s-12"), [session("s-12")]);
    // A UUID whose last group is all digits would read as an entry id.
    let uuid = "7c2b9d14-8e5f-4a3b-b1c6-202611220930";
    assert_eq!(
        settles(&format!("#scribe forget {uuid}.")),
        [Settle::ForgetSessionDotted(
            format!("{uuid}.").parse().unwrap(),
            uuid.parse().unwrap()
        )]
    );
    assert_eq!(
        settles("#scribe forget preferences-4"),
        [Settle::Forget(
            EntryId::try_from(String::from("preferences-4")).unwrap()
        )]
    );
    // Numeric-prefixed entry ids retain their meaning when they overlap the
    // shape of a provider session id.
    assert_eq!(
        settles("#scribe forget s-100-1"),
        [Settle::Forget(entry("s-100-1"))]
    );
    // Retire takes entries only, and `s-012` does not round-trip.
    assert_eq!(
        parse("#scribe retire 7c2b9d14-8e5f-4a3b-b1c6-2f9e8d7a6b02\n#scribe forget s-012"),
        [(1, "unparsed_instruction"), (2, "unparsed_instruction")]
    );
}

// --- marker detection (§14.1) ---------------------------------------------

#[test]
fn a_marker_inside_a_sentence_is_found_with_its_line_and_hint() {
    let marks = annotation::marks("Context first.\nWe squash agent PRs #scribe preferences #merge");
    assert_eq!(marks.len(), 1);
    let mark = &marks[0];
    assert_eq!((mark.number, mark.line), (1, 2));
    assert_eq!(mark.said, "We squash agent PRs #scribe preferences #merge");
    assert_eq!(mark.word.as_deref(), Some("preferences"));
    assert_eq!(mark.topics.as_slice()[0].as_str(), "merge");
    assert!(!mark.global && mark.problem.is_none());
    let tags = TagTable::defaults();
    assert_eq!(
        mark.hint(&tags).map(ToString::to_string).as_deref(),
        Some("preferences")
    );
}

#[test]
fn a_marker_at_the_end_or_before_a_colon_or_bracketed_is_a_marker() {
    for text in [
        "keep updates short #scribe",
        "keep updates short #scribe: please",
        "keep updates short (#scribe)",
        "keep updates short #scribe.",
        "keep updates short (#scribe preferences), always",
        "#scribe/global keep updates short",
    ] {
        assert_eq!(annotation::marks(text).len(), 1, "{text}");
    }
    let global = annotation::marks("keep updates short #scribe/global");
    assert!(global[0].global, "{global:?}");
}

#[test]
fn a_global_opener_takes_sentence_punctuation() {
    for text in [
        "keep tabs on this #scribe/global.",
        "#scribe/global, idea: x",
        "(keep tabs on this #scribe/global)",
        "keep tabs on this #scribe/global!",
    ] {
        let marks = annotation::marks(text);
        assert_eq!(marks.len(), 1, "{text}");
        assert!(marks[0].global, "{text}: {marks:?}");
        assert_eq!(marks[0].problem, None, "{text}");
    }
    let bad = annotation::marks("keep tabs #scribe/globals.");
    assert_eq!(bad[0].problem, Some(MarkProblem::BadOpener), "{bad:?}");
}

#[test]
fn a_stray_quote_or_backtick_does_not_hide_a_marker_after_it() {
    for text in [
        "a 12\" pipe, remember #scribe idea",
        "a “stray opener, remember #scribe idea",
        "a stray ` tick, remember #scribe idea",
        "\"quoted\" then a 12\" pipe #scribe",
    ] {
        assert_eq!(annotation::marks(text).len(), 1, "{text}");
    }
    // A paired span still hides its mention, before or after the stray.
    assert!(annotation::marks("a 12\" pipe and `#scribe` in code").is_empty());
    assert!(annotation::marks("he wrote \"#scribe\" there, 12\" pipe").is_empty());
}

#[test]
fn a_mention_writes_nothing() {
    for text in [
        "the `#scribe` marker is neat",
        "he wrote \"#scribe\" there",
        "he wrote “#scribe” there",
        "```\nsome #scribe here\n```",
        "> quoted #scribe here",
        "    indented #scribe code",
        "#scribe approve p-4",
        "#scribe forget preferences-2",
        "foo#scribe and #scribes",
    ] {
        assert!(annotation::marks(text).is_empty(), "{text}");
    }
    // Text he pastes is his: a marker in it marks the turn.
    assert_eq!(
        annotation::marks("<pasted_content>\npasted #scribe here\n</pasted_content>").len(),
        1
    );
}

#[test]
fn a_settling_verb_a_bad_opener_and_a_fourth_marker_are_refused_before_any_call() {
    let settle = annotation::marks("ok then #scribe approve p-1");
    assert_eq!(settle[0].problem, Some(MarkProblem::Settling));
    assert_eq!(MarkProblem::Settling.code(), "unparsed_instruction");
    let opener = annotation::marks("ok then #scribe/team do it");
    assert_eq!(opener[0].problem, Some(MarkProblem::BadOpener));
    let four = annotation::marks("a #scribe b #scribe c #scribe d #scribe");
    assert_eq!(four.len(), 4);
    assert!(four[..3].iter().all(|mark| mark.problem.is_none()));
    assert_eq!(four[3].problem, Some(MarkProblem::TooMany));
    assert_eq!(MarkProblem::TooMany.code(), "too_many_marks");
}

/// The text of each plain line of `prompt`, tags cut away.
fn plain(prompt: &str) -> Vec<String> {
    capture::plain_lines(prompt)
        .into_iter()
        .map(|(_, line)| line.into_owned())
        .collect()
}

#[test]
fn only_the_harness_paste_wrappers_are_cut_and_typed_look_alikes_stay() {
    // A longer tag name, or a closing tag with no block open, is typed text.
    for text in [
        "see </pasted_content_examples> for that",
        "the </pasted_content> tag closes a block",
        "<pasted_content_examples> and </pasted_content_examples>",
        "an opening <pasted_contents> look-alike",
    ] {
        assert_eq!(plain(text), [text], "{text}");
    }
    // A wrapper with surrounding prose on one line leaves both and the paste.
    assert_eq!(
        plain("before <pasted_content id=\"7\">middle</pasted_content id=\"7\"> after"),
        ["before middle after"]
    );
    assert_eq!(
        plain("a <pasted_content>b</pasted_content> c <pasted_content>d</pasted_content> e"),
        ["a b c d e"]
    );
    // A multi-line block keeps its lines; the tag-only lines go.
    assert_eq!(
        plain("one\n<pasted_content id=\"1\">\ntwo\nthree</pasted_content id=\"1\">\nfour"),
        ["one", "two", "three", "four"]
    );
    // A block left open runs on; a closing look-alike after it closes it.
    assert_eq!(plain("<pasted_content>\ntwo\nthree"), ["two", "three"]);
}

#[test]
fn paste_tag_only_lines_match_plain_line_fence_filtering() {
    let prompt = concat!(
        "before\n<pasted_content>\noutside\n</pasted_content>\n",
        "```\n<pasted_content>\ninside\n</pasted_content>\n```\nafter"
    );

    assert_eq!(plain(prompt), ["before", "outside", "after"]);
    assert_eq!(capture::paste_tag_only_lines(prompt), [2, 4]);
}

#[test]
fn a_mixed_inline_wrapper_leaves_no_markup_and_its_marker_marks() {
    let text = "keep <pasted_content>#scribe idea: x</pasted_content> going";
    assert_eq!(plain(text), ["keep #scribe idea: x going"]);
    assert_eq!(annotation::marks(text).len(), 1);
    // Fenced and quoted mentions of a wrapper stay excluded.
    for text in [
        "```\n<pasted_content>#scribe approve p-1</pasted_content>\n```",
        "> <pasted_content>#scribe approve p-1</pasted_content>",
    ] {
        assert!(capture::lines(text).is_empty(), "{text}");
        assert!(annotation::marks(text).is_empty(), "{text}");
    }
}
