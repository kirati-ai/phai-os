//! MPEG audio's polyphase synthesis filterbank (ISO/IEC 11172-3 2.4.3.2 and Annex A, Figure A.2;
//! the same for all three layers): 32 subband samples in, 32 sound samples out, each time slot.
//!
//! The standard's matrixing `V[i] = sum N[i][k] S[k]`, `N[i][k] = cos((16 + i)(2k + 1) pi / 64)`,
//! is here one 32-point DCT-II (`C(m) = sum S[k] cos(m (2k + 1) pi / 64)`), since
//! `V[i] = C(16 + i)` for i < 16, `-C(48 - i)` for 16 <= i < 48 (C(32) = 0) and `-C(i - 48)` after;
//! the DCT is split in halves (even and odd outputs) down to single points. The test beside it
//! checks it against the standard's own steps, sample by sample.

use std::sync::OnceLock;

use crate::mp3_tables;

struct Tables {
    /// The synthesis window D (Table B.3).
    d: [f32; 512],
    /// 1 / (2 cos((2n + 1) pi / 2N)) for N = 32, 16, 8, 4, 2 (at offsets 0, 16, 24, 28, 30).
    half: [f32; 31],
}

fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let mut half = [0f32; 31];
        let mut at = 0;
        let mut n = 32;
        while n >= 2 {
            for i in 0..n / 2 {
                half[at + i] = (0.5 / ((2 * i + 1) as f64 * std::f64::consts::PI / (2 * n) as f64).cos()) as f32;
            }
            at += n / 2;
            n /= 2;
        }
        Tables { d: mp3_tables::window(), half }
    })
}

/// DCT-II of `x` (unnormalized: X[k] = sum x[n] cos(pi (2n + 1) k / 2N)), N a power of two up to
/// 32, in place; `half` the factors from N down.
fn dct(x: &mut [f32], half: &[f32]) {
    let n = x.len();
    if n == 1 {
        return;
    }
    let m = n / 2;
    let mut a = [0f32; 16];
    let mut b = [0f32; 16];
    for i in 0..m {
        let (p, q) = (x[i], x[n - 1 - i]);
        a[i] = p + q;
        b[i] = (p - q) * half[i];
    }
    dct(&mut a[..m], &half[m..]);
    dct(&mut b[..m], &half[m..]);
    for k in 0..m {
        x[2 * k] = a[k];
        x[2 * k + 1] = b[k] + if k + 1 < m { b[k + 1] } else { 0.0 };
    }
}

/// One channel's filterbank: the last 16 blocks of V (1024 values) as a ring.
#[derive(Clone)]
pub struct Synth {
    v: Box<[f32; 1024]>,
    /// Where V[0] is.
    at: usize,
}

impl Default for Synth {
    fn default() -> Self {
        Synth { v: Box::new([0.0; 1024]), at: 0 }
    }
}

impl Synth {
    /// Back to silence (a new stream, a jump).
    pub fn reset(&mut self) {
        self.v.fill(0.0);
        self.at = 0;
    }

    /// One time slot: 32 subband samples in, 32 sound samples out (written every `step`-th
    /// place of `out`, for interleaved channels).
    pub fn slot(&mut self, s: &[f32; 32], out: &mut [f32], step: usize) {
        let t = tables();
        let mut c = *s;
        dct(&mut c, &t.half);
        // the shift: the newest 64 values go before the rest
        self.at = (self.at + 1024 - 64) % 1024;
        let v = &mut self.v[self.at..self.at + 64];
        for i in 0..16 {
            v[i] = c[16 + i];
        }
        v[16] = 0.0;
        for i in 17..48 {
            v[i] = -c[48 - i];
        }
        for i in 48..64 {
            v[i] = -c[i - 48];
        }
        // the window: U from V, W = U * D, and the 16 sums
        let v = &self.v;
        for j in 0..32 {
            let mut sum = 0f32;
            for i in 0..8 {
                sum += v[(self.at + i * 128 + j) & 1023] * t.d[i * 64 + j];
                sum += v[(self.at + i * 128 + 96 + j) & 1023] * t.d[i * 64 + 32 + j];
            }
            if let Some(o) = out.get_mut(j * step) {
                *o = sum;
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The standard's steps (2.4.3.2, Figure A.2) as written: shift V by 64, V[i] = sum N[i][k]
    /// S[k], build U, W = U * D, sum. In f64.
    pub struct Slow {
        v: Vec<f64>,
    }

    impl Default for Slow {
        fn default() -> Self {
            Slow { v: vec![0.0; 1024] }
        }
    }

    impl Slow {
        pub fn slot(&mut self, s: &[f64; 32]) -> [f64; 32] {
            let d = mp3_tables::window();
            for i in (64..1024).rev() {
                self.v[i] = self.v[i - 64];
            }
            for i in 0..64 {
                self.v[i] = (0..32).map(|k| ((16 + i) as f64 * (2 * k + 1) as f64 * std::f64::consts::PI / 64.0).cos() * s[k]).sum();
            }
            let mut u = [0f64; 512];
            for i in 0..8 {
                for j in 0..32 {
                    u[i * 64 + j] = self.v[i * 128 + j];
                    u[i * 64 + 32 + j] = self.v[i * 128 + 96 + j];
                }
            }
            let w: Vec<f64> = (0..512).map(|i| u[i] * d[i] as f64).collect();
            let mut out = [0f64; 32];
            for (j, o) in out.iter_mut().enumerate() {
                *o = (0..16).map(|i| w[j + 32 * i]).sum();
            }
            out
        }
    }

    /// A little generator of numbers that are the same every run.
    pub fn noise(seed: &mut u64) -> f32 {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((*seed >> 33) as f32 / (1u64 << 31) as f32) * 2.0 - 1.0
    }

    #[test]
    fn the_fast_filterbank_is_the_standards() {
        let mut fast = Synth::default();
        let mut slow = Slow::default();
        let mut seed = 7;
        let mut worst = 0f64;
        for slot in 0..40 {
            let mut s = [0f32; 32];
            for (k, x) in s.iter_mut().enumerate() {
                // a mix: some slots one subband alone, some all of them
                *x = if slot % 3 == 0 { if k == slot % 32 { 0.8 } else { 0.0 } } else { noise(&mut seed) };
            }
            let mut out = [0f32; 32];
            fast.slot(&s, &mut out, 1);
            let want = slow.slot(&s.map(|x| x as f64));
            for j in 0..32 {
                worst = worst.max((out[j] as f64 - want[j]).abs());
            }
        }
        eprintln!("synthesis: largest difference from the standard's steps {worst:.2e}");
        assert!(worst < 2e-5, "{worst}");
    }

    /// The window's prototype is the low-pass filter the standard designed: its stop band under
    /// -100 dB, its band edge (pi / 64) at -3 dB, and its sum 64 (unity gain through 32 bands).
    #[test]
    fn the_window_is_a_good_low_pass() {
        let d = mp3_tables::window();
        let h: Vec<f64> = (0..512).map(|i| d[i] as f64 * if (i / 64) % 2 == 1 { -1.0 } else { 1.0 }).collect();
        let at = |w: f64| -> f64 {
            let (mut re, mut im) = (0.0, 0.0);
            for (n, v) in h.iter().enumerate() {
                re += v * (w * n as f64).cos();
                im -= v * (w * n as f64).sin();
            }
            (re * re + im * im).sqrt()
        };
        let dc = at(0.0);
        assert!((dc - 64.0).abs() < 0.01, "{dc}");
        let edge = 20.0 * (at(std::f64::consts::PI / 64.0) / dc).log10();
        assert!((edge + 3.01).abs() < 0.05, "band edge {edge} dB");
        let mut worst = 0f64;
        for k in 0..1500 {
            let w = std::f64::consts::PI * (3.0 / 64.0 + k as f64 / 1500.0 * (1.0 - 3.0 / 64.0));
            worst = worst.max(at(w));
        }
        let stop = 20.0 * (worst / dc).log10();
        eprintln!("synthesis window: stop band {stop:.1} dB, band edge {edge:.2} dB");
        assert!(stop < -100.0, "{stop}");
    }
}
