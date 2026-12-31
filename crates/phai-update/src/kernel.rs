//! A new kernel for a machine that runs Phai Kernel (docs/update-format.md 9): put beside the good one on the boot partition,
//! tried once at the next start, and good only when the system says it is up. The rules are `phai_bootpick`'s, the same the
//! kernel follows before anything else runs.

use crate::Error;
use phai_bootpick::{Place, State, STATE_FILE};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

/// The kernel's name in an update.
pub const IN_UPDATE: &str = "boot/phai-kernel.efi";
/// Where it waits, under the updater's own folder, until it is on the boot partition.
pub const WAITING: &str = "kernel.efi";
/// The services that were not well before a new kernel was tried: no blame of its.
#[cfg(unix)]
const ILL_BEFORE: &str = "ill-before-kernel";

fn io(path: &Path) -> impl Fn(std::io::Error) -> Error + '_ {
    move |e| Error::Io(format!("{}: {e}", path.display()))
}

/// The kernel that runs, by `/proc/cmdline`: its place, and whether it is on trial. None: not Phai Kernel.
pub fn running(cmdline: &str) -> Option<(Place, bool)> {
    let word = |name: &str| cmdline.split_ascii_whitespace().rev().find_map(|w| w.strip_prefix(name));
    let place = word("phai.kernel=").filter(|w| w.len() == 1).and_then(|w| Place::of(w.as_bytes()[0]))?;
    Some((place, word("phai.try=") == Some("1")))
}

/// What the partition mounted at `boot` says. A line that cannot be read means what the firmware takes it for: the first kernel.
pub fn state(boot: &Path) -> State {
    std::fs::read(boot.join(STATE_FILE)).ok().and_then(|b| State::parse(&b)).unwrap_or(State::FIRST)
}

/// Whether the kernel that runs has not been said to be good yet.
pub fn on_trial(boot: &Path, running: Place) -> bool {
    state(boot).new.is_some_and(|n| n.0 == running)
}

/// Whether the kernel that runs is this one, byte for byte, by the file it was started from.
pub fn runs_already(boot: &Path, running: Place, kernel: &[u8]) -> bool {
    running.file().and_then(|f| std::fs::read(boot.join(f)).ok()).is_some_and(|there| there == kernel)
}

/// Read back too.
fn write_state(boot: &Path, s: State) -> Result<(), Error> {
    let path = boot.join(STATE_FILE);
    write_line(boot, &path, &s.bytes())?;
    if state(boot) != s {
        return Err(Error::Io(format!("{}: does not read back", path.display())));
    }
    Ok(())
}

/// Written in its place when it is there (one block, whole or not at all), beside and renamed when it is not.
fn write_line(boot: &Path, path: &Path, line: &[u8]) -> Result<(), Error> {
    let made = || -> std::io::Result<()> {
        if std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() == line.len() as u64) {
            let mut f = std::fs::OpenOptions::new().write(true).open(path)?;
            f.seek(SeekFrom::Start(0))?;
            f.write_all(line)?;
            return f.sync_all();
        }
        let new = path.with_extension("new");
        let mut f = std::fs::File::create(&new)?;
        f.write_all(line)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&new, path)?;
        crate::sync_dir(path.parent().unwrap_or(boot));
        Ok(())
    };
    made().map_err(io(path))
}

/// The file on the boot partition by which the next start stops at the firmware's own setup, once: Phai Kernel reads it while the
/// firmware can still be told (many let nobody tell them later), writes the 0 and goes there (its uefi.rs).
pub const SETUP_FILE: &str = "EFI/PHAI/setup";
pub const SETUP_ASKED: &[u8; 13] = b"phai-setup 1\n";
/// There on a Phai Kernel whose machine has such a setup to stop at.
pub const SETUP_OFFERED: &str = "/sys/firmware/phai/setup";

/// Asks for the firmware's setup at the next start, on the boot partition at `boot`; read back.
pub fn ask_setup_on(boot: &Path) -> Result<(), Error> {
    let path = boot.join(SETUP_FILE);
    write_line(boot, &path, SETUP_ASKED)?;
    match std::fs::read(&path) {
        Ok(b) if b == SETUP_ASKED => Ok(()),
        _ => Err(Error::Io(format!("{}: does not read back", path.display()))),
    }
}

/// The same on this machine, as root, while no update is at work.
#[cfg(unix)]
pub fn ask_setup(dir: &Path) -> Result<(), Error> {
    if !Path::new(SETUP_OFFERED).exists() {
        return Err(Error::Io("this machine's firmware cannot be asked for its setup".into()));
    }
    std::fs::create_dir_all(dir).map_err(io(dir))?;
    let lock = dir.join("lock");
    let held = std::fs::File::create(&lock).map_err(io(&lock))?;
    held.try_lock().map_err(|_| Error::Busy)?;
    ask_setup_on(&Writable::new()?.boot)
}

/// Whether `k` can be a kernel at all: a PE image for the firmware (UEFI 2.10 2.1.1), of a size the first kernel will read.
fn looks_like_one(k: &[u8]) -> bool {
    let at = |i: usize, n: usize| k.get(i..i.checked_add(n)?);
    let pe = at(60, 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let machine: u16 = if cfg!(target_arch = "aarch64") { 0xaa64 } else { 0x8664 };
    k.starts_with(b"MZ") && at(pe, 4) == Some(b"PE\0\0") && at(pe + 4, 2) == Some(&machine.to_le_bytes()) && k.len() as u64 <= phai_bootpick::KERNEL_MAX
}

/// `kernel` written where nothing that runs or is good stands, read back, and only then named for its one try.
pub fn put(boot: &Path, running: Place, kernel: &[u8]) -> Result<Place, Error> {
    if !looks_like_one(kernel) {
        return Err(Error::Contents(format!("{IN_UPDATE} is no kernel for this machine")));
    }
    let s = state(boot);
    let (Some(place), false) = (s.free(running), on_trial(boot, running)) else {
        return Err(Error::Io("the kernel that runs is still on trial".into()));
    };
    let Some(path) = place.file().map(|f| boot.join(f)) else { return Err(Error::Busy) };
    // No word names a file while it is written: a try that was waiting is taken back first.
    if s.new.is_some() || !boot.join(STATE_FILE).exists() {
        write_state(boot, State { new: None, ..s })?;
    }
    let wrote = (|| -> std::io::Result<bool> {
        // What was there goes first: two old ones and a new would want more room than the partition need have.
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let mut f = std::fs::File::create(&path)?;
        f.write_all(kernel)?;
        f.sync_all()?;
        drop(f);
        crate::sync_dir(path.parent().unwrap_or(boot));
        let mut back = Vec::new();
        std::fs::File::open(&path)?.take(kernel.len() as u64 + 1).read_to_end(&mut back)?;
        Ok(back == kernel)
    })();
    match wrote {
        Ok(true) => {}
        other => {
            let _ = std::fs::remove_file(&path);
            return Err(match other {
                Err(e) => io(&path)(e),
                _ => Error::Io(format!("{}: does not read back", path.display())),
            });
        }
    }
    write_state(boot, State { new: None, ..s }.with_new(place))?;
    Ok(place)
}

/// What the start before told about a new kernel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Told {
    /// The one on trial is the good one from now on.
    Good(Place),
    /// The one tried did not come up; this one goes on.
    WentBack(Place),
}

/// The system is up on `running`: says so to the state, once.
pub fn is_up(boot: &Path, running: Place) -> Result<Option<Told>, Error> {
    let s = state(boot);
    let (next, told) = match (s.confirmed(running), s.went_back(running)) {
        (Some(n), _) => (n, Told::Good(running)),
        (_, Some((p, n))) => (n, Told::WentBack(p)),
        _ => return Ok(None),
    };
    write_state(boot, next)?;
    Ok(Some(told))
}

/// The services phai-init's status (a line each after the first: `NAME STATE ...`) says are not well.
pub fn ill(status: &str) -> Vec<String> {
    let bad = |s: &str| matches!(s, "broken" | "failed" | "waiting");
    status.lines().skip(1).filter_map(|l| {
        let mut w = l.split_whitespace();
        Some((w.next()?, w.next()?))
    })
    .filter(|(_, s)| bad(s)).map(|(n, _)| n.to_string()).collect()
}

/// The machine's own boot partition, writable while this lives: let go of and mounted again, for one opened to be read only is not
/// made writable in place, and letting go of it writes everything and leaves its file system marked whole.
#[cfg(unix)]
struct Writable {
    boot: std::path::PathBuf,
    /// What it is mounted from, as `/etc/fstab` says.
    from: String,
}

/// What `/etc/fstab` mounts at `/boot`, when that is a FAT.
pub fn boot_source(fstab: &str) -> Option<String> {
    fstab.lines().map(|l| l.split_whitespace().collect::<Vec<_>>()).find(|w| w.len() >= 3 && !w[0].starts_with('#') && w[1] == "/boot" && w[2] == "vfat").map(|w| w[0].to_string())
}

#[cfg(unix)]
impl Writable {
    fn new() -> Result<Writable, Error> {
        // a machine with no /boot of its own would get a kernel no firmware ever reads
        let from = boot_source(&std::fs::read_to_string("/etc/fstab").unwrap_or_default()).ok_or_else(|| Error::Io("/etc/fstab names no partition the machine starts from".into()))?;
        let mounts = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
        if mounts.lines().any(|l| l.split(' ').nth(1) == Some("/boot")) {
            run("umount", &["/boot"])?;
        }
        let w = Writable { boot: "/boot".into(), from };
        // from here on, dropping `w` puts it back as it was
        w.mount("rw")?;
        Ok(w)
    }

    fn mount(&self, how: &str) -> Result<(), Error> {
        run("mount", &["-t", "vfat", "-o", &format!("{how},nosuid,nodev,noexec"), &self.from, "/boot"])
    }
}

#[cfg(unix)]
impl Drop for Writable {
    fn drop(&mut self) {
        let _ = run("umount", &["/boot"]);
        if let Err(e) = self.mount("ro") {
            eprintln!("phai-update: /boot is not mounted again: {e}");
        }
    }
}

#[cfg(unix)]
fn run(program: &str, args: &[&str]) -> Result<(), Error> {
    let o = std::process::Command::new(format!("/bin/{program}")).args(args).output().map_err(io(Path::new(program)))?;
    if o.status.success() { Ok(()) } else { Err(Error::Io(format!("{program} /boot: {}", String::from_utf8_lossy(&o.stderr).trim()))) }
}

#[cfg(unix)]
fn this_machine() -> Option<(Place, bool)> {
    running(&std::fs::read_to_string("/proc/cmdline").unwrap_or_default())
}

/// The kernel an update left waiting, onto the boot partition. The caller holds the updater's lock. A machine of another
/// kernel (the Linux of 1.0) has no use for it: thrown away.
#[cfg(unix)]
pub fn take_waiting(dir: &Path) -> Result<Option<Place>, Error> {
    let from = dir.join(WAITING);
    let kernel = match std::fs::read(&from) {
        Ok(k) => k,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io(&from)(e)),
    };
    let put = match this_machine() {
        None => Ok(None),
        // Still on trial: the system says it is up first, then this is asked again. By the disk and not by the kernel's own words,
        // which stay as they were at its start.
        Some((running, _)) if on_trial(Path::new("/boot"), running) => return Ok(None),
        // Put, tried and good already, and the power went before the waiting one was thrown away: it runs.
        Some((running, _)) if runs_already(Path::new("/boot"), running, &kernel) => Ok(None),
        Some((running, _)) => {
            let ill = ill(&std::fs::read_to_string("/run/phai-init/status").unwrap_or_default());
            let _ = std::fs::write(dir.join(ILL_BEFORE), ill.join("\n"));
            let boot = Writable::new()?;
            put(&boot.boot, running, &kernel).map(Some)
        }
    };
    // One that is no kernel is not tried again at every start; a full or failing disk may be better the next time.
    if !matches!(put, Err(Error::Io(_))) {
        let _ = std::fs::remove_file(&from);
    }
    put
}

/// Waits until the system is up, then says so. Up: phai-init has started every service that was well before, and all stay so
/// for `CALM`. One on trial that never gets there is not good: the next start goes back.
#[cfg(unix)]
pub fn watch(dir: &Path) {
    use std::time::{Duration, Instant};
    const CALM: Duration = Duration::from_secs(20);
    let Some((place, _)) = this_machine() else { return };
    if state(Path::new("/boot")).new.is_none() {
        return;
    }
    let before = std::fs::read_to_string(dir.join(ILL_BEFORE)).unwrap_or_default();
    let mut since = Instant::now();
    while since.elapsed() < CALM {
        std::thread::sleep(Duration::from_secs(1));
        let status = std::fs::read_to_string("/run/phai-init/status").unwrap_or_default();
        if status.lines().count() < 2 || ill(&status).iter().any(|n| !before.lines().any(|b| b == n)) {
            since = Instant::now();
        }
    }
    let said = Writable::new().and_then(|b| is_up(&b.boot, place));
    match said {
        Ok(Some(Told::Good(p))) => eprintln!("phai-update: the new kernel ({}) is up: it is the one from now on", p.letter() as char),
        Ok(Some(Told::WentBack(p))) => eprintln!("phai-update: the new kernel ({}) did not come up; the one before goes on", p.letter() as char),
        Ok(None) => {}
        Err(e) => eprintln!("phai-update: the kernel on trial: {e}"),
    }
}
