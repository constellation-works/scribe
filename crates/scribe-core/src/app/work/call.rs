//! One provider call (docs/design/worker/2_design.md §3–§5): the fixed
//! program and flags, confined by `confine.rs`, run under `cw-supervise` in
//! its own process group with a time limit and a size cap. The request goes
//! in on stdin and the answer comes back on stdout, as the JSON object the
//! call's schema asks for. No shell is involved.
//!
//! The sign-in reaches the provider as one environment variable. It is
//! never an argument, and it is masked in everything this module returns.
//! A [`Run`] or a [`Command`] is never formatted with `{:?}`: that prints
//! the environment.

use cw_supervise::{Cap, Captured, End, Run};
use serde_json::Value;
use std::path::Path;
use std::time::Duration;
use time::OffsetDateTime;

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

/// The flags that ask for the answer as one JSON record, checked against
/// the schema that follows them.
const CLAUDE_ANSWER_FLAGS: &[&str] = &["--output-format", "json", "--json-schema"];

/// What Claude Code's record names as the error when it was given no
/// sign-in it could use.
const CLAUDE_NO_CREDENTIAL: &str = "no_credential";

/// The HTTP status in Claude Code's record when the provider itself refused
/// the sign-in it was given, as an expired or withdrawn token is. Seen in
/// the first real calls, with an invented token.
const CLAUDE_REFUSED_STATUS: u64 = 401;

/// The provider's own type of error in that record.
const CLAUDE_REFUSED_TYPE: &str = "authentication_error";

/// The variable Claude Code reads the token of `claude setup-token` from.
pub(super) const CLAUDE_TOKEN: &str = crate::composition::OWN_SIGN_IN;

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

/// Those of [`PASSED`] that hold a proxy's address, which may carry a user
/// and a password.
const PROXIES: &[&str] = &[
    "HTTPS_PROXY",
    "https_proxy",
    "HTTP_PROXY",
    "http_proxy",
    "ALL_PROXY",
    "all_proxy",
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
    /// The JSON schema the answer must match.
    pub(super) schema: &'a str,
    /// The wall-clock limit.
    pub(super) deadline: Duration,
    /// The most bytes of answer.
    pub(super) cap: usize,
    /// For a worker's call, the worker's time now: the working folder goes
    /// on record under the store's root, so that a later worker removes it
    /// if this one ends before the call returns. `None` for
    /// `scribe status --check`, which writes nothing under the root.
    pub(super) worker: Option<OffsetDateTime>,
}

/// Why a call gave no answer.
pub enum Failed {
    /// A call cannot be made on this machine yet: the sign-in or the
    /// provider's program is not in order. Nothing started.
    NotReady {
        /// The stable code of what is wrong.
        code: &'static str,
        /// What was found, in a sentence.
        detail: String,
    },
    /// The machine cannot confine a run, so none started: what was found,
    /// and the step that fixes it where the worker knows one.
    Unconfined(String, Option<String>),
    /// The run could not be set up or started.
    NotStarted(String),
    /// The provider was stopped at the time limit.
    TimedOut(Duration),
    /// The provider was stopped at the size cap, in bytes.
    TooLarge(usize),
    /// The provider refused Scribe's sign-in.
    SignIn,
    /// The worker was told to stop, and stopped the provider with it.
    Stopped,
    /// The provider ended without an answer.
    Refused {
        /// How it ended, in Scribe's own words.
        how: String,
        /// What the provider said, masked: shown by the check, which the
        /// user asked for, and never stored.
        said: String,
    },
}

impl Failed {
    /// The stable code of this failure.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotReady { code, .. } => code,
            Self::Unconfined(..) => "sandbox_unavailable",
            Self::NotStarted(_) => "call_not_started",
            Self::TimedOut(_) => "call_timed_out",
            Self::TooLarge(_) => "answer_too_large",
            Self::SignIn => "signin_expired",
            Self::Stopped => "call_stopped",
            Self::Refused { .. } => "call_failed",
        }
    }

    /// What happened, in a sentence, with what the provider said.
    pub(super) fn detail(&self) -> String {
        match self {
            Self::Refused { how, said } => format!("{how}{said}"),
            Self::NotReady { .. }
            | Self::Unconfined(..)
            | Self::NotStarted(_)
            | Self::TimedOut(_)
            | Self::TooLarge(_)
            | Self::SignIn
            | Self::Stopped => self.plain(),
        }
    }

    /// What was found, for the check, which shows the step on its own
    /// line ([`Failed::fix`]).
    pub(super) fn found(&self) -> String {
        match self {
            Self::Unconfined(found, _) => found.clone(),
            Self::NotReady { .. }
            | Self::NotStarted(_)
            | Self::TimedOut(_)
            | Self::TooLarge(_)
            | Self::SignIn
            | Self::Stopped
            | Self::Refused { .. } => self.detail(),
        }
    }

    /// The step that fixes this failure, where Scribe knows one: for a
    /// machine that cannot confine a run, the step found with it, and for
    /// a refused sign-in, replacing it. Every other failure is the
    /// provider's or the system's, and what was found is all there is.
    pub(super) fn fix(&self, ctx: &Context) -> Option<String> {
        match self {
            Self::Unconfined(_, fix) => fix.clone(),
            Self::SignIn => Some(crate::app::session::new_sign_in(
                &ctx.store().claude_sign_in_path(),
            )),
            Self::NotReady { .. }
            | Self::NotStarted(_)
            | Self::TimedOut(_)
            | Self::TooLarge(_)
            | Self::Stopped
            | Self::Refused { .. } => None,
        }
    }

    /// What happened, in a sentence of Scribe's own: nothing the provider
    /// wrote is in it, so it can be stored.
    #[must_use]
    pub fn plain(&self) -> String {
        match self {
            Self::NotReady { detail, .. } => detail.clone(),
            Self::Unconfined(found, Some(fix)) => format!("{found}; {fix}"),
            Self::Unconfined(reason, None) | Self::NotStarted(reason) => reason.clone(),
            Self::Refused { how, .. } => how.clone(),
            Self::SignIn => String::from("the provider refused Scribe's sign-in"),
            Self::Stopped => String::from("the worker was stopped during the call"),
            Self::TimedOut(limit) => format!(
                "the provider did not answer within {}s and was stopped",
                limit.as_secs()
            ),
            Self::TooLarge(cap) => {
                format!("the provider wrote more than {cap} bytes and was stopped")
            }
        }
    }
}

impl From<confine::Unavailable> for Failed {
    fn from(unavailable: confine::Unavailable) -> Self {
        Self::Unconfined(unavailable.found, unavailable.fix)
    }
}

/// Make one confined call and return the answer, with the sign-in masked
/// wherever the provider repeated it.
pub(super) fn call(ctx: &Context, request: &Request<'_>) -> Result<Value, Failed> {
    confine::probe().map_err(Failed::from)?;
    let ran = match request.worker {
        Some(now) => ctx
            .store()
            .with_recorded_workdir(now, |work| run(ctx, request, work)),
        None => crate::store::with_private_workdir(|work| run(ctx, request, work)),
    };
    ran.map_err(|error| Failed::NotStarted(format!("no working folder: {error}")))?
}

/// The confined command of a run in `work`, with every check the
/// confinement makes before it writes a rule, and nothing started.
fn confined(
    ctx: &Context,
    program: &Path,
    work: &Path,
    schema: &str,
) -> Result<std::process::Command, Failed> {
    let hidden = confine::hidden(ctx).map_err(Failed::from)?;
    let cell = Cell {
        program,
        work,
        hidden: &hidden,
    };
    let flags: Vec<&str> = CLAUDE_FLAGS
        .iter()
        .chain(CLAUDE_ANSWER_FLAGS)
        .copied()
        .chain([schema])
        .collect();
    confine::command(ctx, &cell, &flags).map_err(Failed::from)
}

/// Set a run up as a worker's [`call`] does and start nothing: the working
/// folder is made, put on record at the worker's time `now` and removed
/// again, and the confinement is checked and written. A worker asks this
/// before it counts a call, so that a problem of the machine, such as a
/// `TMPDIR` inside the home folder, uses up none of the day's calls.
pub(super) fn rehearse(ctx: &Context, program: &Path, now: OffsetDateTime) -> Result<(), Failed> {
    confine::probe().map_err(Failed::from)?;
    ctx.store()
        .with_recorded_workdir(now, |work| confined(ctx, program, work, "{}").map(|_| ()))
        .map_err(|error| Failed::NotStarted(format!("no working folder: {error}")))?
}

/// What the confinement finds wrong with a run of `program` from the
/// folders of this machine, for the check's sandbox part: a run is set up
/// in a working folder of the check's own, as [`call`] sets one up, and
/// nothing is started or put on record. A working folder that cannot be
/// made is not the confinement's: the call itself meets and names it.
pub(super) fn unconfinable(ctx: &Context, program: &Path) -> Option<confine::Unavailable> {
    let set_up =
        crate::store::with_private_workdir(|work| confined(ctx, program, work, "{}").map(|_| ()));
    match set_up {
        Ok(Err(Failed::Unconfined(found, fix))) => Some(confine::Unavailable { found, fix }),
        Ok(_) | Err(_) => None,
    }
}

fn run(ctx: &Context, request: &Request<'_>, work: &Path) -> Result<Value, Failed> {
    let mut command = confined(ctx, request.program, work, request.schema)?;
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
    let secrets = secrets(ctx, request.sign_in);
    let longest = secrets.iter().map(|(_, value)| value.len()).max();
    let mask = Redactor::new(secrets);
    let outcome = outcome.map_err(|error| {
        Failed::NotStarted(mask.mask(&format!("the provider could not run: {error}")))
    })?;
    let status = match &outcome.end {
        End::Exited(status) => status,
        End::Interrupted(_) => return Err(Failed::Stopped),
        End::TimedOut => return Err(Failed::TimedOut(request.deadline)),
        End::OutputLimit => return Err(Failed::TooLarge(request.cap)),
    };
    // The record is read from the masked text, so no field of the answer
    // can carry the sign-in on.
    let printed = mask.mask(&String::from_utf8_lossy(&outcome.stdout.bytes));
    // Masked whole, and only then cut to what a failure quotes: a cut
    // first could leave the start of a secret, which no mask would know.
    let said = || {
        let stderr = mask.mask(&whole(&outcome.stderr, longest.unwrap_or(0)));
        quoted(&stderr, &printed)
    };
    let record = serde_json::from_str::<Value>(&printed).ok();
    let error = record
        .as_ref()
        .is_some_and(|record| record["is_error"] == true);
    if error && record.as_ref().is_some_and(sign_in_refused) {
        return Err(Failed::SignIn);
    }
    if !status.success() {
        return Err(Failed::Refused {
            how: format!("the provider failed ({status})"),
            said: said(),
        });
    }
    if error {
        return Err(Failed::Refused {
            how: String::from("the provider reported an error"),
            said: said(),
        });
    }
    record
        .and_then(|mut record| record.get_mut("structured_output").map(Value::take))
        .filter(Value::is_object)
        .ok_or_else(|| Failed::Refused {
            how: String::from("the provider's output held no answer in the form asked for"),
            said: String::new(),
        })
}

/// Whether an error `record` of Claude Code's says that the sign-in is the
/// problem: it was given none it could use, or the provider refused the one
/// it was given. Only these two exact forms; any other error is the call's.
fn sign_in_refused(record: &Value) -> bool {
    record["api_error"] == CLAUDE_NO_CREDENTIAL
        || (record["api_error_status"] == CLAUDE_REFUSED_STATUS
            && record["api_error_type"] == CLAUDE_REFUSED_TYPE)
}

/// Every secret a call's text may carry: the sign-in, and the credentials
/// in a proxy's address, which the provider is given and may repeat.
fn secrets(ctx: &Context, sign_in: &SignIn) -> Vec<(String, String)> {
    let mut all = vec![(String::from(CLAUDE_TOKEN), sign_in.expose().to_owned())];
    for (name, value) in ctx.child_env(PROXIES) {
        let (Some(name), Some(value)) = (name.to_str(), value.to_str()) else {
            continue;
        };
        all.extend(
            credentials(value)
                .into_iter()
                .map(|part| (name.to_owned(), part)),
        );
    }
    all
}

/// What is secret in a proxy's address `scheme://user:password@host`: the
/// user and password together, the password alone, and, because either may
/// be shorter than the redactor masks, the whole address. Nothing when the
/// address names no user.
fn credentials(address: &str) -> Vec<String> {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let Some((user, _host)) = authority.rsplit_once('@') else {
        return Vec::new();
    };
    let mut parts = vec![address.to_owned(), user.to_owned()];
    if let Some((_, password)) = user.split_once(':') {
        parts.push(password.to_owned());
    }
    parts
}

/// What a provider wrote on stderr, as far as it can be masked. A capture
/// that was cut at its cap may end in the first part of a secret, so the
/// last bytes that could hold such a part, one fewer than the `longest`
/// secret, are dropped.
fn whole(stderr: &Captured, longest: usize) -> String {
    let kept = if stderr.truncated {
        stderr.bytes.len().saturating_sub(longest.saturating_sub(1))
    } else {
        stderr.bytes.len()
    };
    String::from_utf8_lossy(stderr.bytes.get(..kept).unwrap_or_default()).into_owned()
}

/// `: <text>` with what the provider said on one line and at most
/// [`QUOTED`] bytes of it: its stderr, or its stdout when stderr is empty.
/// Both are masked before they come here.
fn quoted(stderr: &str, stdout: &str) -> String {
    let text = if stderr.trim().is_empty() {
        stdout
    } else {
        stderr
    };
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
