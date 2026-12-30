export type LinkPath = 'lan_direct' | 'p2p_direct' | 'relay';

export type VideoCodec = 'h264' | 'hevc' | 'av1';

export type ScaleMode = 'fit' | 'native';

export type HudSnap = 'left' | 'center' | 'right';

export type ModifierMapping = 'passthrough' | 'swap_cmd_ctrl';

export type TransportKind = 'websocket' | 'webrtc';

export interface ConnectOptions {
  code: string;
  pin?: string;
  gatewayWsUrl: string;
  coordUrl?: string;
  relayUrl?: string;
  allowPublicRelay: boolean;
  maxBitrateKbps?: number;
  clientName?: string;
}

export interface ConnectionProgress {
  step: number;
  total: number;
  stage: string;
  message: string;
}

export interface SessionInfo {
  peerName: string;
  deviceCode: string;
  endpointId: string;
  path: LinkPath;
  rttMs: number;
  negotiatedMaxBitrateKbps: number;
}

export interface LinkTelemetry {
  path: LinkPath;
  rttMs: number;
  fps: number;
  bitrateKbps: number;
  bitrateCapKbps: number;
  width: number;
  height: number;
  codec: VideoCodec | null;
  droppedFrames: number;
}

export interface EncodedVideoPacket {
  version: number;
  codec: VideoCodec;
  isKeyframe: boolean;
  frameId: number;
  ptsUs: number;
  width: number;
  height: number;
  payload: Uint8Array;
}

export type RemoteInputEvent =
  | { type: 'mouse_move_abs'; x: number; y: number }
  | { type: 'mouse_move_rel'; dx: number; dy: number }
  | { type: 'mouse_button'; button: number; pressed: boolean }
  | { type: 'mouse_wheel'; dx: number; dy: number }
  | { type: 'key'; code: string; pressed: boolean; swap_cmd_ctrl: boolean };

export interface RecentDevice {
  code: string; // 9 digits normalized
  name: string;
  lastPath: LinkPath;
  lastConnectedAt: number;
  coordUrl?: string;
  relayUrl?: string;
}

export interface VireoSettings {
  gatewayWsUrl: string;
  coordUrl: string;
  relayUrl: string;
  allowPublicRelay: boolean;
  maxBitrateKbps: number; // 0 = auto
  modifierMapping: ModifierMapping;
  transportKind: TransportKind;
}

export interface TransportError {
  code: string;
  message: string;
  fatal: boolean;
}
