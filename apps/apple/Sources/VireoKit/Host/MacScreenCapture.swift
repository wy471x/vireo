#if os(macOS)
import CoreGraphics
import CoreMedia
import CoreVideo
import Foundation
import ScreenCaptureKit

/// Captures the primary macOS display using `ScreenCaptureKit` for low-latency streaming.
public final class MacScreenCapture: NSObject, @unchecked Sendable {
    public typealias FrameHandler = @Sendable (CVPixelBuffer, CMTime) -> Void
    public typealias ErrorHandler = @Sendable (Error) -> Void

    private let sampleQueue = DispatchQueue(label: "dev.vireo.sck.capture", qos: .userInteractive)
    private var stream: SCStream?
    private var onFrame: FrameHandler?
    private var onError: ErrorHandler?

    public private(set) var capturedDisplayBounds: CGRect = CGDisplayBounds(CGMainDisplayID())

    public func start(
        fps: Int,
        maxWidth: Int?,
        maxHeight: Int?,
        onFrame: @escaping FrameHandler,
        onError: @escaping ErrorHandler
    ) async throws {
        await stop()
        self.onFrame = onFrame
        self.onError = onError

        let shareable = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        guard let display = shareable.displays.first(where: { $0.displayID == CGMainDisplayID() })
            ?? shareable.displays.first else {
            throw NSError(
                domain: "VireoScreenCapture",
                code: -1,
                userInfo: [NSLocalizedDescriptionKey: "No active display available for ScreenCaptureKit"]
            )
        }

        self.capturedDisplayBounds = display.frame

        let filter = SCContentFilter(display: display, excludingWindows: [])
        let config = SCStreamConfiguration()
        config.pixelFormat = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
        config.showsCursor = true
        config.queueDepth = 3
        config.minimumFrameInterval = CMTime(value: 1, timescale: CMTimeScale(max(15, min(fps, 120))))

        let nativeW = Int(display.width)
        let nativeH = Int(display.height)
        let (targetW, targetH) = Self.fitEvenDimensions(
            nativeWidth: nativeW,
            nativeHeight: nativeH,
            maxWidth: maxWidth,
            maxHeight: maxHeight
        )
        config.width = targetW
        config.height = targetH

        let scStream = SCStream(filter: filter, configuration: config, delegate: self)
        try scStream.addStreamOutput(self, type: .screen, sampleHandlerQueue: sampleQueue)
        try await scStream.startCapture()
        self.stream = scStream
    }

    public func stop() async {
        guard let existing = stream else { return }
        stream = nil
        do {
            try await existing.stopCapture()
        } catch {
            // Ignore already-stopped errors during teardown
        }
    }

    public static func fitEvenDimensions(
        nativeWidth: Int,
        nativeHeight: Int,
        maxWidth: Int?,
        maxHeight: Int?
    ) -> (Int, Int) {
        guard nativeWidth > 0, nativeHeight > 0 else { return (1280, 720) }
        var scale = 1.0
        if let maxW = maxWidth, nativeWidth > maxW {
            scale = min(scale, Double(maxW) / Double(nativeWidth))
        }
        if let maxH = maxHeight, nativeHeight > maxH {
            scale = min(scale, Double(maxH) / Double(nativeHeight))
        }
        let w = max(64, (Int((Double(nativeWidth) * scale).rounded()) / 2) * 2)
        let h = max(64, (Int((Double(nativeHeight) * scale).rounded()) / 2) * 2)
        return (w, h)
    }
}

extension MacScreenCapture: SCStreamOutput, SCStreamDelegate {
    public func stream(
        _ stream: SCStream,
        didOutputSampleBuffer sampleBuffer: CMSampleBuffer,
        of type: SCStreamOutputType
    ) {
        guard type == .screen, sampleBuffer.isValid else { return }
        if let attachments = CMSampleBufferGetSampleAttachmentsArray(sampleBuffer, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
           let statusRaw = attachments.first?[.status] as? Int,
           let frameStatus = SCFrameStatus(rawValue: statusRaw),
           frameStatus != .complete {
            return
        }
        guard let pixelBuffer = CMSampleBufferGetImageBuffer(sampleBuffer) else { return }
        let pts = CMSampleBufferGetPresentationTimeStamp(sampleBuffer)
        onFrame?(pixelBuffer, pts)
    }

    public func stream(_ stream: SCStream, didStopWithError error: Error) {
        onError?(error)
    }
}
#endif
