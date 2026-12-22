//! Exercise the shipped forget routes and search the persisted bytes.
#![allow(clippy::expect_used, clippy::unwrap_used)]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "integration tests stage files, databases, environment and child processes directly"
)]

#[path = "support/erasure.rs"]
mod subject;
mod support;

use rusqlite::Connection;
use scribe_core::Store;
use serde_json::json;
use time::format_description::well_known::Rfc3339;

use crate::support::command::Input::Cli;
use subject::*;
use support::command::Exit::{Code, Success};
use support::{Fixture, seed_records};

fn entry_routes() {
    for via_hook in [false, true] {
        let fx = Fixture::new();
        let entry = EntrySeed::new(1);
        seed_entries(&fx, std::slice::from_ref(&entry));
        let prior = fx.elsewhere("caller-export");
        export(&fx, &prior, "markdown");
        assert!(!copies(&prior, &entry.edited).is_empty());
        let words = format!("forget {} for good", entry.id);
        transcript(&fx, std::slice::from_ref(&words));
        let args = entry_forget_args(&entry.id, &words);
        if via_hook {
            let prompt = format!("#scribe forget {}", entry.id);
            assert!(submit(&fx, &prompt).contains("forgot"));
        } else {
            fx.check(Cli(&args), Success);
        }
        assert_eq!(pending(&fx), 0);
        sweep(&fx, &entry.markers());
        assert!(archived_has(&fx, KEPT), "the unrelated archived line stays");
        assert!(!copies(&prior, &entry.edited).is_empty());
    }
}

/// Two forgets at once each erase their own entry from the archive.
fn concurrent_entries() {
    let fx = Fixture::new();
    let entries = [EntrySeed::new(1), EntrySeed::new(2)];
    seed_entries(&fx, &entries);
    let words = entries
        .each_ref()
        .map(|entry| format!("forget {} for good", entry.id));
    transcript(&fx, &words);
    forget_concurrently(&fx, &entries, &words);
    assert_eq!(pending(&fx), 0);
    sweep(
        &fx,
        &entries
            .iter()
            .flat_map(EntrySeed::markers)
            .collect::<Vec<_>>(),
    );
    assert!(archived_has(&fx, KEPT));
}

fn stage_session_route(fx: &Fixture, extra_records: &[&str]) -> [&'static str; 4] {
    const RECORD: &str = "erase-session-record-95bde";
    const CHECKPOINT: &str = "erase-rebuild-checkpoint-40c70";
    const TURN: &str = "erase-indexed-session-turn-825d2";
    const CLAIM: &str = "erase-session-claim-a9dbd";
    let rel = format!("sessions/2026/11/{SOURCE}.md");
    let source = Fixture::seeded();
    let legacy = support::record_text(&source.root(), SOURCE)
        .unwrap()
        .replace(
            "Discussed how agent PRs are merged and recorded the decision.",
            RECORD,
        );
    assert!(legacy.contains(RECORD));
    let mut records = vec![legacy.as_str()];
    records.extend_from_slice(extra_records);
    seed_records(&fx.root(), &records);
    let archive = fx.root().join(ARCHIVE);
    put(fx, &archive.join(&rel), &legacy);
    put(
        fx,
        &archive.join("audit.jsonl"),
        &(legacy_audit(&format!("session:{SOURCE}"), RECORD)
            + &legacy_audit("preferences-99", KEPT)),
    );
    let proposals = json!({"format": 11, "proposals": [{
        "id": "p-1", "kind": "candidate", "older": "preferences-1", "newer": null,
        "reason": "The user stated a preference", "quotes": [], "state": "open",
        "opened_at": AT.format(&Rfc3339).unwrap(), "settled_at": null, "settled_by": null,
        "author": {"kind": "scribe", "name": "session-pass"}, "updated_by": null,
        "settled_author": null, "closed_reason": null,
        "candidate": {
            "tag": "preferences", "role": "user", "quote": CLAIM, "project": "scribe",
            "provider": "claude-code", "host": "host", "admitted": null, "evidence": null,
            "cite": {
                "session": SOURCE, "message": "candidate-turn",
                "at": AT.format(&Rfc3339).unwrap(),
                "prompt_sha256": "0".repeat(64), "line": 1, "cwd": "/work/scribe",
            },
        },
    }]});
    put(fx, &archive.join("proposals.json"), &proposals.to_string());
    put(
        fx,
        &archive.join(format!("sessions/2026/11/.{SOURCE}.rebuild.md")),
        &legacy.replace(RECORD, CHECKPOINT),
    );
    let imported = json_output(&fx.check(Cli(&["store", "migrate", "--json"]), Success));
    assert_eq!(imported["archives"], 1, "{imported}");
    let store = Store::open(fx.root());
    write_turn(&store, TURN, "private-turn");
    assert!(!archive.exists(), "the write imported the archive");
    for marker in [RECORD, CHECKPOINT, CLAIM] {
        assert!(archived_has(fx, marker), "{marker} archived");
    }
    let legacy_checkpoint = legacy.replace(RECORD, CHECKPOINT);
    let conn = Connection::open(fx.root().join("scribe.db")).unwrap();
    conn.set_db_config(
        rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE,
        true,
    )
    .unwrap();
    conn.execute(
        "INSERT INTO rebuild_checkpoints (session, record, created)
         SELECT id, ?2, '2026-11-01T00:00:00Z' FROM sessions WHERE provider_session = ?1",
        (SOURCE, &legacy_checkpoint),
    )
    .unwrap();
    assert!(contains(&fx.root().join("scribe.db-wal"), TURN));
    assert!(contains(&fx.root().join("scribe.db-wal"), CHECKPOINT));
    [RECORD, CHECKPOINT, TURN, CLAIM]
}

fn session_route() {
    // A memory item and a past version the session shares with another: it
    // may have written their words last, so both go whole.
    const SHARED: &str = "erase-shared-now-body-6e1f2";
    const SHARED_HISTORY: &str = "erase-shared-history-3c9b8";
    const OTHER: &str = "11111111-2222-4333-8444-555555555555";
    let fx = Fixture::new();
    let staged = stage_session_route(&fx, &[]);
    put(
        &fx,
        &fx.root().join("memory/now/2026-12-01-release-ships.md"),
        &format!(
            "---\ndate: 2026-12-01\nkind: deadline\nsources: [{OTHER}, {SOURCE}]\nupdated: 2026-11-02T20:00:00Z\n---\n# Release ships\n\n{SHARED}\n",
        ),
    );
    let writer = Connection::open(fx.root().join("scribe.db")).unwrap();
    writer.execute(
        "INSERT INTO memory_history (item, kind, text, sources, removed_at) VALUES ('2026-11-01-old', 'now', ?1, ?2, ?3)",
        (SHARED_HISTORY, json!([SOURCE, OTHER]).to_string(), "2026-11-02T20:00:00Z"),
    ).unwrap();
    drop(writer);
    let mut markers = staged.to_vec();
    markers.extend([SHARED, SHARED_HISTORY]);
    for marker in [SHARED, SHARED_HISTORY] {
        assert!(!copies(&fx.root(), marker).is_empty(), "{marker} staged");
    }
    let prompt = "#scribe forget s-1";
    let reply = submit(&fx, prompt);
    assert!(reply.contains("forgot s-1"), "{reply}");
    sweep(&fx, &markers);
    assert!(archived_has(&fx, KEPT), "the unrelated audit line stays");
    // The session's own audit line keeps its audit fields.
    let kept: i64 = db(&fx)
        .query_row(
            "SELECT count(*) FROM archive_records WHERE kind = 'audit' AND instr(record, ?1) > 0",
            [format!("session:{SOURCE}")],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(kept, 1);
}

fn memory_route(with_linked_turn: bool) {
    const STEM: &str = "2026-12-01-release-ships";
    const BODY: &str = "erase-memory-body-94d87";
    const HISTORY: &str = "erase-memory-history-91a7c";
    const TURN: &str = "erase-indexed-memory-turn-ba701";
    let fx = Fixture::new();
    let file = fx.root().join(format!("memory/now/{STEM}.md"));
    put(
        &fx,
        &file,
        &format!(
            "---\ndate: 2026-12-01\nkind: deadline\nsources: [{SOURCE}]\nupdated: 2026-11-02T20:00:00Z\n---\n# Release ships\n\n{BODY}\n",
        ),
    );
    fx.check(
        Cli(&[
            "memory",
            "ack",
            STEM,
            "--session",
            SOURCE,
            "--author",
            "opus",
        ]),
        Success,
    );
    assert!(contains(&fx.root().join("scribe.db-wal"), BODY));
    // A live item can have past text in history and a linked source turn.
    let writer = Connection::open(fx.root().join("scribe.db")).unwrap();
    writer.execute(
        "INSERT INTO memory_history (item, kind, text, sources, removed_at) VALUES (?1, 'now', ?2, ?3, ?4)",
        (STEM, HISTORY, json!([SOURCE]).to_string(), "2026-11-02T20:00:00Z"),
    ).unwrap();
    if with_linked_turn {
        write_turn(&Store::open(fx.root()), TURN, "memory-turn");
        writer
            .execute(
                "INSERT INTO memory_messages (item, session, message) VALUES (?1, ?2, 'memory-turn')",
                (STEM, SOURCE),
            )
            .unwrap();
    }
    drop(writer);
    assert!(contains(&file, BODY));
    assert!(contains(&fx.root().join("scribe.db"), BODY));
    let mut markers = vec![BODY, HISTORY];
    if with_linked_turn {
        markers.push(TURN);
    }
    for marker in &markers {
        assert!(!copies(&fx.root(), marker).is_empty());
    }
    fx.check(
        Cli(&["memory", "forget", STEM, "--author", "opus", "--confirm"]),
        Success,
    );
    sweep(&fx, &markers);
}

fn imported_issue_route() {
    const CAUSE: &str = "erase-imported-issue-cause-2fa40";
    const FIX: &str = "erase-imported-issue-fix-514df";
    const CORRECTED: &str =
        "Corrected incident notes\nCause: Different cause.\nFix: Different fix.";
    let fx = Fixture::new();
    fx.config("[tags.issue]\ndescription = \"Stored incidents\"\n");
    // Two live issue entries; issue-2 quotes the cause the archived issue-1
    // file holds, so the file is its source whatever its name says.
    let issue = |count: usize, content: &str, quote: &str| {
        agent_entry(1, content)
            .replace("preferences-1", &format!("issue-{count}"))
            .replace("tag: preferences", "tag: issue")
            .replace("quote: null", &format!("quote: \"{quote}\""))
    };
    let kept = issue(1, "kept live issue", "kept live quote");
    let forgotten = issue(2, &format!("Cause: {CAUSE}. Fix: {FIX}"), CAUSE);
    seed_records(&fx.root(), &[&kept, &forgotten]);

    let legacy = include_str!("fixtures/issue-store/issue-1.md");
    let source = legacy
        .replacen(
            "## Cause\ncause not found",
            &format!("## Cause\n{CAUSE}"),
            1,
        )
        .replacen("## Fix\nfix not found", &format!("## Fix\n{FIX}"), 1);
    let neighbor = legacy
        .replace("id: issue-1", "id: issue-2")
        .replace("2026-11-22T04:09:43Z", "2026-11-22T04:10:00Z")
        .replace("GitHub API secondary rate limit during drains", KEPT);
    let archive = fx.root().join("pre-issue-2026-11-22");
    put(&fx, &archive.join("issue-1.md"), &source);
    put(&fx, &archive.join("issue-2.md"), &neighbor);
    // The next write imports the archive like any other.
    fx.check(
        &[
            "update",
            "issue-2",
            "--author",
            "opus",
            "--content",
            CORRECTED,
        ],
        Success,
    );
    assert!(!archive.exists(), "the write imported the archive");
    assert!(archived_has(&fx, CAUSE));
    assert!(archived_has(&fx, KEPT));

    let prompt = "#scribe forget issue-2";
    assert!(submit(&fx, prompt).contains("forgot"));
    assert_eq!(pending(&fx), 0);
    sweep(&fx, &[CAUSE, FIX]);
    assert!(
        archived_has(&fx, KEPT),
        "the unrelated archived issue stays"
    );
    let unrelated = json_output(&fx.check(&["show", "issue-1", "--json"], Success));
    assert_eq!(unrelated["content"], "kept live issue");
}

/// An unverified `now` item the store upgrade retired survives only as a
/// history row, a linked turn and older journal copies; forget erases all.
fn migrated_legacy_now_route() {
    const STEM: &str = "2026-12-01-release-ships";
    const BODY: &str = "erase-legacy-body-5c3e1";
    const TURN: &str = "erase-legacy-memory-turn-77b0d";
    let fx = Fixture::new();
    let file = fx.root().join(format!("memory/now/{STEM}.md"));
    put(
        &fx,
        &file,
        &format!(
            "---\ndate: 2026-12-01\nkind: deadline\nsources: [{SOURCE}]\nupdated: 2026-11-02T20:00:00Z\n---\n# Release ships\n\n{BODY}\n",
        ),
    );
    let forget = ["memory", "forget", STEM, "--author", "opus"];
    let confirmed = ["memory", "forget", STEM, "--author", "opus", "--confirm"];
    // An earlier write leaves a copy of the file in a closed journal.
    fx.check(
        Cli(&[
            "memory",
            "ack",
            STEM,
            "--session",
            SOURCE,
            "--author",
            "opus",
        ]),
        Success,
    );
    write_turn(&Store::open(fx.root()), TURN, "memory-turn");
    Connection::open(fx.root().join("scribe.db"))
        .unwrap()
        .execute(
            "INSERT INTO memory_messages (item, session, message) VALUES (?1, ?2, 'memory-turn')",
            (STEM, SOURCE),
        )
        .unwrap();
    let markers = [BODY, TURN];
    for marker in markers {
        assert!(!copies(&fx.root(), marker).is_empty());
    }
    fx.check(Cli(&["store", "migrate", "--json"]), Success);
    assert!(!file.exists(), "the migration removes the file");
    let kept: i64 = db(&fx)
        .query_row(
            "SELECT count(*) FROM memory_history WHERE item = ?1 AND reason = 'legacy_unverified'",
            [STEM],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(kept, 1, "the migration keeps the text in history");

    // Without --confirm it names the retained item and changes nothing.
    let before = copies(&fx.root(), BODY);
    let named = fx.check(Cli(&[&forget[..], &["--json"]].concat()), Code(1));
    let stderr = String::from_utf8_lossy(&named.stderr);
    assert!(!stderr.contains("memory_not_found"), "{stderr}");
    assert_eq!(copies(&fx.root(), BODY), before);

    let out = fx.check(Cli(&[&confirmed[..], &["--json"]].concat()), Success);
    let shown = json_output(&out);
    assert_eq!(shown["id"], STEM, "{shown}");
    sweep(&fx, &markers);
    let left: i64 = db(&fx)
        .query_row(
            "SELECT count(*) FROM memory_history WHERE item = ?1",
            [STEM],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(left, 0);
    // Nothing is left to forget on a retry.
    let again = fx.check(Cli(&[&confirmed[..], &["--json"]].concat()), Code(1));
    assert!(String::from_utf8_lossy(&again.stderr).contains("memory_not_found"));
}

#[test]
fn unconfirmed_forget_reads_schema_21_history_without_migrating() {
    const STEM: &str = "2026-12-01-release-ships";
    const BODY: &str = "retained schema 21 memory";
    let fx = Fixture::seeded();
    seed_records(&fx.root(), &[&support::entry_text(99, "schema fixture")]);
    let conn = Connection::open(fx.root().join("scribe.db")).unwrap();
    conn.execute_batch(
        "ALTER TABLE memory_history DROP COLUMN reason;
         PRAGMA user_version = 21;",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO memory_history (item, kind, text, sources, removed_at)
         VALUES (?1, 'now', ?2, '[]', '2026-11-02T20:00:00Z')",
        (STEM, BODY),
    )
    .unwrap();
    drop(conn);
    let before = std::fs::read(fx.root().join("scribe.db")).unwrap();
    for (id, code) in [
        (STEM, "confirm_required"),
        ("absent-stem", "memory_not_found"),
    ] {
        let out = fx.check(
            Cli(&["memory", "forget", id, "--author", "opus", "--json"]),
            Code(1),
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(code), "{stderr}");
        assert_eq!(std::fs::read(fx.root().join("scribe.db")).unwrap(), before);
    }
    let conn = Connection::open(fx.root().join("scribe.db")).unwrap();
    let version: u32 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, 21);
    let text: String = conn
        .query_row(
            "SELECT text FROM memory_history WHERE item = ?1",
            [STEM],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(text, BODY);
}

#[test]
fn public_forgets_leave_no_copy_of_erased_text_in_the_store() {
    entry_routes();
    concurrent_entries();
    session_route();
    memory_route(false);
    memory_route(true);
    migrated_legacy_now_route();
    imported_issue_route();
}

fn pin_reader(fx: &Fixture, table: &str) -> Connection {
    let reader = db(fx);
    reader.execute_batch("BEGIN").unwrap();
    let _: i64 = reader
        .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .unwrap();
    reader
}

fn assert_exports_omit(fx: &Fixture, name: &str, markers: &[&str]) {
    for format in ["markdown", "jsonl"] {
        let dir = fx.root().join(format!("{name}-{format}"));
        export(fx, &dir, format);
        for marker in markers {
            let found = copies(&dir, marker);
            assert!(
                found.is_empty(),
                "{marker} leaked to {format} export: {found:?}"
            );
        }
    }
}

#[test]
fn pinned_reader_postpones_entry_forget_wal_cleanup_until_release() {
    let fx = Fixture::new();
    let entries = [EntrySeed::new(1), EntrySeed::new(2)];
    let [target, kept] = &entries;
    seed_entries(&fx, &entries);
    fx.check(
        &[
            "update",
            &kept.id,
            "--author",
            "opus",
            "--content",
            "kept-before-entry-pin",
        ],
        Success,
    );
    let words = format!("forget {} for good", target.id);
    transcript(&fx, std::slice::from_ref(&words));
    let args = entry_forget_args(&target.id, &words);

    // Pin an older WAL snapshot so post-commit WAL truncation returns Locked
    // without rolling back the committed forget.
    let reader = pin_reader(&fx, "entries");
    fx.check(Cli(&args), Success);

    assert_eq!(pending(&fx), 0);
    let shown = json_output(&fx.check(&["show", &target.id, "--json"], Success));
    assert_eq!(shown["status"], "forgotten", "{shown}");
    assert_eq!(shown["content"], "", "{shown}");
    let hits = json_output(&fx.check(Cli(&["search", "b16ee", "--json"]), Success));
    assert!(hits["hits"].as_array().unwrap().is_empty(), "{hits}");
    assert_exports_omit(&fx, "during-entry-pin", &target.markers());
    assert!(
        contains(&fx.root().join("scribe.db"), &target.edited),
        "pinned reader must postpone physical checkpoint overwrite of scribe.db"
    );

    reader.execute_batch("ROLLBACK").unwrap();
    drop(reader);

    // A subsequent write requesting leave_no_old_page completes the postponed
    // WAL truncate after the reader releases.
    fx.check(
        &[
            "update",
            &kept.id,
            "--author",
            "opus",
            "--content",
            "kept-after-entry-release",
        ],
        Success,
    );
    sweep(&fx, &target.markers());
    assert!(archived_has(&fx, KEPT));
    let kept_row = json_output(&fx.check(&["show", &kept.id, "--json"], Success));
    assert_eq!(kept_row["content"], "kept-after-entry-release");
}

#[test]
fn pinned_reader_postpones_session_forget_wal_cleanup_until_release() {
    let fx = Fixture::new();
    let kept = EntrySeed::new(2);
    let kept_entry = agent_entry(kept.number, &kept.edited);
    let markers = stage_session_route(&fx, &[&kept_entry]);
    let [_, checkpoint, turn, _] = markers;

    // Pin an older WAL snapshot so post-commit WAL truncation returns Locked
    // without failing or rolling back the committed session forget.
    let reader = pin_reader(&fx, "sessions");
    let reply = submit(&fx, "#scribe forget s-1");
    assert!(reply.contains("forgot s-1"), "{reply}");

    let shown = json_output(&fx.check(Cli(&["session", "show", "s-1", "--json"]), Success));
    assert!(shown["forgotten"].is_string(), "{shown}");
    assert_eq!(shown["summary"], "", "{shown}");
    assert!(shown["log"].as_array().unwrap().is_empty(), "{shown}");
    for (query, kind) in [("95bde", &[][..]), ("825d2", &["--kind", "message"][..])] {
        let mut args = vec!["search", query, "--json"];
        args.extend_from_slice(kind);
        let hits = json_output(&fx.check(Cli(&args), Success));
        assert!(hits["hits"].as_array().unwrap().is_empty(), "{hits}");
    }
    assert_exports_omit(&fx, "during-session-pin", &markers);
    for marker in [turn, checkpoint] {
        assert!(
            contains(&fx.root().join("scribe.db-wal"), marker),
            "pinned reader must keep {marker} in scribe.db-wal until release"
        );
    }

    reader.execute_batch("ROLLBACK").unwrap();
    drop(reader);

    fx.check(
        &[
            "update",
            &kept.id,
            "--author",
            "opus",
            "--content",
            "kept-after-session-release",
        ],
        Success,
    );
    sweep(&fx, &markers);
    assert!(archived_has(&fx, KEPT));
    let kept_row = json_output(&fx.check(&["show", &kept.id, "--json"], Success));
    assert_eq!(kept_row["content"], "kept-after-session-release");
}
