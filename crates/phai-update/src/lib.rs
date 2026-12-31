//! Phai's signed updates (docs/update-format.md): [`make`] writes one on the build computer;
//! [`read`] checks one completely (the signature over every byte of the file first, then every
//! file's size and SHA-256, nothing missing or extra) before anything is written; [`apply`] stages the files, writes a journal, then puts each
//! in place with `rename`; [`resume`] finishes an update a power cut stopped.

// a reader of text and bytes: no unsafe (docs/blueprint.md 2.8 rule 6)
#![forbid(unsafe_code)]

pub mod firewall;
pub mod kernel;
pub mod releases;
#[cfg(unix)]
pub mod service;
pub mod web;

use phai_crypto::{ed25519, hex, Sha256};
use std::cmp::Ordering;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Unpacked, an update may be at most this big (docs/update-format.md 4).
pub const MAX_UNPACKED: usize = 512 << 20;
/// The update file itself may be at most this big (it is read whole, to check its signature first).
pub const MAX_FILE: u64 = 512 << 20;
pub const KEYS_DIR: &str = "/etc/phai/update-keys";
pub const STATE_DIR: &str = "/var/lib/phai/update";
/// The end of every update file: this, the signing key (32 bytes), the signature (64 bytes).
pub const MAGIC: &[u8; 8] = b"PHAISIG1";
const TRAILER: usize = 8 + 32 + 64;

/// Why an update was refused or stopped. English, for the console and the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Not a gzip of a ustar archive, or cut short.
    Format(String),
    /// The manifest breaks docs/update-format.md 2.
    Manifest(String),
    /// No trusted key signed it, or the signature does not match.
    Signature(String),
    /// A file's size or SHA-256, a missing or extra member.
    Contents(String),
    /// For another product, not newer, or the machine is too old for it.
    Version(String),
    /// Writing to the disk.
    Io(String),
    /// The backup before it failed: nothing was changed.
    Backup(String),
    /// Another update is being installed.
    Busy,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Format(m) => write!(f, "not an update file: {m}"),
            Error::Manifest(m) => write!(f, "bad manifest: {m}"),
            Error::Signature(m) => write!(f, "signature refused: {m}"),
            Error::Contents(m) => write!(f, "contents refused: {m}"),
            Error::Version(m) => write!(f, "version refused: {m}"),
            Error::Io(m) => write!(f, "{m}"),
            Error::Backup(m) => write!(f, "the backup before updating failed, nothing changed: {m}"),
            Error::Busy => write!(f, "busy: another update is being installed"),
        }
    }
}

fn io(path: &Path) -> impl Fn(std::io::Error) -> Error + '_ {
    move |e| Error::Io(format!("{}: {e}", path.display()))
}

/// One file the manifest lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub mode: u32,
    pub size: u64,
    pub sha256: [u8; 32],
    /// Below `/`, no leading `/`.
    pub path: String,
}

/// What is new in a version, for the people who use it: (language, a line), in the order they are read. A line is
/// `title | detail`, the detail when there is one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct News(pub Vec<(String, String)>);

impl News {
    /// `th WORDS` as a manifest's `news` says it; also how a news file for `phai-update make` is written, a line each.
    pub fn line(v: &str) -> Option<(String, String)> {
        let (l, w) = v.trim().split_once(' ')?;
        Some((l.to_string(), w.trim().to_string()))
    }

    /// At most 60 lines of 300 letters, a language of two or three letters, no control characters.
    fn check(&self) -> Result<(), Error> {
        let good = |(l, w): &(String, String)| (2..=3).contains(&l.len()) && l.bytes().all(|b| b.is_ascii_lowercase()) && !w.is_empty() && w.chars().count() <= 300 && !w.chars().any(char::is_control);
        if self.0.len() > 60 || !self.0.iter().all(good) {
            return Err(Error::Manifest("news is `LANG WORDS`, at most 60 lines of 300 letters".into()));
        }
        Ok(())
    }

    /// The lines in `lang`, as (title, detail); English, then whatever there is, when it has none.
    pub fn of(&self, lang: &str) -> Vec<(&str, &str)> {
        let l = [lang, "en"].into_iter().find(|l| self.0.iter().any(|n| n.0 == *l)).or_else(|| self.0.first().map(|n| n.0.as_str())).unwrap_or(lang);
        self.0.iter().filter(|n| n.0 == l).map(|n| n.1.split_once('|').map_or((n.1.trim(), ""), |(a, b)| (a.trim(), b.trim()))).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub product: String,
    pub version: String,
    pub from: Option<String>,
    pub made: String,
    pub news: News,
    pub files: Vec<Entry>,
}

fn unhex<const N: usize>(s: &str) -> Option<[u8; N]> {
    if s.len() != N * 2 || !s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) {
        return None;
    }
    let mut out = [0u8; N];
    for i in 0..N {
        out[i] = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

fn good_version(v: &str) -> bool {
    !v.is_empty() && v.split('.').all(|p| !p.is_empty() && p.len() <= 9 && p.bytes().all(|b| b.is_ascii_digit()))
}

/// Versions compared number by number (`0.1.10` > `0.1.9`); a missing part counts as 0.
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    let pa: Vec<u64> = a.split('.').map(|p| p.parse().unwrap_or(0)).collect();
    let pb: Vec<u64> = b.split('.').map(|p| p.parse().unwrap_or(0)).collect();
    for i in 0..pa.len().max(pb.len()) {
        match pa.get(i).unwrap_or(&0).cmp(pb.get(i).unwrap_or(&0)) {
            Ordering::Equal => continue,
            o => return o,
        }
    }
    Ordering::Equal
}

impl Manifest {
    pub fn to_text(&self) -> String {
        let mut s = format!("format = 1\nproduct = {}\nversion = {}\n", self.product, self.version);
        if let Some(f) = &self.from {
            s += &format!("from = {f}\n");
        }
        s += &format!("made = {}\n", self.made);
        for (l, w) in &self.news.0 {
            s += &format!("news = {l} {w}\n");
        }
        for e in &self.files {
            s += &format!("file = {:o} {} {} {}\n", e.mode, e.size, hex(&e.sha256), e.path);
        }
        s
    }

    pub fn parse(text: &str) -> Result<Manifest, Error> {
        let bad = |n: usize, m: &str| Error::Manifest(format!("line {n}: {m}"));
        let (mut format, mut product, mut version, mut from, mut made) = (None, None, None, None, None);
        let mut files: Vec<Entry> = Vec::new();
        let mut news = News::default();
        for (i, line) in text.lines().enumerate() {
            let n = i + 1;
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (k, v) = line.split_once('=').ok_or_else(|| bad(n, "not key = value"))?;
            let (k, v) = (k.trim(), v.trim());
            let once = |slot: &mut Option<String>| -> Result<(), Error> {
                if slot.replace(v.to_string()).is_some() {
                    return Err(bad(n, &format!("{k} given twice")));
                }
                Ok(())
            };
            match k {
                "format" => once(&mut format)?,
                "product" => once(&mut product)?,
                "version" => once(&mut version)?,
                "from" => once(&mut from)?,
                "made" => once(&mut made)?,
                "news" => news.0.push(News::line(v).ok_or_else(|| bad(n, "news = LANG WORDS"))?),
                "file" => {
                    let mut p = v.splitn(4, ' ');
                    let (Some(mode), Some(size), Some(sha), Some(path)) = (p.next(), p.next(), p.next(), p.next()) else {
                        return Err(bad(n, "file = MODE SIZE SHA256 PATH"));
                    };
                    let mode = u32::from_str_radix(mode, 8).ok().filter(|m| *m <= 0o7777).ok_or_else(|| bad(n, "a mode that is not octal"))?;
                    let size = size.parse().map_err(|_| bad(n, "a size that is not a number"))?;
                    let sha256 = unhex::<32>(sha).ok_or_else(|| bad(n, "a SHA-256 that is not 64 hex digits"))?;
                    if let Some(why) = phai_backup::name_problem(path.as_bytes()) {
                        return Err(bad(n, &format!("the path {path:?}: {why}")));
                    }
                    if files.iter().any(|e| e.path == path) {
                        return Err(bad(n, &format!("{path} listed twice")));
                    }
                    files.push(Entry { mode, size, sha256, path: path.to_string() });
                }
                other => return Err(bad(n, &format!("no key {other:?}"))),
            }
        }
        if format.as_deref() != Some("1") {
            return Err(Error::Manifest("format is not 1".into()));
        }
        let version = version.filter(|v| good_version(v)).ok_or_else(|| Error::Manifest("no good version".into()))?;
        if from.as_deref().is_some_and(|f| !good_version(f)) {
            return Err(Error::Manifest("from is not a version".into()));
        }
        let product = product.filter(|p| p == "server" || p == "desktop").ok_or_else(|| Error::Manifest("product is not server or desktop".into()))?;
        if files.is_empty() {
            return Err(Error::Manifest("no files".into()));
        }
        news.check()?;
        Ok(Manifest { product, version, from, made: made.unwrap_or_default(), news, files })
    }
}

/// A checked update: its manifest, the key that signed it, and every file's bytes.
#[derive(Debug, Clone)]
pub struct Update {
    pub manifest: Manifest,
    pub key: [u8; 32],
    pub files: Vec<(Entry, Vec<u8>)>,
}

/// `body` with Phai's signature at its end: [`MAGIC`], the key, the signature over all before it.
fn seal(seed: &[u8; 32], mut body: Vec<u8>) -> Vec<u8> {
    let sig = ed25519::sign(seed, &body);
    body.extend_from_slice(MAGIC);
    body.extend_from_slice(&ed25519::public_key(seed));
    body.extend_from_slice(&sig);
    body
}

/// Whether `file` ends as a signed one does (nothing of it checked).
fn sealed(file: &[u8]) -> bool {
    file.len() >= TRAILER && &file[file.len() - TRAILER..file.len() - 96] == MAGIC
}

/// What [`seal`] signed and its key, when the key is trusted and the signature is over these very bytes.
fn unseal<'a>(file: &'a [u8], trusted: &[[u8; 32]]) -> Result<(&'a [u8], [u8; 32]), Error> {
    if !sealed(file) {
        return Err(Error::Format("no PHAISIG1 signature at the end".into()));
    }
    let body = &file[..file.len() - TRAILER];
    let key: [u8; 32] = file[file.len() - 96..file.len() - 64].try_into().unwrap_or([0; 32]);
    let sig: [u8; 64] = file[file.len() - 64..].try_into().unwrap_or([0; 64]);
    if !trusted.contains(&key) {
        return Err(Error::Signature(format!("key {} is not trusted here", &hex(&key)[..16])));
    }
    if !ed25519::verify(&key, body, &sig) {
        return Err(Error::Signature("it does not match the file".into()));
    }
    Ok((body, key))
}

/// The keys every phai-init has read since the first CD. A phai-init refuses a service file with a
/// bare key it does not know, and does not start that service.
const FIRST_KEYS: [&str; 9] = ["run", "before", "env", "wait", "once", "log", "user", "ready", "after"];

/// Service files that the phai-init of the machine could refuse are not carried. The machine may
/// start once with its files half old and half new (a power cut while they are renamed), so for
/// the firewall it is not enough that phai-init comes along: its file holds first keys only (what
/// is newer goes after "#:", docs/services.md 2). Another service's needs phai-init in the update.
fn services_fit(files: &[(&str, &[u8])]) -> Result<(), Error> {
    let init = files.iter().any(|(p, _)| *p == "usr/local/bin/phai-init");
    for (path, data) in files {
        // the ports the machine's own people opened and closed: a file carried would take its place
        if *path == "etc/phai/firewall.conf" {
            return Err(Error::Contents(format!("{path}: the machine's own ports, no update writes over them")));
        }
        let Some(name) = path.strip_prefix("etc/phai/services/") else { continue };
        let text = String::from_utf8_lossy(data);
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let key = line.split('=').next().unwrap_or("").trim();
            if !FIRST_KEYS.contains(&key) && (name == "phai-fw" || !init) {
                return Err(Error::Contents(format!("{path}: an older phai-init does not know \"{key}\" and would not start {name}")));
            }
        }
    }
    Ok(())
}

/// Makes an update file signed by the secret `seed` (docs/update-format.md 5).
pub fn make(seed: &[u8; 32], product: &str, version: &str, from: Option<&str>, made: &str, files: &[(String, u32, Vec<u8>)]) -> Result<Vec<u8>, Error> {
    make_with(seed, product, version, from, made, News::default(), files)
}

/// [`make`] with what is new in it.
pub fn make_with(seed: &[u8; 32], product: &str, version: &str, from: Option<&str>, made: &str, news: News, files: &[(String, u32, Vec<u8>)]) -> Result<Vec<u8>, Error> {
    let manifest = Manifest {
        product: product.into(),
        version: version.into(),
        from: from.map(str::to_string),
        made: made.into(),
        news,
        files: files.iter().map(|(p, m, d)| Entry { mode: *m, size: d.len() as u64, sha256: Sha256::digest(d), path: p.clone() }).collect(),
    };
    let text = manifest.to_text();
    Manifest::parse(&text)?; // the same rules as reading
    services_fit(&files.iter().map(|(p, _, d)| (p.as_str(), d.as_slice())).collect::<Vec<_>>())?;
    let mut tar = phai_tar::Writer::new(Vec::new());
    let member = |w: &mut phai_tar::Writer<Vec<u8>>, path: &str, mode: u32, data: &[u8]| -> Result<(), Error> {
        let mut h = phai_tar::Header::new(path.as_bytes().to_vec(), phai_tar::Kind::File);
        h.mode = mode;
        h.size = data.len() as u64;
        h.uname = b"root".to_vec();
        h.gname = b"root".to_vec();
        w.member(&h, data).map_err(|e| Error::Format(e.to_string()))
    };
    member(&mut tar, "phai-update/manifest", 0o644, text.as_bytes())?;
    for (p, m, d) in files {
        member(&mut tar, &format!("files/{p}"), *m, d)?;
    }
    let raw = tar.finish().map_err(|e| Error::Format(e.to_string()))?;
    Ok(seal(seed, phai_gzip::gzip(&raw)))
}

/// Checks an update file completely: a trusted signature over all its bytes (before anything is
/// unpacked), then gzip, ustar, the manifest and every file. Nothing is written.
pub fn read(file: &[u8], trusted: &[[u8; 32]]) -> Result<Update, Error> {
    let (body, key) = unseal(file, trusted)?;
    if body.len() < 10 || body[..10] != [0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3] {
        return Err(Error::Format("not the gzip header of docs/update-format.md".into()));
    }
    let raw = phai_gzip::gunzip(body, MAX_UNPACKED).map_err(|e| Error::Format(e.to_string()))?;
    let mut r = phai_tar::Reader::new(&raw[..]);
    let mut members: Vec<(String, Vec<u8>)> = Vec::new();
    while let Some(h) = r.next_header().map_err(|e| Error::Format(e.to_string()))? {
        if h.kind != phai_tar::Kind::File {
            return Err(Error::Contents(format!("{} is not a plain file", String::from_utf8_lossy(&h.path))));
        }
        let mut data = Vec::with_capacity(h.size as usize);
        (&mut r).read_to_end(&mut data).map_err(|e| Error::Format(e.to_string()))?;
        members.push((String::from_utf8_lossy(&h.path).into_owned(), data));
    }
    let mut it = members.into_iter();
    let Some((m_name, m_bytes)) = it.next() else { return Err(Error::Format("no manifest".into())) };
    if m_name != "phai-update/manifest" {
        return Err(Error::Format("the manifest must come first".into()));
    }
    let text = String::from_utf8(m_bytes).map_err(|_| Error::Manifest("not UTF-8".into()))?;
    let manifest = Manifest::parse(&text)?;
    let mut files = Vec::new();
    let mut rest: Vec<(String, Vec<u8>)> = it.collect();
    for e in &manifest.files {
        let i = rest.iter().position(|(n, _)| n.strip_prefix("files/") == Some(e.path.as_str())).ok_or_else(|| Error::Contents(format!("{} is missing", e.path)))?;
        let (_, data) = rest.remove(i);
        if data.len() as u64 != e.size {
            return Err(Error::Contents(format!("{}: {} bytes, the manifest says {}", e.path, data.len(), e.size)));
        }
        if Sha256::digest(&data) != e.sha256 {
            return Err(Error::Contents(format!("{}: SHA-256 differs from the manifest", e.path)));
        }
        files.push((e.clone(), data));
    }
    if let Some((n, _)) = rest.first() {
        return Err(Error::Contents(format!("{n} is not in the manifest")));
    }
    services_fit(&files.iter().map(|(e, d)| (e.path.as_str(), d.as_slice())).collect::<Vec<_>>())?;
    Ok(Update { manifest, key, files })
}

/// What this machine is: its product (`server` or `desktop`) and version.
pub fn machine() -> (String, String) {
    let release = std::fs::read_to_string("/etc/phai-release").ok();
    let os = phai_sys::parse_release(release.as_deref(), &std::fs::read_to_string("/etc/os-release").unwrap_or_default());
    (phai_sys::edition(release.as_deref()).to_string(), os.version)
}

/// What [`install`] does next, said before it does it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Doing {
    Checking,
    BackingUp,
    Applying,
}

/// An update file checked completely against this machine's keys, product and version, and the version it has now.
pub fn for_this_machine(data: &[u8]) -> Result<(Update, String), Error> {
    let u = read(data, &trusted_keys(Path::new(KEYS_DIR)))?;
    let (product, now) = machine();
    check_versions(&u, &product, &now)?;
    Ok((u, now))
}

/// docs/update-format.md 4, whole, on this machine as root: checked, backed up, applied. One at a time, whoever
/// asks (phaid's `update`, or [`service`]). The backup's report comes back with it.
pub fn install(data: &[u8], said: &dyn Fn(Doing)) -> Result<(Update, String, phai_backup::Report), Error> {
    let state = Path::new(STATE_DIR);
    std::fs::create_dir_all(state).map_err(io(state))?;
    let lock = state.join("lock");
    let held = std::fs::File::create(&lock).map_err(io(&lock))?;
    held.try_lock().map_err(|_| Error::Busy)?;
    said(Doing::Checking);
    let (u, now) = for_this_machine(data)?;
    said(Doing::BackingUp);
    let mut o = phai_backup::Options::machine(phai_backup::DEFAULT_DEST).map_err(|e| Error::Backup(e.to_string()))?;
    o.label = "-pre-update".into();
    let before = phai_backup::backup(&o).map_err(|e| Error::Backup(e.to_string()))?;
    said(Doing::Applying);
    apply(&u, Path::new("/"), state, None)?;
    firewall::renew(state);
    // The programs are in place whatever comes of the kernel: the one that runs goes on with them.
    #[cfg(unix)]
    match kernel::take_waiting(state) {
        Ok(Some(p)) => eprintln!("phai-update: the new kernel ({}) is tried at the next start", p.letter() as char),
        Ok(None) => {}
        Err(e) => eprintln!("phai-update: the new kernel is not put in: {e}"),
    }
    Ok((u, now, before))
}

/// Whether `u` may go onto a machine of `product` at `current` (docs/update-format.md 2).
pub fn check_versions(u: &Update, product: &str, current: &str) -> Result<(), Error> {
    if u.manifest.product != product {
        return Err(Error::Version(format!("an update for {}, this is {product}", u.manifest.product)));
    }
    if compare_versions(&u.manifest.version, current) != Ordering::Greater {
        return Err(Error::Version(format!("{} is not newer than {current}", u.manifest.version)));
    }
    if let Some(f) = &u.manifest.from {
        if compare_versions(current, f) == Ordering::Less {
            return Err(Error::Version(format!("it starts from {f}; this machine has {current}")));
        }
    }
    Ok(())
}

/// The keys in a folder of `.pub` files, one hex key each.
pub fn trusted_keys(dir: &Path) -> Vec<[u8; 32]> {
    let mut keys = Vec::new();
    if let Ok(d) = std::fs::read_dir(dir) {
        for e in d.flatten() {
            if e.path().extension().is_some_and(|x| x == "pub") {
                if let Some(k) = std::fs::read_to_string(e.path()).ok().and_then(|t| unhex::<32>(t.trim())) {
                    keys.push(k);
                }
            }
        }
    }
    keys
}

fn sync_dir(dir: &Path) {
    if let Ok(f) = std::fs::File::open(dir) {
        let _ = f.sync_all();
    }
}

fn write_synced(path: &Path, data: &[u8], mode: u32) -> Result<(), Error> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(io(d))?;
    }
    let mut f = std::fs::File::create(path).map_err(io(path))?;
    f.write_all(data).map_err(io(path))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        f.set_permissions(std::fs::Permissions::from_mode(mode)).map_err(io(path))?;
    }
    let _ = mode;
    f.sync_all().map_err(io(path))
}

/// Steps 3 to 6 of docs/update-format.md 4, into the machine at `root` with the journal in
/// `state`. `stop_after` (tests only) stops after that many renames, as a power cut would.
pub fn apply(u: &Update, root: &Path, state: &Path, stop_after: Option<usize>) -> Result<(), Error> {
    let staged = state.join("staged");
    let _ = std::fs::remove_dir_all(&staged);
    for (e, data) in &u.files {
        write_synced(&staged.join(&e.path), data, e.mode)?;
    }
    sync_dir(&staged);
    write_synced(&state.join("state"), format!("applying {}\n", u.manifest.version).as_bytes(), 0o644)?;
    sync_dir(state);
    finish(root, state, stop_after)
}

/// Step 5 and 6: every staged file still waiting renamed into place, then the journal says done.
fn finish(root: &Path, state: &Path, stop_after: Option<usize>) -> Result<(), Error> {
    let staged = state.join("staged");
    let mut waiting = Vec::new();
    fn walk(dir: &Path, base: &Path, out: &mut Vec<PathBuf>) {
        if let Ok(d) = std::fs::read_dir(dir) {
            for e in d.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, base, out);
                } else if let Ok(rel) = p.strip_prefix(base) {
                    out.push(rel.to_path_buf());
                }
            }
        }
    }
    walk(&staged, &staged, &mut waiting);
    waiting.sort();
    for (n, rel) in waiting.iter().enumerate() {
        if stop_after == Some(n) {
            return Ok(());
        }
        let from = staged.join(rel);
        // the kernel is not renamed into a place: it waits here, whole, and is put on the boot partition after (kernel.rs)
        let to = if rel == Path::new(kernel::IN_UPDATE) { state.join(kernel::WAITING) } else { root.join(rel) };
        if let Some(d) = to.parent() {
            std::fs::create_dir_all(d).map_err(io(d))?;
        }
        if std::fs::rename(&from, &to).is_err() {
            // another file system: copy beside the target, then rename there
            let tmp = to.with_extension("phai-new");
            std::fs::copy(&from, &tmp).map_err(io(&tmp))?;
            if let Ok(f) = std::fs::File::open(&tmp) {
                let _ = f.sync_all();
            }
            std::fs::rename(&tmp, &to).map_err(io(&to))?;
            let _ = std::fs::remove_file(&from);
        }
        if let Some(d) = to.parent() {
            sync_dir(d);
        }
    }
    let version = std::fs::read_to_string(state.join("state")).unwrap_or_default().trim().trim_start_matches("applying ").to_string();
    write_synced(&state.join("state"), format!("done {version}\n").as_bytes(), 0o644)?;
    sync_dir(state);
    let _ = std::fs::remove_dir_all(&staged);
    Ok(())
}

/// When the journal says an update was being applied, finishes it; the version it finished.
pub fn resume(root: &Path, state: &Path) -> Result<Option<String>, Error> {
    let s = std::fs::read_to_string(state.join("state")).unwrap_or_default();
    match s.trim().strip_prefix("applying ") {
        Some(v) => {
            let v = v.to_string();
            finish(root, state, None)?;
            Ok(Some(v))
        }
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests;
