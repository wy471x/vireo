#if os(macOS)
import AppKit
import SwiftUI
import VireoFFI

/// Compact 320pt macOS Menu Bar popover for Vireo Host (aligned with M1/M2 optical-instrument spec).
public struct HostMenuBarPopover: View {
    @ObservedObject var hostManager: MacHostManager
    var onOpenControllerWindow: () -> Void

    @State private var copiedFeedback = false
    @State private var showPinPlain = false

    public init(
        hostManager: MacHostManager,
        onOpenControllerWindow: @escaping () -> Void
    ) {
        self.hostManager = hostManager
        self.onOpenControllerWindow = onOpenControllerWindow
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            headerSection
            Divider().overlay(VireoTheme.borderSubtle)
            codeAndPinSection
            Divider().overlay(VireoTheme.borderSubtle)
            readinessSection
            Divider().overlay(VireoTheme.borderSubtle)
            activeClientSection
            Divider().overlay(VireoTheme.borderSubtle)
            footerSection
        }
        .padding(16)
        .frame(width: 320)
        .background(VireoTheme.bgSurface)
        .preferredColorScheme(.dark)
        .onAppear {
            hostManager.refreshPermissions()
        }
    }

    // MARK: - Header

    private var headerSection: some View {
        HStack(spacing: 8) {
            Image(systemName: "dot.radiowaves.left.and.right")
                .font(.system(size: 14, weight: .semibold))
                .foregroundStyle(VireoTheme.accent)
            Text("Vireo Host")
                .font(.system(size: 14, weight: .bold))
                .foregroundStyle(VireoTheme.textPrimary)

            Spacer()

            HStack(spacing: 5) {
                Circle()
                    .fill(statusDotColor)
                    .frame(width: 7, height: 7)
                Text(statusText)
                    .vireoTabularMono(11, weight: .semibold)
                    .foregroundStyle(statusDotColor)
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 3)
            .background(Capsule().fill(statusDotColor.opacity(0.14)))
        }
    }

    // MARK: - 9-Digit Code + PIN

    private var codeAndPinSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("DEVICE CODE")
                .font(.system(size: 10, weight: .semibold))
                .tracking(1.0)
                .foregroundStyle(VireoTheme.textSecondary)

            HStack(spacing: 8) {
                Text(hostManager.deviceCodeGrouped)
                    .font(VireoTheme.heroCodeFont(size: 22))
                    .monospacedDigit()
                    .foregroundStyle(hostManager.isRunning ? VireoTheme.textPrimary : VireoTheme.textTertiary)

                Spacer()

                Button {
                    hostManager.copyDeviceCode()
                    copiedFeedback = true
                    Task {
                        try? await Task.sleep(nanoseconds: 1_500_000_000)
                        copiedFeedback = false
                    }
                } label: {
                    Text(copiedFeedback ? "Copied" : "Copy")
                        .font(.system(size: 11, weight: .semibold))
                }
                .buttonStyle(VireoSubtleButtonStyle(active: copiedFeedback))
                .disabled(!hostManager.isRunning)

                Button {
                    hostManager.copyVireoShareLink()
                    copiedFeedback = true
                    Task {
                        try? await Task.sleep(nanoseconds: 1_500_000_000)
                        copiedFeedback = false
                    }
                } label: {
                    Image(systemName: "link")
                        .font(.system(size: 11))
                }
                .buttonStyle(VireoSubtleButtonStyle())
                .disabled(!hostManager.isRunning)
                .help("Copy vireo:// deep link")
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 10)
            .background(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .fill(VireoTheme.bgCanvas)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .strokeBorder(VireoTheme.borderSubtle, lineWidth: 1)
            )

            // Access PIN Row
            HStack(spacing: 8) {
                Toggle("", isOn: $hostManager.requirePin)
                    .labelsHidden()
                    .toggleStyle(.switch)
                    .controlSize(.mini)
                    .tint(VireoTheme.accent)

                Text("PIN")
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(VireoTheme.textSecondary)

                if hostManager.requirePin {
                    Group {
                        if showPinPlain {
                            TextField("PIN", text: Binding(
                                get: { hostManager.accessPin },
                                set: { hostManager.updatePin($0) }
                            ))
                        } else {
                            Text(String(repeating: "•", count: max(hostManager.accessPin.count, 4)))
                        }
                    }
                    .textFieldStyle(.plain)
                    .vireoTabularMono(13, weight: .semibold)
                    .foregroundStyle(VireoTheme.textPrimary)

                    Spacer()

                    Button {
                        showPinPlain.toggle()
                    } label: {
                        Image(systemName: showPinPlain ? "eye.slash" : "eye")
                            .font(.system(size: 11))
                    }
                    .buttonStyle(VireoSubtleButtonStyle())

                    Button {
                        hostManager.regeneratePin()
                    } label: {
                        Image(systemName: "arrow.clockwise")
                            .font(.system(size: 11))
                    }
                    .buttonStyle(VireoSubtleButtonStyle())
                    .help("Generate a new 6-digit PIN")
                } else {
                    Text("No PIN required")
                        .font(.system(size: 11))
                        .foregroundStyle(VireoTheme.textTertiary)
                    Spacer()
                }
            }

            if let err = hostManager.hostError {
                Text(err)
                    .font(.system(size: 11))
                    .foregroundStyle(VireoTheme.stateDanger)
                    .lineLimit(3)
            }
        }
    }

    // MARK: - macOS Permissions Readiness

    private var readinessSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("READINESS")
                .font(.system(size: 10, weight: .semibold))
                .tracking(1.0)
                .foregroundStyle(VireoTheme.textSecondary)

            HStack(spacing: 8) {
                Circle()
                    .fill(hostManager.permissions.screenRecordingGranted ? VireoTheme.stateDirect : VireoTheme.stateDanger)
                    .frame(width: 7, height: 7)
                Text(hostManager.permissions.screenRecordingGranted ? "ScreenCaptureKit ready" : "Screen Recording required")
                    .font(.system(size: 12))
                    .foregroundStyle(VireoTheme.textPrimary)
                Spacer()
                if !hostManager.permissions.screenRecordingGranted {
                    Button("Grant") {
                        MacHostPermissions.requestScreenRecordingAccess()
                        MacHostPermissions.openScreenRecordingSettings()
                    }
                    .buttonStyle(VireoSubtleButtonStyle())
                }
            }

            HStack(spacing: 8) {
                Circle()
                    .fill(hostManager.permissions.accessibilityGranted ? VireoTheme.stateDirect : VireoTheme.stateRelay)
                    .frame(width: 7, height: 7)
                Text(hostManager.permissions.accessibilityGranted ? "CGEvent input ready" : "Accessibility off (View-Only)")
                    .font(.system(size: 12))
                    .foregroundStyle(VireoTheme.textPrimary)
                Spacer()
                if !hostManager.permissions.accessibilityGranted {
                    Button("Grant") {
                        MacHostPermissions.requestAccessibilityAccess()
                        MacHostPermissions.openAccessibilitySettings()
                    }
                    .buttonStyle(VireoSubtleButtonStyle())
                }
            }
        }
    }

    // MARK: - Active Session

    @ViewBuilder
    private var activeClientSection: some View {
        if let peer = hostManager.activeClientName {
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 6) {
                    Circle()
                        .fill(VireoTheme.stateDanger)
                        .frame(width: 8, height: 8)
                    Text("Controlled by \(peer)")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(VireoTheme.textPrimary)
                        .lineLimit(1)
                    Spacer()
                    if hostManager.isViewOnlySession {
                        Text("VIEW-ONLY")
                            .vireoTabularMono(9, weight: .bold)
                            .foregroundStyle(VireoTheme.stateRelay)
                            .padding(.horizontal, 5)
                            .padding(.vertical, 2)
                            .background(Capsule().fill(VireoTheme.stateRelay.opacity(0.16)))
                    }
                }

                if let stats = hostManager.activeLinkStats {
                    HStack(spacing: 6) {
                        Circle()
                            .fill(stats.path.indicatorColor)
                            .frame(width: 6, height: 6)
                        Text("\(stats.path.shortLabel) · \(stats.rttMs)ms · \(String(format: "%.1f", Double(hostManager.activeEffectiveBitrateKbps) / 1000.0)) Mbps")
                            .vireoTabularMono(11)
                            .foregroundStyle(VireoTheme.textSecondary)
                    }
                }

                Button {
                    hostManager.disconnectClient(reason: "host_disconnected")
                } label: {
                    Text("Disconnect Client")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(VireoDangerButtonStyle())
            }
            .padding(10)
            .background(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .fill(VireoTheme.stateDanger.opacity(0.10))
            )
            .overlay(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .strokeBorder(VireoTheme.stateDanger.opacity(0.35), lineWidth: 1)
            )
        } else {
            HStack {
                Text(hostManager.isRunning ? "Waiting for connection…" : "Host service is paused")
                    .font(.system(size: 12))
                    .foregroundStyle(VireoTheme.textTertiary)
                Spacer()
                if hostManager.isStarting {
                    ProgressView().controlSize(.small)
                }
            }
        }
    }

    // MARK: - Footer

    private var footerSection: some View {
        HStack(spacing: 8) {
            Button("Open Controller") {
                onOpenControllerWindow()
            }
            .buttonStyle(VireoSubtleButtonStyle())

            Spacer()

            Button(hostManager.isRunning ? "Stop Host" : "Start Host") {
                if hostManager.isRunning {
                    hostManager.stopHost()
                } else {
                    hostManager.startHost()
                }
            }
            .buttonStyle(VireoSubtleButtonStyle(active: hostManager.isRunning))

            Button("Quit") {
                hostManager.stopHost()
                NSApplication.shared.terminate(nil)
            }
            .buttonStyle(VireoSubtleButtonStyle())
        }
    }

    private var statusDotColor: Color {
        if hostManager.activeClientName != nil { return VireoTheme.stateDanger }
        if !hostManager.isRunning { return VireoTheme.textTertiary }
        if !hostManager.permissions.screenRecordingGranted { return VireoTheme.stateRelay }
        return VireoTheme.stateDirect
    }

    private var statusText: String {
        if hostManager.activeClientName != nil { return "Active" }
        if hostManager.isStarting { return "Starting" }
        if !hostManager.isRunning { return "Paused" }
        if !hostManager.permissions.screenRecordingGranted { return "Setup" }
        return "Ready"
    }
}
#endif
