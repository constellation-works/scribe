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

use support::{BIN, Fixture, job_files, make_private, private_dir_all, text};

/// The release the fake GitHub serves as the newest.
const NEWEST: &str = "9.9.9";

/// A release older than the running scribe, which the fake GitHub can serve
/// as the newest.
const OLDER: &str = "0.1.0";

/// A throwaway 2048-bit RSA keypair for release-signing integration tests only.
/// Signs nothing real: `publish` signs the fake checksum list with the private
/// half and `run` tells the test binary to trust the public half via the
/// acknowledged override.
const TEST_SIGNING_PUB: &str = "-----BEGIN PUBLIC KEY-----
MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAo+RE7esE+MXoqxkFRYDx
39sNlXGjklqe3K7XoTTliOlidXsQqq5I5qKEAEGmX1yKgCJ1Xc05x7AQUji+hTYz
/ZOxj15OuD5+0PjKmbgcQ+K7UbScBAHLqL0DD/D2gMqjBNfeMy0U7yPqfc8pIX3v
mNCFYJyNK1agPVaxct+K/hBfGGs2m1QV9T1QzSWZvEO3ZdQJ8jIoS0WrwYbD59OI
Wz3jRjxb6HuTTuDE5f0dcn2iGM17N/NWjmrZsAROdzdZz4CwyUKnzbKqH5viFm7N
JezbIkJUPrzhBIx5p7r7d5t/gOUiLSgEeai3En4bpqTzq1+DbwyxjcIQ5Mu+qrmj
LQIDAQAB
-----END PUBLIC KEY-----
";

/// Private half of [`TEST_SIGNING_PUB`]. Test-only; never a release key.
const TEST_SIGNING_KEY: &str = "-----BEGIN PRIVATE KEY-----
MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQCj5ETt6wT4xeir
GQVFgPHf2w2VcaOSWp7crtehNOWI6WJ1exCqrkjmooQAQaZfXIqAInVdzTnHsBBS
OL6FNjP9k7GPXk64Pn7Q+MqZuBxD4rtRtJwEAcuovQMP8PaAyqME194zLRTvI+p9
zykhfe+Y0IVgnI0rVqA9VrFy34r+EF8YazabVBX1PVDNJZm8Q7dl1AnyMihLRavB
hsPn04hbPeNGPFvoe5NO4MTl/R1yfaIYzXs381aOatmwBE53N1nPgLDJQqfNsqof
m+IWbs0l7NsiQlQ+vOEEjHmnuvt3m3+A5SItKAR5qLcSfhumpPOrX4NvDLGNwhDk
y76quaMtAgMBAAECggEAF72p5IMOcdENbreNpW9T2lcbhSH0jW9WIuaq8r28YFRa
gGUm2WqswcgZ8gWQibDYmU4kjUV80Lnm61ov8xESf/Gkn32MTrEy4qefhZv/cDAI
bYIJtaTi8RsMNgN0WdzAt6Njmys1JJ0hyz62mRTqn8rY/1E+O+BtDuWfh+Hs+vd9
ccwGKbpASM/9jyK9/y1GGTcKmsj2SbaoXIoY3WTQopeI1Ff7Idg16q0swbr0c1xF
yn8cWtpfTKH1MhwmX3OGd4Vzu3RGQBu5C9I++H6M1j8s7SbS9MPbtWnm9DIrvGbQ
iG8rHJlTv7VJih2+H3nltfqFm0G+s4GUH4ZshpQpiwKBgQDk0TEEbcQA7exPKVYY
fuzMuuT7txl87SiQEwZy8+tWqgNFfsW75+HPUtv/R9wt31dN2QT+aN4833KGae78
dWngs5AM4DijnT0wLjc02KpEtPcy4+LwpOulN7bTgBWhzX312OiLMOj4ufKGUQNv
q6QZUtrXEy58gobnWdKNC4yPOwKBgQC3XI7iHBPq7ueq+1jTH52q5NNd1q/1i73I
LTpsZAaqKiOd2ZADlA3RxFvVOFBBh2ZsOl2czgnB0LKD8fsmhZ1CqfUp5+7v6gZf
fQA8Ep8wmwakGHcknqmmAtuLbdkZeG3zmSL1/gAt34fGjbJ8DmsNgNbgU/UhGItv
n82hEknAtwKBgQC5bspxk17vfeEu+gnayimvdJqTX3xZYHyp3bExQXlr/1WtYSJv
uGioMrc095B44HGJFiHU5zmLTW4rfff+Qkzum7ZWqPNdrNTkkd+NhTTff2SBqmrE
qHKLr04LstZVDQpSTVmPS7DRuSfRMCA/xHK1Tw8ok1Pt9X3MSV+3jC959wKBgBPm
ptdhpsPD5D8Jgq1/a/RlW49+wqBK53E3f3TOMm77ndv/BgNtaUaQIkt1Djjegj5S
42AmeKahiQ6LD/AxZk0a9zHyK1u8sa5hecoLV13GJaVfxmaiFdWfz8ZFSN/b00sy
HrpGNCzGaw0gyfNu+S2BA1Fbq2pJKLEXzhCiVIDnAoGAeQNW9+RItuqOVrTle8iT
WvR1DZoLkGnzDMn8x/dblpfpMdHRUTpQk/EJ3etgNJWmiRiwx3PwOBtQHFwpYGTK
KnxzG5WRztYfX0kbvbw6+CaGXCDWpzv46JQTY+xYZdC9MWd3D7GMuTbHaJPGSbuP
XL8QkDg4zwr0WBqXj98rqAc=
-----END PRIVATE KEY-----
";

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
    private_dir_all(&assets);
    std::fs::write(fx.elsewhere("signing-public.pem"), TEST_SIGNING_PUB).unwrap();
    std::fs::write(fx.elsewhere("signing-private.pem"), TEST_SIGNING_KEY).unwrap();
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
/// signed `scribe-checksums.txt` + `scribe-checksums.txt.sig` holding `digest`
/// (or its real SHA-256).
fn publish(fx: &Fixture, binary: &[u8], digest: Option<&str>) {
    publish_release(fx, NEWEST, binary, digest);
}

/// Make `version` the release the fake GitHub serves as the newest.
fn serve_latest(fx: &Fixture, version: &str) {
    std::fs::write(
        fx.elsewhere("assets/latest.json"),
        format!(r#"{{"tag_name":"v{version}"}}"#),
    )
    .unwrap();
}

/// Publish `binary` as release `version`'s asset, as [`publish`] does.
fn publish_release(fx: &Fixture, version: &str, binary: &[u8], digest: Option<&str>) {
    let assets = fx.elsewhere("assets");
    let asset = format!("scribe-{}", target());
    std::fs::write(assets.join(&asset), binary).unwrap();
    let digest = digest.map_or_else(|| sha256(binary), str::to_owned);
    std::fs::write(
        assets.join(format!("{asset}.sha256")),
        format!("{digest}\n"),
    )
    .unwrap();
    let manifest_path = assets.join("scribe-checksums.txt");
    let sig_path = assets.join("scribe-checksums.txt.sig");
    let archive = format!("scribe-npm-{version}.tgz");
    std::fs::write(assets.join(&archive), b"verified package").unwrap();
    std::fs::write(
        &manifest_path,
        format!(
            "{digest}  {asset}\n{}  {archive}\n",
            sha256(b"verified package")
        ),
    )
    .unwrap();
    let mut signed = std::fs::read(&manifest_path).unwrap();
    signed.extend_from_slice(format!("# scribe-release v{version}\n").as_bytes());
    std::fs::write(&manifest_path, signed).unwrap();
    let status = Command::new("openssl")
        .args(["dgst", "-sha256", "-sign"])
        .arg(fx.elsewhere("signing-private.pem"))
        .arg("-out")
        .arg(&sig_path)
        .arg(&manifest_path)
        .status()
        .expect("openssl is required to sign the fixture checksum list");
    assert!(status.success(), "openssl failed to sign checksum list");
}

/// A copy of the built binary at `path`, so an update replaces the copy;
/// with `receipt`, the install receipt `install.sh` writes beside it.
fn install_copy(path: &Path, receipt: bool) -> PathBuf {
    support::copy_executable(Path::new(BIN), path, 0o755);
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

/// Run the built binary's `scribe init` for Claude Code in `project`, as the
/// user does, so the scribe root records the project.
fn init(fx: &Fixture, project: &Path) -> Value {
    let path = fx.fake_program("claude", "#!/bin/sh\nexit 0\n");
    let out = fx
        .cmd(&[
            "--provider",
            "claude-code",
            "--json",
            "init",
            "--target",
            project.to_str().unwrap(),
        ])
        .env("PATH", &path)
        .output()
        .unwrap();
    json(&out)
}

/// A project `scribe init` set up for Claude Code.
fn project(fx: &Fixture) -> PathBuf {
    let project = fx.elsewhere("project");
    fx.create_private_dir_all(&project);
    init(fx, &project);
    project
}

/// Write the `init` receipt of `project`, owner-only: `init` refuses a receipt
/// that another user or group can write, so the umask must not decide it.
fn write_receipt(project: &Path) {
    let receipt = project.join(".claude/scribe-init.json");
    std::fs::write(&receipt, "{}").unwrap();
    make_private(&receipt);
}

/// Every file under `dir`, with its bytes, sorted.
fn tree(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.push((path.clone(), std::fs::read(&path).unwrap()));
            }
        }
    }
    files.sort();
    files
}

#[test]
fn update_converges_only_projects_init_recorded() {
    let fx = Fixture::new();
    let exe = install_copy(&fx.elsewhere("install/scribe"), true);
    let recorded = project(&fx);
    let receipt = std::fs::read(recorded.join(".claude/scribe-init.json")).unwrap();
    // A directory holding a receipt that no `scribe init` here wrote.
    let unrecorded = fx.elsewhere("unrecorded");
    fx.create_private_dir_all(&unrecorded.join(".claude"));
    std::fs::write(unrecorded.join(".claude/scribe-init.json"), &receipt).unwrap();
    make_private(&unrecorded.join(".claude/scribe-init.json"));
    let before = tree(&unrecorded);
    let path = fx.program_path();
    let running = env!("CARGO_PKG_VERSION");

    let converged = json(&run(
        &fx,
        &exe,
        &[
            "--json",
            "update",
            "--version",
            running,
            "--target",
            recorded.to_str().unwrap(),
        ],
        &path,
    ));
    assert_eq!(converged["projects"][0]["provider"], "claude-code");
    assert_eq!(converged["projects"][0]["status"], "updated");
    assert_eq!(converged["unrecorded"], serde_json::json!([]));
    let settings = std::fs::read_to_string(recorded.join(".claude/settings.json")).unwrap();
    assert!(
        settings.contains(exe.to_str().unwrap()),
        "the recorded project converged through the updating binary: {settings}"
    );

    let canonical = std::fs::canonicalize(&unrecorded).unwrap();
    for check in [true, false] {
        let mut args = vec!["--json", "update", "--version", running];
        if check {
            args.push("--check");
        }
        let mut command = Command::new(&exe);
        command
            .args(&args)
            .current_dir(&unrecorded)
            .env_clear()
            .env("HOME", fx.home())
            .env("SCRIBE_ROOT", fx.root())
            .env("PATH", &path);
        let report = json(&command.output().unwrap());
        assert_eq!(report["projects"], serde_json::json!([]), "{report}");
        assert_eq!(report["unrecorded"][0]["provider"], "claude-code");
        assert_eq!(
            report["unrecorded"][0]["target"],
            canonical.to_str().unwrap()
        );
        assert_eq!(report["changed"], false);
        let next = report["next"].to_string();
        assert!(
            next.contains(&format!(
                "scribe --root {} --provider claude-code init --target {}",
                fx.root().display(),
                canonical.display()
            )),
            "the report names the init that records the project: {next}"
        );
        assert_eq!(
            tree(&unrecorded),
            before,
            "nothing was written into a project the root has no record of"
        );
    }
}

#[test]
fn init_records_a_project_set_up_before_the_record_so_update_converges_it() {
    let fx = Fixture::new();
    let exe = install_copy(&fx.elsewhere("install/scribe"), true);
    let project = project(&fx);
    // A project initialized by a scribe that kept no record has its receipt
    // and files, and no row.
    support::sql(&fx.root(), "DELETE FROM init_targets");
    let path = fx.program_path();
    let running = env!("CARGO_PKG_VERSION");
    let update = |fx: &Fixture| {
        json(&run(
            fx,
            &exe,
            &[
                "--json",
                "update",
                "--version",
                running,
                "--target",
                project.to_str().unwrap(),
            ],
            &path,
        ))
    };

    let before = tree(&project);
    let reported = update(&fx);
    assert_eq!(reported["projects"], serde_json::json!([]));
    assert_eq!(reported["unrecorded"][0]["provider"], "claude-code");
    assert_eq!(
        tree(&project),
        before,
        "an unrecorded project is not written"
    );

    let adopted = init(&fx, &project);
    assert_eq!(adopted["recorded"], true, "{adopted}");
    assert_eq!(adopted["changed"], false, "{adopted}");
    assert_eq!(init(&fx, &project)["recorded"], false);

    let converged = update(&fx);
    assert_eq!(converged["projects"][0]["status"], "updated");
    assert_eq!(converged["unrecorded"], serde_json::json!([]));

    // The update left hooks naming its own binary. Adopting through the
    // binary at another path records the project and also rewrites those
    // hooks, as any init does.
    support::sql(&fx.root(), "DELETE FROM init_targets");
    let moved = init(&fx, &project);
    assert_eq!(moved["recorded"], true, "{moved}");
    assert_eq!(moved["changed"], true, "{moved}");
}

#[test]
fn unrecorded_advice_records_the_project_in_the_selected_root() {
    let fx = Fixture::new();
    let exe = install_copy(&fx.elsewhere("install/scribe"), true);
    let path = fx.fake_program("claude", "#!/bin/sh\nexit 0\n");
    let running = env!("CARGO_PKG_VERSION");
    let project = fx.elsewhere("project");
    fx.create_private_dir_all(&project);
    let canonical = std::fs::canonicalize(&project).unwrap();
    // The project is set up, and recorded, in the default store under HOME.
    let default = fx.home().join(".scribe");
    let scribe = |args: &[&str]| {
        Command::new(&exe)
            .args(args)
            .env_clear()
            .env("HOME", fx.home())
            .env("PATH", &path)
            .output()
            .unwrap()
    };
    let set_up = json(&scribe(&[
        "--provider",
        "claude-code",
        "--json",
        "init",
        "--target",
        canonical.to_str().unwrap(),
    ]));
    assert_eq!(set_up["recorded"], true, "{set_up}");

    // `--root` selects a separate store with no record of the project.
    let selected = fx.elsewhere("selected-root");
    let selected_arg = selected.to_str().unwrap();
    let check = |root: &str| {
        json(&scribe(&[
            "--json",
            "--root",
            root,
            "update",
            "--check",
            "--version",
            running,
            "--target",
            canonical.to_str().unwrap(),
        ]))
    };
    let report = check(selected_arg);
    assert_eq!(
        report["unrecorded"][0]["provider"], "claude-code",
        "{report}"
    );
    let next: Vec<&str> = report["next"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let advice = next
        .iter()
        .find(|step| step.contains("no record of"))
        .unwrap_or_else(|| panic!("no adoption advice: {next:?}"));
    let command = first_code_span(advice);
    assert_eq!(
        command,
        format!(
            "scribe --root {selected_arg} --provider claude-code init --target {}",
            canonical.display()
        ),
        "the advice keeps the store update read: {advice}"
    );

    let before = support::snapshot(&default);
    let words: Vec<&str> = command.split(' ').collect();
    assert_eq!(words[0], "scribe");
    let mut args = vec!["--json"];
    args.extend(&words[1..]);
    let adopted = json(&scribe(&args));
    assert_eq!(adopted["recorded"], true, "{adopted}");

    let after = check(selected_arg);
    assert_eq!(after["unrecorded"], serde_json::json!([]), "{after}");
    assert_eq!(after["projects"][0]["provider"], "claude-code", "{after}");
    assert_eq!(
        support::snapshot(&default),
        before,
        "following the advice leaves the default store as it was"
    );

    // A root that cannot be quoted portably is referred to, never printed
    // or dropped from the command.
    let awkward = fx.elsewhere("selected\nroot");
    let report = check(awkward.to_str().unwrap());
    let advice = report["next"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .find(|step| step.contains("no record of"))
        .unwrap_or_else(|| panic!("no adoption advice: {report}"))
        .to_owned();
    assert_eq!(
        first_code_span(&advice),
        "scribe --provider claude-code init --target .",
        "{advice}"
    );
    assert!(
        advice.contains("with --root naming the data directory this update read")
            && !advice.contains(awkward.to_str().unwrap()),
        "{advice}"
    );
}

/// Run `exe` with `args` in the fixture's hermetic environment, plus a
/// credential and a scribe override that no child may see.
fn run(fx: &Fixture, exe: &Path, args: &[&str], path: &OsString) -> Output {
    let mut command = Command::new(exe);
    command.args(args);
    update_env(&mut command, fx, path);
    command.output().unwrap()
}

/// [`run`] in a process whose umask is 077, whatever the runner's is.
fn run_under_a_restrictive_umask(
    fx: &Fixture,
    exe: &Path,
    args: &[&str],
    path: &OsString,
) -> Output {
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", r#"umask 077 && exec "$0" "$@""#])
        .arg(exe)
        .args(args);
    update_env(&mut command, fx, path);
    command.output().unwrap()
}

fn update_env(command: &mut Command, fx: &Fixture, path: &OsString) {
    command
        .env_clear()
        .env("HOME", fx.home())
        .env("SCRIBE_ROOT", fx.root())
        .env("PATH", path)
        .env(support::SERVICE_MANAGER, fx.service_manager())
        .env("ANTHROPIC_API_KEY", "sk-must-not-reach-a-child");
    let signing_pub = fx.elsewhere("signing-public.pem");
    if signing_pub.exists() {
        command
            .env("SCRIBE_RELEASE_PUBLIC_KEY_FILE", &signing_pub)
            .env(
                "SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE",
                "1",
            );
    }
}

fn run_with_bad_override(fx: &Fixture, exe: &Path, args: &[&str], path: &OsString) -> Output {
    Command::new(exe)
        .args(args)
        .env_clear()
        .env("HOME", fx.home())
        .env("SCRIBE_ROOT", fx.root())
        .env("PATH", path)
        .env(
            "SCRIBE_RELEASE_PUBLIC_KEY_FILE",
            fx.elsewhere("missing-key"),
        )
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

    let report = json(&run_under_a_restrictive_umask(
        &fx,
        &exe,
        &["--json", "update", "--target", project.to_str().unwrap()],
        &path,
    ));

    assert_eq!(report["release"], NEWEST);
    assert_eq!(report["channel"], "installer");
    assert_eq!(report["binary"], "replaced");
    let next = report["next"].as_array().unwrap();
    let remedy = next
        .iter()
        .filter_map(Value::as_str)
        .find(|step| step.contains("orbit plugin upgrade scribe"))
        .unwrap();
    for part in [
        "outside every repository",
        "PLUGIN_TMP=\"$(TMPDIR=/tmp mktemp -d)\"",
        "if git -C \"$PLUGIN_TMP\" rev-parse --git-dir >/dev/null 2>&1;",
        "else PLUGIN_SRC=\"$PLUGIN_TMP/.orbit-plugin\";",
        "cp -R <checkout>/plugin/.orbit-plugin \"$PLUGIN_SRC\" &&",
        "orbit plugin upgrade scribe \"$PLUGIN_SRC\" --grant fs; fi",
    ] {
        assert!(remedy.contains(part), "{remedy}");
    }
    assert!(!remedy.contains("orbit plugin upgrade scribe <checkout>"));
    assert_eq!(report["projects"][0]["provider"], "claude-code");
    assert_eq!(report["projects"][0]["status"], "updated");
    assert_eq!(std::fs::read(&exe).unwrap(), release.as_bytes());
    let receipt = exe.with_file_name(".scribe-installed.sha256");
    for (file, expected) in [(&exe, 0o755), (&receipt, 0o644)] {
        let mode = std::fs::metadata(file).unwrap().permissions().mode();
        assert_eq!(
            mode & 0o777,
            expected,
            "{} has the installer's mode under umask 077",
            file.display()
        );
    }
    assert_eq!(
        std::fs::read_to_string(&receipt).unwrap().trim(),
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
        4,
        "one lookup, the checksum list, its signature, the binary:\n{log}"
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
        !env.contains("ANTHROPIC_API_KEY")
            && !env.contains("SCRIBE_ROOT")
            && !env.contains("SCRIBE_RELEASE_PUBLIC_KEY_FILE"),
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

/// The process that replaced the binary is the old one: its own path then
/// names a deleted file. It writes no job; the new binary does, as
/// `summary refresh` (worker design §2). The release is a substitute script
/// (STD-03 R19), so the test itself then puts the built binary where the
/// installer renamed the release to and runs it with exactly the arguments
/// and environment the substitute got: once over the job the update left,
/// which an older release wrote, and once over each job it must leave alone.
#[test]
fn update_without_a_project_leaves_the_timer_to_the_new_binary() {
    let fx = Fixture::new();
    let path = fake_github(&fx);
    let exe = install_copy(&fx.elsewhere("install/scribe"), true);
    let empty = fx.elsewhere("empty");
    private_dir_all(&empty);
    let on = run(&fx, &exe, &["summary", "on", "--yes"], &path);
    assert!(on.status.success(), "{}", text(&on.stderr));
    let files = job_files(&fx.home());
    let current = std::fs::read_to_string(&files[0]).unwrap();
    assert!(current.contains(exe.to_str().unwrap()), "{current}");
    let older = if cfg!(target_os = "macos") {
        current.replace(
            "<string>summary</string>\n        <string>run</string>",
            "<string>work</string>",
        )
    } else {
        current.replace(" summary run\n", " work\n")
    };
    assert_ne!(older, current);
    std::fs::write(&files[0], &older).unwrap();
    let mut asked = fx.asked();
    let (argv, env) = (fx.elsewhere("new.argv"), fx.elsewhere("new.env"));
    let release = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\nenv > '{}'\necho '{{\"changed\":false}}'\n",
        argv.display(),
        env.display()
    );
    publish(&fx, release.as_bytes(), None);

    let report = json(&run(
        &fx,
        &exe,
        &["--json", "update", "--target", empty.to_str().unwrap()],
        &path,
    ));

    assert_eq!(report["binary"], "replaced", "{report}");
    assert_eq!(
        std::fs::read_to_string(&files[0]).unwrap(),
        older,
        "the old process wrote the job"
    );
    assert_eq!(fx.asked(), asked);

    support::copy_executable(Path::new(BIN), &exe, 0o755);
    let argv = std::fs::read_to_string(&argv).unwrap();
    let env = std::fs::read_to_string(&env).unwrap();
    let refresh = || {
        json(
            &Command::new(&exe)
                .args(argv.lines())
                .env_clear()
                .envs(env.lines().filter_map(|line| line.split_once('=')))
                .output()
                .unwrap(),
        )
    };

    // The older release's job: written again, to run the installed path by
    // the installed version's own worker invocation.
    let refreshed = refresh();
    assert_eq!(refreshed["changed"], true, "{refreshed}");
    assert_eq!(refreshed["timer"]["state"], "loaded", "{refreshed}");
    assert_eq!(std::fs::read_to_string(&files[0]).unwrap(), current);
    assert!(fx.asked().len() > asked.len());
    asked = fx.asked();

    // A job that is the same, another store's and none at all are left so.
    let other = fx.elsewhere("other-root");
    private_dir_all(&other);
    let foreign = current.replace(fx.root().to_str().unwrap(), other.to_str().unwrap());
    for job in [Some(current), Some(foreign), None] {
        match &job {
            Some(job) => std::fs::write(&files[0], job).unwrap(),
            None => files
                .iter()
                .for_each(|file| std::fs::remove_file(file).unwrap()),
        }
        let refreshed = refresh();
        assert_eq!(refreshed["changed"], false, "{job:?}: {refreshed}");
        assert_eq!(std::fs::read_to_string(&files[0]).ok(), job);
        assert_eq!(fx.asked(), asked, "{job:?}");
    }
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
fn a_signed_list_for_another_release_is_refused_before_download() {
    let fx = Fixture::new();
    let path = fake_github(&fx);
    let exe = install_copy(&fx.elsewhere("install/scribe"), true);
    let target = project(&fx);
    publish(&fx, b"fixture", None);
    let out = run(
        &fx,
        &exe,
        &[
            "update",
            "--version",
            "9.9.8",
            "--target",
            target.to_str().unwrap(),
        ],
        &path,
    );
    assert!(!out.status.success());
    assert!(text(&out.stderr).contains("signed release tag mismatch"));
    assert_eq!(
        std::fs::read_to_string(fx.elsewhere("curl.log"))
            .unwrap()
            .lines()
            .count(),
        2
    );
    assert_eq!(std::fs::read(&exe).unwrap(), std::fs::read(BIN).unwrap());
}

#[test]
fn a_bad_checksum_signature_replaces_nothing() {
    let fx = Fixture::new();
    let path = fake_github(&fx);
    let exe = install_copy(&fx.elsewhere("install/scribe"), true);
    let project = project(&fx);
    publish(&fx, b"#!/bin/sh\nexit 0\n", None);
    let sig_path = fx.elsewhere("assets/scribe-checksums.txt.sig");
    let mut sig = std::fs::read(&sig_path).unwrap();
    sig[0] ^= 0xff;
    std::fs::write(&sig_path, sig).unwrap();

    let out = run(
        &fx,
        &exe,
        &["update", "--target", project.to_str().unwrap()],
        &path,
    );

    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("signature"),
        "{}",
        text(&out.stderr)
    );
    assert_eq!(std::fs::read(&exe).unwrap(), std::fs::read(BIN).unwrap());
}

#[test]
fn a_release_key_override_without_acknowledgement_is_refused() {
    let fx = Fixture::new();
    let path = fake_github(&fx);
    let exe = install_copy(&fx.elsewhere("install/scribe"), true);
    let project = project(&fx);
    publish(&fx, b"#!/bin/sh\nexit 0\n", None);

    let out = Command::new(&exe)
        .args(["update", "--target", project.to_str().unwrap()])
        .env_clear()
        .env("HOME", fx.home())
        .env("SCRIBE_ROOT", fx.root())
        .env("PATH", &path)
        .env(
            "SCRIBE_RELEASE_PUBLIC_KEY_FILE",
            fx.elsewhere("signing-public.pem"),
        )
        .output()
        .unwrap();

    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE=1"),
        "{}",
        text(&out.stderr)
    );
    assert_eq!(std::fs::read(&exe).unwrap(), std::fs::read(BIN).unwrap());

    let out = Command::new(&exe)
        .args(["update", "--target", project.to_str().unwrap()])
        .env_clear()
        .env("HOME", fx.home())
        .env("SCRIBE_ROOT", fx.root())
        .env("PATH", &path)
        .env(
            "SCRIBE_RELEASE_PUBLIC_KEY_FILE",
            fx.elsewhere("missing-key"),
        )
        .env(
            "SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE",
            "1",
        )
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("could not read SCRIBE_RELEASE_PUBLIC_KEY_FILE"),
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

    // An explicit --root, separate from HOME and SCRIBE_ROOT, is the one
    // the manual rerun names.
    let selected = fx.elsewhere("selected-root");
    let out = run(
        &fx,
        &exe,
        &[
            "--root",
            selected.to_str().unwrap(),
            "update",
            "--target",
            project.to_str().unwrap(),
        ],
        &path,
    );

    assert_eq!(out.status.code(), Some(1));
    let stderr = text(&out.stderr);
    assert!(
        stderr.contains(&format!("sh install.sh v{NEWEST}")),
        "{stderr}"
    );
    assert!(
        stderr.contains(&format!(
            "`scribe --root {} update --version {NEWEST} --target {}`",
            selected.display(),
            std::fs::canonicalize(&project).unwrap().display()
        )),
        "the manual rerun keeps the selected root: {stderr}"
    );
    assert!(
        stderr.contains(&format!("exactly one signed tag matching v{NEWEST}"))
            && !stderr.contains("npm install -g"),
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

    let report = json(&run_with_bad_override(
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
fn an_older_newest_release_is_refused_without_version_and_reported_by_check() {
    // (owner has an install receipt, check)
    for (receipt, check) in [(true, false), (false, false), (true, true), (false, true)] {
        let fx = Fixture::new();
        let path = fake_github(&fx);
        serve_latest(&fx, OLDER);
        let exe = install_copy(&fx.elsewhere("install/scribe"), receipt);
        let project = project(&fx);
        let ran = fx.elsewhere("new-binary.log");
        publish_release(
            &fx,
            OLDER,
            format!("#!/bin/sh\ntouch '{}'\n", ran.display()).as_bytes(),
            None,
        );
        let mut args = vec!["--json", "update", "--target", project.to_str().unwrap()];
        if check {
            args.push("--check");
        }

        let out = run(&fx, &exe, &args, &path);

        let case = format!("receipt={receipt} check={check}");
        // The remedy keeps this project and the selected root, and an
        // unowned binary is installed by hand before that rerun.
        let canonical_project = project.canonicalize().unwrap();
        let rerun = format!(
            "scribe --root {} update --version {OLDER} --target {}",
            fx.root().display(),
            canonical_project.display()
        );
        let remedy_ok = |remedy: &str| {
            remedy.contains(&rerun)
                && remedy.contains(&format!("sh install.sh v{OLDER}")) != receipt
        };
        if check {
            let report = json(&out);
            assert_eq!(report["release"], OLDER, "{case}");
            assert_eq!(report["binary"], "newer", "{case}");
            assert_eq!(report["changed"], false, "{case}");
            assert_eq!(report["projects"][0]["status"], "found", "{case}");
            let next = report["next"][0].as_str().unwrap();
            assert!(remedy_ok(next), "{case}: {next}");
        } else {
            assert_eq!(out.status.code(), Some(1), "{case}: {}", text(&out.stderr));
            let error: Value = serde_json::from_slice(&out.stderr).unwrap();
            assert_eq!(error["code"], "update_downgrade_refused", "{case}");
            let message = error["error"].as_str().unwrap();
            assert!(remedy_ok(message), "{case}: {message}");
        }
        assert_eq!(
            std::fs::read(&exe).unwrap(),
            std::fs::read(BIN).unwrap(),
            "{case}: the running binary is kept"
        );
        assert!(!ran.exists(), "{case}: no release binary ran");
        let log = std::fs::read_to_string(fx.elsewhere("curl.log")).unwrap();
        assert_eq!(
            log.lines().count(),
            1,
            "{case}: only the newest-release lookup is downloaded:\n{log}"
        );
    }
}

#[test]
fn an_explicit_older_version_is_installed_as_asked() {
    let fx = Fixture::new();
    let path = fake_github(&fx);
    let exe = install_copy(&fx.elsewhere("install/scribe"), true);
    let empty = fx.elsewhere("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let release = "#!/bin/sh\necho '{\"changed\":false}'\n";
    publish_release(&fx, OLDER, release.as_bytes(), None);

    let report = json(&run(
        &fx,
        &exe,
        &[
            "--json",
            "update",
            "--version",
            OLDER,
            "--target",
            empty.to_str().unwrap(),
        ],
        &path,
    ));

    assert_eq!(report["release"], OLDER);
    assert_eq!(report["binary"], "replaced");
    assert_eq!(std::fs::read(&exe).unwrap(), release.as_bytes());
}

#[test]
fn an_npm_owned_binary_is_upgraded_through_npm_never_overwritten() {
    let fx = Fixture::new();
    fake_github(&fx);
    publish(&fx, b"binary", None);
    let package = fx.elsewhere("prefix/lib/node_modules/@orbit-tools/scribe");
    let exe = install_copy(&package.join("binaries/scribe"), false);
    std::fs::write(
        package.join("package.json"),
        r#"{"name":"@orbit-tools/scribe","version":"0.3.0"}"#,
    )
    .unwrap();
    let empty = fx.elsewhere("empty");
    private_dir_all(&empty);
    let log = fx.elsewhere("npm.log");
    // npm upgrades this package, as its postinstall would: a new manifest
    // version and a new binary renamed over the old one, never written into
    // the running file (Linux refuses that with ETXTBSY).
    let path = fx.fake_program(
        "npm",
        &format!(
            "#!/bin/sh\ncat \"$5\" > '{log}'\nprintf '%s' '{{\"name\":\"@orbit-tools/scribe\",\"version\":\"{NEWEST}\"}}' > '{pkg}/package.json'\nprintf '#!/bin/sh\\necho {{\"changed\":false}}\\n' > '{pkg}/binaries/scribe.new'\nmv '{pkg}/binaries/scribe.new' '{pkg}/binaries/scribe'\n",
            log = log.display(),
            pkg = package.display()
        ),
    );

    let refused = run_with_bad_override(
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
    assert!(!refused.status.success());
    assert!(
        text(&refused.stderr).contains("SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE=1")
    );
    assert!(!log.exists());
    assert!(!fx.elsewhere("curl.log").exists());
    assert_eq!(std::fs::read(&exe).unwrap(), std::fs::read(BIN).unwrap());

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
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "verified package");
}

#[test]
fn a_current_installer_ignores_an_unused_bad_override() {
    let fx = Fixture::new();
    let exe = install_copy(&fx.elsewhere("install/scribe"), true);
    let empty = fx.elsewhere("empty");
    private_dir_all(&empty);
    let path = empty.clone().into_os_string();
    let report = json(&run_with_bad_override(
        &fx,
        &exe,
        &[
            "--json",
            "update",
            "--version",
            env!("CARGO_PKG_VERSION"),
            "--target",
            empty.to_str().unwrap(),
        ],
        &path,
    ));
    assert_eq!(report["binary"], "current");
    assert_eq!(report["changed"], false);
}

#[test]
fn an_npm_that_skips_the_postinstall_reports_the_download_and_converges_nothing() {
    let fx = Fixture::new();
    fake_github(&fx);
    publish(&fx, b"binary", None);
    let package = fx.elsewhere("prefix/lib/node_modules/@orbit-tools/scribe");
    let exe = install_copy(&package.join("binaries/scribe"), false);
    std::fs::write(
        package.join("package.json"),
        r#"{"name":"@orbit-tools/scribe","version":"0.3.0"}"#,
    )
    .unwrap();
    let empty = fx.elsewhere("empty");
    private_dir_all(&empty);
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
    let canonical_empty = std::fs::canonicalize(&empty).unwrap();
    assert!(
        stderr.contains(&format!(
            "env -u SCRIBE_BINARY -u SCRIBE_SKIP_DOWNLOAD node {}/bin/scribe.js --root {} update --version {NEWEST} --target {}",
            canonical_package.display(),
            fx.root().display(),
            canonical_empty.display()
        )),
        "{stderr}"
    );
    assert!(
        stderr.contains(&format!(
            "`{} --root {} update --version {NEWEST} --target {}`",
            canonical_package.join("binaries/scribe").display(),
            fx.root().display(),
            canonical_empty.display()
        )),
        "{stderr}"
    );
    assert!(!stderr.contains("another prefix"), "{stderr}");
    // The approval is offered only with its condition: npm's `ignore-scripts`
    // overrides `allow-scripts`, so the approval runs nothing while it is set.
    let approval = stderr
        .find(&format!(
            "npm install -g --offline --allow-scripts=\"$PWD/scribe-npm-{NEWEST}.tgz\" ./scribe-npm-{NEWEST}.tgz"
        ))
        .unwrap_or_else(|| panic!("the approval command is missing: {stderr}"));
    let condition = stderr
        .find("npm config get ignore-scripts` prints `false`")
        .unwrap_or_else(|| panic!("the approval has no condition: {stderr}"));
    let shim = stderr
        .find("bin/scribe.js --root")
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
fn an_npm_that_skips_the_postinstall_preserves_an_explicit_root() {
    let fx = Fixture::new();
    fake_github(&fx);
    publish(&fx, b"binary", None);
    let package = fx.elsewhere("prefix/lib/node_modules/@orbit-tools/scribe");
    let exe = install_copy(&package.join("binaries/scribe"), false);
    std::fs::write(
        package.join("package.json"),
        r#"{"name":"@orbit-tools/scribe","version":"0.3.0"}"#,
    )
    .unwrap();
    let project = fx.elsewhere("project");
    fx.create_private_dir_all(&project);
    let canonical_project = std::fs::canonicalize(&project).unwrap();
    let canonical_package = std::fs::canonicalize(&package).unwrap();
    let canonical_exe = canonical_package.join("binaries/scribe");
    // Explicit nondefault --root with no SCRIBE_ROOT in the environment; the
    // project is recorded only in that store, never in HOME/.scribe.
    let selected = fx.elsewhere("selected-root");
    let default_store = fx.home().join(".scribe");
    let claude_path = fx.fake_program("claude", "#!/bin/sh\nexit 0\n");
    let set_up = json(
        &Command::new(BIN)
            .args([
                "--root",
                selected.to_str().unwrap(),
                "--provider",
                "claude-code",
                "--json",
                "init",
                "--target",
                canonical_project.to_str().unwrap(),
            ])
            .env_clear()
            .env("HOME", fx.home())
            .env("PATH", &claude_path)
            .output()
            .unwrap(),
    );
    assert_eq!(set_up["recorded"], true, "{set_up}");
    assert!(
        !default_store.exists(),
        "init recorded the project only in the explicit root"
    );

    let path = fx.fake_program(
        "npm",
        &format!(
            "#!/bin/sh\nprintf '%s' '{{\"name\":\"@orbit-tools/scribe\",\"version\":\"{NEWEST}\"}}' > '{pkg}/package.json'\nrm '{pkg}/binaries/scribe'\n",
            pkg = package.display()
        ),
    );
    let out = Command::new(&exe)
        .args([
            "--root",
            selected.to_str().unwrap(),
            "update",
            "--version",
            NEWEST,
            "--target",
            canonical_project.to_str().unwrap(),
        ])
        .env_clear()
        .env("HOME", fx.home())
        .env("PATH", &path)
        .env(
            "SCRIBE_RELEASE_PUBLIC_KEY_FILE",
            fx.elsewhere("signing-public.pem"),
        )
        .env(
            "SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE",
            "1",
        )
        .output()
        .unwrap();

    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let stderr = text(&out.stderr);
    let expected_shim = format!(
        "env -u SCRIBE_BINARY -u SCRIBE_SKIP_DOWNLOAD node {}/bin/scribe.js --root {} update --version {NEWEST} --target {}",
        canonical_package.display(),
        selected.display(),
        canonical_project.display()
    );
    let expected_follow_up = format!(
        "{} --root {} update --version {NEWEST} --target {}",
        canonical_exe.display(),
        selected.display(),
        canonical_project.display()
    );
    assert!(
        stderr.contains(&format!("`{expected_shim}`")),
        "shim recovery lost the explicit root: {stderr}"
    );
    assert!(
        stderr.contains(&format!("then `{expected_follow_up}`")),
        "approved-postinstall follow-up lost the explicit root: {stderr}"
    );

    // Executing both printed recovery commands with no SCRIBE_ROOT passes
    // --root <selected> literally to the package shim and restored binary.
    let argv_log = fx.elsewhere("recovery-argv.log");
    let node_path = fx.fake_program(
        "node",
        &format!(
            "#!/bin/sh\nfor arg in \"$@\"; do printf '%s\\0' \"$arg\"; done > '{log}'\n",
            log = argv_log.display()
        ),
    );
    let shim_out = Command::new("/bin/sh")
        .args(["-c", &expected_shim])
        .env_clear()
        .env("HOME", fx.home())
        .env("PATH", &node_path)
        .output()
        .unwrap();
    assert!(
        shim_out.status.success(),
        "shim command failed: {}",
        text(&shim_out.stderr)
    );
    let shim_args: Vec<String> = std::fs::read(&argv_log)
        .unwrap()
        .split(|byte| *byte == 0)
        .filter(|slice| !slice.is_empty())
        .map(|slice| String::from_utf8(slice.to_vec()).unwrap())
        .collect();
    assert_eq!(
        shim_args,
        vec![
            format!("{}/bin/scribe.js", canonical_package.display()),
            String::from("--root"),
            selected.display().to_string(),
            String::from("update"),
            String::from("--version"),
            String::from(NEWEST),
            String::from("--target"),
            canonical_project.display().to_string(),
        ]
    );

    let _ = std::fs::remove_file(&argv_log);
    support::write_executable(
        &canonical_exe,
        format!(
            "#!/bin/sh\nfor arg in \"$@\"; do printf '%s\\0' \"$arg\"; done > '{}'\n",
            argv_log.display()
        )
        .as_bytes(),
        0o755,
    );
    let follow_up_out = Command::new("/bin/sh")
        .args(["-c", &expected_follow_up])
        .env_clear()
        .env("HOME", fx.home())
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(
        follow_up_out.status.success(),
        "follow-up command failed: {}",
        text(&follow_up_out.stderr)
    );
    let follow_up_args: Vec<String> = std::fs::read(&argv_log)
        .unwrap()
        .split(|byte| *byte == 0)
        .filter(|slice| !slice.is_empty())
        .map(|slice| String::from_utf8(slice.to_vec()).unwrap())
        .collect();
    assert_eq!(
        follow_up_args,
        vec![
            String::from("--root"),
            selected.display().to_string(),
            String::from("update"),
            String::from("--version"),
            String::from(NEWEST),
            String::from("--target"),
            canonical_project.display().to_string(),
        ]
    );

    // Confirm the project is recorded only in the explicit root: a check
    // against that root sees it recorded, while the default store under HOME
    // lists it as unrecorded.
    let running = env!("CARGO_PKG_VERSION");
    let check_selected = json(
        &Command::new(BIN)
            .args([
                "--json",
                "--root",
                selected.to_str().unwrap(),
                "update",
                "--check",
                "--version",
                running,
                "--target",
                canonical_project.to_str().unwrap(),
            ])
            .env_clear()
            .env("HOME", fx.home())
            .env("PATH", &path)
            .output()
            .unwrap(),
    );
    assert_eq!(check_selected["projects"][0]["provider"], "claude-code");
    assert_eq!(check_selected["unrecorded"], serde_json::json!([]));

    let check_default = json(
        &Command::new(BIN)
            .args([
                "--json",
                "update",
                "--check",
                "--version",
                running,
                "--target",
                canonical_project.to_str().unwrap(),
            ])
            .env_clear()
            .env("HOME", fx.home())
            .env("PATH", &path)
            .output()
            .unwrap(),
    );
    assert_eq!(check_default["projects"], serde_json::json!([]));
    assert_eq!(check_default["unrecorded"][0]["provider"], "claude-code");
}

#[test]
fn without_npm_the_npm_command_is_reported_and_nothing_changes() {
    let fx = Fixture::new();
    fake_github(&fx);
    publish(&fx, b"binary", None);
    let package = fx.elsewhere("prefix/lib/node_modules/@orbit-tools/scribe");
    let exe = install_copy(&package.join("binaries/scribe"), false);
    std::fs::write(
        package.join("package.json"),
        r#"{"name":"@orbit-tools/scribe"}"#,
    )
    .unwrap();
    let empty = fx.elsewhere("empty-bin");
    private_dir_all(&empty);

    for name in ["curl", "env", "cat"] {
        let source = if name == "curl" {
            fx.elsewhere("bin/curl")
        } else {
            std::path::Path::new(if name == "cat" { "/bin" } else { "/usr/bin" }).join(name)
        };
        std::os::unix::fs::symlink(source, empty.join(name)).unwrap();
    }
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
        text(&out.stderr).contains(&format!(
            "npm install -g --offline ./scribe-npm-{NEWEST}.tgz"
        )),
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

#[test]
fn init_convergence_failure_quotes_awkward_executable_and_target_paths() {
    let fx = Fixture::new();
    let marker = fx.elsewhere("side-effect");
    let exe = install_copy(&fx.elsewhere("install's dir/scribe"), true);
    let project_name = format!(
        "it's \"proj\" $(touch {}) `touch {}`; | cat",
        marker.display(),
        marker.display()
    );
    let project = fx.elsewhere(&project_name);
    fx.create_private_dir_all(&project);
    // The project is recorded in an explicit --root, separate from HOME and
    // SCRIBE_ROOT, whose path needs quoting too.
    let selected = fx.elsewhere("data's root");
    let path = fx.fake_program("claude", "#!/bin/sh\nexit 0\n");
    let set_up = fx
        .cmd(&[
            "--root",
            selected.to_str().unwrap(),
            "--provider",
            "claude-code",
            "--json",
            "init",
            "--target",
            project.to_str().unwrap(),
        ])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert_eq!(json(&set_up)["recorded"], true);
    write_receipt(&project);
    let canonical_project = std::fs::canonicalize(&project).unwrap();

    let out = run(
        &fx,
        &exe,
        &[
            "--root",
            selected.to_str().unwrap(),
            "update",
            "--version",
            env!("CARGO_PKG_VERSION"),
            "--target",
            project.to_str().unwrap(),
        ],
        &path,
    );

    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let stderr = text(&out.stderr);
    assert!(stderr.contains("invalid installation receipt"), "{stderr}");
    assert!(
        !stderr.contains(&format!("--target {} ", canonical_project.display()))
            && !stderr.contains(&format!("--target {}`", canonical_project.display())),
        "unquoted target path appeared in stderr: {stderr}"
    );
    assert!(!marker.exists(), "update triggered shell punctuation");

    let rerun = first_code_span(&stderr);
    let argv_log = fx.elsewhere("rerun-argv.bin");
    support::write_executable(
        &exe,
        format!(
            "#!/bin/sh\nfor arg in \"$@\"; do printf '%s\\0' \"$arg\"; done > '{}'\n",
            argv_log.display()
        )
        .as_bytes(),
        0o755,
    );

    for shell in ["/bin/sh", "/bin/dash"]
        .into_iter()
        .filter(|path| Path::new(path).is_file())
    {
        let _ = std::fs::remove_file(&argv_log);
        let shell_out = Command::new(shell)
            .args(["-c", rerun])
            .env("HOME", fx.home())
            .output()
            .unwrap();
        assert!(
            shell_out.status.success(),
            "{shell} rerun command failed: {rerun}\n{}",
            text(&shell_out.stderr)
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
                selected.to_str().unwrap(),
                "--provider",
                "claude-code",
                "init",
                "--target",
                canonical_project.to_str().unwrap(),
            ],
            "{shell} rerun command did not keep the root and target paths literal: {rerun}"
        );
    }
    assert!(
        !marker.exists(),
        "rerun command triggered shell punctuation"
    );
}

#[test]
fn init_convergence_failure_avoids_runnable_command_for_control_character_paths() {
    let fx = Fixture::new();
    let exe = install_copy(&fx.elsewhere("install/scribe"), true);
    let project = fx.elsewhere("line1\nline2");
    fx.create_private_dir_all(&project);
    init(&fx, &project);
    write_receipt(&project);
    let path = fx.fake_program("claude", "#!/bin/sh\nexit 0\n");

    let out = run(
        &fx,
        &exe,
        &[
            "update",
            "--version",
            env!("CARGO_PKG_VERSION"),
            "--target",
            project.to_str().unwrap(),
        ],
        &path,
    );

    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let stderr = text(&out.stderr);
    assert!(stderr.contains("invalid installation receipt"), "{stderr}");
    assert_eq!(
        first_code_span(&stderr),
        format!(
            "scribe --root {} --provider claude-code init --target .",
            fx.root().display()
        ),
        "expected safe directory-relative guidance as the only runnable command: {stderr}"
    );
    assert!(
        !stderr.contains("$'") && !stderr.contains("line1\nline2"),
        "raw control-character path or non-POSIX quoting leaked into stderr: {stderr}"
    );
    assert!(
        !stderr.contains("--target /") && !stderr.contains("--target '"),
        "control-character target path was rendered into a runnable command: {stderr}"
    );
}

/// Linux refuses `execve` with `ETXTBSY` (OS error 26, `ExecutableFileBusy`)
/// while any open file description with write access refers to the inode. In a
/// multithreaded test binary, another thread's `fork`/`posix_spawn` inherits
/// every writable descriptor open in the test process until that child calls
/// `execve`. This regression test proves both halves deterministically with no
/// synthetic load:
/// 1. A child holding a writable descriptor it opened itself makes `execve`
///    fail with `ExecutableFileBusy`, and releasing it lets `execve` succeed.
///    The holder opens the program itself, so the test process never holds a
///    writable descriptor on it either.
/// 2. `support::copy_executable` (used by `install_copy`, `write_executable`,
///    and `Fixture::fake_program`) never opens the target executable for
///    writing in the parent test process's `/proc/self/fd` table.
#[cfg(target_os = "linux")]
#[test]
fn test_programs_are_never_open_for_writing_in_the_test_process() {
    use std::io::{BufRead, ErrorKind, Write};
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let fx = Fixture::new();

    // 1. Kernel rule: a writable descriptor held by another process causes
    //    `execve` on the same inode to fail with ETXTBSY (OS error 26).
    let probe = fx.elsewhere("bin/probe");
    support::write_executable(&probe, b"#!/bin/sh\nexit 0\n", 0o700);
    let baseline = Command::new(&probe).output().expect("exec idle probe");
    assert!(baseline.status.success());

    // The holder opens the probe itself (`exec 3>>"$1"`), so the test
    // process never holds a writable descriptor on it: a sibling thread's
    // forked child cannot inherit one and fail this test's later exec with
    // ETXTBSY. Wait (boundedly) for its `ready` line before probing, so the
    // descriptor is held before the busy check, not raced against it.
    let probe_arg = probe.to_str().expect("probe path is UTF-8");
    let mut holder = support::ChildGuard::new(
        Command::new("/bin/sh")
            .args([
                "-c",
                "exec 3>>\"$1\"; echo ready; read ignored",
                "scribe-holder",
                probe_arg,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn child that opens probe for writing itself"),
    );
    let holder_stdout = holder.child().stdout.take().expect("holder stdout");
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let result = std::io::BufReader::new(holder_stdout)
            .read_line(&mut line)
            .map(|_| line);
        let _ = ready_tx.send(result);
    });
    match ready_rx.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(line)) if line.trim() == "ready" => {}
        Ok(Ok(line)) => panic!("holder reported {line:?} instead of ready"),
        Ok(Err(err)) => panic!("failed to read holder ready line: {err}"),
        Err(err) => panic!("timed out waiting for holder to open probe: {err}"),
    }

    let busy = Command::new(&probe)
        .output()
        .expect_err("execve must fail with ETXTBSY while child holds writable fd");
    assert_eq!(busy.kind(), ErrorKind::ExecutableFileBusy, "{busy:?}");
    assert_eq!(busy.raw_os_error(), Some(26), "{busy:?}");

    drop(holder.child().stdin.take());
    let _ = holder.finish();
    let recovered = Command::new(&probe)
        .output()
        .expect("exec probe after child closed writable fd");
    assert!(recovered.status.success());

    // 2. Regression invariant: while `copy_executable` is mid-copy (blocked on
    //    a FIFO after writing the first bytes to `target`), the parent test
    //    process must hold zero descriptors pointing to `target`.
    let fifo = fx.elsewhere("source.fifo");
    let mkfifo = Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("spawn mkfifo");
    assert!(mkfifo.success(), "mkfifo failed: {mkfifo}");

    let target = fx.elsewhere("copied/program");
    let (release_tx, release_rx) = std::sync::mpsc::sync_channel::<()>(1);
    // A blocking open for write would wait forever if `cp` cannot start or
    // fails before it opens the FIFO, so the feeder polls a nonblocking open
    // (ENXIO while no reader is attached) and gives up at its deadline or
    // when the main thread aborts it after noticing the copier has ended.
    let abort_feeder = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let fifo_for_feeder = fifo.clone();
    let abort_for_feeder = abort_feeder.clone();
    let feeder = std::thread::spawn(move || {
        use std::os::unix::fs::OpenOptionsExt;
        // Linux asm-generic values (`#[cfg(target_os = "linux")]` above).
        const O_NONBLOCK: i32 = 0o4000;
        const ENXIO: i32 = 6;
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut pipe = loop {
            if abort_for_feeder.load(std::sync::atomic::Ordering::SeqCst) {
                panic!("feeder aborted before the copier opened the FIFO");
            }
            if Instant::now() >= deadline {
                panic!("timed out waiting for the copier to open the FIFO");
            }
            match std::fs::OpenOptions::new()
                .write(true)
                .custom_flags(O_NONBLOCK)
                .open(&fifo_for_feeder)
            {
                Ok(pipe) => break pipe,
                Err(err) if err.raw_os_error() == Some(ENXIO) => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(err) => panic!("open fifo for write: {err}"),
            }
        };
        pipe.write_all(b"#!/bin/sh\n").expect("write shebang");
        pipe.flush().expect("flush shebang");
        let _ = release_rx.recv_timeout(Duration::from_secs(5));
        pipe.write_all(b"exit 0\n").expect("write exit");
    });

    let fifo_for_copier = fifo.clone();
    let target_for_copier = target.clone();
    let copier = std::thread::spawn(move || {
        support::copy_executable(&fifo_for_copier, &target_for_copier, 0o755);
    });

    let deadline = Instant::now() + Duration::from_secs(5);
    let wrote_bytes = loop {
        if std::fs::metadata(&target).is_ok_and(|meta| meta.len() >= 10) {
            break true;
        }
        // A copier that ended without writing (e.g. `cp` failed before it
        // opened the FIFO) will never write; stop polling so the abort
        // below can release the feeder instead of waiting out the deadline.
        if copier.is_finished() || Instant::now() >= deadline {
            break false;
        }
        std::thread::sleep(Duration::from_millis(10));
    };

    let held_in_parent = if wrote_bytes {
        let canonical = std::fs::canonicalize(&target).expect("canonicalize target");
        std::fs::read_dir("/proc/self/fd")
            .expect("read /proc/self/fd")
            .filter_map(Result::ok)
            .filter_map(|entry| std::fs::read_link(entry.path()).ok())
            .any(|link| link == canonical)
    } else {
        false
    };

    let _ = release_tx.send(());
    abort_feeder.store(true, std::sync::atomic::Ordering::SeqCst);
    let feeder_result = feeder.join();
    let copier_result = copier.join();

    assert!(
        wrote_bytes,
        "copier did not write initial bytes before deadline (feeder: {feeder_result:?}, copier: {copier_result:?})"
    );
    assert!(
        feeder_result.is_ok(),
        "feeder thread failed: {feeder_result:?}"
    );
    assert!(
        copier_result.is_ok(),
        "copier thread failed: {copier_result:?}"
    );
    assert!(
        !held_in_parent,
        "test process held a writable descriptor on {} during copy_executable; a concurrent fork would inherit it and cause ETXTBSY",
        target.display()
    );

    let executed = Command::new(&target).output().expect("exec copied program");
    assert!(executed.status.success());
}

/// An older release named with `--version` has no `summary refresh`. The
/// binary is replaced all the same, the job is left, and one step says where
/// to look, only where a job of this store is installed.
#[test]
fn an_update_that_converged_no_project_names_the_step_for_an_installed_timer() {
    for installed in [true, false] {
        let fx = Fixture::new();
        let path = fake_github(&fx);
        let exe = install_copy(&fx.elsewhere("install/scribe"), true);
        if installed {
            let on = run(&fx, &exe, &["summary", "on", "--yes"], &path);
            assert!(on.status.success(), "{}", text(&on.stderr));
        }
        let job = job_files(&fx.home()).remove(0);
        let before = std::fs::read_to_string(&job).ok();
        let asked = fx.asked();
        publish(
            &fx,
            b"#!/bin/sh\necho 'unrecognized subcommand' >&2\nexit 2\n",
            None,
        );
        let empty = fx.elsewhere("no-project");
        fx.create_private_dir_all(&empty);

        let report = json(&run(
            &fx,
            &exe,
            &["--json", "update", "--target", empty.to_str().unwrap()],
            &path,
        ));

        assert_eq!(report["binary"], "replaced", "{report}");
        let next = report["next"].to_string();
        assert_eq!(
            next.contains("did not refresh the timer's job")
                && next.contains("unrecognized subcommand")
                && next.contains("status`. Where it reports timer_missing"),
            installed,
            "{next}"
        );
        assert_eq!(std::fs::read_to_string(&job).ok(), before);
        assert_eq!(fx.asked(), asked);
    }
}

/// The new binary's `init` reports a timer it could not load again, and
/// `update` hands that on as a step in one line. A timer that was loaded
/// again, or left as it was, leaves no step.
#[test]
fn update_hands_on_a_timer_the_new_binary_could_not_load_again() {
    for (timer, step) in [
        (
            r#","timer":{"state":"not_loaded","code":"timer_not_loaded","detail":"the manager\nrefused","fix":"run it again"}"#,
            Some("no timer runs: the manager refused; run it again"),
        ),
        (
            r#","timer":{"state":"loaded","code":null,"detail":null,"fix":null}"#,
            None,
        ),
        ("", None),
    ] {
        let fx = Fixture::new();
        let path = fake_github(&fx);
        let exe = install_copy(&fx.elsewhere("install/scribe"), true);
        let project = project(&fx);
        let release = format!("#!/bin/sh\ncat <<'END'\n{{\"changed\":false{timer}}}\nEND\n");
        publish(&fx, release.as_bytes(), None);

        let report = json(&run(
            &fx,
            &exe,
            &["--json", "update", "--target", project.to_str().unwrap()],
            &path,
        ));

        let steps: Vec<&str> = report["next"]
            .as_array()
            .unwrap()
            .iter()
            .map(|step| step.as_str().unwrap())
            .filter(|step| step.contains("timer"))
            .collect();
        match step {
            Some(step) => {
                assert_eq!(steps.len(), 1, "{report}");
                assert!(
                    steps[0].contains(step) && !steps[0].contains('\n'),
                    "{report}"
                );
            }
            None => assert!(steps.is_empty(), "{report}"),
        }
    }
}

/// `scribe update` forwards `XDG_RUNTIME_DIR` and `DBUS_SESSION_BUS_ADDRESS`
/// (when set) to the child `init` process so Linux `init` can refresh an
/// installed systemd user timer, while keeping the allowlisted environment
/// boundary (STD-05 R10-R11) and keeping those variables out of `curl`.
#[test]
fn update_forwards_systemd_session_env_to_child_init_within_allowlist() {
    for with_session_bus in [true, false] {
        let fx = Fixture::new();
        let path = fake_github(&fx);
        let exe = install_copy(&fx.elsewhere("install/scribe"), true);
        let project = project(&fx);
        let init_env_file = fx.elsewhere("init.env");
        let release = format!(
            "#!/bin/sh\nenv > '{}'\necho '{{\"changed\":false}}'\n",
            init_env_file.display()
        );
        publish(&fx, release.as_bytes(), None);

        let mut command = Command::new(&exe);
        command.args(["--json", "update", "--target", project.to_str().unwrap()]);
        update_env(&mut command, &fx, &path);
        command
            .env("DATABASE_URL", "postgres://user:pass@localhost/scribe")
            .env("HTTPS_PROXY", "http://proxy.example:8080")
            .env("NPM_CONFIG_REGISTRY", "https://registry.example");
        if with_session_bus {
            command
                .env("XDG_RUNTIME_DIR", "/run/user/1000")
                .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus");
        }

        let report = json(&command.output().unwrap());
        assert_eq!(report["projects"][0]["status"], "unchanged", "{report}");

        let init_env = std::fs::read_to_string(&init_env_file).unwrap();
        let has_line = |env: &str, line: &str| env.lines().any(|entry| entry == line);
        let has_key = |env: &str, key: &str| {
            let prefix = format!("{key}=");
            env.lines().any(|entry| entry.starts_with(&prefix))
        };

        assert_eq!(
            has_line(&init_env, "XDG_RUNTIME_DIR=/run/user/1000"),
            with_session_bus,
            "with_session_bus={with_session_bus}:\n{init_env}"
        );
        assert_eq!(
            has_line(
                &init_env,
                "DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus"
            ),
            with_session_bus,
            "with_session_bus={with_session_bus}:\n{init_env}"
        );
        if !with_session_bus {
            assert!(
                !has_key(&init_env, "XDG_RUNTIME_DIR")
                    && !has_key(&init_env, "DBUS_SESSION_BUS_ADDRESS"),
                "unset session vars should be absent from init:\n{init_env}"
            );
        }
        for forbidden in [
            "ANTHROPIC_API_KEY",
            "DATABASE_URL",
            "HTTPS_PROXY",
            "NPM_CONFIG_REGISTRY",
            "SCRIBE_ROOT",
            "SCRIBE_RELEASE_PUBLIC_KEY_FILE",
            "SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE",
        ] {
            assert!(
                !has_key(&init_env, forbidden),
                "non-allowlisted variable {forbidden} leaked to init:\n{init_env}"
            );
        }

        let curl_env = std::fs::read_to_string(fx.elsewhere("curl.env")).unwrap();
        for forbidden in [
            "XDG_RUNTIME_DIR",
            "DBUS_SESSION_BUS_ADDRESS",
            "ANTHROPIC_API_KEY",
            "DATABASE_URL",
            "NPM_CONFIG_REGISTRY",
            "SCRIBE_ROOT",
            "SCRIBE_RELEASE_PUBLIC_KEY_FILE",
            "SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE",
        ] {
            assert!(
                !has_key(&curl_env, forbidden),
                "non-allowlisted variable {forbidden} leaked to curl:\n{curl_env}"
            );
        }
        assert!(
            has_line(&curl_env, "HTTPS_PROXY=http://proxy.example:8080"),
            "curl should still receive proxy allowlist:\n{curl_env}"
        );
    }
}
