//! `phai-smb`: Phai's file sharing server (docs/smb.md).
//!
//!   phai-smb [--listen ADDR] [--port N] [--users FILE] [--name NAME] [--directory FILE] [--encrypt]
//!            [--workgroup NAME] [--no-wsd]
//!       --no-wsd: no WS-Discovery (UDP 3702, TCP 5357), for Windows' Network; WORKGROUP unless --workgroup
//!       listen (port 445 on every address) and serve each client in a thread of its own;
//!       --encrypt: every session sealed (SMB 3; clients that cannot are refused)
//!   phai-smb --hash
//!       reads a password from the first line of stdin and prints its NT hash, for a line
//!       `name:hash` of the users file
//!
//! The users file (/etc/phai/smb-users, root only): one person a line, `name:nthash` (32 hex
//! digits); `#` starts a comment. Only the people in it may sign in; there is no guest.
//! The shares and who may use them: Phai Directory's file (/var/lib/phai/directory.json; its
//! shares are read at start, each person's right when they connect to one); each person works
//! as their Linux account (/etc/passwd, /etc/group), so the folders' own rights hold.
//! It runs on Windows too, for testing against Windows' own client on another port.

use phai_smb::conn::{Config, Connection, Out};
use phai_smb::share::{Access, ShareDef};
use phai_smb::wire;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[cfg(unix)]
mod wsd_net;

/// Random bytes from the operating system.
fn random(b: &mut [u8]) {
    #[cfg(unix)]
    {
        std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(b)).expect("/dev/urandom");
    }
    #[cfg(windows)]
    {
        #[link(name = "advapi32")]
        extern "system" {
            #[link_name = "SystemFunction036"]
            fn rtl_gen_random(buf: *mut u8, len: u32) -> u8;
        }
        // SAFETY: the buffer is valid for b.len() bytes
        let ok = unsafe { rtl_gen_random(b.as_mut_ptr(), b.len() as u32) };
        assert!(ok != 0, "RtlGenRandom");
    }
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

/// The users file read; a broken line is said and left out, never guessed.
fn users(text: &str) -> HashMap<String, [u8; 16]> {
    let mut u = HashMap::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match line.rsplit_once(':').and_then(|(name, h)| Some((name.trim(), <[u8; 16]>::try_from(unhex(h.trim())?).ok()?))) {
            Some((name, h)) if phai_sys::login::typed(name).is_some() => {
                u.extend(phai_sys::login::typed(name).map(|n| (n, h)));
            }
            _ => eprintln!("phai-smb: users file line {}: not name:32-hex-digits, left out", n + 1),
        }
    }
    u
}

/// The server's GUID: kept in /var/lib/phai-smb/guid so clients see the same server every start. (Until 2026-12-31 in /etc/phai/smb-guid,
/// read still; a door to the network has no business writing in /etc, and หนามไผ่'s `system` thorn does not let it.)
fn guid() -> [u8; 16] {
    let mut g = [0u8; 16];
    #[cfg(target_os = "linux")]
    {
        const DIR: &str = "/var/lib/phai-smb";
        let path = format!("{DIR}/guid");
        for p in [path.as_str(), "/etc/phai/smb-guid"] {
            if let Some(b) = std::fs::read_to_string(p).ok().and_then(|t| unhex(t.trim())).and_then(|v| <[u8; 16]>::try_from(v).ok()) {
                return b;
            }
        }
        random(&mut g);
        use std::os::unix::fs::DirBuilderExt;
        let _ = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(DIR);
        if let Err(e) = std::fs::write(&path, phai_crypto::hex(&g) + "\n") {
            eprintln!("phai-smb: {path}: {e}: a new GUID at the next start");
        }
        return g;
    }
    #[allow(unreachable_code)]
    {
        random(&mut g);
        g
    }
}

fn hostname() -> String {
    std::env::var("COMPUTERNAME").ok().or_else(|| std::fs::read_to_string("/etc/hostname").ok()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| "phai".into())
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

/// One client, until it goes, stays silent for 15 minutes, or breaks the protocol.
fn serve(mut s: std::net::TcpStream, cfg: Arc<Config>) {
    let peer = s.peer_addr().map(|a| a.to_string()).unwrap_or_default();
    let _ = s.set_read_timeout(Some(Duration::from_secs(15 * 60)));
    let _ = s.set_nodelay(true);
    let mut c = Connection::new(cfg, random);
    c.peer = s.peer_addr().ok().map(|a| a.ip());
    c.clock = up_secs;
    eprintln!("phai-smb: {peer}: connected");
    loop {
        // a watched folder's changes are answered as they come, between the client's messages
        match wait(&s, c.watch_fd()) {
            Wait::Message => {}
            Wait::Changes => {
                c.changes();
                if !send_all(&mut s, &mut c) {
                    break;
                }
                continue;
            }
            Wait::Silent => {
                eprintln!("phai-smb: {peer}: gone (silent 15 minutes)");
                break;
            }
        }
        let mut head = [0u8; 4];
        if let Err(e) = s.read_exact(&mut head) {
            eprintln!("phai-smb: {peer}: gone ({})", e.kind());
            break;
        }
        let n = match wire::frame_len(head) {
            Ok(n) => n,
            Err(e) => {
                eprintln!("phai-smb: {peer}: {e:?}, closed");
                break;
            }
        };
        let mut msg = vec![0u8; n];
        if s.read_exact(&mut msg).is_err() {
            break;
        }
        let out = c.handle(&msg);
        for e in c.events.drain(..) {
            eprintln!("phai-smb: {peer}: {e}");
        }
        if std::mem::take(&mut c.slow) {
            std::thread::sleep(Duration::from_secs(1));
        }
        match out {
            Out::Send(r) => {
                if s.write_all(&wire::frame(&r)).is_err() {
                    break;
                }
            }
            Out::Nothing => {}
            Out::Close => {
                eprintln!("phai-smb: {peer}: the protocol broken, closed");
                break;
            }
        }
        // a CANCEL or a CLOSE answers a waiting CHANGE_NOTIFY too
        if !send_all(&mut s, &mut c) {
            break;
        }
    }
}

/// The messages the connection has ready apart from its answers; false when the client is gone.
fn send_all(s: &mut std::net::TcpStream, c: &mut Connection) -> bool {
    c.outgoing().iter().all(|m| s.write_all(&wire::frame(m)).is_ok())
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
enum Wait {
    Message,
    Changes,
    Silent,
}

/// Until the client sends something or a watched folder changes (with no folder watched, the
/// socket's own read waits, with its 15-minute timeout).
#[cfg(target_os = "linux")]
fn wait(s: &std::net::TcpStream, watch: Option<i32>) -> Wait {
    use std::os::fd::AsRawFd;
    #[repr(C)]
    struct PollFd {
        fd: i32,
        events: i16,
        revents: i16,
    }
    extern "C" {
        fn poll(fds: *mut PollFd, n: u64, timeout: i32) -> i32;
    }
    let Some(w) = watch else { return Wait::Message };
    // POLLIN; a closed or broken socket shows as readable, and its read says so
    let mut fds = [PollFd { fd: s.as_raw_fd(), events: 1, revents: 0 }, PollFd { fd: w, events: 1, revents: 0 }];
    loop {
        // SAFETY: two live pollfd structures
        let n = unsafe { poll(fds.as_mut_ptr(), 2, 15 * 60 * 1000) };
        if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
            continue;
        }
        return match n {
            0 => Wait::Silent,
            _ if fds[0].revents != 0 || n < 0 => Wait::Message,
            _ => Wait::Changes,
        };
    }
}

#[cfg(not(target_os = "linux"))]
fn wait(_s: &std::net::TcpStream, _watch: Option<i32>) -> Wait {
    Wait::Message
}

fn run(args: &[String]) -> Result<(), String> {
    if args.iter().any(|a| a == "--hash") {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).map_err(|e| e.to_string())?;
        println!("{}", phai_crypto::hex(&phai_smb::ntlm::nt_hash(line.trim_end_matches(['\r', '\n']))));
        return Ok(());
    }
    let port: u16 = arg(args, "--port").and_then(|p| p.parse().ok()).unwrap_or(445);
    let path = arg(args, "--users").unwrap_or_else(|| "/etc/phai/smb-users".into());
    let name = arg(args, "--name").unwrap_or_else(hostname);
    let dpath = arg(args, "--directory").unwrap_or_else(|| "/var/lib/phai/directory.json".into());
    let encrypt = args.iter().any(|a| a == "--encrypt");
    let (guid, locks, tries) = (guid(), Arc::new(phai_smb::lock::Locks::default()), Arc::new(phai_smb::tries::Tries::default()));
    // what a new connection is given, made again when the users file or the directory changed
    // (a person added, a password changed, a share made in จัดการเซิร์ฟเวอร์) and once a minute
    // (an account that expired); connections already open keep the one they started with
    let build = |seen: &mut Seen| -> Arc<Config> {
        let users_text = std::fs::read_to_string(&path).ok();
        if users_text.is_none() {
            eprintln!("phai-smb: {path}: none yet, no one can sign in");
        }
        let dir = std::fs::read_to_string(&dpath).ok().and_then(|t| phai_directory::Directory::parse(&t).ok()).unwrap_or_default();
        let (users, shares) = people_and_shares(users_text.as_deref(), &dir, now_secs());
        *seen = Seen::now(&path, &dpath);
        Arc::new(Config { name: name.clone(), guid, users, shares, access: access(&dpath, dir), ids: Box::new(ids), locks: locks.clone(), tries: tries.clone(), encrypt })
    };
    let mut seen = Seen::now(&path, &dpath);
    let mut cfg = build(&mut seen);
    eprintln!("phai-smb: {} shares from {dpath}", cfg.shares.len());
    let listener = match arg(args, "--listen") {
        Some(a) => std::net::TcpListener::bind((a.as_str(), port)),
        None => std::net::TcpListener::bind(("::", port)).or_else(|_| std::net::TcpListener::bind(("0.0.0.0", port))),
    }
    .map_err(|e| format!("port {port}: {e}"))?;
    eprintln!("phai-smb: {name} listening on port {port}, {} people may sign in{}", cfg.users.len(), if cfg.encrypt { ", every session sealed" } else { "" });
    // Windows' Network finds it (WS-Discovery, docs/smb.md ส6); --no-wsd for a second server on
    // another port, as the tests run
    #[cfg(unix)]
    if !args.iter().any(|a| a == "--no-wsd") {
        let me = phai_smb::wsd::Device { address: phai_smb::wsd::urn(&guid), name: name.clone(), workgroup: arg(args, "--workgroup").unwrap_or_else(|| "WORKGROUP".into()), version: env!("CARGO_PKG_VERSION").into(), instance: now_secs() };
        wsd_net::start(me, random);
    }
    let live = Arc::new(AtomicUsize::new(0));
    for s in listener.incoming() {
        let Ok(s) = s else { continue };
        if seen.changed(&path, &dpath) {
            cfg = build(&mut seen);
            eprintln!("phai-smb: read again: {} people may sign in, {} shares", cfg.users.len(), cfg.shares.len());
        }
        // at most 200 clients at once; more are turned away, not queued without end
        if live.load(Ordering::SeqCst) >= 200 {
            continue;
        }
        let (cfg, live) = (cfg.clone(), live.clone());
        live.fetch_add(1, Ordering::SeqCst);
        std::thread::spawn(move || {
            // a panic in one connection ends that connection only
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| serve(s, cfg)));
            live.fetch_sub(1, Ordering::SeqCst);
        });
    }
    Ok(())
}

/// The modification times of the users file and the directory, and when they were read.
struct Seen {
    users: Option<std::time::SystemTime>,
    dir: Option<std::time::SystemTime>,
    at: std::time::Instant,
}

impl Seen {
    fn now(users: &str, dir: &str) -> Seen {
        let m = |p: &str| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        Seen { users: m(users), dir: m(dir), at: std::time::Instant::now() }
    }

    fn changed(&self, users: &str, dir: &str) -> bool {
        let n = Seen::now(users, dir);
        n.users != self.users || n.dir != self.dir || self.at.elapsed() >= Duration::from_secs(60)
    }
}

/// Seconds since the first call: a clock set back or forward (NTP) neither holds nor frees anyone.
fn up_secs() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_secs()
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Who may sign in and the shares, from the users file and the directory: a person the
/// directory knows who may not sign in now (turned off, expired) is left out, so their old
/// password opens nothing; a name only in the users file (a machine without a directory yet)
/// is kept.
fn people_and_shares(users_text: Option<&str>, dir: &phai_directory::Directory, now: u64) -> (HashMap<String, [u8; 16]>, Vec<ShareDef>) {
    let mut u = users(users_text.unwrap_or(""));
    u.retain(|login, _| !dir.people.contains_key(login) || dir.active(login, now));
    let shares = dir.shares.values().map(|s| ShareDef { name: s.name.clone(), dir: s.dir.clone().into(), remark: s.display.clone() }).collect();
    (u, shares)
}

/// Each person's right in a share: the directory's as it is when they connect (read again when it changed).
fn access(dpath: &str, dir: phai_directory::Directory) -> Box<dyn Fn(&str, &str) -> Access + Send + Sync> {
    let dpath = dpath.to_string();
    let kept = std::sync::Mutex::new((std::time::SystemTime::UNIX_EPOCH, dir));
    Box::new(move |user: &str, share: &str| {
        let mut k = kept.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(m) = std::fs::metadata(&dpath).and_then(|m| m.modified()) {
            if m != k.0 {
                if let Some(d) = std::fs::read_to_string(&dpath).ok().and_then(|t| phai_directory::Directory::parse(&t).ok()) {
                    *k = (m, d);
                }
            }
        }
        match k.1.access(user, share, "", now_secs()) {
            phai_directory::Level::Read => Access::Read,
            phai_directory::Level::ReadWrite | phai_directory::Level::Manage => Access::Write,
            _ => Access::None,
        }
    })
}

/// A person's Linux ids: their uid and gid, and every group that names them (the office's
/// nesting is written out there by phaid).
fn ids(user: &str) -> Option<(u32, u32, Vec<u32>)> {
    let passwd = std::fs::read_to_string("/etc/passwd").ok()?;
    let f: Vec<&str> = passwd.lines().find(|l| l.split(':').next() == Some(user))?.split(':').collect();
    let (uid, gid) = (f.get(2)?.parse().ok()?, f.get(3)?.parse().ok()?);
    let group = std::fs::read_to_string("/etc/group").unwrap_or_default();
    let mut groups: Vec<u32> = vec![gid];
    groups.extend(group.lines().filter(|l| l.split(':').nth(3).is_some_and(|m| m.split(',').any(|x| x == user))).filter_map(|l| l.split(':').nth(2)?.parse::<u32>().ok()));
    groups.dedup();
    Some((uid, gid, groups))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("phai-smb: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_users_file() {
        let u = super::users("# who may sign in\nSomchai:a4f49c406510bdcab6824ee7c30fd852\n\nbroken line\nx:12\n");
        assert_eq!(u.len(), 1);
        assert!(u.contains_key("somchai"));
    }

    #[test]
    fn a_person_turned_off_signs_in_no_more() {
        let mut dir = phai_directory::Directory::default();
        let person = |login: &str, enabled: bool, expires: Option<u64>| phai_directory::Person { login: login.into(), display: login.into(), uid: 1000, enabled, expires, must_change: false, password: None };
        dir.people.insert("somchai".into(), person("somchai", true, None));
        dir.people.insert("malee".into(), person("malee", false, None));
        dir.people.insert("old".into(), person("old", true, Some(100)));
        let text = "somchai:a4f49c406510bdcab6824ee7c30fd852\nmalee:a4f49c406510bdcab6824ee7c30fd852\nold:a4f49c406510bdcab6824ee7c30fd852\nlocal:a4f49c406510bdcab6824ee7c30fd852\n";
        let (u, shares) = super::people_and_shares(Some(text), &dir, 200);
        let mut names: Vec<&str> = u.keys().map(String::as_str).collect();
        names.sort();
        assert_eq!(names, ["local", "somchai"], "malee is turned off, old expired at 100; local is only in the file");
        assert!(shares.is_empty());
        // before old's account ended
        assert!(super::people_and_shares(Some(text), &dir, 50).0.contains_key("old"));
        // no users file yet: nobody, and no error
        assert!(super::people_and_shares(None, &dir, 50).0.is_empty());
    }
}
