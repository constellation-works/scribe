//! The batch listing keeps a duplicated id out of the files without failing
//! the walk, while the strict listing still refuses it.

use scribe_store::Provider;
use std::path::Path;

use crate::transcript::{self, Scope};

const HEALTHY: &str = "0a1b2c3d-0000-4000-8000-00000000000a";

const TWICE: &str = "0a1b2c3d-0000-4000-8000-00000000000b";

#[expect(clippy::disallowed_methods, reason = "stage empty transcript fixtures")]
fn touch(root: &Path, project: &str, id: &str) {
    let dir = root.join(project);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{id}.jsonl")), "").unwrap();
}

#[test]
fn a_duplicated_id_within_a_root_is_ambiguous_in_the_batch_listing_only() {
    let dir = tempfile::tempdir().unwrap();
    touch(dir.path(), "-a", HEALTHY);
    touch(dir.path(), "-a", TWICE);
    touch(dir.path(), "-b", TWICE);
    let scope = Scope::new(vec![dir.path()], Provider::ClaudeCode);

    let listed = transcript::listed_for(&scope).unwrap();
    let files: Vec<_> = listed.files.iter().map(|(id, _)| id.to_string()).collect();
    let ambiguous: Vec<_> = listed.ambiguous.iter().map(ToString::to_string).collect();
    assert_eq!(files, [HEALTHY]);
    assert_eq!(ambiguous, [TWICE]);

    assert!(transcript::discovered_for(&scope).is_err());
    let own = transcript::locate_own(&scope, &HEALTHY.parse().unwrap()).unwrap();
    assert!(own.is_some());
    assert!(transcript::locate_own(&scope, &TWICE.parse().unwrap()).is_err());
}

#[test]
fn a_duplicated_id_across_roots_is_ambiguous_in_the_batch_listing_only() {
    let live = tempfile::tempdir().unwrap();
    let archived = tempfile::tempdir().unwrap();
    touch(live.path(), "-a", HEALTHY);
    touch(live.path(), "-a", TWICE);
    touch(archived.path(), "-a", TWICE);
    let scope = Scope::new(vec![live.path(), archived.path()], Provider::ClaudeCode);

    let listed = transcript::listed_for(&scope).unwrap();
    let files: Vec<_> = listed.files.iter().map(|(id, _)| id.to_string()).collect();
    let ambiguous: Vec<_> = listed.ambiguous.iter().map(ToString::to_string).collect();
    assert_eq!(files, [HEALTHY]);
    assert_eq!(ambiguous, [TWICE]);
    assert!(transcript::discovered_for(&scope).is_err());
}
