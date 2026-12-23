//! When the watcher stops a worker. Its 30-minute deadline cannot be waited
//! for through the built binary, so what it decides is tested here (STD-04
//! R23). What a stop does, the line on stderr, the signal, the provider
//! stopped first and the shell that goes on, is tested through `scribe
//! work` (`crates/scribe/tests/session_pass/work.rs`).
#![expect(
    clippy::disallowed_methods,
    reason = "the test stages a store in a temporary directory"
)]

use std::os::unix::fs::PermissionsExt;
use time::{Duration, OffsetDateTime};

use crate::Provider;
use crate::app::work::watch::{Calling, Watch};
use crate::store::Store;

#[test]
fn the_watcher_stops_a_worker_at_its_deadline_or_when_the_switch_changes_in_a_call() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let root = dir.path().join("root");
    let provider = Provider::ClaudeCode;
    let set = |on: bool| {
        Store::open(&root)
            .write(|tx| {
                tx.sessions()
                    .set_summaries(provider, on, OffsetDateTime::now_utc())
            })
            .unwrap()
    };
    let calling = Calling::new();
    let watch = |ago: Duration| Watch {
        root: root.clone(),
        provider,
        began: OffsetDateTime::now_utc() - ago,
        calling: &calling,
        warn: &|_| {},
    };
    let on = set(true);

    // Between calls only the deadline stops a worker.
    assert_eq!(watch(Duration::minutes(29)).stop(), None);
    let late = watch(Duration::minutes(30)).stop().unwrap();
    assert!(late.contains("30-minute limit"), "{late}");

    // During a call, so does any change of the switch.
    calling.began(on.changes);
    assert_eq!(watch(Duration::ZERO).stop(), None);
    set(false);
    let changed = watch(Duration::ZERO).stop().unwrap();
    assert!(changed.contains("changed during a call"), "{changed}");
    // On again is still a change: the call belongs to the switch as it was.
    set(true);
    assert!(watch(Duration::ZERO).stop().is_some());
    calling.ended();
    assert_eq!(watch(Duration::ZERO).stop(), None);
}
