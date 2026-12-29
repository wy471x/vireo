import AVFoundation
import Combine
import Foundation
import SwiftUI
@preconcurrency import VireoFFI

#if os(macOS)
import AppKit
#elseif canImport(UIKit)
import UIKit
#endif

/// Shared Controller Session Manager for macOS 14+ and iOS 17+.
/// Wraps `VireoClientSession`, `VireoSessionDelegate`, `VideoToolboxDecoder`,
/// settings & recent devices persistence, clipboard sync, and live HUD telemetry.
@MainActor
public final class VireoSessionManager: ObservableObject {
    // MARK: - Persisted State
    @Published public var settings: VireoSettings {
        didSet { saveSettings() }
    }
    @Published public var recentDevices: [RecentDevice] {
        didSet { saveRecentDevices() }
    }

    // MARK: - Connection & Session State
    @Published public var codeInput: String = ""
    @Published public var pinInput: String = ""
    @Published public var phase: ConnectionPhase = .idle
    @Published public var peerName: String = ""
    @Published public var remoteEndpointId: String = ""
    @Published public var negotiatedMaxBitrateKbps: UInt32 = 0
    @Published public var linkStats: FfiLinkStats?
    @Published public var measuredFps: Double = 0
    @Published public var videoWidth: Int = 0
    @Published public var videoHeight: Int = 0
    @Published public var activeCodec: FfiVideoCodec?
    @Published public var toastMessage: String?

    // MARK: - Controller Interaction State
    @Published public var isInputGrabbed: Bool = false
    @Published public var isFullscreen: Bool = false
    @Published public var useTrackpadModeOnIOS: Bool = true
    @Published public var activeModifiers: Set<UInt32> = []
    @Published public var hudExpanded: Bool = true
    @Published public var hudPinned: Bool = false

    // MARK: - Video Pipeline
    public let decoder = VideoToolboxDecoder()

    // MARK: - Internal Handles
    private var clientSession: VireoClientSession?
    private var delegateProxy: ClientDelegateProxy?
    private var connectGeneration: UInt64 = 0

    private var fpsWindowFrames: Int = 0
    private var fpsWindowStart: CFAbsoluteTime = CFAbsoluteTimeGetCurrent()
    private var lastFrameReceivedAt: CFAbsoluteTime?
    private var lastLinkPath: FfiLinkPath?
    private var lastRemoteClipboardText: String?
    private var lastLocalClipboardCount: Int = 0
    private var telemetryTimer: Timer?
    private var toastDismissTask: Task<Void, Never>?

    private static let settingsKey = "dev.vireo.apple.settings.v1"
    private static let recentDevicesKey = "dev.vireo.apple.recent_devices.v1"

    public init() {
        self.settings = Self.loadSettings()
        self.recentDevices = Self.loadRecentDevices()
        self.lastLocalClipboardCount = Self.currentPasteboardChangeCount()

        decoder.setCallbacks(
            onPixelBuffer: { [weak self] _, _, width, height in
                Task { @MainActor [weak self] in
                    self?.recordDecodedFrame(width: width, height: height)
                }
            },
            onRequestKeyframe: { [weak self] in
                Task { @MainActor [weak self] in
                    self?.requestKeyframe()
                }
            }
        )
    }

    // MARK: - Deep Link (`vireo://connect/XXX-XXX-XXX?coord=...&relay=...`)

    public func handleIncomingURL(_ url: URL) {
        let raw = url.absoluteString
        guard let parsed = try? parseVireoLink(uri: raw) else { return }
        codeInput = parsed.codeGrouped
        if let coord = parsed.coordUrl, !coord.isEmpty {
            settings.coordUrl = coord
        }
        if let relay = parsed.relayUrl, !relay.isEmpty {
            if !settings.parsedCustomRelayUrls.contains(relay) {
                settings.customRelayUrlsText = relay
            }
            if settings.relayMode == .disabled {
                settings.relayMode = .customWithPublicFallback
            }
        }
        connect(codeOrUri: raw, pin: pinInput.isEmpty ? nil : pinInput)
    }

    // MARK: - Connect / Disconnect

    public func connectFromHome() {
        let trimmed = codeInput.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            phase = .error(message: "Enter a 9-digit device code or vireo:// link.")
            return
        }
        let pin = pinInput.trimmingCharacters(in: .whitespacesAndNewlines)
        connect(codeOrUri: trimmed, pin: pin.isEmpty ? nil : pin)
    }

    public func connect(recent: RecentDevice) {
        codeInput = recent.codeGrouped
        let pin = pinInput.trimmingCharacters(in: .whitespacesAndNewlines)
        connect(
            codeOrUri: recent.codeGrouped,
            pin: pin.isEmpty ? nil : pin,
            coordOverride: recent.coordUrl
        )
    }

    public func connect(
        codeOrUri: String,
        pin: String?,
        coordOverride: String? = nil
    ) {
        disconnect(reason: "starting_new_session", resetPhase: false)

        let trimmed = codeOrUri.trimmingCharacters(in: .whitespacesAndNewlines)
        let normalizedCodeForHistory: String
        var resolvedCoordOverride = coordOverride
        var resolvedRelayOverride: String?

        if trimmed.lowercased().hasPrefix("vireo://") {
            do {
                let link = try parseVireoLink(uri: trimmed)
                normalizedCodeForHistory = link.codeGrouped
                if let c = link.coordUrl { resolvedCoordOverride = c }
                if let r = link.relayUrl { resolvedRelayOverride = r }
            } catch {
                phase = .error(message: "Invalid vireo:// link: \(error.localizedDescription)")
                return
            }
        } else {
            do {
                normalizedCodeForHistory = try parseDeviceCode(raw: trimmed)
            } catch {
                phase = .error(message: "Invalid 9-digit device code: \(error.localizedDescription)")
                return
            }
        }

        let config = settings.toFfiTransportConfig(
            coordOverride: resolvedCoordOverride,
            relayOverride: resolvedRelayOverride
        )
        let usedCoordUrl = config.coordUrl

        connectGeneration &+= 1
        let gen = connectGeneration
        phase = .connecting(step: "Resolving \(normalizedCodeForHistory) & probing P2P/Relay…")
        decoder.reset()
        linkStats = nil
        lastLinkPath = nil
        lastFrameReceivedAt = nil
        measuredFps = 0
        videoWidth = 0
        videoHeight = 0
        activeCodec = nil
        hudExpanded = true

        let proxy = ClientDelegateProxy(manager: self, generation: gen)
        self.delegateProxy = proxy

        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            do {
                let session = try VireoClientSession.connect(
                    config: config,
                    codeOrUri: trimmed,
                    pin: pin,
                    delegate: proxy
                )
                let peer = session.peerName()
                let remoteId = session.remoteEndpointId()
                let maxBitrate = session.negotiatedMaxBitrateKbps()
                let initialStats = session.currentLinkStats()

                Task { @MainActor [weak self] in
                    guard let self, self.connectGeneration == gen else {
                        session.disconnect(reason: "superseded")
                        return
                    }
                    self.clientSession = session
                    self.peerName = peer
                    self.remoteEndpointId = remoteId
                    self.negotiatedMaxBitrateKbps = maxBitrate
                    self.linkStats = initialStats
                    self.lastLinkPath = initialStats.path
                    self.phase = .connected
                    self.startTelemetryMonitor()

                    self.recordRecentDevice(
                        RecentDevice(
                            name: peer.isEmpty ? normalizedCodeForHistory : peer,
                            codeGrouped: normalizedCodeForHistory,
                            lastPath: initialStats.path.shortLabel,
                            coordUrl: usedCoordUrl,
                            lastConnectedAt: Date()
                        )
                    )

                    if initialStats.path == .relay {
                        self.showToast("Connected via Relay (≤4.9 Mbps cap) — probing P2P…")
                    }
                    try? session.requestKeyframe()
                }
            } catch {
                Task { @MainActor [weak self] in
                    guard let self, self.connectGeneration == gen else { return }
                    self.phase = .error(message: Self.formatFfiError(error))
                    self.delegateProxy = nil
                }
            }
        }
    }

    public func disconnect(reason: String = "user_disconnect", resetPhase: Bool = true) {
        connectGeneration &+= 1
        stopTelemetryMonitor()
        releaseAllActiveModifiers()

        if let session = clientSession {
            clientSession = nil
            DispatchQueue.global(qos: .utility).async {
                session.disconnect(reason: reason)
            }
        }
        delegateProxy = nil
        decoder.reset()
        isInputGrabbed = false
        linkStats = nil
        measuredFps = 0
        lastFrameReceivedAt = nil
        if resetPhase {
            phase = .idle
        }
    }

    // MARK: - Input, Keyframe & Clipboard

    public func sendInput(_ event: FfiInputEvent) {
        guard let session = clientSession else { return }
        try? session.sendInput(event: event)
    }

    public func toggleStickyModifier(_ evdevScancode: UInt32) {
        if activeModifiers.contains(evdevScancode) {
            activeModifiers.remove(evdevScancode)
            sendInput(.key(scancode: evdevScancode, pressed: false))
        } else {
            activeModifiers.insert(evdevScancode)
            sendInput(.key(scancode: evdevScancode, pressed: true))
        }
    }

    public func tapKey(evdevScancode: UInt32, releaseModifiersAfter: Bool = true) {
        sendInput(.key(scancode: evdevScancode, pressed: true))
        sendInput(.key(scancode: evdevScancode, pressed: false))
        if releaseModifiersAfter && !activeModifiers.isEmpty {
            releaseAllActiveModifiers()
        }
    }

    public func releaseAllActiveModifiers() {
        for code in activeModifiers {
            sendInput(.key(scancode: code, pressed: false))
        }
        activeModifiers.removeAll()
    }

    public func requestKeyframe() {
        try? clientSession?.requestKeyframe()
    }

    public func sendCurrentClipboardToRemote() {
        guard let text = Self.readLocalClipboard(), !text.isEmpty else { return }
        lastRemoteClipboardText = text
        try? clientSession?.sendClipboard(text: text)
        showToast("Clipboard synced to \(peerName.isEmpty ? "host" : peerName)")
    }

    public func removeRecentDevice(_ device: RecentDevice) {
        recentDevices.removeAll { $0.codeGrouped == device.codeGrouped }
    }

    public func showToast(_ message: String, durationSeconds: Double = 2.5) {
        toastDismissTask?.cancel()
        toastMessage = message
        toastDismissTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: UInt64(durationSeconds * 1_000_000_000))
            guard !Task.isCancelled else { return }
            self?.toastMessage = nil
        }
    }

    public func checkCoordinatorHealth() async -> Result<String, Error> {
        let base = settings.coordUrl.trimmingCharacters(in: .whitespacesAndNewlines)
            .trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        guard let url = URL(string: "\(base)/healthz") else {
            return .failure(NSError(domain: "Vireo", code: -1, userInfo: [
                NSLocalizedDescriptionKey: "Invalid Coordinator URL",
            ]))
        }
        var request = URLRequest(url: url)
        request.timeoutInterval = 5
        do {
            let start = CFAbsoluteTimeGetCurrent()
            let (_, response) = try await URLSession.shared.data(for: request)
            let elapsedMs = Int((CFAbsoluteTimeGetCurrent() - start) * 1000)
            if let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode) {
                return .success("Healthy (HTTP \(http.statusCode) · \(elapsedMs)ms)")
            }
            let code = (response as? HTTPURLResponse)?.statusCode ?? 0
            return .failure(NSError(domain: "Vireo", code: code, userInfo: [
                NSLocalizedDescriptionKey: "Coordinator returned HTTP \(code)",
            ]))
        } catch {
            return .failure(error)
        }
    }

    // MARK: - Delegate Callbacks (called via ClientDelegateProxy)

    fileprivate func handleIncomingVideoFrame(_ frame: FfiVideoFrame, generation: UInt64) {
        // Fast path: decode directly on VideoToolbox's high-priority serial queue without hopping through MainActor first.
        decoder.decode(frame: frame)
        Task { @MainActor [weak self] in
            guard let self, self.connectGeneration == generation else { return }
            self.activeCodec = frame.codec
            if frame.width > 0 && frame.height > 0 {
                self.videoWidth = Int(frame.width)
                self.videoHeight = Int(frame.height)
            }
            self.lastFrameReceivedAt = CFAbsoluteTimeGetCurrent()
            if case .stalled = self.phase {
                self.phase = .connected
            }
        }
    }

    fileprivate func handleIncomingControlEvent(_ event: FfiControlEvent, generation: UInt64) {
        Task { @MainActor [weak self] in
            guard let self, self.connectGeneration == generation else { return }
            switch event {
            case .clipboard(let text):
                guard self.settings.autoClipboardSync else { return }
                if text != self.lastRemoteClipboardText {
                    self.lastRemoteClipboardText = text
                    Self.writeLocalClipboard(text)
                    self.lastLocalClipboardCount = Self.currentPasteboardChangeCount()
                }
            case .pathTelemetry(let path, let rttMs, let bitrateCap):
                let currentFps = UInt16(min(max(0, Int(self.measuredFps.rounded())), Int(UInt16.max)))
                let stats = FfiLinkStats(
                    path: path,
                    rttMs: rttMs,
                    bitrateKbps: bitrateCap ?? self.linkStats?.bitrateKbps ?? 0,
                    fps: currentFps
                )
                self.applyLinkStats(stats)
            case .bye(let reason):
                self.showToast("Host ended session: \(reason)")
            case .input, .requestKeyframe:
                break
            }
        }
    }

    fileprivate func handleIncomingLinkStats(_ stats: FfiLinkStats, generation: UInt64) {
        Task { @MainActor [weak self] in
            guard let self, self.connectGeneration == generation else { return }
            self.applyLinkStats(stats)
        }
    }

    fileprivate func handleIncomingDisconnect(_ reason: String, generation: UInt64) {
        Task { @MainActor [weak self] in
            guard let self, self.connectGeneration == generation else { return }
            self.stopTelemetryMonitor()
            self.clientSession = nil
            self.delegateProxy = nil
            self.isInputGrabbed = false
            self.decoder.reset()
            self.phase = .disconnected(reason: reason)
        }
    }

    // MARK: - Private Helpers

    private func applyLinkStats(_ stats: FfiLinkStats) {
        let prevPath = lastLinkPath
        linkStats = stats
        lastLinkPath = stats.path

        if let prevPath, prevPath != stats.path {
            if stats.path == .relay {
                showToast("Switched to Relay (≤4.9 Mbps cap)")
            } else {
                showToast("Switched to \(stats.path.shortLabel) direct · \(stats.rttMs)ms")
            }
        }
    }

    private func recordDecodedFrame(width: Int, height: Int) {
        if width > 0 && height > 0 {
            videoWidth = width
            videoHeight = height
        }
        fpsWindowFrames += 1
        let now = CFAbsoluteTimeGetCurrent()
        let elapsed = now - fpsWindowStart
        if elapsed >= 1.0 {
            measuredFps = Double(fpsWindowFrames) / elapsed
            fpsWindowFrames = 0
            fpsWindowStart = now
        }
    }

    private func startTelemetryMonitor() {
        stopTelemetryMonitor()
        lastLocalClipboardCount = Self.currentPasteboardChangeCount()
        telemetryTimer = Timer.scheduledTimer(withTimeInterval: 0.5, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.onTelemetryTick()
            }
        }
    }

    private func stopTelemetryMonitor() {
        telemetryTimer?.invalidate()
        telemetryTimer = nil
    }

    private func onTelemetryTick() {
        let isActive: Bool
        switch phase {
        case .connected, .stalled:
            isActive = true
        default:
            isActive = false
        }
        guard isActive else { return }

        // Poll link stats snapshot from FFI for smooth RTT updates
        if let stats = clientSession?.currentLinkStats() {
            applyLinkStats(stats)
        }

        // Frame stall detector (> 1.5s without a new frame once streaming has started)
        if let last = lastFrameReceivedAt {
            let delta = CFAbsoluteTimeGetCurrent() - last
            if delta > 1.5 {
                if case .connected = phase {
                    requestKeyframe()
                }
                phase = .stalled(secondsSinceLastFrame: delta)
            }
        }

        // Auto-sync local clipboard changes to remote host
        if settings.autoClipboardSync {
            let count = Self.currentPasteboardChangeCount()
            if count != lastLocalClipboardCount {
                lastLocalClipboardCount = count
                if let text = Self.readLocalClipboard(), !text.isEmpty, text != lastRemoteClipboardText {
                    lastRemoteClipboardText = text
                    try? clientSession?.sendClipboard(text: text)
                }
            }
        }
    }

    private func recordRecentDevice(_ dev: RecentDevice) {
        var list = recentDevices.filter { $0.codeGrouped != dev.codeGrouped }
        list.insert(dev, at: 0)
        if list.count > 8 {
            list = Array(list.prefix(8))
        }
        recentDevices = list
    }

    private func saveSettings() {
        if let data = try? JSONEncoder().encode(settings) {
            UserDefaults.standard.set(data, forKey: Self.settingsKey)
        }
    }

    private static func loadSettings() -> VireoSettings {
        guard let data = UserDefaults.standard.data(forKey: settingsKey),
              let decoded = try? JSONDecoder().decode(VireoSettings.self, from: data) else {
            return VireoSettings()
        }
        return decoded
    }

    private func saveRecentDevices() {
        if let data = try? JSONEncoder().encode(recentDevices) {
            UserDefaults.standard.set(data, forKey: Self.recentDevicesKey)
        }
    }

    private static func loadRecentDevices() -> [RecentDevice] {
        guard let data = UserDefaults.standard.data(forKey: recentDevicesKey),
              let decoded = try? JSONDecoder().decode([RecentDevice].self, from: data) else {
            return []
        }
        return decoded
    }

    private static func currentPasteboardChangeCount() -> Int {
        #if os(macOS)
        return NSPasteboard.general.changeCount
        #elseif canImport(UIKit)
        return UIPasteboard.general.changeCount
        #else
        return 0
        #endif
    }

    private static func readLocalClipboard() -> String? {
        #if os(macOS)
        return NSPasteboard.general.string(forType: .string)
        #elseif canImport(UIKit)
        return UIPasteboard.general.string
        #else
        return nil
        #endif
    }

    private static func writeLocalClipboard(_ text: String) {
        #if os(macOS)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        #elseif canImport(UIKit)
        UIPasteboard.general.string = text
        #endif
    }

    private static func formatFfiError(_ error: Error) -> String {
        if let ffi = error as? FfiError {
            switch ffi {
            case .Config(let msg): return "Config error: \(msg)"
            case .Signaling(let msg): return "Coordinator error: \(msg)"
            case .Transport(let msg): return "Connection failed: \(msg)"
            case .Auth(let msg): return "Authentication failed: \(msg)"
            case .Protocol(let msg): return "Protocol error: \(msg)"
            case .InvalidInput(let msg): return "Invalid input: \(msg)"
            case .Closed: return "Session closed"
            }
        }
        return error.localizedDescription
    }
}

private final class ClientDelegateProxy: VireoSessionDelegate, @unchecked Sendable {
    private weak var manager: VireoSessionManager?
    private let generation: UInt64

    init(manager: VireoSessionManager, generation: UInt64) {
        self.manager = manager
        self.generation = generation
    }

    func onVideoFrame(frame: FfiVideoFrame) {
        guard let manager else { return }
        // Call VideoToolbox decode immediately on background thread (decoder is thread-safe)
        manager.decoder.decode(frame: frame)
        Task { @MainActor [weak manager] in
            manager?.handleIncomingVideoFrameMetadata(frame: frame, generation: generation)
        }
    }

    func onControlEvent(event: FfiControlEvent) {
        Task { @MainActor [weak manager] in
            manager?.handleIncomingControlEvent(event, generation: generation)
        }
    }

    func onLinkStats(stats: FfiLinkStats) {
        Task { @MainActor [weak manager] in
            manager?.handleIncomingLinkStats(stats, generation: generation)
        }
    }

    func onDisconnected(reason: String) {
        Task { @MainActor [weak manager] in
            manager?.handleIncomingDisconnect(reason, generation: generation)
        }
    }
}

private extension VireoSessionManager {
    func handleIncomingVideoFrameMetadata(frame: FfiVideoFrame, generation: UInt64) {
        guard self.connectGeneration == generation else { return }
        self.activeCodec = frame.codec
        if frame.width > 0 && frame.height > 0 {
            self.videoWidth = Int(frame.width)
            self.videoHeight = Int(frame.height)
        }
        self.lastFrameReceivedAt = CFAbsoluteTimeGetCurrent()
        if case .stalled = self.phase {
            self.phase = .connected
        }
    }
}
