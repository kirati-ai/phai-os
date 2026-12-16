//! What Phai SQL does to the databases themselves (stage ฐ3, docs/sql.md): a copy of each database
//! every night and when asked, a database brought back from a copy, a MySQL or MariaDB dump
//! imported, and the tables an `ai` or `guest` user may read. All of it through phai-sql's own
//! engine (`Database::backup_to`, `restore_from`, `server::import_mysql`, `server::grant`): no
//! second reader of the format here. Run as root: by the window, and every night by
//! `phai-roles sql --backup nightly` (/etc/periodic/daily/phai-sql).
//!
//! The copies live in [`BACKUPS`], one folder a time (`20261209-190000-nightly`, UTC), each
//! database a `.phdb.sealed` file and `info`: when, why, each copy's SHA-256 and size (of the
//! database inside the seal), what was left out and why, `end N` last. A copy is sealed as the
//! machine's backups are (docs/backup-format.md 6: the machine key and the recovery key, the same
//! 48 digits as the disk), so the users' password hashes and the data never lie on the disk in the
//! clear (security.md hole 3). In a rescue, `phai-roles sql --open-copy FILE.phdb.sealed OUT.phdb
//! [--recovery]` gives back the `.phdb` anyone's SQLite or phai-sql opens by hand. Not in the machine's
//! own backup (`phai backup`): a database is never written over a running server's file by
//! renaming, only through phai-sql's restore, which other connections see whole or not at all.
//!
//! What it bears:
//! - The server reading and writing all the while: `backup_to` copies one moment (a read
//!   transaction), `restore_from` writes one transaction; a database being written waits (busy).
//! - Two at once (the window and the night): one lock file ([`lock`]); the window is told to wait,
//!   the night's job waits (up to an hour, [`NIGHT_WAITS`]) so the night still gets its copy.
//! - A copy left half made (power cut, full disk): made in `.making-NAME`, renamed only when whole
//!   with `info` synced; a `.making-` folder is removed by the next run.
//! - The disk too small: counted first (each file and its WAL); nothing started, older copies kept.
//! - A file phai-sql cannot read (broken, encrypted with a key it is not given): left out, named in
//!   `info` with the reason; a night with any left out never removes older nights.
//! - Thousands of databases, or of folders in the backups: every step is one pass; at most
//!   [`MOST_NIGHTS`] folders read.
//! - A copy changed or broken since: its SHA-256 is checked again before it is brought back.
//! - A broken database brought back: the broken files are moved aside (`NAME.phdb.broken-TIME`),
//!   never deleted, then the copy put in its place.
//! - A dump: all of it or nothing (phai-sql's import); a database there already is copied first
//!   (`before`); at most [`MOST_DUMP`] bytes (phai-sql reads the whole script at once), `.sql.gz`
//!   unpacked within the same limit; not UTF-8 refused with a word on how to export it.
//! - Copies made before sealing (`.phdb`): sealed by the next copy, read back first, then removed.
//! - A sealed copy brought back: opened into `.open-NAME.phdb` beside the folders (0600, written
//!   whole), its SHA-256 checked, restored from, removed; one left by a cut is removed by the next
//!   restore. A key that does not open it, or a chunk changed, is refused before anything changes.
//! - Root's writes: every file of the role's folder is given back to the user phai-sql
//!   ([`own`]), or the server could not write what root made (`-shm`, a new database).

#![cfg_attr(not(unix), allow(dead_code))]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// The copies, one folder a time, root's only (0700).
pub const BACKUPS: &str = "/var/backups/phai-sql";
/// Copies kept of each kind: the last 7 nights (as the machine's own, milestone ก7), the last 7
/// made by hand, the last 7 made before a restore or an import.
pub const KEEP: usize = 7;
pub const FORMAT: &str = "1";
/// The most folders of copies read.
pub const MOST_NIGHTS: usize = 500;
/// The most bytes of a dump (or of what a `.sql.gz` holds) imported at once.
pub const MOST_DUMP: usize = 512 << 20;
/// How long the night's job waits for a restore or an import to end.
pub const NIGHT_WAITS: std::time::Duration = std::time::Duration::from_secs(3600);
/// The places dumps are looked for, and how deep.
pub const DUMP_PLACES: [&str; 5] = ["/srv", "/home", "/root", "/media", "/mnt"];
const DUMP_DEPTH: usize = 4;
/// The most folder entries looked at, and dumps listed.
const DUMP_LOOKS: usize = 20_000;
pub const MOST_DUMPS: usize = 200;
/// Space kept free beyond the copies.
const SPARE: u64 = 16 << 20;
/// A sealed copy's name after the database's.
pub const SEALED: &str = ".phdb.sealed";

/// The keys copies are sealed for: this machine's (made on the first copy) and the recovery key
/// when one is set (docs/backup-format.md 6.1).
#[cfg(unix)]
pub fn keys() -> Result<Vec<phai_backup::seal::Key>, Failed> {
    phai_backup::seal::Keyring::with_machine(Path::new(phai_backup::seal::KEYS))
        .map(|r| r.sealing())
        .map_err(|e| Failed::new(format!("ทำกุญแจของเครื่องไม่ได้ ({e}) จึงไม่ได้สำรอง"), format!("no machine key ({e}), so no copy made")))
}

/// The copies sealed before sealing came: each `.phdb` in the folders of `to` sealed beside it,
/// read back, then removed. How many were sealed, and those that could not be (left as they are).
pub fn seal_old(to: &Path, keys: &[phai_backup::seal::Key]) -> (usize, Vec<String>) {
    let (mut done, mut failed) = (0, Vec::new());
    if keys.is_empty() {
        return (0, failed);
    }
    let folders = std::fs::read_dir(to).map(|rd| rd.flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.') && e.file_type().is_ok_and(|t| t.is_dir())).take(MOST_NIGHTS).map(|e| e.path()).collect::<Vec<_>>()).unwrap_or_default();
    for f in folders {
        let Ok(rd) = std::fs::read_dir(&f) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || !name.ends_with(".phdb") || !e.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            let p = e.path();
            let s = side(&p, ".sealed");
            match phai_backup::seal_file(&p, &s, keys).and_then(|_| std::fs::remove_file(&p)) {
                Ok(()) => done += 1,
                Err(e) => failed.push(format!("{}: {e}", p.display())),
            }
        }
    }
    (done, failed)
}

/// Why a copy was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Nightly,
    Hand,
    /// Before a restore or an import changed the database.
    Before,
}

impl Why {
    pub fn label(self) -> &'static str {
        match self {
            Why::Nightly => "nightly",
            Why::Hand => "hand",
            Why::Before => "before",
        }
    }

    pub fn parse(s: &str) -> Option<Why> {
        [Why::Nightly, Why::Hand, Why::Before].into_iter().find(|w| w.label() == s)
    }

    /// In Thai, for the window.
    pub fn words(self) -> &'static str {
        match self {
            Why::Nightly => "ทุกคืน",
            Why::Hand => "สำรองเอง",
            Why::Before => "ก่อนคืนค่าหรือนำเข้า",
        }
    }
}

/// One database copied: its name (the file's without `.phdb`; `_users` is the users' file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copied {
    pub db: String,
    pub bytes: u64,
    pub sha: String,
}

/// One folder of copies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Night {
    /// The folder's name in [`BACKUPS`].
    pub dir: String,
    /// Seconds since 1970 (UTC).
    pub made: u64,
    pub why: Why,
    pub copies: Vec<Copied>,
    /// (database, why) left out.
    pub skipped: Vec<(String, String)>,
}

impl Night {
    pub fn bytes(&self) -> u64 {
        self.copies.iter().map(|c| c.bytes).sum()
    }

    /// The databases people use (not the users' file).
    pub fn databases(&self) -> impl Iterator<Item = &Copied> {
        self.copies.iter().filter(|c| c.db != USERS)
    }

    pub fn info_text(&self) -> String {
        let mut s = format!("format = {FORMAT}\nmade = {}\nwhen = {}\nwhy = {}\n", self.made, phai_backup::iso_time(self.made), self.why.label());
        for c in &self.copies {
            s += &format!("copy {} {} {}\n", c.sha, c.bytes, c.db);
        }
        for (db, why) in &self.skipped {
            s += &format!("skipped {db} {}\n", why.replace(['\n', '\r'], " "));
        }
        s += &format!("end {}\n", self.copies.len());
        s
    }

    /// `info` read back; anything strange refuses it (a copy is brought back only from a folder
    /// whose every name is a safe one).
    pub fn parse(dir: &str, text: &str) -> Result<Night, String> {
        let (mut format, mut made, mut why, mut end) = (None, None, None, None);
        let (mut copies, mut skipped) = (Vec::new(), Vec::new());
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("copy ") {
                let mut f = rest.splitn(3, ' ');
                let (Some(sha), Some(bytes), Some(db)) = (f.next(), f.next(), f.next()) else { return Err(format!("info: {line}")) };
                if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) || !copy_name_ok(db) {
                    return Err(format!("info: {line}"));
                }
                copies.push(Copied { db: db.into(), bytes: bytes.parse().map_err(|_| format!("info: {line}"))?, sha: sha.to_ascii_lowercase() });
            } else if let Some(rest) = line.strip_prefix("skipped ") {
                let (db, why) = rest.split_once(' ').unwrap_or((rest, ""));
                skipped.push((db.to_string(), why.to_string()));
            } else if let Some(n) = line.strip_prefix("end ") {
                end = n.trim().parse::<usize>().ok();
            } else if let Some((k, v)) = line.split_once('=') {
                match k.trim() {
                    "format" => format = Some(v.trim().to_string()),
                    "made" => made = v.trim().parse::<u64>().ok(),
                    "why" => why = Why::parse(v.trim()),
                    _ => {}
                }
            }
        }
        if format.as_deref() != Some(FORMAT) {
            return Err("info: not format 1".into());
        }
        if end != Some(copies.len()) {
            return Err("info: not whole (no end line, or another count)".into());
        }
        Ok(Night { dir: dir.into(), made: made.ok_or("info: no made")?, why: why.ok_or("info: no why")?, copies, skipped })
    }
}

pub const USERS: &str = "_users";

/// A database's name as phai-sql-server's `--import` takes it (and `CREATE DATABASE` makes it):
/// letters (Thai too), digits, `_` and `-`, not `_` or `.` first, at most 64.
pub fn db_name_ok(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("ใส่ชื่อฐานข้อมูลก่อน".into());
    }
    if name.chars().count() > 64 || name.starts_with(['_', '.']) || !name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-' || ('\u{0e00}'..='\u{0e7f}').contains(&c)) {
        return Err(format!("ชื่อ {name} ใช้ไม่ได้: ตัวอักษร ตัวเลข _ และ - ไม่ขึ้นต้นด้วย _"));
    }
    Ok(())
}

/// A copy's name in `info`: a database's, or the users' file.
fn copy_name_ok(name: &str) -> bool {
    name == USERS || db_name_ok(name).is_ok()
}

/// A dump's file name made into a database's: `shop_2026-12-01.sql.gz` is `shop_2026-12-01`;
/// what a name cannot hold becomes `_`.
pub fn name_from_dump(file: &str) -> String {
    let base = file.rsplit(['/', '\\']).next().unwrap_or(file);
    let lower = base.to_ascii_lowercase();
    let stem = if lower.ends_with(".sql.gz") { &base[..base.len() - 7] } else if lower.ends_with(".sql") { &base[..base.len() - 4] } else { base };
    let mut n: String = stem.chars().map(|c| if c.is_alphanumeric() || c == '-' || ('\u{0e00}'..='\u{0e7f}').contains(&c) { c } else { '_' }).take(64).collect();
    while n.starts_with(['_', '.']) {
        n.remove(0);
    }
    n
}

/// The folder's name for a copy made at `made`: `YYYYMMDD-HHMMSS-why` (UTC), as the machine's backups.
pub fn dir_name(made: u64, why: Why) -> String {
    let (y, mo, d, h, mi, s) = phai_backup::utc(made);
    format!("{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}-{}", why.label())
}

/// The databases of the role's folder that are copied: each `.phdb` file (the users' file too),
/// not phai-sql's temporary ones (`-alter-`), by name; `only` one of them. A name a copy cannot
/// carry is still listed, so it is said as left out rather than missed.
pub fn sources(dir: &Path, only: Option<&str>) -> Vec<(String, PathBuf)> {
    let mut out: Vec<(String, PathBuf)> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                .filter_map(|e| {
                    let f = e.file_name().to_string_lossy().into_owned();
                    let db = f.strip_suffix(".phdb")?.to_string();
                    (!db.is_empty() && !f.contains("-alter-") && only.is_none_or(|o| o == db)).then(|| (db, e.path()))
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

fn side(path: &Path, ext: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(ext);
    PathBuf::from(s)
}

/// A file's SHA-256 in hex, read a megabyte at a time.
pub fn sha_of(path: &Path) -> std::io::Result<(String, u64)> {
    let mut f = std::fs::File::open(path)?;
    let mut h = phai_crypto::Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut n = 0u64;
    loop {
        let k = f.read(&mut buf)?;
        if k == 0 {
            break;
        }
        h.update(&buf[..k]);
        n += k as u64;
    }
    Ok((phai_crypto::hex(&h.finish()), n))
}

fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(d) = std::fs::File::open(dir) {
        let _ = d.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// The backups' folder made (root's only) and its lock taken: one of the window and the night's
/// job at a time. Held until the file is dropped.
pub fn lock(to: &Path) -> Result<std::fs::File, String> {
    match try_lock(to)? {
        Some(f) => Ok(f),
        None => Err("กำลังสำรอง คืนค่า หรือนำเข้าอยู่อีกงานหนึ่ง รอสักครู่แล้วลองใหม่".into()),
    }
}

/// The lock, waited for up to `wait` (the night's job: a restore or an import at 2:00 still
/// leaves the night its copy, made when it ends). None: still held after that.
pub fn lock_wait(to: &Path, wait: std::time::Duration, said: &dyn Fn()) -> Result<Option<std::fs::File>, String> {
    let started = std::time::Instant::now();
    let mut told = false;
    loop {
        if let Some(f) = try_lock(to)? {
            return Ok(Some(f));
        }
        if started.elapsed() >= wait {
            return Ok(None);
        }
        if !told {
            said();
            told = true;
        }
        std::thread::sleep(std::time::Duration::from_secs(1).min(wait));
    }
}

/// The lock if it is free (None: another holds it).
fn try_lock(to: &Path) -> Result<Option<std::fs::File>, String> {
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o700));
    }
    let f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(to.join(".lock")).map_err(|e| format!("{}: {e}", to.display()))?;
    match f.try_lock() {
        Ok(()) => Ok(Some(f)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(e)) => Err(format!("{}: {e}", to.display())),
    }
}

/// Why a copy was not made: in Thai for the window, in English for the night's log (console text
/// is English). What the system said (a path and its error) is the same in both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed {
    pub th: String,
    pub en: String,
}

impl Failed {
    fn new(th: String, en: String) -> Failed {
        Failed { th, en }
    }
}

impl From<String> for Failed {
    fn from(s: String) -> Failed {
        Failed { th: s.clone(), en: s }
    }
}

/// Copies of the role's databases in `dir` (all, or `only` one) into a new folder of `to`, made at
/// `now`, sealed for `seal` (none: plain, as before sealing; only tests); `doing` hears each
/// database as it starts (k of n). The caller holds [`lock`].
pub fn back_up(dir: &Path, to: &Path, why: Why, now: u64, only: Option<&str>, seal: &[phai_backup::seal::Key], doing: &dyn Fn(usize, usize, &str)) -> Result<Night, Failed> {
    // what a run that died left half made
    if let Ok(rd) = std::fs::read_dir(to) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with(".making-") {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
    let src = sources(dir, only);
    if src.is_empty() {
        return Err(match only {
            Some(o) => Failed::new(format!("ไม่มีฐานข้อมูล {o}"), format!("no database {o}")),
            None => Failed::new("ยังไม่มีฐานข้อมูลให้สำรอง".into(), "no database to copy yet".into()),
        });
    }
    let sizes: Vec<u64> = src.iter().map(|(_, p)| [p.clone(), side(p, "-wal")].iter().filter_map(|f| std::fs::metadata(f).ok()).map(|m| m.len()).sum::<u64>()).collect();
    // sealing: each copy is there twice for a moment (plain, then sealed), and a seal's chunks add 20 bytes in 64 KiB
    let largest = if seal.is_empty() { 0 } else { sizes.iter().copied().max().unwrap_or(0) };
    let need: u64 = sizes.iter().sum::<u64>() + largest + sizes.iter().map(|b| b / phai_backup::seal::CHUNK as u64 * 20 + 1024).sum::<u64>();
    if let Some(free) = phai_backup::free_bytes(to) {
        if need + SPARE > free {
            return Err(Failed::new(
                format!("ที่ว่างใน {} ไม่พอ: ต้องการ {} มี {} (สำรองเดิมยังอยู่ครบ)", to.display(), mb(need + SPARE), mb(free)),
                format!("not enough room in {}: {} needed, {} free (the older copies are all kept)", to.display(), mb(need + SPARE), mb(free)),
            ));
        }
    }
    let mut name = dir_name(now, why);
    let mut k = 2;
    while to.join(&name).exists() {
        name = format!("{}-{k}", dir_name(now, why));
        k += 1;
    }
    let making = to.join(format!(".making-{name}"));
    std::fs::create_dir_all(&making).map_err(|e| format!("{}: {e}", making.display()))?;
    let r = (|| -> Result<Night, Failed> {
        let mut night = Night { dir: name.clone(), made: now, why, copies: Vec::new(), skipped: Vec::new() };
        for (i, (db, path)) in src.iter().enumerate() {
            doing(i + 1, src.len(), db);
            if !copy_name_ok(db) {
                // a name info cannot carry safely (a restore would refuse the whole folder)
                night.skipped.push((db.chars().map(|c| if c.is_whitespace() { '_' } else { c }).collect(), "a name other than letters, digits, _ and - (rename the database)".into()));
                continue;
            }
            let out = making.join(format!("{db}.phdb"));
            let copied = phai_sql::Database::open(path).map_err(|e| e.to_string()).and_then(|d| d.backup_to(&out).map_err(|e| e.to_string()));
            match copied {
                Ok(()) => {
                    let (sha, bytes) = sha_of(&out).map_err(|e| format!("{}: {e}", out.display()))?;
                    if !seal.is_empty() {
                        // sealed, read back, and only then the plain copy removed: a copy is never left plain
                        let sealed = making.join(format!("{db}{SEALED}"));
                        let r = phai_backup::seal_file(&out, &sealed, seal);
                        let _ = std::fs::remove_file(&out);
                        r.map_err(|e| Failed::new(format!("เข้ารหัสสำเนา {db} ไม่ได้ ({e}) สำรองเดิมยังอยู่ครบ"), format!("sealing {db}'s copy failed ({e}); the older copies are all kept")))?;
                    }
                    night.copies.push(Copied { db: db.clone(), bytes, sha });
                }
                Err(e) => {
                    let _ = std::fs::remove_file(&out);
                    // the disk filled meanwhile: the whole copy given up, older ones kept
                    if phai_backup::free_bytes(to).is_some_and(|f| f < 1 << 20) {
                        return Err(Failed::new(format!("ที่ว่างใน {} เต็มระหว่างสำรอง {db} (สำรองเดิมยังอยู่ครบ)", to.display()), format!("{} filled up while copying {db} (the older copies are all kept)", to.display())));
                    }
                    night.skipped.push((db.clone(), e));
                }
            }
        }
        if night.copies.is_empty() {
            let why = night.skipped.iter().map(|(d, w)| format!("{d}: {w}")).collect::<Vec<_>>().join("; ");
            return Err(Failed::new(format!("สำรองไม่ได้สักฐานข้อมูล ({why})"), format!("not one database could be copied ({why})")));
        }
        let info = making.join("info");
        {
            // closed before the folder is renamed (Windows renames no folder with a file open in it)
            let mut f = std::fs::File::create(&info).map_err(|e| format!("{}: {e}", info.display()))?;
            f.write_all(night.info_text().as_bytes()).and_then(|_| f.sync_all()).map_err(|e| format!("{}: {e}", info.display()))?;
        }
        sync_dir(&making);
        std::fs::rename(&making, to.join(&name)).map_err(|e| Failed::from(format!("{}: {e}", to.display())))?;
        sync_dir(to);
        Ok(night)
    })();
    if r.is_err() {
        let _ = std::fs::remove_dir_all(&making);
    }
    if r.is_ok() {
        let (sealed, failed) = seal_old(to, seal);
        if sealed > 0 {
            eprintln!("phai-sql backup: sealed {sealed} older copies");
        }
        for f in failed {
            eprintln!("phai-sql backup: could not seal an older copy: {f}");
        }
    }
    r
}

fn mb(b: u64) -> String {
    if b >= 1 << 30 {
        format!("{:.1} GB", b as f64 / (1u64 << 30) as f64)
    } else {
        format!("{:.1} MB", b as f64 / (1u64 << 20) as f64)
    }
}

/// The whole folders of copies in `to`, newest first (at most [`MOST_NIGHTS`] read).
pub fn nights(to: &Path) -> Vec<Night> {
    let mut out: Vec<Night> = std::fs::read_dir(to)
        .map(|rd| {
            rd.flatten()
                .filter(|e| !e.file_name().to_string_lossy().starts_with('.') && e.file_type().is_ok_and(|t| t.is_dir()))
                .take(MOST_NIGHTS)
                .filter_map(|e| {
                    let text = std::fs::read_to_string(e.path().join("info")).ok()?;
                    Night::parse(&e.file_name().to_string_lossy(), &text).ok()
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| b.made.cmp(&a.made).then(b.dir.cmp(&a.dir)));
    out
}

/// The oldest folders of one kind removed, [`KEEP`] left; nothing removed when the newest of that
/// kind left something out (it is not a whole copy, so the older ones still matter).
pub fn prune(to: &Path, why: Why) -> Vec<String> {
    let mine: Vec<Night> = nights(to).into_iter().filter(|n| n.why == why).collect();
    if mine.first().is_some_and(|n| !n.skipped.is_empty()) {
        return Vec::new();
    }
    let mut gone = Vec::new();
    for n in mine.iter().skip(KEEP) {
        if std::fs::remove_dir_all(to.join(&n.dir)).is_ok() {
            gone.push(n.dir.clone());
        }
    }
    gone
}

/// `db` brought back from the copy in the folder `night` of `to`, at `now`: the copy's SHA-256
/// checked; the database as it is now copied first (`before`); then phai-sql's restore into the
/// open file (the server's connections see the old or the new, never a mix). A database that is
/// gone is made again from the copy; one phai-sql cannot open (broken) is moved aside, not
/// deleted. A sealed copy is opened with `open` first; the copy made before is sealed for `seal`.
/// Its answer in Thai. The caller holds [`lock`].
pub fn restore(dir: &Path, to: &Path, night: &str, db: &str, now: u64, open: &[phai_backup::seal::Key], seal: &[phai_backup::seal::Key]) -> Result<String, String> {
    if db == USERS {
        return Err("ไฟล์ผู้ใช้คืนจากหน้าต่างไม่ได้ (คืนด้วยมือ ดู docs/sql.md)".into());
    }
    db_name_ok(db)?;
    let folder = to.join(night);
    let n = Night::parse(night, &std::fs::read_to_string(folder.join("info")).map_err(|e| format!("{}: {e}", folder.display()))?)?;
    let c = n.copies.iter().find(|c| c.db == db).ok_or_else(|| format!("ไม่มี {db} ในสำรองนี้"))?;
    // what a restore that was cut left opened
    if let Ok(rd) = std::fs::read_dir(to) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with(".open-") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    // declared before the database read from it, so removed after that is closed
    let _opened = Opened(to.join(format!(".open-{db}.phdb")));
    let sealed = folder.join(format!("{db}{SEALED}"));
    let copy = if sealed.is_file() {
        phai_backup::open_file(&sealed, &_opened.0, open).map_err(|e| match e.kind() {
            std::io::ErrorKind::InvalidData => format!("เปิดสำเนา {db} ไม่ได้ ({e}) จึงไม่ได้คืนค่า"),
            _ => format!("{}: {e}", sealed.display()),
        })?;
        _opened.0.clone()
    } else {
        folder.join(format!("{db}.phdb"))
    };
    let (sha, bytes) = sha_of(&copy).map_err(|e| format!("{}: {e}", copy.display()))?;
    if sha != c.sha || bytes != c.bytes {
        return Err(format!("สำเนา {db} ในสำรองนี้ไม่ตรงกับที่บันทึกไว้ (เสียหรือถูกแก้) จึงไม่ได้คืนค่า"));
    }
    let src = phai_sql::Database::open(&copy).map_err(|e| format!("{}: {e}", copy.display()))?;
    let live = dir.join(format!("{db}.phdb"));
    let when = crate::sql::when_words(std::time::UNIX_EPOCH + std::time::Duration::from_secs(n.made));
    if live.exists() {
        // opened once to see it is a database, then copied (one handle at a time on the file),
        // then opened to be written
        if phai_sql::Database::open(&live).is_ok() {
            let before = back_up(dir, to, Why::Before, now, Some(db), seal, &|_, _, _| {}).map_err(|f| f.th)?;
            let d = phai_sql::Database::open_writable(&live).map_err(|e| format!("{}: {e}", live.display()))?;
            d.restore_from(&src).map_err(|e| format!("คืนค่า {db} ไม่ได้: {e} (ของเดิมยังอยู่ และสำรองไว้ที่ {})", before.dir))?;
            // short: the line beside the buttons is 350 wide (the copy made before is listed)
            return Ok(format!("{db} กลับเป็นของ {when} แล้ว"));
        }
        // broken: its files moved aside, then made again from the copy
        let stamp = dir_name(now, Why::Before);
        for ext in ["", "-wal", "-shm", "-journal"] {
            let p = side(&live, ext);
            if p.exists() {
                std::fs::rename(&p, side(&p, &format!(".broken-{stamp}"))).map_err(|e| format!("{}: {e}", p.display()))?;
            }
        }
    }
    src.backup_to(&live).map_err(|e| format!("{}: {e}", live.display()))?;
    // as CREATE DATABASE makes one
    if let Ok(d) = phai_sql::Database::open_writable(&live) {
        let _ = d.execute("PRAGMA journal_mode = WAL", &[]);
    }
    Ok(format!("{db} กลับมาจากสำรองของ {when} แล้ว"))
}

/// A sealed copy opened for a restore: removed when the restore ends, however it ends.
struct Opened(PathBuf);

impl Drop for Opened {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A dump found: where, its bytes, when it changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dump {
    pub path: PathBuf,
    pub bytes: u64,
    pub changed: u64,
}

pub fn is_dump(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    (l.ends_with(".sql") || l.ends_with(".sql.gz")) && !l.starts_with('.')
}

/// The dumps under `places` (`.sql`, `.sql.gz`), newest first: [`DUMP_DEPTH`] folders down, no
/// link followed, no hidden folder, at most [`DUMP_LOOKS`] entries looked at and [`MOST_DUMPS`] kept.
pub fn find_dumps(places: &[&Path]) -> Vec<Dump> {
    let mut out = Vec::new();
    let mut looked = 0usize;
    let mut queue: std::collections::VecDeque<(PathBuf, usize)> = places.iter().map(|p| (p.to_path_buf(), 0)).collect();
    while let Some((d, depth)) = queue.pop_front() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            looked += 1;
            if looked > DUMP_LOOKS {
                queue.clear();
                break;
            }
            let Ok(t) = e.file_type() else { continue };
            let name = e.file_name().to_string_lossy().into_owned();
            if t.is_dir() && depth + 1 < DUMP_DEPTH && !name.starts_with('.') {
                queue.push_back((e.path(), depth + 1));
            } else if t.is_file() && is_dump(&name) {
                if let Ok(m) = e.metadata() {
                    let changed = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
                    out.push(Dump { path: e.path(), bytes: m.len(), changed });
                }
            }
        }
    }
    out.sort_by(|a, b| b.changed.cmp(&a.changed).then(a.path.cmp(&b.path)));
    out.truncate(MOST_DUMPS);
    out
}

/// A dump's script: `.sql` as it is, `.sql.gz` unpacked; at most [`MOST_DUMP`] bytes; UTF-8.
pub fn read_dump(path: &Path) -> Result<String, String> {
    let size = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?.len();
    let gz = path.to_string_lossy().to_ascii_lowercase().ends_with(".gz");
    if size > MOST_DUMP as u64 {
        return Err(format!("ไฟล์ใหญ่เกิน {} MB ที่นำเข้าได้ทีละครั้ง", MOST_DUMP >> 20));
    }
    let raw = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let bytes = if gz { phai_gzip::gunzip(&raw, MOST_DUMP).map_err(|e| format!("แตก .gz ไม่ได้ ({e:?}) หรือข้างในใหญ่เกิน {} MB", MOST_DUMP >> 20))? } else { raw };
    String::from_utf8(bytes).map_err(|_| "ไฟล์ไม่ใช่ UTF-8: ส่งออกใหม่เป็น utf8mb4 (mysqldump --default-character-set=utf8mb4)".to_string())
}

/// A dump imported into the database `name` of `dir` (made if not there), as phai-sql-server's
/// own `--import` does (lifted from it): all of it or nothing; a database there already copied
/// first (`before`, into `to`); a new one in WAL mode with `zone`, removed again when the import
/// fails; the copy made first sealed for `seal`. Its answer in Thai. The caller holds [`lock`].
pub fn import(dir: &Path, to: &Path, file: &Path, name: &str, zone: i32, now: u64, seal: &[phai_backup::seal::Key]) -> Result<String, String> {
    db_name_ok(name)?;
    let script = read_dump(file)?;
    let path = dir.join(format!("{name}.phdb"));
    let made = !path.exists();
    if !made {
        back_up(dir, to, Why::Before, now, Some(name), seal, &|_, _, _| {}).map_err(|f| f.th)?;
    }
    let db = if made {
        phai_sql::Database::create(&path).and_then(|d| d.execute("PRAGMA journal_mode = WAL", &[]).map(|_| d))
    } else {
        phai_sql::Database::open_writable(&path)
    }
    .map_err(|e| format!("{}: {e}", path.display()))?;
    // a database there keeps its own zone; a new one is given the server's
    let zone = if made {
        phai_sql::server::set_database_time_zone(&db, zone).map_err(|e| format!("{}: {e}", path.display()))?;
        zone
    } else {
        phai_sql::server::database_time_zone(&db).unwrap_or(zone)
    };
    let started = std::time::Instant::now();
    match phai_sql::server::import_mysql(&db, &script, zone) {
        Ok(r) => {
            // short: the line beside the buttons is 350 wide
            // statements, not tables: a table there already and made again is not counted as made
            let mut s = format!("นำเข้าลง {name} แล้ว {} คำสั่ง {:.0} วินาที", r.statements, started.elapsed().as_secs_f64());
            eprintln!("phai-roles sql import {name}: {} statements, {} tables in {:.1} s", r.statements, r.tables.len(), started.elapsed().as_secs_f64());
            if !r.skipped.is_empty() {
                s += &format!(" ข้าม {} คำสั่ง", r.skipped.len());
                for k in &r.skipped {
                    eprintln!("phai-roles sql import {name}: left out: {k}");
                }
            }
            if r.foreign_key_problems > 0 {
                s += &format!(" {} แถวชี้ไปที่ไม่มี", r.foreign_key_problems);
            }
            Ok(s)
        }
        Err(e) => {
            drop(db);
            if made {
                for ext in ["", "-wal", "-shm", "-journal"] {
                    let _ = std::fs::remove_file(side(&path, ext));
                }
            }
            Err(format!("นำเข้าไม่ได้ ไม่มีอะไรเปลี่ยน: {e}"))
        }
    }
}

// ---------------------------------------------------------------- the tables a user may read

/// Every table granted to an `ai` or `guest` user: (user, database, table), from the users' file
/// (phai-sql's `all_grants`, crate-private there: its one statement lifted).
pub fn grants(dir: &Path) -> Result<Vec<(String, String, String)>, String> {
    let path = dir.join(format!("{USERS}.phdb"));
    if !path.exists() {
        return Ok(Vec::new());
    }
    let d = phai_sql::Database::open(&path).map_err(|e| e.to_string())?;
    if d.table("grants").is_none() {
        return Ok(Vec::new());
    }
    let r = d.query("SELECT user, db, tbl FROM grants ORDER BY user, db, tbl", &[]).map_err(|e| e.to_string())?;
    Ok(r.rows
        .into_iter()
        .take(100_000)
        .filter_map(|row| match (row.first(), row.get(1), row.get(2)) {
            (Some(phai_sql::Value::Text(u)), Some(phai_sql::Value::Text(d)), Some(phai_sql::Value::Text(t))) => Some((u.clone(), d.clone(), t.clone())),
            _ => None,
        })
        .collect())
}

/// `user` may read `db`.`table`, or not any more: phai-sql's `grant`, and its crate-private
/// `revoke`'s one statement lifted.
pub fn set_grant(dir: &Path, user: &str, db: &str, table: &str, on: bool) -> Result<(), String> {
    if on {
        return phai_sql::server::grant(dir, user, db, table).map_err(|e| e.to_string());
    }
    let d = phai_sql::Database::open_writable(dir.join(format!("{USERS}.phdb"))).map_err(|e| e.to_string())?;
    if d.table("grants").is_some() {
        let text = |t: &str| phai_sql::Value::Text(t.to_string());
        d.execute("DELETE FROM grants WHERE user = ?1 AND db = ?2 AND tbl = ?3", &[text(user), text(db), text(table)]).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// The tables and views people made in `db`, by name (a grant may name either).
pub fn tables_of(dir: &Path, db: &str) -> Result<Vec<String>, String> {
    let d = phai_sql::Database::open(dir.join(format!("{db}.phdb"))).map_err(|e| e.to_string())?;
    let mut t: Vec<String> = d.tables().into_iter().map(|t| t.name).chain(d.views().into_iter().map(|v| v.name)).filter(|n| crate::sql::made_by_people(n)).collect();
    t.sort();
    t.dedup();
    Ok(t)
}

/// Every file of the role's folder given to the user phai-sql: the window and the night's job
/// write as root (a new database, `-shm`, `-wal`, the users' file), the server must still write
/// them.
#[cfg(unix)]
pub fn own(dir: &Path) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    let ids = passwd.lines().find_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        (f.first() == Some(&"phai-sql") && f.len() > 3).then(|| (f[2].parse::<u32>().ok(), f[3].parse::<u32>().ok()))
    });
    let Some((Some(uid), Some(gid))) = ids else { return Err("ไม่มีผู้ใช้ phai-sql ในเครื่อง (เปิดใช้ก่อน)".into()) };
    for e in std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
        let Ok(m) = std::fs::symlink_metadata(e.path()) else { continue };
        if m.file_type().is_symlink() || (m.uid() == uid && m.gid() == gid) {
            continue;
        }
        std::os::unix::fs::chown(e.path(), Some(uid), Some(gid)).map_err(|err| format!("{}: {err}", e.path().display()))?;
    }
    Ok(())
}

#[cfg(not(unix))]
pub fn own(_: &Path) -> Result<(), String> {
    Ok(())
}

/// `phai-roles sql --backup nightly|hand`: the night's job (console words, English). 0 when done.
pub fn backup_command(why: &str) -> i32 {
    let Some(why) = Why::parse(why).filter(|w| *w != Why::Before) else {
        eprintln!("usage: phai-roles sql --backup nightly|hand");
        return 2;
    };
    let (dir, to) = (Path::new(crate::sql::DIR), Path::new(BACKUPS));
    if !dir.is_dir() {
        println!("phai-sql backup: nothing to do (the database role was never on)");
        return 0;
    }
    // a restore or an import at that hour: waited for, so the night still has its copy
    let _held = match lock_wait(to, NIGHT_WAITS, &|| println!("phai-sql backup: waiting for another backup, restore or import to end")) {
        Ok(Some(f)) => f,
        Ok(None) => {
            eprintln!("phai-sql backup: another backup, restore or import still running after {} minutes; no copy tonight", NIGHT_WAITS.as_secs() / 60);
            return 1;
        }
        Err(e) => {
            eprintln!("phai-sql backup: {e}");
            return 1;
        }
    };
    let started = std::time::Instant::now();
    #[cfg(unix)]
    let seal = match keys() {
        Ok(k) => k,
        Err(e) => {
            eprintln!("phai-sql backup: failed: {}", e.en);
            return 1;
        }
    };
    #[cfg(not(unix))]
    let seal: Vec<phai_backup::seal::Key> = Vec::new();
    let r = back_up(dir, to, why, phai_backup::now(), None, &seal, &|_, _, _| {});
    let _ = own(dir);
    match r {
        Ok(n) => {
            let gone = prune(to, why);
            println!("phai-sql backup: {} databases, {} bytes, to {} in {:.1} s", n.copies.len(), n.bytes(), to.join(&n.dir).display(), started.elapsed().as_secs_f64());
            for (db, w) in &n.skipped {
                println!("  left out {db}: {w}");
            }
            if !gone.is_empty() {
                println!("  removed the oldest: {}", gone.join(" "));
            }
            0
        }
        Err(e) => {
            eprintln!("phai-sql backup: failed: {}", e.en);
            1
        }
    }
}

/// `phai-roles sql --open-copy FILE.phdb.sealed OUT.phdb [--recovery]`: a sealed copy opened into
/// a plain database file in a rescue (on this machine with its key, or anywhere with the recovery
/// key, typed on standard input, never an argument). OUT is never written over. 0 when done.
pub fn open_copy_command(file: &str, out: &str, recovery: bool) -> i32 {
    let out = Path::new(out);
    if out.exists() {
        eprintln!("phai-roles sql --open-copy: {} is there already (it is never written over)", out.display());
        return 2;
    }
    let keys = if recovery {
        eprint!("Recovery key (48 digits): ");
        let mut line = String::new();
        // a key and its dashes are 55 characters: more is not a key
        let _ = std::io::BufRead::read_line(&mut std::io::BufReader::new(std::io::stdin().take(512)), &mut line);
        match phai_crypto::recovery::digits(line.trim()) {
            Some(d) => vec![phai_backup::seal::Key::recovery(&d)],
            None => {
                eprintln!("phai-roles sql --open-copy: not a recovery key (48 digits, each group of 6 a multiple of 11)");
                return 2;
            }
        }
    } else {
        match phai_backup::seal::Keyring::load(Path::new(phai_backup::seal::KEYS)) {
            Ok(r) => r.sealing(),
            Err(e) => {
                eprintln!("phai-roles sql --open-copy: {}: {e}", phai_backup::seal::KEYS);
                return 1;
            }
        }
    };
    match phai_backup::open_file(Path::new(file), out, &keys) {
        Ok(sum) => {
            let hex: String = sum.iter().map(|b| format!("{b:02x}")).collect();
            println!("opened {file} into {} (sha256 {hex}, as the folder's info says)", out.display());
            0
        }
        Err(e) => {
            eprintln!("phai-roles sql --open-copy: {file}: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("phai-sql-data-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn database(dir: &Path, name: &str, rows: &[&str]) {
        let d = phai_sql::Database::create(dir.join(format!("{name}.phdb"))).unwrap();
        d.execute("PRAGMA journal_mode = WAL", &[]).unwrap();
        d.execute("CREATE TABLE notes(id INTEGER PRIMARY KEY, words TEXT)", &[]).unwrap();
        for r in rows {
            d.execute("INSERT INTO notes(words) VALUES (?1)", &[phai_sql::Value::Text(r.to_string())]).unwrap();
        }
    }

    fn words(dir: &Path, name: &str) -> Vec<String> {
        let d = phai_sql::Database::open(dir.join(format!("{name}.phdb"))).unwrap();
        d.query("SELECT words FROM notes ORDER BY id", &[]).unwrap().rows.into_iter().map(|r| match &r[0] {
            phai_sql::Value::Text(t) => t.clone(),
            _ => String::new(),
        }).collect()
    }

    #[test]
    fn the_info_file() {
        let n = Night { dir: "20261209-190000-nightly".into(), made: 1_796_842_800, why: Why::Nightly, copies: vec![Copied { db: "erp".into(), bytes: 4096, sha: "ab".repeat(32) }, Copied { db: USERS.into(), bytes: 8192, sha: "cd".repeat(32) }], skipped: vec![("old".into(), "file is encrypted\nor broken".into())] };
        let text = n.info_text();
        assert!(text.contains("when = 2026-12-09T19:00:00Z") && text.ends_with("end 2\n") && text.contains("skipped old file is encrypted or broken\n"), "{text}");
        let back = Night::parse(&n.dir, &text).unwrap();
        assert_eq!(back.copies, n.copies);
        assert_eq!((back.made, back.why, back.skipped.len()), (n.made, Why::Nightly, 1));
        // not whole, not ours, or a name that would reach out of the folder: refused
        assert!(Night::parse("x", &text.replace("end 2\n", "")).is_err());
        assert!(Night::parse("x", &text.replace("format = 1", "format = 2")).is_err());
        assert!(Night::parse("x", &text.replace(" erp\n", " ../erp\n")).is_err());
        assert!(Night::parse("x", &text.replace(" erp\n", " a/b\n")).is_err());
        assert!(Night::parse("x", &text.replace(&"ab".repeat(32), "zz")).is_err());
    }

    #[test]
    fn names() {
        assert!(db_name_ok("erp").is_ok() && db_name_ok("ร้าน_2569-ธค").is_ok());
        for bad in ["", "_users", ".x", "a/b", "a b", "x'y", "..", &"a".repeat(65)] {
            assert!(db_name_ok(bad).is_err(), "{bad}");
        }
        assert_eq!(name_from_dump("/srv/งาน/shop_2026-12-01.sql.gz"), "shop_2026-12-01");
        assert_eq!(name_from_dump("C:\\dumps\\My Shop.SQL"), "My_Shop");
        assert_eq!(name_from_dump("_old.sql"), "old");
        assert_eq!(dir_name(1_796_842_800, Why::Hand), "20261209-190000-hand");
        assert!(is_dump("a.sql") && is_dump("B.SQL.GZ") && !is_dump("a.sql.bak") && !is_dump(".x.sql"));
    }

    /// Copies made, listed, kept to seven, brought back over a changed database, and a broken or
    /// missing one made again; a changed copy is refused.
    #[test]
    fn copies_and_restores() {
        let dir = folder("db");
        let to = folder("to");
        database(&dir, "erp", &["หนึ่ง", "สอง"]);
        database(&dir, "shop", &["a"]);
        phai_sql::server::set_user(&dir, "erp", "a-long-secret", None).unwrap();
        std::fs::write(dir.join("notes.txt"), "not a database").unwrap();
        std::fs::write(dir.join("broken.phdb"), vec![7u8; 5000]).unwrap();
        let _held = lock(&to).unwrap();
        assert!(lock(&to).is_err(), "one at a time");
        let told = std::cell::Cell::new(0);
        let t = std::time::Instant::now();
        assert!(lock_wait(&to, std::time::Duration::from_millis(300), &|| told.set(told.get() + 1)).unwrap().is_none());
        assert!(t.elapsed() >= std::time::Duration::from_millis(300) && told.get() == 1, "waited, and said so once");
        let heard = std::cell::RefCell::new(Vec::new());
        let n = back_up(&dir, &to, Why::Nightly, 1_796_842_800, None, &[], &|k, of, db| heard.borrow_mut().push(format!("{k}/{of} {db}"))).unwrap();
        assert_eq!(heard.borrow().as_slice(), ["1/4 _users", "2/4 broken", "3/4 erp", "4/4 shop"]);
        assert_eq!(n.copies.iter().map(|c| c.db.as_str()).collect::<Vec<_>>(), ["_users", "erp", "shop"]);
        assert_eq!(n.skipped.len(), 1, "the broken file left out and said");
        assert_eq!(n.databases().count(), 2);
        assert_eq!(words(&to.join(&n.dir), "erp"), ["หนึ่ง", "สอง"], "the copy opens as a database of its own");
        // a night with something left out never removes the older ones
        for d in 1..=8u64 {
            back_up(&dir, &to, Why::Nightly, 1_796_842_800 - d * 86_400, Some("shop"), &[], &|_, _, _| {}).unwrap();
        }
        assert_eq!(nights(&to).len(), 9);
        assert!(prune(&to, Why::Nightly).is_empty());
        std::fs::remove_file(dir.join("broken.phdb")).unwrap();
        let newest = back_up(&dir, &to, Why::Nightly, 1_796_842_900, None, &[], &|_, _, _| {}).unwrap();
        assert!(newest.skipped.is_empty());
        assert_eq!(prune(&to, Why::Nightly).len(), 3);
        let left = nights(&to);
        assert_eq!(left.len(), KEEP);
        assert_eq!(left[0].dir, newest.dir, "newest first");
        // the same second twice: a second folder
        let again = back_up(&dir, &to, Why::Hand, 1_796_842_900, Some("erp"), &[], &|_, _, _| {}).unwrap();
        assert_eq!(again.dir, "20261209-190140-hand");
        assert_eq!(back_up(&dir, &to, Why::Hand, 1_796_842_900, Some("erp"), &[], &|_, _, _| {}).unwrap().dir, "20261209-190140-hand-2");
        // a half-made one from a run that died: gone at the next, never listed
        std::fs::create_dir_all(to.join(".making-x")).unwrap();
        back_up(&dir, &to, Why::Hand, 1_796_842_950, Some("erp"), &[], &|_, _, _| {}).unwrap();
        assert!(!to.join(".making-x").exists());

        // changed since: brought back, and what it was copied first
        phai_sql::Database::open_writable(dir.join("erp.phdb")).unwrap().execute("DELETE FROM notes", &[]).unwrap();
        assert!(words(&dir, "erp").is_empty());
        let said = restore(&dir, &to, &newest.dir, "erp", 1_796_843_000, &[], &[]).unwrap();
        assert!(said.starts_with("erp กลับเป็นของ 2026-12-10 02:01"), "{said}");
        assert_eq!(words(&dir, "erp"), ["หนึ่ง", "สอง"]);
        let before = nights(&to).into_iter().find(|n| n.why == Why::Before).unwrap();
        assert!(words(&to.join(&before.dir), "erp").is_empty(), "the state before the restore kept");
        // gone: made again
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(dir.join(format!("shop.phdb{ext}")));
        }
        assert!(restore(&dir, &to, &newest.dir, "shop", 1_796_843_100, &[], &[]).unwrap().starts_with("shop กลับมาจากสำรอง"));
        assert_eq!(words(&dir, "shop"), ["a"]);
        // broken: moved aside, not deleted, then made again
        std::fs::write(dir.join("shop.phdb"), vec![9u8; 4096]).unwrap();
        let _ = std::fs::remove_file(dir.join("shop.phdb-wal"));
        restore(&dir, &to, &newest.dir, "shop", 1_796_843_200, &[], &[]).unwrap();
        assert_eq!(words(&dir, "shop"), ["a"]);
        assert!(std::fs::read_dir(&dir).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("shop.phdb.broken-")));
        // a copy changed since it was made: refused, nothing touched
        let copy = to.join(&newest.dir).join("erp.phdb");
        let mut b = std::fs::read(&copy).unwrap();
        let last = b.len() - 1;
        b[last] ^= 1;
        std::fs::write(&copy, b).unwrap();
        assert!(restore(&dir, &to, &newest.dir, "erp", 1_796_843_300, &[], &[]).unwrap_err().contains("ไม่ตรงกับที่บันทึกไว้"));
        // the users' file and names out of the folder: never
        assert!(restore(&dir, &to, &newest.dir, USERS, 1, &[], &[]).is_err());
        assert!(restore(&dir, &to, &newest.dir, "../x", 1, &[], &[]).is_err());
        drop(_held);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&to);
    }

    /// A dump imported: a new database made; one there copied first; a dump that fails leaves no
    /// new file and changes nothing; .sql.gz unpacked; not UTF-8 refused.
    #[test]
    fn dumps_imported() {
        let dir = folder("imp");
        let to = folder("imp-to");
        let dumps = folder("imp-dumps");
        let dump = "-- MySQL dump\nSET NAMES utf8mb4;\nDROP TABLE IF EXISTS `goods`;\nCREATE TABLE `goods` (`id` int NOT NULL AUTO_INCREMENT, `name` varchar(40) NOT NULL, `price` decimal(10,2), PRIMARY KEY (`id`)) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;\nINSERT INTO `goods` VALUES (1,'ข้าวสาร',45.50),(2,'น้ำปลา',22.00);\n";
        std::fs::write(dumps.join("shop.sql"), dump).unwrap();
        std::fs::write(dumps.join("shop2.sql.gz"), phai_gzip::gzip(dump.as_bytes())).unwrap();
        std::fs::write(dumps.join("bad.sql"), "CREATE TABLE x (id int);\nINSERT INTO nowhere VALUES (1);\n").unwrap();
        std::fs::write(dumps.join("latin.sql"), b"INSERT INTO x VALUES ('\xe9');").unwrap();
        let said = import(&dir, &to, &dumps.join("shop.sql"), "shop", 7 * 3600, 1_796_842_800, &[]).unwrap();
        assert!(said.starts_with("นำเข้าลง shop แล้ว") && said.contains(" คำสั่ง "), "{said}");
        assert!(nights(&to).is_empty(), "a new database: nothing to copy first");
        assert_eq!(tables_of(&dir, "shop").unwrap(), ["goods"]);
        // there already: copied first
        import(&dir, &to, &dumps.join("shop2.sql.gz"), "shop", 7 * 3600, 1_796_842_900, &[]).unwrap();
        assert_eq!(nights(&to).iter().filter(|n| n.why == Why::Before).count(), 1);
        let d = phai_sql::Database::open(dir.join("shop.phdb")).unwrap();
        assert_eq!(d.query("SELECT count(*) FROM goods", &[]).unwrap().rows[0][0], phai_sql::Value::Integer(2));
        drop(d);
        // a failing dump into a new name: no file left
        assert!(import(&dir, &to, &dumps.join("bad.sql"), "bad", 0, 1, &[]).unwrap_err().starts_with("นำเข้าไม่ได้"));
        assert!(!dir.join("bad.phdb").exists());
        assert!(import(&dir, &to, &dumps.join("latin.sql"), "latin", 0, 1, &[]).unwrap_err().contains("UTF-8"));
        assert!(import(&dir, &to, &dumps.join("shop.sql"), "_users", 0, 1, &[]).is_err());
        // found where people put them, newest first
        std::fs::create_dir_all(dumps.join("a/b/c/d")).unwrap();
        std::fs::write(dumps.join("a/b/c/d/too-deep.sql"), "x").unwrap();
        std::fs::create_dir_all(dumps.join(".hidden")).unwrap();
        std::fs::write(dumps.join(".hidden/h.sql"), "x").unwrap();
        let found = find_dumps(&[&dumps, Path::new("/no/such/place")]);
        let names: Vec<String> = found.iter().map(|d| d.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names.len(), 4, "{names:?}");
        assert!(!names.iter().any(|n| n == "too-deep.sql" || n == "h.sql"));
        for p in [&dir, &to, &dumps] {
            let _ = std::fs::remove_dir_all(p);
        }
    }

    #[test]
    fn grants_given_and_taken() {
        let dir = folder("grants");
        database(&dir, "erp", &[]);
        phai_sql::Database::open_writable(dir.join("erp.phdb")).unwrap().execute("CREATE VIEW cheap AS SELECT * FROM notes", &[]).unwrap();
        assert_eq!(tables_of(&dir, "erp").unwrap(), ["cheap", "notes"]);
        assert!(grants(&dir).unwrap().is_empty());
        phai_sql::server::set_user(&dir, "bot", "a-long-secret", phai_sql::server::UserRole::parse("ai")).unwrap();
        set_grant(&dir, "bot", "erp", "notes", true).unwrap();
        set_grant(&dir, "bot", "erp", "cheap", true).unwrap();
        set_grant(&dir, "bot", "erp", "notes", true).unwrap();
        assert_eq!(grants(&dir).unwrap(), [("bot".to_string(), "erp".to_string(), "cheap".to_string()), ("bot".into(), "erp".into(), "notes".into())]);
        set_grant(&dir, "bot", "erp", "cheap", false).unwrap();
        set_grant(&dir, "bot", "erp", "nothing", false).unwrap();
        assert_eq!(grants(&dir).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Sealed copies: no plain database left in the folder, brought back with the machine key or
    /// the recovery key, refused with another key or a byte changed (nothing changed then); old
    /// plain copies sealed by the next copy; a rescue's open gives the same SHA-256 as info.
    #[test]
    fn sealed_copies() {
        use phai_backup::seal::{Key, Kind};
        let (dir, to) = (folder("sealed-dir"), folder("sealed-to"));
        database(&dir, "shop", &["first"]);
        // a copy from before sealing
        let old = back_up(&dir, &to, Why::Hand, 1_796_842_700, None, &[], &|_, _, _| {}).unwrap();
        assert!(to.join(&old.dir).join("shop.phdb").is_file());
        let machine = Key::new(Kind::Machine, [5; 32]);
        let rk = Key::recovery(&phai_crypto::recovery::from_bytes(&[9; 16]));
        let both = [machine.clone(), rk.clone()];
        let n = back_up(&dir, &to, Why::Nightly, 1_796_842_800, None, &both, &|_, _, _| {}).unwrap();
        let f = to.join(&n.dir);
        assert!(f.join("shop.phdb.sealed").is_file() && !f.join("shop.phdb").exists(), "sealed, nothing plain");
        assert!(phai_backup::seal::is_sealed(&f.join("shop.phdb.sealed")).unwrap());
        // the older plain copy was sealed too
        assert!(to.join(&old.dir).join("shop.phdb.sealed").is_file() && !to.join(&old.dir).join("shop.phdb").exists());
        let mut found = vec![];
        for e in walk(&to) {
            if e.extension().is_some_and(|x| x == "phdb") {
                found.push(e);
            }
        }
        assert!(found.is_empty(), "no plain copy anywhere: {found:?}");
        // the database changed, then brought back by the recovery key alone
        change(&dir, "shop", "second");
        let other = Key::new(Kind::Machine, [6; 32]);
        let e = restore(&dir, &to, &n.dir, "shop", 1_796_842_900, std::slice::from_ref(&other), std::slice::from_ref(&other)).unwrap_err();
        assert!(e.starts_with("เปิดสำเนา shop ไม่ได้"), "{e}");
        assert!(words(&dir, "shop").contains(&"second".to_string()), "nothing changed");
        restore(&dir, &to, &n.dir, "shop", 1_796_842_900, std::slice::from_ref(&rk), &both).unwrap();
        assert_eq!(words(&dir, "shop"), ["first"]);
        assert!(!std::fs::read_dir(&to).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with(".open-")), "the opened copy removed");
        // the copy made before the restore was sealed as well
        let before = nights(&to).into_iter().find(|x| x.why == Why::Before).unwrap();
        assert!(to.join(&before.dir).join("shop.phdb.sealed").is_file());
        // the old copy, sealed afterwards, still opens and matches its info
        restore(&dir, &to, &old.dir, "shop", 1_796_843_000, std::slice::from_ref(&machine), &both).unwrap();
        // a byte changed in the sealed copy: refused, nothing changed
        change(&dir, "shop", "third");
        let p = f.join("shop.phdb.sealed");
        let mut b = std::fs::read(&p).unwrap();
        let k = b.len() - 30;
        b[k] ^= 1;
        std::fs::write(&p, b).unwrap();
        assert!(restore(&dir, &to, &n.dir, "shop", 1_796_843_100, &both, &both).unwrap_err().starts_with("เปิดสำเนา shop ไม่ได้"));
        assert_eq!(words(&dir, "shop"), ["third"]);
        // the rescue's open: the same sum as info
        let q = to.join(&before.dir).join("shop.phdb.sealed");
        let out = to.join("rescued.phdb");
        let sum = phai_backup::open_file(&q, &out, std::slice::from_ref(&rk)).unwrap();
        let hex: String = sum.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, before.copies.iter().find(|c| c.db == "shop").unwrap().sha);
    }

    fn change(dir: &Path, name: &str, word: &str) {
        let d = phai_sql::Database::open_writable(dir.join(format!("{name}.phdb"))).unwrap();
        d.execute("UPDATE notes SET words = ?1", &[phai_sql::Value::Text(word.to_string())]).unwrap();
    }

    fn walk(d: &Path) -> Vec<PathBuf> {
        let mut out = vec![];
        for e in std::fs::read_dir(d).unwrap().flatten() {
            if e.file_type().unwrap().is_dir() {
                out.extend(walk(&e.path()));
            } else {
                out.push(e.path());
            }
        }
        out
    }
}
