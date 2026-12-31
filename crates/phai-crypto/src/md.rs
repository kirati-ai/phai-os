//! MD4 (RFC 1320) and MD5 (RFC 1321), and HMAC-MD5 (RFC 2104): old hashes, broken for
//! signatures, kept only because NTLM (MS-NLMP) is built on them and Windows' file sharing
//! (SMB, phai-smb) still signs in with NTLM. Never use them for anything new.

use alloc::vec::Vec;

/// The four 32-bit words of state and the message cut into 64-byte blocks, as both hashes do.
fn run(data: &[u8], mut state: [u32; 4], block: fn(&mut [u32; 4], &[u32; 16])) -> [u8; 16] {
    let bits = (data.len() as u64).wrapping_mul(8);
    let mut tail = data[data.len() / 64 * 64..].to_vec();
    tail.push(0x80);
    while tail.len() % 64 != 56 {
        tail.push(0);
    }
    tail.extend_from_slice(&bits.to_le_bytes());
    let whole = &data[..data.len() / 64 * 64];
    for chunk in whole.chunks_exact(64).chain(tail.chunks_exact(64)) {
        let x: [u32; 16] = core::array::from_fn(|i| u32::from_le_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]));
        block(&mut state, &x);
    }
    let mut out = [0u8; 16];
    for (i, w) in state.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
    }
    out
}

const START: [u32; 4] = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];

/// MD4 of `data` (RFC 1320 section 3).
pub fn md4(data: &[u8]) -> [u8; 16] {
    fn block(s: &mut [u32; 4], x: &[u32; 16]) {
        let [mut a, mut b, mut c, mut d] = *s;
        let f = |x: u32, y: u32, z: u32| (x & y) | (!x & z);
        let g = |x: u32, y: u32, z: u32| (x & y) | (x & z) | (y & z);
        let h = |x: u32, y: u32, z: u32| x ^ y ^ z;
        // round 1
        for i in 0..4 {
            let k = 4 * i;
            a = a.wrapping_add(f(b, c, d)).wrapping_add(x[k]).rotate_left(3);
            d = d.wrapping_add(f(a, b, c)).wrapping_add(x[k + 1]).rotate_left(7);
            c = c.wrapping_add(f(d, a, b)).wrapping_add(x[k + 2]).rotate_left(11);
            b = b.wrapping_add(f(c, d, a)).wrapping_add(x[k + 3]).rotate_left(19);
        }
        // round 2
        for k in 0..4 {
            let r = 0x5a82_7999u32;
            a = a.wrapping_add(g(b, c, d)).wrapping_add(x[k]).wrapping_add(r).rotate_left(3);
            d = d.wrapping_add(g(a, b, c)).wrapping_add(x[k + 4]).wrapping_add(r).rotate_left(5);
            c = c.wrapping_add(g(d, a, b)).wrapping_add(x[k + 8]).wrapping_add(r).rotate_left(9);
            b = b.wrapping_add(g(c, d, a)).wrapping_add(x[k + 12]).wrapping_add(r).rotate_left(13);
        }
        // round 3
        for k in [0usize, 2, 1, 3] {
            let r = 0x6ed9_eba1u32;
            a = a.wrapping_add(h(b, c, d)).wrapping_add(x[k]).wrapping_add(r).rotate_left(3);
            d = d.wrapping_add(h(a, b, c)).wrapping_add(x[k + 8]).wrapping_add(r).rotate_left(9);
            c = c.wrapping_add(h(d, a, b)).wrapping_add(x[k + 4]).wrapping_add(r).rotate_left(11);
            b = b.wrapping_add(h(c, d, a)).wrapping_add(x[k + 12]).wrapping_add(r).rotate_left(15);
        }
        s[0] = s[0].wrapping_add(a);
        s[1] = s[1].wrapping_add(b);
        s[2] = s[2].wrapping_add(c);
        s[3] = s[3].wrapping_add(d);
    }
    run(data, START, block)
}

/// MD5's table T[i] = floor(2^32 * |sin(i + 1)|) (RFC 1321 section 3.4); verified against `sin`
/// in `sha1_tests` below so `md5` needs neither `OnceLock` nor `std`'s `f64::sin`.
const MD5_T: [u32; 64] = [
    0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
    0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
    0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
    0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
    0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
    0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
    0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
    0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
];

fn md5_t() -> &'static [u32; 64] {
    &MD5_T
}

fn md5_block(s: &mut [u32; 4], x: &[u32; 16]) {
    const SHIFT: [[u32; 4]; 4] = [[7, 12, 17, 22], [5, 9, 14, 20], [4, 11, 16, 23], [6, 10, 15, 21]];
    let t = md5_t();
    let [mut a, mut b, mut c, mut d] = *s;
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
    s[0] = s[0].wrapping_add(a);
    s[1] = s[1].wrapping_add(b);
    s[2] = s[2].wrapping_add(c);
    s[3] = s[3].wrapping_add(d);
}

/// MD5 of `data` (RFC 1321 section 3).
pub fn md5(data: &[u8]) -> [u8; 16] {
    run(data, START, md5_block)
}

/// Bytes as they come, given on in whole blocks of 64.
#[derive(Clone)]
struct Blocks {
    held: [u8; 64],
    used: usize,
    length: u64,
}

impl Blocks {
    const NEW: Blocks = Blocks { held: [0; 64], used: 0, length: 0 };

    fn update(&mut self, mut data: &[u8], block: &mut dyn FnMut(&[u8; 64])) {
        self.length = self.length.wrapping_add(data.len() as u64);
        if self.used > 0 {
            let n = data.len().min(64 - self.used);
            self.held[self.used..self.used + n].copy_from_slice(&data[..n]);
            self.used += n;
            data = &data[n..];
            if self.used < 64 {
                return;
            }
            block(&self.held);
            self.used = 0;
        }
        let mut c = data.chunks_exact(64);
        for b in &mut c {
            if let Ok(b) = b.try_into() {
                block(b);
            }
        }
        let r = c.remainder();
        self.held[..r.len()].copy_from_slice(r);
        self.used = r.len();
    }

    /// The end: 0x80, zeros, the length in bits as its 8 bytes.
    fn finish(&mut self, length: fn(u64) -> [u8; 8], block: &mut dyn FnMut(&[u8; 64])) {
        let bits = length(self.length.wrapping_mul(8));
        let mut end = [0u8; 72];
        end[0] = 0x80;
        let zeros = (119 - self.used) % 64 + 1;
        end[zeros..zeros + 8].copy_from_slice(&bits);
        self.update(&end[..zeros + 8], block);
    }
}

/// MD5 over a stream of bytes, for `md5sum`: a file of any size in little memory. Against an accident only, never an attacker.
#[derive(Clone)]
pub struct Md5 {
    state: [u32; 4],
    blocks: Blocks,
}

impl Default for Md5 {
    fn default() -> Md5 {
        Md5 { state: START, blocks: Blocks::NEW }
    }
}

fn little(b: &[u8; 64]) -> [u32; 16] {
    core::array::from_fn(|i| u32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]]))
}

impl Md5 {
    pub fn update(&mut self, data: &[u8]) {
        let s = &mut self.state;
        self.blocks.update(data, &mut |b| md5_block(s, &little(b)));
    }

    pub fn finish(mut self) -> [u8; 16] {
        let s = &mut self.state;
        self.blocks.finish(u64::to_le_bytes, &mut |b| md5_block(s, &little(b)));
        let mut out = [0u8; 16];
        for (o, w) in out.chunks_exact_mut(4).zip(self.state) {
            o.copy_from_slice(&w.to_le_bytes());
        }
        out
    }
}

/// HMAC-MD5 (RFC 2104): NTLMv2's whole key and proof scheme (MS-NLMP 3.3.2).
pub fn hmac_md5(key: &[u8], data: &[u8]) -> [u8; 16] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..16].copy_from_slice(&md5(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
    inner.extend_from_slice(data);
    let mut outer: Vec<u8> = k.iter().map(|b| b ^ 0x5c).collect();
    outer.extend_from_slice(&md5(&inner));
    md5(&outer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hex;

    #[test]
    fn md4_by_rfc_1320_a5() {
        let cases = [
            ("", "31d6cfe0d16ae931b73c59d7e0c089c0"),
            ("a", "bde52cb31de33e46245e05fbdbd6fb24"),
            ("abc", "a448017aaf21d8525fc10ae87aa6729d"),
            ("message digest", "d9130a8164549fe818874806e1c7014b"),
            ("abcdefghijklmnopqrstuvwxyz", "d79e1c308aa5bbcdeea8ed63df412da9"),
            ("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789", "043f8582f241db351ce627e153e7f0e4"),
            ("12345678901234567890123456789012345678901234567890123456789012345678901234567890", "e33b4ddc9c38f2199c3e7b164fcc0536"),
        ];
        for (m, want) in cases {
            assert_eq!(hex(&md4(m.as_bytes())), want, "{m:?}");
        }
    }

    #[test]
    fn md5_by_rfc_1321_a5() {
        let cases = [
            ("", "d41d8cd98f00b204e9800998ecf8427e"),
            ("a", "0cc175b9c0f1b6a831c399e269772661"),
            ("abc", "900150983cd24fb0d6963f7d28e17f72"),
            ("message digest", "f96b697d7cb7938d525a2f31aaf161d0"),
            ("abcdefghijklmnopqrstuvwxyz", "c3fcd3d76192e4007dfb496cca67e13b"),
            ("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789", "d174ab98d277d9f5a5611c2c9f419d9f"),
            ("12345678901234567890123456789012345678901234567890123456789012345678901234567890", "57edf4a22be3c955ac49da2e2107b67a"),
        ];
        for (m, want) in cases {
            assert_eq!(hex(&md5(m.as_bytes())), want, "{m:?}");
        }
        // lengths around the padding's edges (55, 56, 63, 64, 65 bytes), against Python's hashlib
        for (n, want) in [(55, "ef1772b6dff9a122358552954ad0df65"), (56, "3b0c8ac703f828b04c6c197006d17218"), (63, "b06521f39153d618550606be297466d5"), (64, "014842d480b571495a4a0363793f7367"), (65, "c743a45e0d2e6a95cb859adae0248435")] {
            assert_eq!(hex(&md5(&vec![b'a'; n])), want, "{n} bytes");
        }
    }

    #[test]
    fn in_pieces_as_in_one() {
        assert_eq!(hex(&sha1(b"abc")), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(hex(&sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        let data: Vec<u8> = (0..700u32).map(|i| (i * 7 + i / 13) as u8).collect();
        for n in 0..300 {
            for piece in [1, 3, 63, 64, 65, 200] {
                let (mut m, mut s) = (Md5::default(), Sha1::default());
                for c in data[..n].chunks(piece) {
                    m.update(c);
                    s.update(c);
                }
                assert_eq!(m.finish(), md5(&data[..n]), "{n} by {piece}");
                assert_eq!(s.finish(), sha1(&data[..n]), "{n} by {piece}");
            }
        }
        // FIPS 180's million a's
        let mut s = Sha1::default();
        (0..1000).for_each(|_| s.update(&[b'a'; 1000]));
        assert_eq!(hex(&s.finish()), "34aa973cd4c4daa4f61eeb2bdbad27316534016f");
    }

    #[test]
    fn hmac_md5_by_rfc_2202() {
        assert_eq!(hex(&hmac_md5(&[0x0b; 16], b"Hi There")), "9294727a3638bb1c13f48ef8158bfc9d");
        assert_eq!(hex(&hmac_md5(b"Jefe", b"what do ya want for nothing?")), "750c783e6ab0b503eaa86e310a5db738");
        assert_eq!(hex(&hmac_md5(&[0xaa; 16], &[0xdd; 50])), "56be34521d144c88dbb8c733f0e8b3f6");
        // a key longer than the block: hashed first
        assert_eq!(hex(&hmac_md5(&[0xaa; 80], b"Test Using Larger Than Block-Size Key - Hash Key First")), "6b1ab7fe4bd7bf8f0b62e6ce61b9d0cd");
    }
}

fn sha1_block(h: &mut [u32; 5], chunk: &[u8; 64]) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = *h;
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5a82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ed9_eba1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1b_bcdc_u32),
                _ => (b ^ c ^ d, 0xca62_c1d6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
}

/// SHA-1 digest (FIPS 180-4 section 6.1), for HMAC-SHA-1 in HOTP/TOTP (lifted from phai-vpn's totp.rs) and `sha1sum`.
pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h = Sha1::default();
    h.update(data);
    h.finish()
}

/// SHA-1 over a stream of bytes, for `sha1sum`: against an accident only, never an attacker.
#[derive(Clone)]
pub struct Sha1 {
    state: [u32; 5],
    blocks: Blocks,
}

impl Default for Sha1 {
    fn default() -> Sha1 {
        Sha1 { state: [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476, 0xc3d2_e1f0], blocks: Blocks::NEW }
    }
}

impl Sha1 {
    pub fn update(&mut self, data: &[u8]) {
        let s = &mut self.state;
        self.blocks.update(data, &mut |b| sha1_block(s, b));
    }

    pub fn finish(mut self) -> [u8; 20] {
        let s = &mut self.state;
        self.blocks.finish(u64::to_be_bytes, &mut |b| sha1_block(s, b));
        let mut out = [0u8; 20];
        for (o, w) in out.chunks_exact_mut(4).zip(self.state) {
            o.copy_from_slice(&w.to_be_bytes());
        }
        out
    }
}

/// HMAC (RFC 2104) over SHA-1: for HOTP/TOTP (RFC 4226, RFC 6238) alone; never for a signature or a new
/// protocol (docs/security.md rule 5). Lifted from phai-vpn's totp.rs.
pub fn hmac_sha1(key: &[u8], data: &[u8]) -> [u8; 20] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..20].copy_from_slice(&sha1(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner = Vec::with_capacity(64 + data.len());
    inner.extend(k.iter().map(|b| b ^ 0x36));
    inner.extend_from_slice(data);
    let ih = sha1(&inner);
    inner.fill(0);

    let mut outer = [0u8; 84];
    for i in 0..64 {
        outer[i] = k[i] ^ 0x5c;
    }
    k.fill(0);
    outer[64..84].copy_from_slice(&ih);
    let res = sha1(&outer);
    outer.fill(0);
    res
}

#[cfg(test)]
mod sha1_tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    #[test]
    fn sha1_from_fips_180_examples() {
        assert_eq!(hex(&sha1(b"abc")), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(hex(&sha1(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq")), "84983e441c3bd26ebaae4aa1f95129e5e54670f1");
        assert_eq!(hex(&sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
    }

    #[test]
    fn hmac_sha1_from_rfc_2202() {
        assert_eq!(hex(&hmac_sha1(&[0x0b; 20], b"Hi There")), "b617318655057264e28bc0b6fb378c8ef146be00");
        assert_eq!(hex(&hmac_sha1(b"Jefe", b"what do ya want for nothing?")), "effcdf6ae5eb2fa2d27416d5f184df9c259a7c79");
        assert_eq!(hex(&hmac_sha1(&[0xaa; 80], b"Test Using Larger Than Block-Size Key - Hash Key First")), "aa4ae5e15272d00e95705637ce8a3b55ed402112");
        for (i, &w) in MD5_T.iter().enumerate() {
            assert_eq!(w, ((i as f64 + 1.0).sin().abs() * 4_294_967_296.0) as u32, "MD5_T[{i}]");
        }
    }
}
