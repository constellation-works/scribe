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
