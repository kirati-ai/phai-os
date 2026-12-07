//! A Desktop's view of the office's shared folders (docs/link.md, "โฟลเดอร์ที่แชร์ผ่าน phai-link",
//! ฉ2): at an office sign-in the person's shares are mounted at /run/phai-office/<login> with
//! Phai's own FUSE (phai-fuse), one folder per share; each request of the kernel goes to the
//! Server over phai-link as the token's person, and the Server's kernel checks their rights. At
//! logout (`office-sign-out`) it is unmounted and the Server drops the token.
//!
//! What if:
//! - the Server is away: the request waits for one connection (3 s an address), then fails with
//!   EHOSTDOWN, and for 10 s more requests fail at once rather than each waiting;
//! - the link was closed while idle (the Server ends them after 15 minutes): one older than 10
//!   minutes is not used again; one that breaks under a request that may be asked twice (stat,
//!   list, read, write, truncate, touch) is asked again on a new link; a make, remove or rename
//!   is not (it may have been done): EIO;
//! - the token ran out (24 h) or the account was turned off: EACCES, said in the log; the next
//!   sign-in gives a new token to the same mount;
//! - phaid starts again (supervise-daemon): the mounts it served are dead; at start each one in
//!   /run/phai-office/.tokens is mounted again (the old one let go first);
//! - signed in twice: the mount stays, with the new token;
//! - the machine leaves its office: every mount goes;
//! - a share named as a folder that cannot be made at the top: making, removing or renaming at
//!   the top is refused (EACCES): the shares are the Server's to make.

#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use crate::desk::{self, Desk};
use phai_fuse::{Attr, PathFs};
use phai_json::Value;
use phai_link::files::{self, Op, Reply};
use phai_link::noise::Rng;
use phai_link::office::Link;
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const TOP: &str = "/run/phai-office";
const TOKENS: &str = "/run/phai-office/.tokens";

const EIO: i32 = 5;
const EACCES: i32 = 13;
const EHOSTDOWN: i32 = 112;
/// One request to the Server, at most.
const ASK_SECONDS: u64 = 30;
/// A link unused this long is not used again (the Server closes them at 15 minutes).
const STALE: Duration = Duration::from_secs(10 * 60);
/// After the Server could not be reached, requests fail at once this long.
const AWAY: Duration = Duration::from_secs(10);

/// The mount's side of the link: the kernel's requests as the Server's.
pub struct Relay {
    pub login: String,
    pub token: Arc<Mutex<String>>,
    link: Option<(Link<TcpStream>, Instant)>,
    shares: Vec<String>,
    /// Whose the list of shares is (`LOGIN.shares`, for ไฟล์); None: not written (tests).
    owner: Option<(u32, u32)>,
    away_until: Option<Instant>,
    since: i64,
    rng: Rng,
}

fn from_link(a: files::Attr) -> Attr {
    Attr { dir: a.dir, size: a.size, mtime: a.mtime, mode: a.mode }
}

/// Whether `op` may be asked twice with the same result.
fn again_is_safe(op: &Op) -> bool {
    matches!(op, Op::Stat { .. } | Op::List { .. } | Op::Read { .. } | Op::Write { .. } | Op::Truncate { .. } | Op::Touch { .. })
}

impl Relay {
    pub fn new(login: &str, token: Arc<Mutex<String>>, rng: Rng) -> Relay {
        Relay { login: login.into(), token, link: None, shares: vec![], owner: None, away_until: None, since: crate::link::now() as i64, rng }
    }

    /// The shares are written for ไฟล์ to show, as the person's (uid, gid).
    pub fn written_for(mut self, uid: u32, gid: u32) -> Relay {
        self.owner = Some((uid, gid));
        self
    }

    /// A session opened now (to learn the shares), if the Server answers.
    pub fn open_now(&mut self) {
        let _ = self.open();
    }

    /// A file session with the Server, opened if there is none.
    fn open(&mut self) -> Result<&mut Link<TcpStream>, i32> {
        if self.link.as_ref().is_some_and(|(_, t)| t.elapsed() > STALE) {
            self.link = None;
        }
        if self.link.is_none() {
            if self.away_until.is_some_and(|t| Instant::now() < t) {
                return Err(EHOSTDOWN);
            }
            let d = Desk::machine();
            let kept = desk::read_kept(&d).map_err(|_| EHOSTDOWN)?;
            let token = self.token.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let req = Value::object([("do", Value::from("files")), ("token", Value::from(token.as_str()))]);
            let (link, sock, v) = match desk::talk(&d, &kept, &req, self.rng) {
                Ok(t) => t,
                Err(e) => {
                    eprintln!("phaid: {}'s shares: the Server is away ({e:?})", self.login);
                    self.away_until = Some(Instant::now() + AWAY);
                    return Err(EHOSTDOWN);
                }
            };
            if v.get("ok").and_then(Value::as_bool) != Some(true) {
                let why = v.get("why").and_then(Value::as_str).unwrap_or("?");
                eprintln!("phaid: {}'s shares: the Server refused the session ({why}); signing in again gives a new token", self.login);
                return Err(EACCES);
            }
            let listed: Vec<(String, String)> = v
                .get("shares")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|s| {
                            let n = s.get("name").and_then(Value::as_str)?;
                            let d = s.get("display").and_then(Value::as_str).unwrap_or(n);
                            Some((n.to_string(), d.to_string()))
                        })
                        .filter(|(n, _)| files::parts(n).is_some_and(|p| p.len() == 1))
                        .take(4096)
                        .collect()
                })
                .unwrap_or_default();
            self.shares = listed.iter().map(|s| s.0.clone()).collect();
            #[cfg(target_os = "linux")]
            if let Some((uid, gid)) = self.owner {
                mounts::write_shares(&self.login, uid, gid, &listed);
            }
            let _ = sock.set_read_timeout(Some(Duration::from_secs(ASK_SECONDS)));
            let _ = sock.set_write_timeout(Some(Duration::from_secs(ASK_SECONDS)));
            self.away_until = None;
            self.link = Some((link, Instant::now()));
        }
        let (link, used) = self.link.as_mut().expect("opened above");
        *used = Instant::now();
        Ok(link)
    }

    /// `op` asked of the Server; its answer, or an errno.
    fn ask(&mut self, op: Op) -> Result<Reply, i32> {
        let bytes = op.encode();
        for _ in 0..2 {
            let link = self.open()?;
            match link.send(&bytes).and_then(|_| link.recv()) {
                Ok(m) => {
                    return match Reply::decode(&op, &m) {
                        Some(Reply::Err(e)) => Err(e),
                        Some(r) => Ok(r),
                        None => {
                            self.link = None;
                            Err(EIO)
                        }
                    };
                }
                Err(_) => {
                    // broken (the Server ended it, or the network): a new link, if it is safe
                    self.link = None;
                    if !again_is_safe(&op) {
                        return Err(EIO);
                    }
                }
            }
        }
        Err(EHOSTDOWN)
    }

    fn done(&mut self, op: Op) -> Result<(), i32> {
        self.ask(op).map(|_| ())
    }
}

/// Whether `path` is the top or a share itself: made and removed by the Server only.
fn at_top(path: &str) -> bool {
    !path.contains('/')
}

impl PathFs for Relay {
    fn stat(&mut self, path: &str) -> Result<Attr, i32> {
        if path.is_empty() {
            return Ok(Attr { dir: true, size: 0, mtime: self.since, mode: 0o755 });
        }
        match self.ask(Op::Stat { path: path.into() })? {
            Reply::Attr(a) => Ok(from_link(a)),
            _ => Err(EIO),
        }
    }

    fn list(&mut self, path: &str, from: u32) -> Result<(Vec<(String, Attr)>, bool), i32> {
        if path.is_empty() {
            // the shares, as the Server said when the session opened
            self.open()?;
            let dir = Attr { dir: true, size: 0, mtime: self.since, mode: 0o755 };
            return Ok((self.shares.iter().skip(from as usize).map(|s| (s.clone(), dir)).collect(), false));
        }
        match self.ask(Op::List { path: path.into(), from })? {
            Reply::List { entries, more } => Ok((entries.into_iter().map(|(n, a)| (n, from_link(a))).collect(), more)),
            _ => Err(EIO),
        }
    }

    fn read(&mut self, path: &str, at: u64, len: u32) -> Result<Vec<u8>, i32> {
        match self.ask(Op::Read { path: path.into(), at, len: len.min(files::MAX_DATA as u32) })? {
            Reply::Data(d) => Ok(d),
            _ => Err(EIO),
        }
    }

    fn write(&mut self, path: &str, at: u64, data: &[u8]) -> Result<u32, i32> {
        let data = &data[..data.len().min(files::MAX_DATA)];
        match self.ask(Op::Write { path: path.into(), at, data: data.to_vec() })? {
            Reply::Wrote(n) => Ok(n),
            _ => Err(EIO),
        }
    }

    fn create(&mut self, path: &str, mode: u16) -> Result<(), i32> {
        if at_top(path) {
            return Err(EACCES);
        }
        self.done(Op::Create { path: path.into(), mode })
    }

    fn mkdir(&mut self, path: &str, mode: u16) -> Result<(), i32> {
        if at_top(path) {
            return Err(EACCES);
        }
        self.done(Op::Mkdir { path: path.into(), mode })
    }

    fn unlink(&mut self, path: &str) -> Result<(), i32> {
        if at_top(path) {
            return Err(EACCES);
        }
        self.done(Op::Unlink { path: path.into() })
    }

    fn rmdir(&mut self, path: &str) -> Result<(), i32> {
        if at_top(path) {
            return Err(EACCES);
        }
        self.done(Op::Rmdir { path: path.into() })
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), i32> {
        if at_top(from) || at_top(to) {
            return Err(EACCES);
        }
        self.done(Op::Rename { from: from.into(), to: to.into() })
    }

    fn truncate(&mut self, path: &str, size: u64) -> Result<(), i32> {
        self.done(Op::Truncate { path: path.into(), size })
    }

    fn touch(&mut self, path: &str, mtime: i64) -> Result<(), i32> {
        self.done(Op::Touch { path: path.into(), mtime })
    }
}

/// The shares' file: `name<TAB>shown name` a line (tabs and line ends in a name made spaces).
fn shares_text(shares: &[(String, String)]) -> String {
    let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
    shares.iter().map(|(n, d)| format!("{}\t{}\n", clean(n), clean(d))).collect()
}

/// Where `login`'s shares are mounted.
pub fn target(login: &str) -> String {
    format!("{TOP}/{login}")
}

/// The token file's text: `uid gid token`.
fn token_text(uid: u32, gid: u32, token: &str) -> String {
    format!("{uid} {gid} {token}\n")
}

fn parse_token(text: &str) -> Option<(u32, u32, String)> {
    let mut w = text.split_whitespace();
    let (uid, gid, token) = (w.next()?.parse().ok()?, w.next()?.parse().ok()?, w.next()?);
    (w.next().is_none() && token.len() <= 128 && token.bytes().all(|b| b.is_ascii_hexdigit())).then(|| (uid, gid, token.to_string()))
}

#[cfg(target_os = "linux")]
mod mounts {
    use super::*;
    use std::collections::HashMap;
    use std::os::unix::fs::{chown, DirBuilderExt, OpenOptionsExt, PermissionsExt};

    /// `TOP/LOGIN.shares`, the person's own (0600): `name<TAB>shown name` a line, for ไฟล์'s side
    /// pane, which reads it rather than asking the Server (a Server away never holds ไฟล์ up).
    pub fn write_shares(login: &str, uid: u32, gid: u32, shares: &[(String, String)]) {
        let path = format!("{TOP}/{login}.shares");
        let text = shares_text(shares);
        if std::fs::read_to_string(&path).is_ok_and(|t| t == text) {
            return;
        }
        let tmp = format!("{path}.new");
        let wrote = (|| -> std::io::Result<()> {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
            f.write_all(text.as_bytes())?;
            chown(&tmp, Some(uid), Some(gid))?;
            std::fs::rename(&tmp, &path)
        })();
        if let Err(e) = wrote {
            eprintln!("phaid: {path}: {e}");
        }
    }

    /// login -> its token, shared with the mount's relay
    static MOUNTS: Mutex<Option<HashMap<String, Arc<Mutex<String>>>>> = Mutex::new(None);

    fn mounts() -> std::sync::MutexGuard<'static, Option<HashMap<String, Arc<Mutex<String>>>>> {
        MOUNTS.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn keep_token(login: &str, uid: u32, gid: u32, token: &str) -> std::io::Result<()> {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(TOKENS)?;
        std::fs::set_permissions(TOKENS, std::fs::Permissions::from_mode(0o700))?;
        let path = format!("{TOKENS}/{login}");
        let tmp = format!("{path}.new");
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
            f.write_all(token_text(uid, gid, token).as_bytes())?;
        }
        std::fs::rename(tmp, path)
    }

    pub fn start(login: &str, uid: u32, gid: u32, token: &str) -> Option<String> {
        if !phai_directory::good_name(login) || uid == 0 {
            return None;
        }
        if let Err(e) = keep_token(login, uid, gid, token) {
            eprintln!("phaid: {TOKENS}/{login}: {e}");
        }
        let mut m = mounts();
        let map = m.get_or_insert_with(HashMap::new);
        if let Some(t) = map.get(login) {
            // mounted already: the new token from now on, and the old one for the Server to drop
            let old = std::mem::replace(&mut *t.lock().unwrap_or_else(|e| e.into_inner()), token.to_string());
            return (old != token).then_some(old);
        }
        let target = target(login);
        let made = std::fs::DirBuilder::new().recursive(true).mode(0o755).create(TOP).and_then(|_| std::fs::set_permissions(TOP, std::fs::Permissions::from_mode(0o755)));
        // a dead mount from before (phaid started again) is let go before the folder is looked at
        let _ = phai_fuse::dev::unmount(&target);
        let made = made.and_then(|_| match std::fs::DirBuilder::new().mode(0o700).create(&target) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
            r => r,
        });
        let made = made.and_then(|_| chown(&target, Some(uid), Some(gid)));
        if let Err(e) = made {
            eprintln!("phaid: {target}: {e}");
            return None;
        }
        // the kernel's FUSE is a module, loaded the first time it is wanted (not at every boot)
        if !std::path::Path::new("/dev/fuse").exists() {
            let _ = std::process::Command::new("modprobe").args(["-q", "fuse"]).status();
        }
        let dev = match phai_fuse::dev::mount_at(&target, "phai-office", uid, gid) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("phaid: mounting {login}'s shares at {target}: {e}");
                return None;
            }
        };
        let shared = Arc::new(Mutex::new(token.to_string()));
        map.insert(login.to_string(), shared.clone());
        let login = login.to_string();
        eprintln!("phaid: {login}'s shares mounted at {target}");
        std::thread::spawn(move || {
            let mut relay = Relay::new(&login, shared.clone(), crate::link::urandom).written_for(uid, gid);
            // the shares learnt at once, so ไฟล์ can show them before anything is opened
            relay.open_now();
            let mut server = phai_fuse::Server::new(relay, uid, gid, files::MAX_DATA as u32);
            if let Err(e) = phai_fuse::dev::serve(&dev, &mut server) {
                eprintln!("phaid: {login}'s shares: {e}");
            }
            // ended (unmounted): off the list, unless a newer mount took its place
            let mut m = mounts();
            if let Some(map) = m.as_mut() {
                if map.get(&login).is_some_and(|t| Arc::ptr_eq(t, &shared)) {
                    map.remove(&login);
                }
            }
            eprintln!("phaid: {login}'s shares at {} let go", super::target(&login));
        });
        None
    }

    pub fn stop(login: &str) -> Option<String> {
        if !phai_directory::good_name(login) {
            return None;
        }
        let token = mounts().as_mut().and_then(|m| m.remove(login)).map(|t| t.lock().unwrap_or_else(|e| e.into_inner()).clone());
        let target = target(login);
        if phai_fuse::dev::unmount(&target).is_ok() {
            eprintln!("phaid: {login}'s shares unmounted");
        }
        let _ = std::fs::remove_dir(&target);
        let _ = std::fs::remove_file(format!("{target}.shares"));
        let file = format!("{TOKENS}/{login}");
        let kept = std::fs::read_to_string(&file).ok().and_then(|t| parse_token(&t)).map(|t| t.2);
        let _ = std::fs::remove_file(&file);
        token.or(kept)
    }

    pub fn stop_all() -> Vec<String> {
        let mut logins: Vec<String> = mounts().as_ref().map(|m| m.keys().cloned().collect()).unwrap_or_default();
        if let Ok(rd) = std::fs::read_dir(TOKENS) {
            logins.extend(rd.flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| phai_directory::good_name(n)));
        }
        logins.sort();
        logins.dedup();
        logins.into_iter().filter_map(|l| stop(&l)).collect()
    }

    pub fn restore() {
        let Ok(rd) = std::fs::read_dir(TOKENS) else { return };
        for e in rd.flatten().take(256) {
            let Ok(login) = e.file_name().into_string() else { continue };
            if !phai_directory::good_name(&login) {
                continue;
            }
            match std::fs::read_to_string(e.path()).ok().and_then(|t| parse_token(&t)) {
                Some((uid, gid, token)) => {
                    start(&login, uid, gid, &token);
                }
                None => {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }
}

/// `login`'s shares mounted (or, mounted already, given the new token: the old one is answered,
/// for the Server to drop).
pub fn start(login: &str, uid: u32, gid: u32, token: &str) -> Option<String> {
    #[cfg(target_os = "linux")]
    return mounts::start(login, uid, gid, token);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (login, uid, gid, token);
        None
    }
}

/// `login`'s shares unmounted; the token they had, to tell the Server.
pub fn stop(login: &str) -> Option<String> {
    #[cfg(target_os = "linux")]
    return mounts::stop(login);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = login;
        None
    }
}

/// Every mount let go (the machine left its office); their tokens.
pub fn stop_all() -> Vec<String> {
    #[cfg(target_os = "linux")]
    return mounts::stop_all();
    #[cfg(not(target_os = "linux"))]
    Vec::new()
}

/// At phaid's start: the mounts of the people still signed in, mounted again.
pub fn restore() {
    #[cfg(target_os = "linux")]
    mounts::restore();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_files() {
        let t = "ab".repeat(32);
        assert_eq!(parse_token(&token_text(1001, 1001, &t)), Some((1001, 1001, t.clone())));
        assert_eq!(parse_token("1001 1001"), None);
        assert_eq!(parse_token("x 1001 ab"), None);
        assert_eq!(parse_token(&format!("1 2 {t} more")), None);
        assert_eq!(parse_token("1 2 ../../etc"), None, "only hex");
        assert_eq!(target("somchai"), "/run/phai-office/somchai");
        assert_eq!(shares_text(&[("docs".into(), "เอกสาร".into()), ("a".into(), "x\ty\nz".into())]), "docs\tเอกสาร\na\tx y z\n");
        assert!(at_top("") && at_top("งาน") && !at_top("งาน/a.txt"));
        assert!(again_is_safe(&Op::Read { path: "a/b".into(), at: 0, len: 1 }) && !again_is_safe(&Op::Rename { from: "a/b".into(), to: "a/c".into() }));
    }

    /// The top of the mount: the shares as folders; nothing made or removed there.
    #[test]
    fn the_top_is_the_servers() {
        let mut r = Relay::new("somchai", Arc::new(Mutex::new(String::new())), crate::link::urandom);
        let top = r.stat("").unwrap();
        assert!(top.dir);
        assert_eq!(r.mkdir("ใหม่", 0o755), Err(EACCES));
        assert_eq!(r.create("ไฟล์", 0o644), Err(EACCES));
        assert_eq!(r.unlink("งาน"), Err(EACCES));
        assert_eq!(r.rename("งาน/a", "b"), Err(EACCES));
    }
}
