//! Round-trip tests for catalog order, passage bytes, scope and erasure.

use std::num::NonZeroU32;

use crate::fixture::{T0, entry, session};
use crate::repository::message::put_coverage_in;
use crate::testing::private_tempdir;
use crate::{
    Error, MessageCoverage, MessageFidelity, MessageListFilter, MessageReadScope, NewMessage,
    OrderCertainty, PassageSpan, Redactor, Speaker, Store,
};

const CATALOG: MessageReadScope = MessageReadScope::Catalog;

const ONE: NonZeroU32 = NonZeroU32::MIN;

fn turn(id: &str, order: Option<i64>, text: &str) -> NewMessage {
    NewMessage {
        session: "s-1".parse().unwrap(),
        message: id.to_owned(),
        role: Speaker::User,
        at: T0,
        source_order: order,
        text: text.to_owned(),
    }
}

fn write(store: &Store, messages: &[NewMessage], redactor: &Redactor) -> crate::Result<usize> {
    store.write(|tx| tx.messages().put(messages, redactor))
}

fn stems(store: &Store, token: &str) -> usize {
    store
        .read()
        .messages()
        .search_stemmed(&[token.to_owned()], &CATALOG)
        .unwrap()
        .matches
        .len()
}

#[test]
fn verified_sequence_preserves_repeated_sentences_and_lists_context() {
    let dir = private_tempdir();
    let store = Store::open(dir.path());
    let later = turn("a", Some(9), "Identical sentence");
    let mut earlier = turn("z", Some(2), &later.text);
    earlier.at += time::Duration::seconds(3);
    assert_eq!(
        write(&store, &[later.clone(), earlier], &Redactor::default()).unwrap(),
        2
    );
    let snapshot = store.read();
    let messages = snapshot.messages();
    let filter = MessageListFilter::default();
    let first = messages
        .list_messages(&filter, &CATALOG, ONE, None)
        .unwrap();
    assert_eq!(first.messages[0].message, "z");
    assert_eq!(first.messages[0].order, OrderCertainty::Verified);
    let second = messages
        .list_messages(&filter, &CATALOG, ONE, first.next.as_ref())
        .unwrap();
    assert_eq!(second.messages[0].message, "a");
    assert!(second.next.is_none());
    let around = messages
        .show_message_around(&later.session, "a", 1, &CATALOG)
        .unwrap()
        .unwrap();
    assert_eq!(around.before[0].message, "z");
    assert_eq!(around.message.message, "a");
    assert!(around.after.is_empty());
    let restricted = MessageReadScope::Session("another".parse().unwrap());
    assert!(
        messages
            .show_message_around(&later.session, "a", 1, &restricted)
            .unwrap()
            .is_none()
    );
    assert!(
        messages
            .search_stemmed(&["sentence".to_owned()], &restricted)
            .unwrap()
            .matches
            .is_empty()
    );
}

#[test]
fn mixed_order_falls_back_to_exact_timestamp_and_id() {
    let dir = private_tempdir();
    let store = Store::open(dir.path());
    let mut later = turn("a", Some(0), "after");
    later.at += time::Duration::nanoseconds(123);
    let first = turn("b", None, "first");
    let tied = turn("c", Some(1), "tied");
    write(&store, &[later, tied, first], &Redactor::default()).unwrap();
    let page = store
        .read()
        .messages()
        .list_messages(
            &MessageListFilter::default(),
            &CATALOG,
            NonZeroU32::new(9).unwrap(),
            None,
        )
        .unwrap();
    assert_eq!(
        page.messages
            .iter()
            .map(|row| (row.message.as_str(), row.order))
            .collect::<Vec<_>>(),
        [
            ("b", OrderCertainty::Uncertain),
            ("c", OrderCertainty::Uncertain),
            ("a", OrderCertainty::Uncertain)
        ]
    );
}

#[test]
fn cursor_is_bound_to_filter_scope_store_and_generation() {
    let one = private_tempdir();
    let two = private_tempdir();
    let store = Store::open(one.path());
    let other = Store::open(two.path());
    let earlier = turn("earlier", Some(1), "not edited yet");
    let later = turn("later", Some(2), "same text");
    let redactor = Redactor::default();
    for current in [&store, &other] {
        write(current, &[earlier.clone(), later.clone()], &redactor).unwrap();
    }
    let default = MessageListFilter::default();
    let page = store
        .read()
        .messages()
        .list_messages(&default, &CATALOG, ONE, None)
        .unwrap();
    let cursor = page.next.as_ref();
    let filtered = MessageListFilter {
        speaker: Some(Speaker::User),
        ..default.clone()
    };
    let scoped = MessageReadScope::Session(earlier.session.clone());
    for (current, filter, scope) in [
        (&store, &filtered, &CATALOG),
        (&store, &default, &scoped),
        (&other, &default, &CATALOG),
    ] {
        assert!(matches!(
            current
                .read()
                .messages()
                .list_messages(filter, scope, ONE, cursor),
            Err(Error::MessageCursor)
        ));
    }
    assert_eq!(write(&store, &[later], &redactor).unwrap(), 0);
    assert!(
        store
            .read()
            .messages()
            .list_messages(&default, &CATALOG, ONE, cursor)
            .is_ok()
    );
    write(
        &store,
        &[NewMessage {
            text: "edited".into(),
            ..earlier
        }],
        &redactor,
    )
    .unwrap();
    assert!(matches!(
        store
            .read()
            .messages()
            .list_messages(&default, &CATALOG, ONE, cursor),
        Err(Error::MessageCursor)
    ));
}

#[test]
fn conflicting_identities_roll_back_the_batch() {
    let dir = private_tempdir();
    let store = Store::open(dir.path());
    let redactor = Redactor::default();
    let stored = turn("key", Some(1), "original");
    write(&store, std::slice::from_ref(&stored), &redactor).unwrap();
    let conflicts = [
        NewMessage {
            role: Speaker::Assistant,
            ..stored.clone()
        },
        NewMessage {
            at: T0 + time::Duration::seconds(1),
            ..stored.clone()
        },
        turn("different-key", Some(1), "original"),
        turn("key", Some(3), "original"),
    ];
    for conflicting in conflicts {
        let extra = turn("extra", Some(2), "uncommitted");
        // Catch the inner refusal and commit the outer write to test the savepoint.
        store
            .write(|tx| {
                assert!(matches!(
                    tx.messages().put(&[extra, conflicting], &redactor),
                    Err(Error::MessageIdentity)
                ));
                Ok::<_, Error>(())
            })
            .unwrap();
    }
    let snapshot = store.read();
    assert!(
        snapshot
            .messages()
            .show_message_around(&stored.session, "extra", 0, &CATALOG)
            .unwrap()
            .is_none()
    );
    assert_eq!(stems(&store, "original"), 1);
}

#[test]
fn masked_unicode_passage_addresses_the_stored_revision() {
    let dir = private_tempdir();
    let store = Store::open(dir.path());
    let input = turn("unicode", Some(1), "é Ω secretphrase running");
    let read = || {
        store
            .read()
            .messages()
            .show_message_around(&input.session, "unicode", 0, &CATALOG)
            .unwrap()
            .unwrap()
            .message
    };
    write(&store, std::slice::from_ref(&input), &Redactor::default()).unwrap();
    assert_eq!(read().revision, 1);
    assert_eq!(stems(&store, "secretphrase"), 1);
    let redactor = Redactor::new([("TOKEN".into(), "secretphrase".into())]);
    assert_eq!(
        write(&store, std::slice::from_ref(&input), &redactor).unwrap(),
        1
    );
    assert_eq!(
        write(&store, std::slice::from_ref(&input), &redactor).unwrap(),
        0
    );
    let stored = read();
    assert_eq!(stored.revision, 2);
    assert_eq!(stored.fidelity, MessageFidelity::Masked);
    assert!(!stored.text.contains("secretphrase"));
    assert_eq!(stems(&store, "secretphrase"), 0);
    assert_eq!(stems(&store, "runs"), 1);
    let mut span = PassageSpan {
        session: input.session.clone(),
        message: input.message.clone(),
        revision: 2,
        start: 0,
        end: stored.text.len(),
    };
    assert_eq!(stored.passage(&span), Some(stored.text.as_str()));
    span.end = 2;
    assert_eq!(stored.passage(&span), Some("é"));
    span.end = 1;
    assert!(stored.passage(&span).is_none());
    span.end = 2;
    span.revision = 1;
    assert!(stored.passage(&span).is_none());
    span.revision = 2;
    span.message = "other".into();
    assert!(stored.passage(&span).is_none());
}

#[test]
fn erasure_clears_stemmed_terms_and_coverage_and_refuses_resurrection() {
    let dir = private_tempdir();
    let store = Store::open(dir.path());
    let mut record = session("s-1", T0);
    let source = turn("citation", Some(1), "reservations");
    let retained = turn("retained", Some(2), "speaking");
    let coverage = MessageCoverage {
        session: record.id.clone(),
        start: 1,
        end: 3,
        source_revision: "a".repeat(64),
        order_unavailable: false,
        text_unavailable: true,
        positions: std::collections::BTreeMap::new(),
    };
    let set_coverage = |tx: &crate::Tx<'_>| {
        tx.context().step("write coverage to", |conn, path| {
            put_coverage_in(conn, path, &coverage)
        })
    };
    let redactor = Redactor::default();
    store
        .write(|tx| {
            tx.sessions().put(&record)?;
            tx.messages()
                .put(&[source.clone(), retained.clone()], &redactor)?;
            set_coverage(tx)
        })
        .unwrap();
    let read_coverage = || {
        store
            .read()
            .messages()
            .message_coverage(&source.session, &CATALOG)
            .unwrap()
    };
    assert_eq!(read_coverage(), Some(coverage.clone()));
    assert_eq!(stems(&store, "reservation"), 1);

    record.active = false;
    store.write(|tx| tx.sessions().put(&record)).unwrap();
    assert_eq!(stems(&store, "reservation"), 0);
    assert!(read_coverage().is_none());
    assert_eq!(
        store
            .read()
            .messages()
            .search(&["reservation".into()])
            .unwrap()
            .matches
            .len(),
        1,
        "legacy search remains available"
    );
    record.active = true;
    store
        .write(|tx| {
            tx.sessions().put(&record)?;
            set_coverage(tx)
        })
        .unwrap();
    assert_eq!(stems(&store, "reservation"), 1);

    let mut cited = entry("notes-1", T0);
    cited.cite.as_mut().unwrap().message = Some(source.message.clone());
    store
        .write(|tx| tx.erase_entry_residue(&cited, &[]))
        .unwrap();
    assert_eq!(stems(&store, "reservation"), 0);
    assert_eq!(stems(&store, "speak"), 1);
    assert!(read_coverage().is_none());
    assert_eq!(
        write(&store, std::slice::from_ref(&source), &redactor).unwrap(),
        0
    );
    store
        .write(|tx| {
            set_coverage(tx)?;
            tx.erase_session(&record.id, None, T0, || Ok(false))
                .map(drop)
        })
        .unwrap();
    assert_eq!(stems(&store, "speak"), 0);
    assert!(read_coverage().is_none());
    assert!(write(&store, &[retained], &redactor).is_err());
}

#[test]
fn withdrawing_group_consent_erases_group_turns_without_touching_catalog_sources() {
    let dir = private_tempdir();
    let store = Store::open(dir.path());
    let group_turn = turn("group", None, "gathering");
    let common = turn("pass", Some(1), "reserved");
    let redactor = Redactor::default();
    store
        .write(|tx| {
            tx.messages()
                .put(std::slice::from_ref(&common), &redactor)?;
            tx.groups()
                .rows("capture group turns in", |rows| {
                    Ok(rows.store_selected(&common.session, vec![&group_turn], &redactor)?)
                })
                .map(drop)
        })
        .unwrap();
    assert_eq!(stems(&store, "gather"), 0);
    assert_eq!(stems(&store, "reserving"), 1);
    let tokens = || [String::from("gather")];
    assert_eq!(
        store
            .read()
            .messages()
            .search(&tokens())
            .unwrap()
            .matches
            .len(),
        1
    );
    store
        .write(|tx| {
            tx.groups().rows("withdraw group turns from", |rows| {
                assert_eq!(rows.erase_group_turns(&common.session)?, 1);
                rows.optimize_search()?;
                Ok(rows.truncate_wal()?)
            })
        })
        .unwrap();
    assert!(
        store
            .read()
            .messages()
            .search(&tokens())
            .unwrap()
            .matches
            .is_empty()
    );
    assert_eq!(stems(&store, "reserving"), 1);
}
