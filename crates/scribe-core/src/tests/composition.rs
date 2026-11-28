use crate::composition::{Env as AppEnv, resolve_root, transcripts_dir};
use crate::runtime::errors::CommandError as CliError;
use std::path::{Path, PathBuf};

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

#[test]
fn antigravity_model_adapter_is_refused_for_either_origin_or_transport() {
    use crate::composition::Context;
    use crate::{Config, Provider};

    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::at(dir.path().to_path_buf(), None);
    let mut config = Config::default();
    let no_transport = |ctx: &Context, config: &Config| {
        let err = ctx
            .models(config)
            .expect_err("no Antigravity model adapter");
        assert!(
            err.to_string()
                .contains("antigravity has no direct CLI model transport")
        );
    };
    no_transport(&ctx.with_provider(Provider::Antigravity), &config);
    config.models.provider = Provider::Antigravity;
    no_transport(&ctx, &config);
}
