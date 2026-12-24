#![cfg(unix)]
//! Regression tests for `typed::read_on` retry exhaustion across `session catch-up`
//! and the Claude Code hooks (ORB-41105).
//!
//! Admitted under STD-04 R23: exhausting all three TOCTOU retries (`ClaudeRead::Retry`
//! or `message_places` advancing between read and write) is a deterministic
//! interleaving fault that requires a `Transcripts` port seam.

use scribe_tools::transcript::ClaudeWindow;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use time::OffsetDateTime;
use time::macros::datetime;

use crate::app::hook::{self, PromptInput, StopInput};
use crate::app::session::{self, NotCaughtUp};
use crate::composition::Context;
use crate::runtime::audit::{Audited, Line};
use crate::runtime::error::CommandError;
use crate::runtime::{
    ClaudeRead, Clock, Ctx, Discovered, Touched, TranscriptState, Transcripts, Unreadable,
};
use crate::session::{ControlState, SessionControl};
use crate::testing::{Seed, private_tempdir, seed};
use crate::{ClaudeCapturePosition, Label, Project, Provider, SessionId, Store};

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
}

struct ChangingTranscripts<'a> {
    store: &'a Store,
    changing: SessionId,
    healthy: SessionId,
    changing_path: PathBuf,
    healthy_path: PathBuf,
    mode: ChangeMode,
    changing_calls: Cell<usize>,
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

    fn check(&self, _: Provider, _: &Path, _: &SessionId) -> Result<TranscriptState, String> {
        Ok(TranscriptState::Present)
    }

    fn read(&self, _: Provider, _: &Path) -> std::io::Result<Vec<u8>> {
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
        _: Option<u64>,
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

        // Hooks meeting the same condition still answer without an error.
        transcripts.changing_calls.set(0);
        let stop = hook::run(
            &ctx,
            hook::Command::Stop(StopInput {
                session: &changing,
                transcript_path: &changing_path,
                cwd: Some(String::from("/work")),
                provider: Provider::ClaudeCode,
                host: Label::sanitized("host", "host"),
                hand_off: true,
            }),
        )
        .expect("stop hook succeeds");
        let hook::Outcome::Replied(reply) = stop;
        assert_eq!(transcripts.changing_calls.get(), 3, "{mode:?}: stop hook");
        assert_eq!(reply.message, None, "{mode:?}: stop hook has no message");
        assert_eq!(reply.context, None, "{mode:?}: stop hook has no context");
        assert_eq!(reply.block, None, "{mode:?}: stop hook does not block");
        assert!(
            reply.outcomes.is_empty(),
            "{mode:?}: stop hook emits no error outcome: {:?}",
            reply.outcomes
        );

        transcripts.changing_calls.set(0);
        let mut read_past = |_: Provider, _: &SessionId, _: &Path| Ok(None);
        let prompt = hook::run(
            &ctx,
            hook::Command::UserPromptSubmit {
                input: PromptInput {
                    session: &changing,
                    transcript_path: &changing_path,
                    cwd: "/work",
                    prompt: "Keep the queue short.",
                    agent_originated: false,
                    provider: Provider::ClaudeCode,
                    host: Label::sanitized("host", "host"),
                },
                read_past: &mut read_past,
            },
        )
        .expect("prompt hook succeeds");
        let hook::Outcome::Replied(reply) = prompt;
        assert_eq!(transcripts.changing_calls.get(), 3, "{mode:?}: prompt hook");
        assert_eq!(reply.message, None, "{mode:?}: prompt hook has no message");
        assert_eq!(reply.context, None, "{mode:?}: prompt hook has no context");
        assert_eq!(reply.block, None, "{mode:?}: prompt hook does not block");
        assert!(
            reply.outcomes.is_empty(),
            "{mode:?}: prompt hook emits no error outcome: {:?}",
            reply.outcomes
        );
    }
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
