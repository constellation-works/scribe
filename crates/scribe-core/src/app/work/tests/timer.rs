//! Which program manages the timer job. This rule is the one guard that
//! keeps a test, and a scribe started from a source tree, away from the
//! user's own `launchctl` and `systemctl` (STD-04 R25): no command can show
//! the installed side of it from a build folder, which is where every test
//! runs, so it is tested here.
#![expect(
    clippy::disallowed_methods,
    reason = "the tests stage a build folder and a stand-in in a temporary directory"
)]

use std::path::Path;

use crate::app::work::timer::{Found, Manager, built_in_place, choose};

/// A file that exists, standing for the platform's own program.
fn real(dir: &Path) -> String {
    let real = dir.join("launchctl");
    std::fs::write(&real, "").unwrap();
    real.to_str().unwrap().to_owned()
}

#[test]
fn a_scribe_in_its_build_folder_never_gets_the_real_program() {
    let dir = tempfile::tempdir().unwrap();
    let real = real(dir.path());
    let places = [real.as_str()];
    let stand_in = dir.path().join("stand-in");
    std::fs::write(&stand_in, "").unwrap();

    // The real program is there, and still nothing is run without a
    // stand-in.
    let Found::Refused(why) = choose(true, None, &places) else {
        panic!("a build without a stand-in must be refused");
    };
    assert!(why.contains("SCRIBE_SERVICE_MANAGER"), "{why}");
    // A stand-in must be the full path of a file: a relative name or a
    // missing file is refused too, never replaced by the real program.
    for unusable in [
        Path::new("stand-in"),
        &dir.path().join("missing"),
        dir.path(),
    ] {
        assert!(
            matches!(choose(true, Some(unusable), &places), Found::Refused(_)),
            "{}",
            unusable.display()
        );
    }
    assert_eq!(
        choose(true, Some(&stand_in), &places),
        Found::Manager(Manager {
            program: stand_in,
            stand_in: true,
        })
    );
}

#[test]
fn an_installed_scribe_runs_the_platforms_program_and_reads_no_variable() {
    let dir = tempfile::tempdir().unwrap();
    let real = real(dir.path());
    let stand_in = dir.path().join("stand-in");
    std::fs::write(&stand_in, "").unwrap();
    let missing = dir.path().join("missing");
    let missing = missing.to_str().unwrap();

    for named in [None, Some(stand_in.as_path())] {
        assert_eq!(
            choose(false, named, &[missing, real.as_str()]),
            Found::Manager(Manager {
                program: real.clone().into(),
                stand_in: false,
            })
        );
        // A machine without one is told so, and is not an error.
        let Found::Absent(why) = choose(false, named, &[missing]) else {
            panic!("no program, so none is found");
        };
        assert!(why.contains(missing), "{why}");
        assert!(matches!(choose(false, named, &[]), Found::Absent(_)));
    }
}

#[test]
fn a_program_in_a_cargo_profile_folder_counts_as_built_in_place() {
    // This test's own binary is one, wherever the build folder is.
    assert!(built_in_place(&std::env::current_exe().unwrap()));

    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("target/debug");
    std::fs::create_dir_all(profile.join("deps")).unwrap();
    std::fs::create_dir_all(profile.join(".fingerprint")).unwrap();
    assert!(built_in_place(&profile.join("scribe")));
    assert!(built_in_place(
        &profile.join("deps/scribe-0123456789abcdef")
    ));
    // An installed program is not: a folder named `deps` alone, or a
    // `bin` beside other files, says nothing.
    let installed = dir.path().join("bin");
    std::fs::create_dir_all(installed.join("deps")).unwrap();
    assert!(!built_in_place(&installed.join("scribe")));
    assert!(!built_in_place(&installed.join("deps/scribe")));
    assert!(!built_in_place(Path::new("/")));
}
