//! The mouse and the keyboard for a window's program on Linux: MouseDown, MouseMove, MouseUp, MouseWheel,
//! MouseEnter, MouseLeave and DoubleClick of a panel, a picture or a label, and the form's own KeyDown, KeyUp and
//! KeyPress (KeyPreview), as on Windows. The window's side ([`crate::os::Os`]) finds the control and says what
//! happened; here is what is heard, and how the program's method is run with it.
//!
//! What if:
//! - a button is held and the pointer leaves the control: its moves and its letting go are still the control's;
//! - a menu or a box opens while a button is held: the control is told it was let go;
//! - the keyboard goes to another window with keys held: each is told let go, so none stays down;
//! - a key is let go while the program waits (a box it opened): told once it no longer does.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use crate::os::events::{KeyPressEventArgs, MouseButton, MouseEventArgs, Pen};
use crate::os::form::{has_handler, run_handler, WORLD};
use crate::os::win::HWND;

/// What the program of a window hears beyond clicks and typing, by its controls' ids: so a window whose program
/// hears no mouse sends it none.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Hears {
    /// The controls it draws itself (Paint).
    pub paints: Vec<String>,
    /// Those that hear the mouse.
    pub mouse: HashSet<String>,
    /// Those that hear a key go up.
    pub keyup: HashSet<String>,
    /// The form's own keys: heard whichever control has the keyboard (KeyPreview), or only while none has.
    pub keys: bool,
    pub preview: bool,
}

/// The events of the mouse [`Hears::mouse`] is made from.
const MOUSE: [&str; 6] = ["mousedown", "mouseup", "mousemove", "wheel", "mouseenter", "mouseleave"];

pub(crate) fn hears(win: u32) -> Hears {
    WORLD.with(|w| {
        let w = w.borrow();
        let mut out = Hears { preview: w.key_preview.contains(&win), ..Hears::default() };
        for (h, event) in w.handlers.keys() {
            if *h == win {
                out.keys |= matches!(event.as_str(), "keydown" | "keyup" | "keypress");
                continue;
            }
            let Some(c) = w.ctls.get((*h as usize).wrapping_sub(1)).filter(|c| c.window == win && !c.kind.is_empty()) else { continue };
            match event.as_str() {
                "paint" => out.paints.push(c.id.clone()),
                "keyup" => drop(out.keyup.insert(c.id.clone())),
                e if MOUSE.contains(&e) => drop(out.mouse.insert(c.id.clone())),
                _ => {}
            }
        }
        out.paints.sort();
        out
    })
}

/// Whether control `h` hears the mouse itself: its Click then comes from its own presses, in their order
/// (MouseDown, Click, MouseUp), not from phai-surface's.
pub(crate) fn hears_mouse(w: &crate::os::form::World, h: u32) -> bool {
    MOUSE.iter().any(|e| w.handlers.contains_key(&(h, e.to_string())))
}

/// What the mouse did, as the window says it: copied into the args each method is given.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Mouse {
    pub x: i32,
    pub y: i32,
    pub button: MouseButton,
    pub ctrl: bool,
    pub shift: bool,
    pub delta: i32,
}

thread_local! {
    static MOUSE_NOW: std::cell::Cell<Option<Mouse>> = const { std::cell::Cell::new(None) };
    static PRESS_NOW: RefCell<Option<Rc<KeyPressEventArgs>>> = const { RefCell::new(None) };
}

/// Runs `f` with each `event` of the mouse on control `h`: `mousedown`, `mouseup`, `mousemove`.
pub(crate) fn on_mouse(h: HWND, event: &str, mut f: impl FnMut(&MouseEventArgs) + 'static) {
    crate::os::form::on(h, event, move || {
        if let Some(m) = MOUSE_NOW.with(|n| n.get()) {
            f(&MouseEventArgs { x: m.x, y: m.y, button: m.button, ctrl: m.ctrl, shift: m.shift, delta: m.delta, pen: None::<Pen> });
        }
    });
}

/// The mouse's `event` told to control `h`; true when it hears it.
pub(crate) fn mouse(h: HWND, event: &'static str, m: Mouse) -> bool {
    if !has_handler(h, event) {
        return false;
    }
    MOUSE_NOW.with(|n| n.set(Some(m)));
    run_handler(h, event);
    MOUSE_NOW.with(|n| n.set(None));
    true
}

/// Runs `f` with each letter typed, for `h` (a form).
pub(crate) fn on_key_press(h: HWND, mut f: impl FnMut(&KeyPressEventArgs) + 'static) {
    crate::os::form::on(h, "keypress", move || {
        let now = PRESS_NOW.with(|n| n.borrow().clone());
        if let Some(a) = now {
            f(&a);
        }
    });
}

/// Letter `ch` typed, told to `h`: (whether it hears letters, whether it kept this one).
pub(crate) fn key_press(h: HWND, ch: char) -> (bool, bool) {
    if !has_handler(h, "keypress") {
        return (false, false);
    }
    let a = Rc::new(KeyPressEventArgs { ch, ..Default::default() });
    PRESS_NOW.with(|n| *n.borrow_mut() = Some(a.clone()));
    run_handler(h, "keypress");
    PRESS_NOW.with(|n| n.borrow_mut().take());
    (true, a.handled())
}

/// The button an evdev code names.
pub(crate) fn button_of(code: u32) -> MouseButton {
    match code as u16 {
        c if c == phai_input::BTN_LEFT => MouseButton::Left,
        c if c == phai_input::BTN_RIGHT => MouseButton::Right,
        c if c == phai_input::BTN_MIDDLE => MouseButton::Middle,
        _ => MouseButton::None,
    }
}

/// Windows' code for the key at evdev `code` (linux/input-event-codes.h), by its place, whatever the language:
/// 0x41 for the key with A on it, in Thai too, as Windows' Kedmanee layout has it; 0: none.
pub(crate) fn vk_of(code: u16) -> u16 {
    match code {
        1 => 0x1B,
        2..=10 => 0x31 + (code - 2),
        11 => 0x30,
        12 => 0xBD,
        13 => 0xBB,
        14 => 0x08,
        15 => 0x09,
        26 => 0xDB,
        27 => 0xDD,
        28 | 96 => 0x0D,
        29 | 97 => 0x11,
        39 => 0xBA,
        40 => 0xDE,
        41 => 0xC0,
        42 | 54 => 0x10,
        43 => 0xDC,
        51 => 0xBC,
        52 => 0xBE,
        53 => 0xBF,
        55 => 0x6A,
        56 | 100 => 0x12,
        57 => 0x20,
        58 => 0x14,
        59..=68 => 0x70 + (code - 59),
        69 => 0x90,
        70 => 0x91,
        71..=73 => 0x67 + (code - 71),
        74 => 0x6D,
        75..=77 => 0x64 + (code - 75),
        78 => 0x6B,
        79..=81 => 0x61 + (code - 79),
        82 => 0x60,
        83 => 0x6E,
        86 => 0xE2,
        87 => 0x7A,
        88 => 0x7B,
        98 => 0x6F,
        99 => 0x2C,
        102 => 0x24,
        103 => 0x26,
        104 => 0x21,
        105 => 0x25,
        106 => 0x27,
        107 => 0x23,
        108 => 0x28,
        109 => 0x22,
        110 => 0x2D,
        111 => 0x2E,
        119 => 0x13,
        125 => 0x5B,
        126 => 0x5C,
        127 => 0x5D,
        183..=194 => 0x7C + (code - 183),
        _ => match phai_input::US.char(code, false) {
            Some(c) if c.is_ascii_alphabetic() => c.to_ascii_uppercase() as u16,
            _ => 0,
        },
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn keys_have_windows_codes_by_their_place() {
        let vk = super::vk_of;
        for (code, want) in [(30u16, b'A' as u16), (44, b'Z' as u16), (2, b'1' as u16), (11, b'0' as u16), (59, 0x70), (88, 0x7B), (103, 0x26), (111, 0x2E), (56, 0x12), (29, 0x11), (82, 0x60), (71, 0x67), (73, 0x69), (500, 0)] {
            assert_eq!(vk(code), want, "evdev {code}");
        }
        // each key on the board its own code: none told as another
        let mut seen = std::collections::HashMap::new();
        for code in 1..=127u16 {
            let v = vk(code);
            if v == 0 || matches!(code, 96 | 97 | 54 | 100) {
                continue;
            }
            assert!(seen.insert(v, code).is_none(), "0x{v:02X} twice, at {code}");
        }
    }
}
