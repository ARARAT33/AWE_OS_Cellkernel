//! PS/2 keyboard input: scancode → ASCII translation (set 1).
//!
//! Handles both make codes (key press) and break codes (key release,
//! scancode | 0x80). Supports standard US QWERTY layout with shift.

#![allow(clippy::all)]

/// Translate a PS/2 set-1 make code to ASCII (no shift).
pub fn scancode_to_ascii(sc: u8) -> Option<u8> {
    match sc {
        0x01 => Some(0x1B), // Escape
        0x02 => Some(b'1'),
        0x03 => Some(b'2'),
        0x04 => Some(b'3'),
        0x05 => Some(b'4'),
        0x06 => Some(b'5'),
        0x07 => Some(b'6'),
        0x08 => Some(b'7'),
        0x09 => Some(b'8'),
        0x0A => Some(b'9'),
        0x0B => Some(b'0'),
        0x0C => Some(b'-'),
        0x0D => Some(b'='),
        0x0E => Some(0x08), // Backspace
        0x0F => Some(b'\t'),
        0x10 => Some(b'q'),
        0x11 => Some(b'w'),
        0x12 => Some(b'e'),
        0x13 => Some(b'r'),
        0x14 => Some(b't'),
        0x15 => Some(b'y'),
        0x16 => Some(b'u'),
        0x17 => Some(b'i'),
        0x18 => Some(b'o'),
        0x19 => Some(b'p'),
        0x1A => Some(b'['),
        0x1B => Some(b']'),
        0x1C => Some(b'\n'), // Enter
        // 0x1D = Left Ctrl (handled separately)
        0x1E => Some(b'a'),
        0x1F => Some(b's'),
        0x20 => Some(b'd'),
        0x21 => Some(b'f'),
        0x22 => Some(b'g'),
        0x23 => Some(b'h'),
        0x24 => Some(b'j'),
        0x25 => Some(b'k'),
        0x26 => Some(b'l'),
        0x27 => Some(b';'),
        0x28 => Some(b'\''),
        0x29 => Some(b'`'),
        // 0x2A = Left Shift (handled separately)
        0x2B => Some(b'\\'),
        0x2C => Some(b'z'),
        0x2D => Some(b'x'),
        0x2E => Some(b'c'),
        0x2F => Some(b'v'),
        0x30 => Some(b'b'),
        0x31 => Some(b'n'),
        0x32 => Some(b'm'),
        0x33 => Some(b','),
        0x34 => Some(b'.'),
        0x35 => Some(b'/'),
        // 0x36 = Right Shift (handled separately)
        0x37 => Some(b'*'),
        // 0x38 = Left Alt (handled separately)
        0x39 => Some(b' '), // Space
        _ => None,
    }
}

/// Translate with shift applied (uppercase / symbols).
pub fn scancode_to_ascii_shifted(sc: u8) -> Option<u8> {
    match sc {
        0x02 => Some(b'!'),
        0x03 => Some(b'@'),
        0x04 => Some(b'#'),
        0x05 => Some(b'$'),
        0x06 => Some(b'%'),
        0x07 => Some(b'^'),
        0x08 => Some(b'&'),
        0x09 => Some(b'*'),
        0x0A => Some(b'('),
        0x0B => Some(b')'),
        0x0C => Some(b'_'),
        0x0D => Some(b'+'),
        0x10 => Some(b'Q'),
        0x11 => Some(b'W'),
        0x12 => Some(b'E'),
        0x13 => Some(b'R'),
        0x14 => Some(b'T'),
        0x15 => Some(b'Y'),
        0x16 => Some(b'U'),
        0x17 => Some(b'I'),
        0x18 => Some(b'O'),
        0x19 => Some(b'P'),
        0x1A => Some(b'{'),
        0x1B => Some(b'}'),
        0x1E => Some(b'A'),
        0x1F => Some(b'S'),
        0x20 => Some(b'D'),
        0x21 => Some(b'F'),
        0x22 => Some(b'G'),
        0x23 => Some(b'H'),
        0x24 => Some(b'J'),
        0x25 => Some(b'K'),
        0x26 => Some(b'L'),
        0x27 => Some(b':'),
        0x28 => Some(b'"'),
        0x29 => Some(b'~'),
        0x2B => Some(b'|'),
        0x2C => Some(b'Z'),
        0x2D => Some(b'X'),
        0x2E => Some(b'C'),
        0x2F => Some(b'V'),
        0x30 => Some(b'B'),
        0x31 => Some(b'N'),
        0x32 => Some(b'M'),
        0x33 => Some(b'<'),
        0x34 => Some(b'>'),
        0x35 => Some(b'?'),
        _ => scancode_to_ascii(sc),
    }
}

/// Keyboard modifier state.
#[derive(Debug, Clone, Copy, Default)]
pub struct KeyboardState {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

impl KeyboardState {
    pub const fn new() -> Self {
        Self {
            shift: false,
            ctrl: false,
            alt: false,
        }
    }

    /// Feed a raw scancode. Returns Some(ascii) for a key press that
    /// produces a character, None for modifiers / releases / unknown.
    pub fn feed(&mut self, sc: u8) -> Option<u8> {
        let is_break = sc & 0x80 != 0;
        let code = sc & 0x7F;

        match code {
            0x2A | 0x36 => {
                self.shift = !is_break;
                None
            }
            0x1D => {
                self.ctrl = !is_break;
                None
            }
            0x38 => {
                self.alt = !is_break;
                None
            }
            _ if is_break => None,
            _ => {
                if self.shift {
                    scancode_to_ascii_shifted(code)
                } else {
                    scancode_to_ascii(code)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_letters() {
        assert_eq!(scancode_to_ascii(0x1E), Some(b'a'));
        assert_eq!(scancode_to_ascii(0x30), Some(b'b'));
        assert_eq!(scancode_to_ascii(0x2C), Some(b'z'));
    }

    #[test]
    fn shift_uppercase() {
        assert_eq!(scancode_to_ascii_shifted(0x1E), Some(b'A'));
        assert_eq!(scancode_to_ascii_shifted(0x10), Some(b'Q'));
    }

    #[test]
    fn shift_symbols() {
        assert_eq!(scancode_to_ascii_shifted(0x02), Some(b'!'));
        assert_eq!(scancode_to_ascii_shifted(0x35), Some(b'?'));
    }

    #[test]
    fn unknown_scancode_returns_none() {
        assert_eq!(scancode_to_ascii(0x7F), None);
        assert_eq!(scancode_to_ascii(0x00), None);
    }

    #[test]
    fn keyboard_state_tracks_shift() {
        let mut kb = KeyboardState::new();
        assert!(!kb.shift);
        // Shift press
        kb.feed(0x2A);
        assert!(kb.shift);
        // 'a' with shift → 'A'
        assert_eq!(kb.feed(0x1E), Some(b'A'));
        // Shift release
        kb.feed(0x2A | 0x80);
        assert!(!kb.shift);
        // 'a' without shift → 'a'
        assert_eq!(kb.feed(0x1E), Some(b'a'));
    }

    #[test]
    fn break_codes_produce_no_output() {
        let mut kb = KeyboardState::new();
        assert_eq!(kb.feed(0x1E | 0x80), None); // key release
        assert_eq!(kb.feed(0x2A | 0x80), None); // shift release
    }
}
