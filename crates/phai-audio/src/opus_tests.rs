//! Opus's tests.

fn read_wav(b: &[u8]) -> (usize, Vec<f32>) {
    // the 'fmt ' and 'data' chunks
    let mut at = 12;
    let mut ch = 1;
    while at + 8 <= b.len() {
        let id = &b[at..at + 4];
        let len = u32::from_le_bytes([b[at + 4], b[at + 5], b[at + 6], b[at + 7]]) as usize;
        if id == b"fmt " {
            ch = u16::from_le_bytes([b[at + 10], b[at + 11]]) as usize;
        }
        if id == b"data" {
            let d = &b[at + 8..(at + 8 + len).min(b.len())];
            return (ch, d.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect());
        }
        at += 8 + len + (len & 1);
    }
    (ch, Vec::new())
}

/// SNR in dB of `a` against `r` (channels interleaved) where `a` is `lag` frames later, from
/// frame `from` of `r`.
fn snr_at(a: &[f32], r: &[f32], ch: usize, lag: i64, from: usize, step: usize) -> f64 {
    let (fa, fr) = (a.len() / ch, r.len() / ch);
    let (mut s, mut e) = (0f64, 0f64);
    for f in (from..fr).step_by(step) {
        let g = f as i64 + lag;
        if g < 0 || g as usize >= fa {
            continue;
        }
        for c in 0..ch {
            let x = r[f * ch + c] as f64;
            let y = a[g as usize * ch + c] as f64;
            s += x * x;
            e += (x - y) * (x - y);
        }
    }
    10.0 * (s / e.max(1e-20)).log10()
}

fn decode_all(b: &[u8]) -> (usize, Vec<f32>) {
    let mut d = crate::stream::Decoder::open(std::sync::Arc::from(b.to_vec().into_boxed_slice())).unwrap();
    let mut v = Vec::new();
    while let Some(x) = d.next() {
        if let Ok(x) = x {
            v.extend(x);
        }
    }
    (d.channels as usize, v)
}

/// Files made by VLC's Opus encoder (libopus) and VLC's own decode of them (PHAI_OPUS_VLC: their
/// folder, NAME.opus beside NAME.ref.wav); skipped without it. VLC's decode begins at a later
/// packet than the file's first (its transcoder starts at the fifth of its own files), so the lag
/// is found and the first second is left out. What VLC missed stays in SILK's state (the pitch
/// predictor's memory, the gains) for seconds in steady voiced sound, so SILK WB and hybrid files
/// agree only to 45-60 dB here although the decoders are the same: the RFC's reference decoder
/// started at that packet agrees with VLC exactly. The close checks are against_rfc_reference and
/// hybrid_against_libopus. Seeking is checked on the same files.
#[test]
fn against_vlc() {
    let Ok(dir) = std::env::var("PHAI_OPUS_VLC") else { return };
    let mut names: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "opus")).collect();
    names.sort();
    for p in names {
        let b = std::fs::read(&p).unwrap();
        let t = std::time::Instant::now();
        let (ch, a) = decode_all(&b);
        let dt = t.elapsed().as_secs_f64();
        if std::env::var("PHAI_OPUS_DUMP").is_ok() {
            let raw: Vec<u8> = a.iter().flat_map(|v| v.to_le_bytes()).collect();
            std::fs::write(p.with_extension("f32"), raw).unwrap();
        }
        let secs = a.len() as f64 / ch as f64 / 48000.0;
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        let Ok(rb) = std::fs::read(p.with_extension("ref.wav")) else {
            println!("{name}: {ch} ch, {secs:.2} s in {:.1} ms", dt * 1000.0);
            continue;
        };
        let (rch, r) = read_wav(&rb);
        assert_eq!(ch, rch, "{name}");
        let from = 48000;
        let mut best = (f64::MIN, 0i64);
        for lag in -6000i64..=6000 {
            let v = snr_at(&a, &r, ch, lag, from, 97);
            if v > best.0 {
                best = (v, lag);
            }
        }
        let lag = best.1;
        let all = snr_at(&a, &r, ch, lag, from, 1);
        // each of our channels against VLC's that fits it best (VLC's WAV of 5.1 declares only
        // FL FR BL BR and puts the centre and LFE after them)
        let per: Vec<String> = (0..ch).map(|c| {
            let ac: Vec<f32> = a.iter().skip(c).step_by(ch).copied().collect();
            let (s, j) = (0..ch).map(|j| {
                let rc: Vec<f32> = r.iter().skip(j).step_by(ch).copied().collect();
                (snr_at(&ac, &rc, 1, lag, from, 1), j)
            }).fold((f64::MIN, 0), |m, x| if x.0 > m.0 { x } else { m });
            if j == c { format!("{s:.1}") } else { format!("{s:.1} (VLC's {j})") }
        }).collect();
        // a jump to the middle against the whole reading
        let mut d = crate::stream::Decoder::open(std::sync::Arc::from(b.clone().into_boxed_slice())).unwrap();
        let mid = d.total / 2;
        let at = d.seek(mid);
        let mut v = Vec::new();
        while let Some(x) = d.next() {
            if let Ok(x) = x {
                v.extend(x);
            }
        }
        let seek_snr = snr_at(&v, &a[at as usize * ch..], ch, 0, 0, 1);
        println!("{name}: {ch} ch, {secs:.2} s in {:.1} ms ({:.0}x real time); lag {lag}; SNR {all:.1} dB [{}]; after a seek to {mid}: {} frames, {seek_snr:.1} dB", dt * 1000.0, secs / dt, per.join(" "), v.len() / ch);
    }
}

fn data(name: &str) -> Vec<u8> {
    std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// The packets of a file in the RFC reference program's own format (opus_demo -e): each a
/// 32-bit big-endian length, the encoder's final range (4.1.5) in the same form, then the packet.
fn rfc_packets(b: &[u8]) -> Vec<(u32, &[u8])> {
    let mut v = Vec::new();
    let mut at = 0;
    while at + 8 <= b.len() {
        let len = u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize;
        let rng = u32::from_be_bytes([b[at + 4], b[at + 5], b[at + 6], b[at + 7]]);
        let end = (at + 8 + len).min(b.len());
        v.push((rng, &b[at + 8..end]));
        at = end;
    }
    v
}

/// Streams written by RFC 6716's own reference encoder (appendix A, built from the RFC's text)
/// in the modes VLC's encoder cannot be made to use, one after another in one stream, and what
/// the RFC's reference decoder made of them (tests/data/README.md). Every packet's final range
/// must be the encoder's, bit for bit (4.1.5: what the RFC's conformance rests on), and the sound
/// the reference decoder's: SILK's exactly (with the resampler shaped as the reference's), CELT's
/// to within its 16-bit rounding (an error of 1/sqrt(12) = 0.29 of a step, root mean square).
/// Left out: the first 5 ms after a change of mode, where the reference decoder blends in its own
/// concealment (4.5.2; concealment is not normative). Hybrid differs more in some frames: Phai
/// follows RFC 8251's corrections, as libopus does, and the 2012 reference does not.
#[test]
fn against_rfc_reference() {
    for (name, ch) in [("opus-rfc-mono", 1usize), ("opus-rfc-stereo", 2)] {
        let bits = data(&format!("{name}.bit"));
        let r: Vec<f32> = data(&format!("{name}.pcm")).chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32).collect();
        let mut d = crate::opus::Decoder::new(ch);
        let mut a = Vec::new();
        // runs of packets of one kind: (what, first frame, end frame)
        let mut runs: Vec<(String, crate::opus::Mode, usize, usize)> = Vec::new();
        for (i, (rng, p)) in rfc_packets(&bits).into_iter().enumerate() {
            let toc = crate::opus::Toc::read(p[0]);
            let what = format!("{:?} {:?} {} ms{} (config {}, code {})", toc.mode, toc.bandwidth, toc.frame_size as f32 / 48.0, if toc.stereo { " stereo" } else { "" }, p[0] >> 3, toc.code);
            let from = a.len() / ch;
            a.extend(d.decode(Some(p)).unwrap());
            assert_eq!(d.final_range, rng, "{name}: packet {i} ({what}): final range");
            match runs.last_mut() {
                Some(l) if l.0 == what => l.3 = a.len() / ch,
                _ => runs.push((what, toc.mode, from, a.len() / ch)),
            }
        }
        assert_eq!(a.len(), r.len(), "{name}: length");
        if let Ok(dir) = std::env::var("PHAI_OPUS_DUMP") {
            let raw: Vec<u8> = a.iter().flat_map(|v| v.to_le_bytes()).collect();
            std::fs::write(std::path::Path::new(&dir).join(format!("{name}.f32")), raw).unwrap();
        }
        for (what, mode, from, to) in &runs {
            let (mut e2, mut s2, mut big, mut n) = (0f64, 0f64, 0f32, 0usize);
            for k in (from + 240) * ch..to * ch {
                let e = a[k] - r[k];
                e2 += (e as f64).powi(2);
                s2 += (r[k] as f64).powi(2);
                big = big.max(e.abs());
                n += 1;
            }
            let rms = (e2 / n as f64).sqrt();
            let snr = 10.0 * (s2 / e2.max(1e-20)).log10();
            println!("{name}: {what}: {} frames, error {rms:.2} of a 16-bit step (rms), {big:.1} at most; SNR {snr:.1} dB", to - from);
            // SILK is integer arithmetic from end to end: the same samples exactly. CELT is the
            // reference's float decoder against ours, rounded to 16 bits. Hybrid against the 2012
            // reference only bounds the frames RFC 8251 changed (hybrid_against_libopus checks
            // hybrid closely).
            let (rms_max, big_max) = match mode {
                crate::opus::Mode::Silk => (0.0, 0.0),
                crate::opus::Mode::Celt => (0.35, 1.5),
                crate::opus::Mode::Hybrid => (20.0, 400.0),
            };
            assert!(rms <= rms_max && big <= big_max, "{name}: {what}: error {rms:.2} rms, {big:.1} at most");
        }
    }
}

/// Hybrid streams (SILK wideband under CELT from band 17, 20 ms, mono 24 kbit/s and stereo 40
/// kbit/s) written by the RFC's reference encoder after two packets of CELT silence, and what
/// libopus 1.3 (VLC 3.0.23's) decoded them to: libopus has RFC 8251's corrections, which the
/// 2012 reference decoder lacks (they change hybrid's folding in about one frame in ten here).
/// VLC leaves out the first packet's samples (the silence is there so that it still decodes from
/// the stream's start). Each 20 ms frame must agree to within the 16-bit rounding of a float
/// decoder's output, after the first frame of hybrid, where the change from CELT is blended
/// through each decoder's own concealment.
#[test]
fn hybrid_against_libopus() {
    for (name, ch) in [("opus-hybrid-m", 1usize), ("opus-hybrid-s", 2)] {
        let bits = data(&format!("{name}.bit"));
        let (rch, r) = read_wav(&data(&format!("{name}.ref.wav")));
        assert_eq!(rch, ch, "{name}");
        let r: Vec<f32> = r.iter().map(|v| v * 32768.0).collect();
        let mut d = crate::opus::Decoder::new(ch);
        let mut a = Vec::new();
        for (i, (rng, p)) in rfc_packets(&bits).into_iter().enumerate() {
            a.extend(d.decode(Some(p)).unwrap());
            // the two silent packets were written by hand, with no encoder's range (0)
            if i >= 2 {
                assert_eq!(d.final_range, rng, "{name}: packet {i}: final range");
            }
        }
        if let Ok(dir) = std::env::var("PHAI_OPUS_DUMP") {
            let raw: Vec<u8> = a.iter().flat_map(|v| v.to_le_bytes()).collect();
            std::fs::write(std::path::Path::new(&dir).join(format!("{name}.f32")), raw).unwrap();
        }
        // VLC's first sample is our 961st
        let a = &a[960 * ch..];
        let frames = (r.len() / ch).min(a.len() / ch) / 960;
        assert!(frames >= 48, "{name}: {frames} frames");
        let (mut e_all, mut s_all, mut worst) = (0f64, 0f64, (0f64, 0usize));
        for f in 2..frames {
            let (mut e2, mut s2) = (0f64, 0f64);
            for k in f * 960 * ch..(f + 1) * 960 * ch {
                e2 += ((a[k] - r[k]) as f64).powi(2);
                s2 += (r[k] as f64).powi(2);
            }
            e_all += e2;
            s_all += s2;
            let rms = (e2 / (960 * ch) as f64).sqrt();
            if rms > worst.0 {
                worst = (rms, f);
            }
        }
        let rms = (e_all / ((frames - 2) * 960 * ch) as f64).sqrt();
        println!("{name}: {} frames; error {rms:.2} of a 16-bit step (rms), worst frame {} at {:.2}; SNR {:.1} dB", frames - 2, worst.1, worst.0, 10.0 * (s_all / e_all.max(1e-20)).log10());
        assert!(rms <= 0.35 && worst.0 <= 0.5, "{name}: error {rms:.2} rms, frame {} {:.2}", worst.1, worst.0);
    }
}

/// The line spectral frequencies of A(z) = 1 - sum a[k] z^-k: the angles where P(z) = A(z) +
/// z^-(d+1) A(1/z) or Q(z) = A(z) - z^-(d+1) A(1/z) is zero, found by sign changes on the circle.
fn lsfs_of(a: &[f64]) -> Vec<f64> {
    let d = a.len();
    let mut c = vec![0f64; d + 2];
    c[0] = 1.0;
    for k in 0..d {
        c[k + 1] = -a[k];
    }
    let eval = |w: f64, sign: f64| -> f64 {
        // e^{i w (d+1)/2} P(e^{iw}) is real for P (sign +1) and imaginary for Q (sign -1)
        let (mut re, mut im) = (0f64, 0f64);
        for k in 0..=d + 1 {
            let ck = c[k] + sign * c[d + 1 - k];
            let ph = w * ((d + 1) as f64 / 2.0 - k as f64);
            re += ck * ph.cos();
            im += ck * ph.sin();
        }
        if sign > 0.0 { re } else { im }
    };
    let mut out = Vec::new();
    let n = 20000;
    for sign in [1.0, -1.0] {
        let mut prev = eval(1e-6, sign);
        for i in 1..n {
            let w = std::f64::consts::PI * i as f64 / n as f64;
            let v = eval(w, sign);
            if v * prev < 0.0 {
                out.push(w - std::f64::consts::PI / n as f64 / 2.0);
            }
            prev = v;
        }
    }
    out.sort_by(|x, y| x.partial_cmp(y).unwrap());
    out
}

#[test]
fn nlsf2a_has_its_lsfs() {
    let mut seed = 1u32;
    for order in [10usize, 16] {
        for _ in 0..200 {
            let mut nlsf = vec![0i32; order];
            let space = 32768 / (order as i32 + 1);
            for (i, v) in nlsf.iter_mut().enumerate() {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                *v = (i as i32 + 1) * space + ((seed >> 16) as i32 % (2 * space / 3)) - space / 3;
            }
            nlsf.sort();
            let dmin = vec![250i32; order + 1];
            crate::silk::nlsf_stabilize(&mut nlsf, &dmin);
            let a = crate::silk::nlsf2a(&nlsf);
            let af: Vec<f64> = a[..order].iter().map(|&x| x as f64 / 4096.0).collect();
            let got = lsfs_of(&af);
            assert_eq!(got.len(), order, "{nlsf:?} {a:?}");
            for (g, n) in got.iter().zip(&nlsf) {
                let want = std::f64::consts::PI * *n as f64 / 32768.0;
                assert!((g - want).abs() < 0.02, "order {order}: lsf {g} want {want}; {nlsf:?} {a:?}");
            }
        }
    }
}

#[test]
fn celt_caps_computed_equal_remembered() {
    let c = crate::celt_pvq::cache();
    for (k, row) in crate::celt_tables::CACHE_CAPS.iter().enumerate() {
        let got: Vec<i32> = c.caps[k].to_vec();
        let want: Vec<i32> = row.iter().map(|&v| v as i32).collect();
        assert_eq!(got, want, "caps row {k} (LM {}, C {})", k / 2, k % 2 + 1);
    }
}

// ---- the range encoder (RFC 6716 4.1, the encoder's side), for the tests ----

use crate::opus_range::{Op, Range, CAPTURE};

const TOP: u32 = 1 << 31;
const BOT: u32 = TOP >> 8;
const SHIFT: u32 = 23;

#[derive(Clone)]
pub(crate) struct Enc {
    front: Vec<u8>,
    end: Vec<u8>,
    val: u32,
    pub rng: u32,
    rem: i32,
    ext: u32,
    window: u32,
    used: u32,
    pub nbits: i32,
}

fn ilog(v: u32) -> u32 {
    32 - v.leading_zeros()
}

impl Enc {
    pub(crate) fn new() -> Enc {
        Enc { front: Vec::new(), end: Vec::new(), val: 0, rng: TOP, rem: -1, ext: 0, window: 0, used: 0, nbits: 33 }
    }

    fn carry_out(&mut self, c: u32) {
        if c != 0xFF {
            let carry = c >> 8;
            if self.rem >= 0 {
                self.front.push((self.rem as u32 + carry) as u8);
            }
            for _ in 0..self.ext {
                self.front.push((0xFF + carry) as u8);
            }
            self.ext = 0;
            self.rem = (c & 0xFF) as i32;
        } else {
            self.ext += 1;
        }
    }

    fn normalize(&mut self) {
        while self.rng <= BOT {
            self.carry_out(self.val >> SHIFT);
            self.val = (self.val << 8) & (TOP - 1);
            self.rng <<= 8;
            self.nbits += 8;
        }
    }

    pub(crate) fn encode(&mut self, fl: u32, fh: u32, ft: u32) {
        let r = self.rng / ft;
        if fl > 0 {
            self.val += self.rng - r * (ft - fl);
            self.rng = r * (fh - fl);
        } else {
            self.rng -= r * (ft - fh);
        }
        self.normalize();
    }

    pub(crate) fn raw(&mut self, v: u32, n: u32) {
        let mut window = self.window as u64 | ((v as u64) << self.used);
        let mut used = self.used + n;
        while used >= 8 {
            self.end.push(window as u8);
            window >>= 8;
            used -= 8;
        }
        self.window = window as u32;
        self.used = used;
        self.nbits += n as i32;
    }

    pub(crate) fn tell(&self) -> i32 {
        self.nbits - ilog(self.rng) as i32
    }

    /// The frame, `size` bytes (None if it does not fit).
    pub(crate) fn finish(mut self, size: usize) -> Option<Vec<u8>> {
        let mut l = 32 - ilog(self.rng) as i32;
        let mut msk = (TOP - 1) >> l;
        let mut end = (self.val.wrapping_add(msk)) & !msk;
        if (end | msk) >= self.val.wrapping_add(self.rng) {
            l += 1;
            msk >>= 1;
            end = (self.val.wrapping_add(msk)) & !msk;
        }
        while l > 0 {
            self.carry_out(end >> SHIFT);
            end = (end << 8) & (TOP - 1);
            l -= 8;
        }
        if self.rem >= 0 || self.ext > 0 {
            self.carry_out(0);
        }
        let partial = (self.used > 0) as usize;
        if self.front.len() + self.end.len() + partial > size {
            return None;
        }
        let mut out = vec![0u8; size];
        out[..self.front.len()].copy_from_slice(&self.front);
        for (k, &b) in self.end.iter().enumerate() {
            out[size - 1 - k] = b;
        }
        if partial == 1 {
            out[size - 1 - self.end.len()] |= self.window as u8;
        }
        Some(out)
    }

    pub(crate) fn play(&mut self, ops: &[Op]) {
        for op in ops {
            match *op {
                Op::Sym(fl, fh, ft) => self.encode(fl, fh, ft),
                Op::Raw(v, n) => self.raw(v, n),
                Op::Skip(n) => self.nbits += n,
                Op::Shrink => {}
            }
        }
    }
}

fn lcg(s: &mut u64) -> u32 {
    *s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    (*s >> 33) as u32
}

#[test]
fn range_coder_round_trip() {
    let mut seed = 7u64;
    for round in 0..2000 {
        let mut e = Enc::new();
        let mut want: Vec<(u32, u32, i32)> = Vec::new();
        let n = 1 + lcg(&mut seed) as usize % 60;
        let mut ops = Vec::new();
        for _ in 0..n {
            let kind = lcg(&mut seed) % 5;
            let a = match kind {
                0 => 2 + lcg(&mut seed) % 300,
                1 => 1 + lcg(&mut seed) % 15,
                2 => 1 + lcg(&mut seed) % 24,
                3 => 2 + lcg(&mut seed) % 100_000,
                _ => 0,
            };
            let v = match kind {
                0 => lcg(&mut seed) % a,
                1 => (lcg(&mut seed) % 4 == 0) as u32,
                2 => lcg(&mut seed) & ((1u32 << a) - 1),
                3 => lcg(&mut seed) % a,
                _ => lcg(&mut seed) % 4,
            };
            match kind {
                0 => e.encode(v, v + 1, a),
                1 => e.encode(if v == 1 { (1 << a) - 1 } else { 0 }, if v == 1 { 1 << a } else { (1 << a) - 1 }, 1 << a),
                2 => e.raw(v, a),
                3 => {
                    let ft = a - 1;
                    let ftb = ilog(ft);
                    if ftb > 8 {
                        let s = ftb - 8;
                        let fl = v >> s;
                        e.encode(fl, fl + 1, (ft >> s) + 1);
                        e.raw(v & ((1 << s) - 1), s);
                    } else {
                        e.encode(v, v + 1, a);
                    }
                }
                _ => {
                    // an ICDF of four symbols in 1/256
                    let icdf = [200u32, 120, 40, 0];
                    let fl = if v == 0 { 0 } else { 256 - icdf[v as usize - 1] };
                    e.encode(fl, 256 - icdf[v as usize], 256);
                }
            }
            ops.push((kind, a));
            want.push((kind, v, e.tell()));
        }
        let rng = e.rng;
        let size = (e.tell() as usize).div_ceil(8) + 1;
        let bytes = e.finish(size).expect("fits");
        let mut d = Range::new(&bytes);
        for (k, (&(kind, a), &(_, v, tell))) in ops.iter().zip(&want).enumerate() {
            let got = match kind {
                0 => {
                    let s = d.decode(a);
                    d.update(s, s + 1, a);
                    s
                }
                1 => d.bit_logp(a) as u32,
                2 => d.bits(a),
                3 => d.uint(a),
                _ => d.icdf(&[200, 120, 40, 0], 8) as u32,
            };
            assert_eq!(got, v, "round {round} symbol {k}");
            assert_eq!(d.tell(), tell, "round {round} symbol {k}: tell");
        }
        assert_eq!(d.rng(), rng, "round {round}: final range");
        assert!(!d.error);
    }
}

/// Decodes `p` with a fresh decoder of `ch` channels, keeping what each range decoder read.
fn decode_logged(p: &[u8], ch: usize) -> (Vec<f32>, Vec<Vec<Op>>) {
    CAPTURE.with(|c| *c.borrow_mut() = Some(Vec::new()));
    let mut d = crate::opus::Decoder::new(ch);
    let out = d.decode(Some(p)).unwrap_or_default();
    let logs = CAPTURE.with(|c| c.borrow_mut().take()).unwrap_or_default();
    (out, logs)
}

/// The packet writer: for every TOC configuration, frames of random bytes are decoded, what was
/// read is written again by the encoder above (a valid frame of SILK, hybrid or CELT, ending
/// where its bits end), and decoding that gives the same sound and the same symbols.
#[test]
fn every_config_written_again_decodes_the_same() {
    let mut seed = 99u64;
    for config in 0u8..32 {
        for stereo in [0u8, 1] {
            let toc = config << 3 | stereo << 2;
            let mut written = 0;
            let mut why = [0; 3];
            for trial in 0..1500 {
                if written >= 12 {
                    break;
                }
                let len = 2 + (lcg(&mut seed) as usize % if config < 12 { 14 + 8 * (trial % 3) } else { 160 });
                let mut p = vec![toc];
                p.extend((0..len).map(|_| lcg(&mut seed) as u8));
                let ch = 1 + (trial % 2);
                let (out_a, logs) = decode_logged(&p, ch);
                if logs.len() != 1 || logs[0].contains(&Op::Shrink) {
                    why[(logs.len() != 1) as usize] += 1;
                    continue;
                }
                let mut e = Enc::new();
                e.play(&logs[0]);
                // SILK alone does not look at the frame's length (only whether a redundant frame
                // could follow): such a frame is written at the length it needs
                let need = (e.tell() as usize).div_ceil(8);
                let size = if config < 12 && need > len { need } else { len };
                let Some(frame) = e.clone().finish(size).or_else(|| if config < 12 { e.finish(size + 1) } else { None }) else {
                    why[2] += 1;
                    continue;
                };
                let mut q = vec![toc];
                q.extend(frame);
                let (out_b, logs_b) = decode_logged(&q, ch);
                assert_eq!(logs_b.len(), 1, "config {config}");
                assert_eq!(logs_b[0], logs[0], "config {config} stereo {stereo} trial {trial}: symbols");
                assert!(out_a.len() == out_b.len() && out_a.iter().zip(&out_b).all(|(x, y)| x.to_bits() == y.to_bits()), "config {config}: sound");
                written += 1;
            }
            assert!(written >= 10, "config {config} stereo {stereo}: only {written} frames written ({why:?}: shrunk, several, too long)");
        }
    }
}

// ---- the tables, each checked by what it must be ----

fn icdf_ok(t: &[u8], name: &str) {
    assert_eq!(*t.last().unwrap(), 0, "{name}: does not end at 0 (its PDF sums to less)");
    for w in t.windows(2) {
        assert!(w[0] >= w[1], "{name}: not falling {t:?}");
    }
    // a symbol of no chance before the end: the PDF summed to more than it may
    assert!(t[..t.len() - 1].iter().all(|&v| v > 0) || t.len() == 1, "{name}: a symbol that cannot occur {t:?}");
}

#[test]
fn silk_tables_are_what_they_must_be() {
    use crate::silk_tables::*;
    icdf_ok(&TYPE_NO_VAD, "type/no VAD");
    icdf_ok(&TYPE_VAD, "type/VAD");
    for (i, t) in GAIN_MSB.iter().enumerate() {
        icdf_ok(t, &format!("gain MSB {i}"));
    }
    for (t, n) in [(&UNIFORM3[..], "u3"), (&UNIFORM4[..], "u4"), (&UNIFORM5[..], "u5"), (&UNIFORM6[..], "u6"), (&UNIFORM8[..], "u8"), (&DELTA_GAIN[..], "delta gain"), (&LBRR_40[..], "lbrr40"), (&LBRR_60[..], "lbrr60"), (&STEREO_JOINT[..], "stereo"), (&STEREO_ONLY_MID[..], "only mid"), (&NLSF_EXT[..], "ext"), (&NLSF_INTERP[..], "interp"), (&PITCH_LAG[..], "lag"), (&PITCH_DELTA[..], "delta lag"), (&PITCH_CONTOUR_NB_20[..], "c nb20"), (&PITCH_CONTOUR_NB_10[..], "c nb10"), (&PITCH_CONTOUR_20[..], "c 20"), (&PITCH_CONTOUR_10[..], "c 10"), (&LTP_PER_INDEX[..], "per"), (&LTP_GAIN_ICDF_0[..], "ltp0"), (&LTP_GAIN_ICDF_1[..], "ltp1"), (&LTP_GAIN_ICDF_2[..], "ltp2"), (&LTP_SCALE[..], "ltp scale"), (&LSB[..], "lsb")] {
        icdf_ok(t, n);
    }
    for t in NLSF_CB1_ICDF_NB_MB.iter().chain(&NLSF_CB1_ICDF_WB) {
        icdf_ok(t, "nlsf cb1");
    }
    for t in NLSF_CB2_ICDF_NB_MB.iter().chain(&NLSF_CB2_ICDF_WB) {
        icdf_ok(t, "nlsf cb2");
    }
    for t in RATE_LEVEL.iter() {
        icdf_ok(t, "rate level");
    }
    for t in PULSES_PER_BLOCK.iter() {
        icdf_ok(t, "pulses");
    }
    // each split table for p pulses has p + 1 entries, at p (p + 1) / 2 - 1
    for p in 1..=16usize {
        assert_eq!(SHELL_OFFSETS[p], p * (p + 1) / 2 - 1);
        for (k, t) in SHELL.iter().enumerate() {
            let s = &t[SHELL_OFFSETS[p]..SHELL_OFFSETS[p] + p + 1];
            assert_eq!(s[p], 0, "shell {k} p {p}");
            for w in s.windows(2) {
                assert!(w[0] >= w[1], "shell {k} p {p}: {s:?}");
            }
        }
    }
    assert_eq!(SHELL_OFFSETS[16] + 17, 152);
    for r in SIGN.iter() {
        assert!(r.iter().all(|&v| v > 0));
    }
    // sizes that must agree
    assert_eq!(PITCH_CONTOUR_NB_20.len(), CB_LAGS_NB_20.len());
    assert_eq!(PITCH_CONTOUR_NB_10.len(), CB_LAGS_NB_10.len());
    assert_eq!(PITCH_CONTOUR_20.len(), CB_LAGS_20.len());
    assert_eq!(PITCH_CONTOUR_10.len(), CB_LAGS_10.len());
    assert_eq!((LTP_GAIN_ICDF_0.len(), LTP_GAIN_ICDF_1.len(), LTP_GAIN_ICDF_2.len()), (LTP_VQ_0.len(), LTP_VQ_1.len(), LTP_VQ_2.len()));
    // codebooks: rising vectors; stage-2 PDFs and predictors in range
    for r in NLSF_CB1_NB_MB.iter() {
        assert!(r.windows(2).all(|w| w[0] < w[1]), "{r:?}");
    }
    for r in NLSF_CB1_WB.iter() {
        assert!(r.windows(2).all(|w| w[0] < w[1]), "{r:?}");
    }
    assert!(NLSF_DELTA_MIN_NB_MB.iter().sum::<i32>() < 32768);
    assert!(NLSF_DELTA_MIN_WB.iter().sum::<i32>() < 32768);
    // the cosine table: 2 cos(pi i / 128) in Q12, within a rounding
    for (i, &v) in LSF_COS_Q12.iter().enumerate() {
        let want = 8192.0 * (std::f64::consts::PI * i as f64 / 128.0).cos();
        assert!((v as f64 - want).abs() <= 2.0, "cos {i}: {v} want {want}");
    }
    // the orders are permutations
    for o in [&LSF_ORDER_10[..], &LSF_ORDER_16[..]] {
        let mut s = o.to_vec();
        s.sort();
        assert_eq!(s, (0..o.len()).collect::<Vec<_>>());
    }
    // stereo weights rise and are symmetric
    for i in 0..16 {
        assert_eq!(STEREO_PRED_Q13[i], -STEREO_PRED_Q13[15 - i]);
    }
    assert!(STEREO_PRED_Q13.windows(2).all(|w| w[0] < w[1]));
    // the fractional FIR: each phase with its mirror passes DC at 1 (Q15), within a rounding
    for j in 0..12 {
        let s: i32 = FRAC_FIR_12[j].iter().sum::<i32>() + FRAC_FIR_12[11 - j].iter().sum::<i32>();
        assert!((s - 32768).abs() < 64, "phase {j}: {s}");
    }
}

#[test]
fn celt_tables_are_what_they_must_be() {
    use crate::celt_tables::*;
    assert!(EBANDS.windows(2).all(|w| w[0] < w[1]));
    for i in 0..NB_EBANDS {
        let w = (EBANDS[i + 1] - EBANDS[i]) as f64;
        assert_eq!(LOGN[i], (8.0 * w.log2() - 1e-9).ceil() as i32, "logN {i}");
    }
    for (i, &v) in LOG2_FRAC.iter().enumerate() {
        assert_eq!(v, (8.0 * ((i + 1) as f64).log2() - 1e-9).ceil() as i32, "log2_frac {i}");
    }
    for t in [&SPREAD_ICDF[..], &TRIM_ICDF[..], &TAPSET_ICDF[..], &SMALL_ENERGY_ICDF[..]] {
        icdf_ok(t, "celt");
    }
    for lm in 0..4 {
        for intra in 0..2 {
            let m = &E_PROB_MODEL[lm][intra];
            for b in 0..21 {
                assert!(m[2 * b] > 0 && m[2 * b + 1] > 0, "prob model {lm} {intra} {b}");
            }
        }
    }
    for row in BAND_ALLOCATION.windows(2) {
        assert!(row[0].iter().zip(&row[1]).all(|(a, b)| a <= b), "allocation rows rise");
    }
    assert!(BAND_ALLOCATION[0].iter().all(|&v| v == 0));
    // the window is power-complementary over the overlap (perfect reconstruction)
    let w = crate::celt::celt_window();
    for i in 0..120 {
        let s = w[i] * w[i] + w[119 - i] * w[119 - i];
        assert!((s - 1.0).abs() < 1e-6, "window {i}: {s}");
    }
    // the comb filter's taps sum to less than one
    for g in COMB_GAINS.iter() {
        assert!(g[0] + 2.0 * (g[1] + g[2]) <= 1.0 + 1e-6);
    }
}

/// The inverse MDCT (an FFT of n/4 points) against its definition, at every size.
#[test]
fn imdct_equals_its_definition() {
    let mut seed = 5u64;
    for lm in 0..4 {
        let n = 120usize << lm;
        let x: Vec<f32> = (0..n).map(|_| (lcg(&mut seed) as f32 / u32::MAX as f32) - 0.5).collect();
        let mut y = vec![0f32; 2 * n];
        crate::celt::mdct(lm).imdct(&x, 1, &mut y);
        let mut worst = 0f64;
        let mut peak = 0f64;
        for t in 0..2 * n {
            let mut s = 0f64;
            for (k, &v) in x.iter().enumerate() {
                s += v as f64 * (std::f64::consts::PI / n as f64 * (t as f64 + 0.5 + n as f64 / 2.0) * (k as f64 + 0.5)).cos();
            }
            worst = worst.max((s - y[t] as f64).abs());
            peak = peak.max(s.abs());
        }
        assert!(worst < 1e-4 * peak.max(1.0), "lm {lm}: off by {worst} of {peak}");
    }
}

/// PVQ: the codebook sizes against counting, and the decoding of every index in small codebooks
/// gives each vector once.
#[test]
fn pvq_codebooks_enumerated() {
    use crate::celt_pvq::{cwrsi, pvq_u, pvq_v};
    fn count(n: usize, k: i32) -> u64 {
        if n == 0 {
            return (k == 0) as u64;
        }
        (-k..=k).map(|v| count(n - 1, k - v.abs())).sum()
    }
    for n in 1..8 {
        for k in 0..7 {
            assert_eq!(pvq_v(n, k), count(n, k as i32), "V({n},{k})");
        }
    }
    // U's recurrence
    for n in 1..40 {
        for k in 1..40 {
            let a = pvq_u(n, k) as u64;
            let b = pvq_u(n - 1, k) as u64 + pvq_u(n, k - 1) as u64 + pvq_u(n - 1, k - 1) as u64;
            if b < u32::MAX as u64 && n > 1 {
                assert_eq!(a, b, "U({n},{k})");
            }
        }
    }
    for n in 2..7 {
        for k in 1..6 {
            let v = pvq_v(n, k) as u32;
            let mut seen = std::collections::HashSet::new();
            for i in 0..v {
                let mut y = vec![0i32; n];
                let yy = cwrsi(n, k, i, &mut y);
                assert_eq!(y.iter().map(|v| v.abs()).sum::<i32>(), k as i32);
                assert_eq!(yy, y.iter().map(|v| (v * v) as f32).sum::<f32>());
                assert!(seen.insert(y.clone()), "n {n} k {k}: {y:?} twice");
            }
        }
    }
}

// ---- packets (RFC 6716 3) ----

#[test]
fn packets_framed_as_the_rfc_says() {
    use crate::opus::{parse_packet, Bandwidth, Mode, Toc};
    // the TOC's 32 configurations
    let sizes = [480, 960, 1920, 2880, 480, 960, 1920, 2880, 480, 960, 1920, 2880, 480, 960, 480, 960, 120, 240, 480, 960, 120, 240, 480, 960, 120, 240, 480, 960, 120, 240, 480, 960];
    for c in 0u8..32 {
        let t = Toc::read(c << 3);
        assert_eq!(t.frame_size, sizes[c as usize], "config {c}");
        assert_eq!(t.mode, if c < 12 { Mode::Silk } else if c < 16 { Mode::Hybrid } else { Mode::Celt });
        let bw = match c {
            0..=3 | 16..=19 => Bandwidth::Narrow,
            4..=7 => Bandwidth::Medium,
            8..=11 | 20..=23 => Bandwidth::Wide,
            12 | 13 | 24..=27 => Bandwidth::SuperWide,
            _ => Bandwidth::Full,
        };
        assert_eq!(t.bandwidth, bw, "config {c}");
    }
    let toc = 31 << 3;
    // code 0: one frame, the rest
    let b1 = [toc, 1, 2, 3];
    let p = parse_packet(&b1, false).unwrap();
    assert_eq!(p.frames, vec![&[1u8, 2, 3][..]]);
    // code 1: two equal; an odd length is wrong
    let b2 = [toc | 1, 1, 2, 3, 4];
    let p = parse_packet(&b2, false).unwrap();
    assert_eq!(p.frames, vec![&[1u8, 2][..], &[3, 4][..]]);
    assert!(parse_packet(&[toc | 1, 1, 2, 3], false).is_err());
    // code 2: the first's length, one or two bytes
    let b3 = [toc | 2, 1, 9, 7, 7];
    let p = parse_packet(&b3, false).unwrap();
    assert_eq!(p.frames, vec![&[9u8][..], &[7, 7][..]]);
    let mut q = vec![toc | 2, 252, 1];
    q.extend(vec![5u8; 256 + 3]);
    let p = parse_packet(&q, false).unwrap();
    assert_eq!((p.frames[0].len(), p.frames[1].len()), (256, 3));
    assert!(parse_packet(&[toc | 2, 5, 1], false).is_err());
    // code 3, CBR, with padding (255 means 254 more and another byte)
    let mut q = vec![toc | 3, 0x40 | 3, 255, 2];
    q.extend([1, 1, 2, 2, 3, 3]);
    q.extend(vec![0u8; 256]);
    let p = parse_packet(&q, false).unwrap();
    assert_eq!(p.frames, vec![&[1u8, 1][..], &[2, 2][..], &[3, 3][..]]);
    // code 3, VBR
    let b4 = [toc | 3, 0x80 | 3, 1, 2, 9, 8, 8, 7, 7, 7];
    let p = parse_packet(&b4, false).unwrap();
    assert_eq!(p.frames, vec![&[9u8][..], &[8, 8][..], &[7, 7, 7][..]]);
    // no frames, or more than 120 ms
    assert!(parse_packet(&[toc | 3, 0], false).is_err());
    assert!(parse_packet(&[toc | 3, 49], false).is_err());
    assert!(parse_packet(&[(1 << 3) | 3, 7], false).is_err());
    // a frame of more than 1275 bytes
    let mut q = vec![toc];
    q.extend(vec![0u8; 1276]);
    assert!(parse_packet(&q, false).is_err());
    assert!(parse_packet(&[], false).is_err());
    // self-delimited (Appendix B): the last frame's length given; what follows is the next packet's
    let b5 = [toc, 2, 5, 6, 99, 99];
    let p = parse_packet(&b5, true).unwrap();
    assert_eq!((p.frames, p.len), (vec![&[5u8, 6][..]], 4));
    let b6 = [toc | 1, 1, 5, 6, 99];
    let p = parse_packet(&b6, true).unwrap();
    assert_eq!((p.frames, p.len), (vec![&[5u8][..], &[6][..]], 4));
}

/// Nothing a packet holds panics the decoder: random packets of every TOC and code, and every
/// truncation of them, in mono and stereo decoders, one after another (so the state carries).
#[test]
fn odd_packets_never_panic() {
    let mut seed = 3u64;
    for ch in [1usize, 2] {
        let mut d = crate::opus::Decoder::new(ch);
        for k in 0..1500 {
            let len = lcg(&mut seed) as usize % if k % 7 == 0 { 1500 } else { 120 };
            let mut p: Vec<u8> = (0..len).map(|_| lcg(&mut seed) as u8).collect();
            if !p.is_empty() && k % 3 == 0 {
                p[0] = (k as u8 % 32) << 3 | (p[0] & 7);
            }
            let r = d.decode(Some(&p));
            if let Ok(v) = r {
                assert!(v.iter().all(|x| x.is_finite()), "{k}: not finite");
                assert!(v.len() <= 5760 * ch);
            }
            if k % 50 == 0 {
                for cut in 0..p.len().min(80) {
                    let _ = d.decode(Some(&p[..cut]));
                }
                let _ = d.decode(None);
            }
        }
    }
    // multistream: random packets for 6 channels
    let mut m = crate::opus::MultiStream::new(6, 4, 2, &[0, 4, 1, 2, 3, 5]).unwrap();
    for _ in 0..300 {
        let len = lcg(&mut seed) as usize % 600;
        let p: Vec<u8> = (0..len).map(|_| lcg(&mut seed) as u8).collect();
        if let Ok(v) = m.decode(&p) {
            assert_eq!(v.len() % 6, 0);
        }
    }
}

// ---- Ogg Opus (RFC 7845) ----

fn ogg_page(serial: u32, seq: u32, granule: u64, flags: u8, lacing: &[u8], body: &[u8]) -> Vec<u8> {
    let mut p = b"OggS".to_vec();
    p.push(0);
    p.push(flags);
    p.extend(granule.to_le_bytes());
    p.extend(serial.to_le_bytes());
    p.extend(seq.to_le_bytes());
    p.extend([0u8; 4]);
    p.push(lacing.len() as u8);
    p.extend(lacing);
    p.extend(body);
    let c = crate::vorbis::page_crc(&p);
    p[22..26].copy_from_slice(&c.to_le_bytes());
    p
}

fn lacing_of(len: usize) -> Vec<u8> {
    let mut l = vec![255u8; len / 255];
    l.push((len % 255) as u8);
    l
}

fn opus_head(ch: u8, pre_skip: u16, gain_q8: i16, family: u8, streams: u8, coupled: u8, mapping: &[u8]) -> Vec<u8> {
    let mut h = b"OpusHead".to_vec();
    h.push(1);
    h.push(ch);
    h.extend(pre_skip.to_le_bytes());
    h.extend(48000u32.to_le_bytes());
    h.extend(gain_q8.to_le_bytes());
    h.push(family);
    if family != 0 {
        h.push(streams);
        h.push(coupled);
        h.extend(mapping);
    }
    h
}

/// An Ogg Opus stream: the headers, then `per_page` packets a page; each page's granule the
/// end of its last packet from `start`, the last page's `last` if given.
fn ogg_opus(head: &[u8], packets: &[Vec<u8>], per_page: usize, start: u64, last: Option<u64>, durs: &[u64]) -> Vec<u8> {
    let serial = 0x5048_4149;
    let mut out = ogg_page(serial, 0, 0, 2, &lacing_of(head.len()), head);
    let tags = b"OpusTags\x04\0\0\0Phai\x01\0\0\0\x0b\0\0\0TITLE=Tone1".to_vec();
    out.extend(ogg_page(serial, 1, 0, 0, &lacing_of(tags.len()), &tags));
    let mut g = start;
    let mut seq = 2;
    let pages: Vec<_> = packets.chunks(per_page).collect();
    let mut k = 0;
    for (i, chunk) in pages.iter().enumerate() {
        let mut lacing = Vec::new();
        let mut body = Vec::new();
        for p in chunk.iter() {
            lacing.extend(lacing_of(p.len()));
            body.extend(p);
            g += durs[k];
            k += 1;
        }
        let end = i + 1 == pages.len();
        let gran = if end { last.unwrap_or(g) } else { g };
        out.extend(ogg_page(serial, seq, gran, if end { 4 } else { 0 }, &lacing, &body));
        seq += 1;
    }
    out
}

/// CELT packets of random bytes, 20 ms each (deterministic sound, valid framing).
fn celt_packets(n: usize, stereo: bool, seed: &mut u64) -> Vec<Vec<u8>> {
    (0..n)
        .map(|_| {
            let len = 20 + lcg(seed) as usize % 100;
            let mut p = vec![31 << 3 | (stereo as u8) << 2];
            p.extend((0..len).map(|_| lcg(seed) as u8));
            p
        })
        .collect()
}

fn raw_decode(packets: &[Vec<u8>], ch: usize) -> Vec<f32> {
    let mut d = crate::opus::Decoder::new(ch);
    let mut v = Vec::new();
    for p in packets {
        v.extend(d.decode(Some(p)).unwrap());
    }
    v
}

#[test]
fn ogg_opus_trimmed_by_its_granules() {
    let mut seed = 11u64;
    for (ch, stereo) in [(1usize, false), (2, true)] {
        let packets = celt_packets(50, stereo, &mut seed);
        let raw = raw_decode(&packets, ch);
        let durs = vec![960u64; 50];
        for (pre, last, gain) in [(312u16, 48000 - 500, 0i16), (0, 48000, 0), (3840, 47999, 6 * 256), (100, 960 * 3, -3 * 256)] {
            let head = opus_head(ch as u8, pre, gain, 0, 0, 0, &[]);
            let b = ogg_opus(&head, &packets, 7, 0, Some(last), &durs);
            let r = crate::ogg_opus::Reader::open(&b).unwrap();
            assert_eq!(r.total, last - pre as u64);
            assert_eq!(r.tags.len() > 8, true);
            let (c, v) = crate::ogg_opus::decode(&b).unwrap();
            assert_eq!(c as usize, ch);
            assert_eq!(v.len(), (last - pre as u64) as usize * ch, "pre {pre} last {last}");
            let scale = 10f32.powf(gain as f32 / (20.0 * 256.0)) / 32768.0;
            let want = &raw[pre as usize * ch..last as usize * ch];
            assert!(v.iter().zip(want).all(|(a, b)| a.to_bits() == (b * scale).to_bits()));
        }
    }
}

#[test]
fn ogg_opus_odd_streams() {
    let mut seed = 12u64;
    let packets = celt_packets(3, false, &mut seed);
    let durs = vec![960u64; 3];
    // a pre-skip longer than the stream: nothing plays, nothing breaks
    let b = ogg_opus(&opus_head(1, 5000, 0, 0, 0, 0, &[]), &packets, 3, 0, Some(2880), &durs);
    let (_, v) = crate::ogg_opus::decode(&b).unwrap();
    assert!(v.is_empty());
    // packets of 255 and 510 bytes (a lacing of 255 then 0), and a page of 255 lacing values
    let mut big = Vec::new();
    for len in [255usize, 510, 254, 256] {
        let mut p = vec![31 << 3];
        p.extend((1..len).map(|_| lcg(&mut seed) as u8));
        big.push(p);
    }
    let mut small: Vec<Vec<u8>> = (0..255).map(|_| vec![16 << 3, lcg(&mut seed) as u8, lcg(&mut seed) as u8]).collect();
    small.extend(big.clone());
    let mut durs: Vec<u64> = vec![120; 255];
    durs.extend([960u64; 4]);
    let total: u64 = durs.iter().sum();
    let b = ogg_opus(&opus_head(1, 0, 0, 0, 0, 0, &[]), &small, 255, 0, Some(total), &durs);
    let (_, v) = crate::ogg_opus::decode(&b).unwrap();
    assert_eq!(v.len() as u64, total);
    let raw = raw_decode(&small, 1);
    assert!(v.iter().zip(&raw).all(|(a, b)| a.to_bits() == (b / 32768.0).to_bits()));
    // a page that lies about its CRC: one error, the rest plays
    let packets = celt_packets(40, false, &mut seed);
    let durs = vec![960u64; 40];
    let mut b = ogg_opus(&opus_head(1, 312, 0, 0, 0, 0, &[]), &packets, 4, 0, None, &durs);
    let mut pages = Vec::new();
    let mut at = 0;
    while at < b.len() {
        pages.push(at);
        let ns = b[at + 26] as usize;
        at += 27 + ns + b[at + 27..at + 27 + ns].iter().map(|&x| x as usize).sum::<usize>();
    }
    b[pages[5] + 40] ^= 0x55;
    let mut r = crate::ogg_opus::Reader::open(&b).unwrap();
    let (mut ok, mut bad, mut n) = (0, 0, 0);
    while let Some(x) = r.next(&b) {
        match x {
            Ok(v) => {
                ok += 1;
                n += v.len();
            }
            Err(_) => bad += 1,
        }
    }
    assert_eq!(bad, 1);
    assert!(ok >= 30 && n == (40 - 4) * 960 - 312, "{ok} {n}");
    // every byte changed in turn: never a panic, and the reading ends
    let good = ogg_opus(&opus_head(2, 312, 0, 0, 0, 0, &[]), &celt_packets(4, true, &mut seed), 2, 0, None, &[960; 4]);
    for i in 0..good.len() {
        for x in [0x01u8, 0xFF] {
            let mut b = good.clone();
            b[i] ^= x;
            if let Ok(mut r) = crate::ogg_opus::Reader::open(&b) {
                let mut steps = 0;
                while r.next(&b).is_some() {
                    steps += 1;
                    assert!(steps < 1000);
                }
                let _ = r.seek(&b, 5000);
                while r.next(&b).is_some() {}
            }
        }
    }
    // truncated at every length
    for cut in 0..good.len() {
        if let Ok(mut r) = crate::ogg_opus::Reader::open(&good[..cut]) {
            while r.next(&good[..cut]).is_some() {}
        }
    }
}

/// Eight channels (7.1, family 1: five streams, three coupled), each channel the stream it maps.
#[test]
fn ogg_opus_eight_channels() {
    let mut seed = 13u64;
    let mapping = [0u8, 6, 1, 2, 3, 4, 5, 7];
    let (streams, coupled) = (5usize, 3usize);
    let mut per_stream: Vec<Vec<Vec<u8>>> = Vec::new();
    for s in 0..streams {
        per_stream.push(celt_packets(10, s < coupled, &mut seed));
    }
    // multistream packets: all but the last self-delimited (Appendix B)
    let mut packets = Vec::new();
    for k in 0..10 {
        let mut p = Vec::new();
        for s in 0..streams {
            let f = &per_stream[s][k];
            p.push(f[0]);
            if s + 1 < streams {
                let n = f.len() - 1;
                if n < 252 {
                    p.push(n as u8);
                } else {
                    p.push((252 + (n - 252) % 4) as u8);
                    p.push(((n - 252) / 4) as u8);
                }
            }
            p.extend(&f[1..]);
        }
        packets.push(p);
    }
    let head = opus_head(8, 0, 0, 1, streams as u8, coupled as u8, &mapping);
    let b = ogg_opus(&head, &packets, 3, 0, None, &[960; 10]);
    let (ch, v) = crate::ogg_opus::decode(&b).unwrap();
    assert_eq!((ch, v.len()), (8, 9600 * 8));
    let decoded: Vec<Vec<f32>> = (0..streams).map(|s| raw_decode(&per_stream[s], if s < coupled { 2 } else { 1 })).collect();
    for (k, &m) in mapping.iter().enumerate() {
        let m = m as usize;
        let (s, sub, n) = if m < 2 * coupled { (m / 2, m % 2, 2) } else { (m - coupled, 0, 1) };
        for f in 0..9600 {
            assert_eq!(v[f * 8 + k].to_bits(), (decoded[s][f * n + sub] / 32768.0).to_bits(), "channel {k} frame {f}");
        }
    }
    // through the player's decoder: Vorbis's order made WAVE's (FL FR FC LFE BL BR SL SR)
    let mut d = crate::stream::Decoder::open(std::sync::Arc::from(b.clone().into_boxed_slice())).unwrap();
    assert_eq!((d.kind, d.rate, d.channels, d.total), (crate::stream::Kind::Opus, 48000, 8, 9600));
    let block = d.next().unwrap().unwrap();
    let order = [0usize, 2, 1, 6, 7, 4, 5, 3];
    for f in 0..100 {
        for (k, &place) in order.iter().enumerate() {
            assert_eq!(block[f * 8 + place].to_bits(), v[f * 8 + k].to_bits());
        }
    }
}

/// Seeking: to the start, the middle, near the end, the end and past it; the samples after the
/// jump are those a reading from the start gives, once the 80 ms pre-roll has settled the decoder.
#[test]
fn ogg_opus_seek() {
    let mut seed = 14u64;
    let packets = celt_packets(300, true, &mut seed);
    let b = ogg_opus(&opus_head(2, 312, 0, 0, 0, 0, &[]), &packets, 5, 0, Some(300 * 960 - 77), &[960; 300]);
    let (_, whole) = crate::ogg_opus::decode(&b).unwrap();
    let total = whole.len() as u64 / 2;
    assert_eq!(total, 300 * 960 - 77 - 312);
    for target in [0u64, 1, 959, 4000, 100_000, 150_001, total - 100, total, total + 5000] {
        let mut r = crate::ogg_opus::Reader::open(&b).unwrap();
        let at = r.seek(&b, target);
        assert_eq!(at, target.min(total));
        let mut v = Vec::new();
        while let Some(x) = r.next(&b) {
            v.extend(x.unwrap());
        }
        assert_eq!(v.len() as u64, (total - at) * 2, "target {target}");
        let want = &whole[at as usize * 2..];
        let worst = v.iter().zip(want).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
        let peak = want.iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!(worst <= peak * 1e-3 + 1e-6, "target {target}: off by {worst} of {peak}");
    }
}

/// A long stream: its granules past 2^32 (a 25-hour position), read through without anything held
/// growing.
#[test]
fn ogg_opus_long_stream() {
    let mut seed = 15u64;
    let n = 4000;
    let packets: Vec<Vec<u8>> = (0..n).map(|_| vec![16 << 3, lcg(&mut seed) as u8, lcg(&mut seed) as u8, 0]).collect();
    let start = 25 * 3600 * 48000u64;
    let b = ogg_opus(&opus_head(1, 312, 0, 0, 0, 0, &[]), &packets, 50, start, None, &vec![120; n]);
    let mut r = crate::ogg_opus::Reader::open(&b).unwrap();
    assert_eq!(r.total, n as u64 * 120 - 312);
    let mut got = 0;
    let mut most = (0, 0);
    while let Some(x) = r.next(&b) {
        got += x.unwrap().len();
        let h = r.held();
        most = (most.0.max(h.0), most.1.max(h.1));
    }
    assert_eq!(got as u64, r.total);
    assert!(most.0 < 1000 && most.1 <= 50, "{most:?}");
    let at = r.seek(&b, 400_000);
    assert_eq!(at, 400_000);
    let mut rest = 0;
    while let Some(x) = r.next(&b) {
        rest += x.unwrap().len();
    }
    assert_eq!(rest as u64, r.total - 400_000);
}
