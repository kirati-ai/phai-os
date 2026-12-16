//! `phai-luks`: Phai's disk encryption on the command line (docs/disk-encryption.md). Console
//! text is English (the Linux console cannot draw Thai); people use ตั้งค่าไผ่'s page and the
//! boot's Thai screen, which call the same library.
//!
//!   phai-luks format DEVICE --yes [--sector-size 4096] [--label L] [--pbkdf2 N | --argon2 T,MIB,CPUS]
//!   phai-luks dump DEVICE                    what the header says (no secrets)
//!   phai-luks open DEVICE NAME               /dev/mapper/NAME through dm-crypt
//!   phai-luks close NAME
//!   phai-luks add-key DEVICE [--pbkdf2 N]    first line: a passphrase that opens; second: the new one
//!   phai-luks remove-key DEVICE SLOT
//!   phai-luks check DEVICE                   does the passphrase open (exit 0) or not (exit 2)
//!   phai-luks xts KEYHEX SECTOR [UNIT]       stdin encrypted as dm-crypt's aes-xts-plain64 (SECTOR in 512s)
//!
//! The system's own disk, in place while it runs (docs/disk-encryption.md ข4; inplace.rs):
//!   phai-luks encrypt-start [--pbkdf2 N | --argon2 T,MIB,CPUS]   the password on stdin; restart after
//!   phai-luks encrypt-run                    the service's: carries the work on (each boot)
//!   phai-luks encrypt-status                 PERMILLE SECONDS_LEFT DIRECTION STAGE, or none
//!   phai-luks encrypt-cancel                 only before the boot has begun it
//!   phai-luks encrypt-start ...              a second line on stdin: the recovery key (recovery-key)
//!   phai-luks decrypt-start [--password-stdin]   the encrypted root back to plain, at once
//!   phai-luks recovery-key                   a new recovery key printed (48 digits, 8 groups)
//!   phai-luks recovery-new                   stdin: the password, the new recovery key: replaced
//!   phai-luks tpm-check DEV                  whether the TPM gives DEV's key now (nothing written)
//!   phai-luks tpm-state                      one line, "tpm yes|no sealed yes|no" (the root's key in the TPM)
//!
//! A passphrase is the first line of standard input (without its newline), or the whole of
//! `--key-file FILE`. It is never an argument (arguments are visible to every process).

#[cfg(target_os = "linux")]
mod inplace;

use phai_luks::luks::{FormatOptions, Limits, NewKdf};
use phai_luks::{Error, Luks, Secret};
use std::io::{Read, Write};
use std::process::ExitCode;
use std::time::Duration;

fn usage() -> ExitCode {
    eprintln!("usage: phai-luks format|dump|open|close|add-key|remove-key|check|xts|encrypt-start|encrypt-run|encrypt-status|encrypt-cancel|decrypt-start|recovery-key|recovery-new|tpm-state|tpm-check ... (see the source's head)");
    ExitCode::from(64)
}

struct Args {
    words: Vec<String>,
    opts: Vec<(String, Option<String>)>,
}

fn parse_args() -> Args {
    let mut words = Vec::new();
    let mut opts = Vec::new();
    let mut it = std::env::args().skip(1).peekable();
    while let Some(a) = it.next() {
        if let Some(name) = a.strip_prefix("--") {
            let takes = matches!(name, "sector-size" | "label" | "pbkdf2" | "argon2" | "key-file" | "data-offset");
            let v = if takes { it.next() } else { None };
            opts.push((name.to_string(), v));
        } else {
            words.push(a);
        }
    }
    Args { words, opts }
}

impl Args {
    fn opt(&self, name: &str) -> Option<&str> {
        self.opts.iter().find(|(n, _)| n == name).and_then(|(_, v)| v.as_deref())
    }
    fn flag(&self, name: &str) -> bool {
        self.opts.iter().any(|(n, _)| n == name)
    }
}

/// Passphrases: the key file whole, or stdin's lines. Kept as secrets.
struct Input {
    lines: Vec<Secret>,
}

impl Input {
    fn read(args: &Args, wanted: usize) -> std::io::Result<Input> {
        if let Some(f) = args.opt("key-file") {
            let b = std::fs::read(f)?;
            return Ok(Input { lines: vec![Secret::new(b)] });
        }
        let mut all = Vec::new();
        std::io::stdin().take(1 << 20).read_to_end(&mut all)?;
        let mut lines: Vec<Secret> = all.split(|&b| b == b'\n').take(wanted).map(|l| Secret::new(l.strip_suffix(b"\r").unwrap_or(l).to_vec())).collect();
        all.fill(0);
        lines.retain(|l| !l.is_empty());
        Ok(Input { lines })
    }
}

/// The most Argon2 may take here: three quarters of the memory, at most 4 GiB.
fn limits() -> Limits {
    Limits::for_this_machine()
}

fn new_kdf(args: &Args, recovery: bool) -> Result<NewKdf, String> {
    if let Some(n) = args.opt("pbkdf2") {
        let iterations = n.parse().map_err(|_| format!("--pbkdf2 {n}"))?;
        return Ok(NewKdf::Pbkdf2 { hash: phai_crypto::pbkdf2::Hash::Sha256, iterations });
    }
    if let Some(a) = args.opt("argon2") {
        let v: Vec<u32> = a.split(',').filter_map(|x| x.parse().ok()).collect();
        if v.len() != 3 {
            return Err(format!("--argon2 TIME,MIB,CPUS, not {a}"));
        }
        return Ok(NewKdf::Argon2id { time: v[0], memory_kib: v[1] * 1024, cpus: v[2] });
    }
    if recovery {
        return Ok(NewKdf::bench_pbkdf2(phai_crypto::pbkdf2::Hash::Sha256, Duration::from_millis(250)));
    }
    let l = limits();
    let cpus = std::thread::available_parallelism().map(|n| n.get() as u32).unwrap_or(1).min(4);
    NewKdf::bench_argon2id(Duration::from_secs(2), (1024 * 1024).min(l.max_argon2_kib / 2), cpus).map_err(|e| e.to_string())
}

fn open_rw(path: &str) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new().read(true).write(true).open(path)
}

/// The device for `format`, which destroys it: opened exclusively (O_EXCL on a block device), so
/// the kernel refuses one that is mounted, swapped on, a mapping's or a RAID's (EBUSY). The disks'
/// names change between boots (sda and sdb swapped on the test VM, 2026-12-16): a name typed from
/// an earlier boot must not wipe the system's own disk.
fn open_exclusive(path: &str) -> Result<std::fs::File, String> {
    let mut o = std::fs::OpenOptions::new();
    o.read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.custom_flags(0o200); // O_EXCL
    }
    o.open(path).map_err(|e| {
        if e.raw_os_error() == Some(16) {
            format!("{path} is in use (mounted, swap, or held by a mapping): not formatted")
        } else {
            format!("{path}: {e}")
        }
    })
}

fn run() -> Result<ExitCode, String> {
    let args = parse_args();
    let Some(cmd) = args.words.first().map(String::as_str) else { return Ok(usage()) };
    let err = |e: Error| e.to_string();
    match (cmd, args.words.len()) {
        ("format", 2) => {
            if !args.flag("yes") {
                return Err("format destroys what is on the device: add --yes".into());
            }
            let mut opts = FormatOptions { kdf: new_kdf(&args, false)?, ..FormatOptions::default() };
            if let Some(s) = args.opt("sector-size") {
                opts.sector_size = s.parse().map_err(|_| format!("--sector-size {s}"))?;
            }
            if let Some(l) = args.opt("label") {
                opts.label = l.into();
            }
            if let Some(o) = args.opt("data-offset") {
                opts.data_offset = o.parse::<u64>().map_err(|_| format!("--data-offset {o}"))? * 512;
            }
            if let NewKdf::Pbkdf2 { iterations, .. } = opts.kdf {
                opts.digest_iterations = iterations.clamp(1000, 100_000);
            }
            let input = Input::read(&args, 1).map_err(|e| e.to_string())?;
            let pass = input.lines.first().ok_or("no passphrase on standard input")?;
            let mut f = open_exclusive(&args.words[1])?;
            let (l, _key) = Luks::format(&mut f, &opts, pass.bytes()).map_err(err)?;
            println!("formatted {} as LUKS2, UUID {}", args.words[1], l.header.uuid);
            Ok(ExitCode::SUCCESS)
        }
        ("dump", 2) => {
            let mut f = std::fs::File::open(&args.words[1]).map_err(|e| format!("{}: {e}", args.words[1]))?;
            let l = Luks::read(&mut f).map_err(err)?;
            println!("UUID: {}\nLabel: {}\nHeader size: {}\nSeqid: {}\nRepair needed: {}", l.header.uuid, l.header.label, l.header.hdr_size, l.header.seqid, l.header.needs_repair);
            for s in &l.meta.segments {
                println!("Segment {}: {} offset {} size {} cipher {} sector {}", s.id, s.kind, s.offset, s.size.map_or("dynamic".into(), |z| z.to_string()), s.encryption, s.sector_size);
            }
            for k in &l.meta.keyslots {
                let kdf = match &k.kdf {
                    Some(phai_luks::meta::Kdf::Argon2 { kind, time, memory_kib, cpus, .. }) => format!("{kind:?} time {time} memory {memory_kib} KiB cpus {cpus}"),
                    Some(phai_luks::meta::Kdf::Pbkdf2 { hash, iterations, .. }) => format!("pbkdf2 {} {iterations}", hash.name()),
                    None => "-".into(),
                };
                println!("Keyslot {}: {} key {} bytes, area {}+{}, priority {}, {kdf}", k.id, k.kind, k.key_size, k.area_offset, k.area_size, k.priority);
            }
            for r in &l.meta.config.requirements {
                println!("Requirement: {r}");
            }
            Ok(ExitCode::SUCCESS)
        }
        ("check", 2) => {
            let input = Input::read(&args, 1).map_err(|e| e.to_string())?;
            let pass = input.lines.first().ok_or("no passphrase on standard input")?;
            let mut f = std::fs::File::open(&args.words[1]).map_err(|e| format!("{}: {e}", args.words[1]))?;
            let l = Luks::read(&mut f).map_err(err)?;
            match l.unlock(&mut f, pass.bytes(), &limits()) {
                Ok((slot, _)) => {
                    println!("keyslot {slot} opens");
                    Ok(ExitCode::SUCCESS)
                }
                Err(Error::WrongPassphrase) => {
                    eprintln!("no keyslot opens with this passphrase");
                    Ok(ExitCode::from(2))
                }
                Err(e) => Err(e.to_string()),
            }
        }
        ("add-key", 2) => {
            let input = Input::read(&args, 2).map_err(|e| e.to_string())?;
            let (Some(old), Some(new)) = (input.lines.first(), input.lines.get(1)) else {
                return Err("two lines on standard input: a passphrase that opens, then the new one".into());
            };
            let kdf = new_kdf(&args, args.flag("recovery"))?;
            let mut f = open_rw(&args.words[1]).map_err(|e| format!("{}: {e}", args.words[1]))?;
            let mut l = Luks::read(&mut f).map_err(err)?;
            let (_, key) = l.unlock(&mut f, old.bytes(), &limits()).map_err(err)?;
            let slot = l.add_keyslot(&mut f, &key, new.bytes(), kdf, if args.flag("recovery") { Some(2) } else { None }).map_err(err)?;
            println!("keyslot {slot} added");
            Ok(ExitCode::SUCCESS)
        }
        ("remove-key", 3) => {
            let slot: u32 = args.words[2].parse().map_err(|_| format!("keyslot {}", args.words[2]))?;
            let mut f = open_rw(&args.words[1]).map_err(|e| format!("{}: {e}", args.words[1]))?;
            let mut l = Luks::read(&mut f).map_err(err)?;
            l.remove_keyslot(&mut f, slot, args.flag("last")).map_err(err)?;
            println!("keyslot {slot} removed");
            Ok(ExitCode::SUCCESS)
        }
        ("xts", 3 | 4) => {
            let key = Secret::new(hex(&args.words[1]).ok_or("KEYHEX")?);
            let sector: u64 = args.words[2].parse().map_err(|_| "SECTOR")?;
            let size: usize = args.words.get(3).map_or(Ok(512), |s| s.parse()).map_err(|_| "SECTOR_SIZE")?;
            let x = phai_crypto::aes::Xts::new(key.bytes()).ok_or("a 32- or 64-byte key")?;
            let mut data = Vec::new();
            std::io::stdin().read_to_end(&mut data).map_err(|e| e.to_string())?;
            if data.len() % size != 0 {
                return Err(format!("standard input is not whole {size}-byte sectors"));
            }
            x.encrypt_sectors(sector, size, &mut data);
            std::io::stdout().write_all(&data).map_err(|e| e.to_string())?;
            Ok(ExitCode::SUCCESS)
        }
        #[cfg(target_os = "linux")]
        ("encrypt-start", 1) => {
            let input = Input::read(&args, 2).map_err(|e| e.to_string())?;
            let pass = input.lines.first().ok_or("no password on standard input")?;
            let recovery = match input.lines.get(1) {
                Some(r) => Some((r, new_kdf(&args, true)?)),
                None => None,
            };
            inplace::start(new_kdf(&args, false)?, pass, recovery)
        }
        #[cfg(target_os = "linux")]
        ("tpm-state", 1) => {
            // for the settings page (phaid's disk-state): whether the machine has a TPM, and
            // whether the running root's key is sealed to it
            let tpm = phai_tpm::dev::Device::present();
            let sealed = phai_luks::tpm::root_device().and_then(|d| std::fs::File::open(d).ok()).and_then(|mut f| Luks::read(&mut f).ok()).is_some_and(|l| !phai_luks::tpm::tokens(&l).is_empty());
            println!("tpm {} sealed {}", if tpm { "yes" } else { "no" }, if sealed { "yes" } else { "no" });
            Ok(ExitCode::SUCCESS)
        }
        #[cfg(target_os = "linux")]
        ("tpm-check", 2) => {
            // whether the TPM gives DEV's key now (it should not once the boot has opened it:
            // PCR 9 is extended then); nothing is written
            let mut f = std::fs::File::open(&args.words[1]).map_err(|e| format!("{}: {e}", args.words[1]))?;
            let l = Luks::read(&mut f).map_err(err)?;
            let mut t = phai_tpm::Tpm::new(phai_tpm::dev::Device::open().map_err(|e| e.to_string())?);
            match phai_luks::tpm::unlock(&l, &mut f, &mut t, &limits()) {
                Ok((slot, _)) => println!("the TPM gives the key (keyslot {slot})"),
                Err(e) => println!("the TPM does not give the key: {e}"),
            }
            Ok(ExitCode::SUCCESS)
        }
        ("recovery-key", 1) => {
            // a new key to show and keep before it is given to encrypt-start or recovery-new
            println!("{}", phai_luks::recovery::text(&phai_luks::recovery::new().map_err(err)?));
            Ok(ExitCode::SUCCESS)
        }
        #[cfg(target_os = "linux")]
        ("recovery-new", 1) => {
            let input = Input::read(&args, 2).map_err(|e| e.to_string())?;
            let (Some(pass), Some(new)) = (input.lines.first(), input.lines.get(1)) else {
                return Err("the password and the new recovery key on standard input, a line each".into());
            };
            let digits = Secret::new(new.bytes().iter().copied().filter(u8::is_ascii_digit).collect());
            inplace::recovery_new(pass, &digits, new_kdf(&args, true)?)
        }
        #[cfg(target_os = "linux")]
        ("encrypt-run", 1) => inplace::carry_on(),
        #[cfg(target_os = "linux")]
        ("encrypt-status", 1) => inplace::show(),
        #[cfg(target_os = "linux")]
        ("encrypt-cancel", 1) => inplace::cancel(),
        #[cfg(target_os = "linux")]
        ("decrypt-start", 1) => {
            // --password-stdin: from a window, the disk's password checked first
            if args.flag("password-stdin") {
                let input = Input::read(&args, 1).map_err(|e| e.to_string())?;
                inplace::decrypt(Some(input.lines.first().ok_or("no password on standard input")?))
            } else {
                inplace::decrypt(None)
            }
        }
        ("open", 3) => open(&args),
        ("close", 2) => close(&args.words[1]),
        _ => Ok(usage()),
    }
}

fn hex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

#[cfg(target_os = "linux")]
fn open(args: &Args) -> Result<ExitCode, String> {
    let dev = &args.words[1];
    let name = &args.words[2];
    let input = Input::read(args, 1).map_err(|e| e.to_string())?;
    let pass = input.lines.first().ok_or("no passphrase on standard input")?;
    let mut f = std::fs::File::open(dev).map_err(|e| format!("{dev}: {e}"))?;
    let l = Luks::read(&mut f).map_err(|e| e.to_string())?;
    let (slot, key) = l.unlock(&mut f, pass.bytes(), &limits()).map_err(|e| e.to_string())?;
    let mapped = phai_luks::luks::activate(&l, &mut f, dev, name, &key, args.flag("readonly")).map_err(|e| e.to_string())?;
    println!("keyslot {slot} opened {dev} as {mapped}");
    Ok(ExitCode::SUCCESS)
}

#[cfg(target_os = "linux")]
fn close(name: &str) -> Result<ExitCode, String> {
    phai_luks::luks::deactivate(name).map_err(|e| e.to_string())?;
    Ok(ExitCode::SUCCESS)
}

#[cfg(not(target_os = "linux"))]
fn open(_: &Args) -> Result<ExitCode, String> {
    Err("open needs Linux's device-mapper".into())
}

#[cfg(not(target_os = "linux"))]
fn close(_: &str) -> Result<ExitCode, String> {
    Err("close needs Linux's device-mapper".into())
}

fn main() -> ExitCode {
    match run() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("phai-luks: {e}");
            ExitCode::FAILURE
        }
    }
}
