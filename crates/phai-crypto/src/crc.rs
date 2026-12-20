//! Cyclic redundancy checks (CRC) from their specifications, `no_std` and safe Rust:
//!
//! - **CRC-32 (IEEE 802.3 / ISO-HDLC)**: reflected polynomial `0xEDB8_8320`, init `!0`, xorout `!0`.
//!   Check value for `"123456789"`: `0xCBF4_3926`.
//! - **CRC-32C (Castagnoli / iSCSI, RFC 3720)**: reflected polynomial `0x82F6_3B78`, init `!0`, xorout `!0`.
//!   Check value for `"123456789"`: `0xE306_9283`.
//! - **CRC-16 (IBM / ARC / MODBUS)**: reflected polynomial `0xA001` (bit-reversed `0x8005`).
//!   Check value for `"123456789"`: `0xBB3D` from `0` (ARC), `0x4B37` from `0xFFFF` (MODBUS).
//!
//! The `*_update` functions take and return the raw register value (no inversion on either side)
//! so callers can stream or follow formats such as ext4/jbd2 that start at `!0` and omit the final
//! inversion.

const POLY_CRC32_IEEE: u32 = 0xEDB8_8320;
const POLY_CRC32C: u32 = 0x82F6_3B78;
const POLY_CRC16_REF: u32 = 0xA001;

const fn table32(poly: u32) -> [u32; 256] {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { (c >> 1) ^ poly } else { c >> 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}

const fn slices32(t: [u32; 256]) -> [[u32; 256]; 8] {
    let mut s = [[0u32; 256]; 8];
    s[0] = t;
    let mut k = 1;
    while k < 8 {
        let mut i = 0;
        while i < 256 {
            let prev = s[k - 1][i];
            s[k][i] = (prev >> 8) ^ t[(prev & 0xff) as usize];
            i += 1;
        }
        k += 1;
    }
    s
}

static T32_IEEE: [u32; 256] = table32(POLY_CRC32_IEEE);
static S32_IEEE: [[u32; 256]; 8] = slices32(table32(POLY_CRC32_IEEE));

static T32C: [u32; 256] = table32(POLY_CRC32C);
static S32C: [[u32; 256]; 8] = slices32(table32(POLY_CRC32C));

static T16: [u32; 256] = table32(POLY_CRC16_REF);

fn update_s8(table: &[u32; 256], slices: &[[u32; 256]; 8], mut crc: u32, data: &[u8]) -> u32 {
    let mut chunks = data.chunks_exact(8);
    for c in &mut chunks {
        let lo = crc ^ u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
        crc = slices[7][(lo & 0xff) as usize]
            ^ slices[6][((lo >> 8) & 0xff) as usize]
            ^ slices[5][((lo >> 16) & 0xff) as usize]
            ^ slices[4][(lo >> 24) as usize]
            ^ slices[3][c[4] as usize]
            ^ slices[2][c[5] as usize]
            ^ slices[1][c[6] as usize]
            ^ slices[0][c[7] as usize];
    }
    for &b in chunks.remainder() {
        crc = table[((crc ^ b as u32) & 0xff) as usize] ^ (crc >> 8);
    }
    crc
}

/// CRC-32 (IEEE 802.3, reflected `0xEDB8_8320`) raw register update (no inversion on either side).
pub fn crc32_update(crc: u32, data: &[u8]) -> u32 {
    update_s8(&T32_IEEE, &S32_IEEE, crc, data)
}

/// Standard CRC-32 (IEEE 802.3 / ISO-HDLC): `!crc32_update(!0, data)`.
pub fn crc32(data: &[u8]) -> u32 {
    !crc32_update(!0, data)
}

/// CRC-32C (Castagnoli, reflected `0x82F6_3B78`) raw register update (no inversion on either side).
pub fn crc32c_update(crc: u32, data: &[u8]) -> u32 {
    update_s8(&T32C, &S32C, crc, data)
}

/// Standard CRC-32C (Castagnoli / iSCSI): `!crc32c_update(!0, data)`.
pub fn crc32c(data: &[u8]) -> u32 {
    !crc32c_update(!0, data)
}

/// CRC-16 (reflected `0xA001`) raw register update starting from `crc`.
///
/// Start at `0` for CRC-16/ARC and at `0xFFFF` for CRC-16/MODBUS (ext4 `gdt_csum`).
pub fn crc16_update(crc: u16, data: &[u8]) -> u16 {
    let mut c = crc as u32;
    for &b in data {
        c = T16[((c ^ b as u32) & 0xff) as usize] ^ (c >> 8);
    }
    c as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bit_by_bit_32(poly: u32, mut crc: u32, data: &[u8]) -> u32 {
        for &b in data {
            crc ^= b as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 { (crc >> 1) ^ poly } else { crc >> 1 };
            }
        }
        crc
    }

    fn bit_by_bit_16(poly: u16, mut crc: u16, data: &[u8]) -> u16 {
        for &b in data {
            crc ^= b as u16;
            for _ in 0..8 {
                crc = if crc & 1 != 0 { (crc >> 1) ^ poly } else { crc >> 1 };
            }
        }
        crc
    }

    #[test]
    fn spec_check_values() {
        let check = b"123456789";
        // CRC-32/ISO-HDLC (IEEE 802.3, GPT, Ethernet)
        assert_eq!(crc32(check), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0x0000_0000);
        // CRC-32C/ISCSI (RFC 3720, ext4, jbd2)
        assert_eq!(crc32c(check), 0xE306_9283);
        assert_eq!(crc32c(b""), 0x0000_0000);
        // CRC-16/ARC (init 0) and CRC-16/MODBUS (init 0xFFFF)
        assert_eq!(crc16_update(0, check), 0xBB3D);
        assert_eq!(crc16_update(0xFFFF, check), 0x4B37);
        assert_eq!(crc16_update(0, b""), 0);
        assert_eq!(crc16_update(0xFFFF, b""), 0xFFFF);
    }

    #[test]
    fn slicing_matches_bit_by_bit_and_streaming() {
        let data: Vec<u8> = (0..257u32).map(|i| (i * 37 + 13) as u8).collect();
        for len in 0..=40 {
            let slice = &data[..len];
            assert_eq!(
                crc32_update(!0, slice),
                bit_by_bit_32(POLY_CRC32_IEEE, !0, slice),
                "crc32 len {len}"
            );
            assert_eq!(
                crc32c_update(!0, slice),
                bit_by_bit_32(POLY_CRC32C, !0, slice),
                "crc32c len {len}"
            );
            assert_eq!(
                crc16_update(0xFFFF, slice),
                bit_by_bit_16(0xA001, 0xFFFF, slice),
                "crc16 len {len}"
            );
        }
        let whole32 = crc32(&data);
        let whole32c = crc32c(&data);
        let whole16 = crc16_update(0xFFFF, &data);
        for step in [1, 2, 3, 5, 7, 8, 9, 15, 16, 31, 64] {
            let mut c32 = !0u32;
            let mut c32c = !0u32;
            let mut c16 = 0xFFFFu16;
            for chunk in data.chunks(step) {
                c32 = crc32_update(c32, chunk);
                c32c = crc32c_update(c32c, chunk);
                c16 = crc16_update(c16, chunk);
            }
            assert_eq!(!c32, whole32, "crc32 step {step}");
            assert_eq!(!c32c, whole32c, "crc32c step {step}");
            assert_eq!(c16, whole16, "crc16 step {step}");
        }
    }
}
