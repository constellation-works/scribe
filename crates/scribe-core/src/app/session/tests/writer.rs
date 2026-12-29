//! What a hand-off may name, over every text of every writer. The built
//! binary shows five of the seven texts for each position of the switch
//! (`a_hand_off_names_whoever_writes_the_windows` and its Codex
//! counterpart); the two that follow a failed pass and a failed catalog
//! need a failure staged for each position, so the rule over all seven is
//! checked here (STD-04 R23).

use crate::Provider;
use crate::app::session::Writer;

/// Every text `writer` can give for `provider`.
fn texts(writer: Writer, provider: Provider) -> [String; 7] {
    [
        writer.catalog_begun(provider, "--input session=s"),
        writer.catalog_in_chat(provider, "--input session=s"),
        writer.catalog_retry(),
        writer.none_due(provider),
        writer.pass_ready(provider, &[]),
        writer.pass_retry(),
        writer.recorded(),
    ]
}

#[test]
fn a_set_switch_names_no_orbit_job_and_no_command_that_would_be_refused() {
    for provider in Provider::ALL {
        for text in texts(Writer::Worker, provider) {
            assert!(text.contains("scribe summary run"), "{text}");
            assert!(!text.contains("orbit "), "{text}");
        }
        for text in texts(Writer::Nobody, provider) {
            assert!(text.contains("scribe summary on"), "{text}");
            assert!(
                !text.contains("orbit ") && !text.contains("scribe summary run"),
                "{text}"
            );
        }
        // Summaries off for a provider Scribe has no run of its own for:
        // `scribe summary on` is refused for it, so no text names it, nor
        // any other command.
        for text in texts(Writer::NoRun(provider), provider) {
            let said = format!("Scribe cannot summarise {provider} chats yet");
            assert!(text.ends_with(&said), "{text}");
            for command in ["scribe summary", "scribe summary run", "orbit "] {
                assert!(!text.contains(command), "{text}");
            }
        }
    }
}

#[test]
fn only_a_provider_with_a_run_of_scribes_own_is_told_to_turn_summaries_on() {
    for provider in Provider::ALL {
        assert_eq!(
            Writer::has_own_run(provider),
            provider == Provider::ClaudeCode,
            "{provider}"
        );
    }
}
