//! Rule extraction, stable identities and explicit manifest provenance.

use scribe_store::catalog::{CatalogPassage, DeclaredManifest};
use scribe_store::entry::Speaker;
use scribe_store::fixture::T0;
use scribe_store::{NewMessage, Redactor, Store};

use crate::anchor::{read_manifest, scan, scan_declared, subject_id};

#[test]
fn fixed_rules_preserve_utf8_offsets_and_case_sensitive_paths() {
    let text = concat!(
        "雪 🙂 e-001 ORB-42 #007 Org/Repo#8 Org/Repo ",
        "./src/Main.rs /tmp/X ../other.rs .git/config HTTPS://EXAMPLE.COM/Case?q=A"
    );
    let anchors = scan(text, "project");
    let values: Vec<_> = anchors
        .iter()
        .map(|anchor| {
            (
                anchor.key.kind.as_str(),
                anchor.key.value.as_str(),
                &text[anchor.start..anchor.end],
            )
        })
        .collect();
    assert_eq!(
        values,
        vec![
            ("entry", "e-1", "e-001"),
            ("task", "ORB-42", "ORB-42"),
            ("pull_request", "#7", "#007"),
            ("pull_request", "org/repo#8", "Org/Repo#8"),
            ("repository", "org/repo", "Org/Repo"),
            ("path", "src/Main.rs", "./src/Main.rs"),
            ("path", "/tmp/X", "/tmp/X"),
            ("path", "../other.rs", "../other.rs"),
            ("path", ".git/config", ".git/config"),
            (
                "url",
                "https://example.com/Case?q=A",
                "HTTPS://EXAMPLE.COM/Case?q=A"
            ),
        ]
    );
    assert!(scan("notORB-3 ORB-three somethinge-1 ordinary words", "project").is_empty());
    assert_eq!(scan(text, "project"), anchors);
    let mut key = anchors[0].key.clone();
    assert_eq!(subject_id(&key), subject_id(&scan(text, "project")[0].key));
    key.scope = "unrelated".to_owned();
    assert_ne!(subject_id(&key), subject_id(&anchors[0].key));
}

fn manifest() -> (tempfile::TempDir, DeclaredManifest) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("named.json");
    let bytes = br#"{"version":1,"entities":[{"id":"network","names":["Northside network"],
        "scope":"scribe","facts":[{"slot":"site","value":"Lantern","as_of":"2026-12-13"}]}]}"#;
    std::fs::write(&path, bytes).unwrap();
    // An adjacent file is deliberately invalid: there is no discovery or include pass.
    std::fs::write(directory.path().join("unnamed.json"), "not JSON").unwrap();
    let manifest = read_manifest(&path).unwrap();
    assert_eq!(manifest.path, path.to_str().unwrap());
    assert_eq!(manifest.revision, scribe_store::digest::bytes_sha256(bytes));
    (directory, manifest)
}

#[test]
fn named_manifest_matches_only_exact_names_in_scope() {
    let (_directory, manifest) = manifest();
    let text = "雪 Northside network; Northside networks; northside network";
    let anchors = scan_declared(text, "scribe", &manifest);
    assert_eq!(anchors.len(), 1);
    assert_eq!(&text[anchors[0].start..anchors[0].end], "Northside network");
    assert!(scan_declared(text, "other", &manifest).is_empty());
    assert_eq!(manifest.entities[0].facts[0].as_of, "2026-12-13");
}

#[test]
fn malformed_manifests_are_refused_without_fallback() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("bad.json");
    for content in [
        r#"{"version":2,"entities":[]}"#,
        r#"{"version":1,"entities":[],"include":"unnamed.json"}"#,
        r#"{"version":1,"entities":[{"id":"x","names":["X","X"],
        "scope":"a","facts":[]}]}"#,
        r#"{"version":1,"entities":[{"id":"x","names":["X"],
        "scope":"a","facts":[{"slot":"site","value":"Y","as_of":"2026-02-30"}]}]}"#,
    ] {
        std::fs::write(&path, content).unwrap();
        assert!(read_manifest(&path).is_err());
    }
}

#[test]
fn anchors_gate_rebuild_links_and_manifest_removal() {
    let (_directory, manifest) = manifest();
    let root = scribe_store::testing::private_tempdir();
    let store = Store::open(root.path());
    store
        .write(|tx| {
            tx.sessions()
                .put(&scribe_store::fixture::session("s-1", T0))?;
            tx.messages().put(
                &["first", "second"].map(|id| NewMessage {
                    session: "s-1".parse().unwrap(),
                    message: id.to_owned(),
                    role: Speaker::User,
                    at: T0,
                    source_order: None,
                    text: "Northside network ORB-42".to_owned(),
                }),
                &Redactor::default(),
            )?;
            tx.catalog()
                .replace_manifests(std::slice::from_ref(&manifest))
        })
        .unwrap();
    let declarations = store.read().catalog().declarations().unwrap();
    assert_eq!(declarations[0].path, manifest.path);
    assert_eq!(declarations[0].revision, manifest.revision);
    let facts = store.read().catalog().declared_facts().unwrap();
    assert_eq!(facts[0].fact.value, "Lantern");
    assert_eq!(facts[0].revision, manifest.revision);
    let mut previous = None;
    for _ in 0..2 {
        let inventory = store.read().catalog().inventory().unwrap();
        let passages: Vec<_> = inventory
            .sources
            .iter()
            .map(|source| {
                let mut anchors = scan(&source.text, &source.scope);
                anchors.extend(scan_declared(&source.text, &source.scope, &manifest));
                CatalogPassage {
                    source: source.clone(),
                    window_id: "window".to_owned(),
                    anchors,
                }
            })
            .collect();
        let generation = store
            .write(|tx| tx.catalog().stage(&inventory, &passages))
            .unwrap()
            .unwrap();
        assert!(store.write(|tx| tx.catalog().publish(generation)).unwrap());
        let anchors = store.read().catalog().anchors().unwrap();
        assert_eq!(anchors.len(), 4);
        assert_eq!(
            subject_id(&anchors[0].span.key),
            subject_id(&anchors[2].span.key)
        );
        if let Some(previous) = previous {
            assert_eq!(anchors, previous);
        }
        previous = Some(anchors);
    }
    store
        .write(|tx| tx.catalog().replace_manifests(&[]))
        .unwrap();
    assert!(store.read().catalog().declarations().unwrap().is_empty());
    assert!(store.read().catalog().declared_facts().unwrap().is_empty());
    let remaining = store.read().catalog().anchors().unwrap();
    assert_eq!(remaining.len(), 2);
    assert!(
        remaining
            .iter()
            .all(|anchor| anchor.span.key.kind == "task")
    );
}
