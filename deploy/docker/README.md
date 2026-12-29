# Vireo 1C1G VPS Docker Compose Deployment

Runs **both** the 9-digit device-code signaling server (`vireo-coord`) and a dedicated encrypted `iroh-relay` behind automatic HTTPS (`Caddy`) within ~600 MB RAM.

## Prerequisites

- A 1 vCPU / 1 GB RAM Linux VPS with Docker & Docker Compose v2
- Two DNS `A` (and optionally `AAAA`) records pointing to your VPS IP:
  - `coord.example.com`
  - `relay.example.com`
- Firewall ports open:
  - `80/tcp` & `443/tcp` (Caddy ACME TLS + HTTPS signaling + WSS/HTTP relay)
  - `7842/udp` (`iroh-relay` QUIC Address Discovery for P2P hole punching)

## Quick Start

```bash
cd deploy/docker
cp .env.example .env
# Edit .env with your COORD_DOMAIN and RELAY_DOMAIN
$EDITOR .env

docker compose up -d --build
```

## Verify

```bash
# Check signaling coordinator health
curl -fsS https://coord.example.com/healthz

# Check container logs
docker compose logs -f vireo-coord iroh-relay
```

## Notes

- End-to-end encryption is enforced at the `iroh` QUIC/TLS layer using peer Ed25519 keys; `iroh-relay` only forwards ciphertext and cannot decrypt video or input frames.
- Once `iroh` completes UDP hole-punching, Vireo automatically hot-switches the active session from `Relay` to `P2pDirect` and lifts the relay bitrate cap.
