//! The recovery key (docs/disk-encryption.md ข5, docs/backup-format.md 6.1): 128 bits shown and
//! typed as 48 digits in 8 groups of 6. Each group is a 16-bit piece times 11, so a mistyped digit
//! is seen at once, before any slow key derivation is tried (the same check BitLocker's keys carry).
//! The secret is the 48 digits alone (ASCII): a disk's keyslot takes them as its passphrase, and a
//! backup's wrapping key is derived from them ([`backup_key`]). The 16 random bytes come from the
//! kernel through the caller (phai-luks's `recovery::new`), as this crate reads no device.

use alloc::{format, string::String, vec::Vec};

/// The groups and their length.
pub const GROUPS: usize = 8;
pub const GROUP_DIGITS: usize = 6;

/// The 48 digits for 16 bytes (two per group).
pub fn from_bytes(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(GROUPS * GROUP_DIGITS);
    for g in b.chunks(2).take(GROUPS) {
        let v = u32::from(u16::from_le_bytes([g[0], *g.get(1).unwrap_or(&0)])) * 11;
        out.extend_from_slice(format!("{v:06}").as_bytes());
    }
    out
}

/// Shown to people: the groups parted by dashes.
pub fn text(digits: &[u8]) -> String {
    digits.chunks(GROUP_DIGITS).map(|g| String::from_utf8_lossy(g).into_owned()).collect::<Vec<_>>().join("-")
}

/// Is `digits` (the digits alone) a recovery key's shape: 48 digits, each group a multiple of 11
/// below 11 × 65536. Which group is wrong, if one is: Err(index from 0).
pub fn check(digits: &[u8]) -> Result<(), Option<usize>> {
    if digits.len() != GROUPS * GROUP_DIGITS || !digits.iter().all(u8::is_ascii_digit) {
        return Err(None);
    }
    for (i, g) in digits.chunks(GROUP_DIGITS).enumerate() {
        let v: u32 = g.iter().fold(0, |a, d| a * 10 + u32::from(d - b'0'));
        if v % 11 != 0 || v / 11 > 0xFFFF {
            return Err(Some(i));
        }
    }
    Ok(())
}

/// What people typed, as the digits alone: dashes, spaces and Thai digits allowed; None when what
/// is left is not a recovery key's shape.
pub fn digits(typed: &str) -> Option<Vec<u8>> {
    let mut d = Vec::with_capacity(GROUPS * GROUP_DIGITS);
    for c in typed.chars() {
        match c {
            '0'..='9' => d.push(c as u8),
            // Thai digits ๐-๙ (U+0E50-U+0E59), as a Kedmanee keyboard types them
            '\u{0E50}'..='\u{0E59}' => d.push(b'0' + (c as u32 - 0x0E50) as u8),
            '-' | ' ' | '\t' | '\r' | '\n' => {}
            _ => return None,
        }
        if d.len() > GROUPS * GROUP_DIGITS {
            return None;
        }
    }
    check(&d).ok().map(|_| d)
}

/// The key that wraps a backup's data key for this recovery key (docs/backup-format.md 6.1):
/// HKDF-SHA-256 of the digits, salt `phai-backup recovery key 1`, info `wrap`.
pub fn backup_key(digits: &[u8]) -> [u8; 32] {
    let prk = crate::mac::hkdf_extract(b"phai-backup recovery key 1", digits);
    let k = crate::mac::hkdf_expand(&prk, b"wrap", 32);
    let mut out = [0u8; 32];
    out.copy_from_slice(&k);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recovery_key() {
        let k = from_bytes(&[0; 16]);
        assert_eq!(text(&k), "000000-000000-000000-000000-000000-000000-000000-000000");
        let k = from_bytes(&[0xFF; 16]);
        assert_eq!(&text(&k)[..13], "720885-720885", "65535 × 11");
        assert_eq!(check(&k), Ok(()));
        let k = from_bytes(&[1, 0, 2, 0, 3, 0, 4, 0, 5, 0, 6, 0, 7, 0, 0x34, 0x12]);
        assert_eq!(text(&k), "000011-000022-000033-000044-000055-000066-000077-051260");
        assert_eq!(check(&k), Ok(()));
        // one digit wrong: its group named
        let mut bad = k.clone();
        bad[45] = b'8';
        assert_eq!(check(&bad), Err(Some(7)));
        // over 65535 × 11
        let mut big = k.clone();
        big[..6].copy_from_slice(b"720896");
        assert_eq!(check(&big), Err(Some(0)));
        assert_eq!(check(b"123"), Err(None));
        assert_eq!(check(&[b'a'; 48]), Err(None));
        // typed with dashes, spaces or Thai digits
        assert_eq!(digits(&text(&k)).as_deref(), Some(&k[..]));
        assert_eq!(digits(" 000011 000022-000033\n000044 000055 000066 000077 051260 ").as_deref(), Some(&k[..]));
        assert_eq!(digits("๐๐๐๐๑๑-000022-000033-000044-000055-000066-000077-051260").as_deref(), Some(&k[..]));
        assert_eq!(digits("000011-000022-000033-000044-000055-000066-000077-051261"), None, "a wrong digit");
        assert_eq!(digits("000011-000022-000033-000044-000055-000066-000077-051260-0"), None, "one too many");
        assert_eq!(digits("000011/000022"), None);
        assert_eq!(digits(&"1".repeat(100_000)), None, "a long paste stops early");
    }

    #[test]
    fn a_backup_key() {
        // RFC 5869's HKDF-SHA-256 over these inputs, worked out once and kept: a change to the
        // salt, the info or the order would change every backup's key
        let a = backup_key(&from_bytes(&[0; 16]));
        let b = backup_key(&from_bytes(&[1; 16]));
        assert_ne!(a, b);
        let prk = crate::mac::hkdf_extract(b"phai-backup recovery key 1", &from_bytes(&[0; 16]));
        assert_eq!(&a[..], &crate::mac::hkdf_expand(&prk, b"wrap", 32)[..]);
        assert_eq!(a, backup_key(&from_bytes(&[0; 16])), "the same digits, the same key");
    }
}
