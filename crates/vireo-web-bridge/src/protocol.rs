//! Wire protocol between browser clients and `vireo-web-gateway` over WebSocket.
//!
//! - Text frames carry JSON `ClientWsMessage` / `ServerWsMessage` envelopes.
//! - Binary frames (Gateway -> Browser) carry reassembled Annex-B video access units
//!   prefixed by a compact 28-byte big-endian header optimized for WebCodecs `VideoDecoder`.

use serde::{Deserialize, Serialize};
use vireo_core::ReassembledVideoFrame;
use vireo_proto::{LinkPath, VideoCodec};

/// Magic bytes identifying a Vireo WebSocket binary video frame ("VWVF").
pub const WS_VIDEO_MAGIC: [u8; 4] = *b"VWVF";
/// Current binary video frame header version.
pub const WS_VIDEO_VERSION: u8 = 1;
/// Fixed header size (bytes) prepended to every binary WebSocket video frame.
pub const WS_VIDEO_HEADER_LEN: usize = 28;
/// Flag bit indicating an IDR / keyframe (suitable for `EncodedVideoChunk { type: "key" }`).
pub const WS_VIDEO_FLAG_KEYFRAME: u8 = 0x01;

/// Decoded header of a binary WebSocket video frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WsVideoFrameHeader {
    pub version: u8,
    pub codec: VideoCodec,
    pub is_keyframe: bool,
    pub frame_id: u64,
    pub pts_us: u64,
    pub width: u16,
    pub height: u16,
}

/// Encodes a reassembled Annex-B video frame into a compact binary WebSocket message.
///
/// Layout (28 bytes, big-endian):
/// - `[0..4]`   magic `"VWVF"`
/// - `[4]`      version (`1`)
/// - `[5]`      codec (`1 = H264`, `2 = Hevc`, `3 = Av1`)
/// - `[6]`      flags (`0x01 = keyframe`)
/// - `[7]`      reserved (`0`)
/// - `[8..16]`  `frame_id: u64`
/// - `[16..24]` `pts_us: u64`
/// - `[24..26]` `width: u16`
/// - `[26..28]` `height: u16`
/// - `[28..]`   Annex-B bitstream payload
pub fn encode_ws_video_frame(frame: &ReassembledVideoFrame) -> Vec<u8> {
    let mut out = Vec::with_capacity(WS_VIDEO_HEADER_LEN + frame.data.len());
    out.extend_from_slice(&WS_VIDEO_MAGIC);
    out.push(WS_VIDEO_VERSION);
    out.push(frame.codec as u8);
    out.push(if frame.is_keyframe {
        WS_VIDEO_FLAG_KEYFRAME
    } else {
        0
    });
    out.push(0);
    out.extend_from_slice(&frame.frame_id.to_be_bytes());
    out.extend_from_slice(&frame.timestamp_us.to_be_bytes());
    out.extend_from_slice(&frame.width.to_be_bytes());
    out.extend_from_slice(&frame.height.to_be_bytes());
    out.extend_from_slice(&frame.data);
    out
}

/// Decodes a binary WebSocket video frame into its header and Annex-B payload slice.
pub fn decode_ws_video_frame(buf: &[u8]) -> Result<(WsVideoFrameHeader, &[u8]), String> {
    if buf.len() < WS_VIDEO_HEADER_LEN {
        return Err(format!(
            "binary frame too short: {} < {}",
            buf.len(),
            WS_VIDEO_HEADER_LEN
        ));
    }
    if buf[0..4] != WS_VIDEO_MAGIC {
        return Err("invalid VWVF video frame magic".to_string());
    }
    let version = buf[4];
    if version != WS_VIDEO_VERSION {
        return Err(format!("unsupported video frame version {version}"));
    }
    let codec = VideoCodec::from_u8(buf[5])
        .ok_or_else(|| format!("unknown video codec tag {}", buf[5]))?;
    let flags = buf[6];
    let is_keyframe = (flags & WS_VIDEO_FLAG_KEYFRAME) != 0;
    let frame_id = u64::from_be_bytes(buf[8..16].try_into().unwrap());
    let pts_us = u64::from_be_bytes(buf[16..24].try_into().unwrap());
    let width = u16::from_be_bytes(buf[24..26].try_into().unwrap());
    let height = u16::from_be_bytes(buf[26..28].try_into().unwrap());

    Ok((
        WsVideoFrameHeader {
            version,
            codec,
            is_keyframe,
            frame_id,
            pts_us,
            width,
            height,
        },
        &buf[WS_VIDEO_HEADER_LEN..],
    ))
}

/// JSON messages sent from Browser -> `vireo-web-gateway`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientWsMessage {
    Connect {
        /// 9-digit pairing code (e.g. `"482-910-374"`) or `vireo://connect/...` URI.
        code: String,
        #[serde(default)]
        pin: Option<String>,
        #[serde(default)]
        coord_url: Option<String>,
        #[serde(default)]
        relay_url: Option<String>,
        #[serde(default)]
        allow_public_relay: Option<bool>,
        #[serde(default)]
        max_bitrate_kbps: Option<u32>,
        #[serde(default)]
        client_name: Option<String>,
    },
    MouseMoveAbs {
        x: f32,
        y: f32,
    },
    MouseMoveRel {
        dx: i32,
        dy: i32,
    },
    MouseButton {
        /// 1 = left, 2 = middle, 3 = right, 4 = back/side, 5 = forward/extra
        button: u8,
        pressed: bool,
    },
    MouseWheel {
        dx: i32,
        dy: i32,
    },
    Key {
        /// DOM `KeyboardEvent.code` (e.g. `"KeyA"`, `"ControlRight"`).
        #[serde(default)]
        code: Option<String>,
        /// Optional direct Linux evdev scancode (overrides `code` if provided).
        #[serde(default)]
        scancode: Option<u32>,
        pressed: bool,
        /// Optional Cmd <-> Ctrl modifier swap for macOS browsers controlling Linux hosts.
        #[serde(default)]
        swap_cmd_ctrl: bool,
    },
    Clipboard {
        text: String,
    },
    RequestKeyframe,
    Ping {
        ts_ms: u64,
    },
    Disconnect {
        #[serde(default)]
        reason: Option<String>,
    },
}

/// JSON messages sent from `vireo-web-gateway` -> Browser.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerWsMessage {
    Progress {
        step: u8,
        total: u8,
        stage: String,
        message: String,
    },
    Connected {
        peer_name: String,
        device_code: String,
        endpoint_id: String,
        path: LinkPath,
        rtt_ms: u32,
        negotiated_max_bitrate_kbps: u32,
    },
    LinkStats {
        path: LinkPath,
        rtt_ms: u32,
        fps: f32,
        bitrate_kbps: u32,
        bitrate_cap_kbps: u32,
        width: u16,
        height: u16,
        codec: Option<VideoCodec>,
        dropped_frames: u64,
    },
    Clipboard {
        text: String,
    },
    Pong {
        ts_ms: u64,
    },
    Error {
        code: String,
        message: String,
        fatal: bool,
    },
    Disconnected {
        reason: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_video_frame_roundtrip() {
        let frame = ReassembledVideoFrame {
            frame_id: 42,
            timestamp_us: 987_654_321,
            codec: VideoCodec::H264,
            is_keyframe: true,
            width: 2560,
            height: 1440,
            data: vec![0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0x00, 0x1E],
        };
        let encoded = encode_ws_video_frame(&frame);
        assert_eq!(encoded.len(), WS_VIDEO_HEADER_LEN + frame.data.len());
        let (hdr, payload) = decode_ws_video_frame(&encoded).unwrap();
        assert_eq!(hdr.version, WS_VIDEO_VERSION);
        assert_eq!(hdr.codec, VideoCodec::H264);
        assert!(hdr.is_keyframe);
        assert_eq!(hdr.frame_id, 42);
        assert_eq!(hdr.pts_us, 987_654_321);
        assert_eq!(hdr.width, 2560);
        assert_eq!(hdr.height, 1440);
        assert_eq!(payload, frame.data.as_slice());
    }

    #[test]
    fn parses_client_connect_json() {
        let raw = r#"{"type":"connect","code":"482-910-374","pin":"123456","max_bitrate_kbps":12000}"#;
        let msg: ClientWsMessage = serde_json::from_str(raw).unwrap();
        assert_eq!(
            msg,
            ClientWsMessage::Connect {
                code: "482-910-374".into(),
                pin: Some("123456".into()),
                coord_url: None,
                relay_url: None,
                allow_public_relay: None,
                max_bitrate_kbps: Some(12000),
                client_name: None,
            }
        );
    }
}
