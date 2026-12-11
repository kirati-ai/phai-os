//! The sound card itself, through the kernel's ALSA PCM interface (include/uapi/sound/asound.h):
//! /dev/snd/pcmC<card>D<device>p opened, its hardware parameters refined and set with
//! SNDRV_PCM_IOCTL_HW_REFINE and HW_PARAMS (interleaved read-write access, 16-bit samples, two
//! channels, the song's rate or the nearest the card has, a buffer of about a fifth of a second),
//! PREPARE, then frames written with WRITEI_FRAMES (opened without blocking: a full buffer is
//! waited for in small sleeps, a busy card is said at once).
//! An underrun (EPIPE) is prepared again and the write goes on. Held with PAUSE, or DROP where the
//! card cannot pause. No alsa-lib.
//!
//! Only for a machine with no sound server: on Phai Desktop PipeWire holds the card (and this
//! says the card is busy).

#[cfg(target_os = "linux")]
pub use linux::Card;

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
        pcm.lines()
            .filter_map(|l| {
                let f: Vec<&str> = l.split(" : ").collect();
                if !f.iter().any(|x| x.trim().starts_with("playback")) {
                    return None;
                }
                let (cd, _) = f.first()?.split_once(": ")?;
                let (c, d) = cd.split_once('-')?;
                Some((c.trim().parse().ok()?, d.trim().parse().ok()?, f.get(1).unwrap_or(&"").trim().to_string()))
            })
            .collect()
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::abi::*;
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::io::AsRawFd;

    extern "C" {
        fn ioctl(fd: i32, req: u64, arg: *mut u8) -> i32;
    }

    /// O_NONBLOCK on Linux's x86_64 and aarch64 alike.
    const O_NONBLOCK: i32 = 0o4000;

    /// An ioctl on `f` with `arg` as its argument; the error the kernel said.
    fn call(f: &std::fs::File, req: u64, arg: *mut u8) -> std::io::Result<()> {
        // SAFETY: `f` is an open sound device; `arg` points at memory of the size `req` encodes
        // (each caller passes a buffer of exactly that size, or null for a request without one),
        // which lives through the call.
        let r = unsafe { ioctl(f.as_raw_fd(), req, arg) };
        if r < 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    pub struct Card {
        f: std::fs::File,
        rate: u32,
        name: String,
        can_pause: bool,
        held: bool,
    }

    impl Card {
        /// The first card's first output opened for 16-bit stereo at `rate` (or the nearest).
        pub fn open(rate: u32) -> Result<Card, String> {
            let pcm = std::fs::read_to_string("/proc/asound/pcm").unwrap_or_default();
            let outs = outputs(&pcm);
            let (c, d, name) = outs.first().cloned().ok_or("ไม่พบการ์ดเสียงในเครื่องนี้")?;
            let path = format!("/dev/snd/pcmC{c}D{d}p");
            // O_NONBLOCK: a card another program holds says EBUSY at once (a plain open waits until
            // it is let go); the writes then wait in small sleeps (EAGAIN) instead of in the kernel
            let f = std::fs::OpenOptions::new().read(true).write(true).custom_flags(O_NONBLOCK).open(&path).map_err(|e| match e.raw_os_error() {
                Some(16) => "การ์ดเสียงถูกโปรแกรมอื่นใช้อยู่".to_string(),
                _ => match e.kind() {
                    std::io::ErrorKind::PermissionDenied => "ไม่มีสิทธิ์ใช้การ์ดเสียง (ต้องอยู่ในกลุ่ม audio)".to_string(),
                    _ => format!("เปิดการ์ดเสียงไม่ได้: {e}"),
                },
            })?;
            // what the card can do
            let mut p = any();
            only(&mut p, ACCESS, RW_INTERLEAVED);
            only(&mut p, FORMAT, S16_LE);
            call(&f, HW_REFINE, p.as_mut_ptr()).map_err(|e| format!("การ์ดเสียงเล่น 16 บิตแบบนี้ไม่ได้: {e}"))?;
            let (cmin, cmax) = range(&p, CHANNELS);
            let ch = 2u32.clamp(cmin, cmax.max(cmin));
            if ch != 2 {
                return Err("การ์ดเสียงไม่มีสองช่องเสียง".into());
            }
            let (rmin, rmax) = range(&p, RATE);
            let r = rate.clamp(rmin, rmax.max(rmin));
            // set: then a buffer of 100-250 ms in periods of 10-50 ms (left to the card if it cannot)
            let mut want = p;
            set_range(&mut want, CHANNELS, 2, 2);
            set_range(&mut want, RATE, r, r);
            set_range(&mut want, SAMPLE_BITS, 16, 16);
            set_range(&mut want, FRAME_BITS, 32, 32);
            ask_all(&mut want);
            let mut timed = want;
            set_range(&mut timed, BUFFER_TIME, 100_000, 250_000);
            set_range(&mut timed, PERIOD_TIME, 10_000, 50_000);
            if call(&f, HW_PARAMS, timed.as_mut_ptr()).is_err() {
                call(&f, HW_PARAMS, want.as_mut_ptr()).map_err(|e| format!("ตั้งการ์ดเสียงไม่ได้: {e}"))?;
                timed = want;
            }
            let info = u32::from_le_bytes(timed[INFO_AT..INFO_AT + 4].try_into().unwrap_or([0; 4]));
            call(&f, PREPARE, std::ptr::null_mut()).map_err(|e| format!("การ์ดเสียงไม่พร้อม: {e}"))?;
            // SNDRV_PCM_INFO_PAUSE
            Ok(Card { f, rate: r, name: format!("การ์ดเสียง {name}"), can_pause: info & 0x80000 != 0, held: false })
        }
    }

    impl crate::output::Sink for Card {
        fn rate(&self) -> u32 {
            self.rate
        }

        fn write(&mut self, frames: &[f32]) -> Result<(), String> {
            let mut s: Vec<i16> = frames.iter().map(|v| (v.clamp(-1.0, 1.0) * 32767.0).round() as i16).collect();
            let mut at = 0usize;
            let total = s.len() / 2;
            let mut tries = 0;
            while at < total {
                // struct snd_xferi { snd_pcm_sframes_t result; void *buf; snd_pcm_uframes_t frames; }
                let mut x = [0u8; 24];
                let buf = s[at * 2..].as_mut_ptr() as u64;
                x[8..16].copy_from_slice(&buf.to_ne_bytes());
                x[16..24].copy_from_slice(&((total - at) as u64).to_ne_bytes());
                match call(&self.f, WRITEI_FRAMES, x.as_mut_ptr()) {
                    Ok(()) => {
                        let n = i64::from_ne_bytes(x[0..8].try_into().unwrap_or([0; 8]));
                        at += n.max(0) as usize;
                        tries = 0;
                    }
                    // an underrun (the screen was busy, the machine slept): ready again, go on
                    Err(e) if e.raw_os_error() == Some(32) || e.raw_os_error() == Some(77) => {
                        let _ = call(&self.f, PREPARE, std::ptr::null_mut());
                        tries += 1;
                    }
                    // the card's buffer is full: wait a little as it plays
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(std::time::Duration::from_millis(4)),
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => tries += 1,
                    Err(e) => return Err(format!("การ์ดเสียงหยุดรับเสียง: {e}")),
                }
                if tries > 50 {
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
            let mut on = [0u8; 4];
            on[..4].copy_from_slice(&(held as i32).to_ne_bytes());
            if self.can_pause && call(&self.f, PAUSE, on.as_mut_ptr()).is_ok() {
                return;
            }
            if held {
                let _ = call(&self.f, DROP, std::ptr::null_mut());
            } else {
                let _ = call(&self.f, PREPARE, std::ptr::null_mut());
            }
        }

        fn flush(&mut self) {
            let _ = call(&self.f, DROP, std::ptr::null_mut());
            let _ = call(&self.f, PREPARE, std::ptr::null_mut());
            self.held = false;
        }

        fn delay(&self) -> f64 {
            let mut d = [0u8; 8];
            if call(&self.f, DELAY, d.as_mut_ptr()).is_ok() {
                i64::from_ne_bytes(d).max(0) as f64 / self.rate as f64
            } else {
                0.0
            }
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
    }
}
