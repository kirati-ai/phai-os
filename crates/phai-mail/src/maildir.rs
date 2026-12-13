//! The office's mail boxes on disk (docs/mail.md, "เก็บ"): one Maildir per person under the root
//! (`/var/lib/phai-mail/LOGIN/{tmp,new,cur}`, 0700). A message is written whole into the root's
//! `.tmp/`, synced, then hard-linked into each box's `new/` (one copy on disk for every recipient)
//! and its `.tmp/` name removed. Only then is the sender told 250. A box that cannot take it takes
//! the others' links back out, so the sender's retry brings no copies twice. A machine that dies
//! halfway leaves only a file in `.tmp/`, removed by [`clean_tmp`] when it is 36 hours old.

use crate::queue;
use crate::smtp::{Draft, Outgoing, Store};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const TMP: &str = ".tmp";
pub const TMP_AGE: Duration = Duration::from_secs(36 * 3600);
/// Free space below which no mail is taken (452: the sender tries later).
pub const MIN_FREE_BYTES: u64 = 200 << 20;
pub const MIN_FREE_PERCENT: u64 = 5;

pub struct FsStore {
    pub root: PathBuf,
    /// The machine's name in each file's name ('/' and ':' written as \057 and \072).
    host: String,
    seq: Arc<AtomicU64>,
}

impl FsStore {
    pub fn new(root: impl Into<PathBuf>, host: &str) -> FsStore {
        let host = host.replace('/', "\\057").replace(':', "\\072");
        FsStore { root: root.into(), host, seq: Arc::new(AtomicU64::new(0)) }
    }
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

/// A box's three folders, made when missing.
pub fn make_box(root: &Path, login: &str) -> io::Result<PathBuf> {
    // a login is the directory's (letters, digits, '-', '_', '.'), never a path
    if login.is_empty() || login.starts_with('.') || login.contains(['/', '\\', '\0']) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("not a box name: {login:?}")));
    }
    let b = root.join(login);
    private_dir(&b)?;
    for sub in ["tmp", "new", "cur"] {
        private_dir(&b.join(sub))?;
    }
    Ok(b)
}

fn sync_dir(_p: &Path) {
    #[cfg(unix)]
    if let Ok(d) = File::open(_p) {
        let _ = d.sync_all();
    }
}

impl Store for FsStore {
    fn room(&self) -> bool {
        match free_space(&self.root) {
            Some((free, total)) => free >= MIN_FREE_BYTES && free.saturating_mul(100) >= total.saturating_mul(MIN_FREE_PERCENT),
            None => true,
        }
    }

    fn draft(&self) -> Result<Box<dyn Draft>, String> {
        let tmp = self.root.join(TMP);
        private_dir(&self.root).and_then(|_| private_dir(&tmp)).map_err(|e| format!("{}: {e}", tmp.display()))?;
        let n = self.seq.fetch_add(1, Ordering::SeqCst);
        let path = tmp.join(format!("{}.{n}", std::process::id()));
        let mut open = File::options();
        open.write(true).create_new(true);
        // a message is its people's alone, even inside a 0700 folder
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
        let file = open.open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Box::new(FsDraft { file: Some(file), path, size: 0, root: self.root.clone(), host: self.host.clone(), seq: n, junk: false }))
    }
}

struct FsDraft {
    file: Option<File>,
    path: PathBuf,
    size: u64,
    root: PathBuf,
    host: String,
    seq: u64,
    /// Into each box's Junk folder (DMARC p=quarantine).
    junk: bool,
}

impl Drop for FsDraft {
    fn drop(&mut self) {
        // not finished (or finished: the name is gone already)
        let _ = fs::remove_file(&self.path);
    }
}

impl Draft for FsDraft {
    fn write(&mut self, b: &[u8]) -> io::Result<()> {
        self.size += b.len() as u64;
        self.file.as_mut().ok_or_else(|| io::Error::other("closed"))?.write_all(b)
    }

    fn finish(mut self: Box<Self>, boxes: &[String], out: Option<&Outgoing>) -> Result<String, String> {
        let file = self.file.take().ok_or("closed")?;
        file.sync_all().map_err(|e| e.to_string())?;
        drop(file);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let name = format!("{}.M{}P{}Q{}.{},S={}", now.as_secs(), now.subsec_micros(), std::process::id(), self.seq, self.host, self.size);
        // the way out first: when a box then fails, it is taken back with the boxes' links
        let queued = match out {
            Some(o) if !o.to.is_empty() => {
                queue::add(&self.root, &self.path, &name, &o.from, &o.to, now.as_secs()).map_err(|e| format!("the queue: {e}"))?;
                true
            }
            _ => false,
        };
        let mut made: Vec<PathBuf> = Vec::new();
        let junk = self.junk;
        for b in boxes {
            let res = make_box(&self.root, b).and_then(|dir| {
                let dir = if junk {
                    let j = dir.join(".Junk");
                    private_dir(&j)?;
                    for sub in ["tmp", "new", "cur"] {
                        private_dir(&j.join(sub))?;
                    }
                    j
                } else {
                    dir
                };
                let to = dir.join("new").join(&name);
                fs::hard_link(&self.path, &to).map(|_| to)
            });
            match res {
                Ok(to) => made.push(to),
                Err(e) => {
                    for m in &made {
                        let _ = fs::remove_file(m);
                    }
                    if queued {
                        queue::remove(&self.root, &name);
                    }
                    return Err(format!("box {b}: {e}"));
                }
            }
        }
        for m in &made {
            if let Some(d) = m.parent() {
                sync_dir(d);
            }
        }
        // Drop removes the .tmp name
        Ok(name)
    }

    fn reopen(&self) -> io::Result<Box<dyn std::io::Read>> {
        if let Some(f) = &self.file {
            f.sync_data()?;
        }
        Ok(Box::new(File::open(&self.path)?))
    }

    fn junk(&mut self) {
        self.junk = true;
    }
}

/// Files in the root's `.tmp/` older than [`TMP_AGE`] (left by a machine that stopped halfway).
pub fn clean_tmp(root: &Path) -> usize {
    let Ok(rd) = fs::read_dir(root.join(TMP)) else { return 0 };
    let mut n = 0;
    for e in rd.flatten() {
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > TMP_AGE);
        if old && fs::remove_file(e.path()).is_ok() {
            n += 1;
        }
    }
    n
}

/// (free bytes for an ordinary user, total bytes) of the file system holding `dir`.
#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
pub fn free_space(dir: &Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    extern "C" {
        fn statvfs(path: *const std::ffi::c_char, buf: *mut [u64; 16]) -> i32;
    }
    let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut b = [0u64; 16];
    // struct statvfs on 64-bit Linux (musl and glibc): f_bsize, f_frsize, f_blocks, f_bfree, f_bavail, ...
    // 8 bytes each, 112 in all (as phai-backup's free_bytes).
    // SAFETY: `c` is a NUL-terminated path living for the call; `b` is larger than the struct.
    if unsafe { statvfs(c.as_ptr(), &mut b) } != 0 {
        return None;
    }
    Some((b[4].saturating_mul(b[1]), b[2].saturating_mul(b[1])))
}

#[cfg(not(all(target_os = "linux", target_pointer_width = "64")))]
pub fn free_space(_: &Path) -> Option<(u64, u64)> {
    None
}
