use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode},
    response::IntoResponse,
    routing::get,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use crate::state::AppState;

const CORRELATION_ID_HEADER: &str = "x-correlation-id";

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    pub cursor: Option<String>,
    pub limit: Option<i64>,
    #[serde(default)]
    pub include_total: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct ListCursor {
    after: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    total: Option<i64>,
}

impl ListCursor {
    fn encode(&self) -> String {
        let json = serde_json::to_vec(self).expect("cursor serialization cannot fail");
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(json)
    }

    fn decode(raw: &str) -> Result<Self, StatusCode> {
        let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(raw)
            .map_err(|_| StatusCode::BAD_REQUEST)?;
        serde_json::from_slice(&bytes).map_err(|_| StatusCode::BAD_REQUEST)
    }
}

#[derive(Debug, Serialize)]
pub struct ListResponse<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct ListItem {
    pub id: Uuid,
    pub name: String,
}

pub fn router() -> Router<AppState> {
    Router::new().route("/lists/:list_id/items", get(list_items))
}

/// Resolve the correlation id for this request: reuse an inbound
/// `x-correlation-id` header when present, otherwise generate a fresh one.
fn correlation_id(headers: &HeaderMap) -> String {
    headers
        .get(CORRELATION_ID_HEADER)
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| Uuid::new_v4().to_string())
}

async fn list_items(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(list_id): Path<Uuid>,
    Query(query): Query<ListQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    let correlation_id = correlation_id(&headers);
    tracing::info!(correlation_id = %correlation_id, list_id = %list_id, "listing list items");

    let limit = query.limit.unwrap_or(50).clamp(1, 200);

    let (after, cursor_total) = match query.cursor.as_deref() {
        Some(raw) => {
            let cursor = ListCursor::decode(raw)?;
            (cursor.after, cursor.total)
        }
        None => (None, None),
    };

    let items = fetch_page(&state.pool, list_id, after, limit)
        .await
        .map_err(|status| {
            tracing::error!(correlation_id = %correlation_id, list_id = %list_id, "failed to fetch list items");
            status
        })?;

    let total = if query.include_total {
        match cursor_total {
            Some(total) => Some(total),
            None => Some(
                count_items(&state.pool, list_id)
                    .await
                    .map_err(|status| {
                        tracing::error!(correlation_id = %correlation_id, list_id = %list_id, "failed to count list items");
                        status
                    })?,
            ),
        }
    } else {
        None
    };

    let next_cursor = items.last().map(|item| {
        ListCursor {
            after: Some(item.id),
            total,
        }
        .encode()
    });

    let mut response_headers = HeaderMap::new();
    if let Ok(value) = HeaderValue::from_str(&correlation_id) {
        response_headers.insert(HeaderName::from_static(CORRELATION_ID_HEADER), value);
    }

    Ok((
        response_headers,
        Json(ListResponse {
            items,
            next_cursor,
            total,
        }),
    ))
}

async fn fetch_page(
    pool: &PgPool,
    list_id: Uuid,
    after: Option<Uuid>,
    limit: i64,
) -> Result<Vec<ListItem>, StatusCode> {
    let rows = sqlx::query_as::<_, ListItem>(
        r#"
        SELECT id, name
        FROM list_items
        WHERE list_id = $1
          AND ($2::uuid IS NULL OR id > $2)
        ORDER BY id
        LIMIT $3
        "#,
    )
    .bind(list_id)
    .bind(after)
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok(rows)
}

async fn count_items(pool: &PgPool, list_id: Uuid) -> Result<i64, StatusCode> {
    let (total,): (i64,) = sqlx::query_as(
        r#"
        SELECT COUNT(*)
        FROM list_items
        WHERE list_id = $1
        "#,
    )
    .bind(list_id)
    .fetch_one(pool)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_response_total_is_json_number_for_counted_and_uncounted_paths() {
        let counted = ListResponse {
            items: Vec::<ListItem>::new(),
            next_cursor: None,
            total: Some(42),
        };
        let counted_json = serde_json::to_value(&counted).expect("serialization cannot fail");
        assert!(
            counted_json["total"].is_number(),
            "counted path total must serialize as a JSON number, got {}",
            counted_json["total"]
        );
        assert_eq!(counted_json["total"], serde_json::json!(42));

        let uncounted = ListResponse {
            items: Vec::<ListItem>::new(),
            next_cursor: None,
            total: None,
        };
        let uncounted_json = serde_json::to_value(&uncounted).expect("serialization cannot fail");
        assert!(
            uncounted_json["total"].is_null() || uncounted_json["total"].is_number(),
            "uncounted path total must not serialize as a string, got {}",
            uncounted_json["total"]
        );
    }
}
