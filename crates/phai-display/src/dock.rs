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
///
/// While it hides ([`AutoHide`]) it lies [`dropped`] pixels lower, out of sight at the most: drawn,
/// hit and placed there by every caller alike.
pub fn area(w: i32, h: i32) -> Rect {
    let fh = FORM.size[1] as i32;
    Rect::new(20, h - shell::DOCK_GAP - fh + dropped(), (w - 40).max(0), fh)
}

/// How far the dock is below its place now, in pixels (0: shown). phai-display drives one screen,
/// so one value; each screen's [`AutoHide`] gives its own.
static DROPPED: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

pub fn dropped() -> i32 {
    DROPPED.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_dropped(px: i32) {
    DROPPED.store(px.max(0), std::sync::atomic::Ordering::Relaxed);
}

/// How far the dock goes down to be out of sight: the form, its gap and its shadow.
pub fn hide_distance() -> i32 {
    FORM.size[1] as i32 + shell::DOCK_GAP + 16
}

/// The band at the screen's bottom edge where the pointer, resting [`EDGE_REST_MS`], brings the
/// hidden dock back.
pub const EDGE_BAND: i32 = 3;
pub const EDGE_REST_MS: u64 = 300;

/// Whether a tile pressed `ms` ago and moved by so much is carried, and no longer a click: a finger on a touchpad slips a little as it
/// presses, and a click that slipped opened nothing.
pub fn carried(dx: i32, dy: i32, ms: u64) -> bool {
    let far = dx.unsigned_abs().max(dy.unsigned_abs());
    far > if ms < 300 { 24 } else { 6 }
}

/// What a screen shows now, for its dock's hiding ([`AutoHide::step`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Seen {
    /// The window in front on this screen is maximized or full screen.
    pub maximized: bool,
    /// The pointer is in [`EDGE_BAND`] at this screen's bottom.
    pub at_edge: bool,
    /// The pointer is over the dock (as it is drawn now) or the room it needs.
    pub on_dock: bool,
    /// Something is carried toward the bottom (a window, a dock tile, a file).
    pub dragging: bool,
    /// The program panel (Super) or the window switcher is open.
    pub asked: bool,
}

/// The dock of one screen hiding while its window in front is maximized (the owner, 2026-12-21: "ถ้าเปิด
/// window maximized ให้ซ่อน dock ด้านล่าง"): it slides down in [`shell::Anim::DockSlide`]'s time and
/// comes back when the pointer rests at the bottom edge ([`EDGE_REST_MS`]), while something is
/// carried there, with the program panel or the switcher, or when no window is maximized; it goes
/// again when the pointer leaves it. Off (`on` false): it never hides. Each screen keeps its own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutoHide {
    /// 0 shown, 1 out of sight.
    pub hidden: f32,
    /// The pointer has rested at the edge this long (ms).
    rest: u64,
    /// Brought back by the edge: stays while the pointer is on the dock.
    called: bool,
}

impl Default for AutoHide {
    fn default() -> Self {
        AutoHide { hidden: 0.0, rest: 0, called: false }
    }
}

impl AutoHide {
    /// Whether the dock is to be out of sight now.
    pub fn wants_hidden(&self, on: bool, s: Seen) -> bool {
        on && s.maximized && !self.called && !s.dragging && !s.asked
    }

    /// `ms` milliseconds later with `s` seen; `on` the setting, `slide` the slide's time (0: at once).
    /// True when the dock moved.
    pub fn step(&mut self, ms: u64, on: bool, s: Seen, slide: u64) -> bool {
        // the edge: resting there brings it back; leaving the dock lets it go again
        if s.at_edge {
            self.rest = self.rest.saturating_add(ms);
            if self.rest >= EDGE_REST_MS {
                self.called = true;
            }
        } else {
            self.rest = 0;
            if !s.on_dock {
                self.called = false;
            }
        }
        let target = if self.wants_hidden(on, s) { 1.0 } else { 0.0 };
        let before = self.hidden;
        if slide == 0 {
            self.hidden = target;
        } else {
            let d = ms as f32 / slide as f32;
            self.hidden = if target > self.hidden { (self.hidden + d).min(target) } else { (self.hidden - d).max(target) };
        }
        self.hidden != before
    }

    /// How far down the dock is drawn, eased at both ends.
    pub fn offset(&self) -> i32 {
        self.offset_of(hide_distance())
    }

    /// The same of something that is out of sight `far` pixels away (the top bar goes up with the dock: topbar.rs).
    pub fn offset_of(&self, far: i32) -> i32 {
        let t = self.hidden.clamp(0.0, 1.0);
        (far as f32 * t * t * (3.0 - 2.0 * t)).round() as i32
    }
}

/// The form's state for the windows `tasks` (in the order they were opened): the pinned programs
/// with their icons and dots, then the others with windows open (a program Phai has no picture
/// for shows its first letter). `held`: the program whose tile is carried and the pointer, the dock
/// standing still under it until it is let go (the owner, 2026-12-14: "เหมือน freeze ตอนหยิบ").
pub fn live(tasks: &[Task], held: Option<(&str, i32, i32)>) -> Live {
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
            Owner::Other(id) => Item::new(id.clone(), tasks.iter().find(|t| t.owner == o).map(|t| t.title).unwrap_or("")).icon(shell::own_icon(id)),
        };
        items.push(with(it, &o));
    }
    if let Some((cmd, x, y)) = held {
        if let Some(it) = items.iter_mut().find(|it| it.id == cmd) {
            it.lifted = Some((x, y));
        }
    }
    let mut live = Live::default();
    crate::dock_ui::set_language(&mut live, &phai_surface::words::language());
    live.docks.insert(ID.into(), sdock::Dock { items, programs: pins.len() });
    live
}

/// [`live`] with the tile carried put where it will land if let go at the pointer, as [`drop_at`]
/// decides on the dock at rest (the owner, 2026-12-14: "และมี rect ใน dock ด้วยว่าจะลงตรงไหน"): phai-surface
/// draws its place as a frame there, the others standing aside, and its icon at the pointer.
pub fn live_held(tasks: &[Task], held: Option<(&str, i32, i32)>, w: i32, h: i32) -> Live {
    let mut out = live(tasks, held);
    let Some((cmd, x, _)) = held else { return out };
    let rest = live(tasks, None);
    let owners: Vec<Owner> = tasks.iter().map(|t| t.owner.clone()).collect();
    let open = shell::after_line(&owners, &shell::pinned(), &shell::kept()).1;
    let Some((before, at)) = drop_at(&rest, w, h, x, cmd, open) else { return out };
    if let Some(d) = out.docks.get_mut(ID) {
        to_landing(d, cmd, before, at, open);
    }
    out
}

/// Moves item `cmd` of dock `d` (with `open` programs open from elsewhere just after its line) to
/// where [`drop_at`]'s `(before, at)` says: among the main programs at `at` (never before ไผ่), or among
/// those kept after the line at `at`.
fn to_landing(d: &mut sdock::Dock, cmd: &str, before: bool, at: usize, open: usize) {
    let Some(from) = d.items.iter().position(|it| it.id == cmd) else { return };
    let programs = d.programs.min(d.items.len());
    let in_open = from >= programs && from < programs + open;
    let it = d.items.remove(from);
    let mut programs = if from < programs { programs - 1 } else { programs };
    let to = if before {
        programs += 1;
        at.clamp(1.min(programs - 1), programs - 1)
    } else {
        programs + open - usize::from(in_open) + at
    };
    d.items.insert(to.min(d.items.len()), it);
    d.programs = programs;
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
mod hide_tests {
    use super::*;

    const MAX: Seen = Seen { maximized: true, at_edge: false, on_dock: false, dragging: false, asked: false };

    fn run(h: &mut AutoHide, ms: u64, on: bool, s: Seen) {
        for _ in 0..ms / 20 {
            h.step(20, on, s, shell::WINDOW_MS);
        }
    }

    /// Maximized: the dock slides out of sight in the slide's time; restored: back; the setting off:
    /// never hides; motion off: at once.
    #[test]
    fn maximize_hides_the_dock_and_restore_brings_it() {
        let mut h = AutoHide::default();
        run(&mut h, 240, true, MAX);
        assert!(h.hidden > 0.3 && h.hidden < 1.0, "on its way: {}", h.hidden);
        run(&mut h, 300, true, MAX);
        assert_eq!((h.hidden, h.offset()), (1.0, hide_distance()));
        run(&mut h, 520, true, Seen::default());
        assert_eq!((h.hidden, h.offset()), (0.0, 0), "restored: shown");
        let mut off = AutoHide::default();
        run(&mut off, 2000, false, MAX);
        assert_eq!(off.hidden, 0.0, "the setting off: never hides");
        let mut quick = AutoHide::default();
        assert!(quick.step(1, true, MAX, 0));
        assert_eq!(quick.hidden, 1.0, "motion off: at once");
    }

    /// The pointer resting 300 ms at the bottom edge brings it back, a pass over the edge does not; it
    /// stays while the pointer is on it and goes when the pointer leaves.
    #[test]
    fn the_bottom_edge_brings_it_back() {
        let mut h = AutoHide::default();
        run(&mut h, 600, true, MAX);
        let edge = Seen { at_edge: true, ..MAX };
        run(&mut h, 200, true, edge);
        run(&mut h, 20, true, MAX);
        run(&mut h, 200, true, edge);
        assert_eq!(h.hidden, 1.0, "two passes of 200 ms are not a rest");
        run(&mut h, 320, true, edge);
        assert!(h.hidden < 1.0, "rested: on its way back");
        run(&mut h, 600, true, Seen { on_dock: true, ..MAX });
        assert_eq!(h.hidden, 0.0, "stays while the pointer is on it");
        run(&mut h, 600, true, MAX);
        assert_eq!(h.hidden, 1.0, "the pointer gone: hides again");
        // carried toward the bottom, the program panel or the switcher: shown
        for s in [Seen { dragging: true, ..MAX }, Seen { asked: true, ..MAX }] {
            let mut h = AutoHide { hidden: 1.0, ..AutoHide::default() };
            run(&mut h, 600, true, s);
            assert_eq!(h.hidden, 0.0, "{s:?}");
        }
    }

    /// Two screens: each its own dock, one maximized, the other not.
    #[test]
    fn two_screens_each_their_own() {
        let (mut a, mut b) = (AutoHide::default(), AutoHide::default());
        for _ in 0..40 {
            a.step(20, true, MAX, shell::WINDOW_MS);
            b.step(20, true, Seen::default(), shell::WINDOW_MS);
        }
        assert_eq!((a.hidden, b.hidden), (1.0, 0.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_that_slips_is_still_a_click() {
        assert!(!carried(0, 0, 5_000) && !carried(6, -6, 5_000) && !carried(20, -24, 200));
        assert!(carried(7, 0, 300) && carried(0, -25, 0) && carried(i32::MIN, 0, 0));
    }

    /// The dock from the form stands where shell.rs's own stood: in the middle, its top where a
    /// maximized window ends; the pinned programs first, then the other windows.
    #[test]
    fn the_dock_comes_out_of_its_form() {
        let tasks = [
            Task { title: "ไฟล์", active: true, owner: Owner::App(2), minimized: false },
            Task { title: "โปรแกรมอื่น", active: false, owner: Owner::Other("other".into()), minimized: false },
        ];
        let live = live(&tasks, None);
        let d = &live.docks[ID];
        assert_eq!(d.programs, shell::pinned().len());
        assert_eq!(d.items.len(), d.programs + 1, "the other program after the pinned");
        assert!(d.items[2].open && d.items[2].front, "ไฟล์ in front: {:?}", d.items[2]);
        assert_eq!(d.items.last().map(|i| (i.words.as_str(), i.icon.as_str())), Some(("โปรแกรมอื่น", "")));
        // เกี่ยวกับเครื่องนี้ is no program, and still has its picture (it showed the letters "กี่", 2026-12-22)
        let about = super::live(&[Task { title: "เกี่ยวกับเครื่องนี้", active: true, owner: Owner::Other("phai-machine".into()), minimized: false }], None);
        assert_eq!(about.docks[ID].items.last().map(|i| i.icon.as_str()), Some("help"));
        let (w, h) = (1280, 800);
        let b = bar(&live, w, h);
        assert_eq!(b.y, h - shell::DOCK_GAP - shell::DOCK_H, "where a maximized window ends");
        assert_eq!(b.x + b.w / 2, w / 2, "in the middle");
        let t = place(&live, w, h, Tile::Win(0)).unwrap();
        assert_eq!(hit(&live, w, h, t.x + 5, t.y + 5), Some(Tile::Win(0)));
        let t = place(&live, w, h, Tile::App(2)).unwrap();
        assert_eq!(hit(&live, w, h, t.x + 5, t.y + 5), Some(Tile::App(2)));
        assert_eq!(slot(&live, w, h, t.x + 3), Some(2));
        // held: that tile is lifted to the pointer, the others stay
        let held = super::live(&tasks, Some(("phai-files", 300, 700)));
        let items = &held.docks[ID].items;
        assert_eq!(items.iter().filter(|i| i.lifted.is_some()).map(|i| (i.id.as_str(), i.lifted)).collect::<Vec<_>>(), vec![("phai-files", Some((300, 700)))]);
        assert_eq!(items.len(), d.items.len());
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

    /// A tile dragged along the dock step by step, the dock laid out again at each step as
    /// phai-display does (seen on the VM, 2026-12-14: the calculator dragged before the line, and an
    /// installed program left the main ones).
    #[test]
    fn the_carried_tile_where_it_will_land() {
        let dock = || sdock::Dock { items: ["programs", "settings", "phai-files", "calc", "a", "b"].iter().map(|c| sdock::Item::new(*c, *c)).collect(), programs: 3 };
        let ids = |d: &sdock::Dock| (d.items.iter().map(|i| i.id.clone()).collect::<Vec<_>>(), d.programs);
        let s = |v: &[&str], n: usize| (v.iter().map(|c| c.to_string()).collect::<Vec<_>>(), n);
        // calc is open from elsewhere (open = 1), a and b are kept
        let mut d = dock();
        to_landing(&mut d, "phai-files", true, 1, 1);
        assert_eq!(ids(&d), s(&["programs", "phai-files", "settings", "calc", "a", "b"], 3));
        let mut d = dock();
        to_landing(&mut d, "b", true, 1, 1);
        assert_eq!(ids(&d), s(&["programs", "b", "settings", "phai-files", "calc", "a"], 4), "a main program now");
        let mut d = dock();
        to_landing(&mut d, "b", true, 0, 1);
        assert_eq!(ids(&d).0[0], "programs", "never before ไผ่");
        let mut d = dock();
        to_landing(&mut d, "settings", false, 0, 1);
        assert_eq!(ids(&d), s(&["programs", "phai-files", "calc", "settings", "a", "b"], 2), "out of the main programs, first among the kept");
        let mut d = dock();
        to_landing(&mut d, "calc", false, 1, 1);
        assert_eq!(ids(&d), s(&["programs", "settings", "phai-files", "a", "calc", "b"], 3));
        let mut d = dock();
        to_landing(&mut d, "a", false, 9, 1);
        assert_eq!(ids(&d), s(&["programs", "settings", "phai-files", "calc", "b", "a"], 3), "past the end: last");
        let mut d = dock();
        to_landing(&mut d, "nobody", true, 1, 1);
        assert_eq!(ids(&d), ids(&dock()));
    }

    #[test]
    fn a_drag_step_by_step() {
        let s = |v: &[&str]| v.iter().map(|c| c.to_string()).collect::<Vec<_>>();
        let (w, h) = (1832, 1104);
        let mut pins = s(&["programs", "settings", "ep1", "phai-files"]);
        let mut kept = s(&["ep2"]);
        let opened = s(&["phai-calc"]);
        let lay = |pins: &[String], kept: &[String]| {
            let open: Vec<&String> = opened.iter().filter(|c| !pins.contains(c) && !kept.contains(c)).collect();
            let items: Vec<sdock::Item> = pins.iter().chain(open.iter().copied()).chain(kept.iter()).map(|c| sdock::Item::new(c.clone(), c.clone())).collect();
            let mut live = Live::default();
            live.docks.insert(ID.into(), sdock::Dock { items, programs: pins.len() });
            (live, open.len())
        };
        let (live, _) = lay(&pins, &kept);
        let from = place(&live, w, h, Tile::Win(0)).unwrap();
        let to = place(&live, w, h, Tile::App(3)).unwrap();
        let (x0, x1) = (from.x + from.w / 2, to.x + to.w);
        for k in 1..=20 {
            let x = x0 + (x1 - x0) * k / 20;
            let (live, open) = lay(&pins, &kept);
            if let Some((before, at)) = drop_at(&live, w, h, x, "phai-calc", open) {
                (pins, kept) = shell::dropped(&pins, &kept, "phai-calc", before, at);
            }
            assert!(pins.contains(&"ep1".to_string()), "step {k}, x {x}: {pins:?} {kept:?}");
        }
        assert_eq!(pins, s(&["programs", "settings", "ep1", "phai-files", "phai-calc"]));
        assert_eq!(kept, s(&["ep2"]));
    }
}
