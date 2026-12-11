use cw_app::Env;
use cw_cli::{Format, Probe, Sink, Terminal};
use scribe_core::app::hook::HookReply;

use crate::output::hook::emit_antigravity;

fn reply(event: &'static str) -> HookReply {
    HookReply {
        event,
        message: None,
        context: None,
        block: None,
        outcomes: Vec::new(),
    }
}

/// What `emit_antigravity` printed for `reply`.
fn printed(reply: &HookReply) -> String {
    let terminal = Terminal::decide(
        &Env::from_vars([("NO_COLOR", "1")]),
        "scribe",
        Probe::piped(),
        Some(Format::Json),
    );
    let mut sink = Sink::new(terminal, Vec::new(), Vec::new());
    emit_antigravity(&mut sink, reply).unwrap();
    sink.finish().unwrap();
    String::from_utf8(sink.into_parts().0)
        .unwrap()
        .trim()
        .to_owned()
}

#[test]
fn system_messages_carry_no_metadata() {
    for event in ["SessionStart", "UserPromptSubmit"] {
        let mut hook = reply(event);
        hook.message = Some(String::from("for the user"));
        hook.context = Some(String::from("for the agent"));
        assert_eq!(
            printed(&hook),
            r#"{"injectSteps":[{"systemMessage":{"systemMessage":"for the agent"}}]}"#,
            "{event}"
        );
        hook.context = None;
        assert_eq!(printed(&hook), "{}", "{event}");
    }
}

#[test]
fn blocked_prompts_are_error_steps_that_terminate() {
    let mut hook = reply("UserPromptSubmit");
    hook.block = Some(String::from("scribe: on"));
    assert_eq!(
        printed(&hook),
        r#"{"injectSteps":[{"errorMessage":{"userMessage":"scribe: on"}}],"terminationBehavior":"terminate"}"#
    );
}

#[test]
fn stop_prints_only_a_continuation_never_inject_steps() {
    let mut hook = reply("Stop");
    hook.message = Some(String::from("a refusal"));
    assert_eq!(printed(&hook), "{}");
    hook.block = Some(String::from("a control answer"));
    assert_eq!(printed(&hook), "{}");
    hook.context = Some(String::from("record the markers"));
    assert_eq!(
        printed(&hook),
        r#"{"decision":"continue","reason":"record the markers"}"#
    );
}
