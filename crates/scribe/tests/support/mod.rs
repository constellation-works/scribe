//! Shared fixture for the integration tests: a temporary data root and a
//! command builder that runs the built binary against it.
//!
//! Every child gets a cleared environment with `HOME` and `SCRIBE_ROOT`
//! pointing into the fixture, so no test can read or write the real home or
//! inherit the developer's `SCRIBE_*`, `NO_COLOR` or `TERM` (STD-03 R20).

// Each integration-test binary compiles this module and uses a different
// subset of it.
#![allow(dead_code)]

pub mod command;
pub mod pass;
pub mod schema;
#[cfg(unix)]
pub mod terminal;

use scribe_core::testing::StoreTestReads;
use scribe_core::testing::ViewTestReads;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output};

/// The sentence a test's claim gets after its words to make it a context
/// paragraph of two sentences (2_design.md §15.3).
pub const CONTEXT_TAIL: &str = "The user and the agent discussed it in this session.";

/// The binary under test, exactly as cargo built it (STD-01 R24).
pub const BIN: &str = env!("CARGO_BIN_EXE_scribe");

/// The shipped `preferences` capture `criteria`
/// (specs/preference-claim-review.md).
pub const PREFERENCE_CRITERIA: &str = "Name the situation, future choice, and what is new in the \
 supplied evidence. Retain a plausible preference of unclear scope and explicitly say \
 whether its reach beyond this task or shift is uncertain. A changed default or \
 narrower exception can qualify.";

/// The shipped `preferences` capture `not`.
pub const PREFERENCE_NOT: &str = "Exclude acknowledgements, no-choice remarks (like cleaner) \
 and guidance explicitly limited to a task, shift or component. A shift alone is no limit; \
 keep uncertain reach. Omit equivalents shown in evidence; bare references prove nothing. \
 One duty's time bound does not limit another unless linked.";

/// The `idea` catcher that shipped before phase 2 (2_design.md §15.9),
/// now a config example: tests that catch ideas declare it.
pub const IDEA_CATCHER: &str = concat!(
    r#"[tags.idea]
action = true
description = "a future consideration worth revisiting"
[tags.idea.capture]
from = "user"
route = "write"
triggers = ["have * an idea", "had an idea", "here's an idea", "#,
    r#""what do you think about * idea", "what if we"]
criteria = "The user proposes something that could be built, changed or tried, "#,
    r#"and the session does not carry it out."
not = "A direction to act now; a preference; a question of fact; "#,
    r#"an idea the session goes on to carry out."
"#,
);

/// The variable that names a stand-in for the service manager.
pub const SERVICE_MANAGER: &str = "SCRIBE_SERVICE_MANAGER";

/// The stand-in for `launchctl` and `systemctl`.
const SERVICE_MANAGER_SCRIPT: &str = r#"#!/bin/sh
dir=$(dirname "$0")
printf '%s\n' "$*" >> "$dir/asked"
env | cut -d= -f1 | sort | tr '\n' ' ' >> "$dir/environment"
echo >> "$dir/environment"
if [ -f "$dir/refuse" ]; then
    while read -r word code times; do
        case "$*" in
            *"$word"*)
                if [ -n "$times" ]; then
                    count=$(cat "$dir/refused-$word" 2>/dev/null || echo 0)
                    [ "$count" -ge "$times" ] && continue
                    echo $((count + 1)) > "$dir/refused-$word"
                fi
                echo "the stand-in refuses $word" >&2; exit "$code" ;;
        esac
    done < "$dir/refuse"
fi
case "$1" in
    print) [ -f "$dir/loaded" ] || exit 113 ;;
    bootstrap) : > "$dir/loaded" ;;
    bootout) rm -f "$dir/loaded" ;;
esac
if [ -f "$dir/links" ]; then
    units="$HOME/.config/systemd/user"
    for unit in "$@"; do :; done
    case "$2" in
        enable)
            mkdir -p "$units/timers.target.wants"
            ln -sf "$units/$unit" "$units/timers.target.wants/$unit" ;;
        disable)
            if [ ! -e "$units/$unit" ]; then
                echo "Unit file $unit does not exist." >&2
                exit 1
            fi
            rm -f "$units/timers.target.wants/$unit" ;;
    esac
fi
exit 0
"#;

/// A temporary home and data root, deleted on drop.
pub struct Fixture {
    dir: tempfile::TempDir,
}

impl Fixture {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().expect("create temp dir");
        make_private(dir.path());
        let home = dir.path().join("home");
        std::fs::create_dir(&home).expect("create fake home");
        make_private(&home);
        Self { dir }
    }

    /// A fresh fixture populated with the checked-in store.
    pub fn seeded() -> Self {
        let fixture = Self::new();
        fixture.seed();
        fixture
    }

    /// [`Fixture::new`] with the temporary directory's name starting with
    /// `prefix`, so every path the test prints holds that literal text
    /// whatever `TMPDIR` is.
    pub fn with_dir_prefix(prefix: &str) -> Self {
        let dir = tempfile::Builder::new()
            .prefix(prefix)
            .tempdir()
            .expect("create temp dir");
        make_private(dir.path());
        let home = dir.path().join("home");
        std::fs::create_dir(&home).expect("create fake home");
        make_private(&home);
        Self { dir }
    }

    /// The data directory the binary is pointed at.
    pub fn root(&self) -> PathBuf {
        self.dir.path().join("root")
    }

    pub fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    /// A path inside the fixture but outside both the home and the data root.
    pub fn elsewhere(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// Write `toml` as the data root's `config.toml`, owner-only.
    pub fn config(&self, toml: &str) {
        let root = self.root();
        self.create_private_dir_all(&root);
        let file = root.join("config.toml");
        std::fs::write(&file, toml).expect("write fixture config");
        make_private(&file);
    }

    /// Create a directory tree inside the fixture with owner-only permissions.
    pub fn create_private_dir_all(&self, path: &Path) {
        assert!(
            path.starts_with(self.dir.path()),
            "directory must be inside fixture"
        );
        std::fs::create_dir_all(path).expect("create fixture directory tree");
        let mut current = path;
        loop {
            make_private(current);
            if current == self.dir.path() {
                break;
            }
            current = current.parent().expect("fixture path has a parent");
        }
    }

    /// A command with a hermetic environment. It names the fixture's
    /// stand-in for the service manager: a scribe in its build folder runs
    /// no other, and refuses without one.
    pub fn cmd(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(BIN);
        cmd.args(args)
            .env_clear()
            .env("HOME", self.home())
            .env("SCRIBE_ROOT", self.root())
            .env(SERVICE_MANAGER, self.service_manager());
        cmd
    }

    /// The fixture's stand-in for `launchctl` or `systemctl`, written on
    /// first use. It appends each request to `asked` beside it and the
    /// names of its environment to `environment`. It keeps whether a
    /// launchd agent is loaded, as `print` must answer. A line `<word>
    /// <code>` in `refuse` beside it makes a request that holds the word
    /// fail with that code. With a file `links` beside it, it keeps
    /// systemd's own link for an enabled unit as systemd does: `enable`
    /// makes it, and `disable` removes it only while the unit's file is
    /// there and fails otherwise.
    pub fn service_manager(&self) -> PathBuf {
        let program = self.elsewhere("service-manager").join("manager");
        if !program.exists() {
            write_executable(&program, SERVICE_MANAGER_SCRIPT.as_bytes(), 0o700);
        }
        program
    }

    /// What the stand-in was asked, one request a line, in order.
    pub fn asked(&self) -> Vec<String> {
        std::fs::read_to_string(self.elsewhere("service-manager").join("asked"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// Make every later request that holds `word` fail with `code`.
    pub fn refuse(&self, word: &str, code: u8) {
        self.refuse_each(&[(word, code, None)]);
    }

    /// Make later requests fail, by `(word, code, times)`: one that holds
    /// `word` fails with `code`, the first `times` of them only where a
    /// number is given, as a service manager does that is not ready yet.
    /// It replaces what was refused before.
    pub fn refuse_each(&self, rules: &[(&str, u8, Option<u32>)]) {
        self.service_manager();
        let dir = self.elsewhere("service-manager");
        let mut lines = String::new();
        for (word, code, times) in rules {
            let _ = std::fs::remove_file(dir.join(format!("refused-{word}")));
            let times = times.map(|times| times.to_string()).unwrap_or_default();
            lines.push_str(format!("{word} {code} {times}\n").trim_start());
        }
        std::fs::write(dir.join("refuse"), lines).unwrap();
    }

    /// Write an executable script `bin/<name>` in the fixture, outside the
    /// home and the data root, and return a `PATH` that finds it first.
    #[cfg(unix)]
    pub fn fake_program(&self, name: &str, script: &str) -> std::ffi::OsString {
        write_executable(&self.elsewhere("bin").join(name), script.as_bytes(), 0o700);
        self.program_path()
    }

    #[cfg(unix)]
    pub fn program_path(&self) -> std::ffi::OsString {
        let mut var = self.elsewhere("bin").into_os_string();
        var.push(":/usr/bin:/bin");
        var
    }

    /// Copy the fixture store (`tests/fixtures/store`) to the data root,
    /// owner-only, for the output goldens and most tests.
    pub fn seed(&self) {
        copy_private(&fixture_store(), &self.root());
    }
}

/// A spawned child that is killed and reaped if the test ends early, panics
/// included (STD-03 R18).
pub struct ChildGuard(Option<Child>);

impl ChildGuard {
    pub fn new(child: Child) -> Self {
        Self(Some(child))
    }

    pub fn child(&mut self) -> &mut Child {
        self.0.as_mut().expect("child not yet finished")
    }

    /// Wait for the child and collect what is left of its output.
    pub fn finish(mut self) -> Output {
        let child = self.0.take().expect("child not yet finished");
        child.wait_with_output().expect("wait for child")
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// The files of the timer's job under `home`, first the one that names the
/// store.
pub fn job_files(home: &Path) -> Vec<PathBuf> {
    if cfg!(target_os = "macos") {
        vec![home.join("Library/LaunchAgents/works.constellation.scribe.work.plist")]
    } else {
        let units = home.join(".config/systemd/user");
        vec![
            units.join("scribe-work.service"),
            units.join("scribe-work.timer"),
        ]
    }
}

/// The timer's job in a command's JSON once the service manager loaded it.
pub fn timer_loaded() -> serde_json::Value {
    serde_json::json!({"state": "loaded", "code": null, "detail": null, "fix": null})
}

/// The whole JSON of `summary on` in `fx` once the service manager loaded
/// the job: what it recorded is the fixture's home folder and the stand-in
/// for the provider in the fixture's `bin`, where there is one. Without a
/// terminal nothing asks for the token, so a store with no sign-in file
/// is told `signin_missing` and the step, word for word.
pub fn switched_on(fx: &Fixture, changed: bool, pause_ended: bool) -> serde_json::Value {
    let launcher = fx.elsewhere("bin").join("claude");
    let file = fx
        .root()
        .canonicalize()
        .unwrap()
        .join("sign-in/claude-code");
    let sign_in = if file.symlink_metadata().is_ok() {
        serde_json::Value::Null
    } else {
        let file = file.display();
        serde_json::json!({
            "state": "unusable", "code": "signin_missing",
            "detail": format!("{file} does not exist"),
            "fix": format!(
                "run `scribe summary on` at a terminal: it asks for the token of \
                 `claude setup-token` and saves it in {file}; or save it there by hand, mode \
                 600, in a folder of mode 700. Deleting Scribe's copy does not cancel the token: \
                 it stays valid until it ends, and we know of no documented way to cancel it early"
            ),
        })
    };
    serde_json::json!({
        "provider": "claude-code", "summaries": "on", "changed": changed,
        "pause_ended": pause_ended, "timer": timer_loaded(),
        "recorded": {
            "launcher": launcher.is_file().then_some(launcher),
            "paths": [{"name": "HOME", "path": fx.home()}],
        },
        "timer_lacks": [],
        "timer_stops_at_logout": stops_at_logout(),
        "sign_in": sign_in,
    })
}

/// Whether a user timer of the account that runs the tests stops at
/// logout: on Linux, where systemd keeps no lingering file for it. This is
/// the machine's own state, read the way systemd keeps it.
pub fn stops_at_logout() -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    let name = Command::new("/usr/bin/id").arg("-un").output().unwrap();
    let name = String::from_utf8(name.stdout).unwrap();
    !Path::new("/var/lib/systemd/linger")
        .join(name.trim())
        .exists()
}

/// The context paragraph a test claim stating `said`
/// carries: `said`, then [`CONTEXT_TAIL`].
pub fn context_of(said: &str) -> String {
    let said = said.trim();
    let end = if said.ends_with(['.', '!', '?']) {
        ""
    } else {
        "."
    };
    format!("{said}{end} {CONTEXT_TAIL}")
}

/// The checked-in fixture store: `scribe.db` with its stamps, as a phase-7
/// build's `store migrate` left the earlier file-store fixture (2_design.md
/// §15.9). The session `7c2b9d14-…` was switched off for the migrate, then
/// on again by SQL, and the migrate's audit row was deleted, so the store
/// holds only the fixture's own records; its `pre-sqlite-*` directory was
/// not kept. `record_kinds.moved_to` still names it.
pub fn fixture_store() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/store")
}

/// Copy the tree at `from` to `to` (which must not exist), every directory
/// and file owner-only, as the binary requires of store state.
pub fn copy_private(from: &Path, to: &Path) {
    std::fs::create_dir(to).expect("create copy");
    make_private(to);
    let mut items: Vec<_> = std::fs::read_dir(from)
        .expect("read fixture")
        .map(|item| item.expect("fixture entry"))
        .collect();
    items.sort_by_key(std::fs::DirEntry::file_name);
    for item in items {
        let target = to.join(item.file_name());
        if item.file_type().expect("file type").is_dir() {
            copy_private(&item.path(), &target);
        } else {
            std::fs::copy(item.path(), &target).expect("copy fixture file");
            make_private(&target);
        }
    }
}

/// Every file under `root` with its bytes and mode, sorted, for proving a
/// command wrote nothing.
pub fn snapshot(root: &Path) -> Vec<(PathBuf, Vec<u8>, u32)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for item in std::fs::read_dir(&dir).expect("read dir") {
            let path = item.expect("dir entry").path();
            let meta = std::fs::symlink_metadata(&path).expect("metadata");
            #[cfg(unix)]
            let mode = std::os::unix::fs::PermissionsExt::mode(&meta.permissions());
            #[cfg(not(unix))]
            let mode = 0;
            if meta.is_dir() {
                out.push((path.clone(), Vec::new(), mode));
                stack.push(path);
            } else if path.ends_with("scribe.db-shm") {
                // SQLite's shared-memory index: every WAL reader sets its
                // read marks there, so a read changes it; not store content.
            } else {
                out.push((path.clone(), std::fs::read(&path).expect("read file"), mode));
            }
        }
    }
    out.sort();
    out
}

/// The switches and Codex cursors in the shape `control.json` held them
/// before the sessions moved into `scribe.db`: `{format, sessions,
/// codex_cursors}`, `format` read from the stamp file (`null` without one).
pub fn control(root: &Path) -> serde_json::Value {
    let state = scribe_core::Store::open(root)
        .control()
        .expect("read the switches");
    let format = std::fs::read(root.join("control.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|value| value.get("format").cloned())
        .unwrap_or(serde_json::Value::Null);
    serde_json::json!({
        "format": format,
        "sessions": state.sessions,
        "codex_cursors": state.codex_cursors,
    })
}

/// Runs SQL against the store's `scribe.db`, to stage a state no command
/// writes (an expired retry, a damaged row).
pub fn sql(root: &Path, statement: &str) {
    let conn = rusqlite::Connection::open(root.join("scribe.db")).expect("open scribe.db");
    conn.execute_batch(statement).expect("run SQL");
}

/// Restore the schema-10 shape before a fixture stages an older database.
pub fn remove_group_capture_schema(root: &Path) {
    sql(
        root,
        &format!(
            "{} ALTER TABLE entries DROP COLUMN decision; ALTER TABLE entries DROP COLUMN item;",
            scribe_core::testing::db::REMOVE_GROUP_CAPTURE_SCHEMA
        ),
    );
}

/// Whether `session` has a rebuild checkpoint.
pub fn has_checkpoint(root: &Path, session: &str) -> bool {
    let Ok(conn) = rusqlite::Connection::open_with_flags(
        root.join("scribe.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    ) else {
        return false;
    };
    conn.query_row(
        "SELECT count(*) FROM rebuild_checkpoints c JOIN sessions s ON s.id = c.session
         WHERE s.provider_session = ?1",
        [session],
        |row| row.get::<_, i64>(0),
    )
    .expect("count checkpoints")
        > 0
}

/// Sets one switch field of `session` (the `sw_<field>` column) to `value`
/// as SQL text, `'…'` quoted or `NULL`.
pub fn set_switch(root: &Path, session: &str, field: &str, value: &str) {
    sql(
        root,
        &format!("UPDATE sessions SET sw_{field} = {value} WHERE provider_session = '{session}'"),
    );
}

/// Whether any session has a switch or a Codex cursor.
pub fn has_control(root: &Path) -> bool {
    let state = scribe_core::Store::open(root)
        .control()
        .expect("read the switches");
    !state.sessions.is_empty() || !state.codex_cursors.is_empty()
}

/// A session record in the shape its file had (`scribe export`), or `None`
/// when the session has none.
pub fn record_text(root: &Path, id: &str) -> Option<String> {
    let store = scribe_core::Store::open(root);
    let session: scribe_core::SessionId = id.parse().expect("a session id");
    let record = match store.session(&session) {
        Ok(view) => view.record,
        Err(scribe_core::Error::SessionNotFound { .. }) => return None,
        Err(err) => panic!("read session {id}: {err}"),
    };
    let dir = tempfile::tempdir().expect("export dir");
    let target = dir.path().join("export");
    store
        .export(&target, scribe_core::ExportFormat::Markdown)
        .expect("export");
    let rel = format!(
        "sessions/{:04}/{:02}/{id}.md",
        record.started.year(),
        u8::from(record.started.month())
    );
    Some(std::fs::read_to_string(target.join(rel)).expect("exported record"))
}

/// A record file in the shape the file store held it, from `scribe
/// export --as markdown`: `entries/<tag>/<id>.md`, `proposals.json`,
/// `tags.json`, `marks.json`, `pickups.json` or `audit.jsonl`. `None` when
/// the export has no such file (no entry of that id). Read-only, as the
/// export is.
pub fn exported(root: &Path, rel: &str) -> Option<String> {
    let dir = tempfile::tempdir().expect("export dir");
    let target = dir.path().join("export");
    scribe_core::Store::open(root)
        .export(&target, scribe_core::ExportFormat::Markdown)
        .expect("export");
    std::fs::read_to_string(target.join(rel)).ok()
}

/// `proposals.json` as the file store held it (`{format, proposals}`).
pub fn proposals_doc(root: &Path) -> serde_json::Value {
    serde_json::from_str(&exported(root, "proposals.json").expect("exported proposals"))
        .expect("proposals JSON")
}

/// Every audit line, oldest first, as `audit.jsonl` held them.
pub fn audit_lines(root: &Path) -> Vec<serde_json::Value> {
    exported(root, "audit.jsonl")
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).expect("audit line JSON"))
        .collect()
}

/// [`audit_lines`] as the text `audit.jsonl` held, for checks that the log
/// holds nothing it must not.
pub fn audit_text(root: &Path) -> String {
    exported(root, "audit.jsonl").unwrap_or_default()
}

pub fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).expect("utf-8 output")
}

/// Whether this machine can confine one of Scribe's own provider runs,
/// asked of the built binary itself (`status --check --json` on a temporary
/// home) so the tests and Scribe cannot disagree on any machine.
/// A test that needs a confined run asks this and, where the answer is no,
/// says that it was skipped.
///
/// # Panics
///
/// On hosted CI (`CI=true`, as the Makefile reads it) when the machine
/// cannot confine: there a test of a confined run must run, so it fails
/// instead of passing without having run. Also panics if `status --check`
/// fails or reports an unexpected `sandbox.code`.
#[cfg(unix)]
pub fn confines() -> bool {
    let fx = Fixture::new();
    let mut command = fx.cmd(&["status", "--check", "--json"]);
    command.env("PATH", "/usr/bin:/bin");
    let confines = confines_with(&mut command);
    assert_confines(confines, std::env::var("CI").as_deref() == Ok("true"));
    confines
}

/// Ask `command` (a `scribe status --check --json` command) whether Scribe
/// can confine a run by reading `sandbox.code`.
#[cfg(unix)]
pub fn confines_with(command: &mut Command) -> bool {
    let out = command.output().expect("run scribe status --check --json");
    assert!(
        out.status.success(),
        "scribe status --check --json failed ({}): {}",
        out.status,
        text(&out.stderr)
    );
    let found: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("parse status --check --json output");
    let code = found
        .get("sandbox")
        .and_then(|part| part.get("code"))
        .expect("status --check --json reports sandbox.code");
    if code.is_null() {
        true
    } else if code.as_str() == Some("sandbox_unavailable") {
        false
    } else {
        panic!("unexpected sandbox.code from status --check --json: {code}");
    }
}

/// Panic when hosted CI (`ci` is `true`) cannot confine a run.
#[cfg(unix)]
pub fn assert_confines(confines: bool, ci: bool) {
    assert!(
        confines || !ci,
        "this machine cannot confine a run, and on hosted CI (CI=true) the tests of a confined \
         run must run: on Linux they need /usr/bin/bwrap and unprivileged user namespaces, on \
         macOS /usr/bin/sandbox-exec"
    );
}

/// Make `path` owner-only (`0700` for a directory, `0600` for a file), as
/// the binary itself creates store state (STD-05 R8).
pub fn make_private(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if path.is_dir() { 0o700 } else { 0o600 };
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
            .expect("set owner-only mode");
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// `create_dir_all` that leaves every directory it creates owner-only, whatever
/// the process umask. cw-fs refuses a group- or world-writable ancestor of a
/// private root, so a fixture directory must not take the umask (STD-05 R8).
pub fn private_dir_all(path: &Path) {
    let created: Vec<&Path> = path
        .ancestors()
        .take_while(|dir| !dir.as_os_str().is_empty() && !dir.exists())
        .collect();
    std::fs::create_dir_all(path).expect("create fixture directory tree");
    for dir in created {
        make_private(dir);
    }
}

/// Copy `from` to `to` with permissions `mode` inside a single-threaded `cp`
/// child process so the multi-threaded test process never holds a writable
/// descriptor on `to`'s inode. Otherwise another test thread's `fork` or
/// `posix_spawn` can inherit that descriptor until the child's `execve`,
/// causing Linux to fail `execve(to)` with `ETXTBSY` ("Text file busy").
#[cfg(unix)]
pub fn copy_executable(from: &Path, to: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    if let Some(parent) = to.parent() {
        private_dir_all(parent);
    }
    match std::fs::remove_file(to) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => panic!("remove existing test executable {}: {err}", to.display()),
    }
    let status = Command::new("cp")
        .arg("--")
        .arg(from)
        .arg(to)
        .status()
        .expect("spawn cp for test executable");
    assert!(
        status.success(),
        "cp {} {} failed: {status}",
        from.display(),
        to.display()
    );
    std::fs::set_permissions(to, std::fs::Permissions::from_mode(mode))
        .expect("set test executable permissions");
}

/// Write `bytes` to `path` with permissions `mode` through [`copy_executable`],
/// staging the bytes in an unexecuted temp file first so the multi-threaded
/// test process never opens `path` for writing.
#[cfg(unix)]
pub fn write_executable(path: &Path, bytes: &[u8], mode: u32) {
    use std::io::Write;
    let parent = path.parent().expect("test executable path has a parent");
    private_dir_all(parent);
    let mut staged = tempfile::NamedTempFile::new_in(parent).expect("create staged test program");
    staged.write_all(bytes).expect("write staged test program");
    let staged_path = staged.into_temp_path();
    copy_executable(&staged_path, path, mode);
}

/// One recorded session's current-format Markdown, for [`seed_records`]:
/// `title` is written as a YAML scalar, as given, so quote it for control
/// characters or an empty title (`''`).
pub fn session_text(
    id: &str,
    project: &str,
    started: &str,
    updated: &str,
    active: bool,
    title: &str,
) -> String {
    let active = if active { "true" } else { "false" };
    format!(
        "---
format: 34
kind: session
id: {id}
status: open
active: {active}
keep_active: false
active_change: null
cataloged_by: null
rebuilt_by: null
project: {project}
topics: []
related: []
links: []
terms: []
provider: claude-code
host: host
created: {started}
updated: {updated}
title: {title}
cwd: /work/scribe
started: {started}
on_since: {started}
scribed_through: 9a1b2c3d-0000-4000-8000-0000000000aa
passes: 1
next_open: 0
log:
  - {{n: 1, heading: Continue the work, first_message: 9a1b2c3d-0000-4000-8000-000000000001, \
last_message: 9a1b2c3d-0000-4000-8000-000000000002, from: {started}, to: {updated}, \
state: open, windows: 1, origin: pass, topics: [], related: []}}
---
## Summary
Recorded work.

## Goals
Keep going.

## Next
- keep recording

## Log
### 1. Continue the work
Recorded work.
"
    )
}

/// One valid current-format entry's Markdown, `preferences-<n>`, with
/// `content` as its body, for [`seed_records`].
pub fn entry_text(count: usize, content: &str) -> String {
    format!(
        "---
format: 34
kind: entry
id: preferences-{count}
tag: preferences
status: active
project: scribe
topics: []
related: []
provider: claude-code
host: host
author: {{kind: user, name: user}}
updated_by: null
created: 2026-01-02T03:04:05Z
updated: 2026-01-02T03:04:05Z
inactive_since: null
said: \"#scribe preferences: {content}\"
content_from: {{kind: instruction}}
cite: {{session: s-1, message: null, at: 2026-01-02T03:04:05Z, \
prompt_sha256: \"{sha}\", line: 1, cwd: /work}}
retirement_reason: null
superseded_by: null
review_after: null
quote: null
window: null
evidence: null
as_of: null
approved_by: null
instruction: null
removal_instruction: null
stated_by: null
outcome: null
---
{content}
",
        sha = "0".repeat(64)
    )
}

/// Write each current-format Markdown record (an entry or a session
/// record) into the store at `root` as its `scribe.db` row: no build reads
/// record files any more (2_design.md §15.9, phase 8).
pub fn seed_records(root: &Path, records: &[&str]) {
    if !root.exists() {
        std::fs::create_dir_all(root).expect("create store root");
        make_private(root);
    }
    scribe_core::Store::open(root)
        .seed_records(records)
        .expect("seed records");
}

/// Seed `count` open candidate claims under `tag`, numbered from `first`, as
/// an older store holds them: a statement and subject but no context,
/// evidence or admission.
pub fn seed_open_claims(root: &Path, first: u64, count: u64, tag: &str) {
    let sha = "0".repeat(64);
    let proposals: Vec<serde_json::Value> = (first..first + count)
        .map(|count| {
            serde_json::json!({
                "id": format!("p-{count}"), "kind": "candidate", "older": format!("{tag}-{count}"),
                "newer": null,
                "candidate": {
                    "tag": tag, "role": "user", "quote": format!("prefer option {count}"),
                    "statement": format!("The user prefers option {count}."), "context": null,
                    "subject": format!("option {count}"), "evidence": null, "admitted": null,
                    "cite": {"session": "7c2b9d14-8e5f-4a3b-b1c6-2f9e8d7a6b02",
                        "message": format!("u-{count}"),
                        "at": "2026-11-15T00:00:00Z", "prompt_sha256": sha, "line": 1,
                        "cwd": "/work/scribe"},
                    "project": "scribe", "provider": "claude-code", "host": "host"
                },
                "reason": format!("Unmarked {tag} statement"), "quotes": [],
                "state": "open", "opened_at": "2026-11-15T00:06:00Z", "settled_at": null,
                "settled_by": null, "author": {"kind": "scribe", "name": "session-pass"},
                "settled_author": null, "updated_by": null, "closed_reason": null,
                "instruction": null
            })
        })
        .collect();
    seed_records(
        root,
        &[&serde_json::json!({"format": 34, "proposals": proposals}).to_string()],
    );
}

/// Write a store of `count` preference entries directly, for tests that
/// need more data than the fixture holds.
pub fn write_entries(root: &Path, count: usize) {
    let texts: Vec<String> = (1..=count)
        .map(|count| {
            entry_text(
                count,
                &format!(
                    "decision number {count} with content long enough to fill the pipe quickly"
                ),
            )
        })
        .collect();
    let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
    seed_records(root, &refs);
}

/// [`IDEA_CATCHER`] on `route` instead of `write`.
pub fn idea_catcher_on(route: &str) -> String {
    IDEA_CATCHER.replace("route = \"write\"", &format!("route = \"{route}\""))
}

/// A documented session-ID outcome shared with the structure gate.
pub fn session_id_outcome(id: &str) -> serde_json::Value {
    let rows: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../../../../scripts/session-id-outcomes.json")).unwrap();
    rows.into_iter().find(|row| row["id"] == id).unwrap()
}
