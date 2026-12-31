//! One program's sound on its way: the bytes it sent, as the protocol counts them, and the stereo frames taken from them.
//!
//! What if:
//! - it sends more than its buffer holds: the rest of that packet is left out, and it is told (OVERFLOW);
//! - it sends too late: what was heard last fades in 5 ms, it is told once (UNDERFLOW), and it goes on when there is
//!   enough again (its prebuffer); nothing that comes late is thrown away;
//! - it is held, thrown away or its program dies in the middle of a wave: the same fade, so there is no click;
//! - it writes over what it sent (a seek backwards): only what is not taken yet can be written over.

use crate::resample::Resampler;
use crate::sample::{Format, Spec};

/// "The server's own" for a buffer's sizes.
pub const DEFAULT: u32 = u32::MAX;
/// The most a stream may hold.
pub const MOST: u32 = 4 << 20;
/// The full volume (PA_VOLUME_NORM).
pub const NORM: u32 = 0x10000;
/// The loudest a volume is taken: twice the slider, 18 dB.
pub const LOUDEST: u32 = 0x20000;

/// A volume as a factor: cubed, as loudness is heard and as every PulseAudio program counts it.
pub fn factor(v: u32) -> f32 {
    (v.min(LOUDEST) as f32 / NORM as f32).powi(3)
}

/// The volume a factor is.
pub fn volume_of(f: f32) -> u32 {
    (f.max(0.0).cbrt() * NORM as f32).round().min(LOUDEST as f32) as u32
}

/// A gain on its way to another, so that no change is a click.
#[derive(Debug, Clone, Copy)]
pub struct Ramp {
    now: [f32; 2],
    step: [f32; 2],
    to: [f32; 2],
    left: u32,
}

impl Ramp {
    pub fn at(v: [f32; 2]) -> Ramp {
        Ramp { now: v, step: [0.0; 2], to: v, left: 0 }
    }
    pub fn go(&mut self, to: [f32; 2], frames: u32) {
        if to != self.to || self.left == 0 && to != self.now {
            let n = frames.max(1);
            self.to = to;
            self.step = [0, 1].map(|i| (to[i] - self.now[i]) / n as f32);
            self.left = n;
        }
    }
    /// Up from nothing to where it is going.
    pub fn rise(&mut self, frames: u32) {
        let to = self.to;
        *self = Ramp::at([0.0; 2]);
        self.go(to, frames);
    }
    #[inline]
    pub fn next(&mut self) -> [f32; 2] {
        if self.left > 0 {
            self.left -= 1;
            self.now = if self.left == 0 { self.to } else { [self.now[0] + self.step[0], self.now[1] + self.step[1]] };
        }
        self.now
    }
    pub fn still(&self) -> bool {
        self.left == 0
    }
}

/// The buffer a stream has, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Buffer {
    pub most: u32,
    pub target: u32,
    pub before: u32,
    pub least: u32,
}

impl Buffer {
    /// How long the card is to hold this stream's sound, in milliseconds (20 to 80): half of what its program allows in all, for
    /// the longer the card can go on alone, the busier the machine may be with nothing heard of it.
    pub fn card_ms(spec: &Spec, target: u32) -> u32 {
        if target == DEFAULT {
            return 80;
        }
        ((target / spec.frame() as u32) as u64 * 500 / spec.rate as u64).clamp(20, 80) as u32
    }

    /// What a program asked for, made what can be. `ours`: the milliseconds the sound waits after this buffer, left out of what
    /// was asked when the program counts them in (ADJUST_LATENCY).
    pub fn settle(spec: &Spec, asked: Buffer, counts_ours: bool, ours: u32) -> Buffer {
        let frame = spec.frame() as u32;
        let ms = |n: u32| ((spec.rate as u64 * n as u64 / 1000) as u32).max(1).saturating_mul(frame).min(MOST / frame * frame);
        let whole = |v: u32| (v / frame).max(1) * frame;
        let most = whole(if asked.most == DEFAULT || asked.most == 0 { MOST } else { asked.most.min(MOST) }).max(ms(30).min(whole(MOST)));
        let mut target = if asked.target == DEFAULT { ms(2000) } else { asked.target.min(most) };
        if counts_ours && asked.target != DEFAULT {
            target = target.saturating_sub(ms(ours));
        }
        // two goes of the loop at the least: one being mixed, one on its way
        let mut target = whole(target.max(ms(20))).min(most);
        let least = whole(if asked.least == DEFAULT || asked.least == 0 { ms(20).min(target / 4) } else { asked.least.min(most / 2) });
        if target < least * 2 {
            target = (least * 2).min(most);
        }
        let top = target + frame - least.min(target);
        let before = if asked.before == DEFAULT { top } else { asked.before.min(top) } / frame * frame;
        Buffer { most, target, before, least }
    }
}

/// What came of one go of the mixer.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Went {
    /// It began to be heard (after a wait).
    pub started: bool,
    /// It ran dry in this go.
    pub dry: bool,
    /// All it was sent is in the mix, the last of it this many frames into the go.
    pub ended: Option<usize>,
}

pub struct Play {
    pub spec: Spec,
    pub buffer: Buffer,
    pub held: bool,
    pub volume: Vec<u32>,
    pub muted: bool,
    /// The program waits to hear that all was played.
    pub ending: bool,
    /// Bytes ever written and read, as the protocol counts them.
    pub written: i64,
    pub read: i64,
    /// Frames of the output heard since it last began, and waited since it last stopped (in output frames).
    pub playing_for: u64,
    pub dry_for: u64,
    bytes: Vec<u8>,
    head: usize,
    /// Asked for and not come yet.
    asked: i64,
    /// Bytes that come next and lie before what was already taken.
    late: i64,
    /// The rest of this packet is left out.
    full: bool,
    running: bool,
    /// It was heard before: when it goes on, it may be in the middle of a wave.
    broken: bool,
    rate: Option<Resampler>,
    out_rate: u32,
    ended: bool,
    sides: Vec<[f32; 2]>,
    level: Ramp,
    ready: Vec<[f32; 2]>,
    taken: usize,
    scratch: Vec<[f32; 2]>,
    last: [f32; 2],
    fade: u32,
}

impl Play {
    pub fn new(spec: Spec, buffer: Buffer, held: bool, volume: Vec<u32>, muted: bool) -> Play {
        let mut p = Play {
            spec,
            buffer,
            held,
            volume: vec![],
            muted,
            ending: false,
            written: 0,
            read: 0,
            playing_for: 0,
            dry_for: 0,
            bytes: vec![],
            head: 0,
            asked: 0,
            late: 0,
            full: false,
            running: false,
            broken: false,
            rate: None,
            out_rate: 48_000,
            ended: false,
            sides: vec![],
            level: Ramp::at([1.0; 2]),
            ready: vec![],
            taken: 0,
            scratch: vec![],
            last: [0.0; 2],
            fade: 0,
        };
        p.set_volume(volume, muted);
        p.level = Ramp::at(p.level.to);
        p
    }

    /// One volume for each channel (a list of another length gives all its first).
    pub fn set_volume(&mut self, volume: Vec<u32>, muted: bool) {
        let n = self.spec.channels();
        let mut volume: Vec<u32> = if volume.len() == n { volume } else { vec![volume.first().copied().unwrap_or(NORM); n] };
        volume.iter_mut().for_each(|v| *v = (*v).min(LOUDEST));
        let f: Vec<f32> = volume.iter().map(|v| factor(*v)).collect();
        let most = f.iter().copied().fold(0.0, f32::max);
        // left and right alone, or all alike, are changed smoothly; many channels each their own way at the next block
        let to = if self.spec.map == [1, 2] { [f[0], f[1]] } else { [most; 2] };
        self.sides = self.spec.sides();
        if self.spec.map != [1, 2] && most > 0.0 {
            for (s, f) in self.sides.iter_mut().zip(&f) {
                *s = s.map(|v| v * f / most);
            }
        }
        (self.volume, self.muted) = (volume, muted);
        self.level.go(if muted { [0.0; 2] } else { to }, self.out_rate / 100);
    }

    /// Bytes waiting.
    pub fn holds(&self) -> usize {
        self.bytes.len() - self.head
    }
    /// Frames taken out of the buffer and not in the mix yet, at the program's rate.
    pub fn between(&self) -> usize {
        let ready = self.ready.len() - self.taken;
        match &self.rate {
            Some(r) => r.late() + (ready as u64 * r.rates().0 as u64 / r.rates().1 as u64) as usize,
            None => ready,
        }
    }
    pub fn running(&self) -> bool {
        self.running && !self.held
    }
    fn whole(&self) -> bool {
        self.holds() >= self.spec.frame()
    }
    /// Whether a go of the mixer has anything to do with it.
    pub fn active(&self) -> bool {
        self.fade > 0 || self.ending && !self.whole() || !self.held && (self.whole() && (self.running || self.enough()) || self.ready.len() > self.taken)
    }
    fn enough(&self) -> bool {
        self.whole() && (self.ending || self.holds() >= self.buffer.before as usize)
    }

    /// The place the next packet is written at. `false`: no such place.
    pub fn seek(&mut self, by: i64, mode: u32) -> bool {
        self.full = false;
        let frame = self.spec.frame() as i64;
        let to = match mode {
            0 | 3 => self.written.checked_add(by),
            1 => Some(by),
            2 => self.read.checked_add(by),
            _ => None,
        };
        let Some(to) = to.filter(|t| t.abs() < 1 << 60) else { return false };
        let d = to - self.written;
        if d == 0 {
            return true;
        }
        if d % frame != 0 {
            return false;
        }
        if d < 0 {
            // bytes that lie before what was taken are passed over as they come
            let cut = (-d).min(self.holds() as i64);
            self.bytes.truncate(self.bytes.len() - cut as usize);
            self.late = -d - cut;
            self.written = to;
        } else {
            let gap = d.min(self.buffer.most as i64 - self.holds() as i64).max(0);
            let quiet = match self.spec.format {
                Format::U8 => 0x80,
                Format::ALaw => 0xD5,
                Format::ULaw => 0xFF,
                _ => 0,
            };
            self.bytes.resize(self.bytes.len() + gap as usize, quiet);
            self.written = to;
            self.read = to - self.holds() as i64;
        }
        true
    }

    /// Bytes of a packet as they come (in any pieces). `false`, once a packet: it was too much, the rest is left out.
    pub fn give(&mut self, mut b: &[u8], room: usize) -> bool {
        self.asked = (self.asked - b.len() as i64).max(0);
        if self.full {
            return true;
        }
        self.ended = false;
        if self.late > 0 {
            let n = (self.late as usize).min(b.len());
            self.late -= n as i64;
            self.written += n as i64;
            b = &b[n..];
        }
        let n = b.len().min((self.buffer.most as usize).saturating_sub(self.holds())).min(room);
        // what is left out is whole frames: the next packet begins one
        self.bytes.extend_from_slice(&b[..n]);
        self.written += n as i64;
        if n < b.len() {
            let over = self.holds() % self.spec.frame();
            self.bytes.truncate(self.bytes.len() - over);
            self.written -= over as i64;
            self.full = true;
            return false;
        }
        true
    }

    /// The bytes to ask the program for now, if it is worth asking.
    pub fn ask(&mut self) -> Option<u32> {
        let miss = self.buffer.target as i64 - self.holds() as i64 - self.asked;
        let miss = miss / self.spec.frame() as i64 * self.spec.frame() as i64;
        if miss <= 0 || miss < self.buffer.least as i64 {
            return None;
        }
        self.asked += miss;
        Some(miss as u32)
    }

    pub fn hold(&mut self, held: bool) {
        if held && !self.held {
            self.stop();
        } else if !held && self.held && self.running {
            // it goes on in the middle of a wave
            self.level.rise(self.out_rate / 200);
        }
        self.held = held;
    }

    /// All that waits thrown away.
    pub fn flush(&mut self) {
        self.bytes.clear();
        self.head = 0;
        self.ready.clear();
        self.taken = 0;
        self.rate = None;
        (self.late, self.ended) = (0, false);
        self.written = self.read;
        self.stop();
        self.running = false;
    }

    /// Begun with whatever there is.
    pub fn begin(&mut self) {
        if self.whole() {
            self.running = true;
        }
    }

    /// Not begun before there is enough.
    pub fn wait_for_enough(&mut self) {
        self.stop();
        self.running = false;
    }

    /// What was heard last fades.
    fn stop(&mut self) {
        if self.last != [0.0; 2] && self.fade == 0 {
            self.fade = self.out_rate / 200;
        }
    }

    /// Its program is gone: what is left of it is the fade.
    pub fn leave(&mut self) {
        self.stop();
    }

    pub fn change_rate(&mut self, rate: u32) {
        self.spec.rate = rate;
    }

    /// Adds its next frames to `out`, whose rate is `rate`.
    pub fn mix(&mut self, out: &mut [[f32; 2]], rate: u32) -> Went {
        let mut went = Went::default();
        self.out_rate = rate;
        let same = self.spec.rate == rate;
        if same && self.rate.is_some() || !same && self.rate.as_ref().is_none_or(|r| r.rates() != (self.spec.rate, rate)) {
            self.rate = Resampler::new(self.spec.rate, rate);
            self.ready.clear();
            self.taken = 0;
        }
        if !self.held && !self.running && self.enough() {
            (self.running, went.started, self.playing_for) = (true, true, 0);
            if std::mem::replace(&mut self.broken, true) {
                self.level.rise(rate / 200);
            }
        }
        let mut got = 0;
        if self.running && !self.held {
            self.fill(out.len());
            got = out.len().min(self.ready.len() - self.taken);
            let from = &self.ready[self.taken..self.taken + got];
            if got > 0 {
                if self.level.still() {
                    let g = self.level.now;
                    for (o, x) in out.iter_mut().zip(from) {
                        self.last = [x[0] * g[0], x[1] * g[1]];
                        *o = [o[0] + self.last[0], o[1] + self.last[1]];
                    }
                } else {
                    for (o, x) in out.iter_mut().zip(from) {
                        let g = self.level.next();
                        self.last = [x[0] * g[0], x[1] * g[1]];
                        *o = [o[0] + self.last[0], o[1] + self.last[1]];
                    }
                }
                self.fade = 0;
            }
            self.taken += got;
            if self.taken == self.ready.len() {
                self.ready.clear();
                self.taken = 0;
            }
            self.playing_for += got as u64;
            if got < out.len() {
                self.stop();
                if !self.ending && !self.ended {
                    went.dry = true;
                    self.ended = true;
                    self.dry_for = 0;
                }
                self.running = self.buffer.before == 0 && !self.ending;
            }
        }
        if self.ending && !self.whole() && self.ready.is_empty() {
            self.ending = false;
            // nothing more is owed: running dry from here on is no surprise
            self.ended = true;
            self.broken = false;
            went.ended = Some(got);
        }
        if got < out.len() {
            self.dry_for += (out.len() - got) as u64;
            if self.fade > 0 {
                let long = (rate / 200).max(1);
                for o in out[got..].iter_mut().take(self.fade as usize) {
                    self.fade -= 1;
                    let g = self.fade as f32 / long as f32;
                    *o = [o[0] + self.last[0] * g, o[1] + self.last[1] * g];
                }
            }
            if self.fade == 0 {
                self.last = [0.0; 2];
            }
        }
        if !self.running() && self.level.left > 0 {
            // nobody hears it change
            self.level = Ramp::at(self.level.to);
        }
        went
    }

    /// Frames at `rate` it can give now, when more is still to come from its program; `None` when nothing is waited for: it is held,
    /// has not begun, ran dry, or is at its end.
    pub fn has(&self, rate: u32) -> Option<usize> {
        let begins = !self.running && !self.held && self.enough();
        if self.ending || !begins && (!self.running() || self.ended) {
            return None;
        }
        let waits = (self.holds() / self.spec.frame()) as u64;
        // what a change of rate keeps back for the next frames
        let kept = match &self.rate {
            Some(r) => r.needs(1),
            None if self.spec.rate != rate => Resampler::taps(self.spec.rate, rate),
            None => 0,
        } as u64;
        Some(self.ready.len() - self.taken + (waits.saturating_sub(kept) * rate as u64 / self.spec.rate as u64) as usize)
    }

    /// Frames made ready until there are `n`, as far as the bytes go.
    fn fill(&mut self, n: usize) {
        let frame = self.spec.frame();
        loop {
            let miss = n.saturating_sub(self.ready.len() - self.taken);
            if miss == 0 {
                return;
            }
            let want = self.rate.as_ref().map_or(miss, |r| r.needs(miss)).clamp(1, 1 << 16);
            let k = want.min(self.holds() / frame);
            if k == 0 {
                if self.ending && !self.ended {
                    self.ended = true;
                    if let Some(r) = &mut self.rate {
                        let quiet = vec![[0.0; 2]; r.tail()];
                        r.run(&quiet, &mut self.ready);
                        continue;
                    }
                }
                return;
            }
            let b = &self.bytes[self.head..self.head + k * frame];
            match &mut self.rate {
                Some(r) => {
                    self.scratch.clear();
                    self.spec.read(b, &self.sides, &mut self.scratch);
                    r.run(&self.scratch, &mut self.ready);
                }
                None => self.spec.read(b, &self.sides, &mut self.ready),
            }
            self.head += k * frame;
            self.read += (k * frame) as i64;
            if self.head == self.bytes.len() {
                self.bytes.clear();
                self.head = 0;
            } else if self.head > 1 << 16 && self.head > self.bytes.len() / 2 {
                self.bytes.drain(..self.head);
                self.head = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(rate: u32) -> Spec {
        Spec::new(3, 2, rate, &[1, 2]).unwrap()
    }
    fn buffer(before: u32) -> Buffer {
        Buffer { most: 1 << 20, target: 38_400, before, least: 3840 }
    }
    fn tone(from: usize, n: usize) -> Vec<u8> {
        (from..from + n).flat_map(|i| [(((i as f32) * 0.06).sin() * 16_000.0) as i16; 2]).flat_map(i16::to_le_bytes).collect()
    }
    fn go(p: &mut Play, n: usize) -> (Vec<[f32; 2]>, Went) {
        let mut out = vec![[0.0; 2]; n];
        let w = p.mix(&mut out, 48_000);
        (out, w)
    }
    fn steps(x: &[[f32; 2]]) -> f32 {
        x.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn sixteen_bits_come_out_as_they_came() {
        let mut p = Play::new(spec(48_000), buffer(0), false, vec![NORM; 2], false);
        let b = tone(0, 4800);
        // in pieces that cut samples in two
        for c in b.chunks(777) {
            assert!(p.give(c, usize::MAX));
        }
        let (x, w) = go(&mut p, 4800);
        assert!(w.started && !w.dry);
        let back: Vec<u8> = x.iter().flatten().flat_map(|v| crate::sample::s16(*v).to_le_bytes()).collect();
        assert_eq!(back, b);
        assert_eq!((p.written, p.read, p.holds()), (19_200, 19_200, 0));
    }

    /// What it can give is what it gives, at any rate; nothing is waited for once it is held, dry or at its end.
    #[test]
    fn what_it_has() {
        for rate in [48_000, 44_100, 8_000, 96_000] {
            let mut p = Play::new(spec(rate), buffer(4), false, vec![NORM; 2], false);
            assert_eq!(p.has(48_000), None, "not begun");
            p.give(&tone(0, 3000), usize::MAX);
            let n = p.has(48_000).unwrap();
            assert!(n > 1000 && !go(&mut p, n).1.dry, "about to begin");
            p.give(&tone(0, 3000), usize::MAX);
            loop {
                let n = p.has(48_000).unwrap();
                if n == 0 {
                    break;
                }
                assert!(!go(&mut p, n.min(500)).1.dry, "{rate} {n}");
            }
            assert!(p.holds() / 4 <= 100, "{rate}: {}", p.holds() / 4);
            p.hold(true);
            assert_eq!(p.has(48_000), None);
            p.hold(false);
            assert_eq!(p.has(48_000), Some(0));
            assert!(go(&mut p, 2000).1.dry);
            assert_eq!(p.has(48_000), None);
            p.give(&tone(0, 1000), usize::MAX);
            go(&mut p, 10);
            p.ending = true;
            assert_eq!(p.has(48_000), None);
        }
    }

    /// Late, held, thrown away, or its program gone: never a step in the wave; and nothing sent is lost by being late.
    #[test]
    fn no_clicks() {
        let near = 16_000.0 * 0.06 / 32768.0 * 1.5;
        let mut p = Play::new(spec(48_000), buffer(4000), false, vec![NORM; 2], false);
        p.give(&tone(0, 1000), usize::MAX);
        let (mut x, w) = go(&mut p, 1100);
        assert_eq!((w.started, w.dry), (true, true));
        let (y, w) = go(&mut p, 480);
        assert_eq!((w.started, w.dry), (false, false), "told once");
        x.extend(y);
        p.give(&tone(1000, 900), usize::MAX);
        assert!(!go(&mut p, 100).1.started, "not enough yet");
        p.give(&tone(1900, 1100), usize::MAX);
        let (y, w) = go(&mut p, 1500);
        assert!(w.started);
        x.extend(vec![[0.0; 2]; 100]);
        x.extend(y);
        p.hold(true);
        x.extend(go(&mut p, 480).0);
        assert_eq!(go(&mut p, 10).0, vec![[0.0; 2]; 10]);
        assert!(!p.active());
        p.hold(false);
        let (y, _) = go(&mut p, 300);
        x.extend(vec![[0.0; 2]; 10]);
        x.extend(y);
        assert_eq!(p.read / 4, 1800 + 1000, "a pause loses nothing");
        p.flush();
        x.extend(go(&mut p, 480).0);
        assert!(steps(&x) < near, "{} {near}", steps(&x));
        assert_eq!((p.written, p.read), (p.read, p.read));
    }

    #[test]
    fn the_volume_moves_smoothly() {
        let mut p = Play::new(spec(48_000), buffer(0), false, vec![NORM; 2], false);
        p.give(&(0..4800).flat_map(|_| [8000i16; 2]).flat_map(i16::to_le_bytes).collect::<Vec<_>>(), usize::MAX);
        let (mut x, _) = go(&mut p, 480);
        p.set_volume(vec![NORM / 2, NORM], false);
        x.extend(go(&mut p, 960).0);
        assert!((x[1400][0] / x[0][0] - 0.125).abs() < 1e-5 && x[1400][1] == x[0][1], "half the slider is an eighth");
        p.set_volume(vec![NORM; 2], true);
        x.extend(go(&mut p, 960).0);
        assert_eq!(x.last(), Some(&[0.0; 2]));
        assert!(steps(&x) < 0.002, "{}", steps(&x));
        assert_eq!((volume_of(factor(40_000)), volume_of(0.0), factor(u32::MAX)), (40_000, 0, 8.0));
        // many channels, each its own
        let mut q = Play::new(Spec::new(3, 6, 48_000, &crate::sample::usual(6)).unwrap(), buffer(0), false, vec![0, 0, NORM, 0, 0, 0], false);
        q.give(&(0..960).flat_map(|_| [30_000i16, 30_000, 8000, 30_000, 30_000, 30_000]).flat_map(i16::to_le_bytes).collect::<Vec<_>>(), usize::MAX);
        let y = go(&mut q, 100).0;
        assert!((y[99][0] - 8000.0 / 32768.0 * std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-4, "{:?}", y[99]);
    }

    #[test]
    fn another_rate_to_its_very_end() {
        let mut p = Play::new(spec(44_100), buffer(0), false, vec![NORM; 2], false);
        p.give(&tone(0, 44_100), usize::MAX);
        p.ending = true;
        let (mut heard, mut end) = (0, None);
        for k in 0..200 {
            let (_, w) = go(&mut p, 480);
            heard += 480;
            assert!(!w.dry);
            if let Some(e) = w.ended {
                end = Some(k * 480 + e);
                break;
            }
        }
        assert!((end.unwrap() as i64 - 48_000).abs() <= 2, "{end:?} {heard}");
        assert!(!p.ending && (go(&mut p, 480), p.active()).1 == false);
    }

    #[test]
    fn asked_for_as_it_is_taken() {
        let mut p = Play::new(spec(48_000), buffer(0), false, vec![NORM; 2], false);
        assert_eq!((p.ask(), p.ask()), (Some(38_400), None));
        p.give(&vec![0; 38_400], usize::MAX);
        assert_eq!(p.ask(), None);
        go(&mut p, 480);
        assert_eq!(p.ask(), None, "less than its least");
        go(&mut p, 480);
        assert_eq!(p.ask(), Some(3840));
        // sent without being asked: not asked again for it
        p.give(&vec![0; 7680], usize::MAX);
        assert_eq!(p.ask(), None);
    }

    #[test]
    fn too_much_and_other_places() {
        let mut p = Play::new(spec(48_000), Buffer { most: 4000, ..buffer(0) }, false, vec![NORM; 2], false);
        assert!(p.give(&[1; 3999], usize::MAX) && !p.give(&[1; 100], usize::MAX) && p.give(&[1; 100], usize::MAX), "said once a packet");
        assert_eq!((p.holds(), p.written), (4000, 4000));
        go(&mut p, 500);
        assert!(p.seek(0, 0) && p.give(&[2; 400], usize::MAX));
        // written over from the read place
        assert!(p.seek(200, 2));
        assert_eq!((p.holds(), p.written - p.read), (200, 200));
        // before the read place: passed over as it comes
        assert!(p.seek(-400, 2) && p.give(&[3; 300], usize::MAX) && p.give(&[3; 200], usize::MAX));
        assert_eq!((p.holds(), p.written - p.read), (100, 100));
        // far ahead: silence, no more than it holds
        assert!(p.seek(1 << 40, 0));
        assert_eq!((p.holds(), p.written - p.read), (4000, 4000));
        for (by, mode) in [(i64::MAX, 0), (i64::MIN, 0), (i64::MAX, 1), (3, 0), (0, 9)] {
            assert!(!p.seek(by, mode), "{by} {mode}");
        }
        assert!(!p.give(&[0; 100], 10), "the server's own room");
    }

    /// Whatever sizes are asked for, the buffer can work.
    #[test]
    fn any_buffer_asked_for() {
        let mut x = 7u64;
        let mut r = |n: u64| {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (x >> 33) % n
        };
        for _ in 0..20_000 {
            let ch = 1 + r(32) as u8;
            let s = Spec::new(r(13) as u8, ch, 1 + r(384_000) as u32, &crate::sample::usual(ch)).unwrap();
            let mut pick = || match r(4) {
                0 => DEFAULT,
                1 => r(200) as u32,
                2 => r(1 << 32) as u32,
                _ => r(1 << 18) as u32,
            };
            let asked = Buffer { most: pick(), target: pick(), before: pick(), least: pick() };
            let b = Buffer::settle(&s, asked, r(2) == 0, 45);
            let f = s.frame() as u32;
            assert!(b.most <= MOST && b.target <= b.most && b.least >= f && b.least <= b.target && b.before <= b.target && [b.most, b.target, b.before, b.least].iter().all(|v| v % f == 0), "{asked:?} {b:?} {s:?}");
            assert!(b.before + b.least <= b.target + f, "it can fill as far as it must to begin: {b:?}");
        }
        // เพลงไผ่ asks for a quarter of a second in all: 45 ms of it are ours
        let s = Spec::new(5, 2, 48_000, &[1, 2]).unwrap();
        let b = Buffer::settle(&s, Buffer { most: DEFAULT, target: 96_000, before: DEFAULT, least: DEFAULT }, true, 45);
        assert_eq!((b.target, b.least), (96_000 - 45 * 48 * 8, 20 * 48 * 8));
    }
}
