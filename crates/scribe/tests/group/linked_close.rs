// The close of a group linked to a Formation group (ORB-42772): one call ends
// capture and records the handoff Formation froze, or neither.

/// Close `g-1` as `session`, recording `handoff`.
fn linked_close(
    fixture: &Fixture,
    session: &str,
    handoff: &str,
    extra: &[&str],
) -> std::process::Output {
    let args = [
        &["group", "close", "g-1", "--formation-handoff", handoff][..],
        extra,
        &["--json"][..],
    ]
    .concat();
    fixture.check(with_env(&args, "CLAUDE_CODE_SESSION_ID", session), Capture)
}

#[track_caller]
fn assert_linked(out: &std::process::Output, revision: u64) -> Value {
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let group: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        group["formation_handoff"],
        json!({"group": "g-1", "revision": revision})
    );
    assert!(group["closed"].is_string());
    group
}

/// The linked close of `handoff` by `session` is refused with `code`.
fn assert_link_refused(fixture: &Fixture, session: &str, handoff: &str, code: &str) -> Value {
    assert_refused(fixture, session, code, || {
        linked_close(fixture, session, handoff, &[])
    })
}

fn successful_closes(fixture: &Fixture) -> usize {
    group_close_audits(fixture)
        .iter()
        .filter(|line| line["status"] == "success")
        .count()
}

#[test]
fn a_linked_close_ends_capture_and_records_the_handoff_once() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = seated_group();
    let mut rows = vec![
        row(SESSION_A, "u", "user", QUOTE),
        row(SESSION_A, "before", "user", "beforeorchid"),
    ];
    let path = transcript(&fixture, SESSION_A, &rows);
    stop(&fixture, SESSION_A, &path, &[]);
    assert!(
        show_group(&fixture, SESSION_A, "g-1")
            .get("formation_handoff")
            .is_none(),
        "an open group records no link"
    );

    // No Formation group exists here, and the close still succeeds: the
    // reference is stored as stated and attests nothing. A `formation` on the
    // path would leave a mark if anything ran it.
    let bin = fixture.elsewhere("bin");
    fixture.create_private_dir_all(&bin);
    let called = fixture.elsewhere("called");
    let program = bin.join("formation");
    std::fs::write(
        &program,
        format!("#!/bin/sh\ntouch '{}'\n", called.display()),
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut close = fixture.cmd(&[
        "group",
        "close",
        "g-1",
        "--formation-handoff",
        "g-1@7",
        "--json",
    ]);
    close.env("CLAUDE_CODE_SESSION_ID", SESSION_A);
    let mut paths = vec![bin];
    paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
    close.env("PATH", std::env::join_paths(paths).unwrap());
    let closed = assert_linked(&fixture.check(&mut close, Capture), 7);
    assert!(!called.exists());
    // The group names references, and a linked close still writes no text.
    assert!(!closed["related"].as_array().unwrap().is_empty());
    assert!(closed.get("summary").is_none(), "{closed}");

    rows.push(said(SESSION_A, "afterorchid"));
    transcript(&fixture, SESSION_A, &rows);
    stop(&fixture, SESSION_A, &path, &[]);
    let stored = stored_turns(&fixture, SESSION_A);
    assert!(stored.contains(&"before".to_owned()) && !stored.contains(&"afterorchid".to_owned()));

    // The same close again changes nothing, and neither does a standalone one.
    let again = linked_close(&fixture, SESSION_A, "g-1@7", &[]);
    assert!(text(&again.stderr).contains("already closed"));
    assert_eq!(assert_linked(&again, 7), closed);
    assert_linked(&close_as(&fixture, SESSION_A), 7);
    assert_eq!(successful_closes(&fixture), 1);
    // Another revision never replaces it.
    assert_link_refused(&fixture, SESSION_A, "g-1@8", "group_handoff_conflict");

    let shown = fixture.check(Cli(&["group", "show", "g-1"]), Text);
    assert!(shown.contains("g-1@7"), "{shown}");
    let listed = invoke(&fixture, SESSION_A, &["group", "list"], 0);
    assert_eq!(listed["items"][0], closed);
}

#[test]
fn a_linked_close_takes_one_well_formed_handoff_of_this_group_and_no_summary() {
    let fixture = seated_group();
    let before = show_group(&fixture, SESSION_A, "g-1");
    let long = format!("{}@1", "g".repeat(97));
    for handoff in [
        "",
        "g-1",
        "g-1@",
        "@7",
        "g-1@0",
        "g-1@07",
        "g-1@+7",
        "g-1@-7",
        "g-1@7@8",
        " g-1@7",
        "g-1@7 ",
        "g/1@7",
        "g-1@18446744073709551616",
        &long,
    ] {
        let out = linked_close(&fixture, SESSION_A, handoff, &[]);
        assert_eq!(out.status.code(), Some(2), "{handoff:?}");
    }
    for extra in [
        &["--summary", "Done."][..],
        &["--no-summary"],
        &["--if-evidence", "00"],
    ] {
        let out = linked_close(&fixture, SESSION_A, "g-1@7", extra);
        assert_eq!(out.status.code(), Some(2), "{extra:?}");
        assert!(
            text(&out.stderr).contains("cannot be used with"),
            "{extra:?}"
        );
    }
    // A well-formed reference to another Formation group is not guessed to be
    // this one, whatever it is called.
    for handoff in ["g-2@7", "release-review@7", "G-1@7"] {
        assert_link_refused(&fixture, SESSION_A, handoff, "group_handoff_conflict");
    }
    assert_eq!(show_group(&fixture, SESSION_A, "g-1"), before);
}

/// The three callers that may close a group, and the ones that may not, are the
/// same when a closed group is still missing its handoff.
#[test]
fn only_an_authorized_closer_closes_or_supplies_a_missing_handoff() {
    for closed_first in [false, true] {
        let stage = || {
            let fixture = seated_group();
            // B was cleared from A, D is another member and C is none.
            cleared_transcript(&fixture, SESSION_B, SESSION_D, &[SESSION_A]);
            join(&fixture, SESSION_B, "g-1", &[], 0);
            join(&fixture, SESSION_D, "g-1", &[], 0);
            if closed_first {
                assert_eq!(close_as(&fixture, SESSION_A).status.code(), Some(0));
            }
            fixture
        };
        let quote = "please close g-1 now";
        for (closer, extra) in [
            (SESSION_A, &[][..]),
            (SESSION_B, &[]),
            (SESSION_C, &["--quote", quote]),
        ] {
            let fixture = stage();
            transcript(&fixture, SESSION_C, &[row(SESSION_C, "ask", "user", quote)]);
            let before = show_group(&fixture, SESSION_A, "g-1");
            assert_link_refused(&fixture, SESSION_C, "g-1@7", "group_membership");
            assert_link_refused(&fixture, SESSION_D, "g-1@7", "group_membership");
            let out = linked_close(&fixture, closer, "g-1@7", extra);
            let after = assert_linked(&out, 7);
            if closed_first {
                assert_eq!(after["closed"], before["closed"], "{closer}");
                assert_eq!(after["summary"], before["summary"], "{closer}");
                assert!(text(&out.stderr).contains("handoff is now recorded"));
            }
            assert_eq!(successful_closes(&fixture), 1 + usize::from(closed_first));
        }

        // A caller whose own transcript cannot be verified supplies nothing.
        let fixture = stage();
        std::fs::remove_file(transcript_path(&fixture, SESSION_A)).unwrap();
        assert_link_refused(&fixture, SESSION_A, "g-1@7", "group_membership");
    }
}

/// An older build recorded a clear and a replacement alike, so a place in the
/// opener's seat proves nothing, also behind a proved clear.
#[test]
fn a_successor_in_the_openers_seat_alone_cannot_close() {
    for handoff in [None, Some("g-1@7")] {
        let refused = |fixture: &Fixture, session: &str| match handoff {
            None => drop(assert_close_refused(fixture, session)),
            Some(handoff) => {
                drop(assert_link_refused(
                    fixture,
                    session,
                    handoff,
                    "group_membership",
                ));
            }
        };
        let fixture = seated_group();
        join(&fixture, SESSION_B, "g-1", &[], 0);
        older_seat(&fixture, "chief", "chief", &[SESSION_A, SESSION_B]);
        refused(&fixture, SESSION_B);
        // C was cleared from B. With B between them or gone, A is not proved.
        cleared_transcript(&fixture, SESSION_C, SESSION_D, &[SESSION_B]);
        join(&fixture, SESSION_C, "g-1", &[], 0);
        refused(&fixture, SESSION_C);
        invoke(&fixture, SESSION_B, &["group", "leave"], 0);
        refused(&fixture, SESSION_C);
    }
    // A chain of clears keeps its proof when a session between leaves, and
    // loses it with the opener's own membership.
    let fixture = seated_group();
    cleared_transcript(&fixture, SESSION_B, SESSION_D, &[SESSION_A]);
    join(&fixture, SESSION_B, "g-1", &[], 0);
    cleared_transcript(&fixture, SESSION_C, SESSION_D, &[SESSION_B]);
    join(&fixture, SESSION_C, "g-1", &[], 0);
    assert_close_refused(&fixture, SESSION_B);
    invoke(&fixture, SESSION_B, &["group", "leave"], 0);
    let evidence = invoke(&fixture, SESSION_C, &["group", "evidence", "g-1"], 0);
    assert_eq!(evidence["closed"], false);
    invoke(&fixture, SESSION_A, &["group", "leave"], 0);
    assert_close_refused(&fixture, SESSION_C);
}

#[test]
fn an_interrupted_linked_close_leaves_neither_the_cutoff_nor_the_handoff() {
    for closed_first in [false, true] {
        let fixture = seated_group();
        if closed_first {
            assert_eq!(close_as(&fixture, SESSION_A).status.code(), Some(0));
        }
        let before = show_group(&fixture, SESSION_A, "g-1");

        // The audit record cannot be written.
        let audit = fixture.root().join("audit.jsonl");
        let kept = std::fs::read(&audit).unwrap();
        std::fs::remove_file(&audit).unwrap();
        fixture.create_private_dir_all(&audit);
        let out = linked_close(&fixture, SESSION_A, "g-1@7", &[]);
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "audit_start_failed", "{error}");
        assert_eq!(show_group(&fixture, SESSION_A, "g-1"), before);
        std::fs::remove_dir(&audit).unwrap();
        std::fs::write(&audit, kept).unwrap();
        support::make_private(&audit);

        // The commit itself fails.
        support::sql(
            &fixture.root(),
            "CREATE TABLE expected(id INTEGER PRIMARY KEY);
             CREATE TABLE checked(id INTEGER REFERENCES expected(id) DEFERRABLE INITIALLY DEFERRED);
             CREATE TRIGGER check_commit AFTER UPDATE OF formation_handoff ON groups BEGIN
                 INSERT INTO checked VALUES (1);
             END;",
        );
        assert_link_refused(&fixture, SESSION_A, "g-1@7", "store_database");

        support::sql(&fixture.root(), "DROP TRIGGER check_commit;");
        assert_linked(&linked_close(&fixture, SESSION_A, "g-1@7", &[]), 7);
    }
}

#[test]
fn an_older_store_reads_without_a_handoff_and_takes_one_after_the_upgrade() {
    let fixture = seated_group();
    cleared_transcript(&fixture, SESSION_B, SESSION_D, &[SESSION_A]);
    join(&fixture, SESSION_B, "g-1", &[], 0);
    support::sql(
        &fixture.root(),
        "ALTER TABLE groups DROP COLUMN formation_handoff;
         ALTER TABLE group_members DROP COLUMN cleared;
         PRAGMA user_version = 40;",
    );
    let shown = show_group(&fixture, SESSION_A, "g-1");
    assert!(shown.get("formation_handoff").is_none());
    // Before and after the upgrade, a clear the older build did not mark is no
    // proof; the opener's own close needs none.
    for _ in 0..2 {
        assert_link_refused(&fixture, SESSION_B, "g-1@7", "group_membership");
        join(&fixture, SESSION_C, "g-1", &[], 0);
    }
    assert_linked(&linked_close(&fixture, SESSION_A, "g-1@7", &[]), 7);
}
