//! `phai-initramfs`: Phai's initramfs (ร3 step 3, docs/init.md).
//!
//!   phai-initramfs build [--kernel VERSION] [--out FILE] [--modules a,b] [--luks]
//!       the image for this machine's kernel: this program as /init, the drivers a root disk may
//!       need (phai_initramfs::ROOT_MODULES and what they need, from modules.dep), /dev/console;
//!       newc cpio, gzip (RD_GZIP); default /boot/initramfs-phai. With --luks (or when this
//!       machine boots from an encrypted root already) also dm-crypt's modules, the keyboards'
//!       and phai-splash for the password page (phai_initramfs::LUKS_MODULES)
//!   phai-initramfs list FILE        what an image holds
//!
//! Started by the kernel as /init (PID 1 in the initramfs): mounts /dev, /proc and /sys; loads the
//! modules in order (each .ko.gz unpacked by phai-gzip and given to init_module(2): this kernel
//! does not unpack modules itself); waits for the root disk the command line names (root=UUID= or
//! LABEL=, read from each disk's ext4 superblock, or root=/dev/...); mounts it; moves /dev, /proc and
//! /sys into it, frees its own files, makes the disk the root (mount MS_MOVE and chroot, as
//! switch_root does) and becomes the command line's init= (phai-init), else /sbin/init. When the
//! root cannot be found it says so on the console and waits: the boot menu's other entry is the
//! way back.
//!
//! An encrypted root (docs/disk-encryption.md ข3): when the line says `luks=UUID=...`, the LUKS2
//! disk is found among the block devices and unlocked before the root is looked for: the password
//! is asked on the screen by `phai-splash --unlock` (unlock.phf, Thai), else on the text console
//! (English: the console cannot draw Thai); a recovery key is taken in the same box. Wrong ones
//! wait longer each time (phai_initramfs::wait_after). The disk is then mapped by dm-crypt as
//! /dev/mapper/phai-root (phai-luks: no cryptsetup), where the root's ext4 is found as usual.
//! Hibernation is not resumed then (its swap is not encrypted: the image would be memory, keys
//! and all, in the clear).
//!
//! Hibernation (Documentation/power/swsusp.rst): when the line says `resume=` (UUID=, LABEL=,
//! /dev/... or MAJ:MIN) and not `noresume`, the swap is found (its header read, by UUID) once the
//! root's disk is found and before the root is mounted at all (a read-only ext4 mount may still
//! replay its journal); an image whose root was mounted since is set aside (swap::verdict); its offset
//! written to /sys/power/resume_offset when given, then its number to /sys/power/resume: with an
//! image the kernel restores the machine and this program never goes on; without one (or with an
//! image of another kernel, which the kernel refuses and discards) the write returns and the boot
//! goes on as usual. The number stays set, which is how phai-display knows hibernate can work.

fn main() {
    let args: Vec<String> = std::env::args().collect();
    #[cfg(unix)]
    if std::process::id() == 1 {
        boot::run();
    }
    let r = match args.get(1).map(String::as_str) {
        Some("build") => build(&args[2..]),
        Some("list") => list(args.get(2).map(String::as_str).unwrap_or("")),
        _ => Err("usage: phai-initramfs build [--kernel VERSION] [--out FILE] [--modules a,b] [--luks] | list FILE".into()),
    };
    if let Err(e) = r {
        eprintln!("phai-initramfs: {e}");
        std::process::exit(1);
    }
}

/// phai-splash on the system, copied into an image for an encrypted root.
const SPLASH: &str = "/usr/local/bin/phai-splash";

fn opt<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(String::as_str)
}

fn build(args: &[String]) -> Result<(), String> {
    // the kernel given; else the only one in /lib/modules (the installer runs this in a chroot,
    // where /proc is the CD's); else the running one
    let installed: Vec<String> = std::fs::read_dir("/lib/modules").map(|d| d.flatten().filter(|e| e.path().join("modules.dep").exists()).map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    let version = match (opt(args, "--kernel"), installed.as_slice()) {
        (Some(v), _) => v.to_string(),
        (None, [only]) => only.clone(),
        (None, _) => std::fs::read_to_string("/proc/sys/kernel/osrelease").map_err(|e| format!("the kernel's version: {e}"))?.trim().to_string(),
    };
    let out = opt(args, "--out").unwrap_or("/boot/initramfs-phai").to_string();
    let base = format!("/lib/modules/{version}");
    let dep = std::fs::read_to_string(format!("{base}/modules.dep")).map_err(|e| format!("{base}/modules.dep: {e}"))?;
    let mut wanted: Vec<String> = phai_initramfs::ROOT_MODULES.iter().map(|s| s.to_string()).collect();
    // an encrypted root (ข3): asked for, or this machine already boots from one (a kernel's
    // update makes the image again and must keep the lock's parts)
    let luks = args.iter().any(|a| a == "--luks")
        || std::fs::read_to_string("/proc/cmdline").is_ok_and(|c| phai_initramfs::parse_cmdline(&c).luks.is_some())
        || std::path::Path::new(&format!("/dev/mapper/{}", phai_initramfs::LUKS_NAME)).exists();
    if luks {
        wanted.extend(phai_initramfs::LUKS_MODULES.iter().map(|s| s.to_string()));
    }
    if let Some(more) = opt(args, "--modules") {
        wanted.extend(more.split(',').filter(|m| !m.is_empty()).map(str::to_string));
    }
    let names: Vec<&str> = wanted.iter().map(String::as_str).collect();
    let order = phai_initramfs::load_order(&dep, &names);

    let mut c = phai_initramfs::Cpio::new();
    for d in ["dev", "proc", "sys", "newroot", "lib", "lib/modules"] {
        c.dir(d);
    }
    c.char_dev("dev/console", 0o600, 5, 1);
    // this program, as the image's /init: through /proc/self/exe, else where it was started from,
    // else where Phai puts it (the installer's chroot has no /proc: an install in QEMU on
    // 2026-12-05 made no initramfs-phai, and the disk booted its recovery entry)
    let me = std::env::current_exe()
        .and_then(std::fs::read)
        .or_else(|_| std::env::args().next().filter(|a| a.starts_with('/')).map(std::fs::read).unwrap_or_else(|| Err(std::io::ErrorKind::NotFound.into())))
        .or_else(|_| std::fs::read("/usr/local/bin/phai-initramfs"))
        .map_err(|e| format!("this program: {e}"))?;
    c.file("init", 0o755, &me);
    if luks {
        // the password page (phai-splash --unlock) and the screen's scale the person chose
        let splash = std::fs::read(SPLASH).map_err(|e| format!("{SPLASH}: {e} (the page that asks for the disk's password)"))?;
        c.dir("bin");
        c.file("bin/phai-splash", 0o755, &splash);
        c.dir("etc");
        if let Ok(conf) = std::fs::read("/etc/phai/desktop.conf") {
            c.dir("etc/phai");
            c.file("etc/phai/desktop.conf", 0o644, &conf);
        }
    }
    if luks && in_place_going_on() {
        room_tools(&mut c)?;
    }
    let mut dirs: Vec<String> = Vec::new();
    let mut bytes = 0usize;
    // the modules unpacked here, once: at boot the kernel unpacks the whole image with its own
    // inflate, faster than each module one by one (3.1 s for 48 on the VM, 2026-12-05)
    let mut kept: Vec<String> = Vec::new();
    for p in &order {
        let plain = p.strip_suffix(".gz").unwrap_or(p).to_string();
        let full = format!("lib/modules/{version}/{plain}");
        // every folder above it, once
        let mut d = String::new();
        for part in full.split('/').take(full.split('/').count() - 1) {
            d = if d.is_empty() { part.to_string() } else { format!("{d}/{part}") };
            if !dirs.contains(&d) && d != "lib" && d != "lib/modules" {
                dirs.push(d.clone());
                c.dir(&d);
            }
        }
        let src = format!("/lib/modules/{version}/{p}");
        let data = std::fs::read(&src).map_err(|e| format!("{src}: {e}"))?;
        let data = if p.ends_with(".gz") { phai_gzip::gunzip(&data, 64 << 20).map_err(|e| format!("{src}: {e:?}"))? } else { data };
        bytes += data.len();
        c.file(&full, 0o644, &data);
        kept.push(plain);
    }
    c.file("modules.order", 0o644, format!("{version}\n{}\n", kept.join("\n")).as_bytes());
    let archive = c.finish();
    let gz = phai_gzip::gzip(&archive);
    // whole or not at all, and on the disk before this says so (the boot partition is vfat: a
    // power cut after an unsynced rename kept the old image, 2026-12-16)
    write_whole(&out, &gz).map_err(|e| format!("{out}: {e}"))?;
    println!("{out}: kernel {version}, {} modules ({} KiB), cpio {} KiB, gzip {} KiB{}", order.len(), bytes / 1024, archive.len() / 1024, gz.len() / 1024, if luks { ", with the disk's lock" } else { "" });
    Ok(())
}

#[cfg(target_os = "linux")]
fn write_whole(path: &str, bytes: &[u8]) -> std::io::Result<()> {
    phai_luks::encrypt::linux::write_whole(path, bytes)
}

#[cfg(not(target_os = "linux"))]
fn write_whole(path: &str, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = format!("{path}.new");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

/// An encryption in place has been started on this machine (its journal on the boot partition):
/// the boot may have to make room, with the file system's tools.
fn in_place_going_on() -> bool {
    phai_luks::encrypt::JOURNAL.iter().any(|f| std::path::Path::new(&format!("/boot/{f}")).exists())
}

/// e2fsck and resize2fs put in the image where they are on the system, with the interpreter and
/// libraries each needs (read from their ELF headers, then theirs), links kept as links.
fn room_tools(c: &mut phai_initramfs::Cpio) -> Result<(), String> {
    let mut todo: Vec<String> = phai_initramfs::ROOM_TOOLS.iter().map(|s| s.to_string()).collect();
    let mut done: Vec<String> = Vec::new();
    // made by build already (etc/phai only with desktop.conf: no tool lives there)
    let mut made: Vec<String> = ["lib", "bin", "etc"].iter().map(|s| s.to_string()).collect();
    let mut size = 0usize;
    while let Some(path) = todo.pop() {
        if done.contains(&path) || done.len() > 64 {
            continue;
        }
        done.push(path.clone());
        let rel = path.trim_start_matches('/').to_string();
        let mut d = String::new();
        for part in rel.split('/').take(rel.split('/').count() - 1) {
            d = if d.is_empty() { part.to_string() } else { format!("{d}/{part}") };
            if !made.contains(&d) {
                made.push(d.clone());
                c.dir(&d);
            }
        }
        if let Ok(target) = std::fs::read_link(&path) {
            let t = target.to_string_lossy().into_owned();
            let abs = if t.starts_with('/') { t.clone() } else { format!("{}/{t}", std::path::Path::new(&path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()) };
            c.symlink(&rel, &t);
            todo.push(abs);
            continue;
        }
        let data = match std::fs::read(&path) {
            Ok(d) => d,
            // a tool this system lacks: the file system fits already (phai-luks encrypt-start
            // checked), or the boot says it cannot make room and calls the work off
            Err(e) if phai_initramfs::ROOM_TOOLS.contains(&path.as_str()) => {
                println!("{path}: {e}, not put in the image");
                continue;
            }
            Err(e) => return Err(format!("{path}: {e} (needed by e2fsck or resize2fs)")),
        };
        let (interp, needed) = phai_initramfs::elf_needs(&data).ok_or_else(|| format!("{path}: not a program this can read"))?;
        todo.extend(interp);
        for n in needed {
            let found = ["/lib", "/usr/lib"].iter().map(|d| format!("{d}/{n}")).find(|p| std::path::Path::new(p).exists()).ok_or_else(|| format!("{path} needs {n}, not in /lib or /usr/lib"))?;
            todo.push(found);
        }
        size += data.len();
        c.file(&rel, 0o755, &data);
    }
    // e2fsprogs asks /etc/mtab what is mounted
    c.symlink("etc/mtab", "/proc/mounts");
    println!("with e2fsck and resize2fs for the encryption in place ({} files, {} KiB)", done.len(), size / 1024);
    Ok(())
}

fn list(file: &str) -> Result<(), String> {
    let b = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    let cpio = if b.starts_with(&[0x1f, 0x8b]) { phai_gzip::gunzip(&b, 256 << 20).map_err(|e| format!("{file}: {e:?}"))? } else { b };
    for (name, mode, data, maj, min) in phai_initramfs::read_cpio(&cpio)? {
        println!("{:06o} {:>9} {name}{}", mode, data.len(), if maj + min > 0 { format!(" ({maj},{min})") } else { String::new() });
    }
    Ok(())
}

#[cfg(unix)]
mod boot {
    use phai_initramfs::{ext4_label, ext4_uuid, parse_cmdline, swap, Cmdline, Luks, Root};
    use std::ffi::CString;
    use std::io::{Read, Write};
    use std::os::raw::{c_char, c_int, c_long, c_ulong, c_void};
    use std::time::{Duration, Instant};

    extern "C" {
        fn ioctl(fd: c_int, req: c_ulong, ...) -> c_int;
        fn mount(source: *const c_char, target: *const c_char, fstype: *const c_char, flags: c_ulong, data: *const c_void) -> c_int;
        fn chroot(path: *const c_char) -> c_int;
        fn syscall(n: c_long, ...) -> c_long;
    }

    #[cfg(target_arch = "x86_64")]
    const SYS_INIT_MODULE: c_long = 175;
    #[cfg(target_arch = "aarch64")]
    const SYS_INIT_MODULE: c_long = 105;
    const MS_RDONLY: c_ulong = 1;
    const MS_NOSUID: c_ulong = 2;
    const MS_NOEXEC: c_ulong = 8;
    const MS_MOVE: c_ulong = 8192;
    const EEXIST: i32 = 17;

    fn say(s: &str) {
        let line = format!("phai-initramfs: {s}\n");
        if let Ok(mut k) = std::fs::OpenOptions::new().write(true).open("/dev/kmsg") {
            let _ = k.write_all(line.as_bytes());
        } else {
            let _ = std::io::stderr().write_all(line.as_bytes());
        }
    }

    fn c(s: &str) -> CString {
        CString::new(s).unwrap_or_default()
    }

    fn mnt(src: &str, dst: &str, fstype: &str, flags: c_ulong) -> std::io::Result<()> {
        let (s, d, t) = (c(src), c(dst), c(fstype));
        // SAFETY: NUL-terminated strings that live through the call
        let rc = unsafe { mount(s.as_ptr(), d.as_ptr(), if fstype.is_empty() { std::ptr::null() } else { t.as_ptr() }, flags, std::ptr::null()) };
        if rc == 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    }

    /// The boot's end when something is missing: said plainly, then nothing (the boot menu's
    /// other entry is the way back).
    fn stuck(why: &str) -> ! {
        say(why);
        let msg = format!("\nphai-initramfs: {why}\nphai-initramfs: this boot entry cannot go on. Restart the machine, hold Shift and choose (recovery).\n");
        if let Ok(mut con) = std::fs::OpenOptions::new().write(true).open("/dev/console") {
            let _ = con.write_all(msg.as_bytes());
        }
        // the quiet boot sends the console to tty2 (console=tty2): said on tty1 too, the screen
        // people see, wiped first and the cursor shown (the owner: "ถ้าโหลดไม่ผ่าน แล้วทำยังไง?")
        if let Ok(mut tty) = std::fs::OpenOptions::new().write(true).open("/dev/tty1") {
            let _ = tty.write_all(b"\x1b[2J\x1b[H\x1b[?25h");
            let _ = tty.write_all(msg.as_bytes());
        }
        loop {
            std::thread::sleep(Duration::from_secs(3600));
        }
    }

    fn load_modules() {
        let Ok(list) = std::fs::read_to_string("/modules.order") else { return };
        let mut lines = list.lines();
        let version = lines.next().unwrap_or("").to_string();
        let (mut ok, mut failed) = (0, 0);
        let t0 = Instant::now();
        for p in lines.filter(|l| !l.is_empty()) {
            let path = format!("/lib/modules/{version}/{p}");
            let Ok(b) = std::fs::read(&path) else { continue };
            let image = if p.ends_with(".gz") {
                match phai_gzip::gunzip(&b, 64 << 20) {
                    Ok(i) => i,
                    Err(e) => {
                        say(&format!("{p}: {e:?}"));
                        failed += 1;
                        continue;
                    }
                }
            } else {
                b
            };
            let params = c("");
            let t = Instant::now();
            // SAFETY: init_module(2) with the module's bytes and an empty parameter string
            let rc = unsafe { syscall(SYS_INIT_MODULE, image.as_ptr() as c_long, image.len() as c_long, params.as_ptr() as c_long) };
            if t.elapsed() > Duration::from_millis(100) {
                say(&format!("{p}: {} ms", t.elapsed().as_millis()));
            }
            if rc == 0 || std::io::Error::last_os_error().raw_os_error() == Some(EEXIST) {
                ok += 1;
            } else {
                // a driver for hardware that is not here may refuse; the rest go on
                say(&format!("{p}: {}", std::io::Error::last_os_error()));
                failed += 1;
            }
        }
        say(&format!("{ok} modules loaded, {failed} not, in {} ms", t0.elapsed().as_millis()));
    }

    /// The root disk's device, waited for (disks appear as their drivers find them).
    fn find_root(root: &Root) -> Option<String> {
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(20) {
            match root {
                Root::Path(p) if std::path::Path::new(p).exists() => return Some(p.clone()),
                Root::Path(_) => {}
                Root::Uuid(_) | Root::Label(_) => {
                    if let Ok(rd) = std::fs::read_dir("/sys/class/block") {
                        for e in rd.flatten() {
                            let dev = format!("/dev/{}", e.file_name().to_string_lossy());
                            let mut head = vec![0u8; 2048];
                            if std::fs::File::open(&dev).and_then(|mut f| f.read_exact(&mut head)).is_err() {
                                continue;
                            }
                            let found = match root {
                                Root::Uuid(u) => ext4_uuid(&head) == Some(*u),
                                Root::Label(l) => ext4_label(&head).as_deref() == Some(l.as_str()),
                                Root::Path(_) => false,
                            };
                            if found {
                                return Some(dev);
                            }
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        None
    }

    /// Where the boot partition is mounted while the boot looks for an encryption in place.
    const ESP: &str = "/esp";

    /// What the line's `luks=` names, as it was found.
    enum Found {
        /// A LUKS2 disk with its header in front (ข3).
        Raw(String),
        /// A disk being encrypted or decrypted in place (ข4): its journal on the boot partition
        /// (mounted at [`ESP`]) and the partition it names.
        InPlace(phai_luks::encrypt::Journal, String),
    }

    /// The LUKS2 disk the line names, waited for as the root is. A journal for it on a boot
    /// partition comes first (the header in front may be half gone, or not there yet).
    fn find_luks(spec: &Luks, notes: &mut Vec<String>) -> Option<Found> {
        use phai_luks::encrypt::linux;
        let t0 = Instant::now();
        let mut looked: Vec<String> = Vec::new();
        let mut journal: Option<phai_luks::encrypt::Journal> = None;
        let _ = std::fs::create_dir(ESP);
        while t0.elapsed() < Duration::from_secs(20) {
            match spec {
                Luks::Path(p) if std::path::Path::new(p).exists() => return Some(Found::Raw(p.clone())),
                Luks::Path(_) => {}
                Luks::Uuid(u) => {
                    let mut names: Vec<String> = std::fs::read_dir("/sys/class/block").map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
                    names.sort();
                    // the boot partitions first, each once
                    for n in &names {
                        if journal.is_some() || looked.contains(n) {
                            continue;
                        }
                        let dev = format!("/dev/{n}");
                        let mut head = vec![0u8; 512];
                        if std::fs::File::open(&dev).and_then(|mut f| f.read_exact(&mut head)).is_err() {
                            continue;
                        }
                        looked.push(n.clone());
                        if !phai_initramfs::is_fat(&head) {
                            continue;
                        }
                        if let Err(e) = mnt(&dev, ESP, "vfat", MS_NOSUID | MS_NOEXEC) {
                            notes.push(format!("{n}: FAT, not mounted ({e})"));
                            continue;
                        }
                        match linux::read_journal(ESP) {
                            Some(j) if j.luks_uuid.eq_ignore_ascii_case(u) => {
                                say(&format!("{dev} holds the journal of an encryption in place ({:.1} % done)", j.done() * 100.0));
                                notes.push(format!("{n}: the journal, for partition {}", j.partuuid));
                                journal = Some(j);
                            }
                            Some(_) => {
                                notes.push(format!("{n}: a journal for another disk"));
                                umount(ESP);
                            }
                            None => {
                                notes.push(format!("{n}: FAT, no journal"));
                                umount(ESP);
                            }
                        }
                    }
                    if let Some(j) = &journal {
                        if let Some(part) = linux::find_partition(&j.partuuid) {
                            return Some(Found::InPlace(j.clone(), part));
                        }
                    } else {
                        for n in &names {
                            let dev = format!("/dev/{n}");
                            let Ok(mut f) = std::fs::File::open(&dev) else { continue };
                            if phai_luks::header::Header::read(&mut f).is_ok_and(|h| h.uuid.eq_ignore_ascii_case(u)) {
                                return Some(Found::Raw(dev));
                            }
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        None
    }

    fn umount(path: &str) {
        extern "C" {
            fn umount2(target: *const c_char, flags: c_int) -> c_int;
        }
        let p = c(path);
        // SAFETY: a NUL-terminated path
        unsafe { umount2(p.as_ptr(), 0) };
    }

    /// Where a person reads and types when there is no screen to draw on: tty1, the screen
    /// people see (the quiet boot sends /dev/console to tty2).
    fn console() -> Option<std::fs::File> {
        ["/dev/tty1", "/dev/console"].iter().find_map(|p| std::fs::OpenOptions::new().read(true).write(true).open(p).ok())
    }

    /// The password asked on the text console, typed unseen (termios ECHO off, put back after).
    /// English: the console cannot draw Thai, and types English letters only.
    fn ask_console(con: &mut std::fs::File, first: bool) -> Option<Vec<u8>> {
        use std::os::fd::AsRawFd;
        const TCGETS: c_ulong = 0x5401;
        const TCSETS: c_ulong = 0x5402;
        const ECHO: u32 = 0o10;
        if first {
            let _ = con.write_all(b"\x1b[2J\x1b[H\x1b[?25h\nThis disk is encrypted. Type its password or its recovery key.\n(This screen types English letters only: a Thai password needs the graphical page.)\n");
        }
        let _ = con.write_all(b"\nPassword: ");
        let fd = con.as_raw_fd();
        // struct termios as the kernel lays it out (asm-generic/termbits.h): c_lflag at 12
        let mut t = [0u8; 64];
        // SAFETY: TCGETS fills at most the kernel's struct termios (36 bytes) into 64
        let got = unsafe { ioctl(fd, TCGETS, t.as_mut_ptr()) } == 0;
        if got {
            let mut quiet = t;
            let lflag = u32::from_ne_bytes(quiet[12..16].try_into().unwrap_or_default()) & !ECHO;
            quiet[12..16].copy_from_slice(&lflag.to_ne_bytes());
            // SAFETY: TCSETS reads the same struct back
            unsafe { ioctl(fd, TCSETS, quiet.as_ptr()) };
        }
        let mut line = Vec::with_capacity(4096);
        let mut b = [0u8; 1];
        let ok = loop {
            match con.read(&mut b) {
                Ok(1) if b[0] == b'\n' || b[0] == b'\r' => break true,
                Ok(1) if line.len() < 4096 => line.push(b[0]),
                Ok(1) => {}
                _ => break false,
            }
        };
        std::hint::black_box(b.fill(0));
        if got {
            // SAFETY: as above, the terminal's own settings put back
            unsafe { ioctl(fd, TCSETS, t.as_ptr()) };
        }
        let _ = con.write_all(b"\n");
        if ok {
            Some(line)
        } else {
            line.fill(0);
            None
        }
    }

    /// The page on the screen: phai-splash --unlock with pipes both ways; None when it cannot
    /// start (no screen: it ends at once, its stdout then closed).
    struct Page {
        child: std::process::Child,
        out: std::io::BufReader<std::process::ChildStdout>,
        tell: std::process::ChildStdin,
    }

    fn page(label: &str, bytes: u64, changed: bool) -> Option<Page> {
        use std::process::{Command, Stdio};
        let mut child = Command::new("/bin/phai-splash").args(["--unlock", label, &bytes.to_string(), if changed { "changed" } else { "" }]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).env_clear().spawn().map_err(|e| say(&format!("the password page: {e}; asking on the console"))).ok()?;
        let out = std::io::BufReader::new(child.stdout.take()?);
        let tell = child.stdin.take()?;
        Some(Page { child, out, tell })
    }

    /// The page told something (`prepare`), if it is there.
    fn tell(ui: &mut Option<Page>, what: &str) {
        if let Some(p) = ui.as_mut() {
            let _ = p.tell.write_all(format!("{what}\n").as_bytes());
        }
    }

    /// The page told the disk is open, and gone.
    fn close(ui: Option<Page>) {
        if let Some(mut p) = ui {
            let _ = p.tell.write_all(b"ok\n");
            drop(p.tell);
            let _ = p.child.wait();
        }
    }

    /// The root's LUKS2 disk unlocked and mapped as /dev/mapper/phai-root (ข3; ข4 while it is
    /// encrypted or decrypted in place), or the boot stops saying why. The device the root is
    /// mounted from: phai-root, or the plain partition when making room for an encryption failed.
    fn unlock(spec: &Luks, root: Option<&Root>) -> String {
        let mapped = format!("/dev/mapper/{}", phai_initramfs::LUKS_NAME);
        let t0 = Instant::now();
        let mut notes = Vec::new();
        let Some(found) = find_luks(spec, &mut notes) else {
            let why = format!("the encrypted disk ({spec:?}) did not appear in 20 s{}{}", if notes.is_empty() { "" } else { "; looked at " }, notes.join("; "));
            // an encryption whose start was cut short (luks= written, its journal and header not):
            // nothing is encrypted, the plain root the line names boots, and the system takes
            // luks= back (phai-luks encrypt-run)
            if let Some(dev) = root.and_then(|r| find_root(r)) {
                say(&format!("{why}; {dev} is a plain ext4 root, booting it"));
                return dev;
            }
            stuck(&why)
        };
        match found {
            Found::Raw(dev) => {
                // read-write, for the TPM's keyslot to be written (ข6); read-only where it cannot be
                let mut f = std::fs::OpenOptions::new().read(true).write(true).open(&dev).or_else(|_| std::fs::File::open(&dev)).unwrap_or_else(|e| stuck(&format!("{dev}: {e}")));
                let mut l = phai_luks::Luks::read(&mut f).unwrap_or_else(|e| stuck(&format!("{dev}: not a disk Phai can open: {e}")));
                if let Some(r) = l.meta.unknown_requirements().first() {
                    stuck(&format!("{dev} needs what this Phai does not know ({r}): start a newer Phai"));
                }
                if !l.meta.config.requirements.is_empty() {
                    stuck(&format!("{dev} is being encrypted in place, and its journal is not on any boot partition"));
                }
                let bytes = phai_luks::Disk::size(&mut f).unwrap_or(0);
                // the TPM first (ข6): no page at all when it gives the key back
                let mut tpm = tpm_open();
                let mut from_tpm = None;
                let mut changed = false;
                if let Some(t) = tpm.as_mut().filter(|_| !phai_luks::tpm::tokens(&l).is_empty()) {
                    let t1 = Instant::now();
                    match phai_luks::tpm::unlock(&l, &mut f, t, &phai_luks::luks::Limits::for_this_machine()) {
                        Ok((slot, key)) => {
                            say(&format!("keyslot {slot} opened by the TPM in {} ms", t1.elapsed().as_millis()));
                            from_tpm = Some(key);
                        }
                        Err(e) => {
                            // it holds the key and would not give it: the page says the boot changed
                            say(&format!("the TPM did not open {dev} ({e}); asking for the password"));
                            changed = true;
                        }
                    }
                }
                let by_tpm = from_tpm.is_some();
                let (key, ui) = match from_tpm {
                    Some(k) => (k, None),
                    None => ask(&l, &mut f, &dev, bytes, changed),
                };
                if let Err(e) = phai_luks::luks::activate(&l, &mut f, &dev, phai_initramfs::LUKS_NAME, &key, false) {
                    stuck(&format!("mapping {dev} as {mapped}: {e}"));
                }
                if let Some(t) = tpm.as_mut() {
                    // opened by a password or a recovery key on a machine with a TPM: the key is
                    // sealed to this boot, so the next one opens by itself (the old seal removed)
                    if !by_tpm {
                        let t1 = Instant::now();
                        match phai_luks::tpm::enroll(&mut l, &mut f, &key, t) {
                            Ok(slot) => say(&format!("sealed to this machine's TPM as keyslot {slot} in {} ms; the next boot opens by itself", t1.elapsed().as_millis())),
                            Err(e) => say(&format!("not sealed to the TPM: {e}")),
                        }
                    }
                    // nothing later in this boot can unseal it again
                    if let Err(e) = phai_luks::tpm::close(t) {
                        say(&format!("PCR {} not extended: {e}", phai_luks::tpm::OPENED_PCR));
                    }
                }
                drop(tpm);
                drop(key);
                close(ui);
                say(&format!("{dev} unlocked as {mapped} after {} s", t0.elapsed().as_secs()));
                mapped
            }
            Found::InPlace(j, part) => {
                let r = in_place(j, &part, &mapped);
                umount(ESP);
                say(&format!("{part} unlocked after {} s", t0.elapsed().as_secs()));
                r
            }
        }
    }

    /// A disk being encrypted or decrypted in place (ข4): the header file on the boot partition
    /// asks the password; while encrypting has not begun the file system is made smaller here
    /// (it is not mounted anywhere yet); then phai-root is mapped half plain, half encrypted, at
    /// the journal's boundary, and the system carries the work on (phai-luks encrypt-run).
    fn in_place(j: phai_luks::encrypt::Journal, part: &str, mapped: &str) -> String {
        use phai_luks::encrypt::{self, linux, Direction, Stage, HEADER_FILE, SHIFT};
        let file = format!("{ESP}/{HEADER_FILE}");
        let header = std::fs::read(&file).map_err(|e| e.to_string()).and_then(|b| {
            let l = encrypt::check_header_file(&b, &j.luks_uuid).map_err(|e| e.to_string())?;
            let layout = encrypt::layout(&l).map_err(|e| e.to_string())?;
            Ok((b, l, layout))
        });
        let (bytes, l, (cipher, sector)) = match header {
            Ok(h) => h,
            // nothing has moved yet: the work is called off and the plain disk boots
            Err(e) if j.stage == Stage::Shrink && j.direction == Direction::Encrypt => {
                give_up(&format!("{file}: {e}"));
                return part.to_string();
            }
            Err(e) => stuck(&format!("{file}: {e} (the encrypted disk's header is kept there until the work is done)")),
        };
        let mut disk = bytes;
        disk.resize((SHIFT + (1 << 20)) as usize, 0);
        let size = std::fs::File::open(part).and_then(|mut f| phai_luks::Disk::size(&mut f).map_err(std::io::Error::other)).unwrap_or(0);
        if size != j.part_bytes {
            stuck(&format!("{part} is {size} bytes, its journal says {}: not touched", j.part_bytes));
        }
        let (key, mut ui) = ask(&l, &mut disk, part, size, false);
        let mut j = j;
        if j.stage == Stage::Shrink && j.direction == Direction::Encrypt {
            tell(&mut ui, "prepare");
            match make_room(part, &j) {
                Ok(()) => {
                    let next = encrypt::Journal { seq: j.seq + 1, stage: Stage::Move, ..j.clone() };
                    if let Err(e) = linux::JournalFiles::open(ESP).and_then(|mut f| f.write(&next)) {
                        give_up(&format!("the journal on the boot partition: {e}"));
                        close(ui);
                        return part.to_string();
                    }
                    j = next;
                }
                Err(why) => {
                    give_up(&why);
                    close(ui);
                    return part.to_string();
                }
            }
        }
        if let Err(e) = linux::activate(&j, &cipher, &key, part, sector) {
            stuck(&format!("mapping {part} as {mapped} at {:.1} %: {e}", j.done() * 100.0));
        }
        drop(key);
        close(ui);
        say(&format!("{part} mapped as {mapped}, {} {:.1} % done; the system carries it on", if j.direction == Direction::Encrypt { "encryption" } else { "decryption" }, j.done() * 100.0));
        mapped.to_string()
    }

    /// The file system made smaller by the shift (e2fsck first, as resize2fs wants), checked.
    fn make_room(part: &str, j: &phai_luks::encrypt::Journal) -> Result<(), String> {
        use std::process::Command;
        let t0 = Instant::now();
        let mut head = vec![0u8; 2048];
        std::fs::File::open(part).and_then(|mut f| f.read_exact(&mut head)).map_err(|e| format!("{part}: {e}"))?;
        match phai_initramfs::ext4_bytes(&head) {
            Some(n) if n <= j.fs_bytes => {
                say(&format!("{part}'s file system ({} MiB) leaves room for the header already", n >> 20));
                return Ok(());
            }
            Some(_) => {}
            None => return Err(format!("{part} has no ext4 at its start")),
        }
        say(&format!("making room for the header: {part}'s file system to {} MiB", j.fs_bytes >> 20));
        let [fsck, resize] = phai_initramfs::ROOM_TOOLS;
        match Command::new(fsck).args(["-fy", part]).status() {
            // 0 clean, 1 and 2 mended (2: "reboot", which concerns a mounted root only)
            Ok(st) if st.code().is_some_and(|c| c <= 2) => {}
            Ok(st) => return Err(format!("e2fsck {part}: {st}")),
            Err(e) => return Err(format!("{fsck}: {e}")),
        }
        match Command::new(resize).args([part, &format!("{}K", j.fs_bytes / 1024)]).status() {
            Ok(st) if st.success() => {}
            Ok(st) => return Err(format!("resize2fs {part}: {st}")),
            Err(e) => return Err(format!("{resize}: {e}")),
        }
        let mut head = vec![0u8; 2048];
        std::fs::File::open(part).and_then(|mut f| f.read_exact(&mut head)).map_err(|e| format!("{part}: {e}"))?;
        match phai_initramfs::ext4_bytes(&head) {
            Some(n) if n <= j.fs_bytes => {
                say(&format!("{part}'s file system is {} MiB, in {} s", n >> 20, t0.elapsed().as_secs()));
                Ok(())
            }
            n => Err(format!("{part}'s file system is {n:?} bytes after resize2fs, not at most {}", j.fs_bytes)),
        }
    }

    /// Making room failed: nothing moved, so the work is called off (the journal and the header
    /// file gone, why written for the system to say) and the plain root boots.
    fn give_up(why: &str) {
        use phai_luks::encrypt::{linux, HEADER_FILE};
        say(&format!("the encryption cannot begin: {why}; booting the disk as it is"));
        let _ = std::fs::write(format!("{ESP}/{}", "phai-encrypt.failed"), format!("{why}\n"));
        let _ = linux::remove_journal(ESP);
        let _ = std::fs::remove_file(format!("{ESP}/{HEADER_FILE}"));
        let _ = std::fs::File::open(ESP).and_then(|d| d.sync_all());
    }

    /// The machine's TPM 2.0, if it has one: its driver may still be probing when the disk is
    /// found, so a TPM the firmware lists (ACPI MSFT0101) is waited for up to 3 s.
    fn tpm_open() -> Option<phai_tpm::Tpm<phai_tpm::dev::Device>> {
        let listed = std::fs::read_dir("/sys/bus/acpi/devices").map(|d| d.flatten().any(|e| e.file_name().to_string_lossy().starts_with("MSFT0101"))).unwrap_or(false);
        let until = Instant::now() + Duration::from_secs(if listed { 3 } else { 0 });
        loop {
            if phai_tpm::dev::Device::present() {
                return match phai_tpm::dev::Device::open() {
                    Ok(d) => Some(phai_tpm::Tpm::new(d)),
                    Err(e) => {
                        say(&format!("{e}"));
                        None
                    }
                };
            }
            if Instant::now() >= until {
                if listed {
                    say("the firmware lists a TPM, but no /dev/tpmrm0 appeared");
                }
                return None;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// The password (or recovery key) asked until one opens `l`: on the page, else the console.
    /// The volume key, and the page still up (to be told `prepare` or `ok`).
    fn ask(l: &phai_luks::Luks, disk: &mut dyn phai_luks::Disk, dev: &str, bytes: u64, changed: bool) -> (phai_luks::Secret, Option<Page>) {
        use std::io::BufRead;
        let limits = phai_luks::luks::Limits::for_this_machine();
        say(&format!("{dev} is encrypted (LUKS2, {} keyslots); asking for its password", l.meta.keyslots.len()));
        let mut ui = page(&l.header.label, bytes, changed);
        let mut con: Option<std::fs::File> = None;
        let mut wrong = 0u32;
        let mut not_before = Instant::now();
        loop {
            // a password from the page, or from the console once the page is gone
            let mut typed = Vec::with_capacity(4096);
            let from_page = match ui.as_mut() {
                Some(p) => match p.out.read_until(b'\n', &mut typed) {
                    Ok(n) if n > 0 && typed.ends_with(b"\n") => {
                        typed.pop();
                        true
                    }
                    _ => {
                        typed.fill(0);
                        typed.clear();
                        if let Some(mut p) = ui.take() {
                            let _ = p.child.kill();
                            let _ = p.child.wait();
                        }
                        say("the password page ended (no screen?); asking on the console");
                        continue;
                    }
                },
                None => {
                    let first = con.is_none();
                    if con.is_none() {
                        con = console();
                    }
                    let Some(c) = con.as_mut() else { stuck("no screen and no console to ask for the disk's password") };
                    match ask_console(c, first) {
                        Some(t) => typed = t,
                        None => std::thread::sleep(Duration::from_secs(1)),
                    }
                    false
                }
            };
            if typed.is_empty() {
                continue;
            }
            // the wait after wrong tries holds here too, not only on the page
            std::thread::sleep(not_before.saturating_duration_since(Instant::now()));
            let tried = Instant::now();
            let mut r = l.unlock(disk, &typed, &limits);
            if matches!(r, Err(phai_luks::Error::WrongPassphrase)) {
                if let Some(mut digits) = std::str::from_utf8(&typed).ok().and_then(phai_initramfs::recovery_form) {
                    r = l.unlock(disk, &digits, &limits);
                    digits.fill(0);
                }
            }
            typed.fill(0);
            std::hint::black_box(&typed);
            match r {
                Ok((slot, key)) => {
                    say(&format!("keyslot {slot} opened in {} ms", tried.elapsed().as_millis()));
                    return (key, ui);
                }
                Err(e) => {
                    wrong = wrong.saturating_add(1);
                    let w = phai_initramfs::wait_after(wrong);
                    not_before = Instant::now() + Duration::from_secs(w as u64);
                    // the attempt noticed (docs/security.md 14): in the kernel's log, which the
                    // system keeps once it is up
                    say(&format!("wrong password ({wrong} in a row{}): {e}", if w > 0 { format!(", next in {w} s") } else { String::new() }));
                    if from_page {
                        tell(&mut ui, &if w > 0 { format!("wait {w}") } else { "wrong".into() });
                    } else if let Some(c) = con.as_mut() {
                        let _ = c.write_all(if w > 0 { format!("Wrong password. Try again in {w} s.\n") } else { "Wrong password.\n".into() }.as_bytes());
                    }
                }
            }
        }
    }

    /// How long the swap named by `resume=` is waited for (it is nearly always on the root's
    /// disk, there in the same moment; a disk taken out must not hold every boot for long).
    const RESUME_WAIT: Duration = Duration::from_secs(5);

    /// `resume=`: the swap found and given to the kernel, which restores the image in it (and
    /// never comes back here) or finds none and returns. Before any file system is mounted.
    /// An image whose root was mounted since it was made (swap::verdict) is set aside here, its
    /// swap's signature put back, so it is never restored onto a disk that changed.
    fn resume(cmd: &Cmdline) {
        let Some(spec) = &cmd.resume else { return };
        if cmd.noresume {
            say("noresume: no hibernation image looked for");
            return;
        }
        if !std::path::Path::new("/sys/power/resume").exists() {
            say("this kernel cannot resume from hibernation (no /sys/power/resume)");
            return;
        }
        let page = swap::page_size();
        let t0 = Instant::now();
        let found = loop {
            if let Some(f) = swap::find(std::path::Path::new("/sys/class/block"), std::path::Path::new("/dev"), spec, page) {
                break Some(f);
            }
            if t0.elapsed() >= RESUME_WAIT {
                break None;
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        let Some(f) = found else {
            say(&format!("resume: the swap {spec:?} did not appear in {} s; booting as usual", RESUME_WAIT.as_secs()));
            return;
        };
        let dev = format!("/dev/{}", f.name);
        // the header: at the device's start, or `resume_offset` pages into it (a swap file)
        let at = cmd.resume_offset.unwrap_or(0).saturating_mul(page as u64);
        let mut head = vec![0u8; page];
        let read = std::fs::File::open(&dev).and_then(|mut d| {
            use std::io::{Seek, SeekFrom};
            d.seek(SeekFrom::Start(at))?;
            d.read_exact(&mut head)
        });
        if let Err(e) = read {
            say(&format!("resume: {dev} at {at}: {e}; booting as usual"));
            return;
        }
        let verdict = swap::verdict(&head, root_by_uuid);
        if let swap::Verdict::SetAside(why) = &verdict {
            // the swap's own signature back over the image: neither the kernel now nor a later
            // boot can restore it
            say(&format!("resume: the hibernation image on {dev} is not restored: {why}"));
            swap::restore(&mut head);
            let w = std::fs::OpenOptions::new().write(true).open(&dev).and_then(|mut d| {
                use std::io::{Seek, SeekFrom};
                d.seek(SeekFrom::Start(at))?;
                d.write_all(&head)?;
                d.sync_all()
            });
            if let Err(e) = w {
                // the kernel must not see it: no resume device this boot (hibernate not offered)
                say(&format!("resume: setting the image on {dev} aside: {e}; not resuming"));
                return;
            }
        }
        if let Some(off) = cmd.resume_offset {
            if let Err(e) = std::fs::write("/sys/power/resume_offset", off.to_string()) {
                say(&format!("resume: /sys/power/resume_offset {off}: {e}; not resuming"));
                return;
            }
        }
        let image = matches!(verdict, swap::Verdict::Restore | swap::Verdict::Unchecked);
        say(&format!("resume: {dev} ({}) {}", f.number, if image { "holds a hibernation image: restoring it" } else { "is the resume device; no image to restore" }));
        // with a good image the kernel restores the machine here and nothing below runs
        let r = std::fs::write("/sys/power/resume", &f.number);
        match (r, image) {
            (Err(e), _) => say(&format!("resume: /sys/power/resume {}: {e}; booting as usual", f.number)),
            (Ok(()), true) => say("resume: the image was not restored (made by another kernel, or damaged); the kernel set it aside; booting as usual"),
            (Ok(()), false) => {}
        }
    }

    /// An ext4 file system's first 2048 bytes, found by its UUID among the block devices.
    fn root_by_uuid(u: &[u8; 16]) -> Option<Vec<u8>> {
        let mut names: Vec<String> = std::fs::read_dir("/sys/class/block").ok()?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        for n in names {
            let mut head = vec![0u8; 2048];
            if std::fs::File::open(format!("/dev/{n}")).and_then(|mut f| f.read_exact(&mut head)).is_ok() && ext4_uuid(&head) == Some(*u) {
                return Some(head);
            }
        }
        None
    }

    /// The initramfs's own files freed (they are in memory), as switch_root does; the disk
    /// mounted at /newroot and the moved mounts are left alone.
    fn free_own() {
        let _ = std::fs::remove_dir_all("/lib");
        let _ = std::fs::remove_file("/modules.order");
        let _ = std::fs::remove_file("/init");
        for d in ["/bin", "/etc", "/sbin", "/usr"] {
            let _ = std::fs::remove_dir_all(d);
        }
        // only when empty: were the boot partition still mounted there, its files must stay
        let _ = std::fs::remove_dir("/esp");
    }

    pub fn run() -> ! {
        let t0 = Instant::now();
        let _ = mnt("devtmpfs", "/dev", "devtmpfs", MS_NOSUID);
        let _ = mnt("proc", "/proc", "proc", MS_NOSUID | MS_NOEXEC);
        let _ = mnt("sysfs", "/sys", "sysfs", MS_NOSUID | MS_NOEXEC);
        say("Phai's initramfs");
        let cmd = parse_cmdline(&std::fs::read_to_string("/proc/cmdline").unwrap_or_default());
        load_modules();
        // an encrypted root is mounted only from what unlocking gives: while it is encrypted in
        // place the partition itself still has the same file system's label at its start
        let dev = match &cmd.luks {
            Some(spec) => unlock(spec, cmd.root.as_ref()),
            None => {
                let Some(root) = cmd.root.clone() else { stuck("the command line names no root= (UUID=, LABEL= or /dev/...)") };
                find_root(&root).unwrap_or_else(|| stuck(&format!("the root disk ({root:?}) did not appear in 20 s")))
            }
        };
        // hibernation's image, before any file system is mounted (swsusp.rst): the root's disk
        // is there by now (found, not mounted), so its image can be checked against it
        if cmd.luks.is_some() {
            if cmd.resume.is_some() {
                say("resume: not with an encrypted root (the swap is not encrypted); booting as usual");
            }
        } else {
            resume(&cmd);
        }
        let fstype = cmd.fstype.clone().unwrap_or_else(|| "ext4".into());
        if let Err(e) = mnt(&dev, "/newroot", &fstype, if cmd.rw { 0 } else { MS_RDONLY }) {
            stuck(&format!("mounting {dev} ({fstype}): {e}"));
        }
        let init = cmd.init.clone().unwrap_or_else(|| "/sbin/init".into());
        if !std::path::Path::new(&format!("/newroot{init}")).exists() {
            stuck(&format!("{dev} has no {init}"));
        }
        say(&format!("root {dev} ({fstype}) in {} ms; handing over to {init}", t0.elapsed().as_millis()));
        for m in ["/dev", "/proc", "/sys"] {
            if let Err(e) = mnt(m, &format!("/newroot{m}"), "", MS_MOVE) {
                say(&format!("moving {m}: {e}"));
            }
        }
        free_own();
        if std::env::set_current_dir("/newroot").is_err() {
            stuck("cannot enter /newroot");
        }
        if let Err(e) = mnt(".", "/", "", MS_MOVE) {
            stuck(&format!("making the disk the root: {e}"));
        }
        let dot = c(".");
        // SAFETY: chroot(2) on a NUL-terminated path
        if unsafe { chroot(dot.as_ptr()) } != 0 {
            stuck(&format!("chroot: {}", std::io::Error::last_os_error()));
        }
        let _ = std::env::set_current_dir("/");
        use std::os::unix::process::CommandExt;
        let e = std::process::Command::new(&init).arg0(&init).env_clear().exec();
        stuck(&format!("{init}: {e}"))
    }
}
