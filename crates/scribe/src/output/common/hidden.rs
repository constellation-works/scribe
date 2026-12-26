//! Reading one line at a terminal without showing it: the prompt for
//! Scribe's own sign-in (docs/design/worker/2_design.md §4). Part of the
//! console boundary: [`super::console::ask_hidden`] is its one caller.
//!
//! While the line is read the terminal's echo is off. It comes back after
//! an answer, the end of input, an error and a panic, and also when the
//! process is ended by Ctrl-C, SIGTERM, SIGHUP or SIGQUIT: those are
//! blocked for the length of the read, and one thread waits for them,
//! restores the terminal and then lets the signal end the process as it
//! would have. No handler is installed and no disposition changes. Nothing
//! restores the echo after SIGKILL or a stop from outside.
//!
//! The prompt needs a process with no other thread: a thread started
//! before it has these signals open, takes one first and ends the process
//! with the echo off. Scribe starts none before it asks.
//!
//! Once the read is over the thread never sets the terminal again: it only
//! passes on a signal it took, which then acts as it would without the
//! thread. So the prompt ends whatever signals were ignored when it began,
//! also where the signal that wakes the thread never arrives.

use nix::sys::signal::{SigSet, SigmaskHow, Signal, kill, raise};
use nix::sys::termios::{
    LocalFlags, SetArg, SpecialCharacterIndices, Termios, tcgetattr, tcsetattr,
};
use nix::unistd::{Pid, read};
use std::io;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The most bytes one line may have. A terminal gives no longer one.
const LINE_CAP: usize = 4096;

/// How long more input is waited for after the first line, in tenths of a
/// second: a token copied from a wrapped terminal line arrives as two
/// lines, and the first half alone has a token's form.
const SETTLE_TENTHS: u8 = 2;

/// How long the end of the prompt waits for its thread to end. The thread
/// ends at once where its wake-up arrives. macOS discards a signal that is
/// ignored, also while it is blocked, so there the thread stays, and does
/// no more than pass a signal on.
const THREAD_END: Duration = Duration::from_millis(100);

/// The terminal with its echo off, and the thread that brings it back if
/// a signal ends the process. Dropping it tells the thread that the read
/// is over, after which the thread never sets the terminal, wakes and
/// joins it, restores the terminal, and only then restores the signal
/// mask: nothing sets the terminal after the drop, and nothing after the
/// prompt inherits a blocked signal.
struct Quiet {
    /// The terminal's settings as they were.
    saved: Termios,
    /// The settings while the line is read.
    hidden: Termios,
    /// The signal mask as it was.
    mask: SigSet,
    /// Set once the read is over. The thread sets the terminal only while
    /// it holds this and finds it unset, so never after the drop set it.
    done: Arc<Mutex<bool>>,
    /// The waiting thread, once it runs.
    watcher: Option<JoinHandle<()>>,
    /// Ends the prompt's line where no Enter did.
    end_line: fn(),
}

impl Quiet {
    /// Block the signals, start the thread that waits for them and switch
    /// the echo off. Typed-ahead input is discarded with the switch.
    fn begin(end_line: fn()) -> io::Result<Self> {
        let stdin = io::stdin();
        let saved = tcgetattr(&stdin)?;
        let hidden = hidden(&saved);
        let signals = watched();
        let mask = signals.thread_swap_mask(SigmaskHow::SIG_BLOCK)?;
        let mut quiet = Self {
            saved,
            hidden,
            mask,
            done: Arc::new(Mutex::new(false)),
            watcher: None,
            end_line,
        };
        let (saved, hidden, done) = (
            quiet.saved.clone(),
            quiet.hidden.clone(),
            Arc::clone(&quiet.done),
        );
        // Started with the signals blocked, so it inherits the mask.
        quiet.watcher = Some(
            std::thread::Builder::new()
                .name(String::from("prompt-signals"))
                .spawn(move || watch(&signals, &saved, &hidden, &done, end_line))?,
        );
        tcsetattr(&stdin, SetArg::TCSAFLUSH, &quiet.hidden)?;
        Ok(quiet)
    }

    /// One line from the terminal, with its line end where the terminal
    /// gave one. `None` when more came with it or within [`SETTLE_TENTHS`]
    /// after it: nothing of that is kept.
    fn line(&self) -> io::Result<Option<String>> {
        let stdin = io::stdin();
        let mut line = [0_u8; LINE_CAP];
        let count = read(&stdin, &mut line)?;
        if count == 0 {
            (self.end_line)();
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the input ended before a token",
            ));
        }
        // With the echo still off: whatever is typed or pasted now is read
        // as it comes, for a short fixed time.
        let mut waiting = self.hidden.clone();
        waiting.local_flags.remove(LocalFlags::ICANON);
        waiting.control_chars[SpecialCharacterIndices::VMIN as usize] = 0;
        waiting.control_chars[SpecialCharacterIndices::VTIME as usize] = SETTLE_TENTHS;
        tcsetattr(&stdin, SetArg::TCSANOW, &waiting)?;
        let mut more = [0_u8; 64];
        let extra = read(&stdin, &mut more)?;
        Ok((extra == 0 && count < LINE_CAP)
            .then(|| String::from_utf8_lossy(&line[..count]).into_owned()))
    }
}

impl Drop for Quiet {
    fn drop(&mut self) {
        // From here on the thread leaves the terminal alone.
        *self.done.lock().unwrap_or_else(PoisonError::into_inner) = true;
        if let Some(watcher) = self.watcher.take() {
            // Blocked here and waited for there: only the thread takes it.
            let _ = kill(Pid::this(), Signal::SIGUSR1);
            let start = Instant::now();
            while !watcher.is_finished() && start.elapsed() < THREAD_END {
                std::thread::sleep(Duration::from_millis(1));
            }
            if watcher.is_finished() {
                let _ = watcher.join();
            }
        }
        // Whatever is still unread is discarded before the echo returns:
        // the rest of a paste reaches neither the screen nor the shell.
        let _ = tcsetattr(io::stdin(), SetArg::TCSAFLUSH, &self.saved);
        let _ = self.mask.thread_set_mask();
    }
}

/// Print the prompt with `prompt` and read one line with the echo off:
/// the line, or `None` for more than one. It may be a secret.
/// `end_line` moves the terminal to the next line where the prompt ends
/// without an Enter: at the end of input, and before a signal ends the
/// process.
///
/// # Errors
///
/// The terminal's or the read's error; the end of input is one, never an
/// empty answer (STD-01 R27).
pub(super) fn read_hidden(
    prompt: impl FnOnce() -> io::Result<()>,
    end_line: fn(),
) -> io::Result<Option<String>> {
    let quiet = Quiet::begin(end_line)?;
    // After the switch: once the prompt shows, nothing typed is shown.
    prompt()?;
    quiet.line()
}

/// `saved` with the echo off. Enter still moves to the next line, and the
/// keys that stop a process (Ctrl-Z, and Ctrl-Y where the system has it)
/// do nothing: a stopped process would leave the echo off.
fn hidden(saved: &Termios) -> Termios {
    let mut hidden = saved.clone();
    hidden.local_flags.remove(LocalFlags::ECHO);
    hidden.local_flags.insert(LocalFlags::ECHONL);
    hidden.control_chars[SpecialCharacterIndices::VSUSP as usize] = nix::libc::_POSIX_VDISABLE;
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "dragonfly",
        target_os = "netbsd",
        target_os = "openbsd"
    ))]
    {
        hidden.control_chars[SpecialCharacterIndices::VDSUSP as usize] = nix::libc::_POSIX_VDISABLE;
    }
    hidden
}

/// The signals that end a process at a terminal, and the one that ends
/// the waiting thread.
fn watched() -> SigSet {
    let mut signals = SigSet::empty();
    for signal in [
        Signal::SIGINT,
        Signal::SIGTERM,
        Signal::SIGHUP,
        Signal::SIGQUIT,
        Signal::SIGUSR1,
    ] {
        signals.add(signal);
    }
    signals
}

/// Wait for one of `signals`. The wake-up after the read ends this
/// thread. Any other, a SIGUSR1 from outside among them, is raised again
/// with nothing in its way, so the process ends by it as it would have
/// without the prompt. While the read goes on, the terminal is restored
/// first, and hidden again if the process ignores the signal and reads on.
/// Once the read is over the terminal is not touched here.
fn watch(signals: &SigSet, saved: &Termios, hidden: &Termios, done: &Mutex<bool>, end_line: fn()) {
    // Set the terminal to `to`, unless the read is over.
    let set = |to: &Termios, how: SetArg| {
        let over = done.lock().unwrap_or_else(PoisonError::into_inner);
        if !*over {
            let _ = tcsetattr(io::stdin(), how, to);
        }
        !*over
    };
    loop {
        let Ok(signal) = signals.wait() else {
            return;
        };
        let over = *done.lock().unwrap_or_else(PoisonError::into_inner);
        if signal == Signal::SIGUSR1 && over {
            return;
        }
        if set(saved, SetArg::TCSAFLUSH) {
            end_line();
        }
        let mut one = SigSet::empty();
        one.add(signal);
        let _ = one.thread_unblock();
        let _ = raise(signal);
        // Still here: this process ignores the signal, so the read goes
        // on, hidden as before, unless it is over.
        let _ = one.thread_block();
        set(hidden, SetArg::TCSANOW);
    }
}
