//! firewall.conf changed: one writer at a time, the whole file or none of it, on the disk before it takes the old one's
//! place. phaid, Phai Firewall and `phai-fw restore` all write it here.

use crate::conf;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Held while firewall.conf is changed, and by `phai-fw apply` from its read to the kernel's answer: two applies at once
/// would else put the older file's rules last. Whoever changes the file lets go of it before asking for an `apply`.
pub const LOCK: &str = "/run/phai-fw.lock";
/// A holder that hangs does not hang the rest.
const WAIT: Duration = Duration::from_secs(20);

pub const GONE: &str = "no firewall.conf, or an empty one, so every port is closed; this machine's own screen goes on working. \
To bring back the file Phai Server comes with: phai-fw restore";

/// The lock, let go when it is dropped.
pub struct Held(#[allow(dead_code)] std::fs::File);

pub fn hold(lock: &Path) -> io::Result<Held> {
    let mut o = std::fs::OpenOptions::new();
    o.create(true).truncate(false).write(true);
    // root's alone: whoever can open it, even to read, can hold it and keep everybody from changing the ports
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let f = o.open(lock)?;
    #[cfg(unix)]
    f.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    let until = Instant::now() + WAIT;
    loop {
        match f.try_lock() {
            Ok(()) => return Ok(Held(f)),
            Err(std::fs::TryLockError::WouldBlock) if Instant::now() < until => std::thread::sleep(Duration::from_millis(20)),
            Err(std::fs::TryLockError::WouldBlock) => return Err(io::Error::new(ErrorKind::TimedOut, "another program has been changing the firewall for too long")),
            Err(std::fs::TryLockError::Error(e)) => return Err(e),
        }
    }
}

/// A firewall.conf and its lock (elsewhere in tests).
pub struct File {
    pub path: PathBuf,
    pub lock: PathBuf,
}

impl Default for File {
    fn default() -> File {
        File { path: conf::PATH.into(), lock: LOCK.into() }
    }
}

impl File {
    fn said(&self, e: impl std::fmt::Display) -> String {
        format!("{}: {e}", self.path.display())
    }

    fn put(&self, text: &str) -> Result<(), String> {
        conf::parse(text).map_err(|e| self.said(format!("not written: {e}")))?;
        let dir = self.path.parent().unwrap_or(Path::new("/"));
        let new = self.path.with_extension("conf.new");
        let write = || -> io::Result<()> {
            std::fs::create_dir_all(dir)?;
            // whatever a writer that was cut off left there
            match std::fs::remove_file(&new) {
                Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
                _ => {}
            }
            let mut o = std::fs::OpenOptions::new();
            o.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o644);
            let mut f = o.open(&new)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            drop(f);
            std::fs::rename(&new, &self.path)
        };
        write().map_err(|e| {
            let _ = std::fs::remove_file(&new);
            self.said(e)
        })?;
        // the new name on the disk too; the file is in place whatever this answers
        if let Ok(d) = std::fs::File::open(dir) {
            let _ = d.sync_all();
        }
        Ok(())
    }

    /// The file changed to what `f` makes of it (None: as it is). Whether it changed. One that is gone is not made again
    /// from a part of it, and one that phai-fw refuses is not written over: both are said, and left to the keeper.
    pub fn change(&self, f: impl FnOnce(&str) -> Option<String>) -> Result<bool, String> {
        let _held = hold(&self.lock).map_err(|e| self.said(e))?;
        let old = match std::fs::read_to_string(&self.path) {
            Ok(t) if t.is_empty() => return Err(GONE.into()),
            Ok(t) => t,
            Err(e) if e.kind() == ErrorKind::NotFound => return Err(GONE.into()),
            Err(e) => return Err(self.said(e)),
        };
        conf::parse(&old).map_err(|e| self.said(e))?;
        match f(&old) {
            Some(new) if new != old => self.put(&new).map(|()| true),
            _ => Ok(false),
        }
    }

    /// The file Phai Server comes with, only where there is none, or one of no bytes.
    pub fn restore(&self) -> Result<(), String> {
        let _held = hold(&self.lock).map_err(|e| self.said(e))?;
        match std::fs::symlink_metadata(&self.path) {
            Err(e) if e.kind() == ErrorKind::NotFound => self.put(conf::DEFAULT),
            Ok(m) if m.is_file() && m.len() == 0 => self.put(conf::DEFAULT),
            Err(e) => Err(self.said(e)),
            Ok(_) => Err(self.said("it is there, so nothing was changed; to start over, give it another name first")),
        }
    }
}
