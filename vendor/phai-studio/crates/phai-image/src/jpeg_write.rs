//! Baseline sequential DCT JPEG writer (ITU-T T.81 / ISO/IEC 10918-1, Annex K tables).
//!
//! - 4:4:4 YCbCr (`SOF0`, 3 components, 1x1 sampling).
//! - Straight RGBA input; transparent pixels are composited over white (`255, 255, 255`) before
//!   encoding, since JPEG has no alpha channel.
//! - Zero `unsafe`.

use crate::{Error, Image};

/// The widest and the tallest a JPEG can say it is (T.81 B.2.2: 16 bits each).
pub const MOST_SIDE: usize = 65_535;

/// Natural-order to zigzag index map (ITU-T T.81 Figure A.6).
const ZIGZAG: [usize; 64] = [
    0,  1,  8, 16,  9,  2,  3, 10,
   17, 24, 32, 25, 18, 11,  4,  5,
   12, 19, 26, 33, 40, 48, 41, 34,
   27, 20, 13,  6,  7, 14, 21, 28,
   35, 42, 49, 56, 57, 50, 43, 36,
   29, 22, 15, 23, 30, 37, 44, 51,
   58, 59, 52, 45, 38, 31, 39, 46,
   53, 60, 61, 54, 47, 55, 62, 63,
];

/// Standard Annex K luminance quantization table (Table K.1).
const STD_Q_LUMA: [u8; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61,
    12, 12, 14, 19, 26, 58, 60, 55,
    14, 13, 16, 24, 40, 57, 69, 56,
    14, 17, 22, 29, 51, 87, 80, 62,
    18, 22, 37, 56, 68,109,103, 77,
    24, 35, 55, 64, 81,104,113, 92,
    49, 64, 78, 87,103,121,120,101,
    72, 92, 95, 98,112,100,103, 99,
];

/// Standard Annex K chrominance quantization table (Table K.2).
const STD_Q_CHROMA: [u8; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99,
    18, 21, 26, 66, 99, 99, 99, 99,
    24, 26, 56, 99, 99, 99, 99, 99,
    47, 66, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
];

// Standard Annex K Huffman tables (Tables K.3–K.6).
const DC_LUMA_BITS: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const DC_LUMA_VALS: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const DC_CHROMA_BITS: [u8; 16] = [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0];
const DC_CHROMA_VALS: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];

const AC_LUMA_BITS: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7d];
const AC_LUMA_VALS: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07,
    0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0,
    0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28,
    0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49,
    0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69,
    0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
    0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7,
    0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5,
    0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2,
    0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];

const AC_CHROMA_BITS: [u8; 16] = [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77];
const AC_CHROMA_VALS: [u8; 162] = [
    0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71,
    0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xa1, 0xb1, 0xc1, 0x09, 0x23, 0x33, 0x52, 0xf0,
    0x15, 0x62, 0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34, 0xe1, 0x25, 0xf1, 0x17, 0x18, 0x19, 0x1a, 0x26,
    0x27, 0x28, 0x29, 0x2a, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48,
    0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68,
    0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87,
    0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5,
    0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3,
    0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda,
    0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];

fn build_huff(bits: &[u8; 16], vals: &[u8]) -> [(u16, u8); 256] {
    let mut table = [(0u16, 0u8); 256];
    let mut code = 0u16;
    let mut vi = 0usize;
    for (len_m1, &cnt) in bits.iter().enumerate() {
        let len = (len_m1 + 1) as u8;
        for _ in 0..cnt {
            if vi < vals.len() {
                table[vals[vi] as usize] = (code, len);
                vi += 1;
            }
            code += 1;
        }
        code <<= 1;
    }
    table
}

fn scale_qtable(base: &[u8; 64], quality: u8) -> [u8; 64] {
    let q = quality.clamp(1, 100) as i32;
    let scale = if q < 50 { 5000 / q } else { 200 - q * 2 };
    let mut out = [1u8; 64];
    for i in 0..64 {
        let v = (i32::from(base[i]) * scale + 50) / 100;
        out[i] = v.clamp(1, 255) as u8;
    }
    out
}

/// Byte-stuffing JPEG bitstream writer (`0xFF` -> `0xFF 0x00`).
struct BitWriter<'a> {
    out: &'a mut Vec<u8>,
    buf: u32,
    bits: u32,
}

impl<'a> BitWriter<'a> {
    fn new(out: &'a mut Vec<u8>) -> Self {
        Self { out, buf: 0, bits: 0 }
    }

    #[inline]
    fn write(&mut self, val: u32, len: u8) {
        if len == 0 { return; }
        let mask = (1u32 << len) - 1;
        self.buf = (self.buf << len) | (val & mask);
        self.bits += u32::from(len);
        while self.bits >= 8 {
            self.bits -= 8;
            let byte = (self.buf >> self.bits) as u8;
            self.out.push(byte);
            if byte == 0xFF {
                self.out.push(0x00);
            }
        }
    }

    fn finish(&mut self) {
        if self.bits > 0 {
            let pad = 8 - self.bits;
            self.write((1u32 << pad) - 1, pad as u8);
        }
    }
}

fn fdct8x8(block: &[f32; 64]) -> [f32; 64] {
    static COS_TAB: std::sync::OnceLock<[[f32; 8]; 8]> = std::sync::OnceLock::new();
    let cos_tab = COS_TAB.get_or_init(|| {
        const PI: f32 = core::f32::consts::PI;
        let mut t = [[0.0f32; 8]; 8];
        for u in 0..8 {
            for x in 0..8 {
                t[u][x] = (((2 * x + 1) * u) as f32 * PI / 16.0).cos();
            }
        }
        t
    });
    let mut tmp = [0.0f32; 64];
    for y in 0..8 {
        for u in 0..8 {
            let mut sum = 0.0f32;
            for x in 0..8 {
                sum += block[y * 8 + x] * cos_tab[u][x];
            }
            let cu = if u == 0 { 0.707_106_77 } else { 1.0 };
            tmp[y * 8 + u] = 0.5 * cu * sum;
        }
    }
    let mut out = [0.0f32; 64];
    for u in 0..8 {
        for v in 0..8 {
            let mut sum = 0.0f32;
            for y in 0..8 {
                sum += tmp[y * 8 + u] * cos_tab[v][y];
            }
            let cv = if v == 0 { 0.707_106_77 } else { 1.0 };
            out[v * 8 + u] = 0.5 * cv * sum;
        }
    }
    out
}

fn magnitude_cat(v: i32) -> (u8, u32) {
    if v == 0 {
        return (0, 0);
    }
    let abs = v.unsigned_abs();
    let cat = (32 - abs.leading_zeros()) as u8;
    let bits = if v > 0 { abs } else { (1u32 << cat) - 1 - abs };
    (cat, bits)
}

fn encode_block(
    bw: &mut BitWriter<'_>,
    samples: &[f32; 64],
    qtable: &[u8; 64],
    prev_dc: &mut i32,
    dc_huff: &[(u16, u8); 256],
    ac_huff: &[(u16, u8); 256],
) {
    let dct = fdct8x8(samples);
    let mut zz = [0i32; 64];
    for i in 0..64 {
        let idx = ZIGZAG[i];
        zz[i] = (dct[idx] / f32::from(qtable[idx])).round() as i32;
    }

    let dc_diff = zz[0] - *prev_dc;
    *prev_dc = zz[0];
    let (dc_cat, dc_bits) = magnitude_cat(dc_diff);
    let (code, clen) = dc_huff[dc_cat as usize];
    bw.write(u32::from(code), clen);
    bw.write(dc_bits, dc_cat);

    let mut run = 0usize;
    for &coef in &zz[1..64] {
        if coef == 0 {
            run += 1;
        } else {
            while run >= 16 {
                let (zc, zl) = ac_huff[0xF0];
                bw.write(u32::from(zc), zl);
                run -= 16;
            }
            // Annex K's AC table ends at 10 bits (T.81 F.1.2.2.1): a value past it would have no code.
            let (cat, bits) = magnitude_cat(coef.clamp(-1023, 1023));
            let sym = ((run as u8) << 4) | cat;
            let (ac, al) = ac_huff[sym as usize];
            bw.write(u32::from(ac), al);
            bw.write(bits, cat);
            run = 0;
        }
    }
    if run > 0 {
        let (eob, el) = ac_huff[0x00];
        bw.write(u32::from(eob), el);
    }
}

/// Encodes `img` (straight RGBA) to a baseline 4:4:4 JPEG, `quality` 1 to 100 (outside it, the nearer end; 85 is a good
/// one for a photo). Transparent pixels are composited over white. An error, never a picture cut short: a side of nothing
/// or past [`MOST_SIDE`], or pixels that are not `width` x `height`.
pub fn encode(img: &Image, quality: u8) -> Result<Vec<u8>, Error> {
    let (w, h) = (img.width, img.height);
    if w == 0 || h == 0 {
        return Err(Error::Bad("a picture of no pixels cannot be a JPEG"));
    }
    if w > MOST_SIDE || h > MOST_SIDE {
        return Err(Error::Bad("a JPEG is at most 65535 pixels wide and tall"));
    }
    if w.checked_mul(h).and_then(|n| n.checked_mul(4)) != Some(img.rgba.len()) {
        return Err(Error::Bad("the pixels are not as many as the picture's size says"));
    }
    let qluma = scale_qtable(&STD_Q_LUMA, quality);
    let qchroma = scale_qtable(&STD_Q_CHROMA, quality);
    let dc_l = build_huff(&DC_LUMA_BITS, &DC_LUMA_VALS);
    let dc_c = build_huff(&DC_CHROMA_BITS, &DC_CHROMA_VALS);
    let ac_l = build_huff(&AC_LUMA_BITS, &AC_LUMA_VALS);
    let ac_c = build_huff(&AC_CHROMA_BITS, &AC_CHROMA_VALS);

    let mut out = Vec::with_capacity((w * h) / 2 + 1024);

    // SOI + APP0 (JFIF 1.01)
    out.extend_from_slice(&[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10]);
    out.extend_from_slice(b"JFIF\0\x01\x01\x00\x00\x01\x00\x01\x00\x00");

    // DQT (table 0 = luma, table 1 = chroma, stored in zigzag order)
    for (id, qt) in [(0u8, &qluma), (1u8, &qchroma)] {
        out.extend_from_slice(&[0xFF, 0xDB, 0x00, 0x43, id]);
        for &zi in &ZIGZAG {
            out.push(qt[zi]);
        }
    }

    // SOF0 (baseline DCT, 8-bit, 3 components, 1x1 sampling)
    out.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 8]);
    out.extend_from_slice(&(h as u16).to_be_bytes());
    out.extend_from_slice(&(w as u16).to_be_bytes());
    out.extend_from_slice(&[3, 1, 0x11, 0, 2, 0x11, 1, 3, 0x11, 1]);

    // DHT
    for (hdr, bits, vals) in [
        (0x00u8, &DC_LUMA_BITS, &DC_LUMA_VALS[..]),
        (0x01u8, &DC_CHROMA_BITS, &DC_CHROMA_VALS[..]),
        (0x10u8, &AC_LUMA_BITS, &AC_LUMA_VALS[..]),
        (0x11u8, &AC_CHROMA_BITS, &AC_CHROMA_VALS[..]),
    ] {
        let len = (3 + 16 + vals.len()) as u16;
        out.extend_from_slice(&[0xFF, 0xC4]);
        out.extend_from_slice(&len.to_be_bytes());
        out.push(hdr);
        out.extend_from_slice(bits);
        out.extend_from_slice(vals);
    }

    // SOS
    out.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x0C, 3, 1, 0x00, 2, 0x11, 3, 0x11, 0x00, 0x3F, 0x00]);

    let mut bw = BitWriter::new(&mut out);
    let (mut prev_y, mut prev_cb, mut prev_cr) = (0i32, 0i32, 0i32);
    let (mut by, mut bcb, mut bcr) = ([0.0f32; 64], [0.0f32; 64], [0.0f32; 64]);

    let mcu_y = h.div_ceil(8);
    let mcu_x = w.div_ceil(8);
    for my in 0..mcu_y {
        for mx in 0..mcu_x {
            for dy in 0..8 {
                let py = (my * 8 + dy).min(h - 1);
                for dx in 0..8 {
                    let px = (mx * 8 + dx).min(w - 1);
                    let off = (py * img.width + px) * 4;
                    let a = f32::from(img.rgba[off + 3]) / 255.0;
                    let over_white = |v: u8| f32::from(v) * a + 255.0 * (1.0 - a);
                    let (r, g, b) = (over_white(img.rgba[off]), over_white(img.rgba[off + 1]), over_white(img.rgba[off + 2]));
                    let idx = dy * 8 + dx;
                    by[idx] = 0.299 * r + 0.587 * g + 0.114 * b - 128.0;
                    bcb[idx] = -0.168_736 * r - 0.331_264 * g + 0.5 * b;
                    bcr[idx] = 0.5 * r - 0.418_688 * g - 0.081_312 * b;
                }
            }
            encode_block(&mut bw, &by, &qluma, &mut prev_y, &dc_l, &ac_l);
            encode_block(&mut bw, &bcb, &qchroma, &mut prev_cb, &dc_c, &ac_c);
            encode_block(&mut bw, &bcr, &qchroma, &mut prev_cr, &dc_c, &ac_c);
        }
    }
    bw.finish();
    out.extend_from_slice(&[0xFF, 0xD9]); // EOI
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jpeg_write_roundtrips_through_phai_image_jpeg_decode() {
        let mut rgba = vec![0u8; 32 * 24 * 4];
        for y in 0..24 {
            for x in 0..32 {
                let i = (y * 32 + x) * 4;
                rgba[i] = (x * 8) as u8;
                rgba[i + 1] = (y * 10) as u8;
                rgba[i + 2] = 160;
                // Half-transparent corner should composite toward white.
                rgba[i + 3] = if x < 8 && y < 8 { 0 } else { 255 };
            }
        }
        let img = Image { width: 32, height: 24, rgba };
        let jpg = encode(&img, 90).unwrap();
        assert!(jpg.starts_with(&[0xFF, 0xD8]));
        assert!(jpg.ends_with(&[0xFF, 0xD9]));
        let dec = crate::jpeg::decode_with(&jpg, crate::MOST_PIXELS).expect("valid baseline JPEG");
        assert_eq!(dec.width, 32);
        assert_eq!(dec.height, 24);
        // Transparent pixel (2, 2) must be near white in JPEG.
        let i = (2 * 32 + 2) * 4;
        assert!(dec.rgba[i] > 240 && dec.rgba[i + 1] > 240 && dec.rgba[i + 2] > 240);
    }

    #[test]
    fn jpeg_write_roundtrips_odd_and_large_sizes() {
        for (w, h) in [(1usize, 1usize), (7, 9), (15, 13), (64, 48), (127, 65)] {
            let mut rgba = vec![0u8; w * h * 4];
            for y in 0..h {
                for x in 0..w {
                    let i = (y * w + x) * 4;
                    rgba[i] = ((x * 13 + y * 5) & 255) as u8;
                    rgba[i + 1] = ((y * 17 + 33) & 255) as u8;
                    rgba[i + 2] = ((x * 7 + 120) & 255) as u8;
                    rgba[i + 3] = 255;
                }
            }
            let img = Image { width: w, height: h, rgba };
            let jpg = encode(&img, 85).unwrap();
            let dec = crate::jpeg::decode_with(&jpg, crate::MOST_PIXELS)
                .unwrap_or_else(|e| panic!("{w}x{h} decode failed: {e:?}"));
            assert_eq!((dec.width, dec.height), (w, h));
        }
    }

    /// How far the colours are from the ones given, at most, over the whole picture.
    fn furthest(a: &Image, b: &Image) -> u8 {
        a.rgba.iter().zip(&b.rgba).map(|(x, y)| x.abs_diff(*y)).max().unwrap()
    }

    #[test]
    fn the_colours_come_back() {
        // flat colours, one a block, and a soft slope: near the same at quality 100
        let (w, h) = (64, 40);
        let flat = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [0, 0, 0], [255, 255, 255], [245, 130, 32], [18, 140, 80], [127, 127, 127]];
        let mut rgba = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let c = if y < 24 { flat[x / 8] } else { [(x * 4) as u8, (y * 6) as u8, 90] };
                rgba.extend([c[0], c[1], c[2], 255]);
            }
        }
        let img = Image { width: w, height: h, rgba };
        let back = |q| crate::jpeg::decode_with(&encode(&img, q).unwrap(), crate::MOST_PIXELS).unwrap();
        assert!(furthest(&img, &back(100)) <= 4, "{}", furthest(&img, &back(100)));
        assert!(encode(&img, 30).unwrap().len() < encode(&img, 95).unwrap().len());
        assert_eq!(encode(&img, 0), encode(&img, 1));
        assert_eq!(encode(&img, 255), encode(&img, 100));
    }

    #[test]
    fn the_hardest_blocks_have_codes() {
        // black against white in every pattern that makes one coefficient the largest, and pixels at random
        let mut seed = 1u32;
        for kind in 0..20usize {
            let mut rgba = Vec::new();
            for i in 0..64 * 64usize {
                let (x, y) = (i % 64, i / 64);
                let on = match kind {
                    0..8 => ((2 * (x % 8) + 1) as f32 * kind as f32 * std::f32::consts::PI / 16.0).cos() >= 0.0,
                    8..16 => ((2 * (y % 8) + 1) as f32 * (kind - 8) as f32 * std::f32::consts::PI / 16.0).cos() >= 0.0,
                    _ => {
                        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                        seed >> 31 == 1
                    }
                };
                // whole blocks turned over now and then, so the DC swings from end to end as well
                let v = if on != ((x / 8 + y / 8) % 2 == 1) { 255 } else { 0 };
                rgba.extend(if kind % 2 == 0 { [v, v, v, 255] } else { [v, 0, 255 - v, 255] });
            }
            let img = Image { width: 64, height: 64, rgba };
            let back = crate::jpeg::decode_with(&encode(&img, 100).unwrap(), crate::MOST_PIXELS).unwrap();
            assert!(furthest(&img, &back) <= 6, "{kind}: {}", furthest(&img, &back));
        }
    }

    #[test]
    fn what_a_jpeg_cannot_hold_is_refused() {
        let of = |width, height, n| encode(&Image { width, height, rgba: vec![0; n] }, 85);
        assert!(of(0, 5, 0).is_err() && of(5, 0, 0).is_err());
        assert!(of(MOST_SIDE + 1, 1, (MOST_SIDE + 1) * 4).is_err());
        assert!(of(MOST_SIDE, 1, MOST_SIDE * 4).is_ok());
        assert!(of(4, 4, 63).is_err() && of(4, 4, 68).is_err() && of(usize::MAX, 2, 8).is_err());
    }

    /// For other readers: `PHAI_JPEG_OUT=FOLDER cargo test -p phai-image --release writes_for_others -- --ignored`.
    #[test]
    #[ignore = "writes files for another program to read"]
    fn writes_for_others() {
        let dir = std::path::PathBuf::from(std::env::var_os("PHAI_JPEG_OUT").expect("PHAI_JPEG_OUT"));
        for (w, h) in [(1usize, 1usize), (7, 9), (127, 65), (1920, 1080)] {
            let rgba = (0..w * h).flat_map(|i| [(i % w * 255 / w) as u8, (i / w * 255 / h) as u8, 90, 255]).collect();
            let img = Image { width: w, height: h, rgba };
            let t = std::time::Instant::now();
            let jpg = encode(&img, 95).unwrap();
            println!("{w}x{h}: {} bytes, {:?}", jpg.len(), t.elapsed());
            std::fs::write(dir.join(format!("{w}x{h}.jpg")), jpg).unwrap();
            std::fs::write(dir.join(format!("{w}x{h}.rgba")), &img.rgba).unwrap();
        }
    }
}
