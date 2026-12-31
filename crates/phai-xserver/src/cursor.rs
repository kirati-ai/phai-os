//! Pointers: the cursor font's shapes by the names Wayland has for them (drawn by the desktop, in
//! its own look), and pictures programs made (bitmaps, RENDER's, moving ones).

use crate::draw::Buf;
use crate::server::*;
use crate::wire::*;
use std::cell::RefCell;
use std::rc::Rc;

/// The largest side of a pointer's picture.
const LARGEST: i32 = 256;

#[derive(Debug)]
pub enum Look {
    /// wp_cursor_shape_device_v1's number.
    Named(u32),
    Picture { w: i32, h: i32, hx: i32, hy: i32, px: RefCell<Vec<u32>>, kind: Vec<u8> },
    /// Frames, each shown for so many milliseconds.
    Moving(Vec<(Rc<Cursor>, u32)>),
}

#[derive(Debug)]
pub struct Cursor {
    pub look: Look,
    pub serial: u32,
    pub name: RefCell<u32>,
}

/// The cursor font's glyphs (X11/cursorfont.h's numbers) as Wayland's shapes.
fn shape(glyph: u16) -> u32 {
    match glyph {
        12 | 76 => 24,
        14 | 78 => 23,
        16 | 106 => 22,
        24 | 88 => 15,
        26 | 150 => 6,
        30 | 34 | 36 | 90 | 128 | 130 => 8,
        42 | 116 => 27,
        52 => 13,
        58 | 60 => 4,
        70 | 110 => 25,
        92 => 3,
        96 | 112 => 18,
        108 => 26,
        114 | 138 => 19,
        120 => 29,
        134 | 144 => 21,
        136 | 148 => 20,
        152 => 9,
        _ => 1,
    }
}

impl Server {
    fn cursor_serial(&mut self) -> u32 {
        self.input.cursor_serial += 1;
        self.input.cursor_serial
    }

    pub fn add_cursor(&mut self, id: u32, look: Look) {
        let serial = self.cursor_serial();
        self.add(id, Res::Cursor(Rc::new(Cursor { look, serial, name: RefCell::new(0) })));
    }

    /// CreateCursor, from two bitmaps; CreateGlyphCursor, from two characters of fonts.
    pub fn create_cursor(&mut self, c: usize, op: u8, mut r: Rd) -> R {
        let id = self.new_id(c, r.u32()?)?;
        let (a, b) = (r.u32()?, r.u32()?);
        let (ca, cb) = if op == 94 { (r.u16()?, r.u16()?) } else { (0, 0) };
        let mut col = || -> R<u32> { Ok(0xff00_0000 | crate::colors::pixel(r.u16()?, r.u16()?, r.u16()?)) };
        let (fg, bg) = (col()?, col()?);
        if op == 94 {
            r.end()?;
            let font = |s: &Server, f: u32| match s.res.get(&f) {
                Some(Res::Font(f)) => Ok(f.clone()),
                _ => bad(FONT, f),
            };
            let f = font(self, a)?;
            let m = if b == 0 { None } else { Some(font(self, b)?) };
            if f.pointers {
                self.add_cursor(id, Look::Named(shape(ca)));
                return Ok(());
            }
            let s = f.rects(0, &[ca], 0, 0);
            let k = m.map_or(s.clone(), |m| m.rects(0, &[cb], 0, 0));
            let all = s.iter().chain(&k).fold(crate::region::Rect::default(), |a, r| a.or(r));
            let all = all.or(&crate::region::Rect::new(0, 0, 1, 1));
            let (w, h) = (all.w().min(LARGEST), all.h().min(LARGEST));
            let mut kind = vec![0u8; (w * h) as usize];
            for (v, rs) in [(1u8, &k), (2, &s)] {
                for r in rs {
                    let (x, y) = (r.x0 - all.x0, r.y0 - all.y0);
                    if x < w && y < h && (v == 1 || kind[(y * w + x) as usize] == 1) {
                        kind[(y * w + x) as usize] = v;
                    }
                }
            }
            self.two_colours(id, w, h, -all.x0, -all.y0, kind, fg, bg);
            return Ok(());
        }
        let (hx, hy) = (r.u16()? as i32, r.u16()? as i32);
        r.end()?;
        let s = self.pixmap(a)?;
        let m = if b == 0 { None } else { Some(self.pixmap(b)?) };
        let s = s.borrow();
        // a hot spot one past the edge is taken: GTK's empty pointer is 1 x 1 with it at (1, 1)
        if s.depth != 1 || m.as_ref().is_some_and(|m| (m.borrow().w, m.borrow().h, m.borrow().depth) != (s.w, s.h, 1)) || hx > s.w || hy > s.h {
            return bad(MATCH, a);
        }
        let (w, h) = (s.w.min(LARGEST), s.h.min(LARGEST));
        let mut kind = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                let on = m.as_ref().is_none_or(|m| m.borrow().get(x, y) & 1 != 0);
                kind.push(if !on { 0 } else { 1 + (s.get(x, y) & 1) as u8 });
            }
        }
        self.two_colours(id, w, h, hx, hy, kind, fg, bg);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn two_colours(&mut self, id: u32, w: i32, h: i32, hx: i32, hy: i32, kind: Vec<u8>, fg: u32, bg: u32) {
        let px = RefCell::new(kind.iter().map(|k| [0, bg, fg][*k as usize]).collect());
        self.add_cursor(id, Look::Picture { w, h, hx, hy, px, kind });
    }

    pub fn recolor(&mut self, mut r: Rd) -> R {
        let id = r.u32()?;
        let mut col = || -> R<u32> { Ok(0xff00_0000 | crate::colors::pixel(r.u16()?, r.u16()?, r.u16()?)) };
        let (fg, bg) = (col()?, col()?);
        let c = self.cursor_of(id)?;
        if let Look::Picture { px, kind, .. } = &c.look {
            if !kind.is_empty() {
                *px.borrow_mut() = kind.iter().map(|k| [0, bg, fg][*k as usize]).collect();
                self.input.cursor_told = 0;
                self.input.recolored += 1;
            }
        }
        Ok(())
    }

    /// A pointer from a picture with alpha (RENDER's CreateCursor).
    pub fn cursor_picture(&mut self, id: u32, b: &Buf, hx: i32, hy: i32) {
        let (w, h) = (b.w.min(LARGEST), b.h.min(LARGEST));
        let part = b.part(crate::region::Rect::new(0, 0, w, h));
        self.add_cursor(id, Look::Picture { w, h, hx, hy, px: RefCell::new(part.px), kind: vec![] });
    }

    /// The pointer to show now: what a grab says, else the window under it (or the nearest one it
    /// is in that says).
    pub fn pointer_look(&self) -> Option<Rc<Cursor>> {
        if let Some(c) = self.input.pointer.as_ref().and_then(|g| g.cursor.clone()) {
            return Some(c);
        }
        let mut w = self.input.over;
        while let Some(v) = self.windows.get(&w) {
            if v.cursor.is_some() {
                return v.cursor.clone();
            }
            w = v.parent;
        }
        None
    }
}
