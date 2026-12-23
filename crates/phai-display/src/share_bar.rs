//! มีคนเข้ามาช่วยเครื่องนี้ (ShareBar): what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in share_bar_ui.rs, which Phai Studio writes from share_bar.phf.
//!
//! While a helper is connected (crate::share), the strip at the top in the middle: who and since when, seeing
//! or controlling, Win+Esc, หยุด. It asks nothing; main.rs draws it after everything else (programs' windows,
//! full-screen ones, the lock screen), so nothing covers it, and a press on หยุด ends the session.

use crate::canvas::Rect;
use crate::share::Bar;
use crate::share_bar_ui::{ShareBarEvents, FORM};
use crate::shell;
use phai_surface::{Live, Painter};

#[derive(Default)]
pub struct ShareBar {}

impl ShareBarEvents for ShareBar {}

/// Where it stands on a screen `w` wide: in the middle, just under the menu bar.
pub fn area(w: i32) -> Rect {
    let (fw, fh) = (FORM.size[0], FORM.size[1]);
    Rect::new(((w - fw) / 2).max(0), shell::menubar_h() + 6, fw, fh)
}

/// Its words for `b`, in Thai or English: (state, hint).
pub fn words(b: &Bar, en: bool) -> (String, String) {
    if let Some(w) = &b.words {
        return w.clone();
    }
    let who = if b.who.is_empty() { if en { "A helper" } else { "ผู้ช่วย" }.to_string() } else { b.who.clone() };
    let state = match (b.control, en) {
        (true, false) => format!("{who} กำลังควบคุมเครื่องนี้"),
        (false, false) => format!("{who} กำลังดูหน้าจอนี้"),
        (true, true) => format!("{who} is controlling this machine"),
        (false, true) => format!("{who} is seeing this screen"),
    };
    let hint = if en { format!("Since {} · Win+Esc stops at once", b.since) } else { format!("ตั้งแต่ {} · Win+Esc หยุดทันที", b.since) };
    (state, hint)
}

pub fn live(b: &Bar) -> Live {
    let mut live = Live { css: crate::share_bar_ui::sheet(), ..Live::default() };
    let lang = phai_surface::words::language();
    crate::share_bar_ui::set_language(&mut live, &lang);
    let (state, hint) = words(b, lang == "en");
    live.text.insert("state".into(), state);
    live.text.insert("hint".into(), hint);
    live
}

/// The bar drawn on a screen `w` wide.
pub fn draw(p: &mut dyn Painter, w: i32, b: &Bar) {
    draw_at(p, w, 0, b);
}

/// The same `down` pixels lower (under another bar).
pub fn draw_at(p: &mut dyn Painter, w: i32, down: i32, b: &Bar) {
    let r = area(w);
    phai_surface::draw(p, &FORM, shell::to_surface(Rect::new(r.x, r.y + down, r.w, r.h)), &live(b), None);
}

/// Whether a press at (x, y) is on หยุด (Some(true)), elsewhere on the bar (Some(false)), or off it.
pub fn hit(w: i32, b: &Bar, x: i32, y: i32) -> Option<bool> {
    let r = area(w);
    if !r.contains(x, y) {
        return None;
    }
    Some(FORM.hit(shell::to_surface(r), &live(b), x, y).is_some_and(|c| c.id == "stop"))
}

/// หยุด's place on the screen (the tests).
pub fn stop_place(w: i32, b: &Bar) -> Option<Rect> {
    let i = FORM.controls.iter().position(|c| c.id == "stop")?;
    let r = FORM.layout_live(shell::to_surface(area(w)), &live(b))[i];
    Some(Rect::new(r.x, r.y, r.w, r.h))
}
