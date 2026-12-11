//! A virtual mouse and keyboard through uinput (Documentation/input/uinput.rst), so a test can
//! move the pointer, click and type as a person would, through the same kernel path.

use crate::evdev::{ABS_X, ABS_Y, EV_ABS, EV_KEY, EV_REL, EV_SW, EV_SYN, REL_WHEEL};
use std::io::{self, Write};
use std::os::unix::io::AsRawFd;

extern "C" {
    fn ioctl(fd: i32, req: u64, arg: *mut u8) -> i32;
}

const fn iow(nr: u64) -> u64 {
    (1 << 30) | (4 << 16) | ((b'U' as u64) << 8) | nr
}
const UI_SET_EVBIT: u64 = iow(100);
const UI_SET_KEYBIT: u64 = iow(101);
const UI_SET_RELBIT: u64 = iow(102);
const UI_SET_ABSBIT: u64 = iow(103);
const UI_SET_SWBIT: u64 = iow(109);
/// UI_DEV_CREATE: _IO('U', 1).
const UI_DEV_CREATE: u64 = ((b'U' as u64) << 8) | 1;
/// The range of the virtual pointer's axes.
pub const RANGE: i32 = 32767;

pub struct Virtual {
    file: std::fs::File,
}

impl Virtual {
    /// A device with every key, three buttons, a wheel and an absolute pointer (0..RANGE each way).
    pub fn new(name: &str) -> io::Result<Virtual> {
        let file = std::fs::OpenOptions::new().write(true).open("/dev/uinput")?;
        let fd = file.as_raw_fd();
        let set = |req: u64, v: u64| {
            // SAFETY: these uinput ioctls take an int by value.
            unsafe { ioctl(fd, req, v as *mut u8) }
        };
        set(UI_SET_EVBIT, EV_KEY as u64);
        set(UI_SET_EVBIT, EV_ABS as u64);
        set(UI_SET_EVBIT, EV_REL as u64);
        set(UI_SET_RELBIT, REL_WHEEL as u64);
        for k in 1..128 {
            set(UI_SET_KEYBIT, k);
        }
        for b in [crate::BTN_LEFT, crate::BTN_RIGHT, crate::BTN_MIDDLE] {
            set(UI_SET_KEYBIT, b as u64);
        }
        set(UI_SET_ABSBIT, ABS_X as u64);
        set(UI_SET_ABSBIT, ABS_Y as u64);
        // struct uinput_user_dev: name[80], id (4 x u16), ff_effects_max, absmax[64], absmin[64],
        // absfuzz[64], absflat[64]
        let mut dev = vec![0u8; 80 + 8 + 4 + 64 * 4 * 4];
        dev[..name.len().min(79)].copy_from_slice(&name.as_bytes()[..name.len().min(79)]);
        dev[80..82].copy_from_slice(&6u16.to_ne_bytes()); // BUS_VIRTUAL
        let absmax = 92;
        for axis in [ABS_X, ABS_Y] {
            dev[absmax + axis as usize * 4..absmax + axis as usize * 4 + 4].copy_from_slice(&RANGE.to_ne_bytes());
        }
        let mut v = Virtual { file };
        v.file.write_all(&dev)?;
        // SAFETY: UI_DEV_CREATE takes no argument.
        if unsafe { ioctl(fd, UI_DEV_CREATE, std::ptr::null_mut()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(v)
    }

    /// A lid switch alone (EV_SW with SW_LID), as a laptop's ACPI "Lid Switch" is: a test closes
    /// and opens it with [`Virtual::switch`].
    pub fn lid(name: &str) -> io::Result<Virtual> {
        let file = std::fs::OpenOptions::new().write(true).open("/dev/uinput")?;
        let fd = file.as_raw_fd();
        // SAFETY: these uinput ioctls take an int by value.
        unsafe {
            ioctl(fd, UI_SET_EVBIT, EV_SW as u64 as *mut u8);
            ioctl(fd, UI_SET_SWBIT, crate::evdev::SW_LID as u64 as *mut u8);
        }
        let mut dev = vec![0u8; 80 + 8 + 4 + 64 * 4 * 4];
        dev[..name.len().min(79)].copy_from_slice(&name.as_bytes()[..name.len().min(79)]);
        dev[80..82].copy_from_slice(&6u16.to_ne_bytes()); // BUS_VIRTUAL
        let mut v = Virtual { file };
        v.file.write_all(&dev)?;
        // SAFETY: UI_DEV_CREATE takes no argument.
        if unsafe { ioctl(fd, UI_DEV_CREATE, std::ptr::null_mut()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(v)
    }

    /// A switch set (the lid: 1 closed, 0 open).
    pub fn switch(&mut self, code: u16, on: bool) -> io::Result<()> {
        self.put(EV_SW, code, on as i32)?;
        self.sync()
    }

    fn put(&mut self, kind: u16, code: u16, value: i32) -> io::Result<()> {
        let mut e = [0u8; 24];
        e[16..18].copy_from_slice(&kind.to_ne_bytes());
        e[18..20].copy_from_slice(&code.to_ne_bytes());
        e[20..24].copy_from_slice(&value.to_ne_bytes());
        self.file.write_all(&e)
    }

    fn sync(&mut self) -> io::Result<()> {
        self.put(EV_SYN, 0, 0)
    }

    /// Moves the pointer to (x, y) of a `w` x `h` screen.
    pub fn move_to(&mut self, x: i32, y: i32, w: i32, h: i32) -> io::Result<()> {
        self.put(EV_ABS, ABS_X, x * RANGE / (w - 1).max(1))?;
        self.put(EV_ABS, ABS_Y, y * RANGE / (h - 1).max(1))?;
        self.sync()
    }

    pub fn key(&mut self, code: u16, down: bool) -> io::Result<()> {
        self.put(EV_KEY, code, down as i32)?;
        self.sync()
    }

    /// The wheel turned `clicks` notches: up (away from the person) when positive.
    pub fn wheel(&mut self, clicks: i32) -> io::Result<()> {
        self.put(EV_REL, REL_WHEEL, clicks)?;
        self.sync()
    }

    pub fn tap(&mut self, code: u16) -> io::Result<()> {
        self.key(code, true)?;
        self.key(code, false)
    }
}
