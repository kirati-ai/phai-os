//! The keys backups are sealed for (docs/backup-format.md section 6): `backup-keys` says what the
//! machine has, `backup-recovery-set` sets the recovery key (typed, or the one `disk-recovery-key`
//! made and the window had kept) and re-wraps the backups in /var/backups/phai for it in place, and
//! `restore` opens with the machine's keys and, when given, a recovery key typed.
//!
//! What it bears: a typed key with a wrong digit (refused before anything changes, the group
//! named); no key file yet (a machine key made); a backup that is not this machine's or is damaged
//! (left as it is, named in `failed`, the rest still re-wrapped); the key never in a log or a reply.

#![cfg_attr(not(unix), allow(dead_code))]

use phai_backup::seal::{self, Key, Keyring};
use phai_ipc::{Code, Fault};
use phai_json::Value;
use std::path::Path;

/// The digits of a typed recovery key, or a reason people read (Thai first) and the log's English.
pub fn typed(text: &str) -> Result<Vec<u8>, Fault> {
    if let Some(d) = phai_crypto::recovery::digits(text) {
        return Ok(d);
    }
    let only: Vec<u8> = text.bytes().filter(u8::is_ascii_digit).collect();
    let thai = match phai_crypto::recovery::check(&only) {
        Err(Some(g)) => format!("กุญแจกู้คืนกลุ่มที่ {} ไม่ถูกต้อง ตรวจตัวเลขกลุ่มนั้นอีกครั้ง", g + 1),
        _ => "กุญแจกู้คืนต้องเป็นตัวเลข 48 ตัว (8 กลุ่ม กลุ่มละ 6)".to_string(),
    };
    Err(Fault::new(Code::Failed, format!("refused (not a recovery key) | {thai}")))
}

/// What is in `dest`: (sealed backups, plain ones).
pub fn count(dest: &Path) -> (u64, u64) {
    let (mut sealed, mut plain) = (0, 0);
    if let Ok(d) = std::fs::read_dir(dest) {
        for e in d.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if !n.starts_with("phai-backup-") {
                continue;
            }
            if n.ends_with(seal::SUFFIX) {
                sealed += 1;
            } else if n.ends_with(".tar") {
                plain += 1;
            }
        }
    }
    (sealed, plain)
}

/// `backup-keys`: whether a machine key and a recovery key are set, and the backups by kind.
pub fn state(keys: &Path, dest: &Path) -> Value {
    let ring = Keyring::load(keys).unwrap_or_default();
    let (sealed, plain) = count(dest);
    Value::object([
        ("machine", Value::from(ring.machine().is_some())),
        ("recovery", Value::from(ring.recovery().is_some())),
        ("sealed", Value::from(sealed)),
        ("plain", Value::from(plain)),
    ])
}

/// The recovery key set to the one with these digits, and every sealed backup in `dest` re-wrapped
/// for it (the old recovery key no longer opens them).
pub fn set_recovery(keys: &Path, dest: &Path, digits: &[u8]) -> Result<Value, Fault> {
    let failed = |e: std::io::Error| Fault::new(Code::Failed, format!("{}: {e}", keys.display()));
    let mut ring = Keyring::with_machine(keys).map_err(failed)?;
    let key = Key::recovery(digits);
    ring.set_recovery(key.clone());
    ring.save(keys).map_err(failed)?;
    let machine = ring.machine().cloned().ok_or_else(|| Fault::new(Code::Failed, "no machine key"))?;
    let (mut done, mut bad) = (0u64, vec![]);
    if let Ok(d) = std::fs::read_dir(dest) {
        let mut files: Vec<_> = d.flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("phai-backup-") && n.to_string_lossy().ends_with(seal::SUFFIX))).collect();
        files.sort();
        for p in files {
            match seal::rewrap(&p, &machine, Some(&key)) {
                Ok(()) => done += 1,
                Err(e) => bad.push(Value::from(e.as_str())),
            }
        }
    }
    Ok(Value::object([("set", Value::from(true)), ("rewrapped", Value::from(done)), ("failed", Value::Array(bad))]))
}

/// The keys a restore tries: the machine's, and the recovery key typed (if any).
pub fn opening(keys: &Path, recovery: Option<&str>) -> Result<Vec<Key>, Fault> {
    let mut ring = Keyring::load(keys).map_err(|e| Fault::new(Code::Failed, format!("{}: {e}", keys.display())))?;
    if let Some(r) = recovery {
        ring.keys.push(Key::recovery(&typed(r)?));
    }
    Ok(ring.keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recovery_key_set_and_used() {
        let t = std::env::temp_dir().join(format!("phaid-backup-keys-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let (keys, dest) = (t.join("keys/keys"), t.join("dest"));
        std::fs::create_dir_all(&dest).unwrap();
        // a backup sealed for the machine alone
        let ring = Keyring::with_machine(&keys).unwrap();
        let file = dest.join("phai-backup-x-20261216-000000.tar.sealed");
        {
            let mut out = std::fs::File::create(&file).unwrap();
            let mut s = seal::Sealer::new(&mut out, &ring.sealing()).unwrap();
            std::io::Write::write_all(&mut s, b"the archive").unwrap();
            s.finish().unwrap();
        }
        std::fs::write(dest.join("phai-backup-x-20261215-000000.tar"), b"plain").unwrap();
        let st = state(&keys, &dest);
        assert_eq!(st.get("recovery").and_then(Value::as_bool), Some(false));
        assert_eq!((st.get("sealed").and_then(Value::as_u64), st.get("plain").and_then(Value::as_u64)), (Some(1), Some(1)));
        // set: the backup opens with the paper alone now
        let digits = phai_crypto::recovery::from_bytes(&[9; 16]);
        let v = set_recovery(&keys, &dest, &digits).unwrap();
        assert_eq!(v.get("rewrapped").and_then(Value::as_u64), Some(1));
        let opened = seal::Opener::new(std::fs::File::open(&file).unwrap(), &[Key::recovery(&digits)]);
        assert!(opened.is_ok());
        assert_eq!(state(&keys, &dest).get("recovery").and_then(Value::as_bool), Some(true));
        // typed with dashes; a wrong group named in Thai
        let text = phai_crypto::recovery::text(&digits);
        assert_eq!(opening(&keys, Some(&text)).unwrap().len(), 3, "machine, recovery, the typed one");
        let mut wrong = text.clone().into_bytes();
        wrong[0] = if wrong[0] == b'9' { b'8' } else { b'9' };
        let e = typed(std::str::from_utf8(&wrong).unwrap()).unwrap_err();
        assert!(e.message.contains("กลุ่มที่ 1"), "{}", e.message);
        assert!(typed("12345").unwrap_err().message.contains("48"));
        // nothing of the key in what is said
        assert!(!v.to_json().contains(std::str::from_utf8(&digits).unwrap()));
        let _ = std::fs::remove_dir_all(&t);
    }
}
