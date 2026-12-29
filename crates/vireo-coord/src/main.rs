//! Standalone binary for `vireo-coord` (9-digit device-code signaling server).

use std::net::SocketAddr;
use std::time::Duration;

use tracing::info;
use tracing_subscriber::EnvFilter;
use vireo_coord::{CoordState, build_router};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let listen_addr: SocketAddr = std::env::var("VIREO_COORD_LISTEN")
        .unwrap_or_else(|_| "0.0.0.0:8787".to_string())
        .parse()?;

    let state = CoordState::new();
    let _reaper = state.spawn_reaper(Duration::from_secs(30));
    let app = build_router(state);

    let listener = tokio::net::TcpListener::bind(listen_addr).await?;
    info!(%listen_addr, "vireo-coord listening");

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    info!("vireo-coord shutting down");
}
