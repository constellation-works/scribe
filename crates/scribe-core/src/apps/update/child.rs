//! The one place scribe runs a child process: `scribe update`'s `curl`
//! downloads, its `npm install -g` and the new binary's `init`
//! (docs/design/scribe/4_decisions.md, "`scribe update` runs supervised
//! children"). Every child goes through [`run`], which gives it an
//! environment built from an allowlist (STD-05 R10) and runs it under
//! `cw-supervise`: its own process group, a deadline, a polite-then-forced
//! stop, a sweep on every exit path and capped output (STD-03 R11-R15).

use cw_supervise::{Cap, End, Run};
use std::ffi::OsString;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

/// The variables every child may have: where programs and the user's
/// configuration are, and the locale. No credential and none of scribe's own
/// `SCRIBE_` overrides.
pub(super) const BASE_ENV: &[&str] = &[
    "PATH", "HOME", "USER", "LOGNAME", "LANG", "LC_ALL", "LC_CTYPE", "TMPDIR",
];

/// The variables a networked child (`curl`, `npm`) may have in addition:
/// the proxy and the trust store the host configured.
pub(super) const NETWORK_ENV: &[&str] = &[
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
pub(super) const NPM_ENV: &[&str] = &[
    "NPM_CONFIG_PREFIX",
    "npm_config_prefix",
    "NPM_CONFIG_REGISTRY",
    "npm_config_registry",
    "NPM_CONFIG_USERCONFIG",
    "npm_config_userconfig",
];

/// How much of a child's stderr is kept for its error message.
const STDERR_CAP: usize = 64 * 1024;

/// How much of that stderr an error message quotes.
const QUOTED: usize = 2 * 1024;

/// What a finished child left: its stdout, when it exited successfully.
pub(super) struct Finished {
    /// Everything the child wrote to stdout, within its cap.
    pub(super) stdout: Vec<u8>,
}

/// Why a child did not finish successfully, as one line for the user.
pub(super) struct Failed(pub(super) String);

/// Run `program` with `args` and the environment `env`, for at most
/// `deadline`, keeping at most `stdout_cap` bytes of stdout (more ends the
/// child). `what` names the step in a failure.
///
/// # Errors
///
/// [`Failed`] when the child cannot start, exits unsuccessfully, is killed,
/// times out or writes more than `stdout_cap`.
#[expect(
    clippy::disallowed_methods,
    reason = "scribe update's one child-process boundary (docs/design/scribe/4_decisions.md); cw-supervise owns the group, deadline and sweep"
)]
pub(super) fn run(
    what: &str,
    program: &Path,
    args: &[&str],
    env: Vec<(OsString, OsString)>,
    deadline: Duration,
    stdout_cap: usize,
) -> Result<Finished, Failed> {
    let mut command = Command::new(program);
    command.args(args).env_clear().envs(env);
    let outcome = Run::new(command, deadline)
        .stdout(Cap::kill(stdout_cap))
        .stderr(Cap::truncate(STDERR_CAP))
        .run()
        .map_err(|e| Failed(format!("{what}: {} could not run: {e}", program.display())))?;
    match outcome.end {
        End::Exited(status) if status.success() => Ok(Finished {
            stdout: outcome.stdout.bytes,
        }),
        End::Exited(status) => Err(Failed(format!(
            "{what} failed ({status}){}",
            quoted(&outcome.stderr.bytes)
        ))),
        End::TimedOut => Err(Failed(format!(
            "{what} did not finish within {}s and was stopped",
            deadline.as_secs()
        ))),
        End::OutputLimit => Err(Failed(format!(
            "{what} wrote more than {stdout_cap} bytes and was stopped"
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
