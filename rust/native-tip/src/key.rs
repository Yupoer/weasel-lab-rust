use weasel_native_protocol::Request;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, GetKeyboardState, ToUnicodeEx};

const SHIFT: i32 = 1;
const CONTROL: i32 = 1 << 2;
const ALT: i32 = 1 << 3;
const SUPER: i32 = 1 << 26;
const RELEASE: i32 = 1 << 30;

#[derive(Clone, Copy, Debug)]
pub(crate) struct KeyMessage {
    vkey: u32,
    data: u32,
    release: bool,
}

// OnTestKeyDown and OnKeyDown for one key must match even when they arrive through different
// paths. With a composition open, IMM32 (CUAS) clients such as Zed test the key from
// ImmProcessKey and deliver it later as VK_PROCESSKEY, with a different message time and
// a rebuilt lParam. Like the original Weasel's pending flag, compare only the virtual key and
// direction; OnKeyDown clears the record, so the next physical press is always processed.
impl PartialEq for KeyMessage {
    fn eq(&self, other: &Self) -> bool {
        self.vkey == other.vkey && self.release == other.release
    }
}

impl KeyMessage {
    pub(crate) fn new(key: WPARAM, data: LPARAM, release: bool) -> Self {
        Self {
            vkey: key.0 as u32,
            data: data.0 as u32,
            release,
        }
    }

    pub(crate) fn is_release(self) -> bool {
        self.release
    }

    /// True on a key-down for a plain Latin letter (A-Z) without Ctrl/Alt/Win modifiers,
    /// used for privacy-safe fault logging so shortcuts like Ctrl+C are not treated as text.
    pub(crate) fn is_letter_down(self) -> bool {
        let down = |vk: i32| unsafe { GetKeyState(vk) } < 0;
        is_plain_letter_vkey(
            self.vkey,
            self.release,
            down(0x11),
            down(0x12),
            down(0x5b) || down(0x5c),
        )
    }

    /// Coarse key category for diagnostics without recording typed text.
    pub(crate) fn key_class(self) -> &'static str {
        match self.vkey {
            0x41..=0x5a => "letter",
            0x30..=0x39 | 0x60..=0x69 => "digit",
            0x20 => "space",
            0x0d => "enter",
            0x08 => "backspace",
            0x10..=0x12 | 0x14 | 0x5b | 0x5c | 0xa0..=0xa5 => "modifier",
            _ => "other",
        }
    }

    pub(crate) fn request(self) -> Option<Request> {
        if self.vkey == 0x14 {
            return (self.release || self.data & (1 << 30) == 0).then_some(Request::Disarm);
        }
        // VK names and X11 keysyms differ in value; numpad and function keys are contiguous.
        let extended = self.data & (1 << 24) != 0;
        let scan = (self.data >> 16) & 0xff;
        let special = match self.vkey {
            0x08 => 0xff08,                 // BackSpace
            0x09 => 0xff09,                 // Tab
            0x0c => 0xff0b,                 // Clear
            0x0d if extended => 0xff8d,     // KP_Enter
            0x0d => 0xff0d,                 // Return
            0x10 if scan == 0x36 => 0xffe2, // Shift_R
            0x10 | 0xa0 => 0xffe1,          // Shift_L
            0xa1 => 0xffe2,
            0x11 if extended => 0xffe4, // Control_R
            0x11 | 0xa2 => 0xffe3,      // Control_L
            0xa3 => 0xffe4,
            0x12 if extended => 0xffea, // Alt_R
            0x12 | 0xa4 => 0xffe9,      // Alt_L
            0xa5 => 0xffea,
            0x13 => 0xff13,                           // Pause
            0x15 => 0xff27,                           // Hiragana_Katakana
            0x19 => 0xff21,                           // Kanji
            0x1b => 0xff1b,                           // Escape
            0x1c => 0xff23,                           // Henkan
            0x1d => 0xff22,                           // Muhenkan
            0x20 => 0x20,                             // space
            0x21 => 0xff55,                           // Prior
            0x22 => 0xff56,                           // Next
            0x23 => 0xff57,                           // End
            0x24 => 0xff50,                           // Home
            0x25..=0x28 => 0xff51 + self.vkey - 0x25, // Left .. Down
            0x29 => 0xff60,                           // Select
            0x2a => 0xff61,                           // Print
            0x2b => 0xff62,                           // Execute
            0x2d => 0xff63,                           // Insert
            0x2e => 0xffff,                           // Delete
            0x2f => 0xff6a,                           // Help
            0x5b => 0xffeb,                           // Super_L
            0x5c => 0xffec,                           // Super_R
            0x60..=0x69 => 0xffb0 + self.vkey - 0x60, // KP_0 .. KP_9
            0x6a..=0x6f => 0xffaa + self.vkey - 0x6a, // KP_Multiply .. KP_Divide
            0x70..=0x87 => 0xffbe + self.vkey - 0x70, // F1 .. F24
            0x90 => 0xff7f,                           // Num_Lock
            0x91 => 0xff14,                           // Scroll_Lock
            0xf3 | 0xf4 => 0xff2a,                    // Zenkaku_Hankaku
            _ => 0,
        };

        let mut state = [0u8; 256];
        unsafe { GetKeyboardState(&mut state) }.ok()?;
        let down = |key: usize| state[key] & 0x80 != 0;
        if matches!(special, 0xffe1 | 0xffe2) && down(0x14) {
            return Some(Request::Disarm);
        }
        let shift = match special {
            0xffe1 => !self.release || down(0xa1),
            0xffe2 => !self.release || down(0xa0),
            _ => down(0x10),
        };
        let control = match special {
            0xffe3 => !self.release || down(0xa3),
            0xffe4 => !self.release || down(0xa2),
            _ => down(0x11),
        };
        let alt = match special {
            0xffe9 => !self.release || down(0xa5),
            0xffea => !self.release || down(0xa4),
            _ => down(0x12),
        };
        let super_key = match special {
            0xffeb => !self.release || down(0x5c),
            0xffec => !self.release || down(0x5b),
            _ => down(0x5b) || down(0x5c),
        };
        let modifiers = (i32::from(shift) * SHIFT)
            | (i32::from(control) * CONTROL)
            | (i32::from(alt) * ALT)
            | (i32::from(super_key) * SUPER)
            | (i32::from(self.release) * RELEASE);

        let keysym = if special != 0 {
            special
        } else {
            let untranslatable = shift.then_some(Request::Disarm);
            // Ignore Caps in Rime and leave the actual Windows keyboard state alone.
            // Preserve Shift for punctuation and Ctrl/Alt in the Rime modifier mask.
            for key in [0x11, 0x12, 0x14, 0xa2, 0xa3, 0xa4, 0xa5] {
                state[key] = 0;
            }
            let mut utf16 = [0; 8];
            // Bit 2 makes translation read-only, so a declined dead key still works in the app.
            let units = unsafe { ToUnicodeEx(self.vkey, scan, &state, &mut utf16, 4, None) };
            if units <= 0 {
                return untranslatable;
            }
            let mut chars = char::decode_utf16(utf16[..units as usize].iter().copied());
            let Some(character) = chars.next().and_then(Result::ok).map(u32::from) else {
                return untranslatable;
            };
            if chars.next().is_some() {
                return untranslatable;
            }
            match character {
                0x20..=0x7e | 0xa0..=0xff => character,
                0x100.. => 0x0100_0000 | character,
                _ => return untranslatable,
            }
        };
        Some(Request::Key {
            keysym: keysym as i32,
            modifiers,
        })
    }
}

fn is_plain_letter_vkey(vkey: u32, release: bool, ctrl: bool, alt: bool, win: bool) -> bool {
    !release && !ctrl && !alt && !win && (0x41..=0x5a).contains(&vkey)
}

#[cfg(test)]
mod tests {
    use super::is_plain_letter_vkey;

    #[test]
    fn plain_letter_excludes_releases_and_shortcut_modifiers() {
        assert!(is_plain_letter_vkey(0x41, false, false, false, false));
        assert!(is_plain_letter_vkey(0x5a, false, false, false, false));
        assert!(!is_plain_letter_vkey(0x41, true, false, false, false));
        assert!(!is_plain_letter_vkey(0x43, false, true, false, false)); // Ctrl+C
        assert!(!is_plain_letter_vkey(0x44, false, false, true, false)); // Alt+D
        assert!(!is_plain_letter_vkey(0x45, false, false, false, true)); // Win+E
        assert!(!is_plain_letter_vkey(0x20, false, false, false, false));
    }
}
