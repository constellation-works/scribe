//! Sessions in `scribe.db` (§15.7): `store migrate`, `export`, `s-<n>`
//! numbers and the pass as one transaction.

use scribe_store::fixture::{T0, session};
use std::fs;
use std::path::Path;
use time::macros::date;

use super::{SESSION_BODY, Seed, on_disk, private_tempdir, seed, session_text};
use crate::PassVerbs;
use crate::SessionVerbs;
use crate::app::memory::WindowMemory as PassMemory;
use crate::app::session::PassWindow;
use crate::app::store::MigrateTestWrites;
use crate::consistency::{Settle, Settled};
use crate::control::{self, Switch};
use crate::entry::{Cite, Speaker};
use crate::error::Error;
use crate::memory::{Checked, Draft, ElementKind, NowKind};
use crate::message::NewMessage;
use crate::record::nullable_date;
use crate::runtime::resolve::refuse_forgotten;
use crate::session::{SessionFilter, SessionId, SessionRecord};
use crate::store::memory::CRASH_AFTER_COMMIT;
use crate::store::{ExportFormat, PassWrite, Redactor, Store, codec, db};
use crate::testing::StoreTestInternals;
use crate::testing::ViewTestReads;
use crate::{EntryVerbs, ProposalVerbs};

const WEDDING: &str = "memory/now/2026-12-12-sister-s-wedding.md";

/// Plaintext an older `session rebuild` could store on a forgotten session.
const STALE_CHECKPOINT: &str = "forgotten-checkpoint-plaintext-9f3a";

/// Plaintext of a checkpoint that belongs to a session that was not forgotten.
const LIVE_CHECKPOINT: &str = "live-checkpoint-kept-4c1b";

struct ForgottenPair {
    dir: tempfile::TempDir,
    store: Store,
    forgotten: SessionRecord,
}

fn code(err: &Error) -> &'static str {
    err.code()
}

/// Write `text` at `rel` under `root`, creating owner-only directories.
fn put(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    let mut missing = Vec::new();
    let mut dir = path.parent().unwrap().to_path_buf();
    while !dir.exists() {
        missing.push(dir.clone());
        dir = dir.parent().unwrap().to_path_buf();
    }
    for dir in missing.iter().rev() {
        fs::create_dir(dir).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
        }
    }
    fs::write(&path, text).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    }
}

/// A store holding the record `s-1` and no switch in `scribe.db`.
fn file_store() -> (tempfile::TempDir, Store) {
    let dir = private_tempdir();
    let root = dir.path().join("store");
    let store = seed(
        &root,
        &Seed {
            sessions: vec![session("s-1", T0)],
            ..Seed::default()
        },
    );
    (dir, store)
}

fn s1() -> SessionId {
    "s-1".parse().unwrap()
}

#[test]
fn migrate_with_no_archive_left_is_refused_and_changes_nothing() {
    let (_dir, store) = file_store();
    let before = store.session(&s1()).unwrap().record;
    let err = store.migrate_store(T0).unwrap_err();
    assert_eq!(code(&err), "migrate_blocked", "{err}");
    assert_eq!(store.session(&s1()).unwrap().record, before);
}

/// A store whose records never moved into `scribe.db` is refused by
/// reads and writes alike, with the way out (§15.9 phase 8).
#[test]
fn a_file_store_that_never_moved_is_refused() {
    let dir = private_tempdir();
    let root = dir.path().join("store");
    put(
        &root,
        "sessions/2026/11/s-1.md",
        &session_text("", SESSION_BODY),
    );
    let store = Store::open(&root);
    let read = store.load_sessions().unwrap_err();
    assert_eq!(code(&read), "store_corrupt", "{read}");
    assert!(
        format!("{read:?}").contains("earlier scribe build"),
        "{read:?}"
    );
    let write = store
        .update_control(|state| control::switch(state, &s1(), &Switch::On, T0))
        .unwrap_err();
    assert_eq!(code(&write), "store_corrupt", "{write}");
    let migrate = store.migrate_store(T0).unwrap_err();
    assert_eq!(code(&migrate), "store_corrupt", "{migrate}");
    assert!(root.join("sessions/2026/11/s-1.md").is_file());
}

#[test]
fn migrate_is_refused_while_a_session_is_on() {
    let (_dir, store) = file_store();
    let root = store.root().to_path_buf();
    store
        .update_control(|state| control::switch(state, &s1(), &Switch::On, T0))
        .unwrap();
    put(&root, "pre-sqlite-2026-11-01/control.json", "{}\n");
    let err = store.migrate_store(T0).unwrap_err();
    assert_eq!(code(&err), "migrate_blocked", "{err}");
    assert!(root.join("pre-sqlite-2026-11-01/control.json").is_file());
}

#[test]
fn migrate_is_refused_while_a_rebuild_checkpoint_exists() {
    let (_dir, store) = file_store();
    let root = store.root().to_path_buf();
    put(
        &root,
        "sessions/2026/11/.s-1.rebuild.md",
        &session_text("", SESSION_BODY),
    );
    let err = store.migrate_store(T0).unwrap_err();
    assert_eq!(code(&err), "migrate_blocked", "{err}");
    assert!(err.to_string().contains("checkpoint"), "{err}");
    assert!(root.join("sessions/2026/11/.s-1.rebuild.md").is_file());
    assert_eq!(store.session(&s1()).unwrap().record.title, "a session");
}

/// Files an interrupted move left beside a moved store are archived by the
/// next write, as an archive, and removed; the records stay as they were.
#[test]
fn a_write_archives_files_an_interrupted_move_left() {
    let (_dir, store) = file_store();
    let root = store.root().to_path_buf();
    put(
        &root,
        "sessions/2026/11/.s-1.rebuild.md",
        &session_text("", SESSION_BODY),
    );
    let before = store.session(&s1()).unwrap().record;
    let other: SessionId = "s-2".parse().unwrap();
    store
        .update_control(|state| control::switch(state, &other, &Switch::On, T0))
        .unwrap();
    assert!(!root.join("sessions").exists());
    assert!(
        !fs::read_dir(&root).unwrap().any(|result| result
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("pre-sqlite-")),
        "the archive is imported, not left as files"
    );
    let conn = rusqlite::Connection::open(root.join(db::DB_FILE)).unwrap();
    let paths: Vec<String> = conn
        .prepare("SELECT path FROM archive_records WHERE kind = 'checkpoint'")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(paths, ["sessions/2026/11/.s-1.rebuild.md"]);
    assert_eq!(store.session(&s1()).unwrap().record, before);
}

#[test]
fn records_number_by_creation_and_a_new_session_numbers_after_them() {
    let (_dir, store) = file_store();
    let before = store.session_numbers().unwrap();
    assert_eq!(before[&s1()].get(), 1);
    let new: SessionId = "0b8ef4a6-0c6a-4d77-9c41-000000000001".parse().unwrap();
    store
        .update_control(|state| control::switch(state, &new, &Switch::On, T0))
        .unwrap();
    // Updates spend no number: the record and switch rewritten, then a
    // third session.
    store
        .update_control(|state| control::switch(state, &new, &Switch::Off, T0))
        .unwrap();
    let mut record = store.session(&s1()).unwrap().record;
    record.title = String::from("renamed");
    store
        .settle_pass(
            &s1(),
            Some(record.clone()),
            false,
            Some(record.updated),
            &Redactor::default(),
        )
        .unwrap();
    let third: SessionId = "0b8ef4a6-0c6a-4d77-9c41-000000000002".parse().unwrap();
    store
        .update_control(|state| control::switch(state, &third, &Switch::On, T0))
        .unwrap();
    let numbers = store.session_numbers().unwrap();
    assert_eq!(numbers[&new].get(), 2);
    assert_eq!(numbers[&third].get(), 3);
    // `s-<n>` names a session wherever an id is taken.
    let by_number: SessionId = "s-3".parse().unwrap();
    assert_eq!(store.resolve_session(&by_number).unwrap(), third);
}

#[test]
fn markdown_export_writes_every_session_in_its_file_shape() {
    let (dir, store) = file_store();
    let record = store.session(&s1()).unwrap().record;
    let target = dir.path().join("export");
    let out = store.export(&target, ExportFormat::Markdown).unwrap();
    assert_eq!(out.sessions, 1);
    assert_eq!(
        fs::read(target.join("sessions/2026/11/s-1.md")).unwrap(),
        codec::encode_session(Path::new("record"), &record).unwrap()
    );
    assert!(target.join("control.json").is_file());
    // A directory with anything in it is refused.
    let err = store.export(&target, ExportFormat::Markdown).unwrap_err();
    assert_eq!(code(&err), "export_target_exists", "{err}");
}

#[test]
fn jsonl_export_writes_one_line_per_row() {
    let (dir, store) = file_store();
    let target = dir.path().join("export");
    let out = store.export(&target, ExportFormat::Jsonl).unwrap();
    assert_eq!(out.sessions, 1);
    let sessions = fs::read_to_string(target.join("sessions.jsonl")).unwrap();
    assert_eq!(sessions.lines().count(), 1, "{sessions}");
    let row: serde_json::Value = serde_json::from_str(sessions.lines().next().unwrap()).unwrap();
    assert_eq!(row["provider_session"], "s-1");
}

#[test]
fn jsonl_export_reads_phase_six_sessions_when_no_live_files_remain() {
    let (dir, store) = file_store();
    let root = store.root();
    let conn = rusqlite::Connection::open(root.join(db::DB_FILE)).unwrap();
    conn.execute_batch(db::REMOVE_GROUP_CAPTURE_SCHEMA).unwrap();
    conn.execute_batch(
        "DROP TABLE group_members; DROP TABLE group_seats; DROP TABLE groups;
         DROP TABLE entries;
         DROP TABLE claims;
         DROP TABLE agent_tags;
         DROP TABLE marks;
         DROP TABLE pickups;

         DROP TABLE pending_archive_forgets;
         DROP TABLE archive_records;
         DROP TABLE archives;
         DELETE FROM record_kinds WHERE kind <> 'sessions';
         CREATE TABLE record_kinds_v3 (
             kind TEXT NOT NULL PRIMARY KEY CHECK (kind IN ('sessions')),
             moved_at TEXT NOT NULL,
             moved_to TEXT
         ) STRICT;
         INSERT INTO record_kinds_v3 (kind, moved_at, moved_to)
             SELECT kind, moved_at, moved_to FROM record_kinds;
         DROP TABLE record_kinds;
         ALTER TABLE record_kinds_v3 RENAME TO record_kinds;
         PRAGMA user_version = 4;",
    )
    .unwrap();
    drop(conn);
    for stamp in ["proposals.json", "tags.json", "marks.json", "pickups.json"] {
        let _ = fs::remove_file(root.join(stamp));
    }
    put(
        root,
        "control.json",
        r#"{"format": 26, "sessions": {}, "codex_cursors": {}}"#,
    );

    let target = dir.path().join("export");
    let out = store.export(&target, ExportFormat::Jsonl).unwrap();
    assert_eq!(out.sessions, 1, "{out:?}");
    assert_eq!(out.entries, 0);
    assert_eq!(out.claims, 0);
    assert_eq!(out.audit_lines, 0);
    let sessions = fs::read_to_string(target.join("sessions.jsonl")).unwrap();
    assert_eq!(sessions.lines().count(), 1, "{sessions}");
    let row: serde_json::Value = serde_json::from_str(sessions.lines().next().unwrap()).unwrap();
    assert_eq!(row["provider_session"], "s-1");

    // A live document file beside the phase-six DB is a file store this
    // build does not read.
    put(
        root,
        "entries/preferences/preferences-1.md",
        &super::entry_text(""),
    );
    let blocked = dir.path().join("blocked");
    let err = store.export(&blocked, ExportFormat::Jsonl).unwrap_err();
    assert_eq!(code(&err), "store_corrupt", "{err}");
    assert!(!blocked.exists());
}

fn draft(title: &str) -> Draft {
    const TURN: &str = "My sister's wedding is on december 12 and I'm still on the seating.";
    let day = date!(2026 - 12 - 12);
    Draft {
        checked: Checked {
            kind: ElementKind::Now,
            title: title.to_owned(),
            text: format!("{title}, as the user said."),
            quote: TURN.to_owned(),
            message: String::from("u-1"),
            date: Some(nullable_date::format(day)),
            now_kind: NowKind::Event,
            update: None,
            completes: None,
            outcome: None,
        },
        date: Some(day),
        turn: TURN.to_owned(),
        at: T0,
    }
}

fn memory(drafts: Vec<Draft>) -> PassMemory {
    PassMemory {
        drafts,
        signal: None,
        final_pass: false,
        guard: Default::default(),
        candidate_turns: Vec::new(),
    }
}

#[test]
fn a_pass_window_commits_its_record_and_memory_together_then_applies_the_journal() {
    let dir = private_tempdir();
    let store = Store::open(dir.path().join("store"));
    let redactor = Redactor::default();
    let id: SessionId = "0b8ef4a6-0c6a-4d77-9c41-000000000001".parse().unwrap();
    let record = session(id.as_str(), T0);
    CRASH_AFTER_COMMIT.with(|crash_after_commit| crash_after_commit.set(true));
    let err = store
        .write_pass_window(
            record.clone(),
            None,
            PassWrite::Settle(false),
            PassWindow {
                candidates: &[],
                written_by_tag: &std::collections::BTreeMap::new(),
                legacy_writes_used: 0,
                memory: Some(&memory(vec![draft("Sister's wedding")])),
                messages: &[],
                coverage: None,
            },
            &redactor,
        )
        .unwrap_err();
    assert!(matches!(err, Error::Io { .. }), "{err:?}");
    // The crash came after the commit: the record and the memory rows are
    // in, the journal open, its file not yet written.
    assert_eq!(store.session(&id).unwrap().record, record);
    assert!(!store.root().join(WEDDING).exists());
    assert!(store.memory_view().unwrap().pending);
    // The next write replays the journal first.
    let mut next = record.clone();
    next.updated = T0 + time::Duration::minutes(1);
    store
        .write_pass_window(
            next,
            Some(record.updated),
            PassWrite::Settle(false),
            PassWindow {
                candidates: &[],
                written_by_tag: &std::collections::BTreeMap::new(),
                legacy_writes_used: 0,
                memory: Some(&memory(Vec::new())),
                messages: &[],
                coverage: None,
            },
            &redactor,
        )
        .unwrap();
    assert!(store.root().join(WEDDING).is_file());
    let view = store.memory_view().unwrap();
    assert!(!view.pending);
    assert_eq!(view.now.len(), 1);
}

#[test]
fn a_pass_window_that_fails_inside_its_transaction_writes_nothing() {
    let dir = private_tempdir();
    let store = Store::open(dir.path().join("store"));
    let redactor = Redactor::default();
    let id: SessionId = "0b8ef4a6-0c6a-4d77-9c41-000000000001".parse().unwrap();
    store
        .update_control(|state| control::switch(state, &id, &Switch::On, T0))
        .unwrap();
    // The record's row is refused after the memory rows were staged.
    db::execute(
        store.root(),
        "CREATE TRIGGER staged_failure BEFORE UPDATE ON sessions WHEN NEW.has_record = 1
         BEGIN SELECT RAISE(ABORT, 'staged failure'); END;",
    )
    .unwrap();
    let err = store
        .write_pass_window(
            session(id.as_str(), T0),
            None,
            PassWrite::Settle(false),
            PassWindow {
                candidates: &[],
                written_by_tag: &std::collections::BTreeMap::new(),
                legacy_writes_used: 0,
                memory: Some(&memory(vec![draft("Sister's wedding")])),
                messages: &[],
                coverage: None,
            },
            &redactor,
        )
        .unwrap_err();
    assert_eq!(code(&err), "store_database", "{err}");
    let listed = store
        .list_sessions(&SessionFilter {
            include_inactive: true,
            ..SessionFilter::default()
        })
        .unwrap();
    assert!(listed.listing.items.is_empty());
    let view = store.memory_view().unwrap();
    assert!(!view.pending, "no journal committed");
    assert!(view.now.is_empty());
    assert!(!store.root().join(WEDDING).exists());
    assert!(
        store.control().unwrap().get(&id).unwrap().due,
        "the switch is unchanged"
    );
}

#[test]
fn session_forget_removes_every_memory_item_it_is_a_source_of_shared_or_not() {
    let dir = private_tempdir();
    let store = Store::open(dir.path().join("store"));
    let redactor = Redactor::default();
    let first = session("first", T0);
    let second = session("second", T0 + time::Duration::hours(1));
    let sole = "Private forgotten source appointment";
    for (record, drafts) in [
        (&first, vec![draft(sole), draft("Shared event")]),
        (&second, vec![draft("Shared event")]),
    ] {
        store
            .write_pass_window(
                record.clone(),
                None,
                PassWrite::Settle(false),
                PassWindow {
                    candidates: &[],
                    written_by_tag: &std::collections::BTreeMap::new(),
                    legacy_writes_used: 0,
                    memory: Some(&memory(drafts)),
                    messages: &[],
                    coverage: None,
                },
                &redactor,
            )
            .unwrap();
    }
    let items = store.memory_view().unwrap().now;
    assert_eq!(items.len(), 2, "{items:?}");
    assert_eq!(
        items
            .iter()
            .find(|item| item.title == "Shared event")
            .unwrap()
            .sources
            .len(),
        2
    );
    let cite = Cite {
        session: second.id.clone(),
        message: None,
        at: T0,
        prompt_sha256: "0".repeat(64),
        line: 1,
        cwd: String::from("/work"),
    };
    // Interruption after the transaction commits must not lose the erasure.
    CRASH_AFTER_COMMIT.with(|crash| crash.set(true));
    assert!(
        store
            .settle(&Settle::ForgetSession(first.id.clone()), &cite, T0)
            .is_err()
    );
    assert_eq!(
        refuse_forgotten(&store, &first.id).unwrap_err().code(),
        "session_forgotten"
    );
    // The shared item keeps only its last writer's words, and nothing says
    // which session that was: it goes with the forgotten one.
    let after = store.memory_view().unwrap().now;
    assert!(after.is_empty(), "{after:?}");
    store
        .settle(&Settle::ForgetSession(first.id.clone()), &cite, T0)
        .unwrap();
    let items = store.memory_view().unwrap().now;
    assert!(items.is_empty(), "{items:?}");
    let conn = rusqlite::Connection::open(store.root().join(db::DB_FILE)).unwrap();
    let count: u32 = conn
        .query_row(
            "SELECT count(*) FROM memory_messages WHERE session = ?1",
            [first.id.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
    assert!(!on_disk(store.root(), sole));
    assert!(!on_disk(store.root(), "Shared event"));
}

/// Two moved sessions: `s-1` forgotten, `s-2` with a real rebuild checkpoint.
fn forgotten_pair() -> ForgottenPair {
    let dir = private_tempdir();
    let store = Store::open(dir.path().join("store"));
    let redactor = Redactor::new([]);
    let forgotten = session("s-1", T0);
    let live = session("s-2", T0 + time::Duration::hours(1));
    store
        .settle_pass(
            &forgotten.id,
            Some(forgotten.clone()),
            false,
            None,
            &redactor,
        )
        .unwrap();
    store
        .settle_pass(&live.id, Some(live.clone()), false, None, &redactor)
        .unwrap();
    let cite = Cite {
        session: forgotten.id.clone(),
        message: None,
        at: T0,
        prompt_sha256: "0".repeat(64),
        line: 1,
        cwd: String::from("/work"),
    };
    store
        .settle(&Settle::ForgetSession(forgotten.id.clone()), &cite, T0)
        .unwrap();
    let mut rebuilt = live.clone();
    rebuilt.summary = LIVE_CHECKPOINT.to_owned();
    let encoded = codec::encode_session(Path::new("record"), &rebuilt).unwrap();
    let text = std::str::from_utf8(&encoded).unwrap();
    stage_legacy_checkpoint(store.root(), "s-2", text, None);
    ForgottenPair {
        dir,
        store,
        forgotten,
    }
}

/// The pre-batch checkpoint writer: insert by provider id, with no forgotten check.
fn stage_legacy_checkpoint(root: &Path, session: &str, record: &str, user_version: Option<u32>) {
    let conn = rusqlite::Connection::open(root.join(db::DB_FILE)).unwrap();
    let inserted = conn
        .execute(
            "INSERT INTO rebuild_checkpoints (session, record, created)
             SELECT id, ?2, '2026-11-01T00:00:00Z' FROM sessions
             WHERE provider_session = ?1",
            (session, record),
        )
        .unwrap();
    assert_eq!(inserted, 1, "the legacy writer found the session row");
    if let Some(version) = user_version {
        conn.execute_batch(db::REMOVE_GROUP_CAPTURE_SCHEMA).unwrap();
        conn.execute_batch(
            "ALTER TABLE entries DROP COLUMN decision; ALTER TABLE entries DROP COLUMN item;",
        )
        .unwrap();
        if version == 6 {
            // Remove the schema-9 group tables and schema-7 entry column
            // before replaying the upgrades from version 6.
            conn.execute_batch(
                "DROP TABLE group_members; DROP TABLE group_seats; DROP TABLE groups;
                 ALTER TABLE entries DROP COLUMN handoff_mode;",
            )
            .unwrap();
        }
        conn.pragma_update(None, "user_version", version).unwrap();
    }
}

fn checkpoint_record(root: &Path, session: &str) -> Option<String> {
    let conn = rusqlite::Connection::open_with_flags(
        root.join(db::DB_FILE),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    match conn.query_row(
        "SELECT c.record FROM rebuild_checkpoints c
         JOIN sessions s ON s.id = c.session
         WHERE s.provider_session = ?1",
        [session],
        |row| row.get(0),
    ) {
        Ok(text) => Some(text),
        Err(rusqlite::Error::QueryReturnedNoRows) => None,
        Err(err) => panic!("read checkpoint: {err}"),
    }
}

fn user_version(root: &Path) -> u32 {
    db::meta(root).unwrap().unwrap().0
}

fn jsonl_text(store: &Store, target: &Path) -> String {
    store.export(target, ExportFormat::Jsonl).unwrap();
    let mut out = String::new();
    for entry in fs::read_dir(target).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            out.push_str(&fs::read_to_string(&path).unwrap());
        }
    }
    out
}

#[test]
fn jsonl_export_omits_a_preexisting_forgotten_checkpoint_until_upgrade_erases_it() {
    let pair = forgotten_pair();
    let root = pair.store.root().to_path_buf();
    // Schema 6 predates handoff_mode and can still hold the row. Version 8 deletes it.
    stage_legacy_checkpoint(&root, "s-1", STALE_CHECKPOINT, Some(6));
    assert_eq!(user_version(&root), 6);
    let stale = checkpoint_record(&root, "s-1").unwrap();
    assert!(stale.contains(STALE_CHECKPOINT));
    let live = checkpoint_record(&root, "s-2").unwrap();
    assert!(live.contains(LIVE_CHECKPOINT));

    let exported = jsonl_text(&pair.store, &pair.dir.path().join("export"));
    assert!(
        !exported.contains(STALE_CHECKPOINT),
        "JSONL export included the forgotten checkpoint before any later write: {exported}"
    );
    assert!(
        exported.contains(LIVE_CHECKPOINT),
        "JSONL export dropped the live session's checkpoint: {exported}"
    );
    // The export is a read: the row and the schema version are unchanged.
    assert_eq!(user_version(&root), 6);
    assert!(
        checkpoint_record(&root, "s-1")
            .unwrap()
            .contains(STALE_CHECKPOINT)
    );

    pair.store
        .write_messages(
            &[NewMessage {
                session: "s-9".parse().unwrap(),
                message: String::from("m-unrelated"),
                role: Speaker::User,
                at: T0,
                source_order: None,
                text: String::from("an unrelated note"),
            }],
            &Redactor::default(),
        )
        .unwrap();
    assert_eq!(user_version(&root), 42);
    assert_eq!(checkpoint_record(&root, "s-1"), None);
    assert!(
        checkpoint_record(&root, "s-2")
            .unwrap()
            .contains(LIVE_CHECKPOINT)
    );
    assert!(
        !on_disk(&root, STALE_CHECKPOINT),
        "the stale plaintext is still in the store"
    );
    assert!(on_disk(&root, LIVE_CHECKPOINT));
}

#[test]
fn forgetting_again_erases_a_stale_checkpoint_and_keeps_a_live_one() {
    let pair = forgotten_pair();
    let root = pair.store.root().to_path_buf();
    let version = user_version(&root);
    stage_legacy_checkpoint(&root, "s-1", STALE_CHECKPOINT, None);
    assert!(
        checkpoint_record(&root, "s-1")
            .unwrap()
            .contains(STALE_CHECKPOINT)
    );
    let exported = jsonl_text(&pair.store, &pair.dir.path().join("export"));
    assert!(!exported.contains(STALE_CHECKPOINT), "{exported}");
    assert!(exported.contains(LIVE_CHECKPOINT), "{exported}");
    assert!(
        checkpoint_record(&root, "s-1")
            .unwrap()
            .contains(STALE_CHECKPOINT)
    );

    let cite = Cite {
        session: pair.forgotten.id.clone(),
        message: None,
        at: T0,
        prompt_sha256: "0".repeat(64),
        line: 1,
        cwd: String::from("/work"),
    };
    let again = pair
        .store
        .settle(&Settle::ForgetSession(pair.forgotten.id.clone()), &cite, T0)
        .unwrap();
    assert!(
        matches!(again, Settled::SessionForgetRepaired { .. }),
        "a repeated forget still reports already forgotten: {again:?}"
    );
    assert_eq!(user_version(&root), version);
    assert_eq!(checkpoint_record(&root, "s-1"), None);
    assert!(
        checkpoint_record(&root, "s-2")
            .unwrap()
            .contains(LIVE_CHECKPOINT)
    );
    assert!(!on_disk(&root, STALE_CHECKPOINT));
    assert!(on_disk(&root, LIVE_CHECKPOINT));
}

#[test]
fn schema_eight_cleanup_retries_after_a_reader_releases_the_wal() {
    let pair = forgotten_pair();
    let root = pair.store.root().to_path_buf();
    stage_legacy_checkpoint(&root, "s-1", STALE_CHECKPOINT, Some(6));
    let reader = rusqlite::Connection::open(root.join(db::DB_FILE)).unwrap();
    reader.execute_batch("BEGIN").unwrap();
    let _: i64 = reader
        .query_row("SELECT count(*) FROM rebuild_checkpoints", [], |row| {
            row.get(0)
        })
        .unwrap();
    let store = Store::open(&root).with_lock_wait(std::time::Duration::from_millis(50));
    let write = || {
        store.write_messages(
            &[NewMessage {
                session: "s-9".parse().unwrap(),
                message: String::from("retry"),
                role: Speaker::User,
                at: T0,
                source_order: None,
                text: String::from("unrelated"),
            }],
            &Redactor::default(),
        )
    };
    let exported = jsonl_text(&store, &pair.dir.path().join("before-retry"));
    assert!(!exported.contains(STALE_CHECKPOINT));
    assert!(exported.contains(LIVE_CHECKPOINT));
    assert!(write().is_err(), "a reader must prevent completing cleanup");
    let exported = jsonl_text(&store, &pair.dir.path().join("during-retry"));
    assert!(!exported.contains(STALE_CHECKPOINT));
    assert!(exported.contains(LIVE_CHECKPOINT));
    reader.execute_batch("ROLLBACK").unwrap();
    drop(reader);
    write().unwrap();
    assert_eq!(checkpoint_record(&root, "s-1"), None);
    assert!(
        checkpoint_record(&root, "s-2")
            .unwrap()
            .contains(LIVE_CHECKPOINT)
    );
    assert!(!on_disk(&root, STALE_CHECKPOINT));
    let exported = jsonl_text(&store, &pair.dir.path().join("after-retry"));
    assert!(!exported.contains(STALE_CHECKPOINT));
    assert!(exported.contains(LIVE_CHECKPOINT));
}

#[test]
fn schema_nine_retries_cleanup_left_by_an_older_writer() {
    let pair = forgotten_pair();
    let root = pair.store.root().to_path_buf();
    stage_legacy_checkpoint(&root, "s-1", STALE_CHECKPOINT, Some(9));
    let reader = rusqlite::Connection::open(root.join(db::DB_FILE)).unwrap();
    reader.execute_batch("BEGIN").unwrap();
    let _: i64 = reader
        .query_row("SELECT count(*) FROM rebuild_checkpoints", [], |row| {
            row.get(0)
        })
        .unwrap();
    let old_writer = rusqlite::Connection::open(root.join(db::DB_FILE)).unwrap();
    old_writer.busy_timeout(std::time::Duration::ZERO).unwrap();
    old_writer
        .execute_batch(
            "PRAGMA secure_delete = ON; DELETE FROM rebuild_checkpoints \
             WHERE session IN (SELECT id FROM sessions WHERE forgotten IS NOT NULL);",
        )
        .unwrap();
    let busy: i64 = old_writer
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))
        .unwrap();
    assert_ne!(busy, 0);
    drop(old_writer);
    assert!(on_disk(&root, STALE_CHECKPOINT));
    let store = Store::open(&root).with_lock_wait(std::time::Duration::from_millis(50));
    let write = || {
        store.write_messages(
            &[NewMessage {
                session: "s-9".parse().unwrap(),
                message: String::from("retry"),
                role: Speaker::User,
                at: T0,
                source_order: None,
                text: String::from("unrelated"),
            }],
            &Redactor::default(),
        )
    };
    assert!(write().is_err());
    assert_eq!(user_version(&root), 9);
    let exported = jsonl_text(&store, &pair.dir.path().join("old-before"));
    assert!(!exported.contains(STALE_CHECKPOINT));
    assert!(exported.contains(LIVE_CHECKPOINT));
    reader.execute_batch("ROLLBACK").unwrap();
    drop(reader);
    write().unwrap();
    assert_eq!(user_version(&root), 42);
    assert!(!on_disk(&root, STALE_CHECKPOINT));
    assert!(
        checkpoint_record(&root, "s-2")
            .unwrap()
            .contains(LIVE_CHECKPOINT)
    );
}

#[test]
fn unrelated_write_without_forgets_does_not_read_session_payloads() {
    let (_dir, store) = file_store();
    let conn = rusqlite::Connection::open(store.root().join(db::DB_FILE)).unwrap();
    // Invalid UTF-8 makes fetching segment text fail, while SQLite can still
    // store it as TEXT. This detects a payload read without timing assumptions.
    let changed = conn
        .execute("UPDATE segments SET text = CAST(x'80' AS TEXT)", [])
        .unwrap();
    assert!(changed > 0, "fixture must contain a segment");
    drop(conn);
    assert!(
        store.load_sessions().is_err(),
        "the poisoned text detects a full load"
    );
    store
        .with_conn(|conn, path| {
            conn.execute("UPDATE meta SET created = created", [])
                .map_err(|error| db::db_error("update", path, error))?;
            Ok(())
        })
        .unwrap();
}

#[test]
fn resolve_with_extra_ids_expands_unique_prefixes_and_refuses_ambiguity() {
    let (_dir, store) = file_store();
    let stored: SessionId = "0b8ef4a6-0c6a-4d77-9c41-000000000002".parse().unwrap();
    store
        .update_control(|state| control::switch(state, &stored, &Switch::On, T0))
        .unwrap();
    let extra_only = String::from("9999aaaa-1111-4222-8333-444455556666");
    let colliding_extra = String::from("0b8ef4a6-ffff-4000-8000-000000000099");
    let extra = vec![
        extra_only.clone(),
        colliding_extra.clone(),
        stored.to_string(),
    ];

    // Extra-only id resolves from a 4+ char prefix.
    let prefix: SessionId = "9999aaaa".parse().unwrap();
    assert_eq!(
        store
            .resolve_session_or_typed_with(&prefix, &extra)
            .unwrap(),
        extra_only.parse::<SessionId>().unwrap()
    );
    let rel: crate::Related = "session:9999aaaa".parse().unwrap();
    assert_eq!(
        store.resolve_relateds_with(&[rel], &extra).unwrap(),
        vec![format!("session:{extra_only}").parse().unwrap()]
    );

    // Same id in both the store and `extra_ids` deduplicates without ambiguity.
    let stored_prefix: SessionId = "0b8ef4a6-0c6a".parse().unwrap();
    assert_eq!(
        store
            .resolve_session_or_typed_with(&stored_prefix, &extra)
            .unwrap(),
        stored
    );

    // Shared prefix across a store session (`stored`) and `extra_ids`
    // (`colliding_extra`) is ambiguous.
    let ambig: SessionId = "0b8ef4a6".parse().unwrap();
    let err = store
        .resolve_session_or_typed_with(&ambig, &extra)
        .unwrap_err();
    assert_eq!(code(&err), "id_ambiguous");
    let rel_ambig: crate::Related = "session:0b8ef4a6".parse().unwrap();
    let err = store
        .resolve_relateds_with(&[rel_ambig], &extra)
        .unwrap_err();
    assert_eq!(code(&err), "id_ambiguous");

    // Unknown 4+ char prefix stays as typed.
    let unknown: SessionId = "deadbeef".parse().unwrap();
    assert_eq!(
        store
            .resolve_session_or_typed_with(&unknown, &extra)
            .unwrap(),
        unknown
    );
}

#[test]
fn typed_metadata_update_changes_only_the_named_record_fields() {
    let (_dir, store) = file_store();
    let id = s1();
    let before = store.session(&id).unwrap().record;
    store
        .update_session_metadata(&id, "project", "water-economy", &Redactor::default())
        .unwrap();
    store
        .update_session_metadata(&id, "title", "Water economy study", &Redactor::default())
        .unwrap();
    let after = store.session(&id).unwrap().record;
    assert_eq!(after.project.as_str(), "water-economy");
    assert_eq!(after.title, "Water economy study");
    assert_eq!(after.log, before.log);
    assert!(
        store
            .update_session_metadata(&id, "project", "bad project", &Redactor::default())
            .is_err()
    );
    assert_eq!(
        store.session(&id).unwrap().record.project.as_str(),
        "water-economy"
    );
}

/// An active `open-item` entry whose answer was typed in `session`.
fn answered_item(id: &str, session: &str, words: &str) -> crate::Entry {
    let mut item = scribe_store::fixture::entry(id, T0);
    item.content = String::from("Restart the dashboard");
    item.author = crate::Author::agent("0-chief".parse().unwrap());
    item.content_from = crate::ContentFrom::Agent;
    item.cite = None;
    item.said.clear();
    item.item = Some(crate::OpenItem {
        asked_by: "0-chief".parse().unwrap(),
        options: Vec::new(),
        recommended: None,
        why: None,
        blocked: String::from("the restart"),
        answer_in: crate::AnswerIn::Any,
        answer: Some(crate::ItemAnswer {
            words: words.to_owned(),
            session: session.parse().unwrap(),
            at: T0,
            recorded_by: "0-aide".parse().unwrap(),
        }),
        closed: None,
    });
    item
}

#[test]
fn forgetting_a_session_erases_its_open_item_answers_live_and_archived() {
    let dir = private_tempdir();
    let root = dir.path().join("store");
    let gone = "restart it after the freeze lifts";
    let kept = "leave the dashboard alone for now";
    let mut other = session("s-2", T0);
    other.title = String::from("another session");
    seed(
        &root,
        &Seed {
            sessions: vec![session("s-1", T0), other],
            entries: vec![
                answered_item("open-item-1", "s-1", gone),
                answered_item("open-item-2", "s-2", kept),
            ],
            ..Seed::default()
        },
    );
    // The same items as a phase-7 move archived them, imported by the next
    // write.
    for (id, session, words) in [("open-item-1", "s-1", gone), ("open-item-2", "s-2", kept)] {
        let rel = format!("pre-sqlite-2026-11-01/entries/open-item/{id}.md");
        let bytes =
            codec::encode_entry(&root.join(&rel), &answered_item(id, session, words)).unwrap();
        put(&root, &rel, std::str::from_utf8(&bytes).unwrap());
    }
    let store = Store::open(&root);
    let cite = Cite {
        session: s1(),
        message: None,
        at: T0,
        prompt_sha256: "0".repeat(64),
        line: 1,
        cwd: String::from("/work"),
    };

    store
        .settle(&Settle::ForgetSession(s1()), &cite, T0)
        .unwrap();

    let forgotten = store.resolve_entry("open-item-1").unwrap();
    assert_eq!(forgotten.item.as_ref().unwrap().answer, None);
    assert_eq!(
        crate::ItemState::of(&forgotten),
        Some(crate::ItemState::Open)
    );
    let unrelated = store.resolve_entry("open-item-2").unwrap();
    assert_eq!(unrelated.item.unwrap().answer.unwrap().words, kept);
    assert!(!on_disk(&root, gone), "the forgotten words remain on disk");
    assert!(on_disk(&root, kept));
    let answer = crate::ItemAnswer {
        words: gone.to_owned(),
        session: s1(),
        at: T0,
        recorded_by: "0-aide".parse().unwrap(),
    };
    let refused = store
        .answer_open_item("open-item-1", answer, T0, &Redactor::new([]))
        .unwrap_err();
    assert_eq!(code(&refused), "session_forgotten");
    assert!(!on_disk(&root, gone));
}

#[test]
fn open_candidates_enforces_legacy_writes_used_alongside_per_tag_counts() {
    use crate::app::proposal::MAX_COLLECTED;
    use crate::claim::PassClaim;
    use crate::entry::Outcome;
    use crate::proposal::{Admitted, EntryCandidate};
    use std::collections::BTreeMap;

    let make_claim =
        |record: &SessionRecord, tag: &str, role: Speaker, msg: &str, quote: &str| PassClaim {
            candidate: EntryCandidate {
                tag: tag.parse().unwrap(),
                role,
                quote: quote.to_owned(),
                context: Some(format!(
                    "The speaker raised this during the session. {quote}"
                )),
                statement: None,
                subject: Some(format!("{tag} item {msg}")),
                evidence: None,
                cite: Cite {
                    session: record.id.clone(),
                    message: Some(msg.to_owned()),
                    at: T0,
                    prompt_sha256: "0".repeat(64),
                    line: 1,
                    cwd: record.cwd.clone(),
                },
                project: record.project.clone(),
                provider: record.provider.clone(),
                host: record.host.clone(),
                admitted: Some(Admitted {
                    trigger: String::from(if tag == "orbit" {
                        "orbit"
                    } else {
                        "you need to"
                    }),
                    matched: String::from(if tag == "orbit" {
                        "orbit"
                    } else {
                        "You need to"
                    }),
                    criteria: None,
                }),
            },
            turn: quote.to_owned(),
            outcome: Some(Outcome::open()),
            outcome_turn: None,
        };

    const CONFIG: &str = r#"[tags.orbit]
description = "Orbit observations"
[tags.orbit.capture]
route = "write"
from = "user"
triggers = ["orbit"]
criteria = "Any orbit observation."

[tags.todo]
description = "Follow-up items"
[tags.todo.capture]
route = "write"
from = "assistant"
triggers = ["you need to"]
criteria = "Any follow-up action."
"#;

    let setup_store = |name: &str| {
        let dir = private_tempdir();
        let root = dir.path().join("store");
        put(&root, "config.toml", CONFIG);
        let store = Store::open(&root);
        let id: SessionId = name.parse().unwrap();
        store
            .update_control(|state| control::switch(state, &id, &Switch::On, T0))
            .unwrap();
        (dir, store, session(name, T0))
    };

    let redactor = Redactor::default();
    let orbit_quotes = [
        ("u-o1", "The orbit scheduler drops idle workers nightly."),
        (
            "u-o2",
            "The orbit dashboard hides retry timestamps on receipts.",
        ),
        (
            "u-o3",
            "The orbit lockfile lingers after a killed subshell.",
        ),
    ];
    let todo_quotes = [
        (
            "a-t1",
            "You need to rotate the staging webhook secret soon.",
        ),
        ("a-t2", "You need to confirm the DNS TXT record manually."),
        (
            "a-t3",
            "You need to sign the hardware release manifest today.",
        ),
    ];

    // Spent legacy cursor (legacy_writes_used == MAX_COLLECTED, writes == 0):
    // store lock rejects all write claims even when written_by_tag is empty.
    let (_d0, store0, rec0) = setup_store("s-legacy-spent");
    let claims0 = vec![
        make_claim(
            &rec0,
            "orbit",
            Speaker::User,
            orbit_quotes[0].0,
            orbit_quotes[0].1,
        ),
        make_claim(
            &rec0,
            "todo",
            Speaker::Assistant,
            todo_quotes[0].0,
            todo_quotes[0].1,
        ),
    ];
    let written0 = store0
        .write_pass_window(
            rec0,
            None,
            PassWrite::Checkpoint,
            PassWindow {
                candidates: &claims0,
                written_by_tag: &BTreeMap::new(),
                legacy_writes_used: MAX_COLLECTED,
                memory: None,
                messages: &[],
                coverage: None,
            },
            &redactor,
        )
        .unwrap();
    assert!(written0.written_entries.is_empty(), "{written0:?}");

    // Partial legacy cursor (legacy_writes_used == 2, writes == 1):
    // window 2 writes at most 1 orbit claim; window 3 with written_by_tag["orbit"] == 1
    // blocks further orbit writes and admits at most 1 todo write.
    let (_d1, store1, rec1) = setup_store("s-legacy-partial");
    let claims1_w2 = vec![
        make_claim(
            &rec1,
            "orbit",
            Speaker::User,
            orbit_quotes[0].0,
            orbit_quotes[0].1,
        ),
        make_claim(
            &rec1,
            "orbit",
            Speaker::User,
            orbit_quotes[1].0,
            orbit_quotes[1].1,
        ),
    ];
    let written1_w2 = store1
        .write_pass_window(
            rec1.clone(),
            None,
            PassWrite::Checkpoint,
            PassWindow {
                candidates: &claims1_w2,
                written_by_tag: &BTreeMap::new(),
                legacy_writes_used: MAX_COLLECTED - 1,
                memory: None,
                messages: &[],
                coverage: None,
            },
            &redactor,
        )
        .unwrap();
    assert_eq!(written1_w2.written_entries.len(), 1);
    assert_eq!(written1_w2.written_entries[0].tag().as_str(), "orbit");

    let mut rec1_w3 = rec1.clone();
    rec1_w3.updated = T0 + time::Duration::minutes(1);
    let claims1_w3 = vec![
        make_claim(
            &rec1_w3,
            "orbit",
            Speaker::User,
            orbit_quotes[2].0,
            orbit_quotes[2].1,
        ),
        make_claim(
            &rec1_w3,
            "todo",
            Speaker::Assistant,
            todo_quotes[0].0,
            todo_quotes[0].1,
        ),
        make_claim(
            &rec1_w3,
            "todo",
            Speaker::Assistant,
            todo_quotes[1].0,
            todo_quotes[1].1,
        ),
    ];
    let prior_w3 = BTreeMap::from([(String::from("orbit"), 1_usize)]);
    let written1_w3 = store1
        .write_pass_window(
            rec1_w3,
            Some(rec1.updated),
            PassWrite::Settle(false),
            PassWindow {
                candidates: &claims1_w3,
                written_by_tag: &prior_w3,
                legacy_writes_used: MAX_COLLECTED - 1,
                memory: None,
                messages: &[],
                coverage: None,
            },
            &redactor,
        )
        .unwrap();
    assert_eq!(written1_w3.written_entries.len(), 1);
    assert_eq!(written1_w3.written_entries[0].tag().as_str(), "todo");

    // New cursor (legacy_writes_used == 0): exhausted orbit still leaves todo
    // its full MAX_COLLECTED independent allowance.
    let (_d2, store2, rec2) = setup_store("s-new-cursor");
    let claims2 = vec![
        make_claim(
            &rec2,
            "orbit",
            Speaker::User,
            orbit_quotes[0].0,
            orbit_quotes[0].1,
        ),
        make_claim(
            &rec2,
            "todo",
            Speaker::Assistant,
            todo_quotes[0].0,
            todo_quotes[0].1,
        ),
        make_claim(
            &rec2,
            "todo",
            Speaker::Assistant,
            todo_quotes[1].0,
            todo_quotes[1].1,
        ),
        make_claim(
            &rec2,
            "todo",
            Speaker::Assistant,
            todo_quotes[2].0,
            todo_quotes[2].1,
        ),
    ];
    let prior_new = BTreeMap::from([(String::from("orbit"), MAX_COLLECTED)]);
    let written2 = store2
        .write_pass_window(
            rec2,
            None,
            PassWrite::Settle(false),
            PassWindow {
                candidates: &claims2,
                written_by_tag: &prior_new,
                legacy_writes_used: 0,
                memory: None,
                messages: &[],
                coverage: None,
            },
            &redactor,
        )
        .unwrap();
    assert_eq!(written2.written_entries.len(), MAX_COLLECTED);
    assert!(
        written2
            .written_entries
            .iter()
            .all(|id| id.tag().as_str() == "todo")
    );
}
