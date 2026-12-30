import { resolveWebCodecsString } from '../protocol/videoFrame';
import type { EncodedVideoPacket } from '../types';

export interface DecoderCallbacks {
  onFirstFrame?: (width: number, height: number) => void;
  onResolutionChange?: (width: number, height: number) => void;
  onFrameRendered?: (timestampMs: number) => void;
  onError?: (message: string) => void;
  onRequestKeyframe?: () => void;
}

export interface WebCodecsCapability {
  supported: boolean;
  reason?: string;
}

export function checkWebCodecsSupport(): WebCodecsCapability {
  if (typeof window === 'undefined') {
    return { supported: false, reason: 'Not running in a browser environment.' };
  }
  if (typeof VideoDecoder === 'undefined' || typeof EncodedVideoChunk === 'undefined') {
    const secureHint = !window.isSecureContext
      ? ' WebCodecs requires HTTPS or localhost (secure context).'
      : '';
    return {
      supported: false,
      reason: `This browser does not expose the WebCodecs VideoDecoder API.${secureHint} Use Chromium/Chrome/Edge 94+, Safari 16.4+, or Firefox 130+.`,
    };
  }
  return { supported: true };
}

/**
 * Low-latency WebCodecs hardware-accelerated video decoder rendering directly onto a <canvas>.
 * Always closes every decoded `VideoFrame` immediately after drawing to prevent GPU leaks.
 */
export class WebCodecsRenderer {
  private canvas: HTMLCanvasElement;
  private ctx: CanvasRenderingContext2D | null;
  private decoder: VideoDecoder | null = null;
  private callbacks: DecoderCallbacks;

  private activeCodecString: string | null = null;
  private configuredWidth = 0;
  private configuredHeight = 0;
  private waitingForKeyframe = true;
  private hasRenderedFirstFrame = false;
  private lastKeyframeReqAt = 0;

  constructor(canvas: HTMLCanvasElement, callbacks: DecoderCallbacks = {}) {
    this.canvas = canvas;
    this.ctx = canvas.getContext('2d', { alpha: false, desynchronized: true });
    this.callbacks = callbacks;
  }

  public getVideoDimensions(): { width: number; height: number } {
    return { width: this.configuredWidth, height: this.configuredHeight };
  }

  public decode(packet: EncodedVideoPacket): void {
    if (typeof VideoDecoder === 'undefined' || typeof EncodedVideoChunk === 'undefined') {
      return;
    }

    if (this.waitingForKeyframe && !packet.isKeyframe) {
      this.maybeRequestKeyframe();
      return;
    }

    const desiredCodec = packet.isKeyframe
      ? resolveWebCodecsString(packet.codec, packet.payload)
      : this.activeCodecString ?? resolveWebCodecsString(packet.codec, packet.payload);

    const dimensionsChanged =
      packet.width > 0 &&
      packet.height > 0 &&
      (packet.width !== this.configuredWidth || packet.height !== this.configuredHeight);

    if (
      !this.decoder ||
      this.decoder.state === 'closed' ||
      this.activeCodecString !== desiredCodec ||
      (packet.isKeyframe && dimensionsChanged)
    ) {
      if (!packet.isKeyframe) {
        this.waitingForKeyframe = true;
        this.maybeRequestKeyframe();
        return;
      }
      this.configureDecoder(desiredCodec, packet.width, packet.height);
    }

    if (!this.decoder || this.decoder.state !== 'configured') {
      return;
    }

    // Drop delta frames if browser decoder queue backs up to preserve real-time latency.
    if (!packet.isKeyframe && this.decoder.decodeQueueSize > 3) {
      return;
    }

    try {
      const chunk = new EncodedVideoChunk({
        type: packet.isKeyframe ? 'key' : 'delta',
        timestamp: packet.ptsUs,
        data: packet.payload,
      });
      this.decoder.decode(chunk);
      if (packet.isKeyframe) {
        this.waitingForKeyframe = false;
      }
    } catch (err) {
      this.waitingForKeyframe = true;
      this.maybeRequestKeyframe();
      const msg = err instanceof Error ? err.message : String(err);
      this.callbacks.onError?.(`WebCodecs decode error: ${msg}`);
    }
  }

  public reset(): void {
    this.waitingForKeyframe = true;
    this.activeCodecString = null;
    if (this.decoder) {
      try {
        if (this.decoder.state !== 'closed') {
          this.decoder.close();
        }
      } catch {
        // Ignore close errors during teardown
      }
      this.decoder = null;
    }
  }

  public destroy(): void {
    this.reset();
    this.hasRenderedFirstFrame = false;
  }

  private configureDecoder(codecString: string, width: number, height: number): void {
    this.reset();

    const decoder = new VideoDecoder({
      output: (frame: VideoFrame) => {
        try {
          const fw = frame.displayWidth || frame.codedWidth;
          const fh = frame.displayHeight || frame.codedHeight;
          if (fw > 0 && fh > 0) {
            if (this.canvas.width !== fw || this.canvas.height !== fh) {
              this.canvas.width = fw;
              this.canvas.height = fh;
              this.configuredWidth = fw;
              this.configuredHeight = fh;
              this.callbacks.onResolutionChange?.(fw, fh);
            }
            if (this.ctx) {
              this.ctx.drawImage(frame, 0, 0, fw, fh);
            }
            if (!this.hasRenderedFirstFrame) {
              this.hasRenderedFirstFrame = true;
              this.callbacks.onFirstFrame?.(fw, fh);
            }
            this.callbacks.onFrameRendered?.(performance.now());
          }
        } finally {
          frame.close();
        }
      },
      error: (err: DOMException) => {
        this.waitingForKeyframe = true;
        this.maybeRequestKeyframe();
        this.callbacks.onError?.(`VideoDecoder error: ${err.message}`);
      },
    });

    const config: VideoDecoderConfig = {
      codec: codecString,
      hardwareAcceleration: 'prefer-hardware',
      optimizeForLatency: true,
    };
    if (width > 0 && height > 0) {
      config.codedWidth = width;
      config.codedHeight = height;
    }

    decoder.configure(config);
    this.decoder = decoder;
    this.activeCodecString = codecString;
    if (width > 0 && height > 0) {
      this.configuredWidth = width;
      this.configuredHeight = height;
    }
  }

  private maybeRequestKeyframe(): void {
    const now = performance.now();
    if (now - this.lastKeyframeReqAt > 1200) {
      this.lastKeyframeReqAt = now;
      this.callbacks.onRequestKeyframe?.();
    }
  }
}
