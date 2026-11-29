use serde::Deserialize;

use crate::provider::{HookInput, Usage};
use crate::state::Window;
use crate::util::f64_to_bp;

#[derive(Deserialize)]
struct ToolEnvelope {
    #[serde(default)]
    tool_name: Option<String>,
    #[serde(default)]
    tool_input: Option<ToolPayload>,
}

#[derive(Deserialize)]
struct ToolPayload {
    #[serde(default)]
    command: Option<String>,
}

#[derive(Deserialize)]
struct PromptInput {
    #[serde(default)]
    prompt: Option<String>,
}

#[derive(Deserialize)]
struct Input {
    #[serde(default)]
    model: Option<Model>,
    #[serde(default)]
    context_window: Option<ContextWindow>,
    #[serde(default)]
    rate_limits: Option<RateLimits>,
}

#[derive(Deserialize)]
struct Model {
    #[serde(default)]
    display_name: Option<String>,
}

#[derive(Deserialize)]
struct ContextWindow {
    #[serde(default)]
    used_percentage: Option<f64>,
}

#[derive(Deserialize)]
struct RateLimits {
    #[serde(default)]
    five_hour: Option<RateWindow>,
    #[serde(default)]
    seven_day: Option<RateWindow>,
}

#[derive(Deserialize)]
struct RateWindow {
    #[serde(default)]
    used_percentage: Option<f64>,
    #[serde(default)]
    resets_at: Option<f64>,
}

pub(super) fn parse_statusline(raw: &str) -> Result<Usage, ()> {
    let input: Input = serde_json::from_str(raw).map_err(|_| ())?;
    let model = input
        .model
        .and_then(|value| value.display_name)
        .filter(|value| !value.trim().is_empty());
    let ctx_bp = input
        .context_window
        .and_then(|value| value.used_percentage)
        .and_then(f64_to_bp);
    let five = input
        .rate_limits
        .as_ref()
        .and_then(|limits| limits.five_hour.as_ref())
        .and_then(to_window);
    let week = input
        .rate_limits
        .as_ref()
        .and_then(|limits| limits.seven_day.as_ref())
        .and_then(to_window);
    Ok(Usage {
        model,
        ctx_bp,
        five,
        week,
        group: None,
    })
}

fn to_window(window: &RateWindow) -> Option<Window> {
    let used_bp = f64_to_bp(window.used_percentage?)?;
    let resets_at = window
        .resets_at
        .filter(|value| value.is_finite() && *value > 0.0)
        .map(|value| value as i64);
    Some(Window { used_bp, resets_at })
}

pub(super) fn parse_pretool(raw: &str) -> HookInput {
    let Ok(envelope) = serde_json::from_str::<ToolEnvelope>(raw) else {
        return HookInput::default();
    };
    let command = if envelope.tool_name.as_deref() == Some("Bash") {
        envelope.tool_input.and_then(|payload| payload.command)
    } else {
        None
    };
    HookInput {
        command,
        ..HookInput::default()
    }
}

pub(super) fn parse_prompt(raw: &str) -> HookInput {
    let prompt = serde_json::from_str::<PromptInput>(raw)
        .ok()
        .and_then(|input| input.prompt);
    HookInput {
        prompt,
        ..HookInput::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_missing_windows() {
        let usage = parse_statusline(r#"{"model":{"display_name":"Sonnet"}}"#).unwrap();
        assert_eq!(usage.model.as_deref(), Some("Sonnet"));
        assert!(usage.five.is_none());
        assert!(usage.week.is_none());
    }

    #[test]
    fn reads_float_percentages_and_epochs() {
        let usage = parse_statusline(
            r#"{"rate_limits":{"seven_day":{"used_percentage":45.5,"resets_at":1796094000}}}"#,
        )
        .unwrap();
        let week = usage.week.unwrap();
        assert_eq!(week.used_bp, 4_550);
        assert_eq!(week.resets_at, Some(1_796_094_000));
    }

    #[test]
    fn reads_bash_commands_for_the_borrow_exemption() {
        let input = parse_pretool(
            r#"{"tool_name":"Bash","tool_input":{"command":"~/.claude/headroom/headroom borrow 20"}}"#,
        );
        assert_eq!(
            input.command.as_deref(),
            Some("~/.claude/headroom/headroom borrow 20")
        );
        assert!(input.group.is_none());
    }

    #[test]
    fn ignores_commands_from_other_tools() {
        let input = parse_pretool(
            r#"{"tool_name":"Read","tool_input":{"command":"~/.claude/headroom/headroom borrow 20"}}"#,
        );
        assert!(input.command.is_none());
    }

    #[test]
    fn reads_prompt_text() {
        let input = parse_prompt(r#"{"prompt":"/usage"}"#);
        assert_eq!(input.prompt.as_deref(), Some("/usage"));
    }
}
