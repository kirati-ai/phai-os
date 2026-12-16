//! The recovery key (docs/disk-encryption.md): its digits are phai-crypto's `recovery` (shared with
//! the backups, docs/backup-format.md 6.1); here it gets its 16 random bytes from the kernel and is
//! kept as a [`Secret`]. Its keyslot's passphrase is the 48 digits alone (ASCII), as
//! phai_initramfs::recovery_form makes of what is typed.

use crate::Secret;
pub use phai_crypto::recovery::{GROUPS, GROUP_DIGITS};

/// A new key: its 48 digits (the keyslot's passphrase).
pub fn new() -> crate::Result<Secret> {
    let r = Secret::random(2 * GROUPS)?;
    Ok(from_bytes(r.bytes()))
}

/// The key for 16 bytes (two per group).
pub fn from_bytes(b: &[u8]) -> Secret {
    Secret::new(phai_crypto::recovery::from_bytes(b))
}

/// Shown to people: the groups parted by dashes.
pub fn text(key: &Secret) -> String {
    phai_crypto::recovery::text(key.bytes())
}

/// Is `digits` (the digits alone) a recovery key's shape; which group is wrong, if one is.
pub fn check(digits: &[u8]) -> Result<(), Option<usize>> {
    phai_crypto::recovery::check(digits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recovery_key() {
        assert_eq!(text(&from_bytes(&[0xFF; 16]))[..13], *"720885-720885");
        // new ones differ and pass their own check
        let (a, b) = (new().unwrap(), new().unwrap());
        assert_ne!(a.bytes(), b.bytes());
        assert_eq!(check(a.bytes()), Ok(()));
    }
}
