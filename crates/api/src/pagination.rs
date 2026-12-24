use serde::{Deserialize, Serialize};

/// Cursor used to paginate list endpoints.
///
/// `total` is optional for backward compatibility with cursors issued before
/// totals were embedded; when absent, callers should fall back to running a
/// count query.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Cursor {
    pub offset: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
}

impl Cursor {
    pub fn new(offset: i64, total: Option<i64>) -> Self {
        Self { offset, total }
    }

    pub fn encode(&self) -> String {
        let json = serde_json::to_vec(self).expect("cursor serialization cannot fail");
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(json)
    }

    pub fn decode(raw: &str) -> Result<Self, CursorError> {
        let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(raw)
            .map_err(|_| CursorError::InvalidEncoding)?;
        serde_json::from_slice(&bytes).map_err(|_| CursorError::InvalidPayload)
    }

    /// Returns the total carried by this cursor, if any.
    pub fn total(&self) -> Option<i64> {
        self.total
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CursorError {
    #[error("invalid cursor encoding")]
    InvalidEncoding,
    #[error("invalid cursor payload")]
    InvalidPayload,
}

/// Resolve the total for a paginated response.
///
/// If the incoming cursor already carries a total, reuse it and skip the
/// count query. Otherwise run `count` (typically a `SELECT COUNT(*)` query)
/// and embed the result in the outgoing cursor so subsequent pages can skip
/// the count.
pub async fn resolve_total<F, Fut>(
    incoming: Option<&Cursor>,
    count: F,
) -> Result<(i64, Option<i64>), sqlx::Error>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<i64, sqlx::Error>>,
{
    if let Some(total) = incoming.and_then(|c| c.total) {
        return Ok((total, Some(total)));
    }
    let total = count().await?;
    Ok((total, Some(total)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn resolve_total_returns_integer_for_counted_and_uncounted_paths() {
        // Uncounted path: no incoming cursor, so the count query runs.
        let (total, cursor_total) = resolve_total(None, || async { Ok(42_i64) })
            .await
            .expect("count query should succeed");
        assert_eq!(total, 42);
        assert_eq!(cursor_total, Some(42));
        let json = serde_json::to_value(total).expect("total should serialize");
        assert!(json.is_number(), "total must serialize as a JSON number");
        assert_eq!(json, serde_json::json!(42));

        // Counted path: incoming cursor already carries the total, so the
        // count query is skipped.
        let incoming = Cursor::new(0, Some(42));
        let (total, cursor_total) = resolve_total(Some(&incoming), || async {
            panic!("count query should not run when cursor carries a total")
        })
        .await
        .expect("cursor total should be reused");
        assert_eq!(total, 42);
        assert_eq!(cursor_total, Some(42));
        let json = serde_json::to_value(total).expect("total should serialize");
        assert!(json.is_number(), "total must serialize as a JSON number");
        assert_eq!(json, serde_json::json!(42));
    }
}
