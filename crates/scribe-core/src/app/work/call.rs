//! One provider call (docs/design/worker/2_design.md §3–§5): the fixed
//! program and flags, confined by `confine.rs`, run under `cw-supervise` in
//! its own process group with a time limit and a size cap. The request goes
//! in on stdin and the answer comes back on stdout. No shell is involved.
//!
//! The sign-in reaches the provider as one environment variable. It is
//! never an argument, and it is masked in everything this module returns.
//! A [`Run`] or a [`Command`] is never formatted with `{:?}`: that prints
//! the environment.

use cw_supervise::{Cap, End, Run};
use std::path::Path;
use std::time::Duration;

use super::confine::{self, Cell};
use crate::composition::{APP, Context, WORKER_RUN};
use crate::store::{Redactor, SignIn};

/// The flags every Claude Code call runs with: one answer and no session,
/// with hooks, plugins, settings and every tool off.
const CLAUDE_FLAGS: &[&str] = &[
    "--print",
    "--safe-mode",
    "--tools",
    "",
    "--no-session-persistence",
    "--model",
    "claude-haiku-5-5",
    "--effort",
    "xhigh",
];

/// The variable Claude Code reads the token of `claude setup-token` from.
const CLAUDE_TOKEN: &str = "CLAUDE_CODE_OAUTH_TOKEN";

/// The variable Claude Code reads the place of its own temporary files
/// from. Without it Claude Code makes a folder under `/tmp`, which a run
/// cannot write, and stops before it reads its request.
const CLAUDE_TMPDIR: &str = "CLAUDE_CODE_TMPDIR";

/// The switch that keeps Claude Code to the request alone: no telemetry, no
/// error reports and no check for updates leave from a run.
const CLAUDE_QUIET: &str = "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC";

/// The programs a provider may start: the system's own.
const CHILD_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

/// The variables a call may also have when they are set: the locale, and
/// the proxy and trust store the host configured.
const PASSED: &[&str] = &[
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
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
    "NODE_EXTRA_CA_CERTS",
];

/// The wall-clock limit of one call.
pub(super) const DEADLINE: Duration = Duration::from_secs(5 * 60);

/// The most bytes an answer may be.
pub(super) const ANSWER_CAP: usize = 1024 * 1024;

/// How much of a provider's stderr is kept.
const STDERR_CAP: usize = 64 * 1024;

/// How much of it a failure quotes.
const QUOTED: usize = 2 * 1024;

/// What to send, and how long and how large the answer may be.
pub(super) struct Request<'a> {
    /// The provider's program, with every link resolved.
    pub(super) program: &'a Path,
    /// Scribe's own sign-in for the provider.
    pub(super) sign_in: &'a SignIn,
    /// The request, written to the provider's stdin.
    pub(super) stdin: &'a [u8],
    /// The wall-clock limit.
    pub(super) deadline: Duration,
    /// The most bytes of answer.
    pub(super) cap: usize,
}

/// Why a call gave no answer.
pub(super) enum Failed {
    /// The machine cannot confine a run, so none started.
    Unconfined(String),
    /// The run could not be set up or started.
    NotStarted(String),
    /// The provider was stopped at the time limit.
    TimedOut,
    /// The provider was stopped at the size cap.
    TooLarge,
    /// The provider ended without success; what it said, masked.
    Refused(String),
}

impl Failed {
    /// The stable code of this failure.
    pub(super) fn code(&self) -> &'static str {
        match self {
            Self::Unconfined(_) => "sandbox_unavailable",
            Self::NotStarted(_) => "call_not_started",
            Self::TimedOut => "call_timed_out",
            Self::TooLarge => "answer_too_large",
            Self::Refused(_) => "call_failed",
        }
    }

    /// What happened, in a sentence, when there is more to say than the code.
    pub(super) fn detail(&self, request: &Request<'_>) -> String {
        match self {
            Self::Unconfined(reason) | Self::NotStarted(reason) | Self::Refused(reason) => {
                reason.clone()
            }
            Self::TimedOut => format!(
                "the provider did not answer within {}s and was stopped",
                request.deadline.as_secs()
            ),
            Self::TooLarge => format!(
                "the provider wrote more than {} bytes and was stopped",
                request.cap
            ),
        }
    }
}

/// Make one confined call and return the answer, with the sign-in masked
/// wherever the provider repeated it.
pub(super) fn call(ctx: &Context, request: &Request<'_>) -> Result<Vec<u8>, Failed> {
    confine::probe().map_err(|unavailable| Failed::Unconfined(unavailable.0))?;
    crate::store::with_private_workdir(|work| run(ctx, request, work))
        .map_err(|error| Failed::NotStarted(format!("no working folder: {error}")))?
}

fn run(ctx: &Context, request: &Request<'_>, work: &Path) -> Result<Vec<u8>, Failed> {
    let hidden = ctx.hidden_from_runs();
    let cell = Cell {
        program: request.program,
        work,
        hidden: &hidden,
    };
    let mut command = confine::command(ctx, &cell, CLAUDE_FLAGS)
        .map_err(|unavailable| Failed::Unconfined(unavailable.0))?;
    // The confinement starts from an empty environment; these are added
    // after it, so nothing else is inherited.
    command
        .envs(ctx.child_env(PASSED))
        .env("PATH", CHILD_PATH)
        .env("HOME", work)
        .env("TMPDIR", work)
        .env(CLAUDE_TMPDIR, work)
        .env(CLAUDE_QUIET, "1")
        .env(WORKER_RUN.name_for(APP), "1")
        .env(CLAUDE_TOKEN, request.sign_in.expose())
        .current_dir(work);
    let run = Run::new(command, request.deadline)
        .stdin(request.stdin)
        .stdout(Cap::kill(request.cap))
        .stderr(Cap::truncate(STDERR_CAP));
    #[expect(
        clippy::disallowed_methods,
        reason = "Scribe's one provider-call boundary (docs/design/worker/2_design.md §3); \
            cw-supervise owns the group, deadline and sweep"
    )]
    let outcome = run.run();
    let mask = Redactor::new([(
        String::from(CLAUDE_TOKEN),
        request.sign_in.expose().to_owned(),
    )]);
    let outcome = outcome.map_err(|error| {
        Failed::NotStarted(mask.mask(&format!("the provider could not run: {error}")))
    })?;
    match &outcome.end {
        End::Exited(status) if status.success() => Ok(mask
            .mask(&String::from_utf8_lossy(&outcome.stdout.bytes))
            .into_bytes()),
        End::Exited(status) => Err(Failed::Refused(mask.mask(&format!(
            "the provider failed ({status}){}",
            quoted(&outcome.stderr.bytes, &outcome.stdout.bytes)
        )))),
        End::Interrupted(signal) => Err(Failed::Refused(format!(
            "the provider was interrupted by {}",
            signal.name()
        ))),
        End::TimedOut => Err(Failed::TimedOut),
        End::OutputLimit => Err(Failed::TooLarge),
    }
}

/// `: <text>` with what the provider said on one line and at most
/// [`QUOTED`] bytes of it: its stderr, or its stdout when stderr is empty.
fn quoted(stderr: &[u8], stdout: &[u8]) -> String {
    let said = if stderr.iter().all(u8::is_ascii_whitespace) {
        stdout
    } else {
        stderr
    };
    let text = String::from_utf8_lossy(said);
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
    format!(": {} [truncated]", &line[..end])
}
