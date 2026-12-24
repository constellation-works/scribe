//! The launchd agent's file. On Linux no command writes it, so its text is
//! tested here (STD-04 R23); on macOS `plutil` reads it back as well.

use super::job;
use crate::app::session::timer::launchd::file;
use crate::app::session::timer::{Job, Unwritable};

/// Paths that would add a key, an argument or a program if they were
/// written as they are.
const HOSTILE: &[&str] = &[
    "a b",
    "it's",
    "say \"hi\"",
    "</string><string>/bin/sh</string><string>",
    "a&b;c",
    "<!-- x -->",
    "]]>",
    "%h %n $HOME `id`",
];

/// The text of every `<string>` in `file`, with the five entities undone.
fn strings(file: &str) -> Vec<String> {
    file.split("<string>")
        .skip(1)
        .map(|rest| {
            rest.split_once("</string>")
                .expect("a string that ends")
                .0
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&quot;", "\"")
                .replace("&apos;", "'")
                .replace("&amp;", "&")
        })
        .collect()
}

/// What the file must hold for `job`, in order: the label, the four
/// arguments, the `PATH`, the process type.
fn expected(job: &Job) -> Vec<String> {
    vec![
        String::from("works.constellation.scribe.work"),
        job.program.to_str().unwrap().to_owned(),
        String::from("--root"),
        job.root.to_str().unwrap().to_owned(),
        String::from("work"),
        format!(
            "{}:/usr/bin:/bin",
            job.launcher.as_ref().unwrap().to_str().unwrap()
        ),
        String::from("Background"),
    ]
}

#[test]
fn no_path_can_add_an_argument_a_key_or_a_program() {
    let plain = file(&job("plain")).unwrap();
    let keys = plain.matches("<key>").count();
    for hostile in HOSTILE {
        let job = job(hostile);
        let file = file(&job).unwrap();
        assert_eq!(strings(&file), expected(&job), "{hostile}");
        assert_eq!(file.matches("<key>").count(), keys, "{hostile}");
        assert_eq!(file.matches("<array>").count(), 2, "{hostile}");
    }
}

#[test]
fn the_agent_starts_the_worker_at_every_fifth_minute_and_not_at_load() {
    let file = file(&job("plain")).unwrap();
    let minutes: Vec<&str> = file
        .split("<key>Minute</key><integer>")
        .skip(1)
        .map(|rest| rest.split_once('<').unwrap().0)
        .collect();
    assert_eq!(
        minutes,
        [
            "0", "5", "10", "15", "20", "25", "30", "35", "40", "45", "50", "55"
        ]
    );
    assert!(
        file.contains("<key>RunAtLoad</key>\n    <false/>"),
        "{file}"
    );
    // Nothing restarts it between the starts, and nothing sets how a
    // signal is handled: the stop signal stays at its default.
    assert!(!file.contains("KeepAlive"), "{file}");
    for limits in ["SoftResourceLimits", "HardResourceLimits"] {
        assert!(
            file.contains(&format!(
                "<key>{limits}</key>\n    <dict>\n        <key>NumberOfProcesses</key>\n        \
                 <integer>2048</integer>"
            )),
            "{file}"
        );
    }
}

#[test]
fn a_path_no_file_can_carry_writes_nothing() {
    let mut newline = job("plain");
    newline.root = "/home/a\nb/.scribe".into();
    let mut relative = job("plain");
    relative.program = "bin/scribe".into();
    let mut colon = job("plain");
    colon.launcher = Some("/home/a:b/bin".into());
    for unwritable in [newline, relative, colon] {
        assert!(
            matches!(file(&unwritable), Err(Unwritable(_))),
            "{unwritable:?}"
        );
    }
    // Without a launcher the job looks in the system's folders only.
    let mut none = job("plain");
    none.launcher = None;
    assert_eq!(strings(&file(&none).unwrap())[5], "/usr/bin:/bin");
}

/// Apple's own reader gives back the paths that went in.
#[cfg(target_os = "macos")]
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test writes the file to a temporary folder and has plutil read it back"
)]
fn plutil_reads_back_the_paths_that_went_in() {
    let dir = tempfile::tempdir().unwrap();
    for (index, hostile) in HOSTILE.iter().enumerate() {
        let job = job(hostile);
        let path = dir.path().join(format!("{index}.plist"));
        std::fs::write(&path, file(&job).unwrap()).unwrap();
        let read = |key: &str| {
            let out = std::process::Command::new("/usr/bin/plutil")
                .args(["-extract", key, "raw", "-o", "-"])
                .arg(&path)
                .output()
                .unwrap();
            assert!(out.status.success(), "{hostile}: {key}: {out:?}");
            String::from_utf8(out.stdout).unwrap().trim_end().to_owned()
        };
        let expected = expected(&job);
        assert_eq!(read("ProgramArguments.0"), expected[1], "{hostile}");
        assert_eq!(read("ProgramArguments.1"), "--root", "{hostile}");
        assert_eq!(read("ProgramArguments.2"), expected[3], "{hostile}");
        assert_eq!(read("ProgramArguments.3"), "work", "{hostile}");
        assert_eq!(read("ProgramArguments"), "4", "{hostile}");
        assert_eq!(read("EnvironmentVariables.PATH"), expected[5], "{hostile}");
        // Of a dictionary plutil prints the keys: this one has only `PATH`.
        assert_eq!(read("EnvironmentVariables"), "PATH", "{hostile}");
        assert_eq!(read("Label"), expected[0], "{hostile}");
    }
}
