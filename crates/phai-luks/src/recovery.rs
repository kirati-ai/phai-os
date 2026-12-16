//! The recovery key (docs/disk-encryption.md): 128 bits from the kernel's random, shown and typed
//! as 48 digits in 8 groups of 6. Each group is a 16-bit piece times 11, so a mistyped digit is
//! seen at once, before the slow key derivation is tried (the same check BitLocker's keys carry).
//! Its keyslot's passphrase is the 48 digits alone (ASCII), as phai_initramfs::recovery_form
//! makes of what is typed.

use crate::Secret;

/// The groups and their length.
pub const GROUPS: usize = 8;
pub const GROUP_DIGITS: usize = 6;

/// A new key: its 48 digits (the keyslot's passphrase).
pub fn new() -> crate::Result<Secret> {
    let r = Secret::random(2 * GROUPS)?;
    Ok(from_bytes(r.bytes()))
}

/// The key for 16 bytes (two per group).
pub fn from_bytes(b: &[u8]) -> Secret {
    let mut out = Vec::with_capacity(GROUPS * GROUP_DIGITS);
    for g in b.chunks(2).take(GROUPS) {
        let v = u32::from(u16::from_le_bytes([g[0], g[1]])) * 11;
        out.extend_from_slice(format!("{v:06}").as_bytes());
    }
    Secret::new(out)
}

/// Shown to people: the groups parted by dashes.
pub fn text(key: &Secret) -> String {
    key.bytes().chunks(GROUP_DIGITS).map(|g| String::from_utf8_lossy(g).into_owned()).collect::<Vec<_>>().join("-")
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recovery_key() {
        let k = from_bytes(&[0; 16]);
        assert_eq!(text(&k), "000000-000000-000000-000000-000000-000000-000000-000000");
        let k = from_bytes(&[0xFF; 16]);
        assert_eq!(&text(&k)[..13], "720885-720885", "65535 × 11");
        assert_eq!(check(k.bytes()), Ok(()));
        let k = from_bytes(&[1, 0, 2, 0, 3, 0, 4, 0, 5, 0, 6, 0, 7, 0, 0x34, 0x12]);
        assert_eq!(text(&k), "000011-000022-000033-000044-000055-000066-000077-051260");
        assert_eq!(check(k.bytes()), Ok(()));
        // one digit wrong: its group named
        let mut bad = k.bytes().to_vec();
        bad[45] = b'8';
        assert_eq!(check(&bad), Err(Some(7)));
        // over 65535 × 11
        let mut big = k.bytes().to_vec();
        big[..6].copy_from_slice(b"720896");
        assert_eq!(check(&big), Err(Some(0)));
        assert_eq!(check(b"123"), Err(None));
        assert_eq!(check(&[b'a'; 48]), Err(None));
        // new ones differ and pass their own check
        let (a, b) = (new().unwrap(), new().unwrap());
        assert_ne!(a.bytes(), b.bytes());
        assert_eq!(check(a.bytes()), Ok(()));
    }
}
