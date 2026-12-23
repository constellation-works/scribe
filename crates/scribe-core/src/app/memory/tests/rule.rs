use scribe_store::fixture::T0;
use scribe_store::testing::redact::SECRET;
use std::collections::BTreeSet;
use time::Date;
use time::macros::date;

use crate::Redactor;
use crate::entry::Speaker;
use crate::memory::{
    self, Checked, Draft, ElementKind, Guard, Milestone, NowItem, NowKind, PassChange, Pending,
    ProfileView, Refusal, profile,
};
use crate::models::{MemoryAnswer, PassMessage};
use crate::session::SessionId;

const TURN: &str = "My sister's wedding is on december 12 and I'm still on the seating.";

const QUOTE: &str = "My sister's wedding is on december 12";

fn user(uuid: &str, text: &str) -> PassMessage {
    PassMessage {
        uuid: uuid.to_owned(),
        role: Speaker::User,
        text: text.to_owned(),
        pasted: Vec::new(),
    }
}

fn element(kind: &str, title: &str, quote: &str) -> MemoryAnswer {
    MemoryAnswer {
        kind: kind.to_owned(),
        title: title.to_owned(),
        text: format!("{title}, as the user said."),
        quote: quote.to_owned(),
        message: String::from("u-1"),
        owner: String::from("user"),
        ..MemoryAnswer::default()
    }
}

fn never_masks(_: &str) -> bool {
    false
}

fn unsent(_: &str) -> Option<time::OffsetDateTime> {
    None
}

/// [`memory::check`] with no turn times and no known names.
fn check(
    answers: &[MemoryAnswer],
    messages: &[PassMessage],
    slots: usize,
    masks: &dyn Fn(&str) -> bool,
) -> memory::CheckReport {
    memory::check(answers, messages, slots, masks, &unsent, &Guard::default())
}

/// [`memory::plan`] with no known names, each candidate's turn an ordinary
/// one ([`TURN`]).
fn plan(
    drafts: &[Draft],
    now: &[NowItem],
    milestones: &[Milestone],
    pending: &[Pending],
    session: &SessionId,
) -> (Vec<PassChange>, Vec<Refusal>) {
    let turns: Vec<(String, String)> = pending
        .iter()
        .map(|pending| (pending.message.clone(), TURN.to_owned()))
        .collect();
    memory::plan(
        drafts,
        now,
        milestones,
        pending,
        session,
        &Guard::default(),
        &turns,
    )
}

fn check_one(answer: MemoryAnswer, turn: &str) -> Result<Checked, Refusal> {
    let report = check(&[answer], &[user("u-1", turn)], 3, &never_masks);
    assert_eq!(report.used, 1);
    match (report.checked.into_iter().next(), report.refused.first()) {
        (Some(checked), None) => Ok(checked),
        (None, Some(refusal)) => Err(*refusal),
        other => panic!("one outcome expected, got {other:?}"),
    }
}

fn session(count: u8) -> SessionId {
    format!("0b8ef4a6-0c6a-4d77-9c41-6a4f7b2c1d1{count}")
        .parse()
        .unwrap()
}

#[test]
fn a_verbatim_quote_of_the_users_turn_passes_and_anything_else_is_unverified() {
    let ok = check_one(element("now", "Sister's wedding", QUOTE), TURN).unwrap();
    assert_eq!(ok.kind, ElementKind::Now);
    assert_eq!(ok.now_kind, NowKind::Plan);
    assert_eq!(
        check_one(
            element("now", "Sister's wedding", "My brother's wedding"),
            TURN
        ),
        Err(Refusal::Unverified)
    );
    let mut other_turn = element("now", "Sister's wedding", QUOTE);
    other_turn.message = String::from("u-2");
    assert_eq!(check_one(other_turn, TURN), Err(Refusal::Unverified));
}

#[test]
fn shape_finance_and_mood_refuse_before_the_write() {
    assert_eq!(
        check_one(element("working", "Sister's wedding", QUOTE), TURN),
        Err(Refusal::Invalid)
    );
    assert_eq!(
        check_one(element("now", "", QUOTE), TURN),
        Err(Refusal::Invalid)
    );
    let mut kind = element("now", "Sister's wedding", QUOTE);
    kind.now_kind = Some(String::from("whim"));
    assert_eq!(check_one(kind, TURN), Err(Refusal::Invalid));
    let money = "I need to pay the mortgage by december 3";
    assert_eq!(
        check_one(element("now", "Pay the mortgage", money), money),
        Err(Refusal::Sensitive)
    );
    let mut mood = element("now", "Sister's wedding", QUOTE);
    mood.text = String::from("The user is anxious about their sister's wedding.");
    assert_eq!(check_one(mood, TURN), Err(Refusal::Inferred));
    let report = check(
        &[element("now", "Sister's wedding", QUOTE)],
        &[user("u-1", TURN)],
        3,
        &|text: &str| text.contains("wedding"),
    );
    assert_eq!(report.refused, [Refusal::Sensitive]);
}

#[test]
fn slots_bound_the_elements_taken() {
    let answers = vec![element("now", "Sister's wedding", QUOTE); 5];
    let report = check(
        &answers,
        &[user("u-1", TURN)],
        memory::MAX_PER_PASS,
        &never_masks,
    );
    assert_eq!(report.used, 3);
    assert_eq!(report.checked.len(), 3);
}

fn draft(kind: ElementKind, title: &str, date: Option<Date>, turn: &str) -> Draft {
    Draft {
        checked: Checked {
            kind,
            title: title.to_owned(),
            text: format!("{title}, as the user said."),
            quote: turn.to_owned(),
            message: String::from("u-1"),
            date: date.map(crate::record::nullable_date::format),
            now_kind: NowKind::Event,
            update: None,
            completes: None,
            outcome: None,
        },
        date,
        turn: turn.to_owned(),
        at: T0,
    }
}

#[test]
fn a_dated_now_element_writes_a_file_by_stem_and_an_undated_one_is_kept_pending() {
    let session_id = session(1);
    let dated = draft(
        ElementKind::Now,
        "Sister's wedding",
        Some(date!(2026 - 12 - 12)),
        TURN,
    );
    let undated = draft(ElementKind::Now, "Book the venue", None, TURN);
    let (changes, refused) = plan(&[dated, undated.clone()], &[], &[], &[], &session_id);
    assert!(refused.is_empty());
    let PassChange::Now(item, cites) = &changes[0] else {
        panic!("a now file first, got {changes:?}")
    };
    assert_eq!(cites, &[(session_id.clone(), String::from("u-1"))]);
    assert_eq!(item.stem.as_str(), "2026-12-12-sister-s-wedding");
    assert_eq!(item.sources, std::slice::from_ref(&session_id));
    assert!(
        matches!(&changes[1], PassChange::AddPending { subject, .. } if subject == "Book the venue")
    );
    // The same subject again adds nothing.
    let pending = vec![Pending {
        id: 4,
        session: session_id.clone(),
        message: String::from("u-1"),
        subject: String::from("Book the venue"),
        text: String::from("The user has to book the venue."),
    }];
    let (changes, _) = plan(&[undated], &[], &[], &pending, &session_id);
    assert!(changes.is_empty());
}

#[test]
fn a_dated_completion_drops_its_candidate_and_names_its_session() {
    let first = session(1);
    let second = session(2);
    let pending = vec![Pending {
        id: 4,
        session: first.clone(),
        message: String::from("u-1"),
        subject: String::from("Book the venue"),
        text: String::from("The user has to book the venue."),
    }];
    let mut done = draft(
        ElementKind::Now,
        "Book the venue",
        Some(date!(2026 - 12 - 12)),
        TURN,
    );
    done.checked.completes = Some(4);
    // The candidate belongs to another session: unknown here.
    let (_, refused) = plan(std::slice::from_ref(&done), &[], &[], &pending, &second);
    assert_eq!(refused, [Refusal::Unknown]);
    let (changes, refused) = plan(&[done], &[], &[], &pending, &first);
    assert!(refused.is_empty());
    assert_eq!(changes[0], PassChange::DropPending(4));
    let PassChange::Now(item, cites) = &changes[1] else {
        panic!("a now file, got {changes:?}")
    };
    assert_eq!(item.sources, std::slice::from_ref(&first));
    // It cites the dating turn and the candidate's own turn.
    assert_eq!(cites.len(), 2);
    let mut undated = draft(ElementKind::Now, "Book the venue", None, TURN);
    undated.checked.completes = Some(4);
    assert_eq!(
        plan(&[undated], &[], &[], &pending, &first).1,
        [Refusal::Undated]
    );
}

#[test]
fn pending_holds_at_most_five_per_session() {
    let session_id = session(1);
    let pending: Vec<Pending> = (1..=5)
        .map(|id| Pending {
            id,
            session: session_id.clone(),
            message: String::from("u-1"),
            subject: format!("subject {id}"),
            text: String::from("the user"),
        })
        .collect();
    let sixth = draft(ElementKind::Now, "subject 6", None, TURN);
    assert_eq!(
        plan(&[sixth], &[], &[], &pending, &session_id).1,
        [Refusal::PendingFull]
    );
}

#[test]
fn a_milestone_needs_a_date_and_a_turn_that_calls_it_one() {
    let id = session(1);
    let plain = "We shipped the release on november 20 at last.";
    let said = "We shipped the release on november 20, a big day for me.";
    let day = Some(date!(2026 - 11 - 20));
    assert_eq!(
        plan(
            &[draft(ElementKind::Milestone, "Release shipped", day, plain)],
            &[],
            &[],
            &[],
            &id
        )
        .1,
        [Refusal::NotStated]
    );
    assert_eq!(
        plan(
            &[draft(ElementKind::Milestone, "Release shipped", None, said)],
            &[],
            &[],
            &[],
            &id
        )
        .1,
        [Refusal::Undated]
    );
    let (changes, refused) = plan(
        &[draft(ElementKind::Milestone, "Release shipped", day, said)],
        &[],
        &[],
        &[],
        &id,
    );
    assert!(refused.is_empty());
    assert!(matches!(
        &changes[0],
        PassChange::Milestone(milestone, _)
            if milestone.stem.as_str() == "2026-11-20-release-shipped"
    ));
}

#[test]
fn an_update_rewrites_the_listed_item_in_place_and_an_unlisted_one_is_unknown() {
    let id = session(2);
    let listed = now_item(
        "2026-12-01-hackathon-deadline",
        date!(2026 - 12 - 01),
        "Hackathon deadline",
    );
    let mut moved = draft(
        ElementKind::Now,
        "Hackathon deadline moved",
        Some(date!(2026 - 12 - 12)),
        TURN,
    );
    moved.checked.update = Some(listed.stem.clone());
    let (changes, refused) = plan(
        &[moved.clone()],
        std::slice::from_ref(&listed),
        &[],
        &[],
        &id,
    );
    assert!(refused.is_empty());
    let PassChange::Now(item, _) = &changes[0] else {
        panic!()
    };
    assert_eq!(item.stem, listed.stem);
    assert_eq!(item.date, date!(2026 - 12 - 12));
    assert_eq!(item.sources, [session(1), id.clone()]);
    assert_eq!(plan(&[moved], &[], &[], &[], &id).1, [Refusal::Unknown]);
}

#[test]
fn a_now_item_leaves_fourteen_days_after_its_date() {
    let day = date!(2026 - 12 - 01);
    assert!(!memory::expired(day, date!(2026 - 12 - 15)));
    assert!(memory::expired(day, date!(2026 - 12 - 16)));
}

fn now_item(stem: &str, date: Date, title: &str) -> NowItem {
    NowItem {
        stem: stem.parse().unwrap(),
        date,
        kind: NowKind::Deadline,
        sources: vec![session(1)],
        updated: T0,
        raised: None,
        said: None,
        closed: None,
        title: title.to_owned(),
        text: format!("{title}."),
    }
}

fn milestone(stem: &str, date: Date, title: &str) -> Milestone {
    Milestone {
        stem: stem.parse().unwrap(),
        date,
        sources: vec![session(1)],
        updated: T0,
        title: title.to_owned(),
        text: format!("{title}."),
    }
}

#[test]
fn the_block_prints_profile_now_oldest_first_and_the_last_five_milestones_newest_first() {
    let profile = ProfileView {
        text: profile::template(),
        as_of: Some(date!(2026 - 11 - 24)),
    };
    let now = [
        now_item(
            "2026-12-12-sisters-wedding",
            date!(2026 - 12 - 12),
            "Sister's wedding",
        ),
        now_item(
            "2026-12-01-hackathon-deadline",
            date!(2026 - 12 - 01),
            "Hackathon submission deadline",
        ),
    ];
    let milestones: Vec<Milestone> = (1..=7)
        .map(|other_day| {
            let day = Date::from_calendar_date(2026, time::Month::October, other_day).unwrap();
            milestone(
                &format!("2026-10-0{other_day}-m"),
                day,
                &format!("Milestone {other_day}"),
            )
        })
        .collect();
    let today = date!(2026 - 12 - 02);
    let block = memory::block(Some(&profile), &now, &milestones, today);
    let expected = format!(
        "## Profile (as of 2026-11-24)\n{}\n## Now\n\
         - 2026-12-01-hackathon-deadline · passed 2026-12-01 · Hackathon submission deadline\n\
         - 2026-12-12-sisters-wedding · due 2026-12-12 · Sister's wedding\n\
         ## Milestones\n\
         - 2026-10-07-m · 2026-10-07 · Milestone 7\n\
         - 2026-10-06-m · 2026-10-06 · Milestone 6\n\
         - 2026-10-05-m · 2026-10-05 · Milestone 5\n\
         - 2026-10-04-m · 2026-10-04 · Milestone 4\n\
         - 2026-10-03-m · 2026-10-03 · Milestone 3\n",
        profile::template().trim_end()
    );
    assert_eq!(block, expected);
    assert_eq!(
        memory::block(None, &[], &[], today),
        "## Profile\n(none)\n## Now\n(none)\n## Milestones\n(none)\n"
    );
}

#[test]
fn the_now_window_opens_two_days_before_today_and_never_shows_a_closed_item() {
    let today = date!(2026 - 12 - 10);
    let mut closed = now_item("2026-12-10-closed", today, "Closed");
    closed.closed = Some(memory::NowClosed {
        outcome: memory::CloseOutcome::Happened,
        at: T0,
        session: session(2),
    });
    let now = [
        now_item(
            "2026-12-07-minus-three",
            date!(2026 - 12 - 07),
            "Minus three",
        ),
        now_item("2026-12-08-minus-two", date!(2026 - 12 - 08), "Minus two"),
        now_item("2026-12-09-minus-one", date!(2026 - 12 - 09), "Minus one"),
        now_item("2026-12-10-today", today, "Today"),
        now_item("2026-12-11-tomorrow", date!(2026 - 12 - 11), "Tomorrow"),
        closed,
    ];
    let stems: Vec<&str> = memory::shown_now(&now, today)
        .iter()
        .map(|item| item.stem.as_str())
        .collect();
    assert_eq!(
        stems,
        [
            "2026-12-08-minus-two",
            "2026-12-09-minus-one",
            "2026-12-10-today",
            "2026-12-11-tomorrow"
        ]
    );
    assert_eq!(
        memory::block(None, &now, &[], today),
        "## Profile\n(none)\n## Now\n\
         - 2026-12-08-minus-two · passed 2026-12-08 · Minus two\n\
         - 2026-12-09-minus-one · passed 2026-12-09 · Minus one\n\
         - 2026-12-10-today · due 2026-12-10 · Today\n\
         - 2026-12-11-tomorrow · due 2026-12-11 · Tomorrow\n\
         ## Milestones\n(none)\n"
    );
}

#[test]
fn the_weekly_job_settles_a_closed_item_at_once_and_an_open_one_after_fourteen_days() {
    let today = date!(2026 - 12 - 15);
    let open = now_item("2026-12-01-open", date!(2026 - 12 - 01), "Open");
    assert!(!memory::settles(&open, today));
    assert!(memory::settles(&open, date!(2026 - 12 - 16)));
    let mut closed = now_item("2026-12-14-closed", date!(2026 - 12 - 14), "Closed");
    closed.closed = Some(memory::NowClosed {
        outcome: memory::CloseOutcome::Cancelled,
        at: T0,
        session: session(2),
    });
    assert!(
        memory::settles(&closed, today),
        "closed, though dated yesterday"
    );
}

fn known(ids: &[&str]) -> BTreeSet<String> {
    ids.iter().map(|text| (*text).to_owned()).collect()
}

fn with_section(heading: &str, body: &str) -> String {
    let template = profile::template();
    template.replacen(
        &format!("## {heading}\n"),
        &format!("## {heading}\n{body}\n"),
        1,
    )
}

#[test]
fn a_profile_keeps_its_headings_and_pinned_and_links_only_known_entries() {
    let tags = vec![String::from("preferences")];
    let pinned = with_section("Pinned", "- Call me Daniel.");
    let before = profile::pinned(&pinned).unwrap().to_owned();
    assert_eq!(
        profile::check(&pinned, &before, &tags, &known(&[]), &never_masks),
        Ok(())
    );
    // Pinned changed or dropped.
    assert_eq!(
        profile::check(
            &profile::template(),
            &before,
            &tags,
            &known(&[]),
            &never_masks
        ),
        Err(profile::ProfileRefusal::Pinned)
    );
    // A heading missing.
    let shape = pinned.replacen("## Projects\n", "", 1);
    assert_eq!(
        profile::check(&shape, &before, &tags, &known(&[]), &never_masks),
        Err(profile::ProfileRefusal::Shape)
    );
    let linked = with_section("Projects", "- scribe, see preferences-3.");
    assert_eq!(
        profile::check(&linked, "", &tags, &known(&[]), &never_masks),
        Err(profile::ProfileRefusal::UnknownLink)
    );
    assert_eq!(
        profile::check(&linked, "", &tags, &known(&["preferences-3"]), &never_masks),
        Ok(())
    );
    let long = with_section("Projects", &"x".repeat(profile::PROFILE_CHARS));
    assert_eq!(
        profile::check(&long, "", &tags, &known(&[]), &never_masks),
        Err(profile::ProfileRefusal::TooLong)
    );
    // The gates apply outside Pinned only.
    let money = with_section("Pinned", "- My mortgage is with the credit union.");
    let money_pinned = profile::pinned(&money).unwrap().to_owned();
    assert_eq!(
        profile::check(&money, &money_pinned, &tags, &known(&[]), &never_masks),
        Ok(())
    );
    let money_outside = with_section("Projects", "- Paying the mortgage.");
    assert_eq!(
        profile::check(&money_outside, "", &tags, &known(&[]), &never_masks),
        Err(profile::ProfileRefusal::Sensitive)
    );
}

#[test]
fn the_profile_diff_lists_removed_and_added_lines() {
    assert_eq!(profile::diff("a\nb\nc\n", "a\nc\nd\n"), "- b\n+ d\n");
    assert!(profile::diff("a\n", "a\n").is_empty());
}

/// The model-free guarantee: a listed
/// finance or sensitive-event word and a value the redactor masks are refused
/// model-free, on the element check and on the profile check.
#[test]
fn a_listed_word_or_a_masked_value_is_refused_model_free() {
    let deploy = Redactor::new([(String::from("DEPLOY_KEY"), SECRET.to_owned())]);
    let configured = |text: &str| deploy.mask(text) != text;
    let shaped = |text: &str| Redactor::default().mask(text) != text;
    let token = "ghp_0123456789abcdefghij";
    let refused = |quote: &str, masks: &dyn Fn(&str) -> bool| {
        let mut answer = element("now", "Release", quote);
        answer.text = String::from("The user has a key for the release.");
        memory::check(
            &[answer],
            &[user("u-1", quote)],
            3,
            masks,
            &unsent,
            &Guard::default(),
        )
        .refused
    };
    assert_eq!(
        refused(
            &format!("My deploy key is {SECRET} for the release"),
            &configured
        ),
        [Refusal::Sensitive]
    );
    assert_eq!(
        refused(&format!("My key is {token} for the release"), &shaped),
        [Refusal::Sensitive]
    );
    assert_eq!(
        refused("I need to pay the mortgage by december 3", &never_masks),
        [Refusal::Sensitive]
    );

    let tags = vec![String::from("preferences")];
    let profile_refusal = |body: &str, masks: &dyn Fn(&str) -> bool| {
        profile::check(
            &with_section("Projects", body),
            "",
            &tags,
            &known(&[]),
            masks,
        )
    };
    assert_eq!(
        profile_refusal(&format!("- Deploy key {SECRET}."), &configured),
        Err(profile::ProfileRefusal::Sensitive)
    );
    assert_eq!(
        profile_refusal(&format!("- Key {token}."), &shaped),
        Err(profile::ProfileRefusal::Sensitive)
    );
    assert_eq!(
        profile_refusal("- Recovering after surgery.", &never_masks),
        Err(profile::ProfileRefusal::Sensitive)
    );
    assert_eq!(
        profile_refusal("- Paying the mortgage.", &never_masks),
        Err(profile::ProfileRefusal::Sensitive)
    );
}

/// The limit the archived portrait decision records, which these checks keep:
/// no model-free check reads for a third party's identifying details, or for a
/// health or money detail outside the word lists. A detector that does is a
/// deliberate change, and this test changes with it.
#[test]
fn a_third_party_or_an_unlisted_health_detail_is_not_refused_model_free() {
    let turn = "Priya has asthma, so she cannot take the stairs at the venue.";
    let mut answer = element("now", "Priya's venue access", turn);
    answer.text = String::from("The user's colleague Priya has asthma and needs step-free access.");
    assert!(check_one(answer, turn).is_ok());

    let turn = "I am meeting Priya for coffee.";
    let mut named = element("now", "Coffee with Priya", "I am meeting Priya for coffee");
    named.text = String::from("The user meets Priya for coffee.");
    assert!(check_one(named, turn).is_ok());

    let tags = vec![String::from("preferences")];
    let profile_body = "- Priya has asthma, so she needs step-free access.";
    assert_eq!(
        profile::check(
            &with_section("Projects", profile_body),
            "",
            &tags,
            &known(&[]),
            &never_masks,
        ),
        Ok(())
    );
}

/// One element checked against `turn` sent at `at`, under `guard`.
fn check_at(
    answer: MemoryAnswer,
    turn: &str,
    at: time::OffsetDateTime,
    guard: &Guard,
) -> (Result<Checked, Refusal>, Vec<String>) {
    let sent = |_: &str| Some(at);
    let report = memory::check(
        &[answer],
        &[user("u-1", turn)],
        3,
        &never_masks,
        &sent,
        guard,
    );
    let outcome = match (report.checked.into_iter().next(), report.refused.first()) {
        (Some(checked), None) => Ok(checked),
        (None, Some(refusal)) => Err(*refusal),
        other => panic!("one outcome expected, got {other:?}"),
    };
    (outcome, report.routed)
}

#[test]
fn owner_is_required_and_an_agent_owner_is_an_agent_task() {
    let mut missing = element("now", "Sister's wedding", QUOTE);
    missing.owner = String::new();
    assert_eq!(check_one(missing, TURN), Err(Refusal::Invalid));
    let mut agent = element("now", "Sister's wedding", QUOTE);
    agent.owner = String::from("agent");
    let (outcome, routed) = check_at(agent, TURN, T0, &Guard::default());
    assert_eq!(outcome, Err(Refusal::AgentTask));
    assert_eq!(routed, ["Sister's wedding"]);
    assert!(check_one(element("now", "Sister's wedding", QUOTE), TURN).is_ok());
}

#[test]
fn an_agent_ask_in_the_quote_is_an_agent_task() {
    for (turn, quote) in [
        (
            "Can you ship the release on friday?",
            "Can you ship the release on friday",
        ),
        (
            "Let's prepare the demo for monday.",
            "Let's prepare the demo for monday",
        ),
        (
            "I want you to file it by friday.",
            "I want you to file it by friday",
        ),
        (
            "Go ahead and run the migration tonight.",
            "Go ahead and run the migration tonight",
        ),
    ] {
        assert_eq!(
            check_one(element("now", "Release", quote), turn),
            Err(Refusal::AgentTask),
            "{quote}"
        );
    }
    // "you" alone is no ask.
    let own = "I told you my flight is on friday";
    assert!(check_one(element("now", "Flight", own), own).is_ok());
}

#[test]
fn a_reported_request_in_the_title_or_text_is_an_agent_task() {
    let mut text = element("now", "Release", QUOTE);
    text.text = String::from("The user asked the agent to cut the release.");
    assert_eq!(check_one(text, TURN), Err(Refusal::AgentTask));
    assert_eq!(
        check_one(element("now", "Requested release notes", QUOTE), TURN),
        Err(Refusal::AgentTask)
    );
    let mut plain = element("now", "Sister's wedding", QUOTE);
    plain.text = String::from("The user asked about the seating for the wedding.");
    assert!(check_one(plain, TURN).is_ok());
}

#[test]
fn a_work_reference_anywhere_is_an_agent_task() {
    for reference in [
        "ORB-32700",
        "#864",
        "issue#12",
        "pr:scribe#2",
        "v1.4.0",
        "2.10.3",
        "s-41",
        "g-7",
        "p-12",
    ] {
        assert!(memory::work_reference(reference), "{reference}");
        assert!(
            memory::work_reference(&format!("land {reference} today")),
            "{reference}"
        );
        let mut title = element("now", &format!("Land {reference}"), QUOTE);
        title.text = String::from("The user is landing it.");
        assert_eq!(
            check_one(title, TURN),
            Err(Refusal::AgentTask),
            "{reference}"
        );
        let turn = format!("I land {reference} on december 12");
        let mut quoted = element("now", "Landing", &turn);
        quoted.text = String::from("The user is landing it.");
        assert_eq!(
            check_one(quoted, &turn),
            Err(Refusal::AgentTask),
            "{reference}"
        );
    }
    for plain in [
        "class-12",
        "orb-32700",
        "1.2",
        "December 12",
        "2026-12-01",
        "#tag",
        "process-5",
        "Ab-",
        "v1.2",
        "x1.2.3",
    ] {
        assert!(!memory::work_reference(plain), "{plain}");
    }
}

#[test]
fn a_continuation_phrase_in_the_quote_is_a_continuation() {
    for (turn, quote) in [
        ("We continue this on friday.", "We continue this on friday"),
        ("I'll pick it up on monday.", "I'll pick it up on monday"),
        ("Time to call it a day.", "Time to call it a day"),
        (
            "Next session we wrap up the docs.",
            "Next session we wrap up the docs",
        ),
    ] {
        let (outcome, routed) =
            check_at(element("now", "Docs", quote), turn, T0, &Guard::default());
        assert_eq!(outcome, Err(Refusal::Continuation), "{quote}");
        assert_eq!(routed, ["Docs"]);
    }
}

#[test]
fn a_plan_for_the_turns_local_day_or_the_next_is_a_continuation() {
    let utc = Guard::default();
    let day = T0.date();
    let format = crate::record::nullable_date::format;
    let run = |date: Date, kind: &str, at, guard: &Guard| {
        let date = format(date);
        let turn = format!("My event is on {date}.");
        let mut answer = element("now", "Event", &turn);
        answer.date = Some(date);
        answer.now_kind = Some(kind.to_owned());
        check_at(answer, &turn, at, guard).0
    };
    for date in [day, day.next_day().unwrap()] {
        assert_eq!(run(date, "plan", T0, &utc), Err(Refusal::Continuation));
        assert!(run(date, "event", T0, &utc).is_ok());
        assert!(run(date, "deadline", T0, &utc).is_ok());
    }
    let later = day + time::Duration::days(2);
    assert!(run(later, "plan", T0, &utc).is_ok());
    let late = T0 + time::Duration::hours(13);
    let east = Guard::new(
        std::iter::empty::<&str>(),
        time::UtcOffset::from_hms(12, 0, 0).unwrap(),
    );
    assert!(run(later, "plan", late, &utc).is_ok());
    assert_eq!(run(later, "plan", late, &east), Err(Refusal::Continuation));
}

#[test]
fn a_known_name_or_text_without_the_user_is_named() {
    let guard = Guard::new(["Dana Q. Smith", "dk-server", "user"], time::UtcOffset::UTC);
    assert_eq!(guard.names(), ["dana", "smith", "server"]);
    let mut text = element("now", "Sister's wedding", QUOTE);
    text.text = String::from("The user, Dana, has a wedding to attend.");
    assert_eq!(check_at(text, TURN, T0, &guard).0, Err(Refusal::Named));
    assert_eq!(
        check_at(element("now", "Smith's wedding", QUOTE), TURN, T0, &guard).0,
        Err(Refusal::Named)
    );
    let mut third = element("now", "Sister's wedding", QUOTE);
    third.text = String::from("Their sister's wedding is on december 12.");
    assert_eq!(check_at(third, TURN, T0, &guard).0, Err(Refusal::Named));
    // A name word must be whole: "Danae" is not "Dana".
    let mut whole = element("now", "Sister's wedding", QUOTE);
    whole.text = String::from("The user attends Danae's wedding.");
    assert!(check_at(whole, TURN, T0, &guard).0.is_ok());
    let (ok, routed) = check_at(element("now", "Sister's wedding", QUOTE), TURN, T0, &guard);
    assert!(ok.is_ok());
    assert!(routed.is_empty(), "a named note is not an open step");
}

#[test]
fn alphanumeric_known_names_match_as_whole_case_insensitive_tokens() {
    let guard = Guard::new(["alex42", "user"], time::UtcOffset::UTC);
    assert_eq!(guard.names(), ["alex42"]);

    assert_eq!(
        check_at(
            element("now", "Alex42's appointment", QUOTE),
            TURN,
            T0,
            &guard,
        )
        .0,
        Err(Refusal::Named)
    );

    let mut body = element("now", "Sister's wedding", QUOTE);
    body.text = String::from("The user has an appointment with ALEX42.");
    assert_eq!(check_at(body, TURN, T0, &guard).0, Err(Refusal::Named));

    for title in ["Alex420's appointment", "Xalex42's appointment"] {
        assert!(
            check_at(element("now", title, QUOTE), TURN, T0, &guard)
                .0
                .is_ok()
        );
    }

    let short = Guard::new(["ab12", "user"], time::UtcOffset::UTC);
    assert!(short.names().is_empty());
    assert!(
        check_at(
            element("now", "The ab12 appointment", QUOTE),
            TURN,
            T0,
            &short,
        )
        .0
        .is_ok()
    );
}

#[test]
fn the_checks_run_in_the_designs_order() {
    // An agent ask, a continuation and a name in one: check 3 refuses.
    let turn = "Can you continue this tomorrow?";
    let mut all = element("now", "Dana continues", "Can you continue this tomorrow");
    all.text = String::from("Dana continues.");
    let guard = Guard::new(["Dana"], time::UtcOffset::UTC);
    assert_eq!(check_at(all, turn, T0, &guard).0, Err(Refusal::AgentTask));
    // A continuation and a name: check 4.
    let turn = "We continue on friday.";
    let mut both = element("now", "Dana continues", "We continue on friday");
    both.text = String::from("Dana continues.");
    assert_eq!(
        check_at(both, turn, T0, &guard).0,
        Err(Refusal::Continuation)
    );
    // The quote is checked first: an agent ask not the user's own is
    // unverified.
    assert_eq!(
        check_at(element("now", "Ship", "Can you ship it"), TURN, T0, &guard).0,
        Err(Refusal::Unverified)
    );
}

fn message(uuid: &str, text: &str, at: time::OffsetDateTime) -> crate::transcript::Message {
    let line = serde_json::json!({
        "type": "user", "uuid": uuid,
        "timestamp": at.format(&time::format_description::well_known::Rfc3339).unwrap(),
        "message": {"role": "user", "content": text},
    });
    crate::transcript::parse(format!("{line}\n").as_bytes())
        .into_iter()
        .next()
        .unwrap()
}

#[test]
fn drafts_and_plan_repeat_the_checks_against_the_turn() {
    let session_id = session(1);
    let turn = "I start the new group for the release work tomorrow.";
    let mut plan_tomorrow = draft(
        ElementKind::Now,
        "New group",
        Some(T0.date().next_day().unwrap()),
        turn,
    );
    plan_tomorrow.checked.now_kind = NowKind::Plan;
    // memory::drafts: the original turn's time makes it a continuation.
    let drafted = memory::drafts(
        vec![plan_tomorrow.checked.clone()],
        &[message("u-1", turn, T0)],
        &Guard::default(),
    );
    assert!(drafted.drafts.is_empty());
    assert_eq!(drafted.refused, [Refusal::Continuation]);
    assert_eq!(drafted.routed, ["New group"]);
    // memory::plan, under the lock.
    assert_eq!(
        plan(&[plan_tomorrow], &[], &[], &[], &session_id).1,
        [Refusal::Continuation]
    );
    let guard = Guard::new(["Dana"], time::UtcOffset::UTC);
    let named = draft(ElementKind::Now, "Dana's venue", None, TURN);
    assert_eq!(
        memory::plan(&[named], &[], &[], &[], &session_id, &guard, &[]).1,
        [Refusal::Named]
    );
    // A pending candidate a completion names is checked too.
    let pending = vec![Pending {
        id: 4,
        session: session_id.clone(),
        message: String::from("u-1"),
        subject: String::from("Ship ORB-12"),
        text: String::from("The user ships ORB-12."),
    }];
    let mut done = draft(
        ElementKind::Now,
        "Book the venue",
        Some(date!(2026 - 12 - 12)),
        TURN,
    );
    done.checked.completes = Some(4);
    assert_eq!(
        plan(&[done], &[], &[], &pending, &session_id).1,
        [Refusal::AgentTask]
    );
}

#[test]
fn a_candidates_original_turn_is_screened_when_a_completion_names_it() {
    let session_id = session(1);
    // A row kept before the quote checks: only the model's paraphrase.
    let pending = vec![Pending {
        id: 4,
        session: session_id.clone(),
        message: String::from("u-1"),
        subject: String::from("Workshop"),
        text: String::from("The user will work on the workshop."),
    }];
    let mut done = draft(
        ElementKind::Now,
        "Workshop",
        Some(date!(2026 - 12 - 12)),
        TURN,
    );
    done.checked.completes = Some(4);
    let guard = Guard::default();
    let plan_with = |turns: &[(String, String)]| {
        memory::plan(
            std::slice::from_ref(&done),
            &[],
            &[],
            &pending,
            &session_id,
            &guard,
            turns,
        )
    };
    let turn = |text: &str| vec![(String::from("u-1"), text.to_owned())];
    // The original turn continues the work: refused, nothing written.
    let (changes, refused) = plan_with(&turn("We will pick it up when we are back."));
    assert_eq!(refused, [Refusal::Continuation]);
    assert!(changes.is_empty());
    // The original turn asks an agent: refused.
    let (changes, refused) = plan_with(&turn("Can you prepare the workshop by Friday?"));
    assert_eq!(refused, [Refusal::AgentTask]);
    assert!(changes.is_empty());
    // An ordinary original turn completes.
    let (changes, refused) = plan_with(&turn("I am running the workshop."));
    assert!(refused.is_empty(), "{refused:?}");
    assert_eq!(changes[0], PassChange::DropPending(4));
    // A turn the transcript does not hold cannot be checked.
    let (changes, refused) = plan_with(&[]);
    assert_eq!(refused, [Refusal::Unverified]);
    assert!(changes.is_empty());
}

#[test]
fn a_routed_title_joins_next_unless_listed_or_over_budget() {
    let titles = |title: &[&str]| {
        title
            .iter()
            .map(|text| (*text).to_owned())
            .collect::<Vec<_>>()
    };
    let mut next = String::from("- Wrap up the docs review\n- Ship it");
    let routed = memory::route_next(
        &mut next,
        &titles(&["Docs review, wrap-up!", "Start the new group"]),
        1000,
        &str::to_owned,
    );
    assert_eq!(routed, 1);
    assert_eq!(
        next,
        "- Wrap up the docs review\n- Ship it\n- Start the new group"
    );
    // A title already routed is listed now.
    assert_eq!(
        memory::route_next(
            &mut next,
            &titles(&["start THE new group"]),
            1000,
            &str::to_owned
        ),
        0
    );
    // Into an empty next.
    let mut empty = String::new();
    assert_eq!(
        memory::route_next(
            &mut empty,
            &titles(&["Run the release"]),
            1000,
            &str::to_owned
        ),
        1
    );
    assert_eq!(empty, "- Run the release");
    // The budget counts the whole rendered next: a note that does not fit
    // is dropped, and a later shorter one may still fit.
    let mut full = "- ".to_owned() + &"x".repeat(990);
    assert_eq!(
        memory::route_next(
            &mut full,
            &titles(&["Too long to fit", "Fits"]),
            1000,
            &str::to_owned
        ),
        1
    );
    assert_eq!(full.chars().count(), 999);
    assert!(full.ends_with("\n- Fits"));
}

#[test]
fn a_local_date_past_the_last_one_stays_as_sent() {
    let east = time::UtcOffset::from_hms(9, 0, 0).unwrap();
    let guard = Guard::new(std::iter::empty::<&str>(), east);
    let last = time::macros::datetime!(9999-12-31 23:59:59 UTC);
    assert_eq!(guard.local_date(last), date!(9999 - 12 - 31));
}

#[test]
fn date_words_are_required_and_use_the_turns_local_date() {
    let guard = Guard::new(
        std::iter::empty::<&str>(),
        time::UtcOffset::from_hms(-8, 0, 0).unwrap(),
    );
    let at = time::macros::datetime!(2026-12-03 02:00 UTC);
    let quote = "My event is tomorrow";
    let mut item = draft(
        ElementKind::Now,
        "Event",
        Some(date!(2026 - 12 - 03)),
        quote,
    );
    item.at = at;
    assert!(
        memory::plan(&[item.clone()], &[], &[], &[], &session(1), &guard, &[])
            .1
            .is_empty()
    );
    item.date = Some(date!(2026 - 12 - 04));
    assert_eq!(
        memory::plan(&[item.clone()], &[], &[], &[], &session(1), &guard, &[]).1,
        [Refusal::DateMismatch]
    );
    item.checked.quote = "My event is planned".to_owned();
    item.turn = item.checked.quote.clone();
    item.checked.completes = Some(7);
    assert_eq!(
        memory::plan(&[item], &[], &[], &[], &session(1), &guard, &[]).1,
        [Refusal::DateUnsaid]
    );
}

#[test]
fn an_unrepresentable_relative_date_uses_the_date_unsaid_refusal() {
    let quote = "My event is in 106751991167301 days";
    let mut answer = element("now", "Event", quote);
    answer.now_kind = Some("event".to_owned());
    answer.date = Some(crate::record::nullable_date::format(
        T0.date().next_day().unwrap(),
    ));

    assert_eq!(
        check_at(answer, quote, T0, &Guard::default()).0,
        Err(Refusal::DateUnsaid)
    );
}

#[test]
fn a_non_date_suffix_does_not_date_a_memory_answer() {
    for quote in ["I may 2x my training", "I may 2× my training"] {
        let mut answer = element("now", "Training", quote);
        answer.now_kind = Some("event".to_owned());
        answer.date = Some(crate::record::nullable_date::format(date!(2027 - 05 - 02)));

        assert_eq!(
            check_at(answer, quote, T0, &Guard::default()).0,
            Err(Refusal::DateUnsaid),
            "{quote}"
        );
    }
}

/// Notes that pass owner and continuation but fail the date (a quote with no
/// date phrase, then one whose date is not the quoted day), each under a
/// known name in its title: the date refusal wins, not `memory_named`.
fn date_failing_notes(tomorrow: Date) -> [(&'static str, Date, Refusal); 2] {
    let after = tomorrow.next_day().unwrap();
    [
        ("Dana's venue is booked", tomorrow, Refusal::DateUnsaid),
        (
            "Dana's venue is booked for tomorrow",
            after,
            Refusal::DateMismatch,
        ),
    ]
}

#[test]
fn a_date_refusal_beats_a_name_at_the_answer_stage() {
    let guard = Guard::new(["Dana"], time::UtcOffset::UTC);
    let tomorrow = T0.date().next_day().unwrap();
    for (quote, date, refusal) in date_failing_notes(tomorrow) {
        let mut answer = element("now", "Dana's venue", quote);
        answer.now_kind = Some("event".to_owned());
        answer.date = Some(crate::record::nullable_date::format(date));
        let (outcome, routed) = check_at(answer, quote, T0, &guard);
        assert_eq!(outcome, Err(refusal), "{quote}");
        assert!(routed.is_empty(), "{quote}");
    }
    assert_eq!(Refusal::DateUnsaid.code(), "memory_date_unsaid");
    assert_eq!(Refusal::DateMismatch.code(), "memory_date_mismatch");
}

#[test]
fn a_date_refusal_beats_a_name_at_the_transcript_stage() {
    let guard = Guard::new(["Dana"], time::UtcOffset::UTC);
    let tomorrow = T0.date().next_day().unwrap();
    for (quote, date, refusal) in date_failing_notes(tomorrow) {
        let checked = draft(ElementKind::Now, "Dana's venue", Some(date), quote).checked;
        let drafted = memory::drafts(vec![checked], &[message("u-1", quote, T0)], &guard);
        assert!(drafted.drafts.is_empty(), "{quote}");
        assert_eq!(drafted.refused, [refusal], "{quote}");
        assert!(drafted.routed.is_empty(), "{quote}");
    }
}

#[test]
fn a_date_refusal_beats_a_name_at_the_plan_stage() {
    let guard = Guard::new(["Dana"], time::UtcOffset::UTC);
    let tomorrow = T0.date().next_day().unwrap();
    for (quote, date, refusal) in date_failing_notes(tomorrow) {
        let item = draft(ElementKind::Now, "Dana's venue", Some(date), quote);
        let (changes, refused) = memory::plan(&[item], &[], &[], &[], &session(1), &guard, &[]);
        assert!(changes.is_empty(), "{quote}");
        assert_eq!(refused, [refusal], "{quote}");
    }
}

#[test]
fn an_agent_task_or_continuation_still_beats_the_dates_and_routes() {
    let guard = Guard::new(["Dana"], time::UtcOffset::UTC);
    let tomorrow = T0.date().next_day().unwrap();
    // Both quotes lack a date phrase and the name is in the title: only
    // checks 3 and 4 can explain the refusal.
    for (quote, refusal) in [
        ("We continue the venue work", Refusal::Continuation),
        ("Can you book the venue", Refusal::AgentTask),
    ] {
        let mut answer = element("now", "Dana's venue", quote);
        answer.now_kind = Some("event".to_owned());
        answer.date = Some(crate::record::nullable_date::format(tomorrow));
        let (outcome, routed) = check_at(answer, quote, T0, &guard);
        assert_eq!(outcome, Err(refusal), "{quote}");
        assert_eq!(routed, ["Dana's venue"], "{quote}");
        let checked = draft(ElementKind::Now, "Dana's venue", Some(tomorrow), quote).checked;
        let drafted = memory::drafts(vec![checked], &[message("u-1", quote, T0)], &guard);
        assert_eq!(drafted.refused, [refusal], "{quote}");
        assert_eq!(drafted.routed, ["Dana's venue"], "{quote}");
    }
}

#[test]
fn close_checks_outcomes_and_cites_the_turn() {
    use crate::store::CloseOutcome;
    let item = now_item("2026-12-12-wedding", date!(2026 - 12 - 12), "Wedding");
    let mut answer = element("close", "", "The wedding happened");
    answer.update = Some(item.stem.to_string());
    answer.outcome = Some("happened".into());
    let checked = check_one(answer.clone(), "The wedding happened").unwrap();
    let mut close = draft(ElementKind::Close, "", None, "The wedding happened");
    close.checked = checked;
    close.at = time::macros::datetime!(2026-12-12 12:00 UTC);
    let second = session(2);
    let (changes, refusals) = plan(
        &[close.clone()],
        std::slice::from_ref(&item),
        &[],
        &[],
        &second,
    );
    assert!(refusals.is_empty());
    let PassChange::Now(closed, cites) = &changes[0] else {
        panic!("expected now write")
    };
    assert_eq!(
        closed.closed.as_ref().unwrap().outcome,
        CloseOutcome::Happened
    );
    assert_eq!(closed.closed.as_ref().unwrap().session, second);
    assert_eq!(cites, &[(session(2), "u-1".to_owned())]);
    assert!(
        !memory::block(
            None,
            std::slice::from_ref(closed),
            &[],
            date!(2026 - 12 - 12)
        )
        .contains("Wedding")
    );
    close.at = time::macros::datetime!(2026-12-11 12:00 UTC);
    assert_eq!(
        plan(
            &[close.clone()],
            std::slice::from_ref(&item),
            &[],
            &[],
            &second
        )
        .1,
        [Refusal::CloseEarly]
    );
    assert_eq!(
        plan(&[close.clone()], &[], &[], &[], &second).1,
        [Refusal::Unknown]
    );
    close.checked.outcome = Some(CloseOutcome::Cancelled);
    assert_eq!(
        plan(
            &[close.clone()],
            std::slice::from_ref(&item),
            &[],
            &[],
            &second
        )
        .1,
        [Refusal::CloseUnstated]
    );
    close.checked.quote = "The wedding was called off".into();
    close.turn = close.checked.quote.clone();
    let (changes, refused) = plan(&[close], &[item], &[], &[], &second);
    assert!(refused.is_empty());
    let PassChange::Now(closed, _) = &changes[0] else {
        panic!("expected now write")
    };
    assert_eq!(
        closed.closed.as_ref().unwrap().outcome,
        CloseOutcome::Cancelled
    );
    assert_eq!(
        check_one(answer, "Something else entirely"),
        Err(Refusal::Unverified)
    );
}

#[test]
fn dated_completions_cannot_change_closed_targets_or_consume_candidates() {
    use crate::store::{CloseOutcome, NowClosed};

    let session_id = session(2);
    let mut closed = now_item(
        "2026-12-12-sister-s-wedding",
        date!(2026 - 12 - 12),
        "Sister's wedding",
    );
    closed.closed = Some(NowClosed {
        outcome: CloseOutcome::Happened,
        at: time::macros::datetime!(2026-12-12 12:00 UTC),
        session: session(1),
    });
    let pending = [Pending {
        id: 4,
        session: session_id.clone(),
        message: "u-0".into(),
        subject: "Book the venue".into(),
        text: "The user has to book the venue.".into(),
    }];
    let mut completion = draft(
        ElementKind::Now,
        "Sister's wedding",
        Some(date!(2026 - 12 - 12)),
        TURN,
    );
    completion.checked.completes = Some(4);
    for explicit in [true, false] {
        completion.checked.update = explicit.then(|| closed.stem.clone());
        let (changes, refusals) = plan(
            &[completion.clone()],
            std::slice::from_ref(&closed),
            &[],
            &pending,
            &session_id,
        );
        assert_eq!(refusals, [Refusal::Unknown]);
        assert!(changes.is_empty(), "no write, citation or pending drop");

        // The same candidate remains usable by a later valid completion.
        let mut valid = completion.clone();
        valid.checked.update = None;
        valid.checked.title = "Book the venue".into();
        let (changes, refusals) = plan(
            &[completion.clone(), valid],
            std::slice::from_ref(&closed),
            &[],
            &pending,
            &session_id,
        );
        assert_eq!(refusals, [Refusal::Unknown]);
        assert_eq!(changes[0], PassChange::DropPending(4));
        assert_eq!(changes.len(), 2);
    }
}

#[test]
fn a_close_earlier_in_the_plan_refuses_a_later_completion() {
    use crate::store::CloseOutcome;

    let session_id = session(2);
    let item = now_item("2026-12-12-wedding", date!(2026 - 12 - 12), "Wedding");
    let pending = [Pending {
        id: 4,
        session: session_id.clone(),
        message: "u-0".into(),
        subject: "Book the venue".into(),
        text: "The user has to book the venue.".into(),
    }];
    let mut close = draft(ElementKind::Close, "", None, "The wedding happened");
    close.checked.update = Some(item.stem.clone());
    close.checked.outcome = Some(CloseOutcome::Happened);
    close.at = time::macros::datetime!(2026-12-12 12:00 UTC);
    let mut completion = draft(ElementKind::Now, "Wedding", Some(item.date), TURN);
    completion.checked.completes = Some(4);
    completion.checked.update = Some(item.stem.clone());
    let (changes, refusals) = plan(
        &[close, completion],
        std::slice::from_ref(&item),
        &[],
        &pending,
        &session_id,
    );
    assert_eq!(refusals, [Refusal::Unknown]);
    assert_eq!(changes.len(), 1);
    let PassChange::Now(result, cites) = &changes[0] else {
        panic!("expected only the close write")
    };
    assert_eq!(result.title, item.title);
    assert_eq!(result.text, item.text);
    assert_eq!(result.sources, item.sources);
    assert_eq!(
        result.closed.as_ref().unwrap().outcome,
        CloseOutcome::Happened
    );
    assert_eq!(cites, &[(session_id, "u-1".to_owned())]);
}
