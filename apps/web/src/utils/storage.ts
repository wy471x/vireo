import type { RecentDevice, VireoSettings } from '../types';
import { defaultGatewayWsUrl } from './deviceCode';

const SETTINGS_KEY = 'vireo.web.settings.v1';
const RECENTS_KEY = 'vireo.web.recents.v1';
const MAX_RECENTS = 8;

function detectMacPlatform(): boolean {
  if (typeof navigator === 'undefined') return false;
  return /mac|iphone|ipad/i.test(navigator.platform || navigator.userAgent);
}

export function getDefaultSettings(): VireoSettings {
  return {
    gatewayWsUrl: defaultGatewayWsUrl(),
    coordUrl: '',
    relayUrl: '',
    allowPublicRelay: true,
    maxBitrateKbps: 0,
    modifierMapping: detectMacPlatform() ? 'swap_cmd_ctrl' : 'passthrough',
    transportKind: 'websocket',
  };
}

export function loadSettings(): VireoSettings {
  const defaults = getDefaultSettings();
  try {
    const raw = localStorage.getItem(SETTINGS_KEY);
    if (!raw) return defaults;
    const parsed = JSON.parse(raw) as Partial<VireoSettings>;
    return {
      gatewayWsUrl: parsed.gatewayWsUrl?.trim() || defaults.gatewayWsUrl,
      coordUrl: parsed.coordUrl ?? defaults.coordUrl,
      relayUrl: parsed.relayUrl ?? defaults.relayUrl,
      allowPublicRelay: parsed.allowPublicRelay ?? defaults.allowPublicRelay,
      maxBitrateKbps:
        typeof parsed.maxBitrateKbps === 'number' && parsed.maxBitrateKbps >= 0
          ? parsed.maxBitrateKbps
          : defaults.maxBitrateKbps,
      modifierMapping:
        parsed.modifierMapping === 'swap_cmd_ctrl' || parsed.modifierMapping === 'passthrough'
          ? parsed.modifierMapping
          : defaults.modifierMapping,
      transportKind: parsed.transportKind === 'webrtc' ? 'webrtc' : 'websocket',
    };
  } catch {
    return defaults;
  }
}

export function saveSettings(settings: VireoSettings): void {
  try {
    localStorage.setItem(SETTINGS_KEY, JSON.stringify(settings));
  } catch {
    // Ignore storage quota / private-browsing errors
  }
}

export function loadRecentDevices(): RecentDevice[] {
  try {
    const raw = localStorage.getItem(RECENTS_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.slice(0, MAX_RECENTS) as RecentDevice[];
  } catch {
    return [];
  }
}

export function upsertRecentDevice(device: RecentDevice): RecentDevice[] {
  const current = loadRecentDevices();
  const filtered = current.filter((d) => d.code !== device.code);
  const next = [device, ...filtered].slice(0, MAX_RECENTS);
  try {
    localStorage.setItem(RECENTS_KEY, JSON.stringify(next));
  } catch {
    // Ignore storage errors
  }
  return next;
}

export function removeRecentDevice(code: string): RecentDevice[] {
  const next = loadRecentDevices().filter((d) => d.code !== code);
  try {
    localStorage.setItem(RECENTS_KEY, JSON.stringify(next));
  } catch {
    // Ignore storage errors
  }
  return next;
}
