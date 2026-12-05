//! /dev/input/event* as the kernel's evdev interface gives them (linux/input.h): each read is
//! whole `input_event`s of 24 bytes on 64-bit (a timeval, type, code, value); EVIOCGBIT says what a
//! device can do, EVIOCGABS the range of an absolute axis, EVIOCGRAB keeps its events from the
//! text console.

use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::{AsRawFd, RawFd};

extern "C" {
    fn ioctl(fd: i32, req: u64, arg: *mut u8) -> i32;
}

pub const EV_SYN: u16 = 0;
pub const EV_KEY: u16 = 1;
pub const EV_REL: u16 = 2;
pub const EV_ABS: u16 = 3;
pub const REL_X: u16 = 0;
pub const REL_Y: u16 = 1;
pub const REL_WHEEL: u16 = 8;
pub const ABS_X: u16 = 0;
pub const ABS_Y: u16 = 1;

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

/// One event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Event {
    pub kind: u16,
    pub code: u16,
    pub value: i32,
}

/// Events from the bytes of a read (whole 24-byte records).
pub fn parse(bytes: &[u8]) -> Vec<Event> {
    bytes
        .chunks_exact(24)
        .map(|r| Event { kind: u16::from_ne_bytes([r[16], r[17]]), code: u16::from_ne_bytes([r[18], r[19]]), value: i32::from_ne_bytes([r[20], r[21], r[22], r[23]]) })
        .collect()
}

/// What kind of device it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Keyboard,
    /// A mouse that moves by steps.
    Mouse,
    /// A pointer that says where it is (VirtualBox's mouse integration, touch screens, tablets),
    /// with each axis's range.
    Absolute { x: (i32, i32), y: (i32, i32) },
    /// A laptop's touchpad (INPUT_PROP_POINTER and BTN_TOOL_FINGER): its finger moves the pointer
    /// by how far it goes, not to where it is ([`crate::touchpad`]).
    Touchpad { x: (i32, i32), y: (i32, i32) },
    Other,
}

pub struct Device {
    file: std::fs::File,
    pub path: String,
    pub name: String,
    pub kind: Kind,
    /// A touchpad's state (taps, fingers), for Kind::Touchpad.
    pub pad: crate::touchpad::Touchpad,
}

fn bit(bits: &[u8], n: usize) -> bool {
    bits.get(n / 8).is_some_and(|b| b & (1 << (n % 8)) != 0)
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
        let kind = if bit(&ev, EV_ABS as usize) && bit(&keys, crate::touchpad::BTN_TOOL_FINGER as usize) && bit(&props, 0) && !bit(&props, 1) {
            Kind::Touchpad { x: range(ABS_X as u64), y: range(ABS_Y as u64) }
        } else if bit(&ev, EV_ABS as usize) && bit(&keys, crate::BTN_LEFT as usize) {
            Kind::Absolute { x: range(ABS_X as u64), y: range(ABS_Y as u64) }
        } else if bit(&ev, EV_REL as usize) && bit(&keys, crate::BTN_LEFT as usize) {
            Kind::Mouse
        } else if bit(&ev, EV_KEY as usize) && bit(&keys, 30) && bit(&keys, 57) {
            Kind::Keyboard
        } else {
            Kind::Other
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

    pub fn fd(&self) -> RawFd {
        self.file.as_raw_fd()
    }

    /// The events waiting (none when nothing is waiting). Err: the device is gone.
    pub fn events(&mut self) -> io::Result<Vec<Event>> {
        let mut out = Vec::new();
        let mut buf = [0u8; 24 * 64];
        loop {
            match self.file.read(&mut buf) {
                Ok(0) => return Err(io::Error::other("gone")),
                Ok(n) => out.extend(parse(&buf[..n])),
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
