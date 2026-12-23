use std::env;

/// Default number of blocks written per batch during backfill.
const DEFAULT_BACKFILL_BATCH_SIZE: usize = 500;

#[derive(Debug, Clone)]
pub struct IndexerConfig {
    pub database_url: String,
    pub rpc_url: String,
    pub start_block: u64,
    pub backfill_batch_size: usize,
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

        Self {
            database_url: env::var("DATABASE_URL").expect("DATABASE_URL must be set"),
            rpc_url: env::var("RPC_URL").expect("RPC_URL must be set"),
            start_block,
            backfill_batch_size,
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
        }
    }
}
