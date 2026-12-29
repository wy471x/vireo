#if os(macOS)
import AppKit
import Combine
import Foundation
@preconcurrency import VireoFFI

/// Manages the macOS Vireo Host lifecycle:
/// `VireoHostServer` -> `acceptSession` -> `ScreenCaptureKit` -> `VideoToolboxEncoder` -> `sendVideoFrame`,
/// plus `CGEvent` input injection (with Accessibility permission check & view-only fallback).
@MainActor
public final class MacHostManager: ObservableObject {
    @Published public var isRunning: Bool = false
    @Published public var isStarting: Bool = false
    @Published public var deviceCodeGrouped: String = "— — —"
    @Published public var endpointId: String = ""
    @Published public var accessPin: String
    @Published public var requirePin: Bool = true
    @Published public var hostError: String?

    // Permissions
    @Published public var permissions: MacHostPermissions.Status

    // Active client session state
    @Published public var activeClientName: String?
    @Published public var activeLinkStats: FfiLinkStats?
    @Published public var activeEffectiveBitrateKbps: UInt32 = 0
    @Published public var activeSessionStartedAt: Date?
    @Published public var isViewOnlySession: Bool = false
    @Published public var framesSentCount: UInt64 = 0

    private var hostServer: VireoHostServer?
    private var activeSession: VireoHostSession?
    private var delegateProxy: HostDelegateProxy?
    private var acceptLoopActive: Bool = false

    private let screenCapture = MacScreenCapture()
    private var encoder: VideoToolboxEncoder?
    private let inputInjector = MacInputInjector()
    private var permissionTimer: Timer?
    private var settingsProvider: () -> VireoSettings
    private var negotiatedMaxBitrateKbps: UInt32 = vireoDefaultDirectBitrateKbps
    private var lastRemoteClipboardText: String?

    private static let hostPinKey = "dev.vireo.apple.host.pin.v1"

    public init(settingsProvider: @escaping () -> VireoSettings) {
        self.settingsProvider = settingsProvider
        self.permissions = MacHostPermissions.currentStatus()
        if let savedPin = UserDefaults.standard.string(forKey: Self.hostPinKey), !savedPin.isEmpty {
            self.accessPin = savedPin
        } else {
            let pin = Self.randomSixDigitPin()
            UserDefaults.standard.set(pin, forKey: Self.hostPinKey)
            self.accessPin = pin
        }

        permissionTimer = Timer.scheduledTimer(withTimeInterval: 2.0, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.refreshPermissions()
            }
        }
    }

    deinit {
        permissionTimer?.invalidate()
    }

    public func refreshPermissions() {
        let next = MacHostPermissions.currentStatus()
        permissions = next
        if activeSession != nil {
            isViewOnlySession = !next.accessibilityGranted
        }
    }

    public func regeneratePin() {
        let pin = Self.randomSixDigitPin()
        accessPin = pin
        UserDefaults.standard.set(pin, forKey: Self.hostPinKey)
    }

    public func updatePin(_ newPin: String) {
        accessPin = newPin
        UserDefaults.standard.set(newPin, forKey: Self.hostPinKey)
    }

    public func copyDeviceCode() {
        guard isRunning else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(deviceCodeGrouped, forType: .string)
    }

    public func copyVireoShareLink() {
        guard isRunning else { return }
        let s = settingsProvider()
        let link = DeviceCodeFormatter.buildVireoUri(
            codeGrouped: deviceCodeGrouped,
            coordUrl: s.coordUrl.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : s.coordUrl,
            relayUrl: s.parsedCustomRelayUrls.first
        )
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(link, forType: .string)
    }

    // MARK: - Host Server Lifecycle

    public func startHost(preferredCode: String? = nil) {
        guard !isRunning && !isStarting else { return }
        isStarting = true
        hostError = nil
        refreshPermissions()

        let cfg = settingsProvider().toFfiTransportConfig()

        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            do {
                let server = try VireoHostServer.start(config: cfg, preferredCode: preferredCode)
                let grouped = server.deviceCodeGrouped()
                let epId = server.endpointId()

                Task { @MainActor [weak self] in
                    guard let self else {
                        server.shutdown()
                        return
                    }
                    self.hostServer = server
                    self.deviceCodeGrouped = grouped
                    self.endpointId = epId
                    self.isRunning = true
                    self.isStarting = false
                    self.acceptLoopActive = true
                    self.spawnAcceptNextClient()
                }
            } catch {
                Task { @MainActor [weak self] in
                    guard let self else { return }
                    self.isStarting = false
                    self.isRunning = false
                    self.hostError = error.localizedDescription
                }
            }
        }
    }

    public func stopHost() {
        acceptLoopActive = false
        disconnectClient(reason: "host_stopped")

        if let server = hostServer {
            hostServer = nil
            DispatchQueue.global(qos: .utility).async {
                server.shutdown()
            }
        }
        isRunning = false
        isStarting = false
        deviceCodeGrouped = "— — —"
        endpointId = ""
    }

    public func disconnectClient(reason: String = "host_disconnected") {
        let session = activeSession
        activeSession = nil
        delegateProxy = nil
        activeClientName = nil
        activeLinkStats = nil
        activeSessionStartedAt = nil
        activeEffectiveBitrateKbps = 0
        isViewOnlySession = false

        encoder?.stop()
        encoder = nil

        Task {
            await screenCapture.stop()
        }

        if let session {
            DispatchQueue.global(qos: .utility).async {
                session.disconnect(reason: reason)
            }
        }
    }

    // MARK: - Accept & Streaming Pipeline

    private func spawnAcceptNextClient() {
        guard acceptLoopActive, let server = hostServer else { return }
        let expectedPin: String? = requirePin && !accessPin.isEmpty ? accessPin : nil
        let proxy = HostDelegateProxy(manager: self)

        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            do {
                let session = try server.acceptSession(expectedPin: expectedPin, delegate: proxy)
                let peer = session.peerName()
                let negotiatedMax = session.negotiatedMaxBitrateKbps()
                let initialStats = session.currentLinkStats()

                Task { @MainActor [weak self] in
                    guard let self, self.acceptLoopActive else {
                        session.disconnect(reason: "host_stopped")
                        return
                    }
                    self.beginStreaming(
                        session: session,
                        proxy: proxy,
                        peerName: peer,
                        negotiatedMaxBitrateKbps: negotiatedMax,
                        initialStats: initialStats
                    )
                }
            } catch {
                Task { @MainActor [weak self] in
                    guard let self, self.acceptLoopActive else { return }
                    // Invalid PIN or transient handshake failure: surface briefly and keep listening
                    self.hostError = error.localizedDescription
                    try? await Task.sleep(nanoseconds: 400_000_000)
                    if self.acceptLoopActive && self.activeSession == nil {
                        self.spawnAcceptNextClient()
                    }
                }
            }
        }
    }

    private func beginStreaming(
        session: VireoHostSession,
        proxy: HostDelegateProxy,
        peerName: String,
        negotiatedMaxBitrateKbps: UInt32,
        initialStats: FfiLinkStats
    ) {
        self.activeSession = session
        self.delegateProxy = proxy
        self.activeClientName = peerName
        self.negotiatedMaxBitrateKbps = negotiatedMaxBitrateKbps
        self.activeLinkStats = initialStats
        self.activeSessionStartedAt = Date()
        self.framesSentCount = 0
        self.hostError = nil

        refreshPermissions()
        self.isViewOnlySession = !permissions.accessibilityGranted

        let s = settingsProvider()
        let effectiveBitrate = VireoSettings.effectiveBitrateKbps(
            requestedKbps: s.qualityPreset.targetBitrateKbps,
            negotiatedMaxKbps: negotiatedMaxBitrateKbps,
            path: initialStats.path
        )
        self.activeEffectiveBitrateKbps = effectiveBitrate

        let enc = VideoToolboxEncoder(
            codec: s.preferredCodec.ffiCodec,
            fps: s.qualityPreset.targetFps,
            initialBitrateKbps: effectiveBitrate
        ) { [weak self, weak session] frame in
            guard let session else { return }
            do {
                _ = try session.sendVideoFrame(frame: frame)
                Task { @MainActor [weak self] in
                    self?.framesSentCount &+= 1
                }
            } catch {
                // Datagram send error when session closes
            }
        }
        self.encoder = enc

        Task { [weak self] in
            guard let self else { return }
            do {
                try await self.screenCapture.start(
                    fps: s.qualityPreset.targetFps,
                    maxWidth: s.qualityPreset.maxWidth,
                    maxHeight: s.qualityPreset.maxHeight,
                    onFrame: { [weak enc] pixelBuffer, pts in
                        enc?.encode(pixelBuffer: pixelBuffer, presentationTimeStamp: pts)
                    },
                    onError: { [weak self] err in
                        Task { @MainActor [weak self] in
                            self?.hostError = "Screen capture stopped: \(err.localizedDescription)"
                            self?.disconnectClient(reason: "capture_error")
                            self?.spawnAcceptNextClient()
                        }
                    }
                )
                self.inputInjector.updateDisplayBounds(self.screenCapture.capturedDisplayBounds)
            } catch {
                self.hostError = "ScreenCaptureKit failed (grant Screen Recording): \(error.localizedDescription)"
                self.disconnectClient(reason: "screen_capture_unavailable")
                self.spawnAcceptNextClient()
            }
        }
    }

    // MARK: - Delegate Events from Remote Controller

    fileprivate func handleControlEvent(_ event: FfiControlEvent) {
        switch event {
        case .input(let inputEvent):
            let outcome = inputInjector.inject(inputEvent)
            if outcome == .viewOnlySkipped && !isViewOnlySession {
                isViewOnlySession = true
            }
        case .requestKeyframe:
            encoder?.forceNextKeyframe()
        case .clipboard(let text):
            guard settingsProvider().autoClipboardSync else { return }
            if text != lastRemoteClipboardText {
                lastRemoteClipboardText = text
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(text, forType: .string)
            }
        case .pathTelemetry(let path, _, let cap):
            let s = settingsProvider()
            let negotiated = cap ?? negotiatedMaxBitrateKbps
            let effective = VireoSettings.effectiveBitrateKbps(
                requestedKbps: s.qualityPreset.targetBitrateKbps,
                negotiatedMaxKbps: negotiated,
                path: path
            )
            activeEffectiveBitrateKbps = effective
            encoder?.updateBitrate(kbps: effective)
        case .bye:
            handleClientDisconnected(reason: "client_bye")
        }
    }

    fileprivate func handleLinkStats(_ stats: FfiLinkStats) {
        activeLinkStats = stats
        let s = settingsProvider()
        let effective = VireoSettings.effectiveBitrateKbps(
            requestedKbps: s.qualityPreset.targetBitrateKbps,
            negotiatedMaxKbps: negotiatedMaxBitrateKbps,
            path: stats.path
        )
        if effective != activeEffectiveBitrateKbps {
            activeEffectiveBitrateKbps = effective
            encoder?.updateBitrate(kbps: effective)
        }
    }

    fileprivate func handleClientDisconnected(reason: String) {
        guard activeSession != nil else { return }
        disconnectClient(reason: reason)
        if acceptLoopActive {
            spawnAcceptNextClient()
        }
    }

    private static func randomSixDigitPin() -> String {
        String(format: "%06d", Int.random(in: 0...999_999))
    }
}

private final class HostDelegateProxy: VireoSessionDelegate, @unchecked Sendable {
    private weak var manager: MacHostManager?

    init(manager: MacHostManager) {
        self.manager = manager
    }

    func onVideoFrame(frame: FfiVideoFrame) {
        // Host does not consume inbound video frames
    }

    func onControlEvent(event: FfiControlEvent) {
        Task { @MainActor [weak manager] in
            manager?.handleControlEvent(event)
        }
    }

    func onLinkStats(stats: FfiLinkStats) {
        Task { @MainActor [weak manager] in
            manager?.handleLinkStats(stats)
        }
    }

    func onDisconnected(reason: String) {
        Task { @MainActor [weak manager] in
            manager?.handleClientDisconnected(reason: reason)
        }
    }
}
#endif
