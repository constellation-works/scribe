//! Unit tests for the memory block's presence check (`block.rs`).

use scribe_store::fixture::T0;
use time::macros::date;

use crate::MemoryView;
use crate::app::memory::is_empty;
use crate::memory::{CloseOutcome, NowClosed, NowItem, NowKind};
use crate::session::SessionId;

const TODAY: time::Date = date!(2026 - 12 - 05);

fn session(count: u8) -> SessionId {
    format!("0b8ef4a6-0c6a-4d77-9c41-6a4f7b2c1d1{count}")
        .parse()
        .unwrap()
}

fn now_item(closed: Option<NowClosed>) -> NowItem {
    NowItem {
        stem: "2026-12-05-deadline".parse().unwrap(),
        date: date!(2026 - 12 - 05),
        kind: NowKind::Deadline,
        sources: vec![session(1)],
        updated: T0,
        raised: None,
        said: None,
        closed,
        title: "Deadline".to_owned(),
        text: "The user had a deadline.".to_owned(),
    }
}

#[test]
fn a_closed_now_item_is_not_block_content() {
    let closed = NowClosed {
        outcome: CloseOutcome::Happened,
        at: T0,
        session: session(2),
    };
    let only_closed = MemoryView {
        now: vec![now_item(Some(closed))],
        ..MemoryView::default()
    };
    assert!(is_empty(&only_closed, TODAY), "a closed item is not shown");

    let open = MemoryView {
        now: vec![now_item(None)],
        ..MemoryView::default()
    };
    assert!(!is_empty(&open, TODAY), "an open item is shown");
}

#[test]
fn an_item_dated_before_the_window_is_not_block_content() {
    let view = MemoryView {
        now: vec![now_item(None)],
        ..MemoryView::default()
    };
    assert!(!is_empty(&view, date!(2026 - 12 - 07)), "dated 2 days ago");
    assert!(is_empty(&view, date!(2026 - 12 - 08)), "dated 3 days ago");
}
