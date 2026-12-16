use crate::state::Window;

mod antigravity;
mod claude;

/// The agent surface that supplies usage data and consumes hook decisions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Claude,
    Antigravity,
}

/// Antigravity meters Gemini models and third-party (Claude/GPT) models in
/// separate windows with separate resets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QuotaGroup {
    #[default]
    Gemini,
    ThirdParty,
}

/// Provider-neutral reading of one hook payload.
#[derive(Clone, Debug, Default)]
pub struct HookInput {
    pub command: Option<String>,
    pub prompt: Option<String>,
    pub group: Option<QuotaGroup>,
}

/// Provider-neutral reading of one status-line payload.
#[derive(Clone, Debug, Default)]
pub struct Usage {
    pub model: Option<String>,
    pub ctx_bp: Option<i64>,
    pub five: Option<Window>,
    pub week: Option<Window>,
    pub group: Option<QuotaGroup>,
}

impl Provider {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "claude" | "claude-code" => Some(Self::Claude),
            "antigravity" | "agy" => Some(Self::Antigravity),
            _ => None,
        }
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Antigravity => "antigravity",
        }
    }

    #[must_use]
    pub const fn default_model(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::Antigravity => "Antigravity",
        }
    }

    pub fn parse_statusline(
        self,
        raw: &str,
        now: u64,
        group: Option<QuotaGroup>,
    ) -> Result<Usage, ()> {
        match self {
            Self::Claude => claude::parse_statusline(raw),
            Self::Antigravity => antigravity::parse_statusline(raw, now, group),
        }
    }

    pub fn parse_pretool(self, raw: &str) -> HookInput {
        match self {
            Self::Claude => claude::parse_pretool(raw),
            Self::Antigravity => antigravity::parse_pretool(raw),
        }
    }

    pub fn parse_prompt(self, raw: &str) -> HookInput {
        match self {
            Self::Claude => claude::parse_prompt(raw),
            Self::Antigravity => antigravity::parse_prompt(raw),
        }
    }
}

impl QuotaGroup {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "gemini" | "google" => Some(Self::Gemini),
            "3p" | "third-party" | "third_party" | "claude" | "gpt" => Some(Self::ThirdParty),
            _ => None,
        }
    }

    #[must_use]
    pub const fn dir(self) -> &'static str {
        match self {
            Self::Gemini => "gemini",
            Self::ThirdParty => "3p",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Gemini => "Gemini",
            Self::ThirdParty => "3P",
        }
    }

    #[must_use]
    pub fn for_model(model: &str) -> Self {
        let model = model.to_ascii_lowercase();
        if ["claude", "gpt", "openai", "anthropic"]
            .iter()
            .any(|name| model.contains(name))
        {
            Self::ThirdParty
        } else {
            Self::Gemini
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_provider_names() {
        assert_eq!(Provider::parse("claude"), Some(Provider::Claude));
        assert_eq!(Provider::parse("Antigravity"), Some(Provider::Antigravity));
        assert_eq!(Provider::parse("agy"), Some(Provider::Antigravity));
        assert_eq!(Provider::parse("gemini"), None);
    }

    #[test]
    fn maps_models_to_quota_groups() {
        assert_eq!(QuotaGroup::for_model("Gemini 4 Neon"), QuotaGroup::Gemini);
        assert_eq!(
            QuotaGroup::for_model("Claude Opus 5.5"),
            QuotaGroup::ThirdParty
        );
        assert_eq!(
            QuotaGroup::for_model("gpt-oss-120b"),
            QuotaGroup::ThirdParty
        );
    }
}
