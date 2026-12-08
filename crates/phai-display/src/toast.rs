//! Toast (ข้อความสั้น): a few words under the menu bar for a moment (ภาษาไทย (เกษมณี), a screenshot
//! saved, a program removed). Phai Studio made this file once; it is yours. The form itself is in
//! toast_ui.rs, which Phai Studio writes from toast.phf.
//!
//! It was drawn in shell.rs's code first (`toast`, a button's water with words in it); it is now the
//! form's one button, drawn by phai-surface (the owner, 2026-12-08: "ทุกอย่าง ต้องออกจาก phai studio
//! ทั้งหมด"). This file says its words and where it stands: as wide as its words, in the middle under
//! the menu bar, dropping in from under it as the spring `@toast` goes from 0 to 1 (main.rs).

use crate::canvas::Rect;
use crate::shell;
use crate::toast_ui::{ToastEvents, FORM};
use phai_surface::{Live, Painter};

/// The form's events: none (a toast is not pressed).
#[derive(Default)]
pub struct Toast {}

impl ToastEvents for Toast {}

/// The button's id in the form (toast.phf).
pub const ID: &str = "toast";

/// The words' size, as a button's words are (to measure how wide the toast is).
pub const SIZE: f32 = 13.5;

/// Where the toast stands on a screen `w` wide with words `words_w` wide: 18 on each side of them,
/// 30 high, in the middle 14 under the menu bar; `drop` 0 is 44 higher (dropping in), 1 in place.
/// Never wider than the screen less 8 on each side (its words cut there).
pub fn area(w: i32, words_w: i32, drop: f32) -> Rect {
    let drop = if drop.is_finite() { drop.clamp(-1.0, 2.0) } else { 1.0 };
    let tw = (words_w.max(0) + 36).min((w - 16).max(36));
    Rect::new((w - tw) / 2, shell::menubar_h() + 14 - ((1.0 - drop) * 44.0) as i32, tw, 30)
}

/// The form's state with `words` (the desktop's language for the form's own; the words are the
/// program's).
pub fn live(words: &str) -> Live {
    let mut live = Live { css: crate::toast_ui::sheet(), ..Live::default() };
    crate::toast_ui::set_language(&mut live, &phai_surface::words::language());
    live.text.insert(ID.into(), words.to_string());
    live
}

/// The toast with `words` drawn on a screen `w` wide, `drop` of the way in (nothing for no words).
pub fn draw(p: &mut dyn Painter, w: i32, words: &str, drop: f32) {
    if words.trim().is_empty() {
        return;
    }
    let ww = p.width(words, SIZE, false) as i32;
    phai_surface::draw(p, &FORM, shell::to_surface(area(w, ww, drop)), &live(words), None);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In the middle under the menu bar, as wide as its words; dropping in from above; on a narrow
    /// screen kept on it.
    #[test]
    fn a_toast_under_the_bar() {
        let r = area(1280, 100, 1.0);
        assert_eq!((r.x + r.w / 2, r.y, r.w, r.h), (640, shell::menubar_h() + 14, 136, 30));
        assert_eq!(area(1280, 100, 0.0).y, r.y - 44);
        assert_eq!(area(1280, 100, f32::NAN), r);
        let narrow = area(320, 2000, 1.0);
        assert!(narrow.x >= 8 && narrow.right() <= 312, "{narrow:?}");
        assert_eq!(area(1280, -5, 1.0).w, 36);
    }
}
