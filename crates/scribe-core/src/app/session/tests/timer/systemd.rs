//! The systemd user units. On macOS no command writes them, so their text
//! is tested here (STD-04 R23).

use super::job;
use crate::app::session::timer::Unwritable;
use crate::app::session::timer::systemd::{service, timer};

#[test]
fn the_service_runs_this_scribe_once_with_the_recorded_paths_within_the_three_limits() {
    assert_eq!(
        service(&job("plain")).unwrap(),
        "[Unit]\n\
         Description=Scribe summarises recorded chats\n\
         \n\
         [Service]\n\
         Type=exec\n\
         ExecStart=\"/opt/plain/bin/scribe\" --root \"/home/plain/.scribe\" summary run\n\
         Environment=\"PATH=/usr/bin:/bin\"\n\
         Environment=\"HOME=/home/plain\"\n\
         Environment=\"SSL_CERT_FILE=/etc/plain/ca.pem\"\n\
         MemoryMax=2G\n\
         TasksMax=256\n\
         RuntimeMaxSec=2100\n"
    );
}

#[test]
fn the_timer_starts_it_at_every_fifth_minute_and_once_for_missed_starts() {
    let timer = timer();
    assert!(
        timer.contains("\n[Timer]\nOnCalendar=*:0/5\nPersistent=true\n"),
        "{timer}"
    );
    assert!(
        timer.contains("\n[Install]\nWantedBy=timers.target\n"),
        "{timer}"
    );
}

#[test]
fn a_space_stays_inside_its_word_and_a_specifier_names_nothing() {
    let service = service(&job("a b %h %n;c")).unwrap();
    // One line each, and every `%` doubled, so systemd puts none of its
    // own values in.
    assert_eq!(service.lines().count(), 12, "{service}");
    assert!(
        service.contains(
            "\nExecStart=\"/opt/a b %%h %%n;c/bin/scribe\" --root \"/home/a b %%h %%n;c/.scribe\" summary run\n"
        ),
        "{service}"
    );
    assert!(
        service.contains(
            "\nEnvironment=\"HOME=/home/a b %%h %%n;c\"\n\
             Environment=\"SSL_CERT_FILE=/etc/a b %%h %%n;c/ca.pem\"\n"
        ),
        "{service}"
    );
}

#[test]
fn a_path_that_could_end_its_word_or_name_a_variable_writes_nothing() {
    for hostile in [
        "say \"hi\"",
        "it's",
        "back\\slash",
        "$HOME",
        "${HOME}",
        "a\nExecStartPre=/bin/sh",
    ] {
        assert!(
            matches!(service(&job(hostile)), Err(Unwritable(_))),
            "{hostile}"
        );
    }
}
