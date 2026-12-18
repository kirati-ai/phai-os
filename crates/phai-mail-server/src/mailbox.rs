//! A person's folders as IMAP sees them (docs/mail.md ม2): INBOX is the Maildir at the box's
//! root, other folders are Maildir++ folders `.A.B` beside it (`A/B` in IMAP; `.` and `%` in a
//! name kept as `%2E`, `%25`). Each folder keeps `phai-uidlist` (UIDVALIDITY, UIDNEXT, then
//! `uid name` per message) and `phai-keywords` (up to 26 keywords, letters a-z in file names);
//! flags are the Maildir letters after `:2,` (D draft, F flagged, R answered, S seen, T deleted).
//!
//! Everything here is done under the person's lock (the caller's): one phai-mail-server process serves
//! every connection, so the lock is a Mutex per person ([`Locks`]). SMTP only adds to `new/`,
//! which [`Folder::sync`] moves into `cur/`. Nothing is quadratic: a folder is a list sorted by
//! UID, found by binary search; names by a HashMap while syncing.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

pub const UIDLIST: &str = "phai-uidlist";
pub const KEYWORDS: &str = "phai-keywords";
pub const SUBSCRIPTIONS: &str = "phai-subscriptions";
pub const MAX_FOLDERS: usize = 1000;
pub const MAX_DEPTH: usize = 16;
pub const MAX_NAME: usize = 255;
pub const MAX_KEYWORDS: usize = 26;

/// The folders every person has (RFC 6154's special uses).
pub const DEFAULTS: [(&str, &str); 5] = [("Sent", "\\Sent"), ("Drafts", "\\Drafts"), ("Trash", "\\Trash"), ("Junk", "\\Junk"), ("Archive", "\\Archive")];

/// Between a Maildir file's name and its flags: `:2,` (Windows' names cannot hold ':', so the
/// tests there use `;2,`, as Maildir tools on Windows do).
#[cfg(unix)]
pub const INFO: &str = ":2,";
#[cfg(not(unix))]
pub const INFO: &str = ";2,";

pub const DRAFT: u8 = 1;
pub const FLAGGED: u8 = 2;
pub const ANSWERED: u8 = 4;
pub const SEEN: u8 = 8;
pub const DELETED: u8 = 16;
const LETTERS: [(u8, char); 5] = [(DRAFT, 'D'), (FLAGGED, 'F'), (ANSWERED, 'R'), (SEEN, 'S'), (DELETED, 'T')];
pub const SYSTEM: [(u8, &str); 5] = [(ANSWERED, "\\Answered"), (FLAGGED, "\\Flagged"), (DELETED, "\\Deleted"), (SEEN, "\\Seen"), (DRAFT, "\\Draft")];

/// One lock per person, for every connection of theirs and their deliveries' moves.
#[derive(Default)]
pub struct Locks(Mutex<HashMap<String, Arc<Mutex<()>>>>);

impl Locks {
    pub fn of(&self, login: &str) -> Arc<Mutex<()>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).entry(login.to_string()).or_default().clone()
    }
}

// ------------------------------------------------------------------ folder names

fn check_name(name: &str) -> Result<Vec<String>, String> {
    if name.is_empty() || name.len() > MAX_NAME {
        return Err("a folder's name is 1-255 bytes".into());
    }
    let segs: Vec<&str> = name.split('/').collect();
    if segs.len() > MAX_DEPTH {
        return Err(format!("at most {MAX_DEPTH} levels of folders"));
    }
    if segs.iter().any(|s| s.is_empty() || s.chars().any(|c| c.is_control() || c == '*' || c == '%')) {
        return Err("a folder's name has no empty part, control characters, '*' or '%'".into());
    }
    Ok(segs.into_iter().map(str::to_string).collect())
}

/// IMAP's `INBOX` in any case is INBOX (RFC 9051 5.1).
pub fn canonical(name: &str) -> String {
    if name.eq_ignore_ascii_case("INBOX") {
        "INBOX".into()
    } else if name.len() > 6 && name.as_bytes()[..6].eq_ignore_ascii_case(b"INBOX/") {
        format!("INBOX/{}", &name[6..])
    } else {
        name.to_string()
    }
}

/// The folder's directory under the person's root.
pub fn dir_of(root: &Path, name: &str) -> Result<PathBuf, String> {
    let name = canonical(name);
    if name == "INBOX" {
        return Ok(root.to_path_buf());
    }
    let segs = check_name(&name)?;
    let enc: Vec<String> = segs.iter().map(|s| s.replace('%', "%25").replace('.', "%2E")).collect();
    Ok(root.join(format!(".{}", enc.join("."))))
}

fn name_of_dir(d: &str) -> Option<String> {
    let rest = d.strip_prefix('.')?;
    if rest.is_empty() || rest.starts_with('.') {
        return None;
    }
    let segs: Vec<String> = rest.split('.').map(|s| s.replace("%2E", ".").replace("%2e", ".").replace("%25", "%")).collect();
    Some(segs.join("/"))
}

/// Every folder of the person, INBOX first, then by name.
pub fn folders(root: &Path) -> Vec<String> {
    let mut out: Vec<String> = fs::read_dir(root).map(|rd| rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).filter_map(|e| name_of_dir(&e.file_name().to_string_lossy())).collect()).unwrap_or_default();
    out.sort();
    out.truncate(MAX_FOLDERS);
    out.insert(0, "INBOX".into());
    out
}

pub fn special_use(name: &str) -> Option<&'static str> {
    DEFAULTS.iter().find(|(n, _)| *n == name).map(|(_, u)| *u)
}

fn private_dir(p: &Path) -> io::Result<()> {
    match fs::create_dir(p) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Ok(()),
        Err(e) => return Err(e),
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(p, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn make_maildir(d: &Path) -> io::Result<()> {
    private_dir(d)?;
    for s in ["tmp", "new", "cur"] {
        private_dir(&d.join(s))?;
    }
    Ok(())
}

/// The person's root and default folders, made when missing; the defaults subscribed the first time.
pub fn prepare(root: &Path) -> io::Result<()> {
    make_maildir(root)?;
    let first = !root.join(SUBSCRIPTIONS).exists();
    for (n, _) in DEFAULTS {
        make_maildir(&dir_of(root, n).map_err(io::Error::other)?)?;
    }
    if first {
        let mut subs = vec!["INBOX".to_string()];
        subs.extend(DEFAULTS.iter().map(|(n, _)| n.to_string()));
        put(&root.join(SUBSCRIPTIONS), &(subs.join("\n") + "\n"))?;
    }
    Ok(())
}

pub fn create(root: &Path, name: &str) -> Result<(), String> {
    let name = canonical(name.trim_end_matches('/'));
    if name == "INBOX" {
        return Err("[ALREADYEXISTS] INBOX is there".into());
    }
    let d = dir_of(root, &name)?;
    if d.exists() {
        return Err("[ALREADYEXISTS] the folder is there".into());
    }
    if folders(root).len() > MAX_FOLDERS {
        return Err(format!("[LIMIT] at most {MAX_FOLDERS} folders"));
    }
    // the folders above it too (RFC 9051 6.3.4)
    let segs: Vec<&str> = name.split('/').collect();
    for i in 1..segs.len() {
        let up = segs[..i].join("/");
        if canonical(&up) != "INBOX" {
            make_maildir(&dir_of(root, &up)?).map_err(|e| e.to_string())?;
        }
    }
    make_maildir(&d).map_err(|e| e.to_string())
}

pub fn has_children(name: &str, all: &[String]) -> bool {
    let p = format!("{}/", canonical(name));
    all.iter().any(|f| f.starts_with(&p))
}

pub fn delete(root: &Path, name: &str) -> Result<(), String> {
    let name = canonical(name);
    if name == "INBOX" {
        return Err("[CANNOT] INBOX cannot be deleted".into());
    }
    let d = dir_of(root, &name)?;
    if !d.is_dir() {
        return Err("[NONEXISTENT] no such folder".into());
    }
    if has_children(&name, &folders(root)) {
        return Err("[INUSE] the folder has folders inside; delete those first".into());
    }
    // out of sight at once, then removed
    let gone = root.join(format!("..gone-{}", unique()));
    fs::rename(&d, &gone).map_err(|e| e.to_string())?;
    let _ = fs::remove_dir_all(&gone);
    unsubscribe(root, &name).ok();
    Ok(())
}

pub fn rename(root: &Path, from: &str, to: &str, host: &str) -> Result<(), String> {
    let (from, to) = (canonical(from), canonical(to.trim_end_matches('/')));
    let dt = dir_of(root, &to)?;
    if to == "INBOX" || dt.exists() {
        return Err("[ALREADYEXISTS] the new name is taken".into());
    }
    if from == "INBOX" {
        // INBOX's messages move into a new folder; INBOX stays, empty (RFC 9051 6.3.6)
        create(root, &to)?;
        let mut src = Folder::open(root).map_err(|e| e.to_string())?;
        let mut dst = Folder::open(&dt).map_err(|e| e.to_string())?;
        let uids: Vec<u32> = src.msgs.iter().map(|m| m.uid).collect();
        for u in &uids {
            if let Some(m) = src.get(*u).cloned() {
                dst.take(&src, &m, host).map_err(|e| e.to_string())?;
            }
        }
        src.remove(&uids).map_err(|e| e.to_string())?;
        return Ok(());
    }
    let df = dir_of(root, &from)?;
    if !df.is_dir() {
        return Err("[NONEXISTENT] no such folder".into());
    }
    if to.starts_with(&format!("{from}/")) {
        return Err("[CANNOT] a folder cannot go inside itself".into());
    }
    let all = folders(root);
    let segs: Vec<&str> = to.split('/').collect();
    for i in 1..segs.len() {
        let up = segs[..i].join("/");
        if canonical(&up) != "INBOX" {
            make_maildir(&dir_of(root, &up)?).map_err(|e| e.to_string())?;
        }
    }
    fs::rename(&df, &dt).map_err(|e| e.to_string())?;
    // its children move with it
    let p = format!("{from}/");
    for f in all.iter().filter(|f| f.starts_with(&p)) {
        let new = format!("{to}/{}", &f[p.len()..]);
        fs::rename(dir_of(root, f)?, dir_of(root, &new)?).map_err(|e| e.to_string())?;
    }
    let subs = subscriptions(root);
    if subs.iter().any(|s| *s == from || s.starts_with(&p)) {
        let moved: Vec<String> = subs.into_iter().map(|s| if s == from { to.clone() } else if let Some(r) = s.strip_prefix(&p) { format!("{to}/{r}") } else { s }).collect();
        put(&root.join(SUBSCRIPTIONS), &(moved.join("\n") + "\n")).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn subscriptions(root: &Path) -> Vec<String> {
    fs::read_to_string(root.join(SUBSCRIPTIONS)).unwrap_or_default().lines().filter(|l| !l.is_empty()).map(str::to_string).take(MAX_FOLDERS * 2).collect()
}

pub fn subscribe(root: &Path, name: &str) -> io::Result<()> {
    let name = canonical(name);
    let mut s = subscriptions(root);
    if !s.contains(&name) {
        s.push(name);
        s.truncate(MAX_FOLDERS * 2);
        put(&root.join(SUBSCRIPTIONS), &(s.join("\n") + "\n"))?;
    }
    Ok(())
}

pub fn unsubscribe(root: &Path, name: &str) -> io::Result<()> {
    let name = canonical(name);
    let s: Vec<String> = subscriptions(root).into_iter().filter(|x| *x != name).collect();
    put(&root.join(SUBSCRIPTIONS), &(s.join("\n") + "\n"))
}

/// A file written whole and renamed into place.
fn put(path: &Path, text: &str) -> io::Result<()> {
    let tmp = path.with_extension("new");
    let r = fs::write(&tmp, text).and_then(|_| fs::rename(&tmp, path));
    if r.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    r
}

static SEQ: AtomicU64 = AtomicU64::new(0);

fn unique() -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    format!("{}.M{}P{}Q{}", now.as_secs(), now.subsec_micros(), std::process::id(), SEQ.fetch_add(1, Ordering::SeqCst))
}

// ------------------------------------------------------------------ a folder

#[derive(Debug, Clone, PartialEq)]
pub struct Msg {
    pub uid: u32,
    /// The file's name before `:2,`.
    pub base: String,
    pub flags: u8,
    /// Keywords as bits (bit i: the folder's keyword i).
    pub kw: u32,
    /// Letters after `:2,` that are neither (kept as they were).
    pub other: String,
    pub size: u64,
}

impl Msg {
    pub fn file(&self) -> String {
        let mut l: Vec<char> = LETTERS.iter().filter(|(b, _)| self.flags & b != 0).map(|(_, c)| *c).collect();
        l.extend((0..MAX_KEYWORDS).filter(|i| self.kw & (1 << i) != 0).map(|i| (b'a' + i as u8) as char));
        l.extend(self.other.chars());
        l.sort();
        l.dedup();
        format!("{}{INFO}{}", self.base, l.into_iter().collect::<String>())
    }
}

fn split_file(f: &str) -> (String, u8, u32, String) {
    let (base, info) = match f.split_once(INFO) {
        Some((b, i)) => (b, i),
        None => (f.split(&INFO[..1]).next().unwrap_or(f), ""),
    };
    let mut flags = 0;
    let mut kw = 0;
    let mut other = String::new();
    for c in info.chars() {
        match LETTERS.iter().find(|(_, l)| *l == c) {
            Some((b, _)) => flags |= b,
            None if c.is_ascii_lowercase() => kw |= 1 << (c as u8 - b'a'),
            None => other.push(c),
        }
    }
    (base.to_string(), flags, kw, other)
}

fn size_of(base: &str) -> Option<u64> {
    base.split(',').find_map(|p| p.strip_prefix("S=")).and_then(|s| s.parse().ok())
}

pub struct Folder {
    pub dir: PathBuf,
    pub validity: u32,
    pub next: u32,
    /// Sorted by UID.
    pub msgs: Vec<Msg>,
    pub keywords: Vec<String>,
    seen: (Option<SystemTime>, Option<SystemTime>),
}

fn mtime(p: &Path) -> Option<SystemTime> {
    fs::metadata(p).and_then(|m| m.modified()).ok()
}

impl Folder {
    pub fn open(dir: &Path) -> io::Result<Folder> {
        if !dir.join("cur").is_dir() {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no such folder"));
        }
        let keywords = fs::read_to_string(dir.join(KEYWORDS)).unwrap_or_default().lines().filter(|l| !l.is_empty()).take(MAX_KEYWORDS).map(str::to_string).collect();
        let mut f = Folder { dir: dir.to_path_buf(), validity: 0, next: 1, msgs: Vec::new(), keywords, seen: (None, None) };
        f.sync(true)?;
        Ok(f)
    }

    /// Looks at the folder again: `new/` moved into `cur/`, UIDs given to messages that have
    /// none, gone ones dropped, flags as the names say. Without `force`, nothing is read when
    /// neither `new/` nor `cur/` changed since the last look. True when anything changed.
    pub fn sync(&mut self, force: bool) -> io::Result<bool> {
        let (new_d, cur_d) = (self.dir.join("new"), self.dir.join("cur"));
        let now = (mtime(&new_d), mtime(&cur_d));
        if !force && now == self.seen && now.0.is_some() {
            return Ok(false);
        }
        if let Ok(rd) = fs::read_dir(&new_d) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                if n.starts_with('.') {
                    continue;
                }
                let to = cur_d.join(format!("{}{INFO}", n.split(&INFO[..1]).next().unwrap_or(&n)));
                let _ = fs::rename(e.path(), to);
            }
        }
        // what the list says
        let text = fs::read_to_string(self.dir.join(UIDLIST)).unwrap_or_default();
        let mut lines = text.lines();
        let (mut validity, mut next) = (0u32, 1u32);
        if let Some(h) = lines.next().filter(|h| h.starts_with("phai-uidlist 1 ")) {
            for w in h.split(' ') {
                if let Some(v) = w.strip_prefix('V') {
                    validity = v.parse().unwrap_or(0);
                }
                if let Some(v) = w.strip_prefix('N') {
                    next = v.parse().unwrap_or(1);
                }
            }
        }
        let mut known: HashMap<String, u32> = HashMap::new();
        if validity != 0 {
            for l in lines {
                if let Some((u, b)) = l.split_once(' ') {
                    if let Ok(u) = u.parse::<u32>() {
                        if u > 0 && u < next {
                            known.insert(b.to_string(), u);
                        }
                    }
                }
            }
        }
        if validity == 0 {
            // a new list (or one that could not be read): a new UIDVALIDITY, every UID given again
            let t = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as u32;
            validity = t.max(self.validity.saturating_add(1)).max(1);
            next = 1;
        }
        let mut msgs = Vec::new();
        let mut fresh = Vec::new();
        let mut bases_seen = HashSet::new();
        if let Ok(rd) = fs::read_dir(&cur_d) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                if n.starts_with('.') {
                    continue;
                }
                let (base, flags, kw, other) = split_file(&n);
                if !bases_seen.insert(base.clone()) {
                    continue;
                }
                let size = size_of(&base).or_else(|| e.metadata().ok().map(|m| m.len())).unwrap_or(0);
                let m = Msg { uid: 0, base, flags, kw, other, size };
                match known.get(&m.base) {
                    Some(&u) => msgs.push(Msg { uid: u, ..m }),
                    None => fresh.push(m),
                }
            }
        }
        let changed_list = !fresh.is_empty() || msgs.len() != known.len() || validity != self.validity;
        fresh.sort_by(|a, b| a.base.cmp(&b.base));
        for mut m in fresh {
            m.uid = next;
            next = next.saturating_add(1);
            msgs.push(m);
        }
        msgs.sort_by_key(|m| m.uid);
        let changed = changed_list || msgs != self.msgs;
        self.validity = validity;
        self.next = next;
        self.msgs = msgs;
        if changed_list {
            self.write_list()?;
        }
        self.seen = (mtime(&new_d), mtime(&cur_d));
        Ok(changed)
    }

    fn write_list(&self) -> io::Result<()> {
        let mut t = String::with_capacity(self.msgs.len() * 60 + 40);
        t += &format!("phai-uidlist 1 V{} N{}\n", self.validity, self.next);
        for m in &self.msgs {
            t += &format!("{} {}\n", m.uid, m.base);
        }
        put(&self.dir.join(UIDLIST), &t)
    }

    pub fn index(&self, uid: u32) -> Option<usize> {
        self.msgs.binary_search_by_key(&uid, |m| m.uid).ok()
    }

    pub fn get(&self, uid: u32) -> Option<&Msg> {
        self.index(uid).map(|i| &self.msgs[i])
    }

    pub fn path(&self, m: &Msg) -> PathBuf {
        self.dir.join("cur").join(m.file())
    }

    /// The message's bytes (a file renamed by another connection is looked for once more).
    pub fn read(&mut self, uid: u32) -> io::Result<Vec<u8>> {
        let m = self.get(uid).cloned().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "gone"))?;
        match fs::read(self.path(&m)) {
            Ok(b) => Ok(b),
            Err(_) => {
                self.sync(true)?;
                let m = self.get(uid).cloned().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "gone"))?;
                fs::read(self.path(&m))
            }
        }
    }

    pub fn internal_date(&self, m: &Msg) -> u64 {
        fs::metadata(self.path(m)).and_then(|x| x.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0)
    }

    /// The bit of a keyword, added to the folder's list when new (None when 26 are taken).
    pub fn keyword(&mut self, k: &str) -> Option<u32> {
        if let Some(i) = self.keywords.iter().position(|x| x.eq_ignore_ascii_case(k)) {
            return Some(1 << i);
        }
        if self.keywords.len() >= MAX_KEYWORDS {
            return None;
        }
        self.keywords.push(k.to_string());
        let _ = put(&self.dir.join(KEYWORDS), &(self.keywords.join("\n") + "\n"));
        Some(1 << (self.keywords.len() - 1))
    }

    pub fn keyword_names(&self, kw: u32) -> Vec<&str> {
        self.keywords.iter().enumerate().filter(|(i, _)| kw & (1 << i) != 0).map(|(_, k)| k.as_str()).collect()
    }

    /// New flags for a message: its file renamed.
    pub fn set_flags(&mut self, uid: u32, flags: u8, kw: u32) -> io::Result<()> {
        let Some(i) = self.index(uid) else { return Ok(()) };
        let old = self.msgs[i].clone();
        let new = Msg { flags, kw, ..old.clone() };
        if new.file() == old.file() {
            self.msgs[i] = new;
            return Ok(());
        }
        match fs::rename(self.path(&old), self.path(&new)) {
            Ok(()) => {}
            Err(_) => {
                // renamed by another connection meanwhile: once more from what is there now
                self.sync(true)?;
                let Some(i) = self.index(uid) else { return Ok(()) };
                let cur = self.msgs[i].clone();
                fs::rename(self.path(&cur), self.path(&Msg { flags, kw, ..cur.clone() }))?;
            }
        }
        if let Some(i) = self.index(uid) {
            self.msgs[i].flags = flags;
            self.msgs[i].kw = kw;
        }
        self.seen.1 = mtime(&self.dir.join("cur"));
        Ok(())
    }

    /// A message added (APPEND): written in `tmp/`, synced, dated, then into `cur/`; its UID.
    pub fn append(&mut self, bytes: &[u8], flags: u8, kw: u32, date: Option<u64>, host: &str) -> io::Result<u32> {
        self.sync(false)?;
        let base = format!("{}.{host},S={}", unique(), bytes.len());
        let tmp = self.dir.join("tmp").join(&base);
        let r = (|| {
            let mut open = fs::File::options();
            open.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
            let mut f = open.open(&tmp)?;
            f.write_all(bytes)?;
            if let Some(d) = date {
                f.set_modified(UNIX_EPOCH + std::time::Duration::from_secs(d))?;
            }
            f.sync_all()
        })();
        if let Err(e) = r {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        self.adopt(&tmp, base, flags, kw, bytes.len() as u64)
    }

    /// A file already written (in this folder's tmp/, or a link to it) put in `cur/` with a new UID.
    fn adopt(&mut self, tmp: &Path, base: String, flags: u8, kw: u32, size: u64) -> io::Result<u32> {
        let uid = self.next;
        let m = Msg { uid, base, flags, kw, other: String::new(), size };
        let to = self.path(&m);
        if let Err(e) = fs::rename(tmp, &to) {
            let _ = fs::remove_file(tmp);
            return Err(e);
        }
        self.next += 1;
        self.msgs.push(m);
        self.write_list()?;
        self.seen = (mtime(&self.dir.join("new")), mtime(&self.dir.join("cur")));
        Ok(uid)
    }

    /// A copy of `m` from `src` (COPY, MOVE): a hard link, so one copy on disk; keywords by name.
    pub fn take(&mut self, src: &Folder, m: &Msg, host: &str) -> io::Result<u32> {
        let base = format!("{}.{host},S={}", unique(), m.size);
        let tmp = self.dir.join("tmp").join(&base);
        let from = src.path(m);
        if fs::hard_link(&from, &tmp).is_err() {
            fs::copy(&from, &tmp)?;
        }
        let mut kw = 0;
        for k in src.keyword_names(m.kw).into_iter().map(str::to_string).collect::<Vec<_>>() {
            kw |= self.keyword(&k).unwrap_or(0);
        }
        self.adopt(&tmp, base, m.flags, kw, m.size)
    }

    /// Messages taken out (EXPUNGE, MOVE): their files removed, the list written.
    pub fn remove(&mut self, uids: &[u32]) -> io::Result<()> {
        let gone: HashSet<u32> = uids.iter().copied().collect();
        for m in self.msgs.iter().filter(|m| gone.contains(&m.uid)) {
            let _ = fs::remove_file(self.path(m));
        }
        self.msgs.retain(|m| !gone.contains(&m.uid));
        self.write_list()?;
        self.seen.1 = mtime(&self.dir.join("cur"));
        Ok(())
    }

    pub fn unseen(&self) -> usize {
        self.msgs.iter().filter(|m| m.flags & SEEN == 0).count()
    }
}
