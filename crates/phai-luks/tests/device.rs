//! A LUKS2 device in memory through its whole life: formatted, opened, keyslots added and
//! revoked, a header damaged, a header that asks too much (LUKS2 4.1-4.5).

use phai_luks::luks::{FormatOptions, Limits, NewKdf};
use phai_luks::{Disk, Error, Luks};

fn small() -> FormatOptions {
    FormatOptions {
        data_offset: 1024 * 1024,
        kdf: NewKdf::Argon2id { time: 1, memory_kib: 64, cpus: 2 },
        digest_iterations: 1000,
        label: "phai-test".into(),
        ..FormatOptions::default()
    }
}

#[test]
fn format_open_add_remove() {
    let mut disk = vec![0xeeu8; 2 * 1024 * 1024];
    let (luks, key) = Luks::format(&mut disk, &small(), b"pass phrase").unwrap();
    assert_eq!(key.len(), 64);
    assert_eq!(luks.header.label, "phai-test");
    assert_eq!(&disk[..6], b"LUKS\xba\xbe");
    // the data area is not touched by formatting
    assert!(disk[1024 * 1024..].iter().all(|&b| b == 0xee));

    let limits = Limits::default();
    let l = Luks::read(&mut disk).unwrap();
    let (slot, k) = l.unlock(&mut disk, b"pass phrase", &limits).unwrap();
    assert_eq!((slot, k.bytes()), (0, key.bytes()));
    assert!(matches!(l.unlock(&mut disk, b"pass phrasE", &limits), Err(Error::WrongPassphrase)));
    assert!(l.verify_key(key.bytes()));
    assert!(!l.verify_key(&[0; 64]));
    assert_eq!(l.data_range(disk.len() as u64).unwrap(), (1024 * 1024, 1024 * 1024));

    // a second keyslot (a recovery key: PBKDF2 is enough for 256 random bits), high priority
    let mut l = l;
    let rec = l.add_keyslot(&mut disk, &key, b"1234-5678-recovery", NewKdf::Pbkdf2 { hash: phai_crypto::pbkdf2::Hash::Sha256, iterations: 1000 }, Some(2)).unwrap();
    assert_eq!(rec, 1);
    let l = Luks::read(&mut disk).unwrap();
    assert_eq!(l.unlock(&mut disk, b"1234-5678-recovery", &limits).unwrap().0, 1);
    assert_eq!(l.unlock(&mut disk, b"pass phrase", &limits).unwrap().0, 0);
    assert_eq!(l.meta.digests[0].keyslots, vec![0, 1]);

    // revoked: its area is random afterwards and its passphrase opens nothing
    let mut l = l;
    let area = l.meta.keyslot(0).unwrap().clone();
    let before = disk[area.area_offset as usize..(area.area_offset + area.area_size) as usize].to_vec();
    l.remove_keyslot(&mut disk, 0, false).unwrap();
    let after = &disk[area.area_offset as usize..(area.area_offset + area.area_size) as usize];
    assert!(before.iter().zip(after).filter(|(a, b)| a == b).count() < before.len() / 100);
    let l = Luks::read(&mut disk).unwrap();
    assert!(matches!(l.unlock(&mut disk, b"pass phrase", &limits), Err(Error::WrongPassphrase)));
    assert_eq!(l.meta.digests[0].keyslots, vec![1]);
    // the last keyslot stays unless asked
    let mut l = l;
    assert!(l.remove_keyslot(&mut disk, 1, false).is_err());
    // its old area is reused by the next keyslot
    let again = l.add_keyslot(&mut disk, &key, b"new", NewKdf::Argon2id { time: 1, memory_kib: 32, cpus: 1 }, None).unwrap();
    assert_eq!(again, 0);
    assert_eq!(l.meta.keyslot(0).unwrap().area_offset, area.area_offset);
}

#[test]
fn unknown_fields_kept_and_requirements_obeyed() {
    let mut disk = vec![0u8; 2 * 1024 * 1024];
    let (mut l, key) = Luks::format(&mut disk, &small(), b"x").unwrap();
    // another program's token and a flag Phai does not know
    let j = l.header.json.replace(r#""tokens":{}"#, r#""tokens":{"0":{"type":"other-program","keyslots":["0"],"note":"kept"}}"#);
    let j = j.replace(r#""keyslots_size":"#, r#""flags":["no-read-workqueue"],"keyslots_size":"#);
    l.meta = phai_luks::meta::Meta::parse(&j, l.header.hdr_size).unwrap();
    l.write(&mut disk).unwrap();
    let mut l = Luks::read(&mut disk).unwrap();
    l.add_keyslot(&mut disk, &key, b"y", NewKdf::Pbkdf2 { hash: phai_crypto::pbkdf2::Hash::Sha256, iterations: 1000 }, None).unwrap();
    let l = Luks::read(&mut disk).unwrap();
    assert!(l.header.json.contains(r#""note":"kept""#));
    assert_eq!(l.meta.config.flags, vec!["no-read-workqueue"]);
    // the token goes with its last keyslot
    let mut l = l;
    l.remove_keyslot(&mut disk, 0, false).unwrap();
    assert!(!l.header.json.contains("other-program"));

    // a requirement from the future: opened (to read), never changed
    let j = l.header.json.replace(r#""flags":["no-read-workqueue"]"#, r#""requirements":{"mandatory":["future-thing"]}"#);
    l.meta = phai_luks::meta::Meta::parse(&j, l.header.hdr_size).unwrap();
    l.header.json = j;
    l.header.write(&mut disk).unwrap();
    let mut l = Luks::read(&mut disk).unwrap();
    assert!(matches!(l.add_keyslot(&mut disk, &key, b"z", NewKdf::Pbkdf2 { hash: phai_crypto::pbkdf2::Hash::Sha256, iterations: 1000 }, None), Err(Error::ReadOnly(_))));
    assert!(l.unlock(&mut disk, b"y", &Limits::default()).is_ok());
}

/// A header that asks more than this machine allows is not run: the next keyslot is tried and
/// the reason is the answer when none opens.
#[test]
fn costs_capped() {
    let mut disk = vec![0u8; 2 * 1024 * 1024];
    let (mut l, key) = Luks::format(&mut disk, &small(), b"a").unwrap();
    l.add_keyslot(&mut disk, &key, b"b", NewKdf::Pbkdf2 { hash: phai_crypto::pbkdf2::Hash::Sha256, iterations: 5000 }, None).unwrap();
    let tight = Limits { max_argon2_kib: 32, max_argon2_time: 10, max_pbkdf2_iterations: 2000 };
    match l.unlock(&mut disk, b"a", &tight) {
        Err(Error::Kdf(m)) => assert!(m.contains("limit"), "{m}"),
        other => panic!("{other:?}"),
    }
    let ok = Limits { max_argon2_kib: 32, max_argon2_time: 10, max_pbkdf2_iterations: 5000 };
    assert_eq!(l.unlock(&mut disk, b"b", &ok).unwrap().0, 1);
}

/// A torn header write (power cut between the copies) still opens, and is repaired.
#[test]
fn torn_update_opens() {
    let mut disk = vec![0u8; 2 * 1024 * 1024];
    let (mut l, key) = Luks::format(&mut disk, &small(), b"a").unwrap();
    let before = disk.clone();
    l.add_keyslot(&mut disk, &key, b"b", NewKdf::Pbkdf2 { hash: phai_crypto::pbkdf2::Hash::Sha256, iterations: 1000 }, None).unwrap();
    // the secondary copy never reached the disk
    let hs = l.header.hdr_size as usize;
    disk[hs..2 * hs].copy_from_slice(&before[hs..2 * hs]);
    let l = Luks::read(&mut disk).unwrap();
    assert!(l.header.needs_repair);
    assert_eq!(l.unlock(&mut disk, b"b", &Limits::default()).unwrap().0, 1);
    // half of the primary written: the old secondary is used, and "a" still opens
    let mut d2 = disk.clone();
    d2[..hs].copy_from_slice(&before[..hs]);
    d2[100] ^= 0xff;
    let l = Luks::read(&mut d2).unwrap();
    assert_eq!(l.unlock(&mut d2, b"a", &Limits::default()).unwrap().0, 0);
}

#[test]
fn too_small_or_unsupported() {
    let mut disk = vec![0u8; 1024 * 1024];
    assert!(Luks::format(&mut disk, &small(), b"a").is_err());
    let mut disk = vec![0u8; 4 * 1024 * 1024];
    let o = FormatOptions { cipher: "serpent-xts-plain64".into(), ..small() };
    assert!(matches!(Luks::format(&mut disk, &o, b"a"), Err(Error::Unsupported(_))));
    let mut plain = vec![0u8; 64 * 1024];
    assert!(matches!(Luks::read(&mut plain), Err(Error::NotLuks)));
    let _ = disk.size();
}
