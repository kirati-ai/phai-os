//! Graphics contexts, where a drawing request lands ([`Target`]), and the core drawing requests.

use crate::draw::{self, Ink, Pen, Src};
use crate::font::XFont;
use crate::region::{Rect, Region};
use crate::server::*;
use crate::wire::*;
use std::cell::RefCell;
use std::rc::Rc;

pub struct Gc {
    pub depth: u8,
    pub func: u8,
    pub planes: u32,
    pub fg: u32,
    pub bg: u32,
    pub pen: Pen,
    /// 0 solid, 1 tiled, 2 stippled, 3 opaque stippled.
    pub style: u8,
    pub winding: bool,
    pub tile: Option<Pix>,
    pub stipple: Option<Pix>,
    pub org: (i32, i32),
    pub font: Option<Rc<XFont>>,
    pub inferiors: bool,
    pub exposures: bool,
    pub clip_org: (i32, i32),
    pub clip: Option<Rc<Region>>,
    pub pie: bool,
}

impl Gc {
    fn new(depth: u8) -> Gc {
        let pen = Pen { width: 0, style: 0, cap: 1, join: 0, dashes: vec![4, 4], dash_off: 0 };
        Gc { depth, func: 3, planes: u32::MAX, fg: 0, bg: 1, pen, style: 0, winding: false, tile: None, stipple: None, org: (0, 0), font: None, inferiors: false, exposures: true, clip_org: (0, 0), clip: None, pie: true }
    }
}

/// A picture to draw on: where the drawable begins on it and what may be drawn.
pub struct Target {
    pub pic: Pix,
    pub ox: i32,
    pub oy: i32,
    pub clip: Region,
    pub depth: u8,
    /// The window drawn on, and its top window (0, 0: a pixmap).
    pub win: u32,
    pub top: u32,
    pub w: i32,
    pub h: i32,
}

/// A bitmap's set pixels.
pub fn bits(b: &draw::Buf) -> Region {
    let mut v = vec![];
    for y in 0..b.h {
        let row = b.row(y, 0, b.w);
        let mut x = 0;
        while x < row.len() {
            if row[x] & 1 == 0 {
                x += 1;
                continue;
            }
            let from = x;
            while x < row.len() && row[x] & 1 != 0 {
                x += 1;
            }
            v.push(Rect::new(from as i32, y, (x - from) as i32, 1));
        }
        if v.len() > crate::region::MOST {
            return Region::rect(b.rect());
        }
    }
    Region::from_rects(&v)
}

impl Server {
    /// A window or a pixmap to draw on; `all`: over the windows inside it too.
    pub fn target(&self, d: u32, all: bool) -> R<Target> {
        if let Some(w) = self.windows.get(&d) {
            if w.input_only {
                return bad(MATCH, d);
            }
            let top = if w.seen { self.top_of(d).unwrap_or(0) } else { 0 };
            let (pic, clip) = match self.tops.get(&top) {
                Some(t) if d != ROOT => (t.pic.clone(), if all { w.full.clone() } else { w.clip.clone() }),
                _ => (self.blank.clone(), Region::new()),
            };
            return Ok(Target { pic, ox: w.ax, oy: w.ay, clip, depth: w.depth, win: d, top, w: w.w, h: w.h });
        }
        let Some(Res::Pixmap(p)) = self.res.get(&d) else { return bad(DRAWABLE, d) };
        let (r, depth) = {
            let b = p.borrow();
            (b.rect(), b.depth)
        };
        Ok(Target { pic: p.clone(), ox: 0, oy: 0, clip: Region::rect(r), depth, win: 0, top: 0, w: r.x1, h: r.y1 })
    }

    /// The target of a drawing request, its clip the context's too.
    fn aim(&self, d: u32, gc: u32) -> R<Target> {
        let g = self.gc(gc)?;
        let mut t = self.target(d, g.inferiors)?;
        if t.depth != g.depth {
            return bad(MATCH, d);
        }
        if let Some(c) = &g.clip {
            t.clip = t.clip.and(&c.moved(t.ox + g.clip_org.0, t.oy + g.clip_org.1));
        }
        Ok(t)
    }

    /// `r` (on the picture) of what `d` names was drawn on.
    pub fn drawn(&mut self, d: u32, t: &Target, r: Rect) {
        let r = r.and(&t.clip.bounds());
        if r.empty() {
            return;
        }
        if t.win != 0 {
            self.touched_by(t.win, t.top, r);
        } else if !self.damages.is_empty() {
            self.damaged_pixmap(d, r);
        }
    }

    /// Rectangles (from the drawable's corner) filled as the context says; `flat`: with this colour
    /// instead (the other half of double dashes).
    fn paint_rects(&mut self, d: u32, gc: u32, t: &Target, v: &[Rect], flat: Option<u32>) -> R {
        if v.is_empty() || t.clip.is_empty() {
            return Ok(());
        }
        let mut all = Rect::default();
        {
            let g = self.gc(gc)?;
            let (ox, oy) = (t.ox + g.org.0, t.oy + g.org.1);
            // a tile that is the picture itself is read from a copy
            let own = |p: &Pix| Rc::ptr_eq(p, &t.pic).then(|| p.borrow().part(p.borrow().rect()));
            let (tile, stip);
            let copy;
            let src = match (g.style, &g.tile, &g.stipple) {
                (1, Some(p), _) => {
                    copy = own(p);
                    match &copy {
                        Some(c) => Src::Tile { p: c, ox, oy },
                        None => {
                            tile = p.borrow();
                            Src::Tile { p: &tile, ox, oy }
                        }
                    }
                }
                (2 | 3, _, Some(p)) => {
                    let bg = (g.style == 3).then_some(g.bg);
                    copy = own(p);
                    match &copy {
                        Some(c) => Src::Stipple { p: c, ox, oy, fg: flat.unwrap_or(g.fg), bg },
                        None => {
                            stip = p.borrow();
                            Src::Stipple { p: &stip, ox, oy, fg: flat.unwrap_or(g.fg), bg }
                        }
                    }
                }
                _ => Src::Solid(flat.unwrap_or(g.fg)),
            };
            let ink = Ink { src, func: g.func, planes: g.planes };
            let mut b = t.pic.borrow_mut();
            for r in v {
                let r = r.moved(t.ox, t.oy);
                draw::fill(&mut b, &t.clip, r, &ink);
                all = all.or(&r);
            }
        }
        self.drawn(d, t, all);
        Ok(())
    }

    /// What of the drawable can be drawn at all, from its corner.
    fn limit(t: &Target) -> Rect {
        t.clip.bounds().moved(-t.ox, -t.oy)
    }

    fn lines(&mut self, d: u32, gc: u32, t: &Target, draw: impl Fn(&Pen, Rect) -> (Vec<Rect>, Vec<Rect>)) -> R {
        let g = self.gc(gc)?;
        let (on, off) = draw(&g.pen, Self::limit(t));
        let bg = g.bg;
        self.paint_rects(d, gc, t, &off, Some(bg))?;
        self.paint_rects(d, gc, t, &on, None)
    }

    pub fn create_gc(&mut self, c: usize, mut r: Rd) -> R {
        let id = self.new_id(c, r.u32()?)?;
        let d = r.u32()?;
        let depth = match self.windows.get(&d) {
            Some(w) if w.input_only => return bad(MATCH, d),
            Some(w) => w.depth,
            None => self.target(d, false)?.depth,
        };
        let mut g = Gc::new(depth);
        self.set_gc(&mut g, r)?;
        self.add(id, Res::Gc(Box::new(g)));
        Ok(())
    }

    pub fn change_gc(&mut self, mut r: Rd) -> R {
        let id = r.u32()?;
        self.gc(id)?;
        let Some(Res::Gc(mut g)) = self.res.remove(&id) else { return bad(GCONTEXT, id) };
        let done = self.set_gc(&mut g, r);
        self.res.insert(id, Res::Gc(g));
        done
    }

    fn set_gc(&self, g: &mut Gc, mut r: Rd) -> R {
        let bits_ = r.u32()?;
        if bits_ >> 23 != 0 {
            return bad(VALUE, bits_);
        }
        if r.left() != bits_.count_ones() as usize * 4 {
            return bad(LENGTH, 0);
        }
        for i in (0..23).filter(|i| bits_ & (1 << i) != 0) {
            let v = r.u32()?;
            let most = |m: u32| if v > m { bad(VALUE, v) } else { Ok(v as u8) };
            let pic = |depth: u8| {
                let p = self.pixmap(v)?;
                let d = p.borrow().depth;
                if d == depth {
                    Ok(p)
                } else {
                    bad(MATCH, v)
                }
            };
            match i {
                0 => g.func = most(15)?,
                1 => g.planes = v,
                2 => g.fg = v,
                3 => g.bg = v,
                4 => g.pen.width = v as u16 as i32,
                5 => g.pen.style = most(2)?,
                6 => g.pen.cap = most(3)?,
                7 => g.pen.join = most(2)?,
                8 => g.style = most(3)?,
                9 => g.winding = most(1)? == 1,
                10 => g.tile = Some(pic(g.depth)?),
                11 => g.stipple = Some(pic(1)?),
                12 => g.org.0 = v as u16 as i16 as i32,
                13 => g.org.1 = v as u16 as i16 as i32,
                14 => match self.res.get(&v) {
                    Some(Res::Font(f)) => g.font = Some(f.clone()),
                    _ => return bad(FONT, v),
                },
                15 => g.inferiors = most(1)? == 1,
                16 => g.exposures = most(1)? == 1,
                17 => g.clip_org.0 = v as u16 as i16 as i32,
                18 => g.clip_org.1 = v as u16 as i16 as i32,
                19 => g.clip = if v == 0 { None } else { Some(Rc::new(bits(&pic(1)?.borrow()))) },
                20 => g.pen.dash_off = v as u16 as i32,
                21 => {
                    if v as u8 == 0 {
                        return bad(VALUE, v);
                    }
                    g.pen.dashes = vec![v as u8; 2];
                }
                _ => g.pie = most(1)? == 1,
            }
        }
        Ok(())
    }

    pub fn copy_gc(&mut self, mut r: Rd) -> R {
        let (from, to, m) = (r.u32()?, r.u32()?, r.u32()?);
        r.end()?;
        let g = self.gc(from)?;
        let has = |i: u32| m & (1 << i) != 0;
        let n = Gc { pen: g.pen.clone(), tile: g.tile.clone(), stipple: g.stipple.clone(), font: g.font.clone(), clip: g.clip.clone(), ..*g };
        let Some(Res::Gc(t)) = self.res.get_mut(&to) else { return bad(GCONTEXT, to) };
        if t.depth != n.depth {
            return bad(MATCH, to);
        }
        macro_rules! take {
            ($($i:literal $($f:ident).+;)*) => { $(if has($i) { t.$($f).+ = n.$($f).+; })* };
        }
        take! { 0 func; 1 planes; 2 fg; 3 bg; 4 pen.width; 5 pen.style; 6 pen.cap; 7 pen.join; 8 style; 9 winding; 10 tile; 11 stipple; 14 font; 15 inferiors; 16 exposures; 19 clip; 20 pen.dash_off; 21 pen.dashes; 22 pie; }
        if has(12) {
            t.org.0 = n.org.0;
        }
        if has(13) {
            t.org.1 = n.org.1;
        }
        if has(17) {
            t.clip_org.0 = n.clip_org.0;
        }
        if has(18) {
            t.clip_org.1 = n.clip_org.1;
        }
        Ok(())
    }

    pub fn set_dashes(&mut self, mut r: Rd) -> R {
        let (id, off, n) = (r.u32()?, r.u16()?, r.u16()? as usize);
        let v = r.padded(n)?;
        r.end()?;
        if n == 0 || v.contains(&0) {
            return bad(VALUE, 0);
        }
        let Some(Res::Gc(g)) = self.res.get_mut(&id) else { return bad(GCONTEXT, id) };
        (g.pen.dashes, g.pen.dash_off) = (v.to_vec(), off as i32);
        Ok(())
    }

    pub fn set_clip_rects(&mut self, order: u8, mut r: Rd) -> R {
        let (id, x, y) = (r.u32()?, r.i16()?, r.i16()?);
        let v: Vec<Rect> = r.rects()?.iter().map(|&(x, y, w, h)| Rect::new(x, y, w, h)).collect();
        if order > 3 {
            return bad(VALUE, order as u32);
        }
        let Some(Res::Gc(g)) = self.res.get_mut(&id) else { return bad(GCONTEXT, id) };
        g.clip_org = (x, y);
        g.clip = Some(Rc::new(Region::from_rects(&v)));
        Ok(())
    }

    /// The drawing requests that take shapes: PolyPoint 64 .. PolyFillArc 71.
    pub fn poly(&mut self, op: u8, data: u8, mut r: Rd) -> R {
        let (d, gc) = (r.u32()?, r.u32()?);
        let t = self.aim(d, gc)?;
        let relative = |mut v: Vec<(i32, i32)>| {
            if data == 1 {
                for i in 1..v.len() {
                    v[i] = step(v[i - 1], v[i]);
                }
            }
            v
        };
        match op {
            64 | 65 | 69 if op != 69 && data > 1 => bad(VALUE, data as u32),
            64 => {
                let v: Vec<Rect> = relative(r.points()?).iter().map(|p| Rect::new(p.0, p.1, 1, 1)).collect();
                self.paint_rects(d, gc, &t, &v, None)
            }
            65 => {
                let v = relative(r.points()?);
                self.lines(d, gc, &t, |p, lim| draw::line(&v, p, lim))
            }
            66 => {
                let v = r.points()?;
                if v.len() % 2 != 0 {
                    return bad(LENGTH, 0);
                }
                self.lines(d, gc, &t, |p, lim| {
                    let (mut on, mut off) = (vec![], vec![]);
                    for s in v.chunks_exact(2) {
                        let (a, b) = draw::line(s, p, lim);
                        on.extend(a);
                        off.extend(b);
                    }
                    (on, off)
                })
            }
            67 => {
                let v = r.rects()?;
                self.lines(d, gc, &t, |p, lim| {
                    let (mut on, mut off) = (vec![], vec![]);
                    for &(x, y, w, h) in &v {
                        let s = [(x, y), (x + w, y), (x + w, y + h), (x, y + h), (x, y)];
                        let s = if w == 0 || h == 0 { &s[1..4] } else { &s[..] };
                        let (a, b) = draw::line(s, p, lim);
                        on.extend(a);
                        off.extend(b);
                    }
                    (on, off)
                })
            }
            68 | 71 => {
                if r.left() % 12 != 0 {
                    return bad(LENGTH, 0);
                }
                let mut v = vec![];
                while r.left() > 0 {
                    v.push((r.i16()?, r.i16()?, r.u16()? as i32, r.u16()? as i32, r.i16()?, r.i16()?));
                }
                if op == 68 {
                    return self.lines(d, gc, &t, |p, lim| {
                        let (mut on, mut off) = (vec![], vec![]);
                        for a in &v {
                            let (a, b) = draw::arc(*a, p, lim);
                            on.extend(a);
                            off.extend(b);
                        }
                        (on, off)
                    });
                }
                let pie = self.gc(gc)?.pie;
                let v: Vec<Rect> = v.iter().flat_map(|a| draw::fill_arc(*a, pie, Self::limit(&t))).collect();
                self.paint_rects(d, gc, &t, &v, None)
            }
            69 => {
                let (shape, mode) = (r.u8()?, r.u8()?);
                r.skip(2)?;
                if shape > 2 || mode > 1 {
                    return bad(VALUE, shape.max(mode) as u32);
                }
                let mut v = r.points()?;
                if mode == 1 {
                    for i in 1..v.len() {
                        v[i] = step(v[i - 1], v[i]);
                    }
                }
                let v = draw::fill_poly(&v, self.gc(gc)?.winding, Self::limit(&t));
                self.paint_rects(d, gc, &t, &v, None)
            }
            _ => {
                let v: Vec<Rect> = r.rects()?.iter().map(|&(x, y, w, h)| Rect::new(x, y, w, h)).collect();
                self.paint_rects(d, gc, &t, &v, None)
            }
        }
    }

    pub fn clear_area(&mut self, exposures: u8, mut r: Rd) -> R {
        let id = r.u32()?;
        let (x, y, w, h) = (r.i16()?, r.i16()?, r.u16()? as i32, r.u16()? as i32);
        r.end()?;
        let v = self.win(id)?;
        if v.input_only {
            return bad(MATCH, id);
        }
        let (w, h) = (if w == 0 { v.w - x } else { w }, if h == 0 { v.h - y } else { h });
        let reg = v.clip.and(&Region::rect(Rect::new(x, y, w, h).moved(v.ax, v.ay)));
        self.paint_ground(id, &reg);
        if exposures != 0 {
            self.expose(id, &reg);
        }
        Ok(())
    }

    /// CopyArea, or CopyPlane of `plane`.
    pub fn copy_area(&mut self, c: usize, op: u8, mut r: Rd) -> R {
        let (s, d, gc) = (r.u32()?, r.u32()?, r.u32()?);
        let (sx, sy, dx, dy, w, h) = (r.i16()?, r.i16()?, r.i16()?, r.i16()?, r.u16()? as i32, r.u16()? as i32);
        let plane = if op == 63 { Some(r.u32()?) } else { None };
        r.end()?;
        let t = self.aim(d, gc)?;
        let g = self.gc(gc)?;
        let (func, planes, fg, bg, exposures) = (g.func, g.planes, g.fg, g.bg, g.exposures);
        let f = self.target(s, g.inferiors)?;
        match plane {
            None if f.depth != t.depth => return bad(MATCH, s),
            Some(p) if p.count_ones() != 1 || p > draw::depth_mask(f.depth) => return bad(VALUE, p),
            _ => {}
        }
        let to = Rect::new(t.ox + dx, t.oy + dy, w, h);
        let shift = (to.x0 - f.ox - sx, to.y0 - f.oy - sy);
        // what the source has: a window's hidden parts are not there
        let have = f.clip.moved(shift.0, shift.1);
        let clip = t.clip.and(&have);
        let same = Rc::ptr_eq(&f.pic, &t.pic);
        match plane {
            None if same => draw::copy_within(&mut t.pic.borrow_mut(), f.ox + sx, f.oy + sy, to, &clip, func, planes),
            None => draw::copy(&f.pic.borrow(), f.ox + sx, f.oy + sy, &mut t.pic.borrow_mut(), to, &clip, func, planes),
            Some(p) => {
                let mut b = f.pic.borrow().part(Rect::new(f.ox + sx, f.oy + sy, w, h).and(&Rect::new(f.ox + sx, f.oy + sy, t.pic.borrow().w + 32768, t.pic.borrow().h + 32768)));
                b.px.iter_mut().for_each(|q| *q = if *q & p != 0 { fg } else { bg });
                b.depth = t.depth;
                draw::copy(&b, 0, 0, &mut t.pic.borrow_mut(), to, &clip, func, planes);
            }
        }
        self.drawn(d, &t, to);
        if exposures {
            // what was asked and could not be read
            let want = t.clip.and(&Region::rect(to));
            let lost = want.sub(&have);
            if lost.is_empty() || f.win == 0 && Region::rect(to).sub(&have).is_empty() {
                self.send(c, ev(14, 0).u32(d).u16(0).u8(op));
            } else {
                if t.win != 0 {
                    self.paint_ground(d, &lost);
                }
                let v = lost.rects();
                for (i, q) in v.iter().enumerate().take(1024) {
                    let e = ev(13, 0).u32(d).u16((q.x0 - t.ox) as u16).u16((q.y0 - t.oy) as u16).u16(q.w() as u16).u16(q.h() as u16).u16(0).u16((v.len().min(1024) - 1 - i) as u16).u8(op);
                    self.send(c, e);
                }
            }
        }
        Ok(())
    }

    /// An image as the wire carries it read into a picture: `format` 0 bitmap, 1 planes, 2 whole pixels.
    pub fn unpack(b: &[u8], w: i32, h: i32, depth: u8, format: u8, pad: usize) -> R<draw::Buf> {
        if w as u64 * h as u64 * 4 > MOST_PICTURE {
            return bad(ALLOC, 0);
        }
        let mut p = draw::Buf::new(w, h, depth);
        let (w, h) = (w as usize, h as usize);
        if w == 0 || h == 0 {
            return Ok(p);
        }
        let mask = draw::depth_mask(depth);
        if format < 2 || depth == 1 {
            let planes = if format == 1 { depth as usize } else { 1 };
            let line = (pad + w).div_ceil(32) * 4;
            if b.len() < line * h * planes {
                return bad(LENGTH, 0);
            }
            for k in 0..planes {
                let bit = 1 << (planes - 1 - k);
                for y in 0..h {
                    let s = &b[(k * h + y) * line..];
                    let d = &mut p.px[y * w..(y + 1) * w];
                    for (x, q) in d.iter_mut().enumerate() {
                        let x = x + pad;
                        if s[x / 8] >> (x % 8) & 1 != 0 {
                            *q |= bit;
                        }
                    }
                }
            }
            return Ok(p);
        }
        let bytes = bytes_of(depth);
        let line = pad4(w * bytes);
        if b.len() < line * h {
            return bad(LENGTH, 0);
        }
        for (s, d) in b.chunks_exact(line).zip(p.px.chunks_exact_mut(w)) {
            match bytes {
                4 => d.iter_mut().zip(s.chunks_exact(4)).for_each(|(q, s)| *q = u32::from_le_bytes([s[0], s[1], s[2], s[3]]) & mask),
                2 => d.iter_mut().zip(s.chunks_exact(2)).for_each(|(q, s)| *q = u16::from_le_bytes([s[0], s[1]]) as u32),
                _ => d.iter_mut().zip(s).for_each(|(q, s)| *q = *s as u32 & mask),
            }
        }
        Ok(p)
    }

    /// Bytes in a row of whole pixels.
    pub fn line(w: i32, depth: u8) -> usize {
        pad4(w as usize * bytes_of(depth))
    }

    pub fn put_image(&mut self, format: u8, mut r: Rd) -> R {
        let (d, gc, w, h, x, y, pad, depth) = (r.u32()?, r.u32()?, r.u16()? as i32, r.u16()? as i32, r.i16()?, r.i16()?, r.u8()?, r.u8()?);
        r.skip(2)?;
        let t = self.aim(d, gc)?;
        if format > 2 {
            return bad(VALUE, format as u32);
        }
        if format == 0 && depth != 1 || format != 0 && depth != t.depth || format == 2 && pad != 0 || pad >= 32 {
            return bad(MATCH, d);
        }
        let mut p = Self::unpack(r.rest(), w, h, if format == 0 { 1 } else { depth }, format, pad as usize)?;
        if format == 0 {
            let g = self.gc(gc)?;
            let (fg, bg) = (g.fg, g.bg);
            p.px.iter_mut().for_each(|q| *q = if *q != 0 { fg } else { bg });
            p.depth = t.depth;
        }
        self.put_picture(d, gc, &t, &p, 0, 0, x, y, w, h)
    }

    /// A part of `p` put on the target by the context's function and planes.
    #[allow(clippy::too_many_arguments)]
    pub fn put_picture(&mut self, d: u32, gc: u32, t: &Target, p: &draw::Buf, sx: i32, sy: i32, x: i32, y: i32, w: i32, h: i32) -> R {
        let g = self.gc(gc)?;
        let to = Rect::new(t.ox + x, t.oy + y, w, h);
        draw::copy(p, sx, sy, &mut t.pic.borrow_mut(), to, &t.clip, g.func, g.planes);
        self.drawn(d, t, to);
        Ok(())
    }

    pub fn aim_at(&self, d: u32, gc: u32) -> R<Target> {
        self.aim(d, gc)
    }

    /// A part of a drawable as an image's bytes, and the drawable's depth and visual.
    pub fn read_image(&self, d: u32, format: u8, at: (i32, i32, i32, i32), planes: u32) -> R<(Vec<u8>, u8, u32)> {
        let (x, y, w, h) = at;
        let t = self.target(d, true)?;
        let visual = self.windows.get(&d).map_or(0, |w| w.visual);
        if d != ROOT {
            let bw = self.windows.get(&d).map_or(0, |w| w.bw);
            if t.win != 0 && t.top == 0 || !Rect::new(x, y, w, h).and(&Rect::new(-bw, -bw, t.w + 2 * bw, t.h + 2 * bw)).eq(&Rect::new(x, y, w, h)) {
                return bad(MATCH, d);
            }
        }
        let b = t.pic.borrow();
        let (ox, oy) = (t.ox + x, t.oy + y);
        let (wu, hu) = (w as usize, h as usize);
        let planes = planes & draw::depth_mask(t.depth);
        if format == 2 {
            let bytes = bytes_of(t.depth);
            let line = if t.depth == 1 { wu.div_ceil(32) * 4 } else { pad4(wu * bytes) };
            if line as u64 * hu as u64 > MOST_PICTURE {
                return bad(ALLOC, 0);
            }
            let mut out = vec![0u8; line * hu];
            for (j, o) in out.chunks_exact_mut(line.max(1)).enumerate() {
                for i in 0..wu {
                    let v = b.get(ox + i as i32, oy + j as i32) & planes;
                    match (t.depth, bytes) {
                        (1, _) => o[i / 8] |= ((v & 1) as u8) << (i % 8),
                        (_, 4) => o[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes()),
                        (_, 2) => o[i * 2..i * 2 + 2].copy_from_slice(&(v as u16).to_le_bytes()),
                        _ => o[i] = v as u8,
                    }
                }
            }
            return Ok((out, t.depth, visual));
        }
        let line = wu.div_ceil(32) * 4;
        let mut out = vec![];
        for k in (0..t.depth).rev().filter(|k| planes & (1 << k) != 0) {
            for j in 0..h {
                let from = out.len();
                out.resize(from + line, 0u8);
                for i in 0..wu {
                    out[from + i / 8] |= ((b.get(ox + i as i32, oy + j) >> k & 1) as u8) << (i % 8);
                }
            }
        }
        Ok((out, t.depth, visual))
    }

    // ------------------------------------------------------------------ text

    /// PolyText8/16 (74, 75) and ImageText8/16 (76, 77).
    pub fn text(&mut self, op: u8, n: u8, mut r: Rd) -> R {
        let (d, gc, mut x, y) = (r.u32()?, r.u32()?, r.i16()?, r.i16()?);
        let t = self.aim(d, gc)?;
        let wide = op == 75 || op == 77;
        let mut font = self.gc(gc)?.font.clone();
        if font.is_none() {
            font = self.fonts.open("fixed");
        }
        let Some(mut font) = font else { return bad(FONT, 0) };
        let codes = |b: &[u8]| -> Vec<u16> {
            if wide {
                b.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect()
            } else {
                b.iter().map(|c| *c as u16).collect()
            }
        };
        if op >= 76 {
            let v = codes(r.take(n as usize * (1 + wide as usize))?);
            let w = font.width(&v);
            let g = self.gc(gc)?;
            let (fg, bg) = (g.fg, g.bg);
            let back = Rect::new(t.ox + x, t.oy + y - font.ascent, w, font.ascent + font.descent);
            draw::fill(&mut t.pic.borrow_mut(), &t.clip, back, &Ink::solid(bg));
            let inked = font.draw(d, &mut t.pic.borrow_mut(), &t.clip, &v, t.ox + x, t.oy + y, fg, 3, u32::MAX);
            self.drawn(d, &t, back.or(&inked));
            return Ok(());
        }
        while r.left() >= 2 {
            let n = r.u8()?;
            if n == 255 {
                let b = r.take(4)?;
                let id = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
                let Some(Res::Font(f)) = self.res.get(&id) else { return bad(FONT, id) };
                font = f.clone();
                if let Some(Res::Gc(g)) = self.res.get_mut(&gc) {
                    g.font = Some(font.clone());
                }
                continue;
            }
            x += r.i8()? as i32;
            let v = codes(r.take(n as usize * (1 + wide as usize))?);
            let g = self.gc(gc)?;
            let (fg, func, planes, style) = (g.fg, g.func, g.planes, g.style);
            if style == 0 {
                let inked = font.draw(d, &mut t.pic.borrow_mut(), &t.clip, &v, t.ox + x, t.oy + y, fg, func, planes);
                self.drawn(d, &t, inked);
            } else {
                let rects = font.rects(d, &v, x, y);
                self.paint_rects(d, gc, &t, &rects, None)?;
            }
            x += font.width(&v);
        }
        Ok(())
    }

    pub fn create_pixmap(&mut self, c: usize, depth: u8, mut r: Rd) -> R {
        let id = self.new_id(c, r.u32()?)?;
        let (d, w, h) = (r.u32()?, r.u16()? as i32, r.u16()? as i32);
        r.end()?;
        if !self.windows.contains_key(&d) {
            self.target(d, false)?;
        }
        if w == 0 || h == 0 || !matches!(depth, 1 | 4 | 8 | 15 | 16 | 24 | 32) {
            return bad(VALUE, depth as u32);
        }
        let b = self.new_picture(c, w, h, depth)?;
        self.add(id, Res::Pixmap(Rc::new(RefCell::new(b))));
        Ok(())
    }
}

/// A point said from the one before it, held to what the protocol's numbers can say (a line is walked pixel by pixel).
fn step(a: (i32, i32), b: (i32, i32)) -> (i32, i32) {
    ((a.0 + b.0).clamp(-32768, 32767), (a.1 + b.1).clamp(-32768, 32767))
}

fn bytes_of(depth: u8) -> usize {
    match depth {
        24 | 32 => 4,
        15 | 16 => 2,
        _ => 1,
    }
}
