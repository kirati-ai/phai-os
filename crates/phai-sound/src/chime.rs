//! เสียงของระบบ: Phai OS's own system sounds (signing in, the screen locked and unlocked, a notice,
//! a warning...), made here from nothing but waves and noise: nothing recorded, nothing copied.
//!
//! The owner chose them by ear on 2026-12-13 from ten drafts: "ลมผ่านป่าไผ่" (wind through a bamboo
//! grove) - a breath of wind, a soft chord, wooden bamboo notes - with the strong bass ("เบสมาก").
//! The drafts were made in Python (numpy) and listened to; this is the same recipe in Rust, step for
//! step, so what the CD carries is what was chosen: the same voices, room and loudness (the noise
//! differs sample by sample, as any two gusts of wind do).
//!
//! Every sound is equally loud (-23 dB RMS) and never above -6 dB at its peak: a system sound is
//! never loud. [`render`] makes one as 48 kHz stereo; `phai-sound make DIR` writes them all as WAV
//! at the CD's build, and `phai-sound play ID` plays one (src/main.rs).

use std::f64::consts::PI;

/// The rate every sound is made at.
pub const RATE: u32 = 48000;
const R: f64 = RATE as f64;

/// One system sound: its file's name (ASCII, for the CD's files), its name for people (Thai), and
/// whether it may be skipped when another sound has just played (a notice, not a sign-in).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Event {
    pub id: &'static str,
    pub thai: &'static str,
    pub skippable: bool,
}

/// Every system sound, in the order the drafts were heard.
pub const EVENTS: [Event; 11] = [
    Event { id: "login", thai: "เข้าระบบ", skippable: false },
    Event { id: "logout", thai: "ออกจากระบบ", skippable: false },
    Event { id: "unlock", thai: "ปลดล็อก", skippable: false },
    Event { id: "lock", thai: "ล็อกจอ", skippable: false },
    Event { id: "notice", thai: "แจ้งเตือน", skippable: true },
    Event { id: "mail", thai: "จดหมายใหม่", skippable: true },
    Event { id: "warning", thai: "คำเตือน", skippable: true },
    Event { id: "error", thai: "ผิดพลาด", skippable: true },
    Event { id: "plug", thai: "เสียบอุปกรณ์", skippable: true },
    Event { id: "unplug", thai: "ถอดอุปกรณ์", skippable: true },
    Event { id: "battery-low", thai: "แบตเตอรี่ใกล้หมด", skippable: false },
];

/// The longest the shutdown sound may be: the machine waits for it before the screen goes dark.
pub const SHUTDOWN_MAX_SECONDS: f64 = 2.0;

/// Drafts of the shutdown sound for the owner to choose by ear (the owner, 2026-12-21: "น่าจะมีเสียงตอนปิดเครื่อง
/// ด้วย", then "เอาเสียงตอนปิดเครื่องมาให้เลือกหน่อย"): the id [`render`] takes, its letter, what it is. The one
/// chosen becomes the event `shutdown`; until then none is on the CD (`phai-sound drafts DIR` writes them).
pub const SHUTDOWN_DRAFTS: [(&str, &str, &str); 4] = [
    ("shutdown-1", "ก", "the sign-in sound going down: wind, chord, strong bass, bamboo C6 G5 E5 C5 falling (1.8 s)"),
    ("shutdown-2", "ข", "wind fading out over a soft low C, one quiet bamboo G4 (1.9 s)"),
    ("shutdown-3", "ค", "two bamboo knocks descending G5 to C5 over a light bass (1.2 s)"),
    ("shutdown-4", "ง", "a short sign-in chord resolving down, G to C, with a last bamboo E5 (2.0 s)"),
];

/// The sound named `id`, if there is one (anything else, a path or a typo, is none).
pub fn event(id: &str) -> Option<Event> {
    EVENTS.iter().copied().find(|e| e.id == id)
}

// ---- noise -------------------------------------------------------------------------------------

/// xorshift64*: the same noise for the same seed, so a CD built twice carries the same sounds.
struct Noise(u64);

impl Noise {
    fn new(seed: u64) -> Noise {
        Noise(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// Uniform in (0, 1].
    fn unit(&mut self) -> f64 {
        ((self.next() >> 11) as f64 + 1.0) / (1u64 << 53) as f64
    }
    /// Normal, mean 0, deviation 1 (Box-Muller).
    fn normal(&mut self) -> f64 {
        let (a, b) = (self.unit(), self.unit());
        (-2.0 * a.ln()).sqrt() * (2.0 * PI * b).cos()
    }
}

// ---- notes -------------------------------------------------------------------------------------

/// A note's frequency, "C4" to "B6" (A4 = 440 Hz, equal tuning), as the drafts named them.
fn hz(note: &str) -> f64 {
    let b = note.as_bytes();
    let step = match b[0] {
        b'C' => -9,
        b'D' => -7,
        b'E' => -5,
        b'F' => -4,
        b'G' => -2,
        b'A' => 0,
        _ => 2,
    };
    let octave = (b[b.len() - 1] - b'0') as i32;
    440.0 * 2f64.powf((step + 12 * (octave - 4)) as f64 / 12.0)
}

fn len(d: f64) -> usize {
    (d * R) as usize
}

/// A running mean of `k` samples, centred (numpy's convolve(x, ones(k)/k, "same")).
fn boxcar(x: &[f64], k: usize) -> Vec<f64> {
    let mut sum = vec![0.0; x.len() + 1];
    for (i, v) in x.iter().enumerate() {
        sum[i + 1] = sum[i] + v;
    }
    // "same" is the full convolution from index (k-1)/2: output i sums x[i+a-(k-1) ..= i+a]
    let a = (k - 1) / 2;
    (0..x.len())
        .map(|i| {
            let lo = (i + a).saturating_sub(k - 1);
            let hi = (i + a + 1).min(x.len());
            (sum[hi] - sum[lo]) / k as f64
        })
        .collect()
}

// ---- voices (the drafts' own, logon10.py) -------------------------------------------------------

/// The wind: a band of noise (a short running mean less a long one), swelling and fading.
fn wind(d: f64, n: &mut Noise) -> Vec<f64> {
    let x: Vec<f64> = (0..len(d)).map(|_| n.normal()).collect();
    let (a, b) = (boxcar(&x, 60), boxcar(&x, 400));
    (0..x.len())
        .map(|i| {
            let t = i as f64 / R;
            (a[i] - b[i]) * (PI * t / d).sin().powi(2) * 3.0
        })
        .collect()
}

/// The soft chord: each note with a faint octave just apart, rising and falling.
fn pad(notes: &[f64], d: f64) -> Vec<f64> {
    (0..len(d))
        .map(|i| {
            let t = i as f64 / R;
            let s: f64 = notes.iter().map(|f| (2.0 * PI * f * t).sin() + 0.3 * (2.0 * PI * f * 2.003 * t).sin()).sum();
            s * (PI * (t / d).clamp(0.0, 1.0)).sin().powf(1.5)
        })
        .collect()
}

/// A bamboo note (the ponglang's voice): the tone and a hollow third partial, struck, dying away.
fn bamboo(f: f64, d: f64) -> Vec<f64> {
    (0..len(d))
        .map(|i| {
            let t = i as f64 / R;
            let s = (2.0 * PI * f * t).sin() + 0.25 * (2.0 * PI * 3.0 * f * t).sin() * (-t * 12.0).exp();
            s * (1.0 - (-t / 0.002).exp()) * (-t * 3.2).exp()
        })
        .collect()
}

/// The bass (the owner, 2026-12-13: "เพิ่มเสียง base หน่อย", then "เบสมาก"): the low note with its
/// 2nd and 3rd harmonics, so a notebook's small speakers still carry it.
fn bass(f: f64, d: f64) -> Vec<f64> {
    (0..len(d))
        .map(|i| {
            let t = i as f64 / R;
            let s = (2.0 * PI * f * t).sin() + 0.45 * (2.0 * PI * 2.0 * f * t).sin() + 0.15 * (2.0 * PI * 3.0 * f * t).sin();
            s * (t / 0.12).clamp(0.0, 1.0) * (-t * 0.9).exp() * ((d - t) / 0.4).clamp(0.0, 1.0)
        })
        .collect()
}

/// How strong the bass is under every chord: "เบสมาก" (the drafts' 1.0; 0.35 and 0.6 were the others).
pub const BASS: f64 = 1.0;

// ---- putting together --------------------------------------------------------------------------

/// Two channels being filled.
struct Take {
    l: Vec<f64>,
    r: Vec<f64>,
}

impl Take {
    fn new(d: f64) -> Take {
        Take { l: vec![0.0; len(d)], r: vec![0.0; len(d)] }
    }
    /// `s` from `start` seconds, at `gain`, `pan` 0 (left) to 1 (right).
    fn put(&mut self, start: f64, s: &[f64], gain: f64, pan: f64) {
        let o = len(start);
        let (gl, gr) = ((1.0 - pan).sqrt() * gain, pan.sqrt() * gain);
        for (i, v) in s.iter().enumerate() {
            if o + i >= self.l.len() {
                break;
            }
            self.l[o + i] += v * gl;
            self.r[o + i] += v * gr;
        }
    }
}

/// One of the shorter sounds: wind (`breeze`), a chord with its bass, bamboo notes over them.
struct Recipe<'a> {
    total: f64,
    notes: &'a [(f64, &'a str, f64)],
    chord: &'a [&'a str],
    breeze: f64,
    chord_gain: f64,
    low: Option<&'a str>,
    low_gain: f64,
}

fn grove(r: &Recipe, n: &mut Noise) -> Take {
    let mut t = Take::new(r.total);
    if r.breeze > 0.0 {
        t.put(0.0, &wind(r.total - 0.05, n), r.breeze, 0.5);
    }
    if !r.chord.is_empty() {
        let fs: Vec<f64> = r.chord.iter().map(|c| hz(c)).collect();
        t.put(0.05, &pad(&fs, r.total - 0.1), r.chord_gain, 0.5);
    }
    if let Some(low) = r.low {
        t.put(0.03, &bass(hz(low), r.total - 0.05), BASS * r.low_gain, 0.5);
    }
    for &(st, note, pan) in r.notes {
        t.put(st, &bamboo(hz(note), 1.2f64.min(r.total - st)), 0.7, pan);
    }
    t
}

/// The sign-in sound: the chosen draft ("10 · ลมผ่านป่าไผ่", round 1) with its bass.
fn signin(n: &mut Noise) -> Take {
    let mut t = Take::new(3.6);
    t.put(0.0, &wind(3.5, n), 0.25, 0.5);
    t.put(0.3, &pad(&[hz("C4"), hz("G4"), hz("E5")], 3.2), 0.4, 0.5);
    t.put(0.25, &bass(hz("C2"), 3.3), BASS, 0.5);
    for (i, (note, pan)) in [("G5", 0.3), ("E5", 0.7), ("C6", 0.5)].into_iter().enumerate() {
        t.put(0.6 + i as f64 * 0.35, &bamboo(hz(note), 1.2), 0.7, pan);
    }
    t
}

/// ปิดเครื่อง ง: the sign-in sound's chord, short, then resolving down (G to C) on the strong bass, a last
/// bamboo note over it.
fn resolve(n: &mut Noise) -> Take {
    let mut t = Take::new(2.0);
    t.put(0.0, &wind(1.9, n), 0.18, 0.5);
    t.put(0.05, &pad(&[hz("G3"), hz("D4"), hz("B4")], 0.95), 0.35, 0.5);
    t.put(0.05, &bass(hz("G2"), 0.95), BASS * 0.8, 0.5);
    t.put(0.8, &pad(&[hz("C4"), hz("G4"), hz("E5")], 1.15), 0.4, 0.5);
    t.put(0.8, &bass(hz("C2"), 1.15), BASS, 0.5);
    t.put(0.9, &bamboo(hz("E5"), 1.05), 0.6, 0.5);
    t
}

fn take(id: &str, n: &mut Noise) -> Option<Take> {
    let r = |total, notes, chord, breeze, chord_gain, low, low_gain| Recipe { total, notes, chord, breeze, chord_gain, low, low_gain };
    let t = match id {
        "login" => signin(n),
        "logout" => grove(&r(2.8, &[(0.3, "C6", 0.5), (0.62, "E5", 0.7), (0.94, "G4", 0.3)], &["C4", "G4", "C5"], 0.25, 0.4, Some("C2"), 1.0), n),
        "unlock" => grove(&r(1.5, &[(0.12, "E5", 0.4), (0.36, "C6", 0.6)], &["C4", "G4"], 0.15, 0.3, Some("C2"), 0.5), n),
        "lock" => grove(&r(1.3, &[(0.08, "C6", 0.6), (0.32, "E5", 0.4)], &["C4", "G4"], 0.12, 0.25, Some("C2"), 0.5), n),
        "notice" => grove(&r(1.0, &[(0.04, "G5", 0.45), (0.2, "C6", 0.55)], &[], 0.06, 0.4, None, 0.0), n),
        "mail" => grove(&r(1.3, &[(0.04, "E5", 0.4), (0.18, "G5", 0.5), (0.32, "C6", 0.6)], &[], 0.06, 0.4, None, 0.0), n),
        "warning" => grove(&r(1.1, &[(0.04, "A4", 0.45), (0.3, "A4", 0.55)], &["A3", "E4"], 0.05, 0.3, Some("A1"), 0.5), n),
        "error" => grove(&r(1.3, &[(0.04, "D5", 0.45), (0.3, "A4", 0.55)], &["D3", "A3"], 0.05, 0.35, Some("D2"), 0.3), n),
        "plug" => grove(&r(0.75, &[(0.02, "C5", 0.4), (0.14, "G5", 0.6)], &[], 0.0, 0.4, None, 0.0), n),
        "unplug" => grove(&r(0.75, &[(0.02, "G5", 0.6), (0.14, "C5", 0.4)], &[], 0.0, 0.4, None, 0.0), n),
        // ปิดเครื่อง, the drafts (SHUTDOWN_DRAFTS)
        "shutdown-2" => grove(&r(1.9, &[(0.5, "G4", 0.5)], &["C4"], 0.4, 0.2, Some("C2"), 0.8), n),
        "shutdown-3" => grove(&r(1.2, &[(0.05, "G5", 0.4), (0.35, "C5", 0.6)], &[], 0.05, 0.3, Some("C2"), 0.4), n),
        "shutdown-4" => resolve(n),
        "shutdown-1" => grove(&r(1.8, &[(0.08, "C6", 0.55), (0.36, "G5", 0.45), (0.64, "E5", 0.55), (0.92, "C5", 0.5)], &["C4", "G4"], 0.2, 0.35, Some("C2"), 1.0), n),
        "battery-low" => grove(&r(1.6, &[(0.04, "G5", 0.5), (0.36, "E5", 0.5), (0.68, "C5", 0.5)], &["C4"], 0.04, 0.2, Some("C2"), 0.6), n),
        _ => return None,
    };
    Some(t)
}

// ---- the room ----------------------------------------------------------------------------------

/// An in-place radix-2 FFT (Cooley-Tukey); `inverse` without the 1/n (the caller divides).
fn fft(re: &mut [f64], im: &mut [f64], inverse: bool) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut size = 2;
    while size <= n {
        let a = if inverse { 2.0 } else { -2.0 } * PI / size as f64;
        let (wr, wi) = (a.cos(), a.sin());
        for start in (0..n).step_by(size) {
            let (mut cr, mut ci) = (1.0, 0.0);
            for k in 0..size / 2 {
                let (p, q) = (start + k, start + k + size / 2);
                let (tr, ti) = (re[q] * cr - im[q] * ci, re[q] * ci + im[q] * cr);
                re[q] = re[p] - tr;
                im[q] = im[p] - ti;
                re[p] += tr;
                im[p] += ti;
                let c = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = c;
            }
        }
        size <<= 1;
    }
}

/// `x` heard through `ir` (as long as `x`), by FFT.
fn convolve(x: &[f64], ir: &[f64]) -> Vec<f64> {
    let n = (x.len() + ir.len()).next_power_of_two();
    let (mut ar, mut ai) = (vec![0.0; n], vec![0.0; n]);
    let (mut br, mut bi) = (vec![0.0; n], vec![0.0; n]);
    ar[..x.len()].copy_from_slice(x);
    br[..ir.len()].copy_from_slice(ir);
    fft(&mut ar, &mut ai, false);
    fft(&mut br, &mut bi, false);
    for i in 0..n {
        let (r, m) = (ar[i] * br[i] - ai[i] * bi[i], ar[i] * bi[i] + ai[i] * br[i]);
        ar[i] = r;
        ai[i] = m;
    }
    fft(&mut ar, &mut ai, true);
    ar.truncate(x.len());
    ar.iter().map(|v| v / n as f64).collect()
}

/// The room: noise dying away over `size` seconds, a little smoothed, one for each ear; `wet` of it.
fn room(t: &mut Take, n: &mut Noise, size: f64, wet: f64) {
    for ch in 0..2 {
        let raw: Vec<f64> = (0..len(size)).map(|i| n.normal() * (-(i as f64 / R) * 6.0 / size).exp()).collect();
        let mut ir = boxcar(&raw, 6);
        let e = ir.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-12);
        ir.iter_mut().for_each(|v| *v /= e);
        let x = if ch == 0 { &mut t.l } else { &mut t.r };
        let y = convolve(x, &ir);
        for (a, b) in x.iter_mut().zip(y) {
            *a += wet * b;
        }
    }
}

/// The sound `id` (one of [`EVENTS`]): 48 kHz stereo, interleaved, -1 to 1. None for an unknown id.
pub fn render(id: &str) -> Option<Vec<f32>> {
    let seed = id.bytes().fold(7u64, |h, b| h.wrapping_mul(131).wrapping_add(u64::from(b)));
    let mut n = Noise::new(seed);
    let mut t = take(id, &mut n)?;
    room(&mut t, &mut n, 0.9, 0.22);
    // the end fades over 0.12 s
    let total = t.l.len();
    let fade = len(0.12).min(total);
    for i in 0..fade {
        let g = i as f64 / fade as f64;
        t.l[total - 1 - i] *= g;
        t.r[total - 1 - i] *= g;
    }
    // equally loud: -23 dB RMS of the middle (L+R)/2, then never above -6 dB (0.5) at the peak
    let rms = (t.l.iter().zip(&t.r).map(|(a, b)| ((a + b) / 2.0).powi(2)).sum::<f64>() / total.max(1) as f64).sqrt();
    let mut k = if rms > 0.0 { 10f64.powf(-23.0 / 20.0) / rms } else { 1.0 };
    let peak = t.l.iter().chain(&t.r).fold(0.0f64, |m, v| m.max(v.abs())) * k;
    if peak > 0.5 {
        k *= 0.5 / peak;
    }
    Some(t.l.iter().zip(&t.r).flat_map(|(a, b)| [(a * k) as f32, (b * k) as f32]).collect())
}

// ---- WAV ---------------------------------------------------------------------------------------

/// The sound as a WAV file: RIFF, PCM 16-bit, 48 kHz, stereo.
pub fn wav(frames: &[f32]) -> Vec<u8> {
    wav_at(frames, RATE)
}

/// The sound as a WAV file at `rate` (stereo, 16-bit): for drafts heard on another computer (44.1 kHz).
pub fn wav_at(frames: &[f32], rate: u32) -> Vec<u8> {
    let data = frames.len() * 2;
    let mut b = Vec::with_capacity(44 + data);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&((36 + data) as u32).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * 4).to_le_bytes());
    b.extend_from_slice(&4u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(data as u32).to_le_bytes());
    for v in frames {
        b.extend_from_slice(&((v.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
    }
    b
}

/// A WAV written by [`wav`] read back: its frames, -1 to 1. Anything else (another format, a
/// short or damaged file, a chunk that claims more than the file holds) is an error, never a panic.
pub fn read_wav(b: &[u8]) -> Result<Vec<f32>, String> {
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err("not a WAV file".into());
    }
    let u16_at = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
    let u32_at = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let mut at = 12;
    let mut format_ok = false;
    while at + 8 <= b.len() {
        let size = u32_at(at + 4) as usize;
        let body = at + 8;
        let end = body.checked_add(size).filter(|&e| e <= b.len()).ok_or("a chunk runs past the end of the file")?;
        match &b[at..at + 4] {
            b"fmt " if size >= 16 => {
                format_ok = u16_at(body) == 1 && u16_at(body + 2) == 2 && u32_at(body + 4) == RATE && u16_at(body + 14) == 16;
                if !format_ok {
                    return Err("not 16-bit 48 kHz stereo PCM".into());
                }
            }
            b"data" => {
                if !format_ok {
                    return Err("data before its format".into());
                }
                return Ok(b[body..end - (size % 4)].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect());
            }
            _ => {}
        }
        at = end + (size & 1);
    }
    Err("no sound in the file".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db(v: f64) -> f64 {
        20.0 * v.log10()
    }

    fn rms(x: &[f32]) -> f64 {
        let n = x.len() / 2;
        (x.chunks_exact(2).map(|c| ((c[0] as f64 + c[1] as f64) / 2.0).powi(2)).sum::<f64>() / n as f64).sqrt()
    }

    #[test]
    fn every_sound_is_as_long_as_its_recipe_equally_loud_and_never_above_minus_6_db() {
        let lengths = [3.6, 2.8, 1.5, 1.3, 1.0, 1.3, 1.1, 1.3, 0.75, 0.75, 1.6, 1.8];
        for (e, secs) in EVENTS.iter().zip(lengths) {
            let x = render(e.id).unwrap();
            assert_eq!(x.len(), len(secs) * 2, "{}", e.id);
            assert!(x.iter().all(|v| v.is_finite()), "{}", e.id);
            let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs())) as f64;
            assert!(peak <= 0.5 + 1e-6, "{}: peak {:.1} dB", e.id, db(peak));
            // -23 dB RMS unless the peak held it lower (the drafts: -23.0 for every one)
            let r = db(rms(&x));
            assert!(r <= -22.9 && r > -27.0, "{}: {r:.1} dB RMS", e.id);
            // it starts at once and ends in silence
            assert!(x[x.len() - 2].abs() < 1e-3 && x[x.len() - 1].abs() < 1e-3, "{}", e.id);
        }
    }

    /// Every shutdown draft: made the same every time from its recipe, no longer than the machine waits
    /// for it, as loud as the other sounds and never above -6 dB, each different.
    #[test]
    fn the_shutdown_drafts_are_short_equal_and_the_same_every_time() {
        let mut all = vec![];
        for (id, _, _) in SHUTDOWN_DRAFTS {
            let x = render(id).unwrap();
            assert_eq!(render(id).unwrap(), x, "{id}");
            let secs = x.len() as f64 / 2.0 / RATE as f64;
            assert!(secs <= SHUTDOWN_MAX_SECONDS, "{id}: {secs} s");
            assert!(x.iter().fold(0.0f32, |m, v| m.max(v.abs())) <= 0.5 + 1e-6, "{id}");
            let r = db(rms(&x));
            assert!(r <= -22.9 && r > -27.0, "{id}: {r:.1} dB RMS");
            assert!(!all.contains(&x), "{id} is another's");
            all.push(x);
        }
        // not on the CD until one is chosen
        assert!(EVENTS.iter().all(|e| !e.id.starts_with("shutdown")));
        let w = wav_at(&all[0], 44100);
        assert_eq!(u32::from_le_bytes([w[24], w[25], w[26], w[27]]), 44100);
    }

    #[test]
    fn the_same_sound_every_time_so_two_builds_of_a_cd_agree() {
        assert_eq!(render("unlock"), render("unlock"));
        assert_ne!(render("lock"), render("unlock"));
    }

    #[test]
    fn the_sign_in_sound_carries_the_strong_bass_the_owner_chose() {
        // the drafts measured 43 % of "เบสมาก"'s energy below 200 Hz (23 % for the middle one)
        let x = render("login").unwrap();
        let mono: Vec<f64> = x.chunks_exact(2).map(|c| (c[0] as f64 + c[1] as f64) / 2.0).collect();
        let n = mono.len().next_power_of_two();
        let (mut re, mut im) = (vec![0.0; n], vec![0.0; n]);
        re[..mono.len()].copy_from_slice(&mono);
        fft(&mut re, &mut im, false);
        let power = |i: usize| re[i] * re[i] + im[i] * im[i];
        let cut = 200 * n / RATE as usize;
        let low: f64 = (1..cut).map(power).sum();
        let all: f64 = (1..n / 2).map(power).sum();
        let share = low / all;
        assert!((0.33..0.55).contains(&share), "{:.0} % below 200 Hz", share * 100.0);
    }

    #[test]
    fn the_fft_convolves_as_the_sum_does() {
        let x = [1.0, 2.0, 0.0, -1.0, 3.0];
        let h = [0.5, 0.25, -0.5];
        let got = convolve(&x, &h);
        let want: Vec<f64> = (0..x.len()).map(|i| (0..h.len()).filter(|&k| k <= i).map(|k| x[i - k] * h[k]).sum()).collect();
        for (g, w) in got.iter().zip(want) {
            assert!((g - w).abs() < 1e-9, "{g} {w}");
        }
    }

    #[test]
    fn a_running_mean_as_numpy_same_gives_it() {
        // numpy.convolve([1..6], ones(3)/3, "same") = [1, 2, 3, 4, 5, 11/3]
        let got = boxcar(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], 3);
        let want = [1.0, 2.0, 3.0, 4.0, 5.0, 11.0 / 3.0];
        for (g, w) in got.iter().zip(want) {
            assert!((g - w).abs() < 1e-12, "{got:?}");
        }
    }

    #[test]
    fn a_wav_reads_back_as_it_was_written_and_a_bad_one_is_an_error() {
        let x = render("plug").unwrap();
        let b = wav(&x);
        assert_eq!(b.len(), 44 + x.len() * 2);
        let back = read_wav(&b).unwrap();
        assert_eq!(back.len(), x.len());
        assert!(back.iter().zip(&x).all(|(a, b)| (a - b).abs() < 1.0 / 16384.0));
        // what if: cut short, another format, nonsense, a chunk claiming more than the file
        assert!(read_wav(&b[..30]).is_err());
        assert!(read_wav(b"RIFF\0\0\0\0WAVE").is_err());
        assert!(read_wav(&[0u8; 100]).is_err());
        let mut lying = b.clone();
        lying[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(read_wav(&lying).is_err());
        let mut mono = b.clone();
        mono[22] = 1;
        assert!(read_wav(&mono).is_err());
    }

    #[test]
    fn only_the_known_names_are_sounds() {
        assert!(event("login").is_some());
        for bad in ["", "../etc/passwd", "LOGIN", "login.wav", "/usr/share/sounds/phai/login"] {
            assert!(event(bad).is_none() && render(bad).is_none(), "{bad}");
        }
    }
}
