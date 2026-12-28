//! The launchd agent: a property list in `~/Library/LaunchAgents`
//! (docs/design/worker/2_design.md §2). `StartCalendarInterval` starts the
//! worker at every fifth minute and, after sleep, once for all the starts
//! that were missed. launchd gives the job no time limit and macOS
//! refuses a memory limit, so the worker's own deadline is what ends it.
//! The process limit counts all of the user's processes, not this job's:
//! a coarse brake (STD-03 R22, in part).

use super::{Job, LABEL, Unwritable, text};

/// The most processes the user may have while the job starts another.
const PROCESSES: u32 = 2048;

/// The agent's file for `job`. Every value is escaped as XML text, so no
/// path can add a key, an argument or a program.
pub(in crate::app::session) fn file(job: &Job) -> Result<String, Unwritable> {
    let arguments = [
        text(&job.program)?,
        "--root",
        text(&job.root)?,
        "summary",
        "run",
    ];
    let arguments: String = arguments
        .iter()
        .map(|argument| format!("        <string>{}</string>\n", escaped(argument)))
        .collect();
    let environment: String = job
        .environment()?
        .iter()
        .map(|(name, value)| {
            format!(
                "        <key>{}</key>\n        <string>{}</string>\n",
                escaped(name),
                escaped(value)
            )
        })
        .collect();
    let minutes: String = (0..60)
        .step_by(5)
        .map(|minute| {
            format!("        <dict><key>Minute</key><integer>{minute}</integer></dict>\n")
        })
        .collect();
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
         \x20   <key>Label</key>\n\
         \x20   <string>{LABEL}</string>\n\
         \x20   <key>ProgramArguments</key>\n\
         \x20   <array>\n\
         {arguments}\
         \x20   </array>\n\
         \x20   <key>EnvironmentVariables</key>\n\
         \x20   <dict>\n\
         {environment}\
         \x20   </dict>\n\
         \x20   <key>StartCalendarInterval</key>\n\
         \x20   <array>\n\
         {minutes}\
         \x20   </array>\n\
         \x20   <key>SoftResourceLimits</key>\n\
         \x20   <dict>\n\
         \x20       <key>NumberOfProcesses</key>\n\
         \x20       <integer>{PROCESSES}</integer>\n\
         \x20   </dict>\n\
         \x20   <key>HardResourceLimits</key>\n\
         \x20   <dict>\n\
         \x20       <key>NumberOfProcesses</key>\n\
         \x20       <integer>{PROCESSES}</integer>\n\
         \x20   </dict>\n\
         \x20   <key>ProcessType</key>\n\
         \x20   <string>Background</string>\n\
         \x20   <key>RunAtLoad</key>\n\
         \x20   <false/>\n\
         </dict>\n\
         </plist>\n"
    ))
}

/// The program that an agent's file runs: its first argument. `None` for a
/// file this code did not write.
pub(in crate::app::session) fn program(file: &str) -> Option<String> {
    let (_, rest) = file.split_once("<key>ProgramArguments</key>")?;
    first_string(rest)
}

/// The store root that an agent's file names: the argument after `--root`.
/// `None` for a file this code did not write.
pub(in crate::app::session) fn root(file: &str) -> Option<String> {
    let (_, rest) = file.split_once("<string>--root</string>")?;
    first_string(rest)
}

/// The text of the first `<string>` in `rest`, as it was before
/// [`escaped`].
fn first_string(rest: &str) -> Option<String> {
    let (_, rest) = rest.split_once("<string>")?;
    let (value, _) = rest.split_once("</string>")?;
    Some(
        value
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&amp;", "&"),
    )
}

/// `value` as XML character data.
fn escaped(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}
