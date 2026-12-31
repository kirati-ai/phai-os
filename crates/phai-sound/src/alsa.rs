//! The sound card itself, through the kernel's ALSA PCM interface (include/uapi/sound/asound.h):
//! /dev/snd/pcmC<card>D<device>p opened, its hardware parameters refined and set with
//! SNDRV_PCM_IOCTL_HW_REFINE and HW_PARAMS (interleaved read-write access, 16-bit samples, two
//! channels, the song's rate or the nearest the card has, a buffer of about a fifth of a second),
//! PREPARE, then frames written with WRITEI_FRAMES (opened without blocking: a full buffer is
//! waited for in small sleeps, a busy card is said at once).
//! An underrun (EPIPE) or a card back from the machine's sleep (ESTRPIPE) is prepared again and
//! the write goes on. Held with PAUSE, or DROP where the card cannot pause. No alsa-lib.
//!
//! What each ioctl takes ([`Arg`]): HW_REFINE, HW_PARAMS, DELAY and WRITEI_FRAMES the address of
//! their struct; PREPARE and DROP nothing; PAUSE the number itself (1 hold, 0 go on), although its
//! request number carries an int's size: an address there always reads as "hold".
//!
//! [`Card`] is for a program that plays alone, on a machine with no sound server. [`Out`] and [`In`] are for the
//! sound server (phai-mixer), which never waits on a card: it writes what the card has room for and reads what came.

#[cfg(target_os = "linux")]
pub use linux::{Card, In, Out};

#[cfg(not(target_os = "linux"))]
pub struct Card;

#[cfg(not(target_os = "linux"))]
impl Card {
    pub fn open(_rate: u32) -> Result<Card, String> {
        Err("เล่นเสียงได้บน Phai Desktop (ที่นี่ไม่มีการ์ดเสียงของ Linux)".into())
    }
}

#[cfg(not(target_os = "linux"))]
impl super::Sink for Card {
    fn rate(&self) -> u32 {
        0
    }
    fn write(&mut self, _: &[f32]) -> Result<(), String> {
        Err(String::new())
    }
    fn pause(&mut self, _: bool) {}
    fn flush(&mut self) {}
    fn delay(&self) -> f64 {
        0.0
    }
    fn name(&self) -> String {
        String::new()
    }
}

/// asound.h's numbers and the layout of struct snd_pcm_hw_params on a 64-bit machine (x86_64
/// and aarch64 alike): checked by the tests below, used by the Linux code.
pub mod abi {
    const fn ioc(dir: u64, nr: u64, size: u64) -> u64 {
        (dir << 30) | (size << 16) | ((b'A' as u64) << 8) | nr
    }
    /// sizeof(struct snd_pcm_hw_params).
    pub const HW_PARAMS_SIZE: usize = 608;
    /// _IOWR('A', 0x10, struct snd_pcm_hw_params).
    pub const HW_REFINE: u64 = ioc(3, 0x10, HW_PARAMS_SIZE as u64);
    /// _IOWR('A', 0x11, struct snd_pcm_hw_params).
    pub const HW_PARAMS: u64 = ioc(3, 0x11, HW_PARAMS_SIZE as u64);
    /// _IO('A', 0x40).
    pub const PREPARE: u64 = ioc(0, 0x40, 0);
    /// _IO('A', 0x43).
    pub const DROP: u64 = ioc(0, 0x43, 0);
    /// _IOW('A', 0x45, int).
    pub const PAUSE: u64 = ioc(1, 0x45, 4);
    /// _IOR('A', 0x21, snd_pcm_sframes_t).
    pub const DELAY: u64 = ioc(2, 0x21, 8);
    /// _IOW('A', 0x50, struct snd_xferi): result, buffer, frames (8 bytes each).
    pub const WRITEI_FRAMES: u64 = ioc(1, 0x50, 24);
    /// _IOR('A', 0x51, struct snd_xferi).
    pub const READI_FRAMES: u64 = ioc(2, 0x51, 24);

    /// The parameters (SNDRV_PCM_HW_PARAM_*): three masks, then intervals from 8.
    pub const ACCESS: usize = 0;
    pub const FORMAT: usize = 1;
    pub const SUBFORMAT: usize = 2;
    pub const SAMPLE_BITS: usize = 8;
    pub const FRAME_BITS: usize = 9;
    pub const CHANNELS: usize = 10;
    pub const RATE: usize = 11;
    pub const PERIOD_TIME: usize = 12;
    pub const BUFFER_TIME: usize = 16;
    pub const BUFFER_SIZE: usize = 17;
    /// SNDRV_PCM_ACCESS_RW_INTERLEAVED, SNDRV_PCM_FORMAT_S16_LE.
    pub const RW_INTERLEAVED: u32 = 3;
    pub const S16_LE: u32 = 2;

    /// Where mask `p` is: after `flags`, eight u32 each.
    pub const fn mask_at(p: usize) -> usize {
        4 + p * 32
    }
    /// Where interval `p` is: after 3 masks and 5 reserved ones, 12 bytes each (min, max, flags).
    pub const fn interval_at(p: usize) -> usize {
        4 + 8 * 32 + (p - SAMPLE_BITS) * 12
    }
    pub const RMASK_AT: usize = 4 + 8 * 32 + 21 * 12;
    pub const INFO_AT: usize = RMASK_AT + 8;

    /// Every value allowed, as alsa-lib's snd_pcm_hw_params_any begins.
    pub fn any() -> [u8; HW_PARAMS_SIZE] {
        let mut b = [0u8; HW_PARAMS_SIZE];
        for p in ACCESS..=SUBFORMAT {
            b[mask_at(p)..mask_at(p) + 32].fill(0xFF);
        }
        for p in SAMPLE_BITS..=19 {
            let at = interval_at(p);
            b[at + 4..at + 8].copy_from_slice(&u32::MAX.to_le_bytes());
        }
        b[RMASK_AT..RMASK_AT + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        b[INFO_AT..INFO_AT + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        b
    }

    /// Every parameter asked about again (rmask all, cmask none), as before each ioctl.
    pub fn ask_all(b: &mut [u8; HW_PARAMS_SIZE]) {
        b[RMASK_AT..RMASK_AT + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        b[RMASK_AT + 4..RMASK_AT + 8].fill(0);
    }

    /// Mask `p` made only `v`.
    pub fn only(b: &mut [u8; HW_PARAMS_SIZE], p: usize, v: u32) {
        let at = mask_at(p);
        b[at..at + 32].fill(0);
        b[at + (v / 8) as usize] |= 1 << (v % 8);
    }

    #[cfg(test)]
    pub fn has(b: &[u8; HW_PARAMS_SIZE], p: usize, v: u32) -> bool {
        b[mask_at(p) + (v / 8) as usize] & (1 << (v % 8)) != 0
    }

    /// Interval `p`: (min, max).
    pub fn range(b: &[u8; HW_PARAMS_SIZE], p: usize) -> (u32, u32) {
        let at = interval_at(p);
        (u32::from_le_bytes(b[at..at + 4].try_into().unwrap_or([0; 4])), u32::from_le_bytes(b[at + 4..at + 8].try_into().unwrap_or([0; 4])))
    }

    /// Interval `p` kept between `min` and `max` (flags cleared: closed ends).
    pub fn set_range(b: &mut [u8; HW_PARAMS_SIZE], p: usize, min: u32, max: u32) {
        let at = interval_at(p);
        b[at..at + 4].copy_from_slice(&min.to_le_bytes());
        b[at + 4..at + 8].copy_from_slice(&max.to_le_bytes());
        b[at + 8..at + 12].fill(0);
    }

    /// The card's playback devices in /proc/asound/pcm's lines ("00-00: id : name : playback 1 :
    /// capture 1"): (card, device, name), in order.
    pub fn outputs(pcm: &str) -> Vec<(u32, u32, String)> {
        devices(pcm, "playback")
    }

    /// The same for what records.
    pub fn inputs(pcm: &str) -> Vec<(u32, u32, String)> {
        devices(pcm, "capture")
    }

    fn devices(pcm: &str, does: &str) -> Vec<(u32, u32, String)> {
        pcm.lines()
            .filter_map(|l| {
                let f: Vec<&str> = l.split(" : ").collect();
                if !f.iter().skip(1).any(|x| x.trim().starts_with(does)) {
                    return None;
                }
                let (cd, _) = f.first()?.split_once(": ")?;
                let (c, d) = cd.split_once('-')?;
                Some((c.trim().parse().ok()?, d.trim().parse().ok()?, f.get(1).unwrap_or(&"").trim().to_string()))
            })
            .collect()
    }
}

/// What an ioctl is given.
pub enum Arg<'a> {
    Nothing,
    /// The number itself.
    Int(i32),
    /// Where a struct is, of the size the request number says.
    Mem(&'a mut [u8]),
}

impl Arg<'_> {
    /// The third argument as the kernel gets it.
    fn word(&mut self) -> usize {
        match self {
            Arg::Nothing => 0,
            Arg::Int(v) => *v as usize,
            Arg::Mem(b) => b.as_mut_ptr() as usize,
        }
    }
}

/// An open playback device: the kernel's, or a model of it in the tests.
trait Pcm {
    fn call(&self, req: u64, arg: Arg) -> std::io::Result<()>;
    /// Waits a little while the card plays.
    fn nap(&self);
}

const EPIPE: i32 = 32;
const EBADFD: i32 = 77;
const ESTRPIPE: i32 = 86;
const NAP: std::time::Duration = std::time::Duration::from_millis(4);
/// Naps with nothing taken before a card counts as stopped: 5 seconds, more than any buffer asked for.
const NAPS: u32 = 1250;

/// What came of one go at a card that is never waited for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moved {
    /// So many frames (0: it is full, or has nothing yet).
    Frames(usize),
    /// It had run dry, or the machine slept: ready again, nothing moved.
    Broken,
}

/// A device whose parameters are set.
struct Playing<P> {
    f: P,
    rate: u32,
    channels: u32,
    /// Frames its buffer holds (0: the card did not say).
    buffer: u32,
    can_pause: bool,
    held: bool,
}

impl<P: Pcm> Playing<P> {
    /// 16-bit stereo at `rate`, or the nearest the card has.
    fn new(f: P, rate: u32) -> Result<Self, String> {
        let p = Self::with(f, rate, 2)?;
        if p.channels != 2 {
            return Err("การ์ดเสียงไม่มีสองช่องเสียง".into());
        }
        Ok(p)
    }

    /// 16 bits, `channels` and `rate` or the nearest the card has.
    fn with(f: P, rate: u32, channels: u32) -> Result<Self, String> {
        use abi::*;
        // what the card can do
        let mut p = any();
        only(&mut p, ACCESS, RW_INTERLEAVED);
        only(&mut p, FORMAT, S16_LE);
        f.call(HW_REFINE, Arg::Mem(&mut p)).map_err(|e| format!("การ์ดเสียงเล่น 16 บิตแบบนี้ไม่ได้: {e}"))?;
        let (cmin, cmax) = range(&p, CHANNELS);
        let ch = channels.clamp(cmin, cmax.max(cmin)).clamp(1, 32);
        let (rmin, rmax) = range(&p, RATE);
        let r = rate.clamp(rmin, rmax.max(rmin));
        // set: then a buffer of 100-250 ms in periods of 10-50 ms (left to the card if it cannot)
        let mut want = p;
        set_range(&mut want, CHANNELS, ch, ch);
        set_range(&mut want, RATE, r, r);
        set_range(&mut want, SAMPLE_BITS, 16, 16);
        set_range(&mut want, FRAME_BITS, 16 * ch, 16 * ch);
        ask_all(&mut want);
        let mut timed = want;
        set_range(&mut timed, BUFFER_TIME, 100_000, 250_000);
        set_range(&mut timed, PERIOD_TIME, 10_000, 50_000);
        if f.call(HW_PARAMS, Arg::Mem(&mut timed)).is_err() {
            f.call(HW_PARAMS, Arg::Mem(&mut want)).map_err(|e| format!("ตั้งการ์ดเสียงไม่ได้: {e}"))?;
            timed = want;
        }
        let info = u32::from_le_bytes(timed[INFO_AT..INFO_AT + 4].try_into().unwrap_or([0; 4]));
        f.call(PREPARE, Arg::Nothing).map_err(|e| format!("การ์ดเสียงไม่พร้อม: {e}"))?;
        let (bmin, bmax) = range(&timed, BUFFER_SIZE);
        // SNDRV_PCM_INFO_PAUSE
        Ok(Playing { f, rate: r, channels: ch, buffer: if bmin == bmax { bmin } else { 0 }, can_pause: info & 0x80000 != 0, held: false })
    }

    /// One WRITEI or READI over `s` (interleaved): the frames done.
    fn transfer(&self, req: u64, s: &mut [i16]) -> std::io::Result<usize> {
        // struct snd_xferi { snd_pcm_sframes_t result; void *buf; snd_pcm_uframes_t frames; }
        let mut x = [0u8; 24];
        let frames = s.len() / self.channels as usize;
        x[8..16].copy_from_slice(&(s.as_mut_ptr() as u64).to_ne_bytes());
        x[16..24].copy_from_slice(&(frames as u64).to_ne_bytes());
        self.f.call(req, Arg::Mem(&mut x))?;
        Ok((i64::from_ne_bytes(x[0..8].try_into().unwrap_or([0; 8])).max(0) as usize).min(frames))
    }

    /// As many frames of `s` as go through now, never waiting. The card having run dry (or slept) is made ready again and
    /// said, with nothing done: the caller begins anew.
    fn some(&mut self, req: u64, s: &mut [i16]) -> std::io::Result<Moved> {
        if s.len() < self.channels as usize {
            return Ok(Moved::Frames(0));
        }
        match self.transfer(req, s) {
            Ok(n) => Ok(Moved::Frames(n)),
            Err(e) if matches!(e.raw_os_error(), Some(EPIPE | EBADFD | ESTRPIPE)) => {
                self.f.call(abi::PREPARE, Arg::Nothing)?;
                Ok(Moved::Broken)
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted) => Ok(Moved::Frames(0)),
            Err(e) => Err(e),
        }
    }

    /// Frames given and not heard yet; `None` when it is not playing (it ran dry, or nothing was given).
    fn left(&self) -> std::io::Result<Option<u32>> {
        let mut d = [0u8; 8];
        match self.f.call(abi::DELAY, Arg::Mem(&mut d)) {
            Ok(()) => Ok(Some(i64::from_ne_bytes(d).clamp(0, 1 << 24) as u32)),
            Err(e) if matches!(e.raw_os_error(), Some(EPIPE | EBADFD | ESTRPIPE)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn write(&mut self, frames: &[f32]) -> Result<(), String> {
        let mut s: Vec<i16> = frames.iter().map(|v| (v.clamp(-1.0, 1.0) * 32767.0).round() as i16).collect();
        let mut at = 0usize;
        let total = s.len() / 2;
        let (mut tries, mut naps) = (0, 0);
        while at < total {
            match self.transfer(abi::WRITEI_FRAMES, &mut s[at * 2..total * 2]) {
                Ok(n) => {
                    at += n;
                    (tries, naps) = (0, 0);
                }
                // an underrun (the screen was busy) or the machine slept: ready again, go on
                Err(e) if matches!(e.raw_os_error(), Some(EPIPE | EBADFD | ESTRPIPE)) => {
                    let _ = self.f.call(abi::PREPARE, Arg::Nothing);
                    tries += 1;
                }
                // the card's buffer is full: wait a little as it plays
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    self.f.nap();
                    naps += 1;
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => tries += 1,
                Err(e) => return Err(format!("การ์ดเสียงหยุดรับเสียง: {e}")),
            }
            if tries > 50 || naps > NAPS {
                return Err("การ์ดเสียงไม่รับเสียง".into());
            }
        }
        Ok(())
    }

    fn pause(&mut self, held: bool) {
        if held == self.held {
            return;
        }
        self.held = held;
        if self.can_pause && self.f.call(abi::PAUSE, Arg::Int(held as i32)).is_ok() {
            return;
        }
        // it cannot, or nothing was playing
        let _ = self.f.call(if held { abi::DROP } else { abi::PREPARE }, Arg::Nothing);
    }

    /// Still held when it was: going on then finds nothing to go on with, and prepares.
    fn flush(&mut self) {
        let _ = self.f.call(abi::DROP, Arg::Nothing);
        let _ = self.f.call(abi::PREPARE, Arg::Nothing);
    }

    fn delay(&self) -> f64 {
        let mut d = [0u8; 8];
        if self.f.call(abi::DELAY, Arg::Mem(&mut d)).is_ok() {
            i64::from_ne_bytes(d).max(0) as f64 / self.rate as f64
        } else {
            0.0
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{abi, Arg, Moved, Pcm, Playing, NAP};
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::io::AsRawFd;

    extern "C" {
        fn ioctl(fd: i32, req: u64, ...) -> i32;
    }

    /// O_NONBLOCK on Linux's x86_64 and aarch64 alike.
    const O_NONBLOCK: i32 = 0o4000;

    impl Pcm for std::fs::File {
        fn call(&self, req: u64, mut arg: Arg) -> std::io::Result<()> {
            if let Arg::Mem(b) = &arg {
                assert_eq!(b.len() as u64, req >> 16 & 0x3FFF, "the struct's size");
            }
            // SAFETY: `self` is an open sound device; a request with a struct is given one of the
            // size it encodes (checked above), borrowed through the call; the others a number.
            let r = unsafe { ioctl(self.as_raw_fd(), req, arg.word()) };
            if r < 0 {
                Err(std::io::Error::last_os_error())
            } else {
                Ok(())
            }
        }
        fn nap(&self) {
            std::thread::sleep(NAP);
        }
    }

    /// O_NONBLOCK: a card another program holds says EBUSY at once (a plain open waits until it is let go); the writes then
    /// wait in small sleeps (EAGAIN) instead of in the kernel. Closed when another program is started.
    fn node(card: u32, device: u32, way: char) -> std::io::Result<std::fs::File> {
        std::fs::OpenOptions::new().read(true).write(true).custom_flags(O_NONBLOCK).open(format!("/dev/snd/pcmC{card}D{device}{way}"))
    }

    /// One output of the machine's, for the sound server: stereo, 16 bits, never waited for.
    pub struct Out(Playing<std::fs::File>);

    impl Out {
        /// At `rate`, or the nearest it has. `ErrorKind::ResourceBusy` (EBUSY): another program plays on it.
        pub fn open(card: u32, device: u32, rate: u32) -> std::io::Result<Out> {
            Playing::new(node(card, device, 'p')?, rate).map(Out).map_err(std::io::Error::other)
        }
        pub fn rate(&self) -> u32 {
            self.0.rate
        }
        /// Frames its buffer holds (0: it did not say).
        pub fn buffer(&self) -> u32 {
            self.0.buffer
        }
        pub fn write(&mut self, stereo: &mut [i16]) -> std::io::Result<Moved> {
            self.0.some(abi::WRITEI_FRAMES, stereo)
        }
        /// Frames given and not heard yet; `None` when it is not playing.
        pub fn left(&self) -> std::io::Result<Option<u32>> {
            self.0.left()
        }
    }

    /// One input of the machine's (a microphone): 16 bits, one or two channels, never waited for.
    pub struct In(Playing<std::fs::File>);

    impl In {
        pub fn open(card: u32, device: u32, rate: u32) -> std::io::Result<In> {
            Playing::with(node(card, device, 'c')?, rate, 2).map(In).map_err(std::io::Error::other)
        }
        pub fn rate(&self) -> u32 {
            self.0.rate
        }
        pub fn channels(&self) -> u32 {
            self.0.channels
        }
        /// What was heard since the last go; the first go starts it.
        pub fn read(&mut self, s: &mut [i16]) -> std::io::Result<Moved> {
            self.0.some(abi::READI_FRAMES, s)
        }
    }

    pub struct Card {
        pcm: Playing<std::fs::File>,
        name: String,
    }

    impl Card {
        /// The first card's first output opened for 16-bit stereo at `rate` (or the nearest).
        pub fn open(rate: u32) -> Result<Card, String> {
            let pcm = std::fs::read_to_string("/proc/asound/pcm").unwrap_or_default();
            let outs = abi::outputs(&pcm);
            let (c, d, name) = outs.first().cloned().ok_or("ไม่พบการ์ดเสียงในเครื่องนี้")?;
            let f = node(c, d, 'p').map_err(|e| match e.raw_os_error() {
                Some(16) => "การ์ดเสียงถูกโปรแกรมอื่นใช้อยู่".to_string(),
                _ => match e.kind() {
                    std::io::ErrorKind::PermissionDenied => "ไม่มีสิทธิ์ใช้การ์ดเสียง (ต้องอยู่ในกลุ่ม audio)".to_string(),
                    _ => format!("เปิดการ์ดเสียงไม่ได้: {e}"),
                },
            })?;
            let pcm = Playing::new(f, rate)?;
            Ok(Card { pcm, name: format!("การ์ดเสียง {name}") })
        }
    }

    impl crate::Sink for Card {
        fn rate(&self) -> u32 {
            self.pcm.rate
        }
        fn write(&mut self, frames: &[f32]) -> Result<(), String> {
            self.pcm.write(frames)
        }
        fn pause(&mut self, held: bool) {
            self.pcm.pause(held);
        }
        fn flush(&mut self) {
            self.pcm.flush();
        }
        fn delay(&self) -> f64 {
            self.pcm.delay()
        }
        fn name(&self) -> String {
            self.name.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::abi::*;

    /// The numbers as the kernel's header makes them on a 64-bit machine (the values alsa-lib's
    /// programs pass: HW_PARAMS is 0xc2604111 there).
    #[test]
    fn the_kernel_s_numbers() {
        assert_eq!(HW_PARAMS, 0xC260_4111);
        assert_eq!(HW_REFINE, 0xC260_4110);
        assert_eq!(PREPARE, 0x4140);
        assert_eq!(DROP, 0x4143);
        assert_eq!(WRITEI_FRAMES, 0x4018_4150);
        assert_eq!(READI_FRAMES, 0x8018_4151);
        assert_eq!(PAUSE, 0x4004_4145);
        assert_eq!(DELAY, 0x8008_4121);
        // flags 4, masks 3 x 32, reserved masks 5 x 32, intervals 12 x 12, reserved 9 x 12: 512;
        // then rmask, cmask, info, msbits, rate_num, rate_den (24), fifo_size (8), reserved (64)
        assert_eq!(RMASK_AT, 512);
        assert_eq!(RMASK_AT + 24 + 8 + 64, HW_PARAMS_SIZE);
        assert_eq!(interval_at(RATE), 4 + 256 + 3 * 12);
        let mut p = any();
        only(&mut p, FORMAT, S16_LE);
        assert!(has(&p, FORMAT, S16_LE) && !has(&p, FORMAT, 14));
        set_range(&mut p, RATE, 44_100, 48_000);
        assert_eq!(range(&p, RATE), (44_100, 48_000));
        assert_eq!(range(&p, CHANNELS), (0, u32::MAX));
    }

    #[test]
    fn the_cards_outputs() {
        let pcm = "00-00: ALC892 Analog : ALC892 Analog : playback 1 : capture 1\n00-01: ALC892 Digital : ALC892 Digital : playback 1\n00-02: ALC892 Alt Analog : ALC892 Alt Analog : capture 2\n01-03: HDMI 0 : HDMI 0 : playback 1\n";
        let o = outputs(pcm);
        assert_eq!(o, [(0, 0, "ALC892 Analog".to_string()), (0, 1, "ALC892 Digital".into()), (1, 3, "HDMI 0".into())]);
        assert!(outputs("").is_empty());
        assert_eq!(inputs(pcm), [(0, 0, "ALC892 Analog".to_string()), (0, 2, "ALC892 Alt Analog".into())]);
        assert!(inputs("00-00: capture card : x : playback 1\n").is_empty(), "a name is no way to record");
    }

    use super::*;
    use std::cell::RefCell;

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum St {
        Setup,
        Prepared,
        Running,
        Paused,
        Xrun,
        Suspended,
    }

    /// A card as the kernel keeps one: its states, a buffer of 1000 frames, what was heard.
    struct Model {
        st: St,
        queued: u64,
        heard: u64,
        lost: u64,
        pauses: Vec<usize>,
        can_pause: bool,
        stuck: bool,
        naps: u32,
    }
    struct Fake(RefCell<Model>);

    impl Fake {
        fn play(&self, n: u64) {
            let mut m = self.0.borrow_mut();
            if m.st == St::Running && !m.stuck {
                let k = n.min(m.queued);
                (m.queued, m.heard) = (m.queued - k, m.heard + k);
                if m.queued == 0 {
                    m.st = St::Xrun;
                }
            }
        }
    }

    impl Pcm for Fake {
        fn call(&self, req: u64, mut arg: Arg) -> std::io::Result<()> {
            // the struct's size is the one in the number; what takes none is given none
            match (&arg, req) {
                (Arg::Mem(b), HW_REFINE | HW_PARAMS | DELAY | WRITEI_FRAMES | READI_FRAMES) => assert_eq!(b.len() as u64, req >> 16 & 0x3FFF),
                (Arg::Int(_), PAUSE) | (Arg::Nothing, PREPARE | DROP) => {}
                _ => panic!("{req:#x} was given the wrong kind of argument"),
            }
            // from here on only the word the kernel gets
            let word = arg.word();
            let m = &mut *self.0.borrow_mut();
            let no = |e: i32| Err(std::io::Error::from_raw_os_error(e));
            match req {
                HW_REFINE | HW_PARAMS => {
                    let Arg::Mem(b) = arg else { unreachable!() };
                    let info = if m.can_pause { 0x80000u32 } else { 0 };
                    b[INFO_AT..INFO_AT + 4].copy_from_slice(&info.to_le_bytes());
                    m.st = St::Setup;
                }
                PREPARE => {
                    if m.st == St::Running {
                        return no(16);
                    }
                    m.lost += std::mem::take(&mut m.queued);
                    m.st = St::Prepared;
                }
                DROP => {
                    m.lost += std::mem::take(&mut m.queued);
                    m.st = St::Setup;
                }
                PAUSE => {
                    m.pauses.push(word);
                    m.st = match (m.st, word != 0) {
                        (St::Running, true) => St::Paused,
                        (St::Paused, false) => St::Running,
                        _ => return no(EBADFD),
                    };
                }
                DELAY => {
                    let Arg::Mem(b) = arg else { unreachable!() };
                    if m.st == St::Xrun {
                        return no(EPIPE);
                    }
                    b.copy_from_slice(&m.queued.to_ne_bytes());
                }
                WRITEI_FRAMES => {
                    let Arg::Mem(b) = arg else { unreachable!() };
                    match m.st {
                        St::Setup => return no(EBADFD),
                        St::Xrun => return no(EPIPE),
                        St::Suspended => return no(ESTRPIPE),
                        _ => {}
                    }
                    let n = u64::from_ne_bytes(b[16..24].try_into().unwrap()).min(1000 - m.queued);
                    if n == 0 {
                        // EAGAIN by its kind: its number is another on Windows, where this runs too
                        return Err(std::io::ErrorKind::WouldBlock.into());
                    }
                    m.queued += n;
                    if m.st == St::Prepared {
                        m.st = St::Running;
                    }
                    b[..8].copy_from_slice(&n.to_ne_bytes());
                }
                _ => panic!("{req:#x}"),
            }
            Ok(())
        }
        fn nap(&self) {
            self.0.borrow_mut().naps += 1;
            self.play(100);
        }
    }

    fn card(can_pause: bool) -> Playing<Fake> {
        let m = Model { st: St::Setup, queued: 0, heard: 0, lost: 0, pauses: vec![], can_pause, stuck: false, naps: 0 };
        Playing::new(Fake(RefCell::new(m)), 48_000).unwrap()
    }
    fn see<T>(c: &Playing<Fake>, f: impl Fn(&mut Model) -> T) -> T {
        f(&mut c.f.0.borrow_mut())
    }

    #[test]
    fn the_word_the_kernel_gets() {
        let mut b = [0u8; 8];
        let at = b.as_mut_ptr() as usize;
        assert_eq!((Arg::Int(1).word(), Arg::Int(0).word(), Arg::Nothing.word(), Arg::Mem(&mut b).word()), (1, 0, 0, at));
    }

    /// Going on after a pause: the same sound goes on, none of it thrown away.
    #[test]
    fn a_pause_loses_nothing() {
        let mut c = card(true);
        c.write(&[0.5; 1600]).unwrap();
        c.f.play(100);
        c.pause(true);
        c.f.play(500);
        assert_eq!(see(&c, |m| (m.st, m.queued, m.heard)), (St::Paused, 700, 100));
        c.pause(false);
        assert_eq!(see(&c, |m| (m.st, m.queued, m.lost)), (St::Running, 700, 0));
        c.pause(false);
        c.pause(true);
        assert_eq!(see(&c, |m| m.pauses.clone()), [1, 0, 1]);
        assert_eq!(c.delay(), 700.0 / 48_000.0);
    }

    /// Every other way to hold and go on: a card that cannot pause, nothing playing yet, run dry,
    /// flushed while held (a jump in a held film or song). Each plays again afterwards.
    #[test]
    fn it_plays_again_after_every_hold() {
        let ways: [(&str, bool, fn(&mut Playing<Fake>)); 6] = [
            ("cannot pause", false, |_| {}),
            ("run dry", true, |c| c.f.play(1000)),
            ("not begun", true, |c| c.flush()),
            ("flushed while held", true, |c| {
                c.pause(true);
                c.flush();
            }),
            ("held again after the flush, as phai-music does", true, |c| {
                c.pause(true);
                c.flush();
                c.pause(true);
            }),
            ("asleep while held", true, |c| {
                c.pause(true);
                see(c, |m| m.st = St::Suspended);
            }),
        ];
        for (why, can, way) in ways {
            let mut c = card(can);
            c.write(&[0.5; 1000]).unwrap();
            way(&mut c);
            c.pause(true);
            assert_ne!(see(&c, |m| m.st), St::Running, "{why}: held");
            c.pause(false);
            let before = see(&c, |m| m.heard);
            c.write(&[0.5; 1000]).unwrap();
            c.f.play(500);
            assert_eq!(see(&c, |m| m.heard) - before, 500, "{why}");
        }
    }

    /// As the sound server writes: what there is room for, at once; run dry, it is told so and goes on.
    #[test]
    fn never_waited_for() {
        let mut c = card(true);
        assert_eq!(c.some(WRITEI_FRAMES, &mut [1; 1600]).unwrap(), Moved::Frames(800));
        assert_eq!(c.left().unwrap(), Some(800));
        assert_eq!(c.some(WRITEI_FRAMES, &mut [1; 1600]).unwrap(), Moved::Frames(200));
        assert_eq!(c.some(WRITEI_FRAMES, &mut [1; 1600]).unwrap(), Moved::Frames(0), "full: no waiting");
        assert_eq!(see(&c, |m| m.naps), 0);
        c.f.play(1000);
        assert_eq!(c.left().unwrap(), None, "run dry");
        assert_eq!(c.some(WRITEI_FRAMES, &mut [1; 1600]).unwrap(), Moved::Broken);
        assert_eq!(c.some(WRITEI_FRAMES, &mut [1; 1600]).unwrap(), Moved::Frames(800));
        assert_eq!(c.some(WRITEI_FRAMES, &mut [1]).unwrap(), Moved::Frames(0), "not a whole frame");
    }

    #[test]
    fn a_write_waits_goes_on_after_sleep_and_ends_on_a_stopped_card() {
        let mut c = card(true);
        c.write(&[0.5; 6000]).unwrap();
        assert_eq!(see(&c, |m| m.heard + m.queued), 3000);
        for st in [St::Suspended, St::Xrun, St::Setup] {
            see(&c, |m| m.st = st);
            assert_eq!((c.write(&[0.5; 2]), see(&c, |m| m.st)), (Ok(()), St::Running), "{st:?}");
        }
        see(&c, |m| (m.stuck, m.naps) = (true, 0));
        assert!(c.write(&[0.5; 6000]).is_err());
        assert_eq!(see(&c, |m| m.naps), NAPS + 1);
    }
}
