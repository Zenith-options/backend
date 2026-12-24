use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
    routing::get,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    pub cursor: Option<String>,
    pub limit: Option<i64>,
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

async fn list_items(
    State(state): State<AppState>,
    Path(list_id): Path<Uuid>,
    Query(query): Query<ListQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    let limit = query.limit.unwrap_or(50).clamp(1, 200);

    // An absent, empty, or whitespace-only cursor means the first page;
    // a malformed (e.g. non-numeric) cursor is a 400 validation error
    // from `ListCursor::decode`, never passed through to the database.
    let normalized_cursor = query
        .cursor
        .as_deref()
        .map(str::trim)
        .filter(|cursor| !cursor.is_empty());
    let (after, cursor_total) = match normalized_cursor {
        Some(raw) => {
            let cursor = ListCursor::decode(raw)?;
            (cursor.after, cursor.total)
        }
        None => (None, None),
    };

    let items = fetch_page(&state.pool, list_id, after, limit).await?;

    let total = match cursor_total {
        Some(total) => Some(total),
        None => Some(count_items(&state.pool, list_id).await?),
    };

    let next_cursor = items.last().map(|item| {
        ListCursor {
            after: Some(item.id),
            total,
        }
        .encode()
    });

    Ok(Json(ListResponse {
        items,
        next_cursor,
        total,
    }))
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
