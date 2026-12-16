//! `phai-luks encrypt-start | encrypt-run | encrypt-status | encrypt-cancel | decrypt-start`: the
//! system's own disk encrypted (or decrypted) in place while it runs (docs/disk-encryption.md ข4;
//! the steps are phai_luks::encrypt's). ตั้งค่าไผ่'s page (ข5) asks phaid, which runs these.

#![cfg(target_os = "linux")]

use phai_luks::dm::sys;
use phai_luks::encrypt::{self, linux, Direction, Journal, Stage, CHUNK, HEADER_FILE, SHIFT};
use phai_luks::luks::FormatOptions;
use phai_luks::{Disk, Luks, Secret};
use std::process::{Command, ExitCode};

/// Where the journal and the header file are: the boot partition.
pub const ESP: &str = "/boot";
/// How far it is, for the settings page: `PERMILLE SECONDS_LEFT DIRECTION STAGE`.
pub const STATUS: &str = "/run/phai-encrypt.status";
const SERVICE: &str = "/etc/phai/services/phai-encrypt";
const INIT_D: &str = "/etc/init.d/phai-encrypt";
const RUNLEVEL: &str = "/etc/runlevels/default/phai-encrypt";
/// What the boot leaves on the boot partition when it could not make room (why, one line).
pub const FAILED: &str = "phai-encrypt.failed";
/// The room resize2fs needs beyond the shift, so the file system is never left full.
const SLACK: u64 = 64 * 1024 * 1024;

fn mounts() -> Vec<(String, String, String)> {
    std::fs::read_to_string("/proc/mounts").unwrap_or_default().lines().filter_map(|l| {
        let w: Vec<&str> = l.split_whitespace().collect();
        (w.len() >= 3).then(|| (w[0].to_string(), w[1].to_string(), w[2].to_string()))
    }).collect()
}

fn esp_ok() -> Result<(), String> {
    match mounts().iter().find(|m| m.1 == ESP) {
        Some(m) if m.2 == "vfat" => Ok(()),
        Some(m) => Err(format!("{ESP} is {}, not the boot partition (vfat)", m.2)),
        None => Err(format!("{ESP} is not mounted")),
    }
}

fn size_of(dev: &str) -> Result<u64, String> {
    let mut f = std::fs::File::open(dev).map_err(|e| format!("{dev}: {e}"))?;
    f.size().map_err(|e| format!("{dev}: {e}"))
}

fn run(cmd: &str, args: &[&str]) -> Result<(), String> {
    match Command::new(cmd).args(args).status() {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("{cmd} {}: {s}", args.join(" "))),
        Err(e) => Err(format!("{cmd}: {e}")),
    }
}

/// The service that carries the work on at each boot (phai-init's, and OpenRC's for the way
/// back), on or off.
fn service(on: bool) -> Result<(), String> {
    if on {
        // whole and on the disk before the start says it is done: written and not synced, a
        // power cut a moment later left both 0 bytes long and the work never carried on
        // (2026-12-16)
        let w = |p: &str, t: &str, mode: u32| -> Result<(), String> {
            use std::os::unix::fs::PermissionsExt;
            linux::write_whole(p, t.as_bytes()).and_then(|_| std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode))).map_err(|e| format!("{p}: {e}"))
        };
        w(SERVICE, "# disk encryption carried on (phai-luks, docs/disk-encryption.md ข4); gone when it is done\nrun = /usr/local/bin/phai-luks encrypt-run\nonce = background\n", 0o644)?;
        w(INIT_D, "#!/sbin/openrc-run\n# disk encryption carried on (phai-luks); gone when it is done\ndescription=\"Phai disk encryption\"\ncommand=/usr/local/bin/phai-luks\ncommand_args=\"encrypt-run\"\ncommand_background=yes\npidfile=/run/phai-encrypt.pid\n", 0o755)?;
        let _ = std::fs::remove_file(RUNLEVEL);
        std::os::unix::fs::symlink(INIT_D, RUNLEVEL).map_err(|e| format!("{RUNLEVEL}: {e}"))?;
        std::fs::File::open("/etc/runlevels/default").and_then(|d| d.sync_all()).map_err(|e| format!("/etc/runlevels/default: {e}"))
    } else {
        for p in [RUNLEVEL, SERVICE, INIT_D] {
            let _ = std::fs::remove_file(p);
        }
        Ok(())
    }
}

fn status(j: &Journal, left: u64) {
    let d = match j.direction {
        Direction::Encrypt => "encrypt",
        Direction::Decrypt => "decrypt",
    };
    let st = match j.stage {
        Stage::Shrink => "shrink",
        Stage::Move => "move",
        Stage::Finish => "finish",
    };
    let _ = std::fs::write(STATUS, format!("{} {left} {d} {st}\n", (j.done() * 1000.0).floor() as u32));
}

/// `encrypt-start`: the header file (the password from standard input in keyslot 0), the
/// journal, the service, the initramfs with the disk's lock and the boot entries' `luks=`. The
/// next boot makes room and the work begins.
pub fn start(kdf: phai_luks::luks::NewKdf, pass: &Secret, recovery: Option<(&Secret, phai_luks::luks::NewKdf)>) -> Result<ExitCode, String> {
    if let Some((r, _)) = recovery {
        phai_luks::recovery::check(r.bytes()).map_err(|_| "the second line is not a recovery key (48 digits, phai-luks recovery-new makes one)")?;
    }
    esp_ok()?;
    if linux::read_journal(ESP).is_some() {
        return Err("an encryption or decryption is already going on (phai-luks encrypt-status)".into());
    }
    let (root, kind) = mounts().into_iter().rev().find(|m| m.1 == "/").map(|m| (m.0, m.2)).ok_or("no root in /proc/mounts")?;
    if kind != "ext4" {
        return Err(format!("the root is {kind}: only ext4 is made room in"));
    }
    let name = root.strip_prefix("/dev/").filter(|n| !n.starts_with("dm-") && !n.starts_with("mapper/")).ok_or_else(|| format!("the root is {root}: already encrypted, or not a plain partition"))?;
    let part_bytes = size_of(&root)?;
    let partuuid = linux::partuuid(name).map_err(|e| e.to_string())?;
    let free = sys::free_bytes("/").map_err(|e| e.to_string())?;
    if free < SHIFT + SLACK {
        return Err(format!("the system's disk needs {} MiB free to make room for the header ({} MiB free): nothing was changed", (SHIFT + SLACK) >> 20, free >> 20));
    }
    // the file system made smaller at the boot, unless it leaves the room already
    let fits = {
        let mut head = vec![0u8; 2048];
        std::fs::File::open(&root).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head)).map_err(|e| format!("{root}: {e}"))?;
        encrypt::ext4_bytes(&head).ok_or_else(|| format!("{root}: no ext4 superblock"))? <= (part_bytes - SHIFT) / 4096 * 4096
    };
    if !fits {
        for t in ["/sbin/e2fsck", "/usr/sbin/resize2fs"] {
            if !std::path::Path::new(t).exists() {
                return Err(format!("{t} is not here (e2fsprogs): the boot needs it to make room; nothing was changed"));
            }
        }
    }
    let opts = FormatOptions { kdf, label: "phai-root".into(), ..FormatOptions::default() };
    let (bytes, l, key) = encrypt::new_header(&opts, pass.bytes(), recovery.map(|(r, k)| (r.bytes(), k))).map_err(|e| e.to_string())?;
    drop(key);
    let j = Journal::new(Direction::Encrypt, &partuuid, &l.header.uuid, part_bytes).map_err(|e| e.to_string())?;
    linux::write_whole(&format!("{ESP}/{HEADER_FILE}"), &bytes).map_err(|e| format!("{ESP}/{HEADER_FILE}: {e}"))?;
    linux::JournalFiles::open(ESP).and_then(|mut f| f.write(&j)).map_err(|e| format!("{ESP}: the journal: {e}"))?;
    let undo = |why: String| -> String {
        let _ = cancel_files();
        why
    };
    service(true).map_err(undo)?;
    // the swaps hold memory from before: the first boot that maps them encrypted writes them over
    // through the mapping before using them (phai-init)
    std::fs::create_dir_all("/var/lib/phai-luks").and_then(|_| linux::write_whole(phai_luks::swap::WIPE_MARK, b"swap written before the root was encrypted\n")).map_err(|e| undo(format!("{}: {e}", phai_luks::swap::WIPE_MARK)))?;
    run("/usr/local/bin/phai-initramfs", &["build", "--luks"]).map_err(undo)?;
    run("/usr/local/bin/phai-install", &["boot-arg", &format!("luks=UUID={}", l.header.uuid)]).map_err(undo)?;
    sync_all();
    status(&j, 0);
    println!("{root} ({} MiB) will be encrypted: restart, type the password at the boot, and it goes on while the machine runs", part_bytes >> 20);
    Ok(ExitCode::SUCCESS)
}

/// The journal (the older copy first), then the header file, then the service.
/// The file system grown back over the 16 MiB the header had (resize2fs, online). Without
/// resize2fs, or when it fails, the file system simply stays that much smaller: said, not an error.
fn grow(dev: &str) {
    if !std::path::Path::new("/usr/sbin/resize2fs").exists() {
        eprintln!("{dev}: resize2fs is not here (e2fsprogs-extra): the file system stays 16 MiB smaller than its partition");
        return;
    }
    if let Err(e) = run("/usr/sbin/resize2fs", &[dev]) {
        eprintln!("{dev}: {e}: the file system stays 16 MiB smaller than its partition");
    }
}

/// A backstop (phai-init maps the swaps encrypted from the first boot after encrypt-start, and
/// writes them over then): the swaps still in use on plain partitions turned off and written over (their first page, the
/// header the boot finds them by, kept): they hold memory from before the encryption. From the
/// next boot phai-init maps them encrypted. One that cannot be turned off now (memory too full)
/// is marked, and phai-init writes it over through its mapping before using it.
fn swaps_wiped() {
    extern "C" {
        fn swapoff(path: *const std::ffi::c_char) -> i32;
    }
    let swaps = std::fs::read_to_string("/proc/swaps").unwrap_or_default();
    let mut marked = false;
    for dev in swaps.lines().skip(1).filter_map(|l| l.split_whitespace().next()).filter(|d| d.starts_with("/dev/") && !d.starts_with("/dev/dm-") && !d.starts_with("/dev/mapper/")) {
        let Ok(c) = std::ffi::CString::new(dev) else { continue };
        // SAFETY: swapoff(2) with a NUL-terminated path that lives for the call
        if unsafe { swapoff(c.as_ptr()) } != 0 {
            eprintln!("swap {dev}: not turned off now ({}): written over at the next start", std::io::Error::last_os_error());
            marked = true;
            continue;
        }
        let mut head = vec![0u8; 65536];
        let page = std::fs::File::open(dev).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head)).ok().and_then(|_| phai_luks::swap::header_page(&head));
        let Some(page) = page else {
            eprintln!("swap {dev}: off, its header not found: written over at the next start");
            marked = true;
            continue;
        };
        match phai_luks::swap::wipe(dev, page) {
            Ok(n) => println!("swap {dev}: off, {} MiB written over (memory from before the encryption); encrypted from the next start", n >> 20),
            Err(e) => {
                eprintln!("swap {dev}: off, writing over: {e}: again at the next start");
                marked = true;
            }
        }
    }
    if marked {
        let _ = std::fs::create_dir_all("/var/lib/phai-luks");
        if let Err(e) = linux::write_whole(phai_luks::swap::WIPE_MARK, b"swap written before the root was encrypted\n") {
            eprintln!("{}: {e}", phai_luks::swap::WIPE_MARK);
        }
    }
}

/// Everything written so far on the disks (sync(2)): the start is whole before it says so.
fn sync_all() {
    extern "C" {
        fn sync();
    }
    // SAFETY: sync(2) takes nothing and cannot fail
    unsafe { sync() };
}

fn cancel_files() -> Result<(), String> {
    linux::remove_journal(ESP).map_err(|e| format!("{ESP}: the journal: {e}"))?;
    let _ = std::fs::remove_file(format!("{ESP}/{HEADER_FILE}"));
    let _ = std::fs::File::open(ESP).and_then(|d| d.sync_all());
    service(false)
}

/// `encrypt-cancel`: only before anything moved (the boot has not made room yet): the files, the
/// service and the boot entries' `luks=` taken back.
pub fn cancel() -> Result<ExitCode, String> {
    let j = linux::read_journal(ESP).ok_or("nothing is going on")?;
    if j.stage != Stage::Shrink {
        return Err("the work has begun; it can be undone only by going on to the end and then decrypting".into());
    }
    run("/usr/local/bin/phai-install", &["boot-arg", "-luks"])?;
    cancel_files()?;
    let _ = std::fs::remove_file(STATUS);
    println!("cancelled: nothing on the disk was changed");
    Ok(ExitCode::SUCCESS)
}

/// `encrypt-status`: where it is, in one line (`PERMILLE SECONDS_LEFT DIRECTION STAGE`, or `none`).
pub fn show() -> Result<ExitCode, String> {
    match linux::read_journal(ESP) {
        Some(j) => {
            let left = std::fs::read_to_string(STATUS).ok().and_then(|s| s.split_whitespace().nth(1).and_then(|x| x.parse().ok())).unwrap_or(0u64);
            status(&j, left);
            print!("{}", std::fs::read_to_string(STATUS).unwrap_or_default());
        }
        None => println!("none"),
    }
    Ok(ExitCode::SUCCESS)
}

/// `encrypt-run` (the service): the chunks moved, then the end. Nothing going on: ends at once.
pub fn carry_on() -> Result<ExitCode, String> {
    let cmdline_luks = std::fs::read_to_string("/proc/cmdline").is_ok_and(|c| c.split_whitespace().any(|w| w.starts_with("luks=")));
    let mapped = sys::status(linux::ROOT).ok().flatten().is_some();
    let Some(j) = linux::read_journal(ESP) else {
        // the boot gave up making room, or the start was cut short: said, and luks= taken back
        // from the boot entries when the root is not encrypted
        let failed = format!("{ESP}/{FAILED}");
        if let Ok(why) = std::fs::read_to_string(&failed) {
            eprintln!("the encryption did not begin, nothing on the disk was changed: {}", why.trim());
            let _ = std::fs::write(STATUS, "0 0 encrypt failed\n");
            let _ = std::fs::remove_file(&failed);
        }
        if cmdline_luks && !mapped {
            eprintln!("this boot's luks= names no encrypted root (a start cut short): taken back from the boot entries");
            run("/usr/local/bin/phai-install", &["boot-arg", "-luks"])?;
        }
        if !mapped {
            let _ = std::fs::remove_file(format!("{ESP}/{HEADER_FILE}"));
        }
        service(false)?;
        return Ok(ExitCode::SUCCESS);
    };
    if j.stage == Stage::Shrink {
        if cmdline_luks {
            println!("waiting for the boot to make room (restart the machine)");
        } else {
            // the machine was restarted without luks= reaching the boot entries: nothing moved
            eprintln!("the encryption's start was cut short (this boot had no luks=); called off, nothing on the disk was changed: start it again");
            cancel_files()?;
            let _ = std::fs::write(STATUS, "0 0 encrypt failed\n");
        }
        return Ok(ExitCode::SUCCESS);
    }
    let begun = std::time::Instant::now();
    let first = j.done();
    let j = if j.stage == Stage::Move {
        println!("{}: {:.1} % done, going on", if j.direction == Direction::Encrypt { "encrypting" } else { "decrypting" }, first * 100.0);
        let mut last = std::time::Instant::now();
        let j = linux::run(ESP, |j| {
            // what is left at this run's own pace
            let done = j.done() - first;
            let left = if done > 0.0 { (begun.elapsed().as_secs_f64() / done * (1.0 - j.done())) as u64 } else { 0 };
            status(j, left);
            if last.elapsed().as_secs() >= 30 {
                last = std::time::Instant::now();
                println!("{:.1} %, about {} min left", j.done() * 100.0, left.div_ceil(60));
            }
        })
        .map_err(|e| format!("stopped (it goes on from here at the next start): {e}"))?;
        println!("every chunk moved in {} s", begun.elapsed().as_secs());
        j
    } else {
        j
    };
    if j.stage == Stage::Finish {
        status(&j, 0);
        match j.direction {
            Direction::Encrypt => finish_encrypt(&j)?,
            Direction::Decrypt => finish_decrypt(&j)?,
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// The header written in front of the data, without the requirement, read back from there;
/// then the files, phai-move and the service go.
fn finish_encrypt(j: &Journal) -> Result<(), String> {
    let path = format!("{ESP}/{HEADER_FILE}");
    let bytes = std::fs::read(&path).map_err(|e| format!("{path}: {e}"))?;
    let mut l = encrypt::check_header_file(&bytes, &j.luks_uuid).map_err(|e| e.to_string())?;
    let mut v = bytes;
    v.resize((SHIFT + 1024 * 1024) as usize, 0);
    encrypt::set_requirement(&mut l, &mut v, false).map_err(|e| e.to_string())?;
    v.truncate(SHIFT as usize);
    let part = linux::root_partition().map_err(|e| e.to_string())?;
    if linux::partuuid(part.trim_start_matches("/dev/")).map_err(|e| e.to_string())? != j.partuuid {
        return Err(format!("{part} is not the journal's partition"));
    }
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().write(true).open(&part).map_err(|e| format!("{part}: {e}"))?;
        f.write_all(&v).and_then(|_| f.sync_all()).map_err(|e| format!("{part}: {e}"))?;
    }
    let mut f = std::fs::File::open(&part).map_err(|e| format!("{part}: {e}"))?;
    let back = Luks::read(&mut f).map_err(|e| format!("{part}: the header written there does not read back: {e}"))?;
    if !back.header.uuid.eq_ignore_ascii_case(&j.luks_uuid) || !back.meta.config.requirements.is_empty() {
        return Err(format!("{part}: the header written there is not the one meant"));
    }
    cancel_files()?;
    let _ = sys::remove(linux::MOVE);
    sys::unlink_node(linux::MOVE);
    swaps_wiped();
    let _ = std::fs::write(STATUS, "1000 0 encrypt done\n");
    println!("{part} is encrypted (LUKS2 {})", j.luks_uuid);
    Ok(())
}

/// The file system grown back over the whole partition (the root's table first, then resize2fs
/// while it runs), the boot entries without `luks=`, the files, phai-move and the service gone.
fn finish_decrypt(j: &Journal) -> Result<(), String> {
    if sys::status(linux::ROOT).map_err(|e| e.to_string())?.is_none() {
        // the boot entries lost luks= already and the root is the partition itself: only the
        // file system's growing and the files are left
        let root = mounts().into_iter().rev().find(|m| m.1 == "/").map(|m| m.0).ok_or("no root in /proc/mounts")?;
        grow(&root);
        cancel_files()?;
        let _ = std::fs::write(STATUS, "1000 0 decrypt done\n");
        println!("{root} is no longer encrypted");
        return Ok(());
    }
    let part = linux::root_partition().map_err(|e| e.to_string())?;
    let dev = sys::dev_of(&part).map_err(|e| e.to_string())?;
    let whole = vec![(phai_luks::dm::Target { start: 0, length: j.part_bytes / 512, kind: "linear".into() }, Secret::new(format!("{dev} 0").into_bytes()))];
    sys::suspend(linux::ROOT).map_err(|e| e.to_string())?;
    let loaded = sys::load(linux::ROOT, &whole, false, false);
    sys::resume(linux::ROOT).map_err(|e| e.to_string())?;
    loaded.map_err(|e| e.to_string())?;
    grow(&format!("/dev/mapper/{}", linux::ROOT));
    run("/usr/local/bin/phai-install", &["boot-arg", "-luks"])?;
    cancel_files()?;
    let _ = sys::remove(linux::MOVE);
    sys::unlink_node(linux::MOVE);
    let _ = std::fs::write(STATUS, "1000 0 decrypt done\n");
    println!("{part} is no longer encrypted; from the next start it is used as it is");
    Ok(())
}

/// `decrypt-start`: the header copied into the file first (its place is written over), the
/// journal, phai-move from the root's key, the service; then the work begins at once.
pub fn decrypt(pass: Option<&Secret>) -> Result<ExitCode, String> {
    esp_ok()?;
    if linux::read_journal(ESP).is_some() {
        return Err("an encryption or decryption is already going on (phai-luks encrypt-status)".into());
    }
    let part = linux::root_partition().map_err(|_| "the root is not on /dev/mapper/phai-root: not encrypted by Phai")?;
    let mut t = sys::table(linux::ROOT, true).map_err(|e| e.to_string())?;
    if t.len() != 1 || t[0].0 != 0 {
        return Err("phai-root is not one encrypted mapping".into());
    }
    let (_, len, kind, params) = t.remove(0);
    if kind != "crypt" {
        return Err(format!("phai-root is {kind}"));
    }
    let mut p = params.into_bytes();
    let parsed = (|| {
        let text = std::str::from_utf8(&p).ok()?;
        let w: Vec<&str> = text.split_whitespace().collect();
        let key: Vec<u8> = (0..w.get(1)?.len()).step_by(2).map(|i| u8::from_str_radix(&w[1][i..i + 2], 16).ok()).collect::<Option<_>>()?;
        let sector = w.iter().find_map(|x| x.strip_prefix("sector_size:")).and_then(|x| x.parse().ok()).unwrap_or(512u32);
        Some((w.first()?.to_string(), Secret::new(key), w.get(2)?.parse::<u64>().ok()?, w.get(4)?.parse::<u64>().ok()?, sector))
    })();
    p.fill(0);
    let (cipher, key, iv, offset, sector) = parsed.ok_or("phai-root's table")?;
    if iv != 0 || offset * 512 != SHIFT || cipher != "aes-xts-plain64" {
        return Err(format!("this disk's data starts at {} bytes with IVs from {iv} ({cipher}): only Phai's layout ({SHIFT}, 0, aes-xts-plain64) is decrypted in place", offset * 512));
    }
    let mut f = std::fs::File::open(&part).map_err(|e| format!("{part}: {e}"))?;
    let mut head = vec![0u8; SHIFT as usize];
    f.read_at(0, &mut head).map_err(|e| format!("{part}: {e}"))?;
    let mut v = head.clone();
    v.resize((SHIFT + 1024 * 1024) as usize, 0);
    let mut l = Luks::read(&mut v).map_err(|e| format!("{part}: {e}"))?;
    if !l.verify_key(key.bytes()) {
        return Err("phai-root's key is not this header's".into());
    }
    // asked from a window: only with the disk's password (or its recovery key)
    if let Some(pass) = pass {
        let (_, k) = l.unlock(&mut v, pass.bytes(), &phai_luks::luks::Limits::for_this_machine()).map_err(|_| "the password is not this disk's: nothing was changed")?;
        if k.bytes() != key.bytes() {
            return Err("the password opens another key: nothing was changed".into());
        }
    }
    encrypt::set_requirement(&mut l, &mut v, true).map_err(|e| e.to_string())?;
    v.truncate(SHIFT as usize);
    let partuuid = linux::partuuid(part.trim_start_matches("/dev/")).map_err(|e| e.to_string())?;
    let part_bytes = size_of(&part)?;
    let fs_bytes = len * 512;
    let j = Journal { seq: 1, direction: Direction::Decrypt, stage: Stage::Move, partuuid, luks_uuid: l.header.uuid.to_ascii_lowercase(), part_bytes, fs_bytes, boundary: 0 };
    if Journal::parse(&j.to_text()).as_ref() != Some(&j) {
        return Err("this disk's sizes do not fit the journal".into());
    }
    linux::write_whole(&format!("{ESP}/{HEADER_FILE}"), &v).map_err(|e| format!("{ESP}/{HEADER_FILE}: {e}"))?;
    linux::JournalFiles::open(ESP).and_then(|mut f| f.write(&j)).map_err(|e| format!("{ESP}: the journal: {e}"))?;
    // phai-move only (phai-root is the running root)
    let dev = sys::dev_of(&part).map_err(|e| e.to_string())?;
    let mv = vec![(phai_luks::dm::Target { start: 0, length: fs_bytes / 512, kind: "crypt".into() }, phai_luks::dm::Crypt { cipher: &cipher, key: &key, iv_offset: 0, device: &dev, offset: SHIFT / 512, sector_size: sector, allow_discards: false }.params())];
    if sys::status(linux::MOVE).map_err(|e| e.to_string())?.is_none() {
        let (_, minor) = sys::create(linux::MOVE, &phai_luks::dm::luks_uuid(&j.luks_uuid, linux::MOVE)).map_err(|e| e.to_string())?;
        sys::load(linux::MOVE, &mv, true, false).and_then(|_| sys::resume(linux::MOVE)).map_err(|e| e.to_string())?;
        sys::link_node(linux::MOVE, minor).map_err(|e| e.to_string())?;
    }
    drop(key);
    service(true)?;
    sync_all();
    status(&j, 0);
    println!("decrypting {part} ({} chunks of {} MiB)", fs_bytes.div_ceil(CHUNK), CHUNK >> 20);
    carry_on()
}

/// `recovery-new`: the encrypted root's recovery key replaced (the old one lost or seen by someone):
/// the disk's password opens the header in front, the new key (its 48 digits) is added at priority
/// 2 first, then every other recovery keyslot is removed, so the disk never has none. Not while an
/// encryption or decryption goes on (the keys are then in the header file, which ends it anyway).
pub fn recovery_new(pass: &Secret, new: &Secret, kdf: phai_luks::luks::NewKdf) -> Result<ExitCode, String> {
    phai_luks::recovery::check(new.bytes()).map_err(|_| "the second line is not a recovery key (48 digits)")?;
    if linux::read_journal(ESP).is_some() {
        return Err("an encryption or decryption is going on: the recovery key is changed after it".into());
    }
    let part = linux::root_partition().map_err(|_| "the root is not on /dev/mapper/phai-root: not encrypted by Phai")?;
    let mut f = std::fs::OpenOptions::new().read(true).write(true).open(&part).map_err(|e| format!("{part}: {e}"))?;
    let mut l = Luks::read(&mut f).map_err(|e| format!("{part}: {e}"))?;
    let (slot, key) = l.unlock(&mut f, pass.bytes(), &phai_luks::luks::Limits::for_this_machine()).map_err(|_| "the password is not this disk's: nothing was changed")?;
    if l.meta.keyslots.iter().any(|k| k.id == slot && k.priority == 2) {
        return Err("that is the recovery key: type the disk's password".into());
    }
    let old: Vec<u32> = l.meta.keyslots.iter().filter(|k| k.priority == 2).map(|k| k.id).collect();
    let added = l.add_keyslot(&mut f, &key, new.bytes(), kdf, Some(2)).map_err(|e| e.to_string())?;
    for id in old {
        l.remove_keyslot(&mut f, id, false).map_err(|e| format!("the new key is in keyslot {added}, the old one in {id} could not be removed: {e}"))?;
    }
    f.sync_all().map_err(|e| format!("{part}: {e}"))?;
    println!("the recovery key replaced (keyslot {added})");
    Ok(ExitCode::SUCCESS)
}