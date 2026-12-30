//! `scribe store migrate` and `scribe export` from the built binary.
#![allow(clippy::expect_used, clippy::unwrap_used)]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "integration tests stage files, databases, environment and child processes directly"
)]

#[path = "support/store_command.rs"]
mod subject;
mod support;

use serde_json::Value;

use crate::support::command::Exit::Code;
use crate::support::command::Input::Cli;
use subject::*;
use support::command::Exit::{Capture, Success};
use support::{Fixture, text};

#[track_caller]
fn assert_migrate_help(fx: &Fixture, clauses: &[&str]) {
    let out = fx.check(Cli(&["store", "migrate", "--help"]), Success);
    // The help golden checks layout. Here the clauses must agree with the outcomes below.
    let help = text(&out.stdout)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    for clause in clauses {
        assert!(
            help.contains(clause),
            "store migrate --help must document the observed outcome: {clause:?}"
        );
    }
}

fn now_file(fx: &Fixture, stem: &str, extra: &str, body: &str) -> std::path::PathBuf {
    let now = fx.root().join("memory/now");
    fx.create_private_dir_all(&now);
    let file = now.join(format!("{stem}.md"));
    std::fs::write(
        &file,
        format!(
            "---\ndate: 2026-12-05\nkind: event\nsources: [{ON}]\nupdated: 2026-12-04T09:00:00Z\n{extra}---\n{body}\n",
        ),
    )
    .unwrap();
    support::make_private(&file);
    file
}

#[test]
fn unmigrated_file_store_refusal_preserves_the_database_for_an_older_build() {
    for existing_db in [false, true] {
        for args in [
            &["store", "migrate", "--json"][..],
            &[
                "entry",
                "add",
                "--tag",
                "preferences",
                "--author",
                "opus",
                "text",
                "--json",
            ][..],
        ] {
            let fx = Fixture::new();
            let entries = fx.root().join("entries/preferences");
            let sessions = fx.root().join("sessions/2026/11");
            fx.create_private_dir_all(&entries);
            fx.create_private_dir_all(&sessions);
            let entry = entries.join("preferences-1.md");
            let session = sessions.join("s-1.md");
            let control = fx.root().join("control.json");
            for (path, contents) in [
                (
                    &entry,
                    "---\nid: preferences-1\ntag: preferences\n---\nKeep outputs concise.\n",
                ),
                (&session, "---\nid: s-1\n---\nLegacy session body.\n"),
                (
                    &control,
                    "{\"format\":25,\"sessions\":{\"s-1\":{\"on\":false}}}",
                ),
            ] {
                std::fs::write(path, contents).unwrap();
                support::make_private(path);
            }
            let db = fx.root().join("scribe.db");
            if existing_db {
                let conn = rusqlite::Connection::open(&db).unwrap();
                conn.execute_batch(
                    "PRAGMA journal_mode = WAL;
                     CREATE TABLE legacy (value TEXT); INSERT INTO legacy VALUES ('preserved');
                     PRAGMA user_version = 2;",
                )
                .unwrap();
                drop(conn);
                support::make_private(&db);
            }
            let before = existing_db.then(|| std::fs::read(&db).unwrap());
            let out = fx.check(Cli(args), Code(1));
            let err: Value = serde_json::from_slice(&out.stderr).unwrap();
            assert_eq!(err["code"], "store_corrupt", "{args:?}: {err}");
            assert!(
                std::fs::read(&db).ok() == before,
                "{args:?}, existing={existing_db}"
            );
            for sidecar in ["scribe.db-wal", "scribe.db-shm"] {
                assert!(!fx.root().join(sidecar).exists(), "{args:?}: {sidecar}");
            }
            assert!(entry.exists() && session.exists() && control.exists());
        }
    }
}

#[test]
fn migrate_archives_unverified_now_once_and_leaves_verified_files_byte_for_byte() {
    let fx = Fixture::seeded();
    let cwd = fx.elsewhere("project");
    std::fs::create_dir_all(cwd.join(".git")).unwrap();
    std::fs::write(
        cwd.join(".git/config"),
        "[user]\n  name = \"Pemberley Hargrove\" # local name\n",
    )
    .unwrap();
    fx.config("[user]\nname = \"Zephyr Li\"\n");
    let legacy = now_file(
        &fx,
        "2026-12-05-plans",
        "",
        "# ZEPHYR and Pemberley\n\nHARGROVE asked Li. Zephyrus and Pemberleyville stayed.",
    );
    let other = now_file(
        &fx,
        "2026-12-05-dinner",
        "",
        "# Dinner\n\nThe user had plans.",
    );
    let verified = ["happened", "cancelled"].map(|outcome| {
        let file = now_file(
            &fx,
            &format!("2026-12-05-{outcome}"),
            &format!(
                "said: 'I have a deadline on 2026-12-05.'\nclosed: {{outcome: {outcome}, at: '2026-12-05T10:00:00Z', session: {ON}}}\n",
            ),
            "# Deadline\n\nThe user had a deadline.",
        );
        let original = std::fs::read(&file).unwrap();
        (file, original)
    });

    let args = ["store", "migrate", "--json"];
    let out = fx.check(
        support::command::Input::Prepared(fx.cmd(&args).current_dir(&cwd)),
        Success,
    );
    let moved = json(&out);
    assert_eq!(moved["legacy_now"], 2);
    assert_eq!(moved["archives"], 0, "{moved}");
    assert!(!legacy.exists());
    assert!(!other.exists());
    for (file, original) in verified {
        assert_eq!(std::fs::read(file).unwrap(), original);
    }
    assert!(!fx.root().join("memory/milestones").exists());
    let conn = rusqlite::Connection::open(fx.root().join("scribe.db")).unwrap();
    assert_eq!(
        conn.query_row(
            "SELECT count(*) FROM memory_history WHERE kind = 'now' AND reason = 'legacy_unverified'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .unwrap(),
        2
    );
    assert_eq!(
        conn.query_row(
            "SELECT text FROM memory_history WHERE item = '2026-12-05-plans'",
            [],
            |row| row.get::<_, String>(0),
        )
        .unwrap(),
        "the user and the user\nthe user asked Li. Zephyrus and Pemberleyville stayed."
    );
    assert_eq!(
        conn.query_row(
            "SELECT count(*), sum(json_array_length(ops)) FROM memory_journal WHERE done = 1",
            [],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
        )
        .unwrap(),
        (1, 2)
    );
    assert_eq!(
        conn.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        42
    );
    let audit = support::audit_lines(&fx.root());
    assert_eq!(audit.len(), 1, "{audit:?}");
    assert_eq!(audit[0]["command"], "store migrate");
    assert_eq!(audit[0]["status"], "success");
    assert_eq!(audit[0]["target"], "store:memory:legacy_unverified");
    let export = fx.elsewhere("export");
    fx.check(
        Cli(&["export", export.to_str().unwrap(), "--json"]),
        Success,
    );
    let exported_audit: Value =
        serde_json::from_str(&std::fs::read_to_string(export.join("audit.jsonl")).unwrap())
            .unwrap();
    assert_eq!(exported_audit["reason"], "legacy_unverified");
    let stamp: Value =
        serde_json::from_slice(&std::fs::read(fx.root().join("control.json")).unwrap()).unwrap();
    assert_eq!(stamp["format"], 36);

    let before = support::snapshot(&fx.root());
    let again = fx.check(
        support::command::Input::Prepared(fx.cmd(&args).current_dir(&cwd)),
        Code(1),
    );
    let err: Value = serde_json::from_slice(&again.stderr).unwrap();
    assert_eq!(err["code"], "migrate_blocked");
    assert_eq!(support::snapshot(&fx.root()), before);
    assert_migrate_help(
        &fx,
        &[
            "moves unverified now items to memory history",
            "With no archive pending, these two memory steps can run while sessions are switched on.",
        ],
    );
}

#[test]
fn migrate_completes_an_open_journal_alone_and_reports_no_legacy_now_items() {
    let fx = Fixture::seeded();
    assert!(!fx.root().join("memory/now").exists(), "no legacy now file");
    assert!(!fx.root().join(ARCHIVE).exists(), "no archive");
    support::sql(
        &fx.root(),
        "INSERT INTO memory_journal (created, ops, done) VALUES ('2026-11-29T00:00:00Z', '[{\"path\":\"profile.md\",\"content\":\"recovered\\n\"}]', 0)",
    );
    // The seeded session is still on: only archive imports need it off.
    let moved = json(&fx.check(&["migrate", "--json"], Success));
    assert_eq!(moved["legacy_now"], 0, "{moved}");
    assert_eq!(moved["archives"], 0, "{moved}");
    assert_eq!(
        std::fs::read_to_string(fx.root().join("memory/profile.md")).unwrap(),
        "recovered\n"
    );
    let conn = rusqlite::Connection::open(fx.root().join("scribe.db")).unwrap();
    let open: i64 = conn
        .query_row(
            "SELECT count(*) FROM memory_journal WHERE done = 0",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(open, 0, "the journal is closed");
    let retired: i64 = conn
        .query_row(
            "SELECT count(*) FROM memory_history WHERE reason = 'legacy_unverified'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(retired, 0);

    let before = support::snapshot(&fx.root());
    let again = fx.check(&["migrate", "--json"], Code(1));
    let err: Value = serde_json::from_slice(&again.stderr).unwrap();
    assert_eq!(err["code"], "migrate_blocked", "{err}");
    assert!(
        err["error"]
            .as_str()
            .unwrap()
            .contains("nothing to migrate"),
        "{err}"
    );
    assert_eq!(support::snapshot(&fx.root()), before);
    assert_migrate_help(
        &fx,
        &[
            "An open memory journal alone completes and reports zero legacy now items.",
            "The command is refused (migrate_blocked) when there is no work pending:",
        ],
    );
}

#[test]
fn migrate_refuses_while_a_session_is_on_then_imports_the_archive() {
    let fx = Fixture::seeded();
    leave_archive(&fx);
    let out = fx.check(&["migrate", "--json"], Code(1));
    let err: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(err["code"], "migrate_blocked", "{err}");
    assert!(
        err["error"]
            .as_str()
            .unwrap()
            .contains(&format!("session {ON} is switched on")),
        "{err}"
    );
    assert!(
        fx.root()
            .join(ARCHIVE)
            .join(format!("sessions/2026/11/{ON}.md"))
            .is_file(),
        "a refused migrate leaves the archive"
    );
    assert_eq!(archive_rows(&fx), 0);

    support::set_switch(&fx.root(), ON, "on", "0");
    let before = json(&fx.check(
        Cli(&["session", "list", "--include-inactive", "--json"]),
        Success,
    ));
    let moved = json(&fx.check(&["migrate", "--json"], Success));
    assert_eq!(moved["archives"], 1, "{moved}");
    // 3 sessions, 4 entries, control.json, proposals, tags, marks, pickups.
    assert_eq!(moved["archived"], 12, "{moved}");
    // Nothing moves from files any more.
    for count in ["sessions", "switches", "entries", "claims", "tags", "marks"] {
        assert_eq!(moved[count], 0, "{count}: {moved}");
    }
    assert_eq!(moved["moved_to"], Value::Null, "{moved}");
    assert!(!fx.root().join(ARCHIVE).exists(), "the files are removed");
    assert_eq!(archive_rows(&fx), 12);
    assert_eq!(
        json(&fx.check(
            Cli(&["session", "list", "--include-inactive", "--json"]),
            Success
        )),
        before
    );
    let again = fx.check(&["migrate", "--json"], Code(1));
    let err: Value = serde_json::from_slice(&again.stderr).unwrap();
    assert_eq!(err["code"], "migrate_blocked", "{err}");
    assert_migrate_help(
        &fx,
        &["Importing archives is refused (migrate_blocked) while a session is switched on"],
    );
}

#[test]
fn migrate_and_its_success_audit_commit_or_roll_back_together() {
    let fx = Fixture::seeded();
    leave_archive(&fx);
    switch_off(&fx);
    let audit = fx.root().join("audit.jsonl");
    std::fs::create_dir(&audit).unwrap();
    let aborted = fx.check(&["migrate", "--json"], Capture);
    assert_eq!(
        aborted.status.code(),
        Some(1),
        "audit failure must roll back the import: {}",
        text(&aborted.stdout)
    );
    assert!(
        fx.root().join(ARCHIVE).join("entries").is_dir(),
        "files must stay when the import rolls back"
    );
    assert!(fx.root().join(ARCHIVE).join("proposals.json").is_file());
    // Admission precedes even the first schema migration.
    let error: Value = serde_json::from_slice(&aborted.stderr).unwrap();
    assert_eq!(error["code"], "audit_start_failed");
    std::fs::remove_dir(audit).unwrap();
    let moved = json(&fx.check(&["migrate", "--json"], Success));
    assert_eq!(moved["archives"], 1, "{moved}");
    assert!(!fx.root().join(ARCHIVE).exists());
    assert_eq!(archive_rows(&fx), 12);

    let rows = support::audit_lines(&fx.root());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["status"], "success");
    assert_eq!(rows[0]["target"], "store:records");
}

#[test]
fn newer_stamp_without_database_refuses_exports_and_reads() {
    let fx = Fixture::new();
    fx.create_private_dir_all(&fx.root());
    let control = fx.root().join("control.json");
    std::fs::write(&control, b"{\"format\":999}\n").unwrap();
    support::make_private(&control);
    assert!(!fx.root().join("scribe.db").exists());

    for format in ["markdown", "jsonl"] {
        let parent = fx.elsewhere(format);
        let target = parent.join("missing/export");
        let args = if format == "markdown" {
            vec!["export", target.to_str().unwrap(), "--json"]
        } else {
            vec![
                "export",
                "--as",
                "jsonl",
                target.to_str().unwrap(),
                "--json",
            ]
        };
        let out = fx.check(Cli(&args), Code(1));
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "store_too_new", "{format}: {error}");
        assert!(!parent.exists(), "{format} created a target parent");
    }

    for args in [
        &["entry", "list", "--json"][..],
        &["proposal", "list", "--json"],
        &["entry", "tag", "list", "--json"],
        &["session", "list", "--json"],
    ] {
        let out = fx.check(Cli(args), Code(1));
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "store_too_new", "{args:?}: {error}");
    }
    assert!(!fx.root().join("scribe.db").exists());
}

#[test]
#[cfg(unix)]
fn refused_store_exports_leave_missing_targets_and_parents_untouched() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    for refusal in ["store_too_new", "store_symlink", "store_permissions"] {
        let fx = Fixture::seeded();
        let db = fx.root().join("scribe.db");
        match refusal {
            "store_too_new" => {
                let control = fx.root().join("control.json");
                let mut value: Value =
                    serde_json::from_slice(&std::fs::read(&control).unwrap()).unwrap();
                value["format"] = 999.into();
                std::fs::write(control, serde_json::to_vec(&value).unwrap()).unwrap();
            }
            "store_symlink" => {
                let original = fx.elsewhere("database");
                std::fs::rename(&db, &original).unwrap();
                symlink(original, &db).unwrap();
            }
            "store_permissions" => {
                std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o644)).unwrap();
            }
            _ => unreachable!(),
        }
        for format in ["markdown", "jsonl"] {
            let parent = fx.elsewhere(format);
            let target = parent.join("missing/export");
            let args = if format == "markdown" {
                vec!["export", target.to_str().unwrap(), "--json"]
            } else {
                vec![
                    "export",
                    "--as",
                    "jsonl",
                    target.to_str().unwrap(),
                    "--json",
                ]
            };
            let out = fx.check(Cli(&args), Code(1));
            let error: Value = serde_json::from_slice(&out.stderr).unwrap();
            assert_eq!(error["code"], refusal, "{format}: {error}");
            assert!(
                !parent.exists(),
                "{format}: {} was created",
                parent.display()
            );
        }
    }
}

#[test]
fn export_writes_every_session_and_writes_nothing_to_the_store() {
    let fx = Fixture::seeded();
    // Prime the WAL with an ordinary reader. Session reads leave sidecars absent.
    fx.check(Cli(&["entry", "tag", "list"]), Success);
    assert!(fx.root().join("scribe.db-wal").is_file());
    let before = support::snapshot(&fx.root());
    let target = fx.elsewhere("export");
    let out = json(&fx.check(
        Cli(&["export", target.to_str().unwrap(), "--json"]),
        Success,
    ));
    assert_eq!(out["sessions"], 3, "{out}");
    assert_eq!(
        support::snapshot(&fx.root()),
        before,
        "export writes nothing"
    );
    for (month, id) in [
        ("2026/10", "0f8e7a52-3c1d-4b6e-9a2f-5d4c3b2a1e01"),
        ("2026/10", "3d5e7f90-1a2b-4c3d-8e9f-0a1b2c3d4e05"),
        ("2026/11", ON),
    ] {
        let exported =
            std::fs::read_to_string(target.join(format!("sessions/{month}/{id}.md"))).unwrap();
        assert!(exported.starts_with("---\nformat: 36\n"), "{exported}");
        assert!(exported.contains(&format!("\nid: {id}\n")), "{exported}");
    }
    for rel in [
        "entries/decisions/decisions-1.md",
        "entries/preferences/preferences-1.md",
        "proposals.json",
    ] {
        assert!(target.join(rel).is_file(), "{rel} exported");
    }
    assert!(out["entries"] == 4 && out["claims"] == 2, "{out}");
    // JSONL reads the same store.
    let jsonl = fx.elsewhere("jsonl");
    let out = json(&fx.check(
        Cli(&["export", "--as", "jsonl", jsonl.to_str().unwrap(), "--json"]),
        Success,
    ));
    assert_eq!(out["sessions"], 3, "{out}");
    assert!(out["entries"] == 4 && out["claims"] == 2, "{out}");
    let sessions = std::fs::read_to_string(jsonl.join("sessions.jsonl")).unwrap();
    assert_eq!(sessions.lines().count(), 3, "{sessions}");
    assert_eq!(
        support::snapshot(&fx.root()),
        before,
        "export writes nothing"
    );
    // A non-empty target is refused.
    let out = fx.check(
        Cli(&["export", target.to_str().unwrap(), "--json"]),
        Code(1),
    );
    let err: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(err["code"], "export_target_exists", "{err}");
}

#[test]
#[cfg(unix)]
fn export_accepts_an_existing_directory_only_when_it_is_owner_only() {
    use std::os::unix::fs::PermissionsExt;

    let fx = Fixture::seeded();
    let mode =
        |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    for format in ["markdown", "jsonl"] {
        for (bits, accepted) in [
            (0o700, true),
            (0o750, false),
            (0o755, false),
            (0o777, false),
        ] {
            let target = fx.elsewhere(&format!("{format} it's {bits:o}"));
            std::fs::create_dir(&target).unwrap();
            std::fs::set_permissions(&target, std::fs::Permissions::from_mode(bits)).unwrap();
            let shown = target.to_str().unwrap();
            let args = ["export", "--as", format, shown, "--json"];
            if accepted {
                let out = json(&fx.check(Cli(&args), Success));
                assert_eq!(out["sessions"], 3, "{format} {bits:o}: {out}");
            } else {
                let out = fx.check(Cli(&args), Code(1));
                let error: Value = serde_json::from_slice(&out.stderr).unwrap();
                assert_eq!(error["code"], "export_target_exists", "{bits:o}: {error}");
                assert_eq!(std::fs::read_dir(&target).unwrap().count(), 0, "{bits:o}");
                assert_eq!(mode(&target), bits, "{format}: the mode stays as it was");

                // The printed command makes this directory acceptable.
                let message = error["error"].as_str().unwrap();
                let (_, advice) = message.split_once("fix with: ").unwrap();
                let (command, other) = advice.split_once("; or ").unwrap();
                assert_eq!(other, "export into a new directory");
                let mut shell = std::process::Command::new("/bin/sh");
                assert!(shell.args(["-c", command]).status().unwrap().success());
                fx.check(Cli(&args), Success);
            }
            assert_eq!(mode(&target), 0o700, "{format} {bits:o}");
        }
        let created = fx.elsewhere(&format!("{format}-new"));
        let args = [
            "export",
            "--as",
            format,
            created.to_str().unwrap(),
            "--json",
        ];
        fx.check(Cli(&args), Success);
        assert_eq!(mode(&created), 0o700, "{format}");
    }
}

#[test]
#[cfg(unix)]
fn export_refuses_a_target_that_leads_to_an_existing_directory() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let fx = Fixture::seeded();
    let base = fx.elsewhere("base");
    let other = base.join("other");
    let private = fx.elsewhere("private");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::create_dir(&private).unwrap();
    for (path, bits) in [(&base, 0o755), (&other, 0o755), (&private, 0o700)] {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(bits)).unwrap();
    }
    symlink(&private, fx.elsewhere("link")).unwrap();
    symlink(&base, fx.elsewhere("full-link")).unwrap();
    let before = [support::snapshot(&base), support::snapshot(&private)];

    for format in ["markdown", "jsonl"] {
        for (target, reason) in [
            ("base/other/missing/..", "goes back up with `..`"),
            ("base/missing/../other", "goes back up with `..`"),
            ("base/other/missing/../new", "goes back up with `..`"),
            ("link", "is not a directory"),
            ("link/", "is not a directory"),
            ("full-link/", "is not a directory"),
        ] {
            let target = format!("{}/{target}", fx.elsewhere("").display());
            let out = fx.check(Cli(&["export", "--as", format, &target, "--json"]), Capture);
            assert_eq!(out.status.code(), Some(1), "{format} {target}");
            let error: Value = serde_json::from_slice(&out.stderr).unwrap();
            assert_eq!(error["code"], "export_target_exists", "{target}: {error}");
            let message = error["error"].as_str().unwrap();
            assert!(message.contains(reason), "{target}: {message}");
            let after = [support::snapshot(&base), support::snapshot(&private)];
            assert_eq!(after, before, "{format} {target}: nothing is created");
        }
    }
}

#[test]
#[cfg(unix)]
fn export_creates_a_new_directory_at_any_ordinary_path() {
    use std::os::unix::fs::PermissionsExt;

    let fx = Fixture::seeded();
    let cwd = fx.elsewhere("work");
    std::fs::create_dir(&cwd).unwrap();
    for (target, created) in [
        ("../beside", "beside"),
        ("../missing/new", "missing/new"),
        ("deep/er/new/", "work/deep/er/new"),
        ("./here", "work/here"),
        ("-dash", "work/-dash"),
    ] {
        let args = ["export", "--json", "--", target];
        let mut command = fx.cmd(&args);
        let input = support::command::Input::Prepared(command.current_dir(&cwd));
        let out = json(&fx.check(input, Success));
        assert_eq!(out["sessions"], 3, "{target}: {out}");
        let created = fx.elsewhere(created);
        let mode = std::fs::metadata(&created).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700, "{target}");
        assert!(created.join("control.json").is_file(), "{target}");
    }

    // An existing directory whose name starts with a dash: the printed
    // command takes the name as a name.
    let dash = cwd.join("-open");
    std::fs::create_dir(&dash).unwrap();
    std::fs::set_permissions(&dash, std::fs::Permissions::from_mode(0o755)).unwrap();
    let args = ["export", "--json", "--", "-open"];
    let mut command = fx.cmd(&args);
    let input = support::command::Input::Prepared(command.current_dir(&cwd));
    let out = fx.check(input, Code(1));
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    let message = error["error"].as_str().unwrap();
    let (_, advice) = message.split_once("fix with: ").unwrap();
    let (fix, _) = advice.split_once("; or ").unwrap();
    let mut shell = std::process::Command::new("/bin/sh");
    let status = shell.args(["-c", fix]).current_dir(&cwd).status().unwrap();
    assert!(status.success(), "{fix}");
    let mode = std::fs::metadata(&dash).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700, "{fix}");
}

#[test]
fn exports_skip_a_torn_audit_line_after_a_successful_append() {
    use std::io::Write as _;

    let fx = Fixture::seeded();
    leave_archive(&fx);
    // Record a valid failure before the interrupted append.
    fx.check(&["migrate", "--json"], Code(1));
    let log = fx.root().join("audit.jsonl");
    let before = std::fs::read(&log).unwrap();
    let damaged_line = before.iter().filter(|&&byte| byte == b'\n').count() + 1;
    std::fs::OpenOptions::new()
        .append(true)
        .open(&log)
        .unwrap()
        .write_all(b"{\"format\":")
        .unwrap();
    switch_off(&fx);
    fx.check(&["migrate", "--json"], Success);
    // The export names the log by its resolved path: on macOS the temporary
    // root spells /var, which resolves to /private/var.
    let resolved_log = log.canonicalize().unwrap();
    let live = std::fs::read(&log).unwrap();
    assert!(
        live.windows(b"{\"format\":\n".len())
            .any(|bytes| bytes == b"{\"format\":\n")
    );

    for format in ["markdown", "jsonl"] {
        let target = fx.elsewhere(format);
        let out = json(&fx.check(
            Cli(&["export", "--as", format, target.to_str().unwrap(), "--json"]),
            Success,
        ));
        assert_eq!(out["sessions"], 3, "{out}");
        assert_eq!(out["audit_lines"], 2, "{out}");
        assert_eq!(
            out["skipped"],
            serde_json::json!([format!("{}:{damaged_line}", resolved_log.display())])
        );
        let rows: Vec<Value> = std::fs::read_to_string(target.join("audit.jsonl"))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["status"], "failure");
        assert_eq!(rows[1]["status"], "success");
        assert_eq!(std::fs::read(&log).unwrap(), live);

        for mode in ["default", "auto"] {
            let target = fx.elsewhere(&format!("{format}-{mode}"));
            let mut args = vec!["export", "--as", format, target.to_str().unwrap()];
            if mode == "auto" {
                args.extend(["--format", "auto"]);
            }
            let output = fx.check(Cli(&args), Success);
            let stderr = text(&output.stderr);
            assert!(
                stderr.contains(&format!("{}:{damaged_line}", resolved_log.display())),
                "{stderr}"
            );
            assert!(
                stderr.contains("warning: skipped") && stderr.contains("repair"),
                "{stderr}"
            );
            let paths = text(&output.stdout);
            let paths: Vec<_> = paths.lines().collect();
            assert!(paths.contains(&"audit.jsonl"), "{paths:?}");
            assert!(
                paths.iter().all(|path| target.join(path).is_file()),
                "{paths:?}"
            );
            let audit = std::fs::read_to_string(target.join("audit.jsonl")).unwrap();
            assert_eq!(audit.lines().count(), 2, "{audit}");
        }
    }
}

#[test]
fn an_unterminated_audit_tail_is_unreported_until_an_append_terminates_it() {
    use std::io::Write as _;

    let fx = Fixture::seeded();
    leave_archive(&fx);
    // Record a valid failure, then leave an interrupted append: a fragment
    // with no LF, as a crash or short write mid-append leaves it.
    fx.check(&["migrate", "--json"], Code(1));
    let log = fx.root().join("audit.jsonl");
    std::fs::OpenOptions::new()
        .append(true)
        .open(&log)
        .unwrap()
        .write_all(b"{\"format\":")
        .unwrap();
    let torn = std::fs::read(&log).unwrap();
    let fragment_line = torn.iter().filter(|&&byte| byte == b'\n').count() + 1;
    // The export names the log by its resolved path (see the torn-line test).
    let resolved_log = log.canonicalize().unwrap();
    let skipped = serde_json::json!([format!("{}:{fragment_line}", resolved_log.display())]);

    // Before the next append the lock-free reader reads only through the last
    // LF: the fragment is omitted and nothing is reported.
    for format in ["markdown", "jsonl"] {
        let target = fx.elsewhere(&format!("{format}-before"));
        let out = json(&fx.check(
            Cli(&["export", "--as", format, target.to_str().unwrap(), "--json"]),
            Success,
        ));
        assert_eq!(out["audit_lines"], 1, "{out}");
        assert_eq!(out["skipped"], serde_json::json!([]), "{out}");
        assert_eq!(
            std::fs::read(&log).unwrap(),
            torn,
            "export leaves the live log"
        );
    }

    // The next append closes the fragment with an LF, so it becomes a
    // terminated corrupt row at its physical line and is reported.
    fx.check(&["migrate", "--json"], Code(1));
    let appended = std::fs::read(&log).unwrap();
    assert_eq!(
        appended.get(torn.len()),
        Some(&b'\n'),
        "the append closes it"
    );
    for format in ["markdown", "jsonl"] {
        let target = fx.elsewhere(&format!("{format}-after"));
        let out = json(&fx.check(
            Cli(&["export", "--as", format, target.to_str().unwrap(), "--json"]),
            Success,
        ));
        assert_eq!(out["audit_lines"], 2, "{out}");
        assert_eq!(out["skipped"], skipped, "{out}");
        assert_eq!(
            std::fs::read(&log).unwrap(),
            appended,
            "export leaves the live log"
        );
    }
}

#[test]
fn a_valid_audit_tail_missing_only_its_lf_is_exported_once_an_append_terminates_it() {
    let fx = Fixture::seeded();
    leave_archive(&fx);
    // A valid record is a start line and an outcome line. Lose only the
    // outcome's LF: a short append that wrote the whole JSON value and
    // stopped before the delimiter.
    fx.check(&["migrate", "--json"], Code(1));
    let log = fx.root().join("audit.jsonl");
    let full = std::fs::read(&log).unwrap();
    assert_eq!(full.last(), Some(&b'\n'));
    let torn = &full[..full.len() - 1];
    std::fs::write(&log, torn).unwrap();
    let statuses = |target: &std::path::Path| -> Vec<String> {
        let audit = std::fs::read_to_string(target.join("audit.jsonl")).unwrap();
        audit
            .lines()
            .map(|line| {
                let row: Value = serde_json::from_str(line).unwrap();
                row["status"].as_str().unwrap().to_owned()
            })
            .collect()
    };

    // Unterminated, the valid outcome is ignored like any other fragment: the
    // start stands alone as an unknown record and nothing is skipped.
    for format in ["markdown", "jsonl"] {
        let target = fx.elsewhere(&format!("{format}-before"));
        let out = json(&fx.check(
            Cli(&["export", "--as", format, target.to_str().unwrap(), "--json"]),
            Success,
        ));
        assert_eq!(out["skipped"], serde_json::json!([]), "{out}");
        assert_eq!(statuses(&target), ["unknown"], "{out}");
        assert_eq!(std::fs::read(&log).unwrap(), torn, "export leaves the log");
    }

    // The next append adds only the missing LF, so the tail is a terminated
    // row that validates normally: it pairs with its start and is exported,
    // not skipped as corrupt.
    fx.check(&["migrate", "--json"], Code(1));
    let appended = std::fs::read(&log).unwrap();
    assert_eq!(
        appended.get(torn.len()),
        Some(&b'\n'),
        "the append closes it"
    );
    for format in ["markdown", "jsonl"] {
        let target = fx.elsewhere(&format!("{format}-after"));
        let out = json(&fx.check(
            Cli(&["export", "--as", format, target.to_str().unwrap(), "--json"]),
            Success,
        ));
        assert_eq!(out["skipped"], serde_json::json!([]), "{out}");
        assert_eq!(statuses(&target), ["failure", "failure"], "{out}");
        assert_eq!(
            std::fs::read(&log).unwrap(),
            appended,
            "export leaves the log"
        );
    }
}

#[test]
fn clean_exports_have_no_skipped_warning() {
    let fx = Fixture::seeded();
    for format in ["markdown", "jsonl"] {
        let target = fx.elsewhere(format);
        let output = fx.check(
            Cli(&["export", "--as", format, target.to_str().unwrap()]),
            Success,
        );
        assert!(!text(&output.stderr).contains("warning: skipped"));
    }
}

#[test]
fn exports_refuse_a_newer_audit_format_even_after_a_corrupt_line() {
    let fx = Fixture::seeded();
    let log = fx.root().join("audit.jsonl");
    std::fs::write(&log, b"broken\n{\"format\":999}\n").unwrap();
    support::make_private(&log);
    for format in ["markdown", "jsonl"] {
        let target = fx.elsewhere(format);
        let out = fx.check(
            Cli(&["export", "--as", format, target.to_str().unwrap(), "--json"]),
            Code(1),
        );
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "store_too_new", "{error}");
        assert!(!target.exists());
    }
    assert_eq!(std::fs::read(&log).unwrap(), b"broken\n{\"format\":999}\n");
}

#[test]
fn jsonl_export_pairs_a_failure_while_the_database_is_locked() {
    let fx = Fixture::seeded();
    leave_archive(&fx);
    switch_off(&fx);

    let moved = json(&fx.check(&["migrate", "--json"], Success));
    assert_eq!(moved["archives"], 1, "{moved}");
    assert_eq!(moved["audit_lines"], 0, "{moved}");

    // A concurrent SQLite writer cannot prevent the kit from recording the refusal.
    let holder = rusqlite::Connection::open(fx.root().join("scribe.db")).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    fx.check(
        Cli(&[
            "session",
            "pass",
            "--session",
            "00000000-0000-0000-0000-000000000099",
            "--json",
        ]),
        Code(1),
    );
    holder.execute_batch("ROLLBACK").unwrap();
    drop(holder);

    // Both logical records are exported once.
    let jsonl_pending = fx.elsewhere("jsonl-pending");
    let out = json(&fx.check(
        Cli(&[
            "export",
            "--as",
            "jsonl",
            jsonl_pending.to_str().unwrap(),
            "--json",
        ]),
        Success,
    ));
    assert_eq!(out["audit_lines"], 2, "{out}");
    let rows: Vec<Value> = std::fs::read_to_string(jsonl_pending.join("audit.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(rows[0]["command"], "store migrate");
    assert_eq!(rows[1]["command"], "session pass");
    assert_eq!(rows[1]["status"], "failure");
    assert_eq!(rows[1]["error_code"], "session_not_on");
    assert!(rows[1].get("spool").is_none());
}

#[test]
fn reopening_a_store_with_a_kit_log_keeps_its_bytes_and_imports_no_audit_archive() {
    let fx = Fixture::new();
    let add = [
        "entry",
        "add",
        "--tag",
        "preferences",
        "--author",
        "opus",
        "one",
    ];
    fx.check(Cli(&add), Success);
    let log = fx.root().join("audit.jsonl");
    let before = std::fs::read(&log).unwrap();
    assert!(!before.is_empty());
    fx.check(Cli(&["session", "list"]), Success);
    assert_eq!(std::fs::read(&log).unwrap(), before);
    fx.check(
        Cli(&[
            "entry",
            "add",
            "--tag",
            "preferences",
            "--author",
            "opus",
            "read incoming changes every Monday",
        ]),
        Success,
    );
    assert!(std::fs::read(log).unwrap().starts_with(&before));
    assert_eq!(archive_rows(&fx), 0);
}

#[test]
fn a_single_mutation_keeps_its_start_and_failure_after_the_sqlite_lock_wait() {
    let fx = Fixture::new();
    let add = [
        "entry",
        "add",
        "--tag",
        "preferences",
        "--author",
        "opus",
        "first",
    ];
    fx.check(Cli(&add), Success);
    let log = fx.root().join("audit.jsonl");
    let before = std::fs::read_to_string(&log).unwrap();
    let holder = rusqlite::Connection::open(fx.root().join("scribe.db")).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    let out = fx.check(
        Cli(&[
            "entry",
            "add",
            "--tag",
            "preferences",
            "--author",
            "opus",
            "second",
            "--json",
        ]),
        Code(1),
    );
    holder.execute_batch("ROLLBACK").unwrap();
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "store_locked");
    let raw = std::fs::read_to_string(log).unwrap();
    let rows: Vec<Value> = raw
        .strip_prefix(&before)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["phase"], "started");
    assert_eq!(rows[1]["phase"], "outcome");
    assert_eq!(rows[0]["id"], rows[1]["id"]);
    assert_eq!(rows[1]["error_code"], "store_locked");
    assert_eq!(rows[1]["status"], "failure");
}

#[test]
fn a_single_refusal_keeps_the_canonical_subject_on_both_lines() {
    let fx = Fixture::new();
    let args = [
        "entry",
        "tag",
        "add",
        "notes",
        "--author",
        "opus",
        "--description",
        "agent notes",
        "--json",
    ];
    fx.check(Cli(&args), Success);
    let log = fx.root().join("audit.jsonl");
    let before = std::fs::read_to_string(&log).unwrap();
    let refusal = fx.check(Cli(&args), Code(1));
    let error: Value = serde_json::from_slice(&refusal.stderr).unwrap();
    assert_eq!(error["code"], "tag_conflict");
    let raw = std::fs::read_to_string(log).unwrap();
    let rows: Vec<Value> = raw
        .strip_prefix(&before)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["target"], "notes");
    assert_eq!(rows[1]["target"], "notes");
    assert_eq!(rows[0]["id"], rows[1]["id"]);
    assert_eq!(rows[1]["error_code"], "tag_conflict");
}
