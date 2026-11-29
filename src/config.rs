use std::env;
use std::path::{Path, PathBuf};

use crate::provider::{Provider, QuotaGroup};
use crate::state::State;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FiveMode {
    Block,
    Wait,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorMode {
    None,
    Ansi16,
    Ansi256,
    TrueColor,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub provider: Provider,
    pub group: QuotaGroup,
    pub group_override: Option<QuotaGroup>,
    pub state: PathBuf,
    pub credit: PathBuf,
    pub(crate) headroom_home: PathBuf,
    pub(crate) state_explicit: bool,
    pub(crate) credit_explicit: bool,
    pub week_days: u32,
    pub stale_after: u64,
    pub five_limit_bp: i64,
    pub five_mode: FiveMode,
    pub reset_buffer: u64,
    pub max_sleep: u64,
    pub pacing: bool,
    pub block_prompts: bool,
    pub color: ColorMode,
    pub ascii: bool,
    pub bottom_margin: u32,
}

impl Config {
    pub fn from_env(provider: Provider) -> Self {
        Self::load(true, provider)
    }

    /// Hooks do not render anything, so skip colour/terminal detection and the
    /// bottom-margin environment reads on the per-tool-call path.
    pub fn for_hooks(provider: Provider) -> Self {
        Self::load(false, provider)
    }

    fn load(render: bool, provider: Provider) -> Self {
        let home = env::var_os("HOME")
            .or_else(|| env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let headroom_home = env::var_os("HEADROOM_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| default_home(&home, provider));
        let group_override = env::var("HEADROOM_QUOTA_GROUP")
            .ok()
            .and_then(|value| QuotaGroup::parse(&value));
        let group = group_override.unwrap_or_default();
        let state_explicit = env::var_os("HEADROOM_STATE").is_some();
        let credit_explicit = env::var_os("HEADROOM_CREDIT").is_some();
        let state = env::var_os("HEADROOM_STATE")
            .map(PathBuf::from)
            .unwrap_or_else(|| grouped_path(&headroom_home, provider, group, "state"));
        let credit = env::var_os("HEADROOM_CREDIT")
            .map(PathBuf::from)
            .unwrap_or_else(|| grouped_path(&headroom_home, provider, group, "credit.json"));

        let week_days = env_u64("HEADROOM_WEEK_DAYS", 7).clamp(1, 31) as u32;
        let stale_after = env_u64("HEADROOM_STALE_AFTER", 900);
        let five_limit_bp = env_bp("HEADROOM_FIVE_HOUR_LIMIT").unwrap_or(9_800);
        let five_mode = match env::var("HEADROOM_FIVE_HOUR_MODE")
            .unwrap_or_default()
            .as_str()
        {
            "wait" | "sleep" => FiveMode::Wait,
            _ => FiveMode::Block,
        };
        let reset_buffer = env_u64("HEADROOM_RESET_BUFFER", 60);
        let max_sleep = env_u64("HEADROOM_MAX_SLEEP", 19_800);
        let pacing = env_bool("HEADROOM_PACING", true);
        let block_prompts = env_bool("HEADROOM_BLOCK_PROMPTS", true);
        let (color, ascii, bottom_margin) = if render {
            let color = detect_color();
            let ascii = env_bool("HEADROOM_ASCII", false)
                || env::var("TERM").map(|t| t == "dumb").unwrap_or(false);
            let bottom_margin = env_u64("HEADROOM_BOTTOM_MARGIN", 1).min(3) as u32;
            (color, ascii, bottom_margin)
        } else {
            (ColorMode::None, false, 0)
        };

        Self {
            provider,
            group,
            group_override,
            state,
            credit,
            headroom_home,
            state_explicit,
            credit_explicit,
            week_days,
            stale_after,
            five_limit_bp,
            five_mode,
            reset_buffer,
            max_sleep,
            pacing,
            block_prompts,
            color,
            ascii,
            bottom_margin,
        }
    }

    /// Re-point an Antigravity config at one quota pool. Claude has a single
    /// pool, so its paths do not change.
    #[must_use]
    pub fn with_group(&self, group: QuotaGroup) -> Self {
        let mut config = self.clone();
        config.group = group;
        if !config.state_explicit {
            config.state = grouped_path(&config.headroom_home, config.provider, group, "state");
        }
        if !config.credit_explicit {
            config.credit =
                grouped_path(&config.headroom_home, config.provider, group, "credit.json");
        }
        config
    }

    /// Pick the Antigravity pool with the freshest snapshot. Commands without a
    /// model in their input (borrow, doctor, the panel) use this.
    #[must_use]
    pub fn with_active_group(&self) -> Self {
        if self.provider != Provider::Antigravity || self.state_explicit {
            return self.clone();
        }
        if let Some(group) = self.group_override {
            return self.with_group(group);
        }

        let mut best = self.group;
        let mut best_captured = 0;
        for group in [QuotaGroup::Gemini, QuotaGroup::ThirdParty] {
            let path = grouped_path(&self.headroom_home, self.provider, group, "state");
            let captured = State::load(&path).map_or(0, |state| state.captured_at);
            if captured > best_captured {
                best = group;
                best_captured = captured;
            }
        }
        self.with_group(best)
    }
}

fn default_home(home: &Path, provider: Provider) -> PathBuf {
    match provider {
        Provider::Claude => home.join(".claude").join("headroom"),
        Provider::Antigravity => home
            .join(".gemini")
            .join("antigravity-cli")
            .join("headroom"),
    }
}

fn grouped_path(base: &Path, provider: Provider, group: QuotaGroup, name: &str) -> PathBuf {
    match provider {
        Provider::Claude => base.join(name),
        Provider::Antigravity => base.join(group.dir()).join(name),
    }
}

pub fn pct_to_bp(raw: &str) -> Option<i64> {
    let v: f64 = raw.trim().parse().ok()?;
    if !v.is_finite() || v < 0.0 {
        return None;
    }
    Some((v * 100.0).round() as i64)
}

fn env_bp(name: &str) -> Option<i64> {
    env::var(name).ok().and_then(|v| pct_to_bp(&v))
}

fn env_u64(name: &str, default: u64) -> u64 {
    env::var(name)
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(default)
}

fn env_bool(name: &str, default: bool) -> bool {
    match env::var(name) {
        Ok(v) => !matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "off" | "false" | "no" | ""
        ),
        Err(_) => default,
    }
}

fn detect_color() -> ColorMode {
    if env::var_os("NO_COLOR")
        .map(|v| !v.is_empty())
        .unwrap_or(false)
    {
        return ColorMode::None;
    }

    match env::var("HEADROOM_COLOR")
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "off" | "never" | "0" | "false" | "no" => return ColorMode::None,
        "16" | "ansi16" => return ColorMode::Ansi16,
        "256" | "ansi256" => return ColorMode::Ansi256,
        "truecolor" | "24bit" => return ColorMode::TrueColor,
        _ => {}
    }

    if env::var("TERM").map(|t| t == "dumb").unwrap_or(false) {
        return ColorMode::None;
    }
    let colorterm = env::var("COLORTERM")
        .unwrap_or_default()
        .to_ascii_lowercase();
    if colorterm.contains("truecolor") || colorterm.contains("24bit") {
        return ColorMode::TrueColor;
    }
    let term = env::var("TERM").unwrap_or_default();
    if term.contains("256color") {
        ColorMode::Ansi256
    } else {
        ColorMode::Ansi16
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_percentages() {
        assert_eq!(pct_to_bp("45"), Some(4500));
        assert_eq!(pct_to_bp("14.29"), Some(1429));
        assert_eq!(pct_to_bp(" 0.5 "), Some(50));
        assert_eq!(pct_to_bp("-1"), None);
        assert_eq!(pct_to_bp("junk"), None);
    }
}
