//! A worker's limits (docs/design/worker/2_design.md §2, §3, §9), with a
//! substitute clock and provider. The limits are 10 windows, 12 and 30
//! minutes and 200 calls a day, which no test of the built binary can wait
//! for or reach, so they are tested here, on the worker's own loop with the
//! real store and the real `prepare` and `apply` (STD-04 R23). So is a
//! sign-in file replaced while a call is out: the binary's substitute
//! provider is confined and cannot reach the store. What a real call, a
//! second worker, a kill, a stop signal and a refused sign-in do is tested
//! through the binary (`crates/scribe/tests/session_pass/work.rs`).

use scribe_core::app::session;
use scribe_core::app::work::{self, Ask, Failed, Host, Report, run_with};
use scribe_core::composition::Context;
use scribe_core::composition::Env as AppEnv;
use scribe_core::control::{self, Switch};
use scribe_core::testing::{StoreTestReads as _, ViewTestReads as _};
use scribe_core::{CommandError, Provider, SessionId};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use time::macros::datetime;
use time::{Duration, OffsetDateTime};

use crate::command::tests::fixture::{private_dir_all, private_tempdir};

/// A store, and a home with recorded Claude Code chats that are due.
struct Setup {
    dir: tempfile::TempDir,
    ctx: Context,
}

impl Setup {
    /// `chats` due chats of one window each, with summaries on. Nobody
    /// writes the profile: these are tests of the windows, and no worker
    /// here ends with a profile call.
    fn new(chats: usize) -> Self {
        let setup = Self::unasked(chats);
        setup.profile_writer(work::ProfileWriter::Nobody);
        setup
    }

    /// [`Setup::new`] where the user has not said who writes the profile.
    fn unasked(chats: usize) -> Self {
        let dir = private_tempdir();
        let home = dir.path().join("home");
        private_dir_all(&home.join(".claude/projects/-work"));
        // A scribe in its build folder loads a job only through a
        // stand-in: this one agrees to everything.
        let manager = dir.path().join("service-manager");
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(&manager, "#!/bin/sh\nexit 0\n").unwrap();
            std::fs::set_permissions(&manager, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let env = AppEnv {
            home: Some(home.into_os_string()),
            service_manager: Some(manager.into_os_string()),
            ..Default::default()
        };
        let ctx = Context::resolve(Some(&dir.path().join("root")), &env).unwrap();
        let setup = Self { dir, ctx };
        for chat in 0..chats {
            setup.record(chat);
        }
        setup.summaries(true);
        setup
    }

    fn id(chat: usize) -> SessionId {
        format!("0a1b2c3d-0000-4000-8000-{chat:012}")
            .parse()
            .unwrap()
    }

    /// The user's answer to who writes the profile.
    fn profile_writer(&self, writer: work::ProfileWriter) {
        work::exec(&self.ctx, work::Command::Profile { writer }).unwrap();
    }

    /// Run `statement` on the store's database, as another process would.
    fn sql(&self, statement: &str) {
        let db = self.ctx.store().root().join("scribe.db");
        let conn = rusqlite::Connection::open(db).unwrap();
        conn.execute_batch(statement).unwrap();
    }

    /// Whether a profile was written, and the code of the profile run's
    /// last failure.
    fn profile(&self) -> (bool, Option<String>) {
        let root = self.ctx.store().root();
        let conn = rusqlite::Connection::open(root.join("scribe.db")).unwrap();
        let code = conn
            .query_row("SELECT code FROM summary_profile", [], |row| row.get(0))
            .unwrap_or(None);
        (root.join("memory/profile.md").exists(), code)
    }

    /// Write chat `chat`'s transcript, switch it on and mark it due.
    fn record(&self, chat: usize) {
        self.record_saying(chat, &format!("Invented words of chat {chat}."));
    }

    /// [`Setup::record`] for a chat whose one typed message is `said`.
    fn record_saying(&self, chat: usize, said: &str) {
        use std::os::unix::fs::PermissionsExt;
        let id = Self::id(chat);
        let path = self
            .dir
            .path()
            .join(format!("home/.claude/projects/-work/{id}.jsonl"));
        let line = json!({
            "type": "user", "uuid": format!("u-{chat}"), "timestamp": "2026-11-03T06:00:00Z",
            "cwd": "/nonexistent/work/scribe",
            "message": {"role": "user", "content": said},
        });
        std::fs::write(&path, format!("{line}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        self.unread(chat);
    }

    /// Switch chat `chat` on and mark it due, with no transcript written.
    fn unread(&self, chat: usize) {
        let id = Self::id(chat);
        self.ctx
            .store()
            .update_control(|state| {
                control::switch(state, &id, &Switch::On, self.ctx.now());
                state.sessions.get_mut(&id).unwrap().due = true;
            })
            .unwrap();
    }

    fn summaries(&self, on: bool) {
        let provider = Provider::ClaudeCode;
        work::exec(
            &self.ctx,
            work::Command::Summaries {
                provider,
                on,
                forget_sign_in: false,
                sign_in: None,
            },
        )
        .unwrap();
    }

    /// How many chats have a record.
    fn summarised(&self, chats: usize) -> usize {
        (0..chats)
            .filter(|chat| self.ctx.store().session(&Self::id(*chat)).is_ok())
            .count()
    }

    /// How many chats back off or wait.
    fn backing_off(&self) -> usize {
        let state = self.ctx.store().control().unwrap();
        state
            .sessions
            .values()
            .filter(|switch| switch.retry_after.is_some())
            .count()
    }
}

/// A clock the test moves, and a provider that answers every window.
struct Fake<'a> {
    now: Cell<OffsetDateTime>,
    /// How long each call takes, by the clock.
    takes: Cell<Duration>,
    limit: u32,
    /// What each call was sent.
    sent: RefCell<Vec<String>>,
    /// Run during each call for a window, before it answers.
    during: Option<&'a dyn Fn()>,
    /// Run during each call for the profile, before it answers.
    during_profile: Option<&'a dyn Fn()>,
    /// How many of the next profile answers are ones `apply` refuses.
    refused_profiles: Cell<u32>,
    /// How the next profile call ends, where not with a profile.
    profile_end: RefCell<Option<Result<Value, Failed>>>,
    /// Whether the provider refuses the sign-in.
    refuses: bool,
    /// How the next calls end, in order: with a failure, or with an answer
    /// for `None`. A call beyond them is answered.
    ends: RefCell<std::collections::VecDeque<Option<Failed>>>,
}

impl Fake<'_> {
    fn new() -> Self {
        Self {
            now: Cell::new(datetime!(2026-12-23 10:00 UTC)),
            takes: Cell::new(Duration::ZERO),
            limit: work::DAILY_LIMIT,
            sent: RefCell::new(Vec::new()),
            during: None,
            during_profile: None,
            refused_profiles: Cell::new(0),
            profile_end: RefCell::default(),
            refuses: false,
            ends: RefCell::default(),
        }
    }

    fn run(&self, setup: &Setup) -> Report {
        run_with(&setup.ctx, self).unwrap()
    }
}

impl Host for Fake<'_> {
    fn now(&self) -> OffsetDateTime {
        self.now.get()
    }

    fn daily_limit(&self, _ctx: &Context) -> Result<u32, CommandError> {
        Ok(self.limit)
    }

    fn ready(&self, _ctx: &Context) -> Result<(), Failed> {
        Ok(())
    }

    fn mask_sign_in(&self, _ctx: &Context) {}

    fn call(&self, _ctx: &Context, ask: &Ask<'_>) -> Result<Value, Failed> {
        let text = String::from_utf8(ask.text.to_vec()).unwrap();
        // The profile's answer is told by its schema.
        if ask.schema.contains("milestones") {
            self.sent.borrow_mut().push(text);
            if let Some(during) = self.during_profile {
                during();
            }
            if let Some(end) = self.profile_end.take() {
                return end;
            }
            if self.refused_profiles.get() > 0 {
                self.refused_profiles.set(self.refused_profiles.get() - 1);
                return Ok(json!({"profile": "No headings.", "milestones": []}));
            }
            let profile = "## Role and work\n\n## Current focus\n\n## Projects\n\
                           - Invented work.\n\n## Goals\n\n## Environment\n\n\
                           ## How they work\n\n## Pinned\n\n";
            return Ok(json!({"profile": profile, "milestones": []}));
        }
        // The request is the text's last line.
        let sent: Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
        let first = sent["request"]["messages"][0]["uuid"].clone();
        self.sent.borrow_mut().push(text);
        self.now.set(self.now.get() + self.takes.get());
        if let Some(during) = self.during {
            during();
        }
        if self.refuses {
            return Err(Failed::SignIn);
        }
        if let Some(Some(failed)) = self.ends.borrow_mut().pop_front() {
            return Err(failed);
        }
        Ok(json!({
            "title": "An invented chat", "summary": "Invented words were said.",
            "goals": "None.", "open": null, "next": [], "topics": [], "related": [],
            "terms": [],
            "new": [{
                "starts_at": first, "heading": "Words", "text": "Invented words.",
                "topics": [], "related": [],
            }],
        }))
    }
}

/// A host that notes what the worker asks of it, in order, and can turn
/// summaries off at one reading of the clock.
struct Noting<'a> {
    fake: &'a Fake<'a>,
    setup: &'a Setup,
    /// One letter for each thing asked: `n` the clock, `r` whether a call
    /// can be made, `c` a call.
    asked: RefCell<String>,
    /// The reading of the clock, counted from 0, at which summaries are
    /// turned off.
    off_at: Option<usize>,
}

impl<'a> Noting<'a> {
    fn new(fake: &'a Fake<'a>, setup: &'a Setup, off_at: Option<usize>) -> Self {
        Self {
            fake,
            setup,
            asked: RefCell::default(),
            off_at,
        }
    }
}

impl Host for Noting<'_> {
    fn now(&self) -> OffsetDateTime {
        let reading = self.asked.borrow().matches('n').count();
        self.asked.borrow_mut().push('n');
        if self.off_at == Some(reading) {
            self.setup.summaries(false);
        }
        self.fake.now()
    }

    fn daily_limit(&self, ctx: &Context) -> Result<u32, CommandError> {
        self.fake.daily_limit(ctx)
    }

    fn ready(&self, ctx: &Context) -> Result<(), Failed> {
        self.asked.borrow_mut().push('r');
        self.fake.ready(ctx)
    }

    fn mask_sign_in(&self, ctx: &Context) {
        self.fake.mask_sign_in(ctx);
    }

    fn call(&self, ctx: &Context, ask: &Ask<'_>) -> Result<Value, Failed> {
        self.asked.borrow_mut().push('c');
        self.fake.call(ctx, ask)
    }
}

/// A host that notes what the worker asks of it, in order, and makes one
/// change to the store at one reading of the clock.
struct Changing<'a> {
    fake: &'a Fake<'a>,
    /// One letter for each thing asked: `n` the clock, `r` whether a call
    /// can be made, `c` a call for a window, `p` a call for the profile.
    asked: RefCell<String>,
    /// The reading of the clock, counted from 0, at which `change` runs.
    at: Option<usize>,
    change: &'a dyn Fn(),
}

impl Host for Changing<'_> {
    fn now(&self) -> OffsetDateTime {
        let reading = self.asked.borrow().matches('n').count();
        self.asked.borrow_mut().push('n');
        if self.at == Some(reading) {
            (self.change)();
        }
        self.fake.now()
    }

    fn daily_limit(&self, ctx: &Context) -> Result<u32, CommandError> {
        self.fake.daily_limit(ctx)
    }

    fn ready(&self, ctx: &Context) -> Result<(), Failed> {
        self.asked.borrow_mut().push('r');
        self.fake.ready(ctx)
    }

    fn mask_sign_in(&self, ctx: &Context) {
        self.fake.mask_sign_in(ctx);
    }

    fn call(&self, ctx: &Context, ask: &Ask<'_>) -> Result<Value, Failed> {
        let profile = ask.schema.contains("milestones");
        self.asked
            .borrow_mut()
            .push(if profile { 'p' } else { 'c' });
        self.fake.call(ctx, ask)
    }
}

/// A host that takes the sign-in when the worker asks it to, as the real
/// one does, and notes what the worker had done by then.
struct Taking<'a> {
    fake: Fake<'a>,
    /// Whether the worker's hourly reading was on record when it asked.
    looked: Cell<Option<bool>>,
    /// Run right after the sign-in was taken.
    then: &'a dyn Fn(),
}

impl Host for Taking<'_> {
    fn now(&self) -> OffsetDateTime {
        self.fake.now()
    }

    fn daily_limit(&self, ctx: &Context) -> Result<u32, CommandError> {
        self.fake.daily_limit(ctx)
    }

    fn ready(&self, ctx: &Context) -> Result<(), Failed> {
        self.fake.ready(ctx)
    }

    fn mask_sign_in(&self, ctx: &Context) {
        let look = ctx
            .store()
            .read()
            .sessions()
            .worker_look(Provider::ClaudeCode)
            .unwrap();
        self.looked.set(Some(look.is_some()));
        scribe_core::testing::take_own_sign_in(ctx);
        (self.then)();
    }

    fn call(&self, ctx: &Context, ask: &Ask<'_>) -> Result<Value, Failed> {
        self.fake.call(ctx, ask)
    }
}

/// A provider whose first summary is too long, and who then answers the
/// request for a shorter one.
struct Shortening<'a> {
    inner: Fake<'a>,
    headers: Cell<u32>,
}

impl Host for Shortening<'_> {
    fn now(&self) -> OffsetDateTime {
        self.inner.now()
    }

    fn daily_limit(&self, ctx: &Context) -> Result<u32, CommandError> {
        self.inner.daily_limit(ctx)
    }

    fn ready(&self, ctx: &Context) -> Result<(), Failed> {
        self.inner.ready(ctx)
    }

    fn mask_sign_in(&self, ctx: &Context) {
        self.inner.mask_sign_in(ctx);
    }

    fn call(&self, ctx: &Context, ask: &Ask<'_>) -> Result<Value, Failed> {
        // Only the request for a whole window asks for new entries.
        if !ask.schema.contains("\"new\"") {
            self.headers.set(self.headers.get() + 1);
            return Ok(json!({
                "title": "An invented chat", "summary": "Shortened.",
                "goals": "None.", "next": [],
            }));
        }
        let mut answer = self.inner.call(ctx, ask)?;
        answer["summary"] = json!("s".repeat(1201));
        Ok(answer)
    }
}

#[test]
fn a_worker_starts_at_most_ten_windows() {
    let setup = Setup::new(12);
    let fake = Fake::new();

    let report = fake.run(&setup);

    assert_eq!(
        (report.windows, report.written, report.calls, report.code),
        (10, 10, 10, Some("window_limit")),
        "{report:?}"
    );
    assert!(report.waiting > 0, "{report:?}");
    assert_eq!(setup.summarised(12), 10);
    // Each call carries the fixed instructions and one window as data.
    let sent = fake.sent.borrow();
    assert!(sent[0].starts_with("Apply request.instructions when supplied"));
    assert!(sent[0].contains("Invented words of chat"), "{}", sent[0]);
    // The next worker takes what is left.
    let next = Fake::new().run(&setup);
    assert_eq!(
        (next.written, next.code, next.waiting),
        (2, None, 0),
        "{next:?}"
    );
}

/// A worker takes at most 64 steps and says so when they are used up, so a
/// null code never stands for work it did not see the end of. Sixty chats
/// without a transcript: each step makes one wait or ends a selection of
/// five, so 64 steps reach 54 of them. The next worker takes the rest, and
/// its code is null: no chat it could summarise is left.
#[test]
fn a_worker_that_uses_up_its_steps_says_so() {
    let setup = Setup::new(0);
    for chat in 0..60 {
        setup.unread(chat);
    }

    let report = Fake::new().run(&setup);

    assert_eq!(
        (report.windows, report.calls, report.code, report.waiting),
        (0, 0, Some("step_limit"), 60),
        "{report:?}"
    );
    assert_eq!(setup.backing_off(), 54);
    let next = Fake::new().run(&setup);
    assert_eq!(
        (next.windows, next.calls, next.code, next.waiting),
        (0, 0, None, 60),
        "{next:?}"
    );
    assert_eq!(setup.backing_off(), 60);
}

#[test]
fn a_worker_starts_no_window_after_twelve_minutes() {
    let edge = Duration::minutes(12);
    for (takes, started) in [
        // Windows start at 0, 5 and 10 minutes; at 15 none does.
        (Duration::minutes(5), 3),
        (edge - Duration::SECOND, 2),
        (edge, 1),
    ] {
        let setup = Setup::new(4);
        let fake = Fake::new();
        fake.takes.set(takes);

        let report = fake.run(&setup);

        assert_eq!(
            (report.windows, report.written, report.code),
            (started, started, Some("start_limit")),
            "calls of {takes}: {report:?}"
        );
        assert_eq!(setup.summarised(4), started);
    }
}

/// The second call of a window can be the request for a shorter summary,
/// which is not the window again.
#[test]
fn a_summary_too_long_is_shortened_by_a_second_call() {
    let setup = Setup::new(1);
    let host = Shortening {
        inner: Fake::new(),
        headers: Cell::new(0),
    };

    let report = run_with(&setup.ctx, &host).unwrap();

    assert_eq!(
        (report.windows, report.written, report.failed, report.calls),
        (1, 1, 0, 2),
        "{report:?}"
    );
    assert_eq!(host.headers.get(), 1);
    let stored = setup.ctx.store().session(&Setup::id(0)).unwrap();
    assert_eq!(stored.record.summary.trim(), "Shortened.");
}

/// A worker that wakes past its deadline, as on a laptop that slept during
/// a call, stores nothing more and calls nothing more. The call it made is
/// counted, and its chat does not back off.
#[test]
fn a_worker_past_thirty_minutes_neither_calls_nor_stores() {
    let setup = Setup::new(2);
    let fake = Fake::new();
    fake.takes.set(Duration::minutes(31));

    let report = fake.run(&setup);

    assert_eq!(
        (
            report.calls,
            report.calls_today,
            report.written,
            report.failed,
            report.code
        ),
        (1, 1, 0, 0, Some("worker_deadline")),
        "{report:?}"
    );
    assert_eq!((setup.summarised(2), setup.backing_off()), (0, 0));

    // An orderly end: the deadline passes between two windows.
    let orderly = Fake::new();
    orderly.takes.set(Duration::minutes(10));
    let first = orderly.run(&setup);
    assert_eq!((first.written, first.code), (2, None), "{first:?}");
    setup.record(2);
    orderly.takes.set(Duration::ZERO);
    let late = Fake {
        now: Cell::new(orderly.now.get()),
        ..Fake::new()
    };
    let none = run_late(&setup, &late);
    assert_eq!(
        (none.calls, none.code),
        (0, Some("worker_deadline")),
        "{none:?}"
    );
}

/// The first guard of `summary off` (§9): the worker reads the switch
/// again just before each call. Every other test changes the switch while a
/// call waits or before the worker begins, where `prepare`, the watcher or
/// `apply` refuses it, so none would notice the loss of this guard. Here
/// summaries are turned off after the window was prepared and before the
/// worker asks whether a call can be made: at the worker's last reading of
/// the clock before that question, which a first worker on the same chats
/// shows.
#[test]
fn summaries_turned_off_after_a_window_was_prepared_send_no_call() {
    let plain = Setup::new(1);
    let fake = Fake::new();
    let noting = Noting::new(&fake, &plain, None);
    let report = run_with(&plain.ctx, &noting).unwrap();
    assert_eq!((report.calls, report.written), (1, 1), "{report:?}");
    let asked = noting.asked.borrow().clone();
    let before_ready = asked.split('r').next().unwrap();
    assert!(
        !before_ready.is_empty() && before_ready.chars().all(|asked| asked == 'n'),
        "{asked}"
    );
    let last_reading = before_ready.len() - 1;

    let setup = Setup::new(1);
    let fake = Fake::new();
    let noting = Noting::new(&fake, &setup, Some(last_reading));

    let report = run_with(&setup.ctx, &noting).unwrap();

    assert_eq!(
        (report.calls, report.calls_today, report.code),
        (0, 0, Some("summaries_changed")),
        "{report:?}"
    );
    // Nothing was sent, and the worker did not even ask whether it could:
    // after that reading it read the clock once more, for the end it keeps.
    assert!(fake.sent.borrow().is_empty());
    assert_eq!(*noting.asked.borrow(), "n".repeat(last_reading + 2));
    assert_eq!((setup.summarised(1), setup.backing_off()), (0, 0));
}

/// A worker whose clock jumps past the deadline right after it began.
fn run_late(setup: &Setup, fake: &Fake<'_>) -> Report {
    struct Late<'a>(&'a Fake<'a>, Cell<bool>);
    impl Host for Late<'_> {
        fn now(&self) -> OffsetDateTime {
            // The first reading is when the worker began.
            if self.1.replace(true) {
                self.0.now() + Duration::minutes(30)
            } else {
                self.0.now()
            }
        }

        fn daily_limit(&self, ctx: &Context) -> Result<u32, CommandError> {
            self.0.daily_limit(ctx)
        }

        fn ready(&self, ctx: &Context) -> Result<(), Failed> {
            self.0.ready(ctx)
        }

        fn mask_sign_in(&self, ctx: &Context) {
            self.0.mask_sign_in(ctx);
        }

        fn call(&self, ctx: &Context, ask: &Ask<'_>) -> Result<Value, Failed> {
            self.0.call(ctx, ask)
        }
    }
    run_with(&setup.ctx, &Late(fake, Cell::new(false))).unwrap()
}

#[test]
fn the_daily_limit_holds_until_midnight_utc() {
    let setup = Setup::new(3);
    let fake = Fake {
        limit: 2,
        ..Fake::new()
    };

    let report = fake.run(&setup);

    // The third window met the limit before a call, so it is not counted
    // as a window.
    assert_eq!(
        (
            report.windows,
            report.calls,
            report.calls_today,
            report.written,
            report.code
        ),
        (2, 2, 2, 2, Some("daily_limit")),
        "{report:?}"
    );
    assert!(report.waiting > 0, "{report:?}");
    let same_day = fake.run(&setup);
    assert_eq!(
        (same_day.windows, same_day.calls, same_day.code),
        (0, 0, Some("daily_limit")),
        "{same_day:?}"
    );
    // A limit lowered below the day's count: the count is still what was
    // made, not the limit.
    let lowered = Fake {
        limit: 1,
        ..Fake::new()
    }
    .run(&setup);
    assert_eq!(
        (lowered.calls, lowered.calls_today, lowered.code),
        (0, 2, Some("daily_limit")),
        "{lowered:?}"
    );
    assert_eq!(
        lowered.detail.as_deref(),
        Some("2 calls were made today; work goes on after midnight UTC"),
    );
    assert_eq!(setup.summarised(3), 2);

    fake.now.set(datetime!(2026-12-24 00:00 UTC));
    let next_day = fake.run(&setup);
    assert_eq!(
        (
            next_day.calls,
            next_day.calls_today,
            next_day.written,
            next_day.code
        ),
        (1, 1, 1, None),
        "{next_day:?}"
    );

    // Unread chats made to wait before an early stop in the same selection
    // still count in `waiting`.
    let mixed = Setup::new(0);
    mixed.unread(0);
    mixed.unread(1);
    mixed.record(2);
    let stopped = Fake {
        limit: 0,
        ..Fake::new()
    }
    .run(&mixed);
    assert_eq!(
        (stopped.calls, stopped.code, stopped.waiting),
        (0, Some("daily_limit"), 3),
        "{stopped:?}"
    );
    assert_eq!(mixed.backing_off(), 2);
}

/// An answer of Scribe's own run is refused when the switch changed while
/// it was out, even when it is on again: nothing is stored for it, and the
/// chat does not back off.
#[test]
fn a_late_answer_of_scribes_own_run_is_refused_after_off_and_on() {
    let setup = Setup::new(2);
    let turn = || {
        setup.summaries(false);
        setup.summaries(true);
    };
    let fake = Fake {
        during: Some(&turn),
        ..Fake::new()
    };

    let report = fake.run(&setup);

    assert_eq!(
        (report.calls, report.written, report.failed, report.code),
        (1, 0, 0, Some("summaries_changed")),
        "{report:?}"
    );
    assert_eq!((setup.summarised(2), setup.backing_off()), (0, 0));
    // The switch is on, so the next worker summarises both.
    let next = Fake::new().run(&setup);
    assert_eq!((next.written, next.code), (2, None), "{next:?}");
}

/// The profile's answer is refused when the turn was taken away while it
/// was out, as a window's is: nothing is stored for it, not even a
/// failure, and the profile is not written. The turn goes with the user's
/// answer to who writes it, with the switch off and on again, and with a
/// chat of another provider on record since the request was read: the
/// rule is read again in the write that stores the answer. A call that
/// brought no profile is kept as the run's failure in a write that reads
/// the switch and the choice again, so with either of them changed no
/// failure is stored; whose words the store holds is not read for it,
/// since a failure holds nobody's. A control first: with nothing changed
/// the same worker writes the profile, or keeps the failure.
#[test]
fn a_late_profile_answer_is_refused_once_its_turn_was_taken() {
    let cases = ["nothing", "the user's answer", "off and on", "a Codex chat"];
    let ends = [
        ("a profile", None),
        ("a call the provider ended", Some("model_failed")),
        ("an answer that is no profile", Some("model_malformed")),
    ];
    for (case, (end, failure)) in cases
        .into_iter()
        .flat_map(|case| ends.map(|end| (case, end)))
    {
        let setup = Setup::unasked(2);
        let change = || match case {
            "nothing" => {}
            "the user's answer" => {
                setup.profile_writer(work::ProfileWriter::Provider(Provider::ClaudeCode));
            }
            "off and on" => {
                setup.summaries(false);
                setup.summaries(true);
            }
            // What Orbit's plugin does when it records a Codex chat, on
            // the one column the rule reads.
            _ => setup.sql(&format!(
                "UPDATE sessions SET provider = 'codex' WHERE provider_session = '{}'",
                Setup::id(1)
            )),
        };
        let fake = Fake {
            during_profile: Some(&change),
            ..Fake::new()
        };
        *fake.profile_end.borrow_mut() = match end {
            "a profile" => None,
            "a call the provider ended" => ended().map(Err),
            _ => Some(Ok(json!({"profile": 7, "milestones": []}))),
        };

        let report = fake.run(&setup);

        let row = format!("{case}, {end}: {report:?}");
        assert_eq!((report.written, report.calls), (2, 3), "{row}");
        let taken = match case {
            "nothing" => false,
            "a Codex chat" => failure.is_none(),
            _ => true,
        };
        let (ended, kept) = if taken {
            ((None, Some("summaries_changed")), (false, None))
        } else if failure.is_some() {
            ((Some("failed"), None), (false, failure.map(String::from)))
        } else {
            ((Some("written"), None), (true, None))
        };
        assert_eq!((report.profile, report.code), ended, "{row}");
        assert_eq!(setup.profile(), kept, "{row}");
    }
}

/// A profile run that finds nothing new to send keeps that it finished,
/// so the week counts from it, in a write that reads the switch and the
/// choice again: with either of them changed after the request was read,
/// nothing is kept and the worker ends. A first worker writes the profile,
/// which is then dated eight days back, and a second shows the readings.
/// `prepare` goes by the machine's clock, so the second worker's clock
/// shows that time too.
#[test]
fn a_profile_run_with_nothing_new_keeps_nothing_once_its_turn_was_taken() {
    let ran = |setup: &Setup| -> Option<String> {
        let db = setup.ctx.store().root().join("scribe.db");
        let conn = rusqlite::Connection::open(db).unwrap();
        conn.query_row("SELECT ran FROM summary_profile", [], |row| row.get(0))
            .unwrap()
    };
    let run = |case: &str, at: Option<usize>| {
        let setup = Setup::unasked(1);
        let first = Fake::new().run(&setup);
        assert_eq!(first.profile, Some("written"), "{first:?}");
        let ago = "strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-8 days')";
        setup.sql(&format!(
            "UPDATE summary_profile SET ran = {ago};
             UPDATE profile_revisions SET created = {ago};"
        ));
        let before = ran(&setup);
        let fake = Fake::new();
        fake.now.set(OffsetDateTime::now_utc());
        let host = Changing {
            fake: &fake,
            asked: RefCell::default(),
            at,
            change: &|| match case {
                "nobody" => setup.profile_writer(work::ProfileWriter::Nobody),
                _ => {
                    setup.summaries(false);
                    setup.summaries(true);
                }
            },
        };
        let report = run_with(&setup.ctx, &host).unwrap();
        (report, host.asked.into_inner(), ran(&setup) != before)
    };
    let (report, asked, moved) = run("nothing", None);
    assert_eq!(
        (report.profile, report.calls),
        (Some("nothing_new"), 0),
        "{asked}: {report:?}"
    );
    assert!(moved, "{report:?}");
    // The worker's last reading is for the end it keeps of itself; the one
    // before it is the profile run's, after `prepare` and before its write.
    let readings = asked.matches('n').count();
    assert!(readings > 1 && !asked.contains(['c', 'p']), "{asked}");

    for case in ["nobody", "off and on"] {
        let (report, _, moved) = run(case, Some(readings - 2));

        assert_eq!(report.profile, None, "{case}: {report:?}");
        assert_eq!(report.code, Some("summaries_changed"), "{case}: {report:?}");
        assert!(!moved, "{case}: {report:?}");
    }
}

/// The user's choice is read again before each call of the profile run,
/// the correction's too, last in the write that counts the call: `none`
/// given at any reading of the clock between the last window's call and
/// that call sends no profile request after it. A first worker on the
/// same chats shows the readings.
#[test]
fn nobody_chosen_before_a_profile_call_sends_no_request() {
    let run = |nobody_at: Option<usize>, refused: u32| {
        let setup = Setup::unasked(1);
        let fake = Fake::new();
        fake.refused_profiles.set(refused);
        let host = Changing {
            fake: &fake,
            asked: RefCell::default(),
            at: nobody_at,
            change: &|| setup.profile_writer(work::ProfileWriter::Nobody),
        };
        let report = run_with(&setup.ctx, &host).unwrap();
        (report, host.asked.into_inner(), setup.profile())
    };
    // The answer `apply` takes is the run's first, or its second.
    for refused in [0, 1] {
        let (report, asked, profile) = run(None, refused);
        assert_eq!(report.profile, Some("written"), "{refused}: {report:?}");
        assert_eq!(asked.matches('p').count(), 1 + refused as usize, "{asked}");
        assert_eq!(profile, (true, None));
        // The readings of the clock before the run's last call, from the
        // first after the last window's call: the ones before it belong
        // to the windows.
        let before_call = asked.rsplit_once('p').unwrap().0;
        let readings = before_call.matches('n').count();
        let windows = before_call.rsplit_once('c').unwrap().0;
        let first = windows.matches('n').count();
        assert!(first < readings, "{asked}");

        for reading in first..readings {
            let (report, asked, profile) = run(Some(reading), refused);

            let chosen = asked.match_indices('n').nth(reading).unwrap().0;
            assert!(
                !asked[chosen..].contains('p'),
                "{refused}, {reading}: {asked}"
            );
            assert_eq!(report.profile, None, "{refused}, {reading}: {report:?}");
            assert_eq!(profile, (false, None), "{refused}, {reading}");
        }
    }
}

/// A provider that ended a call without an answer.
fn ended() -> Option<Failed> {
    Some(Failed::Refused {
        how: String::from("the provider ended with status 1"),
        said: String::new(),
    })
}

/// A call that ran into its time limit, which no test of the binary can
/// wait for, backs its chat off under `model_timeout`, and the worker goes
/// on to the next chat (§3). It is the chat's own: it neither counts as a
/// call the provider ended without an answer nor starts that count again,
/// so with one between two such calls the worker still ends at the second.
#[test]
fn a_call_that_timed_out_is_its_chats_own_and_the_worker_goes_on() {
    let timed_out = || Some(Failed::TimedOut(work::DEADLINE));
    let kept = |setup: &Setup| -> Vec<(usize, String)> {
        let failures = setup.ctx.store().read().sessions().pass_failures().unwrap();
        (0..4)
            .filter_map(|chat| Some((chat, failures.get(&Setup::id(chat))?.code.clone())))
            .collect()
    };
    let setup = Setup::new(2);
    let fake = Fake::new();
    fake.ends.borrow_mut().push_back(timed_out());

    let report = fake.run(&setup);

    assert_eq!(
        (report.calls, report.failed, report.written, report.code),
        (2, 1, 1, None),
        "{report:?}"
    );
    assert_eq!(kept(&setup), [(0, String::from("model_timeout"))]);
    assert_eq!((setup.backing_off(), setup.summarised(2)), (1, 1));

    let setup = Setup::new(4);
    let fake = Fake::new();
    fake.ends
        .borrow_mut()
        .extend([ended(), timed_out(), ended()]);

    let report = fake.run(&setup);

    assert_eq!(
        (report.calls, report.failed, report.written, report.code),
        (3, 2, 0, Some("provider_failing")),
        "{report:?}"
    );
    assert_eq!(
        kept(&setup),
        [
            (0, String::from("model_failed")),
            (1, String::from("model_timeout"))
        ]
    );
    assert_eq!(setup.backing_off(), 2);

    // A call stopped with its worker is nobody's failure: the worker ends
    // under that code, and no chat backs off.
    let setup = Setup::new(2);
    let fake = Fake::new();
    fake.ends.borrow_mut().push_back(Some(Failed::Stopped));

    let report = fake.run(&setup);

    assert_eq!(
        (report.calls, report.failed, report.written, report.code),
        (1, 0, 0, Some("call_stopped")),
        "{report:?}"
    );
    assert_eq!((kept(&setup), setup.backing_off()), (Vec::new(), 0));
}

/// A refusal pauses the sign-in file the call was made with. A file that
/// replaced it while the call was out is another sign-in: it is not paused,
/// and the next worker calls with it.
#[test]
fn a_sign_in_replaced_during_a_call_is_not_the_one_paused() {
    use std::os::unix::fs::PermissionsExt;
    let setup = Setup::new(2);
    let path = setup.ctx.store().claude_sign_in_path();
    private_dir_all(path.parent().unwrap());
    let save = |token: &str| {
        let _ = std::fs::remove_file(&path);
        std::fs::write(&path, format!("{token}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    };
    save("sk-ant-oat01-invented-for-tests-0123456789abcdefghij");
    let replace = || save("sk-ant-oat01-a-second-invented-one-zyxwvutsrqponmlk");
    let refusing = Fake {
        during: Some(&replace),
        refuses: true,
        ..Fake::new()
    };

    let refused = refusing.run(&setup);

    assert_eq!(
        (refused.calls, refused.code),
        (1, Some("signin_expired")),
        "{refused:?}"
    );
    let next = Fake::new().run(&setup);
    assert_eq!(
        (next.calls, next.written, next.code),
        (2, 2, None),
        "{next:?}"
    );

    // The same refusal with the file left alone does pause it.
    setup.record(2);
    let left_alone = Fake {
        refuses: true,
        ..Fake::new()
    };
    assert_eq!(left_alone.run(&setup).calls, 1);
    let paused = Fake::new().run(&setup);
    assert_eq!(
        (paused.calls, paused.code),
        (0, Some("signin_expired")),
        "{paused:?}"
    );
}

/// Write `token` as Scribe's sign-in, and give the path.
fn save_sign_in(setup: &Setup, token: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = setup.ctx.store().claude_sign_in_path();
    private_dir_all(path.parent().unwrap());
    std::fs::write(&path, format!("{token}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    path
}

/// A pause stops calls, not the work that needs none: a chat ahead of the
/// next call is still dealt with. `scribe status` tells the pause ahead of
/// any other problem.
#[test]
fn a_paused_worker_still_does_the_steps_that_need_no_call() {
    use std::os::unix::fs::PermissionsExt;
    let setup = Setup::new(1);
    save_sign_in(&setup, "sk-ant-oat01-invented-for-tests-0123456789");
    let refusing = Fake {
        refuses: true,
        ..Fake::new()
    };
    assert_eq!(refusing.run(&setup).code, Some("signin_expired"));
    assert_eq!(setup.backing_off(), 0);
    // Selected before the chat that is due: nothing of it can be read, so
    // it is made to wait, which takes no call.
    setup.unread(1);
    setup.sql(&format!(
        "UPDATE sessions SET sw_since = '2026-01-01T00:00:00Z' WHERE provider_session = '{}'",
        Setup::id(1)
    ));

    let paused = Fake::new().run(&setup);

    assert_eq!(
        (paused.calls, paused.code),
        (0, Some("signin_expired")),
        "{paused:?}"
    );
    assert_eq!(setup.backing_off(), 1);

    // A config that no worker can read is a problem of its own, and is
    // told only once the sign-in is another one.
    let config = setup.ctx.store().root().join("config.toml");
    std::fs::write(&config, "[summaries\n").unwrap();
    std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o600)).unwrap();
    let problem = || {
        let read = session::exec(&setup.ctx, session::Command::Health).unwrap();
        let session::Outcome::Health(health) = read else {
            panic!("no health");
        };
        format!("{:?}", health.cause())
    };
    assert_eq!(problem(), "Some(SignIn)");
    save_sign_in(&setup, "sk-ant-oat01-a-second-invented-one-zyxwvuts");
    assert!(problem().starts_with("Some(Config("), "{}", problem());
}

/// A worker takes its sign-in once, before anything it reads: its hourly
/// reading of typed messages comes after. From then on it is one sign-in
/// for that worker, whatever becomes of the file: the value that is masked
/// in what the worker sends, and the file that a refusal names.
#[test]
fn a_worker_takes_its_sign_in_once_before_anything_it_reads() {
    use std::os::unix::fs::PermissionsExt;
    let taken = "an-invented-sign-in-of-another-form-0123456789";
    let later = "a-second-invented-sign-in-zyxwvutsrqponmlk-9876";
    let setup = Setup::new(0);
    setup.record_saying(0, &format!("The first was {taken}, the second {later}."));
    let path = setup.ctx.store().claude_sign_in_path();
    private_dir_all(path.parent().unwrap());
    let save = |token: &str| {
        let _ = std::fs::remove_file(&path);
        std::fs::write(&path, format!("{token}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    };
    save(taken);
    let first_file = setup.ctx.store().claude_sign_in_file().unwrap();
    let replace = || save(later);
    let host = Taking {
        fake: Fake {
            refuses: true,
            ..Fake::new()
        },
        looked: Cell::new(None),
        then: &replace,
    };

    let report = run_with(&setup.ctx, &host).unwrap();

    // Asked before the hourly reading, which this worker then made.
    assert_eq!(host.looked.get(), Some(false));
    assert!(report.caught_up.is_some(), "{report:?}");
    assert_eq!(
        (report.calls, report.code),
        (1, Some("signin_expired")),
        "{report:?}"
    );
    // What it sent masks the sign-in it took, and that one alone.
    let sent = host.fake.sent.borrow();
    assert!(!sent[0].contains(taken), "{}", sent[0]);
    assert!(sent[0].contains("[redacted:CLAUDE_CODE_OAUTH_TOKEN]"));
    assert!(sent[0].contains(later), "{}", sent[0]);
    // The refusal names the file it took, not the one that lies there now.
    let refusal = setup
        .ctx
        .store()
        .read()
        .sessions()
        .sign_in_refusal(Provider::ClaudeCode)
        .unwrap()
        .unwrap();
    assert_eq!(refusal.file, first_file);
    assert_ne!(setup.ctx.store().claude_sign_in_file().unwrap(), first_file);
}
