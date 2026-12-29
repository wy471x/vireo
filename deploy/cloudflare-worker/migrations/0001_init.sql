-- Vireo 9-digit device code signaling table for Cloudflare D1.
CREATE TABLE IF NOT EXISTS devices (
    code TEXT PRIMARY KEY NOT NULL,
    device_name TEXT NOT NULL,
    endpoint_id TEXT NOT NULL,
    endpoint_addr_json TEXT NOT NULL,
    expires_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_devices_expires_at ON devices (expires_at_ms);
