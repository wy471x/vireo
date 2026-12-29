import CoreMedia
import CoreVideo
import Foundation
import VireoFFI
@testable import VireoKit

#if canImport(Testing)
import Testing

@Suite("VireoKit Unit & VideoToolbox Tests")
struct VireoKitSwiftTests {
    @Test("UniFFI device code and vireo:// link helpers")
    func testUniFFIHelpers() throws {
        let grouped = try parseDeviceCode(raw: "482 910 374")
        #expect(grouped == "482-910-374")

        let link = try parseVireoLink(uri: "vireo://connect/482-910-374?coord=http%3A%2F%2F127.0.0.1%3A8787&relay=https%3A%2F%2Frelay.example.com")
        #expect(link.code == "482910374")
        #expect(link.codeGrouped == "482-910-374")
        #expect(link.coordUrl == "http://127.0.0.1:8787")
        #expect(link.relayUrl == "https://relay.example.com")

        let generated = generateDeviceCode()
        #expect(generated.count == 11)
        #expect(try parseDeviceCode(raw: generated) == generated)
    }

    @Test("Device code formatter and URI builder")
    func testDeviceCodeFormatter() throws {
        #expect(DeviceCodeFormatter.formatInput("482910357") == "482-910-357")
        #expect(DeviceCodeFormatter.formatInput("482 910 357") == "482-910-357")
        let built = DeviceCodeFormatter.buildVireoUri(
            codeGrouped: "482-910-357",
            coordUrl: "http://127.0.0.1:8787",
            relayUrl: "https://relay.example.com"
        )
        let reparsed = try parseVireoLink(uri: built)
        #expect(reparsed.codeGrouped == "482-910-357")
        #expect(reparsed.coordUrl == "http://127.0.0.1:8787")
        #expect(reparsed.relayUrl == "https://relay.example.com")
    }

    @Test("Relay bitrate cap enforces <= 4.9 Mbps ceiling")
    func testRelayBitrateCap() {
        #expect(
            VireoSettings.effectiveBitrateKbps(
                requestedKbps: 24_000,
                negotiatedMaxKbps: 80_000,
                path: .relay
            ) == 4_900
        )
        #expect(
            VireoSettings.effectiveBitrateKbps(
                requestedKbps: 12_000,
                negotiatedMaxKbps: 3_000,
                path: .relay
            ) == 3_000
        )
        #expect(
            VireoSettings.effectiveBitrateKbps(
                requestedKbps: 12_000,
                negotiatedMaxKbps: 80_000,
                path: .lanDirect
            ) == 12_000
        )
    }

    @Test("KeyCodeMap bidirectional macOS/HID <-> evdev & Cmd/Ctrl swap")
    func testKeyCodeMap() {
        #expect(VireoKeyCodeMap.evdevScancode(forMacKeyCode: 0x00) == 30)
        #expect(VireoKeyCodeMap.macKeyCode(forEvdevScancode: 30) == 0x00)
        #expect(VireoKeyCodeMap.evdevScancode(forMacKeyCode: 0x37, swapCmdCtrl: false) == VireoKeyCodeMap.evdevLeftMeta)
        #expect(VireoKeyCodeMap.evdevScancode(forMacKeyCode: 0x37, swapCmdCtrl: true) == VireoKeyCodeMap.evdevLeftCtrl)
        #expect(VireoKeyCodeMap.evdevScancode(forMacKeyCode: 0x3B, swapCmdCtrl: true) == VireoKeyCodeMap.evdevLeftMeta)
        #expect(VireoKeyCodeMap.evdevScancode(forHIDUsage: 0x04) == 30)
    }

    @Test("Aspect-fit coordinate projection handles letterbox bars")
    func testAspectFitProjection() {
        let bounds = CGRect(x: 0, y: 0, width: 1920, height: 1200)
        let center = projectAspectFitPoint(
            viewPoint: CGPoint(x: 960, y: 600),
            viewBounds: bounds,
            videoWidth: 1920,
            videoHeight: 1080
        )
        #expect(abs(center.x - 0.5) < 0.001)
        #expect(abs(center.y - 0.5) < 0.001)

        let topLeft = projectAspectFitPoint(
            viewPoint: CGPoint(x: 0, y: 60),
            viewBounds: bounds,
            videoWidth: 1920,
            videoHeight: 1080
        )
        #expect(abs(topLeft.x - 0.0) < 0.001)
        #expect(abs(topLeft.y - 0.0) < 0.001)
    }

    @Test("Annex-B NAL unit parser extracts SPS/PPS/IDR slices")
    func testAnnexBNALParser() {
        let sample = Data([
            0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0x00, 0x1E,
            0x00, 0x00, 0x00, 0x01, 0x68, 0xCE, 0x3C, 0x80,
            0x00, 0x00, 0x01, 0x65, 0x88, 0x84,
        ])
        let nals = VideoToolboxDecoder.extractNALUnits(from: sample)
        #expect(nals.count == 3)
        #expect(nals[0] == Data([0x67, 0x42, 0x00, 0x1E]))
        #expect(nals[1] == Data([0x68, 0xCE, 0x3C, 0x80]))
        #expect(nals[2] == Data([0x65, 0x88, 0x84]))
    }

    #if os(macOS)
    private final class RoundTripCollector: @unchecked Sendable {
        private let lock = NSLock()
        var encodedFrames: [FfiVideoFrame] = []
        var decodedSizes: [(Int, Int)] = []
        var signaled = false

        func recordEncoded(_ frame: FfiVideoFrame) {
            lock.lock()
            encodedFrames.append(frame)
            lock.unlock()
        }

        func recordDecoded(w: Int, h: Int, threshold: Int) -> Bool {
            lock.lock()
            decodedSizes.append((w, h))
            let shouldSignal = !signaled && decodedSizes.count >= threshold
            if shouldSignal { signaled = true }
            lock.unlock()
            return shouldSignal
        }

        func snapshot() -> (encCount: Int, firstEnc: FfiVideoFrame?, decCount: Int, firstDec: (Int, Int)?) {
            lock.lock()
            defer { lock.unlock() }
            return (encodedFrames.count, encodedFrames.first, decodedSizes.count, decodedSizes.first)
        }
    }

    @Test("Hardware VideoToolbox H.264 encode -> Annex-B -> decode round-trip")
    func testVideoToolboxH264RoundTrip() throws {
        try verifyVideoToolboxRoundTrip(codec: .h264)
    }

    @Test("Hardware VideoToolbox HEVC encode -> Annex-B -> decode round-trip")
    func testVideoToolboxHEVCRoundTrip() throws {
        try verifyVideoToolboxRoundTrip(codec: .hevc)
    }

    private func verifyVideoToolboxRoundTrip(codec: FfiVideoCodec) throws {
        let width = 320
        let height = 180
        let sema = DispatchSemaphore(value: 0)
        let collector = RoundTripCollector()

        let decoder = VideoToolboxDecoder(
            onPixelBuffer: { _, _, w, h in
                if collector.recordDecoded(w: w, h: h, threshold: 3) {
                    sema.signal()
                }
            },
            onRequestKeyframe: nil
        )

        let encoder = VideoToolboxEncoder(
            codec: codec,
            fps: 30,
            initialBitrateKbps: 2_000
        ) { frame in
            collector.recordEncoded(frame)
            decoder.decode(frame: frame)
        }

        for i in 0..<5 {
            guard let pb = makeSyntheticNV12(width: width, height: height, luma: UInt8(40 + i * 30)) else {
                Issue.record("Failed to create CVPixelBuffer")
                return
            }
            let pts = CMTime(value: CMTimeValue(i * 33_333), timescale: 1_000_000)
            encoder.encode(pixelBuffer: pb, presentationTimeStamp: pts)
        }
        encoder.flushSync()
        let waitResult = sema.wait(timeout: .now() + 5.0)
        decoder.flushSync()
        encoder.stop()

        #expect(waitResult == .success)
        let snap = collector.snapshot()
        #expect(snap.encCount >= 3)
        #expect(snap.firstEnc?.codec == codec)
        #expect(snap.firstEnc?.isKeyframe == true)
        #expect(snap.decCount >= 3)
        #expect(snap.firstDec?.0 == width)
        #expect(snap.firstDec?.1 == height)
    }

    private func makeSyntheticNV12(width: Int, height: Int, luma: UInt8) -> CVPixelBuffer? {
        var pb: CVPixelBuffer?
        let attrs: [CFString: Any] = [kCVPixelBufferIOSurfacePropertiesKey: [:] as CFDictionary]
        var status = CVPixelBufferCreate(
            kCFAllocatorDefault,
            width,
            height,
            kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
            attrs as CFDictionary,
            &pb
        )
        if status != kCVReturnSuccess || pb == nil {
            status = CVPixelBufferCreate(
                kCFAllocatorDefault,
                width,
                height,
                kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
                nil,
                &pb
            )
        }
        guard status == kCVReturnSuccess, let pb else { return nil }
        CVPixelBufferLockBaseAddress(pb, [])
        defer { CVPixelBufferUnlockBaseAddress(pb, []) }
        if let yBase = CVPixelBufferGetBaseAddressOfPlane(pb, 0) {
            memset(yBase, Int32(luma), CVPixelBufferGetBytesPerRowOfPlane(pb, 0) * CVPixelBufferGetHeightOfPlane(pb, 0))
        }
        if let uvBase = CVPixelBufferGetBaseAddressOfPlane(pb, 1) {
            memset(uvBase, 128, CVPixelBufferGetBytesPerRowOfPlane(pb, 1) * CVPixelBufferGetHeightOfPlane(pb, 1))
        }
        return pb
    }
    #endif
}
#endif
