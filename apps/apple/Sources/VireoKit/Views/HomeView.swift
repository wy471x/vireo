import SwiftUI
import VireoFFI

#if os(macOS)
import AppKit
#elseif canImport(UIKit)
import UIKit
#endif

/// Zero-login dark optical-instrument Controller Home (shared across macOS 14+ & iOS 17+).
public struct HomeView: View {
    @ObservedObject var manager: VireoSessionManager
    var hostStatusSummary: HostStatusBadgeModel?
    @State private var showSettings = false
    @State private var showPin = false
    @FocusState private var focusedField: Field?

    private enum Field {
        case code
        case pin
    }

    public struct HostStatusBadgeModel {
        public let isRunning: Bool
        public let isActiveClient: Bool
        public let codeGrouped: String

        public init(isRunning: Bool, isActiveClient: Bool, codeGrouped: String) {
            self.isRunning = isRunning
            self.isActiveClient = isActiveClient
            self.codeGrouped = codeGrouped
        }
    }

    public init(manager: VireoSessionManager, hostStatusSummary: HostStatusBadgeModel? = nil) {
        self.manager = manager
        self.hostStatusSummary = hostStatusSummary
    }

    public var body: some View {
        ZStack {
            VireoTheme.bgSurface.ignoresSafeArea()

            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    topBar
                    connectHeroCard
                    if case .error(let message) = manager.phase {
                        errorBanner(message: message)
                    } else if case .disconnected(let reason) = manager.phase, let reason, !reason.isEmpty {
                        disconnectedBanner(reason: reason)
                    }
                    recentDevicesSection
                }
                .padding(.horizontal, 24)
                .padding(.vertical, 20)
                .frame(maxWidth: 820)
                .frame(maxWidth: .infinity)
            }
        }
        .preferredColorScheme(.dark)
        .sheet(isPresented: $showSettings) {
            SettingsView(manager: manager)
        }
    }

    // MARK: - Top Bar

    private var topBar: some View {
        HStack(spacing: 12) {
            HStack(spacing: 8) {
                Image(systemName: "dot.radiowaves.left.and.right")
                    .font(.system(size: 16, weight: .semibold))
                    .foregroundStyle(VireoTheme.accent)
                Text("Vireo")
                    .font(.system(size: 18, weight: .bold))
                    .foregroundStyle(VireoTheme.textPrimary)
            }

            Spacer()

            if let host = hostStatusSummary {
                HStack(spacing: 6) {
                    Circle()
                        .fill(
                            host.isActiveClient
                                ? VireoTheme.stateDanger
                                : (host.isRunning ? VireoTheme.stateDirect : VireoTheme.textTertiary)
                        )
                        .frame(width: 7, height: 7)
                    Text(host.isRunning ? "Host \(host.codeGrouped)" : "Host Off")
                        .vireoTabularMono(11, weight: .medium)
                        .foregroundStyle(VireoTheme.textSecondary)
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 5)
                .background(
                    Capsule().fill(VireoTheme.bgCard)
                )
                .overlay(
                    Capsule().strokeBorder(VireoTheme.borderSubtle, lineWidth: 1)
                )
            }

            Button {
                showSettings = true
            } label: {
                Label("Settings", systemImage: "gearshape")
                    .labelStyle(.titleAndIcon)
            }
            .buttonStyle(VireoSubtleButtonStyle())
        }
    }

    // MARK: - Hero 9-Digit Code Connect Card

    private var connectHeroCard: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("CONNECT TO REMOTE DEVICE")
                    .font(.system(size: 11, weight: .semibold))
                    .tracking(1.1)
                    .foregroundStyle(VireoTheme.textSecondary)
                Spacer()
                Text(manager.settings.relayMode == .disabled ? "LAN ONLY" : "P2P · RELAY READY")
                    .vireoTabularMono(10, weight: .semibold)
                    .foregroundStyle(VireoTheme.accent)
            }

            HStack(spacing: 10) {
                HStack(spacing: 8) {
                    TextField(
                        "482-910-357 or vireo:// link",
                        text: Binding(
                            get: { manager.codeInput },
                            set: { manager.codeInput = DeviceCodeFormatter.formatInput($0) }
                        )
                    )
                    .textFieldStyle(.plain)
                    .font(VireoTheme.heroCodeFont(size: 20))
                    .monospacedDigit()
                    .foregroundStyle(VireoTheme.textPrimary)
                    .focused($focusedField, equals: .code)
                    .onSubmit { manager.connectFromHome() }
                    #if os(iOS)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled(true)
                    .keyboardType(.asciiCapable)
                    #endif

                    Button {
                        pasteCodeFromClipboard()
                    } label: {
                        Image(systemName: "doc.on.clipboard")
                            .font(.system(size: 13))
                            .foregroundStyle(VireoTheme.textSecondary)
                    }
                    .buttonStyle(.plain)
                    .help("Paste 9-digit code or vireo:// link")
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 12)
                .background(
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .fill(VireoTheme.bgCanvas)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .strokeBorder(
                            focusedField == .code ? VireoTheme.accent : VireoTheme.borderStrong,
                            lineWidth: 1
                        )
                )

                Button {
                    manager.connectFromHome()
                } label: {
                    HStack(spacing: 6) {
                        Text("Connect")
                        Image(systemName: "arrow.right")
                            .font(.system(size: 12, weight: .bold))
                    }
                    .frame(minWidth: 96)
                }
                .buttonStyle(VireoPrimaryButtonStyle(isDisabled: isConnectDisabled))
                .disabled(isConnectDisabled)
            }

            HStack(spacing: 10) {
                HStack(spacing: 8) {
                    Image(systemName: "key.fill")
                        .font(.system(size: 12))
                        .foregroundStyle(VireoTheme.textTertiary)
                    Group {
                        if showPin {
                            TextField("Access PIN (optional)", text: $manager.pinInput)
                        } else {
                            SecureField("Access PIN (optional)", text: $manager.pinInput)
                        }
                    }
                    .textFieldStyle(.plain)
                    .vireoTabularMono(13, weight: .medium)
                    .foregroundStyle(VireoTheme.textPrimary)
                    .focused($focusedField, equals: .pin)
                    .onSubmit { manager.connectFromHome() }

                    Button {
                        showPin.toggle()
                    } label: {
                        Image(systemName: showPin ? "eye.slash" : "eye")
                            .font(.system(size: 12))
                            .foregroundStyle(VireoTheme.textSecondary)
                    }
                    .buttonStyle(.plain)
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 9)
                .background(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .fill(VireoTheme.bgCanvas.opacity(0.85))
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(VireoTheme.borderSubtle, lineWidth: 1)
                )

                Text("Zero-login · End-to-end encrypted via iroh QUIC")
                    .font(.system(size: 11))
                    .foregroundStyle(VireoTheme.textTertiary)
                    .lineLimit(1)
            }

            if case .connecting(let step) = manager.phase {
                HStack(spacing: 10) {
                    ProgressView()
                        .controlSize(.small)
                        .tint(VireoTheme.accent)
                    Text(step)
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(VireoTheme.textSecondary)
                    Spacer()
                    Button("Cancel") {
                        manager.disconnect(reason: "cancelled")
                    }
                    .buttonStyle(VireoSubtleButtonStyle())
                }
                .padding(.top, 4)
            }
        }
        .vireoCard(padding: 18, cornerRadius: 14)
    }

    private var isConnectDisabled: Bool {
        if case .connecting = manager.phase { return true }
        return manager.codeInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    // MARK: - Banners

    private func errorBanner(message: String) -> some View {
        HStack(spacing: 10) {
            Circle()
                .fill(VireoTheme.stateDanger)
                .frame(width: 8, height: 8)
            Text(message)
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(VireoTheme.textPrimary)
            Spacer()
            Button {
                manager.phase = .idle
            } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(VireoTheme.textSecondary)
            }
            .buttonStyle(.plain)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .background(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .fill(VireoTheme.stateDanger.opacity(0.14))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(VireoTheme.stateDanger.opacity(0.42), lineWidth: 1)
        )
    }

    private func disconnectedBanner(reason: String) -> some View {
        HStack(spacing: 10) {
            Circle()
                .fill(VireoTheme.stateRelay)
                .frame(width: 8, height: 8)
            Text("Disconnected: \(reason)")
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(VireoTheme.textSecondary)
            Spacer()
            Button {
                manager.phase = .idle
            } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 11))
                    .foregroundStyle(VireoTheme.textTertiary)
            }
            .buttonStyle(.plain)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 9)
        .background(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .fill(VireoTheme.bgCard)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(VireoTheme.borderSubtle, lineWidth: 1)
        )
    }

    // MARK: - Recent Devices

    private var recentDevicesSection: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("RECENT DEVICES")
                    .font(.system(size: 11, weight: .semibold))
                    .tracking(1.1)
                    .foregroundStyle(VireoTheme.textSecondary)
                Spacer()
                if !manager.recentDevices.isEmpty {
                    Text("\(manager.recentDevices.count)")
                        .vireoTabularMono(11)
                        .foregroundStyle(VireoTheme.textTertiary)
                }
            }

            if manager.recentDevices.isEmpty {
                VStack(spacing: 8) {
                    Image(systemName: "desktopcomputer")
                        .font(.system(size: 24))
                        .foregroundStyle(VireoTheme.textTertiary)
                    Text("No recent devices yet")
                        .font(.system(size: 13, weight: .medium))
                        .foregroundStyle(VireoTheme.textSecondary)
                    Text("Enter a 9-digit code above or open a vireo:// link to connect.")
                        .font(.system(size: 12))
                        .foregroundStyle(VireoTheme.textTertiary)
                        .multilineTextAlignment(.center)
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 28)
                .vireoCard(padding: 16, cornerRadius: 12)
            } else {
                LazyVGrid(
                    columns: [GridItem(.adaptive(minimum: 220, maximum: 360), spacing: 12)],
                    spacing: 12
                ) {
                    ForEach(manager.recentDevices) { device in
                        recentDeviceCard(device)
                    }
                }
            }
        }
    }

    private func recentDeviceCard(_ device: RecentDevice) -> some View {
        Button {
            manager.connect(recent: device)
        } label: {
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 8) {
                    Circle()
                        .fill(pathDotColor(for: device.lastPath))
                        .frame(width: 8, height: 8)
                    Text(device.name)
                        .font(.system(size: 14, weight: .semibold))
                        .foregroundStyle(VireoTheme.textPrimary)
                        .lineLimit(1)
                    Spacer()
                    Text(device.lastPath)
                        .vireoTabularMono(10, weight: .semibold)
                        .foregroundStyle(pathDotColor(for: device.lastPath))
                        .padding(.horizontal, 7)
                        .padding(.vertical, 2)
                        .background(
                            Capsule().fill(pathDotColor(for: device.lastPath).opacity(0.14))
                        )
                }

                HStack {
                    Text(device.codeGrouped)
                        .vireoTabularMono(13, weight: .medium)
                        .foregroundStyle(VireoTheme.textSecondary)
                    Spacer()
                    Text(device.lastConnectedAt, style: .relative)
                        .font(.system(size: 11))
                        .foregroundStyle(VireoTheme.textTertiary)
                }
            }
            .vireoCard(padding: 14, cornerRadius: 12)
        }
        .buttonStyle(.plain)
        .contextMenu {
            Button("Connect") {
                manager.connect(recent: device)
            }
            Button("Copy Device Code") {
                copyText(device.codeGrouped)
            }
            Divider()
            Button("Remove", role: .destructive) {
                manager.removeRecentDevice(device)
            }
        }
    }

    private func pathDotColor(for lastPath: String) -> Color {
        switch lastPath.uppercased() {
        case "LAN", "P2P": return VireoTheme.stateDirect
        case "RELAY": return VireoTheme.stateRelay
        default: return VireoTheme.textTertiary
        }
    }

    private func pasteCodeFromClipboard() {
        #if os(macOS)
        if let str = NSPasteboard.general.string(forType: .string) {
            manager.codeInput = DeviceCodeFormatter.formatInput(str)
        }
        #elseif canImport(UIKit)
        if let str = UIPasteboard.general.string {
            manager.codeInput = DeviceCodeFormatter.formatInput(str)
        }
        #endif
    }

    private func copyText(_ text: String) {
        #if os(macOS)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        #elseif canImport(UIKit)
        UIPasteboard.general.string = text
        #endif
    }
}
