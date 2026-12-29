/**
 * Vireo 9-digit device-code signaling coordinator for Cloudflare Workers + D1.
 *
 * Implements the exact same REST API and Ed25519 signature verification as `crates/vireo-coord`:
 * - GET  /healthz
 * - POST /v1/register
 * - POST /v1/heartbeat
 * - POST /v1/unregister
 * - GET  /v1/resolve/:code
 */

export interface Env {
  DB: D1Database;
}

interface EndpointAddrPayload {
  endpoint_id: string;
  relay_urls?: string[];
  direct_addrs?: string[];
}

interface RegisterRequest {
  code: string;
  device_name: string;
  endpoint_addr: EndpointAddrPayload;
  ttl_secs: number;
  timestamp_ms: number;
  signature_hex: string;
}

interface HeartbeatRequest {
  code: string;
  endpoint_addr: EndpointAddrPayload;
  ttl_secs: number;
  timestamp_ms: number;
  signature_hex: string;
}

interface UnregisterRequest {
  code: string;
  endpoint_id: string;
  timestamp_ms: number;
  signature_hex: string;
}

interface DeviceRow {
  code: string;
  device_name: string;
  endpoint_id: string;
  endpoint_addr_json: string;
  expires_at_ms: number;
  updated_at_ms: number;
}

const MIN_TTL_SECS = 10;
const MAX_TTL_SECS = 600;
const MAX_CLOCK_SKEW_MS = 5 * 60 * 1000;

const CORS_HEADERS: Record<string, string> = {
  "Access-Control-Allow-Origin": "*",
  "Access-Control-Allow-Methods": "GET, POST, OPTIONS",
  "Access-Control-Allow-Headers": "Content-Type",
};

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: {
      "Content-Type": "application/json; charset=utf-8",
      ...CORS_HEADERS,
    },
  });
}

function errorResponse(status: number, message: string): Response {
  return jsonResponse({ error: message }, status);
}

function normalizeCode(raw: string): string | null {
  const digits = raw.replace(/\D/g, "");
  return digits.length === 9 ? digits : null;
}

function clampTtl(ttl: number): number {
  if (!Number.isFinite(ttl)) return 120;
  return Math.max(MIN_TTL_SECS, Math.min(MAX_TTL_SECS, Math.trunc(ttl)));
}

function hexToBytes(hex: string): Uint8Array | null {
  if (hex.length % 2 !== 0 || !/^[0-9a-fA-F]+$/.test(hex)) {
    return null;
  }
  const bytes = new Uint8Array(hex.length / 2);
  for (let i = 0; i < bytes.length; i++) {
    bytes[i] = parseInt(hex.slice(i * 2, i * 2 + 2), 16);
  }
  return bytes;
}

async function verifyEd25519(
  endpointIdHex: string,
  message: string,
  signatureHex: string,
): Promise<boolean> {
  const pubBytes = hexToBytes(endpointIdHex);
  const sigBytes = hexToBytes(signatureHex);
  if (!pubBytes || pubBytes.length !== 32 || !sigBytes || sigBytes.length !== 64) {
    return false;
  }
  try {
    const key = await crypto.subtle.importKey(
      "raw",
      pubBytes,
      { name: "Ed25519" },
      false,
      ["verify"],
    );
    const msgBytes = new TextEncoder().encode(message);
    return await crypto.subtle.verify("Ed25519", key, sigBytes, msgBytes);
  } catch {
    return false;
  }
}

function checkClockSkew(timestampMs: number, now: number): boolean {
  return Number.isFinite(timestampMs) && Math.abs(now - timestampMs) <= MAX_CLOCK_SKEW_MS;
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    if (request.method === "OPTIONS") {
      return new Response(null, { status: 204, headers: CORS_HEADERS });
    }

    const url = new URL(request.url);
    const path = url.pathname.replace(/\/+$/, "") || "/";

    if (request.method === "GET" && path === "/healthz") {
      const now = Date.now();
      const row = await env.DB.prepare(
        "SELECT COUNT(*) as active_codes FROM devices WHERE expires_at_ms > ?",
      )
        .bind(now)
        .first<{ active_codes: number }>();
      return jsonResponse({
        status: "ok",
        service: "vireo-coord-worker",
        active_codes: row?.active_codes ?? 0,
        server_time_ms: now,
      });
    }

    if (request.method === "POST" && path === "/v1/register") {
      let req: RegisterRequest;
      try {
        req = (await request.json()) as RegisterRequest;
      } catch {
        return errorResponse(400, "invalid JSON payload");
      }

      const code = normalizeCode(req.code ?? "");
      if (!code) return errorResponse(400, "invalid 9-digit device code");
      const now = Date.now();
      if (!checkClockSkew(req.timestamp_ms, now)) {
        return errorResponse(400, "timestamp skew too large");
      }

      const endpointId = req.endpoint_addr?.endpoint_id ?? "";
      const msg = `register:${code}:${endpointId}:${req.timestamp_ms}:${req.ttl_secs}`;
      if (!(await verifyEd25519(endpointId, msg, req.signature_hex ?? ""))) {
        return errorResponse(401, "invalid Ed25519 signature");
      }

      const existing = await env.DB.prepare(
        "SELECT endpoint_id, expires_at_ms FROM devices WHERE code = ?",
      )
        .bind(code)
        .first<{ endpoint_id: string; expires_at_ms: number }>();

      if (existing && existing.expires_at_ms > now && existing.endpoint_id !== endpointId) {
        return errorResponse(409, "device code is already claimed by another host");
      }

      const ttlSecs = clampTtl(req.ttl_secs);
      const expiresAtMs = now + ttlSecs * 1000;
      const addrJson = JSON.stringify({
        endpoint_id: endpointId,
        relay_urls: req.endpoint_addr.relay_urls ?? [],
        direct_addrs: req.endpoint_addr.direct_addrs ?? [],
      });

      await env.DB.prepare(
        `INSERT INTO devices (code, device_name, endpoint_id, endpoint_addr_json, expires_at_ms, updated_at_ms)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT(code) DO UPDATE SET
           device_name = excluded.device_name,
           endpoint_id = excluded.endpoint_id,
           endpoint_addr_json = excluded.endpoint_addr_json,
           expires_at_ms = excluded.expires_at_ms,
           updated_at_ms = excluded.updated_at_ms`,
      )
        .bind(code, req.device_name || "vireo-host", endpointId, addrJson, expiresAtMs, now)
        .run();

      return jsonResponse({ code, expires_at_ms: expiresAtMs, ttl_secs: ttlSecs });
    }

    if (request.method === "POST" && path === "/v1/heartbeat") {
      let req: HeartbeatRequest;
      try {
        req = (await request.json()) as HeartbeatRequest;
      } catch {
        return errorResponse(400, "invalid JSON payload");
      }

      const code = normalizeCode(req.code ?? "");
      if (!code) return errorResponse(400, "invalid 9-digit device code");
      const now = Date.now();
      if (!checkClockSkew(req.timestamp_ms, now)) {
        return errorResponse(400, "timestamp skew too large");
      }

      const endpointId = req.endpoint_addr?.endpoint_id ?? "";
      const msg = `heartbeat:${code}:${endpointId}:${req.timestamp_ms}:${req.ttl_secs}`;
      if (!(await verifyEd25519(endpointId, msg, req.signature_hex ?? ""))) {
        return errorResponse(401, "invalid Ed25519 signature");
      }

      const existing = await env.DB.prepare(
        "SELECT endpoint_id, expires_at_ms FROM devices WHERE code = ?",
      )
        .bind(code)
        .first<{ endpoint_id: string; expires_at_ms: number }>();

      if (!existing || existing.expires_at_ms <= now) {
        return errorResponse(404, "device code not found or expired");
      }
      if (existing.endpoint_id !== endpointId) {
        return errorResponse(403, "endpoint_id does not own this device code");
      }

      const ttlSecs = clampTtl(req.ttl_secs);
      const expiresAtMs = now + ttlSecs * 1000;
      const addrJson = JSON.stringify({
        endpoint_id: endpointId,
        relay_urls: req.endpoint_addr.relay_urls ?? [],
        direct_addrs: req.endpoint_addr.direct_addrs ?? [],
      });

      await env.DB.prepare(
        "UPDATE devices SET endpoint_addr_json = ?, expires_at_ms = ?, updated_at_ms = ? WHERE code = ?",
      )
        .bind(addrJson, expiresAtMs, now, code)
        .run();

      return jsonResponse({ code, expires_at_ms: expiresAtMs, ttl_secs: ttlSecs });
    }

    if (request.method === "POST" && path === "/v1/unregister") {
      let req: UnregisterRequest;
      try {
        req = (await request.json()) as UnregisterRequest;
      } catch {
        return errorResponse(400, "invalid JSON payload");
      }

      const code = normalizeCode(req.code ?? "");
      if (!code) return errorResponse(400, "invalid 9-digit device code");
      const now = Date.now();
      if (!checkClockSkew(req.timestamp_ms, now)) {
        return errorResponse(400, "timestamp skew too large");
      }

      const msg = `unregister:${code}:${req.endpoint_id}:${req.timestamp_ms}`;
      if (!(await verifyEd25519(req.endpoint_id ?? "", msg, req.signature_hex ?? ""))) {
        return errorResponse(401, "invalid Ed25519 signature");
      }

      const existing = await env.DB.prepare("SELECT endpoint_id FROM devices WHERE code = ?")
        .bind(code)
        .first<{ endpoint_id: string }>();

      if (existing && existing.endpoint_id !== req.endpoint_id) {
        return errorResponse(403, "endpoint_id does not own this device code");
      }

      await env.DB.prepare("DELETE FROM devices WHERE code = ?").bind(code).run();
      return jsonResponse({ ok: true });
    }

    if (request.method === "GET" && path.startsWith("/v1/resolve/")) {
      const rawCode = decodeURIComponent(path.slice("/v1/resolve/".length));
      const code = normalizeCode(rawCode);
      if (!code) return errorResponse(400, "invalid 9-digit device code");

      const now = Date.now();
      const row = await env.DB.prepare(
        "SELECT code, device_name, endpoint_id, endpoint_addr_json, expires_at_ms, updated_at_ms FROM devices WHERE code = ?",
      )
        .bind(code)
        .first<DeviceRow>();

      if (!row || row.expires_at_ms <= now) {
        return errorResponse(404, "device code not found or expired");
      }

      return jsonResponse({
        code: row.code,
        device_name: row.device_name,
        endpoint_addr: JSON.parse(row.endpoint_addr_json) as EndpointAddrPayload,
        expires_at_ms: row.expires_at_ms,
        server_time_ms: now,
      });
    }

    return errorResponse(404, "not found");
  },

  async scheduled(_controller: ScheduledController, env: Env): Promise<void> {
    const now = Date.now();
    await env.DB.prepare("DELETE FROM devices WHERE expires_at_ms <= ?").bind(now).run();
  },
};
