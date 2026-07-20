//! Configuration resolution: CLI flags layered over environment variables.
//!
//! Kept free of I/O so the precedence rules are directly testable.

/// PubNub's public demo keyset. Rate-limited and shared by everyone on the
/// internet, but it makes `cargo run` work with zero setup.
pub const DEMO_KEY: &str = "demo";

pub const DEFAULT_CHANNEL: &str = "rust-chat";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub publish_key: String,
    pub subscribe_key: String,
    pub channel: String,
    pub user_id: String,
}

impl Config {
    /// True when the app is running against the shared public demo keyset.
    pub fn is_demo(&self) -> bool {
        self.publish_key == DEMO_KEY && self.subscribe_key == DEMO_KEY
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ConfigError {
    MissingValue(String),
    UnknownFlag(String),
    Help,
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigError::MissingValue(flag) => write!(f, "{flag} requires a value"),
            ConfigError::UnknownFlag(flag) => write!(f, "unknown flag: {flag}"),
            ConfigError::Help => write!(f, "{}", USAGE),
        }
    }
}

impl std::error::Error for ConfigError {}

pub const USAGE: &str = "\
pubnub-example — a real-time terminal chat on the PubNub Rust SDK

USAGE:
    pubnub-example [--channel <name>] [--user <name>]

FLAGS:
    -c, --channel <name>   Channel to join       (env PUBNUB_CHANNEL, default: rust-chat)
    -u, --user <name>      Display name          (env PUBNUB_USER_ID, default: a random guest id)
    -h, --help             Print this message

ENVIRONMENT:
    PUBNUB_PUBLISH_KEY     Publish key   (default: demo)
    PUBNUB_SUBSCRIBE_KEY   Subscribe key (default: demo)

Grab your own keys at https://admin.pubnub.com — the `demo` keyset is public
and shared, so anyone can read what you send on it.
";

/// Resolve config from CLI args (highest precedence), then env, then defaults.
///
/// `args` excludes argv[0]. `env` is any lookup function, which keeps this
/// testable without mutating process-global state.
pub fn resolve<A, E>(args: A, env: E, fallback_user: &str) -> Result<Config, ConfigError>
where
    A: IntoIterator<Item = String>,
    E: Fn(&str) -> Option<String>,
{
    let mut channel: Option<String> = None;
    let mut user_id: Option<String> = None;

    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-c" | "--channel" => {
                channel = Some(args.next().ok_or(ConfigError::MissingValue(arg))?);
            }
            "-u" | "--user" => {
                user_id = Some(args.next().ok_or(ConfigError::MissingValue(arg))?);
            }
            "-h" | "--help" => return Err(ConfigError::Help),
            other => return Err(ConfigError::UnknownFlag(other.to_string())),
        }
    }

    Ok(Config {
        publish_key: env("PUBNUB_PUBLISH_KEY").unwrap_or_else(|| DEMO_KEY.to_string()),
        subscribe_key: env("PUBNUB_SUBSCRIBE_KEY").unwrap_or_else(|| DEMO_KEY.to_string()),
        channel: channel
            .or_else(|| env("PUBNUB_CHANNEL"))
            .unwrap_or_else(|| DEFAULT_CHANNEL.to_string()),
        user_id: user_id
            .or_else(|| env("PUBNUB_USER_ID"))
            .unwrap_or_else(|| fallback_user.to_string()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_env(_: &str) -> Option<String> {
        None
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn defaults_to_demo_keyset_and_channel() {
        let cfg = resolve(args(&[]), no_env, "guest-1").unwrap();
        assert_eq!(cfg.publish_key, "demo");
        assert_eq!(cfg.subscribe_key, "demo");
        assert_eq!(cfg.channel, DEFAULT_CHANNEL);
        assert_eq!(cfg.user_id, "guest-1");
        assert!(cfg.is_demo());
    }

    #[test]
    fn env_overrides_defaults() {
        let env = |k: &str| match k {
            "PUBNUB_PUBLISH_KEY" => Some("pub-real".to_string()),
            "PUBNUB_SUBSCRIBE_KEY" => Some("sub-real".to_string()),
            "PUBNUB_CHANNEL" => Some("ops".to_string()),
            "PUBNUB_USER_ID" => Some("brian".to_string()),
            _ => None,
        };
        let cfg = resolve(args(&[]), env, "guest-1").unwrap();
        assert_eq!(cfg.publish_key, "pub-real");
        assert_eq!(cfg.channel, "ops");
        assert_eq!(cfg.user_id, "brian");
        assert!(!cfg.is_demo());
    }

    #[test]
    fn flags_override_env() {
        let env = |k: &str| match k {
            "PUBNUB_CHANNEL" => Some("ops".to_string()),
            "PUBNUB_USER_ID" => Some("brian".to_string()),
            _ => None,
        };
        let cfg = resolve(
            args(&["--channel", "standup", "-u", "rama"]),
            env,
            "guest-1",
        )
        .unwrap();
        assert_eq!(cfg.channel, "standup");
        assert_eq!(cfg.user_id, "rama");
    }

    #[test]
    fn short_and_long_flags_agree() {
        let long = resolve(args(&["--channel", "x", "--user", "y"]), no_env, "g").unwrap();
        let short = resolve(args(&["-c", "x", "-u", "y"]), no_env, "g").unwrap();
        assert_eq!(long, short);
    }

    #[test]
    fn flag_without_value_is_an_error() {
        let err = resolve(args(&["--channel"]), no_env, "g").unwrap_err();
        assert_eq!(err, ConfigError::MissingValue("--channel".to_string()));
    }

    #[test]
    fn unknown_flag_is_an_error() {
        let err = resolve(args(&["--nope"]), no_env, "g").unwrap_err();
        assert_eq!(err, ConfigError::UnknownFlag("--nope".to_string()));
    }

    #[test]
    fn help_flag_short_circuits() {
        assert_eq!(
            resolve(args(&["-h"]), no_env, "g").unwrap_err(),
            ConfigError::Help
        );
    }

    #[test]
    fn partial_demo_keyset_is_not_demo() {
        let env = |k: &str| match k {
            "PUBNUB_PUBLISH_KEY" => Some("pub-real".to_string()),
            _ => None,
        };
        assert!(!resolve(args(&[]), env, "g").unwrap().is_demo());
    }
}
