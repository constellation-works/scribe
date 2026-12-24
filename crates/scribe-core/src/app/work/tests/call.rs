//! The time limit of one call. At the public boundary the limit is five
//! minutes, so the test of it is here, where a request names its own
//! (STD-04 R23): the rest of a call is tested through `scribe status
//! --check` (`crates/scribe/tests/work.rs`).
#![expect(
    clippy::disallowed_methods,
    reason = "the test stages a substitute provider and a sign-in in a temporary directory"
)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::app::work::call::{Failed, Request, call};
use crate::composition::Context;
use crate::store::SignInFile;

fn write(path: &Path, content: &str, mode: u32) {
    std::fs::write(path, content).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[test]
fn a_provider_that_does_not_answer_is_stopped_at_the_time_limit() {
    let dir = tempfile::tempdir().unwrap();
    let dir = std::fs::canonicalize(dir.path()).unwrap();
    let root = dir.join("root");
    std::fs::create_dir_all(root.join("sign-in")).unwrap();
    for folder in [&root, &root.join("sign-in")] {
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    write(
        &root.join("sign-in/claude-code"),
        "sk-ant-invented-0123456789\n",
        0o600,
    );
    let program = dir.join("claude");
    // It ignores the polite stop, so only the kill ends it.
    write(
        &program,
        "#!/bin/sh\ntrap '' TERM\necho partial\nsleep 60\n",
        0o700,
    );
    let ctx = Context::at(root, None);
    let Ok(SignInFile::Ready(sign_in)) = ctx.store().claude_sign_in() else {
        panic!("the staged sign-in is not ready");
    };
    let request = Request {
        program: &program,
        sign_in: &sign_in,
        stdin: b"invented\n",
        schema: r#"{"type":"object"}"#,
        deadline: Duration::from_secs(1),
        cap: 1024,
        worker: None,
    };
    let started = Instant::now();

    let outcome = call(&ctx, &request);

    match outcome {
        // No sandbox on this machine: nothing ran, so there is no limit to
        // see. On hosted CI that is a failure: the test must run there.
        Err(Failed::Unconfined(..)) => assert!(
            std::env::var("CI").as_deref() != Ok("true"),
            "this machine cannot confine a run, and on hosted CI this test must run"
        ),
        Err(failed) => {
            assert_eq!(failed.code(), "call_timed_out", "{}", failed.detail());
            assert!(
                started.elapsed() < Duration::from_secs(30),
                "{:?}",
                started.elapsed()
            );
        }
        Ok(answer) => panic!("answered: {answer}"),
    }
}
