//! Reassembler for `vireo_proto::VideoDatagramHeader` QUIC datagram fragments.

use std::collections::HashMap;

use bytes::Bytes;
use vireo_proto::{VideoCodec, VideoDatagramHeader};

#[derive(Debug, Clone)]
pub struct ReassembledVideoFrame {
    pub frame_id: u64,
    pub timestamp_us: u64,
    pub codec: VideoCodec,
    pub is_keyframe: bool,
    pub width: u16,
    pub height: u16,
    pub data: Vec<u8>,
}

struct PendingDatagramFrame {
    timestamp_us: u64,
    codec: VideoCodec,
    is_keyframe: bool,
    width: u16,
    height: u16,
    frag_count: u16,
    received: usize,
    frags: Vec<Option<Bytes>>,
}

/// Bounded reassembler for unreliable QUIC video datagrams.
/// Drops stale incomplete frames so packet loss never stalls subsequent keyframes.
#[derive(Default)]
pub struct VideoDatagramReassembler {
    pending: HashMap<u64, PendingDatagramFrame>,
    pub dropped_frames: u64,
}

impl VideoDatagramReassembler {
    pub fn push(&mut self, hdr: VideoDatagramHeader, payload: Bytes) -> Option<ReassembledVideoFrame> {
        if hdr.frag_count == 0 || hdr.frag_index >= hdr.frag_count {
            return None;
        }

        if hdr.frag_count == 1 {
            return Some(ReassembledVideoFrame {
                frame_id: hdr.frame_id,
                timestamp_us: hdr.timestamp_us,
                codec: hdr.codec,
                is_keyframe: hdr.is_keyframe,
                width: hdr.width,
                height: hdr.height,
                data: payload.to_vec(),
            });
        }

        if self.pending.len() > 8 {
            let min_keep = hdr.frame_id.saturating_sub(4);
            let before = self.pending.len();
            self.pending.retain(|&fid, _| fid >= min_keep);
            self.dropped_frames += before.saturating_sub(self.pending.len()) as u64;
        }

        let entry = self
            .pending
            .entry(hdr.frame_id)
            .or_insert_with(|| PendingDatagramFrame {
                timestamp_us: hdr.timestamp_us,
                codec: hdr.codec,
                is_keyframe: hdr.is_keyframe,
                width: hdr.width,
                height: hdr.height,
                frag_count: hdr.frag_count,
                received: 0,
                frags: vec![None; hdr.frag_count as usize],
            });

        let slot = &mut entry.frags[hdr.frag_index as usize];
        if slot.is_none() {
            *slot = Some(payload);
            entry.received += 1;
        }

        if entry.received == entry.frag_count as usize {
            let done = self.pending.remove(&hdr.frame_id)?;
            let total_len: usize = done.frags.iter().flatten().map(|b| b.len()).sum();
            let mut data = Vec::with_capacity(total_len);
            for frag in done.frags.into_iter().flatten() {
                data.extend_from_slice(&frag);
            }
            return Some(ReassembledVideoFrame {
                frame_id: hdr.frame_id,
                timestamp_us: done.timestamp_us,
                codec: done.codec,
                is_keyframe: done.is_keyframe,
                width: done.width,
                height: done.height,
                data,
            });
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vireo_proto::{VIDEO_DATAGRAM_HEADER_LEN, VideoFrameHeader, packetize_video_frame};

    #[test]
    fn reassembles_out_of_order_quic_datagrams() {
        let hdr = VideoFrameHeader {
            frame_id: 99,
            timestamp_us: 555_666,
            codec: VideoCodec::H264,
            width: 1920,
            height: 1080,
            is_keyframe: true,
        };
        let payload: Vec<u8> = (0..3500).map(|i| (i % 251) as u8).collect();
        let mut pkts = packetize_video_frame(&hdr, &payload, 1200).unwrap();
        pkts.reverse();

        let mut reassembler = VideoDatagramReassembler::default();
        let mut out = None;
        for pkt in pkts {
            let d_hdr = VideoDatagramHeader::from_bytes(&pkt).unwrap();
            let body = Bytes::copy_from_slice(&pkt[VIDEO_DATAGRAM_HEADER_LEN..]);
            out = reassembler.push(d_hdr, body);
        }

        let frame = out.expect("reassembled frame");
        assert_eq!(frame.frame_id, 99);
        assert_eq!(frame.data, payload);
        assert!(frame.is_keyframe);
    }
}
