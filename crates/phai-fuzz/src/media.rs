//! The sound and video readers written 2026-12-11 (MP3/MP2/MP1, AAC in ADTS and as raw access
//! units, WAV, AAC in MP4, the stream that plays any of them, VP9), each driven as a player drives it: opened,
//! read to the end, then sought; and Opus (added 2026-12-12), as raw packets and in Ogg.
//!
//! The seeds are made here, by the formats' own rules (no file downloaded): frames of silence and
//! frames of random bits behind right headers, so the mutations start past the headers.

use phai_fuzz::mutate::Rng;
use phai_fuzz::Target;
use std::sync::Arc;

/// The most samples one input is decoded to: past it the input is left (a small file can rightly
/// hold minutes of silence; the reader is not stuck, only slow to check).
const SAMPLES_MOST: usize = 8 << 20;

fn random(seed: u64, n: usize) -> Vec<u8> {
    let mut r = Rng::new(seed);
    (0..n).map(|_| r.next() as u8).collect()
}

/// Bits written most significant first.
#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    n: usize,
}

impl Bits {
    fn put(&mut self, v: u32, n: u32) {
        for i in (0..n).rev() {
            if self.n.is_multiple_of(8) {
                self.out.push(0);
            }
            if (v >> i) & 1 == 1 {
                let last = self.out.len() - 1;
                self.out[last] |= 0x80 >> (self.n % 8);
            }
            self.n += 1;
        }
    }

    fn bytes(self) -> Vec<u8> {
        self.out
    }
}

/// A reader read to its end, then sought: the end must come (a block of sound takes at least a
/// byte of the file; more blocks than bytes is a reader that does not move on).
macro_rules! play {
    ($r:expr, $b:expr, $next:expr, $seek:expr) => {{
        let b: &[u8] = $b;
        let mut r = $r;
        let total = r.total;
        let (mut blocks, mut samples) = (0usize, 0usize);
        while let Some(x) = $next(&mut r, b) {
            blocks += 1;
            if let Ok(v) = x {
                samples += v.len();
            }
            assert!(blocks <= b.len() + 64, "no end: {blocks} blocks from {} bytes", b.len());
            if samples > SAMPLES_MOST {
                break;
            }
        }
        for to in [0, total / 2, total.saturating_sub(1), total.saturating_add(4096), u64::MAX, 1152 * 3 + 7] {
            $seek(&mut r, b, to);
            for _ in 0..2 {
                if $next(&mut r, b).is_none() {
                    break;
                }
            }
        }
    }};
}

// ------------------------------------------------------------ MPEG audio

/// `n` frames with header `head`, each body filled by `fill` (frame number, body).
fn mpeg_frames(head: [u8; 4], n: usize, fill: &mut dyn FnMut(usize, &mut [u8])) -> Vec<u8> {
    let h = phai_audio::mpeg::header(&head, 0).expect("a frame header");
    let len = h.len().unwrap_or(300);
    let mut out = Vec::new();
    for k in 0..n {
        let mut f = vec![0u8; len];
        f[..4].copy_from_slice(&head);
        fill(k, &mut f[4..]);
        out.extend(f);
    }
    out
}

fn silent(_: usize, _: &mut [u8]) {}

fn noisy(seed: u64) -> impl FnMut(usize, &mut [u8]) {
    move |k, f| f.copy_from_slice(&random(seed ^ k as u64, f.len()))
}

/// A Xing (or Info) frame with LAME's tag, MPEG-1 Layer III stereo (side information 32 bytes).
fn xing_frame(head: [u8; 4], tag: &[u8; 4], frames: u32, bytes: u32) -> Vec<u8> {
    let len = phai_audio::mpeg::header(&head, 0).and_then(|h| h.len()).unwrap_or(417);
    let mut x = head.to_vec();
    x.resize(4 + 32, 0);
    x.extend(tag);
    x.extend(15u32.to_be_bytes());
    x.extend(frames.to_be_bytes());
    x.extend(bytes.to_be_bytes());
    x.extend((0..100u32).map(|i| (i * 255 / 99) as u8));
    x.extend(50u32.to_be_bytes());
    let mut lame = b"LAME3.100".to_vec();
    lame.resize(21, 0);
    let (d, p) = (576u32, 1000u32);
    lame.extend([(d >> 4) as u8, ((d & 15) << 4 | p >> 8) as u8, p as u8]);
    x.extend(lame);
    x.resize(len, 0);
    x
}

/// A VBRI frame (Fraunhofer's), 36 bytes in: a table of `entries` 2-byte entries.
fn vbri_frame(head: [u8; 4], frames: u32, bytes: u32, entries: u16) -> Vec<u8> {
    let len = phai_audio::mpeg::header(&head, 0).and_then(|h| h.len()).unwrap_or(417);
    let mut x = head.to_vec();
    x.resize(36, 0);
    x.extend(b"VBRI");
    x.extend(1u16.to_be_bytes());
    x.extend(1105u16.to_be_bytes());
    x.extend(75u16.to_be_bytes());
    x.extend(bytes.to_be_bytes());
    x.extend(frames.to_be_bytes());
    x.extend(entries.to_be_bytes());
    x.extend(1u16.to_be_bytes());
    x.extend(2u16.to_be_bytes());
    x.extend(2u16.to_be_bytes());
    for _ in 0..entries {
        x.extend(((bytes / entries.max(1) as u32) as u16).to_be_bytes());
    }
    x.resize(len.max(x.len()), 0);
    x
}

fn id3v2(body: usize) -> Vec<u8> {
    let mut t = b"ID3\x04\x00\x00".to_vec();
    let s = body as u32 + 21;
    t.extend([(s >> 21) as u8 & 0x7f, (s >> 14) as u8 & 0x7f, (s >> 7) as u8 & 0x7f, s as u8 & 0x7f]);
    t.extend(b"TIT2");
    let len = body as u32 + 1;
    t.extend([(len >> 21) as u8 & 0x7f, (len >> 14) as u8 & 0x7f, (len >> 7) as u8 & 0x7f, len as u8 & 0x7f]);
    t.extend([0, 0, 3]);
    t.extend(std::iter::repeat_n(b'a', body));
    t.extend([0u8; 10]);
    t
}

fn id3v1() -> Vec<u8> {
    let mut t = b"TAG".to_vec();
    t.extend(b"title");
    t.resize(128, 0);
    t
}

fn ape_footer(size: u32) -> Vec<u8> {
    let mut t = b"APETAGEX".to_vec();
    t.extend(2000u32.to_le_bytes());
    t.extend(size.to_le_bytes());
    t.extend(0u32.to_le_bytes());
    t.extend(0u32.to_le_bytes());
    t.extend([0u8; 8]);
    t
}

/// MPEG audio of every kind read: layers I to III, MPEG-1, 2 and 2.5, mono and stereo, a CRC,
/// free format, Xing, Info with LAME's tag, VBRI, tags at both ends.
pub fn mpeg_seeds() -> Vec<Vec<u8>> {
    let l3 = [0xFF, 0xFB, 0x90, 0x00];
    vec![
        mpeg_frames(l3, 6, &mut silent),
        mpeg_frames([0xFF, 0xFB, 0x54, 0xC0], 5, &mut noisy(1)),
        mpeg_frames([0xFF, 0xFB, 0x92, 0x60], 5, &mut noisy(2)),
        mpeg_frames([0xFF, 0xF3, 0x48, 0x64], 6, &mut noisy(3)),
        mpeg_frames([0xFF, 0xE3, 0x38, 0xC4], 6, &mut noisy(4)),
        mpeg_frames([0xFF, 0xFA, 0x90, 0x00], 4, &mut noisy(5)),
        mpeg_frames([0xFF, 0xFD, 0xA4, 0x00], 4, &mut silent),
        mpeg_frames([0xFF, 0xFD, 0xA4, 0x00], 4, &mut noisy(6)),
        mpeg_frames([0xFF, 0xF5, 0x84, 0xC0], 4, &mut noisy(7)),
        mpeg_frames([0xFF, 0xFF, 0x90, 0x00], 4, &mut noisy(8)),
        mpeg_frames([0xFF, 0xFF, 0x90, 0x00], 4, &mut silent),
        mpeg_frames([0xFF, 0xFB, 0x00, 0x00], 5, &mut silent),
        [xing_frame(l3, b"Xing", 6, 6 * 417), mpeg_frames(l3, 6, &mut noisy(9))].concat(),
        [xing_frame(l3, b"Info", 4, 4 * 417), mpeg_frames(l3, 4, &mut silent)].concat(),
        [vbri_frame(l3, 6, 6 * 417, 3), mpeg_frames(l3, 6, &mut noisy(10))].concat(),
        [id3v2(40), mpeg_frames(l3, 4, &mut noisy(11)), ape_footer(32), id3v1()].concat(),
        [b"junk junk ".to_vec(), mpeg_frames(l3, 2, &mut silent), b"xx".to_vec(), mpeg_frames(l3, 3, &mut silent)].concat(),
    ]
}

fn run_mpeg(b: &[u8]) {
    let (s, e) = phai_audio::mpeg::audio_span(b);
    let _ = phai_audio::mpeg::id3v2_end(b);
    let _ = phai_audio::mpeg::is_mpeg(b);
    if let Some(h) = phai_audio::mpeg::head(&b[s..e], (e - s) as u64) {
        let _ = phai_audio::mpeg::info_frame(&b[s..e], h.at, &h.header);
    }
    if let Ok(r) = phai_audio::mpeg::Reader::open(b) {
        play!(r, b, |r: &mut phai_audio::mpeg::Reader, b| r.next(b), |r: &mut phai_audio::mpeg::Reader, b, to| r.seek(b, to));
    }
}

// ------------------------------------------------------------ AAC

/// One raw data block: `elements` of (id, has a second channel), each with max_sfb 0 (silence) or
/// with `long` false eight short windows, then END.
fn raw_block(elements: &[u8], short: bool, gain: u32) -> Vec<u8> {
    let mut w = Bits::default();
    let ics_info = |w: &mut Bits| {
        w.put(0, 1); // ics_reserved_bit
        if short {
            w.put(2, 2); // EIGHT_SHORT_SEQUENCE
            w.put(0, 1);
            w.put(0, 4); // max_sfb
            w.put(0b1011011, 7); // scale_factor_grouping
        } else {
            w.put(0, 2);
            w.put(0, 1);
            w.put(0, 6);
            w.put(0, 1); // predictor_data_present
        }
    };
    let ics = |w: &mut Bits, with_info: bool| {
        w.put(gain, 8);
        if with_info {
            ics_info(w);
        }
        w.put(0, 1); // pulse
        w.put(0, 1); // tns
        w.put(0, 1); // gain control
    };
    for (tag, &id) in elements.iter().enumerate() {
        w.put(id as u32, 3);
        w.put(tag as u32 & 15, 4);
        match id {
            1 => {
                w.put(1, 1); // common_window
                ics_info(&mut w);
                w.put(1, 2); // ms_mask_present: all
                ics(&mut w, false);
                ics(&mut w, false);
            }
            6 => {
                // FIL: an SBR-looking extension payload
                w.put(5, 4);
                w.put(0xD, 4);
                for _ in 0..4 {
                    w.put(0xA5, 8);
                }
                w.put(0, 4);
            }
            _ => ics(&mut w, true),
        }
    }
    w.put(7, 3);
    w.bytes()
}

/// An ADTS frame around `blocks` raw data blocks (no CRC; with `crc`, a CRC that is not right).
fn adts(profile: u32, rate_index: u32, channels: u32, blocks: &[Vec<u8>], crc: bool) -> Vec<u8> {
    let body: Vec<u8> = blocks.concat();
    let head = if crc { 9 } else { 7 };
    let len = head + body.len();
    let mut w = Bits::default();
    w.put(0xFFF, 12);
    w.put(0, 1);
    w.put(0, 2);
    w.put(!crc as u32, 1);
    w.put(profile, 2);
    w.put(rate_index, 4);
    w.put(0, 1);
    w.put(channels, 3);
    w.put(0, 4);
    w.put(len as u32, 13);
    w.put(0x7FF, 11);
    w.put(blocks.len() as u32 - 1, 2);
    if crc {
        w.put(0x1234, 16);
    }
    let mut f = w.bytes();
    f.extend(body);
    f
}

pub fn adts_seeds() -> Vec<Vec<u8>> {
    let mono = |n: usize, short: bool| (0..n).flat_map(|k| adts(1, 4, 1, &[raw_block(&[0], short && k % 2 == 1, 100)], false)).collect::<Vec<u8>>();
    let stereo = |n: usize| (0..n).flat_map(|_| adts(1, 3, 2, &[raw_block(&[1], false, 120)], false)).collect::<Vec<u8>>();
    let six = (0..4).flat_map(|_| adts(1, 3, 6, &[raw_block(&[0, 1, 1, 3], false, 110)], false)).collect::<Vec<u8>>();
    let multi = (0..3).flat_map(|_| adts(1, 4, 2, &[raw_block(&[1], false, 90), raw_block(&[1, 6], false, 90), raw_block(&[1], true, 90)], false)).collect::<Vec<u8>>();
    let crc = (0..3).flat_map(|_| adts(1, 4, 1, &[raw_block(&[0], false, 100)], true)).collect::<Vec<u8>>();
    let noisy = (0..5u64)
        .flat_map(|k| {
            let mut b = raw_block(&[0], false, 100);
            b.truncate(3);
            b.extend(random(20 + k, 120));
            adts(1, 8, 1, &[b], false)
        })
        .collect::<Vec<u8>>();
    let noisy2 = (0..5u64)
        .flat_map(|k| {
            let mut b = vec![0x20 | (random(30 + k, 1)[0] & 0x1f)];
            b.extend(random(40 + k, 300));
            adts(1, 3, 2, &[b], false)
        })
        .collect::<Vec<u8>>();
    vec![mono(6, false), mono(6, true), stereo(6), six, multi, crc, noisy, noisy2, [id3v2(20), mono(4, false)].concat()]
}

fn run_adts(b: &[u8]) {
    let _ = phai_audio::adts::is_adts(b);
    let _ = phai_audio::adts::head(b, b.len() as u64);
    if let Ok(r) = phai_audio::adts::Reader::open(b) {
        let _ = (r.census(), r.index_len());
        play!(r, b, |r: &mut phai_audio::adts::Reader, b| r.next(b), |r: &mut phai_audio::adts::Reader, b, to| r.seek(b, to));
    }
}

/// An AudioSpecificConfig then access units, as MP4's `esds` and its samples give them: the
/// first byte says how long the config is (1 to 64), each unit has a 2-byte length (big end).
fn raw_input(asc: &[u8], units: &[Vec<u8>]) -> Vec<u8> {
    let mut v = vec![asc.len() as u8 - 1];
    v.extend(asc);
    for u in units {
        v.extend((u.len() as u16).to_be_bytes());
        v.extend(u);
    }
    v
}

fn asc_pce() -> Vec<u8> {
    // AAC-LC, 48 kHz, channel configuration 0: a program config element with a front CPE, a
    // front SCE, a back CPE and an LFE
    let mut w = Bits::default();
    w.put(2, 5);
    w.put(3, 4);
    w.put(0, 4);
    w.put(0, 3); // GASpecificConfig
    w.put(0, 4); // element_instance_tag
    w.put(1, 2); // object_type (LC)
    w.put(3, 4);
    w.put(2, 4); // front
    w.put(0, 4); // side
    w.put(1, 4); // back
    w.put(1, 2); // lfe
    w.put(0, 3); // assoc data
    w.put(0, 4); // cc
    w.put(0, 3); // no mixdowns
    w.put(0, 1);
    w.put(0, 4); // front SCE 0
    w.put(1, 1);
    w.put(0, 4); // front CPE 0
    w.put(1, 1);
    w.put(1, 4); // back CPE 1
    w.put(0, 4); // lfe 0
    let pad = (8 - w.n % 8) % 8;
    w.put(0, pad as u32);
    w.put(2, 8);
    w.put(u32::from(b'h'), 8);
    w.put(u32::from(b'i'), 8);
    w.bytes()
}

pub fn raw_aac_seeds() -> Vec<Vec<u8>> {
    let stereo: Vec<Vec<u8>> = (0..4).map(|k| raw_block(&[1], k % 2 == 1, 100)).collect();
    let mono: Vec<Vec<u8>> = (0..4).map(|_| raw_block(&[0], false, 100)).collect();
    let noisy: Vec<Vec<u8>> = (0..4u64)
        .map(|k| {
            let mut b = vec![0x20];
            b.extend(random(50 + k, 200));
            b
        })
        .collect();
    vec![
        raw_input(&[0x12, 0x10], &stereo),
        raw_input(&[0x11, 0x88], &mono),
        raw_input(&[0x12, 0x10], &noisy),
        // SBR signalled after the core (0x2b7, object type 5, its rate)
        raw_input(&[0x12, 0x10, 0x56, 0xE5, 0x98], &stereo),
        // HE-AAC first (object type 5, then LC)
        raw_input(&[0x2B, 0x11, 0x88, 0x00], &stereo),
        raw_input(&asc_pce(), &[raw_block(&[0, 1, 1, 3], false, 100)]),
    ]
}

fn run_raw_aac(b: &[u8]) {
    let Some(&n) = b.first() else { return };
    let n = (n as usize % 64) + 1;
    let Some(asc) = b.get(1..1 + n) else { return };
    let _ = phai_audio::aac::config(asc);
    let Ok(mut d) = phai_audio::aac::Decoder::from_config(asc) else { return };
    let _ = (d.channels(), d.layout().len());
    let mut rest = &b[1 + n..];
    let mut k = 0;
    while rest.len() >= 2 && k < 256 {
        let len = (u16::from_be_bytes([rest[0], rest[1]]) as usize).min(rest.len() - 2);
        let _ = d.decode(&rest[2..2 + len]);
        rest = &rest[2 + len..];
        k += 1;
        if k == 3 {
            d.reset();
        }
    }
}

// ------------------------------------------------------------ WAV

fn wav_file(tag: u16, rate: u32, channels: u16, bits: u16, samples: &[u8], data_len: Option<u32>) -> Vec<u8> {
    let mut fmt = Vec::new();
    let block = channels * bits / 8;
    let plain = if tag == 0xFFFE { 1 } else { tag };
    fmt.extend_from_slice(&tag.to_le_bytes());
    fmt.extend_from_slice(&channels.to_le_bytes());
    fmt.extend_from_slice(&rate.to_le_bytes());
    fmt.extend_from_slice(&(rate * block as u32).to_le_bytes());
    fmt.extend_from_slice(&block.to_le_bytes());
    fmt.extend_from_slice(&bits.to_le_bytes());
    if tag == 0xFFFE {
        fmt.extend_from_slice(&22u16.to_le_bytes());
        fmt.extend_from_slice(&bits.to_le_bytes());
        fmt.extend_from_slice(&3u32.to_le_bytes());
        fmt.extend_from_slice(&plain.to_le_bytes());
        fmt.extend_from_slice(&[0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71]);
    }
    let mut body = b"WAVE".to_vec();
    let mut chunk = |id: &[u8], b: &[u8], len: Option<u32>| {
        body.extend_from_slice(id);
        body.extend_from_slice(&len.unwrap_or(b.len() as u32).to_le_bytes());
        body.extend_from_slice(b);
        if b.len() % 2 == 1 {
            body.push(0);
        }
    };
    chunk(b"fmt ", &fmt, None);
    chunk(b"LIST", b"INFOINAM\x03\x00\x00\x00ab\x00", None);
    chunk(b"data", samples, data_len);
    let mut f = b"RIFF".to_vec();
    f.extend_from_slice(&(body.len() as u32).to_le_bytes());
    f.extend(body);
    f
}

pub fn wav_seeds() -> Vec<Vec<u8>> {
    let s = random(60, 480);
    vec![
        wav_file(1, 44100, 2, 16, &s, None),
        wav_file(1, 8000, 1, 8, &s[..101], None),
        wav_file(1, 48000, 2, 24, &s, None),
        wav_file(1, 48000, 1, 32, &s, None),
        wav_file(3, 48000, 2, 32, &s, None),
        wav_file(3, 96000, 1, 64, &s, None),
        wav_file(0xFFFE, 48000, 6, 16, &s, None),
        wav_file(1, 22050, 2, 16, &s, Some(0xFFFF_FFFF)),
    ]
}

fn run_wav(b: &[u8]) {
    let _ = phai_audio::wav::chunks(b);
    let _ = phai_audio::wav::decode(b);
    if let Ok(i) = phai_audio::wav::info(b) {
        let n = (i.frames().min(4096) * i.channels as u64) as usize;
        for k in 0..n {
            let _ = phai_audio::wav::sample(b, &i, k);
        }
    }
}

// ------------------------------------------------------------ the player's stream

fn run_stream(b: &[u8]) {
    use phai_audio::stream::Decoder;
    let Ok(d) = Decoder::open(Arc::from(b)) else { return };
    let _ = d.seconds();
    play!(d, b, |d: &mut Decoder, _| d.next(), |d: &mut Decoder, _, to| d.seek(to));
}

// ------------------------------------------------------------ Opus

/// Packets in the RFC reference program's format (opus_demo: a 32-bit big-endian length, the
/// encoder's final range, the packet), as the test files keep them.
fn opus_packets(b: &[u8]) -> Vec<&[u8]> {
    let mut v = Vec::new();
    let mut at = 0;
    while at + 8 <= b.len() {
        let len = u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize;
        let end = at.saturating_add(8).saturating_add(len).min(b.len());
        v.push(&b[at + 8..end]);
        at = end;
    }
    v
}

/// The reference encoder's streams of every mode (phai-audio's tests/data), and a few packets
/// made here: every TOC code with frames of random bits, padding, and the self-delimited form.
pub fn opus_seeds() -> Vec<Vec<u8>> {
    let mut v = vec![
        include_bytes!("../../phai-audio/tests/data/opus-rfc-mono.bit").to_vec(),
        include_bytes!("../../phai-audio/tests/data/opus-rfc-stereo.bit").to_vec(),
        include_bytes!("../../phai-audio/tests/data/opus-hybrid-s.bit").to_vec(),
    ];
    let r = random(70, 300);
    let made: Vec<Vec<u8>> = vec![
        [&[0x08u8][..], &r[..40]].concat(),            // SILK NB 20 ms, code 0
        [&[0x79u8][..], &r[..60]].concat(),            // hybrid FB 20 ms, code 1
        [&[0x5Au8, 20][..], &r[..70]].concat(),        // SILK WB 40 ms, code 2
        [&[0xFBu8, 0xC3, 2][..], &r[..90]].concat(),   // CELT 20 ms, code 3, VBR, padding
        [&[0xE3u8, 0x04][..], &r[..100]].concat(),     // CELT 2.5 ms, code 3, CBR, four frames
        [&[0x4Cu8][..], &r[..120]].concat(),           // SILK WB 20 ms stereo
    ];
    let mut f = Vec::new();
    for p in made {
        f.extend_from_slice(&(p.len() as u32).to_be_bytes());
        f.extend_from_slice(&[0; 4]);
        f.extend(p);
    }
    v.push(f);
    v
}

fn run_opus(b: &[u8]) {
    use phai_audio::opus::{packet_samples, parse_packet, Decoder, MultiStream};
    // the first byte chooses the decoders' channels
    let ch = 1 + (b.first().copied().unwrap_or(0) as usize & 1);
    let mut d = Decoder::new(ch);
    let mut ms = MultiStream::new(3, 2, 1, &[0, 2, 1]).ok();
    let mut samples = 0usize;
    for (i, p) in opus_packets(b).into_iter().enumerate() {
        let _ = packet_samples(p);
        let _ = parse_packet(p, true);
        if let Ok(x) = d.decode(Some(p)) {
            samples += x.len();
        }
        if i % 7 == 3 {
            let _ = d.decode(None);
        }
        if let Some(m) = ms.as_mut() {
            // two streams of a self-delimited first and a plain second (RFC 6716 appendix B)
            let _ = m.decode(&[p, p].concat());
        }
        if samples > SAMPLES_MOST {
            break;
        }
    }
}

/// One Ogg page (RFC 3533): header, lacing values, the CRC over both with the body.
fn ogg_page(serial: u32, seq: u32, granule: u64, flags: u8, packets: &[&[u8]]) -> Vec<u8> {
    let mut lacing = Vec::new();
    for p in packets {
        lacing.extend(std::iter::repeat_n(255u8, p.len() / 255));
        lacing.push((p.len() % 255) as u8);
    }
    let mut f = b"OggS".to_vec();
    f.push(0);
    f.push(flags);
    f.extend_from_slice(&granule.to_le_bytes());
    f.extend_from_slice(&serial.to_le_bytes());
    f.extend_from_slice(&seq.to_le_bytes());
    f.extend_from_slice(&[0; 4]);
    f.push(lacing.len() as u8);
    f.extend(lacing);
    for p in packets {
        f.extend_from_slice(p);
    }
    let mut crc = 0u32;
    for &x in &f {
        crc ^= (x as u32) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 { (crc << 1) ^ 0x04C1_1DB7 } else { crc << 1 };
        }
    }
    f[22..26].copy_from_slice(&crc.to_le_bytes());
    f
}

/// An Ogg Opus file (RFC 7845) of `packets`, `per_page` to a page, with the given head.
fn ogg_opus_file(ch: u8, pre_skip: u16, family: u8, mapping: &[u8], packets: &[&[u8]], per_page: usize) -> Vec<u8> {
    let mut head = b"OpusHead".to_vec();
    head.extend_from_slice(&[1, ch]);
    head.extend_from_slice(&pre_skip.to_le_bytes());
    head.extend_from_slice(&48000u32.to_le_bytes());
    head.extend_from_slice(&0i16.to_le_bytes());
    head.push(family);
    head.extend_from_slice(mapping);
    let tags = [&b"OpusTags"[..], &4u32.to_le_bytes(), b"Phai", &1u32.to_le_bytes(), &15u32.to_le_bytes(), "TITLE=ไผ่".as_bytes()].concat();
    let mut f = ogg_page(7, 0, 0, 2, &[&head]);
    f.extend(ogg_page(7, 1, 0, 0, &[&tags]));
    let mut granule = 0u64;
    for (k, chunk) in packets.chunks(per_page.max(1)).enumerate() {
        for p in chunk {
            granule += phai_audio::opus::packet_samples(p).unwrap_or(0) as u64;
        }
        let last = (k + 1) * per_page.max(1) >= packets.len();
        f.extend(ogg_page(7, 2 + k as u32, granule, if last { 4 } else { 0 }, chunk));
    }
    f
}

/// A one-frame packet (code 0) in the self-delimited form (RFC 6716 appendix B): its frame's
/// length written after the TOC, as a multistream packet's streams but the last are.
fn self_delimited(p: &[u8]) -> Vec<u8> {
    let n = p.len().saturating_sub(1);
    let len = if n < 252 { vec![n as u8] } else { vec![(252 + (n - 252) % 4) as u8, ((n - 252) / 4) as u8] };
    [&p[..1], &len, &p[1..]].concat()
}

pub fn ogg_opus_seeds() -> Vec<Vec<u8>> {
    let mono = include_bytes!("../../phai-audio/tests/data/opus-rfc-mono.bit");
    let stereo = include_bytes!("../../phai-audio/tests/data/opus-rfc-stereo.bit");
    let m: Vec<&[u8]> = opus_packets(mono).into_iter().filter(|p| !p.is_empty()).collect();
    let s: Vec<&[u8]> = opus_packets(stereo).into_iter().filter(|p| !p.is_empty()).collect();
    // two streams in each packet: the stereo one self-delimited, then the same as the second
    let two: Vec<Vec<u8>> = s.iter().take(12).filter(|p| p[0] & 3 == 0).map(|p| [self_delimited(p), p.to_vec()].concat()).collect();
    let two: Vec<&[u8]> = two.iter().map(|p| &p[..]).collect();
    vec![
        ogg_opus_file(1, 312, 0, &[], &m[..40.min(m.len())], 4),
        ogg_opus_file(2, 0, 0, &[], &s[..30.min(s.len())], 1),
        // family 1, 3 channels from a stereo stream and a mono one
        ogg_opus_file(3, 120, 1, &[2, 1, 0, 2, 1], &two, 3),
        ogg_opus_file(1, 3840, 0, &[], &m[m.len() - 12..], 12),
    ]
}

fn run_ogg_opus(b: &[u8]) {
    use phai_audio::ogg_opus::{is_ogg_opus, Reader};
    let _ = is_ogg_opus(b);
    let Ok(r) = Reader::open(b) else { return };
    play!(r, b, |r: &mut Reader, b| r.next(b), |r: &mut Reader, b, to| { r.seek(b, to); });
}

// ------------------------------------------------------------ M4A (AAC in MP4)

fn bx(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    [((data.len() + 8) as u32).to_be_bytes().to_vec(), kind.to_vec(), data.to_vec()].concat()
}

fn full(kind: &[u8; 4], flags: u32, data: &[u8]) -> Vec<u8> {
    bx(kind, &[&flags.to_be_bytes()[..], data].concat())
}

fn be(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_be_bytes()).collect()
}

/// A small M4A of `units` (AAC-LC, `asc`), written as 14496-12 lays one out: the movie first or
/// last, two units a chunk in stco or co64, an edit list, an ilst; or in fragments of three
/// (moof/traf/trun, the data's base the moof).
fn m4a_file(asc: &[u8], units: &[Vec<u8>], moov_last: bool, co64: bool, frag: bool) -> Vec<u8> {
    let n = units.len() as u32;
    let ftyp = bx(b"ftyp", b"M4A \0\0\0\0M4A isom");
    let dsi = [&[0x05, asc.len() as u8][..], asc].concat();
    let dcd = [&[0x04, (13 + dsi.len()) as u8, 0x40, 0x15, 0, 0, 0][..], &be(&[0, 0]), &dsi].concat();
    let esds = full(b"esds", 0, &[&[0x03, (3 + dcd.len()) as u8, 0, 1, 0][..], &dcd].concat());
    let mp4a = bx(b"mp4a", &[vec![0; 6], vec![0, 1], vec![0; 8], vec![0, 2, 0, 16, 0, 0, 0, 0], (44_100u32 << 16).to_be_bytes().to_vec(), esds].concat());
    let chunks: Vec<u32> = (0..n.div_ceil(2)).map(|c| (n - 2 * c).min(2)).collect();
    let moov = |starts: &[u64]| {
        let stco = if co64 { full(b"co64", 0, &[be(&[starts.len() as u32]), starts.iter().flat_map(|s| s.to_be_bytes()).collect()].concat()) } else { full(b"stco", 0, &[be(&[starts.len() as u32]), starts.iter().flat_map(|&s| be(&[s as u32])).collect()].concat()) };
        let (stts, stsc, stsz) = if frag {
            (full(b"stts", 0, &be(&[0])), full(b"stsc", 0, &be(&[0])), full(b"stsz", 0, &be(&[0, 0])))
        } else {
            (full(b"stts", 0, &be(&[1, n, 1024])), full(b"stsc", 0, &be(&[1, 1, 2, 1])), full(b"stsz", 0, &[be(&[0, n]), units.iter().flat_map(|u| be(&[u.len() as u32])).collect()].concat()))
        };
        let stbl = bx(b"stbl", &[full(b"stsd", 0, &[be(&[1]), mp4a.clone()].concat()), stts, stsc, stsz, stco].concat());
        let mdia = bx(b"mdia", &[full(b"mdhd", 0, &be(&[0, 0, 44_100, n * 1024, 0x55C4_0000])), full(b"hdlr", 0, &[be(&[0]), b"soun".to_vec(), vec![0; 13]].concat()), bx(b"minf", &stbl)].concat());
        let elst = bx(b"edts", &full(b"elst", 0, &be(&[1, n * 1024 - 1500, 1024, 0x10000])));
        let trak = bx(b"trak", &[full(b"tkhd", 1, &[be(&[0, 0, 1, 0, n * 1024]), vec![0; 60]].concat()), elst, mdia].concat());
        let ilst = bx(b"ilst", &bx(b"\xA9nam", &bx(b"data", &[be(&[1, 0]), b"name".to_vec()].concat())));
        let udta = bx(b"udta", &full(b"meta", 0, &[full(b"hdlr", 0, &[be(&[0]), b"mdir".to_vec(), vec![0; 13]].concat()), ilst].concat()));
        let mvex = if frag { bx(b"mvex", &full(b"trex", 0, &be(&[1, 1, 1024, 0, 0]))) } else { Vec::new() };
        bx(b"moov", &[full(b"mvhd", 0, &[be(&[0, 0, 44_100, n * 1024, 0x10000]), vec![0; 76]].concat()), trak, mvex, udta].concat())
    };
    if frag {
        let mut f = [ftyp, moov(&[])].concat();
        for (i, g) in units.chunks(3).enumerate() {
            let sizes: Vec<u8> = g.iter().flat_map(|u| be(&[u.len() as u32])).collect();
            let moof = |off: u32| bx(b"moof", &[full(b"mfhd", 0, &be(&[i as u32 + 1])), bx(b"traf", &[full(b"tfhd", 0x20000, &be(&[1])), full(b"trun", 0x201, &[be(&[g.len() as u32, off]), sizes.clone()].concat())].concat())].concat());
            let len = moof(0).len() as u32;
            f.extend(moof(len + 8));
            f.extend(bx(b"mdat", &g.concat()));
        }
        return f;
    }
    let mdat = bx(b"mdat", &units.concat());
    // the chunks' places: two units each, back to back from where the data starts
    let place = |data: u64| -> Vec<u64> {
        let mut v = Vec::new();
        let mut at = data;
        for (c, &k) in chunks.iter().enumerate() {
            v.push(at);
            for u in &units[c * 2..c * 2 + k as usize] {
                at += u.len() as u64;
            }
        }
        v
    };
    if moov_last {
        let m = moov(&place(ftyp.len() as u64 + 8));
        [ftyp, mdat, m].concat()
    } else {
        let len = moov(&place(0)).len() as u64;
        let m = moov(&place(ftyp.len() as u64 + len + 8));
        [ftyp, m, mdat].concat()
    }
}

pub fn m4a_seeds() -> Vec<Vec<u8>> {
    let stereo: Vec<Vec<u8>> = (0..7).map(|k| raw_block(&[1], k % 3 == 1, 100)).collect();
    let mono: Vec<Vec<u8>> = (0..5).map(|_| raw_block(&[0], false, 100)).collect();
    vec![
        include_bytes!("../../phai-audio/tests/data/vlc-mo44.m4a").to_vec(),
        m4a_file(&[0x12, 0x10], &stereo, false, false, false),
        m4a_file(&[0x12, 0x10], &stereo, true, true, false),
        m4a_file(&[0x11, 0x88], &mono, false, false, true),
    ]
}

fn run_m4a(b: &[u8]) {
    use phai_audio::{m4a, mp4};
    let _ = m4a::is_m4a(b);
    if let Some(moov) = mp4::top(b, b"moov", 64) {
        let _ = m4a::head(&b[moov.at..moov.end], None);
        let _ = mp4::items(b, &moov);
        let m = mp4::movie(b, moov);
        for t in &m.tracks {
            if let Some(e) = t.entry {
                let _ = mp4::sound(b, &e);
                if let Some(x) = mp4::esds_box(b, &e) {
                    let _ = mp4::esds(b, &x);
                }
            }
            let ix = mp4::Index::of(b, t, &m);
            for k in [0, 1, ix.count / 2, ix.count.saturating_sub(1), ix.count] {
                if let Some(a) = ix.at(b, k) {
                    let _ = ix.after(b, a);
                }
            }
        }
        if let Some(s) = mp4::top(b, b"sidx", 64) {
            let _ = mp4::sidx_seconds(b, &s);
        }
    }
    if let Ok(r) = m4a::Reader::open(b) {
        play!(r, b, |r: &mut m4a::Reader, b| r.next(b), |r: &mut m4a::Reader, b, to| r.seek(b, to));
    }
    // the same file as phai-video reads it
    let _ = phai_video::open(b);
}

// ------------------------------------------------------------ VP9

/// The widest and tallest frame decoded here, and the most samples: larger is passed over, so
/// each input stays fast (the decoder's own limit, 36 million samples, takes seconds).
const VP9_SIDE: u32 = 2048;
const VP9_PIXELS: u64 = 1 << 20;

struct BitR<'a> {
    d: &'a [u8],
    at: usize,
}

impl BitR<'_> {
    fn f(&mut self, n: u32) -> Option<u32> {
        let mut v = 0;
        for _ in 0..n {
            let byte = *self.d.get(self.at / 8)?;
            v = v << 1 | ((byte >> (7 - self.at % 8)) & 1) as u32;
            self.at += 1;
        }
        Some(v)
    }
}

/// The size a VP9 frame's uncompressed header says (spec 6.2), read as the decoder reads it;
/// None when it says none (a frame shown again, a size taken from a reference, which was itself
/// a frame let through here).
fn vp9_size(d: &[u8]) -> Option<(u32, u32)> {
    let mut r = BitR { d, at: 0 };
    if r.f(2)? != 2 {
        return None;
    }
    let lo = r.f(1)?;
    let hi = r.f(1)?;
    let profile = hi << 1 | lo;
    if profile == 3 {
        r.f(1)?;
    }
    if r.f(1)? == 1 {
        return None;
    }
    let key = r.f(1)? == 0;
    let show = r.f(1)? == 1;
    let error_resilient = r.f(1)? == 1;
    let color = |r: &mut BitR| -> Option<()> {
        if profile >= 2 {
            r.f(1)?;
        }
        if r.f(3)? != 7 {
            r.f(1)?;
            if profile == 1 || profile == 3 {
                r.f(3)?;
            }
        } else if profile == 1 || profile == 3 {
            r.f(1)?;
        }
        Some(())
    };
    if key {
        r.f(24)?;
        color(&mut r)?;
    } else {
        let intra_only = if show { false } else { r.f(1)? == 1 };
        if !error_resilient {
            r.f(2)?;
        }
        if intra_only {
            r.f(24)?;
            if profile > 0 {
                color(&mut r)?;
            }
            r.f(8)?;
        } else {
            r.f(8)?;
            r.f(12)?;
            for _ in 0..3 {
                if r.f(1)? == 1 {
                    return None;
                }
            }
        }
    }
    Some((r.f(16)? + 1, r.f(16)? + 1))
}

/// Whether a packet holds only frames small enough to decode here.
fn vp9_small(p: &[u8]) -> bool {
    let Ok(parts) = phai_video::vp9::split_superframe(p) else { return true };
    parts.iter().all(|f| vp9_size(f).is_none_or(|(w, h)| w <= VP9_SIDE && h <= VP9_SIDE && w as u64 * h as u64 <= VP9_PIXELS))
}

/// Packets in order, each with a 4-byte length (little end) before it.
fn packets(b: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut rest = b;
    while rest.len() >= 4 && out.len() < 64 {
        let len = (u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize).min(rest.len() - 4);
        out.push(&rest[4..4 + len]);
        rest = &rest[4 + len..];
    }
    out
}

fn run_vp9(b: &[u8]) {
    let mut d = phai_video::vp9::Decoder::new();
    for p in packets(b) {
        if vp9_small(p) {
            if let Ok(frames) = d.decode(p) {
                for f in frames {
                    for i in 0..3 {
                        let (w, h) = f.plane_size(i);
                        assert!(f.planes[i].len() >= w * h, "a plane smaller than its size");
                    }
                }
            }
        }
    }
}

/// The boolean encoder (VP9 spec 9.2's decoder run backwards), lifted from phai-video's tests
/// (src/vp9/tests/enc.rs).
struct BoolEncoder {
    out: Vec<u8>,
    low: u64,
    range: u32,
    extra: u32,
}

impl BoolEncoder {
    fn new() -> Self {
        let mut e = BoolEncoder { out: Vec::new(), low: 0, range: 255, extra: 0 };
        e.put(false, 128);
        e
    }

    fn put(&mut self, bit: bool, p: u8) {
        let split = 1 + (((self.range - 1) * p as u32) >> 8);
        if bit {
            self.low += split as u64;
            self.range -= split;
        } else {
            self.range = split;
        }
        while self.range < 128 {
            self.range <<= 1;
            self.low <<= 1;
            self.extra += 1;
        }
        while self.extra >= 8 {
            let total = 8 + self.extra;
            if self.low >> total != 0 {
                self.carry();
                self.low &= (1u64 << total) - 1;
            }
            self.out.push((self.low >> (total - 8)) as u8);
            self.low &= (1u64 << (total - 8)) - 1;
            self.extra -= 8;
        }
    }

    fn carry(&mut self) {
        for b in self.out.iter_mut().rev() {
            if *b == 0xff {
                *b = 0;
            } else {
                *b += 1;
                return;
            }
        }
    }

    fn literal(&mut self, v: u32, n: u32) {
        for i in (0..n).rev() {
            self.put((v >> i) & 1 == 1, 128);
        }
    }

    fn tree(&mut self, tree: &[i8], probs: &[u8], value: usize) {
        fn path(tree: &[i8], n: usize, value: usize, out: &mut Vec<(usize, bool)>) -> bool {
            for side in 0..2 {
                let i = tree[n + side];
                out.push((n, side == 1));
                if i <= 0 {
                    if (-i) as usize == value {
                        return true;
                    }
                } else if path(tree, i as usize, value, out) {
                    return true;
                }
                out.pop();
            }
            false
        }
        let mut steps = Vec::new();
        if path(tree, 0, value, &mut steps) {
            for (n, bit) in steps {
                self.put(bit, probs[n >> 1]);
            }
        }
    }

    fn finish(mut self) -> Vec<u8> {
        for _ in 0..32 {
            self.put(false, 128);
        }
        let total = 8 + self.extra;
        if self.low >> total != 0 {
            self.carry();
            self.low &= (1u64 << total) - 1;
        }
        let mut bits = total;
        while bits > 0 {
            let take = bits.min(8);
            let byte = ((self.low >> (bits - take)) << (8 - take)) as u8;
            self.out.push(byte);
            bits -= take;
        }
        self.out
    }
}

/// What follows the frame size in the uncompressed header (lifted from phai-video's tests, with
/// the loop filter's level and the quantizer chosen).
fn vp9_tail(b: &mut Bits, w: u32, lf: u32, q: u32, tile_cols_log2: u32, compressed_len: usize) {
    b.put(0, 1); // refresh_frame_context
    b.put(1, 1); // frame_parallel_decoding_mode
    b.put(0, 2); // frame_context_idx
    b.put(lf, 6);
    b.put(3, 3); // sharpness
    b.put(0, 1); // mode_ref_delta_enabled
    b.put(q, 8);
    b.put(0, 1);
    b.put(0, 1);
    b.put(0, 1);
    b.put(0, 1); // segmentation off
    let sb_cols = w.div_ceil(64);
    let mut max_log2 = 1;
    while (sb_cols >> max_log2) >= 4 {
        max_log2 += 1;
    }
    let max_log2 = max_log2 - 1;
    let mut min_log2 = 0;
    while (64 << min_log2) < sb_cols {
        min_log2 += 1;
    }
    let mut k = min_log2;
    while k < max_log2 {
        if k < tile_cols_log2 {
            b.put(1, 1);
            k += 1;
        } else {
            b.put(0, 1);
            break;
        }
    }
    b.put(0, 1); // one tile row
    b.put(compressed_len as u32, 16);
}

fn vp9_key_header(w: u32, h: u32, lf: u32, q: u32, tile_cols_log2: u32, compressed_len: usize) -> Vec<u8> {
    let mut b = Bits::default();
    b.put(2, 2);
    b.put(0, 2); // profile 0
    b.put(0, 1);
    b.put(0, 1); // key
    b.put(1, 1); // shown
    b.put(0, 1);
    b.put(0x49_83_42, 24);
    b.put(2, 3); // BT.709
    b.put(0, 1);
    b.put(w - 1, 16);
    b.put(h - 1, 16);
    b.put(0, 1);
    vp9_tail(&mut b, w, lf, q, tile_cols_log2, compressed_len);
    b.bytes()
}

/// An inter frame predicting from slot 0, its size taken from it.
fn vp9_inter_header(w: u32, lf: u32, q: u32, compressed_len: usize) -> Vec<u8> {
    let mut b = Bits::default();
    b.put(2, 2);
    b.put(0, 2);
    b.put(0, 1);
    b.put(1, 1); // inter
    b.put(1, 1);
    b.put(0, 1);
    b.put(0, 2); // reset_frame_context
    b.put(0x01, 8);
    for _ in 0..3 {
        b.put(0, 3);
        b.put(0, 1);
    }
    b.put(1, 1); // found_ref
    b.put(0, 1);
    b.put(1, 1); // allow_high_precision_mv
    b.put(0, 1); // not switchable
    b.put(1, 2); // EIGHTTAP
    vp9_tail(&mut b, w, lf, q, 0, compressed_len);
    b.bytes()
}

/// The compressed header with nothing updated (ONLY_4X4, or ALLOW_32X32 when `big`).
fn vp9_compressed(inter: bool, big: bool) -> Vec<u8> {
    let mut e = BoolEncoder::new();
    if big {
        e.literal(3, 2);
        e.literal(0, 1);
        for _ in 0..4 {
            e.literal(0, 1);
        }
    } else {
        e.literal(0, 2);
        e.literal(0, 1);
    }
    let mut flags = 3;
    if inter {
        flags += 21 + 4 + 10 + 36 + 48;
        flags += 3 + 2 * (1 + 10 + 1 + 10) + 2 * (2 * 3 + 3) + 2 * 2;
    }
    for _ in 0..flags {
        e.put(false, 252);
    }
    e.finish()
}

fn vp9_packet(header: Vec<u8>, compressed: Vec<u8>, tiles: Vec<Vec<u8>>) -> Vec<u8> {
    let mut out = header;
    out.extend_from_slice(&compressed);
    let n = tiles.len();
    for (i, t) in tiles.into_iter().enumerate() {
        if i + 1 < n {
            out.extend_from_slice(&(t.len() as u32).to_be_bytes());
        }
        out.extend_from_slice(&t);
    }
    out
}

/// A key frame of 8x8 blocks, every one skipped and DC (lifted from phai-video's tests'
/// flat_key_frame, one row of blocks).
fn vp9_flat_key(w: u32) -> Vec<u8> {
    use phai_video::vp9::probs;
    let fc = probs::FrameContext::default();
    let mi_cols = w.div_ceil(8) as usize;
    let sb_cols = mi_cols.div_ceil(8);
    let mut e = BoolEncoder::new();
    for s in 0..sb_cols {
        let c = s * 8;
        if c + 4 < mi_cols {
            let ctx = 12 + if s > 0 { 2 } else { 0 };
            e.put(false, probs::KF_PARTITION[ctx][1]);
            e.put(true, fc.skip[(s > 0) as usize]);
            e.tree(&probs::INTRA_MODE_TREE, &probs::KF_Y_MODE[0][0], 0);
            e.tree(&probs::INTRA_MODE_TREE, &probs::KF_UV_MODE[0], 0);
        } else {
            e.tree(&probs::PARTITION_TREE, &probs::KF_PARTITION[0], 0);
            e.put(true, fc.skip[0]);
            e.tree(&probs::INTRA_MODE_TREE, &probs::KF_Y_MODE[0][0], 0);
            e.tree(&probs::INTRA_MODE_TREE, &probs::KF_UV_MODE[0], 0);
        }
    }
    let comp = vp9_compressed(false, false);
    vp9_packet(vp9_key_header(w, 8, 0, 60, 0, comp.len()), comp, vec![e.finish()])
}

/// A key frame and inter frames whose tiles are random bits: every mode, size and coefficient
/// the bits happen to say.
fn vp9_random_stream(seed: u64, w: u32, h: u32, lf: u32, tiles_log2: u32, big: bool) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    // random bits, the bool decoder's marker bit (its first) clear
    let tile = |s: u64| {
        let mut t = random(s, 1500);
        t[0] &= 0x7f;
        t
    };
    let tiles = |k: u64| (0..1u64 << tiles_log2).map(|t| tile(seed * 100 + k * 10 + t)).collect::<Vec<_>>();
    let comp = vp9_compressed(false, big);
    out.push(vp9_packet(vp9_key_header(w, h, lf, 80, tiles_log2, comp.len()), comp, tiles(0)));
    for k in 1..3 {
        let comp = vp9_compressed(true, big);
        out.push(vp9_packet(vp9_inter_header(w, lf, 80, comp.len()), comp, vec![tile(seed * 100 + k * 10)]));
    }
    out
}

fn framed(ps: &[Vec<u8>]) -> Vec<u8> {
    let mut v = Vec::new();
    for p in ps {
        v.extend((p.len() as u32).to_le_bytes());
        v.extend(p);
    }
    v
}

/// A superframe of `frames` (spec Annex B), sizes in 2 bytes.
fn superframe(frames: &[Vec<u8>]) -> Vec<u8> {
    let marker = 0xc0 | (1 << 3) | (frames.len() as u8 - 1);
    let mut v: Vec<u8> = frames.concat();
    v.push(marker);
    for f in frames {
        v.extend((f.len() as u16).to_le_bytes());
    }
    v.push(marker);
    v
}

pub fn vp9_seeds() -> Vec<Vec<u8>> {
    let s1 = vp9_random_stream(1, 64, 64, 0, 0, false);
    vec![
        framed(&[vp9_flat_key(8), vp9_flat_key(128)]),
        framed(&s1),
        framed(&vp9_random_stream(2, 200, 72, 20, 0, true)),
        framed(&vp9_random_stream(3, 520, 16, 8, 1, true)),
        framed(&[s1[0].clone(), superframe(&s1[1..])]),
    ]
}

/// Any video file read here: its tracks and frames, and a VP9 track's first packets decoded.
fn run_video(b: &[u8]) {
    let Ok(c) = phai_video::open(b) else { return };
    for t in &c.tracks {
        let _ = c.track(t.id);
        let _ = c.frames(t.id).count();
        if t.codec == "V_VP9" || t.codec == "vp09" {
            let mut d = phai_video::vp9::Decoder::new();
            for p in c.frames(t.id).take(4) {
                let Some(bytes) = b.get(p.offset..p.offset.saturating_add(p.size)) else { continue };
                if vp9_small(bytes) {
                    let _ = d.decode(bytes);
                }
            }
        }
    }
}

pub fn targets() -> Vec<Target> {
    vec![
        Target { name: "mp3", text: false, seeds: mpeg_seeds, run: run_mpeg },
        Target { name: "aac", text: false, seeds: adts_seeds, run: run_adts },
        Target { name: "aac-raw", text: false, seeds: raw_aac_seeds, run: run_raw_aac },
        Target { name: "wav", text: false, seeds: wav_seeds, run: run_wav },
        Target { name: "m4a", text: false, seeds: m4a_seeds, run: run_m4a },
        Target { name: "opus", text: false, seeds: opus_seeds, run: run_opus },
        Target { name: "ogg-opus", text: false, seeds: ogg_opus_seeds, run: run_ogg_opus },
        Target {
            name: "sound-stream",
            text: false,
            seeds: || {
                let mut v = Vec::new();
                v.extend(mpeg_seeds().into_iter().step_by(3));
                v.extend(adts_seeds().into_iter().step_by(2));
                v.extend(wav_seeds().into_iter().step_by(2));
                v.extend(m4a_seeds().into_iter().skip(1));
                v.push(include_bytes!("../../phai-audio/tests/data/mono8.flac").to_vec());
                v.push(include_bytes!("../../phai-audio/tests/data/steps16.flac").to_vec());
                v.push(include_bytes!("../../phai-audio/tests/data/mono22.ogg").to_vec());
                v.extend(ogg_opus_seeds().into_iter().take(2));
                v
            },
            run: run_stream,
        },
        Target { name: "vp9", text: false, seeds: vp9_seeds, run: run_vp9 },
        Target { name: "video-open", text: false, seeds: || vec![[&[0, 0, 0, 20][..], b"ftypisom", &[0, 0, 2, 0], b"isom", &[0, 0, 0, 8], b"moov"].concat(), vec![0x1a, 0x45, 0xdf, 0xa3, 0x84, 0x42, 0x82, 0x81, 0x77, 0x18, 0x53, 0x80, 0x67, 0x81, 0x00]], run: run_video },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The seeds are what they claim: each opens in its reader and plays without a damaged
    /// block where it is silence, so the mutations start from inputs that get past the headers.
    #[test]
    fn mpeg_and_aac_seeds_open() {
        for (i, s) in mpeg_seeds().iter().enumerate() {
            assert!(phai_audio::mpeg::Reader::open(s).is_ok(), "mpeg seed {i}");
        }
        for (i, s) in adts_seeds().iter().enumerate() {
            assert!(phai_audio::adts::Reader::open(s).is_ok(), "adts seed {i}");
        }
        let silent = &adts_seeds()[0];
        let (_, ch, v) = phai_audio::adts::decode(silent).expect("silent AAC decodes");
        assert_eq!(ch, 1);
        assert!(!v.is_empty());
        for (i, s) in raw_aac_seeds().iter().enumerate() {
            let n = (s[0] as usize % 64) + 1;
            assert!(phai_audio::aac::config(&s[1..1 + n]).is_ok(), "raw seed {i}");
        }
        for (i, s) in wav_seeds().iter().enumerate() {
            assert!(phai_audio::wav::info(s).is_ok(), "wav seed {i}");
        }
        for (i, s) in ogg_opus_seeds().iter().enumerate() {
            let (ch, v) = phai_audio::ogg_opus::decode(s).unwrap_or_else(|e| panic!("ogg opus seed {i}: {e}"));
            assert!(ch >= 1 && v.len() > 4800, "ogg opus seed {i}: {} samples", v.len());
        }
        for (i, s) in opus_seeds().iter().enumerate() {
            let packets = opus_packets(s);
            assert!(packets.len() >= 6, "opus seed {i}");
            assert!(packets.iter().filter(|p| !p.is_empty()).all(|p| phai_audio::opus::parse_packet(p, false).is_ok()), "opus seed {i}");
        }
        for (i, s) in m4a_seeds().iter().enumerate() {
            let mut r = phai_audio::m4a::Reader::open(s).unwrap_or_else(|e| panic!("m4a seed {i}: {e}"));
            let mut n = 0;
            while let Some(x) = r.next(s) {
                n += x.unwrap().len();
            }
            assert!(n > 0 && r.damaged == 0, "m4a seed {i}: {n} samples, {} damaged", r.damaged);
        }
    }

    #[test]
    fn vp9_seeds_decode_and_sizes_read() {
        let s = vp9_seeds();
        let mut d = phai_video::vp9::Decoder::new();
        let ps = packets(&s[0]);
        assert_eq!(vp9_size(ps[0]), Some((8, 8)));
        assert_eq!(vp9_size(ps[1]), Some((128, 8)));
        assert_eq!(d.decode(ps[0]).expect("a flat key frame").len(), 1);
        let ps = packets(&s[1]);
        assert_eq!(vp9_size(ps[0]), Some((64, 64)));
        assert_eq!(vp9_size(ps[1]), None, "an inter frame takes its reference's size");
        for (k, seed) in s.iter().enumerate() {
            let mut d = phai_video::vp9::Decoder::new();
            for p in packets(seed) {
                assert!(d.decode(p).is_ok_and(|f| !f.is_empty()), "vp9 seed {k}: random tiles decode as what they say");
            }
        }
        assert!(!vp9_small(&vp9_packet(vp9_key_header(4096, 4096, 0, 60, 0, 1), vec![0], vec![vec![0]])));
    }
}
