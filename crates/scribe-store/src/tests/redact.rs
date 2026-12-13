use crate::fixture::{T0, entry, session};
use crate::redact::{REDACTED_FIELDS, Redactor};
use crate::redact::{entry_fields, group_fields, proposal_fields, session_fields, tag_fields};
use crate::testing::redact::{SECRET, entry_records, outcome, proposal, session_with_term};

#[test]
fn the_redacted_field_inventory_is_exactly_the_fields_masked() {
    // A new free-text field must join both REDACTED_FIELDS and its record's
    // field list, or this fails.
    let mut other_entry = entry("preferences-1", T0);
    other_entry.retirement_reason = Some(String::new());
    other_entry.quote = Some(String::new());
    other_entry.evidence = Some(String::new());
    other_entry.instruction = Some(crate::Instruction {
        session: "s-1".parse().unwrap(),
        message: String::from("m-1"),
        at: T0,
        quote: Some(String::new()),
    });
    other_entry.outcome = Some(outcome());
    entry_records(&mut other_entry);
    other_entry.removal_instruction = other_entry.instruction.clone();
    other_entry.window = Some(crate::Window {
        turns: vec![crate::WindowTurn {
            role: crate::Speaker::User,
            message: None,
            at: T0,
            text: String::new(),
            cut: false,
        }],
        truncated: false,
        omitted: 0,
    });
    let mut record = session_with_term();
    let mut other_proposal = proposal();
    let mut names: Vec<&str> = entry_fields(&mut other_entry)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    names.extend(
        session_fields(&mut record)
            .into_iter()
            .map(|(name, _)| name),
    );
    names.extend(
        proposal_fields(&mut other_proposal)
            .into_iter()
            .map(|(name, _)| name),
    );
    let mut tag = store_tag();
    names.extend(tag_fields(&mut tag).into_iter().map(|(name, _)| name));
    let mut draft = crate::group::NewGroup {
        title: SECRET.into(),
        kind: SECRET.into(),
        project: crate::Project::sanitized("test"),
        related: vec![],
    };
    names.extend(group_fields(&mut draft).into_iter().map(|(name, _)| name));
    names.push("seat.role");
    let redactor = Redactor::new([("SECRET".into(), SECRET.into())]);
    redactor.group(&mut draft);
    assert_eq!(draft.title, "[redacted:SECRET]");
    assert_eq!(draft.kind, draft.title);
    for (name, masked) in [
        ("group.summary", redactor.group_summary(SECRET)),
        ("message.text", redactor.message(SECRET)),
    ] {
        names.push(name);
        assert_eq!(masked, draft.title);
    }
    names.dedup();
    assert_eq!(names, REDACTED_FIELDS);
}

#[test]
fn identifiers_and_paths_are_not_masked() {
    let redactor = Redactor::new([(String::from("TOKEN"), String::from("/work/abc"))]);
    let mut other_entry = entry("preferences-1", T0);
    other_entry.retirement_reason = Some(String::new());
    other_entry.cite.as_mut().unwrap().cwd = String::from("/work/abc");
    redactor.entry(&mut other_entry);
    assert_eq!(other_entry.cite.as_ref().unwrap().cwd, "/work/abc");
}

fn assert_shape_masked(text: &str, secret: &str, marker: &str) {
    let masked = Redactor::default().mask(text);
    assert!(!masked.contains(secret), "secret survived: {masked}");
    assert!(masked.contains(marker), "no {marker} in: {masked}");
}

#[test]
fn a_bearer_token_in_an_authorization_header_is_masked() {
    let token = "abcdefghijklmnopqrstuvwxyz0123456789";
    assert_shape_masked(
        &format!("Authorization: Bearer {token}"),
        token,
        "[redacted:bearer]",
    );
    assert_eq!(
        Redactor::default().mask(&format!("Authorization: Bearer {token}")),
        "Authorization: Bearer [redacted:bearer]",
        "the header name is kept, the token is not"
    );
    assert_shape_masked(
        &format!("authorization: bearer {token}"),
        token,
        "[redacted:bearer]",
    );
}

#[test]
fn a_ghp_token_is_masked() {
    let token = format!("ghp_{}", "0123456789abcdefghij0123456789abcdef");
    assert_shape_masked(
        &format!("pushed with {token} yesterday"),
        &token,
        "[redacted:github-token]",
    );
}

#[test]
fn a_github_pat_token_is_masked() {
    let token = format!("github_pat_{}", "11ABCDEFG0a1b2c3d4e5f6g7h8i9j0k1l2");
    assert_shape_masked(
        &format!("token: {token}"),
        &token,
        "[redacted:github-token]",
    );
}

#[test]
fn an_sk_ant_key_is_masked() {
    let token = format!("sk-ant-{}", "api03-0123456789abcdefghij0123456789");
    assert_shape_masked(&format!("key {token}"), &token, "[redacted:api-key]");
}

#[test]
fn a_plain_sk_key_is_masked() {
    let token = format!("sk-{}", "proj-0123456789abcdefghij0123456789");
    assert_shape_masked(&format!("key {token}"), &token, "[redacted:api-key]");
}

#[test]
fn an_akia_access_key_id_is_masked() {
    assert_shape_masked(
        "aws key AKIAIOSFODNN7EXAMPLE here",
        "AKIAIOSFODNN7EXAMPLE",
        "[redacted:aws-access-key]",
    );
}

#[test]
fn slack_tokens_are_masked() {
    for prefix in ["xoxb-", "xoxp-"] {
        let token = format!("{prefix}{}", "123456789012-abcdefghij0123");
        assert_shape_masked(&format!("slack {token}"), &token, "[redacted:slack-token]");
    }
}

#[test]
fn a_pem_private_key_block_is_masked_whole() {
    let body = "MIIEvwIBADANBgkqhkiG9w0BAQEFAASC";
    let text = format!(
        "before\n-----BEGIN RSA PRIVATE KEY-----\n{body}\n-----END RSA PRIVATE KEY-----\nafter"
    );
    let masked = Redactor::default().mask(&text);
    assert!(!masked.contains(body), "{masked}");
    assert!(!masked.contains("PRIVATE KEY-----"), "{masked}");
    assert_eq!(masked, "before\n[redacted:private-key]\nafter");
}

#[test]
fn a_credential_shape_is_masked_in_a_stored_entry_field() {
    let token = format!("ghp_{}", "0123456789abcdefghij0123456789abcdef");
    let mut other_entry = entry("preferences-1", T0);
    other_entry.retirement_reason = Some(String::new());
    other_entry.content = format!("echoed {token}");
    Redactor::default().entry(&mut other_entry);
    assert!(
        !other_entry.content.contains(&token),
        "{}",
        other_entry.content
    );
    assert!(other_entry.content.contains("[redacted:github-token]"));
}

#[test]
fn ordinary_words_and_short_lookalikes_survive_shape_masking() {
    let redactor = Redactor::default();
    for text in [
        "the task-pilot routine and session-pass keep working",
        "a bearer of good news about tokens and private keys",
        "discussing sk-ant- and ghp_ prefixes masks nothing by itself",
        "short lookalikes: sk-short, ghp_short, AKIA123, xoxb-short",
        "an identifier like task-pilot-1234567890 is not a credential",
    ] {
        assert_eq!(redactor.mask(text), text, "{text}");
    }
}

#[test]
fn a_masked_segment_heading_stays_within_its_limit() {
    let redactor = Redactor::new([(String::from("TOKEN_WITH_A_LONG_NAME"), SECRET.to_owned())]);
    let mut record = session("s-1", T0);
    record.log[0].heading = format!("{} {SECRET}", "h".repeat(60));
    redactor.session(&mut record);
    let heading = &record.log[0].heading;
    assert!(!heading.contains(SECRET), "{heading}");
    assert_eq!(
        heading.chars().count(),
        crate::session::SEGMENT_HEADING_CHARS
    );
    assert!(crate::session::check_log(&record).is_ok());
}

fn store_tag() -> crate::StoreTag {
    crate::StoreTag {
        name: "notes".parse().unwrap(),
        aliases: Vec::new(),
        description: String::new(),
        stale_after_days: None,
        author: crate::Author::agent("opus".parse().unwrap()),
        updated_by: None,
        created: T0,
        updated: T0,
    }
}

#[test]
fn tag_description_is_redacted_at_the_same_boundary() {
    let redactor = Redactor::new([(String::from("TOKEN"), SECRET.to_owned())]);
    let mut tag = store_tag();
    tag.description = SECRET.to_owned();
    redactor.tag(&mut tag);
    assert_eq!(tag.description, "[redacted:TOKEN]");
}
