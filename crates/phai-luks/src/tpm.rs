//! The disk's key behind the machine's TPM 2.0 (docs/disk-encryption.md ข6).
//!
//! A keyslot of its own opens with 32 random bytes that only the TPM gives back, sealed (phai-tpm)
//! to PCRs 4 (the kernel), 7 (Secure Boot and its keys) and 9 (the kernel's command line and its
//! initramfs, measured by the EFI stub). The sealed blob is kept in the header as a LUKS2 token
//! (3.6: `type` and `keyslots`, the rest the token's own), so it travels with the disk. Once the
//! disk is open, PCR 9 is extended (`OPENED`): nothing later in the same boot can unseal it again.
//!
//! What if...
//! - the boot changed (a new kernel or initramfs, another command line, Secure Boot off), the TPM
//!   was cleared, or the disk is in another machine: unsealing fails, the password is asked, and
//!   after it opens the disk the key is sealed again to this boot (`enroll`), as after BitLocker's
//!   recovery; the old TPM keyslot is removed only after the new one is written;
//! - the token is damaged: it is ignored (the password still opens the disk), and the next
//!   password boot writes a new one;
//! - the secret is wrong for the keyslot (a token from another disk): WrongPassphrase, the password
//!   is asked.

use crate::luks::{Limits, Luks, NewKdf};
use crate::meta::{self, member_mut, n, s};
use crate::{Disk, Error, Result, Secret};
use phai_crypto::pbkdf2::Hash;
use phai_json::Value;
use phai_tpm::{Sealed, Tpm, Transport};

pub const TOKEN_TYPE: &str = "phai-tpm2";
/// The PCRs the key is sealed to.
pub const PCRS: [u32; 3] = [4, 7, 9];
/// The PCR extended once the disk is open, and with what (its SHA-256).
pub const OPENED_PCR: u32 = 9;
pub const OPENED: &[u8] = b"phai: the disk is open";

fn tpm_err(e: phai_tpm::Error) -> Error {
    Error::Tpm(e.to_string())
}

fn unhex(t: &str) -> Option<Vec<u8>> {
    if t.len() % 2 != 0 || t.len() > 4096 {
        return None;
    }
    (0..t.len()).step_by(2).map(|i| u8::from_str_radix(t.get(i..i + 2)?, 16).ok()).collect()
}

/// The TPM tokens of a header: each one's id, its keyslot and its sealed blob (a damaged one is
/// left out).
pub fn tokens(l: &Luks) -> Vec<(String, u32, Sealed)> {
    let mut out = Vec::new();
    let Some(Value::Object(m)) = l.meta.json.get("tokens") else { return out };
    for (id, t) in m {
        if t.get("type").and_then(Value::as_str) != Some(TOKEN_TYPE) {
            continue;
        }
        let one = (|| {
            let slot = t.get("keyslots")?.as_array()?.first()?.as_str()?.parse::<u32>().ok()?;
            l.meta.keyslot(slot)?;
            let pcrs = t.get("pcrs")?.as_array()?.iter().map(|p| p.as_f64().filter(|x| *x >= 0.0 && *x <= 23.0).map(|x| x as u32)).collect::<Option<Vec<u32>>>()?;
            if pcrs.is_empty() {
                return None;
            }
            let get = |k: &str| t.get(k).and_then(Value::as_str).and_then(unhex);
            Some((id.clone(), slot, Sealed { pcrs, srk_name: get("srk")?, private: get("private")?, public: get("public")? }))
        })();
        out.extend(one);
    }
    out
}

fn token_value(slot: u32, sealed: &Sealed) -> Value {
    Value::Object(vec![
        ("type".into(), s(TOKEN_TYPE)),
        ("keyslots".into(), Value::Array(vec![s(slot.to_string())])),
        ("pcrs".into(), Value::Array(sealed.pcrs.iter().map(|p| n(*p as u64)).collect())),
        ("srk".into(), s(phai_crypto::hex(&sealed.srk_name))),
        ("private".into(), s(phai_crypto::hex(&sealed.private))),
        ("public".into(), s(phai_crypto::hex(&sealed.public))),
    ])
}

/// The volume key sealed to this boot: a new keyslot behind a random secret the TPM keeps, its
/// token written, then the older TPM keyslots (and so their tokens) removed. Gives the new
/// keyslot.
pub fn enroll<T: Transport>(l: &mut Luks, disk: &mut dyn Disk, key: &Secret, tpm: &mut Tpm<T>) -> Result<u32> {
    let secret = Secret::random(32)?;
    let sealed = tpm.seal(secret.bytes(), &PCRS).map_err(tpm_err)?;
    let old: Vec<u32> = tokens(l).iter().map(|t| t.1).collect();
    // the secret is 256 random bits: PBKDF2's least is enough, and the boot is not slowed
    let slot = l.add_keyslot(disk, key, secret.bytes(), NewKdf::Pbkdf2 { hash: Hash::Sha256, iterations: 1000 }, Some(1))?;
    add_token(l, disk, token_value(slot, &sealed))?;
    for o in old {
        if o != slot {
            l.remove_keyslot(disk, o, false)?;
        }
    }
    Ok(slot)
}

fn add_token(l: &mut Luks, disk: &mut dyn Disk, v: Value) -> Result<String> {
    let json = &mut l.meta.json;
    if member_mut(json, "tokens").is_none() {
        meta::set(json, "tokens", Value::Object(vec![]));
    }
    let tokens = member_mut(json, "tokens").unwrap();
    let used: Vec<String> = match tokens {
        Value::Object(m) => m.iter().map(|(k, _)| k.clone()).collect(),
        _ => return Err(Error::Corrupt("tokens is not an object".into())),
    };
    let id = (0..32u32).map(|i| i.to_string()).find(|i| !used.contains(i)).ok_or_else(|| Error::Unsupported("32 tokens already".into()))?;
    meta::set(tokens, &id, v);
    l.write(disk)?;
    Ok(id)
}

/// The volume key from the TPM, if a token is there and the TPM gives its secret back.
pub fn unlock<T: Transport>(l: &Luks, disk: &mut dyn Disk, tpm: &mut Tpm<T>, limits: &Limits) -> Result<(u32, Secret)> {
    let mut last = Error::Tpm("no TPM token on this disk".into());
    for (_, slot, sealed) in tokens(l) {
        match tpm.unseal(&sealed) {
            Ok(secret) => {
                let secret = Secret::new(secret);
                match l.unlock_slot(disk, slot, secret.bytes(), limits) {
                    Ok(key) => return Ok((slot, key)),
                    Err(e) => last = e,
                }
            }
            Err(e) => last = tpm_err(e),
        }
    }
    Err(last)
}

/// The partition under /dev/mapper/phai-root (the device-mapper device of that name, its one
/// slave in /sys/block), when the root is mapped.
pub fn root_device() -> Option<String> {
    for e in std::fs::read_dir("/sys/block").ok()?.flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if !n.starts_with("dm-") || std::fs::read_to_string(format!("/sys/block/{n}/dm/name")).ok()?.trim() != "phai-root" {
            continue;
        }
        let slaves: Vec<String> = std::fs::read_dir(format!("/sys/block/{n}/slaves")).ok()?.flatten().map(|s| s.file_name().to_string_lossy().to_string()).collect();
        return match slaves.as_slice() {
            [one] => Some(format!("/dev/{one}")),
            _ => None,
        };
    }
    None
}

/// After the disk is open: PCR 9 moved on, so the secret cannot be unsealed again this boot.
pub fn close<T: Transport>(tpm: &mut Tpm<T>) -> Result<()> {
    tpm.extend(OPENED_PCR, &phai_crypto::Sha256::digest(OPENED)).map_err(tpm_err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::luks::FormatOptions;

    #[test]
    fn a_tpm_token_in_the_header() {
        let kdf = || NewKdf::Pbkdf2 { hash: Hash::Sha256, iterations: 1000 };
        let opts = FormatOptions { kdf: kdf(), digest_iterations: 1000, ..FormatOptions::default() };
        let mut disk = vec![0u8; 20 << 20];
        let (mut l, key) = Luks::format(&mut disk, &opts, b"password").unwrap();
        let secret = [9u8; 32];
        let slot = l.add_keyslot(&mut disk, &key, &secret, kdf(), Some(1)).unwrap();
        let sealed = Sealed { pcrs: PCRS.to_vec(), srk_name: vec![0, 0x0b, 1, 2], private: vec![3; 158], public: vec![4; 78] };
        add_token(&mut l, &mut disk, token_value(slot, &sealed)).unwrap();
        // a damaged token beside it (hex that is not hex): left out
        let mut bad = token_value(slot, &sealed);
        meta::set(&mut bad, "private", s("zz"));
        add_token(&mut l, &mut disk, bad).unwrap();
        // one naming a keyslot that is not there is refused before it is written (LUKS2 3.6)
        assert!(add_token(&mut l, &mut disk, token_value(7, &sealed)).is_err());
        let mut l = Luks::read(&mut disk).unwrap();
        let _ = &mut l;
        let back = Luks::read(&mut disk).unwrap();
        assert_eq!(tokens(&back), vec![("0".to_string(), slot, sealed)]);
        // the secret opens its keyslot; the password still opens the disk
        let limits = Limits::for_this_machine();
        assert!(back.unlock_slot(&mut disk, slot, &secret, &limits).is_ok());
        assert!(back.unlock(&mut disk, b"password", &limits).is_ok());
        // removing the keyslot takes its tokens with it
        let mut l = back;
        l.remove_keyslot(&mut disk, slot, false).unwrap();
        assert!(tokens(&Luks::read(&mut disk).unwrap()).is_empty());
        assert_eq!(unhex("0a0B"), Some(vec![10, 11]));
        assert_eq!(unhex("abc"), None);
    }
}
