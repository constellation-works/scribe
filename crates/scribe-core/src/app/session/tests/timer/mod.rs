//! Which program manages the timer job. This rule is the one guard that
//! keeps a test, and a scribe started from a source tree, away from the
//! user's own `launchctl` and `systemctl` (STD-04 R25): no command can show
//! the installed side of it from a build folder, which is where every test
//! runs, so it is tested here.
#![expect(
    clippy::disallowed_methods,
    reason = "the tests stage a build folder and a stand-in in a temporary directory"
)]

mod launchd;
mod systemd;

use std::path::{Path, PathBuf};

use crate::app::session::timer::launchd as timer_launchd;
use crate::app::session::timer::systemd as timer_systemd;
use crate::app::session::timer::{
    Found, Job, Manager, Timer, TimerState, built_in_place, choose, lingers,
};
use crate::composition::{Context, Env};

/// A job whose four paths each hold `hostile`: this scribe, the store and
/// two recorded paths, the home folder among them.
fn job(hostile: &str) -> Job {
    Job {
        program: PathBuf::from(format!("/opt/{hostile}/bin/scribe")),
        root: PathBuf::from(format!("/home/{hostile}/.scribe")),
        paths: vec![
            (String::from("HOME"), format!("/home/{hostile}")),
            (
                String::from("SSL_CERT_FILE"),
                format!("/etc/{hostile}/ca.pem"),
            ),
        ],
    }
}

/// A recorded name that is not a plain variable's, or is `PATH`, writes
/// nothing in either format: a name is written as it is, so only capitals,
/// digits and `_` are let through.
#[test]
fn a_recorded_name_that_is_not_a_plain_variable_writes_nothing() {
    for name in [
        "", "PATH", "lower", "A=B", "A B", "1A", "A\nB", "A<B", "A%h",
    ] {
        let mut job = job("plain");
        job.paths[1].0 = String::from(name);
        assert!(job.environment().is_err(), "{name:?}");
        assert!(timer_launchd::file(&job).is_err(), "{name:?}");
        assert!(timer_systemd::service(&job).is_err(), "{name:?}");
    }
    let plain = job("plain");
    assert_eq!(
        plain.environment().unwrap(),
        [
            ("PATH", "/usr/bin:/bin"),
            ("HOME", "/home/plain"),
            ("SSL_CERT_FILE", "/etc/plain/ca.pem")
        ]
    );
}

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

    // A build is judged the same in its account's home and in a test's
    // temporary one, where its job files are written.
    for own in [true, false] {
        in_its_build_folder(&places, &stand_in, dir.path(), own);
    }
}

fn in_its_build_folder(places: &[&str], stand_in: &Path, dir: &Path, own: bool) {
    // The real program is there, and still nothing is run without a
    // stand-in.
    let Found::Refused(why) = choose(true, None, own, places) else {
        panic!("a build without a stand-in must be refused");
    };
    assert!(why.contains("SCRIBE_SERVICE_MANAGER"), "{why}");
    // A stand-in must be the full path of a file: an empty value, a relative
    // name or a missing file is refused too, never replaced by the real program.
    for unusable in [
        Path::new(""),
        Path::new("stand-in"),
        &dir.join("missing"),
        dir,
    ] {
        let ctx = Context::resolve(
            Some(dir),
            &Env {
                service_manager: Some(unusable.as_os_str().to_owned()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(ctx.service_manager_stand_in(), Some(unusable));
        let Found::Refused(why) = choose(true, ctx.service_manager_stand_in(), own, places) else {
            panic!(
                "a build with an unusable stand-in must be refused: {}",
                unusable.display()
            );
        };
        assert!(
            why.contains("SCRIBE_SERVICE_MANAGER") && why.contains("not the full path of a file"),
            "{}: {why}",
            unusable.display()
        );
    }
    assert_eq!(
        choose(true, Some(stand_in), own, places),
        Found::Manager(Manager {
            program: stand_in.to_path_buf(),
            stand_in: true,
        })
    );
}

#[test]
fn an_installed_scribe_runs_the_platforms_program_and_none_the_variable_names() {
    let dir = tempfile::tempdir().unwrap();
    let real = real(dir.path());
    let stand_in = dir.path().join("stand-in");
    std::fs::write(&stand_in, "").unwrap();
    let missing = dir.path().join("missing");
    let missing = missing.to_str().unwrap();

    assert_eq!(
        choose(false, None, true, &[missing, real.as_str()]),
        Found::Manager(Manager {
            program: real.clone().into(),
            stand_in: false,
        })
    );
    // A machine without one is told so, and is not an error.
    let Found::Unavailable(why) = choose(false, None, true, &[missing]) else {
        panic!("no program, so none is found");
    };
    assert!(why.contains(missing), "{why}");
    assert!(matches!(
        choose(false, None, true, &[]),
        Found::Unavailable(_)
    ));

    // The variable only stops an installed scribe: with it set (including to
    // the empty string), neither the file it names nor the platform's program
    // is run. A copy of a built scribe in a test is "installed", and stays
    // away this way.
    let unset = Context::resolve(Some(dir.path()), &Env::default()).unwrap();
    assert_eq!(unset.service_manager_stand_in(), None);
    for named in [stand_in.as_path(), Path::new("")] {
        let ctx = Context::resolve(
            Some(dir.path()),
            &Env {
                service_manager: Some(named.as_os_str().to_owned()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(ctx.service_manager_stand_in(), Some(named));
        let Found::Unavailable(why) = choose(
            false,
            ctx.service_manager_stand_in(),
            true,
            &[real.as_str()],
        ) else {
            panic!("an installed scribe ran something with the variable set");
        };
        assert!(why.contains("SCRIBE_SERVICE_MANAGER"), "{why}");
        assert_eq!(
            TimerState::from(Timer::Unavailable(why)).code,
            Some("timer_unavailable")
        );
    }

    // Nor does it run anything while HOME is not its account's home: a
    // test with a temporary HOME that forgot the variable ends here.
    let Found::Unavailable(why) = choose(false, None, false, &[real.as_str()]) else {
        panic!("an installed scribe ran something from a HOME that is not its account's");
    };
    assert!(why.contains("HOME"), "{why}");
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

/// An account lingers when systemd's folder holds a file of its name. The
/// folder is the system's, so no command can be shown both answers on one
/// machine; `summary on` is tested against the machine's own answer.
#[test]
fn an_account_lingers_only_where_systemd_keeps_its_file() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("lingering"), "").unwrap();

    assert!(lingers(dir.path(), "lingering"));
    assert!(!lingers(dir.path(), "other"));
    assert!(!lingers(&dir.path().join("missing"), "lingering"));
    // A name that is no file name says nothing of an account.
    for name in ["", "..", "a/b", "."] {
        assert!(lingers(dir.path(), name), "{name:?}");
    }
}
