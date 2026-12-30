import type { ConnectOptions, RemoteInputEvent } from '../types';
import type { TransportAdapter, TransportCallbacks } from './types';

/**
 * Future WebRTC DataChannel transport adapter implementing the exact same
 * `TransportAdapter` contract as `WebSocketTransportAdapter`.
 */
export class WebRtcTransportAdapter implements TransportAdapter {
  readonly kind = 'webrtc' as const;
  readonly label = 'WebRTC DataChannel (Upcoming)';

  async connect(_options: ConnectOptions, callbacks: TransportCallbacks): Promise<void> {
    const message =
      'Direct WebRTC DataChannel transport is not yet enabled on this gateway. Switch to WebSocket + WebCodecs in Settings.';
    callbacks.onError?.({
      code: 'transport_not_available',
      message,
      fatal: true,
    });
    throw new Error(message);
  }

  sendInput(_event: RemoteInputEvent): void {
    // Future: transmit input over ordered/unordered RTCDataChannel
  }

  sendClipboard(_text: string): void {
    // Future: transmit clipboard over reliable RTCDataChannel
  }

  requestKeyframe(): void {
    // Future: send PLI/FIR or control DataChannel keyframe request
  }

  disconnect(_reason?: string): void {
    // Future: close RTCPeerConnection
  }
}
