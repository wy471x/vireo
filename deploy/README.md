# Vireo Self-Hosting Deployment

Vireo works out of the box with **zero server setup** using `iroh`'s global public relays (`n0`) and public signaling. When you want lower domestic latency, private control, dedicated relay bandwidth, or a **zero-install browser client (`vireo-web-gateway`)**, pick one of the lightweight self-hosting packages below.

## 5-Tier Automatic Fallback Architecture

1. **LAN Direct** — Direct local IPv4/IPv6 UDP/QUIC (`< 5 ms`, up to `80 Mbps`)
2. **Native IPv6 Direct** — End-to-end global IPv6 QUIC without NAT traversal
3. **IPv4 P2P Hole-Punching** — `iroh` STUN/QUIC address discovery + UDP hole punching (`< 30 ms`, up to `80 Mbps`)
4. **Self-Hosted `iroh-relay`** — Dedicated HTTPS/WSS 443 encrypted relay (hot-switches back to P2P as soon as hole-punching succeeds; relay bitrate capped at `4.9 Mbps` by default)
5. **Global Public `iroh` Relay (`n0`)** — Zero-cost fallback (optional; can be disabled in strict self-hosted mode)

## Choosing a Deployment Package

| Package | Best For | Infra Needed | What It Hosts |
|---|---|---|---|
| [`cloudflare-worker/`](./cloudflare-worker/) | Zero-cost 9-digit code signaling (free tier) | Cloudflare account (Workers + D1) | `vireo-coord` HTTP signaling API |
| [`docker-compose.yml`](./docker-compose.yml) | All-in-one self-hosted stack + M3 Web Client | Docker + Docker Compose | `vireo-coord` + `iroh-relay` + `vireo-web` (`apps/web` + `vireo-web-gateway`) |
| [`docker/`](./docker/) | Production 1 vCPU / 1 GB VPS with Caddy HTTPS | 1 vCPU / 1 GB RAM VPS + domain | `vireo-coord` + `iroh-relay` + Caddy HTTPS |

> **Tip:** You can also combine both — run 9-digit signaling on **Cloudflare Workers + D1** for free, and only spin up `iroh-relay` or `vireo-web` on a VPS when needed.

## M3 Zero-Install Web Client (`vireo-web-gateway`)

`vireo-web-gateway` bridges browser WebSocket sessions (`/ws/session`) directly to native Linux and macOS Vireo `iroh` hosts with **zero host-side changes**, forwarding reassembled H.264/HEVC Annex-B frames to browser WebCodecs `VideoDecoder` and translating browser mouse/keyboard/clipboard events onto the Vireo control stream.

### Docker Compose (All-in-One)

```bash
cd deploy
docker compose up -d --build
```

- Web UI & WebSocket Gateway: `http://localhost:8080` (health check: `GET /healthz`, WebSocket: `ws://localhost:8080/ws/session`)
- Coordinator API: `http://localhost:8787/healthz`

> **HTTPS Note for WebCodecs:** Browsers expose `VideoDecoder` (WebCodecs) only in **secure contexts** (`https://` or `http://localhost` / `http://127.0.0.1`). When exposing `vireo-web` on a public domain or LAN IP, put it behind HTTPS/WSS (e.g. Caddy, Nginx, or Cloudflare Tunnel) so `wss://<your-domain>/ws/session` works with hardware decoding.

### Running `vireo-web-gateway` Locally (Without Docker)

```bash
# 1. Build the static web frontend
cd apps/web && bun install && bun run build && cd ../..

# 2. Run the coordinator (or point --coord at your self-hosted/Cloudflare coordinator)
cargo run --release -p vireo-coord

# 3. Run the web gateway (serves apps/web/dist + /ws/session + /healthz)
cargo run --release -p vireo-web-bridge --bin vireo-web-gateway -- \
  --listen 127.0.0.1:8080 \
  --web-dir apps/web/dist \
  --coord http://127.0.0.1:8787
```

Environment variables supported by `vireo-web-gateway`:
- `VIREO_WEB_LISTEN` (default `0.0.0.0:8080`)
- `VIREO_WEB_DIR` (default `apps/web/dist` if present)
- `VIREO_COORD_URL` (default `http://127.0.0.1:8787`)
- `VIREO_RELAY_URL` (optional custom `iroh-relay` URL, or `disabled` for LAN-only)
- `VIREO_ALLOW_PUBLIC_RELAY` (default `true`)

## Pointing Vireo Clients at Your Self-Hosted Nodes

Set environment variables or pass CLI flags (or share a `vireo://` link):

```bash
export VIREO_COORD_URL="https://coord.example.com"
export VIREO_RELAY_URL="https://relay.example.com"
```

Or generate a one-click pairing URI (which can also be pasted directly into the M3 Web Client):

```text
vireo://connect/482-910-374?coord=https%3A%2F%2Fcoord.example.com&relay=https%3A%2F%2Frelay.example.com
```
