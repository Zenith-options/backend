//! Fuzz target: cursor/pagination query-string decoding.
//!
//! `ListPositionsQuery` and `HistoryQuery` accept `?limit=&offset=`
//! query parameters via `serde_qs`/`serde_urlencoded`.  A malformed or
//! extreme value must never cause a panic; validation logic is exercised
//! here to confirm it holds for all i64-range values.
//!
//! Contract: out-of-range `limit` values are rejected with a validation
//! error (HTTP 400) rather than silently clamped, so callers can tell their
//! requested page size was not honoured.  `offset` values below zero are
//! likewise rejected.  Non-numeric values fail deserialization and are
//! rejected by the extractor.
//!
//! This target fuzzes the parsing logic independently of HTTP — it drives
//! `serde_urlencoded::from_str` directly, mirroring what axum's `Query`
//! extractor does under the hood.
#![no_main]

use libfuzzer_sys::fuzz_target;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct ListPositionsQuery {
    status: Option<String>,
    strategy_id: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct HistoryQuery {
    limit: Option<i64>,
    offset: Option<i64>,
    cursor: Option<String>,
}

const DEFAULT_LIST_LIMIT: i64 = 50;
const MIN_LIST_LIMIT: i64 = 1;
const MAX_LIST_LIMIT: i64 = 200;

/// Validates the requested page size.  Out-of-range limits are rejected with
/// a validation error (HTTP 400) instead of being silently clamped.
fn validate_limit(limit: Option<i64>) -> Result<i64, &'static str> {
    match limit {
        Some(l) if l < MIN_LIST_LIMIT => Err("limit must be >= 1"),
        Some(l) if l > MAX_LIST_LIMIT => Err("limit must be <= 200"),
        Some(l) => Ok(l),
        None => Ok(DEFAULT_LIST_LIMIT),
    }
}

/// Replicates the offset validation from the list_positions/history handlers.
/// Negative offsets are rejected with a validation error (HTTP 400), matching
/// how non-integer values are handled; they are no longer clamped to zero.
fn validate_offset(offset: Option<i64>) -> Result<i64, &'static str> {
    match offset {
        Some(o) if o < 0 => Err("offset must be >= 0"),
        Some(o) => Ok(o),
        None => Ok(0),
    }
}

fuzz_target!(|data: &[u8]| {
    let Ok(s) = std::str::from_utf8(data) else {
        return;
    };

    // 1. ListPositionsQuery — must not panic
    if let Ok(q) = serde_urlencoded::from_str::<ListPositionsQuery>(s) {
        // Out-of-range limits must be rejected, not clamped.
        match validate_limit(q.limit) {
            Ok(limit) => assert!(
                limit >= MIN_LIST_LIMIT && limit <= MAX_LIST_LIMIT,
                "limit={limit} out of bounds after validation"
            ),
            Err(_) => assert!(
                q.limit
                    .map(|l| l < MIN_LIST_LIMIT || l > MAX_LIST_LIMIT)
                    .unwrap_or(false),
                "limit rejected but was in range"
            ),
        }

        // Negative offsets must be rejected, not clamped.
        match validate_offset(q.offset) {
            Ok(offset) => assert!(
                offset >= 0,
                "offset={offset} should be >= 0 after validation"
            ),
            Err(_) => assert!(
                q.offset.map(|o| o < 0).unwrap_or(false),
                "offset rejected but was not negative"
            ),
        }
    }

    // 2. HistoryQuery — same treatment
    if let Ok(q) = serde_urlencoded::from_str::<HistoryQuery>(s) {
        match validate_limit(q.limit) {
            Ok(limit) => assert!(limit >= MIN_LIST_LIMIT && limit <= MAX_LIST_LIMIT),
            Err(_) => assert!(
                q.limit
                    .map(|l| l < MIN_LIST_LIMIT || l > MAX_LIST_LIMIT)
                    .unwrap_or(false)
            ),
        }

        match validate_offset(q.offset) {
            Ok(offset) => assert!(offset >= 0),
            Err(_) => assert!(q.offset.map(|o| o < 0).unwrap_or(false)),
        }

        // Cursor normalization: absent/empty/whitespace-only means the
        // first page; anything else survives trimmed and non-empty, to
        // be validated (and rejected with a 400 if malformed) by decode.
        let normalized =
            zenith_backend::pagination::normalize_cursor(q.cursor.as_deref());
        match q.cursor.as_deref() {
            None => assert!(normalized.is_none()),
            Some(raw) if raw.trim().is_empty() => assert!(
                normalized.is_none(),
                "empty/whitespace cursor {raw:?} must normalize to absent"
            ),
            Some(raw) => assert_eq!(normalized, Some(raw.trim())),
        }
    }
});
