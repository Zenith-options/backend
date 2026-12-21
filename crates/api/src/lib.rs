//! HTTP API: list endpoints and the shared error envelope.

use axum::Router;

pub mod accept;
pub mod cursor;
pub mod error;
pub mod pagination;
pub mod routes;
pub mod state;

use state::AppState;

/// Builds the API router, including the JSON 404 fallback.
pub fn router(state: AppState) -> Router {
    routes::lists::router()
        .fallback(error::route_not_found)
        .with_state(state)
}
