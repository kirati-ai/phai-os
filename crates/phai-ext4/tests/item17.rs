use crate::common::*;
use phai_ext4::mkfs::MkfsOptions;
use phai_ext4::*;

#[test]
fn orphan_file_mkfs_unlink_and_power_cut_recovery() {
    let opts = MkfsOptions { orphan_file: true, ..opts4k() };
    let mut fs = mount(fresh(16 << 20, &opts));
    assert_eq!(fs.read_only_reason(), None);
    assert_clean(&mut fs);

    // Create a file, write data, keep an open ref, and unlink it -> recorded in orphan_file.
    let ino = fs.create(ROOT_INO, b"temp.dat", 0o644, 0, 0).unwrap();
    fs.write(ino, 0, b"hello orphan file").unwrap();
    fs.open_ref(ino).unwrap();
    fs.unlink(ROOT_INO, b"temp.dat").unwrap();
    fs.sync().unwrap();
    assert_clean(&mut fs);

    // Simulate power cut: take the underlying disk bytes without calling unmount().
    let crashed = fs.into_device();

    // Remount RW: orphan_file recovery frees the unlinked inode cleanly.
    let mut recovered = mount(crashed);
    assert_eq!(recovered.read_only_reason(), None);
    assert_eq!(recovered.orphans_processed(), 1);
    assert_eq!(recovered.lookup(ROOT_INO, b"temp.dat"), Err(Error::NotFound));
    assert_clean(&mut recovered);
    let _ = recovered.unmount().unwrap();
}

#[test]
fn largedir_feature_mounts_rw_checks_and_recovers_from_power_cut() {
    let opts = MkfsOptions {
        largedir: true,
        ..opts1k()
    };
    let mut fs = mount(fresh(16 << 20, &opts));
    assert_eq!(fs.read_only_reason(), None);
    let dir = fs.mkdir(ROOT_INO, b"big", 0o755, 0, 0).unwrap();

    // Fill enough entries with long names to exercise htree leaf splits and checksums.
    let count = 160usize;
    for i in 0..count {
        let name = format!("entry_{i:04}_{}", "x".repeat(120));
        let ino = fs.create(dir, name.as_bytes(), 0o644, 0, 0).unwrap();
        assert!(ino >= 11);
    }
    fs.sync().unwrap();
    assert_clean(&mut fs);

    // Simulate power cut without unmount.
    let crashed = fs.into_device();

    let mut recovered = mount(crashed);
    assert_eq!(recovered.read_only_reason(), None);
    assert_clean(&mut recovered);
    for i in 0..count {
        let name = format!("entry_{i:04}_{}", "x".repeat(120));
        assert!(recovered.lookup(dir, name.as_bytes()).is_ok());
    }
    let (ents, _) = recovered.readdir(dir, 0, 500).unwrap();
    let file_count = ents.iter().filter(|e| e.kind == FileType::Regular).count();
    assert_eq!(file_count, count);
    let _ = recovered.unmount().unwrap();
}
