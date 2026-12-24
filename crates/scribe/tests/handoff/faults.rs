#[test]
fn a_refused_handoff_names_every_fault_known_at_once_and_help_shows_an_accepted_one() {
    let fx = Fixture::new();
    let tr = Transcript::new(&fx, OFF_SESSION);
    let request = "Write a handoff before we stop for today.";
    tr.write(&[("u-1", "user", request)]);
    let rel = format!("session:{OFF_SESSION}");
    let add = ["entry", "add", "--tag", "handoff", "--author", "opus"];
    let misordered = "## Next\nTests.\n## State\nDone.";
    let too_long = "x".repeat(3100);

    // (arguments after `add`, the code of the first fault, a part of each fault)
    let rows: [(&[&str], &str, &[&str]); 3] = [
        (
            &[misordered],
            "handoff_shape",
            &[
                "missing required heading(s): In flight",
                "out of order",
                "--related session:<id>",
                "--quote",
            ],
        ),
        (
            &[
                "--related",
                &rel,
                "--quote",
                "not what was typed",
                misordered,
            ],
            "handoff_shape",
            &["out of order", "not word for word"],
        ),
        (
            &["--related", &rel, &too_long],
            "handoff_too_long",
            &["3000", "missing required heading(s)", "--quote"],
        ),
    ];
    for (rest, expected, parts) in rows {
        let (code, message) = refused(&fx, &[&add[..], rest].concat());
        assert_eq!(code, expected, "{message}");
        for part in parts {
            assert!(message.contains(part), "{part}: {message}");
        }
    }

    // The help's example is a handoff the guard accepts.
    let help = fx.check(Cli(&["entry", "add", "--help"]), Text);
    let (_, after) = help.split_once("--quote '<their request>' '").expect(&help);
    let (body, _) = after.split_once('\'').expect(&help);
    fx.check(
        &[
            "add",
            "--tag",
            "handoff",
            "--author",
            "opus",
            "--related",
            &rel,
            "--quote",
            request,
            body,
        ],
        Success,
    );
}
