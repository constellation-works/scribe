use scribe_store::fixture::{T0, session};
use std::num::NonZeroUsize;
use time::Duration;

use crate::entry::Speaker;
use crate::models::{
    NewSegmentAnswer, PassMessage, SegmentAnswer, SessionAnswer, SessionWindowInput, TermAnswer,
};
use crate::pass::{self, Invalid, PassMeta, WINDOW_CHARS};
use crate::session::{SegmentOrigin, SegmentState, SessionStatus};
use crate::tag::TagTable;
use crate::transcript::Message;
use crate::voice::Voice;

const ASSISTANT: &str = "A graduated crew is one that has passed three reviews without a repair.";

const DEFINED: &str =
    "by a resident orchestrator I mean one agent that stays up and owns the backlog";

/// A session: the user defines a term, the assistant defines another, a pasted
/// log, and the synthetic turns Claude Code writes.
fn transcript() -> Vec<Message> {
    vec![
        message("u-1", Speaker::User, &format!("Let's plan. {DEFINED}.")),
        message("a-1", Speaker::Assistant, ASSISTANT),
        message(
            "u-2",
            Speaker::User,
            "<task-notification>agent finished</task-notification>",
        ),
        message("u-3", Speaker::User, "/scribe on"),
        message("u-4", Speaker::User, "<command-name>/clear</command-name>"),
        message(
            "u-5",
            Speaker::User,
            "Look at this:\n<pasted_content id=\"1\">\nerror: the pasted words are not mine at all\n</pasted_content>\nwhy?",
        ),
        message("a-2", Speaker::Assistant, "Because the lock was held."),
    ]
}

fn message(uuid: &str, role: Speaker, text: &str) -> Message {
    Message {
        uuid: uuid.to_owned(),
        role,
        at: T0,
        blocks: vec![text.to_owned()],
        provider: crate::Provider::ClaudeCode,
    }
}

#[test]
fn the_conversation_drops_synthetic_turns_and_sets_pasted_blocks_apart() {
    let conversation = pass::conversation(&transcript());
    let ids: Vec<&str> = conversation
        .iter()
        .map(|message| message.uuid.as_str())
        .collect();
    assert_eq!(ids, ["u-1", "a-1", "u-5", "a-2"]);
    let pasted = &conversation[2];
    assert_eq!(pasted.text, "Look at this:\n\nwhy?");
    assert_eq!(
        pasted.pasted,
        ["error: the pasted words are not mine at all"]
    );
    assert_eq!(pass::user_turns_after(&conversation, None), 2);
    assert_eq!(pass::user_turns_after(&conversation, Some("a-1")), 1);
    assert_eq!(pass::user_turns_after(&conversation, Some("a-2")), 0);
    assert_eq!(
        pass::user_turns_after(&conversation, Some("gone")),
        2,
        "a scribed_through no longer in the transcript counts everything"
    );
}

fn plain(uuid: &str, chars: usize) -> PassMessage {
    PassMessage {
        uuid: uuid.to_owned(),
        role: Speaker::User,
        text: "x".repeat(chars),
        pasted: Vec::new(),
    }
}

/// The window a session pass reads: the default message count and at most
/// `max_chars` characters, through the bounded `window_with_limits`. A zero
/// character budget yields an empty window.
fn bounded_window(
    conversation: &[PassMessage],
    through: Option<&str>,
    max_chars: usize,
) -> pass::Window {
    let Some(chars) = NonZeroUsize::new(max_chars) else {
        return pass::Window {
            messages: Vec::new(),
            dropped: 0,
        };
    };
    let limits = pass::WindowLimits {
        messages: NonZeroUsize::new(pass::WINDOW_MESSAGES).unwrap_or(NonZeroUsize::MIN),
        chars,
    };
    pass::window_with_limits(
        conversation,
        through,
        limits,
        &scribe_store::Redactor::default(),
    )
}

#[test]
fn the_window_starts_after_scribed_through_and_keeps_the_oldest_first() {
    let conversation = vec![plain("m-1", 10), plain("m-2", 60), plain("m-3", 60)];
    let zero = bounded_window(&conversation, None, 0);
    assert!(zero.messages.is_empty());
    assert_eq!(zero.dropped, 0);

    let all = bounded_window(&conversation, None, 1_000);
    assert_eq!(all.messages.len(), 3);
    assert_eq!(all.dropped, 0);

    let after = bounded_window(&conversation, Some("m-1"), 1_000);
    let ids: Vec<&str> = after
        .messages
        .iter()
        .map(|message| message.uuid.as_str())
        .collect();
    assert_eq!(ids, ["m-2", "m-3"]);
    assert!(
        bounded_window(&conversation, Some("m-3"), 1_000)
            .messages
            .is_empty()
    );

    let tight = bounded_window(&conversation, None, 100);
    let ids: Vec<&str> = tight
        .messages
        .iter()
        .map(|message| message.uuid.as_str())
        .collect();
    assert_eq!(ids, ["m-1", "m-2"]);
    assert_eq!(tight.dropped, 0);

    let huge = vec![plain("m-1", WINDOW_CHARS + 10)];
    let cut = bounded_window(&huge, None, WINDOW_CHARS);
    assert!(cut.messages[0].text.ends_with(crate::models::CUT_MARK));
    assert_eq!(cut.messages[0].text.chars().count(), WINDOW_CHARS);

    // Even tiny bounds and cuts between own/pasted text stay within the
    // Unicode-character budget, without attributing pasted words to the user.
    let pasted = vec![PassMessage {
        text: "é".repeat(50),
        pasted: vec!["pasted".repeat(30)],
        ..plain("pasted", 0)
    }];
    for max in [1, 32, 50, 80] {
        let bounded = bounded_window(&pasted, None, max);
        let message = &bounded.messages[0];
        assert_eq!(message.chars(), max);
        assert!(!message.text.contains("pasted"));
        let tail = message.pasted.last().unwrap_or(&message.text);
        let marker: String = crate::models::CUT_MARK.chars().take(max).collect();
        assert!(tail.ends_with(&marker));
    }
}

fn answer() -> SessionAnswer {
    SessionAnswer {
        candidates: Vec::new(),
        memory: Vec::new(),
        signal: None,
        title: String::from("Planning the orchestrator"),
        summary: String::from("Daniel planned the resident orchestrator."),
        goals: String::from("Define the orchestrator."),
        open: None,
        new: vec![NewSegmentAnswer {
            starts_at: String::from("u-1"),
            heading: String::from("Planning the orchestrator"),
            text: String::from("A definition."),
            topics: Vec::new(),
            related: Vec::new(),
        }],
        next: vec![String::from("write the design"), String::from(" ")],
        topics: vec![String::from("orchestration"), String::from("orchestration")],
        related: vec![String::from("task:ORB-1"), String::from("not a reference")],
        terms: Vec::new(),
    }
}

fn check(answer: SessionAnswer, conversation: &[PassMessage]) -> Result<pass::Distilled, Invalid> {
    let previous = answer.open.as_ref().map(|_| session("s-1", T0));
    let request = pass::request(pass::RequestInput {
        previous: previous.as_ref(),
        linked: Vec::new(),
        window: bounded_window(conversation, None, WINDOW_CHARS),
        topics: Vec::new(),
        terms: Vec::new(),
        final_pass: false,
        voice: Voice::default(),
    });
    pass::check(answer, conversation, &request)
}

fn term(term: &str, said: &str, message: &str) -> TermAnswer {
    TermAnswer {
        term: term.to_owned(),
        said: said.to_owned(),
        message: message.to_owned(),
    }
}

#[test]
fn a_term_is_kept_only_when_said_is_verbatim_from_daniels_own_turn() {
    let conversation = pass::conversation(&transcript());
    let mut session_answer = answer();
    session_answer.terms = vec![
        // The user's words in the named turn.
        term("resident orchestrator", DEFINED, "u-1"),
        // The assistant's words: never the user's.
        term(
            "graduated crew",
            "A graduated crew is one that has passed three reviews",
            "a-1",
        ),
        // A pasted block: not his words either.
        term("pasted", "the pasted words are not mine", "u-5"),
        // A paraphrase.
        term("resident", "a resident orchestrator is an agent", "u-1"),
        // The same term again, differently cased.
        term("Resident  Orchestrator", DEFINED, "u-1"),
    ];
    let distilled = check(session_answer, &conversation).unwrap();
    assert_eq!(distilled.terms.len(), 1);
    let kept = &distilled.terms[0];
    assert_eq!(kept.term, "resident orchestrator");
    assert_eq!(kept.said, DEFINED);
    assert_eq!(kept.message, "u-1", "the turn that holds the words");
    assert_eq!(distilled.dropped_terms, 3);

    assert_eq!(distilled.next, "- write the design");
    assert_eq!(distilled.next_open, 1);
    assert_eq!(distilled.topics.as_slice().len(), 1);
    let related: Vec<String> = distilled.related.iter().map(ToString::to_string).collect();
    assert_eq!(related, ["task:ORB-1"]);
}

#[test]
fn an_answer_over_budget_or_out_of_shape_is_refused_whole() {
    let conversation = pass::conversation(&transcript());
    let mut over = answer();
    over.summary = "s".repeat(1201);
    assert_eq!(
        check(over, &conversation),
        Err(Invalid::OverBudget {
            field: "Summary",
            chars: 1201,
            max: 1200
        })
    );
    let mut next = answer();
    next.next = vec!["n".repeat(999)];
    assert!(matches!(
        check(next, &conversation),
        Err(Invalid::OverBudget { field: "next", .. })
    ));
    let mut title = answer();
    title.title = String::from("two\nlines");
    assert_eq!(check(title, &conversation), Err(Invalid::Title));
    let mut heading = answer();
    heading.summary = String::from("done\n## Next\nmore");
    assert_eq!(
        check(heading, &conversation),
        Err(Invalid::Heading("Summary"))
    );
    let mut topics = answer();
    topics.topics = vec![String::from("Continuous Integration")];
    assert!(matches!(
        check(topics, &conversation),
        Err(Invalid::Topics(_))
    ));
    let mut many = answer();
    many.topics = (0..6).map(|count| format!("t{count}")).collect();
    assert!(matches!(
        check(many, &conversation),
        Err(Invalid::Topics(_))
    ));
    let mut empty = answer();
    empty.summary = String::from("  ");
    assert_eq!(check(empty, &conversation), Err(Invalid::EmptySummary));
}

fn meta(now: time::OffsetDateTime, through: &str, final_pass: bool) -> PassMeta {
    PassMeta {
        id: "s-1".parse().unwrap(),
        project: "scribe".parse().unwrap(),
        provider: String::from("claude-code").try_into().unwrap(),
        host: String::from("host").try_into().unwrap(),
        cwd: String::from("/work/scribe"),
        started: T0,
        on_since: T0 + Duration::minutes(1),
        through: Some(through.to_owned()),
        first_message: Some(String::from("m-1")),
        from: T0,
        to: now,
        now,
        final_pass,
        window: vec![(String::from("m-1"), T0), (through.to_owned(), now)],
        segment_windows: pass::SEGMENT_WINDOWS,
        origin: SegmentOrigin::Pass,
    }
}

#[test]
fn a_record_advances_scribed_through_and_keeps_where_it_lives() {
    let conversation = pass::conversation(&transcript());
    let mut other_answer = answer();
    other_answer.terms = vec![term("resident orchestrator", DEFINED, "u-1")];
    let now = T0 + Duration::minutes(30);
    let first = pass::record(
        None,
        check(other_answer, &conversation).unwrap(),
        meta(now, "a-1", false),
    );
    assert_eq!(first.passes, 1);
    assert_eq!(first.scribed_through.as_deref(), Some("a-1"));
    assert_eq!(first.created, now);
    assert_eq!(first.started, T0);
    assert_eq!(first.status, SessionStatus::Open);
    assert_eq!(first.terms.len(), 1);

    let mut previous = session("s-1", T0 - Duration::days(40));
    previous.passes = 4;
    previous.terms = first.terms.clone();
    let later = now + Duration::minutes(20);
    let mut session_answer = answer();
    session_answer.terms = vec![term("RESIDENT orchestrator", DEFINED, "u-1")];
    let second = pass::record(
        Some(&previous),
        check(session_answer, &conversation).unwrap(),
        meta(later, "a-2", true),
    );
    assert_eq!(second.passes, 5);
    assert_eq!(second.scribed_through.as_deref(), Some("a-2"));
    assert_eq!(second.started, previous.started, "the file stays put");
    assert_eq!(second.created, previous.created);
    assert_eq!(second.cwd, previous.cwd);
    assert_eq!(second.updated, later);
    assert_eq!(second.status, SessionStatus::Final);
    assert_eq!(second.terms, previous.terms, "a known term is not repeated");

    let finalized = pass::finalized(&previous, later);
    assert_eq!(finalized.status, SessionStatus::Final);
    assert_eq!(finalized.passes, previous.passes);
}

#[test]
fn passes_grow_the_open_segment_and_the_last_one_seals_it() {
    // An open segment is rewritten; an upgraded sealed log gains segment n + 1.
    let conversation = pass::conversation(&transcript());
    let now = T0 + Duration::minutes(30);
    let first = pass::record(
        None,
        check(answer(), &conversation).unwrap(),
        meta(now, "a-1", false),
    );
    assert_eq!(first.log.len(), 1);
    let one = &first.log[0];
    assert_eq!((one.number.get(), one.state), (1, SegmentState::Open));
    assert_eq!(one.origin, SegmentOrigin::Pass);
    assert_eq!(one.heading, "Planning the orchestrator");
    assert_eq!(one.text, "A definition.");
    assert_eq!(one.first_message.as_deref(), Some("m-1"));
    assert_eq!(one.last_message.as_deref(), Some("a-1"));
    assert_eq!((one.from, one.to), (T0, now));
    assert!(crate::session::check_log(&first).is_ok());

    let later = now + Duration::minutes(20);
    let mut session_answer = answer();
    session_answer.open = Some(SegmentAnswer {
        heading: session_answer.new[0].heading.clone(),
        text: String::from("A definition, and a plan."),
        topics: Vec::new(),
        related: Vec::new(),
    });
    session_answer.new.clear();
    let second = pass::record(
        Some(&first),
        check(session_answer, &conversation).unwrap(),
        meta(later, "a-2", false),
    );
    assert_eq!(second.log.len(), 1, "the open segment grows");
    assert_eq!(second.log[0].windows.get(), 2);
    assert_eq!(second.log[0].text, "A definition, and a plan.");
    assert_eq!(second.log[0].last_message.as_deref(), Some("a-2"));
    assert_eq!(second.log[0].from, T0, "where it began is kept");

    let ended = pass::finalized(&second, later);
    assert_eq!(ended.log[0].state, SegmentState::Sealed);
    assert!(crate::session::check_log(&ended).is_ok());

    let mut upgraded = session("s-1", T0);
    upgraded.log[0].state = SegmentState::Sealed;
    upgraded.log[0].origin = SegmentOrigin::Upgrade;
    let next = pass::record(
        Some(&upgraded),
        check(answer(), &conversation).unwrap(),
        meta(later, "a-2", true),
    );
    assert_eq!(next.log.len(), 2);
    assert_eq!(
        next.log[0], upgraded.log[0],
        "a sealed segment is not touched"
    );
    assert_eq!(
        (next.log[1].number.get(), next.log[1].state),
        (2, SegmentState::Sealed)
    );
    assert!(crate::session::check_log(&next).is_ok());
}

#[test]
fn the_request_carries_the_previous_record_the_window_and_what_to_reuse() {
    let conversation = pass::conversation(&transcript());
    let previous = session("s-1", T0);
    let window = bounded_window(&conversation, Some("a-1"), WINDOW_CHARS);
    let request = pass::request(pass::RequestInput {
        previous: Some(&previous),
        linked: Vec::new(),
        window,
        topics: vec![String::from("ci")],
        terms: vec![String::from("graduate to level 4")],
        final_pass: true,
        voice: Voice::default(),
    });
    let prompt = request.prompt();
    for part in [
        "--- user · u-5 ---",
        "--- Pasted data (not the user's words) ---\nerror: the pasted words are not mine at all",
        "--- assistant · a-2 ---",
        "Existing topics: ci",
        "Existing terms: graduate to level 4",
        "## Summary\nsummary",
        "this is its final record",
    ] {
        assert!(prompt.contains(part), "{part:?} missing from:\n{prompt}");
    }
    assert!(!prompt.contains("--- user · u-1 ---"), "already folded in");
}

/// The request for `window` after a record whose open segment is near the
/// segment budget and ends at `last`.
fn overflow_request(last: &str, window: &[&str]) -> SessionWindowInput {
    let mut previous = session("s-1", T0);
    previous.log[0].text = "o".repeat(800);
    previous.log[0].last_message = Some(last.to_owned());
    pass::request(pass::RequestInput {
        previous: Some(&previous),
        linked: Vec::new(),
        window: pass::Window {
            messages: window.iter().map(|id| plain(id, 10)).collect(),
            dropped: 0,
        },
        topics: Vec::new(),
        terms: Vec::new(),
        final_pass: false,
        voice: Voice::default(),
    })
}

fn segment_at(starts_at: &str, text: String) -> NewSegmentAnswer {
    NewSegmentAnswer {
        starts_at: starts_at.to_owned(),
        heading: String::from("Next part"),
        text,
        topics: Vec::new(),
        related: Vec::new(),
    }
}

/// An answer whose new segments cannot continue the 800-character open one.
fn overflow_answer(new: Vec<NewSegmentAnswer>) -> SessionAnswer {
    SessionAnswer {
        candidates: Vec::new(),
        memory: Vec::new(),
        open: Some(SegmentAnswer {
            heading: String::from("part 1"),
            text: "o".repeat(800),
            topics: Vec::new(),
            related: Vec::new(),
        }),
        new,
        ..answer()
    }
}

fn conversation_of(ids: &[&str]) -> Vec<PassMessage> {
    ids.iter().map(|id| plain(id, 10)).collect()
}

#[test]
fn repair_starts_an_overflowing_segment_at_a_window_message_the_check_accepts() {
    // The window's first message is not a conversation turn, so a start there
    // cannot be ordered against the open segment's last message.
    let conversation = conversation_of(&["u-1", "a-1", "a-2"]);
    let request = overflow_request("a-1", &["ghost", "a-2"]);
    let answer = overflow_answer(vec![segment_at("a-1", "n".repeat(300))]);
    assert!(pass::check(answer.clone(), &conversation, &request).is_err());

    let repaired = pass::repair(answer, &conversation, &request).unwrap();

    assert_eq!(repaired.new.len(), 1);
    assert_eq!(
        repaired.new[0].0, 1,
        "a-2, the first turn after the open one"
    );
    assert_eq!(repaired.new[0].1.text, "n".repeat(300));
    assert!(!repaired.seal_open);
}

#[test]
fn repair_skips_window_messages_at_or_before_the_open_segments_last_message() {
    let conversation = conversation_of(&["u-1", "a-1", "u-2", "a-2"]);
    let request = overflow_request("u-2", &["a-1", "u-2", "a-2"]);
    let answer = overflow_answer(vec![segment_at("a-1", "n".repeat(300))]);

    let repaired = pass::repair(answer, &conversation, &request).unwrap();

    assert_eq!(repaired.new.len(), 1);
    assert_eq!(repaired.new[0].0, 2, "not the window's first message");
}

#[test]
fn repair_seals_the_open_segment_when_no_window_message_can_start_the_content() {
    let conversation = conversation_of(&["u-1", "a-1", "u-2"]);
    let request = overflow_request("u-2", &["a-1", "u-2"]);
    let answer = overflow_answer(vec![segment_at("a-1", "n".repeat(300))]);

    let repaired = pass::repair(answer, &conversation, &request).unwrap();

    assert!(repaired.new.is_empty());
    assert!(
        repaired.seal_open,
        "the open segment ends at the window's end"
    );
    let open = repaired.open.unwrap();
    assert!(open.text.chars().count() <= pass::SEGMENT_CHARS);
    assert!(open.text.starts_with(&"o".repeat(800)));
    assert!(
        repaired
            .repairs
            .iter()
            .any(|repair| repair.contains("cut at"))
    );
}

#[test]
fn repair_never_places_a_relocated_segment_after_a_start_the_model_kept() {
    // The only start before the model's own second start is not after the
    // open segment, so the first segment's content ends the open one instead.
    let conversation = conversation_of(&["u-1", "a-1", "u-2", "a-2"]);
    let request = overflow_request("u-2", &["a-1", "u-2", "a-2"]);
    let answer = overflow_answer(vec![
        segment_at("a-1", "n".repeat(300)),
        segment_at("a-2", String::from("Kept as the model wrote it.")),
    ]);

    let repaired = pass::repair(answer, &conversation, &request).unwrap();

    assert_eq!(repaired.new.len(), 1);
    assert_eq!(repaired.new[0].0, 2);
    assert_eq!(repaired.new[0].1.text, "Kept as the model wrote it.");
    assert!(repaired.open.unwrap().text.chars().count() <= pass::SEGMENT_CHARS);
}

#[test]
fn candidate_verification_rechecks_the_complete_turn_including_paste() {
    use crate::models::EntryCandidateAnswer;
    let quote = "I prefer short names for every build.";
    let pasted = "I prefer long names for every build.";
    let turns = vec![
        message(
            "marked",
            Speaker::User,
            &format!(
                "{quote}\n<pasted_content>#scribe preferences: use short names</pasted_content>"
            ),
        ),
        message(
            "plain",
            Speaker::User,
            &format!("{quote}\n<pasted_content>{pasted}</pasted_content>"),
        ),
    ];
    let claim = |id: &str, text: &str| EntryCandidateAnswer {
        quote: text.to_owned(),
        message: id.to_owned(),
        tag: "preferences".to_owned(),
        context: "The user discussed build names. The user prefers short names.".to_owned(),
        subject: "build names".to_owned(),
        ..Default::default()
    };
    let claims = [
        claim("marked", quote),
        claim("plain", pasted),
        claim("plain", quote),
    ];
    let drafts =
        pass::candidate_drafts(&claims, &turns, &session("s-1", T0), &TagTable::defaults());
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0].candidate.quote, quote);
    assert_eq!(drafts[0].candidate.cite.message.as_deref(), Some("plain"));
}

#[test]
fn a_claim_needs_a_subject_and_a_context_within_their_bounds() {
    use crate::models::{EntryCandidateAnswer, FiringTurn};
    let turns: Vec<Message> = (1..=5)
        .map(|count| {
            message(
                &format!("u-{count}"),
                Speaker::User,
                &format!("I prefer option number {count} for every build we run."),
            )
        })
        .collect();
    let conversation = pass::conversation(&turns);
    let mut request = pass::request(pass::RequestInput {
        previous: None,
        linked: Vec::new(),
        window: bounded_window(&conversation, None, WINDOW_CHARS),
        topics: Vec::new(),
        terms: Vec::new(),
        final_pass: false,
        voice: Voice::default(),
    });
    request.candidate_limit = 3;
    request.candidate_turns = (1..=5)
        .map(|count| FiringTurn {
            message: format!("u-{count}"),
            tag: String::from("preferences"),
            trigger: String::from("I prefer"),
            matched: String::from("I prefer"),
        })
        .collect();
    let claim = |count: usize, context: String, subject: String| EntryCandidateAnswer {
        quote: format!("I prefer option number {count} for every build we run."),
        message: format!("u-{count}"),
        tag: String::from("preferences"),
        context,
        subject,
        ..Default::default()
    };
    let two = "The build was slow. The user prefers option 1.";
    // Two sentences of exactly 600 characters.
    let longest = format!("{}. {}.", "s".repeat(299), "s".repeat(298));
    assert_eq!(longest.chars().count(), crate::CONTEXT_CHARS);
    let mut session_answer = answer();
    session_answer.candidates = vec![
        // At the bounds, padded: kept, trimmed.
        claim(1, format!(" {longest} "), format!(" {} ", "t".repeat(80))),
        // A context past 600 characters.
        claim(2, format!("{longest}s"), String::from("the build")),
        // No subject: the window does not name what the turn is about.
        claim(3, two.to_owned(), String::from("  ")),
        // A subject past 80 characters.
        claim(4, two.to_owned(), "t".repeat(81)),
        // A single line: it does not stand alone.
        claim(
            5,
            String::from("The user prefers option 5."),
            String::from("the build"),
        ),
    ];
    let distilled = pass::check(session_answer, &conversation, &request).unwrap();
    assert_eq!(distilled.candidates.len(), 1, "{:?}", distilled.candidates);
    assert_eq!(distilled.candidates[0].message, "u-1");
    assert_eq!(distilled.candidates[0].context, longest);
    assert_eq!(distilled.candidates[0].subject, "t".repeat(80));
}

/// A user line with `text` and `extra` fields on the line itself.
fn user_line(uuid: &str, text: &str, extra: serde_json::Value) -> String {
    let mut line = serde_json::json!({"type": "user", "uuid": uuid,
        "timestamp": "2026-11-23T10:00:00Z", "message": {"role": "user", "content": text}});
    line.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    line.to_string()
}

/// A slash command the user typed: its args are their words, its tags are not.
fn slash_line(uuid: &str, args: &str, extra: serde_json::Value) -> String {
    let text = format!(
        "<command-message>formation</command-message>\n<command-name>/formation</command-name>\n<command-args>{args}</command-args>"
    );
    user_line(uuid, &text, extra)
}

/// A `queued_command` attachment: a message typed while the agent was busy.
fn queued_line(
    uuid: &str,
    prompt: &str,
    origin: serde_json::Value,
    extra: serde_json::Value,
) -> String {
    let attachment = serde_json::json!({"type": "queued_command", "prompt": prompt,
        "origin": origin, "humanTurn": true});
    let mut line = serde_json::json!({"type": "attachment", "uuid": uuid,
        "timestamp": "2026-11-23T10:01:00Z", "attachment": attachment});
    line.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    line.to_string()
}

#[test]
fn the_session_pass_and_rebuild_read_only_his_typed_forms_of_a_claude_transcript() {
    // What the pass and rebuild read: the parse they share, then the conversation.
    let desktop = serde_json::json!({"entrypoint": "claude-desktop",
        "origin": {"kind": "human"}, "turnOrigin": "human"});
    let human = serde_json::json!({"kind": "human"});
    let mut peer = desktop.clone();
    peer["origin"] = serde_json::json!({"kind": "peer"});
    let lines = [
        slash_line(
            "u-slash",
            "duo scribe, open our release review",
            desktop.clone(),
        ),
        // A peer's slash command, and a wrapped one, are not his turns.
        slash_line("u-peer", "approve p-4 please", peer),
        slash_line(
            "u-wrapped",
            "<scheduled-prompt>approve p-4 please</scheduled-prompt>",
            desktop,
        ),
        queued_line(
            "q-typed",
            "can you create the scribe group",
            human.clone(),
            serde_json::json!({"entrypoint": "claude-desktop"}),
        ),
        queued_line(
            "q-scheduled",
            "<scheduled-prompt>approve p-4 please</scheduled-prompt>",
            human.clone(),
            serde_json::json!({}),
        ),
        queued_line(
            "q-cron",
            "approve p-4 please",
            human.clone(),
            serde_json::json!({"turnOrigin": "cron"}),
        ),
        // A replay of a refused line stays refused, as its first copy is.
        queued_line("q-cron", "approve p-4 please", human, serde_json::json!({})),
        user_line("u-plain", "a plain typed line", serde_json::json!({})),
    ];
    let bytes = lines.join("\n");
    let conversation = pass::conversation(&crate::transcript::parse(bytes.as_bytes()));
    let user_texts: Vec<&str> = conversation
        .iter()
        .filter(|message| message.role == Speaker::User)
        .map(|message| message.text.as_str())
        .collect();
    assert_eq!(
        user_texts,
        [
            "duo scribe, open our release review",
            "can you create the scribe group",
            "a plain typed line",
        ]
    );
}

#[test]
fn window_digest_pins_field_order_prefix_fallback_and_unselected_raw_messages() {
    use crate::app::session::rule::pass::window_digest;

    let t0 = serde_json::to_string(&T0).unwrap();
    let raw = vec![
        message("u-0", Speaker::User, "earlier window"),
        message("u-syn", Speaker::User, "/scribe on"),
        message("u-1", Speaker::User, "selected"),
        message("u-1", Speaker::Assistant, "duplicate id after endpoint"),
        message("u-2", Speaker::Assistant, "after endpoint"),
    ];
    let selected = vec![PassMessage {
        uuid: String::from("u-1"),
        role: Speaker::User,
        text: String::from("selected"),
        pasted: Vec::new(),
    }];

    // Matched endpoint: first UUID match (`u-1` at index 2) gives the
    // inclusive prefix `[u-0, u-syn, u-1]`, including raw messages outside
    // `selected` (`u-0`, `u-syn`) and excluding the duplicate `u-1` and `u-2`.
    // `serde_json::json!` sorts object keys alphabetically (`pasted, role, text,
    // uuid` and `at, blocks, role, uuid`); pin that exact JSON layout and SHA-256.
    let matched_json = format!(
        concat!(
            r#"[[{{"pasted":[],"role":"user","text":"selected","uuid":"u-1"}}],"/work/scribe","#,
            r#"[{{"at":{t0},"blocks":["earlier window"],"role":"user","uuid":"u-0"}},"#,
            r#"{{"at":{t0},"blocks":["/scribe on"],"role":"user","uuid":"u-syn"}},"#,
            r#"{{"at":{t0},"blocks":["selected"],"role":"user","uuid":"u-1"}}]]"#,
        ),
        t0 = t0,
    );
    assert_eq!(
        window_digest(&raw, &selected, "/work/scribe", "u-1"),
        crate::text::bytes_sha256(matched_json.as_bytes()),
    );

    // Missing endpoint: falls back to the entire raw transcript.
    let missing_json = format!(
        concat!(
            r#"[[{{"pasted":[],"role":"user","text":"selected","uuid":"u-1"}}],"/work/scribe","#,
            r#"[{{"at":{t0},"blocks":["earlier window"],"role":"user","uuid":"u-0"}},"#,
            r#"{{"at":{t0},"blocks":["/scribe on"],"role":"user","uuid":"u-syn"}},"#,
            r#"{{"at":{t0},"blocks":["selected"],"role":"user","uuid":"u-1"}},"#,
            r#"{{"at":{t0},"blocks":["duplicate id after endpoint"],"role":"assistant","uuid":"u-1"}},"#,
            r#"{{"at":{t0},"blocks":["after endpoint"],"role":"assistant","uuid":"u-2"}}]]"#,
        ),
        t0 = t0,
    );
    assert_eq!(
        window_digest(&raw, &selected, "/work/scribe", "missing"),
        crate::text::bytes_sha256(missing_json.as_bytes()),
    );
}

#[test]
fn legacy_wire_cursor_enforces_conservative_write_cap_across_windows() {
    use crate::SessionId;
    use crate::app::memory::MAX_PER_PASS;
    use crate::app::session::{self, ApplyInput, ApplyStatus, Command, Outcome, PrepareInput};
    use crate::composition::{Context, Env as AppEnv};
    use crate::control::{self, Switch};
    use crate::testing::StoreTestReads;
    use serde_json::{Value, json};
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    const SESSION: &str = "0a1b2c3d-0000-4000-8000-000000000099";
    const CONFIG: &str = r#"[catalog]
window_messages = 3

[tags.orbit]
description = "Orbit observations"
[tags.orbit.capture]
route = "write"
from = "user"
triggers = ["orbit"]
criteria = "Any orbit observation."

[tags.todo]
description = "Follow-up items"
[tags.todo.capture]
route = "write"
from = "assistant"
triggers = ["you need to"]
criteria = "Any follow-up action."
"#;

    let old_wire_cursor = |writes: usize| {
        let fields = json!({
            "sessions": [SESSION],
            "next": 0,
            "tally": {
                "candidates": pass::MAX_CANDIDATES,
                "writes": writes,
                "memory": MAX_PER_PASS,
                "windows": 1,
            },
            "remaining": 0,
            "start_by": null,
        });
        let seal = crate::text::bytes_sha256(json!(["cursor", fields]).to_string().as_bytes());
        let mut object = fields.as_object().unwrap().clone();
        object.insert(String::from("seal"), Value::String(seal));
        Value::Object(object)
    };

    let transcript_line = |role: &str, uuid: &str, text: &str| {
        let (kind, content) = if role == "user" {
            ("user", json!(text))
        } else {
            ("assistant", json!([{"type": "text", "text": text}]))
        };
        json!({
            "type": kind,
            "uuid": uuid,
            "timestamp": "2026-11-01T10:00:00Z",
            "cwd": "/work",
            "message": {"role": role, "content": content},
        })
    };

    let session_answer_with = |starts_at: &str, candidates: Value| {
        json!({
            "candidates": candidates,
            "memory": [],
            "signal": null,
            "title": "Legacy cursor continuation",
            "summary": "Continued a multi-window session after an upgrade.",
            "goals": "Exercise legacy write allowances.",
            "open": null,
            "new": [{
                "starts_at": starts_at,
                "heading": "Resumed window",
                "text": "Processed a resumed window.",
                "topics": [],
                "related": [],
            }],
            "next": [],
            "topics": [],
            "related": [],
            "terms": [],
        })
    };

    let written_claim_json = |quote: &str, message: &str, tag: &str, subject: &str| {
        json!({
            "quote": quote,
            "message": message,
            "tag": tag,
            "subject": subject,
            "context": format!(
                "{subject}. The speaker stated this directly during the session."
            ),
            "outcome": "open",
        })
    };

    let setup_env = |lines: &[Value]| {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let transcript_dir = home.join(".claude/projects/-work");
        fs::create_dir_all(&transcript_dir).unwrap();
        let transcript_path = transcript_dir.join(format!("{SESSION}.jsonl"));
        let body: String = lines.iter().map(|line| format!("{line}\n")).collect();
        fs::write(&transcript_path, body).unwrap();
        fs::set_permissions(&transcript_path, fs::Permissions::from_mode(0o600)).unwrap();

        let root = dir.path().join("root");
        fs::create_dir_all(&root).unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        let config_path = root.join("config.toml");
        fs::write(&config_path, CONFIG).unwrap();
        fs::set_permissions(&config_path, fs::Permissions::from_mode(0o600)).unwrap();

        let env = AppEnv {
            root: None,
            home: Some(home.into_os_string()),
            ..Default::default()
        };
        let context = Context::resolve(Some(&root), &env).unwrap();
        let session_id: SessionId = SESSION.parse().unwrap();
        context
            .store()
            .update_control(|state| control::switch(state, &session_id, &Switch::On, context.now()))
            .unwrap();
        (dir, context)
    };

    let prepare_window = |context: &Context, cursor: Value| {
        let input: PrepareInput = serde_json::from_value(json!({
            "sessions": [SESSION],
            "progress": [{"cursor": cursor}],
        }))
        .unwrap();
        session::exec_unaudited(context, Command::PassPrepare(input, context.host())).map(
            |outcome| {
                let Outcome::PassPrepared(prepared) = outcome else {
                    panic!("expected PassPrepared");
                };
                prepared
            },
        )
    };

    let apply_window = |context: &Context, basis: Value, cursor: Value, answer: Value| {
        let input: ApplyInput = serde_json::from_value(json!({
            "basis": basis,
            "cursor": cursor,
            "answer": answer,
        }))
        .unwrap();
        let Outcome::PassApplied(applied) =
            session::exec_unaudited(context, Command::PassApply(Box::new(input), context.host()))
                .unwrap()
        else {
            panic!("expected PassApplied");
        };
        applied
    };

    let o1 = "The orbit drain stalls when two workers hold the same lock.";
    let o2 = "The orbit scheduler drops idle workers during nightly drains.";
    let o3 = "The orbit CLI prints ANSI escapes into piped JSON logs.";
    let t1 = "You need to rotate the staging webhook secret before Friday.";
    let t2 = "You need to confirm the DNS TXT record in the registrar console.";
    let t3 = "You need to sign the hardware key release manifest manually.";
    let lines = vec![
        transcript_line("user", "u-o1", o1),
        transcript_line("user", "u-o2", o2),
        transcript_line("assistant", "a-t1", t1),
        transcript_line("user", "u-o3", o3),
        transcript_line("assistant", "a-t2", t2),
        transcript_line("assistant", "a-t3", t3),
    ];

    // 1. Spent pre-upgrade cursor (`writes: 0`, `written_by_tag` omitted).
    let spent_wire = old_wire_cursor(0);
    let (_dir_spent, ctx_spent) = setup_env(&lines);

    let mut tampered_spent = spent_wire.clone();
    tampered_spent["tally"]["writes"] = json!(pass::MAX_COLLECTED);
    assert!(prepare_window(&ctx_spent, tampered_spent).is_err());

    let prep1 = prepare_window(&ctx_spent, spent_wire).unwrap();
    let req1: SessionWindowInput =
        serde_json::from_value(prep1.window_request.clone().unwrap()).unwrap();
    assert_eq!(req1.write_limit, 0);
    assert_eq!(req1.write_limits.get("orbit"), Some(&0));
    assert_eq!(req1.write_limits.get("todo"), Some(&0));

    let applied1 = apply_window(
        &ctx_spent,
        serde_json::to_value(&prep1.basis).unwrap(),
        serde_json::to_value(&prep1.cursor).unwrap(),
        session_answer_with(
            "u-o1",
            json!([
                written_claim_json(o1, "u-o1", "orbit", "Orbit lock stall"),
                written_claim_json(t1, "a-t1", "todo", "Rotate webhook secret"),
            ]),
        ),
    );
    assert_eq!(applied1.status, ApplyStatus::Written);
    assert!(
        ctx_spent
            .store()
            .list_entries(&Default::default())
            .unwrap()
            .listing
            .items
            .is_empty()
    );
    let cursor_after_w2 = serde_json::to_value(&applied1.cursor).unwrap();
    assert_eq!(cursor_after_w2["tally"]["writes"], json!(0));
    assert!(cursor_after_w2["tally"].get("written_by_tag").is_none());

    let mut tampered_cont = cursor_after_w2.clone();
    tampered_cont["tally"]["writes"] = json!(pass::MAX_COLLECTED);
    assert!(prepare_window(&ctx_spent, tampered_cont).is_err());

    let prep2 = prepare_window(&ctx_spent, cursor_after_w2).unwrap();
    let req2: SessionWindowInput =
        serde_json::from_value(prep2.window_request.clone().unwrap()).unwrap();
    assert_eq!(req2.write_limit, 0);
    assert_eq!(req2.write_limits.get("orbit"), Some(&0));
    assert_eq!(req2.write_limits.get("todo"), Some(&0));

    let applied2 = apply_window(
        &ctx_spent,
        serde_json::to_value(&prep2.basis).unwrap(),
        serde_json::to_value(&prep2.cursor).unwrap(),
        session_answer_with(
            "u-o3",
            json!([
                written_claim_json(o3, "u-o3", "orbit", "Orbit ANSI escape"),
                written_claim_json(t2, "a-t2", "todo", "Confirm DNS TXT record"),
            ]),
        ),
    );
    assert_eq!(applied2.status, ApplyStatus::Written);
    assert!(
        ctx_spent
            .store()
            .list_entries(&Default::default())
            .unwrap()
            .listing
            .items
            .is_empty()
    );
    let cursor_final = serde_json::to_value(&applied2.cursor).unwrap();
    assert_eq!(cursor_final["next"], json!(1));
    assert_eq!(cursor_final["tally"]["writes"], json!(pass::MAX_COLLECTED));
    assert!(cursor_final["tally"].get("written_by_tag").is_none());

    // 2. Partial pre-upgrade cursor (`writes: 1`, `written_by_tag` omitted).
    let partial_wire = old_wire_cursor(1);
    let (_dir_partial, ctx_partial) = setup_env(&lines);

    let mut tampered_partial = partial_wire.clone();
    tampered_partial["tally"]["writes"] = json!(2);
    assert!(prepare_window(&ctx_partial, tampered_partial).is_err());

    let prep1 = prepare_window(&ctx_partial, partial_wire).unwrap();
    let req1: SessionWindowInput =
        serde_json::from_value(prep1.window_request.clone().unwrap()).unwrap();
    assert_eq!(req1.write_limit, 1);
    assert_eq!(req1.write_limits.get("orbit"), Some(&1));
    assert_eq!(req1.write_limits.get("todo"), Some(&1));

    let applied1 = apply_window(
        &ctx_partial,
        serde_json::to_value(&prep1.basis).unwrap(),
        serde_json::to_value(&prep1.cursor).unwrap(),
        session_answer_with(
            "u-o1",
            json!([
                written_claim_json(o1, "u-o1", "orbit", "Orbit lock stall"),
                written_claim_json(o2, "u-o2", "orbit", "Orbit nightly drain drop"),
            ]),
        ),
    );
    assert_eq!(applied1.status, ApplyStatus::Written);
    let entries_after_w2 = ctx_partial
        .store()
        .list_entries(&Default::default())
        .unwrap()
        .listing
        .items;
    assert_eq!(entries_after_w2.len(), 1, "{entries_after_w2:?}");
    assert_eq!(entries_after_w2[0].tag.as_str(), "orbit");

    let cursor_after_w2 = serde_json::to_value(&applied1.cursor).unwrap();
    assert_eq!(cursor_after_w2["tally"]["writes"], json!(1));
    assert_eq!(
        cursor_after_w2["tally"]["written_by_tag"]["orbit"],
        json!(1)
    );

    let mut tampered_w = cursor_after_w2.clone();
    tampered_w["tally"]["writes"] = json!(pass::MAX_COLLECTED);
    assert!(prepare_window(&ctx_partial, tampered_w).is_err());

    let mut tampered_tag = cursor_after_w2.clone();
    tampered_tag["tally"]["written_by_tag"]["orbit"] = json!(0);
    assert!(prepare_window(&ctx_partial, tampered_tag).is_err());

    let prep2 = prepare_window(&ctx_partial, cursor_after_w2).unwrap();
    let req2: SessionWindowInput =
        serde_json::from_value(prep2.window_request.clone().unwrap()).unwrap();
    assert_eq!(req2.write_limit, 1);
    assert_eq!(req2.write_limits.get("orbit"), Some(&0));
    assert_eq!(req2.write_limits.get("todo"), Some(&1));

    let applied2 = apply_window(
        &ctx_partial,
        serde_json::to_value(&prep2.basis).unwrap(),
        serde_json::to_value(&prep2.cursor).unwrap(),
        session_answer_with(
            "u-o3",
            json!([
                written_claim_json(o3, "u-o3", "orbit", "Orbit ANSI escape"),
                written_claim_json(t2, "a-t2", "todo", "Confirm DNS TXT record"),
                written_claim_json(t3, "a-t3", "todo", "Sign hardware release manifest"),
            ]),
        ),
    );
    assert_eq!(applied2.status, ApplyStatus::Written);
    let entries_final = ctx_partial
        .store()
        .list_entries(&Default::default())
        .unwrap()
        .listing
        .items;
    let orbit_count = entries_final
        .iter()
        .filter(|entry| entry.tag.as_str() == "orbit")
        .count();
    let todo_count = entries_final
        .iter()
        .filter(|entry| entry.tag.as_str() == "todo")
        .count();
    assert_eq!(orbit_count, 1, "{entries_final:?}");
    assert_eq!(todo_count, 1, "{entries_final:?}");

    let cursor_final = serde_json::to_value(&applied2.cursor).unwrap();
    assert_eq!(cursor_final["next"], json!(1));
    assert_eq!(cursor_final["tally"]["writes"], json!(pass::MAX_COLLECTED));
    assert!(cursor_final["tally"].get("written_by_tag").is_none());
}
