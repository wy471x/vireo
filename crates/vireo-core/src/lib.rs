//! Core session, 9-digit pairing client, `iroh` P2P/Relay transport, and datagram video framing for Vireo.

pub mod auth;
pub mod coord;
pub mod datagram;
pub mod iroh_transport;
pub mod session;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use thiserror::Error;
use vireo_proto::{
    DeviceCode, LinkPath, MAX_DATAGRAM_PAYLOAD, VIDEO_PACKET_HEADER_LEN, VideoCodec,
    VideoPacketHeader,
};

pub use auth::{
    compute_pin_proof, generate_random_device_code, sign_message, verify_pin_proof,
    verify_signature,
};
pub use coord::{CoordClient, endpoint_addr_to_payload, payload_to_endpoint_addr};
pub use datagram::{ReassembledVideoFrame, VideoDatagramReassembler};
pub use iroh_transport::{
    DEFAULT_MAX_DIRECT_BITRATE_KBPS, DEFAULT_MAX_RELAY_BITRATE_KBPS, RelayPreference,
    TransportConfig, build_endpoint, classify_direct_addr, inspect_connection_stats,
    spawn_path_watcher,
};
pub use session::{
    HostHandle, VireoConnection, VireoConnectionParts, connect_by_addr, connect_by_code,
    recv_control_message, send_control_message,
};

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("configuration error: {0}")]
    Config(String),
    #[error("signaling error: {0}")]
    Signaling(String),
    #[error("transport error: {0}")]
    Transport(String),
    #[error("authentication error: {0}")]
    Auth(String),
    #[error("protocol error: {0}")]
    Protocol(String),
}

#[derive(Debug, Clone)]
pub struct SessionConfig {
    pub device_code: DeviceCode,
    pub coord_url: String,
    pub allow_public_relay: bool,
    pub max_relay_bitrate_kbps: u32,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            device_code: generate_device_code(),
            coord_url: "http://127.0.0.1:8787".to_string(),
            allow_public_relay: true,
            max_relay_bitrate_kbps: 4900,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkStats {
    pub path: LinkPath,
    pub rtt_ms: u32,
    pub bitrate_kbps: u32,
    pub fps: u16,
}

pub fn now_micros() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros() as u64
}

/// Generates a 9-digit numeric device code using nanosecond entropy.
pub fn generate_device_code() -> DeviceCode {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let pid = std::process::id() as u128;
    let mixed = nanos.wrapping_mul(6364136223846793005).wrapping_add(pid * 1442695040888963407);
    let num = (mixed % 900_000_000) + 100_000_000;
    DeviceCode(format!("{num:09}"))
}

/// Splits an encoded video Access Unit into MTU-safe Vireo datagram packets.
pub fn packetize_frame(
    frame_id: u64,
    timestamp_us: u64,
    codec: VideoCodec,
    is_keyframe: bool,
    payload: &[u8],
) -> Vec<Vec<u8>> {
    if payload.is_empty() {
        return Vec::new();
    }
    let chunks: Vec<&[u8]> = payload.chunks(MAX_DATAGRAM_PAYLOAD).collect();
    let chunk_count = chunks.len() as u16;
    chunks
        .into_iter()
        .enumerate()
        .map(|(idx, chunk)| {
            let hdr = VideoPacketHeader {
                frame_id,
                timestamp_us,
                chunk_idx: idx as u16,
                chunk_count,
                codec,
                is_keyframe,
                payload_len: chunk.len() as u16,
            };
            let mut pkt = Vec::with_capacity(VIDEO_PACKET_HEADER_LEN + chunk.len());
            pkt.extend_from_slice(&hdr.encode());
            pkt.extend_from_slice(chunk);
            pkt
        })
        .collect()
}

pub struct AssembledFrame {
    pub frame_id: u64,
    pub timestamp_us: u64,
    pub codec: VideoCodec,
    pub is_keyframe: bool,
    pub data: Vec<u8>,
}

struct PendingFrame {
    timestamp_us: u64,
    codec: VideoCodec,
    is_keyframe: bool,
    chunk_count: u16,
    received: usize,
    chunks: Vec<Option<Vec<u8>>>,
}

/// Reassembles MTU-chunked Vireo video datagrams back into complete frames.
#[derive(Default)]
pub struct FrameReassembler {
    pending: HashMap<u64, PendingFrame>,
}

impl FrameReassembler {
    pub fn push(&mut self, datagram: &[u8]) -> Result<Option<AssembledFrame>, String> {
        let hdr = VideoPacketHeader::decode(datagram)?;
        let body = &datagram[VIDEO_PACKET_HEADER_LEN..];
        if body.len() < hdr.payload_len as usize || hdr.chunk_count == 0 || hdr.chunk_idx >= hdr.chunk_count {
            return Err("malformed chunk bounds".into());
        }

        // Prune stale incomplete frames to bound memory on packet loss.
        if self.pending.len() > 8 {
            let min_keep = hdr.frame_id.saturating_sub(4);
            self.pending.retain(|&fid, _| fid >= min_keep);
        }

        let entry = self.pending.entry(hdr.frame_id).or_insert_with(|| PendingFrame {
            timestamp_us: hdr.timestamp_us,
            codec: hdr.codec,
            is_keyframe: hdr.is_keyframe,
            chunk_count: hdr.chunk_count,
            received: 0,
            chunks: vec![None; hdr.chunk_count as usize],
        });

        let slot = &mut entry.chunks[hdr.chunk_idx as usize];
        if slot.is_none() {
            *slot = Some(body[..hdr.payload_len as usize].to_vec());
            entry.received += 1;
        }

        if entry.received == entry.chunk_count as usize {
            let done = self.pending.remove(&hdr.frame_id).unwrap();
            let total_len: usize = done.chunks.iter().flatten().map(|c| c.len()).sum();
            let mut data = Vec::with_capacity(total_len);
            for chunk in done.chunks.into_iter().flatten() {
                data.extend_from_slice(&chunk);
            }
            return Ok(Some(AssembledFrame {
                frame_id: hdr.frame_id,
                timestamp_us: done.timestamp_us,
                codec: done.codec,
                is_keyframe: done.is_keyframe,
                data,
            }));
        }
        Ok(None)
    }
}

/// Minimal HTTP/1.1 client for `vireo-coord` (register & lookup 9-digit device code).
pub fn coord_register(coord_url: &str, code: &DeviceCode, endpoint: &str) -> Result<(), String> {
    let body = format!(
        r#"{{"code":"{}","endpoint":"{}","relay":"iroh-default"}}"#,
        code.as_digits(),
        endpoint
    );
    let (status, resp) = http_request(coord_url, "POST", "/v1/register", Some(&body))?;
    if status != 200 {
        return Err(format!("coord register failed ({status}): {resp}"));
    }
    Ok(())
}

pub fn coord_lookup(coord_url: &str, code: &DeviceCode) -> Result<String, String> {
    let path = format!("/v1/lookup/{}", code.as_digits());
    let (status, resp) = http_request(coord_url, "GET", &path, None)?;
    if status != 200 {
        return Err(format!("coord lookup failed ({status}): {resp}"));
    }
    extract_json_string(&resp, "endpoint").ok_or_else(|| format!("missing endpoint in response: {resp}"))
}

fn parse_http_host_port(url: &str) -> Result<String, String> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| "only http:// coord URLs supported in M1 minimal client".to_string())?;
    let host_port = rest.split('/').next().unwrap_or(rest);
    if host_port.contains(':') {
        Ok(host_port.to_string())
    } else {
        Ok(format!("{host_port}:80"))
    }
}

fn http_request(
    base_url: &str,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> Result<(u16, String), String> {
    let addr = parse_http_host_port(base_url)?;
    let mut stream = TcpStream::connect(&addr).map_err(|e| format!("connect {addr}: {e}"))?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
    stream.set_write_timeout(Some(Duration::from_secs(5))).ok();

    let payload = body.unwrap_or("");
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut raw = String::new();
    stream.read_to_string(&mut raw).map_err(|e| e.to_string())?;

    let (head, resp_body) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    Ok((status, resp_body.to_string()))
}

pub fn extract_json_string(json: &str, key: &str) -> Option<String> {
    let needle = format!(r#""{key}":"#);
    let idx = json.find(&needle)?;
    let rest = json[idx + needle.len()..].trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packetize_and_reassemble_multi_chunk_frame() {
        let payload = vec![0xAB; MAX_DATAGRAM_PAYLOAD * 3 + 77];
        let pkts = packetize_frame(7, 999, VideoCodec::H264, true, &payload);
        assert_eq!(pkts.len(), 4);

        let mut reassembler = FrameReassembler::default();
        let mut out = None;
        for pkt in pkts {
            out = reassembler.push(&pkt).unwrap();
        }
        let frame = out.expect("complete frame");
        assert_eq!(frame.frame_id, 7);
        assert_eq!(frame.data, payload);
    }
}
