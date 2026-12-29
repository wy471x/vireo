import AVFoundation
import CoreMedia
import CoreVideo
import Foundation
import VideoToolbox
import VireoFFI

/// Low-latency hardware H.264 / HEVC decoder powered by `VTDecompressionSession`.
/// Accepts Annex-B (`00 00 00 01` / `00 00 01`) or 4-byte AVCC/HVCC payloads from `FfiVideoFrame`,
/// extracts VPS/SPS/PPS parameter sets dynamically, decodes into `CVPixelBuffer`, and optionally
/// pushes display-ready `CMSampleBuffer`s to an `AVSampleBufferDisplayLayer`.
public final class VideoToolboxDecoder: @unchecked Sendable {
    public typealias PixelBufferHandler = @Sendable (CVPixelBuffer, CMTime, Int, Int) -> Void
    public typealias KeyframeRequestHandler = @Sendable () -> Void

    private let queue = DispatchQueue(label: "dev.vireo.vt.decoder", qos: .userInteractive)
    private var decompressionSession: VTDecompressionSession?
    private var formatDescription: CMVideoFormatDescription?
    private var activeCodec: FfiVideoCodec?

    // Cached parameter sets for H.264 / HEVC
    private var h264Sps: Data?
    private var h264Pps: Data?
    private var hevcVps: Data?
    private var hevcSps: Data?
    private var hevcPps: Data?

    private weak var displayLayer: AVSampleBufferDisplayLayer?
    private var onPixelBuffer: PixelBufferHandler?
    private var onRequestKeyframe: KeyframeRequestHandler?

    private var waitingForKeyframe: Bool = true
    private var lastKeyframeRequestTime: CFAbsoluteTime = 0
    private var decodedFrameCount: UInt64 = 0

    public init(
        onPixelBuffer: PixelBufferHandler? = nil,
        onRequestKeyframe: KeyframeRequestHandler? = nil
    ) {
        self.onPixelBuffer = onPixelBuffer
        self.onRequestKeyframe = onRequestKeyframe
    }

    deinit {
        if let session = decompressionSession {
            VTDecompressionSessionInvalidate(session)
        }
    }

    public func attach(displayLayer: AVSampleBufferDisplayLayer?) {
        queue.async { [weak self] in
            self?.displayLayer = displayLayer
            if let layer = displayLayer {
                DispatchQueue.main.async {
                    layer.flushAndRemoveImage()
                }
            }
        }
    }

    public func setCallbacks(
        onPixelBuffer: PixelBufferHandler?,
        onRequestKeyframe: KeyframeRequestHandler?
    ) {
        queue.async { [weak self] in
            self?.onPixelBuffer = onPixelBuffer
            self?.onRequestKeyframe = onRequestKeyframe
        }
    }

    public func reset() {
        queue.async { [weak self] in
            self?.teardownSessionLocked()
            self?.h264Sps = nil
            self?.h264Pps = nil
            self?.hevcVps = nil
            self?.hevcSps = nil
            self?.hevcPps = nil
            self?.activeCodec = nil
            self?.waitingForKeyframe = true
            self?.decodedFrameCount = 0
            if let layer = self?.displayLayer {
                DispatchQueue.main.async {
                    layer.flushAndRemoveImage()
                }
            }
        }
    }

    /// Synchronously waits for any queued frames to finish decoding (useful for tests & teardown).
    public func flushSync() {
        queue.sync {
            if let session = decompressionSession {
                VTDecompressionSessionWaitForAsynchronousFrames(session)
            }
        }
    }

    /// Feeds an encoded `FfiVideoFrame` (Annex-B or AVCC/HVCC) into `VTDecompressionSession`.
    public func decode(frame: FfiVideoFrame) {
        queue.async { [weak self] in
            self?.decodeLocked(frame: frame)
        }
    }

    // MARK: - Internal Decode Pipeline

    private func decodeLocked(frame: FfiVideoFrame) {
        guard !frame.data.isEmpty else { return }
        guard frame.codec == .h264 || frame.codec == .hevc else {
            // AV1 hardware decode requires OS/silicon support beyond baseline H.264/HEVC
            return
        }

        if activeCodec != frame.codec {
            teardownSessionLocked()
            h264Sps = nil
            h264Pps = nil
            hevcVps = nil
            hevcSps = nil
            hevcPps = nil
            activeCodec = frame.codec
            waitingForKeyframe = true
        }

        let nalUnits = Self.extractNALUnits(from: frame.data)
        guard !nalUnits.isEmpty else { return }

        var formatChanged = false
        var sliceNALs: [Data] = []
        sliceNALs.reserveCapacity(nalUnits.count)
        var containsIDR = frame.isKeyframe

        switch frame.codec {
        case .h264:
            for nal in nalUnits {
                guard let first = nal.first else { continue }
                let nalType = first & 0x1F
                switch nalType {
                case 7: // SPS
                    if h264Sps != nal {
                        h264Sps = nal
                        formatChanged = true
                    }
                case 8: // PPS
                    if h264Pps != nal {
                        h264Pps = nal
                        formatChanged = true
                    }
                case 6, 9: // SEI / AUD — safe to skip
                    continue
                case 5: // IDR slice
                    containsIDR = true
                    sliceNALs.append(nal)
                default:
                    sliceNALs.append(nal)
                }
            }
            if formatChanged || formatDescription == nil {
                if let sps = h264Sps, let pps = h264Pps {
                    recreateH264SessionLocked(sps: sps, pps: pps)
                }
            }

        case .hevc:
            for nal in nalUnits {
                guard let first = nal.first else { continue }
                let nalType = (first >> 1) & 0x3F
                switch nalType {
                case 32: // VPS
                    if hevcVps != nal {
                        hevcVps = nal
                        formatChanged = true
                    }
                case 33: // SPS
                    if hevcSps != nal {
                        hevcSps = nal
                        formatChanged = true
                    }
                case 34: // PPS
                    if hevcPps != nal {
                        hevcPps = nal
                        formatChanged = true
                    }
                case 35, 39, 40: // AUD / SEI
                    continue
                case 19, 20, 21: // IDR_W_RADL / IDR_N_LP / CRA_NUT
                    containsIDR = true
                    sliceNALs.append(nal)
                default:
                    sliceNALs.append(nal)
                }
            }
            if formatChanged || formatDescription == nil {
                if let vps = hevcVps, let sps = hevcSps, let pps = hevcPps {
                    recreateHEVCSessionLocked(vps: vps, sps: sps, pps: pps)
                }
            }

        case .av1:
            return
        }

        guard let session = decompressionSession, let fmt = formatDescription else {
            maybeRequestKeyframeLocked()
            return
        }

        if waitingForKeyframe {
            if containsIDR {
                waitingForKeyframe = false
            } else {
                maybeRequestKeyframeLocked()
                return
            }
        }

        guard !sliceNALs.isEmpty else { return }

        // Convert slice NALUs into 4-byte big-endian AVCC/HVCC length-prefixed payload
        var totalSize = 0
        for nal in sliceNALs {
            totalSize += 4 + nal.count
        }

        var avccData = Data(capacity: totalSize)
        for nal in sliceNALs {
            var lengthBE = UInt32(nal.count).bigEndian
            withUnsafeBytes(of: &lengthBE) { avccData.append(contentsOf: $0) }
            avccData.append(nal)
        }

        var blockBuffer: CMBlockBuffer?
        let createBlockStatus = CMBlockBufferCreateWithMemoryBlock(
            allocator: kCFAllocatorDefault,
            memoryBlock: nil,
            blockLength: avccData.count,
            blockAllocator: kCFAllocatorDefault,
            customBlockSource: nil,
            offsetToData: 0,
            dataLength: avccData.count,
            flags: 0,
            blockBufferOut: &blockBuffer
        )
        guard createBlockStatus == kCMBlockBufferNoErr, let block = blockBuffer else { return }

        let replaceStatus = avccData.withUnsafeBytes { rawBuf -> OSStatus in
            guard let base = rawBuf.baseAddress else { return kCMBlockBufferBadPointerParameterErr }
            return CMBlockBufferReplaceDataBytes(
                with: base,
                blockBuffer: block,
                offsetIntoDestination: 0,
                dataLength: avccData.count
            )
        }
        guard replaceStatus == kCMBlockBufferNoErr else { return }

        let pts = CMTime(value: CMTimeValue(frame.timestampUs), timescale: 1_000_000)
        var timingInfo = CMSampleTimingInfo(
            duration: .invalid,
            presentationTimeStamp: pts,
            decodeTimeStamp: .invalid
        )
        var sampleSize = avccData.count
        var sampleBuffer: CMSampleBuffer?
        let sampleStatus = CMSampleBufferCreateReady(
            allocator: kCFAllocatorDefault,
            dataBuffer: block,
            formatDescription: fmt,
            sampleCount: 1,
            sampleTimingEntryCount: 1,
            sampleTimingArray: &timingInfo,
            sampleSizeEntryCount: 1,
            sampleSizeArray: &sampleSize,
            sampleBufferOut: &sampleBuffer
        )
        guard sampleStatus == noErr, let sbuf = sampleBuffer else { return }

        var infoFlags = VTDecodeInfoFlags()
        let decodeFlags: VTDecodeFrameFlags = [._EnableAsynchronousDecompression]
        let decodeStatus = VTDecompressionSessionDecodeFrame(
            session,
            sampleBuffer: sbuf,
            flags: decodeFlags,
            infoFlagsOut: &infoFlags
        ) { [weak self] status, _, imageBuffer, presentationTimeStamp, _ in
            guard let self else { return }
            guard status == noErr, let pixelBuffer = imageBuffer else {
                self.queue.async {
                    self.waitingForKeyframe = true
                    self.maybeRequestKeyframeLocked()
                }
                return
            }
            self.handleDecodedPixelBuffer(pixelBuffer, pts: presentationTimeStamp)
        }

        if decodeStatus == kVTInvalidSessionErr || decodeStatus == kVTVideoDecoderMalfunctionErr {
            teardownSessionLocked()
            waitingForKeyframe = true
            maybeRequestKeyframeLocked()
        } else if decodeStatus != noErr {
            waitingForKeyframe = true
            maybeRequestKeyframeLocked()
        }
    }

    private func handleDecodedPixelBuffer(_ pixelBuffer: CVPixelBuffer, pts: CMTime) {
        let width = CVPixelBufferGetWidth(pixelBuffer)
        let height = CVPixelBufferGetHeight(pixelBuffer)

        if let layer = displayLayer, let displaySample = Self.makeDisplaySampleBuffer(from: pixelBuffer, pts: pts) {
            DispatchQueue.main.async {
                if layer.status == .failed {
                    layer.flush()
                }
                layer.enqueue(displaySample)
            }
        }

        onPixelBuffer?(pixelBuffer, pts, width, height)
    }

    private func recreateH264SessionLocked(sps: Data, pps: Data) {
        teardownSessionLocked()
        var fmt: CMFormatDescription?
        let status: OSStatus = sps.withUnsafeBytes { spsRaw in
            pps.withUnsafeBytes { ppsRaw in
                guard let spsPtr = spsRaw.bindMemory(to: UInt8.self).baseAddress,
                      let ppsPtr = ppsRaw.bindMemory(to: UInt8.self).baseAddress else {
                    return kCMFormatDescriptionError_InvalidParameter
                }
                let ptrs: [UnsafePointer<UInt8>] = [spsPtr, ppsPtr]
                let sizes: [Int] = [sps.count, pps.count]
                return CMVideoFormatDescriptionCreateFromH264ParameterSets(
                    allocator: kCFAllocatorDefault,
                    parameterSetCount: 2,
                    parameterSetPointers: ptrs,
                    parameterSetSizes: sizes,
                    nalUnitHeaderLength: 4,
                    formatDescriptionOut: &fmt
                )
            }
        }
        guard status == noErr, let fmt else { return }
        createDecompressionSessionLocked(formatDescription: fmt)
    }

    private func recreateHEVCSessionLocked(vps: Data, sps: Data, pps: Data) {
        teardownSessionLocked()
        var fmt: CMFormatDescription?
        let status: OSStatus = vps.withUnsafeBytes { vpsRaw in
            sps.withUnsafeBytes { spsRaw in
                pps.withUnsafeBytes { ppsRaw in
                    guard let vpsPtr = vpsRaw.bindMemory(to: UInt8.self).baseAddress,
                          let spsPtr = spsRaw.bindMemory(to: UInt8.self).baseAddress,
                          let ppsPtr = ppsRaw.bindMemory(to: UInt8.self).baseAddress else {
                        return kCMFormatDescriptionError_InvalidParameter
                    }
                    let ptrs: [UnsafePointer<UInt8>] = [vpsPtr, spsPtr, ppsPtr]
                    let sizes: [Int] = [vps.count, sps.count, pps.count]
                    return CMVideoFormatDescriptionCreateFromHEVCParameterSets(
                        allocator: kCFAllocatorDefault,
                        parameterSetCount: 3,
                        parameterSetPointers: ptrs,
                        parameterSetSizes: sizes,
                        nalUnitHeaderLength: 4,
                        extensions: nil,
                        formatDescriptionOut: &fmt
                    )
                }
            }
        }
        guard status == noErr, let fmt else { return }
        createDecompressionSessionLocked(formatDescription: fmt)
    }

    private func createDecompressionSessionLocked(formatDescription fmt: CMVideoFormatDescription) {
        var decoderSpec: [CFString: Any] = [:]
        #if os(macOS)
        decoderSpec[kVTVideoDecoderSpecification_EnableHardwareAcceleratedVideoDecoder] = kCFBooleanTrue
        #endif

        let imageBufferAttrs: [CFString: Any] = [
            kCVPixelBufferPixelFormatTypeKey: kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
            kCVPixelBufferIOSurfacePropertiesKey: [:] as CFDictionary,
            kCVPixelBufferMetalCompatibilityKey: kCFBooleanTrue as Any,
        ]

        var session: VTDecompressionSession?
        let status = VTDecompressionSessionCreate(
            allocator: kCFAllocatorDefault,
            formatDescription: fmt,
            decoderSpecification: decoderSpec as CFDictionary,
            imageBufferAttributes: imageBufferAttrs as CFDictionary,
            outputCallback: nil,
            decompressionSessionOut: &session
        )

        guard status == noErr, let session else { return }

        VTSessionSetProperty(session, key: kVTDecompressionPropertyKey_RealTime, value: kCFBooleanTrue)
        #if os(macOS)
        VTSessionSetProperty(session, key: kVTDecompressionPropertyKey_ThreadCount, value: 1 as CFNumber)
        #endif

        self.formatDescription = fmt
        self.decompressionSession = session
    }

    private func teardownSessionLocked() {
        if let session = decompressionSession {
            VTDecompressionSessionInvalidate(session)
            decompressionSession = nil
        }
        formatDescription = nil
    }

    private func maybeRequestKeyframeLocked() {
        let now = CFAbsoluteTimeGetCurrent()
        if now - lastKeyframeRequestTime >= 0.5 {
            lastKeyframeRequestTime = now
            onRequestKeyframe?()
        }
    }

    // MARK: - Helpers

    /// Parses either Annex-B (`00 00 00 01` / `00 00 01`) or 4-byte length-prefixed AVCC/HVCC NALUs.
    public static func extractNALUnits(from data: Data) -> [Data] {
        let bytes = [UInt8](data)
        let count = bytes.count
        guard count >= 4 else { return [] }

        // Detect Annex-B start code at beginning of payload
        let isAnnexB = (bytes[0] == 0 && bytes[1] == 0 && bytes[2] == 1)
            || (count >= 4 && bytes[0] == 0 && bytes[1] == 0 && bytes[2] == 0 && bytes[3] == 1)

        if isAnnexB {
            var nals: [Data] = []
            var i = 0
            var nalStart: Int?

            while i < count {
                var startCodeLen = 0
                if i + 3 < count && bytes[i] == 0 && bytes[i + 1] == 0 && bytes[i + 2] == 0 && bytes[i + 3] == 1 {
                    startCodeLen = 4
                } else if i + 2 < count && bytes[i] == 0 && bytes[i + 1] == 0 && bytes[i + 2] == 1 {
                    startCodeLen = 3
                }

                if startCodeLen > 0 {
                    if let start = nalStart, start < i {
                        nals.append(Data(bytes[start..<i]))
                    }
                    i += startCodeLen
                    nalStart = i
                } else {
                    i += 1
                }
            }
            if let start = nalStart, start < count {
                nals.append(Data(bytes[start..<count]))
            }
            return nals
        } else {
            // Length-prefixed (4-byte big-endian) AVCC/HVCC fallback
            var nals: [Data] = []
            var offset = 0
            while offset + 4 <= count {
                let len = (Int(bytes[offset]) << 24)
                    | (Int(bytes[offset + 1]) << 16)
                    | (Int(bytes[offset + 2]) << 8)
                    | Int(bytes[offset + 3])
                offset += 4
                guard len > 0, offset + len <= count else { break }
                nals.append(Data(bytes[offset..<(offset + len)]))
                offset += len
            }
            return nals
        }
    }

    private static func makeDisplaySampleBuffer(from pixelBuffer: CVPixelBuffer, pts: CMTime) -> CMSampleBuffer? {
        var fmt: CMVideoFormatDescription?
        let fmtStatus = CMVideoFormatDescriptionCreateForImageBuffer(
            allocator: kCFAllocatorDefault,
            imageBuffer: pixelBuffer,
            formatDescriptionOut: &fmt
        )
        guard fmtStatus == noErr, let fmt else { return nil }

        var timing = CMSampleTimingInfo(
            duration: .invalid,
            presentationTimeStamp: pts.isValid ? pts : .zero,
            decodeTimeStamp: .invalid
        )
        var sampleBuffer: CMSampleBuffer?
        let status = CMSampleBufferCreateReadyWithImageBuffer(
            allocator: kCFAllocatorDefault,
            imageBuffer: pixelBuffer,
            formatDescription: fmt,
            sampleTiming: &timing,
            sampleBufferOut: &sampleBuffer
        )
        guard status == noErr, let sampleBuffer else { return nil }

        if let attachments = CMSampleBufferGetSampleAttachmentsArray(sampleBuffer, createIfNecessary: true) {
            let dict = unsafeBitCast(CFArrayGetValueAtIndex(attachments, 0), to: CFMutableDictionary.self)
            CFDictionarySetValue(
                dict,
                Unmanaged.passUnretained(kCMSampleAttachmentKey_DisplayImmediately).toOpaque(),
                Unmanaged.passUnretained(kCFBooleanTrue).toOpaque()
            )
        }
        return sampleBuffer
    }
}
