//! The checksums against their published check values.
use phai_ext4::crc::{crc16, crc32c};

#[test]
fn crc32c_check_value() {
    // CRC-32C of "123456789" is 0xE3069283 (Castagnoli; init and final xor all ones).
    assert_eq!(!crc32c(!0, b"123456789"), 0xE306_9283);
    assert_eq!(!crc32c(!0, b""), 0);
    // Split anywhere, the same.
    let c = crc32c(crc32c(!0, b"1234"), b"56789");
    assert_eq!(!c, 0xE306_9283);
}

#[test]
fn crc16_check_value() {
    // CRC-16/ARC of "123456789" is 0xBB3D (reflected 0x8005, init 0); MODBUS (init 0xFFFF) 0x4B37.
    assert_eq!(crc16(0, b"123456789"), 0xBB3D);
    assert_eq!(crc16(0xFFFF, b"123456789"), 0x4B37);
}

#[test]
fn crc32c_eight_at_a_time_matches_one_at_a_time() {
    // The bytewise definition, written out here, against the crate's for every length up to 100.
    fn slow(mut crc: u32, data: &[u8]) -> u32 {
        for &b in data {
            crc ^= b as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 { (crc >> 1) ^ 0x82F6_3B78 } else { crc >> 1 };
            }
        }
        crc
    }
    let data: Vec<u8> = (0..100u32).map(|i| (i * 37 + 11) as u8).collect();
    for n in 0..=100 {
        for seed in [0, !0, 0x1234_5678] {
            assert_eq!(crc32c(seed, &data[..n]), slow(seed, &data[..n]), "length {n}");
        }
    }
}
