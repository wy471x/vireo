import { decodeWsVideoFrame } from '../protocol/videoFrame';
import type {
  ConnectOptions,
  LinkPath,
  RemoteInputEvent,
  VideoCodec,
} from '../types';
import type { TransportAdapter, TransportCallbacks } from './types';

type ServerEnvelope =
  | {
      type: 'progress';
      step: number;
      total: number;
      stage: string;
      message: string;
    }
  | {
      type: 'connected';
      peer_name: string;
      device_code: string;
      endpoint_id: string;
      path: LinkPath;
      rtt_ms: number;
      negotiated_max_bitrate_kbps: number;
    }
  | {
      type: 'link_stats';
      path: LinkPath;
      rtt_ms: number;
      fps: number;
      bitrate_kbps: number;
      bitrate_cap_kbps: number;
      width: number;
      height: number;
      codec: VideoCodec | null;
      dropped_frames: number;
    }
  | {
      type: 'clipboard';
      text: string;
    }
  | {
      type: 'pong';
      ts_ms: number;
    }
  | {
      type: 'error';
      code: string;
      message: string;
      fatal: boolean;
    }
  | {
      type: 'disconnected';
      reason: string;
    };

export class WebSocketTransportAdapter implements TransportAdapter {
  readonly kind = 'websocket' as const;
  readonly label = 'WebSocket + WebCodecs';

  private ws: WebSocket | null = null;
  private callbacks: TransportCallbacks = {};
  private closedByClient = false;
  private disconnectedEmitted = false;
  private pingTimer: number | null = null;

  async connect(options: ConnectOptions, callbacks: TransportCallbacks): Promise<void> {
    this.cleanupSocket();
    this.callbacks = callbacks;
    this.closedByClient = false;
    this.disconnectedEmitted = false;

    this.callbacks.onProgress?.({
      step: 1,
      total: 4,
      stage: 'gateway',
      message: 'Opening WebSocket channel to Vireo gateway…',
    });

    await new Promise<void>((resolve, reject) => {
      let settled = false;
      let ws: WebSocket;
      try {
        ws = new WebSocket(options.gatewayWsUrl);
      } catch (err) {
        const msg = err instanceof Error ? err.message : 'Invalid gateway WebSocket URL';
        this.callbacks.onError?.({
          code: 'gateway_url_invalid',
          message: msg,
          fatal: true,
        });
        reject(new Error(msg));
        return;
      }

      ws.binaryType = 'arraybuffer';
      this.ws = ws;

      ws.onopen = () => {
        if (!settled) {
          settled = true;
          resolve();
        }
        const payload = {
          type: 'connect',
          code: options.code,
          pin: options.pin?.trim() ? options.pin.trim() : undefined,
          coord_url: options.coordUrl?.trim() ? options.coordUrl.trim() : undefined,
          relay_url: options.relayUrl?.trim() ? options.relayUrl.trim() : undefined,
          allow_public_relay: options.allowPublicRelay,
          max_bitrate_kbps:
            options.maxBitrateKbps && options.maxBitrateKbps > 0
              ? options.maxBitrateKbps
              : undefined,
          client_name: options.clientName || 'vireo-web',
        };
        this.sendJson(payload);

        this.pingTimer = window.setInterval(() => {
          if (this.ws?.readyState === WebSocket.OPEN) {
            this.sendJson({ type: 'ping', ts_ms: Date.now() });
          }
        }, 10_000);
      };

      ws.onmessage = (event: MessageEvent) => {
        if (event.data instanceof ArrayBuffer) {
          const frame = decodeWsVideoFrame(event.data);
          if (frame) {
            this.callbacks.onVideoFrame?.(frame);
          }
          return;
        }

        if (typeof event.data === 'string') {
          this.handleTextMessage(event.data);
        }
      };

      ws.onerror = () => {
        if (!settled) {
          settled = true;
          const msg = `Unable to reach Vireo gateway at ${options.gatewayWsUrl}`;
          this.callbacks.onError?.({
            code: 'gateway_unreachable',
            message: msg,
            fatal: true,
          });
          reject(new Error(msg));
        }
      };

      ws.onclose = (ev: CloseEvent) => {
        this.stopPing();
        this.ws = null;
        if (!settled) {
          settled = true;
          const msg = ev.reason || 'Gateway closed the connection before session start';
          this.callbacks.onError?.({
            code: 'gateway_closed',
            message: msg,
            fatal: true,
          });
          reject(new Error(msg));
          return;
        }
        if (!this.disconnectedEmitted) {
          this.disconnectedEmitted = true;
          const reason = this.closedByClient
            ? 'Disconnected'
            : ev.reason || 'Connection to gateway closed';
          this.callbacks.onDisconnected?.(reason);
        }
      };
    });
  }

  sendInput(event: RemoteInputEvent): void {
    this.sendJson(event);
  }

  sendClipboard(text: string): void {
    this.sendJson({ type: 'clipboard', text });
  }

  requestKeyframe(): void {
    this.sendJson({ type: 'request_keyframe' });
  }

  disconnect(reason = 'User disconnected'): void {
    this.closedByClient = true;
    if (this.ws && this.ws.readyState === WebSocket.OPEN) {
      this.sendJson({ type: 'disconnect', reason });
    }
    this.cleanupSocket();
    if (!this.disconnectedEmitted) {
      this.disconnectedEmitted = true;
      this.callbacks.onDisconnected?.(reason);
    }
  }

  private handleTextMessage(raw: string): void {
    let msg: ServerEnvelope;
    try {
      msg = JSON.parse(raw) as ServerEnvelope;
    } catch {
      return;
    }

    switch (msg.type) {
      case 'progress':
        this.callbacks.onProgress?.({
          step: msg.step,
          total: msg.total,
          stage: msg.stage,
          message: msg.message,
        });
        break;
      case 'connected':
        this.callbacks.onConnected?.({
          peerName: msg.peer_name,
          deviceCode: msg.device_code,
          endpointId: msg.endpoint_id,
          path: msg.path,
          rttMs: msg.rtt_ms,
          negotiatedMaxBitrateKbps: msg.negotiated_max_bitrate_kbps,
        });
        break;
      case 'link_stats':
        this.callbacks.onLinkStats?.({
          path: msg.path,
          rttMs: msg.rtt_ms,
          fps: msg.fps,
          bitrateKbps: msg.bitrate_kbps,
          bitrateCapKbps: msg.bitrate_cap_kbps,
          width: msg.width,
          height: msg.height,
          codec: msg.codec,
          droppedFrames: msg.dropped_frames,
        });
        break;
      case 'clipboard':
        this.callbacks.onClipboard?.(msg.text);
        break;
      case 'error':
        this.callbacks.onError?.({
          code: msg.code,
          message: msg.message,
          fatal: msg.fatal,
        });
        if (msg.fatal) {
          this.disconnectedEmitted = true;
        }
        break;
      case 'disconnected':
        if (!this.disconnectedEmitted) {
          this.disconnectedEmitted = true;
          this.callbacks.onDisconnected?.(msg.reason);
        }
        break;
      case 'pong':
        break;
    }
  }

  private sendJson(payload: unknown): void {
    if (this.ws && this.ws.readyState === WebSocket.OPEN) {
      this.ws.send(JSON.stringify(payload));
    }
  }

  private stopPing(): void {
    if (this.pingTimer !== null) {
      window.clearInterval(this.pingTimer);
      this.pingTimer = null;
    }
  }

  private cleanupSocket(): void {
    this.stopPing();
    if (this.ws) {
      const sock = this.ws;
      this.ws = null;
      sock.onopen = null;
      sock.onmessage = null;
      sock.onerror = null;
      sock.onclose = null;
      if (sock.readyState === WebSocket.OPEN || sock.readyState === WebSocket.CONNECTING) {
        sock.close(1000, 'client closed');
      }
    }
  }
}
