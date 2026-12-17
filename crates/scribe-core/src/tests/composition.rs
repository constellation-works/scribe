use std::path::{Path, PathBuf};

use crate::composition::{Env as AppEnv, codex_home_dir, resolve_root, transcripts_dir};
use crate::runtime::error::CommandError as CliError;

fn env(root: Option<&str>, home: Option<&str>) -> AppEnv {
    AppEnv {
        root: root.map(Into::into),
        home: home.map(Into::into),
        claude_config_dir: None,
        codex_home: None,
        claude_entrypoint: None,
        ..Default::default()
    }
}

#[test]
fn the_flag_beats_the_environment_which_beats_home() {
    let all = env(Some("/from-env"), Some("/home/u"));
    assert_eq!(
        resolve_root(Some(Path::new("/from-flag")), &all).unwrap(),
        PathBuf::from("/from-flag")
    );
    assert_eq!(
        resolve_root(None, &all).unwrap(),
        PathBuf::from("/from-env")
    );
    assert_eq!(
        resolve_root(None, &env(None, Some("/home/u"))).unwrap(),
        PathBuf::from("/home/u/.scribe")
    );
}

#[test]
fn empty_variables_count_as_unset() {
    assert_eq!(
        resolve_root(None, &env(Some(""), Some("/home/u"))).unwrap(),
        PathBuf::from("/home/u/.scribe")
    );
    assert!(matches!(
        resolve_root(None, &env(Some(""), Some(""))),
        Err(CliError::NoDataDir)
    ));
}

#[test]
fn transcripts_are_under_claude_config_dir_else_home() {
    let mut both = env(None, Some("/home/u"));
    assert_eq!(
        transcripts_dir(&both),
        Some(PathBuf::from("/home/u/.claude/projects"))
    );
    both.claude_config_dir = Some("/elsewhere/claude".into());
    assert_eq!(
        transcripts_dir(&both),
        Some(PathBuf::from("/elsewhere/claude/projects"))
    );
    both.claude_config_dir = Some("".into());
    assert_eq!(
        transcripts_dir(&both),
        Some(PathBuf::from("/home/u/.claude/projects")),
        "empty counts as unset"
    );
    assert_eq!(transcripts_dir(&env(None, None)), None);
}

#[test]
fn codex_home_is_codex_home_else_home_dot_codex() {
    let mut both = env(None, Some("/home/u"));
    both.codex_home = Some("/elsewhere/codex".into());
    assert_eq!(
        codex_home_dir(&both),
        Some(PathBuf::from("/elsewhere/codex"))
    );
    both.codex_home = Some("".into());
    assert_eq!(
        codex_home_dir(&both),
        Some(PathBuf::from("/home/u/.codex")),
        "empty counts as unset"
    );
    assert_eq!(codex_home_dir(&env(None, None)), None);
    assert_eq!(
        codex_home_dir(&env(None, Some(""))),
        None,
        "empty counts as unset"
    );
    let mut neither = env(None, Some(""));
    neither.codex_home = Some("".into());
    assert_eq!(codex_home_dir(&neither), None);
}

#[test]
fn codex_transcript_roots_ignore_empty_home_and_codex_home() {
    use crate::Provider;
    use crate::composition::Context;

    let dir = tempfile::tempdir().unwrap();
    let fallback = Context::resolve(
        Some(dir.path()),
        &AppEnv {
            home: Some("/home/u".into()),
            codex_home: Some("".into()),
            ..Default::default()
        },
    )
    .unwrap()
    .with_provider(Provider::Codex);
    assert_eq!(
        fallback.transcript_roots(),
        [
            Path::new("/home/u/.codex/sessions"),
            Path::new("/home/u/.codex/archived_sessions")
        ]
    );
    let unset = Context::resolve(
        Some(dir.path()),
        &AppEnv {
            home: Some("".into()),
            ..Default::default()
        },
    )
    .unwrap()
    .with_provider(Provider::Codex);
    assert!(unset.transcript_roots().is_empty());
}

#[test]
fn antigravity_root_override_replaces_resolved_roots_including_when_unset() {
    use crate::Provider;
    use crate::composition::{Context, caller_env};

    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("configured");
    let resolved = Context::resolve(
        Some(dir.path()),
        &AppEnv {
            antigravity_app_data_dir: Some(state.clone().into_os_string()),
            ..Default::default()
        },
    )
    .unwrap()
    .with_provider(Provider::Antigravity);
    assert_eq!(resolved.transcript_roots(), [state.as_path()]);
    let plugin_home = dir.path().join("plugin-configured");
    assert_eq!(
        resolved
            .clone()
            .with_antigravity_home(Some(plugin_home.clone()))
            .transcript_roots(),
        [plugin_home.as_path()]
    );
    assert!(
        resolved
            .with_antigravity_home(None)
            .transcript_roots()
            .is_empty()
    );
    assert_eq!(
        caller_env(Provider::Antigravity).name_for(""),
        "ANTIGRAVITY_CONVERSATION_ID"
    );
}
