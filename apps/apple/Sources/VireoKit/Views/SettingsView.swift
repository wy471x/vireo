import SwiftUI

/// Network, Relay, Video, and Input Settings Modal (macOS + iOS).
public struct SettingsView: View {
    @ObservedObject var manager: VireoSessionManager
    @Environment(\.dismiss) private var dismiss

    @State private var coordCheckState: String?
    @State private var coordCheckIsOk: Bool = false
    @State private var isCheckingCoord: Bool = false

    public init(manager: VireoSessionManager) {
        self.manager = manager
    }

    public var body: some View {
        NavigationStack {
            ZStack {
                VireoTheme.bgSurface.ignoresSafeArea()

                ScrollView {
                    VStack(alignment: .leading, spacing: 18) {
                        networkSection
                        videoSection
                        inputSection
                    }
                    .padding(20)
                }
            }
            .navigationTitle("Settings")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                        .foregroundStyle(VireoTheme.accent)
                }
            }
        }
        .preferredColorScheme(.dark)
        #if os(macOS)
        .frame(minWidth: 460, minHeight: 500)
        #endif
    }

    private var networkSection: some View {
        VStack(alignment: .leading, spacing: 12) {
            sectionTitle("NETWORK & SELF-HOSTING")

            VStack(alignment: .leading, spacing: 6) {
                Text("Device Name")
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(VireoTheme.textSecondary)
                TextField("WYMacmini", text: $manager.settings.deviceName)
                    .textFieldStyle(.plain)
                    .padding(10)
                    .background(fieldBackground)
            }

            VStack(alignment: .leading, spacing: 6) {
                Text("Coordinator URL (9-digit signaling)")
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(VireoTheme.textSecondary)
                HStack(spacing: 8) {
                    TextField("http://127.0.0.1:8787", text: $manager.settings.coordUrl)
                        .textFieldStyle(.plain)
                        .vireoTabularMono(12)
                        .padding(10)
                        .background(fieldBackground)
                        #if os(iOS)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled(true)
                        .keyboardType(.URL)
                        #endif

                    Button {
                        testCoordinator()
                    } label: {
                        if isCheckingCoord {
                            ProgressView().controlSize(.small)
                        } else {
                            Text("Test")
                        }
                    }
                    .buttonStyle(VireoSubtleButtonStyle())
                    .disabled(isCheckingCoord)
                }
                if let msg = coordCheckState {
                    HStack(spacing: 6) {
                        Circle()
                            .fill(coordCheckIsOk ? VireoTheme.stateDirect : VireoTheme.stateDanger)
                            .frame(width: 6, height: 6)
                        Text(msg)
                            .vireoTabularMono(11)
                            .foregroundStyle(coordCheckIsOk ? VireoTheme.stateDirect : VireoTheme.stateDanger)
                    }
                }
            }

            VStack(alignment: .leading, spacing: 6) {
                Text("Relay Policy")
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(VireoTheme.textSecondary)
                Picker("Relay Policy", selection: $manager.settings.relayMode) {
                    ForEach(VireoRelayMode.allCases) { mode in
                        Text(mode.displayName).tag(mode)
                    }
                }
                .labelsHidden()
                .pickerStyle(.menu)
            }

            if manager.settings.relayMode == .customOnly || manager.settings.relayMode == .customWithPublicFallback {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Custom Relay URLs (comma-separated)")
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(VireoTheme.textSecondary)
                    TextField("https://relay.example.com", text: $manager.settings.customRelayUrlsText)
                        .textFieldStyle(.plain)
                        .vireoTabularMono(12)
                        .padding(10)
                        .background(fieldBackground)
                        #if os(iOS)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled(true)
                        .keyboardType(.URL)
                        #endif
                }
            }

            Text("Relay sessions automatically enforce a ≤4.9 Mbps bitrate ceiling while attempting background P2P upgrade.")
                .font(.system(size: 11))
                .foregroundStyle(VireoTheme.textTertiary)
        }
        .vireoCard()
    }

    private var videoSection: some View {
        VStack(alignment: .leading, spacing: 12) {
            sectionTitle("VIDEO & HARDWARE PIPELINE")

            HStack {
                Text("Quality Preset")
                    .font(.system(size: 13))
                    .foregroundStyle(VireoTheme.textPrimary)
                Spacer()
                Picker("Quality", selection: $manager.settings.qualityPreset) {
                    ForEach(VireoQualityPreset.allCases) { preset in
                        Text(preset.displayName).tag(preset)
                    }
                }
                .labelsHidden()
                .pickerStyle(.menu)
            }

            HStack {
                Text("Host Preferred Codec")
                    .font(.system(size: 13))
                    .foregroundStyle(VireoTheme.textPrimary)
                Spacer()
                Picker("Codec", selection: $manager.settings.preferredCodec) {
                    ForEach(VireoCodecPreference.allCases) { codec in
                        Text(codec.displayName).tag(codec)
                    }
                }
                .labelsHidden()
                .pickerStyle(.menu)
            }
        }
        .vireoCard()
    }

    private var inputSection: some View {
        VStack(alignment: .leading, spacing: 12) {
            sectionTitle("INPUT & CLIPBOARD")

            Toggle(isOn: $manager.settings.smartCmdCtrlMapping) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Swap Cmd ↔ Ctrl")
                        .font(.system(size: 13))
                        .foregroundStyle(VireoTheme.textPrimary)
                    Text("Recommended when controlling Linux hosts from macOS / iOS")
                        .font(.system(size: 11))
                        .foregroundStyle(VireoTheme.textTertiary)
                }
            }
            .tint(VireoTheme.accent)

            Toggle(isOn: $manager.settings.autoClipboardSync) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Automatic Clipboard Sync")
                        .font(.system(size: 13))
                        .foregroundStyle(VireoTheme.textPrimary)
                    Text("Sync plain-text clipboard changes over the encrypted control stream")
                        .font(.system(size: 11))
                        .foregroundStyle(VireoTheme.textTertiary)
                }
            }
            .tint(VireoTheme.accent)
        }
        .vireoCard()
    }

    private func sectionTitle(_ title: String) -> some View {
        Text(title)
            .font(.system(size: 11, weight: .semibold))
            .tracking(1.1)
            .foregroundStyle(VireoTheme.textSecondary)
    }

    private var fieldBackground: some View {
        RoundedRectangle(cornerRadius: 8, style: .continuous)
            .fill(VireoTheme.bgCanvas)
            .overlay(
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .strokeBorder(VireoTheme.borderSubtle, lineWidth: 1)
            )
    }

    private func testCoordinator() {
        isCheckingCoord = true
        coordCheckState = nil
        Task {
            let result = await manager.checkCoordinatorHealth()
            isCheckingCoord = false
            switch result {
            case .success(let msg):
                coordCheckIsOk = true
                coordCheckState = msg
            case .failure(let err):
                coordCheckIsOk = false
                coordCheckState = err.localizedDescription
            }
        }
    }
}
