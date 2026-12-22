//! `scribe search` over fixture records (2_design.md §6.8): the units,
//! weights and filters, no model and no tasks.

use scribe_store::fixture::{T0, entry, segment, session};
use std::collections::BTreeSet;
use std::num::NonZeroUsize;
use time::Duration;

use crate::app::search::rule::{
    self as search, Corpus, RecordKind, SNIPPET_CHARS, SearchError, SearchQuery,
};
use crate::entry::{Entry, EntryStatus};
use crate::record::{Author, DateRange};
use crate::session::{SegmentState, SessionRecord};
use crate::tag::TagTable;
use crate::text::tokens;

fn query(terms: &str) -> SearchQuery {
    SearchQuery {
        terms: terms.to_owned(),
        kind: None,
        tag: None,
        project: None,
        topics: Vec::new(),
        dates: DateRange::default(),
        include_hidden: false,
        limit: NonZeroUsize::new(20).unwrap(),
    }
}

fn noted(id: &str, content: &str) -> Entry {
    let mut other_entry = entry(id, T0);
    content.clone_into(&mut other_entry.content);
    other_entry
}

fn run(query: &SearchQuery, entries: &[Entry], sessions: &[SessionRecord]) -> search::Found {
    let tags = TagTable::defaults();
    search::search(
        query,
        Corpus {
            entries,
            sessions,
            messages: &[],
            tags: &tags,
            user: &crate::voice::UserName::default(),
        },
    )
    .unwrap()
}

fn cites(found: &search::Found) -> Vec<String> {
    found.hits.iter().map(|hit| hit.cite.clone()).collect()
}

#[test]
fn daniel_entries_weigh_half_again_as_much_as_agent_notes() {
    let daniel = noted("preferences-1", "squash merge agent pull requests");
    let mut agent = noted("preferences-2", "squash merge agent pull requests");
    agent.author = Author::agent("opus".parse().unwrap());
    let found = run(&query("squash merge"), &[daniel, agent], &[]);
    assert_eq!(cites(&found), ["preferences-1", "preferences-2"]);
    let ratio = found.hits[0].score / found.hits[1].score;
    assert!((ratio - 1.5).abs() < 0.01, "{ratio}");
    assert_eq!(found.hits[1].author.as_ref().unwrap().name.as_str(), "opus");
}

#[test]
fn sessions_collapse_matching_units_to_the_best_segment() {
    let mut record = session("s-1", T0);
    record.title = String::from("release planning");
    record.log = vec![
        segment(1, SegmentState::Sealed, T0, "nothing relevant here"),
        segment(
            2,
            SegmentState::Open,
            T0 + Duration::hours(2),
            "the release train leaves friday",
        ),
    ];
    let found = run(&query("release train"), &[], &[record]);
    assert_eq!(cites(&found), ["session:s-1#2"]);
    assert_eq!(found.hits[0].segment, Some(2));
    assert_eq!(found.hits[0].title, "part 2");
    assert_eq!(found.hits[0].other_matching_segments, 0);
    assert!(found.hits.iter().all(|hit| hit.kind == RecordKind::Session));
    let mut header = session("s-2", T0);
    header.title = "release train".into();
    header.log = vec![segment(1, SegmentState::Open, T0, "release")];
    let found = run(&query("release train"), &[], &[header]);
    assert_eq!(found.hits[0].segment, None);
    assert_eq!(found.hits[0].other_matching_segments, 1);
}

#[test]
fn matching_agent_entry_outweighs_a_dense_session_and_counts_its_segments() {
    let mut agent = noted("preferences-1", "quartz");
    agent.author = Author::agent("opus".parse().unwrap());
    let mut record = session("s-1", T0);
    record.title = "quartz".into();
    record.log = vec![
        segment(1, SegmentState::Sealed, T0, &"quartz ".repeat(100)),
        segment(2, SegmentState::Open, T0, "quartz"),
    ];
    let found = run(&query("quartz"), &[agent], &[record]);
    assert_eq!(found.hits.len(), 2);
    assert_eq!(found.hits[0].kind, RecordKind::Entry);
    assert_eq!(found.hits[1].other_matching_segments, 1);
}

#[test]
fn hidden_records_are_counted_and_kept_only_on_request_and_forgotten_never() {
    let mut superseded = noted("preferences-1", "deploy on tuesdays");
    superseded.status = EntryStatus::Superseded;
    let mut forgotten = noted("preferences-2", "deploy on fridays");
    forgotten.status = EntryStatus::Forgotten;
    let mut inactive = session("s-1", T0);
    inactive.active = false;
    inactive.summary = String::from("deploy cadence");
    let entries = [superseded, forgotten];
    let sessions = [inactive];
    let found = run(&query("deploy"), &entries, &sessions);
    assert!(found.hits.is_empty());
    assert_eq!(found.hidden_matches, 2);
    let mut all = query("deploy");
    all.include_hidden = true;
    let found = run(&all, &entries, &sessions);
    assert_eq!(cites(&found), ["preferences-1", "session:s-1"]);
    assert_eq!(found.hits[0].status, "superseded");
    assert_eq!(found.hits[0].active, None);
    assert_eq!(found.hits[1].active, Some(false));
    assert_eq!(found.hidden_matches, 0);
}

#[test]
fn tag_keeps_only_entries_under_that_name_and_no_session() {
    // `noted` takes the tag from the id: `decisions-1` is filed under decisions.
    let decision = noted("decisions-1", "merge agent PRs with a merge commit");
    let mut superseded = noted("decisions-2", "merge agent PRs with a merge commit");
    superseded.status = EntryStatus::Superseded;
    let pref = noted("preferences-1", "merge agent PRs with a merge commit");
    let mut record = session("s-1", T0);
    record.summary = String::from("merge agent PRs");
    let entries = [decision, superseded, pref];
    let sessions = [record];
    let tagged = |tag: &str| {
        let mut search_query = query("merge");
        search_query.tag = Some(tag.parse().unwrap());
        run(&search_query, &entries, &sessions)
    };
    let found = tagged("decisions");
    assert_eq!(cites(&found), ["decisions-1"]);
    assert_eq!(found.total, 1);
    // The superseded entry under the same tag is hidden, and counted.
    assert_eq!(found.hidden_matches, 1);
    assert!(tagged("rituals").hits.is_empty());
    // A tag with an entry of the other kind keeps nothing: sessions carry no tag.
    let mut search_query = query("merge");
    search_query.tag = Some("decisions".parse().unwrap());
    search_query.kind = Some(RecordKind::Session);
    assert!(run(&search_query, &entries, &sessions).hits.is_empty());
}

#[test]
fn filters_narrow_by_kind_project_topics_and_dates() {
    let mut entry = noted("preferences-1", "pin the toolchain");
    entry.topics = vec!["ci".parse().unwrap()].try_into().unwrap();
    let mut record = session("s-1", T0 + Duration::days(10));
    record.summary = String::from("toolchain upgrade");
    record.log[0].text = String::from("toolchain bumped");
    record.log[0].topics = vec!["ci".parse().unwrap()].try_into().unwrap();
    let entries = [entry];
    let sessions = [record];
    let with = |operation: &dyn Fn(&mut SearchQuery)| {
        let mut search_query = query("toolchain");
        operation(&mut search_query);
        cites(&run(&search_query, &entries, &sessions))
    };
    assert_eq!(with(&|_| {}).len(), 2);
    assert_eq!(
        with(&|other_search_query| other_search_query.kind = Some(RecordKind::Entry)),
        ["preferences-1"]
    );
    assert_eq!(
        with(&|each_query| each_query.kind = Some(RecordKind::Session)).len(),
        1
    );
    assert!(with(&|inner_query| inner_query.project = Some("orbit".parse().unwrap())).is_empty());
    // A segment carries its own topics as well as its session's.
    let mut ci = with(&|other_query| other_query.topics = vec!["ci".parse().unwrap()]);
    ci.sort();
    assert_eq!(ci, ["preferences-1", "session:s-1#1"]);
    let later =
        with(&|search_query| search_query.dates.since = Some((T0 + Duration::days(5)).date()));
    assert_eq!(later.len(), 1);
    assert!(!later.contains(&String::from("preferences-1")));
    let earlier = with(&|query| query.dates.until = Some((T0 + Duration::days(5)).date()));
    assert_eq!(earlier, ["preferences-1"]);
}

#[test]
fn a_project_or_topic_word_boosts_its_records_and_drops_none() {
    // Equal text everywhere: only project and topics differ, so any score
    // gap is the 1.5× named boost, not BM25. The naming words (`orbit`,
    // `providers`) appear in no body, so they add no BM25 weight anywhere.
    let body = "share transcripts with vendors";
    let mut answer = noted("decisions-1", body);
    answer.project = "constellation".parse().unwrap();
    let mut orbit = noted("decisions-2", body);
    orbit.project = "orbit".parse().unwrap();
    let mut topical = noted("decisions-3", body);
    topical.project = "constellation".parse().unwrap();
    topical.topics = vec!["providers".parse().unwrap()].try_into().unwrap();
    let entries = [answer, orbit, topical];
    let found = run(&query("orbit providers share transcripts"), &entries, &[]);
    let kept = cites(&found);
    assert_eq!(kept.len(), 3, "{kept:?}");
    assert!(kept.contains(&String::from("decisions-1")), "{kept:?}");
    // The unnamed record ranks last: both named records outrank the same text.
    assert_eq!(kept[2], "decisions-1", "{kept:?}");
    // A named project or topic multiplies the same text by exactly 1.5×
    // (scores are rounded to three decimals, hence the tolerance), while
    // the unnamed record scores the same with and without the naming words.
    let unnamed = run(&query("share transcripts"), &entries, &[]);
    let score = |found: &search::Found, id: &str| {
        found.hits.iter().find(|hit| hit.cite == id).unwrap().score
    };
    assert!(
        (score(&found, "decisions-2") - 1.5 * score(&unnamed, "decisions-2")).abs() < 0.002,
        "project boost: {} vs {}",
        score(&found, "decisions-2"),
        score(&unnamed, "decisions-2")
    );
    assert!(
        (score(&found, "decisions-3") - 1.5 * score(&unnamed, "decisions-3")).abs() < 0.002,
        "topic boost: {} vs {}",
        score(&found, "decisions-3"),
        score(&unnamed, "decisions-3")
    );
    assert!(
        (score(&found, "decisions-1") - score(&unnamed, "decisions-1")).abs() < 1e-9,
        "unnamed record: {} vs {}",
        score(&found, "decisions-1"),
        score(&unnamed, "decisions-1")
    );
    // Explicit filters still filter.
    let mut filtered = query("orbit providers share transcripts");
    filtered.project = Some("orbit".parse().unwrap());
    assert_eq!(cites(&run(&filtered, &entries, &[])), ["decisions-2"]);
    let mut by_topic = query("orbit share transcripts");
    by_topic.topics = vec!["providers".parse().unwrap()];
    assert_eq!(cites(&run(&by_topic, &entries, &[])), ["decisions-3"]);
}

#[test]
fn project_boost_exceptions_drop_nothing() {
    // Equal text everywhere again: any score gap would be a project boost,
    // and every record must stay a candidate either way.
    let body = "share transcripts with vendors";
    let score = |found: &search::Found, id: &str| {
        found.hits.iter().find(|hit| hit.cite == id).unwrap().score
    };
    // `global` records are never boosted, even by the word `global`.
    let mut global = noted("decisions-1", body);
    global.project = "global".parse().unwrap();
    let mut orbit = noted("decisions-2", body);
    orbit.project = "orbit".parse().unwrap();
    let entries = [global, orbit];
    let found = run(&query("global share transcripts"), &entries, &[]);
    let kept = cites(&found);
    assert_eq!(kept.len(), 2, "{kept:?}");
    assert!(
        (score(&found, "decisions-1") - score(&found, "decisions-2")).abs() < 1e-9,
        "global must not boost: {} vs {}",
        score(&found, "decisions-1"),
        score(&found, "decisions-2")
    );
    // Words under three characters never name a project, and a full
    // `org/ci` slug never matches as one word (the query splits on `/`).
    let mut scoped = noted("decisions-1", body);
    scoped.project = "org/ci".parse().unwrap();
    let mut other = noted("decisions-2", body);
    other.project = "constellation".parse().unwrap();
    let entries = [scoped, other];
    for terms in ["ci share transcripts", "org/ci share transcripts"] {
        let found = run(&query(terms), &entries, &[]);
        let kept = cites(&found);
        assert_eq!(kept.len(), 2, "{terms}: {kept:?}");
        assert!(
            (score(&found, "decisions-1") - score(&found, "decisions-2")).abs() < 1e-9,
            "{terms}: scoped must not boost: {} vs {}",
            score(&found, "decisions-1"),
            score(&found, "decisions-2")
        );
    }
    // Topic naming has neither carve-out: the short word `ci` still boosts
    // a `ci` topic while leaving the `org/ci` project flat.
    let mut scoped = noted("decisions-1", body);
    scoped.project = "org/ci".parse().unwrap();
    let mut topical = noted("decisions-2", body);
    topical.project = "constellation".parse().unwrap();
    topical.topics = vec!["ci".parse().unwrap()].try_into().unwrap();
    let entries = [scoped, topical];
    let found = run(&query("ci share transcripts"), &entries, &[]);
    let kept = cites(&found);
    assert_eq!(kept.len(), 2, "{kept:?}");
    assert!(
        (score(&found, "decisions-2") - 1.5 * score(&found, "decisions-1")).abs() < 0.002,
        "short topic word must boost: {} vs {}",
        score(&found, "decisions-2"),
        score(&found, "decisions-1")
    );
}

#[test]
fn the_limit_cuts_after_counting_every_hit() {
    let entries: Vec<Entry> = (1..=5)
        .map(|count| noted(&format!("preferences-{count}"), "rotate the keys"))
        .collect();
    let mut search_query = query("rotate keys");
    search_query.limit = NonZeroUsize::new(2).unwrap();
    let found = run(&search_query, &entries, &[]);
    assert_eq!(found.hits.len(), 2);
    assert_eq!(found.total, 5);
}

#[test]
fn terms_with_no_searchable_word_are_refused() {
    let tags = TagTable::defaults();
    let err = search::search(
        &query("the of it"),
        Corpus {
            entries: &[],
            sessions: &[],
            messages: &[],
            tags: &tags,
            user: &crate::voice::UserName::default(),
        },
    )
    .unwrap_err();
    assert!(matches!(err, SearchError::NoTerms(_)));
}

#[test]
fn a_snippet_is_bounded_and_starts_near_the_first_match() {
    let wanted: BTreeSet<String> = crate::text::tokens("needle").into_iter().collect();
    let long = format!("{} needle {}", "word ".repeat(200), "tail ".repeat(200));
    let snip = search::snippet(&long, &wanted);
    assert!(
        snip.chars().count() <= SNIPPET_CHARS,
        "{}",
        snip.chars().count()
    );
    assert!(snip.starts_with('…') && snip.ends_with('…'));
    assert!(snip.contains("needle"));
    assert_eq!(
        search::snippet("short needle text", &wanted),
        "short needle text"
    );
    let at_end = format!("{} needle", "word ".repeat(200));
    let snip = search::snippet(&at_end, &wanted);
    assert!(snip.ends_with("needle") && snip.chars().count() <= SNIPPET_CHARS);
}

#[test]
fn approved_assistant_context_entry_snippet_labels_statement_and_assistant_words() {
    let context =
        "The user and the agent investigated drain stalls. The agent reported a token collision.";
    let quote = "The root cause is that parallel drains share a single auth token.";
    let mut entry = noted("notes-1", context);
    entry.author = Author::assistant();
    entry.said = String::from("#scribe approve p-1");
    entry.content_from = crate::entry::ContentFrom::Message {
        role: crate::entry::Speaker::Assistant,
        message: String::from("a-1"),
        at: T0,
    };
    entry.quote = Some(quote.to_owned());
    entry.stated_by = Some(Author::session_pass());

    // A query matching only the assistant's quote still ranks the entry
    // and renders the statement + assistant's words snippet.
    let found = run(&query("single auth token"), &[entry], &[]);
    assert_eq!(cites(&found), ["notes-1"]);
    let snip = &found.hits[0].snippet;
    assert_eq!(
        snip,
        &format!(
            "scribe's statement of the assistant's turn: {context} | The assistant's words: \"{quote}\""
        )
    );
}

#[test]
fn spoken_instruction_entry_snippet_labels_agents_statement_and_users_words() {
    let statement = "The user prefers concise progress updates.";
    let quote = "please keep your progress updates concise";
    let mut entry = noted("preferences-1", statement);
    entry.author = Author::agent("opus".parse().unwrap());
    entry.said.clear();
    entry.content_from = crate::entry::ContentFrom::Agent;
    entry.cite = None;
    entry.quote = Some(quote.to_owned());
    entry.stated_by = Some(Author::agent("opus".parse().unwrap()));

    let found = run(&query("progress updates concise"), &[entry], &[]);
    assert_eq!(cites(&found), ["preferences-1"]);
    assert_eq!(
        found.hits[0].snippet,
        format!(
            "agent (opus)'s statement of the user's turn: {statement} | The user's words: \"{quote}\""
        )
    );
}

#[test]
fn tokens_drop_stopwords_and_short_words_and_strip_suffixes() {
    assert_eq!(
        tokens("What did we decide about merging the PRs?"),
        vec!["decid", "merg", "prs"]
    );
    assert_eq!(
        tokens("release releases released releasing class classes"),
        vec!["releas", "releas", "releas", "releas", "class", "class"]
    );
}

#[test]
fn labels_decisions_and_open_items() {
    use crate::entry::{Decision, ItemState};
    let mut decision = noted("decision-1", "release policy");
    decision.decision = Some(Decision {
        decided_by: "user".parse().unwrap(),
        rationale: None,
        reason_quote: None,
        options: vec![],
        recommended: None,
        supersedes: None,
        settles: None,
    });
    let item = noted("open-item-1", "release policy question");
    assert_eq!(ItemState::of(&item), Some(ItemState::Open));
    let found = run(&query("release policy"), &[decision, item], &[]);
    assert!(
        found
            .hits
            .iter()
            .any(|hit| hit.title == "decision-1 (decision, by the user)")
    );
    assert!(
        found
            .hits
            .iter()
            .any(|hit| hit.title == "open-item-1 (open-item, open)")
    );
}
