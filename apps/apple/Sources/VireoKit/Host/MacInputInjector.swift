#if os(macOS)
import ApplicationServices
import CoreGraphics
import Foundation
import VireoFFI

/// Injects remote `FfiInputEvent`s on macOS using `CGEvent` with automatic Accessibility
/// permission checking and graceful View-Only fallback.
public final class MacInputInjector: @unchecked Sendable {
    public enum InjectOutcome: Equatable, Sendable {
        case injected
        case viewOnlySkipped
        case unmappedKey
    }

    private let lock = NSLock()
    private let eventSource: CGEventSource?
    private var displayBounds: CGRect
    private var cursorPoint: CGPoint
    private var pressedButtons: Set<UInt8> = []
    private var activeModifierFlags: CGEventFlags = []

    public init(displayBounds: CGRect? = nil) {
        self.eventSource = CGEventSource(stateID: .hidSystemState)
        let bounds = displayBounds ?? CGDisplayBounds(CGMainDisplayID())
        self.displayBounds = bounds
        self.cursorPoint = CGPoint(x: bounds.midX, y: bounds.midY)
    }

    public var isAccessibilityGranted: Bool {
        AXIsProcessTrusted()
    }

    public func updateDisplayBounds(_ bounds: CGRect) {
        lock.lock()
        defer { lock.unlock() }
        self.displayBounds = bounds
    }

    @discardableResult
    public func inject(_ event: FfiInputEvent) -> InjectOutcome {
        guard isAccessibilityGranted else {
            return .viewOnlySkipped
        }

        lock.lock()
        defer { lock.unlock() }

        switch event {
        case .mouseMoveAbs(let x, let y):
            let cx = displayBounds.minX + CGFloat(min(max(x, 0), 1)) * displayBounds.width
            let cy = displayBounds.minY + CGFloat(min(max(y, 0), 1)) * displayBounds.height
            cursorPoint = CGPoint(x: cx, y: cy)
            postMouseMoveLocked(to: cursorPoint)
            return .injected

        case .mouseMoveRel(let dx, let dy):
            let nx = (cursorPoint.x + CGFloat(dx)).clamped(to: displayBounds.minX...displayBounds.maxX)
            let ny = (cursorPoint.y + CGFloat(dy)).clamped(to: displayBounds.minY...displayBounds.maxY)
            cursorPoint = CGPoint(x: nx, y: ny)
            postMouseMoveLocked(to: cursorPoint)
            return .injected

        case .mouseButton(let button, let pressed):
            if pressed {
                pressedButtons.insert(button)
            } else {
                pressedButtons.remove(button)
            }
            let (eventType, cgButton) = mouseButtonTypes(button: button, pressed: pressed)
            if let ev = CGEvent(
                mouseEventSource: eventSource,
                mouseType: eventType,
                mouseCursorPosition: cursorPoint,
                mouseButton: cgButton
            ) {
                ev.flags = activeModifierFlags
                ev.post(tap: .cghidEventTap)
            }
            return .injected

        case .mouseWheel(let dx, let dy):
            if let ev = CGEvent(
                scrollWheelEvent2Source: eventSource,
                units: .line,
                wheelCount: 2,
                wheel1: dy,
                wheel2: dx,
                wheel3: 0
            ) {
                ev.flags = activeModifierFlags
                ev.post(tap: .cghidEventTap)
            }
            return .injected

        case .key(let scancode, let pressed):
            guard let macCode = VireoKeyCodeMap.macKeyCode(forEvdevScancode: scancode) else {
                return .unmappedKey
            }
            updateModifierFlagsLocked(evdevScancode: scancode, pressed: pressed)
            if let ev = CGEvent(keyboardEventSource: eventSource, virtualKey: macCode, keyDown: pressed) {
                ev.flags = activeModifierFlags
                ev.post(tap: .cghidEventTap)
            }
            return .injected
        }
    }

    private func postMouseMoveLocked(to point: CGPoint) {
        let moveType: CGEventType
        let button: CGMouseButton
        if pressedButtons.contains(1) {
            moveType = .leftMouseDragged
            button = .left
        } else if pressedButtons.contains(3) {
            moveType = .rightMouseDragged
            button = .right
        } else if pressedButtons.contains(2) {
            moveType = .otherMouseDragged
            button = .center
        } else {
            moveType = .mouseMoved
            button = .left
        }
        if let ev = CGEvent(
            mouseEventSource: eventSource,
            mouseType: moveType,
            mouseCursorPosition: point,
            mouseButton: button
        ) {
            ev.flags = activeModifierFlags
            ev.post(tap: .cghidEventTap)
        }
    }

    private func mouseButtonTypes(button: UInt8, pressed: Bool) -> (CGEventType, CGMouseButton) {
        switch button {
        case 1:
            return (pressed ? .leftMouseDown : .leftMouseUp, .left)
        case 2:
            return (pressed ? .otherMouseDown : .otherMouseUp, .center)
        case 3:
            return (pressed ? .rightMouseDown : .rightMouseUp, .right)
        default:
            return (pressed ? .otherMouseDown : .otherMouseUp, .center)
        }
    }

    private func updateModifierFlagsLocked(evdevScancode: UInt32, pressed: Bool) {
        let flag: CGEventFlags?
        switch evdevScancode {
        case VireoKeyCodeMap.evdevLeftShift, VireoKeyCodeMap.evdevRightShift:
            flag = .maskShift
        case VireoKeyCodeMap.evdevLeftCtrl, VireoKeyCodeMap.evdevRightCtrl:
            flag = .maskControl
        case VireoKeyCodeMap.evdevLeftAlt, VireoKeyCodeMap.evdevRightAlt:
            flag = .maskAlternate
        case VireoKeyCodeMap.evdevLeftMeta, VireoKeyCodeMap.evdevRightMeta:
            flag = .maskCommand
        case VireoKeyCodeMap.evdevCapsLock:
            flag = .maskAlphaShift
        default:
            flag = nil
        }
        if let flag {
            if pressed {
                activeModifierFlags.insert(flag)
            } else {
                activeModifierFlags.remove(flag)
            }
        }
    }
}

private extension Comparable {
    func clamped(to range: ClosedRange<Self>) -> Self {
        min(max(self, range.lowerBound), range.upperBound)
    }
}
#endif
