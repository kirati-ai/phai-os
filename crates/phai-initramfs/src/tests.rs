use super::*;

/// An archive as buffer-format.rst lays it out: "070701", 13 fields of 8 hexadecimal digits, the
/// name with its NUL padded to 4, the data padded to 4, and the trailer; read back the same.
#[test]
fn newc_as_the_kernel_documents_it() {
    let mut c = Cpio::new();
    c.dir("dev");
    c.char_dev("dev/console", 0o600, 5, 1);
    c.file("/init", 0o755, b"#!x");
    c.symlink("sbin", "bin");
    let a = c.finish();
    assert_eq!(&a[..6], b"070701");
    assert_eq!(a.len() % 4, 0);
    // the first entry: ino 1, a directory 0755, nlink 2, size 0, name "dev" with its NUL (4)
    assert_eq!(&a[6..14], b"00000001");
    assert_eq!(&a[14..22], b"000041ED");
    assert_eq!(&a[38..46], b"00000002");
    assert_eq!(&a[94..102], b"00000004");
    assert_eq!(&a[110..114], b"dev\0");
    let e = read_cpio(&a).unwrap();
    assert_eq!(e.len(), 4);
    assert_eq!((e[1].0.as_str(), e[1].1, e[1].3, e[1].4), ("dev/console", CHAR | 0o600, 5, 1));
    assert_eq!((e[2].0.as_str(), e[2].1, e[2].2.as_slice()), ("init", FILE | 0o755, &b"#!x"[..]));
    assert_eq!((e[3].1 & 0o170000, e[3].2.as_slice()), (LINK, &b"bin"[..]));
    assert!(a.windows(10).any(|w| w == b"TRAILER!!!"));
    assert!(read_cpio(b"070702").is_err());
}

#[test]
fn modules_after_what_they_need() {
    // as Alpine's modules.dep has them (paths shortened)
    let dep = "kernel/fs/ext4/ext4.ko.gz: kernel/lib/crc16.ko.gz kernel/fs/mbcache.ko.gz kernel/fs/jbd2/jbd2.ko.gz\n\
               kernel/lib/crc16.ko.gz:\n\
               kernel/fs/mbcache.ko.gz:\n\
               kernel/fs/jbd2/jbd2.ko.gz:\n\
               kernel/drivers/scsi/sd_mod.ko.gz: kernel/drivers/scsi/scsi_common.ko.gz kernel/drivers/scsi/scsi_mod.ko.gz\n\
               kernel/drivers/scsi/scsi_mod.ko.gz: kernel/drivers/scsi/scsi_common.ko.gz\n\
               kernel/drivers/scsi/scsi_common.ko.gz:\n\
               kernel/drivers/usb/storage/usb-storage.ko.gz: kernel/drivers/scsi/scsi_mod.ko.gz kernel/drivers/scsi/scsi_common.ko.gz\n";
    let o = load_order(dep, &["sd-mod", "usb-storage", "ext4", "ahci"]);
    let at = |m: &str| o.iter().position(|p| p.contains(m)).unwrap();
    assert_eq!(o.len(), 8, "{o:?}: ahci is built in, nothing twice");
    assert!(at("scsi_common") < at("scsi_mod") && at("scsi_mod") < at("sd_mod"));
    assert!(at("jbd2") < at("ext4/ext4") && at("crc16") < at("ext4/ext4"));
    assert!(at("scsi_mod") < at("usb-storage"));
    assert_eq!(module_name("kernel/drivers/usb/storage/usb-storage.ko.gz"), "usb_storage");
}

#[test]
fn the_command_line() {
    let c = parse_cmdline("BOOT_IMAGE=vmlinuz-lts root=UUID=89579625-10ad-4cee-8b14-2bbcb40e0b2a modules=sd-mod,usb-storage,ext4 quiet rootfstype=ext4 init=/usr/local/bin/phai-init console=ttyS0\n");
    assert_eq!(c.root, Some(Root::Uuid([0x89, 0x57, 0x96, 0x25, 0x10, 0xad, 0x4c, 0xee, 0x8b, 0x14, 0x2b, 0xbc, 0xb4, 0x0e, 0x0b, 0x2a])));
    assert_eq!(c.fstype.as_deref(), Some("ext4"));
    assert_eq!(c.init.as_deref(), Some("/usr/local/bin/phai-init"));
    assert_eq!(c.modules, ["sd-mod", "usb-storage", "ext4"]);
    assert!(!c.rw);
    assert_eq!(parse_cmdline("root=/dev/sda2 rw").root, Some(Root::Path("/dev/sda2".into())));
    assert_eq!(parse_cmdline("root=UUID=bad").root, None);
    // as phai-install writes it
    assert_eq!(parse_cmdline("root=LABEL=phai-root rootfstype=ext4").root, Some(Root::Label("phai-root".into())));
}

/// A superblock as super.rst lays it out: magic at 0x38, the UUID at 0x68, at byte 1024.
#[test]
fn an_ext4_uuid_from_its_superblock() {
    let mut d = vec![0u8; 2048];
    d[1024 + 0x38..1024 + 0x3a].copy_from_slice(&0xEF53u16.to_le_bytes());
    let u = parse_uuid("89579625-10ad-4cee-8b14-2bbcb40e0b2a").unwrap();
    d[1024 + 0x68..1024 + 0x78].copy_from_slice(&u);
    assert_eq!(ext4_uuid(&d), Some(u));
    d[1024 + 0x78..1024 + 0x81].copy_from_slice(b"phai-root");
    assert_eq!(ext4_label(&d).as_deref(), Some("phai-root"));
    d[1024 + 0x38] = 0;
    assert_eq!(ext4_uuid(&d), None);
    assert_eq!(ext4_uuid(&[0u8; 100]), None);
}
