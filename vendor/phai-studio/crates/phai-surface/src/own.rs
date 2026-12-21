//! A text area drawn and driven by a library of its own ([`Own`]): phai-editor's code editor on a
//! drawn form (Linux, and a drawn window on Windows), the same editor Windows shows as a window of its
//! own. The form keeps the control's place, its focus and its turn in Tab's order; what is inside it -
//! its lines, its colours, its caret, the keys and the pointer - is the library's. The program's
//! `TextBox` calls (`text`, `set_text`, `select`, `paste_text`) reach it through [`Own`] too, so a
//! program's code is the same on both systems.
//!
//! What it must bear: the control lives in [`crate::Live::owned`], which is cloned with the rest of
//! `Live` every frame: an [`Owned`] is a shared handle (`Arc`), so a file of 100,000 lines is never
//! copied by a frame, only pointed at.

use std::any::Any;
use std::sync::{Arc, Mutex};

use crate::theme::Theme;
use crate::{Painter, Rect};

/// A key for the control with the keyboard, as Windows names it: its virtual-key code (`0x25` ←,
/// `0x41` A), and Ctrl, Shift and Alt as held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnKey {
    pub vk: u16,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// What the control did with a key, a letter or the pointer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OwnDid {
    /// It took it: nothing else hears it (a key the control does not take is the form's, Escape,
    /// a program's shortcut).
    pub took: bool,
    /// Its words changed (the program hears `TextChanged`).
    pub changed: bool,
    /// Words to put on the clipboard (Ctrl+C, Ctrl+X).
    pub copy: Option<String>,
    /// It wants the clipboard's words (Ctrl+V, Shift+Insert): given back by [`Own::paste`].
    pub paste: bool,
    /// Something to tell its program (the editor's own codes, as a Windows control's notification).
    pub tell: Option<u16>,
}

impl OwnDid {
    /// Taken, nothing more.
    pub fn took() -> OwnDid {
        OwnDid { took: true, ..OwnDid::default() }
    }
    /// Taken, its words changed.
    pub fn changed() -> OwnDid {
        OwnDid { took: true, changed: true, ..OwnDid::default() }
    }
}

/// How it is drawn now: with the keyboard or not, the time (a caret's blink), the theme's colours.
#[derive(Debug, Clone, Copy)]
pub struct OwnLook<'a> {
    pub focused: bool,
    pub phase: f32,
    pub theme: &'a Theme,
    /// The size of its words as the form says (0: its own).
    pub font_size: i32,
}

/// A control drawn and driven by a library ([`crate::Live::owned`]).
pub trait Own: Send {
    /// Draws itself into `r`.
    fn draw(&mut self, p: &mut dyn Painter, r: Rect, look: &OwnLook);
    /// What it shows over everything else (a list of words under its caret); `area` is the window's.
    fn draw_over(&mut self, p: &mut dyn Painter, r: Rect, area: Rect, look: &OwnLook) {
        let _ = (p, r, area, look);
    }
    /// A key, while it has the keyboard.
    fn key(&mut self, p: &mut dyn Painter, r: Rect, k: OwnKey) -> OwnDid;
    /// Letters typed (a key's letter, or an input method's word).
    fn type_text(&mut self, p: &mut dyn Painter, r: Rect, s: &str) -> OwnDid;
    /// The pointer pressed at (x, y) in `r`: `clicks` 1, 2 (a word) or 3 (a line); Shift held.
    fn press(&mut self, p: &mut dyn Painter, r: Rect, x: i32, y: i32, clicks: u32, shift: bool) -> OwnDid;
    /// The pointer moved with the button held since [`Own::press`].
    fn drag(&mut self, p: &mut dyn Painter, r: Rect, x: i32, y: i32) -> OwnDid;
    /// The button let go.
    fn release(&mut self) {}
    /// The button let go, and what that did: a control that changes only when let go (Studio's design surface
    /// puts a control drawn from the Toolbox there then) says so, and its program hears `TextChanged`.
    fn release_did(&mut self) -> OwnDid {
        self.release();
        OwnDid::default()
    }
    /// The wheel: `lines` down (up when negative); Ctrl: larger or smaller words.
    fn wheel(&mut self, r: Rect, lines: i32, ctrl: bool) -> OwnDid;
    /// The pointer over it without a button (a tip's place); true when it should be drawn again.
    fn hover(&mut self, p: &mut dyn Painter, r: Rect, x: i32, y: i32) -> bool {
        let _ = (p, r, x, y);
        false
    }
    /// A row of a list dragged over it (Studio's Toolbox over its design surface): `what` is the row's words; true
    /// when it should be drawn again (where it would land). A control that takes no drops says nothing.
    fn drop_over(&mut self, p: &mut dyn Painter, r: Rect, x: i32, y: i32, what: &str) -> bool {
        let _ = (p, r, x, y, what);
        false
    }
    /// The row dragged went off it, or was let go elsewhere: what it showed for it put away.
    fn drop_left(&mut self) {}
    /// The row dragged let go at (x, y) over it: what it did (changed: its program hears `TextChanged`).
    fn dropped(&mut self, p: &mut dyn Painter, r: Rect, x: i32, y: i32, what: &str) -> OwnDid {
        let _ = (p, r, x, y, what);
        OwnDid::default()
    }
    /// The clipboard's words, after it asked for them ([`OwnDid::paste`]).
    fn paste(&mut self, s: &str) -> OwnDid;
    /// The keyboard came or went.
    fn focus(&mut self, on: bool) {
        let _ = on;
    }
    /// Its words, lines ending in `\n`.
    fn text(&self) -> String;
    /// Its words all changed (the caret at the start, nothing to undo past it).
    fn set_text(&mut self, s: &str);
    /// The words chosen, as byte offsets into [`Own::text`] (start, end; equal: the caret).
    fn selection(&self) -> (usize, usize);
    /// Chooses from byte `a` to byte `b` (the caret at `b`), kept in view.
    fn select(&mut self, a: usize, b: usize);
    /// Words in place of those chosen (the caret after them), as one step to undo.
    fn replace_selection(&mut self, s: &str);
    /// It, to be asked for as what it is (phai-editor's own calls).
    fn as_any(&mut self) -> &mut dyn Any;
}

/// A control of [`Own`]'s, shared by every copy of `Live` (it is cloned each frame).
#[derive(Clone)]
pub struct Owned(pub Arc<Mutex<Box<dyn Own>>>);

impl Owned {
    pub fn new(o: Box<dyn Own>) -> Owned {
        Owned(Arc::new(Mutex::new(o)))
    }
    /// It, to use: a lock a panic once left is taken back (the control's state is still whole).
    pub fn lock(&self) -> std::sync::MutexGuard<'_, Box<dyn Own>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl std::fmt::Debug for Owned {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Owned")
    }
}
