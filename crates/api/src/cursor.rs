use std::sync::OnceLock;

use regex::Regex;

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
