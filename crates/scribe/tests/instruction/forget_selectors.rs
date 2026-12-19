// End-to-end tests for `#scribe forget` session selectors (numeric-prefixed
// and dotted provider ids), moved from the removed `tests/consistency.rs` so
// the sole coverage of those selector rules stays in the suite.

fn seed_forget_session(fx: &Fixture, id: &str, title: &str, topics: &str, segment: &str) {
    let at = (OffsetDateTime::now_utc() - time::Duration::days(2))
        .replace_nanosecond(0)
        .unwrap()
        .format(&Rfc3339)
        .unwrap();
    let record = format!(
        "---
format: 33
kind: session
id: {id}
status: final
active: true
keep_active: false
active_change: null
cataloged_by: null
rebuilt_by: null
project: scribe
topics: [{topics}]
related: []
links: []
terms: []
provider: claude-code
host: host
created: {at}
updated: {at}
title: {title}
cwd: /work
started: {at}
on_since: {at}
scribed_through: m-2
passes: 1
next_open: 0
log:
  - {{n: 1, heading: Work, first_message: m-1, last_message: m-2, from: {at}, to: {at}, \
state: sealed, windows: 1, origin: pass, topics: [{topics}], related: []}}
---
## Summary
Built the {title}.

## Goals
Ship it.

## Next

## Log
### 1. Work
{segment}
"
    );
    support::seed_records(&fx.root(), &[&record]);
}

fn seed_forget_entry(fx: &Fixture, id: &str, content: &str) {
    let tag = id.rsplit_once('-').unwrap().0;
    let sha = "0".repeat(64);
    let record = format!(
        "---
format: 33
kind: entry
id: {id}
tag: {tag}
status: active
project: scribe
topics: []
related: []
provider: claude-code
host: host
author: {{kind: user, name: user}}
updated_by: null
created: 2026-01-02T03:04:05Z
updated: 2026-01-02T03:04:05Z
inactive_since: null
said: \"#scribe {tag}: {content}\"
content_from: {{kind: instruction}}
cite: {{session: s-1, message: null, at: 2026-01-02T03:04:05Z, \
prompt_sha256: \"{sha}\", line: 1, cwd: /work}}
retirement_reason: null
superseded_by: null
review_after: null
quote: null
window: null
evidence: null
as_of: null
approved_by: null
instruction: null
removal_instruction: null
stated_by: null
outcome: null
---
{content}
"
    );
    support::seed_records(&fx.root(), &[&record]);
}

fn type_forget_prompt(fx: &Fixture, prompt: &str) -> String {
    let transcript = claude(fx, Some("cli"), &[("u-1", "user", prompt, 0)]);
    let cwd = fx.elsewhere("work/scribe");
    std::fs::create_dir_all(&cwd).unwrap();
    let payload = json!({
        "session_id": SESSION,
        "transcript_path": transcript,
        "cwd": cwd,
        "permission_mode": "default",
        "hook_event_name": "UserPromptSubmit",
        "prompt": prompt
    });
    let out = fx.check(
        &["hook", "user-prompt-submit"],
        Success.stdin(payload.to_string().as_bytes()),
    );
    let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
    reply["systemMessage"].as_str().unwrap().to_owned()
}

#[test]
fn a_numeric_prefixed_table_selector_forgets_its_session_from_a_typed_prompt() {
    let fx = Fixture::new();
    seed_forget_session(
        &fx,
        "s-100000-tail",
        "numeric provider id",
        "numeric-prefix",
        "A numeric-prefixed provider session.",
    );

    let listed = fx.check(&["session", "list", "--format", "table"], Success);
    let table = text(&listed.stdout);
    assert!(table.contains("s-100000-"), "{table}");

    let reply = type_forget_prompt(&fx, "#scribe forget s-100000-");
    assert!(reply.contains("forgot s-1 (s-100000-tail)"), "{reply}");
}

#[test]
fn dotted_table_selector_keeps_the_shorter_session_and_its_sources() {
    let fx = Fixture::new();
    for (id, title) in [("s-1234x", "shorter"), ("s-1234x.tail", "longer")] {
        seed_forget_session(&fx, id, title, "dots", "source segment");
    }
    support::sql(
        &fx.root(),
        "INSERT INTO messages (session, message, role, at, text, sha256) VALUES ('s-1234x', 'm1', 'user', '2026-01-01T00:00:00Z', 'shorter source', printf('%064d', 0)), ('s-1234x.tail', 'm1', 'user', '2026-01-01T00:00:00Z', 'longer source', printf('%064d', 0))",
    );
    let listed = fx.check(&["session", "list", "--format", "table"], Success);
    let table = text(&listed.stdout);
    let selector = table
        .lines()
        .find(|line| line.contains("longer"))
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap();
    assert_eq!(selector, "s-1234x.");
    let reply = type_forget_prompt(&fx, &format!("#scribe forget {selector}"));
    assert!(reply.contains("s-1234x.tail"), "{reply}");
    assert_eq!(show(&fx, "session", "s-1234x")["title"], "shorter");
    let db = rusqlite::Connection::open(fx.root().join("scribe.db")).unwrap();
    let sources: Vec<(String, String)> = db
        .prepare("SELECT session, text FROM messages ORDER BY session")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        sources,
        [("s-1234x".to_owned(), "shorter source".to_owned())]
    );
}

#[test]
fn dotted_session_selectors_refuse_ambiguity_and_allow_sentence_stops() {
    let fx = Fixture::new();
    for id in [
        "s-1234x",
        "s-1234x.one",
        "s-1234x.two",
        "s-5678x.",
        "s-9999x",
    ] {
        seed_forget_session(&fx, id, id, "dots", "source segment");
    }
    let reply = type_forget_prompt(&fx, "#scribe forget s-1234x.");
    assert!(reply.contains("ambiguous"), "{reply}");
    for id in ["s-1234x", "s-1234x.one", "s-1234x.two"] {
        assert_eq!(show(&fx, "session", id)["title"], id);
    }
    assert!(type_forget_prompt(&fx, "#scribe forget s-5678x.").contains("s-5678x."));
    assert!(type_forget_prompt(&fx, "#scribe forget s-9999x.").contains("s-9999x"));
}

#[test]
fn dotted_session_selector_wins_over_punctuated_entry_shape() {
    let fx = Fixture::new();
    seed_forget_entry(&fx, "s-100-1", "keep this entry");
    seed_forget_entry(&fx, "s-200-1", "forget this entry");
    seed_forget_session(
        &fx,
        "s-100-1.tail",
        "dotted entry shape",
        "dots",
        "source segment",
    );
    let reply = type_forget_prompt(&fx, "#scribe forget s-100-1.");
    assert!(reply.contains("s-100-1.tail"), "{reply}");
    assert_eq!(show(&fx, "entry", "s-100-1")["content"], "keep this entry");
    let reply = type_forget_prompt(&fx, "#scribe forget s-200-1.");
    assert!(reply.contains("forgot"), "{reply}");
    assert_eq!(show(&fx, "entry", "s-200-1")["content"], "");
}
