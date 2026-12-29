use serde_json::{Value, json};
use std::path::PathBuf;

use crate::support;
use crate::support::command::Exit::Code;
use crate::support::command::Exit::{Capture, Success};
use crate::support::command::with_env;
use crate::support::command::{Expectation, Input};
use crate::support::{Fixture, text};

pub(super) const SESSION_A: &str = "11111111-1111-4111-8111-111111111111";

pub(super) const SESSION_B: &str = "22222222-2222-4222-8222-222222222222";

pub(super) const SESSION_C: &str = "33333333-3333-4333-8333-333333333333";

pub(super) const SESSION_D: &str = "44444444-4444-4444-8444-444444444444";

pub(super) const QUOTE: &str = "open our release review";

pub(super) const OPEN: &[&str] = &[
    "group",
    "open",
    "--title",
    "Release review",
    "--kind",
    "peer review",
    "--project",
    "scribe",
    "--related",
    "repo:scribe",
    "--related",
    "task:example",
];

pub(super) const HANDOFF: &str = concat!(
    "## State\n",
    "Ready\n",
    "## In flight\n",
    "Review\n",
    "## Next\n",
    "Ship\n",
    "## Waiting on you\n",
    "None\n",
    "## Do not touch\n",
    "Archive\n",
    "## Pointers\n",
    "README.md",
);

pub(super) const OLD: &str = "2020-01-01T00:00:00Z";

impl Fixture {
    #[track_caller]
    pub(crate) fn check<'a, E: Expectation>(
        &self,
        input: impl Into<Input<'a>>,
        expect: E,
    ) -> E::Output {
        input.into().run(self, &["group"], expect)
    }
}

/// Restores owner access to a path a test made unreadable, even on a panic.
#[cfg(unix)]
pub(super) struct RestoreMode(PathBuf, u32);

#[cfg(unix)]
impl RestoreMode {
    pub(super) fn lock(path: &std::path::Path, restore: u32) -> Self {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o000)).unwrap();
        Self(path.to_path_buf(), restore)
    }
}

#[cfg(unix)]
impl Drop for RestoreMode {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(self.1));
    }
}

pub(super) fn row(session: &str, id: &str, role: &str, body: &str) -> Value {
    json!({"sessionId":session,"uuid":id,"type":role,"entrypoint":"cli",
        "timestamp":"2090-11-20T01:00:00Z","message":{"role":role,"content":body}})
}

pub(super) fn transcript_path(fixture: &Fixture, session: &str) -> PathBuf {
    let dir = fixture.home().join(".claude/projects/-test");
    fixture.create_private_dir_all(&dir);
    dir.join(format!("{session}.jsonl"))
}

pub(super) fn transcript(fixture: &Fixture, session: &str, rows: &[Value]) -> PathBuf {
    let path = transcript_path(fixture, session);
    std::fs::write(
        &path,
        rows.iter()
            .map(|row| format!("{row}\n"))
            .collect::<String>(),
    )
    .unwrap();
    support::make_private(&path);
    path
}

pub(super) fn cleared_transcript(
    fixture: &Fixture,
    session: &str,
    launch: &str,
    clears: &[&str],
) -> PathBuf {
    let mut sessions = vec![json!({"via":"launch","id":launch})];
    sessions.extend(clears.iter().map(|id| json!({"via":"clear","id":id})));
    transcript(
        fixture,
        session,
        &[json!({"type":"derived-from","sessions":sessions})],
    )
}

pub(super) fn session_start(
    fixture: &Fixture,
    session: &str,
    path: Option<&PathBuf>,
    source: &str,
    entrypoint: &str,
) -> Value {
    session_start_with_cwd(fixture, session, path, source, entrypoint, None)
}

pub(super) fn session_start_with_cwd(
    fixture: &Fixture,
    session: &str,
    path: Option<&PathBuf>,
    source: &str,
    entrypoint: &str,
    cwd: Option<&PathBuf>,
) -> Value {
    let mut payload = json!({
        "session_id": session,
        "hook_event_name": "SessionStart",
        "source": source
    });
    if let Some(path) = path {
        payload["transcript_path"] = json!(path);
    }
    if let Some(cwd) = cwd {
        payload["cwd"] = json!(cwd.to_string_lossy());
    }
    let out = fixture.check(
        with_env(
            &["hook", "session-start"],
            "CLAUDE_CODE_ENTRYPOINT",
            entrypoint,
        ),
        Success.stdin(payload.to_string().as_bytes()),
    );
    if out.stdout.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&out.stdout).unwrap()
    }
}

#[track_caller]
pub(super) fn invoke(fixture: &Fixture, session: &str, args: &[&str], code: i32) -> Value {
    let out = fixture.check(
        fixture
            .cmd(args)
            .arg("--json")
            .env("CLAUDE_CODE_SESSION_ID", session),
        Code(code),
    );
    serde_json::from_slice(if code == 0 { &out.stdout } else { &out.stderr }).unwrap()
}

#[track_caller]
pub(super) fn show_group(fixture: &Fixture, session: &str, id: &str) -> Value {
    invoke(fixture, session, &["group", "show", id], 0)
}

#[track_caller]
pub(super) fn open(fixture: &Fixture) -> Value {
    invoke(fixture, SESSION_A, &[OPEN, &["--quote", QUOTE]].concat(), 0)
}

#[track_caller]
pub(super) fn join(fixture: &Fixture, session: &str, id: &str, extra: &[&str], code: i32) -> Value {
    join_as(fixture, session, id, "editor", extra, code)
}

#[track_caller]
pub(super) fn join_as(
    fixture: &Fixture,
    session: &str,
    id: &str,
    seat: &str,
    extra: &[&str],
    code: i32,
) -> Value {
    invoke(
        fixture,
        session,
        &[
            &["group", "join", id, "--as", seat, "--author", "aide"][..],
            extra,
        ]
        .concat(),
        code,
    )
}

pub(super) fn hook(
    fixture: &Fixture,
    args: &[&str],
    payload: Value,
    env: &[(&str, &str)],
) -> std::process::Output {
    fixture.check(
        fixture.cmd(args).envs(env.iter().copied()),
        Success.stdin(payload.to_string().as_bytes()),
    )
}

pub(super) fn stop(fixture: &Fixture, session: &str, path: &PathBuf, env: &[(&str, &str)]) {
    hook(
        fixture,
        &["hook", "stop"],
        json!({"session_id":session,"transcript_path":path}),
        env,
    );
}

/// Put the joined `sessions` in one seat, the way an older build's `--as`,
/// `--role` and `--replace` did: each displaced the one before it, and no row
/// says when that one's capture ended.
pub(super) fn older_seat(fixture: &Fixture, name: &str, role: &str, sessions: &[&str]) {
    let named = sessions.join("','");
    support::sql(
        &fixture.root(),
        &format!(
            "INSERT OR IGNORE INTO group_seats(group_id, name, role)
                 SELECT group_id, '{name}', '{role}' FROM group_members
                 WHERE session IN ('{named}');
             UPDATE group_members SET seat = '{name}' WHERE session IN ('{named}');
             DELETE FROM group_seats WHERE NOT EXISTS (
                 SELECT 1 FROM group_members m
                 WHERE m.group_id = group_seats.group_id AND m.seat = group_seats.name);"
        ),
    );
}

/// A fixture whose opener `A` holds seat `chief`.
pub(super) fn seated_group() -> Fixture {
    let fixture = Fixture::new();
    for id in [SESSION_A, SESSION_B, SESSION_C, SESSION_D] {
        transcript(&fixture, id, &[row(id, "u", "user", QUOTE)]);
    }
    open(&fixture);
    join_as(&fixture, SESSION_A, "g-1", "chief", &[], 0);
    fixture
}

pub(super) fn close_as(fixture: &Fixture, session: &str) -> std::process::Output {
    close_with(fixture, session, &[])
}

/// Close `g-1` as `session` with extra arguments, such as `--quote`.
pub(super) fn close_with(fixture: &Fixture, session: &str, extra: &[&str]) -> std::process::Output {
    let args = [
        &["group", "close", "g-1"][..],
        extra,
        &["--summary", "Review complete.", "--json"][..],
    ]
    .concat();
    fixture.check(with_env(&args, "CLAUDE_CODE_SESSION_ID", session), Capture)
}

/// The caller is refused with `group_membership`: the group
/// unchanged and exactly one more failure audit.
pub(super) fn assert_close_refused(fixture: &Fixture, session: &str) -> Value {
    assert_close_refused_with(fixture, session, &[], "group_membership")
}

/// The close with `extra` arguments is refused with `code`
/// ([`assert_refused`]).
#[track_caller]
pub(super) fn assert_close_refused_with(
    fixture: &Fixture,
    session: &str,
    extra: &[&str],
    code: &str,
) -> Value {
    assert_refused(fixture, session, code, || {
        close_with(fixture, session, extra)
    })
}

/// `close`, run as `session`, is refused with `code`: `g-1` unchanged and
/// exactly one more failure audit naming `session`. Returns the refusal.
#[track_caller]
pub(super) fn assert_refused(
    fixture: &Fixture,
    session: &str,
    code: &str,
    close: impl FnOnce() -> std::process::Output,
) -> Value {
    let group = show_group(fixture, SESSION_A, "g-1");
    let audits = group_close_audits(fixture).len();
    let out = close();
    assert_eq!(
        out.status.code(),
        Some(1),
        "{session}: {}",
        text(&out.stderr)
    );
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], code, "{session}: {error}");
    assert_eq!(show_group(fixture, SESSION_A, "g-1"), group, "{session}");
    let after = group_close_audits(fixture);
    assert_eq!(after.len(), audits + 1, "{session}: {after:?}");
    let last = after.last().unwrap();
    assert_eq!(last["status"], "failure");
    assert_eq!(last["error_code"], code);
    assert_eq!(last["instruction_session"], session);
    error
}

pub(super) fn close_with_summary_error(fixture: &Fixture) -> Value {
    let out = fixture.check(
        with_env(
            &[
                "group",
                "close",
                "g-1",
                "--summary",
                "Retained group summary.",
                "--json",
            ],
            "CLAUDE_CODE_SESSION_ID",
            SESSION_A,
        ),
        Code(1),
    );
    serde_json::from_slice(&out.stderr).unwrap()
}

pub(super) fn group_close_audits(fixture: &Fixture) -> Vec<Value> {
    support::audit_lines(&fixture.root())
        .into_iter()
        .filter(|line| line["command"] == "group close")
        .collect()
}

pub(super) fn setup_missing_start(fixture: &Fixture) -> PathBuf {
    transcript(fixture, SESSION_A, &[row(SESSION_A, "u", "user", QUOTE)]);
    open(fixture);
    join(fixture, SESSION_A, "g-1", &["--role", "reviewer"], 0);
    invoke(
        fixture,
        SESSION_A,
        &[
            "entry",
            "add",
            "--tag",
            "handoff",
            "--author",
            "aide",
            "--related",
            &format!("session:{SESSION_A}"),
            "--mode",
            "continue",
            "--quote",
            QUOTE,
            &format!("{HANDOFF}\nCarry on."),
        ],
        0,
    );
    let path = transcript_path(fixture, SESSION_B);
    let start = session_start(fixture, SESSION_B, Some(&path), "startup", "claude-desktop");
    let context = start["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(context.contains("transcript not written yet"), "{start}");
    assert!(!context.contains("no predecessor line"), "{start}");
    path
}

pub(super) fn write_cleared_b_transcript(fixture: &Fixture) -> PathBuf {
    transcript(
        fixture,
        SESSION_B,
        &[
            json!({"type":"tools-used"}),
            json!({
                "type":"derived-from",
                "sessions":[{"id":SESSION_C,"via":"launch"},{"id":SESSION_A,"via":"clear"}],
            }),
        ],
    )
}

/// Count of pending deferred ancestry checks.
pub(super) fn deferred_rows(fixture: &Fixture) -> i64 {
    rusqlite::Connection::open_with_flags(
        fixture.root().join("scribe.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap()
    .query_row("SELECT COUNT(*) FROM deferred_ancestry", [], |row| {
        row.get(0)
    })
    .unwrap()
}

/// Count of membership rows; a replaced session keeps its row, so the
/// count only grows by real joins.
pub(super) fn member_rows(fixture: &Fixture) -> i64 {
    rusqlite::Connection::open_with_flags(
        fixture.root().join("scribe.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap()
    .query_row("SELECT COUNT(*) FROM group_members", [], |row| row.get(0))
    .unwrap()
}

pub(super) fn row_at(session: &str, id: &str, role: &str, body: &str, at: &str) -> Value {
    let mut row = row(session, id, role, body);
    row["timestamp"] = json!(at);
    row
}

/// A line of `session` typed in the desktop app: the shape of `/formation` and
/// of a message typed while a turn runs.
pub(super) fn desktop_rows(session: &str) -> [Value; 2] {
    [
        json!({"sessionId": session, "uuid": "slash", "type": "user",
        "entrypoint": "claude-desktop", "origin": {"kind": "human"},
        "promptSource": "sdk", "turnOrigin": "human", "timestamp": OLD,
        "message": {
            "role": "user",
            "content":
                "<command-message>formation</command-message>\n<command-name>/formation</command-name>\n<command-args>duo scribe formationorchid</command-args>",
        }}),
        json!({"sessionId": session, "uuid": "queued", "type": "attachment",
            "entrypoint": "claude-desktop", "timestamp": OLD,
            "attachment": {"type": "queued_command", "prompt": "queuedorchid typed mid turn",
                "origin": {"kind": "human"}, "humanTurn": true}}),
    ]
}

/// Lines that are never a member's own typed turn.
pub(super) fn never_stored(session: &str, other: &str) -> Vec<Value> {
    let mut injected = row_at(session, "agent", "user", "agentorchid supplied", OLD);
    injected["source"] = json!("agent");
    let mut meta = row_at(session, "meta", "user", "metaorchid harness note", OLD);
    meta["isMeta"] = json!(true);
    vec![
        row_at(session, "reply", "assistant", "assistantorchid reply", OLD),
        injected,
        meta,
        row_at(
            session,
            "stdout",
            "user",
            "<local-command-stdout>harnessorchid</local-command-stdout>",
            OLD,
        ),
        row_at(
            session,
            "peer",
            "user",
            "<teammate-message teammate_id=\"x\">peerorchid</teammate-message>",
            OLD,
        ),
        row_at(
            session,
            "cron",
            "user",
            "<scheduled-prompt>scheduledorchid</scheduled-prompt>",
            OLD,
        ),
        row_at(
            other,
            "copy",
            "user",
            "copiedorchid from another session",
            OLD,
        ),
    ]
}

pub(super) fn stored_turns(fixture: &Fixture, session: &str) -> Vec<String> {
    let db = rusqlite::Connection::open_with_flags(
        fixture.root().join("scribe.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let mut query = db
        .prepare("SELECT message FROM messages WHERE session = ?1 ORDER BY id")
        .unwrap();
    query
        .query_map([session], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

pub(super) fn all_stored(fixture: &Fixture) -> i64 {
    rusqlite::Connection::open_with_flags(
        fixture.root().join("scribe.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap()
    .query_row("SELECT count(*) FROM messages", [], |row| row.get(0))
    .unwrap()
}

pub(super) fn search_group(fixture: &Fixture, term: &str) -> Value {
    invoke(
        fixture,
        SESSION_A,
        &["search", term, "--kind", "message", "--group", "g-1"],
        0,
    )
}

/// A second copy of `session`'s transcript in another project directory.
pub(super) fn duplicate_transcript(fixture: &Fixture, session: &str, original: &PathBuf) {
    let dir = fixture.home().join(".claude/projects/-other");
    fixture.create_private_dir_all(&dir);
    let copy = dir.join(format!("{session}.jsonl"));
    std::fs::copy(original, &copy).unwrap();
    support::make_private(&copy);
}
