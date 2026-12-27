//! What `summaries off` does about the working folder of a run, after its
//! switch is written (`work/mod.rs`). Through the command its wait for a
//! worker's lock is ten seconds, so the wait is shortened here (STD-04
//! R23); what an off does to a worker in a call is tested through the
//! binary (`crates/scribe/tests/session_pass/work.rs`).
#![expect(
    clippy::disallowed_methods,
    reason = "the test stages a left working folder in a temporary directory"
)]

use std::os::unix::fs::PermissionsExt as _;
use std::time::{Duration, Instant};
use time::OffsetDateTime;

use crate::Provider;
use crate::app::work::{Command, exec, folder_left_within};
use crate::composition::Context;
use crate::store::WorkerTurn;

/// After `summaries off`, while a worker goes on holding the store: the
/// wait ends when its time is over and the folder is left and said to be.
/// Once the worker has ended, the folder and its record go, however new.
/// While summaries are on nothing is removed or waited for, and with
/// nothing on record nothing is waited for either. The wait is ten seconds
/// through the command, so it is shortened here (STD-04 R23).
#[test]
fn what_a_run_left_goes_after_an_off_once_the_lock_is_free() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let ctx = Context::at(dir.path().join("root"), None);
    let provider = Provider::ClaudeCode;
    let set = |on| {
        exec(
            &ctx,
            Command::Summaries {
                provider,
                on,
                forget_sign_in: false,
                sign_in: None,
            },
        )
        .unwrap();
    };
    // Another thread, as another process would be, while this one holds
    // the lock.
    let left = |wait| {
        let began = Instant::now();
        let left = std::thread::scope(|scope| {
            scope
                .spawn(|| folder_left_within(&ctx, Duration::from_millis(wait)))
                .join()
                .unwrap()
        });
        (left, began.elapsed() < Duration::from_secs(10))
    };
    set(true);
    let WorkerTurn::Ours(lock) = ctx.store().lock_worker().unwrap() else {
        panic!("no worker holds the lock yet");
    };

    ctx.store()
        .with_recorded_workdir(OffsetDateTime::now_utc(), |work| {
            // On: a worker may be in this run.
            assert_eq!(left(30_000), (false, true));
            assert!(work.is_dir());

            set(false);
            assert_eq!(left(200), (true, true));
            assert!(work.is_dir());

            drop(lock);
            assert_eq!(left(200), (false, true));
            assert!(!work.exists());
            assert!(!ctx.store().workdirs_recorded().unwrap());
        })
        .unwrap();

    let WorkerTurn::Ours(_lock) = ctx.store().lock_worker().unwrap() else {
        panic!("the lock is free again");
    };
    assert_eq!(left(30_000), (false, true));
}
