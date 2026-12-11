//! A PNG writer for looking at decoded frames (stored deflate blocks: no compression needed).

use super::super::Frame;

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut c = kind.to_vec();
    c.extend_from_slice(data);
    out.extend_from_slice(&c);
    out.extend_from_slice(&crc32(&c).to_be_bytes());
}

/// An RGB PNG of w x h from `rgb` (3 bytes a pixel).
pub fn png(w: usize, h: usize, rgb: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(h * (w * 3 + 1));
    for y in 0..h {
        raw.push(0);
        raw.extend_from_slice(&rgb[y * w * 3..(y + 1) * w * 3]);
    }
    let mut z = vec![0x78, 0x01];
    let mut chunks = raw.chunks(65535).peekable();
    while let Some(c) = chunks.next() {
        z.push(chunks.peek().is_none() as u8);
        z.extend_from_slice(&(c.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(c.len() as u16)).to_le_bytes());
        z.extend_from_slice(c);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// A frame as an RGB PNG (BT.709, limited range, scaled to 8 bits), at most 960 wide.
pub fn frame_png(f: &Frame) -> Vec<u8> {
    let step = (f.width as usize).div_ceil(960).max(1);
    let (w, h) = (f.width as usize / step, f.height as usize / step);
    let shift = f.bit_depth - 8;
    let (cw, _) = f.plane_size(1);
    let mut rgb = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        for x in 0..w {
            let (sx, sy) = (x * step, y * step);
            let yv = (f.planes[0][sy * f.width as usize + sx] >> shift) as f32;
            let cx = sx >> f.subsampling_x as usize;
            let cy = sy >> f.subsampling_y as usize;
            let u = (f.planes[1][cy * cw + cx] >> shift) as f32 - 128.0;
            let v = (f.planes[2][cy * cw + cx] >> shift) as f32 - 128.0;
            let yy = (yv - 16.0) * 1.164;
            let r = yy + 1.793 * v;
            let g = yy - 0.213 * u - 0.533 * v;
            let b = yy + 2.112 * u;
            for c in [r, g, b] {
                rgb.push(c.clamp(0.0, 255.0) as u8);
            }
        }
    }
    png(w, h, &rgb)
}
