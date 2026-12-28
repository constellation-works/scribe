//! Writing, loading and removing the job (docs/design/worker/2_design.md
//! §2). What a command may do is settled by reading alone, before it
//! writes its switch ([`plan`]); the files and the service manager come
//! after ([`Plan::carry_out`], [`remove`]). One user has one job. A job
//! that names another store which still exists is never taken over, and
//! only a job that names this store is ever removed.

use std::path::{Path, PathBuf};

use super::manage::{self, SERVICE, TIMER};
use super::{Found, Job, LABEL, Manager, Timer, TimerState, Unwritable, launchd, systemd};
use crate::composition::Context;
use crate::runtime::Machine;
use crate::runtime::error::CommandError;

/// A job file is the owner's alone.
const FILE_MODE: u32 = 0o600;

/// The most bytes of a job file that are read back.
const FILE_LIMIT: u64 = 64 * 1024;

/// Why no job has a place here.
const NO_PLACE: &str =
    "Scribe installs a timer only on macOS and Linux, and where HOME names a folder";

/// Which service manager's files and requests a job uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app::session) enum Kind {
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

    /// The program that the first file's text runs.
    fn program(self, text: &str) -> Option<String> {
        match self {
            Self::Launchd => launchd::program(text),
            Self::Systemd => systemd::program(text),
        }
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
    fn load(self, ctx: &Context, manager: &Manager, files: &[PathBuf]) -> Result<(), Failed> {
        match self {
            Self::Launchd => {
                let file = files[0].to_string_lossy();
                let [loaded, unload, load] = manage::launchd_load(uid(), &file);
                // An unloading that launchd refuses does not end the load:
                // the job may be one that is ending already, unloaded by
                // another command, and then launchd takes the new one
                // within the wait.
                let unloaded = if manage::ask(ctx, manager, &loaded).is_ok() {
                    manage::ask(ctx, manager, &unload)
                } else {
                    Ok(())
                };
                manage::ask_launchd_to_load(ctx, manager, &load).map_err(|detail| {
                    Failed::early(match unloaded {
                        Ok(()) => detail,
                        Err(unload) => format!("{unload}; {detail}"),
                    })
                })
            }
            Self::Systemd => {
                manage::ask(ctx, manager, &manage::systemd_reload()).map_err(Failed::early)?;
                // From its first request on, the job may stand among those
                // that systemd starts at every login.
                manage::systemd_load()
                    .iter()
                    .try_for_each(|request| manage::ask(ctx, manager, request))
                    .map_err(|detail| Failed {
                        detail,
                        enabled: true,
                    })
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

/// A job that was not written or not loaded.
struct Failed {
    /// What went wrong, in one line.
    detail: String,
    /// Whether the service manager was asked to start the job at every
    /// login before that, which it then has to take back.
    enabled: bool,
}

impl Failed {
    /// A failure before the service manager was asked to start the job
    /// at every login.
    fn early(detail: String) -> Self {
        Self {
            detail,
            enabled: false,
        }
    }
}

/// What a command will do about the job once its own write is done.
#[derive(Debug)]
pub struct Plan(Planned);

impl Plan {
    /// Write the files and load the job, and say what became of it. A load
    /// that fails leaves none of the files it wrote behind: the job would
    /// otherwise start at the next login, after the command said that none
    /// runs.
    #[must_use]
    pub fn carry_out(self, ctx: &Context) -> TimerState {
        self.0.carry_out(ctx).into()
    }
}

/// What a [`Plan`] holds.
#[derive(Debug)]
enum Planned {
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

impl Planned {
    fn carry_out(self, ctx: &Context) -> Timer {
        let (manager, files, kind) = match self {
            Self::Leave(timer) => return timer,
            Self::Install {
                manager,
                files,
                kind,
            } => (manager, files, kind),
        };
        let paths: Vec<PathBuf> = files.iter().map(|(path, _)| path.clone()).collect();
        let mut written = Vec::new();
        let done = write(&files, &mut written)
            .map_err(Failed::early)
            .and_then(|()| kind.load(ctx, &manager, &paths));
        match done {
            Ok(()) => Timer::Running,
            Err(failed) => {
                if failed.enabled {
                    // While the unit's file is still there: systemd takes
                    // its own link for the unit away only then. A failure
                    // here changes nothing of what the command says.
                    let _ = kind.unload(ctx, &manager);
                }
                // Only what this command wrote. A link that lies where a
                // file belongs was refused before a byte was written, and
                // is the user's.
                delete(&written);
                kind.forget(ctx, &manager);
                Timer::NotLoaded(failed.detail)
            }
        }
    }
}

/// How the job installed for this user stands against the one this scribe
/// writes for a store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app::session) enum Stands {
    /// This scribe manages no job here, and why: the machine has no
    /// service manager it may use. The worker is run by hand, so no job
    /// is missed.
    Unmanaged(String),
    /// Every file of the job is, byte for byte, what this scribe writes
    /// from the record, with the program and the root as the file spells
    /// them where they lead to this scribe and this store ([`spelled`]).
    Installed,
    /// No file of the job is there.
    Missing,
    /// A file is there and is not what this scribe writes from the
    /// record: it runs another program or another shape of the job, or
    /// names a store that is gone.
    Differs,
    /// The user's one job runs the store at this root, which exists.
    OtherStore(PathBuf),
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

/// What `summary on` will do about the job of `ctx`'s store, found by
/// reading alone. The job is written from `paths`, which the command is
/// about to record, and this scribe's own path.
///
/// # Errors
///
/// [`CommandError::Usage`] when this scribe sits in its build folder
/// without a stand-in, or when a path of the job cannot be written into a
/// job file: the command then changes nothing.
pub(crate) fn plan(ctx: &Context, paths: &[(String, String)]) -> Result<Plan, CommandError> {
    planned(ctx, &Job::of(ctx.store().root(), paths)?).map(Plan)
}

fn planned(ctx: &Context, job: &Job) -> Result<Planned, CommandError> {
    // Before anything else: what is recorded must fit a job file on every
    // machine, also where no job is written now.
    let unwritable =
        |Unwritable(why)| CommandError::Usage(format!("no timer can be written: {why}"));
    job.environment().map_err(unwritable)?;
    let (Some(kind), Some(home)) = (Kind::here(), ctx.home()) else {
        return Ok(Planned::Leave(Timer::Unavailable(String::from(NO_PLACE))));
    };
    let manager = match super::find(ctx)? {
        Found::Manager(manager) => manager,
        Found::Unavailable(why) => return Ok(Planned::Leave(Timer::Unavailable(why))),
        Found::Refused(why) => return Err(CommandError::Usage(why)),
    };
    let paths = kind.files(home);
    let texts = kind
        .texts(&spelled(ctx, kind, &paths[0], job))
        .map_err(unwritable)?;
    if let Named::Other(root) = named(ctx, kind, &paths[0], &job.root) {
        return Ok(Planned::Leave(Timer::OtherStore(root)));
    }
    Ok(Planned::Install {
        manager,
        files: paths.into_iter().zip(texts).collect(),
        kind,
    })
}

/// What will write and load the job again, where the one installed for the
/// store of `ctx` is not, byte for byte, what this scribe writes from
/// `paths`. Found by reading alone. `None` when there is nothing to do: the
/// job is as this scribe writes it, there is none, it is another store's, or
/// this scribe may manage none here. A job is never installed where there is
/// none.
///
/// Carrying the plan out replaces the job that runs, so a worker in a run is
/// ended by it (§2): there is a plan only for a job that differs.
pub(crate) fn refresh_plan(ctx: &Context, paths: &[(String, String)]) -> Option<Plan> {
    let root = ctx.store().root();
    if stands(ctx, root, paths) != Stands::Differs || !ours(ctx, root) {
        return None;
    }
    let job = Job::of(root, paths).ok()?;
    match planned(ctx, &job) {
        Ok(planned @ Planned::Install { .. }) => Some(Plan(planned)),
        Ok(Planned::Leave(_)) | Err(_) => None,
    }
}

/// Remove the job, when the one installed names the store of `ctx`, and
/// say what became of it. Nothing here can fail the command that asked:
/// its switch is written already, and what could not be done is in the
/// answer.
pub(crate) fn remove(ctx: &Context) -> TimerState {
    removed(ctx, ctx.store().root()).into()
}

fn removed(ctx: &Context, root: &Path) -> Timer {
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
pub(in crate::app::session) fn ours(ctx: &Context, root: &Path) -> bool {
    let (Some(kind), Some(home)) = (Kind::here(), ctx.home()) else {
        return false;
    };
    matches!(named(ctx, kind, &kind.files(home)[0], root), Named::Ours)
}

/// How the installed job stands against the one this scribe writes for
/// the store at `root` from the recorded `paths`. Found by reading the
/// job's files alone: the service manager is never asked, so whether it
/// has loaded them is not known here.
pub(in crate::app::session) fn stands(
    machine: &dyn Machine,
    root: &Path,
    paths: &[(String, String)],
) -> Stands {
    let (Some(kind), Some(home)) = (Kind::here(), machine.home()) else {
        return Stands::Unmanaged(String::from(NO_PLACE));
    };
    match super::find(machine) {
        Ok(Found::Manager(_)) => {}
        Ok(Found::Unavailable(why) | Found::Refused(why)) => return Stands::Unmanaged(why),
        Err(error) => return Stands::Unmanaged(error.to_string()),
    }
    let files = kind.files(home);
    if let Named::Other(other) = named(machine, kind, &files[0], root) {
        return Stands::OtherStore(other);
    }
    let found: Vec<_> = files
        .iter()
        .map(|path| scribe_tools::fs::read_no_follow(path, FILE_LIMIT).ok())
        .collect();
    if found.iter().all(Option::is_none) {
        return Stands::Missing;
    }
    let written = Job::of(root, paths)
        .ok()
        .and_then(|job| kind.texts(&spelled(machine, kind, &files[0], &job)).ok());
    let same = written.is_some_and(|texts| {
        found
            .iter()
            .zip(texts)
            .all(|(found, text)| found.as_deref() == Some(text.as_bytes()))
    });
    if same {
        Stands::Installed
    } else {
        Stands::Differs
    }
}

/// `job` as the job file at `path` spells it. Where the program that the
/// file runs is this scribe's own file under another name, or the root it
/// names this store's own folder, the file's spelling stands: a scribe
/// found through a link is the same scribe, and the link is what still
/// leads to it once an update has moved the file behind it. A name that
/// leads elsewhere, or to nothing, or that is not a full path, is not
/// taken, so such a file differs.
/// Everything else of the job stays as this scribe writes it.
fn spelled(machine: &dyn Machine, kind: Kind, path: &Path, job: &Job) -> Job {
    let mut job = job.clone();
    let Some(text) = scribe_tools::fs::read_no_follow(path, FILE_LIMIT)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
    else {
        return job;
    };
    let same = |named: Option<String>, own: &Path| {
        let named = absolute(named?)?;
        let leads = machine.physical(&named)?;
        (machine.physical(own) == Some(leads)).then_some(named)
    };
    if let Some(program) = same(kind.program(&text), &job.program) {
        job.program = program;
    }
    if let Some(root) = same(kind.root(&text), &job.root) {
        job.root = root;
    }
    job
}

/// A name from a job's file as a path, where it is a full one. A relative
/// name would lead wherever the command happens to run, so it names
/// nothing.
fn absolute(named: String) -> Option<PathBuf> {
    let named = PathBuf::from(named);
    named.is_absolute().then_some(named)
}

fn named(machine: &dyn Machine, kind: Kind, path: &Path, root: &Path) -> Named {
    let Some(named) = scribe_tools::fs::read_no_follow(path, FILE_LIMIT)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|text| kind.root(&text))
        .and_then(absolute)
    else {
        return Named::Nobody;
    };
    let physical = |path: &Path| machine.physical(path).unwrap_or_else(|| path.to_path_buf());
    if physical(&named) == physical(root) {
        Named::Ours
    } else if scribe_tools::fs::metadata(&named).is_ok_and(|found| found.is_dir()) {
        Named::Other(named)
    } else {
        Named::Nobody
    }
}

/// Write each file for the owner alone, making the folders above it that
/// are missing, and add each one written to `written`. A link where a file
/// belongs is refused, and the files after it are not tried.
fn write(files: &[(PathBuf, String)], written: &mut Vec<PathBuf>) -> Result<(), String> {
    files.iter().try_for_each(|(path, text)| {
        scribe_tools::fs::write_file(path, text.as_bytes(), FILE_MODE)
            .map_err(|error| format!("{} could not be written: {error}", path.display()))?;
        written.push(path.clone());
        Ok(())
    })
}

/// Delete the job's files. One that is gone already is fine, and one that
/// cannot be deleted is found by the next `scribe status`.
fn delete(paths: &[PathBuf]) {
    for path in paths {
        let _ = scribe_tools::fs::remove_file(path);
    }
}

/// This user's id, which launchd names a session by.
fn uid() -> u32 {
    nix::unistd::getuid().as_raw()
}
