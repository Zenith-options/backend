use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use base64::Engine;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use crate::accept::{prefers_plain_text, single_line};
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

impl ListResponse<ListItem> {
    /// Plain-text rendering with the same fields as the JSON body: one line
    /// per item, then the page metadata, so it reads linearly.
    fn to_plain_text(&self) -> String {
        let mut out = String::new();
        for item in &self.items {
            out.push_str(&format!(
                "id: {}, name: {}\n",
                item.id,
                single_line(&item.name)
            ));
        }
        if let Some(total) = self.total {
            out.push_str(&format!("total: {total}\n"));
        }
        if let Some(cursor) = &self.next_cursor {
            out.push_str(&format!("next_cursor: {cursor}\n"));
        }
        out
    }

    /// Render as `text/plain` when the client prefers it, JSON otherwise.
    fn negotiate(self, headers: &HeaderMap) -> Response {
        // Caches must not serve one representation to clients of the other.
        let vary = [(header::VARY, "accept")];
        if prefers_plain_text(headers) {
            let content_type = [(header::CONTENT_TYPE, "text/plain; charset=utf-8")];
            (vary, content_type, self.to_plain_text()).into_response()
        } else {
            (vary, Json(self)).into_response()
        }
    }
}

pub fn router() -> Router<AppState> {
    Router::new().route("/lists/:list_id/items", get(list_items))
}

async fn list_items(
    State(state): State<AppState>,
    Path(list_id): Path<Uuid>,
    Query(query): Query<ListQuery>,
    headers: HeaderMap,
) -> Result<Response, StatusCode> {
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

    Ok(ListResponse {
        items,
        next_cursor,
        total,
    }
    .negotiate(&headers))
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
    use axum::body::to_bytes;

    async fn render(accept: Option<&str>) -> (String, String) {
        let mut headers = HeaderMap::new();
        if let Some(accept) = accept {
            headers.insert(header::ACCEPT, accept.parse().unwrap());
        }
        let response = ListResponse {
            items: vec![
                ListItem {
                    id: Uuid::from_u128(1),
                    name: "first".into(),
                },
                ListItem {
                    id: Uuid::from_u128(2),
                    name: "two\nlines".into(),
                },
            ],
            next_cursor: Some("abc".into()),
            total: Some(7),
        }
        .negotiate(&headers);
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::VARY], "accept");
        let content_type = response.headers()[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .to_owned();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (content_type, String::from_utf8(body.to_vec()).unwrap())
    }

    #[tokio::test]
    async fn plain_text_has_one_line_per_row_and_every_json_field() {
        let (content_type, body) = render(Some("text/plain")).await;
        assert_eq!(content_type, "text/plain; charset=utf-8");
        assert_eq!(
            body,
            "id: 00000000-0000-0000-0000-000000000001, name: first\n\
             id: 00000000-0000-0000-0000-000000000002, name: two\\nlines\n\
             total: 7\n\
             next_cursor: abc\n"
        );
    }

    #[tokio::test]
    async fn json_is_returned_when_requested_or_by_default() {
        for accept in [Some("application/json"), Some("*/*"), None] {
            let (content_type, body) = render(accept).await;
            assert_eq!(content_type, "application/json", "accept: {accept:?}");
            let body: serde_json::Value = serde_json::from_str(&body).unwrap();
            assert_eq!(body["items"][0]["name"], "first");
            assert_eq!(body["items"][1]["name"], "two\nlines");
            assert_eq!(body["total"], 7);
            assert_eq!(body["next_cursor"], "abc");
        }
    }
}
