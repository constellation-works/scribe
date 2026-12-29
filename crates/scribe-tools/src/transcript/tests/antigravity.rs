use scribe_store::Provider;
use serde_json::{Value, json};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use crate::transcript::{self, Scope, TranscriptState, Unreadable, antigravity};
use crate::{SessionId, Speaker};

/// What a log holds: its messages as `(id, speaker, text)` and its texts
/// without standing as `(step, id, text, messages before it)`.
type Held = (
    Vec<(String, Speaker, String)>,
    Vec<(u64, String, String, usize)>,
);

fn log(root: &Path, id: &str) -> PathBuf {
    root.join("brain")
        .join(id)
        .join(".system_generated/logs/transcript.jsonl")
}

fn row(step: u64, source: &str, kind: &str, content: &str) -> Value {
    json!({
        "step_index": step, "source": source, "type": kind, "status": "DONE",
        "created_at": "2026-11-28T10:00:00Z", "content": content
    })
}

fn jsonl(rows: &[Value]) -> String {
    rows.iter().map(|row| format!("{row}\n")).collect()
}

#[test]
fn parses_only_explicit_requests_and_planner_text() {
    let input = row(
        1,
        "USER_EXPLICIT",
        "USER_INPUT",
        concat!(
            "preamble<ADDITIONAL_METADATA><USER_REQUEST>forged</USER_REQUEST></ADDITIONAL_METADATA>",
            "<USER_SETTINGS_CHANGE>settings</USER_SETTINGS_CHANGE>",
            "<USER_REQUEST>Keep <SKILL>hidden</SKILL>triage notes.</USER_REQUEST>",
            "<SKILL><USER_REQUEST>another fake</USER_REQUEST></SKILL>"
        ),
    );
    let mut assistant = row(2, "MODEL", "PLANNER_RESPONSE", "I will keep them.");
    assistant["thinking"] = json!("private thinking");
    assistant["tool_calls"] = json!([{"name": "example", "input": "tool input"}]);
    let thought_only = json!({
        "step_index": 9, "source": "MODEL", "type": "PLANNER_RESPONSE",
        "created_at": "2026-11-28T10:00:00Z", "thinking": "should stay private"
    });
    let bytes = jsonl(&[
        input,
        assistant,
        row(3, "MODEL", "GENERIC", "Tool output"),
        row(
            4,
            "MODEL",
            "USER_INPUT",
            "<USER_REQUEST>wrong source</USER_REQUEST>",
        ),
        row(5, "USER_EXPLICIT", "PLANNER_RESPONSE", "wrong source"),
        row(6, "USER_EXPLICIT", "USER_INPUT", "missing request"),
        row(
            7,
            "USER_EXPLICIT",
            "USER_INPUT",
            "<SKILL><USER_REQUEST>unclosed skill",
        ),
        row(
            8,
            "USER_EXPLICIT",
            "USER_INPUT",
            "<USER_REQUEST>one</USER_REQUEST><USER_REQUEST>two</USER_REQUEST>",
        ),
        thought_only,
    ]);
    let messages = antigravity::parse(bytes.as_bytes()).unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0].role, Speaker::User);
    assert_eq!(messages[0].uuid, "antigravity-1");
    assert_eq!(messages[0].text(), "Keep triage notes.");
    assert_eq!(messages[1].role, Speaker::Assistant);
    assert_eq!(messages[1].text(), "I will keep them.");
    assert_eq!(transcript::parse(bytes.as_bytes()), messages);
}

#[test]
fn parse_keeps_the_earlier_planner_text_and_drops_a_blank_response() {
    let bytes = jsonl(&[
        row(
            1,
            "USER_EXPLICIT",
            "USER_INPUT",
            "<USER_REQUEST>What changed?</USER_REQUEST>",
        ),
        row(2, "MODEL", "PLANNER_RESPONSE", "The earlier response."),
        row(3, "MODEL", "PLANNER_RESPONSE", " \t "),
        row(
            4,
            "USER_EXPLICIT",
            "USER_INPUT",
            "<USER_REQUEST>Anything else?</USER_REQUEST>",
        ),
    ]);

    let messages = transcript::parse(bytes.as_bytes());
    assert_eq!(
        messages
            .iter()
            .map(|message| message.uuid.as_str())
            .collect::<Vec<_>>(),
        ["antigravity-1", "antigravity-2", "antigravity-4"]
    );
    assert_eq!(messages[1].text(), "The earlier response.");
}

#[test]
fn a_later_invalid_row_refuses_the_entire_log() {
    let input = jsonl(&[row(
        1,
        "USER_EXPLICIT",
        "USER_INPUT",
        "<USER_REQUEST>hello</USER_REQUEST>",
    )]);
    for bad_line in ["{", "null", "[]", "{}", ""] {
        let bad = format!("{input}{bad_line}\n");
        assert!(antigravity::parse(bad.as_bytes()).is_err(), "{bad_line:?}");
        assert!(transcript::parse(bad.as_bytes()).is_empty(), "{bad_line:?}");
    }
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "stage and replace transcript fixtures with specific path types and modes"
)]
fn checked_reads_require_the_exact_owned_log_under_an_explicit_root() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("root");
    let outside = temp.path().join("outside");
    let id: SessionId = "conversation-1".parse().unwrap();
    let path = log(&root, id.as_str());
    let outside_path = log(&outside, id.as_str());
    let bytes = jsonl(&[row(
        1,
        "USER_EXPLICIT",
        "USER_INPUT",
        "<USER_REQUEST>hello</USER_REQUEST>",
    )]);
    for path in [&path, &outside_path] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, &bytes).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let scope = Scope::new(vec![&root], Provider::Antigravity);
    assert_eq!(
        transcript::check(&scope, &path, &id),
        Ok(TranscriptState::Present)
    );
    assert_eq!(
        transcript::files_for(&scope).unwrap(),
        vec![(id.clone(), path.clone())]
    );
    let refused = |scope: &Scope<'_>, path: &Path, id: &SessionId| {
        assert!(matches!(
            transcript::read_checked(scope, path, id),
            Err(Unreadable::Refused(_))
        ));
    };
    let wrong_id = "conversation-2".parse().unwrap();
    refused(&scope, &path, &wrong_id);
    refused(&scope, &outside_path, &id);

    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o660)).unwrap();
    refused(&scope, &path, &id);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::fs::write(&path, format!("{bytes}{{")).unwrap();
    refused(&scope, &path, &id);
    assert!(transcript::read_for(&scope, &path).is_err());

    // A log past 64 MiB stays refused, whole and by its tail: only a Codex
    // rollout streams past that bound.
    std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(64 * 1024 * 1024 + 1)
        .unwrap();
    let too_large = |read: Result<_, Unreadable>| {
        matches!(read, Err(Unreadable::Refused(why))
            if why == "Antigravity transcript exceeds 64 MiB")
    };
    assert!(too_large(
        transcript::read_checked(&scope, &path, &id).map(|_| ())
    ));
    assert!(too_large(
        transcript::read_tail(&scope, &path, &id).map(|_| ())
    ));

    std::fs::remove_file(&path).unwrap();
    symlink(&outside_path, &path).unwrap();
    refused(&scope, &path, &id);
    let linked_conversation = root.join("brain/conversation-2");
    symlink(outside.join("brain/conversation-1"), linked_conversation).unwrap();
    let linked_path = log(&root, wrong_id.as_str());
    refused(&scope, &linked_path, &wrong_id);
    let refused_logs = transcript::discovered_for(&scope).unwrap().refused;
    assert!(refused_logs.contains(&(id.clone(), path)));
    // Refused at the first name discovery looks for.
    let first = linked_path.with_file_name("transcript_full.jsonl");
    assert!(refused_logs.contains(&(wrong_id, first)));

    let linked_root = temp.path().join("linked-root");
    symlink(&outside, &linked_root).unwrap();
    let linked_scope = Scope::new(vec![&linked_root], Provider::Antigravity);
    refused(&linked_scope, &log(&linked_root, id.as_str()), &id);
    assert!(transcript::files_for(&linked_scope).is_err());
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "stage transcript fixtures with specific path types and modes"
)]
fn full_logs_are_accepted_and_discovery_keeps_one_path_per_conversation() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("root");
    let bytes = jsonl(&[row(
        1,
        "USER_EXPLICIT",
        "USER_INPUT",
        "<USER_REQUEST>hello</USER_REQUEST>",
    )]);
    let stage = |id: &str, names: &[&str]| {
        let dir = root.join("brain").join(id).join(".system_generated/logs");
        std::fs::create_dir_all(&dir).unwrap();
        for name in names {
            let path = dir.join(name);
            std::fs::write(&path, &bytes).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        dir
    };
    let only_full = stage("full-only", &["transcript_full.jsonl"]);
    let both = stage("both-logs", &["transcript.jsonl", "transcript_full.jsonl"]);
    let plain = stage("plain-only", &["transcript.jsonl"]);
    stage("other-name", &["transcript_other.jsonl"]);

    let scope = Scope::new(vec![&root], Provider::Antigravity);
    let full_id: SessionId = "full-only".parse().unwrap();
    let full_path = only_full.join("transcript_full.jsonl");
    assert_eq!(
        transcript::check(&scope, &full_path, &full_id),
        Ok(TranscriptState::Present)
    );
    assert!(transcript::read_checked(&scope, &full_path, &full_id).is_ok());

    // Both names are accepted for a conversation; another name is refused.
    let both_id: SessionId = "both-logs".parse().unwrap();
    for name in ["transcript.jsonl", "transcript_full.jsonl"] {
        assert!(transcript::read_checked(&scope, &both.join(name), &both_id).is_ok());
    }
    let other_id: SessionId = "other-name".parse().unwrap();
    let other = root.join("brain/other-name/.system_generated/logs/transcript_other.jsonl");
    assert!(matches!(
        transcript::read_checked(&scope, &other, &other_id),
        Err(Unreadable::Refused(_))
    ));

    // Discovery names one canonical path per conversation, preferring
    // `transcript_full.jsonl`, which shortens nothing, and falling back to
    // `transcript.jsonl` where it is absent or past the 64 MiB bound.
    let grow = |dir: &Path, name: &str| {
        let file = std::fs::File::options()
            .write(true)
            .open(dir.join(name))
            .unwrap();
        file.set_len(64 * 1024 * 1024 + 1).unwrap();
    };
    let past = stage("full-past", &["transcript.jsonl", "transcript_full.jsonl"]);
    grow(&past, "transcript_full.jsonl");
    let alone = stage("past-alone", &["transcript_full.jsonl"]);
    grow(&alone, "transcript_full.jsonl");
    let neither = stage("past-both", &["transcript.jsonl", "transcript_full.jsonl"]);
    grow(&neither, "transcript_full.jsonl");
    grow(&neither, "transcript.jsonl");
    let mut found = transcript::files_for(&scope).unwrap();
    found.sort();
    let mut expected = vec![
        (full_id, full_path),
        (both_id, both.join("transcript_full.jsonl")),
        ("full-past".parse().unwrap(), past.join("transcript.jsonl")),
        (
            "past-alone".parse().unwrap(),
            alone.join("transcript_full.jsonl"),
        ),
        (
            "past-both".parse().unwrap(),
            neither.join("transcript_full.jsonl"),
        ),
        (
            "plain-only".parse().unwrap(),
            plain.join("transcript.jsonl"),
        ),
    ];
    expected.sort();
    assert_eq!(found, expected);
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "stage invalid and linked transcript fixtures"
)]
fn discovery_refuses_invalid_preferred_logs_without_falling_back() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("root");
    let outside = temp.path().join("outside");
    let stage = |base: &Path, id: &str| {
        let dir = base.join("brain").join(id).join(".system_generated/logs");
        std::fs::create_dir_all(&dir).unwrap();
        let fallback = dir.join("transcript.jsonl");
        std::fs::write(&fallback, b"{}").unwrap();
        std::fs::set_permissions(&fallback, std::fs::Permissions::from_mode(0o600)).unwrap();
        dir
    };
    let bad_mode = stage(&root, "bad-mode");
    let preferred = bad_mode.join("transcript_full.jsonl");
    std::fs::write(&preferred, b"{}").unwrap();
    std::fs::set_permissions(&preferred, std::fs::Permissions::from_mode(0o660)).unwrap();

    // Past the bound the plain log stands in, and fails its own check.
    let bad_plain = stage(&root, "bad-plain");
    let full = bad_plain.join("transcript_full.jsonl");
    let file = std::fs::File::create(&full).unwrap();
    file.set_len(64 * 1024 * 1024 + 1).unwrap();
    std::fs::set_permissions(&full, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::fs::set_permissions(
        bad_plain.join("transcript.jsonl"),
        std::fs::Permissions::from_mode(0o660),
    )
    .unwrap();

    let linked_file = stage(&root, "linked-file");
    symlink(
        linked_file.join("transcript.jsonl"),
        linked_file.join("transcript_full.jsonl"),
    )
    .unwrap();

    let outside_dir = stage(&outside, "linked-parent");
    symlink(
        outside_dir.parent().unwrap().parent().unwrap(),
        root.join("brain/linked-parent"),
    )
    .unwrap();

    let scope = Scope::new(vec![&root], Provider::Antigravity);
    let found = transcript::discovered_for(&scope).unwrap();
    assert!(found.files.is_empty());
    for (id, name) in [
        ("bad-mode", "transcript_full.jsonl"),
        ("bad-plain", "transcript.jsonl"),
        ("linked-file", "transcript_full.jsonl"),
        ("linked-parent", "transcript_full.jsonl"),
    ] {
        let session: SessionId = id.parse().unwrap();
        let path = log(&root, id).with_file_name(name);
        assert!(found.refused.contains(&(session, path)), "{id}");
    }
}

/// STD-04 R23, a TOCTOU swap: the log grows between its metadata check and
/// its read, which only a seam can time.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "stage transcript fixtures and grow them between check and read"
)]
fn a_log_that_grows_past_the_bound_after_its_check_gets_the_same_choice() {
    #[derive(Clone, Copy)]
    enum Plain {
        Usable,
        Missing,
        TooLarge,
        GroupWritable,
    }
    const FULL: &str = "transcript_full.jsonl";
    const PLAIN: &str = "transcript.jsonl";
    let temp = tempfile::tempdir().unwrap();
    let id: SessionId = "conversation-1".parse().unwrap();
    let grow = |path: &Path| {
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_len(64 * 1024 * 1024 + 1).unwrap();
    };
    let read = |case: &str, named: &str, plain: Plain, grows: bool| {
        let root = temp.path().join(case);
        let plain_path = log(&root, id.as_str());
        let named_path = plain_path.with_file_name(named);
        std::fs::create_dir_all(plain_path.parent().unwrap()).unwrap();
        for (path, text) in [(&plain_path, "plain"), (&named_path, "named")] {
            std::fs::write(path, jsonl(&[typed(1, text)])).unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        match plain {
            Plain::Usable => {}
            Plain::Missing => std::fs::remove_file(&plain_path).unwrap(),
            Plain::TooLarge => grow(&plain_path),
            Plain::GroupWritable => {
                std::fs::set_permissions(&plain_path, std::fs::Permissions::from_mode(0o660))
                    .unwrap();
            }
        }
        if !grows {
            std::fs::write(&named_path, "{").unwrap();
        }
        let result = antigravity::read_hook_after_check(vec![&root], &named_path, &id, || {
            if grows {
                grow(&named_path);
            }
        });
        (result, plain_path)
    };

    let (result, plain_path) = read("usable", FULL, Plain::Usable, true);
    let checked = result.unwrap().unwrap();
    assert_eq!(checked.path, plain_path);
    assert_eq!(checked.log.messages[0].text(), "plain");

    for (case, named, plain, grows, why) in [
        ("missing", FULL, Plain::Missing, true, "exceeds 64 MiB"),
        ("too-large", FULL, Plain::TooLarge, true, "exceeds 64 MiB"),
        ("mode", FULL, Plain::GroupWritable, true, "writable"),
        // Only a full log has a sibling to stand in for it, and only its
        // size selects that one.
        ("plain-named", PLAIN, Plain::Usable, true, "exceeds 64 MiB"),
        ("malformed", FULL, Plain::Usable, false, "line 1"),
    ] {
        match read(case, named, plain, grows).0 {
            Err(Unreadable::Refused(reason)) => {
                assert!(reason.contains(why), "{case}: {reason}");
            }
            Err(Unreadable::Io(error)) => panic!("{case}: {error}"),
            Ok(_) => panic!("{case}: read a log"),
        }
    }
}

fn typed(step: u64, text: &str) -> Value {
    row(
        step,
        "USER_EXPLICIT",
        "USER_INPUT",
        &format!("<USER_REQUEST>{text}</USER_REQUEST>"),
    )
}

fn planner(step: u64, text: &str) -> Value {
    row(step, "MODEL", "PLANNER_RESPONSE", text)
}

/// An agent row without text, which the reader skips.
fn blank(step: u64) -> Value {
    json!({
        "step_index": step, "source": "MODEL", "type": "PLANNER_RESPONSE",
        "created_at": "2026-11-28T10:00:00Z", "thinking": "private"
    })
}

fn held(rows: &[Value]) -> Held {
    let log = antigravity::read(jsonl(rows).as_bytes()).unwrap();
    (
        log.messages
            .iter()
            .map(|message| (message.uuid.clone(), message.role, message.text()))
            .collect(),
        log.unproven
            .iter()
            .map(|kept| (kept.step, kept.id.clone(), kept.text.clone(), kept.before))
            .collect(),
    )
}

#[test]
fn a_typed_input_whose_step_number_stands_on_another_row_is_kept_and_is_no_message() {
    use Speaker::{Assistant, User};
    let message = |id: &str, role, text: &str| (id.to_owned(), role, text.to_owned());
    let kept = |step, id: &str, text: &str, before| (step, id.to_owned(), text.to_owned(), before);
    let cases: [(&str, Vec<Value>, Held); 8] = [
        (
            "the log went back and wrote two steps again",
            vec![
                typed(481, "first"),
                row(482, "SYSTEM", "EPHEMERAL_MESSAGE", "context"),
                typed(481, "second"),
                row(482, "SYSTEM", "EPHEMERAL_MESSAGE", "context"),
            ],
            (
                vec![],
                vec![
                    kept(481, "antigravity-481", "first", 0),
                    kept(481, "antigravity-481-2", "second", 0),
                ],
            ),
        ),
        (
            "the two texts are equal",
            vec![typed(1, "same"), planner(2, "reply"), typed(1, "same")],
            (
                vec![message("antigravity-2", Assistant, "reply")],
                vec![
                    kept(1, "antigravity-1", "same", 0),
                    kept(1, "antigravity-1-2", "same", 1),
                ],
            ),
        ),
        (
            "an agent row without text uses the number again",
            vec![typed(5, "typed"), planner(6, "reply"), blank(5)],
            (
                vec![message("antigravity-6", Assistant, "reply")],
                vec![kept(5, "antigravity-5", "typed", 0)],
            ),
        ),
        (
            "a row of another source and type came first",
            vec![row(7, "MODEL", "GENERIC", "tool output"), typed(7, "typed")],
            (vec![], vec![kept(7, "antigravity-7", "typed", 0)]),
        ),
        (
            "a planner response holds the number",
            vec![planner(7, "said"), typed(7, "typed")],
            (
                vec![message("antigravity-7", Assistant, "said")],
                vec![kept(7, "antigravity-7-2", "typed", 1)],
            ),
        ),
        (
            "the other typed row has no request",
            vec![
                row(3, "USER_EXPLICIT", "USER_INPUT", "no request"),
                typed(3, "typed"),
            ],
            (vec![], vec![kept(3, "antigravity-3", "typed", 0)]),
        ),
        (
            "a planner response comes twice: both are the agent's",
            vec![planner(9, "one"), planner(9, "two")],
            (
                vec![
                    message("antigravity-9", Assistant, "one"),
                    message("antigravity-9-2", Assistant, "two"),
                ],
                vec![],
            ),
        ),
        (
            "every other step counts as before",
            vec![
                typed(1, "one"),
                planner(2, "two"),
                typed(3, "three"),
                typed(3, "again"),
                typed(4, "four"),
            ],
            (
                vec![
                    message("antigravity-1", User, "one"),
                    message("antigravity-2", Assistant, "two"),
                    message("antigravity-4", User, "four"),
                ],
                vec![
                    kept(3, "antigravity-3", "three", 2),
                    kept(3, "antigravity-3-2", "again", 2),
                ],
            ),
        ),
    ];
    for (name, rows, expected) in cases {
        assert_eq!(held(&rows), expected, "{name}");
        let bytes = jsonl(&rows);
        let messages = antigravity::parse(bytes.as_bytes()).unwrap();
        assert_eq!(transcript::parse(bytes.as_bytes()), messages, "{name}");
        assert!(
            messages
                .iter()
                .all(|message| expected.0.iter().any(|(id, ..)| *id == message.uuid)),
            "{name}: a text without standing is among the messages"
        );
    }
}

#[test]
fn the_ids_of_a_step_written_twice_stay_as_the_log_grows() {
    let mut rows = vec![typed(1, "one"), planner(2, "reply"), typed(3, "first")];
    // Alone, the first text counts and has the step's id.
    assert_eq!(
        held(&rows).0.last().unwrap(),
        &(
            "antigravity-3".to_owned(),
            Speaker::User,
            "first".to_owned()
        )
    );
    let ids = |rows: &[Value]| -> Vec<(String, String)> {
        let kept = held(rows).1;
        kept.into_iter()
            .map(|(_, id, text, _)| (id, text))
            .collect()
    };
    let pair = |id: &str, text: &str| (id.to_owned(), text.to_owned());
    rows.push(typed(3, "second"));
    let twice = [
        pair("antigravity-3", "first"),
        pair("antigravity-3-2", "second"),
    ];
    assert_eq!(ids(&rows), twice);
    rows.extend([planner(4, "more"), typed(5, "later"), blank(1)]);
    assert_eq!(ids(&rows)[1..], twice, "the ids moved");
    assert_eq!(ids(&rows)[0], pair("antigravity-1", "one"));
    // The typed inputs in file order, with and without standing.
    let log = antigravity::read(jsonl(&rows).as_bytes()).unwrap();
    assert_eq!(
        log.inputs()
            .iter()
            .map(|input| (
                input.id().to_owned(),
                matches!(input, antigravity::Input::Typed(_))
            ))
            .collect::<Vec<_>>(),
        [
            ("antigravity-1".to_owned(), false),
            ("antigravity-3".to_owned(), false),
            ("antigravity-3-2".to_owned(), false),
            ("antigravity-5".to_owned(), true),
        ]
    );
    // Only the last text of a step closes it.
    assert_eq!(
        log.unproven
            .iter()
            .map(|kept| log.closes_step(kept))
            .collect::<Vec<_>>(),
        [true, false, true]
    );
}

/// A row of the plain log whose long `fields` Antigravity cut.
fn cut(row: Value, fields: &[&str]) -> Value {
    with_fields(row, json!(fields))
}

fn with_fields(mut row: Value, fields: Value) -> Value {
    row["truncated_fields"] = fields;
    row
}

#[test]
fn a_typed_input_the_log_holds_shortened_is_kept_and_is_no_message() {
    let rows = [
        typed(1, "whole"),
        cut(typed(2, "start and end"), &["content"]),
        // The agent's own text, and a field that is not the text, change
        // nothing.
        cut(planner(3, "reply"), &["thinking", "content"]),
        cut(typed(4, "also whole"), &["tool_calls"]),
        // A step written twice can hold a cut text too.
        cut(typed(5, "one"), &["content"]),
        typed(5, "two"),
        // No field was cut, and a shape that is not known.
        with_fields(typed(6, "whole again"), Value::Null),
        with_fields(typed(7, "unknown"), json!("content")),
    ];
    // A list is read as whole only when every item names another field.
    for (fields, whole) in [
        (json!([]), true),
        (json!(["thinking", "tool_calls"]), true),
        (json!(["thinking", "content"]), false),
        (json!(["CONTENT"]), false),
        (json!(["content.text"]), false),
        (json!(["$.content[0]"]), false),
        (json!([{"field": "content"}]), false),
        (json!([["content"]]), false),
        (json!(["thinking", 1]), false),
        (json!([true]), false),
        (json!([null]), false),
        (json!({"thinking": true}), false),
        (json!(true), false),
    ] {
        let row = [with_fields(typed(1, "text"), fields.clone())];
        let log = antigravity::read(jsonl(&row).as_bytes()).unwrap();
        assert_eq!(log.messages.len(), usize::from(whole), "{fields}");
        assert_eq!(log.unproven.len(), usize::from(!whole), "{fields}");
    }
    let log = antigravity::read(jsonl(&rows).as_bytes()).unwrap();
    let ids: Vec<&str> = log.messages.iter().map(|one| one.uuid.as_str()).collect();
    let expected = [1, 3, 4, 6].map(|step| format!("antigravity-{step}"));
    assert_eq!(ids, expected);
    let kept: Vec<_> = log
        .unproven
        .iter()
        .map(|kept| (kept.repeated, kept.shortened, kept.id.as_str(), kept.before))
        .collect();
    assert_eq!(
        kept,
        [
            (false, true, "antigravity-2", 1),
            (true, true, "antigravity-5", 3),
            (true, false, "antigravity-5-2", 3),
            (false, true, "antigravity-7", 4),
        ]
    );
}
