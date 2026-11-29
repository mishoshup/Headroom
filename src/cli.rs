use std::env;

use crate::provider::Provider;

pub struct Invocation {
    pub provider: Provider,
    pub command: String,
    pub args: Vec<String>,
}

pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Invocation, String> {
    let mut rest = Vec::new();
    let mut provider = None;
    let mut args = args.into_iter();

    while let Some(arg) = args.next() {
        if arg == "--provider" {
            provider = Some(args.next().ok_or("--provider needs a value")?);
        } else if let Some(value) = arg.strip_prefix("--provider=") {
            if value.is_empty() {
                return Err("--provider needs a value".into());
            }
            provider = Some(value.to_owned());
        } else {
            rest.push(arg);
        }
    }

    let raw = provider.or_else(|| env::var("HEADROOM_PROVIDER").ok());
    let provider = match raw {
        Some(raw) => Provider::parse(&raw)
            .ok_or_else(|| format!("unknown provider '{raw}' (expected claude)"))?,
        None => Provider::Claude,
    };

    let mut rest = rest.into_iter();
    let command = rest.next().unwrap_or_default();
    Ok(Invocation {
        provider,
        command,
        args: rest.collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_args(args: &[&str]) -> Result<Invocation, String> {
        parse(args.iter().map(|arg| (*arg).to_owned()))
    }

    #[test]
    fn defaults_to_claude() {
        let invocation = parse_args(&["statusline"]).unwrap();
        assert_eq!(invocation.provider, Provider::Claude);
        assert_eq!(invocation.command, "statusline");
        assert!(invocation.args.is_empty());
    }

    #[test]
    fn accepts_the_provider_before_or_after_the_command() {
        let before = parse_args(&["--provider", "claude", "borrow", "20"]).unwrap();
        let after = parse_args(&["borrow", "--provider=claude", "20"]).unwrap();
        for invocation in [before, after] {
            assert_eq!(invocation.provider, Provider::Claude);
            assert_eq!(invocation.command, "borrow");
            assert_eq!(invocation.args, ["20"]);
        }
    }

    #[test]
    fn rejects_an_unknown_provider() {
        let error = parse_args(&["--provider", "gemini", "statusline"])
            .err()
            .unwrap();
        assert!(error.contains("unknown provider 'gemini'"));
    }

    #[test]
    fn requires_a_provider_value() {
        assert!(parse_args(&["statusline", "--provider"]).is_err());
    }
}
