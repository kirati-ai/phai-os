//! /dev/input/event* as the kernel's evdev interface gives them (linux/input.h): each read is
//! whole `input_event`s of 24 bytes on 64-bit (a timeval, type, code, value); EVIOCGBIT says what a
//! device can do, EVIOCGABS the range of an absolute axis, EVIOCGRAB keeps its events from the
//! text console.

pub use crate::events::*;
use crate::events::bit;
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::{AsRawFd, RawFd};

extern "C" {
    fn ioctl(fd: i32, req: u64, arg: *mut u8) -> i32;
}

const fn ioc(dir: u64, nr: u64, size: u64) -> u64 {
    (dir << 30) | (size << 16) | ((b'E' as u64) << 8) | nr
}
/// EVIOCGRAB: _IOW('E', 0x90, int).
pub const EVIOCGRAB: u64 = ioc(1, 0x90, 4);
/// EVIOCGBIT(ev, len): _IOC(_IOC_READ, 'E', 0x20 + ev, len).
pub const fn eviocgbit(ev: u64, len: u64) -> u64 {
    ioc(2, 0x20 + ev, len)
}
/// EVIOCGABS(abs): _IOR('E', 0x40 + abs, struct input_absinfo) (6 x 4 bytes).
pub const fn eviocgabs(abs: u64) -> u64 {
    ioc(2, 0x40 + abs, 24)
}

pub struct Device {
    file: std::fs::File,
    pub path: String,
    pub name: String,
    pub kind: Kind,
    /// A touchpad's state (taps, fingers), for Kind::Touchpad.
    pub pad: crate::touchpad::Touchpad,
}

impl Device {
    /// Opens a device without blocking reads, finds what it is, and grabs it (only Phai's
    /// display gets its events).
    pub fn open(path: &str) -> io::Result<Device> {
        let file = std::fs::OpenOptions::new().read(true).custom_flags(0o4000 /* O_NONBLOCK */).open(path)?;
        let fd = file.as_raw_fd();
        let get = |req: u64, buf: &mut [u8]| {
            // SAFETY: the kernel writes at most the length encoded in `req`, which is buf's.
            unsafe { ioctl(fd, req, buf.as_mut_ptr()) }
        };
        let mut ev = [0u8; 4];
        get(eviocgbit(0, 4), &mut ev);
        let mut keys = [0u8; 96];
        get(eviocgbit(EV_KEY as u64, 96), &mut keys);
        let mut sw = [0u8; 4];
        if bit(&ev, EV_SW as usize) {
            get(eviocgbit(EV_SW as u64, 4), &mut sw);
        }
        let mut name = [0u8; 128];
        // EVIOCGNAME(len): _IOC(_IOC_READ, 'E', 0x06, len)
        get(ioc(2, 0x06, 128), &mut name);
        let name = String::from_utf8_lossy(&name[..name.iter().position(|&b| b == 0).unwrap_or(0)]).into_owned();
        // EVIOCGPROP(len): _IOC(_IOC_READ, 'E', 0x09, len); bit 0 INPUT_PROP_POINTER (a touchpad,
        // not a screen), bit 1 INPUT_PROP_DIRECT (a touch screen)
        let mut props = [0u8; 4];
        get(ioc(2, 0x09, 4), &mut props);
        let range = |axis: u64| {
            let mut info = [0u8; 24];
            get(eviocgabs(axis), &mut info);
            (i32::from_ne_bytes([info[4], info[5], info[6], info[7]]), i32::from_ne_bytes([info[8], info[9], info[10], info[11]]))
        };
        let kind = match kind_of(&ev, &keys, &sw, &props) {
            Kind::Touchpad { .. } => Kind::Touchpad { x: range(ABS_X as u64), y: range(ABS_Y as u64) },
            Kind::Absolute { .. } => Kind::Absolute { x: range(ABS_X as u64), y: range(ABS_Y as u64) },
            k => k,
        };
        if kind != Kind::Other {
            let mut one = 1i32.to_ne_bytes();
            // SAFETY: EVIOCGRAB reads an int.
            unsafe { ioctl(fd, EVIOCGRAB, one.as_mut_ptr()) };
        }
        let pad = match kind {
            Kind::Touchpad { x, y } => crate::touchpad::Touchpad::new(x, y),
            _ => crate::touchpad::Touchpad::default(),
        };
        Ok(Device { file, path: path.into(), name, kind, pad })
    }

    /// Where an absolute pointer is now (EVIOCGABS' value), as its axes say it. The kernel tells only of a change, so one that stands
    /// still says nothing to whoever has just opened it. None: not such a device, or it has not been moved yet (both at their least).
    pub fn at(&self) -> Option<(i32, i32)> {
        let Kind::Absolute { x, y } = self.kind else { return None };
        let now = |axis: u64| {
            let mut info = [0u8; 24];
            // SAFETY: EVIOCGABS writes a struct input_absinfo, 24 bytes, info's length.
            let r = unsafe { ioctl(self.file.as_raw_fd(), eviocgabs(axis), info.as_mut_ptr()) };
            (r >= 0).then(|| i32::from_ne_bytes([info[0], info[1], info[2], info[3]]))
        };
        let at = (now(ABS_X as u64)?, now(ABS_Y as u64)?);
        (at != (x.0, y.0)).then_some(at)
    }

    /// A lid's state now (EVIOCGSW): true closed. None: not a lid, or the kernel did not say.
    pub fn lid_closed(&self) -> Option<bool> {
        if self.kind != Kind::Lid {
            return None;
        }
        let mut sw = [0u8; 4];
        // EVIOCGSW(len): _IOC(_IOC_READ, 'E', 0x1b, len)
        // SAFETY: the kernel writes at most 4 bytes, sw's length.
        let r = unsafe { ioctl(self.file.as_raw_fd(), ioc(2, 0x1b, 4), sw.as_mut_ptr()) };
        (r >= 0).then(|| bit(&sw, SW_LID as usize))
    }

    pub fn fd(&self) -> RawFd {
        self.file.as_raw_fd()
    }

    /// The events waiting (none when nothing is waiting). Err: the device is gone.
    pub fn events(&mut self) -> io::Result<Vec<Event>> {
        Ok(self.timed()?.into_iter().map(|(_, e)| e).collect())
    }

    /// The same, each with its time: for [`in_order`], when there are several devices.
    pub fn timed(&mut self) -> io::Result<Vec<(u64, Event)>> {
        let mut out = Vec::new();
        let mut buf = [0u8; 24 * 64];
        loop {
            match self.file.read(&mut buf) {
                Ok(0) => return Err(io::Error::other("gone")),
                Ok(n) => out.extend(parse_timed(&buf[..n])),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(out),
                Err(e) => return Err(e),
            }
        }
    }
}

/// The event devices present now (`/dev/input/eventN`).
pub fn list() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir("/dev/input")
        .map(|d| d.flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| n.starts_with("event")).map(|n| format!("/dev/input/{n}")).collect())
        .unwrap_or_default();
    v.sort();
    v
}
