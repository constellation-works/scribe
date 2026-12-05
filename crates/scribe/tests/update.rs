//! `scribe update` through a copy of the built binary, against a fake `curl`
//! that serves release files from the fixture and a fake `npm` that records
//! its arguments: no network, and the binary under test is never replaced.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "integration tests stage files, databases, environment and child processes directly"
)]

#[path = "support/update.rs"]
mod subject;
mod support;

use serde_json::Value;
use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use support::{BIN, Fixture, text};

/// The release the fake GitHub serves as the newest.
const NEWEST: &str = "9.9.9";

/// The release target of the platform the tests run on.
fn target() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "aarch64-apple-darwin",
        ("macos", _) => "x86_64-apple-darwin",
        ("linux", "aarch64") => "aarch64-unknown-linux-gnu",
        _ => "x86_64-unknown-linux-gnu",
    }
}

/// A fake GitHub: `curl` serves `assets/<name>` for a release download and
/// `assets/latest.json` for the newest-release lookup, and logs its
/// arguments; `claude` exists so `init` runs.
fn fake_github(fx: &Fixture) -> OsString {
    let assets = fx.elsewhere("assets");
    std::fs::create_dir_all(&assets).unwrap();
    std::fs::write(
        assets.join("latest.json"),
        format!(r#"{{"tag_name":"v{NEWEST}"}}"#),
    )
    .unwrap();
    let log = fx.elsewhere("curl.log");
    fx.fake_program(
        "curl",
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{log}'\nfor last; do :; done\ncase \"$last\" in\n  */releases/latest) cat '{assets}/latest.json' ;;\n  *) name=${{last##*/}}; [ -f '{assets}'/\"$name\" ] || {{ echo 'curl: (22) The requested URL returned error: 404' >&2; exit 22; }}; cat '{assets}'/\"$name\" ;;\nesac\n",
            log = log.display(),
            assets = assets.display()
        ),
    );
    fx.fake_program("claude", "#!/bin/sh\nexit 0\n")
}

/// Publish `binary` as the newest release's asset for this platform, with a
/// sidecar holding `digest`, or its real SHA-256.
fn publish(fx: &Fixture, binary: &[u8], digest: Option<&str>) {
    let assets = fx.elsewhere("assets");
    let asset = format!("scribe-{}", target());
    std::fs::write(assets.join(&asset), binary).unwrap();
    let digest = digest.map_or_else(|| scribe_core::capture::bytes_sha256(binary), str::to_owned);
    std::fs::write(
        assets.join(format!("{asset}.sha256")),
        format!("{digest}\n"),
    )
    .unwrap();
}

/// A copy of the built binary at `path`, so an update replaces the copy.
fn install_copy(path: &Path) -> PathBuf {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::copy(BIN, path).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path.to_path_buf()
}

/// Run `exe` with `args` in the fixture's hermetic environment.
fn run(fx: &Fixture, exe: &Path, args: &[&str], path: &OsString) -> Output {
    Command::new(exe)
        .args(args)
        .env_clear()
        .env("HOME", fx.home())
        .env("SCRIBE_ROOT", fx.root())
        .env("PATH", path)
        .output()
        .unwrap()
}

/// A project directory `exe` initialized for Claude Code.
fn initialized_project(fx: &Fixture, exe: &Path, path: &OsString) -> PathBuf {
    let project = fx.elsewhere("project");
    fx.create_private_dir_all(&project);
    let out = run(
        fx,
        exe,
        &[
            "--provider",
            "claude-code",
            "init",
            "--target",
            project.to_str().unwrap(),
        ],
        path,
    );
    assert!(out.status.success(), "init failed: {}", text(&out.stderr));
    project
}

fn json(out: &Output) -> Value {
    assert!(
        out.status.success(),
        "update failed: {}\n{}",
        text(&out.stderr),
        text(&out.stdout)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn update_replaces_a_standalone_binary_only_with_the_verified_release_and_converges() {
    let fx = Fixture::new();
    let path = fake_github(&fx);
    let exe = install_copy(&fx.elsewhere("install/scribe"));
    let project = initialized_project(&fx, &exe, &path);
    // The release runs the real binary, so the project converges through it.
    let release = format!("#!/bin/sh\nexec '{BIN}' \"$@\"\n");
    publish(&fx, release.as_bytes(), None);

    let report = json(&run(
        &fx,
        &exe,
        &["--json", "update", "--target", project.to_str().unwrap()],
        &path,
    ));

    assert_eq!(report["release"], NEWEST);
    assert_eq!(report["channel"], "standalone");
    assert_eq!(report["binary"], "replaced");
    assert_eq!(report["changed"], true);
    assert_eq!(report["projects"][0]["provider"], "claude-code");
    assert!(matches!(
        report["projects"][0]["status"].as_str(),
        Some("updated" | "unchanged")
    ));
    assert_eq!(std::fs::read(&exe).unwrap(), release.as_bytes());
    let mode = std::fs::metadata(&exe).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o755, "the installed binary is executable");
    let log = std::fs::read_to_string(fx.elsewhere("curl.log")).unwrap();
    for line in log.lines() {
        assert!(
            line.contains("--proto =https") && line.contains("--proto-redir =https"),
            "a download allowed a non-HTTPS hop: {line}"
        );
    }
    let leftovers: Vec<_> = std::fs::read_dir(exe.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(
        leftovers,
        ["scribe"],
        "no staged file is left beside the binary"
    );
}

#[test]
fn a_checksum_mismatch_replaces_nothing() {
    let fx = Fixture::new();
    let path = fake_github(&fx);
    let exe = install_copy(&fx.elsewhere("install/scribe"));
    let project = fx.elsewhere("project");
    fx.create_private_dir_all(&project);
    publish(&fx, b"#!/bin/sh\nexit 0\n", Some(&"0".repeat(64)));

    let out = run(
        &fx,
        &exe,
        &["--json", "update", "--target", project.to_str().unwrap()],
        &path,
    );

    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(
        text(&out.stdout).contains("checksum_mismatch")
            || text(&out.stderr).contains("checksum_mismatch"),
        "stdout: {}\nstderr: {}",
        text(&out.stdout),
        text(&out.stderr)
    );
    assert_eq!(std::fs::read(&exe).unwrap(), std::fs::read(BIN).unwrap());
}

#[test]
fn check_changes_nothing() {
    let fx = Fixture::new();
    let path = fake_github(&fx);
    let exe = install_copy(&fx.elsewhere("install/scribe"));
    let project = initialized_project(&fx, &exe, &path);
    publish(&fx, b"#!/bin/sh\nexit 0\n", None);
    let skill = project.join(".claude/skills/scribe/SKILL.md");
    let before = std::fs::read(&skill).unwrap();

    let report = json(&run(
        &fx,
        &exe,
        &[
            "--json",
            "update",
            "--check",
            "--target",
            project.to_str().unwrap(),
        ],
        &path,
    ));

    assert_eq!(report["binary"], "available");
    assert_eq!(report["projects"][0]["status"], "found");
    assert_eq!(report["changed"], false);
    assert_eq!(std::fs::read(&exe).unwrap(), std::fs::read(BIN).unwrap());
    assert_eq!(std::fs::read(&skill).unwrap(), before);
    let log = std::fs::read_to_string(fx.elsewhere("curl.log")).unwrap();
    assert_eq!(
        log.lines().count(),
        1,
        "check only looks up the newest release"
    );
}

#[test]
fn rerunning_at_the_running_version_is_idempotent_and_keeps_user_edits() {
    let fx = Fixture::new();
    let path = fake_github(&fx);
    let exe = install_copy(&fx.elsewhere("install/scribe"));
    let project = initialized_project(&fx, &exe, &path);
    let running = text(&run(&fx, &exe, &["--version"], &path).stdout)
        .trim()
        .trim_start_matches("scribe ")
        .to_owned();
    let args = [
        "--json",
        "update",
        "--version",
        running.as_str(),
        "--target",
        project.to_str().unwrap(),
    ];

    for _ in 0..2 {
        let report = json(&run(&fx, &exe, &args, &path));
        assert_eq!(report["binary"], "current");
        assert_eq!(report["projects"][0]["status"], "unchanged");
        assert_eq!(report["changed"], false);
    }
    assert!(
        !fx.elsewhere("curl.log").exists(),
        "a named release needs no lookup, and the current one no download"
    );

    let skill = project.join(".claude/skills/scribe/SKILL.md");
    std::fs::write(&skill, "my own skill\n").unwrap();
    let out = run(&fx, &exe, &args, &path);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr).contains("user-modified"),
        "{}",
        text(&out.stderr)
    );
    assert_eq!(std::fs::read_to_string(&skill).unwrap(), "my own skill\n");
}

#[test]
fn an_npm_owned_binary_is_upgraded_through_npm_never_overwritten() {
    let fx = Fixture::new();
    let path = fake_github(&fx);
    let exe =
        install_copy(&fx.elsewhere("prefix/lib/node_modules/@orbit-tools/scribe/binaries/scribe"));
    let project = fx.elsewhere("project");
    fx.create_private_dir_all(&project);
    let log = fx.elsewhere("npm.log");
    let path = {
        fx.fake_program(
            "npm",
            &format!("#!/bin/sh\nprintf '%s\\n' \"$*\" > '{}'\n", log.display()),
        );
        path
    };

    let report = json(&run(
        &fx,
        &exe,
        &[
            "--json",
            "update",
            "--version",
            NEWEST,
            "--target",
            project.to_str().unwrap(),
        ],
        &path,
    ));

    assert_eq!(report["channel"], "npm");
    assert_eq!(report["binary"], "upgraded");
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        format!("install -g @orbit-tools/scribe@{NEWEST}\n")
    );
    assert_eq!(std::fs::read(&exe).unwrap(), std::fs::read(BIN).unwrap());
}

#[test]
fn without_npm_the_npm_command_is_reported_and_nothing_changes() {
    let fx = Fixture::new();
    let exe =
        install_copy(&fx.elsewhere("prefix/lib/node_modules/@orbit-tools/scribe/binaries/scribe"));
    let project = fx.elsewhere("project");
    fx.create_private_dir_all(&project);
    let empty = fx.elsewhere("empty-bin");
    std::fs::create_dir_all(&empty).unwrap();

    let out = run(
        &fx,
        &exe,
        &[
            "update",
            "--version",
            NEWEST,
            "--target",
            project.to_str().unwrap(),
        ],
        &empty.into_os_string(),
    );

    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr).contains(&format!("npm install -g @orbit-tools/scribe@{NEWEST}")),
        "{}",
        text(&out.stderr)
    );
    assert_eq!(std::fs::read(&exe).unwrap(), std::fs::read(BIN).unwrap());
}

#[test]
fn a_version_that_is_not_a_release_is_a_usage_error() {
    let fx = Fixture::new();
    fx.check(&["--version", "latest"], support::command::Exit::Code(2));
}
