//! The kernel's input devices, to see what the pretend devices typed: /proc/bus/input/devices
//! read (the kernel's own text: blocks of "X: key=value" lines), and on Linux an event node
//! opened, grabbed (EVIOCGRAB, so the keys go nowhere else) and read as struct input_event.

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InputDevice {
    pub name: String,
    pub uniq: String,
    pub phys: String,
    /// "eventN", from the Handlers line.
    pub event: Option<String>,
}

/// Every device in /proc/bus/input/devices.
pub fn parse_devices(text: &str) -> Vec<InputDevice> {
    let mut v = Vec::new();
    let mut cur = InputDevice::default();
    let mut any = false;
    for line in text.lines().chain(std::iter::once("")) {
        let line = line.trim_end();
        if line.is_empty() {
            if any {
                v.push(std::mem::take(&mut cur));
                any = false;
            }
            continue;
        }
        any = true;
        let Some((tag, rest)) = line.split_once(": ") else { continue };
        let val = |k: &str| rest.strip_prefix(k).map(|s| s.trim_matches('"').to_string());
        match tag {
            "N" => cur.name = val("Name=").unwrap_or_default(),
            "U" => cur.uniq = val("Uniq=").unwrap_or_default(),
            "P" => cur.phys = val("Phys=").unwrap_or_default(),
            "H" => cur.event = val("Handlers=").and_then(|h| h.split_whitespace().find(|w| w.starts_with("event")).map(String::from)),
            _ => {}
        }
    }
    v
}

/// The device whose Uniq is `addr` (the kernel's HIDP writes the remote's address there, in
/// lower case), else the last whose name contains `name`.
pub fn find<'a>(devs: &'a [InputDevice], addr: &str, name: &str) -> Option<&'a InputDevice> {
    devs.iter().rev().find(|d| d.event.is_some() && d.uniq.eq_ignore_ascii_case(addr)).or_else(|| devs.iter().rev().find(|d| d.event.is_some() && !name.is_empty() && d.name.contains(name)))
}

/// Event types and codes (linux/input-event-codes.h).
pub const EV_SYN: u16 = 0;
pub const EV_KEY: u16 = 1;
pub const EV_REL: u16 = 2;
pub const REL_X: u16 = 0;
pub const REL_Y: u16 = 1;
pub const BTN_LEFT: u16 = 0x110;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputEvent {
    pub kind: u16,
    pub code: u16,
    pub value: i32,
}

/// struct input_event: struct timeval (two longs), type, code, value.
pub fn event_size() -> usize {
    2 * std::mem::size_of::<usize>() + 8
}

pub fn parse_event(b: &[u8]) -> Option<InputEvent> {
    let t = 2 * std::mem::size_of::<usize>();
    let b = b.get(t..t + 8)?;
    Some(InputEvent { kind: u16::from_ne_bytes([b[0], b[1]]), code: u16::from_ne_bytes([b[2], b[3]]), value: i32::from_ne_bytes([b[4], b[5], b[6], b[7]]) })
}

#[cfg(unix)]
pub mod linux {
    use super::*;
    use std::fs::File;
    use std::io::{self, Read};
    use std::os::unix::io::AsRawFd;

    extern "C" {
        fn ioctl(fd: i32, req: u64, arg: *const i32) -> i32;
    }
    /// EVIOCGRAB = _IOW('E', 0x90, int).
    const EVIOCGRAB: u64 = 0x4004_4590;
    const O_NONBLOCK: i32 = 0o4000;

    pub struct Reader {
        file: File,
        pub grabbed: Result<(), String>,
        buf: Vec<u8>,
    }

    impl Reader {
        pub fn open(path: &str) -> io::Result<Reader> {
            use std::os::unix::fs::OpenOptionsExt;
            let file = std::fs::OpenOptions::new().read(true).custom_flags(O_NONBLOCK).open(path)?;
            let one = 1i32;
            // SAFETY: EVIOCGRAB reads one int.
            let r = unsafe { ioctl(file.as_raw_fd(), EVIOCGRAB, &one) };
            let grabbed = if r < 0 { Err(io::Error::last_os_error().to_string()) } else { Ok(()) };
            Ok(Reader { file, grabbed, buf: Vec::new() })
        }

        /// The events waiting now.
        pub fn read(&mut self) -> Vec<InputEvent> {
            let mut tmp = [0u8; 4096];
            loop {
                match self.file.read(&mut tmp) {
                    Ok(0) => break,
                    Ok(n) => self.buf.extend_from_slice(&tmp[..n]),
                    Err(_) => break,
                }
            }
            let sz = event_size();
            let whole = self.buf.len() / sz * sz;
            let v = self.buf[..whole].chunks(sz).filter_map(parse_event).collect();
            self.buf.drain(..whole);
            v
        }
    }
}
