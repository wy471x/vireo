#if os(macOS)
import CoreMedia
import CoreVideo
import Foundation
import VideoToolbox
import VireoFFI

/// Low-latency hardware H.264 / HEVC encoder using `VTCompressionSession` for macOS Host.
/// Outputs Annex-B (`00 00 00 01`) NALUs with SPS/PPS (or VPS/SPS/PPS) prepended on keyframes,
/// and supports dynamic bitrate updates (enforcing `<= 4.9 Mbps` on Relay).
public final class VideoToolboxEncoder: @unchecked Sendable {
    public typealias EncodedFrameHandler = @Sendable (FfiVideoFrame) -> Void

    private let queue = DispatchQueue(label: "dev.vireo.vt.encoder", qos: .userInteractive)
    private var compressionSession: VTCompressionSession?
    private var codec: FfiVideoCodec
    private var width: Int32 = 0
    private var height: Int32 = 0
    private var fps: Int32
    private var targetBitrateKbps: UInt32
    private var frameCounter: UInt64 = 0
    private var forceNextKeyframeFlag: Bool = true
    private var onEncodedFrame: EncodedFrameHandler

    public init(
        codec: FfiVideoCodec = .h264,
        fps: Int = 60,
        initialBitrateKbps: UInt32 = 8_000,
        onEncodedFrame: @escaping EncodedFrameHandler
    ) {
        self.codec = codec
        self.fps = Int32(max(15, min(fps, 120)))
        self.targetBitrateKbps = max(500, initialBitrateKbps)
        self.onEncodedFrame = onEncodedFrame
    }

    deinit {
        if let session = compressionSession {
            VTCompressionSessionInvalidate(session)
        }
    }

    /// Requests an immediate IDR keyframe on the next encoded frame.
    public func forceNextKeyframe() {
        queue.async { [weak self] in
            self?.forceNextKeyframeFlag = true
        }
    }

    /// Dynamically updates target bitrate (e.g., when switching between Relay <=4.9 Mbps and LAN/P2P).
    public func updateBitrate(kbps: UInt32) {
        let clamped = max(500, kbps)
        queue.async { [weak self] in
            guard let self else { return }
            self.targetBitrateKbps = clamped
            if let session = self.compressionSession {
                self.applyBitrateLocked(session: session, kbps: clamped)
            }
        }
    }

    /// Encodes a single `CVPixelBuffer` (from `ScreenCaptureKit` or synthetic test buffer).
    public func encode(pixelBuffer: CVPixelBuffer, presentationTimeStamp: CMTime) {
        queue.async { [weak self] in
            self?.encodeLocked(pixelBuffer: pixelBuffer, pts: presentationTimeStamp)
        }
    }

    /// Flushes any pending frames synchronously (useful for tests and clean teardown).
    public func flushSync() {
        queue.sync {
            if let session = compressionSession {
                VTCompressionSessionCompleteFrames(session, untilPresentationTimeStamp: .invalid)
            }
        }
    }

    public func stop() {
        queue.async { [weak self] in
            self?.teardownLocked()
        }
    }

    // MARK: - Internal Pipeline

    private func encodeLocked(pixelBuffer: CVPixelBuffer, pts: CMTime) {
        let w = Int32(CVPixelBufferGetWidth(pixelBuffer))
        let h = Int32(CVPixelBufferGetHeight(pixelBuffer))
        guard w > 0, h > 0 else { return }

        if compressionSession == nil || w != width || h != height {
            recreateSessionLocked(width: w, height: h)
        }
        guard let session = compressionSession else { return }

        var frameProps: CFDictionary?
        if forceNextKeyframeFlag {
            forceNextKeyframeFlag = false
            frameProps = [kVTEncodeFrameOptionKey_ForceKeyFrame: kCFBooleanTrue as Any] as CFDictionary
        }

        let validPts: CMTime
        if pts.isValid && pts.timescale > 0 {
            validPts = pts
        } else {
            let us = Int64(CFAbsoluteTimeGetCurrent() * 1_000_000)
            validPts = CMTime(value: us, timescale: 1_000_000)
        }
        let duration = CMTime(value: 1, timescale: fps)

        var infoFlags = VTEncodeInfoFlags()
        let status = VTCompressionSessionEncodeFrame(
            session,
            imageBuffer: pixelBuffer,
            presentationTimeStamp: validPts,
            duration: duration,
            frameProperties: frameProps,
            infoFlagsOut: &infoFlags
        ) { [weak self] status, _, sampleBuffer in
            guard let self, status == noErr, let sampleBuffer else { return }
            self.handleEncodedSampleBuffer(sampleBuffer)
        }

        if status == kVTInvalidSessionErr {
            teardownLocked()
            forceNextKeyframeFlag = true
        }
    }

    private func recreateSessionLocked(width: Int32, height: Int32) {
        teardownLocked()
        self.width = width
        self.height = height

        let codecType: CMVideoCodecType = (codec == .hevc) ? kCMVideoCodecType_HEVC : kCMVideoCodecType_H264
        var encoderSpec: [CFString: Any] = [
            kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder: kCFBooleanTrue as Any,
        ]
        if #available(macOS 11.3, *) {
            encoderSpec[kVTVideoEncoderSpecification_EnableLowLatencyRateControl] = kCFBooleanTrue as Any
        }

        var session: VTCompressionSession?
        let status = VTCompressionSessionCreate(
            allocator: kCFAllocatorDefault,
            width: width,
            height: height,
            codecType: codecType,
            encoderSpecification: encoderSpec as CFDictionary,
            imageBufferAttributes: nil,
            compressedDataAllocator: nil,
            outputCallback: nil,
            refcon: nil,
            compressionSessionOut: &session
        )

        guard status == noErr, let session else { return }

        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_RealTime, value: kCFBooleanTrue)
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_AllowFrameReordering, value: kCFBooleanFalse)
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_ExpectedFrameRate, value: NSNumber(value: fps))
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_MaxKeyFrameInterval, value: NSNumber(value: fps * 2))
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_MaxKeyFrameIntervalDuration, value: NSNumber(value: 2.0))

        if codec == .h264 {
            VTSessionSetProperty(
                session,
                key: kVTCompressionPropertyKey_ProfileLevel,
                value: kVTProfileLevel_H264_High_AutoLevel
            )
            VTSessionSetProperty(
                session,
                key: kVTCompressionPropertyKey_H264EntropyMode,
                value: kVTH264EntropyMode_CABAC
            )
        } else if codec == .hevc {
            VTSessionSetProperty(
                session,
                key: kVTCompressionPropertyKey_ProfileLevel,
                value: kVTProfileLevel_HEVC_Main_AutoLevel
            )
        }

        applyBitrateLocked(session: session, kbps: targetBitrateKbps)
        VTCompressionSessionPrepareToEncodeFrames(session)

        self.compressionSession = session
        self.forceNextKeyframeFlag = true
    }

    private func applyBitrateLocked(session: VTCompressionSession, kbps: UInt32) {
        let bitsPerSecond = Int(kbps) * 1_000
        VTSessionSetProperty(
            session,
            key: kVTCompressionPropertyKey_AverageBitRate,
            value: NSNumber(value: bitsPerSecond)
        )
        // Peak bytes/sec ceiling (1.25x average) keeps Relay bursts under ceiling
        let bytesPerSecond = max(64_000, Int(Double(bitsPerSecond) * 1.25 / 8.0))
        let limits: [NSNumber] = [NSNumber(value: bytesPerSecond), NSNumber(value: 1.0)]
        VTSessionSetProperty(
            session,
            key: kVTCompressionPropertyKey_DataRateLimits,
            value: limits as CFArray
        )
    }

    private func teardownLocked() {
        if let session = compressionSession {
            VTCompressionSessionInvalidate(session)
            compressionSession = nil
        }
    }

    private func handleEncodedSampleBuffer(_ sampleBuffer: CMSampleBuffer) {
        guard CMSampleBufferDataIsReady(sampleBuffer),
              let dataBuffer = CMSampleBufferGetDataBuffer(sampleBuffer) else {
            return
        }

        let isKeyframe = Self.isSampleBufferKeyframe(sampleBuffer)
        var annexB = Data()
        let startCode: [UInt8] = [0x00, 0x00, 0x00, 0x01]

        // Prepend VPS/SPS/PPS on keyframes so any Vireo controller (Apple/Linux/Web) can initialize decoding immediately
        if isKeyframe, let fmt = CMSampleBufferGetFormatDescription(sampleBuffer) {
            if codec == .h264 {
                appendH264ParameterSets(from: fmt, into: &annexB, startCode: startCode)
            } else if codec == .hevc {
                appendHEVCParameterSets(from: fmt, into: &annexB, startCode: startCode)
            }
        }

        var totalLength: Int = 0
        var dataPointer: UnsafeMutablePointer<Int8>?
        let ptrStatus = CMBlockBufferGetDataPointer(
            dataBuffer,
            atOffset: 0,
            lengthAtOffsetOut: nil,
            totalLengthOut: &totalLength,
            dataPointerOut: &dataPointer
        )
        guard ptrStatus == kCMBlockBufferNoErr, let ptr = dataPointer, totalLength > 4 else {
            return
        }

        // Convert 4-byte length-prefixed AVCC/HVCC NALUs to Annex-B
        let rawBytes = UnsafeRawPointer(ptr).assumingMemoryBound(to: UInt8.self)
        var offset = 0
        while offset + 4 <= totalLength {
            let nalLen = (Int(rawBytes[offset]) << 24)
                | (Int(rawBytes[offset + 1]) << 16)
                | (Int(rawBytes[offset + 2]) << 8)
                | Int(rawBytes[offset + 3])
            offset += 4
            guard nalLen > 0, offset + nalLen <= totalLength else { break }
            annexB.append(contentsOf: startCode)
            annexB.append(rawBytes.advanced(by: offset), count: nalLen)
            offset += nalLen
        }

        guard !annexB.isEmpty else { return }

        let pts = CMSampleBufferGetPresentationTimeStamp(sampleBuffer)
        let timestampUs: UInt64
        if pts.isValid && pts.timescale > 0 {
            let scaled = CMTimeConvertScale(pts, timescale: 1_000_000, method: .default)
            timestampUs = UInt64(max(0, scaled.value))
        } else {
            timestampUs = UInt64(CFAbsoluteTimeGetCurrent() * 1_000_000)
        }

        frameCounter &+= 1
        let frame = FfiVideoFrame(
            frameId: frameCounter,
            timestampUs: timestampUs,
            codec: codec,
            width: UInt32(max(0, width)),
            height: UInt32(max(0, height)),
            isKeyframe: isKeyframe,
            data: annexB
        )
        onEncodedFrame(frame)
    }

    private func appendH264ParameterSets(
        from fmt: CMFormatDescription,
        into output: inout Data,
        startCode: [UInt8]
    ) {
        var count = 0
        CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
            fmt,
            parameterSetIndex: 0,
            parameterSetPointerOut: nil,
            parameterSetSizeOut: nil,
            parameterSetCountOut: &count,
            nalUnitHeaderLengthOut: nil
        )
        for idx in 0..<count {
            var ptr: UnsafePointer<UInt8>?
            var size: Int = 0
            let status = CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
                fmt,
                parameterSetIndex: idx,
                parameterSetPointerOut: &ptr,
                parameterSetSizeOut: &size,
                parameterSetCountOut: nil,
                nalUnitHeaderLengthOut: nil
            )
            if status == noErr, let ptr, size > 0 {
                output.append(contentsOf: startCode)
                output.append(ptr, count: size)
            }
        }
    }

    private func appendHEVCParameterSets(
        from fmt: CMFormatDescription,
        into output: inout Data,
        startCode: [UInt8]
    ) {
        var count = 0
        CMVideoFormatDescriptionGetHEVCParameterSetAtIndex(
            fmt,
            parameterSetIndex: 0,
            parameterSetPointerOut: nil,
            parameterSetSizeOut: nil,
            parameterSetCountOut: &count,
            nalUnitHeaderLengthOut: nil
        )
        for idx in 0..<count {
            var ptr: UnsafePointer<UInt8>?
            var size: Int = 0
            let status = CMVideoFormatDescriptionGetHEVCParameterSetAtIndex(
                fmt,
                parameterSetIndex: idx,
                parameterSetPointerOut: &ptr,
                parameterSetSizeOut: &size,
                parameterSetCountOut: nil,
                nalUnitHeaderLengthOut: nil
            )
            if status == noErr, let ptr, size > 0 {
                output.append(contentsOf: startCode)
                output.append(ptr, count: size)
            }
        }
    }

    private static func isSampleBufferKeyframe(_ sampleBuffer: CMSampleBuffer) -> Bool {
        guard let attachments = CMSampleBufferGetSampleAttachmentsArray(sampleBuffer, createIfNecessary: false),
              CFArrayGetCount(attachments) > 0 else {
            return true
        }
        let dict = unsafeBitCast(CFArrayGetValueAtIndex(attachments, 0), to: CFDictionary.self)
        let notSyncKey = Unmanaged.passUnretained(kCMSampleAttachmentKey_NotSync).toOpaque()
        if let rawVal = CFDictionaryGetValue(dict, notSyncKey) {
            let boolVal = unsafeBitCast(rawVal, to: CFBoolean.self)
            return !CFBooleanGetValue(boolVal)
        }
        return true
    }
}
#endif
