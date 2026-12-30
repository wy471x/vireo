//! `vireo-web-bridge` — WebSocket + WebCodecs gateway bridging browser clients
//! to native Vireo `iroh` hosts (Linux & macOS) with zero host-side changes.

pub mod bridge;
pub mod keymap;
pub mod protocol;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::{State, WebSocketUpgrade};
use axum::response::{Html, IntoResponse};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::json;
use tower_http::cors::CorsLayer;
use tower_http::services::{ServeDir, ServeFile};

pub use keymap::dom_code_to_evdev;
pub use protocol::{
    ClientWsMessage, ServerWsMessage, WS_VIDEO_FLAG_KEYFRAME, WS_VIDEO_HEADER_LEN, WS_VIDEO_MAGIC,
    WS_VIDEO_VERSION, WsVideoFrameHeader, decode_ws_video_frame, encode_ws_video_frame,
};

/// Runtime configuration for `vireo-web-gateway`.
#[derive(Debug, Clone)]
pub struct GatewayConfig {
    /// Directory containing the built web client (`apps/web/dist`).
    pub web_dir: Option<PathBuf>,
    /// Default `vireo-coord` URL when not specified by the browser connect payload.
    pub default_coord_url: String,
    /// Optional default `iroh-relay` URL (or `"disabled"` for LAN-only).
    pub default_relay_url: Option<String>,
    /// Whether to allow fallback to `iroh` public n0 relays when no custom relay is enforced.
    pub allow_public_relay: bool,
}

impl Default for GatewayConfig {
    fn default() -> Self {
        let default_web_dir = PathBuf::from("apps/web/dist");
        Self {
            web_dir: default_web_dir.is_dir().then_some(default_web_dir),
            default_coord_url: "http://127.0.0.1:8787".to_string(),
            default_relay_url: None,
            allow_public_relay: true,
        }
    }
}

#[derive(Clone)]
pub struct GatewayState {
    pub config: Arc<GatewayConfig>,
    pub active_sessions: Arc<AtomicUsize>,
}

impl GatewayState {
    pub fn new(config: GatewayConfig) -> Self {
        Self {
            config: Arc::new(config),
            active_sessions: Arc::new(AtomicUsize::new(0)),
        }
    }
}

/// Builds the Axum router serving `/healthz`, `/ws/session`, and optional static web assets.
pub fn build_router(config: GatewayConfig) -> Router {
    let web_dir = config.web_dir.clone().filter(|p| p.is_dir());
    let state = GatewayState::new(config);

    let base = Router::new()
        .route("/healthz", get(healthz))
        .route("/ws/session", get(ws_session))
        .layer(CorsLayer::permissive())
        .with_state(state);

    if let Some(dir) = web_dir {
        let index_html = dir.join("index.html");
        let serve = ServeDir::new(dir).fallback(ServeFile::new(index_html));
        base.fallback_service(serve)
    } else {
        base.route("/", get(missing_web_assets))
    }
}

async fn healthz(State(state): State<GatewayState>) -> impl IntoResponse {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    Json(json!({
        "status": "ok",
        "service": "vireo-web-gateway",
        "active_sessions": state.active_sessions.load(Ordering::Relaxed),
        "default_coord_url": state.config.default_coord_url,
        "web_assets_ready": state.config.web_dir.as_ref().is_some_and(|p| p.is_dir()),
        "server_time_ms": now_ms,
    }))
}

async fn ws_session(
    ws: WebSocketUpgrade,
    State(state): State<GatewayState>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| bridge::handle_ws_session(socket, state))
}

async fn missing_web_assets() -> impl IntoResponse {
    Html(
        r#"<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><title>Vireo Web Gateway</title></head>
<body style="background:#090B0E;color:#F1F5F9;font-family:monospace;padding:32px">
  <h1>vireo-web-gateway is running</h1>
  <p>WebSocket bridge endpoint: <code>/ws/session</code> | Health check: <code>/healthz</code></p>
  <p>Static web assets not found. Build <code>apps/web</code> (<code>cd apps/web && bun install && bun run build</code>) or pass <code>--web-dir</code>.</p>
</body>
</html>"#,
    )
}
