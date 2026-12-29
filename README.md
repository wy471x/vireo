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
  - `vireo-core`: Session config, relay bitrate cap, 9-digit pairing client, UDP/QUIC datagram packetizer & reassembler.
  - `vireo-coord`: Lightweight 9-digit device-code rendezvous coordinator (REST API identical to the Cloudflare Worker).
  - `vireo-host-linux`: Linux host diagnostics (`doctor`), Hyprland/Wayland PipeWire + GStreamer NVENC/NVDEC pipeline, and `uinput` input backend with graceful view-only fallback.
- **Native & Web Clients (`apps/`)**
  - `apps/linux`: Native Rust Linux CLI/client (`vireo`).
  - `apps/apple`: Shared SwiftUI + VideoToolbox + Metal app for macOS & iOS unsigned IPA (M2).
  - `apps/web`: Zero-install WebRTC + WebCodecs browser client (M3).
- **Self-Hosting (`deploy/`)**:
  - `deploy/docker-compose.yml` + `deploy/iroh-relay.toml`: 1 vCPU / 1 GB self-hosted `vireo-coord` + `iroh-relay`.
  - `deploy/cloudflare-worker/`: Cloudflare Workers + D1 free-tier 9-digit coordinator.
  - `deploy/udev/`: Minimal `/dev/uinput` permission rules (no root required).

## Quick Start (M1 Linux)

```bash
cargo test --workspace
cargo run --release -p vireo-linux -- doctor
cargo run --release -p vireo-linux -- bench --fps 60 --frames 120
cargo run --release -p vireo-linux -- bench --fps 120 --frames 180
```
