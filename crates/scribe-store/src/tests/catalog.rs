//! Generation races and deletion invariants on temporary private stores.

use crate::catalog::{AnchorKey, AnchorSpan, CatalogInventory, CatalogPassage};
use crate::driver::sqlite::db_error;
use crate::fixture::{T0, entry, session};
use crate::testing::private_tempdir;
use crate::{NewMessage, Redactor, Speaker, Store};

fn put_message(store: &Store, id: &str, text: &str) {
    store
        .write(|tx| {
            tx.messages().put(
                &[NewMessage {
                    session: "s-1".parse().unwrap(),
                    message: id.to_owned(),
                    role: Speaker::User,
                    at: T0,
                    source_order: None,
                    text: text.to_owned(),
                }],
                &Redactor::default(),
            )
        })
        .unwrap();
}

fn candidates(store: &Store) -> (CatalogInventory, Vec<CatalogPassage>) {
    let inventory = store.read().catalog().inventory().unwrap();
    let passages = inventory
        .sources
        .iter()
        .map(|source| CatalogPassage {
            source: source.clone(),
            window_id: "test-window".to_owned(),
            anchors: vec![AnchorSpan {
                key: AnchorKey {
                    kind: "task".to_owned(),
                    value: source.text.clone(),
                    scope: source.scope.clone(),
                },
                start: 0,
                end: source.text.len(),
            }],
        })
        .collect();
    (inventory, passages)
}

fn rebuild(store: &Store) {
    let (inventory, passages) = candidates(store);
    let generation = store
        .write(|tx| tx.catalog().stage(&inventory, &passages))
        .unwrap()
        .unwrap();
    assert!(store.write(|tx| tx.catalog().publish(generation)).unwrap());
}

fn count(store: &Store, table: &str) -> i64 {
    store
        .with_conn(|conn, path| {
            conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .map_err(|error| db_error("count fixture rows in", path, error))
        })
        .unwrap()
}

#[test]
fn stale_worker_cannot_resurrect_forgotten_passage_and_valid_rows_survive() {
    let directory = private_tempdir();
    let store = Store::open(directory.path());
    put_message(&store, "one", "ORB-1");
    put_message(&store, "two", "ORB-2");
    rebuild(&store);
    let (inventory, passages) = candidates(&store);
    let staged = store
        .write(|tx| tx.catalog().stage(&inventory, &passages))
        .unwrap()
        .unwrap();
    store
        .write(|tx| {
            tx.messages()
                .forget_messages(&[("s-1".parse().unwrap(), "one".to_owned())])
        })
        .unwrap();
    let visible = store.read().catalog().anchors().unwrap();
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].message, "two");
    assert!(!store.write(|tx| tx.catalog().publish(staged)).unwrap());
    assert!(
        store
            .write(|tx| tx.catalog().stage(&inventory, &passages))
            .unwrap()
            .is_none()
    );
    assert_eq!(count(&store, "anchors"), 1);
    assert_eq!(count(&store, "catalog_tombstones"), 1);
}

#[test]
fn edits_and_aba_invalidate_staging_and_mark_partial() {
    let directory = private_tempdir();
    let store = Store::open(directory.path());
    put_message(&store, "one", "ORB-1");
    rebuild(&store);
    let (inventory, passages) = candidates(&store);
    let staged = store
        .write(|tx| tx.catalog().stage(&inventory, &passages))
        .unwrap()
        .unwrap();
    put_message(&store, "one", "ORB-2");
    put_message(&store, "one", "ORB-1");
    assert!(store.read().catalog().anchors().unwrap().is_empty());
    assert!(!store.write(|tx| tx.catalog().publish(staged)).unwrap());
    assert_eq!(
        count(&store, "catalog_checkpoints WHERE status = 'partial'"),
        1
    );
    rebuild(&store);
    assert_eq!(count(&store, "anchors"), 1);
}

#[test]
fn failed_write_rolls_back_invalidation_and_publish_drops_history() {
    let directory = private_tempdir();
    let store = Store::open(directory.path());
    put_message(&store, "one", "ORB-1");
    rebuild(&store);
    let original = store.read().catalog().anchors().unwrap();
    let failure: crate::Result<()> = store.write(|tx| {
        tx.messages()
            .forget_messages(&[("s-1".parse().unwrap(), "one".to_owned())])?;
        Err(crate::Error::CatalogInput("test rollback"))
    });
    assert!(failure.is_err());
    assert_eq!(store.read().catalog().anchors().unwrap(), original);
    rebuild(&store);
    assert_eq!(store.read().catalog().anchors().unwrap(), original);
    assert_eq!(count(&store, "anchors"), 1);
}

#[test]
fn entry_withdrawal_session_deactivation_and_discard_preserve_originals() {
    let directory = private_tempdir();
    let store = Store::open(directory.path());
    let mut record = session("s-1", T0);
    let mut note = entry("e-1", T0);
    note.content = "ORB-8".to_owned();
    store
        .write(|tx| {
            tx.sessions().put(&record)?;
            tx.entries().put(&note, true)
        })
        .unwrap();
    put_message(&store, "one", "ORB-1");
    rebuild(&store);
    assert_eq!(store.read().catalog().anchors().unwrap().len(), 2);
    note.status = crate::entry::EntryStatus::Retired;
    note.inactive_since = Some(T0);
    note.retirement_reason = Some("withdrawn".to_owned());
    store.write(|tx| tx.entries().put(&note, false)).unwrap();
    assert_eq!(store.read().catalog().anchors().unwrap().len(), 1);
    record.active = false;
    store.write(|tx| tx.sessions().put(&record)).unwrap();
    assert!(store.read().catalog().anchors().unwrap().is_empty());
    let before = (
        count(&store, "messages"),
        count(&store, "entries"),
        count(&store, "sessions"),
    );
    store.write(|tx| tx.catalog().discard()).unwrap();
    assert_eq!(
        before,
        (
            count(&store, "messages"),
            count(&store, "entries"),
            count(&store, "sessions")
        )
    );
    assert_eq!(store.read().entries().get(&note.id).unwrap(), note);
    assert_eq!(count(&store, "sessions WHERE active = 0"), 1);
}

#[test]
fn invalid_utf8_range_or_incomplete_inventory_never_replaces_visible_generation() {
    let directory = private_tempdir();
    let store = Store::open(directory.path());
    put_message(&store, "one", "雪 ORB-1");
    rebuild(&store);
    let before = store.read().catalog().anchors().unwrap();
    let (inventory, mut passages) = candidates(&store);
    passages[0].anchors[0].start = 1;
    assert!(
        store
            .write(|tx| tx.catalog().stage(&inventory, &passages))
            .is_err()
    );
    assert!(
        store
            .write(|tx| tx.catalog().stage(&inventory, &[]))
            .is_err()
    );
    assert_eq!(store.read().catalog().anchors().unwrap(), before);
}

#[test]
fn session_forget_removes_only_its_anchors_and_refuses_pending_publish() {
    let directory = private_tempdir();
    let store = Store::open(directory.path());
    store
        .write(|tx| tx.sessions().put(&session("s-1", T0)))
        .unwrap();
    put_message(&store, "one", "ORB-1");
    store
        .write(|tx| {
            tx.messages().put(
                &[NewMessage {
                    session: "s-2".parse().unwrap(),
                    message: "two".to_owned(),
                    role: Speaker::User,
                    at: T0,
                    source_order: None,
                    text: "ORB-2".to_owned(),
                }],
                &Redactor::default(),
            )
        })
        .unwrap();
    rebuild(&store);
    let (inventory, passages) = candidates(&store);
    let staged = store
        .write(|tx| tx.catalog().stage(&inventory, &passages))
        .unwrap()
        .unwrap();
    store
        .write(|tx| tx.erase_session(&"s-1".parse().unwrap(), None, T0, || Ok(false)))
        .unwrap();
    let anchors = store.read().catalog().anchors().unwrap();
    assert_eq!(anchors.len(), 1);
    assert_eq!(anchors[0].session, "s-2");
    assert!(!store.write(|tx| tx.catalog().publish(staged)).unwrap());
    assert_eq!(store.read().catalog().inventory().unwrap().sources.len(), 1);
}

#[test]
fn group_only_cleanup_does_not_tombstone_a_later_consented_turn() {
    let directory = private_tempdir();
    let store = Store::open(directory.path());
    store
        .with_conn(|conn, path| {
            conn.execute_batch(
                "INSERT INTO messages(session, message, role, at, text, sha256, group_only)
         VALUES ('s-1', 'one', 'user', '2026-11-01T10:00:00Z', 'ORB-1',
                 printf('%064d',0), 1);
         DELETE FROM messages WHERE session = 's-1' AND message = 'one';",
            )
            .map_err(|error| db_error("stage group fixture in", path, error))
        })
        .unwrap();
    put_message(&store, "one", "ORB-1");
    let inventory = store.read().catalog().inventory().unwrap();
    assert_eq!(inventory.sources.len(), 1);
    assert_eq!(inventory.sources[0].scope, "session s-1");
    assert_eq!(count(&store, "catalog_tombstones"), 0);
    rebuild(&store);
    assert_eq!(store.read().catalog().anchors().unwrap().len(), 1);
}

#[test]
fn metadata_only_session_updates_preserve_valid_anchors_and_pending_work() {
    let directory = private_tempdir();
    let store = Store::open(directory.path());
    store
        .write(|tx| tx.sessions().put(&session("s-1", T0)))
        .unwrap();
    put_message(&store, "one", "ORB-1");
    rebuild(&store);
    let before = store.read().catalog().anchors().unwrap();
    let (inventory, passages) = candidates(&store);
    let staged = store
        .write(|tx| tx.catalog().stage(&inventory, &passages))
        .unwrap()
        .unwrap();
    store
        .with_conn(|conn, path| {
            conn.execute(
                "UPDATE sessions SET summary = 'updated navigation' WHERE provider_session = 's-1'",
                [],
            )
            .map(drop)
            .map_err(|error| db_error("update fixture metadata in", path, error))
        })
        .unwrap();
    assert_eq!(store.read().catalog().anchors().unwrap(), before);
    let (recovered, pending) = store
        .write(|tx| tx.catalog().prepare_rebuild(None))
        .unwrap();
    assert_eq!(recovered, inventory);
    assert_eq!(pending, Some(staged));
    assert!(store.write(|tx| tx.catalog().publish(staged)).unwrap());
    assert_eq!(store.read().catalog().anchors().unwrap(), before);
}

#[test]
fn unknown_project_sources_get_isolated_scopes() {
    let directory = private_tempdir();
    let store = Store::open(directory.path());
    let mut recorded = session("s-1", T0);
    recorded.project = crate::record::Project::sanitized("");
    let mut known = session("s-2", T0);
    known.project = "scribe".parse().unwrap();
    let mut global = entry("e-1", T0);
    global.project = crate::record::Project::sanitized("");
    let local = entry("e-2", T0);
    store
        .write(|tx| {
            tx.sessions().put(&recorded)?;
            tx.sessions().put(&known)?;
            tx.entries().put(&global, true)?;
            tx.entries().put(&local, true)
        })
        .unwrap();
    put_message(&store, "one", "#12");
    store
        .write(|tx| {
            tx.messages().put(
                &[NewMessage {
                    session: "s-2".parse().unwrap(),
                    message: "two".to_owned(),
                    role: Speaker::User,
                    at: T0,
                    source_order: None,
                    text: "#12".to_owned(),
                }],
                &Redactor::default(),
            )
        })
        .unwrap();
    let scopes = store
        .read()
        .catalog()
        .inventory()
        .unwrap()
        .sources
        .into_iter()
        .map(|source| (source.id, source.scope))
        .collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(scopes["one"], "session s-1");
    assert_eq!(scopes["two"], "scribe");
    assert_eq!(scopes["e-1"], "entry e-1");
    assert_eq!(scopes["e-2"], "scribe");
}

#[test]
fn isolated_scopes_are_not_spellable_as_project_labels() {
    let directory = private_tempdir();
    let store = Store::open(directory.path());
    let mut recorded = session("s-1", T0);
    recorded.project = crate::record::Project::sanitized("");
    let mut lookalike = session("s-2", T0);
    lookalike.project = "session:s-1".parse().unwrap();
    let mut global = entry("e-1", T0);
    global.project = crate::record::Project::sanitized("");
    let mut named = entry("e-2", T0);
    named.project = "entry:e-1".parse().unwrap();
    store
        .write(|tx| {
            tx.sessions().put(&recorded)?;
            tx.sessions().put(&lookalike)?;
            tx.entries().put(&global, true)?;
            tx.entries().put(&named, true)
        })
        .unwrap();
    put_message(&store, "one", "#12");
    let scopes = store
        .read()
        .catalog()
        .inventory()
        .unwrap()
        .sources
        .into_iter()
        .map(|source| (source.id, source.scope))
        .collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(scopes["e-1"], "entry e-1");
    assert_eq!(scopes["e-2"], "entry:e-1");
    assert_ne!(scopes["e-1"], scopes["e-2"]);
    assert_eq!(scopes["one"], "session s-1");
    for generated in [&scopes["e-1"], &scopes["one"]] {
        assert!(generated.parse::<crate::record::Project>().is_err());
    }
}

fn manifest(path: &str, entities: &[(&str, &[&str])]) -> crate::catalog::DeclaredManifest {
    crate::catalog::DeclaredManifest {
        path: path.to_owned(),
        revision: "a".repeat(64),
        entities: entities
            .iter()
            .map(|(id, names)| crate::catalog::DeclaredEntity {
                id: (*id).to_owned(),
                names: names.iter().map(|name| (*name).to_owned()).collect(),
                scope: "team".to_owned(),
                facts: Vec::new(),
            })
            .collect(),
    }
}

#[test]
fn refused_manifest_sets_are_catalog_input_and_keep_previous_declarations() {
    let directory = private_tempdir();
    let store = Store::open(directory.path());
    let original = manifest("a.toml", &[("alpha", &["Alpha"])]);
    store
        .write(|tx| {
            tx.catalog()
                .replace_manifests(std::slice::from_ref(&original))
        })
        .unwrap();
    let declarations = store.read().catalog().declarations().unwrap();
    assert_eq!(declarations.len(), 1);

    for (reason, set) in [
        (
            "duplicate manifest path",
            vec![original.clone(), manifest("a.toml", &[("beta", &["Beta"])])],
        ),
        (
            "entity declared in multiple manifests",
            vec![
                manifest("a.toml", &[("beta", &["Beta"])]),
                manifest("b.toml", &[("beta", &["Gamma"])]),
            ],
        ),
        (
            "exact name declared in multiple manifests",
            vec![
                manifest("a.toml", &[("beta", &["Shared"])]),
                manifest("b.toml", &[("gamma", &["Shared"])]),
            ],
        ),
    ] {
        let error = store
            .write(|tx| tx.catalog().replace_manifests(&set))
            .unwrap_err();
        assert_eq!(error.code(), "catalog_input", "{reason}");
        assert!(error.to_string().contains(reason), "{reason}: {error}");
        assert_eq!(
            store.read().catalog().declarations().unwrap(),
            declarations,
            "{reason}"
        );
    }
}
