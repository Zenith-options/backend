//! Backfill of historical blocks for the indexer.
//!
//! Blocks are streamed to the database in bounded batches so that memory use
//! stays flat regardless of how large the requested range is. Each batch is
//! written and committed before the next one is fetched, so a failure mid-way
//! leaves all previously written blocks intact and resume can continue from the
//! last persisted height.

use std::future::Future;
use std::sync::Arc;

use anyhow::{Context, Result};
use tracing::{debug, error, info, warn};

use crate::config::IndexerConfig;
use crate::store::BlockStore;
use crate::types::{Block, BlockHeight};

/// Default number of blocks written per batch when none is configured.
pub const DEFAULT_BACKFILL_BATCH_SIZE: usize = 500;

/// Summary of a completed backfill run.
#[derive(Debug, Clone, Default)]
pub struct BackfillSummary {
    /// Height of the last block successfully written, if any.
    pub last_written: Option<BlockHeight>,
    /// Number of blocks skipped because they could not be parsed.
    pub skipped: usize,
}

/// Streams blocks in `[from, to]` to the store in bounded batches.
///
/// Returns a summary of the run. On error the caller can resume from the
/// returned/known last written height without losing already-persisted blocks.
/// Per-block parse failures are recorded and skipped; transport and database
/// errors still abort the run.
pub async fn run_backfill(
    config: &IndexerConfig,
    store: Arc<dyn BlockStore>,
    from: BlockHeight,
    to: BlockHeight,
) -> Result<BackfillSummary> {
    run_backfill_with(config, store, from, to, fetch_block).await
}

/// [`run_backfill`] with the block source passed in, so tests can inject failures.
async fn run_backfill_with<F, Fut>(
    config: &IndexerConfig,
    store: Arc<dyn BlockStore>,
    from: BlockHeight,
    to: BlockHeight,
    fetch: F,
) -> Result<BackfillSummary>
where
    F: Fn(BlockHeight) -> Fut,
    Fut: Future<Output = Result<Block>>,
{
    let batch_size = config.backfill_batch_size.max(1);
    info!(
        from = from.0,
        to = to.0,
        batch_size,
        "starting backfill in bounded batches"
    );

    let mut last_written: Option<BlockHeight> = None;
    let mut skipped: usize = 0;
    let mut cursor = from;

    while cursor <= to {
        let batch_end = BlockHeight(cursor.0.saturating_add(batch_size as u64 - 1).min(to.0));

        // Fetch only this batch's blocks; nothing accumulates across iterations.
        let blocks = fetch_range(cursor, batch_end, &mut skipped, &fetch)
            .await
            .with_context(|| format!("fetching blocks {}..={}", cursor.0, batch_end.0))
            .inspect_err(|err| log_abort(err, cursor, batch_end, last_written))?;

        if let Some(batch_last) = blocks.last().map(|b| b.height) {
            // Write and commit this batch before moving on. A failure here leaves
            // earlier batches persisted, so resume continues from `last_written`.
            store
                .write_batch(&blocks)
                .await
                .with_context(|| format!("writing batch {}..={}", cursor.0, batch_end.0))
                .inspect_err(|err| log_abort(err, cursor, batch_end, last_written))?;

            last_written = Some(batch_last);
            debug!(last = batch_last.0, "batch written");
        } else {
            // Later batches may still be good, so this must not end the run.
            warn!(
                from = cursor.0,
                to = batch_end.0,
                "every block in the batch was malformed, nothing written"
            );
        }

        if batch_end >= to {
            break;
        }
        cursor = BlockHeight(batch_end.0.saturating_add(1));
    }

    if let Some(last) = last_written {
        info!(last = last.0, skipped, "backfill complete");
    } else {
        warn!(skipped, "backfill produced no blocks");
    }

    Ok(BackfillSummary {
        last_written,
        skipped,
    })
}

/// Logs the batch that aborted a run and where the persisted blocks end.
fn log_abort(
    err: &anyhow::Error,
    from: BlockHeight,
    to: BlockHeight,
    last_written: Option<BlockHeight>,
) {
    error!(
        from = from.0,
        to = to.0,
        last_written = last_written.map(|height| height.0),
        error = %format_args!("{err:#}"),
        "backfill aborted"
    );
}

/// Fetches the blocks for an inclusive range. Kept separate so the batching
/// loop stays free of source-specific details.
///
/// Per-block parse failures are logged and skipped; transport errors abort.
async fn fetch_range<F, Fut>(
    from: BlockHeight,
    to: BlockHeight,
    skipped: &mut usize,
    fetch: &F,
) -> Result<Vec<Block>>
where
    F: Fn(BlockHeight) -> Fut,
    Fut: Future<Output = Result<Block>>,
{
    let mut blocks = Vec::with_capacity((to.0.saturating_sub(from.0) + 1) as usize);
    let mut height = from;
    while height <= to {
        match fetch(height).await {
            Ok(block) => blocks.push(block),
            Err(err) if is_parse_error(&err) => {
                warn!(height = height.0, error = %err, "skipping malformed block");
                *skipped += 1;
            }
            Err(err) => return Err(err),
        }
        height = BlockHeight(height.0.saturating_add(1));
    }
    Ok(blocks)
}

/// Fetches a single block from the upstream source.
async fn fetch_block(height: BlockHeight) -> Result<Block> {
    crate::source::fetch_block(height)
        .await
        .with_context(|| format!("fetching block {}", height.0))
}

/// Returns true when the error represents a per-block parse failure that can be
/// skipped, as opposed to a transport or database error that must abort.
fn is_parse_error(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| {
        cause
            .downcast_ref::<crate::source::ParseError>()
            .is_some()
    })
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::Mutex;

    use super::*;

    struct UnusedStore;

    #[async_trait::async_trait]
    impl BlockStore for UnusedStore {
        async fn write_batch(&self, _blocks: &[Block]) -> Result<()> {
            panic!("nothing was fetched, so nothing should be written");
        }
    }

    #[derive(Clone, Default)]
    struct LogBuffer(Arc<Mutex<Vec<u8>>>);

    impl io::Write for LogBuffer {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn rpc_failure_is_logged_with_its_range_and_returned() {
        let logs = LogBuffer::default();
        let writer = logs.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        let _guard = tracing::subscriber::set_default(subscriber);

        let err = run_backfill_with(
            &IndexerConfig::default(),
            Arc::new(UnusedStore),
            BlockHeight(40),
            BlockHeight(42),
            |_| async { Err(anyhow::anyhow!("rpc unavailable")) },
        )
        .await
        .expect_err("an RPC failure must fail the run");
        assert!(format!("{err:#}").contains("rpc unavailable"));

        let logs = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
        let line = logs
            .lines()
            .find(|line| line.contains("backfill aborted"))
            .expect("the failure must be logged");
        for expected in ["ERROR", "from=40", "to=42", "rpc unavailable"] {
            assert!(line.contains(expected), "missing {expected:?} in {line}");
        }
    }
}
