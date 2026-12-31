//! The core protocol's requests, by number. What draws is in `gc.rs`, the tree in `window.rs`, the
//! pointer and the keyboard in `input.rs`, fonts in `font.rs`.

use crate::colors;
use crate::region::Rect;
use crate::server::*;
use crate::window::{mask, Ground, Prop};
use crate::wire::*;

/// The atoms every server has, 1 to 68.
pub const PREDEFINED: [&str; 68] = [
    "PRIMARY", "SECONDARY", "ARC", "ATOM", "BITMAP", "CARDINAL", "COLORMAP", "CURSOR", "CUT_BUFFER0", "CUT_BUFFER1", "CUT_BUFFER2", "CUT_BUFFER3", "CUT_BUFFER4", "CUT_BUFFER5", "CUT_BUFFER6", "CUT_BUFFER7",
    "DRAWABLE", "FONT", "INTEGER", "PIXMAP", "POINT", "RECTANGLE", "RESOURCE_MANAGER", "RGB_COLOR_MAP", "RGB_BEST_MAP", "RGB_BLUE_MAP", "RGB_DEFAULT_MAP", "RGB_GRAY_MAP", "RGB_GREEN_MAP", "RGB_RED_MAP", "STRING", "VISUALID", "WINDOW",
    "WM_COMMAND", "WM_HINTS", "WM_CLIENT_MACHINE", "WM_ICON_NAME", "WM_ICON_SIZE", "WM_NAME", "WM_NORMAL_HINTS", "WM_SIZE_HINTS", "WM_ZOOM_HINTS", "MIN_SPACE", "NORM_SPACE", "MAX_SPACE", "END_SPACE", "SUPERSCRIPT_X", "SUPERSCRIPT_Y",
    "SUBSCRIPT_X", "SUBSCRIPT_Y", "UNDERLINE_POSITION", "UNDERLINE_THICKNESS", "STRIKEOUT_ASCENT", "STRIKEOUT_DESCENT", "ITALIC_ANGLE", "X_HEIGHT", "QUAD_WIDTH", "WEIGHT", "POINT_SIZE", "RESOLUTION", "COPYRIGHT", "NOTICE", "FONT_NAME", "FAMILY_NAME",
    "FULL_NAME", "CAP_HEIGHT", "WM_CLASS", "WM_TRANSIENT_FOR",
];

impl Server {
    fn colormap(&self, id: u32) -> R<u32> {
        match self.res.get(&id) {
            Some(Res::Colormap) => Ok(id),
            _ => bad(COLORMAP, id),
        }
    }

    pub fn core(&mut self, c: usize, op: u8, data: u8, mut r: Rd) -> R {
        match op {
            1 => {
                let (id, parent) = (r.u32()?, r.u32()?);
                let at = (r.i16()?, r.i16()?, r.u16()? as i32, r.u16()? as i32, r.u16()? as i32);
                let (class, visual) = (r.u16()?, r.u32()?);
                self.create_window(c, id, parent, data, at, class, visual)?;
                if let Err(e) = self.attributes(c, id, r) {
                    self.windows.remove(&id);
                    if let Some(p) = self.windows.get_mut(&parent) {
                        p.children.retain(|k| *k != id);
                    }
                    if let Some(c) = self.client(c) {
                        c.count -= 1;
                    }
                    return Err(e);
                }
                let w = self.win(id)?;
                let e = ev(16, 0).u32(parent).u32(id).i16(w.x).i16(w.y).u16(w.w as u16).u16(w.h as u16).u16(w.bw as u16).u8(w.override_redirect as u8);
                self.deliver(parent, mask::SUBSTRUCTURE_NOTIFY, &e);
            }
            2 => {
                let id = r.u32()?;
                self.win(id)?;
                self.attributes(c, id, r)?;
            }
            3 => {
                let id = r.u32()?;
                r.end()?;
                let w = self.win(id)?;
                let state = if !w.mapped { 0 } else { 1 + w.seen as u8 };
                let b = Wr::default().u32(w.visual).u16(if w.input_only { 2 } else { 1 }).u8(w.bit_gravity).u8(w.win_gravity).u32(w.planes).u32(w.pixel);
                let b = b.u8(w.save_under as u8).u8((w.cmap != 0) as u8).u8(state).u8(w.override_redirect as u8).u32(w.cmap).u32(w.all_masks()).u32(w.mask_of(c)).u16(w.dont as u16).u16(0);
                let backing = w.backing;
                self.reply(c, backing, b);
            }
            4 => {
                let id = r.u32()?;
                r.end()?;
                self.win(id)?;
                self.destroy_window(id);
            }
            5 | 9 | 11 => {
                let id = r.u32()?;
                r.end()?;
                let mut kids = self.win(id)?.children.clone();
                if op != 5 {
                    kids.reverse();
                }
                for k in kids {
                    match op {
                        5 => self.destroy_window(k),
                        9 => self.map_window(c, k)?,
                        _ => self.unmap_window(k, false),
                    }
                }
            }
            6 => {
                let id = r.u32()?;
                r.end()?;
                self.win(id)?;
                if Self::owner(id) == c {
                    return bad(MATCH, id);
                }
                let Some(cl) = self.client(c) else { return Ok(()) };
                match data {
                    0 if !cl.save.contains(&id) => cl.save.push(id),
                    0 => {}
                    1 => cl.save.retain(|w| *w != id),
                    _ => return bad(VALUE, data as u32),
                }
            }
            7 => {
                let (id, to, x, y) = (r.u32()?, r.u32()?, r.i16()?, r.i16()?);
                r.end()?;
                self.reparent(c, id, to, x, y)?;
            }
            8 | 10 => {
                let id = r.u32()?;
                r.end()?;
                self.win(id)?;
                if op == 8 {
                    self.map_window(c, id)?;
                } else {
                    self.unmap_window(id, false);
                }
            }
            12 => {
                let (id, bits) = (r.u32()?, r.u16()?);
                r.skip(2)?;
                let v = r.u32s()?;
                if v.len() != bits.count_ones() as usize {
                    return bad(LENGTH, 0);
                }
                if bits >> 7 != 0 {
                    return bad(VALUE, bits as u32);
                }
                self.configure(c, id, bits, &v)?;
            }
            13 => {
                let id = r.u32()?;
                r.end()?;
                if data > 1 {
                    return bad(VALUE, data as u32);
                }
                self.circulate(c, id, data == 1)?;
            }
            14 => {
                let d = r.u32()?;
                r.end()?;
                let (depth, at) = match self.windows.get(&d) {
                    Some(w) => (w.depth, (w.x, w.y, w.w, w.h, w.bw)),
                    None => {
                        let t = self.target(d, false)?;
                        (t.depth, (0, 0, t.w, t.h, 0))
                    }
                };
                self.reply(c, depth, Wr::default().u32(ROOT).i16(at.0).i16(at.1).u16(at.2 as u16).u16(at.3 as u16).u16(at.4 as u16));
            }
            15 => {
                let id = r.u32()?;
                r.end()?;
                let w = self.win(id)?;
                let b = Wr::default().u32(ROOT).u32(w.parent).u16(w.children.len() as u16).zeros(14);
                let b = w.children.iter().fold(b, |b, k| b.u32(*k));
                self.reply(c, 0, b);
            }
            16 => {
                let n = r.u16()? as usize;
                r.skip(2)?;
                let name = r.padded(n)?;
                r.end()?;
                let a = if data != 0 { self.atoms.get(name).copied().unwrap_or(0) } else { self.atom(name) };
                if a == 0 && data == 0 {
                    return bad(ALLOC, 0);
                }
                self.reply(c, 0, Wr::default().u32(a));
            }
            17 => {
                let a = self.need_atom(r.u32()?)?;
                r.end()?;
                let n = self.atom_names[a as usize].clone();
                self.reply(c, 0, Wr::default().u16(n.len() as u16).zeros(22).bytes(&n));
            }
            18 => {
                let (id, name, kind, format) = (r.u32()?, r.u32()?, r.u32()?, r.u8()?);
                r.skip(3)?;
                let n = r.u32()? as usize;
                self.win(id)?;
                if !matches!(format, 8 | 16 | 32) {
                    return bad(VALUE, format as u32);
                }
                let v = r.take(n.checked_mul(format as usize / 8).ok_or(XErr(LENGTH, 0))?)?;
                self.change_property(c, id, data, name, kind, format, v)?;
            }
            19 => {
                let (id, name) = (r.u32()?, r.u32()?);
                r.end()?;
                self.need_atom(name)?;
                if self.win_mut(id)?.props.remove(&name).is_some() {
                    self.property_told(id, name, true);
                }
            }
            20 => {
                let (id, name, kind, off, len) = (r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.u32()?);
                r.end()?;
                self.need_atom(name)?;
                if kind != 0 {
                    self.need_atom(kind)?;
                }
                let w = self.win(id)?;
                let Some(p) = w.props.get(&name) else {
                    self.reply(c, 0, Wr::default());
                    return Ok(());
                };
                if kind != 0 && p.kind != kind {
                    let b = Wr::default().u32(p.kind).u32(p.data.len() as u32).u32(0);
                    let f = p.format;
                    self.reply(c, f, b);
                    return Ok(());
                }
                let at = off as usize * 4;
                if at > p.data.len() {
                    return bad(VALUE, off);
                }
                let end = at.saturating_add(len as usize * 4).min(p.data.len());
                let left = p.data.len() - end;
                let (f, v) = (p.format, &p.data[at..end]);
                let b = Wr::default().u32(p.kind).u32(left as u32).u32((v.len() / (f as usize / 8)) as u32).zeros(12).bytes(v);
                self.reply(c, f, b);
                if data != 0 && left == 0 {
                    self.win_mut(id)?.props.remove(&name);
                    self.property_told(id, name, true);
                }
            }
            21 => {
                let id = r.u32()?;
                r.end()?;
                let v: Vec<u32> = self.win(id)?.props.keys().copied().collect();
                let b = v.iter().fold(Wr::default().u16(v.len() as u16).zeros(22), |b, a| b.u32(*a));
                self.reply(c, 0, b);
            }
            22..=25 => self.selection(c, op, data, r)?,
            26..=44 | 100..=107 | 113 | 116..=119 => self.input_core(c, op, data, r)?,
            45..=52 => self.fonts_core(c, op, data, r)?,
            53 => self.create_pixmap(c, data, r)?,
            54 => {
                let id = r.u32()?;
                self.pixmap(id)?;
                self.free(id);
            }
            55 => self.create_gc(c, r)?,
            56 => self.change_gc(r)?,
            57 => self.copy_gc(r)?,
            58 => self.set_dashes(r)?,
            59 => self.set_clip_rects(data, r)?,
            60 => {
                let id = r.u32()?;
                self.gc(id)?;
                self.free(id);
            }
            61 => self.clear_area(data, r)?,
            62 | 63 => self.copy_area(c, op, r)?,
            64..=71 => self.poly(op, data, r)?,
            72 => self.put_image(data, r)?,
            73 => {
                let (d, x, y, w, h, planes) = (r.u32()?, r.i16()?, r.i16()?, r.u16()? as i32, r.u16()? as i32, r.u32()?);
                r.end()?;
                if !(1..=2).contains(&data) {
                    return bad(VALUE, data as u32);
                }
                let (v, depth, visual) = self.read_image(d, data, (x, y, w, h), planes)?;
                self.reply(c, depth, Wr::default().u32(visual).zeros(20).bytes(&v));
            }
            74..=77 => self.text(op, data, r)?,
            78 => {
                let (id, w, visual) = (r.u32()?, r.u32()?, r.u32()?);
                self.new_id(c, id)?;
                self.win(w)?;
                if visual != VIS24 && visual != VIS32 {
                    return bad(VALUE, visual);
                }
                self.add(id, Res::Colormap);
            }
            79 => {
                let id = self.colormap(r.u32()?)?;
                if id != DEFAULT_CMAP {
                    self.free(id);
                }
            }
            80 => {
                let (id, from) = (r.u32()?, r.u32()?);
                self.new_id(c, id)?;
                self.colormap(from)?;
                self.add(id, Res::Colormap);
            }
            81 | 82 => {
                self.colormap(r.u32()?)?;
            }
            83 => {
                self.win(r.u32()?)?;
                self.reply(c, 0, Wr::default().u16(1).zeros(22).u32(DEFAULT_CMAP));
            }
            84 => {
                self.colormap(r.u32()?)?;
                let p = colors::pixel(r.u16()?, r.u16()?, r.u16()?);
                let [a, b, d] = colors::wide(p);
                self.reply(c, 0, Wr::default().u16(a).u16(b).u16(d).u16(0).u32(0xff00_0000 | p));
            }
            85 | 92 => {
                self.colormap(r.u32()?)?;
                let n = r.u16()? as usize;
                r.skip(2)?;
                let Some(p) = colors::named(r.padded(n)?) else { return bad(NAME, 0) };
                let [a, b, d] = colors::wide(p);
                let w = if op == 85 { Wr::default().u32(0xff00_0000 | p) } else { Wr::default() };
                self.reply(c, 0, w.u16(a).u16(b).u16(d).u16(a).u16(b).u16(d));
            }
            // cells to write: a true colour map has none
            86 | 87 => {
                self.colormap(r.u32()?)?;
                return bad(ALLOC, 0);
            }
            88 => {
                self.colormap(r.u32()?)?;
            }
            89 | 90 => {
                self.colormap(r.u32()?)?;
                return bad(ACCESS, 0);
            }
            91 => {
                self.colormap(r.u32()?)?;
                let v = r.u32s()?;
                let b = v.iter().fold(Wr::default().u16(v.len() as u16).zeros(22), |b, p| {
                    let [x, y, z] = colors::wide(*p);
                    b.u16(x).u16(y).u16(z).u16(0)
                });
                self.reply(c, 0, b);
            }
            93 | 94 => self.create_cursor(c, op, r)?,
            95 => {
                let id = r.u32()?;
                self.cursor_of(id)?;
                self.free(id);
            }
            96 => self.recolor(r)?,
            97 => {
                let (d, w, h) = (r.u32()?, r.u16()?, r.u16()?);
                if !self.windows.contains_key(&d) {
                    self.target(d, false)?;
                }
                if data > 2 {
                    return bad(VALUE, data as u32);
                }
                let (w, h) = if data == 0 { (w.clamp(1, 256), h.clamp(1, 256)) } else { (w.clamp(1, 1024), h.clamp(1, 1024)) };
                self.reply(c, 0, Wr::default().u16(w).u16(h));
            }
            98 => {
                let n = r.u16()? as usize;
                r.skip(2)?;
                let (there, major, event, error) = self.extension_named(r.padded(n)?);
                self.reply(c, 0, Wr::default().u8(there as u8).u8(major).u8(event).u8(error));
            }
            99 => {
                let v = self.extension_names();
                let b = v.iter().fold(Wr::default().zeros(24), |b, n| b.u8(n.len() as u8).bytes(n.as_bytes()));
                self.reply(c, v.len() as u8, b);
            }
            // the bell, and what a screen saver or a list of hosts would do: the desktop's own work
            108 => self.reply(c, 0, Wr::default().u16(0).u16(0).u8(1).u8(1)),
            110 => self.reply(c, 1, Wr::default().u16(0)),
            109 | 111 => return bad(ACCESS, 0),
            112 | 115 => {}
            114 => {
                let id = r.u32()?;
                let v: Vec<u32> = {
                    let (n, delta) = (r.u16()? as usize, r.i16()?);
                    let v = r.u32s()?;
                    let props = &self.win(id)?.props;
                    if v.len() != n || v.iter().any(|a| !props.contains_key(a)) {
                        return bad(MATCH, id);
                    }
                    let n = n.max(1) as i32;
                    let to: Vec<u32> = (0..v.len()).map(|i| v[(i as i32 + delta).rem_euclid(n) as usize]).collect();
                    let w = self.win_mut(id)?;
                    let taken: Vec<Option<Prop>> = v.iter().map(|a| w.props.remove(a)).collect();
                    if taken.iter().any(|p| p.is_none()) {
                        return bad(MATCH, id);
                    }
                    for (a, p) in to.iter().zip(taken) {
                        w.props.extend(p.map(|p| (*a, p)));
                    }
                    v
                };
                for a in v {
                    self.property_told(id, a, false);
                }
            }
            127 => {}
            _ => return bad(REQUEST, 0),
        }
        Ok(())
    }

    /// CreateWindow's and ChangeWindowAttributes' list.
    fn attributes(&mut self, c: usize, id: u32, mut r: Rd) -> R {
        let bits = r.u32()?;
        if bits >> 15 != 0 {
            return bad(VALUE, bits);
        }
        let v = r.u32s()?;
        if v.len() != bits.count_ones() as usize {
            return bad(LENGTH, 0);
        }
        let mut v = v.into_iter();
        for i in (0..15).filter(|i| bits & (1 << i) != 0) {
            let v = v.next().unwrap_or(0);
            let w = self.win(id)?;
            // only what an input-only window has
            if w.input_only && !matches!(i, 5 | 9 | 11 | 12 | 14) {
                return bad(MATCH, id);
            }
            let (depth, parent) = (w.depth, w.parent);
            let same = self.windows.get(&parent).is_none_or(|p| p.depth == depth);
            match i {
                0 => {
                    let g = match v {
                        0 => Ground::None,
                        1 if same => Ground::Parent,
                        1 => return bad(MATCH, id),
                        _ => {
                            let p = self.pixmap(v)?;
                            if p.borrow().depth != depth {
                                return bad(MATCH, v);
                            }
                            Ground::Pixmap(p)
                        }
                    };
                    self.win_mut(id)?.bg = g;
                }
                1 => self.win_mut(id)?.bg = Ground::Pixel(v),
                2 => {
                    let g = if v == 0 {
                        if !same {
                            return bad(MATCH, id);
                        }
                        self.windows.get(&parent).map_or(Ground::Pixel(0), |p| p.border.clone())
                    } else {
                        let p = self.pixmap(v)?;
                        if p.borrow().depth != depth {
                            return bad(MATCH, v);
                        }
                        Ground::Pixmap(p)
                    };
                    self.win_mut(id)?.border = g;
                    self.border_again(id);
                }
                3 => {
                    self.win_mut(id)?.border = Ground::Pixel(v);
                    self.border_again(id);
                }
                4 | 5 if v > 10 => return bad(VALUE, v),
                4 => self.win_mut(id)?.bit_gravity = v as u8,
                5 => self.win_mut(id)?.win_gravity = v as u8,
                6 if v > 2 => return bad(VALUE, v),
                6 => self.win_mut(id)?.backing = v as u8,
                7 => self.win_mut(id)?.planes = v,
                8 => self.win_mut(id)?.pixel = v,
                9 | 10 if v > 1 => return bad(VALUE, v),
                9 => self.win_mut(id)?.override_redirect = v == 1,
                10 => self.win_mut(id)?.save_under = v == 1,
                11 => {
                    if v & !mask::ALL != 0 {
                        return bad(VALUE, v);
                    }
                    let one = mask::SUBSTRUCTURE_REDIRECT | mask::RESIZE_REDIRECT | mask::BUTTON_PRESS;
                    let w = self.win_mut(id)?;
                    if w.masks.iter().any(|m| m.0 != c && m.1 & v & one != 0) {
                        return bad(ACCESS, id);
                    }
                    w.masks.retain(|m| m.0 != c);
                    if v != 0 {
                        w.masks.push((c, v));
                    }
                }
                12 => self.win_mut(id)?.dont = v & 0x204f,
                13 => {
                    let m = if v == 0 { self.windows.get(&parent).map_or(0, |p| p.cmap) } else { self.colormap(v)? };
                    self.win_mut(id)?.cmap = m;
                    self.deliver(id, mask::COLORMAP_CHANGE, &ev(32, 0).u32(id).u32(m).u8(1).u8(1));
                }
                _ => {
                    let k = if v == 0 { None } else { Some(self.cursor_of(v)?) };
                    self.win_mut(id)?.cursor = k;
                }
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------------ selections and events sent

    fn selection(&mut self, c: usize, op: u8, data: u8, mut r: Rd) -> R {
        match op {
            22 => {
                let (w, a, t) = (r.u32()?, r.u32()?, r.u32()?);
                r.end()?;
                self.need_atom(a)?;
                if w != 0 {
                    self.win(w)?;
                }
                let time = if t == 0 { self.now } else { t };
                let later = |a: u32, b: u32| (a.wrapping_sub(b) as i32) > 0;
                if later(time, self.now) {
                    return Ok(());
                }
                if let Some(s) = self.selections.get(&a) {
                    if later(s.time, time) {
                        return Ok(());
                    }
                    if s.window != 0 && (w == 0 || s.client != c) {
                        let (to, e) = (s.client, ev(29, 0).u32(time).u32(s.window).u32(a));
                        self.send(to, e);
                    }
                }
                self.selections.insert(a, Selection { window: w, client: if w == 0 { 0 } else { c }, time });
                self.selection_told(a, 0);
            }
            23 => {
                let a = self.need_atom(r.u32()?)?;
                r.end()?;
                let w = self.selections.get(&a).map_or(0, |s| s.window);
                self.reply(c, 0, Wr::default().u32(w));
            }
            24 => {
                let (w, a, target, prop, t) = (r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.u32()?);
                r.end()?;
                self.win(w)?;
                self.need_atom(a)?;
                self.need_atom(target)?;
                if prop != 0 {
                    self.need_atom(prop)?;
                }
                match self.selections.get(&a).filter(|s| s.window != 0) {
                    Some(s) => {
                        let (to, e) = (s.client, ev(30, 0).u32(t).u32(s.window).u32(w).u32(a).u32(target).u32(prop));
                        self.send(to, e);
                    }
                    None => self.send(c, ev(31, 0).u32(t).u32(w).u32(a).u32(target).u32(0)),
                }
            }
            _ => {
                let (to, m) = (r.u32()?, r.u32()?);
                let e = r.take(32)?;
                r.end()?;
                let mut e = Wr(e.to_vec());
                let k = e.0[0] & 0x7f;
                if k < 2 || k > 127 || k == 35 {
                    return bad(VALUE, e.0[0] as u32);
                }
                e.0[0] = k | 0x80;
                let mut w = match to {
                    0 => self.input.over,
                    1 => {
                        let f = self.input.focus;
                        if f > 1 && self.inside(self.input.over, f) {
                            self.input.over
                        } else {
                            f
                        }
                    }
                    w => {
                        self.win(w)?;
                        w
                    }
                };
                if w <= 1 {
                    return Ok(());
                }
                if m == 0 {
                    let o = Self::owner(w);
                    self.send(o, e);
                    return Ok(());
                }
                let stop = if to == 1 { self.input.focus } else { 0 };
                let mut m = m;
                loop {
                    if self.deliver(w, m, &e) > 0 || data == 0 || w == stop {
                        break;
                    }
                    let Some(v) = self.windows.get(&w) else { break };
                    m &= !v.dont;
                    w = v.parent;
                    if w == 0 || m == 0 {
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    /// Whoever asked XFIXES of a selection told: 0 a new owner, 1 its window gone, 2 its client gone.
    pub fn selection_told(&mut self, a: u32, what: u8) {
        let (owner, at) = self.selections.get(&a).map_or((0, 0), |s| (s.window, s.time));
        let now = self.now;
        let to: Vec<(usize, u32)> = self.sel_watch.iter().filter(|w| w.selection == a && w.mask & (1 << what) != 0).map(|w| (w.client, w.window)).collect();
        for (c, w) in to {
            self.send(c, ev(crate::ext::XFIXES_EVENT, what).u32(w).u32(owner).u32(a).u32(now).u32(at));
        }
    }

    /// Where a point of one window is in another, and the child it is in.
    pub fn translate(&mut self, c: usize, mut r: Rd) -> R {
        let (a, b, x, y) = (r.u32()?, r.u32()?, r.i16()?, r.i16()?);
        r.end()?;
        self.win(a)?;
        self.win(b)?;
        let ((ax, ay), (bx, by)) = (self.at(a), self.at(b));
        let (x, y) = (ax + x - bx, ay + y - by);
        let child = self.child_at(b, x, y).unwrap_or(0);
        self.reply(c, 1, Wr::default().u32(child).i16(x).i16(y));
        Ok(())
    }

    /// The uppermost mapped child of `w` that has the point (from `w`'s inside).
    pub fn child_at(&self, w: u32, x: i32, y: i32) -> Option<u32> {
        let w = self.windows.get(&w)?;
        w.children.iter().rev().copied().find(|k| self.windows.get(k).is_some_and(|k| k.mapped && k.takes(x - k.x - k.bw, y - k.y - k.bw)))
    }

    pub fn window_rect(&self, w: u32) -> Rect {
        self.windows.get(&w).map_or(Rect::default(), |v| Rect::new(0, 0, v.w, v.h))
    }
}
