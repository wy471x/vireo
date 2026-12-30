//! Standalone binary `vireo-web-gateway`: serves `apps/web/dist` alongside the
//! `/ws/session` WebSocket-to-iroh bridge and `/healthz` endpoint.

use std::net::SocketAddr;
use std::path::PathBuf;

use tracing::info;
use tracing_subscriber::EnvFilter;
use vireo_web_bridge::{GatewayConfig, build_router};

fn parse_flag(args: &[String], flag: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == flag).map(|w| w[1].clone())
}

fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

fn print_help() {
    println!("vireo-web-gateway — Vireo M3 WebSocket + WebCodecs bridge");
    println!("Usage:");
    println!("  vireo-web-gateway [OPTIONS]");
    println!("Options:");
    println!("  --listen <ADDR>      Listen address (default: 0.0.0.0:8080, env: VIREO_WEB_LISTEN)");
    println!("  --web-dir <PATH>     Static web assets dir (default: apps/web/dist if present, env: VIREO_WEB_DIR)");
    println!("  --coord <URL>        Default vireo-coord URL (default: http://127.0.0.1:8787, env: VIREO_COORD_URL)");
    println!("  --relay <URL>        Optional default iroh-relay URL or 'disabled' (env: VIREO_RELAY_URL)");
    println!("  --no-public-relay    Disable fallback to public n0 iroh relays (env: VIREO_ALLOW_PUBLIC_RELAY=false)");
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let args: Vec<String> = std::env::args().collect();
    if has_flag(&args, "--help") || has_flag(&args, "-h") {
        print_help();
        return Ok(());
    }

    let listen_addr: SocketAddr = parse_flag(&args, "--listen")
        .or_else(|| std::env::var("VIREO_WEB_LISTEN").ok())
        .unwrap_or_else(|| "0.0.0.0:8080".to_string())
        .parse()?;

    let web_dir = parse_flag(&args, "--web-dir")
        .or_else(|| std::env::var("VIREO_WEB_DIR").ok())
        .map(PathBuf::from)
        .or_else(|| {
            let p = PathBuf::from("apps/web/dist");
            p.is_dir().then_some(p)
        });

    let default_coord_url = parse_flag(&args, "--coord")
        .or_else(|| std::env::var("VIREO_COORD_URL").ok())
        .unwrap_or_else(|| "http://127.0.0.1:8787".to_string());

    let default_relay_url = parse_flag(&args, "--relay")
        .or_else(|| std::env::var("VIREO_RELAY_URL").ok())
        .filter(|s| !s.trim().is_empty());

    let allow_public_relay = if has_flag(&args, "--no-public-relay") {
        false
    } else {
        std::env::var("VIREO_ALLOW_PUBLIC_RELAY")
            .ok()
            .map(|v| !matches!(v.to_ascii_lowercase().as_str(), "0" | "false" | "no"))
            .unwrap_or(true)
    };

    let cfg = GatewayConfig {
        web_dir: web_dir.clone(),
        default_coord_url: default_coord_url.clone(),
        default_relay_url: default_relay_url.clone(),
        allow_public_relay,
    };

    let app = build_router(cfg);
    let listener = tokio::net::TcpListener::bind(listen_addr).await?;

    info!(
        %listen_addr,
        coord_url = %default_coord_url,
        web_dir = ?web_dir,
        allow_public_relay,
        "vireo-web-gateway listening"
    );

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    info!("vireo-web-gateway shutting down");
}
