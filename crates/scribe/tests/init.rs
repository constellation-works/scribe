//! Distribution scaffolding through the installed binary surface, on temp projects.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "integration tests stage files, databases, environment and child processes directly"
)]

#[path = "support/init.rs"]
mod subject;
mod support;

use serde_json::{Value, json};

use crate::support::command::Exit::Code;
use subject::install;
use support::{Fixture, text};

const RECORD_CHILD: &str = "SCRIBE_INIT_RECORD_CHILD";

const RECORD_SKILL: &str = "skill\n";

#[derive(Debug, serde::Deserialize)]
struct RecordReport {
    recorded: bool,
    changed: bool,
    target: std::path::PathBuf,
}

#[test]
fn bundled_skills_use_generic_user_references() {
    let skill_files = [
        include_str!("../../../skills/scribe/SKILL.md"),
        include_str!("../../../skills/scribe/references/decisions.md"),
    ];
    for contents in skill_files {
        let lowercase = contents.to_ascii_lowercase();
        let words = lowercase
            .split(|character: char| !character.is_ascii_alphanumeric())
            .collect::<Vec<_>>();
        for forbidden in ["daniel", "chief", "captain", "he", "him", "his", "himself"] {
            assert!(
                !words.contains(&forbidden),
                "bundled skill contains forbidden term {forbidden:?}"
            );
        }
    }
}

#[test]
fn init_embeds_skill_preserves_unrelated_config_and_is_idempotent() {
    for provider in ["codex", "claude-code"] {
        let fixture = Fixture::new();
        let target = fixture.elsewhere("project");
        fixture.create_private_dir_all(&target);
        let program = if provider == "codex" {
            "codex"
        } else {
            "claude"
        };
        let path = fixture.fake_program(program, "#!/bin/sh\nexit 0\n");
        let config = target.join(if provider == "codex" {
            ".codex"
        } else {
            ".claude"
        });
        fixture.create_private_dir_all(&config);
        let hooks = config.join(if provider == "codex" {
            "hooks.json"
        } else {
            "settings.json"
        });
        let unrelated = json!({"type":"command","command":"echo unrelated"});
        std::fs::write(
            &hooks,
            json!({"other_setting":42,"hooks":{"Stop":[{"hooks":[unrelated.clone()]}]}})
                .to_string(),
        )
        .unwrap();
        support::make_private(&hooks);
        let run = || install(&fixture, provider, &target, &path, true);
        let first = run();
        assert!(first.status.success(), "{}", text(&first.stderr));
        let report: Value = serde_json::from_slice(&first.stdout).unwrap();
        assert_eq!(report["changed"], true);
        assert_eq!(report["provider"], provider);
        let written: Value =
            serde_json::from_slice(&std::fs::read(config.join("scribe-init.json")).unwrap())
                .unwrap();
        assert_eq!(written["format"], 2);
        assert!(
            written["skill_files"]
                .as_object()
                .is_some_and(|files| !files.is_empty())
        );
        assert!(
            report["next"]
                .as_array()
                .unwrap()
                .iter()
                .any(|session| session.as_str().unwrap().contains("review")
                    || session.as_str().unwrap().contains("Review"))
        );
        let skill = target.join(if provider == "codex" {
            ".agents/skills/scribe/SKILL.md"
        } else {
            ".claude/skills/scribe/SKILL.md"
        });
        let canonical =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/scribe");
        let installed = skill.parent().unwrap();
        let skill_tree = |root: &std::path::Path| {
            support::snapshot(root)
                .into_iter()
                .filter(|(path, _, _)| path.is_file())
                .map(|(path, contents, _)| (path.strip_prefix(root).unwrap().to_owned(), contents))
                .collect::<Vec<_>>()
        };
        let expected_files = skill_tree(&canonical);
        assert_eq!(skill_tree(installed), expected_files);
        let installed = installed.canonicalize().unwrap();
        let reported = report["files"].as_array().unwrap();
        for (relative, _) in expected_files {
            let path = installed.join(relative);
            assert!(reported.iter().any(|file| {
                file["path"].as_str() == path.to_str() && file["status"] == "created"
            }));
        }
        let merged: Value = serde_json::from_slice(&std::fs::read(&hooks).unwrap()).unwrap();
        assert_eq!(merged["other_setting"], 42);
        assert_eq!(merged["hooks"]["Stop"][0]["hooks"][0], unrelated);
        let before = support::snapshot(&target)
            .into_iter()
            .filter(|(path, _, _)| path.file_name().unwrap() != ".scribe-init.lock")
            .collect::<Vec<_>>();
        let again = run();
        assert!(again.status.success());
        assert_eq!(
            serde_json::from_slice::<Value>(&again.stdout).unwrap()["changed"],
            false
        );
        assert_eq!(
            support::snapshot(&target)
                .into_iter()
                .filter(|(path, _, _)| path.file_name().unwrap() != ".scribe-init.lock")
                .collect::<Vec<_>>(),
            before
        );
        std::fs::write(&skill, "user edited skill\n").unwrap();
        support::make_private(&skill);
        let before = support::snapshot(&target)
            .into_iter()
            .filter(|(path, _, _)| path.file_name().unwrap() != ".scribe-init.lock")
            .collect::<Vec<_>>();
        let conflict = run();
        assert_eq!(conflict.status.code(), Some(1));
        assert!(text(&conflict.stderr).contains("init_conflict"));
        assert_eq!(
            support::snapshot(&target)
                .into_iter()
                .filter(|(path, _, _)| path.file_name().unwrap() != ".scribe-init.lock")
                .collect::<Vec<_>>(),
            before
        );
    }
}

#[test]
fn init_upgrades_a_single_file_receipt_and_preflights_reference_conflicts() {
    let fixture = Fixture::new();
    let target = fixture.elsewhere("project");
    let skill_dir = target.join(".agents/skills/scribe");
    let config = target.join(".codex");
    fixture.create_private_dir_all(&skill_dir.join("references"));
    fixture.create_private_dir_all(&config);
    let skill = skill_dir.join("SKILL.md");
    let receipt = config.join("scribe-init.json");
    let reference = skill_dir.join("references/session-groups.md");
    let old_skill = "old embedded skill\n";
    std::fs::write(&skill, old_skill).unwrap();
    support::make_private(&skill);
    let legacy = json!({
        "format": 1,
        "skill_sha256": scribe_core::capture::prompt_sha256(old_skill),
        "hooks": {},
    });
    std::fs::write(&receipt, legacy.to_string()).unwrap();
    support::make_private(&receipt);
    let path = fixture.fake_program("codex", "#!/bin/sh\nexit 0\n");
    let run = || install(&fixture, "codex", &target, &path, true);
    let snapshot = || {
        support::snapshot(&target)
            .into_iter()
            .filter(|(path, _, _)| !path.ends_with(".scribe-init.lock"))
            .collect::<Vec<_>>()
    };
    std::fs::write(&reference, "unowned reference\n").unwrap();
    support::make_private(&reference);
    let before = snapshot();
    let denied = run();
    assert_eq!(denied.status.code(), Some(1));
    assert!(text(&denied.stderr).contains("init_conflict"));
    assert_eq!(snapshot(), before);

    std::fs::remove_file(&reference).unwrap();
    let upgraded = run();
    assert!(upgraded.status.success(), "{}", text(&upgraded.stderr));
    let written: Value = serde_json::from_slice(&std::fs::read(&receipt).unwrap()).unwrap();
    assert_eq!(written["format"], 2);
    assert_eq!(
        std::fs::read_to_string(&skill).unwrap(),
        include_str!("../../../skills/scribe/SKILL.md")
    );
    assert_eq!(
        std::fs::read_to_string(&reference).unwrap(),
        include_str!("../../../skills/scribe/references/session-groups.md")
    );

    std::fs::write(&reference, "user edited reference\n").unwrap();
    let before = snapshot();
    let denied = run();
    assert_eq!(denied.status.code(), Some(1));
    assert!(text(&denied.stderr).contains("init_conflict"));
    assert_eq!(snapshot(), before);
}

#[test]
fn init_reports_an_unsupported_receipt_format_before_its_shape() {
    let fixture = Fixture::new();
    let target = fixture.elsewhere("project");
    let config = target.join(".codex");
    fixture.create_private_dir_all(&config);
    let receipt = config.join("scribe-init.json");
    let future = json!({
        "format": 3,
        "skill_sha256": scribe_core::capture::prompt_sha256("future skill\n"),
        "skill_files": {"references/session-groups.md": "digest"},
        "hooks": {},
        "owner_scope": "unknown",
    });
    std::fs::write(&receipt, future.to_string()).unwrap();
    support::make_private(&receipt);
    let path = fixture.fake_program("codex", "#!/bin/sh\nexit 0\n");
    let snapshot = || {
        support::snapshot(&target)
            .into_iter()
            .filter(|(path, _, _)| !path.ends_with(".scribe-init.lock"))
            .collect::<Vec<_>>()
    };
    let before = snapshot();
    let refused = install(&fixture, "codex", &target, &path, true);
    assert_eq!(refused.status.code(), Some(1));
    let stderr = text(&refused.stderr);
    assert!(stderr.contains("init_conflict"), "{stderr}");
    assert!(
        stderr.contains("unsupported installation receipt format"),
        "{stderr}"
    );
    assert!(!stderr.contains("invalid installation receipt"), "{stderr}");
    assert_eq!(snapshot(), before);
}

#[test]
fn init_refuses_missing_runtime_unknown_provider_and_symlinked_artifacts() {
    let fixture = Fixture::new();
    let target = fixture.elsewhere("project");
    fixture.create_private_dir_all(&target);
    let missing = fixture.check(
        &["--provider", "codex", "--target", target.to_str().unwrap()],
        Code(2),
    );
    assert!(text(&missing.stderr).contains("not executable on PATH"));
    assert!(!target.join(".codex").exists());
    fixture.check(
        &[
            "--provider",
            "unknown",
            "--target",
            target.to_str().unwrap(),
        ],
        Code(2),
    );
    let path = fixture.fake_program("codex", "#!/bin/sh\nexit 0\n");
    let outside = fixture.elsewhere("outside");
    fixture.create_private_dir_all(&outside);
    std::os::unix::fs::symlink(&outside, target.join(".agents")).unwrap();
    let denied = install(&fixture, "codex", &target, &path, false);
    assert_eq!(denied.status.code(), Some(1));
    assert!(std::fs::read_dir(&outside).unwrap().next().is_none());
}

#[test]
fn init_refuses_symlinked_targets_with_trailing_separators() {
    let fixture = Fixture::new();
    let path = fixture.fake_program("claude", "#!/bin/sh\nexit 0\n");
    for (spelling, suffix) in [
        ("bare", ""),
        ("slash", "/"),
        ("dot", "/."),
        ("double-slash", "//"),
    ] {
        let destination = fixture.elsewhere(&format!("destination-{spelling}"));
        fixture.create_private_dir_all(&destination);
        let link = fixture.elsewhere(&format!("link-{spelling}"));
        std::os::unix::fs::symlink(&destination, &link).unwrap();
        let target = std::path::PathBuf::from(format!("{}{suffix}", link.display()));

        let denied = install(&fixture, "claude-code", &target, &path, true);
        assert_eq!(denied.status.code(), Some(1), "{spelling}");
        let stderr = text(&denied.stderr);
        assert!(stderr.contains("init_conflict"), "{spelling}: {stderr}");
        assert!(
            std::fs::read_dir(&destination).unwrap().next().is_none(),
            "{spelling} wrote into the symlink destination"
        );
    }
}

/// Two inits of one provider, project and store both pass the missing-row
/// check. The project lock is already released there, and the test holds both
/// at the insert boundary until each has arrived, so the overlap is the lock
/// gap rather than a timed race. Only the insert that lands reports
/// `recorded` and admits the write.
#[test]
fn overlapping_inits_report_recorded_once() {
    if std::env::var_os(RECORD_CHILD).is_some() {
        record_child();
        return;
    }

    let fixture = Fixture::new();
    let path = fixture.fake_program("codex", "#!/bin/sh\nexit 0\n");
    let project = fixture.elsewhere("project");
    fixture.create_private_dir_all(&project);
    let root = fixture.root();
    fixture.create_private_dir_all(&root);
    let gate = fixture.elsewhere("gate");
    fixture.create_private_dir_all(&gate.join("arrived"));

    let scaffold_path = fixture.elsewhere("scaffold.json");
    let scaffold =
        support::ChildGuard::new(spawn_record(&root, &project, &path, &scaffold_path, None));
    let scaffold_out = scaffold.finish();
    assert!(
        scaffold_out.status.success(),
        "scaffold init failed: {}",
        text(&scaffold_out.stderr)
    );
    let scaffold = read_record(&scaffold_path);
    assert!(
        scaffold.changed && scaffold.recorded,
        "scaffold must write the files and the row before the overlap"
    );
    support::sql(&root, "DELETE FROM init_targets");
    assert!(
        init_rows(&root).is_empty(),
        "the overlap starts with the receipt written and the row absent"
    );
    let successes_before = init_outcomes(&root, "success");
    let failures_before = init_outcomes(&root, "failure");
    assert_eq!(
        successes_before, 1,
        "the scaffold declares one init write outcome"
    );

    let first_path = fixture.elsewhere("first.json");
    let second_path = fixture.elsewhere("second.json");
    let mut children = [
        support::ChildGuard::new(spawn_record(
            &root,
            &project,
            &path,
            &first_path,
            Some(&gate),
        )),
        support::ChildGuard::new(spawn_record(
            &root,
            &project,
            &path,
            &second_path,
            Some(&gate),
        )),
    ];
    wait_for_both(&mut children, &gate.join("arrived"));
    std::fs::write(gate.join("release"), b"1").unwrap();
    for child in children {
        let out = child.finish();
        assert!(
            out.status.success(),
            "overlapping init failed: {}",
            text(&out.stderr)
        );
    }

    let reports = [read_record(&first_path), read_record(&second_path)];
    let recorded: Vec<_> = reports.iter().filter(|report| report.recorded).collect();
    assert_eq!(
        recorded.len(),
        1,
        "only the init whose insert landed reports recorded: {reports:?}"
    );
    assert!(
        reports.iter().all(|report| !report.changed),
        "the overlap changes no file: {reports:?}"
    );
    assert_eq!(reports[0].target, reports[1].target);
    assert_eq!(reports[0].target, scaffold.target);

    let rows = init_rows(&root);
    assert_eq!(rows.len(), 1, "one committed init_targets row: {rows:?}");
    assert_eq!(rows[0].0, "codex");
    assert_eq!(
        rows[0].1,
        reports[0].target.as_os_str().as_encoded_bytes(),
        "the committed target is the path the recorded init reported"
    );
    assert_eq!(
        init_outcomes(&root, "success"),
        successes_before + 1,
        "the landing insert emits one new init write outcome"
    );
    assert_eq!(
        init_outcomes(&root, "failure"),
        failures_before,
        "the init that lost the insert emits no failure outcome"
    );

    let repeat_path = fixture.elsewhere("repeat.json");
    let repeat = support::ChildGuard::new(spawn_record(&root, &project, &path, &repeat_path, None));
    let repeat_out = repeat.finish();
    assert!(
        repeat_out.status.success(),
        "repeat init failed: {}",
        text(&repeat_out.stderr)
    );
    let repeat = read_record(&repeat_path);
    assert!(
        !repeat.recorded && !repeat.changed,
        "a later init neither records again nor writes: {repeat:?}"
    );
    assert_eq!(init_rows(&root).len(), 1);
    assert_eq!(init_outcomes(&root, "success"), successes_before + 1);
}

fn record_child() {
    let root = std::path::PathBuf::from(std::env::var_os("SCRIBE_INIT_RECORD_ROOT").unwrap());
    let target = std::path::PathBuf::from(std::env::var_os("SCRIBE_INIT_RECORD_TARGET").unwrap());
    let report_path =
        std::path::PathBuf::from(std::env::var_os("SCRIBE_INIT_RECORD_REPORT").unwrap());
    if let Some(gate) = std::env::var_os("SCRIBE_INIT_RECORD_GATE") {
        let gate = std::path::PathBuf::from(gate);
        scribe_core::app::init::set_record_boundary(Some(std::sync::Arc::new(move || {
            wait_at_record_boundary(&gate);
        })));
    }
    let ctx = scribe_core::composition::Context::at(root, None)
        .with_provider(scribe_core::Provider::Codex);
    let outcome = scribe_core::app::init::exec(
        &ctx,
        scribe_core::app::init::Command::Init {
            target: &target,
            provider: scribe_core::Provider::Codex,
            skill: RECORD_SKILL,
            skill_files: &[],
        },
    )
    .unwrap_or_else(|error| panic!("init failed: {error}"));
    let scribe_core::app::init::Outcome::Initialized(report) = outcome;
    let body = json!({
        "recorded": report.recorded,
        "changed": report.changed,
        "target": report.target,
    });
    std::fs::write(&report_path, serde_json::to_vec(&body).unwrap()).unwrap();
}

fn wait_at_record_boundary(gate: &std::path::Path) {
    let arrived = gate.join("arrived").join(std::process::id().to_string());
    std::fs::write(&arrived, b"1").expect("mark arrival at the insert boundary");
    let release = gate.join("release");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !release.exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "the insert boundary was not released"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn spawn_record(
    root: &std::path::Path,
    target: &std::path::Path,
    path: &std::ffi::OsStr,
    report: &std::path::Path,
    gate: Option<&std::path::Path>,
) -> std::process::Child {
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "overlapping_inits_report_recorded_once",
            "--nocapture",
            "--test-threads",
            "1",
        ])
        .env(RECORD_CHILD, "1")
        .env("SCRIBE_INIT_RECORD_ROOT", root)
        .env("SCRIBE_INIT_RECORD_TARGET", target)
        .env("SCRIBE_INIT_RECORD_REPORT", report)
        .env("PATH", path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    if let Some(gate) = gate {
        command.env("SCRIBE_INIT_RECORD_GATE", gate);
    }
    command.spawn().expect("spawn init child")
}

fn wait_for_both(children: &mut [support::ChildGuard], arrived: &std::path::Path) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        for child in children.iter_mut() {
            if let Some(status) = child.child().try_wait().expect("poll init child") {
                let mut err = String::new();
                if let Some(pipe) = child.child().stderr.as_mut() {
                    use std::io::Read;
                    let _ = pipe.read_to_string(&mut err);
                }
                panic!("init child exited {status} before the insert boundary: {err}");
            }
        }
        let waiting = std::fs::read_dir(arrived).expect("read arrivals").count();
        if waiting >= 2 {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out with {waiting} init calls at the insert boundary"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn read_record(path: &std::path::Path) -> RecordReport {
    let bytes = std::fs::read(path).expect("read init report");
    serde_json::from_slice(&bytes).expect("init report JSON")
}

fn init_rows(root: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let conn = rusqlite::Connection::open(root.join("scribe.db")).expect("open scribe.db");
    let mut statement = conn
        .prepare("SELECT provider, target FROM init_targets")
        .expect("prepare init_targets");
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get::<_, Vec<u8>>(1)?)))
        .expect("query init_targets")
        .map(|row| row.expect("init target row"))
        .collect()
}

fn init_outcomes(root: &std::path::Path, status: &str) -> usize {
    support::audit_lines(root)
        .iter()
        .filter(|line| line["command"] == "init" && line["status"] == status)
        .count()
}
