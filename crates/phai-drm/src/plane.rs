//! A film's picture (NV12) on a plane of the card's own, over the screen's: the card sizes it and makes its colours, the desktop under it is
//! not drawn again. `Screen::film` finds such a plane; [`FilmPlane::show`] fills one of its buffers and shows it.
//!
//! What if: the card has none, or it cannot do this shape or place now: an error, and the caller draws the picture itself; the film's
//! size changes: new buffers; the card still reads the buffer shown last: there are three, used in turn.

use crate::card::{call, Card};
use crate::*;
use std::io;
use std::os::unix::io::AsRawFd;
use std::rc::Rc;

extern "C" {
    fn mmap(addr: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
    fn munmap(addr: *mut u8, len: usize) -> i32;
}

struct Buffer {
    handle: u32,
    fb: u32,
    pixels: *mut u8,
    size: usize,
}

pub struct FilmPlane {
    card: Rc<Card>,
    plane: u32,
    crtc: u32,
    /// COLOR_ENCODING, its values for BT.601 and BT.709, and what was set last.
    encoding: Option<(u32, [u64; 2], Option<bool>)>,
    size: (u32, u32),
    pitch: u32,
    buffers: Vec<Buffer>,
    next: usize,
    on: bool,
}

/// A picture to be shown: even sizes, the colours' rows as long as the brightness's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Film<'a> {
    pub width: u32,
    pub height: u32,
    /// BT.709, else BT.601; the narrow range both.
    pub hd: bool,
    /// `(bytes a row, the bytes)`.
    pub light: (usize, &'a [u8]),
    pub colours: (usize, &'a [u8]),
}

impl Film<'_> {
    /// Whether its rows are all there.
    pub fn is_whole(&self) -> bool {
        let (w, h) = (self.width as usize, self.height as usize);
        let whole = |(pitch, b): (usize, &[u8]), rows: usize| pitch >= w && pitch.checked_mul(rows - 1).and_then(|n| n.checked_add(w)).is_some_and(|n| n <= b.len());
        w >= 16 && h >= 16 && w <= 8192 && h <= 8192 && w % 2 == 0 && h % 2 == 0 && whole(self.light, h) && whole(self.colours, h / 2)
    }
}

/// The name an enumerated property gives a value, up to its 0.
fn named(name: &[u8; 32]) -> &[u8] {
    &name[..name.iter().position(|b| *b == 0).unwrap_or(32)]
}

impl FilmPlane {
    /// The first plane that shows NV12 on `crtc`.
    pub(crate) fn find(card: &Rc<Card>, crtc: u32) -> Option<FilmPlane> {
        let (_, crtcs) = card.parts().ok()?;
        let bit = 1u32.checked_shl(crtcs.iter().position(|c| *c == crtc)? as u32)?;
        let mut res = PlaneRes::default();
        call(&card.file, GETPLANERESOURCES, &mut res).ok()?;
        let mut ids = vec![0u32; res.count_planes.min(64) as usize];
        let mut res = PlaneRes { plane_id_ptr: ids.as_mut_ptr() as u64, count_planes: ids.len() as u32 };
        call(&card.file, GETPLANERESOURCES, &mut res).ok()?;
        ids.truncate(res.count_planes as usize);
        let plane = ids.into_iter().find(|&id| {
            let mut p = GetPlane { plane_id: id, ..Default::default() };
            if call(&card.file, GETPLANE, &mut p).is_err() || p.possible_crtcs & bit == 0 {
                return false;
            }
            let mut formats = vec![0u32; p.count_format_types.min(256) as usize];
            let mut p = GetPlane { plane_id: id, count_format_types: formats.len() as u32, format_type_ptr: formats.as_mut_ptr() as u64, ..Default::default() };
            call(&card.file, GETPLANE, &mut p).is_ok() && formats.contains(&NV12)
        })?;
        Some(FilmPlane { encoding: encoding(card, plane), card: card.clone(), plane, crtc, size: (0, 0), pitch: 0, buffers: Vec::new(), next: 0, on: false })
    }

    pub fn is_on(&self) -> bool {
        self.on
    }

    /// `film` over the screen at `(x, y, width, height)`, wholly on it, from the next refresh on.
    pub fn show(&mut self, film: &Film, (x, y, w, h): (i32, i32, i32, i32)) -> io::Result<()> {
        let wrong = || io::Error::from_raw_os_error(22);
        if !film.is_whole() || x < 0 || y < 0 || w <= 0 || h <= 0 {
            return Err(wrong());
        }
        if self.size != (film.width, film.height) {
            self.off();
            self.empty();
            self.make(film.width, film.height)?;
        }
        match &mut self.encoding {
            Some((id, values, set)) if *set != Some(film.hd) => {
                let mut p = ObjSetProperty { value: values[usize::from(film.hd)], prop_id: *id, obj_id: self.plane, obj_type: OBJECT_PLANE };
                call(&self.card.file, OBJ_SETPROPERTY, &mut p)?;
                *set = Some(film.hd);
            }
            Some(_) => {}
            // It cannot be told which: what such a card does by itself is BT.601.
            None if film.hd => return Err(wrong()),
            None => {}
        }
        let b = &self.buffers[self.next];
        // SAFETY: the mapping made in `make`, `size` bytes, alive as long as the buffer; nobody else has it.
        let to = unsafe { std::slice::from_raw_parts_mut(b.pixels, b.size) };
        let (width, pitch, light) = (film.width as usize, self.pitch as usize, self.pitch as usize * film.height as usize);
        for ((theirs, from), at, rows) in [(film.light, 0, film.height as usize), (film.colours, light, film.height as usize / 2)] {
            for (r, row) in from.chunks(theirs).take(rows).enumerate() {
                to[at + r * pitch..][..width].copy_from_slice(&row[..width]);
            }
        }
        let mut p = SetPlane {
            plane_id: self.plane,
            crtc_id: self.crtc,
            fb_id: b.fb,
            crtc_x: x,
            crtc_y: y,
            crtc_w: w as u32,
            crtc_h: h as u32,
            src_h: film.height << 16,
            src_w: film.width << 16,
            ..Default::default()
        };
        let r = call(&self.card.file, SETPLANE, &mut p);
        self.on = r.is_ok();
        self.next = (self.next + 1) % self.buffers.len();
        r
    }

    /// The screen's picture alone again.
    pub fn off(&mut self) {
        if self.on {
            let mut p = SetPlane { plane_id: self.plane, crtc_id: self.crtc, ..Default::default() };
            let _ = call(&self.card.file, SETPLANE, &mut p);
            self.on = false;
        }
    }

    fn make(&mut self, w: u32, h: u32) -> io::Result<()> {
        let mut pitch = 0;
        for _ in 0..3 {
            // The brightness, then the colours: half as many rows.
            let mut dumb = CreateDumb { width: w.next_multiple_of(64), height: h + h / 2, bpp: 8, ..Default::default() };
            call(&self.card.file, CREATE_DUMB, &mut dumb)?;
            let mut b = Buffer { handle: dumb.handle, fb: 0, pixels: std::ptr::null_mut(), size: dumb.size as usize };
            pitch = dumb.pitch;
            let r = (|| {
                let mut fb = FbCmd2 { width: w, height: h, pixel_format: NV12, ..Default::default() };
                (fb.handles[0], fb.handles[1]) = (dumb.handle, dumb.handle);
                (fb.pitches[0], fb.pitches[1]) = (pitch, pitch);
                fb.offsets[1] = pitch * h;
                call(&self.card.file, ADDFB2, &mut fb)?;
                b.fb = fb.fb_id;
                let mut map = MapDumb { handle: dumb.handle, ..Default::default() };
                call(&self.card.file, MAP_DUMB, &mut map)?;
                // SAFETY: the kernel gave this offset for this buffer of `dumb.size` bytes on this file.
                let p = unsafe { mmap(std::ptr::null_mut(), b.size, 3, 1, self.card.file.as_raw_fd(), map.offset as i64) };
                if p as isize == -1 {
                    return Err(io::Error::last_os_error());
                }
                b.pixels = p;
                Ok(())
            })();
            self.buffers.push(b);
            if let Err(e) = r {
                self.empty();
                return Err(e);
            }
        }
        (self.size, self.pitch, self.next) = ((w, h), pitch, 0);
        Ok(())
    }

    fn empty(&mut self) {
        for b in self.buffers.drain(..) {
            if !b.pixels.is_null() {
                // SAFETY: a mapping made in `make`, `size` bytes, no longer referenced.
                unsafe { munmap(b.pixels, b.size) };
            }
            if b.fb != 0 {
                let mut id = b.fb;
                let _ = call(&self.card.file, RMFB, &mut id);
            }
            let mut h = b.handle;
            let _ = call(&self.card.file, DESTROY_DUMB, &mut h);
        }
        self.size = (0, 0);
    }
}

impl Drop for FilmPlane {
    fn drop(&mut self) {
        self.off();
        self.empty();
    }
}

/// The plane's property COLOR_ENCODING, when it has both.
fn encoding(card: &Card, plane: u32) -> Option<(u32, [u64; 2], Option<bool>)> {
    let ask = |n: usize| -> Option<Vec<u32>> {
        let (mut ids, mut values) = (vec![0u32; n], vec![0u64; n]);
        let mut p = ObjProps { props_ptr: ids.as_mut_ptr() as u64, prop_values_ptr: values.as_mut_ptr() as u64, count_props: n as u32, obj_id: plane, obj_type: OBJECT_PLANE };
        call(&card.file, OBJ_GETPROPERTIES, &mut p).ok()?;
        ids.resize(p.count_props.min(256) as usize, 0);
        Some(ids)
    };
    let n = ask(0)?.len();
    ask(n)?.into_iter().filter(|id| *id != 0).find_map(|id| {
        let mut p = GetProperty { prop_id: id, ..Default::default() };
        call(&card.file, GETPROPERTY, &mut p).ok()?;
        if named(&p.name) != b"COLOR_ENCODING" {
            return None;
        }
        let n = p.count_enum_blobs.min(64) as usize;
        let (mut all, mut values) = (vec![PropertyEnum::default(); n], vec![0u64; n]);
        let mut p = GetProperty { prop_id: id, count_values: n as u32, values_ptr: values.as_mut_ptr() as u64, count_enum_blobs: n as u32, enum_blob_ptr: all.as_mut_ptr() as u64, ..Default::default() };
        call(&card.file, GETPROPERTY, &mut p).ok()?;
        let of = |what: &str| all.iter().find(|e| named(&e.name).starts_with(what.as_bytes())).map(|e| e.value);
        Some((id, [of("ITU-R BT.601")?, of("ITU-R BT.709")?], None))
    })
}
