use serde::Deserialize;

use crate::provider::Usage;
use crate::state::Window;
use crate::util::f64_to_bp;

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
}
