# Vireo Apple (macOS + iOS)

Native SwiftUI shell + hardware media pipeline (`ScreenCaptureKit` / `VideoToolbox` / `Metal` / `CGEvent`) backed by the shared Rust core via **UniFFI** (`crates/vireo-ffi`).

## Building `VireoFFI.xcframework` on macOS (`WYMacmini`)

```bash
./apps/apple/scripts/build-xcframework.sh
```

This builds `libvireo_ffi.a` for:
- `aarch64-apple-darwin` (macOS Apple Silicon)
- `aarch64-apple-ios` (iOS device)
- `aarch64-apple-ios-sim` (iOS Simulator)

and generates `Sources/VireoFFI/vireo_ffi.swift` + `Frameworks/VireoFFI.xcframework`, wired into `Package.swift`.

## Swift Integration Map

- **Controller (macOS + iOS)**:
  - Call `VireoClientSession(config:codeOrUri:pin:delegate:)`
  - Implement `VireoSessionDelegate`:
    - `onVideoFrame(frame:)` → feed Annex-B / AVCC `frame.data` into `VTDecompressionSession` → render `CVPixelBuffer` on `MTKView` / `AVSampleBufferDisplayLayer`
    - `onLinkStats(stats:)` → update SwiftUI HUD pill (`LanDirect` / `P2pDirect` / `Relay` + RTT)
    - `onControlEvent(event:)` → handle clipboard sync / `Bye`
    - `onDisconnected(reason:)` → return to Home / show reconnect toast
  - Send touch/pointer/keyboard via `session.sendInput(event:)`, `session.sendClipboard(text:)`, `session.requestKeyframe()`
- **Host (macOS only)**:
  - Call `VireoHostServer(config:preferredCode:)` → display `deviceCodeGrouped()` in Menu Bar popover
  - Call `server.acceptSession(expectedPin:delegate:)` on a background Task
  - Capture screen with `ScreenCaptureKit` → encode with `VTCompressionSession` (H.264/HEVC low-latency) → call `hostSession.sendVideoFrame(frame:)`
  - Handle incoming `FfiControlEvent.input` in `delegate.onControlEvent` → inject via `CGEvent` (Accessibility permission)
