//! The worker's lock at the store's own boundary. Two real workers that
//! meet, and one that is killed, are tested through `scribe work`; here is
//! what the lock itself promises (STD-04 R23).

use std::os::unix::fs::MetadataExt as _;

use crate::testing::private_tempdir;
use crate::{Store, WorkerTurn};

/// Whether a second worker, on a thread of its own as another process would
/// be, gets the lock.
fn second_gets_it(root: &std::path::Path) -> bool {
    std::thread::scope(|scope| {
        scope
            .spawn(|| matches!(Store::open(root).lock_worker(), Ok(WorkerTurn::Ours(_))))
            .join()
            .unwrap()
    })
}

/// While one worker holds the lock a second gets none, without waiting,
/// and is told who holds it. Once the first ends the next gets it, and the
/// lock file is still the same file: it is never deleted.
#[test]
fn a_second_worker_gets_no_lock_until_the_first_ends() {
    let dir = private_tempdir();
    let store = Store::open(dir.path());
    let lock_file = dir.path().join("locks/worker.lock");

    let first = store.lock_worker().unwrap();
    assert!(matches!(first, WorkerTurn::Ours(_)));
    let created = std::fs::metadata(&lock_file).unwrap();
    let holder = std::thread::scope(|scope| {
        scope
            .spawn(|| match Store::open(dir.path()).lock_worker() {
                Ok(WorkerTurn::Taken { holder }) => holder,
                other => panic!("a second worker got {other:?}"),
            })
            .join()
            .unwrap()
    });
    let holder = holder.expect("the holder is recorded");
    assert!(
        holder.contains(&std::process::id().to_string()) && holder.contains("scribe work"),
        "{holder}"
    );
    assert!(!second_gets_it(dir.path()));

    drop(first);
    assert!(second_gets_it(dir.path()));
    let kept = std::fs::metadata(&lock_file).unwrap();
    assert_eq!(kept.ino(), created.ino(), "the lock file was replaced");
    assert_eq!(kept.mode() & 0o777, 0o600);
}

/// The worker that holds the lock is found by reading the lock file's
/// record, which the kit writes: its process and when it began. Nothing
/// is locked by the look, a released lock names nobody, and a record that
/// a killed worker left counts only while a process has its id.
#[test]
fn the_running_worker_is_read_from_the_lock_file_without_locking() {
    let dir = private_tempdir();
    let store = Store::open(dir.path());
    assert_eq!(store.worker_running().unwrap(), None, "no lock file yet");

    let before = time::OffsetDateTime::now_utc() - time::Duration::seconds(1);
    let held = store.lock_worker().unwrap();
    let running = store.worker_running().unwrap().expect("a worker runs");
    assert_eq!(running.pid, std::process::id());
    assert!(running.since >= before && running.since <= time::OffsetDateTime::now_utc());
    // The look took no lock: the holder still has it, and a second worker
    // is still refused for that reason alone.
    assert!(!second_gets_it(dir.path()));
    drop(held);
    assert_eq!(store.worker_running().unwrap(), None, "the lock is free");
    assert!(second_gets_it(dir.path()), "the look left the lock free");

    let lock_file = dir.path().join("locks/worker.lock");
    let left = |pid: u32, label: &str| {
        let record = format!(
            "{{\"pid\":{pid},\"start\":1,\"time\":\"2026-12-24T03:00:00Z\",\"label\":\"{label}\"}}\n"
        );
        std::fs::write(&lock_file, record).unwrap();
        store.worker_running().unwrap()
    };
    // No process has this id: the worker that wrote the record is gone.
    assert_eq!(left(i32::MAX.cast_unsigned(), "scribe work"), None);
    assert_eq!(
        left(std::process::id(), "scribe work").map(|running| running.since),
        Some(time::macros::datetime!(2026-12-24 03:00 UTC))
    );
    assert_eq!(left(std::process::id(), "another program"), None);
    std::fs::write(&lock_file, "{\"pid\":").unwrap();
    assert_eq!(store.worker_running().unwrap(), None, "a torn record");
}
