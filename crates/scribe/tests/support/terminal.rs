//! The binary at a terminal of its own, for what it does only there: a
//! prompt, the terminal's echo, and the keys that signal.
//!
//! `script` gives the child a pseudo-terminal as its controlling terminal
//! (it is part of macOS and of util-linux), and copies between that and
//! the test's pipes. A small `sh` runs the binary there and then prints
//! how the terminal is set, so a test sees what the binary left behind.

use std::io::{Read as _, Write as _};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::{BIN, ChildGuard, Fixture, SERVICE_MANAGER};

/// How long a test waits for the terminal to show something.
const PATIENCE: Duration = Duration::from_secs(60);

/// What the shell prints once everything is over.
const FINISHED: &str = "terminal-finished";

/// A shell line running at a terminal, what it has shown so far, and a way
/// to type.
pub struct Terminal {
    child: ChildGuard,
    keys: Option<ChildStdin>,
    shown: Arc<Mutex<Vec<u8>>>,
    reader: Option<JoinHandle<()>>,
}

impl Terminal {
    /// Run `line` at a terminal, in `fx`'s hermetic environment. `$SCRIBE`
    /// is the binary under test. After the line the shell prints
    /// `exit=<its status>` and the terminal's settings.
    ///
    /// The shell only notes Ctrl-C, so it lives on to report after the
    /// binary was ended by it; a handler, unlike ignoring, is not passed
    /// on to the binary.
    pub fn start(fx: &Fixture, line: &str) -> Self {
        let shell = format!(
            "echo \"shell=$$\"; trap : INT; {line}; echo \"exit=$?\"; stty -a; echo {FINISHED}"
        );
        let mut command = Command::new("script");
        if cfg!(target_os = "macos") {
            command.args(["-q", "/dev/null", "/bin/sh", "-c", &shell]);
        } else {
            command.args(["-qec", &shell, "/dev/null"]);
        }
        command
            .env_clear()
            .env("HOME", fx.home())
            .env("SCRIBE_ROOT", fx.root())
            .env(SERVICE_MANAGER, fx.service_manager())
            .env("SCRIBE", BIN)
            .env("SHELL", "/bin/sh")
            .env("PATH", "/usr/bin:/bin")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command
            .spawn()
            .expect("`script` gives the test its terminal: it is part of macOS and util-linux");
        let keys = child.stdin.take();
        let mut output = child.stdout.take().expect("piped");
        let shown = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&shown);
        let reader = std::thread::spawn(move || {
            let mut part = [0_u8; 4096];
            while let Ok(count) = output.read(&mut part) {
                if count == 0 {
                    break;
                }
                seen.lock().unwrap().extend_from_slice(&part[..count]);
            }
        });
        Self {
            child: ChildGuard::new(child),
            keys,
            shown,
            reader: Some(reader),
        }
    }

    /// What the terminal has shown so far, without its carriage returns.
    pub fn shown(&self) -> String {
        String::from_utf8_lossy(&self.shown.lock().unwrap()).replace('\r', "")
    }

    /// Wait until the terminal has shown `text`.
    pub fn wait_for(&self, text: &str) {
        let start = Instant::now();
        while !self.shown().contains(text) {
            assert!(
                start.elapsed() < PATIENCE,
                "the terminal never showed {text:?}; it showed:\n{}",
                self.shown()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Whether the terminal shows `text` before `patience` is over.
    pub fn shows_within(&self, text: &str, patience: Duration) -> bool {
        let start = Instant::now();
        while !self.shown().contains(text) {
            if start.elapsed() >= patience {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }

    /// Whether the shell has reported: the binary ended within `patience`.
    pub fn ends_within(&self, patience: Duration) -> bool {
        self.shows_within(FINISHED, patience)
    }

    /// The process the shell started and is waiting for: the binary.
    pub fn program(&self) -> u32 {
        self.wait_for("shell=");
        let shown = self.shown();
        let shell = shown
            .lines()
            .find_map(|line| line.strip_prefix("shell="))
            .expect("the shell says its id first")
            .trim()
            .to_owned();
        let start = Instant::now();
        loop {
            let found = Command::new("pgrep").args(["-P", &shell]).output().unwrap();
            let text = String::from_utf8_lossy(&found.stdout);
            if let Some(id) = text
                .lines()
                .next()
                .and_then(|line| line.trim().parse().ok())
            {
                return id;
            }
            assert!(start.elapsed() < PATIENCE, "the shell started no program");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Send the binary `signal` (`TERM`, `HUP`), as another process would.
    pub fn signal(&self, signal: &str) {
        let done = Command::new("kill")
            .args([&format!("-{signal}"), &self.program().to_string()])
            .status()
            .unwrap();
        assert!(done.success(), "kill -{signal}");
    }

    /// Whether the binary is stopped, as Ctrl-Z stops a program.
    pub fn stopped(&self) -> bool {
        let state = Command::new("ps")
            .args(["-o", "stat=", "-p", &self.program().to_string()])
            .output()
            .unwrap();
        String::from_utf8_lossy(&state.stdout).contains('T')
    }

    /// Type `keys`.
    pub fn send(&mut self, keys: &[u8]) {
        let pipe = self.keys.as_mut().expect("the terminal is open");
        pipe.write_all(keys).unwrap();
        pipe.flush().unwrap();
    }

    /// Wait for the shell to report and end, and return all it showed.
    pub fn finish(mut self) -> Shown {
        self.wait_for(FINISHED);
        drop(self.keys.take());
        let _ = self.child.child().wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        Shown(self.shown())
    }
}

/// Everything a terminal showed, the shell's report at its end.
pub struct Shown(pub String);

impl Shown {
    /// The status the binary ended with, as the shell saw it: 128 and the
    /// signal's number for one a signal ended.
    pub fn exit(&self) -> i32 {
        self.0
            .lines()
            .find_map(|line| line.strip_prefix("exit="))
            .expect("the shell reports the status")
            .trim()
            .parse()
            .unwrap()
    }

    /// Whether the terminal shows what is typed, after the binary ended.
    pub fn echo_is_on(&self) -> bool {
        let report = self.0.split("exit=").nth(1).expect("the shell reports");
        let words: Vec<&str> = report
            .split(|ch: char| ch.is_whitespace() || ch == ';')
            .collect();
        assert!(
            words.contains(&"echo") || words.contains(&"-echo"),
            "stty names the echo: {report}"
        );
        words.contains(&"echo")
    }
}
