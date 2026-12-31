//! A film's picture given to the desktop as the decoder makes it (NV12), on a surface of its own over the program's window: a desktop
//! that can has the screen's circuits size and colour it, and neither it nor the program draws a pixel of it again. A program gives it
//! by [`super::Program::film`], once [`crate::sys::shows_films`] says the desktop takes such pictures; anywhere else, or when it gives
//! none, it draws the film itself.
//!
//! What if: the desktop still reads all three buffers: this picture is passed over, the next one comes soon; the film's size changes:
//! new buffers; the program draws the film again itself: this surface goes after the window with the film in it was sent.

use phai_surface::Rect;
use std::sync::Arc;

/// A film's picture, 8 bits, 4:2:0, the narrow range: `w` bytes a row, `h` rows of brightness, then `h / 2` of colours (Cb, Cr by turns).
/// BT.709 from 1280 wide or 577 high on, else BT.601. Both sides even.
#[derive(Clone, Debug)]
pub struct Film {
    pub w: usize,
    pub h: usize,
    pub bytes: Arc<[u8]>,
    /// Another number for another picture: the same one is not sent again.
    pub number: u64,
    /// Where, in the form's units; wholly in the window.
    pub place: Rect,
}

impl Film {
    pub fn is_whole(&self) -> bool {
        let n = self.w.checked_mul(self.h).unwrap_or(usize::MAX);
        self.w >= 16 && self.h >= 16 && self.w <= 8192 && self.h <= 8192 && self.w % 2 == 0 && self.h % 2 == 0 && self.bytes.len() >= n + n / 2
    }
}

/// The form's units in the window's: `fit` is what a form too large for its window is drawn at.
#[cfg_attr(not(unix), allow(dead_code))]
fn on_window(r: Rect, fit: f32) -> Rect {
    let at = |v: i32| (v as f32 * fit).round() as i32;
    Rect::new(at(r.x), at(r.y), at(r.right()) - at(r.x), at(r.bottom()) - at(r.y))
}

#[cfg(unix)]
pub(super) use on_wayland::{NV12, View};

#[cfg(unix)]
mod on_wayland {
    use super::*;
    use crate::drawn::wl::Wl;
    use phai_wayland::Arg;
    use std::io;
    use std::os::unix::{fs::FileExt, io::AsRawFd};

    pub const NV12: u32 = u32::from_le_bytes(*b"NV12");

    struct Buffers {
        file: std::fs::File,
        pool: u32,
        size: (usize, usize),
        ids: [u32; 3],
        busy: [bool; 3],
    }

    pub struct View {
        shm: u32,
        surface: u32,
        sub: u32,
        viewport: u32,
        buffers: Option<Buffers>,
        /// The picture shown, and where.
        shown: Option<(u64, Rect)>,
    }

    impl View {
        /// A surface over `parent`, of no pixels yet, that takes no clicks.
        pub fn new(wl: &mut Wl, compositor: u32, subs: u32, viewporter: u32, shm: u32, parent: u32) -> io::Result<View> {
            let [surface, sub, viewport, region] = ["wl_surface", "wl_subsurface", "wp_viewport", "wl_region"].map(|n| wl.new_id(n));
            wl.call(compositor, "create_surface", vec![Arg::NewId(surface)], &[])?;
            wl.call(subs, "get_subsurface", vec![Arg::NewId(sub), Arg::Object(surface), Arg::Object(parent)], &[])?;
            wl.call(sub, "set_desync", vec![], &[])?;
            wl.call(viewporter, "get_viewport", vec![Arg::NewId(viewport), Arg::Object(surface)], &[])?;
            wl.call(compositor, "create_region", vec![Arg::NewId(region)], &[])?;
            wl.call(surface, "set_input_region", vec![Arg::Object(region)], &[])?;
            wl.call(region, "destroy", vec![], &[])?;
            Ok(View { shm, surface, sub, viewport, buffers: None, shown: None })
        }

        pub fn is_on(&self) -> bool {
            self.shown.is_some()
        }

        pub fn show(&mut self, wl: &mut Wl, f: &Film, fit: f32) -> io::Result<()> {
            let place = on_window(f.place, fit);
            if !f.is_whole() || place.w <= 0 || place.h <= 0 || self.shown == Some((f.number, place)) {
                return Ok(());
            }
            if self.buffers.as_ref().is_none_or(|b| b.size != (f.w, f.h)) {
                self.empty(wl)?;
                self.buffers = Some(self.make(wl, f.w, f.h)?);
            }
            let Some(b) = &mut self.buffers else { return Ok(()) };
            let Some(k) = b.busy.iter().position(|busy| !busy) else { return Ok(()) };
            let n = f.w * f.h * 3 / 2;
            b.file.write_all_at(&f.bytes[..n], (k * n) as u64)?;
            b.busy[k] = true;
            if self.shown.is_none_or(|s| s.1 != place) {
                wl.call(self.sub, "set_position", vec![Arg::Int(place.x), Arg::Int(place.y)], &[])?;
                wl.call(self.viewport, "set_destination", vec![Arg::Int(place.w), Arg::Int(place.h)], &[])?;
            }
            wl.call(self.surface, "attach", vec![Arg::Object(b.ids[k]), Arg::Int(0), Arg::Int(0)], &[])?;
            wl.call(self.surface, "damage", vec![Arg::Int(0), Arg::Int(0), Arg::Int(place.w), Arg::Int(place.h)], &[])?;
            wl.call(self.surface, "commit", vec![], &[])?;
            self.shown = Some((f.number, place));
            Ok(())
        }

        /// The window alone again.
        pub fn hide(&mut self, wl: &mut Wl) -> io::Result<()> {
            if self.shown.take().is_some() {
                wl.call(self.surface, "attach", vec![Arg::Object(0), Arg::Int(0), Arg::Int(0)], &[])?;
                wl.call(self.surface, "commit", vec![], &[])?;
            }
            Ok(())
        }

        /// The desktop has read buffer `id`.
        pub fn released(&mut self, id: u32) {
            if let Some(b) = &mut self.buffers {
                if let Some(k) = b.ids.iter().position(|i| *i == id) {
                    b.busy[k] = false;
                }
            }
        }

        fn make(&self, wl: &mut Wl, w: usize, h: usize) -> io::Result<Buffers> {
            let one = w * h * 3 / 2;
            let dir = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
            let path = dir.join(format!("phai-film-{}-{}", std::process::id(), self.surface));
            let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path)?;
            let _ = std::fs::remove_file(&path);
            file.set_len(one as u64 * 3)?;
            let pool = wl.new_id("wl_shm_pool");
            wl.call(self.shm, "create_pool", vec![Arg::NewId(pool), Arg::Fd, Arg::Int(one as i32 * 3)], &[file.as_raw_fd()])?;
            let mut ids = [0; 3];
            for (k, id) in ids.iter_mut().enumerate() {
                *id = wl.new_id("wl_buffer");
                wl.call(pool, "create_buffer", vec![Arg::NewId(*id), Arg::Int((k * one) as i32), Arg::Int(w as i32), Arg::Int(h as i32), Arg::Int(w as i32), Arg::Uint(NV12)], &[])?;
            }
            Ok(Buffers { file, pool, size: (w, h), ids, busy: [false; 3] })
        }

        fn empty(&mut self, wl: &mut Wl) -> io::Result<()> {
            if let Some(b) = self.buffers.take() {
                for id in b.ids {
                    wl.call(id, "destroy", vec![], &[])?;
                }
                wl.call(b.pool, "destroy", vec![], &[])?;
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_whole_or_not_sent() {
        let film = |w: usize, h: usize, n: usize| Film { w, h, bytes: vec![0; n].into(), number: 1, place: Rect::new(0, 0, 1, 1) }.is_whole();
        assert!(film(16, 16, 384) && !film(16, 16, 383));
        for (w, h) in [(0, 0), (15, 16), (16, 15), (17, 16), (14, 16), (8194, 16), (usize::MAX, 2)] {
            assert!(!film(w, h, 1 << 20), "{w} x {h}");
        }
    }

    /// Two places that touch still do at any size, without a gap or a row over.
    #[test]
    fn a_place_keeps_its_edges() {
        for fit in [1.0, 0.83, 0.5] {
            let (a, b) = (on_window(Rect::new(0, 0, 101, 37), fit), on_window(Rect::new(0, 37, 101, 11), fit));
            assert_eq!(a.bottom(), b.y);
        }
        assert_eq!(on_window(Rect::new(3, 4, 5, 6), 1.0), Rect::new(3, 4, 5, 6));
    }

    /// Against the desktop's own reader: the picture comes as it was made, where the window has it; the same one is not sent twice, one
    /// with no free buffer is passed over, another size gets buffers of its own, and hidden it is gone.
    #[cfg(unix)]
    #[test]
    fn the_desktop_has_what_was_given() {
        use crate::drawn::wl::Wl;
        use phai_wayland::{server::Client, Arg};
        let (ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        ours.set_read_timeout(Some(std::time::Duration::from_millis(50))).unwrap();
        let (mut wl, mut desktop) = (Wl::over(ours).unwrap(), Client::new(theirs));
        desktop.films = true;
        let hear = |wl: &mut Wl, desktop: &mut Client| {
            // a read ends where a descriptor came: until the desktop answers what was asked last
            let done = wl.new_id("wl_callback");
            wl.call(1, "sync", vec![Arg::NewId(done)], &[]).unwrap();
            let mut all = Vec::new();
            while !all.iter().any(|e: &crate::drawn::wl::Event| e.object == done) {
                assert!(desktop.read().unwrap(), "{:?}", desktop.error);
                assert_eq!(desktop.error, None);
                all.extend(wl.read().unwrap().unwrap());
            }
            all
        };
        let reg = wl.new_id("wl_registry");
        wl.call(1, "get_registry", vec![Arg::NewId(reg)], &[]).unwrap();
        let globals: Vec<(u32, String)> = hear(&mut wl, &mut desktop).iter().filter(|e| e.name == "global").map(|e| (e.uint(0), e.string(1).into())).collect();
        let [compositor, subs, viewporter, shm] = ["wl_compositor", "wl_subcompositor", "wp_viewporter", "wl_shm"].map(|name| {
            let id = wl.new_id(name);
            let n = globals.iter().find(|g| g.1 == name).unwrap().0;
            wl.call(reg, "bind", vec![Arg::Uint(n), Arg::String(Some(name.into())), Arg::Uint(1), Arg::NewId(id)], &[]).unwrap();
            id
        });
        let parent = wl.new_id("wl_surface");
        wl.call(compositor, "create_surface", vec![Arg::NewId(parent)], &[]).unwrap();
        assert!(hear(&mut wl, &mut desktop).iter().any(|e| e.name == "format" && e.uint(0) == NV12));

        let mut v = View::new(&mut wl, compositor, subs, viewporter, shm, parent).unwrap();
        let film = |number: u64, w: usize, h: usize| Film { w, h, bytes: vec![number as u8; w * h * 3 / 2].into(), number, place: Rect::new(4, 6, 100, 50) };
        for (number, w, h) in [(1, 32, 16), (2, 32, 16), (3, 64, 32)] {
            v.show(&mut wl, &film(number, w, h), 1.0).unwrap();
            for e in hear(&mut wl, &mut desktop).iter().filter(|e| e.name == "release") {
                v.released(e.object);
            }
            assert!(v.is_on());
            let p = desktop.pictures.values().next().unwrap();
            let f = p.film.as_ref().unwrap();
            assert_eq!((f.w, f.h, p.units()), (w, h, (100, 50)));
            assert!(f.bytes.iter().all(|b| *b == number as u8));
        }
        let last = film(3, 64, 32);
        std::mem::take(&mut desktop.committed);
        v.show(&mut wl, &last, 1.0).unwrap();
        v.show(&mut wl, &Film { bytes: vec![0; 9].into(), number: 9, ..last }, 1.0).unwrap();
        assert!(desktop.committed.is_empty());
        // four before the desktop reads: the fourth has no buffer, and nothing breaks
        for n in 4..8 {
            v.show(&mut wl, &film(n, 64, 32), 1.0).unwrap();
        }
        hear(&mut wl, &mut desktop);
        assert_eq!(desktop.pictures.values().next().unwrap().film.as_ref().unwrap().bytes[0], 6);
        v.hide(&mut wl).unwrap();
        hear(&mut wl, &mut desktop);
        assert!(desktop.pictures.is_empty() && !v.is_on());
    }
}
