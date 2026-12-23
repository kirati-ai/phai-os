use phai_block::{BlockDevice, MemDisk, gpt};

fn formatted(blocks: u64, disk_guid: gpt::Guid, name: &str) -> MemDisk {
    let mut d = MemDisk::new(512, blocks);
    let p = gpt::Partition {
        type_guid: gpt::Guid::parse(gpt::types::EFI_SYSTEM).unwrap(),
        unique_guid: gpt::Guid::from_random([2; 16]),
        first_lba: 34,
        last_lba: 90,
        attributes: 0,
        name: name.into(),
    };
    let w = gpt::write(512, blocks, disk_guid, &[p], &[]).unwrap();
    for (i, c) in w.start.chunks(512).enumerate() {
        d.write(i as u64, c).unwrap();
    }
    for (i, c) in w.end.chunks(512).enumerate() {
        d.write(w.end_lba + i as u64, c).unwrap();
    }
    d
}

#[test]
fn detects_mismatch_and_repairs_only_when_allowed() {
    let mut d = formatted(128, gpt::Guid::from_random([1; 16]), "boot");
    let t = gpt::read(&mut d).unwrap();
    assert!(!t.mismatch);

    // Overwrite backup GPT with another valid GPT.
    let other = formatted(128, gpt::Guid::from_random([9; 16]), "other");
    let mut buf = [0u8; 512];
    for lba in (128 - 33)..128 {
        let mut o = other.clone();
        o.read(lba, &mut buf).unwrap();
        d.write(lba, &buf).unwrap();
    }

    let t = gpt::read(&mut d).unwrap();
    assert!(t.mismatch);
    assert!(t.other.is_none());

    // Closed by default: allow_write = false changes nothing.
    assert_eq!(gpt::repair(&mut d, false, false), Ok(false));
    assert!(gpt::read(&mut d).unwrap().mismatch);

    // Repair backup from primary.
    assert_eq!(gpt::repair(&mut d, false, true), Ok(true));
    let t = gpt::read(&mut d).unwrap();
    assert!(!t.mismatch);
    assert_eq!(t.partitions[0].1.name, "boot");
}

#[test]
fn repairs_broken_primary_from_backup() {
    let mut d = formatted(128, gpt::Guid::from_random([3; 16]), "root");
    d.write(1, &[0u8; 512]).unwrap();
    let t = gpt::read(&mut d).unwrap();
    assert_eq!(t.source, gpt::Source::Backup);
    assert!(t.other.is_some());

    assert_eq!(gpt::repair(&mut d, false, true), Ok(true));
    let t = gpt::read(&mut d).unwrap();
    assert_eq!(t.source, gpt::Source::Primary);
    assert!(t.other.is_none());
    assert!(!t.mismatch);
}
