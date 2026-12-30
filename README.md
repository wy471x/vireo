<p align="center">
  <img src="docs/assets/vireo-logo.jpeg" alt="Vireo Logo" width="180" />
</p>

<h1 align="center">Vireo</h1>

<p align="center">
  Low-latency, open-source native remote desktop for <strong>Linux, macOS, iOS, and Web</strong> (no Windows).
</p>

## Architecture

- **Shared Rust Core (`crates/`)**
  - `vireo-proto`: Binary wire framing (9-digit device code, video datagram headers, input events, link path & telemetry).
  - `vireo-core`: Session config, relay bitrate cap, 9-digit pairing client, `iroh` QUIC transport, datagram packetizer & reassembler.
  - `vireo-coord`: Lightweight 9-digit device-code rendezvous coordinator (REST API identical to the Cloudflare Worker).
  - `vireo-host-linux`: Linux host diagnostics (`doctor`), Hyprland/Wayland PipeWire + GStreamer NVENC/NVDEC pipeline, and `uinput` input backend with graceful view-only fallback.
  - `vireo-ffi`: UniFFI Rust bridge powering the Apple (macOS & iOS) native client and host.
  - `vireo-web-bridge`: Rust WebSocket + WebCodecs gateway (`vireo-web-gateway`) bridging browser clients to native Vireo `iroh` hosts with zero host-side changes.
- **Native & Web Clients (`apps/`)**
  - `apps/linux`: Native Rust Linux CLI/client (`vireo`).
  - `apps/apple`: Shared SwiftUI + VideoToolbox + Metal app for macOS & iOS unsigned IPA (M2).
  - `apps/web`: Zero-install Vite + React + TypeScript + Tailwind WebCodecs browser client with pluggable `TransportAdapter` (M3).
- **Self-Hosting (`deploy/`)**:
  - `deploy/docker-compose.yml` + `deploy/Dockerfile.web` + `deploy/iroh-relay.toml`: Self-hosted `vireo-coord` + `iroh-relay` + `vireo-web` stack.
  - `deploy/cloudflare-worker/`: Cloudflare Workers + D1 free-tier 9-digit coordinator.
  - `deploy/udev/`: Minimal `/dev/uinput` permission rules (no root required).

## Quick Start (M1 Linux)

```bash
cargo test --workspace
cargo run --release -p vireo-linux -- doctor
cargo run --release -p vireo-linux -- bench --fps 60 --frames 120
cargo run --release -p vireo-linux -- bench --fps 120 --frames 180
```

## Quick Start (M3 Zero-Install Web Client)

Connect from any modern Chromium, Safari, or Firefox browser to native Linux or macOS Vireo hosts with zero host-side changes:

```bash
# Build the WebCodecs browser UI
cd apps/web && bun install && bun run build && cd ../..

# Launch the WebSocket + WebCodecs gateway (serves apps/web/dist, /ws/session, /healthz)
cargo run --release -p vireo-web-bridge --bin vireo-web-gateway -- \
  --listen 127.0.0.1:8080 \
  --web-dir apps/web/dist \
  --coord http://127.0.0.1:8787
```

Then open `http://localhost:8080`, enter a 9-digit device code (or paste a `vireo://connect/...` link), and control your host at full-bleed with hardware-accelerated WebCodecs decoding, floating optical HUD, Pointer Lock / Input Grab (double-tap `Right Ctrl` to release), and clipboard sync.

For Docker self-hosting (`deploy/docker-compose.yml` + `deploy/Dockerfile.web`), see [`deploy/README.md`](./deploy/README.md).
