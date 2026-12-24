use serde::Deserialize;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::time::Duration;

#[derive(Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    pub bind_address: String,
    pub database_url: String,
    pub nonce_ttl_secs: i64,
    pub session_ttl_secs: i64,
    pub max_pct_move_per_tick: f64,
    pub auth_rate_limit_per_second: u64,
    pub auth_rate_limit_burst: u32,
    pub mutation_rate_limit_per_second: u64,
    pub mutation_rate_limit_burst: u32,
    pub seeded_prices: HashMap<String, f64>,
    pub seeded_vols: HashMap<String, f64>,
    pub deprecated_routes: Vec<String>,
    pub deprecation_timestamp: Option<u64>,
    pub sunset_date: Option<String>,
    pub channel_accounts: Vec<String>,
    pub channel_lease_ttl_secs: u64,
    pub channel_sequence_reservation_batch: u32,
    pub channel_min_xlm_reserve: i64,
    pub channel_health_check_interval_secs: u64,
    pub oracle_fetch_timeout_secs: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            bind_address: "0.0.0.0:8081".into(),
            database_url: "sqlite://zenith.db".into(),
            nonce_ttl_secs: 5 * 60,
            session_ttl_secs: 24 * 60 * 60,
            max_pct_move_per_tick: 0.003,
            auth_rate_limit_per_second: 2,
            auth_rate_limit_burst: 10,
            mutation_rate_limit_per_second: 5,
            mutation_rate_limit_burst: 20,
            seeded_prices: HashMap::from([
                ("XLM".into(), 0.1182),
                ("BTC".into(), 67420.50),
                ("ETH".into(), 3512.80),
                ("SOL".into(), 182.45),
            ]),
            seeded_vols: HashMap::from([
                ("XLM".into(), 0.82),
                ("BTC".into(), 0.65),
                ("ETH".into(), 0.72),
                ("SOL".into(), 0.91),
            ]),
            deprecated_routes: Vec::new(),
            deprecation_timestamp: None,
            sunset_date: None,
            channel_accounts: Vec::new(),
            channel_lease_ttl_secs: 30,
            channel_sequence_reservation_batch: 8,
            channel_min_xlm_reserve: 10_000_000,
            channel_health_check_interval_secs: 60,
            oracle_fetch_timeout_secs: 5,
        }
    }
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("bind_address", &self.bind_address)
            .field("database_url", &"[REDACTED]")
            .field("nonce_ttl_secs", &self.nonce_ttl_secs)
            .field("session_ttl_secs", &self.session_ttl_secs)
            .field("max_pct_move_per_tick", &self.max_pct_move_per_tick)
            .field(
                "auth_rate_limit_per_second",
                &self.auth_rate_limit_per_second,
            )
            .field("auth_rate_limit_burst", &self.auth_rate_limit_burst)
            .field(
                "mutation_rate_limit_per_second",
                &self.mutation_rate_limit_per_second,
            )
            .field("mutation_rate_limit_burst", &self.mutation_rate_limit_burst)
            .field("seeded_prices", &self.seeded_prices)
            .field("seeded_vols", &self.seeded_vols)
            .field("deprecated_routes", &self.deprecated_routes)
            .field("deprecation_timestamp", &self.deprecation_timestamp)
            .field("sunset_date", &self.sunset_date)
            .field("channel_accounts", &self.channel_accounts)
            .field("channel_lease_ttl_secs", &self.channel_lease_ttl_secs)
            .field(
                "channel_sequence_reservation_batch",
                &self.channel_sequence_reservation_batch,
            )
            .field("channel_min_xlm_reserve", &self.channel_min_xlm_reserve)
            .field(
                "channel_health_check_interval_secs",
                &self.channel_health_check_interval_secs,
            )
            .field("oracle_fetch_timeout_secs", &self.oracle_fetch_timeout_secs)
            .finish()
    }
}

impl Config {
    pub fn load() -> Result<Self, String> {
        Self::load_from(std::env::args().skip(1), std::env::vars())
    }

    fn load_from(
        args: impl IntoIterator<Item = String>,
        env: impl IntoIterator<Item = (String, String)>,
    ) -> Result<Self, String> {
        let args: Vec<String> = args.into_iter().collect();
        let mut config_path = None;
        let mut cli = HashMap::new();
        let mut iter = args.into_iter();
        while let Some(arg) = iter.next() {
            if arg == "--config" {
                config_path = Some(iter.next().ok_or("--config requires a path")?);
            } else if let Some((key, value)) =
                arg.strip_prefix("--").and_then(|s| s.split_once('='))
            {
                cli.insert(
                    key.replace('-', "_").to_ascii_uppercase(),
                    value.to_string(),
                );
            } else if let Some(key) = arg.strip_prefix("--") {
                let value = iter
                    .next()
                    .ok_or_else(|| format!("--{key} requires a value"))?;
                cli.insert(key.replace('-', "_").to_ascii_uppercase(), value);
            } else {
                return Err(format!("unexpected argument: {arg}"));
            }
        }

        let mut config = Config::default();
        if let Some(path) = config_path {
            let contents = std::fs::read_to_string(&path)
                .map_err(|e| format!("failed to read config file {path}: {e}"))?;
            config = toml::from_str(&contents)
                .map_err(|e| format!("invalid config file {path}: {e}"))?;
        }

        let env: Vec<_> = env.into_iter().collect();
        if let Some((_, value)) = env.iter().find(|(key, _)| key == "DATABASE_URL") {
            config.database_url = require_non_empty("DATABASE_URL", value)?;
        }
        for (key, value) in env {
            if let Some(key) = key.strip_prefix("ZENITH_") {
                if value.trim().is_empty() {
                    // An empty optional key is treated as unset, so its
                    // default (or `None`) stands. The required database URL
                    // is the exception: naming it with an empty value is a
                    // load-time error, not a silent fallback.
                    if key == "DATABASE_URL" {
                        return Err(empty_value_error("DATABASE_URL"));
                    }
                    continue;
                }
                config.set(key, &value)?;
            }
        }
        for (key, value) in cli {
            config.set(&key, &value)?;
        }
        config.validate()?;
        Ok(config)
    }

    fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        if value.trim().is_empty() {
            return match key {
                "DATABASE_URL" | "BIND_ADDRESS" => Err(empty_value_error(key)),
                "SUNSET_DATE" => {
                    self.sunset_date = None;
                    Ok(())
                }
                "DEPRECATION_TIMESTAMP" => {
                    self.deprecation_timestamp = None;
                    Ok(())
                }
                // Every other known key has a default, so an empty value
                // leaves that default in place, exactly as if unset.
                "NONCE_TTL_SECS"
                | "SESSION_TTL_SECS"
                | "MAX_PCT_MOVE_PER_TICK"
                | "AUTH_RATE_LIMIT_PER_SECOND"
                | "AUTH_RATE_LIMIT_BURST"
                | "MUTATION_RATE_LIMIT_PER_SECOND"
                | "MUTATION_RATE_LIMIT_BURST"
                | "SEEDED_PRICES"
                | "SEEDED_VOLS"
                | "DEPRECATED_ROUTES"
                | "CHANNEL_ACCOUNTS"
                | "CHANNEL_LEASE_TTL_SECS"
                | "CHANNEL_SEQUENCE_RESERVATION_BATCH"
                | "CHANNEL_MIN_XLM_RESERVE"
                | "CHANNEL_HEALTH_CHECK_INTERVAL_SECS"
                | "ORACLE_FETCH_TIMEOUT_SECS" => Ok(()),
                _ => Err(format!("unknown config key: {key}")),
            };
        }
        macro_rules! parse {
            ($field:ident, $type:ty) => {{
                self.$field = value.parse::<$type>().map_err(|_| {
                    format!("invalid value for {}: expected {}", key, stringify!($type))
                })?;
            }};
        }
        match key {
            "BIND_ADDRESS" => self.bind_address = value.trim().into(),
            "DATABASE_URL" => self.database_url = value.trim().into(),
            "NONCE_TTL_SECS" => parse!(nonce_ttl_secs, i64),
            "SESSION_TTL_SECS" => parse!(session_ttl_secs, i64),
            "MAX_PCT_MOVE_PER_TICK" => parse!(max_pct_move_per_tick, f64),
            "AUTH_RATE_LIMIT_PER_SECOND" => parse!(auth_rate_limit_per_second, u64),
            "AUTH_RATE_LIMIT_BURST" => parse!(auth_rate_limit_burst, u32),
            "MUTATION_RATE_LIMIT_PER_SECOND" => parse!(mutation_rate_limit_per_second, u64),
            "MUTATION_RATE_LIMIT_BURST" => parse!(mutation_rate_limit_burst, u32),
            "SEEDED_PRICES" => {
                self.seeded_prices = serde_json::from_str(value)
                    .map_err(|e| format!("invalid value for {key}: {e}"))?
            }
            "SEEDED_VOLS" => {
                self.seeded_vols = serde_json::from_str(value)
                    .map_err(|e| format!("invalid value for {key}: {e}"))?
            }
            "DEPRECATED_ROUTES" => {
                self.deprecated_routes = serde_json::from_str(value)
                    .map_err(|e| format!("invalid value for {key}: {e}"))?
            }
            "DEPRECATION_TIMESTAMP" => {
                self.deprecation_timestamp = Some(
                    value
                        .parse()
                        .map_err(|_| format!("invalid value for {key}: expected Unix timestamp"))?,
                )
            }
            "SUNSET_DATE" => self.sunset_date = Some(value.into()),
            "CHANNEL_ACCOUNTS" => {
                self.channel_accounts = serde_json::from_str(value)
                    .map_err(|e| format!("invalid value for {key}: {e}"))?
            }
            "CHANNEL_LEASE_TTL_SECS" => parse!(channel_lease_ttl_secs, u64),
            "CHANNEL_SEQUENCE_RESERVATION_BATCH" => {
                parse!(channel_sequence_reservation_batch, u32)
            }
            "CHANNEL_MIN_XLM_RESERVE" => parse!(channel_min_xlm_reserve, i64),
            "CHANNEL_HEALTH_CHECK_INTERVAL_SECS" => {
                parse!(channel_health_check_interval_secs, u64)
            }
            "ORACLE_FETCH_TIMEOUT_SECS" => parse!(oracle_fetch_timeout_secs, u64),
            _ => return Err(format!("unknown config key: {key}")),
        }
        Ok(())
    }

    pub fn oracle_fetch_timeout(&self) -> Duration {
        Duration::from_secs(self.oracle_fetch_timeout_secs)
    }

    fn validate(&self) -> Result<(), String> {
        if self.database_url.trim().is_empty() {
            return Err(empty_value_error("DATABASE_URL"));
        }
        if self.bind_address.trim().is_empty() {
            return Err(empty_value_error("ZENITH_BIND_ADDRESS"));
        }
        if self.oracle_fetch_timeout_secs == 0 {
            return Err("oracle_fetch_timeout_secs must be greater than zero".into());
        }
        Ok(())
    }
}

/// Load-time error for a required key that is present but empty, naming the
/// key so the operator does not have to guess from a later pool or bind
/// failure which value was missing.
fn empty_value_error(key: &str) -> String {
    format!("{key} must not be empty: set {key} to a non-empty value or unset it")
}

/// Returns the trimmed value, or an error naming `key` when it is empty or
/// whitespace-only.
fn require_non_empty(key: &str, value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        Err(empty_value_error(key))
    } else {
        Ok(trimmed.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(env: Vec<(&str, &str)>) -> Result<Config, String> {
        Config::load_from(
            Vec::<String>::new(),
            env.into_iter()
                .map(|(k, v)| (k.to_owned(), v.to_owned())),
        )
    }

    #[test]
    fn empty_database_url_is_rejected_at_load_time_naming_the_key() {
        let err = load(vec![("DATABASE_URL", "")]).unwrap_err();
        assert!(err.contains("DATABASE_URL"), "error must name the key: {err}");
    }

    #[test]
    fn whitespace_only_database_url_is_rejected_naming_the_key() {
        let err = load(vec![("DATABASE_URL", "   ")]).unwrap_err();
        assert!(err.contains("DATABASE_URL"), "error must name the key: {err}");
    }

    #[test]
    fn empty_zenith_database_url_is_rejected_naming_the_key() {
        let err = load(vec![("ZENITH_DATABASE_URL", "")]).unwrap_err();
        assert!(err.contains("DATABASE_URL"), "error must name the key: {err}");
    }

    #[test]
    fn empty_optional_keys_are_treated_as_unset() {
        let config = load(vec![
            ("ZENITH_NONCE_TTL_SECS", ""),
            ("ZENITH_SUNSET_DATE", "  "),
            ("ZENITH_DEPRECATION_TIMESTAMP", ""),
            ("ZENITH_BIND_ADDRESS", ""),
        ])
        .expect("empty optional keys must not fail loading");
        let defaults = Config::default();
        assert_eq!(config.nonce_ttl_secs, defaults.nonce_ttl_secs);
        assert_eq!(config.sunset_date, None);
        assert_eq!(config.deprecation_timestamp, None);
        assert_eq!(config.bind_address, defaults.bind_address);
    }

    #[test]
    fn valid_database_url_loads_unchanged_apart_from_trimming() {
        let config = load(vec![("DATABASE_URL", "  postgres://localhost/zenith  ")])
            .expect("valid config must load");
        assert_eq!(config.database_url, "postgres://localhost/zenith");
    }

    #[test]
    fn empty_required_value_from_any_source_fails_validation() {
        // Covers the TOML config-file path, which bypasses `set`.
        let config = Config {
            database_url: " ".into(),
            ..Config::default()
        };
        let err = config.validate().unwrap_err();
        assert!(err.contains("DATABASE_URL"), "error must name the key: {err}");

        let config = Config {
            bind_address: String::new(),
            ..Config::default()
        };
        let err = config.validate().unwrap_err();
        assert!(
            err.contains("ZENITH_BIND_ADDRESS"),
            "error must name the key: {err}"
        );
    }

    #[test]
    fn empty_cli_database_url_is_rejected_naming_the_key() {
        let err = Config::load_from(
            vec!["--database-url=".to_owned()],
            Vec::<(String, String)>::new(),
        )
        .unwrap_err();
        assert!(err.contains("DATABASE_URL"), "error must name the key: {err}");
    }
}
