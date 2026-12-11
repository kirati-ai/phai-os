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

/// The volume the slider's place `v` (0 to 1) means: cubed, so its middle sounds half as loud.
pub fn volume(v: f32, muted: bool) -> f32 {
    if muted {
        0.0
    } else {
        v.clamp(0.0, 1.0).powi(3)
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

#[cfg(test)]
mod tests {
    use super::*;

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
