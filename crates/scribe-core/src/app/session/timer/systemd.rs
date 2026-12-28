//! The systemd user units: a service that runs the worker once and a timer
//! that starts it at every fifth minute (docs/design/worker/2_design.md
//! §2). `Persistent=true` starts it once after a time the machine was off
//! or asleep. The service carries the limits systemd enforces from outside
//! for the whole job: memory, tasks and run time (STD-03 R22).

use super::{Job, Unwritable, text};

/// The most memory the whole job may use.
const MEMORY_MAX: &str = "2G";

/// The most tasks the whole job may have.
const TASKS_MAX: u32 = 256;

/// The longest the job may run, in seconds: five minutes past the worker's
/// own 30-minute deadline, which is meant to end it first.
const RUNTIME_MAX_SECS: u32 = 35 * 60;

/// The service's file for `job`.
pub(in crate::app::session) fn service(job: &Job) -> Result<String, Unwritable> {
    let environment = job
        .environment()?
        .iter()
        .map(|(name, value)| {
            Ok(format!(
                "Environment={}\n",
                word(&format!("{name}={value}"))?
            ))
        })
        .collect::<Result<String, Unwritable>>()?;
    Ok(format!(
        "[Unit]\n\
         Description=Scribe summarises recorded chats\n\
         \n\
         [Service]\n\
         Type=exec\n\
         ExecStart={program} --root {root} summary run\n\
         {environment}\
         MemoryMax={MEMORY_MAX}\n\
         TasksMax={TASKS_MAX}\n\
         RuntimeMaxSec={RUNTIME_MAX_SECS}\n",
        program = word(text(&job.program)?)?,
        root = word(text(&job.root)?)?,
    ))
}

/// The program that a service's file runs: the first word of `ExecStart`.
/// `None` for a file this code did not write.
pub(in crate::app::session) fn program(file: &str) -> Option<String> {
    Some(started(file)?.0.replace("%%", "%"))
}

/// The store root that a service's file names: the word after `--root`.
/// `None` for a file this code did not write.
pub(in crate::app::session) fn root(file: &str) -> Option<String> {
    Some(started(file)?.1.replace("%%", "%"))
}

/// The program and the root of a service's `ExecStart`, each as written
/// between its quotes. No word holds a quote ([`word`]), so the first
/// `" --root "` is the one this code wrote.
fn started(file: &str) -> Option<(&str, &str)> {
    let line = file.lines().find(|line| line.starts_with("ExecStart="))?;
    let (program, rest) = line
        .strip_prefix("ExecStart=\"")?
        .split_once("\" --root \"")?;
    // An installed job from before the rename must still belong to its store.
    let root = rest
        .strip_suffix("\" summary run")
        .or_else(|| rest.strip_suffix("\" work"))?;
    Some((program, root))
}

/// The timer's file. It names nothing of the user's, so it is the same
/// for every job.
pub(in crate::app::session) fn timer() -> &'static str {
    "[Unit]\n\
     Description=Start Scribe's worker every five minutes\n\
     \n\
     [Timer]\n\
     OnCalendar=*:0/5\n\
     Persistent=true\n\
     \n\
     [Install]\n\
     WantedBy=timers.target\n"
}

/// `value` as one quoted word of a unit file. A `%` is doubled, so it
/// names no specifier. A quote, a backslash or a `$` would have to be
/// escaped in ways that differ between systemd versions, so a value that
/// holds one is refused: nothing is written rather than a line that might
/// run something else.
fn word(value: &str) -> Result<String, Unwritable> {
    if let Some(found) = value
        .chars()
        .find(|character| matches!(character, '"' | '\\' | '$' | '\''))
    {
        return Err(Unwritable(format!(
            "{value} holds {found}, which a systemd unit cannot carry safely"
        )));
    }
    Ok(format!("\"{}\"", value.replace('%', "%%")))
}
