//! Transcript and model transport identities. Missing stored identity means
//! Claude Code for compatibility with stores predating Codex support.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Supported transcript providers, some of which also offer a CLI model transport.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Provider {
    /// Claude Code transcripts and the Claude CLI.
    #[default]
    #[serde(rename = "claude-code")]
    ClaudeCode,
    /// Codex desktop transcripts and the Codex CLI.
    #[serde(rename = "codex")]
    Codex,
    /// Antigravity CLI and IDE transcripts.
    #[serde(rename = "antigravity")]
    Antigravity,
}

impl Provider {
    /// All supported transcript providers.
    pub const ALL: [Self; 3] = [Self::ClaudeCode, Self::Codex, Self::Antigravity];

    /// Stable persisted spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
        }
    }
}

impl fmt::Display for Provider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Provider {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "claude-code" => Ok(Self::ClaudeCode),
            "codex" => Ok(Self::Codex),
            "antigravity" => Ok(Self::Antigravity),
            _ => Err(String::from(
                "provider must be claude-code, codex or antigravity",
            )),
        }
    }
}
