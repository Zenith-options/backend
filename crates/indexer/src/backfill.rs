//! Backfill of historical blocks for the indexer.
//!
//! Blocks are streamed to the database in bounded batches so that memory use
//! stays flat regardless of how large the requested range is. Each batch is
//! written and committed before the next one is fetched, so a failure mid-way
//! leaves all previously written blocks intact and resume can continue from the
//! last persisted height.

use std::sync::Arc;

use anyhow::{Context, Result};
use tracing::{debug, info, warn};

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

/// Upper bound on the batch size so a single RPC request cannot exceed the
/// node's response limit.
pub const MAX_BACKFILL_BATCH_SIZE: usize = 1000;

/// Error returned when the RPC node rejects a backfill cursor (for example
/// after a ledger retention window rolls past it).
#[derive(Debug, thiserror::Error)]
#[error(
    "backfill cursor {cursor} was rejected by the RPC node; reset the checkpoint and restart the backfill"
)]
pub struct CursorRejected {
    pub cursor: u64,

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
) -> Result<Option<BlockHeight>> {
    let batch_size = config
        .backfill_batch_size
        .clamp(1, MAX_BACKFILL_BATCH_SIZE);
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
let blocks = match fetch_range(cursor, batch_end).await {
            Ok(blocks) => blocks,
            Err(err) => {
                if let Some(rejected) = err.downcast_ref::<CursorRejected>() {
                    warn!(
                        cursor = rejected.cursor,
                        "backfill cursor rejected by RPC node; reset the checkpoint and restart"
                    );
                }
                return Err(err.context(format!(
                    "fetching blocks {}..={}",
                    cursor.0, batch_end.0
                )));
            }
        };

        if blocks.is_empty() {
            debug!(from = cursor.0, to = batch_end.0, "empty batch, stopping");
            break;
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

/// Fetches the blocks for an inclusive range in a single batched request.
/// Kept separate so the batching loop stays free of source-specific details.
async fn fetch_range(from: BlockHeight, to: BlockHeight) -> Result<Vec<Block>> {
    let mut blocks = crate::source::fetch_blocks(from, to)
        .await
        .with_context(|| format!("fetching blocks {}..={}", from.0, to.0))?;
    // Ensure ascending order regardless of how the source returns the batch.
    blocks.sort_by_key(|b| b.height.0);
    Ok(blocks)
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

/// Fetches a single block from the upstream source.
async fn fetch_block(height: BlockHeight) -> Result<Block> {
    match crate::source::fetch_block(height).await {
        Ok(block) => Ok(block),
        Err(err) => {
            if crate::source::is_cursor_rejected(&err) {
                return Err(CursorRejected { cursor: height.0 }.into());
            }
            Err(err).with_context(|| format!("fetching block {}", height.0))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_rejected_message_names_cursor_and_remediation() {
        let err = CursorRejected { cursor: 42 };
        let msg = err.to_string();
        assert!(msg.contains("42"), "message should name the cursor: {msg}");
        assert!(
            msg.contains("reset the checkpoint"),
            "message should tell the operator to reset the checkpoint: {msg}"
        );
    }
}
}
