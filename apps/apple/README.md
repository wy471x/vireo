# Vireo Apple (macOS 14+ Host & Controller + iOS 17+ Controller)

Native SwiftUI application + hardware media pipeline (`ScreenCaptureKit`, `VideoToolbox`, `AVSampleBufferDisplayLayer`, `CGEvent`) backed by the shared Rust `iroh` transport & protocol core via **UniFFI** (`crates/vireo-ffi`).

## Architecture

- **`Sources/VireoFFI/`**: UniFFI-generated Swift bindings (`vireo_ffi.swift`) linked against `Frameworks/VireoFFI.xcframework`.
- **`Sources/VireoKit/`**: Shared cross-platform library for macOS 14+ & iOS 17+:
  - `Design/VireoTheme.swift` — Dark optical-instrument tokens (`#090B0E` canvas, `#14171D` surface, `#38BDF8` accent, tabular-nums monospace HUD, link-path indicator dots: green = LAN/P2P, amber = Relay `≤4.9 Mbps`, red = disconnected / active host).
  - `Session/VireoSessionManager.swift` — Wraps `VireoClientSession` & `VireoSessionDelegate` (9-digit code & `vireo://` deep-link connect, PIN auth, recent devices, Coordinator & Relay settings, live `FfiLinkStats` HUD, clipboard sync, stall recovery).
  - `Video/VideoToolboxDecoder.swift` — Low-latency `VTDecompressionSession` H.264 / HEVC decoder (Annex-B & AVCC/HVCC) feeding `AVSampleBufferDisplayLayer`.
  - `Video/VideoCanvasView.swift` — Aspect-fit macOS `NSView` (pointer/scroll/keyboard/Right-Ctrl grab release) & iOS `UIView` (trackpad/direct-touch, two-finger scroll/right-click, hardware & software keyboard).
  - `Views/` — Zero-login `HomeView`, `SettingsView`, `ControllerCanvasScreen` (top floating HUD pill + iOS modifier bar), and `VireoRootView`.
  - `Host/` (`#if os(macOS)`) — `MacHostManager`, `MacScreenCapture` (`ScreenCaptureKit`), `VideoToolboxEncoder` (`VTCompressionSession` with dynamic Relay `≤4.9 Mbps` cap), `MacInputInjector` (`CGEvent` with Accessibility check & View-Only fallback), `MacPermissions`, and `HostMenuBarPopover` (`MenuBarExtra`).
- **`Sources/VireoApp/`**: Shared `@main` SwiftUI app entrypoint (Controller `WindowGroup` on macOS & iOS + `MenuBarExtra` Host popover on macOS).
- **`project.yml`**: XcodeGen project spec for building both `VireoMac` (macOS `.app`) and `VireoIOS` (unsigned iOS `.ipa` / Simulator).

## 1. Build `VireoFFI.xcframework` + Swift Bindings

```bash
./apps/apple/scripts/build-xcframework.sh
```

- With **full Xcode.app** active, this compiles `libvireo_ffi.a` for `aarch64-apple-darwin`, `aarch64-apple-ios`, and `aarch64-apple-ios-sim` and packages all three slices via `xcodebuild -create-xcframework`.
- With **Apple Command Line Tools only** (no Xcode.app), it builds `aarch64-apple-darwin` and assembles an SPM-compatible `VireoFFI.xcframework` bundle directly so macOS builds and tests work without Xcode.

## 2. Build & Test macOS App

```bash
# Run Swift unit & hardware VideoToolbox H.264/HEVC round-trip tests
cd apps/apple && swift test

# Build & package standalone macOS Vireo.app bundle (dist/Vireo.app)
./apps/apple/scripts/build-macos-app.sh
```

## 3. Build Unsigned iOS `.ipa` (requires Xcode.app + XcodeGen)

```bash
./apps/apple/scripts/build-ios-ipa.sh
# Output: apps/apple/dist/Vireo-iOS-unsigned.ipa
```
