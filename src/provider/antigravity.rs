use std::collections::BTreeMap;

use serde::Deserialize;

use crate::provider::{HookInput, QuotaGroup, Usage};
use crate::state::Window;
use crate::util::f64_to_bp;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HookPayload {
    #[serde(default)]
    tool_call: Option<ToolCall>,
    #[serde(default)]
    last_user_input: Option<String>,
    #[serde(default)]
    model_name: Option<String>,
}

#[derive(Deserialize)]
struct ToolCall {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    args: Option<ToolArgs>,
}

#[derive(Deserialize)]
struct ToolArgs {
    #[serde(default, rename = "CommandLine")]
    command_line: Option<String>,
    #[serde(default)]
    command: Option<String>,
}

#[derive(Deserialize)]
struct Input {
    #[serde(default)]
    model: Option<Model>,
    #[serde(default)]
    context_window: Option<ContextWindow>,
    #[serde(default)]
    quota: Option<BTreeMap<String, Bucket>>,
}

#[derive(Deserialize)]
struct Model {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    display_name: Option<String>,
}

#[derive(Deserialize)]
struct ContextWindow {
    #[serde(default)]
    used_percentage: Option<f64>,
}

#[derive(Deserialize)]
struct Bucket {
    #[serde(default)]
    remaining_fraction: Option<f64>,
    #[serde(default)]
    reset_in_seconds: Option<f64>,
    #[serde(default)]
    disabled: Option<bool>,
}

pub(super) fn parse_statusline(
    raw: &str,
    now: u64,
    group: Option<QuotaGroup>,
) -> Result<Usage, ()> {
    let input: Input = serde_json::from_str(raw).map_err(|_| ())?;
    let model = input
        .model
        .as_ref()
        .and_then(|value| value.display_name.clone().or_else(|| value.id.clone()))
        .filter(|value| !value.trim().is_empty());
    let model_key = input
        .model
        .as_ref()
        .and_then(|value| value.id.as_deref().or(value.display_name.as_deref()))
        .unwrap_or_default();
    let group = group.unwrap_or_else(|| QuotaGroup::for_model(model_key));
    let quota = input.quota.unwrap_or_default();
    let ctx_bp = input
        .context_window
        .and_then(|value| value.used_percentage)
        .and_then(f64_to_bp);

    Ok(Usage {
        model,
        ctx_bp,
        five: read_window(&quota, group, "5h", now),
        week: read_window(&quota, group, "weekly", now),
        group: Some(group),
    })
}

fn read_window(
    quota: &BTreeMap<String, Bucket>,
    group: QuotaGroup,
    window: &str,
    now: u64,
) -> Option<Window> {
    let bucket = quota.get(&format!("{}-{window}", group.dir()))?;
    if bucket.disabled == Some(true) {
        return None;
    }
    let remaining = bucket.remaining_fraction?;
    if !remaining.is_finite() {
        return None;
    }
    let used_bp = f64_to_bp((1.0 - remaining.clamp(0.0, 1.0)) * 100.0)?;
    let resets_at = bucket
        .reset_in_seconds
        .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
        .map(|seconds| now as i64 + seconds as i64);
    Some(Window { used_bp, resets_at })
}

pub(super) fn parse_pretool(raw: &str) -> HookInput {
    let Ok(payload) = serde_json::from_str::<HookPayload>(raw) else {
        return HookInput::default();
    };
    let group = payload.model_name.as_deref().map(QuotaGroup::for_model);
    let command = payload.tool_call.and_then(|call| {
        if call.name.as_deref() != Some("run_command") {
            return None;
        }
        call.args
            .and_then(|args| args.command_line.or(args.command))
    });
    HookInput {
        command,
        prompt: None,
        group,
    }
}

pub(super) fn parse_prompt(raw: &str) -> HookInput {
    let Ok(payload) = serde_json::from_str::<HookPayload>(raw) else {
        return HookInput::default();
    };
    HookInput {
        command: None,
        prompt: payload.last_user_input,
        group: payload.model_name.as_deref().map(QuotaGroup::for_model),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_000_000;

    const PAYLOAD: &str = r#"{
        "model": {"id": "claude-opus-5-5", "display_name": "Claude Opus 5.5"},
        "context_window": {"used_percentage": 14.24},
        "quota": {
            "gemini-5h": {"remaining_fraction": 0.8, "reset_in_seconds": 3600},
            "gemini-weekly": {"remaining_fraction": 0.9, "reset_in_seconds": 560580},
            "3p-5h": {"remaining_fraction": 0.25, "reset_in_seconds": 1800},
            "3p-weekly": {"remaining_fraction": 0.5, "reset_in_seconds": 200000}
        }
    }"#;

    #[test]
    fn selects_the_third_party_pool_for_a_claude_model() {
        let usage = parse_statusline(PAYLOAD, NOW, None).unwrap();
        assert_eq!(usage.group, Some(QuotaGroup::ThirdParty));
        assert_eq!(usage.model.as_deref(), Some("Claude Opus 5.5"));
        assert_eq!(usage.ctx_bp, Some(1_424));
        assert_eq!(usage.five.unwrap().used_bp, 7_500);
        let week = usage.week.unwrap();
        assert_eq!(week.used_bp, 5_000);
        assert_eq!(week.resets_at, Some(NOW as i64 + 200_000));
    }

    #[test]
    fn selects_the_gemini_pool_by_default() {
        let payload = PAYLOAD.replace("claude-opus-5-5", "gemini-4-neon");
        let usage = parse_statusline(&payload, NOW, None).unwrap();
        assert_eq!(usage.group, Some(QuotaGroup::Gemini));
        assert_eq!(usage.five.unwrap().used_bp, 2_000);
        assert_eq!(usage.week.unwrap().used_bp, 1_000);
    }

    #[test]
    fn an_explicit_group_overrides_the_model() {
        let usage = parse_statusline(PAYLOAD, NOW, Some(QuotaGroup::Gemini)).unwrap();
        assert_eq!(usage.group, Some(QuotaGroup::Gemini));
        assert_eq!(usage.week.unwrap().used_bp, 1_000);
    }

    #[test]
    fn disabled_or_missing_buckets_are_absent() {
        let payload = r#"{
            "quota": {
                "gemini-weekly": {"remaining_fraction": 0.5, "reset_in_seconds": 10, "disabled": true}
            }
        }"#;
        let usage = parse_statusline(payload, NOW, Some(QuotaGroup::Gemini)).unwrap();
        assert!(usage.week.is_none());
    }

    #[test]
    fn rejects_malformed_json() {
        assert!(parse_statusline("{", NOW, None).is_err());
    }

    #[test]
    fn reads_run_commands_and_the_model_pool() {
        let input = parse_pretool(
            r#"{"toolCall":{"name":"run_command","args":{"CommandLine":"headroom borrow 20 --provider antigravity"}},"modelName":"claude-opus-5-5"}"#,
        );
        assert_eq!(
            input.command.as_deref(),
            Some("headroom borrow 20 --provider antigravity")
        );
        assert_eq!(input.group, Some(QuotaGroup::ThirdParty));
    }

    #[test]
    fn ignores_commands_from_other_tools() {
        let input = parse_pretool(
            r#"{"toolCall":{"name":"view_file","args":{"CommandLine":"headroom borrow 20"}},"modelName":"gemini-4-neon"}"#,
        );
        assert!(input.command.is_none());
        assert_eq!(input.group, Some(QuotaGroup::Gemini));
    }

    #[test]
    fn reads_the_last_user_input() {
        let input = parse_prompt(
            r#"{"lastUserInput":"/usage","modelName":"gemini-4-neon","conversationId":"c"}"#,
        );
        assert_eq!(input.prompt.as_deref(), Some("/usage"));
        assert_eq!(input.group, Some(QuotaGroup::Gemini));
    }
}
