import SwiftUI
import VireoFFI

#if os(macOS)
import AppKit
#endif

/// Full-bleed dark `#090B0E` streaming canvas with auto-hiding optical HUD pill,
/// live FfiLinkStats telemetry, clipboard sync, input grab, fullscreen, and iOS modifier bar.
public struct ControllerCanvasScreen: View {
    @ObservedObject var manager: VireoSessionManager

    @State private var showTelemetryPopover = false
    @State private var showSoftKeyboard = false
    @State private var showModifierBar = true
    @State private var autoHideTask: Task<Void, Never>?

    public init(manager: VireoSessionManager) {
        self.manager = manager
    }

    public var body: some View {
        ZStack {
            VireoTheme.bgCanvas.ignoresSafeArea()

            // Full-bleed video canvas
            #if os(macOS)
            VideoCanvasView(manager: manager) {
                revealHudTemporarily()
            }
            .ignoresSafeArea()
            #elseif os(iOS)
            VideoCanvasView(manager: manager, showSoftKeyboard: $showSoftKeyboard) {
                revealHudTemporarily()
            }
            .ignoresSafeArea()
            #endif

            // Top floating HUD pill / collapsed handle
            VStack(spacing: 8) {
                if manager.hudExpanded || manager.hudPinned {
                    floatingHudPill
                        .transition(.move(edge: .top).combined(with: .opacity))
                } else {
                    collapsedHudHandle
                        .transition(.opacity)
                }

                if showTelemetryPopover {
                    telemetryPopoverCard
                        .transition(.opacity.combined(with: .scale(scale: 0.96, anchor: .top)))
                }

                Spacer()

                if let toast = manager.toastMessage {
                    toastBanner(toast)
                        .transition(.move(edge: .bottom).combined(with: .opacity))
                }

                #if os(iOS)
                if showModifierBar {
                    iosModifierBar
                        .transition(.move(edge: .bottom).combined(with: .opacity))
                }
                #endif
            }
            .padding(.top, 10)
            .padding(.bottom, 12)
            .animation(.easeOut(duration: 0.18), value: manager.hudExpanded)
            .animation(.easeOut(duration: 0.18), value: showTelemetryPopover)
            .animation(.easeOut(duration: 0.18), value: manager.toastMessage)

            // Connecting / Frame-stall overlay
            stateOverlay
        }
        .preferredColorScheme(.dark)
        .onAppear {
            scheduleAutoHide(delay: 3.0)
        }
        .onDisappear {
            autoHideTask?.cancel()
        }
    }

    // MARK: - Top Floating HUD Pill

    private var floatingHudPill: some View {
        HStack(spacing: 8) {
            // 1. Live LinkStats indicator (green=LAN/P2P, amber=Relay <=4.9Mbps, red=disconnected/stalled)
            Button {
                showTelemetryPopover.toggle()
                if showTelemetryPopover {
                    autoHideTask?.cancel()
                } else {
                    scheduleAutoHide(delay: 2.5)
                }
            } label: {
                HStack(spacing: 6) {
                    Circle()
                        .fill(statusDotColor)
                        .frame(width: 8, height: 8)

                    Text(hudTelemetrySummary)
                        .vireoTabularMono(12, weight: .semibold)
                        .foregroundStyle(VireoTheme.textPrimary)

                    if manager.linkStats?.path == .relay {
                        Text("≤4.9M")
                            .vireoTabularMono(10, weight: .bold)
                            .foregroundStyle(VireoTheme.stateRelay)
                            .padding(.horizontal, 5)
                            .padding(.vertical, 1)
                            .background(Capsule().fill(VireoTheme.stateRelay.opacity(0.16)))
                    }
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 4)
            }
            .buttonStyle(.plain)

            hudDivider

            // 2. Input mode / grab toggle
            #if os(macOS)
            Button {
                manager.isInputGrabbed.toggle()
                if manager.isInputGrabbed {
                    manager.showToast("Keyboard grabbed — double-tap Right Ctrl to release")
                } else {
                    manager.showToast("Keyboard grab released")
                }
                scheduleAutoHide(delay: 2.5)
            } label: {
                HStack(spacing: 4) {
                    Image(systemName: manager.isInputGrabbed ? "keyboard.fill" : "keyboard")
                        .font(.system(size: 11))
                    Text(manager.isInputGrabbed ? "Grab" : "Local")
                        .font(.system(size: 11, weight: .medium))
                }
            }
            .buttonStyle(VireoSubtleButtonStyle(active: manager.isInputGrabbed))
            .help("Toggle remote keyboard grab (double-tap Right Ctrl to release)")
            #elseif os(iOS)
            Button {
                manager.useTrackpadModeOnIOS.toggle()
                manager.showToast(manager.useTrackpadModeOnIOS ? "Trackpad mode" : "Direct touch mode")
                scheduleAutoHide(delay: 2.5)
            } label: {
                HStack(spacing: 4) {
                    Image(systemName: manager.useTrackpadModeOnIOS ? "cursorarrow.motionlines" : "hand.point.up.left")
                        .font(.system(size: 11))
                    Text(manager.useTrackpadModeOnIOS ? "Trackpad" : "Touch")
                        .font(.system(size: 11, weight: .medium))
                }
            }
            .buttonStyle(VireoSubtleButtonStyle(active: manager.useTrackpadModeOnIOS))
            #endif

            // 3. Clipboard push
            Button {
                manager.sendCurrentClipboardToRemote()
                scheduleAutoHide(delay: 2.5)
            } label: {
                Image(systemName: "doc.on.clipboard")
                    .font(.system(size: 11))
            }
            .buttonStyle(VireoSubtleButtonStyle())
            .help("Send local clipboard to remote host")

            // 4. Fullscreen (macOS) or Keyboard/Modifier bar (iOS)
            #if os(macOS)
            Button {
                toggleMacFullscreen()
                scheduleAutoHide(delay: 2.5)
            } label: {
                Image(systemName: manager.isFullscreen ? "arrow.down.right.and.arrow.up.left" : "arrow.up.left.and.arrow.down.right")
                    .font(.system(size: 11))
            }
            .buttonStyle(VireoSubtleButtonStyle(active: manager.isFullscreen))
            .help("Toggle fullscreen")
            #elseif os(iOS)
            Button {
                showModifierBar.toggle()
                scheduleAutoHide(delay: 2.5)
            } label: {
                Image(systemName: "command")
                    .font(.system(size: 11))
            }
            .buttonStyle(VireoSubtleButtonStyle(active: showModifierBar))

            Button {
                showSoftKeyboard.toggle()
                scheduleAutoHide(delay: 2.5)
            } label: {
                Image(systemName: showSoftKeyboard ? "keyboard.chevron.compact.down" : "keyboard")
                    .font(.system(size: 11))
            }
            .buttonStyle(VireoSubtleButtonStyle(active: showSoftKeyboard))
            #endif

            // Pin HUD toggle
            Button {
                manager.hudPinned.toggle()
                if manager.hudPinned {
                    autoHideTask?.cancel()
                } else {
                    scheduleAutoHide(delay: 2.0)
                }
            } label: {
                Image(systemName: manager.hudPinned ? "pin.fill" : "pin")
                    .font(.system(size: 11))
            }
            .buttonStyle(VireoSubtleButtonStyle(active: manager.hudPinned))
            .help(manager.hudPinned ? "Unpin HUD" : "Pin HUD visible")

            hudDivider

            // 5. Disconnect (immediate, red)
            Button {
                #if os(macOS)
                if manager.isFullscreen {
                    toggleMacFullscreen()
                }
                #endif
                manager.disconnect(reason: "user_disconnect")
            } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 11, weight: .bold))
                    .foregroundStyle(.white)
                    .frame(width: 24, height: 24)
                    .background(Circle().fill(VireoTheme.stateDanger))
            }
            .buttonStyle(.plain)
            .help("Disconnect immediately")
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 6)
        .background(
            Capsule()
                .fill(VireoTheme.bgHud)
                .background(.ultraThinMaterial, in: Capsule())
        )
        .overlay(
            Capsule().strokeBorder(VireoTheme.borderStrong, lineWidth: 1)
        )
        .shadow(color: .black.opacity(0.45), radius: 14, y: 6)
    }

    private var collapsedHudHandle: some View {
        Button {
            revealHudTemporarily()
        } label: {
            HStack(spacing: 5) {
                Circle()
                    .fill(statusDotColor)
                    .frame(width: 5, height: 5)
                Capsule()
                    .fill(Color.white.opacity(0.42))
                    .frame(width: 38, height: 4)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 6)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    private var telemetryPopoverCard: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text(manager.peerName.isEmpty ? "Remote Host" : manager.peerName)
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(VireoTheme.textPrimary)
                Spacer()
                Button("Keyframe") {
                    manager.requestKeyframe()
                    manager.showToast("Requested IDR keyframe")
                }
                .buttonStyle(VireoSubtleButtonStyle())
            }

            Divider().overlay(VireoTheme.borderSubtle)

            telemetryRow("Path", value: manager.linkStats?.path.shortLabel ?? "Probing", color: statusDotColor)
            telemetryRow("RTT", value: "\(manager.linkStats?.rttMs ?? 0) ms")
            telemetryRow("FPS", value: String(format: "%.0f fps", manager.measuredFps))
            telemetryRow(
                "Stream",
                value: manager.videoWidth > 0
                    ? "\(manager.videoWidth)×\(manager.videoHeight) · \(manager.activeCodec?.displayName ?? "—")"
                    : "Waiting for frame…"
            )
            let capKbps = manager.linkStats?.bitrateKbps ?? manager.negotiatedMaxBitrateKbps
            telemetryRow(
                "Bitrate Cap",
                value: capKbps > 0 ? String(format: "%.1f Mbps", Double(capKbps) / 1000.0) : "—"
            )
        }
        .frame(width: 260)
        .padding(14)
        .background(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .fill(VireoTheme.bgHud)
                .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(VireoTheme.borderStrong, lineWidth: 1)
        )
    }

    private func telemetryRow(_ label: String, value: String, color: Color = VireoTheme.textPrimary) -> some View {
        HStack {
            Text(label)
                .font(.system(size: 11))
                .foregroundStyle(VireoTheme.textSecondary)
            Spacer()
            Text(value)
                .vireoTabularMono(11, weight: .semibold)
                .foregroundStyle(color)
        }
    }

    // MARK: - iOS Touch Modifier Bar

    #if os(iOS)
    private var iosModifierBar: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                modifierToggleButton("Ctrl", scancode: VireoKeyCodeMap.evdevLeftCtrl)
                modifierToggleButton("Alt", scancode: VireoKeyCodeMap.evdevLeftAlt)
                modifierToggleButton("Cmd", scancode: VireoKeyCodeMap.evdevLeftMeta)
                modifierToggleButton("Shift", scancode: VireoKeyCodeMap.evdevLeftShift)

                hudDivider

                oneShotKeyButton("Esc", scancode: VireoKeyCodeMap.evdevEsc)
                oneShotKeyButton("Tab", scancode: VireoKeyCodeMap.evdevTab)
                oneShotKeyButton("Del", scancode: VireoKeyCodeMap.evdevDelete)

                hudDivider

                oneShotKeyButton("←", scancode: VireoKeyCodeMap.evdevLeft)
                oneShotKeyButton("↓", scancode: VireoKeyCodeMap.evdevDown)
                oneShotKeyButton("↑", scancode: VireoKeyCodeMap.evdevUp)
                oneShotKeyButton("→", scancode: VireoKeyCodeMap.evdevRight)

                hudDivider

                Button {
                    manager.sendInput(.mouseButton(button: 3, pressed: true))
                    manager.sendInput(.mouseButton(button: 3, pressed: false))
                } label: {
                    Text("R-Click")
                        .vireoTabularMono(11, weight: .medium)
                }
                .buttonStyle(VireoSubtleButtonStyle())
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
        }
        .background(
            Capsule()
                .fill(VireoTheme.bgHud)
                .background(.ultraThinMaterial, in: Capsule())
        )
        .overlay(
            Capsule().strokeBorder(VireoTheme.borderStrong, lineWidth: 1)
        )
        .padding(.horizontal, 12)
    }

    private func modifierToggleButton(_ title: String, scancode: UInt32) -> some View {
        let active = manager.activeModifiers.contains(scancode)
        return Button {
            manager.toggleStickyModifier(scancode)
        } label: {
            Text(title)
                .vireoTabularMono(11, weight: .semibold)
        }
        .buttonStyle(VireoSubtleButtonStyle(active: active))
    }

    private func oneShotKeyButton(_ title: String, scancode: UInt32) -> some View {
        Button {
            manager.tapKey(evdevScancode: scancode, releaseModifiersAfter: true)
        } label: {
            Text(title)
                .vireoTabularMono(11, weight: .medium)
        }
        .buttonStyle(VireoSubtleButtonStyle())
    }
    #endif

    // MARK: - Overlays & Toast

    @ViewBuilder
    private var stateOverlay: some View {
        switch manager.phase {
        case .connecting(let step):
            overlayCard(
                title: "Connecting…",
                subtitle: step,
                showSpinner: true,
                primaryTitle: nil,
                primaryAction: nil
            )
        case .stalled(let seconds):
            overlayCard(
                title: "Video stream paused",
                subtitle: String(format: "No new frames for %.1fs — requesting keyframe…", seconds),
                showSpinner: true,
                primaryTitle: "Request Keyframe",
                primaryAction: { manager.requestKeyframe() }
            )
        default:
            EmptyView()
        }
    }

    private func overlayCard(
        title: String,
        subtitle: String,
        showSpinner: Bool,
        primaryTitle: String?,
        primaryAction: (() -> Void)?
    ) -> some View {
        ZStack {
            Color.black.opacity(0.45).ignoresSafeArea()
            VStack(spacing: 12) {
                if showSpinner {
                    ProgressView()
                        .tint(VireoTheme.accent)
                }
                Text(title)
                    .font(.system(size: 15, weight: .semibold))
                    .foregroundStyle(VireoTheme.textPrimary)
                Text(subtitle)
                    .font(.system(size: 12))
                    .foregroundStyle(VireoTheme.textSecondary)
                    .multilineTextAlignment(.center)
                HStack(spacing: 10) {
                    if let primaryTitle, let primaryAction {
                        Button(primaryTitle, action: primaryAction)
                            .buttonStyle(VireoPrimaryButtonStyle())
                    }
                    Button("Disconnect") {
                        manager.disconnect(reason: "user_disconnect")
                    }
                    .buttonStyle(VireoDangerButtonStyle())
                }
                .padding(.top, 4)
            }
            .padding(22)
            .frame(maxWidth: 320)
            .background(
                RoundedRectangle(cornerRadius: 14, style: .continuous)
                    .fill(VireoTheme.bgHud)
                    .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
            )
            .overlay(
                RoundedRectangle(cornerRadius: 14, style: .continuous)
                    .strokeBorder(VireoTheme.borderStrong, lineWidth: 1)
            )
        }
    }

    private func toastBanner(_ message: String) -> some View {
        Text(message)
            .font(.system(size: 12, weight: .medium))
            .foregroundStyle(VireoTheme.textPrimary)
            .padding(.horizontal, 14)
            .padding(.vertical, 8)
            .background(
                Capsule()
                    .fill(VireoTheme.bgHud)
                    .background(.ultraThinMaterial, in: Capsule())
            )
            .overlay(
                Capsule().strokeBorder(VireoTheme.accent.opacity(0.45), lineWidth: 1)
            )
    }

    private var hudDivider: some View {
        Rectangle()
            .fill(VireoTheme.borderSubtle)
            .frame(width: 1, height: 16)
    }

    private var statusDotColor: Color {
        switch manager.phase {
        case .disconnected, .error, .idle:
            return VireoTheme.stateDanger
        case .stalled:
            return VireoTheme.stateRelay
        case .connecting, .connected:
            return manager.linkStats?.path.indicatorColor ?? VireoTheme.accent
        }
    }

    private var hudTelemetrySummary: String {
        guard let stats = manager.linkStats else {
            return "Connecting…"
        }
        let fpsInt = Int(manager.measuredFps.rounded())
        return "\(stats.path.shortLabel) · \(stats.rttMs)ms · \(fpsInt)fps"
    }

    private func revealHudTemporarily() {
        manager.hudExpanded = true
        scheduleAutoHide(delay: 3.0)
    }

    private func scheduleAutoHide(delay: Double) {
        autoHideTask?.cancel()
        guard !manager.hudPinned && !showTelemetryPopover else { return }
        autoHideTask = Task {
            try? await Task.sleep(nanoseconds: UInt64(delay * 1_000_000_000))
            guard !Task.isCancelled else { return }
            await MainActor.run {
                if !manager.hudPinned && !showTelemetryPopover {
                    manager.hudExpanded = false
                }
            }
        }
    }

    #if os(macOS)
    private func toggleMacFullscreen() {
        if let win = NSApp.keyWindow ?? NSApp.windows.first(where: { $0.isVisible }) {
            win.toggleFullScreen(nil)
            manager.isFullscreen = win.styleMask.contains(.fullScreen)
        }
    }
    #endif
}
