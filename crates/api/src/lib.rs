use std::net::SocketAddr;

use anyhow::Context;
use axum::Router;
use tokio::net::TcpListener;
use tracing::{error, info};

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
