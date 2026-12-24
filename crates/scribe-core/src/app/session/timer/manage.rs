//! Asking the service manager: the one place the timer runs a program, and
//! only the one [`super::find`] allows. Each request is one fixed list of
//! arguments, never a shell line, run under `cw-supervise` with a
//! deadline, from a cleared environment plus the few variables the
//! program needs to reach the user's own session (STD-03 R11-R15, R22,
//! STD-05 R10).

use cw_supervise::{Cap, End, Run};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use super::{LABEL, Manager};
use crate::composition::Context;

/// What a request may have from this process: who the user is, the locale,
/// and where systemd's user manager is reached.
const ENV: &[&str] = &[
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LC_ALL",
    "XDG_RUNTIME_DIR",
    "DBUS_SESSION_BUS_ADDRESS",
];

/// Where a request finds programs: the system's own.
const PATH: &str = "/usr/bin:/bin";

/// The longest one request may take.
const DEADLINE: Duration = Duration::from_secs(30);

/// How long a launchd job that was refused is offered again. launchd
/// answers an unloading before the old job is gone, and refuses a job of
/// the same name until then. It gives a job 20 seconds to end before it
/// kills it (`ExitTimeOut`, which the job's file leaves at launchd's own
/// value), so the wait covers those and the removal after them.
const LAUNCHD_WAIT: Duration = Duration::from_secs(25);

/// How long the wait rests between two offers.
const LAUNCHD_STEP: Duration = Duration::from_millis(250);

/// How much of a request's output is kept. What it prints is not used; what
/// it writes to stderr is quoted when it fails.
const KEPT: usize = 16 * 1024;

/// How much of that stderr a message quotes.
const QUOTED: usize = 1024;

/// The timer unit's name.
pub(super) const TIMER: &str = "scribe-work.timer";

/// The service unit's name.
pub(super) const SERVICE: &str = "scribe-work.service";

/// A request that was not carried out.
enum Unmet {
    /// The program ran and answered with a failure.
    Refused(String),
    /// The program could not run, was stopped, or did not end in time.
    Broken(String),
}

impl Unmet {
    fn detail(self) -> String {
        match self {
            Self::Refused(detail) | Self::Broken(detail) => detail,
        }
    }
}

/// The requests that load the launchd agent in `file` for user `uid`, in
/// order. The first asks whether an agent of this label is loaded: only
/// when it answers yes is the second sent, which unloads it, so a changed
/// file is read again. The third goes through [`ask_launchd_to_load`].
pub(super) fn launchd_load(uid: u32, file: &str) -> [Vec<String>; 3] {
    [
        words(&["print", &launchd_target(uid)]),
        words(&["bootout", &launchd_target(uid)]),
        words(&["bootstrap", &format!("gui/{uid}"), file]),
    ]
}

/// The requests that unload the launchd agent: whether it is loaded, and
/// the unloading, which is sent only after a yes.
pub(super) fn launchd_unload(uid: u32) -> [Vec<String>; 2] {
    [
        words(&["print", &launchd_target(uid)]),
        words(&["bootout", &launchd_target(uid)]),
    ]
}

/// The request that shows whether systemd's user manager answers, and
/// makes it read unit files again.
pub(super) fn systemd_reload() -> Vec<String> {
    words(&["--user", "daemon-reload"])
}

/// The requests that start the timer now and at every login, and make a
/// timer that runs already take a changed unit.
pub(super) fn systemd_load() -> [Vec<String>; 2] {
    [
        words(&["--user", "enable", TIMER]),
        words(&["--user", "restart", TIMER]),
    ]
}

/// The request that stops the timer and takes it out of every login.
pub(super) fn systemd_unload() -> Vec<String> {
    words(&["--user", "disable", "--now", TIMER])
}

/// Send one request to `manager`.
///
/// # Errors
///
/// What went wrong, in one line: the program could not run, ended with a
/// failure (with what it wrote to stderr), or did not end in time.
pub(super) fn ask(ctx: &Context, manager: &Manager, request: &[String]) -> Result<(), String> {
    send(ctx, manager, request).map_err(Unmet::detail)
}

/// Offer launchd the job in `request` until it takes it, for at most
/// [`LAUNCHD_WAIT`]. launchd refuses a job while one of the same name is
/// still ending: after this command unloaded it, or after another did, as
/// `scribe summaries off` right before. Nothing tells that refusal from
/// another, so every refusal is offered again; a program that could not
/// run or did not end is not.
///
/// # Errors
///
/// The last answer, in one line, and that it was asked for that long.
pub(super) fn ask_launchd_to_load(
    ctx: &Context,
    manager: &Manager,
    request: &[String],
) -> Result<(), String> {
    let start = Instant::now();
    loop {
        match send(ctx, manager, request) {
            Ok(()) => return Ok(()),
            Err(Unmet::Broken(detail)) => return Err(detail),
            Err(Unmet::Refused(detail)) if start.elapsed() >= LAUNCHD_WAIT => {
                return Err(format!(
                    "{detail}; launchd was asked again for {}s",
                    LAUNCHD_WAIT.as_secs()
                ));
            }
            Err(Unmet::Refused(_)) => std::thread::sleep(LAUNCHD_STEP),
        }
    }
}

fn send(ctx: &Context, manager: &Manager, request: &[String]) -> Result<(), Unmet> {
    let mut command = Command::new(&manager.program);
    command
        .args(request)
        .env_clear()
        .envs(ctx.child_env(ENV))
        .env("PATH", PATH);
    let run = Run::new(command, DEADLINE)
        .stdout(Cap::truncate(KEPT))
        .stderr(Cap::truncate(KEPT));
    #[expect(
        clippy::disallowed_methods,
        reason = "the timer's one boundary to the service manager \
            (docs/design/worker/2_design.md §2); cw-supervise owns the group, deadline and sweep"
    )]
    let outcome = run.run();
    let name = name(&manager.program);
    let asked = request.join(" ");
    let outcome =
        outcome.map_err(|error| Unmet::Broken(format!("{name} could not run: {error}")))?;
    match &outcome.end {
        End::Exited(status) if status.success() => Ok(()),
        End::Exited(status) => Err(Unmet::Refused(format!(
            "{name} {asked} failed ({status}){}",
            quoted(&outcome.stderr.bytes)
        ))),
        End::Interrupted(signal) => Err(Unmet::Broken(format!(
            "{name} {asked} was interrupted by {}",
            signal.name()
        ))),
        End::TimedOut => Err(Unmet::Broken(format!(
            "{name} {asked} did not finish within {}s and was stopped",
            DEADLINE.as_secs()
        ))),
        End::OutputLimit => Err(Unmet::Broken(format!(
            "{name} {asked} wrote too much and was stopped"
        ))),
    }
}

/// The launchd name of this user's agent.
fn launchd_target(uid: u32) -> String {
    format!("gui/{uid}/{LABEL}")
}

fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

/// The program's file name, which is what a message calls it.
fn name(program: &Path) -> String {
    program.file_name().map_or_else(
        || program.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// `: <stderr>` on one line and at most [`QUOTED`] bytes of it, marked when
/// cut; empty when the program wrote nothing.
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
    format!(": {} [cut]", &line[..end])
}
