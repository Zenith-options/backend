//! Backfill of historical blocks for the indexer.
//!
//! Blocks are streamed to the database in bounded batches so that memory use
//! stays flat regardless of how large the requested range is. Each batch is
//! written and committed before the next one is fetched, so a failure mid-way
//! leaves all previously written blocks intact and resume can continue from the
//! last persisted height.

use std::future::Future;
use std::sync::Arc;
use std::time::Instant;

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

/// Logs how far a backfill has advanced, at most once per `interval` blocks.
struct ProgressReporter {
    /// Blocks between two lines; zero disables reporting.
    interval: u64,
    target: BlockHeight,
    started: Instant,
    /// Blocks processed so far, including skipped ones.
    processed: u64,
    /// Value of `processed` when the last line was logged.
    last_logged: u64,
}

impl ProgressReporter {
    fn new(interval: u64, target: BlockHeight) -> Self {
        Self {
            interval,
            target,
            started: Instant::now(),
            processed: 0,
            last_logged: 0,
        }
    }

    /// Records a finished batch of `count` blocks ending at `last`, and logs a
    /// progress line if one is due.
    fn batch_done(&mut self, last: BlockHeight, count: u64) {
        if self.advance(last, count) {
            info!(
                last_processed = last.0,
                target_block = self.target.0,
                elapsed_secs = self.started.elapsed().as_secs(),
                "backfill progress"
            );
        }
    }

    /// Returns whether a line is due: an interval has passed, or a run that has
    /// already logged reached its target, so its last line never stops short.
    fn advance(&mut self, last: BlockHeight, count: u64) -> bool {
        self.processed += count;
        let interval_passed = self.processed - self.last_logged >= self.interval;
        let finishing = self.last_logged > 0 && last >= self.target;
        let due = self.interval > 0 && (interval_passed || finishing);
        if due {
            self.last_logged = self.processed;
        }
        due
    }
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
    let mut progress = ProgressReporter::new(config.backfill_progress_blocks, to);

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

// Write and commit this batch before moving on. A failure here leaves
        // earlier batches persisted, so resume continues from `last_written`.
        store
            .write_batch(&blocks)
            .await
            .with_context(|| format!("writing batch {}..={}", cursor.0, batch_end.0))?;

        let batch_last = blocks.last().map(|b| b.height).unwrap_or(batch_end);
        last_written = Some(batch_last);
        debug!(last = batch_last.0, "batch written");
        progress.batch_done(batch_end, batch_end.0 - cursor.0 + 1);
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

    /// Heights at which a run over `1..=target` logs a progress line.
    fn logged_at(interval: u64, batch: u64, target: u64) -> Vec<u64> {
        let mut progress = ProgressReporter::new(interval, BlockHeight(target));
        let mut logged = Vec::new();
        let mut done = 0;
        while done < target {
            let count = batch.min(target - done);
            done += count;
            if progress.advance(BlockHeight(done), count) {
                logged.push(done);
            }
        }
        logged
    }

    #[test]
    fn long_runs_log_every_interval_and_at_the_target() {
        assert_eq!(logged_at(1_000, 500, 2_700), [1_000, 2_000, 2_700]);
        assert_eq!(logged_at(1_000, 500, 1_001), [1_000, 1_001]);
        assert_eq!(logged_at(1_000, 500, 2_000), [1_000, 2_000]);
    }

    #[test]
    fn intervals_smaller_than_a_batch_log_once_per_batch() {
        assert_eq!(logged_at(10, 500, 1_200), [500, 1_000, 1_200]);
    }

    #[test]
    fn short_runs_and_a_zero_interval_log_nothing() {
        assert!(logged_at(1_000, 500, 999).is_empty());
        assert!(logged_at(0, 500, 5_000).is_empty());
    }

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
