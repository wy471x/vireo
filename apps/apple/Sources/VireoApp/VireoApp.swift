import SwiftUI
import VireoKit

#if os(macOS)
import AppKit
#endif

@main
struct VireoApp: App {
    @StateObject private var sessionManager = VireoSessionManager()

    #if os(macOS)
    @StateObject private var hostManager: MacHostManager
    @Environment(\.openWindow) private var openWindow

    init() {
        let session = VireoSessionManager()
        _sessionManager = StateObject(wrappedValue: session)
        _hostManager = StateObject(wrappedValue: MacHostManager(settingsProvider: { [weak session] in
            session?.settings ?? VireoSettings()
        }))
    }
    #endif

    var body: some Scene {
        WindowGroup("Vireo", id: "controller") {
            #if os(macOS)
            VireoRootView(
                sessionManager: sessionManager,
                hostStatusSummary: HomeView.HostStatusBadgeModel(
                    isRunning: hostManager.isRunning,
                    isActiveClient: hostManager.activeClientName != nil,
                    codeGrouped: hostManager.deviceCodeGrouped
                )
            )
            .frame(minWidth: 640, minHeight: 440)
            #else
            VireoRootView(sessionManager: sessionManager)
            #endif
        }
        #if os(macOS)
        .defaultSize(width: 860, height: 560)
        .windowStyle(.hiddenTitleBar)
        #endif

        #if os(macOS)
        MenuBarExtra {
            HostMenuBarPopover(hostManager: hostManager) {
                NSApplication.shared.activate(ignoringOtherApps: true)
                openWindow(id: "controller")
            }
        } label: {
            Image(systemName: menuBarIconName)
                .symbolRenderingMode(.palette)
                .foregroundStyle(menuBarTintColor, .primary)
        }
        .menuBarExtraStyle(.window)
        #endif
    }

    #if os(macOS)
    private var menuBarIconName: String {
        if hostManager.activeClientName != nil {
            return "dot.radiowaves.left.and.right"
        }
        return hostManager.isRunning ? "display" : "display.trianglebadge.exclamationmark"
    }

    private var menuBarTintColor: Color {
        if hostManager.activeClientName != nil { return VireoTheme.stateDanger }
        if hostManager.isRunning { return VireoTheme.stateDirect }
        return VireoTheme.textSecondary
    }
    #endif
}
