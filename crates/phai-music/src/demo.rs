//! A small music folder made from nothing, for the tests and for `--demo DIR` (a library to look
//! at and listen to on a machine with no music yet): FLAC files written as RFC 9639 says
//! (STREAMINFO, VORBIS_COMMENT, PICTURE, then frames of verbatim and constant subframes with their
//! CRC-8 and CRC-16), each a second of a soft tone and then quiet, its cover a PNG (ISO/IEC 15948,
//! its pixels in stored DEFLATE blocks); a WAV; a damaged file; an MP3 (three seconds of silence).
//! The names are made up (no real singer's).

use std::path::Path;

/// One demo song's tags.
#[derive(Debug, Clone, Copy)]
pub struct Song {
    pub title: &'static str,
    pub artist: &'static str,
    pub album: &'static str,
    pub year: &'static str,
    pub track: u32,
    pub genre: &'static str,
    pub seconds: u32,
    pub tone: f32,
}

fn crc8(b: &[u8]) -> u8 {
    let mut c = 0u8;
    for &x in b {
        c ^= x;
        for _ in 0..8 {
            c = if c & 0x80 != 0 { c << 1 ^ 0x07 } else { c << 1 };
        }
    }
    c
}

fn crc16(b: &[u8]) -> u16 {
    let mut c = 0u16;
    for &x in b {
        c ^= (x as u16) << 8;
        for _ in 0..8 {
            c = if c & 0x8000 != 0 { c << 1 ^ 0x8005 } else { c << 1 };
        }
    }
    c
}

/// A number written as FLAC writes a frame's number (UTF-8's way of writing a character).
fn coded(n: u64) -> Vec<u8> {
    if n < 0x80 {
        return vec![n as u8];
    }
    let mut cont = Vec::new();
    let mut v = n;
    loop {
        cont.push(0x80 | (v & 0x3F) as u8);
        v >>= 6;
        // what the first byte holds when `cont.len()` bytes follow it
        if v <= (0x7F >> (cont.len() + 1)) as u64 {
            break;
        }
    }
    let k = cont.len();
    let lead = !(0xFFu8 >> (k + 1)) | v as u8;
    let mut out = vec![lead];
    out.extend(cont.into_iter().rev());
    out
}

/// A FLAC file of `song` at `rate` (16 bits, two channels): a second of its tone fading in and
/// out, then quiet to its length; its comments, and `cover` as its front cover.
pub fn flac(song: &Song, cover: Option<&[u8]>, rate: u32) -> Vec<u8> {
    const BLOCK: u64 = 4096;
    let total = song.seconds as u64 * rate as u64;
    let mut f = b"fLaC".to_vec();
    let mut blocks: Vec<(u8, Vec<u8>)> = Vec::new();
    // STREAMINFO (8.2)
    let mut si = Vec::new();
    si.extend_from_slice(&(BLOCK as u16).to_be_bytes());
    si.extend_from_slice(&(BLOCK as u16).to_be_bytes());
    si.extend_from_slice(&[0; 6]);
    let packed: u64 = (rate as u64) << 44 | 1 << 41 | 15 << 36 | total;
    si.extend_from_slice(&packed.to_be_bytes());
    si.extend_from_slice(&[0; 16]);
    blocks.push((0, si));
    // VORBIS_COMMENT (8.6)
    let mut vc = Vec::new();
    let vendor = b"phai-music demo";
    vc.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
    vc.extend_from_slice(vendor);
    let fields: Vec<String> = [("TITLE", song.title.to_string()), ("ARTIST", song.artist.to_string()), ("ALBUM", song.album.to_string()), ("DATE", song.year.to_string()), ("GENRE", song.genre.to_string()), ("TRACKNUMBER", song.track.to_string())]
        .into_iter()
        .filter(|(_, v)| !v.is_empty() && v != "0")
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    vc.extend_from_slice(&(fields.len() as u32).to_le_bytes());
    for x in &fields {
        vc.extend_from_slice(&(x.len() as u32).to_le_bytes());
        vc.extend_from_slice(x.as_bytes());
    }
    blocks.push((4, vc));
    if let Some(png) = cover {
        blocks.push((6, picture(png)));
    }
    let last = blocks.len() - 1;
    for (i, (kind, body)) in blocks.iter().enumerate() {
        f.push(kind | if i == last { 0x80 } else { 0 });
        f.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
        f.extend_from_slice(body);
    }
    // frames (9): two independent channels, 16 bits, the rate from STREAMINFO
    let tone_end = (rate as u64).min(total);
    let mut start = 0u64;
    let mut n = 0u64;
    while start < total {
        let len = BLOCK.min(total - start);
        let mut fr = vec![0xFF, 0xF8];
        let bs = if len == BLOCK { 12 } else { 7 };
        fr.push(bs << 4);
        fr.push(1 << 4 | 4 << 1);
        fr.extend(coded(n));
        if bs == 7 {
            fr.extend_from_slice(&((len - 1) as u16).to_be_bytes());
        }
        fr.push(crc8(&fr));
        for ch in 0..2 {
            if start < tone_end {
                fr.push(0x02); // verbatim
                for i in start..start + len {
                    let t = i as f32 / rate as f32;
                    let fade = (t * 8.0).min(1.0) * ((1.0 - t) * 8.0).clamp(0.0, 1.0);
                    let wobble = if ch == 0 { 1.0 } else { 1.003 };
                    let v = (fade * 6000.0 * (std::f32::consts::TAU * song.tone * wobble * t).sin()) as i16;
                    fr.extend_from_slice(&v.to_be_bytes());
                }
            } else {
                fr.push(0x00); // constant
                fr.extend_from_slice(&0i16.to_be_bytes());
            }
        }
        let c = crc16(&fr);
        fr.extend_from_slice(&c.to_be_bytes());
        f.extend(fr);
        start += len;
        n += 1;
    }
    f
}

/// A FLAC PICTURE block's body (8.8) for a PNG front cover.
pub fn picture(png: &[u8]) -> Vec<u8> {
    let (w, h) = if png.len() >= 24 { (u32::from_be_bytes([png[16], png[17], png[18], png[19]]), u32::from_be_bytes([png[20], png[21], png[22], png[23]])) } else { (0, 0) };
    let mut b = Vec::new();
    b.extend_from_slice(&3u32.to_be_bytes());
    b.extend_from_slice(&9u32.to_be_bytes());
    b.extend_from_slice(b"image/png");
    b.extend_from_slice(&0u32.to_be_bytes());
    for v in [w, h, 32, 0] {
        b.extend_from_slice(&v.to_be_bytes());
    }
    b.extend_from_slice(&(png.len() as u32).to_be_bytes());
    b.extend_from_slice(png);
    b
}

fn crc32(b: &[u8]) -> u32 {
    let mut c = !0u32;
    for &x in b {
        c ^= x as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    !c
}

/// A PNG of `w` x `h` RGB pixels (8 bits each): the rows filtered with none, in a zlib stream of
/// stored blocks (RFC 1950, RFC 1951 3.2.4).
pub fn png(w: u32, h: u32, rgb: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity((w as usize * 3 + 1) * h as usize);
    for row in rgb.chunks_exact(w as usize * 3).take(h as usize) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0x01];
    let mut chunks = raw.chunks(65_535).peekable();
    while let Some(c) = chunks.next() {
        z.push(if chunks.peek().is_none() { 1 } else { 0 });
        z.extend_from_slice(&(c.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(c.len() as u16)).to_le_bytes());
        z.extend_from_slice(c);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + x as u32) % 65_521;
        b = (b + a) % 65_521;
    }
    z.extend_from_slice(&(b << 16 | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8], body: &[u8]| {
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        let mut c = kind.to_vec();
        c.extend_from_slice(body);
        out.extend_from_slice(&c);
        out.extend_from_slice(&crc32(&c).to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}

/// A cover of `px` square: a gradient of two colours chosen by `seed`, with a sun and bamboo.
pub fn cover(px: u32, seed: u32) -> Vec<u8> {
    let palettes: [((f32, f32, f32), (f32, f32, f32)); 5] = [((16., 92., 74.), (170., 220., 150.)), ((40., 40., 110.), (240., 150., 110.)), ((120., 30., 60.), (250., 210., 120.)), ((20., 70., 120.), (150., 220., 240.)), ((70., 50., 30.), (230., 200., 150.))];
    let (a, b) = palettes[seed as usize % palettes.len()];
    let mut rgb = Vec::with_capacity((px * px * 3) as usize);
    let s = px as f32;
    for y in 0..px {
        for x in 0..px {
            let (fx, fy) = (x as f32 / s, y as f32 / s);
            let k = (fy * 0.8 + fx * 0.2).clamp(0.0, 1.0);
            let mut c = [a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k, a.2 + (b.2 - a.2) * k];
            // a sun
            let d = ((fx - 0.68).powi(2) + (fy - 0.32).powi(2)).sqrt();
            if d < 0.14 {
                c = [255.0, 236.0, 190.0];
            }
            // stalks of bamboo
            for (i, sx) in [0.18f32, 0.27, 0.40].iter().enumerate() {
                let sway = (fy * 3.0 + seed as f32 + i as f32).sin() * 0.02;
                if (fx - sx - sway).abs() < 0.018 && (fy * 9.0 + i as f32).fract() > 0.06 {
                    c = [20.0, 60.0 + i as f32 * 20.0, 40.0];
                }
            }
            rgb.extend(c.iter().map(|v| v.clamp(0.0, 255.0) as u8));
        }
    }
    png(px, px, &rgb)
}

/// Base64 (RFC 4648 4), with its padding.
#[cfg(test)]
pub fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            if k <= c.len() {
                s.push(A[(n >> (18 - 6 * k)) as usize & 63] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

/// The demo's songs: three albums of made-up artists, Thai and English, one title very long.
pub const SONGS: [Song; 12] = [
    Song { title: "ลมหนาวที่ดอยสูง", artist: "วงใบไผ่", album: "ฤดูหนาว", year: "2568", track: 1, genre: "ลูกกรุง", seconds: 214, tone: 392.0 },
    Song { title: "หมอกยามเช้า", artist: "วงใบไผ่", album: "ฤดูหนาว", year: "2568", track: 2, genre: "ลูกกรุง", seconds: 187, tone: 440.0 },
    Song { title: "ไฟในเตา", artist: "วงใบไผ่", album: "ฤดูหนาว", year: "2568", track: 3, genre: "ลูกกรุง", seconds: 243, tone: 349.2 },
    Song { title: "ดาวเหนือคืนเดือนมืด", artist: "วงใบไผ่", album: "ฤดูหนาว", year: "2568", track: 4, genre: "ลูกกรุง", seconds: 201, tone: 329.6 },
    Song { title: "ทะเลยามเย็น", artist: "ดาวประกาย", album: "ชายหาด", year: "2567", track: 1, genre: "ป๊อป", seconds: 198, tone: 523.3 },
    Song { title: "คลื่นกระทบฝั่ง", artist: "ดาวประกาย", album: "ชายหาด", year: "2567", track: 2, genre: "ป๊อป", seconds: 225, tone: 493.9 },
    Song { title: "เพลงรักริมทะเลที่ยาวมากจนต้องตัดให้พอดีกับช่องของรายการเพลงไม่ล้นออกไปนอกหน้าต่าง", artist: "ดาวประกาย", album: "ชายหาด", year: "2567", track: 3, genre: "ป๊อป", seconds: 262, tone: 587.3 },
    Song { title: "Morning Rain", artist: "Bamboo Breeze", album: "Green Hours", year: "2024", track: 1, genre: "Acoustic", seconds: 176, tone: 261.6 },
    Song { title: "Paper Lanterns", artist: "Bamboo Breeze", album: "Green Hours", year: "2024", track: 2, genre: "Acoustic", seconds: 209, tone: 293.7 },
    Song { title: "River Song", artist: "Bamboo Breeze", album: "Green Hours", year: "2024", track: 3, genre: "Acoustic", seconds: 233, tone: 311.1 },
    Song { title: "Slow Tea", artist: "Bamboo Breeze", album: "Green Hours", year: "2024", track: 4, genre: "Acoustic", seconds: 195, tone: 277.2 },
    Song { title: "ฝนแรก", artist: "ดาวประกาย", album: "ชายหาด", year: "2567", track: 4, genre: "ป๊อป", seconds: 181, tone: 440.0 },
];

/// The demo folder written in `dir`: each album in its artist's folder, a WAV with no tags at the
/// top, a damaged FLAC and an MP3 among them. How many files.
pub fn write(dir: &Path) -> std::io::Result<usize> {
    let mut n = 0;
    let covers: Vec<(&str, Vec<u8>)> = ["ฤดูหนาว", "ชายหาด", "Green Hours"].iter().enumerate().map(|(i, a)| (*a, cover(256, i as u32))).collect();
    for s in &SONGS {
        let d = dir.join(s.artist).join(s.album);
        std::fs::create_dir_all(&d)?;
        let art = covers.iter().find(|c| c.0 == s.album).map(|c| c.1.as_slice());
        std::fs::write(d.join(format!("{:02} {}.flac", s.track, s.title.chars().take(40).collect::<String>())), flac(s, art, 44_100))?;
        n += 1;
    }
    // a WAV with no tags: its name is its title
    let mut wav = Vec::new();
    let rate = 22_050u32;
    let samples: Vec<i16> = (0..rate * 2).map(|i| ((i as f32 / rate as f32 * 330.0 * std::f32::consts::TAU).sin() * 4000.0) as i16).collect();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + samples.len() as u32 * 2).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(samples.len() as u32 * 2).to_le_bytes());
    for s in samples {
        wav.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(dir.join("เสียงระฆัง.wav"), wav)?;
    // a FLAC cut off half way (a copy that did not finish)
    let whole = flac(&SONGS[1], None, 44_100);
    std::fs::write(dir.join("ไฟล์เสีย.flac"), &whole[..whole.len() / 3])?;
    // an MP3: its tags, then 3 s of silent frames (MPEG-1 Layer III, 128 kbit/s, 44.1 kHz: 417 bytes each,
    // side information all zero, so each frame is silence by itself)
    let mut mp3 = b"ID3\x03\0\0\0\0\0\x1d".to_vec();
    let title = "เพลง MP3";
    mp3.extend_from_slice(b"TIT2");
    mp3.extend_from_slice(&(title.len() as u32 + 1).to_be_bytes());
    mp3.extend_from_slice(&[0, 0, 3]);
    mp3.extend_from_slice(title.as_bytes());
    for _ in 0..115 {
        mp3.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x44]);
        mp3.extend(std::iter::repeat_n(0u8, 417 - 4));
    }
    std::fs::write(dir.join("เพลง MP3.mp3"), mp3)?;
    Ok(n + 3)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The demo's FLAC is FLAC: phai-audio decodes it to the length it says, and its cover is a PNG
    /// phai-image reads.
    #[test]
    fn the_demo_is_real_flac_and_png() {
        let s = SONGS[0];
        let f = flac(&s, Some(&cover(16, 0)), 8_000);
        let d = phai_audio::flac::decode(&f).unwrap();
        assert_eq!((d.rate, d.channels, d.bits), (8_000, 2, 16));
        assert_eq!(d.samples.len(), 2 * 8_000 * s.seconds as usize);
        assert!(d.samples[..16_000].iter().any(|v| v.abs() > 1000), "a tone at first");
        assert!(d.samples[16_002..].iter().all(|v| *v == 0), "quiet after");
        let img = phai_image::decode(&cover(40, 3)).unwrap();
        assert_eq!((img.width, img.height), (40, 40));
        for n in [0u64, 127, 128, 2047, 2048, 65_535, 65_536, 1 << 30] {
            let c = coded(n);
            let ones = c[0].leading_ones() as usize;
            assert_eq!(c.len(), if n < 128 { 1 } else { ones }, "{n}");
        }
        assert_eq!(base64("ไผ่".as_bytes()), "4LmE4Lic4LmI");
    }
}
