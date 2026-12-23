//! The summary switch and the daily count, at the store's own boundary:
//! `apply` and the worker both decide by these calls, and the command that
//! sets the switch comes with the worker (STD-04 R23).

use time::macros::{date, datetime};

use crate::testing::private_tempdir;
use crate::{Provider, Store, Summaries, SummarySwitch};

fn set(store: &Store, provider: Provider, on: bool) -> SummarySwitch {
    store
        .write(|tx| {
            tx.sessions()
                .set_summaries(provider, on, datetime!(2026-12-23 10:00 UTC))
        })
        .unwrap()
}

fn read(store: &Store, provider: Provider) -> SummarySwitch {
    store.read().sessions().summaries(provider).unwrap()
}

/// Every change adds one to the counter, a set to the same position adds
/// none, a set switch never reads as never set, and providers are apart.
#[test]
fn a_switch_counts_each_change_and_never_returns_to_never_set() {
    let dir = private_tempdir();
    let store = Store::open(dir.path());
    let never = SummarySwitch::default();
    assert_eq!(never.position, Summaries::NeverSet);
    // No store yet, and a store whose schema predates the switch.
    assert_eq!(read(&store, Provider::ClaudeCode), never);

    let steps = [
        (true, Summaries::On, 1),
        (true, Summaries::On, 1),
        (false, Summaries::Off, 2),
        (false, Summaries::Off, 2),
        (true, Summaries::On, 3),
    ];
    for (on, position, changes) in steps {
        let expected = SummarySwitch { position, changes };
        assert_eq!(set(&store, Provider::ClaudeCode, on), expected);
        assert_eq!(read(&store, Provider::ClaudeCode), expected);
        let inside = store
            .write(|tx| tx.sessions().summaries_now(Provider::ClaudeCode))
            .unwrap();
        assert_eq!(inside, expected);
        assert_eq!(read(&store, Provider::Codex), never);
    }
    // Off as the first set is a set too.
    let off = SummarySwitch {
        position: Summaries::Off,
        changes: 1,
    };
    assert_eq!(set(&store, Provider::Codex, false), off);
}

/// A call is counted before it is sent, up to the limit and not past it,
/// and each UTC day has its own count.
#[test]
fn a_day_counts_calls_up_to_its_limit() {
    let dir = private_tempdir();
    let store = Store::open(dir.path());
    let (today, tomorrow) = (date!(2026 - 12 - 23), date!(2026 - 12 - 24));
    let count = |day, limit| {
        store
            .write(|tx| tx.sessions().count_summary_call(day, limit))
            .unwrap()
    };
    let counted = |day| store.read().sessions().summary_calls(day).unwrap();
    assert_eq!(counted(today), 0);

    assert_eq!(count(today, 2), Some(1));
    assert_eq!(count(today, 2), Some(2));
    assert_eq!(count(today, 2), None);
    assert_eq!(counted(today), 2);
    // A limit lowered below the count, and a limit of none.
    assert_eq!(count(today, 1), None);
    assert_eq!(count(tomorrow, 0), None);
    assert_eq!(counted(tomorrow), 0);

    assert_eq!(count(tomorrow, 2), Some(1));
    assert_eq!((counted(today), counted(tomorrow)), (2, 1));
}
