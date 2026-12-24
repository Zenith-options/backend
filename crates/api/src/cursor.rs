use std::sync::OnceLock;

use regex::Regex;

/// Cursor used to paginate list endpoints.
///
/// `total` is optional for backward compatibility: cursors issued before
/// totals were embedded in the cursor will decode with `total: None` and
/// callers should fall back to running the count query.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListCursor {
    pub offset: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
}

impl ListCursor {
    pub fn new(offset: i64, total: Option<i64>) -> Self {
        Self { offset, total }
    }

    /// Returns the total carried by this cursor, if any.
    pub fn total(&self) -> Option<i64> {
        self.total
    }
}

/// Cached regex used to validate cursor strings.
///
/// The pattern is constant, so it is compiled once on first use instead of
/// on every request.
fn cursor_regex() -> &'static Regex {
    static CURSOR_REGEX: OnceLock<Regex> = OnceLock::new();
    CURSOR_REGEX.get_or_init(|| {
        Regex::new(r"^[A-Za-z0-9_-]+$").expect("cursor regex should compile")
    })
}

/// Validate a cursor string against the cached cursor pattern.
///
/// Returns the same error message as the previous inline `Regex::new`
/// implementation so callers observe byte-for-byte identical behaviour.
pub fn validate_cursor(cursor: &str) -> Result<(), String> {
    if cursor_regex().is_match(cursor) {
        Ok(())
    } else {
        Err(format!("invalid cursor: {cursor}"))
    }
}
