//! The decoded picture hash SEI message (H.265 D.2.20, D.3.20): MD5 (RFC 1321), CRC and
//! checksum over each colour component of the decoded picture (before cropping).

/// The hash of one component, as D.3.20 computes it for `hash_type`: MD5's 16 bytes, CRC's 2 or
/// the checksum's 4 (big-endian, as the SEI message carries them).
pub fn component(hash_type: u8, samples: &[u16], width: usize, depth: u32) -> Vec<u8> {
    let wide = depth > 8;
    match hash_type {
        0 => {
            let mut data = Vec::with_capacity(samples.len() * if wide { 2 } else { 1 });
            for &s in samples {
                data.push(s as u8);
                if wide {
                    data.push((s >> 8) as u8);
                }
            }
            md5(&data).to_vec()
        }
        1 => {
            let mut crc: u32 = 0xFFFF;
            let mut byte = |b: u8| {
                for i in 0..8 {
                    let msb = (crc >> 15) & 1;
                    let bit = (b >> (7 - i)) as u32 & 1;
                    crc = (((crc << 1) + bit) & 0xFFFF) ^ (msb * 0x1021);
                }
            };
            for &s in samples {
                byte(s as u8);
                if wide {
                    byte((s >> 8) as u8);
                }
            }
            byte(0);
            byte(0);
            (crc as u16).to_be_bytes().to_vec()
        }
        _ => {
            let mut sum: u32 = 0;
            for (i, &s) in samples.iter().enumerate() {
                let (x, y) = ((i % width) as u32, (i / width) as u32);
                let mask = (x & 0xFF) ^ (y & 0xFF) ^ (x >> 8) ^ (y >> 8);
                sum = sum.wrapping_add((s as u32 & 0xFF) ^ mask);
                if wide {
                    sum = sum.wrapping_add((s as u32 >> 8) ^ mask);
                }
            }
            sum.to_be_bytes().to_vec()
        }
    }
}

/// MD5 of `data` (RFC 1321 section 3; phai-crypto's, Phai's own).
pub fn md5(data: &[u8]) -> [u8; 16] {
    let t: [u32; 64] = core::array::from_fn(|i| ((i as f64 + 1.0).sin().abs() * 4_294_967_296.0) as u32);
    const SHIFT: [[u32; 4]; 4] = [[7, 12, 17, 22], [5, 9, 14, 20], [4, 11, 16, 23], [6, 10, 15, 21]];
    let mut s = [0x6745_2301u32, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    let bits = (data.len() as u64).wrapping_mul(8);
    let mut tail = data[data.len() / 64 * 64..].to_vec();
    tail.push(0x80);
    while tail.len() % 64 != 56 {
        tail.push(0);
    }
    tail.extend_from_slice(&bits.to_le_bytes());
    for chunk in data.as_chunks::<64>().0.iter().chain(tail.as_chunks::<64>().0.iter()) {
        let x: [u32; 16] = core::array::from_fn(|i| u32::from_le_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]));
        let [mut a, mut b, mut c, mut d] = s;
        for i in 0..64 {
            let (f, k) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((b & d) | (c & !d), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let n = b.wrapping_add(a.wrapping_add(f).wrapping_add(t[i]).wrapping_add(x[k]).rotate_left(SHIFT[i / 16][i % 4]));
            a = d;
            d = c;
            c = b;
            b = n;
        }
        s = [s[0].wrapping_add(a), s[1].wrapping_add(b), s[2].wrapping_add(c), s[3].wrapping_add(d)];
    }
    let mut out = [0u8; 16];
    for (i, w) in s.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
    }
    out
}
