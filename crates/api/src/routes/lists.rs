use axum::{
    extract::{
        rejection::{PathRejection, QueryRejection},
        Path, Query, State,
    },
    response::IntoResponse,
    routing::get,
    Json, Router,
};
use base64::Engine;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{error::ApiError, state::AppState};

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

    fn decode(raw: &str) -> Result<Self, ApiError> {
        let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(raw)
            .map_err(|_| invalid_cursor())?;
        serde_json::from_slice(&bytes).map_err(|_| invalid_cursor())
    }
}

fn invalid_cursor() -> ApiError {
    ApiError::BadRequest("invalid cursor".to_string())
}

fn load_failed(_: sqlx::Error) -> ApiError {
    ApiError::Internal("failed to load list items".to_string())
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
    path: Result<Path<Uuid>, PathRejection>,
    query: Result<Query<ListQuery>, QueryRejection>,
) -> Result<impl IntoResponse, ApiError> {
    let Path(list_id) = path?;
    let Query(query) = query?;
    let limit = query.limit.unwrap_or(50).clamp(1, 200);

    let (after, cursor_total) = match query.cursor.as_deref() {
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
) -> Result<Vec<ListItem>, ApiError> {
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
    .map_err(load_failed)?;

    Ok(rows)
}

async fn count_items(pool: &PgPool, list_id: Uuid) -> Result<i64, ApiError> {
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
    .map_err(load_failed)?;

    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{to_bytes, Body},
        http::Request,
    };
    use sqlx::postgres::PgPoolOptions;
    use std::time::Duration;
    use tower::ServiceExt;

    /// Port 1 refuses connections, so any request reaching the database fails.
    async fn get_error(uri: &str) -> (u16, serde_json::Value) {
        let pool = PgPoolOptions::new()
            .acquire_timeout(Duration::from_millis(200))
            .connect_lazy("postgres://localhost:1/none")
            .unwrap();
        let request = Request::get(uri).body(Body::empty()).unwrap();
        let response = router()
            .with_state(AppState { pool })
            .oneshot(request)
            .await
            .unwrap();
        let status = response.status().as_u16();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap())
    }

    #[tokio::test]
    async fn list_errors_use_the_envelope() {
        let id = Uuid::nil();
        for (uri, status, code) in [
            ("/lists/nope/items".to_string(), 400, "INVALID_REQUEST"),
            (format!("/lists/{id}/items?limit=x"), 400, "INVALID_REQUEST"),
            (
                format!("/lists/{id}/items?cursor=!"),
                400,
                "INVALID_REQUEST",
            ),
            (format!("/lists/{id}/items"), 500, "INTERNAL_ERROR"),
        ] {
            let (actual, body) = get_error(&uri).await;
            assert_eq!(actual, status, "{uri}");
            assert_eq!(body["error"]["code"], code, "{uri}");
        }
    }
}
