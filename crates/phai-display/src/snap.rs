//! Snap: its menu and its target now. Phai Studio made this file once; it is yours.
//! The forms themselves are in snap_ui.rs and snap_target_ui.rs, which Phai Studio writes from
//! snap.phf and snap_target.phf.
//!
//! Snap's menu (under a window's green light) and its target (where a window dragged to an edge
//! will go) were drawn in shell.rs's code first (`shell::snap_menu`, `draw_snap_menu`,
//! `draw_snap_target`, `LAYOUTS`); they are now two Studio forms in desktop.css's look, laid out and
//! drawn by phai-surface (the owner, 2026-12-08: "ทุกอย่าง ต้องออกจาก phai studio ทั้งหมด"). This
//! file says which zone each of the menu's tiles is and where each form lies; main.rs puts the
//! window in the zone chosen.

use crate::canvas::Rect;
use crate::shell::{self, Zone};
use crate::snap_ui::{SnapEvents, FORM};
use phai_surface::Live;

/// Each tile of the menu (its id in snap.phf) and the zone it puts the window in, in twelfths of
/// the work area: halves, two thirds and a third, three columns, quarters.
pub const ZONES: [(&str, Zone); 11] = [
    ("half_left", (0, 0, 6, 12)),
    ("half_right", (6, 0, 6, 12)),
    ("wide_left", (0, 0, 8, 12)),
    ("narrow_right", (8, 0, 4, 12)),
    ("third_left", (0, 0, 4, 12)),
    ("third_middle", (4, 0, 4, 12)),
    ("third_right", (8, 0, 4, 12)),
    ("quarter_top_left", (0, 0, 6, 6)),
    ("quarter_top_right", (6, 0, 6, 6)),
    ("quarter_bottom_left", (0, 6, 6, 6)),
    ("quarter_bottom_right", (6, 6, 6, 6)),
];

/// The form's events (none: main.rs puts the window in the zone of the tile clicked).
#[derive(Default)]
pub struct Snap {}

impl SnapEvents for Snap {}

/// Where the menu of a window with content `win` lies on a screen `sw` wide: under its green
/// light, in the middle of it, kept 8 pixels inside the screen.
pub fn area(win: Rect, sw: i32) -> Rect {
    let light = shell::button(win, 1);
    let (rw, rh) = (FORM.size[0] as i32, FORM.size[1] as i32);
    Rect::new((light.x + light.w / 2 - rw / 2).clamp(8, (sw - rw - 8).max(8)), light.bottom() + 10, rw, rh)
}

/// The menu's state: its look from desktop.css.
pub fn live() -> Live {
    let mut live = Live::default();
    live.css = crate::snap_ui::sheet();
    live
}

/// What a press at (x, y) does to the menu of window `win`: `Some(Some(zone))` a tile chosen,
/// `Some(None)` on the menu but on no tile, `None` outside it.
pub fn hit(win: Rect, sw: i32, x: i32, y: i32) -> Option<Option<Zone>> {
    let a = area(win, sw);
    if !a.contains(x, y) {
        return None;
    }
    let c = FORM.hit(shell::to_surface(a), &live(), x, y);
    Some(c.and_then(|c| ZONES.iter().find(|(id, _)| *id == c.id)).map(|(_, z)| *z))
}

/// The tile under (x, y) named for its spring (lit emerald as it swells).
pub fn hover_keys(win: Rect, sw: i32, x: i32, y: i32) -> Vec<String> {
    FORM.hover_keys(shell::to_surface(area(win, sw)), &live(), x, y)
}

/// Each tile's zone and place on the screen (the preview points at one).
pub fn tiles(win: Rect, sw: i32) -> Vec<(Zone, Rect)> {
    let a = shell::to_surface(area(win, sw));
    ZONES.iter().filter_map(|(id, z)| FORM.rect(a, id).map(|r| (*z, Rect::new(r.x, r.y, r.w, r.h)))).collect()
}

/// Where the target of zone `z` lies on a `w` x `h` screen: the zone, 6 pixels in from each side.
pub fn target_area(w: i32, h: i32, z: Zone) -> Rect {
    let o = shell::zone_outer(w, h, z);
    Rect::new(o.x + 6, o.y + 6, (o.w - 12).max(0), (o.h - 12).max(0))
}

/// The target's state: its look from desktop.css.
pub fn target_live() -> Live {
    let mut live = Live::default();
    live.css = crate::snap_target_ui::sheet();
    live
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Snap comes out of its forms: the menu under the green light, kept on the screen, a tile
    /// for every zone and each inside the menu, a click on one its zone, beside them nothing,
    /// outside the menu not its own; the target 6 pixels inside its zone.
    #[test]
    fn snap_comes_out_of_its_forms() {
        let win = Rect::new(1000, 100, 270, 200);
        let a = area(win, 1280);
        assert_eq!((a.w, a.h), (390, 168));
        assert!(a.right() <= 1280 - 8 && a.x >= 8, "kept on the screen: {a:?}");
        assert_eq!(a.y, shell::button(win, 1).bottom() + 10, "under the green light");
        let tiles = tiles(win, 1280);
        assert_eq!(tiles.len(), 2 + 2 + 3 + 4);
        assert!(tiles.iter().all(|(_, r)| r.x >= a.x && r.right() <= a.right() && r.bottom() <= a.bottom()));
        for (z, r) in &tiles {
            assert_eq!(hit(win, 1280, r.x + r.w / 2, r.y + r.h / 2), Some(Some(*z)));
        }
        assert_eq!(hit(win, 1280, a.x + 5, a.y + 5), Some(None), "on the menu, on no tile");
        assert_eq!(hit(win, 1280, a.x - 5, a.y + 5), None);
        let r = tiles[0].1;
        assert!(!hover_keys(win, 1280, r.x + 3, r.y + 3).is_empty(), "the tile under the pointer lights");
        assert!(live().css.is_some() && target_live().css.is_some(), "desktop.css's looks");
        let o = shell::zone_outer(1280, 800, (0, 0, 6, 12));
        assert_eq!(target_area(1280, 800, (0, 0, 6, 12)), Rect::new(o.x + 6, o.y + 6, o.w - 12, o.h - 12));
    }
}
