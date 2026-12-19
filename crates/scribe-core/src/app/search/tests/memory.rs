//! The search hits made of memory: `now/`, `milestones/` and history.

use scribe_store::fixture::T0;
use std::num::NonZeroUsize;
use time::macros::date;

use crate::app::search::rule::{self as search, MemoryCorpus, RecordKind, SearchQuery};
use crate::memory::{CloseOutcome, Milestone, NowClosed, NowItem, NowKind};
use crate::record::DateRange;
use crate::repository::HistoryRow;

fn query(terms: &str) -> SearchQuery {
    SearchQuery {
        terms: terms.to_owned(),
        kind: Some(RecordKind::Memory),
        tag: None,
        project: None,
        topics: Vec::new(),
        dates: DateRange::default(),
        include_hidden: false,
        limit: NonZeroUsize::new(20).unwrap(),
    }
}

fn now_item(stem: &str, date: time::Date, title: &str, closed: bool) -> NowItem {
    NowItem {
        stem: stem.parse().unwrap(),
        date,
        kind: NowKind::Event,
        sources: Vec::new(),
        updated: T0,
        raised: None,
        said: Some(format!("{title} is on friday")),
        closed: closed.then(|| NowClosed {
            outcome: CloseOutcome::Happened,
            at: T0,
            session: "0b8ef4a6-0c6a-4d77-9c41-6a4f7b2c1d11".parse().unwrap(),
        }),
        title: title.to_owned(),
        text: format!("{title}, as the user said."),
    }
}

fn milestone(stem: &str, date: time::Date, title: &str) -> Milestone {
    Milestone {
        stem: stem.parse().unwrap(),
        date,
        sources: Vec::new(),
        updated: T0,
        title: title.to_owned(),
        text: format!("{title} happened."),
    }
}

fn history(item: &str, text: &str) -> HistoryRow {
    HistoryRow {
        item: item.to_owned(),
        kind: String::from("now"),
        text: text.to_owned(),
        sources: Vec::new(),
        removed_at: T0,
        reason: None,
    }
}

#[test]
fn memory_search_reads_now_milestones_and_history() {
    let now = [
        now_item(
            "2026-12-12-harbor-festival",
            date!(2026 - 12 - 12),
            "Harbor festival",
            false,
        ),
        now_item(
            "2026-12-01-harbor-cleanup",
            date!(2026 - 12 - 01),
            "Harbor cleanup",
            true,
        ),
        now_item(
            "2026-12-13-dentist",
            date!(2026 - 12 - 13),
            "Dentist",
            false,
        ),
    ];
    let milestones = [milestone(
        "2026-10-02-harbor-boat",
        date!(2026 - 10 - 02),
        "Harbor boat bought",
    )];
    let archive = [history(
        "2026-11-05-harbor-talk",
        "Harbor talk\nThe user gave a talk.",
    )];
    let corpus = MemoryCorpus {
        now: &now,
        milestones: &milestones,
        history: &archive,
    };
    let found = search::memory(&query("harbor"), corpus).unwrap();
    assert_eq!(found.total, 4);
    let mut ids: Vec<&str> = found.hits.iter().map(|hit| hit.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(
        ids,
        [
            "2026-10-02-harbor-boat",
            "2026-11-05-harbor-talk",
            "2026-12-01-harbor-cleanup",
            "2026-12-12-harbor-festival"
        ]
    );
    assert!(found.hits.iter().all(|hit| hit.term_coverage == 1.0));
    let partial = search::memory(&query("harbor absent"), corpus).unwrap();
    assert!(partial.hits.iter().all(|hit| hit.term_coverage == 0.5));
    assert!(found.hits.iter().all(|hit| hit.kind == RecordKind::Memory));
    assert!(found.hits.iter().all(|hit| hit.kind.as_str() == "memory"));
    let status = |id: &str| found.hits.iter().find(|hit| hit.id == id).unwrap().status;
    assert_eq!(status("2026-12-12-harbor-festival"), "open");
    assert_eq!(status("2026-12-01-harbor-cleanup"), "happened");
    assert_eq!(status("2026-10-02-harbor-boat"), "milestone");
    assert_eq!(status("2026-11-05-harbor-talk"), "history");

    // A word only the user's own quote holds still finds its item.
    let said = search::memory(&query("friday"), corpus).unwrap();
    assert_eq!(
        said.total, 3,
        "each now item quotes its turn; nothing else does"
    );

    // The date filter reads each item's own date.
    let mut november = query("harbor");
    november.dates =
        DateRange::checked(Some(date!(2026 - 11 - 01)), Some(date!(2026 - 11 - 30))).unwrap();
    let hits = search::memory(&november, corpus).unwrap().hits;
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, "2026-11-05-harbor-talk");

    assert!(search::memory(&query("the"), corpus).is_err());
    assert_eq!(search::memory(&query("zzzzzz"), corpus).unwrap().total, 0);
}
