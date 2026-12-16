use std::env;
use std::io::Read;

use crate::config::Config;
use crate::credit;
use crate::pace::{self, Pace};
use crate::provider::Provider;
use crate::render::{self, Snapshot, WindowView};
use crate::state::{State, Window};
use crate::style::Theme;
use crate::util::unix_now;

pub fn run(cfg: &Config) -> String {
    let now = unix_now();
    let mut raw = String::new();
    if std::io::stdin().read_to_string(&mut raw).is_err() {
        return cfg.provider.default_model().into();
    }
    let usage = match cfg.provider.parse_statusline(&raw, now, cfg.group_override) {
        Ok(usage) => usage,
        Err(()) => return cfg.provider.default_model().into(),
    };
    let grouped = cfg.with_group(usage.group.unwrap_or(cfg.group));
    let cfg = &grouped;

    let model = usage
        .model
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| cfg.provider.default_model().into());
    let model = if cfg.provider == Provider::Antigravity {
        format!("{model} ({})", cfg.group.label())
    } else {
        model
    };
    let ctx_bp = usage.ctx_bp;
    let five = usage.five;
    let week = usage.week;

    let previous = State::load(&cfg.state);
    let previous_captured = previous.as_ref().map(|s| s.captured_at);
    let five = merge_window(
        five,
        previous.as_ref().and_then(|s| s.five_hour),
        now,
        previous_captured,
        cfg.stale_after,
    );
    let week = merge_window(
        week,
        previous.as_ref().and_then(|s| s.seven_day),
        now,
        previous_captured,
        cfg.stale_after,
    );

    let mut state = State {
        captured_at: now,
        five_hour: five,
        seven_day: week,
        ..State::default()
    };
    if let Some(prev) = previous.as_ref() {
        state.day = prev.day;
        state.day_cap_bp = prev.day_cap_bp;
        state.day_reset = prev.day_reset;
        state.week_days = prev.week_days;
        state.day_start_bp = prev.day_start_bp;
    }
    pace::refresh_state(&mut state, cfg.week_days, now);
    let _ = state.save(&cfg.state);

    let pace = match state.seven_day.and_then(|window| window.resets_at) {
        Some(reset) => {
            let (extra, _) = credit::active_bp(cfg, now, reset, state.day);
            Pace::compute(cfg, &state, now, extra)
        }
        None => None,
    };

    let snapshot = Snapshot {
        model,
        ctx_bp,
        five: state.five_hour.map(|w| WindowView {
            used_bp: w.used_bp,
            resets_at: w.resets_at,
        }),
        week: state.seven_day.map(|w| WindowView {
            used_bp: w.used_bp,
            resets_at: w.resets_at,
        }),
    };

    let width = env::var("COLUMNS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(100)
        .saturating_sub(4)
        .max(40);
    let theme = Theme::new(cfg.color, cfg.ascii);
    let mut output = render::dashboard(&snapshot, pace.as_ref(), &theme, now, width);
    // Each blank visual row is a non-whitespace glyph so Claude Code keeps it.
    for _ in 0..cfg.bottom_margin {
        output.push('\n');
        output.push('\u{2800}');
    }
    output
}

/// A statusline payload may briefly omit a window. Keep the previous value if
/// it is still fresh and its reset is still in the future.
fn merge_window(
    new: Option<Window>,
    old: Option<Window>,
    now: u64,
    previous_captured: Option<u64>,
    stale_after: u64,
) -> Option<Window> {
    if let Some(window) = new {
        return Some(window);
    }
    let window = old?;
    let reset = window.resets_at?;
    let captured = previous_captured?;
    if reset > now as i64 && now.saturating_sub(captured) <= stale_after {
        Some(window)
    } else {
        None
    }
}
