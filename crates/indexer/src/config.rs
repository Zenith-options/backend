use std::env;
use std::fmt::Display;
use std::str::FromStr;

use tracing::warn;

/// Default number of blocks written per batch during backfill.
const DEFAULT_BACKFILL_BATCH_SIZE: usize = 500;

/// Default number of blocks between backfill progress lines.
const DEFAULT_BACKFILL_PROGRESS_BLOCKS: u64 = 1_000;

#[derive(Debug, Clone)]
pub struct IndexerConfig {
    pub database_url: String,
    pub rpc_url: String,
    pub start_block: u64,
    pub backfill_batch_size: usize,
    /// Blocks between backfill progress lines; zero disables them.
    pub backfill_progress_blocks: u64,
}

/// Returns the trimmed value, or an error naming `key` when the variable is
/// unset, empty, or whitespace-only. An empty required value must fail at
/// load time naming the key, not later as an unrelated connection error.
fn require_non_empty(key: &str, value: Option<String>) -> Result<String, String> {
    match value {
        Some(value) if !value.trim().is_empty() => Ok(value.trim().to_owned()),
        _ => Err(format!(
            "{key} must be set and must not be empty: set {key} to a non-empty value"
        )),
    }
}

fn required_env(key: &str) -> String {
    require_non_empty(key, env::var(key).ok()).unwrap_or_else(|err| panic!("{err}"))
}

/// An optional variable set to an empty or whitespace-only value is treated
/// as unset.
fn optional_env(key: &str) -> Option<String> {
    env::var(key).ok().filter(|value| !value.trim().is_empty())
}

impl IndexerConfig {
    pub fn from_env() -> Self {
let backfill_batch_size = match env::var("INDEXER_BACKFILL_BATCH_SIZE") {
            Ok(raw) => match raw.parse::<usize>() {
                Ok(v) if v > 0 => v,
                Ok(v) => {
                    eprintln!(
                        "warn: INDEXER_BACKFILL_BATCH_SIZE={v} is not positive; falling back to default {DEFAULT_BACKFILL_BATCH_SIZE}"
                    );
                    DEFAULT_BACKFILL_BATCH_SIZE
                }
                Err(err) => {
                    eprintln!(
                        "warn: failed to parse INDEXER_BACKFILL_BATCH_SIZE={raw:?}: {err}; falling back to default {DEFAULT_BACKFILL_BATCH_SIZE}"
                    );
                    DEFAULT_BACKFILL_BATCH_SIZE
                }
            },
            Err(env::VarError::NotPresent) => DEFAULT_BACKFILL_BATCH_SIZE,
            Err(err) => {
                eprintln!(
                    "warn: failed to read INDEXER_BACKFILL_BATCH_SIZE: {err}; falling back to default {DEFAULT_BACKFILL_BATCH_SIZE}"
                );
                DEFAULT_BACKFILL_BATCH_SIZE
            }
        };

        let start_block = match env::var("START_BLOCK") {
            Ok(raw) => match raw.parse::<u64>() {
                Ok(v) => v,
                Err(err) => {
                    eprintln!(
                        "warn: failed to parse START_BLOCK={raw:?}: {err}; falling back to 0"
                    );
                    0
                }
            },
            Err(env::VarError::NotPresent) => 0,
            Err(err) => {
                eprintln!("warn: failed to read START_BLOCK: {err}; falling back to 0");
                0
            }
        };

        // Zero is a valid value here: it turns progress lines off.
        let backfill_progress_blocks = env::var("INDEXER_BACKFILL_PROGRESS_BLOCKS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(DEFAULT_BACKFILL_PROGRESS_BLOCKS);

        Self {
database_url: env::var("DATABASE_URL").expect("DATABASE_URL must be set"),
            rpc_url: env::var("RPC_URL").expect("RPC_URL must be set"),
            start_block,
            backfill_batch_size,
            backfill_progress_blocks,
        }
    }
}

/// Reads an optional setting, logging a value that is set but unusable instead
/// of silently replacing it with the default.
fn env_or<T>(name: &str, default: T) -> T
where
    T: FromStr + Display,
    T::Err: Display,
{
    match env::var(name) {
        Ok(value) => value.parse().unwrap_or_else(|error| {
            warn!(name, %value, %error, %default, "invalid setting, using the default");
            default
        }),
        Err(env::VarError::NotPresent) => default,
        Err(error) => {
            warn!(name, %error, %default, "unreadable setting, using the default");
            default
        }
    }
}

impl Default for IndexerConfig {
    fn default() -> Self {
        Self {
            database_url: String::new(),
            rpc_url: String::new(),
            start_block: 0,
            backfill_batch_size: DEFAULT_BACKFILL_BATCH_SIZE,
            backfill_progress_blocks: DEFAULT_BACKFILL_PROGRESS_BLOCKS,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_required_value_is_rejected_naming_the_key() {
        for value in [None, Some(String::new()), Some("   ".to_owned())] {
            let err = require_non_empty("DATABASE_URL", value).unwrap_err();
            assert!(err.contains("DATABASE_URL"), "error must name the key: {err}");
        }
    }

    #[test]
    fn non_empty_required_value_is_returned_trimmed() {
        assert_eq!(
            require_non_empty("RPC_URL", Some("  https://rpc.example  ".into())).unwrap(),
            "https://rpc.example"
        );
    }
}
