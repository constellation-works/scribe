//! Automatic seats when two first joins interleave (ORB-43137).
//!
//! Admitted under STD-04 R23: running one whole join between another's roster
//! read and its write is an interleaving that needs a port seam, here the
//! clock a join reads between the two.

use scribe_store::fixture::T0;
use std::cell::{Cell, RefCell};
use time::OffsetDateTime;

use crate::app::group::{GroupJoinInput, GroupJoined, join};
use crate::composition::Context;
use crate::group::{GroupConsent, NewGroup};
use crate::runtime::error::CommandError;
use crate::runtime::{Clock, Ctx};
use crate::testing::{StoreTestReads, private_tempdir};
use crate::{GroupVerbs, Project, Provider, Redactor, SessionId};

/// Runs `meanwhile` at the first reading of the time.
struct InterleavingClock<'a> {
    meanwhile: Cell<Option<Box<dyn FnOnce() + 'a>>>,
}

impl Clock for InterleavingClock<'_> {
    fn now(&self) -> OffsetDateTime {
        if let Some(meanwhile) = self.meanwhile.take() {
            meanwhile();
        }
        T0
    }

    fn now_precise(&self) -> OffsetDateTime {
        self.now()
    }
}

fn join_unnamed(ctx: &Ctx<'_, CommandError>, session: &SessionId) -> GroupJoined {
    let input = GroupJoinInput {
        session: Some(session.clone()),
        id: "g-1".to_owned(),
        seat: None,
        author: "aide".parse().unwrap(),
        role: None,
        replace: false,
        provider: Provider::ClaudeCode,
    };
    join::run(ctx, input).unwrap_or_else(|error| {
        let error = CommandError::from(error);
        panic!("{} joins: {error}", session.as_str())
    })
}

#[test]
fn interleaved_first_joins_with_one_short_id_each_get_their_own_seat() {
    let dir = private_tempdir();
    let host = Context::at(dir.path().join("store"), None);
    let one: SessionId = "abcdefgh-one".parse().unwrap();
    let two: SessionId = "abcdefgh-two".parse().unwrap();
    let typed = serde_json::json!({"type": "user", "uuid": "u-1", "sessionId": one.as_str(),
        "timestamp": "2026-11-23T10:00:00Z", "message": {"role": "user", "content": "Open it."}})
    .to_string()
    .into_bytes();
    let consent =
        GroupConsent::verify(one.clone(), Provider::ClaudeCode, &typed, "Open it.").unwrap();
    let draft = NewGroup {
        title: "title".to_owned(),
        kind: "work".to_owned(),
        project: Project::sanitized("checkout"),
        related: Vec::new(),
    };
    host.store()
        .open_group(draft, &consent, &[], T0, &Redactor::default())
        .unwrap();

    let second = RefCell::new(None);
    let clock = InterleavingClock {
        meanwhile: Cell::new(Some(Box::new(|| {
            *second.borrow_mut() = Some(join_unnamed(&host.core(), &two));
        }))),
    };
    let ctx = Ctx {
        clock: &clock,
        ..host.core()
    };
    let first = join_unnamed(&ctx, &one);

    let second = second.borrow_mut().take().expect("the second join ran");
    assert!(first.changed && second.changed, "both first joins seat");
    let seats = || {
        let mut seats: Vec<_> = host
            .store()
            .group("g-1")
            .unwrap()
            .seats
            .into_iter()
            .map(|seat| (seat.name, seat.role, seat.transcripts))
            .collect();
        seats.sort_by(|left, right| left.0.cmp(&right.0));
        seats
    };
    let member = || "member".to_owned();
    let expected = [
        ("abcdefgh".to_owned(), member(), vec![two.clone()]),
        ("abcdefgh-one".to_owned(), member(), vec![one.clone()]),
    ];
    assert_eq!(seats(), expected, "neither join displaces the other");
    for session in [&one, &two] {
        assert!(!join_unnamed(&host.core(), session).changed, "a retry");
    }
    assert_eq!(seats(), expected, "a retry keeps its seat");
}
