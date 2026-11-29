use serde_json::json;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn home(name: &str) -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("headroom-{name}-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_state(home: &Path, captured: u64, five: Option<(i64, i64)>, week: Option<(i64, i64)>) {
    write_state_full(home, captured, five, week, 0, 0, 0, 0);
}

#[allow(clippy::too_many_arguments)]
fn write_state_full(
    home: &Path,
    captured: u64,
    five: Option<(i64, i64)>,
    week: Option<(i64, i64)>,
    day: u32,
    day_cap_bp: i64,
    day_reset: i64,
    week_days: u32,
) {
    write_state_in(
        home, captured, five, week, day, day_cap_bp, day_reset, week_days,
    );
}

#[allow(clippy::too_many_arguments)]
fn write_state_in(
    dir: &Path,
    captured: u64,
    five: Option<(i64, i64)>,
    week: Option<(i64, i64)>,
    day: u32,
    day_cap_bp: i64,
    day_reset: i64,
    week_days: u32,
) {
    fs::create_dir_all(dir).unwrap();
    let mut value = json!({
        "captured_at": captured,
        "day": day,
        "day_cap_bp": day_cap_bp,
        "day_reset": day_reset,
        "week_days": week_days
    });
    if let Some((used, reset)) = five {
        value["five_hour"] = json!({ "used_bp": used, "resets_at": reset });
    }
    if let Some((used, reset)) = week {
        value["seven_day"] = json!({ "used_bp": used, "resets_at": reset });
    }
    fs::write(dir.join("state"), serde_json::to_vec(&value).unwrap()).unwrap();
}

fn run(home: &Path, args: &[&str], stdin: Option<&str>, envs: &[(&str, &str)]) -> Output {
    let bin = env!("CARGO_BIN_EXE_headroom");
    let mut command = Command::new(bin);
    command
        .args(args)
        .env("HEADROOM_HOME", home)
        .env("HEADROOM_COLOR", "off")
        .env_remove("NO_COLOR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in envs {
        command.env(key, value);
    }

    let mut child = command.spawn().unwrap();
    if let Some(input) = stdin {
        child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
    }
    drop(child.stdin.take());
    child.wait_with_output().unwrap()
}

fn statusline_payload(five_reset: i64, week_reset: i64) -> String {
    format!(
        r#"{{"model":{{"display_name":"Sonnet"}},"context_window":{{"used_percentage":42.4}},"rate_limits":{{"five_hour":{{"used_percentage":12,"resets_at":{five_reset}}},"seven_day":{{"used_percentage":45,"resets_at":{week_reset}}}}}}}"#
    )
}

fn antigravity_payload(model_id: &str, display_name: &str) -> String {
    json!({
        "model": { "id": model_id, "display_name": display_name },
        "context_window": { "used_percentage": 20.0 },
        "quota": {
            "gemini-5h": { "remaining_fraction": 0.9, "reset_in_seconds": 3_600 },
            "gemini-weekly": { "remaining_fraction": 0.1, "reset_in_seconds": 302_400 },
            "3p-5h": { "remaining_fraction": 0.5, "reset_in_seconds": 1_800 },
            "3p-weekly": { "remaining_fraction": 0.6, "reset_in_seconds": 302_400 }
        }
    })
    .to_string()
}

#[test]
fn weekly_pace_allows_and_denies() {
    let home = home("weekly");
    let reset = now() as i64 + 3 * 86_400 + 43_200; // day 4

    write_state(&home, now(), None, Some((5_000, reset)));
    let out = run(&home, &["pretool"], None, &[]);
    assert!(out.status.success());
    assert!(out.stdout.is_empty());

    write_state_full(&home, now(), None, Some((7_000, reset)), 4, 7_000, reset, 7);
    let out = run(&home, &["pretool"], None, &[]);
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains(r#""permissionDecision":"deny""#));
    assert!(text.contains("today's allowance is used"));

    let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        parsed["hookSpecificOutput"]["hookEventName"],
        serde_json::json!("PreToolUse")
    );
    assert_eq!(
        parsed["hookSpecificOutput"]["permissionDecision"],
        serde_json::json!("deny")
    );
}

#[test]
fn additive_borrow_raises_todays_allowance() {
    let home = home("borrow-add");
    let reset = now() as i64 + 5 * 86_400;
    write_state_full(&home, now(), None, Some((6_000, reset)), 3, 6_800, reset, 7);

    let out = run(&home, &["borrow", "20"], None, &[]);
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("added +20%"));
    assert!(text.contains("today's allowance: 68% -> 88%"));
    assert!(text.contains("28% left today"));

    let out = run(&home, &["borrow", "33"], None, &[]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot borrow"));

    let out = run(&home, &["borrow", "clear"], None, &[]);
    assert!(out.status.success());
}

#[test]
fn five_hour_ceiling_and_stale_state() {
    let home = home("five");
    let reset = now() as i64 + 3_600;

    write_state(&home, now(), Some((9_900, reset)), None);
    let out = run(&home, &["pretool"], None, &[]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("5-hour window"));

    let out = run(
        &home,
        &["pretool"],
        None,
        &[("HEADROOM_FIVE_HOUR_MODE", "block")],
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("deny"));

    write_state(&home, now() - 1_000, Some((9_900, reset)), None);
    let out = run(&home, &["pretool"], None, &[]);
    assert!(out.stdout.is_empty());
}

#[test]
fn wait_mode_denies_when_reset_exceeds_max_wait() {
    let home = home("wait-cap");
    let reset = now() as i64 + 3_600;
    write_state(&home, now(), Some((9_900, reset)), None);

    let out = run(
        &home,
        &["pretool"],
        None,
        &[
            ("HEADROOM_FIVE_HOUR_MODE", "wait"),
            ("HEADROOM_MAX_SLEEP", "1"),
        ],
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains(r#""permissionDecision":"deny""#));
    assert!(text.contains("maximum wait"));
}

#[test]
fn prompt_blocks_and_slash_commands_pass() {
    let home = home("prompt");
    let reset = now() as i64 + 3 * 86_400 + 43_200;
    write_state_full(&home, now(), None, Some((6_800, reset)), 4, 6_800, reset, 7);

    let out = run(&home, &["prompt"], Some(r#"{"prompt":"do work"}"#), &[]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("headroom"));

    let out = run(&home, &["prompt"], Some(r#"{"prompt":"/usage"}"#), &[]);
    assert!(out.status.success());

    let out = run(
        &home,
        &["prompt"],
        Some(r#"{"prompt":"do work"}"#),
        &[("HEADROOM_BLOCK_PROMPTS", "0")],
    );
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("today: 0% left"));
}

#[test]
fn statusline_writes_state_and_borrow_lifts_the_ceiling() {
    let home = home("borrow");
    let week_reset = now() as i64 + 3 * 86_400 + 43_200;
    let five_reset = now() as i64 + 3_600;

    write_state(&home, now(), None, Some((4_500, week_reset)));
    let out = run(&home, &["borrow", "20"], None, &[]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("added +20%"));

    let out = run(&home, &["borrow", "5"], None, &[]);
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("total +25%"));
    assert!(text.contains("38.75% left"));

    let payload = statusline_payload(five_reset, week_reset);
    let out = run(&home, &["statusline"], Some(&payload), &[]);
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("Sonnet"));
    assert!(text.contains("today"));
    assert!(text.contains("38.75% left"));
    assert!(text.contains("next 3 days"));
    assert!(text.contains("+25% borrowed"));

    let state: serde_json::Value =
        serde_json::from_slice(&fs::read(home.join("state")).unwrap()).unwrap();
    assert_eq!(state["seven_day"]["used_bp"], 4_500);
    assert_eq!(state["seven_day"]["resets_at"], week_reset);

    let out = run(&home, &["borrow", "clear"], None, &[]);
    assert!(out.status.success());
    let out = run(&home, &["statusline"], Some(&payload), &[]);
    assert!(!String::from_utf8_lossy(&out.stdout).contains("borrowed"));
}

#[test]
fn borrow_commands_are_exempt_from_the_guard() {
    let home = home("borrow-exempt");
    let reset = now() as i64 + 3 * 86_400 + 43_200; // day 4, allowance used
    write_state_full(&home, now(), None, Some((6_800, reset)), 4, 6_800, reset, 7);

    let allowed =
        r#"{"tool_name":"Bash","tool_input":{"command":"~/.claude/headroom/headroom borrow 20"}}"#;
    let out = run(&home, &["pretool"], Some(allowed), &[]);
    assert!(out.status.success());
    assert!(out.stdout.is_empty());

    let blocked = r#"{"tool_name":"Bash","tool_input":{"command":"ls"}}"#;
    let out = run(&home, &["pretool"], Some(blocked), &[]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("permissionDecision"));

    let injected = r#"{"tool_name":"Bash","tool_input":{"command":"~/.claude/headroom/headroom borrow 20; rm -rf /"}}"#;
    let out = run(&home, &["pretool"], Some(injected), &[]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("permissionDecision"));
}

#[test]
fn borrow_status_handles_a_missing_weekly_window() {
    let home = home("borrow-status");
    let reset = now() as i64 + 3_600;
    write_state(&home, now(), Some((100, reset)), None);

    let out = run(&home, &["borrow", "status"], None, &[]);
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("weekly window is not in the latest snapshot"));
    assert!(text.contains("5h"));
}

#[test]
fn statusline_keeps_a_window_omitted_by_a_payload() {
    let home = home("merge-window");
    let captured = now() - 5;
    let reset = now() as i64 + 3 * 86_400;
    write_state(&home, captured, None, Some((4_500, reset)));

    let payload = serde_json::json!({
        "model": { "display_name": "Sonnet" },
        "rate_limits": {
            "five_hour": {
                "used_percentage": 10,
                "resets_at": now() as i64 + 3_600
            }
        }
    })
    .to_string();
    let out = run(&home, &["statusline"], Some(&payload), &[]);
    assert!(out.status.success());

    let state: serde_json::Value =
        serde_json::from_slice(&fs::read(home.join("state")).unwrap()).unwrap();
    assert_eq!(state["seven_day"]["used_bp"], 4_500);
    assert_eq!(state["seven_day"]["resets_at"], reset);
}

#[test]
fn doctor_reports_paths_and_snapshot() {
    let home = home("doctor");
    let reset = now() as i64 + 3 * 86_400;
    write_state(&home, now(), None, Some((4_500, reset)));
    let config = home.join("claude");
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("settings.json"), "{}").unwrap();

    let out = run(
        &home,
        &["doctor"],
        None,
        &[("CLAUDE_CONFIG_DIR", config.to_str().unwrap())],
    );
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("headroom "));
    assert!(text.contains("state:"));
    assert!(text.contains("seven_day: 45% used"));
    assert!(text.contains("statusLine: (none)"));
}

#[test]
fn self_test_passes() {
    let home = home("selftest");
    let out = run(&home, &["self-test"], None, &[]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("self-test passed"));
}

#[test]
fn antigravity_statusline_paces_the_model_pool() {
    let home = home("antigravity-status");
    let payload = antigravity_payload("claude-opus-5-5", "Claude Opus 5.5");

    let out = run(
        &home,
        &["statusline", "--provider", "antigravity"],
        Some(&payload),
        &[],
    );
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("Claude Opus 5.5 (3P)"));
    assert!(text.contains("weekly"));
    assert!(text.contains("40%"));
    assert!(text.contains("5-hour"));
    assert!(text.contains("50%"));

    let state: serde_json::Value =
        serde_json::from_slice(&fs::read(home.join("3p").join("state")).unwrap()).unwrap();
    assert_eq!(state["seven_day"]["used_bp"], 4_000);
    assert_eq!(state["five_hour"]["used_bp"], 5_000);
    assert!(!home.join("gemini").join("state").exists());

    let out = run(
        &home,
        &["borrow", "10", "--provider", "antigravity"],
        None,
        &[],
    );
    assert!(out.status.success());
    assert!(home.join("3p").join("credit.json").exists());
}

#[test]
fn antigravity_group_override_and_gemini_pool() {
    let home = home("antigravity-gemini");
    let payload = antigravity_payload("gemini-4-neon", "Gemini 4 Neon");
    let out = run(
        &home,
        &["statusline", "--provider", "antigravity"],
        Some(&payload),
        &[],
    );
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("Gemini 4 Neon (Gemini)"));
    let state: serde_json::Value =
        serde_json::from_slice(&fs::read(home.join("gemini").join("state")).unwrap()).unwrap();
    assert_eq!(state["seven_day"]["used_bp"], 9_000);

    let out = run(
        &home,
        &["statusline", "--provider", "antigravity"],
        Some(&payload),
        &[("HEADROOM_QUOTA_GROUP", "3p")],
    );
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("Gemini 4 Neon (3P)"));
    let state: serde_json::Value =
        serde_json::from_slice(&fs::read(home.join("3p").join("state")).unwrap()).unwrap();
    assert_eq!(state["seven_day"]["used_bp"], 4_000);
}

#[test]
fn antigravity_pretool_denies_tools_and_exempts_borrow() {
    let home = home("antigravity-pretool");
    let reset = now() as i64 + 3 * 86_400 + 43_200;
    write_state_in(
        &home.join("3p"),
        now(),
        None,
        Some((6_800, reset)),
        4,
        6_800,
        reset,
        7,
    );

    let denied = r#"{"toolCall":{"name":"run_command","args":{"CommandLine":"ls"}},"modelName":"claude-opus-5-5"}"#;
    let out = run(
        &home,
        &["pretool", "--provider", "antigravity"],
        Some(denied),
        &[],
    );
    assert!(out.status.success());
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["decision"], json!("deny"));
    assert!(value["reason"].as_str().unwrap().contains("allowance"));

    let allowed = r#"{"toolCall":{"name":"run_command","args":{"CommandLine":"~/.gemini/antigravity-cli/headroom/headroom borrow 20 --provider antigravity"}},"modelName":"claude-opus-5-5"}"#;
    let out = run(
        &home,
        &["pretool", "--provider", "antigravity"],
        Some(allowed),
        &[],
    );
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["decision"], json!("allow"));

    let injected = r#"{"toolCall":{"name":"run_command","args":{"CommandLine":"headroom borrow 20; rm -rf /"}},"modelName":"claude-opus-5-5"}"#;
    let out = run(
        &home,
        &["pretool", "--provider", "antigravity"],
        Some(injected),
        &[],
    );
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["decision"], json!("deny"));
}

#[test]
fn antigravity_prompt_terminates_and_passes_slash_commands() {
    let home = home("antigravity-prompt");
    let reset = now() as i64 + 3 * 86_400 + 43_200;
    write_state_in(
        &home.join("3p"),
        now(),
        None,
        Some((6_800, reset)),
        4,
        6_800,
        reset,
        7,
    );

    let blocked = r#"{"lastUserInput":"do work","modelName":"claude-opus-5-5"}"#;
    let out = run(
        &home,
        &["prompt", "--provider", "antigravity"],
        Some(blocked),
        &[],
    );
    assert!(out.status.success());
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["terminationBehavior"], json!("terminate"));
    assert!(value["injectSteps"][0]["errorMessage"]["userMessage"]
        .as_str()
        .unwrap()
        .contains("allowance"));

    let slash = r#"{"lastUserInput":"/usage","modelName":"claude-opus-5-5"}"#;
    let out = run(
        &home,
        &["prompt", "--provider", "antigravity"],
        Some(slash),
        &[],
    );
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(value.get("terminationBehavior").is_none());

    let out = run(
        &home,
        &["prompt", "--provider", "antigravity"],
        Some(blocked),
        &[("HEADROOM_BLOCK_PROMPTS", "0")],
    );
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value, json!({}));
}

#[test]
fn antigravity_hooks_read_the_pool_named_by_the_model() {
    let home = home("antigravity-pools");
    let reset = now() as i64 + 3 * 86_400 + 43_200;
    write_state_in(
        &home.join("3p"),
        now(),
        None,
        Some((6_800, reset)),
        4,
        6_800,
        reset,
        7,
    );
    write_state_in(
        &home.join("gemini"),
        now(),
        None,
        Some((1_000, reset)),
        4,
        1_429,
        reset,
        7,
    );

    let claude = r#"{"toolCall":{"name":"view_file","args":{}},"modelName":"claude-opus-5-5"}"#;
    let out = run(
        &home,
        &["pretool", "--provider", "antigravity"],
        Some(claude),
        &[],
    );
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["decision"], json!("deny"));

    let gemini = r#"{"toolCall":{"name":"view_file","args":{}},"modelName":"gemini-4-neon"}"#;
    let out = run(
        &home,
        &["pretool", "--provider", "antigravity"],
        Some(gemini),
        &[],
    );
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["decision"], json!("allow"));
}

#[test]
fn antigravity_five_hour_ceiling_denies_tools() {
    let home = home("antigravity-five");
    let reset = now() as i64 + 1_800;
    write_state_in(
        &home.join("3p"),
        now(),
        Some((9_900, reset)),
        None,
        0,
        0,
        reset,
        7,
    );

    let payload = r#"{"toolCall":{"name":"run_command","args":{"CommandLine":"ls"}},"modelName":"claude-opus-5-5"}"#;
    let out = run(
        &home,
        &["pretool", "--provider", "antigravity"],
        Some(payload),
        &[],
    );
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["decision"], json!("deny"));
    assert!(value["reason"].as_str().unwrap().contains("5-hour"));
}

#[test]
fn antigravity_setup_wires_statusline_and_hooks() {
    let home = home("antigravity-setup");
    let config = home.join("antigravity");
    fs::create_dir_all(&config).unwrap();
    let settings = config.join("settings.json");
    fs::write(&settings, r#"{"theme":"dark","agentMode":"auto"}"#).unwrap();
    let hooks = config.join("hooks.json");
    fs::write(&hooks, r#"{"other":{"PreToolUse":[]}}"#).unwrap();

    let out = run(
        &home,
        &["setup", "--provider", "antigravity"],
        None,
        &[("HEADROOM_ANTIGRAVITY_CONFIG_DIR", config.to_str().unwrap())],
    );
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("statusline wired"));
    assert!(text.contains("hooks wired"));

    let value: serde_json::Value = serde_json::from_slice(&fs::read(&settings).unwrap()).unwrap();
    assert_eq!(value["theme"], json!("dark"));
    assert_eq!(value["agentMode"], json!("auto"));
    let command = value["statusLine"]["command"].as_str().unwrap();
    assert!(command.contains("statusline --provider antigravity"));
    assert!(value["statusLine"].get("refreshInterval").is_none());
    assert_eq!(value["statusLine"]["padding"], json!(0));
    assert_eq!(value["statusLine"]["enabled"], json!(true));
    assert_eq!(value["statusLine"]["stack_with_default"], json!(false));

    let value: serde_json::Value = serde_json::from_slice(&fs::read(&hooks).unwrap()).unwrap();
    assert!(value.get("other").is_some());
    let headroom = &value["headroom"];
    let command = headroom["PreToolUse"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    assert!(command.contains("pretool --provider antigravity"));
    assert_eq!(
        headroom["PreToolUse"][0]["hooks"][0]["timeout"],
        json!(21_600)
    );
    let command = headroom["PreInvocation"][0]["command"].as_str().unwrap();
    assert!(command.contains("prompt --provider antigravity"));
    assert!(headroom["PreInvocation"][0].get("hooks").is_none());

    let backups = fs::read_dir(&config)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().contains(".bak."))
        .count();
    assert!(backups >= 2);
}

#[test]
fn antigravity_setup_respects_an_existing_statusline() {
    let home = home("antigravity-setup-existing");
    let config = home.join("antigravity");
    fs::create_dir_all(&config).unwrap();
    let settings = config.join("settings.json");
    fs::write(
        &settings,
        r#"{"statusLine":{"type":"command","command":"/other/statusline"}}"#,
    )
    .unwrap();

    let envs = [("HEADROOM_ANTIGRAVITY_CONFIG_DIR", config.to_str().unwrap())];
    let out = run(&home, &["setup", "--provider", "antigravity"], None, &envs);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("leaving it alone"));
    let value: serde_json::Value = serde_json::from_slice(&fs::read(&settings).unwrap()).unwrap();
    assert_eq!(value["statusLine"]["command"], json!("/other/statusline"));

    let out = run(
        &home,
        &["setup", "--provider", "antigravity", "--force"],
        None,
        &envs,
    );
    assert!(out.status.success());
    let value: serde_json::Value = serde_json::from_slice(&fs::read(&settings).unwrap()).unwrap();
    assert!(value["statusLine"]["command"]
        .as_str()
        .unwrap()
        .contains("statusline --provider antigravity"));
}

#[test]
fn antigravity_doctor_reports_the_wired_surface() {
    let home = home("antigravity-doctor");
    let reset = now() as i64 + 3 * 86_400;
    write_state_in(
        &home.join("3p"),
        now(),
        None,
        Some((4_500, reset)),
        0,
        0,
        reset,
        7,
    );
    let config = home.join("antigravity");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("settings.json"),
        r#"{"statusLine":{"type":"command","command":"headroom statusline --provider antigravity"}}"#,
    )
    .unwrap();
    fs::write(config.join("hooks.json"), r#"{"headroom":{}}"#).unwrap();

    let out = run(
        &home,
        &["doctor", "--provider", "antigravity"],
        None,
        &[("HEADROOM_ANTIGRAVITY_CONFIG_DIR", config.to_str().unwrap())],
    );
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("provider: antigravity"));
    assert!(text.contains("group: 3P (3p)"));
    assert!(text.contains("seven_day: 45% used"));
    assert!(text.contains("statusLine: headroom statusline --provider antigravity"));
    assert!(text.contains("headroom hook: wired"));
}

#[test]
fn setup_wires_statusline_and_preserves_settings() {
    let home = home("setup");
    let config = home.join("claude");
    fs::create_dir_all(&config).unwrap();
    let settings = config.join("settings.json");
    fs::write(&settings, r#"{"theme":"dark"}"#).unwrap();

    let out = run(
        &home,
        &["setup"],
        None,
        &[("CLAUDE_CONFIG_DIR", config.to_str().unwrap())],
    );
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("statusline wired"));

    let value: serde_json::Value = serde_json::from_slice(&fs::read(&settings).unwrap()).unwrap();
    assert_eq!(value["theme"], serde_json::json!("dark"));
    let command = value["statusLine"]["command"].as_str().unwrap();
    assert!(
        command.ends_with("headroom statusline") || command.ends_with("headroom.exe statusline")
    );
    assert_eq!(
        value["statusLine"]["refreshInterval"],
        serde_json::json!(60)
    );

    let backups = fs::read_dir(&config)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().contains(".bak."))
        .count();
    assert!(backups >= 1);
}

#[test]
fn setup_respects_an_existing_statusline() {
    let home = home("setup-existing");
    let config = home.join("claude");
    fs::create_dir_all(&config).unwrap();
    let settings = config.join("settings.json");
    fs::write(
        &settings,
        r#"{"statusLine":{"type":"command","command":"/other/statusline"}}"#,
    )
    .unwrap();

    let out = run(
        &home,
        &["setup"],
        None,
        &[("CLAUDE_CONFIG_DIR", config.to_str().unwrap())],
    );
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("leaving it alone"));
    let value: serde_json::Value = serde_json::from_slice(&fs::read(&settings).unwrap()).unwrap();
    assert_eq!(
        value["statusLine"]["command"],
        serde_json::json!("/other/statusline")
    );

    let out = run(
        &home,
        &["setup", "--force"],
        None,
        &[("CLAUDE_CONFIG_DIR", config.to_str().unwrap())],
    );
    assert!(out.status.success());
    let value: serde_json::Value = serde_json::from_slice(&fs::read(&settings).unwrap()).unwrap();
    assert!(
        value["statusLine"]["command"]
            .as_str()
            .unwrap()
            .ends_with("headroom statusline")
            || value["statusLine"]["command"]
                .as_str()
                .unwrap()
                .ends_with("headroom.exe statusline")
    );
}

#[test]
fn ui_falls_back_to_status_without_a_tty() {
    let home = home("ui-fallback");
    let reset = now() as i64 + 3 * 86_400 + 43_200;
    write_state(&home, now(), None, Some((4_500, reset)));

    let out = run(&home, &[], None, &[]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("no active borrow"));

    let out = run(&home, &["borrow"], None, &[]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("no active borrow"));
}
