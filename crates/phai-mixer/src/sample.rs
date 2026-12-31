//! Samples as programs send them, made stereo floats, and floats made samples again for who records.

/// The formats of the protocol, by their numbers (PA_SAMPLE_*).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    U8 = 0,
    ALaw = 1,
    ULaw = 2,
    S16Le = 3,
    S16Be = 4,
    F32Le = 5,
    F32Be = 6,
    S32Le = 7,
    S32Be = 8,
    S24Le = 9,
    S24Be = 10,
    S24In32Le = 11,
    S24In32Be = 12,
}

use Format::*;

/// Each with the name a format's properties give it.
const ALL: [(Format, &str); 13] = [
    (U8, "u8"),
    (ALaw, "aLaw"),
    (ULaw, "uLaw"),
    (S16Le, "s16le"),
    (S16Be, "s16be"),
    (F32Le, "float32le"),
    (F32Be, "float32be"),
    (S32Le, "s32le"),
    (S32Be, "s32be"),
    (S24Le, "s24le"),
    (S24Be, "s24be"),
    (S24In32Le, "s24-32le"),
    (S24In32Be, "s24-32be"),
];

impl Format {
    pub fn of(n: u8) -> Option<Format> {
        ALL.get(n as usize).map(|f| f.0)
    }
    pub fn named(s: &str) -> Option<Format> {
        ALL.iter().find(|f| f.1.eq_ignore_ascii_case(s)).map(|f| f.0)
    }
    pub fn name(self) -> &'static str {
        ALL[self as usize].1
    }
    /// Bytes of one sample.
    pub fn size(self) -> usize {
        match self {
            U8 | ALaw | ULaw => 1,
            S16Le | S16Be => 2,
            S24Le | S24Be => 3,
            _ => 4,
        }
    }

    /// The sample at the start of `b` (which holds [`Format::size`] bytes at least). A float that is no number is
    /// silence; one far past full is held at eight times it, so that no program can press all the others down.
    #[inline]
    fn read(self, b: &[u8]) -> f32 {
        const S32: f32 = 1.0 / 2147483648.0;
        let float = |v: f32| if v.is_finite() { v.clamp(-8.0, 8.0) } else { 0.0 };
        match self {
            U8 => (b[0] as f32 - 128.0) / 128.0,
            ALaw => alaw(b[0]) as f32 / 32768.0,
            ULaw => ulaw(b[0]) as f32 / 32768.0,
            S16Le => i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0,
            S16Be => i16::from_be_bytes([b[0], b[1]]) as f32 / 32768.0,
            F32Le => float(f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
            F32Be => float(f32::from_be_bytes([b[0], b[1], b[2], b[3]])),
            S32Le => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 * S32,
            S32Be => i32::from_be_bytes([b[0], b[1], b[2], b[3]]) as f32 * S32,
            S24Le => i32::from_le_bytes([0, b[0], b[1], b[2]]) as f32 * S32,
            S24Be => i32::from_be_bytes([b[0], b[1], b[2], 0]) as f32 * S32,
            S24In32Le => i32::from_le_bytes([0, b[0], b[1], b[2]]) as f32 * S32,
            S24In32Be => i32::from_be_bytes([b[1], b[2], b[3], 0]) as f32 * S32,
        }
    }

    /// One sample written after `out`.
    pub fn write(self, v: f32, out: &mut Vec<u8>) {
        let v = if v.is_finite() { v } else { 0.0 };
        let i32_of = |v: f32| (v as f64 * 2147483648.0).round().clamp(-2147483648.0, 2147483647.0) as i32;
        match self {
            U8 => out.push((v * 128.0 + 128.0).round().clamp(0.0, 255.0) as u8),
            ALaw => out.push(nearest(s16(v), alaw)),
            ULaw => out.push(nearest(s16(v), ulaw)),
            S16Le => out.extend(s16(v).to_le_bytes()),
            S16Be => out.extend(s16(v).to_be_bytes()),
            F32Le => out.extend(v.to_le_bytes()),
            F32Be => out.extend(v.to_be_bytes()),
            S32Le => out.extend(i32_of(v).to_le_bytes()),
            S32Be => out.extend(i32_of(v).to_be_bytes()),
            S24Le => out.extend(&i32_of(v).to_le_bytes()[1..]),
            S24Be => out.extend(&i32_of(v).to_be_bytes()[..3]),
            S24In32Le => out.extend((i32_of(v) >> 8).to_le_bytes()),
            S24In32Be => out.extend((i32_of(v) >> 8).to_be_bytes()),
        }
    }
}

/// A float as a 16-bit sample: what came as 16 bits goes out as the same number.
#[inline]
pub fn s16(v: f32) -> i16 {
    (v * 32768.0).round().clamp(-32768.0, 32767.0) as i16
}

/// ITU-T G.711's A-law, decoded.
fn alaw(b: u8) -> i16 {
    let b = b ^ 0x55;
    let (e, m) = ((b >> 4 & 7) as i32, (b & 15) as i32);
    let v = if e == 0 { (m << 4) + 8 } else { ((m << 4) + 0x108) << (e - 1) };
    (if b & 0x80 != 0 { v } else { -v }) as i16
}

/// ITU-T G.711's mu-law, decoded.
fn ulaw(b: u8) -> i16 {
    let b = !b;
    let v = ((((b & 15) as i32) << 3) + 0x84) << (b >> 4 & 7);
    (if b & 0x80 != 0 { 0x84 - v } else { v - 0x84 }) as i16
}

/// The byte `decode` gives the nearest number for (who records in A-law is rare: 256 looks).
fn nearest(v: i16, decode: fn(u8) -> i16) -> u8 {
    (0..=255).min_by_key(|b| (decode(*b) as i32 - v as i32).abs()).unwrap_or(0)
}

/// Positions of the protocol's channel maps.
pub const MONO: u8 = 0;
pub const LEFT: u8 = 1;
pub const RIGHT: u8 = 2;
/// The highest there is (top rear centre).
const POSITIONS: u8 = 51;

const NAMES: [&str; 12] = ["mono", "front-left", "front-right", "front-center", "rear-center", "rear-left", "rear-right", "lfe", "front-left-of-center", "front-right-of-center", "side-left", "side-right"];
const TOPS: [&str; 7] = ["top-center", "top-front-left", "top-front-right", "top-front-center", "top-rear-left", "top-rear-right", "top-rear-center"];

/// A channel by its name in a format's properties.
pub fn position(name: &str) -> Option<u8> {
    let at = |l: &[&str]| l.iter().position(|n| *n == name).map(|i| i as u8);
    match name {
        "left" => Some(LEFT),
        "right" => Some(RIGHT),
        "center" => Some(3),
        "subwoofer" => Some(7),
        _ => at(&NAMES).or_else(|| at(&TOPS).map(|i| i + 44)).or_else(|| name.strip_prefix("aux")?.parse::<u8>().ok().filter(|n| *n < 32).map(|n| 12 + n)),
    }
}

pub fn position_name(p: u8) -> String {
    match p {
        0..=11 => NAMES[p as usize].into(),
        44..=50 => TOPS[p as usize - 44].into(),
        _ => format!("aux{}", p.saturating_sub(12)),
    }
}

/// The usual places of `n` channels, when a program gives none.
pub fn usual(n: u8) -> Vec<u8> {
    match n {
        1 => vec![MONO],
        2 => vec![LEFT, RIGHT],
        3 => vec![1, 2, 3],
        4 => vec![1, 2, 5, 6],
        5 => vec![1, 2, 3, 5, 6],
        6 => vec![1, 2, 3, 7, 5, 6],
        8 => vec![1, 2, 3, 7, 5, 6, 10, 11],
        _ => (0..n).map(|i| if i < 2 { i + 1 } else { 10 + i }).collect(),
    }
}

/// How sound comes: the format, the channels' places, the rate.
#[derive(Debug, Clone, PartialEq)]
pub struct Spec {
    pub format: Format,
    pub rate: u32,
    pub map: Vec<u8>,
}

/// The rates taken (PA_RATE_MAX is 8 x 48,000).
pub const RATES: std::ops::RangeInclusive<u32> = 1..=384_000;

impl Spec {
    /// As a program said it, or `None` when it is no sound: an unknown format, no channel or more than 32, a map of another
    /// length or with places there are not, a rate past the bounds.
    pub fn new(format: u8, channels: u8, rate: u32, map: &[u8]) -> Option<Spec> {
        let format = Format::of(format)?;
        let whole = (1..=32).contains(&channels) && map.len() == channels as usize && map.iter().all(|p| *p < POSITIONS) && RATES.contains(&rate);
        whole.then(|| Spec { format, rate, map: map.to_vec() })
    }
    pub fn channels(&self) -> usize {
        self.map.len()
    }
    /// Bytes of a frame.
    pub fn frame(&self) -> usize {
        self.format.size() * self.map.len()
    }
    /// What each channel gives left and right (ITU-R BS.775: the centre and the backs at -3 dB; the low frequencies left out).
    pub fn sides(&self) -> Vec<[f32; 2]> {
        const H: f32 = std::f32::consts::FRAC_1_SQRT_2;
        if self.map.len() == 1 {
            return vec![[1.0; 2]];
        }
        self.map
            .iter()
            .enumerate()
            .map(|(i, p)| match p {
                0 => [1.0, 1.0],
                1 => [1.0, 0.0],
                2 => [0.0, 1.0],
                3 | 4 | 44 | 47 | 50 => [H, H],
                5 | 8 | 10 | 45 | 48 => [H, 0.0],
                6 | 9 | 11 | 46 | 49 => [0.0, H],
                7 => [0.0, 0.0],
                // places with no name: one left, one right, in turn
                _ if i % 2 == 0 => [H, 0.0],
                _ => [0.0, H],
            })
            .collect()
    }

    /// Whole frames of `bytes` made stereo after `out`: each channel times its `gains` (what it gives left and right).
    pub fn read(&self, bytes: &[u8], gains: &[[f32; 2]], out: &mut Vec<[f32; 2]>) {
        let size = self.format.size();
        if self.map.len() == 2 && gains == [[1.0, 0.0], [0.0, 1.0]] {
            out.extend(bytes.chunks_exact(size * 2).map(|f| [self.format.read(f), self.format.read(&f[size..])]));
            return;
        }
        out.extend(bytes.chunks_exact(self.frame()).map(|f| {
            f.chunks_exact(size).zip(gains).fold([0.0; 2], |a, (s, g)| {
                let v = self.format.read(s);
                [a[0] + v * g[0], a[1] + v * g[1]]
            })
        }));
    }

    /// Stereo `frames` written after `out` for a program that records.
    pub fn write(&self, frames: &[[f32; 2]], out: &mut Vec<u8>) {
        for f in frames {
            for (i, p) in self.map.iter().enumerate() {
                let v = match p {
                    7 => 0.0,
                    _ if self.map.len() == 1 => (f[0] + f[1]) * 0.5,
                    0 | 3 | 4 | 44 | 47 | 50 => (f[0] + f[1]) * 0.5,
                    1 | 5 | 8 | 10 | 45 | 48 => f[0],
                    2 | 6 | 9 | 11 | 46 | 49 => f[1],
                    _ => f[i % 2],
                };
                self.format.write(v, out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every format gives back what it was given, as near as its bits allow; 16 bits exactly.
    #[test]
    fn there_and_back() {
        for (f, name) in ALL {
            assert_eq!((Format::of(f as u8), Format::named(name)), (Some(f), Some(f)));
            let near = match f {
                U8 => 0.005,
                ALaw | ULaw => 0.04,
                S16Le | S16Be => 0.00002,
                _ => 1e-6,
            };
            for i in -20..=20 {
                let v = i as f32 / 20.0 * 0.95;
                let mut b = Vec::new();
                f.write(v, &mut b);
                assert_eq!(b.len(), f.size());
                assert!((f.read(&b) - v).abs() <= near, "{name} {v}: {}", f.read(&b));
            }
            // past full and no number: held, never turned round
            let mut b = Vec::new();
            f.write(9.0, &mut b);
            assert!(f.read(&b) > 0.9, "{name}");
            f.write(f32::NAN, &mut b);
        }
        for v in i16::MIN..=i16::MAX {
            assert_eq!(s16(S16Le.read(&v.to_le_bytes())), v);
        }
        assert_eq!(Format::of(13), None);
        assert_eq!(F32Le.read(&f32::NAN.to_le_bytes()), 0.0);
        assert_eq!(F32Le.read(&1e30f32.to_le_bytes()), 8.0);
        // G.711's ends
        assert_eq!((ulaw(0x00), ulaw(0x80), ulaw(0xFF), alaw(0x2A), alaw(0xAA)), (-32124, 32124, 0, -32256, 32256));
    }

    #[test]
    fn channels_made_two() {
        let six = Spec::new(5, 6, 48_000, &usual(6)).unwrap();
        let mut b = Vec::new();
        for v in [0.1f32, 0.2, 0.3, 1.0, 0.4, 0.5] {
            b.extend(v.to_le_bytes());
        }
        let mut out = Vec::new();
        six.read(&b, &six.sides(), &mut out);
        let h = std::f32::consts::FRAC_1_SQRT_2;
        assert!((out[0][0] - (0.1 + 0.7 * h)).abs() < 1e-6 && (out[0][1] - (0.2 + 0.8 * h)).abs() < 1e-6, "{out:?}");
        let mono = Spec::new(3, 1, 8000, &[MONO]).unwrap();
        out.clear();
        mono.read(&[0, 0x40, 1], &mono.sides(), &mut out);
        assert_eq!(out, [[0.5, 0.5]], "half a frame is no frame");
        let mut b = Vec::new();
        mono.write(&[[0.5, 0.25]], &mut b);
        assert_eq!(b, 12288i16.to_le_bytes());
        for n in 1..=32 {
            assert_eq!(usual(n).len(), n as usize);
            assert!(Spec::new(3, n, 48_000, &usual(n)).is_some(), "{n}");
        }
    }

    #[test]
    fn what_is_no_sound() {
        for (f, c, r, m) in [(13, 2, 48_000, &[1u8, 2][..]), (3, 0, 48_000, &[]), (3, 33, 48_000, &[1; 33]), (3, 2, 48_000, &[1]), (3, 2, 0, &[1, 2]), (3, 2, 384_001, &[1, 2]), (3, 2, 48_000, &[1, 51])] {
            assert_eq!(Spec::new(f, c, r, m), None);
        }
        for p in 0..POSITIONS {
            assert_eq!(position(&position_name(p)), Some(p));
        }
        assert_eq!((position("aux32"), position("nowhere")), (None, None));
    }
}
