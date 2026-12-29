import SwiftUI

/// Root view switching smoothly between Zero-Login Home and the Full-Bleed Streaming Canvas.
public struct VireoRootView: View {
    @ObservedObject var sessionManager: VireoSessionManager
    var hostStatusSummary: HomeView.HostStatusBadgeModel?

    public init(
        sessionManager: VireoSessionManager,
        hostStatusSummary: HomeView.HostStatusBadgeModel? = nil
    ) {
        self.sessionManager = sessionManager
        self.hostStatusSummary = hostStatusSummary
    }

    public var body: some View {
        Group {
            if sessionManager.phase.isInSession {
                ControllerCanvasScreen(manager: sessionManager)
            } else {
                HomeView(manager: sessionManager, hostStatusSummary: hostStatusSummary)
            }
        }
        .animation(.easeInOut(duration: 0.16), value: sessionManager.phase.isInSession)
        .preferredColorScheme(.dark)
        .onOpenURL { url in
            sessionManager.handleIncomingURL(url)
        }
    }
}
