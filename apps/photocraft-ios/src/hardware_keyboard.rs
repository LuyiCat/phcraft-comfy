//! Hardware keyboard events and docked-software-keyboard avoidance from `PCHardwareKeyboard.m`.
//!
//! The ObjC bridge owns UIKit's event stream and reports HID usage codes; this module translates
//! them into the same egui events winit emits on desktop. Ordinary printable keys are intentionally
//! left to `UIKeyInput`/`PCTextInput`, so this queue normally carries navigation, function keys and
//! modified shortcuts only.

use std::sync::Mutex;

use egui::{Key, Modifiers, RawInput};

struct QueuedKey {
    event: egui::Event,
    /// A letter/number/punctuation key whose unmodified text UIKit already inserted.
    textual: bool,
}

#[derive(Default)]
struct State {
    connected: bool,
    keys: Vec<QueuedKey>,
    modifiers: Modifiers,
    reported_modifiers: Modifiers,
    soft_keyboard_overlap: f32,
}

fn state() -> &'static Mutex<State> {
    static STATE: Mutex<State> =
        Mutex::new(State { connected: false, keys: Vec::new(), modifiers: Modifiers::NONE, reported_modifiers: Modifiers::NONE, soft_keyboard_overlap: 0.0 });
    &STATE
}

fn with_state(f: impl FnOnce(&mut State)) {
    if let Ok(mut state) = state().lock() {
        f(&mut state);
    }
}

pub fn connected() -> bool {
    state().lock().map(|s| s.connected).unwrap_or(false)
}

/// Apply one frame's state before egui processes input. `text_editing` suppresses printable-key
/// events while a field or the Type tool owns text; command/control shortcuts still pass through.
pub fn drain(raw: &mut RawInput, text_editing: bool) {
    let (keys, modifiers_changed) = state()
        .lock()
        .map(|mut s| {
            let changed = s.modifiers != s.reported_modifiers;
            s.reported_modifiers = s.modifiers;
            (std::mem::take(&mut s.keys), changed.then_some(s.modifiers))
        })
        .unwrap_or_default();
    if let Some(modifiers) = modifiers_changed {
        raw.events.push(egui::Event::ModifiersChanged(modifiers));
    }
    for queued in keys {
        if std::env::var_os("PHOTOCRAFT_DEBUG_KEYBOARD").is_some()
            && let egui::Event::Key { key, pressed, modifiers, .. } = &queued.event
        {
            eprintln!("PCRUST key={key:?} pressed={pressed} text_editing={text_editing} mods={modifiers:?} textual={}", queued.textual);
        }
        if text_editing && queued.textual {
            let allowed = match &queued.event {
                egui::Event::Key { modifiers, .. } => modifiers.command || modifiers.ctrl || modifiers.alt,
                _ => false,
            };
            if !allowed {
                continue;
            }
        }
        if text_editing
            && let egui::Event::Key { key: Key::Backspace, modifiers, .. } = &queued.event
            && !modifiers.command
            && !modifiers.ctrl
            && !modifiers.alt
        {
            // UIKit's deleteBackward already updates the text mirror and calls pc_ime_backspace.
            continue;
        }
        raw.events.push(queued.event);
    }
}

/// The keyboard overlap in UIKit points. The shell divides it by egui's zoom factor before applying
/// it, matching egui-winit's conversion of the ordinary safe-area insets.
#[cfg(target_os = "ios")]
pub fn apply_keyboard_inset(raw: &mut RawInput, zoom: f32) {
    let overlap = state().lock().map(|s| s.soft_keyboard_overlap).unwrap_or(0.0);
    if overlap <= 0.0 || !zoom.is_finite() || zoom <= 0.0 {
        return;
    }
    let bottom = overlap / zoom;
    // egui's root Ui is built from `screen_rect`, not `content_rect`; safe-area insets only affect
    // helpers and a few bars. Shorten the root rect itself so every panel, dock and modal shares
    // the reduced area above the keyboard. UIKit's overlap is measured from the physical screen
    // bottom, so subtract it from the full rect (not from the already-safe content rect).
    if let Some(rect) = raw.screen_rect.as_mut() {
        let new_bottom = (rect.bottom() - bottom).max(rect.top() + 120.0).min(rect.bottom());
        rect.max.y = new_bottom;
    }
    if let Some(insets) = raw.safe_area_insets.as_mut() {
        insets.0.bottom = 0.0;
    }
}

fn modifiers(bits: i32) -> Modifiers {
    let shift = bits & 1 != 0;
    let alt = bits & 2 != 0;
    let ctrl = bits & 4 != 0;
    let command = bits & 8 != 0;
    Modifiers { alt, ctrl, shift, mac_cmd: command, command }
}

/// USB HID keyboard usage (the values in UIKeyConstants.h) to egui's logical key.
fn key(usage: i32) -> Option<Key> {
    use Key::*;
    Some(match usage {
        0x04 => A,
        0x05 => B,
        0x06 => C,
        0x07 => D,
        0x08 => E,
        0x09 => F,
        0x0A => G,
        0x0B => H,
        0x0C => I,
        0x0D => J,
        0x0E => K,
        0x0F => L,
        0x10 => M,
        0x11 => N,
        0x12 => O,
        0x13 => P,
        0x14 => Q,
        0x15 => R,
        0x16 => S,
        0x17 => T,
        0x18 => U,
        0x19 => V,
        0x1A => W,
        0x1B => X,
        0x1C => Y,
        0x1D => Z,
        0x1E => Num1,
        0x1F => Num2,
        0x20 => Num3,
        0x21 => Num4,
        0x22 => Num5,
        0x23 => Num6,
        0x24 => Num7,
        0x25 => Num8,
        0x26 => Num9,
        0x27 => Num0,
        0x28 | 0x58 => Enter,
        0x29 => Escape,
        0x2A => Backspace,
        0x2B => Tab,
        0x2C => Space,
        0x2D => Minus,
        0x2E => Equals,
        0x2F => OpenBracket,
        0x30 => CloseBracket,
        0x31 => Backslash,
        0x33 => Semicolon,
        0x34 => Quote,
        0x35 => Backtick,
        0x36 => Comma,
        0x37 => Period,
        0x38 => Slash,
        0x3A => F1,
        0x3B => F2,
        0x3C => F3,
        0x3D => F4,
        0x3E => F5,
        0x3F => F6,
        0x40 => F7,
        0x41 => F8,
        0x42 => F9,
        0x43 => F10,
        0x44 => F11,
        0x45 => F12,
        0x46 => PrintScreen,
        0x47 => ScrollLock,
        0x48 => Pause,
        0x49 => Insert,
        0x4A => Home,
        0x4B => PageUp,
        0x4C => Delete,
        0x4D => End,
        0x4E => PageDown,
        0x4F => ArrowRight,
        0x50 => ArrowLeft,
        0x51 => ArrowDown,
        0x52 => ArrowUp,
        0x54 => Slash,
        // HID 0x55 (numpad *) has no distinct egui key; the text input path handles it.
        0x56 => Minus,
        0x57 => Plus,
        0x59 => Num1,
        0x5A => Num2,
        0x5B => Num3,
        0x5C => Num4,
        0x5D => Num5,
        0x5E => Num6,
        0x5F => Num7,
        0x60 => Num8,
        0x61 => Num9,
        0x62 => Num0,
        0x63 => Period,
        0x68 => F13,
        0x69 => F14,
        0x6A => F15,
        0x6B => F16,
        0x6C => F17,
        0x6D => F18,
        0x6E => F19,
        0x76 => Menu,
        _ => return None,
    })
}

fn is_textual_usage(usage: i32) -> bool {
    // Only keys whose character UIKit's UIKeyInput inserts. Return, Escape, Backspace, Tab,
    // Space and the navigation cluster are not in these ranges: they must still reach egui so
    // single-line fields commit, Tab moves focus, and dialogs respond to Escape/Enter.
    matches!(usage, 0x04..=0x27 | 0x2D..=0x38 | 0x54 | 0x55 | 0x56 | 0x57 | 0x59..=0x63)
}

#[unsafe(no_mangle)]
extern "C" fn pc_hardware_key(usage: i32, pressed: i32, repeat: i32, modifier_bits: i32) {
    let Some(key) = key(usage) else { return };
    let modifiers = modifiers(modifier_bits);
    let event = egui::Event::Key { key, physical_key: Some(key), pressed: pressed != 0, repeat: repeat != 0, modifiers };
    with_state(|s| {
        s.connected = true;
        s.modifiers = modifiers;
        s.keys.push(QueuedKey { event, textual: is_textual_usage(usage) });
    });
}

#[unsafe(no_mangle)]
extern "C" fn pc_hardware_modifiers(modifier_bits: i32) {
    with_state(|s| s.modifiers = modifiers(modifier_bits));
}

#[unsafe(no_mangle)]
extern "C" fn pc_keyboard_connection(connected: i32) {
    with_state(|s| s.connected = connected != 0);
}

#[unsafe(no_mangle)]
extern "C" fn pc_soft_keyboard_overlap(points: f64) {
    with_state(|s| s.soft_keyboard_overlap = (points as f32).max(0.0));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hid_navigation_and_letters_map_to_egui_keys() {
        assert_eq!(key(0x04), Some(Key::A));
        assert_eq!(key(0x1D), Some(Key::Z));
        assert_eq!(key(0x28), Some(Key::Enter));
        assert_eq!(key(0x29), Some(Key::Escape));
        assert_eq!(key(0x2B), Some(Key::Tab));
        assert_eq!(key(0x4F), Some(Key::ArrowRight));
        assert_eq!(key(0x52), Some(Key::ArrowUp));
        assert_eq!(key(0x3A), Some(Key::F1));
        assert_eq!(key(0x6E), Some(Key::F19));
        assert_eq!(key(0x01), None);
    }

    #[test]
    fn navigation_keys_are_not_suppressed_as_inserted_text() {
        assert!(is_textual_usage(0x04), "A");
        assert!(is_textual_usage(0x1E), "digit 1");
        assert!(!is_textual_usage(0x28), "Return");
        assert!(!is_textual_usage(0x29), "Escape");
        assert!(!is_textual_usage(0x2A), "Backspace has its own guard");
        assert!(!is_textual_usage(0x2B), "Tab");
        assert!(!is_textual_usage(0x2C), "Space");
        assert!(!is_textual_usage(0x4F), "arrows");
    }

    #[test]
    fn command_modifiers_keep_their_identity() {
        let mods = modifiers(8 | 1);
        assert!(mods.command && mods.mac_cmd && mods.shift);
        assert!(!mods.ctrl && !mods.alt);
        assert!(modifiers(4).ctrl);
        assert!(modifiers(2).alt);
    }

    #[cfg(target_os = "ios")]
    #[test]
    fn docked_keyboard_shrinks_root_rect_in_egui_points() {
        let _guard = test_lock();
        with_state(|s| s.soft_keyboard_overlap = 340.0);
        let mut raw = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 768.0))), ..Default::default() };
        apply_keyboard_inset(&mut raw, 2.0);
        let rect = raw.screen_rect.unwrap();
        assert_eq!(rect.bottom(), 598.0);
        assert_eq!(rect.top(), 0.0);
        with_state(|s| s.soft_keyboard_overlap = 0.0);
    }

    #[cfg(target_os = "ios")]
    static TEST_MUTEX: Mutex<()> = Mutex::new(());
    #[cfg(target_os = "ios")]
    fn test_lock() -> std::sync::MutexGuard<'static, ()> {
        TEST_MUTEX.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
