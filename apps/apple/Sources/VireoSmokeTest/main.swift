import CoreMedia
import CoreVideo
import Foundation
@preconcurrency import VireoFFI
import VireoKit

/// End-to-end smoke test exercising:
/// 1. UniFFI helpers & KeyCodeMap & Relay bitrate cap policy
/// 2. Hardware VideoToolbox H.264 & HEVC encode -> Annex-B -> decode round-trip
/// 3. Optional live Swift VireoHostServer <-> VireoClientSession loopback when `--coord <url>` is passed
func fail(_ msg: String) -> Never {
    fputs("FAIL: \(msg)\n", stderr)
    exit(1)
}

func check(_ cond: Bool, _ msg: String) {
    if !cond { fail(msg) }
}

#if os(macOS)
final class FrameCounterBox: @unchecked Sendable {
    private let lock = NSLock()
    var encodedCount = 0
    var decodedCount = 0
    var signaled = false

    func recordEncoded() {
        lock.lock()
        encodedCount += 1
        lock.unlock()
    }

    func recordDecoded(threshold: Int) -> Bool {
        lock.lock()
        decodedCount += 1
        let shouldSignal = !signaled && decodedCount >= threshold
        if shouldSignal { signaled = true }
        lock.unlock()
        return shouldSignal
    }

    func snapshot() -> (encoded: Int, decoded: Int) {
        lock.lock()
        defer { lock.unlock() }
        return (encodedCount, decodedCount)
    }
}

final class HostSessionBox: @unchecked Sendable {
    private let lock = NSLock()
    var session: VireoHostSession?

    func set(_ s: VireoHostSession) {
        lock.lock()
        session = s
        lock.unlock()
    }

    func disconnect(reason: String) {
        lock.lock()
        let s = session
        session = nil
        lock.unlock()
        s?.disconnect(reason: reason)
    }
}

func makeSyntheticNV12(width: Int, height: Int, luma: UInt8) -> CVPixelBuffer {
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
    guard status == kCVReturnSuccess, let pb else {
        fail("CVPixelBufferCreate failed: \(status)")
    }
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

func testVideoToolboxRoundTrip(codec: FfiVideoCodec) {
    let width = 320
    let height = 180
    let sema = DispatchSemaphore(value: 0)
    let counter = FrameCounterBox()

    let decoder = VideoToolboxDecoder(
        onPixelBuffer: { _, _, w, h in
            check(w == width && h == height, "Decoded dimensions mismatch: \(w)x\(h)")
            if counter.recordDecoded(threshold: 3) {
                sema.signal()
            }
        },
        onRequestKeyframe: nil
    )

    let encoder = VideoToolboxEncoder(codec: codec, fps: 30, initialBitrateKbps: 2_000) { frame in
        counter.recordEncoded()
        decoder.decode(frame: frame)
    }

    for i in 0..<5 {
        let pb = makeSyntheticNV12(width: width, height: height, luma: UInt8(40 + i * 35))
        encoder.encode(pixelBuffer: pb, presentationTimeStamp: CMTime(value: CMTimeValue(i * 33_333), timescale: 1_000_000))
    }
    encoder.flushSync()
    let waited = sema.wait(timeout: .now() + 5.0)
    decoder.flushSync()
    encoder.stop()

    check(waited == .success, "Timed out waiting for \(codec.displayName) decoded frames")
    let counts = counter.snapshot()
    print("  [OK] Hardware VideoToolbox \(codec.displayName): encoded \(counts.encoded) -> decoded \(counts.decoded) frames (\(width)x\(height))")
}

final class SmokeDelegate: VireoSessionDelegate, @unchecked Sendable {
    let onFrame: @Sendable (FfiVideoFrame) -> Void
    let onControl: @Sendable (FfiControlEvent) -> Void
    let onStats: @Sendable (FfiLinkStats) -> Void

    init(
        onFrame: @escaping @Sendable (FfiVideoFrame) -> Void = { _ in },
        onControl: @escaping @Sendable (FfiControlEvent) -> Void = { _ in },
        onStats: @escaping @Sendable (FfiLinkStats) -> Void = { _ in }
    ) {
        self.onFrame = onFrame
        self.onControl = onControl
        self.onStats = onStats
    }

    func onVideoFrame(frame: FfiVideoFrame) { onFrame(frame) }
    func onControlEvent(event: FfiControlEvent) { onControl(event) }
    func onLinkStats(stats: FfiLinkStats) { onStats(stats) }
    func onDisconnected(reason: String) {}
}

func testLiveLoopback(coordUrl: String) throws {
    let hostCfg = FfiTransportConfig(
        coordUrl: coordUrl,
        relayPreference: .disabled,
        deviceName: "MacHost-Smoke"
    )
    let host = try VireoHostServer.start(config: hostCfg, preferredCode: "555-666-777")
    check(host.deviceCodeGrouped() == "555-666-777", "Unexpected host code: \(host.deviceCodeGrouped())")

    let inputSema = DispatchSemaphore(value: 0)
    let clipSema = DispatchSemaphore(value: 0)
    let frameSema = DispatchSemaphore(value: 0)

    let hostDelegate = SmokeDelegate(onControl: { ev in
        switch ev {
        case .input(let inp):
            if case .mouseMoveAbs = inp { inputSema.signal() }
        case .clipboard(let text):
            if text == "vireo-m2-smoke" { clipSema.signal() }
        default:
            break
        }
    })

    let hostGroup = DispatchGroup()
    hostGroup.enter()
    let hostSessionBox = HostSessionBox()
    DispatchQueue.global(qos: .userInitiated).async {
        defer { hostGroup.leave() }
        do {
            let sess = try host.acceptSession(expectedPin: "9876", delegate: hostDelegate)
            hostSessionBox.set(sess)

            let encoder = VideoToolboxEncoder(codec: .h264, fps: 30, initialBitrateKbps: 2_000) { frame in
                _ = try? sess.sendVideoFrame(frame: frame)
            }
            for i in 0..<4 {
                let pb = makeSyntheticNV12(width: 320, height: 180, luma: UInt8(60 + i * 30))
                encoder.encode(pixelBuffer: pb, presentationTimeStamp: CMTime(value: CMTimeValue(i * 33_333), timescale: 1_000_000))
                usleep(15_000)
            }
            encoder.flushSync()
            encoder.stop()
        } catch {
            fail("Host acceptSession failed: \(error)")
        }
    }

    usleep(100_000)

    let decoder = VideoToolboxDecoder(
        onPixelBuffer: { _, _, w, h in
            if w == 320 && h == 180 {
                frameSema.signal()
            }
        },
        onRequestKeyframe: nil
    )

    let clientDelegate = SmokeDelegate(onFrame: { frame in
        decoder.decode(frame: frame)
    })

    let clientCfg = FfiTransportConfig(
        coordUrl: coordUrl,
        relayPreference: .disabled,
        deviceName: "AppleController-Smoke"
    )
    let client = try VireoClientSession.connect(
        config: clientCfg,
        codeOrUri: "555-666-777",
        pin: "9876",
        delegate: clientDelegate
    )
    check(client.peerName() == "MacHost-Smoke", "Unexpected peer name: \(client.peerName())")

    try client.sendInput(event: .mouseMoveAbs(x: 0.42, y: 0.75))
    try client.sendClipboard(text: "vireo-m2-smoke")

    check(frameSema.wait(timeout: .now() + 5.0) == .success, "Client did not decode hardware H.264 frame over iroh QUIC datagrams")
    check(inputSema.wait(timeout: .now() + 3.0) == .success, "Host did not receive MouseMoveAbs input event")
    check(clipSema.wait(timeout: .now() + 3.0) == .success, "Host did not receive Clipboard sync event")

    let stats = client.currentLinkStats()
    print("  [OK] Live Swift E2E (VireoHostServer + VTCompression -> iroh QUIC -> VireoClientSession + VTDecompression): path=\(stats.path.shortLabel) rtt=\(stats.rttMs)ms")

    client.disconnect(reason: "smoke_done")
    hostGroup.wait()
    hostSessionBox.disconnect(reason: "smoke_done")
    host.shutdown()
}
#endif

do {
    print("==> Running Vireo Apple M2 Smoke Suite...")
    check(try parseDeviceCode(raw: "482 910 374") == "482-910-374", "parseDeviceCode failed")
    let link = try parseVireoLink(uri: "vireo://connect/482-910-374?coord=http%3A%2F%2F127.0.0.1%3A8787")
    check(link.code == "482910374" && link.coordUrl == "http://127.0.0.1:8787", "parseVireoLink failed")
    check(VireoSettings.effectiveBitrateKbps(requestedKbps: 24_000, negotiatedMaxKbps: 80_000, path: .relay) == 4_900, "Relay cap check failed")
    check(VireoKeyCodeMap.evdevScancode(forMacKeyCode: 0x00) == 30, "KeyCodeMap failed")
    print("  [OK] UniFFI helpers, Relay <=4.9Mbps policy, KeyCodeMap")

    #if os(macOS)
    testVideoToolboxRoundTrip(codec: .h264)
    testVideoToolboxRoundTrip(codec: .hevc)

    if let idx = CommandLine.arguments.firstIndex(of: "--coord"), idx + 1 < CommandLine.arguments.count {
        try testLiveLoopback(coordUrl: CommandLine.arguments[idx + 1])
    }
    #endif

    print("==> ALL VIREO APPLE M2 SMOKE CHECKS PASSED!")
} catch {
    fail("Unhandled error: \(error)")
}
