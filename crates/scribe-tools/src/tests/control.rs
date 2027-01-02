use crate::control::{self, Switch};

#[test]
fn only_a_first_line_slash_scribe_is_a_command() {
    assert_eq!(control::parse("/scribe on"), Some(Switch::On));
    assert_eq!(control::parse("  /scribe OFF  \nmore"), Some(Switch::Off));
    assert_eq!(control::parse("/scribe status"), Some(Switch::Status));
    assert_eq!(control::parse("/scribe"), Some(Switch::Status));
    assert_eq!(control::parse("/scribe:scribe on"), Some(Switch::On));
    assert_eq!(
        control::parse("/scribe update now"),
        Some(Switch::Unknown(String::from("update now")))
    );
    for not in [
        "",
        "please /scribe on",
        "hello\n/scribe on",
        "/scribes on",
        "#scribe preferences: on",
    ] {
        assert_eq!(control::parse(not), None, "{not:?}");
    }
}

#[test]
fn link_commands_parse_with_a_target_and_an_optional_type() {
    use crate::control::{Switch, parse};
    use crate::session::{LinkType, SessionLink};
    let link = |kind, on| Switch::Link {
        link: SessionLink {
            kind,
            session: "s-1".parse().unwrap(),
        },
        on,
    };
    assert_eq!(
        parse("/scribe on --from s-1"),
        Some(link(LinkType::SpawnedFrom, true))
    );
    assert_eq!(
        parse("/scribe link s-1"),
        Some(link(LinkType::SpawnedFrom, false))
    );
    assert_eq!(
        parse("/scribe link s-1 --type continues"),
        Some(link(LinkType::Continues, false))
    );
    assert_eq!(
        parse("/scribe:scribe on --type continues --from s-1"),
        Some(link(LinkType::Continues, true))
    );
    for bad in [
        "/scribe link",
        "/scribe link a/b",
        "/scribe link s-1 s-2",
        "/scribe link s-1 --type related_to",
        "/scribe on --from",
        "/scribe on s-1",
    ] {
        assert!(matches!(parse(bad), Some(Switch::Unknown(_))), "{bad}");
    }
}

#[test]
fn group_add_names_a_slug_and_at_least_one_session() {
    let arg = "11111111-1111-4111-8111-111111111111";
    let body = "22222222-2222-4222-8222-222222222222";
    assert_eq!(
        control::parse(&format!("/scribe GROUP Add water {arg} {body}")),
        Some(Switch::GroupAdd {
            slug: "water".into(),
            sessions: vec![arg.parse().unwrap(), body.parse().unwrap()],
        })
    );
    // Two words after `group` is still the slug form, even when it reads "add".
    assert_eq!(
        control::parse("/scribe group add"),
        Some(Switch::Group("add".into()))
    );
    // No session, or an id that is not one: the usage reply, never a write.
    for line in ["/scribe group add water", "/scribe group add water a/b"] {
        assert!(
            matches!(control::parse(line), Some(Switch::Unknown(_))),
            "{line}"
        );
    }
}

#[test]
fn antigravity_skill_mentions_normalize_only_valid_single_line_controls() {
    for prefix in ["@[/scribe]", "@[/scribe:scribe]"] {
        for args in ["on", "off", "status", "on --from s-1", "continue h-1"] {
            for ending in ["", "\n", "\r\n"] {
                assert_eq!(
                    control::command_text(&format!("{prefix} {args}{ending}")),
                    format!("/scribe {args}")
                );
            }
        }
    }
    for input in [
        "@[/scribe] bogus",
        "@[/other] on",
        "@[/scribe] on\nextra",
        "@[/scribe] on\r\nextra",
        "@[/scribe] on\n\n",
        "@[/scribe] on\r",
        "\n@[/scribe] on",
        "\r\n@[/scribe] on",
    ] {
        assert_eq!(control::command_text(input), input, "{input:?}");
    }
}

#[test]
fn codex_skill_controls_accept_single_trailing_lf_or_crlf_and_reject_multiline() {
    for prefix in [
        "$scribe",
        "[$scribe](/installed/skills/scribe/SKILL.md)",
        "[$scribe:scribe](/installed/skills/scribe/SKILL.md)",
    ] {
        for args in ["on", "off", "status", "on --from s-1", "group demo"] {
            for ending in ["", "\n", "\r\n"] {
                assert_eq!(
                    control::command_text(&format!("{prefix} {args}{ending}")),
                    format!("/scribe {args}"),
                    "{prefix} {args}{ending:?}"
                );
            }
        }
    }
    for input in [
        "$scribe bogus",
        "$scribe on\nextra",
        "$scribe on\r\nextra",
        "[$scribe](/installed/skills/scribe/SKILL.md) on\nextra",
        "[$scribe](/installed/skills/scribe/SKILL.md) on\r\nextra",
        "\n$scribe on",
        "\r\n$scribe on",
        "\n[$scribe](/installed/skills/scribe/SKILL.md) on",
        "\r\n[$scribe](/installed/skills/scribe/SKILL.md) on",
        "$scribe on\n\n",
        "$scribe on\r",
        "[$scribe](/installed/skills/scribe/SKILL.md) on\n\n",
        "[$scribe](/installed/skills/other/SKILL.md) on\n",
    ] {
        assert_eq!(control::command_text(input), input, "{input:?}");
    }
}

#[test]
fn provider_scoped_control_classification_matches_each_providers_hook_rules() {
    use scribe_store::Provider;

    let cases = [
        ("/scribe status", true, true, true),
        ("/scribe status\n", true, true, true),
        (
            "/scribe status\n#scribe preferences: keep logs short",
            true,
            true,
            true,
        ),
        ("\n/scribe status\n", true, false, false),
        (
            "\n/scribe status\n#scribe preferences: keep logs short",
            true,
            false,
            false,
        ),
        ("$scribe on", true, true, false),
        ("$scribe on\n", true, true, false),
        ("$scribe on\r\n", true, true, false),
        ("\n$scribe on", true, false, false),
        ("@[/scribe] status", true, true, false),
        ("\n@[/scribe] status\n", true, false, false),
        ("hello\n/scribe off", false, false, false),
        ("\nhello\n/scribe off\n", false, false, false),
    ];

    for (input, antigravity, codex, claude) in cases {
        assert_eq!(
            control::is_control_for(Provider::Antigravity, input),
            antigravity,
            "antigravity: {input:?}"
        );
        assert_eq!(
            control::is_control_for(Provider::Codex, input),
            codex,
            "codex: {input:?}"
        );
        assert_eq!(
            control::is_control_for(Provider::ClaudeCode, input),
            claude,
            "claude: {input:?}"
        );
    }
}
