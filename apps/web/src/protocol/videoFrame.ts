import type { EncodedVideoPacket, VideoCodec } from '../types';

const MAGIC_0 = 0x56; // 'V'
const MAGIC_1 = 0x57; // 'W'
const MAGIC_2 = 0x56; // 'V'
const MAGIC_3 = 0x46; // 'F'

export const WS_VIDEO_HEADER_LEN = 28;
const WS_VIDEO_VERSION = 1;
const FLAG_KEYFRAME = 0x01;

function decodeCodec(tag: number): VideoCodec | null {
  switch (tag) {
    case 1:
      return 'h264';
    case 2:
      return 'hevc';
    case 3:
      return 'av1';
    default:
      return null;
  }
}

/**
 * Decodes a compact binary `VWVF` WebSocket frame produced by `vireo-web-gateway`.
 */
export function decodeWsVideoFrame(buffer: ArrayBuffer): EncodedVideoPacket | null {
  if (buffer.byteLength < WS_VIDEO_HEADER_LEN) {
    return null;
  }
  const bytes = new Uint8Array(buffer);
  if (
    bytes[0] !== MAGIC_0 ||
    bytes[1] !== MAGIC_1 ||
    bytes[2] !== MAGIC_2 ||
    bytes[3] !== MAGIC_3
  ) {
    return null;
  }
  const version = bytes[4];
  if (version !== WS_VIDEO_VERSION) {
    return null;
  }
  const codec = decodeCodec(bytes[5]);
  if (!codec) {
    return null;
  }
  const isKeyframe = (bytes[6] & FLAG_KEYFRAME) !== 0;

  const view = new DataView(buffer);
  const frameId = Number(view.getBigUint64(8, false));
  const ptsUs = Number(view.getBigUint64(16, false));
  const width = view.getUint16(24, false);
  const height = view.getUint16(26, false);

  return {
    version,
    codec,
    isKeyframe,
    frameId,
    ptsUs,
    width,
    height,
    payload: bytes.subarray(WS_VIDEO_HEADER_LEN),
  };
}

/**
 * Scans an H.264 Annex-B bitstream for an SPS NAL unit (type 7) and extracts
 * the exact RFC 6381 WebCodecs codec string (e.g. `avc1.640033`).
 */
export function detectH264CodecString(annexB: Uint8Array): string {
  const len = annexB.length;
  for (let i = 0; i + 7 < len; i++) {
    let naluOffset = -1;
    if (annexB[i] === 0 && annexB[i + 1] === 0 && annexB[i + 2] === 1) {
      naluOffset = i + 3;
    } else if (
      i + 8 < len &&
      annexB[i] === 0 &&
      annexB[i + 1] === 0 &&
      annexB[i + 2] === 0 &&
      annexB[i + 3] === 1
    ) {
      naluOffset = i + 4;
    }

    if (naluOffset !== -1 && naluOffset + 3 < len) {
      const nalType = annexB[naluOffset] & 0x1f;
      if (nalType === 7) {
        const profile = annexB[naluOffset + 1].toString(16).padStart(2, '0');
        const constraints = annexB[naluOffset + 2].toString(16).padStart(2, '0');
        const level = annexB[naluOffset + 3].toString(16).padStart(2, '0');
        return `avc1.${profile}${constraints}${level}`;
      }
    }
  }
  // High Profile Level 5.1 fallback (supports up to 4K60)
  return 'avc1.640033';
}

export function resolveWebCodecsString(codec: VideoCodec, payload: Uint8Array): string {
  switch (codec) {
    case 'h264':
      return detectH264CodecString(payload);
    case 'hevc':
      return 'hvc1.1.6.L120.90';
    case 'av1':
      return 'av01.0.08M.08';
  }
}
