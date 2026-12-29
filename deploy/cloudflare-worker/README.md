# Vireo Serverless Signaling — Cloudflare Workers + D1

Deploy Vireo's 9-digit device-code coordinator on **Cloudflare Workers + D1** within Cloudflare's free tier (100,000 requests/day).

Media traffic never touches this Worker — it only exchanges signed `iroh` `EndpointAddr` payloads (a few KB per connection).

## 1-Minute Deploy

```bash
cd deploy/cloudflare-worker
npm install

# 1. Create the D1 database
npx wrangler d1 create vireo-coord
# Copy the printed `database_id` into wrangler.toml

# 2. Apply schema migration
npm run db:migrate:remote

# 3. Deploy the Worker
npm run deploy
```

## Verify

```bash
curl -fsS https://vireo-coord.<your-subdomain>.workers.dev/healthz
```

Expected response:

```json
{
  "status": "ok",
  "service": "vireo-coord-worker",
  "active_codes": 0,
  "server_time_ms": 1766979000000
}
```

## Security Properties

- Every `register`, `heartbeat`, and `unregister` request is signed by the Host's `iroh` Ed25519 private key and verified natively via WebCrypto `Ed25519`.
- Active 9-digit codes are locked to the owning `endpoint_id` (`409 Conflict` on hijack attempts).
- A 5-minute Cron Trigger automatically purges expired codes from D1.
