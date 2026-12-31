//! A change of rate by a windowed sinc (Kaiser, polyphase): what a sound server needs, where the cubic curve of
//! [`phai_sound::mix::Rate`] would leave images of high notes to be heard.
//!
//! The way from one rate to another is `up / down` in lowest terms. With few enough steps ([`PHASES`]) each has a filter of its
//! own and the change is exact; with more, the filters lie [`PHASES`] apart and two are mixed.

/// The most filters kept.
const PHASES: usize = 512;
/// Frames of the filter on each side when nothing is lost to a lower rate.
const HALF: usize = 24;
/// The Kaiser window's shape: about 90 dB down outside.
const BETA: f64 = 8.96;
/// How much of the band is kept: the rest is the filter's slope.
const KEEP: f64 = 0.91;

#[derive(Debug, Clone)]
pub struct Resampler {
    from: u32,
    to: u32,
    up: u64,
    down: u64,
    /// Filters: `phases + 1` of `taps` each.
    filters: Vec<f32>,
    phases: usize,
    taps: usize,
    /// Input frames kept: those the next output needs, from its first.
    held: Vec<[f32; 2]>,
    /// Where the next output lies after the middle of the filter, in `1 / up` of an input frame.
    at: u64,
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// The modified Bessel function of the first kind, order 0.
fn bessel(x: f64) -> f64 {
    let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
    while term > sum * 1e-12 {
        term *= (x / (2.0 * k)).powi(2);
        sum += term;
        k += 1.0;
    }
    sum
}

impl Resampler {
    /// `None` when the rates are the same: nothing to do.
    pub fn new(from: u32, to: u32) -> Option<Resampler> {
        if from == to || from == 0 || to == 0 {
            return None;
        }
        let g = gcd(from as u64, to as u64);
        let (up, down) = (to as u64 / g, from as u64 / g);
        let phases = (up as usize).min(PHASES);
        // to a lower rate the filter is longer by as much, so that what the lower rate cannot carry is left out
        let shrink = (from as f64 / to as f64).max(1.0);
        let taps = Self::taps(from, to);
        let half = taps / 2;
        let cut = KEEP / shrink;
        let mut filters = vec![0.0f32; (phases + 1) * taps];
        let whole = bessel(BETA);
        for (p, f) in filters.chunks_exact_mut(taps).enumerate() {
            let shift = p as f64 / phases as f64;
            let mut sum = 0.0;
            let v: Vec<f64> = (0..taps)
                .map(|i| {
                    let x = i as f64 - (half as f64 - 1.0) - shift;
                    let w = x / half as f64;
                    let window = if w.abs() >= 1.0 { 0.0 } else { bessel(BETA * (1.0 - w * w).sqrt()) / whole };
                    let t = std::f64::consts::PI * x * cut;
                    let v = if t.abs() < 1e-9 { 1.0 } else { t.sin() / t } * window;
                    sum += v;
                    v
                })
                .collect();
            for (o, v) in f.iter_mut().zip(v) {
                *o = (v / sum) as f32;
            }
        }
        // silence before the first frame, so that it falls on the first output
        Some(Resampler { from, to, up, down, filters, phases, taps, held: vec![[0.0; 2]; half - 1], at: 0 })
    }

    /// Input frames each output frame is made of.
    pub fn taps(from: u32, to: u32) -> usize {
        ((HALF as f64 * (from as f64 / to as f64).max(1.0)).ceil() as usize).next_multiple_of(4) * 2
    }

    pub fn rates(&self) -> (u32, u32) {
        (self.from, self.to)
    }

    /// Input frames taken and not heard in what was given: how late it is.
    pub fn late(&self) -> usize {
        (self.held.len() + 1).saturating_sub(self.taps / 2)
    }

    /// Silent frames that push the last of a sound out.
    pub fn tail(&self) -> usize {
        self.taps / 2 + 1
    }

    /// Input frames that give `n` more output frames.
    pub fn needs(&self, n: usize) -> usize {
        let last = (self.at + n.saturating_sub(1) as u64 * self.down) / self.up;
        (last as usize + self.taps).saturating_sub(self.held.len())
    }

    /// `frames` taken; what they make is added after `out`.
    pub fn run(&mut self, frames: &[[f32; 2]], out: &mut Vec<[f32; 2]>) {
        self.held.extend_from_slice(frames);
        let mut first = 0usize;
        loop {
            let i = first + (self.at / self.up) as usize;
            let Some(x) = self.held.get(i..i + self.taps) else { break };
            let part = self.at % self.up;
            let t = self.taps;
            let f = if self.up as usize == self.phases {
                let p = part as usize * t;
                sum(x, &self.filters[p..p + t])
            } else {
                let p = part as f64 * self.phases as f64 / self.up as f64;
                let (k, w) = (p as usize, p.fract() as f32);
                let (a, b) = (sum(x, &self.filters[k * t..(k + 1) * t]), sum(x, &self.filters[(k + 1) * t..(k + 2) * t]));
                [a[0] + (b[0] - a[0]) * w, a[1] + (b[1] - a[1]) * w]
            };
            out.push(f);
            self.at += self.down;
            // counted from the first frame still needed, so it never grows
            first += (self.at / self.up) as usize;
            self.at %= self.up;
        }
        let gone = first.min(self.held.len());
        self.held.drain(..gone);
        self.at += (first - gone) as u64 * self.up;
    }
}

/// The filter over the frames, four at a time (which the compiler makes one instruction each).
#[inline]
fn sum(x: &[[f32; 2]], f: &[f32]) -> [f32; 2] {
    let mut a = [[0.0f32; 4]; 2];
    for (x, f) in x.chunks_exact(4).zip(f.chunks_exact(4)) {
        for i in 0..4 {
            a[0][i] += x[i][0] * f[i];
            a[1][i] += x[i][1] * f[i];
        }
    }
    [a[0].iter().sum(), a[1].iter().sum()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f64, rate: u32, n: usize) -> Vec<[f32; 2]> {
        (0..n).map(|i| [(i as f64 * hz / rate as f64 * std::f64::consts::TAU).sin() as f32 * 0.5; 2]).collect()
    }

    /// What is left of `x` beside a tone of `hz`, in dB under it, and the tone's level.
    fn beside(x: &[[f32; 2]], hz: f64, rate: u32) -> (f64, f64) {
        let n = x.len() as f64;
        let w = |i: usize| i as f64 * hz / rate as f64 * std::f64::consts::TAU;
        // least squares: the two parts of the tone, nearly at right angles over many turns
        let (mut s, mut c) = (0.0, 0.0);
        for (i, v) in x.iter().enumerate() {
            s += v[0] as f64 * w(i).sin() * 2.0 / n;
            c += v[0] as f64 * w(i).cos() * 2.0 / n;
        }
        let rest: f64 = x.iter().enumerate().map(|(i, v)| (v[0] as f64 - s * w(i).sin() - c * w(i).cos()).powi(2)).sum::<f64>() / n;
        let level = (s * s + c * c).sqrt();
        (10.0 * (rest / (level * level / 2.0)).max(1e-15).log10(), level)
    }

    /// The tones stay themselves at every pair of rates, whatever the blocks: level within 0.1 dB, all else 75 dB down.
    #[test]
    fn a_tone_stays_a_tone() {
        for (from, to, hz) in [(44_100, 48_000, 997.0), (44_100, 48_000, 12_000.0), (44_100, 48_000, 18_000.0), (48_000, 44_100, 997.0), (8000, 48_000, 1000.0), (96_000, 48_000, 10_000.0), (192_000, 48_000, 997.0), (22_050, 48_000, 5000.0), (47_999, 48_000, 997.0), (44_099, 48_000, 3000.0)] {
            let mut r = Resampler::new(from, to).unwrap();
            let secs = 0.5;
            let x = tone(hz, from, (from as f64 * secs) as usize);
            let (mut out, mut i, mut n) = (Vec::new(), 0, 1);
            while i < x.len() {
                let k = (i + n).min(x.len());
                r.run(&x[i..k], &mut out);
                (i, n) = (k, n * 7 % 613 + 1);
            }
            let want = (x.len() - r.late()) as f64 * to as f64 / from as f64;
            assert!((out.len() as f64 - want).abs() <= to as f64 / from as f64 + 2.0, "{from} {to}: {} not {want}", out.len());
            // whole turns only
            let edge = to as usize / 40;
            let turns = |n: usize| ((n as f64 * hz / to as f64).floor() * to as f64 / hz).round() as usize;
            let mid = &out[edge..edge + turns(out.len() - 2 * edge)];
            let (rest, level) = beside(mid, hz, to);
            assert!(rest < -75.0 && (level / 0.5 - 1.0).abs() < 0.012, "{from} -> {to}, {hz} Hz: {rest:.1} dB, level {level:.4}");
        }
        assert!(Resampler::new(48_000, 48_000).is_none());
    }

    /// What the lower rate cannot carry is not heard as something else.
    #[test]
    fn nothing_folds_back() {
        let mut r = Resampler::new(96_000, 48_000).unwrap();
        let mut out = Vec::new();
        r.run(&tone(30_000.0, 96_000, 48_000), &mut out);
        let top = out[200..].iter().map(|f| f[0].abs()).fold(0.0, f32::max);
        assert!(top < 0.5e-4, "{top}");
    }

    /// The first sound is at the first frame: a change of rate makes nothing late but by what it still holds.
    #[test]
    fn a_click_stays_where_it_was() {
        for (from, to) in [(44_100u32, 48_000u32), (48_000, 44_100), (96_000, 48_000), (8000, 48_000)] {
            let mut r = Resampler::new(from, to).unwrap();
            let mut x = vec![[0.0f32; 2]; from as usize / 4];
            let at = from as usize / 10;
            x[at] = [1.0; 2];
            let mut out = Vec::new();
            r.run(&x, &mut out);
            r.run(&vec![[0.0; 2]; r.tail()], &mut out);
            let peak = (0..out.len()).max_by(|a, b| out[*a][0].total_cmp(&out[*b][0])).unwrap();
            assert!((peak as f64 / to as f64 - 0.1).abs() < 1.0 / to as f64, "{from} -> {to}: {peak}");
            assert!(out.len() as f64 >= x.len() as f64 * to as f64 / from as f64 - 1.0, "the end comes out with the tail");
        }
    }

    /// The strangest rates: no panic, no memory without end, as many frames as asked for.
    #[test]
    fn odd_rates() {
        for (from, to) in [(1, 48_000), (384_000, 48_000), (383_999, 8000), (7, 192_000), (48_001, 47_999)] {
            let mut r = Resampler::new(from, to).unwrap();
            for n in [1usize, 480, 777] {
                let need = r.needs(n);
                let mut out = Vec::new();
                r.run(&vec![[0.25; 2]; need], &mut out);
                assert!(out.len() >= n, "{from} -> {to}: {need} in, {} out, {n} asked", out.len());
                assert!(r.held.len() <= r.taps + (from / to) as usize + 1);
            }
        }
    }
}
