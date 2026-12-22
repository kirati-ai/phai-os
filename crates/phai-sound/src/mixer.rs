//! The card's own mixer (ALSA's control interface, include/uapi/sound/asound.h, /dev/snd/controlC<card>): only what the
//! shutdown sound needs from the login page. The kernel starts a card silent (its master switch off and its volume at the
//! bottom); PipeWire opens it when somebody signs in. A machine turned off before anybody did played its sound to nobody
//! (2026-12-22, the first CD tried that way: every sample 0). So [`wake`]: a control that is off or at the bottom is turned
//! on, at a moderate volume. Called only while nobody has signed in since the machine started: a volume a person chose, or
//! a mute, is never touched.

/// asound.h's numbers and layouts on a 64-bit machine.
pub mod abi {
    const fn iowr(nr: u64, size: u64) -> u64 {
        (3 << 30) | (size << 16) | ((b'U' as u64) << 8) | nr
    }
    /// struct snd_ctl_elem_id: numid at 0, iface at 4, name (44 bytes) at 16.
    pub const ID: usize = 64;
    pub const NAME: usize = 16;
    /// struct snd_ctl_elem_list: offset, space, used, count (u32 each), pids at 16.
    pub const LIST_SIZE: usize = 80;
    /// struct snd_ctl_elem_info: id, type at 64, access at 68, count at 72, value (min, max, step: longs) at 80.
    pub const INFO_SIZE: usize = 272;
    /// struct snd_ctl_elem_value: id, a flag, value (128 longs) at 72.
    pub const VALUE_SIZE: usize = 1224;
    pub const VALUES: usize = 72;
    pub const ELEM_LIST: u64 = iowr(0x10, LIST_SIZE as u64);
    pub const ELEM_INFO: u64 = iowr(0x11, INFO_SIZE as u64);
    pub const ELEM_READ: u64 = iowr(0x12, VALUE_SIZE as u64);
    pub const ELEM_WRITE: u64 = iowr(0x13, VALUE_SIZE as u64);
    /// SNDRV_CTL_ELEM_TYPE_BOOLEAN, _INTEGER; SNDRV_CTL_ELEM_ACCESS_WRITE.
    pub const BOOLEAN: u32 = 1;
    pub const INTEGER: u32 = 2;
    pub const WRITE: u32 = 2;
}

/// The controls between a program and what people hear; the microphone's, the beep's and the rest are left alone.
const HEARD: [&str; 7] = ["Master", "PCM", "Speaker", "Bass Speaker", "Headphone", "Front", "Line Out"];
/// How far up its range a volume at the bottom goes, in hundredths.
const MODERATE: i64 = 70;
/// More controls than any card has (the biggest have a few hundred): what a card says is not trusted beyond it.
const MOST: usize = 1024;

/// What `name` with this range and these values should have in place of them; none: leave it.
pub fn better(name: &str, kind: u32, min: i64, max: i64, values: &[i64]) -> Option<i64> {
    let of = |tail: &str| name.strip_suffix(tail).is_some_and(|n| HEARD.contains(&n));
    if kind == abi::BOOLEAN && of(" Playback Switch") {
        return values.contains(&0).then_some(1);
    }
    if kind == abi::INTEGER && of(" Playback Volume") && max > min {
        let up = i128::from(min) + (i128::from(max) - i128::from(min)) * i128::from(MODERATE) / 100;
        return values.iter().all(|v| *v <= min).then_some(up as i64);
    }
    None
}

/// A mixer: the kernel's, or a model of it in the tests. `b` is of the size the request says.
pub trait Mixer {
    fn call(&self, req: u64, b: &mut [u8]) -> std::io::Result<()>;
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
fn i64_at(b: &[u8], at: usize) -> i64 {
    let mut w = [0; 8];
    w.copy_from_slice(&b[at..at + 8]);
    i64::from_le_bytes(w)
}

/// Every silent control people would hear through turned on; how many were.
pub fn wake(m: &impl Mixer) -> std::io::Result<usize> {
    use abi::*;
    let mut ids = vec![0u8; ID * MOST];
    let mut list = [0u8; LIST_SIZE];
    list[4..8].copy_from_slice(&(MOST as u32).to_le_bytes());
    list[16..24].copy_from_slice(&(ids.as_mut_ptr() as u64).to_le_bytes());
    m.call(ELEM_LIST, &mut list)?;
    let used = (u32_at(&list, 8) as usize).min(MOST);
    let mut woken = 0;
    for id in ids.chunks_exact(ID).take(used) {
        let mut info = [0u8; INFO_SIZE];
        info[..ID].copy_from_slice(id);
        // a control that went away meanwhile (a headphone pulled out) is passed over
        if m.call(ELEM_INFO, &mut info).is_err() || u32_at(&info, 68) & WRITE == 0 {
            continue;
        }
        let name = &info[NAME..NAME + 44];
        let name = String::from_utf8_lossy(&name[..name.iter().position(|b| *b == 0).unwrap_or(44)]).into_owned();
        let count = (u32_at(&info, 72) as usize).min(128);
        let mut value = [0u8; VALUE_SIZE];
        value[..ID].copy_from_slice(id);
        if count == 0 || m.call(ELEM_READ, &mut value).is_err() {
            continue;
        }
        let now: Vec<i64> = (0..count).map(|i| i64_at(&value, VALUES + 8 * i)).collect();
        if let Some(v) = better(&name, u32_at(&info, 64), i64_at(&info, 80), i64_at(&info, 88), &now) {
            for i in 0..count {
                value[VALUES + 8 * i..VALUES + 8 * i + 8].copy_from_slice(&v.to_le_bytes());
            }
            woken += usize::from(m.call(ELEM_WRITE, &mut value).is_ok());
        }
    }
    Ok(woken)
}

/// Whether somebody has signed in since the machine started, from the names in /run/user (in memory, so empty at each
/// start): the login page's own accounts are below 1000.
pub fn somebody_signed_in<'a>(names: impl IntoIterator<Item = &'a str>) -> bool {
    names.into_iter().any(|n| n.parse::<u32>().is_ok_and(|uid| uid >= 1000))
}

#[cfg(target_os = "linux")]
mod linux {
    use super::Mixer;
    use std::os::unix::io::AsRawFd;
    extern "C" {
        fn ioctl(fd: i32, req: u64, ...) -> i32;
    }
    impl Mixer for std::fs::File {
        fn call(&self, req: u64, b: &mut [u8]) -> std::io::Result<()> {
            assert_eq!(b.len() as u64, req >> 16 & 0x3FFF, "the struct's size");
            // SAFETY: `self` is an open control device and `b` a struct of the size the request encodes (checked above);
            // ELEM_LIST's pids point to `wake`'s own buffer, of the `space` it says.
            if unsafe { ioctl(self.as_raw_fd(), req, b.as_mut_ptr()) } < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        }
    }
}

/// Card `card` made heard, when nobody has signed in since the start.
#[cfg(target_os = "linux")]
pub fn wake_card(card: u32) {
    let names: Vec<String> = std::fs::read_dir("/run/user").map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    if somebody_signed_in(names.iter().map(String::as_str)) {
        return;
    }
    let path = format!("/dev/snd/controlC{card}");
    match std::fs::OpenOptions::new().read(true).write(true).open(&path).and_then(|f| wake(&f)) {
        Ok(_) => {}
        Err(e) => eprintln!("phai-sound: {path}: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::abi::*;
    use super::*;
    use std::cell::RefCell;

    /// The numbers alsa-lib's programs pass on a 64-bit machine.
    #[test]
    fn the_kernel_s_numbers() {
        assert_eq!((ELEM_LIST, ELEM_INFO, ELEM_READ, ELEM_WRITE), (0xC050_5510, 0xC110_5511, 0xC4C8_5512, 0xC4C8_5513));
    }

    /// name, type, access, min, max, values.
    struct Model(RefCell<Vec<(&'static str, u32, u32, i64, i64, Vec<i64>)>>);
    impl Mixer for Model {
        fn call(&self, req: u64, b: &mut [u8]) -> std::io::Result<()> {
            assert_eq!(b.len() as u64, req >> 16 & 0x3FFF);
            let mut c = self.0.borrow_mut();
            if req == ELEM_LIST {
                let n = c.len().min(u32_at(b, 4) as usize);
                let to = i64_at(b, 16) as *mut u8;
                for i in 0..n {
                    // SAFETY: the test's caller is `wake`, whose buffer holds `space` ids.
                    unsafe { to.add(i * ID).cast::<u32>().write_unaligned(i as u32 + 1) };
                }
                b[8..12].copy_from_slice(&(n as u32).to_le_bytes());
                return Ok(());
            }
            let k = u32_at(b, 0) as usize - 1;
            let (name, kind, access, min, max, v) = &mut c[k];
            if *name == "gone" {
                return Err(std::io::ErrorKind::NotFound.into());
            }
            match req {
                ELEM_INFO => {
                    b[NAME..NAME + name.len()].copy_from_slice(name.as_bytes());
                    for (at, x) in [(64, *kind), (68, *access), (72, v.len() as u32)] {
                        b[at..at + 4].copy_from_slice(&x.to_le_bytes());
                    }
                    b[80..88].copy_from_slice(&min.to_le_bytes());
                    b[88..96].copy_from_slice(&max.to_le_bytes());
                }
                ELEM_READ => v.iter().enumerate().for_each(|(i, x)| b[VALUES + 8 * i..VALUES + 8 * i + 8].copy_from_slice(&x.to_le_bytes())),
                _ => v.iter_mut().enumerate().for_each(|(i, x)| *x = i64_at(b, VALUES + 8 * i)),
            }
            Ok(())
        }
    }

    #[test]
    fn a_silent_card_is_made_heard_and_the_rest_left() {
        let m = Model(RefCell::new(vec![
            ("Master Playback Switch", BOOLEAN, 3, 0, 1, vec![0]),
            ("Master Playback Volume", INTEGER, 3, 0, 87, vec![0]),
            ("gone", INTEGER, 3, 0, 1, vec![0]),
            ("Speaker Playback Volume", INTEGER, 3, 0, 80, vec![60, 60]),
            ("Headphone Playback Switch", BOOLEAN, 3, 0, 1, vec![1, 0]),
            ("Mic Playback Switch", BOOLEAN, 3, 0, 1, vec![0, 0]),
            ("Beep Playback Volume", INTEGER, 3, 0, 7, vec![0]),
            ("PCM Playback Volume", INTEGER, 1, 0, 255, vec![0, 0]),
            ("Front Playback Volume", INTEGER, 3, -100, 0, vec![-100, -100]),
            ("Capture Switch", BOOLEAN, 3, 0, 1, vec![0]),
        ]));
        assert_eq!(wake(&m).unwrap(), 4);
        let v: Vec<Vec<i64>> = m.0.borrow().iter().map(|c| c.5.clone()).collect();
        assert_eq!(v, [vec![1], vec![60], vec![0], vec![60, 60], vec![1, 1], vec![0, 0], vec![0], vec![0, 0], vec![-30, -30], vec![0]]);
        assert_eq!(wake(&m).unwrap(), 0, "a card already heard is left");
    }

    #[test]
    fn a_range_that_makes_no_sense_is_left() {
        assert_eq!(better("Master Playback Volume", INTEGER, 5, 5, &[5]), None);
        assert_eq!(better("Master Playback Volume", INTEGER, 9, -9, &[0]), None);
        assert_eq!(better("Master Playback Volume", INTEGER, i64::MIN, i64::MAX, &[i64::MIN]), Some(((i128::from(i64::MAX) - i128::from(i64::MIN)) * 70 / 100 + i128::from(i64::MIN)) as i64));
    }

    /// A mute a person chose is theirs, after they have signed out too.
    #[test]
    fn once_somebody_signed_in_the_mixer_is_theirs() {
        assert!(!somebody_signed_in([]) && !somebody_signed_in(["0", "100", "x"]));
        assert!(somebody_signed_in(["0", "1000"]));
    }
}
