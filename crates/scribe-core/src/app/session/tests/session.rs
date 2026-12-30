mod links {
    use scribe_store::fixture::{T0, session};
    use std::collections::{BTreeMap, BTreeSet};

    use crate::session::{
        LinkError, LinkType, SessionId, SessionLink, check_link, children, tree_order,
    };

    fn id(text: &str) -> SessionId {
        text.parse().unwrap()
    }

    fn link(kind: LinkType, to: &str) -> SessionLink {
        SessionLink {
            kind,
            session: id(to),
        }
    }

    #[test]
    fn a_link_to_an_unknown_session_itself_or_a_cycle_is_refused() {
        let known: BTreeSet<SessionId> = ["a", "b", "c"].into_iter().map(id).collect();
        // c spawned from b, b spawned from a.
        let graph: BTreeMap<SessionId, Vec<SessionLink>> = [
            (id("b"), vec![link(LinkType::SpawnedFrom, "a")]),
            (id("c"), vec![link(LinkType::SpawnedFrom, "b")]),
        ]
        .into_iter()
        .collect();
        let check = |child: &str, session_link: SessionLink| {
            check_link(&id(child), &session_link, &known, &graph)
        };
        assert_eq!(
            check("a", link(LinkType::SpawnedFrom, "zz")),
            Err(LinkError::UnknownSession(id("zz")))
        );
        assert_eq!(
            check("a", link(LinkType::Continues, "a")),
            Err(LinkError::SelfLink)
        );
        assert_eq!(
            check("a", link(LinkType::Continues, "c")),
            Err(LinkError::Cycle(id("c"))),
            "c leads back to a through b"
        );
        assert_eq!(
            check("c", link(LinkType::SpawnedFrom, "a")),
            Err(LinkError::Conflict(id("b"))),
            "one parent"
        );
        assert_eq!(
            check("c", link(LinkType::SpawnedFrom, "b")),
            Ok(false),
            "already"
        );
        assert_eq!(check("c", link(LinkType::Continues, "a")), Ok(true));
        for (err, code) in [
            (LinkError::UnknownSession(id("x")), "link_unknown_session"),
            (LinkError::SelfLink, "link_self"),
            (LinkError::Cycle(id("x")), "link_cycle"),
            (LinkError::Conflict(id("x")), "link_conflict"),
            (LinkError::NotCataloged, "link_session_off"),
        ] {
            assert_eq!(err.code(), code);
        }
    }

    #[test]
    fn children_are_derived_from_the_childrens_links_and_ordered_as_a_tree() {
        let parent = session("p", T0);
        let mut late = session("late", T0 + time::Duration::hours(2));
        late.links = vec![link(LinkType::SpawnedFrom, "p")];
        let mut early = session("early", T0 + time::Duration::hours(1));
        early.links = vec![link(LinkType::Continues, "p")];
        let mut grandchild = session("g", T0 + time::Duration::hours(3));
        grandchild.links = vec![link(LinkType::SpawnedFrom, "early")];
        let lone = session("lone", T0 + time::Duration::hours(4));
        let records = vec![
            parent.clone(),
            early.clone(),
            late.clone(),
            grandchild.clone(),
            lone,
        ];
        let derived = children(&records);
        let of_p: Vec<(&str, LinkType)> = derived[&id("p")]
            .iter()
            .map(|child| (child.session.as_str(), child.kind))
            .collect();
        assert_eq!(
            of_p,
            [
                ("early", LinkType::Continues),
                ("late", LinkType::SpawnedFrom)
            ]
        );
        assert_eq!(derived[&id("early")][0].session, id("g"));
        assert!(!derived.contains_key(&id("lone")));

        let order: Vec<(usize, &str)> = tree_order(&records)
            .into_iter()
            .map(|(depth, index)| (depth, records[index].id.as_str()))
            .collect();
        assert_eq!(
            order,
            [(0, "p"), (1, "early"), (2, "g"), (1, "late"), (0, "lone")]
        );
        // A child whose parent is not listed is a root.
        let order = tree_order(&records[2..]);
        assert_eq!(order.len(), 3);
        assert!(order.iter().all(|(depth, _)| *depth == 0));
    }
}

use scribe_store::fixture::T0;
use std::num::NonZeroU32;
use time::Duration;

use crate::session::{Cadence, SessionControl};

fn on(due: bool) -> SessionControl {
    SessionControl {
        provider: crate::Provider::ClaudeCode,
        on: true,
        since: Some(T0),
        due,
        final_pass: false,
        consecutive_failures: 0,
        retry_after: None,
        pending_links: Vec::new(),
        cataloged_by: None,
        catalog_project: None,
    }
}

fn cadence() -> Cadence {
    Cadence {
        every_minutes: NonZeroU32::new(20).unwrap(),
        every_turns: NonZeroU32::new(10).unwrap(),
    }
}

#[test]
fn a_pass_is_due_after_the_minutes_or_the_turns_and_never_when_off() {
    let other_cadence = cadence();
    let last = T0;
    assert!(!other_cadence.pass_due(&on(false), last, last + Duration::minutes(19), 9));
    assert!(other_cadence.pass_due(&on(false), last, last + Duration::minutes(20), 0));
    assert!(other_cadence.pass_due(&on(false), last, last + Duration::minutes(1), 10));
    assert!(
        other_cadence.pass_due(&on(true), last, last, 0),
        "a due pass stays due"
    );
    let off = SessionControl {
        provider: crate::Provider::ClaudeCode,
        on: false,
        ..on(true)
    };
    assert!(!other_cadence.pass_due(&off, last, last + Duration::hours(5), 99));
}

#[test]
fn the_default_cadence_is_twenty_minutes_or_ten_turns() {
    assert_eq!(Cadence::default(), cadence());
}
