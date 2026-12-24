//! Writing, loading and removing the job (docs/design/worker/2_design.md
//! §2). What a command may do is settled by reading alone, before it
//! writes its switch ([`plan`]); the files and the service manager come
//! after ([`Plan::carry_out`], [`remove`]). One user has one job. A job
//! that names another store which still exists is never taken over, and
//! only a job that names this store is ever removed.

use std::path::{Path, PathBuf};

use super::manage::{self, SERVICE, TIMER};
use super::{Found, Job, LABEL, Manager, Timer, Unwritable, launchd, systemd};
use crate::composition::Context;
use crate::runtime::error::CommandError;

/// The most bytes of a job file that are read back.
const FILE_LIMIT: u64 = 64 * 1024;

/// Which service manager's files and requests a job uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app::work) enum Kind {
    /// A launchd agent.
    Launchd,
    /// A systemd user service and timer.
    Systemd,
}

impl Kind {
    /// The service manager of this platform, where Scribe knows one.
    const fn here() -> Option<Self> {
        if cfg!(target_os = "macos") {
            Some(Self::Launchd)
        } else if cfg!(target_os = "linux") {
            Some(Self::Systemd)
        } else {
            None
        }
    }

    /// The job's files under `home`. The first names the store's root.
    fn files(self, home: &Path) -> Vec<PathBuf> {
        match self {
            Self::Launchd => vec![
                home.join("Library/LaunchAgents")
                    .join(format!("{LABEL}.plist")),
            ],
            Self::Systemd => {
                let units = home.join(".config/systemd/user");
                vec![units.join(SERVICE), units.join(TIMER)]
            }
        }
    }

    /// What the files hold for `job`, in the order of [`Kind::files`].
    fn texts(self, job: &Job) -> Result<Vec<String>, Unwritable> {
        Ok(match self {
            Self::Launchd => vec![launchd::file(job)?],
            Self::Systemd => vec![systemd::service(job)?, systemd::timer().to_owned()],
        })
    }

    /// The store root that the first file's text names.
    fn root(self, text: &str) -> Option<String> {
        match self {
            Self::Launchd => launchd::root(text),
            Self::Systemd => systemd::root(text),
        }
    }

    /// Have the service manager start the job in `files`, also when one
    /// of this name runs already.
    fn load(self, ctx: &Context, manager: &Manager, files: &[PathBuf]) -> Result<(), String> {
        match self {
            Self::Launchd => {
                let file = files[0].to_string_lossy();
                let [loaded, unload, load] = manage::launchd_load(uid(), &file);
                if manage::ask(ctx, manager, &loaded).is_ok() {
                    manage::ask(ctx, manager, &unload)?;
                }
                manage::ask(ctx, manager, &load)
            }
            Self::Systemd => {
                manage::ask(ctx, manager, &manage::systemd_reload())?;
                manage::systemd_load()
                    .iter()
                    .try_for_each(|request| manage::ask(ctx, manager, request))
            }
        }
    }

    /// Have the service manager stop the job and forget it.
    fn unload(self, ctx: &Context, manager: &Manager) -> Result<(), String> {
        match self {
            Self::Launchd => {
                let [loaded, unload] = manage::launchd_unload(uid());
                if manage::ask(ctx, manager, &loaded).is_ok() {
                    manage::ask(ctx, manager, &unload)?;
                }
                Ok(())
            }
            Self::Systemd => manage::ask(ctx, manager, &manage::systemd_unload()),
        }
    }

    /// Tell the service manager that the job's files are gone. A failure
    /// changes nothing: no file is left for it to read.
    fn forget(self, ctx: &Context, manager: &Manager) {
        if self == Self::Systemd {
            let _ = manage::ask(ctx, manager, &manage::systemd_reload());
        }
    }
}

/// What a command will do about the job once its own write is done.
#[derive(Debug)]
pub(in crate::app::work) enum Plan {
    /// Write these files and have this manager load them.
    Install {
        /// The manager.
        manager: Manager,
        /// Each file and its text.
        files: Vec<(PathBuf, String)>,
        kind: Kind,
    },
    /// Do nothing, and report this.
    Leave(Timer),
}

impl Plan {
    /// Write the files and load the job. A load that fails leaves no
    /// file behind: the job would otherwise start at the next login,
    /// after the command said that none runs.
    pub(in crate::app::work) fn carry_out(self, ctx: &Context) -> Timer {
        let (manager, files, kind) = match self {
            Self::Leave(timer) => return timer,
            Self::Install {
                manager,
                files,
                kind,
            } => (manager, files, kind),
        };
        let paths: Vec<PathBuf> = files.iter().map(|(path, _)| path.clone()).collect();
        let done = write(&files).and_then(|()| kind.load(ctx, &manager, &paths));
        match done {
            Ok(()) => Timer::Running,
            Err(detail) => {
                delete(&paths);
                kind.forget(ctx, &manager);
                Timer::NotLoaded(detail)
            }
        }
    }
}

/// Whose job the file at `path` is.
enum Named {
    /// No file, or one that names no store: nobody's.
    Nobody,
    /// It names the store at the root asked about.
    Ours,
    /// It names another store, which still exists.
    Other(PathBuf),
}

/// What `summaries on` or `update` will do about the job for `job`,
/// found by reading alone.
///
/// # Errors
///
/// [`CommandError::Usage`] when this scribe sits in its build folder
/// without a stand-in, or when a path of `job` cannot be written into a
/// job file: the command then changes nothing.
pub(in crate::app::work) fn plan(ctx: &Context, job: &Job) -> Result<Plan, CommandError> {
    let (Some(kind), Some(home)) = (Kind::here(), ctx.home()) else {
        return Ok(Plan::Leave(Timer::Unavailable(String::from(
            "Scribe installs a timer only on macOS and Linux, and where HOME names a folder",
        ))));
    };
    let manager = match super::find(ctx)? {
        Found::Manager(manager) => manager,
        Found::Unavailable(why) => return Ok(Plan::Leave(Timer::Unavailable(why))),
        Found::Refused(why) => return Err(CommandError::Usage(why)),
    };
    let texts = kind.texts(job).map_err(|Unwritable(why)| {
        CommandError::Usage(format!("no timer can be written: {why}"))
    })?;
    let paths = kind.files(home);
    if let Named::Other(root) = named(ctx, kind, &paths[0], &job.root) {
        return Ok(Plan::Leave(Timer::OtherStore(root)));
    }
    Ok(Plan::Install {
        manager,
        files: paths.into_iter().zip(texts).collect(),
        kind,
    })
}

/// Remove the job, when the one installed names the store at `root`.
/// Nothing here can fail the command that asked: its switch is written
/// already, and what could not be done is in the answer.
pub(in crate::app::work) fn remove(ctx: &Context, root: &Path) -> Timer {
    let (Some(kind), Some(home)) = (Kind::here(), ctx.home()) else {
        return Timer::Gone;
    };
    let paths = kind.files(home);
    if !matches!(named(ctx, kind, &paths[0], root), Named::Ours) {
        return Timer::Gone;
    }
    let unloaded = match super::find(ctx) {
        Ok(Found::Manager(manager)) => {
            let unloaded = kind.unload(ctx, &manager);
            delete(&paths);
            kind.forget(ctx, &manager);
            unloaded.map_err(|detail| (detail, true))
        }
        Ok(Found::Unavailable(why) | Found::Refused(why)) => {
            delete(&paths);
            Err((why, false))
        }
        Err(error) => {
            delete(&paths);
            Err((error.to_string(), false))
        }
    };
    match unloaded {
        Ok(()) => Timer::Gone,
        Err((detail, tried)) => Timer::NotUnloaded { detail, tried },
    }
}

/// Whether the job installed for this user names the store at `root`.
pub(in crate::app::work) fn ours(ctx: &Context, root: &Path) -> bool {
    let (Some(kind), Some(home)) = (Kind::here(), ctx.home()) else {
        return false;
    };
    matches!(named(ctx, kind, &kind.files(home)[0], root), Named::Ours)
}

fn named(ctx: &Context, kind: Kind, path: &Path, root: &Path) -> Named {
    let Some(named) = scribe_tools::fs::read_no_follow(path, FILE_LIMIT)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|text| kind.root(&text))
        .map(PathBuf::from)
    else {
        return Named::Nobody;
    };
    let physical = |path: &Path| ctx.physical(path).unwrap_or_else(|| path.to_path_buf());
    if physical(&named) == physical(root) {
        Named::Ours
    } else if scribe_tools::fs::metadata(&named).is_ok_and(|found| found.is_dir()) {
        Named::Other(named)
    } else {
        Named::Nobody
    }
}

/// Write each file, making the folders above it that are missing.
fn write(files: &[(PathBuf, String)]) -> Result<(), String> {
    for (path, text) in files {
        let failed = |error: &dyn std::fmt::Display| format!("{}: {error}", path.display());
        if let Some(folder) = path.parent() {
            make_folders(folder).map_err(|error| failed(&error))?;
        }
        cw_fs::write_atomic(path, text.as_bytes()).map_err(|error| failed(&error))?;
    }
    Ok(())
}

/// Make `folder` and every folder above it that is missing.
fn make_folders(folder: &Path) -> Result<(), cw_fs::Error> {
    let missing: Vec<&Path> = folder
        .ancestors()
        .take_while(|folder| scribe_tools::fs::metadata(folder).is_err())
        .collect();
    missing
        .into_iter()
        .rev()
        .try_for_each(cw_fs::create_private_dir)
}

/// Delete the job's files. One that is gone already is fine, and one that
/// cannot be deleted is found by the next `scribe status`.
fn delete(paths: &[PathBuf]) {
    for path in paths {
        let _ = cw_fs::remove(path);
    }
}

/// This user's id, which launchd names a session by.
fn uid() -> u32 {
    nix::unistd::getuid().as_raw()
}
