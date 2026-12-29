//! 9-digit device code signaling protocol shared between `mirage-core`, `mirage-coord`,
//! and the Cloudflare Workers + D1 deployment.

use serde::{Deserialize, Serialize};

/// QUIC ALPN identifier for Mirage v1 sessions.
pub const MIRAGE_ALPN: &[u8] = b"mirage/1";

/// Protocol version carried in the control-stream handshake.
pub const MIRAGE_PROTOCOL_VERSION: u16 = 1;

/// Default TTL (in seconds) for a 9-digit device code registration.
pub const DEFAULT_TTL_SECS: u64 = 120;

/// Maximum allowed TTL (in seconds) accepted by coordinators.
pub const MAX_TTL_SECS: u64 = 600;

/// Maximum acceptable clock skew (in milliseconds) for signed signaling requests.
pub const MAX_CLOCK_SKEW_MS: u64 = 5 * 60 * 1000;

/// Portable, JSON-friendly representation of an `iroh::EndpointAddr`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndpointAddrPayload {
    /// Hex-encoded 32-byte Ed25519 public key (`iroh::EndpointId`).
    pub endpoint_id: String,
    /// Relay URLs where this endpoint can be reached (custom self-hosted or public n0).
    #[serde(default)]
    pub relay_urls: Vec<String>,
    /// Direct IP:port socket addresses (LAN, IPv6, or STUN-discovered WAN).
    #[serde(default)]
    pub direct_addrs: Vec<String>,
}

/// Request sent by a Host to claim/refresh its 9-digit pairing code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterRequest {
    /// Normalized 9-digit code (e.g. `"482910374"`).
    pub code: String,
    /// Human-readable device name shown to connecting clients.
    pub device_name: String,
    /// Current `iroh` endpoint addressing info.
    pub endpoint_addr: EndpointAddrPayload,
    /// Requested TTL in seconds (clamped by server to `1..=MAX_TTL_SECS`).
    pub ttl_secs: u64,
    /// Unix timestamp in milliseconds when signed.
    pub timestamp_ms: u64,
    /// Hex-encoded 64-byte Ed25519 signature over `register_signing_message(...)`.
    pub signature_hex: String,
}

/// Response returned after registering or refreshing a 9-digit code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterResponse {
    pub code: String,
    pub expires_at_ms: u64,
    pub ttl_secs: u64,
}

/// Heartbeat request to extend TTL and update changed direct/relay addresses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeartbeatRequest {
    pub code: String,
    pub endpoint_addr: EndpointAddrPayload,
    pub ttl_secs: u64,
    pub timestamp_ms: u64,
    pub signature_hex: String,
}

/// Unregister request sent by a Host on graceful shutdown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnregisterRequest {
    pub code: String,
    pub endpoint_id: String,
    pub timestamp_ms: u64,
    pub signature_hex: String,
}

/// Response returned when a Client resolves a 9-digit code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolveResponse {
    pub code: String,
    pub device_name: String,
    pub endpoint_addr: EndpointAddrPayload,
    pub expires_at_ms: u64,
    pub server_time_ms: u64,
}

/// Canonical message signed by the Host's Ed25519 key for `POST /v1/register`.
pub fn register_signing_message(
    code: &str,
    endpoint_id: &str,
    timestamp_ms: u64,
    ttl_secs: u64,
) -> String {
    format!("register:{code}:{endpoint_id}:{timestamp_ms}:{ttl_secs}")
}

/// Canonical message signed by the Host's Ed25519 key for `POST /v1/heartbeat`.
pub fn heartbeat_signing_message(
    code: &str,
    endpoint_id: &str,
    timestamp_ms: u64,
    ttl_secs: u64,
) -> String {
    format!("heartbeat:{code}:{endpoint_id}:{timestamp_ms}:{ttl_secs}")
}

/// Canonical message signed by the Host's Ed25519 key for `POST /v1/unregister`.
pub fn unregister_signing_message(code: &str, endpoint_id: &str, timestamp_ms: u64) -> String {
    format!("unregister:{code}:{endpoint_id}:{timestamp_ms}")
}
