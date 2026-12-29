//! The time limit of one call, and the refusal of a path that is not
//! physical. At the public boundary the limit is five minutes, so the test
//! of it is here, where a request names its own, and no command gives the
//! sandbox such a path: the worker resolves its links first (STD-04 R23).
//! The rest of a call is tested through `scribe status --check`
//! (`crates/scribe/tests/work.rs`).
#![expect(
    clippy::disallowed_methods,
    reason = "the test stages a substitute provider and a sign-in in a temporary directory"
)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::app::work::call::{Failed, Request, call};
use crate::app::work::confine::{Cell, command};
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

/// A confinement names paths as they are written, so one through a link
/// would confine a run to another place than it starts in.
#[test]
fn a_path_through_a_link_is_refused_before_anything_is_confined() {
    let dir = tempfile::tempdir().unwrap();
    let dir = std::fs::canonicalize(dir.path()).unwrap();
    let (program, work) = (dir.join("claude"), dir.join("work"));
    write(&program, "#!/bin/sh\n", 0o700);
    std::fs::create_dir(&work).unwrap();
    let (program_link, work_link) = (dir.join("launcher"), dir.join("work-link"));
    std::os::unix::fs::symlink(&program, &program_link).unwrap();
    std::os::unix::fs::symlink(&work, &work_link).unwrap();
    let ctx = Context::at(dir.join("root"), None);

    for (program, work, named) in [
        (&program_link, &work, &program_link),
        (&program, &work_link, &work_link),
    ] {
        let cell = Cell {
            program,
            work,
            hidden: &[],
        };
        let refused = command(&ctx, &cell, &[]).expect_err("confined through a link");
        assert_eq!(
            refused.found,
            format!(
                "{} is not a physical path, so a run cannot be confined to it",
                named.display()
            )
        );
        assert_eq!(refused.fix, None);
    }
}
