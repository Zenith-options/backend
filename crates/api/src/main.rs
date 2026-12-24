use std::net::SocketAddr;

use anyhow::Context;
use tokio::net::TcpListener;
use tracing::{error, info};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();

    let addr: SocketAddr = std::env::var("API_LISTEN_ADDR")
        .unwrap_or_else(|_| "0.0.0.0:8080".to_string())
        .parse()
        .context("invalid API_LISTEN_ADDR")?;

    let listener = match TcpListener::bind(addr).await {
        Ok(listener) => listener,
        Err(err) => {
            error!(%addr, error = %err, "failed to bind API listen address");
            return Err(err).with_context(|| format!("failed to bind API listen address {addr}"));
        }
    };

    info!(%addr, "API listening");

    axum::serve(listener, crate::router()).await?;

    Ok(())
}

fn router() -> axum::Router {
    axum::Router::new()
}
