//! `scribe update` through a copy of the built binary, against a fake `curl`
//! that serves release files from the fixture and a fake `npm` that records
//! its arguments. The release it installs is a substitute script, so the new
//! binary `update` converges through is never the real one (STD-03 R19): no
//! network, and the binary under test is never replaced or re-executed.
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

fn sha256(bytes: &[u8]) -> String {
    scribe_core::capture::bytes_sha256(bytes)
}

/// A fake GitHub: `curl` logs its arguments and environment, then serves
/// `assets/<name>` for a release download and `assets/latest.json` for the
/// newest-release lookup.
fn fake_github(fx: &Fixture) -> OsString {
    let assets = fx.elsewhere("assets");
    std::fs::create_dir_all(&assets).unwrap();
    std::fs::write(
        assets.join("latest.json"),
        format!(r#"{{"tag_name":"v{NEWEST}"}}"#),
    )
    .unwrap();
    let log = fx.elsewhere("curl.log");
    let env = fx.elsewhere("curl.env");
    fx.fake_program(
        "curl",
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{log}'\nenv > '{env}'\nfor last; do :; done\ncase \"$last\" in\n  */releases/latest) cat '{assets}/latest.json' ;;\n  *) name=${{last##*/}}; [ -f '{assets}'/\"$name\" ] || {{ echo 'curl: (22) The requested URL returned error: 404' >&2; exit 22; }}; cat '{assets}'/\"$name\" ;;\nesac\n",
            log = log.display(),
            env = env.display(),
            assets = assets.display()
        ),
    )
}

/// Publish `binary` as the newest release's asset for this platform, with a
/// sidecar holding `digest`, or its real SHA-256.
fn publish(fx: &Fixture, binary: &[u8], digest: Option<&str>) {
    let assets = fx.elsewhere("assets");
    let asset = format!("scribe-{}", target());
    std::fs::write(assets.join(&asset), binary).unwrap();
    let digest = digest.map_or_else(|| sha256(binary), str::to_owned);
    std::fs::write(
        assets.join(format!("{asset}.sha256")),
        format!("{digest}\n"),
    )
    .unwrap();
}

/// A copy of the built binary at `path`, so an update replaces the copy;
/// with `receipt`, the install receipt `install.sh` writes beside it.
fn install_copy(path: &Path, receipt: bool) -> PathBuf {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::copy(BIN, path).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    if receipt {
        let digest = sha256(&std::fs::read(path).unwrap());
        std::fs::write(
            path.with_file_name(".scribe-installed.sha256"),
            format!("{digest}\n"),
        )
        .unwrap();
    }
    path.to_path_buf()
}

/// A project with a Claude Code `init` receipt.
fn project(fx: &Fixture) -> PathBuf {
    let project = fx.elsewhere("project");
    fx.create_private_dir_all(&project.join(".claude"));
    std::fs::write(project.join(".claude/scribe-init.json"), "{}").unwrap();
    project
}

/// Run `exe` with `args` in the fixture's hermetic environment, plus a
/// credential and a scribe override that no child may see.
fn run(fx: &Fixture, exe: &Path, args: &[&str], path: &OsString) -> Output {
    Command::new(exe)
        .args(args)
        .env_clear()
        .env("HOME", fx.home())
        .env("SCRIBE_ROOT", fx.root())
        .env("PATH", path)
        .env("ANTHROPIC_API_KEY", "sk-must-not-reach-a-child")
        .output()
        .unwrap()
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
fn update_replaces_an_installer_binary_with_the_verified_release_and_converges_through_it() {
    let fx = Fixture::new();
    let path = fake_github(&fx);
    let exe = install_copy(&fx.elsewhere("install/scribe"), true);
    let project = project(&fx);
    // The substitute for the new binary records how it was run and answers
    // as `init --json` does.
    let ran = fx.elsewhere("new-binary.log");
    let release = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" > '{}'\necho '{{\"changed\":true}}'\n",
        ran.display()
    );
    publish(&fx, release.as_bytes(), None);

    let report = json(&run(
        &fx,
        &exe,
        &["--json", "update", "--target", project.to_str().unwrap()],
        &path,
    ));

    assert_eq!(report["release"], NEWEST);
    assert_eq!(report["channel"], "installer");
    assert_eq!(report["binary"], "replaced");
    assert_eq!(report["projects"][0]["provider"], "claude-code");
    assert_eq!(report["projects"][0]["status"], "updated");
    assert_eq!(std::fs::read(&exe).unwrap(), release.as_bytes());
    let mode = std::fs::metadata(&exe).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o755, "the installed binary is executable");
    assert_eq!(
        std::fs::read_to_string(exe.with_file_name(".scribe-installed.sha256"))
            .unwrap()
            .trim(),
        sha256(release.as_bytes()),
        "the receipt records the new binary"
    );
    let argv = std::fs::read_to_string(&ran).unwrap();
    assert!(
        argv.contains("--provider claude-code --json init --target"),
        "the new binary converged the project with init: {argv}"
    );
    let log = std::fs::read_to_string(fx.elsewhere("curl.log")).unwrap();
    assert_eq!(
        log.lines().count(),
        3,
        "one lookup, the sidecar, the binary:\n{log}"
    );
    for line in log.lines() {
        assert!(
            line.contains("--proto =https --proto-redir =https")
                && line.contains("--speed-limit 1 --speed-time 60"),
            "a download allowed a non-HTTPS hop or had no idle deadline: {line}"
        );
    }
    let env = std::fs::read_to_string(fx.elsewhere("curl.env")).unwrap();
    assert!(
        !env.contains("ANTHROPIC_API_KEY") && !env.contains("SCRIBE_ROOT"),
        "a credential or scribe override reached curl:\n{env}"
    );
    let mut left: Vec<_> = std::fs::read_dir(exe.parent().unwrap())
        .unwrap()
        .map(|result| result.unwrap().file_name())
        .collect();
    left.sort();
    assert_eq!(
        left,
        [".scribe-install.lock", ".scribe-installed.sha256", "scribe"],
        "nothing staged is left; the persistent install lock stays so every writer locks one inode"
    );
}

#[test]
fn a_checksum_mismatch_replaces_nothing() {
    let fx = Fixture::new();
    let path = fake_github(&fx);
    let exe = install_copy(&fx.elsewhere("install/scribe"), true);
    let project = project(&fx);
    publish(&fx, b"#!/bin/sh\nexit 0\n", Some(&"0".repeat(64)));

    let out = run(
        &fx,
        &exe,
        &["update", "--target", project.to_str().unwrap()],
        &path,
    );

    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("does not match its published SHA-256"),
        "{}",
        text(&out.stderr)
    );
    assert_eq!(std::fs::read(&exe).unwrap(), std::fs::read(BIN).unwrap());
}

#[test]
fn a_binary_no_installer_recorded_is_reported_with_the_commands_never_replaced() {
    let fx = Fixture::new();
    let path = fake_github(&fx);
    let exe = install_copy(&fx.elsewhere("install/scribe"), false);
    let project = project(&fx);
    publish(&fx, b"#!/bin/sh\nexit 0\n", None);

    let out = run(
        &fx,
        &exe,
        &["update", "--target", project.to_str().unwrap()],
        &path,
    );

    assert_eq!(out.status.code(), Some(1));
    let stderr = text(&out.stderr);
    assert!(
        stderr.contains(&format!("sh install.sh v{NEWEST}")),
        "{stderr}"
    );
    assert!(
        stderr.contains(&format!("npm install -g @orbit-tools/scribe@{NEWEST}")),
        "{stderr}"
    );
    assert_eq!(std::fs::read(&exe).unwrap(), std::fs::read(BIN).unwrap());
    let log = std::fs::read_to_string(fx.elsewhere("curl.log")).unwrap();
    assert_eq!(
        log.lines().count(),
        1,
        "nothing is downloaded for an unowned binary"
    );
}

#[test]
fn check_changes_nothing() {
    let fx = Fixture::new();
    let path = fake_github(&fx);
    let exe = install_copy(&fx.elsewhere("install/scribe"), true);
    let project = project(&fx);
    publish(&fx, b"#!/bin/sh\nexit 0\n", None);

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
    let log = std::fs::read_to_string(fx.elsewhere("curl.log")).unwrap();
    assert_eq!(
        log.lines().count(),
        1,
        "check only looks up the newest release"
    );
}

#[test]
fn an_npm_owned_binary_is_upgraded_through_npm_never_overwritten() {
    let fx = Fixture::new();
    let package = fx.elsewhere("prefix/lib/node_modules/@orbit-tools/scribe");
    let exe = install_copy(&package.join("binaries/scribe"), false);
    std::fs::write(
        package.join("package.json"),
        r#"{"name":"@orbit-tools/scribe","version":"0.3.0"}"#,
    )
    .unwrap();
    let empty = fx.elsewhere("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let log = fx.elsewhere("npm.log");
    // npm upgrades this package, as its postinstall would: a new manifest
    // version and a new binary renamed over the old one, never written into
    // the running file (Linux refuses that with ETXTBSY).
    let path = fx.fake_program(
        "npm",
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" > '{log}'\nprintf '%s' '{{\"name\":\"@orbit-tools/scribe\",\"version\":\"{NEWEST}\"}}' > '{pkg}/package.json'\nprintf '#!/bin/sh\\necho {{\"changed\":false}}\\n' > '{pkg}/binaries/scribe.new'\nmv '{pkg}/binaries/scribe.new' '{pkg}/binaries/scribe'\n",
            log = log.display(),
            pkg = package.display()
        ),
    );

    let report = json(&run(
        &fx,
        &exe,
        &[
            "--json",
            "update",
            "--version",
            NEWEST,
            "--target",
            empty.to_str().unwrap(),
        ],
        &path,
    ));

    assert_eq!(report["channel"], "npm");
    assert_eq!(report["binary"], "upgraded");
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        format!("install -g @orbit-tools/scribe@{NEWEST}\n")
    );
}

#[test]
fn an_npm_that_skips_the_postinstall_reports_the_download_and_converges_nothing() {
    let fx = Fixture::new();
    let package = fx.elsewhere("prefix/lib/node_modules/@orbit-tools/scribe");
    let exe = install_copy(&package.join("binaries/scribe"), false);
    std::fs::write(
        package.join("package.json"),
        r#"{"name":"@orbit-tools/scribe","version":"0.3.0"}"#,
    )
    .unwrap();
    let empty = fx.elsewhere("empty");
    std::fs::create_dir_all(&empty).unwrap();
    // npm 12 replaces the package and blocks its postinstall: the new
    // manifest is there and the binary is not.
    let path = fx.fake_program(
        "npm",
        &format!(
            "#!/bin/sh\nprintf '%s' '{{\"name\":\"@orbit-tools/scribe\",\"version\":\"{NEWEST}\"}}' > '{pkg}/package.json'\nrm '{pkg}/binaries/scribe'\n",
            pkg = package.display()
        ),
    );

    let out = run(
        &fx,
        &exe,
        &[
            "update",
            "--version",
            NEWEST,
            "--target",
            empty.to_str().unwrap(),
        ],
        &path,
    );

    assert_eq!(out.status.code(), Some(1));
    let stderr = text(&out.stderr);
    assert!(
        stderr.contains("npm_binary_missing") || stderr.contains("postinstall"),
        "{stderr}"
    );
    let canonical_package = std::fs::canonicalize(&package).unwrap();
    assert!(
        stderr.contains(&format!(
            "env -u SCRIBE_BINARY -u SCRIBE_SKIP_DOWNLOAD node {}/bin/scribe.js update --version {NEWEST} --target",
            canonical_package.display()
        )),
        "{stderr}"
    );
    assert!(!stderr.contains("another prefix"), "{stderr}");
    // The approval is offered only with its condition: npm's `ignore-scripts`
    // overrides `allow-scripts`, so the approval runs nothing while it is set.
    let approval = stderr
        .find(&format!(
            "npm install -g --allow-scripts=@orbit-tools/scribe @orbit-tools/scribe@{NEWEST}"
        ))
        .unwrap_or_else(|| panic!("the approval command is missing: {stderr}"));
    let condition = stderr
        .find("npm config get ignore-scripts` prints `false`")
        .unwrap_or_else(|| panic!("the approval has no condition: {stderr}"));
    let shim = stderr
        .find("bin/scribe.js update")
        .unwrap_or_else(|| panic!("the shim route is missing: {stderr}"));
    assert!(
        shim < approval && condition < approval,
        "the shim route comes first, and the approval follows its condition: {stderr}"
    );
    assert!(
        !exe.exists(),
        "the missing binary is not recreated by update"
    );
}

#[test]
fn without_npm_the_npm_command_is_reported_and_nothing_changes() {
    let fx = Fixture::new();
    let package = fx.elsewhere("prefix/lib/node_modules/@orbit-tools/scribe");
    let exe = install_copy(&package.join("binaries/scribe"), false);
    std::fs::write(
        package.join("package.json"),
        r#"{"name":"@orbit-tools/scribe"}"#,
    )
    .unwrap();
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
            empty.to_str().unwrap(),
        ],
        &empty.clone().into_os_string(),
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
