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

/// Resolve the total for a paginated response, skipping the count query
/// entirely when the caller did not request a total.
///
/// When `include_total` is `false`, `count` is never invoked and the returned
/// total is `None`, so the response can omit the field. When `true`, behaviour
/// matches [`resolve_total`]: an existing cursor total is reused, otherwise
/// `count` is run and embedded in the outgoing cursor.
pub async fn resolve_total_opt<F, Fut>(
    include_total: bool,
    incoming: Option<&Cursor>,
    count: F,
) -> Result<(Option<i64>, Option<i64>), sqlx::Error>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<i64, sqlx::Error>>,
{
    if !include_total {
        return Ok((None, None));
    }
    let (total, cursor_total) = resolve_total(incoming, count).await?;
    Ok((Some(total), cursor_total))
}
