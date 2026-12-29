//! The update flow against a substitute for its children (STD-03 R19): a
//! fake GitHub, a fake npm and a fake `init`, with the executable a file in a
//! temporary directory, so no test downloads, installs or re-executes
//! anything real.
#![expect(
    clippy::disallowed_methods,
    reason = "update flow tests stage the executable, its receipt and a project in a temporary \
        directory"
)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::signing::{TEST_SIGNING_PUB, sign_checksums};
use crate::Provider;
use crate::app::update::child::Supervised;
use crate::app::update::flow::{
    ChildError, Children, Executable, Fetch, Place, Request, replace_after_check, shell_word,
    take_legacy_lock, update,
};
use crate::app::update::release::{self, Version};
use crate::app::update::{BinaryStatus, Channel, ProjectStatus};
use crate::composition::Context;
use crate::runtime::error::CommandError;

/// The release the fake GitHub calls newest.
const NEWEST: &str = "9.9.9";

const CONCURRENT_UPDATE_DEADLINE: std::time::Duration = std::time::Duration::from_secs(5);

const CONCURRENT_UPDATE_POLL: std::time::Duration = std::time::Duration::from_millis(10);

/// Where [`Host::npm`] puts the npm package.
const NPM_PACKAGE_DIR: &str = "prefix/lib/node_modules/@orbit-tools/scribe";

/// What the substitute serves, and every call it got.
#[derive(Default)]
struct Fake {
    files: HashMap<String, Vec<u8>>,
    npm_missing: bool,
    /// The package directory `npm install -g` upgrades, as its postinstall
    /// would: a new manifest version and a new binary. `None` is an npm that
    /// installs into another prefix.
    npm_upgrades: Option<PathBuf>,
    /// The package directory an npm that blocks install scripts replaces: a
    /// new manifest and no binary, as npm 12 leaves it.
    npm_blocks_scripts: Option<PathBuf>,
    /// Replace the upgraded binary with a directory or a dangling symlink.
    npm_unusable: Option<(PathBuf, bool)>,
    /// A file the binary download overwrites, as something changing the
    /// executable while the release downloads would.
    tamper: Option<PathBuf>,
    init_reply: Option<Result<String, String>>,
    /// Serve a signature that does not verify over the checksum list.
    sign_bad: bool,
    /// Rows appended to the signed checksum list after the real one.
    extra_rows: Vec<String>,
    calls: RefCell<Vec<String>>,
}

impl Fake {
    fn calls(&self) -> Vec<String> {
        self.calls.borrow().clone()
    }

    /// Serve `binary` as the newest release for this platform, with a
    /// signed checksum list holding `digest` or its real SHA-256.
    fn publish(mut self, binary: &[u8], digest: Option<&str>) -> Self {
        let asset = format!("scribe-{}", release::target().unwrap_or("none"));
        let digest = digest.map_or_else(|| crate::text::bytes_sha256(binary), str::to_owned);
        self.files.insert(
            String::from("latest"),
            format!(r#"{{"tag_name":"v{NEWEST}"}}"#).into_bytes(),
        );
        self.files.insert(
            format!("{asset}.sha256"),
            format!("{digest}\n").into_bytes(),
        );
        let npm = format!("scribe-npm-{NEWEST}.tgz");
        self.files.insert(npm.clone(), b"package".to_vec());
        let mut manifest = format!(
            "{digest}  {asset}\n{}  {npm}\n",
            crate::text::bytes_sha256(b"package")
        );
        for row in &self.extra_rows {
            manifest.push_str(&row.replace("{asset}", &asset));
            manifest.push('\n');
        }
        manifest.push_str(&format!("# scribe-release v{NEWEST}\n"));
        let manifest = manifest.into_bytes();
        let mut signature = sign_checksums(&manifest);
        if self.sign_bad && !signature.is_empty() {
            signature[0] ^= 0xff;
        }
        self.files
            .insert(String::from("scribe-checksums.txt"), manifest);
        self.files
            .insert(String::from("scribe-checksums.txt.sig"), signature);
        self.files.insert(asset, binary.to_vec());
        self
    }
}

impl Children for Fake {
    fn fetch(&self, fetch: &Fetch<'_>) -> Result<Vec<u8>, ChildError> {
        self.calls.borrow_mut().push(format!("fetch {}", fetch.url));
        let name = fetch.url.rsplit('/').next().unwrap_or_default();
        if let Some(path) = &self.tamper
            && !name.ends_with(".sha256")
            && name.starts_with("scribe-")
            && name != "scribe-checksums.txt"
            && name != "scribe-checksums.txt.sig"
        {
            std::fs::write(path, b"swapped binary").unwrap_or_else(|error| panic!("{error}"));
        }
        self.files
            .get(name)
            .cloned()
            .ok_or_else(|| ChildError::Failed(String::from("HTTP 404")))
    }

    fn npm_install(&self, archive: &[u8]) -> Result<(), ChildError> {
        assert_eq!(archive, b"package");
        self.calls.borrow_mut().push(String::from("npm verified"));
        if self.npm_missing {
            return Err(ChildError::Missing("npm"));
        }
        if let Some(package) = &self.npm_upgrades {
            std::fs::write(
                package.join("package.json"),
                format!(r#"{{"name":"@orbit-tools/scribe","version":"{NEWEST}"}}"#),
            )
            .unwrap_or_else(|error| panic!("{error}"));
            std::fs::write(package.join("binaries/scribe"), b"new binary")
                .unwrap_or_else(|error| panic!("{error}"));
        }
        if let Some(package) = &self.npm_blocks_scripts {
            std::fs::write(
                package.join("package.json"),
                format!(r#"{{"name":"@orbit-tools/scribe","version":"{NEWEST}"}}"#),
            )
            .unwrap_or_else(|error| panic!("{error}"));
            std::fs::remove_file(package.join("binaries/scribe"))
                .unwrap_or_else(|error| panic!("{error}"));
        }
        if let Some((package, symlink)) = &self.npm_unusable {
            std::fs::write(
                package.join("package.json"),
                format!(r#"{{"name":"@orbit-tools/scribe","version":"{NEWEST}"}}"#),
            )
            .unwrap_or_else(|error| panic!("{error}"));
            let binary = package.join("binaries/scribe");
            std::fs::remove_file(&binary).unwrap_or_else(|error| panic!("{error}"));
            if *symlink {
                #[cfg(unix)]
                std::os::unix::fs::symlink("absent", &binary)
                    .unwrap_or_else(|error| panic!("{error}"));
            } else {
                std::fs::create_dir(&binary).unwrap_or_else(|error| panic!("{error}"));
            }
        }
        Ok(())
    }

    fn init(
        &self,
        executable: &Path,
        provider: Provider,
        target: &Path,
    ) -> Result<Vec<u8>, ChildError> {
        self.calls.borrow_mut().push(format!(
            "init {} {provider} {}",
            executable.display(),
            target.display()
        ));
        match self
            .init_reply
            .clone()
            .unwrap_or(Ok(String::from(r#"{"changed":false}"#)))
        {
            Ok(json) => Ok(json.into_bytes()),
            Err(message) => Err(ChildError::Failed(message)),
        }
    }

    fn refresh_timer(&self, executable: &Path) -> Result<Vec<u8>, ChildError> {
        self.calls
            .borrow_mut()
            .push(format!("refresh {}", executable.display()));
        Ok(br#"{"changed":false}"#.to_vec())
    }
}

/// A temporary directory with a data root, a project and an executable.
struct Host {
    dir: tempfile::TempDir,
}

impl Host {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap_or_else(|error| panic!("{error}")),
        }
    }

    /// A temporary directory whose name starts with `prefix`, so a test can put
    /// characters a shell must quote into every path under it.
    fn new_with_prefix(prefix: &str) -> Self {
        Self {
            dir: tempfile::Builder::new()
                .prefix(prefix)
                .tempdir()
                .unwrap_or_else(|error| panic!("{error}")),
        }
    }

    fn executable(path: PathBuf) -> Executable {
        let resolved = std::fs::canonicalize(&path).unwrap_or_else(|error| panic!("{error}"));
        Executable {
            invoked: path,
            resolved,
        }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    fn write(&self, rel: &str, bytes: &[u8]) -> PathBuf {
        let path = self.path(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap_or_else(|error| panic!("{error}"));
        }
        std::fs::write(&path, bytes).unwrap_or_else(|error| panic!("{error}"));
        path
    }

    /// A binary at `rel` that `install.sh` installed: its receipt beside it.
    fn installed(&self, rel: &str) -> Executable {
        let path = self.write(rel, b"old binary");
        let receipt = path.with_file_name(".scribe-installed.sha256");
        std::fs::write(
            &receipt,
            format!("{}\n", crate::text::bytes_sha256(b"old binary")),
        )
        .unwrap_or_else(|error| panic!("{error}"));
        Self::executable(path)
    }

    /// A binary the npm package installed, with its manifest.
    fn npm(&self) -> Executable {
        let package = NPM_PACKAGE_DIR;
        self.write(
            &format!("{package}/package.json"),
            br#"{"name":"@orbit-tools/scribe","version":"0.3.0"}"#,
        );
        Self::executable(self.write(&format!("{package}/binaries/scribe"), b"old binary"))
    }

    /// A project with a Claude Code `init` receipt, recorded in the root as
    /// `init` records it.
    fn project(&self) -> PathBuf {
        self.write("project/.claude/scribe-init.json", b"{}");
        let project =
            std::fs::canonicalize(self.path("project")).unwrap_or_else(|error| panic!("{error}"));
        self.record(&project);
        project
    }

    /// Record `project`'s Claude Code `init` in the root, as `init` does.
    fn record(&self, project: &Path) {
        let project = std::fs::canonicalize(project).unwrap_or_else(|error| panic!("{error}"));
        self.ctx()
            .store()
            .write(|tx| tx.init_targets().record(Provider::ClaudeCode, &project))
            .unwrap_or_else(|error: crate::Error| panic!("{error}"));
    }

    fn ctx(&self) -> Context {
        Context::at(self.path("root"), None)
    }
}

fn run(
    host: &Host,
    fake: &Fake,
    exe: &Executable,
    version: Option<&str>,
    check: bool,
    target: &Path,
) -> Result<crate::app::update::UpdateReport, CommandError> {
    let version = version.map(|version| {
        version
            .parse::<Version>()
            .unwrap_or_else(|entry| panic!("{entry}"))
    });
    update(
        &host.ctx(),
        fake,
        exe,
        Request {
            version,
            check,
            target: Some(target),
        },
        || Ok(Some(TEST_SIGNING_PUB.to_owned())),
        |_| Ok(()),
    )
}

fn message(error: CommandError) -> (String, &'static str) {
    let code = error.code();
    (error.to_string(), code)
}

#[test]
fn check_looks_up_the_newest_release_once_and_changes_nothing() {
    let host = Host::new();
    let exe = host.installed("bin/scribe");
    let project = host.project();
    let fake = Fake::default().publish(b"new binary", None);

    let report =
        run(&host, &fake, &exe, None, true, &project).unwrap_or_else(|error| panic!("{error}"));

    assert_eq!(report.release, NEWEST);
    assert_eq!(report.channel, Channel::Installer);
    assert_eq!(report.binary, BinaryStatus::Available);
    assert_eq!(report.projects[0].status, ProjectStatus::Found);
    assert_eq!(fake.calls().len(), 1, "{:?}", fake.calls());
    assert!(fake.calls()[0].ends_with("/releases/latest"));
    assert_eq!(
        std::fs::read(&exe.resolved).ok(),
        Some(b"old binary".to_vec())
    );
}

#[test]
fn newest_resolves_once_and_every_step_uses_that_tag() {
    let host = Host::new();
    let exe = host.installed("bin/scribe");
    let project = host.project();
    let fake = Fake {
        init_reply: Some(Ok(String::from(r#"{"changed":true}"#))),
        ..Fake::default()
    }
    .publish(b"new binary", None);

    let report =
        run(&host, &fake, &exe, None, false, &project).unwrap_or_else(|error| panic!("{error}"));

    assert_eq!(report.binary, BinaryStatus::Replaced);
    assert_eq!(report.projects[0].status, ProjectStatus::Updated);
    let calls = fake.calls();
    assert_eq!(
        calls
            .iter()
            .filter(|call| call.ends_with("/releases/latest"))
            .count(),
        1
    );
    for download in calls
        .iter()
        .filter(|call| call.contains("/releases/download/"))
    {
        assert!(download.contains(&format!("/v{NEWEST}/")), "{download}");
    }
    assert_eq!(
        calls.last().map(String::as_str),
        Some(
            format!(
                "init {} claude-code {}",
                exe.invoked.display(),
                project.display()
            )
            .as_str()
        ),
        "the new binary converges as the path it ran as"
    );
    assert_eq!(
        std::fs::read(&exe.resolved).ok(),
        Some(b"new binary".to_vec())
    );
    let receipt = std::fs::read_to_string(exe.resolved.with_file_name(".scribe-installed.sha256"))
        .unwrap_or_default();
    assert_eq!(receipt.trim(), crate::text::bytes_sha256(b"new binary"));
}

#[test]
fn a_checksum_mismatch_replaces_nothing_and_converges_nothing() {
    let host = Host::new();
    let exe = host.installed("bin/scribe");
    let project = host.project();
    let fake = Fake::default().publish(b"new binary", Some(&"0".repeat(64)));

    let (_, code) = message(
        run(&host, &fake, &exe, Some(NEWEST), false, &project)
            .err()
            .unwrap_or_else(|| panic!("ran")),
    );

    assert_eq!(code, "checksum_mismatch");
    assert_eq!(
        std::fs::read(&exe.resolved).ok(),
        Some(b"old binary".to_vec())
    );
    assert!(!fake.calls().iter().any(|code| code.starts_with("init")));
}

#[test]
fn a_duplicate_asset_row_replaces_nothing_and_converges_nothing() {
    let binary = b"new binary";
    let real = crate::text::bytes_sha256(binary);
    let other = "0".repeat(64);
    for row in [
        format!("{real}  {{asset}}"),
        format!("{other}  {{asset}}"),
        format!("{real} *./dist/{{asset}}"),
    ] {
        let host = Host::new();
        let exe = host.installed("bin/scribe");
        let project = host.project();
        let fake = Fake {
            extra_rows: vec![row],
            ..Fake::default()
        }
        .publish(binary, None);

        let (message, code) = message(
            run(&host, &fake, &exe, Some(NEWEST), false, &project)
                .err()
                .unwrap_or_else(|| panic!("ran")),
        );

        assert_eq!(code, "update_failed", "{message}");
        assert!(message.contains("more than one checksum"), "{message}");
        assert_eq!(
            std::fs::read(&exe.resolved).ok(),
            Some(b"old binary".to_vec())
        );
        assert!(!fake.calls().iter().any(|code| code.starts_with("init")));
    }
}

#[test]
fn a_bad_checksum_signature_replaces_nothing_and_converges_nothing() {
    let host = Host::new();
    let exe = host.installed("bin/scribe");
    let project = host.project();
    let fake = Fake {
        sign_bad: true,
        ..Fake::default()
    }
    .publish(b"new binary", None);

    let (_, code) = message(
        run(&host, &fake, &exe, Some(NEWEST), false, &project)
            .err()
            .unwrap_or_else(|| panic!("ran")),
    );

    assert_eq!(code, "checksum_signature_mismatch");
    assert_eq!(
        std::fs::read(&exe.resolved).ok(),
        Some(b"old binary".to_vec())
    );
    assert!(!fake.calls().iter().any(|code| code.starts_with("init")));
}

#[test]
fn a_binary_without_matching_provenance_is_reported_never_replaced() {
    for receipt in [None, Some("f".repeat(64))] {
        let host = Host::new();
        let path = host.write("bin/scribe", b"made by make install");
        if let Some(digest) = &receipt {
            host.write("bin/.scribe-installed.sha256", digest.as_bytes());
        }
        let exe = Host::executable(path);
        let project = host.project();
        let fake = Fake::default().publish(b"new binary", None);

        let check = run(&host, &fake, &exe, Some(NEWEST), true, &project)
            .unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(check.channel, Channel::Unowned);
        assert!(
            check.next[0].contains(&format!("sh install.sh v{NEWEST}")),
            "{:?}",
            check.next
        );

        let (text, code) = message(
            run(&host, &fake, &exe, Some(NEWEST), false, &project)
                .err()
                .unwrap_or_else(|| panic!("ran")),
        );
        assert_eq!(code, "binary_unowned");
        assert!(
            text.contains(&format!("exactly one signed tag matching v{NEWEST}"))
                && !text.contains("npm install -g"),
            "{text}"
        );
        assert_eq!(
            std::fs::read(&exe.resolved).ok(),
            Some(b"made by make install".to_vec())
        );
        assert!(fake.calls().is_empty(), "{:?}", fake.calls());
    }
}

#[test]
fn an_npm_owned_binary_is_upgraded_through_npm_never_written() {
    let host = Host::new();
    let exe = host.npm();
    let project = host.project();
    let fake = Fake {
        npm_upgrades: Some(host.path(NPM_PACKAGE_DIR)),
        ..Fake::default().publish(b"binary", None)
    };

    let report = run(&host, &fake, &exe, Some(NEWEST), false, &project)
        .unwrap_or_else(|error| panic!("{error}"));

    assert_eq!(report.channel, Channel::Npm);
    assert_eq!(report.binary, BinaryStatus::Upgraded);
    assert_eq!(fake.calls()[3], "npm verified");
    assert!(fake.calls()[4].starts_with("init "), "{:?}", fake.calls());
}

#[test]
fn an_npm_that_upgrades_another_prefix_is_reported_and_nothing_converges() {
    let host = Host::new();
    let exe = host.npm();
    let project = host.project();
    let fake = Fake::default().publish(b"binary", None);

    let (text, code) = message(
        run(&host, &fake, &exe, Some(NEWEST), false, &project)
            .err()
            .unwrap_or_else(|| panic!("ran")),
    );

    assert_eq!(code, "npm_not_upgraded");
    assert!(
        text.contains(&format!(
            "`npm install -g --offline ./scribe-npm-{NEWEST}.tgz`"
        )),
        "{text}"
    );
    assert!(!fake.calls().iter().any(|code| code.starts_with("init")));
}

#[test]
fn an_npm_that_blocks_install_scripts_reports_how_to_download_the_binary() {
    assert_npm_block_reports_the_shim_recovery(&Host::new());
}

#[test]
fn an_npm_that_blocks_install_scripts_in_a_quoted_root_reports_how_to_download_the_binary() {
    assert_npm_block_reports_the_shim_recovery(&Host::new_with_prefix("awk ward's "));
}

fn assert_npm_block_reports_the_shim_recovery(host: &Host) {
    let exe = host.npm();
    let project = host.project();
    let fake = Fake {
        npm_blocks_scripts: Some(host.path(NPM_PACKAGE_DIR)),
        ..Fake::default().publish(b"binary", None)
    };

    let (text, code) = message(
        run(host, &fake, &exe, Some(NEWEST), false, &project)
            .err()
            .unwrap_or_else(|| panic!("ran")),
    );

    assert_eq!(code, "npm_binary_missing");
    assert!(text.contains("postinstall"), "{text}");
    assert!(!text.contains("another prefix"), "{text}");
    let package = std::fs::canonicalize(host.path(NPM_PACKAGE_DIR)).unwrap();
    let root = shell_word(&host.path("root")).unwrap();
    let shim = shell_word(&package.join("bin/scribe.js")).unwrap();
    let target = shell_word(&project).unwrap();
    let binary = shell_word(&exe.resolved).unwrap();
    assert!(
        text.contains(&format!(
            "`env -u SCRIBE_BINARY -u SCRIBE_SKIP_DOWNLOAD node {shim} --root {root} update --version {NEWEST} --target {target}`"
        )),
        "the recovery runs this package's shim, not a `scribe` on PATH, with the wrapper's download overrides cleared, and quotes all paths as shell words: {text}"
    );
    assert!(
        text.contains(&format!(
            "then `{binary} --root {root} update --version {NEWEST} --target {target}`"
        )),
        "the approved-postinstall follow-up keeps the selected root: {text}"
    );
    assert!(!fake.calls().iter().any(|code| code.starts_with("init")));
}

#[test]
fn the_recovery_command_passes_an_awkward_target_as_one_argument() {
    let host = Host::new();
    let package = "awk ward's/lib/node_modules/@orbit-tools/scribe";
    host.write(
        &format!("{package}/package.json"),
        br#"{"name":"@orbit-tools/scribe","version":"0.3.0"}"#,
    );
    let exe = Host::executable(host.write(&format!("{package}/binaries/scribe"), b"old binary"));
    let project = host.write("it's a project/.claude/scribe-init.json", b"{}");
    let project = project
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .to_path_buf();
    let fake = Fake {
        npm_blocks_scripts: Some(host.path(package)),
        ..Fake::default().publish(b"binary", None)
    };

    let (text, _) = message(
        run(&host, &fake, &exe, Some(NEWEST), false, &project)
            .err()
            .unwrap_or_else(|| panic!("ran")),
    );

    let project = std::fs::canonicalize(project).unwrap();
    let quoted = format!("'{}'", project.display().to_string().replace('\'', "'\\''"));
    let binary = std::fs::canonicalize(host.path(package))
        .unwrap()
        .join("binaries/scribe");
    let quoted_binary = {
        let text = binary.to_string_lossy();
        let plain = !text.is_empty()
            && text
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || "_@%+=:,./-".contains(ch));
        if plain {
            text.into_owned()
        } else {
            format!("'{}'", text.replace('\'', "'\\''"))
        }
    };
    assert!(
        text.contains(&format!("--target {quoted}`")),
        "the target is one shell word: {text}"
    );
    assert!(
        text.contains(&format!(
            "then `{quoted_binary} --root {} update --version {NEWEST} --target {quoted}`",
            shell_word(&host.path("root")).unwrap()
        )),
        "the executable and selected root are shell words: {text}"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Simulate the approved reinstall and put a different install first on PATH.
        std::fs::write(&binary, "#!/bin/sh\nprintf '%s\\n' \"$@\"\n").unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
        let other = host.write("other/scribe", b"#!/bin/sh\necho wrong-install\n");
        std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o755)).unwrap();
        let retry = text
            .rsplit("then `")
            .next()
            .unwrap()
            .split('`')
            .next()
            .unwrap();
        let output = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(retry)
            .env("HOME", host.dir.path())
            .env("PATH", other.parent().unwrap())
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            format!(
                "--root\n{}\nupdate\n--version\n{NEWEST}\n--target\n{}\n",
                host.path("root").display(),
                project.display()
            )
        );
    }
}

#[cfg(unix)]
#[test]
fn non_utf8_npm_or_project_path_gets_native_recovery_advice() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    use crate::app::update::flow::non_utf8_npm_recovery;

    // APFS rejects invalid UTF-8 names. The diagnostic uses Path values only.
    let invalid = Path::new(OsStr::from_bytes(b"invalid\xff"));
    let valid = Path::new("valid");
    let control = Path::new("ctrl\nroot");
    let backtick = Path::new("root`tick");
    let release = NEWEST.parse::<Version>().unwrap();
    assert!(
        non_utf8_npm_recovery(
            valid,
            Place {
                target: valid,
                root: valid,
            },
            release,
        )
        .is_none()
    );
    for (package, target, root, expects_root) in [
        (invalid, valid, valid, Some("valid")),
        (valid, invalid, valid, Some("valid")),
        (invalid, valid, backtick, Some("'root`tick'")),
        (valid, valid, invalid, None),
        (invalid, valid, control, None),
    ] {
        let (text, code) =
            message(non_utf8_npm_recovery(package, Place { target, root }, release).unwrap());
        assert_eq!(code, "npm_binary_missing");
        assert!(text.contains("not UTF-8"), "{text}");
        assert!(text.contains("--target ."), "{text}");
        assert!(text.contains("shell completion"), "{text}");
        assert!(!text.contains('\u{fffd}'), "{text}");
        assert!(!text.contains("node "), "{text}");
        assert!(!text.contains("$'"), "{text}");
        match expects_root {
            Some(root_word) => {
                assert!(
                    text.contains(&format!(
                        "<absolute-UTF-8-directory>/scribe --root {root_word} update --version {NEWEST} --target ."
                    )),
                    "{text}"
                );
            }
            None => {
                assert!(
                    text.contains(&format!(
                        "`<absolute-UTF-8-directory>/scribe update --version {NEWEST} --target .`"
                    )) && text.contains("with --root naming the data directory this update read"),
                    "{text}"
                );
                assert!(!text.contains("ctrl\nroot"), "{text}");
            }
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn native_recovery_preserves_paths_on_a_non_utf8_filesystem() {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};

    for invalid_package in [false, true] {
        let host = Host::new();
        let original = host.npm();
        let original_package = host.path(NPM_PACKAGE_DIR);
        let mut package = original_package.clone();
        if invalid_package {
            let prefix = host.path("prefix");
            let new_prefix = host
                .dir
                .path()
                .join(std::ffi::OsString::from_vec(b"pre\xfffix".to_vec()));
            std::fs::rename(&prefix, &new_prefix).unwrap();
            package = new_prefix.join("lib/node_modules/@orbit-tools/scribe");
        }
        let exe = if invalid_package {
            Host::executable(package.join("binaries/scribe"))
        } else {
            original
        };
        let project = if invalid_package {
            host.project()
        } else {
            let path = host
                .dir
                .path()
                .join(std::ffi::OsString::from_vec(b"project\xff".to_vec()));
            std::fs::create_dir_all(path.join(".claude")).unwrap();
            std::fs::write(path.join(".claude/scribe-init.json"), b"{}").unwrap();
            path
        };
        let invalid_path = if invalid_package { &package } else { &project };
        assert!(invalid_path.as_os_str().as_bytes().contains(&0xff));
        let cwd = std::process::Command::new("sh")
            .args(["-c", "pwd -P"])
            .current_dir(invalid_path)
            .env("HOME", host.dir.path())
            .output()
            .unwrap();
        assert!(cwd.status.success());
        assert_eq!(
            cwd.stdout.strip_suffix(b"\n").unwrap(),
            std::fs::canonicalize(invalid_path)
                .unwrap()
                .as_os_str()
                .as_bytes()
        );
        let fake = Fake {
            npm_blocks_scripts: Some(package),
            ..Fake::default().publish(b"binary", None)
        };
        let (text, code) = message(
            run(&host, &fake, &exe, Some(NEWEST), false, &project)
                .err()
                .unwrap_or_else(|| panic!("ran")),
        );
        assert_eq!(code, "npm_binary_missing");
        assert!(text.contains("--target ."), "{text}");
        assert!(
            text.contains(&format!(
                "--root {} update --version {NEWEST} --target .",
                shell_word(&host.path("root")).unwrap()
            )),
            "{text}"
        );
    }
}

#[test]
#[cfg(unix)]
fn an_unusable_npm_binary_is_not_reported_as_missing_or_used() {
    for symlink in [false, true] {
        let host = Host::new();
        let exe = host.npm();
        let project = host.project();
        let fake = Fake {
            npm_unusable: Some((host.path(NPM_PACKAGE_DIR), symlink)),
            ..Fake::default().publish(b"binary", None)
        };
        let (text, code) = message(
            run(&host, &fake, &exe, Some(NEWEST), false, &project)
                .err()
                .unwrap_or_else(|| panic!("ran")),
        );
        assert_eq!(code, "npm_binary_unusable");
        assert!(text.contains("unusable"), "{text}");
        assert!(
            !text.contains("missing") && !text.contains("postinstall"),
            "{text}"
        );
        assert!(!fake.calls().iter().any(|code| code.starts_with("init")));
    }
}

#[test]
fn an_installer_binary_that_changed_during_the_download_is_not_replaced() {
    let host = Host::new();
    let exe = host.installed("bin/scribe");
    let project = host.project();
    let fake = Fake {
        tamper: Some(exe.resolved.clone()),
        ..Fake::default().publish(b"new binary", None)
    };

    let (_, code) = message(
        run(&host, &fake, &exe, Some(NEWEST), false, &project)
            .err()
            .unwrap_or_else(|| panic!("ran")),
    );

    assert_eq!(code, "binary_unowned");
    assert_eq!(
        std::fs::read(&exe.resolved).ok(),
        Some(b"swapped binary".to_vec())
    );
    assert!(!fake.calls().iter().any(|code| code.starts_with("init")));
}

fn receive_before_deadline<T, R>(
    receiver: &std::sync::mpsc::Receiver<T>,
    worker: &std::thread::ScopedJoinHandle<'_, R>,
    deadline: std::time::Instant,
    label: &str,
) -> T {
    loop {
        assert!(
            !worker.is_finished(),
            "{label} exited before sending its signal"
        );
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        assert!(
            !remaining.is_zero(),
            "{label} did not send its signal before the deadline"
        );
        match receiver.recv_timeout(remaining.min(CONCURRENT_UPDATE_POLL)) {
            Ok(value) => return value,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                panic!("{label} disconnected before sending its signal")
            }
        }
    }
}

fn wait_for_worker_before_deadline<R>(
    worker: &std::thread::ScopedJoinHandle<'_, R>,
    deadline: std::time::Instant,
    label: &str,
) {
    while !worker.is_finished() {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        assert!(
            !remaining.is_zero(),
            "{label} did not finish before the deadline"
        );
        std::thread::sleep(remaining.min(CONCURRENT_UPDATE_POLL));
    }
}

fn assert_contender_excluded_then_resume_first(
    lock_excluded: bool,
    resume_tx: std::sync::mpsc::SyncSender<()>,
) {
    resume_tx
        .send(())
        .expect("the first update worker should still be waiting");
    assert!(
        lock_excluded,
        "contender unexpectedly acquired the install lock"
    );
}

#[test]
fn unexpected_lock_acquisition_fails_after_releasing_first_worker() {
    let deadline = std::time::Instant::now() + CONCURRENT_UPDATE_DEADLINE;
    std::thread::scope(|scope| {
        let (resume_tx, resume_rx) = std::sync::mpsc::sync_channel(1);
        let first = scope.spawn(move || {
            resume_rx
                .recv_timeout(CONCURRENT_UPDATE_DEADLINE)
                .expect("the contender should release the first worker");
        });
        let second =
            scope.spawn(move || assert_contender_excluded_then_resume_first(false, resume_tx));

        wait_for_worker_before_deadline(&first, deadline, "first update worker");
        wait_for_worker_before_deadline(&second, deadline, "contender worker");

        first.join().unwrap();
        let panic = second
            .join()
            .expect_err("unexpected lock acquisition should fail the assertion");
        let message = panic
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
            .unwrap_or_default();
        assert_eq!(message, "contender unexpectedly acquired the install lock");
    });
}

#[test]
fn concurrent_installer_updates_serialize_the_check_and_both_writes() {
    let host = Host::new();
    let exe = host.installed("bin/scribe");
    let receipt = exe.resolved.with_file_name(".scribe-installed.sha256");
    let lock = exe.resolved.with_file_name(".scribe-install.lock");
    let old_digest = crate::text::bytes_sha256(b"old binary");
    let version = NEWEST.parse::<Version>().unwrap();
    let deadline = std::time::Instant::now() + CONCURRENT_UPDATE_DEADLINE;
    let (checked_tx, checked_rx) = std::sync::mpsc::sync_channel(1);
    let (resume_tx, resume_rx) = std::sync::mpsc::sync_channel(1);
    std::thread::scope(|scope| {
        let executable = &exe.resolved;
        let receipt_ref = &receipt;
        let old_digest_ref = &old_digest;
        let target = host.dir.path();
        let first = scope.spawn(move || {
            replace_after_check(
                executable,
                receipt_ref,
                old_digest_ref,
                b"first",
                version,
                Place {
                    target,
                    root: target,
                },
                || {
                    checked_tx.send(()).unwrap();
                    resume_rx
                        .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
                        .expect("the contender should resume the first update worker");
                },
            )
        });
        receive_before_deadline(&checked_rx, &first, deadline, "first update worker");
        let second_executable = &exe.resolved;
        let second_receipt = &receipt;
        let second_old_digest = &old_digest;
        let second_target = host.dir.path();
        let second = scope.spawn(move || {
            let lock_excluded =
                cw_fs::Lock::acquire(&lock, "competitor", std::time::Duration::ZERO).is_err();
            assert_contender_excluded_then_resume_first(lock_excluded, resume_tx);
            replace_after_check(
                second_executable,
                second_receipt,
                second_old_digest,
                b"second",
                version,
                Place {
                    target: second_target,
                    root: second_target,
                },
                || {},
            )
        });
        wait_for_worker_before_deadline(&first, deadline, "first update worker");
        wait_for_worker_before_deadline(&second, deadline, "contender worker");
        first.join().unwrap().unwrap();
        assert_eq!(
            message(second.join().unwrap().unwrap_err()).1,
            "binary_unowned"
        );
    });
    assert_eq!(std::fs::read(&exe.resolved).unwrap(), b"first");
    assert_eq!(
        std::fs::read_to_string(receipt).unwrap().trim(),
        crate::text::bytes_sha256(b"first")
    );
}

#[cfg(unix)]
#[test]
fn preceding_generation_lock_excludes_replacement() {
    let host = Host::new();
    let exe = host.installed("bin/scribe");
    let receipt = exe.resolved.with_file_name(".scribe-installed.sha256");
    let legacy = host.path(".scribe-install.lock");
    let digest = crate::text::bytes_sha256(b"old binary");
    let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);
    let (release_tx, release_rx) = std::sync::mpsc::sync_channel(1);
    std::thread::scope(|scope| {
        let holder = scope.spawn(move || {
            let _lock =
                cw_fs::Lock::acquire(&legacy, "old writer", std::time::Duration::ZERO).unwrap();
            ready_tx.send(()).unwrap();
            release_rx
                .recv_timeout(std::time::Duration::from_secs(20))
                .unwrap();
        });
        ready_rx.recv().unwrap();
        let result = replace_after_check(
            &exe.resolved,
            &receipt,
            &digest,
            b"new binary",
            NEWEST.parse().unwrap(),
            Place {
                target: host.dir.path(),
                root: host.dir.path(),
            },
            || panic!("checked under old lock"),
        );
        assert!(result.is_err());
        assert_eq!(std::fs::read(&exe.resolved).unwrap(), b"old binary");
        assert_eq!(std::fs::read_to_string(&receipt).unwrap().trim(), digest);
        release_tx.send(()).unwrap();
        holder.join().unwrap();
    });
}

/// A failure to create a lock file, as the kernel reports it. A read-only
/// filesystem needs a mount these tests cannot make, so the kind is injected.
fn creation_failure(path: &Path, kind: std::io::ErrorKind) -> cw_fs::Error {
    cw_fs::Error::Io {
        action: "open lock file",
        path: path.to_path_buf(),
        source: std::io::Error::from(kind),
    }
}

#[test]
fn a_read_only_filesystem_skips_only_an_absent_legacy_lock() {
    let host = Host::new();
    let absent = host.path(".scribe-install.lock");
    let skipped = take_legacy_lock(&absent, |path| {
        Err(creation_failure(
            path,
            std::io::ErrorKind::ReadOnlyFilesystem,
        ))
    });
    assert!(matches!(skipped, Ok(None)));

    let present = host.write(".scribe-install.lock", b"");
    let refused = take_legacy_lock(&present, |path| {
        Err(creation_failure(
            path,
            std::io::ErrorKind::ReadOnlyFilesystem,
        ))
    });
    let Err(error) = refused else {
        panic!("an existing lock is refused");
    };
    let (text, code) = message(error);
    assert_eq!(code, "update_failed");
    assert!(text.contains("could not lock installation"), "{text}");
}

#[test]
fn permission_denial_skips_only_an_absent_legacy_lock() {
    let host = Host::new();
    let absent = host.path(".scribe-install.lock");
    let skipped = take_legacy_lock(&absent, |path| {
        Err(creation_failure(path, std::io::ErrorKind::PermissionDenied))
    });
    assert!(matches!(skipped, Ok(None)));

    let present = host.write(".scribe-install.lock", b"");
    let refused = take_legacy_lock(&present, |path| {
        Err(creation_failure(path, std::io::ErrorKind::PermissionDenied))
    });
    assert!(refused.is_err(), "an inaccessible existing lock is refused");
}

#[test]
fn other_creation_failures_refuse_even_an_absent_legacy_lock() {
    let host = Host::new();
    let absent = host.path(".scribe-install.lock");
    let refused = take_legacy_lock(&absent, |path| {
        Err(creation_failure(path, std::io::ErrorKind::StorageFull))
    });
    assert!(refused.is_err());
}

#[cfg(unix)]
#[test]
fn a_symlinked_legacy_lock_is_refused_as_unsafe() {
    let host = Host::new();
    let target = host.write("elsewhere", b"");
    let legacy = host.path(".scribe-install.lock");
    std::os::unix::fs::symlink(&target, &legacy).unwrap();
    let refused = take_legacy_lock(&legacy, |path| {
        cw_fs::Lock::acquire(path, "scribe update", std::time::Duration::ZERO)
    });
    assert!(refused.is_err());
}

#[cfg(unix)]
#[test]
fn the_installation_lock_needs_no_write_access_above_the_install_directory() {
    use std::os::unix::fs::PermissionsExt;

    let host = Host::new();
    let exe = host.installed("parent/bin/scribe");
    let parent = host.path("parent");
    let alias = host.path("alias");
    std::os::unix::fs::symlink(parent.join("bin"), &alias).unwrap();
    let receipt = exe.resolved.with_file_name(".scribe-installed.sha256");
    let lock = exe.resolved.with_file_name(".scribe-install.lock");
    let digest = crate::text::bytes_sha256(b"old binary");
    let version = NEWEST.parse::<Version>().unwrap();
    std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o555)).unwrap();

    let replaced = replace_after_check(
        &exe.resolved,
        &receipt,
        &digest,
        b"new binary",
        version,
        Place {
            target: host.dir.path(),
            root: host.dir.path(),
        },
        || {
            // The lock is held now; the aliased path reaches the same file.
            let through_alias = alias.join(".scribe-install.lock");
            assert!(
                cw_fs::Lock::acquire(&through_alias, "alias", std::time::Duration::ZERO).is_err()
            );
        },
    );
    std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o755)).unwrap();

    replaced.unwrap();
    assert!(lock.is_file());
    assert!(!parent.join(".scribe-install.lock").exists());
    assert_eq!(std::fs::read(&exe.resolved).unwrap(), b"new binary");
    assert_eq!(
        std::fs::read_to_string(receipt).unwrap().trim(),
        crate::text::bytes_sha256(b"new binary")
    );
}

#[test]
fn without_npm_the_exact_commands_are_reported() {
    let host = Host::new();
    let exe = host.npm();
    let project = host.project();
    let fake = Fake {
        npm_missing: true,
        ..Fake::default().publish(b"binary", None)
    };

    let (text, code) = message(
        run(&host, &fake, &exe, Some(NEWEST), false, &project)
            .err()
            .unwrap_or_else(|| panic!("ran")),
    );

    assert_eq!(code, "npm_required");
    assert!(
        text.contains(&format!(
            "`npm install -g --offline ./scribe-npm-{NEWEST}.tgz`"
        )),
        "{text}"
    );
    assert!(
        text.contains(&format!(
            "`scribe --root {} update --version {NEWEST} --target {}`",
            shell_word(&host.path("root")).unwrap(),
            shell_word(&project).unwrap()
        )),
        "{text}"
    );
}

#[test]
fn a_node_modules_path_without_the_manifest_is_not_npm_owned() {
    let host = Host::new();
    let exe = Host::executable(host.write(
        "prefix/lib/node_modules/@orbit-tools/scribe/binaries/scribe",
        b"old binary",
    ));
    let project = host.project();
    let report = run(&host, &Fake::default(), &exe, Some(NEWEST), true, &project)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(report.channel, Channel::Unowned);
}

#[test]
fn at_the_running_version_update_only_converges_and_is_idempotent() {
    let host = Host::new();
    let exe = host.installed("bin/scribe");
    let project = host.project();
    let running = env!("CARGO_PKG_VERSION");
    let fake = Fake::default();

    for _ in 0..2 {
        let report = run(&host, &fake, &exe, Some(running), false, &project)
            .unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(report.binary, BinaryStatus::Current);
        assert_eq!(report.projects[0].status, ProjectStatus::Unchanged);
        assert!(!report.changed);
    }
    assert!(
        fake.calls().iter().all(|code| code.starts_with("init")),
        "{:?}",
        fake.calls()
    );
}

#[test]
fn an_init_refusal_ends_update_with_the_command_to_rerun() {
    let host = Host::new();
    let exe = host.installed("bin/scribe");
    let project = host.project();
    let fake = Fake {
        init_reply: Some(Err(String::from(
            "skill exists with user-modified or unowned contents",
        ))),
        ..Fake::default()
    };

    let (text, code) = message(
        run(
            &host,
            &fake,
            &exe,
            Some(env!("CARGO_PKG_VERSION")),
            false,
            &project,
        )
        .err()
        .unwrap_or_else(|| panic!("ran")),
    );

    assert_eq!(code, "update_failed");
    assert!(text.contains("user-modified"), "{text}");
    assert!(
        text.contains(&format!(
            "{} --root {} --provider claude-code init --target {}",
            exe.invoked.display(),
            host.path("root").display(),
            project.display()
        )),
        "{text}"
    );
}

#[test]
fn the_real_adapter_refuses_to_run_a_test_harness_as_the_new_binary() {
    let host = Host::new();
    let harness = std::env::current_exe().unwrap_or_else(|error| panic!("{error}"));
    let ctx = host.ctx();
    let refused = Supervised::new(&ctx).init(&harness, Provider::ClaudeCode, &host.path("project"));
    match refused {
        Err(ChildError::Failed(message)) => assert!(message.contains("test harness"), "{message}"),
        Err(ChildError::Missing(program)) => panic!("missing {program}"),
        Ok(_) => panic!("the harness ran"),
    }
}

/// Extract the first inline backtick code span from `text`, handling both
/// single-backtick spans and multi-backtick padded spans.
fn first_code_span(text: &str) -> &str {
    let start = text.find('`').unwrap();
    let rest = &text[start..];
    let fence_len = rest.bytes().take_while(|byte| *byte == b'`').count();
    let fence = &rest[..fence_len];
    let after_open = &rest[fence_len..];
    let close = after_open.find(fence).unwrap();
    let inner = &after_open[..close];
    if fence_len > 1 {
        inner
            .strip_prefix(' ')
            .and_then(|trimmed| trimmed.strip_suffix(' '))
            .unwrap_or(inner)
    } else {
        inner
    }
}

#[cfg(unix)]
fn posix_shells() -> Vec<&'static str> {
    ["/bin/sh", "/bin/dash"]
        .into_iter()
        .filter(|shell| Path::new(shell).is_file())
        .collect()
}

#[test]
fn shell_word_keeps_normal_and_punctuated_paths_literal() {
    let host = Host::new();
    let marker = host.path("side-effect");
    let plain = "/usr/local/bin/scribe_0.5-1.0";
    assert_eq!(shell_word(Path::new(plain)).as_deref(), Some(plain));
    assert_eq!(shell_word(Path::new("")).as_deref(), Some("''"));

    let printable_cases = [
        String::from("/tmp/my project/dir"),
        String::from("/tmp/it's a dir"),
        String::from("/tmp/project \"quoted\""),
        format!("/tmp/$(touch {})", marker.display()),
        format!("/tmp/`touch {}`", marker.display()),
        format!("/tmp/a; touch {} | cat & echo done", marker.display()),
        String::from("/tmp/back\\slash and ~tilde $HOME *glob"),
    ];
    for raw in &printable_cases {
        let rendered = shell_word(Path::new(raw))
            .unwrap_or_else(|| panic!("expected portable shell word for {raw:?}"));
        assert!(
            !rendered.chars().any(char::is_control),
            "control char leaked into shell word for {raw:?}: {rendered:?}"
        );
        assert!(
            !rendered.contains("$'"),
            "non-POSIX ANSI-C quoting used for {raw:?}: {rendered:?}"
        );
        #[cfg(unix)]
        for shell in posix_shells() {
            let script = format!("printf '%s' {rendered}");
            let output = std::process::Command::new(shell)
                .args(["-c", &script])
                .env("HOME", host.dir.path())
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{shell} failed for {raw:?} -> {rendered:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(
                String::from_utf8(output.stdout).unwrap(),
                *raw,
                "{shell} did not round-trip literally: {rendered:?}"
            );
        }
    }

    let unprintable_cases = [
        String::from("/tmp/line1\nline2"),
        String::from("/tmp/line1\r\tline2"),
        String::from("/tmp/esc\x1b[31mred\x1b7"),
        format!("/tmp/line1\n'$(touch {})'\r`echo hi`", marker.display()),
        String::from("'\n'"),
        // Not controls, but the output sink writes them as escapes.
        String::from("/tmp/right\u{200f}left"),
        String::from("/tmp/line\u{2028}separator"),
        String::from("/tmp/\u{61c}\u{202e}\u{2066}"),
    ];
    for raw in &unprintable_cases {
        assert_eq!(
            shell_word(Path::new(raw)),
            None,
            "an unprintable path must not render as a shell word: {raw:?}"
        );
    }

    #[cfg(unix)]
    {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let non_utf8 = Path::new(OsStr::from_bytes(b"/tmp/non-utf8-\xff-dir"));
        assert_eq!(shell_word(non_utf8), None);
    }

    assert!(!marker.exists(), "shell punctuation triggered a command");
}

#[test]
fn converge_failures_quote_executable_and_target_paths_literally() {
    let host = Host::new();
    let marker = host.path("marker");
    let exe_rel = "bin dir's \"v1\"/scribe";
    let exe = host.installed(exe_rel);
    let running = env!("CARGO_PKG_VERSION");

    let target_names = [
        String::from("my project"),
        String::from("it's a project"),
        String::from("project \"quoted\""),
        format!("dir $(touch {}); echo extra | cat &", marker.display()),
        format!("dir `touch {}`", marker.display()),
    ];

    for (index, name) in target_names.iter().enumerate() {
        let project_dir = host.path(&format!("cases/{index}/{name}"));
        std::fs::create_dir_all(project_dir.join(".claude")).unwrap();
        std::fs::write(project_dir.join(".claude/scribe-init.json"), b"{}").unwrap();
        let canonical_target = std::fs::canonicalize(&project_dir).unwrap();
        host.record(&canonical_target);

        let replies = [
            Err(String::from("invalid installation receipt")),
            Ok(String::from("not json")),
            Ok(String::from("{}")),
        ];
        for reply in replies {
            let fake = Fake {
                init_reply: Some(reply),
                ..Fake::default()
            };
            let (text, code) = message(
                run(&host, &fake, &exe, Some(running), false, &canonical_target)
                    .err()
                    .unwrap_or_else(|| panic!("expected converge error")),
            );
            assert_eq!(code, "update_failed");
            let expected_cmd = format!(
                "{} --root {} --provider claude-code init --target {}",
                shell_word(&exe.invoked).unwrap(),
                shell_word(&host.path("root")).unwrap(),
                shell_word(&canonical_target).unwrap()
            );
            assert_eq!(
                first_code_span(&text),
                expected_cmd,
                "rendered command did not match quoted form: {text}"
            );
            assert!(
                !first_code_span(&text).chars().any(char::is_control),
                "control character appeared inside rendered command: {text}"
            );
            assert!(
                !text.contains("$'"),
                "non-POSIX quoting appeared in rendered guidance: {text}"
            );
            assert!(
                !text.contains(&format!("--target {} ", canonical_target.display()))
                    && !text.contains(&format!("--target {}`", canonical_target.display())),
                "unquoted target appeared in rendered guidance: {text}"
            );
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            let fake = Fake {
                init_reply: Some(Err(String::from("invalid installation receipt"))),
                ..Fake::default()
            };
            let (text, _) = message(
                run(&host, &fake, &exe, Some(running), false, &canonical_target)
                    .err()
                    .unwrap_or_else(|| panic!("expected converge error")),
            );
            let rerun = first_code_span(&text);
            let argv_log = host.path(&format!("argv-{index}.bin"));
            std::fs::write(
                &exe.invoked,
                format!(
                    "#!/bin/sh\nfor arg in \"$@\"; do printf '%s\\0' \"$arg\"; done > '{}'\n",
                    argv_log.display()
                ),
            )
            .unwrap();
            std::fs::set_permissions(&exe.invoked, std::fs::Permissions::from_mode(0o755)).unwrap();
            for shell in posix_shells() {
                let _ = std::fs::remove_file(&argv_log);
                let output = std::process::Command::new(shell)
                    .args(["-c", rerun])
                    .env("HOME", host.dir.path())
                    .output()
                    .unwrap();
                assert!(
                    output.status.success(),
                    "{shell} rerun failed for {name:?}: {rerun}\n{}",
                    String::from_utf8_lossy(&output.stderr)
                );
                let recorded = std::fs::read(&argv_log).unwrap();
                let args: Vec<&str> = recorded
                    .split(|byte| *byte == 0)
                    .filter(|slice| !slice.is_empty())
                    .map(|slice| std::str::from_utf8(slice).unwrap())
                    .collect();
                assert_eq!(
                    args,
                    vec![
                        "--root",
                        host.path("root").to_str().unwrap(),
                        "--provider",
                        "claude-code",
                        "init",
                        "--target",
                        canonical_target.to_str().unwrap(),
                    ],
                    "{shell} rerun command did not preserve literal argv for {name:?}: {rerun}"
                );
            }
        }
    }
    assert!(
        !marker.exists(),
        "rerun commands executed shell punctuation"
    );
}

#[test]
fn converge_failures_omit_path_commands_for_control_character_paths() {
    let host = Host::new();
    let exe = host.installed("bin/scribe");
    let running = env!("CARGO_PKG_VERSION");
    let project_dir = host.path("control/line1\nline2");
    std::fs::create_dir_all(project_dir.join(".claude")).unwrap();
    std::fs::write(project_dir.join(".claude/scribe-init.json"), b"{}").unwrap();
    let canonical_target = std::fs::canonicalize(&project_dir).unwrap();
    host.record(&canonical_target);

    for reply in [
        Err(String::from("invalid installation receipt")),
        Ok(String::from("not json")),
        Ok(String::from("{}")),
    ] {
        let fake = Fake {
            init_reply: Some(reply),
            ..Fake::default()
        };
        let (text, code) = message(
            run(&host, &fake, &exe, Some(running), false, &canonical_target)
                .err()
                .unwrap_or_else(|| panic!("expected converge error")),
        );
        assert_eq!(code, "update_failed");
        assert!(
            !text.contains("$'"),
            "non-POSIX ANSI-C quoting appeared for control-char path: {text}"
        );
        assert!(
            !text.contains("line1\nline2") && !text.contains("line1\\nline2"),
            "control-character path was embedded in guidance: {text}"
        );
        assert!(
            text.contains("claude-code init for the target project"),
            "expected safe non-path guidance: {text}"
        );
    }

    let fake = Fake {
        init_reply: Some(Err(String::from("invalid installation receipt"))),
        ..Fake::default()
    };
    let (text, _) = message(
        run(&host, &fake, &exe, Some(running), false, &canonical_target)
            .err()
            .unwrap(),
    );
    assert!(
        text.contains(&format!(
            "`scribe --root {} --provider claude-code init --target .`",
            shell_word(&host.path("root")).unwrap()
        )),
        "expected directory-relative fallback command: {text}"
    );
}

#[test]
fn unowned_manual_guidance_quotes_executable_dir_and_target_paths() {
    let host = Host::new();
    let bin_path = host.write("dir's `tick` $(echo x)/scribe", b"custom build");
    let exe = Host::executable(bin_path);
    let target_dir = host.path("proj's `tick` ; | $(echo y)");
    std::fs::create_dir_all(target_dir.join(".claude")).unwrap();
    std::fs::write(target_dir.join(".claude/scribe-init.json"), b"{}").unwrap();
    let canonical_target = std::fs::canonicalize(&target_dir).unwrap();
    let canonical_bin_dir = exe.resolved.parent().unwrap();

    let (text, code) = message(
        run(
            &host,
            &Fake::default(),
            &exe,
            Some(NEWEST),
            false,
            &canonical_target,
        )
        .err()
        .unwrap_or_else(|| panic!("expected binary_unowned")),
    );

    assert_eq!(code, "binary_unowned");
    let expected_install = format!(
        "`` SCRIBE_INSTALL_DIR={} sh install.sh v{NEWEST} ``",
        shell_word(canonical_bin_dir).unwrap()
    );
    let expected_rerun = format!(
        "`` scribe --root {} update --version {NEWEST} --target {} ``",
        shell_word(&host.path("root")).unwrap(),
        shell_word(&canonical_target).unwrap()
    );
    assert!(
        text.contains(&expected_install),
        "install command was not safely quoted and fenced: {text}"
    );
    assert!(
        text.contains(&expected_rerun),
        "rerun command was not safely quoted and fenced: {text}"
    );
    assert!(!text.contains("$'"), "non-POSIX quoting leaked: {text}");
}

#[test]
fn unowned_manual_guidance_falls_back_for_control_character_paths() {
    let host = Host::new();
    let bin_path = host.write("dir\nbin/scribe", b"custom build");
    let exe = Host::executable(bin_path);
    let target_dir = host.path("proj\nend");
    std::fs::create_dir_all(target_dir.join(".claude")).unwrap();
    std::fs::write(target_dir.join(".claude/scribe-init.json"), b"{}").unwrap();
    let canonical_target = std::fs::canonicalize(&target_dir).unwrap();

    let (text, code) = message(
        run(
            &host,
            &Fake::default(),
            &exe,
            Some(NEWEST),
            false,
            &canonical_target,
        )
        .err()
        .unwrap_or_else(|| panic!("expected binary_unowned")),
    );

    assert_eq!(code, "binary_unowned");
    assert!(
        text.contains(&format!(
            "`SCRIBE_INSTALL_DIR=<dir> sh install.sh v{NEWEST}`"
        )),
        "expected placeholder install dir for control-char bin path: {text}"
    );
    assert!(
        text.contains(&format!(
            "change to the project directory and run `scribe --root {} update --version {NEWEST} --target .`",
            shell_word(&host.path("root")).unwrap()
        )),
        "expected directory-relative fallback rerun for control-char target: {text}"
    );
    assert!(!text.contains("$'"), "non-POSIX quoting leaked: {text}");
}

#[test]
fn npm_missing_binary_guidance_falls_back_for_control_character_target() {
    let host = Host::new();
    let package = NPM_PACKAGE_DIR;
    host.write(
        &format!("{package}/package.json"),
        br#"{"name":"@orbit-tools/scribe","version":"0.3.0"}"#,
    );
    let exe = Host::executable(host.write(&format!("{package}/binaries/scribe"), b"old binary"));
    let project = host.path("ctrl\nproject");
    std::fs::create_dir_all(project.join(".claude")).unwrap();
    std::fs::write(project.join(".claude/scribe-init.json"), b"{}").unwrap();
    let fake = Fake {
        npm_blocks_scripts: Some(host.path(package)),
        ..Fake::default().publish(b"binary", None)
    };

    let (text, code) = message(
        run(&host, &fake, &exe, Some(NEWEST), false, &project)
            .err()
            .unwrap_or_else(|| panic!("expected npm_binary_missing")),
    );

    assert_eq!(code, "npm_binary_missing");
    let root = shell_word(&host.path("root")).unwrap();
    assert!(
        text.contains(&format!(
            "`env -u SCRIBE_BINARY -u SCRIBE_SKIP_DOWNLOAD node <package-dir>/bin/scribe.js --root {root} update --version {NEWEST} --target .`"
        )),
        "expected safe directory-relative shim guidance with selected root: {text}"
    );
    assert!(
        text.contains(&format!(
            "`<scribe-binary> --root {root} update --version {NEWEST} --target .`"
        )),
        "expected safe directory-relative follow-up guidance with selected root: {text}"
    );
    assert!(!text.contains("$'"), "non-POSIX quoting leaked: {text}");
}

#[test]
fn npm_missing_binary_guidance_refers_to_unquotable_root_by_reference() {
    let host = Host::new();
    let package = NPM_PACKAGE_DIR;
    host.write(
        &format!("{package}/package.json"),
        br#"{"name":"@orbit-tools/scribe","version":"0.3.0"}"#,
    );
    let exe = Host::executable(host.write(&format!("{package}/binaries/scribe"), b"old binary"));
    let project = host.project();
    let fake = Fake {
        npm_blocks_scripts: Some(host.path(package)),
        ..Fake::default().publish(b"binary", None)
    };
    let awkward_root = host.path("ctrl\nroot");
    let ctx = Context::at(awkward_root, None);
    let version = NEWEST.parse::<Version>().unwrap();

    let (text, code) = message(
        update(
            &ctx,
            &fake,
            &exe,
            Request {
                version: Some(version),
                check: false,
                target: Some(&project),
            },
            || Ok(Some(TEST_SIGNING_PUB.to_owned())),
            |_| Ok(()),
        )
        .err()
        .unwrap_or_else(|| panic!("expected npm_binary_missing")),
    );

    assert_eq!(code, "npm_binary_missing");
    assert!(
        text.contains(&format!(
            "`env -u SCRIBE_BINARY -u SCRIBE_SKIP_DOWNLOAD node <package-dir>/bin/scribe.js update --version {NEWEST} --target .` with --root naming the data directory this update read"
        )),
        "expected shim guidance referring to root by reference: {text}"
    );
    assert!(
        text.contains(&format!(
            "`<scribe-binary> update --version {NEWEST} --target .` with --root naming the data directory this update read"
        )),
        "expected follow-up guidance referring to root by reference: {text}"
    );
    assert!(
        !text.contains("ctrl\nroot") && !text.contains("$'"),
        "unquotable root or ANSI-C quoting leaked: {text}"
    );
}

#[test]
fn npm_requires_verified_archive_before_install_or_convergence() {
    let host = Host::new();
    let exe = host.npm();
    let project = host.project();
    for bad_signature in [true, false] {
        let mut fake = Fake {
            sign_bad: bad_signature,
            ..Fake::default()
        }
        .publish(b"binary", None);
        if !bad_signature {
            fake.files
                .insert(format!("scribe-npm-{NEWEST}.tgz"), b"changed".to_vec());
        }
        assert!(run(&host, &fake, &exe, Some(NEWEST), false, &project).is_err());
        assert!(fake.calls().iter().all(|call| call.starts_with("fetch ")));
    }

    // Keep the requested archive and digest correct. Only the signed tag differs.
    let mut fake = Fake::default().publish(b"binary", None);
    let manifest = format!(
        "{}  scribe-npm-{NEWEST}.tgz\n# scribe-release v9.9.8\n",
        crate::text::bytes_sha256(b"package")
    );
    fake.files.insert(
        String::from("scribe-checksums.txt.sig"),
        sign_checksums(manifest.as_bytes()),
    );
    fake.files
        .insert(String::from("scribe-checksums.txt"), manifest.into_bytes());
    let (text, code) = message(
        run(&host, &fake, &exe, Some(NEWEST), false, &project)
            .err()
            .unwrap_or_else(|| panic!("accepted another release's signed list")),
    );
    assert_eq!(code, "update_failed");
    assert!(text.contains("signed release tag mismatch"), "{text}");
    let calls = fake.calls();
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert!(calls[0].ends_with("/scribe-checksums.txt"));
    assert!(calls[1].ends_with("/scribe-checksums.txt.sig"));
}
