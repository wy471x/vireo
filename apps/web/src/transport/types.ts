import type {
  ConnectOptions,
  ConnectionProgress,
  EncodedVideoPacket,
  LinkTelemetry,
  RemoteInputEvent,
  SessionInfo,
  TransportError,
  TransportKind,
} from '../types';

export interface TransportCallbacks {
  onProgress?: (progress: ConnectionProgress) => void;
  onConnected?: (info: SessionInfo) => void;
  onVideoFrame?: (frame: EncodedVideoPacket) => void;
  onLinkStats?: (stats: LinkTelemetry) => void;
  onClipboard?: (text: string) => void;
  onError?: (error: TransportError) => void;
  onDisconnected?: (reason: string) => void;
}

/**
 * Pluggable transport abstraction so WebSocket + WebCodecs works immediately
 * and a future WebRTC DataChannel transport plugs in with zero UI changes.
 */
export interface TransportAdapter {
  readonly kind: TransportKind;
  readonly label: string;
  connect(options: ConnectOptions, callbacks: TransportCallbacks): Promise<void>;
  sendInput(event: RemoteInputEvent): void;
  sendClipboard(text: string): void;
  requestKeyframe(): void;
  disconnect(reason?: string): void;
}
