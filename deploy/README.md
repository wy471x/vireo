# Vireo Self-Hosting Deployment

Vireo works out of the box with **zero server setup** using `iroh`'s global public relays (`n0`) and public signaling. When you want lower domestic latency, private control, or dedicated relay bandwidth, pick one of the two lightweight self-hosting packages below.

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
| [`docker/`](./docker/) | Full private signaling + dedicated relay | 1 vCPU / 1 GB RAM VPS + domain | `vireo-coord` + `iroh-relay` + Caddy HTTPS |

> **Tip:** You can also combine both — run 9-digit signaling on **Cloudflare Workers + D1** for free, and only spin up `iroh-relay` on a VPS if you need a low-latency regional relay.

## Pointing Vireo Clients at Your Self-Hosted Nodes

Set environment variables or pass CLI flags (or share a `vireo://` link):

```bash
export VIREO_COORD_URL="https://coord.example.com"
export VIREO_RELAY_URL="https://relay.example.com"
```

Or generate a one-click pairing URI:

```text
vireo://connect/482-910-374?coord=https%3A%2F%2Fcoord.example.com&relay=https%3A%2F%2Frelay.example.com
```
