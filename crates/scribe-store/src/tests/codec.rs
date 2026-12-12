//! The session codec's writer refuses a header line the reader would refuse:
//! the retired `## Outcome` heading. Each refusal happens before any bytes are
//! produced, so a checkpoint row never holds a record that does not read back.
//! The rule is in `codec::top_heading`; the format is in
//! `docs/design/0-scribe/specs/store.md`.

use std::fmt::Debug;
use std::path::Path;

use crate::codec::{decode_session, encode_checkpoint, encode_session};
use crate::error::{Error, Result};
use crate::fixture::{T0, session};
use crate::session::{HEADER_SECTIONS, SessionRecord};

fn path() -> &'static Path {
    Path::new("s-1.md")
}

/// A valid record whose header section `name` holds `text`.
fn with_header(name: &str, text: &str) -> SessionRecord {
    let mut record = session("s-1", T0);
    let body = match name {
        "Summary" => &mut record.summary,
        "Goals" => &mut record.goals,
        "Next" => &mut record.next,
        other => panic!("{other} is not a header section"),
    };
    *body = text.to_owned();
    record
}

/// The message of the corrupt-record error `result` holds. Any other outcome,
/// bytes included, fails the test.
fn refusal<T: Debug>(result: Result<T>) -> String {
    match result {
        Err(Error::Corrupt { source, .. }) => source.to_string(),
        other => panic!("expected a corrupt-record refusal, got {other:?}"),
    }
}

/// `record` encoded and decoded back.
fn round_trip(record: &SessionRecord) -> SessionRecord {
    let bytes = encode_session(path(), record).unwrap();
    decode_session(path(), &bytes, record.id.as_str()).unwrap()
}

#[test]
fn outcome_heading_is_refused_in_each_header_section() {
    for name in HEADER_SECTIONS {
        let record = with_header(name, "first line\n## Outcome\nlast line");
        let message = format!("## {name} holds a line that would read as a section heading");
        assert_eq!(refusal(encode_session(path(), &record)), message);
        assert_eq!(refusal(encode_checkpoint(path(), &record)), message);
    }
}

#[test]
fn outcome_heading_terminated_by_lone_cr_is_refused_in_each_header_section() {
    for name in HEADER_SECTIONS {
        let record = with_header(name, "first line\n## Outcome\r");
        let message = format!("## {name} holds a line that would read as a section heading");
        assert_eq!(refusal(encode_session(path(), &record)), message);
        assert_eq!(refusal(encode_checkpoint(path(), &record)), message);
    }
}

#[test]
fn an_inline_outcome_mention_is_written_and_read_back() {
    let mut record = session("s-1", T0);
    record.summary = String::from("the retired ## Outcome heading, named inside a line");
    record.next = String::from("see ## Outcome in the log\n## Outcome and more text");
    assert_eq!(round_trip(&record), record);
}

#[test]
fn an_outcome_line_in_a_log_segment_is_segment_text() {
    let mut record = session("s-1", T0);
    record.log[0].text = String::from("worked it out\n## Outcome\nthen stopped");
    assert_eq!(round_trip(&record), record);
}

#[test]
fn a_valid_record_round_trips() {
    let record = session("s-1", T0);
    assert_eq!(round_trip(&record), record);
}
