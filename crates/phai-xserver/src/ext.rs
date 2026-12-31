//! The extensions by name and number, and the small ones: BIG-REQUESTS, XFIXES (regions, wishes to
//! hear of selections and pointers), SHAPE, Composite (every top window has its own picture here
//! already), X-Resource, XC-MISC, Generic Events.

use crate::region::{Rect, Region};
use crate::server::*;
use crate::window::mask;
use crate::wire::*;
use crate::{cursor, damage, gc, randr, render, shm, sync, window, xi2, xkb};

pub const XFIXES: u8 = 130;
pub const XFIXES_EVENT: u8 = 65;
pub const REGION: u8 = 129;
const SHAPE_EVENT: u8 = 67;
/// Rectangles of one region a client makes, at most.
const MOST_RECTS: usize = 65_536;

/// Each extension: its name, the number of its requests, its first event and first error.
const ALL: [(&str, u8, u8, u8); 15] = [
    ("BIG-REQUESTS", 128, 0, 0),
    ("MIT-SHM", shm::OP, shm::EVENT, shm::ERROR),
    ("XFIXES", XFIXES, XFIXES_EVENT, REGION),
    ("SHAPE", 131, SHAPE_EVENT, 0),
    ("RENDER", render::OP, 0, render::ERROR),
    ("XKEYBOARD", xkb::OP, xkb::EVENT, 136),
    ("XInputExtension", xi2::OP, xi2::EVENT, xi2::ERROR),
    ("RANDR", randr::OP, randr::EVENT, randr::ERROR),
    ("SYNC", sync::OP, sync::EVENT, sync::ERROR),
    ("DAMAGE", damage::OP, damage::EVENT, damage::ERROR),
    ("Composite", 138, 0, 0),
    ("XINERAMA", 139, 0, 0),
    ("X-Resource", 140, 0, 0),
    ("XC-MISC", 141, 0, 0),
    ("Generic Event Extension", 143, 0, 0),
];

impl Server {
    pub fn extension_named(&self, n: &[u8]) -> (bool, u8, u8, u8) {
        ALL.iter().find(|e| e.0.as_bytes() == n).map_or((false, 0, 0, 0), |e| (true, e.1, e.2, e.3))
    }

    pub fn extension_names(&self) -> Vec<&'static str> {
        ALL.iter().map(|e| e.0).collect()
    }

    pub fn extension(&mut self, c: usize, op: u8, data: u8, r: Rd) -> R {
        match op {
            128 if data == 0 => {
                if let Some(c) = self.client(c) {
                    c.big = true;
                }
                self.reply(c, 0, Wr::default().u32(MOST_BIG as u32));
                Ok(())
            }
            shm::OP => self.shm_request(c, data, r),
            XFIXES => self.xfixes(c, data, r),
            131 => self.shape(c, data, r),
            render::OP => self.render(c, data, r),
            xkb::OP => self.xkb_request(c, data, r),
            xi2::OP => self.xinput(c, data, r),
            randr::OP => self.randr_request(c, data, r),
            sync::OP => self.sync_request(c, data, r),
            damage::OP => self.damage_request(c, data, r),
            138 => self.composite(c, data, r),
            139 => self.xinerama_request(c, data, r),
            140 => self.resources(c, data, r),
            141 => self.misc(c, data, r),
            143 if data == 0 => {
                self.reply(c, 0, Wr::default().u16(1).u16(0));
                Ok(())
            }
            _ => bad(REQUEST, 0),
        }
    }

    // ------------------------------------------------------------------ XFIXES

    pub fn region(&self, id: u32) -> R<&Region> {
        match self.res.get(&id) {
            Some(Res::Region(r)) => Ok(r),
            _ => bad(REGION, id),
        }
    }

    pub fn set_region(&mut self, id: u32, v: Region) -> R {
        match self.res.get_mut(&id) {
            Some(Res::Region(r)) => {
                *r = v;
                Ok(())
            }
            _ => bad(REGION, id),
        }
    }

    pub fn rects_region(r: &mut Rd) -> R<Region> {
        let v = r.rects()?;
        if v.len() > MOST_RECTS {
            return bad(ALLOC, 0);
        }
        Ok(Region::from_rects(&v.into_iter().map(|(x, y, w, h)| Rect::new(x, y, w, h)).collect::<Vec<_>>()))
    }

    /// The pointer as a picture: its corner's place, size, hot spot, pixels.
    fn cursor_image(&self) -> (Wr, u32, usize, Vec<u32>, u32) {
        let k = self.pointer_look();
        let (mut w, mut h, mut hx, mut hy, mut v, mut name) = (1, 1, 0, 0, vec![0], 0);
        if let Some(k) = &k {
            name = *k.name.borrow();
            let one = match &k.look {
                cursor::Look::Moving(m) => m.first().map(|m| &m.0.look),
                l => Some(l),
            };
            if let Some(cursor::Look::Picture { w: pw, h: ph, hx: x, hy: y, px, .. }) = one {
                (w, h, hx, hy, v) = (*pw, *ph, *x, *y, px.borrow().clone());
            }
        }
        let b = Wr::default().i16(self.input.x).i16(self.input.y).u16(w as u16).u16(h as u16).u16(hx as u16).u16(hy as u16).u32(k.map_or(0, |k| k.serial));
        (b, name, v.len(), v, 0)
    }

    /// The pointer's picture is another: who asked is told.
    pub fn cursor_told(&mut self, serial: u32) {
        let now = self.now;
        let name = self.pointer_look().map_or(0, |k| *k.name.borrow());
        for c in 1..self.clients.len() {
            let Some(to) = self.client(c).map(|c| c.cursor_notify.clone()) else { continue };
            for (w, m) in to {
                if m & 1 != 0 {
                    self.send(c, ev(XFIXES_EVENT + 1, 0).u32(w).u32(serial).u32(now).u32(name));
                }
            }
        }
    }

    fn xfixes(&mut self, c: usize, op: u8, mut r: Rd) -> R {
        match op {
            0 => {
                let v = (r.u32()?, r.u32()?).min((5, 0));
                self.reply(c, 0, Wr::default().u32(v.0).u32(v.1));
            }
            1 => {
                let (mode, _, _) = (r.u8()?, r.u8()?, r.u16()?);
                return self.core(c, 6, mode, r);
            }
            2 => {
                let (w, a, m) = (r.u32()?, r.u32()?, r.u32()?);
                self.win(w)?;
                self.need_atom(a)?;
                if m > 7 {
                    return bad(VALUE, m);
                }
                self.sel_watch.retain(|s| (s.client, s.window, s.selection) != (c, w, a));
                if m != 0 {
                    if self.sel_watch.iter().filter(|s| s.client == c).count() >= 1024 {
                        return bad(ALLOC, w);
                    }
                    self.sel_watch.push(SelWatch { client: c, window: w, selection: a, mask: m });
                }
            }
            3 => {
                let (w, m) = (r.u32()?, r.u32()?);
                self.win(w)?;
                if let Some(c) = self.client(c) {
                    c.cursor_notify.retain(|k| k.0 != w);
                    if m != 0 && c.cursor_notify.len() < 256 {
                        c.cursor_notify.push((w, m));
                    }
                }
            }
            4 | 25 => {
                let (b, name, _, v, _) = self.cursor_image();
                let b = if op == 4 { b.zeros(8) } else { b.u32(name).u16(0).zeros(2) };
                let mut b = v.iter().fold(b, |b, p| b.u32(*p));
                if op == 25 && name != 0 {
                    let n = self.atom_names[name as usize].clone();
                    b.0[20..22].copy_from_slice(&(n.len() as u16).to_le_bytes());
                    b = b.bytes(&n);
                }
                self.reply(c, 0, b);
            }
            5 => {
                let id = self.new_id(c, r.u32()?)?;
                let v = Self::rects_region(&mut r)?;
                self.add(id, Res::Region(v));
            }
            6 => {
                let id = self.new_id(c, r.u32()?)?;
                let p = self.pixmap(r.u32()?)?;
                if p.borrow().depth != 1 {
                    return bad(MATCH, id);
                }
                let v = gc::bits(&p.borrow());
                self.add(id, Res::Region(v));
            }
            7 => {
                let (id, w, kind) = (self.new_id(c, r.u32()?)?, r.u32()?, r.u8()?);
                let v = self.shape_of(w, kind)?;
                self.add(id, Res::Region(v));
            }
            8 | 9 => {
                let (id, from) = (self.new_id(c, r.u32()?)?, r.u32()?);
                let v = if op == 8 { self.gc(from)?.clip.clone() } else { self.picture_clip(from)? };
                let Some(v) = v else { return bad(MATCH, from) };
                self.add(id, Res::Region((*v).clone()));
            }
            10 => {
                let id = r.u32()?;
                self.region(id)?;
                self.free(id);
            }
            11 => {
                let id = r.u32()?;
                let v = Self::rects_region(&mut r)?;
                self.set_region(id, v)?;
            }
            12 | 18 => {
                let v = self.region(r.u32()?)?;
                let v = if op == 12 { v.clone() } else { Region::rect(v.bounds()) };
                self.set_region(r.u32()?, v)?;
            }
            13..=15 => {
                let (a, b) = (self.region(r.u32()?)?, self.region(r.u32()?)?);
                let v = match op {
                    13 => a.or(b),
                    14 => a.and(b),
                    _ => a.sub(b),
                };
                self.set_region(r.u32()?, v)?;
            }
            16 => {
                let a = self.region(r.u32()?)?;
                let b = Rect::new(r.i16()?, r.i16()?, r.u16()? as i32, r.u16()? as i32);
                let v = Region::rect(b).sub(a);
                self.set_region(r.u32()?, v)?;
            }
            17 => {
                let id = r.u32()?;
                let v = self.region(id)?.moved(r.i16()?, r.i16()?);
                let v = v.and(&Region::rect(Rect { x0: -65536, y0: -65536, x1: 65536, y1: 65536 }));
                self.set_region(id, v)?;
            }
            19 => {
                let v = self.region(r.u32()?)?;
                let one = |w: Wr, r: &Rect| w.i16(r.x0).i16(r.y0).u16(r.w().min(65535) as u16).u16(r.h().min(65535) as u16);
                let b = v.rects().iter().fold(one(Wr::default(), &v.bounds()).zeros(16), one);
                self.reply(c, 0, b);
            }
            20 | 22 => {
                let (g, id, x, y) = (r.u32()?, r.u32()?, r.i16()?, r.i16()?);
                let v = if id == 0 { None } else { Some(std::rc::Rc::new(self.region(id)?.clone())) };
                if op == 22 {
                    return self.set_picture_clip(g, v, x, y);
                }
                self.gc(g)?;
                if let Some(Res::Gc(g)) = self.res.get_mut(&g) {
                    (g.clip, g.clip_org) = (v, (x, y));
                }
            }
            21 => {
                let (w, kind) = (r.u32()?, r.u8()?);
                r.skip(3)?;
                let (x, y, id) = (r.i16()?, r.i16()?, r.u32()?);
                let v = if id == 0 { None } else { Some(self.region(id)?.moved(x, y)) };
                self.set_shape(w, kind, v)?;
            }
            23 => {
                let (k, n) = (self.cursor_of(r.u32()?)?, r.u16()? as usize);
                r.skip(2)?;
                *k.name.borrow_mut() = self.atom(r.padded(n)?);
            }
            24 => {
                let a = *self.cursor_of(r.u32()?)?.name.borrow();
                let n = self.atom_names[a as usize].clone();
                self.reply(c, 0, Wr::default().u32(a).u16(n.len() as u16).zeros(18).bytes(&n));
            }
            26 | 27 => {}
            28 => {
                let (from, to) = (r.u32()?, r.u32()?);
                let (l, ri, t, b) = (r.u16()? as i32, r.u16()? as i32, r.u16()? as i32, r.u16()? as i32);
                let v: Vec<Rect> = self.region(from)?.rects().iter().map(|r| Rect { x0: r.x0 - l, y0: r.y0 - t, x1: r.x1 + ri, y1: r.y1 + b }).collect();
                self.set_region(to, Region::from_rects(&v))?;
            }
            29 | 30 => {
                self.win(r.u32()?)?;
            }
            // barriers hold the pointer, which is the person's: made, and hold nothing
            31 => {
                let id = self.new_id(c, r.u32()?)?;
                self.add(id, Res::Fence(false));
            }
            32 => {
                let id = r.u32()?;
                if matches!(self.res.get(&id), Some(Res::Fence(_))) {
                    self.free(id);
                }
            }
            _ => return bad(REQUEST, 0),
        }
        Ok(())
    }

    // ------------------------------------------------------------------ SHAPE

    /// A window's shape of a kind (0 all of it, 1 its inside, 2 where it takes the pointer), from
    /// its inside's corner; where none is set, the window itself.
    fn shape_of(&self, w: u32, kind: u8) -> R<Region> {
        let w = self.win(w)?;
        let whole = if kind == 1 { Rect::new(0, 0, w.w, w.h) } else { w.outer() };
        let s = match kind {
            0 => &w.bounding,
            1 => &w.clipping,
            2 => &w.input,
            _ => return bad(VALUE, kind as u32),
        };
        Ok(s.clone().unwrap_or(Region::rect(whole)))
    }

    fn set_shape(&mut self, id: u32, kind: u8, v: Option<Region>) -> R {
        if kind > 2 {
            return bad(VALUE, kind as u32);
        }
        self.win(id)?;
        if id == ROOT {
            return Ok(());
        }
        if kind == 2 {
            self.win_mut(id)?.input = v;
            self.tree_changed = true;
        } else {
            self.reshaped(id, |w: &mut window::Window| if kind == 0 { w.bounding = v } else { w.clipping = v });
        }
        let w = self.win(id)?;
        let shaped = [&w.bounding, &w.clipping, &w.input][kind as usize].is_some();
        let to = w.shape_watch.clone();
        let b = self.shape_of(id, kind)?.bounds();
        let e = ev(SHAPE_EVENT, kind).u32(id).i16(b.x0).i16(b.y0).u16(b.w() as u16).u16(b.h() as u16).u32(self.now).u8(shaped as u8);
        for c in to {
            self.send(c, e.clone());
        }
        Ok(())
    }

    fn shape(&mut self, c: usize, op: u8, mut r: Rd) -> R {
        match op {
            0 => self.reply(c, 0, Wr::default().u16(1).u16(1)),
            1..=3 => {
                let (how, kind, extra) = (r.u8()?, r.u8()?, r.u8()?);
                r.skip(1)?;
                let (id, x, y) = (r.u32()?, r.i16()?, r.i16()?);
                self.win(id)?;
                let new = match op {
                    1 => Some(Self::rects_region(&mut r)?),
                    2 => match r.u32()? {
                        0 => None,
                        p => {
                            let p = self.pixmap(p)?;
                            if p.borrow().depth != 1 {
                                return bad(MATCH, id);
                            }
                            let v = gc::bits(&p.borrow());
                            Some(v)
                        }
                    },
                    _ => Some(self.shape_of(r.u32()?, extra)?),
                };
                let Some(new) = new.map(|n| n.moved(x, y)) else { return self.set_shape(id, kind, None) };
                let old = self.shape_of(id, kind)?;
                let v = match how {
                    0 => new,
                    1 => old.or(&new),
                    2 => old.and(&new),
                    3 => old.sub(&new),
                    4 => new.sub(&old),
                    _ => return bad(VALUE, how as u32),
                };
                self.set_shape(id, kind, Some(v))?;
            }
            4 => {
                let kind = r.u8()?;
                r.skip(3)?;
                let (id, x, y) = (r.u32()?, r.i16()?, r.i16()?);
                let w = self.win(id)?;
                let s = match kind {
                    0 => &w.bounding,
                    1 => &w.clipping,
                    _ => &w.input,
                };
                if let Some(s) = s.as_ref().map(|s| s.moved(x, y)) {
                    self.set_shape(id, kind, Some(s))?;
                }
            }
            5 => {
                let id = r.u32()?;
                let w = self.win(id)?;
                let one = |w: Wr, r: Rect| w.i16(r.x0).i16(r.y0).u16(r.w() as u16).u16(r.h() as u16);
                let b = Wr::default().u8(w.bounding.is_some() as u8).u8(w.clipping.is_some() as u8).zeros(2);
                let b = one(one(b, self.shape_of(id, 0)?.bounds()), self.shape_of(id, 1)?.bounds());
                self.reply(c, 0, b);
            }
            6 => {
                let (id, on) = (r.u32()?, r.u8()? != 0);
                let v = &mut self.win_mut(id)?.shape_watch;
                v.retain(|k| *k != c);
                if on {
                    v.push(c);
                }
            }
            7 => {
                let on = self.win(r.u32()?)?.shape_watch.contains(&c);
                self.reply(c, on as u8, Wr::default());
            }
            8 => {
                let (id, kind) = (r.u32()?, r.u8()?);
                let v = self.shape_of(id, kind)?;
                let b = Wr::default().u32(v.rects().len() as u32).zeros(20);
                let b = v.rects().iter().fold(b, |b, r| b.i16(r.x0).i16(r.y0).u16(r.w() as u16).u16(r.h() as u16));
                self.reply(c, 3, b);
            }
            _ => return bad(REQUEST, 0),
        }
        Ok(())
    }

    // ------------------------------------------------------------------ Composite, X-Resource, XC-MISC

    fn composite(&mut self, c: usize, op: u8, mut r: Rd) -> R {
        match op {
            0 => {
                let v = (r.u32()?, r.u32()?).min((0, 4));
                self.reply(c, 0, Wr::default().u32(v.0).u32(v.1));
            }
            // windows at the top have pictures of their own always; those inside are drawn in them
            1..=4 => {
                self.win(r.u32()?)?;
            }
            5 => {
                let id = self.new_id(c, r.u32()?)?;
                let w = self.win(r.u32()?)?;
                let v = w.edge.moved(-w.ax, -w.ay);
                self.add(id, Res::Region(v));
            }
            6 => {
                let (w, id) = (r.u32()?, r.u32()?);
                self.new_id(c, id)?;
                self.win(w)?;
                let Some(t) = self.tops.get(&w) else { return bad(MATCH, w) };
                let p = t.pic.clone();
                self.add(id, Res::Pixmap(p));
            }
            7 => {
                self.win(r.u32()?)?;
                self.reply(c, 0, Wr::default().u32(ROOT));
            }
            8 => {}
            _ => return bad(REQUEST, 0),
        }
        Ok(())
    }

    fn resources(&mut self, c: usize, op: u8, mut r: Rd) -> R {
        match op {
            0 => self.reply(c, 0, Wr::default().u16(1).u16(2)),
            1 => {
                let v: Vec<u32> = std::iter::once(0).chain(self.clients.iter().flatten().map(|c| c.base)).collect();
                let b = v.iter().fold(Wr::default().u32(v.len() as u32).zeros(20), |b, v| b.u32(*v).u32(ID_MASK));
                self.reply(c, 0, b);
            }
            2 => {
                let k = Self::owner(r.u32()?);
                let mut n: std::collections::BTreeMap<&str, u32> = Default::default();
                *n.entry("WINDOW").or_default() = self.windows.keys().filter(|w| Self::owner(**w) == k).count() as u32;
                for (_, r) in self.res.iter().filter(|(id, _)| Self::owner(**id) == k) {
                    let t = match r {
                        Res::Pixmap(_) => "PIXMAP",
                        Res::Gc(_) => "GC",
                        Res::Font(_) => "FONT",
                        Res::Cursor(_) => "CURSOR",
                        Res::Picture(_) => "PICTURE",
                        Res::Glyphs(_) => "GLYPHSET",
                        _ => "OTHER",
                    };
                    *n.entry(t).or_default() += 1;
                }
                let mut b = Wr::default().u32(n.len() as u32).zeros(20);
                for (t, n) in n {
                    b = b.u32(self.atom(t.as_bytes())).u32(n);
                }
                self.reply(c, 0, b);
            }
            3 => {
                let k = Self::owner(r.u32()?);
                let n = self.client(k).map_or(0, |c| c.mem.get());
                self.reply(c, 0, Wr::default().u32(n as u32).u32((n >> 32) as u32));
            }
            4 | 5 => self.reply(c, 0, Wr::default().u32(0)),
            _ => return bad(REQUEST, 0),
        }
        Ok(())
    }

    fn misc(&mut self, c: usize, op: u8, mut r: Rd) -> R {
        let base = self.client(c).map_or(0, |c| c.base);
        // a window's or a resource's id in use, of this client
        let used = |s: &Server, id: u32| s.windows.contains_key(&id) || s.res.contains_key(&id);
        match op {
            0 => self.reply(c, 0, Wr::default().u16(1).u16(1)),
            1 => {
                // the longest run of free ids, among those between ones in use
                let mut v: Vec<u32> = self.windows.keys().chain(self.res.keys()).filter(|i| *i & !ID_MASK == base).map(|i| i & ID_MASK).collect();
                v.sort_unstable();
                v.push(ID_MASK + 1);
                let (mut at, mut best) = (1, (0, 0));
                for u in v {
                    if u > at && u - at > best.1 {
                        best = (at, u - at);
                    }
                    at = u + 1;
                }
                self.reply(c, 0, Wr::default().u32(base | best.0).u32(best.1));
            }
            2 => {
                let n = r.u32()?.min(65_536) as usize;
                let v: Vec<u32> = (1..=ID_MASK).map(|i| base | i).filter(|i| !used(self, *i)).take(n).collect();
                let b = v.iter().fold(Wr::default().u32(v.len() as u32).zeros(20), |b, i| b.u32(*i));
                self.reply(c, 0, b);
            }
            _ => return bad(REQUEST, 0),
        }
        Ok(())
    }

    /// Whoever keeps the windows (SubstructureRedirect on the root) told which Wayland surface shows
    /// which window, as Xwayland tells it.
    pub fn surface_told(&mut self, w: u32, surface: u32) {
        let a = self.atom(b"WL_SURFACE_ID");
        self.deliver(ROOT, mask::SUBSTRUCTURE_REDIRECT, &Wr(vec![33 | 0x80, 32, 0, 0]).u32(w).u32(a).u32(surface));
    }
}
