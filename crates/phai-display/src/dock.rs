//! Dock: what is on it now. Phai Studio made this file once; it is yours.
//! The form itself is in dock_ui.rs, which Phai Studio writes from dock.phf.
//!
//! The dock was made in shell.rs's code first (`shell::dock`, `shell::dock_slot` and its drawing);
//! it is now the form's panel of class `dock ghost`, laid out and drawn by phai-surface (the owner,
//! 2026-12-08: "ทุกอย่าง ต้องออกจาก phai studio ทั้งหมด"). This file says what is there: the pinned
//! programs (ไผ่ first), then every other program with windows open, each with its dot; main.rs
//! carries out what is clicked and dragged.

use crate::canvas::Rect;
use crate::dock_ui::{DockEvents, FORM};
use crate::shell::{self, Owner, Task};
use phai_surface::dock::{self as sdock, Item};
use phai_surface::Live;

/// The dock's id in the form (dock.phf).
pub const ID: &str = "dock";

/// The form's events (none: main.rs handles the tiles by their place).
#[derive(Default)]
pub struct Dock {}

impl DockEvents for Dock {}

/// A tile: the k-th pinned program, or the k-th other program with windows open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tile {
    App(usize),
    Win(usize),
}

/// Where the form lies on a `w` x `h` screen: a band as high as the form at the bottom, the
/// dock's gap under it and 20 pixels from each side (what does not fit is in the program panel).
pub fn area(w: i32, h: i32) -> Rect {
    let fh = FORM.size[1] as i32;
    Rect::new(20, h - shell::DOCK_GAP - fh, (w - 40).max(0), fh)
}

/// The form's state for the windows `tasks` (in the order they were opened): the pinned programs
/// with their icons and dots, then the others with windows open (a program Phai has no picture
/// for shows its first letter).
pub fn live(tasks: &[Task]) -> Live {
    let pins = shell::pinned();
    let with = |it: Item, o: &Owner| {
        let mut open = tasks.iter().filter(|t| t.owner == *o).peekable();
        if open.peek().is_none() {
            return it;
        }
        it.open(open.any(|t| t.active))
    };
    let app = |a: usize| {
        let p = &shell::apps()[a];
        Item::new(p.cmd, p.full()).icon(p.icon)
    };
    let mut items: Vec<Item> = pins.iter().map(|&a| with(app(a), &Owner::App(a))).collect();
    let owners: Vec<Owner> = tasks.iter().map(|t| t.owner.clone()).collect();
    for o in shell::extras(&owners) {
        let it = match &o {
            Owner::App(j) => app(*j),
            Owner::Other(id) => Item::new(id.clone(), tasks.iter().find(|t| t.owner == o).map(|t| t.title).unwrap_or("")),
        };
        items.push(with(it, &o));
    }
    let mut live = Live::default();
    crate::dock_ui::set_language(&mut live, &phai_surface::words::language());
    live.docks.insert(ID.into(), sdock::Dock { items, programs: pins.len() });
    live
}

fn dock(live: &Live) -> Option<&sdock::Dock> {
    live.docks.get(ID)
}

/// The dock's place (the tiles' row): a click there that is on no tile falls on the dock, not
/// the window under it.
pub fn bar(live: &Live, w: i32, h: i32) -> Rect {
    let Some(d) = dock(live) else { return Rect::default() };
    let r = sdock::places(shell::to_surface(area(w, h)), d).0;
    Rect::new(r.x, r.y, r.w, r.h)
}

/// The tile at (x, y), if any.
pub fn hit(live: &Live, w: i32, h: i32, x: i32, y: i32) -> Option<Tile> {
    let (_, i) = FORM.dock_hit(shell::to_surface(area(w, h)), live, x, y)?;
    let programs = dock(live)?.programs;
    Some(if i < programs { Tile::App(i) } else { Tile::Win(i - programs) })
}

/// A tile's place at rest (where a window pours into, or a program opens from).
pub fn place(live: &Live, w: i32, h: i32, t: Tile) -> Option<Rect> {
    let d = dock(live)?;
    let i = match t {
        Tile::App(k) if k < d.programs => k,
        Tile::Win(k) => d.programs + k,
        Tile::App(_) => return None,
    };
    let r = *sdock::places(shell::to_surface(area(w, h)), d).1.get(i)?;
    Some(Rect::new(r.x, r.y, r.w, r.h))
}

/// Which pinned tile's place `x` is nearest, for a tile dragged along the dock (1 at least: ไผ่'s
/// place is its own); None with no tile but ไผ่.
pub fn slot(live: &Live, w: i32, h: i32, x: i32) -> Option<usize> {
    sdock::slot(shell::to_surface(area(w, h)), dock(live)?, x)
}

/// Where the tile of program `held`, dragged along the dock, would be let go at `x`: before the line
/// (a main program, at its place among them, 1 at least: ไผ่'s place is its own) or after it (at its
/// place among the installed programs, which come after the `open` programs open from elsewhere).
/// With no tile after the line, the line is half a tile past the last main program.
pub fn drop_at(live: &Live, w: i32, h: i32, x: i32, held: &str, open: usize) -> Option<(bool, usize)> {
    let d = dock(live)?;
    let tiles = sdock::places(shell::to_surface(area(w, h)), d).1;
    let n = tiles.len().min(d.items.len());
    let programs = d.programs.min(n);
    if programs == 0 {
        return None;
    }
    let last = tiles[programs - 1];
    let line = if n > programs { (last.x + last.w + tiles[programs].x) / 2 } else { last.x + last.w + last.w / 2 };
    let before_x = |r: std::ops::Range<usize>| r.filter(|&i| d.items[i].id != held && tiles[i].x + tiles[i].w / 2 < x).count();
    Some(if x < line { (true, before_x(0..programs).max(1)) } else { (false, before_x((programs + open).min(n)..n)) })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The dock from the form stands where shell.rs's own stood: in the middle, its top where a
    /// maximized window ends; the pinned programs first, then the other windows.
    #[test]
    fn the_dock_comes_out_of_its_form() {
        let tasks = [
            Task { title: "ไฟล์", active: true, owner: Owner::App(2), minimized: false },
            Task { title: "โปรแกรมอื่น", active: false, owner: Owner::Other("other".into()), minimized: false },
        ];
        let live = live(&tasks);
        let d = &live.docks[ID];
        assert_eq!(d.programs, shell::pinned().len());
        assert_eq!(d.items.len(), d.programs + 1, "the other program after the pinned");
        assert!(d.items[2].open && d.items[2].front, "ไฟล์ in front: {:?}", d.items[2]);
        assert_eq!(d.items.last().map(|i| i.words.as_str()), Some("โปรแกรมอื่น"));
        let (w, h) = (1280, 800);
        let b = bar(&live, w, h);
        assert_eq!(b.y, h - shell::DOCK_GAP - shell::DOCK_H, "where a maximized window ends");
        assert_eq!(b.x + b.w / 2, w / 2, "in the middle");
        let t = place(&live, w, h, Tile::Win(0)).unwrap();
        assert_eq!(hit(&live, w, h, t.x + 5, t.y + 5), Some(Tile::Win(0)));
        let t = place(&live, w, h, Tile::App(2)).unwrap();
        assert_eq!(hit(&live, w, h, t.x + 5, t.y + 5), Some(Tile::App(2)));
        assert_eq!(slot(&live, w, h, t.x + 3), Some(2));
        assert_eq!(hit(&live, w, h, 5, 5), None);
        // dragged: left of the line among the main programs (never before ไผ่), right of it after them
        let ids: Vec<String> = d.items.iter().map(|i| i.id.clone()).collect();
        let first = place(&live, w, h, Tile::App(0)).unwrap();
        assert_eq!(drop_at(&live, w, h, first.x, "phai-calc", 0), Some((true, 1)), "{ids:?}");
        let other = place(&live, w, h, Tile::Win(0)).unwrap();
        assert_eq!(drop_at(&live, w, h, other.x + other.w, "phai-calc", 1), Some((false, 0)));
        let main_last = place(&live, w, h, Tile::App(d.programs - 1)).unwrap();
        assert_eq!(drop_at(&live, w, h, main_last.x + main_last.w - 2, "phai-calc", 1), Some((true, d.programs)));
        // the held tile itself is not counted
        assert_eq!(drop_at(&live, w, h, main_last.x + main_last.w - 2, &ids[d.programs - 1], 1), Some((true, d.programs - 1)));
    }
}
