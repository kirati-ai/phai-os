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

/// A swap header as include/linux/swap.h lays it out (`union swap_header`, 4096-byte page),
/// against a page made by hand: version 1 at 1024, last_page at 1028, no bad pages at 1032, the
/// UUID at 1036, the label at 1052, "SWAPSPACE2" in the last 10 bytes, zero elsewhere.
#[test]
fn a_swap_header_as_the_kernel_lays_it_out() {
    // the union's offsets: bootbits[1024], then u32 version, last_page, nr_badpages, 16 + 16 bytes,
    // u32 padding[117], badpages[] at 1536; the magic at PAGE_SIZE - 10
    assert_eq!((swap::VERSION_AT, swap::LAST_PAGE_AT, swap::BADPAGES_AT, swap::UUID_AT, swap::LABEL_AT), (1024, 1028, 1032, 1036, 1052));
    assert_eq!(swap::LABEL_AT + swap::LABEL_LEN + 117 * 4, 1536);
    let uuid = parse_uuid("6a1d3e1c-58b2-4f0e-9d3a-1c2b3a4d5e6f").unwrap();
    let pages = 4 * 1024 * 1024 * 1024u64 / 4096; // a 4 GiB swap
    let got = swap::make(4096, pages, uuid, "phai-swap").unwrap();
    let mut want = vec![0u8; 4096];
    want[1024..1028].copy_from_slice(&[1, 0, 0, 0]);
    want[1028..1032].copy_from_slice(&[0xff, 0xff, 0x0f, 0x00]); // 1048575: the last page
    want[1036..1052].copy_from_slice(&[0x6a, 0x1d, 0x3e, 0x1c, 0x58, 0xb2, 0x4f, 0x0e, 0x9d, 0x3a, 0x1c, 0x2b, 0x3a, 0x4d, 0x5e, 0x6f]);
    want[1052..1061].copy_from_slice(b"phai-swap");
    want[4086..4096].copy_from_slice(b"SWAPSPACE2");
    assert_eq!(got, want);
    assert_eq!(swap::uuid_text(&uuid), "6a1d3e1c-58b2-4f0e-9d3a-1c2b3a4d5e6f");
    let info = swap::read(&got).unwrap();
    assert_eq!(info, swap::Info { page: 4096, sig: swap::Sig::Swap, version: 1, last_page: 1_048_575, uuid, label: "phai-swap".into() });
    // what mkswap refuses, refused
    assert_eq!(swap::make(4096, 9, uuid, ""), Err(swap::MakeError::TooSmall(9)));
    assert_eq!(swap::make(4000, 100, uuid, ""), Err(swap::MakeError::PageSize(4000)));
    assert_eq!(swap::make(4096, 100, uuid, "seventeen-letters"), Err(swap::MakeError::Label));
    assert_eq!(swap::make(4096, u32::MAX as u64 + 2, uuid, ""), Err(swap::MakeError::TooBig(u32::MAX as u64 + 2)));
    assert!(swap::make(4096, u32::MAX as u64 + 1, uuid, "").is_ok(), "last_page = u32::MAX still counts");
    // a v4 UUID's version and variant bits
    let v4 = swap::uuid_v4([0xff; 16]);
    assert_eq!((v4[6] >> 4, v4[8] >> 6), (4, 2));
}

/// The header at other page sizes; the kernel's hibernation signature in its place (kernel/power/
/// swap.c: `swsusp_header` keeps the page, `sig` = "S1SUSPEND"), and put back; what is not a swap.
#[test]
fn a_hibernation_image_in_the_swap_and_its_signature_put_back() {
    let uuid = swap::uuid_v4([7; 16]);
    let mut p = swap::make(16384, 1000, uuid, "").unwrap();
    assert_eq!(swap::read(&p).map(|i| (i.page, i.sig)), Some((16384, swap::Sig::Swap)), "found at a 16 KiB page");
    assert_eq!(swap::read(&p[..4096]), None, "a 16 KiB page's header is not one at 4 KiB");
    // as swsusp writes it: orig_sig then sig at the page's end, the info before them kept
    let mut h = swap::make(4096, 1000, uuid, "x").unwrap();
    h[4076..4086].copy_from_slice(b"SWAPSPACE2");
    h[4086..4096].copy_from_slice(b"S1SUSPEND\0");
    h[4000..4008].copy_from_slice(&1234u64.to_le_bytes()); // the image's first sector, somewhere
    let i = swap::read(&h).unwrap();
    assert_eq!((i.sig, i.uuid, i.label.as_str()), (swap::Sig::Hibernated, uuid, "x"), "the UUID still found under an image");
    assert!(swap::restore(&mut h));
    assert_eq!(&h[4086..], b"SWAPSPACE2");
    assert_eq!(swap::read(&h).unwrap().sig, swap::Sig::Swap);
    assert!(!swap::restore(&mut h), "nothing to put back twice");
    for s in [&b"ULSUSPEND\0"[..], b"S2SUSPEND\0", b"LINHIB0001"] {
        p = swap::make(4096, 100, uuid, "").unwrap();
        p[4086..].copy_from_slice(s);
        assert_eq!(swap::read(&p).unwrap().sig, swap::Sig::Hibernated, "{s:?}");
    }
    // the old v0 "SWAP-SPACE", a wrong version, a short read, an ext4 partition: not swaps
    p = swap::make(4096, 100, uuid, "").unwrap();
    p[1024] = 2;
    assert_eq!(swap::read(&p), None, "version 2");
    p[4086..].copy_from_slice(b"SWAP-SPACE");
    assert_eq!(swap::read(&p), None);
    assert_eq!(swap::read(&[0u8; 100]), None);
    assert_eq!(swap::read(&vec![0u8; 65536]), None);
}

/// resume=, resume_offset= and noresume as the kernel's parameters name them.
#[test]
fn resume_on_the_command_line() {
    let c = parse_cmdline("root=LABEL=phai-root rootfstype=ext4 quiet resume=UUID=6a1d3e1c-58b2-4f0e-9d3a-1c2b3a4d5e6f init=/usr/local/bin/phai-init");
    assert_eq!(c.resume, Some(swap::Spec::Uuid(parse_uuid("6a1d3e1c-58b2-4f0e-9d3a-1c2b3a4d5e6f").unwrap())));
    assert_eq!((c.resume_offset, c.noresume), (None, false));
    assert_eq!(c.root, Some(Root::Label("phai-root".into())), "the root unchanged by it");
    let c = parse_cmdline("resume=/dev/sda3 resume_offset=34816");
    assert_eq!((c.resume, c.resume_offset), (Some(swap::Spec::Path("/dev/sda3".into())), Some(34816)));
    assert_eq!(parse_cmdline("resume=8:3").resume, Some(swap::Spec::Number(8, 3)));
    assert_eq!(parse_cmdline("resume=259:2").resume, Some(swap::Spec::Number(259, 2)));
    assert_eq!(parse_cmdline("resume=LABEL=phai-swap").resume, Some(swap::Spec::Label("phai-swap".into())));
    assert!(parse_cmdline("resume=UUID=x noresume").noresume);
    assert!(parse_cmdline("hibernate=noresume").noresume);
    // what cannot name a device names none (the boot goes on without resuming)
    for bad in ["resume=", "resume=UUID=bad", "resume=sda3", "resume=8:", "resume=:3", "resume=8:3x", "resume=99999999999:1", "resume=LABEL="] {
        assert_eq!(parse_cmdline(bad).resume, None, "{bad}");
    }
    assert_eq!(parse_cmdline("resume_offset=-1 resume_offset=x").resume_offset, None);
    assert_eq!(parse_cmdline("").resume, None);
}

/// The page size from the ELF auxiliary vector (AT_PAGESZ = 6), 64-bit words.
#[test]
fn the_page_size_from_auxv() {
    let words = |w: &[u64]| w.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    assert_eq!(swap::page_size_from_auxv(&words(&[33, 0x7fff_0000, 16, 0xbfebfbff, 6, 4096, 17, 100, 0, 0])), Some(4096));
    assert_eq!(swap::page_size_from_auxv(&words(&[6, 16384, 0, 0])), Some(16384));
    assert_eq!(swap::page_size_from_auxv(&words(&[16, 1, 0, 0, 6, 4096])), None, "after AT_NULL: the end");
    assert_eq!(swap::page_size_from_auxv(&words(&[6, 4000, 0, 0])), None, "not a page size");
    assert_eq!(swap::page_size_from_auxv(&[1, 2, 3]), None);
}

/// The swap found by UUID, label, path or number in a /sys/class/block and /dev made here: two
/// disks, a partition with ext4, a swap on the second disk, a loop device, a device that cannot
/// be read.
#[test]
fn the_swap_found_among_the_block_devices() {
    let base = std::env::temp_dir().join(format!("phai-initramfs-swap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let (sys, dev) = (base.join("sys"), base.join("dev"));
    let uuid = swap::uuid_v4([3; 16]);
    let other = swap::uuid_v4([4; 16]);
    let mut ext = vec![0u8; 4096];
    ext[1024 + 0x38..1024 + 0x3a].copy_from_slice(&0xEF53u16.to_le_bytes());
    let devices: [(&str, &str, Option<Vec<u8>>); 7] = [
        ("sda", "8:0\n", Some(vec![0xEE; 4096])),
        ("sda1", "8:1\n", Some(vec![0; 4096])),
        ("sda2", "8:2\n", Some(ext)),
        ("sda3", "8:3\n", Some(swap::make(4096, 1000, other, "old").unwrap())),
        ("nvme0n1p3", "259:3\n", Some(swap::make(4096, 1000, uuid, "phai-swap").unwrap())),
        ("loop0", "7:0\n", Some(swap::make(4096, 1000, uuid, "phai-swap").unwrap())),
        ("sr0", "11:0\n", None),
    ];
    for (name, number, data) in &devices {
        std::fs::create_dir_all(sys.join(name)).unwrap();
        std::fs::write(sys.join(name).join("dev"), number).unwrap();
        std::fs::create_dir_all(&dev).unwrap();
        if let Some(d) = data {
            std::fs::write(dev.join(name), d).unwrap();
        }
    }
    let f = swap::find(&sys, &dev, &swap::Spec::Uuid(uuid), 4096).unwrap();
    assert_eq!((f.name.as_str(), f.number.as_str()), ("nvme0n1p3", "259:3"), "on the second disk, never the loop device");
    assert_eq!(f.info.unwrap().sig, swap::Sig::Swap);
    assert_eq!(swap::find(&sys, &dev, &swap::Spec::Label("old".into()), 4096).unwrap().number, "8:3");
    assert_eq!(swap::find(&sys, &dev, &swap::Spec::Path("/dev/sda3".into()), 4096).unwrap().number, "8:3");
    assert_eq!(swap::find(&sys, &dev, &swap::Spec::Number(259, 3), 4096).unwrap().name, "nvme0n1p3");
    // not there (yet): the boot waits a while, then goes on
    assert_eq!(swap::find(&sys, &dev, &swap::Spec::Uuid(swap::uuid_v4([9; 16])), 4096), None);
    assert_eq!(swap::find(&sys, &dev, &swap::Spec::Path("/dev/sdb2".into()), 4096), None);
    assert_eq!(swap::find(&sys, &dev, &swap::Spec::Path("/dev/../etc".into()), 4096), None);
    assert_eq!(swap::find(&sys, &dev, &swap::Spec::Number(8, 9), 4096), None);
    assert_eq!(swap::find(&base.join("nothing"), &dev, &swap::Spec::Uuid(uuid), 4096), None);
    // a hibernated swap is found by its UUID too (that is the whole point)
    let mut h = swap::make(4096, 1000, uuid, "phai-swap").unwrap();
    h[4086..].copy_from_slice(b"S1SUSPEND\0");
    std::fs::write(dev.join("nvme0n1p3"), &h).unwrap();
    assert_eq!(swap::find(&sys, &dev, &swap::Spec::Uuid(uuid), 4096).unwrap().info.unwrap().sig, swap::Sig::Hibernated);
    assert_eq!(swap::dev_number("8:3\n").as_deref(), Some("8:3"));
    assert_eq!(swap::dev_number("x"), None);
    let _ = std::fs::remove_dir_all(&base);
}

/// Phai's note in a swap's bootbits, and the verdict on an image: restored only when its root is
/// as the note says; set aside when the root was mounted since, is gone, or is not ext4; left to
/// the kernel with no note; nothing to do with no image.
#[test]
fn an_image_is_restored_only_onto_the_disk_it_left() {
    let root_uuid = parse_uuid("89579625-10ad-4cee-8b14-2bbcb40e0b2a").unwrap();
    let root = |mtime: u32, count: u16| {
        let mut d = vec![0u8; 2048];
        d[1024 + 0x38..1024 + 0x3a].copy_from_slice(&0xEF53u16.to_le_bytes());
        d[1024 + 0x68..1024 + 0x78].copy_from_slice(&root_uuid);
        d[1024 + 0x2C..1024 + 0x30].copy_from_slice(&mtime.to_le_bytes());
        d[1024 + 0x34..1024 + 0x36].copy_from_slice(&count.to_le_bytes());
        d
    };
    let note = swap::Stamp::of_root(&root(1_765_000_000, 41)).unwrap();
    assert_eq!(note, swap::Stamp { root_uuid, mtime: 1_765_000_000, mnt_count: 41 });
    assert_eq!(swap::Stamp::of_root(&[0u8; 2048]), None, "not ext4");
    let mut page = swap::make(4096, 1000, swap::uuid_v4([5; 16]), "").unwrap();
    swap::Stamp::write(&mut page, Some(&note));
    assert_eq!(&page[..8], b"PHAIHIB1");
    assert_eq!(swap::Stamp::read(&page), Some(note));
    assert_eq!(swap::read(&page).unwrap().sig, swap::Sig::Swap, "the note leaves the header a swap's");
    // no image: nothing to judge
    assert_eq!(swap::verdict(&page, |_| Some(root(1_765_000_000, 41))), swap::Verdict::NoImage);
    page[4086..].copy_from_slice(b"S1SUSPEND\0");
    // the same mount: restored
    assert_eq!(swap::verdict(&page, |u| (*u == root_uuid).then(|| root(1_765_000_000, 41))), swap::Verdict::Restore);
    // mounted again since (another boot entry, another system): set aside
    assert!(matches!(swap::verdict(&page, |_| Some(root(1_765_003_600, 42))), swap::Verdict::SetAside(w) if w.contains("mounted since")));
    assert!(matches!(swap::verdict(&page, |_| Some(root(1_765_000_000, 42))), swap::Verdict::SetAside(_)), "the count alone");
    assert!(matches!(swap::verdict(&page, |_| None), swap::Verdict::SetAside(w) if w.contains("not here")), "its disk taken out");
    assert!(matches!(swap::verdict(&page, |_| Some(vec![0u8; 2048])), swap::Verdict::SetAside(w) if w.contains("no longer")), "made into something else");
    // no note (a swap Phai did not turn on): the kernel decides, as on any Linux
    swap::Stamp::write(&mut page, None);
    assert_eq!(&page[..32], &[0u8; 32]);
    assert_eq!(swap::verdict(&page, |_| None), swap::Verdict::Unchecked);
    assert_eq!(swap::read(&page).unwrap().sig, swap::Sig::Hibernated, "wiping the note leaves the rest");
    assert_eq!(swap::Stamp::read(&[1, 2]), None);
}

/// `resume=UUID=` of the file system holding a swap file (with resume_offset=): found by its
/// ext4 UUID when no swap header has it.
#[test]
fn a_swap_files_file_system_found_by_its_uuid() {
    let base = std::env::temp_dir().join(format!("phai-initramfs-swapfile-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let (sys, dev) = (base.join("sys"), base.join("dev"));
    std::fs::create_dir_all(sys.join("vda2")).unwrap();
    std::fs::create_dir_all(&dev).unwrap();
    std::fs::write(sys.join("vda2").join("dev"), "253:2\n").unwrap();
    let u = parse_uuid("89579625-10ad-4cee-8b14-2bbcb40e0b2a").unwrap();
    let mut d = vec![0u8; 8192];
    d[1024 + 0x38..1024 + 0x3a].copy_from_slice(&0xEF53u16.to_le_bytes());
    d[1024 + 0x68..1024 + 0x78].copy_from_slice(&u);
    d[1024 + 0x78..1024 + 0x81].copy_from_slice(b"phai-root");
    std::fs::write(dev.join("vda2"), &d).unwrap();
    let f = swap::find(&sys, &dev, &swap::Spec::Uuid(u), 4096).unwrap();
    assert_eq!((f.number.as_str(), f.info), ("253:2", None));
    assert_eq!(swap::find(&sys, &dev, &swap::Spec::Label("phai-root".into()), 4096).unwrap().name, "vda2");
    let _ = std::fs::remove_dir_all(&base);
}

/// ข3: the encrypted root's disk on the command line, by its LUKS2 UUID (as `UUID=` or alone) or
/// its path; anything else is no disk (the boot then looks for the root as usual and says so).
#[test]
fn the_encrypted_roots_disk_on_the_command_line() {
    let u = "0B3F7C2E-1D4A-4F6B-9C8D-7E6F5A4B3C2D";
    assert_eq!(parse_cmdline(&format!("root=LABEL=phai-root luks=UUID={u} quiet")).luks, Some(Luks::Uuid(u.to_ascii_lowercase())));
    assert_eq!(parse_cmdline(&format!("luks={u}")).luks, Some(Luks::Uuid(u.to_ascii_lowercase())));
    assert_eq!(parse_cmdline("luks=/dev/nvme0n1p2").luks, Some(Luks::Path("/dev/nvme0n1p2".into())));
    for bad in ["luks=", "luks=UUID=1234", "luks=/dev/../etc/shadow", "luks=sda2"] {
        assert_eq!(parse_cmdline(bad).luks, None, "{bad}");
    }
    assert_eq!(parse_cmdline("root=LABEL=phai-root").luks, None);
}

/// Wrong passwords: two slips free, then the wait doubles to a minute and stays there, however
/// many (no overflow at the four-billionth).
#[test]
fn the_wait_after_wrong_passwords() {
    let w: Vec<u32> = (0..10).map(wait_after).collect();
    assert_eq!(w, [0, 0, 0, 2, 4, 8, 16, 32, 60, 60]);
    assert_eq!(wait_after(u32::MAX), 60);
    assert_eq!(wait_after(40), 60);
}

/// A recovery key as people type it: groups with spaces or dashes, Thai digits, or the Thai
/// layout's number row (Kedmanee's ๅ/-ภถุึคตจ are 1 to 0); a password with a letter in it, or
/// digits alone, is left as typed.
#[test]
fn a_recovery_key_as_people_type_it() {
    assert_eq!(recovery_form("123456-789012-345678").as_deref(), Some(&b"123456789012345678"[..]));
    assert_eq!(recovery_form("1234 5678 9012").as_deref(), Some(&b"123456789012"[..]));
    assert_eq!(recovery_form("๑๒๓๔๕๖๗๘๙๐").as_deref(), Some(&b"1234567890"[..]));
    assert_eq!(recovery_form("ๅ/-ภถุึคตจ").as_deref(), Some(&b"1234567890"[..]));
    assert_eq!(recovery_form("1234567890"), None);
    assert_eq!(recovery_form("pass word-1"), None);
    assert_eq!(recovery_form("12-34"), None, "too short to be a key");
    assert_eq!(recovery_form(""), None);
}

/// ext4's size from its superblock, 32- and 64-bit; a FAT boot sector told from others.
#[test]
fn the_sizes_and_kinds_the_encryption_in_place_reads() {
    let mut d = vec![0u8; 2048];
    d[1024 + 0x38..1024 + 0x3A].copy_from_slice(&0xEF53u16.to_le_bytes());
    d[1024 + 0x68] = 1; // a uuid not all zero
    d[1024 + 0x04..1024 + 0x08].copy_from_slice(&5_000_000u32.to_le_bytes());
    d[1024 + 0x18] = 2; // 4096
    assert!(ext4_uuid(&d).is_some());
    {
        assert_eq!(ext4_bytes(&d), Some(5_000_000 * 4096));
        d[1024 + 0x150] = 1;
        assert_eq!(ext4_bytes(&d), Some(5_000_000 * 4096), "hi without INCOMPAT_64BIT");
        d[1024 + 0x60] = 0x80;
        assert_eq!(ext4_bytes(&d), Some(((1u64 << 32) + 5_000_000) * 4096));
        d[1024 + 0x18] = 40;
        assert_eq!(ext4_bytes(&d), None);
    }
    assert_eq!(ext4_bytes(&[0u8; 2048]), None);
    let mut f = vec![0u8; 512];
    f[0] = 0xEB;
    f[510] = 0x55;
    f[511] = 0xAA;
    assert!(!is_fat(&f));
    f[0x52..0x5A].copy_from_slice(b"FAT32   ");
    assert!(is_fat(&f));
    f[0] = 0;
    assert!(!is_fat(&f));
    assert!(!is_fat(&f[..100]));
}

/// A dynamic ELF64 put together by hand: its interpreter and needed libraries read through the
/// PT_LOAD that holds DT_STRTAB; a static one needs nothing; broken ones are refused, not panicked.
#[test]
fn what_a_program_needs_to_start() {
    let mut f = vec![0u8; 0x400];
    f[..4].copy_from_slice(b"\x7fELF");
    f[4] = 2;
    f[5] = 1;
    f[0x20..0x28].copy_from_slice(&64u64.to_le_bytes());
    f[0x36..0x38].copy_from_slice(&56u16.to_le_bytes());
    f[0x38..0x3A].copy_from_slice(&3u16.to_le_bytes());
    let ph = |f: &mut Vec<u8>, i: usize, kind: u32, off: u64, va: u64, sz: u64| {
        let h = 64 + i * 56;
        f[h..h + 4].copy_from_slice(&kind.to_le_bytes());
        f[h + 8..h + 16].copy_from_slice(&off.to_le_bytes());
        f[h + 16..h + 24].copy_from_slice(&va.to_le_bytes());
        f[h + 32..h + 40].copy_from_slice(&sz.to_le_bytes());
    };
    ph(&mut f, 0, 3, 0x200, 0x200, 26);
    f[0x200..0x21A].copy_from_slice(b"/lib/ld-musl-x86_64.so.1\0\0");
    ph(&mut f, 1, 1, 0, 0x10000, 0x400);
    ph(&mut f, 2, 2, 0x300, 0x10300, 64);
    let dynent = |f: &mut Vec<u8>, k: usize, tag: u64, val: u64| {
        let at = 0x300 + k * 16;
        f[at..at + 8].copy_from_slice(&tag.to_le_bytes());
        f[at + 8..at + 16].copy_from_slice(&val.to_le_bytes());
    };
    dynent(&mut f, 0, 1, 1);
    dynent(&mut f, 1, 1, 16);
    dynent(&mut f, 2, 5, 0x10280);
    dynent(&mut f, 3, 0, 0);
    f[0x280..0x2A0].copy_from_slice(b"\0libext2fs.so.2\0libc.musl.so.1\0\0");
    let (interp, needed) = elf_needs(&f).unwrap();
    assert_eq!(interp.as_deref(), Some("/lib/ld-musl-x86_64.so.1"));
    assert_eq!(needed, ["libext2fs.so.2", "libc.musl.so.1"]);
    // a name leaving its folder is refused
    f[0x281..0x283].copy_from_slice(b"..");
    assert_eq!(elf_needs(&f), None);
    // cut anywhere: never a panic
    for n in 0..f.len() {
        let _ = elf_needs(&f[..n]);
    }
    let mut st = f.clone();
    st[0x38] = 0;
    assert_eq!(elf_needs(&st), Some((None, vec![])));
    assert_eq!(elf_needs(b"#!/bin/sh\n"), None);
}
