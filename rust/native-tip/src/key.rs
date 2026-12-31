use weasel_native_protocol::Request;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyboardState, ToUnicodeEx,
};

const SHIFT: i32 = 1;
const CONTROL: i32 = 1 << 2;
const ALT: i32 = 1 << 3;
const SUPER: i32 = 1 << 26;
const RELEASE: i32 = 1 << 30;
const KF_ALTDOWN: u32 = 1 << 29;
const KF_REPEAT: u32 = 1 << 30;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ModifierMask(u8);

impl ModifierMask {
    pub(crate) const EMPTY: Self = Self(0);
    pub(crate) const SHIFT: Self = Self(1 << 0);
    pub(crate) const CONTROL: Self = Self(1 << 1);
    pub(crate) const ALT: Self = Self(1 << 2);
    pub(crate) const SUPER: Self = Self(1 << 3);

    pub(crate) const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    pub(crate) const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub(crate) fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    #[cfg(test)]
    pub(crate) const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub(crate) const fn bits(self) -> u8 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ObservedModifiers {
    pressed_at_ms: [Option<u64>; 4],
}

impl ObservedModifiers {
    /// Covers fast shortcuts (e.g. Ctrl+C where Ctrl is released just before C is dequeued)
    /// and synthetic tests, while expiring stale modifiers if Windows drops a blur event.
    pub(crate) const GRACE_MS: u64 = 500;

    fn slot(bit: ModifierMask) -> Option<usize> {
        match bit {
            ModifierMask::SHIFT => Some(0),
            ModifierMask::CONTROL => Some(1),
            ModifierMask::ALT => Some(2),
            ModifierMask::SUPER => Some(3),
            _ => None,
        }
    }

    pub(crate) fn clear(&mut self) {
        self.pressed_at_ms = [None; 4];
    }

    pub(crate) fn record(&mut self, bit: ModifierMask, release: bool, now_ms: u64) {
        if let Some(slot) = Self::slot(bit) {
            self.pressed_at_ms[slot] = (!release).then_some(now_ms);
        }
    }

    pub(crate) fn remove_mask(&mut self, mask: ModifierMask) {
        for (slot, bit) in [
            (0, ModifierMask::SHIFT),
            (1, ModifierMask::CONTROL),
            (2, ModifierMask::ALT),
            (3, ModifierMask::SUPER),
        ] {
            if mask.contains(bit) {
                self.pressed_at_ms[slot] = None;
            }
        }
    }

    pub(crate) fn fresh_mask(&self, now_ms: u64) -> ModifierMask {
        let mut mask = ModifierMask::EMPTY;
        for (slot, bit) in [
            (0, ModifierMask::SHIFT),
            (1, ModifierMask::CONTROL),
            (2, ModifierMask::ALT),
            (3, ModifierMask::SUPER),
        ] {
            if self.pressed_at_ms[slot]
                .is_some_and(|at| now_ms.saturating_sub(at) <= Self::GRACE_MS)
            {
                mask.insert(bit);
            }
        }
        mask
    }
}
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ReconciledModifiers {
    shift: bool,
    control: bool,
    alt: bool,
    super_key: bool,
    strip_shift_for_unicode: bool,
    stale: ModifierMask,
}

impl ReconciledModifiers {
    fn rime_mask(self, release: bool) -> i32 {
        (i32::from(self.shift) * SHIFT)
            | (i32::from(self.control) * CONTROL)
            | (i32::from(self.alt) * ALT)
            | (i32::from(self.super_key) * SUPER)
            | (i32::from(release) * RELEASE)
    }
}

fn async_modifiers() -> ModifierMask {
    let down = |vk: i32| unsafe { GetAsyncKeyState(vk) } < 0;
    let mut mask = ModifierMask::EMPTY;
    if down(0x10) || down(0xa0) || down(0xa1) {
        mask.insert(ModifierMask::SHIFT);
    }
    if down(0x11) || down(0xa2) || down(0xa3) {
        mask.insert(ModifierMask::CONTROL);
    }
    if down(0x12) || down(0xa4) || down(0xa5) {
        mask.insert(ModifierMask::ALT);
    }
    if down(0x5b) || down(0x5c) {
        mask.insert(ModifierMask::SUPER);
    }
    mask
}

fn reconcile_modifiers(
    special: u32,
    release: bool,
    data: u32,
    state: &[u8; 256],
    async_down: ModifierMask,
    observed: ModifierMask,
) -> ReconciledModifiers {
    let down = |key: usize| state[key] & 0x80 != 0;
    let trust = |bit: ModifierMask| async_down.contains(bit) || observed.contains(bit);
    let mut stale = ModifierMask::EMPTY;

    let raw_shift = down(0x10) || down(0xa0) || down(0xa1);
    let shift = match special {
        0xffe1 => !release || (down(0xa1) && trust(ModifierMask::SHIFT)),
        0xffe2 => !release || (down(0xa0) && trust(ModifierMask::SHIFT)),
        _ => {
            if raw_shift && !trust(ModifierMask::SHIFT) {
                stale.insert(ModifierMask::SHIFT);
                false
            } else {
                raw_shift
            }
        }
    };

    let raw_control = down(0x11) || down(0xa2) || down(0xa3);
    let control = match special {
        0xffe3 => !release || (down(0xa3) && trust(ModifierMask::CONTROL)),
        0xffe4 => !release || (down(0xa2) && trust(ModifierMask::CONTROL)),
        _ => {
            if raw_control && !trust(ModifierMask::CONTROL) {
                stale.insert(ModifierMask::CONTROL);
                false
            } else {
                raw_control
            }
        }
    };

    let raw_alt = down(0x12) || down(0xa4) || down(0xa5);
    let has_lparam_flags = (data & 0x3fff_ffff) != 0;
    let alt = match special {
        0xffe9 => !release || (down(0xa5) && trust(ModifierMask::ALT)),
        0xffea => !release || (down(0xa4) && trust(ModifierMask::ALT)),
        _ => {
            // Returning via Alt+Tab from a fullscreen game can leave VK_MENU set in the thread's
            // synchronous keyboard table even after Alt is released. For non-Alt keys with a real
            // Win32 lParam, KF_ALTDOWN == 0 while GetAsyncKeyState says up proves Alt is stale.
            let lparam_denies_alt =
                has_lparam_flags && (data & KF_ALTDOWN) == 0 && !async_down.contains(ModifierMask::ALT);
            if raw_alt && (lparam_denies_alt || !trust(ModifierMask::ALT)) {
                stale.insert(ModifierMask::ALT);
                false
            } else {
                raw_alt
            }
        }
    };

    let raw_super = down(0x5b) || down(0x5c);
    let super_key = match special {
        0xffeb => !release || (down(0x5c) && trust(ModifierMask::SUPER)),
        0xffec => !release || (down(0x5b) && trust(ModifierMask::SUPER)),
        _ => {
            if raw_super && !trust(ModifierMask::SUPER) {
                stale.insert(ModifierMask::SUPER);
                false
            } else {
                raw_super
            }
        }
    };

    ReconciledModifiers {
        shift,
        control,
        alt,
        super_key,
        strip_shift_for_unicode: raw_shift && !shift,
        stale,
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

    pub(crate) fn modifier_bit(self) -> Option<ModifierMask> {
        match self.vkey {
            0x10 | 0xa0 | 0xa1 => Some(ModifierMask::SHIFT),
            0x11 | 0xa2 | 0xa3 => Some(ModifierMask::CONTROL),
            0x12 | 0xa4 | 0xa5 => Some(ModifierMask::ALT),
            0x5b | 0x5c => Some(ModifierMask::SUPER),
            _ => None,
        }
    }

    /// True on a key-down for a plain lowercase Latin letter (A-Z) without Shift/Ctrl/Alt/Win,
    /// used for privacy-safe fault logging so shortcuts and Shift+letter are not treated as plain text.
    pub(crate) fn is_letter_down(self, observed: ModifierMask) -> bool {
        let mut state = [0u8; 256];
        let (shift, ctrl, alt, win) = if unsafe { GetKeyboardState(&mut state) }.is_ok() {
            let mods = reconcile_modifiers(
                0,
                self.release,
                self.data,
                &state,
                async_modifiers(),
                observed,
            );
            (mods.shift, mods.control, mods.alt, mods.super_key)
        } else {
            let live = async_modifiers();
            (
                live.contains(ModifierMask::SHIFT),
                live.contains(ModifierMask::CONTROL),
                live.contains(ModifierMask::ALT),
                live.contains(ModifierMask::SUPER),
            )
        };
        is_plain_letter_vkey(self.vkey, self.release, shift, ctrl, alt, win)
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

    pub(crate) fn request(self, observed: ModifierMask) -> (Option<Request>, ModifierMask) {
        if self.vkey == 0x14 {
            let req = (self.release || self.data & KF_REPEAT == 0).then_some(Request::Disarm);
            return (req, ModifierMask::EMPTY);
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
        if unsafe { GetKeyboardState(&mut state) }.is_err() {
            return (None, ModifierMask::EMPTY);
        }
        if matches!(special, 0xffe1 | 0xffe2) && (state[0x14] & 0x80 != 0) {
            return (Some(Request::Disarm), ModifierMask::EMPTY);
        }
        let reconciled = reconcile_modifiers(
            special,
            self.release,
            self.data,
            &state,
            async_modifiers(),
            observed,
        );
        let modifiers = reconciled.rime_mask(self.release);

        let keysym = if special != 0 {
            special
        } else {
            let untranslatable = reconciled.shift.then_some(Request::Disarm);
            // Ignore Caps in Rime and leave the actual Windows keyboard state alone.
            // Preserve real Shift for punctuation and clear stale Shift so lowercase keys stay lowercase.
            for key in [0x11, 0x12, 0x14, 0xa2, 0xa3, 0xa4, 0xa5] {
                state[key] = 0;
            }
            if reconciled.strip_shift_for_unicode {
                for key in [0x10, 0xa0, 0xa1] {
                    state[key] = 0;
                }
            }
            let mut utf16 = [0; 8];
            // Bit 2 makes translation read-only, so a declined dead key still works in the app.
            let units = unsafe { ToUnicodeEx(self.vkey, scan, &state, &mut utf16, 4, None) };
            if units <= 0 {
                return (untranslatable, reconciled.stale);
            }
            let mut chars = char::decode_utf16(utf16[..units as usize].iter().copied());
            let Some(character) = chars.next().and_then(Result::ok).map(u32::from) else {
                return (untranslatable, reconciled.stale);
            };
            if chars.next().is_some() {
                return (untranslatable, reconciled.stale);
            }
            match character {
                0x20..=0x7e | 0xa0..=0xff => character,
                0x100.. => 0x0100_0000 | character,
                _ => return (untranslatable, reconciled.stale),
            }
        };
        (
            Some(Request::Key {
                keysym: keysym as i32,
                modifiers,
            }),
            reconciled.stale,
        )
    }
}

fn is_plain_letter_vkey(
    vkey: u32,
    release: bool,
    shift: bool,
    ctrl: bool,
    alt: bool,
    win: bool,
) -> bool {
    !release && !shift && !ctrl && !alt && !win && (0x41..=0x5a).contains(&vkey)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state_with(vkeys: &[usize]) -> [u8; 256] {
        let mut state = [0u8; 256];
        for &vk in vkeys {
            state[vk] = 0x80;
        }
        state
    }

    #[test]
    fn plain_letter_excludes_releases_and_shortcut_modifiers() {
        assert!(is_plain_letter_vkey(0x41, false, false, false, false, false));
        assert!(is_plain_letter_vkey(0x5a, false, false, false, false, false));
        assert!(!is_plain_letter_vkey(0x41, true, false, false, false, false));
        assert!(!is_plain_letter_vkey(0x41, false, true, false, false, false)); // Shift+A
        assert!(!is_plain_letter_vkey(0x43, false, false, true, false, false)); // Ctrl+C
        assert!(!is_plain_letter_vkey(0x44, false, false, false, true, false)); // Alt+D
        assert!(!is_plain_letter_vkey(0x45, false, false, false, false, true)); // Win+E
        assert!(!is_plain_letter_vkey(0x20, false, false, false, false, false));
    }

    #[test]
    fn strips_stale_modifiers_left_by_fullscreen_alt_tab_or_win_switch() {
        // Real WM_KEYDOWN for 'a' (scan 0x1e, repeat 1, KF_ALTDOWN = 0) while thread
        // GetKeyboardState still has stale Alt/Win/Ctrl/Shift bits after fullscreen switch.
        let lparam = (0x1eu32 << 16) | 1;
        let state = state_with(&[0x10, 0x11, 0x12, 0x5b]);
        let r = reconcile_modifiers(0, false, lparam, &state, ModifierMask::EMPTY, ModifierMask::EMPTY);
        assert_eq!(r.rime_mask(false), 0);
        assert!(r.strip_shift_for_unicode);
        assert_eq!(
            r.stale,
            ModifierMask::SHIFT
                .union(ModifierMask::CONTROL)
                .union(ModifierMask::ALT)
                .union(ModifierMask::SUPER)
        );
    }

    #[test]
    fn lparam_without_altdown_strips_alt_even_if_blur_was_missed() {
        // User pressed Alt in browser before Alt+Tab to fullscreen game, and Windows dropped
        // OnKillThreadFocus so `observed` still holds ALT. On return, physical Alt is up and
        // lParam KF_ALTDOWN is 0.
        let lparam = (0x1eu32 << 16) | 1;
        let state = state_with(&[0x12, 0xa4]);
        let r = reconcile_modifiers(0, false, lparam, &state, ModifierMask::EMPTY, ModifierMask::ALT);
        assert!(!r.alt);
        assert_eq!(r.rime_mask(false), 0);
        assert_eq!(r.stale, ModifierMask::ALT);
    }

    #[test]
    fn preserves_real_fast_shortcuts_and_held_across_focus_modifiers() {
        let lparam = (0x2eu32 << 16) | 1;
        // Fast Ctrl+C: Ctrl was observed in this focus session even though released before dequeue.
        let ctrl_state = state_with(&[0x11, 0xa2]);
        let r = reconcile_modifiers(0, false, lparam, &ctrl_state, ModifierMask::EMPTY, ModifierMask::CONTROL);
        assert!(r.control);
        assert_eq!(r.rime_mask(false), CONTROL);
        assert!(r.stale.is_empty());

        // Shift held across window focus switch: GetAsyncKeyState reports it physically down.
        let shift_state = state_with(&[0x10, 0xa0]);
        let r = reconcile_modifiers(0, false, lparam, &shift_state, ModifierMask::SHIFT, ModifierMask::EMPTY);
        assert!(r.shift);
        assert!(!r.strip_shift_for_unicode);
        assert_eq!(r.rime_mask(false), SHIFT);
        assert!(r.stale.is_empty());

        // Real Alt+A has KF_ALTDOWN set in lParam.
        let alt_state = state_with(&[0x12, 0xa4]);
        let r = reconcile_modifiers(0, false, lparam | KF_ALTDOWN, &alt_state, ModifierMask::ALT, ModifierMask::ALT);
        assert!(r.alt);
        assert_eq!(r.rime_mask(false), ALT);
        assert!(r.stale.is_empty());
    }

    #[test]
    fn observed_modifiers_expire_after_grace_window_when_blur_was_missed() {
        let mut obs = ObservedModifiers::default();
        obs.record(ModifierMask::SUPER, false, 1_000);
        assert!(obs.fresh_mask(1_200).contains(ModifierMask::SUPER));
        assert!(obs.fresh_mask(1_500).contains(ModifierMask::SUPER));
        assert!(!obs.fresh_mask(1_501).contains(ModifierMask::SUPER));

        obs.record(ModifierMask::CONTROL, false, 2_000);
        obs.record(ModifierMask::CONTROL, true, 2_050);
        assert!(!obs.fresh_mask(2_060).contains(ModifierMask::CONTROL));
    }

    #[test]
    fn solo_shift_tap_press_and_release_unaffected() {
        let empty = [0u8; 256];
        let down = reconcile_modifiers(0xffe1, false, 0x002a_0001, &empty, ModifierMask::EMPTY, ModifierMask::EMPTY);
        assert!(down.shift);
        assert_eq!(down.rime_mask(false), SHIFT);

        let up = reconcile_modifiers(0xffe1, true, 0xc02a_0001, &empty, ModifierMask::EMPTY, ModifierMask::EMPTY);
        assert!(!up.shift);
        assert_eq!(up.rime_mask(true), RELEASE);
    }
}
