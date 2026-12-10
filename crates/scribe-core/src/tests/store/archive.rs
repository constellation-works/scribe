//! The archive tables (2_design.md §15.7, §15.9 phase 8): the files a
//! phase-7 move left, imported once by the next write and then removed,
//! and `forget` erasing from them as it erases from the live rows.

use scribe_store::fixture::{T0, session};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use super::{Seed, on_disk, private_tempdir, seed};
use crate::ProposalVerbs;
use crate::app::store::MigrateTestWrites;
use crate::consistency::{Settle, Settled};
use crate::control::{self, Switch};
use crate::entry::{Cite, Entry};
use crate::session::SessionId;
use crate::store::{Store, codec, db};
use crate::testing::StoreTestInternals;

const ARCHIVE: &str = "pre-sqlite-2026-10-01";

/// Words only the forgotten session's record holds.
const SESSION_WORDS: &str = "the forgotten session planned the offsite";

/// Words only the other session's record holds.
const KEPT_SESSION_WORDS: &str = "the kept session tuned the build cache";

/// Words only the forgotten entry holds.
const ENTRY_WORDS: &str = "the dashboard password rotates on fridays";

/// Words only the unrelated entry holds.
const KEPT_ENTRY_WORDS: &str = "the release train leaves on tuesdays";

/// A free-text extra a legacy audit line carried.
const AUDIT_EXTRA: &str = "said the offsite is in lisbon";

/// Write `bytes` at `rel` under `root`, creating owner-only directories.
fn put(root: &Path, rel: &str, bytes: &[u8]) {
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
    fs::write(&path, bytes).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    }
}

fn id(text: &str) -> SessionId {
    text.parse().unwrap()
}

fn cite(session: &str) -> Cite {
    Cite {
        session: id(session),
        message: Some(String::from("m-1")),
        at: T0,
        prompt_sha256: "0".repeat(64),
        line: 1,
        cwd: String::from("/work"),
    }
}

fn record(text: &str, words: &str) -> crate::SessionRecord {
    let mut record = session(text, T0);
    record.summary = words.to_owned();
    record
}

/// Daniel's entry `n`, typed in `session`.
fn entry(count: u32, session: &str, words: &str) -> Entry {
    let mut entry = scribe_store::fixture::entry(&format!("preferences-{count}"), T0);
    entry.content = words.to_owned();
    entry.said = format!("#scribe preferences: {words}");
    entry.cite = Some(cite(session));
    entry
}

/// A store with live sessions `s-1` and `s-2` and entries 1 to 3, and the
/// archive a phase-7 move left of the same records, a `control.json` and
/// an `audit.jsonl` whose first line concerns `s-1`.
fn store_with_archive(root: &Path) -> Store {
    archive_store(
        root,
        vec![
            entry(1, "s-1", "typed in the forgotten session"),
            entry(2, "s-2", KEPT_ENTRY_WORDS),
            entry(3, "s-2", ENTRY_WORDS),
        ],
        &[],
    )
}

/// [`store_with_archive`] over `entries`, with `extra_audit` lines appended
/// to the archived audit file.
fn archive_store(root: &Path, entries: Vec<Entry>, extra_audit: &[Value]) -> Store {
    let sessions = vec![
        record("s-1", SESSION_WORDS),
        record("s-2", KEPT_SESSION_WORDS),
    ];
    let store = seed(
        root,
        &Seed {
            sessions: sessions.clone(),
            entries: entries.clone(),
            ..Seed::default()
        },
    );
    for record in &sessions {
        let rel = format!("{ARCHIVE}/sessions/2026/11/{}.md", record.id);
        put(
            root,
            &rel,
            &codec::encode_session(&root.join(&rel), record).unwrap(),
        );
    }
    for entry in &entries {
        let rel = format!("{ARCHIVE}/entries/preferences/{}.md", entry.id);
        put(
            root,
            &rel,
            &codec::encode_entry(&root.join(&rel), entry).unwrap(),
        );
    }
    put(
        root,
        &format!("{ARCHIVE}/control.json"),
        concat!(
            r#"{"format": 26, "codex_cursors": {}, "sessions": "#,
            r#"{"s-1": {"on": false, "due": false}, "s-2": {"on": false, "due": false}}}"#,
        )
        .as_bytes(),
    );
    let mut audit = format!(
        "{}\n{}\n",
        serde_json::json!({
            "format": 3,
            "at": "2026-10-01T12:00:00Z",
            "command": "entry retire",
            "status": "success",
            "target": "preferences-1",
            "error_code": null,
            "author": "opus",
            "instruction_session": "s-1",
            "instruction_message": "m-1",
            "duration_ms": 5,
            "note": AUDIT_EXTRA,
        }),
        serde_json::json!({
            "format": 1,
            "at": "2026-09-26T12:00:00Z",
            "command": "hook stop",
            "status": "success",
            "target": null,
            "error_code": null,
            "duration_ms": 3,
            "note": "an unrelated extra",
        }),
    );
    for line in extra_audit {
        audit.push_str(&format!("{line}\n"));
    }
    put(root, &format!("{ARCHIVE}/audit.jsonl"), audit.as_bytes());
    store
}

/// Every archived record, by (path, line).
fn archived(root: &Path) -> BTreeMap<(String, u32), (String, Value)> {
    let conn = rusqlite::Connection::open(root.join(db::DB_FILE)).unwrap();
    conn.prepare("SELECT path, line, kind, record FROM archive_records")
        .unwrap()
        .query_map([], |row| {
            let record: String = row.get(3)?;
            Ok((
                (row.get(0)?, row.get(1)?),
                (row.get(2)?, serde_json::from_str(&record).unwrap()),
            ))
        })
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

fn kinds(root: &Path) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    for (kind, _) in archived(root).values() {
        *out.entry(kind.clone()).or_default() += 1;
    }
    out
}

fn holds(root: &Path, needle: &str) -> bool {
    archived(root)
        .values()
        .any(|(_, record)| record.to_string().contains(needle))
}

/// The next write imports the archive whole, checks its counts, and
/// removes the files; nothing reads the files again.
#[test]
fn the_next_write_imports_an_archive_once_and_removes_its_files() {
    let dir = private_tempdir();
    let root = dir.path().join("store");
    let store = store_with_archive(&root);
    store
        .update_control(|state| control::switch(state, &id("s-9"), &Switch::On, T0))
        .unwrap();
    assert!(!root.join(ARCHIVE).exists(), "the files are removed");
    let expected: BTreeMap<String, usize> =
        [("audit", 2), ("control", 1), ("entry", 3), ("session", 2)]
            .into_iter()
            .map(|(key, count)| (key.to_owned(), count))
            .collect();
    assert_eq!(kinds(&root), expected);
    let session = &archived(&root)[&(String::from("sessions/2026/11/s-1.md"), 0)].1;
    assert_eq!(session["front"]["id"], "s-1");
    assert!(session["body"].as_str().unwrap().contains(SESSION_WORDS));
    let line = &archived(&root)[&(String::from("audit.jsonl"), 1)].1;
    assert_eq!(line["note"], AUDIT_EXTRA);

    // A second write imports nothing more.
    store
        .update_control(|state| control::switch(state, &id("s-9"), &Switch::Off, T0))
        .unwrap();
    assert_eq!(kinds(&root), expected);
    let err = store.migrate_store(T0).unwrap_err();
    assert_eq!(err.code(), "migrate_blocked", "{err:?}");
}

/// Finder metadata is not imported as a record, but archive cleanup still
/// removes it from the archive root and nested directories.
#[test]
fn migration_removes_finder_metadata_from_archives() {
    let dir = private_tempdir();
    let root = dir.path().join("store");
    let store = store_with_archive(&root);
    let finder_files = [
        format!("{ARCHIVE}/.DS_Store"),
        format!("{ARCHIVE}/entries/.DS_Store"),
        format!("{ARCHIVE}/entries/preferences/._finder-resource"),
    ];
    for rel in &finder_files {
        put(&root, rel, b"Finder metadata must not be imported");
    }

    let moved = store.migrate_store(T0).unwrap();
    assert_eq!((moved.archives, moved.archived), (1, 8));
    assert!(!root.join(ARCHIVE).exists(), "the archive is removed");
    let records = archived(&root);
    assert_eq!(records.len(), 8, "Finder files are not archive records");
    for rel in &finder_files {
        assert!(
            !records.keys().any(|(path, _)| path == rel),
            "Finder metadata {rel} was imported"
        );
    }

    store
        .update_control(|state| control::switch(state, &id("s-9"), &Switch::On, T0))
        .unwrap();
}

/// Forgetting a session erases its record and its words from the archive
/// and drops a legacy audit line's free-text extras, keeping the line's
/// audit fields; the other session's records are kept whole.
#[test]
fn forgetting_a_session_erases_it_from_the_archive_and_keeps_unrelated_records() {
    let dir = private_tempdir();
    let root = dir.path().join("store");
    let store = store_with_archive(&root);
    let settled = store
        .settle(&Settle::ForgetSession(id("s-1")), &cite("s-2"), T0)
        .unwrap();
    assert!(
        matches!(settled, Settled::SessionForgotten(ref forget) if forget.files == 1),
        "{settled:?}"
    );
    assert!(!root.join(ARCHIVE).exists());

    let records = archived(&root);
    assert!(!records.contains_key(&(String::from("sessions/2026/11/s-1.md"), 0)));
    assert!(!holds(&root, SESSION_WORDS));
    assert!(!on_disk(&root, SESSION_WORDS), "no page keeps the record");
    assert!(
        holds(&root, KEPT_SESSION_WORDS),
        "the other session is kept"
    );
    assert!(holds(&root, KEPT_ENTRY_WORDS));
    let control = &records[&(String::from("control.json"), 0)].1;
    assert!(control["sessions"].get("s-1").is_none());
    assert!(control["sessions"].get("s-2").is_some());

    let line = &records[&(String::from("audit.jsonl"), 1)].1;
    assert_eq!(line["command"], "entry retire");
    assert_eq!(line["at"], "2026-10-01T12:00:00Z");
    assert_eq!(line["instruction_session"], "s-1");
    assert_eq!(line["duration_ms"], 5);
    assert!(line.get("note").is_none(), "{line}");
    assert!(!on_disk(&root, AUDIT_EXTRA));
    let other = &records[&(String::from("audit.jsonl"), 2)].1;
    assert_eq!(
        other["note"], "an unrelated extra",
        "an unrelated line is kept"
    );
}

/// Forgetting an entry erases its words from the archived entry, wherever
/// the archive holds them, and keeps every other archived entry.
#[test]
fn forgetting_an_entry_erases_its_text_from_the_archive_and_keeps_others() {
    let dir = private_tempdir();
    let root = dir.path().join("store");
    let store = store_with_archive(&root);
    store
        .settle(
            &Settle::Forget("preferences-3".parse().unwrap()),
            &cite("s-2"),
            T0,
        )
        .unwrap();
    assert!(!root.join(ARCHIVE).exists());
    assert!(!holds(&root, ENTRY_WORDS));
    assert!(!on_disk(&root, ENTRY_WORDS), "no page keeps the words");
    assert!(holds(&root, KEPT_ENTRY_WORDS));
    assert!(holds(&root, KEPT_SESSION_WORDS));
    assert!(holds(&root, SESSION_WORDS));
    assert_eq!(kinds(&root)["audit"], 2);
}

/// An idea the session pass wrote, with `outcome`.
fn idea(count: u32, words: &str, outcome: crate::Outcome) -> Entry {
    let mut other_entry = entry(count, "s-2", words);
    other_entry.author = crate::Author::session_pass();
    other_entry.stated_by = Some(crate::Author::session_pass());
    other_entry.said = String::new();
    other_entry.content_from = crate::entry::ContentFrom::Message {
        role: crate::entry::Speaker::User,
        message: String::from("m-1"),
        at: T0,
    };
    other_entry.quote = Some(format!("quote of {words}"));
    other_entry.outcome = Some(outcome);
    other_entry
}

/// Forgetting an entry erases the archived audit lines that carry its
/// outcome reason or removal quote, and keeps a line that carries only the
/// task id of another idea's outcome (a stored outcome holds a reason or a
/// task id, never both, so two ideas are forgotten).
#[test]
fn forgetting_an_entry_erases_audit_lines_with_its_free_texts_but_not_its_task_id() {
    const REASON: &str = "parked until the migration lands";
    const REMOVAL: &str = "drop that rule, it no longer applies";
    const TASK: &str = "ORB-4242";
    let audit_line = |note: &str| {
        serde_json::json!({
            "format": 1,
            "at": "2026-10-02T12:00:00Z",
            "command": "hook stop",
            "status": "success",
            "target": null,
            "error_code": null,
            "duration_ms": 3,
            "note": note,
        })
    };
    let mut parked = idea(
        3,
        ENTRY_WORDS,
        crate::Outcome {
            state: crate::OutcomeState::Parked,
            reason: Some(REASON.to_owned()),
            task: None,
        },
    );
    parked.status = crate::EntryStatus::Retired;
    parked.inactive_since = Some(T0);
    parked.retirement_reason = Some(String::from("no longer wanted"));
    parked.removal_instruction = Some(crate::Instruction {
        session: id("s-2"),
        message: String::from("m-2"),
        at: T0,
        quote: Some(REMOVAL.to_owned()),
    });
    // Simulate an older archive copy that lacks text still present on the live entry.
    let mut archived_parked = parked.clone();
    archived_parked.outcome.as_mut().unwrap().reason = None;
    archived_parked.removal_instruction.as_mut().unwrap().quote = None;
    let tasked = idea(
        4,
        "the tasked idea words",
        crate::Outcome {
            state: crate::OutcomeState::Task,
            reason: None,
            task: Some(TASK.to_owned()),
        },
    );
    let dir = private_tempdir();
    let root = dir.path().join("store");
    let store = archive_store(
        &root,
        vec![
            entry(1, "s-1", "typed in the forgotten session"),
            parked,
            tasked,
        ],
        &[
            audit_line(&format!("noted {REASON} today")),
            audit_line(&format!("noted {REMOVAL} today")),
            audit_line(&format!("tracked as {TASK}")),
        ],
    );
    let archived_entry_path = format!("{ARCHIVE}/entries/preferences/preferences-3.md");
    let archived_entry =
        codec::encode_entry(&root.join(&archived_entry_path), &archived_parked).unwrap();
    put(&root, &archived_entry_path, &archived_entry);
    for count in [3, 4] {
        store
            .settle(
                &Settle::Forget(format!("preferences-{count}").parse().unwrap()),
                &cite("s-2"),
                T0,
            )
            .unwrap();
    }
    assert!(!holds(&root, REASON), "the outcome reason is erased");
    assert!(!holds(&root, REMOVAL), "the removal quote is erased");
    assert!(holds(&root, TASK), "a line naming only the task id is kept");
}

/// A session forgotten while its archive was still files (before phase 8)
/// is erased from the archive as it is imported.
#[test]
fn an_archive_imported_after_a_forget_is_erased_on_import() {
    let dir = private_tempdir();
    let root = dir.path().join("store");
    let store = store_with_archive(&root);
    let parked = dir.path().join("parked");
    fs::rename(root.join(ARCHIVE), &parked).unwrap();
    store
        .settle(&Settle::ForgetSession(id("s-1")), &cite("s-2"), T0)
        .unwrap();
    fs::rename(&parked, root.join(ARCHIVE)).unwrap();
    store
        .update_control(|state| control::switch(state, &id("s-9"), &Switch::On, T0))
        .unwrap();
    assert!(!root.join(ARCHIVE).exists());
    assert!(!holds(&root, SESSION_WORDS));
    assert!(!holds(&root, AUDIT_EXTRA));
    assert!(holds(&root, KEPT_SESSION_WORDS));
}

/// A legacy audit line whose only free text is `note`.
fn audit_note(note: &str) -> Value {
    serde_json::json!({
        "format": 1,
        "at": "2026-10-02T12:00:00Z",
        "command": "hook stop",
        "status": "success",
        "target": null,
        "error_code": null,
        "duration_ms": 3,
        "note": note,
    })
}

/// Forgetting an open item erases its archived copy and the audit lines
/// carrying its free text, and keeps a line whose only shared word is a
/// structural value of the item: its answer location (`any`).
#[test]
fn forgetting_an_open_item_keeps_audit_lines_that_share_only_structural_words() {
    const ITEM_BODY: &str = "Restart the dashboard";
    const BLOCKED: &str = "the deploy waits on the cache";
    const STRUCTURAL_NOTE: &str = "many runners finished";
    let mut item = scribe_store::fixture::entry("open-item-4", T0);
    item.content = ITEM_BODY.to_owned();
    item.said.clear();
    item.author = crate::Author::agent("0-chief".parse().unwrap());
    item.content_from = crate::ContentFrom::Agent;
    item.cite = None;
    item.item = Some(crate::OpenItem {
        asked_by: "0-chief".parse().unwrap(),
        options: Vec::new(),
        recommended: None,
        why: None,
        blocked: BLOCKED.to_owned(),
        answer_in: crate::AnswerIn::Any,
        answer: None,
        closed: None,
    });
    let dir = private_tempdir();
    let root = dir.path().join("store");
    let store = archive_store(
        &root,
        vec![entry(1, "s-1", "typed in the forgotten session"), item],
        &[
            audit_note(STRUCTURAL_NOTE),
            audit_note(&format!("noted {BLOCKED} today")),
        ],
    );
    store
        .settle(
            &Settle::Forget("open-item-4".parse().unwrap()),
            &cite("s-2"),
            T0,
        )
        .unwrap();
    assert!(
        !holds(&root, ITEM_BODY),
        "the item's archived copy is erased"
    );
    assert!(!holds(&root, BLOCKED), "a note carrying its free text goes");
    assert!(
        holds(&root, STRUCTURAL_NOTE),
        "a note sharing only `any` stays"
    );
    assert!(holds(&root, KEPT_SESSION_WORDS));
}

/// Forgetting a decision erases the audit lines carrying its rationale and
/// its options, and keeps lines whose only shared words are its structural
/// values: the decider's name and the entry it supersedes.
#[test]
fn forgetting_a_decision_keeps_audit_lines_that_share_only_structural_words() {
    const RATIONALE: &str = "the nightly export is cheaper";
    const OPTION: &str = "weekly export";
    let mut decision = scribe_store::fixture::entry("decision-5", T0);
    decision.content = String::from("Export the notes nightly");
    decision.said.clear();
    decision.author = crate::Author::agent("0-chief".parse().unwrap());
    decision.content_from = crate::ContentFrom::Agent;
    decision.cite = None;
    decision.decision = Some(crate::Decision {
        decided_by: "0-chief".parse().unwrap(),
        rationale: Some(RATIONALE.to_owned()),
        reason_quote: None,
        options: vec![OPTION.to_owned()],
        recommended: Some(1),
        supersedes: Some("preferences-1".parse().unwrap()),
        settles: None,
    });
    let dir = private_tempdir();
    let root = dir.path().join("store");
    let store = archive_store(
        &root,
        vec![entry(1, "s-1", "typed in the forgotten session"), decision],
        &[
            audit_note(&format!("noted {RATIONALE} today")),
            audit_note(&format!("chose the {OPTION} instead")),
            audit_note("handed to 0-chief for review"),
            audit_note("see preferences-1 for context"),
        ],
    );
    store
        .settle(
            &Settle::Forget("decision-5".parse().unwrap()),
            &cite("s-2"),
            T0,
        )
        .unwrap();
    assert!(!holds(&root, RATIONALE), "the rationale's note goes");
    assert!(!holds(&root, OPTION), "the option's note goes");
    assert!(
        holds(&root, "handed to 0-chief"),
        "the decider's name stays"
    );
    assert!(holds(&root, "see preferences-1"), "a superseded id stays");
    assert!(holds(&root, KEPT_SESSION_WORDS));
}
