//! HTTP client for 9-digit device code signaling (`vireo-coord` or Cloudflare Workers + D1).

use std::net::SocketAddr;
use std::str::FromStr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use iroh::{EndpointAddr, EndpointId, RelayUrl, SecretKey, TransportAddr};
use vireo_proto::{
    DEFAULT_TTL_SECS, DeviceCode, EndpointAddrPayload, HeartbeatRequest, RegisterRequest,
    RegisterResponse, ResolveResponse, UnregisterRequest, heartbeat_signing_message,
    register_signing_message, unregister_signing_message,
};

use crate::{CoreError, auth};

/// Client talking to a Vireo coordinator (`vireo-coord` or Cloudflare Worker).
#[derive(Debug, Clone)]
pub struct CoordClient {
    base_url: String,
    http: reqwest::Client,
}

impl CoordClient {
    pub fn new(base_url: impl Into<String>) -> Result<Self, CoreError> {
        let base_url = base_url.into().trim_end_matches('/').to_string();
        if base_url.is_empty() {
            return Err(CoreError::Config("coord_url cannot be empty".to_string()));
        }
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| CoreError::Signaling(format!("failed to build HTTP client: {e}")))?;
        Ok(Self { base_url, http })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub async fn healthz(&self) -> Result<(), CoreError> {
        let url = format!("{}/healthz", self.base_url);
        let resp = self
            .http
            .get(&url)
            .send()
            .await
            .map_err(|e| CoreError::Signaling(format!("healthz failed: {e}")))?;
        if !resp.status().is_success() {
            return Err(CoreError::Signaling(format!(
                "healthz returned HTTP {}",
                resp.status()
            )));
        }
        Ok(())
    }

    /// Registers a 9-digit pairing code with a signed Host `EndpointAddr`.
    pub async fn register(
        &self,
        code: &DeviceCode,
        device_name: impl Into<String>,
        addr: &EndpointAddr,
        secret_key: &SecretKey,
        ttl_secs: Option<u64>,
    ) -> Result<RegisterResponse, CoreError> {
        let payload = endpoint_addr_to_payload(addr);
        let ttl_secs = ttl_secs.unwrap_or(DEFAULT_TTL_SECS);
        let timestamp_ms = now_ms();
        let digits = code.as_digits().to_string();
        let msg = register_signing_message(&digits, &payload.endpoint_id, timestamp_ms, ttl_secs);
        let signature_hex = auth::sign_message(secret_key, &msg);

        let req = RegisterRequest {
            code: digits,
            device_name: device_name.into(),
            endpoint_addr: payload,
            ttl_secs,
            timestamp_ms,
            signature_hex,
        };

        let url = format!("{}/v1/register", self.base_url);
        let resp = self
            .http
            .post(&url)
            .json(&req)
            .send()
            .await
            .map_err(|e| CoreError::Signaling(format!("register request failed: {e}")))?;
        parse_json_response(resp).await
    }

    /// Refreshes the TTL and updated addresses of an existing 9-digit code registration.
    pub async fn heartbeat(
        &self,
        code: &DeviceCode,
        addr: &EndpointAddr,
        secret_key: &SecretKey,
        ttl_secs: Option<u64>,
    ) -> Result<RegisterResponse, CoreError> {
        let payload = endpoint_addr_to_payload(addr);
        let ttl_secs = ttl_secs.unwrap_or(DEFAULT_TTL_SECS);
        let timestamp_ms = now_ms();
        let digits = code.as_digits().to_string();
        let msg = heartbeat_signing_message(&digits, &payload.endpoint_id, timestamp_ms, ttl_secs);
        let signature_hex = auth::sign_message(secret_key, &msg);

        let req = HeartbeatRequest {
            code: digits,
            endpoint_addr: payload,
            ttl_secs,
            timestamp_ms,
            signature_hex,
        };

        let url = format!("{}/v1/heartbeat", self.base_url);
        let resp = self
            .http
            .post(&url)
            .json(&req)
            .send()
            .await
            .map_err(|e| CoreError::Signaling(format!("heartbeat request failed: {e}")))?;
        parse_json_response(resp).await
    }

    /// Removes a 9-digit code from the coordinator on graceful Host shutdown.
    pub async fn unregister(
        &self,
        code: &DeviceCode,
        secret_key: &SecretKey,
    ) -> Result<(), CoreError> {
        let endpoint_id = hex::encode(secret_key.public().as_bytes());
        let timestamp_ms = now_ms();
        let digits = code.as_digits().to_string();
        let msg = unregister_signing_message(&digits, &endpoint_id, timestamp_ms);
        let signature_hex = auth::sign_message(secret_key, &msg);

        let req = UnregisterRequest {
            code: digits,
            endpoint_id,
            timestamp_ms,
            signature_hex,
        };

        let url = format!("{}/v1/unregister", self.base_url);
        let resp = self
            .http
            .post(&url)
            .json(&req)
            .send()
            .await
            .map_err(|e| CoreError::Signaling(format!("unregister request failed: {e}")))?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(CoreError::Signaling(format!(
                "unregister failed ({status}): {body}"
            )));
        }
        Ok(())
    }

    /// Resolves a 9-digit pairing code to the Host's `ResolveResponse` (including `EndpointAddr`).
    pub async fn resolve(&self, code: &DeviceCode) -> Result<ResolveResponse, CoreError> {
        let url = format!("{}/v1/resolve/{}", self.base_url, code.as_digits());
        let resp = self
            .http
            .get(&url)
            .send()
            .await
            .map_err(|e| CoreError::Signaling(format!("resolve request failed: {e}")))?;
        parse_json_response(resp).await
    }
}

/// Converts an `iroh::EndpointAddr` into the portable `EndpointAddrPayload`.
pub fn endpoint_addr_to_payload(addr: &EndpointAddr) -> EndpointAddrPayload {
    let endpoint_id = hex::encode(addr.id.as_bytes());
    let mut relay_urls = Vec::new();
    let mut direct_addrs = Vec::new();
    for ta in &addr.addrs {
        match ta {
            TransportAddr::Relay(url) => relay_urls.push(url.to_string()),
            TransportAddr::Ip(sock) => direct_addrs.push(sock.to_string()),
            _ => {}
        }
    }
    EndpointAddrPayload {
        endpoint_id,
        relay_urls,
        direct_addrs,
    }
}

/// Reconstructs an `iroh::EndpointAddr` from a signaling `EndpointAddrPayload`.
pub fn payload_to_endpoint_addr(payload: &EndpointAddrPayload) -> Result<EndpointAddr, CoreError> {
    let id_bytes: [u8; 32] = hex::decode(&payload.endpoint_id)
        .map_err(|e| CoreError::Signaling(format!("invalid endpoint_id hex: {e}")))?
        .try_into()
        .map_err(|_| CoreError::Signaling("endpoint_id must be 32 bytes".to_string()))?;
    let id = EndpointId::from_bytes(&id_bytes)
        .map_err(|e| CoreError::Signaling(format!("invalid EndpointId: {e}")))?;

    let mut addr = EndpointAddr::new(id);
    for raw_url in &payload.relay_urls {
        if let Ok(relay_url) = RelayUrl::from_str(raw_url) {
            addr = addr.with_relay_url(relay_url);
        }
    }
    for raw_sock in &payload.direct_addrs {
        if let Ok(sock) = SocketAddr::from_str(raw_sock) {
            addr = addr.with_ip_addr(sock);
        }
    }
    Ok(addr)
}

async fn parse_json_response<T: serde::de::DeserializeOwned>(
    resp: reqwest::Response,
) -> Result<T, CoreError> {
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(CoreError::Signaling(format!(
            "coordinator returned HTTP {status}: {body}"
        )));
    }
    resp.json::<T>()
        .await
        .map_err(|e| CoreError::Signaling(format!("invalid coordinator JSON: {e}")))
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
