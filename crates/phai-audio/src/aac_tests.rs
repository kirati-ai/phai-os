//! AAC checked against what it should be, with nothing from outside (see the module's end for the
//! one test that reads files named by the environment).

use crate::adts;

/// A WAV file's samples as floats (16-bit PCM).
fn wav_floats(b: &[u8]) -> (u32, u32, Vec<f32>) {
    let i = crate::wav::info(b).expect("a WAV");
    let s = (0..((i.data.1 - i.data.0) / 2)).map(|k| crate::wav::sample(b, &i, k)).collect();
    (i.rate, i.channels, s)
}

/// A file decoded whole: an ADTS stream, or (for the test's own use) "AACR", an
/// AudioSpecificConfig's length (a byte) and bytes, then access units each after its length (4
/// bytes, big-endian), as an MP4 holds them. Rate, channels, samples, which 1024-sample blocks had
/// noise bands, frames damaged.
fn decode_any(b: &[u8]) -> (u32, usize, Vec<f32>, Vec<bool>, u64) {
    let mut got = Vec::new();
    let mut noisy = Vec::new();
    let mut seen = 0;
    if let Some(rest) = b.strip_prefix(b"AACR") {
        let n = rest[0] as usize;
        let mut d = crate::aac::Decoder::from_config(&rest[1..1 + n]).unwrap();
        let mut at = 1 + n;
        let mut damaged = 0;
        while at + 4 <= rest.len() {
            let len = u32::from_be_bytes([rest[at], rest[at + 1], rest[at + 2], rest[at + 3]]) as usize;
            let au = &rest[at + 4..at + 4 + len];
            at += 4 + len;
            match d.decode(au) {
                Ok(v) => got.extend(v),
                Err(e) => {
                    eprintln!("damaged: {e}");
                    damaged += 1;
                    got.extend(std::iter::repeat_n(0.0, 1024 * d.channels() as usize));
                }
            }
            noisy.push(d.census.books[13] > seen);
            seen = d.census.books[13];
        }
        eprintln!("{:?}", d.census);
        return (d.rate, d.channels() as usize, got, noisy, damaged);
    }
    let mut r = adts::Reader::open(b).unwrap();
    let ch = r.channels as usize;
    while let Some(block) = r.next(b) {
        let block = block.unwrap();
        let now = r.census().books[13];
        noisy.extend(std::iter::repeat_n(now > seen, (block.len() / ch / 1024).max(1)));
        seen = now;
        got.extend(block);
    }
    eprintln!("{:?}; {} frames said, HE-AAC {}", r.census(), r.total, r.he_aac);
    (r.rate, ch, got, noisy, r.damaged)
}

/// An `.aac` decoded here against the same decoded by another decoder (PHAI_AAC, and PHAI_AAC_REF
/// a 16-bit WAV of it); skipped when they are not given. The best alignment within four frames is
/// found first. Frames with noise substitution (PNS) in them or in the frame before are left out
/// of the sample-for-sample part (each decoder makes its own noise) and only counted; the rest
/// must be within PHAI_AAC_LSB (default 2) of 16 bits.
#[test]
fn against_a_reference_when_given() {
    let (Ok(aac), Ok(reference)) = (std::env::var("PHAI_AAC"), std::env::var("PHAI_AAC_REF")) else {
        eprintln!("PHAI_AAC and PHAI_AAC_REF not set: skipped");
        return;
    };
    let lsb: f32 = std::env::var("PHAI_AAC_LSB").ok().and_then(|s| s.parse().ok()).unwrap_or(2.0);
    let b = std::fs::read(&aac).unwrap();
    let clock = std::time::Instant::now();
    let (rate, ch, got, noisy, damaged) = decode_any(&b);
    let took = clock.elapsed().as_secs_f64();
    eprintln!("decoded in {took:.3} s: {:.0} times real time", got.len() as f64 / ch as f64 / rate as f64 / took);
    if let Ok(dump) = std::env::var("PHAI_AAC_DUMP") {
        std::fs::write(dump, got.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
    }
    let (rr, rc, mut want) = wav_floats(&std::fs::read(&reference).unwrap());
    // the reference's channels for each of ours (PHAI_AAC_ORDER, e.g. "0,1,4,5,2,3" for VLC's
    // 5.1; "3*0.7071" a channel at a gain, "-" none)
    let mut rc = rc;
    if let Some(order) = std::env::var("PHAI_AAC_ORDER").ok().filter(|o| !o.is_empty()) {
        let order: Vec<Option<(usize, f32)>> = order
            .split(',')
            .map(|x| {
                let x = x.trim();
                (x != "-").then(|| match x.split_once('*') {
                    Some((i, g)) => (i.parse().unwrap(), g.parse().unwrap()),
                    None => (x.parse().unwrap(), 1.0),
                })
            })
            .collect();
        let n = rc as usize;
        want = want.chunks_exact(n).flat_map(|f| order.iter().map(|o| o.map_or(0.0, |(i, g)| f[i] * g)).collect::<Vec<f32>>()).collect();
        rc = order.len() as u32;
    }
    eprintln!("{aac}: {rate} Hz, {ch} channels, {} frames of ours, {} of the reference ({rr} Hz, {rc} channels); damaged {damaged}", got.len() / ch, want.len() / rc as usize);
    assert_eq!((rate, ch as u32), (rr, rc));
    let mut best = (f64::MAX, 0i64);
    for shift in -4096i64..=4096 {
        let mut err = 0f64;
        let mut n = 0;
        for k in (0..want.len() / ch).step_by(7) {
            let j = k as i64 + shift;
            if j < 0 || j as usize >= got.len() / ch {
                continue;
            }
            err += (got[j as usize * ch] - want[k * ch]).abs() as f64;
            n += 1;
        }
        if n > 1000 && err / (n as f64) < best.0 {
            best = (err / n as f64, shift);
        }
    }
    let shift = best.1;
    let (mut worst, mut sq, mut sig, mut n, mut left_out) = (0f32, 0f64, 0f64, 0, 0);
    let mut worst_ch = vec![0f32; ch];
    let (mut all_sq, mut all_sig) = (0f64, 0f64);
    for k in 0..want.len() / ch {
        let j = k as i64 + shift;
        if j < 0 || j as usize >= got.len() / ch {
            continue;
        }
        let blk = j as usize / 1024;
        let clean = !noisy.get(blk).copied().unwrap_or(false) && !(blk > 0 && noisy.get(blk - 1).copied().unwrap_or(false));
        for c in 0..ch {
            let d = got[j as usize * ch + c].clamp(-1.0, 32767.0 / 32768.0) - want[k * ch + c];
            let w2 = (want[k * ch + c] * want[k * ch + c]) as f64;
            all_sq += (d * d) as f64;
            all_sig += w2;
            if clean {
                worst = worst.max(d.abs());
                worst_ch[c] = worst_ch[c].max(d.abs() * 32768.0);
                sq += (d * d) as f64;
                sig += w2;
                n += 1;
            } else {
                left_out += 1;
            }
        }
    }
    let snr = 10.0 * (sig / sq.max(1e-30)).log10();
    let all = 10.0 * (all_sig / all_sq.max(1e-30)).log10();
    eprintln!("aligned at {shift}: {n} samples compared, largest difference {:.2} of 16 bits, signal to difference {snr:.1} dB; {left_out} samples by noise left out (with them {all:.1} dB)", worst * 32768.0);
    eprintln!("largest difference by channel: {worst_ch:.2?}");
    assert_eq!(damaged, 0);
    assert!(worst * 32768.0 <= lsb, "{}", worst * 32768.0);
}


// ================================================================ streams made here, bit by bit

use std::collections::HashMap;
use std::f64::consts::PI;

use crate::aac;
use crate::aac_tables as tab;

#[derive(Default, Clone, Debug)]
struct W {
    b: Vec<u8>,
    n: usize,
}

impl W {
    fn put(&mut self, v: u32, bits: u32) {
        for i in (0..bits).rev() {
            if self.n.is_multiple_of(8) {
                self.b.push(0);
            }
            if (v >> i) & 1 == 1 {
                let k = self.n / 8;
                self.b[k] |= 0x80 >> (self.n % 8);
            }
            self.n += 1;
        }
    }
    fn align(&mut self) {
        while !self.n.is_multiple_of(8) {
            self.put(0, 1);
        }
    }
}

/// Numbers that are the same every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn below(&mut self, n: u32) -> u32 {
        if n == 0 {
            0
        } else {
            self.next() % n
        }
    }
    /// lo..=hi
    fn range(&mut self, lo: i32, hi: i32) -> i32 {
        lo + self.below((hi - lo + 1) as u32) as i32
    }
    fn coin(&mut self) -> bool {
        self.below(2) == 1
    }
}

/// A code of book `book` (0: the scale factors').
fn put_sym(w: &mut W, book: usize, sym: usize) {
    if book == 0 {
        w.put(tab::SF_CODES[sym], tab::SF_LENS[sym] as u32);
    } else {
        let b = &tab::BOOKS[book - 1];
        w.put(b.codes[sym], b.lens[sym] as u32);
    }
}

/// A TNS filter as written: bands, direction, compressed or not, its coefficients.
#[derive(Clone, Debug)]
struct Filter {
    length: usize,
    down: bool,
    compress: u32,
    coef: Vec<i32>,
}

/// One individual channel stream as it is to be written.
#[derive(Clone, Debug)]
struct T {
    seq: u8,
    shape: u8,
    max_sfb: usize,
    grouping: u32,
    gain: i32,
    cb: [[u8; 64]; 8],
    sf: [[i32; 64]; 8],
    /// Quantized values in window order (eight windows of 128, or one of 1024).
    q: Vec<i32>,
    pulse: Option<(usize, Vec<(usize, i32)>)>,
    /// Per window: the resolution bit and the filters.
    tns: Option<Vec<(u32, Vec<Filter>)>>,
    /// Sections no longer than this many bands.
    split: usize,
}

impl T {
    fn new(seq: u8, shape: u8) -> T {
        T { seq, shape, max_sfb: 0, grouping: 0, gain: 120, cb: [[0; 64]; 8], sf: [[0; 64]; 8], q: vec![0; 1024], pulse: None, tns: None, split: 64 }
    }
    fn short(&self) -> bool {
        self.seq == 2
    }
    fn glen(&self) -> Vec<usize> {
        if !self.short() {
            return vec![1];
        }
        let mut g = vec![1];
        for k in (0..7).rev() {
            if self.grouping >> k & 1 == 1 {
                *g.last_mut().unwrap() += 1;
            } else {
                g.push(1);
            }
        }
        g
    }
    fn swb(&self, ri: usize) -> &'static [u16] {
        if self.short() {
            tab::SWB_SHORT[ri]
        } else {
            tab::SWB_LONG[ri]
        }
    }
    /// (group, band, window, first line, end line) of every band.
    fn bands(&self, ri: usize) -> Vec<(usize, usize, usize, usize, usize)> {
        let swb = self.swb(ri);
        let mut v = Vec::new();
        let mut win0 = 0;
        for (g, gl) in self.glen().into_iter().enumerate() {
            for sfb in 0..self.max_sfb {
                for w in win0..win0 + gl {
                    v.push((g, sfb, w, w * 128 + swb[sfb] as usize, w * 128 + swb[sfb + 1] as usize));
                }
            }
            win0 += gl;
        }
        v
    }
}

fn write_info(w: &mut W, t: &T) {
    w.put(0, 1);
    w.put(t.seq as u32, 2);
    w.put(t.shape as u32, 1);
    if t.short() {
        w.put(t.max_sfb as u32, 4);
        w.put(t.grouping, 7);
    } else {
        w.put(t.max_sfb as u32, 6);
        w.put(0, 1);
    }
}

fn write_escape(w: &mut W, v: u32) {
    let n = 31 - v.leading_zeros() - 4;
    for _ in 0..n {
        w.put(1, 1);
    }
    w.put(0, 1);
    w.put(v - (1 << (n + 4)), n + 4);
}

fn write_tuple(w: &mut W, c: usize, v: &[i32]) {
    let b = &tab::BOOKS[c - 1];
    if !b.unsigned {
        let sym = if b.dim == 4 { (v[0] + 1) * 27 + (v[1] + 1) * 9 + (v[2] + 1) * 3 + (v[3] + 1) } else { (v[0] + 4) * 9 + (v[1] + 4) };
        put_sym(w, c, sym as usize);
        return;
    }
    let a: Vec<i32> = v.iter().map(|x| x.abs().min(16)).collect();
    let sym = if b.dim == 4 { a[0] * 27 + a[1] * 9 + a[2] * 3 + a[3] } else { a[0] * (b.lav + 1) + a[1] };
    put_sym(w, c, sym as usize);
    for x in v {
        if *x != 0 {
            w.put((*x < 0) as u32, 1);
        }
    }
    if c == 11 {
        for x in v {
            if x.abs() >= 16 {
                write_escape(w, x.unsigned_abs());
            }
        }
    }
}

fn write_ics(w: &mut W, t: &T, common: bool, ri: usize) {
    w.put(t.gain as u32, 8);
    if !common {
        write_info(w, t);
    }
    let glen = t.glen();
    let (sbits, esc) = if t.short() { (3, 7) } else { (5, 31) };
    for g in 0..glen.len() {
        let mut k = 0;
        while k < t.max_sfb {
            let c = t.cb[g][k];
            let mut e = k;
            while e < t.max_sfb && t.cb[g][e] == c && e - k < t.split {
                e += 1;
            }
            w.put(c as u32, 4);
            let mut len = e - k;
            while len >= esc {
                w.put(esc as u32, sbits);
                len -= esc;
            }
            w.put(len as u32, sbits);
            k = e;
        }
    }
    let (mut sf, mut is, mut noise, mut first) = (t.gain, 0, t.gain - 90, true);
    for g in 0..glen.len() {
        for sfb in 0..t.max_sfb {
            let v = t.sf[g][sfb];
            match t.cb[g][sfb] {
                0 => {}
                14 | 15 => {
                    put_sym(w, 0, (v - is + 60) as usize);
                    is = v;
                }
                13 => {
                    if first {
                        w.put((v - noise + 256) as u32, 9);
                        first = false;
                    } else {
                        put_sym(w, 0, (v - noise + 60) as usize);
                    }
                    noise = v;
                }
                _ => {
                    put_sym(w, 0, (v - sf + 60) as usize);
                    sf = v;
                }
            }
        }
    }
    match &t.pulse {
        Some((start, p)) => {
            w.put(1, 1);
            w.put(p.len() as u32 - 1, 2);
            w.put(*start as u32, 6);
            for &(off, amp) in p {
                w.put(off as u32, 5);
                w.put(amp as u32, 4);
            }
        }
        None => w.put(0, 1),
    }
    match &t.tns {
        Some(windows) => {
            w.put(1, 1);
            let (nb, lb, ob) = if t.short() { (1, 4, 3) } else { (2, 6, 5) };
            for (res, filters) in windows {
                w.put(filters.len() as u32, nb);
                if filters.is_empty() {
                    continue;
                }
                w.put(*res, 1);
                for f in filters {
                    w.put(f.length as u32, lb);
                    w.put(f.coef.len() as u32, ob);
                    if !f.coef.is_empty() {
                        w.put(f.down as u32, 1);
                        w.put(f.compress, 1);
                        let bits = res + 3 - f.compress;
                        for &c in &f.coef {
                            w.put(c as u32 & ((1 << bits) - 1), bits);
                        }
                    }
                }
            }
        }
        None => w.put(0, 1),
    }
    w.put(0, 1); // gain control
    let swb = t.swb(ri);
    let mut win0 = 0;
    for (g, gl) in glen.into_iter().enumerate() {
        for sfb in 0..t.max_sfb {
            let c = t.cb[g][sfb] as usize;
            if c == 0 || c >= 13 {
                continue;
            }
            let dim = tab::BOOKS[c - 1].dim;
            for win in win0..win0 + gl {
                let base = win * 128;
                for k in (swb[sfb] as usize..swb[sfb + 1] as usize).step_by(dim) {
                    write_tuple(w, c, &t.q[base + k..base + k + dim]);
                }
            }
        }
        win0 += gl;
    }
}

/// A program config element as written.
#[derive(Clone, Debug, Default)]
struct TPce {
    front: Vec<(bool, u8)>,
    side: Vec<(bool, u8)>,
    back: Vec<(bool, u8)>,
    lfe: Vec<u8>,
    comment: Vec<u8>,
}

fn write_pce(w: &mut W, p: &TPce, ri: usize) {
    w.put(0, 4);
    w.put(1, 2);
    w.put(ri as u32, 4);
    w.put(p.front.len() as u32, 4);
    w.put(p.side.len() as u32, 4);
    w.put(p.back.len() as u32, 4);
    w.put(p.lfe.len() as u32, 2);
    w.put(0, 3);
    w.put(0, 4);
    w.put(0, 3); // no mixdowns
    for list in [&p.front, &p.side, &p.back] {
        for &(cpe, tag) in list {
            w.put(cpe as u32, 1);
            w.put(tag as u32, 4);
        }
    }
    for &tag in &p.lfe {
        w.put(tag as u32, 4);
    }
    w.align();
    w.put(p.comment.len() as u32, 8);
    for &c in &p.comment {
        w.put(c as u32, 8);
    }
}

/// An element of a raw data block.
#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
enum E {
    Sce(u8, T),
    Lfe(u8, T),
    /// tag, common window, M/S mask (0, 1, 2), M/S per band (all on for 2), left, right
    Cpe(u8, bool, u32, Box<[[bool; 64]; 8]>, T, T),
    /// a coupling channel: separate gains, its targets (a pair, both sides), its stream
    Cce(bool, Vec<(bool, u8)>, T),
    /// a fill element's payload (its first nibble the extension type)
    Fil(Vec<u8>),
    Dse(Vec<u8>, bool),
    Pce(TPce),
}

/// Writes a raw data block; the bit ranges its CRC covers (counted from the block's start,
/// `offset` added).
fn write_block(w: &mut W, els: &[E], ri: usize, offset: usize) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    for e in els {
        let id = match e {
            E::Sce(..) => 0,
            E::Cpe(..) => 1,
            E::Cce(..) => 2,
            E::Lfe(..) => 3,
            E::Dse(..) => 4,
            E::Pce(..) => 5,
            E::Fil(..) => 6,
        };
        w.put(id, 3);
        let start = w.n;
        match e {
            E::Sce(tag, t) | E::Lfe(tag, t) => {
                w.put(*tag as u32, 4);
                write_ics(w, t, false, ri);
                ranges.push((offset + start, (w.n - start).min(192)));
            }
            E::Cpe(tag, common, mask, ms, l, r) => {
                w.put(*tag as u32, 4);
                w.put(*common as u32, 1);
                if *common {
                    write_info(w, l);
                    w.put(*mask, 2);
                    if *mask == 1 {
                        for row in ms.iter().take(l.glen().len()) {
                            for m in row.iter().take(l.max_sfb) {
                                w.put(*m as u32, 1);
                            }
                        }
                    }
                }
                write_ics(w, l, *common, ri);
                let second = w.n;
                write_ics(w, r, *common, ri);
                ranges.push((offset + start, (second - start).min(192)));
                ranges.push((offset + second, (w.n - second).min(128)));
            }
            E::Cce(ind_sw, targets, t) => {
                w.put(0, 4);
                w.put(*ind_sw as u32, 1);
                w.put(targets.len() as u32 - 1, 3);
                let mut lists = 0;
                for &(cpe, tag) in targets {
                    lists += 1;
                    w.put(cpe as u32, 1);
                    w.put(tag as u32, 4);
                    if cpe {
                        w.put(1, 1);
                        w.put(1, 1);
                        lists += 1;
                    }
                }
                w.put(0, 1); // domain
                w.put(0, 1); // sign
                w.put(1, 2); // scale
                write_ics(w, t, false, ri);
                for _ in 1..lists {
                    if !*ind_sw {
                        w.put(1, 1); // one common gain
                    }
                    put_sym(w, 0, 61);
                }
                ranges.push((offset + start, (w.n - start).min(192)));
            }
            E::Fil(p) => {
                let n = p.len();
                if n >= 15 {
                    w.put(15, 4);
                    w.put((n - 14) as u32, 8);
                } else {
                    w.put(n as u32, 4);
                }
                for &c in p {
                    w.put(c as u32, 8);
                }
                ranges.push((offset + start, w.n - start));
            }
            E::Dse(p, align) => {
                w.put(0, 4);
                w.put(*align as u32, 1);
                let n = p.len();
                if n >= 255 {
                    w.put(255, 8);
                    w.put((n - 255) as u32, 8);
                } else {
                    w.put(n as u32, 8);
                }
                if *align {
                    w.align();
                }
                for &c in p {
                    w.put(c as u32, 8);
                }
                ranges.push((offset + start, w.n - start));
            }
            E::Pce(p) => {
                write_pce(w, p, ri);
                ranges.push((offset + start, w.n - start));
            }
        }
    }
    w.put(7, 3);
    w.align();
    ranges
}

/// A raw data block alone (an access unit, as MP4 holds them).
fn au(els: &[E], ri: usize) -> Vec<u8> {
    let mut w = W::default();
    write_block(&mut w, els, ri, 0);
    w.b
}

/// An ADTS frame around raw data blocks (with CRCs when `crc`).
fn adts_frame(ri: usize, chc: u8, blocks: &[Vec<E>], crc: bool) -> Vec<u8> {
    let n = blocks.len();
    let head = 7 + if crc { 2 * n } else { 0 };
    let mut body = Vec::new();
    let mut places = Vec::new();
    for els in blocks {
        let mut w = W::default();
        let at = head + body.len();
        let ranges = write_block(&mut w, els, ri, at * 8);
        body.extend(&w.b);
        if crc && n > 1 {
            body.extend([0, 0]); // the block's CRC, filled below
        }
        places.push((at, ranges));
    }
    let len = head + body.len();
    let mut f = vec![0xFF, if crc { 0xF0 } else { 0xF1 }, (1 << 6) | (ri as u8) << 2 | chc >> 2, (chc & 3) << 6 | (len >> 11) as u8, (len >> 3) as u8, ((len & 7) as u8) << 5 | 0x1F, 0xFC | (n as u8 - 1)];
    if crc {
        f.extend(std::iter::repeat_n(0u8, 2 * n));
    }
    f.extend(body);
    if crc {
        if n == 1 {
            let mut r = vec![(0usize, 56usize)];
            r.extend(&places[0].1);
            let c = aac::crc_over(&f, &r);
            f[7..9].copy_from_slice(&c.to_be_bytes());
        } else {
            for (k, (at, _)) in places.iter().enumerate().skip(1) {
                f[7 + 2 * (k - 1)..9 + 2 * (k - 1)].copy_from_slice(&(*at as u16).to_be_bytes());
            }
            let c = aac::crc_over(&f, &[(0, 56 + 16 * (n - 1))]);
            f[7 + 2 * (n - 1)..9 + 2 * (n - 1)].copy_from_slice(&c.to_be_bytes());
            for (k, (_, ranges)) in places.iter().enumerate() {
                let end = places.get(k + 1).map_or(f.len(), |x| x.0) - 2;
                let c = aac::crc_over(&f, ranges);
                f[end..end + 2].copy_from_slice(&c.to_be_bytes());
            }
        }
    }
    f
}

/// A stream of one-block frames.
fn stream(ri: usize, chc: u8, frames: &[Vec<E>]) -> Vec<u8> {
    frames.iter().flat_map(|els| adts_frame(ri, chc, std::slice::from_ref(els), false)).collect()
}

/// An AudioSpecificConfig: AAC-LC (or HE-AAC's signalling around it with `sbr`), the rate's
/// index or (None) the rate written out, channels, a PCE when the configuration is 0.
fn asc(ri: Option<usize>, rate: u32, chc: u8, sbr: Option<usize>, pce: Option<&TPce>) -> Vec<u8> {
    let mut w = W::default();
    w.put(if sbr.is_some() { 5 } else { 2 }, 5);
    match ri {
        Some(i) => w.put(i as u32, 4),
        None => {
            w.put(15, 4);
            w.put(rate, 24);
        }
    }
    w.put(chc as u32, 4);
    if let Some(s) = sbr {
        w.put(s as u32, 4);
        w.put(2, 5);
    }
    w.put(0, 3); // 1024 samples, no core coder, no extension
    if let Some(p) = pce {
        write_pce(&mut w, p, ri.unwrap_or(3));
    }
    w.align();
    w.b
}

// ---------------------------------------------------------------- the slow decoder

/// I0 by its series, written again.
fn i0(x: f64) -> f64 {
    let mut s = 0.0;
    let mut term = 1.0;
    for k in 0..100 {
        if k > 0 {
            term *= (x / 2.0) / k as f64;
        }
        s += term * term;
    }
    s
}

/// The window of `n` samples from its definition (4.6.11.3.2).
fn ref_window(n: usize, kbd: bool) -> Vec<f64> {
    if !kbd {
        return (0..n).map(|i| (PI / n as f64 * (i as f64 + 0.5)).sin()).collect();
    }
    let alpha = if n == 2048 { 4.0 } else { 6.0 };
    let q = n as f64 / 4.0;
    let w1: Vec<f64> = (0..=n / 2).map(|j| i0(PI * alpha * (1.0 - ((j as f64 - q) / q).powi(2)).sqrt()) / i0(PI * alpha)).collect();
    let total: f64 = w1.iter().sum();
    let mut run = 0.0;
    let mut half: Vec<f64> = Vec::with_capacity(n / 2);
    for v in &w1[..n / 2] {
        run += v;
        half.push((run / total).sqrt());
    }
    (0..n).map(|i| if i < n / 2 { half[i] } else { half[n - 1 - i] }).collect()
}

/// The IMDCT summed as written: x[i] = 2/N sum X[k] cos(2 pi / N (i + n0)(k + 1/2)).
fn ref_imdct(x: &[f64]) -> Vec<f64> {
    let n = 2 * x.len();
    // the angle is 2 pi (4i + N + 2)(2k + 1) / 8N
    let table: Vec<f64> = (0..8 * n).map(|m| (2.0 * PI * m as f64 / (8 * n) as f64).cos()).collect();
    (0..n).map(|i| x.iter().enumerate().map(|(k, v)| v * table[((4 * i + n + 2) * (2 * k + 1)) % (8 * n)]).sum::<f64>() * 2.0 / n as f64).collect()
}

/// Dequantized spectrum of `t` (pulses added; noise and intensity bands left empty).
fn ref_spectrum(t: &T, ri: usize) -> Vec<f64> {
    let mut q = t.q.clone();
    if let Some((start, pulses)) = &t.pulse {
        let mut k = t.swb(ri)[*start] as usize;
        for &(off, amp) in pulses {
            k += off;
            q[k] = if q[k] > 0 { q[k] + amp } else { q[k] - amp };
        }
    }
    let mut x = vec![0.0; 1024];
    for (g, sfb, _w, lo, hi) in t.bands(ri) {
        let c = t.cb[g][sfb];
        if c == 0 || c >= 13 {
            continue;
        }
        for k in lo..hi {
            x[k] = (q[k].signum() as f64) * (q[k].abs() as f64).powf(4.0 / 3.0) * 2f64.powf(0.25 * (t.sf[g][sfb] - 100) as f64);
        }
    }
    x
}

/// Noise in the band, scaled to energy 2^(nrg / 2).
fn ref_noise(seed: u32, ch: u32, w: usize, sfb: usize, n: usize, nrg: i32) -> Vec<f64> {
    let mut v = vec![0f32; n];
    aac::noise_values(seed, ch, w, sfb, &mut v);
    let e: f64 = v.iter().map(|x| (*x as f64).powi(2)).sum();
    v.iter().map(|x| *x as f64 * 2f64.powf(0.25 * nrg as f64) / e.sqrt()).collect()
}

/// TNS by the standard's steps: the coefficients, the step-up to LPC, the all-pole filter.
fn ref_tns(x: &mut [f64], t: &T, ri: usize) {
    let Some(windows) = &t.tns else { return };
    let swb = t.swb(ri);
    let num = swb.len() - 1;
    let (max_bands, max_order) = if t.short() { (tab::TNS_MAX_BANDS_SHORT[ri], 7) } else { (tab::TNS_MAX_BANDS_LONG[ri], 12) };
    for (w, (res, filters)) in windows.iter().enumerate() {
        let bits = res + 3;
        let mut bottom = num;
        for f in filters {
            let top = bottom;
            bottom = top.saturating_sub(f.length);
            let order = f.coef.len().min(max_order);
            if order == 0 {
                continue;
            }
            let iq = ((1 << (bits - 1)) as f64 - 0.5) / (PI / 2.0);
            let iqm = ((1 << (bits - 1)) as f64 + 0.5) / (PI / 2.0);
            let k: Vec<f64> = f.coef[..order].iter().map(|&c| (c as f64 / if c >= 0 { iq } else { iqm }).sin()).collect();
            // the step-up: a_m(i) = a_(m-1)(i) + k_m a_(m-1)(m-i), a_m(m) = k_m
            let mut a = vec![1.0];
            for m in 1..=order {
                let mut next = vec![0.0; m + 1];
                next[0] = 1.0;
                for i in 1..m {
                    next[i] = a[i] + k[m - 1] * a[m - i];
                }
                next[m] = k[m - 1];
                a = next;
            }
            let lim = |b: usize| b.min(max_bands).min(t.max_sfb);
            let (start, end) = (swb[lim(bottom)] as usize, swb[lim(top)] as usize);
            if end <= start {
                continue;
            }
            let lines: Vec<usize> = if f.down { (start..end).rev().collect() } else { (start..end).collect() };
            // y[n] = x[n] - sum a(i) y[n - i]
            let mut ys: Vec<f64> = Vec::new();
            for i in lines {
                let mut y = x[w * 128 + i];
                for j in 1..=order {
                    if ys.len() >= j {
                        y -= a[j] * ys[ys.len() - j];
                    }
                }
                ys.push(y);
                x[w * 128 + i] = y;
            }
        }
    }
}

/// A channel's overlap and last window shape, for the slow decoder.
#[derive(Clone, Default)]
struct RefCh {
    overlap: Vec<f64>,
    prev: Option<u8>,
}

/// The filterbank from 4.6.11's equations: windowed IMDCTs placed in a 2048-sample frame, overlap
/// added. Out: 1024 samples (divided by 32768).
fn ref_filterbank(t: &T, x: &[f64], st: &mut RefCh) -> Vec<f64> {
    if st.overlap.is_empty() {
        st.overlap = vec![0.0; 1024];
    }
    let prev = st.prev.unwrap_or(t.shape);
    let (lp, lc, sp, sc) = (ref_window(2048, prev == 1), ref_window(2048, t.shape == 1), ref_window(256, prev == 1), ref_window(256, t.shape == 1));
    let mut z = vec![0.0; 2048];
    if t.short() {
        for w in 0..8 {
            let y = ref_imdct(&x[w * 128..w * 128 + 128]);
            let left = if w == 0 { &sp } else { &sc };
            for n in 0..256 {
                z[448 + 128 * w + n] += y[n] * if n < 128 { left[n] } else { sc[n] };
            }
        }
    } else {
        let y = ref_imdct(x);
        for n in 0..2048 {
            let win = match t.seq {
                1 => {
                    if n < 1024 {
                        lp[n]
                    } else if n < 1472 {
                        1.0
                    } else if n < 1600 {
                        sc[n - 1472 + 128]
                    } else {
                        0.0
                    }
                }
                3 => {
                    if n < 448 {
                        0.0
                    } else if n < 576 {
                        sp[n - 448]
                    } else if n < 1024 {
                        1.0
                    } else {
                        lc[n]
                    }
                }
                _ => {
                    if n < 1024 {
                        lp[n]
                    } else {
                        lc[n]
                    }
                }
            };
            z[n] = y[n] * win;
        }
    }
    let out = (0..1024).map(|n| (z[n] + st.overlap[n]) / 32768.0).collect();
    st.overlap = z[1024..].to_vec();
    st.prev = Some(t.shape);
    out
}

type RefStates = HashMap<(u8, u8, u8), RefCh>;

/// The slow decode of a raw data block's channels, in their order in the block: 1024 samples each.
fn ref_block(els: &[E], ri: usize, seed: u32, states: &mut RefStates) -> Vec<Vec<f64>> {
    let mut out = Vec::new();
    let mut ch_no = 0u32;
    for e in els {
        match e {
            E::Sce(tag, t) | E::Lfe(tag, t) => {
                let kind = if matches!(e, E::Sce(..)) { 0 } else { 2 };
                let mut x = ref_spectrum(t, ri);
                for (g, sfb, w, lo, hi) in t.bands(ri) {
                    if t.cb[g][sfb] == 13 {
                        x[lo..hi].copy_from_slice(&ref_noise(seed, ch_no, w, sfb, hi - lo, t.sf[g][sfb]));
                    }
                }
                ref_tns(&mut x, t, ri);
                out.push(ref_filterbank(t, &x, states.entry((kind, *tag, 0)).or_default()));
                ch_no += 1;
            }
            E::Cpe(tag, common, mask, ms, l, r) => {
                let mut xl = ref_spectrum(l, ri);
                let mut xr = ref_spectrum(r, ri);
                for (g, sfb, w, lo, hi) in l.bands(ri) {
                    let (cl, cr) = (l.cb[g][sfb], r.cb[g][sfb]);
                    let used = *common && *mask != 0 && ms[g][sfb];
                    if used && cl < 13 && cr < 13 {
                        for k in lo..hi {
                            let (m, s) = (xl[k], xr[k]);
                            xl[k] = m + s;
                            xr[k] = m - s;
                        }
                    }
                    if cl == 13 {
                        xl[lo..hi].copy_from_slice(&ref_noise(seed, ch_no, w, sfb, hi - lo, l.sf[g][sfb]));
                    }
                    if cr == 13 {
                        // M/S on and both noise: the left's noise, at the right's energy
                        let (nrg, ch) = if used && cl == 13 { (l.sf[g][sfb], ch_no) } else { (r.sf[g][sfb], ch_no + 1) };
                        let v = ref_noise(seed, ch, w, sfb, hi - lo, nrg);
                        let k = 2f64.powf(0.25 * (r.sf[g][sfb] - nrg) as f64);
                        for (i, x) in v.iter().enumerate() {
                            xr[lo + i] = x * k;
                        }
                    }
                }
                if *common {
                    // intensity, from the left after M/S
                    for (g, sfb, _w, lo, hi) in l.bands(ri) {
                        let cr = r.cb[g][sfb];
                        if cr == 14 || cr == 15 {
                            let invert = if *mask == 1 && ms[g][sfb] { -1.0 } else { 1.0 };
                            let sign = if cr == 15 { 1.0 } else { -1.0 } * invert;
                            for k in lo..hi {
                                xr[k] = sign * xl[k] * 0.5f64.powf(0.25 * r.sf[g][sfb] as f64);
                            }
                        }
                    }
                }
                ref_tns(&mut xl, l, ri);
                ref_tns(&mut xr, r, ri);
                out.push(ref_filterbank(l, &xl, states.entry((1, *tag, 0)).or_default()));
                out.push(ref_filterbank(r, &xr, states.entry((1, *tag, 1)).or_default()));
                ch_no += 2;
            }
            E::Cce(..) => ch_no += 1,
            _ => {}
        }
    }
    out
}

/// The slow decode of one-block frames, each frame's noise from `seeds`.
fn ref_decode(ri: usize, frames: &[Vec<E>], seeds: &[u32]) -> Vec<Vec<Vec<f64>>> {
    let mut states = RefStates::new();
    frames.iter().zip(seeds).map(|(els, &s)| ref_block(els, ri, s, &mut states)).collect()
}

/// The seeds of an ADTS stream's frames (as written by `stream`).
fn adts_seeds(ri: usize, chc: u8, frames: &[Vec<E>]) -> Vec<u32> {
    frames.iter().map(|els| aac::seed_of(&adts_frame(ri, chc, std::slice::from_ref(els), false))).collect()
}

/// The slow decode interleaved: output channel c is the block's channel `order[c]`.
fn interleave(r: &[Vec<Vec<f64>>], order: &[usize]) -> Vec<f64> {
    r.iter().flat_map(|chans| (0..1024).flat_map(move |k| order.iter().map(move |&c| chans[c][k]))).collect()
}

/// `got` must be `want` within a millionth of the loudest sample (f32's rounding, not a slip).
fn close(name: &str, got: &[f32], want: &[f64]) {
    assert_eq!(got.len(), want.len(), "{name}: samples");
    let peak = want.iter().fold(0f64, |a, v| a.max(v.abs()));
    let d = got.iter().zip(want).map(|(a, b)| (*a as f64 - b).abs()).fold(0f64, f64::max);
    if d > 1e-6 * peak {
        let at = got.iter().zip(want).position(|(a, b)| (*a as f64 - b).abs() > 1e-6 * peak).unwrap();
        eprintln!("{name}: first apart at {at}: {} against {}", got[at], want[at]);
    }
    eprintln!("{name}: {} samples, peak {peak:.4}, largest difference {d:.2e} ({:.1e} of the peak)", got.len(), d / peak.max(1e-30));
    assert!(peak > 1e-4, "{name}: there is sound");
    assert!(d <= 1e-6 * peak, "{name}: differs by {d} (peak {peak})");
}

// ---------------------------------------------------------------- channel streams to write

/// How a channel stream is laid out.
#[derive(Clone, Copy)]
struct Lay {
    seq: u8,
    shape: u8,
    grouping: u32,
    max_sfb: Option<usize>,
}

fn lay(seq: u8, shape: u8) -> Lay {
    Lay { seq, shape, grouping: 0, max_sfb: None }
}

/// A channel stream: books chosen by `pick` (group, band), scale factors walking, values at
/// random within each book's range (escapes now and then).
fn random_t(rng: &mut Rng, ri: usize, l: Lay, mut pick: impl FnMut(&mut Rng, usize, usize) -> u8) -> T {
    let mut t = T::new(l.seq, l.shape);
    t.grouping = l.grouping;
    let num = t.swb(ri).len() - 1;
    t.max_sfb = l.max_sfb.unwrap_or_else(|| if t.short() { rng.range(8, num as i32) as usize } else { rng.range(20, num as i32) as usize });
    t.gain = rng.range(100, 130);
    t.split = rng.range(2, 40) as usize;
    let glen = t.glen();
    let (mut sf, mut is, mut nrg) = (t.gain, 0, t.gain - 90 + rng.range(-30, 30));
    let mut first_noise = true;
    for g in 0..glen.len() {
        for sfb in 0..t.max_sfb {
            let c = pick(rng, g, sfb);
            t.cb[g][sfb] = c;
            t.sf[g][sfb] = match c {
                0 => 0,
                14 | 15 => {
                    is += rng.range(-12, 12);
                    is
                }
                13 => {
                    if first_noise {
                        first_noise = false;
                    } else {
                        nrg += rng.range(-10, 10);
                    }
                    nrg
                }
                _ => {
                    sf = (sf + rng.range(-8, 8)).clamp(70, 130);
                    sf
                }
            };
        }
    }
    for (g, sfb, _w, lo, hi) in t.bands(ri) {
        let c = t.cb[g][sfb] as usize;
        if c == 0 || c >= 13 {
            continue;
        }
        let lav = tab::BOOKS[c - 1].lav;
        for v in &mut t.q[lo..hi] {
            *v = match rng.below(8) {
                0..=3 => 0,
                4 if c == 11 => {
                    let v = if rng.below(30) == 0 { rng.range(16, 8191) } else { rng.range(16, 300) };
                    if rng.coin() {
                        -v
                    } else {
                        v
                    }
                }
                _ => rng.range(-lav.min(15), lav.min(15)),
            };
        }
    }
    t
}

/// Every book in turn (1 to 11, now and then none).
fn books_in_turn(rng: &mut Rng, _g: usize, sfb: usize) -> u8 {
    if rng.below(9) == 0 {
        0
    } else {
        (sfb % 11 + 1) as u8
    }
}

/// TNS filters at random: long windows up to three (orders past 12 now and then), short up to one
/// each (orders to 7).
fn random_tns(rng: &mut Rng, t: &mut T, ri: usize) {
    let num = t.swb(ri).len() - 1;
    let (windows, most_n, most_len, most_order) = if t.short() { (8, 1, 15, 7) } else { (1, 3, 63, 20) };
    let mut all = Vec::new();
    for _ in 0..windows {
        let n = rng.range(if t.short() { 0 } else { 1 }, most_n);
        let res = rng.below(2);
        let mut filters = Vec::new();
        for _ in 0..n {
            let top = if rng.below(4) == 0 { most_order } else { most_order.min(12) };
            let order = rng.range(0, top) as usize;
            let compress = rng.below(2);
            let bits = res + 3 - compress;
            let half = 1 << (bits - 1);
            filters.push(Filter { length: rng.range(1, (num as i32).min(most_len)) as usize, down: rng.coin(), compress, coef: (0..order).map(|_| rng.range(-half, half - 1)).collect() });
        }
        all.push((res, filters));
    }
    t.tns = Some(all);
}

/// Pulses at random in a long window (amplitudes to 15, offsets to 31).
fn random_pulses(rng: &mut Rng, t: &mut T, ri: usize) {
    let swb = t.swb(ri);
    let start = rng.below(t.max_sfb.min(20) as u32) as usize;
    let n = rng.range(1, 4) as usize;
    let mut k = swb[start] as usize;
    let mut p = Vec::new();
    for _ in 0..n {
        let off = rng.below(32) as usize;
        if k + off >= 1024 {
            break;
        }
        k += off;
        p.push((off, rng.range(0, 15)));
    }
    if !p.is_empty() {
        t.pulse = Some((start, p));
    }
}

/// A channel pair with a common window: the left's books by `pl`, the right's by `pr`.
#[allow(clippy::too_many_arguments)]
fn random_pair(rng: &mut Rng, ri: usize, l: Lay, tag: u8, mask: u32, pl: impl FnMut(&mut Rng, usize, usize) -> u8, pr: impl FnMut(&mut Rng, usize, usize) -> u8) -> E {
    let left = random_t(rng, ri, l, pl);
    let right = random_t(rng, ri, Lay { max_sfb: Some(left.max_sfb), ..l }, pr);
    let mut ms = Box::new([[mask == 2; 64]; 8]);
    if mask == 1 {
        for row in ms.iter_mut() {
            for m in row.iter_mut() {
                *m = rng.coin();
            }
        }
    }
    E::Cpe(tag, true, mask, ms, left, right)
}

/// Window sequences in an order the standard allows: long, start, eight short (twice), stop...,
/// shapes changing.
fn sequence(i: usize) -> Lay {
    let seq = [0, 0, 1, 2, 2, 3, 0, 1, 2, 3, 1, 2, 3][i % 13];
    let shape = [0, 1, 1, 0, 1, 1, 0, 0, 1, 0, 1, 0, 0][i % 13] as u8;
    let grouping = [0, 0, 0, 0b1011001, 0b0000000, 0, 0, 0, 0b1111111, 0, 0, 0b0101010, 0][i % 13];
    Lay { seq, shape, grouping, max_sfb: None }
}

// ---------------------------------------------------------------- the tables and codes

#[test]
fn huffman_codes_are_complete_and_every_symbol_comes_back() {
    let books = aac::books();
    let mut all: Vec<(&[u32], &[u8])> = vec![(&tab::SF_CODES[..], &tab::SF_LENS[..])];
    all.extend(tab::BOOKS.iter().map(|b| (b.codes, b.lens)));
    for (i, (codes, lens)) in all.into_iter().enumerate() {
        assert_eq!(codes.len(), lens.len(), "book {i}");
        let most = *lens.iter().max().unwrap() as u32;
        let kraft: u64 = lens.iter().map(|&l| 1u64 << (most - l as u32)).sum();
        assert_eq!(kraft, 1u64 << most, "book {i}: Kraft's sum (a complete prefix code)");
        assert!(codes.iter().zip(lens).all(|(&c, &l)| l > 0 && c >> l == 0), "book {i}: a code longer than its length");
        let mut words: Vec<String> = codes.iter().zip(lens).map(|(&c, &l)| format!("{:0width$b}", c, width = l as usize)).collect();
        words.sort();
        for p in words.windows(2) {
            assert!(!p[1].starts_with(&p[0]), "book {i}: {} begins with {}", p[1], p[0]);
        }
        // each symbol, then whatever bits, reads back as itself and takes its length
        let mut rng = Rng(i as u64 + 1);
        for (s, &len) in lens.iter().enumerate() {
            let mut w = W::default();
            put_sym(&mut w, i, s);
            w.put(rng.next(), 32);
            let mut b = aac::Bits::new(&w.b);
            assert_eq!(books[i].decode(&mut b), Some(s), "book {i}, symbol {s}");
            assert_eq!(b.pos(), len as usize, "book {i}, symbol {s}: its length");
        }
    }
    assert_eq!(tab::SF_CODES.len(), 121);
    // the books' sizes and kinds as the standard has them
    let kinds: Vec<(usize, bool, usize, i32)> = tab::BOOKS.iter().map(|b| (b.codes.len(), b.unsigned, b.dim, b.lav)).collect();
    assert_eq!(kinds, [(81, false, 4, 1), (81, false, 4, 1), (81, true, 4, 2), (81, true, 4, 2), (81, false, 2, 4), (81, false, 2, 4), (64, true, 2, 7), (64, true, 2, 7), (169, true, 2, 12), (169, true, 2, 12), (289, true, 2, 16)]);
}

#[test]
fn the_tables_add_up() {
    for ri in 0..13 {
        for t in [tab::SWB_LONG[ri], tab::SWB_SHORT[ri]] {
            assert_eq!(t[0], 0);
            assert!(t.windows(2).all(|w| w[0] < w[1] && (w[1] - w[0]) % 4 == 0), "{ri}");
        }
        assert_eq!(*tab::SWB_LONG[ri].last().unwrap(), 1024);
        assert_eq!(*tab::SWB_SHORT[ri].last().unwrap(), 128);
        assert!(tab::TNS_MAX_BANDS_LONG[ri] < tab::SWB_LONG[ri].len());
        assert!(tab::TNS_MAX_BANDS_SHORT[ri] < tab::SWB_SHORT[ri].len());
        // 7350 Hz has 8000's tables
        assert_eq!(tab::SWB_LONG[tab::rate_index_for(tab::RATES[ri])], tab::SWB_LONG[ri]);
    }
    let long: Vec<usize> = (0..13).map(|ri| tab::SWB_LONG[ri].len() - 1).collect();
    assert_eq!(long, [41, 41, 47, 49, 49, 51, 47, 47, 43, 43, 43, 40, 40]);
    let short: Vec<usize> = (0..13).map(|ri| tab::SWB_SHORT[ri].len() - 1).collect();
    assert_eq!(short, [12, 12, 12, 14, 14, 14, 15, 15, 15, 15, 15, 15, 15]);
    // the windows: sine and KBD as their definitions, and each meets its mirror (Princen-Bradley)
    for (n, kbd) in [(2048, false), (2048, true), (256, false), (256, true)] {
        let a = aac::window(n, kbd);
        let b = ref_window(n, kbd);
        let d = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).fold(0f64, f64::max);
        assert!(d < 1e-12, "{n} {kbd}: {d}");
        assert!((0..n / 2).all(|i| (a[i] * a[i] + a[i + n / 2] * a[i + n / 2] - 1.0).abs() < 1e-12), "{n} {kbd}");
    }
    // TNS's coefficients: 4 bits, 1 is sin(1 / (7.5 / (pi / 2))), -8 is -sin(8 / (8.5 / (pi / 2)))
    let a = aac::tns_lpc(&[1], 4);
    assert!((a[1] - (1.0 / (7.5 / (PI / 2.0))).sin()).abs() < 1e-12);
    let a = aac::tns_lpc(&[-8], 4);
    assert!((a[1] + (8.0 / (8.5 / (PI / 2.0))).sin()).abs() < 1e-12);
}

// ---------------------------------------------------------------- against the slow decoder

#[test]
fn long_windows_every_book() {
    for (ri, shape) in [(4, 0), (3, 1), (11, 0), (0, 1)] {
        let mut rng = Rng(10 + ri as u64);
        let frames: Vec<Vec<E>> = (0..4).map(|_| vec![E::Sce(0, random_t(&mut rng, ri, lay(0, shape), books_in_turn))]).collect();
        let b = stream(ri, 1, &frames);
        let (rate, ch, got) = adts::decode(&b).unwrap();
        assert_eq!((rate, ch), (tab::RATES[ri], 1));
        let r = ref_decode(ri, &frames, &adts_seeds(ri, 1, &frames));
        close(&format!("long, rate {}, shape {shape}", tab::RATES[ri]), &got, &interleave(&r, &[0]));
    }
}

#[test]
fn window_sequences_shapes_and_groups() {
    for ri in [3, 7, 11] {
        let mut rng = Rng(20 + ri as u64);
        let frames: Vec<Vec<E>> = (0..14).map(|i| vec![E::Sce(0, random_t(&mut rng, ri, sequence(i), books_in_turn))]).collect();
        let b = stream(ri, 1, &frames);
        let (_, _, got) = adts::decode(&b).unwrap();
        let r = ref_decode(ri, &frames, &adts_seeds(ri, 1, &frames));
        close(&format!("sequences, rate {}", tab::RATES[ri]), &got, &interleave(&r, &[0]));
    }
}

#[test]
fn escapes_up_to_the_largest() {
    let ri = 4;
    let mut rng = Rng(5);
    let mut t = random_t(&mut rng, ri, Lay { max_sfb: Some(30), ..lay(0, 0) }, |_, _, _| 11);
    // every escape length, 16 to 8191, and the escape's neighbours
    let values = [16, 17, 31, 32, 63, 64, 127, 128, 255, 256, 511, 512, 1023, 1024, 2047, 2048, 4095, 4096, 8191, 15, 1, 0];
    for (k, v) in t.q.iter_mut().enumerate().take(tab::SWB_LONG[ri][30] as usize) {
        *v = values[k % values.len()] * if k % 3 == 0 { -1 } else { 1 };
    }
    let frames = vec![vec![E::Sce(0, t)]];
    let (_, _, got) = adts::decode(&stream(ri, 1, &frames)).unwrap();
    close("escapes", &got, &interleave(&ref_decode(ri, &frames, &adts_seeds(ri, 1, &frames)), &[0]));
}

#[test]
fn pulses_and_tns_long_and_short() {
    for ri in [3, 8] {
        let mut rng = Rng(30 + ri as u64);
        let frames: Vec<Vec<E>> = (0..13)
            .map(|i| {
                let mut t = random_t(&mut rng, ri, sequence(i), books_in_turn);
                random_tns(&mut rng, &mut t, ri);
                if !t.short() {
                    random_pulses(&mut rng, &mut t, ri);
                }
                vec![E::Sce(3, t)]
            })
            .collect();
        let b = stream(ri, 1, &frames);
        let mut r = adts::Reader::open(&b).unwrap();
        let mut got = Vec::new();
        while let Some(x) = r.next(&b) {
            got.extend(x.unwrap());
        }
        assert!(r.census().pulses > 0 && r.census().tns_filters > 10, "{:?}", r.census());
        let want = ref_decode(ri, &frames, &adts_seeds(ri, 1, &frames));
        close(&format!("pulses and TNS, rate {}", tab::RATES[ri]), &got, &interleave(&want, &[0]));
    }
}

#[test]
fn noise_substitution_alone() {
    let ri = 4;
    let mut rng = Rng(40);
    let frames: Vec<Vec<E>> = (0..13).map(|i| vec![E::Sce(0, random_t(&mut rng, ri, sequence(i), |r, _, sfb| if sfb > 8 && r.below(3) == 0 { 13 } else { books_in_turn(r, 0, sfb) }))]).collect();
    let b = stream(ri, 1, &frames);
    let (_, _, got) = adts::decode(&b).unwrap();
    close("PNS", &got, &interleave(&ref_decode(ri, &frames, &adts_seeds(ri, 1, &frames)), &[0]));
    // the same bytes, the same noise
    assert_eq!(adts::decode(&b).unwrap().2, got);
}

#[test]
fn stereo_ms_intensity_and_noise() {
    for (ri, mask) in [(4, 1), (3, 2), (6, 0), (11, 1)] {
        let mut rng = Rng(50 + mask as u64 + ri as u64);
        let frames: Vec<Vec<E>> = (0..13)
            .map(|i| {
                let l = sequence(i);
                let mut e = random_pair(
                    &mut rng,
                    ri,
                    l,
                    0,
                    mask,
                    |r, _, sfb| if sfb > 10 && r.below(5) == 0 { 13 } else { books_in_turn(r, 0, sfb) },
                    |r, _, sfb| match r.below(6) {
                        0 if sfb > 6 => 15,
                        1 if sfb > 6 => 14,
                        2 if sfb > 10 => 13,
                        _ => books_in_turn(r, 0, sfb),
                    },
                );
                if let E::Cpe(_, _, _, _, a, b) = &mut e {
                    random_tns(&mut rng, a, ri);
                    random_tns(&mut rng, b, ri);
                }
                vec![e]
            })
            .collect();
        let b = stream(ri, 2, &frames);
        let mut r = adts::Reader::open(&b).unwrap();
        let mut got = Vec::new();
        while let Some(x) = r.next(&b) {
            got.extend(x.unwrap());
        }
        let c = r.census().clone();
        assert!(c.books[14] > 0 && c.books[15] > 0 && c.pairs_common == 13, "{c:?}");
        let want = ref_decode(ri, &frames, &adts_seeds(ri, 2, &frames));
        close(&format!("stereo, M/S mask {mask}, rate {}", tab::RATES[ri]), &got, &interleave(&want, &[0, 1]));
    }
}

#[test]
fn a_pair_with_windows_of_its_own() {
    let ri = 3;
    let mut rng = Rng(60);
    let frames: Vec<Vec<E>> = (0..13)
        .map(|i| {
            let l = random_t(&mut rng, ri, sequence(i), books_in_turn);
            let s = sequence(i + 6);
            let r = random_t(&mut rng, ri, Lay { shape: 1 - s.shape, ..s }, books_in_turn);
            vec![E::Cpe(2, false, 0, Box::new([[false; 64]; 8]), l, r)]
        })
        .collect();
    let b = stream(ri, 2, &frames);
    let (_, ch, got) = adts::decode(&b).unwrap();
    assert_eq!(ch, 2);
    close("a pair, windows apart", &got, &interleave(&ref_decode(ri, &frames, &adts_seeds(ri, 2, &frames)), &[0, 1]));
}

#[test]
fn eight_channels_config_7_each_in_its_place() {
    let ri = 3;
    let mut rng = Rng(70);
    let frames: Vec<Vec<E>> = (0..6)
        .map(|i| {
            let l = sequence(i);
            vec![
                E::Sce(0, random_t(&mut rng, ri, l, books_in_turn)),
                random_pair(&mut rng, ri, l, 0, 1, books_in_turn, books_in_turn),
                random_pair(&mut rng, ri, l, 1, 2, books_in_turn, books_in_turn),
                random_pair(&mut rng, ri, l, 2, 0, books_in_turn, books_in_turn),
                E::Lfe(0, random_t(&mut rng, ri, Lay { max_sfb: Some(10), ..lay(0, 0) }, |_, _, _| 7)),
            ]
        })
        .collect();
    let b = stream(ri, 7, &frames);
    let (_, ch, got) = adts::decode(&b).unwrap();
    assert_eq!(ch, 8);
    // block order: FC, FL, FR, SL, SR, BL, BR, LFE; out: FL FR FC LFE BL BR SL SR
    let want = ref_decode(ri, &frames, &adts_seeds(ri, 7, &frames));
    close("config 7", &got, &interleave(&want, &[1, 2, 0, 7, 5, 6, 3, 4]));
}

#[test]
fn five_one_and_a_program_config() {
    let ri = 4;
    let mut rng = Rng(80);
    let make = |rng: &mut Rng, i: usize, with_pce: bool| {
        let l = sequence(i);
        let mut v = Vec::new();
        if with_pce {
            v.push(E::Pce(TPce { front: vec![(false, 5), (true, 3)], back: vec![(true, 9)], lfe: vec![2], comment: b"Phai".to_vec(), ..TPce::default() }));
        }
        v.push(E::Sce(5, random_t(rng, ri, l, books_in_turn)));
        v.push(random_pair(rng, ri, l, 3, 1, books_in_turn, books_in_turn));
        v.push(random_pair(rng, ri, l, 9, 0, books_in_turn, books_in_turn));
        v.push(E::Lfe(2, random_t(rng, ri, Lay { max_sfb: Some(6), ..lay(0, 0) }, |_, _, _| 9)));
        v
    };
    // the configuration 6, and the same channels named by a program config element (tags not 0)
    let frames: Vec<Vec<E>> = (0..5).map(|i| make(&mut rng, i, false)).collect();
    let (_, ch, got) = adts::decode(&stream(ri, 6, &frames)).unwrap();
    assert_eq!(ch, 6);
    let want = ref_decode(ri, &frames, &adts_seeds(ri, 6, &frames));
    close("5.1", &got, &interleave(&want, &[1, 2, 0, 5, 3, 4]));
    let mut rng = Rng(80);
    let frames: Vec<Vec<E>> = (0..5).map(|i| make(&mut rng, i, true)).collect();
    let (_, ch, got) = adts::decode(&stream(ri, 0, &frames)).unwrap();
    assert_eq!(ch, 6);
    let want = ref_decode(ri, &frames, &adts_seeds(ri, 0, &frames));
    close("5.1 by a PCE", &got, &interleave(&want, &[1, 2, 0, 5, 3, 4]));
}

#[test]
fn access_units_with_an_audio_specific_config() {
    let ri = 6;
    let mut rng = Rng(90);
    let frames: Vec<Vec<E>> = (0..8).map(|i| vec![random_pair(&mut rng, ri, sequence(i), 0, 1, |r, _, sfb| if sfb > 12 && r.below(4) == 0 { 13 } else { books_in_turn(r, 0, sfb) }, books_in_turn)]).collect();
    let aus: Vec<Vec<u8>> = frames.iter().map(|f| au(f, ri)).collect();
    let seeds: Vec<u32> = aus.iter().map(|a| aac::seed_of(a)).collect();
    let want = interleave(&ref_decode(ri, &frames, &seeds), &[0, 1]);
    // by the rate's index, by the rate written out (index 15), and as HE-AAC's core
    for (name, c) in [("index", asc(Some(ri), 0, 2, None, None)), ("rate written", asc(None, 24000, 2, None, None)), ("HE-AAC", asc(Some(ri), 0, 2, Some(3), None))] {
        let cfg = aac::config(&c).unwrap();
        assert_eq!((cfg.rate, cfg.rate_index, cfg.channel_config), (24000, ri as u8, 2), "{name}");
        let mut d = aac::Decoder::from_config(&c).unwrap();
        assert_eq!((d.rate, d.channels()), (24000, 2));
        let got: Vec<f32> = aus.iter().flat_map(|a| d.decode(a).unwrap()).collect();
        close(&format!("access units, {name}"), &got, &want);
        assert_eq!(d.sbr, name == "HE-AAC");
    }
    let he = aac::config(&asc(Some(ri), 0, 2, Some(3), None)).unwrap();
    assert_eq!((he.sbr, he.sbr_rate, he.rate), (true, 48000, 24000));
    // a rate no table has: the nearest's tables, the rate as written
    let c = aac::config(&asc(None, 50000, 1, None, None)).unwrap();
    assert_eq!((c.rate, c.rate_index), (50000, 3));
    let c = aac::config(&asc(None, 7000, 1, None, None)).unwrap();
    assert_eq!((c.rate, c.rate_index), (7000, 11));
    assert!(aac::config(&asc(None, 0, 1, None, None)).is_err());
    // channels named by a PCE in the config
    let p = TPce { front: vec![(true, 0)], ..TPce::default() };
    let mut d = aac::Decoder::from_config(&asc(Some(ri), 0, 0, None, Some(&p))).unwrap();
    assert_eq!(d.channels(), 2);
    let got: Vec<f32> = aus.iter().flat_map(|a| d.decode(a).unwrap()).collect();
    close("access units, a PCE", &got, &want);
    // reserved and unknown things refused, not read wrong
    assert!(aac::config(&[0x12, 0x10 | 0x04]).is_err(), "960-sample frames");
    assert!(aac::config(&[0x0A, 0x10]).is_err() || aac::config(&[0x0A, 0x10]).unwrap().object_type == 1);
    assert!(aac::config(&[0x16, 0x90]).is_err(), "the rate's index 13");
}

#[test]
fn crcs_one_block_and_several() {
    let ri = 4;
    let mut rng = Rng(100);
    let blocks: Vec<Vec<E>> = (0..9).map(|i| vec![random_pair(&mut rng, ri, sequence(i), 0, 1, books_in_turn, books_in_turn), E::Dse(b"data".to_vec(), true), E::Fil(vec![0; 20])]).collect();
    // one block a frame, then three a frame; then the same with one bit of a frame changed
    let ones: Vec<u8> = blocks.iter().flat_map(|b| adts_frame(ri, 2, std::slice::from_ref(b), true)).collect();
    let threes: Vec<u8> = blocks.chunks(3).flat_map(|c| adts_frame(ri, 2, c, true)).collect();
    let plain: Vec<u8> = blocks.iter().flat_map(|b| adts_frame(ri, 2, std::slice::from_ref(b), false)).collect();
    let (_, _, a) = adts::decode(&ones).unwrap();
    let (_, _, c) = adts::decode(&plain).unwrap();
    assert!(a == c, "with CRCs, the same sound");
    let mut r = adts::Reader::open(&threes).unwrap();
    assert_eq!(r.total, 9 * 1024);
    let mut b = Vec::new();
    while let Some(x) = r.next(&threes) {
        b.extend(x.unwrap());
    }
    assert_eq!(r.damaged, 0);
    assert!(b == c, "three blocks a frame, the same sound");
    // each frame checked and believed: no damage
    let mut r = adts::Reader::open(&ones).unwrap();
    while r.next(&ones).is_some() {}
    assert_eq!(r.damaged, 0);
    // a bit changed inside the protected part of the fifth frame (its first channel's start)
    let mut bad = ones.clone();
    let mut at = 0;
    for _ in 0..4 {
        at += aac::header(&ones, at).unwrap().len;
    }
    bad[at + 9 + 2] ^= 0x10;
    let mut r = adts::Reader::open(&bad).unwrap();
    let mut got = Vec::new();
    while let Some(x) = r.next(&bad) {
        got.extend(x.unwrap());
    }
    assert_eq!(r.damaged, 1, "the changed frame");
    assert_eq!(got.len(), a.len());
    assert!(got[4 * 2048..5 * 2048].iter().all(|v| *v == 0.0));
    assert_eq!(got[..4 * 2048], a[..4 * 2048]);
}

// ---------------------------------------------------------------- what if

#[test]
fn what_if_frames_hold_no_sound() {
    let ri = 3;
    let mut rng = Rng(110);
    let sound = |rng: &mut Rng, i: usize| vec![random_pair(rng, ri, sequence(i), 0, 1, books_in_turn, books_in_turn)];
    // sound, a frame with only a fill element, sound, a frame whose spectrum is all zero
    let zero = |s: u8| {
        let t = T::new(0, s);
        vec![E::Cpe(0, true, 0, Box::new([[false; 64]; 8]), t.clone(), t)]
    };
    let frames = vec![sound(&mut rng, 0), sound(&mut rng, 1), vec![E::Fil(vec![0x10, 0xA5, 0xA5])], sound(&mut rng, 0), zero(0), zero(1), sound(&mut rng, 0)];
    let b = stream(ri, 2, &frames);
    let (_, ch, got) = adts::decode(&b).unwrap();
    assert_eq!((ch, got.len()), (2, 7 * 2048));
    // the fill-only frame plays the tail of the frame before, then the pair starts again cold
    let mut before = frames[..2].to_vec();
    before.push(zero(0));
    let want = ref_decode(ri, &before, &adts_seeds(ri, 2, &before));
    close("before the fill, and its tail in the fill's time", &got[..3 * 2048], &interleave(&want, &[0, 1]));
    let after = ref_decode(ri, &frames[3..], &adts_seeds(ri, 2, &frames[3..]));
    close("after the fill", &got[3 * 2048..], &interleave(&after, &[0, 1]));
    // a stream of nothing but fill elements: silence of the right length, its channels guessed
    let frames: Vec<Vec<E>> = (0..5).map(|_| vec![E::Fil(vec![0; 3])]).collect();
    let (_, ch, got) = adts::decode(&stream(ri, 0, &frames)).unwrap();
    assert_eq!((ch, got.len()), (2, 5 * 2048));
    assert!(got.iter().all(|v| *v == 0.0));
}

#[test]
fn what_if_the_channels_change_midway() {
    let ri = 4;
    let mut rng = Rng(120);
    let frames: Vec<Vec<E>> = (0..4).map(|i| vec![random_pair(&mut rng, ri, sequence(i), 0, 1, books_in_turn, books_in_turn)]).collect();
    let mono: Vec<Vec<E>> = (0..4).map(|i| vec![E::Sce(0, random_t(&mut rng, ri, sequence(i), books_in_turn))]).collect();
    let mut b = stream(ri, 2, &frames);
    b.extend(stream(ri, 1, &mono));
    let r = adts::Reader::open(&b).unwrap();
    assert_eq!((r.channels, r.total), (2, 8 * 1024));
    let (_, ch, got) = adts::decode(&b).unwrap();
    assert_eq!((ch, got.len()), (2, 8 * 2048));
    // the mono part in both, at -3 dB (the pair's tail played out first, in the first of them)
    let want = ref_decode(ri, &mono, &adts_seeds(ri, 1, &mono));
    let h = std::f64::consts::FRAC_1_SQRT_2;
    let mono_want: Vec<f64> = want.iter().skip(1).flat_map(|c| c[0].iter().flat_map(|v| [v * h, v * h])).collect();
    close("mono after stereo", &got[5 * 2048..], &mono_want);
    // and the other way: mono, then a pair: still mono, the pair mixed down
    let mut b = stream(ri, 1, &mono);
    b.extend(stream(ri, 2, &frames));
    let (_, ch, got) = adts::decode(&b).unwrap();
    assert_eq!((ch, got.len()), (1, 8 * 1024));
    assert!(got[5 * 1024..].iter().any(|v| v.abs() > 1e-4));
}

#[test]
fn what_if_he_aac_coupling_and_odd_elements() {
    let ri = 6;
    let mut rng = Rng(130);
    let frames: Vec<Vec<E>> = (0..6)
        .map(|i| {
            let mut sbr = vec![0xD0, 0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC, 0xDE, 0xF0, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];
            sbr.extend([0u8; 30]);
            vec![
                E::Dse(vec![1, 2, 3], false),
                random_pair(&mut rng, ri, sequence(i), 0, 1, books_in_turn, books_in_turn),
                E::Cce(i % 2 == 0, vec![(true, 0), (false, 1)], random_t(&mut rng, ri, sequence(i), books_in_turn)),
                E::Fil(sbr),
                E::Dse(vec![0x55; 300], true),
            ]
        })
        .collect();
    let b = stream(ri, 2, &frames);
    let mut r = adts::Reader::open(&b).unwrap();
    assert!(r.he_aac, "SBR seen in the fill element");
    assert_eq!((r.rate, r.channels), (24000, 2), "the core's rate");
    let mut got = Vec::new();
    while let Some(x) = r.next(&b) {
        got.extend(x.unwrap());
    }
    assert_eq!(r.damaged, 0);
    // the coupling channel is read past: the pair alone is heard
    let want = ref_decode(ri, &frames, &adts_seeds(ri, 2, &frames));
    close("with SBR, CCE, DSE", &got, &interleave(&want, &[0, 1]));
}

#[test]
fn what_if_a_program_config_says_silly_things() {
    let ri = 3;
    let tiny = |s: u8| T::new(0, s);
    let empty_pair = |tag: u8| E::Cpe(tag, false, 0, Box::new([[false; 64]; 8]), tiny(0), tiny(0));
    // 15 pairs in front, at the sides and at the back, three LFEs: 93 channels, all sent
    let p = TPce { front: (0..15).map(|t| (true, t)).collect(), side: (0..15).map(|t| (true, t)).collect(), back: (0..15).map(|t| (true, t)).collect(), lfe: vec![0, 1, 2], comment: vec![b'x'; 255] };
    let mut els = vec![E::Pce(p.clone())];
    for _ in 0..3 {
        for t in 0..15 {
            els.push(empty_pair(t));
        }
    }
    for t in 0..3 {
        els.push(E::Lfe(t, tiny(0)));
    }
    let frames = vec![els.clone(), els.clone(), els];
    let (_, ch, got) = adts::decode(&stream(ri, 0, &frames)).unwrap();
    assert_eq!((ch, got.len()), (8, 3 * 8 * 1024));
    // elements the PCE does not name, single side and back channels, none at all
    for p in [
        TPce { front: vec![(false, 4)], ..TPce::default() },
        TPce { side: vec![(false, 1), (false, 2), (false, 3)], back: vec![(false, 4), (false, 5), (false, 6)], ..TPce::default() },
        TPce::default(),
    ] {
        let mut rng = Rng(140);
        let frames: Vec<Vec<E>> = (0..3).map(|i| vec![E::Pce(p.clone()), E::Sce(1, random_t(&mut rng, ri, sequence(i), books_in_turn)), E::Sce(4, random_t(&mut rng, ri, sequence(i), books_in_turn))]).collect();
        let (_, ch, got) = adts::decode(&stream(ri, 0, &frames)).unwrap();
        assert!(ch > 0 && got.len() == 3 * 1024 * ch as usize, "{p:?}: {ch}");
        assert!(got.iter().any(|v| v.abs() > 1e-4), "{p:?}: sound");
    }
    // the same in a config: read, no panic
    let c = asc(Some(ri), 0, 0, None, Some(&p));
    let d = aac::Decoder::from_config(&c).unwrap();
    assert_eq!(d.channels(), 8);
}

#[test]
fn what_if_lengths_lie_and_blocks_overrun() {
    let ri = 4;
    let mut rng = Rng(150);
    let frames: Vec<Vec<E>> = (0..8).map(|i| vec![random_pair(&mut rng, ri, sequence(i), 0, 1, books_in_turn, books_in_turn)]).collect();
    let good = stream(ri, 2, &frames);
    let (_, _, want) = adts::decode(&good).unwrap();
    let starts: Vec<usize> = {
        let mut v = Vec::new();
        let mut at = 0;
        while at < good.len() {
            v.push(at);
            at += aac::header(&good, at).unwrap().len;
        }
        v
    };
    let set_len = |b: &mut [u8], at: usize, len: usize| {
        b[at + 3] = b[at + 3] & !3 | (len >> 11) as u8;
        b[at + 4] = (len >> 3) as u8;
        b[at + 5] = b[at + 5] & 0x1F | ((len & 7) as u8) << 5;
    };
    // frame 3 says it is shorter, then longer, than it is: it ends where frame 4 is found
    for lie in [starts[4] - starts[3] - 40, starts[4] - starts[3] + 33, 8191] {
        let mut b = good.clone();
        set_len(&mut b, starts[3], lie);
        let mut r = adts::Reader::open(&b).unwrap();
        assert_eq!(r.total, 8 * 1024, "lie {lie}");
        let mut got = Vec::new();
        while let Some(x) = r.next(&b) {
            got.extend(x.unwrap());
        }
        let first = got.iter().zip(&want).position(|(a, b)| a != b);
        assert!(got == want, "lie {lie}: {} samples, {} wanted, first apart at {first:?}, frames at {starts:?}", got.len(), want.len());
    }
    // frame 3 cut short (its header saying so, its block running past): silence there, time kept
    let mut b = good[..starts[4] - 12].to_vec();
    set_len(&mut b, starts[3], starts[4] - 12 - starts[3]);
    b.extend(&good[starts[4]..]);
    let mut r = adts::Reader::open(&b).unwrap();
    let mut got = Vec::new();
    while let Some(x) = r.next(&b) {
        got.extend(x.unwrap());
    }
    assert_eq!((r.damaged, got.len()), (1, want.len()));
    assert_eq!(got[..3 * 2048], want[..3 * 2048]);
    assert!(got[3 * 2048..4 * 2048].iter().all(|v| *v == 0.0));
    // and as an access unit given too few bytes
    let a = au(&frames[0], ri);
    let mut d = aac::Decoder::from_config(&asc(Some(ri), 0, 2, None, None)).unwrap();
    assert!(d.decode(&a[..a.len() - 3]).is_err());
    assert!(d.decode(&a).is_ok());
}

#[test]
fn what_if_cut_anywhere_or_given_noise() {
    let ri = 8;
    let mut rng = Rng(160);
    let frames: Vec<Vec<E>> = (0..5)
        .map(|i| {
            let mut t = random_t(&mut rng, ri, Lay { max_sfb: Some(12), ..sequence(i) }, books_in_turn);
            random_tns(&mut rng, &mut t, ri);
            vec![E::Sce(0, t), E::Fil(vec![0xD1, 2, 3])]
        })
        .collect();
    let good = stream(ri, 1, &frames);
    // cut at every length: no panic, never more sound than the frames there
    for n in 0..=good.len() {
        if let Ok(mut r) = adts::Reader::open(&good[..n]) {
            let mut got = 0;
            let mut steps = 0;
            while let Some(x) = r.next(&good[..n]) {
                got += x.unwrap().len();
                steps += 1;
                assert!(steps <= 5);
            }
            assert!(got as u64 <= r.total * r.channels as u64 + 1024);
        }
    }
    // every access unit cut at every length, and every bit of one changed
    let cfg = asc(Some(ri), 0, 1, None, None);
    let mut d = aac::Decoder::from_config(&cfg).unwrap();
    for f in &frames {
        let a = au(f, ri);
        for n in 0..a.len() {
            let _ = d.decode(&a[..n]);
        }
        for bit in 0..a.len() * 8 {
            let mut x = a.clone();
            x[bit / 8] ^= 0x80 >> (bit % 8);
            let _ = d.decode(&x);
        }
    }
    // random bytes: as a stream, as access units of every configuration, as configs
    let mut rng = Rng(161);
    for k in 0..300 {
        let n = rng.range(0, 3000) as usize;
        let mut b: Vec<u8> = (0..n).map(|_| rng.next() as u8).collect();
        if k % 2 == 0 && n > 20 {
            // with frame headers that look right
            for at in (0..n - 8).step_by(rng.range(8, 400) as usize) {
                b[at..at + 7].copy_from_slice(&[0xFF, 0xF1, 0x50 | (rng.below(8) as u8) >> 2, (rng.next() as u8) & 0xC3, (rng.next() as u8), 0x1F, 0xFC]);
            }
        }
        if let Ok(mut r) = adts::Reader::open(&b) {
            let mut steps = 0;
            while r.next(&b).is_some() {
                steps += 1;
                assert!(steps < 10_000);
            }
            let _ = r.seek(&b, r.total / 2);
            let _ = r.next(&b);
        }
        let _ = crate::stream::kind(&b);
        let _ = aac::config(&b[..n.min(40)]);
        for chc in 0..8 {
            let mut d = aac::Decoder::from_config(&asc(Some(ri), 0, chc, None, (chc == 0).then_some(&TPce { front: vec![(true, 0)], ..TPce::default() }))).unwrap();
            let _ = d.decode(&b);
        }
    }
    // headers refused: the rate's index 13 to 15, the layer not 00
    for (byte, val) in [(2usize, 0x50 | 13 << 2), (2, 0x50 | 15 << 2), (1, 0xF3)] {
        let mut b = good.clone();
        b[byte] = if byte == 2 { (b[2] & 0xC3) | (val & 0x3C) } else { val };
        assert!(aac::header(&b, 0).is_none(), "{byte} {val:x}");
    }
}

// ---------------------------------------------------------------- seeking, long streams, files

/// A stereo stream with every kind of frame, `n` frames long.
fn varied(n: usize, seed: u64) -> (usize, Vec<u8>) {
    let ri = 4;
    let mut rng = Rng(seed);
    let frames: Vec<Vec<E>> = (0..n)
        .map(|i| {
            let mut e = random_pair(&mut rng, ri, sequence(i), 0, (i % 3) as u32, |r, _, sfb| if sfb > 12 && r.below(6) == 0 { 13 } else { books_in_turn(r, 0, sfb) }, |r, _, sfb| if sfb > 8 && r.below(6) == 0 { 15 } else { books_in_turn(r, 0, sfb) });
            if let E::Cpe(_, _, _, _, a, _) = &mut e {
                random_tns(&mut rng, a, ri);
            }
            vec![e]
        })
        .collect();
    (ri, stream(ri, 2, &frames))
}

#[test]
fn seeking_gives_what_decoding_from_the_start_gives() {
    let (_, b) = varied(30, 170);
    let (_, _, all) = adts::decode(&b).unwrap();
    let total = all.len() as u64 / 2;
    for to in [0, 1, 1023, 1024, 1025, 5000, total / 2 + 7, total - 1500, total - 1, total, total + 10_000] {
        let mut r = adts::Reader::open(&b).unwrap();
        // somewhere first, so the jump is from the middle of things
        r.seek(&b, total / 3);
        let _ = r.next(&b);
        let at = r.seek(&b, to);
        assert_eq!(at, to.min(total));
        let mut got = Vec::new();
        while let Some(x) = r.next(&b) {
            got.extend(x.unwrap());
        }
        assert_eq!(got.len() as u64, (total - at) * 2, "to {to}");
        assert!(got == all[at as usize * 2..], "to {to}: not the same samples");
    }
    // through the stream's decoder too
    let data: std::sync::Arc<[u8]> = b.clone().into();
    let mut d = crate::stream::Decoder::open(data).unwrap();
    assert_eq!((d.kind, d.rate, d.channels, d.total), (crate::stream::Kind::Aac, 44100, 2, total));
    let at = d.seek(total / 2 + 3);
    let mut got = Vec::new();
    while let Some(x) = d.next() {
        got.extend(x.unwrap());
    }
    assert!(got == all[at as usize * 2..]);
}

#[test]
fn tags_and_junk_around_the_frames() {
    let (_, b) = varied(6, 180);
    let (_, _, want) = adts::decode(&b).unwrap();
    // an ID3v2 tag before, junk after the second frame, an ID3v2 tag in the middle, ID3v1 at the end
    let mut id3 = b"ID3\x04\x00\x00\x00\x00\x00\x10".to_vec();
    id3.extend([0u8; 16]);
    let second = aac::header(&b, 0).unwrap().len;
    let third = second + aac::header(&b, second).unwrap().len;
    let mut x = id3.clone();
    x.extend(&b[..third]);
    x.extend([0xFF, 0xF1, 0x00, 0x13, 0x37]);
    x.extend(&id3);
    x.extend(&b[third..]);
    let mut tag = b"TAG".to_vec();
    tag.extend([b' '; 125]);
    x.extend(&tag);
    assert!(adts::is_adts(&x) && adts::is_adts_at_start(&x));
    assert_eq!(crate::stream::kind(&x), Some(crate::stream::Kind::Aac));
    let (_, _, got) = adts::decode(&x).unwrap();
    assert!(got == want);
    let h = adts::head(&x[id3.len()..], (x.len() - id3.len() - 128) as u64).unwrap();
    assert_eq!((h.at, h.channels, h.header.rate), (0, 2, 44100));
    assert!(h.seconds > 0.05 && h.seconds < 0.5, "{}", h.seconds);
    // with every frame in the head, the length is exact
    let h = adts::head(&b, b.len() as u64).unwrap();
    assert!((h.seconds - 6.0 * 1024.0 / 44100.0).abs() < 1e-9, "{}", h.seconds);
}

#[test]
fn ten_hours_keep_nothing_growing() {
    // a quiet frame at 8 kHz, 281 250 times: ten hours
    let ri = 11;
    let mut t = T::new(0, 0);
    t.max_sfb = 2;
    t.cb[0][..2].fill(1);
    t.sf[0][..2].fill(120);
    t.q[0] = 1;
    let frame = adts_frame(ri, 1, &[vec![E::Sce(0, t)]], false);
    let n = 10 * 3600 * 8000 / 1024 + 1;
    let b: Vec<u8> = frame.iter().copied().cycle().take(frame.len() * n).collect();
    let mut r = adts::Reader::open(&b).unwrap();
    assert_eq!(r.total, n as u64 * 1024);
    assert!(r.index_len() <= crate::mpeg::INDEX_MOST, "{}", r.index_len());
    let first: Vec<f32> = (0..3).flat_map(|_| r.next(&b).unwrap().unwrap()).collect();
    for to in [r.total - 3000, r.total / 2 + 1024 * 7, 2048] {
        let at = r.seek(&b, to);
        assert_eq!(at, to);
        let got = r.next(&b).unwrap().unwrap();
        // every frame alike: from the third on each block is the same
        let k = (to % 1024) as usize;
        assert_eq!(got, first[2048 + k..3072], "at {to}");
        assert!(r.index_len() <= crate::mpeg::INDEX_MOST);
    }
    // a long run decoded: the decoder's memory stays as it was
    r.seek(&b, 0);
    for _ in 0..5_000 {
        assert_eq!(r.next(&b).unwrap().unwrap().len(), 1024);
    }
}

/// How fast: a minute of dense stereo at 44.1 kHz (every band coded, TNS, short windows; harder
/// than music). `cargo test --release -p phai-audio aac_speed -- --ignored --nocapture`.
#[test]
#[ignore]
fn aac_speed() {
    let (_, one) = varied(130, 190);
    let mut b = Vec::new();
    while b.len() < one.len() * 20 {
        b.extend(&one);
    }
    let clock = std::time::Instant::now();
    let (rate, ch, got) = adts::decode(&b).unwrap();
    let took = clock.elapsed().as_secs_f64();
    let secs = got.len() as f64 / ch as f64 / rate as f64;
    eprintln!("{secs:.1} s of sound ({} bytes, {:.0} kbit/s) decoded in {took:.3} s: {:.0} times real time", b.len(), b.len() as f64 * 8.0 / secs / 1000.0, secs / took);
}
