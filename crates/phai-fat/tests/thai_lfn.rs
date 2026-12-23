use crate::common::*;
use phai_fat::mkfs::{MkfsOptions, mkfs};
use phai_fat::*;

fn fresh_fat32() -> MemDev {
    let mut d = MemDev::new(70_000);
    mkfs(&mut d, &MkfsOptions { fat_type: Some(FatType::Fat32), label: "THAI", ..MkfsOptions::default() }).unwrap();
    d
}

#[test]
fn thai_and_mixed_utf16_lfn_roundtrip_and_case_insensitive_lookup() {
    let mut fs = Fs::mount(fresh_fat32(), Options::default()).unwrap();
    let root = fs.root();

    let names = [
        "รายงานประจำเดือน_2026.txt",
        "ไผ่OS-ไฟล์ทดสอบ.doc",
        "Report_ไผ่.TXT",
    ];
    for name in names {
        let mut f = fs.create(&root, name, T0).unwrap();
        fs.write(&mut f, 0, name.as_bytes(), T0).unwrap();
    }

    // Lookup case-insensitively on Latin characters while preserving Thai Unicode.
    let found = fs.lookup(&root, "report_ไผ่.txt").expect("must find case-insensitively");
    assert_eq!(found.name, "Report_ไผ่.TXT");
    let mut buf = [0u8; 64];
    let n = fs.read(&found, 0, &mut buf).unwrap();
    assert_eq!(&buf[..n], "Report_ไผ่.TXT".as_bytes());

    let dev = fs.unmount().unwrap();
    let mut fs2 = Fs::mount(dev, Options::default()).unwrap();
    let r2 = fs2.root();
    for name in names {
        let e = fs2.lookup(&r2, name).expect("persisted after remount");
        assert_eq!(e.name, name);
    }
}

#[test]
fn short_name_tail_collision_avoidance_and_length_forbidden_chars() {
    let mut fs = Fs::mount(fresh_fat32(), Options::default()).unwrap();
    let root = fs.root();

    // Multiple long names with identical prefix must get distinct short names (~1, ~2, ...).
    for i in 1..=5 {
        let name = format!("เอกสารทดสอบไผ่หมายเลขที่_{i}.txt");
        fs.create(&root, &name, T0).unwrap();
    }
    let mut pos = 0;
    let mut count = 0usize;
    while let Some((e, next)) = fs.read_dir(&root, pos).unwrap() {
        pos = next;
        if e.name.starts_with("เอกสารทดสอบไผ่") {
            count += 1;
        }
    }
    assert_eq!(count, 5);

    // Forbidden characters rejected.
    for bad in ["a<b", "a>b", "a:b", "a\"b", "a/b", "a\\b", "a|b", "a?b", "a*b"] {
        assert!(fs.create(&root, bad, T0).is_err(), "expected error for {bad:?}");
    }

    // Length 255 accepted (ASCII), length 256 rejected.
    let ok255 = "a".repeat(255);
    assert!(fs.create(&root, &ok255, T0).is_ok());
    let bad256 = "a".repeat(256);
    assert!(fs.create(&root, &bad256, T0).is_err());
}

#[test]
fn corrupted_lfn_entry_does_not_panic() {
    let mut fs = Fs::mount(fresh_fat32(), Options::default()).unwrap();
    let root = fs.root();
    fs.create(&root, "ภาษาไทยทดสอบ.txt", T0).unwrap();
    let mut dev = fs.unmount().unwrap();

    // Flip checksum byte in the first LFN entry we find.
    let mut sector = [0u8; 512];
    'outer: for lba in 0..dev.blocks() {
        dev.read(lba, &mut sector).unwrap();
        for off in (0..512).step_by(32) {
            if sector[off + 11] == 0x0F {
                dev.set_byte(lba * 512 + off as u64 + 13, sector[off + 13] ^ 0xFF);
                break 'outer;
            }
        }
    }
    if let Ok(mut fs2) = Fs::mount(dev, Options::default()) {
        let r2 = fs2.root();
        let mut pos = 0;
        while let Ok(Some((_, next))) = fs2.read_dir(&r2, pos) {
            pos = next;
        }
        let _ = fs2.check();
    }
}
