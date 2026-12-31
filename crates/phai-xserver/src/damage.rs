//! DAMAGE: what of a drawable changed, told to who asked. A window's is everything drawn in it and
//! in the windows inside it.

use crate::region::{Rect, Region};
use crate::server::*;
use crate::wire::*;

pub const OP: u8 = 137;
pub const EVENT: u8 = 90;
pub const ERROR: u8 = 149;
/// Damages at once, of all clients (each drawing looks through them).
const MOST: usize = 4096;

pub struct Damage {
    pub client: usize,
    pub drawable: u32,
    pub level: u8,
    /// Changed and not yet taken, from the drawable's corner.
    pub region: Region,
}

impl Server {
    /// Something drawn on window `win`, at `r` of its top window's picture.
    pub fn damaged_window(&mut self, win: u32, r: Rect) {
        for i in 0..self.damages.len() {
            let id = self.damages[i];
            let Some(Res::Damage(d)) = self.res.get(&id) else { continue };
            let on = d.drawable;
            let Some(w) = self.windows.get(&on) else { continue };
            let here = r.and(&w.outer().moved(w.ax, w.ay)).moved(-w.ax, -w.ay);
            if !here.empty() && self.inside(win, on) {
                self.damaged(id, &Region::rect(here));
            }
        }
    }

    pub fn damaged_pixmap(&mut self, id: u32, r: Rect) {
        for i in 0..self.damages.len() {
            let k = self.damages[i];
            if matches!(self.res.get(&k), Some(Res::Damage(d)) if d.drawable == id) {
                self.damaged(k, &Region::rect(r));
            }
        }
    }

    pub fn damage_window_gone(&mut self, w: u32) {
        for id in self.damages.clone() {
            if matches!(self.res.get(&id), Some(Res::Damage(d)) if d.drawable == w) {
                self.free(id);
            }
        }
    }

    fn damaged(&mut self, id: u32, r: &Region) {
        let Some(Res::Damage(d)) = self.res.get_mut(&id) else { return };
        let was = d.region.clone();
        let mut new = was.or(r);
        if new.rects().len() > 256 {
            new = Region::rect(new.bounds());
        }
        let said: Vec<Rect> = match d.level {
            0 => r.rects().to_vec(),
            1 => r.sub(&was).rects().to_vec(),
            2 if new.bounds() != was.bounds() => vec![new.bounds()],
            3 if was.is_empty() => vec![new.bounds()],
            _ => vec![],
        };
        d.region = new;
        let (c, on, level) = (d.client, d.drawable, d.level);
        let g = match self.windows.get(&on) {
            Some(w) => (w.x, w.y, w.w, w.h),
            None => self.pixmap(on).map_or((0, 0, 0, 0), |p| (0, 0, p.borrow().w, p.borrow().h)),
        };
        for (i, a) in said.iter().enumerate() {
            let more = if i + 1 < said.len() { 0x80 } else { 0 };
            let e = ev(EVENT, level | more).u32(on).u32(id).u32(self.now).i16(a.x0).i16(a.y0).u16(a.w() as u16).u16(a.h() as u16).i16(g.0).i16(g.1).u16(g.2 as u16).u16(g.3 as u16);
            self.send(c, e);
        }
    }

    pub fn damage_request(&mut self, c: usize, op: u8, mut r: Rd) -> R {
        match op {
            0 => self.reply(c, 0, Wr::default().u32(1).u32(1)),
            1 => {
                let (id, on, level) = (self.new_id(c, r.u32()?)?, r.u32()?, r.u8()?);
                if !self.windows.contains_key(&on) {
                    self.target(on, false)?;
                }
                if level > 3 {
                    return bad(VALUE, level as u32);
                }
                if self.damages.len() >= MOST {
                    return bad(ALLOC, id);
                }
                self.damages.push(id);
                self.add(id, Res::Damage(Damage { client: c, drawable: on, level, region: Region::new() }));
                // a window that is seen begins as changed all over
                if let Some(w) = self.windows.get(&on).filter(|w| w.seen && on != ROOT) {
                    let all = Region::rect(Rect::new(0, 0, w.w, w.h));
                    self.damaged(id, &all);
                }
            }
            2 => {
                let id = r.u32()?;
                self.damage(id)?;
                self.free(id);
            }
            3 => {
                let (id, repair, parts) = (r.u32()?, r.u32()?, r.u32()?);
                let all = self.damage(id)?.region.clone();
                let took = if repair == 0 { all.clone() } else { all.and(self.region(repair)?) };
                let left = all.sub(&took);
                if parts != 0 {
                    self.set_region(parts, took)?;
                }
                if let Some(Res::Damage(d)) = self.res.get_mut(&id) {
                    d.region = Region::new();
                }
                if !left.is_empty() {
                    self.damaged(id, &left);
                }
            }
            4 => {
                let (d, g) = (r.u32()?, r.u32()?);
                let g = self.region(g)?.clone();
                let t = self.target(d, true)?;
                for r in g.rects().iter().take(1024) {
                    self.drawn(d, &t, r.moved(t.ox, t.oy));
                }
            }
            _ => return bad(REQUEST, 0),
        }
        Ok(())
    }

    fn damage(&self, id: u32) -> R<&Damage> {
        match self.res.get(&id) {
            Some(Res::Damage(d)) => Ok(d),
            _ => bad(ERROR, id),
        }
    }
}
