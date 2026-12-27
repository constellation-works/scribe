//! The plugin manifest's surface contract (2_design.md §1), compiled into
//! `crates/scribe/tests/plugin.rs` and run by `cargo test`: no tool is
//! advertised to agents over MCP, and the routine tools are mutating and
//! not agent-callable. `orbit plugin test` runs the YAML goldens beside
//! this file.

use sha2::Digest;
use std::path::{Path, PathBuf};
use yaml_serde::Value;

const CODEX_ROLLBACK_UPGRADE_COMMAND: &str =
    "orbit plugin upgrade scribe \"$SCRIBE_SRC\" --grant fs";

const CODEX_ROLLBACK_INVARIANT: &str = concat!(
    "rollback safety: remove Codex-only keys before upgrading to the default package because its ",
    "schema rejects them; retaining either key leaves the plugin inactive/refused ",
    "(ORB-38196 rollback incident)"
);

/// The tools each definition file calls, keyed by its path.
type Calls = std::collections::BTreeMap<String, Vec<String>>;

/// A schema path and the document read in its place.
type Replaced = (String, serde_json::Value);

fn manifest() -> Value {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugin/.orbit-plugin/plugin.yaml");
    let text = std::fs::read_to_string(&path).expect("read plugin.yaml");
    yaml_serde::from_str(&text).expect("plugin.yaml is YAML")
}

fn tools(manifest: &Value) -> Vec<&Value> {
    manifest["spec"]["tools"]
        .as_sequence()
        .expect("spec.tools is a list")
        .iter()
        .collect()
}

fn field<'a>(tool: &'a Value, key: &str) -> Option<&'a str> {
    tool.get(key).and_then(Value::as_str)
}

#[test]
fn no_tool_has_an_mcp_scope_other_than_none() {
    let manifest = manifest();
    let advertised: Vec<&str> = tools(&manifest)
        .into_iter()
        // Orbit defaults an absent mcp_scope to `workspace`.
        .filter(|tool| field(tool, "mcp_scope").unwrap_or("workspace") != "none")
        .map(|tool| field(tool, "name").expect("a tool has a name"))
        .collect();
    assert_eq!(advertised, Vec::<&str>::new());
}

#[test]
fn the_routine_tools_are_not_agent_callable() {
    let manifest = manifest();
    assert_eq!(manifest["metadata"]["name"].as_str(), Some("scribe"));
    for tool in tools(&manifest) {
        let name = field(tool, "name").expect("a tool has a name");
        let kind = if name == "session-pass-failover" {
            "read_only"
        } else {
            "mutating"
        };
        assert_eq!(field(tool, "execution_kind"), Some(kind), "{name}");
        assert_eq!(
            tool.get("agent_callable").and_then(Value::as_bool),
            Some(false),
            "{name}"
        );
    }
}

fn yaml(relative: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../plugin/.orbit-plugin")
        .join(relative);
    let text = std::fs::read_to_string(&path).expect("read a definition");
    yaml_serde::from_str(&text).expect("a definition is YAML")
}

fn codex_yaml(relative: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../plugin/orbit-codex/.orbit-plugin")
        .join(relative);
    let text = std::fs::read_to_string(&path).expect("read a Codex plugin definition");
    yaml_serde::from_str(&text).expect("a Codex plugin definition is YAML")
}

#[test]
fn shipped_session_distill_surfaces_explain_now_milestone_and_close() {
    let schema: serde_json::Value =
        serde_json::from_str(&scribe_core::models::session_schema_with_memory()).unwrap();
    let surfaces = [
        ("Orbit", yaml("activities/session_distill.yaml")),
        ("Codex", codex_yaml("activities/session_distill.yaml")),
    ];

    for (surface, activity) in surfaces {
        let spec = &activity["spec"];
        let output_schema = serde_json::to_value(&spec["output_schema_json"]).unwrap();
        assert_eq!(output_schema, schema, "{surface} output schema");

        let instruction = spec["instruction"].as_str().unwrap();
        let normalized = instruction.split_whitespace().collect::<Vec<_>>().join(" ");
        let lines: Vec<_> = instruction.lines().collect();
        let schema_line = lines
            .iter()
            .position(|line| line.starts_with("{\"type\":"))
            .unwrap();
        let instruction_schema: serde_json::Value =
            serde_json::from_str(lines[schema_line]).unwrap();
        assert_eq!(instruction_schema, schema, "{surface} instruction schema");

        let memory = &schema["properties"]["memory"]["items"];
        assert_eq!(
            memory["properties"]["kind"]["enum"],
            serde_json::json!(["now", "milestone", "close"]),
            "{surface} memory kinds"
        );
        assert_eq!(
            memory["properties"]["outcome"]["enum"],
            serde_json::json!(["happened", "cancelled", null]),
            "{surface} close outcomes"
        );

        for rule in [
            "Use the user's own words about a deadline, event or plan (kind now), or a dated event they call a milestone (kind milestone).",
            "A milestone is separate from now and is not closed with kind close.",
            "The Current now items list gives each open item's stem, date and title; use that exact stem in update to change the same item.",
            "A later user turn that says a listed now item happened or was cancelled must use kind close, put that item's matching stem in update, set outcome to happened or cancelled to match, and quote the user's words verbatim with their message id.",
            "For happened, close only on or after the item's date.",
            "A changed or moved date remains kind now with the same stem in update and outcome null; never close it.",
        ] {
            assert!(
                normalized.contains(rule),
                "{surface} prompt is missing: {rule}"
            );
        }
    }
}

// The schema and example are part of the instruction itself: Orbit does not
// pass output_schema_json to the model. Keep them tied to both that schema
// and the Rust answer types used at the apply boundary.
#[test]
fn model_answer_contracts_match_the_apply_types() {
    use scribe_core::app::memory::ApplyRefreshRequest;
    use scribe_core::app::session::{ActivityAnswer, ApplyInput};
    use scribe_core::models::{ProfileAnswer, SessionAnswer, SessionHeader};

    for name in [
        "session_distill",
        "session_header_compress",
        "profile_refresh",
    ] {
        let activity = yaml(&format!("activities/{name}.yaml"));
        let spec = &activity["spec"];
        let instruction = spec["instruction"].as_str().unwrap();
        let lines: Vec<_> = instruction.lines().collect();
        let schema_line = lines
            .iter()
            .position(|line| line.starts_with("{\"type\":"))
            .unwrap();
        let schema: serde_json::Value = serde_json::from_str(lines[schema_line]).unwrap();
        assert_eq!(
            schema,
            serde_json::to_value(&spec["output_schema_json"]).unwrap(),
            "{name}"
        );
        let example: serde_json::Value = serde_json::from_str(lines[schema_line + 2]).unwrap();
        assert_contract_fields(&schema, &example);
        match name {
            "session_distill" => {
                let answer: SessionAnswer = serde_json::from_value(example.clone()).unwrap();
                assert_eq!(serde_json::to_value(answer).unwrap(), example);
                let fan_in = serde_json::json!([example.clone(), null]);
                serde_json::from_value::<ActivityAnswer<SessionAnswer>>(fan_in).unwrap();
                let input = serde_json::json!({
                    "basis": null,
                    "cursor": {"sessions": [], "next": 0, "remaining": 0,
                        "tally": {"candidates": 0, "writes": 0, "memory": 0, "windows": 0}},
                    "answer": [example.clone(), null]
                });
                serde_json::from_value::<ApplyInput>(input).unwrap();
                // The fan-in holds the activity's step output: the answer
                // beside Orbit's record of the invocation.
                let recorded = super::support::pass::orbit_output(&example);
                let fan_in = serde_json::json!([recorded.clone(), null]);
                let parsed =
                    serde_json::from_value::<ActivityAnswer<SessionAnswer>>(fan_in).unwrap();
                let invocation = parsed.invocations()[0].cloned().unwrap();
                assert_eq!(invocation.provider.as_deref(), Some("claude"));
                assert_eq!(invocation.duration_ms, Some(4120));
                let results = parsed.into_results();
                assert_eq!(serde_json::to_value(&results[0]).unwrap(), example);
                assert!(results[1].is_none());
                let input = serde_json::json!({
                    "basis": null,
                    "cursor": {"sessions": [], "next": 0, "remaining": 0,
                        "tally": {"candidates": 0, "writes": 0, "memory": 0, "windows": 0}},
                    "answer": [recorded, null],
                    "retry_answer": [super::support::pass::orbit_output(&example), null]
                });
                serde_json::from_value::<ApplyInput>(input).unwrap();
                let mut wrong = example.clone();
                wrong.as_object_mut().unwrap().remove("new");
                let err =
                    serde_json::from_value::<ActivityAnswer<SessionAnswer>>(wrong).unwrap_err();
                assert!(err.to_string().contains("missing field `new`"), "{err}");
                let mut wrong = example.clone();
                wrong["segments"] = serde_json::json!([]);
                let err =
                    serde_json::from_value::<ActivityAnswer<SessionAnswer>>(serde_json::json!([
                        wrong.clone(),
                        null
                    ]))
                    .unwrap_err();
                assert!(
                    err.to_string().contains("unknown field `segments`"),
                    "{err}"
                );
                let setup = super::subject::Setup::new();
                let reply = setup.reply(
                    "scribe.session-pass-apply",
                    serde_json::json!({
                        "basis": null,
                        "cursor": {"sessions": [], "next": 0, "remaining": 0,
                            "tally": {"candidates": 0, "writes": 0, "memory": 0, "windows": 0}},
                        "answer": [wrong, null]
                    }),
                    serde_json::json!({"root": setup.fx.root(),
                        "transcripts": setup.fx.home().join(".claude/projects")}),
                );
                assert_eq!(reply["ok"], false, "{reply}");
                assert!(
                    reply["error"]["message"]
                        .as_str()
                        .unwrap()
                        .contains("unknown field `segments`"),
                    "{reply}"
                );
            }
            "session_header_compress" => {
                let answer: SessionHeader = serde_json::from_value(example.clone()).unwrap();
                assert_eq!(serde_json::to_value(answer).unwrap(), example);
                let recorded = super::support::pass::orbit_output(&example);
                let fan_in = serde_json::json!([recorded, null]);
                let parsed =
                    serde_json::from_value::<ActivityAnswer<SessionHeader>>(fan_in).unwrap();
                let results = parsed.into_results();
                assert_eq!(serde_json::to_value(&results[0]).unwrap(), example);
            }
            "profile_refresh" => {
                let answer: ProfileAnswer = serde_json::from_value(example.clone()).unwrap();
                assert_eq!(serde_json::to_value(answer).unwrap(), example);
                let request = |answer: serde_json::Value| {
                    serde_json::from_value::<ApplyRefreshRequest>(serde_json::json!({
                        "basis": {"latest": null, "file": null, "cursor": null, "now": []},
                        "answer": answer,
                    }))
                };
                let recorded = super::support::pass::orbit_output(&example);
                let parsed = request(recorded.clone()).unwrap();
                assert_eq!(serde_json::to_value(parsed.answer).unwrap(), example);
                let mut wrong = recorded;
                wrong["response_result_fields"]
                    .as_array_mut()
                    .unwrap()
                    .push("segments".into());
                wrong["segments"] = serde_json::json!([]);
                let err = request(wrong).unwrap_err();
                assert!(
                    err.to_string().contains("unknown field `segments`"),
                    "{err}"
                );
            }
            _ => unreachable!(),
        }
    }
}

fn assert_contract_fields(schema: &serde_json::Value, example: &serde_json::Value) {
    let matches_type = |kind: &str| match kind {
        "object" => example.is_object(),
        "array" => example.is_array(),
        "string" => example.is_string(),
        "integer" => example.as_i64().is_some() || example.as_u64().is_some(),
        "null" => example.is_null(),
        _ => false,
    };
    if let Some(kind) = schema.get("type") {
        let matches = if let Some(kind) = kind.as_str() {
            matches_type(kind)
        } else {
            kind.as_array()
                .unwrap()
                .iter()
                .any(|kind| matches_type(kind.as_str().unwrap()))
        };
        assert!(matches, "example {example} does not match schema {schema}");
    }
    if let Some(choices) = schema.get("anyOf").and_then(|value| value.as_array()) {
        let selected = choices
            .iter()
            .find(|choice| choice["type"] == if example.is_null() { "null" } else { "object" })
            .unwrap();
        assert_contract_fields(selected, example);
    } else if let Some(properties) = schema.get("properties").and_then(|value| value.as_object()) {
        let object = example.as_object().unwrap();
        assert_eq!(
            properties.keys().collect::<Vec<_>>(),
            object.keys().collect::<Vec<_>>()
        );
        for (name, child) in properties {
            assert_contract_fields(child, &object[name]);
        }
    } else if let Some(items) = schema.get("items") {
        for item in example.as_array().unwrap() {
            assert_contract_fields(items, item);
        }
    }
}

fn listed<'a>(manifest: &'a Value, kind: &str) -> Vec<&'a str> {
    manifest["spec"]["definitions"][kind]
        .as_sequence()
        .expect("spec.definitions lists it")
        .iter()
        .map(|path| path.as_str().expect("a path"))
        .collect()
}

#[test]
fn the_routines_ship_disabled_and_target_their_jobs() {
    let manifest = manifest();
    let jobs: Vec<Value> = listed(&manifest, "jobs").into_iter().map(yaml).collect();
    let mut single_step_tools = Vec::new();
    let mut saw_memory_refresh = false;
    for routine in listed(&manifest, "routines").into_iter().map(yaml) {
        let name = routine["name"].as_str().expect("a routine has a name");
        assert_eq!(routine["enabled"].as_bool(), Some(false), "{name}");
        let target = routine["target"].as_str().expect("a target");
        let job_name = target.strip_prefix("job:").expect("a job target");
        let job = jobs
            .iter()
            .find(|job| job["metadata"]["name"].as_str() == Some(job_name))
            .unwrap_or_else(|| panic!("{name}: no job {job_name}"));
        let steps = job["spec"]["steps"].as_sequence().expect("steps");
        if job_name == "scribe-memory-refresh" {
            saw_memory_refresh = true;
            assert_eq!(
                routine["trigger"]["cron"].as_str(),
                Some("0 5 * * 0"),
                "{name}"
            );
            assert_eq!(
                routine["trigger"]["missed_run"].as_str(),
                Some("catch_up_once"),
                "{name}"
            );
            assert_eq!(
                routine["policy"]["overlap"].as_str(),
                Some("forbid"),
                "{name}"
            );
            assert_eq!(
                codex_yaml("routines/memory_refresh.yaml"),
                routine,
                "{name}: Codex routine matches canonical"
            );
            assert_eq!(steps.len(), 2, "{name}");
            assert_eq!(
                steps[0]["spec"]["config"]["tool"].as_str(),
                Some("scribe.memory-refresh-prepare")
            );
            // The steps that follow a refresh share one guard: a `when:` may
            // read only the output of a step that always runs, so `apply`
            // carries none of its own.
            let block = &steps[1]["loop"]["steps"].as_sequence().unwrap();
            let shape: Vec<(&str, Option<&str>, bool)> = block
                .iter()
                .map(|step| {
                    (
                        step["id"].as_str().unwrap(),
                        step["target"]
                            .as_str()
                            .or_else(|| step["spec"]["config"]["tool"].as_str()),
                        step["when"].is_null(),
                    )
                })
                .collect();
            assert_eq!(
                shape,
                [
                    ("refresh", Some("activity:scribe_profile_refresh"), true),
                    ("apply", Some("scribe.memory-refresh-apply"), true),
                    (
                        "refresh_retry",
                        Some("activity:scribe_profile_refresh"),
                        false
                    ),
                    ("apply_retry", Some("scribe.memory-refresh-apply"), false),
                ],
                "{name}"
            );
            continue;
        }
        if job_name == "scribe-session-pass" {
            assert_eq!(routine["trigger"]["cron"].as_str(), Some("*/5 * * * *"));
            assert_eq!(routine["policy"]["overlap"].as_str(), Some("forbid"));
            assert_eq!(job["spec"]["max_active_runs"].as_u64(), Some(1));
            let iteration = &steps[1]["loop"];
            assert_eq!(iteration["max_iterations"].as_u64(), Some(25));
            // Every step that runs work has a timeout (a fan-out step's is on
            // its worker), and no failure fallback ends the run for the
            // sessions after it.
            let mut timed = Vec::new();
            let mut pending: Vec<&Value> = steps.iter().collect();
            while let Some(step) = pending.pop() {
                if let Some(body) = step["loop"]["steps"].as_sequence() {
                    pending.extend(body);
                } else if !step["fan_out"].is_null() {
                    pending.push(&step["fan_out"]["worker"]);
                } else {
                    let id = step["id"].as_str().unwrap();
                    assert!(
                        step["timeout_seconds"]
                            .as_u64()
                            .is_some_and(|seconds| seconds > 0),
                        "{id} has no timeout_seconds"
                    );
                    assert!(
                        step["default_input"]["input"]["abort"].is_null(),
                        "{id} aborts the run"
                    );
                    timed.push(id);
                }
            }
            assert!(timed.contains(&"fail_distill") && timed.contains(&"distill_window"));
            let distill = yaml("activities/session_distill.yaml");
            let header = yaml("activities/session_header_compress.yaml");
            for (activity, schema) in [
                (distill, scribe_core::models::session_schema_with_memory()),
                (
                    header,
                    scribe_core::models::SESSION_HEADER_SCHEMA.to_owned(),
                ),
            ] {
                let spec = &activity["spec"];
                assert_eq!(spec["fsProfile"].as_str(), Some("reviewer"));
                assert_eq!(spec["require_response_envelope"].as_bool(), Some(true));
                assert_eq!(spec["tools"].as_sequence().unwrap().len(), 0);
                assert_eq!(spec["on_denial"].as_str(), Some("terminate"));
                let actual = serde_json::to_value(&spec["output_schema_json"]).unwrap();
                assert_eq!(
                    actual,
                    serde_json::from_str::<serde_json::Value>(&schema).unwrap()
                );
            }
            continue;
        }
        assert_eq!(steps.len(), 1, "{name}");
        let config = &steps[0]["spec"]["config"];
        assert_eq!(
            steps[0]["spec"]["action"].as_str(),
            Some("plugin.tool_call")
        );
        single_step_tools.push(config["tool"].as_str().expect("a tool").to_owned());
    }
    assert!(saw_memory_refresh, "scribe-memory-refresh routine exists");
    single_step_tools.sort();
    assert_eq!(single_step_tools, Vec::<String>::new());
}

#[test]
fn no_tool_settles_a_proposal_or_changes_an_entry_by_id() {
    // Settling is Daniel's, typed in a prompt (#scribe approve|reject|
    // retire|forget): the tools are the routine and workflow tools only,
    // and the no-arg tools take no input.
    let manifest = manifest();
    let names: Vec<&str> = tools(&manifest)
        .into_iter()
        .map(|tool| field(tool, "name").expect("a tool has a name"))
        .collect();
    assert_eq!(
        names,
        [
            "session-pass-prepare",
            "session-pass-apply",
            "session-pass-fail",
            "session-pass-failover",
            "session-catalog-begin",
            "memory-refresh-prepare",
            "memory-refresh-apply",
        ]
    );
    let empty = yaml("schemas/empty.input.json");
    assert_eq!(empty["additionalProperties"].as_bool(), Some(false));
    assert!(empty.get("properties").is_none());
}

/// A closed output schema makes Orbit refuse every answer of a newer Scribe
/// that adds a field, which stopped every summary on 2026-12-20.
#[test]
fn every_output_schema_accepts_a_later_top_level_field() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let manifest = manifest();
    let tools = manifest["spec"]["tools"]
        .as_sequence()
        .expect("spec.tools is a list");
    for package in ["plugin/.orbit-plugin", "plugin/orbit-codex/.orbit-plugin"] {
        for tool in tools {
            let reference = tool["output_schema"]["$ref"]
                .as_str()
                .expect("every tool declares an output schema");
            let text = std::fs::read_to_string(root.join(package).join(reference)).unwrap();
            let schema: serde_json::Value = serde_json::from_str(&text).unwrap();
            assert!(schema["properties"].is_object(), "{package}/{reference}");
            assert!(
                schema.get("additionalProperties").is_none(),
                "{package}/{reference} refuses a later field"
            );
        }
    }
}

#[test]
fn codex_package_keeps_the_tool_boundary_and_only_adds_narrow_runtime_writes() {
    let base = manifest();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../plugin/orbit-codex/.orbit-plugin/plugin.yaml");
    let codex: Value = yaml_serde::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(codex["metadata"], base["metadata"]);
    assert_eq!(codex["spec"]["tools"], base["spec"]["tools"]);
    assert_eq!(codex["spec"]["definitions"], base["spec"]["definitions"]);
    assert_eq!(codex["spec"]["backend"], base["spec"]["backend"]);
    let fs = &codex["spec"]["permissions"]["fs"];
    let writes: Vec<_> = fs["write"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|path| path.as_str().unwrap())
        .collect();
    assert_eq!(
        writes,
        [
            "{{config.root}}",
            "{{plugin_state}}",
            "{{config.codex_runtime_tmp}}"
        ]
    );
    let files: Vec<_> = fs["write_files"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|path| path.as_str().unwrap())
        .collect();
    assert_eq!(files, ["{{config.codex_installation_id}}"]);
    assert!(
        base["spec"]["permissions"]["fs"]
            .get("write_files")
            .is_none()
    );
}

fn last_rollback_action_before(text: &str, position: usize) -> Option<&'static str> {
    let prefix = text[..position].to_ascii_lowercase();
    let mut latest = None;

    for action in ["remove", "delete", "retain", "keep", "preserve", "leave"] {
        for (index, _) in prefix.match_indices(action) {
            let starts_word = index == 0
                || !prefix[..index]
                    .chars()
                    .next_back()
                    .is_some_and(|character| character.is_ascii_alphabetic());
            let ends_word = !prefix[index + action.len()..]
                .chars()
                .next()
                .is_some_and(|character| character.is_ascii_alphabetic());
            if starts_word
                && ends_word
                && latest.is_none_or(|(latest_index, _)| index > latest_index)
            {
                latest = Some((index, action));
            }
        }
    }

    latest.map(|(_, action)| action)
}

fn codex_rollback_cleanup_precedes_default_upgrade(readme: &str) -> Result<(), String> {
    let Some(upgrade) = readme.find(CODEX_ROLLBACK_UPGRADE_COMMAND) else {
        return Err(format!(
            "{CODEX_ROLLBACK_INVARIANT}: default-package upgrade command is missing"
        ));
    };
    let before_upgrade = &readme[..upgrade];
    let cleanup = before_upgrade.split("\n\n").find(|paragraph| {
        paragraph.contains(".orbit/config.toml")
            && paragraph.contains("`[plugins.scribe]`")
            && ["codex_runtime_tmp", "codex_installation_id"]
                .iter()
                .all(|key| paragraph.contains(&format!("`{key}`")))
    });
    let Some(cleanup) = cleanup else {
        return Err(format!(
            "{CODEX_ROLLBACK_INVARIANT}: cleanup instructions must precede the default-package upgrade"
        ));
    };

    for key in ["codex_runtime_tmp", "codex_installation_id"] {
        let Some(key_at) = cleanup.find(&format!("`{key}`")) else {
            return Err(format!(
                "{CODEX_ROLLBACK_INVARIANT}: cleanup instruction for `{key}` is missing"
            ));
        };
        if !matches!(
            last_rollback_action_before(cleanup, key_at),
            Some("remove" | "delete")
        ) {
            return Err(format!(
                "{CODEX_ROLLBACK_INVARIANT}: `{key}` must be removed before the default-package upgrade"
            ));
        }
    }

    Ok(())
}

fn rollback_failure_explains_incident(readme: &str) -> bool {
    matches!(
        codex_rollback_cleanup_precedes_default_upgrade(readme),
        Err(message) if message.contains(CODEX_ROLLBACK_INVARIANT)
    )
}

#[test]
fn codex_rollback_steps_remove_only_settings_the_default_schema_rejects() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let default_schema: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("plugin/.orbit-plugin/schemas/config.json")).unwrap(),
    )
    .unwrap();
    let codex_schema: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("plugin/orbit-codex/.orbit-plugin/schemas/config.json"))
            .unwrap(),
    )
    .unwrap();

    assert_eq!(
        default_schema["additionalProperties"].as_bool(),
        Some(false),
        "{CODEX_ROLLBACK_INVARIANT}"
    );
    assert!(
        default_schema["properties"].get("codex_home").is_some()
            && codex_schema["properties"].get("codex_home").is_some(),
        "both package schemas must keep shared codex_home available; {CODEX_ROLLBACK_INVARIANT}"
    );
    for key in ["codex_runtime_tmp", "codex_installation_id"] {
        assert!(
            default_schema["properties"].get(key).is_none(),
            "the default schema must reject Codex-only key {key}; {CODEX_ROLLBACK_INVARIANT}"
        );
        assert!(
            codex_schema["properties"].get(key).is_some(),
            "the Codex schema must retain Codex-only key {key}; {CODEX_ROLLBACK_INVARIANT}"
        );
    }

    let readme = std::fs::read_to_string(root.join("plugin/orbit-codex/README.md")).unwrap();
    assert!(
        codex_rollback_cleanup_precedes_default_upgrade(&readme).is_ok(),
        "{}",
        codex_rollback_cleanup_precedes_default_upgrade(&readme)
            .expect_err("the README must explain safe rollback")
    );

    let equivalent_intro = readme.replace(
        "Before installing it",
        "Before reinstalling the default package",
    );
    assert_ne!(
        equivalent_intro, readme,
        "the regression input must change only the introduction; {CODEX_ROLLBACK_INVARIANT}"
    );
    assert!(
        codex_rollback_cleanup_precedes_default_upgrade(&equivalent_intro).is_ok(),
        "equivalent rollback wording must keep the structural check valid; {CODEX_ROLLBACK_INVARIANT}"
    );

    let retains_runtime_tmp = readme.replace(
        "remove `codex_runtime_tmp` and `codex_installation_id`",
        "retain `codex_runtime_tmp` and remove `codex_installation_id`",
    );
    assert!(
        rollback_failure_explains_incident(&retains_runtime_tmp),
        "the guard must reject retaining codex_runtime_tmp; {CODEX_ROLLBACK_INVARIANT}"
    );

    let retains_installation_id = readme.replace(
        "remove `codex_runtime_tmp` and `codex_installation_id`",
        "remove `codex_runtime_tmp` and retain `codex_installation_id`",
    );
    assert!(
        rollback_failure_explains_incident(&retains_installation_id),
        "the guard must reject retaining codex_installation_id; {CODEX_ROLLBACK_INVARIANT}"
    );

    let cleanup_paragraph = readme
        .split("\n\n")
        .find(|paragraph| {
            paragraph.contains(".orbit/config.toml")
                && paragraph.contains("`[plugins.scribe]`")
                && ["codex_runtime_tmp", "codex_installation_id"]
                    .iter()
                    .all(|key| paragraph.contains(&format!("`{key}`")))
        })
        .unwrap_or_else(|| {
            panic!(
                "{CODEX_ROLLBACK_INVARIANT}: cleanup paragraph is needed for the regression input"
            )
        });
    let without_cleanup = readme.replacen(cleanup_paragraph, "", 1);
    let deferred_cleanup = format!("{without_cleanup}\n\n{cleanup_paragraph}");
    assert!(
        rollback_failure_explains_incident(&deferred_cleanup),
        "the guard must reject cleanup deferred until after the default-package upgrade; {CODEX_ROLLBACK_INVARIANT}"
    );
}

/// Each `{{config.<key>}}` a manifest's `permissions.fs` lists names, in order.
fn fs_config_keys(manifest: &Value) -> Vec<String> {
    let fs = &manifest["spec"]["permissions"]["fs"];
    let mut keys = Vec::new();
    for list in ["read", "write", "write_files"] {
        for entry in fs[list].as_sequence().into_iter().flatten() {
            let mut rest = entry.as_str().expect("an fs entry is a string");
            while let Some(start) = rest.find("{{config.") {
                let after = &rest[start + "{{config.".len()..];
                let end = after.find("}}").expect("a template reference is closed");
                keys.push(after[..end].to_string());
                rest = &after[end + 2..];
            }
        }
    }
    keys
}

fn declared_defaults(manifest: &Value) -> Vec<&str> {
    manifest["spec"]["config"]["defaults"]
        .as_mapping()
        .expect("spec.config.defaults is a mapping")
        .keys()
        .map(|key| key.as_str().expect("a default key is a string"))
        .collect()
}

// Orbit renders every `{{config.<key>}}` in `permissions.fs` when it loads
// the plugin, and refuses it when the key has neither a configured value nor
// a manifest default. The default package must load on a host that sets
// nothing (`orbit plugin upgrade scribe plugin/.orbit-plugin` on a fresh or
// Claude-only host): every key it renders carries a default (ORB-26579).
#[test]
fn the_default_package_declares_a_default_for_every_config_key_its_grants_render() {
    let base = manifest();
    let defaults = declared_defaults(&base);
    let keys = fs_config_keys(&base);
    assert_eq!(
        keys,
        [
            "root",
            "transcripts",
            "codex_home",
            "antigravity_home",
            "root"
        ]
    );
    assert_eq!(
        base["spec"]["config"]["defaults"]["antigravity_home"].as_str(),
        Some("")
    );
    for key in &keys {
        assert!(defaults.contains(&key.as_str()), "no default for {key}");
    }
}

// The Codex package's three provider paths are explicit consent: a default
// would grant reads or writes the operator never named, and an exact-file
// write cannot name a harmless placeholder. So they carry no default, and
// Orbit refuses the package until all three are configured (its README says
// how to recover). Every other key it renders keeps the default package's.
#[test]
fn the_codex_package_leaves_only_its_three_provider_paths_without_a_default() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../plugin/orbit-codex/.orbit-plugin/plugin.yaml");
    let codex: Value = yaml_serde::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let defaults = declared_defaults(&codex);
    let undefaulted: Vec<String> = fs_config_keys(&codex)
        .into_iter()
        .filter(|key| !defaults.contains(&key.as_str()))
        .collect();
    assert_eq!(
        undefaulted,
        ["codex_home", "codex_runtime_tmp", "codex_installation_id"]
    );
    assert_eq!(
        codex["spec"]["config"]["defaults"]["antigravity_home"].as_str(),
        Some("")
    );
    let reads: Vec<_> = codex["spec"]["permissions"]["fs"]["read"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|path| path.as_str().unwrap())
        .collect();
    assert!(reads.contains(&"{{config.antigravity_home}}"));
    let writes: Vec<_> = codex["spec"]["permissions"]["fs"]["write"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|path| path.as_str().unwrap())
        .collect();
    assert!(
        !writes
            .iter()
            .any(|entry| entry.contains("antigravity_home"))
    );
}

/// Every string a `tool:` key holds anywhere in `value`.
fn collect_tool_calls(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::Mapping(map) => {
            for (key, child) in map {
                match (key.as_str(), child.as_str()) {
                    (Some("tool"), Some(name)) => found.push(name.to_owned()),
                    _ => collect_tool_calls(child, found),
                }
            }
        }
        Value::Sequence(items) => items
            .iter()
            .for_each(|item| collect_tool_calls(item, found)),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) | Value::Tagged(_) => {}
    }
}

/// Each string holding a template that sits under a `config:` key.
fn templates_under_config(value: &Value, under_config: bool, found: &mut Vec<String>) {
    match value {
        Value::Mapping(map) => {
            for (key, child) in map {
                let config = under_config || key.as_str() == Some("config");
                templates_under_config(child, config, found);
            }
        }
        Value::Sequence(items) => items
            .iter()
            .for_each(|item| templates_under_config(item, under_config, found)),
        Value::String(text) if under_config && text.contains("{{") => found.push(text.clone()),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) | Value::Tagged(_) => {}
    }
}

// Orbit renders a step's `default_input`, never its `config`: a template under
// `config.input` reaches the tool as the literal text (`unknown variant
// "{{ input.provider }}"`, `invalid type: string "{{ ... }}", expected usize`).
#[test]
fn no_job_puts_a_template_under_a_steps_config() {
    let manifest = manifest();
    for path in listed(&manifest, "jobs") {
        let mut found = Vec::new();
        templates_under_config(&yaml(path), false, &mut found);
        assert_eq!(found, Vec::<String>::new(), "{path}");
    }
}

/// The tool names each job and activity file calls, keyed by its path under
/// `plugin/.orbit-plugin`, each sorted and without repeats. A file that calls
/// no tool has no entry.
pub fn definition_tool_calls() -> std::collections::BTreeMap<String, Vec<String>> {
    let manifest = manifest();
    let mut calls = std::collections::BTreeMap::new();
    for kind in ["jobs", "activities"] {
        for path in listed(&manifest, kind) {
            let mut found = Vec::new();
            collect_tool_calls(&yaml(path), &mut found);
            found.sort();
            found.dedup();
            if !found.is_empty() {
                calls.insert(path.to_owned(), found);
            }
        }
    }
    calls
}

/// The names in `spec.tools`, in manifest order.
pub fn manifest_tool_names() -> Vec<String> {
    let manifest = manifest();
    tools(&manifest)
        .into_iter()
        .map(|tool| field(tool, "name").expect("a tool has a name").to_owned())
        .collect()
}

/// Each shipped package's `spec.config.defaults`, keyed by its directory, as
/// the plugin call's `context.config` carries them. Both turn
/// `session_provider_only` on.
pub fn shipped_config_defaults() -> Vec<(&'static str, serde_json::Value)> {
    ["plugin/.orbit-plugin", "plugin/orbit-codex/.orbit-plugin"]
        .into_iter()
        .map(|package| {
            let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(package)
                .join("plugin.yaml");
            let text = std::fs::read_to_string(&path).expect("read plugin.yaml");
            let manifest: Value = yaml_serde::from_str(&text).expect("plugin.yaml is YAML");
            let defaults = serde_json::to_value(&manifest["spec"]["config"]["defaults"])
                .expect("the defaults are JSON");
            (package, defaults)
        })
        .collect()
}

/// The manifest's tool contract as the record `plugin/orbit-tool-sets.yaml`
/// keeps it per version, from the manifest, a schema reader and the tools each
/// definition calls. `tools` holds the declared names (bare; the calls carry
/// the `scribe.` prefix), `declarations` each tool's contract, and
/// `definitions` the tools its jobs and activities call.
fn tool_set(
    manifest: &Value,
    schema: &dyn Fn(&str) -> serde_json::Value,
    calls: &std::collections::BTreeMap<String, Vec<String>>,
) -> Value {
    let mut names: Vec<String> = tools(manifest)
        .into_iter()
        .map(|tool| field(tool, "name").expect("a tool has a name").to_owned())
        .collect();
    names.sort();
    let mut declarations = yaml_serde::Mapping::new();
    for tool in tools(manifest) {
        let name = field(tool, "name").expect("a tool has a name");
        declarations.insert(name.into(), tool_declaration(tool, schema));
    }
    let mut definitions = yaml_serde::Mapping::new();
    for (path, calls) in calls {
        definitions.insert(path.clone().into(), serde_names(calls));
    }
    let mut set = yaml_serde::Mapping::new();
    set.insert("tools".into(), serde_names(&names));
    set.insert("declarations".into(), sorted(declarations));
    set.insert("definitions".into(), Value::Mapping(definitions));
    Value::Mapping(set)
}

/// A tool's declaration, every field but `name` (the key) and `description`
/// (prose): a field added later is part of the contract by default. The
/// `input_schema` and `output_schema` fields keep their `$ref` and the
/// SHA-256 of the referenced document, parsed so formatting never moves it;
/// an inline schema keeps the digest of its own content.
fn tool_declaration(tool: &Value, schema: &dyn Fn(&str) -> serde_json::Value) -> Value {
    let mut declaration = yaml_serde::Mapping::new();
    for (key, value) in tool.as_mapping().expect("a tool is a mapping") {
        match key.as_str().expect("a tool key is a string") {
            "name" | "description" => {}
            "input_schema" | "output_schema" => {
                let mut kept = yaml_serde::Mapping::new();
                let document = match value.get("$ref").and_then(Value::as_str) {
                    Some(reference) => {
                        kept.insert("ref".into(), reference.into());
                        schema(reference)
                    }
                    None => serde_json::to_value(value).expect("an inline schema is JSON"),
                };
                let text = serde_json::to_string(&document).expect("a schema serializes");
                let digest: String = sha2::Sha256::digest(text.as_bytes())
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect();
                kept.insert("sha256".into(), digest.into());
                declaration.insert(key.clone(), Value::Mapping(kept));
            }
            _ => {
                declaration.insert(key.clone(), value.clone());
            }
        }
    }
    sorted(declaration)
}

/// The mapping with its keys in order, so a record compares and prints the same.
fn sorted(map: yaml_serde::Mapping) -> Value {
    let mut entries: Vec<_> = map.into_iter().collect();
    entries.sort_by(|left, right| left.0.as_str().cmp(&right.0.as_str()));
    Value::Mapping(entries.into_iter().collect())
}

fn read_schema(reference: &str) -> serde_json::Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../plugin/.orbit-plugin")
        .join(reference);
    let text = std::fs::read_to_string(&path).expect("read a tool schema");
    serde_json::from_str(&text).expect("a tool schema is JSON")
}

fn current_tool_set() -> Value {
    tool_set(&manifest(), &read_schema, &definition_tool_calls())
}

fn serde_names(names: &[String]) -> Value {
    Value::Sequence(
        names
            .iter()
            .map(|name| Value::String(name.clone()))
            .collect(),
    )
}

/// The recorded tool set for `version`, from `plugin/orbit-tool-sets.yaml`.
fn recorded_tool_set(version: &str) -> Option<Value> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugin/orbit-tool-sets.yaml");
    let record: Value =
        yaml_serde::from_str(&std::fs::read_to_string(&path).expect("read orbit-tool-sets.yaml"))
            .expect("orbit-tool-sets.yaml is YAML");
    record["versions"].get(version).cloned()
}

// An installed plugin carries the manifest of the version it was installed
// from, and Orbit only sees it as stale when the version moves. The binary
// updates apart from the plugin, so a tool contract that changes under an
// unchanged version leaves installed routines calling tools the binary no
// longer serves, or calling a served tool with another schema (ORB-32662).
// `plugin/orbit-tool-sets.yaml` records the tool contract of every version;
// the current one must match its record.
#[test]
fn the_tool_set_changes_only_with_a_manifest_version_bump() {
    let manifest = manifest();
    let version = manifest["metadata"]["version"]
        .as_str()
        .expect("metadata.version");
    let current = current_tool_set();
    let current_text = yaml_serde::to_string(&current).expect("serialize the tool set");
    let Some(recorded) = recorded_tool_set(version) else {
        panic!(
            "plugin version {version} has no entry in plugin/orbit-tool-sets.yaml. \
             Record its tool set under versions.\"{version}\":\n{current_text}"
        );
    };
    assert_eq!(
        recorded, current,
        "the manifest's tools, a tool's declaration (its schemas included) or its jobs' \
         tool names changed under version {version}. An installed plugin of that version \
         would call tools this binary no longer serves, or serves with another contract. \
         Bump metadata.version in plugin/.orbit-plugin/plugin.yaml (every shipped \
         version moves with it, RELEASING.md step 3) and record the new tool set under \
         the new version in plugin/orbit-tool-sets.yaml:\n{current_text}"
    );
}

/// The current tool set after `change` edits the manifest, the schema reader
/// or the definitions' calls, at the version the record keeps.
fn changed_tool_set(change: impl FnOnce(&mut Value, &mut Calls) -> Option<Replaced>) -> Value {
    let mut manifest = manifest();
    let mut calls = definition_tool_calls();
    let replaced = change(&mut manifest, &mut calls);
    let schema = |reference: &str| match &replaced {
        Some((path, document)) if path == reference => document.clone(),
        _ => read_schema(reference),
    };
    tool_set(&manifest, &schema, &calls)
}

fn declared_tool<'a>(manifest: &'a mut Value, name: &str) -> &'a mut Value {
    manifest["spec"]["tools"]
        .as_sequence_mut()
        .expect("spec.tools is a list")
        .iter_mut()
        .find(|tool| field(tool, "name") == Some(name))
        .expect("the tool is declared")
}

/// The tool contract at the pinned version stays equal to its record until
/// something in it changes: each case edits one thing at a fixed version and
/// must no longer match.
#[test]
fn a_tool_contract_change_at_a_fixed_version_no_longer_matches_its_record() {
    let version = manifest()["metadata"]["version"]
        .as_str()
        .expect("metadata.version")
        .to_owned();
    let recorded = recorded_tool_set(&version).expect("the current version is recorded");
    assert_eq!(changed_tool_set(|_, _| None), recorded, "the baseline");
    let drifted = |change: &mut dyn FnMut(&mut Value, &mut Calls) -> Option<Replaced>| {
        changed_tool_set(change) != recorded
    };
    // The same tool name, another schema document.
    assert!(drifted(&mut |manifest, _| {
        declared_tool(manifest, "session-pass-prepare")["input_schema"]["$ref"] =
            "schemas/empty.input.json".into();
        None
    }));
    assert!(drifted(&mut |manifest, _| {
        declared_tool(manifest, "session-pass-prepare")["output_schema"]["$ref"] =
            "schemas/session-pass-failover.output.json".into();
        None
    }));
    // The same reference, another document behind it.
    assert!(drifted(&mut |_, _| Some((
        "schemas/session-pass-prepare.input.json".to_owned(),
        serde_json::json!({"type": "object"}),
    ))));
    // An inline schema in place of the reference.
    assert!(drifted(&mut |manifest, _| {
        declared_tool(manifest, "memory-refresh-prepare")["input_schema"] =
            yaml_serde::from_str("{ type: object }").unwrap();
        None
    }));
    // Any other field of a declaration, one the manifest does not use today too.
    assert!(drifted(&mut |manifest, _| {
        declared_tool(manifest, "session-pass-prepare")["execution_kind"] = "read_only".into();
        None
    }));
    assert!(drifted(&mut |manifest, _| {
        declared_tool(manifest, "session-pass-prepare")["timeout_ms"] = 1000.into();
        None
    }));
    // The tool set and the names the definitions call.
    assert!(drifted(&mut |manifest, _| {
        declared_tool(manifest, "memory-refresh-prepare")["name"] =
            "memory-refresh-prepare-v2".into();
        None
    }));
    assert!(drifted(&mut |manifest, _| {
        manifest["spec"]["tools"].as_sequence_mut().unwrap().pop();
        None
    }));
    assert!(drifted(&mut |manifest, _| {
        let added = declared_tool(manifest, "memory-refresh-prepare").clone();
        let mut added = added;
        added["name"] = "memory-refresh-extra".into();
        manifest["spec"]["tools"]
            .as_sequence_mut()
            .unwrap()
            .push(added);
        None
    }));
    assert!(drifted(&mut |_, calls| {
        calls
            .get_mut("jobs/memory_refresh.yaml")
            .expect("the memory refresh job calls a tool")
            .push("scribe.memory-refresh-extra".to_owned());
        None
    }));
    assert!(drifted(&mut |_, calls| {
        calls.remove("jobs/memory_refresh.yaml");
        None
    }));
    // What the record leaves out does not move it: the description is prose.
    assert!(!drifted(&mut |manifest, _| {
        declared_tool(manifest, "session-pass-prepare")["description"] = "Reworded.".into();
        None
    }));
}

/// Read the package from a release tag, rather than trusting the working record.
fn tagged_tool_set(repo: &Path, tag: &str, package: &str) -> Value {
    let read = |path: &str| {
        let spec = format!("{tag}:{package}/{path}");
        let output = std::process::Command::new("git")
            .args(["show", &spec])
            .current_dir(repo)
            .output()
            .expect("git is required to check released tool contracts");
        assert!(
            output.status.success(),
            "cannot read {spec}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).expect("tagged package is UTF-8")
    };
    let manifest: Value = yaml_serde::from_str(&read("plugin.yaml")).unwrap();
    let mut calls = Calls::new();
    for kind in ["jobs", "activities"] {
        for path in listed(&manifest, kind) {
            let definition: Value = yaml_serde::from_str(&read(path)).unwrap();
            let mut found = Vec::new();
            collect_tool_calls(&definition, &mut found);
            found.sort();
            found.dedup();
            if !found.is_empty() {
                calls.insert(path.to_owned(), found);
            }
        }
    }
    tool_set(
        &manifest,
        &|path| serde_json::from_str(&read(path)).unwrap(),
        &calls,
    )
}

fn release_tags(repo: &Path, revision: &str) -> Result<Vec<String>, String> {
    let output = std::process::Command::new("git")
        .args(["tag", "--merged", revision, "--list", "v[0-9]*"])
        .current_dir(repo)
        .output()
        .map_err(|error| format!("cannot list release tags: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "cannot list release tags: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let tags = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    Ok(tags)
}

fn check_release_tool_sets(
    repo: &Path,
    revision: &str,
    mut recorded_tool_set: impl FnMut(&str) -> Option<Value>,
    mut tagged_tool_set: impl FnMut(&str, &str) -> Value,
) -> Result<(), String> {
    let tags = release_tags(repo, revision)?;
    if !tags.iter().any(|tag| tag == "v0.3.0") {
        return Err("fetch complete release tag history".to_owned());
    }
    for tag in tags {
        let version = tag
            .strip_prefix('v')
            .expect("the release tag pattern starts with v");
        let recorded =
            recorded_tool_set(version).ok_or_else(|| format!("missing tool set for {tag}"))?;
        for package in ["plugin/.orbit-plugin", "plugin/orbit-codex/.orbit-plugin"] {
            let tagged = tagged_tool_set(&tag, package);
            if recorded != tagged {
                return Err(format!("{tag} {package}: released tool contract changed"));
            }
        }
    }
    Ok(())
}

#[test]
fn release_tool_set_check_is_scoped_to_revision_and_checks_both_packages() {
    use std::collections::BTreeMap;
    use std::process::Command;

    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args(args)
            .current_dir(repo)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    git(&["init", "-q"]);
    git(&["config", "user.email", "scribe-test@example.invalid"]);
    git(&["config", "user.name", "Scribe test"]);
    let commit_and_tag = |version: &str| {
        std::fs::write(repo.join("release"), version).unwrap();
        git(&["add", "release"]);
        git(&["commit", "-q", "-m", version]);
        git(&["tag", &format!("v{version}")]);
    };
    commit_and_tag("0.3.0");
    commit_and_tag("0.3.1");
    let old_revision = git(&["rev-parse", "HEAD"]);
    commit_and_tag("0.3.2");
    git(&["checkout", "-q", "--detach", &old_revision]);

    let contract = |version: &str| Value::String(format!("{version} contract"));
    let records = BTreeMap::from([
        ("0.3.0".to_owned(), contract("0.3.0")),
        ("0.3.1".to_owned(), contract("0.3.1")),
    ]);
    let mut packages = BTreeMap::new();
    for version in ["0.3.0", "0.3.1", "0.3.2"] {
        for package in ["plugin/.orbit-plugin", "plugin/orbit-codex/.orbit-plugin"] {
            packages.insert(
                (format!("v{version}"), package.to_owned()),
                contract(version),
            );
        }
    }
    let check = |records: &BTreeMap<String, Value>,
                 packages: &BTreeMap<(String, String), Value>| {
        check_release_tool_sets(
            repo,
            "HEAD",
            |version| records.get(version).cloned(),
            |tag, package| {
                packages
                    .get(&(tag.to_owned(), package.to_owned()))
                    .unwrap()
                    .clone()
            },
        )
    };

    assert_eq!(release_tags(repo, "HEAD").unwrap(), ["v0.3.0", "v0.3.1"]);
    assert_eq!(check(&records, &packages), Ok(()));

    let mut missing_record = records.clone();
    missing_record.remove("0.3.1");
    assert_eq!(
        check(&missing_record, &packages),
        Err("missing tool set for v0.3.1".to_owned())
    );

    let mut changed_record = records.clone();
    changed_record.insert(
        "0.3.1".to_owned(),
        Value::String("changed contract".to_owned()),
    );
    assert_eq!(
        check(&changed_record, &packages),
        Err("v0.3.1 plugin/.orbit-plugin: released tool contract changed".to_owned())
    );

    for package in ["plugin/.orbit-plugin", "plugin/orbit-codex/.orbit-plugin"] {
        let mut changed_package = packages.clone();
        changed_package.insert(
            ("v0.3.1".to_owned(), package.to_owned()),
            Value::String("changed package contract".to_owned()),
        );
        assert_eq!(
            check(&records, &changed_package),
            Err(format!("v0.3.1 {package}: released tool contract changed"))
        );
    }

    // A revision that no release tag reaches cannot prove the released contract.
    let untagged = git(&["commit-tree", &git(&["write-tree"]), "-m", "untagged"]);
    assert_eq!(
        check_release_tool_sets(
            repo,
            &untagged,
            |_| None,
            |_, _| unreachable!("no release tag reaches the untagged revision")
        ),
        Err("fetch complete release tag history".to_owned())
    );
}

// Release validation needs tags reachable from the checkout, including v0.3.0,
// and checks both packages independently. Source archives need no git data.
// The test is ignored, so a plain run reports it skipped rather than passed
// (STD-04 §R8). CI and the release build run it with `--ignored`, where a
// missing tag or a mismatch in either package fails.
#[test]
#[ignore = "tagged-package check did not run: `git fetch --tags`, then \
            `cargo test --locked -p scribe --test plugin \
            released_tool_sets_match_tagged_packages -- --ignored`"]
fn released_tool_sets_match_tagged_packages() {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    check_release_tool_sets(&repo, "HEAD", recorded_tool_set, |tag, package| {
        tagged_tool_set(&repo, tag, package)
    })
    .unwrap_or_else(|error| panic!("{error}"));
}

#[test]
fn the_observed_schema_change_requires_a_new_version() {
    let released = recorded_tool_set("0.3.0").unwrap();
    let changed = recorded_tool_set("0.3.1").unwrap();
    let mut reconstructed = changed.clone();
    reconstructed["declarations"]["memory-refresh-apply"]["input_schema"]["sha256"] =
        released["declarations"]["memory-refresh-apply"]["input_schema"]["sha256"].clone();
    assert_eq!(reconstructed, released, "the released contract is accepted");
    assert_ne!(
        changed, released,
        "the observed schema drift is rejected at 0.3.0"
    );
    assert_eq!(
        changed["declarations"]["memory-refresh-apply"]["input_schema"]["sha256"].as_str(),
        Some("0d4fb5c0e3acb1ea64a3dd230bafa4c4e1e5d8bc5eca5306bc41c87ed595ab8e"),
        "the new version records the changed schema"
    );
}

// A session model attempt runs up to its activity's 300-second wall clock
// (2_design.md §19.3.2). No enclosing timeout may cut one short: each
// worker that runs a session model activity leaves start-up headroom over
// it, and the session-pass routine covers the job's loop gate plus one
// window that uses every step at its limit, which includes three model
// attempts (first crew, alternate crew after a timeout, and correction).
// The weekly profile job nests the same way, down to its routine, with two
// model attempts (the answer and its correction).
#[test]
fn session_model_budgets_nest_without_truncating_an_attempt() {
    const HEADROOM: u64 = 60;
    let wall_clock = |name: &str| {
        yaml(&format!("activities/{name}.yaml"))["spec"]["wall_clock_timeout_seconds"]
            .as_u64()
            .expect("an activity wall clock")
    };
    let model = [
        (
            "activity:scribe_session_distill",
            wall_clock("session_distill"),
        ),
        (
            "activity:scribe_session_header_compress",
            wall_clock("session_header_compress"),
        ),
        (
            "activity:scribe_profile_refresh",
            wall_clock("profile_refresh"),
        ),
    ];
    for (target, wall) in &model {
        assert_eq!(*wall, 300, "{target}");
    }
    for (job, group, model_steps) in [
        ("jobs/session_pass.yaml", "windows", 4),
        ("jobs/session_catalog.yaml", "windows", 4),
        ("jobs/memory_refresh.yaml", "rebuild", 2),
    ] {
        let definition = yaml(job);
        let steps = definition["spec"]["steps"].as_sequence().expect("steps");
        let windows = steps
            .iter()
            .find(|step| step["id"].as_str() == Some(group))
            .unwrap_or_else(|| panic!("{job}: the {group} loop"));
        let mut iteration = 0;
        let mut attempts = 0;
        for step in windows["loop"]["steps"].as_sequence().expect("loop steps") {
            let worker = &step["fan_out"]["worker"];
            let runs = if worker.is_mapping() { worker } else { step };
            let timeout = runs["timeout_seconds"]
                .as_u64()
                .unwrap_or_else(|| panic!("{job}: {:?} has a timeout", step["id"]));
            if let Some((_, wall)) = model
                .iter()
                .find(|(target, _)| runs["target"].as_str() == Some(target))
            {
                assert!(
                    timeout >= wall + HEADROOM,
                    "{job}: {:?} gives a {wall}-second attempt only {timeout} seconds",
                    step["id"]
                );
                attempts += 1;
            }
            iteration += timeout;
        }
        assert_eq!(attempts, model_steps, "{job}: model steps");
        let gate = || -> u64 {
            windows["loop"]["timeout_seconds"]
                .as_str()
                .expect("the loop gate")
                .parse()
                .expect("seconds")
        };
        let routine = |name: &str| {
            yaml(&format!("routines/{name}.yaml"))["policy"]["timeout_minutes"]
                .as_u64()
                .expect("the routine timeout")
        };
        if job == "jobs/memory_refresh.yaml" {
            // One iteration, so the gate is the time of the whole group.
            let gate = gate();
            assert!(
                gate >= iteration,
                "{job}: the group's {gate} seconds do not cover {iteration} seconds of steps"
            );
            let before: u64 = steps
                .iter()
                .filter_map(|step| step["timeout_seconds"].as_u64())
                .sum();
            let routine = routine("memory_refresh");
            assert!(
                routine * 60 >= before + gate,
                "the routine's {routine} minutes do not cover {before} seconds of steps and \
                 the {gate}-second group"
            );
        }
        if job == "jobs/session_pass.yaml" {
            let gate = gate();
            let routine = routine("session_pass");
            assert!(
                routine * 60 >= gate + iteration,
                "the routine's {routine} minutes do not cover the {gate}-second gate and a \
                 {iteration}-second window"
            );
        }
    }
}

// Both packages ship transcripts bound to their provider (ORB-37507): an
// upgrade that sets nothing turns the binding on, with a crew for Claude
// Code and Codex and none for Antigravity, and each setting is in the
// package's config schema; and every window model call carries the provider
// Orbit holds its crew to (ORB-37997).
#[test]
fn both_packages_default_to_provider_bound_session_crews() {
    for package in ["plugin/.orbit-plugin", "plugin/orbit-codex/.orbit-plugin"] {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(package);
        let manifest: Value =
            yaml_serde::from_str(&std::fs::read_to_string(dir.join("plugin.yaml")).unwrap())
                .unwrap();
        let defaults = &manifest["spec"]["config"]["defaults"];
        assert_eq!(
            defaults["session_provider_only"].as_bool(),
            Some(true),
            "{package}"
        );
        for (key, crew) in [
            ("session_claude_code_crew", "haiku"),
            ("session_codex_crew", "luna"),
            ("session_antigravity_crew", ""),
        ] {
            assert_eq!(defaults[key].as_str(), Some(crew), "{package}: {key}");
        }
        let schema: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join("schemas/config.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(
            schema["properties"]["session_provider_only"]["type"], "boolean",
            "{package}"
        );
        for key in [
            "session_claude_code_crew",
            "session_codex_crew",
            "session_antigravity_crew",
        ] {
            assert_eq!(
                schema["properties"][key]["type"], "string",
                "{package}: {key}"
            );
        }
        // Every model activity of a session window names the provider
        // prepare bound it to, which Orbit checks the resolved crew against
        // before launch (ORB-37945), and each activity declares the key.
        let read = |relative: &str| -> Value {
            yaml_serde::from_str(&std::fs::read_to_string(dir.join(relative)).unwrap()).unwrap()
        };
        for activity in ["session_distill", "session_header_compress"] {
            let input = &read(&format!("activities/{activity}.yaml"))["spec"]["input_schema_json"];
            assert!(
                input["properties"]["required_provider"].is_mapping(),
                "{package}: {activity} does not declare required_provider"
            );
        }
        for job in ["jobs/session_pass.yaml", "jobs/session_catalog.yaml"] {
            let definition = read(job);
            let windows = definition["spec"]["steps"]
                .as_sequence()
                .expect("steps")
                .iter()
                .find(|step| step["id"].as_str() == Some("windows"))
                .expect("the windows loop");
            let mut model = 0;
            for step in windows["loop"]["steps"].as_sequence().expect("loop steps") {
                let worker = &step["fan_out"]["worker"];
                let runs = if worker.is_mapping() { worker } else { step };
                if !matches!(
                    runs["target"].as_str(),
                    Some("activity:scribe_session_distill")
                        | Some("activity:scribe_session_header_compress")
                ) {
                    continue;
                }
                model += 1;
                assert_eq!(
                    runs["default_input"]["required_provider"].as_str(),
                    Some("{{ steps.prepare.output.session_required_provider }}"),
                    "{package} {job}: {:?}",
                    step["id"]
                );
            }
            assert_eq!(model, 4, "{package} {job}: model steps");
        }
    }
}

/// Scribe's own worker gives the model the instructions the Orbit activity
/// gives it, from the first line that is about the request. Only what
/// names Orbit's response envelope is left out: the worker asks for the
/// answer through the provider's own schema flag.
#[test]
fn the_workers_instructions_are_the_activities_instructions() {
    let flat = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    for (activity, worker, envelope) in [
        (
            "session_distill",
            "session",
            " Return one Orbit response envelope with the session answer as result.",
        ),
        (
            "session_header_compress",
            "header",
            "a single Orbit response envelope with result containing ",
        ),
    ] {
        let definition = yaml(&format!("activities/{activity}.yaml"));
        let instruction = flat(definition["spec"]["instruction"].as_str().unwrap());
        let about_the_request = instruction
            .find("Apply request.instructions when supplied")
            .unwrap();
        let orbits = &instruction[about_the_request..];
        assert_eq!(orbits.matches(envelope).count(), 1, "{activity}");
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../scribe-core/src/app/work/prompt")
            .join(format!("{worker}.txt"));
        let own = flat(&std::fs::read_to_string(path).unwrap());
        assert_eq!(own, orbits.replacen(envelope, "", 1), "{activity}");
        assert!(!own.contains("Orbit") && !own.contains("envelope"), "{own}");
    }
}
