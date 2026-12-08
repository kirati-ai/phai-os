//! Desktop: what lies over the whole screen now. Phai Studio made this file once; it is yours.
//! The form itself is in desktop_ui.rs, which Phai Studio writes from desktop.phf.
//!
//! The right-click menu was drawn in shell.rs's code first (`shell::ctx_layout`, `draw_ctx`); it is
//! now the desktop form's menu (`live.menu`), laid out and drawn by phai-surface in the look
//! desktop.css gives it (the owner, 2026-12-08: "ทุกอย่าง ต้องออกจาก phai studio ทั้งหมด"). This file
//! says what its rows are; main.rs carries out the row chosen.

use crate::canvas::Rect;
use crate::desktop_ui::{DesktopEvents, FORM};
use crate::shell;
use phai_surface::menu::{Menu, MenuHit, MenuItem};
use phai_surface::Live;

/// The form's events (none: main.rs handles the menu's rows by their place).
#[derive(Default)]
pub struct Desktop {}

impl DesktopEvents for Desktop {}

/// The form lies over the whole `w` x `h` screen.
pub fn area(w: i32, h: i32) -> Rect {
    Rect::new(0, 0, w.max(0), h.max(0))
}

/// The right-click menu's width: narrow and plain (the owner, 2026-12-05: "ทำอะไรให้เล็กๆ ดูมินิมอล").
fn ctx_width() -> i32 {
    shell::tx(200)
}

/// The form's state with the right-click menu of `rows` (words, Phai's icon, can be chosen) opened
/// at `at`: its top-left at the pointer, kept on the screen, above the pointer when it does not fit
/// below. A row's id is its place in `rows`.
pub fn live(rows: &[(String, &'static str, bool)], at: (i32, i32)) -> Live {
    let items = rows.iter().enumerate().map(|(k, (words, icon, on))| MenuItem::new(&k.to_string(), words).icon(icon).off(!on)).collect();
    let width = ctx_width();
    let mut m = Menu::new(items, at.0 + width, at.1);
    m.width = width;
    m.above = Some(at.1);
    let mut live = Live::default();
    crate::desktop_ui::set_language(&mut live, &phai_surface::words::language());
    live.menu = Some(m);
    live.css = crate::desktop_ui::sheet();
    live
}

/// What a press at (x, y) does to the right-click menu of `live`: `Some(Some(k))` row k chosen,
/// `Some(None)` on the menu but on nothing to choose, `None` outside it.
pub fn hit(live: &Live, w: i32, h: i32, x: i32, y: i32) -> Option<Option<usize>> {
    let m = live.menu.as_ref()?;
    match m.hit(shell::to_surface(area(w, h)), x, y) {
        MenuHit::Item(id) => Some(id.parse().ok()),
        MenuHit::Part(_) | MenuHit::Inside => Some(None),
        MenuHit::Outside => None,
    }
}

/// The menu's paper on the screen (what is drawn again when it opens, closes or lights).
pub fn paper(live: &Live, w: i32, h: i32) -> Option<Rect> {
    let r = live.menu.as_ref()?.places(shell::to_surface(area(w, h))).0;
    Some(Rect::new(r.x, r.y, r.w, r.h))
}

/// The springs to light for the pointer at (x, y) (its row's).
pub fn hover_keys(live: &Live, w: i32, h: i32, x: i32, y: i32) -> Vec<String> {
    FORM.hover_keys(shell::to_surface(area(w, h)), live, x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> Vec<(String, &'static str, bool)> {
        vec![("เปิด".into(), "forward", true), ("ถอนโปรแกรม".into(), "delete", false), ("ปิด".into(), "close", true)]
    }

    /// The right-click menu comes out of the form: at the pointer, kept on the screen and above the
    /// pointer near the bottom; a row chosen by its place, one that cannot be chosen not; its look
    /// is desktop.css's.
    #[test]
    fn the_right_click_menu_comes_out_of_its_form() {
        let (w, h) = (1280, 800);
        let l = live(&rows(), (300, 200));
        let p = paper(&l, w, h).unwrap();
        assert_eq!((p.x, p.y, p.w), (300, 200, ctx_width()));
        let (_, places) = l.menu.as_ref().unwrap().places(shell::to_surface(area(w, h)));
        let at = |k: usize| (places[k].x + 10, places[k].y + places[k].h / 2);
        assert_eq!(hit(&l, w, h, at(0).0, at(0).1), Some(Some(0)));
        assert_eq!(hit(&l, w, h, at(1).0, at(1).1), Some(None), "not to be chosen");
        assert_eq!(hit(&l, w, h, at(2).0, at(2).1), Some(Some(2)));
        assert_eq!(hit(&l, w, h, 5, 5), None);
        assert_eq!(hover_keys(&l, w, h, at(2).0, at(2).1), vec!["menu#2".to_string()]);
        // at the screen's right and bottom: kept inside, above the pointer
        let l = live(&rows(), (1270, 790));
        let p = paper(&l, w, h).unwrap();
        assert!(p.right() <= w && p.bottom() <= 790 && p.y >= 0, "{p:?}");
        // desktop.css: square, frosted, the bar's line
        let look = phai_surface::menu::MenuLook::from_sheet(l.css.as_deref());
        assert_eq!((look.radius, look.frost.is_some(), look.edge), (0.0, true, Some(shell::EDGE)));
    }
}
