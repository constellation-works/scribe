/// The committed synthetic exchanges for the shipped `preferences` admission
/// text (`fixtures/preference-admission.json`, specs/catchers.md).
fn admission_fixtures() -> Vec<Value> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/preference-admission.json"
    );
    let all: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    all["fixtures"].as_array().unwrap().clone()
}

/// Run one fixture's window through the pass with a model that answers no
/// candidates, and return the prompt the model received.
fn admission_prompt(fixture: &Value, config: Option<&str>) -> String {
    let setup = Setup::new();
    if let Some(config) = config {
        setup.config(config);
    }
    for seed in fixture["seed"].as_array().unwrap() {
        let _: Value = setup.fx.check(
            Cli(&[
                "entry",
                "add",
                "--tag",
                "preferences",
                "--author",
                "fixture",
                seed.as_str().unwrap(),
                "--json",
            ]),
            Json,
        );
    }
    let turns: Vec<Value> = fixture["turns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|turn| {
            line(
                turn[0].as_str().unwrap(),
                turn[1].as_str().unwrap(),
                turn[2].as_str().unwrap(),
            )
        })
        .collect();
    setup.write(ON, &turns);
    let mut body = answer();
    body["candidates"] = json!([]);
    setup.answer(&body);
    setup.scribe("/scribe on");
    setup.pass_session(ON);
    assert_eq!(proposals(&setup)["total"], 0, "{}", fixture["id"]);
    let prompts = setup.prompts();
    assert_eq!(prompts.len(), 1, "{}", fixture["id"]);
    prompts.into_iter().next().unwrap()
}

fn admission_fixture(id: &str) -> Value {
    admission_fixtures()
        .into_iter()
        .find(|field| field["id"] == id)
        .unwrap_or_else(|| panic!("no fixture {id}"))
}

/// Every window reaches the model under the shipped admission text exactly
/// when a shipped trigger fires on a user turn; the exchange evidence, such
/// as the quoted standard or the seeded entry, is what the model is given.
#[test]
fn every_admission_fixture_is_offered_under_the_shipped_text_only_when_a_trigger_fires() {
    let fixtures = admission_fixtures();
    assert_eq!(fixtures.len(), 22);
    for fixture in &fixtures {
        let id = fixture["id"].as_str().unwrap();
        let fires = fixture["fires"].as_bool().unwrap();
        let prompt = admission_prompt(fixture, None);
        let last_user = fixture["turns"]
            .as_array()
            .unwrap()
            .iter()
            .rev()
            .find(|tool| tool[0] == "user")
            .unwrap()[1]
            .as_str()
            .unwrap();
        assert_eq!(
            prompt.contains(&format!("message {last_user} (the user's turn)")),
            fires,
            "{id}\n{prompt}"
        );
        assert_eq!(
            prompt.contains("Return candidates: [] (none are requested in this window)."),
            !fires,
            "{id}"
        );
        assert_eq!(prompt.contains(support::PREFERENCE_CRITERIA), fires, "{id}");
        assert_eq!(prompt.contains(support::PREFERENCE_NOT), fires, "{id}");
        assert_eq!(
            fixture["expect"].as_u64().unwrap() == 0,
            fixture.get("keywords").is_none(),
            "{id}"
        );
        for turn in fixture["turns"].as_array().unwrap() {
            assert!(prompt.contains(turn[2].as_str().unwrap()), "{id}: {turn}");
        }
        for seed in fixture["seed"].as_array().unwrap() {
            assert!(
                prompt.contains(seed.as_str().unwrap()),
                "{id}: {seed}\n{prompt}"
            );
        }
    }
}

/// The pairs that differ only in what the exchange shows: a component's
/// own choice against a recurring one, a rule whose text is quoted against
/// the same turn after a bare reference, and a policy the evidence records
/// against its reversal.
#[test]
fn the_paired_fixtures_differ_only_in_the_evidence_they_hold() {
    let quoted = "Reviewers never merge a pull request they approved.";
    let pairs = [
        ("n01-chart-component-scoped", "n02-chart-recurring-ui", 0, 1),
        (
            "n07-seat-rule-evidenced",
            "n08-seat-rule-bare-reference",
            0,
            1,
        ),
        (
            "f04-release-runbook-passage",
            "f05-release-bare-reference",
            0,
            1,
        ),
        ("n05-product-rule-evidenced", "n06-operator-reversal", 0, 1),
        (
            "f11-linked-shift-bound",
            "f12-independent-shift-bound",
            0,
            1,
        ),
    ];
    for (first, second, left, right) in pairs {
        let (one, two) = (admission_fixture(first), admission_fixture(second));
        assert_eq!(one["expect"], left, "{first}");
        assert_eq!(two["expect"], right, "{second}");
        assert_eq!(one["turns"][0], two["turns"][0], "{first}/{second}");
        assert_ne!(one["turns"], two["turns"], "{first}/{second}: same window");
        if first == "f11-linked-shift-bound" {
            assert_eq!(one["turns"][1], two["turns"][1], "{first}/{second}");
            let linked = one["turns"][2][2].as_str().unwrap();
            let independent = two["turns"][2][2].as_str().unwrap();
            assert_eq!(
                linked.strip_suffix(" The same shift-end limit applies to deployment approvals."),
                Some(independent),
                "only the explicit connection changes"
            );
        }
    }
    // The known duplicate quotes the brief's text; the unknown-coverage
    // twin has the same user turn and only names the brief.
    let (known, unknown) = (
        admission_prompt(&admission_fixture("n07-seat-rule-evidenced"), None),
        admission_prompt(&admission_fixture("n08-seat-rule-bare-reference"), None),
    );
    assert_eq!(known.matches(quoted).count(), 1, "{known}");
    assert_eq!(unknown.matches(quoted).count(), 0, "{unknown}");
    assert!(
        unknown.contains("The reviewer seat brief covers merging"),
        "{unknown}"
    );
}

/// A local `not` still wins over the shipped one, field by field.
#[test]
fn a_local_not_override_replaces_the_shipped_exclusions_and_keeps_the_criteria() {
    let override_not = "Exclude only acknowledgements.";
    let config = format!("[tags.preferences.capture]\nnot = \"{override_not}\"\n");
    let fixture = admission_fixture("n01-chart-component-scoped");
    let prompt = admission_prompt(&fixture, Some(&config));
    assert!(prompt.contains(override_not), "{prompt}");
    assert!(!prompt.contains(support::PREFERENCE_NOT), "{prompt}");
    assert!(prompt.contains(support::PREFERENCE_CRITERIA), "{prompt}");

    let fx = Fixture::new();
    let root = fx.root();
    std::fs::create_dir(&root).unwrap();
    make_private(&root);
    let file = root.join("config.toml");
    std::fs::write(&file, &config).unwrap();
    make_private(&file);
    let shown: Value = fx.check(
        Cli(&["entry", "tag", "show", "preferences", "--json"]),
        Json,
    );
    assert_eq!(shown["capture"]["not"], override_not);
    assert_eq!(shown["capture"]["criteria"], support::PREFERENCE_CRITERIA);
    assert_eq!(shown["capture"]["origin"]["not"]["source"], "config");
    assert_eq!(shown["capture"]["origin"]["criteria"]["source"], "shipped");
}
