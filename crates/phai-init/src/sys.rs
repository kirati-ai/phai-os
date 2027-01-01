//! PID 1 on Linux (docs/init.md, step 1).
//!
//! Rules this file keeps, because PID 1 ending is a kernel panic:
//! - no `unwrap` on anything from outside; every step's failure is logged and the boot goes on,
//!   as OpenRC's does;
//! - nothing is waited for without a limit: every boot step and every stop has a deadline;
//! - every child is reaped (waitpid(-1)), orphans of other programs too;
//! - if phai-init itself fails before the services are up (a panic, a step it cannot take), it
//!   hands the machine to the old init (`exec /sbin/init`: BusyBox init and OpenRC), the way back.

use crate::{splash_step_line, boot_times_text, splash_fail_line, FAILED, inittab_respawns, module_lines, modaliases, order, order_after, parse_boot_times, run_as, splash_line, splash_words, step, down_words, Backoff, RunAs, Service, Step, BOOT_TIMES, RUNLEVELS, SERVICES, SPLASH_DOWN, SPLASH_FIFO, SPLASH_READY, STATE};
use std::ffi::CString;
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[repr(C)]
struct SigSet([u64; 16]);
#[repr(C)]
struct Timespec {
    sec: i64,
    nsec: i64,
}

extern "C" {
    fn mount(src: *const u8, target: *const u8, fstype: *const u8, flags: u64, data: *const u8) -> i32;
    fn reboot(cmd: i32) -> i32;
    fn umount2(target: *const u8, flags: i32) -> i32;
    fn sigprocmask(how: i32, set: *const SigSet, old: *mut SigSet) -> i32;
    fn sigemptyset(set: *mut SigSet) -> i32;
    fn sigaddset(set: *mut SigSet, sig: i32) -> i32;
    fn sigtimedwait(set: *const SigSet, info: *mut [u8; 128], ts: *const Timespec) -> i32;
    fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
    fn kill(pid: i32, sig: i32) -> i32;
    fn setsid() -> i32;
    fn setgroups(n: usize, list: *const u32) -> i32;
    fn setgid(gid: u32) -> i32;
    fn setuid(uid: u32) -> i32;
    fn sync();
    fn mkfifo(path: *const u8, mode: u32) -> i32;
    fn getpid() -> i32;
    fn getppid() -> i32;
    fn prctl(option: i32, a: u64, b: u64, c: u64, d: u64) -> i32;
    fn execv(path: *const u8, argv: *const *const u8) -> i32;
    fn swapon(path: *const u8, flags: i32) -> i32;
}

const SIGHUP: i32 = 1;
const SIGINT: i32 = 2;
const SIGKILL: i32 = 9;
const SIGUSR1: i32 = 10;
const SIGUSR2: i32 = 12;
const SIGTERM: i32 = 15;
const SIGCHLD: i32 = 17;
const SIGPWR: i32 = 30;
const SIG_BLOCK: i32 = 0;
const SIG_SETMASK: i32 = 2;
const WNOHANG: i32 = 1;
const MS_RDONLY: u64 = 1;
const MS_NOSUID: u64 = 2;
const MS_NODEV: u64 = 4;
const MS_NOEXEC: u64 = 8;
const MS_REMOUNT: u64 = 32;
const MS_BIND: u64 = 4096;
const RB_AUTOBOOT: i32 = 0x0123_4567;
const RB_HALT: i32 = 0xcdef_0123_u32 as i32;
const RB_POWER_OFF: i32 = 0x4321_fedc;
/// Ctrl+Alt+Del sends SIGINT to PID 1 instead of rebooting at once.
const RB_DISABLE_CAD: i32 = 0;

/// How each task's last asked-for run ended ([`crate::task_ended`]).
const TASKS: &str = "/run/phai-init/tasks";
const PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

fn c(s: &str) -> CString {
    CString::new(s).unwrap_or_default()
}

fn uptime() -> f64 {
    std::fs::read_to_string("/proc/uptime").ok().and_then(|s| s.split_whitespace().next().and_then(|x| x.parse().ok())).unwrap_or(0.0)
}

/// To the kernel's log (dmesg; the console shows it only when it is above the quiet level) and to
/// /run/phai-init/log (later also /var/log/phai-init.log).
pub fn log(s: &str) {
    use std::os::unix::fs::OpenOptionsExt;
    let line = format!("[{:8.3}] {s}\n", uptime());
    if let Ok(mut k) = std::fs::OpenOptions::new().write(true).open("/dev/kmsg") {
        let _ = k.write_all(format!("<6>phai-init: {s}\n").as_bytes());
    }
    for p in [format!("{STATE}/log"), "/var/log/phai-init.log".into()] {
        // O_NONBLOCK: a pipe that nobody reads in the log's place must not hold the whole start (a trial's own did)
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).custom_flags(0o4000).open(&p) {
            let _ = f.write_all(line.as_bytes());
        }
    }
}

fn mounted(target: &str) -> bool {
    std::fs::read_to_string("/proc/mounts").map(|m| m.lines().any(|l| l.split_whitespace().nth(1) == Some(target))).unwrap_or(false)
}

/// `path` (/tmp, /var/tmp) made nosuid,nodev (crate::sticky_plan): bound onto itself when it is a
/// plain folder, then remounted. A link in its place is left alone (mounting would follow it);
/// a failure is logged and the boot goes on (the folder works as before).
fn sticky(path: &str) {
    if std::fs::symlink_metadata(path).map(|m| !m.file_type().is_dir()).unwrap_or(true) {
        log(&format!("{path}: not a folder, left as it is"));
        return;
    }
    let p = c(path);
    for _ in 0..2 {
        let info = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
        if info.is_empty() {
            // without the list it cannot tell whether a bind is already there: none stacked blind
            log(&format!("{path}: /proc/self/mountinfo unreadable, left as it is"));
            return;
        }
        // SAFETY: mount(2) with a NUL-terminated path that lives for the call.
        let r = match crate::sticky_plan(&info, path) {
            crate::Sticky::Fine => return,
            crate::Sticky::Bind => unsafe { mount(p.as_ptr() as _, p.as_ptr() as _, std::ptr::null(), MS_BIND, std::ptr::null()) },
            crate::Sticky::Remount { ro, noexec } => {
                let flags = MS_REMOUNT | MS_BIND | MS_NOSUID | MS_NODEV | if ro { MS_RDONLY } else { 0 } | if noexec { MS_NOEXEC } else { 0 };
                let r = unsafe { mount(std::ptr::null(), p.as_ptr() as _, std::ptr::null(), flags, std::ptr::null()) };
                if r == 0 {
                    return;
                }
                r
            }
        };
        if r != 0 {
            log(&format!("{path} nosuid,nodev: {}", std::io::Error::last_os_error()));
            return;
        }
    }
}

fn mount_fs(fstype: &str, target: &str, flags: u64, data: &str) {
    if mounted(target) {
        return;
    }
    let _ = std::fs::create_dir_all(target);
    let (s, t, f, d) = (c(fstype), c(target), c(fstype), c(data));
    // SAFETY: mount(2) with NUL-terminated strings that live for the call.
    let r = unsafe { mount(s.as_ptr() as _, t.as_ptr() as _, f.as_ptr() as _, flags, if data.is_empty() { std::ptr::null() } else { d.as_ptr() as _ }) };
    if r != 0 {
        log(&format!("mount {fstype} on {target}: {}", std::io::Error::last_os_error()));
    }
}

fn remount(target: &str, ro: bool) -> bool {
    let t = c(target);
    // SAFETY: as above; a remount needs no source or type.
    unsafe { mount(std::ptr::null(), t.as_ptr() as _, std::ptr::null(), MS_REMOUNT | if ro { MS_RDONLY } else { 0 }, std::ptr::null()) == 0 }
}

fn root_is_ro() -> bool {
    std::fs::read_to_string("/proc/mounts")
        .map(|m| m.lines().any(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            f.len() > 3 && f[1] == "/" && f[0] != "rootfs" && f[3].split(',').any(|o| o == "ro")
        }))
        .unwrap_or(false)
}

/// Runs a command to its end, at most `limit`; output to `log`. A command still running at the
/// limit is killed (its whole group).
fn board_is_local() {
    use phai_sys::board_clock::{offset_here, tell_local};
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    if let Err(e) = tell_local(offset_here(now)) {
        eprintln!("phai-init: the clock in local time: {e}");
    }
}

fn run(cmd: &str, limit: Duration, logfile: &str) -> bool {
    let out = std::fs::OpenOptions::new().create(true).append(true).open(logfile).ok();
    let mut command = Command::new("/bin/sh");
    command.args(["-c", cmd]).env_clear().env("PATH", PATH).stdin(Stdio::null());
    match out.as_ref().and_then(|f| f.try_clone().ok().zip(f.try_clone().ok())) {
        Some((o, e)) => {
            command.stdout(o).stderr(e);
        }
        None => {
            command.stdout(Stdio::null()).stderr(Stdio::null());
        }
    }
    child_setup(&mut command);
    let Ok(mut child) = command.spawn() else {
        log(&format!("cannot start: {cmd}"));
        return false;
    };
    let until = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(s)) => return s.success(),
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                // SAFETY: kill(2) to the command's own process group (it called setsid).
                unsafe { kill(-(child.id() as i32), SIGKILL) };
                let _ = child.wait();
                log(&format!("gave up after {} s: {cmd}", limit.as_secs()));
                return false;
            }
        }
    }
}

/// What every child gets between fork and exec: no blocked signals (PID 1 blocks them for
/// itself), and a session of its own (so it can be stopped as a group).
fn child_setup(cmd: &mut Command) {
    child_setup_as(cmd, None);
}

/// As `child_setup`, and as `who` when given (a service's `user =`): its groups, then its gid,
/// then its uid, so it cannot become root again.
fn child_setup_as(cmd: &mut Command, who: Option<RunAs>) {
    // SAFETY: only async-signal-safe calls: sigemptyset, sigprocmask, setsid, setgroups, setgid,
    // setuid, on values made before the fork.
    unsafe {
        cmd.pre_exec(move || {
            let mut s = SigSet([0; 16]);
            sigemptyset(&mut s);
            sigprocmask(SIG_SETMASK, &s, std::ptr::null_mut());
            setsid();
            if let Some(w) = &who {
                if setgroups(w.groups.len(), w.groups.as_ptr()) != 0 || setgid(w.gid) != 0 || setuid(w.uid) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
}

const STEP_LOG: &str = "/run/phai-init/boot.log";

/// The boot screen (desktop/HANDOFF.md; the owner: "สกรีน สีเขียวๆ แล้วมี progress bar ว่าโหลดได้กี่ %"):
/// phai-splash, started once a graphics card is there, told how far the boot is through
/// SPLASH_FIFO. Drawing is never done by PID 1 itself: if the splash fails, the boot goes on.
struct Splash {
    started: bool,
    /// Off with `nosplash` on the kernel's command line, or when there is no phai-splash.
    off: bool,
}

const SPLASH: &str = "/usr/local/bin/phai-splash";

impl Splash {
    fn new() -> Splash {
        let cmdline = std::fs::read_to_string("/proc/cmdline").unwrap_or_default();
        let off = cmdline.split_whitespace().any(|w| w == "nosplash") || !std::path::Path::new(SPLASH).exists();
        if !off {
            let _ = std::fs::remove_file(SPLASH_FIFO);
            let f = c(SPLASH_FIFO);
            // SAFETY: mkfifo(3) with a NUL-terminated path.
            unsafe { mkfifo(f.as_ptr() as _, 0o600) };
        }
        Splash { started: false, off }
    }

    /// Started when the first graphics card is there (its driver loads during the boot).
    fn start_when_ready(&mut self) {
        // any card: with UEFI the firmware's is card0 and the real driver's card1 (phai-splash picks)
        let any_card = std::fs::read_dir("/dev/dri").is_ok_and(|d| d.flatten().any(|e| e.file_name().to_string_lossy().starts_with("card")));
        if self.off || self.started || !any_card {
            return;
        }
        let mut cmd = Command::new(SPLASH);
        cmd.env_clear().env("PATH", PATH).stdin(Stdio::null()).stdout(Stdio::null());
        match std::fs::OpenOptions::new().create(true).append(true).open("/run/phai-init/splash.log") {
            Ok(f) => {
                cmd.stderr(f);
            }
            Err(_) => {
                cmd.stderr(Stdio::null());
            }
        }
        child_setup(&mut cmd);
        match cmd.spawn() {
            Ok(ch) => {
                log(&format!("phai-splash started ({}) at {:.2} s", ch.id(), uptime()));
                self.started = true;
            }
            Err(e) => {
                log(&format!("phai-splash: {e}"));
                self.off = true;
            }
        }
    }

    /// The shutdown screen (`phai-splash --down KIND`), when there is a splash and a screen: started
    /// before the services stop, so phai-display gives it the screen instead of closing it
    /// ([`SPLASH_DOWN`]). Waits at most 3 s for its first picture; its pid is spared by killprocs.
    fn down(kind: &str) -> Option<i32> {
        let cmdline = std::fs::read_to_string("/proc/cmdline").unwrap_or_default();
        let any_card = std::fs::read_dir("/dev/dri").is_ok_and(|d| d.flatten().any(|e| e.file_name().to_string_lossy().starts_with("card")));
        if cmdline.split_whitespace().any(|w| w == "nosplash") || !std::path::Path::new(SPLASH).exists() || !any_card {
            return None;
        }
        let _ = std::fs::create_dir_all("/run/phai-init");
        let _ = std::fs::remove_file(SPLASH_READY);
        let _ = std::fs::remove_file(crate::SPLASH_SHOWN);
        if !std::path::Path::new(SPLASH_FIFO).exists() {
            let f = c(SPLASH_FIFO);
            // SAFETY: mkfifo(3) with a NUL-terminated path.
            unsafe { mkfifo(f.as_ptr() as _, 0o600) };
        }
        let mut cmd = Command::new(SPLASH);
        cmd.args(["--down", kind]).env_clear().env("PATH", PATH).stdin(Stdio::null()).stdout(Stdio::null());
        match std::fs::OpenOptions::new().create(true).append(true).open("/run/phai-init/splash.log") {
            Ok(f) => {
                cmd.stderr(f);
            }
            Err(_) => {
                cmd.stderr(Stdio::null());
            }
        }
        child_setup(&mut cmd);
        let pid = match cmd.spawn() {
            Ok(ch) => ch.id() as i32,
            Err(e) => {
                log(&format!("phai-splash --down: {e}"));
                return None;
            }
        };
        SPARE.store(pid, std::sync::atomic::Ordering::Relaxed);
        let t = Instant::now();
        while !std::path::Path::new(SPLASH_READY).exists() && t.elapsed() < Duration::from_secs(3) {
            if reap_all().0.iter().any(|(p, _)| *p == pid) {
                log("phai-splash --down ended at once");
                SPARE.store(0, std::sync::atomic::Ordering::Relaxed);
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = std::fs::write(SPLASH_DOWN, kind);
        log(&format!("phai-splash --down {kind} ({pid}) ready in {} ms", t.elapsed().as_millis()));
        Some(pid)
    }

    /// A line to the splash; nothing when it is not reading (not started, ended).
    fn say(&self, line: &str) {
        if !self.started {
            return;
        }
        use std::os::unix::fs::OpenOptionsExt;
        if let Ok(mut f) = std::fs::OpenOptions::new().write(true).custom_flags(0o4000).open(SPLASH_FIFO) {
            let _ = f.write_all(line.as_bytes());
        }
    }
}

/// fstab's swaps turned on (swapon(2)), in place of BusyBox's `swapon -a`: each found by UUID,
/// label or path (phai_initramfs::swap), its header read first, and Phai's note written in it (the
/// root's mount as it is now: `Stamp`), which the initramfs checks before restoring an image. A hibernation image still in it
/// was not restored by this boot (none tried: `noresume`, another boot entry, the swap not there
/// in time) and never can be now that the root is read-write: restoring it later would put back a
/// machine whose disk has changed under it. So its swap's own signature is put back (the image
/// set aside, as the kernel does when it reads one) before the swap is turned on, and the log
/// says so. Already on: left. A line it cannot read is left to BusyBox's `swapon -a`, the way back.
/// The swap partition `path` mapped as /dev/mapper/phai-swap (phai-swapN after the first) with
/// a new random key (phai_luks::swap), a swap header written on the mapping: its path.
/// None when it is mapped already (an earlier step of this boot turned it on).
fn crypt_swap(path: &str, page: usize, n: usize) -> Result<Option<String>, String> {
    use std::io::Write;
    let name = if n == 0 { "phai-swap".to_string() } else { format!("phai-swap{n}") };
    if std::path::Path::new(&format!("/dev/mapper/{name}")).exists() {
        return Ok(None);
    }
    if std::path::Path::new(phai_luks::swap::WIPE_MARK).exists() {
        // what went to it before the root was encrypted, written over once, its own header kept
        let t = Instant::now();
        let n = phai_luks::swap::wipe(path, page as u64).map_err(|e| format!("wiping: {e}"))?;
        log(&format!("swap {path}: {} MiB written over in {} ms (it held memory from before the disk was encrypted)", n >> 20, t.elapsed().as_millis()));
    }
    let (dev, bytes, fresh) = phai_luks::swap::map(path, &name, page as u64).map_err(|e| e.to_string())?;
    if !fresh {
        return Ok(None);
    }
    // the header's UUID (not a secret): from the kernel's random too
    let mut u = [0u8; 16];
    u.copy_from_slice(phai_luks::Secret::random(16).map_err(|e| e.to_string())?.bytes());
    let head = phai_initramfs::swap::make(page, bytes / page as u64, phai_initramfs::swap::uuid_v4(u), "phai-swap-crypt").map_err(|e| format!("{e:?}"))?;
    let mut f = std::fs::OpenOptions::new().write(true).open(&dev).map_err(|e| format!("{dev}: {e}"))?;
    f.write_all(&head).and_then(|_| f.sync_all()).map_err(|e| format!("{dev}: {e}"))?;
    Ok(Some(dev))
}

fn swaps_on() {
    use phai_initramfs::swap;
    let fstab = std::fs::read_to_string("/etc/fstab").unwrap_or_default();
    let lines = crate::fstab_swaps(&fstab);
    if lines.is_empty() {
        return;
    }
    let page = swap::page_size();
    // the root's superblock now that it is read-write (/proc/mounts names its device)
    let root = std::fs::read_to_string("/proc/mounts").ok().and_then(|m| {
        m.lines().find_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.len() > 2 && f[1] == "/" && f[0].starts_with("/dev/")).then(|| f[0].to_string())
        })
    });
    let root: Option<Vec<u8>> = root.and_then(|d| {
        let mut h = vec![0u8; 2048];
        std::fs::File::open(d).and_then(|mut f| f.read_exact(&mut h)).ok().map(|_| h)
    });
    let mut left = false;
    let encrypted_root = std::path::Path::new("/dev/mapper/phai-root").exists();
    let mut crypted = 0;
    for l in lines {
        let path = match swap::Spec::parse(&l.spec) {
            Some(swap::Spec::Path(p)) => p,
            Some(spec) => match swap::find(std::path::Path::new("/sys/class/block"), std::path::Path::new("/dev"), &spec, page) {
                Some(f) => format!("/dev/{}", f.name),
                None => {
                    log(&format!("swap {}: not found", l.spec));
                    continue;
                }
            },
            None => {
                left = true;
                continue;
            }
        };
        let active = crate::active_swaps(&std::fs::read_to_string("/proc/swaps").unwrap_or_default());
        if active.contains(&path) {
            continue;
        }
        let mut head = vec![0u8; page];
        let mut f = match std::fs::OpenOptions::new().read(true).write(true).open(&path) {
            Ok(f) => f,
            Err(e) => {
                log(&format!("swap {path}: {e}"));
                continue;
            }
        };
        if let Err(e) = f.read_exact(&mut head) {
            log(&format!("swap {path}: {e}"));
            continue;
        }
        let Some(info) = swap::read(&head) else {
            log(&format!("swap {path}: no swap signature: left off"));
            continue;
        };
        let page_len = info.page;
        let mut changed = false;
        if info.sig == swap::Sig::Hibernated {
            // the header page only: the image's own pages are free swap from now on
            swap::restore(&mut head[..page_len]);
            changed = true;
        }
        // Phai's note: the root as this boot made it read-write, so a later boot restores an
        // image only onto the same, unchanged root (phai_initramfs::swap::verdict)
        let note = root.as_deref().and_then(swap::Stamp::of_root);
        if swap::Stamp::read(&head) != note {
            swap::Stamp::write(&mut head[..page_len], note.as_ref());
            changed = true;
        }
        if changed {
            use std::io::{Seek, SeekFrom};
            let r = f.seek(SeekFrom::Start(0)).and_then(|_| f.write_all(&head[..page_len])).and_then(|_| f.sync_all());
            match (r, info.sig) {
                (Ok(()), swap::Sig::Hibernated) => log(&format!("swap {path}: a hibernation image that this boot did not restore was set aside (it cannot be restored once the disk is in use)")),
                (Ok(()), _) => {}
                (Err(e), swap::Sig::Hibernated) => {
                    log(&format!("swap {path}: a hibernation image is in it and could not be set aside ({e}): left off"));
                    continue;
                }
                // without the note a later image is left to the kernel, as on any Linux
                (Err(e), _) => log(&format!("swap {path}: its note could not be written: {e}")),
            }
        }
        drop(f);
        // an encrypted root: the swap only through dm-crypt with this boot's own key, or not at all
        // (memory written to it in the clear would outlive the machine being off)
        let (on, how) = if encrypted_root {
            match crypt_swap(&path, page_len, crypted) {
                Ok(Some(dev)) => {
                    crypted += 1;
                    (dev, " (encrypted with a key of this boot)")
                }
                // on already, through its mapping
                Ok(None) => {
                    crypted += 1;
                    continue;
                }
                Err(e) => {
                    log(&format!("swap {path}: not encrypted ({e}): left off, as the root is encrypted"));
                    continue;
                }
            }
        } else {
            (path.clone(), "")
        };
        let cp = c(&on);
        // SAFETY: swapon(2) with a NUL-terminated path that lives for the call, and its flags.
        if unsafe { swapon(cp.as_ptr() as _, crate::swap_flags(&l)) } != 0 {
            let e = std::io::Error::last_os_error();
            // EBUSY: on already
            if e.raw_os_error() != Some(16) {
                log(&format!("swap {on}: {e}"));
            }
        } else {
            log(&format!("swap {path}: on{how}"));
        }
    }
    if crypted > 0 {
        let _ = std::fs::remove_file(phai_luks::swap::WIPE_MARK);
    }
    if left {
        run("swapon -a", Duration::from_secs(30), STEP_LOG);
    }
}

/// The builtin steps: what OpenRC's scripts of the same names do.
fn builtin(name: &str) {
    let t = |s: u64| Duration::from_secs(s);
    match name {
        "devfs" => {
            mount_fs("devtmpfs", "/dev", MS_NOSUID | MS_NOEXEC, "mode=0755,size=10240k");
            mount_fs("devpts", "/dev/pts", MS_NOSUID | MS_NOEXEC, "gid=5,mode=0620,ptmxmode=0000");
            mount_fs("tmpfs", "/dev/shm", MS_NOSUID | MS_NODEV | MS_NOEXEC, "mode=1777");
            mount_fs("mqueue", "/dev/mqueue", MS_NOSUID | MS_NODEV | MS_NOEXEC, "");
            for (l, to) in [("/dev/fd", "/proc/self/fd"), ("/dev/stdin", "/proc/self/fd/0"), ("/dev/stdout", "/proc/self/fd/1"), ("/dev/stderr", "/proc/self/fd/2")] {
                if std::fs::symlink_metadata(l).is_err() {
                    let _ = std::os::unix::fs::symlink(to, l);
                }
            }
        }
        "dmesg" => {
            let _ = std::fs::write("/proc/sys/kernel/printk", "1");
        }
        "mdev" => {
            if std::path::Path::new("/proc/sys/kernel/hotplug").exists() {
                let _ = std::fs::write("/proc/sys/kernel/hotplug", "/sbin/mdev");
            }
            run("/sbin/mdev -s", t(60), STEP_LOG);
        }
        "hwdrivers" => {
            let mut found = Vec::new();
            walk_modalias("/sys/devices", &mut found, 0);
            let aliases = modaliases(found.iter().map(String::as_str));
            for chunk in aliases.chunks(64) {
                let list: Vec<String> = chunk.iter().map(|a| format!("'{}'", a.replace('\'', ""))).collect();
                run(&format!("modprobe -b -a -q -- {}", list.join(" ")), t(60), STEP_LOG);
            }
        }
        "hwclock" => {
            // UTC unless the machine says local (/etc/phai/clock) or, when it says nothing,
            // Windows is on a disk (it keeps the clock local). `-l` also tells the kernel, so its
            // 11-minute writes after phai-ntp keep the clock local too. What was decided is left in
            // /run/phai-clock for phai-install to keep on the installed system.
            let conf = std::fs::read_to_string("/etc/phai/clock").unwrap_or_default();
            let local = crate::hwclock_local(&conf).unwrap_or_else(phai_sys::board_clock::windows_on_disks);
            if ["/dev/rtc", "/dev/rtc0", "/dev/misc/rtc"].iter().any(|p| std::path::Path::new(p).exists()) {
                run(if local { "hwclock -l -s" } else { "hwclock -u -s" }, t(10), STEP_LOG);
            } else if local {
                // Phai Kernel reads the board itself, as UTC, and is told
                board_is_local();
            }
            let _ = std::fs::write("/run/phai-clock", if local { "local\n" } else { "utc\n" });
        }
        "modules" => {
            let mut text = std::fs::read_to_string("/etc/modules").unwrap_or_default();
            for dir in ["/etc/modules-load.d", "/lib/modules-load.d", "/usr/lib/modules-load.d"] {
                let mut files: Vec<_> = std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
                files.sort();
                for f in files.iter().filter(|f| f.extension().is_some_and(|e| e == "conf")) {
                    text.push('\n');
                    text.push_str(&std::fs::read_to_string(f).unwrap_or_default());
                }
            }
            for m in module_lines(&text) {
                let quoted: Vec<String> = m.iter().map(|w| format!("'{}'", w.replace('\'', ""))).collect();
                run(&format!("modprobe -q {}", quoted.join(" ")), t(30), STEP_LOG);
            }
        }
        "sysctl" => {
            let mut files = vec!["/etc/sysctl.conf".to_string()];
            for dir in ["/usr/lib/sysctl.d", "/etc/sysctl.d"] {
                let mut v: Vec<String> = std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.path().to_string_lossy().into_owned()).filter(|p| p.ends_with(".conf")).collect()).unwrap_or_default();
                v.sort();
                files.extend(v);
            }
            for f in files.iter().filter(|f| std::path::Path::new(f).exists()) {
                run(&format!("sysctl -q -p '{f}'"), t(10), STEP_LOG);
            }
        }
        "hostname" => {
            let h = std::fs::read_to_string("/etc/hostname").ok().and_then(|s| s.split_whitespace().next().map(str::to_string)).unwrap_or_else(|| "localhost".into());
            let _ = std::fs::write("/proc/sys/kernel/hostname", h);
        }
        "fsck" => {
            if root_is_ro() {
                let dev = std::fs::read_to_string("/proc/mounts").ok().and_then(|m| m.lines().find(|l| l.split_whitespace().nth(1) == Some("/")).and_then(|l| l.split_whitespace().next().map(str::to_string)));
                if let Some(d) = dev.filter(|d| d.starts_with("/dev/")) {
                    run(&format!("fsck -p -T '{d}'"), t(600), STEP_LOG);
                }
            }
            // the other file systems of fstab (the root left out: -R)
            run("fsck -A -R -T -p", t(600), STEP_LOG);
        }
        "root" => {
            if root_is_ro() && !remount("/", false) {
                log(&format!("/ stays read-only: {}", std::io::Error::last_os_error()));
            }
        }
        "swap" => swaps_on(),
        "localmount" => {
            // by init itself: หนามไผ่ lets the program that begins the machine mount over the system's folders, not a tool anyone may call
            let (lines, mut left) = crate::fstab_mounts(&std::fs::read_to_string("/etc/fstab").unwrap_or_default());
            for m in lines.iter().filter(|m| !mounted(&m.target)) {
                let (s, at, f) = (c(&m.spec), c(&m.target), c(&m.fstype));
                // SAFETY: mount(2) with NUL-terminated strings that live for the call.
                if unsafe { mount(s.as_ptr() as _, at.as_ptr() as _, f.as_ptr() as _, m.flags, std::ptr::null()) } != 0 {
                    log(&format!("mount {} on {}: {}; left to mount -a", m.spec, m.target, std::io::Error::last_os_error()));
                    left = true;
                }
            }
            if left {
                run("mount -a", t(60), STEP_LOG);
            }
            // a swap file needs its file system; a system whose runlevels have no `swap` (one
            // installed before it) has its swaps turned on here as before
            swaps_on();
        }
        "bootmisc" => {
            let _ = std::fs::create_dir_all("/run/lock");
            for (l, to) in [("/var/run", "/run"), ("/var/lock", "/run/lock")] {
                if std::fs::symlink_metadata(l).is_err() {
                    let _ = std::os::unix::fs::symlink(to, l);
                }
            }
            for d in ["/tmp", "/var/tmp"] {
                let _ = std::fs::create_dir_all(d);
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o1777));
                sticky(d);
            }
            let _ = std::fs::write("/run/utmp", b"");
            let _ = std::fs::OpenOptions::new().create(true).append(true).open("/var/log/wtmp");
        }
        "seedrng" => {
            run("seedrng", t(10), STEP_LOG);
        }
        "networking" => {
            run("ifup -a", t(90), STEP_LOG);
        }
        "local" => {
            let mut v: Vec<_> = std::fs::read_dir("/etc/local.d").map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
            v.sort();
            for p in v.iter().filter(|p| p.extension().is_some_and(|e| e == "start")) {
                run(&format!("'{}'", p.display()), t(120), "/var/log/local.log");
            }
        }
        "killprocs" => {
            // every process but PID 1, and but the shutdown screen (it holds the screen to the end:
            // if it went, the kernel would show its text console)
            let spare = SPARE.load(std::sync::atomic::Ordering::Relaxed);
            kill_all_but(spare, SIGTERM);
            let until = Instant::now() + t(3);
            while Instant::now() < until && (if spare > 0 { others_left(spare) } else { reap_all().1 }) {
                reap_all();
                std::thread::sleep(Duration::from_millis(50));
            }
            kill_all_but(spare, SIGKILL);
            std::thread::sleep(Duration::from_millis(200));
            reap_all();
        }
        "mount-ro" => {
            // SAFETY: sync(2) takes nothing.
            unsafe { sync() };
            run("swapoff -a", t(30), "/dev/null");
            // The disks' file systems, innermost first; the kernel's own (/proc, /sys, /dev,
            // /run) stay: they hold nothing to lose and are needed to the end.
            let mounts = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
            let keep = ["proc", "sysfs", "devtmpfs", "devpts", "tmpfs", "mqueue", "securityfs", "debugfs", "tracefs", "pstore", "cgroup", "cgroup2", "efivarfs", "rootfs"];
            let mut targets: Vec<String> = mounts
                .lines()
                .filter_map(|l| {
                    let f: Vec<&str> = l.split_whitespace().collect();
                    (f.len() > 2 && f[1] != "/" && !keep.contains(&f[2])).then(|| f[1].replace("\\040", " "))
                })
                .collect();
            targets.sort_by_key(|t| std::cmp::Reverse(t.matches('/').count()));
            for tgt in &targets {
                let ct = c(tgt);
                // SAFETY: umount2(2) with a NUL-terminated path.
                if unsafe { umount2(ct.as_ptr() as _, 0) } != 0 && !remount(tgt, true) {
                    log(&format!("{tgt} neither unmounted nor read-only: {}", std::io::Error::last_os_error()));
                }
            }
            // The root read-only, tried a few times while the last writes settle.
            let mut done = false;
            for _ in 0..10 {
                // SAFETY: sync(2).
                unsafe { sync() };
                if remount("/", true) {
                    done = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(300));
            }
            log(if done { "/ is read-only: clean for the reboot" } else { "/ could not be made read-only: the journal will recover it at the next boot" });
        }
        _ => {} // savecache: for a CD's diskless system only
    }
}

fn walk_modalias(dir: &str, out: &mut Vec<String>, depth: u32) {
    if depth > 12 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        let p = e.path();
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            walk_modalias(&p.to_string_lossy(), out, depth + 1);
        } else if e.file_name() == "modalias" {
            if let Ok(s) = std::fs::read_to_string(&p) {
                out.push(s);
            }
        }
    }
}

/// Reaps every child that has ended; returns their pids and whether any child is left.
/// The shutdown screen's pid (phai-splash --down), spared by `killprocs`; 0 when there is none.
static SPARE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// The pids in /proc but 1, this one and `spare`.
fn other_pids(spare: i32) -> Vec<i32> {
    // SAFETY: getpid(2) takes nothing.
    let me = unsafe { getpid() };
    std::fs::read_dir("/proc").map(|d| d.flatten().filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok()).filter(|&p| p > 1 && p != me && p != spare).collect()).unwrap_or_default()
}

/// `sig` to every process: kill(-1) when nothing is spared, else to each but `spare` (kernel
/// threads ignore it, as with kill(-1)).
fn kill_all_but(spare: i32, sig: i32) {
    if spare <= 0 {
        // SAFETY: kill(2) to every process but PID 1 (and ourselves).
        unsafe { kill(-1, sig) };
        return;
    }
    for p in other_pids(spare) {
        // SAFETY: kill(2) to one process.
        unsafe { kill(p, sig) };
    }
}

/// Whether a process that is not a kernel thread is left besides `spare` (kernel threads have no
/// command line).
fn others_left(spare: i32) -> bool {
    other_pids(spare).into_iter().any(|p| std::fs::read(format!("/proc/{p}/cmdline")).is_ok_and(|c| !c.is_empty()))
}

/// The children that ended (pid, whether it went well: exit code 0), and whether any are left.
fn reap_all() -> (Vec<(i32, bool)>, bool) {
    let mut done = Vec::new();
    loop {
        let mut st = 0;
        // SAFETY: waitpid(2) writes one int.
        let pid = unsafe { waitpid(-1, &mut st, WNOHANG) };
        if pid > 0 {
            done.push((pid, st == 0));
            continue;
        }
        // 0: children left, none ended; -1 (ECHILD): no children at all
        return (done, pid == 0);
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Phai(Service),
    /// A respawn line of /etc/inittab (a getty).
    Getty(String),
    /// Alpine's OpenRC script, started and stopped through openrc-run.
    OpenRc,
    /// A boot step phai-init does itself (`devfs`, `networking`, `local`...): done once, shown
    /// in the status so `rc-status` and จัดการเซิร์ฟเวอร์ see it.
    Builtin,
}

#[derive(Debug, Clone, PartialEq)]
enum State {
    Running,
    Waiting,
    Stopped,
    Broken,
    Done,
    Failed,
}

struct Svc {
    name: String,
    kind: Kind,
    pid: Option<i32>,
    state: State,
    backoff: Backoff,
    restarts: u32,
    next: Option<Instant>,
    /// When it was sent SIGTERM by a stop or a restart, until its process has ended
    stopping: Option<Instant>,
    /// Asked to restart: the old process ending is not a fall
    restarting: bool,
}

struct Init {
    svcs: Vec<Svc>,
    begun: Instant,
    ctl: Option<std::fs::File>,
    /// Phai services a reload stopped because they left their runlevels (or their file went):
    /// started again when a reload finds them wanted once more (seen 2026-12-08: phai-smb turned
    /// off and on again from จัดการเซิร์ฟเวอร์ stayed stopped). One stopped by `phai-init stop`
    /// is not here, and stays stopped.
    left: Vec<String>,
    /// How many times a task has ended since the boot (the number in tasks/NAME).
    runs: u64,
}

impl Init {
    fn spawn(&mut self, i: usize) {
        let now = self.begun.elapsed().as_secs_f64();
        let s = &mut self.svcs[i];
        let mut who: Option<RunAs> = None;
        let (cmd, logfile, env): (String, String, Vec<(String, String)>) = match &s.kind {
            Kind::Phai(svc) => {
                if let Some(u) = &svc.user {
                    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
                    let group = std::fs::read_to_string("/etc/group").unwrap_or_default();
                    match run_as(&passwd, &group, u) {
                        Some(r) => who = Some(r),
                        None => {
                            // not as root by mistake: not started at all
                            log(&format!("{}: no user {u}; not started", s.name));
                            s.state = State::Broken;
                            return;
                        }
                    }
                }
                if let Some(w) = &svc.wait {
                    let until = Instant::now() + Duration::from_secs(10);
                    while !std::path::Path::new(w).exists() && Instant::now() < until {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
                for b in &svc.before {
                    if !run(b, Duration::from_secs(60), &svc.log) {
                        log(&format!("{}: before step failed: {b}", s.name));
                    }
                }
                (svc.run.clone(), svc.log.clone(), svc.env.clone())
            }
            Kind::Getty(cmd) => (cmd.clone(), "/dev/null".into(), vec![("TERM".into(), "linux".into())]),
            Kind::Builtin => return,
            Kind::OpenRc => {
                let ok = run(&script_cmd(&s.name, "start"), Duration::from_secs(90), STEP_LOG);
                s.state = if ok { State::Done } else { State::Failed };
                log(&format!("{} (OpenRC script): {}", s.name, if ok { "started" } else { "failed" }));
                return;
            }
        };
        let out = std::fs::OpenOptions::new().create(true).append(true).open(&logfile).ok();
        let mut command = Command::new("/bin/sh");
        command.args(["-c", &format!("exec {cmd}")]).env_clear().env("PATH", PATH).env("HOME", "/root").stdin(Stdio::null());
        if let (Some(w), Kind::Phai(svc)) = (&who, &s.kind) {
            let name = svc.user.clone().unwrap_or_default();
            command.env("HOME", &w.home).env("USER", &name).env("LOGNAME", &name);
        }
        for (k, v) in env {
            command.env(k, v);
        }
        match out.as_ref().and_then(|f| f.try_clone().ok().zip(f.try_clone().ok())) {
            Some((o, e)) => {
                command.stdout(o).stderr(e);
            }
            None => {
                command.stdout(Stdio::null()).stderr(Stdio::null());
            }
        }
        child_setup_as(&mut command, who);
        match command.spawn() {
            Ok(child) => {
                s.pid = Some(child.id() as i32);
                s.state = State::Running;
                s.next = None;
                std::mem::forget(child); // reaped by waitpid(-1) in the loop, not by Child
            }
            Err(e) => {
                log(&format!("{}: cannot start: {e}", s.name));
                s.pid = None;
                match s.backoff.ended(now) {
                    Some(d) => {
                        s.state = State::Waiting;
                        s.next = Some(Instant::now() + d);
                    }
                    None => s.state = State::Broken,
                }
            }
        }
    }

    fn ended(&mut self, pid: i32, ok: bool) {
        let now = self.begun.elapsed().as_secs_f64();
        let Some(s) = self.svcs.iter_mut().find(|s| s.pid == Some(pid)) else { return };
        s.pid = None;
        s.stopping = None;
        let once = matches!(&s.kind, Kind::Phai(svc) if svc.once);
        let restarting = std::mem::take(&mut s.restarting);
        match crate::ended(s.state == State::Stopped, restarting, once, &mut s.backoff, now) {
            crate::Ended::Leave => {}
            crate::Ended::Done => {
                s.state = if ok { State::Done } else { State::Failed };
                if !ok {
                    log(&format!("{}: the task failed", s.name));
                }
                self.runs += 1;
                // whole at once: the one who asked for the run is reading
                let (file, tmp) = (format!("{TASKS}/{}", s.name), format!("{TASKS}/.new"));
                if std::fs::write(&tmp, format!("{} {}\n", self.runs, if ok { "ok" } else { "failed" })).is_ok() {
                    let _ = std::fs::rename(tmp, file);
                }
            }
            crate::Ended::Restart => {
                s.state = State::Waiting;
                s.next = Some(Instant::now());
            }
            crate::Ended::Again(d) => {
                s.state = State::Waiting;
                s.restarts += 1;
                s.next = Some(Instant::now() + d);
                log(&format!("{} ended; started again in {} s", s.name, d.as_secs()));
            }
            crate::Ended::GiveUp => {
                s.state = State::Broken;
                log(&format!("{} ended ten times in a minute: left stopped (phai-init start {0} to try again)", s.name));
            }
        }
    }

    fn write_status(&self) {
        let mut out = format!("phai-init {} up {:.1} s\n", env!("CARGO_PKG_VERSION"), uptime());
        for s in &self.svcs {
            let kind = match s.kind {
                Kind::Phai(_) => "phai",
                Kind::Getty(_) => "inittab",
                Kind::OpenRc => "openrc",
                Kind::Builtin => "builtin",
            };
            out.push_str(&format!("{:<14} {:<8} {:<8} pid {:<6} restarts {}\n", s.name, format!("{:?}", s.state).to_lowercase(), kind, s.pid.map(|p| p.to_string()).unwrap_or("-".into()), s.restarts));
        }
        let tmp = format!("{STATE}/status.new");
        if std::fs::write(&tmp, out).is_ok() {
            let _ = std::fs::rename(tmp, format!("{STATE}/status"));
        }
    }

    fn stop(&mut self, i: usize) {
        let s = &mut self.svcs[i];
        s.state = State::Stopped;
        s.next = None;
        if let Kind::OpenRc = s.kind {
            if !run(&script_cmd(&s.name, "stop"), Duration::from_secs(30), STEP_LOG) {
                // its script says it is not stopped: neither do we
                log(&format!("{} (OpenRC script): did not stop", s.name));
                s.state = State::Done;
            }
        } else if let Some(pid) = s.pid {
            // SAFETY: kill(2) to the service's process group (it called setsid).
            unsafe { kill(-pid, SIGTERM) };
            s.stopping = Some(Instant::now());
        }
    }

    fn not_stopped(&self, i: usize) -> Option<String> {
        match &self.svcs[i].kind {
            Kind::Phai(s) => s.not_stopped(self.svcs[i].pid.is_some()),
            _ => None,
        }
    }

    /// A line from `phai-init start|stop|restart NAME` or `reboot|poweroff|halt`.
    fn command(&mut self, line: &str) -> Option<i32> {
        let mut w = line.split_whitespace();
        let (verb, name) = (w.next().unwrap_or(""), w.next().unwrap_or(""));
        match verb {
            "reload" => {
                self.reload();
                return None;
            }
            "reboot" => return Some(RB_AUTOBOOT),
            "poweroff" => return Some(RB_POWER_OFF),
            "halt" => return Some(RB_HALT),
            _ => {}
        }
        let Some(i) = self.svcs.iter().position(|s| s.name == name) else {
            log(&format!("no service {name}"));
            return None;
        };
        log(&format!("{verb} {name} (asked)"));
        if self.svcs[i].kind == Kind::Builtin {
            log(&format!("{name}: a step of the boot, done once: {verb} changes nothing"));
            return None;
        }
        if verb == "stop" {
            if let Some(why) = self.not_stopped(i) {
                log(&format!("{name}: not stopped: {why}"));
                return None;
            }
        }
        // asked by name: what the admin said holds, not what a reload did
        self.left.retain(|n| n != name);
        if verb == "stop" || verb == "restart" {
            self.stop(i);
            if verb == "restart" {
                // started again once the old one has ended (or at once if none runs); its ending
                // is not a fall, and a restart asked for starts from no wait
                let s = &mut self.svcs[i];
                s.state = State::Waiting;
                s.restarting = s.pid.is_some();
                s.backoff.reset();
                s.next = Some(Instant::now() + Duration::from_millis(300));
            }
        }
        if verb == "start" {
            self.svcs[i].backoff.reset();
            if self.svcs[i].pid.is_none() {
                self.spawn(i);
            }
        }
        None
    }

    /// `phai-init reload` (docs/services.md 6.4): the service files and runlevels read again. A
    /// Phai service whose file changed is started again with the new one; a name new in a
    /// runlevel is started; a Phai service gone from its runlevels (or whose file is gone) is
    /// stopped. Alpine's scripts and the gettys are left as they are.
    fn reload(&mut self) {
        let mut wanted: Vec<String> = Vec::new();
        for level in ["sysinit", "boot", "default"] {
            wanted.extend(level_names(level));
        }
        let (mut changed, mut added, mut stopped) = (0, 0, 0);
        // a service run by its OpenRC script that now has a Phai service file: stopped by its
        // script, then run and watched by phai-init (seen 2026-12-08: sshd given its file on a
        // running Desktop)
        for i in 0..self.svcs.len() {
            if self.svcs[i].kind != Kind::OpenRc || !wanted.contains(&self.svcs[i].name) {
                continue;
            }
            let name = self.svcs[i].name.clone();
            match service_file(&name).map(|t| Service::parse(&name, &t)) {
                Some(Ok(new)) if !new.once => {
                    let was = self.svcs[i].state.clone();
                    self.stop(i);
                    self.svcs[i].kind = Kind::Phai(new);
                    self.svcs[i].backoff.reset();
                    if was == State::Done {
                        self.svcs[i].state = State::Waiting;
                        self.svcs[i].next = Some(Instant::now() + Duration::from_millis(300));
                    }
                    changed += 1;
                }
                Some(Err(e)) => log(&format!("reload: {name}: {e}; its OpenRC script kept")),
                _ => {}
            }
        }
        for i in 0..self.svcs.len() {
            let Kind::Phai(old) = &self.svcs[i].kind else { continue };
            let name = self.svcs[i].name.clone();
            match service_file(&name).map(|t| Service::parse(&name, &t)) {
                Some(Ok(new)) if wanted.contains(&name) => {
                    if new != *old {
                        let once = new.once;
                        self.svcs[i].kind = Kind::Phai(new);
                        changed += 1;
                        if !once && matches!(self.svcs[i].state, State::Running | State::Waiting | State::Broken) {
                            self.stop(i);
                            self.svcs[i].backoff.reset();
                            self.svcs[i].state = State::Waiting;
                            self.svcs[i].next = Some(Instant::now() + Duration::from_millis(300));
                        }
                    }
                    // back in a runlevel after a reload took it out: started again
                    // (a task too: its work is done again)
                    if self.left.contains(&name) && self.svcs[i].pid.is_none() {
                        self.left.retain(|n| *n != name);
                        self.svcs[i].backoff.reset();
                        self.svcs[i].state = State::Waiting;
                        self.svcs[i].next = Some(Instant::now() + Duration::from_millis(300));
                        added += 1;
                    }
                }
                Some(Err(e)) => log(&format!("reload: {name}: {e}; the running one kept")),
                _ => {
                    // a task out of its runlevel: not run at the next boot, its work stays till then
                    if let Some(why) = self.not_stopped(i) {
                        if !self.left.contains(&name) {
                            log(&format!("reload: {name} is in no runlevel now, not stopped: {why}"));
                            self.left.push(name);
                        }
                    } else if self.svcs[i].state != State::Stopped {
                        self.stop(i);
                        stopped += 1;
                        if !self.left.contains(&name) {
                            self.left.push(name);
                        }
                    }
                }
            }
        }
        for name in wanted {
            if self.svcs.iter().any(|s| s.name == name) {
                continue;
            }
            match step(&name, service_file(&name).as_deref()) {
                Ok(Step::Phai(s)) if s.once && !s.background => {
                    let ok = run(&s.run, Duration::from_secs(120), &s.log);
                    self.svcs.push(Svc { name, kind: Kind::Phai(s), pid: None, state: if ok { State::Done } else { State::Failed }, backoff: Backoff::default(), restarts: 0, next: None, stopping: None, restarting: false });
                    added += 1;
                }
                Ok(Step::Phai(s)) => {
                    self.svcs.push(Svc { name, kind: Kind::Phai(s), pid: None, state: State::Waiting, backoff: Backoff::default(), restarts: 0, next: None, stopping: None, restarting: false });
                    let i = self.svcs.len() - 1;
                    self.spawn(i);
                    added += 1;
                }
                Ok(Step::OpenRc(n)) => {
                    let ok = run(&script_cmd(&n, "start"), Duration::from_secs(90), STEP_LOG);
                    self.svcs.push(Svc { name: n, kind: Kind::OpenRc, pid: None, state: if ok { State::Done } else { State::Failed }, backoff: Backoff::default(), restarts: 0, next: None, stopping: None, restarting: false });
                    added += 1;
                }
                // a builtin is a boot step: not done again
                _ => {}
            }
        }
        log(&format!("reload: {changed} changed, {added} added, {stopped} stopped"));
    }

    fn read_ctl(&mut self) -> Option<i32> {
        let mut buf = [0u8; 512];
        let n = self.ctl.as_mut().and_then(|f| f.read(&mut buf).ok()).unwrap_or(0);
        let text = String::from_utf8_lossy(&buf[..n]).into_owned();
        let mut out = None;
        for line in text.lines() {
            if let Some(cmd) = self.command(line) {
                out = Some(cmd);
            }
        }
        out
    }

    /// Stops everything, in reverse, at most 10 s; then the shutdown runlevel; then reboot(2). Each step is watched ([`watch_down`]).
    fn shutdown(&mut self, how: i32) -> ! {
        // before all else: the log's own disk may be the one that hangs
        let at = watch_down(how);
        log(match how {
            RB_POWER_OFF => "powering off",
            RB_HALT => "halting",
            _ => "rebooting",
        });
        let kind = match how {
            RB_POWER_OFF => "poweroff",
            RB_HALT => "halt",
            _ => "reboot",
        };
        let down = Splash::down(kind);
        at.next("the services");
        let words = down_words(kind);
        let say = |k: f32, step: &str| {
            if down.is_some() {
                Splash { started: true, off: false }.say(&splash_line(k, words, step));
            }
        };
        let running = self.svcs.iter().filter(|s| s.pid.is_some() || s.kind == Kind::OpenRc && s.state == State::Done).count().max(1);
        say(0.02, "");
        for i in (0..self.svcs.len()).rev() {
            if self.svcs[i].pid.is_some() || self.svcs[i].kind == Kind::OpenRc && self.svcs[i].state == State::Done {
                if self.svcs[i].kind == Kind::OpenRc {
                    say(0.02, &self.svcs[i].name.clone());
                }
                at.next(&self.svcs[i].name);
                self.stop(i);
            }
        }
        at.next("the services' ends");
        let until = Instant::now() + Duration::from_secs(10);
        while Instant::now() < until && self.svcs.iter().any(|s| s.pid.is_some()) {
            for (pid, _) in reap_all().0 {
                if let Some(s) = self.svcs.iter_mut().find(|s| s.pid == Some(pid)) {
                    s.pid = None;
                    let name = s.name.clone();
                    let left = self.svcs.iter().filter(|s| s.pid.is_some()).count();
                    say(0.8 * (1.0 - left as f32 / running as f32), &name);
                }
            }
            // Taken in while the shutdown screen made its first picture (phai-display ends by itself when เริ่มใหม่ is pressed in it), or by
            // an OpenRC script's wait: nobody noted it, and the machine waited the whole 10 s for one long gone (2026-12-31).
            for s in &mut self.svcs {
                // SAFETY: kill(2) with signal 0 only asks whether the process, our own child, is there.
                if s.pid.is_some_and(|p| unsafe { kill(p, 0) } != 0) {
                    s.pid = None;
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        say(0.85, "");
        for s in self.svcs.iter().filter(|s| s.pid.is_some()) {
            log(&format!("{} did not stop in 10 s: killed", s.name));
            // SAFETY: kill(2) to its group.
            unsafe { kill(-s.pid.unwrap_or(0), SIGKILL) };
        }
        let last = order("shutdown", &level_names("shutdown"));
        for (k, name) in last.iter().enumerate() {
            if let Ok(Step::Builtin(b)) = step(name, None) {
                say(0.85 + 0.15 * k as f32 / last.len().max(1) as f32, name);
                at.next(name);
                builtin(&b);
            }
        }
        say(1.0, "");
        at.next("the disks");
        // SAFETY: sync(2), then reboot(2) with one of its documented commands.
        unsafe {
            sync();
            reboot(how);
        }
        // reboot(2) does not come back when it works
        loop {
            std::thread::sleep(Duration::from_secs(3600));
        }
    }
}

/// The step going down is at: its number, its name, since when.
struct DownAt(std::sync::Arc<std::sync::Mutex<(u64, String, Instant)>>);

impl DownAt {
    fn next(&self, name: &str) {
        let mut at = self.0.lock().unwrap_or_else(|e| e.into_inner());
        *at = (at.0 + 1, name.to_string(), Instant::now());
    }
}

/// Watches going down from beside it: a step that hangs (a disk that no longer answers, a file server that is gone) is not
/// waited for without end, or the machine stays on with a black screen until someone holds its button. Nothing here waits for a
/// disk itself: what may (the log, a last sync) is done by threads of their own, given 5 s.
fn watch_down(how: i32) -> DownAt {
    let at = std::sync::Arc::new(std::sync::Mutex::new((0, "the screen".to_string(), Instant::now())));
    let seen = at.clone();
    let watch = move || {
        let mut down = crate::Down::default();
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let (step, name, since) = seen.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let unwritten = crate::unwritten_kb(&std::fs::read_to_string("/proc/meminfo").unwrap_or_default());
            if !down.hangs(step, since.elapsed().as_millis() as u64, unwritten) {
                continue;
            }
            let _ = std::thread::Builder::new().spawn(move || log(&format!("going down: {name} stood still for {} s ({unwritten} kB not written): not waited for", crate::DOWN_MOST_MS / 1000)));
            // SAFETY: sync(2) takes nothing.
            let _ = std::thread::Builder::new().spawn(|| unsafe { sync() });
            std::thread::sleep(Duration::from_secs(5));
            // SAFETY: reboot(2) with one of its documented commands.
            unsafe { reboot(how) };
        }
    };
    // no thread to be had: it goes down as it did before, unwatched
    let _ = std::thread::Builder::new().name("down".into()).spawn(watch);
    DownAt(at)
}

fn level_names(level: &str) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(format!("{RUNLEVELS}/{level}")).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    v.sort();
    v
}

fn service_file(name: &str) -> Option<String> {
    std::fs::read_to_string(format!("{SERVICES}/{name}")).ok()
}

/// The old init, when phai-init cannot go on before the services are up.
fn fall_back(why: &str) -> ! {
    log(&format!("{why}: handing the machine to /sbin/init (OpenRC)"));
    let path = c("/sbin/init");
    let argv = [path.as_ptr() as *const u8, std::ptr::null()];
    // SAFETY: execv(2) with a NUL-terminated path and argv ending in NULL; signals unblocked first
    // so the old init starts as the kernel would have started it.
    unsafe {
        let mut s = SigSet([0; 16]);
        sigemptyset(&mut s);
        sigprocmask(SIG_SETMASK, &s, std::ptr::null_mut());
        execv(path.as_ptr() as _, argv.as_ptr());
    }
    // execv failed too: keep PID 1 alive, reaping, so the kernel does not panic
    loop {
        reap_all();
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// Whether this is the first program of the machine: PID 1; on Phai Kernel, where PID 1 is the kernel itself, the program it started
/// (the only child of PID 1 at that moment, before any phai-init has made its pipe).
pub fn first() -> bool {
    // SAFETY: getpid(2) and getppid(2) take nothing.
    let (me, up) = unsafe { (getpid(), getppid()) };
    me == 1 || (up == 1 && phai_kernel() && !std::path::Path::new(&format!("{STATE}/ctl")).exists() && other_pids(0).is_empty())
}

fn phai_kernel() -> bool {
    std::fs::read_to_string("/proc/version").is_ok_and(|v| v.contains("Phai Kernel"))
}

/// The machine's first program ([`first`]).
pub fn main() -> ! {
    // Not PID 1: what loses its parent is still ours to reap, as PID 1's (prctl(2) PR_SET_CHILD_SUBREAPER).
    // SAFETY: getpid(2); prctl(2) with numbers alone.
    if unsafe { getpid() != 1 && prctl(36, 1, 0, 0, 0) != 0 } {
        log("cannot take in what loses its parent");
    }
    let begun = Instant::now();
    // Signals PID 1 handles itself, read with sigtimedwait in the loop.
    let mut set = SigSet([0; 16]);
    // SAFETY: sigset_t manipulation and sigprocmask(2) on our own set; reboot(2)'s CAD switch.
    unsafe {
        sigemptyset(&mut set);
        for s in [SIGCHLD, SIGTERM, SIGINT, SIGUSR1, SIGUSR2, SIGHUP, SIGPWR] {
            sigaddset(&mut set, s);
        }
        sigprocmask(SIG_BLOCK, &set, std::ptr::null_mut());
        reboot(RB_DISABLE_CAD);
    }
    let mut init = Init { svcs: Vec::new(), begun, ctl: None, left: Vec::new(), runs: 0 };
    // The boot: a panic here hands over to OpenRC.
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| init.boot())).is_err() {
        fall_back("phai-init failed while booting");
    }
    // The control pipe for `phai-init start|stop|restart|reboot`, now that /run is there. Opened
    // for reading and writing so it never reads as closed; O_NONBLOCK so a read never waits.
    let ctl_path = format!("{STATE}/ctl");
    let cp = c(&ctl_path);
    let _ = std::fs::remove_file(&ctl_path);
    // SAFETY: mkfifo(3) with a NUL-terminated path.
    unsafe { mkfifo(cp.as_ptr() as _, 0o600) };
    use std::os::unix::fs::OpenOptionsExt;
    init.ctl = std::fs::OpenOptions::new().read(true).write(true).custom_flags(0o4000).open(&ctl_path).ok();
    log(&format!("all started, {:.2} s after the kernel began", uptime()));
    init.write_status();
    loop {
        let ts = Timespec { sec: 0, nsec: 500_000_000 };
        let mut info = [0u8; 128];
        // SAFETY: sigtimedwait(2) on our blocked set, with a siginfo buffer of 128 bytes.
        let sig = unsafe { sigtimedwait(&set, &mut info, &ts) };
        let mut how = None;
        match sig {
            SIGTERM | SIGINT => how = Some(RB_AUTOBOOT), // BusyBox reboot; Ctrl+Alt+Del
            SIGUSR2 | SIGPWR => how = Some(RB_POWER_OFF), // BusyBox poweroff
            SIGUSR1 => how = Some(RB_HALT),
            _ => {}
        }
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            for (pid, ok) in reap_all().0 {
                init.ended(pid, ok);
            }
            if let Some(h) = init.read_ctl() {
                how = Some(h);
            }
            let now = Instant::now();
            for i in 0..init.svcs.len() {
                // asked to stop and still there after STOP_GRACE: its whole group is killed, so a
                // second copy never runs beside it
                if let (Some(pid), Some(t)) = (init.svcs[i].pid, init.svcs[i].stopping) {
                    if now.duration_since(t) >= crate::STOP_GRACE {
                        log(&format!("{} did not end in {} s: killed", init.svcs[i].name, crate::STOP_GRACE.as_secs()));
                        // SAFETY: kill(2) to the service's process group (it called setsid).
                        unsafe { kill(-pid, SIGKILL) };
                        init.svcs[i].stopping = Some(now);
                    }
                }
                if init.svcs[i].state == State::Waiting && init.svcs[i].pid.is_none() && init.svcs[i].next.is_some_and(|t| t <= now) {
                    init.spawn(i);
                }
            }
            init.write_status();
        }));
        if let Some(h) = how {
            init.shutdown(h);
        }
    }
}

/// What did not start in this boot, a name a line: at each failure, so a person who signs in before the last service
/// is up is told too.
fn write_failed(failed: &[String]) {
    let _ = std::fs::write(FAILED, failed.iter().map(|n| format!("{n}\n")).collect::<String>());
}

impl Init {
/// The runlevels in order; each service started when its turn comes, as OpenRC does.
fn boot(&mut self) {
    // What every later step needs, whatever the runlevels say.
    mount_fs("proc", "/proc", MS_NOSUID | MS_NODEV | MS_NOEXEC, "");
    mount_fs("sysfs", "/sys", MS_NOSUID | MS_NODEV | MS_NOEXEC, "");
    mount_fs("tmpfs", "/run", MS_NOSUID | MS_NODEV, "mode=0755");
    let _ = std::fs::create_dir_all(TASKS);
    // openrc-run's state directory, so Alpine's scripts run without OpenRC as PID 1
    let _ = std::fs::create_dir_all("/run/openrc");
    let _ = std::fs::write("/run/openrc/softlevel", "default");
    log(&format!("phai-init {} begins", env!("CARGO_PKG_VERSION")));
    // the quiet boot (console=tty2 on the line): what the firmware and the boot loader left on
    // the screen is wiped, so it is black until the boot screen (seen in QEMU: SeaBIOS's and
    // ISOLINUX's lines stayed on tty1 until phai-splash came)
    if std::fs::read_to_string("/proc/cmdline").unwrap_or_default().split_whitespace().any(|w| w == "console=tty2") {
        if let Ok(mut t) = std::fs::OpenOptions::new().write(true).open("/dev/tty1") {
            // ECMA-48: erase the display, cursor home
            let _ = t.write_all(b"\x1b[2J\x1b[H");
        }
    }
    // every step of the three levels known first, so the boot screen knows how far it is
    let mut plan: Vec<(&str, Vec<String>)> = Vec::new();
    for level in ["sysinit", "boot", "default"] {
        // `after =` of Phai's service files moves a name behind what it names (docs/services.md 4.2)
        let (names, looped) = order_after(order(level, &level_names(level)), &|n: &str| service_file(n).and_then(|t| Service::parse(n, &t).ok()).map(|s| s.after).unwrap_or_default());
        if !looped.is_empty() {
            log(&format!("{level}: after= in a loop ({}); left in their order", looped.join(", ")));
        }
        plan.push((level, names));
    }
    let all: Vec<String> = plan.iter().flat_map(|(_, n)| n.iter().cloned()).collect();
    let last = parse_boot_times(&std::fs::read_to_string(BOOT_TIMES).unwrap_or_default());
    let mut times: Vec<(String, f64)> = Vec::new();
    let mut splash = Splash::new();
    // the steps that did not start: told to the boot screen as they fail, kept for phai-display
    let mut failed: Vec<String> = Vec::new();
    // the firewall was wanted and nothing keeps anyone out: no network
    let mut open = false;
    for (level, names) in plan {
        for name in names {
            let t0 = uptime();
            let mut ok = true;
            splash.start_when_ready();
            splash.say(&splash_step_line(&all, times.len(), &last));
            if open && crate::needs_the_firewall(&name) {
                log(&format!("{level}/{name}: not started: no firewall ({} did not work)", crate::CLOSE));
                splash.say(&splash_fail_line(&name));
                // shown as failed; `start` tries it, once the firewall is mended
                let kind = if name == "networking" { Kind::Builtin } else { Kind::OpenRc };
                self.svcs.push(Svc { name: name.clone(), kind, pid: None, state: State::Failed, backoff: Backoff::default(), restarts: 0, next: None, stopping: None, restarting: false });
                failed.push(name.clone());
                write_failed(&failed);
                times.push((name.clone(), uptime() - t0));
                continue;
            }
            match step(&name, service_file(&name).as_deref()) {
                Ok(Step::Builtin(b)) => {
                    builtin(&b);
                    if !self.svcs.iter().any(|s| s.name == b) {
                        self.svcs.push(Svc { name: b, kind: Kind::Builtin, pid: None, state: State::Done, backoff: Backoff::default(), restarts: 0, next: None, stopping: None, restarting: false });
                    }
                }
                Ok(Step::Phai(s)) if s.once && !s.background => {
                    for b in &s.before {
                        run(b, Duration::from_secs(60), &s.log);
                    }
                    ok = run(&s.run, Duration::from_secs(120), &s.log);
                    self.svcs.push(Svc { name: name.clone(), kind: Kind::Phai(s), pid: None, state: if ok { State::Done } else { State::Failed }, backoff: Backoff::default(), restarts: 0, next: None, stopping: None, restarting: false });
                }
                Ok(Step::Phai(s)) => {
                    let ready = s.ready.clone();
                    self.svcs.push(Svc { name: name.clone(), kind: Kind::Phai(s), pid: None, state: State::Waiting, backoff: Backoff::default(), restarts: 0, next: None, stopping: None, restarting: false });
                    let i = self.svcs.len() - 1;
                    self.spawn(i);
                    ok = self.svcs[i].pid.is_some();
                    // `ready =`: the next step waits until it says it is ready (at most 30 s)
                    if let Some(r) = ready {
                        let until = Instant::now() + Duration::from_secs(30);
                        while !std::path::Path::new(&r).exists() && Instant::now() < until && self.svcs[i].pid.is_some() {
                            std::thread::sleep(Duration::from_millis(50));
                        }
                        if !std::path::Path::new(&r).exists() {
                            log(&format!("{name}: not ready in 30 s ({r} is not there); going on"));
                            ok = false;
                        }
                    }
                }
                Ok(Step::OpenRc(n)) => {
                    ok = run(&script_cmd(&n, "start"), Duration::from_secs(90), STEP_LOG);
                    self.svcs.push(Svc { name: n, kind: Kind::OpenRc, pid: None, state: if ok { State::Done } else { State::Failed }, backoff: Backoff::default(), restarts: 0, next: None, stopping: None, restarting: false });
                }
                Err(e) => {
                    log(&format!("{name}: {e}"));
                    ok = false;
                }
            }
            if !ok {
                log(&format!("{level}/{name}: did not start; the boot goes on"));
                splash.say(&splash_fail_line(&name));
                failed.push(name.clone());
                write_failed(&failed);
                if name == crate::FIREWALL {
                    open = !run(crate::CLOSE, Duration::from_secs(30), STEP_LOG);
                    log(if open { "no firewall and no way to close the ports: the network is not started" } else { "the firewall did not start as set: what is not let in is closed (phai-fw status)" });
                }
            }
            log(&format!("{level}/{name}: {:.2} s", uptime() - t0));
            times.push((name.clone(), uptime() - t0));
        }
    }
    // the card may have come with the last step
    splash.start_when_ready();
    splash.say(&splash_line(1.0, splash_words("phai-display"), "phai-display"));
    splash.say("done\n");
    write_failed(&failed);
    // this boot's times, for the next boot's bar (the disk is writable by now)
    let _ = std::fs::create_dir_all("/var/lib/phai");
    if let Err(e) = std::fs::write(BOOT_TIMES, boot_times_text(&times)) {
        log(&format!("{BOOT_TIMES}: {e}"));
    }
    for (tty, cmd) in inittab_respawns(&std::fs::read_to_string("/etc/inittab").unwrap_or_default()) {
        // Phai Kernel has no text consoles: a getty there would only end and be started again for ever.
        if phai_kernel() && !std::path::Path::new("/dev").join(&tty).exists() {
            log(&format!("getty on {tty}: no such terminal here, left out"));
            continue;
        }
        self.svcs.push(Svc { name: format!("getty-{tty}"), kind: Kind::Getty(cmd), pid: None, state: State::Waiting, backoff: Backoff::default(), restarts: 0, next: None, stopping: None, restarting: false });
        let i = self.svcs.len() - 1;
        self.spawn(i);
    }
}
}

/// `phai-init start|stop|restart NAME` and rc-service's: asked of PID 1, and answered with what
/// came of it as far as it can be known. A stop that leaves things as they are is an error that
/// says so; a task's run is waited for, and its failure is ours. A service started or restarted is
/// asked for only: `status` says how it goes.
pub fn order_service(verb: &str, name: &str) -> Result<(), String> {
    // a service `phai-init reload` has just been asked for is there a moment later
    let until = Instant::now() + Duration::from_secs(2);
    let state = loop {
        let text = std::fs::read_to_string(format!("{STATE}/status")).map_err(|_| "phai-init is not PID 1 here")?;
        if let Some((s, kind)) = crate::state_of(&text, name) {
            if kind == "builtin" {
                return Err(format!("{name}: a step of the boot, done once: {verb} changes nothing"));
            }
            break s.to_string();
        }
        if Instant::now() >= until {
            return if verb == "stop" { Ok(()) } else { Err(format!("{name} is in no runlevel: rc-update add {name}, then phai-init reload")) };
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    // a file that cannot be read is PID 1's to judge: it has the one it started with
    let svc = service_file(name).and_then(|t| Service::parse(name, &t).ok());
    if let Some(why) = svc.as_ref().filter(|_| verb == "stop").and_then(|s| s.not_stopped(state == "running")) {
        return Err(format!("{name}: not stopped: {why}"));
    }
    let file = format!("{TASKS}/{name}");
    let last = || std::fs::read_to_string(&file).unwrap_or_default();
    let before = last();
    ask(&format!("{verb} {name}"))?;
    let task = svc.filter(|s| s.once && !s.background && verb != "stop" && std::path::Path::new(TASKS).is_dir());
    let Some(s) = task else { return Ok(()) };
    let until = Instant::now() + Duration::from_secs(20);
    while Instant::now() < until {
        match crate::task_ended(&before, &last()) {
            Some(true) => return Ok(()),
            Some(false) => {
                let log = std::fs::read(&s.log).unwrap_or_default();
                let log = String::from_utf8_lossy(&log[log.len().saturating_sub(4096)..]).into_owned();
                return Err(format!("{name} failed: {} ({})", log.lines().rfind(|l| !l.trim().is_empty()).unwrap_or("it said nothing"), s.log));
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    Err(format!("{name}: no answer in 20 s: phai-init status {name}"))
}

/// The service's `status =` command, run as whoever asks: its exit code, None when it has none.
/// `quiet` keeps its words back.
pub fn check(name: &str, quiet: bool) -> Option<i32> {
    let cmd = Service::parse(name, &service_file(name)?).ok()?.status?;
    let mut c = Command::new("/bin/sh");
    c.args(["-c", &format!("exec {cmd}")]).env("PATH", PATH).stdin(Stdio::null());
    if quiet {
        c.stdout(Stdio::null()).stderr(Stdio::null());
    }
    Some(c.status().ok().and_then(|s| s.code()).unwrap_or(4))
}

/// `reload`, `reboot`, `poweroff`, `start NAME`...: a line to the running PID 1.
pub fn ask(line: &str) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new().write(true).custom_flags(0o4000).open(format!("{STATE}/ctl")).map_err(|e| format!("phai-init is not PID 1 here ({e})"))?;
    f.write_all(format!("{line}\n").as_bytes()).map_err(|e| e.to_string())
}

/// How an Alpine package's OpenRC script is run: by phai-rc (Phai's openrc-run, Rust) when it is
/// on the machine, else by OpenRC's own openrc-run (the way back, one release).
fn script_cmd(name: &str, action: &str) -> String {
    if std::path::Path::new("/usr/local/bin/phai-rc").exists() {
        format!("/usr/local/bin/phai-rc run /etc/init.d/{name} {action}")
    } else {
        format!("/sbin/openrc-run /etc/init.d/{name} {action}")
    }
}
