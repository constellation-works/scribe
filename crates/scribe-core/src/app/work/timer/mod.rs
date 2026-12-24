//! The job that starts the worker: a launchd agent on macOS, a systemd user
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
//! program too.
#![expect(
    dead_code,
    reason = "the change that installs the job is the first caller; the rule comes first"
)]

pub(super) mod launchd;
pub(super) mod systemd;

use std::path::{Path, PathBuf};

use crate::composition::{self, Context};
use crate::runtime::error::CommandError;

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

/// Where a background job looks for programs besides the launcher's own
/// folder: the system's, which every confined run needs anyway.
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
    /// service manager Scribe can use, or the stand-in's variable is set
    /// for an installed scribe. The worker still runs by hand or from any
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

/// What the job runs: this scribe, on one store, with the folder of the
/// provider's launcher on its `PATH`. A background job starts with a
/// shorter `PATH` than a shell, so setup records where the launcher is;
/// each run still resolves the program behind it again (§2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Job {
    /// The full path of this scribe.
    pub(super) program: PathBuf,
    /// The store's root.
    pub(super) root: PathBuf,
    /// The folder of the provider's launcher, when one was found.
    pub(super) launcher: Option<PathBuf>,
}

impl Job {
    /// The `PATH` the job runs with.
    fn path(&self) -> Result<String, Unwritable> {
        let Some(launcher) = &self.launcher else {
            return Ok(String::from(SYSTEM_PATH));
        };
        let launcher = text(launcher)?;
        if launcher.contains(':') {
            return Err(Unwritable(format!(
                "{launcher} holds a colon, which no PATH can carry"
            )));
        }
        Ok(format!("{launcher}:{SYSTEM_PATH}"))
    }
}

/// What `ctx`'s scribe may use to manage the job.
///
/// # Errors
///
/// When the path of the running program cannot be read.
pub(super) fn find(ctx: &Context) -> Result<Found, CommandError> {
    let program = composition::current_exe()?;
    let program = ctx.physical(&program).unwrap_or(program);
    Ok(choose(
        cfg!(debug_assertions) || built_in_place(&program),
        ctx.service_manager_stand_in(),
        PLACES,
    ))
}

/// The rule itself. `in_place` is a scribe in the folder that built it;
/// `places` are where the platform's own program may be.
pub(super) fn choose(in_place: bool, stand_in: Option<&Path>, places: &[&str]) -> Found {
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
