//! Control-stream messages and compact QUIC Datagram video framing.

use serde::{Deserialize, Serialize};

use crate::{InputEvent, LinkPath, ProtoError, VideoCodec, VideoFrameHeader};

/// Maximum control frame size (1 MiB) to guard against abusive allocations.
pub const MAX_CONTROL_FRAME_BYTES: usize = 1024 * 1024;

/// Compact binary header length for each video QUIC datagram (bytes).
pub const VIDEO_DATAGRAM_HEADER_LEN: usize = 25;

/// Reliable bi-directional QUIC stream messages (handshake, input, clipboard, telemetry).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ControlMessage {
    Hello {
        client_name: String,
        protocol_version: u16,
        client_nonce_hex: String,
    },
    Challenge {
        host_name: String,
        host_nonce_hex: String,
        pin_required: bool,
    },
    AuthResponse {
        /// Zero-knowledge HMAC-SHA256 proof bound to both Ed25519 EndpointIds and nonces.
        pin_proof_hex: String,
    },
    AuthResult {
        accepted: bool,
        reason: Option<String>,
        negotiated_max_bitrate_kbps: u32,
    },
    Input {
        event: InputEvent,
    },
    Clipboard {
        text: String,
    },
    RequestKeyframe,
    PathTelemetry {
        path: LinkPath,
        rtt_ms: u32,
        bitrate_cap_kbps: Option<u32>,
    },
    Ping {
        sent_at_us: u64,
    },
    Pong {
        sent_at_us: u64,
    },
    Bye {
        reason: String,
    },
}

/// Compact 25-byte header prepended to every video fragment sent over QUIC Datagrams.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoDatagramHeader {
    pub frame_id: u64,
    pub timestamp_us: u64,
    pub frag_index: u16,
    pub frag_count: u16,
    pub codec: VideoCodec,
    pub is_keyframe: bool,
    pub width: u16,
    pub height: u16,
}

impl VideoDatagramHeader {
    pub fn from_frame(frame: &VideoFrameHeader, frag_index: u16, frag_count: u16) -> Self {
        Self {
            frame_id: frame.frame_id,
            timestamp_us: frame.timestamp_us,
            frag_index,
            frag_count,
            codec: frame.codec,
            is_keyframe: frame.is_keyframe,
            width: frame.width.min(u16::MAX as u32) as u16,
            height: frame.height.min(u16::MAX as u32) as u16,
        }
    }

    pub fn to_bytes(&self) -> [u8; VIDEO_DATAGRAM_HEADER_LEN] {
        let mut out = [0u8; VIDEO_DATAGRAM_HEADER_LEN];
        out[0..8].copy_from_slice(&self.frame_id.to_be_bytes());
        out[8..16].copy_from_slice(&self.timestamp_us.to_be_bytes());
        out[16..18].copy_from_slice(&self.frag_index.to_be_bytes());
        out[18..20].copy_from_slice(&self.frag_count.to_be_bytes());
        let codec_bits: u8 = match self.codec {
            VideoCodec::H264 => 0,
            VideoCodec::Hevc => 1,
            VideoCodec::Av1 => 2,
        };
        let keyframe_bit: u8 = if self.is_keyframe { 0x80 } else { 0 };
        out[20] = keyframe_bit | (codec_bits & 0x0f);
        out[21..23].copy_from_slice(&self.width.to_be_bytes());
        out[23..25].copy_from_slice(&self.height.to_be_bytes());
        out
    }

    pub fn from_bytes(buf: &[u8]) -> Result<Self, ProtoError> {
        if buf.len() < VIDEO_DATAGRAM_HEADER_LEN {
            return Err(ProtoError::InvalidDatagram(format!(
                "expected at least {} bytes, got {}",
                VIDEO_DATAGRAM_HEADER_LEN,
                buf.len()
            )));
        }
        let frame_id = u64::from_be_bytes(buf[0..8].try_into().unwrap());
        let timestamp_us = u64::from_be_bytes(buf[8..16].try_into().unwrap());
        let frag_index = u16::from_be_bytes(buf[16..18].try_into().unwrap());
        let frag_count = u16::from_be_bytes(buf[18..20].try_into().unwrap());
        let flags = buf[20];
        let is_keyframe = (flags & 0x80) != 0;
        let codec = match flags & 0x0f {
            0 => VideoCodec::H264,
            1 => VideoCodec::Hevc,
            2 => VideoCodec::Av1,
            other => {
                return Err(ProtoError::InvalidDatagram(format!(
                    "unknown codec tag {other}"
                )));
            }
        };
        let width = u16::from_be_bytes(buf[21..23].try_into().unwrap());
        let height = u16::from_be_bytes(buf[23..25].try_into().unwrap());
        Ok(Self {
            frame_id,
            timestamp_us,
            frag_index,
            frag_count,
            codec,
            is_keyframe,
            width,
            height,
        })
    }
}

/// Splits an encoded video frame into MTU-safe QUIC datagram payloads.
pub fn packetize_video_frame(
    frame: &VideoFrameHeader,
    payload: &[u8],
    max_datagram_size: usize,
) -> Result<Vec<Vec<u8>>, ProtoError> {
    if max_datagram_size <= VIDEO_DATAGRAM_HEADER_LEN {
        return Err(ProtoError::InvalidDatagram(format!(
            "max_datagram_size ({max_datagram_size}) too small"
        )));
    }
    let chunk_cap = max_datagram_size - VIDEO_DATAGRAM_HEADER_LEN;
    let total_frags = payload.len().max(1).div_ceil(chunk_cap);
    if total_frags > u16::MAX as usize {
        return Err(ProtoError::InvalidDatagram(
            "frame exceeds maximum fragment count".to_string(),
        ));
    }

    let mut packets = Vec::with_capacity(total_frags);
    if payload.is_empty() {
        let hdr = VideoDatagramHeader::from_frame(frame, 0, 1);
        packets.push(hdr.to_bytes().to_vec());
        return Ok(packets);
    }

    for (idx, chunk) in payload.chunks(chunk_cap).enumerate() {
        let hdr = VideoDatagramHeader::from_frame(frame, idx as u16, total_frags as u16);
        let mut pkt = Vec::with_capacity(VIDEO_DATAGRAM_HEADER_LEN + chunk.len());
        pkt.extend_from_slice(&hdr.to_bytes());
        pkt.extend_from_slice(chunk);
        packets.push(pkt);
    }
    Ok(packets)
}
