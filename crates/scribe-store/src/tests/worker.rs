//! The worker's lock at the store's own boundary. Two real workers that
//! meet, and one that is killed, are tested through `scribe work`; here is
//! what the lock itself promises (STD-04 R23).
//!
//! So is what the lock's holder may remove. `scribe work` shows that a
//! later worker removes the folder a stopped or killed one left. That it
//! removes nothing else cannot be staged there, where no test can put
//! another thing at a worker's folder while the worker is gone. Here the
//! closure of [`Store::with_recorded_workdir`] is that moment: inside it
//! the folder and its record both exist, as after a worker that ended
//! before its run returned. It is the only guard of what lies at a path
//! outside the store (STD-04 R25).

use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use time::{Duration, OffsetDateTime};

use crate::driver::file::{Seen, Workdir};
use crate::testing::private_tempdir;
use crate::{Store, Swept, WorkerLock, WorkerTurn};

/// A time a test's working folders are made at.
const MADE: OffsetDateTime = time::macros::datetime!(2026-12-24 03:00 UTC);

/// The worker's lock on `store`.
fn lock(store: &Store) -> WorkerLock {
    match store.lock_worker().unwrap() {
        WorkerTurn::Ours(lock) => lock,
        WorkerTurn::Taken { holder } => panic!("the lock is taken: {holder:?}"),
    }
}

/// What a removal reports: folders removed, and records left.
const fn swept(removed: usize, left: usize) -> Swept {
    Swept { removed, left }
}

/// The records of working folders under `root`.
fn records(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(root.join("runs")) else {
        return Vec::new();
    };
    entries.map(|entry| entry.unwrap().path()).collect()
}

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
        holder.contains(&std::process::id().to_string()) && holder.contains("scribe summary run"),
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
    for label in ["scribe work", "scribe summary run"] {
        assert_eq!(left(i32::MAX.cast_unsigned(), label), None);
        assert_eq!(
            left(std::process::id(), label).map(|running| running.since),
            Some(time::macros::datetime!(2026-12-24 03:00 UTC))
        );
    }
    assert_eq!(left(std::process::id(), "another program"), None);
    std::fs::write(&lock_file, "{\"pid\":").unwrap();
    assert_eq!(store.worker_running().unwrap(), None, "a torn record");
}

/// A folder that is on record is left while it is younger than the limit
/// its holder names, and then removed with everything in it. A link inside
/// it is removed, never what the link points at.
#[test]
fn a_left_folder_goes_only_once_it_is_older_than_the_limit() {
    let dir = private_tempdir();
    let store = Store::open(dir.path());
    let lock = lock(&store);
    let outside = dir.path().join("outside");
    std::fs::write(&outside, "kept").unwrap();

    store
        .with_recorded_workdir(MADE, |work| {
            assert_eq!(std::fs::metadata(work).unwrap().mode() & 0o7777, 0o700);
            std::fs::create_dir(work.join("deep")).unwrap();
            std::fs::write(work.join("deep/written"), "a provider's words").unwrap();
            std::os::unix::fs::symlink(&outside, work.join("deep/link")).unwrap();
            assert_eq!(records(dir.path()).len(), 1);

            // Made at the limit or after it: left.
            assert_eq!(lock.remove_left_workdirs(Some(MADE)).unwrap(), swept(0, 1));
            assert!(work.join("deep/written").exists());
            assert_eq!(records(dir.path()).len(), 1);

            let after = MADE + Duration::seconds(1);
            assert_eq!(lock.remove_left_workdirs(Some(after)).unwrap(), swept(1, 0));
            assert!(!work.exists());
        })
        .unwrap();

    assert_eq!(std::fs::read_to_string(&outside).unwrap(), "kept");
    assert_eq!(records(dir.path()), Vec::<PathBuf>::new());
}

/// A run that returns removes its folder and its record itself, and a
/// store that never recorded a folder gets no folder of records from a
/// worker that looks for leftovers.
#[test]
fn a_run_that_returns_leaves_no_folder_and_no_record() {
    let dir = private_tempdir();
    let store = Store::open(dir.path());
    let lock = lock(&store);
    assert!(!store.workdirs_recorded().unwrap());
    assert_eq!(lock.remove_left_workdirs(Some(MADE)).unwrap(), swept(0, 0));
    assert_eq!(lock.remove_left_workdirs(None).unwrap(), swept(0, 0));
    assert!(!dir.path().join("runs").exists());

    let work = store
        .with_recorded_workdir(MADE, Path::to_path_buf)
        .unwrap();

    assert!(!work.exists());
    assert_eq!(records(dir.path()), Vec::<PathBuf>::new());
}

/// What lies at a recorded path is removed only when it is the folder that
/// was made. A link put there is not followed, and another folder put there
/// is not touched; the record goes, since it proves nothing any more.
#[test]
fn a_link_or_another_folder_at_the_recorded_path_is_never_removed() {
    let dir = private_tempdir();
    let store = Store::open(dir.path());
    let lock = lock(&store);
    let later = MADE + Duration::hours(1);
    let target = dir.path().join("target");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("kept"), "kept").unwrap();
    let aside = dir.path().join("aside");

    // A link where the folder was.
    store
        .with_recorded_workdir(MADE, |work| {
            std::fs::rename(work, &aside).unwrap();
            std::os::unix::fs::symlink(&target, work).unwrap();

            assert_eq!(lock.remove_left_workdirs(Some(later)).unwrap(), swept(0, 0));

            assert!(std::fs::symlink_metadata(work).unwrap().is_symlink());
            assert_eq!(
                std::fs::read_to_string(target.join("kept")).unwrap(),
                "kept"
            );
            assert_eq!(records(dir.path()), Vec::<PathBuf>::new());
            std::fs::remove_file(work).unwrap();
        })
        .unwrap();
    std::fs::remove_dir(&aside).unwrap();

    // Another folder of the same user where the folder was.
    store
        .with_recorded_workdir(MADE, |work| {
            std::fs::rename(work, &aside).unwrap();
            std::fs::create_dir(work).unwrap();
            std::fs::write(work.join("kept"), "kept").unwrap();

            assert_eq!(lock.remove_left_workdirs(Some(later)).unwrap(), swept(0, 0));

            assert_eq!(std::fs::read_to_string(work.join("kept")).unwrap(), "kept");
            assert_eq!(records(dir.path()), Vec::<PathBuf>::new());
        })
        .unwrap();
}

/// `summaries off` removes without the age rule: a folder made this moment
/// goes. The rule of what may be removed is the same: a link at a recorded
/// path stays, and a record that cannot be read is left and counted.
#[test]
fn without_the_age_rule_a_new_folder_goes_and_a_link_still_stays() {
    let dir = private_tempdir();
    let store = Store::open(dir.path());
    let lock = lock(&store);
    let target = dir.path().join("target");
    std::fs::create_dir(&target).unwrap();
    let aside = dir.path().join("aside");

    store
        .with_recorded_workdir(MADE, |work| {
            assert!(store.workdirs_recorded().unwrap());
            assert_eq!(lock.remove_left_workdirs(None).unwrap(), swept(1, 0));
            assert!(!work.exists());
            assert!(!store.workdirs_recorded().unwrap());
        })
        .unwrap();

    store
        .with_recorded_workdir(MADE, |work| {
            std::fs::rename(work, &aside).unwrap();
            std::os::unix::fs::symlink(&target, work).unwrap();
            let unread = dir.path().join("runs/unread.json");
            std::fs::write(&unread, "not a record").unwrap();
            std::fs::set_permissions(&unread, std::fs::Permissions::from_mode(0o600)).unwrap();

            assert_eq!(lock.remove_left_workdirs(None).unwrap(), swept(0, 1));

            assert!(std::fs::symlink_metadata(work).unwrap().is_symlink());
            assert!(target.is_dir());
            assert_eq!(records(dir.path()), [unread]);
            std::fs::remove_file(work).unwrap();
        })
        .unwrap();
}

/// A wait for the lock ends when the time asked for is over, without the
/// lock, and gets the lock as soon as its holder ends.
#[test]
fn the_lock_is_waited_for_only_as_long_as_asked() {
    let dir = private_tempdir();
    let store = Store::open(dir.path());
    let held = lock(&store);
    let wait = |millis| {
        std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let wait = std::time::Duration::from_millis(millis);
                    let began = std::time::Instant::now();
                    let turn = Store::open(dir.path()).lock_worker_within(wait).unwrap();
                    (matches!(turn, WorkerTurn::Ours(_)), began.elapsed())
                })
                .join()
                .unwrap()
        })
    };

    let (ours, took) = wait(200);
    assert!(!ours);
    assert!(took >= std::time::Duration::from_millis(200), "{took:?}");
    assert!(took < std::time::Duration::from_secs(10), "{took:?}");

    drop(held);
    let (ours, took) = wait(30_000);
    assert!(ours);
    assert!(took < std::time::Duration::from_secs(10), "{took:?}");
}

/// The folder that was made is told from anything else by what it is, who
/// owns it and where it lies. No test can make a folder of another user, so
/// that row is checked on the rule itself.
#[test]
fn only_the_same_folder_of_the_same_owner_counts_as_the_one_made() {
    let made = Workdir {
        path: PathBuf::from("/nonexistent/scribe-run-invented"),
        device: 7,
        inode: 11,
    };
    let same = Seen {
        directory: true,
        owner: 501,
        device: 7,
        inode: 11,
    };
    assert!(same.is(&made, 501));
    for (case, seen) in [
        (
            "a link or a file",
            Seen {
                directory: false,
                ..same
            },
        ),
        ("another owner", Seen { owner: 0, ..same }),
        ("another device", Seen { device: 8, ..same }),
        ("another inode", Seen { inode: 12, ..same }),
    ] {
        assert!(!seen.is(&made, 501), "{case}");
    }
}
