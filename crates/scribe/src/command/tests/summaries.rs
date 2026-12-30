//! The answer to `summary on`'s question. The question is asked only on a
//! terminal, which the built binary under test does not have, so the
//! question, the reading of the answer and what a yes and a no do are
//! tested here, through the command's own function with the answer handed
//! in (STD-04 R23).

use scribe_core::Provider;
use scribe_core::app::work;
use scribe_core::composition::Context;

use crate::command::summaries::{
    OffArgs, OnArgs, ProfileArgs, SummariesCommand, is_yes, notices, question, run_asking,
    token_question, unchanged,
};
use crate::command::tests::fixture::private_tempdir;
use crate::output::{Hidden, Output, Record};

/// Everything `summary on` puts before a user who has never been asked,
/// word for word: what is sent, where, how often at most, who pays, what
/// starts it, and how to stop it.
const ASKED: &str = "\
Scribe can summarise the chats you record with /scribe on. It sends their
text to Anthropic with a sign-in you create for Scribe, using a small model,
up to 200 times a day. It counts toward your plan. Once a week it also sends
your profile, saved preferences and recent summaries, with some of your
messages. A timer that Scribe installs for your account starts `scribe summary run`
every five minutes. Turn it off any time with `scribe summary off`.
Summarise recorded chats? [y/N] ";

/// What `summary profile` asks, word for word as the design gives it
/// (docs/design/worker/2_design.md §6).
const WRITER_ASKED: &str = "\
Your profile is written from all your recorded chats. Whoever writes it sees
your current profile, saved preferences, and summaries and some messages from
chats you had with the other company. Who should write it?
[claude/codex/none] ";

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
        work::exec(
            &ctx,
            work::Command::Summaries {
                provider,
                on,
                forget_sign_in: false,
                sign_in: None,
            },
        )
        .unwrap();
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

    // A valid WAL can still supply page one after the main file is
    // overwritten. Stage the unreadable store without any sidecars.
    let broken = private_tempdir();
    std::fs::write(broken.path().join("scribe.db"), "not a database").unwrap();
    let broken_ctx = Context::at(broken.path().to_owned(), None);
    assert!(unchanged(&broken_ctx).is_err());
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
            Ok(None),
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
                sign_in: None,
            },
        )
    };

    let said = off(true);
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(said[0].starts_with("summaries are off"), "{said:?}");
    assert!(
        said[1].contains("working folder of a run is left")
            && said[1].contains("`scribe summary run`"),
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
    let plain = question(false, work::DAILY_LIMIT);
    assert!(plain.ends_with("`scribe summary off`.\nSummarise recorded chats? [y/N] "));
    assert!(!plain.contains("Orbit's plugin"), "{plain}");

    let earlier = question(true, work::DAILY_LIMIT);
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

/// The user is asked the whole notice, and what it says of the worker is
/// what the worker does. Only a yes writes: a no, an empty line and nobody
/// to ask each leave the switch where it stood, in each of its positions.
#[test]
fn the_whole_notice_is_asked_and_only_a_yes_turns_summaries_on() {
    use std::cell::RefCell;

    let dir = private_tempdir();
    let ctx = Context::at(dir.path().join("root"), None);
    let asked = RefCell::new(Vec::new());
    let ask = |answer: Option<&'static str>| {
        let asked = &asked;
        move |question: &str| {
            asked.borrow_mut().push(question.to_owned());
            Ok(answer.map(str::to_owned))
        }
    };
    let on = SummariesCommand::On(OnArgs { yes: false });
    let stands = || work::summaries(&ctx, Provider::ClaudeCode).unwrap();
    let said = |answer| match run_asking(&on, &ctx, &ask(answer), &|_| Ok(None)) {
        Ok(Output::Written { changed, .. }) => Some(changed),
        Ok(_) => panic!("a switch replies with where it stands"),
        Err(_) => None,
    };

    // Nobody set the switch: a no leaves it so.
    for answer in ["n\n", "\n", "maybe\n"] {
        assert_eq!(said(Some(answer)), Some(false), "{answer:?}");
        assert_eq!(stands(), "never_set", "{answer:?}");
    }
    // Nobody to ask: refused, and nothing is written.
    assert_eq!(said(None), None);
    assert_eq!(stands(), "never_set");
    assert!(
        asked.borrow().iter().all(|question| question == ASKED),
        "{:?}",
        asked.borrow()
    );
    assert_eq!(asked.borrow().len(), 4);

    // A yes writes it.
    assert_eq!(said(Some("y\n")), Some(true));
    assert_eq!(stands(), "on");
    // On stays on after a no, and off stays off.
    assert_eq!(said(Some("n\n")), Some(false));
    assert_eq!(stands(), "on");
    let off = SummariesCommand::Off(OffArgs {
        forget_sign_in: false,
    });
    run_asking(&off, &ctx, &ask(Some("y\n")), &|_| Ok(None)).unwrap();
    assert_eq!(asked.borrow().len(), 6, "off asks nothing");
    assert_eq!(said(Some("n\n")), Some(false));
    assert_eq!(stands(), "off");

    // What the notice promises is what the worker holds itself to: the
    // limit in force, which is the config's where it sets one.
    assert!(ASKED.contains(&format!("up to {} times a day", work::DAILY_LIMIT)));
    assert_eq!(work::daily_limit(&ctx).unwrap(), work::DAILY_LIMIT);
    let config = dir.path().join("root/config.toml");
    let set = |value: &str| {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::write(&config, format!("[summaries]\ndaily_limit = {value}\n")).unwrap();
        std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o600)).unwrap();
    };
    set("7");
    assert_eq!(said(Some("n\n")), Some(false));
    let question = asked.borrow().last().cloned().unwrap();
    assert_eq!(question, ASKED.replace("up to 200 times", "up to 7 times"));
    assert_eq!(work::daily_limit(&ctx).unwrap(), 7);
    // A limit that is no positive number is refused before anybody is
    // asked.
    for value in ["0", "-1", "1.5", "\"many\""] {
        set(value);
        assert_eq!(said(Some("y\n")), None, "{value}");
    }
    assert_eq!(asked.borrow().len(), 8);
    assert_eq!(stands(), "off");
}

/// The user is asked the whole question. One of its three words is
/// recorded, an empty line is none, the default, and anything else and
/// nobody to ask change nothing: such an answer is not taken for none,
/// which would stand as the user's choice. `--writer` asks nothing.
#[test]
fn the_writer_question_is_asked_whole_and_only_its_words_are_an_answer() {
    use std::cell::RefCell;

    let asked = RefCell::new(Vec::new());
    let no_token = |_: &str| -> std::io::Result<Option<Hidden>> {
        panic!("the profile's writer needs no token")
    };
    let said = |answer: Option<&'static str>, writer: Option<work::ProfileWriter>| {
        let dir = private_tempdir();
        let ctx = Context::at(dir.path().join("root"), None);
        let ask = |question: &str| {
            asked.borrow_mut().push(question.to_owned());
            Ok(answer.map(str::to_owned))
        };
        let command = SummariesCommand::Profile(ProfileArgs { writer });
        let replied = match run_asking(&command, &ctx, &ask, &no_token) {
            Ok(Output::Written {
                changed: true,
                record: Record::ProfileWriter(chosen),
                ..
            }) => Some(chosen.profile),
            Ok(_) => panic!("a first choice changes the writer and shows it"),
            Err(error) => {
                assert_eq!(error.exit_code(), 2, "{answer:?}");
                None
            }
        };
        // What the next command finds on record.
        let again = SummariesCommand::Profile(ProfileArgs {
            writer: Some(work::ProfileWriter::Nobody),
        });
        let Ok(Output::Written { changed, .. }) = run_asking(&again, &ctx, &ask, &no_token) else {
            panic!("--writer none is taken");
        };
        (replied, replied == Some("none") || changed)
    };

    for (answer, taken) in [
        ("claude\n", Some("claude-code")),
        ("  Claude \r\n", Some("claude-code")),
        ("claude-code\n", Some("claude-code")),
        ("codex\n", Some("codex")),
        ("none\n", Some("none")),
        ("\n", Some("none")),
        ("yes\n", None),
        ("claude codex\n", None),
        ("anthropic\n", None),
    ] {
        assert_eq!(said(Some(answer), None), (taken, true), "{answer:?}");
    }
    // Nobody to ask: refused, and nothing is on record.
    assert_eq!(said(None, None), (None, true));
    assert_eq!(asked.borrow().len(), 10);
    assert!(
        asked
            .borrow()
            .iter()
            .all(|question| question == WRITER_ASKED),
        "{:?}",
        asked.borrow()
    );
    // The flag answers, and nobody is asked.
    let codex = work::ProfileWriter::Provider(Provider::Codex);
    assert_eq!(said(Some("none\n"), Some(codex)).0, Some("codex"));
    assert_eq!(asked.borrow().len(), 10);
}

/// Everything `summary on` puts before a user who is asked for the
/// token, word for word (docs/design/worker/2_design.md §4): the command
/// that makes it, that the paste is not shown, how long the token lasts
/// and that it cannot be cancelled, what it needs, what is not accepted,
/// and where it is saved or what it replaces.
#[test]
fn the_token_is_asked_for_with_what_setup_promises() {
    let fault = |code, detail: &str| work::SignInFault {
        code,
        detail: detail.to_owned(),
        fix: None,
    };
    let file = std::path::Path::new("/data/sign-in/claude-code");
    assert_eq!(
        token_question(
            &fault("signin_missing", "/data/sign-in/claude-code does not exist"),
            file
        ),
        "\
Scribe signs in to Claude Code with a token of its own. Run `claude setup-token`
in another terminal and paste the token here. What you paste is not shown.
The token is valid for a year, and we know of no documented way to cancel it
early. It needs a paid Claude plan. An API key is not accepted.
It is saved in /data/sign-in/claude-code.
Ctrl-C stops here and changes nothing.
Token: "
    );
    let replaced = token_question(
        &fault("signin_empty", "/data/sign-in/claude-code is empty"),
        file,
    );
    assert!(
        replaced.ends_with(
            "\n/data/sign-in/claude-code is empty: the token you paste replaces it.\n\
             Ctrl-C stops here and changes nothing.\nToken: "
        ),
        "{replaced}"
    );
}

/// The token is asked for only after a yes, once, and what is pasted is
/// saved before the switch is set: a no asks for none, and a paste that
/// is refused leaves the switch where it stood.
#[test]
fn the_token_is_asked_for_after_the_yes_and_saved_before_the_switch() {
    use std::cell::Cell;

    let dir = private_tempdir();
    let ctx = Context::at(dir.path().join("root"), None);
    let on = SummariesCommand::On(OnArgs { yes: false });
    let stands = || work::summaries(&ctx, Provider::ClaudeCode).unwrap();
    let file = dir.path().join("root/sign-in/claude-code");
    let asked = Cell::new(0);
    let run = |answer: &'static str, pasted: &'static str| {
        run_asking(&on, &ctx, &|_| Ok(Some(answer.to_owned())), &|_| {
            asked.set(asked.get() + 1);
            Ok(Some(Hidden::Line(pasted.to_owned())))
        })
    };
    let token = "an-invented-token-of-no-provider-0123456789\n";

    assert!(run("n\n", token).is_ok());
    assert_eq!(
        (asked.get(), stands(), file.exists()),
        (0, "never_set", false)
    );

    let Err(refused) = run("y\n", "\n") else {
        panic!("an empty paste turned summaries on");
    };
    assert_eq!(refused.code(), "signin_empty");
    assert_eq!(
        (asked.get(), stands(), file.exists()),
        (1, "never_set", false)
    );

    let Ok(Output::Written {
        changed,
        record: Record::Summaries(switched),
        ..
    }) = run("y\n", token)
    else {
        panic!("a yes and a token reply with where the switch stands");
    };
    assert!(changed);
    assert_eq!(
        switched.sign_in.as_ref().map(|sign_in| sign_in.state),
        Some("saved")
    );
    assert_eq!((asked.get(), stands()), (2, "on"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), token);

    // A usable sign-in is not asked for again.
    assert!(run("y\n", token).is_ok());
    assert_eq!(asked.get(), 2);
}

/// An unusable sign-in with no step says only the code and what was found:
/// no dangling `; `. With a step, the notice keeps `; <fix>` as before.
#[test]
fn an_unusable_sign_in_without_a_fix_has_no_trailing_separator() {
    let notices_with_fix = |fix: Option<String>| {
        notices(
            true,
            false,
            false,
            Ok(None),
            &work::Switched {
                provider: "claude-code",
                summaries: "on",
                changed: true,
                pause_ended: false,
                timer: work::TimerState {
                    state: "loaded",
                    code: None,
                    detail: None,
                    fix: None,
                    failed: false,
                },
                recorded: None,
                timer_lacks: Vec::new(),
                timer_stops_at_logout: false,
                sign_in: Some(Box::new(work::OwnSignIn {
                    state: "unusable",
                    code: Some("signin_unreadable"),
                    detail: Some(String::from("/data/sign-in/claude-code is unreadable")),
                    fix,
                })),
            },
        )
    };

    let said = notices_with_fix(None);
    let notice = said.last().expect("an unusable sign-in is noticed");
    assert_eq!(
        notice,
        "Scribe has no usable sign-in, so no worker summarises \
         (signin_unreadable): /data/sign-in/claude-code is unreadable",
        "{said:?}"
    );
    assert!(!notice.ends_with("; "), "{notice:?}");
    assert!(!notice.ends_with(';'), "{notice:?}");

    let said = notices_with_fix(Some(String::from("paste a token with `scribe summary on`")));
    let notice = said.last().expect("an unusable sign-in is noticed");
    assert_eq!(
        notice,
        "Scribe has no usable sign-in, so no worker summarises \
         (signin_unreadable): /data/sign-in/claude-code is unreadable; \
         paste a token with `scribe summary on`",
        "{said:?}"
    );
}
