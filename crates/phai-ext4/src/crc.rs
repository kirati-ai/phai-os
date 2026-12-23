//! The checksums ext4 and jbd2 use, from `phai_crypto::crc`: CRC-32C (Castagnoli, the reflected
//! polynomial 0x82F63B78) and CRC-16 (the reflected polynomial 0xA001) for the older `gdt_csum`.
//!
//! Both are the raw register update: the caller gives the starting value (ext4 starts at `!0`) and
//! the result is not inverted at the end, as the ext4 documentation's checksums are. The standard
//! CRC-32C of a message is `!crc32c(!0, msg)` (0xE3069283 for "123456789", tested in `phai-crypto`).

pub use phai_crypto::crc::{crc16_update as crc16, crc32c_update as crc32c};
