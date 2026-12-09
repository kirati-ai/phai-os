//! ไผ่มีอะไรให้ (what Phai gives, the owner, 2026-12-02: "เราต้องชู สิ่งที่เรามีและจัดให้"): its window's inside is
//! the form showcase.phf designed in Phai Studio, drawn by phai-surface in desktop.css's look (the owner,
//! 2026-12-08: "ทุกอย่าง ต้องออกจาก phai studio ทั้งหมด"). It was drawn in shell.rs's code (`draw_showcase`). Phai
//! Studio made this file once; it is ours. Nothing on it is pressed: its words are the form's.

use crate::canvas::Rect;
use crate::showcase_ui::ShowcaseEvents;
use phai_surface::{Live, Painter};

/// The form's events (none: nothing on it is pressed).
#[derive(Default)]
pub struct Showcase {}

impl ShowcaseEvents for Showcase {}

/// The form's state: its own words in its sheet.
pub fn live() -> Live {
    Live { css: crate::showcase_ui::sheet(), ..Live::default() }
}

/// The window's inside `r`.
pub fn draw(p: &mut dyn Painter, r: Rect) {
    phai_surface::draw(p, &crate::showcase_ui::FORM, crate::shell::to_surface(r), &live(), None);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Its place and lines as shell.rs drew them: two cards 350 wide, seven lines each 38 apart.
    #[test]
    fn what_phai_gives_comes_out_of_its_form() {
        let f = &crate::showcase_ui::FORM;
        let r = crate::shell::to_surface(Rect::new(200, 100, crate::shell::SHOWCASE_W, crate::shell::SHOWCASE_H));
        let at = |id: &str| f.layout(r)[f.controls.iter().position(|c| c.id == id).unwrap()];
        assert_eq!((f.size[0], f.size[1]), (crate::shell::SHOWCASE_W, crate::shell::SHOWCASE_H));
        let (d, s) = (at("desktop"), at("server"));
        assert_eq!((d.x, d.y, d.w, d.h), (220, 186, 350, 334));
        assert_eq!((s.x, s.w), (590, 350));
        for pre in ["desktop", "server"] {
            for n in 0..7 {
                let (i, l) = (at(&format!("{pre}{n}_icon")), at(&format!("{pre}{n}")));
                assert_eq!(i.y, d.y + 74 + n * 38, "{pre}{n}");
                assert!(l.right() <= at(pre).right() - 8 && i.x < l.x);
            }
        }
        assert!(live().css.is_some(), "desktop.css's look");
    }
}
