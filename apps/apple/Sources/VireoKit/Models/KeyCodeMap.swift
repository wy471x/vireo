import Foundation

/// Bidirectional keycode mapping between Apple virtual keycodes (Carbon/HIToolbox `CGKeyCode`),
/// USB HID usages (iOS `UIKeyboardHIDUsage`), and Linux evdev scancodes (Vireo wire protocol).
public enum VireoKeyCodeMap {
    // Common Linux evdev scancodes
    public static let evdevEsc: UInt32 = 1
    public static let evdevBackspace: UInt32 = 14
    public static let evdevTab: UInt32 = 15
    public static let evdevEnter: UInt32 = 28
    public static let evdevLeftCtrl: UInt32 = 29
    public static let evdevLeftShift: UInt32 = 42
    public static let evdevRightShift: UInt32 = 54
    public static let evdevLeftAlt: UInt32 = 56
    public static let evdevSpace: UInt32 = 57
    public static let evdevCapsLock: UInt32 = 58
    public static let evdevRightCtrl: UInt32 = 97
    public static let evdevRightAlt: UInt32 = 100
    public static let evdevUp: UInt32 = 103
    public static let evdevLeft: UInt32 = 105
    public static let evdevRight: UInt32 = 106
    public static let evdevDown: UInt32 = 108
    public static let evdevDelete: UInt32 = 111
    public static let evdevLeftMeta: UInt32 = 125
    public static let evdevRightMeta: UInt32 = 126

    /// macOS Carbon/HIToolbox `CGKeyCode` -> Linux evdev scancode.
    public static let macToEvdev: [UInt16: UInt32] = [
        // Letters
        0x00: 30,  // A
        0x0B: 48,  // B
        0x08: 46,  // C
        0x02: 32,  // D
        0x0E: 18,  // E
        0x03: 33,  // F
        0x05: 34,  // G
        0x04: 35,  // H
        0x22: 23,  // I
        0x26: 36,  // J
        0x28: 37,  // K
        0x25: 38,  // L
        0x2E: 50,  // M
        0x2D: 49,  // N
        0x1F: 24,  // O
        0x23: 25,  // P
        0x0C: 16,  // Q
        0x0F: 19,  // R
        0x01: 31,  // S
        0x11: 20,  // T
        0x20: 22,  // U
        0x09: 47,  // V
        0x0D: 17,  // W
        0x07: 45,  // X
        0x10: 21,  // Y
        0x06: 44,  // Z

        // Number row
        0x12: 2,   // 1
        0x13: 3,   // 2
        0x14: 4,   // 3
        0x15: 5,   // 4
        0x17: 6,   // 5
        0x16: 7,   // 6
        0x1A: 8,   // 7
        0x1C: 9,   // 8
        0x19: 10,  // 9
        0x1D: 11,  // 0
        0x1B: 12,  // Minus
        0x18: 13,  // Equal

        // Punctuation & symbols
        0x21: 26,  // LeftBracket
        0x1E: 27,  // RightBracket
        0x2A: 43,  // Backslash
        0x29: 39,  // Semicolon
        0x27: 40,  // Quote
        0x32: 41,  // Grave
        0x2B: 51,  // Comma
        0x2F: 52,  // Period
        0x2C: 53,  // Slash

        // Control keys
        0x35: 1,   // Escape
        0x33: 14,  // Backspace
        0x30: 15,  // Tab
        0x24: 28,  // Return
        0x31: 57,  // Space
        0x39: 58,  // CapsLock

        // Modifiers
        0x3B: 29,  // LeftControl
        0x3E: 97,  // RightControl
        0x38: 42,  // LeftShift
        0x3C: 54,  // RightShift
        0x3A: 56,  // LeftOption (Alt)
        0x3D: 100, // RightOption (RightAlt)
        0x37: 125, // LeftCommand (LeftMeta)
        0x36: 126, // RightCommand (RightMeta)

        // Function keys
        0x7A: 59,  // F1
        0x78: 60,  // F2
        0x63: 61,  // F3
        0x76: 62,  // F4
        0x60: 63,  // F5
        0x61: 64,  // F6
        0x62: 65,  // F7
        0x64: 66,  // F8
        0x65: 67,  // F9
        0x6D: 68,  // F10
        0x67: 87,  // F11
        0x6F: 88,  // F12

        // Navigation & arrows
        0x73: 102, // Home
        0x77: 107, // End
        0x74: 104, // PageUp
        0x79: 109, // PageDown
        0x75: 111, // ForwardDelete
        0x7E: 103, // UpArrow
        0x7D: 108, // DownArrow
        0x7B: 105, // LeftArrow
        0x7C: 106, // RightArrow

        // Keypad
        0x52: 82,  // KP0
        0x53: 79,  // KP1
        0x54: 80,  // KP2
        0x55: 81,  // KP3
        0x56: 75,  // KP4
        0x57: 76,  // KP5
        0x58: 77,  // KP6
        0x59: 71,  // KP7
        0x5B: 72,  // KP8
        0x5C: 73,  // KP9
        0x41: 83,  // KPDecimal
        0x43: 55,  // KPMultiply
        0x45: 78,  // KPPlus
        0x4B: 98,  // KPDivide
        0x4E: 74,  // KPMinus
        0x4C: 96,  // KPEnter
    ]

    /// Reverse lookup: Linux evdev scancode -> macOS `CGKeyCode`.
    public static let evdevToMac: [UInt32: UInt16] = {
        var map: [UInt32: UInt16] = [:]
        map.reserveCapacity(macToEvdev.count)
        for (macCode, evdev) in macToEvdev {
            map[evdev] = macCode
        }
        return map
    }()

    /// Maps macOS `CGKeyCode` to Linux evdev scancode, optionally swapping Cmd <-> Ctrl
    /// for ergonomic macOS -> Linux remote control.
    public static func evdevScancode(forMacKeyCode keyCode: UInt16, swapCmdCtrl: Bool = false) -> UInt32? {
        guard var evdev = macToEvdev[keyCode] else { return nil }
        if swapCmdCtrl {
            evdev = swapMetaAndCtrl(evdev)
        }
        return evdev
    }

    /// Maps Linux evdev scancode to macOS `CGKeyCode` for macOS Host `CGEvent` injection.
    public static func macKeyCode(forEvdevScancode scancode: UInt32) -> UInt16? {
        evdevToMac[scancode]
    }

    /// Maps USB HID Usage (used by iOS `UIKey.keyCode` / `UIKeyboardHIDUsage`) to Linux evdev scancode.
    public static func evdevScancode(forHIDUsage usage: Int, swapCmdCtrl: Bool = false) -> UInt32? {
        guard var evdev = hidToEvdev[usage] else { return nil }
        if swapCmdCtrl {
            evdev = swapMetaAndCtrl(evdev)
        }
        return evdev
    }

    /// Maps a single ASCII character (e.g. from iOS software keyboard) to `(evdevScancode, needsShift)`.
    public static func evdevScancode(forCharacter char: Character) -> (scancode: UInt32, shift: Bool)? {
        switch char {
        case "a"..."z":
            let idx = Int(char.asciiValue! - Character("a").asciiValue!)
            let table: [UInt32] = [30, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38, 50, 49, 24, 25, 16, 19, 31, 20, 22, 47, 17, 45, 21, 44]
            return (table[idx], false)
        case "A"..."Z":
            let idx = Int(char.asciiValue! - Character("A").asciiValue!)
            let table: [UInt32] = [30, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38, 50, 49, 24, 25, 16, 19, 31, 20, 22, 47, 17, 45, 21, 44]
            return (table[idx], true)
        case "1": return (2, false)
        case "2": return (3, false)
        case "3": return (4, false)
        case "4": return (5, false)
        case "5": return (6, false)
        case "6": return (7, false)
        case "7": return (8, false)
        case "8": return (9, false)
        case "9": return (10, false)
        case "0": return (11, false)
        case "!": return (2, true)
        case "@": return (3, true)
        case "#": return (4, true)
        case "$": return (5, true)
        case "%": return (6, true)
        case "^": return (7, true)
        case "&": return (8, true)
        case "*": return (9, true)
        case "(": return (10, true)
        case ")": return (11, true)
        case " ": return (57, false)
        case "\n", "\r": return (28, false)
        case "\t": return (15, false)
        case "-": return (12, false)
        case "_": return (12, true)
        case "=": return (13, false)
        case "+": return (13, true)
        case "[": return (26, false)
        case "{": return (26, true)
        case "]": return (27, false)
        case "}": return (27, true)
        case "\\": return (43, false)
        case "|": return (43, true)
        case ";": return (39, false)
        case ":": return (39, true)
        case "'": return (40, false)
        case "\"": return (40, true)
        case "`": return (41, false)
        case "~": return (41, true)
        case ",": return (51, false)
        case "<": return (51, true)
        case ".": return (52, false)
        case ">": return (52, true)
        case "/": return (53, false)
        case "?": return (53, true)
        default: return nil
        }
    }

    private static func swapMetaAndCtrl(_ evdev: UInt32) -> UInt32 {
        switch evdev {
        case evdevLeftMeta: return evdevLeftCtrl
        case evdevRightMeta: return evdevRightCtrl
        case evdevLeftCtrl: return evdevLeftMeta
        case evdevRightCtrl: return evdevRightMeta
        default: return evdev
        }
    }

    /// USB HID Usage ID (Page 0x07) -> Linux evdev scancode.
    public static let hidToEvdev: [Int: UInt32] = [
        // A-Z (0x04..0x1D)
        0x04: 30, 0x05: 48, 0x06: 46, 0x07: 32, 0x08: 18, 0x09: 33,
        0x0A: 34, 0x0B: 35, 0x0C: 23, 0x0D: 36, 0x0E: 37, 0x0F: 38,
        0x10: 50, 0x11: 49, 0x12: 24, 0x13: 25, 0x14: 16, 0x15: 19,
        0x16: 31, 0x17: 20, 0x18: 22, 0x19: 47, 0x1A: 17, 0x1B: 45,
        0x1C: 21, 0x1D: 44,
        // 1-0 (0x1E..0x27)
        0x1E: 2, 0x1F: 3, 0x20: 4, 0x21: 5, 0x22: 6,
        0x23: 7, 0x24: 8, 0x25: 9, 0x26: 10, 0x27: 11,
        // Enter, Esc, Backspace, Tab, Space
        0x28: 28, 0x29: 1, 0x2A: 14, 0x2B: 15, 0x2C: 57,
        // Symbols
        0x2D: 12, 0x2E: 13, 0x2F: 26, 0x30: 27, 0x31: 43,
        0x33: 39, 0x34: 40, 0x35: 41, 0x36: 51, 0x37: 52, 0x38: 53,
        // CapsLock & F1-F12
        0x39: 58,
        0x3A: 59, 0x3B: 60, 0x3C: 61, 0x3D: 62, 0x3E: 63, 0x3F: 64,
        0x40: 65, 0x41: 66, 0x42: 67, 0x43: 68, 0x44: 87, 0x45: 88,
        // Navigation & Arrows
        0x4A: 102, 0x4B: 104, 0x4C: 111, 0x4D: 107, 0x4E: 109,
        0x4F: 106, 0x50: 105, 0x51: 108, 0x52: 103,
        // Modifiers (0xE0..0xE7)
        0xE0: 29,  // LeftCtrl
        0xE1: 42,  // LeftShift
        0xE2: 56,  // LeftAlt
        0xE3: 125, // LeftGUI/Meta
        0xE4: 97,  // RightCtrl
        0xE5: 54,  // RightShift
        0xE6: 100, // RightAlt
        0xE7: 126, // RightGUI/Meta
    ]
}
