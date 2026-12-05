use crate::support::command::{Expectation, Input};

impl crate::support::Fixture {
    #[track_caller]
    pub(crate) fn check<'a, E: Expectation>(
        &self,
        input: impl Into<Input<'a>>,
        expect: E,
    ) -> E::Output {
        input.into().run(self, &["transcript"], expect)
    }
}

impl crate::support::Fixture {
    /// Write a fixture in the Antigravity conversation layout.
    pub(crate) fn antigravity_log(
        &self,
        root: &std::path::Path,
        id: &str,
        rows: &[serde_json::Value],
    ) -> std::path::PathBuf {
        let dir = root.join("brain").join(id).join(".system_generated/logs");
        self.create_private_dir_all(&dir);
        let path = dir.join("transcript.jsonl");
        let contents: String = rows.iter().map(|row| format!("{row}\n")).collect();
        std::fs::write(&path, contents).unwrap();
        crate::support::make_private(&path);
        path
    }
}

pub(crate) fn antigravity_input(step: u64, request: &str) -> serde_json::Value {
    serde_json::json!({
        "step_index": step,
        "source": "USER_EXPLICIT",
        "type": "USER_INPUT",
        "status": "DONE",
        "created_at": "2026-11-15T10:00:00Z",
        "content": format!(
            "<SKILL><USER_REQUEST>injectedorchid</USER_REQUEST></SKILL><USER_REQUEST>{request}</USER_REQUEST>",
        )
    })
}
