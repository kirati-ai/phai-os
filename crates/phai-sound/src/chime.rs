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

/// The longest a startup sound of the pairs may be.
pub const STARTUP_MAX_SECONDS: f64 = 3.0;

/// Pairs of drafts for the startup and shutdown sounds, for the owner to choose by ear (the owner, 2026-12-21: the sounds
/// were "คล้ายกับ windows เกินไป", then "เอา ระนาด กับ ขลุ่ย มาให้เลือกสักอย่างละ 3 แบบ"): Thai bamboo and wood, not synth pads;
/// a pentatonic scale (C D E G A). Each is `ID-startup` and `ID-shutdown` for [`render`] (the shutdown the same instrument
/// falling), its name, what it is. The pair chosen becomes `login` and the event `shutdown`; until then none is on the
/// CD (`phai-sound drafts DIR` writes them).
pub const PAIRS: [(&str, &str, &str); 6] = [
    ("r1", "ระนาด 1", "ranat ek: a bright quick run up, a ringing last note struck in octaves; down to a low octave"),
    ("r2", "ระนาด 2", "ranat ek: a slower phrase, the last note rolled (two mallets in octaves, tremolo) and ringing"),
    ("r3", "ระนาด 3", "ranat ek: two bars struck together (a fifth, then a sixth), each with a soft echo"),
    ("k1", "ขลุ่ย 1", "khlui: a short breathy rising phrase, vibrato on the last note; falling to rest"),
    ("k2", "ขลุ่ย 2", "khlui: grace notes, slides and a turn between the notes, Thai style"),
    ("k3", "ขลุ่ย 3", "khlui over a soft bamboo knock pulse (two woods, tok-tak)"),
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

// ---- Thai voices: ระนาดเอก, ขลุ่ย, the bamboo knock (PAIRS) ------------------------------------------

/// A bar of the ระนาดเอก (ranat ek) struck by a hard mallet: the tone, the 4th partial a tuned bar is
/// cut to (about 3.9 times), a weaker inharmonic one, the higher ones dying faster, and the click of
/// the mallet (a few ms of noise). `ring`: how long it sounds (the last note of a phrase longer).
fn ranat(f: f64, d: f64, ring: f64, n: &mut Noise) -> Vec<f64> {
    let k = 1.0 / ring.max(0.05);
    (0..len(d))
        .map(|i| {
            let t = i as f64 / R;
            let tone = (2.0 * PI * f * t).sin() * (-t * k).exp()
                + 0.32 * (2.0 * PI * 3.92 * f * t).sin() * (-t * k * 3.5).exp()
                + 0.10 * (2.0 * PI * 2.76 * f * t).sin() * (-t * k * 5.0).exp();
            let click = n.normal() * (-t / 0.0025).exp() * 0.35;
            (tone + click) * (1.0 - (-t / 0.0008).exp())
        })
        .collect()
}

/// A note of a ranat phrase: when, which, how loud, how long it rings.
type Strike<'a> = (f64, &'a str, f64, f64);

/// A ranat phrase. ระนาดเอก plays in octaves (ตีคู่แปด) where `octave` is set: a quieter bar an octave
/// below with each note.
fn ranat_phrase(t: &mut Take, notes: &[Strike], octave: bool, n: &mut Noise) {
    let total = t.l.len() as f64 / R;
    for (i, &(st, note, gain, ring)) in notes.iter().enumerate() {
        let d = (total - st).max(0.0);
        let pan = 0.35 + 0.3 * ((i * 7) % 5) as f64 / 4.0;
        t.put(st, &ranat(hz(note), d, ring, n), gain, pan);
        if octave {
            t.put(st, &ranat(hz(note) / 2.0, d, ring * 1.2, n), gain * 0.45, 1.0 - pan);
        }
    }
}

/// The roll (ระนาดรัว): the two mallets in octaves, `rate` strikes a second, from `start` for `d`
/// seconds, softening, then the last strike left to ring.
fn ranat_roll(t: &mut Take, note: &str, start: f64, d: f64, rate: f64, gain: f64, n: &mut Noise) {
    let total = t.l.len() as f64 / R;
    let count = (d * rate) as usize;
    for i in 0..=count {
        let st = start + i as f64 / rate;
        let last = i == count;
        let g = gain * (1.0 - 0.45 * i as f64 / count.max(1) as f64) * if last { 1.25 } else { 1.0 };
        let f = if i % 2 == 0 { hz(note) } else { hz(note) / 2.0 };
        let ring = if last { 0.9 } else { 0.25 };
        t.put(st, &ranat(f, (total - st).max(0.0), ring, n), g * if i % 2 == 0 { 1.0 } else { 0.6 }, if i % 2 == 0 { 0.4 } else { 0.6 });
    }
}

/// A note of a khlui phrase: when, which, how long, and where its pitch comes from: a grace note
/// (`from` another note, sliding over `glide` seconds) or the note before (`from` empty).
type Blow<'a> = (f64, &'a str, f64, &'a str, f64);

/// The ขลุ่ย (khlui, a bamboo flute): one breath through a phrase, legato. The tone (a soft fundamental,
/// a little 2nd and 3rd), its breath (a band of noise, strongest at each note's start, the chiff),
/// vibrato growing on a held note, and the pitch sliding between notes as `Blow` says.
fn khlui(notes: &[Blow], d: f64, n: &mut Noise) -> Vec<f64> {
    let total = len(d);
    let raw: Vec<f64> = (0..total).map(|_| n.normal()).collect();
    let (a, b) = (boxcar(&raw, 4), boxcar(&raw, 24));
    let end = notes.last().map(|x| x.0 + x.2).unwrap_or(0.0);
    let begin = notes.first().map(|x| x.0).unwrap_or(0.0);
    let mut phase = 0.0;
    let mut out = Vec::with_capacity(total);
    let mut seg = 0;
    for i in 0..total {
        let t = i as f64 / R;
        while seg + 1 < notes.len() && t >= notes[seg + 1].0 {
            seg += 1;
        }
        let (st, note, _, from, glide) = notes[seg];
        let target = hz(note);
        let source = if !from.is_empty() {
            hz(from)
        } else if seg > 0 {
            hz(notes[seg - 1].1)
        } else {
            target
        };
        let into = t - st;
        let mut f = if glide > 0.0 && into < glide {
            let x = (into / glide).clamp(0.0, 1.0);
            let x = x * x * (3.0 - 2.0 * x);
            source * (target / source).powf(x)
        } else {
            target
        };
        // vibrato, after a quarter second on the note
        let held = (into - 0.25).max(0.0);
        f *= 1.0 + 0.006 * (held / 0.3).min(1.0) * (2.0 * PI * 5.3 * t).sin();
        phase += 2.0 * PI * f / R;
        // the breath: in at the phrase's start, out at its end, a dip at each new note (tongued lightly)
        let env = ((t - begin) / 0.07).clamp(0.0, 1.0) * ((end - t) / 0.28).clamp(0.0, 1.0) * (1.0 - 0.3 * (-into / 0.035).exp() * if seg > 0 { 1.0 } else { 0.0 });
        let chiff = 1.0 + 2.2 * (-into / 0.05).exp();
        let tone = phase.sin() + 0.16 * (2.0 * phase).sin() + 0.07 * (3.0 * phase).sin();
        let breath = (a[i] - b[i]) * 0.45 * chiff;
        out.push((tone + breath) * env * if t < begin { 0.0 } else { 1.0 });
    }
    out
}

/// The bamboo knock (กรับ, a slit drum's tok): a short hollow tone, struck, gone in a tenth of a second.
fn knock(f: f64, d: f64) -> Vec<f64> {
    (0..len(d))
        .map(|i| {
            let t = i as f64 / R;
            let s = (2.0 * PI * f * t).sin() + 0.4 * (2.0 * PI * 2.32 * f * t).sin() * (-t * 60.0).exp();
            s * (1.0 - (-t / 0.0006).exp()) * (-t * 28.0).exp()
        })
        .collect()
}

/// One of the PAIRS: its startup (`up`) or its shutdown.
fn pair(id: &str, up: bool, n: &mut Noise) -> Option<Take> {
    let mut t = Take::new(if up { 2.8 } else { 1.95 });
    match (id, up) {
        // a bright run up, the last note in octaves, ringing
        ("r1", true) => {
            let run = ["C5", "D5", "E5", "G5", "A5", "C6", "D6"];
            let notes: Vec<Strike> = run.iter().enumerate().map(|(i, &x)| (0.05 + i as f64 * 0.075, x, 0.55, 0.22)).chain([(0.62, "E6", 0.8, 1.1)]).collect();
            ranat_phrase(&mut t, &notes, false, n);
            t.put(0.62, &ranat(hz("E5"), 2.1, 1.3, n), 0.5, 0.5);
        }
        ("r1", false) => {
            let run = ["E6", "D6", "C6", "A5", "G5", "E5", "D5"];
            let notes: Vec<Strike> = run.iter().enumerate().map(|(i, &x)| (0.04 + i as f64 * 0.075, x, 0.5, 0.2)).chain([(0.6, "C5", 0.75, 0.75)]).collect();
            ranat_phrase(&mut t, &notes, false, n);
            t.put(0.6, &ranat(hz("C4"), 1.3, 0.9, n), 0.55, 0.5);
        }
        // a slower phrase in octaves, the last note rolled
        ("r2", true) => {
            ranat_phrase(&mut t, &[(0.05, "E5", 0.55, 0.3), (0.27, "G5", 0.55, 0.3), (0.49, "A5", 0.55, 0.3)], true, n);
            ranat_roll(&mut t, "C6", 0.71, 1.0, 13.0, 0.42, n);
        }
        ("r2", false) => {
            ranat_phrase(&mut t, &[(0.04, "C6", 0.5, 0.25), (0.22, "A5", 0.5, 0.25), (0.40, "G5", 0.5, 0.25), (0.58, "E5", 0.5, 0.25)], true, n);
            ranat_roll(&mut t, "C5", 0.76, 0.55, 12.0, 0.42, n);
        }
        // two bars struck together, each with a soft echo
        ("r3", true) => {
            for (st, lo, hi, g) in [(0.05, "C5", "G5", 0.7), (0.4, "C5", "G5", 0.22), (0.85, "E5", "C6", 0.75), (1.2, "E5", "C6", 0.24), (1.55, "E5", "C6", 0.09)] {
                ranat_phrase(&mut t, &[(st, lo, g, 0.8), (st, hi, g * 0.85, 0.8)], false, n);
            }
        }
        ("r3", false) => {
            for (st, lo, hi, g) in [(0.04, "E5", "C6", 0.65), (0.36, "E5", "C6", 0.2), (0.7, "C4", "G4", 0.8), (1.02, "C4", "G4", 0.24), (1.34, "C4", "G4", 0.08)] {
                ranat_phrase(&mut t, &[(st, lo, g, 0.6), (st, hi, g * 0.85, 0.6)], false, n);
            }
        }
        // a short breathy rising phrase
        ("k1", true) => t.put(0.0, &khlui(&[(0.08, "G4", 0.34, "", 0.0), (0.42, "A4", 0.3, "", 0.06), (0.72, "C5", 0.3, "", 0.06), (1.02, "D5", 0.26, "", 0.06), (1.28, "G5", 1.15, "", 0.09)], 2.8, n), 0.6, 0.5),
        ("k1", false) => t.put(0.0, &khlui(&[(0.05, "D5", 0.3, "", 0.0), (0.35, "C5", 0.3, "", 0.07), (0.65, "A4", 0.3, "", 0.07), (0.95, "G4", 0.72, "", 0.1)], 1.95, n), 0.6, 0.5),
        // grace notes, slides and a turn
        ("k2", true) => t.put(0.0, &khlui(&[(0.08, "C5", 0.36, "A4", 0.1), (0.44, "D5", 0.24, "E5", 0.035), (0.68, "E5", 0.3, "", 0.13), (0.98, "G5", 0.12, "", 0.03), (1.1, "A5", 0.07, "", 0.02), (1.17, "G5", 0.07, "", 0.02), (1.24, "A5", 0.08, "", 0.02), (1.32, "G5", 1.0, "", 0.15)], 2.8, n), 0.6, 0.5),
        ("k2", false) => t.put(0.0, &khlui(&[(0.05, "A5", 0.3, "C6", 0.04), (0.35, "G5", 0.1, "", 0.03), (0.45, "A5", 0.06, "", 0.02), (0.51, "G5", 0.24, "", 0.03), (0.75, "E5", 0.3, "", 0.15), (1.05, "D5", 0.16, "", 0.05), (1.21, "C5", 0.52, "", 0.2)], 1.95, n), 0.6, 0.5),
        // over a soft knock pulse
        ("k3", true) => {
            for i in 0..6 {
                t.put(0.04 + i as f64 * 0.4, &knock(if i % 2 == 0 { 420.0 } else { 300.0 }, 0.3), 0.32 * if i == 5 { 0.6 } else { 1.0 }, if i % 2 == 0 { 0.35 } else { 0.65 });
            }
            t.put(0.0, &khlui(&[(0.06, "G4", 0.4, "", 0.0), (0.46, "C5", 0.4, "", 0.07), (0.86, "D5", 0.4, "", 0.07), (1.26, "E5", 0.4, "", 0.07), (1.66, "G5", 0.85, "", 0.1)], 2.8, n), 0.55, 0.5);
        }
        ("k3", false) => {
            for i in 0..4 {
                t.put(0.04 + i as f64 * 0.4, &knock(if i % 2 == 0 { 420.0 } else { 300.0 }, 0.3), 0.32 * (1.0 - 0.18 * i as f64), if i % 2 == 0 { 0.35 } else { 0.65 });
            }
            t.put(0.0, &khlui(&[(0.06, "G5", 0.4, "", 0.0), (0.46, "E5", 0.4, "", 0.07), (0.86, "D5", 0.4, "", 0.07), (1.26, "C5", 0.42, "", 0.08)], 1.95, n), 0.55, 0.5);
        }
        _ => return None,
    }
    Some(t)
}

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
        "battery-low" => grove(&r(1.6, &[(0.04, "G5", 0.5), (0.36, "E5", 0.5), (0.68, "C5", 0.5)], &["C4"], 0.04, 0.2, Some("C2"), 0.6), n),
        // the PAIRS: ID-startup, ID-shutdown
        other => {
            let (pid, which) = other.split_once('-')?;
            if !PAIRS.iter().any(|p| p.0 == pid) || !matches!(which, "startup" | "shutdown") {
                return None;
            }
            pair(pid, which == "startup", n)?
        }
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

    /// Every pair of drafts: made the same every time from its recipe, the startup no longer than 3 s and the
    /// shutdown than the machine waits for it, as loud as the other sounds and never above -6 dB, each different;
    /// anything else of the form ID-WHICH is no sound.
    #[test]
    fn the_pairs_are_short_equal_and_the_same_every_time() {
        let mut all = vec![];
        for (id, _, _) in PAIRS {
            for (which, max) in [("startup", STARTUP_MAX_SECONDS), ("shutdown", SHUTDOWN_MAX_SECONDS)] {
                let name = format!("{id}-{which}");
                let x = render(&name).unwrap();
                let secs = x.len() as f64 / 2.0 / RATE as f64;
                assert!(secs <= max, "{name}: {secs} s");
                assert!(x.iter().fold(0.0f32, |m, v| m.max(v.abs())) <= 0.5 + 1e-6, "{name}");
                let r = db(rms(&x));
                assert!(r <= -22.9 && r > -27.0, "{name}: {r:.1} dB RMS");
                assert!(x.iter().all(|v| v.is_finite()), "{name}");
                assert!(!all.contains(&x), "{name} is another's");
                all.push(x);
            }
        }
        // the same every time (one is enough: every recipe takes its noise from its name alone)
        assert_eq!(render("r2-startup").unwrap(), all[2]);
        for bad in ["r9-startup", "r1-", "-startup", "r1-login", "r1", "k1-shutdown-x", "shutdown-1"] {
            assert!(render(bad).is_none(), "{bad}");
        }
        // not on the CD until one is chosen
        assert!(EVENTS.iter().all(|e| e.id != "shutdown" && !PAIRS.iter().any(|p| e.id.starts_with(p.0))));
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
