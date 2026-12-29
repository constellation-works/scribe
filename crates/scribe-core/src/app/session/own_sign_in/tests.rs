#![cfg(unix)]
#![expect(
    clippy::disallowed_methods,
    reason = "stage an alias swap after the operation"
)]

use std::os::unix::fs::{PermissionsExt as _, symlink};

use super::{Store, Typed, save_typed_after, usable_sign_in_after};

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
