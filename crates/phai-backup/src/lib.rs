//! `phai-backup`: Phai's backup files (docs/backup-format.md, version 1; milestone ก4).
//!
//! [`backup`] writes the machine's state (`etc`, `root`, `home`, `srv`, `var/lib/phai`) into one
//! ustar file with a SHA-256 manifest; [`check`] reads a backup through and refuses it unless
//! every rule of the format holds; [`restore`] checks, backs up first, then writes each file
//! whole or not at all. `phaid` runs these; `phai backup` and `phai restore` ask it. Every backup
//! `phaid` makes is sealed ([`seal`], docs/backup-format.md section 6): [`Options::seal`] names the
//! keys it is wrapped for, and [`check_with`] and [`restore_with`] take the keys that open it.

pub mod seal;

use phai_crypto::{hex, Sha256};
use phai_tar::{Header, Kind, Reader, Writer};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

pub const FORMAT: &str = "1";
/// What a Phai machine backs up (docs/backup-format.md section 1).
pub const SOURCES: [&str; 5] = ["etc", "root", "home", "srv", "var/lib/phai"];
/// Where `phai backup` writes when it is not told.
pub const DEFAULT_DEST: &str = "/var/backups/phai";
pub const INFO: &str = "phai-backup/info";
pub const MANIFEST: &str = "phai-backup/manifest";

/// Why a backup or restore did not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The destination has no room; nothing (or nothing unfinished) was left there.
    Full(String),
    /// The backup file breaks a rule of docs/backup-format.md section 3; nothing was written.
    Refused(String),
    /// Anything else the system said.
    Io(String),
    /// The backup is sealed and none of the keys given opens it; the message says which would.
    NeedsKey(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Full(m) | Error::Refused(m) | Error::Io(m) | Error::NeedsKey(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for Error {}

fn io_err(what: impl std::fmt::Display, e: io::Error) -> Error {
    if is_full(&e) {
        Error::Full(format!("{what}: the disk is full"))
    } else {
        Error::Io(format!("{what}: {e}"))
    }
}

/// ENOSPC (28) or EDQUOT (122): no room left.
fn is_full(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::StorageFull || e.kind() == io::ErrorKind::QuotaExceeded || matches!(e.raw_os_error(), Some(28) | Some(122))
}

// ---------------------------------------------------------------- names

/// Why a name is not safe, or `None` when it is (docs/backup-format.md sections 1 and 3).
/// `path` is relative, without a directory's trailing `/`.
pub fn name_problem(path: &[u8]) -> Option<&'static str> {
    let Ok(s) = std::str::from_utf8(path) else { return Some("strange name") };
    if s.chars().any(|c| c.is_control()) {
        return Some("strange name");
    }
    if s.is_empty() || s.starts_with('/') {
        return Some("not a relative path");
    }
    if s.split('/').any(|part| part.is_empty() || part == "." || part == "..") {
        return Some("an empty, . or .. part");
    }
    None
}

/// Whether `path` is one of `sources` or under one.
fn inside(path: &str, sources: &[String]) -> bool {
    sources.iter().any(|s| path == s || (path.len() > s.len() && path.starts_with(s.as_str()) && path.as_bytes()[s.len()] == b'/'))
}

// ---------------------------------------------------------------- time

/// `secs` since 1970 as (year, month, day, hour, minute, second), UTC; days to a date by the
/// proleptic Gregorian calendar's 400-year cycle (146097 days).
pub fn utc(secs: u64) -> (i64, u32, u32, u32, u32, u32) {
    let days = (secs / 86400) as i64;
    let rest = secs % 86400;
    let z = days + 719_468; // days from 0000-03-01
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day, (rest / 3600) as u32, (rest % 3600 / 60) as u32, (rest % 60) as u32)
}

pub fn iso_time(secs: u64) -> String {
    let (y, mo, d, h, mi, s) = utc(secs);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

fn stamp(secs: u64) -> String {
    let (y, mo, d, h, mi, s) = utc(secs);
    format!("{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}")
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

// ---------------------------------------------------------------- info and manifest

/// The `phai-backup/info` member.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    pub made: String,
    pub host: String,
    pub phai: String,
    pub sources: Vec<String>,
}

impl Info {
    pub fn to_text(&self) -> String {
        format!("format = {FORMAT}\nmade = {}\nhost = {}\nphai = {}\nsources = {}\n", self.made, self.host, self.phai, self.sources.join(" "))
    }

    pub fn parse(text: &str) -> Result<Info, String> {
        let mut m = HashMap::new();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let (k, v) = line.split_once('=').ok_or_else(|| format!("info: a line without '=': {line:?}"))?;
            m.insert(k.trim(), v.trim());
        }
        match m.get("format") {
            Some(&FORMAT) => {}
            Some(other) => return Err(format!("info: format {other} (this phai reads format {FORMAT})")),
            None => return Err("info: no format".into()),
        }
        let sources: Vec<String> = m.get("sources").map(|s| s.split_whitespace().map(String::from).collect()).unwrap_or_default();
        if sources.is_empty() {
            return Err("info: no sources".into());
        }
        if let Some(bad) = sources.iter().find(|s| name_problem(s.as_bytes()).is_some() || s.starts_with("phai-backup")) {
            return Err(format!("info: source {bad:?} is not a safe name"));
        }
        let get = |k: &str| m.get(k).map(|s| s.to_string()).unwrap_or_default();
        Ok(Info { made: get("made"), host: get("host"), phai: get("phai"), sources })
    }
}

/// One file's line of the manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub sha256: String,
    pub size: u64,
    pub path: String,
}

pub fn manifest_text(files: &[Listed]) -> String {
    let mut s = String::new();
    for f in files {
        s.push_str(&format!("{} {} {}\n", f.sha256, f.size, f.path));
    }
    let bytes: u64 = files.iter().map(|f| f.size).sum();
    s.push_str(&format!("end {} {bytes}\n", files.len()));
    s
}

pub fn parse_manifest(text: &str) -> Result<Vec<Listed>, String> {
    let mut out = vec![];
    let mut lines = text.lines();
    loop {
        let Some(line) = lines.next() else { return Err("manifest: no end line".into()) };
        if let Some(rest) = line.strip_prefix("end ") {
            let want = format!("{} {}", out.len(), out.iter().map(|f: &Listed| f.size).sum::<u64>());
            if rest != want {
                return Err(format!("manifest: end says {rest}, the lines say {want}"));
            }
            if lines.next().is_some() {
                return Err("manifest: lines after the end line".into());
            }
            return Ok(out);
        }
        let mut parts = line.splitn(3, ' ');
        let (Some(h), Some(n), Some(p)) = (parts.next(), parts.next(), parts.next()) else { return Err(format!("manifest: bad line {line:?}")) };
        let size = n.parse().map_err(|_| format!("manifest: bad size in {line:?}"))?;
        if h.len() != 64 || !h.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) {
            return Err(format!("manifest: bad sha256 in {line:?}"));
        }
        out.push(Listed { sha256: h.to_string(), size, path: p.to_string() });
    }
}

// ---------------------------------------------------------------- the machine's files

/// Permission bits, owner, time of a file as the system has them.
#[derive(Debug, Clone, Copy)]
struct Stat {
    mode: u32,
    uid: u32,
    gid: u32,
    mtime: u64,
    size: u64,
}

#[cfg(unix)]
fn stat_of(m: &fs::Metadata) -> Stat {
    use std::os::unix::fs::MetadataExt;
    Stat { mode: m.mode() & 0o7777, uid: m.uid(), gid: m.gid(), mtime: m.mtime().max(0) as u64, size: m.len() }
}

#[cfg(not(unix))]
fn stat_of(m: &fs::Metadata) -> Stat {
    let mtime = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
    Stat { mode: if m.is_dir() { 0o755 } else { 0o644 }, uid: 0, gid: 0, mtime, size: m.len() }
}

#[cfg(unix)]
fn name_bytes(n: &std::ffi::OsStr) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    n.as_bytes().to_vec()
}

#[cfg(not(unix))]
fn name_bytes(n: &std::ffi::OsStr) -> Vec<u8> {
    // A name Windows cannot give as UTF-8 is made strange on purpose (0xFF is never UTF-8).
    n.to_str().map(|s| s.as_bytes().to_vec()).unwrap_or_else(|| vec![0xff])
}

#[cfg(unix)]
fn link_bytes(p: &Path) -> io::Result<Vec<u8>> {
    Ok(name_bytes(fs::read_link(p)?.as_os_str()))
}

#[cfg(not(unix))]
fn link_bytes(p: &Path) -> io::Result<Vec<u8>> {
    Ok(fs::read_link(p)?.to_string_lossy().replace('\\', "/").into_bytes())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum What {
    Dir,
    File,
    Link,
}

struct Entry {
    rel: String,
    full: PathBuf,
    what: What,
    stat: Stat,
    link: Vec<u8>,
}

/// A path that was not backed up, and why (docs/backup-format.md section 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    pub path: String,
    pub why: String,
}

/// Every entry under `sources` of `root`, parents first, names in byte order; `exclude` (the
/// destination) is left out with what is under it.
fn walk(root: &Path, sources: &[String], exclude: Option<&Path>) -> Result<(Vec<Entry>, Vec<Skipped>), Error> {
    let mut entries = vec![];
    let mut skipped = vec![];
    for s in sources {
        let full = s.split('/').fold(root.to_path_buf(), |p, part| p.join(part));
        match fs::symlink_metadata(&full) {
            Ok(m) => visit(s.clone(), full, &m, exclude, &mut entries, &mut skipped)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(io_err(full.display(), e)),
        }
    }
    Ok((entries, skipped))
}

fn visit(rel: String, full: PathBuf, m: &fs::Metadata, exclude: Option<&Path>, out: &mut Vec<Entry>, skipped: &mut Vec<Skipped>) -> Result<(), Error> {
    if exclude.is_some_and(|x| x == full) {
        return Ok(());
    }
    let skip = |why: &str, skipped: &mut Vec<Skipped>| skipped.push(Skipped { path: format!("/{rel}"), why: why.to_string() });
    let ft = m.file_type();
    let stat = stat_of(m);
    let fits = |p: &str| phai_tar::split_name(p.as_bytes()).is_some();
    if ft.is_symlink() {
        let link = link_bytes(&full).map_err(|e| io_err(full.display(), e))?;
        if !fits(&rel) || link.len() > 100 {
            skip("name too long", skipped);
        } else if link.is_empty() || name_problem(&link).is_some_and(|w| w == "strange name") {
            skip("strange name", skipped);
        } else {
            out.push(Entry { rel, full, what: What::Link, stat, link });
        }
    } else if ft.is_dir() {
        if !fits(&format!("{rel}/")) {
            skip("name too long", skipped);
            return Ok(());
        }
        let mut children = vec![];
        for e in fs::read_dir(&full).map_err(|e| io_err(full.display(), e))? {
            let e = e.map_err(|e| io_err(full.display(), e))?;
            children.push((name_bytes(&e.file_name()), e.path()));
        }
        children.sort();
        out.push(Entry { rel: rel.clone(), full, what: What::Dir, stat, link: vec![] });
        for (name, path) in children {
            let shown = format!("{rel}/{}", String::from_utf8_lossy(&name));
            let Ok(n) = String::from_utf8(name) else {
                skipped.push(Skipped { path: format!("/{shown}"), why: "strange name".into() });
                continue;
            };
            let child = format!("{rel}/{n}");
            if name_problem(child.as_bytes()).is_some() {
                skipped.push(Skipped { path: format!("/{}", child.escape_debug()), why: "strange name".into() });
                continue;
            }
            match fs::symlink_metadata(&path) {
                Ok(cm) => visit(child, path, &cm, exclude, out, skipped)?,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {} // gone since read_dir
                Err(e) => return Err(io_err(path.display(), e)),
            }
        }
    } else if ft.is_file() {
        if !fits(&rel) {
            skip("name too long", skipped);
        } else if stat.size > phai_tar::MAX_SIZE {
            skip("too big", skipped);
        } else {
            out.push(Entry { rel, full, what: What::File, stat, link: vec![] });
        }
    } else {
        skip("not a file", skipped);
    }
    Ok(())
}

/// Numbers to names from `etc/passwd` or `etc/group` (name:x:number:...).
fn names_of(text: &str) -> HashMap<u32, Vec<u8>> {
    text.lines()
        .filter_map(|l| {
            let mut f = l.split(':');
            let name = f.next()?;
            let id = f.nth(1)?.parse().ok()?;
            Some((id, name.as_bytes().to_vec()))
        })
        .collect()
}

// ---------------------------------------------------------------- free space

/// Bytes free for an ordinary user of the file system that holds `dir` (statvfs(3): f_frsize *
/// f_bavail), or `None` where it cannot be asked.
#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
pub fn free_bytes(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    extern "C" {
        fn statvfs(path: *const std::ffi::c_char, buf: *mut [u64; 16]) -> i32;
    }
    let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    // struct statvfs on 64-bit Linux (glibc and musl): f_bsize, f_frsize, f_blocks, f_bfree,
    // f_bavail, ... 8 bytes each, 112 bytes in all; the buffer is 128 so it is never too small.
    let mut buf = [0u64; 16];
    // SAFETY: `c` is a NUL-terminated path that lives for the call; `buf` is larger than the
    // struct the C library writes.
    let r = unsafe { statvfs(c.as_ptr(), &mut buf) };
    (r == 0).then(|| buf[1].saturating_mul(buf[4]))
}

#[cfg(not(all(target_os = "linux", target_pointer_width = "64")))]
pub fn free_bytes(_dir: &Path) -> Option<u64> {
    None
}

// ---------------------------------------------------------------- writing a file whole

/// Writes `path` through `.NAME.part` beside it: renamed to `path` only when `fill` finished and
/// the bytes are synced. On any failure the part file is removed.
pub fn write_whole<T>(path: &Path, fill: impl FnOnce(&mut BufWriter<File>) -> io::Result<T>) -> io::Result<T> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let part = dir.join(format!(".{name}.part"));
    let _ = fs::remove_file(&part);
    let mut o = OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let f = o.open(&part)?;
    let result = (|| {
        let mut w = BufWriter::with_capacity(1 << 18, f);
        let t = fill(&mut w)?;
        let f = w.into_inner().map_err(|e| e.into_error())?;
        f.sync_all()?;
        drop(f);
        fs::rename(&part, path)?;
        #[cfg(unix)]
        if let Ok(d) = File::open(dir) {
            let _ = d.sync_all();
        }
        Ok(t)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&part);
    }
    result
}

// ---------------------------------------------------------------- backup

/// What to back up and where.
#[derive(Debug, Clone)]
pub struct Options {
    /// The machine's `/` (a test gives a folder).
    pub root: PathBuf,
    pub sources: Vec<String>,
    /// The folder the backup file goes into (made, mode 0700, if missing).
    pub dest: PathBuf,
    /// `-pre-restore` for the backup a restore makes first; empty otherwise.
    pub label: String,
    pub now: u64,
    /// The keys the backup is sealed for (docs/backup-format.md 6.1), the machine key first; none:
    /// a plain `.tar` (version 1, for tests and a rescue by hand).
    pub seal: Vec<seal::Key>,
}

impl Options {
    /// The machine's own backup to `dest`, sealed for the keys in [`seal::KEYS`] (a machine key
    /// made first when there is none).
    pub fn machine(dest: impl Into<PathBuf>) -> Result<Options, Error> {
        let ring = seal::Keyring::with_machine(Path::new(seal::KEYS)).map_err(|e| io_err(seal::KEYS, e))?;
        Ok(Options { root: PathBuf::from("/"), sources: SOURCES.iter().map(|s| s.to_string()).collect(), dest: dest.into(), label: String::new(), now: now(), seal: ring.sealing() })
    }
}

/// What a backup did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub file: PathBuf,
    pub files: u64,
    pub dirs: u64,
    pub links: u64,
    /// Bytes of the files' data.
    pub bytes: u64,
    /// The backup file's own size.
    pub size: u64,
    pub skipped: Vec<Skipped>,
    /// Files that were shorter when read than when listed (written padded with zeros).
    pub changed: Vec<String>,
    /// Plain backups from before (section 6.4) sealed in the same folder, and those that could not
    /// be (left as they were, with the reason).
    pub sealed_old: Vec<PathBuf>,
    pub seal_failed: Vec<String>,
}

fn host_of(root: &Path) -> String {
    let h = fs::read_to_string(root.join("etc/hostname")).unwrap_or_default();
    let h: String = h.trim().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    if h.is_empty() {
        "phai".into()
    } else {
        h
    }
}

fn rounded(n: u64) -> u64 {
    n.div_ceil(512) * 512
}

/// How many nightly backups are kept (docs/backup-format.md, milestone ก7: 7 nights).
pub const NIGHTS: usize = 7;

/// Removes the oldest backups in `dest` whose names carry `label` (for example `-nightly`) so that
/// `keep` remain; the files removed. Names hold the time (UTC), so name order is time order.
pub fn prune(dest: &Path, label: &str, keep: usize) -> io::Result<Vec<PathBuf>> {
    let mut found: Vec<PathBuf> = Vec::new();
    for e in fs::read_dir(dest)?.flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        let stem = n.strip_suffix(seal::SUFFIX).or_else(|| n.strip_suffix(".tar")).unwrap_or("");
        let labelled = stem.ends_with(label) || stem.rsplit_once('-').is_some_and(|(s, k)| s.ends_with(label) && k.bytes().all(|b| b.is_ascii_digit()));
        if n.starts_with("phai-backup-") && labelled && e.file_type().map(|t| t.is_file()).unwrap_or(false) {
            found.push(e.path());
        }
    }
    // the time is the part after the host: compare by it, not by the host
    let key = |p: &PathBuf| {
        let n = p.file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
        let b = n.as_bytes();
        (0..b.len().saturating_sub(15)).rev().find(|&i| b[i] == b'-' && b[i + 9] == b'-' && b[i + 1..i + 9].iter().all(u8::is_ascii_digit)).map(|i| n[i..].to_string()).unwrap_or(n)
    };
    found.sort_by_key(key);
    let extra = found.len().saturating_sub(keep);
    let gone: Vec<PathBuf> = found.into_iter().take(extra).collect();
    for p in &gone {
        fs::remove_file(p)?;
    }
    Ok(gone)
}

pub fn backup(o: &Options) -> Result<Report, Error> {
    if !o.dest.is_dir() {
        fs::create_dir_all(&o.dest).map_err(|e| io_err(format!("cannot make {}", o.dest.display()), e))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&o.dest, fs::Permissions::from_mode(0o700));
        }
    }
    let root = fs::canonicalize(&o.root).map_err(|e| io_err(o.root.display(), e))?;
    let dest = fs::canonicalize(&o.dest).map_err(|e| io_err(o.dest.display(), e))?;
    let (entries, skipped) = walk(&root, &o.sources, Some(&dest))?;
    let host = host_of(&root);
    let info = Info { made: iso_time(o.now), host: host.clone(), phai: env!("CARGO_PKG_VERSION").into(), sources: o.sources.clone() }.to_text();

    // The room it needs: every header, every file rounded to blocks, the manifest, the end.
    let files: Vec<&Entry> = entries.iter().filter(|e| e.what == What::File).collect();
    let manifest_guess: u64 = files.iter().map(|e| 64 + 22 + e.rel.len() as u64 + 2).sum::<u64>() + 64;
    let mut need = 512 * (entries.len() as u64 + 2) + files.iter().map(|e| rounded(e.stat.size)).sum::<u64>() + rounded(info.len() as u64) + rounded(manifest_guess) + 1024;
    if !o.seal.is_empty() {
        need += (seal::HEADER + seal::PER_CHUNK) as u64 + need.div_ceil(seal::CHUNK as u64) * seal::PER_CHUNK as u64;
    }
    if let Some(free) = free_bytes(&dest) {
        if need > free {
            return Err(Error::Full(format!(
                "not enough room in {}: the backup needs about {} MiB, {} MiB is free; nothing was written",
                dest.display(),
                need.div_ceil(1 << 20),
                free >> 20
            )));
        }
    }

    let ext = if o.seal.is_empty() { ".tar" } else { seal::SUFFIX };
    let mut file = dest.join(format!("phai-backup-{host}-{}{}{ext}", stamp(o.now), o.label));
    let mut n = 2;
    while file.exists() {
        file = dest.join(format!("phai-backup-{host}-{}{}-{n}{ext}", stamp(o.now), o.label));
        n += 1;
    }
    let users = names_of(&fs::read_to_string(root.join("etc/passwd")).unwrap_or_default());
    let groups = names_of(&fs::read_to_string(root.join("etc/group")).unwrap_or_default());

    let mut changed = vec![];
    let mut listed = vec![];
    let mut vanished = vec![];
    let mut fill = |sink: &mut dyn Write| -> io::Result<()> {
        let mut w = Writer::new(sink);
        let mut h = Header::new(INFO, Kind::File);
        h.mode = 0o600;
        h.mtime = o.now;
        w.member(&h, info.as_bytes())?;
        for e in &entries {
            let mut h = Header::new(e.rel.as_bytes(), Kind::File);
            h.mode = e.stat.mode;
            h.uid = e.stat.uid;
            h.gid = e.stat.gid;
            h.mtime = e.stat.mtime;
            h.uname = users.get(&e.stat.uid).cloned().unwrap_or_default();
            h.gname = groups.get(&e.stat.gid).cloned().unwrap_or_default();
            match e.what {
                What::Dir => {
                    h.kind = Kind::Directory;
                    h.path.push(b'/');
                    w.header(&h)?;
                }
                What::Link => {
                    h.kind = Kind::Symlink;
                    h.link = e.link.clone();
                    w.header(&h)?;
                }
                What::File => {
                    let f = match File::open(&e.full) {
                        Ok(f) => f,
                        Err(err) if err.kind() == io::ErrorKind::NotFound => {
                            vanished.push(Skipped { path: format!("/{}", e.rel), why: "gone while backing up".into() });
                            continue;
                        }
                        Err(err) => return Err(io::Error::new(err.kind(), format!("{}: {err}", e.full.display()))),
                    };
                    h.size = e.stat.size;
                    w.header(&h)?;
                    let mut sha = Sha256::new();
                    let mut left = e.stat.size;
                    let mut r = BufReader::with_capacity(1 << 16, f);
                    let mut buf = vec![0u8; 1 << 16];
                    while left > 0 {
                        let want = left.min(buf.len() as u64) as usize;
                        let got = r.read(&mut buf[..want])?;
                        if got == 0 {
                            // Shorter now than when listed: the rest is zeros, and it is said.
                            changed.push(format!("/{}", e.rel));
                            buf[..want].fill(0);
                            sha.update(&buf[..want]);
                            w.write_all(&buf[..want])?;
                            left -= want as u64;
                            continue;
                        }
                        sha.update(&buf[..got]);
                        w.write_all(&buf[..got])?;
                        left -= got as u64;
                    }
                    listed.push(Listed { sha256: hex(&sha.finish()), size: e.stat.size, path: e.rel.clone() });
                }
            }
        }
        let mut h = Header::new(MANIFEST, Kind::File);
        h.mode = 0o600;
        h.mtime = o.now;
        w.member(&h, manifest_text(&listed).as_bytes())?;
        w.finish()?;
        Ok(())
    };
    let written = write_whole(&file, |out| {
        if o.seal.is_empty() {
            return fill(out);
        }
        let mut s = seal::Sealer::new(&mut *out, &o.seal)?;
        fill(&mut s)?;
        s.finish()
    });
    if let Err(e) = written {
        return Err(if is_full(&e) {
            Error::Full(format!("{} is full; the unfinished backup was removed, nothing was kept", dest.display()))
        } else {
            Error::Io(format!("backup to {}: {e}; the unfinished backup was removed", dest.display()))
        });
    }
    let mut skipped = skipped;
    skipped.extend(vanished);
    let count = |w: What| entries.iter().filter(|e| e.what == w).count() as u64;
    // plain backups left from before sealing began: sealed now, beside this one (6.4)
    let (sealed_old, seal_failed) = if o.seal.is_empty() { (vec![], vec![]) } else { seal_plain(&dest, &o.seal).unwrap_or_else(|e| (vec![], vec![format!("{}: {e}", dest.display())])) };
    Ok(Report {
        sealed_old,
        seal_failed,
        size: fs::metadata(&file).map(|m| m.len()).unwrap_or(0),
        file,
        files: listed.len() as u64,
        dirs: count(What::Dir),
        links: count(What::Link),
        bytes: listed.iter().map(|l| l.size).sum(),
        skipped,
        changed,
    })
}

// ---------------------------------------------------------------- check

/// A backup that passed every rule of docs/backup-format.md section 3.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub info: Info,
    pub files: Vec<Listed>,
    pub dirs: u64,
    pub links: u64,
    pub bytes: u64,
}

fn refused(m: impl Into<String>) -> Error {
    Error::Refused(m.into())
}

fn read_small(r: &mut impl Read, size: u64, limit: u64, what: &str) -> Result<String, Error> {
    if size > limit {
        return Err(refused(format!("{what} is {size} bytes, more than {limit}")));
    }
    let mut s = Vec::with_capacity(size as usize);
    r.read_to_end(&mut s).map_err(|e| refused(format!("{what}: {e}")))?;
    String::from_utf8(s).map_err(|_| refused(format!("{what} is not UTF-8")))
}

/// The archive's bytes: a plain `.tar` as it is, a sealed one through [`seal::Opener`] with `keys`.
fn input(archive: &Path, keys: &[seal::Key]) -> Result<Box<dyn Read>, Error> {
    let f = File::open(archive).map_err(|e| io_err(archive.display(), e))?;
    let r = BufReader::with_capacity(1 << 18, f);
    if !seal::is_sealed(archive).map_err(|e| io_err(archive.display(), e))? {
        return Ok(Box::new(r));
    }
    match seal::Opener::new(r, keys) {
        Ok(o) => Ok(Box::new(o)),
        Err(seal::Refused::NoKey(k)) => Err(Error::NeedsKey(format!("{}: {}", archive.display(), seal::Refused::NoKey(k)))),
        Err(e) => Err(refused(format!("{} is damaged: {e}", archive.display()))),
    }
}

/// Reads the whole backup and checks it; writes nothing. A sealed one needs [`check_with`].
pub fn check(archive: &Path) -> Result<Checked, Error> {
    check_with(archive, &[])
}

/// [`check`], a sealed backup opened by one of `keys` (docs/backup-format.md 6.3).
pub fn check_with(archive: &Path, keys: &[seal::Key]) -> Result<Checked, Error> {
    let mut r = Reader::new(input(archive, keys)?);
    let bad = |e: io::Error| refused(format!("{} is damaged: {e}", archive.display()));
    let first = r.next_header().map_err(bad)?.ok_or_else(|| refused("the archive is empty"))?;
    if first.path != INFO.as_bytes() || first.kind != Kind::File {
        return Err(refused(format!("{} is not a Phai backup (its first member is not {INFO})", archive.display())));
    }
    let info = Info::parse(&read_small(&mut r, first.size, 64 << 10, INFO)?).map_err(refused)?;
    let mut files = vec![];
    let mut seen: HashSet<Vec<u8>> = HashSet::new();
    let mut links: HashSet<Vec<u8>> = HashSet::new();
    let (mut dirs, mut nlinks) = (0u64, 0u64);
    let manifest = loop {
        let h = r.next_header().map_err(bad)?.ok_or_else(|| refused("the backup has no manifest (it was cut short?)"))?;
        if h.path == MANIFEST.as_bytes() {
            break read_small(&mut r, h.size, 1 << 30, MANIFEST)?;
        }
        let mut path = h.path.clone();
        if h.kind == Kind::Directory && path.ends_with(b"/") {
            path.pop();
        }
        let shown = String::from_utf8_lossy(&path).escape_debug().to_string();
        if let Some(why) = name_problem(&path) {
            return Err(refused(format!("refused: the name {shown:?} ({why})")));
        }
        let p = String::from_utf8(path.clone()).expect("checked as UTF-8");
        if !inside(&p, &info.sources) {
            return Err(refused(format!("refused: {p:?} is outside the backup's sources ({})", info.sources.join(" "))));
        }
        if !seen.insert(path.clone()) {
            return Err(refused(format!("refused: {p:?} is in the backup twice")));
        }
        if path.iter().enumerate().any(|(i, &c)| c == b'/' && links.contains(&path[..i])) {
            return Err(refused(format!("refused: {p:?} is under a symbolic link of the backup")));
        }
        match h.kind {
            Kind::Directory => dirs += 1,
            Kind::Symlink => {
                if h.link.is_empty() || name_problem(&h.link) == Some("strange name") {
                    return Err(refused(format!("refused: the link {p:?} has a strange target")));
                }
                links.insert(path);
                nlinks += 1;
            }
            Kind::File => {
                let mut sha = Sha256::new();
                let mut buf = vec![0u8; 1 << 16];
                loop {
                    let n = r.read(&mut buf).map_err(bad)?;
                    if n == 0 {
                        break;
                    }
                    sha.update(&buf[..n]);
                }
                files.push(Listed { sha256: hex(&sha.finish()), size: h.size, path: p });
            }
            other => return Err(refused(format!("refused: {p:?} is not a file, directory or link ({other:?})"))),
        }
    };
    if r.next_header().map_err(bad)?.is_some() {
        return Err(refused("refused: members after the manifest"));
    }
    // read to the very end: a sealed backup's last chunk, and nothing after it, is only seen there
    // (a plain one's padding after its end blocks is ustar's own)
    io::copy(&mut r.into_inner(), &mut io::sink()).map_err(bad)?;
    let listed = parse_manifest(&manifest).map_err(refused)?;
    if listed.len() != files.len() {
        return Err(refused(format!("refused: the manifest lists {} files, the backup holds {}", listed.len(), files.len())));
    }
    for (l, f) in listed.iter().zip(&files) {
        if l != f {
            return Err(refused(format!("refused: {} does not match the manifest (sha256 or size differs)", f.path)));
        }
    }
    let bytes = files.iter().map(|f| f.size).sum();
    Ok(Checked { info, files, dirs, links: nlinks, bytes })
}

// ---------------------------------------------------------------- plain backups sealed

/// The file `plain` sealed for `keys` into `to` (written whole, 0600), then read back through the
/// seal and its SHA-256 compared; `plain` is left for the caller to remove. Used for the old plain
/// backups and for other files kept as backups (phai-roles' database copies).
pub fn seal_file(plain: &Path, to: &Path, keys: &[seal::Key]) -> io::Result<()> {
    let mut sum = Sha256::new();
    write_whole(to, |out| {
        let mut s = seal::Sealer::new(&mut *out, keys)?;
        let mut r = BufReader::with_capacity(1 << 18, File::open(plain)?);
        let mut buf = vec![0u8; 1 << 16];
        loop {
            let n = r.read(&mut buf)?;
            if n == 0 {
                break;
            }
            sum.update(&buf[..n]);
            s.write_all(&buf[..n])?;
        }
        s.finish()
    })?;
    // read back through the seal before the plain one may go
    let back = open_file_sum(to, None, keys)?;
    if back != sum.finish() {
        let _ = fs::remove_file(to);
        return Err(io::Error::new(io::ErrorKind::InvalidData, "the sealed copy reads back differently"));
    }
    Ok(())
}

/// The sealed file `sealed` opened with `keys` into `to` (written whole, 0600; renamed into place
/// only when every chunk opened), giving its SHA-256. A key that does not open it, or a chunk
/// changed, cut or added, is `InvalidData` with the seal's reason, and `to` is not made.
pub fn open_file(sealed: &Path, to: &Path, keys: &[seal::Key]) -> io::Result<[u8; 32]> {
    write_whole(to, |out| open_file_sum(sealed, Some(out), keys))
}

fn open_file_sum(sealed: &Path, mut out: Option<&mut BufWriter<File>>, keys: &[seal::Key]) -> io::Result<[u8; 32]> {
    let mut sum = Sha256::new();
    let mut o = seal::Opener::new(BufReader::with_capacity(1 << 18, File::open(sealed)?), keys).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = o.read(&mut buf)?;
        if n == 0 {
            break;
        }
        sum.update(&buf[..n]);
        if let Some(w) = out.as_mut() {
            w.write_all(&buf[..n])?;
        }
    }
    Ok(sum.finish())
}

/// The plain `.tar` backups in `dest` (made before section 6), each sealed for `keys` beside it,
/// read back and compared byte for byte through the seal, and only then removed. The sealed
/// files made; a plain one that fails is left as it is and named in the second list.
pub fn seal_plain(dest: &Path, keys: &[seal::Key]) -> io::Result<(Vec<PathBuf>, Vec<String>)> {
    let mut done = vec![];
    let mut failed = vec![];
    let mut plain: Vec<PathBuf> = fs::read_dir(dest)?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("phai-backup-") && n.to_string_lossy().ends_with(".tar")))
        .collect();
    plain.sort();
    for p in plain {
        let to = seal::sealed_name(&p);
        let one = (|| -> io::Result<()> {
            if seal::is_sealed(&p)? {
                return Err(io::Error::other("named .tar but already sealed"));
            }
            seal_file(&p, &to, keys)?;
            fs::remove_file(&p)
        })();
        match one {
            Ok(()) => done.push(to),
            Err(e) => failed.push(format!("{}: {e}", p.display())),
        }
    }
    Ok((done, failed))
}

// ---------------------------------------------------------------- restore

/// What a restore did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restored {
    /// The backup made first (docs/backup-format.md section 4, step 2).
    pub before: Report,
    pub files: u64,
    pub dirs: u64,
    pub links: u64,
    pub bytes: u64,
}

#[cfg(unix)]
fn own(path: &Path, h: &Header, link: bool) -> io::Result<()> {
    if link {
        std::os::unix::fs::lchown(path, Some(h.uid), Some(h.gid))
    } else {
        std::os::unix::fs::chown(path, Some(h.uid), Some(h.gid))?;
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(h.mode & 0o7777))
    }
}

#[cfg(not(unix))]
fn own(_path: &Path, _h: &Header, _link: bool) -> io::Result<()> {
    Ok(())
}

fn mtime_of(h: &Header) -> std::time::SystemTime {
    std::time::UNIX_EPOCH + std::time::Duration::from_secs(h.mtime)
}

#[cfg(unix)]
fn make_link(target: &[u8], at: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    std::os::unix::fs::symlink(std::ffi::OsStr::from_bytes(target), at)
}

#[cfg(windows)]
fn make_link(target: &[u8], at: &Path) -> io::Result<()> {
    std::os::windows::fs::symlink_file(String::from_utf8_lossy(target).as_ref(), at)
}

/// Checks `archive`, backs up the same sources of `root` into `before_dest` first, then writes
/// the backup's members under `root`. A sealed backup needs [`restore_with`].
pub fn restore(archive: &Path, root: &Path, before_dest: &Path, now: u64) -> Result<Restored, Error> {
    restore_with(archive, root, before_dest, now, &[], &[])
}

/// [`restore`], the backup opened by one of `open`, the backup made first sealed for `seal`.
pub fn restore_with(archive: &Path, root: &Path, before_dest: &Path, now: u64, open: &[seal::Key], seal: &[seal::Key]) -> Result<Restored, Error> {
    let checked = check_with(archive, open)?;
    let before = backup(&Options { root: root.to_path_buf(), sources: checked.info.sources.clone(), dest: before_dest.to_path_buf(), label: "-pre-restore".into(), now, seal: seal.to_vec() })
        .map_err(|e| match e {
            Error::Full(m) => Error::Full(format!("the backup before restoring could not be made, nothing was restored: {m}")),
            other => Error::Io(format!("the backup before restoring could not be made, nothing was restored: {other}")),
        })?;
    let later = |m: String| Error::Io(format!("{m}. Files restored up to here stay; the machine as it was before is in {}", before.file.display()));
    let later_io = |what: &Path, e: io::Error| {
        let m = if is_full(&e) { format!("{}: the disk is full", what.display()) } else { format!("{}: {e}", what.display()) };
        later(m)
    };
    let mut r = Reader::new(input(archive, open).map_err(|e| later(e.to_string()))?);
    let mut file_no = 0usize;
    let mut dirs_done: Vec<(PathBuf, Header)> = vec![];
    let temp_name = format!(".phai-restore-{}", std::process::id());
    while let Some(h) = r.next_header().map_err(|e| later(format!("{}: {e}", archive.display())))? {
        if h.path == INFO.as_bytes() || h.path == MANIFEST.as_bytes() {
            continue;
        }
        let rel = String::from_utf8_lossy(&h.path).trim_end_matches('/').to_string();
        let target = root.join(&rel);
        let parent = target.parent().unwrap_or(root).to_path_buf();
        fs::create_dir_all(&parent).map_err(|e| later_io(&parent, e))?;
        let temp = parent.join(&temp_name);
        let _ = fs::remove_file(&temp);
        match h.kind {
            Kind::Directory => {
                match fs::metadata(&target) {
                    Ok(m) if m.is_dir() => {}
                    Ok(_) => return Err(later(format!("{} is not a directory now, but is one in the backup", target.display()))),
                    Err(_) => fs::create_dir(&target).map_err(|e| later_io(&target, e))?,
                }
                dirs_done.push((target, h));
            }
            Kind::Symlink => {
                if fs::symlink_metadata(&target).is_ok_and(|m| m.is_dir()) {
                    return Err(later(format!("{} is a directory now, but a link in the backup", target.display())));
                }
                make_link(&h.link, &temp).map_err(|e| later_io(&target, e))?;
                let done = own(&temp, &h, true).and_then(|_| fs::rename(&temp, &target));
                if let Err(e) = done {
                    let _ = fs::remove_file(&temp);
                    return Err(later_io(&target, e));
                }
            }
            Kind::File => {
                if fs::symlink_metadata(&target).is_ok_and(|m| m.is_dir()) {
                    return Err(later(format!("{} is a directory now, but a file in the backup", target.display())));
                }
                let want = &checked.files[file_no];
                file_no += 1;
                let done = (|| -> io::Result<()> {
                    let mut out = OpenOptions::new().write(true).create_new(true).open(&temp)?;
                    let mut sha = Sha256::new();
                    let mut buf = vec![0u8; 1 << 16];
                    loop {
                        let n = r.read(&mut buf)?;
                        if n == 0 {
                            break;
                        }
                        sha.update(&buf[..n]);
                        out.write_all(&buf[..n])?;
                    }
                    if hex(&sha.finish()) != want.sha256 {
                        return Err(io::Error::new(io::ErrorKind::InvalidData, "the backup changed while restoring (sha256 differs from its manifest)"));
                    }
                    out.sync_all()?;
                    out.set_modified(mtime_of(&h))?;
                    drop(out);
                    own(&temp, &h, false)?;
                    fs::rename(&temp, &target)
                })();
                if let Err(e) = done {
                    let _ = fs::remove_file(&temp);
                    return Err(later_io(&target, e));
                }
            }
            _ => unreachable!("check() refused other kinds"),
        }
    }
    // Directories last, deepest first, so writing into them does not change their time again.
    for (dir, h) in dirs_done.iter().rev() {
        own(dir, h, false).map_err(|e| later_io(dir, e))?;
        #[cfg(unix)]
        if let Ok(d) = File::open(dir) {
            let _ = d.set_modified(mtime_of(h));
        }
    }
    Ok(Restored { before, files: checked.files.len() as u64, dirs: checked.dirs, links: checked.links, bytes: checked.bytes })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh folder under the system's temporary folder.
    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("phai-backup-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn sources() -> Vec<String> {
        vec!["etc".into(), "srv".into()]
    }

    /// A small machine: files with Thai names, an empty file, a larger one, nested folders.
    fn machine(root: &Path) {
        fs::create_dir_all(root.join("etc/phai")).unwrap();
        fs::create_dir_all(root.join("srv/ไฟล์งาน/ลึก")).unwrap();
        fs::write(root.join("etc/hostname"), "phai-test\n").unwrap();
        fs::write(root.join("etc/phai/installed"), "disk = /dev/sda\n").unwrap();
        fs::write(root.join("srv/ไฟล์งาน/บัญชี.txt"), "ยอดยกมา 1,000 บาท\n").unwrap();
        fs::write(root.join("srv/ไฟล์งาน/ลึก/ว่าง"), "").unwrap();
        let big: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        fs::write(root.join("srv/big.bin"), big).unwrap();
    }

    /// Every file under `dir` with its sha256, as `sha256sum` would list them.
    fn sums(dir: &Path) -> Vec<(String, String)> {
        fn go(base: &Path, d: &Path, out: &mut Vec<(String, String)>) {
            for e in fs::read_dir(d).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    go(base, &p, out);
                } else {
                    out.push((p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/"), hex(&Sha256::digest(&fs::read(&p).unwrap()))));
                }
            }
        }
        let mut out = vec![];
        go(dir, dir, &mut out);
        out.sort();
        out
    }

    #[test]
    fn dates_from_seconds() {
        assert_eq!(iso_time(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_time(951_868_800), "2000-03-01T00:00:00Z");
        assert_eq!(iso_time(1_000_000_000), "2001-09-09T01:46:40Z");
        assert_eq!(iso_time(4_107_542_400), "2100-03-01T00:00:00Z");
        assert_eq!(iso_time(1_709_164_800), "2024-02-29T00:00:00Z");
        assert_eq!(stamp(1_000_000_000), "20010909-014640");
    }

    #[test]
    fn names() {
        for good in ["etc/passwd", "srv/ไฟล์งาน/บัญชี.txt", "home/a b/c\\d", "etc/.hidden"] {
            assert_eq!(name_problem(good.as_bytes()), None, "{good}");
        }
        for bad in ["", "/etc/passwd", "etc/../root", "../etc", "etc//x", "etc/./x", "etc/a\nb", "etc/a\u{1b}[2J", "etc/\u{85}", "etc/x/"] {
            assert!(name_problem(bad.as_bytes()).is_some(), "{bad:?}");
        }
        assert_eq!(name_problem(b"etc/\xff\xfe"), Some("strange name"));
        let s = sources();
        assert!(inside("etc", &s) && inside("etc/passwd", &s) && inside("srv/x", &s));
        assert!(!inside("etcetera", &s) && !inside("usr/bin", &s) && !inside("et", &s));
    }

    #[test]
    fn info_and_manifest_read_back() {
        let i = Info { made: iso_time(0), host: "phai".into(), phai: "0.1.0".into(), sources: sources() };
        assert_eq!(Info::parse(&i.to_text()).unwrap(), i);
        assert!(Info::parse("format = 2\nsources = etc\n").unwrap_err().contains("format 2"));
        assert!(Info::parse("format = 1\nsources = ../etc\n").is_err());
        let l = vec![Listed { sha256: hex(&Sha256::digest(b"x")), size: 1, path: "etc/a b".into() }];
        assert_eq!(parse_manifest(&manifest_text(&l)).unwrap(), l);
        assert!(parse_manifest(&manifest_text(&l).replace("end 1 1", "end 1 2")).is_err());
        assert!(parse_manifest("").is_err());
    }

    #[test]
    fn back_up_wipe_restore_and_every_sha256_matches() {
        let t = temp("round");
        let root = t.join("root");
        machine(&root);
        let dest = t.join("backups");
        let before = sums(&root);
        let o = Options { root: root.clone(), sources: sources(), dest: dest.clone(), label: String::new(), now: 1_764_640_000, seal: vec![] };
        let rep = backup(&o).unwrap();
        assert_eq!(rep.file.file_name().unwrap().to_string_lossy(), "phai-backup-phai-test-20251202-014640.tar");
        assert_eq!((rep.files, rep.dirs), (5, 5)); // etc, etc/phai, srv, srv/ไฟล์งาน, srv/ไฟล์งาน/ลึก
        assert!(rep.skipped.is_empty(), "{:?}", rep.skipped);
        let c = check(&rep.file).unwrap();
        assert_eq!(c.info.host, "phai-test");
        assert_eq!(c.bytes, rep.bytes);
        // wipe, then restore
        fs::remove_dir_all(root.join("srv")).unwrap();
        fs::write(root.join("etc/hostname"), "changed\n").unwrap();
        fs::write(root.join("etc/new-since"), "kept: not in the backup\n").unwrap();
        let back = restore(&rep.file, &root, &dest, 1_764_640_100).unwrap();
        assert_eq!(back.files, 5);
        let mut after = sums(&root);
        after.retain(|(p, _)| p != "etc/new-since");
        assert_eq!(after, before);
        assert_eq!(fs::read_to_string(root.join("etc/new-since")).unwrap(), "kept: not in the backup\n");
        // the backup made first holds the machine as it was just before (hostname "changed")
        let pre = check(&back.before.file).unwrap();
        assert!(back.before.file.to_string_lossy().ends_with("-pre-restore.tar"));
        assert_eq!(pre.info.host, "changed");
        assert!(pre.files.iter().all(|f| !f.path.starts_with("srv/")), "srv was wiped");
        // no part files, no temporary files left anywhere
        assert!(fs::read_dir(&dest).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().starts_with('.')));
        let _ = fs::remove_dir_all(&t);
    }

    #[test]
    fn the_destination_inside_a_source_is_left_out() {
        let t = temp("inside");
        let root = t.join("root");
        machine(&root);
        let dest = root.join("srv/backups");
        let o = Options { root: root.clone(), sources: sources(), dest: dest.clone(), label: String::new(), now: 1, seal: vec![] };
        let first = backup(&o).unwrap();
        let second = backup(&o).unwrap();
        assert_ne!(first.file, second.file, "same second: a -2 name");
        assert!(check(&second.file).unwrap().files.iter().all(|f| !f.path.starts_with("srv/backups")));
        let _ = fs::remove_dir_all(&t);
    }

    #[test]
    fn sealed_backups_open_with_their_keys_only() {
        use seal::{Key, Kind};
        let t = temp("sealed");
        let root = t.join("root");
        machine(&root);
        let dest = t.join("dest");
        let m = Key::new(Kind::Machine, [7; 32]);
        let digits = phai_crypto::recovery::from_bytes(&[5; 16]);
        let r = Key::recovery(&digits);
        let o = Options { root: root.clone(), sources: sources(), dest: dest.clone(), label: String::new(), now: 1_764_640_000, seal: vec![m.clone(), r.clone()] };
        let made = backup(&o).unwrap();
        let name = made.file.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.ends_with(".tar.sealed"), "{name}");
        // the person's words and the machine's secrets are not in it
        let raw = fs::read(&made.file).unwrap();
        assert!(!raw.windows("ยอดยกมา".len()).any(|w| w == "ยอดยกมา".as_bytes()));
        assert!(!raw.windows(INFO.len()).any(|w| w == INFO.as_bytes()));
        // opened by either key, refused with neither, saying which would
        let a = check_with(&made.file, std::slice::from_ref(&m)).unwrap();
        assert_eq!(a.files.len() as u64, made.files);
        assert_eq!(check_with(&made.file, std::slice::from_ref(&r)).unwrap(), a);
        match check(&made.file) {
            Err(Error::NeedsKey(why)) => assert!(why.contains("machine") && why.contains("recovery"), "{why}"),
            other => panic!("{other:?}"),
        }
        // one byte more after its last chunk, or its last chunk cut off: refused
        let mut more = raw.clone();
        more.push(b'x');
        let mf = t.join("more.tar.sealed");
        fs::write(&mf, &more).unwrap();
        assert!(matches!(check_with(&mf, std::slice::from_ref(&m)), Err(Error::Refused(_))), "a byte after the end");
        let last = raw.len() - (raw.len() - seal::HEADER) % (seal::CHUNK + seal::PER_CHUNK);
        if last < raw.len() {
            fs::write(&mf, &raw[..last]).unwrap();
            assert!(matches!(check_with(&mf, std::slice::from_ref(&m)), Err(Error::Refused(_))), "the last chunk cut off");
        }
        // a byte changed deep in it: refused before anything is written
        let mut bad = raw.clone();
        let at = bad.len() / 2;
        bad[at] ^= 1;
        let badf = t.join("bad.tar.sealed");
        fs::write(&badf, &bad).unwrap();
        assert!(matches!(check_with(&badf, std::slice::from_ref(&m)), Err(Error::Refused(_))));
        // a new machine with only the paper: restored by the recovery key, its own backup first sealed
        // for its own key
        fs::write(root.join("srv/ไฟล์งาน/บัญชี.txt"), "เปลี่ยนแล้ว\n").unwrap();
        let m2 = Key::new(Kind::Machine, [8; 32]);
        let before_dest = t.join("before");
        let done = restore_with(&made.file, &root, &before_dest, 1_764_650_000, &[Key::recovery(&digits)], std::slice::from_ref(&m2)).unwrap();
        assert_eq!(fs::read_to_string(root.join("srv/ไฟล์งาน/บัญชี.txt")).unwrap(), "ยอดยกมา 1,000 บาท\n");
        assert!(done.before.file.to_string_lossy().ends_with("-pre-restore.tar.sealed"));
        assert!(check_with(&done.before.file, std::slice::from_ref(&m2)).is_ok());
        assert!(matches!(check_with(&done.before.file, std::slice::from_ref(&m)), Err(Error::NeedsKey(_))));
        // restoring a sealed backup with no key writes nothing and makes no backup first
        let empty = t.join("none");
        assert!(matches!(restore_with(&made.file, &root, &empty, 1, &[], std::slice::from_ref(&m2)), Err(Error::NeedsKey(_))));
        assert!(!empty.exists());
        let _ = fs::remove_dir_all(&t);
    }

    #[test]
    fn plain_backups_are_sealed_and_kept_seven_nights() {
        use seal::{Key, Kind};
        let t = temp("seal-plain");
        let root = t.join("root");
        machine(&root);
        let dest = t.join("dest");
        let m = Key::new(Kind::Machine, [7; 32]);
        // two plain backups from before, and one sealed
        let mut o = Options { root: root.clone(), sources: sources(), dest: dest.clone(), label: "-nightly".into(), now: 1_764_640_000, seal: vec![] };
        let p1 = backup(&o).unwrap().file;
        o.now += 86_400;
        let p2 = backup(&o).unwrap().file;
        let before = check(&p1).unwrap();
        o.now += 86_400;
        o.seal = vec![m.clone()];
        // the first sealed backup seals the plain ones beside it
        let r = backup(&o).unwrap();
        assert_eq!(r.sealed_old.len(), 2, "{:?}", r.seal_failed);
        assert!(r.seal_failed.is_empty());
        assert!(!p1.exists() && !p2.exists(), "the plain ones are gone");
        // a file named .tar that is not a backup's tar is left with its reason
        fs::write(dest.join("phai-backup-x-20261201-000000.tar"), b"PHAI-BACKUP-SEAL not really").unwrap();
        let (sealed, failed) = seal_plain(&dest, std::slice::from_ref(&m)).unwrap();
        assert!(sealed.is_empty());
        assert_eq!(failed.len(), 1);
        assert_eq!(check_with(&seal::sealed_name(&p1), std::slice::from_ref(&m)).unwrap(), before, "the same backup inside");
        fs::remove_file(dest.join("phai-backup-x-20261201-000000.tar")).unwrap();
        // prune counts sealed ones and plain ones alike
        for _ in 0..8 {
            o.now += 86_400;
            backup(&o).unwrap();
        }
        let gone = prune(&dest, "-nightly", NIGHTS).unwrap();
        assert_eq!(gone.len(), 4);
        assert_eq!(fs::read_dir(&dest).unwrap().count(), NIGHTS);
        assert_eq!(gone[0].file_name(), seal::sealed_name(&p1).file_name(), "the oldest went first");
        let _ = fs::remove_dir_all(&t);
    }

    /// An archive written by hand, to break one rule at a time.
    fn crafted(t: &Path, name: &str, members: &[(&str, Kind, &[u8], &str)], sources: &str, manifest: Option<String>) -> PathBuf {
        let mut w = Writer::new(Vec::new());
        w.member(&Header::new(INFO, Kind::File), format!("format = 1\nsources = {sources}\n").as_bytes()).unwrap();
        let mut listed = vec![];
        for (path, kind, data, link) in members {
            let mut h = Header::new(path.as_bytes(), *kind);
            h.link = link.as_bytes().to_vec();
            if *kind == Kind::File {
                w.member(&h, data).unwrap();
                listed.push(Listed { sha256: hex(&Sha256::digest(data)), size: data.len() as u64, path: path.to_string() });
            } else {
                w.header(&h).unwrap();
            }
        }
        w.member(&Header::new(MANIFEST, Kind::File), manifest.unwrap_or_else(|| manifest_text(&listed)).as_bytes()).unwrap();
        let p = t.join(name);
        fs::write(&p, w.finish().unwrap()).unwrap();
        p
    }

    #[test]
    fn strange_backups_are_refused_and_nothing_is_written() {
        let t = temp("refused");
        let root = t.join("root");
        fs::create_dir_all(root.join("etc")).unwrap();
        let ok = crafted(&t, "ok.tar", &[("etc/", Kind::Directory, b"", ""), ("etc/a", Kind::File, b"a", "")], "etc", None);
        assert!(check(&ok).is_ok());
        let cases: Vec<(PathBuf, &str)> = vec![
            (crafted(&t, "dotdot.tar", &[("etc/../root/.ssh/authorized_keys", Kind::File, b"key", "")], "etc", None), "..")
            ,(crafted(&t, "abs.tar", &[("/etc/shadow", Kind::File, b"x", "")], "etc", None), "relative")
            ,(crafted(&t, "outside.tar", &[("usr/bin/sh", Kind::File, b"x", "")], "etc", None), "outside")
            ,(crafted(&t, "control.tar", &[("etc/a\nb", Kind::File, b"x", "")], "etc", None), "strange name")
            ,(crafted(&t, "through-link.tar", &[("etc/l", Kind::Symlink, b"", "/root"), ("etc/l/.ssh", Kind::File, b"x", "")], "etc", None), "symbolic link")
            ,(crafted(&t, "twice.tar", &[("etc/a", Kind::File, b"1", ""), ("etc/a", Kind::File, b"2", "")], "etc", None), "twice")
            ,(crafted(&t, "device.tar", &[("etc/dev", Kind::Other(b'3'), b"", "")], "etc", None), "not a file")
            ,(crafted(&t, "manifest.tar", &[("etc/a", Kind::File, b"a", "")], "etc", Some(format!("{} 1 etc/a\nend 1 1\n", hex(&Sha256::digest(b"b"))))), "manifest")
        ];
        for (p, why) in &cases {
            let e = check(p).unwrap_err();
            assert!(matches!(e, Error::Refused(_)) && e.to_string().contains(why), "{}: {e}", p.display());
            let e = restore(p, &root, &t.join("pre"), 1).unwrap_err();
            assert!(matches!(e, Error::Refused(_)), "{e}");
        }
        // one bit of a file's data changed: its sha256 no longer matches
        let mut bytes = fs::read(&ok).unwrap();
        // info header, info data, etc/ header, etc/a header, then etc/a's data
        assert_eq!(bytes[2048], b'a');
        bytes[2048] = b'b';
        let flipped = t.join("flipped.tar");
        fs::write(&flipped, &bytes).unwrap();
        assert!(matches!(check(&flipped), Err(Error::Refused(_))));
        // cut short
        fs::write(t.join("cut.tar"), &fs::read(&ok).unwrap()[..1536]).unwrap();
        assert!(matches!(check(&t.join("cut.tar")), Err(Error::Refused(_))));
        // nothing was restored and no backup-before was made for any of them
        assert!(!root.join("etc/a").exists() && !root.join("root").exists() && !t.join("pre").exists());
        let _ = fs::remove_dir_all(&t);
    }

    #[test]
    fn a_failed_write_leaves_no_part_file() {
        let t = temp("part");
        let p = t.join("phai-backup-x.tar");
        let e = write_whole(&p, |w| {
            w.write_all(&[1; 1000])?;
            Err::<(), _>(io::Error::new(io::ErrorKind::StorageFull, "No space left on device"))
        })
        .unwrap_err();
        assert!(is_full(&e));
        assert_eq!(fs::read_dir(&t).unwrap().count(), 0, "neither the part nor the file");
        write_whole(&p, |w| w.write_all(b"whole")).unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"whole");
        assert_eq!(fs::read_dir(&t).unwrap().count(), 1);
        let _ = fs::remove_dir_all(&t);
    }

    #[test]
    fn only_the_last_nights_are_kept() {
        let t = temp("prune");
        let names = [
            "phai-backup-office-1-20261201-190000-nightly.tar",
            "phai-backup-office-1-20261202-190000-nightly.tar",
            "phai-backup-office-1-20261203-190000-nightly.tar",
            "phai-backup-office-1-20261203-190000-nightly-2.tar",
            "phai-backup-zz-20261130-190000-nightly.tar",
            "phai-backup-office-1-20261101-120000-pre-update.tar",
            "phai-backup-office-1-20261101-120000.tar",
        ];
        for n in names {
            fs::write(t.join(n), b"x").unwrap();
        }
        let gone = prune(&t, "-nightly", 3).unwrap();
        let gone: Vec<String> = gone.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(gone, ["phai-backup-zz-20261130-190000-nightly.tar", "phai-backup-office-1-20261201-190000-nightly.tar"], "the oldest by time, whatever the host");
        assert!(t.join(names[5]).exists() && t.join(names[6]).exists(), "other backups are never removed");
        assert_eq!(prune(&t, "-nightly", 3).unwrap().len(), 0);
        let _ = fs::remove_dir_all(&t);
    }
}
