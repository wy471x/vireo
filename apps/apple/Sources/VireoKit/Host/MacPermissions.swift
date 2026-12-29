#if os(macOS)
import AppKit
import ApplicationServices
import CoreGraphics
import Foundation

/// Checks and requests macOS Screen Recording and Accessibility permissions required by Vireo Host.
public enum MacHostPermissions {
    public struct Status: Equatable, Sendable {
        public let screenRecordingGranted: Bool
        public let accessibilityGranted: Bool

        public init(screenRecordingGranted: Bool, accessibilityGranted: Bool) {
            self.screenRecordingGranted = screenRecordingGranted
            self.accessibilityGranted = accessibilityGranted
        }

        public var isFullyReady: Bool {
            screenRecordingGranted && accessibilityGranted
        }
    }

    public static func currentStatus() -> Status {
        Status(
            screenRecordingGranted: CGPreflightScreenCaptureAccess(),
            accessibilityGranted: AXIsProcessTrusted()
        )
    }

    @discardableResult
    public static func requestScreenRecordingAccess() -> Bool {
        CGRequestScreenCaptureAccess()
    }

    @discardableResult
    public static func requestAccessibilityAccess() -> Bool {
        let key = kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String
        let options = [key: true] as CFDictionary
        return AXIsProcessTrustedWithOptions(options)
    }

    public static func openScreenRecordingSettings() {
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture") {
            NSWorkspace.shared.open(url)
        }
    }

    public static func openAccessibilitySettings() {
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility") {
            NSWorkspace.shared.open(url)
        }
    }
}
#endif
