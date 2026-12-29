//! Wire protocol definitions shared across Vireo hosts, native clients, and coordinator.

pub mod framing;
pub mod link;
pub mod signaling;

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use framing::{
    ControlMessage, MAX_CONTROL_FRAME_BYTES, VIDEO_DATAGRAM_HEADER_LEN, VideoDatagramHeader,
    packetize_video_frame,
};
pub use link::VireoLink;
pub use signaling::{
    DEFAULT_TTL_SECS, EndpointAddrPayload, HeartbeatRequest, MAX_CLOCK_SKEW_MS, MAX_TTL_SECS,
    RegisterRequest, RegisterResponse, ResolveResponse, UnregisterRequest, VIREO_ALPN,
    VIREO_PROTOCOL_VERSION, heartbeat_signing_message, register_signing_message,
    unregister_signing_message,
};

pub const PROTOCOL_MAGIC: [u8; 4] = *b"VIRO";
pub const VIDEO_PACKET_HEADER_LEN: usize = 28;
pub const MAX_DATAGRAM_PAYLOAD: usize = 1172; // 1200B safe MTU - 28B header

#[derive(Debug, Error)]
pub enum ProtoError {
    #[error("invalid 9-digit device code: {0}")]
    InvalidDeviceCode(String),
    #[error("invalid vireo:// link: {0}")]
    InvalidLink(String),
    #[error("invalid video datagram: {0}")]
    InvalidDatagram(String),
}

/// 9-digit human-friendly pairing code (e.g. "482-910-374").
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DeviceCode(pub String);

impl DeviceCode {
    /// Normalizes raw user input (digits, hyphens, spaces, or `vireo://123-456-789`).
    pub fn parse(raw: &str) -> Result<Self, String> {
        let stripped = raw.trim().strip_prefix("vireo://").unwrap_or(raw.trim());
        let digits: String = stripped.chars().filter(|c| c.is_ascii_digit()).collect();
        if digits.len() != 9 {
            return Err(format!(
                "expected 9 digits for device code, got {}",
                digits.len()
            ));
        }
        Ok(Self(digits))
    }

    pub fn from_u32(val: u32) -> Self {
        Self(format!("{:09}", val % 1_000_000_000))
    }

    pub fn format_grouped(&self) -> String {
        let digits: String = self.0.chars().filter(|c| c.is_ascii_digit()).collect();
        if digits.len() == 9 {
            format!("{}-{}-{}", &digits[0..3], &digits[3..6], &digits[6..9])
        } else {
            digits
        }
    }

    pub fn as_digits(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum VideoCodec {
    H264 = 1,
    Hevc = 2,
    Av1 = 3,
}

impl VideoCodec {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(Self::H264),
            2 => Some(Self::Hevc),
            3 => Some(Self::Av1),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkPath {
    LanDirect,
    P2pDirect,
    Relay,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoFrameHeader {
    pub frame_id: u64,
    pub timestamp_us: u64,
    pub codec: VideoCodec,
    pub width: u32,
    pub height: u32,
    pub is_keyframe: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoPacketHeader {
    pub frame_id: u64,
    pub timestamp_us: u64,
    pub chunk_idx: u16,
    pub chunk_count: u16,
    pub codec: VideoCodec,
    pub is_keyframe: bool,
    pub payload_len: u16,
}

impl VideoPacketHeader {
    pub fn encode(&self) -> [u8; VIDEO_PACKET_HEADER_LEN] {
        let mut buf = [0u8; VIDEO_PACKET_HEADER_LEN];
        buf[0..4].copy_from_slice(&PROTOCOL_MAGIC);
        buf[4..12].copy_from_slice(&self.frame_id.to_be_bytes());
        buf[12..20].copy_from_slice(&self.timestamp_us.to_be_bytes());
        buf[20..22].copy_from_slice(&self.chunk_idx.to_be_bytes());
        buf[22..24].copy_from_slice(&self.chunk_count.to_be_bytes());
        buf[24] = self.codec as u8;
        buf[25] = u8::from(self.is_keyframe);
        buf[26..28].copy_from_slice(&self.payload_len.to_be_bytes());
        buf
    }

    pub fn decode(buf: &[u8]) -> Result<Self, String> {
        if buf.len() < VIDEO_PACKET_HEADER_LEN {
            return Err("packet shorter than header".into());
        }
        if buf[0..4] != PROTOCOL_MAGIC {
            return Err("invalid vireo packet magic".into());
        }
        let codec = VideoCodec::from_u8(buf[24]).ok_or_else(|| "unknown codec".to_string())?;
        Ok(Self {
            frame_id: u64::from_be_bytes(buf[4..12].try_into().unwrap()),
            timestamp_us: u64::from_be_bytes(buf[12..20].try_into().unwrap()),
            chunk_idx: u16::from_be_bytes(buf[20..22].try_into().unwrap()),
            chunk_count: u16::from_be_bytes(buf[22..24].try_into().unwrap()),
            codec,
            is_keyframe: buf[25] != 0,
            payload_len: u16::from_be_bytes(buf[26..28].try_into().unwrap()),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InputEvent {
    MouseMoveAbs { x: f32, y: f32 },
    MouseMoveRel { dx: i32, dy: i32 },
    MouseButton { button: u8, pressed: bool },
    MouseWheel { dx: i32, dy: i32 },
    Key { scancode: u32, pressed: bool },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_formats_device_code() {
        let code = DeviceCode::parse("vireo://482-910 374").unwrap();
        assert_eq!(code.as_digits(), "482910374");
        assert_eq!(code.format_grouped(), "482-910-374");
    }

    #[test]
    fn vireo_link_roundtrip() {
        let uri = "vireo://connect/482-910-374?coord=https%3A%2F%2Fcoord.example.com&relay=https%3A%2F%2Frelay.example.com";
        let parsed = VireoLink::parse(uri).unwrap();
        assert_eq!(parsed.code.as_digits(), "482910374");
        assert_eq!(parsed.coord_url.as_deref(), Some("https://coord.example.com"));
        assert_eq!(parsed.relay_url.as_deref(), Some("https://relay.example.com"));
        let reparsed = VireoLink::parse(&parsed.to_uri()).unwrap();
        assert_eq!(parsed, reparsed);
    }

    #[test]
    fn roundtrips_video_packet_header() {
        let hdr = VideoPacketHeader {
            frame_id: 42,
            timestamp_us: 123_456_789,
            chunk_idx: 2,
            chunk_count: 5,
            codec: VideoCodec::H264,
            is_keyframe: true,
            payload_len: 1024,
        };
        let raw = hdr.encode();
        assert_eq!(VideoPacketHeader::decode(&raw).unwrap(), hdr);
    }

    #[test]
    fn video_datagram_packetize_and_decode() {
        let hdr = VideoFrameHeader {
            frame_id: 42,
            timestamp_us: 123_456_789,
            codec: VideoCodec::Hevc,
            width: 2560,
            height: 1440,
            is_keyframe: true,
        };
        let payload = vec![0xABu8; 3000];
        let pkts = packetize_video_frame(&hdr, &payload, 1200).unwrap();
        assert_eq!(pkts.len(), 3);
        let first = VideoDatagramHeader::from_bytes(&pkts[0]).unwrap();
        assert_eq!(first.frame_id, 42);
        assert_eq!(first.frag_index, 0);
        assert_eq!(first.frag_count, 3);
        assert_eq!(first.codec, VideoCodec::Hevc);
        assert!(first.is_keyframe);
    }
}
