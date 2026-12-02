//! A DRM card on Linux: open, find a screen, show a dumb buffer the CPU draws into.

use crate::*;
use std::io;
use std::os::unix::io::AsRawFd;

extern "C" {
    fn ioctl(fd: i32, req: u64, arg: *mut u8) -> i32;
    fn mmap(addr: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
}

fn call<T>(f: &std::fs::File, req: u32, arg: &mut T) -> io::Result<()> {
    // SAFETY: `arg` is a #[repr(C)] struct of exactly the size encoded in `req` (checked against
    // the kernel's numbers in the tests); the kernel reads and writes only inside it, and any
    // pointers it carries point into buffers that outlive the call.
    let r = unsafe { ioctl(f.as_raw_fd(), req as u64, arg as *mut T as *mut u8) };
    if r != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// The screen being drawn: its mode and a mapped framebuffer of `width` x `height` XRGB8888.
pub struct Screen {
    file: std::fs::File,
    pub width: usize,
    pub height: usize,
    /// Bytes from one row to the next.
    pub pitch: usize,
    pub fb_id: u32,
    pub mode: ModeInfo,
    pub connector: u32,
    pub crtc: u32,
    pixels: *mut u8,
    size: usize,
}

impl Screen {
    /// Opens `path` (`/dev/dri/card0`), takes the first connected connector's preferred mode and
    /// shows a black framebuffer on it.
    pub fn open(path: &str) -> io::Result<Screen> {
        let file = std::fs::OpenOptions::new().read(true).write(true).open(path)?;
        let mut res = CardRes::default();
        call(&file, GETRESOURCES, &mut res)?;
        let mut crtcs = vec![0u32; res.count_crtcs as usize];
        let mut conns = vec![0u32; res.count_connectors as usize];
        let mut encs = vec![0u32; res.count_encoders as usize];
        let mut fbs = vec![0u32; res.count_fbs as usize];
        res.crtc_id_ptr = crtcs.as_mut_ptr() as u64;
        res.connector_id_ptr = conns.as_mut_ptr() as u64;
        res.encoder_id_ptr = encs.as_mut_ptr() as u64;
        res.fb_id_ptr = fbs.as_mut_ptr() as u64;
        call(&file, GETRESOURCES, &mut res)?;
        for &c in &conns {
            let mut gc = GetConnector { connector_id: c, ..Default::default() };
            call(&file, GETCONNECTOR, &mut gc)?;
            if gc.connection != CONNECTED || gc.count_modes == 0 {
                continue;
            }
            let mut modes = vec![ModeInfo::default(); gc.count_modes as usize];
            let mut cencs = vec![0u32; gc.count_encoders as usize];
            let mut props = vec![0u32; gc.count_props as usize];
            let mut vals = vec![0u64; gc.count_props as usize];
            gc.modes_ptr = modes.as_mut_ptr() as u64;
            gc.encoders_ptr = cencs.as_mut_ptr() as u64;
            gc.props_ptr = props.as_mut_ptr() as u64;
            gc.prop_values_ptr = vals.as_mut_ptr() as u64;
            call(&file, GETCONNECTOR, &mut gc)?;
            let Some(mode) = pick_mode(&modes[..(gc.count_modes as usize).min(modes.len())]) else { continue };
            // the CRTC: the encoder's current one, else the first it can drive
            let mut crtc = 0;
            for &e in cencs.iter().chain(std::iter::once(&gc.encoder_id)) {
                if e == 0 {
                    continue;
                }
                let mut ge = GetEncoder { encoder_id: e, ..Default::default() };
                if call(&file, GETENCODER, &mut ge).is_err() {
                    continue;
                }
                crtc = if ge.crtc_id != 0 { ge.crtc_id } else { crtcs.iter().enumerate().find(|(i, _)| ge.possible_crtcs & (1 << i) != 0).map(|(_, c)| *c).unwrap_or(0) };
                if crtc != 0 {
                    break;
                }
            }
            if crtc == 0 {
                continue;
            }
            let (w, h) = (mode.hdisplay as u32, mode.vdisplay as u32);
            let mut dumb = CreateDumb { width: w, height: h, bpp: 32, ..Default::default() };
            call(&file, CREATE_DUMB, &mut dumb)?;
            let mut fb = FbCmd { width: w, height: h, pitch: dumb.pitch, bpp: 32, depth: 24, handle: dumb.handle, ..Default::default() };
            call(&file, ADDFB, &mut fb)?;
            let mut map = MapDumb { handle: dumb.handle, ..Default::default() };
            call(&file, MAP_DUMB, &mut map)?;
            // SAFETY: the kernel gave this offset for this buffer of `dumb.size` bytes on this file.
            let p = unsafe { mmap(std::ptr::null_mut(), dumb.size as usize, 3, 1, file.as_raw_fd(), map.offset as i64) };
            if p as isize == -1 {
                return Err(io::Error::last_os_error());
            }
            let mut s = Screen { file, width: w as usize, height: h as usize, pitch: dumb.pitch as usize, fb_id: fb.fb_id, mode, connector: c, crtc, pixels: p, size: dumb.size as usize };
            s.pixels_mut().fill(0);
            let mut conn = [c];
            let mut set = Crtc { set_connectors_ptr: conn.as_mut_ptr() as u64, count_connectors: 1, crtc_id: crtc, fb_id: s.fb_id, mode_valid: 1, mode, ..Default::default() };
            call(&s.file, SETCRTC, &mut set)?;
            return Ok(s);
        }
        Err(io::Error::new(io::ErrorKind::NotFound, "no connected screen with a mode and a CRTC"))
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
        match call(&self.file, DIRTYFB, &mut d) {
            Err(e) if e.raw_os_error() == Some(38) => Ok(()),
            r => r,
        }
    }

    /// Tells the driver one rectangle changed (x, y, width, height).
    pub fn flush_rect(&self, x: u16, y: u16, w: u16, h: u16) -> io::Result<()> {
        // struct drm_clip_rect: x1, y1, x2, y2 (u16)
        let mut clip = [x, y, x.saturating_add(w), y.saturating_add(h)];
        let mut d = FbDirty { fb_id: self.fb_id, num_clips: 1, clips_ptr: clip.as_mut_ptr() as u64, ..Default::default() };
        match call(&self.file, DIRTYFB, &mut d) {
            Err(e) if e.raw_os_error() == Some(38) => Ok(()),
            r => r,
        }
    }
}
