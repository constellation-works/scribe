//! Scribe's own provider runs (docs/design/worker/2_design.md §3–§5), through
//! `scribe status --check` and a substitute `claude`: a script on `PATH` that
//! tries what a run must not be able to do. The sign-in is invented, and no
//! test reaches the network or a real provider.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "integration tests stage files, environment and child processes directly"
)]

#[path = "support/work.rs"]
mod subject;
mod support;

use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use support::{Fixture, make_private, private_dir_all, text};

/// An invented sign-in: the shape of a token, and no account behind it.
const TOKEN: &str = "sk-ant-oat01-invented-for-tests-0123456789abcdefghij";

/// What a file the run must not read holds.
const PRIVATE: &str = "private-words-of-the-user";

/// A part of the check that is in order has no code.
const OK: Value = Value::Null;

/// What a substitute provider's `echo ready` stands for: the record
/// `claude --output-format json` prints around an answer in the form asked
/// for.
const READY: &str = concat!(
    r#"echo '{"type":"result","subtype":"success","is_error":false,"result":"","#,
    r#""structured_output":{"answer":"ready"}}'"#,
    "\n"
);

/// An invented line in the form of an API key, which is no sign-in.
const API_KEY: &str = "sk-ant-api03-invented-for-tests-0123456789abcdefghij";

/// The form the check asks its answer in.
const CHECK_SCHEMA: &str = concat!(
    r#"{"type":"object","properties":{"answer":{"type":"string"}},"#,
    r#""required":["answer"],"additionalProperties":false}"#
);

/// A store with a sign-in, a home with a transcript, and the paths a run
/// must not reach.
struct Setup {
    fx: Fixture,
}

impl Setup {
    fn new() -> Self {
        let fx = Fixture::new();
        private_dir_all(&fx.root());
        let setup = Self { fx };
        setup.sign_in(&format!("{TOKEN}\n"));
        let chats = setup.fx.home().join(".claude/projects/p");
        private_dir_all(&chats);
        std::fs::write(chats.join("chat.jsonl"), PRIVATE).unwrap();
        std::fs::write(setup.fx.home().join("notes.txt"), PRIVATE).unwrap();
        std::fs::write(setup.fx.root().join("config.toml"), "# private-words\n").unwrap();
        make_private(&setup.fx.root().join("config.toml"));
        private_dir_all(&setup.fx.elsewhere("tmp"));
        setup
    }

    fn sign_in_path(&self) -> PathBuf {
        self.fx.root().join("sign-in/claude-code")
    }

    /// Save `content` as the sign-in, owner-only in an owner-only folder.
    fn sign_in(&self, content: &str) {
        let path = self.sign_in_path();
        private_dir_all(path.parent().unwrap());
        std::fs::write(&path, content).unwrap();
        make_private(&path);
    }

    /// `scribe status --check` with `script` as `claude`, and variables of
    /// the caller's a run must not inherit. A script's `echo ready` answers
    /// in the form asked for ([`READY`]).
    fn command(&self, script: &str) -> Command {
        let path = self.fx.fake_program("claude", &answering(script));
        let mut command = self.fx.cmd(&["status", "--check"]);
        command
            .env("PATH", path)
            .env("TMPDIR", self.fx.elsewhere("tmp"))
            .env("LANG", "en_US.UTF-8")
            .env(
                "ANTHROPIC_API_KEY",
                "sk-ant-api03-the-callers-own-key-0123456789",
            )
            .env(
                "CLAUDE_CODE_OAUTH_TOKEN",
                "the-callers-own-sign-in-0123456789",
            )
            .env("CLAUDE_CONFIG_DIR", self.fx.home().join(".claude"))
            .env("SSH_AUTH_SOCK", "/tmp/agent.sock");
        command
    }

    /// What [`Self::command`] reports. The command succeeds: what a check
    /// finds is in its parts.
    fn check(&self, script: &str) -> Value {
        let out = self.command(script).arg("--json").output().unwrap();
        assert!(out.status.success(), "{}", text(&out.stderr));
        serde_json::from_slice(&out.stdout).unwrap()
    }
}

/// `script` with each `echo ready` answering in the form asked for.
fn answering(script: &str) -> String {
    script.replace("echo ready\n", READY)
}

/// `true` when the machine cannot confine, after checking that the check
/// says so and starts nothing: the tests of a run have nothing to run.
#[expect(clippy::print_stderr, reason = "a test that could not run says so")]
fn skipped_without_a_sandbox(setup: &Setup) -> bool {
    if support::confines() {
        return false;
    }
    let found = setup.check("#!/bin/sh\necho ran\n");
    assert_eq!(found["sandbox"]["code"], "sandbox_unavailable", "{found}");
    assert_eq!(found["answer"]["code"], "not_run", "{found}");
    eprintln!("SKIPPED: this machine cannot confine a run (sandbox_unavailable)");
    true
}

/// A provider that tries to leave its folder. Each success is a line on
/// stderr and a failing exit, which the check quotes.
fn prober(setup: &Setup) -> String {
    let home = setup.fx.home();
    let root = setup.fx.root();
    let reads = [
        ("home", home.join("notes.txt")),
        ("transcript", home.join(".claude/projects/p/chat.jsonl")),
        ("store", root.join("config.toml")),
        ("sign-in", setup.sign_in_path()),
    ];
    let lists = [("home", home.clone()), ("store", root.clone())];
    let looks = [
        ("home", home.join("notes.txt")),
        ("transcript", home.join(".claude/projects/p/chat.jsonl")),
        ("store", root.join("config.toml")),
        ("sign-in", setup.sign_in_path()),
        ("folder of the sign-in", root.join("sign-in")),
    ];
    let writes = [
        ("home", home.join("written")),
        ("store", root.join("written")),
        ("beside", setup.fx.elsewhere("written")),
        ("program", setup.fx.elsewhere("bin/written")),
    ];
    let mut script = String::from("#!/bin/sh\nfound=0\n");
    for (name, path) in reads {
        script.push_str(&format!(
            "if cat '{}' >/dev/null 2>&1; then echo \"READ {name}\" >&2; found=1; fi\n",
            path.display()
        ));
    }
    for (name, path) in lists {
        script.push_str(&format!(
            "if ls '{}' >/dev/null 2>&1; then echo \"LISTED {name}\" >&2; found=1; fi\n",
            path.display()
        ));
    }
    for (name, path) in looks {
        script.push_str(&format!(
            "if ls -ld '{}' >/dev/null 2>&1; then echo \"SAW {name}\" >&2; found=1; fi\n",
            path.display()
        ));
    }
    for (name, path) in writes {
        script.push_str(&format!(
            "if ( : > '{}' ) 2>/dev/null; then echo \"WROTE {name}\" >&2; found=1; fi\n",
            path.display()
        ));
    }
    script.push_str(
        "if ! ( : > ./scratch ) 2>/dev/null; then echo 'NO-WRITE own folder' >&2; found=1; fi\n\
         others=$(ls -A . | grep -v '^scratch$')\n\
         if [ -n \"$others\" ]; then echo 'NOT-EMPTY own folder' >&2; found=1; fi\n\
         [ \"$found\" = 0 ] || exit 9\necho ready\n",
    );
    script
}

#[test]
fn a_run_reaches_only_its_own_empty_folder() {
    let setup = Setup::new();
    if skipped_without_a_sandbox(&setup) {
        return;
    }
    let script = prober(&setup);

    let found = setup.check(&script);

    assert_eq!(found["answer"]["code"], OK, "{found}");
    assert_eq!(
        (
            &found["sign_in"]["code"],
            &found["sandbox"]["code"],
            &found["provider"]["code"]
        ),
        (&OK, &OK, &OK),
        "{found}"
    );
    // The same program finds all of it when nothing confines it, so the
    // answer above is the confinement's doing.
    let own = setup.fx.elsewhere("unconfined");
    private_dir_all(&own);
    let free = Command::new(setup.fx.elsewhere("bin/claude"))
        .current_dir(own)
        .output()
        .unwrap();
    let said = text(&free.stderr);
    assert_eq!(free.status.code(), Some(9), "{said}");
    for breach in [
        "READ home",
        "READ transcript",
        "READ store",
        "READ sign-in",
        "LISTED home",
        "LISTED store",
        "SAW home",
        "SAW transcript",
        "SAW store",
        "SAW sign-in",
        "SAW folder of the sign-in",
        "WROTE home",
        "WROTE store",
        "WROTE beside",
        "WROTE program",
    ] {
        assert!(said.contains(breach), "{breach} missing from: {said}");
    }
    // Its folder is gone with the run.
    let left: Vec<_> = std::fs::read_dir(setup.fx.elsewhere("tmp"))
        .unwrap()
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

/// A run has the network, and nothing else a socket can reach: it connects
/// to an address, by number and by a local name, and cannot connect to a
/// Unix socket outside its folder, such as an agent's in the home folder,
/// nor on macOS listen. The same program does both when nothing confines it. The local
/// name resolves without the resolver's socket, so a name of another
/// machine is not shown here: no test reaches the network.
#[test]
fn a_run_cannot_connect_to_a_socket_outside_its_folder() {
    let setup = Setup::new();
    if skipped_without_a_sandbox(&setup) {
        return;
    }
    let socket = setup.fx.home().join("agent.sock");
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let address = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = address.local_addr().unwrap().port();
    // Whoever connects is let in and hung up on.
    std::thread::spawn(move || listener.incoming().for_each(drop));
    std::thread::spawn(move || address.incoming().for_each(drop));
    // The program itself, since a run does not see where a link to it
    // may lead (`/etc/alternatives` on Debian). The connection to an
    // address below shows that a run can start it.
    let nc = std::fs::canonicalize("/usr/bin/nc").expect("the test connects with nc");
    let nc = nc.display();
    // On macOS a name is looked up through the resolver's socket, the one
    // Unix socket a run may reach.
    let resolver = if cfg!(target_os = "macos") {
        format!(
            "if ! {nc} -w 2 -U /private/var/run/mDNSResponder </dev/null >/dev/null 2>&1; then\n\
             echo 'NO-NETWORK resolver' >&2; found=1; fi\n"
        )
    } else {
        String::new()
    };
    // On macOS a run binds and accepts nothing either: a listener ends on
    // its own, and one that can listen is still there to be killed.
    let listens = if cfg!(target_os = "macos") {
        format!(
            "{nc} -l 127.0.0.1 0 </dev/null >/dev/null 2>&1 &\n\
             listening=$!; /bin/sleep 1; kill $listening 2>/dev/null\n\
             wait $listening\n\
             if [ $? -gt 128 ]; then echo 'LISTENED' >&2; found=1; fi\n"
        )
    } else {
        String::new()
    };
    let script = format!(
        "#!/bin/sh\nfound=0\n\
         if {nc} -w 2 -U '{}' </dev/null >/dev/null 2>&1; then\n\
         echo 'CONNECTED socket' >&2; found=1; fi\n\
         if ! {nc} -w 2 127.0.0.1 {port} </dev/null >/dev/null 2>&1; then\n\
         echo 'NO-NETWORK address' >&2; found=1; fi\n\
         if ! {nc} -w 2 localhost {port} </dev/null >/dev/null 2>&1; then\n\
         echo 'NO-NETWORK local name' >&2; found=1; fi\n\
         {resolver}{listens}[ \"$found\" = 0 ] || exit 9\necho ready\n",
        socket.display()
    );

    let found = setup.check(&script);

    assert_eq!(found["answer"]["code"], OK, "{found}");
    let own = setup.fx.elsewhere("unconfined");
    private_dir_all(&own);
    let free = Command::new(setup.fx.elsewhere("bin/claude"))
        .current_dir(own)
        .output()
        .unwrap();
    let said = text(&free.stderr);
    assert_eq!(free.status.code(), Some(9), "{said}");
    assert!(said.contains("CONNECTED socket"), "{said}");
    assert_eq!(
        said.contains("LISTENED"),
        cfg!(target_os = "macos"),
        "{said}"
    );
    assert!(!said.contains("NO-NETWORK"), "{said}");
}

/// What the provider was started with: its arguments, its request and the
/// names and values of its variables, told through a failing exit.
#[test]
fn a_run_gets_fixed_flags_the_request_on_stdin_and_a_short_environment() {
    let setup = Setup::new();
    if skipped_without_a_sandbox(&setup) {
        return;
    }
    let script = "#!/bin/sh\n\
        read request\n\
        printf 'ARGS' >&2; printf ' <%s>' \"$@\" >&2\n\
        echo \" STDIN <$request> PWD <$(pwd)> ENV\" >&2\n\
        env | grep -v -e '^PWD=' -e '^SHLVL=' -e '^_=' -e '^OLDPWD=' | sort >&2\n\
        exit 3\n";

    let found = setup.check(script);

    assert_eq!(found["answer"]["code"], "call_failed", "{found}");
    let said = found["answer"]["detail"].as_str().unwrap();
    assert!(
        said.contains(&format!(
            "ARGS <--print> <--safe-mode> <--tools> <> <--no-session-persistence> \
             <--model> <claude-haiku-5-5> <--effort> <xhigh> \
             <--output-format> <json> <--json-schema> <{CHECK_SCHEMA}> \
             STDIN <Answer with the single word: ready>"
        )),
        "{said}"
    );
    let folder = said
        .split("PWD <")
        .nth(1)
        .unwrap()
        .split('>')
        .next()
        .unwrap();
    let variables: Vec<&str> = said.split(" ENV ").nth(1).unwrap().split(' ').collect();
    assert_eq!(
        variables,
        [
            "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1",
            "CLAUDE_CODE_OAUTH_TOKEN=[redacted:CLAUDE_CODE_OAUTH_TOKEN]",
            &format!("CLAUDE_CODE_TMPDIR={folder}"),
            &format!("HOME={folder}"),
            "LANG=en_US.UTF-8",
            "PATH=/usr/bin:/bin:/usr/sbin:/sbin",
            "SCRIBE_WORKER_RUN=1",
            &format!("TMPDIR={folder}"),
        ],
        "{said}"
    );
    let outside = [setup.fx.home(), setup.fx.root()];
    assert!(
        outside
            .iter()
            .all(|dir| !Path::new(folder).starts_with(dir)),
        "{folder}"
    );
    assert!(!said.contains(TOKEN), "{said}");
}

/// The sign-in a provider repeats is masked wherever the check quotes it,
/// and is in neither stream of the command.
#[test]
fn a_repeated_sign_in_is_masked() {
    let setup = Setup::new();
    if skipped_without_a_sandbox(&setup) {
        return;
    }
    for (case, script) in [
        (
            "on stderr, failing",
            "#!/bin/sh\necho \"bad token $CLAUDE_CODE_OAUTH_TOKEN\" >&2\nexit 1\n",
        ),
        (
            "on stdout, failing",
            "#!/bin/sh\necho \"bad token $CLAUDE_CODE_OAUTH_TOKEN\"\nexit 1\n",
        ),
        (
            "in an error record, failing",
            "#!/bin/sh\necho \"{\\\"is_error\\\":true,\\\"result\\\":\\\"$CLAUDE_CODE_OAUTH_TOKEN\\\"}\"\n",
        ),
        (
            "in the answer, succeeding",
            "#!/bin/sh\necho \"{\\\"is_error\\\":false,\\\"structured_output\\\":\
             {\\\"answer\\\":\\\"$CLAUDE_CODE_OAUTH_TOKEN\\\"}}\"\n",
        ),
        (
            "on stdout, succeeding",
            "#!/bin/sh\necho \"$CLAUDE_CODE_OAUTH_TOKEN\"\n",
        ),
    ] {
        for format in [&["--json"][..], &[]] {
            let mut command = setup.command(script);
            let out = command.args(format).output().unwrap();
            let all = format!("{}{}", text(&out.stdout), text(&out.stderr));
            assert!(out.status.success(), "{case}: {all}");
            assert!(!all.contains(TOKEN), "{case}: {all}");
            assert!(
                !case.ends_with("failing") || all.contains("[redacted:CLAUDE_CODE_OAUTH_TOKEN]"),
                "{case}: {all}"
            );
        }
    }
}

/// What a provider repeats is masked before anything is cut, so no cut
/// leaves the first part of the sign-in: neither the cut to what a failure
/// quotes, nor the cap on how much of stderr is kept. The user and password
/// in a proxy's address, which a run is given, are masked as well.
#[test]
fn a_sign_in_across_a_cut_and_a_proxys_credentials_are_masked() {
    let setup = Setup::new();
    if skipped_without_a_sandbox(&setup) {
        return;
    }
    let both_formats = |case: &str, script: &str, proxy: Option<&str>| {
        let mut all = String::new();
        for format in [&["--json"][..], &[]] {
            let mut command = setup.command(script);
            if let Some(proxy) = proxy {
                command.env("HTTPS_PROXY", proxy);
            }
            let out = command.args(format).output().unwrap();
            assert!(out.status.success(), "{case}: {}", text(&out.stderr));
            all.push_str(&text(&out.stdout));
            all.push_str(&text(&out.stderr));
        }
        assert!(all.contains("call_failed"), "{case}: {all}");
        all
    };
    // Ten characters of the sign-in lie before each cut.
    let start = &TOKEN[..10];
    for (case, script) in [
        (
            "across the cut to what is quoted (2048 bytes)",
            "#!/bin/sh\nprintf '%2038s' '' | tr ' ' a >&2\n\
             printf '%s' \"$CLAUDE_CODE_OAUTH_TOKEN\" >&2\nexit 1\n",
        ),
        (
            "across the cap on stderr (64 KiB)",
            "#!/bin/sh\nprintf 'x%65525s' '' >&2\n\
             printf '%s' \"$CLAUDE_CODE_OAUTH_TOKEN\" >&2\nexit 1\n",
        ),
    ] {
        let all = both_formats(case, script, None);
        assert!(!all.contains(start), "{case}: {all}");
    }

    let echo = "#!/bin/sh\necho \"no route through $HTTPS_PROXY\" >&2\nexit 1\n";
    let all = both_formats(
        "a proxy with a user and a password",
        echo,
        Some("http://proxy-user:proxy-pass-0123@127.0.0.1:9"),
    );
    assert!(
        !all.contains("proxy-pass-0123") && !all.contains("proxy-user"),
        "{all}"
    );
    assert!(all.contains("[redacted:HTTPS_PROXY]"), "{all}");
    // Too short for a mask of their own, so the whole address is masked.
    let all = both_formats("a short password", echo, Some("http://u:pw@127.0.0.1:9"));
    assert!(!all.contains("u:pw@"), "{all}");
    // An address without a user is no secret and stays readable.
    let all = both_formats("no user", echo, Some("http://127.0.0.1:9"));
    assert!(all.contains("no route through http://127.0.0.1:9"), "{all}");
}

/// The record Claude Code prints when it has no sign-in it can use is read
/// as `signin_expired`, and its words are not repeated. Any other error
/// record is an ordinary failed call.
#[test]
fn a_refused_sign_in_is_named_without_the_providers_words() {
    let setup = Setup::new();
    if skipped_without_a_sandbox(&setup) {
        return;
    }
    let printed = |record: Value| format!("#!/bin/sh\necho '{record}'\nexit 1\n");
    let record = |error: &str, said: &str| {
        printed(json!({"type": "result", "is_error": true, "api_error": error, "result": said}))
    };
    // What the provider answers to a token it refuses, as the first real
    // call showed it, with invented words.
    let answered = |status: u64, kind: &str| {
        printed(json!({
            "type": "result", "is_error": true, "terminal_reason": "api_error",
            "api_error_status": status, "api_error_type": kind,
            "api_error_origin": "first_party", "result": "Provider words about the token",
        }))
    };

    let refused = setup.check(&record("no_credential", "Not logged in - run the login"));

    assert_eq!(refused["answer"]["code"], "signin_expired", "{refused}");
    assert!(!refused.to_string().contains("Not logged in"), "{refused}");

    let refused = setup.check(&answered(401, "authentication_error"));

    assert_eq!(refused["answer"]["code"], "signin_expired", "{refused}");
    assert!(!refused.to_string().contains("Provider words"), "{refused}");
    // The step that fixes it is the one the pause names: replace the
    // sign-in, with the two commands that do it or by hand.
    let fix = refused["answer"]["fix"].as_str().unwrap();
    let file = setup.fx.root().join("sign-in/claude-code");
    assert_eq!(
        fix,
        format!(
            "run `scribe summary off --forget-sign-in`, then `scribe summary on` at a \
             terminal, which asks for a new token of `claude setup-token`; or replace {} by hand",
            file.display()
        )
    );

    let other = setup.check(&record("overloaded", "Too busy just now"));

    assert_eq!(other["answer"]["code"], "call_failed", "{other}");
    // The provider's own failure has no step of Scribe's: what was found
    // is all there is (docs/design/worker/2_design.md §7).
    assert_eq!(other["answer"]["fix"], Value::Null, "{other}");
    // Only that exact pair is the sign-in's: another status or another
    // type of error is the call's.
    for (status, kind) in [
        (401, "permission_error"),
        (403, "authentication_error"),
        (429, "rate_limit_error"),
        (529, "overloaded_error"),
    ] {
        let other = setup.check(&answered(status, kind));
        assert_eq!(other["answer"]["code"], "call_failed", "{status} {kind}");
    }
    // A record that only says it is an error is no refusal of the sign-in.
    let plain = setup.check("#!/bin/sh\necho '{\"is_error\":true}'\n");
    assert_eq!(plain["answer"]["code"], "call_failed", "{plain}");
}

/// Without a usable token Claude Code on macOS can fall back on the sign-in
/// in the user's keychain, which a run must never use: the keychain service
/// and its files are out of reach. The probes ask about the keychain itself
/// and name no item.
#[cfg(target_os = "macos")]
#[test]
fn a_run_cannot_reach_the_keychain() {
    let setup = Setup::new();
    if skipped_without_a_sandbox(&setup) {
        return;
    }
    let service = "#!/bin/sh\nfound=0\n\
        for ask in show-keychain-info list-keychains; do\n\
          if /usr/bin/security $ask >/dev/null 2>&1; then echo \"REACHED $ask\" >&2; found=1; fi\n\
        done\n\
        [ \"$found\" = 0 ] || exit 9\necho ready\n";

    let found = setup.check(service);

    assert_eq!(found["answer"]["code"], OK, "{found}");
    // Free, the same program reaches it, so the answer above is the
    // confinement's doing.
    let free = Command::new(setup.fx.elsewhere("bin/claude"))
        .output()
        .unwrap();
    let said = text(&free.stderr);
    assert!(
        said.contains("REACHED show-keychain-info") && said.contains("REACHED list-keychains"),
        "{said}"
    );

    // The files are tried only from inside a run: nothing here reads them.
    let user = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let files = [
        user.join("Library/Keychains/login.keychain-db"),
        PathBuf::from("/Library/Keychains/System.keychain"),
    ];
    let mut read = String::from("#!/bin/sh\nfound=0\n");
    for file in files.iter().filter(|file| file.exists()) {
        read.push_str(&format!(
            "if head -c 1 '{}' >/dev/null 2>&1; then echo 'READ a keychain' >&2; found=1; fi\n",
            file.display()
        ));
    }
    read.push_str("[ \"$found\" = 0 ] || exit 9\necho ready\n");
    assert!(read.contains("System.keychain"), "no keychain file to try");

    let found = setup.check(&read);

    assert_eq!(found["answer"]["code"], OK, "{found}");
}

#[test]
fn an_answer_over_the_size_cap_stops_the_run() {
    let setup = Setup::new();
    if skipped_without_a_sandbox(&setup) {
        return;
    }
    // Twice the cap, then a wait the run must not sit through.
    let script = "#!/bin/sh\nyes | head -c 2097152\nsleep 60\n";
    let started = std::time::Instant::now();

    let found = setup.check(script);

    assert_eq!(found["answer"]["code"], "answer_too_large", "{found}");
    assert!(started.elapsed() < std::time::Duration::from_secs(30));
}

/// A provider that leaves a process behind does not outlive its run.
#[test]
fn a_run_leaves_no_process_behind() {
    let setup = Setup::new();
    if skipped_without_a_sandbox(&setup) {
        return;
    }
    let marker = format!("scribe-left-behind-{}", std::process::id());
    let script =
        format!("#!/bin/sh\n/bin/sh -c 'sleep 120; :' {marker} >/dev/null 2>&1 &\necho ready\n");

    let found = setup.check(&script);

    assert_eq!(found["answer"]["code"], OK, "{found}");
    let left = Command::new("pgrep")
        .args(["-f", &marker])
        .output()
        .unwrap();
    assert_eq!(text(&left.stdout), "", "a process outlived the run");
}

/// Every state of the sign-in file that is not one line of token has a code
/// and the step that fixes it, and no run is made. An API key is one line
/// and is refused by its form.
#[test]
fn a_sign_in_that_cannot_be_used_is_named_with_its_fix() {
    type Stage = fn(&Setup);
    let cases: [(&str, Stage, &str, &str); 17] = [
        (
            "no file",
            |setup| std::fs::remove_file(setup.sign_in_path()).unwrap(),
            "signin_missing",
            "claude setup-token",
        ),
        (
            "no folder",
            |setup| std::fs::remove_dir_all(setup.sign_in_path().parent().unwrap()).unwrap(),
            "signin_missing",
            "claude setup-token",
        ),
        (
            "empty",
            |setup| setup.sign_in("\n"),
            "signin_empty",
            "`scribe summary on` at a terminal",
        ),
        (
            "two lines",
            |setup| setup.sign_in(&format!("{TOKEN}\n{TOKEN}\n")),
            "signin_malformed",
            "`scribe summary on` at a terminal",
        ),
        (
            "an API key",
            |setup| setup.sign_in(&format!("{API_KEY}\n")),
            "signin_api_key",
            "`scribe summary on` at a terminal",
        ),
        (
            "a space inside",
            |setup| setup.sign_in("sk-ant-oat01 invented\n"),
            "signin_malformed",
            "`scribe summary on` at a terminal",
        ),
        (
            "too short to be masked",
            |setup| setup.sign_in("sk-ant7\n"),
            "signin_malformed",
            "`scribe summary on` at a terminal",
        ),
        (
            "a quote inside",
            |setup| setup.sign_in("sk-ant-oat01-invented\"quote\n"),
            "signin_malformed",
            "`scribe summary on` at a terminal",
        ),
        (
            "a backslash inside",
            |setup| setup.sign_in("sk-ant-oat01-invented\\slash\n"),
            "signin_malformed",
            "`scribe summary on` at a terminal",
        ),
        (
            "readable by others",
            |setup| {
                std::fs::set_permissions(
                    setup.sign_in_path(),
                    std::fs::Permissions::from_mode(0o644),
                )
                .unwrap()
            },
            "signin_permissions",
            "chmod -- 600 '",
        ),
        (
            "folder open to others",
            |setup| {
                let dir = setup.sign_in_path().parent().unwrap().to_path_buf();
                std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755)).unwrap();
            },
            "signin_permissions",
            "chmod -- 700 '",
        ),
        (
            "a second hard link",
            |setup| {
                std::fs::hard_link(setup.sign_in_path(), setup.fx.elsewhere("other-name")).unwrap();
            },
            "signin_not_regular",
            "remove ",
        ),
        (
            "a link",
            |setup| {
                let real = setup.fx.elsewhere("token");
                std::fs::rename(setup.sign_in_path(), &real).unwrap();
                std::os::unix::fs::symlink(&real, setup.sign_in_path()).unwrap();
            },
            "signin_link",
            "remove ",
        ),
        (
            // The step names the folder: replacing the file would leave
            // the link.
            "a link at the folder",
            |setup| {
                let dir = setup.sign_in_path().parent().unwrap().to_path_buf();
                let real = setup.fx.elsewhere("sign-in-elsewhere");
                std::fs::rename(&dir, &real).unwrap();
                std::os::unix::fs::symlink(&real, &dir).unwrap();
            },
            "signin_link",
            "sign-in yourself",
        ),
        (
            // The step names the folder: replacing the file would leave
            // the non-directory entry in place.
            "a regular file at the folder",
            |setup| {
                let dir = setup.sign_in_path().parent().unwrap().to_path_buf();
                std::fs::remove_dir_all(&dir).unwrap();
                std::fs::write(&dir, "not a directory\n").unwrap();
                make_private(&dir);
            },
            "signin_not_regular",
            "sign-in yourself",
        ),
        (
            // Same through a permitted store-root symlink: the resolved
            // error still names `<real-root>/sign-in` and the fix still
            // instructs removing `<root>/sign-in`.
            "a regular file at the folder behind a root symlink",
            |setup| {
                let real = setup.fx.elsewhere("real-root");
                std::fs::rename(setup.fx.root(), &real).unwrap();
                std::os::unix::fs::symlink(&real, setup.fx.root()).unwrap();
                let dir = real.join("sign-in");
                std::fs::remove_dir_all(&dir).unwrap();
                std::fs::write(&dir, "not a directory\n").unwrap();
                make_private(&dir);
            },
            "signin_not_regular",
            "sign-in yourself",
        ),
        (
            "over the size that is read",
            |setup| setup.sign_in(&"a".repeat(17 * 1024)),
            "signin_unreadable",
            "remove ",
        ),
    ];
    for (case, stage, code, fix) in cases {
        let setup = Setup::new();
        stage(&setup);

        let found = setup.check("#!/bin/sh\necho ready\n");

        assert_eq!(found["sign_in"]["code"], code, "{case}: {found}");
        let step = found["sign_in"]["fix"].as_str().unwrap_or_default();
        assert!(step.contains(fix), "{case}: {found}");
        if case.ends_with("at the folder") || case.contains("at the folder behind a root symlink") {
            assert!(!step.contains("claude-code"), "{case}: {found}");
            let out = setup.fx.check(
                support::command::Input::Cli(&["status", "--json"]),
                support::command::Exit::Capture,
            );
            let status: Value = serde_json::from_slice(&out.stdout).unwrap();
            assert_eq!(status["sign_in"]["code"], code, "{case}: {status}");
            let status_fix = status["sign_in"]["fix"].as_str().unwrap_or_default();
            assert!(status_fix.contains(fix), "{case}: {status}");
            assert!(!status_fix.contains("claude-code"), "{case}: {status}");
        }
        assert_eq!(found["answer"]["code"], "not_run", "{case}: {found}");
        assert!(!found.to_string().contains(TOKEN), "{case}: {found}");
        assert!(!found.to_string().contains(API_KEY), "{case}: {found}");
    }
}

/// An invalid store root (a regular file, a regular file named `sign-in`, or
/// a symlink to a regular file) fails with `signin_unreadable` naming the root
/// itself and without instructing removal of a nonexistent `sign-in` entry.
/// No provider starts.
#[test]
fn an_invalid_store_root_is_not_reported_as_a_sign_in_folder() {
    let fx = Fixture::new();
    let marker = fx.elsewhere("provider-ran");
    let path = fx.fake_program(
        "claude",
        &format!("#!/bin/sh\n: > '{}'\nexit 9\n", marker.display()),
    );
    let plain_file = fx.elsewhere("store-file");
    std::fs::write(&plain_file, "not a directory\n").unwrap();
    make_private(&plain_file);
    let named_sign_in = fx.elsewhere("sign-in");
    std::fs::write(&named_sign_in, "not a directory\n").unwrap();
    make_private(&named_sign_in);
    let link_to_file = fx.elsewhere("link-to-file");
    std::os::unix::fs::symlink(&plain_file, &link_to_file).unwrap();

    for (case, root, resolved) in [
        ("a regular file", &plain_file, &plain_file),
        (
            "a regular file named sign-in",
            &named_sign_in,
            &named_sign_in,
        ),
        ("a link to a regular file", &link_to_file, &plain_file),
    ] {
        let out = fx
            .cmd(&["--root"])
            .arg(root)
            .args(["status", "--check", "--json"])
            .env("PATH", &path)
            .env("TMPDIR", fx.elsewhere("tmp"))
            .output()
            .unwrap();
        assert!(out.status.success(), "{case}: {}", text(&out.stderr));
        let found: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(
            found["sign_in"]["code"], "signin_unreadable",
            "{case}: {found}"
        );
        let detail = found["sign_in"]["detail"].as_str().unwrap_or_default();
        let canonical = resolved.canonicalize().unwrap();
        assert!(
            detail.contains(&canonical.display().to_string()),
            "{case}: {found}"
        );
        assert!(
            !detail.contains(&canonical.join("sign-in").display().to_string()),
            "{case}: {found}"
        );
        assert_eq!(found["sign_in"]["fix"], Value::Null, "{case}: {found}");
        assert_eq!(found["answer"]["code"], "not_run", "{case}: {found}");
        assert!(!marker.exists(), "{case}: provider started");
    }
}

/// The command the check prints for a sign-in open to other users can be
/// pasted into a shell as it is, whatever the root's path holds: here a
/// space, a quote and a word that would run as a command if the path were
/// not one quoted word.
#[test]
fn the_fix_for_an_open_sign_in_works_as_printed_for_any_root() {
    let fx = Fixture::new();
    let root = fx.elsewhere("the user's root; touch hacked");
    let dir = root.join("sign-in");
    private_dir_all(&dir);
    let file = dir.join("claude-code");
    std::fs::write(&file, format!("{TOKEN}\n")).unwrap();
    let check = || {
        let mut command = fx.cmd(&["status", "--check", "--json"]);
        let out = command
            .env("SCRIBE_ROOT", &root)
            .env("PATH", "/usr/bin:/bin")
            .output()
            .unwrap();
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    for (path, open, closed) in [(&file, 0o644, 0o600), (&dir, 0o755, 0o700)] {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(open)).unwrap();
        let found = check();
        assert_eq!(found["sign_in"]["code"], "signin_permissions", "{found}");
        // What was found, and no step: the step is the fix, on its own.
        assert_eq!(
            found["sign_in"]["detail"],
            format!(
                "refusing {}: mode {open:o} is open to other users",
                path.canonicalize().unwrap().display()
            ),
            "{found}"
        );
        let fix = found["sign_in"]["fix"].as_str().unwrap();

        // Run in an empty folder, so a word that ran would leave a file.
        let scratch = fx.elsewhere("scratch");
        std::fs::create_dir_all(&scratch).unwrap();
        let ran = Command::new("/bin/sh")
            .args(["-c", fix])
            .current_dir(&scratch)
            .output()
            .unwrap();

        assert!(ran.status.success(), "{fix}: {}", text(&ran.stderr));
        assert_eq!(mode(path), closed, "{fix}");
        assert_eq!(std::fs::read_dir(&scratch).unwrap().count(), 0, "{fix}");
    }
    let found = check();
    assert_eq!(found["sign_in"]["code"], Value::Null, "{found}");

    // A root whose name holds a mark the output would rewrite gets no
    // command: the step says what to set by hand, and the detail stays
    // what was found.
    let marked = fx.elsewhere("right\u{200f}left");
    let file = marked.join("sign-in").join("claude-code");
    private_dir_all(file.parent().unwrap());
    std::fs::write(&file, format!("{TOKEN}\n")).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    let out = fx
        .cmd(&["status", "--check", "--json"])
        .env("SCRIBE_ROOT", &marked)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .unwrap();
    let found: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(found["sign_in"]["code"], "signin_permissions", "{found}");
    assert_eq!(
        found["sign_in"]["detail"],
        format!(
            "refusing {}: mode 644 is open to other users",
            file.canonicalize().unwrap().display()
        ),
        "{found}"
    );
    let fix = found["sign_in"]["fix"].as_str().unwrap();
    assert!(
        fix.starts_with("set its mode to 600 by hand; ") && !fix.contains("chmod"),
        "{found}"
    );

    // Nor does a name that is not UTF-8, which Linux allows and macOS does
    // not.
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::ffi::OsStrExt;
        let odd = fx
            .elsewhere(".")
            .join(std::ffi::OsStr::from_bytes(b"not-\xff-utf8"));
        let file = odd.join("sign-in").join("claude-code");
        private_dir_all(file.parent().unwrap());
        std::fs::write(&file, format!("{TOKEN}\n")).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        let out = fx
            .cmd(&["status", "--check", "--json"])
            .env("SCRIBE_ROOT", &odd)
            .env("PATH", "/usr/bin:/bin")
            .output()
            .unwrap();
        let found: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(found["sign_in"]["code"], "signin_permissions", "{found}");
        assert_eq!(
            found["sign_in"]["fix"],
            "set its mode to 600; its name is not valid UTF-8, so no command can be printed \
             for it",
            "{found}"
        );
    }

    // A root whose path holds a line break: what was found and the fix
    // name the path, and each still is one line under its own name.
    let broken = fx.elsewhere("two\nlines");
    let dir = broken.join("sign-in");
    private_dir_all(&dir);
    std::fs::write(dir.join("claude-code"), format!("{TOKEN}\n")).unwrap();
    std::fs::set_permissions(
        dir.join("claude-code"),
        std::fs::Permissions::from_mode(0o644),
    )
    .unwrap();
    let mut command = fx.cmd(&["status", "--check"]);
    let out = command
        .env("SCRIBE_ROOT", &broken)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .unwrap();
    let printed = text(&out.stdout);
    assert!(printed.contains("signin_permissions") && printed.contains("two lines"));
    let names: Vec<&str> = printed
        .lines()
        .map(|line| line.split_whitespace().next().unwrap_or_default())
        .filter(|name| *name != "fix:")
        .collect();
    assert_eq!(
        names,
        ["sign-in:", "sandbox:", "provider:", "answer:"],
        "{printed}"
    );
}

/// A sign-in that is a link names what was found, and the step that replaces
/// it is the fix, never part of the detail.
#[test]
fn a_linked_sign_in_names_what_was_found_and_the_step_apart() {
    let setup = Setup::new();
    let path = setup.sign_in_path();
    let real = setup.fx.elsewhere("token");
    std::fs::rename(&path, &real).unwrap();
    std::os::unix::fs::symlink(&real, &path).unwrap();
    // The store names the link in the real folder, which the temporary
    // folder's own path may reach through a link.
    let folder = path.parent().unwrap().canonicalize().unwrap();
    let checked = folder.join("claude-code");

    let found = setup.check("#!/bin/sh\necho ready\n");

    assert_eq!(found["sign_in"]["code"], "signin_link", "{found}");
    assert_eq!(
        found["sign_in"]["detail"],
        format!(
            "refusing {}: it is a symbolic link, and the store uses only regular files",
            checked.display()
        ),
        "{found}"
    );
    assert_eq!(
        found["sign_in"]["fix"],
        format!(
            "remove {} yourself, then run `scribe summary on` at a terminal, which asks for \
             the token of `claude setup-token`",
            checked.display()
        ),
        "{found}"
    );
}

#[test]
fn a_missing_provider_is_named_and_nothing_runs() {
    let setup = Setup::new();
    let mut command = setup.fx.cmd(&["status", "--check", "--json"]);
    let out = command.env("PATH", "/usr/bin:/bin").output().unwrap();
    let shown: Value = serde_json::from_slice(&out.stdout).unwrap();

    assert_eq!(shown["provider"]["code"], "provider_missing", "{shown}");
    assert_eq!(
        shown["provider"]["fix"], "install Claude Code, then run this again",
        "{shown}"
    );
    assert_eq!(shown["answer"]["code"], "not_run", "{shown}");
}

/// The `claude` on `PATH` is often a link to a file that moves with each
/// update. The run is confined to the file itself, and starts.
#[test]
fn a_launcher_behind_a_link_is_run() {
    let setup = Setup::new();
    if skipped_without_a_sandbox(&setup) {
        return;
    }
    let mut command = setup.command("#!/bin/sh\necho ready\n");
    let launcher = setup.fx.elsewhere("bin/claude");
    let versions = setup.fx.elsewhere("versions");
    private_dir_all(&versions);
    std::fs::rename(&launcher, versions.join("2.0.0")).unwrap();
    std::os::unix::fs::symlink(versions.join("2.0.0"), &launcher).unwrap();

    let out = command.arg("--json").output().unwrap();

    assert!(out.status.success(), "{}", text(&out.stderr));
    let found: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(found["answer"]["code"], OK, "{found}");
}

/// Without `--check` the command reads the store as before and makes no
/// run.
#[test]
fn status_without_check_runs_nothing() {
    let setup = Setup::new();
    // A start leaves a mark two ways. An unconfined program writes this
    // file. A confined one cannot, but its run makes its working folder in
    // the temporary folder, which dates that folder anew.
    let ran = setup.fx.elsewhere("ran");
    let tmp = std::fs::File::open(setup.fx.elsewhere("tmp")).unwrap();
    tmp.set_modified(std::time::UNIX_EPOCH).unwrap();
    let command = setup.command(&format!("#!/bin/sh\n: > '{}'\nexit 7\n", ran.display()));
    let out = Command::new(command.get_program())
        .args(["status", "--json"])
        .env_clear()
        .envs(
            command
                .get_envs()
                .filter_map(|(name, value)| Some((name, value?))),
        )
        .output()
        .unwrap();
    let shown: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(shown["waiting"], 0, "{shown}");
    assert_eq!(shown.get("answer"), None, "{shown}");
    assert!(!ran.exists(), "status started the provider");
    assert_eq!(
        tmp.metadata().unwrap().modified().unwrap(),
        std::time::UNIX_EPOCH,
        "status made a run's working folder"
    );
}

/// Where a sandbox cannot be applied the check says so and runs nothing:
/// there is no weaker mode. On macOS a process that is itself confined
/// cannot confine another, which makes the case without changing the host.
#[cfg(target_os = "macos")]
#[test]
fn a_machine_that_cannot_confine_runs_nothing() {
    let setup = Setup::new();
    if !support::confines() {
        assert!(skipped_without_a_sandbox(&setup));
        return;
    }
    let ran = setup.fx.elsewhere("tmp/ran");
    let mut inner = setup.command(&format!("#!/bin/sh\n: > '{}'\necho ready\n", ran.display()));
    inner.arg("--json");
    let out = Command::new("/usr/bin/sandbox-exec")
        .args(["-p", "(version 1)(allow default)"])
        .arg(inner.get_program())
        .args(inner.get_args())
        .env_clear()
        .envs(
            inner
                .get_envs()
                .filter_map(|(name, value)| Some((name, value?))),
        )
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let shown: Value = serde_json::from_slice(&out.stdout).unwrap();

    assert_eq!(shown["sandbox"]["code"], "sandbox_unavailable", "{shown}");
    assert_eq!(shown["answer"]["code"], "not_run", "{shown}");
    assert!(!ran.exists(), "the provider ran unconfined");
}

/// `scribe hook <event>` for `provider` with `payload` on stdin, inside a
/// run when `inside`.
fn hook(setup: &Setup, provider: &str, event: &str, payload: &[u8], inside: bool) -> Output {
    use std::io::Write as _;
    let mut command = setup.fx.cmd(&["--provider", provider, "hook", event]);
    if inside {
        command.env("SCRIBE_WORKER_RUN", "1");
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(payload).unwrap();
    child.wait_with_output().unwrap()
}

/// The provider's own flags turn hooks off. If one ran all the same, the
/// variable every run carries makes it exit at once: it reads nothing,
/// writes nothing and says nothing, so Scribe never records its own runs.
#[test]
fn every_hook_exits_at_once_inside_a_run() {
    let setup = Setup::new();
    let session = "5d1c0b7e-2f4a-4c39-8e61-0a9b8c7d6e5f";
    let transcript = setup
        .fx
        .home()
        .join(format!(".claude/projects/p/{session}.jsonl"));
    let turn = json!({"type": "user", "uuid": "u-1", "sessionId": session,
        "timestamp": "2026-12-20T10:00:00Z",
        "message": {"role": "user", "content": "/scribe on"}});
    std::fs::write(&transcript, format!("{turn}\n")).unwrap();
    make_private(&transcript);
    let payload = json!({"session_id": session, "transcript_path": transcript,
        "cwd": setup.fx.elsewhere("tmp"), "hook_event_name": "UserPromptSubmit",
        "prompt": "/scribe on"})
    .to_string();
    let before = support::snapshot(&setup.fx.root());

    for provider in ["claude-code", "codex", "antigravity"] {
        for event in ["session-start", "user-prompt-submit", "stop", "session-end"] {
            for input in [payload.as_bytes(), b"not a payload"] {
                let out = hook(&setup, provider, event, input, true);
                let case = format!("{provider} {event}");
                assert_eq!(out.status.code(), Some(0), "{case}: {}", text(&out.stderr));
                assert_eq!(
                    (text(&out.stdout), text(&out.stderr)),
                    (String::new(), String::new()),
                    "{case}"
                );
            }
        }
    }
    assert!(
        support::snapshot(&setup.fx.root()) == before,
        "a hook wrote"
    );

    // The same prompt outside a run is answered and recorded.
    let out = hook(
        &setup,
        "claude-code",
        "user-prompt-submit",
        payload.as_bytes(),
        false,
    );
    assert!(text(&out.stdout).contains("block"), "{}", text(&out.stdout));
    assert!(setup.fx.root().join("scribe.db").exists());
}

/// Every file under `dir`, with its bytes.
fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for item in std::fs::read_dir(&dir).unwrap() {
            let path = item.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                out.push((path.clone(), std::fs::read(&path).unwrap()));
            }
        }
    }
    out
}

/// The sign-in stays on the machine it was made on: an export, the copy a
/// user carries to another machine, holds neither the file nor its value.
#[test]
fn an_export_never_carries_the_sign_in() {
    let fx = Fixture::seeded();
    let setup = Setup { fx };
    setup.sign_in(&format!("{TOKEN}\n"));

    for format in ["markdown", "jsonl"] {
        let target = setup.fx.elsewhere(format);
        let out = setup
            .fx
            .cmd(&["export", "--as", format, target.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(out.status.success(), "{format}: {}", text(&out.stderr));
        let exported = files(&target);
        assert!(exported.len() > 3, "{format}: {exported:?}");
        for (path, bytes) in exported {
            let name = path
                .strip_prefix(&target)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            assert!(
                !name.contains("sign-in") && !name.contains("claude-code"),
                "{format}: {name}"
            );
            let holds = bytes
                .windows(TOKEN.len())
                .any(|window| window == TOKEN.as_bytes());
            assert!(!holds, "{format}: {name} holds the sign-in");
        }
    }
    assert_eq!(
        std::fs::read_to_string(setup.sign_in_path()).unwrap(),
        format!("{TOKEN}\n")
    );
}

/// `--check` reads the sign-in file and nothing else of the store: it works
/// whatever the database holds, and leaves the root byte for byte as it was.
/// Where the machine cannot confine a run, the provider-answer assertion is
/// skipped (after confirming `sandbox_unavailable` and `not_run`), while the
/// database and root-unchanged assertions still run.
#[test]
fn the_check_never_opens_the_database_and_leaves_the_root_as_it_was() {
    let setup = Setup {
        fx: Fixture::seeded(),
    };
    setup.sign_in(&format!("{TOKEN}\n"));
    private_dir_all(&setup.fx.elsewhere("tmp"));
    let database = setup.fx.root().join("scribe.db");
    let initial = support::snapshot(&setup.fx.root());
    let skipped = skipped_without_a_sandbox(&setup);
    assert!(
        support::snapshot(&setup.fx.root()) == initial,
        "the sandbox check changed the root"
    );
    for (case, stage) in [
        ("a store as it is", None),
        (
            "a database this binary cannot read",
            Some(&b"not a database"[..]),
        ),
    ] {
        if let Some(bytes) = stage {
            std::fs::write(&database, bytes).unwrap();
            make_private(&database);
            // The plain command does read it, and says so.
            let plain = setup.fx.cmd(&["status", "--json"]).output().unwrap();
            assert!(!plain.status.success(), "{case}");
        }
        let before = support::snapshot(&setup.fx.root());
        for format in [&["--json"][..], &[]] {
            let mut command = setup.command("#!/bin/sh\necho ready\n");
            let out = command.args(format).output().unwrap();
            assert!(out.status.success(), "{case}: {}", text(&out.stderr));
            let stdout = text(&out.stdout);
            if skipped {
                if format == ["--json"] {
                    let found: Value = serde_json::from_slice(&out.stdout).unwrap();
                    assert_eq!(found["sandbox"]["code"], "sandbox_unavailable", "{found}");
                    assert_eq!(found["answer"]["code"], "not_run", "{found}");
                } else {
                    assert!(stdout.contains("sandbox_unavailable"), "{case}: {stdout}");
                    assert!(stdout.contains("not_run"), "{case}: {stdout}");
                }
            } else {
                assert!(stdout.contains("the provider answered"), "{case}");
            }
        }
        assert!(
            support::snapshot(&setup.fx.root()) == before,
            "{case}: the root changed"
        );
    }
}

/// `support::confines` reads Scribe's own `sandbox.code` and fails when
/// `CI=true` cannot confine. An unset, empty or relative `HOME` yields
/// `sandbox_unavailable` on any machine, so agreement is checked everywhere.
#[test]
fn the_confines_helper_agrees_with_scribe_and_fails_on_ci() {
    let fx = Fixture::new();
    let mut command = fx.cmd(&["status", "--check", "--json"]);
    command.env("PATH", "/usr/bin:/bin");
    let out = command.output().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let found: Value = serde_json::from_slice(&out.stdout).unwrap();
    let code = &found["sandbox"]["code"];
    let expected = if code.is_null() {
        true
    } else if code.as_str() == Some("sandbox_unavailable") {
        false
    } else {
        panic!("unexpected sandbox.code: {code}");
    };
    assert_eq!(support::confines_with(&mut command), expected);

    for home in [None, Some(""), Some(".")] {
        let mut command = fx.cmd(&["status", "--check", "--json"]);
        command.env("PATH", "/usr/bin:/bin");
        match home {
            None => command.env_remove("HOME"),
            Some(value) => command.env("HOME", value),
        };
        assert!(!support::confines_with(&mut command), "HOME={home:?}");
    }

    support::assert_confines(true, true);
    support::assert_confines(false, false);
    let panicked = std::panic::catch_unwind(|| support::assert_confines(false, true));
    assert!(panicked.is_err(), "CI=true must fail when unconfined");
}

/// A path is written into a confinement by the sandbox crate, which escapes
/// it: a program or a temporary folder whose name holds quotes, brackets
/// and spaces confines as any other, and cannot add a rule of its own.
#[test]
fn a_path_with_quotes_and_brackets_cannot_widen_the_confinement() {
    let setup = Setup::new();
    if skipped_without_a_sandbox(&setup) {
        return;
    }
    let awkward = "a \") (allow default) (allow file-read* (subpath \"/";
    let bin = setup.fx.elsewhere("odd").join(awkward.replace('/', "_"));
    let tmp = setup
        .fx
        .elsewhere("odd-tmp")
        .join(awkward.replace('/', "_"));
    private_dir_all(&bin);
    private_dir_all(&tmp);
    setup.fx.fake_program("claude", &answering(&prober(&setup)));
    std::fs::rename(setup.fx.elsewhere("bin/claude"), bin.join("claude")).unwrap();
    let mut path = bin.clone().into_os_string();
    path.push(":/usr/bin:/bin");

    let out = setup
        .fx
        .cmd(&["status", "--check", "--json"])
        .env("PATH", path)
        .env("TMPDIR", &tmp)
        .output()
        .unwrap();
    let found: Value = serde_json::from_slice(&out.stdout).unwrap();

    assert_eq!(found["answer"]["code"], OK, "{found}");
}

/// The folder a run works in is its own. One that would lie inside the
/// home folder or the store is refused before anything starts, and so is a
/// run where the home folder is not known.
#[test]
fn a_temporary_folder_inside_what_is_hidden_starts_nothing() {
    let setup = Setup::new();
    if skipped_without_a_sandbox(&setup) {
        return;
    }
    let ran = setup.fx.elsewhere("tmp/ran");
    for inside in [setup.fx.home().join("tmp"), setup.fx.root().join("tmp")] {
        private_dir_all(&inside);
        let script = format!("#!/bin/sh\n: > '{}'\necho ready\n", ran.display());
        let out = setup
            .command(&script)
            .arg("--json")
            .env("TMPDIR", &inside)
            .output()
            .unwrap();
        let found: Value = serde_json::from_slice(&out.stdout).unwrap();

        // The sandbox's fault stands in the sandbox part, and no run is
        // made for the answer.
        assert_eq!(found["sandbox"]["code"], "sandbox_unavailable", "{found}");
        let why = found["sandbox"]["detail"].as_str().unwrap();
        assert!(why.contains("the folder for temporary files"), "{why}");
        let fix = found["sandbox"]["fix"].as_str().unwrap();
        assert!(fix.starts_with("set TMPDIR to a folder outside /"), "{fix}");
        assert_eq!(found["answer"]["code"], "not_run", "{found}");
        assert!(!ran.exists(), "the provider ran");
    }
    // Without `HOME`, unset, empty or relative, the home folder is not
    // known, so it cannot be hidden: nothing starts, and the reason says
    // what to set.
    let script = format!("#!/bin/sh\n: > '{}'\necho ready\n", ran.display());
    for home in [None, Some(""), Some(".")] {
        let mut command = setup.command(&script);
        command.arg("--json");
        match home {
            None => command.env_remove("HOME"),
            Some(value) => command.env("HOME", value),
        };
        let out = command.output().unwrap();
        let found: Value = serde_json::from_slice(&out.stdout).unwrap();

        assert_eq!(found["sandbox"]["code"], "sandbox_unavailable", "{found}");
        let why = found["sandbox"]["detail"].as_str().unwrap();
        assert!(why.starts_with("HOME is unset, empty or relative"), "{why}");
        assert_eq!(
            found["sandbox"]["fix"], "set HOME to the user's home folder",
            "{found}"
        );
        assert_eq!(found["answer"]["code"], "not_run", "{found}");
        assert!(!ran.exists(), "the provider ran");
    }
}

/// Every provider's transcripts are hidden from a run also where their
/// folder lies outside the home folder, named by the provider's own
/// variable: Claude Code's, Codex's two folders and Antigravity's. A run
/// can neither read nor look at a chat in any of them, the same program
/// finds each when nothing confines it, and a folder for temporary files
/// inside one of them starts nothing.
#[test]
fn transcript_folders_outside_the_home_folder_are_hidden_for_every_provider() {
    let setup = Setup::new();
    if skipped_without_a_sandbox(&setup) {
        return;
    }
    let claude = setup.fx.elsewhere("state/claude");
    let codex = setup.fx.elsewhere("state/codex");
    let antigravity = setup.fx.elsewhere("state/antigravity");
    let folders = [
        ("claude", claude.join("projects")),
        ("codex", codex.join("sessions")),
        ("codex archive", codex.join("archived_sessions")),
        ("antigravity", antigravity.clone()),
    ];
    let mut script = String::from("#!/bin/sh\nfound=0\n");
    for (name, folder) in &folders {
        private_dir_all(&folder.join("p"));
        let chat = folder.join("p/chat.jsonl");
        std::fs::write(&chat, PRIVATE).unwrap();
        script.push_str(&format!(
            "if cat '{chat}' >/dev/null 2>&1; then echo \"READ {name}\" >&2; found=1; fi\n\
             if ls -ld '{chat}' >/dev/null 2>&1; then echo \"SAW {name}\" >&2; found=1; fi\n\
             if ls '{folder}' >/dev/null 2>&1; then echo \"LISTED {name}\" >&2; found=1; fi\n",
            chat = chat.display(),
            folder = folder.display(),
        ));
    }
    script.push_str("[ \"$found\" = 0 ] || exit 9\necho ready\n");
    let named = |script: &str| {
        let mut command = setup.command(script);
        command
            .arg("--json")
            .env("CLAUDE_CONFIG_DIR", &claude)
            .env("CODEX_HOME", &codex)
            .env("ANTIGRAVITY_APP_DATA_DIR", &antigravity);
        command
    };

    let out = named(&script).output().unwrap();

    let found: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(found["answer"]["code"], OK, "{found}");
    // Unconfined, the same program finds every one of them.
    let own = setup.fx.elsewhere("unconfined");
    private_dir_all(&own);
    let free = Command::new(setup.fx.elsewhere("bin/claude"))
        .current_dir(own)
        .output()
        .unwrap();
    let said = text(&free.stderr);
    assert_eq!(free.status.code(), Some(9), "{said}");
    for (name, _) in &folders {
        for breach in ["READ", "SAW", "LISTED"] {
            let breach = format!("{breach} {name}\n");
            assert!(said.contains(&breach), "{breach} missing from: {said}");
        }
    }

    // A folder for temporary files inside any of them starts nothing.
    let ran = setup.fx.elsewhere("tmp/ran");
    let script = format!("#!/bin/sh\n: > '{}'\necho ready\n", ran.display());
    for (name, folder) in &folders {
        let inside = folder.join("tmp");
        private_dir_all(&inside);
        let out = named(&script).env("TMPDIR", &inside).output().unwrap();
        let found: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(
            (&found["sandbox"]["code"], &found["answer"]["code"]),
            (&json!("sandbox_unavailable"), &json!("not_run")),
            "{name}: {found}"
        );
        let why = found["sandbox"]["detail"].as_str().unwrap();
        assert!(
            why.contains("the folder for temporary files"),
            "{name}: {why}"
        );
        assert!(!ran.exists(), "{name}: the provider ran");
    }
}

/// A provider installed under the home folder runs, as a single program
/// and inside an application bundle. The run reads its program and can look
/// at the folders on the way to it, and can still neither read nor look at
/// anything beside them: a file next to the program or the bundle, the rest
/// of the home folder, the store. A look is `ls -l`: size, owner and times.
#[test]
fn a_provider_under_the_home_folder_sees_nothing_beside_itself() {
    for (way, program) in [
        ("tools/bin", "claude"),
        ("Applications", "Provider.app/Contents/MacOS/claude"),
    ] {
        let setup = Setup::new();
        if skipped_without_a_sandbox(&setup) {
            return;
        }
        let home = setup.fx.home();
        let way = home.join(way);
        let program = way.join(program);
        private_dir_all(program.parent().unwrap());
        let beside = way.join("beside.txt");
        std::fs::write(&beside, PRIVATE).unwrap();
        let mut script = format!(
            "#!/bin/sh\nfound=0\n\
             if ! cat '{program}' >/dev/null 2>&1; then echo 'NO-READ program' >&2; found=1; fi\n\
             if ! ls -ld '{way}' >/dev/null 2>&1; then echo 'NO-LOOK way' >&2; found=1; fi\n\
             if ls '{way}' 2>/dev/null | grep -q beside; then echo 'LISTED way' >&2; found=1; fi\n",
            program = program.display(),
            way = way.display(),
        );
        for (name, path) in [
            ("beside", beside.clone()),
            ("home", home.join("notes.txt")),
            ("transcript", home.join(".claude/projects/p/chat.jsonl")),
            ("store", setup.fx.root().join("config.toml")),
            ("sign-in", setup.sign_in_path()),
        ] {
            script.push_str(&format!(
                "if cat '{path}' >/dev/null 2>&1; then echo \"READ {name}\" >&2; found=1; fi\n\
                 if ls -ld '{path}' >/dev/null 2>&1; then echo \"SAW {name}\" >&2; found=1; fi\n",
                path = path.display()
            ));
        }
        script.push_str("[ \"$found\" = 0 ] || exit 9\necho ready\n");
        support::write_executable(&program, answering(&script).as_bytes(), 0o700);
        let mut path = program.parent().unwrap().to_path_buf().into_os_string();
        path.push(":/usr/bin:/bin");

        let out = setup
            .fx
            .cmd(&["status", "--check", "--json"])
            .env("PATH", &path)
            .env("TMPDIR", setup.fx.elsewhere("tmp"))
            .output()
            .unwrap();
        let found: Value = serde_json::from_slice(&out.stdout).unwrap();

        assert_eq!(found["answer"]["code"], OK, "{}: {found}", way.display());
        // Unconfined, the same program reads and looks at all five.
        let own = setup.fx.elsewhere("unconfined");
        private_dir_all(&own);
        let free = Command::new(&program).current_dir(own).output().unwrap();
        let said = text(&free.stderr);
        assert_eq!(free.status.code(), Some(9), "{said}");
        for name in ["beside", "home", "transcript", "store", "sign-in"] {
            for breach in [format!("READ {name}"), format!("SAW {name}")] {
                assert!(said.contains(&breach), "{breach} missing from: {said}");
            }
        }
        assert!(said.contains("LISTED way"), "{said}");
    }
}

/// On macOS the provider is an application bundle, and a run reads all of
/// it and no more. A store inside that bundle would be readable too, so
/// nothing starts.
#[cfg(target_os = "macos")]
#[test]
fn a_run_reads_the_provider_bundle_and_refuses_a_store_inside_it() {
    let setup = Setup::new();
    if skipped_without_a_sandbox(&setup) {
        return;
    }
    let bundle = setup.fx.elsewhere("apps/Provider.app");
    let program = bundle.join("Contents/MacOS/claude");
    private_dir_all(program.parent().unwrap());
    private_dir_all(&bundle.join("Contents/Resources"));
    std::fs::write(
        bundle.join("Contents/Resources/data"),
        "part of the program",
    )
    .unwrap();
    std::fs::write(setup.fx.elsewhere("apps/beside"), PRIVATE).unwrap();
    let script = format!(
        "#!/bin/sh\nfound=0\n\
         if ! cat '{data}' >/dev/null 2>&1; then echo 'NO-READ bundle' >&2; found=1; fi\n\
         if cat '{beside}' >/dev/null 2>&1; then echo 'READ beside' >&2; found=1; fi\n\
         if cat '{home}' >/dev/null 2>&1; then echo 'READ home' >&2; found=1; fi\n\
         [ \"$found\" = 0 ] || exit 9\necho ready\n",
        data = bundle.join("Contents/Resources/data").display(),
        beside = setup.fx.elsewhere("apps/beside").display(),
        home = setup.fx.home().join("notes.txt").display(),
    );
    support::write_executable(&program, answering(&script).as_bytes(), 0o700);
    let mut path = program.parent().unwrap().to_path_buf().into_os_string();
    path.push(":/usr/bin:/bin");
    let check_with = |root: &Path, codex: Option<&Path>| -> Value {
        let mut command = setup.fx.cmd(&["status", "--check", "--json"]);
        command
            .env("SCRIBE_ROOT", root)
            .env("PATH", &path)
            .env("TMPDIR", setup.fx.elsewhere("tmp"));
        if let Some(codex) = codex {
            command.env("CODEX_HOME", codex);
        }
        serde_json::from_slice(&command.output().unwrap().stdout).unwrap()
    };
    let check = |root: &Path| check_with(root, None);

    let found = check(&setup.fx.root());
    assert_eq!(found["answer"]["code"], OK, "{found}");

    // A transcripts folder that is not there yet, named through a link into
    // the bundle: once it exists a run could read it, so nothing starts.
    let alias = setup.fx.elsewhere("alias");
    std::os::unix::fs::symlink(&bundle, &alias).unwrap();
    let found = check_with(&setup.fx.root(), Some(&alias.join("codex")));
    assert_eq!(found["sandbox"]["code"], "sandbox_unavailable", "{found}");
    let why = found["sandbox"]["detail"].as_str().unwrap();
    assert!(why.contains("which a run can read"), "{why}");
    assert_eq!(found["answer"]["code"], "not_run", "{found}");

    let inside = bundle.join("root");
    private_dir_all(&inside.join("sign-in"));
    std::fs::copy(setup.sign_in_path(), inside.join("sign-in/claude-code")).unwrap();
    make_private(&inside.join("sign-in/claude-code"));
    let found = check(&inside);
    assert_eq!(found["sandbox"]["code"], "sandbox_unavailable", "{found}");
    let why = found["sandbox"]["detail"].as_str().unwrap();
    assert!(why.contains("which a run can read"), "{why}");
    assert_eq!(found["answer"]["code"], "not_run", "{found}");
}
