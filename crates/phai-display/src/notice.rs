//! Notice (บางอย่างเริ่มไม่สำเร็จ): the steps that did not start at this boot (phai-init's list),
//! in a card at the top right under the menu bar until closed (the owner, 2026-12-05: "ถ้าโหลดไม่ผ่าน
//! แล้วทำยังไง?"). Phai Studio made this file once; it is yours. The form itself is in notice_ui.rs,
//! which Phai Studio writes from notice.phf.
//!
//! It was drawn in shell.rs's code first (`draw_notice`, `notice_layout`); it is now the form, in
//! desktop.css's look (`panel.card.warning`, `label.warning`), laid out and drawn by phai-surface (the
//! owner, 2026-12-08: "ทุกอย่าง ต้องออกจาก phai studio ทั้งหมด"). This file gives it the names and says
//! what a press chose; main.rs carries it out.

use crate::canvas::Rect;
use crate::notice_ui::{NoticeEvents, FORM};
use crate::shell;
use phai_surface::{Live, Painter};

/// The form's events (none: main.rs handles a press by [`hit`]).
#[derive(Default)]
pub struct Notice {}

impl NoticeEvents for Notice {}

/// What a press on the card chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    /// ดูรายละเอียด: phai-init's log.
    Details,
    /// ปิด.
    Close,
    /// The card, not a button.
    Card,
}

/// Where the card stands on a screen `w` wide: 12 in from the right, 10 under the menu bar (on a
/// screen narrower than the card, from its left edge).
pub fn area(w: i32) -> Rect {
    let (fw, fh) = (FORM.size[0], FORM.size[1]);
    Rect::new((w - fw - 12).max(0), shell::menubar_h() + 10, fw, fh)
}

/// The form's state with the steps `failed` (their names joined, cut to the card by the label).
pub fn live(failed: &[String]) -> Live {
    let mut live = Live { css: crate::notice_ui::sheet(), ..Live::default() };
    crate::notice_ui::set_language(&mut live, &phai_surface::words::language());
    live.text.insert("names".into(), failed.join(", "));
    live
}

/// The card with `failed` drawn on a screen `w` wide, its button under the pointer lit by `springs`.
pub fn draw(p: &mut dyn Painter, w: i32, failed: &[String], springs: Option<&phai_surface::Springs>) {
    phai_surface::draw(p, &FORM, shell::to_surface(area(w)), &live(failed), springs);
}

/// What a press at (x, y) chose; None: not on the card.
pub fn hit(w: i32, x: i32, y: i32) -> Option<Press> {
    let a = area(w);
    if !a.contains(x, y) {
        return None;
    }
    Some(match FORM.hit(shell::to_surface(a), &live(&[]), x, y).map(|c| c.id) {
        Some("details") => Press::Details,
        Some("close") => Press::Close,
        _ => Press::Card,
    })
}

/// The springs to light for the pointer at (x, y): the button under it.
pub fn hover_keys(w: i32, x: i32, y: i32) -> Vec<String> {
    FORM.hover_keys(shell::to_surface(area(w)), &live(&[]), x, y)
}

/// A button's place on the screen (the preview, the tests).
pub fn place(w: i32, id: &str) -> Option<Rect> {
    let a = area(w);
    let i = FORM.controls.iter().position(|c| c.id == id)?;
    let r = FORM.layout_live(shell::to_surface(a), &live(&[]))[i];
    Some(Rect::new(r.x, r.y, r.w, r.h))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each button does its thing; the card elsewhere is the card; off it, nothing.
    #[test]
    fn the_notice_s_buttons() {
        for w in [800, 1280, 3840] {
            let a = area(w);
            assert!(a.right() <= w && a.y >= shell::menubar_h(), "{w}");
            for (id, want) in [("details", Press::Details), ("close", Press::Close)] {
                let r = place(w, id).unwrap();
                assert_eq!(hit(w, r.x + r.w / 2, r.y + r.h / 2), Some(want), "{id} at {w}");
            }
            assert_eq!(hit(w, a.x + 5, a.y + 5), Some(Press::Card));
            assert_eq!(hit(w, a.x - 5, a.y + 5), None);
        }
        assert_eq!(area(200).x, 0, "a screen narrower than the card");
        let many: Vec<String> = (0..500).map(|k| format!("ขั้นที่ {k}")).collect();
        assert_eq!(live(&many).text["names"].matches(", ").count(), 499);
    }
}
