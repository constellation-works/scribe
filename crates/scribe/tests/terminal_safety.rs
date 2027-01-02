//! Stored text reaches a pipe as text, never as terminal control
//! (STD-01 R9): an entry or tag description holding ESC, BEL or CR prints
//! them as visible escapes (`\u{1b}`) in human output, while `--json` keeps
//! the stored text verbatim behind its own escaping. A usage error's
//! unknown argument is escaped the same way in text mode. Through the
//! built binary against a temp `HOME` and data root.
#![cfg(unix)]
#![allow(clippy::expect_used, clippy::unwrap_used)]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "integration tests stage files, databases, environment and child processes directly"
)]

#[path = "support/terminal_safety.rs"]
mod subject;
mod support;

use serde_json::Value;

use crate::support::command::Input::Cli;
use crate::support::command::{Json, Text};
use subject::*;
use support::Fixture;
use support::command::Exit::{Code, Success};

const CONTENT: &str = "Keep \x1b[31mred\x1b[0m stable\r over\x07 time.";

const DESCRIPTION: &str = "Agent \x1b]0;pwned\x07 notes";

#[test]
fn stored_escapes_print_as_visible_escapes_and_json_keeps_them() {
    let fx = Fixture::new();
    let added: Value = fx.check(
        &[
            "add",
            "--tag",
            "preferences",
            "--author",
            "opus",
            "--json",
            CONTENT,
        ],
        Json,
    );
    let id = added["id"].as_str().unwrap().to_owned();
    fx.check(
        Cli(&[
            "entry",
            "tag",
            "add",
            "notes",
            "--author",
            "opus",
            "--description",
            DESCRIPTION,
        ]),
        Success,
    );

    for args in [
        vec!["entry", "list"],
        vec!["entry", "show", id.as_str()],
        vec!["entry", "tag", "list"],
        vec!["entry", "tag", "show", "notes"],
    ] {
        let out = fx.check(Cli(&args), Success);
        no_control(&format!("{args:?}"), &out.stdout);
        no_control(&format!("{args:?} stderr"), &out.stderr);
    }
    let shown = fx.check(&["show", id.as_str()], Text);
    assert!(shown.contains("Keep \\u{1b}[31mred"), "{shown}");

    let json: Value = fx.check(&["show", id.as_str(), "--json"], Json);
    assert_eq!(json["content"], CONTENT);
}

#[test]
fn a_usage_error_escapes_a_control_character_in_an_unknown_argument() {
    let fx = Fixture::new();
    let out = fx.check(Cli(&["entry", "list", "--bogus\u{1b}[31mred"]), Code(2));
    assert!(out.stdout.is_empty(), "usage error wrote to stdout");
    no_control("usage error stderr", &out.stderr);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("\\u{1b}[31mred"),
        "ESC not escaped on stderr: {stderr}"
    );

    // A rejected `--session` value is escaped on human stderr, and JSON error
    // output stays parseable.
    let bad = "bad\u{1b}[31mred";
    let text = fx.check(
        Cli(&["message", "show", "turn-1", "--session", bad]),
        Code(2),
    );
    assert!(text.stdout.is_empty(), "usage error wrote to stdout");
    no_control("message show --session stderr", &text.stderr);
    let stderr = String::from_utf8_lossy(&text.stderr);
    assert!(
        stderr.contains("\\u{1b}[31mred"),
        "ESC not escaped on message show --session stderr: {stderr}"
    );

    let args = ["message", "show", "turn-1", "--session", bad, "--json"];
    let json = fx.check(Cli(&args), Code(2));
    assert!(json.stdout.is_empty(), "usage error wrote to stdout");
    no_control("message show --session json stderr", &json.stderr);
    let parsed: Value = serde_json::from_slice(&json.stderr).expect("parseable JSON error");
    assert_eq!(parsed["code"], "usage_error");
}
