//! The answer to `summaries on`'s question. The question is asked only on a
//! terminal, which the built binary under test does not have, so the
//! reading of the answer and the reply to a no are tested here (STD-04
//! R23).

use scribe_core::Provider;
use scribe_core::app::work;
use scribe_core::composition::Context;

use crate::command::summaries::{is_yes, notices, question, unchanged};
use crate::command::tests::fixture::private_tempdir;
use crate::output::{Output, Record};

/// What a no replies: where the switch stands, and what it says.
fn no(ctx: &Context) -> (&'static str, Vec<String>) {
    let Ok(Output::Written {
        changed: false,
        record: Record::Summaries(switched),
        notices,
    }) = unchanged(ctx)
    else {
        panic!("a no changes nothing and shows the switch");
    };
    (switched.summaries, notices)
}

#[test]
fn only_a_y_or_a_yes_is_a_yes() {
    for answer in ["y\n", "Y\n", "yes\n", "YES\r\n", "  yes  \n"] {
        assert!(is_yes(answer), "{answer:?}");
    }
    for answer in ["\n", "", "n\n", "no\n", "yep\n", "y es\n", "ok\n", "1\n"] {
        assert!(!is_yes(answer), "{answer:?}");
    }
}

/// A no on a store where nobody set the switch must not say that summaries
/// are off: there Orbit's plugin still summarises. A store that cannot be
/// read gives its error, not an off.
#[test]
fn a_no_reports_a_switch_nobody_set_as_never_set() {
    let dir = private_tempdir();
    let ctx = Context::at(dir.path().join("root"), None);
    let set = |on: bool| {
        let provider = Provider::ClaudeCode;
        work::exec(&ctx, work::Command::Summaries { provider, on }).unwrap();
    };

    let (stands, said) = no(&ctx);
    assert_eq!(stands, "never_set");
    assert_eq!(said[0], "nothing changed");
    assert!(
        said[1].contains("never set") && said[1].contains("Orbit's plugin"),
        "{said:?}"
    );
    assert!(!said.join(" ").contains("off"), "{said:?}");

    set(false);
    let (stands, said) = no(&ctx);
    assert_eq!(stands, "off");
    assert!(said[1].contains("stay off"), "{said:?}");
    set(true);
    let (stands, said) = no(&ctx);
    assert_eq!(stands, "on");
    assert!(said[1].contains("stay on"), "{said:?}");

    std::fs::write(dir.path().join("root/scribe.db"), "not a database").unwrap();
    assert!(unchanged(&ctx).is_err());
}

/// An off that could not remove a run's working folder says so in one line
/// after where the switch stands, and names what removes it. An off that
/// left nothing says nothing of a folder.
#[test]
fn an_off_that_left_a_working_folder_says_so() {
    let off = |folder_left| {
        notices(
            false,
            false,
            folder_left,
            &work::Switched {
                provider: "claude-code",
                summaries: "off",
                changed: true,
                pause_ended: false,
                timer: work::TimerState {
                    state: "none",
                    code: None,
                    detail: None,
                    fix: None,
                    failed: false,
                },
                recorded: None,
                timer_lacks: Vec::new(),
                timer_stops_at_logout: false,
            },
        )
    };

    let said = off(true);
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(said[0].starts_with("summaries are off"), "{said:?}");
    assert!(
        said[1].contains("working folder of a run is left") && said[1].contains("`scribe work`"),
        "{said:?}"
    );
    assert!(!said[1].contains('\n'));

    let said = off(false);
    assert_eq!(said.len(), 1, "{said:?}");
}

/// On a store that holds a summary, the limit on summaries written earlier
/// stands before the question, so it is read before the answer is given.
/// Elsewhere the question is asked as before.
#[test]
fn the_question_comes_after_what_holds_for_earlier_summaries() {
    let plain = question(false);
    assert!(plain.ends_with("`scribe summaries off`.\nSummarise recorded chats? [y/N] "));
    assert!(!plain.contains("Orbit's plugin"), "{plain}");

    let earlier = question(true);
    let said = "Summaries that Orbit's plugin wrote earlier are sent on with their chat. If\n\
                the plugin was ever set to another provider's crew for these chats, they may\n\
                hold words of other providers' chats.\nSummarise recorded chats? [y/N] ";
    assert!(earlier.ends_with(said), "{earlier}");
    assert!(
        earlier.starts_with(
            plain
                .strip_suffix("Summarise recorded chats? [y/N] ")
                .unwrap()
        )
    );
}
