#![cfg(unix)]
#![expect(
    clippy::disallowed_methods,
    reason = "stage an alias swap after the operation"
)]

use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::Path;

use super::{
    Store, StoreError, Typed, clear_the_place, refused_place, save_typed, save_typed_after,
    usable_sign_in_after,
};

#[test]
fn save_typed_symlink_remedies_name_the_refused_path() {
    for root_name in ["store", "sign-in"] {
        let temp = tempfile::tempdir().unwrap();
        let base = std::fs::canonicalize(temp.path()).unwrap();
        let root = base.join(root_name);
        let missing = base.join("missing-root-target");
        symlink(&missing, &root).unwrap();

        let fault = save_typed(
            &Store::open(&root),
            Typed::line("a-long-enough-token-for-this-test".into()),
        )
        .unwrap_err();

        assert_eq!(fault.code, "signin_link", "{fault:?}");
        assert!(
            fault.detail.contains(&root.display().to_string()),
            "{fault:?}"
        );
        let fix = fault.fix.unwrap();
        assert!(
            fix.contains(&format!("remove {} yourself", root.display())),
            "{fix}"
        );
        assert!(
            !fix.contains(
                &root
                    .join("sign-in")
                    .join("claude-code")
                    .display()
                    .to_string()
            ),
            "{fix}"
        );
    }

    let temp = tempfile::tempdir().unwrap();
    let base = std::fs::canonicalize(temp.path()).unwrap();
    let root = base.join("store");
    let sign_in = root.join("sign-in");
    let target = base.join("sign-in-target");
    std::fs::create_dir(&root).unwrap();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::create_dir(&target).unwrap();
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o700)).unwrap();
    symlink(&target, &sign_in).unwrap();

    let fault = save_typed(
        &Store::open(&root),
        Typed::line("a-long-enough-token-for-this-test".into()),
    )
    .unwrap_err();

    assert_eq!(fault.code, "signin_link", "{fault:?}");
    assert!(
        fault.detail.contains(&sign_in.display().to_string()),
        "{fault:?}"
    );
    let fix = fault.fix.unwrap();
    assert!(
        fix.contains(&format!("remove {} yourself", sign_in.display())),
        "{fix}"
    );
    assert!(!fix.contains("claude-code"), "{fix}");
}

#[test]
fn sign_in_link_and_foreign_owner_paths_remain_exact() {
    let root = Path::new("/store/sign-in");
    let file = root.join("sign-in").join("claude-code");
    let refused = [
        root.to_path_buf(),
        root.join("sign-in"),
        file.clone(),
        root.join("sign-in").join(".cw-fs-tmp-0123456789abcdef"),
    ];

    for path in refused {
        for error in [
            StoreError::Symlink { path: path.clone() },
            StoreError::ForeignOwner {
                path: path.clone(),
                owner: 1,
                uid: 2,
            },
        ] {
            let fix = clear_the_place(refused_place(&error, &file));
            assert!(
                fix.contains(&format!("remove {} yourself", path.display())),
                "{fix}"
            );
            assert_eq!(refused_place(&error, &file), path, "{error}");
        }
    }
}

#[test]
fn save_typed_claude_code_symlink_remedy_names_the_file() {
    let temp = tempfile::tempdir().unwrap();
    let base = std::fs::canonicalize(temp.path()).unwrap();
    let root = base.join("store");
    let sign_in = root.join("sign-in");
    let file = sign_in.join("claude-code");
    let missing = base.join("missing-sign-in-target");
    std::fs::create_dir(&root).unwrap();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::create_dir(&sign_in).unwrap();
    std::fs::set_permissions(&sign_in, std::fs::Permissions::from_mode(0o700)).unwrap();
    symlink(&missing, &file).unwrap();

    let fault = save_typed(
        &Store::open(&root),
        Typed::line("a-long-enough-token-for-this-test".into()),
    )
    .unwrap_err();

    assert_eq!(fault.code, "signin_link", "{fault:?}");
    assert!(
        fault.detail.contains(&file.display().to_string()),
        "{fault:?}"
    );
    let fix = fault.fix.unwrap();
    assert!(
        fix.contains(&format!("remove {} yourself", file.display())),
        "{fix}"
    );
}

#[test]
fn alias_swap_after_failure_keeps_check_and_save_diagnostics_at_captured_location() {
    for saving in [false, true] {
        for invalid_root in [false, true] {
            for initially_absent in [false, true] {
                let temp = tempfile::tempdir().unwrap();
                let original = temp
                    .path()
                    .join(if invalid_root { "sign-in" } else { "original" });
                if invalid_root {
                    std::fs::write(&original, "root file").unwrap();
                } else {
                    std::fs::create_dir(&original).unwrap();
                    std::fs::set_permissions(&original, std::fs::Permissions::from_mode(0o700))
                        .unwrap();
                    std::fs::write(original.join("sign-in"), "folder file").unwrap();
                }
                let replacement = temp.path().join("replacement");
                std::fs::create_dir(&replacement).unwrap();
                let alias = temp.path().join("alias");
                if !initially_absent {
                    symlink(&original, &alias).unwrap();
                }
                let store = Store::open(&alias);
                // A caller's earlier snapshot sees an absent root. The alias
                // appears only when the operation is about to resolve it.
                if initially_absent {
                    assert_eq!(store.audit_root().unwrap(), alias);
                }
                let before = || {
                    if initially_absent {
                        symlink(&original, &alias).unwrap();
                    }
                };
                let swap = || {
                    std::fs::remove_file(&alias).unwrap();
                    symlink(&replacement, &alias).unwrap();
                };
                let fault = if saving {
                    save_typed_after(
                        &store,
                        Typed::line("a-long-enough-token-for-this-test".into()),
                        before,
                        swap,
                    )
                    .unwrap_err()
                } else {
                    match usable_sign_in_after(&store, before, swap) {
                        Err(fault) => fault,
                        Ok(_) => panic!("unexpected sign-in"),
                    }
                };
                let place = if invalid_root {
                    original.clone()
                } else {
                    original.join("sign-in")
                };
                assert!(
                    fault.detail.contains(&place.display().to_string()),
                    "{fault:?}"
                );
                assert!(
                    !fault.detail.contains(&replacement.display().to_string()),
                    "{fault:?}"
                );
                if invalid_root {
                    assert_eq!(
                        fault.code,
                        if saving {
                            "signin_not_saved"
                        } else {
                            "signin_unreadable"
                        }
                    );
                    let fix = fault.fix.unwrap_or_default();
                    assert!(!fix.contains("remove "));
                    if saving {
                        assert!(
                            fix.contains(&original.join("sign-in").display().to_string()),
                            "{fix}"
                        );
                        assert!(!fix.contains(&replacement.display().to_string()), "{fix}");
                    }
                } else {
                    assert_eq!(fault.code, "signin_not_regular");
                    assert!(fault.detail.contains("not a directory"), "{fault:?}");
                    let fix = fault.fix.unwrap();
                    assert!(fix.contains(&place.display().to_string()), "{fix}");
                    assert!(!fix.contains("claude-code"), "{fix}");
                }
            }
        }
    }
}
