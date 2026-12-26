//! The adapter behind the update flow's [`Children`] port: the one place
//! scribe runs a child process (docs/design/0-scribe/4_decisions.md,
//! "`scribe update` runs supervised children"). It runs exactly three fixed
//! command shapes, never through a shell: `curl` for one HTTPS download,
//! `npm install -g` for one package, and the new binary's `init` for one
//! project. Each runs under `cw-supervise`: its own process group, a
//! wall-clock deadline, `SIGTERM` then `SIGKILL`, a reap and sweep on every
//! exit path, and drained, byte-capped output (STD-03 R11-R15, R22). Each
//! starts from a cleared environment plus an allowlist (STD-05 R10-R12).

use cw_supervise::{Cap, End, Run};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use super::flow::{ChildError, Children, Fetch};
use super::release;
use crate::Provider;
use crate::composition::Context;

/// The variables every child may have: where programs and the user's
/// configuration are, and the locale. No credential and none of scribe's own
/// `SCRIBE_` overrides (STD-05 R11).
const BASE_ENV: &[&str] = &[
    "PATH", "HOME", "USER", "LOGNAME", "LANG", "LC_ALL", "LC_CTYPE", "TMPDIR",
];

/// The variables `init` may have in addition: where systemd's user manager is
/// reached on Linux when `init` refreshes an installed timer job.
const INIT_ENV: &[&str] = &["XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"];

/// The variables a networked child (`curl`, `npm`) may have in addition:
/// the proxy and the trust store the host configured.
const NETWORK_ENV: &[&str] = &[
    "HTTPS_PROXY",
    "https_proxy",
    "HTTP_PROXY",
    "http_proxy",
    "ALL_PROXY",
    "all_proxy",
    "NO_PROXY",
    "no_proxy",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "CURL_CA_BUNDLE",
    "NODE_EXTRA_CA_CERTS",
];

/// The variables `npm` may have in addition: where the global prefix, the
/// registry and the user's npm configuration are.
const NPM_ENV: &[&str] = &[
    "NPM_CONFIG_PREFIX",
    "npm_config_prefix",
    "NPM_CONFIG_REGISTRY",
    "npm_config_registry",
    "NPM_CONFIG_USERCONFIG",
    "npm_config_userconfig",
];

/// The flags every download runs with: no `.curlrc`, a failure on an HTTP
/// error and HTTPS on every hop, as `install.sh` downloads, but no retry:
/// a retried transfer to stdout could splice two attempts' bytes;
/// plus a connect timeout and an idle deadline that resets on progress, so a
/// slow live transfer finishes and a stalled one ends (STD-03 R22).
const CURL_FLAGS: &[&str] = &[
    "--disable",
    "--fail",
    "--silent",
    "--show-error",
    "--location",
    "--proto",
    "=https",
    "--proto-redir",
    "=https",
    "--connect-timeout",
    "30",
    "--speed-limit",
    "1",
    "--speed-time",
    "60",
];

/// The wall-clock ceiling on one download, past the idle deadline curl keeps.
const DOWNLOAD_DEADLINE: Duration = Duration::from_secs(30 * 60);

/// The wall-clock ceiling on `npm install -g`.
const NPM_DEADLINE: Duration = Duration::from_secs(15 * 60);

/// The wall-clock ceiling on one project's `init`.
const INIT_DEADLINE: Duration = Duration::from_secs(180);

/// The most bytes `npm` or `init` may write to stdout.
const STDOUT_CAP: usize = 4 * 1024 * 1024;

/// How much of a child's stderr is kept for its error message.
const STDERR_CAP: usize = 64 * 1024;

/// How much of that stderr an error message quotes.
const QUOTED: usize = 2 * 1024;

/// The production [`Children`]: programs found on the captured `PATH`, run
/// under supervision with the allowlisted environment.
pub(super) struct Supervised<'c> {
    ctx: &'c Context,
}

impl<'c> Supervised<'c> {
    pub(super) fn new(ctx: &'c Context) -> Self {
        Self { ctx }
    }

    fn program(&self, name: &'static str) -> Result<PathBuf, ChildError> {
        self.ctx.find_program(name).ok_or(ChildError::Missing(name))
    }

    /// Clear `command`'s environment and give it the allowlisted variables
    /// that are set.
    fn environment(&self, command: &mut Command, lists: &[&[&str]]) {
        let env: Vec<(OsString, OsString)> = self.ctx.child_env(&lists.concat());
        command.env_clear().envs(env);
    }
}

impl Children for Supervised<'_> {
    fn fetch(&self, fetch: &Fetch<'_>) -> Result<Vec<u8>, ChildError> {
        let curl = self.program("curl")?;
        let mut command = Command::new(curl);
        command.args(CURL_FLAGS);
        if fetch.github_api {
            command.args(["--header", "Accept: application/vnd.github+json"]);
        }
        command.arg(fetch.url);
        self.environment(&mut command, &[BASE_ENV, NETWORK_ENV]);
        supervise(command, DOWNLOAD_DEADLINE, fetch.cap).map(|out| out.stdout.bytes)
    }

    fn npm_install(&self, archive: &[u8]) -> Result<(), ChildError> {
        let npm = self.program("npm")?;
        let mut command = Command::new(npm);
        scribe_store::with_package_archive(archive, |path| {
            command
                .args(["install", "-g", "--offline", "--no-audit"])
                .arg(path);
            self.environment(&mut command, &[BASE_ENV, NETWORK_ENV, NPM_ENV]);
            supervise(command, NPM_DEADLINE, STDOUT_CAP).map(|_| ())
        })
        .map_err(|error| ChildError::Failed(format!("staging the verified package: {error}")))?
    }

    fn init(
        &self,
        executable: &Path,
        provider: Provider,
        target: &Path,
    ) -> Result<Vec<u8>, ChildError> {
        if release::is_test_harness(executable) {
            return Err(ChildError::Failed(format!(
                "{} is a test harness; tests pass a substitute for the new binary (STD-03 R19)",
                executable.display()
            )));
        }
        let mut command = Command::new(executable);
        command
            .arg("--root")
            .arg(self.ctx.root())
            .args([
                "--provider",
                provider.as_str(),
                "--json",
                "init",
                "--target",
            ])
            .arg(target);
        self.environment(&mut command, &[BASE_ENV, INIT_ENV]);
        supervise(command, INIT_DEADLINE, STDOUT_CAP).map(|out| out.stdout.bytes)
    }
}

/// Run `command` under supervision and keep its output when it succeeds.
fn supervise(
    command: Command,
    deadline: Duration,
    stdout_cap: usize,
) -> Result<cw_supervise::Outcome, ChildError> {
    let program = PathBuf::from(command.get_program());
    let run = Run::new(command, deadline)
        .stdout(Cap::kill(stdout_cap))
        .stderr(Cap::truncate(STDERR_CAP));
    #[expect(
        clippy::disallowed_methods,
        reason = "scribe update's one child-process boundary \
            (docs/design/0-scribe/4_decisions.md); \
            cw-supervise owns the group, deadline and sweep"
    )]
    let outcome = run.run();
    let outcome = outcome.map_err(|error| {
        ChildError::Failed(format!("{} could not run: {error}", program.display()))
    })?;
    match &outcome.end {
        End::Exited(status) if status.success() => Ok(outcome),
        End::Exited(status) => Err(ChildError::Failed(format!(
            "{} failed ({status}){}",
            program.display(),
            quoted(&outcome.stderr.bytes)
        ))),
        End::Interrupted(signal) => Err(ChildError::Failed(format!(
            "{} was interrupted by {}",
            program.display(),
            signal.name()
        ))),
        End::TimedOut => Err(ChildError::Failed(format!(
            "{} did not finish within {}s and was stopped",
            program.display(),
            deadline.as_secs()
        ))),
        End::OutputLimit => Err(ChildError::Failed(format!(
            "{} wrote more than {stdout_cap} bytes and was stopped",
            program.display()
        ))),
    }
}

/// `: <stderr>` with the child's stderr on one line and at most [`QUOTED`]
/// bytes of it, marked when cut; empty when the child wrote nothing.
fn quoted(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        return String::new();
    }
    if line.len() <= QUOTED {
        return format!(": {line}");
    }
    let mut end = QUOTED;
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    format!(": {} [stderr truncated]", &line[..end])
}
