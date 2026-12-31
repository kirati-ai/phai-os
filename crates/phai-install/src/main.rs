//! `phai-install`: Phai's installer, from the console (milestone ก3). Its first part: check an
//! answers file, and write the planned GPT onto a disk or a disk image. Console words are English.

use phai_install::{answers, gpt, plan, plan_with_swap};
use std::io::{Read, Seek, SeekFrom, Write};
use std::process::ExitCode;

const USAGE: &str = "\
phai-install - Phai's installer

Usage:
  phai-install check ANSWERS     read an answers file and say what is wrong with it
  phai-install disk ANSWERS      install the CD's edition (Server or Desktop) on the answers' disk, from the CD,
                                 with no network; everything on that disk is lost
  phai-install gpt TARGET        write Phai's partition table on TARGET (a disk image file,
                                 or a whole disk); everything on it is lost
  phai-install boot-arg KEY=VALUE | -KEY
                                 set KEY on every Phai boot entry's command line (UEFI's and syslinux's),
                                 or take it out (luks=UUID=... for an encrypted root, docs/disk-encryption.md)
  phai-install bios-next         the next boot, once, stops at the machine's own setup (BIOS/UEFI); restarts nothing
  phai-install --version
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["check", file] => check(file),
        ["gpt", target] => write_gpt(target),
        ["disk", file] => install_disk(file),
        ["boot-arg", arg] => boot_arg(arg),
        ["bios-next"] => match phai_install::efi::setup_next() {
            Ok(()) => {
                println!("The next boot stops at the firmware's setup");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("phai-install: bios-next: {e}");
                ExitCode::FAILURE
            }
        },
        ["--version"] | ["-V"] => {
            println!("phai-install {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        _ => {
            eprint!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// `boot-arg KEY=VALUE` or `boot-arg -KEY`: the boot entries' command lines changed, UEFI's
/// variables and /boot/extlinux.conf alike (whichever this machine has).
fn boot_arg(arg: &str) -> ExitCode {
    let (key, value) = match arg.strip_prefix('-') {
        Some(k) => (k, None),
        None => match arg.split_once('=') {
            Some((k, v)) => (k, Some(v)),
            None => (arg, Some("")),
        },
    };
    if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-') || value.is_some_and(|v| v.chars().any(|c| c.is_whitespace() || c.is_control())) {
        eprintln!("phai-install: boot-arg {arg}: a KEY of letters, digits, _ . -, and a VALUE without spaces");
        return ExitCode::from(2);
    }
    let mut changed = 0;
    #[cfg(target_os = "linux")]
    if phai_install::efi::booted_by_uefi() {
        match phai_install::efi::set_boot_arg(key, value) {
            Ok(done) => {
                for (n, line) in &done {
                    println!("Boot{n:04X}: {line}");
                }
                changed += done.len();
            }
            Err(e) => {
                eprintln!("phai-install: UEFI variables: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    // BIOS's menu, and the one on the removable path for a UEFI that does not keep Phai's entries: both, or an encrypted
    // root starts one way and not the other.
    type Set = fn(&str, &str, Option<&str>) -> String;
    let menus: [(&str, Set, &str); 2] = [("/boot/extlinux.conf", phai_install::efi::extlinux_set_arg, "APPEND "), ("/boot/grub/grub.cfg", phai_install::efi::grub_set_arg, "linux ")];
    for (conf, set, line) in menus {
        let Ok(old) = std::fs::read_to_string(conf) else { continue };
        let new = set(&old, key, value);
        let tmp = format!("{conf}.new");
        // synced again under its new name and the folder too: on vfat the renamed file's size
        // reaches its new directory entry only then (a power cut after a rename left a header
        // file 0 bytes long, 2026-12-16)
        let write = || -> std::io::Result<()> {
            std::fs::write(&tmp, &new)?;
            std::fs::File::open(&tmp)?.sync_all()?;
            std::fs::rename(&tmp, conf)?;
            std::fs::OpenOptions::new().write(true).open(conf)?.sync_all()?;
            std::fs::File::open(std::path::Path::new(conf).parent().unwrap_or(std::path::Path::new("/boot")))?.sync_all()
        };
        if let Err(e) = write() {
            eprintln!("phai-install: {conf}: {e}");
            return ExitCode::FAILURE;
        }
        println!("{conf}: {} entries", new.lines().filter(|l| l.trim_start().starts_with(line)).count());
        changed += 1;
    }
    if changed == 0 {
        eprintln!("phai-install: no boot entry of Phai's found (no UEFI entry, no menu in /boot)");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn check(file: &str) -> ExitCode {
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("phai-install: {file}: {e}");
            return ExitCode::FAILURE;
        }
    };
    match answers::parse(&text) {
        Ok(a) => {
            println!("disk      {} ({})", a.disk, if a.keep { "its people and files kept" } else { "erased" });
            println!("hostname  {}", a.hostname);
            println!("timezone  {}", a.timezone);
            println!("boot      {:?}", a.boot);
            println!("ssh key   {}", if a.ssh_key.is_some() { "yes" } else { "no" });
            ExitCode::SUCCESS
        }
        Err(problems) => {
            for p in problems {
                eprintln!("phai-install: {file}: {p}");
            }
            ExitCode::FAILURE
        }
    }
}

/// 16 random bytes from the kernel.
fn random() -> [u8; 16] {
    let mut b = [0u8; 16];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        let _ = f.read_exact(&mut b);
    }
    b
}

/// The size of `target`: a block device's from /sys (in 512-byte sectors), a file's from its length.
fn size_of(target: &str) -> std::io::Result<u64> {
    let name = target.rsplit('/').next().unwrap_or(target);
    if target.starts_with("/dev/") {
        let s = std::fs::read_to_string(format!("/sys/class/block/{name}/size"))?;
        return s.trim().parse::<u64>().map(|n| n * 512).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e));
    }
    Ok(std::fs::metadata(target)?.len())
}

/// Phai's GPT on `target`, with `boot_code` in the MBR; the plan, for the console.
/// A program that writes its progress as "done/total" lines on its output (apk's
/// `--progress-fd 1`): its bytes move the first APK_BYTES_PART of the step, then (its triggers,
/// which say nothing there) a clock moves the rest, a second at a time, slowing and never at the
/// end until it ends. Each becomes `[%] SHARE` of the whole install (`share` of the step's own),
/// at most every half a percent, so thousands of lines are not passed on; its other lines are the
/// step's own ("  " first).
fn run_with_progress(args: &[String], share: impl Fn(f32) -> f32 + Send + Sync) -> Result<(), String> {
    use phai_install::install::{apk_progress, trigger_share, APK_BYTES_PART};
    use std::io::BufRead;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;
    let mut child = std::process::Command::new(&args[0]).args(&args[1..]).stdout(std::process::Stdio::piped()).spawn().map_err(|e| format!("{}: {e}", args[0]))?;
    // (the step's share said last, when its bytes were all done)
    let state: Mutex<(f32, Option<std::time::Instant>)> = Mutex::new((-1.0, None));
    let say = |inner: f32| {
        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
        let s = share(inner);
        if s >= st.0 + 0.005 {
            println!("[%] {s:.4}");
            st.0 = s;
        }
    };
    let ended = AtomicBool::new(false);
    let out = child.stdout.take();
    std::thread::scope(|sc| {
        sc.spawn(|| {
            while !ended.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(250));
                let since = state.lock().unwrap_or_else(|e| e.into_inner()).1;
                if let Some(t) = since {
                    say(trigger_share(t.elapsed().as_secs_f32()));
                }
            }
        });
        if let Some(out) = out {
            for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                match apk_progress(&line) {
                    Some(p) => {
                        say(p * APK_BYTES_PART);
                        if p >= 1.0 {
                            let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                            st.1.get_or_insert_with(std::time::Instant::now);
                        }
                    }
                    None if line.trim().is_empty() => {}
                    // what apk is doing, for the line under the bar: `[pkg] n/N NAME` or `[pkg] - NAME`
                    // (a trigger); kept in the log as it said it
                    None => {
                        match phai_install::install::apk_doing(&line) {
                            Some(phai_install::install::ApkDoing::Package(n, of, name)) => println!("[pkg] {n}/{of} {name}"),
                            Some(phai_install::install::ApkDoing::Trigger(name)) => println!("[pkg] - {name}"),
                            None => {}
                        }
                        println!("  {line}");
                    }
                }
            }
        }
        // the output closed: apk is ending (or ended); the clock stops
        let r = child.wait();
        ended.store(true, Ordering::Relaxed);
        match r {
            Ok(s) if s.success() => Ok(()),
            Ok(s) => Err(format!("{} ended with {s}", args.join(" "))),
            Err(e) => Err(format!("{}: {e}", args[0])),
        }
    })
}

fn table(target: &str, boot_code: &[u8], swap_bytes: u64) -> Result<String, String> {
    let bytes = size_of(target).map_err(|e| e.to_string())?;
    if random() == [0; 16] {
        return Err("no random bytes from /dev/urandom".into());
    }
    let (disk, parts) = plan_with_swap(bytes, swap_bytes, random).map_err(|e| e.to_string())?;
    let w = gpt::write(bytes / gpt::BLOCK, disk, &parts, boot_code).map_err(|e| format!("{e:?}"))?;
    let mut f = std::fs::OpenOptions::new().write(true).open(target).map_err(|e| e.to_string())?;
    (|| -> std::io::Result<()> {
        f.write_all(&w.start)?;
        // a disc written on it once is not one any more (phai_sys::medium::install_stick reads this)
        f.seek(SeekFrom::Start(32768))?;
        f.write_all(&[0; 2048])?;
        f.seek(SeekFrom::Start(w.end_lba * gpt::BLOCK))?;
        f.write_all(&w.end)?;
        f.sync_all()
    })()
    .map_err(|e| e.to_string())?;
    let mut out = format!("disk {} ({} MiB) {}", target, bytes / (1024 * 1024), disk.to_text());
    for (i, p) in parts.iter().enumerate() {
        out += &format!("\n  {} {:<10} {:>10} .. {:>10}  {:>7} MiB  {}", i + 1, p.name, p.first_lba, p.last_lba, (p.last_lba - p.first_lba + 1) * gpt::BLOCK / (1024 * 1024), p.unique_guid.to_text());
    }
    Ok(out)
}

/// `phai-install disk ANSWERS`: every step of `install::steps`, stopping at the first that fails.
fn install_disk(file: &str) -> ExitCode {
    use phai_install::install::{self, Step, TARGET};
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("phai-install: {file}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut a = match answers::parse(&text) {
        Ok(a) => a,
        Err(problems) => {
            for p in problems {
                eprintln!("phai-install: {file}: {p}");
            }
            return ExitCode::FAILURE;
        }
    };
    if a.keep {
        eprintln!("phai-install: keep = yes is not done by this installer: nothing was changed");
        return ExitCode::FAILURE;
    }
    // whatever asked: the page, the web, a file written by hand
    if phai_sys::medium::install_stick(a.disk.trim_start_matches("/dev/")) {
        eprintln!("phai-install: {}: this is Phai's install stick, not a disk to install on: nothing was changed", a.disk);
        return ExitCode::FAILURE;
    }
    // a test CD only (PHAI_TEST_KEY=1; the CD for people has no key and no SSH server): the
    // installed disk lets the same key in, so tests reach it as they reached the CD
    if a.ssh_key.is_none() {
        a.ssh_key = std::fs::read_to_string("/root/.ssh/authorized_keys").ok().and_then(|k| k.lines().next().map(str::to_string)).filter(|k| k.starts_with("ssh-"));
    }
    let mut world: Vec<String> = std::fs::read_to_string("/etc/apk/world").unwrap_or_default().split_whitespace().map(str::to_string).collect();
    // the Desktop's programs: on the CD, not in its RAM; installed to the disk
    for p in std::fs::read_to_string("/etc/phai/desktop-packages").unwrap_or_default().split_whitespace() {
        if !world.iter().any(|w| w == p) {
            world.push(p.to_string());
        }
    }
    let version = env!("CARGO_PKG_VERSION");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let steps = install::steps(&a, version, &world, now);
    let named = steps.iter().filter(|(n, _)| !n.is_empty()).count();
    // the bar by time, not one step each: `[%] SHARE` after each step's line and as apk goes
    // (phai-display follows it; an older one reads only `[k/n]`)
    let weights: Vec<u32> = steps.iter().filter(|(n, _)| !n.is_empty()).map(|(n, _)| install::weight(n)).collect();
    let started = std::time::Instant::now();
    let mut step_began = started;
    let mut k = 0;
    let mut part_now = 0;
    let at = |p: &str| format!("{TARGET}{p}");
    for (name, step) in &steps {
        if !name.is_empty() {
            if k > 0 {
                // each step's time in the log, so the weights can be measured again
                println!("  ({:.1} s)", step_began.elapsed().as_secs_f32());
            }
            step_began = std::time::Instant::now();
            k += 1;
            println!("[{k}/{named}] {name}");
            // the part it is in, when it changes: `[part] p/P NAME` (an older phai-display skips it)
            if let Some(p) = install::part(name).filter(|p| *p != part_now) {
                part_now = p;
                println!("[part] {p}/{} {}", install::PARTS.len(), install::PARTS[p - 1].0);
            }
            println!("[%] {:.4}", install::share(&weights, k, 0.0));
        }
        let r: Result<(), String> = match step {
            Step::Table(swap) => table(&a.disk, &[], *swap).map(|s| println!("{s}")),
            Step::Run(args) if args.iter().any(|x| x == "--progress-fd") => run_with_progress(args, |inner| install::share(&weights, k, inner)),
            Step::Run(args) => match std::process::Command::new(&args[0]).args(&args[1..]).status() {
                Ok(s) if s.success() => Ok(()),
                Ok(s) => Err(format!("{} ended with {s}", args.join(" "))),
                Err(e) => Err(format!("{}: {e}", args[0])),
            },
            Step::Write(p, body) => {
                let path = at(p);
                std::path::Path::new(&path).parent().map(std::fs::create_dir_all).transpose().and_then(|_| std::fs::write(&path, body)).map_err(|e| format!("{path}: {e}"))
            }
            Step::Secret(p, body) => {
                let path = at(p);
                // one the CD's /etc/phai brought would keep its own mode
                let _ = std::fs::remove_file(&path);
                let mut o = std::fs::OpenOptions::new();
                o.write(true).create_new(true);
                #[cfg(unix)]
                std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
                o.open(&path).and_then(|mut f| std::io::Write::write_all(&mut f, body.as_bytes())).map_err(|e| format!("{path}: {e}"))
            }
            Step::Dir(p) => std::fs::create_dir_all(at(p)).map_err(|e| format!("{}: {e}", at(p))),
            Step::Copy(paths) => {
                let mut r = Ok(());
                // Phai's own programs by name, as apk's packages are: `[own] n/N NAME` (an older
                // phai-display skips it); only those this CD has are counted
                let own: Vec<&str> = paths.iter().filter(|p| std::path::Path::new(p).exists()).filter_map(|p| install::own_program(p)).collect();
                let mut n = 0;
                for p in paths {
                    if !std::path::Path::new(p).exists() {
                        // said in the installer's log, never passed over without a word
                        eprintln!("phai-install: {p} is in the role's list and not on this CD");
                        continue;
                    }
                    if let Some(name) = install::own_program(p) {
                        n += 1;
                        println!("[own] {n}/{} {name}", own.len());
                    }
                    let parent = std::path::Path::new(p).parent().map(|d| at(&d.to_string_lossy())).unwrap_or_else(|| TARGET.into());
                    let _ = std::fs::create_dir_all(&parent);
                    match std::process::Command::new("cp").args(["-a", p, &parent]).status() {
                        Ok(s) if s.success() => {}
                        _ => r = Err(format!("copying {p}")),
                    }
                }
                r
            }
            Step::Services => services(a.ssh_key.is_some()),
            Step::MbrCode => mbr_code(&a.disk),
            Step::Mkfs(fs, dev, label) => mkfs(*fs, dev, label),
            Step::Mkswap(dev, uuid) => mkswap(dev, uuid),
            Step::UefiBoot { boot, description, cmdline, recovery, direct, fallback, phai_init } => uefi_boot(&a.disk, boot, description, cmdline, recovery, *direct, fallback, *phai_init),
            Step::Password(user, hash) => {
                let path = at("/etc/shadow");
                std::fs::read_to_string(&path)
                    .map_err(|e| format!("{path}: {e}"))
                    .and_then(|t| install::shadow_with(&t, user, hash).ok_or_else(|| format!("{path}: no user {user}")))
                    .and_then(|t| std::fs::write(&path, t).map_err(|e| format!("{path}: {e}")))
            }
        };
        if let Err(e) = r {
            eprintln!("phai-install: {e}");
            eprintln!("phai-install: the install stopped; run it again to start over");
            return ExitCode::FAILURE;
        }
    }
    println!("  ({:.1} s)", step_began.elapsed().as_secs_f32());
    println!("[%] 1.0000");
    let s = started.elapsed().as_secs();
    println!("{} {version} is on {} ({} min {} s). Take the CD out and restart.", install::Edition::this().name(), a.disk, s / 60, s % 60);
    ExitCode::SUCCESS
}

/// The installed system's runlevels: what `install::runlevels` lists and nothing else.
#[cfg(unix)]
fn services(ssh_key_given: bool) -> Result<(), String> {
    use phai_install::install::{linked, runlevels, TARGET};
    let base = format!("{TARGET}/etc/runlevels");
    let _ = std::fs::remove_dir_all(&base);
    for (svc, level) in runlevels() {
        if !linked(svc, ssh_key_given) {
            println!("  ({svc}: off until the admin turns it on)");
            continue;
        }
        if !std::path::Path::new(&format!("{TARGET}/etc/init.d/{svc}")).exists() {
            println!("  (no service {svc}: left out)");
            continue;
        }
        let dir = format!("{base}/{level}");
        std::fs::create_dir_all(&dir).map_err(|e| format!("{dir}: {e}"))?;
        std::os::unix::fs::symlink(format!("/etc/init.d/{svc}"), format!("{dir}/{svc}")).map_err(|e| format!("{dir}/{svc}: {e}"))?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn services(_ssh_key_given: bool) -> Result<(), String> {
    Err("installing runs on Linux".into())
}

/// syslinux's gptmbr.bin (from the installed system) in the disk's first 440 bytes, so a BIOS
/// finds the partition marked "Legacy BIOS Bootable".
fn mbr_code(disk: &str) -> Result<(), String> {
    let code_path = format!("{}/usr/share/syslinux/gptmbr.bin", phai_install::install::TARGET);
    let code = std::fs::read(&code_path).map_err(|e| format!("{code_path}: {e}"))?;
    let n = code.len().min(440);
    let mut f = std::fs::OpenOptions::new().write(true).open(disk).map_err(|e| format!("{disk}: {e}"))?;
    f.write_all(&code[..n]).map_err(|e| format!("{disk}: {e}"))?;
    // Some BIOSes start only a disk whose table has an active partition, the protective one too (UEFI 2.10, 5.2.3 wants it 0,
    // so a machine started by UEFI is left as the specification says).
    if !std::path::Path::new("/sys/firmware/efi").exists() {
        f.seek(SeekFrom::Start(446)).and_then(|_| f.write_all(&[0x80])).map_err(|e| format!("{disk}: {e}"))?;
    }
    f.sync_all().map_err(|e| format!("{disk}: {e}"))
}

/// A file system made by `phai-fs` (ร5) on a partition; FAT32 is told where its partition starts
/// (BPB_HiddSec), from /sys.
fn mkfs(fs: phai_install::install::Fs, dev: &str, label: &str) -> Result<(), String> {
    let mut f = std::fs::OpenOptions::new().read(true).write(true).open(dev).map_err(|e| format!("{dev}: {e}"))?;
    let r = match fs {
        phai_install::install::Fs::Ext4 => phai_fs::ext4::make(&mut f, &phai_fs::ext4::Options { label: label.into(), ..Default::default() }).map(|l| format!("  ext4: {} groups, journal {} MiB", l.groups, l.journal_blocks * 4 / 1024)),
        phai_install::install::Fs::Fat32 => {
            let name = dev.rsplit('/').next().unwrap_or(dev);
            let hidden = std::fs::read_to_string(format!("/sys/class/block/{name}/start")).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
            let id = u32::from_le_bytes(phai_fs::random16()[..4].try_into().unwrap());
            phai_fs::fat32::make(&mut f, &phai_fs::fat32::Options { label: label.into(), hidden, volume_id: id }).map(|m| format!("  FAT32: {} clusters", m.clusters))
        }
    };
    let msg = r.map_err(|e| format!("{dev}: {e}"))?;
    f.sync_all().map_err(|e| format!("{dev}: {e}"))?;
    println!("{msg}");
    Ok(())
}

/// The swap's header on its partition (phai_initramfs::swap: mkswap's format, version 1, at this
/// kernel's page size), and the rest of its first MiB zeroed, so no older signature (a file
/// system's, an old swap's or a hibernation image's) is left for anything to find there.
fn mkswap(dev: &str, uuid: &[u8; 16]) -> Result<(), String> {
    use phai_initramfs::swap;
    let bytes = size_of(dev).map_err(|e| format!("{dev}: {e}"))?;
    let page = swap::page_size();
    let header = swap::make(page, bytes / page as u64, *uuid, phai_install::install::SWAP_LABEL).map_err(|e| format!("{dev}: {e}"))?;
    let mut f = std::fs::OpenOptions::new().write(true).open(dev).map_err(|e| format!("{dev}: {e}"))?;
    // at least 10 pages (swap::make checked), so the header fits in what is written
    let mut first = vec![0u8; (1024 * 1024u64).min(bytes) as usize];
    first[..page].copy_from_slice(&header);
    f.write_all(&first).and_then(|_| f.sync_all()).map_err(|e| format!("{dev}: {e}"))?;
    println!("  swap: {} MiB, UUID {}, page {page}", bytes / (1024 * 1024), swap::uuid_text(uuid));
    Ok(())
}

/// The UEFI step (ร5): on an x86 machine started by UEFI, firmware boot entries for the kernel itself; and on every machine
/// grub on the removable path, `EFI/BOOT/BOOTX64.EFI`, where a firmware looks by itself. The entries alone were not enough: one
/// that loses them, or keeps only names it knows, found nothing on a disk whole and well (a Lenovo C340, "Error 1962",
/// 2026-12-25). One of the two must work; the other failing is said.
#[allow(clippy::too_many_arguments)]
fn uefi_boot(disk: &str, boot: &str, description: &str, cmdline: &str, recovery: &str, direct: bool, fallback: &str, phai_init: bool) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    let entries = (direct && phai_install::efi::booted_by_uefi()).then(|| firmware_entries(disk, boot, description, cmdline, recovery, phai_init));
    #[cfg(not(target_os = "linux"))]
    let entries: Option<Result<(), String>> = {
        let _ = (disk, boot, description, cmdline, recovery, direct, phai_init);
        None
    };
    if let Some(Err(e)) = &entries {
        println!("  (no entry in the firmware: {e}; the disk's own EFI/BOOT starts it)");
    }
    let grub = match std::process::Command::new("sh").args(["-c", fallback]).status() {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("grub ended with {s}")),
        Err(e) => Err(format!("sh: {e}")),
    };
    match (entries, grub) {
        (Some(Ok(())), Err(e)) => {
            println!("  (nothing on EFI/BOOT: {e}; the firmware's entry starts it)");
            Ok(())
        }
        (_, r) => r,
    }
}

/// `cmdline` is phai-init's line (quiet), `recovery` the way back's (its words kept, for rescue).
#[cfg(target_os = "linux")]
fn firmware_entries(disk: &str, boot: &str, description: &str, cmdline: &str, recovery: &str, phai_init: bool) -> Result<(), String> {
    use phai_install::efi;
    let p = efi::partition_of(disk, boot).map_err(|e| e.to_string())?;
    // ร3 step 4 (docs/init.md 5): on the Server, phai-init with Phai's initramfs is first in
    // BootOrder when its initramfs was made; OpenRC's entry is then the way back
    let phai_first = phai_init && std::path::Path::new(&format!("{}/boot/initramfs-phai", phai_install::install::TARGET)).metadata().is_ok_and(|m| m.len() > 0);
    let d1 = if phai_init { format!("{description} (recovery)") } else { description.to_string() };
    // the way back keeps its words (it was given the quiet line too until 2026-12-08)
    let line1 = if phai_init { recovery } else { cmdline };
    let opt = efi::load_option(&d1, &p, "\\vmlinuz-lts", line1);
    // first now; Phai's initramfs entry, when it comes, goes in front of it (so a failure
    // there leaves OpenRC's first)
    let n = efi::add_entry(&d1, &opt, true).map_err(|e| format!("UEFI variables: {e}"))?;
    println!("  Boot{n:04X} \"{d1}\": \\vmlinuz-lts {line1}");
    if !phai_init {
        return Ok(());
    }
    let d2 = format!("{description} (phai-init)");
    let c2 = format!("{cmdline} {}", phai_install::install::INIT_ARG);
    let opt2 = efi::load_option(&d2, &p, "\\vmlinuz-lts", &c2);
    match efi::add_entry(&d2, &opt2, false) {
        Ok(n2) => println!("  Boot{n2:04X} \"{d2}\""),
        Err(e) => println!("  (no phai-init entry: {e})"),
    }
    if phai_first {
        let c3 = c2.replace("\\initramfs-lts", "\\initramfs-phai");
        let opt3 = efi::load_option(description, &p, "\\vmlinuz-lts", &c3);
        match efi::add_entry(description, &opt3, true) {
            Ok(n3) => println!("  Boot{n3:04X} \"{description}\": phai-init, Phai's initramfs (first)"),
            Err(e) => println!("  (no Phai initramfs entry: {e}; the recovery entry stays first)"),
        }
    }
    Ok(())
}

fn write_gpt(target: &str) -> ExitCode {
    let fail = |e: &dyn std::fmt::Display| {
        eprintln!("phai-install: {target}: {e}");
        ExitCode::FAILURE
    };
    let bytes = match size_of(target) {
        Ok(b) => b,
        Err(e) => return fail(&e),
    };
    if random() == [0; 16] {
        return fail(&"no random bytes from /dev/urandom");
    }
    let (disk, parts) = match plan(bytes, random) {
        Ok(p) => p,
        Err(e) => return fail(&e),
    };
    let blocks = bytes / gpt::BLOCK;
    let w = match gpt::write(blocks, disk, &parts, &[]) {
        Ok(w) => w,
        Err(e) => return fail(&format!("{e:?}")),
    };
    let result = (|| -> std::io::Result<()> {
        let mut f = std::fs::OpenOptions::new().write(true).open(target)?;
        f.write_all(&w.start)?;
        f.seek(SeekFrom::Start(w.end_lba * gpt::BLOCK))?;
        f.write_all(&w.end)?;
        f.sync_all()
    })();
    if let Err(e) = result {
        return fail(&e);
    }
    println!("disk {} ({} MiB) {}", target, bytes / (1024 * 1024), disk.to_text());
    for (i, p) in parts.iter().enumerate() {
        println!("  {} {:<10} {:>10} .. {:>10}  {:>7} MiB  {}", i + 1, p.name, p.first_lba, p.last_lba, (p.last_lba - p.first_lba + 1) * gpt::BLOCK / (1024 * 1024), p.unique_guid.to_text());
    }
    ExitCode::SUCCESS
}
