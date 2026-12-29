import AVFoundation
import QuartzCore
import SwiftUI
import VireoFFI

/// Projects a point in view coordinates into normalized `[0.0, 1.0]` remote desktop coordinates,
/// accounting for `.resizeAspect` letterboxing / pillarboxing.
public func projectAspectFitPoint(
    viewPoint: CGPoint,
    viewBounds: CGRect,
    videoWidth: Int,
    videoHeight: Int
) -> (x: Float, y: Float) {
    guard viewBounds.width > 0, viewBounds.height > 0 else {
        return (0.5, 0.5)
    }
    let contentRect: CGRect
    if videoWidth > 0 && videoHeight > 0 {
        let videoAspect = CGFloat(videoWidth) / CGFloat(videoHeight)
        let viewAspect = viewBounds.width / viewBounds.height
        if videoAspect > viewAspect {
            let drawHeight = viewBounds.width / videoAspect
            let yOffset = (viewBounds.height - drawHeight) * 0.5
            contentRect = CGRect(x: 0, y: yOffset, width: viewBounds.width, height: drawHeight)
        } else {
            let drawWidth = viewBounds.height * videoAspect
            let xOffset = (viewBounds.width - drawWidth) * 0.5
            contentRect = CGRect(x: xOffset, y: 0, width: drawWidth, height: viewBounds.height)
        }
    } else {
        contentRect = viewBounds
    }

    let nx = ((viewPoint.x - contentRect.minX) / max(contentRect.width, 1)).clamped(to: 0...1)
    let ny = ((viewPoint.y - contentRect.minY) / max(contentRect.height, 1)).clamped(to: 0...1)
    return (Float(nx), Float(ny))
}

private extension Comparable {
    func clamped(to range: ClosedRange<Self>) -> Self {
        min(max(self, range.lowerBound), range.upperBound)
    }
}

// MARK: - macOS Video Canvas (AVSampleBufferDisplayLayer + NSView Input Forwarding)

#if os(macOS)
import AppKit

public struct VideoCanvasView: NSViewRepresentable {
    @ObservedObject var manager: VireoSessionManager
    var onTopEdgeHover: () -> Void

    public init(manager: VireoSessionManager, onTopEdgeHover: @escaping () -> Void) {
        self.manager = manager
        self.onTopEdgeHover = onTopEdgeHover
    }

    public func makeNSView(context: Context) -> MacVideoCanvasNSView {
        let view = MacVideoCanvasNSView()
        view.attach(to: manager, onTopEdgeHover: onTopEdgeHover)
        return view
    }

    public func updateNSView(_ nsView: MacVideoCanvasNSView, context: Context) {
        nsView.update(
            videoWidth: manager.videoWidth,
            videoHeight: manager.videoHeight,
            swapCmdCtrl: manager.settings.smartCmdCtrlMapping,
            isGrabbed: manager.isInputGrabbed
        )
    }

    public static func dismantleNSView(_ nsView: MacVideoCanvasNSView, coordinator: ()) {
        nsView.detach()
    }
}

public final class MacVideoCanvasNSView: NSView {
    private let displayLayer = AVSampleBufferDisplayLayer()
    private weak var manager: VireoSessionManager?
    private var onTopEdgeHover: (() -> Void)?

    private var videoWidth: Int = 0
    private var videoHeight: Int = 0
    private var swapCmdCtrl: Bool = false
    private var isGrabbed: Bool = false
    private var trackingArea: NSTrackingArea?

    private var lastModifierFlags: NSEvent.ModifierFlags = []
    private var lastRightCtrlTapTime: CFAbsoluteTime = 0

    public override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        setupLayer()
    }

    required init?(coder: NSCoder) {
        super.init(coder: coder)
        setupLayer()
    }

    private func setupLayer() {
        wantsLayer = true
        layer?.backgroundColor = NSColor(red: 9.0 / 255.0, green: 11.0 / 255.0, blue: 14.0 / 255.0, alpha: 1.0).cgColor
        displayLayer.videoGravity = .resizeAspect
        displayLayer.backgroundColor = layer?.backgroundColor
        displayLayer.frame = bounds
        layer?.addSublayer(displayLayer)
    }

    func attach(to manager: VireoSessionManager, onTopEdgeHover: @escaping () -> Void) {
        self.manager = manager
        self.onTopEdgeHover = onTopEdgeHover
        manager.decoder.attach(displayLayer: displayLayer)
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.window?.makeFirstResponder(self)
        }
    }

    func detach() {
        manager?.decoder.attach(displayLayer: nil)
        manager = nil
    }

    func update(videoWidth: Int, videoHeight: Int, swapCmdCtrl: Bool, isGrabbed: Bool) {
        self.videoWidth = videoWidth
        self.videoHeight = videoHeight
        self.swapCmdCtrl = swapCmdCtrl
        if isGrabbed && !self.isGrabbed {
            window?.makeFirstResponder(self)
        }
        self.isGrabbed = isGrabbed
    }

    public override var acceptsFirstResponder: Bool { true }

    public override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        displayLayer.frame = bounds
        CATransaction.commit()
    }

    public override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let existing = trackingArea {
            removeTrackingArea(existing)
        }
        let area = NSTrackingArea(
            rect: bounds,
            options: [.mouseMoved, .activeInKeyWindow, .inVisibleRect],
            owner: self,
            userInfo: nil
        )
        addTrackingArea(area)
        trackingArea = area
    }

    // MARK: - Pointer Events

    private func sendPointerPosition(for event: NSEvent) {
        let local = convert(event.locationInWindow, from: nil)
        // NSView origin is bottom-left; flip Y to top-left for remote desktop coordinates
        let topLeftPoint = CGPoint(x: local.x, y: bounds.height - local.y)
        if topLeftPoint.y <= 28 {
            onTopEdgeHover?()
        }
        let norm = projectAspectFitPoint(
            viewPoint: topLeftPoint,
            viewBounds: bounds,
            videoWidth: videoWidth,
            videoHeight: videoHeight
        )
        manager?.sendInput(.mouseMoveAbs(x: norm.x, y: norm.y))
    }

    public override func mouseMoved(with event: NSEvent) {
        sendPointerPosition(for: event)
    }

    public override func mouseDragged(with event: NSEvent) {
        sendPointerPosition(for: event)
    }

    public override func rightMouseDragged(with event: NSEvent) {
        sendPointerPosition(for: event)
    }

    public override func otherMouseDragged(with event: NSEvent) {
        sendPointerPosition(for: event)
    }

    public override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        sendPointerPosition(for: event)
        manager?.sendInput(.mouseButton(button: 1, pressed: true))
    }

    public override func mouseUp(with event: NSEvent) {
        sendPointerPosition(for: event)
        manager?.sendInput(.mouseButton(button: 1, pressed: false))
    }

    public override func rightMouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        sendPointerPosition(for: event)
        manager?.sendInput(.mouseButton(button: 3, pressed: true))
    }

    public override func rightMouseUp(with event: NSEvent) {
        sendPointerPosition(for: event)
        manager?.sendInput(.mouseButton(button: 3, pressed: false))
    }

    public override func otherMouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        sendPointerPosition(for: event)
        manager?.sendInput(.mouseButton(button: mapOtherMouseButton(event.buttonNumber), pressed: true))
    }

    public override func otherMouseUp(with event: NSEvent) {
        sendPointerPosition(for: event)
        manager?.sendInput(.mouseButton(button: mapOtherMouseButton(event.buttonNumber), pressed: false))
    }

    private func mapOtherMouseButton(_ buttonNumber: Int) -> UInt8 {
        switch buttonNumber {
        case 2: return 2 // Middle
        case 3: return 4 // Side / Back
        case 4: return 5 // Extra / Forward
        default: return 1
        }
    }

    public override func scrollWheel(with event: NSEvent) {
        let scale: CGFloat = event.hasPreciseScrollingDeltas ? 0.25 : 1.0
        let dx = Int32((event.scrollingDeltaX * scale).rounded())
        let dy = Int32((event.scrollingDeltaY * scale).rounded())
        if dx != 0 || dy != 0 {
            manager?.sendInput(.mouseWheel(dx: dx, dy: dy))
        }
    }

    // MARK: - Keyboard Events

    public override func keyDown(with event: NSEvent) {
        if let scancode = VireoKeyCodeMap.evdevScancode(forMacKeyCode: event.keyCode, swapCmdCtrl: swapCmdCtrl) {
            manager?.sendInput(.key(scancode: scancode, pressed: true))
        }
    }

    public override func keyUp(with event: NSEvent) {
        if let scancode = VireoKeyCodeMap.evdevScancode(forMacKeyCode: event.keyCode, swapCmdCtrl: swapCmdCtrl) {
            manager?.sendInput(.key(scancode: scancode, pressed: false))
        }
    }

    public override func flagsChanged(with event: NSEvent) {
        let keyCode = event.keyCode
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)

        // Double-tap Right Control releases input grab (aligned with M1/M2 spec)
        if keyCode == 0x3E && flags.contains(.control) && !lastModifierFlags.contains(.control) {
            let now = CFAbsoluteTimeGetCurrent()
            if now - lastRightCtrlTapTime <= 0.4 {
                lastRightCtrlTapTime = 0
                if let manager, manager.isInputGrabbed {
                    manager.isInputGrabbed = false
                    manager.showToast("Released keyboard grab (Right Ctrl ×2)")
                    lastModifierFlags = flags
                    return
                }
            } else {
                lastRightCtrlTapTime = now
            }
        }

        let isPressed = Self.isModifierPressed(keyCode: keyCode, flags: flags)
        lastModifierFlags = flags

        if let scancode = VireoKeyCodeMap.evdevScancode(forMacKeyCode: keyCode, swapCmdCtrl: swapCmdCtrl) {
            manager?.sendInput(.key(scancode: scancode, pressed: isPressed))
        }
    }

    public override func performKeyEquivalent(with event: NSEvent) -> Bool {
        // When keyboard grab is enabled, forward Command shortcuts directly to the remote host
        guard isGrabbed else { return super.performKeyEquivalent(with: event) }
        if let scancode = VireoKeyCodeMap.evdevScancode(forMacKeyCode: event.keyCode, swapCmdCtrl: swapCmdCtrl) {
            manager?.sendInput(.key(scancode: scancode, pressed: true))
            manager?.sendInput(.key(scancode: scancode, pressed: false))
            return true
        }
        return super.performKeyEquivalent(with: event)
    }

    private static func isModifierPressed(keyCode: UInt16, flags: NSEvent.ModifierFlags) -> Bool {
        switch keyCode {
        case 0x38, 0x3C: return flags.contains(.shift)
        case 0x3B, 0x3E: return flags.contains(.control)
        case 0x3A, 0x3D: return flags.contains(.option)
        case 0x37, 0x36: return flags.contains(.command)
        case 0x39: return flags.contains(.capsLock)
        default: return false
        }
    }
}

// MARK: - iOS Video Canvas (AVSampleBufferDisplayLayer + Trackpad / Touch / Keyboard)

#elseif os(iOS)
import UIKit

public struct VideoCanvasView: UIViewRepresentable {
    @ObservedObject var manager: VireoSessionManager
    @Binding var showSoftKeyboard: Bool
    var onTopEdgeHover: () -> Void

    public init(
        manager: VireoSessionManager,
        showSoftKeyboard: Binding<Bool>,
        onTopEdgeHover: @escaping () -> Void
    ) {
        self.manager = manager
        self._showSoftKeyboard = showSoftKeyboard
        self.onTopEdgeHover = onTopEdgeHover
    }

    public func makeUIView(context: Context) -> IOSVideoCanvasUIView {
        let view = IOSVideoCanvasUIView()
        view.attach(to: manager)
        return view
    }

    public func updateUIView(_ uiView: IOSVideoCanvasUIView, context: Context) {
        uiView.update(
            videoWidth: manager.videoWidth,
            videoHeight: manager.videoHeight,
            useTrackpadMode: manager.useTrackpadModeOnIOS,
            swapCmdCtrl: manager.settings.smartCmdCtrlMapping,
            showSoftKeyboard: showSoftKeyboard
        )
    }

    public static func dismantleUIView(_ uiView: IOSVideoCanvasUIView, coordinator: ()) {
        uiView.detach()
    }
}

public final class IOSVideoCanvasUIView: UIView, UIKeyInput {
    private let displayLayer = AVSampleBufferDisplayLayer()
    private weak var manager: VireoSessionManager?

    private var videoWidth: Int = 0
    private var videoHeight: Int = 0
    private var useTrackpadMode: Bool = true
    private var swapCmdCtrl: Bool = false

    private var lastPanPoint: CGPoint = .zero
    private var lastScrollPoint: CGPoint = .zero
    private var isDraggingButton: Bool = false

    public override init(frame: CGRect) {
        super.init(frame: frame)
        setup()
    }

    required init?(coder: NSCoder) {
        super.init(coder: coder)
        setup()
    }

    private func setup() {
        backgroundColor = UIColor(red: 9.0 / 255.0, green: 11.0 / 255.0, blue: 14.0 / 255.0, alpha: 1.0)
        isMultipleTouchEnabled = true

        displayLayer.videoGravity = .resizeAspect
        displayLayer.backgroundColor = backgroundColor?.cgColor
        displayLayer.frame = bounds
        layer.addSublayer(displayLayer)

        // Single-finger tap -> left click
        let singleTap = UITapGestureRecognizer(target: self, action: #selector(handleSingleTap(_:)))
        singleTap.numberOfTouchesRequired = 1
        singleTap.numberOfTapsRequired = 1
        addGestureRecognizer(singleTap)

        // Two-finger tap -> right click
        let twoFingerTap = UITapGestureRecognizer(target: self, action: #selector(handleTwoFingerTap(_:)))
        twoFingerTap.numberOfTouchesRequired = 2
        twoFingerTap.numberOfTapsRequired = 1
        addGestureRecognizer(twoFingerTap)

        // Single-finger pan -> trackpad relative move OR direct-touch absolute drag
        let oneFingerPan = UIPanGestureRecognizer(target: self, action: #selector(handleOneFingerPan(_:)))
        oneFingerPan.minimumNumberOfTouches = 1
        oneFingerPan.maximumNumberOfTouches = 1
        addGestureRecognizer(oneFingerPan)

        // Two-finger pan -> vertical & horizontal scroll
        let twoFingerPan = UIPanGestureRecognizer(target: self, action: #selector(handleTwoFingerPan(_:)))
        twoFingerPan.minimumNumberOfTouches = 2
        twoFingerPan.maximumNumberOfTouches = 2
        addGestureRecognizer(twoFingerPan)

        // Long press + drag -> left-button drag in trackpad mode
        let longPress = UILongPressGestureRecognizer(target: self, action: #selector(handleLongPress(_:)))
        longPress.minimumPressDuration = 0.3
        addGestureRecognizer(longPress)
    }

    func attach(to manager: VireoSessionManager) {
        self.manager = manager
        manager.decoder.attach(displayLayer: displayLayer)
    }

    func detach() {
        manager?.decoder.attach(displayLayer: nil)
        manager = nil
    }

    func update(
        videoWidth: Int,
        videoHeight: Int,
        useTrackpadMode: Bool,
        swapCmdCtrl: Bool,
        showSoftKeyboard: Bool
    ) {
        self.videoWidth = videoWidth
        self.videoHeight = videoHeight
        self.useTrackpadMode = useTrackpadMode
        self.swapCmdCtrl = swapCmdCtrl

        if showSoftKeyboard && !isFirstResponder {
            becomeFirstResponder()
        } else if !showSoftKeyboard && isFirstResponder {
            resignFirstResponder()
        }
    }

    public override func layoutSubviews() {
        super.layoutSubviews()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        displayLayer.frame = bounds
        CATransaction.commit()
    }

    public override var canBecomeFirstResponder: Bool { true }

    // MARK: - Touch Gestures

    @objc private func handleSingleTap(_ gesture: UITapGestureRecognizer) {
        guard gesture.state == .ended else { return }
        if !useTrackpadMode {
            let pt = gesture.location(in: self)
            let norm = projectAspectFitPoint(
                viewPoint: pt,
                viewBounds: bounds,
                videoWidth: videoWidth,
                videoHeight: videoHeight
            )
            manager?.sendInput(.mouseMoveAbs(x: norm.x, y: norm.y))
        }
        manager?.sendInput(.mouseButton(button: 1, pressed: true))
        manager?.sendInput(.mouseButton(button: 1, pressed: false))
    }

    @objc private func handleTwoFingerTap(_ gesture: UITapGestureRecognizer) {
        guard gesture.state == .ended else { return }
        if !useTrackpadMode {
            let pt = gesture.location(in: self)
            let norm = projectAspectFitPoint(
                viewPoint: pt,
                viewBounds: bounds,
                videoWidth: videoWidth,
                videoHeight: videoHeight
            )
            manager?.sendInput(.mouseMoveAbs(x: norm.x, y: norm.y))
        }
        manager?.sendInput(.mouseButton(button: 3, pressed: true))
        manager?.sendInput(.mouseButton(button: 3, pressed: false))
    }

    @objc private func handleOneFingerPan(_ gesture: UIPanGestureRecognizer) {
        let pt = gesture.location(in: self)
        if useTrackpadMode {
            switch gesture.state {
            case .began:
                lastPanPoint = pt
            case .changed:
                let dx = Int32(((pt.x - lastPanPoint.x) * 1.6).rounded())
                let dy = Int32(((pt.y - lastPanPoint.y) * 1.6).rounded())
                if dx != 0 || dy != 0 {
                    manager?.sendInput(.mouseMoveRel(dx: dx, dy: dy))
                    lastPanPoint = pt
                }
            default:
                break
            }
        } else {
            let norm = projectAspectFitPoint(
                viewPoint: pt,
                viewBounds: bounds,
                videoWidth: videoWidth,
                videoHeight: videoHeight
            )
            switch gesture.state {
            case .began:
                manager?.sendInput(.mouseMoveAbs(x: norm.x, y: norm.y))
                manager?.sendInput(.mouseButton(button: 1, pressed: true))
            case .changed:
                manager?.sendInput(.mouseMoveAbs(x: norm.x, y: norm.y))
            case .ended, .cancelled, .failed:
                manager?.sendInput(.mouseMoveAbs(x: norm.x, y: norm.y))
                manager?.sendInput(.mouseButton(button: 1, pressed: false))
            default:
                break
            }
        }
    }

    @objc private func handleTwoFingerPan(_ gesture: UIPanGestureRecognizer) {
        let pt = gesture.location(in: self)
        switch gesture.state {
        case .began:
            lastScrollPoint = pt
        case .changed:
            let dx = Int32(((pt.x - lastScrollPoint.x) * 0.25).rounded())
            let dy = Int32(((pt.y - lastScrollPoint.y) * 0.25).rounded())
            if dx != 0 || dy != 0 {
                manager?.sendInput(.mouseWheel(dx: dx, dy: dy))
                lastScrollPoint = pt
            }
        default:
            break
        }
    }

    @objc private func handleLongPress(_ gesture: UILongPressGestureRecognizer) {
        let pt = gesture.location(in: self)
        switch gesture.state {
        case .began:
            isDraggingButton = true
            lastPanPoint = pt
            if !useTrackpadMode {
                let norm = projectAspectFitPoint(
                    viewPoint: pt,
                    viewBounds: bounds,
                    videoWidth: videoWidth,
                    videoHeight: videoHeight
                )
                manager?.sendInput(.mouseMoveAbs(x: norm.x, y: norm.y))
            }
            manager?.sendInput(.mouseButton(button: 1, pressed: true))
        case .changed:
            if useTrackpadMode {
                let dx = Int32(((pt.x - lastPanPoint.x) * 1.4).rounded())
                let dy = Int32(((pt.y - lastPanPoint.y) * 1.4).rounded())
                if dx != 0 || dy != 0 {
                    manager?.sendInput(.mouseMoveRel(dx: dx, dy: dy))
                    lastPanPoint = pt
                }
            } else {
                let norm = projectAspectFitPoint(
                    viewPoint: pt,
                    viewBounds: bounds,
                    videoWidth: videoWidth,
                    videoHeight: videoHeight
                )
                manager?.sendInput(.mouseMoveAbs(x: norm.x, y: norm.y))
            }
        case .ended, .cancelled, .failed:
            if isDraggingButton {
                isDraggingButton = false
                manager?.sendInput(.mouseButton(button: 1, pressed: false))
            }
        default:
            break
        }
    }

    // MARK: - Hardware Keyboard (`UIPress`)

    public override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        var handled = false
        for press in presses {
            if let key = press.key,
               let scancode = VireoKeyCodeMap.evdevScancode(forHIDUsage: key.keyCode.rawValue, swapCmdCtrl: swapCmdCtrl) {
                manager?.sendInput(.key(scancode: scancode, pressed: true))
                handled = true
            }
        }
        if !handled {
            super.pressesBegan(presses, with: event)
        }
    }

    public override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        var handled = false
        for press in presses {
            if let key = press.key,
               let scancode = VireoKeyCodeMap.evdevScancode(forHIDUsage: key.keyCode.rawValue, swapCmdCtrl: swapCmdCtrl) {
                manager?.sendInput(.key(scancode: scancode, pressed: false))
                handled = true
            }
        }
        if !handled {
            super.pressesEnded(presses, with: event)
        }
    }

    // MARK: - Software Keyboard (`UIKeyInput`)

    public var hasText: Bool { true }

    public func insertText(_ text: String) {
        for ch in text {
            if let mapped = VireoKeyCodeMap.evdevScancode(forCharacter: ch) {
                if mapped.shift {
                    manager?.sendInput(.key(scancode: VireoKeyCodeMap.evdevLeftShift, pressed: true))
                }
                manager?.tapKey(evdevScancode: mapped.scancode, releaseModifiersAfter: true)
                if mapped.shift {
                    manager?.sendInput(.key(scancode: VireoKeyCodeMap.evdevLeftShift, pressed: false))
                }
            }
        }
    }

    public func deleteBackward() {
        manager?.tapKey(evdevScancode: VireoKeyCodeMap.evdevBackspace, releaseModifiersAfter: false)
    }
}
#endif
