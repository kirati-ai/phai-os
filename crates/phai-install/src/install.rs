//! Installing to a disk from the CD, with no network (milestone ก3).
//!
//! The steps are written as data first ([`steps`]), so what will run can be read and tested on
//! any machine; [`run`] carries them out on Linux. The disk's table (`gpt`) and, since ร5
//! (blueprint 2.8), its file systems (`phai-fs`) are Phai's own, and an x86 machine started by
//! UEFI boots the kernel straight from a firmware entry (`efi`); BIOS machines use syslinux, and
//! grub stays only as the way back where that entry cannot be written (an ARM board, a CD started
//! by BIOS) and, since 2026-12-25, beside the entry on the removable path, for a firmware that loses the entry or knows only
//! names of its own (a Lenovo C340: "Error 1962"), until Phai has its own loader for that path. Running the whole install again on a half-installed
//! disk starts it over cleanly, which is how a power cut in the middle is recovered.

use crate::answers::Answers;

/// Where the new system is assembled.
pub const TARGET: &str = "/mnt/phai";
/// The CD's packages (Alpine's diskless boot mounts the CD here); written as the installed
/// system's repository. Installing takes them from wherever the medium is mounted
/// (`phai_sys::medium::medium_repo`: a USB stick is `/media/sda`, not here).
pub const CD_REPO: &str = "/media/cdrom/apks";
/// The file systems' labels: the kernel command line and fstab find them by these.
pub const ROOT_LABEL: &str = "phai-root";
pub const BOOT_LABEL: &str = "PHAI-BOOT";
/// What the kernel needs on its command line to reach the root on any disk the installer takes.
pub const KERNEL_ARGS: &str = "root=LABEL=phai-root rootfstype=ext4 modules=sd-mod,usb-storage,ext4,vfat,nvme quiet";
/// Packages the installed system has beyond the CD's running set (`/etc/apk/world`): the kernel,
/// which a CD boots straight from its own files, the microcode, the boot loaders and the file
/// tools; and the firmware its role's list names (roles/*.list).
pub const EXTRA_PACKAGES: [&str; 10] = [
    "linux-lts",
    "linux-firmware-none",
    "intel-ucode",
    "amd-ucode",
    "mkinitfs",
    "syslinux",
    "grub-efi",
    "e2fsprogs",
    // resize2fs: the boot makes the root's file system room for its header when the disk is
    // encrypted in place (docs/disk-encryption.md ข4; the owner allowed it, 2026-12-16; Alpine's,
    // a temporary path until Phai's own ext4 resizing)
    "e2fsprogs-extra",
    "dosfstools",
];
/// The graphics card's drivers, so the login page's grove is laid by the card (phai-display's
/// feature gpu; the owner, 2026-12-11, "Both editions"): Vulkan's loader and Mesa's Vulkan for
/// Intel's and AMD's cards. On both editions' CDs on x86_64 (mkimg's `phai_card`, which a test
/// checks against this), installed on the disk; the CD itself runs without them, in RAM.
pub const CARD_PACKAGES: [&str; 3] = ["vulkan-loader", "mesa-vulkan-intel", "mesa-vulkan-ati"];
/// What each role installs (blueprint 7.1 decision 54; the owner, 2026-12-12: "เราควรจะมี list
/// program ในการติดตั้งของแต่ละส่วน"): roles/common.list for every machine, roles/<role>.list on top.
/// The CD's build puts on the CD what every list names; the installer takes the chosen role's.
pub const COMMON_LIST: &str = include_str!("../../../roles/common.list");
pub const SERVER_LIST: &str = include_str!("../../../roles/server.list");
pub const DESKTOP_LIST: &str = include_str!("../../../roles/desktop.list");

/// A role's list read: files of Phai's copied from the CD, Alpine's packages, the firmware.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoleList {
    pub files: Vec<&'static str>,
    pub apk: Vec<&'static str>,
    pub firmware: Vec<&'static str>,
    /// On the CD, not installed: turned on later by a person (phaid's apps.rs).
    pub choice: Vec<&'static str>,
}

/// Reads a list (roles/*.list): `/PATH`, `apk NAME`, `firmware NAME` or `choice NAME` a line, `#` comments, blank
/// lines; anything else is an error with its line, so a mistyped line never goes unseen.
pub fn parse_list(text: &'static str) -> Result<RoleList, String> {
    let mut l = RoleList::default();
    for (i, line) in text.lines().enumerate() {
        let t = line.split('#').next().unwrap_or("").trim();
        if t.is_empty() {
            continue;
        }
        let mut w = t.split_whitespace();
        let (first, second, more) = (w.next().unwrap_or(""), w.next(), w.next());
        match (first, second, more) {
            (path, None, None) if path.starts_with('/') && !path.contains("..") => l.files.push(path),
            ("apk", Some(name), None) => l.apk.push(name),
            ("firmware", Some(name), None) => l.firmware.push(name),
            ("choice", Some(name), None) => l.choice.push(name),
            _ => return Err(format!("line {}: {line:?} is not /PATH, apk NAME, firmware NAME or choice NAME", i + 1)),
        }
    }
    Ok(l)
}

/// Everything `e` installs: roles/common.list and its own, each thing once, in the lists' order.
pub fn role(e: Edition) -> RoleList {
    let own = match e {
        Edition::Server => SERVER_LIST,
        Edition::Desktop => DESKTOP_LIST,
    };
    // the lists are this program's own (include_str!), checked by `the_role_lists_read`
    let (mut all, more) = (parse_list(COMMON_LIST).unwrap_or_default(), parse_list(own).unwrap_or_default());
    for (to, from) in [(&mut all.files, more.files), (&mut all.apk, more.apk), (&mut all.firmware, more.firmware), (&mut all.choice, more.choice)] {
        for x in from {
            if !to.contains(&x) {
                to.push(x);
            }
        }
    }
    all
}

#[test]
fn the_role_lists_read() {
    for text in [COMMON_LIST, SERVER_LIST, DESKTOP_LIST] {
        let l = parse_list(text).unwrap();
        assert!(!l.files.is_empty() || !l.apk.is_empty());
    }
    let (server, desktop) = (role(Edition::Server), role(Edition::Desktop));
    // every role: the system, the screen and the small programs (the owner: a calculator on the server too)
    for f in ["/usr/local/bin/phai", "/usr/local/bin/phai-display", "/usr/local/bin/phai-calc", "/etc/phai"] {
        assert!(server.files.contains(&f) && desktop.files.contains(&f), "{f}");
    }
    // phaid on both: one way to the system's work (2026-12-21, "ต้องเป็นชุดเดียวกัน")
    assert!(server.files.contains(&"/usr/local/bin/phaid") && desktop.files.contains(&"/usr/local/bin/phaid"));
    // Phai Desk, Studio, DB Studio, SQL, PHS, phai-win and Rust's compiler left both on 2026-12-23 (docs/decisions.md): smaller CDs
    for e in [&server, &desktop] {
        for gone in ["bin/phai-desk", "bin/phai-desk-relay", "bin/phai-studio", "bin/phai-dbstudio", "bin/phai-sql-server", "bin/phs", "bin/phai-win", "bin/cargo"] {
            assert!(!e.files.iter().any(|f| f.ends_with(&format!("/{gone}"))), "{gone}");
        }
        assert!(!e.apk.contains(&"rust") && !e.apk.contains(&"cargo"));
    }
    // Wine left both editions on 2026-12-14 (the owner: "เอาออกด้วย")
    assert!(!desktop.apk.contains(&"wine") && !server.apk.contains(&"wine"));
    assert!(server.apk.contains(&"php85") && !desktop.apk.contains(&"php85"));
    assert!(!server.files.contains(&"/etc/phai-release") && !desktop.files.contains(&"/etc/phai-release"), "written for the role, not copied");
    for e in [Edition::Server, Edition::Desktop] {
        let r = e.release("0.1.0");
        assert!(r.contains(&format!("VARIANT_ID={}\n", e.id())) && r.contains("ID=phai\n") && r.contains("VERSION_ID=0.1.0\n"), "{r}");
        assert_eq!(Edition::from_release(&r), e, "read back as the same role");
        let a = crate::answers::parse("disk = /dev/sda\nerase = yes\n").unwrap();
        assert!(steps_for(Arch::X86_64, e, &a, "0.1.0", &[], 1).iter().any(|(_, x)| *x == Step::Write("/etc/phai-release".into(), r.clone())), "the installer writes it");
    }
    for bad in ["apk", "apk a b", "etc/x", "/a/../b", "copy /x", "firmware", "choice"] {
        assert!(parse_list(bad).is_err(), "{bad}");
    }
    assert_eq!(parse_list("# c\n\n/x # y\napk a\nfirmware f\nchoice c\n").unwrap(), RoleList { files: vec!["/x"], apk: vec!["a"], firmware: vec!["f"], choice: vec!["c"] });
}

/// The machine's kind (milestone ก9): x86_64 boots by BIOS or UEFI; 64-bit ARM by UEFI only, with
/// no syslinux and no Intel or AMD microcode (server/iso/mkimg.phai-server.sh does the same).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arch {
    X86_64,
    Aarch64,
}

impl Arch {
    /// The one this program was built for, which is the machine it runs on.
    pub fn this() -> Arch {
        if std::env::consts::ARCH == "aarch64" {
            Arch::Aarch64
        } else {
            Arch::X86_64
        }
    }

    /// EXTRA_PACKAGES for this kind.
    pub fn extra_packages(self) -> Vec<&'static str> {
        EXTRA_PACKAGES.iter().copied().filter(|p| self == Arch::X86_64 || !matches!(*p, "intel-ucode" | "amd-ucode" | "syslinux")).collect()
    }

    /// grub's target for UEFI.
    pub fn grub_target(self) -> &'static str {
        match self {
            Arch::X86_64 => "x86_64-efi",
            Arch::Aarch64 => "arm64-efi",
        }
    }
}

/// Which edition of Phai OS is installed: the one the CD is (its `/etc/phai-release`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edition {
    Server,
    Desktop,
}

impl Edition {
    /// From an os-release style file: `VARIANT_ID=desktop` is the Desktop, anything else the Server.
    pub fn from_release(text: &str) -> Edition {
        if text.lines().any(|l| matches!(l.trim(), "VARIANT_ID=desktop" | "VARIANT_ID=\"desktop\"")) {
            Edition::Desktop
        } else {
            Edition::Server
        }
    }

    /// The edition of the running CD.
    pub fn this() -> Edition {
        Edition::from_release(&std::fs::read_to_string("/etc/phai-release").unwrap_or_default())
    }

    pub fn name(self) -> &'static str {
        match self {
            Edition::Server => "Phai Server",
            Edition::Desktop => "Phai Desktop",
        }
    }

    /// Phai's own files and settings the installed system takes from the CD: its role's lists.
    pub fn copies(self) -> Vec<String> {
        role(self).files.iter().map(|x| x.to_string()).collect()
    }

    /// The role's word in the answers file and in `/etc/phai-release`'s VARIANT_ID.
    pub fn id(self) -> &'static str {
        match self {
            Edition::Server => "server",
            Edition::Desktop => "desktop",
        }
    }

    /// `/etc/phai-release` for this role (os-release's format; /etc/os-release stays Alpine's): what
    /// every program reads to know the machine's role (VARIANT_ID), written by the installer for the
    /// role chosen, no longer copied from the CD.
    pub fn release(self, version: &str) -> String {
        self.release_at(version, &stage_of(&std::fs::read_to_string("/etc/phai-release").unwrap_or_default()))
    }

    /// [`Self::release`] with the release's stage (`preview`, `alpha`, `beta`, `rc`; empty for none): its
    /// own `PHAI_STAGE` line and in VERSION and PRETTY_NAME, while VERSION_ID stays numbers alone
    /// (phai-update compares them; docs/decisions.md 2026-12-21: Preview before Alpha).
    pub fn release_at(self, version: &str, stage: &str) -> String {
        let (name, variant) = match self {
            Edition::Server => ("Phai Server", "Server"),
            Edition::Desktop => ("Phai Desktop", "Desktop"),
        };
        let shown = match stage {
            "preview" => " Preview",
            "alpha" => " Alpha",
            "beta" => " Beta",
            "rc" => " RC",
            _ => "",
        };
        let line = if shown.is_empty() { String::new() } else { format!("PHAI_STAGE={stage}\n") };
        format!("NAME=\"{name}\"\nID=phai\nID_LIKE=alpine\nVERSION_ID={version}\nVERSION=\"{version}{shown}\"\nPRETTY_NAME=\"{name} {version}{shown}\"\n{line}VARIANT=\"{variant}\"\nVARIANT_ID={}\nHOME_URL=\"https://monrak.net/\"\nANSI_COLOR=\"0;32\"\n", self.id())
    }
}


/// The stage the running CD's /etc/phai-release names (`PHAI_STAGE`), only one of the four known; else empty.
pub fn stage_of(release: &str) -> String {
    let v = release.lines().find_map(|l| l.trim().strip_prefix("PHAI_STAGE=")).unwrap_or("").trim().trim_matches('"');
    if ["preview", "alpha", "beta", "rc"].contains(&v) { v.to_string() } else { String::new() }
}

/// Is `svc` of [`runlevels`] linked on this install? Phai's SSH only when a key was given for root (the
/// answers' `ssh_key`, or a TEST CD's): its certificate is not whole (docs/security.md), so a machine for
/// people listens on no SSH port until its admin turns it on (`rc-update add phai-ssh default`).
pub fn linked(svc: &str, ssh_key_given: bool) -> bool {
    svc != "phai-ssh" || ssh_key_given
}

/// The device of partition `n` of `disk`: `/dev/sda` + 1 = `/dev/sda1`; a name ending in a digit
/// takes a `p` (`/dev/nvme0n1p1`, `/dev/mmcblk0p1`), as the kernel names them.
pub fn partition(disk: &str, n: u32) -> String {
    if disk.ends_with(|c: char| c.is_ascii_digit()) {
        format!("{disk}p{n}")
    } else {
        format!("{disk}{n}")
    }
}

/// The swap the installer makes: its size and its header's UUID (the boot finds it by that).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Swap {
    pub bytes: u64,
    pub uuid: [u8; 16],
}

/// The swap header's label.
pub const SWAP_LABEL: &str = "phai-swap";
const GIB: u64 = 1024 * 1024 * 1024;
/// The swap's size in GiB: the machine's memory rounded up, at least this...
pub const SWAP_MIN_GIB: u64 = 2;
/// ...and at most this: a machine of 64 GB hibernates into 32 GiB too, as the kernel writes only
/// the pages in use, compressed, and frees the page cache first (Documentation/admin-guide/pm/
/// sleep-states, `image_size`: 2/5 of memory by default). What does not fit is refused by the
/// kernel at hibernate time (ENOSPC), which phai-display says.
pub const SWAP_MAX_GIB: u64 = 32;
/// The root keeps at least this with a swap beside it (the Desktop's system and room for the
/// person's files); and the swap never takes more than a quarter of the disk.
pub const ROOT_KEEP_GIB: u64 = 10;

/// The swap for an edition on a machine of `mem_bytes` (MemTotal) with a disk of `disk_bytes`:
/// the Desktop gets its memory's size rounded up to a whole GiB, between SWAP_MIN_GIB and
/// SWAP_MAX_GIB, so it can hibernate; none when the disk is too small for it (the root would keep
/// less than ROOT_KEEP_GIB, or the swap would be over a quarter of the disk), and then hibernate
/// is simply not offered (phai-display reads no swap). The Server none: it keeps what it has (a
/// server is not hibernated, and its plan, its tests and its memory figures stay as they were).
pub fn swap_size(e: Edition, mem_bytes: u64, disk_bytes: u64) -> Option<u64> {
    if e == Edition::Server || mem_bytes == 0 {
        return None;
    }
    let swap = mem_bytes.div_ceil(GIB).clamp(SWAP_MIN_GIB, SWAP_MAX_GIB) * GIB;
    // what the boot partition and the table take: 256 MiB, the first MiB and the last
    let fixed = (crate::BOOT_MIB + 2) * 1024 * 1024;
    let root = disk_bytes.checked_sub(fixed + swap)?;
    (root >= ROOT_KEEP_GIB * GIB && swap.saturating_mul(4) <= disk_bytes).then_some(swap)
}

/// MemTotal from /proc/meminfo's text (proc(5): "MemTotal:  4027588 kB"), in bytes.
pub fn mem_total(meminfo: &str) -> Option<u64> {
    let l = meminfo.lines().find(|l| l.starts_with("MemTotal:"))?;
    let mut w = l.split_whitespace().skip(1);
    let n: u64 = w.next()?.parse().ok()?;
    match w.next() {
        Some("kB") | None => n.checked_mul(1024),
        _ => None,
    }
}

/// The installed system's /etc/fstab; the swap by its UUID, when there is one.
pub fn fstab(e: Edition, swap: Option<&Swap>) -> String {
    let mut t = format!(
        "# {}, installed by phai-install\nLABEL={ROOT_LABEL}\t/\text4\trw,relatime\t0 1\nLABEL={BOOT_LABEL}\t/boot\tvfat\trw,relatime,fmask=0177,dmask=0077\t0 2\n",
        e.name()
    );
    if let Some(s) = swap {
        t += &format!("UUID={}\tnone\tswap\tsw\t0 0\n", phai_initramfs::swap::uuid_text(&s.uuid));
    }
    t
}

/// ` resume=UUID=...` for every boot entry when there is a swap (Documentation/power/swsusp.rst);
/// a swap partition needs no `resume_offset=`. On the way back's entry too: whichever entry starts
/// after a hibernation, the image is restored or set aside before the root is used, never left for
/// a later boot to restore onto a disk that changed.
pub fn resume_arg(swap: Option<&Swap>) -> String {
    swap.map(|s| format!(" resume=UUID={}", phai_initramfs::swap::uuid_text(&s.uuid))).unwrap_or_default()
}

/// syslinux's menu for a BIOS machine (the boot partition is /boot; paths are from its root).
pub fn extlinux_conf(version: &str, e: Edition, swap: Option<&Swap>) -> String {
    let n = e.name();
    let resume = resume_arg(swap);
    let args = format!("{}{resume}", kernel_args(e));
    // ร3 step 4 (docs/init.md 5 and 8): on both editions phai-init with Phai's initramfs is the
    // default (each tried: faster boots, every killed service back, 20 power cuts of 20); OpenRC
    // with mkinitfs's initramfs stays beside it as the way back for one release.
    format!(
        "# {n} {version}, installed by phai-install\nDEFAULT phai-initramfs\nPROMPT 0\nTIMEOUT 20\n\
LABEL phai\n  MENU LABEL {n} {version} (recovery)\n  LINUX /vmlinuz-lts\n  INITRD /amd-ucode.img,/intel-ucode.img,/initramfs-lts\n  APPEND {KERNEL_ARGS}{resume}\n\
LABEL phai-init\n  MENU LABEL {n} {version} (phai-init)\n  LINUX /vmlinuz-lts\n  INITRD /amd-ucode.img,/intel-ucode.img,/initramfs-lts\n  APPEND {args} {INIT_ARG}\n\
LABEL phai-initramfs\n  MENU LABEL {n} {version}\n  LINUX /vmlinuz-lts\n  INITRD /amd-ucode.img,/intel-ucode.img{PHAI_INITRAMFS}\n  APPEND {args} {INIT_ARG}\n"
    )
}

/// Phai's initramfs on the boot partition (phai-initramfs, ร3 step 3), beside mkinitfs's.
pub const PHAI_INITRAMFS: &str = ",/initramfs-phai";

/// The kernel's line for an edition's own boot (phai-init's entries), quiet on both (the owner,
/// 2026-12-05: "ถ้าเราไม่ให้เห็นว่า เราโหลดอะไรในหน้าดำๆ จะได้ไหม"; 2026-12-08, of the Server: "อย่าลืม boot
/// screen ด้วยนะ ฉันไม่ชอบหน้าดำๆ"; decision 42): no kernel messages, no blinking cursor; the boot
/// screen (phai-splash) is the first picture. The way back (OpenRC) keeps its words, for rescue.
pub fn kernel_args(_e: Edition) -> String {
    // console=tty2: what is said while booting goes to the second console, for rescue
    // (Ctrl+Alt+F2), not on the screen
    format!("{KERNEL_ARGS} loglevel=0 vt.global_cursor_default=0 console=tty2")
}

/// The kernel argument that makes phai-init PID 1 (ร3).
pub const INIT_ARG: &str = "init=/usr/local/bin/phai-init";

/// grub's menu for a UEFI machine (the same partition, so the same paths); microcode only on x86.
pub fn grub_cfg(version: &str, arch: Arch, e: Edition, swap: Option<&Swap>) -> String {
    let n = e.name();
    // the menu hidden (Esc or Shift in that second shows it), the line quiet
    let hidden = "set timeout_style=hidden\nset timeout=1\n";
    let resume = resume_arg(swap);
    let args = format!("{}{resume}", kernel_args(e));
    let head = format!("# {n} {version}, installed by phai-install\n{hidden}set default=0\n");
    let entry = |title: &str, args: &str, initrd: &str| format!("menuentry \"{title}\" {{\n  linux /vmlinuz-lts {args}\n  initrd {initrd}\n}}\n");
    if arch != Arch::X86_64 {
        return head + &entry(&format!("{n} {version}"), &args, "/initramfs-lts");
    }
    // The same two as the firmware's own entries: phai-init with Phai's initramfs, and the way back, which is the default
    // when that initramfs was not made.
    let micro = "/amd-ucode.img /intel-ucode.img";
    head + "if [ ! -s /initramfs-phai ]; then set default=1; fi\n"
        + &entry(&format!("{n} {version}"), &format!("{args} {INIT_ARG}"), &format!("{micro} /initramfs-phai"))
        + &entry(&format!("{n} {version} (recovery)"), &format!("{KERNEL_ARGS}{resume}"), &format!("{micro} /initramfs-lts"))
}

/// mkinitfs's settings: what the initramfs must hold to find the root on SATA, NVMe, USB and
/// virtual disks, and read ext4 and FAT.
pub fn mkinitfs_conf() -> &'static str {
    "features=\"ata base ide scsi usb virtio ext4 vfat nvme keymap kms mmc\"\n"
}

/// What `phai status` reads to say the machine runs from its disk.
pub fn installed_file(version: &str, disk: &str, when_unix: u64) -> String {
    format!("version={version}\ndisk={disk}\ninstalled_unix={when_unix}\n")
}

/// The services of the installed system by runlevel: the CD's, without what only a CD needs
/// (`modloop`), with what a disk needs (`localmount` mounts /boot, `fsck` checks before it).
pub fn runlevels() -> Vec<(&'static str, &'static str)> {
    vec![
        ("devfs", "sysinit"),
        ("dmesg", "sysinit"),
        ("mdev", "sysinit"),
        ("hwdrivers", "sysinit"),
        ("hwclock", "boot"),
        ("modules", "boot"),
        ("sysctl", "boot"),
        ("hostname", "boot"),
        ("bootmisc", "boot"),
        ("syslog", "boot"),
        ("fsck", "boot"),
        ("root", "boot"),
        // fstab's swaps: phai-init's own step (it sets aside an image no boot restored); on the
        // way back's boot, Alpine's script
        ("swap", "boot"),
        ("localmount", "boot"),
        ("phai-fw", "boot"),
        ("networking", "boot"),
        ("seedrng", "boot"),
        ("acpid", "default"),
        // Wi-Fi, on both editions and Bluetooth, on both editions (the Server since 2026-12-19)
        ("dbus", "default"),
        ("iwd", "default"),
        ("phai-wifi", "default"),
        ("phai-bluetooth", "default"),
        ("phai-ntp", "default"),
        // installs signed updates on both editions (docs/update-format.md 8)
        ("phai-update", "default"),
        // Phai's cron in BusyBox crond's place since 2026-12-09 (crond stays as the way back)
        ("phai-cron", "default"),
        // Phai's SSH (ร6) in sshd's place since 2026-12-09, linked only when a key was given ([`linked`]);
        // where its script is (the
        // Server; a Desktop test CD)
        ("phai-ssh", "default"),
        ("phaid", "default"),
        ("phai-display", "default"),
        ("local", "default"),
        ("mount-ro", "shutdown"),
        ("killprocs", "shutdown"),
        ("savecache", "shutdown"),
    ]
}

/// The file systems `phai-fs` makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fs {
    Fat32,
    Ext4,
}

/// The initrds the EFI stub loads on a UEFI machine (the same files grub.cfg names).
pub fn uefi_initrds(arch: Arch) -> Vec<&'static str> {
    if arch == Arch::X86_64 {
        vec!["/amd-ucode.img", "/intel-ucode.img", "/initramfs-lts"]
    } else {
        vec!["/initramfs-lts"]
    }
}

/// One step of an install: what it is called (console English), and what it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Phai's GPT on the disk (in-process, `gpt`), with a swap partition of this many bytes at its
    /// end (0: none).
    Table(u64),
    /// A program to run, with its arguments.
    Run(Vec<String>),
    /// A file written with this text (path under the target).
    Write(String, String),
    /// [`Step::Write`], the file root's alone from its first byte (0600).
    Secret(String, String),
    /// A directory made (path under the target).
    Dir(String),
    /// The live system's files copied in (paths from `/`).
    Copy(Vec<String>),
    /// The services linked into their runlevels.
    Services,
    /// syslinux's MBR code (gptmbr.bin) put in the disk's first 440 bytes.
    MbrCode,
    /// A person's password hash put in the target's /etc/shadow (`shadow_with`): user, hash.
    Password(String, String),
    /// A file system made in-process (`phai-fs`, ร5): which, on what device, with what label.
    Mkfs(Fs, String, String),
    /// The swap's header written in-process (phai_initramfs::swap, mkswap's format): on what
    /// device, with what UUID.
    Mkswap(String, [u8; 16]),
    /// On an x86 machine started by UEFI (`direct`), a firmware boot entry that starts the
    /// kernel itself (`efi`, ร5: no boot loader). On every machine the `fallback` command too (grub, on the
    /// removable path), until Phai has its own loader for that path.
    UefiBoot { boot: String, description: String, cmdline: String, recovery: String, direct: bool, fallback: String, phai_init: bool },
}

/// The groups a person's account joins: sound, the screen's devices, the network, CDs, and wheel
/// (the machine's owners).
pub const USER_GROUPS: [&str; 5] = ["audio", "video", "netdev", "cdrom", "wheel"];

/// Root's password field on the installed disk: no password ever matches it (shadow(5)), so no
/// one logs in as root by a password, on the console or by SSH; a key given for root still works.
pub const ROOT_PASSWORD_FIELD: &str = "*";

/// /etc/shadow with `user`'s password field set to `hash` (shadow(5): name:password:...), the
/// rest of every line kept; None when there is no such user.
pub fn shadow_with(text: &str, user: &str, hash: &str) -> Option<String> {
    let mut found = false;
    let mut out = String::new();
    for line in text.lines() {
        let mut f: Vec<&str> = line.split(':').collect();
        if f.len() >= 2 && f[0] == user {
            f[1] = hash;
            found = true;
            out += &f.join(":");
        } else {
            out += line;
        }
        out.push('\n');
    }
    found.then_some(out)
}

fn run(args: &[&str]) -> Step {
    Step::Run(args.iter().map(|s| s.to_string()).collect())
}

/// Every step for `a` on this machine, in order, each with its name; the Desktop's swap sized by
/// this machine's memory and the disk (`swap_size`), its UUID random.
pub fn steps(a: &Answers, version: &str, world: &[String], when_unix: u64) -> Vec<(&'static str, Step)> {
    let edition = Edition::this();
    let mem = mem_total(&std::fs::read_to_string("/proc/meminfo").unwrap_or_default()).unwrap_or(0);
    let name = a.disk.rsplit('/').next().unwrap_or("");
    let disk = std::fs::read_to_string(format!("/sys/class/block/{name}/size")).ok().and_then(|s| s.trim().parse::<u64>().ok()).map(|n| n * 512).unwrap_or(0);
    let mut r = [0u8; 16];
    let random = std::fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut r)).is_ok() && r != [0; 16];
    let swap = swap_size(edition, mem, disk).filter(|_| random).map(|bytes| Swap { bytes, uuid: phai_initramfs::swap::uuid_v4(r) });
    steps_with(Arch::this(), edition, a, version, world, when_unix, swap)
}

/// Each step's words for people, in Thai: the installer's window shows them (CLAUDE.md: words a
/// person reads are Thai; the console keeps the English). Here beside the steps, so a step added
/// without its Thai fails `every_step_has_its_thai` instead of showing English on a Thai screen
/// (four had, until 2026-12-11; the table was phai-display's `thai_step`, lifted here).
pub fn thai(name: &str) -> Option<&'static str> {
    Some(match name {
        "Getting the installer's tools from the CD" => "เตรียมเครื่องมือจากแผ่น",
        "Letting go of anything on the disk" => "ปล่อยดิสก์ให้ว่าง",
        "Finding the system on the disk" => "หาระบบเดิมบนดิสก์",
        "Checking the files on the disk" => "ตรวจไฟล์เดิมบนดิสก์",
        "Making room beside the old system" => "เตรียมที่ข้างระบบเดิม",
        "Bringing the people and their settings over" => "ย้ายบัญชีและการตั้งค่ามา",
        "Writing the partition table" => "เขียนตารางแบ่งดิสก์",
        "Telling the kernel about it" => "แจ้งระบบเรื่องดิสก์ใหม่",
        "Making the boot file system (FAT32)" => "สร้างพื้นที่บูต",
        "Making the system's file system (ext4)" => "สร้างพื้นที่ระบบ",
        "Making the swap (for hibernate)" => "สร้างพื้นที่สำหรับไฮเบอร์เนต",
        "Mounting them" => "เปิดใช้พื้นที่ใหม่",
        "Getting the package keys ready" => "เตรียมกุญแจของแพ็กเกจ",
        "Installing the system from the CD" => "ติดตั้งระบบจากแผ่น (ขั้นนี้นานที่สุด)",
        "Copying Phai's own files and settings" => "คัดลอกโปรแกรมและค่าของไผ่",
        "Making Phai's initramfs" => "สร้างชุดเริ่มเครื่องของไผ่",
        "Making the person's own account" => "สร้างบัญชีของผู้ใช้",
        "Naming the machine and setting its time zone" => "ตั้งชื่อเครื่องและเขตเวลา",
        "Writing the file system table" => "เขียนตารางพื้นที่",
        "Turning on the services" => "เปิดบริการของระบบ",
        "Letting the given key log in as root" => "ให้กุญแจที่ให้มาเข้าเครื่องได้",
        "Installing the BIOS boot loader (syslinux)" => "ติดตั้งตัวบูตแบบ BIOS",
        "Letting UEFI machines start the kernel straight from the disk" => "ติดตั้งตัวบูตแบบ UEFI",
        "Marking the system as installed" => "บันทึกว่าติดตั้งแล้ว",
        "Writing everything to the disk" => "เขียนทุกอย่างลงดิสก์",
        _ => return None,
    })
}

/// How much of the progress bar a named step takes: by how long it takes, not one each. Measured
/// on the Server CD in QEMU (2026-12-11, 116.7 s in all): apk's packages from the CD 106.7 s
/// (91 %), the ext4 file system 1.8, Phai's initramfs 2.3, mounting 1.4, the UEFI and BIOS boot
/// loaders 1.4 and 1.0, the rest under a second. Each step keeps at least 1, so a step that is
/// slow on some machine (a slow USB disk's last write) still moves the bar. A bar of equal steps
/// sat at step 8 of 19, 42 %, through the whole of apk's (the owner, 2026-12-11).
pub fn weight(name: &str) -> u32 {
    match name {
        "Installing the system from the CD" => 80,
        "Making Phai's initramfs" | "Making the system's file system (ext4)" => 2,
        _ => 1,
    }
}

/// apk's own progress (its bytes) is done well before its step is: the packages' triggers run
/// after (mkinitfs, grub's; 60 s of the 106.7 measured, nothing said on the progress channel). So
/// the bytes move this much of the step, and the time after them the rest ([`trigger_share`]).
pub const APK_BYTES_PART: f32 = 0.45;

/// The share of apk's step `after` seconds into its triggers: from APK_BYTES_PART towards the
/// step's end, quickly at first and slower as it goes (25 s to cover 63 % of what is left), never
/// reaching it: the end comes when apk itself ends.
pub fn trigger_share(after: f32) -> f32 {
    let t = after.max(0.0);
    APK_BYTES_PART + (1.0 - APK_BYTES_PART) * 0.98 * (1.0 - (-t / 25.0).exp())
}

/// One line of apk's `--progress-fd` ("done/total", whole numbers; apk 3 adds the stage's name,
/// "done/total install") as the share done (0..=1); None for any other line. A total of 0, done
/// past the total, or a first word that is not two numbers: None or clamped, never past 1.
pub fn apk_progress(line: &str) -> Option<f32> {
    let (d, t) = line.split_whitespace().next()?.split_once('/')?;
    let (d, t): (u64, u64) = (d.parse().ok()?, t.parse().ok()?);
    (t > 0).then(|| (d as f64 / t as f64).clamp(0.0, 1.0) as f32)
}

/// The whole install's share done when the `k`-th named step (1-based) is `inner` of the way
/// through: the steps before it whole, by `weights`. 0 before the first; 1 when all are done.
pub fn share(weights: &[u32], k: usize, inner: f32) -> f32 {
    let all: u32 = weights.iter().sum();
    if all == 0 || k == 0 {
        return 0.0;
    }
    let before: u32 = weights.iter().take(k - 1).sum();
    let here = weights.get(k - 1).copied().unwrap_or(0) as f32 * inner.clamp(0.0, 1.0);
    ((before as f32 + here) / all as f32).clamp(0.0, 1.0)
}

/// The install's parts, as a person reads them (English, Thai): its twenty-odd steps in four, so the
/// line under the bar says "ช่วงที่ 2 จาก 4 · ติดตั้งระบบ" instead of "ขั้นที่ 9 จาก 20" beside a bar at
/// 84 % (the owner, 2026-12-12: "ขั้นตอนไม่สมดุล": the bar goes by time, the steps one each).
pub const PARTS: [(&str, &str); 4] = [
    ("Preparing the disk", "เตรียมดิสก์"),
    ("Installing the system", "ติดตั้งระบบ"),
    ("Setting up the machine", "ตั้งค่าเครื่อง"),
    ("Installing the boot loader", "ติดตั้งตัวบูต"),
];

/// Which part (1-based, into [`PARTS`]) a named step belongs to; None for a step not placed yet
/// (`every_step_has_its_part` fails for it). The steps' order keeps the parts in order.
pub fn part(name: &str) -> Option<usize> {
    Some(match name {
        "Getting the installer's tools from the CD"
        | "Letting go of anything on the disk"
        | "Finding the system on the disk"
        | "Checking the files on the disk"
        | "Making room beside the old system"
        | "Writing the partition table"
        | "Telling the kernel about it"
        | "Making the boot file system (FAT32)"
        | "Making the system's file system (ext4)"
        | "Making the swap (for hibernate)"
        | "Mounting them" => 1,
        "Getting the package keys ready" | "Installing the system from the CD" | "Copying Phai's own files and settings" | "Making Phai's initramfs" => 2,
        "Making the person's own account" | "Bringing the people and their settings over" | "Naming the machine and setting its time zone" | "Writing the file system table" | "Turning on the services" | "Letting the given key log in as root" => 3,
        "Installing the BIOS boot loader (syslinux)" | "Letting UEFI machines start the kernel straight from the disk" | "Marking the system as installed" | "Writing everything to the disk" => 4,
        _ => return None,
    })
}

/// What apk is doing now, read from its own lines (without `--quiet`): a package being installed,
/// or a package's trigger run after them all (mkinitfs, grub...: a minute on the Desktop CD with
/// nothing else said).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApkDoing {
    /// (n, of, the package's name)
    Package(u32, u32, String),
    /// the package whose trigger runs
    Trigger(String),
}

/// apk's "(n/N) Installing NAME (VERSION)" (apk 3 pads n: "( 12/540)") or "Executing
/// NAME-VERSION.trigger" as what it is doing; None for any other line. Never panics on odd input.
pub fn apk_doing(line: &str) -> Option<ApkDoing> {
    let l = line.trim();
    if let Some(rest) = l.strip_prefix("Executing ") {
        let file = rest.split_whitespace().next()?.strip_suffix(".trigger")?;
        return Some(ApkDoing::Trigger(package_name(file).to_string()));
    }
    let rest = l.strip_prefix('(')?;
    let (nums, rest) = rest.split_once(')')?;
    let (n, of) = nums.split_once('/')?;
    let (n, of): (u32, u32) = (n.trim().parse().ok()?, of.trim().parse().ok()?);
    let mut words = rest.split_whitespace();
    if words.next()? != "Installing" || n == 0 || n > of {
        return None;
    }
    let name = words.next()?;
    Some(ApkDoing::Package(n, of, name.to_string()))
}

/// The name of one of Phai's own programs, from a path in the role's list ("/usr/local/bin/phaid" ->
/// "phaid"): the installer says each as it copies it. None for its settings and services.
pub fn own_program(path: &str) -> Option<&str> {
    path.strip_prefix("/usr/local/bin/").filter(|n| !n.is_empty() && !n.contains('/'))
}

#[test]
fn phai_programs_are_named() {
    assert_eq!(own_program("/usr/local/bin/phai-dns"), Some("phai-dns"));
    for other in ["", "/usr/local/bin/", "/usr/local/bin/a/b", "/etc/init.d/phaid", "/usr/local/sbin/rc-service"] {
        assert_eq!(own_program(other), None, "{other:?}");
    }
    for e in [Edition::Server, Edition::Desktop] {
        let files = e.copies();
        let own: Vec<&str> = files.iter().filter_map(|p| own_program(p)).collect();
        assert!(own.contains(&"phai-install") && own.contains(&"phai-display") && own.iter().all(|n| n.starts_with("phai")), "{own:?}");
    }
}

/// A package's name from NAME-VERSION-rN ("busybox-1.37.0-r12" -> "busybox"); the whole when it has
/// no version.
fn package_name(file: &str) -> &str {
    let mut cut = file;
    // the release (-rN), then the version (the last "-" followed by a digit)
    if let Some((head, r)) = cut.rsplit_once('-') {
        if r.starts_with('r') && r[1..].chars().all(|c| c.is_ascii_digit()) && r.len() > 1 {
            cut = head;
        }
    }
    match cut.rsplit_once('-') {
        Some((head, v)) if v.starts_with(|c: char| c.is_ascii_digit()) && !head.is_empty() => head,
        _ => file,
    }
}

#[test]
fn apk_says_what_it_is_doing() {
    use ApkDoing::*;
    assert_eq!(apk_doing("(1/540) Installing musl (1.2.5-r0)"), Some(Package(1, 540, "musl".into())));
    assert_eq!(apk_doing("( 12/540) Installing font-noto-thai (2.0-r1)"), Some(Package(12, 540, "font-noto-thai".into())));
    assert_eq!(apk_doing("Executing busybox-1.37.0-r12.trigger"), Some(Trigger("busybox".into())));
    assert_eq!(apk_doing("Executing mkinitfs-3.11.1-r0.trigger"), Some(Trigger("mkinitfs".into())));
    assert_eq!(apk_doing("Executing odd.trigger"), Some(Trigger("odd".into())));
    for odd in ["", "(", "()", "(1/0) Installing x (1)", "(5/3) Installing x", "(a/b) Installing x", "(1/2) Purging x (1)", "OK: 900 MiB in 540 packages", "12/540", "(1/2) Installing", "Executing x.sh"] {
        assert_eq!(apk_doing(odd), None, "{odd:?}");
    }
}

/// Every step for `a` on a machine of `arch`, with no swap.
pub fn steps_for(arch: Arch, edition: Edition, a: &Answers, version: &str, world: &[String], when_unix: u64) -> Vec<(&'static str, Step)> {
    steps_with(arch, edition, a, version, world, when_unix, None)
}

/// Every step for `a` on a machine of `arch`, with `swap` (partition 3) when given.
pub fn steps_with(arch: Arch, edition: Edition, a: &Answers, version: &str, world: &[String], when_unix: u64, swap: Option<Swap>) -> Vec<(&'static str, Step)> {
    let boot = partition(&a.disk, 1);
    let root = partition(&a.disk, 2);
    let swap_dev = partition(&a.disk, 3);
    let sw = swap.as_ref();
    let swap_wait = if swap.is_some() { format!(" && [ -b {swap_dev} ]") } else { String::new() };
    let t = TARGET;
    let mut packages: Vec<String> = world.to_vec();
    // the role's packages and firmware (roles/*.list), the machine's kind's, and the card's drivers
    // on x86_64 (phai-display for ARM draws by the processor)
    let list = role(edition);
    let card: &[&str] = if arch == Arch::X86_64 { &CARD_PACKAGES } else { &[] };
    for p in list.apk.iter().copied().chain(arch.extra_packages()).chain(list.firmware.iter().copied()).chain(card.iter().copied()) {
        if !packages.iter().any(|w| w == p) {
            packages.push(p.to_string());
        }
    }
    let repo = phai_sys::medium::medium_repo();
    // `--progress-fd 1`: apk's own "done/total" lines on its output, which phai-install reads to move
// the bar through the longest step (the owner, 2026-12-11: the bar sat at 42% for a long while);
// not `--quiet`, so its "(n/N) Installing NAME" and "Executing NAME.trigger" say what it is doing
let mut apk = vec!["apk", "add", "--root", t, "--initdb", "--no-network", "--progress-fd", "1", "--repository", &repo, "--keys-dir", "/etc/apk/keys"];
    apk.extend(packages.iter().map(String::as_str));
    let mut ssh = vec![];
    if let Some(k) = &a.ssh_key {
        ssh.push(("Letting the given key log in as root", Step::Dir("/root/.ssh".into())));
        ssh.push(("", Step::Write("/root/.ssh/authorized_keys".into(), format!("{k}\n"))));
        ssh.push(("", run(&["chmod", "700", &format!("{t}/root/.ssh")])));
        ssh.push(("", run(&["chmod", "600", &format!("{t}/root/.ssh/authorized_keys")])));
    }
    let mut s = vec![
        // a swap on the disk in use (an old Phai's, turned on by hand) is turned off first: the
        // kernel would go on writing its pages over the new file systems
        ("Letting go of anything on the disk", run(&["sh", "-c", &format!("umount {t}/boot {t}/dev {t}/proc {t}/sys {t} 2>/dev/null; for s in $(awk 'NR>1 && ($1 == \"{d}\" || $1 ~ \"^{d}p?[0-9]+$\") {{print $1}}' /proc/swaps); do swapoff \"$s\"; done; true", d = a.disk)])),
        ("Writing the partition table", Step::Table(swap.map_or(0, |s| s.bytes))),
        ("Telling the kernel about it", run(&["sh", "-c", &format!("blockdev --rereadpt {d}; mdev -s; i=0; until [ -b {boot} ] && [ -b {root} ]{swap_wait}; do i=$((i+1)); [ $i -gt 50 ] && exit 1; sleep 0.2; mdev -s; done", d = a.disk)])),
        ("Making the boot file system (FAT32)", Step::Mkfs(Fs::Fat32, boot.clone(), BOOT_LABEL.into())),
        ("Making the system's file system (ext4)", Step::Mkfs(Fs::Ext4, root.clone(), ROOT_LABEL.into())),
    ];
    if let Some(sw) = &swap {
        s.push(("Making the swap (for hibernate)", Step::Mkswap(swap_dev.clone(), sw.uuid)));
    }
    s.extend([
        ("Mounting them", run(&["sh", "-c", &format!("mkdir -p {t} && mount -t ext4 {root} {t} && mkdir -p {t}/boot && mount -t vfat {boot} {t}/boot")])),
        ("Getting the package keys ready", Step::Dir("/etc/apk".into())),
        ("", run(&["cp", "-a", "/etc/apk/keys", &format!("{t}/etc/apk/")])),
        ("", Step::Write("/etc/apk/repositories".into(), format!("{CD_REPO}\n"))),
        ("", Step::Dir("/etc/mkinitfs".into())),
        // Written before the packages: linux-lts's trigger makes the initramfs with these settings.
        ("", Step::Write("/etc/mkinitfs/mkinitfs.conf".into(), mkinitfs_conf().into())),
        ("Installing the system from the CD", Step::Run(apk.iter().map(|x| x.to_string()).collect())),
        ("Copying Phai's own files and settings", Step::Copy(edition.copies())),
        // the look someone tried on the CD (แผงควบคุม › ปรับแต่ง writes the machine's /etc/phai/look there)
        // is not the new machine's: it starts in Phai's own, ป่าไผ่ (the owner's Dell, 2026-12-21: both
        // editions came up purple after royal was tried on the CDs)
        ("", run(&["rm", "-f", &format!("{t}/etc/phai/look")])),
        // nor are the programs opened, pinned and the theme worn while trying it (ลองใช้ก่อน): the CD's dock came
        // along with ติดตั้งไผ่ on it (2026-12-23). The language, the keyboard and the sizes chosen for the screen stay.
        ("", run(&["sh", "-c", &format!("f={t}/etc/phai/desktop.conf; [ ! -f \"$f\" ] || sed -i -e '/^dock *=/d' -e '/^installed *=/d' -e '/^theme *=/d' \"$f\"")])),
        // the Wi-Fi network joined in the installer, its password for root alone, so the new machine is on it from its first start
        ("", run(&["sh", "-c", &format!("cd /var/lib/iwd 2>/dev/null || exit 0; mkdir -p {t}/var/lib/iwd && chmod 700 {t}/var/lib/iwd; for f in *.psk *.open; do [ ! -f \"$f\" ] || install -m 600 \"$f\" {t}/var/lib/iwd/ || exit 1; done")])),
        // the role's name, which every program reads (VARIANT_ID): written, not copied from the CD
        ("", Step::Write("/etc/phai-release".into(), edition.release(version))),
    ]);
    // ร3 step 3: Phai's initramfs beside mkinitfs's, on both editions; a failure here leaves
    // OpenRC's entry the default (the step after extlinux.conf), so the install goes on
    // /proc mounted for it, as for grub (it reads its own program through /proc/self/exe); its
    // words kept in the installer's lines when it fails, not hidden (CLAUDE.md: whatever loads
    // shows what it is doing)
    s.push(("Making Phai's initramfs", run(&["sh", "-c", &format!("mount -t proc proc {t}/proc; chroot {t} /usr/local/bin/phai-initramfs build 2>&1 || echo 'phai-initramfs: not made; the recovery entry stays the default'; umount {t}/proc")])));
    if let Some(u) = &a.user {
        // after the copy: /etc/skel (Phai's look for programs) goes into the new home
        s.push(("Making the person's own account", run(&["chroot", t, "adduser", "-D", "-g", &u.full_name, "-s", "/bin/sh", &u.name])));
        // theirs alone (BusyBox makes it 0755); its seven folders come at the first login (phai-display)
        s.push(("", run(&["chroot", t, "chmod", "700", &format!("/home/{}", u.name)])));
        for g in USER_GROUPS {
            s.push(("", run(&["chroot", t, "addgroup", &u.name, g])));
        }
        if let Some(h) = &u.password {
            s.push(("", Step::Password(u.name.clone(), h.clone())));
        }
        // the second key set up in the installer: the phone, and the recovery codes' tags (phai-second)
        if let Some((secret, used)) = &u.phone {
            s.push(("", Step::Secret("/etc/phai/two-step".into(), phai_second::phone_line(&u.name, secret, *used))));
        }
        if let Some(k) = &u.spares {
            s.push(("", Step::Secret("/etc/phai/recovery".into(), phai_second::spare_line(&u.name, k))));
        }
        // the Desktop starts programs as this person (phai-display)
        s.push(("", Step::Write("/etc/phai/desktop-user".into(), format!("{}\n", u.name))));
    }
    // root logs in by no password: Alpine's /etc/shadow leaves root's field empty, which let anyone
    // at the keyboard in as root on a text console (Ctrl+Alt+F2) with no password (the owner,
    // 2026-12-21: "ติดตั้งเลย"). "*" matches no password (shadow(5)); a key given for root
    // (`ssh_key`) still works, as "*" is not "!" (locked)
    s.push(("", Step::Password("root".into(), ROOT_PASSWORD_FIELD.into())));
    s.extend([
        ("Naming the machine and setting its time zone", Step::Write("/etc/hostname".into(), format!("{}\n", a.hostname))),
        ("", Step::Write("/etc/hosts".into(), format!("127.0.0.1\t{h} localhost\n::1\t\tlocalhost\n", h = a.hostname))),
        ("", Step::Write("/etc/timezone".into(), format!("{}\n", a.timezone))),
        ("", run(&["ln", "-sf", &format!("/usr/share/zoneinfo/{}", a.timezone), &format!("{t}/etc/localtime")])),
        // the hardware clock as the CD's boot found it (phai-init: local where Windows was on a disk,
        // as it keeps it; the machine may still start Windows, or not yet have had the network to
        // set it right): kept for phai-init, and for Alpine's hwclock on the way back
        ("", run(&["sh", "-c", &format!("mkdir -p {t}/etc/phai {t}/etc/conf.d; if [ \"$(cat /run/phai-clock 2>/dev/null)\" = local ]; then echo local > {t}/etc/phai/clock; echo 'clock=\"local\"' > {t}/etc/conf.d/hwclock; else echo utc > {t}/etc/phai/clock; fi")])),
        ("Writing the file system table", Step::Write("/etc/fstab".into(), fstab(edition, sw))),
        ("Turning on the services", Step::Services),
    ]);
    s.extend(ssh);
    if arch == Arch::X86_64 {
        s.extend([
            ("Installing the BIOS boot loader (syslinux)", run(&["sh", "-c", &format!("{t}/sbin/extlinux --install {t}/boot")])),
            ("", Step::Write("/boot/extlinux.conf".into(), extlinux_conf(version, edition, sw))),
            // the default needs Phai's initramfs: when it was not made, OpenRC's entry is the default
            ("", run(&["sh", "-c", &format!("[ -s {t}/boot/initramfs-phai ] || sed -i 's/^DEFAULT phai-initramfs$/DEFAULT phai/' {t}/boot/extlinux.conf")])),
            ("", Step::MbrCode),
        ]);
    }
    let grub = format!("mount --bind /dev {t}/dev && mount -t proc proc {t}/proc && mount -t sysfs sys {t}/sys && chroot {t} grub-install --target={} --efi-directory=/boot --boot-directory=/boot --removable --no-nvram; r=$?; umount {t}/sys {t}/proc {t}/dev; exit $r", arch.grub_target());
    s.extend([
        (
            "Letting UEFI machines start the kernel straight from the disk",
            Step::UefiBoot { boot: boot.clone(), description: edition.name().to_string(), cmdline: crate::efi::cmdline(&uefi_initrds(arch), &format!("{}{}", kernel_args(edition), resume_arg(sw))), recovery: crate::efi::cmdline(&uefi_initrds(arch), &format!("{KERNEL_ARGS}{}", resume_arg(sw))), direct: arch == Arch::X86_64, fallback: grub, phai_init: true },
        ),
        ("", Step::Dir("/boot/grub".into())),
        ("", Step::Write("/boot/grub/grub.cfg".into(), grub_cfg(version, arch, edition, sw))),
        ("Marking the system as installed", Step::Write("/etc/phai/installed".into(), installed_file(version, &a.disk, when_unix))),
        ("Writing everything to the disk", run(&["sh", "-c", &format!("sync && umount {t}/boot && umount {t}")])),
    ]);
    s
}

#[cfg(test)]
mod progress_tests {
    use super::*;

    /// Every program a CD's build puts in /usr/local/bin is copied to the installed disk: the two
    /// lists are written by hand in two places, and เพลงไผ่ was on the CD but not on the disk
    /// (found on QEMU, 2026-12-12).
    #[test]
    fn every_program_on_the_cd_goes_to_the_disk() {
        for (edition, script) in [(Edition::Desktop, include_str!("../../../desktop/tools/iso-build.sh")), (Edition::Server, include_str!("../../../server/tools/iso-build.sh"))] {
            let line = script.lines().find(|l| l.starts_with("for p in ") && l.contains("phai-display")).expect("the CD's copy loop");
            let copies = edition.copies();
            for p in line.trim_start_matches("for p in ").trim_end_matches("; do").split_whitespace() {
                assert!(copies.iter().any(|c| c == &format!("/usr/local/bin/{p}")), "{}: {p} is on the CD but not copied to the disk", edition.name());
            }
        }
    }

    #[test]
    fn every_step_has_its_thai() {
        // every way the plan can go: both editions, both machines, a person and a key or neither
        let full = "disk = /dev/sda\nerase = yes\nssh_key = ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIabc root@x\nuser = somchai\n";
        for text in ["disk = /dev/sda\nerase = yes\n", full] {
            let a = crate::answers::parse(text).unwrap();
            for arch in [Arch::X86_64, Arch::Aarch64] {
                for edition in [Edition::Server, Edition::Desktop] {
                    // with a swap and without
                    for swap in [None, Some(Swap { bytes: 4 << 30, uuid: [1; 16] })] {
                        // each its part, the parts in order, every part met
                        let mut last = 1;
                        let mut met = [false; PARTS.len()];
                        for (name, _) in steps_with(arch, edition, &a, "0.1.0", &[], 1, swap) {
                            if !name.is_empty() {
                                assert!(thai(name).is_some(), "no Thai for {name:?}");
                                let p = part(name).unwrap_or_else(|| panic!("no part for {name:?}"));
                                assert!(p >= last && p <= PARTS.len(), "{name:?} in part {p} after part {last}");
                                last = p;
                                met[p - 1] = true;
                            }
                        }
                        assert!(met.iter().all(|m| *m), "a part with no step: {met:?}");
                    }
                }
            }
        }
        assert_eq!(thai("something new"), None);
        assert_eq!(part("something new"), None);
    }

    #[test]
    fn the_bar_goes_by_time_not_by_steps() {
        assert_eq!(apk_progress("123/456"), Some(123.0 / 456.0));
        assert_eq!(apk_progress(" 0/10 \n"), Some(0.0));
        // apk 3.0.11's own line, as the Server CD's apk wrote it
        assert_eq!(apk_progress("181586940/363173881 install"), Some(0.5));
        assert_eq!(apk_progress("12/10"), Some(1.0), "never past the end");
        for bad in ["", "5/0", "x/10", "10", "OK: 300 MiB in 120 packages", "1/2/3", "* creating /boot/initramfs-lts"] {
            assert_eq!(apk_progress(bad), None, "{bad}");
        }
        let a = crate::answers::parse("disk = /dev/sda\nerase = yes\n").unwrap();
        let names: Vec<&str> = steps_for(Arch::X86_64, Edition::Server, &a, "0.1.0", &[], 1).into_iter().map(|(n, _)| n).filter(|n| !n.is_empty()).collect();
        let w: Vec<u32> = names.iter().map(|n| weight(n)).collect();
        let k = names.iter().position(|n| *n == "Installing the system from the CD").unwrap() + 1;
        // apk's step is most of the bar, as most of the time (91 % measured), and moves within itself
        let (start, end) = (share(&w, k, 0.0), share(&w, k, 1.0));
        assert!(start < 0.1 && end > 0.85 && end - start > 0.75, "{start} {end}");
        // its triggers: on from where the bytes ended, slowing, never at the end before apk is
        assert_eq!(trigger_share(0.0), APK_BYTES_PART);
        let mut last = APK_BYTES_PART;
        for t in [1.0, 10.0, 30.0, 60.0, 600.0, 1e9] {
            let s = trigger_share(t);
            assert!(s >= last && s < 1.0, "{t}: {s}");
            last = s;
        }
        assert!(trigger_share(60.0) > 0.9, "the measured 60 s nearly all of it");
        assert!((share(&w, k, 0.5) - (start + end) / 2.0).abs() < 1e-6);
        // never back, never past 1, whatever is asked
        let mut last = 0.0;
        for k in 0..=names.len() + 2 {
            for i in 0..=4 {
                let s = share(&w, k, i as f32 / 4.0);
                assert!(s >= last - 1e-6 && s <= 1.0, "{k} {i}: {s} after {last}");
                last = s;
            }
        }
        assert_eq!(share(&w, names.len(), 1.0), 1.0);
        assert_eq!((share(&[], 3, 0.5), share(&w, 0, 1.0)), (0.0, 0.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answers::{self, Boot};

    #[test]
    fn partition_names() {
        assert_eq!(partition("/dev/sda", 1), "/dev/sda1");
        assert_eq!(partition("/dev/vdb", 2), "/dev/vdb2");
        assert_eq!(partition("/dev/nvme0n1", 1), "/dev/nvme0n1p1");
        assert_eq!(partition("/dev/mmcblk0", 2), "/dev/mmcblk0p2");
    }

    #[test]
    fn files_the_system_boots_by() {
        assert!(fstab(Edition::Server, None).contains("LABEL=phai-root\t/\text4"));
        assert!(fstab(Edition::Server, None).contains("LABEL=PHAI-BOOT\t/boot\tvfat"));
        let e = extlinux_conf("0.1.0", Edition::Server, None);
        assert!(e.contains("LINUX /vmlinuz-lts") && e.contains("APPEND root=LABEL=phai-root") && e.contains("Phai Server 0.1.0"));
        // three entries on the Server: phai-init with Phai's initramfs the default, OpenRC the way
        // back, phai-init with mkinitfs's initramfs; the Desktop keeps OpenRC alone
        assert!(e.contains("DEFAULT phai-initramfs\n") && e.contains("LABEL phai\n") && e.contains("(recovery)") && !e.contains("OpenRC") && e.contains("LABEL phai-init\n"));
        assert!(e.contains("INITRD /amd-ucode.img,/intel-ucode.img,/initramfs-phai\n  APPEND root=LABEL=phai-root"));
        // the Desktop the same, since its own 20 power cuts (docs/init.md 8)
        let d = extlinux_conf("0.1.0", Edition::Desktop, None);
        assert!(d.contains("DEFAULT phai-initramfs\n") && d.contains("Phai Desktop 0.1.0 (recovery)") && d.contains("/initramfs-phai\n"));
        let g = grub_cfg("0.1.0", Arch::X86_64, Edition::Server, None);
        assert!(g.contains("linux /vmlinuz-lts root=LABEL=phai-root") && g.contains("initrd /amd-ucode.img /intel-ucode.img /initramfs-lts"));
        let first = g.split("menuentry").nth(1).unwrap();
        assert!(first.contains(INIT_ARG) && first.contains("/initramfs-phai") && !first.contains("recovery"), "{g}");
        assert!(g.contains("if [ ! -s /initramfs-phai ]; then set default=1; fi"), "{g}");
        assert!(BOOT_LABEL.len() <= 11, "a FAT label holds 11 characters");
        assert_eq!(installed_file("0.1.0", "/dev/sda", 5), "version=0.1.0\ndisk=/dev/sda\ninstalled_unix=5\n");
    }

    /// Each edition installs the firmware its CD carries, no more and no less: the lists here and
    /// mkimg's `phai_firmware` read alike (the owner, 2026-12-09: "เพิ่มใน firmware เลย").
    #[test]
    fn the_firmware_is_what_the_cd_carries() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for (file, list) in [("server/iso/mkimg.phai-server.sh", role(Edition::Server).firmware), ("desktop/iso/mkimg.phai-desktop.sh", role(Edition::Desktop).firmware)] {
            let text = std::fs::read_to_string(root.join(file)).unwrap();
            let at = text.find("phai_firmware=\"").unwrap() + "phai_firmware=\"".len();
            let end = at + text[at..].find('"').unwrap();
            let mut cd: Vec<&str> = text[at..end].split_whitespace().collect();
            // alsa-ucm-conf goes on the Desktop's CD by its own line
            let mut ours: Vec<&str> = list.iter().copied().filter(|p| *p != "alsa-ucm-conf").collect();
            cd.sort_unstable();
            ours.sort_unstable();
            assert_eq!(cd, ours, "{file}");
        }
        let server = steps_for(Arch::X86_64, Edition::Server, &answers::parse("disk = /dev/sda\nerase = yes\n").unwrap(), "0.1.0", &[], 1);
        let apk = server.iter().find_map(|(_, x)| if let Step::Run(v) = x { v.join(" ").starts_with("apk add --root").then(|| v.join(" ")) } else { None }).unwrap();
        assert!(role(Edition::Server).firmware.iter().all(|f| apk.contains(f)) && !apk.contains("nvidia") && apk.contains("sof-firmware"), "{apk}");
        // the kernel's hardening (audit item 15) goes onto the disk, and is on the CD to be copied
        assert!(Edition::Server.copies().iter().any(|c| c == "/etc/sysctl.d/phai.conf"));
        assert!(root.join("server/iso/overlay/etc/sysctl.d/phai.conf").is_file());
    }

    /// Every program of Phai's a list names is built onto that edition's CD, and every package it names
    /// is on it: the installer skips a file the CD has not, so a missing one was seen only when a person
    /// pressed it (ฟอนต์ไผ่ and three more on the Server, 2026-12-19).
    #[test]
    fn the_cd_has_every_program_listed() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for e in [Edition::Server, Edition::Desktop] {
            let id = e.id();
            let build = std::fs::read_to_string(root.join(format!("{id}/tools/iso-build.sh"))).unwrap();
            // both read the family's, built from their own repositories
            assert!(build.contains("/tools/family.sh\""), "{id}");
            let family = std::fs::read_to_string(root.join("server/tools/family.sh")).unwrap();
            let built: Vec<&str> = build.lines().find_map(|l| l.strip_prefix("for p in phai ")).unwrap().split(';').next().unwrap().split_whitespace().collect();
            for p in e.copies().iter().filter_map(|c| own_program(c)) {
                // built apart from the rest, by its own lines
                let alone = build.contains(&format!("/usr/local/bin/{p}\"")) || family.contains(&format!("$overlay/usr/local/bin/{p}\""));
                assert!(p == "phai" || built.contains(&p) || alone, "{id}: {p} is listed and never put on the CD");
            }
            // and each one copied is built by the same script, not left there by the other edition's build
            // (phaid on the Desktop's, found by a clone's first build, 2026-12-23)
            let compiled = build.lines().find(|l| l.starts_with("cargo build ") && l.contains("$root/Cargo.toml")).unwrap();
            let named: Vec<&str> = compiled.split(" -p ").skip(1).map(|w| w.split_whitespace().next().unwrap_or("")).collect();
            for p in &built {
                assert!(compiled.contains(" --workspace") || named.contains(p), "{id}: {p} is copied and never compiled");
            }
            // what mkimage names (`apks=` and the lists in it) has each package of the role
            let cd = std::fs::read_to_string(root.join(format!("{id}/iso/mkimg.phai-{id}.sh"))).unwrap();
            let live = std::fs::read_to_string(root.join(format!("{id}/iso/genapkovl-phai-{id}.sh"))).unwrap();
            let named: Vec<&str> = cd.lines().chain(live.lines()).filter(|l| !l.trim_start().starts_with('#')).flat_map(|l| l.split(|c: char| c.is_whitespace() || c == '"')).collect();
            for p in role(e).apk {
                assert!(named.contains(&p), "{id}: the package {p} is listed and not on the CD");
            }
        }
        // what ตั้งค่าไผ่ opens is in every edition
        for p in ["phai-center", "phai-users", "phai-font-manager"] {
            assert!(COMMON_LIST.contains(&format!("/usr/local/bin/{p}\n")), "{p}");
        }
    }

    /// Each font folder the build puts on the CD goes to the disk too.
    #[test]
    fn the_cds_fonts_are_installed() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let build = std::fs::read_to_string(root.join("desktop/tools/iso-build.sh")).unwrap();
        let on_cd: Vec<&str> = build.lines().filter(|l| l.starts_with("cp -R ")).filter_map(|l| l.split("iso/overlay").nth(1)?.strip_suffix('"')).filter(|p| p.contains("/fonts/")).collect();
        assert!(on_cd.len() >= 3, "{on_cd:?}");
        let copies = Edition::Desktop.copies();
        for p in on_cd {
            assert!(copies.iter().any(|c| *c == p), "{p} is on the CD and not installed");
        }
    }

    /// Wi-Fi on both editions (the Server since the owner's word of 2026-12-19): the same service and
    /// settings, the packages on the CD, in its RAM and on the disk, the services turned on.
    #[test]
    fn both_editions_have_wifi() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap_or_else(|e| panic!("{p}: {e}"));
        let f = "etc/init.d/phai-wifi";
        assert_eq!(read(&format!("server/iso/overlay/{f}")), read(&format!("desktop/iso/overlay/{f}")), "{f}");
        // the same settings but one: the Server's card stays awake, the Desktop's saves its battery
        let set = |id: &str| -> Vec<String> {
            read(&format!("{id}/iso/overlay/etc/iwd/main.conf")).lines().filter(|l| !l.is_empty() && !l.starts_with('#')).map(String::from).collect()
        };
        let mut desktop = set("desktop");
        assert!(!desktop.iter().any(|l| l.starts_with("PowerSaveDisable")));
        desktop.push("PowerSaveDisable=*".into());
        assert_eq!(set("server"), desktop);
        for e in [Edition::Server, Edition::Desktop] {
            let (files, list, id) = (e.copies(), role(e), e.id());
            for f in ["/usr/local/bin/phai-wifi", "/etc/init.d/phai-wifi", "/etc/iwd/main.conf"] {
                assert!(files.iter().any(|c| c == f), "{id}: {f}");
            }
            let live = read(&format!("{id}/iso/genapkovl-phai-{id}.sh"));
            for p in ["iwd", "iwd-openrc", "dbus", "dbus-openrc"] {
                assert!(list.apk.contains(&p) && live.lines().any(|l| l == p), "{id}: {p}");
            }
            for s in ["dbus", "iwd", "phai-wifi", "phai-bluetooth"] {
                assert!(live.contains(&format!("rc_add {s} default")) && runlevels().contains(&(s, "default")), "{id}: {s}");
            }
            assert!(list.firmware.contains(&"linux-firmware-intel") && list.firmware.contains(&"linux-firmware-ath10k"), "{id}");
            assert!(read(&format!("{id}/tools/iso-build.sh")).contains(" phai-wifi "), "{id}: the program built onto the CD");
        }
    }

    /// ว3: the Server's PHP is what its CD carries (mkimg's `phai_php`), and every installed Server
    /// gets it; a Desktop none.
    /// Both CDs carry the card's drivers the installer puts on the disk, on x86_64 only.
    #[test]
    fn the_card_is_what_both_cds_carry() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for file in ["server/iso/mkimg.phai-server.sh", "desktop/iso/mkimg.phai-desktop.sh"] {
            let text = std::fs::read_to_string(root.join(file)).unwrap();
            let at = text.find("phai_card=\"").unwrap() + "phai_card=\"".len();
            let end = at + text[at..].find('"').unwrap();
            let mut cd: Vec<&str> = text[at..end].split_whitespace().collect();
            let mut ours = CARD_PACKAGES.to_vec();
            cd.sort_unstable();
            ours.sort_unstable();
            assert_eq!(cd, ours, "{file}");
            assert!(text.contains("apks=\"$apks $phai_card\""), "{file}");
        }
        let a = answers::parse("disk = /dev/sda\nerase = yes\n").unwrap();
        let apk_of = |arch, e| steps_for(arch, e, &a, "0.1.0", &[], 1).iter().find_map(|(_, x)| if let Step::Run(v) = x { v.join(" ").starts_with("apk add --root").then(|| v.join(" ")) } else { None }).unwrap();
        for e in [Edition::Server, Edition::Desktop] {
            let apk = apk_of(Arch::X86_64, e);
            assert!(CARD_PACKAGES.iter().all(|p| apk.split(' ').any(|w| w == *p)), "{apk}");
            assert!(!apk_of(Arch::Aarch64, e).contains("mesa-vulkan"));
        }
    }

    #[test]
    fn php_is_what_the_server_cd_carries() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let text = std::fs::read_to_string(root.join("server/iso/mkimg.phai-server.sh")).unwrap();
        let at = text.find("phai_php=\"").unwrap() + "phai_php=\"".len();
        let end = at + text[at..].find('"').unwrap();
        let mut cd: Vec<&str> = text[at..end].split_whitespace().collect();
        let mut ours: Vec<&str> = role(Edition::Server).apk.into_iter().filter(|p| p.starts_with("php85")).collect();
        cd.sort_unstable();
        ours.sort_unstable();
        assert_eq!(cd, ours);
        let a = answers::parse("disk = /dev/sda\nerase = yes\n").unwrap();
        let apk_of = |e| steps_for(Arch::X86_64, e, &a, "0.1.0", &[], 1).iter().find_map(|(_, x)| if let Step::Run(v) = x { v.join(" ").starts_with("apk add --root").then(|| v.join(" ")) } else { None }).unwrap();
        let server = apk_of(Edition::Server);
        assert!(role(Edition::Server).apk.iter().filter(|p| p.starts_with("php85")).all(|p| server.split(' ').any(|w| w == *p)), "{server}");
        assert!(!apk_of(Edition::Desktop).contains("php85"));
    }

    /// Firefox ESR and LibreOffice (docs/decisions.md 2026-12-23): installed with both editions, on both CDs.
    #[test]
    fn the_web_and_office_for_now() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let cd = |file: &str| {
            let text = std::fs::read_to_string(root.join(file)).unwrap();
            let at = text.find("phai_apps=\"").unwrap() + "phai_apps=\"".len();
            assert!(text.contains("apks=\"$apks $phai_apps\""), "{file}");
            let mut v: Vec<String> = text[at..at + text[at..].find('"').unwrap()].split_whitespace().map(String::from).collect();
            v.sort_unstable();
            v
        };
        let (desktop, server) = (role(Edition::Desktop), role(Edition::Server));
        assert!(cd("desktop/iso/mkimg.phai-desktop.sh").iter().all(|p| desktop.apk.contains(&p.as_str())) && desktop.apk.contains(&"firefox-esr") && desktop.apk.contains(&"libreoffice-writer"));
        assert!(cd("server/iso/mkimg.phai-server.sh").iter().all(|p| server.apk.contains(&p.as_str())) && server.apk.contains(&"firefox-esr") && server.apk.contains(&"libreoffice-writer"));
        assert!(server.choice.is_empty() && desktop.choice.is_empty());
        let a = answers::parse("disk = /dev/sda\nerase = yes\n").unwrap();
        let apk_of = |e| steps_for(Arch::X86_64, e, &a, "0.1.0", &[], 1).iter().find_map(|(_, x)| if let Step::Run(v) = x { v.join(" ").starts_with("apk add --root").then(|| v.join(" ")) } else { None }).unwrap();
        let person = apk_of(Edition::Desktop);
        assert!(person.contains(" firefox-esr") && person.contains(" libreoffice-writer "), "{person}");
        let server = apk_of(Edition::Server);
        assert!(server.contains(" firefox-esr ") && server.contains(" font-noto-thai") && server.contains(" libreoffice-writer "), "{server}");
    }

    #[test]
    fn ssh_only_with_a_key_and_the_stage_kept() {
        assert!(!linked("phai-ssh", false) && linked("phai-ssh", true), "no key: no SSH server on the disk");
        assert!(linked("phaid", false) && linked("phai-fw", false));
        assert_eq!(stage_of("NAME=\"Phai Desktop\"\nPHAI_STAGE=preview\n"), "preview");
        assert_eq!(stage_of("PHAI_STAGE=\"rc\"\n"), "rc");
        assert_eq!(stage_of("PHAI_STAGE=../x\n"), "", "only a known stage");
        assert_eq!(stage_of("VERSION_ID=1.0.0\n"), "");
        let r = Edition::Desktop.release_at("1.0.0", "preview");
        assert!(r.contains("VERSION_ID=1.0.0\n") && r.contains("VERSION=\"1.0.0 Preview\"\n") && r.contains("PRETTY_NAME=\"Phai Desktop 1.0.0 Preview\"\n") && r.contains("PHAI_STAGE=preview\n"), "{r}");
        let plain = Edition::Server.release_at("1.0.0", "");
        assert!(!plain.contains("PHAI_STAGE") && plain.contains("PRETTY_NAME=\"Phai Server 1.0.0\"\n"), "{plain}");
    }

    #[test]
    fn the_disk_needs_no_modloop_and_mounts_boot() {
        let r = runlevels();
        assert!(!r.iter().any(|(s, _)| *s == "modloop"), "modloop is the CD's");
        assert!(r.contains(&("localmount", "boot")) && r.contains(&("phaid", "default")) && r.contains(&("phai-ssh", "default")));
        assert!(!r.iter().any(|(s, _)| *s == "sshd"), "OpenSSH is the way back, not on");
    }

    #[test]
    fn the_steps_for_answers() {
        let a = answers::parse("disk = /dev/nvme0n1\nerase = yes\nhostname = office\nssh_key = ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIabc t\n").unwrap();
        assert_eq!(a.boot, Boot::Auto);
        let world = vec!["alpine-base".to_string(), "openssh".to_string(), "e2fsprogs".to_string()];
        let s = steps_for(Arch::X86_64, Edition::Server, &a, "0.1.0", &world, 1);
        let names: Vec<&str> = s.iter().map(|(n, _)| *n).filter(|n| !n.is_empty()).collect();
        assert_eq!(names.first(), Some(&"Letting go of anything on the disk"), "no tools to get: phai-fs makes the file systems");
        assert_eq!(names.last(), Some(&"Writing everything to the disk"));
        assert!(s.iter().any(|(_, x)| matches!(x, Step::Table(0))));
        let runs: Vec<String> = s.iter().filter_map(|(_, x)| if let Step::Run(v) = x { Some(v.join(" ")) } else { None }).collect();
        assert!(s.iter().any(|(_, x)| *x == Step::Mkfs(Fs::Fat32, "/dev/nvme0n1p1".into(), "PHAI-BOOT".into())), "{runs:?}");
        assert!(s.iter().any(|(_, x)| *x == Step::Mkfs(Fs::Ext4, "/dev/nvme0n1p2".into(), "phai-root".into())));
        assert!(!runs.iter().any(|r| r.contains("mkfs")), "no mkfs program: phai-fs makes them");
        assert!(s.iter().any(|(_, x)| matches!(x, Step::UefiBoot { direct: true, cmdline, .. } if cmdline.starts_with("initrd=\\amd-ucode.img "))));
        // phai-init's UEFI entries quiet, the way back with its words (seen in QEMU, 2026-12-08)
        assert!(s.iter().any(|(_, x)| matches!(x, Step::UefiBoot { cmdline, recovery, .. } if cmdline.contains("loglevel=0") && !recovery.contains("loglevel") && recovery.ends_with(KERNEL_ARGS))));
        assert!(!runs.iter().any(|r| r.contains("dosfstools") && !r.starts_with("apk add --root")), "the CD gets no file tools before installing");
        let apk = runs.iter().find(|r| r.starts_with("apk add --root")).unwrap();
        assert!(apk.contains("--no-network") && apk.contains("--repository /media/cdrom/apks") && apk.contains("alpine-base openssh e2fsprogs chrony") && apk.contains("linux-lts linux-firmware-none") && apk.contains("syslinux grub-efi") && apk.contains(" php85 ") && apk.contains(" nftables "), "{apk}");
        assert_eq!(apk.split_whitespace().filter(|w| *w == "e2fsprogs").count(), 1, "a package once");
        assert_eq!(apk.split_whitespace().filter(|w| *w == "e2fsprogs-extra").count(), 1, "resize2fs, for encrypting in place");
        assert!(s.iter().any(|(_, x)| *x == Step::Write("/etc/hostname".into(), "office\n".into())));
        assert!(s.iter().any(|(_, x)| matches!(x, Step::Write(p, k) if p == "/root/.ssh/authorized_keys" && k.starts_with("ssh-ed25519 "))));
        let no_key = steps_for(Arch::X86_64, Edition::Server, &answers::parse("disk = /dev/sda\nerase = yes\n").unwrap(), "0.1.0", &world, 1);
        assert!(!no_key.iter().any(|(_, x)| matches!(x, Step::Write(p, _) if p.contains(".ssh"))), "no key given: none written");
    }

    #[test]
    fn arm_boots_by_uefi_only() {
        let a = answers::parse("disk = /dev/mmcblk0
erase = yes
").unwrap();
        let s = steps_for(Arch::Aarch64, Edition::Server, &a, "0.1.0", &["alpine-base".to_string()], 1);
        let names: Vec<&str> = s.iter().map(|(n, _)| *n).collect();
        assert!(!names.iter().any(|n| n.contains("syslinux")) && !s.iter().any(|(_, x)| *x == Step::MbrCode), "no BIOS on ARM");
        let runs: Vec<String> = s.iter().filter_map(|(_, x)| if let Step::Run(v) = x { Some(v.join(" ")) } else { None }).collect();
        assert!(s.iter().any(|(_, x)| matches!(x, Step::UefiBoot { direct: false, fallback, .. } if fallback.contains("grub-install --target=arm64-efi"))));
        assert!(s.iter().any(|(_, x)| *x == Step::Mkfs(Fs::Fat32, "/dev/mmcblk0p1".into(), "PHAI-BOOT".into())), "an SD card or eMMC");
        let apk = runs.iter().find(|r| r.starts_with("apk add --root")).unwrap();
        assert!(!apk.contains("ucode") && !apk.contains("syslinux") && apk.contains("grub-efi"));
        assert!(grub_cfg("0.1.0", Arch::Aarch64, Edition::Server, None).contains("initrd /initramfs-lts
"));
        let x86 = steps_for(Arch::X86_64, Edition::Server, &a, "0.1.0", &[], 1);
        assert!(x86.iter().any(|(_, x)| *x == Step::MbrCode));
    }

    #[test]
    fn the_desktop_edition() {
        assert_eq!(Edition::from_release("NAME=\"Phai Desktop\"\nVARIANT_ID=desktop\n"), Edition::Desktop);
        assert_eq!(Edition::from_release("VARIANT_ID=server\n"), Edition::Server);
        assert_eq!(Edition::from_release(""), Edition::Server);
        let a = answers::parse("disk = /dev/sda\nerase = yes\nhostname = phai-desktop\n").unwrap();
        let s = steps_for(Arch::X86_64, Edition::Desktop, &a, "0.1.0", &["alpine-base".to_string(), "weston-clients".to_string()], 1);
        let copy = s.iter().find_map(|(_, x)| if let Step::Copy(v) = x { Some(v.clone()) } else { None }).unwrap();
        // the CD's look is left behind: the new machine starts in ป่าไผ่
        let at = |f: &dyn Fn(&Step) -> bool| s.iter().position(|(_, x)| f(x)).unwrap();
        let gone = at(&|x| matches!(x, Step::Run(v) if v.last().is_some_and(|p| p.ends_with("/etc/phai/look")) && v[0] == "rm"));
        let dock = at(&|x| matches!(x, Step::Run(v) if v.last().is_some_and(|p| p.contains("desktop.conf") && p.contains("installed *=") && p.contains("dock *="))));
        assert_eq!(dock, gone + 1, "nor the CD's dock, with the installer on it (2026-12-23)");
        assert!(gone > at(&|x| matches!(x, Step::Copy(_))), "after the copy");
        assert!(copy.contains(&"/usr/local/bin/phai-display".to_string()) && copy.contains(&"/etc/init.d/phai-display".to_string()));
        assert!(copy.contains(&"/usr/local/bin/phaid".to_string()) && copy.contains(&"/etc/init.d/phaid".to_string()), "phaid on both editions");
        let apk = s.iter().find_map(|(_, x)| if let Step::Run(v) = x { v.join(" ").starts_with("apk add --root").then(|| v.join(" ")) } else { None }).unwrap();
        assert!(apk.contains("weston-clients") && !apk.contains("bnx2"), "{apk}");
        assert!(role(Edition::Desktop).firmware.iter().all(|f| apk.contains(f)), "the Desktop's firmware: {apk}");
        assert!(extlinux_conf("0.1.0", Edition::Desktop, None).contains("MENU LABEL Phai Desktop 0.1.0"));
        assert!(grub_cfg("0.1.0", Arch::X86_64, Edition::Desktop, None).contains("menuentry \"Phai Desktop 0.1.0\""));
        assert!(runlevels().contains(&("phai-display", "default")));
        assert!(copy.contains(&"/etc/skel".to_string()), "Phai's look for the person's home");
        // the power button: phai-display decides while it runs (its own rule, not BusyBox's poweroff)
        assert!(copy.contains(&"/etc/acpi/PWRF/00000080".to_string()));
        assert!(Edition::Server.copies().iter().any(|c| c == "/etc/acpi/PWRF/00000080"));
        assert!(!s.iter().any(|(_, x)| matches!(x, Step::Password(u, _) if u != "root")), "no user given: no account");
        assert!(s.iter().any(|(_, x)| *x == Step::Password("root".into(), "*".into())), "root takes no password, even with no person given");
    }

    /// Root takes no password on an installed disk, on both editions, with or without a person and
    /// a key: Alpine's empty field let anyone at the keyboard in as root (2026-12-21). After the
    /// copy (which brings /etc/shadow), and the field is "*", not "!", so a key for root still works.
    #[test]
    fn root_takes_no_password() {
        for ed in [Edition::Server, Edition::Desktop] {
            for text in ["disk = /dev/sda\nerase = yes\n", "disk = /dev/sda\nerase = yes\nssh_key = ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIabc root@x\nuser = somchai\n"] {
                let a = answers::parse(text).unwrap();
                let s = steps_for(Arch::X86_64, ed, &a, "0.1.0", &["alpine-base".to_string()], 1);
                let at = |f: &dyn Fn(&Step) -> bool| s.iter().position(|(_, x)| f(x)).unwrap();
                let root = at(&|x| *x == Step::Password("root".into(), "*".into()));
                let copy = at(&|x| matches!(x, Step::Copy(_)));
                assert!(copy < root, "{ed:?}: root's field set after the files are in");
            }
        }
        let shadow = "root::20000:0:::::\nbin:!::0:::::\n";
        assert_eq!(shadow_with(shadow, "root", ROOT_PASSWORD_FIELD).unwrap(), "root:*:20000:0:::::\nbin:!::0:::::\n");
        assert_ne!(ROOT_PASSWORD_FIELD, "");
        assert!(!ROOT_PASSWORD_FIELD.starts_with('!'), "a key for root must still work");
    }

    /// The person's account: made after Phai's files are in (so /etc/skel is), in its groups,
    /// with the hash only, and named for phai-display.
    #[test]
    fn the_persons_account() {
        let h = "$6$saltstring$svn8UoSVapNtMuq1ukKS4tPQd8iKwSMHWjl/O817G3uBnIFNjnQJuesI68u4OTLiBFdcbYEdFCoEOfaS35inz1";
        let a = answers::parse(&format!("disk = /dev/sda\nerase = yes\nuser = rung\nfull_name = รุ่ง\npassword = {h}\n")).unwrap();
        let s = steps_for(Arch::X86_64, Edition::Desktop, &a, "0.1.0", &["alpine-base".to_string()], 1);
        let at = |f: &dyn Fn(&Step) -> bool| s.iter().position(|(_, x)| f(x)).unwrap();
        let copy = at(&|x| matches!(x, Step::Copy(_)));
        let add = at(&|x| matches!(x, Step::Run(v) if v.join(" ") == format!("chroot {TARGET} adduser -D -g รุ่ง -s /bin/sh rung")));
        let wheel = at(&|x| matches!(x, Step::Run(v) if v.join(" ") == format!("chroot {TARGET} addgroup rung wheel")));
        let pw = at(&|x| *x == Step::Password("rung".into(), h.into()));
        let named = at(&|x| *x == Step::Write("/etc/phai/desktop-user".into(), "rung\n".into()));
        // no second key given: none written; given: both files, root's alone
        assert!(!s.iter().any(|(_, x)| matches!(x, Step::Secret(..))));
        let mut two = a.clone();
        if let Some(u) = &mut two.user {
            (u.phone, u.spares) = (Some((vec![7; 20], 5)), Some(phai_second::spare::Spares { salt: [3; 16], tags: vec![vec![1; 32]] }));
        }
        let secrets: Vec<(String, String)> = steps_for(Arch::X86_64, Edition::Server, &two, "0.1.0", &[], 1).into_iter().filter_map(|(_, x)| if let Step::Secret(p, t) = x { Some((p, t)) } else { None }).collect();
        assert_eq!(secrets.iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>(), ["/etc/phai/two-step", "/etc/phai/recovery"]);
        assert!(secrets.iter().all(|(_, t)| t.starts_with("rung\t") && t.ends_with('\n')), "{secrets:?}");
        assert!(copy < add && add < wheel && wheel < pw && pw < named);
        let shadow = "root:*:20000:0:::::\nrung:!:20425:0:99999:7:::\nnobody:!::0:::::\n";
        assert_eq!(shadow_with(shadow, "rung", h).unwrap(), format!("root:*:20000:0:::::\nrung:{h}:20425:0:99999:7:::\nnobody:!::0:::::\n"));
        assert_eq!(shadow_with(shadow, "ru", h), None, "a name is matched whole");
    }
}

#[cfg(test)]
mod quiet_tests {
    use super::*;

    /// Both editions boot quietly into their boot screen; the way back keeps its words.
    #[test]
    fn both_editions_boot_quietly() {
        assert!(kernel_args(Edition::Desktop).ends_with("quiet loglevel=0 vt.global_cursor_default=0 console=tty2"));
        assert_eq!(kernel_args(Edition::Server), kernel_args(Edition::Desktop));
        assert!(Edition::Server.copies().iter().any(|f| f == "/usr/local/bin/phai-splash"), "the Server's boot screen on its disk");
        let x = extlinux_conf("0.1.0", Edition::Desktop, None);
        let quiet = x.lines().filter(|l| l.contains("APPEND") && l.contains("loglevel=0")).count();
        assert_eq!(quiet, 2, "phai-init's two entries: {x}");
        assert!(x.lines().any(|l| l.trim() == format!("APPEND {KERNEL_ARGS}")), "the way back keeps its words");
        assert!(x.contains("PROMPT 0"), "no menu shown");
        let g = grub_cfg("0.1.0", Arch::X86_64, Edition::Desktop, None);
        assert!(g.contains("set timeout_style=hidden\nset timeout=1\n") && g.contains("loglevel=0"), "{g}");
        let s = grub_cfg("0.1.0", Arch::X86_64, Edition::Server, None);
        assert!(s.contains("set timeout_style=hidden\nset timeout=1\n") && s.contains("loglevel=0"), "{s}");
        let x = extlinux_conf("0.1.0", Edition::Server, None);
        assert_eq!(x.lines().filter(|l| l.contains("APPEND") && l.contains("loglevel=0")).count(), 2, "{x}");
    }
}

#[cfg(test)]
mod swap_tests {
    use super::*;
    use crate::answers;

    const GIB: u64 = 1 << 30;

    /// The Desktop's swap: its memory rounded up to a whole GiB, 2 to 32 GiB; none on a disk too
    /// small for it, none on the Server.
    #[test]
    fn the_swap_is_the_memorys_size() {
        let disk = 20 * GIB; // the QEMU Desktop's disk
        // MemTotal of a 4 GiB machine is a little less (the kernel's own): 4 GiB
        assert_eq!(swap_size(Edition::Desktop, 4_027_588 * 1024, disk), Some(4 * GIB));
        assert_eq!(swap_size(Edition::Desktop, 4 * GIB, disk), Some(4 * GIB), "exactly 4: 4");
        assert_eq!(swap_size(Edition::Desktop, 4 * GIB + 1, 64 * GIB), Some(5 * GIB), "a byte over: up");
        assert_eq!(swap_size(Edition::Desktop, 6 * GIB - (300 << 20), 256 * GIB), Some(6 * GIB));
        assert_eq!(swap_size(Edition::Desktop, GIB, disk), Some(2 * GIB), "at least 2");
        assert_eq!(swap_size(Edition::Desktop, 512 << 20, disk), Some(2 * GIB));
        // 64 GB: 32 GiB at most (the kernel writes the used pages, compressed)
        assert_eq!(swap_size(Edition::Desktop, 64 * GIB, 512 * GIB), Some(32 * GIB));
        assert_eq!(swap_size(Edition::Desktop, 1024 * GIB, 4096 * GIB), Some(32 * GIB));
        // the disk too small: no swap (hibernate not offered), the install goes on
        assert_eq!(swap_size(Edition::Desktop, 8 * GIB, 16 * GIB), None, "the root would keep under 10 GiB");
        assert_eq!(swap_size(Edition::Desktop, 8 * GIB, 30 * GIB), None, "over a quarter of the disk");
        assert_eq!(swap_size(Edition::Desktop, 8 * GIB, 32 * GIB), Some(8 * GIB), "a quarter, the root keeps 23.7");
        assert_eq!(swap_size(Edition::Desktop, 4 * GIB, 8 * GIB), None);
        assert_eq!(swap_size(Edition::Desktop, 4 * GIB, crate::MIN_DISK_BYTES), None);
        assert_eq!(swap_size(Edition::Desktop, 4 * GIB, 0), None);
        assert_eq!(swap_size(Edition::Desktop, 64 * GIB, 100 * GIB), None, "32 GiB is over a quarter of 100");
        // the memory unknown: none, rather than a guess
        assert_eq!(swap_size(Edition::Desktop, 0, disk), None);
        // the Server keeps what it has
        assert_eq!(swap_size(Edition::Server, 4 * GIB, 500 * GIB), None);
        // what swap_size gives always fits the plan
        for (mem, d) in [(4 * GIB, 20 * GIB), (32 * GIB, 128 * GIB), (2 * GIB, 13 * GIB), (64 * GIB, 129 * GIB)] {
            if let Some(b) = swap_size(Edition::Desktop, mem, d) {
                let (_, p) = crate::plan_with_swap(d, b, || [9; 16]).unwrap();
                assert!((p[1].last_lba - p[1].first_lba + 1) * 512 >= ROOT_KEEP_GIB * GIB, "{mem} {d}");
            }
        }
    }

    #[test]
    fn memory_from_meminfo() {
        assert_eq!(mem_total("MemTotal:        4027588 kB\nMemFree:  100 kB\n"), Some(4_027_588 * 1024));
        assert_eq!(mem_total("MemFree: 1 kB\nMemTotal: 67108864 kB\n"), Some(64 * GIB));
        assert_eq!(mem_total(""), None);
        assert_eq!(mem_total("MemTotal: lots kB"), None);
        assert_eq!(mem_total("MemTotal: 5 MB"), None, "a unit it does not know");
        assert_eq!(mem_total("MemTotal: 99999999999999999999 kB"), None);
    }

    /// fstab, every boot entry and the steps, with a swap: the swap by its UUID in fstab, resume=
    /// on every line (the way back's too), the third partition made and waited for.
    #[test]
    fn a_desktop_install_with_a_swap() {
        let uuid = phai_initramfs::swap::uuid_v4([0x5a; 16]);
        let sw = Swap { bytes: 4 * GIB, uuid };
        let text = phai_initramfs::swap::uuid_text(&uuid);
        assert_eq!(text, "5a5a5a5a-5a5a-4a5a-9a5a-5a5a5a5a5a5a");
        let f = fstab(Edition::Desktop, Some(&sw));
        assert!(f.ends_with(&format!("UUID={text}\tnone\tswap\tsw\t0 0\n")), "{f}");
        assert_eq!(phai_init_swaps(&f), [format!("UUID={text}")]);
        assert!(!fstab(Edition::Desktop, None).contains("swap"));
        let resume = format!("resume=UUID={text}");
        let x = extlinux_conf("0.1.0", Edition::Desktop, Some(&sw));
        assert_eq!(x.lines().filter(|l| l.contains("APPEND")).count(), 3);
        assert!(x.lines().filter(|l| l.contains("APPEND")).all(|l| l.contains(&resume)), "{x}");
        assert!(x.contains(&format!("APPEND {KERNEL_ARGS} {resume}\n")), "the way back too: {x}");
        assert!(!extlinux_conf("0.1.0", Edition::Desktop, None).contains("resume="));
        assert!(grub_cfg("0.1.0", Arch::X86_64, Edition::Desktop, Some(&sw)).contains(&format!("loglevel=0 vt.global_cursor_default=0 console=tty2 {resume} {INIT_ARG}\n")));
        let a = answers::parse("disk = /dev/nvme0n1\nerase = yes\nuser = rung\n").unwrap();
        let s = steps_with(Arch::X86_64, Edition::Desktop, &a, "0.1.0", &[], 1, Some(sw));
        let at = |f: &dyn Fn(&Step) -> bool| s.iter().position(|(_, x)| f(x)).unwrap();
        let table = at(&|x| *x == Step::Table(4 * GIB));
        let wait = at(&|x| matches!(x, Step::Run(v) if v.join(" ").contains("[ -b /dev/nvme0n1p3 ]")));
        let ext4 = at(&|x| matches!(x, Step::Mkfs(Fs::Ext4, ..)));
        let mkswap = at(&|x| *x == Step::Mkswap("/dev/nvme0n1p3".into(), uuid));
        let mount = at(&|x| matches!(x, Step::Run(v) if v.join(" ").contains("mount -t ext4")));
        assert!(table < wait && wait < ext4 && ext4 < mkswap && mkswap < mount, "{table} {wait} {ext4} {mkswap} {mount}");
        assert_eq!(s[mkswap].0, "Making the swap (for hibernate)");
        assert!(s.iter().any(|(_, x)| matches!(x, Step::Write(p, t) if p == "/etc/fstab" && t.contains("swap"))));
        assert!(s.iter().any(|(_, x)| matches!(x, Step::UefiBoot { cmdline, recovery, .. } if cmdline.ends_with(&resume) && recovery.ends_with(&resume))));
        assert!(s.iter().any(|(_, x)| matches!(x, Step::Write(p, t) if p == "/boot/grub/grub.cfg" && t.contains(&resume))));
        // the old disk's swaps let go before the table is written over them
        let first = s.iter().find_map(|(n, x)| if let (true, Step::Run(v)) = (*n == "Letting go of anything on the disk", x) { Some(v.join(" ")) } else { None }).unwrap();
        assert!(first.contains("/proc/swaps") && first.contains("swapoff") && first.contains("^/dev/nvme0n1p?[0-9]+$"), "{first}");
        // without one: the table has no swap, nothing waits for a third partition, no resume
        let plain = steps_with(Arch::X86_64, Edition::Desktop, &a, "0.1.0", &[], 1, None);
        assert!(plain.iter().any(|(_, x)| *x == Step::Table(0)));
        assert!(!plain.iter().any(|(_, x)| matches!(x, Step::Mkswap(..)) || matches!(x, Step::Run(v) if v.join(" ").contains("p3")) || matches!(x, Step::Write(_, t) if t.contains("resume="))));
        assert_eq!(plain, steps_for(Arch::X86_64, Edition::Desktop, &a, "0.1.0", &[], 1));
        // the swap's step in the runlevels (phai-init's own; Alpine's script on the way back)
        assert!(runlevels().contains(&("swap", "boot")));
    }

    /// fstab's swap lines as phai-init reads them (its fstab_swaps, here by the same rule).
    fn phai_init_swaps(fstab: &str) -> Vec<String> {
        fstab.lines().filter(|l| !l.starts_with('#')).filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.len() >= 3 && f[2] == "swap").then(|| f[0].to_string())
        }).collect()
    }
}
