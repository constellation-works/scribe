//! The job that starts the worker (`scribe summary run`): a launchd agent on macOS, a systemd user
//! timer on Linux (docs/design/worker/2_design.md §2).
//!
//! This file decides which program loads and removes that job. A scribe
//! that still sits in the folder that built it never runs the real
//! `launchctl` or `systemctl`: a test, or a build someone starts by hand
//! from a source tree, must not load a job into the user's own session. It
//! runs the stand-in that `SCRIBE_SERVICE_MANAGER` names, and without one
//! it refuses. An installed scribe runs the platform's own program from a
//! fixed place. The variable names no program for it: where it is set, an
//! installed scribe manages no job at all, so the variable can only stop
//! one, and a copy of a built scribe in a test stays away from the real
//! program too. Nor does an installed scribe manage a job while `HOME` is
//! not the home folder the system has for its account: the job's files
//! would lie where the service manager does not look, and a test with a
//! temporary `HOME` that forgot the variable would reach the real
//! program.

mod install;
pub(super) mod launchd;
mod manage;
pub(super) mod systemd;

use serde::Serialize;
use std::path::{Path, PathBuf};

use crate::composition::{self, Context};
use crate::runtime::Machine;
use crate::runtime::error::CommandError;

pub use install::Plan as TimerPlan;
pub(in crate::app::session) use install::{Stands, stands};
pub(crate) use install::{plan, refresh_plan, remove};

/// Where the platform keeps the program that manages a user's jobs.
#[cfg(target_os = "macos")]
const PLACES: &[&str] = &["/bin/launchctl"];

/// Where the platform keeps the program that manages a user's jobs.
#[cfg(target_os = "linux")]
const PLACES: &[&str] = &["/usr/bin/systemctl", "/bin/systemctl"];

/// Where the platform keeps the program that manages a user's jobs: it has
/// none that Scribe uses.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
const PLACES: &[&str] = &[];

/// The label of the job, and the stem of its files: one job for each user.
pub(super) const LABEL: &str = "works.constellation.scribe.work";

/// The code of a job that is not there as this scribe writes it, or that
/// never ran.
pub(super) const MISSING: &str = "timer_missing";

/// What installs the job again, and loads it.
const INSTALL: &str = "run `scribe summary on` again";

/// Where systemd keeps one empty file, named as the account, for each
/// account whose services go on running after its last session ended.
const LINGER_DIR: &str = "/var/lib/systemd/linger";

/// What a user without a timer does instead.
const BY_HAND: &str = "run `scribe summary run` yourself, or from a scheduler of your own";

/// Where a background job looks for programs: the system's folders. A run
/// starts the provider's launcher by its recorded path, so the job needs
/// no folder of the user's on its `PATH`.
const SYSTEM_PATH: &str = "/usr/bin:/bin";

/// The program that loads and removes the job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Manager {
    /// Its full path.
    pub(super) program: PathBuf,
    /// Whether it is a stand-in and not the platform's own program.
    pub(super) stand_in: bool,
}

/// What this scribe may use to manage the job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Found {
    /// A program to run.
    Manager(Manager),
    /// This scribe manages no job here, and why: the machine has no
    /// service manager Scribe can use, or this is an installed scribe
    /// with the stand-in's variable set or a `HOME` that is not its
    /// account's. The worker still runs by hand or from any
    /// scheduler.
    Unavailable(String),
    /// This scribe sits in the folder that built it and no stand-in is
    /// named, or the one named is unusable: nothing is run, and why.
    Refused(String),
}

/// Why a job file cannot be written for a path: it holds something the
/// file's format cannot carry safely, so nothing is written rather than
/// something that might run another program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Unwritable(pub(super) String);

/// What the job runs: this scribe, on one store, with the folders and
/// files that were recorded for the provider's runs in its environment. A
/// background job starts with almost none of what a shell sets, so
/// `scribe summary on` records in the store what a run needs, and the
/// job's files are written from that record and this scribe's own path
/// alone: never from the environment of whoever runs a command (§2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Job {
    /// The full path of this scribe.
    pub(super) program: PathBuf,
    /// The store's root.
    pub(super) root: PathBuf,
    /// Each recorded variable's name and path, sorted by name.
    pub(super) paths: Vec<(String, String)>,
}

impl Job {
    /// The job for the store at `root`, run by this scribe, with the
    /// recorded `paths`.
    ///
    /// # Errors
    ///
    /// When the path of the running program cannot be read.
    pub(super) fn of(root: &Path, paths: &[(String, String)]) -> Result<Self, CommandError> {
        Ok(Self {
            program: composition::current_exe()?,
            root: root.to_path_buf(),
            paths: paths.to_vec(),
        })
    }

    /// The job's environment: the system's `PATH`, then each recorded
    /// name with its path. A name that is not a plain variable's, or a
    /// path no job file can carry, writes nothing.
    pub(super) fn environment(&self) -> Result<Vec<(&str, &str)>, Unwritable> {
        let mut all = vec![("PATH", SYSTEM_PATH)];
        for (name, path) in &self.paths {
            let plain = name.chars().enumerate().all(|(at, character)| {
                character == '_'
                    || character.is_ascii_uppercase()
                    || (at > 0 && character.is_ascii_digit())
            });
            if name.is_empty() || !plain || name == "PATH" {
                return Err(Unwritable(format!(
                    "{} is not the name of a variable a job may set",
                    name.escape_default()
                )));
            }
            let path = text(Path::new(path)).map_err(|Unwritable(why)| {
                Unwritable(format!("{name} is set to a path no job can carry: {why}"))
            })?;
            all.push((name, path));
        }
        Ok(all)
    }
}

/// What became of the job, for the command that asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Timer {
    /// It is loaded and starts the worker.
    Running,
    /// None is installed for this store: it was removed, or never there.
    Gone,
    /// This scribe manages no job here, and why. The worker still runs by
    /// hand.
    Unavailable(String),
    /// The user's one job names another store, at this root, which still
    /// exists: it is left alone and this store gets no timer.
    OtherStore(PathBuf),
    /// It could not be loaded, and why. No file of it is left.
    NotLoaded(String),
    /// Its files are removed, but the service manager did not unload it.
    /// It finds summaries off, does nothing, and ends with the user's
    /// session.
    NotUnloaded {
        /// Why.
        detail: String,
        /// Whether the service manager was asked and failed. Where this
        /// scribe may not ask it at all, nothing was tried.
        tried: bool,
    },
}

/// The timer's job as a command reports it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TimerState {
    /// `loaded` when this command had the service manager load the job,
    /// `installed` when its file is in place, `none` when there is none
    /// for this store, `differs` when the one in place is not what this
    /// scribe writes, and otherwise what stands in the way: `unavailable`,
    /// `other_store`, `not_loaded` or `not_unloaded`.
    pub state: &'static str,
    /// The stable code of what the user should know, or `None`.
    pub code: Option<&'static str>,
    /// What was found, in a sentence.
    pub detail: Option<String>,
    /// The step that helps, where Scribe knows one.
    pub fix: Option<String>,
    /// Whether the service manager was asked for something and failed:
    /// the command then ends as a failure, after its answer.
    #[serde(skip)]
    pub failed: bool,
}

impl TimerState {
    /// The job by reading alone: whether its file names this store.
    #[must_use]
    pub fn read(ctx: &Context) -> Self {
        Self::plain(if install::ours(ctx, ctx.store().root()) {
            "installed"
        } else {
            "none"
        })
    }

    const fn plain(state: &'static str) -> Self {
        Self {
            state,
            code: None,
            detail: None,
            fix: None,
            failed: false,
        }
    }

    fn wrong(state: &'static str, code: &'static str, detail: String, fix: &str) -> Self {
        Self {
            state,
            code: Some(code),
            detail: Some(detail),
            fix: Some(fix.to_owned()),
            failed: false,
        }
    }
}

impl From<Timer> for TimerState {
    fn from(timer: Timer) -> Self {
        match timer {
            Timer::Running => Self::plain("loaded"),
            Timer::Gone => Self::plain("none"),
            Timer::Unavailable(why) => {
                Self::wrong("unavailable", "timer_unavailable", why, BY_HAND)
            }
            Timer::OtherStore(root) => Self::wrong(
                "other_store",
                "timer_other_store",
                format!(
                    "this account's one timer runs the store at {}",
                    root.display()
                ),
                "turn summaries off in that store, then on again in this one; until then run \
                 `scribe summary run` for this store yourself",
            ),
            Timer::NotLoaded(detail) => Self {
                failed: true,
                ..Self::wrong(
                    "not_loaded",
                    "timer_not_loaded",
                    detail,
                    "run `scribe summary on` again, which loads the timer; where the service \
                     manager reports the same again, fix that first; until a timer is loaded, \
                     run `scribe summary run` yourself",
                )
            },
            Timer::NotUnloaded { detail, tried } => Self {
                failed: tried,
                ..Self::wrong(
                    "not_unloaded",
                    "timer_not_unloaded",
                    detail,
                    "nothing to do: the job finds summaries off, does nothing, and ends when \
                     you log out",
                )
            },
        }
    }
}

/// The job as the health check found it by reading (§7). `never_ran` is
/// the later of when summaries were turned on and when the worker's setup
/// was recorded, where the job is installed and no worker has ended a run
/// since, long after one should have.
pub(super) fn found(stands: Stands, never_ran: Option<time::OffsetDateTime>) -> TimerState {
    match (stands, never_ran) {
        (Stands::Installed, None) => TimerState::plain("installed"),
        (Stands::Installed, Some(since)) => TimerState::wrong(
            "installed",
            MISSING,
            format!(
                "the timer's job is installed, but no worker has ended a run since {:02}:{:02}Z \
                 on {}",
                since.to_offset(time::UtcOffset::UTC).hour(),
                since.to_offset(time::UtcOffset::UTC).minute(),
                since.to_offset(time::UtcOffset::UTC).date(),
            ),
            "run `scribe summary run` and read what it reports, then run `scribe summary on` \
             again, which loads the job",
        ),
        (Stands::Missing, _) => TimerState::wrong(
            "none",
            MISSING,
            String::from("summaries are on, and the timer's job is not installed"),
            INSTALL,
        ),
        (Stands::Differs, _) => TimerState::wrong(
            "differs",
            MISSING,
            String::from(
                "the timer's job is not the one this scribe writes: it runs another program, \
                 or was written by another version or for other folders",
            ),
            INSTALL,
        ),
        (Stands::OtherStore(root), _) => Timer::OtherStore(root).into(),
        (Stands::Unmanaged(why), _) => Timer::Unavailable(why).into(),
    }
}

/// Whether a job loaded here stops when the account's last session ends:
/// on Linux, where the account does not linger (§2). Found by reading
/// whether systemd's file for the account exists, never by asking
/// `loginctl`. `false` where it cannot be told. On macOS the agent always
/// stops at logout, which the design says and setup does not repeat.
#[must_use]
pub fn stops_at_logout() -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    nix::unistd::User::from_uid(nix::unistd::getuid())
        .ok()
        .flatten()
        .is_some_and(|account| !lingers(Path::new(LINGER_DIR), &account.name))
}

/// Whether `dir` holds the file that makes `account` linger. A name that
/// is no file name is no account's, and is taken as lingering: nothing is
/// said about what cannot be read.
pub(super) fn lingers(dir: &Path, account: &str) -> bool {
    if account.is_empty() || account.contains('/') || account.starts_with('.') {
        return true;
    }
    scribe_tools::fs::metadata(dir.join(account)).is_ok()
}

/// What this scribe may use to manage the job on `machine`.
///
/// # Errors
///
/// When the path of the running program cannot be read.
pub(super) fn find(machine: &dyn Machine) -> Result<Found, CommandError> {
    let program = composition::current_exe()?;
    let program = machine.physical(&program).unwrap_or(program);
    let physical = |path: &Path| machine.physical(path);
    let own_home = match (machine.home().and_then(physical), account_home()) {
        (Some(home), Some(account)) => Some(home) == physical(&account),
        _ => false,
    };
    Ok(choose(
        cfg!(debug_assertions) || built_in_place(&program),
        machine.service_manager_stand_in(),
        own_home,
        PLACES,
    ))
}

/// The rule itself. `in_place` is a scribe in the folder that built it,
/// `own_home` whether `HOME` is the home folder of this account, and
/// `places` are where the platform's own program may be.
pub(super) fn choose(
    in_place: bool,
    stand_in: Option<&Path>,
    own_home: bool,
    places: &[&str],
) -> Found {
    if in_place {
        return match stand_in {
            Some(path) if path.is_absolute() && is_file(path) => Found::Manager(Manager {
                program: path.to_path_buf(),
                stand_in: true,
            }),
            Some(path) => Found::Refused(format!(
                "SCRIBE_SERVICE_MANAGER names {}, which is not the full path of a file",
                path.display()
            )),
            None => Found::Refused(String::from(
                "this scribe sits in the folder that built it, and such a build loads no \
                 job; name a stand-in for the service manager in SCRIBE_SERVICE_MANAGER, \
                 or install scribe",
            )),
        };
    }
    if stand_in.is_some() {
        return Found::Unavailable(String::from(
            "SCRIBE_SERVICE_MANAGER is set, and an installed scribe manages no job while it is",
        ));
    }
    if !own_home {
        return Found::Unavailable(String::from(
            "HOME is not the home folder of this account, so the service manager would not \
             find a job written there",
        ));
    }
    places
        .iter()
        .map(Path::new)
        .find(|place| is_file(place))
        .map_or_else(
            || {
                Found::Unavailable(if places.is_empty() {
                    String::from("Scribe installs a timer only on macOS and Linux")
                } else {
                    format!("no service manager at {}", places.join(" or "))
                })
            },
            |place| {
                Found::Manager(Manager {
                    program: place.to_path_buf(),
                    stand_in: false,
                })
            },
        )
}

/// Whether `program` still sits where cargo built it: in a profile folder
/// (`target/debug`, `target/release`), which holds `deps` and
/// `.fingerprint`, or in that folder's `deps`, where test binaries are.
pub(super) fn built_in_place(program: &Path) -> bool {
    let Some(folder) = program.parent() else {
        return false;
    };
    let profile =
        |folder: &Path| is_dir(&folder.join(".fingerprint")) && is_dir(&folder.join("deps"));
    profile(folder)
        || (folder.file_name().is_some_and(|name| name == "deps")
            && folder.parent().is_some_and(profile))
}

/// The home folder the system has for the account this process runs as:
/// `None` for an account without an entry.
fn account_home() -> Option<PathBuf> {
    nix::unistd::User::from_uid(nix::unistd::getuid())
        .ok()
        .flatten()
        .map(|account| account.dir)
}

fn is_file(path: &Path) -> bool {
    scribe_tools::fs::metadata(path).is_ok_and(|found| found.is_file())
}

fn is_dir(path: &Path) -> bool {
    scribe_tools::fs::metadata(path).is_ok_and(|found| found.is_dir())
}

/// `path` as text a job file can carry: absolute, UTF-8, and free of
/// control characters, which neither format can hold.
pub(super) fn text(path: &Path) -> Result<&str, Unwritable> {
    let text = path
        .to_str()
        .ok_or_else(|| Unwritable(format!("{} is not UTF-8", path.display())))?;
    if !path.is_absolute() {
        return Err(Unwritable(format!("{text} is not a full path")));
    }
    if text.chars().any(char::is_control) {
        return Err(Unwritable(format!(
            "{} holds a control character",
            text.escape_default()
        )));
    }
    Ok(text)
}
