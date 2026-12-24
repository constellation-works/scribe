//! The summary switch and the daily count, at the store's own boundary:
//! `apply` and the worker both decide by these calls, and the command that
//! sets the switch comes with the worker (STD-04 R23).

use time::macros::{date, datetime};

use crate::testing::private_tempdir;
use crate::{Provider, Store, Summaries, SummarySwitch, WorkerEnd, WorkerSetup};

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

/// What was recorded for a provider's runs is read back whole, its paths
/// sorted by name. A second record replaces the launcher and every path.
/// The paths are the user's: another provider's record replaces them too
/// and leaves the first provider's launcher. A store that does not exist
/// yet has none.
#[test]
fn a_recorded_setup_is_replaced_whole_by_the_next() {
    let dir = private_tempdir();
    let store = Store::open(dir.path());
    let read = |provider| store.read().sessions().worker_setup(provider).unwrap();
    let paths = || store.read().sessions().worker_paths().unwrap();
    assert_eq!(read(Provider::ClaudeCode), None);
    assert_eq!(paths(), []);
    let record = |provider, setup: &WorkerSetup| {
        store
            .write(|tx| tx.sessions().record_worker_setup(provider, setup))
            .unwrap();
    };
    let pair = |name: &str, path: &str| (String::from(name), String::from(path));

    let first = WorkerSetup {
        launcher: Some(String::from("/invented/bin/claude")),
        paths: vec![
            pair("CLAUDE_CONFIG_DIR", "/invented/claude"),
            pair("SSL_CERT_FILE", "/invented/ca.pem"),
        ],
        recorded: datetime!(2026-12-23 10:00 UTC),
    };
    record(Provider::ClaudeCode, &first);
    assert_eq!(read(Provider::ClaudeCode), Some(first.clone()));
    assert_eq!(paths(), first.paths);
    assert_eq!(read(Provider::Codex), None);

    let second = WorkerSetup {
        launcher: None,
        paths: vec![pair("HOME", "/invented/home")],
        recorded: datetime!(2026-12-24 10:00 UTC),
    };
    record(Provider::ClaudeCode, &second);
    assert_eq!(read(Provider::ClaudeCode), Some(second.clone()));

    let other = WorkerSetup {
        launcher: Some(String::from("/invented/bin/codex")),
        paths: Vec::new(),
        recorded: datetime!(2026-12-25 10:00 UTC),
    };
    record(Provider::Codex, &other);
    assert_eq!(read(Provider::Codex), Some(other));
    assert_eq!(
        read(Provider::ClaudeCode),
        Some(WorkerSetup {
            paths: Vec::new(),
            ..second
        })
    );
}

/// The worker's last end is written when its code differs from the one
/// kept, or when the switch has changed since; an end like the one kept
/// writes nothing and leaves the time since when it has held.
#[test]
fn an_end_like_the_one_kept_writes_nothing() {
    let dir = private_tempdir();
    let store = Store::open(dir.path());
    let provider = Provider::ClaudeCode;
    let read = || store.read().sessions().worker_end(provider).unwrap();
    let keep = |code: Option<&str>, hour: u8, changes: u32| {
        let at = datetime!(2026-12-23 00:00 UTC).replace_hour(hour).unwrap();
        store
            .write(|tx| tx.sessions().keep_worker_end(provider, code, at, changes))
            .unwrap()
    };
    let kept = |code: Option<&str>, hour: u8, changes: u32| {
        Some(WorkerEnd {
            code: code.map(String::from),
            since: datetime!(2026-12-23 00:00 UTC).replace_hour(hour).unwrap(),
            changes,
        })
    };
    assert_eq!(read(), None);

    // (code, hour, the switch's counter) and whether it is written.
    let steps = [
        (None, 1, 1, true),
        (None, 2, 1, false),
        (Some("daily_limit"), 3, 1, true),
        (Some("daily_limit"), 4, 1, false),
        (Some("signin_missing"), 5, 1, true),
        // Off and on again: the first end since is kept, the same code or not.
        (Some("signin_missing"), 6, 3, true),
        (None, 7, 3, true),
    ];
    let mut expected = None;
    for (code, hour, changes, written) in steps {
        assert_eq!(keep(code, hour, changes), written, "{code:?} at {hour}");
        if written {
            expected = kept(code, hour, changes);
        }
        assert_eq!(read(), expected, "{code:?} at {hour}");
    }
}

/// When the switch last changed is kept with it, and a set to the position
/// it has leaves that time alone.
#[test]
fn the_time_of_a_switch_is_its_last_change() {
    let dir = private_tempdir();
    let store = Store::open(dir.path());
    let provider = Provider::ClaudeCode;
    let since = || store.read().sessions().summaries_since(provider).unwrap();
    let set_at = |on: bool, hour: u8| {
        let at = datetime!(2026-12-23 00:00 UTC).replace_hour(hour).unwrap();
        store
            .write(|tx| tx.sessions().set_summaries(provider, on, at))
            .unwrap();
    };
    assert_eq!(since(), None);

    set_at(true, 1);
    set_at(true, 2);
    assert_eq!(since(), Some(datetime!(2026-12-23 01:00 UTC)));
    set_at(false, 3);
    assert_eq!(since(), Some(datetime!(2026-12-23 03:00 UTC)));
}
