//! Compatibility with a store migrated by the phase 6–7 implementation.

use std::path::Path;

use crate::driver::sqlite;
use crate::entry::Speaker;
use crate::testing::{StoreTestInternals, private_tempdir};
use crate::{ExportFormat, Store};

fn compare_tree(expected: &Path, actual: &Path) {
    let mut names: Vec<_> = std::fs::read_dir(expected)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    names.sort();
    let mut actual_names: Vec<_> = std::fs::read_dir(actual)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    actual_names.sort();
    assert_eq!(names, actual_names, "{}", actual.display());
    for name in names {
        let expected = expected.join(&name);
        let actual = actual.join(&name);
        if expected.is_dir() {
            compare_tree(&expected, &actual);
        } else {
            assert_eq!(
                std::fs::read(&expected).unwrap(),
                std::fs::read(&actual).unwrap(),
                "{}",
                expected.display()
            );
        }
    }
}

#[test]
fn phase_seven_store_loads_and_exports_unchanged() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/tests/fixtures/migrated");
    let dir = private_tempdir();
    let root = dir.path().join("store");
    std::fs::create_dir(&root).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    std::fs::copy(fixture.join("scribe.db"), root.join("scribe.db")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            root.join("scribe.db"),
            std::fs::Permissions::from_mode(0o600),
        )
        .unwrap();
    }
    let count = |query: &str| -> i64 {
        let (count, _) = sqlite::read(&root, |conn, _, path| {
            conn.query_row(query, [], |row| row.get(0))
                .map(Some)
                .map_err(|error| sqlite::db_error("read", path, error))
        })
        .unwrap();
        count.expect("migrated fixture database is present")
    };
    assert_eq!(count("SELECT count(*) FROM audit"), 5);
    let store = Store::open(&root);
    assert_eq!(store.read().sessions().loaded().unwrap().records.len(), 1);
    assert_eq!(store.load_entries().unwrap().0.len(), 2);
    assert_eq!(store.proposals().unwrap().len(), 1);
    for (name, format) in [
        ("markdown", ExportFormat::Markdown),
        ("jsonl", ExportFormat::Jsonl),
    ] {
        let target = dir.path().join(name);
        let exported = store.export(&target, format).unwrap();
        assert_eq!(
            (
                exported.sessions,
                exported.entries,
                exported.claims,
                exported.audit_lines
            ),
            (1, 2, 1, 0)
        );
        compare_tree(&fixture.join(name), &target);
    }
    assert_eq!(
        count("SELECT count(*) FROM pragma_table_info('sessions') WHERE name='sw_catalog_project'"),
        0
    );
    // Writing to the pre-change fixture migrates it cleanly through cw-sqlite
    // with no manual step and preserves existing records.
    store
        .write(|tx| {
            tx.messages().put(
                &[crate::NewMessage {
                    session: "s-1".parse().unwrap(),
                    message: String::from("m-post-cw-sqlite"),
                    role: Speaker::User,
                    at: crate::fixture::T0,
                    source_order: None,
                    text: String::from("post-migration message"),
                }],
                &crate::Redactor::default(),
            )
        })
        .unwrap();
    assert_eq!(store.read().sessions().loaded().unwrap().records.len(), 1);
    assert_eq!(store.load_entries().unwrap().0.len(), 2);
    assert_eq!(store.proposals().unwrap().len(), 1);
    assert_eq!(
        count("SELECT count(*) FROM sessions WHERE sw_catalog_project IS NULL"),
        1
    );
    assert_eq!(
        count("SELECT count(*) FROM sqlite_master WHERE name='audit'"),
        0
    );
    assert_eq!(
        store
            .read()
            .messages()
            .search(&[String::from("post")])
            .unwrap()
            .matches
            .len(),
        1
    );
}
