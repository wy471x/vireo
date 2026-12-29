//! Lightweight 9-digit device-code signaling server (`vireo-coord`).
//!
//! Designed to run comfortably inside a 1 vCPU / 1 GB VPS alongside `iroh-relay`,
//! and shares the exact HTTP JSON API and Ed25519 signature scheme with the
//! Cloudflare Workers + D1 deployment in `deploy/cloudflare-worker/`.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde_json::json;
use tower_http::cors::CorsLayer;
use tracing::debug;
use vireo_proto::{
    DeviceCode, EndpointAddrPayload, HeartbeatRequest, MAX_CLOCK_SKEW_MS, MAX_TTL_SECS,
    RegisterRequest, RegisterResponse, ResolveResponse, UnregisterRequest,
    heartbeat_signing_message, register_signing_message, unregister_signing_message,
};

const MIN_TTL_SECS: u64 = 10;

#[derive(Debug, Clone)]
struct DeviceRecord {
    device_name: String,
    endpoint_addr: EndpointAddrPayload,
    expires_at_ms: u64,
}

#[derive(Debug, Clone, Default)]
pub struct CoordState {
    records: Arc<RwLock<HashMap<String, DeviceRecord>>>,
}

impl CoordState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Removes all expired 9-digit device code registrations and returns how many were pruned.
    pub fn prune_expired(&self) -> usize {
        let now = now_ms();
        let mut guard = self.records.write().expect("coord lock poisoned");
        let before = guard.len();
        guard.retain(|_, rec| rec.expires_at_ms > now);
        before - guard.len()
    }

    pub fn active_count(&self) -> usize {
        let now = now_ms();
        let guard = self.records.read().expect("coord lock poisoned");
        guard.values().filter(|rec| rec.expires_at_ms > now).count()
    }

    /// Spawns a periodic background reaper task to keep memory usage bounded.
    pub fn spawn_reaper(&self, interval: Duration) -> tokio::task::JoinHandle<()> {
        let state = self.clone();
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(interval);
            loop {
                ticker.tick().await;
                let pruned = state.prune_expired();
                if pruned > 0 {
                    debug!(pruned, "pruned expired 9-digit device codes");
                }
            }
        })
    }
}

/// Builds the Axum router for `vireo-coord`.
pub fn build_router(state: CoordState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/v1/register", post(register))
        .route("/v1/heartbeat", post(heartbeat))
        .route("/v1/unregister", post(unregister))
        .route("/v1/resolve/{code}", get(resolve))
        .route("/v1/lookup/{code}", get(resolve))
        .layer(CorsLayer::permissive())
        .with_state(state)
}

#[derive(Debug)]
struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(json!({ "error": self.message }))).into_response()
    }
}

async fn healthz(State(state): State<CoordState>) -> impl IntoResponse {
    Json(json!({
        "status": "ok",
        "service": "vireo-coord",
        "active_codes": state.active_count(),
        "server_time_ms": now_ms(),
    }))
}

async fn register(
    State(state): State<CoordState>,
    Json(req): Json<RegisterRequest>,
) -> Result<Json<RegisterResponse>, ApiError> {
    let code = DeviceCode::parse(&req.code)
        .map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, e))?;
    validate_timestamp(req.timestamp_ms)?;

    let msg = register_signing_message(
        &code.0,
        &req.endpoint_addr.endpoint_id,
        req.timestamp_ms,
        req.ttl_secs,
    );
    verify_ed25519(&req.endpoint_addr.endpoint_id, &msg, &req.signature_hex)?;

    let now = now_ms();
    let ttl_secs = req.ttl_secs.clamp(MIN_TTL_SECS, MAX_TTL_SECS);
    let expires_at_ms = now + ttl_secs * 1000;

    let mut guard = state.records.write().expect("coord lock poisoned");
    if let Some(existing) = guard.get(&code.0) {
        if existing.expires_at_ms > now
            && existing.endpoint_addr.endpoint_id != req.endpoint_addr.endpoint_id
        {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "device code is already claimed by another host",
            ));
        }
    }

    guard.insert(
        code.0.clone(),
        DeviceRecord {
            device_name: req.device_name,
            endpoint_addr: req.endpoint_addr,
            expires_at_ms,
        },
    );

    Ok(Json(RegisterResponse {
        code: code.0,
        expires_at_ms,
        ttl_secs,
    }))
}

async fn heartbeat(
    State(state): State<CoordState>,
    Json(req): Json<HeartbeatRequest>,
) -> Result<Json<RegisterResponse>, ApiError> {
    let code = DeviceCode::parse(&req.code)
        .map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, e))?;
    validate_timestamp(req.timestamp_ms)?;

    let msg = heartbeat_signing_message(
        &code.0,
        &req.endpoint_addr.endpoint_id,
        req.timestamp_ms,
        req.ttl_secs,
    );
    verify_ed25519(&req.endpoint_addr.endpoint_id, &msg, &req.signature_hex)?;

    let now = now_ms();
    let ttl_secs = req.ttl_secs.clamp(MIN_TTL_SECS, MAX_TTL_SECS);
    let expires_at_ms = now + ttl_secs * 1000;

    let mut guard = state.records.write().expect("coord lock poisoned");
    let Some(existing) = guard.get_mut(&code.0) else {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "device code not registered",
        ));
    };

    if existing.expires_at_ms <= now {
        guard.remove(&code.0);
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "device code expired; register again",
        ));
    }

    if existing.endpoint_addr.endpoint_id != req.endpoint_addr.endpoint_id {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "endpoint_id does not own this device code",
        ));
    }

    existing.endpoint_addr = req.endpoint_addr;
    existing.expires_at_ms = expires_at_ms;

    Ok(Json(RegisterResponse {
        code: code.0,
        expires_at_ms,
        ttl_secs,
    }))
}

async fn unregister(
    State(state): State<CoordState>,
    Json(req): Json<UnregisterRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let code = DeviceCode::parse(&req.code)
        .map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, e))?;
    validate_timestamp(req.timestamp_ms)?;

    let msg = unregister_signing_message(&code.0, &req.endpoint_id, req.timestamp_ms);
    verify_ed25519(&req.endpoint_id, &msg, &req.signature_hex)?;

    let mut guard = state.records.write().expect("coord lock poisoned");
    if let Some(existing) = guard.get(&code.0) {
        if existing.endpoint_addr.endpoint_id != req.endpoint_id {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "endpoint_id does not own this device code",
            ));
        }
        guard.remove(&code.0);
    }

    Ok(Json(json!({ "ok": true })))
}

async fn resolve(
    State(state): State<CoordState>,
    Path(raw_code): Path<String>,
) -> Result<Json<ResolveResponse>, ApiError> {
    let code = DeviceCode::parse(&raw_code)
        .map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, e))?;
    let now = now_ms();

    let guard = state.records.read().expect("coord lock poisoned");
    let Some(record) = guard.get(&code.0) else {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "device code not found",
        ));
    };

    if record.expires_at_ms <= now {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "device code expired",
        ));
    }

    Ok(Json(ResolveResponse {
        code: code.0,
        device_name: record.device_name.clone(),
        endpoint_addr: record.endpoint_addr.clone(),
        expires_at_ms: record.expires_at_ms,
        server_time_ms: now,
    }))
}

fn validate_timestamp(timestamp_ms: u64) -> Result<(), ApiError> {
    let now = now_ms();
    let diff = now.abs_diff(timestamp_ms);
    if diff > MAX_CLOCK_SKEW_MS {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            format!("timestamp skew too large ({diff}ms > {MAX_CLOCK_SKEW_MS}ms)"),
        ));
    }
    Ok(())
}

fn verify_ed25519(
    endpoint_id_hex: &str,
    message: &str,
    signature_hex: &str,
) -> Result<(), ApiError> {
    let pub_bytes: [u8; 32] = hex::decode(endpoint_id_hex)
        .map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "invalid endpoint_id hex"))?
        .try_into()
        .map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "endpoint_id must be 32 bytes"))?;
    let sig_bytes: [u8; 64] = hex::decode(signature_hex)
        .map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "invalid signature hex"))?
        .try_into()
        .map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "signature must be 64 bytes"))?;

    let key = VerifyingKey::from_bytes(&pub_bytes)
        .map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "invalid Ed25519 public key"))?;
    let sig = Signature::from_bytes(&sig_bytes);
    key.verify(message.as_bytes(), &sig)
        .map_err(|_| ApiError::new(StatusCode::UNAUTHORIZED, "invalid Ed25519 signature"))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
