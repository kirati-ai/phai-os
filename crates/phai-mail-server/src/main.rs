//! `phai-mail-server serve`: the office's mail server (docs/mail.md): mail taken in on port 25 (SMTP),
//! read on 143 (IMAP with STARTTLS) and 993 (IMAP in TLS), sent by the office's people on 587
//! (submission with STARTTLS) and 465 (in TLS), and sent out from the queue when `send-out = yes`. Starts as root to take the ports,
//! becomes its own user `phai-mail` (the user keeps the role's first name, as phai-dhcp-server's is phai-dhcp; with the `shadow` group, to see who is closed) before the
//! first connection, and answers each connection in a thread of its own, at most 100 at once
//! and 10 waiting from one address (phai-ssh's guard). Every 2 s the settings, the people
//! (passwd, group, shadow) and the certificate are looked at again when their files changed.
//!
//! `phai-mail-server send --to ADDRESS [--from ADDRESS] [--server HOST:PORT] [--starttls | --tls]
//! [--user NAME]`: a message from standard input given to a server, for trying the role (no swaks
//! on the CD). `--tls` is TLS from the start (465); `--user` logs in (AUTH PLAIN) with the password
//! in the environment's PHAI_MAIL_PASSWORD (never on the command line, where `ps` shows it).

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some("serve") if args.len() == 1 => linux::serve(),
        Some("send") => send(&args[1..]),
        Some("mx") if args.len() == 2 => mx(&args[1]),
        Some("--version") => {
            println!("phai-mail-server {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        _ => {
            eprintln!("usage: phai-mail-server serve\n       phai-mail-server send --to ADDRESS [--from ADDRESS] [--server HOST:PORT] [--starttls | --tls] [--user NAME] < MESSAGE\n       phai-mail-server mx DOMAIN");
            return ExitCode::from(2);
        }
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("phai-mail-server: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Where a domain's mail would go, as the queue sees it: the MX hosts in order and their addresses.
fn mx(domain: &str) -> Result<(), String> {
    use phai_mail_server::resolve::{self, Mx};
    let servers = resolve::nameservers(&std::fs::read_to_string("/etc/resolv.conf").unwrap_or_default());
    println!("name servers: {servers:?}");
    match resolve::mx(&servers, domain)? {
        Mx::Hosts(h) => {
            for host in h {
                println!("{host} {:?}", resolve::addresses(&servers, &host));
            }
        }
        Mx::NoDomain => println!("{domain}: no such domain (mail to it fails at once)"),
        Mx::NoMail => println!("{domain}: takes no mail (null MX, RFC 7505)"),
    }
    Ok(())
}

/// The client side, enough to try a server: EHLO, (STARTTLS,) MAIL, RCPT, DATA with dots
/// doubled and bare line ends made CRLF, QUIT. Every reply is printed.
fn send(args: &[String]) -> Result<(), String> {
    use std::io::Read;
    let mut to = Vec::new();
    let mut from = String::new();
    let mut server = "127.0.0.1:25".to_string();
    let mut starttls = false;
    let mut implicit = false;
    let mut user: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let next = || args.get(i + 1).cloned().ok_or(format!("{} needs a value", args[i]));
        match args[i].as_str() {
            "--to" => to.push(next()?),
            "--from" => from = next()?,
            "--server" => server = next()?,
            "--starttls" | "--tls" => {
                if args[i] == "--tls" {
                    implicit = true;
                } else {
                    starttls = true;
                }
                i += 1;
                continue;
            }
            "--user" => user = Some(next()?),
            a => return Err(format!("unknown: {a}")),
        }
        i += 2;
    }
    if to.is_empty() {
        return Err("--to is needed".into());
    }
    let mut text = Vec::new();
    std::io::stdin().read_to_end(&mut text).map_err(|e| e.to_string())?;
    let mut body = String::new();
    for l in String::from_utf8_lossy(&text).lines() {
        if l.starts_with('.') {
            body.push('.');
        }
        body += l.trim_end_matches('\r');
        body += "\r\n";
    }
    let utf8 = !from.is_ascii() || to.iter().any(|t| !t.is_ascii());
    let s = std::net::TcpStream::connect(&server).map_err(|e| format!("{server}: {e}"))?;
    let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(60)));
    let host = std::fs::read_to_string("/etc/hostname").unwrap_or_default().trim().to_string();
    let host = if host.is_empty() { "phai-mail-send".to_string() } else { host };
    let talk = |io: &mut dyn ReadWrite, line: Option<&str>| -> Result<u16, String> {
        if let Some(l) = line {
            io.write_all(format!("{l}\r\n").as_bytes()).map_err(|e| e.to_string())?;
            println!("> {l}");
        }
        let (code, lines) = reply(io)?;
        for l in &lines {
            println!("< {code} {l}");
        }
        Ok(code)
    };
    let mut plain = s;
    let mut io: Box<dyn ReadWrite> = if starttls || implicit {
        #[cfg(target_os = "linux")]
        {
            if starttls {
                let said = phai_tls::starttls::smtp(&mut plain, &host).map_err(|e| format!("STARTTLS: {e:?}"))?;
                for l in said {
                    println!("< {l}");
                }
            }
            // the server's name checked against this machine's roots and the office's authority
            // (on a Desktop that joined, the office's authority beside its own: บร3)
            let roots = phai_tls::cert::office_roots();
            let name = server.rsplit_once(':').map(|(h, _)| h.trim_matches(['[', ']'])).unwrap_or(&server).to_string();
            let t = phai_tls::Tls::connect(plain, &name, phai_tls::Verify::Roots(roots)).map_err(|e| format!("TLS: {e:?}"))?;
            println!("(TLS 1.3, {name} checked)");
            let mut t: Box<dyn ReadWrite> = Box::new(t);
            if implicit && talk(&mut *t, None)? != 220 {
                return Err("the server did not greet".into());
            }
            t
        }
        #[cfg(not(target_os = "linux"))]
        return Err("--starttls is for Linux".into());
    } else {
        if talk(&mut plain, None)? != 220 {
            return Err("the server did not greet".into());
        }
        Box::new(plain)
    };
    let io = &mut *io;
    if talk(io, Some(&format!("EHLO {host}")))? != 250 {
        return Err("EHLO refused".into());
    }
    if let Some(u) = &user {
        let pass = std::env::var("PHAI_MAIL_PASSWORD").map_err(|_| "--user needs PHAI_MAIL_PASSWORD in the environment".to_string())?;
        let token = phai_mail_server::dsn::b64(format!("\0{u}\0{pass}").as_bytes());
        io.write_all(format!("AUTH PLAIN {token}\r\n").as_bytes()).map_err(|e| e.to_string())?;
        println!("> AUTH PLAIN (hidden)");
        if talk(io, None)? != 235 {
            let _ = talk(io, Some("QUIT"));
            return Err("login refused".into());
        }
    }
    let param = if utf8 { " SMTPUTF8" } else { "" };
    if talk(io, Some(&format!("MAIL FROM:<{from}>{param}")))? != 250 {
        return Err("MAIL refused".into());
    }
    let mut any = false;
    for t in &to {
        any |= talk(io, Some(&format!("RCPT TO:<{t}>")))? == 250;
    }
    if !any {
        let _ = talk(io, Some("QUIT"));
        return Err("no recipient taken".into());
    }
    if talk(io, Some("DATA"))? != 354 {
        return Err("DATA refused".into());
    }
    io.write_all(body.as_bytes()).map_err(|e| e.to_string())?;
    println!("> ({} bytes)", body.len());
    let done = talk(io, Some("."))?;
    let _ = talk(io, Some("QUIT"));
    let _ = io.flush();
    if done == 250 {
        Ok(())
    } else {
        Err(format!("the message was refused ({done})"))
    }
}

trait ReadWrite: std::io::Read + std::io::Write {}
impl<T: std::io::Read + std::io::Write> ReadWrite for T {}

/// A whole reply: its code and the text of each line.
fn reply(io: &mut dyn ReadWrite) -> Result<(u16, Vec<String>), String> {
    let mut lines = Vec::new();
    loop {
        let mut line = Vec::new();
        let mut b = [0u8; 1];
        loop {
            match io.read(&mut b) {
                Ok(0) => return Err("the server closed".into()),
                Ok(_) if b[0] == b'\n' => break,
                Ok(_) => line.push(b[0]),
                Err(e) => return Err(e.to_string()),
            }
            if line.len() > 2048 {
                return Err("a reply line too long".into());
            }
        }
        let l = String::from_utf8_lossy(&line).trim_end().to_string();
        let code: u16 = l.get(..3).and_then(|c| c.parse().ok()).ok_or(format!("not a reply: {l}"))?;
        lines.push(l.get(4..).unwrap_or("").to_string());
        if l.as_bytes().get(3) != Some(&b'-') {
            return Ok((code, lines));
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod linux {
    pub fn serve() -> Result<(), String> {
        Err("phai-mail-server serve runs on Linux".into())
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use phai_mail_server::book::Book;
    use phai_mail_server::client::{self, Client, Outcome};
    use phai_mail_server::imap;
    use phai_mail_server::outbound::{self, Net, Work};
    use phai_mail_server::queue;
    use phai_mail_server::resolve::{self, Mx};
    use phai_mail_server::mailbox::Locks;
    use phai_mail_server::maildir::{self, FsStore};
    use phai_mail_server::settings::Settings;
    use phai_mail_server::smtp::{self, Conn, Ctx, End, Submit};
    use std::collections::HashSet;
    use phai_ssh::guard::{Guard, Refused};
    use std::fs::File;
    use std::io::{self, Read, Write};
    use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
    use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex, RwLock};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    const USER: &str = "phai-mail";
    const SETTINGS: &str = "/etc/phai/mail.conf";
    const DNS_SETTINGS: &str = "/etc/phai/dns.conf";
    const DHCP_SETTINGS: &str = "/etc/phai/dhcp.conf";
    const BOXES: &str = "/var/lib/phai-mail";
    const RUN: &str = "/run/phai-mail-server";
    const STATUS: &str = "/run/phai-mail-server/status";
    const LOG: &str = "/var/log/phai-mail-server.log";
    const LOG_MAX: u64 = 1 << 20;
    /// The mail role's certificate (phaid makes it when the role is turned on, ม4), and the
    /// office's authority after it.
    const TLS_CERT: &str = "/etc/phai/tls/mail.der";
    const TLS_KEY: &str = "/etc/phai/tls/mail.key";
    const TLS_CA: &str = "/etc/phai/tls/ca.der";
    const MAX_CONNECTIONS: usize = 100;
    const WRITE_SECONDS: u64 = 60;
    const HANDSHAKE_SECONDS: u64 = 30;
    /// The files whose change means the settings or the people are read again.
    const WATCHED: [&str; 7] = [SETTINGS, DNS_SETTINGS, DHCP_SETTINGS, "/etc/hostname", "/etc/passwd", "/etc/group", "/etc/shadow"];

    static STOP: AtomicBool = AtomicBool::new(false);

    extern "C" {
        fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
        fn setgroups(n: usize, list: *const u32) -> i32;
        fn setgid(gid: u32) -> i32;
        fn setuid(uid: u32) -> i32;
        fn getuid() -> u32;
    }
    const SIGHUP: i32 = 1;
    const SIGINT: i32 = 2;
    const SIGPIPE: i32 = 13;
    const SIGTERM: i32 = 15;
    extern "C" fn on_stop(_: i32) {
        STOP.store(true, Ordering::SeqCst);
    }
    extern "C" fn ignore(_: i32) {}

    fn now() -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
    }

    fn say(s: &str) {
        eprintln!("{} phai-mail-server: {s}", phai_dhcp::stamp(now()));
    }

    struct Known {
        settings: Settings,
        book: Book,
        reason: Option<String>,
    }

    struct Shared {
        known: RwLock<Arc<Known>>,
        tls: RwLock<Option<Arc<phai_tls::server::ServerConfig>>>,
        store: FsStore,
        guard: Guard,
        /// One lock for each person's box, shared by all of that person's IMAP connections.
        locks: Locks,
        /// The bytes of every large APPEND being read now (imap::APPEND_BUDGET).
        append_bytes: AtomicU64,
        active: AtomicUsize,
        offset: AtomicI32,
        log: Mutex<Option<(File, u64)>>,
        /// Queued messages being sent now (one sender each).
        sending: Mutex<HashSet<String>>,
        /// Each of the office's domains' DKIM key, once read or made (docs/mail.md ม5).
        signers: Mutex<std::collections::HashMap<String, Arc<phai_mail_server::dkim::Signer>>>,
        /// The keys are being made (at the start, or after the domains changed).
        making_keys: AtomicBool,
    }

    impl Shared {
        fn log(&self, line: &str) {
            let mut l = self.log.lock().unwrap_or_else(|e| e.into_inner());
            if l.as_ref().is_some_and(|(_, n)| *n > LOG_MAX) {
                *l = None;
                let _ = std::fs::rename(LOG, format!("{LOG}.1"));
            }
            if l.is_none() {
                *l = File::options().append(true).create(true).open(LOG).ok().map(|f| {
                    let n = f.metadata().map(|m| m.len()).unwrap_or(0);
                    (f, n)
                });
            }
            let text = format!("{} {line}\n", phai_dhcp::stamp(now()));
            if let Some((f, n)) = l.as_mut() {
                if f.write_all(text.as_bytes()).is_ok() {
                    *n += text.len() as u64;
                }
            }
        }
    }

    fn user(name: &str) -> Option<(u32, u32)> {
        let t = std::fs::read_to_string("/etc/passwd").ok()?;
        t.lines().find_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            (f.len() > 3 && f[0] == name).then(|| Some((f[2].parse().ok()?, f[3].parse().ok()?)))?
        })
    }

    fn group_id(name: &str) -> Option<u32> {
        let t = std::fs::read_to_string("/etc/group").ok()?;
        t.lines().find_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            (f.len() > 2 && f[0] == name).then(|| f[2].parse().ok())?
        })
    }

    /// The settings and the people as the files say now; wrong settings keep `last`'s.
    fn load(last: Option<&Known>) -> Known {
        let fallback = phai_web::office_domain(&std::fs::read_to_string(DNS_SETTINGS).unwrap_or_default(), &std::fs::read_to_string(DHCP_SETTINGS).unwrap_or_default());
        let machine = std::fs::read_to_string("/etc/hostname").unwrap_or_default();
        let (settings, reason) = match Settings::parse(&std::fs::read_to_string(SETTINGS).unwrap_or_default(), &fallback, machine.trim()) {
            Ok(s) => (s, None),
            Err(w) => {
                let said = w.iter().map(|w| format!("line {}: {}", w.line, w.message)).collect::<Vec<_>>().join("; ");
                let s = last.map(|k| k.settings.clone()).unwrap_or_else(|| Settings::parse("", &fallback, machine.trim()).expect("empty settings parse"));
                (s, Some(format!("{SETTINGS}: {said}")))
            }
        };
        let shadow = std::fs::read_to_string("/etc/shadow").ok();
        let book = Book::read(
            &std::fs::read_to_string("/etc/passwd").unwrap_or_default(),
            &std::fs::read_to_string("/etc/group").unwrap_or_default(),
            shadow.as_deref(),
            &settings.domains,
            now() / 86400,
        );
        Known { settings, book, reason }
    }

    fn put(path: &str, text: &str) {
        let tmp = format!("{path}.new");
        if std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, path)).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }

    fn status(k: &Known, tls: bool) {
        let mut t = format!(
            "state = {}\ndomains = {}\nhostname = {}\nports = 25 143 465 587 993\nstarttls = {}\nsend-out = {}\npeople = {}\ngroups = {}\nqueue = {}\npid = {}\n",
            if k.reason.is_some() { "settings" } else { "serving" },
            k.settings.domains.join(" "),
            k.settings.hostname,
            if tls { "yes" } else { "no" },
            if k.settings.send_out { "yes" } else { "no" },
            k.book.people.len(),
            k.book.groups.len(),
            queue::ids(std::path::Path::new(BOXES)).len(),
            std::process::id()
        );
        if let Some(r) = &k.reason {
            t += &format!("reason = {}\n", r.replace('\n', " "));
        }
        put(STATUS, &t);
    }

    fn load_tls() -> Result<phai_tls::server::ServerConfig, String> {
        let cert = std::fs::read(TLS_CERT).map_err(|e| format!("{TLS_CERT}: {e}"))?;
        let key = std::fs::read(TLS_KEY).map_err(|e| format!("{TLS_KEY}: {e}"))?;
        let key = <[u8; 32]>::try_from(key.as_slice()).map_err(|_| format!("{TLS_KEY}: not a P-256 key"))?;
        let c = phai_tls::cert::Cert::parse(&cert).ok_or_else(|| format!("{TLS_CERT}: not a certificate"))?;
        let public = phai_crypto::p256::public_key(&key).ok_or_else(|| format!("{TLS_KEY}: not a P-256 key"))?;
        if !matches!(&c.key, phai_tls::cert::Key::P256(k) if k[..] == public[..]) {
            return Err(format!("{TLS_CERT} and {TLS_KEY} do not match (being made?)"));
        }
        let mut chain = vec![cert];
        if let Ok(ca) = std::fs::read(TLS_CA) {
            chain.push(ca);
        }
        Ok(phai_tls::server::ServerConfig { chain, key, alpn: Vec::new() })
    }

    fn own_dir(path: &str, who: (u32, u32), mode: u32) -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(path)?;
        std::os::unix::fs::chown(path, Some(who.0), Some(who.1))?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
    }

    pub fn serve() -> Result<(), String> {
        // SAFETY: handlers that only store to an atomic, or do nothing (a closed connection is an
        // error to write, not a signal that ends the server).
        unsafe {
            signal(SIGPIPE, ignore);
            // a hangup (the terminal that started it closed) is not a reason to stop; the
            // files are looked at every 2 s anyway
            signal(SIGHUP, ignore);
            signal(SIGTERM, on_stop);
            signal(SIGINT, on_stop);
        }
        let who = user(USER).ok_or(format!("no user {USER} (phaid makes it when the mail role is turned on)"))?;
        own_dir(RUN, who, 0o755).map_err(|e| format!("{RUN}: {e}"))?;
        own_dir(BOXES, who, 0o700).map_err(|e| format!("{BOXES}: {e}"))?;
        // the log is the user's (it adds lines after root is gone); a link is never followed
        {
            use std::os::unix::fs::OpenOptionsExt;
            let _ = File::options().append(true).create(true).mode(0o640).custom_flags(0o400000 /* O_NOFOLLOW */).open(LOG);
            let _ = std::os::unix::fs::lchown(LOG, Some(who.0), Some(who.1));
        }
        let k = load(None);
        if let Some(r) = &k.reason {
            say(r);
        }
        // each service on IPv4 and, where the machine has it, IPv6
        let mut listeners = Vec::new();
        let mut v6_all = true;
        for (port, kind) in [(25u16, Kind::Smtp), (143, Kind::Imap), (993, Kind::Imaps), (587, Kind::Submit), (465, Kind::Submits)] {
            listeners.push((TcpListener::bind(("0.0.0.0", port)).map_err(|e| format!("port {port}: {e}"))?, kind));
            match phai_discover::net::tcp6(port) {
                Ok(l) => listeners.push((l, kind)),
                Err(e) => {
                    v6_all = false;
                    say(&format!("[::]:{port}: {e}; IPv4 only"));
                }
            }
        }
        // root no longer: shadow kept as the only extra group (who is closed), then gid, then uid
        let groups: Vec<u32> = group_id("shadow").into_iter().collect();
        // SAFETY: plain system calls on values read above; `groups` lives for the call.
        unsafe {
            if setgroups(groups.len(), groups.as_ptr()) != 0 || setgid(who.1) != 0 || setuid(who.0) != 0 {
                return Err(format!("could not become {USER}: {}", io::Error::last_os_error()));
            }
            if getuid() == 0 || setuid(0) == 0 {
                return Err("still root after setuid".into());
            }
        }
        if std::fs::read("/etc/shadow").is_err() {
            say("cannot read /etc/shadow: closed accounts are taken as open until it can");
        }
        let removed = maildir::clean_tmp(std::path::Path::new(BOXES));
        if removed > 0 {
            say(&format!("{removed} half-written messages from before removed"));
        }
        let tls = match load_tls() {
            Ok(c) => Some(Arc::new(c)),
            Err(e) => {
                say(&format!("STARTTLS waits for its certificate: {e}"));
                None
            }
        };
        say(&format!(
            "mail for {} on ports 25, 143, 465, 587 and 993 ({}){}",
            k.settings.domains.join(", "),
            if v6_all { "IPv4 and IPv6" } else { "IPv4" },
            if tls.is_some() { " with TLS" } else { "; 993, 465 and STARTTLS wait for the certificate" }
        ));
        status(&k, tls.is_some());
        let store = FsStore::new(BOXES, &k.settings.hostname);
        let shared = Arc::new(Shared {
            known: RwLock::new(Arc::new(k)),
            tls: RwLock::new(tls),
            store,
            guard: Guard::new(),
            locks: Locks::default(),
            append_bytes: AtomicU64::new(0),
            sending: Mutex::new(HashSet::new()),
            signers: Mutex::new(std::collections::HashMap::new()),
            making_keys: AtomicBool::new(false),
            active: AtomicUsize::new(0),
            offset: AtomicI32::new(phai_sys::tz::local_offset(now() as i64)),
            log: Mutex::new(None),
        });
        for (l, kind) in listeners {
            let sh = shared.clone();
            std::thread::Builder::new().name("accept".into()).spawn(move || accept(l, kind, sh)).map_err(|e| e.to_string())?;
        }
        {
            let sh = shared.clone();
            std::thread::Builder::new().name("outgoing".into()).spawn(move || outgoing(sh)).map_err(|e| e.to_string())?;
        }
        make_keys(&shared);
        watch(&shared);
        let _ = std::fs::remove_file(STATUS);
        say("stopped");
        Ok(())
    }

    fn mtime(p: &str) -> Option<SystemTime> {
        std::fs::metadata(p).and_then(|m| m.modified()).ok()
    }

    fn watch(shared: &Arc<Shared>) {
        let mut seen: Vec<Option<SystemTime>> = WATCHED.iter().map(|f| mtime(f)).collect();
        let tls_files = [TLS_CERT, TLS_KEY, TLS_CA];
        let mut tls_seen: Vec<Option<SystemTime>> = tls_files.iter().map(|f| mtime(f)).collect();
        let mut last_clean = now();
        while !STOP.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_secs(2));
            let now_seen: Vec<Option<SystemTime>> = WATCHED.iter().map(|f| mtime(f)).collect();
            let tls_now: Vec<Option<SystemTime>> = tls_files.iter().map(|f| mtime(f)).collect();
            let tls_changed = tls_now != tls_seen;
            if tls_changed {
                tls_seen = tls_now;
                match load_tls() {
                    Ok(c) => {
                        *shared.tls.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(c));
                        say("STARTTLS: the certificate (again)");
                    }
                    Err(e) => say(&format!("STARTTLS: {e}")),
                }
            }
            if now_seen != seen || tls_changed {
                seen = now_seen;
                let last = shared.known.read().unwrap_or_else(|e| e.into_inner()).clone();
                let k = load(Some(&last));
                if k.reason != last.reason {
                    if let Some(r) = &k.reason {
                        say(r);
                    }
                }
                status(&k, shared.tls.read().unwrap_or_else(|e| e.into_inner()).is_some());
                let domains_changed = k.settings.domains != last.settings.domains;
                *shared.known.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(k);
                if domains_changed {
                    make_keys(shared);
                }
            }
            shared.offset.store(phai_sys::tz::local_offset(now() as i64), Ordering::Relaxed);
            if now() - last_clean > 3600 {
                last_clean = now();
                maildir::clean_tmp(std::path::Path::new(BOXES));
            }
        }
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Kind {
        Smtp,
        Imap,
        Imaps,
        /// Submission with STARTTLS (587), and in TLS from the start (465, RFC 8314).
        Submit,
        Submits,
    }

    fn accept(l: TcpListener, kind: Kind, shared: Arc<Shared>) {
        loop {
            while shared.active.load(Ordering::SeqCst) >= MAX_CONNECTIONS {
                std::thread::sleep(Duration::from_millis(20));
            }
            let (s, peer) = match l.accept() {
                Ok(x) => x,
                Err(_) => {
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
            };
            shared.active.fetch_add(1, Ordering::SeqCst);
            let sh = shared.clone();
            let spawned = std::thread::Builder::new().stack_size(256 << 10).spawn(move || {
                match kind {
                    Kind::Smtp | Kind::Submit | Kind::Submits => connection(s, peer, kind, &sh),
                    Kind::Imap | Kind::Imaps => imap_connection(s, peer, kind == Kind::Imaps, &sh),
                }
                sh.active.fetch_sub(1, Ordering::SeqCst);
            });
            if spawned.is_err() {
                shared.active.fetch_sub(1, Ordering::SeqCst);
            }
        }
    }

    impl Conn for Plain {
        fn set_wait(&mut self, d: Duration) {
            let _ = self.0.set_read_timeout(Some(d));
        }
    }
    struct Plain(TcpStream);
    impl Read for Plain {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            self.0.read(b)
        }
    }
    impl Write for Plain {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0.write(b)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.0.flush()
        }
    }

    /// A connection in TLS; when it ends, TLS's close_notify goes first (RFC 8446 6.1), so the
    /// other side knows the end was meant and not cut.
    struct Secure(Option<phai_tls::Tls<TcpStream>>);
    impl Secure {
        fn new(t: phai_tls::Tls<TcpStream>) -> Secure {
            Secure(Some(t))
        }
        fn tls(&mut self) -> io::Result<&mut phai_tls::Tls<TcpStream>> {
            self.0.as_mut().ok_or_else(|| io::Error::from(io::ErrorKind::NotConnected))
        }
    }
    impl Drop for Secure {
        fn drop(&mut self) {
            if let Some(t) = self.0.take() {
                let _ = t.close();
            }
        }
    }
    impl Conn for Secure {
        fn set_wait(&mut self, d: Duration) {
            if let Some(t) = &self.0 {
                let _ = t.get_ref().set_read_timeout(Some(d));
            }
        }
    }
    impl Read for Secure {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            self.tls()?.read(b)
        }
    }
    impl Write for Secure {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.tls()?.write(b)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.tls()?.flush()
        }
    }

    /// Port 25 (mail coming in), 587 and 465 (the office's people sending).
    fn connection(s: TcpStream, peer: SocketAddr, kind: Kind, shared: &Arc<Shared>) {
        let _ = s.set_write_timeout(Some(Duration::from_secs(WRITE_SECONDS)));
        let implicit_tls = kind == Kind::Submits;
        let ticket = match shared.guard.admit(peer.ip(), now()) {
            Ok(t) => t,
            Err(r) => {
                let why = match r {
                    Refused::Penalised(_) | Refused::TooMany => "Too many connections from your address",
                    Refused::Busy => "Too busy now",
                };
                if !implicit_tls {
                    let _ = (&s).write_all(format!("421 4.7.0 {why}, try later\r\n").as_bytes());
                }
                let _ = s.shutdown(Shutdown::Both);
                return;
            }
        };
        let ticket = std::cell::RefCell::new(ticket);
        let k = shared.known.read().unwrap_or_else(|e| e.into_inner()).clone();
        let tls = shared.tls.read().unwrap_or_else(|e| e.into_inner()).clone();
        let clock = || {
            let t = now() as i64;
            (t, shared.offset.load(Ordering::Relaxed))
        };
        let log = |l: &str| shared.log(l);
        let failed = || shared.guard.failed(&ticket.borrow(), now());
        let logged_in = || shared.guard.logged_in(&mut ticket.borrow_mut());
        // mail from outside checked by SPF, DKIM and DMARC; the office's own programs on loopback not
        let judge = |helo: &str, from: &str, open: &mut dyn FnMut() -> std::io::Result<Box<dyn Read>>| {
            let servers = phai_mail_server::resolve::nameservers(&std::fs::read_to_string("/etc/resolv.conf").unwrap_or_default());
            let dns = phai_mail_server::auth::Dns { servers, until: std::time::Instant::now() + phai_mail_server::auth::DEADLINE };
            let mut b = [0u8; 1];
            urandom(&mut b);
            phai_mail_server::auth::judge(&dns, &k.settings.hostname, peer.ip(), helo, from, open, now(), (b[0] as u16 * 100 / 256) as u8)
        };
        let outside = kind == Kind::Smtp && !peer.ip().is_loopback() && !peer.ip().to_canonical().is_loopback();
        let ctx = |tls_ready| Ctx {
            judge: outside.then_some(&judge as phai_mail_server::smtp::Judge),
            settings: &k.settings,
            book: &k.book,
            store: &shared.store,
            peer: peer.ip(),
            tls_ready,
            clock: &clock,
            log: &log,
            submit: (kind != Kind::Smtp).then_some(Submit { password_ok: &password_ok, failed: &failed, logged_in: &logged_in }),
        };
        let Ok(raw) = s.try_clone() else { return };
        let secure = |s: TcpStream| -> Option<Secure> {
            let cfg = tls.as_ref()?;
            let _ = s.set_read_timeout(Some(Duration::from_secs(HANDSHAKE_SECONDS)));
            match phai_tls::Tls::accept(s, cfg) {
                Ok(t) => Some(Secure::new(t)),
                Err(e) => {
                    shared.log(&format!("{}: TLS: {e:?}", peer.ip()));
                    None
                }
            }
        };
        if implicit_tls {
            if let Some(t) = secure(s) {
                // in TLS from the start: the greeting is said inside it
                let _ = smtp::serve_in_tls(t, &ctx(true));
            }
        } else if let Ok(End::StartTls(Plain(s))) = smtp::serve(Plain(s), &ctx(tls.is_some()), false) {
            if let Some(t) = secure(s) {
                let _ = smtp::serve(t, &ctx(true), true);
            }
        }
        let _ = raw.shutdown(Shutdown::Both);
    }

    /// Is `pass` the password of `login` (directory people only)? An unknown name is checked
    /// against a stand-in hash, so it takes as long as a known one (phai-ssh does the same).
    fn password_ok(login: &str, pass: &str) -> bool {
        let shadow = std::fs::read_to_string("/etc/shadow").unwrap_or_default();
        let entry = if login.is_empty() { None } else { phai_ssh::auth::shadow_entry(&shadow, login) };
        let open = entry.as_ref().is_some_and(|e| !phai_ssh::auth::locked(&e.hash) && !e.expired(now() / 86400) && e.hash.starts_with("$6$"));
        let hash = entry.as_ref().filter(|_| open).map(|e| e.hash.as_str()).unwrap_or(phai_ssh::auth::STAND_IN_HASH);
        let ok = phai_crypto::shacrypt::verify(pass.as_bytes(), hash);
        ok && open && hash != phai_ssh::auth::STAND_IN_HASH
    }

    fn imap_connection(s: TcpStream, peer: SocketAddr, implicit_tls: bool, shared: &Arc<Shared>) {
        let _ = s.set_write_timeout(Some(Duration::from_secs(WRITE_SECONDS)));
        let ticket = match shared.guard.admit(peer.ip(), now()) {
            Ok(t) => t,
            Err(_) => {
                // said only on a plain line; in 993 the handshake has not happened yet
                if !implicit_tls {
                    let _ = (&s).write_all(b"* BYE Too many connections from your address, try later\r\n");
                }
                let _ = s.shutdown(Shutdown::Both);
                return;
            }
        };
        let ticket = std::cell::RefCell::new(ticket);
        let k = shared.known.read().unwrap_or_else(|e| e.into_inner()).clone();
        let tls = shared.tls.read().unwrap_or_else(|e| e.into_inner()).clone();
        let clock = || {
            let t = now() as i64;
            (t, shared.offset.load(Ordering::Relaxed))
        };
        let log = |l: &str| shared.log(l);
        let failed = || shared.guard.failed(&ticket.borrow(), now());
        let logged_in = || shared.guard.logged_in(&mut ticket.borrow_mut());
        let boxes = std::path::Path::new(BOXES);
        let ctx = |tls_ready| imap::Ctx {
            settings: &k.settings,
            book: &k.book,
            peer: peer.ip(),
            tls_ready,
            boxes,
            locks: &shared.locks,
            clock: &clock,
            password_ok: &password_ok,
            failed: &failed,
            logged_in: &logged_in,
            append_bytes: &shared.append_bytes,
            log: &log,
        };
        let Ok(raw) = s.try_clone() else { return };
        let secure = |s: TcpStream| -> Option<Secure> {
            let cfg = tls.as_ref()?;
            let _ = s.set_read_timeout(Some(Duration::from_secs(HANDSHAKE_SECONDS)));
            match phai_tls::Tls::accept(s, cfg) {
                Ok(t) => Some(Secure::new(t)),
                Err(e) => {
                    shared.log(&format!("{}: TLS: {e:?}", peer.ip()));
                    None
                }
            }
        };
        if implicit_tls {
            if let Some(t) = secure(s) {
                let _ = imap::serve(t, &ctx(true), true, false);
            }
        } else if let Ok(imap::End::StartTls(Plain(s))) = imap::serve(Plain(s), &ctx(tls.is_some()), false, false) {
            if let Some(t) = secure(s) {
                // after STARTTLS no greeting again (RFC 9051 6.2.1)
                let _ = imap::serve(t, &ctx(true), true, true);
            }
        }
        let _ = raw.shutdown(Shutdown::Both);
    }

    /// At most this many messages being sent at once.
    const MAX_SENDING: usize = 4;
    /// How often the queue is looked at.
    const QUEUE_LOOK: Duration = Duration::from_secs(5);
    const CONNECT_SECONDS: u64 = 30;
    /// RFC 5321 4.5.3.2: 5 minutes for each reply, 10 for the one after the message.
    const REPLY_SECONDS: u64 = 10 * 60;

    /// The queue looked at every few seconds; each message due is given to a sender thread of
    /// its own (at most [`MAX_SENDING`]), never two for the same message.
    fn outgoing(shared: Arc<Shared>) {
        let root = std::path::Path::new(BOXES);
        while !STOP.load(Ordering::SeqCst) {
            std::thread::sleep(QUEUE_LOOK);
            let t = now();
            for id in queue::ids(root) {
                let mut sending = shared.sending.lock().unwrap_or_else(|e| e.into_inner());
                if sending.len() >= MAX_SENDING {
                    break;
                }
                if sending.contains(&id) {
                    continue;
                }
                // only messages due now take a thread
                match queue::load(root, &id, t) {
                    Some(e) if e.next <= t => {}
                    _ => continue,
                }
                sending.insert(id.clone());
                drop(sending);
                let sh = shared.clone();
                let started = std::thread::Builder::new().name("send".into()).stack_size(512 << 10).spawn({
                    let id = id.clone();
                    move || {
                        let k = sh.known.read().unwrap_or_else(|e| e.into_inner()).clone();
                        let log = |l: &str| sh.log(l);
                        let w = Work { root, settings: &k.settings, book: &k.book, store: &sh.store, now: now(), offset: sh.offset.load(Ordering::Relaxed), log: &log };
                        let sign = |d: &str| signer_for(&sh, &k.settings, d);
                        let net = RealNet { settings: &k.settings, log: &log, sign: &sign };
                        outbound::work(&w, &id, &net, false);
                        sh.sending.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                    }
                });
                if started.is_err() {
                    shared.sending.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                }
            }
        }
    }

    struct RealNet<'a> {
        settings: &'a Settings,
        log: &'a dyn Fn(&str),
        /// The DKIM key for a From's domain, when it is one of the office's.
        sign: &'a dyn Fn(&str) -> Option<Arc<phai_mail_server::dkim::Signer>>,
    }

    /// Random bytes from the kernel (getrandom's device): DKIM keys and their signatures' blinding.
    fn urandom(buf: &mut [u8]) {
        if File::open("/dev/urandom").and_then(|mut f| f.read_exact(buf)).is_err() {
            // never a key from a weak source: the process stops rather than go on
            say("phai-mail-server: /dev/urandom could not be read");
            std::process::exit(1);
        }
    }

    /// The DKIM key of `domain` when it is one of the office's: kept, else read or made (a new
    /// one takes a few seconds; the lock is not held meanwhile).
    fn signer_for(shared: &Shared, settings: &Settings, domain: &str) -> Option<Arc<phai_mail_server::dkim::Signer>> {
        let domain = domain.to_ascii_lowercase();
        if !settings.domains.contains(&domain) {
            return None;
        }
        if let Some(s) = shared.signers.lock().unwrap_or_else(|e| e.into_inner()).get(&domain) {
            return Some(s.clone());
        }
        match phai_mail_server::dkim::signer(std::path::Path::new(BOXES), &domain, &mut urandom) {
            Ok(Some(s)) => {
                let s = Arc::new(s);
                shared.signers.lock().unwrap_or_else(|e| e.into_inner()).insert(domain, s.clone());
                Some(s)
            }
            Ok(None) => None,
            Err(e) => {
                shared.log(&format!("DKIM key of {domain}: {e}"));
                None
            }
        }
    }

    /// Every domain's key ready (made when missing), then their DNS records written to
    /// /run/phai-mail-server/dkim for Phai Mail to show: in a thread of its own, one at a time.
    fn make_keys(shared: &Arc<Shared>) {
        if shared.making_keys.swap(true, Ordering::SeqCst) {
            return;
        }
        let sh = shared.clone();
        let started = std::thread::Builder::new().name("dkim".into()).spawn(move || {
            let k = sh.known.read().unwrap_or_else(|e| e.into_inner()).clone();
            let mut text = String::from("# the TXT records the office's domains need for DKIM (docs/mail.md ม5)\n");
            for d in &k.settings.domains {
                if let Some(s) = signer_for(&sh, &k.settings, d) {
                    let (name, txt) = s.record();
                    text += &format!("{name} TXT {txt}\n");
                }
            }
            let tmp = format!("{RUN}/dkim.new");
            if std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, format!("{RUN}/dkim"))).is_err() {
                sh.log("DKIM: /run/phai-mail-server/dkim could not be written");
            }
            sh.making_keys.store(false, Ordering::SeqCst);
        });
        if started.is_err() {
            shared.making_keys.store(false, Ordering::SeqCst);
        }
    }

    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Mode {
        /// STARTTLS with the server's name checked against the machine's roots.
        Checked,
        /// STARTTLS not checked (RFC 7435: still kept from those who only listen).
        Unchecked,
        /// No TLS: the server could not do it.
        Plain,
    }

    enum Tried {
        Done(Vec<Outcome>),
        /// This address could not be used; the next one may.
        Next(String),
        /// TLS failed: the same address again, in the next mode.
        Tls(String),
    }

    fn all(n: usize, o: Outcome) -> Vec<Outcome> {
        vec![o; n]
    }

    impl Net for RealNet<'_> {
        fn deliver(&self, domain: &str, from: &str, rcpts: &[String], message: &std::path::Path) -> Vec<Outcome> {
            let servers = resolve::nameservers(&std::fs::read_to_string("/etc/resolv.conf").unwrap_or_default());
            let targets: Vec<(String, u16)> = match &self.settings.send_via {
                Some(v) => vec![v.clone()],
                None => match resolve::mx(&servers, domain) {
                    Ok(Mx::Hosts(h)) => h.into_iter().map(|h| (h, 25)).collect(),
                    Ok(Mx::NoDomain) => return all(rcpts.len(), Outcome::Never(format!("5.1.2 The domain {domain} does not exist"), 0)),
                    Ok(Mx::NoMail) => return all(rcpts.len(), Outcome::Never(format!("5.1.10 The domain {domain} takes no mail (null MX, RFC 7505)"), 0)),
                    Err(e) => return all(rcpts.len(), Outcome::Later(format!("4.4.3 DNS: {e}"), 0)),
                },
            };
            let size = std::fs::metadata(message).map(|m| m.len()).unwrap_or(0);
            let eight = File::open(message).and_then(|mut f| client::eight_bit(&mut f)).unwrap_or(true);
            let mut last = String::from("no address to connect to");
            for (host, port) in targets {
                for ip in resolve::addresses(&servers, &host).into_iter().take(4) {
                    let mut mode = Mode::Checked;
                    loop {
                        match self.attempt(&host, SocketAddr::new(ip, port), mode, from, rcpts, message, size, eight) {
                            Tried::Done(o) => return o,
                            Tried::Next(e) => {
                                last = format!("{host} [{ip}]: {e}");
                                break;
                            }
                            Tried::Tls(e) => {
                                (self.log)(&format!("{host} [{ip}]: TLS {mode:?}: {e}"));
                                mode = match mode {
                                    Mode::Checked => Mode::Unchecked,
                                    _ => Mode::Plain,
                                };
                            }
                        }
                    }
                }
            }
            all(rcpts.len(), Outcome::Later(format!("4.4.1 {last}"), 0))
        }
    }

    impl RealNet<'_> {
        #[allow(clippy::too_many_arguments)]
        fn attempt(&self, host: &str, addr: SocketAddr, mode: Mode, from: &str, rcpts: &[String], message: &std::path::Path, size: u64, eight: bool) -> Tried {
            let s = match TcpStream::connect_timeout(&addr, Duration::from_secs(CONNECT_SECONDS)) {
                Ok(s) => s,
                Err(e) => return Tried::Next(e.to_string()),
            };
            let _ = s.set_read_timeout(Some(Duration::from_secs(REPLY_SECONDS)));
            let _ = s.set_write_timeout(Some(Duration::from_secs(REPLY_SECONDS)));
            let me = self.settings.hostname.clone();
            let mut c = Client::new(s);
            let greet = match c.reply() {
                Ok(r) => r,
                Err(e) => return Tried::Next(e.to_string()),
            };
            if greet.code != 220 {
                return Tried::Next(greet.text());
            }
            let (_, caps) = match c.hello(&me) {
                Ok(x) => x,
                Err(e) => return Tried::Next(e.to_string()),
            };
            let mut talk: Client<Box<dyn RW>>;
            let mut caps = caps;
            if caps.starttls && mode != Mode::Plain {
                match c.command("STARTTLS") {
                    Ok(r) if r.code == 220 => {}
                    Ok(_) => return Tried::Tls("STARTTLS refused".into()),
                    Err(e) => return Tried::Next(e.to_string()),
                }
                let s = match c.into_inner() {
                    Ok(s) => s,
                    Err(e) => return Tried::Next(e.to_string()),
                };
                let verify = if mode == Mode::Checked { phai_tls::Verify::Roots(phai_tls::cert::system_roots()) } else { phai_tls::Verify::None };
                let t = match phai_tls::Tls::connect(s, host, verify) {
                    Ok(t) => t,
                    Err(e) => return Tried::Tls(format!("{e:?}")),
                };
                talk = Client::new(Box::new(t));
                caps = match talk.hello(&me) {
                    Ok((_, c)) => c,
                    Err(e) => return Tried::Next(e.to_string()),
                };
            } else {
                talk = match c.into_inner() {
                    Ok(s) => Client::new(Box::new(s)),
                    Err(e) => return Tried::Next(e.to_string()),
                };
            }
            // as it leaves: without Return-Path, signed by DKIM when the From is the office's
            let _ = size;
            let (mut f, size) = match phai_mail_server::dkim::outgoing(message, self.sign, now(), &mut urandom) {
                Ok(x) => x,
                Err(e) => return Tried::Done(all(rcpts.len(), Outcome::Later(format!("4.3.0 the queued message: {e}"), 0))),
            };
            match talk.transfer(&caps, from, rcpts, &mut f, size, eight) {
                Ok(o) => {
                    talk.quit();
                    Tried::Done(o)
                }
                // cut while talking: not known whether it arrived; tried again (RFC 5321 6.1)
                Err(e) => Tried::Done(all(rcpts.len(), Outcome::Later(format!("4.4.2 {host}: {e}"), 0))),
            }
        }
    }

    trait RW: Read + Write {}
    impl<T: Read + Write> RW for T {}
}
