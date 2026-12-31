//! The sound cards' own mixers, set so that sound is heard: what `alsactl init` does, Phai's own,
//! from the kernel's ALSA control interface (include/uapi/sound/asound.h: SNDRV_CTL_IOCTL_ELEM_LIST,
//! ELEM_INFO, ELEM_READ, ELEM_WRITE, TLV_READ; include/uapi/sound/tlv.h for the dB tables).
//!
//! Why: a card starts muted at volume 0 (HDA codecs, USB sound...). Distributions unmute it with
//! alsa-utils at boot or let WirePlumber's ALSA card profiles do it, through udev; Phai runs neither
//! (mdev, and PipeWire's sinks written by `sound::pipewire_cards`), so before this nothing was ever
//! heard (found 2026-12-11 on QEMU: เพลงไผ่ played into a card whose Master was `[0x80 0x80]`).
//!
//! What it does, at each start of a session and before the shutdown sound of a machine nobody signed in to (phai-display, as root): every playback switch on, every
//! playback volume at 0 dB (from the control's dB table; the highest step below or at 0 dB), or at its
//! top when the control has no table. Never a capture, boost, beep or loopback control (a microphone
//! turned up by itself, or feedback). The volume people move is PipeWire's (the menu bar's, wpctl).

#[cfg(unix)]
use std::sync::atomic::{AtomicBool, Ordering};

/// The control element's name and kind, as the kernel gives them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Control {
    pub numid: u32,
    pub name: String,
    /// SNDRV_CTL_ELEM_TYPE_*: 1 boolean, 2 integer.
    pub kind: i32,
    pub count: u32,
    pub min: i64,
    pub max: i64,
    pub writable: bool,
}

pub const TYPE_BOOLEAN: i32 = 1;
pub const TYPE_INTEGER: i32 = 2;

/// What this control is set to: `None` leaves it alone.
pub fn wanted(c: &Control, db: Option<&Db>) -> Option<i64> {
    if !c.writable || c.count == 0 || c.count > 8 || !playback(&c.name) {
        return None;
    }
    match c.kind {
        TYPE_BOOLEAN if c.name.ends_with(" Switch") => Some(1),
        TYPE_INTEGER if c.name.ends_with(" Volume") && c.max > c.min => {
            Some(match db.and_then(|d| d.step_at_zero(c.min, c.max)) {
                Some(v) => v,
                None => c.max,
            })
        }
        _ => None,
    }
}

/// A playback control people hear through (Master, PCM, Speaker, Headphone, Front, Line Out...):
/// "... Playback Switch|Volume", not a capture's, a boost, the beep or a loopback.
pub fn playback(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    if !(n.ends_with(" playback switch") || n.ends_with(" playback volume")) {
        return false;
    }
    const NOT: [&str; 8] = ["capture", "boost", "beep", "loopback", "mic", "line in", "cd ", "aux"];
    // "Phone" is an old card's telephone input; "Headphone" is an output
    !NOT.iter().any(|w| n.contains(w)) && !n.starts_with("phone ")
}

/// A control's dB table (tlv.h), enough to find 0 dB.
#[derive(Debug, Clone, PartialEq)]
pub enum Db {
    /// SNDRV_CTL_TLVT_DB_SCALE: the lowest step's dB and each step's, in 1/100 dB.
    Scale { min: i32, step: i32 },
    /// SNDRV_CTL_TLVT_DB_MINMAX(_MUTE) and DB_LINEAR: the dB at the lowest and highest step.
    MinMax { min: i32, max: i32 },
    /// SNDRV_CTL_TLVT_DB_RANGE: pieces, each for steps `from..=to`.
    Range(Vec<(i64, i64, Db)>),
}

impl Db {
    /// Reads a TLV as the kernel gives it (u32 words in the machine's order: type, length in
    /// bytes, data), through a container (type 0) when there is one.
    pub fn parse(words: &[u32]) -> Option<Db> {
        Self::one(words, 0).map(|(d, _)| d)
    }

    fn one(w: &[u32], depth: u32) -> Option<(Db, usize)> {
        if depth > 4 || w.len() < 2 {
            return None;
        }
        let (kind, bytes) = (w[0], w[1] as usize);
        if bytes % 4 != 0 || bytes / 4 > w.len() - 2 {
            return None;
        }
        let data = &w[2..2 + bytes / 4];
        let used = 2 + bytes / 4;
        let d = match kind {
            // a container: the first dB table in it
            0 => {
                let mut at = 0;
                loop {
                    if at >= data.len() {
                        return None;
                    }
                    if let Some((d, _)) = Self::one(&data[at..], depth + 1) {
                        break d;
                    }
                    let skip = 2 + data.get(at + 1).copied().unwrap_or(u32::MAX) as usize / 4;
                    at = at.checked_add(skip)?;
                }
            }
            1 if data.len() >= 2 => Db::Scale { min: data[0] as i32, step: (data[1] & 0xffff) as i32 },
            2 | 4 | 5 if data.len() >= 2 => Db::MinMax { min: data[0] as i32, max: data[1] as i32 },
            3 => {
                let mut parts = Vec::new();
                let mut at = 0;
                while at + 4 <= data.len() && parts.len() < 32 {
                    let (from, to) = (data[at] as i64, data[at + 1] as i64);
                    let (d, n) = Self::one(&data[at + 2..], depth + 1)?;
                    parts.push((from, to, d));
                    at += 2 + n;
                }
                if parts.is_empty() {
                    return None;
                }
                Db::Range(parts)
            }
            _ => return None,
        };
        Some((d, used))
    }

    /// The highest step at or below 0 dB, between `lo` and `hi`; None if the table says nothing.
    pub fn step_at_zero(&self, lo: i64, hi: i64) -> Option<i64> {
        let mut best = None;
        for v in lo..=hi.min(lo + 4096) {
            if let Some(db) = self.db_at(v, lo, hi) {
                if db <= 0 {
                    best = Some(v);
                }
            }
        }
        best
    }

    /// The dB (1/100) at step `v` of a control going `lo..=hi`.
    fn db_at(&self, v: i64, lo: i64, hi: i64) -> Option<i64> {
        match self {
            Db::Scale { min, step } => Some(*min as i64 + (v - lo) * *step as i64),
            Db::MinMax { min, max } => {
                if hi <= lo {
                    return None;
                }
                Some(*min as i64 + (*max as i64 - *min as i64) * (v - lo) / (hi - lo))
            }
            Db::Range(parts) => parts.iter().find(|(f, t, _)| (*f..=*t).contains(&v)).and_then(|(f, t, d)| d.db_at(v, *f, *t)),
        }
    }
}

/// The kernel's ioctl numbers and structures (asound.h), for 64-bit machines (x86_64, aarch64).
pub mod abi {
    const fn iowr(nr: u64, size: u64) -> u64 {
        (3 << 30) | (size << 16) | ((b'U' as u64) << 8) | nr
    }
    /// struct snd_ctl_elem_id: numid, iface, device, subdevice, name[44], index.
    pub const ID: usize = 64;
    /// struct snd_ctl_elem_list: offset, space, used, count, pids (a pointer), reserved[50].
    pub const LIST: usize = 80;
    /// struct snd_ctl_elem_info: id, type, access, count, owner, value union (128), reserved[64].
    pub const INFO: usize = 272;
    /// struct snd_ctl_elem_value: id, indirect, value union (1024, at 72), tstamp, reserved.
    pub const VALUE: usize = 1224;
    pub const ELEM_LIST: u64 = iowr(0x10, LIST as u64);
    pub const ELEM_INFO: u64 = iowr(0x11, INFO as u64);
    pub const ELEM_READ: u64 = iowr(0x12, VALUE as u64);
    pub const ELEM_WRITE: u64 = iowr(0x13, VALUE as u64);
    /// struct snd_ctl_tlv: numid, length, then the table.
    pub const TLV_READ: u64 = iowr(0x1a, 8);
    pub const IFACE_MIXER: u32 = 2;
    pub const ACCESS_WRITE: u32 = 2;
    pub const ACCESS_TLV_READ: u32 = 0x10;
    /// Where a value's numbers start in snd_ctl_elem_value (`long value[128]`).
    pub const VALUES_AT: usize = 72;

    /// The control from an ELEM_INFO answer.
    pub fn control(b: &[u8; INFO]) -> super::Control {
        let u = |at: usize| u32::from_ne_bytes(b[at..at + 4].try_into().unwrap());
        let l = |at: usize| i64::from_ne_bytes(b[at..at + 8].try_into().unwrap());
        let name = &b[16..60];
        let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
        super::Control {
            numid: u(0),
            name: String::from_utf8_lossy(&name[..end]).into_owned(),
            kind: u(64) as i32,
            count: u(72),
            min: l(80),
            max: l(88),
            writable: u(68) & ACCESS_WRITE != 0,
        }
    }
}

/// The cards were set since this program started (each sign-in sets them).
#[cfg(unix)]
static SET: AtomicBool = AtomicBool::new(false);

/// [`init_cards`] unless they were set already: for a sound from the login page before anybody signed in, when the kernel's
/// silent start still holds (2026-12-22: the shutdown sound was played to nobody). After a sign-in the volume and the mute
/// are what that person left, and stay.
#[cfg(unix)]
pub fn init_once() -> Vec<String> {
    if SET.load(Ordering::Relaxed) { Vec::new() } else { init_cards() }
}

/// Sets every card's mixer (`/dev/snd/controlC0`..): what was set, as "card: name = value" lines,
/// for the log. A card that cannot be opened or a control the kernel refuses is skipped.
#[cfg(unix)]
pub fn init_cards() -> Vec<String> {
    SET.store(true, Ordering::Relaxed);
    let mut said = Vec::new();
    for card in 0..32 {
        let path = format!("/dev/snd/controlC{card}");
        if !std::path::Path::new(&path).exists() {
            continue;
        }
        match init_card(&path) {
            Ok(lines) => said.extend(lines.into_iter().map(|l| format!("card {card}: {l}"))),
            Err(e) => said.push(format!("card {card}: {e}")),
        }
    }
    said
}

#[cfg(unix)]
fn init_card(path: &str) -> Result<Vec<String>, String> {
    use std::os::fd::AsRawFd;
    extern "C" {
        fn ioctl(fd: i32, req: u64, ...) -> i32;
    }
    let f = std::fs::OpenOptions::new().read(true).write(true).open(path).map_err(|e| e.to_string())?;
    let fd = f.as_raw_fd();
    // how many controls, then their ids
    let mut list = [0u8; abi::LIST];
    // SAFETY: ELEM_LIST with space 0 only fills `count`; the buffer is the struct's size
    if unsafe { ioctl(fd, abi::ELEM_LIST, list.as_mut_ptr()) } < 0 {
        return Err("ELEM_LIST".into());
    }
    let count = u32::from_ne_bytes(list[12..16].try_into().unwrap()).min(1024);
    let mut ids = vec![0u8; abi::ID * count as usize];
    list[4..8].copy_from_slice(&count.to_ne_bytes());
    list[16..24].copy_from_slice(&(ids.as_mut_ptr() as u64).to_ne_bytes());
    // SAFETY: `pids` points at room for `space` ids, which outlives the call
    if count > 0 && unsafe { ioctl(fd, abi::ELEM_LIST, list.as_mut_ptr()) } < 0 {
        return Err("ELEM_LIST".into());
    }
    let used = u32::from_ne_bytes(list[8..12].try_into().unwrap()).min(count) as usize;
    let mut out = Vec::new();
    for id in ids.chunks(abi::ID).take(used) {
        if u32::from_ne_bytes(id[4..8].try_into().unwrap()) != abi::IFACE_MIXER {
            continue;
        }
        let mut info = [0u8; abi::INFO];
        info[..abi::ID].copy_from_slice(id);
        // SAFETY: ELEM_INFO reads the id and fills the struct, the buffer is its size
        if unsafe { ioctl(fd, abi::ELEM_INFO, info.as_mut_ptr()) } < 0 {
            continue;
        }
        let c = abi::control(&info);
        let access = u32::from_ne_bytes(info[68..72].try_into().unwrap());
        let db = if access & abi::ACCESS_TLV_READ != 0 {
            let mut t = vec![0u32; 2 + 256];
            t[0] = c.numid;
            t[1] = 256 * 4;
            // SAFETY: snd_ctl_tlv with `length` bytes of room after its two words
            if unsafe { ioctl(fd, abi::TLV_READ, t.as_mut_ptr()) } == 0 {
                let len = (t[1] as usize / 4).min(256);
                Db::parse(&t[2..2 + len])
            } else {
                None
            }
        } else {
            None
        };
        let Some(v) = wanted(&c, db.as_ref()) else { continue };
        let mut val = vec![0u8; abi::VALUE];
        val[..abi::ID].copy_from_slice(id);
        // SAFETY: ELEM_READ fills a snd_ctl_elem_value, the buffer is its size
        if unsafe { ioctl(fd, abi::ELEM_READ, val.as_mut_ptr()) } < 0 {
            continue;
        }
        let at = |i: usize| abi::VALUES_AT + 8 * i;
        let was: Vec<i64> = (0..c.count as usize).map(|i| i64::from_ne_bytes(val[at(i)..at(i) + 8].try_into().unwrap())).collect();
        if was.iter().all(|w| *w == v) {
            continue;
        }
        for i in 0..c.count as usize {
            val[at(i)..at(i) + 8].copy_from_slice(&v.to_ne_bytes());
        }
        // SAFETY: as ELEM_READ, the id and the values set
        if unsafe { ioctl(fd, abi::ELEM_WRITE, val.as_mut_ptr()) } < 0 {
            out.push(format!("{} refused", c.name));
            continue;
        }
        out.push(format!("{} {:?} -> {v}", c.name, was));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctl(name: &str, kind: i32, min: i64, max: i64) -> Control {
        Control { numid: 1, name: name.into(), kind, count: 2, min, max, writable: true }
    }

    #[test]
    fn the_ioctl_numbers_are_the_kernels() {
        // as alsa-lib and strace show them on x86_64 (asound.h's _IOWR('U', ...))
        assert_eq!(abi::ELEM_LIST, 0xC050_5510);
        assert_eq!(abi::ELEM_INFO, 0xC110_5511);
        assert_eq!(abi::ELEM_READ, 0xC4C8_5512);
        assert_eq!(abi::ELEM_WRITE, 0xC4C8_5513);
        assert_eq!(abi::TLV_READ, 0xC008_551A);
    }

    #[test]
    fn an_info_answer_read() {
        let mut b = [0u8; abi::INFO];
        b[0..4].copy_from_slice(&7u32.to_ne_bytes());
        b[4..8].copy_from_slice(&2u32.to_ne_bytes());
        b[16..16 + 22].copy_from_slice(b"Master Playback Volume");
        b[64..68].copy_from_slice(&2i32.to_ne_bytes());
        b[68..72].copy_from_slice(&(1u32 | 2 | 0x10).to_ne_bytes());
        b[72..76].copy_from_slice(&2u32.to_ne_bytes());
        b[80..88].copy_from_slice(&0i64.to_ne_bytes());
        b[88..96].copy_from_slice(&74i64.to_ne_bytes());
        let c = abi::control(&b);
        assert_eq!(c, Control { numid: 7, name: "Master Playback Volume".into(), kind: 2, count: 2, min: 0, max: 74, writable: true });
    }

    #[test]
    fn which_controls_are_set() {
        assert!(playback("Master Playback Switch"));
        assert!(playback("Headphone Playback Volume"));
        assert!(playback("Speaker Playback Switch"));
        assert!(playback("PCM Playback Volume"));
        for no in ["Phone Playback Volume", "Capture Switch", "Mic Playback Volume", "Mic Boost Volume", "Beep Playback Switch", "Loopback Mixing", "Line In Playback Switch", "Front Mic Playback Volume", "Auto-Mute Mode"] {
            assert!(!playback(no), "{no}");
        }
        let sw = ctl("Master Playback Switch", TYPE_BOOLEAN, 0, 1);
        assert_eq!(wanted(&sw, None), Some(1));
        // QEMU's HDA codec: 0..74 in 0.75 dB steps from -55.5 dB: 74 is 0 dB
        let vol = ctl("Master Playback Volume", TYPE_INTEGER, 0, 74);
        assert_eq!(wanted(&vol, Some(&Db::Scale { min: -5550, step: 75 })), Some(74));
        // a PCM with gain above 0 dB: stops at 0 dB, never the top
        let pcm = ctl("PCM Playback Volume", TYPE_INTEGER, 0, 255);
        assert_eq!(wanted(&pcm, Some(&Db::Scale { min: -5100, step: 25 })), Some(204));
        // no table: the top
        assert_eq!(wanted(&vol, None), Some(74));
        // read-only, empty or odd controls left alone
        assert_eq!(wanted(&Control { writable: false, ..sw.clone() }, None), None);
        assert_eq!(wanted(&Control { count: 0, ..sw.clone() }, None), None);
        assert_eq!(wanted(&ctl("Master Playback Volume", TYPE_INTEGER, 5, 5), None), None);
        assert_eq!(wanted(&ctl("Master Playback Switch", 3, 0, 1), None), None);
    }

    #[test]
    fn db_tables_read() {
        // DB_SCALE in a container, as HDA codecs give it
        let t = [0u32, 16, 1, 8, (-5550i32) as u32, 75];
        assert_eq!(Db::parse(&t), Some(Db::Scale { min: -5550, step: 75 }));
        // DB_MINMAX_MUTE: -40 dB .. +6 dB over 0..46: 0 dB at 40
        let t = [5u32, 8, (-4000i32) as u32, 600];
        let d = Db::parse(&t).unwrap();
        assert_eq!(d.step_at_zero(0, 46), Some(40));
        // DB_RANGE: 0..=10 from -60 dB in 3 dB steps, 11..=40 from -29 dB in 1 dB steps (0 dB at 40)
        let t = [3u32, 48, 0, 10, 1, 8, (-6000i32) as u32, 300, 11, 40, 1, 8, (-2900i32) as u32, 100];
        let d = Db::parse(&t).unwrap();
        assert_eq!(d.step_at_zero(0, 40), Some(40));
        // a table entirely above 0 dB: nothing (then the control is not raised by dB)
        let t = [1u32, 8, 100, 50];
        assert_eq!(Db::parse(&t).unwrap().step_at_zero(0, 10), None);
    }

    #[test]
    fn broken_tables_are_nothing() {
        assert_eq!(Db::parse(&[]), None);
        assert_eq!(Db::parse(&[1]), None);
        assert_eq!(Db::parse(&[1, 400, 0, 0]), None, "longer than given");
        assert_eq!(Db::parse(&[1, 6, 0, 0]), None, "not whole words");
        assert_eq!(Db::parse(&[9, 8, 0, 0]), None, "unknown kind");
        assert_eq!(Db::parse(&[0, 8, 9, 0]), None, "a container with nothing known");
        assert_eq!(Db::parse(&[3, 8, 0, 10]), None, "a range with no piece");
        // containers in containers, deeper than any card's
        let mut t = vec![1u32, 8, 0, 1];
        for _ in 0..8 {
            let n = t.len() as u32 * 4;
            t.splice(0..0, [0u32, n]);
        }
        assert_eq!(Db::parse(&t), None);
        // random words never panic
        let mut x = 12345u32;
        for _ in 0..2000 {
            let w: Vec<u32> = (0..(x % 12) as usize)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 17;
                    x ^= x << 5;
                    x % 70
                })
                .collect();
            if let Some(d) = Db::parse(&w) {
                let _ = d.step_at_zero(0, 100);
            }
        }
    }
}
