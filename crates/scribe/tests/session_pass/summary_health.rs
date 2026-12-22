/// A store whose chat was summarised once, in the past, and has since seen
/// `minutes` of typing with nothing summarised.
fn stopped_since(minutes: i64) -> Setup {
    let setup = Setup::new();
    setup.scribe("/scribe on");
    setup.answer(&answer());
    setup.pass_session(ON);
    let start = time::macros::datetime!(2026-12-20 17:15 UTC);
    support::sql(
        &setup.fx.root(),
        &format!(
            "UPDATE sessions SET updated = '2026-12-20T17:15:00Z' WHERE provider_session = '{ON}'"
        ),
    );
    let typed: Vec<Value> = (0..=minutes / 20)
        .map(|turn_number| {
            let mut turn = line(
                "user",
                &format!("u-wait-{turn_number}"),
                "And the next step?",
            );
            let at = start + time::Duration::minutes(1 + 20 * turn_number);
            turn["timestamp"] = json!(
                at.format(&time::format_description::well_known::Rfc3339)
                    .unwrap()
            );
            turn
        })
        .collect();
    setup.append(ON, &typed);
    support::set_switch(&setup.fx.root(), ON, "due", "1");
    setup
}

fn status(setup: &Setup) -> Value {
    let out = setup.run(&["status", "--json"], b"");
    serde_json::from_slice(&out.stdout).unwrap()
}

/// The names of the store files that differ.
fn changed(
    before: &[(std::path::PathBuf, Vec<u8>, u32)],
    after: &[(std::path::PathBuf, Vec<u8>, u32)],
) -> Vec<String> {
    before
        .iter()
        .filter(|file| !after.contains(file))
        .chain(after.iter().filter(|file| !before.contains(file)))
        .map(|(path, ..)| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

fn brief(setup: &Setup) -> String {
    support::text(&setup.run(&["brief"], b"").stdout)
}

/// 2026-12-20: a new Scribe with an older Orbit plugin. Orbit refused every
/// `prepare` answer, so Scribe recorded no failure, only silence.
#[test]
fn summaries_that_stop_without_a_recorded_failure_are_reported() {
    let setup = stopped_since(180);
    let before = support::snapshot(&setup.fx.root());

    let shown = status(&setup);
    assert_eq!(
        changed(&before, &support::snapshot(&setup.fx.root())),
        Vec::<String>::new(),
        "status wrote"
    );
    let text = brief(&setup);

    assert_eq!(shown["problem"], "no_pass_ran");
    assert_eq!(shown["waiting"], 1);
    assert_eq!(shown["failing"], json!([]));
    assert_eq!(shown["last_success"], "2026-12-20T17:15:00Z");
    assert!(shown["last_hook"].is_string(), "{shown}");
    assert!(
        shown["next"]
            .to_string()
            .contains("orbit plugin upgrade scribe"),
        "{shown}"
    );
    assert!(
        text.contains("1 chat waits and none was summarised since 2026-12-20 17:15Z. Run"),
        "{text}"
    );
}

#[test]
fn a_short_wait_a_first_summary_and_other_providers_never_warn() {
    let short = stopped_since(100);
    assert_eq!(status(&short)["problem"], Value::Null);
    assert!(!brief(&short).contains("Scribe summaries"));

    let other = stopped_since(180);
    support::set_switch(&other.fx.root(), ON, "provider", "'antigravity'");
    assert_eq!(status(&other)["waiting"], 0);
    assert!(!brief(&other).contains("Scribe summaries"));

    let new = Setup::new();
    new.scribe("/scribe on");
    support::set_switch(&new.fx.root(), ON, "consecutive_failures", "9");
    assert_eq!(status(&new)["problem"], Value::Null);
    assert_eq!(status(&new)["last_success"], Value::Null);
    assert!(!brief(&new).contains("Scribe summaries"));
}

#[test]
fn three_failures_in_a_row_are_reported_with_their_code() {
    let setup = stopped_since(20);
    for failures in 1..=3 {
        assert_eq!(status(&setup)["problem"], Value::Null, "after {failures}");
        setup.answers(&[None]);
        setup.run_pass(&["session", "pass", "--session", ON, "--json"], &[]);
    }
    let shown = status(&setup);
    assert_eq!(shown["problem"], "passes_failing");
    assert_eq!(shown["failing"][0]["failures"], 3);
    let code = shown["failing"][0]["error_code"].as_str().unwrap();
    assert!(
        brief(&setup).contains(&format!("Scribe summaries are failing ({code})")),
        "{shown}"
    );
}
