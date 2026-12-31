//! A DRM card on Linux: open, find a screen, show a dumb buffer the CPU draws into.

use crate::*;
use std::io;
use std::cell::RefCell;
use std::os::unix::io::AsRawFd;
use std::rc::Rc;
use std::time::{Duration, Instant};

extern "C" {
    fn poll(fds: *mut PollFd, n: u64, timeout: i32) -> i32;
    fn ioctl(fd: i32, req: u64, arg: *mut u8) -> i32;
    fn mmap(addr: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
    fn munmap(addr: *mut u8, len: usize) -> i32;
}

/// `struct pollfd`.
#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

/// The second buffer while the screen flips ([`Screen::flip_on`]): drawn into while the other is
/// shown, then shown at the screen's next refresh.
struct Flip {
    back: Buffer,
    /// A flip asked for and not yet done: the back buffer may not be written.
    pending: bool,
    /// The back buffer never filled: all of it is copied before its first flip.
    fresh: bool,
    /// What the last frame changed (the back buffer is a frame behind by it).
    last: Option<(i32, i32, i32, i32)>,
}

/// A dumb buffer shown as a framebuffer, mapped for the CPU.
struct Buffer {
    handle: u32,
    fb_id: u32,
    pitch: usize,
    pixels: *mut u8,
    size: usize,
}

/// A `w` x `h` XRGB8888 dumb buffer, added as a framebuffer and mapped.
fn buffer(file: &std::fs::File, w: u32, h: u32) -> io::Result<Buffer> {
    let mut dumb = CreateDumb { width: w, height: h, bpp: 32, ..Default::default() };
    call(file, CREATE_DUMB, &mut dumb)?;
    let mut fb = FbCmd { width: w, height: h, pitch: dumb.pitch, bpp: 32, depth: 24, handle: dumb.handle, ..Default::default() };
    call(file, ADDFB, &mut fb)?;
    let mut map = MapDumb { handle: dumb.handle, ..Default::default() };
    call(file, MAP_DUMB, &mut map)?;
    // SAFETY: the kernel gave this offset for this buffer of `dumb.size` bytes on this file.
    let p = unsafe { mmap(std::ptr::null_mut(), dumb.size as usize, 3, 1, file.as_raw_fd(), map.offset as i64) };
    if p as isize == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(Buffer { handle: dumb.handle, fb_id: fb.fb_id, pitch: dumb.pitch as usize, pixels: p, size: dumb.size as usize })
}

/// A connector's modes (GETCONNECTOR asked twice: how many, then the list).
fn connector_modes(file: &std::fs::File, connector: u32) -> io::Result<(GetConnector, Vec<ModeInfo>, Vec<u32>)> {
    let mut gc = GetConnector { connector_id: connector, ..Default::default() };
    call(file, GETCONNECTOR, &mut gc)?;
    let mut modes = vec![ModeInfo::default(); gc.count_modes as usize];
    let mut cencs = vec![0u32; gc.count_encoders as usize];
    let mut props = vec![0u32; gc.count_props as usize];
    let mut vals = vec![0u64; gc.count_props as usize];
    gc.modes_ptr = modes.as_mut_ptr() as u64;
    gc.encoders_ptr = cencs.as_mut_ptr() as u64;
    gc.props_ptr = props.as_mut_ptr() as u64;
    gc.prop_values_ptr = vals.as_mut_ptr() as u64;
    call(file, GETCONNECTOR, &mut gc)?;
    modes.truncate((gc.count_modes as usize).min(modes.len()));
    cencs.truncate((gc.count_encoders as usize).min(cencs.len()));
    Ok((gc, modes, cencs))
}

pub(crate) fn call<T>(f: &std::fs::File, req: u32, arg: &mut T) -> io::Result<()> {
    // SAFETY: `arg` is a #[repr(C)] struct of exactly the size encoded in `req` (checked against
    // the kernel's numbers in the tests); the kernel reads and writes only inside it, and any
    // pointers it carries point into buffers that outlive the call.
    let r = unsafe { ioctl(f.as_raw_fd(), req as u64, arg as *mut T as *mut u8) };
    if r != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// The open card, shared by the screens shown on it: whoever reads its events keeps the others' for them.
pub(crate) struct Card {
    pub(crate) file: std::fs::File,
    /// CRTCs whose flips are done and not yet asked about.
    done: RefCell<Vec<u32>>,
}

impl Card {
    /// Reads the events there are (the file has something to read, or this waits).
    fn read(&self) {
        let mut buf = [0u8; 1024];
        let n = std::io::Read::read(&mut &self.file, &mut buf).unwrap_or(0);
        let mut done = self.done.borrow_mut();
        for crtc in crate::flips_done(&buf[..n]) {
            // one flip at a time on a CRTC, so once is enough
            if !done.contains(&crtc) {
                done.push(crtc);
            }
        }
    }

    /// Whether `crtc`'s flip is done; asked once for each.
    fn take(&self, crtc: u32) -> bool {
        let mut done = self.done.borrow_mut();
        let at = done.iter().position(|&c| c == crtc || c == 0);
        at.map(|i| done.swap_remove(i)).is_some()
    }

    /// The connectors and CRTCs the card has.
    pub(crate) fn parts(&self) -> io::Result<(Vec<u32>, Vec<u32>)> {
        let mut res = CardRes::default();
        call(&self.file, GETRESOURCES, &mut res)?;
        let mut crtcs = vec![0u32; res.count_crtcs as usize];
        let mut conns = vec![0u32; res.count_connectors as usize];
        // the lists not wanted: no room for them, so none are written
        let mut res = CardRes { crtc_id_ptr: crtcs.as_mut_ptr() as u64, count_crtcs: crtcs.len() as u32, connector_id_ptr: conns.as_mut_ptr() as u64, count_connectors: conns.len() as u32, ..Default::default() };
        call(&self.file, GETRESOURCES, &mut res)?;
        crtcs.truncate(res.count_crtcs as usize);
        conns.truncate(res.count_connectors as usize);
        Ok((conns, crtcs))
    }
}

/// The screen being drawn: its mode and a mapped framebuffer of `width` x `height` XRGB8888.
pub struct Screen {
    card: Rc<Card>,
    pub width: usize,
    pub height: usize,
    /// Bytes from one row to the next.
    pub pitch: usize,
    pub fb_id: u32,
    pub mode: ModeInfo,
    pub connector: u32,
    pub crtc: u32,
    handle: u32,
    pixels: *mut u8,
    size: usize,
    flip: Option<Flip>,
    /// The screen turned off ([`Screen::dark`]): nothing is shown or flipped until it is on.
    dark: bool,
    /// A card whose modes are shown at a width that is a multiple of 8 ([`crate::width_in_eights`]: QEMU's virtio-gpu).
    even: bool,
    /// The mode's size as the card lists it (`width` x `height` are as shown, narrower to a multiple
    /// of 8 on [`crate::WIDTH_IN_EIGHTS_DRIVERS`]): to find its other refresh rates in the list.
    pub listed: (u16, u16),
}

impl Screen {
    /// Opens `path` (`/dev/dri/card0`), takes the first connected connector's preferred mode and
    /// shows a black framebuffer on it.
    pub fn open(path: &str) -> io::Result<Screen> {
        Screen::open_with(path, None)
    }

    /// As [`Screen::open`], the framebuffer holding `first` (0x00RRGGBB, the mode's width x height)
    /// before the mode is set, so the screen goes from what was there to it with no black between
    /// (the boot screen to the desktop). A picture of another size is not used.
    pub fn open_with(path: &str, first: Option<&[u32]>) -> io::Result<Screen> {
        let file = std::fs::OpenOptions::new().read(true).write(true).open(path)?;
        let card = Rc::new(Card { file, done: RefCell::new(Vec::new()) });
        let (conns, crtcs) = card.parts()?;
        for &c in &conns {
            if let Some(s) = Screen::on(&card, c, &crtcs, 0, first)? {
                return Ok(s);
            }
        }
        Err(io::Error::new(io::ErrorKind::NotFound, "no connected screen with a mode and a CRTC"))
    }

    /// The connectors that have a screen plugged in now, but for this one's.
    pub fn others(&self) -> io::Result<Vec<u32>> {
        let (conns, _) = self.card.parts()?;
        Ok(conns.into_iter().filter(|&c| c != self.connector && connector_modes(&self.card.file, c).is_ok_and(|(gc, modes, _)| gc.connection == CONNECTED && !modes.is_empty())).collect())
    }

    /// The screen on `connector` (of [`Screen::others`]) beside this one, black, in its preferred
    /// mode: drawn and flipped on its own; the two share the card's file. [`Screen::end`] when it is
    /// pulled out.
    pub fn open_other(&self, connector: u32) -> io::Result<Screen> {
        let (_, crtcs) = self.card.parts()?;
        Screen::on(&self.card, connector, &crtcs, self.crtc, None)?.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no screen there, or no CRTC left for it"))
    }

    /// This screen off, and its buffers given back.
    pub fn end(mut self) {
        self.wait_flip(100);
        let mut set = Crtc { crtc_id: self.crtc, ..Default::default() };
        let _ = call(&self.card.file, SETCRTC, &mut set);
        if let Some(f) = self.flip.take() {
            self.free(f.back.handle, f.back.fb_id, f.back.pixels, f.back.size);
        }
        self.free(self.handle, self.fb_id, self.pixels, self.size);
        self.card.take(self.crtc);
    }

    /// The screen on connector `c` shown black (or `first`), on a CRTC other than `taken`. None: nothing is plugged in
    /// there, or no CRTC is left for it.
    fn on(card: &Rc<Card>, c: u32, crtcs: &[u32], taken: u32, first: Option<&[u32]>) -> io::Result<Option<Screen>> {
        let file = &card.file;
        let (gc, modes, cencs) = connector_modes(file, c)?;
        if gc.connection != CONNECTED {
            return Ok(None);
        }
        let even = driver_name(file).is_some_and(|d| crate::WIDTH_IN_EIGHTS_DRIVERS.contains(&d.as_str()));
        let Some(listed) = pick_mode(&modes) else { return Ok(None) };
        let mode = if even { crate::width_in_eights(listed) } else { listed };
        // the CRTC: the encoder's current one, else the first it can drive
        let free = |c: u32| c != 0 && c != taken;
        let crtc = cencs.iter().chain(std::iter::once(&gc.encoder_id)).filter(|&&e| e != 0).find_map(|&e| {
            let mut ge = GetEncoder { encoder_id: e, ..Default::default() };
            call(file, GETENCODER, &mut ge).ok()?;
            let can = crtcs.iter().enumerate().take(32).filter(|(i, _)| ge.possible_crtcs & (1 << i) != 0).map(|(_, c)| *c);
            std::iter::once(ge.crtc_id).chain(can).find(|&c| free(c))
        });
        let Some(crtc) = crtc else { return Ok(None) };
        let (w, h) = (mode.hdisplay as u32, mode.vdisplay as u32);
        let b = buffer(file, w, h)?;
        let mut s = Screen { card: card.clone(), width: w as usize, height: h as usize, pitch: b.pitch, fb_id: b.fb_id, mode, connector: c, crtc, handle: b.handle, pixels: b.pixels, size: b.size, flip: None, dark: false, even, listed: (listed.hdisplay, listed.vdisplay) };
        s.pixels_mut().fill(0);
        if let Some(p) = first.filter(|p| p.len() == w as usize * h as usize) {
            let (pitch, wu) = (s.pitch, w as usize);
            let fb = s.pixels_mut();
            for (y, row) in p.chunks_exact(wu).enumerate() {
                for (x, v) in row.iter().enumerate() {
                    let at = y * pitch + x * 4;
                    if let Some(d) = fb.get_mut(at..at + 4) {
                        d.copy_from_slice(&v.to_le_bytes());
                    }
                }
            }
        }
        let mut conn = [c];
        let mut set = Crtc { set_connectors_ptr: conn.as_mut_ptr() as u64, count_connectors: 1, crtc_id: crtc, fb_id: s.fb_id, mode_valid: 1, mode, ..Default::default() };
        if let Err(e) = call(&card.file, SETCRTC, &mut set) {
            s.free(s.handle, s.fb_id, s.pixels, s.size);
            return Err(e);
        }
        Ok(Some(s))
    }

    /// Gives the screen to another program (phai-splash to phai-display): this one is no longer
    /// its master, and its picture stays shown until the other sets its own. Keep the file open
    /// until then: when the last file of the card closes, the kernel puts its text console back.
    pub fn drop_master(&self) -> io::Result<()> {
        let mut none = 0u8;
        call(&self.card.file, DROP_MASTER, &mut none)
    }

    /// The modes the screen offers now (the kernel asks the screen again).
    pub fn modes(&self) -> io::Result<Vec<ModeInfo>> {
        Ok(connector_modes(&self.card.file, self.connector)?.1)
    }

    /// The screen's size in millimetres, as its EDID told the kernel (0 x 0 when it did not say:
    /// a projector, some VMs).
    pub fn size_mm(&self) -> io::Result<(u32, u32)> {
        let gc = connector_modes(&self.card.file, self.connector)?.0;
        Ok((gc.mm_width, gc.mm_height))
    }

    /// `mode` as this screen shows it: narrower to a width that is a multiple of 8 on QEMU's
    /// virtio-gpu ([`crate::width_in_eights`]), else as it is. Compare a mode's size with the screen's through this.
    pub fn shown(&self, mode: ModeInfo) -> ModeInfo {
        if self.even { crate::width_in_eights(mode) } else { mode }
    }

    /// Shows `mode` (as [`Screen::shown`] makes it): a new framebuffer of its size, black, set on
    /// the CRTC; the old one freed.
    /// On an error the screen stays as it was.
    pub fn set_mode(&mut self, mode: ModeInfo) -> io::Result<()> {
        // a flip on its way finishes first; the back buffer is made again at the new size
        let flipping = self.flip.is_some();
        self.wait_flip(100);
        if let Some(f) = self.flip.take() {
            self.free(f.back.handle, f.back.fb_id, f.back.pixels, f.back.size);
        }
        let listed = (mode.hdisplay, mode.vdisplay);
        let mode = self.shown(mode);
        let (w, h) = (mode.hdisplay as u32, mode.vdisplay as u32);
        let b = buffer(&self.card.file, w, h)?;
        // SAFETY: the mapping `buffer` just made, `b.size` bytes.
        unsafe { std::slice::from_raw_parts_mut(b.pixels, b.size) }.fill(0);
        let mut conn = [self.connector];
        let mut set = Crtc { set_connectors_ptr: conn.as_mut_ptr() as u64, count_connectors: 1, crtc_id: self.crtc, fb_id: b.fb_id, mode_valid: 1, mode, ..Default::default() };
        if let Err(e) = call(&self.card.file, SETCRTC, &mut set) {
            self.free(b.handle, b.fb_id, b.pixels, b.size);
            return Err(e);
        }
        let (oh, of, op, os) = (self.handle, self.fb_id, self.pixels, self.size);
        (self.width, self.height, self.pitch, self.fb_id, self.mode, self.handle, self.pixels, self.size) = (w as usize, h as usize, b.pitch, b.fb_id, mode, b.handle, b.pixels, b.size);
        self.listed = listed;
        self.free(oh, of, op, os);
        if flipping {
            let _ = self.flip_on();
        }
        Ok(())
    }

    /// Two buffers from now on: [`Screen::draw_pixels`] is the one not shown, [`Screen::present`]
    /// shows it at the screen's next refresh (no tearing: a picture is never changed while the
    /// screen reads it). Where the driver cannot flip, `present` goes back to one buffer itself.
    pub fn flip_on(&mut self) -> io::Result<()> {
        if self.flip.is_some() {
            return Ok(());
        }
        let back = buffer(&self.card.file, self.width as u32, self.height as u32)?;
        if back.pitch != self.pitch {
            self.free(back.handle, back.fb_id, back.pixels, back.size);
            return Err(io::Error::other("the second buffer's rows differ"));
        }
        self.flip = Some(Flip { back, pending: false, fresh: true, last: None });
        Ok(())
    }

    /// One buffer again (a driver slow to say its flips are done): the buffer drawn last set on
    /// the screen first (the other may still be the one shown: freed while shown, the screen would
    /// go dark), then the second freed.
    pub fn flip_off(&mut self) {
        let Some(f) = self.flip.take() else { return };
        let mut conn = [self.connector];
        let mut set = Crtc { set_connectors_ptr: conn.as_mut_ptr() as u64, count_connectors: 1, crtc_id: self.crtc, fb_id: self.fb_id, mode_valid: 1, mode: self.mode, ..Default::default() };
        let _ = call(&self.card.file, SETCRTC, &mut set);
        self.free(f.back.handle, f.back.fb_id, f.back.pixels, f.back.size);
    }

    /// The screen off (true) or on again: off, its CRTC is set with no framebuffer and no
    /// connector (drm_mode.h's SETCRTC, as a disabled CRTC), so the monitor goes to its own power
    /// saving, as DPMS off does; on, the picture last drawn is set again with its mode. Off,
    /// [`Screen::present`] shows nothing until it is on.
    pub fn dark(&mut self, off: bool) -> io::Result<()> {
        if off == self.dark {
            return Ok(());
        }
        if off {
            self.wait_flip(100);
            let mut set = Crtc { crtc_id: self.crtc, ..Default::default() };
            call(&self.card.file, SETCRTC, &mut set)?;
        } else {
            self.crtc_on()?;
        }
        self.dark = off;
        Ok(())
    }

    /// The mode set again after the machine woke from sleep or hibernate, with new buffers: a
    /// device may lose what it showed while the kernel still counts the CRTC as on (QEMU's
    /// virtio-gpu after a sleep, and after a hibernate, where the device starts afresh and the
    /// old buffers' pictures are gone from it: 2026-12-11), so a display server makes its
    /// buffers again on every wake rather than trust them (the caller draws the whole screen
    /// next). If new buffers cannot be made, the old ones are set again. Nothing while the
    /// screen is dark (it is set when it comes back).
    pub fn set_again(&mut self) -> io::Result<()> {
        if self.dark {
            return Ok(());
        }
        self.wait_flip(100);
        let mode = self.mode;
        if self.set_mode(mode).is_ok() {
            return Ok(());
        }
        self.crtc_on()
    }

    fn crtc_on(&mut self) -> io::Result<()> {
        let mut conn = [self.connector];
        let mut set = Crtc { set_connectors_ptr: conn.as_mut_ptr() as u64, count_connectors: 1, crtc_id: self.crtc, fb_id: self.fb_id, mode_valid: 1, mode: self.mode, ..Default::default() };
        call(&self.card.file, SETCRTC, &mut set)?;
        if let Some(f) = self.flip.as_mut() {
            // no flip is on its way to a CRTC just set; the next picture is drawn whole
            f.pending = false;
            f.fresh = true;
            f.last = None;
        }
        Ok(())
    }

    pub fn is_dark(&self) -> bool {
        self.dark
    }

    /// Whether a screen other than this one is connected (a laptop on a desk with a monitor).
    pub fn others_connected(&self) -> bool {
        self.others().is_ok_and(|o| !o.is_empty())
    }

    /// The card's file, to wait on with the rest (its events: a flip done).
    pub fn fd(&self) -> i32 {
        self.card.file.as_raw_fd()
    }

    /// A plane over this screen for a film's picture, when the card has one (plane.rs).
    pub fn film(&self) -> Option<crate::plane::FilmPlane> {
        crate::plane::FilmPlane::find(&self.card, self.crtc)
    }

    /// Whether a flip was asked for and is not done yet (no new picture may be drawn).
    pub fn flip_pending(&self) -> bool {
        self.flip.as_ref().is_some_and(|f| f.pending)
    }

    /// Whether the screen flips two buffers.
    pub fn flipping(&self) -> bool {
        self.flip.is_some()
    }

    /// Where to draw the next picture: the back buffer when flipping (wait for the last flip
    /// first: [`Screen::wait_flip`]), else the one shown. Rows of `pitch` bytes, B G R and unused.
    pub fn draw_pixels(&mut self) -> &mut [u8] {
        match &self.flip {
            // SAFETY: the back buffer's mapping, `size` bytes, alive as long as the flip state.
            Some(f) => unsafe { std::slice::from_raw_parts_mut(f.back.pixels, f.back.size) },
            None => self.pixels_mut(),
        }
    }

    /// The part to copy into the back buffer for a picture that changed `now` (x, y, w, h):
    /// with flipping, `now` with the last frame's change, or all of it the first time.
    pub fn copy_region(&self, now: (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
        match &self.flip {
            Some(f) => crate::flip_region(now, f.last, f.fresh, (0, 0, self.width as i32, self.height as i32)),
            None => now,
        }
    }

    /// Waits at most `ms` for the flip asked for to be done; true when no flip is waiting.
    pub fn wait_flip(&mut self, ms: i32) -> bool {
        let Some(f) = self.flip.as_mut().filter(|f| f.pending) else { return true };
        let until = Instant::now() + Duration::from_millis(ms.max(0) as u64);
        // another screen's events may come first: read, kept for it
        while !self.card.take(self.crtc) {
            let left = until.saturating_duration_since(Instant::now()).as_millis() as i32;
            let mut p = PollFd { fd: self.card.file.as_raw_fd(), events: 1, revents: 0 };
            // SAFETY: one pollfd, alive for the call.
            if unsafe { poll(&mut p, 1, left) } <= 0 {
                return false;
            }
            self.card.read();
        }
        f.pending = false;
        true
    }

    /// Shows what was drawn, `changed` (x, y, w, h) being what changed: flipping, the back buffer
    /// at the next refresh (the two then trade places); else the driver told which part changed.
    /// A driver that cannot flip (EINVAL, ENOSYS...): the picture copied into the one shown, and
    /// one buffer from then on.
    pub fn present(&mut self, changed: (i32, i32, i32, i32)) -> io::Result<()> {
        if self.dark {
            return Ok(());
        }
        let Some(f) = self.flip.as_mut() else {
            let (x, y, w, h) = changed;
            return self.flush_rect(x.max(0) as u16, y.max(0) as u16, w.max(0) as u16, h.max(0) as u16);
        };
        // the word of a flip that a mode set since cut short is not this one's
        self.card.take(self.crtc);
        let mut pf = PageFlip { crtc_id: self.crtc, fb_id: f.back.fb_id, flags: PAGE_FLIP_EVENT, ..Default::default() };
        match call(&self.card.file, PAGE_FLIP, &mut pf) {
            Ok(()) => {
                // the back is shown at the next refresh: the two trade places
                let f = self.flip.as_mut().expect("flipping");
                std::mem::swap(&mut self.fb_id, &mut f.back.fb_id);
                std::mem::swap(&mut self.handle, &mut f.back.handle);
                std::mem::swap(&mut self.pixels, &mut f.back.pixels);
                std::mem::swap(&mut self.size, &mut f.back.size);
                f.pending = true;
                f.fresh = false;
                f.last = Some(changed);
                Ok(())
            }
            // not the screen's master for now (another program has it: rescue's console) or busy:
            // the picture copied to the one shown, flipping kept for when the screen is ours again
            Err(e) if matches!(e.raw_os_error(), Some(1 | 13 | 16)) => {
                let f = self.flip.as_mut().expect("flipping");
                // SAFETY: both mappings are alive; they do not overlap; `size` is each's length.
                unsafe { std::ptr::copy_nonoverlapping(f.back.pixels, self.pixels, f.back.size.min(self.size)) };
                f.last = None;
                let _ = self.flush();
                Ok(())
            }
            Err(e) => {
                // no flipping here: what was drawn into the back buffer copied to the one shown
                let f = self.flip.take().expect("flipping");
                // SAFETY: both mappings are alive; they do not overlap; `size` is each's length.
                unsafe { std::ptr::copy_nonoverlapping(f.back.pixels, self.pixels, f.back.size.min(self.size)) };
                self.free(f.back.handle, f.back.fb_id, f.back.pixels, f.back.size);
                let _ = self.flush();
                Err(e)
            }
        }
    }

    /// A buffer no longer shown: unmapped, its framebuffer removed, the buffer freed.
    fn free(&self, handle: u32, fb_id: u32, pixels: *mut u8, size: usize) {
        // SAFETY: a mapping made by `buffer`, `size` bytes, no longer referenced by the Screen.
        unsafe { munmap(pixels, size) };
        let mut id = fb_id;
        let _ = call(&self.card.file, RMFB, &mut id);
        let mut h = handle;
        let _ = call(&self.card.file, DESTROY_DUMB, &mut h);
    }

    /// The framebuffer's bytes: `height` rows of `pitch` bytes, 4 a pixel (B, G, R, unused).
    pub fn pixels_mut(&mut self) -> &mut [u8] {
        // SAFETY: the mapping made in open(), `size` bytes, alive as long as `self`.
        unsafe { std::slice::from_raw_parts_mut(self.pixels, self.size) }
    }

    /// Tells the driver the whole picture changed (DRM_IOCTL_MODE_DIRTYFB; drivers that scan out
    /// directly answer ENOSYS, which is fine).
    pub fn flush(&self) -> io::Result<()> {
        let mut d = FbDirty { fb_id: self.fb_id, ..Default::default() };
        match call(&self.card.file, DIRTYFB, &mut d) {
            Err(e) if e.raw_os_error() == Some(38) => Ok(()),
            r => r,
        }
    }

    /// Tells the driver one rectangle changed (x, y, width, height).
    pub fn flush_rect(&self, x: u16, y: u16, w: u16, h: u16) -> io::Result<()> {
        // struct drm_clip_rect: x1, y1, x2, y2 (u16)
        let mut clip = [x, y, x.saturating_add(w), y.saturating_add(h)];
        let mut d = FbDirty { fb_id: self.fb_id, num_clips: 1, clips_ptr: clip.as_mut_ptr() as u64, ..Default::default() };
        match call(&self.card.file, DIRTYFB, &mut d) {
            Err(e) if e.raw_os_error() == Some(38) => Ok(()),
            r => r,
        }
    }
}

extern "C" {
    fn socket(domain: i32, kind: i32, protocol: i32) -> i32;
    fn bind(fd: i32, addr: *const u8, len: u32) -> i32;
    fn recv(fd: i32, buf: *mut u8, len: usize, flags: i32) -> isize;
    fn close(fd: i32) -> i32;
}

/// The kernel's word that a screen was plugged, unplugged or changed size (a DRM "HOTPLUG" uevent,
/// netlink's NETLINK_KOBJECT_UEVENT, Documentation/gpu/drm-uapi.rst): a VM's window resized
/// (virtio-gpu), a monitor plugged in. Read without waiting.
pub struct Hotplug {
    fd: i32,
}

impl Hotplug {
    pub fn open() -> io::Result<Hotplug> {
        // AF_NETLINK 16, SOCK_DGRAM 2 | SOCK_NONBLOCK 0o4000 | SOCK_CLOEXEC 0o2000000, NETLINK_KOBJECT_UEVENT 15
        // SAFETY: a plain socket call; the descriptor is owned by the Hotplug and closed on drop.
        let fd = unsafe { socket(16, 2 | 0o4000 | 0o2000000, 15) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // struct sockaddr_nl: family (u16) 16, pad, pid 0 (the kernel picks), groups 1 (the kernel's uevents)
        let mut addr = [0u8; 12];
        addr[0..2].copy_from_slice(&16u16.to_ne_bytes());
        addr[8..12].copy_from_slice(&1u32.to_ne_bytes());
        // SAFETY: `addr` is a sockaddr_nl of 12 bytes, alive for the call.
        if unsafe { bind(fd, addr.as_ptr(), 12) } != 0 {
            let e = io::Error::last_os_error();
            // SAFETY: the descriptor made above, not used again.
            unsafe { close(fd) };
            return Err(e);
        }
        Ok(Hotplug { fd })
    }

    /// Whether a DRM hotplug came since the last look (every waiting message is read).
    pub fn happened(&mut self) -> bool {
        let mut buf = vec![0u8; 8192];
        let mut seen = false;
        loop {
            // SAFETY: `buf` is a live buffer of its length; the socket does not wait (SOCK_NONBLOCK).
            let n = unsafe { recv(self.fd, buf.as_mut_ptr(), buf.len(), 0) };
            if n <= 0 {
                return seen;
            }
            seen |= crate::is_drm_hotplug(&buf[..n as usize]);
        }
    }
}

impl Drop for Hotplug {
    fn drop(&mut self) {
        // SAFETY: the descriptor this Hotplug owns, closed once.
        unsafe { close(self.fd) };
    }
}


/// The size [`Screen::open`] would show on `path`'s first connected screen, asked without taking
/// it (another program may be its master): so a picture can be made for it before it is free
/// (phai-splash at shutdown, made while phai-display still shows).
pub fn open_size(path: &str) -> io::Result<(usize, usize)> {
    let file = std::fs::OpenOptions::new().read(true).write(true).open(path)?;
    let mut res = CardRes::default();
    call(&file, GETRESOURCES, &mut res)?;
    let mut conns = vec![0u32; res.count_connectors as usize];
    let mut res2 = CardRes { connector_id_ptr: conns.as_mut_ptr() as u64, count_connectors: res.count_connectors, ..Default::default() };
    call(&file, GETRESOURCES, &mut res2)?;
    conns.truncate((res2.count_connectors as usize).min(conns.len()));
    for &c in &conns {
        let (gc, modes, _) = connector_modes(&file, c)?;
        if gc.connection != CONNECTED {
            continue;
        }
        if let Some(m) = pick_mode(&modes) {
            return Ok((m.hdisplay as usize, m.vdisplay as usize));
        }
    }
    Err(io::Error::new(io::ErrorKind::NotFound, "no connected screen with a mode"))
}

/// The cards there now, each with its driver's name (sysfs), in `card_order`'s order.
pub fn cards() -> Vec<String> {
    let mut v = vec![];
    if let Ok(rd) = std::fs::read_dir("/sys/class/drm") {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some(n) = card_number(&name) {
                let driver = std::fs::read_link(e.path().join("device/driver")).ok().and_then(|p| p.file_name().map(|f| f.to_string_lossy().into_owned())).unwrap_or_default();
                v.push((n, driver));
            }
        }
    }
    card_order(&v).into_iter().filter(|n| std::path::Path::new(&format!("/dev/dri/card{n}")).exists()).map(|n| format!("/dev/dri/card{n}")).collect()
}

/// The card to draw on: a real driver's as soon as there is one; the firmware's screen only after
/// `wait_real` with no real one (the real driver may still be loading at boot); None after
/// `wait_real` plus 5 s with no card at all.
pub fn find(wait_real: std::time::Duration) -> Option<String> {
    let begun = std::time::Instant::now();
    loop {
        let all = cards();
        let real = all.iter().find(|c| !is_firmware(c));
        if let Some(c) = real {
            return Some(c.clone());
        }
        if begun.elapsed() >= wait_real {
            if let Some(c) = all.first() {
                return Some(c.clone());
            }
        }
        if begun.elapsed() >= wait_real + std::time::Duration::from_secs(5) {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// The card's own driver name ("virtio_gpu", "i915"; DRM_IOCTL_VERSION): sysfs names the bus's
/// driver instead on some machines ("virtio-pci" for QEMU's virtio-gpu).
fn driver_name(file: &std::fs::File) -> Option<String> {
    let mut name = [0u8; 64];
    let mut v = crate::Version { name_len: name.len() as u64, name: name.as_mut_ptr() as u64, ..Default::default() };
    call(file, crate::VERSION, &mut v).ok()?;
    let n = (v.name_len as usize).min(name.len());
    Some(String::from_utf8_lossy(&name[..n]).trim_end_matches('\0').to_string())
}

/// Whether `/dev/dri/cardN` is the firmware's screen (its driver is one of FIRMWARE_DRIVERS).
pub fn is_firmware(card: &str) -> bool {
    let name = card.rsplit('/').next().unwrap_or(card);
    std::fs::read_link(format!("/sys/class/drm/{name}/device/driver")).ok().and_then(|p| p.file_name().map(|f| f.to_string_lossy().into_owned())).is_some_and(|d| FIRMWARE_DRIVERS.contains(&d.as_str()))
}
