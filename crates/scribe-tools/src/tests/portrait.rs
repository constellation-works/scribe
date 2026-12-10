use std::collections::BTreeSet;
use time::macros::{date, datetime};
use time::{Duration, OffsetDateTime};

use crate::portrait::{
    Candidate, FLOOR, Header, LINE_CHARS, MAX_LINES, MAX_MESSAGES, MAX_SAMPLE_CHARS,
    PORTRAIT_CHARS, PortraitAnswer, PortraitLine, PortraitRefusal, PortraitWindow,
    REPLY_TAIL_CHARS, SampleRef, Tally, check, cites_in, draw, prepare, render, reply_tail,
    typed_chars, window_start,
};

const START: OffsetDateTime = datetime!(2026-06-01 09:00 UTC);

fn candidate(index: usize, text: &str, reply: &str) -> Candidate {
    Candidate {
        session: format!("s{}", index % 7),
        message: format!("m{index:05}"),
        at: START + Duration::minutes(i64::try_from(index).unwrap()),
        text: text.to_owned(),
        reply: reply.to_owned(),
    }
}

fn candidates(count: usize, chars: usize) -> Vec<Candidate> {
    (0..count)
        .map(|index| candidate(index, &"x".repeat(chars), "the agent asked a question"))
        .collect()
}

fn window() -> PortraitWindow {
    PortraitWindow {
        from: String::from("2026-06-13"),
        to: String::from("2026-12-10"),
    }
}

fn refs(count: usize) -> Vec<SampleRef> {
    (1..=count)
        .map(|count| SampleRef {
            number: count,
            session: format!("s{count}"),
            message: format!("m{count}"),
        })
        .collect()
}

fn line(text: &str, cites: &[i64]) -> PortraitLine {
    PortraitLine {
        text: text.to_owned(),
        cites: cites.to_vec(),
    }
}

fn answer(portrait: &str, lines: Vec<PortraitLine>) -> PortraitAnswer {
    PortraitAnswer {
        portrait: portrait.to_owned(),
        lines,
    }
}

fn never_masks(_: &str) -> bool {
    false
}

#[test]
fn a_draw_keeps_at_most_the_message_cap_in_date_order() {
    let drawn = draw(candidates(MAX_MESSAGES + 300, 30), 7);
    assert_eq!(drawn.len(), MAX_MESSAGES);
    assert!(drawn.windows(2).all(|pair| pair[0].at <= pair[1].at));
    let distinct: BTreeSet<&str> = drawn
        .iter()
        .map(|candidate| candidate.message.as_str())
        .collect();
    assert_eq!(distinct.len(), MAX_MESSAGES, "no message is drawn twice");
}

#[test]
fn a_draw_stops_before_the_character_cap() {
    let drawn = draw(candidates(MAX_MESSAGES, 480), 11);
    let chars: usize = drawn
        .iter()
        .map(|candidate| candidate.text.chars().count() + candidate.reply.chars().count())
        .sum();
    assert!(chars <= MAX_SAMPLE_CHARS, "{chars}");
    assert!(drawn.len() < MAX_MESSAGES);
    assert!(
        chars + 480 + 26 > MAX_SAMPLE_CHARS,
        "it stops only at the cap"
    );
}

#[test]
fn a_draw_takes_everything_when_it_fits_and_is_fixed_by_its_seed() {
    let all = draw(candidates(250, 40), 3);
    assert_eq!(all.len(), 250);
    let big = candidates(MAX_MESSAGES * 2, 40);
    assert_eq!(draw(big.clone(), 5), draw(big.clone(), 5));
    assert_ne!(
        draw(big.clone(), 5),
        draw(big, 6),
        "another seed draws another sample"
    );
}

#[test]
fn a_draw_reaches_every_part_of_the_window() {
    let drawn = draw(candidates(MAX_MESSAGES * 3, 30), 42);
    let early = drawn
        .iter()
        .filter(|candidate| candidate.message.as_str() < "m01000")
        .count();
    let late = drawn
        .iter()
        .filter(|candidate| candidate.message.as_str() >= "m02000")
        .count();
    assert!(early > 200 && late > 200, "early {early}, late {late}");
}

#[test]
fn a_reply_tail_is_its_last_characters_on_one_line() {
    let long = format!("{}\n\nend of   the reply", "a".repeat(400));
    let tail = reply_tail(&long);
    assert_eq!(tail.chars().count(), REPLY_TAIL_CHARS);
    assert!(tail.ends_with("end of the reply"));
    assert_eq!(reply_tail("  short\nreply "), "short reply");
}

#[test]
fn a_message_length_ignores_surrounding_whitespace_and_the_window_is_180_days() {
    assert_eq!(typed_chars("  yes please  \n"), 10);
    assert_eq!(typed_chars("héllo"), 5);
    assert_eq!(window_start(date!(2026 - 12 - 10)), date!(2026 - 06 - 13));
}

#[test]
fn under_the_floor_there_is_no_sample_and_the_summary_says_so() {
    let tally = Tally {
        eligible: FLOOR - 1,
        too_short: 40,
        no_reply: 3,
    };
    let prepared = prepare(window(), tally, &[]);
    assert!(prepared.too_little);
    assert_eq!(prepared.sample, None);
    assert_eq!(prepared.count, 0);
    assert!(prepared.refs.is_empty());
    assert!(
        prepared
            .summary
            .starts_with("too little to read: 199 messages")
    );
    assert!(prepared.summary.ends_with("nothing written"));
}

#[test]
fn a_sample_opens_with_the_short_share_and_numbers_its_messages_in_order() {
    let sample = vec![
        candidate(0, "  please keep the old name  ", "shall I rename it?"),
        candidate(1, "no, stop and ask first", "I will now delete the branch"),
    ];
    let tally = Tally {
        eligible: FLOOR + 50,
        too_short: 50,
        no_reply: 9,
    };
    let prepared = prepare(window(), tally, &sample);
    assert!(!prepared.too_little);
    assert_eq!(prepared.count, 2);
    let text = prepared.sample.expect("a sample");
    assert_eq!(
        text,
        "Left out as too short (under 20 characters): 17% of the 300 messages \
         that otherwise qualify.\n\
         \n[1] 2026-06-01\nagent: …shall I rename it?\nuser: please keep the old name\n\
         \n[2] 2026-06-01\nagent: …I will now delete the branch\nuser: no, stop and ask first\n"
    );
    assert_eq!(prepared.refs[1].number, 2);
    assert_eq!(prepared.refs[1].message, "m00001");
    assert!(prepared.summary.contains("9 left out for no reply"));
}

#[test]
fn citations_are_bracketed_numbers_and_other_brackets_are_text() {
    assert_eq!(
        cites_in("a [1] b [2, #3] c [x] d [] e [4-5] f [ 6 ]"),
        [1, 2, 3, 6]
    );
    assert_eq!(cites_in("unclosed [7"), Vec::<i64>::new());
}

#[test]
fn a_well_formed_answer_passes() {
    let good = answer(
        "## Decisions\nThe user decides fast [1, 2] and often [3].",
        vec![line("Ask before deleting anything.", &[1, 2, 3])],
    );
    assert_eq!(check(&good, 3, &never_masks), Ok(()));
}

#[test]
fn a_citation_outside_the_sample_is_unknown() {
    let lines = vec![line("Ask first.", &[1, 2, 3])];
    for portrait in ["claim [4]", "claim [0]", "claim [99999999999999999999]"] {
        let bad = answer(portrait, lines.clone());
        assert_eq!(
            check(&bad, 3, &never_masks),
            Err(PortraitRefusal::UnknownCite),
            "{portrait}"
        );
    }
    let bad = answer("claim [1]", vec![line("Ask first.", &[1, 2, 9])]);
    assert_eq!(
        check(&bad, 3, &never_masks),
        Err(PortraitRefusal::UnknownCite)
    );
}

#[test]
fn a_line_on_fewer_than_three_messages_is_thin() {
    let bad = answer("claim [1]", vec![line("Ask first.", &[1, 1, 2])]);
    assert_eq!(check(&bad, 3, &never_masks), Err(PortraitRefusal::ThinLine));
    let cited_in_text = answer("claim [1]", vec![line("Ask first [3].", &[1, 2])]);
    assert_eq!(check(&cited_in_text, 3, &never_masks), Ok(()));
}

#[test]
fn an_answer_out_of_shape_is_refused() {
    let ok_line = line("Ask first.", &[1, 2, 3]);
    let cases = [
        answer("   ", vec![]),
        answer(&"p".repeat(PORTRAIT_CHARS + 1), vec![]),
        answer("claim", vec![ok_line.clone(); MAX_LINES + 1]),
        answer("claim", vec![line(&"l".repeat(LINE_CHARS + 1), &[1, 2, 3])]),
        answer("claim", vec![line(" ", &[1, 2, 3])]),
    ];
    for bad in cases {
        assert_eq!(check(&bad, 3, &never_masks), Err(PortraitRefusal::Shape));
    }
    let at_the_caps = answer(&"p".repeat(PORTRAIT_CHARS), vec![ok_line; MAX_LINES]);
    assert_eq!(check(&at_the_caps, 3, &never_masks), Ok(()));
}

#[test]
fn sensitive_text_is_refused_wherever_it_is() {
    let lines = vec![line("Ask first.", &[1, 2, 3])];
    let masked = answer("the key is sk-secret", lines.clone());
    assert_eq!(
        check(&masked, 3, &|text: &str| text.contains("sk-secret")),
        Err(PortraitRefusal::Sensitive)
    );
    let money = answer("claim", vec![line("Mind their bank account.", &[1, 2, 3])]);
    assert_eq!(
        check(&money, 3, &never_masks),
        Err(PortraitRefusal::Sensitive)
    );
    let event = answer("The user had a diagnosis [1].", lines);
    assert_eq!(
        check(&event, 3, &never_masks),
        Err(PortraitRefusal::Sensitive)
    );
}

#[test]
fn each_refusal_has_its_code_and_a_correction_naming_it() {
    for (refusal, code) in [
        (PortraitRefusal::UnknownCite, "portrait_unknown_cite"),
        (PortraitRefusal::ThinLine, "portrait_thin_line"),
        (PortraitRefusal::Shape, "portrait_shape"),
        (PortraitRefusal::Sensitive, "portrait_sensitive"),
    ] {
        assert_eq!(refusal.code(), code);
        assert!(refusal.correction().contains(code));
    }
}

#[test]
fn the_file_has_its_header_the_portrait_and_the_lines_with_references() {
    let header = Header {
        date: date!(2026 - 12 - 10),
        window: window(),
        count: 3,
        no_reply: 2,
        model: String::from("claude-sonnet-5-5"),
    };
    let checked = answer(
        "## Decisions\nThe user decides fast [1, #2].\n",
        vec![line("Ask  before\ndeleting.", &[1, 2, 3])],
    );
    assert_eq!(
        render(&header, &checked, &refs(3)),
        "# Portrait\n\n\
         - date: 2026-12-10\n\
         - window: 2026-06-13 to 2026-12-10\n\
         - messages read: 3\n\
         - left out for no reply: 2\n\
         - model: claude-sonnet-5-5\n\n\
         ## Decisions\nThe user decides fast [session:s1 message:m1; session:s2 message:m2].\n\n\
         ## Lines\n\n\
         - Ask before deleting. \
         [session:s1 message:m1; session:s2 message:m2; session:s3 message:m3]\n"
    );
}
