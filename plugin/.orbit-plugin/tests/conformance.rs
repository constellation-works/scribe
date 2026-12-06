//! The plugin manifest's surface contract (2_design.md §1), compiled into
//! `crates/scribe/tests/plugin.rs` and run by `cargo test`: no tool is
//! advertised to agents over MCP, and the routine tools are mutating and
//! not agent-callable. `orbit plugin test` runs the YAML goldens beside
//! this file.

use std::path::PathBuf;
use yaml_serde::Value;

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
        .filter(|t| field(t, "mcp_scope").unwrap_or("workspace") != "none")
        .map(|t| field(t, "name").expect("a tool has a name"))
        .collect();
    assert_eq!(advertised, Vec::<&str>::new());
}

#[test]
fn the_routine_tools_are_not_agent_callable() {
    let manifest = manifest();
    assert_eq!(manifest["metadata"]["name"].as_str(), Some("scribe"));
    for tool in tools(&manifest) {
        let name = field(tool, "name").expect("a tool has a name");
        let kind = if name == "group-close-prepare" {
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

// The schema and example are part of the instruction itself: Orbit does not
// pass output_schema_json to the model. Keep them tied to both that schema
// and the Rust answer types used at the apply boundary.
#[test]
fn model_answer_contracts_match_the_apply_types() {
    use scribe_core::apps::memory::ApplyRefreshRequest;
    use scribe_core::apps::session::{ActivityAnswer, ApplyInput};
    use scribe_core::models::{ProfileAnswer, SessionAnswer, SessionHeader};

    for name in [
        "session_distill",
        "session_header_compress",
        "group_summarize",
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
                let ActivityAnswer::FanIn(results) = parsed else {
                    panic!("a fan-in is a list");
                };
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
                let ActivityAnswer::FanIn(results) = parsed else {
                    panic!("a fan-in is a list");
                };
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
            "group_summarize" => assert!(example["summary"].is_string()),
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
    if let Some(choices) = schema.get("anyOf").and_then(|v| v.as_array()) {
        let selected = choices
            .iter()
            .find(|s| s["type"] == if example.is_null() { "null" } else { "object" })
            .unwrap();
        assert_contract_fields(selected, example);
    } else if let Some(properties) = schema.get("properties").and_then(|v| v.as_object()) {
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
        .map(|v| v.as_str().expect("a path"))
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
            .find(|j| j["metadata"]["name"].as_str() == Some(job_name))
            .unwrap_or_else(|| panic!("{name}: no job {job_name}"));
        let steps = job["spec"]["steps"].as_sequence().expect("steps");
        if job_name == "scribe-memory-refresh" {
            saw_memory_refresh = true;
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
                        step["timeout_seconds"].as_u64().is_some_and(|t| t > 0),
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
    assert_eq!(single_step_tools, ["scribe.consistency-scan"]);
}

#[test]
fn no_tool_settles_a_proposal_or_changes_an_entry_by_id() {
    // Settling is Daniel's, typed in a prompt (#scribe approve|reject|
    // retire|forget): the tools are the routine and workflow tools only,
    // and the no-arg tools take no input.
    let manifest = manifest();
    let names: Vec<&str> = tools(&manifest)
        .into_iter()
        .map(|t| field(t, "name").expect("a tool has a name"))
        .collect();
    assert_eq!(
        names,
        [
            "session-pass-prepare",
            "session-pass-apply",
            "session-pass-fail",
            "session-catalog-begin",
            "session-rebuild-prepare",
            "session-rebuild-apply",
            "session-rebuild-finish",
            "consistency-scan",
            "memory-refresh-prepare",
            "memory-refresh-apply",
            "group-close-prepare",
            "group-close-apply"
        ]
    );
    let empty = yaml("schemas/empty.input.json");
    assert_eq!(empty["additionalProperties"].as_bool(), Some(false));
    assert!(empty.get("properties").is_none());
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
        .map(|v| v.as_str().unwrap())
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
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(files, ["{{config.codex_installation_id}}"]);
    assert!(
        base["spec"]["permissions"]["fs"]
            .get("write_files")
            .is_none()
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
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(reads.contains(&"{{config.antigravity_home}}"));
    let writes: Vec<_> = codex["spec"]["permissions"]["fs"]["write"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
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
        .map(|t| field(t, "name").expect("a tool has a name").to_owned())
        .collect()
}

/// The manifest's tool contract as the record `plugin/orbit-tool-sets.yaml`
/// keeps it per version: the tools it declares and the tools its definitions
/// call (the declared names are bare; the calls carry the `scribe.` prefix).
fn current_tool_set() -> Value {
    let mut names = manifest_tool_names();
    names.sort();
    let mut set = yaml_serde::Mapping::new();
    set.insert("tools".into(), serde_names(&names));
    let mut definitions = yaml_serde::Mapping::new();
    for (path, calls) in definition_tool_calls() {
        definitions.insert(path.into(), serde_names(&calls));
    }
    set.insert("definitions".into(), Value::Mapping(definitions));
    Value::Mapping(set)
}

fn serde_names(names: &[String]) -> Value {
    Value::Sequence(names.iter().map(|n| Value::String(n.clone())).collect())
}

// An installed plugin carries the manifest of the version it was installed
// from, and Orbit only sees it as stale when the version moves. The binary
// updates apart from the plugin, so a tool set that changes under an
// unchanged version leaves installed routines calling tools the binary no
// longer serves (ORB-32662). `plugin/orbit-tool-sets.yaml` records the tool
// set of every version; the current one must match its record.
#[test]
fn the_tool_set_changes_only_with_a_manifest_version_bump() {
    let manifest = manifest();
    let version = manifest["metadata"]["version"]
        .as_str()
        .expect("metadata.version");
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugin/orbit-tool-sets.yaml");
    let record: Value =
        yaml_serde::from_str(&std::fs::read_to_string(&path).expect("read orbit-tool-sets.yaml"))
            .expect("orbit-tool-sets.yaml is YAML");
    let current = current_tool_set();
    let current_text = yaml_serde::to_string(&current).expect("serialize the tool set");
    let Some(recorded) = record["versions"].get(version) else {
        panic!(
            "plugin version {version} has no entry in plugin/orbit-tool-sets.yaml. \
             Record its tool set under versions.\"{version}\":\n{current_text}"
        );
    };
    assert_eq!(
        recorded, &current,
        "the manifest's tools or its jobs' tool names changed under version {version}. \
         An installed plugin of that version would call tools this binary no longer \
         serves. Bump metadata.version in plugin/.orbit-plugin/plugin.yaml (every shipped \
         version moves with it, RELEASING.md step 3) and record the new tool set under \
         the new version in plugin/orbit-tool-sets.yaml:\n{current_text}"
    );
}
