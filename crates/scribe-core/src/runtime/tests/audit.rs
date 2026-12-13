#[test]
fn only_the_hook_commands_are_audited_because_every_other_command_reads() {
    // STD-01 R31: a read writes nothing, not even an audit line.
    use crate::app::{entry, proposal, session, tag, transcript};
    use crate::{DateRange, Provider, SessionId};
    let provider = Provider::ClaudeCode;
    let id = |id: &str| id.parse::<SessionId>().unwrap();
    for (command, audit) in [
        (
            "entry list",
            entry::Command::List(Box::new(entry::ListInput {
                filter: crate::EntryFilter::default(),
                since: None,
                until: None,
                group: None,
                cue_project: None,
                provider,
            }))
            .audit(),
        ),
        (
            "entry show",
            entry::Command::Show(String::from("preferences-1")).audit(),
        ),
        (
            "session list",
            session::Command::List(Box::new(session::ListInput {
                filter: crate::SessionFilter::default(),
                since: None,
                until: None,
                group: None,
                provider,
            }))
            .audit(),
        ),
        (
            "session show",
            session::Command::Show {
                id: id("s-1"),
                segment: None,
            }
            .audit(),
        ),
        (
            "proposal list",
            proposal::Command::List(proposal::ListInput {
                filter: crate::ProposalFilter::default(),
                entry: None,
                since: None,
                until: None,
            })
            .audit(),
        ),
        ("tag list", tag::Command::List.audit()),
        (
            "transcript list",
            transcript::Command::List {
                provider,
                input: transcript::ListInput {
                    since: time::macros::date!(2026 - 10 - 01),
                    dates: DateRange::default(),
                    projects: &[],
                    min_turns: 20,
                    limit: None,
                },
            }
            .audit(),
        ),
        (
            "transcript show",
            transcript::Command::Show {
                provider,
                id: id("abcd"),
            }
            .audit(),
        ),
    ] {
        assert!(audit.is_none(), "{command}");
    }
}

#[test]
fn both_hook_commands_are_audited_under_their_command_path() {
    use crate::app::consistency;
    use crate::app::hook::{Event, HookEvent};
    use crate::app::session;
    use crate::{AuthorName, Provider, SessionId};
    let mut read_past = |_: Provider, _: &SessionId, _: &std::path::Path| Ok(None);
    let (id, author): (SessionId, AuthorName) =
        ("abcd".parse().unwrap(), "daniel".parse().unwrap());
    let catalog = session::Command::Catalog(session::CatalogInput {
        id: &id,
        author: &author,
        project: None,
        provider: Provider::ClaudeCode,
    });
    let scan = consistency::Command::Scan;
    use crate::runtime::audit::Mode;
    for (audit, path, mode) in [
        (
            Event::UserPromptSubmit {
                input: Ok(Vec::new()),
                read_past: &mut read_past,
            }
            .audit(),
            "hook user-prompt-submit",
            Mode::Hook,
        ),
        (Event::Stop(Ok(Vec::new())).audit(), "hook stop", Mode::Hook),
        (
            Event::Codex {
                event: HookEvent::Stop,
                input: Ok(Vec::new()),
                read_past: &mut read_past,
            }
            .audit(),
            "hook stop",
            Mode::Hook,
        ),
        (scan.audit(), "consistency scan", Mode::Items),
        (catalog.audit(), "session catalog", Mode::SessionStep),
    ] {
        assert_eq!(
            audit.map(|meta| (meta.command, meta.mode)),
            Some((path, mode))
        );
    }
}

#[test]
fn starts_are_visible_as_unknown_until_the_surface_settles_its_reply() {
    use crate::composition::{Context, after_output, execute};
    use crate::runtime::audit::{Audit, AuditMeta, AuditSubject, Audited, Line, Mode};
    use crate::runtime::error::CommandError;

    struct Written;
    impl Audited for Written {
        fn lines(&self) -> Vec<Line> {
            vec![Line::success(Some("entry-1".to_owned()))]
        }
    }
    for mode in [Mode::Single, Mode::Items] {
        let dir = crate::testing::private_tempdir();
        let ctx = Context::at(dir.path().to_owned(), None);
        let log = cw_app::AuditLog::new(dir.path());
        let read = || {
            let records = log.read(cw_app::Cap::bytes(8192)).unwrap();
            assert_eq!(records.len(), 1);
            records.into_iter().next().unwrap().unwrap()
        };
        let command = Audit {
            meta: AuditMeta {
                command: "entry update",
                mode,
            },
            subject: AuditSubject {
                target: Some("entry-1".to_owned()),
                author: None,
            },
        };
        after_output(|| {
            execute(&ctx, Some(command), |_| {
                if mode == Mode::Single {
                    assert_eq!(read().status, cw_app::Status::Unknown);
                }
                Ok::<_, CommandError>(Written)
            })
            .unwrap();
            let started = read();
            assert_eq!(started.status, cw_app::Status::Unknown);
            assert_eq!(started.target.as_deref(), Some("entry-1"));
        });
        assert_eq!(read().status, cw_app::Status::Success);
    }
}
