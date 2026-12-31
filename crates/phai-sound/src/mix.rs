//! What is done to the sound between the decoder and the speaker: any number of channels made
//! two (ITU-R BS.775's downmix: the centre and the backs at -3 dB into their side, the low
//! frequencies left out, the sum kept from clipping), songs made alike in loudness (ReplayGain:
//! a gain in dB, never past the peak), the volume (the slider's place cubed, as loudness is heard),
//! and a change of rate for a sound card that cannot play the song's own (cubic, Catmull-Rom).

/// `block` (channels interleaved in WAVE's order) made stereo.
pub fn stereo(block: &[f32], channels: usize) -> Vec<f32> {
    match channels {
        0 => Vec::new(),
        1 => block.iter().flat_map(|&s| [s, s]).collect(),
        2 => block.to_vec(),
        n => {
            const H: f32 = std::f32::consts::FRAC_1_SQRT_2;
            // WAVE's order: FL FR FC LFE BL BR SL SR
            let norm = 1.0 / (1.0 + H + if n >= 5 { H } else { 0.0 } + if n >= 7 { H } else { 0.0 });
            let mut out = Vec::with_capacity(block.len() / n * 2);
            for f in block.chunks_exact(n) {
                let g = |i: usize| f.get(i).copied().unwrap_or(0.0);
                let (mut l, mut r) = (g(0), g(1));
                if n == 3 {
                    // FL FR FC
                    l += H * g(2);
                    r += H * g(2);
                } else if n == 4 {
                    // FL FR BL BR (quad)
                    l += H * g(2);
                    r += H * g(3);
                } else {
                    l += H * g(2) + H * g(4);
                    r += H * g(2) + H * g(5);
                    if n >= 8 {
                        l += H * g(6);
                        r += H * g(7);
                    }
                }
                let k = if n == 3 || n == 4 { 1.0 / (1.0 + H) } else { norm };
                out.push(l * k);
                out.push(r * k);
            }
            out
        }
    }
}

/// A film's many channels made two come out quiet ([`stereo`] leaves room for all of them at full at once, which hardly ever is, and
/// films are mixed far below full): made louder, and held under full where they do get loud, so nothing breaks up. The Dell's owner heard
/// nothing at all of a 5.1 film at 55 % (2026-12-28).
#[derive(Debug, Clone)]
pub struct Louder {
    gain: f32,
    /// The loudest it lets through.
    top: f32,
    /// Frames looked ahead (5 ms): the sound comes out that much later.
    ahead: usize,
    /// What the gain may rise by in a frame after a loud place.
    rise: f32,
    /// The frames not given yet.
    wait: std::collections::VecDeque<[f32; 2]>,
    /// The gains the frames of the window ask for, only those that can still be the smallest (their number, the gain).
    least: std::collections::VecDeque<(u64, f32)>,
    /// The smallest of each of the last `ahead` windows, and their sum.
    held: std::collections::VecDeque<f32>,
    sum: f64,
    last: f32,
    n: u64,
}

impl Louder {
    /// The loudest a film is let through.
    const TOP: f32 = 0.97;

    /// What a film's track of `channels` is made louder by before anyone asks for more.
    pub fn film(channels: usize) -> f32 {
        if channels > 2 { 3.4 } else { 1.0 }
    }

    /// Louder or quieter from here on: `gain` times what comes, still never past [`Louder::TOP`].
    pub fn set_gain(&mut self, gain: f32) {
        self.gain = if gain.is_finite() { gain.clamp(0.0, 64.0) } else { 1.0 };
    }

    pub fn new(gain: f32, rate: u32) -> Louder {
        let ahead = (rate as usize / 200).max(1);
        Louder { gain, top: Self::TOP, ahead, rise: 2.0 / rate.max(1) as f32, wait: Default::default(), least: Default::default(), held: Default::default(), sum: 0.0, last: 1.0, n: 0 }
    }

    /// For many programs' sound together (phai-mixer): nothing is changed until the sum is past full.
    pub fn to_full(rate: u32) -> Louder {
        Louder { top: 1.0, ..Louder::new(1.0, rate) }
    }

    /// `st` (stereo, interleaved) made louder in place, 5 ms late.
    pub fn run(&mut self, st: &mut [f32]) {
        for f in st.chunks_exact_mut(2) {
            let x = [f[0], f[1]].map(|v| if v.is_finite() { v * self.gain } else { 0.0 });
            let peak = x[0].abs().max(x[1].abs());
            let asks = if peak > self.top { self.top / peak } else { 1.0 };
            while self.least.back().is_some_and(|b| b.1 >= asks) {
                self.least.pop_back();
            }
            self.least.push_back((self.n, asks));
            while self.least.front().is_some_and(|b| b.0 + self.ahead as u64 <= self.n) {
                self.least.pop_front();
            }
            self.n += 1;
            // down at once, up slowly; then the mean over the window, which is never above what any frame of it asks for
            self.last = self.least.front().map_or(1.0, |b| b.1).min(self.last + self.rise);
            self.held.push_back(self.last);
            self.sum += f64::from(self.last);
            if self.held.len() > self.ahead {
                self.sum -= f64::from(self.held.pop_front().unwrap_or(0.0));
            }
            self.wait.push_back(x);
            let out = if self.wait.len() >= self.ahead { self.wait.pop_front().unwrap_or_default() } else { [0.0; 2] };
            let g = (self.sum / self.held.len() as f64) as f32;
            f[0] = (out[0] * g).clamp(-1.0, 1.0);
            f[1] = (out[1] * g).clamp(-1.0, 1.0);
        }
    }

    /// Another place of the film: nothing of the old one is heard.
    pub fn reset(&mut self) {
        (self.sum, self.last, self.n) = (0.0, 1.0, 0);
        self.wait.clear();
        self.least.clear();
        self.held.clear();
    }
}

/// The volume the slider's place `v` (0 to 1) means: cubed, so its middle sounds half as loud.
pub fn volume(v: f32, muted: bool) -> f32 {
    if muted {
        0.0
    } else {
        v.clamp(0.0, 1.0).powi(3)
    }
}

/// The most a film's volume is turned up to: 200 %.
pub const MOST: f32 = 2.0;

/// The volume a film's slider means, `v` from 0 to [`MOST`]: up to 1 as [`volume`]; past it louder than the film itself, 18 dB (eight
/// times) at the most: a film of the owner's has its speech at -40 dB, where a song is near -15 (2026-12-29). What is more than 1 goes to a [`Louder`], or loud places break up.
pub fn loud(v: f32, muted: bool) -> f32 {
    if muted || v <= 1.0 {
        volume(v, muted)
    } else {
        10f32.powf(18.0 * (v.min(MOST) - 1.0) / 20.0)
    }
}

/// ReplayGain's factor for `gain_db`, kept so that `peak` (when known) does not pass 1.
pub fn level(gain_db: Option<f32>, peak: Option<f32>) -> f32 {
    let Some(db) = gain_db.filter(|d| d.is_finite()) else { return 1.0 };
    let g = 10f32.powf(db.clamp(-30.0, 20.0) / 20.0);
    match peak.filter(|p| *p > 0.0 && p.is_finite()) {
        Some(p) if g * p > 1.0 => 1.0 / p,
        _ => g,
    }
}

/// Stereo sound from rate `from` to rate `to`, a block at a time (the last frames kept for the
/// next block's curve).
#[derive(Debug, Clone)]
pub struct Rate {
    from: u32,
    to: u32,
    /// Where the next output frame falls, in input frames from `hist[1]`.
    t: f64,
    /// The last three input frames (for the curve across blocks).
    hist: [[f32; 2]; 3],
}

impl Rate {
    pub fn new(from: u32, to: u32) -> Rate {
        Rate { from: from.max(1), to: to.max(1), t: 0.0, hist: [[0.0; 2]; 3] }
    }

    /// Whether it changes anything.
    pub fn same(&self) -> bool {
        self.from == self.to
    }

    pub fn run(&mut self, block: &[f32]) -> Vec<f32> {
        if self.same() {
            return block.to_vec();
        }
        let step = self.from as f64 / self.to as f64;
        // the frames: three kept, then this block's
        let mut f: Vec<[f32; 2]> = self.hist.to_vec();
        f.extend(block.chunks_exact(2).map(|c| [c[0], c[1]]));
        let mut out = Vec::with_capacity((block.len() as f64 / step) as usize + 4);
        // output between f[i] and f[i+1] needs f[i-1] .. f[i+2]; the kept frames are i = 1 onward
        loop {
            let i = 1 + self.t.floor() as usize;
            if i + 2 >= f.len() {
                break;
            }
            let x = (self.t - self.t.floor()) as f32;
            for ch in 0..2 {
                let (p0, p1, p2, p3) = (f[i - 1][ch], f[i][ch], f[i + 1][ch], f[i + 2][ch]);
                let v = p1 + 0.5 * x * (p2 - p0 + x * (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3 + x * (3.0 * (p1 - p2) + p3 - p0)));
                out.push(v);
            }
            self.t += step;
        }
        // keep the last three frames; t counted from the new hist[1]
        let used = f.len() - 3;
        self.t -= used as f64;
        self.hist = [f[f.len() - 3], f[f.len() - 2], f[f.len() - 1]];
        out
    }
}

/// The gain an output was left at, from phai-mixer's `kept` (`output NAME 41000 41000 on`, 65536 being all of it) or WirePlumber's
/// `stream-properties` (`Audio/Sink:node.name:NAME={"channelVolumes":[0.26, 0.26],
/// "mute":false...}`, spaces written `\\s` or plain): 0 when muted, 1 for an output not in it, never past 1.
pub fn left_at(kept: &str, output: &str) -> f32 {
    let ours = kept.lines().find_map(|l| l.strip_prefix("output ")?.strip_prefix(output)?.strip_prefix(' '));
    if let Some([l, r, on]) = ours.map(|l| l.split(' ').collect::<Vec<_>>()).as_deref() {
        let v = l.parse::<u32>().unwrap_or(65536).max(r.parse().unwrap_or(0)).min(65536);
        return if *on == "off" { 0.0 } else { (v as f32 / 65536.0).powi(3) };
    }
    let head = format!("Audio/Sink:node.name:{output}=");
    let Some(v) = kept.lines().rev().find_map(|l| l.trim().strip_prefix(&head)) else { return 1.0 };
    let v: String = v.replace("\\s", "").chars().filter(|c| !c.is_whitespace()).collect();
    if v.contains("\"mute\":true") {
        return 0.0;
    }
    let list = |k: &str| {
        let t = v.split_once(k)?.1.split([']', '}']).next()?;
        t.split(',').filter_map(|n| n.parse::<f32>().ok()).filter(|n| n.is_finite()).reduce(f32::max)
    };
    list("\"channelVolumes\":[").unwrap_or(1.0).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn past_a_hundred_is_louder_than_the_film_and_still_whole() {
        assert_eq!((loud(1.0, false), loud(0.5, false), loud(2.0, true)), (1.0, 0.125, 0.0));
        assert!((loud(2.0, false) - 7.943).abs() < 1e-3 && loud(9.0, false) == loud(MOST, false));
        assert!((0..200).all(|i| loud(i as f32 / 100.0, false) < loud((i + 1) as f32 / 100.0, false)), "each step is louder");
        // a stereo film already at full, turned up to the most and down again while it plays
        let mut l = Louder::new(1.0, 48000);
        let mut out = Vec::new();
        for k in 0..60 {
            l.set_gain(if (20..40).contains(&k) { loud(MOST, false) } else { 1.0 });
            let mut b: Vec<f32> = (0..1024).flat_map(|i| [((k * 1024 + i) as f32 * 0.05).sin(); 2]).collect();
            l.run(&mut b);
            out.extend(b);
        }
        assert!(out.iter().all(|v| v.abs() <= Louder::TOP + 1e-3));
        // and not flattened at the top as a sound that is only cut would be: it stays near the wave it was
        let cut = out[2 * 25 * 1024..2 * 35 * 1024].iter().filter(|v| v.abs() > 0.965).count();
        assert!(cut < 10 * 2048 / 5, "{cut}");
        l.set_gain(f32::NAN);
        assert_eq!(l.gain, 1.0);
    }

    /// What is not past full goes through as it came, to the last bit; past it, held under full with no step.
    #[test]
    fn to_full_changes_nothing_that_fits() {
        let mut l = Louder::to_full(48000);
        let x: Vec<f32> = (0..9600).flat_map(|i| [((i * 7919) % 65536) as f32 / 32768.0 - 1.0; 2]).collect();
        let mut y = x.clone();
        y.chunks_mut(2 * 333).for_each(|b| l.run(b));
        assert_eq!(y[2 * 239..], x[..x.len() - 2 * 239]);
        let mut z: Vec<f32> = (0..9600).flat_map(|i| [(i as f32 * 0.05).sin() * 2.5; 2]).collect();
        l.run(&mut z);
        assert!(z.iter().all(|v| v.abs() <= 1.0) && z[2 * 5000..].iter().any(|v| *v > 0.98));
    }

    #[test]
    fn a_film_is_louder_and_never_past_full() {
        assert_eq!((Louder::film(1), Louder::film(2), Louder::film(6)), (1.0, 1.0, 3.4));
        let mut l = Louder::new(Louder::film(6), 48000);
        // quiet speech: 3.4 times as loud, 5 ms late, in blocks of any size
        let tone = |i: usize, a: f32| a * (i as f32 * 0.13).sin();
        let mut quiet: Vec<f32> = (0..9600).flat_map(|i| [tone(i, 0.05), tone(i, 0.02)]).collect();
        let was = quiet.clone();
        for b in quiet.chunks_mut(2 * 1536) {
            l.run(b);
        }
        for i in 300..9600 {
            assert!((quiet[2 * i] - 3.4 * was[2 * (i - 239)]).abs() < 1e-4, "{i}");
        }
        // a bang at full out of silence: under full from its first sample, both sides alike, and the gain back within half a second
        let mut bang: Vec<f32> = (0..48000).flat_map(|i| if (4800..9600).contains(&i) { [tone(i, 1.0), tone(i, 0.5)] } else { [tone(i, 0.05); 2] }).collect();
        l.run(&mut bang);
        assert!(bang.iter().all(|v| v.abs() <= Louder::TOP + 1e-3));
        let top = |a: usize, b: usize| bang[2 * a..2 * b].iter().step_by(2).fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(top(6000, 9000) > 0.9 && top(40000, 47000) > 0.169, "{} {}", top(6000, 9000), top(40000, 47000));
        // steps of the gain are never heard as clicks: it moves little from frame to frame
        assert!((4300..4900).all(|i| (bang[2 * i] - bang[2 * i - 2]).abs() < 0.2));
        // what is no number is silence, and stays out of what follows
        let mut odd = vec![f32::NAN, f32::INFINITY, 0.1, 0.1];
        l.reset();
        l.run(&mut odd);
        assert!(odd.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn the_volume_an_output_was_left_at() {
        let kept = "[stream-properties]\nAudio/Sink:node.name:auto_null={\"channelVolumes\":[1.000000, 1.000000], \"mute\":true}\n\
            Audio/Sink:node.name:phai.card0.dev0={\"channelVolumes\":[0.262144, 0.262144], \"channelMap\":[\"FL\", \"FR\"]}\n\
            Audio/Sink:node.name:phai.card1.dev0={\"mute\":true, \"channelVolumes\":[0.5]}\n\
            Audio/Sink:node.name:phai.card2.dev0={\"channelVolumes\":[9.0, nan, x]}\nAudio/Sink:node.name:phai.card3.dev0={\"channelVolumes\":[";
        assert_eq!(left_at(kept, "phai.card0.dev0"), 0.262144);
        assert_eq!(left_at(kept, "phai.card1.dev0"), 0.0, "muted");
        assert_eq!(left_at(kept, "phai.card2.dev0"), 1.0, "never louder than whole");
        assert_eq!((left_at(kept, "phai.card3.dev0"), left_at(kept, "phai.card9.dev0"), left_at("", "phai.card0.dev0")), (1.0, 1.0, 1.0));
        // phai-mixer's
        let ours = "output phai.card0.dev0 32768 16384 on\noutput phai.card1.dev0 65536 65536 off\noutput phai.card2.dev0 131072 9 on\noutput phai.card3.dev0 x\n";
        let at = |n| left_at(ours, n);
        assert_eq!((at("phai.card0.dev0"), at("phai.card1.dev0"), at("phai.card2.dev0"), at("phai.card3.dev0"), at("phai.card0")), (0.125, 0.0, 1.0, 1.0, 1.0));
    }

    #[test]
    fn channels_made_two() {
        assert_eq!(stereo(&[0.5, -0.25], 1), [0.5, 0.5, -0.25, -0.25]);
        assert_eq!(stereo(&[0.1, 0.2], 2), [0.1, 0.2]);
        // 5.1 all at full: never past 1 (the LFE left out)
        let six = stereo(&[1.0; 6], 6);
        assert!(six.iter().all(|v| (*v - 1.0).abs() < 1e-6), "{six:?}");
        // the centre alone goes to both sides alike
        let c = stereo(&[0.0, 0.0, 1.0, 0.0, 0.0, 0.0], 6);
        assert!((c[0] - c[1]).abs() < 1e-6 && c[0] > 0.2);
        assert_eq!(stereo(&[1.0; 16], 8).len(), 4);
    }

    #[test]
    fn loudness() {
        assert_eq!(volume(1.0, false), 1.0);
        assert_eq!(volume(0.8, true), 0.0);
        assert!((volume(0.5, false) - 0.125).abs() < 1e-6);
        assert!((level(Some(-6.0), None) - 0.501).abs() < 0.001);
        assert!((level(Some(6.0), Some(0.9)) - 1.0 / 0.9).abs() < 1e-4, "never past the peak");
        assert_eq!(level(None, Some(0.5)), 1.0);
        assert_eq!(level(Some(f32::NAN), None), 1.0);
    }

    /// 44.1 kHz to 48 kHz: as many frames as the rates say (block by block as at once), and a tone
    /// stays the same tone.
    #[test]
    fn a_rate_changed() {
        let tone: Vec<f32> = (0..44_100).flat_map(|i| {
            let v = (i as f32 / 44_100.0 * 440.0 * std::f32::consts::TAU).sin();
            [v, v]
        }).collect();
        let mut r = Rate::new(44_100, 48_000);
        let mut out = Vec::new();
        for b in tone.chunks(2 * 1000) {
            out.extend(r.run(b));
        }
        let frames = out.len() / 2;
        assert!((frames as i64 - 48_000).abs() < 8, "{frames}");
        // compare with the tone at 48 kHz (two input frames behind: the curve's frames kept)
        let delay = 2.0 * 48_000.0 / 44_100.0;
        let err = (1000..40_000).map(|i| {
            let want = ((i as f32 - delay as f32) / 48_000.0 * 440.0 * std::f32::consts::TAU).sin();
            (out[2 * i] - want).abs()
        }).fold(0f32, f32::max);
        assert!(err < 0.01, "{err}");
        assert!(Rate::new(48_000, 48_000).same());
    }
}
