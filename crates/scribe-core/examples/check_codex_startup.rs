//! Offline startup check for Codex 0.180.0. No login, inference or renewal.
//! On Linux pass the absolute path to the private standalone binary copy.
//! On macOS use the native pinned installation. No caller-supplied CLI flags.

use cw_supervise::{Cap, End, Outcome, Run};
use scribe_tools::fs;
use std::error::Error;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn check(label: &str, passed: bool) -> Result<()> {
    #[expect(
        clippy::print_stdout,
        reason = "the only public output is a fixed check and verdict"
    )]
    {
        println!("{label} {}", if passed { "pass" } else { "fail" });
    }
    passed.then_some(()).ok_or_else(|| "refused".into())
}

#[cfg(target_os = "macos")]
fn confine(program: &Path, work: &Path, args: &[&str]) -> Result<Command> {
    use cw_sandbox::seatbelt::{Profile, literal, subpath};
    let mut profile = Profile::deny_default();
    let binary = literal(program)?;
    let scratch = subpath(work)?;
    profile.raw(&format!("(allow process-exec {binary})\n"));
    profile.raw(&format!("(allow file-read* file-write* {scratch})\n"));
    profile.raw(
        r#"(allow file-read* file-map-executable (subpath "/System") (subpath "/usr/lib")
              (subpath "/Library/Apple") (subpath "/private/var/db/dyld"))
           (allow file-read* (subpath "/private/var/db/timezone") (literal "/dev/null")
              (literal "/dev/random") (literal "/dev/urandom"))
           (allow file-write-data (literal "/dev/null"))
           (deny file-read* (subpath "/Users"))
"#,
    );
    // The sentinel runs from the checkout under /Users. Reopen only its binary.
    profile.raw(&format!(
        "(allow file-read* file-map-executable {binary})\n"
    ));
    Ok(profile.confine(program, args)?)
}

#[cfg(target_os = "linux")]
fn confine(program: &Path, work: &Path, args: &[&str]) -> Result<Command> {
    use cw_sandbox::bwrap::{Network, Plan, probe as probe_wrapper};
    let found = probe_wrapper(None);
    let mut plan = Plan::empty_root(found.wrapper().ok_or("bwrap")?.clone(), Network::None);
    let libraries = ["/usr/lib", "/usr/lib64", "/lib", "/lib64"].map(PathBuf::from);
    plan.runtime(&libraries, &[PathBuf::from("/etc/ld.so.cache")], &[])?;
    let scratch = work.to_str().ok_or("work")?;
    let binary = program.to_str().ok_or("program")?;
    plan.raw(["--ro-bind", binary, "/native", "--bind", scratch, scratch]);
    plan.raw(["--remount-ro", "/"]);
    plan.chdir(work)?;
    Ok(plan.confine("/native", args)?)
}

fn run(program: &Path, work: &Path, args: &[&str], seconds: u64) -> Result<Outcome> {
    let before = fs::symlink_metadata(program)?;
    let owner = nix::unistd::geteuid().as_raw();
    if !program.is_absolute()
        || fs::canonicalize(program)? != program
        || !before.is_file()
        || ![0, owner].contains(&before.uid())
        || before.mode() & 0o022 != 0
    {
        return Err("untrusted program".into());
    }
    let mut command = confine(program, work, args)?;
    command
        .current_dir(work)
        .env_clear()
        .env("HOME", work.join("home"))
        .env("CODEX_HOME", work.join("state"))
        .env("TMPDIR", work.join("scratch"))
        .env("PATH", "/nonexistent")
        .env("RUST_LOG", "off");
    let runner = Run::new(command, Duration::from_secs(seconds))
        .grace(Duration::from_secs(2))
        .stdout(Cap::kill(1024 * 1024))
        .stderr(Cap::kill(64 * 1024));
    #[expect(
        clippy::disallowed_methods,
        reason = "standalone offline test harness supervises its sentinel and confined native CLI"
    )]
    let outcome = runner.run()?;
    let after = fs::symlink_metadata(program)?;
    if (
        before.dev(),
        before.ino(),
        before.ctime(),
        before.ctime_nsec(),
    ) != (after.dev(), after.ino(), after.ctime(), after.ctime_nsec())
        || !outcome.swept
        || !outcome.stdout.complete
        || !outcome.stderr.complete
    {
        return Err("uncertain run".into());
    }
    Ok(outcome)
}

fn success(outcome: &Outcome) -> bool {
    matches!(&outcome.end, End::Exited(status) if status.success())
}

// Detect a missing mount as well as an over-broad one. Nothing here consults
// the actual user's home. The outside marker exists only in the test tree.
fn sentinel() -> Result<()> {
    let inside = fs::read_no_follow(Path::new("inside"), 16)?;
    let outside = fs::read_no_follow(Path::new("../outside"), 16);
    if inside != b"synthetic"
        || !matches!(outside, Err(error) if matches!(error.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied))
    {
        return Err("isolation".into());
    }
    fs::write_file(Path::new("./started"), b"ready", 0o600)?;
    std::thread::sleep(Duration::from_secs(30));
    Ok(())
}

// Inspect every entry, including names a normal store listing would omit.
// Inspect helper directories themselves without following their contents.
fn layout(state: &Path) -> Result<bool> {
    #[cfg(target_os = "linux")]
    let platform = "arg0-linux";
    #[cfg(target_os = "macos")]
    let platform = "arg0-macos";
    for entry in fs::read_dir(state)? {
        let entry = entry?;
        if entry.file_name() != "tmp" || !entry.file_type()?.is_dir() {
            return Ok(false);
        }
        for helper in fs::read_dir(entry.path())? {
            let helper = helper?;
            let name = helper.file_name();
            let meta = fs::symlink_metadata(helper.path())?;
            if (name != "arg0" && name != platform)
                || !meta.is_dir()
                || meta.uid() != nix::unistd::geteuid().as_raw()
                || meta.mode() & 0o7777 != 0o700
            {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn trial() -> Result<()> {
    #[cfg(target_os = "macos")]
    let program = PathBuf::from("/opt/homebrew/Caskroom/codex/0.180.0/bin/codex");
    #[cfg(target_os = "linux")]
    let program = PathBuf::from(std::env::args_os().nth(1).ok_or("binary copy required")?);
    let temp = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")?;
    let root = fs::canonicalize(temp.path())?;
    let work = root.join("work");
    cw_fs::create_private_dir(&work)?;
    for name in ["home", "state", "scratch"] {
        cw_fs::create_private_dir(&work.join(name))?;
    }
    fs::write_file(&root.join("outside"), b"synthetic", 0o600)?;
    fs::write_file(&work.join("inside"), b"synthetic", 0o600)?;
    let helper = fs::canonicalize(std::env::current_exe()?)?;
    let stopped = run(&helper, &work, &["--sentinel"], 3)?;
    check(
        "isolation",
        fs::read_no_follow(&work.join("started"), 16)? == b"ready",
    )?;
    check("interruption", matches!(stopped.end, End::TimedOut))?;
    let clean = root.join("clean");
    cw_fs::create_private_dir(&clean)?;
    for name in ["home", "state", "scratch"] {
        cw_fs::create_private_dir(&clean.join(name))?;
    }
    let version = run(&program, &work, &["--version"], 15)?;
    check(
        "version",
        success(&version)
            && std::str::from_utf8(&version.stdout.bytes)?.trim() == "codex-cli 0.180.0",
    )?;
    let state = clean.join("state");
    check("empty", fs::read_dir(&state)?.next().is_none())?;
    let startup = run(
        &program,
        &clean,
        &["--no-daemon", "app-server", "--print-startup-config"],
        20,
    )?;
    check(
        "startup",
        success(&startup) && !startup.stdout.bytes.is_empty(),
    )?;
    check("state_layout", layout(&state)?)?;
    temp.close()?;
    Ok(())
}

fn main() -> ExitCode {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--sentinel")) {
        return if sentinel().is_ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    if check("offline", trial().is_ok()).is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
