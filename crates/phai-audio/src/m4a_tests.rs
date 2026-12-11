//! AAC in MP4: VLC's own files (encoded on this machine) against VLC's own decode of them, and
//! the same sound written again here into every layout 14496-12 allows (moov after the mdat,
//! co64, stz2, chunks of every size, fragments, 64-bit and to-the-end box sizes, edit lists,
//! iTunSMPB, QuickTime's sound description, tags), each of which must decode to exactly the same
//! samples; then files that lie, cut and changed, which must never panic.

use crate::mp4::{self, Bx};
use crate::{m4a, stream, Error};

fn data(name: &str) -> Vec<u8> {
    std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// A 16-bit WAV's samples as floats: rate, channels, samples.
fn wav_floats(b: &[u8]) -> (u32, u32, Vec<f32>) {
    let i = crate::wav::info(b).expect("a WAV");
    let s = (0..((i.data.1 - i.data.0) / 2)).map(|k| crate::wav::sample(b, &i, k)).collect();
    (i.rate, i.channels, s)
}

/// How ours compares with a reference.
#[derive(Debug)]
#[allow(dead_code)] // its fields are read by Debug, in the tests' words
struct Match {
    shift: i64,
    /// Over every sample: correlation, level (ours over theirs), signal to difference (dB).
    corr: f64,
    level: f64,
    snr_all: f64,
    /// Leaving out the units with noise substitution (PNS) and the ones after them (each decoder
    /// makes its own noise): signal to difference, largest difference in steps of 16 bits, and
    /// the samples left out.
    snr: f64,
    worst: f32,
    left_out: usize,
}

/// Ours against a reference: the best alignment (within four units), then the numbers of
/// [`Match`]. `noisy[i]` says unit `i` of ours (1024 frames from the start of `got`) had noise.
fn compare(got: &[f32], want: &[f32], ch: usize, noisy: &[bool]) -> Match {
    let (gn, wn) = (got.len() / ch, want.len() / ch);
    let mut best = (f64::MAX, 0i64);
    for shift in -4096i64..=4096 {
        let (mut err, mut n) = (0f64, 0);
        for k in (0..wn).step_by(5) {
            let j = k as i64 + shift;
            if j >= 0 && (j as usize) < gn {
                err += (got[j as usize * ch] - want[k * ch]).abs() as f64;
                n += 1;
            }
        }
        if n > 1000 && err / (n as f64) < best.0 {
            best = (err / n as f64, shift);
        }
    }
    let shift = best.1;
    let (mut gw, mut gg, mut ww, mut dd) = (0f64, 0f64, 0f64, 0f64);
    let (mut cw, mut cd, mut worst, mut left_out) = (0f64, 0f64, 0f32, 0);
    for k in 0..wn {
        let j = k as i64 + shift;
        if j < 0 || j as usize >= gn {
            continue;
        }
        let u = j as usize / 1024;
        let clean = !noisy.get(u).copied().unwrap_or(false) && !(u > 0 && noisy.get(u - 1).copied().unwrap_or(false));
        for c in 0..ch {
            let (g, w) = (got[j as usize * ch + c].clamp(-1.0, 32767.0 / 32768.0), want[k * ch + c]);
            gw += (g * w) as f64;
            gg += (g * g) as f64;
            ww += (w * w) as f64;
            dd += ((g - w) * (g - w)) as f64;
            if clean {
                cw += (w * w) as f64;
                cd += ((g - w) * (g - w)) as f64;
                worst = worst.max((g - w).abs() * 32768.0);
            } else {
                left_out += 1;
            }
        }
    }
    let db = |s: f64, d: f64| 10.0 * (s / d.max(1e-30)).log10();
    Match { shift, corr: gw / (gg * ww).sqrt().max(1e-30), level: (gg / ww.max(1e-30)).sqrt(), snr_all: db(ww, dd), snr: db(cw, cd), worst, left_out }
}

/// An M4A decoded whole, and which of its units (1024 frames each from the start of what came
/// out; no start trim in the files compared) had noise bands.
fn decode_noting_noise(b: &[u8]) -> (m4a::Reader, Vec<f32>, Vec<bool>) {
    let mut r = m4a::Reader::open(b).unwrap();
    let (mut got, mut noisy, mut seen) = (Vec::new(), Vec::new(), 0);
    while let Some(x) = r.next(b) {
        got.extend(x.unwrap());
        let now = r.census().books[13];
        noisy.push(now > seen);
        seen = now;
    }
    (r, got, noisy)
}

/// VLC's file and VLC's decode of it, kept in tests/data: the same sound to within VLC's 16 bits
/// but for the noise each makes its own.
#[test]
fn as_vlc_decodes_it() {
    let b = data("vlc-mo44.m4a");
    let (r, got, noisy) = decode_noting_noise(&b);
    let (rr, rc, want) = wav_floats(&data("vlc-mo44.ref.wav"));
    assert_eq!((r.rate, r.channels), (rr, rc));
    let m = compare(&got, &want, rc as usize, &noisy);
    eprintln!("vlc-mo44: {} frames ours, {} VLC's, {} of {} units with noise; {m:?}", got.len(), want.len(), noisy.iter().filter(|x| **x).count(), noisy.len());
    assert!(m.corr > 0.9999 && (m.level - 1.0).abs() < 1e-3, "{m:?}");
    assert!(m.snr > 80.0 && m.worst <= 1.0, "{m:?}");
}

/// Any M4A and a 16-bit WAV of it decoded by another program (PHAI_M4A, PHAI_M4A_REF); skipped
/// when they are not given.
#[test]
fn against_a_reference_when_given() {
    let (Ok(f), Ok(r)) = (std::env::var("PHAI_M4A"), std::env::var("PHAI_M4A_REF")) else {
        eprintln!("PHAI_M4A and PHAI_M4A_REF not set: skipped");
        return;
    };
    let b = std::fs::read(&f).unwrap();
    let (rd, got, noisy) = decode_noting_noise(&b);
    let (rr, rc, want) = wav_floats(&std::fs::read(&r).unwrap());
    assert_eq!((rd.rate, rd.channels), (rr, rc));
    let m = compare(&got, &want, rc as usize, &noisy);
    eprintln!("{f}: {} Hz, {} channels, {} frames ours ({} trimmed at the start), {} the reference's, {} of {} units with noise; damaged {}; {m:?}", rd.rate, rd.channels, got.len() / rc as usize, rd.start_trim, want.len() / rc as usize, noisy.iter().filter(|x| **x).count(), noisy.len(), rd.damaged);
    assert_eq!(rd.damaged, 0);
}

/// VLC's four files: what they say, played whole without a damaged unit.
#[test]
fn vlc_files_open() {
    for (name, rate, ch, units) in [("vlc-st44.m4a", 44_100, 2, 84), ("vlc-mo48.m4a", 48_000, 1, 92), ("vlc-st48.m4a", 48_000, 2, 0), ("vlc-mo44.m4a", 44_100, 1, 0)] {
        let b = data(name);
        let mut r = m4a::Reader::open(&b).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!((r.rate, r.channels, r.guessed_config, r.fragmented, r.he_aac), (rate, ch, false, false, false), "{name}");
        if units > 0 {
            assert_eq!(r.samples, units, "{name}");
        }
        assert_eq!(r.in_file, r.samples);
        // VLC's edit list: media time 0, its duration stts's sum (which may be more than the units)
        assert!(r.total <= r.samples * 1024 && r.total + 1024 > r.samples * 1024 - 1024, "{name}: {} of {}", r.total, r.samples * 1024);
        let mut n = 0;
        while let Some(x) = r.next(&b) {
            n += x.unwrap().len();
        }
        assert_eq!((n as u64, r.damaged), (r.total * ch as u64, 0), "{name}");
        // and as the player opens it
        let mut d = stream::Decoder::open(b.clone().into()).unwrap();
        assert_eq!((d.kind, d.rate, d.channels, d.total), (stream::Kind::M4a, rate, ch, r.total), "{name}");
        assert!(d.next().unwrap().is_ok());
    }
}

// ================================================================ MP4 written here

fn bx(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    [((data.len() + 8) as u32).to_be_bytes().to_vec(), kind.to_vec(), data.to_vec()].concat()
}

fn full(kind: &[u8; 4], version: u8, flags: u32, data: &[u8]) -> Vec<u8> {
    bx(kind, &[&[version][..], &flags.to_be_bytes()[1..], data].concat())
}

fn be(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_be_bytes()).collect()
}

/// A box with a 64-bit size (size field 1).
fn bx64(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    [be(&[1]), kind.to_vec(), ((data.len() + 16) as u64).to_be_bytes().to_vec(), data.to_vec()].concat()
}

/// An esds with an ES_Descriptor around a DecoderConfigDescriptor (AAC) and the config.
fn esds(asc: &[u8]) -> Vec<u8> {
    let dsi = [&[0x05, asc.len() as u8][..], asc].concat();
    let dcd = [&[0x04, (13 + dsi.len()) as u8, 0x40, 0x15, 0, 0x18, 0][..], &be(&[128_000, 96_000]), &dsi].concat();
    let es = [&[0x03, (3 + dcd.len() + 3) as u8, 0, 1, 0][..], &dcd, &[0x06, 1, 2]].concat();
    full(b"esds", 0, 0, &es)
}

/// How a file is laid out.
#[derive(Clone, Default)]
struct Layout {
    moov_last: bool,
    co64: bool,
    /// 0: stsz; 4, 8 or 16: stz2 of that many bits.
    stz2: u8,
    /// Samples in each chunk, repeated (empty: all in one).
    chunks: Vec<u32>,
    /// An edit: (media time, duration in the movie's timescale).
    edit: Option<(i32, u32)>,
    /// An empty edit (a delay) before it.
    delay: bool,
    ilst: Vec<u8>,
    /// QuickTime's sound description version 1, the esds in a `wave` box.
    quicktime: bool,
    no_esds: bool,
    /// Every unit padded to the same size, stsz's fixed size used.
    fixed: bool,
    /// The mdat with a 64-bit size, or with size 0 (to the end; then it is last).
    mdat64: bool,
    mdat0: bool,
    /// Fragments of this many units: 1 base is the moof (tfhd flag), 2 tfhd's base offset,
    /// 3 the default size (tfhd) with units padded, 4 implicit (no flags, data offset in trun).
    frag: usize,
    frag_kind: u8,
    /// Several tracks: a video track first, a disabled sound track of another codec.
    others: bool,
    /// Units written as whole ADTS frames.
    adts: bool,
}

fn sound_entry(l: &Layout, asc: &[u8], rate: u32, ch: u16) -> Vec<u8> {
    let mut e = [vec![0u8; 6], vec![0, 1], vec![0, if l.quicktime { 1 } else { 0 }, 0, 0], vec![0; 4], ch.to_be_bytes().to_vec(), vec![0, 16, 0, 0, 0, 0], (rate << 16).to_be_bytes().to_vec()].concat();
    if l.quicktime {
        e.extend(be(&[1024, 0, 2 * ch as u32, 2]));
    }
    if !l.no_esds {
        if l.quicktime {
            e.extend(bx(b"wave", &[bx(b"frma", b"mp4a"), bx(b"mp4a", &[0; 4]), esds(asc), vec![0, 0, 0, 8, 0, 0, 0, 0]].concat()));
        } else {
            e.extend(esds(asc));
        }
    }
    bx(b"mp4a", &e)
}

fn adts_frame(asc: &[u8], au: &[u8]) -> Vec<u8> {
    let c = crate::aac::config(asc).unwrap();
    let len = au.len() + 7;
    let mut h = vec![0xFF, 0xF1, (1 << 6) | (c.rate_index << 2) | (c.channel_config >> 2), ((c.channel_config & 3) << 6) | (len >> 11) as u8, (len >> 3) as u8, ((len & 7) << 5) as u8 | 0x1F, 0xFC];
    h.extend(au);
    h
}

/// An M4A of `aus` (access units of `asc`) laid out as `l` says.
fn make(asc: &[u8], aus: &[Vec<u8>], l: &Layout) -> Vec<u8> {
    let cfg = crate::aac::config(asc).unwrap();
    let rate = cfg.rate;
    let ch = [2, 1, 2, 3, 4, 5, 6, 8][cfg.channel_config as usize];
    let mut aus: Vec<Vec<u8>> = if l.adts { aus.iter().map(|a| adts_frame(asc, a)).collect() } else { aus.to_vec() };
    if l.fixed || l.frag_kind == 3 {
        let most = aus.iter().map(|a| a.len()).max().unwrap_or(0);
        for a in &mut aus {
            a.resize(most, 0);
        }
    }
    let n = aus.len() as u32;
    let ftyp = bx(b"ftyp", b"M4A \0\0\0\0M4A mp42isom\0\0\0\0");
    let frag = l.frag > 0;
    // the chunks: how many units each
    let mut per: Vec<u32> = Vec::new();
    if !frag {
        let pattern = if l.chunks.is_empty() { vec![n.max(1)] } else { l.chunks.clone() };
        let mut left = n;
        let mut i = 0;
        while left > 0 {
            let k = pattern[i % pattern.len()].min(left);
            per.push(k);
            left -= k;
            i += 1;
        }
    }
    let moov = |chunk_at: &dyn Fn(usize) -> u64| -> Vec<u8> {
        // a fragmented file's movie says no length (its fragments do)
        let dur = if frag { 0 } else { n * 1024 };
        let mvhd = full(b"mvhd", 0, 0, &[be(&[0, 0, rate, dur, 0x10000]), vec![0; 76]].concat());
        let tkhd = full(b"tkhd", 0, 1, &[be(&[0, 0, 2, 0, n * 1024]), vec![0; 60]].concat());
        let mut trak_kids = tkhd;
        if let Some((media, dur)) = l.edit {
            let mut entries = Vec::new();
            if l.delay {
                entries.extend(be(&[500, u32::MAX, 0x10000]));
            }
            entries.extend(be(&[dur, media as u32, 0x10000]));
            trak_kids.extend(bx(b"edts", &full(b"elst", 0, 0, &[be(&[1 + l.delay as u32]), entries].concat())));
        }
        let mdhd = full(b"mdhd", 0, 0, &[be(&[0, 0, rate, dur]), vec![0x55, 0xC4, 0, 0]].concat());
        let hdlr = full(b"hdlr", 0, 0, &[be(&[0]), b"soun".to_vec(), vec![0; 12], b"Sound\0".to_vec()].concat());
        let stsd = full(b"stsd", 0, 0, &[be(&[1]), sound_entry(l, asc, rate, ch)].concat());
        let (stts, stsc, sizes, offsets);
        if frag {
            stts = full(b"stts", 0, 0, &be(&[0]));
            stsc = full(b"stsc", 0, 0, &be(&[0]));
            sizes = full(b"stsz", 0, 0, &be(&[0, 0]));
            offsets = full(b"stco", 0, 0, &be(&[0]));
        } else {
            stts = full(b"stts", 0, 0, &be(&[1, n, 1024]));
            // stsc: an entry where the units a chunk changes
            let mut e = Vec::new();
            for (i, &k) in per.iter().enumerate() {
                if i == 0 || per[i - 1] != k {
                    e.push((i as u32 + 1, k));
                }
            }
            stsc = full(b"stsc", 0, 0, &[be(&[e.len() as u32]), e.iter().flat_map(|&(f, k)| be(&[f, k, 1])).collect()].concat());
            sizes = if l.fixed {
                full(b"stsz", 0, 0, &be(&[aus[0].len() as u32, n]))
            } else if l.stz2 > 0 {
                let mut t = Vec::new();
                for (i, a) in aus.iter().enumerate() {
                    match l.stz2 {
                        16 => t.extend((a.len() as u16).to_be_bytes()),
                        8 => t.push(a.len() as u8),
                        _ if i % 2 == 0 => t.push((a.len() as u8) << 4),
                        _ => *t.last_mut().unwrap() |= a.len() as u8,
                    }
                }
                full(b"stz2", 0, 0, &[vec![0, 0, 0, l.stz2], be(&[n]), t].concat())
            } else {
                full(b"stsz", 0, 0, &[be(&[0, n]), aus.iter().flat_map(|a| be(&[a.len() as u32])).collect()].concat())
            };
            offsets = if l.co64 {
                full(b"co64", 0, 0, &[be(&[per.len() as u32]), (0..per.len()).flat_map(|i| chunk_at(i).to_be_bytes()).collect()].concat())
            } else {
                full(b"stco", 0, 0, &[be(&[per.len() as u32]), (0..per.len()).flat_map(|i| be(&[chunk_at(i) as u32])).collect()].concat())
            };
        }
        let stbl = bx(b"stbl", &[stsd, stts, stsc, sizes, offsets].concat());
        let minf = bx(b"minf", &[full(b"smhd", 0, 0, &[0; 4]), bx(b"dinf", &full(b"dref", 0, 0, &[be(&[1]), full(b"url ", 0, 1, &[])].concat())), stbl].concat());
        let mdia = bx(b"mdia", &[mdhd, hdlr, minf].concat());
        let trak = bx(b"trak", &[trak_kids, mdia].concat());
        let mut kids = mvhd;
        if l.others {
            // a video track (no samples) and a disabled ALAC track before the AAC one
            let vt = bx(b"trak", &[full(b"tkhd", 0, 1, &[be(&[0, 0, 1, 0, 0]), vec![0; 60]].concat()), bx(b"mdia", &[full(b"hdlr", 0, 0, &[be(&[0]), b"vide".to_vec(), vec![0; 12], vec![0]].concat())].concat())].concat());
            let alac = bx(b"trak", &[full(b"tkhd", 0, 0, &[be(&[0, 0, 3, 0, 0]), vec![0; 60]].concat()), bx(b"mdia", &[full(b"hdlr", 0, 0, &[be(&[0]), b"soun".to_vec(), vec![0; 12], vec![0]].concat()), bx(b"minf", &bx(b"stbl", &full(b"stsd", 0, 0, &[be(&[1]), bx(b"alac", &[vec![0; 28], full(b"alac", 0, 0, &[0; 24])].concat())].concat())))].concat())].concat());
            kids.extend(vt);
            kids.extend(alac);
        }
        kids.extend(trak);
        if frag {
            kids.extend(bx(b"mvex", &full(b"trex", 0, 0, &be(&[2, 1, 1024, 0, 0]))));
        }
        if !l.ilst.is_empty() {
            kids.extend(bx(b"udta", &full(b"meta", 0, 0, &[full(b"hdlr", 0, 0, &[be(&[0]), b"mdir".to_vec(), b"appl".to_vec(), vec![0; 9]].concat()), bx(b"ilst", &l.ilst)].concat())));
        }
        bx(b"moov", &kids)
    };
    if frag {
        let m = moov(&|_| 0);
        let mut f = [ftyp, m].concat();
        for (fi, group) in aus.chunks(l.frag).enumerate() {
            let count = group.len() as u32;
            let sizes: Vec<u8> = group.iter().flat_map(|a| be(&[a.len() as u32])).collect();
            let tfdt = full(b"tfdt", 1, 0, &((fi * l.frag * 1024) as u64).to_be_bytes());
            let mfhd = full(b"mfhd", 0, 0, &be(&[fi as u32 + 1]));
            // the moof's length does not hang on the offsets written in it
            let build = |data_at: u64, moof_at: u64| -> Vec<u8> {
                let (tfhd, trun) = match l.frag_kind {
                    1 => (full(b"tfhd", 0, 0x20000, &be(&[2])), full(b"trun", 0, 0x201, &[be(&[count, (data_at - moof_at) as u32]), sizes.clone()].concat())),
                    2 => (full(b"tfhd", 0, 0x1, &[be(&[2]), data_at.to_be_bytes().to_vec()].concat()), full(b"trun", 0, 0x200, &[be(&[count]), sizes.clone()].concat())),
                    3 => (full(b"tfhd", 0, 0x20010, &be(&[2, group[0].len() as u32])), full(b"trun", 0, 0x1, &be(&[count, (data_at - moof_at) as u32]))),
                    _ => (full(b"tfhd", 0, 0, &be(&[2])), full(b"trun", 0, 0x301, &[be(&[count, (data_at - moof_at) as u32]), group.iter().flat_map(|a| be(&[1024, a.len() as u32])).collect()].concat())),
                };
                bx(b"moof", &[mfhd.clone(), bx(b"traf", &[tfhd, tfdt.clone(), trun].concat())].concat())
            };
            let moof_at = f.len() as u64;
            let len = build(0, 0).len() as u64;
            let moof = build(moof_at + len + 8, moof_at);
            assert_eq!(moof.len() as u64, len);
            f.extend(moof);
            f.extend(bx(b"mdat", &group.concat()));
        }
        return f;
    }
    let body: Vec<u8> = aus.concat();
    let mdat_head = if l.mdat64 { 16 } else { 8 };
    let mdat = if l.mdat64 {
        bx64(b"mdat", &body)
    } else if l.mdat0 {
        [be(&[0]), b"mdat".to_vec(), body.clone()].concat()
    } else {
        bx(b"mdat", &body)
    };
    // where each chunk starts, the data at `data`
    let starts = |data: u64| -> Vec<u64> {
        let mut v = Vec::new();
        let mut at = data;
        let mut i = 0;
        for &k in &per {
            v.push(at);
            for _ in 0..k {
                at += aus[i].len() as u64;
                i += 1;
            }
        }
        v
    };
    if l.moov_last && !l.mdat0 {
        let s = starts(ftyp.len() as u64 + mdat_head);
        let m = moov(&|i| s[i]);
        [ftyp, mdat, m].concat()
    } else {
        let len = moov(&|_| 0).len() as u64;
        let s = starts(ftyp.len() as u64 + len + mdat_head);
        let m = moov(&|i| s[i]);
        [ftyp, m, mdat].concat()
    }
}

/// The config and access units of an M4A, read with the reader under test (its layout is VLC's;
/// that this reading is right is what `as_vlc_decodes_it` shows).
fn units_of(b: &[u8]) -> (Vec<u8>, Vec<Vec<u8>>) {
    let moov = mp4::top(b, b"moov", 100).unwrap();
    let m = mp4::movie(b, moov);
    let t = m.tracks.iter().find(|t| &t.handler == b"soun").unwrap();
    let e = t.entry.unwrap();
    let asc = mp4::esds(b, &mp4::esds_box(b, &e).unwrap()).unwrap().config;
    let ix = mp4::Index::of(b, t, &m);
    let mut out = Vec::new();
    let mut a = ix.at(b, 0);
    while let Some(x) = a {
        out.push(x.bytes(b).unwrap().to_vec());
        a = ix.after(b, x);
    }
    (asc, out)
}

fn all(b: &[u8]) -> (m4a::Reader, Vec<f32>) {
    let mut r = m4a::Reader::open(b).unwrap();
    let mut v = Vec::new();
    while let Some(x) = r.next(b) {
        v.extend(x.unwrap());
    }
    (r, v)
}

/// The same units in every layout decode to the very same samples.
#[test]
fn every_layout_the_same_sound() {
    for name in ["vlc-st44.m4a", "vlc-mo48.m4a"] {
        let orig = data(name);
        let (asc, aus) = units_of(&orig);
        let (r0, want) = all(&orig);
        assert_eq!(aus.len() as u64, r0.samples);
        let lay = |f: &dyn Fn(&mut Layout)| {
            let mut l = Layout::default();
            f(&mut l);
            l
        };
        let cases: Vec<(&str, Layout)> = vec![
            ("plain", lay(&|_| {})),
            ("moov after mdat", lay(&|l| l.moov_last = true)),
            ("co64", lay(&|l| l.co64 = true)),
            ("stz2 16", lay(&|l| l.stz2 = 16)),
            ("chunks 1", lay(&|l| l.chunks = vec![1])),
            ("chunks 3 3 5 1 7", lay(&|l| l.chunks = vec![3, 3, 5, 1, 7])),
            ("chunks, moov last, co64", lay(&|l| (l.chunks, l.moov_last, l.co64) = (vec![2, 9], true, true))),
            ("fixed size", lay(&|l| l.fixed = true)),
            ("mdat 64-bit", lay(&|l| l.mdat64 = true)),
            ("mdat to the end", lay(&|l| l.mdat0 = true)),
            ("QuickTime v1 + wave", lay(&|l| l.quicktime = true)),
            ("no esds (guessed)", lay(&|l| l.no_esds = true)),
            ("other tracks first", lay(&|l| l.others = true)),
            ("ADTS in samples", lay(&|l| l.adts = true)),
            ("fragments, base moof", lay(&|l| (l.frag, l.frag_kind) = (10, 1))),
            ("fragments, base offset", lay(&|l| (l.frag, l.frag_kind) = (7, 2))),
            ("fragments, default size", lay(&|l| (l.frag, l.frag_kind) = (16, 3))),
            ("fragments, implicit", lay(&|l| (l.frag, l.frag_kind) = (1, 4))),
        ];
        // units padded with zeros decode the same but for their noise (PNS's generator is seeded
        // from the unit's bytes): compared with the padded units in the plain layout
        let most = aus.iter().map(|a| a.len()).max().unwrap();
        let padded: Vec<Vec<u8>> = aus.iter().map(|a| [a.clone(), vec![0; most - a.len()]].concat()).collect();
        let (_, want_padded) = all(&make(&asc, &padded, &Layout::default()));
        for (what, l) in &cases {
            let f = make(&asc, &aus, l);
            let (r, got) = all(&f);
            let want = if l.fixed || l.frag_kind == 3 { &want_padded } else { &want };
            assert_eq!((r.rate, r.channels, r.samples, r.damaged), (r0.rate, r0.channels, r0.samples, 0), "{name} {what}");
            assert_eq!(r.fragmented, l.frag > 0, "{name} {what}");
            assert_eq!(r.guessed_config, l.no_esds, "{name} {what}");
            assert!(got == *want, "{name} {what}: other samples");
            assert_eq!(stream::kind(&f), Some(stream::Kind::M4a), "{name} {what}");
        }
    }
}

/// An edit list (one edit at rate 1, after an empty one or not) trims the start and the end;
/// iTunSMPB does when there is no edit; other edit lists are not followed.
#[test]
fn gapless_by_edit_list_and_itunsmpb() {
    let orig = data("vlc-st44.m4a");
    let (asc, aus) = units_of(&orig);
    let (_, whole) = all(&orig);
    let ch = 2;
    let base = Layout::default();
    for (media, dur, delay) in [(2112, 44_100, false), (1024, 80_000, true), (0, 5000, false), (500, 999_999, false)] {
        let f = make(&asc, &aus, &Layout { edit: Some((media, dur)), delay, ..base.clone() });
        let (r, got) = all(&f);
        let len = (dur as usize).min(aus.len() * 1024 - media as usize);
        assert_eq!((r.start_trim, r.total), (media as u64, len as u64), "{media} {dur}");
        assert!(got[..] == whole[media as usize * ch..(media as usize + len) * ch], "{media} {dur}");
    }
    // iTunSMPB: priming 0x840 (2112), length 0x10000
    let smpb = b" 00000000 00000840 0000012C 0000000000010000 00000000 00000000";
    let free = bx(b"----", &[full(b"mean", 0, 0, b"com.apple.iTunes"), full(b"name", 0, 0, b"iTunSMPB"), bx(b"data", &[be(&[1, 0]), smpb.to_vec()].concat())].concat());
    let f = make(&asc, &aus, &Layout { ilst: free.clone(), ..base.clone() });
    let (r, got) = all(&f);
    assert_eq!((r.start_trim, r.total), (2112, 0x10000));
    assert!(got[..] == whole[2112 * ch..(2112 + 0x10000) * ch]);
    // an edit list that trims nothing at the start leaves it to iTunSMPB
    let f = make(&asc, &aus, &Layout { ilst: free, edit: Some((0, 86_016)), ..base.clone() });
    assert_eq!(m4a::Reader::open(&f).unwrap().start_trim, 2112);
    // seeking with a trim: what the whole gives at that place
    let f = make(&asc, &aus, &Layout { edit: Some((2112, 60_000)), ..base.clone() });
    let mut r = m4a::Reader::open(&f).unwrap();
    for want in [0u64, 1, 1023, 1024, 30_000, 59_999] {
        assert_eq!(r.seek(&f, want), want);
        let first = r.next(&f).unwrap().unwrap();
        let from = (2112 + want as usize) * ch;
        assert!(first[..] == whole[from..from + first.len()], "{want}");
    }
    assert_eq!(r.seek(&f, 60_000), 60_000);
    assert!(r.next(&f).is_none(), "the end");
}

/// A jump to any frame gives what decoding from the start gives there, in plain and
/// fragmented files; past the end, the end.
#[test]
fn seeking_is_exact() {
    let orig = data("vlc-st44.m4a");
    let (asc, aus) = units_of(&orig);
    for l in [Layout::default(), Layout { frag: 5, frag_kind: 1, ..Layout::default() }, Layout { chunks: vec![4, 1], moov_last: true, ..Layout::default() }] {
        let f = make(&asc, &aus, &l);
        let (mut r, whole) = all(&f);
        let ch = r.channels as usize;
        for want in [0u64, 1, 1000, 1024, 1025, 40_000, r.total / 2, r.total - 1] {
            assert_eq!(r.seek(&f, want), want);
            let mut got = Vec::new();
            while got.len() < 3000 * ch {
                match r.next(&f) {
                    Some(x) => got.extend(x.unwrap()),
                    None => break,
                }
            }
            let from = want as usize * ch;
            let n = got.len().min(whole.len() - from);
            assert!(n > 0 && got[..n] == whole[from..from + n], "{want}");
        }
        assert_eq!(r.seek(&f, r.total + 5), r.total);
        assert!(r.next(&f).is_none());
        assert_eq!(r.seek(&f, 0), 0);
        assert!(r.next(&f).unwrap().unwrap()[..] == whole[..1024 * ch]);
        // through the player's stream too
        let mut d = stream::Decoder::open(f.clone().into()).unwrap();
        assert_eq!(d.seek(5000), 5000);
        let first = d.next().unwrap().unwrap();
        assert!(first[..] == whole[5000 * ch..5000 * ch + first.len()]);
    }
}

// ================================================================ the odd cases, by hand

/// A silent mono access unit at 44.1 kHz (an SCE with nothing in it, END), and its config.
const SILENT: [u8; 4] = [0x00, 0xC8, 0x00, 0x07];
const MONO44: [u8; 2] = [0x12, 0x08];

fn silent_file(n: usize, l: &Layout) -> Vec<u8> {
    make(&MONO44, &vec![SILENT.to_vec(); n], l)
}

/// stz2 at 4 and 8 bits, with units of a few bytes; units padded to 4 bits' most.
#[test]
fn stz2_small_fields() {
    let aus: Vec<Vec<u8>> = (0..9).map(|i| [SILENT.to_vec(), vec![0; i % 3]].concat()).collect();
    for bits in [4, 8, 16] {
        let f = make(&MONO44, &aus, &Layout { stz2: bits, chunks: vec![2], ..Layout::default() });
        let (r, got) = all(&f);
        assert_eq!((r.samples, r.damaged, got.len()), (9, 0, 9 * 1024), "{bits}");
        assert!(got.iter().all(|&x| x == 0.0));
    }
}

/// The box sizes 14496-12 4.2 allows (0 to the end, 1 for 64 bits) at the top and inside;
/// sizes that do not fit their parent; a size smaller than its header.
#[test]
fn box_sizes() {
    let b = [bx(b"free", b"abc"), [be(&[1]), b"skip".to_vec(), 24u64.to_be_bytes().to_vec(), vec![7; 8]].concat(), [be(&[0]), b"mdat".to_vec(), vec![1; 5]].concat()].concat();
    let k: Vec<([u8; 4], usize, usize)> = mp4::boxes(&b, 0, b.len()).map(|x| (x.kind, x.data, x.end)).collect();
    assert_eq!(k, vec![(*b"free", 8, 11), (*b"skip", 27, 35), (*b"mdat", 43, 48)]);
    // a child longer than its parent: cut to it, and the last read in it
    let p = bx(b"moov", &[bx(b"aaaa", b"1"), [be(&[500]), b"bbbb".to_vec(), vec![2; 4]].concat(), bx(b"cccc", b"3")].concat());
    let moov = mp4::boxes(&p, 0, p.len()).next().unwrap();
    let kids: Vec<Bx> = moov.children(&p, 0).collect();
    assert_eq!(kids.len(), 2);
    assert_eq!((kids[1].kind, kids[1].end), (*b"bbbb", p.len()));
    // a size of 4 (less than a header): nothing more at that level
    let q = [bx(b"aaaa", b""), be(&[4]), b"bbbb".to_vec(), bx(b"cccc", b"")].concat();
    assert_eq!(mp4::boxes(&q, 0, q.len()).count(), 1);
    // a 64-bit size cut off by the end
    let r = [be(&[1]), b"mdat".to_vec(), vec![0; 4]].concat();
    assert_eq!(mp4::boxes(&r, 0, r.len()).count(), 0);
    // a 64-bit size larger than the file: cut to the file
    let s = [be(&[1]), b"mdat".to_vec(), u64::MAX.to_be_bytes().to_vec(), vec![0; 4]].concat();
    assert_eq!(mp4::boxes(&s, 0, s.len()).next().map(|x| (x.data, x.end)), Some((16, 20)));
    // a whole file whose stbl claims more than its trak holds: no panic, an error or less
    let f = silent_file(20, &Layout::default());
    let at = f.windows(4).position(|w| w == b"stbl").unwrap() - 4;
    let mut g = f.clone();
    g[at..at + 4].copy_from_slice(&0x7FFF_FFFFu32.to_be_bytes());
    let _ = m4a::Reader::open(&g).map(|mut r| while r.next(&g).is_some() {});
}

/// A header that claims four billion samples (stsz's count with a fixed size of 1; stsc's
/// samples a chunk; a trun's count; stts and elst) allocates nothing of it and plays only what
/// the file holds.
#[test]
fn huge_counts_claimed() {
    let f = silent_file(10, &Layout { fixed: true, ..Layout::default() });
    let pos = |g: &[u8], k: &[u8]| g.windows(4).position(|w| w == k).unwrap() + 4;
    // stsz: fixed size 4 (each unit 4 bytes), count past belief
    let mut g = f.clone();
    let s = pos(&g, b"stsz");
    g[s + 8..s + 12].copy_from_slice(&u32::MAX.to_be_bytes());
    let (r, got) = all(&g);
    assert_eq!((r.samples, got.len()), (10, 10 * 1024), "the chunks hold ten");
    // stsc: four billion a chunk, stsz too: no more than the file's bytes
    let s2 = pos(&g, b"stsc");
    g[s2 + 12..s2 + 16].copy_from_slice(&u32::MAX.to_be_bytes());
    let r = m4a::Reader::open(&g).unwrap();
    assert!(r.samples <= g.len() as u64 / 4 + 1, "{}", r.samples);
    assert_eq!(r.in_file, 10, "up to the end of the file (the mdat is last, 40 bytes)");
    let mut r = r;
    let mut n = 0;
    while r.next(&g).is_some() {
        n += 1;
        assert!(n <= g.len());
    }
    // stts's and the edit list's counts: not believed
    let mut h = silent_file(10, &Layout { edit: Some((0, u32::MAX)), ..Layout::default() });
    let s3 = pos(&h, b"stts");
    h[s3 + 4..s3 + 8].copy_from_slice(&u32::MAX.to_be_bytes());
    let s4 = pos(&h, b"elst");
    h[s4 + 4..s4 + 8].copy_from_slice(&u32::MAX.to_be_bytes());
    let (r, got) = all(&h);
    assert_eq!((r.total, got.len()), (10 * 1024, 10 * 1024));
    // a trun claiming four billion units of the default size
    let mut k = silent_file(6, &Layout { frag: 3, frag_kind: 3, ..Layout::default() });
    let s5 = pos(&k, b"trun");
    k[s5 + 4..s5 + 8].copy_from_slice(&u32::MAX.to_be_bytes());
    let r = m4a::Reader::open(&k).unwrap();
    assert!(r.samples <= k.len() as u64, "{}", r.samples);
    assert!(r.in_file * 4 <= k.len() as u64, "{}", r.in_file);
}

/// No samples; a sound track with no tables; fragments with no moov; a moov with no sound; ALAC
/// and video only: each an error that says so, never a panic.
#[test]
fn files_without_sound_say_why() {
    let none = silent_file(0, &Layout::default());
    assert!(matches!(m4a::Reader::open(&none), Err(Error::Bad(_))));
    let frag_none = silent_file(0, &Layout { frag: 2, frag_kind: 1, ..Layout::default() });
    assert_eq!(m4a::Reader::open(&frag_none).err(), Some(Error::Bad("MP4: fragmented, and no fragment of its sound found")));
    // fragments alone (a DASH segment without its init)
    let f = silent_file(4, &Layout { frag: 2, frag_kind: 1, ..Layout::default() });
    let moof = f.windows(4).position(|w| w == b"moof").unwrap() - 4;
    let seg = [bx(b"styp", b"msdh\0\0\0\0msdh"), f[moof..].to_vec()].concat();
    assert_eq!(m4a::Reader::open(&seg).err(), Some(Error::Bad("MP4: fragments without their moov (a piece of a stream)")));
    // ALAC only: an ALAC track enabled, no AAC
    let alac = [bx(b"ftyp", b"M4A \0\0\0\0"), bx(b"moov", &bx(b"trak", &[full(b"tkhd", 0, 1, &[be(&[0, 0, 1, 0, 0]), vec![0; 60]].concat()), bx(b"mdia", &[full(b"hdlr", 0, 0, &[be(&[0]), b"soun".to_vec(), vec![0; 12]].concat()), bx(b"minf", &bx(b"stbl", &full(b"stsd", 0, 0, &[be(&[1]), bx(b"alac", &[0; 36])].concat())))].concat())].concat()))].concat();
    assert_eq!(m4a::Reader::open(&alac).err(), Some(Error::Unsupported("MP4: its sound is ALAC (Apple Lossless), not read yet")));
    assert!(m4a::head(&alac[alac.windows(4).position(|w| w == b"moov").unwrap() - 4..], None).unwrap().unplayable.is_some());
    // a video alone
    let video = [bx(b"ftyp", b"isom\0\0\0\0"), bx(b"moov", &bx(b"trak", &bx(b"mdia", &full(b"hdlr", 0, 0, &[be(&[0]), b"vide".to_vec(), vec![0; 12]].concat()))))].concat();
    assert_eq!(m4a::Reader::open(&video).err(), Some(Error::Unsupported("MP4: a video without sound")));
    // no moov at all (an mdat that never got its movie)
    let cut = [bx(b"ftyp", b"M4A \0\0\0\0"), bx(b"mdat", &[1; 100])].concat();
    assert!(m4a::Reader::open(&cut).is_err());
    assert!(stream::Decoder::open(cut.into()).is_err());
    // an esds with MP3 in it
    let mut mp3 = silent_file(3, &Layout::default());
    let e = mp3.windows(4).position(|w| w == b"esds").unwrap() + 4;
    let oti = e + 4 + 2 + 3 + 2;
    assert_eq!(mp3[oti], 0x40);
    mp3[oti] = 0x6B;
    assert_eq!(m4a::Reader::open(&mp3).err(), Some(Error::Unsupported("MP4: its sound is MP3, not read from MP4 yet")));
    // an esds whose config is not AAC-LC (SSR, object type 3): the config's own error
    let mut ssr = silent_file(3, &Layout::default());
    let c = ssr.windows(2).position(|w| w == [0x05, 2]).unwrap() + 2;
    ssr[c] = 0x1A;
    assert!(matches!(m4a::Reader::open(&ssr), Err(Error::Bad(w)) if w.contains("not AAC-LC")));
}

/// A cut file: every cut through the movie and the first units gives an error or less sound,
/// never a panic; a cut in the mdat ends the song where the units end.
#[test]
fn cut_files() {
    let orig = data("vlc-mo44.m4a");
    let moov = mp4::top(&orig, b"moov", 10).unwrap();
    let mdat = mp4::top(&orig, b"mdat", 10).unwrap();
    for cut in (0..mdat.data + 600).chain((mdat.data + 600..orig.len()).step_by(211)) {
        let f = &orig[..cut];
        if let Ok(mut r) = m4a::Reader::open(f) {
            assert!(cut > moov.end, "{cut}: opened without a whole moov");
            let mut n = 0;
            while let Some(x) = r.next(f) {
                n += x.unwrap().len();
            }
            assert_eq!(n as u64, r.total);
            assert!(r.in_file * 1024 >= r.total);
            r.seek(f, r.total / 2);
        }
    }
    // the moov at the end, cut: no movie
    let (asc, aus) = units_of(&orig);
    let last = make(&asc, &aus, &Layout { moov_last: true, ..Layout::default() });
    for cut in [last.len() - 1, last.len() - 100, 30] {
        let _ = m4a::Reader::open(&last[..cut]);
    }
}

/// Every byte of a small file's movie changed (one at a time), and random bytes: never a panic,
/// and what is read is inside the file.
#[test]
fn changed_bytes_never_panic() {
    let f = silent_file(12, &Layout { chunks: vec![5], edit: Some((100, 9000)), ..Layout::default() });
    let ff = silent_file(12, &Layout { frag: 4, frag_kind: 4, ..Layout::default() });
    for f in [f, ff] {
        for i in 0..f.len() {
            for x in [0xFF, 0x80, 0x01] {
                let mut g = f.clone();
                g[i] ^= x;
                if let Ok(mut r) = m4a::Reader::open(&g) {
                    let mut n = 0;
                    while let Some(_b) = r.next(&g) {
                        n += 1;
                        assert!(n <= g.len() + 64, "byte {i}: no end");
                    }
                    for to in [0, r.total / 2, u64::MAX] {
                        r.seek(&g, to);
                        let _ = r.next(&g);
                    }
                }
                let _ = stream::kind(&g);
                if let Some(m) = mp4::top(&g, b"moov", 10) {
                    let _ = m4a::head(&g[m.at..m.end], None);
                    let _ = mp4::items(&g, &m);
                }
            }
        }
    }
    let mut seed = 7u64;
    for n in [0usize, 7, 8, 16, 64, 300] {
        for _ in 0..200 {
            let mut g: Vec<u8> = (0..n)
                .map(|_| {
                    seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    (seed >> 33) as u8
                })
                .collect();
            if g.len() >= 8 {
                g[4..8].copy_from_slice(b"moov");
            }
            let _ = m4a::Reader::open(&g);
            let _ = m4a::head(&g, None);
        }
    }
}

/// iTunes-style tags and QuickTime's text atoms read as items; the head a library wants.
#[test]
fn tags_and_head() {
    let item = |k: &[u8; 4], kind: u32, v: &[u8]| bx(k, &bx(b"data", &[be(&[kind, 0]), v.to_vec()].concat()));
    let ilst = [
        item(b"\xA9nam", 1, "ฝนตก".as_bytes()),
        item(b"\xA9ART", 1, b"Wong Phai"),
        item(b"trkn", 0, &[0, 0, 0, 3, 0, 12, 0, 0]),
        item(b"covr", 13, &[0xFF, 0xD8, 0xFF, 0xE0]),
        bx(b"----", &[full(b"mean", 0, 0, b"com.apple.iTunes"), full(b"name", 0, 0, b"replaygain_track_gain"), bx(b"data", &[be(&[1, 0]), b"-6.5 dB".to_vec()].concat())].concat()),
    ]
    .concat();
    let f = silent_file(43, &Layout { ilst, ..Layout::default() });
    let moov = mp4::top(&f, b"moov", 10).unwrap();
    let items = mp4::items(&f, &moov);
    let got: Vec<(String, u32, Vec<u8>)> = items.iter().map(|i| (format!("{}{}", String::from_utf8_lossy(&i.key[1..]), i.name), i.kind, f[i.value.clone()].to_vec())).collect();
    assert_eq!(got[0], ("nam".into(), 1, "ฝนตก".as_bytes().to_vec()));
    assert_eq!(got[1].2, b"Wong Phai");
    assert_eq!(got[2].2, [0, 0, 0, 3, 0, 12, 0, 0]);
    assert_eq!((got[3].1, got[3].2.len()), (13, 4));
    assert_eq!(got[4].0, "---com.apple.iTunes:replaygain_track_gain");
    let h = m4a::head(&f[moov.at..moov.end], None).unwrap();
    assert_eq!((h.rate, h.channels, &h.codec, h.unplayable.is_none()), (44_100, 1, b"mp4a", true));
    assert!((h.seconds - 43.0 * 1024.0 / 44_100.0).abs() < 1e-6, "{}", h.seconds);
    // VLC's own udta: QuickTime text atoms (©enc)
    let v = data("vlc-mo44.m4a");
    let m = mp4::top(&v, b"moov", 10).unwrap();
    let it = mp4::items(&v, &m);
    let enc = it.iter().find(|i| &i.key == b"\xA9enc").expect("©enc");
    assert_eq!(&v[enc.value.clone()], b"vlc 3.0.23 stream output");
    let h = m4a::head(&v[m.at..m.end], None).unwrap();
    assert_eq!((h.rate, h.channels), (44_100, 1));
    // its edit list's duration: 42003 at 44.1 kHz
    assert!((h.seconds - 42_003.0 / 44_100.0).abs() < 1e-6, "{}", h.seconds);
    // a fragmented file's length: mehd absent, so its sidx
    let fr = silent_file(8, &Layout { frag: 4, frag_kind: 1, ..Layout::default() });
    let m = mp4::top(&fr, b"moov", 10).unwrap();
    let sidx = full(b"sidx", 0, 0, &[be(&[1, 44_100, 0, 0]), vec![0, 0, 0, 2], be(&[100, 4096, 0x9000_0000, 100, 4096, 0x9000_0000])].concat());
    let h = m4a::head(&fr[m.at..m.end], Some(&sidx)).unwrap();
    assert!((h.seconds - 8192.0 / 44_100.0).abs() < 1e-6, "{}", h.seconds);
}
