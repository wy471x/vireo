import type { TransportKind } from '../types';
import type { TransportAdapter } from './types';
import { WebRtcTransportAdapter } from './WebRtcTransportAdapter';
import { WebSocketTransportAdapter } from './WebSocketTransportAdapter';

export type { TransportAdapter, TransportCallbacks } from './types';
export { WebSocketTransportAdapter } from './WebSocketTransportAdapter';
export { WebRtcTransportAdapter } from './WebRtcTransportAdapter';

export function createTransportAdapter(kind: TransportKind): TransportAdapter {
  switch (kind) {
    case 'webrtc':
      return new WebRtcTransportAdapter();
    case 'websocket':
    default:
      return new WebSocketTransportAdapter();
  }
}
