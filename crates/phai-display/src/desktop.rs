//! Desktop: what lies over the whole screen now. Phai Studio made this file once; it is yours.
//! The form itself is in desktop_ui.rs, which Phai Studio writes from desktop.phf.
//!
//! The right-click menu was drawn in shell.rs's code first (`shell::ctx_layout`, `draw_ctx`); it is
//! now the desktop form's menu (`live.menu`), laid out and drawn by phai-surface in the look
//! desktop.css gives it (the owner, 2026-12-08: "ทุกอย่าง ต้องออกจาก phai studio ทั้งหมด"). This file
//! says what its rows are; main.rs carries out the row chosen.
//!
//! The icons on the desktop itself were drawn in shell.rs's code too (`desk_icons`,
//! `draw_desk_icons`); they are now the form's list `icons` of class `desktop` (phai-surface's
//! `list::draw_desktop`: colour icons on the wallpaper, swelling and glowing under the pointer,
//! their names with a shadow), in a grid of icons as large as the person chose (Ctrl and the wheel,
//! desktop.conf's `desktop_icons`). Hidden while shell::DESK_ICONS_SHOWN says so (the owner,
//! 2026-12-05: "ไม่ต้องเอาไว้ด้านข้างๆ"); the rows are shell::desk_list()'s.

use crate::canvas::Rect;
use crate::desktop_ui::{DesktopEvents, FORM};
use crate::shell;
use phai_surface::menu::{Menu, MenuHit, MenuItem};
use phai_surface::list::{self, List, Row, View};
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

/// The list's id in the form (desktop.phf).
pub const ICONS: &str = "icons";

/// The form's state with the desktop's icons, `px` large: this edition's (shell::desk_list), the
/// installer's last only from the CD (`live_cd`); hidden while shell::DESK_ICONS_SHOWN is false.
pub fn icons(live_cd: bool, px: i32) -> Live {
    let all = shell::desk_list();
    let n = if live_cd { all.len() } else { all.len().saturating_sub(1) };
    let mut l = List::new(all[..n].iter().map(|d| Row::new(d.cmd, d.label).icon(d.icon)).collect());
    l.view = View::Icons(px.clamp(*shell::ICON_SIZES.first().unwrap_or(&16), *shell::ICON_SIZES.last().unwrap_or(&64)));
    let mut live = Live { css: crate::desktop_ui::sheet(), ..Live::default() };
    crate::desktop_ui::set_language(&mut live, &phai_surface::words::language());
    live.lists.insert(ICONS.into(), l);
    if !shell::DESK_ICONS_SHOWN {
        live.hidden.insert(ICONS.into());
    }
    live
}

/// The icon at (x, y) on a `w` x `h` screen: its place in shell::desk_list(). None: not on one
/// (or none shown).
pub fn icon_at(live: &Live, w: i32, h: i32, x: i32, y: i32) -> Option<usize> {
    FORM.desktop_hit(shell::to_surface(area(w, h)), live, x, y).map(|(_, i)| i)
}

/// Icon `i`'s picture on the screen, as it stands at rest (a program opened from it grows from
/// there). None: not shown.
pub fn icon_place(live: &Live, w: i32, h: i32, i: usize) -> Option<Rect> {
    let k = FORM.controls.iter().position(|c| c.id == ICONS)?;
    if live.hidden.contains(ICONS) {
        return None;
    }
    let r = FORM.layout_live(shell::to_surface(area(w, h)), live)[k];
    let l = live.lists.get(ICONS)?;
    let View::Icons(px) = l.view else { return None };
    (i < l.rows.len()).then_some(())?;
    let c = list::geo(r, l).cell(l.top, i);
    Some(Rect::new(c.x + (c.w - px) / 2, c.y + 8, px, px))
}

/// The springs to light for the pointer at (x, y): the icon under it swells.
pub fn icon_hover_keys(live: &Live, w: i32, h: i32, x: i32, y: i32) -> Vec<String> {
    FORM.desktop_hit(shell::to_surface(area(w, h)), live, x, y).map(|(c, i)| format!("{}#row{i}", FORM.key(c))).into_iter().collect()
}

/// The desktop's icons drawn on a `w` x `h` screen (nothing while hidden), the one under the
/// pointer swelling by `springs`.
pub fn draw_icons(p: &mut dyn phai_surface::Painter, live: &Live, w: i32, h: i32, springs: Option<&phai_surface::Springs>) {
    phai_surface::draw(p, &FORM, shell::to_surface(area(w, h)), live, springs);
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

    /// The desktop's icons come out of the form: hidden as the owner asked; shown, a column at the
    /// left under the menu bar, each found by a press on it, the installer's only from the CD, the
    /// one under the pointer swelling by its spring, every size Ctrl and the wheel give.
    #[test]
    fn the_desktop_icons_come_out_of_their_form() {
        let (w, h) = (1280, 800);
        let l = icons(true, shell::ICON_DEFAULT);
        assert_eq!(l.hidden.contains(ICONS), !shell::DESK_ICONS_SHOWN);
        assert_eq!(icons(false, 28).lists[ICONS].rows.len() + 1, icons(true, 28).lists[ICONS].rows.len(), "the installer only from the CD");
        let mut l = icons(true, 28);
        l.hidden.clear();
        for px in shell::ICON_SIZES {
            let mut l = icons(true, px);
            l.hidden.clear();
            let n = l.lists[ICONS].rows.len();
            for i in 0..n {
                let r = icon_place(&l, w, h, i).unwrap_or_else(|| panic!("icon {i} at {px}"));
                assert!(r.x >= 8 && r.y > shell::menubar_h() && r.w == px, "{r:?} at {px}");
                assert_eq!(icon_at(&l, w, h, r.x + r.w / 2, r.y + r.h / 2), Some(i), "at {px}");
                assert_eq!(icon_hover_keys(&l, w, h, r.x + r.w / 2, r.y + r.h / 2), vec![format!("Desktop.icons#row{i}")]);
            }
            let last = icon_place(&l, w, h, n - 1).unwrap();
            assert!(last.bottom() < h - shell::BOTTOM, "{px}: above the dock");
        }
        assert_eq!(icon_at(&l, w, h, 600, 400), None);
        let mut hidden = icons(true, 28);
        hidden.hidden.insert(ICONS.into());
        assert_eq!((icon_at(&hidden, w, h, 40, 80), icon_place(&hidden, w, h, 0)), (None, None));
    }
}
