mod cli;
mod config;
mod credit;
mod doctor;
mod hook;
mod pace;
mod provider;
mod render;
mod setup;
mod state;
mod statusline;
mod style;
mod ui;
mod util;

use serde_json::json;
use std::process::ExitCode;

use config::Config;
use hook::{Decision, PromptDecision};

fn main() -> ExitCode {
    let invocation = match cli::parse(std::env::args().skip(1)) {
        Ok(invocation) => invocation,
        Err(message) => {
            eprintln!("headroom: {message}");
            return ExitCode::from(64);
        }
    };
    let provider = invocation.provider;

    match invocation.command.as_str() {
        "" | "ui" => run_ui(&Config::from_env(provider).with_active_group()),
        "statusline" => {
            println!("{}", statusline::run(&Config::from_env(provider)));
            ExitCode::SUCCESS
        }
        "pretool" => {
            if let Decision::Deny(reason) = hook::pretool(&Config::for_hooks(provider)) {
                let out = json!({
                    "hookSpecificOutput": {
                        "hookEventName": "PreToolUse",
                        "permissionDecision": "deny",
                        "permissionDecisionReason": reason
                    }
                });
                println!("{out}");
            }
            ExitCode::SUCCESS
        }
        "prompt" => match hook::prompt(&Config::for_hooks(provider)) {
            PromptDecision::Allow(context) => {
                if !context.is_empty() {
                    println!("{context}");
                }
                ExitCode::SUCCESS
            }
            PromptDecision::Block(message) => {
                eprintln!("{message}");
                ExitCode::from(2)
            }
        },
        "borrow" | "override" => {
            if invocation.args.is_empty() {
                return run_ui(&Config::from_env(provider).with_active_group());
            }
            match credit::cli(
                &Config::for_hooks(provider).with_active_group(),
                &invocation.args,
            ) {
                Ok(message) => {
                    println!("{message}");
                    ExitCode::SUCCESS
                }
                Err(message) => {
                    eprintln!("{message}");
                    ExitCode::FAILURE
                }
            }
        }
        "setup" => match setup::run(&invocation.args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("headroom: {message}");
                ExitCode::FAILURE
            }
        },
        "doctor" => match doctor::run(&Config::for_hooks(provider).with_active_group()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("headroom: {message}");
                ExitCode::FAILURE
            }
        },
        "self-test" => self_test(),
        "help" | "--help" | "-h" => {
            println!(
                "usage: headroom [--provider claude|antigravity] [ui]\n\
                 \x20      headroom statusline       statusline renderer\n\
                 \x20      headroom borrow <pct>     borrow headroom non-interactively\n\
                 \x20      headroom borrow status    show the active credit\n\
                 \x20      headroom borrow clear     remove the credit\n\
                 \x20      headroom setup            wire the statusline into settings.json\n\
                 \x20      headroom doctor           show paths, snapshot and configuration\n\
                 \x20      headroom self-test        maths sanity checks"
            );
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("usage: headroom [ui|statusline|borrow|setup|doctor|self-test]");
            ExitCode::from(64)
        }
    }
}

fn run_ui(cfg: &Config) -> ExitCode {
    match ui::run(cfg) {
        Ok(Some(message)) => {
            println!("{message}");
            ExitCode::SUCCESS
        }
        Ok(None) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn self_test() -> ExitCode {
    let checks = [
        (util::format_pct(4_286), "42.86"),
        (util::format_pct(4_500), "45"),
        (util::format_pct(14_200), "100"),
        (util::duration(90_061), "1d 1h"),
        (util::duration(3_600), "1h 0m"),
        (util::duration(59), "0m"),
    ];
    for (got, want) in checks {
        if got != want {
            eprintln!("self-test failed: got '{got}', want '{want}'");
            return ExitCode::FAILURE;
        }
    }
    println!("self-test passed");
    ExitCode::SUCCESS
}
