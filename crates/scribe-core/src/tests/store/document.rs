//! Document transactions, exports and retained archive erasure.

use std::fs;
use std::path::Path;
use time::OffsetDateTime;
use time::macros::datetime;

use super::{Seed, private_tempdir, seed};
use crate::ProposalVerbs;
use crate::annotation::{MarkRecord, MarkState};
use crate::app::store::MigrateTestWrites;
use crate::consistency::{Draft, ReapplyReport, Settle, Settled};
use crate::control::{self, Switch};
use crate::entry::{Cite, ContentFrom, Entry, EntryStatus};
use crate::error::Error;
use crate::proposal::{Proposal, ProposalKind, ProposalState, Quote};
use crate::store::{ExportFormat, Store, codec, db};
use crate::testing::StoreTestInternals;
use crate::{Author, ControlState, SessionControl, StoreTag};

const T0: OffsetDateTime = datetime!(2026-10-01 09:00 UTC);

const NOW: OffsetDateTime = datetime!(2026-11-02 06:00 UTC);

/// One audit line of each format, 1 to 5, the issue fields of formats 4
/// and 5 included: the lines a phase-7 move took into the `audit` table.
const AUDIT_FIXTURE: &str = concat!(
    r#"{"format":1,"at":"2026-09-26T12:00:00Z","command":"hook stop","status":"success","target":null,"error_code":null,"duration_ms":3}"#,
    "\n",
    r#"{"format":2,"at":"2026-09-27T12:00:00Z","command":"proposal settle","status":"success","target":"p-1","error_code":null,"author":"opus","duration_ms":4}"#,
    "\n",
    r#"{"format":3,"at":"2026-10-01T12:00:00Z","command":"entry retire","status":"failure","target":"preferences-1","error_code":"entry_not_found","author":"opus","instruction_session":"s-1","instruction_message":"m-1","duration_ms":5}"#,
    "\n",
    r#"{"format":4,"at":"2026-10-20T12:00:00Z","command":"hook user-prompt-submit","status":"success","target":"issue-1","error_code":null,"author":null,"instruction_session":null,"instruction_message":null,"issue":{"verb":"add","id":"issue-1","occurrence":1,"session":"s-1","request_message":"m-1"},"duration_ms":6}"#,
    "\n",
    r#"{"format":5,"at":"2026-11-21T09:00:00Z","command":"hook user-prompt-submit","status":"success","target":"session:s-1","error_code":null,"author":null,"issue":{"verb":"fire","session":"s-1","trigger":"root cause","request_sha256":["ab"]},"duration_ms":2}"#,
    "\n",
    // A torn last line, as a crash mid-append leaves: skipped and counted.
    r#"{"format":5,"at":"2026-11-21T09:"#,
);

#[derive(Debug, PartialEq)]
struct Kinds {
    sessions: Vec<crate::SessionRecord>,
    entries: Vec<Entry>,
    claims: Vec<Proposal>,
    tags: Vec<StoreTag>,
    marks: Vec<MarkRecord>,
    pickups: Vec<crate::action::Pickup>,
}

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

fn entry(id: &str, days: i64, content: &str) -> Entry {
    let mut entry = scribe_store::fixture::entry(id, T0 + time::Duration::days(days));
    entry.content = content.to_owned();
    entry.said = format!("#scribe {}: {content}", entry.tag);
    entry
}

fn supersedes() -> Proposal {
    Draft {
        kind: ProposalKind::Supersedes,
        older: "preferences-1".parse().unwrap(),
        newer: Some("preferences-2".parse().unwrap()),
        reason: String::from("the newer entry replaces it"),
        quotes: vec![Quote {
            entry: "preferences-1".parse().unwrap(),
            text: String::from("the release train leaves on Tuesdays"),
        }],
    }
    .into_proposal("p-1".parse().unwrap(), T0)
}

fn cite() -> Cite {
    Cite {
        session: "s-9".parse().unwrap(),
        message: Some(String::from("m-9")),
        at: NOW,
        prompt_sha256: "1".repeat(64),
        line: 1,
        cwd: String::from("/work"),
    }
}

/// A store holding one record of every kind in `scribe.db`.
fn seeded(root: &Path) -> Store {
    let older = entry("preferences-1", 0, "the release train leaves on Tuesdays");
    let newer = entry("preferences-2", 1, "the release train leaves on Thursdays");
    let tag = StoreTag {
        name: "toolchain".parse().unwrap(),
        aliases: Vec::new(),
        description: String::from("the build toolchain"),
        stale_after_days: None,
        author: Author::agent("opus".parse().unwrap()),
        updated_by: None,
        created: T0,
        updated: T0,
    };
    let mark = MarkRecord {
        session: "s-1".parse().unwrap(),
        message: String::from("m-1"),
        prompt_sha256: "a".repeat(64),
        marker: 1,
        outcome: MarkState::Entry,
        entry: Some("preferences-2".parse().unwrap()),
        code: None,
        attempts: 1,
        at: T0,
    };
    let pickup = crate::action::Pickup {
        entry: "preferences-2".parse().unwrap(),
        author: Author::agent("opus".parse().unwrap()),
        at: T0,
        result: None,
        rejected: false,
    };
    seed(
        root,
        &Seed {
            sessions: vec![scribe_store::fixture::session("s-1", T0)],
            entries: vec![older, newer],
            claims: vec![supersedes()],
            tags: vec![tag],
            marks: vec![mark],
            pickups: vec![pickup],
            ..Seed::default()
        },
    )
}

/// An archive directory `name` a phase-7 move left: one entry file and an
/// `audit.jsonl` of `lines` lines.
fn archive(root: &Path, name: &str, lines: usize) {
    let other_entry = entry("preferences-1", 0, "the release train leaves on Tuesdays");
    let rel = format!("{name}/entries/preferences/preferences-1.md");
    put(
        root,
        &rel,
        &codec::encode_entry(&root.join(&rel), &other_entry).unwrap(),
    );
    let audit: String = AUDIT_FIXTURE
        .lines()
        .take(lines)
        .map(|line| format!("{line}\n"))
        .collect();
    put(root, &format!("{name}/audit.jsonl"), audit.as_bytes());
}

/// Every record kind as the store reads it.
fn kinds(store: &Store) -> Kinds {
    let mut sessions = store.load_sessions().unwrap().records;
    sessions.sort_by(|left, right| left.id.cmp(&right.id));
    let (mut entries, skipped) = store.load_entries().unwrap();
    assert!(skipped.is_empty(), "{skipped:?}");
    entries.sort_by(|left, right| left.id.cmp(&right.id));
    Kinds {
        sessions,
        entries,
        claims: store.proposals().unwrap(),
        tags: store.store_tags().unwrap(),
        marks: store.all_marks().unwrap(),
        pickups: store.pickups().unwrap(),
    }
}

/// The JSON object an exported document holds, without its line break. The
/// document ends in exactly one `\n` directly after the object's closing
/// brace: whitespace or a further line break there is refused, though the
/// bytes still parse as JSON.
fn object_bytes(bytes: &[u8]) -> Result<&[u8], &'static str> {
    let body = bytes.strip_suffix(b"\n").ok_or("no final line break")?;
    if body.last() != Some(&b'}') {
        return Err("not exactly one line break after the object");
    }
    Ok(body)
}

/// Parse one exported JSON document: it ends in exactly one line break and
/// its top-level keys are exactly `fields`.
fn json_document(bytes: &[u8], fields: &[&str]) -> serde_json::Value {
    let body = object_bytes(bytes).unwrap_or_else(|why| panic!("{why}"));
    let value: serde_json::Value = serde_json::from_slice(body).unwrap();
    let object = value.as_object().unwrap();
    let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
    keys.sort_unstable();
    let mut want = fields.to_vec();
    want.sort_unstable();
    assert_eq!(keys, want, "top-level keys");
    value
}

/// Only one line break may follow the object. Each suffix below still parses
/// as JSON, so only the boundary check refuses it, including a whitespace-only
/// extra line.
#[test]
fn json_boundary_refuses_any_suffix_but_one_line_break() {
    let object: &[u8] = br#"{"format":1,"tags":[]}"#;
    let suffixes: [&[u8]; 6] = [b"", b" \n", b"\n\n", b"\n \n", b"\n\t\n", b"\r\n"];
    for suffix in suffixes {
        let mut bytes = object.to_vec();
        bytes.extend_from_slice(suffix);
        assert!(
            serde_json::from_slice::<serde_json::Value>(&bytes).is_ok(),
            "{} still parses",
            suffix.escape_ascii()
        );
        assert!(
            object_bytes(&bytes).is_err(),
            "{} refused",
            suffix.escape_ascii()
        );
    }
    let mut exact = object.to_vec();
    exact.push(b'\n');
    assert_eq!(object_bytes(&exact), Ok(object));
}

/// `export` writes every kind out in both shapes. A Markdown export is not
/// a store this build reads: opened as one, it is refused, not read empty.
#[test]
fn export_writes_every_kind_and_is_not_read_back_as_a_store() {
    let dir = private_tempdir();
    let root = dir.path().join("store");
    let store = seeded(&root);
    store
        .update_control(|state| {
            control::switch(state, &"s-1".parse().unwrap(), &Switch::On, NOW);
            state
                .codex_cursors
                .insert("s-1".parse().unwrap(), String::from("m-1"));
        })
        .unwrap();
    let before = kinds(&store);
    assert_eq!(before.sessions.len(), 1);
    assert_eq!(before.entries.len(), 2);
    assert_eq!(before.claims.len(), 1);
    assert_eq!(before.tags.len(), 1);
    assert_eq!(before.marks.len(), 1);
    assert_eq!(before.pickups.len(), 1);

    let out = dir.path().join("export");
    let exported = store.export(&out, ExportFormat::Markdown).unwrap();
    assert_eq!(
        (
            exported.sessions,
            exported.entries,
            exported.claims,
            exported.audit_lines
        ),
        (1, 2, 1, 0)
    );
    for rel in [
        "entries/preferences/preferences-1.md",
        "proposals.json",
        "tags.json",
        "marks.json",
        "pickups.json",
        "audit.jsonl",
    ] {
        assert!(
            exported.files.iter().any(|file| file == rel),
            "{rel} exported"
        );
    }
    assert!(fs::read(out.join("audit.jsonl")).unwrap().is_empty());

    // The bytes `Store::export` wrote, read back from the files it named:
    // each document has its own shape, the current format stamp, its
    // record and one final line break.
    let exported_document = |name: &str, fields: &[&str]| {
        let value = json_document(&fs::read(out.join(name)).unwrap(), fields);
        assert_eq!(value["format"], codec::FORMAT, "{name} format");
        value
    };
    let control_file = exported_document("control.json", &["codex_cursors", "format", "sessions"]);
    assert_eq!(control_file["codex_cursors"]["s-1"], "m-1");
    assert_eq!(control_file["sessions"]["s-1"]["on"], true);
    assert_eq!(control_file["sessions"].as_object().unwrap().len(), 1);
    let proposals_file = exported_document("proposals.json", &["format", "proposals"]);
    let proposals = proposals_file["proposals"].as_array().unwrap();
    assert_eq!(proposals.len(), 1);
    assert_eq!(proposals[0]["id"], "p-1");
    assert_eq!(proposals[0]["older"], "preferences-1");
    assert_eq!(proposals[0]["newer"], "preferences-2");
    assert_eq!(
        proposals_file["proposals"],
        serde_json::to_value(&before.claims).unwrap()
    );
    let tags_file = exported_document("tags.json", &["format", "tags"]);
    let tags = tags_file["tags"].as_array().unwrap();
    assert_eq!(tags.len(), 1);
    assert_eq!(tags[0]["name"], "toolchain");
    assert_eq!(tags[0]["description"], "the build toolchain");
    assert_eq!(
        tags_file["tags"],
        serde_json::to_value(&before.tags).unwrap()
    );
    let marks_file = exported_document("marks.json", &["format", "marks"]);
    let marks = marks_file["marks"].as_array().unwrap();
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0]["message"], "m-1");
    assert_eq!(marks[0]["entry"], "preferences-2");
    assert_eq!(
        marks_file["marks"],
        serde_json::to_value(&before.marks).unwrap()
    );
    let pickups_file = exported_document("pickups.json", &["format", "pickups"]);
    let pickups = pickups_file["pickups"].as_array().unwrap();
    assert_eq!(pickups.len(), 1);
    assert_eq!(pickups[0]["entry"], "preferences-2");
    assert_eq!(
        pickups_file["pickups"],
        serde_json::to_value(&before.pickups).unwrap()
    );
    assert_eq!(kinds(&store), before, "an export changes no record");
    let err = Store::open(&out).load_entries().unwrap_err();
    assert_eq!(err.code(), "store_corrupt", "{err:?}");
    assert!(
        format!("{err:?}").contains("earlier scribe build"),
        "{err:?}"
    );

    let jsonl = dir.path().join("jsonl");
    let rows = store.export(&jsonl, ExportFormat::Jsonl).unwrap();
    assert_eq!(
        (rows.sessions, rows.entries, rows.claims, rows.audit_lines),
        (1, 2, 1, 0)
    );
    for table in ["entries", "claims", "agent_tags", "marks", "pickups"] {
        let text = fs::read_to_string(jsonl.join(format!("{table}.jsonl"))).unwrap();
        assert!(!text.is_empty(), "{table}.jsonl has its rows");
    }

    let mut control = ControlState::default();
    control
        .codex_cursors
        .insert("s-2".parse().unwrap(), String::from("m-2"));
    control
        .codex_cursors
        .insert("s-1".parse().unwrap(), String::from("m-1"));
    control
        .sessions
        .insert("s-2".parse().unwrap(), SessionControl::default());
    control
        .sessions
        .insert("s-1".parse().unwrap(), SessionControl::default());
    let control_bytes = codec::encode_control(&out.join("control.json"), &control).unwrap();
    let control_json = json_document(&control_bytes, &["codex_cursors", "format", "sessions"]);
    assert_eq!(control_json["format"], codec::FORMAT);
    assert_eq!(
        control_json["codex_cursors"],
        serde_json::to_value(&control.codex_cursors).unwrap()
    );
    assert_eq!(
        control_json["sessions"],
        serde_json::to_value(&control.sessions).unwrap()
    );
    let control_text = std::str::from_utf8(&control_bytes).unwrap();
    let control_field_positions = [
        control_text.find("\"codex_cursors\"").unwrap(),
        control_text.find("\"format\"").unwrap(),
        control_text.find("\"sessions\"").unwrap(),
    ];
    assert!(
        control_field_positions
            .windows(2)
            .all(|items| items[0] < items[1])
    );

    let proposal_one = supersedes();
    let mut proposal_two = supersedes();
    proposal_two.id = "p-2".parse().unwrap();
    let proposal_bytes = codec::encode_proposals(
        &out.join("proposals.json"),
        &[proposal_two.clone(), proposal_one.clone()],
    )
    .unwrap();
    let proposals_json = json_document(&proposal_bytes, &["format", "proposals"]);
    assert_eq!(proposals_json["format"], codec::FORMAT);
    assert_eq!(
        proposals_json["proposals"],
        serde_json::to_value(&[proposal_one, proposal_two]).unwrap()
    );

    let tag = |name: &str| StoreTag {
        name: name.parse().unwrap(),
        aliases: Vec::new(),
        description: name.to_owned(),
        stale_after_days: None,
        author: Author::agent("opus".parse().unwrap()),
        updated_by: None,
        created: T0,
        updated: T0,
    };
    let tag_alpha = tag("alpha");
    let tag_zeta = tag("zeta");
    let tags_bytes = codec::encode_tags(
        &out.join("tags.json"),
        &[tag_zeta.clone(), tag_alpha.clone()],
    )
    .unwrap();
    let tags_json = json_document(&tags_bytes, &["format", "tags"]);
    assert_eq!(tags_json["format"], codec::FORMAT);
    assert_eq!(
        tags_json["tags"],
        serde_json::to_value(&[tag_alpha, tag_zeta]).unwrap()
    );

    let pickup = |entry: &str, at: OffsetDateTime| crate::action::Pickup {
        entry: entry.parse().unwrap(),
        author: Author::agent("opus".parse().unwrap()),
        at,
        result: None,
        rejected: false,
    };
    let pickup_one = pickup("preferences-1", T0);
    let pickup_two = pickup("preferences-2", T0);
    let pickup_later = pickup("preferences-1", T0 + time::Duration::days(1));
    let pickups_bytes = codec::encode_pickups(
        &out.join("pickups.json"),
        &[pickup_later.clone(), pickup_two.clone(), pickup_one.clone()],
    )
    .unwrap();
    let pickups_json = json_document(&pickups_bytes, &["format", "pickups"]);
    assert_eq!(pickups_json["format"], codec::FORMAT);
    assert_eq!(
        pickups_json["pickups"],
        serde_json::to_value(&[pickup_one, pickup_two, pickup_later]).unwrap()
    );

    let mark = |message: &str| MarkRecord {
        session: "s-1".parse().unwrap(),
        message: message.to_owned(),
        prompt_sha256: "a".repeat(64),
        marker: 1,
        outcome: MarkState::Entry,
        entry: Some("preferences-2".parse().unwrap()),
        code: None,
        attempts: 1,
        at: T0,
    };
    let marks = [mark("m-2"), mark("m-1")];
    let marks_bytes = codec::encode_marks(&out.join("marks.json"), &marks).unwrap();
    let marks_json = json_document(&marks_bytes, &["format", "marks"]);
    assert_eq!(marks_json["format"], codec::FORMAT);
    assert_eq!(marks_json["marks"], serde_json::to_value(marks).unwrap());
}

/// The claim and entry of an approval commit together, so
/// `reapply_approved`, which repaired a crash between the two files an
/// approval wrote, finds nothing to repair.
#[test]
fn an_approval_rolls_back_with_its_transaction() {
    let dir = private_tempdir();
    let root = dir.path().join("store");
    let store = seeded(&root);

    // A failure after the approval, before the commit: nothing is kept.
    let failed: Result<(), Error> = store.transaction(|| {
        store.settle(&Settle::Approve("p-1".parse().unwrap()), &cite(), NOW)?;
        Err(Error::corrupt(&root, "a failure after the approval"))
    });
    assert!(failed.is_err());
    assert_eq!(store.proposals().unwrap()[0].state, ProposalState::Open);
    let older = store.entry(&"preferences-1".parse().unwrap()).unwrap();
    assert_eq!(older.status, EntryStatus::Active);

    let settled = store
        .transaction(|| {
            let settled = store.settle(&Settle::Approve("p-1".parse().unwrap()), &cite(), NOW)?;
            Ok::<_, Error>(settled)
        })
        .unwrap();
    assert!(matches!(settled, Settled::Approved { .. }), "{settled:?}");
    assert_eq!(store.proposals().unwrap()[0].state, ProposalState::Approved);
    let older = store.entry(&"preferences-1".parse().unwrap()).unwrap();
    assert_eq!(older.status, EntryStatus::Superseded);
    assert_eq!(
        store.reapply_approved(NOW).unwrap(),
        ReapplyReport::default(),
        "nothing to repair"
    );
}

/// A record write through a [`Store::write`]'s repositories commits with
/// the transaction, and an `Err` rolls the write back;
/// the `Snapshot`'s repositories only read (their writes do not compile,
/// see `repository::ReadOnly`).
#[test]
fn a_repository_write_joins_the_outer_transaction() {
    let dir = private_tempdir();
    let root = dir.path().join("store");
    let store = seeded(&root);
    let third = entry("preferences-3", 2, "the release train leaves on Fridays");
    let held = |store: &Store| store.read().entries().get(&third.id).is_ok();

    let failed: Result<(), Error> = store.write(|tx| {
        tx.entries().put(&third, true)?;
        assert!(
            store.read().entries().get(&third.id).is_ok(),
            "a read inside the write sees its pending row"
        );
        Err(Error::corrupt(&root, "a failure after the write"))
    });
    assert!(failed.is_err());
    assert!(!held(&store), "the rolled-back write left no entry");

    store.write(|tx| tx.entries().put(&third, true)).unwrap();
    assert!(held(&store));
}

#[test]
fn another_store_settlement_preserves_the_outer_transaction_writer() {
    for open_a_first in [false, true] {
        for commit_b in [false, true] {
            for commit_a in [false, true] {
                let dir = private_tempdir();
                let root_a = dir.path().join("a");
                let root_b = dir.path().join("b");
                let other_store = seeded(&root_a);
                let store = seeded(&root_b);
                let pending_a = entry("preferences-3", 2, "outer pending entry");
                let pending_b = entry("preferences-3", 2, "inner pending entry");

                let result: Result<(), Error> = other_store.transaction(|| {
                    if open_a_first {
                        other_store.write(|tx| tx.entries().put(&pending_a, true))?;
                    }
                    let inner: Result<(), Error> = store.write(|tx| {
                        tx.entries().put(&pending_b, true)?;
                        if !open_a_first {
                            other_store.write(|tx| tx.entries().put(&pending_a, true))?;
                        }
                        assert_eq!(
                            other_store.read().entries().get(&pending_a.id).unwrap(),
                            pending_a
                        );
                        if commit_b {
                            Ok(())
                        } else {
                            Err(Error::corrupt(&root_b, "roll back inner transaction"))
                        }
                    });
                    assert_eq!(inner.is_ok(), commit_b);
                    assert_eq!(
                        other_store.read().entries().get(&pending_a.id).unwrap(),
                        pending_a,
                        "A's pending row remains visible after B settles"
                    );
                    if commit_a {
                        Ok(())
                    } else {
                        Err(Error::corrupt(&root_a, "roll back outer transaction"))
                    }
                });
                assert_eq!(result.is_ok(), commit_a);
                assert_eq!(
                    other_store.read().entries().get(&pending_a.id).is_ok(),
                    commit_a
                );
                assert_eq!(store.read().entries().get(&pending_b.id).is_ok(), commit_b);
            }
        }
    }
}

/// `store migrate` imports an archive in the write's transaction: a
/// failure after it rolls back the import and keeps
/// the directory; success commits both and removes the directory.
#[test]
fn an_archive_import_rolls_back_with_the_outer_transaction() {
    let dir = private_tempdir();
    let root = dir.path().join("store");
    let store = seeded(&root);
    archive(&root, "pre-sqlite-2026-10-01", 5);
    let archived = |root: &Path| -> i64 {
        rusqlite::Connection::open(root.join(db::DB_FILE))
            .unwrap()
            .query_row("SELECT count(*) FROM archive_records", [], |row| row.get(0))
            .unwrap()
    };

    let failed: Result<(), Error> = store.transaction(|| {
        store.migrate_store(NOW)?;
        Err(Error::corrupt(&root, "interrupted after migrate"))
    });
    assert!(failed.is_err());
    assert!(root.join("pre-sqlite-2026-10-01/audit.jsonl").is_file());
    assert_eq!(archived(&root), 0);

    // Calling migrate_store after another write already began inside a
    // transaction is refused and rolls back that write.
    let nested = store.transaction(|| {
        store.settle(&Settle::Approve("p-1".parse().unwrap()), &cite(), NOW)?;
        store.migrate_store(NOW)?;
        Ok::<_, Error>(())
    });
    assert!(nested.is_err());
    assert_eq!(store.proposals().unwrap()[0].state, ProposalState::Open);
    assert!(root.join("pre-sqlite-2026-10-01").is_dir());

    let moved = store
        .transaction(|| {
            let moved = store.migrate_store(NOW)?;
            Ok::<_, Error>(moved)
        })
        .unwrap();
    assert_eq!((moved.archives, moved.archived), (1, 6));
    assert_eq!(moved.moved_to, None);
    assert!(!root.join("pre-sqlite-2026-10-01").exists());
    assert_eq!(archived(&root), 6);
    assert_eq!(kinds(&store).entries.len(), 2, "an archive is not a record");

    let again = store.migrate_store(NOW).unwrap_err();
    assert_eq!(again.code(), "migrate_blocked", "{again:?}");
}

/// A pending archive erasure a phase-7 forget left is replayed when the
/// archive is imported; one that does not read fails the write and is kept.
#[test]
fn corrupt_pending_archive_forget_row_fails_closed_without_dropping() {
    let dir = private_tempdir();
    let root = dir.path().join("store");
    let store = seeded(&root);
    archive(&root, "pre-sqlite-2026-10-01", 1);

    db::execute(
        &root,
        "INSERT INTO pending_archive_forgets (entry, salt, digests, created)
         VALUES ('preferences-1', \
                 '0000000000000000000000000000000000000000000000000000000000000000',
                 '[{\"len\":4,\"sha256\":\"not-hex\"}]', '2026-11-02T06:00:00Z')",
    )
    .unwrap();

    let err = store
        .update_control(|state| control::switch(state, &"s-9".parse().unwrap(), &Switch::On, NOW))
        .unwrap_err();
    assert_eq!(err.code(), "store_corrupt", "{err:?}");

    let conn = rusqlite::Connection::open(root.join(db::DB_FILE)).unwrap();
    let remaining: i64 = conn
        .query_row("SELECT count(*) FROM pending_archive_forgets", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(remaining, 1, "corrupt obligation must not be dropped");
    assert!(root.join("pre-sqlite-2026-10-01").is_dir());
}

#[test]
fn put_entry_refuses_unreadable_spoken_entry_without_writing() {
    let dir = private_tempdir();
    let root = dir.path().join("store");
    let store = seed(&root, &Seed::default());
    let mut invalid = scribe_store::fixture::entry("preferences-1", T0);
    invalid.author = Author::agent("opus".parse().unwrap());
    invalid.content_from = ContentFrom::Agent;
    invalid.cite = None;
    invalid.said.clear();
    invalid.quote = Some(String::from("short updates please"));
    invalid.stated_by = Some(Author::agent("sonnet".parse().unwrap()));
    invalid.updated_by = None;
    let conn = db::open_writer(&root, store.lock_wait()).unwrap();
    let db_path = root.join("scribe.db");
    let result = db::docs::put_entry(&conn, &db_path, &invalid, true, |error| {
        db::db_error("write", &db_path, error)
    });
    assert!(matches!(result, Err(Error::Corrupt { .. })), "{result:?}");
    let (entries, skipped) = store.load_entries().unwrap();
    assert!(entries.is_empty() && skipped.is_empty());
}

#[test]
fn claim_provenance_must_read_back_on_both_sides_of_the_store() {
    for invalid_said in [
        "",
        "scribe proposal settle p-1 --approve --author opus --session s-9 --instruction",
    ] {
        let dir = private_tempdir();
        let root = dir.path().join("store");
        let mut entry = entry("preferences-1", 0, "Keep updates short.");
        let source = cite();
        entry.author = Author::assistant();
        entry.content_from = ContentFrom::Message {
            role: crate::Speaker::Assistant,
            message: source.message.clone().unwrap(),
            at: source.at,
        };
        entry.cite = Some(source);
        entry.said = String::from("#scribe approve p-1");
        let store = seed(&root, &Seed::default());
        store.write(|tx| tx.entries().put(&entry, true)).unwrap();

        let mut invalid = entry.clone();
        invalid_said.clone_into(&mut invalid.said);
        let error = store
            .write(|tx| tx.entries().put(&invalid, false))
            .unwrap_err();
        assert_eq!(error.code(), "store_corrupt");
        assert_eq!(store.read().entries().get(&entry.id).unwrap(), entry);

        // Simulate a row that did not go through the repository writer.
        let conn = db::open_writer(&root, store.lock_wait()).unwrap();
        conn.execute(
            "UPDATE entries SET said = ?1 WHERE id = ?2",
            (invalid_said, entry.id.to_string()),
        )
        .unwrap();
        drop(conn);

        let error = store.read().entries().get(&entry.id).unwrap_err();
        assert_eq!(error.code(), "store_corrupt");
        let (entries, skipped) = store.read().entries().all().unwrap();
        assert!(entries.is_empty());
        assert_eq!(skipped.len(), 1);
        assert_eq!(skipped[0].error.code(), "store_corrupt");
    }
}
