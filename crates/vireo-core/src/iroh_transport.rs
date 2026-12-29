//! `iroh` P2P / Relay transport builder, LAN/P2P/Relay path classifier, and live hot-switch watcher.

use std::net::{IpAddr, SocketAddr};
use std::str::FromStr;

use futures_lite::StreamExt;
use iroh::endpoint::{Connection, presets};
use iroh::{Endpoint, RelayMode, RelayUrl, SecretKey, TransportAddr};
use tokio::sync::watch;
use tracing::{debug, info};
use vireo_proto::LinkPath;

use crate::{CoreError, LinkStats};

/// Default bitrate cap (kbps) when traffic is forced through a relay server.
pub const DEFAULT_MAX_RELAY_BITRATE_KBPS: u32 = 4_900;

/// Default bitrate ceiling (kbps) when connected directly over LAN or P2P hole-punch.
pub const DEFAULT_MAX_DIRECT_BITRATE_KBPS: u32 = 80_000;

/// Controls how `iroh` chooses relay servers for NAT traversal and fallback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayPreference {
    /// Use iroh's default global public relays (n0) — zero-cost cold start.
    PublicN0,
    /// Use only user-hosted `iroh-relay` URLs (strict self-hosting, no public fallback).
    CustomOnly(Vec<String>),
    /// Prefer user-hosted `iroh-relay` URLs, keeping n0 public relays as fallback.
    CustomWithPublicFallback(Vec<String>),
    /// Disable relays completely (LAN / direct IP only).
    Disabled,
}

impl Default for RelayPreference {
    fn default() -> Self {
        Self::PublicN0
    }
}

/// Transport configuration shared by Host and Client sessions.
#[derive(Debug, Clone)]
pub struct TransportConfig {
    pub device_name: String,
    pub coord_url: Option<String>,
    pub relay_preference: RelayPreference,
    pub max_relay_bitrate_kbps: u32,
    pub max_direct_bitrate_kbps: u32,
    pub secret_key: Option<SecretKey>,
}

impl Default for TransportConfig {
    fn default() -> Self {
        Self {
            device_name: default_device_name(),
            coord_url: None,
            relay_preference: RelayPreference::PublicN0,
            max_relay_bitrate_kbps: DEFAULT_MAX_RELAY_BITRATE_KBPS,
            max_direct_bitrate_kbps: DEFAULT_MAX_DIRECT_BITRATE_KBPS,
            secret_key: None,
        }
    }
}

impl TransportConfig {
    /// Convenience constructor for LAN-only / offline direct P2P (no relay dependency).
    pub fn lan_only(device_name: impl Into<String>) -> Self {
        Self {
            device_name: device_name.into(),
            relay_preference: RelayPreference::Disabled,
            ..Self::default()
        }
    }

    /// Returns the effective video bitrate cap (kbps) for a given `LinkPath`.
    pub fn bitrate_cap_for_path(&self, path: LinkPath) -> u32 {
        match path {
            LinkPath::Relay => self.max_relay_bitrate_kbps,
            LinkPath::LanDirect | LinkPath::P2pDirect => self.max_direct_bitrate_kbps,
        }
    }
}

/// Builds and binds an `iroh::Endpoint` according to `TransportConfig`.
pub async fn build_endpoint(
    cfg: &TransportConfig,
    alpns: Vec<Vec<u8>>,
) -> Result<Endpoint, CoreError> {
    let mut builder = match &cfg.relay_preference {
        RelayPreference::Disabled => {
            Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled)
        }
        RelayPreference::PublicN0 => {
            Endpoint::builder(presets::N0).relay_mode(RelayMode::Default)
        }
        RelayPreference::CustomOnly(urls) => {
            let parsed = parse_relay_urls(urls)?;
            Endpoint::builder(presets::N0).relay_mode(RelayMode::custom(parsed))
        }
        RelayPreference::CustomWithPublicFallback(urls) => {
            let mut parsed = parse_relay_urls(urls)?;
            for public_url in RelayMode::Default.relay_map().urls::<Vec<_>>() {
                if !parsed.contains(&public_url) {
                    parsed.push(public_url);
                }
            }
            Endpoint::builder(presets::N0).relay_mode(RelayMode::custom(parsed))
        }
    };

    if !alpns.is_empty() {
        builder = builder.alpns(alpns);
    }
    if let Some(ref sk) = cfg.secret_key {
        builder = builder.secret_key(sk.clone());
    }

    builder
        .bind()
        .await
        .map_err(|e| CoreError::Transport(format!("failed to bind iroh endpoint: {e}")))
}

fn parse_relay_urls(urls: &[String]) -> Result<Vec<RelayUrl>, CoreError> {
    if urls.is_empty() {
        return Err(CoreError::Config(
            "custom relay mode requires at least one relay URL".to_string(),
        ));
    }
    urls.iter()
        .map(|u| {
            RelayUrl::from_str(u)
                .map_err(|e| CoreError::Config(format!("invalid relay URL '{u}': {e}")))
        })
        .collect()
}

/// Classifies a direct socket address as `LanDirect` (loopback, RFC1918, link-local, ULA)
/// vs `P2pDirect` (routable WAN IPv4/IPv6).
pub fn classify_direct_addr(addr: SocketAddr) -> LinkPath {
    if is_lan_ip(addr.ip()) {
        LinkPath::LanDirect
    } else {
        LinkPath::P2pDirect
    }
}

pub fn is_lan_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || (v4.octets()[0] == 100 && (v4.octets()[1] & 0b1100_0000) == 64)
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unicast_link_local()
                || ((v6.segments()[0] & 0xfe00) == 0xfc00)
        }
    }
}

/// Snapshots the currently selected path and RTT of an active `iroh::endpoint::Connection`.
pub fn inspect_connection_stats(conn: &Connection, cfg: &TransportConfig) -> LinkStats {
    let paths = conn.paths();
    let selected = paths
        .iter()
        .find(|p| p.is_selected())
        .or_else(|| paths.iter().find(|p| p.is_ip()))
        .or_else(|| paths.iter().next());

    let (path, rtt_ms) = match selected {
        Some(p) => {
            let link_path = match p.remote_addr() {
                TransportAddr::Ip(sock) => classify_direct_addr(*sock),
                TransportAddr::Relay(_) => LinkPath::Relay,
                _ => LinkPath::Relay,
            };
            let rtt_ms = p.rtt().as_millis().min(u32::MAX as u128) as u32;
            (link_path, rtt_ms)
        }
        None => (LinkPath::Relay, 0),
    };

    LinkStats {
        path,
        rtt_ms,
        bitrate_kbps: cfg.bitrate_cap_for_path(path),
        fps: 0,
    }
}

/// Spawns a background task watching `conn.paths_stream()` so hot-switches between
/// `Relay` and `P2pDirect` / `LanDirect` immediately update `LinkStats` and bitrate caps.
pub fn spawn_path_watcher(conn: Connection, cfg: TransportConfig) -> watch::Receiver<LinkStats> {
    let initial = inspect_connection_stats(&conn, &cfg);
    let (tx, rx) = watch::channel(initial);

    tokio::spawn(async move {
        let mut last_path = initial.path;
        let mut stream = conn.paths_stream();
        while let Some(_snapshot) = stream.next().await {
            let next = inspect_connection_stats(&conn, &cfg);
            if next.path != last_path {
                info!(
                    from = ?last_path,
                    to = ?next.path,
                    rtt_ms = next.rtt_ms,
                    bitrate_cap_kbps = next.bitrate_kbps,
                    "iroh connection hot-switched path"
                );
                last_path = next.path;
            } else {
                debug!(path = ?next.path, rtt_ms = next.rtt_ms, "iroh path stats updated");
            }
            if tx.send(next).is_err() {
                break;
            }
        }
    });

    rx
}

fn default_device_name() -> String {
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("USER").map(|u| format!("{u}-linux")))
        .unwrap_or_else(|_| "vireo-device".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lan_vs_wan_classification() {
        assert_eq!(
            classify_direct_addr("127.0.0.1:4000".parse().unwrap()),
            LinkPath::LanDirect
        );
        assert_eq!(
            classify_direct_addr("192.168.1.42:4000".parse().unwrap()),
            LinkPath::LanDirect
        );
        assert_eq!(
            classify_direct_addr("1.1.1.1:4000".parse().unwrap()),
            LinkPath::P2pDirect
        );
    }

    #[test]
    fn relay_bitrate_cap_policy() {
        let cfg = TransportConfig::default();
        assert_eq!(cfg.bitrate_cap_for_path(LinkPath::Relay), 4_900);
        assert_eq!(cfg.bitrate_cap_for_path(LinkPath::P2pDirect), 80_000);
    }
}
