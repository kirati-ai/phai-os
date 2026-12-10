//! SFTP version 3 (draft-ietf-secsh-filexfer-02, the version OpenSSH speaks), the server side:
//! what `scp` (which uses SFTP since OpenSSH 9) and `sftp` need. It runs as the logged-in user,
//! in a process of its own (`phai-ssh --sftp`), reading requests on stdin and answering on stdout.

use crate::wire::{Reader, Writer};
use std::collections::HashMap;
use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};

const INIT: u8 = 1;
const VERSION: u8 = 2;
const OPEN: u8 = 3;
const CLOSE: u8 = 4;
const READ: u8 = 5;
const WRITE: u8 = 6;
const LSTAT: u8 = 7;
const FSTAT: u8 = 8;
const SETSTAT: u8 = 9;
const FSETSTAT: u8 = 10;
const OPENDIR: u8 = 11;
const READDIR: u8 = 12;
const REMOVE: u8 = 13;
const MKDIR: u8 = 14;
const RMDIR: u8 = 15;
const REALPATH: u8 = 16;
const STAT: u8 = 17;
const RENAME: u8 = 18;
const READLINK: u8 = 19;
const SYMLINK: u8 = 20;
const STATUS: u8 = 101;
const HANDLE: u8 = 102;
const DATA: u8 = 103;
const NAME: u8 = 104;
const ATTRS: u8 = 105;
const EXTENDED: u8 = 200;

const OK: u32 = 0;
const EOF: u32 = 1;
const NO_SUCH_FILE: u32 = 2;
const PERMISSION_DENIED: u32 = 3;
const FAILURE: u32 = 4;
const BAD_MESSAGE: u32 = 5;
const OP_UNSUPPORTED: u32 = 8;

const A_SIZE: u32 = 0x1;
const A_UIDGID: u32 = 0x2;
const A_PERMISSIONS: u32 = 0x4;
const A_ACMODTIME: u32 = 0x8;
const A_EXTENDED: u32 = 0x8000_0000;

extern "C" {
    fn utimes(path: *const u8, times: *const i64) -> i32;
}

enum Handle {
    File(fs::File),
    Dir(Vec<(String, fs::Metadata)>),
}

#[derive(Default, Debug)]
struct Attrs {
    size: Option<u64>,
    uidgid: Option<(u32, u32)>,
    perms: Option<u32>,
    times: Option<(u32, u32)>,
}

fn read_attrs(r: &mut Reader) -> Option<Attrs> {
    let flags = r.u32().ok()?;
    let mut a = Attrs::default();
    if flags & A_SIZE != 0 {
        a.size = Some(r.u64().ok()?);
    }
    if flags & A_UIDGID != 0 {
        a.uidgid = Some((r.u32().ok()?, r.u32().ok()?));
    }
    if flags & A_PERMISSIONS != 0 {
        a.perms = Some(r.u32().ok()?);
    }
    if flags & A_ACMODTIME != 0 {
        a.times = Some((r.u32().ok()?, r.u32().ok()?));
    }
    if flags & A_EXTENDED != 0 {
        let n = r.u32().ok()?;
        for _ in 0..n {
            r.string().ok()?;
            r.string().ok()?;
        }
    }
    Some(a)
}

fn write_attrs(w: &mut Writer, m: &fs::Metadata) {
    w.u32(A_SIZE | A_UIDGID | A_PERMISSIONS | A_ACMODTIME).u64(m.size()).u32(m.uid()).u32(m.gid()).u32(m.mode()).u32(m.atime() as u32).u32(m.mtime() as u32);
}

/// `ls -l`'s long name (the draft leaves its form to the server; clients only show it).
fn long_name(name: &str, m: &fs::Metadata) -> String {
    let mode = m.mode();
    let kind = match mode & 0o170000 {
        0o040000 => 'd',
        0o120000 => 'l',
        0o020000 => 'c',
        0o060000 => 'b',
        0o010000 => 'p',
        0o140000 => 's',
        _ => '-',
    };
    let mut p = String::new();
    p.push(kind);
    for shift in [6, 3, 0] {
        let b = (mode >> shift) & 7;
        p.push(if b & 4 != 0 { 'r' } else { '-' });
        p.push(if b & 2 != 0 { 'w' } else { '-' });
        p.push(if b & 1 != 0 { 'x' } else { '-' });
    }
    format!("{p} {:>3} {:<8} {:<8} {:>10} {name}", m.nlink(), m.uid(), m.gid(), m.size())
}

fn status_of(e: &io::Error) -> u32 {
    match e.kind() {
        io::ErrorKind::NotFound => NO_SUCH_FILE,
        io::ErrorKind::PermissionDenied => PERMISSION_DENIED,
        _ => FAILURE,
    }
}

fn set_attrs(path: &str, a: &Attrs) -> io::Result<()> {
    if let Some(size) = a.size {
        fs::OpenOptions::new().write(true).open(path)?.set_len(size)?;
    }
    if let Some((uid, gid)) = a.uidgid {
        std::os::unix::fs::chown(path, Some(uid), Some(gid))?;
    }
    if let Some(p) = a.perms {
        fs::set_permissions(path, fs::Permissions::from_mode(p & 0o7777))?;
    }
    if let Some((at, mt)) = a.times {
        let c = std::ffi::CString::new(path).map_err(|_| io::Error::other("path"))?;
        let tv: [i64; 4] = [at as i64, 0, mt as i64, 0];
        // SAFETY: utimes(2) reads a path and two struct timevals (four longs).
        if unsafe { utimes(c.as_ptr() as *const u8, tv.as_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// Serves SFTP on stdin/stdout until the client goes.
pub fn serve() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut handles: HashMap<u32, (Handle, String)> = HashMap::new();
    let mut next: u32 = 0;
    loop {
        let mut len = [0u8; 4];
        if input.read_exact(&mut len).is_err() {
            return Ok(());
        }
        let n = u32::from_be_bytes(len) as usize;
        if n == 0 || n > 256 * 1024 + 1024 {
            return Err(io::Error::other("SFTP packet too long"));
        }
        let mut p = vec![0u8; n];
        input.read_exact(&mut p)?;
        let reply = handle_one(&p, &mut handles, &mut next);
        if let Some(body) = reply {
            output.write_all(&(body.len() as u32).to_be_bytes())?;
            output.write_all(&body)?;
            output.flush()?;
        }
    }
}

fn status(id: u32, code: u32, msg: &str) -> Vec<u8> {
    let mut w = Writer::new(STATUS);
    w.u32(id).u32(code).text(msg).text("en");
    w.0
}

/// Files and folders one session may hold open at once: a client that opens and never closes is
/// refused the next, instead of taking the process's descriptors and memory without end (the
/// audit of 2026-12-10, MEDIUM-08; OpenSSH's sftp-server keeps 512 descriptors' worth).
pub const MAX_HANDLES: usize = 256;

fn handle_one(p: &[u8], handles: &mut HashMap<u32, (Handle, String)>, next: &mut u32) -> Option<Vec<u8>> {
    let mut r = Reader::new(p);
    let kind = r.byte().ok()?;
    if kind == INIT {
        let mut w = Writer::new(VERSION);
        w.u32(3);
        return Some(w.0);
    }
    let id = r.u32().ok()?;
    let fail = |e: &io::Error| status(id, status_of(e), &e.to_string());
    let bad = || status(id, BAD_MESSAGE, "bad message");
    let handle_id = |r: &mut Reader| -> Option<u32> { r.string().ok().and_then(|h| h.try_into().ok()).map(u32::from_be_bytes) };
    if matches!(kind, OPEN | OPENDIR) && handles.len() >= MAX_HANDLES {
        return Some(status(id, FAILURE, &format!("at most {MAX_HANDLES} files and folders open at once")));
    }
    Some(match kind {
        OPEN => {
            let (Ok(path), Ok(pflags)) = (r.text(), r.u32()) else { return Some(bad()) };
            let attrs = read_attrs(&mut r).unwrap_or_default();
            let mut o = fs::OpenOptions::new();
            o.read(pflags & 1 != 0)
                .write(pflags & 2 != 0)
                .append(pflags & 4 != 0)
                .create(pflags & 8 != 0)
                .truncate(pflags & 0x10 != 0)
                .mode(attrs.perms.unwrap_or(0o644) & 0o7777);
            if pflags & 0x20 != 0 {
                o.create_new(true);
            }
            match o.open(&path) {
                Ok(f) => {
                    *next += 1;
                    handles.insert(*next, (Handle::File(f), path));
                    let mut w = Writer::new(HANDLE);
                    w.u32(id).string(&next.to_be_bytes());
                    w.0
                }
                Err(e) => fail(&e),
            }
        }
        OPENDIR => {
            let Ok(path) = r.text() else { return Some(bad()) };
            match fs::read_dir(&path) {
                Ok(rd) => {
                    let mut list: Vec<(String, fs::Metadata)> = Vec::new();
                    for name in [".", ".."] {
                        if let Ok(m) = fs::symlink_metadata(format!("{path}/{name}")) {
                            list.push((name.into(), m));
                        }
                    }
                    for e in rd.flatten() {
                        if let Ok(m) = e.metadata() {
                            list.push((e.file_name().to_string_lossy().into_owned(), m));
                        }
                    }
                    list.reverse(); // taken from the end below
                    *next += 1;
                    handles.insert(*next, (Handle::Dir(list), path));
                    let mut w = Writer::new(HANDLE);
                    w.u32(id).string(&next.to_be_bytes());
                    w.0
                }
                Err(e) => fail(&e),
            }
        }
        READDIR => {
            let Some(h) = handle_id(&mut r) else { return Some(bad()) };
            match handles.get_mut(&h) {
                Some((Handle::Dir(list), _)) if !list.is_empty() => {
                    let take: Vec<_> = (0..100).map_while(|_| list.pop()).collect();
                    let mut w = Writer::new(NAME);
                    w.u32(id).u32(take.len() as u32);
                    for (name, m) in &take {
                        w.text(name).text(&long_name(name, m));
                        write_attrs(&mut w, m);
                    }
                    w.0
                }
                Some((Handle::Dir(_), _)) => status(id, EOF, "end of directory"),
                _ => status(id, FAILURE, "not a directory handle"),
            }
        }
        CLOSE => {
            let Some(h) = handle_id(&mut r) else { return Some(bad()) };
            match handles.remove(&h) {
                Some(_) => status(id, OK, ""),
                None => status(id, FAILURE, "no such handle"),
            }
        }
        READ => {
            let (Some(h), Ok(off), Ok(len)) = (handle_id(&mut r), r.u64(), r.u32()) else { return Some(bad()) };
            let Some((Handle::File(f), _)) = handles.get_mut(&h) else { return Some(status(id, FAILURE, "no such handle")) };
            let mut buf = vec![0u8; len.min(256 * 1024) as usize];
            match f.seek(SeekFrom::Start(off)).and_then(|_| f.read(&mut buf)) {
                Ok(0) => status(id, EOF, "end of file"),
                Ok(n) => {
                    let mut w = Writer::new(DATA);
                    w.u32(id).string(&buf[..n]);
                    w.0
                }
                Err(e) => fail(&e),
            }
        }
        WRITE => {
            let (Some(h), Ok(off), Ok(data)) = (handle_id(&mut r), r.u64(), r.string()) else { return Some(bad()) };
            let Some((Handle::File(f), _)) = handles.get_mut(&h) else { return Some(status(id, FAILURE, "no such handle")) };
            match f.seek(SeekFrom::Start(off)).and_then(|_| f.write_all(data)) {
                Ok(()) => status(id, OK, ""),
                Err(e) => fail(&e),
            }
        }
        LSTAT | STAT => {
            let Ok(path) = r.text() else { return Some(bad()) };
            let m = if kind == LSTAT { fs::symlink_metadata(&path) } else { fs::metadata(&path) };
            match m {
                Ok(m) => {
                    let mut w = Writer::new(ATTRS);
                    w.u32(id);
                    write_attrs(&mut w, &m);
                    w.0
                }
                Err(e) => fail(&e),
            }
        }
        FSTAT => {
            let Some(h) = handle_id(&mut r) else { return Some(bad()) };
            match handles.get(&h) {
                Some((Handle::File(f), _)) => match f.metadata() {
                    Ok(m) => {
                        let mut w = Writer::new(ATTRS);
                        w.u32(id);
                        write_attrs(&mut w, &m);
                        w.0
                    }
                    Err(e) => fail(&e),
                },
                _ => status(id, FAILURE, "no such handle"),
            }
        }
        SETSTAT | FSETSTAT => {
            let path = if kind == SETSTAT {
                let Ok(p) = r.text() else { return Some(bad()) };
                p
            } else {
                let Some(h) = handle_id(&mut r) else { return Some(bad()) };
                match handles.get(&h) {
                    Some((_, p)) => p.clone(),
                    None => return Some(status(id, FAILURE, "no such handle")),
                }
            };
            let Some(a) = read_attrs(&mut r) else { return Some(bad()) };
            match set_attrs(&path, &a) {
                Ok(()) => status(id, OK, ""),
                Err(e) => fail(&e),
            }
        }
        REMOVE => match r.text().map(fs::remove_file) {
            Ok(Ok(())) => status(id, OK, ""),
            Ok(Err(e)) => fail(&e),
            Err(_) => bad(),
        },
        MKDIR => {
            let Ok(path) = r.text() else { return Some(bad()) };
            let a = read_attrs(&mut r).unwrap_or_default();
            match fs::create_dir(&path).and_then(|_| a.perms.map_or(Ok(()), |p| fs::set_permissions(&path, fs::Permissions::from_mode(p & 0o7777)))) {
                Ok(()) => status(id, OK, ""),
                Err(e) => fail(&e),
            }
        }
        RMDIR => match r.text().map(fs::remove_dir) {
            Ok(Ok(())) => status(id, OK, ""),
            Ok(Err(e)) => fail(&e),
            Err(_) => bad(),
        },
        REALPATH => {
            let Ok(path) = r.text() else { return Some(bad()) };
            let path = if path.is_empty() { ".".into() } else { path };
            match fs::canonicalize(&path) {
                Ok(p) => {
                    let p = p.to_string_lossy().into_owned();
                    let mut w = Writer::new(NAME);
                    w.u32(id).u32(1).text(&p).text(&p).u32(0);
                    w.0
                }
                Err(e) => fail(&e),
            }
        }
        RENAME => {
            let (Ok(from), Ok(to)) = (r.text(), r.text()) else { return Some(bad()) };
            // SFTP v3: renaming onto an existing file is a failure
            if fs::symlink_metadata(&to).is_ok() {
                return Some(status(id, FAILURE, "target exists"));
            }
            match fs::rename(from, to) {
                Ok(()) => status(id, OK, ""),
                Err(e) => fail(&e),
            }
        }
        READLINK => {
            let Ok(path) = r.text() else { return Some(bad()) };
            match fs::read_link(&path) {
                Ok(t) => {
                    let t = t.to_string_lossy().into_owned();
                    let mut w = Writer::new(NAME);
                    w.u32(id).u32(1).text(&t).text(&t).u32(0);
                    w.0
                }
                Err(e) => fail(&e),
            }
        }
        SYMLINK => {
            // OpenSSH sends (target, link) in this order (its PROTOCOL notes the swap)
            let (Ok(target), Ok(link)) = (r.text(), r.text()) else { return Some(bad()) };
            match std::os::unix::fs::symlink(target, link) {
                Ok(()) => status(id, OK, ""),
                Err(e) => fail(&e),
            }
        }
        EXTENDED => {
            let Ok(name) = r.text() else { return Some(bad()) };
            match name.as_str() {
                "posix-rename@openssh.com" => {
                    let (Ok(from), Ok(to)) = (r.text(), r.text()) else { return Some(bad()) };
                    match fs::rename(from, to) {
                        Ok(()) => status(id, OK, ""),
                        Err(e) => fail(&e),
                    }
                }
                "fsync@openssh.com" => {
                    let Some(h) = handle_id(&mut r) else { return Some(bad()) };
                    match handles.get(&h) {
                        Some((Handle::File(f), _)) => match f.sync_all() {
                            Ok(()) => status(id, OK, ""),
                            Err(e) => fail(&e),
                        },
                        _ => status(id, FAILURE, "no such handle"),
                    }
                }
                _ => status(id, OP_UNSUPPORTED, "not supported"),
            }
        }
        _ => status(id, OP_UNSUPPORTED, "not supported"),
    })
}

#[cfg(test)]
mod handle_tests {
    use super::*;

    /// MEDIUM-08: the 257th folder held open is refused; closing one lets the next open.
    #[test]
    fn a_session_holds_at_most_max_handles() {
        let dir = std::env::temp_dir().to_string_lossy().into_owned();
        let opendir = |id: u32| {
            let mut p = vec![OPENDIR];
            p.extend(id.to_be_bytes());
            p.extend((dir.len() as u32).to_be_bytes());
            p.extend(dir.as_bytes());
            p
        };
        let (mut handles, mut next) = (HashMap::new(), 0u32);
        for i in 0..MAX_HANDLES as u32 {
            assert_eq!(handle_one(&opendir(i), &mut handles, &mut next).unwrap()[0], HANDLE);
        }
        assert_eq!(handle_one(&opendir(999), &mut handles, &mut next).unwrap()[0], STATUS, "one too many");
        assert_eq!(handles.len(), MAX_HANDLES);
        let mut close = vec![CLOSE];
        close.extend(1000u32.to_be_bytes());
        close.extend(4u32.to_be_bytes());
        close.extend(1u32.to_be_bytes());
        handle_one(&close, &mut handles, &mut next);
        assert_eq!(handle_one(&opendir(1001), &mut handles, &mut next).unwrap()[0], HANDLE);
    }
}
