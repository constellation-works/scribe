//! When the watcher stops a worker, and that its stop works. The 30-minute
//! deadline cannot be waited for through the built binary, so it is tested
//! here (STD-04 R23): what the watcher decides, and a real watcher that
//! fires by time, in a process of its own, during a real confined call.
//! What a stop for a changed switch does is tested through `scribe work`
//! (`crates/scribe/tests/session_pass/work.rs`).
#![expect(
    clippy::disallowed_methods,
    reason = "the tests stage a store, a sign-in and a substitute provider in a temporary \
              directory, and one runs this test program again as the worker"
)]

use std::io::Write as _;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::time::Instant;
use time::{Duration, OffsetDateTime};

use crate::Provider;
use crate::app::work::call::{Failed, Request, call};
use crate::app::work::run::DEADLINE;
use crate::app::work::watch::{Calling, Watch};
use crate::composition::Context;
use crate::store::{SignInFile, Store, WorkerTurn};

/// Names the staged folder to the test that runs as the worker.
const AS_WORKER: &str = "SCRIBE_TEST_WATCHED_WORKER";

/// What the worker says when the machine cannot confine, so nothing ran.
const UNCONFINED: &str = "watched worker: this machine cannot confine";

/// What the worker says when its call came back: the watchdog did not fire.
const NOT_STOPPED: &str = "watched worker: the call came back";

fn write(path: &Path, content: &str, mode: u32) {
    std::fs::write(path, content).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// Whether a process marked `marker` is alive.
fn alive(marker: &str) -> bool {
    let found = std::process::Command::new("pgrep")
        .args(["-f", marker])
        .output()
        .unwrap();
    !found.stdout.is_empty()
}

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

/// The worker of the test below; it does nothing when run with the others.
/// It began three seconds short of its deadline, and makes one confined
/// call to a provider that never answers. Only the watchdog ends it.
#[test]
fn a_worker_whose_deadline_passes_during_a_call() {
    let Some(dir) = std::env::var_os(AS_WORKER) else {
        return;
    };
    let dir = Path::new(&dir);
    let ctx = Context::at(dir.join("root"), None);
    let Ok(SignInFile::Ready(sign_in)) = ctx.store().claude_sign_in() else {
        panic!("the staged sign-in is not ready");
    };
    let calling = Calling::new();
    let watch = Watch {
        root: dir.join("root"),
        provider: Provider::ClaudeCode,
        began: OffsetDateTime::now_utc() - DEADLINE + Duration::seconds(3),
        calling: &calling,
        warn: &|why| {
            let _ = writeln!(std::io::stderr(), "{why}");
        },
    };
    let request = Request {
        program: &dir.join("claude"),
        sign_in: &sign_in,
        stdin: b"invented\n",
        schema: r#"{"type":"object"}"#,
        deadline: std::time::Duration::from_secs(60),
        cap: 1024,
        worker: Some(OffsetDateTime::now_utc()),
    };
    let (_done, ended) = std::sync::mpsc::sync_channel::<()>(1);
    let outcome = std::thread::scope(|scope| {
        scope.spawn(move || watch.run(&ended));
        call(&ctx, &request)
    });
    let came_to = match outcome {
        Err(Failed::Unconfined(..)) => UNCONFINED,
        Ok(_) | Err(_) => NOT_STOPPED,
    };
    let _ = writeln!(std::io::stderr(), "{came_to}");
}

/// A real watcher fires by time: when the deadline passes during a call it
/// says why, the provider is stopped, and the worker ends by the stop
/// signal.
#[test]
fn the_watchdog_ends_a_worker_and_its_provider_at_the_deadline() {
    let dir = tempfile::tempdir().unwrap();
    let dir = std::fs::canonicalize(dir.path()).unwrap();
    let root = dir.join("root");
    std::fs::create_dir_all(root.join("sign-in")).unwrap();
    let tmp = dir.join("tmp");
    std::fs::create_dir(&tmp).unwrap();
    for folder in [&dir, &root, &root.join("sign-in"), &tmp] {
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    write(
        &root.join("sign-in/claude-code"),
        "sk-ant-invented-0123456789\n",
        0o600,
    );
    let marker = format!("scribe-watched-call-{}", std::process::id());
    write(
        &dir.join("claude"),
        &format!("#!/bin/sh\nexec /bin/sh -c 'sleep 60; :' {marker} >/dev/null 2>&1\n"),
        0o700,
    );
    let started = Instant::now();

    let worker = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "app::work::tests::watch::a_worker_whose_deadline_passes_during_a_call",
            "--nocapture",
        ])
        .env(AS_WORKER, &dir)
        // Its working folder is made here, so the test's folder takes it
        // along when it goes.
        .env("TMPDIR", &tmp)
        .output()
        .unwrap();

    let said = String::from_utf8_lossy(&worker.stderr);
    if said.contains(UNCONFINED) {
        // No sandbox on this machine: no call ran, so there was none to
        // stop. On hosted CI that is a failure: the test must run there.
        assert!(
            std::env::var("CI").as_deref() != Ok("true"),
            "this machine cannot confine a run, and on hosted CI the watchdog's test must run"
        );
        return;
    }
    assert_eq!(
        worker.status.signal(),
        Some(nix::sys::signal::Signal::SIGTERM as i32),
        "{:?}: {said}",
        worker.status
    );
    assert!(
        said.contains("scribe work: stopped at its 30-minute limit"),
        "{said}"
    );
    assert!(!alive(&marker), "the provider outlived the worker");
    // Ended by its signal, the worker could not remove its working folder.
    // It is its owner's alone and on record, and the next holder of the
    // worker's lock removes it once it is older than the limit it names.
    let left: Vec<_> = std::fs::read_dir(&tmp)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(left.len(), 1, "{left:?}");
    let mode = std::fs::metadata(&left[0]).unwrap().permissions().mode();
    assert_eq!(mode & 0o7777, 0o700, "{mode:o}");
    let WorkerTurn::Ours(lock) = Store::open(&root).lock_worker().unwrap() else {
        panic!("the ended worker still holds its lock");
    };
    let now = OffsetDateTime::now_utc();
    let young = lock.remove_left_workdirs(Some(now - DEADLINE)).unwrap();
    assert_eq!((young.removed, young.left), (0, 1));
    assert!(left[0].is_dir());
    let old = lock.remove_left_workdirs(Some(now)).unwrap();
    assert_eq!((old.removed, old.left), (1, 0));
    assert!(!left[0].exists());
    // It fired by time, three seconds on, and not at once or at the call's
    // own limit.
    let took = started.elapsed();
    assert!(
        (std::time::Duration::from_secs(2)..std::time::Duration::from_secs(30)).contains(&took),
        "{took:?}"
    );
}
