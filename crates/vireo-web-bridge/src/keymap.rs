//! Mapping from W3C DOM `KeyboardEvent.code` strings to Linux `evdev` scancodes
//! used by `vireo_proto::InputEvent::Key` (compatible with Linux `uinput` and macOS `CGEvent` hosts).

pub const EVDEV_LEFT_CTRL: u32 = 29;
pub const EVDEV_RIGHT_CTRL: u32 = 97;
pub const EVDEV_LEFT_META: u32 = 125;
pub const EVDEV_RIGHT_META: u32 = 126;

/// Maps a DOM `KeyboardEvent.code` (e.g. `"KeyA"`, `"Enter"`, `"ControlRight"`)
/// to its Linux `evdev` scancode. When `swap_cmd_ctrl` is true, Left/Right Meta and
/// Left/Right Control are swapped for ergonomic macOS-browser -> Linux-host control.
pub fn dom_code_to_evdev(code: &str, swap_cmd_ctrl: bool) -> Option<u32> {
    let raw = match code {
        // Control & editing
        "Escape" => 1,
        "Backspace" => 14,
        "Tab" => 15,
        "Enter" => 28,
        "Space" => 57,
        "CapsLock" => 58,

        // Number row
        "Digit1" => 2,
        "Digit2" => 3,
        "Digit3" => 4,
        "Digit4" => 5,
        "Digit5" => 6,
        "Digit6" => 7,
        "Digit7" => 8,
        "Digit8" => 9,
        "Digit9" => 10,
        "Digit0" => 11,
        "Minus" => 12,
        "Equal" => 13,

        // Top letter row
        "KeyQ" => 16,
        "KeyW" => 17,
        "KeyE" => 18,
        "KeyR" => 19,
        "KeyT" => 20,
        "KeyY" => 21,
        "KeyU" => 22,
        "KeyI" => 23,
        "KeyO" => 24,
        "KeyP" => 25,
        "BracketLeft" => 26,
        "BracketRight" => 27,
        "Backslash" => 43,

        // Home letter row
        "KeyA" => 30,
        "KeyS" => 31,
        "KeyD" => 32,
        "KeyF" => 33,
        "KeyG" => 34,
        "KeyH" => 35,
        "KeyJ" => 36,
        "KeyK" => 37,
        "KeyL" => 38,
        "Semicolon" => 39,
        "Quote" => 40,
        "Backquote" => 41,

        // Bottom letter row
        "IntlBackslash" => 86,
        "KeyZ" => 44,
        "KeyX" => 45,
        "KeyC" => 46,
        "KeyV" => 47,
        "KeyB" => 48,
        "KeyN" => 49,
        "KeyM" => 50,
        "Comma" => 51,
        "Period" => 52,
        "Slash" => 53,

        // Modifiers
        "ControlLeft" => EVDEV_LEFT_CTRL,
        "ControlRight" => EVDEV_RIGHT_CTRL,
        "ShiftLeft" => 42,
        "ShiftRight" => 54,
        "AltLeft" => 56,
        "AltRight" => 100,
        "MetaLeft" | "OSLeft" => EVDEV_LEFT_META,
        "MetaRight" | "OSRight" => EVDEV_RIGHT_META,
        "ContextMenu" => 127,

        // Function keys
        "F1" => 59,
        "F2" => 60,
        "F3" => 61,
        "F4" => 62,
        "F5" => 63,
        "F6" => 64,
        "F7" => 65,
        "F8" => 66,
        "F9" => 67,
        "F10" => 68,
        "F11" => 87,
        "F12" => 88,

        // System & navigation
        "PrintScreen" => 99,
        "ScrollLock" => 70,
        "Pause" => 119,
        "Insert" => 110,
        "Delete" => 111,
        "Home" => 102,
        "End" => 107,
        "PageUp" => 104,
        "PageDown" => 109,
        "ArrowUp" => 103,
        "ArrowLeft" => 105,
        "ArrowRight" => 106,
        "ArrowDown" => 108,

        // Numpad
        "NumLock" => 69,
        "NumpadDivide" => 98,
        "NumpadMultiply" => 55,
        "NumpadSubtract" => 74,
        "NumpadAdd" => 78,
        "NumpadEnter" => 96,
        "NumpadDecimal" => 83,
        "Numpad0" => 82,
        "Numpad1" => 79,
        "Numpad2" => 80,
        "Numpad3" => 81,
        "Numpad4" => 75,
        "Numpad5" => 76,
        "Numpad6" => 77,
        "Numpad7" => 71,
        "Numpad8" => 72,
        "Numpad9" => 73,

        _ => return None,
    };

    Some(if swap_cmd_ctrl {
        swap_meta_and_ctrl(raw)
    } else {
        raw
    })
}

pub fn swap_meta_and_ctrl(evdev: u32) -> u32 {
    match evdev {
        EVDEV_LEFT_META => EVDEV_LEFT_CTRL,
        EVDEV_RIGHT_META => EVDEV_RIGHT_CTRL,
        EVDEV_LEFT_CTRL => EVDEV_LEFT_META,
        EVDEV_RIGHT_CTRL => EVDEV_RIGHT_META,
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_standard_dom_codes() {
        assert_eq!(dom_code_to_evdev("Escape", false), Some(1));
        assert_eq!(dom_code_to_evdev("KeyA", false), Some(30));
        assert_eq!(dom_code_to_evdev("Enter", false), Some(28));
        assert_eq!(dom_code_to_evdev("ControlRight", false), Some(97));
        assert_eq!(dom_code_to_evdev("ArrowUp", false), Some(103));
        assert_eq!(dom_code_to_evdev("UnknownCode", false), None);
    }

    #[test]
    fn swaps_cmd_and_ctrl_when_requested() {
        assert_eq!(dom_code_to_evdev("MetaLeft", true), Some(EVDEV_LEFT_CTRL));
        assert_eq!(dom_code_to_evdev("ControlLeft", true), Some(EVDEV_LEFT_META));
        assert_eq!(dom_code_to_evdev("MetaRight", true), Some(EVDEV_RIGHT_CTRL));
        assert_eq!(dom_code_to_evdev("ControlRight", true), Some(EVDEV_RIGHT_META));
        assert_eq!(dom_code_to_evdev("KeyC", true), Some(46));
    }
}
