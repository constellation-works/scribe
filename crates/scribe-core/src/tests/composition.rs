use std::path::{Path, PathBuf};

use crate::composition::{Context, Env as AppEnv, codex_home_dir, resolve_root, transcripts_dir};
use crate::runtime::error::CommandError as CliError;
use crate::store::SignInFile;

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

/// The one guard that keeps a worker's sign-in out of a context's debug
/// output (STD-04 R25): no command prints a context, so nothing at the
/// public boundary would show its loss. The redactor built from the same
/// context masks the value wherever it stands.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test stages an invented sign-in in a temporary directory"
)]
fn a_context_that_masks_a_sign_in_never_shows_it() {
    use std::os::unix::fs::PermissionsExt as _;

    let token = "an-invented-sign-in-of-no-known-form-0123456789";
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap().join("root");
    let file = root.join("sign-in/claude-code");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    for folder in [root.as_path(), file.parent().unwrap()] {
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    std::fs::write(&file, format!("{token}\n")).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    let ctx = Context::at(root, None);
    let Ok(SignInFile::Ready(sign_in)) = ctx.store().claude_sign_in() else {
        panic!("the staged sign-in is not ready");
    };
    ctx.mask_also("CLAUDE_CODE_OAUTH_TOKEN", &sign_in);

    for shown in [format!("{ctx:?}"), format!("{:?}", ctx.clone())] {
        assert!(!shown.contains(token), "{shown}");
        assert!(shown.contains("OwnSignIn(set)"), "{shown}");
    }
    let masked = ctx
        .redactor(&crate::Config::default())
        .unwrap()
        .mask(&format!("key{token} and t%3D{token}&next"));
    assert_eq!(
        masked,
        "key[redacted:CLAUDE_CODE_OAUTH_TOKEN] and t%3D[redacted:CLAUDE_CODE_OAUTH_TOKEN]&next"
    );
}
