//! AES (FIPS 197) and GCM (NIST SP 800-38D): TLS_AES_128_GCM_SHA256, the cipher every TLS 1.3
//! server must accept (RFC 8446 9.1).
//!
//! Constant time, with no table ("bitsliced"): the state is held as bit planes (plane i holds
//! bit i of every byte, one byte per lane of a u64) from the first round key to the last, so a
//! lookup indexed by a secret byte, which a cache can tell, never happens. The S-box is Boyar and
//! Peralta's circuit of 113 gates, checked against FIPS 197 5.1.1's definition (the inverse in
//! GF(2^8), then the affine map) for every byte; ShiftRows and MixColumns are turns and masks of
//! the planes. Up to four blocks go through at once (CTR, XTS); nothing branches on the state or
//! the key (docs/cert/phai-crypto.md 2).

use alloc::vec::Vec;

/// a b in GF(2^8), eight steps whatever the bytes, by masks rather than branches (a is the
/// state, a secret: phai-ssh's audit, 2026-12-09).
fn gmul(mut a: u8, mut b: u8) -> u8 {
    let mut p = 0u8;
    for _ in 0..8 {
        p ^= a & crate::hidden(b & 1).wrapping_neg();
        let hi = a >> 7;
        a = (a << 1) ^ (0x1b & crate::hidden(hi).wrapping_neg());
        b >>= 1;
    }
    p
}

/// Bit planes: plane i, lane j = bit i of byte j (up to 64 bytes).
type Planes = [u64; 8];

/// The 8x8 bit matrix in a u64 (row k = byte k, bit b of it at 8k + b) transposed: bit 8k + b
/// goes to 8b + k (Hacker's Delight 7-3, three swaps of blocks across the diagonal).
#[inline(always)]
fn transpose8(mut x: u64) -> u64 {
    let t = (x ^ (x >> 7)) & 0x00aa_00aa_00aa_00aa;
    x ^= t ^ (t << 7);
    let t = (x ^ (x >> 14)) & 0x0000_cccc_0000_cccc;
    x ^= t ^ (t << 14);
    let t = (x ^ (x >> 28)) & 0x0000_0000_f0f0_f0f0;
    x ^= t ^ (t << 28);
    x
}

/// Bytes (at most 64) to planes: each 8 bytes transposed, its row i is plane i's 8 lanes.
#[inline(always)]
fn pack(bytes: &[u8]) -> Planes {
    let mut p = [0u64; 8];
    for (g, chunk) in bytes.chunks(8).enumerate() {
        let mut w = [0u8; 8];
        w[..chunk.len()].copy_from_slice(chunk);
        let t = transpose8(u64::from_le_bytes(w)).to_le_bytes();
        for (i, plane) in p.iter_mut().enumerate() {
            *plane |= (t[i] as u64) << (8 * g);
        }
    }
    p
}

/// Planes back to bytes (as many as `out` has).
#[inline(always)]
fn unpack(p: &Planes, out: &mut [u8]) {
    for (g, chunk) in out.chunks_mut(8).enumerate() {
        let t: [u8; 8] = core::array::from_fn(|i| (p[i] >> (8 * g)) as u8);
        let w = transpose8(u64::from_le_bytes(t)).to_le_bytes();
        chunk.copy_from_slice(&w[..chunk.len()]);
    }
}

/// The S-box on every lane (FIPS 197 5.1.1).
#[inline(always)]
fn plane_sbox(x: &Planes) -> Planes {
    plane_sbox_circuit(x)
}

/// The S-box as one circuit of 113 gates (32 AND, 77 XOR, 4 XNOR): J. Boyar and R. Peralta,
/// "A depth-16 circuit for the AES S-box" (2011), its top linear layer, the shared inversion in
/// the middle, and the bottom layer that holds the affine map. U0 and S0 are the bytes' top
/// bits. Checked against FIPS 197's definition for all 256 bytes (the tests below).
#[inline(always)]
fn plane_sbox_circuit(x: &Planes) -> Planes {
    let (u0, u1, u2, u3, u4, u5, u6, u7) = (x[7], x[6], x[5], x[4], x[3], x[2], x[1], x[0]);
    // top linear layer
    let t1 = u0 ^ u3;
    let t2 = u0 ^ u5;
    let t3 = u0 ^ u6;
    let t4 = u3 ^ u5;
    let t5 = u4 ^ u6;
    let t6 = t1 ^ t5;
    let t7 = u1 ^ u2;
    let t8 = u7 ^ t6;
    let t9 = u7 ^ t7;
    let t10 = t6 ^ t7;
    let t11 = u1 ^ u5;
    let t12 = u2 ^ u5;
    let t13 = t3 ^ t4;
    let t14 = t6 ^ t11;
    let t15 = t5 ^ t11;
    let t16 = t5 ^ t12;
    let t17 = t9 ^ t16;
    let t18 = u3 ^ u7;
    let t19 = t7 ^ t18;
    let t20 = t1 ^ t19;
    let t21 = u6 ^ u7;
    let t22 = t7 ^ t21;
    let t23 = t2 ^ t22;
    let t24 = t2 ^ t10;
    let t25 = t20 ^ t17;
    let t26 = t3 ^ t16;
    let t27 = t1 ^ t12;
    let d = u7;
    // the nonlinear middle
    let m1 = t13 & t6;
    let m2 = t23 & t8;
    let m3 = t14 ^ m1;
    let m4 = t19 & d;
    let m5 = m4 ^ m1;
    let m6 = t3 & t16;
    let m7 = t22 & t9;
    let m8 = t26 ^ m6;
    let m9 = t20 & t17;
    let m10 = m9 ^ m6;
    let m11 = t1 & t15;
    let m12 = t4 & t27;
    let m13 = m12 ^ m11;
    let m14 = t2 & t10;
    let m15 = m14 ^ m11;
    let m16 = m3 ^ m2;
    let m17 = m5 ^ t24;
    let m18 = m8 ^ m7;
    let m19 = m10 ^ m15;
    let m20 = m16 ^ m13;
    let m21 = m17 ^ m15;
    let m22 = m18 ^ m13;
    let m23 = m19 ^ t25;
    let m24 = m22 ^ m23;
    let m25 = m22 & m20;
    let m26 = m21 ^ m25;
    let m27 = m20 ^ m21;
    let m28 = m23 ^ m25;
    let m29 = m28 & m27;
    let m30 = m26 & m24;
    let m31 = m20 & m23;
    let m32 = m27 & m31;
    let m33 = m27 ^ m25;
    let m34 = m21 & m22;
    let m35 = m24 & m34;
    let m36 = m24 ^ m25;
    let m37 = m21 ^ m29;
    let m38 = m32 ^ m33;
    let m39 = m23 ^ m30;
    let m40 = m35 ^ m36;
    let m41 = m38 ^ m40;
    let m42 = m37 ^ m39;
    let m43 = m37 ^ m38;
    let m44 = m39 ^ m40;
    let m45 = m42 ^ m41;
    let m46 = m44 & t6;
    let m47 = m40 & t8;
    let m48 = m39 & d;
    let m49 = m43 & t16;
    let m50 = m38 & t9;
    let m51 = m37 & t17;
    let m52 = m42 & t15;
    let m53 = m45 & t27;
    let m54 = m41 & t10;
    let m55 = m44 & t13;
    let m56 = m40 & t23;
    let m57 = m39 & t19;
    let m58 = m43 & t3;
    let m59 = m38 & t22;
    let m60 = m37 & t20;
    let m61 = m42 & t1;
    let m62 = m45 & t4;
    let m63 = m41 & t2;
    // bottom linear layer
    let l0 = m61 ^ m62;
    let l1 = m50 ^ m56;
    let l2 = m46 ^ m48;
    let l3 = m47 ^ m55;
    let l4 = m54 ^ m58;
    let l5 = m49 ^ m61;
    let l6 = m62 ^ l5;
    let l7 = m46 ^ l3;
    let l8 = m51 ^ m59;
    let l9 = m52 ^ m53;
    let l10 = m53 ^ l4;
    let l11 = m60 ^ l2;
    let l12 = m48 ^ m51;
    let l13 = m50 ^ l0;
    let l14 = m52 ^ m61;
    let l15 = m55 ^ l1;
    let l16 = m56 ^ l0;
    let l17 = m57 ^ l1;
    let l18 = m58 ^ l8;
    let l19 = m63 ^ l4;
    let l20 = l0 ^ l1;
    let l21 = l1 ^ l7;
    let l22 = l3 ^ l12;
    let l23 = l18 ^ l2;
    let l24 = l15 ^ l9;
    let l25 = l6 ^ l10;
    let l26 = l7 ^ l9;
    let l27 = l8 ^ l10;
    let l28 = l11 ^ l14;
    let l29 = l11 ^ l17;
    let s0 = l6 ^ l24;
    let s1 = !(l16 ^ l26);
    let s2 = !(l19 ^ l28);
    let s3 = l6 ^ l21;
    let s4 = l20 ^ l22;
    let s5 = l25 ^ l29;
    let s6 = !(l13 ^ l27);
    let s7 = !(l6 ^ l23);
    [s7, s6, s5, s4, s3, s2, s1, s0]
}

/// The inverse affine map with its constant: b = A^-1 (y + 0x63) = A^-1 y + 0x05, bit by bit
/// b_i = y_(i+2) + y_(i+5) + y_(i+7) + d_i (FIPS 197 5.3.2).
#[inline(always)]
fn plane_inv_affine(y: &Planes) -> Planes {
    core::array::from_fn(|i| {
        let d = ((0x05u8 >> i) & 1) as u64;
        y[(i + 2) % 8] ^ y[(i + 5) % 8] ^ y[(i + 7) % 8] ^ d.wrapping_neg()
    })
}

/// The inverse S-box (FIPS 197 5.3.2) from the S-box's circuit: S(w) = A w^-1 + c, so with
/// w = A^-1 (y + c), w^-1 = A^-1 (S(w) + c): the inverse affine map, the S-box, and it again.
#[inline(always)]
fn plane_inv_sbox(y: &Planes) -> Planes {
    plane_inv_affine(&plane_sbox(&plane_inv_affine(y)))
}

/// SubBytes on up to 64 bytes in place.
#[inline(always)]
fn sub_bytes(bytes: &mut [u8]) {
    let p = plane_sbox(&pack(bytes));
    unpack(&p, bytes);
}

/// InvSubBytes on up to 64 bytes in place (the cipher works on planes; the tests check the
/// inverse S-box byte by byte with it).
#[cfg(test)]
fn inv_sub_bytes(bytes: &mut [u8]) {
    let p = plane_inv_sbox(&pack(bytes));
    unpack(&p, bytes);
}

/// Lanes of one row in each 16-lane block: lane r + 4c is row r, column c.
const ROW: [u64; 4] = [0x1111_1111_1111_1111, 0x2222_2222_2222_2222, 0x4444_4444_4444_4444, 0x8888_8888_8888_8888];
const ALL_LANES: u64 = 0x0001_0001_0001_0001;

/// Each 16-lane block (one AES state) turned right by k lanes, k in 1..16 (public).
#[inline(always)]
fn rotr16(x: u64, k: u32) -> u64 {
    let low = (0xffffu64 >> k) * ALL_LANES;
    let high = ((0xffffu64 << (16 - k)) & 0xffff) * ALL_LANES;
    ((x >> k) & low) | ((x << (16 - k)) & high)
}

/// ShiftRows (FIPS 197 5.1.2) on every plane: row r turns left by r columns, i.e. lane
/// r + 4c takes lane r + 4(c + r).
#[inline(always)]
fn plane_shift_rows(p: &mut Planes) {
    for x in p.iter_mut() {
        *x = (*x & ROW[0]) | rotr16(*x & ROW[1], 4) | rotr16(*x & ROW[2], 8) | rotr16(*x & ROW[3], 12);
    }
}

/// InvShiftRows (FIPS 197 5.3.1): row r turns right by r columns.
#[inline(always)]
fn plane_inv_shift_rows(p: &mut Planes) {
    for x in p.iter_mut() {
        *x = (*x & ROW[0]) | rotr16(*x & ROW[1], 12) | rotr16(*x & ROW[2], 8) | rotr16(*x & ROW[3], 4);
    }
}

/// Within each column (4 lanes), the byte k rows further down: lane r takes lane r + k (mod 4).
#[inline(always)]
fn down(x: u64, k: u32) -> u64 {
    let low = (0xfu64 >> k) * 0x1111_1111_1111_1111;
    let high = ((0xfu64 << (4 - k)) & 0xf) * 0x1111_1111_1111_1111;
    ((x >> k) & low) | ((x << (4 - k)) & high)
}

/// xtime on planes: times x, then x^8 = x^4 + x^3 + x + 1 (FIPS 197 4.2.1).
#[inline(always)]
fn plane_xtime(z: &Planes) -> Planes {
    [z[7], z[0] ^ z[7], z[1], z[2] ^ z[7], z[3] ^ z[7], z[4], z[5], z[6]]
}

/// MixColumns (FIPS 197 5.1.3) on planes: a_r' = a_r + all + xtime(a_r + a_(r+1)), all the
/// column's four bytes added (2 a_r + 3 a_(r+1) + a_(r+2) + a_(r+3)).
#[inline(always)]
fn plane_mix_columns(p: &mut Planes) {
    let next: Planes = core::array::from_fn(|i| down(p[i], 1));
    let pair: Planes = core::array::from_fn(|i| p[i] ^ next[i]);
    let xt = plane_xtime(&pair);
    for i in 0..8 {
        let all = pair[i] ^ down(pair[i], 2);
        p[i] ^= all ^ xt[i];
    }
}

/// InvMixColumns (FIPS 197 5.3.3): each byte first gets {04}(a_r + a_(r+2)), then MixColumns.
#[inline(always)]
fn plane_inv_mix_columns(p: &mut Planes) {
    let half: Planes = core::array::from_fn(|i| p[i] ^ down(p[i], 2));
    let four = plane_xtime(&plane_xtime(&half));
    for i in 0..8 {
        p[i] ^= four[i];
    }
    plane_mix_columns(p);
}

/// An AES key, expanded: 128, 192 or 256 bits. Its round keys are wiped when it is dropped.
pub struct Aes {
    /// Each round key as planes, the same in all four 16-lane blocks.
    rk: Vec<Planes>,
}

impl Drop for Aes {
    fn drop(&mut self) {
        crate::wipe(self.rk.as_flattened_mut());
    }
}

impl Aes {
    /// The key expansion (FIPS 197 5.2) of a 16-, 24- or 32-byte key; any other length is the
    /// caller's mistake (a panic); [`Aes::try_new`] says None instead.
    pub fn new(key: &[u8]) -> Aes {
        Aes::try_new(key).expect("AES: a key of 16, 24 or 32 bytes")
    }

    /// The key expanded (FIPS 197 5.2), or None when it is not 16, 24 or 32 bytes. SubWord goes
    /// through the same planes as the state.
    pub fn try_new(key: &[u8]) -> Option<Aes> {
        let mut w = expand_key(key)?;
        let rk = w
            .chunks(4)
            .map(|c| {
                let bytes: [u8; 16] = core::array::from_fn(|i| c[i / 4][i % 4]);
                pack(&bytes).map(|x| x * ALL_LANES)
            })
            .collect();
        crate::zeroize(w.as_flattened_mut());
        Some(Aes { rk })
    }

    // (the key expansion itself is expand_key, below, shared with the AES-NI path)
}

/// The key expansion (FIPS 197 5.2): the words of every round key, 4 * (Nr + 1) of them, or None
/// for a key that is not 16, 24 or 32 bytes. The caller wipes what it is given.
pub(crate) fn expand_key(key: &[u8]) -> Option<Vec<[u8; 4]>> {
    {
        if !matches!(key.len(), 16 | 24 | 32) {
            return None;
        }
        let nk = key.len() / 4;
        let nr = nk + 6;
        // all its room at once: a Vec that grows leaves copies of the key in what it gave back
        let mut w: Vec<[u8; 4]> = Vec::with_capacity(4 * (nr + 1));
        w.extend(key.chunks(4).map(|c| [c[0], c[1], c[2], c[3]]));
        let mut rcon = 1u8;
        for i in nk..4 * (nr + 1) {
            let mut t = w[i - 1];
            if i % nk == 0 {
                t = [t[1], t[2], t[3], t[0]];
                sub_bytes(&mut t);
                t[0] ^= rcon;
                rcon = gmul(rcon, 2);
            } else if nk > 6 && i % nk == 4 {
                sub_bytes(&mut t);
            }
            let p = w[i - nk];
            w.push([p[0] ^ t[0], p[1] ^ t[1], p[2] ^ t[2], p[3] ^ t[3]]);
        }
        Some(w)
    }
}

impl Aes {
    /// One block encrypted (FIPS 197 5.1).
    pub fn encrypt(&self, block: &[u8; 16]) -> [u8; 16] {
        let mut st = *block;
        self.cipher(&mut st);
        st
    }

    /// One block decrypted: the inverse cipher (FIPS 197 5.3), for XTS (docs/disk-encryption.md).
    pub fn decrypt(&self, block: &[u8; 16]) -> [u8; 16] {
        let mut st = *block;
        self.inv_cipher(&mut st);
        st
    }

    /// Whole blocks encrypted in place, four at a time (their 64 bytes share one pass of the
    /// S-box): CTR and XTS, where blocks do not wait on each other. `data`'s length must be a
    /// multiple of 16.
    pub fn encrypt_blocks(&self, data: &mut [u8]) {
        assert!(data.len() % 16 == 0, "AES: whole 16-byte blocks");
        for chunk in data.chunks_mut(64) {
            self.cipher(chunk);
        }
    }

    /// Whole blocks decrypted in place, four at a time.
    pub fn decrypt_blocks(&self, data: &mut [u8]) {
        assert!(data.len() % 16 == 0, "AES: whole 16-byte blocks");
        for chunk in data.chunks_mut(64) {
            self.inv_cipher(chunk);
        }
    }

    /// The cipher on 1 to 4 blocks side by side: in planes from the first round key to the last
    /// (column-major state: lane r + 4c of each block's 16).
    fn cipher(&self, st: &mut [u8]) {
        let nr = self.rk.len() - 1;
        let mut p = pack(st);
        for (x, k) in p.iter_mut().zip(&self.rk[0]) {
            *x ^= k;
        }
        for round in 1..=nr {
            p = plane_sbox(&p);
            plane_shift_rows(&mut p);
            if round != nr {
                plane_mix_columns(&mut p);
            }
            for (x, k) in p.iter_mut().zip(&self.rk[round]) {
                *x ^= k;
            }
        }
        unpack(&p, st);
    }

    /// The inverse cipher on 1 to 4 blocks side by side (FIPS 197 5.3).
    fn inv_cipher(&self, st: &mut [u8]) {
        let nr = self.rk.len() - 1;
        let mut p = pack(st);
        for (x, k) in p.iter_mut().zip(&self.rk[nr]) {
            *x ^= k;
        }
        for round in (0..nr).rev() {
            plane_inv_shift_rows(&mut p);
            p = plane_inv_sbox(&p);
            for (x, k) in p.iter_mut().zip(&self.rk[round]) {
                *x ^= k;
            }
            if round != 0 {
                plane_inv_mix_columns(&mut p);
            }
        }
        unpack(&p, st);
    }
}

/// XTS-AES (IEEE 1619-2018; NIST SP 800-38E) on whole 16-byte blocks, as dm-crypt's
/// `aes-xts-plain64` uses it: the key is two AES keys of equal length (32 bytes for AES-128,
/// 64 for AES-256), the first for the data, the second for the tweak; `plain64`'s tweak is the
/// sector number, little-endian, in 16 bytes. Disk sectors are whole blocks, so ciphertext
/// stealing is not needed and lengths that are not are refused.
pub struct Xts {
    data: Aes,
    tweak: Aes,
}

impl Xts {
    /// None unless the key is 32 or 64 bytes.
    pub fn new(key: &[u8]) -> Option<Xts> {
        if key.len() != 32 && key.len() != 64 {
            return None;
        }
        let (k1, k2) = key.split_at(key.len() / 2);
        Some(Xts { data: Aes::new(k1), tweak: Aes::new(k2) })
    }

    /// The tweak of `plain64`'s IV for `sector`.
    pub fn plain64(sector: u64) -> [u8; 16] {
        let mut iv = [0u8; 16];
        iv[..8].copy_from_slice(&sector.to_le_bytes());
        iv
    }

    fn run(&self, iv: &[u8; 16], buf: &mut [u8], enc: bool) {
        assert!(buf.len() % 16 == 0, "XTS data unit must be whole 16-byte blocks");
        let mut t = u128::from_le_bytes(self.tweak.encrypt(iv));
        // four blocks at a time: their tweaks first (each the one before times alpha), then one
        // pass of the cipher over all four
        for chunk in buf.chunks_mut(64) {
            let mut tweaks = [[0u8; 16]; 4];
            for (tw, block) in tweaks.iter_mut().zip(chunk.chunks_exact_mut(16)) {
                *tw = t.to_le_bytes();
                for (b, x) in block.iter_mut().zip(*tw) {
                    *b ^= x;
                }
                // multiply by alpha in GF(2^128), little-endian (IEEE 1619 5.2)
                t = (t << 1) ^ (0x87 & crate::hidden(t >> 127).wrapping_neg());
            }
            if enc {
                self.data.encrypt_blocks(chunk);
            } else {
                self.data.decrypt_blocks(chunk);
            }
            for (tw, block) in tweaks.iter().zip(chunk.chunks_exact_mut(16)) {
                for (b, x) in block.iter_mut().zip(tw) {
                    *b ^= x;
                }
            }
        }
    }

    /// One data unit encrypted in place with tweak `iv`.
    pub fn encrypt(&self, iv: &[u8; 16], buf: &mut [u8]) {
        self.run(iv, buf, true)
    }

    /// One data unit decrypted in place with tweak `iv`.
    pub fn decrypt(&self, iv: &[u8; 16], buf: &mut [u8]) {
        self.run(iv, buf, false)
    }

    /// `buf` encrypted as dm-crypt's aes-xts-plain64 does: data units of `sector_size` bytes,
    /// the first at 512-byte sector `first`. The IV counts 512-byte sectors whatever the unit
    /// (dm-crypt without `iv_large_sectors`, as cryptsetup sets up LUKS2: tried on Alpine,
    /// crates/phai-luks/tools/interop.sh C), so a 4096-byte unit's IVs step by 8.
    pub fn encrypt_sectors(&self, first: u64, sector_size: usize, buf: &mut [u8]) {
        let step = (sector_size / 512).max(1) as u64;
        for (i, s) in buf.chunks_mut(sector_size).enumerate() {
            self.encrypt(&Xts::plain64(first + i as u64 * step), s);
        }
    }

    pub fn decrypt_sectors(&self, first: u64, sector_size: usize, buf: &mut [u8]) {
        let step = (sector_size / 512).max(1) as u64;
        for (i, s) in buf.chunks_mut(sector_size).enumerate() {
            self.decrypt(&Xts::plain64(first + i as u64 * step), s);
        }
    }
}

/// Multiplication in GF(2^128) as GCM defines it (SP 800-38D 6.3, bits reflected).
fn gf_mul(x: u128, y: u128) -> u128 {
    let mut z = 0u128;
    let mut v = y;
    // masks, not branches: x and v carry H, GHASH's secret key (phai-ssh's audit, 2026-12-09)
    for i in 0..128 {
        z ^= v & crate::hidden((x >> (127 - i)) & 1).wrapping_neg();
        let lsb = v & 1;
        v = (v >> 1) ^ ((0xe1u128 << 120) & crate::hidden(lsb).wrapping_neg());
    }
    z
}

/// GCM's field multiply, portable (for the differential test).
#[doc(hidden)]
pub fn gf_mul_portable(x: u128, y: u128) -> u128 {
    gf_mul(x, y)
}

fn ghash(h: u128, aad: &[u8], ct: &[u8]) -> u128 {
    let mut y = 0u128;
    for part in [aad, ct] {
        for chunk in part.chunks(16) {
            let mut b = [0u8; 16];
            b[..chunk.len()].copy_from_slice(chunk);
            y = gf_mul(y ^ u128::from_be_bytes(b), h);
        }
    }
    let lens = ((aad.len() as u128 * 8) << 64) | (ct.len() as u128 * 8);
    gf_mul(y ^ lens, h)
}

fn ctr(aes: &Aes, j0: [u8; 16], data: &mut [u8]) {
    let mut ctrv = u32::from_be_bytes([j0[12], j0[13], j0[14], j0[15]]);
    // four counter blocks at a time through one pass of the S-box
    for chunk in data.chunks_mut(64) {
        let mut ks = [0u8; 64];
        let blocks = chunk.len().div_ceil(16);
        for cb in ks[..16 * blocks].chunks_exact_mut(16) {
            ctrv = ctrv.wrapping_add(1);
            cb.copy_from_slice(&j0);
            cb[12..].copy_from_slice(&ctrv.to_be_bytes());
        }
        aes.encrypt_blocks(&mut ks[..16 * blocks]);
        for (b, k) in chunk.iter_mut().zip(ks) {
            *b ^= k;
        }
    }
}

fn tag(aes: &Aes, j0: [u8; 16], aad: &[u8], ct: &[u8]) -> [u8; 16] {
    let h = u128::from_be_bytes(aes.encrypt(&[0; 16]));
    let s = ghash(h, aad, ct);
    (u128::from_be_bytes(aes.encrypt(&j0)) ^ s).to_be_bytes()
}

fn j0(nonce: &[u8; 12]) -> [u8; 16] {
    let mut j = [0u8; 16];
    j[..12].copy_from_slice(nonce);
    j[15] = 1;
    j
}

/// The most bytes one GCM nonce encrypts: 2^32 - 2 blocks (SP 800-38D 5.2.1.1, 2^39 - 256 bits),
/// so the 32-bit counter after J0 never wraps.
pub const GCM_MAX_LEN: u64 = ((1u64 << 32) - 2) * 16;

/// AES-GCM sealing with a 96-bit nonce: ciphertext then the 16-byte tag. More than
/// [`GCM_MAX_LEN`] bytes is the caller's mistake (a panic: the key stream would repeat). On the
/// processor's AES and carry-less multiply when it has them (`aes_ni.rs`, std builds only), else portable.
pub fn gcm_seal(key: &[u8], nonce: &[u8; 12], aad: &[u8], plain: &[u8]) -> Vec<u8> {
    assert!(plain.len() as u64 <= GCM_MAX_LEN, "AES-GCM: more than 2^39 - 256 bits under one nonce");
    #[cfg(feature = "std")]
    if let Some(out) = crate::aes_ni::seal(key, &j0(nonce), aad, plain) {
        return out;
    }
    gcm_seal_portable(key, nonce, aad, plain)
}

/// [`gcm_seal`] on the portable constant-time code alone: the reference the AES-NI path is
/// tested against.
#[doc(hidden)]
pub fn gcm_seal_portable(key: &[u8], nonce: &[u8; 12], aad: &[u8], plain: &[u8]) -> Vec<u8> {
    assert!(plain.len() as u64 <= GCM_MAX_LEN, "AES-GCM: more than 2^39 - 256 bits under one nonce");
    let aes = Aes::new(key);
    let j = j0(nonce);
    let mut out = plain.to_vec();
    ctr(&aes, j, &mut out);
    let t = tag(&aes, j, aad, &out);
    out.extend_from_slice(&t);
    out
}

/// Opening: the plaintext, or None when the tag is wrong (or the key is not 16, 24 or 32 bytes).
pub fn gcm_open(key: &[u8], nonce: &[u8; 12], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    if sealed.len() < 16 || (sealed.len() - 16) as u64 > GCM_MAX_LEN {
        return None;
    }
    #[cfg(feature = "std")]
    {
        let (ct, t) = sealed.split_at(sealed.len() - 16);
        if let Some(answer) = crate::aes_ni::open(key, &j0(nonce), aad, ct, t) {
            return answer;
        }
    }
    gcm_open_portable(key, nonce, aad, sealed)
}

/// [`gcm_open`] on the portable code alone (the reference).
#[doc(hidden)]
pub fn gcm_open_portable(key: &[u8], nonce: &[u8; 12], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    if sealed.len() < 16 || (sealed.len() - 16) as u64 > GCM_MAX_LEN {
        return None;
    }
    let aes = Aes::try_new(key)?;
    let j = j0(nonce);
    let (ct, t) = sealed.split_at(sealed.len() - 16);
    let want = tag(&aes, j, aad, ct);
    if want.iter().zip(t).fold(0u8, |a, (x, y)| a | (x ^ y)) != 0 {
        return None;
    }
    let mut out = ct.to_vec();
    ctr(&aes, j, &mut out);
    Some(out)
}

/// AES-CCM (NIST SP 800-38C; RFC 3610): a nonce of 7 to 13 bytes, a tag of 4 to 16 (even);
/// SMB 3 uses 11 and 16. Sealing gives the ciphertext then the tag.
pub fn ccm_seal(key: &[u8], nonce: &[u8], aad: &[u8], plain: &[u8], tag_len: usize) -> Vec<u8> {
    assert!((7..=13).contains(&nonce.len()) && (4..=16).contains(&tag_len) && tag_len % 2 == 0);
    let aes = Aes::new(key);
    let t = ccm_mac(&aes, nonce, aad, plain, tag_len);
    let mut out = plain.to_vec();
    ccm_ctr(&aes, nonce, &mut out);
    let s0 = aes.encrypt(&ccm_block(nonce, 0));
    out.extend((0..tag_len).map(|i| t[i] ^ s0[i]));
    out
}

/// Opening CCM: the plaintext, or None when the tag is wrong (or the sizes cannot be).
pub fn ccm_open(key: &[u8], nonce: &[u8], aad: &[u8], sealed: &[u8], tag_len: usize) -> Option<Vec<u8>> {
    if !(7..=13).contains(&nonce.len()) || !(4..=16).contains(&tag_len) || tag_len % 2 != 0 || sealed.len() < tag_len {
        return None;
    }
    let aes = Aes::try_new(key)?;
    let (ct, t) = sealed.split_at(sealed.len() - tag_len);
    let mut out = ct.to_vec();
    ccm_ctr(&aes, nonce, &mut out);
    let want = ccm_mac(&aes, nonce, aad, &out, tag_len);
    let s0 = aes.encrypt(&ccm_block(nonce, 0));
    if (0..tag_len).fold(0u8, |a, i| a | (want[i] ^ s0[i] ^ t[i])) != 0 {
        return None;
    }
    Some(out)
}

/// The counter block A_i (SP 800-38C A.3): the size of the length field less one, the nonce, i.
fn ccm_block(nonce: &[u8], i: u64) -> [u8; 16] {
    let q = 15 - nonce.len();
    let mut a = [0u8; 16];
    a[0] = (q - 1) as u8;
    a[1..1 + nonce.len()].copy_from_slice(nonce);
    let be = i.to_be_bytes();
    a[16 - q.min(8)..].copy_from_slice(&be[8 - q.min(8)..]);
    a
}

fn ccm_ctr(aes: &Aes, nonce: &[u8], data: &mut [u8]) {
    for (g, chunk) in data.chunks_mut(64).enumerate() {
        let mut ks = [0u8; 64];
        let blocks = chunk.len().div_ceil(16);
        for (i, cb) in ks[..16 * blocks].chunks_exact_mut(16).enumerate() {
            cb.copy_from_slice(&ccm_block(nonce, (4 * g + i) as u64 + 1));
        }
        aes.encrypt_blocks(&mut ks[..16 * blocks]);
        for (b, k) in chunk.iter_mut().zip(ks) {
            *b ^= k;
        }
    }
}

/// CBC-MAC over B0, the associated data with its length, and the payload (SP 800-38C A.2).
fn ccm_mac(aes: &Aes, nonce: &[u8], aad: &[u8], plain: &[u8], tag_len: usize) -> [u8; 16] {
    let q = 15 - nonce.len();
    let mut b0 = [0u8; 16];
    b0[0] = (u8::from(!aad.is_empty()) << 6) | ((((tag_len - 2) / 2) as u8) << 3) | (q - 1) as u8;
    b0[1..1 + nonce.len()].copy_from_slice(nonce);
    let n = (plain.len() as u64).to_be_bytes();
    b0[16 - q.min(8)..].copy_from_slice(&n[8 - q.min(8)..]);
    let mut x = aes.encrypt(&b0);
    let absorb = |x: &mut [u8; 16], data: &[u8]| {
        for chunk in data.chunks(16) {
            for (a, b) in x.iter_mut().zip(chunk) {
                *a ^= b;
            }
            *x = aes.encrypt(x);
        }
    };
    if !aad.is_empty() {
        let mut a = if aad.len() < 0xff00 {
            (aad.len() as u16).to_be_bytes().to_vec()
        } else if (aad.len() as u64) < 1 << 32 {
            [&[0xff, 0xfe][..], &(aad.len() as u32).to_be_bytes()].concat()
        } else {
            [&[0xff, 0xff][..], &(aad.len() as u64).to_be_bytes()].concat()
        };
        a.extend_from_slice(aad);
        a.resize(a.len().div_ceil(16) * 16, 0);
        absorb(&mut x, &a);
    }
    // the payload, its last block padded with zeros
    let whole = plain.len() / 16 * 16;
    absorb(&mut x, &plain[..whole]);
    if whole < plain.len() {
        let mut last = [0u8; 16];
        last[..plain.len() - whole].copy_from_slice(&plain[whole..]);
        absorb(&mut x, &last);
    }
    x
}

/// AES in counter mode (SP 800-38A 6.5) with the whole 128-bit block as the counter, big-endian,
/// as OpenSSH's aes256-ctr counts (RFC 4344 4): `data` XORed with the key stream from `iv` on, in
/// place (encrypting and decrypting alike). None when the key is not AES's. The key stream is wiped.
pub fn ctr128(key: &[u8], iv: &[u8; 16], data: &mut [u8]) -> Option<()> {
    let aes = Aes::try_new(key)?;
    let mut counter = u128::from_be_bytes(*iv);
    let mut ks = [0u8; 64];
    for chunk in data.chunks_mut(64) {
        let blocks = chunk.len().div_ceil(16);
        for cb in ks[..16 * blocks].chunks_exact_mut(16) {
            cb.copy_from_slice(&counter.to_be_bytes());
            counter = counter.wrapping_add(1);
        }
        aes.encrypt_blocks(&mut ks[..16 * blocks]);
        for (b, k) in chunk.iter_mut().zip(ks) {
            *b ^= k;
        }
    }
    crate::zeroize(&mut ks);
    Some(())
}

/// AES-CBC decryption (SP 800-38A 6.2) and the PKCS #7 padding taken off (RFC 5652 6.3), as
/// PKCS #5's PBES2 encrypts: only to read old PKCS #12 files (PHS's openssl_pkcs12_read), never
/// to make anything new (docs/security.md section 5). None when the key is not AES's, the length
/// not whole blocks or the padding wrong (a wrong password, mostly). The padding is checked in
/// the same steps whatever it holds, and the plaintext wiped when it is refused.
pub fn cbc_decrypt(key: &[u8], iv: &[u8; 16], data: &[u8]) -> Option<Vec<u8>> {
    let aes = Aes::try_new(key)?;
    if data.is_empty() || data.len() % 16 != 0 {
        return None;
    }
    let mut out = data.to_vec();
    aes.decrypt_blocks(&mut out);
    for i in (0..out.len()).rev() {
        out[i] ^= if i < 16 { iv[i] } else { data[i - 16] };
    }
    // the last byte says how many: 1..=16, and that many bytes each hold it
    let pad = out[out.len() - 1];
    let mut bad = (pad == 0) as u8 | (pad > 16) as u8;
    let tail = &out[out.len() - 16..];
    for (j, &b) in tail.iter().rev().enumerate() {
        let inside = ((j as u8) < pad) as u8;
        bad |= inside & ((b != pad) as u8);
    }
    if bad != 0 {
        crate::zeroize(&mut out);
        return None;
    }
    let keep = out.len() - pad as usize;
    crate::zeroize(&mut out[keep..]);
    out.truncate(keep);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hex;

    #[test]
    fn wrong_key_sizes_are_refused() {
        for n in [0, 1, 15, 17, 20, 31, 33, 64] {
            assert!(Aes::try_new(&vec![7; n]).is_none(), "{n} bytes");
            assert_eq!(gcm_open(&vec![7; n], &[0; 12], &[], &[0; 32]), None);
            assert_eq!(ccm_open(&vec![7; n], &[1; 11], &[], &[0; 32], 16), None);
            assert_eq!(cbc_decrypt(&vec![7; n], &[0; 16], &[0; 32]), None);
        }
        assert!(std::panic::catch_unwind(|| Aes::new(&[0; 20])).is_err());
        // AES-192 (FIPS 197 C.2)
        let k: Vec<u8> = (0..24).collect();
        let pt: [u8; 16] = core::array::from_fn(|i| (i as u8) * 0x11);
        assert_eq!(hex(&Aes::try_new(&k).unwrap().encrypt(&pt)), "dda97ca4864cdfe06eaf70a0ec0d7191");
    }

    /// CTR-AES256 of SP 800-38A F.5.5 (four blocks; the counter's last byte goes over ff into the
    /// next byte), back again, a part that is not whole blocks, and a counter going round at 2^128.
    #[test]
    fn ctr128_of_sp800_38a() {
        let unhex = |s: &str| (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect::<Vec<u8>>();
        let key = unhex("603deb1015ca71be2b73aef0857d77811f352c073b6108d72d9810a30914dff4");
        let iv: [u8; 16] = unhex("f0f1f2f3f4f5f6f7f8f9fafbfcfdfeff").try_into().unwrap();
        let pt = unhex("6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e5130c81c46a35ce411e5fbc1191a0a52eff69f2445df4f9b17ad2b417be66c3710");
        let mut d = pt.clone();
        ctr128(&key, &iv, &mut d).unwrap();
        assert_eq!(hex(&d), "601ec313775789a5b7a7f504bbf3d228f443e3ca4d62b59aca84e990cacaf5c52b0930daa23de94ce87017ba2d84988ddfc9c58db67aada613c2dd08457941a6");
        ctr128(&key, &iv, &mut d).unwrap();
        assert_eq!(d, pt);
        let mut part = pt[..21].to_vec();
        ctr128(&key, &iv, &mut part).unwrap();
        assert_eq!(hex(&part), "601ec313775789a5b7a7f504bbf3d228f443e3ca4d");
        // at the top the counter goes round to zero, as a 128-bit number does
        let mut a = [0u8; 32];
        ctr128(&key, &[0xff; 16], &mut a).unwrap();
        let mut b = [0u8; 16];
        ctr128(&key, &[0; 16], &mut b).unwrap();
        assert_eq!(a[16..], b);
        assert!(ctr128(&[0; 20], &iv, &mut a).is_none());
    }

    /// AES-256-CBC of SP 800-38A F.2.6 (its first block) and of PHP 8.2's openssl
    /// (`openssl_encrypt(..., 'aes-256-cbc')`, PKCS #7 padded) decrypted; a wrong key, cut data and
    /// every wrong padding: None.
    #[test]
    fn cbc_decrypts_as_sp800_38a_and_openssl() {
        let h = |s: &str| -> Vec<u8> { (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect() };
        let key = h("603deb1015ca71be2b73aef0857d77811f352c073b6108d72d9810a30914dff4");
        let iv: [u8; 16] = h("000102030405060708090a0b0c0d0e0f").try_into().unwrap();
        let a = Aes::new(&key);
        let x: Vec<u8> = h("6bc1bee22e409f96e93d7e117393172a").iter().zip(iv.iter()).map(|(p, v)| p ^ v).collect();
        let c1 = a.encrypt(&x.clone().try_into().unwrap());
        assert_eq!(c1.to_vec(), h("f58c4c04d6e5f1ba779eabfb5f7bfbd6"));
        assert_eq!(a.decrypt(&c1).to_vec(), x);
        let php = h("89c29489531fce41fc3f526588d75cb05afd481ad5160b43b956637d73235744b528641ddd61ce983c0eaaea02d8fbbe80ef3cae94c05da7ed2b14d8c5fd9ba7");
        assert_eq!(cbc_decrypt(&key, &iv, &php).unwrap(), "ไผ่ PKCS#12 test, more than one block long.".as_bytes());
        let mut wrong = key.clone();
        wrong[0] ^= 1;
        assert_eq!(cbc_decrypt(&wrong, &iv, &php), None, "a wrong key's padding is wrong");
        assert_eq!(cbc_decrypt(&key, &iv, &php[..20]), None, "not whole blocks");
        assert_eq!(cbc_decrypt(&key, &iv, &[]), None, "nothing");
        // every padding byte from 0 to 255 in a last block made to decrypt to it
        for pad in 0..=255u8 {
            for fill in [pad, pad ^ 1] {
                let mut plain = [fill; 16];
                plain[15] = pad;
                let ct = a.encrypt(&core::array::from_fn(|i| plain[i] ^ iv[i]));
                let good = (1..=16).contains(&pad) && fill == pad;
                let got = cbc_decrypt(&key, &iv, &ct);
                if (1..=16).contains(&pad) && pad == 1 {
                    assert_eq!(got.map(|v| v.len()), Some(15), "pad 1 whatever comes before");
                } else {
                    assert_eq!(got.is_some(), good, "pad {pad}, fill {fill}");
                }
            }
        }
    }

    /// The S-box as FIPS 197 5.1.1 defines it, one byte at a time (x^254 by square-and-multiply,
    /// then the affine map): the reference the planes are checked against, for all 256 bytes.
    fn sbox_by_definition(x: u8) -> u8 {
        let mut inv = 1u8;
        let (mut p, mut e) = (x, 254u32);
        while e > 0 {
            if e & 1 == 1 {
                inv = gmul(inv, p);
            }
            p = gmul(p, p);
            e >>= 1;
        }
        inv ^ inv.rotate_left(1) ^ inv.rotate_left(2) ^ inv.rotate_left(3) ^ inv.rotate_left(4) ^ 0x63
    }

    #[test]
    fn the_planes_give_the_sbox_of_its_definition_for_every_byte() {
        // FIPS 197 figure 7's corners, and 5.1.1's example {53} -> {ed}
        let mut b = [0x00u8, 0x01, 0x53, 0xff];
        sub_bytes(&mut b);
        assert_eq!(b, [0x63, 0x7c, 0xed, 0x16]);
        // every byte, 64 lanes at a time and in shorter runs (1, 4, 16, 63 bytes)
        let all: Vec<u8> = (0..=255).collect();
        for n in [64, 63, 16, 4, 1] {
            for chunk in all.chunks(n) {
                let mut s = chunk.to_vec();
                sub_bytes(&mut s);
                let want: Vec<u8> = chunk.iter().map(|&x| sbox_by_definition(x)).collect();
                assert_eq!(s, want, "{n} lanes");
                inv_sub_bytes(&mut s);
                assert_eq!(s, chunk, "the inverse, {n} lanes");
            }
        }
    }

    #[test]
    fn the_circuit_is_the_sbox_for_every_byte() {
        let all: Vec<u8> = (0..=255).collect();
        for chunk in all.chunks(64) {
            let mut got = vec![0u8; 64];
            unpack(&plane_sbox_circuit(&pack(chunk)), &mut got);
            let want: Vec<u8> = chunk.iter().map(|&x| sbox_by_definition(x)).collect();
            assert_eq!(got, want);
        }
    }

    #[test]
    fn planes_pack_and_unpack_bit_by_bit() {
        let bytes: Vec<u8> = (0..64u32).map(|i| (i * 37 + 11) as u8).collect();
        let p = pack(&bytes);
        for (j, &b) in bytes.iter().enumerate() {
            for (i, plane) in p.iter().enumerate() {
                assert_eq!((plane >> j) & 1, ((b >> i) & 1) as u64, "byte {j} bit {i}");
            }
        }
        let mut back = vec![0u8; 64];
        unpack(&p, &mut back);
        assert_eq!(back, bytes);
    }

    #[test]
    fn four_blocks_at_once_are_four_blocks_one_by_one() {
        for key in [vec![1u8; 16], vec![2u8; 24], vec![3u8; 32]] {
            let aes = Aes::new(&key);
            let data: Vec<u8> = (0..112u32).map(|i| (i * 7) as u8).collect(); // 7 blocks: 4 + 3
            let mut many = data.clone();
            aes.encrypt_blocks(&mut many);
            for (i, b) in data.chunks(16).enumerate() {
                assert_eq!(aes.encrypt(b.try_into().unwrap()), many[16 * i..16 * i + 16], "block {i}");
            }
            aes.decrypt_blocks(&mut many);
            assert_eq!(many, data);
        }
    }

    #[test]
    fn fips197_examples() {
        // Appendix C.1 and C.3
        let pt: [u8; 16] = core::array::from_fn(|i| (i as u8) * 0x11);
        let k128: Vec<u8> = (0..16).collect();
        assert_eq!(hex(&Aes::new(&k128).encrypt(&pt)), "69c4e0d86a7b0430d8cdb78070b4c55a");
        let k256: Vec<u8> = (0..32).collect();
        assert_eq!(hex(&Aes::new(&k256).encrypt(&pt)), "8ea2b7ca516745bfeafc49904b496089");
    }

    #[test]
    fn gcm_spec_test_cases() {
        // the GCM specification's test cases 1 and 2 (zero key, zero nonce)
        assert_eq!(hex(&gcm_seal(&[0; 16], &[0; 12], &[], &[])), "58e2fccefa7e3061367f1d57a4e7455a");
        assert_eq!(hex(&gcm_seal(&[0; 16], &[0; 12], &[], &[0; 16])), "0388dace60b6a392f328c2b971b2fe78ab6e47d42cec13bdf53a67b21257bddf");
        let s = gcm_seal(&[3; 16], &[9; 12], b"aad", "ใบไผ่".as_bytes());
        assert_eq!(gcm_open(&[3; 16], &[9; 12], b"aad", &s).as_deref(), Some("ใบไผ่".as_bytes()));
        let mut bad = s.clone();
        bad[0] ^= 1;
        assert_eq!(gcm_open(&[3; 16], &[9; 12], b"aad", &bad), None);
    }

    #[test]
    fn ccm_sp800_38c_and_rfc3610() {
        let unhex = |t: &str| (0..t.len()).step_by(2).map(|i| u8::from_str_radix(&t[i..i + 2], 16).unwrap()).collect::<Vec<u8>>();
        let k = unhex("404142434445464748494a4b4c4d4e4f");
        let p = |a: u8, b: u8| (a..=b).collect::<Vec<u8>>();
        // SP 800-38C appendix C, examples 1 to 3
        assert_eq!(hex(&ccm_seal(&k, &p(0x10, 0x16), &p(0, 7), &p(0x20, 0x23), 4)), "7162015b4dac255d");
        assert_eq!(hex(&ccm_seal(&k, &p(0x10, 0x17), &p(0, 15), &p(0x20, 0x2f), 6)), "d2a1f0e051ea5f62081a7792073d593d1fc64fbfaccd");
        assert_eq!(hex(&ccm_seal(&k, &p(0x10, 0x1b), &p(0, 19), &p(0x20, 0x37), 8)), "e3b201a9f5b71a7a9b1ceaeccd97e70b6176aad9a4428aa5484392fbc1b09951");
        // RFC 3610 packet vector 1: a 13-byte nonce, 8 bytes in the clear before, an 8-byte tag
        let k3 = p(0xc0, 0xcf);
        let n3 = unhex("00000003020100a0a1a2a3a4a5");
        let sealed = ccm_seal(&k3, &n3, &p(0, 7), &p(8, 0x1e), 8);
        assert_eq!(hex(&sealed), "588c979a61c663d2f066d0c2c0f989806d5f6b61dac38417e8d12cfdf926e0");
        assert_eq!(ccm_open(&k3, &n3, &p(0, 7), &sealed, 8), Some(p(8, 0x1e)));
        // SMB 3's sizes, both ways; one bit changed anywhere: refused
        let s = ccm_seal(&[7; 16], &[1; 11], &[2; 32], "ปล้องไผ่".as_bytes(), 16);
        assert_eq!(ccm_open(&[7; 16], &[1; 11], &[2; 32], &s, 16).as_deref(), Some("ปล้องไผ่".as_bytes()));
        for at in [0, s.len() - 1] {
            let mut bad = s.clone();
            bad[at] ^= 1;
            assert_eq!(ccm_open(&[7; 16], &[1; 11], &[2; 32], &bad, 16), None);
        }
        assert_eq!(ccm_open(&[7; 16], &[1; 11], &[3; 32], &s, 16), None, "the associated data is checked");
        assert_eq!(ccm_open(&[7; 16], &[1; 11], &[2; 32], &s[..5], 16), None);
        // AES-256 and an empty message
        let e = ccm_seal(&[9; 32], &[4; 11], &[], &[], 16);
        assert_eq!(ccm_open(&[9; 32], &[4; 11], &[], &e, 16), Some(vec![]));
    }

    /// FIPS 197 Appendix C.1 and C.3: one block each way, AES-128 and AES-256.
    #[test]
    fn decrypt_fips197() {
        let pt: [u8; 16] = core::array::from_fn(|i| (i as u8) * 0x11);
        for (key, ct) in [
            ((0..16u8).collect::<Vec<u8>>(), "69c4e0d86a7b0430d8cdb78070b4c55a"),
            ((0..32u8).collect::<Vec<u8>>(), "8ea2b7ca516745bfeafc49904b496089"),
        ] {
            let a = Aes::new(&key);
            let c = a.encrypt(&pt);
            assert_eq!(hex(&c), ct);
            assert_eq!(a.decrypt(&c), pt);
        }
    }

    /// IEEE 1619 vectors 1-3 (XTS-AES-128, one 32-byte data unit), and an AES-256 sector of
    /// 512 bytes against XTS built on OpenSSL's AES-256-ECB with the tweak arithmetic done apart
    /// (a reference program for the cipher); each decrypts back.
    #[test]
    fn xts_ieee1619() {
        let cases: [(Vec<u8>, u64, [u8; 32], &str); 3] = [
            (vec![0; 32], 0, [0; 32], "917cf69ebd68b2ec9b9fe9a3eadda692cd43d2f59598ed858c02c2652fbf922e"),
            ([[0x11u8; 16], [0x22; 16]].concat(), 0x3333333333, [0x44; 32], "c454185e6a16936e39334038acef838bfb186fff7480adc4289382ecd6d394f0"),
            (
                [&[0xff, 0xfe, 0xfd, 0xfc, 0xfb, 0xfa, 0xf9, 0xf8, 0xf7, 0xf6, 0xf5, 0xf4, 0xf3, 0xf2, 0xf1, 0xf0][..], &[0x22; 16]].concat(),
                0x3333333333,
                [0x44; 32],
                "af85336b597afc1a900b2eb21ec949d292df4c047e0b21532186a5971a227a89",
            ),
        ];
        for (key, unit, pt, ct) in cases {
            let x = Xts::new(&key).unwrap();
            let mut b = pt;
            x.encrypt(&Xts::plain64(unit), &mut b);
            assert_eq!(hex(&b), ct);
            x.decrypt(&Xts::plain64(unit), &mut b);
            assert_eq!(b, pt);
        }
        let key: Vec<u8> = (0..64u8).collect();
        let data: Vec<u8> = (0..512u32).map(|i| ((i * 13 + 7) % 256) as u8).collect();
        let x = Xts::new(&key).unwrap();
        let mut b = data.clone();
        x.encrypt_sectors(123456789, 512, &mut b);
        assert_eq!(hex(&b[..16]), "728aa659853b511531262923bae130e4");
        assert_eq!(hex(&crate::Sha256::digest(&b)), "5f92174210c782f3b0ff94bea510f1934c42e85b6490c776e395e604982a41ca");
        x.decrypt_sectors(123456789, 512, &mut b);
        assert_eq!(b, data);
        assert!(Xts::new(&[0; 48]).is_none());
    }
}
