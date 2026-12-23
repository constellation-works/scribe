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
