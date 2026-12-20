use cw_cli::Mode;
use scribe_core::ShortIds;

use super::render_fixture::{
    NOW, SESSION_A, at_width, columns_of, entries, entry, fits, headers, instructed_candidate,
    left_out, render_list, render_show, session_payload, session_shorts, sink_at, written,
};
use crate::output::common::record::WarningPayload;
use crate::output::tag::TagPayload;
use crate::output::{Record, Records, list, show};

#[test]
fn the_plain_form_is_one_tab_separated_line_per_record_with_text_flattened() {
    // STD-01 R9: a line break in the content must not split the record.
    let records = entries(vec![
        entry("preferences-1", "one\ntwo\tthree"),
        entry("preferences-2", ""),
    ]);
    let text = render_list(Mode::Plain, &records, 2, &[]);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(
        lines,
        [
            "preferences-1\tactive\tscribe\tci,release\t2026-01-02T03:04:05Z\tone two three\tuser\t-",
            "preferences-2\tactive\tscribe\tci,release\t2026-01-02T03:04:05Z\t-\tuser\t-",
        ]
    );
}

#[test]
fn entry_tables_fit_terminal_and_keep_content_readable() {
    use unicode_width::UnicodeWidthStr;

    let mut first = entry(
        "preferences-1",
        "Readable content with enough words to fill a terminal column",
    );
    first.project = "a-very-long-project-name-界".repeat(2);
    first.topics = vec!["wide-topic-界".repeat(5)];
    first.author.kind = "agent";
    first.author.name = "an-extremely-long-agent-name".repeat(2);
    first.state = Some("withdrawn");
    let mut second = entry("open-item-2", "Another readable entry with some text");
    second.topics.clear();
    second.state = Some("open");
    let records = entries(vec![first, second]);
    for width in [1, 10, 40, 80, 100, 120] {
        let mut sink = sink_at(Mode::Table, Some(width));
        list(&mut sink, &ShortIds::default(), NOW, &records, 2, &[], None).unwrap();
        let text = written(sink);
        assert_eq!(text.lines().count(), 3, "{text}");
        assert!(
            text.lines().all(|line| line.width() <= width),
            "width {width}: {text}"
        );
        if width >= 80 {
            assert!(text.contains("Readable content"), "width {width}: {text}");
            assert!(text.contains("withdrawn"), "{text}");
        }
    }
    let piped = render_list(Mode::Table, &records, 2, &[]);
    assert!(piped.contains("wide-topic-界"));
    assert!(piped.contains("an-extremely-long-agent-name"));
    assert!(piped.contains("Readable content with enough words to fill a terminal column"));
    let plain = render_list(Mode::Plain, &records, 2, &[]);
    assert!(plain.lines().all(|line| line.split('\t').count() == 9));
    let json = render_list(Mode::Json, &records, 2, &[]);
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(
        value["entries"][0]["content"],
        "Readable content with enough words to fill a terminal column"
    );
    assert_eq!(value["entries"][0]["state"], "withdrawn");
}

#[test]
fn entry_terminal_table_omits_empty_optional_columns() {
    let mut item = entry("preferences-1", "Readable content");
    item.project.clear();
    item.topics.clear();
    let records = entries(vec![item]);
    let mut sink = sink_at(Mode::Table, Some(120));
    list(&mut sink, &ShortIds::default(), NOW, &records, 1, &[], None).unwrap();
    let text = written(sink);
    assert!(!text.contains("PROJECT"), "{text}");
    assert!(!text.contains("TOPICS"), "{text}");
    assert!(text.contains("AUTHOR"), "{text}");
    let piped = render_list(Mode::Table, &records, 1, &[]);
    assert!(
        piped.contains("PROJECT") && piped.contains("TOPICS"),
        "{piped}"
    );
}

#[test]
fn an_empty_list_is_empty_stdout_in_human_modes_and_an_empty_envelope_in_json() {
    // STD-01 R16 (and R7: JSON mode always emits one document).
    for (records, key) in [
        (entries(Vec::new()), "entries"),
        (
            Records::Sessions {
                items: Vec::new(),
                active_column: false,
            },
            "sessions",
        ),
        (Records::Proposals(Vec::new()), "proposals"),
        (Records::Tags(Vec::new()), "tags"),
        (Records::Transcripts(Vec::new()), "transcripts"),
    ] {
        assert_eq!(render_list(Mode::Plain, &records, 0, &[]), "");
        assert_eq!(render_list(Mode::Table, &records, 0, &[]), "");
        let json: serde_json::Value =
            serde_json::from_str(&render_list(Mode::Json, &records, 0, &[])).unwrap();
        assert_eq!(
            json,
            serde_json::json!({key: [], "total": 0, "truncated": false, "warnings": []})
        );
    }
}

#[test]
fn a_cut_list_and_its_skipped_files_show_in_the_json_envelope() {
    // STD-01 R34.
    let warning = WarningPayload {
        path: String::from("/s/entries/preferences/preferences-9.md"),
        code: "store_corrupt",
        error: String::from("bad"),
    };
    let records = entries(vec![entry("preferences-1", "x")]);
    let json: serde_json::Value =
        serde_json::from_str(&render_list(Mode::Json, &records, 4, &[warning])).unwrap();
    assert_eq!(json["total"], 4);
    assert_eq!(json["truncated"], true);
    assert_eq!(json["entries"].as_array().map(Vec::len), Some(1));
    assert_eq!(json["warnings"][0]["code"], "store_corrupt");
}

#[test]
fn json_carries_null_for_absent_values_rather_than_omitting_them() {
    // STD-01 R11.
    let record = Record::Entry(Box::new(entry("preferences-1", "x")));
    let value: serde_json::Value = serde_json::from_str(&render_show(Mode::Json, &record)).unwrap();
    for key in ["superseded_by", "review_after"] {
        assert!(
            value.get(key).is_some_and(serde_json::Value::is_null),
            "{key}"
        );
    }
    assert!(value["content_from"]["role"].is_null());
    assert!(value["cite"]["message"].is_null());
    assert_eq!(value["related"], serde_json::json!([]));
    assert_eq!(value["created"], "2026-01-02T03:04:05Z");
}

#[test]
fn a_single_record_list_is_still_a_table_and_counts_align_right() {
    // STD-01 R16: the shape does not depend on the record count.
    let tag = TagPayload {
        author: None,
        source: Some("config"),
        name: String::from("preferences"),
        aliases: vec![String::from("dec")],
        description: None,
        stale_after_days: None,
        configured: true,
        entries: 7,
        action: None,
        route: None,
    };
    let text = render_list(Mode::Table, &Records::Tags(vec![tag]), 1, &[]);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].starts_with("NAME"));
    let entries_col = lines[0].find("ENTRIES").unwrap() + "ENTRIES".len();
    assert_eq!(&lines[1][entries_col - 1..entries_col], "7", "{text}");
}

#[test]
fn every_list_prints_one_line_per_record_and_fits_the_terminal() {
    use unicode_width::UnicodeWidthStr;

    for fit in fits() {
        for width in [80, 90, 110, 140] {
            let (out, err) = at_width(width, &fit.records, &fit.shorts);
            let name = fit.name;
            assert_eq!(out.lines().count(), fit.lines, "{name} at {width}:\n{out}");
            for line in out.lines() {
                assert!(line.width() <= width, "{name} at {width}: {line:?}");
            }
            // Every column the notice names is gone from the header.
            let shown = headers(&out);
            for column in left_out(&err) {
                assert!(!shown.contains(&column), "{name} at {width}: {column}");
            }
        }
    }
}

#[test]
fn every_list_leaves_out_its_optional_columns_in_the_stated_order() {
    for fit in fits() {
        let name = fit.name;
        // The widest terminal at which each column is left out.
        let mut first_gone: Vec<(String, usize)> = Vec::new();
        for width in (1..=240).rev() {
            let (out, err) = at_width(width, &fit.records, &fit.shorts);
            assert!(
                !left_out(&err)
                    .iter()
                    .any(|code| headers(&out).contains(code)),
                "{name} at {width}"
            );
            for column in left_out(&err) {
                if !first_gone.iter().any(|(code, _)| *code == column) {
                    first_gone.push((column, width));
                }
            }
        }
        let gone_at = |column: &str| {
            first_gone
                .iter()
                .find(|(code, _)| code == column)
                .map(|&(_, width)| width)
        };
        // Each optional column goes, and no later than the one before it.
        let widths: Vec<usize> = fit
            .optional
            .iter()
            .map(|code| gone_at(code).unwrap_or_else(|| panic!("{name}: {code} never left out")))
            .collect();
        assert!(
            widths.windows(2).all(|width| width[0] >= width[1]),
            "{name}: {first_gone:?}"
        );
        // A fixed column goes only once every optional one is gone.
        let last_optional = widths.last().copied().unwrap_or(usize::MAX);
        for (column, width) in &first_gone {
            if !fit.optional.contains(&column.as_str()) {
                assert!(*width <= last_optional, "{name}: {column} at {width}");
            }
        }
        // The first column is never left out.
        let (wide, _) = at_width(240, &fit.records, &fit.shorts);
        let first = headers(&wide).remove(0);
        assert!(gone_at(&first).is_none(), "{name}: {first} left out");
    }
}

#[test]
fn entry_list_leaves_out_topics_then_project_then_author_at_every_width() {
    use unicode_width::UnicodeWidthStr;

    let fit = fits().remove(0);
    let mut seen: Vec<Vec<String>> = Vec::new();
    for width in 1..=200 {
        let (out, err) = at_width(width, &fit.records, &fit.shorts);
        assert_eq!(out.lines().count(), 3, "{width}: {out}");
        assert!(
            out.lines().all(|line| line.width() <= width),
            "{width}: {out}"
        );
        let gone: Vec<String> = left_out(&err)
            .into_iter()
            .filter(|code| fit.optional.contains(&code.as_str()))
            .collect();
        if !seen.contains(&gone) {
            seen.push(gone);
        }
    }
    let sets: Vec<Vec<&str>> = seen
        .iter()
        .map(|set| set.iter().map(String::as_str).collect())
        .collect();
    assert_eq!(
        sets,
        [
            vec!["PROJECT", "TOPICS", "AUTHOR"],
            vec!["PROJECT", "TOPICS"],
            vec!["TOPICS"],
            vec![],
        ],
        "narrowest first"
    );
}

#[test]
fn session_list_shares_the_width_between_topics_and_title() {
    let topics = [
        "task-pilot",
        "orbit-orchestrate",
        "agent-handoff",
        "crew-routing",
        "design-docs",
    ];
    let mut wide = session_payload(
        "36aab0b9-0000-4000-8000-000000000000",
        "Formation g-7 chief session: routing live, handing off the crew and the drain",
        &topics,
    );
    wide.project = String::from("constellation");
    let records = Records::Sessions {
        items: vec![wide],
        active_column: false,
    };
    let shorts = ShortIds::default();
    let (out, err) = at_width(140, &records, &shorts);
    assert!(err.is_empty(), "{err}");
    let header = out.lines().next().unwrap();
    let row = out.lines().nth(1).unwrap();
    let topics_at = header.find("TOPICS").unwrap();
    let updated_at = header.find("UPDATED").unwrap();
    let title_at = header.find("TITLE").unwrap();
    let topics_cell = columns_of(row, topics_at, updated_at);
    let title_cell = columns_of(row, title_at, usize::MAX);
    assert!(topics_cell.ends_with('…'), "{out}");
    assert!(title_cell.ends_with('…'), "{out}");
    // Both are cut to the shared cap: the column TOPICS takes is its cell.
    assert_eq!(
        topics_cell.chars().count(),
        title_cell.chars().count(),
        "{out}"
    );
    assert_eq!(
        updated_at - topics_at,
        topics_cell.chars().count() + 2,
        "{out}"
    );
    let (narrow, err) = at_width(80, &records, &shorts);
    assert!(
        !headers(&narrow).contains(&String::from("TOPICS")),
        "{narrow}"
    );
    assert!(left_out(&err).contains(&String::from("TOPICS")), "{err}");
}

#[test]
fn proposal_list_shares_reason_and_admitted_and_keeps_its_continuation_rows() {
    use unicode_width::UnicodeWidthStr;

    let records = Records::Proposals(vec![instructed_candidate("p-6")]);
    let shorts = ShortIds::default();
    let (out, _) = at_width(200, &records, &shorts);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 4, "{out}");
    assert!(
        lines[2].trim_start().starts_with("The user's words:"),
        "{out}"
    );
    assert!(
        lines[3].trim_start().starts_with("rejected by opus"),
        "{out}"
    );
    // REASON and ADMITTED are cut to one width.
    let header = lines[0];
    let reason_at = header.find("REASON").unwrap();
    let admitted_at = header.find("ADMITTED").unwrap();
    let closed_at = header.find("CLOSED REASON").unwrap();
    let reason = columns_of(lines[1], reason_at, admitted_at);
    let admitted = columns_of(lines[1], admitted_at, closed_at);
    assert!(reason.ends_with('…') && admitted.ends_with('…'), "{out}");
    assert_eq!(reason.width(), admitted.width(), "{out}");
    // NEWER is `-` in every row: it is left out with no notice.
    assert!(!header.contains("NEWER"), "{out}");
    // The continuation rows still print at 80 columns.
    let (narrow, _) = at_width(80, &records, &shorts);
    assert_eq!(narrow.lines().count(), 4, "{narrow}");
    // Piped, nothing is left out.
    let piped = render_list(Mode::Table, &records, 1, &[]);
    assert!(
        piped.starts_with("ID   KIND       STATE     OLDER          NEWER  OPENED"),
        "{piped}"
    );
    assert!(
        piped.lines().next().unwrap().ends_with("CLOSED REASON"),
        "{piped}"
    );
}

#[test]
fn a_search_table_cites_a_session_by_display_id_and_shares_title_and_snippet() {
    let records = fits().remove(5).records;
    let (out, _) = at_width(110, &records, &session_shorts());
    assert!(out.contains("session:s-3#1"), "{out}");
    assert!(!out.contains(SESSION_A), "{out}");
    // Piped, the title is whole however long.
    let piped = render_list(Mode::Table, &records, 2, &[]);
    assert!(
        piped.contains("Session ids, lost #scribe lines and short ids in tables"),
        "{piped}"
    );
}

/// `memory rules` as a terminal `width` columns wide draws it: stdout and
/// stderr.
fn rules_at(width: usize) -> (String, String) {
    let record = Record::MemoryRules(Box::new(crate::output::MemoryRulesPayload::new()));
    let mut sink = sink_at(Mode::Table, Some(width));
    show(&mut sink, &ShortIds::default(), NOW, &record).unwrap();
    sink.finish().unwrap();
    let (out, err) = sink.into_parts();
    (
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

#[test]
fn memory_rules_fits_80_columns_cutting_value_and_meaning_and_leaving_out_meaning_then_origin() {
    use unicode_width::UnicodeWidthStr;

    for width in [80, 90, 110, 140] {
        let (out, _) = rules_at(width);
        assert_eq!(out.lines().count(), 8, "{width}:\n{out}");
        for line in out.lines() {
            assert!(line.width() <= width, "{width}: {line:?}");
        }
        let shown = headers(&out);
        assert!(shown.starts_with(&[String::from("RULE"), String::from("VALUE")]));
    }

    // origin are the columns the notice names.
    // At 80 columns every column stays, with `VALUE` and `MEANING` cut to one
    // width; the longest value is cut, not left out.
    let (out, err) = rules_at(80);
    assert_eq!(
        headers(&out),
        ["RULE", "VALUE", "ORIGIN", "MEANING"],
        "{out}"
    );
    assert!(out.contains("user_says"), "{out}");
    assert!(out.contains('…'), "{out}");
    assert!(left_out(&err).is_empty(), "{err}");
    // Narrower, `MEANING` goes first, then `ORIGIN`; `RULE` and `VALUE` stay.
    let (out, err) = rules_at(50);
    assert_eq!(headers(&out), ["RULE", "VALUE", "ORIGIN"], "{out}");
    assert_eq!(left_out(&err), ["MEANING"], "{err}");
    let (out, err) = rules_at(30);
    assert_eq!(headers(&out), ["RULE", "VALUE"], "{out}");
    assert_eq!(left_out(&err), ["ORIGIN", "MEANING"], "{err}");
    // Piped, nothing is left out or cut.
    let piped = render_show(
        Mode::Table,
        &Record::MemoryRules(Box::new(crate::output::MemoryRulesPayload::new())),
    );
    assert_eq!(headers(&piped), ["RULE", "VALUE", "ORIGIN", "MEANING"]);
    assert!(!piped.contains('…'), "{piped}");
}
