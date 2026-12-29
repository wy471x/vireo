import Foundation
import SwiftUI
import VireoFFI

/// Hard bitrate cap when traffic traverses a relay (4.9 Mbps, matches vireo-core).
public let vireoMaxRelayBitrateKbps: UInt32 = 4_900

/// Default direct P2P/LAN bitrate ceiling (kbps).
public let vireoDefaultDirectBitrateKbps: UInt32 = 16_000

public enum VireoRelayMode: String, Codable, CaseIterable, Identifiable, Sendable {
    case publicN0 = "public_n0"
    case customWithPublicFallback = "custom_with_fallback"
    case customOnly = "custom_only"
    case disabled = "disabled"

    public var id: String { rawValue }

    public var displayName: String {
        switch self {
        case .publicN0:
            return "Public Relay (iroh n0)"
        case .customWithPublicFallback:
            return "Custom Relay + Public Fallback"
        case .customOnly:
            return "Custom Relay Only"
        case .disabled:
            return "LAN / Direct Only (No Relay)"
        }
    }
}

public enum VireoQualityPreset: String, Codable, CaseIterable, Identifiable, Sendable {
    case smooth
    case balanced
    case original

    public var id: String { rawValue }

    public var displayName: String {
        switch self {
        case .smooth: return "Smooth (720p · 30fps)"
        case .balanced: return "Balanced (1080p · 60fps)"
        case .original: return "Original (Native · 60fps)"
        }
    }

    public var targetFps: Int {
        switch self {
        case .smooth: return 30
        case .balanced: return 60
        case .original: return 60
        }
    }

    public var targetBitrateKbps: UInt32 {
        switch self {
        case .smooth: return 4_000
        case .balanced: return 12_000
        case .original: return 24_000
        }
    }

    public var maxWidth: Int? {
        switch self {
        case .smooth: return 1280
        case .balanced: return 1920
        case .original: return nil
        }
    }

    public var maxHeight: Int? {
        switch self {
        case .smooth: return 720
        case .balanced: return 1080
        case .original: return nil
        }
    }
}

public enum VireoCodecPreference: String, Codable, CaseIterable, Identifiable, Sendable {
    case hevc
    case h264

    public var id: String { rawValue }

    public var displayName: String {
        switch self {
        case .hevc: return "HEVC (H.265)"
        case .h264: return "H.264 (AVC)"
        }
    }

    public var ffiCodec: FfiVideoCodec {
        switch self {
        case .hevc: return .hevc
        case .h264: return .h264
        }
    }
}

public struct VireoSettings: Codable, Equatable, Sendable {
    public var coordUrl: String
    public var relayMode: VireoRelayMode
    public var customRelayUrlsText: String
    public var deviceName: String
    public var qualityPreset: VireoQualityPreset
    public var preferredCodec: VireoCodecPreference
    public var smartCmdCtrlMapping: Bool
    public var autoClipboardSync: Bool

    public init(
        coordUrl: String = "http://127.0.0.1:8787",
        relayMode: VireoRelayMode = .publicN0,
        customRelayUrlsText: String = "",
        deviceName: String = VireoSettings.defaultDeviceName(),
        qualityPreset: VireoQualityPreset = .balanced,
        preferredCodec: VireoCodecPreference = .h264,
        smartCmdCtrlMapping: Bool = false,
        autoClipboardSync: Bool = true
    ) {
        self.coordUrl = coordUrl
        self.relayMode = relayMode
        self.customRelayUrlsText = customRelayUrlsText
        self.deviceName = deviceName
        self.qualityPreset = qualityPreset
        self.preferredCodec = preferredCodec
        self.smartCmdCtrlMapping = smartCmdCtrlMapping
        self.autoClipboardSync = autoClipboardSync
    }

    public static func defaultDeviceName() -> String {
        #if os(macOS)
        return Host.current().localizedName ?? ProcessInfo.processInfo.hostName
        #elseif canImport(UIKit)
        return ProcessInfo.processInfo.hostName
        #else
        return "Vireo-Apple"
        #endif
    }

    public var parsedCustomRelayUrls: [String] {
        customRelayUrlsText
            .split(whereSeparator: { $0 == "," || $0 == "\n" || $0 == " " })
            .map { String($0).trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
    }

    public func toFfiTransportConfig(
        coordOverride: String? = nil,
        relayOverride: String? = nil
    ) -> FfiTransportConfig {
        let trimmedCoord = (coordOverride ?? coordUrl).trimmingCharacters(in: .whitespacesAndNewlines)
        let coordOpt = trimmedCoord.isEmpty ? nil : trimmedCoord

        let relayPref: FfiRelayPreference
        if let relayOverride, !relayOverride.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            relayPref = .customWithPublicFallback(urls: [relayOverride])
        } else {
            switch relayMode {
            case .publicN0:
                relayPref = .publicN0
            case .customOnly:
                let urls = parsedCustomRelayUrls
                relayPref = urls.isEmpty ? .publicN0 : .customOnly(urls: urls)
            case .customWithPublicFallback:
                let urls = parsedCustomRelayUrls
                relayPref = urls.isEmpty ? .publicN0 : .customWithPublicFallback(urls: urls)
            case .disabled:
                relayPref = .disabled
            }
        }

        let name = deviceName.trimmingCharacters(in: .whitespacesAndNewlines)
        return FfiTransportConfig(
            coordUrl: coordOpt,
            relayPreference: relayPref,
            deviceName: name.isEmpty ? Self.defaultDeviceName() : name
        )
    }

    /// Computes effective encoder bitrate (kbps) respecting both negotiated cap and the <=4.9 Mbps relay cap.
    public static func effectiveBitrateKbps(
        requestedKbps: UInt32,
        negotiatedMaxKbps: UInt32,
        path: FfiLinkPath
    ) -> UInt32 {
        let negotiated = negotiatedMaxKbps > 0 ? negotiatedMaxKbps : requestedKbps
        let base = min(requestedKbps, negotiated)
        switch path {
        case .relay:
            return min(base, vireoMaxRelayBitrateKbps)
        case .lanDirect, .p2pDirect:
            return max(500, base)
        }
    }
}

public struct RecentDevice: Codable, Identifiable, Equatable, Sendable {
    public var id: String { codeGrouped }
    public var name: String
    public var codeGrouped: String
    public var lastPath: String
    public var coordUrl: String?
    public var lastConnectedAt: Date

    public init(
        name: String,
        codeGrouped: String,
        lastPath: String,
        coordUrl: String? = nil,
        lastConnectedAt: Date = Date()
    ) {
        self.name = name
        self.codeGrouped = codeGrouped
        self.lastPath = lastPath
        self.coordUrl = coordUrl
        self.lastConnectedAt = lastConnectedAt
    }
}

public enum ConnectionPhase: Equatable, Sendable {
    case idle
    case connecting(step: String)
    case connected
    case stalled(secondsSinceLastFrame: Double)
    case disconnected(reason: String?)
    case error(message: String)

    public var isInSession: Bool {
        switch self {
        case .connecting, .connected, .stalled:
            return true
        case .idle, .disconnected, .error:
            return false
        }
    }
}

public extension FfiLinkPath {
    var shortLabel: String {
        switch self {
        case .lanDirect: return "LAN"
        case .p2pDirect: return "P2P"
        case .relay: return "Relay"
        }
    }

    var indicatorColor: Color {
        switch self {
        case .lanDirect, .p2pDirect:
            return VireoTheme.stateDirect
        case .relay:
            return VireoTheme.stateRelay
        }
    }

    var isRelay: Bool {
        self == .relay
    }
}

public extension FfiVideoCodec {
    var displayName: String {
        switch self {
        case .h264: return "H.264"
        case .hevc: return "HEVC"
        case .av1: return "AV1"
        }
    }
}

/// Formats raw digits into grouped `XXX-XXX-XXX` while typing, preserving `vireo://` URIs verbatim.
public enum DeviceCodeFormatter {
    public static func formatInput(_ raw: String) -> String {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.lowercased().hasPrefix("vireo://") {
            return trimmed
        }
        let digits = trimmed.filter(\.isASCII).filter(\.isNumber)
        let capped = String(digits.prefix(9))
        if capped.count <= 3 {
            return capped
        } else if capped.count <= 6 {
            let idx = capped.index(capped.startIndex, offsetBy: 3)
            return "\(capped[..<idx])-\(capped[idx...])"
        } else {
            let i1 = capped.index(capped.startIndex, offsetBy: 3)
            let i2 = capped.index(capped.startIndex, offsetBy: 6)
            return "\(capped[..<i1])-\(capped[i1..<i2])-\(capped[i2...])"
        }
    }

    public static func buildVireoUri(codeGrouped: String, coordUrl: String?, relayUrl: String? = nil) -> String {
        var components = URLComponents()
        components.scheme = "vireo"
        components.host = "connect"
        components.path = "/\(codeGrouped)"
        var items: [URLQueryItem] = []
        if let coordUrl, !coordUrl.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            items.append(URLQueryItem(name: "coord", value: coordUrl))
        }
        if let relayUrl, !relayUrl.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            items.append(URLQueryItem(name: "relay", value: relayUrl))
        }
        if !items.isEmpty {
            components.queryItems = items
        }
        return components.string ?? "vireo://connect/\(codeGrouped)"
    }
}
