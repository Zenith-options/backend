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

impl IndexerConfig {
    pub fn from_env() -> Self {
        let backfill_batch_size =
            match env_or("INDEXER_BACKFILL_BATCH_SIZE", DEFAULT_BACKFILL_BATCH_SIZE) {
                0 => {
                    warn!(
                        default = DEFAULT_BACKFILL_BATCH_SIZE,
                        "INDEXER_BACKFILL_BATCH_SIZE must be positive, using the default"
                    );
                    DEFAULT_BACKFILL_BATCH_SIZE
                }
                size => size,
            };

        // Zero is a valid value here: it turns progress lines off.
        let backfill_progress_blocks = env::var("INDEXER_BACKFILL_PROGRESS_BLOCKS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(DEFAULT_BACKFILL_PROGRESS_BLOCKS);

        Self {
            database_url: env::var("DATABASE_URL").expect("DATABASE_URL must be set"),
            rpc_url: env::var("RPC_URL").expect("RPC_URL must be set"),
            start_block: env_or("START_BLOCK", 0),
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
