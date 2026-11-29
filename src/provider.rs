use crate::state::Window;

mod claude;

/// The agent surface that supplies usage data and consumes hook decisions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Claude,
}

/// Provider-neutral reading of one status-line payload.
#[derive(Clone, Debug, Default)]
pub struct Usage {
    pub model: Option<String>,
    pub ctx_bp: Option<i64>,
    pub five: Option<Window>,
    pub week: Option<Window>,
}

impl Provider {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "claude" | "claude-code" => Some(Self::Claude),
            _ => None,
        }
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        "claude"
    }

    #[must_use]
    pub const fn default_model(self) -> &'static str {
        "Claude"
    }

    pub fn parse_statusline(self, raw: &str, _now: u64) -> Result<Usage, ()> {
        match self {
            Self::Claude => claude::parse_statusline(raw),
        }
    }
}
