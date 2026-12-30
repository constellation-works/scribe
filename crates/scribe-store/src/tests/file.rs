#[cfg(unix)]
mod private_state {
    //! STD-05 R7–R9 through the kit: the store's codes and sentences, and
    //! the root that may be a link.

    use std::fs::{self, Permissions};
    use std::os::unix::fs::{PermissionsExt, symlink};

    use crate::driver::file;
    use crate::error::Error;

    #[test]
    fn a_file_open_to_others_is_refused_with_its_chmod_fix() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.json");
        fs::write(&path, b"{}").unwrap();
        for loose in [0o664, 0o644, 0o640] {
            fs::set_permissions(&path, Permissions::from_mode(loose)).unwrap();
            let err: Error = cw_fs::inspect_file(&path).unwrap_err().into();
            let Error::Permissions { mode, fix, .. } = err else {
                panic!("expected Permissions for {loose:o}, got {err:?}");
            };
            assert_eq!((mode, fix), (loose, "600"));
            let read: Error = file::read(&path).unwrap_err();
            assert_eq!(read.code(), "store_permissions", "{read:?}");
        }
        fs::set_permissions(&path, Permissions::from_mode(0o600)).unwrap();
        assert!(
            cw_fs::inspect_file(&path).unwrap(),
            "owner-only is accepted"
        );
    }

    #[test]
    fn a_new_directory_is_owner_only_and_accepts_nothing_already_there() {
        let dir = crate::testing::private_tempdir();
        let new = dir.path().join("new");
        file::create_new_dir(&new).unwrap();
        assert_eq!(
            fs::metadata(&new).unwrap().permissions().mode() & 0o777,
            0o700
        );

        let link = dir.path().join("link");
        symlink(&new, &link).unwrap();
        for (path, expected) in [
            (new, std::io::ErrorKind::AlreadyExists),
            (link, std::io::ErrorKind::AlreadyExists),
            (dir.path().join("missing/new"), std::io::ErrorKind::NotFound),
        ] {
            let err = file::create_new_dir(&path).unwrap_err();
            let Error::Io { source, .. } = &err else {
                panic!("expected Io, got {err:?}");
            };
            assert_eq!(source.kind(), expected, "{}", path.display());
        }
        assert!(!dir.path().join("missing").exists(), "no parent is created");
    }

    #[test]
    fn the_root_may_be_a_link_but_nothing_inside_it_may() {
        let dir = crate::testing::private_tempdir();
        let real = dir.path().join("real");
        cw_fs::create_private_dir(&real).unwrap();
        let root = dir.path().join("root");
        symlink(&real, &root).unwrap();
        assert!(file::inspect_root(&root).unwrap(), "the root is followed");
        fs::write(real.join("a.json"), b"{}").unwrap();
        fs::set_permissions(real.join("a.json"), Permissions::from_mode(0o600)).unwrap();
        assert_eq!(file::list_root(&root).unwrap(), ["a.json"]);
        file::remove(&root, &root.join("a.json")).unwrap();
        assert!(!real.join("a.json").exists());

        let elsewhere = dir.path().join("elsewhere");
        fs::write(&elsewhere, b"precious").unwrap();
        let inner = real.join("data.json");
        symlink(&elsewhere, &inner).unwrap();
        let err: Error = cw_fs::inspect_file(&inner).unwrap_err().into();
        assert!(matches!(err, Error::Symlink { .. }), "got {err:?}");
        let sub = real.join("sub");
        symlink(&elsewhere, &sub).unwrap();
        let err: Error = cw_fs::inspect_dir(&sub).unwrap_err().into();
        assert!(matches!(err, Error::Symlink { .. }), "got {err:?}");
    }

    #[test]
    fn a_dangling_root_link_is_refused_as_a_symlink() {
        let dir = crate::testing::private_tempdir();
        let missing = dir.path().join("missing-target");

        for name in ["root", "sign-in"] {
            let root = dir.path().join(name);
            symlink(&missing, &root).unwrap();

            let error = file::prepare_dir(&root).unwrap_err();
            assert!(
                matches!(error, Error::Symlink { ref path } if path == &root),
                "{error:?}"
            );
        }
    }

    #[test]
    fn removal_through_a_linked_subdirectory_is_refused() {
        let dir = crate::testing::private_tempdir();
        let real = dir.path().join("real");
        cw_fs::create_private_dir(&real).unwrap();
        let root = dir.path().join("root");
        symlink(&real, &root).unwrap();

        // A directory outside the store, owner-only, holding a file the
        // store must never remove.
        let outside = dir.path().join("outside");
        cw_fs::create_private_dir(&outside).unwrap();
        let target = outside.join("keep.md");
        fs::write(&target, b"precious").unwrap();
        fs::set_permissions(&target, Permissions::from_mode(0o600)).unwrap();

        // `memory/now` inside the store is a link to it.
        let memory = real.join("memory");
        cw_fs::create_private_dir(&memory).unwrap();
        symlink(&outside, memory.join("now")).unwrap();

        let err = file::remove(&root, &root.join("memory/now/keep.md")).unwrap_err();
        assert!(matches!(err, Error::Symlink { .. }), "got {err:?}");
        assert_eq!(err.code(), "store_symlink");
        assert_eq!(fs::read(&target).unwrap(), b"precious");

        // The same with a root that is not a link.
        let err = file::remove(&real, &real.join("memory/now/keep.md")).unwrap_err();
        assert!(matches!(err, Error::Symlink { .. }), "got {err:?}");
        assert_eq!(fs::read(&target).unwrap(), b"precious");
    }

    #[test]
    fn removal_through_a_linked_ancestor_is_refused() {
        // `memory` inside the store is itself a link to an outside
        // owner-only directory holding a real `now` and a file. The file's
        // immediate parent is a real directory, so only a check of every
        // component below the root refuses the removal.
        let dir = crate::testing::private_tempdir();
        let real = dir.path().join("real");
        cw_fs::create_private_dir(&real).unwrap();
        let root = dir.path().join("root");
        symlink(&real, &root).unwrap();

        let outside = dir.path().join("outside");
        cw_fs::create_private_dir(&outside).unwrap();
        cw_fs::create_private_dir(&outside.join("now")).unwrap();
        let target = outside.join("now").join("keep.md");
        fs::write(&target, b"precious").unwrap();
        fs::set_permissions(&target, Permissions::from_mode(0o600)).unwrap();
        symlink(&outside, real.join("memory")).unwrap();

        let err = file::remove(&root, &root.join("memory/now/keep.md")).unwrap_err();
        assert!(matches!(err, Error::Symlink { .. }), "got {err:?}");
        assert_eq!(err.code(), "store_symlink");
        assert_eq!(fs::read(&target).unwrap(), b"precious");

        // The same with a root that is not a link.
        let err = file::remove(&real, &real.join("memory/now/keep.md")).unwrap_err();
        assert!(matches!(err, Error::Symlink { .. }), "got {err:?}");
        assert_eq!(fs::read(&target).unwrap(), b"precious");

        // A `..` below the root would leave it through a real directory;
        // it is refused, and the outside file stays.
        let escape = real.join("../outside/now/keep.md");
        assert!(file::remove(&real, &escape).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"precious");
    }

    #[test]
    fn removal_through_real_directories_still_removes() {
        let dir = crate::testing::private_tempdir();
        let real = dir.path().join("real");
        cw_fs::create_private_dir(&real).unwrap();
        let root = dir.path().join("root");
        symlink(&real, &root).unwrap();
        cw_fs::create_private_dir(&real.join("memory")).unwrap();
        cw_fs::create_private_dir(&real.join("memory").join("now")).unwrap();

        for (store_root, name) in [(&root, "linked.md"), (&real, "plain.md")] {
            let file = real.join("memory").join("now").join(name);
            fs::write(&file, b"{}").unwrap();
            fs::set_permissions(&file, Permissions::from_mode(0o600)).unwrap();
            file::remove(store_root, &store_root.join("memory/now").join(name)).unwrap();
            assert!(!file.exists(), "{name} should be removed");
        }
    }

    #[test]
    fn a_missing_root_is_absent() {
        let dir = crate::testing::private_tempdir();
        let root = dir.path().join("none");
        assert!(!file::inspect_root(&root).unwrap());
        assert!(file::list_root(&root).unwrap().is_empty());
    }

    /// Static fixtures cannot change a name between validation and use.
    /// The test hook schedules each rename during the public call (STD-04 §R23).
    #[test]
    fn sign_in_identity_survives_a_name_change_after_each_check() {
        for entry in ["claude-code", "sign-in"] {
            let dir = crate::testing::private_tempdir();
            let root = dir.path().join("root");
            symlink(dir.path(), &root).unwrap();
            let folder = dir.path().join("sign-in");
            cw_fs::create_private_dir(&folder).unwrap();
            let path = folder.join("claude-code");
            cw_fs::write_atomic(&path, b"original").unwrap();
            let store = crate::Store::open(&root);
            let original = store.claude_sign_in_file().unwrap();

            let checked = if entry == "sign-in" { &folder } else { &path };
            let replacement = checked.with_extension("replacement");
            if entry == "sign-in" {
                let other = dir.path().join("other");
                cw_fs::create_private_dir(&other).unwrap();
                cw_fs::write_atomic(&other.join("claude-code"), b"other").unwrap();
                symlink(other, &replacement).unwrap();
            } else {
                fs::write(&replacement, b"other").unwrap();
                fs::set_permissions(&replacement, Permissions::from_mode(0o644)).unwrap();
            }
            let restore = file::AFTER_CHECK.replace(|checked| {
                let replacement = checked.with_extension("replacement");
                if replacement.exists() {
                    file::AFTER_CHECK.set(|_| {});
                    fs::rename(checked, checked.with_extension("saved")).unwrap();
                    fs::rename(replacement, checked).unwrap();
                }
            });
            let observed = store.claude_sign_in_file();
            file::AFTER_CHECK.set(restore);
            assert!(checked.with_extension("saved").exists());
            assert_eq!(observed, Some(original), "{entry}");
            assert_eq!(store.claude_sign_in_file(), None, "{entry}");
        }
    }

    /// Security boundary invariant (STD-04 §R23, STD-05):
    /// `Store::claude_sign_in_file` validates `<root>/sign-in` and
    /// `<root>/sign-in/claude-code` using metadata without opening the file or
    /// traversing an in-root symlink, returning `None` whenever any check fails.
    #[test]
    fn claude_sign_in_file_validates_folder_and_file_without_opening() {
        let dir = crate::testing::private_tempdir();
        let real = dir.path().join("real");
        let store = crate::Store::open(&real);

        // Missing root, missing sign-in directory, missing file.
        assert_eq!(store.claude_sign_in_file(), None, "missing root");
        cw_fs::create_private_dir(&real).unwrap();
        assert_eq!(store.claude_sign_in_file(), None, "missing sign-in dir");
        let folder = real.join("sign-in");
        cw_fs::create_private_dir(&folder).unwrap();
        assert_eq!(store.claude_sign_in_file(), None, "missing sign-in file");

        // Valid private directory and private single-link regular file.
        let file_path = folder.join("claude-code");
        fs::write(
            &file_path,
            b"sk-ant-oat01-invented-for-tests-0123456789abcdefghij\n",
        )
        .unwrap();
        fs::set_permissions(&file_path, Permissions::from_mode(0o600)).unwrap();
        let identity = store
            .claude_sign_in_file()
            .expect("valid private sign-in file");

        // A symlink at the root itself stays permitted.
        let linked_root = dir.path().join("root-link");
        symlink(&real, &linked_root).unwrap();
        assert_eq!(
            crate::Store::open(&linked_root).claude_sign_in_file(),
            Some(identity.clone()),
            "root symlink stays permitted"
        );

        // Owner-only mode 0000 is unreadable to open(), proving
        // `claude_sign_in_file` never opens the file.
        fs::set_permissions(&file_path, Permissions::from_mode(0o000)).unwrap();
        assert!(
            store.claude_sign_in_file().is_some(),
            "owner-only mode 0000 must still be inspected without opening"
        );
        fs::set_permissions(&file_path, Permissions::from_mode(0o600)).unwrap();

        // Loosened `<root>/sign-in` directory modes.
        for loose in [0o755, 0o750, 0o705] {
            fs::set_permissions(&folder, Permissions::from_mode(loose)).unwrap();
            assert_eq!(
                store.claude_sign_in_file(),
                None,
                "sign-in dir mode {loose:o} must return None"
            );
        }
        fs::set_permissions(&folder, Permissions::from_mode(0o700)).unwrap();
        assert!(store.claude_sign_in_file().is_some());

        // Loosened `<root>/sign-in/claude-code` file modes.
        for loose in [0o644, 0o640, 0o604] {
            fs::set_permissions(&file_path, Permissions::from_mode(loose)).unwrap();
            assert_eq!(
                store.claude_sign_in_file(),
                None,
                "sign-in file mode {loose:o} must return None"
            );
        }
        fs::set_permissions(&file_path, Permissions::from_mode(0o600)).unwrap();

        // A second hard link on `<root>/sign-in/claude-code`.
        let second = dir.path().join("second-name");
        fs::hard_link(&file_path, &second).unwrap();
        assert_eq!(
            store.claude_sign_in_file(),
            None,
            "second hard link must return None"
        );
        fs::remove_file(&second).unwrap();
        assert!(store.claude_sign_in_file().is_some());

        // A symlink at `<root>/sign-in/claude-code`.
        let outside_file = dir.path().join("outside-file");
        fs::write(&outside_file, b"sk-ant-oat01-outside\n").unwrap();
        fs::set_permissions(&outside_file, Permissions::from_mode(0o600)).unwrap();
        fs::remove_file(&file_path).unwrap();
        symlink(&outside_file, &file_path).unwrap();
        assert_eq!(
            store.claude_sign_in_file(),
            None,
            "symlinked file must return None"
        );
        fs::remove_file(&file_path).unwrap();

        // A directory at `<root>/sign-in/claude-code`.
        cw_fs::create_private_dir(&file_path).unwrap();
        assert_eq!(
            store.claude_sign_in_file(),
            None,
            "directory at file path must return None"
        );
        fs::remove_dir(&file_path).unwrap();

        // A FIFO at `<root>/sign-in/claude-code` must return None without
        // blocking (proving no open()).
        let made = std::process::Command::new("mkfifo")
            .args(["-m", "600"])
            .arg(&file_path)
            .status()
            .unwrap();
        assert!(made.success());
        assert_eq!(
            store.claude_sign_in_file(),
            None,
            "FIFO at file path must return None without opening"
        );
        fs::remove_file(&file_path).unwrap();

        // Non-directory at `<root>/sign-in`.
        fs::remove_dir(&folder).unwrap();
        fs::write(&folder, b"not a directory").unwrap();
        fs::set_permissions(&folder, Permissions::from_mode(0o600)).unwrap();
        assert_eq!(
            store.claude_sign_in_file(),
            None,
            "regular file at sign-in dir must return None"
        );
        fs::remove_file(&folder).unwrap();

        // Symlinked `<root>/sign-in` pointing to a valid outside private
        // directory holding a valid file must never be followed.
        let outside_dir = dir.path().join("outside-sign-in");
        cw_fs::create_private_dir(&outside_dir).unwrap();
        let target_file = outside_dir.join("claude-code");
        fs::write(
            &target_file,
            b"sk-ant-oat01-invented-for-tests-0123456789abcdefghij\n",
        )
        .unwrap();
        fs::set_permissions(&target_file, Permissions::from_mode(0o600)).unwrap();
        symlink(&outside_dir, &folder).unwrap();
        assert_eq!(
            store.claude_sign_in_file(),
            None,
            "symlinked sign-in dir must return None"
        );

        // Even when the symlinked outside file has 2 hard links,
        // `claude_sign_in` must refuse the symlink first without traversing it.
        fs::hard_link(&target_file, &second).unwrap();
        let err = store
            .claude_sign_in()
            .err()
            .expect("symlink must be refused");
        assert!(
            matches!(err, Error::Symlink { .. }),
            "expected Symlink without traversing linked sign-in dir, got {err:?}"
        );
        fs::remove_file(&second).unwrap();
    }
}

use std::time::Duration;

use crate::error::Error;

#[test]
fn a_second_lock_times_out_and_names_the_holder() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".lock");
    // The holder is another thread: a thread that asks again for a lock it
    // holds is refused at once (`store_lock_reentrant`), not timed out.
    let (held, release) = std::sync::mpsc::channel::<()>();
    let (ready, taken) = std::sync::mpsc::channel::<()>();
    let holder_path = path.clone();
    let holder = std::thread::spawn(move || {
        let _held =
            cw_fs::Lock::acquire(&holder_path, "first writer", Duration::from_secs(1)).unwrap();
        ready.send(()).unwrap();
        release.recv().unwrap();
    });
    taken.recv().unwrap();
    let err: Error = cw_fs::Lock::acquire(&path, "second writer", Duration::from_millis(60))
        .unwrap_err()
        .into();
    held.send(()).unwrap();
    holder.join().unwrap();
    let Error::Locked { holder, .. } = err else {
        panic!("expected Locked, got {err:?}");
    };
    assert!(
        holder.contains("first writer") && holder.contains(&std::process::id().to_string()),
        "holder should name the label and pid, got {holder:?}"
    );
}

#[test]
fn a_released_lock_names_no_holder_to_a_later_timeout() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".lock");
    drop(cw_fs::Lock::acquire(&path, "first writer", Duration::from_secs(1)).unwrap());
    // A holder that has not written its record yet.
    let other = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    other.try_lock().unwrap();
    let err: Error = cw_fs::Lock::acquire(&path, "second writer", Duration::from_millis(60))
        .unwrap_err()
        .into();
    let Error::Locked { holder, .. } = err else {
        panic!("expected Locked, got {err:?}");
    };
    assert_eq!(holder, "an unknown process");
}

#[test]
fn the_kit_s_refusals_keep_the_store_s_codes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("record.json");
    std::fs::write(&path, vec![b'x'; 8]).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let too_large: Error = cw_fs::read(&path, cw_fs::Cap::bytes(4)).unwrap_err().into();
    assert_eq!(too_large.code(), "store_too_large", "{too_large:?}");
    let not_regular: Error = cw_fs::inspect_file(dir.path()).unwrap_err().into();
    assert_eq!(not_regular.code(), "store_not_regular", "{not_regular:?}");
    let lock = dir.path().join(".lock");
    let _held = cw_fs::Lock::acquire(&lock, "first", Duration::from_secs(1)).unwrap();
    let again: Error = cw_fs::Lock::acquire(&lock, "again", Duration::from_secs(1))
        .unwrap_err()
        .into();
    assert_eq!(again.code(), "store_lock_reentrant", "{again:?}");
    let missing: Error = cw_fs::read(&dir.path().join("none"), cw_fs::Cap::bytes(4))
        .unwrap_err()
        .into();
    assert_eq!(missing.code(), "io_error", "{missing:?}");
}
