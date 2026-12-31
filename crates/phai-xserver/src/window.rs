//! The tree of windows. A child of the root (a top window) has a picture of its own, border and all;
//! every window inside it is drawn on that same picture, where it can be seen. A change to the tree
//! is done in one way ([`Server::change`]): what each window showed is remembered, the tree is
//! changed, who sees what is worked out again, contents that moved are copied, and what is newly
//! seen is painted with its window's background and told in Expose events.

use crate::draw::{self, Ink, Src};
use crate::input::Passive;
use crate::region::{Rect, Region};
use crate::server::*;
use crate::wire::*;
use crate::{cursor::Cursor, xi2::XiMask};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

pub mod mask {
    pub const KEY_PRESS: u32 = 1;
    pub const KEY_RELEASE: u32 = 1 << 1;
    pub const BUTTON_PRESS: u32 = 1 << 2;
    pub const BUTTON_RELEASE: u32 = 1 << 3;
    pub const ENTER: u32 = 1 << 4;
    pub const LEAVE: u32 = 1 << 5;
    pub const MOTION: u32 = 1 << 6;
    pub const MOTION_HINT: u32 = 1 << 7;
    pub const BUTTON_MOTION: u32 = 1 << 13;
    pub const KEYMAP_STATE: u32 = 1 << 14;
    pub const EXPOSURE: u32 = 1 << 15;
    pub const VISIBILITY: u32 = 1 << 16;
    pub const STRUCTURE_NOTIFY: u32 = 1 << 17;
    pub const RESIZE_REDIRECT: u32 = 1 << 18;
    pub const SUBSTRUCTURE_NOTIFY: u32 = 1 << 19;
    pub const SUBSTRUCTURE_REDIRECT: u32 = 1 << 20;
    pub const FOCUS_CHANGE: u32 = 1 << 21;
    pub const PROPERTY_CHANGE: u32 = 1 << 22;
    pub const COLORMAP_CHANGE: u32 = 1 << 23;
    pub const OWNER_GRAB_BUTTON: u32 = 1 << 24;
    pub const ALL: u32 = (1 << 25) - 1;
}

/// Windows inside windows: no deeper (the tree is walked by calls inside calls).
pub const DEEPEST: u32 = 200;
/// Properties of one window.
const MOST_PROPS: usize = 4096;

#[derive(Clone, Default)]
pub enum Ground {
    #[default]
    None,
    Parent,
    Pixel(u32),
    Pixmap(Pix),
}

pub struct Prop {
    pub kind: u32,
    pub format: u8,
    pub data: Vec<u8>,
    pub charge: Option<draw::Charge>,
}

#[derive(Default)]
pub struct Window {
    pub parent: u32,
    /// Bottom first.
    pub children: Vec<u32>,
    pub deep: u32,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub bw: i32,
    pub depth: u8,
    pub visual: u32,
    pub input_only: bool,
    pub bg: Ground,
    pub border: Ground,
    pub bit_gravity: u8,
    pub win_gravity: u8,
    pub backing: u8,
    pub planes: u32,
    pub pixel: u32,
    pub save_under: bool,
    pub override_redirect: bool,
    pub cmap: u32,
    pub cursor: Option<Rc<Cursor>>,
    pub dont: u32,
    pub masks: Vec<(usize, u32)>,
    pub props: BTreeMap<u32, Prop>,
    pub mapped: bool,
    /// Mapped, and every window it is in too.
    pub seen: bool,
    pub vis: u8,
    pub bounding: Option<Region>,
    pub clipping: Option<Region>,
    pub input: Option<Region>,
    pub shape_watch: Vec<usize>,
    pub passive: Vec<Passive>,
    pub xi: Vec<XiMask>,
    /// On its top window's picture: where its inside begins, what of it is seen (its children not),
    /// its inside with its children, and all with its border.
    pub ax: i32,
    pub ay: i32,
    pub clip: Region,
    pub full: Region,
    pub edge: Region,
}

/// A top window as it is shown: its picture, what of it changed since it was last taken, and what
/// whoever shows it wants to remember.
pub struct Top {
    pub pic: Pix,
    pub changed: Vec<Rect>,
    pub shown: bool,
    /// Its picture is another one, or its shape changed.
    pub fresh: bool,
    pub surface: u32,
}

impl Top {
    pub fn touch(&mut self, r: Rect) {
        if r.empty() {
            return;
        }
        if let Some(l) = self.changed.last_mut() {
            if l.or(&r) == *l {
                return;
            }
        }
        self.changed.push(r);
        if self.changed.len() > 32 {
            let all = self.changed.iter().fold(Rect::default(), |a, b| a.or(b));
            self.changed = vec![all];
        }
    }
}

struct Was {
    ax: i32,
    ay: i32,
    outer: (i32, i32, i32),
    clip: Region,
    ring: Region,
}

/// What a window's contents do when it takes another size: move with it by this much (None: lost).
type Keep = HashMap<u32, Option<(i32, i32)>>;

impl Window {
    pub fn root(w: i32, h: i32) -> Window {
        Window { w, h, depth: 24, visual: VIS24, mapped: true, seen: true, cmap: DEFAULT_CMAP, bg: Ground::Pixel(0), bit_gravity: 0, win_gravity: 1, planes: u32::MAX, ..Default::default() }
    }
    pub fn all_masks(&self) -> u32 {
        self.masks.iter().fold(0, |a, m| a | m.1)
    }
    pub fn mask_of(&self, c: usize) -> u32 {
        self.masks.iter().find(|m| m.0 == c).map_or(0, |m| m.1)
    }
    pub fn forget(&mut self, c: usize) {
        self.masks.retain(|m| m.0 != c);
        self.shape_watch.retain(|k| *k != c);
        self.passive.retain(|p| p.client != c);
        self.xi.retain(|x| x.client != c);
    }
    /// All of it with its border, from its inside's corner.
    pub fn outer(&self) -> Rect {
        Rect::new(-self.bw, -self.bw, self.w + 2 * self.bw, self.h + 2 * self.bw)
    }
    /// Whether the point (from its inside's corner) is in it, by its shapes.
    pub fn takes(&self, x: i32, y: i32) -> bool {
        self.outer().has(x, y) && self.bounding.as_ref().is_none_or(|r| r.has(x, y)) && self.input.as_ref().is_none_or(|r| r.has(x, y))
    }
}

/// Where a corner of a window of the old size goes at the new one, by a gravity (1 north-west ..
/// 9 south-east, 5 the middle).
fn pull(g: u8, dw: i32, dh: i32) -> (i32, i32) {
    let along = |i: u8, d: i32| [0, d / 2, d][i as usize % 3];
    match g {
        1..=9 => (along(g - 1, dw), [0, dh / 2, dh][(g as usize - 1) / 3]),
        _ => (0, 0),
    }
}

impl Server {
    /// The child of the root that `w` is in (or is).
    pub fn top_of(&self, mut w: u32) -> Option<u32> {
        loop {
            let p = self.windows.get(&w)?.parent;
            if p == ROOT {
                return Some(w);
            }
            w = p;
        }
    }

    /// `w` and every window in it, each before what is inside it.
    pub fn subtree(&self, w: u32) -> Vec<u32> {
        let mut v = vec![w];
        let mut i = 0;
        while i < v.len() {
            if let Some(w) = self.windows.get(&v[i]) {
                v.extend(&w.children);
            }
            i += 1;
        }
        v
    }

    pub fn inside(&self, mut w: u32, of: u32) -> bool {
        while w != 0 {
            if w == of {
                return true;
            }
            w = self.windows.get(&w).map_or(0, |w| w.parent);
        }
        false
    }

    /// Where a window's inside begins on the screen.
    pub fn at(&self, mut w: u32) -> (i32, i32) {
        let (mut x, mut y) = (0, 0);
        while w != ROOT {
            let Some(v) = self.windows.get(&w) else { break };
            x += v.x + v.bw;
            y += v.y + v.bw;
            w = v.parent;
        }
        (x, y)
    }

    // ------------------------------------------------------------------ who sees what

    fn layout(&mut self, w: u32, px: i32, py: i32, room: &Region, seen: bool) -> Region {
        let Some(v) = self.windows.get_mut(&w) else { return Region::new() };
        let seen = seen && v.mapped;
        v.seen = seen;
        (v.ax, v.ay) = (px + v.x + v.bw, py + v.y + v.bw);
        let (ax, ay) = (v.ax, v.ay);
        if !seen || v.input_only {
            (v.clip, v.full, v.edge) = Default::default();
        } else {
            let mut edge = room.and(&Region::rect(v.outer().moved(ax, ay)));
            if let Some(b) = &v.bounding {
                edge = edge.and(&b.moved(ax, ay));
            }
            let mut full = edge.and(&Region::rect(Rect::new(ax, ay, v.w, v.h)));
            if let Some(c) = &v.clipping {
                full = full.and(&c.moved(ax, ay));
            }
            (v.edge, v.full) = (edge, full);
        }
        let mut left = v.full.clone();
        let edge = v.edge.clone();
        let kids = v.children.clone();
        for k in kids.iter().rev() {
            let took = self.layout(*k, ax, ay, &left, seen);
            if !took.is_empty() {
                left = left.sub(&took);
            }
        }
        if let Some(v) = self.windows.get_mut(&w) {
            v.clip = left;
        }
        edge
    }

    fn remember(&self, top: u32) -> HashMap<u32, Was> {
        let mut m = HashMap::new();
        for id in self.subtree(top) {
            if let Some(w) = self.windows.get(&id).filter(|w| w.seen && !w.input_only) {
                m.insert(id, Was { ax: w.ax, ay: w.ay, outer: (w.w, w.h, w.bw), clip: w.clip.clone(), ring: w.edge.sub(&Region::rect(Rect::new(w.ax, w.ay, w.w, w.h))) });
            }
        }
        m
    }

    /// The tree under a top window changed by `f`, which says what a resized window's contents do.
    pub fn change(&mut self, top: u32, f: impl FnOnce(&mut Server) -> Keep) {
        let was = self.remember(top);
        let keep = f(self);
        self.settle(top, was, keep);
    }

    fn settle(&mut self, top: u32, was: HashMap<u32, Was>, keep: Keep) {
        self.tree_changed = true;
        let Some(t) = self.windows.get(&top) else { return };
        let (tw, th, tx, ty) = (t.w + 2 * t.bw, t.h + 2 * t.bw, t.x, t.y);
        if !self.tops.contains_key(&top) {
            // nothing to show (not mapped, or only for input): seen all the same when mapped
            self.layout(top, 0, 0, &Region::new(), true);
            return;
        }
        // on its own picture a top window's outer corner is at 0, 0
        self.layout(top, -tx, -ty, &Region::rect(Rect::new(0, 0, tw, th)), true);
        let Some(pic) = self.tops.get(&top).map(|t| t.pic.clone()) else { return };
        // contents that go elsewhere, all read before any is written
        let mut moves: Vec<(Region, i32, i32)> = vec![];
        let mut fresh: Vec<(u32, Region, Region)> = vec![];
        for id in self.subtree(top) {
            let Some(w) = self.windows.get(&id).filter(|w| w.seen && !w.input_only) else { continue };
            let ring = w.edge.sub(&Region::rect(Rect::new(w.ax, w.ay, w.w, w.h)));
            let (mut new, mut new_ring) = (w.clip.clone(), ring.clone());
            if let Some(o) = was.get(&id) {
                if let Some((gx, gy)) = keep.get(&id).copied().unwrap_or(Some((0, 0))) {
                    let (dx, dy) = (w.ax - o.ax + gx, w.ay - o.ay + gy);
                    let kept = o.clip.moved(dx, dy).and(&w.clip);
                    new = new.sub(&kept);
                    if (dx, dy) != (0, 0) && !kept.is_empty() {
                        moves.push((kept, dx, dy));
                    }
                }
                if o.outer == (w.w, w.h, w.bw) {
                    let (dx, dy) = (w.ax - o.ax, w.ay - o.ay);
                    let kept = o.ring.moved(dx, dy).and(&ring);
                    new_ring = new_ring.sub(&kept);
                    if (dx, dy) != (0, 0) && !kept.is_empty() {
                        moves.push((kept, dx, dy));
                    }
                }
            }
            if !new.is_empty() || !new_ring.is_empty() {
                fresh.push((id, new, new_ring));
            }
        }
        if !moves.is_empty() {
            let from = moves.iter().fold(Rect::default(), |a, (r, dx, dy)| a.or(&r.bounds().moved(-dx, -dy)));
            let mut b = pic.borrow_mut();
            let old = b.part(from);
            for (r, dx, dy) in &moves {
                let to = r.bounds();
                draw::copy(&old, to.x0 - dx - from.x0, to.y0 - dy - from.y0, &mut b, to, r, 3, u32::MAX);
            }
            drop(b);
            for (r, ..) in &moves {
                self.touched(top, r.bounds());
            }
        }
        for (id, new, ring) in &fresh {
            self.paint_border(*id, ring);
            self.paint_ground(*id, new);
        }
        for (id, new, _) in fresh {
            self.expose(id, &new);
        }
        self.visibility(top);
    }

    fn visibility(&mut self, top: u32) {
        for id in self.subtree(top) {
            let Some(w) = self.windows.get_mut(&id) else { continue };
            if !w.seen || w.input_only {
                w.vis = 3;
                continue;
            }
            let v = if w.edge.is_empty() {
                2
            } else if w.edge.rects() == [w.outer().moved(w.ax, w.ay)] {
                0
            } else {
                1
            };
            if std::mem::replace(&mut w.vis, v) != v && w.all_masks() & mask::VISIBILITY != 0 {
                self.deliver(id, mask::VISIBILITY, &ev(15, 0).u32(id).u8(v));
            }
        }
    }

    /// `r` (on the top window's picture) of a window said to need drawing.
    pub fn expose(&mut self, id: u32, r: &Region) {
        let Some(w) = self.windows.get(&id) else { return };
        if w.all_masks() & mask::EXPOSURE == 0 || r.is_empty() {
            return;
        }
        let (ax, ay) = (w.ax, w.ay);
        // many small ones are told as their box
        let one = [r.bounds()];
        let v: &[Rect] = if r.rects().len() > 256 { &one } else { r.rects() };
        for (i, q) in v.iter().enumerate() {
            let e = ev(12, 0).u32(id).u16((q.x0 - ax) as u16).u16((q.y0 - ay) as u16).u16(q.w() as u16).u16(q.h() as u16).u16((v.len() - 1 - i) as u16);
            self.deliver(id, mask::EXPOSURE, &e);
        }
    }

    /// A window's own ground, looked up through ParentRelative: what it is and where it begins.
    fn ground(&self, id: u32) -> (Ground, i32, i32) {
        let mut k = id;
        while let Some(w) = self.windows.get(&k) {
            match &w.bg {
                Ground::Parent if w.parent != 0 => k = w.parent,
                g => return (g.clone(), w.ax, w.ay),
            }
        }
        (Ground::None, 0, 0)
    }

    pub fn paint_ground(&mut self, id: u32, r: &Region) {
        if r.is_empty() {
            return;
        }
        let (g, ox, oy) = self.ground(id);
        self.paint(id, r, &g, ox, oy);
    }

    fn paint_border(&mut self, id: u32, r: &Region) {
        if r.is_empty() {
            return;
        }
        let Some(w) = self.windows.get(&id) else { return };
        let g = w.border.clone();
        let (ox, oy) = (w.ax, w.ay);
        self.paint(id, r, &g, ox, oy);
    }

    fn paint(&mut self, id: u32, r: &Region, g: &Ground, ox: i32, oy: i32) {
        let Some(top) = self.top_of(id) else { return };
        let Some(pic) = self.tops.get(&top).map(|t| t.pic.clone()) else { return };
        let b = r.bounds();
        match g {
            Ground::Pixel(p) => draw::fill(&mut pic.borrow_mut(), r, b, &Ink::solid(*p)),
            Ground::Pixmap(t) if !Rc::ptr_eq(t, &pic) => draw::fill(&mut pic.borrow_mut(), r, b, &Ink { src: Src::Tile { p: &t.borrow(), ox, oy }, func: 3, planes: u32::MAX }),
            _ => return,
        }
        self.touched_by(id, top, b);
    }

    /// Pixels of a top window's picture changed.
    pub fn touched(&mut self, top: u32, r: Rect) {
        self.touched_by(top, top, r);
    }

    pub fn touched_by(&mut self, win: u32, top: u32, r: Rect) {
        if let Some(t) = self.tops.get_mut(&top) {
            let all = t.pic.borrow().rect();
            t.touch(r.and(&all));
        }
        if !self.damages.is_empty() {
            self.damaged_window(win, r);
        }
    }

    // ------------------------------------------------------------------ requests on the tree

    #[allow(clippy::too_many_arguments)]
    pub fn create_window(&mut self, c: usize, id: u32, parent: u32, depth: u8, at: (i32, i32, i32, i32, i32), class: u16, visual: u32) -> R {
        let id = self.new_id(c, id)?;
        let p = self.win(parent)?;
        let (x, y, w, h, bw) = at;
        if w == 0 || h == 0 {
            return bad(VALUE, 0);
        }
        let only = match class {
            0 => p.input_only,
            1 => false,
            2 => true,
            _ => return bad(VALUE, class as u32),
        };
        if !only && p.input_only || only && (depth != 0 || bw != 0) {
            return bad(MATCH, id);
        }
        if p.deep >= DEEPEST {
            return bad(ALLOC, id);
        }
        let (visual, depth) = match (only, visual, depth) {
            (true, ..) => (if visual == 0 { p.visual } else { visual }, 0),
            (_, 0, 0) => (p.visual, p.depth),
            (_, 0, d) if d == p.depth => (p.visual, d),
            (_, VIS24, 0 | 24) => (VIS24, 24),
            (_, VIS32, 0 | 32) => (VIS32, 32),
            _ => return bad(MATCH, visual),
        };
        let same = depth == p.depth;
        let border = if same { p.border.clone() } else { Ground::Pixel(0) };
        let (deep, cmap) = (p.deep + 1, if visual == p.visual { p.cmap } else { 0 });
        let new = Window { parent, deep, x, y, w, h, bw, depth, visual, input_only: only, border, win_gravity: 1, planes: u32::MAX, cmap, vis: 3, ..Default::default() };
        self.windows.insert(id, new);
        if let Some(p) = self.windows.get_mut(&parent) {
            p.children.push(id);
        }
        if let Some(cl) = self.client(c) {
            cl.count += 1;
        }
        Ok(())
    }

    /// Told to who watches the window, and to who watches its parent (the event's window is then the parent).
    pub fn structure(&mut self, id: u32, parent: u32, make: impl Fn(u32) -> Wr) {
        self.deliver(id, mask::STRUCTURE_NOTIFY, &make(id));
        self.deliver(parent, mask::SUBSTRUCTURE_NOTIFY, &make(parent));
    }

    /// The client that manages `parent`'s children, unless it is `c` itself.
    fn manager(&self, parent: u32, c: usize, bit: u32) -> Option<usize> {
        self.windows.get(&parent)?.masks.iter().find(|m| m.1 & bit != 0 && m.0 != c).map(|m| m.0)
    }

    pub fn map_window(&mut self, c: usize, id: u32) -> R {
        let w = self.win(id)?;
        if w.mapped || id == ROOT {
            return Ok(());
        }
        let (parent, over) = (w.parent, w.override_redirect);
        if let Some(m) = self.manager(parent, c, mask::SUBSTRUCTURE_REDIRECT).filter(|_| !over) {
            self.send(m, ev(20, 0).u32(parent).u32(id));
            return Ok(());
        }
        self.do_map(id)
    }

    fn do_map(&mut self, id: u32) -> R {
        let w = self.win(id)?;
        let (parent, over, only, size, depth) = (w.parent, w.override_redirect, w.input_only, (w.w + 2 * w.bw, w.h + 2 * w.bw), w.depth);
        if parent == ROOT && !only {
            // its picture first: no memory, no window
            let b = self.new_picture(Self::owner(id), size.0, size.1, depth)?;
            let pic = std::rc::Rc::new(std::cell::RefCell::new(b));
            let old = self.tops.get(&id).map_or(0, |t| t.surface);
            self.tops.insert(id, Top { pic, changed: vec![], shown: true, fresh: true, surface: old });
        }
        let Some(top) = self.top_of(id) else { return Ok(()) };
        let was = self.remember(top);
        self.win_mut(id)?.mapped = true;
        self.structure(id, parent, |e| ev(19, 0).u32(e).u32(id).u8(over as u8));
        self.settle(top, was, Keep::new());
        if parent == ROOT && !only {
            let b = Rect::new(0, 0, size.0, size.1);
            self.touched(id, b);
        }
        Ok(())
    }

    pub fn unmap_window(&mut self, id: u32, configured: bool) {
        let Some(w) = self.windows.get(&id) else { return };
        if !w.mapped || id == ROOT {
            return;
        }
        let parent = w.parent;
        let Some(top) = self.top_of(id) else { return };
        let was = self.remember(top);
        if let Some(w) = self.windows.get_mut(&id) {
            w.mapped = false;
        }
        self.structure(id, parent, |e| ev(18, 0).u32(e).u32(id).u8(configured as u8));
        if parent == ROOT {
            if let Some(t) = self.tops.get_mut(&id) {
                (t.shown, t.fresh) = (false, true);
                t.changed.clear();
                t.pic = self.blank.clone();
            }
            self.layout(id, 0, 0, &Region::new(), false);
            self.tree_changed = true;
        } else {
            self.settle(top, was, Keep::new());
        }
        self.hidden(id);
    }

    pub fn destroy_window(&mut self, id: u32) {
        if id == ROOT || !self.windows.contains_key(&id) {
            return;
        }
        self.unmap_window(id, false);
        let all = self.subtree(id);
        // what is inside goes first
        for w in all.into_iter().rev() {
            let Some(parent) = self.windows.get(&w).map(|w| w.parent) else { continue };
            self.structure(w, parent, |e| ev(17, 0).u32(e).u32(w));
            self.windows.remove(&w);
            if let Some(p) = self.windows.get_mut(&parent) {
                p.children.retain(|k| *k != w);
            }
            if let Some(c) = self.client(Self::owner(w)) {
                c.count = c.count.saturating_sub(1);
            }
            self.tops.remove(&w);
            self.window_gone(w);
        }
        self.tree_changed = true;
    }

    /// A window's owner is gone or its picture in question: grabs, focus, selections, wishes.
    fn window_gone(&mut self, w: u32) {
        let lost: Vec<u32> = self.selections.iter().filter(|(_, s)| s.window == w).map(|(a, _)| *a).collect();
        for a in lost {
            if let Some(s) = self.selections.get_mut(&a) {
                (s.window, s.client) = (0, 0);
            }
            self.selection_told(a, 1);
        }
        self.sel_watch.retain(|s| s.window != w);
        for c in self.clients.iter_mut().flatten() {
            c.save.retain(|s| *s != w);
            c.cursor_notify.retain(|s| s.0 != w);
        }
        self.input_window_gone(w);
        self.randr.watch.retain(|r| r.1 != w);
        self.xkb_window_gone(w);
        self.damage_window_gone(w);
    }

    /// A window of a save-set whose keeper leaves: out to the root, mapped, when it is inside one of
    /// the keeper's.
    pub fn rescue(&mut self, keeper: usize, id: u32) {
        let mut p = self.windows.get(&id).map_or(0, |w| w.parent);
        let mut inside = false;
        while p != 0 {
            inside |= Self::owner(p) == keeper;
            p = self.windows.get(&p).map_or(0, |w| w.parent);
        }
        if inside {
            let (x, y) = self.at(id);
            let bw = self.windows.get(&id).map_or(0, |w| w.bw);
            let _ = self.reparent(0, id, ROOT, x - bw, y - bw);
        }
        if self.windows.contains_key(&id) {
            let _ = self.map_window(0, id);
        }
    }

    pub fn reparent(&mut self, c: usize, id: u32, to: u32, x: i32, y: i32) -> R {
        let w = self.win(id)?;
        let p = self.win(to)?;
        if id == ROOT || self.inside(to, id) || p.input_only && !w.input_only || matches!(w.bg, Ground::Parent) && p.depth != w.depth {
            return bad(MATCH, id);
        }
        let deepest = self.subtree(id).iter().filter_map(|k| Some(self.windows.get(k)?.deep)).max().unwrap_or(0) - w.deep;
        if p.deep + 1 + deepest > DEEPEST {
            return bad(ALLOC, id);
        }
        let (was, over, mapped, from) = (p.deep + 1, w.override_redirect, w.mapped, w.parent);
        let shift = was as i64 - w.deep as i64;
        self.unmap_window(id, false);
        for k in self.subtree(id) {
            if let Some(w) = self.windows.get_mut(&k) {
                w.deep = (w.deep as i64 + shift) as u32;
            }
        }
        self.tops.remove(&id);
        if let Some(p) = self.windows.get_mut(&from) {
            p.children.retain(|k| *k != id);
        }
        if let Some(p) = self.windows.get_mut(&to) {
            p.children.push(id);
        }
        let w = self.win_mut(id)?;
        (w.parent, w.x, w.y) = (to, x, y);
        let e = |at: u32| ev(21, 0).u32(at).u32(id).u32(to).i16(x).i16(y).u8(over as u8);
        self.deliver(id, mask::STRUCTURE_NOTIFY, &e(id));
        self.deliver(from, mask::SUBSTRUCTURE_NOTIFY, &e(from));
        if to != from {
            self.deliver(to, mask::SUBSTRUCTURE_NOTIFY, &e(to));
        }
        if mapped {
            self.map_window(c, id)?;
        }
        Ok(())
    }

    /// ConfigureWindow: `v` the values asked, in the order of `bits`.
    pub fn configure(&mut self, c: usize, id: u32, bits: u16, v: &[u32]) -> R {
        let mut at = v.iter();
        let mut get = |b: u16| (bits & (1 << b) != 0).then(|| at.next().copied().unwrap_or(0));
        let (x, y, nw, nh, bw, sib, mode) = (get(0), get(1), get(2), get(3), get(4), get(5), get(6));
        let w = self.win(id)?;
        if id == ROOT {
            return Ok(());
        }
        let signed = |v: Option<u32>, old: i32| v.map_or(old, |v| v as u16 as i16 as i32);
        let size = |v: Option<u32>, old: i32| v.map_or(old, |v| v as u16 as i32);
        let new = (signed(x, w.x), signed(y, w.y), size(nw, w.w), size(nh, w.h), size(bw, w.bw));
        if new.2 == 0 || new.3 == 0 {
            return bad(VALUE, 0);
        }
        if w.input_only && bw.is_some_and(|b| b != 0) {
            return bad(MATCH, id);
        }
        let mode = match mode {
            Some(m) if m > 4 => return bad(VALUE, m),
            Some(m) => Some(m as u8),
            None => None,
        };
        if let Some(s) = sib {
            if mode.is_none() || s == id || self.win(s)?.parent != w.parent {
                return bad(MATCH, s);
            }
        }
        let (parent, over, old) = (w.parent, w.override_redirect, (w.x, w.y, w.w, w.h, w.bw));
        if let Some(m) = self.manager(parent, c, mask::SUBSTRUCTURE_REDIRECT).filter(|_| !over) {
            let e = ev(23, mode.unwrap_or(0)).u32(parent).u32(id).u32(sib.unwrap_or(0)).i16(new.0).i16(new.1).u16(new.2 as u16).u16(new.3 as u16).u16(new.4 as u16).u16(bits);
            self.send(m, e);
            return Ok(());
        }
        let mut new = new;
        if (new.2, new.3) != (old.2, old.3) {
            if let Some(m) = self.manager(id, c, mask::RESIZE_REDIRECT) {
                self.send(m, ev(25, 0).u32(id).u16(new.2 as u16).u16(new.3 as u16));
                (new.2, new.3) = (old.2, old.3);
            }
        }
        let order = mode.and_then(|m| self.restacked(id, parent, sib, m));
        if new == old && order.is_none() {
            return Ok(());
        }
        // a top window of another size needs a picture of that size, before anything is told
        let grown = (new.2 + 2 * new.4, new.3 + 2 * new.4);
        let shown = parent == ROOT && self.tops.get(&id).is_some_and(|t| t.shown);
        let resized = grown != (old.2 + 2 * old.4, old.3 + 2 * old.4);
        let pic = if shown && resized {
            let depth = self.win(id)?.depth;
            Some(self.new_picture(Self::owner(id), grown.0, grown.1, depth)?)
        } else {
            None
        };
        let above = {
            let kids = order.as_ref().or(self.windows.get(&parent).map(|p| &p.children));
            kids.and_then(|k| k.iter().position(|w| *w == id).and_then(|i| i.checked_sub(1)).map(|i| k[i])).unwrap_or(0)
        };
        let e = |at: u32| ev(22, 0).u32(at).u32(id).u32(above).i16(new.0).i16(new.1).u16(new.2 as u16).u16(new.3 as u16).u16(new.4 as u16).u8(over as u8);
        self.structure(id, parent, e);
        let Some(top) = self.top_of(id) else { return Ok(()) };
        let mut pushed: Vec<(u32, i32, i32)> = vec![];
        if let Some(mut b) = pic {
            if let Some(t) = self.tops.get_mut(&id) {
                let o = t.pic.borrow();
                let (r, all) = (o.rect(), Region::rect(b.rect()));
                draw::copy(&o, 0, 0, &mut b, r, &all, 3, u32::MAX);
                drop(o);
                t.pic = Rc::new(std::cell::RefCell::new(b));
                (t.fresh, t.changed) = (true, vec![Rect::new(0, 0, grown.0, grown.1)]);
            }
        }
        self.change(top, |s| {
            if let Some(o) = order {
                if let Some(p) = s.windows.get_mut(&parent) {
                    p.children = o;
                }
            }
            let mut keep = Keep::new();
            let Some(w) = s.windows.get_mut(&id) else { return keep };
            (w.x, w.y, w.w, w.h, w.bw) = new;
            let (dw, dh) = (new.2 - old.2, new.3 - old.3);
            if (dw, dh) != (0, 0) {
                keep.insert(id, (w.bit_gravity != 0).then(|| pull(w.bit_gravity, dw, dh)));
                for k in w.children.clone() {
                    let Some(k_) = s.windows.get_mut(&k) else { continue };
                    let (gx, gy) = match k_.win_gravity {
                        // static: where it was on the screen
                        10 => (old.0 - new.0, old.1 - new.1),
                        g => pull(g, dw, dh),
                    };
                    if (gx, gy) != (0, 0) {
                        k_.x += gx;
                        k_.y += gy;
                        pushed.push((k, k_.x, k_.y));
                    }
                }
            }
            keep
        });
        for (k, x, y) in pushed {
            if self.windows.get(&k).is_some_and(|w| w.win_gravity == 0) {
                self.unmap_window(k, true);
            } else {
                self.structure(k, id, |e| ev(24, 0).u32(e).u32(k).i16(x).i16(y));
            }
        }
        Ok(())
    }

    /// The parent's children in their new order (None: as they are).
    fn restacked(&self, id: u32, parent: u32, sib: Option<u32>, mode: u8) -> Option<Vec<u32>> {
        let kids = &self.windows.get(&parent)?.children;
        let me = kids.iter().position(|k| *k == id)?;
        let meets = |a: u32, b: u32| {
            let of = |w: u32| self.windows.get(&w).filter(|w| w.mapped).map_or(Rect::default(), |w| w.outer().moved(w.x + w.bw, w.y + w.bw));
            !of(a).and(&of(b)).empty()
        };
        let over = |k: &u32| sib.is_none_or(|s| s == *k) && meets(id, *k);
        let hidden = kids[me + 1..].iter().any(over);
        let hides = kids[..me].iter().any(over);
        let up = match mode {
            0 => true,
            1 => false,
            2 if hidden => true,
            3 if hides => false,
            4 if hidden => true,
            4 if hides => false,
            _ => return None,
        };
        let mut v: Vec<u32> = kids.iter().copied().filter(|k| *k != id).collect();
        let to = match sib.filter(|_| mode < 2).and_then(|s| v.iter().position(|k| *k == s)) {
            Some(i) => i + up as usize,
            None if up => v.len(),
            None => 0,
        };
        v.insert(to, id);
        (v != *kids).then_some(v)
    }

    /// CirculateWindow: the lowest hidden child raised, or the highest that hides another lowered.
    pub fn circulate(&mut self, c: usize, id: u32, down: bool) -> R {
        let kids = self.win(id)?.children.clone();
        let mode = if down { 3 } else { 2 };
        let pick = |s: &Server, k: &u32| s.restacked(*k, id, None, mode).is_some();
        let k = if down { kids.iter().rev().find(|k| pick(self, k)) } else { kids.iter().find(|k| pick(self, k)) };
        let Some(&k) = k else { return Ok(()) };
        if let Some(m) = self.manager(id, c, mask::SUBSTRUCTURE_REDIRECT) {
            self.send(m, ev(27, 0).u32(id).u32(k).u32(0).u8(down as u8));
            return Ok(());
        }
        let order = self.restacked(k, id, None, mode);
        if let (Some(o), Some(top)) = (order, self.top_of(k)) {
            self.change(top, |s| {
                if let Some(p) = s.windows.get_mut(&id) {
                    p.children = o;
                }
                Keep::new()
            });
        }
        self.structure(k, id, |e| ev(26, 0).u32(e).u32(k).u32(0).u8(down as u8));
        Ok(())
    }

    /// A shape of a window changed: who sees what is worked out again.
    pub fn reshaped(&mut self, id: u32, f: impl FnOnce(&mut Window)) {
        let Some(top) = self.top_of(id) else { return };
        self.change(top, |s| {
            if let Some(w) = s.windows.get_mut(&id) {
                f(w);
            }
            Keep::new()
        });
        if top == id {
            if let Some(t) = self.tops.get_mut(&id) {
                t.fresh = true;
                let r = t.pic.borrow().rect();
                t.touch(r);
            }
        }
    }

    /// A border's colour or picture changed: drawn again.
    pub fn border_again(&mut self, id: u32) {
        let Some(w) = self.windows.get(&id).filter(|w| w.seen) else { return };
        let ring = w.edge.sub(&Region::rect(Rect::new(w.ax, w.ay, w.w, w.h)));
        self.paint_border(id, &ring);
    }

    // ------------------------------------------------------------------ properties

    pub fn change_property(&mut self, c: usize, id: u32, mode: u8, name: u32, kind: u32, format: u8, data: &[u8]) -> R {
        self.need_atom(name)?;
        self.need_atom(kind)?;
        if mode > 2 {
            return bad(VALUE, mode as u32);
        }
        let old = self.win(id)?.props.get(&name);
        if mode != 0 && old.is_some_and(|p| p.kind != kind || p.format != format) {
            return bad(MATCH, id);
        }
        if old.is_none() && self.win(id)?.props.len() >= MOST_PROPS {
            return bad(ALLOC, id);
        }
        let had = if mode == 0 { 0 } else { old.map_or(0, |p| p.data.len()) };
        // who writes pays, so nobody can fill another's share
        let charge = self.charge(c, (had + data.len() + 64) as u64)?;
        let w = self.win_mut(id)?;
        let mut old = w.props.remove(&name).filter(|_| mode != 0).map(|p| p.data).unwrap_or_default();
        match mode {
            0 => old = data.to_vec(),
            1 => {
                old.splice(0..0, data.iter().copied());
            }
            _ => old.extend_from_slice(data),
        }
        w.props.insert(name, Prop { kind, format, data: old, charge });
        self.property_told(id, name, false);
        Ok(())
    }

    pub fn property_told(&mut self, id: u32, name: u32, gone: bool) {
        let e = ev(28, 0).u32(id).u32(name).u32(self.now).u8(gone as u8);
        self.deliver(id, mask::PROPERTY_CHANGE, &e);
    }
}
