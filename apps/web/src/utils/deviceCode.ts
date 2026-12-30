export interface ParsedDeviceInput {
  digits: string;
  formatted: string;
  coordUrl?: string;
  relayUrl?: string;
  isComplete: boolean;
}

/**
 * Parses raw user input (digits, hyphens, spaces, `vireo://123-456-789`, or
 * `vireo://connect/482-910-374?coord=...&relay=...`) into a clean 9-digit code
 * plus optional coordinator / relay overrides.
 */
export function parseDeviceInput(raw: string): ParsedDeviceInput {
  const trimmed = raw.trim();
  let codeSegment = trimmed;
  let coordUrl: string | undefined;
  let relayUrl: string | undefined;

  if (trimmed.toLowerCase().startsWith('vireo://')) {
    const withoutScheme = trimmed.slice('vireo://'.length);
    const [pathPart, queryPart] = withoutScheme.split('?', 2);
    const cleanedPath = pathPart.replace(/^connect\//i, '');
    codeSegment = cleanedPath;

    if (queryPart) {
      const params = new URLSearchParams(queryPart);
      const coord = params.get('coord')?.trim();
      const relay = params.get('relay')?.trim();
      if (coord) coordUrl = coord;
      if (relay) relayUrl = relay;
    }
  }

  const digits = codeSegment.replace(/\D/g, '').slice(0, 9);
  return {
    digits,
    formatted: formatDeviceCode(digits),
    coordUrl,
    relayUrl,
    isComplete: digits.length === 9,
  };
}

export function formatDeviceCode(digits: string): string {
  const clean = digits.replace(/\D/g, '').slice(0, 9);
  if (clean.length <= 3) return clean;
  if (clean.length <= 6) return `${clean.slice(0, 3)}-${clean.slice(3)}`;
  return `${clean.slice(0, 3)}-${clean.slice(3, 6)}-${clean.slice(6)}`;
}

export function defaultGatewayWsUrl(): string {
  if (typeof window === 'undefined') {
    return 'ws://127.0.0.1:8080/ws/session';
  }
  const proto = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
  return `${proto}//${window.location.host}/ws/session`;
}

export function formatBitrate(kbps: number): string {
  if (kbps >= 1000) {
    return `${(kbps / 1000).toFixed(1)} Mbps`;
  }
  return `${Math.round(kbps)} kbps`;
}

export function formatRelativeTime(timestampMs: number): string {
  const diffSec = Math.max(0, Math.floor((Date.now() - timestampMs) / 1000));
  if (diffSec < 60) return 'just now';
  const diffMin = Math.floor(diffSec / 60);
  if (diffMin < 60) return `${diffMin}m ago`;
  const diffHr = Math.floor(diffMin / 60);
  if (diffHr < 24) return `${diffHr}h ago`;
  const diffDay = Math.floor(diffHr / 24);
  return `${diffDay}d ago`;
}
