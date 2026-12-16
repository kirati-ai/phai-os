//! `disk-*` (docs/ipc.md, docs/disk-encryption.md ข5): the system disk's encryption, asked from
//! ตั้งค่าไผ่'s page เข้ารหัสดิสก์. The work is `phai-luks`'s (encrypt-start, decrypt-start,
//! recovery-new); this side says where it stands and keeps the recovery key between showing it
//! and using it.
//!
//! - `disk-state`: off, on, or working (its permille, seconds left, direction and stage); a
//!   reason when the last try was called off; whether a restart is what it waits for.
//! - `disk-recovery-key`: a new recovery key, kept here for 30 minutes (only one at a time), and
//!   given back to be shown, as text and as the QR's text.
//! - `disk-recovery-save`: that key written to a USB drive (the first removable one mounted), or
//!   to `to` (a folder on one): the file's path.
//! - `disk-encrypt` (`password`): only with a key made by `disk-recovery-key` that the window has
//!   shown and had kept (`kept: true`); then `phai-luks encrypt-start` with both. A restart begins it.
//! - `disk-decrypt` (`password`): `phai-luks decrypt-start --password-stdin` started; the answer
//!   once it has checked the password and begun (or refused).
//! - `disk-recovery-new` (`password`): the kept key put in place of the disk's recovery key.
//! - `disk-cancel`: a start called off before the boot began it.
//!
//! What it bears: two windows asking at once (one key, the newest; a second encrypt refused by
//! phai-luks, which sees the journal); a key that is old or never shown (refused); a password typed
//! wrong (phai-luks says so, nothing changed); no USB drive (said, in Thai); the key never in a log.

#![cfg_attr(not(unix), allow(dead_code))]

use phai_ipc::{Code, Fault, Request};
use phai_json::Value;
use std::time::Duration;

const LUKS: &str = "/usr/local/bin/phai-luks";
const STATUS: &str = "/run/phai-encrypt.status";
const ESP: &str = "/boot";
/// How long a recovery key waits to be used after it was made.
const KEY_LIFE: Duration = Duration::from_secs(30 * 60);

fn refused(en: &str, th: &str) -> Fault {
    Fault::new(Code::Failed, format!("refused ({en}) | {th}"))
}

/// Where the work stands, from the status file's line (`PERMILLE SECONDS DIRECTION STAGE`), whether
/// a journal is on the boot partition, whether the root is mapped encrypted, and the reason a try
/// was called off (`phai-encrypt.failed`).
pub fn state(status: Option<&str>, journal: bool, encrypted: bool, failed: Option<&str>, tpm: Option<&str>) -> Value {
    let mut v: Vec<(String, Value)> = Vec::new();
    let line = status.and_then(|s| s.lines().next()).map(|l| l.split_whitespace().collect::<Vec<_>>());
    let state = match (&line, journal, encrypted) {
        (Some(w), _, _) if w.len() == 4 && w[3] != "done" && journal => {
            v.push(("permille".into(), Value::from(w[0].parse::<u64>().unwrap_or(0).min(1000) as f64)));
            v.push(("seconds_left".into(), Value::from(w[1].parse::<u64>().unwrap_or(0) as f64)));
            v.push(("direction".into(), Value::from(if w[2] == "decrypt" { "decrypt" } else { "encrypt" })));
            v.push(("stage".into(), Value::from(w[3])));
            // "shrink" before the boot began it: a restart is what it waits for
            if w[3] == "shrink" && w[0] == "0" {
                "restart"
            } else {
                "working"
            }
        }
        (_, true, _) => "restart",
        // decrypted while in use: the root stays mapped (plain now) until the next boot, so the
        // mapping alone does not say it is encrypted (seen on QEMU 2026-12-16: "on" after the end)
        (Some(w), false, _) if w.len() == 4 && w[2] == "decrypt" && w[3] == "done" => "off",
        (_, false, true) => "on",
        (_, false, false) => "off",
    };
    v.insert(0, ("state".into(), Value::from(state)));
    // on, with a TPM (phai-luks tpm-state, ข6): the key sealed to it, or sealed at the next boot
    // (the first password boot after encrypting seals it)
    if state == "on" {
        // one line, "tpm yes sealed no" (phaid's luks() keeps the last line of what it prints)
        let says = |k: &str| tpm.is_some_and(|t| t.split_whitespace().collect::<Vec<_>>().windows(2).any(|w| w[0] == k && w[1] == "yes"));
        if says("tpm") {
            v.push(("tpm".into(), Value::from(if says("sealed") { "sealed" } else { "next" })));
        }
    }
    if let Some(f) = failed.map(str::trim).filter(|f| !f.is_empty()) {
        v.push(("failed".into(), Value::from(f)));
    }
    Value::Object(v)
}

/// The text of the file a recovery key is saved in (Thai first: people read it).
pub fn key_file(key: &str, host: &str, when: &str) -> String {
    format!(
        "กุญแจกู้คืนของไผ่ · Phai recovery key\n\
         เครื่อง (machine): {host}\n\
         ทำเมื่อ (made): {when}\n\n\
         {key}\n\n\
         ใช้เมื่อลืมรหัสผ่านของดิสก์: พิมพ์ตัวเลข 48 ตัวนี้ในหน้าปลดล็อกตอนเปิดเครื่อง\n\
         ใช้เปิดไฟล์สำรองบนเครื่องใหม่: phai restore FILE --recovery\n\
         เก็บไว้ในที่ปลอดภัย แยกจากเครื่อง ใครมีกุญแจนี้ก็เปิดดิสก์และไฟล์สำรองได้\n\
         If the disk's password is forgotten, type these 48 digits at the unlock page.\n\
         To open this machine's backups on another one: phai restore FILE --recovery\n\
         Keep it safe and apart from the machine: whoever has it can open the disk and the backups.\n"
    )
}

/// The file's name: ASCII, as every USB drive's file system takes it.
pub fn key_file_name(host: &str, day: &str) -> String {
    let h: String = host.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(40).collect();
    format!("phai-recovery-{}-{day}.txt", if h.is_empty() { "machine" } else { &h })
}

/// The mount points of removable drives in /proc/mounts' text: `removable(name)` says whether the
/// disk `name` (sda, not sda1) is removable or on USB.
pub fn usb_mounts(mounts: &str, removable: impl Fn(&str) -> bool) -> Vec<String> {
    let mut out = Vec::new();
    for l in mounts.lines() {
        let f: Vec<&str> = l.split_whitespace().collect();
        if f.len() < 3 || !f[0].starts_with("/dev/sd") || f[1] == "/" || f[1].starts_with("/boot") {
            continue;
        }
        let disk: String = f[0].trim_start_matches("/dev/").chars().take_while(|c| c.is_ascii_alphabetic()).collect();
        // /proc/mounts writes a space in a path as \040
        let at = f[1].replace("\\040", " ");
        if removable(&disk) && !out.contains(&at) {
            out.push(at);
        }
    }
    out
}

#[cfg(unix)]
mod linux {
    use super::*;
    use std::io::{Read, Write};
    use std::process::{Command, Stdio};
    use std::sync::Mutex;
    use std::time::Instant;

    /// The key made by `disk-recovery-key`, when, and whether the window said it was kept.
    struct Pending {
        key: String,
        made: Instant,
        kept: bool,
    }
    static PENDING: Mutex<Option<Pending>> = Mutex::new(None);

    fn pending_key(need_kept: bool) -> Result<String, Fault> {
        let p = PENDING.lock().unwrap_or_else(|e| e.into_inner());
        match &*p {
            Some(k) if k.made.elapsed() > KEY_LIFE => Err(refused("the recovery key is too old", "กุญแจกู้คืนนี้ทำไว้นานเกิน 30 นาที ทำกุญแจใหม่แล้วเก็บอีกครั้ง")),
            Some(k) if need_kept && !k.kept => Err(refused("the recovery key was not kept", "ต้องเก็บกุญแจกู้คืนก่อน")),
            Some(k) => Ok(k.key.clone()),
            None => Err(refused("no recovery key made", "ยังไม่มีกุญแจกู้คืน")),
        }
    }

    /// The backups' recovery key set to the disk's (a failure is logged: the disk's own step is
    /// done, and the backup page offers it again).
    fn same_key_for_backups(digits: &[u8]) {
        let Ok(_one) = crate::BUSY.try_lock() else {
            eprintln!("phaid: the backups keep their recovery key for now (a backup is running); set it again from the backup page");
            return;
        };
        if let Err(e) = crate::backup_keys::set_recovery(std::path::Path::new(phai_backup::seal::KEYS), std::path::Path::new(phai_backup::DEFAULT_DEST), std::path::Path::new(crate::backup_keys::SQL_COPIES), digits) {
            eprintln!("phaid: the backups' recovery key was not set: {}", e.message);
        }
    }

    fn forget_key() {
        if let Some(mut p) = PENDING.lock().unwrap_or_else(|e| e.into_inner()).take() {
            wipe(&mut p.key);
        }
    }

    /// The key's bytes written over in their own buffer before it is freed (the length kept, so
    /// no new buffer is made).
    fn wipe(s: &mut String) {
        let n = s.len();
        s.clear();
        s.extend(std::iter::repeat_n('0', n));
        s.clear();
    }

    /// phai-luks run with `input` on its standard input: its first line of output, or the Thai
    /// and English of its error.
    fn luks(args: &[&str], input: &[u8], wait: Duration) -> Result<String, Fault> {
        let mut c = Command::new(LUKS).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| Fault::new(Code::Failed, format!("{LUKS}: {e}")))?;
        if let Some(mut i) = c.stdin.take() {
            let _ = i.write_all(input);
        }
        let started = Instant::now();
        loop {
            match c.try_wait() {
                Ok(Some(st)) => {
                    let mut out = String::new();
                    let mut err = String::new();
                    if let Some(mut o) = c.stdout.take() {
                        let _ = o.read_to_string(&mut out);
                    }
                    if let Some(mut e) = c.stderr.take() {
                        let _ = e.read_to_string(&mut err);
                    }
                    return if st.success() { Ok(out.lines().last().unwrap_or("").to_string()) } else { Err(thai_error(err.trim())) };
                }
                Ok(None) if started.elapsed() > wait => {
                    let _ = c.kill();
                    let _ = c.wait();
                    return Err(Fault::new(Code::Failed, format!("{LUKS} {}: took over {} s", args.join(" "), wait.as_secs())));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(100)),
                Err(e) => return Err(Fault::new(Code::Failed, e.to_string())),
            }
        }
    }

    /// phai-luks's English error, with the Thai a person reads for the ones a window meets.
    fn thai_error(en: &str) -> Fault {
        let th = if en.contains("password is not this disk's") || en.contains("password opens another") {
            "รหัสผ่านไม่ใช่ของดิสก์นี้ ยังไม่ได้เปลี่ยนอะไร"
        } else if en.contains("that is the recovery key") {
            "นี่คือกุญแจกู้คืน ให้ใส่รหัสผ่านของดิสก์"
        } else if en.contains("already going on") || en.contains("is going on") {
            "กำลังเข้ารหัสหรือถอดรหัสอยู่ รอให้เสร็จก่อน"
        } else if en.contains("MiB free") {
            "ดิสก์ระบบเหลือที่ว่างไม่พอ ต้องว่างอย่างน้อย 80 MiB"
        } else if en.contains("only ext4") {
            "เข้ารหัสได้เฉพาะดิสก์ระบบที่เป็น ext4"
        } else if en.contains("already encrypted") {
            "ดิสก์ระบบเข้ารหัสอยู่แล้ว"
        } else {
            "ทำไม่สำเร็จ ยังไม่ได้เปลี่ยนอะไร"
        };
        Fault::new(Code::Failed, format!("refused ({en}) | {th}"))
    }

    fn hostname() -> String {
        std::fs::read_to_string("/etc/hostname").map(|h| h.trim().to_string()).unwrap_or_default()
    }

    fn removable(disk: &str) -> bool {
        let base = format!("/sys/block/{disk}");
        std::fs::read_to_string(format!("{base}/removable")).is_ok_and(|r| r.trim() == "1") || std::fs::canonicalize(&base).is_ok_and(|p| p.to_string_lossy().contains("/usb"))
    }

    /// Today as YYYYMMDD (UTC) and the time as people read it, from the clock alone.
    fn today() -> (String, String) {
        let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let days = (s / 86400) as i64;
        // Howard Hinnant's civil_from_days
        let z = days + 719468;
        let era = z.div_euclid(146097);
        let doe = z - era * 146097;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = yoe + era * 400 + i64::from(m <= 2);
        (format!("{y:04}{m:02}{d:02}"), format!("{y:04}-{m:02}-{d:02} {:02}:{:02} UTC", s / 3600 % 24, s / 60 % 60))
    }

    pub fn command(req: &Request) -> Result<Value, Fault> {
        let text = |n: &str| super::super::text_arg(req, n);
        match req.cmd.as_str() {
            "disk-state" => {
                let journal = (0..2).any(|i| std::path::Path::new(&format!("{ESP}/phai-encrypt.{i}")).exists());
                let encrypted = std::path::Path::new("/dev/mapper/phai-root").exists();
                let tpm = if encrypted && !journal { luks(&["tpm-state"], b"", Duration::from_secs(10)).ok() } else { None };
                let mut v = state(std::fs::read_to_string(STATUS).ok().as_deref(), journal, encrypted, std::fs::read_to_string(format!("{ESP}/phai-encrypt.failed")).ok().as_deref(), tpm.as_deref());
                // the backups share the recovery key (backup-format.md 6.1): whether they have one
                let has = phai_backup::seal::Keyring::load(std::path::Path::new(phai_backup::seal::KEYS)).is_ok_and(|r| r.recovery().is_some());
                if let Value::Object(m) = &mut v {
                    m.push(("backup_recovery".into(), Value::from(has)));
                }
                Ok(v)
            }
            "disk-recovery-key" => {
                let key = luks(&["recovery-key"], b"", Duration::from_secs(10))?;
                // 48 digits in 8 groups (phai-luks checks each group again when it is used)
                if key.len() != 55 || key.bytes().filter(u8::is_ascii_digit).count() != 48 {
                    return Err(Fault::new(Code::Failed, "phai-luks recovery-key gave no key"));
                }
                forget_key();
                *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(Pending { key: key.clone(), made: Instant::now(), kept: false });
                Ok(Value::object([("key", Value::from(key.as_str()))]))
            }
            "disk-recovery-kept" => {
                pending_key(false)?;
                if let Some(p) = PENDING.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                    p.kept = true;
                }
                Ok(Value::object([("kept", Value::from(true))]))
            }
            "disk-recovery-save" => {
                let key = pending_key(false)?;
                let dir = match text("to") {
                    Some(t) => t.to_string(),
                    None => usb_mounts(&std::fs::read_to_string("/proc/mounts").unwrap_or_default(), removable).into_iter().next().ok_or_else(|| refused("no USB drive", "ไม่พบ USB เสียบ USB แล้วลองอีกครั้ง"))?,
                };
                let (day, when) = today();
                let host = hostname();
                let path = format!("{}/{}", dir.trim_end_matches('/'), key_file_name(&host, &day));
                let r = std::fs::File::create(&path).and_then(|mut f| {
                    f.write_all(key_file(&key, &host, &when).as_bytes())?;
                    f.sync_all()
                });
                r.map_err(|e| refused(&format!("{path}: {e}"), "เขียนลง USB ไม่ได้"))?;
                // read back: a drive pulled out half way is not "saved"
                if !std::fs::read_to_string(&path).is_ok_and(|t| t.contains(&key)) {
                    return Err(refused(&format!("{path}: not the same when read back"), "อ่านไฟล์ที่เขียนลง USB กลับมาไม่ตรง"));
                }
                if let Some(p) = PENDING.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                    p.kept = true;
                }
                Ok(Value::object([("file", Value::from(path.as_str()))]))
            }
            "disk-encrypt" => {
                let pass = text("password").filter(|p| !p.is_empty()).ok_or_else(|| refused("no password", "ใส่รหัสผ่าน"))?;
                if pass.contains('\n') {
                    return Err(refused("a password of one line", "รหัสผ่านต้องเป็นบรรทัดเดียว"));
                }
                let key = pending_key(true)?;
                let digits: String = key.chars().filter(char::is_ascii_digit).collect();
                let mut input = format!("{pass}\n{digits}\n").into_bytes();
                let r = luks(&["encrypt-start"], &input, Duration::from_secs(300));
                input.fill(0);
                r?;
                // one recovery key for the machine: its backups take it too (backup-format.md 6.4)
                same_key_for_backups(digits.as_bytes());
                forget_key();
                Ok(Value::object([("restart", Value::from(true))]))
            }
            "backup-keys" => Ok(crate::backup_keys::state(std::path::Path::new(phai_backup::seal::KEYS), std::path::Path::new(phai_backup::DEFAULT_DEST))),
            "backup-recovery-set" => {
                // typed (the same paper again, on a new machine), or the key this page made and kept
                let (digits, from_page) = match text("recovery") {
                    Some(t) => (crate::backup_keys::typed(t)?, false),
                    None => (pending_key(true)?.bytes().filter(u8::is_ascii_digit).collect(), true),
                };
                let _one = crate::BUSY.try_lock().map_err(|_| refused("busy: a backup, restore or update is running", "กำลังสำรองหรือกู้คืนอยู่ ลองอีกครั้งเมื่อเสร็จ"))?;
                let v = crate::backup_keys::set_recovery(std::path::Path::new(phai_backup::seal::KEYS), std::path::Path::new(phai_backup::DEFAULT_DEST), std::path::Path::new(crate::backup_keys::SQL_COPIES), &digits)?;
                if from_page {
                    forget_key();
                }
                Ok(v)
            }
            "disk-recovery-new" => {
                let pass = text("password").filter(|p| !p.is_empty() && !p.contains('\n')).ok_or_else(|| refused("no password", "ใส่รหัสผ่านของดิสก์"))?;
                let key = pending_key(true)?;
                let mut input = format!("{pass}\n{key}\n").into_bytes();
                let r = luks(&["recovery-new"], &input, Duration::from_secs(120));
                input.fill(0);
                r?;
                let digits: Vec<u8> = key.bytes().filter(u8::is_ascii_digit).collect();
                same_key_for_backups(&digits);
                forget_key();
                Ok(Value::object([("replaced", Value::from(true))]))
            }
            "disk-decrypt" => {
                let pass = text("password").filter(|p| !p.is_empty() && !p.contains('\n')).ok_or_else(|| refused("no password", "ใส่รหัสผ่านของดิสก์"))?;
                // it runs to the end by itself (a service carries it on after a restart): the
                // answer when it has refused, or when its status says it has begun
                let _ = std::fs::remove_file(STATUS);
                let mut c = Command::new(LUKS).args(["decrypt-start", "--password-stdin"]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| Fault::new(Code::Failed, format!("{LUKS}: {e}")))?;
                if let Some(mut i) = c.stdin.take() {
                    let mut b = format!("{pass}\n").into_bytes();
                    let _ = i.write_all(&b);
                    b.fill(0);
                }
                let started = Instant::now();
                loop {
                    if let Ok(Some(st)) = c.try_wait() {
                        let mut err = String::new();
                        if let Some(mut e) = c.stderr.take() {
                            let _ = e.read_to_string(&mut err);
                        }
                        return if st.success() { Ok(Value::object([("done", Value::from(true))])) } else { Err(thai_error(err.trim())) };
                    }
                    if std::fs::read_to_string(STATUS).is_ok_and(|s| s.contains("decrypt")) {
                        // left running; its stderr no longer read
                        std::thread::spawn(move || {
                            let _ = c.wait();
                        });
                        return Ok(Value::object([("started", Value::from(true))]));
                    }
                    if started.elapsed() > Duration::from_secs(120) {
                        std::thread::spawn(move || {
                            let _ = c.wait();
                        });
                        return Ok(Value::object([("started", Value::from(true))]));
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
            "disk-cancel" => {
                luks(&["encrypt-cancel"], b"", Duration::from_secs(60))?;
                Ok(Value::object([("cancelled", Value::from(true))]))
            }
            other => Err(Fault::new(Code::UnknownCommand, other.to_string())),
        }
    }
}

#[cfg(unix)]
pub use linux::command;

#[cfg(not(unix))]
pub fn command(req: &Request) -> Result<Value, Fault> {
    Err(Fault::new(Code::Failed, format!("{}: Linux only", req.cmd)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get<'a>(v: &'a Value, k: &str) -> Option<&'a Value> {
        match v {
            Value::Object(m) => m.iter().find(|(n, _)| n == k).map(|(_, v)| v),
            _ => None,
        }
    }

    #[test]
    fn where_the_disk_stands() {
        let s = |v: &Value| get(v, "state").and_then(Value::as_str).unwrap().to_string();
        assert_eq!(s(&state(None, false, false, None, None)), "off");
        assert_eq!(s(&state(None, false, true, None, None)), "on");
        // ended while in use: decrypted is off though the root is still mapped, encrypted is on
        assert_eq!(s(&state(Some("1000 0 decrypt done\n"), false, true, None, None)), "off");
        assert_eq!(s(&state(Some("1000 0 encrypt done\n"), false, true, None, None)), "on");
        // started, the boot not yet: a restart is what it waits for
        assert_eq!(s(&state(Some("0 0 encrypt shrink\n"), true, false, None, None)), "restart");
        assert_eq!(s(&state(None, true, false, None, None)), "restart");
        let w = state(Some("371 1200 encrypt move\n"), true, true, None, None);
        assert_eq!(s(&w), "working");
        assert_eq!(get(&w, "permille").and_then(Value::as_f64), Some(371.0));
        assert_eq!(get(&w, "seconds_left").and_then(Value::as_f64), Some(1200.0));
        assert_eq!(get(&w, "direction").and_then(Value::as_str), Some("encrypt"));
        let d = state(Some("400 60 decrypt move\n"), true, true, None, None);
        assert_eq!(get(&d, "direction").and_then(Value::as_str), Some("decrypt"));
        // done, the journal gone: on; a stale line with no journal is not "working"
        assert_eq!(s(&state(Some("1000 0 encrypt done\n"), false, true, None, None)), "on");
        assert_eq!(s(&state(Some("500 9 encrypt move\n"), false, false, None, None)), "off");
        // nonsense in the file: no figure over 1000, nothing taken as working without four words
        let odd = state(Some("99999 x encrypt move"), true, true, None, None);
        assert_eq!(get(&odd, "permille").and_then(Value::as_f64), Some(1000.0));
        assert_eq!(s(&state(Some("garbage"), true, true, None, None)), "restart");
        let f = state(None, false, false, Some("resize2fs failed\n"), None);
        assert_eq!(get(&f, "failed").and_then(Value::as_str), Some("resize2fs failed"));
        assert!(get(&state(None, false, false, Some("  \n"), None), "failed").is_none());
        // a TPM (ข6): said only while it is on; sealed, or sealed at the next boot
        let t = |x: Option<&str>| get(&state(None, false, true, None, x), "tpm").and_then(Value::as_str).map(str::to_string);
        assert_eq!(t(Some("tpm yes sealed yes")).as_deref(), Some("sealed"));
        assert_eq!(t(Some("tpm yes sealed no")).as_deref(), Some("next"));
        assert_eq!(t(Some("tpm no sealed no")), None);
        assert_eq!(t(None), None);
        assert_eq!(t(Some("tpm no sealed yes")), None, "a key sealed to a TPM that is not here says nothing");
        assert!(get(&state(None, false, false, None, Some("tpm yes sealed yes")), "tpm").is_none(), "off says nothing of it");
    }

    #[test]
    fn a_kept_recovery_key() {
        let t = key_file("000011-000022", "office-pc", "2026-12-16 10:00 UTC");
        assert!(t.starts_with("กุญแจกู้คืนของไผ่") && t.contains("\n000011-000022\n") && t.contains("office-pc"));
        // one key for the disk and the backups: the paper says both (backup-format.md 6.1)
        assert!(t.contains("phai restore FILE --recovery") && t.contains("ไฟล์สำรอง"));
        assert_eq!(key_file_name("office-pc", "20261216"), "phai-recovery-office-pc-20261216.txt");
        assert_eq!(key_file_name("ไผ่/../x", "20261216"), "phai-recovery-x-20261216.txt");
        assert_eq!(key_file_name("", "20261216"), "phai-recovery-machine-20261216.txt");
        let mounts = "/dev/sda2 / ext4 rw 0 0\n/dev/sda1 /boot vfat rw 0 0\n/dev/sdb1 /media/My\\040USB vfat rw 0 0\n/dev/sdc1 /mnt/data ext4 rw 0 0\n/dev/sdb2 /media/b vfat rw 0 0\nproc /proc proc rw 0 0\n";
        assert_eq!(usb_mounts(mounts, |d| d == "sdb"), vec!["/media/My USB".to_string(), "/media/b".to_string()]);
        // the system's own disk never, even if it says it is removable (a live USB)
        assert_eq!(usb_mounts(mounts, |_| true), vec!["/media/My USB".to_string(), "/mnt/data".to_string(), "/media/b".to_string()]);
        assert!(usb_mounts(mounts, |_| false).is_empty());
    }
}
