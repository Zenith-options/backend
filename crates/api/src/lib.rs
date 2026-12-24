//! HTTP API: list endpoints and the shared error envelope.

use std::net::SocketAddr;

use anyhow::Context;
use axum::Router;
use tokio::net::TcpListener;
use tracing::{error, info};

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

/// Bind the API listener, logging the address and OS error if binding fails.
pub async fn bind_listener(addr: SocketAddr) -> anyhow::Result<TcpListener> {
    match TcpListener::bind(addr).await {
        Ok(listener) => {
            info!(%addr, "API listening");
            Ok(listener)
        }
        Err(err) => {
            error!(%addr, error = %err, "failed to bind API listen address");
            Err(err).with_context(|| format!("failed to bind API listen address {addr}"))
        }
    }
}

/// Start the API server on the given address.
pub async fn serve(addr: SocketAddr, router: Router) -> anyhow::Result<()> {
    let listener = bind_listener(addr).await?;
    axum::serve(listener, router).await?;
    Ok(())
}
