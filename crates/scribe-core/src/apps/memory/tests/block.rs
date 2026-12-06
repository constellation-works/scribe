//! Unit tests for the memory block's presence check (`block.rs`).

use scribe_store::fixtures::T0;
use time::macros::date;

use crate::MemoryView;
use crate::apps::memory::is_empty;
use crate::memory::{CloseOutcome, NowClosed, NowItem, NowKind};
use crate::session::SessionId;

fn session(n: u8) -> SessionId {
    format!("0b8ef4a6-0c6a-4d77-9c41-6a4f7b2c1d1{n}")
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
    assert!(is_empty(&only_closed), "a closed item is not shown");

    let open = MemoryView {
        now: vec![now_item(None)],
        ..MemoryView::default()
    };
    assert!(!is_empty(&open), "an open item is shown");
}
