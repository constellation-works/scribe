#![cfg(unix)]
//! What the Claude Code hooks do where the typed save cannot: retry
//! exhaustion across `session catch-up` and the hooks (ORB-41105), a refused
//! transcript, and the byte limit each hook reads to (ORB-41245).
//!
//! Admitted under STD-04 R23: exhausting all three TOCTOU retries (`ClaudeRead::Retry`
//! or `message_places` advancing between read and write) is a deterministic
//! interleaving fault, a transcript that passes the check and is refused at
//! the read is another, and a limit of 256 MB is not observable without a file
//! of that size. All require a `Transcripts` port seam.

use scribe_tools::transcript::ClaudeWindow;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use time::OffsetDateTime;
use time::macros::datetime;

use crate::app::entry;
use crate::app::hook::{self, HookReply, PromptInput, SessionEndInput, StopInput};
use crate::app::session::{self, NotCaughtUp};
use crate::capture::prompt_sha256;
use crate::composition::Context;
use crate::entry::{Cite, ContentFrom, EntryId, NewEntry};
use crate::record::Topics;
use crate::runtime::audit::{Audited, HookOutcome, Line};
use crate::runtime::error::CommandError;
use crate::runtime::{
    ClaudeRead, Clock, Ctx, Discovered, Touched, TranscriptState, Transcripts, Unreadable,
};
use crate::session::{ControlState, SessionControl};
use crate::testing::{Seed, private_tempdir, seed};
use crate::{ClaudeCapturePosition, Label, Project, Provider, SessionId, Store};

/// Why the fake refuses a transcript: chat text that no audit line may hold.
const REFUSAL: &str = "Keep the queue short.";

const NOW: OffsetDateTime = datetime!(2026-12-23 12:00 UTC);

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> OffsetDateTime {
        NOW
    }

    fn now_precise(&self) -> OffsetDateTime {
        NOW
    }
}

#[derive(Clone, Copy, Debug)]
enum ChangeMode {
    /// Every read finds the transcript truncated or rewritten in place.
    AlwaysRetry,
    /// Every read succeeds, then a concurrent writer advances `message_places`
    /// before `read_on` commits.
    MovePlaceEveryTime,
    /// The first two reads retry, and the third succeeds.
    RetryTwiceThenSucceed,
    /// The transcript passes the check, and the read refuses it.
    RefusedAtRead,
    /// The check and the read both refuse the transcript.
    RefusedAlways,
}

/// The hooks that save, as they are run here.
#[derive(Clone, Copy, Debug)]
enum Hook {
    Prompt,
    ScribeLine,
    SettlingLine,
    Stop,
    SessionEnd,
}

impl Hook {
    const ALL: [Self; 4] = [Self::Prompt, Self::ScribeLine, Self::Stop, Self::SessionEnd];
}

struct ChangingTranscripts<'a> {
    store: &'a Store,
    changing: SessionId,
    healthy: SessionId,
    changing_path: PathBuf,
    healthy_path: PathBuf,
    mode: ChangeMode,
    changing_calls: Cell<usize>,
    check_calls: Cell<usize>,
    read_calls: Cell<usize>,
    /// The limit of each read of the changing chat.
    limits: RefCell<Vec<Option<u64>>>,
}

impl Transcripts for ChangingTranscripts<'_> {
    type Error = CommandError;

    fn dir(&self, _: Provider) -> Option<PathBuf> {
        None
    }

    fn files(&self, _: Provider) -> Result<Vec<(SessionId, PathBuf)>, CommandError> {
        Ok(vec![
            (self.changing.clone(), self.changing_path.clone()),
            (self.healthy.clone(), self.healthy_path.clone()),
        ])
    }

    fn antigravity_hook(
        &self,
        _: &Path,
        _: &SessionId,
    ) -> Result<Option<crate::transcript::antigravity::HookLog>, Unreadable> {
        unreachable!("the typed-message sweep runs no Antigravity hook")
    }

    fn check(&self, _: Provider, _: &Path, _: &SessionId) -> Result<TranscriptState, String> {
        self.check_calls.set(self.check_calls.get() + 1);
        match self.mode {
            ChangeMode::RefusedAlways => Err(String::from(REFUSAL)),
            ChangeMode::AlwaysRetry
            | ChangeMode::MovePlaceEveryTime
            | ChangeMode::RetryTwiceThenSucceed
            | ChangeMode::RefusedAtRead => Ok(TranscriptState::Present),
        }
    }

    fn read(&self, _: Provider, _: &Path) -> std::io::Result<Vec<u8>> {
        self.read_calls.set(self.read_calls.get() + 1);
        Ok(user_line(&self.changing, "c-1", "Keep the queue short."))
    }

    fn read_checked(
        &self,
        _: Provider,
        _: &Path,
        session: &SessionId,
    ) -> Result<Option<Vec<u8>>, Unreadable> {
        Ok(Some(user_line(session, "c-1", "Keep the queue short.")))
    }

    fn read_tail(
        &self,
        _: Provider,
        _: &Path,
        _: &SessionId,
    ) -> Result<Option<Vec<scribe_tools::transcript::Message>>, Unreadable> {
        unreachable!("not called by catch-up or typed hook save")
    }

    fn read_checked_unparsed(
        &self,
        _: Provider,
        _: &Path,
        _: &SessionId,
    ) -> Result<Option<Vec<u8>>, Unreadable> {
        unreachable!("not called by catch-up or typed hook save")
    }

    fn modified(&self, _: &Path) -> Option<std::time::SystemTime> {
        None
    }

    fn project_of(&self, _: &Path) -> Project {
        "scribe".parse().unwrap()
    }

    fn claude_header(
        &self,
        _: Provider,
        _: &Path,
        _: &SessionId,
    ) -> Result<Option<Vec<u8>>, Unreadable> {
        unreachable!("not called by catch-up or typed hook save")
    }

    fn discovered(&self, _: Provider) -> Result<Discovered, CommandError> {
        unreachable!("catch-up lists through `listed`")
    }

    fn listed(&self, _: Provider) -> Result<Discovered, CommandError> {
        Ok(Discovered {
            files: vec![
                (self.changing.clone(), self.changing_path.clone()),
                (self.healthy.clone(), self.healthy_path.clone()),
            ],
            refused: Vec::new(),
            ambiguous: Vec::new(),
        })
    }

    fn locate_own(&self, _: Provider, _: &SessionId) -> Result<Option<PathBuf>, CommandError> {
        unreachable!("not called by catch-up or typed hook save")
    }

    fn claude_window(
        &self,
        _: Provider,
        _: &Path,
        session: &SessionId,
        _: Option<&ClaudeCapturePosition>,
        limit: Option<u64>,
        _: Touched,
    ) -> Result<Option<ClaudeRead>, Unreadable> {
        if session == &self.healthy {
            let bytes = user_line(&self.healthy, "h-1", "In the healthy chat.");
            return Ok(Some(ClaudeRead::Window(Some(ClaudeWindow {
                resumed: false,
                position: position("healthy", i64::try_from(bytes.len()).unwrap()),
                bytes,
            }))));
        }
        assert_eq!(session, &self.changing);
        self.limits.borrow_mut().push(limit);
        let attempt = self.changing_calls.get() + 1;
        self.changing_calls.set(attempt);
        let step = i64::try_from(attempt).unwrap();
        match self.mode {
            ChangeMode::AlwaysRetry => Ok(Some(ClaudeRead::Retry)),
            ChangeMode::MovePlaceEveryTime => {
                // Advance the saved place after `read_on` read `before`, so the
                // compare-and-swap in `ctx.store.write` retries on every attempt.
                self.store
                    .write(|tx| {
                        tx.messages().keep_place(
                            session,
                            1,
                            false,
                            &position("concurrent", step),
                            &[],
                        )
                    })
                    .unwrap();
                let bytes = user_line(session, "c-1", "In the changing chat.");
                Ok(Some(ClaudeRead::Window(Some(ClaudeWindow {
                    resumed: false,
                    position: position("changing", 100 + step),
                    bytes,
                }))))
            }
            ChangeMode::RefusedAtRead | ChangeMode::RefusedAlways => {
                Err(Unreadable::Refused(String::from(REFUSAL)))
            }
            ChangeMode::RetryTwiceThenSucceed => {
                if attempt <= 2 {
                    Ok(Some(ClaudeRead::Retry))
                } else {
                    let bytes = user_line(session, "c-1", "In the changing chat.");
                    Ok(Some(ClaudeRead::Window(Some(ClaudeWindow {
                        resumed: false,
                        position: position("changing", i64::try_from(bytes.len()).unwrap()),
                        bytes,
                    }))))
                }
            }
        }
    }
}

fn user_line(session: &SessionId, uuid: &str, text: &str) -> Vec<u8> {
    format!(
        "{{\"type\":\"user\",\"uuid\":\"{uuid}\",\"sessionId\":\"{session}\",\
         \"timestamp\":\"2026-12-23T12:00:00Z\",\"cwd\":\"/work\",\
         \"message\":{{\"role\":\"user\",\"content\":\"{text}\"}}}}\n"
    )
    .into_bytes()
}

fn position(file_id: &str, offset: i64) -> ClaudeCapturePosition {
    ClaudeCapturePosition {
        file_id: file_id.to_owned(),
        offset,
        modified: format!("1700000000:{offset}"),
        boundary: format!("{offset:064x}"),
    }
}

fn switch_on() -> SessionControl {
    SessionControl {
        provider: Provider::ClaudeCode,
        on: true,
        since: Some(NOW),
        ..SessionControl::default()
    }
}

fn run_hook(
    ctx: &Ctx<'_, CommandError>,
    session: &SessionId,
    path: &Path,
    hook: Hook,
) -> HookReply {
    let mut read_past = |_: Provider, _: &SessionId, _: &Path| Ok(None);
    let command = match hook {
        Hook::Prompt | Hook::ScribeLine | Hook::SettlingLine => hook::Command::UserPromptSubmit {
            input: PromptInput {
                session,
                transcript_path: path,
                cwd: "/work",
                prompt: match hook {
                    Hook::ScribeLine => "/scribe status",
                    Hook::SettlingLine => "#scribe approve p-1",
                    Hook::Prompt | Hook::Stop | Hook::SessionEnd => "Keep the queue short.",
                },
                agent_originated: false,
                provider: Provider::ClaudeCode,
                host: Label::sanitized("host", "host"),
            },
            read_past: &mut read_past,
        },
        Hook::Stop => hook::Command::Stop(StopInput {
            session,
            transcript_path: path,
            cwd: Some(String::from("/work")),
            provider: Provider::ClaudeCode,
            host: Label::sanitized("host", "host"),
            hand_off: true,
        }),
        Hook::SessionEnd => hook::Command::SessionEnd(SessionEndInput {
            session,
            transcript_path: Some(path),
        }),
    };
    let hook::Outcome::Replied(reply) = hook::run(ctx, command).expect("the hook succeeds");
    *reply
}

/// The hook neither blocks nor tells anything because a save failed; a
/// `/scribe` line blocks with its own answer only.
fn assert_quiet(reply: &HookReply, hook: Hook) {
    assert_eq!(reply.message, None, "{hook:?}");
    assert_eq!(reply.context, None, "{hook:?}");
    match hook {
        Hook::ScribeLine => {
            let answer = reply.block.as_deref().unwrap();
            assert!(!answer.contains("save"), "{answer}");
        }
        Hook::Prompt | Hook::SettlingLine | Hook::Stop | Hook::SessionEnd => {
            assert_eq!(reply.block, None, "{hook:?}");
        }
    }
}

/// The codes of the lines about `session`'s saved messages.
fn save_lines(reply: &HookReply, session: &SessionId) -> Vec<Option<&'static str>> {
    let target = Some(format!("messages:{session}"));
    reply
        .outcomes
        .iter()
        .filter(|outcome| outcome.target == target)
        .map(|outcome| outcome.error_code)
        .collect()
}

#[test]
fn catch_up_fails_and_hooks_stay_silent_when_every_read_attempt_sees_a_change() {
    let changing: SessionId = "11111111-1111-4111-8111-111111111111".parse().unwrap();
    let healthy: SessionId = "22222222-2222-4222-8222-222222222222".parse().unwrap();

    for mode in [ChangeMode::AlwaysRetry, ChangeMode::MovePlaceEveryTime] {
        let dir = private_tempdir();
        let root = dir.path().join("store");
        let mut control = ControlState::default();
        control.sessions.insert(changing.clone(), switch_on());
        control.sessions.insert(healthy.clone(), switch_on());
        seed(
            &root,
            &Seed {
                control,
                ..Seed::default()
            },
        );
        let host = Context::at(root, None);
        let changing_path = dir.path().join(format!("{changing}.jsonl"));
        let healthy_path = dir.path().join(format!("{healthy}.jsonl"));
        let transcripts = ChangingTranscripts {
            store: host.store(),
            changing: changing.clone(),
            healthy: healthy.clone(),
            changing_path: changing_path.clone(),
            healthy_path,
            mode,
            changing_calls: Cell::new(0),
            check_calls: Cell::new(0),
            read_calls: Cell::new(0),
            limits: RefCell::default(),
        };
        let ctx = Ctx {
            clock: &FixedClock,
            transcripts: &transcripts,
            ..host.core()
        };

        let outcome =
            session::run(&ctx, Provider::ClaudeCode, session::Command::CatchUp).expect("catch-up");
        let lines = outcome.lines();
        let session::Outcome::CaughtUp(done) = outcome else {
            panic!("expected CaughtUp outcome");
        };
        assert_eq!(
            transcripts.changing_calls.get(),
            3,
            "{mode:?}: catch-up tries three times"
        );
        assert_eq!(done.chats, 1, "{mode:?}: unread chat is not counted");
        assert_eq!(done.saved, vec![(healthy.clone(), 1)], "{mode:?}");
        assert_eq!(done.no_transcript, 0, "{mode:?}");
        assert_eq!(
            done.failed,
            vec![NotCaughtUp {
                session: changing.clone(),
                code: "transcript_changed",
            }],
            "{mode:?}: unread chat is listed under failed with stable code"
        );
        assert_eq!(
            lines,
            vec![
                Line::success(Some(format!("messages:{healthy}"))),
                Line::failure(Some(format!("messages:{changing}")), "transcript_changed"),
            ],
            "{mode:?}: audit records failure code for unread chat"
        );

        // Hooks meeting the same condition still answer without an error,
        // and each leaves one line with that code.
        for hook in Hook::ALL {
            transcripts.changing_calls.set(0);
            let reply = run_hook(&ctx, &changing, &changing_path, hook);
            assert_eq!(transcripts.changing_calls.get(), 3, "{mode:?}: {hook:?}");
            assert_quiet(&reply, hook);
            assert_eq!(
                save_lines(&reply, &changing),
                [Some("transcript_changed")],
                "{mode:?}: {hook:?}: {:?}",
                reply.outcomes
            );
        }
    }
}

/// Run `test` with one recorded chat whose transcript behaves as `mode` says.
fn with_one_chat(
    mode: ChangeMode,
    test: impl FnOnce(&Ctx<'_, CommandError>, &SessionId, &Path, &ChangingTranscripts<'_>),
) {
    let changing: SessionId = "11111111-1111-4111-8111-111111111111".parse().unwrap();
    let healthy: SessionId = "22222222-2222-4222-8222-222222222222".parse().unwrap();
    let dir = private_tempdir();
    let root = dir.path().join("store");
    let mut control = ControlState::default();
    control.sessions.insert(changing.clone(), switch_on());
    seed(
        &root,
        &Seed {
            control,
            ..Seed::default()
        },
    );
    let host = Context::at(root, None);
    let path = dir.path().join(format!("{changing}.jsonl"));
    let transcripts = ChangingTranscripts {
        store: host.store(),
        changing: changing.clone(),
        healthy: healthy.clone(),
        changing_path: path.clone(),
        healthy_path: dir.path().join(format!("{healthy}.jsonl")),
        mode,
        changing_calls: Cell::new(0),
        check_calls: Cell::new(0),
        read_calls: Cell::new(0),
        limits: RefCell::default(),
    };
    let ctx = Ctx {
        clock: &FixedClock,
        transcripts: &transcripts,
        ..host.core()
    };
    test(&ctx, &changing, &path, &transcripts);
}

fn seed_unfilled_cite(store: &Store, session: &SessionId) {
    let draft = NewEntry {
        tag: "preferences".parse().unwrap(),
        project: "scribe".parse().unwrap(),
        topics: Topics::default(),
        related: Vec::new(),
        provider: String::from("claude-code").try_into().unwrap(),
        host: Label::sanitized("host", "host"),
        created: NOW,
        said: String::from("#scribe preferences: keep the queue short"),
        content: String::from("keep the queue short"),
        content_from: ContentFrom::Instruction,
        cite: Cite {
            session: session.clone(),
            message: None,
            at: NOW,
            prompt_sha256: prompt_sha256("Keep the queue short."),
            line: 1,
            cwd: String::from("/work"),
        },
        review_after: None,
        window: None,
        quote: None,
        stated_by: None,
    };
    let id: EntryId = "preferences-1".parse().unwrap();
    store
        .write(|tx| tx.entries().put(&draft.into_entry(id), true))
        .unwrap();
}

#[test]
fn a_refused_transcript_leaves_one_line_and_no_text() {
    for mode in [ChangeMode::RefusedAtRead, ChangeMode::RefusedAlways] {
        with_one_chat(mode, |ctx, session, path, transcripts| {
            seed_unfilled_cite(ctx.store, session);
            for hook in [
                Hook::Prompt,
                Hook::ScribeLine,
                Hook::SettlingLine,
                Hook::Stop,
                Hook::SessionEnd,
            ] {
                transcripts.check_calls.set(0);
                transcripts.read_calls.set(0);
                let reply = run_hook(ctx, session, path, hook);
                let refusals: Vec<_> = reply
                    .outcomes
                    .iter()
                    .filter(|outcome| outcome.error_code == Some("provenance_failed"))
                    .collect();
                // One line, whichever reports it: the save, or the hook's
                // own check of the transcript.
                assert_eq!(
                    refusals.len(),
                    1,
                    "{mode:?}: {hook:?}: {:?}",
                    reply.outcomes
                );
                for HookOutcome { target, .. } in &reply.outcomes {
                    assert!(
                        !target.as_deref().unwrap_or_default().contains("queue"),
                        "{target:?}"
                    );
                }
                if matches!(hook, Hook::Stop) {
                    let message = reply.message.as_deref().unwrap();
                    assert!(
                        message.starts_with("scribe: could not check for #scribe markers — "),
                        "{mode:?}: {message}"
                    );
                    assert_eq!(
                        transcripts.check_calls.get(),
                        1,
                        "{mode:?}: Stop must not re-check the refused transcript in fill_cites"
                    );
                    assert_eq!(
                        transcripts.read_calls.get(),
                        0,
                        "{mode:?}: Stop must not read a refused transcript in fill_cites"
                    );
                    assert!(
                        entry::has_unfilled_cites(ctx.store, session).unwrap(),
                        "{mode:?}: Stop must leave the cite unfilled"
                    );
                    if matches!(mode, ChangeMode::RefusedAtRead) {
                        assert_eq!(
                            save_lines(&reply, session),
                            [Some("provenance_failed")],
                            "{mode:?}: {hook:?}"
                        );
                    }
                }
                if matches!(hook, Hook::Prompt | Hook::SessionEnd) {
                    assert_quiet(&reply, hook);
                    assert_eq!(
                        save_lines(&reply, session),
                        [Some("provenance_failed")],
                        "{mode:?}: {hook:?}"
                    );
                }
            }
        });
    }
}

#[test]
fn a_prompt_reads_32_mb_and_the_end_of_a_turn_or_chat_256_mb() {
    with_one_chat(
        ChangeMode::RetryTwiceThenSucceed,
        |ctx, session, path, transcripts| {
            for (hook, limit) in [
                (Hook::Prompt, 32 * 1024 * 1024),
                (Hook::ScribeLine, 32 * 1024 * 1024),
                (Hook::Stop, 256 * 1024 * 1024),
                (Hook::SessionEnd, 256 * 1024 * 1024),
            ] {
                transcripts.limits.borrow_mut().clear();
                run_hook(ctx, session, path, hook);
                let limits = transcripts.limits.borrow();
                assert!(!limits.is_empty(), "{hook:?} reads");
                assert!(
                    limits.iter().all(|read| *read == Some(limit)),
                    "{hook:?}: {limits:?}"
                );
            }
        },
    );
}

#[test]
fn catch_up_counts_a_chat_that_succeeds_after_earlier_retries() {
    let changing: SessionId = "11111111-1111-4111-8111-111111111111".parse().unwrap();
    let healthy: SessionId = "22222222-2222-4222-8222-222222222222".parse().unwrap();
    let dir = private_tempdir();
    let root = dir.path().join("store");
    let mut control = ControlState::default();
    control.sessions.insert(changing.clone(), switch_on());
    control.sessions.insert(healthy.clone(), switch_on());
    seed(
        &root,
        &Seed {
            control,
            ..Seed::default()
        },
    );
    let host = Context::at(root, None);
    let transcripts = ChangingTranscripts {
        store: host.store(),
        changing: changing.clone(),
        healthy: healthy.clone(),
        changing_path: dir.path().join(format!("{changing}.jsonl")),
        healthy_path: dir.path().join(format!("{healthy}.jsonl")),
        mode: ChangeMode::RetryTwiceThenSucceed,
        changing_calls: Cell::new(0),
        check_calls: Cell::new(0),
        read_calls: Cell::new(0),
        limits: RefCell::default(),
    };
    let ctx = Ctx {
        clock: &FixedClock,
        transcripts: &transcripts,
        ..host.core()
    };

    let outcome =
        session::run(&ctx, Provider::ClaudeCode, session::Command::CatchUp).expect("catch-up");
    let session::Outcome::CaughtUp(done) = outcome else {
        panic!("expected CaughtUp outcome");
    };
    assert_eq!(transcripts.changing_calls.get(), 3);
    assert_eq!(done.chats, 2);
    assert_eq!(done.saved, vec![(changing, 1), (healthy, 1)]);
    assert!(done.failed.is_empty());
}
