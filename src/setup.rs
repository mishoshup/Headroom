use serde_json::{json, Value};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use crate::provider::Provider;
use crate::util::unix_now;

pub fn run(args: &[String], provider: Provider) -> Result<(), String> {
    let force = args.iter().any(|arg| arg == "--force" || arg == "-f");
    let refresh = env::var("HEADROOM_REFRESH")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|value| *value >= 1)
        .unwrap_or(60);
    let exe = env::current_exe().map_err(|e| format!("could not resolve the binary path: {e}"))?;

    match provider {
        Provider::Claude => setup_claude(&exe, force, refresh),
        Provider::Antigravity => setup_antigravity(&exe, force),
    }
}

fn setup_claude(exe: &Path, force: bool, refresh: u64) -> Result<(), String> {
    let settings_path = config_dir(Provider::Claude).join("settings.json");
    let command = format!("{} statusline", exe.display());
    let mut settings = read_object(&settings_path)?;

    let existing = settings
        .get("statusLine")
        .and_then(|value| value.get("command"))
        .and_then(Value::as_str)
        .unwrap_or("");

    if !existing.is_empty() && existing != command && !force {
        println!("headroom: a different statusLine is already configured:");
        println!("  {existing}");
        println!("headroom: leaving it alone. Re-run with --force to replace it, or set:");
        println!(
            "  \"statusLine\": {{\"type\": \"command\", \"command\": \"{command}\", \"refreshInterval\": {refresh}}}"
        );
        return Ok(());
    }

    settings["statusLine"] = json!({
        "type": "command",
        "command": command,
        "refreshInterval": refresh
    });

    let backup = write_object(&settings_path, &settings)?;
    println!(
        "headroom: statusline wired to {} (refresh {refresh}s)",
        settings_path.display()
    );
    print_backup(backup);
    Ok(())
}

fn setup_antigravity(exe: &Path, force: bool) -> Result<(), String> {
    let config_dir = config_dir(Provider::Antigravity);
    let exe = exe.display();
    let statusline = format!("\"{exe}\" statusline --provider antigravity");

    let settings_path = config_dir.join("settings.json");
    let mut settings = read_object(&settings_path)?;
    let existing = settings
        .get("statusLine")
        .and_then(|value| value.get("command"))
        .and_then(Value::as_str)
        .unwrap_or("");

    if !existing.is_empty() && existing != statusline && !force {
        println!("headroom: a different statusLine is already configured:");
        println!("  {existing}");
        println!("headroom: leaving it alone. Re-run with --force to replace it.");
        return Ok(());
    }

    settings["statusLine"] = json!({
        "type": "command",
        "command": statusline,
        "padding": 0,
        "enabled": true,
        "stack_with_default": false
    });
    let settings_backup = write_object(&settings_path, &settings)?;

    let hooks_path = config_dir.join("hooks.json");
    let mut hooks = read_object(&hooks_path)?;
    hooks["headroom"] = json!({
        "PreToolUse": [
            {
                "matcher": "*",
                "hooks": [
                    {
                        "type": "command",
                        "command": format!("\"{exe}\" pretool --provider antigravity"),
                        "timeout": 21_600
                    }
                ]
            }
        ],
        "PreInvocation": [
            {
                "type": "command",
                "command": format!("\"{exe}\" prompt --provider antigravity"),
                "timeout": 30
            }
        ]
    });
    let hooks_backup = write_object(&hooks_path, &hooks)?;

    println!("headroom: statusline wired to {}", settings_path.display());
    print_backup(settings_backup);
    println!("headroom: hooks wired to {}", hooks_path.display());
    print_backup(hooks_backup);
    Ok(())
}

fn config_dir(provider: Provider) -> PathBuf {
    let home = env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    match provider {
        Provider::Claude => env::var_os("CLAUDE_CONFIG_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".claude")),
        Provider::Antigravity => env::var_os("HEADROOM_ANTIGRAVITY_CONFIG_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".gemini").join("antigravity-cli")),
    }
}

fn read_object(path: &Path) -> Result<Value, String> {
    if !path.exists() {
        return Ok(json!({}));
    }
    let raw = fs::read(path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
    let value: Value = serde_json::from_slice(&raw)
        .map_err(|e| format!("{} is not valid JSON: {e}", path.display()))?;
    if !value.is_object() {
        return Err(format!(
            "{} is not a JSON object; refusing to edit it",
            path.display()
        ));
    }
    Ok(value)
}

fn write_object(path: &Path, value: &Value) -> Result<Option<PathBuf>, String> {
    if let Ok(raw) = fs::read(path) {
        if let Ok(existing) = serde_json::from_slice::<Value>(&raw) {
            if &existing == value {
                return Ok(None);
            }
        }
    }

    let backup = if path.exists() {
        let backup = path.with_extension(format!("json.bak.{}", unix_now()));
        fs::copy(path, &backup).map_err(|e| {
            format!(
                "could not back up {} to {}: {e}",
                path.display(),
                backup.display()
            )
        })?;
        Some(backup)
    } else {
        None
    };

    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    }
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    let raw = serde_json::to_vec_pretty(value)
        .map_err(|e| format!("could not serialise settings: {e}"))?;
    fs::write(&tmp, raw).map_err(|e| format!("could not write {}: {e}", tmp.display()))?;
    #[cfg(windows)]
    let _ = fs::remove_file(path);
    fs::rename(&tmp, path).map_err(|e| {
        format!(
            "could not replace {} with {}: {e}",
            path.display(),
            tmp.display()
        )
    })?;
    Ok(backup)
}

fn print_backup(backup: Option<PathBuf>) {
    if let Some(backup) = backup {
        println!("headroom: backup at {}", backup.display());
    }
}
