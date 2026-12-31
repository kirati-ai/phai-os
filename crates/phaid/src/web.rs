//! `phaid`'s web part (docs/admin.md): the admin pages over HTTP and the machine's name on the LAN
//! (mDNS). The pages and their rules are `phai-admin`; this is the work behind them on a real
//! machine and the sockets.

use phai_admin::{Admin, BackupDone, BackupFile, Disk, Power, Progress, Status, Work};
use std::io::{self, BufReader, Read};
use std::net::{IpAddr, Ipv4Addr, TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const RUN: &str = "/run/phai";
const PIN_FILE: &str = "/run/phai/pin";
const ANSWERS: &str = "/run/phai/answers.txt";
const INSTALL_LOG: &str = "/run/phai/install.log";
/// More networks the admin pages answer (docs/admin.md 1): `ADDRESS/BITS` a line.
const ADMIN_FROM: &str = "/etc/phai/admin-from";
/// docs/admin.md 4.
const MAX_CONNECTIONS: usize = 32;
const REQUEST_SECONDS: u64 = 10;
/// After the one answer is written, how long and how many bytes a closing socket will still
/// read from the client before it is dropped. A client sending a huge request that a 414 or 431
/// cuts short is still writing when the answer comes; a hard close (shutdown both at once) can RST
/// away the bytes just written, so the client never sees why it was refused. `polite_close` sends
/// FIN, then drains what the client is still sending so the stack closes cleanly and the answer is
/// read. Bounded both ways (a short read timeout and a cap on the bytes drained), so it opens no
/// way to hold a connection: whatever is left after the cap or the timeout is dropped.
const LINGER_MS: u64 = 1000;
const LINGER_MAX: usize = 64 * 1024;

/// 16 random bytes (the PIN, session tokens, password salts). Without the kernel's random bytes
/// phaid stops (supervise-daemon starts it again) rather than make a PIN or a token anyone can
/// guess (the audit's CRITICAL-01: this answered `[0; 16]` when /dev/urandom could not be opened).
fn random16() -> [u8; 16] {
    phai_sys::random::bytes()
}

/// This boot's PIN: the one in `/run/phai/pin` if `phaid` made it earlier this boot, or a new one
/// written there (root, 0600) for the login screen (docs/admin.md 3).
pub fn boot_pin() -> String {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    if let Ok(p) = std::fs::read_to_string(PIN_FILE) {
        let p = p.trim();
        if p.len() == 6 && p.bytes().all(|b| b.is_ascii_digit()) {
            return p.to_string();
        }
    }
    let pin = phai_admin::new_pin(random16());
    let _ = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(RUN);
    let written = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(PIN_FILE).and_then(|mut f| io::Write::write_all(&mut f, format!("{pin}\n").as_bytes()));
    if let Err(e) = written {
        eprintln!("phaid: {PIN_FILE}: {e}");
    }
    pin
}

/// The work behind the pages on this machine.
pub struct Machine {
    install: Mutex<Option<Child>>,
    /// How the last install ended, once it has.
    ended: Mutex<Option<bool>>,
}

impl Machine {
    pub fn new() -> Machine {
        Machine { install: Mutex::new(None), ended: Mutex::new(None) }
    }
}

fn installed_on() -> Option<String> {
    let t = std::fs::read_to_string("/etc/phai/installed").ok()?;
    Some(phai_sys::parse_status(&t).get("disk").cloned().unwrap_or_default())
}

impl Work for Machine {
    fn https(&self) -> bool {
        !Path::new("/etc/phai/no-https").exists()
    }
    fn crl(&self) -> Option<Vec<u8>> {
        crate::https::crl().ok()
    }
    /// The authority people install: the new one while the office prepares to move to it (บร5ข).
    fn ca(&self) -> Option<Vec<u8>> {
        let current = crate::https::ca().ok().map(|(der, _)| der);
        match crate::https::phase() {
            crate::https::Phase::Prepared => crate::https::ca_other().or(current),
            _ => current,
        }
    }

    fn ca_still(&self) -> Option<Vec<u8>> {
        (crate::https::phase() == crate::https::Phase::Prepared).then(|| crate::https::ca().ok().map(|(der, _)| der)).flatten()
    }

    fn status(&self) -> Result<Status, String> {
        let m = phai_sys::Machine::read().map_err(|e| e.to_string())?;
        let me = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        Ok(Status { machine: m, phaid_rss_kib: crate::daemon_now(&me).rss_kib, installed_on: installed_on() })
    }

    fn backups(&self) -> Vec<BackupFile> {
        let mut out: Vec<(std::time::SystemTime, BackupFile)> = Vec::new();
        if let Ok(dir) = std::fs::read_dir(phai_backup::DEFAULT_DEST) {
            for e in dir.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                let Ok(meta) = e.metadata() else { continue };
                if name.starts_with("phai-backup-") && (name.ends_with(".tar") || name.ends_with(phai_backup::seal::SUFFIX)) && meta.is_file() {
                    out.push((meta.modified().unwrap_or(std::time::UNIX_EPOCH), BackupFile { name, bytes: meta.len() }));
                }
            }
        }
        out.sort_by(|a, b| b.0.cmp(&a.0));
        out.into_iter().map(|(_, f)| f).collect()
    }

    fn backup(&self) -> Result<BackupDone, String> {
        let Ok(_one) = crate::BUSY.try_lock() else { return Err("busy: a backup or restore is already running".into()) };
        let started = Instant::now();
        let r = phai_backup::backup(&phai_backup::Options::machine(phai_backup::DEFAULT_DEST).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        Ok(BackupDone { name: r.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), files: r.files, bytes: r.bytes, ms: started.elapsed().as_millis() as u64 })
    }

    fn backup_recovery(&self) -> Option<bool> {
        Some(phai_backup::seal::Keyring::load(std::path::Path::new(phai_backup::seal::KEYS)).is_ok_and(|r| r.recovery().is_some()))
    }

    fn disks(&self) -> Vec<Disk> {
        let mut out = Vec::new();
        let Ok(dir) = std::fs::read_dir("/sys/block") else { return out };
        for e in dir.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if ["loop", "ram", "sr", "zram", "dm-", "fd"].iter().any(|p| name.starts_with(p)) || phai_sys::medium::install_stick(&name) {
                continue;
            }
            let sectors: u64 = std::fs::read_to_string(e.path().join("size")).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
            if sectors == 0 {
                continue;
            }
            let model = std::fs::read_to_string(e.path().join("device/model")).unwrap_or_default().trim().to_string();
            out.push(Disk { path: format!("/dev/{name}"), bytes: sectors * 512, model });
        }
        out.sort_by(|a, b| a.path.cmp(&b.path));
        out
    }

    fn start_install(&self, disk: &str, hostname: &str, person: &phai_admin::Person) -> Result<(), String> {
        // one value a line in the answers file: a line break would make a key of its own (the page
        // checked each already; phai-install reads the file and checks it again)
        if [disk, hostname, person.full_name.as_str(), person.login.as_str()].iter().any(|v| v.contains(['\n', '\r'])) {
            return Err("a line break in an answer".into());
        }
        let mut slot = self.install.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = slot.as_mut() {
            if c.try_wait().map_err(|e| e.to_string())?.is_none() {
                return Err("busy: an install is running".into());
            }
        }
        // The keys that open this CD keep opening the installed disk.
        let key = std::fs::read_to_string("/root/.ssh/authorized_keys").ok().and_then(|k| k.lines().find(|l| l.starts_with("ssh-")).map(str::to_string));
        let mut answers = format!("# made by the admin page\ndisk = {disk}\nerase = yes\nhostname = {hostname}\n");
        if let Some(k) = key {
            answers += &format!("ssh_key = {k}\n");
        }
        // the person, as the screen's installer makes them: the password only as its SHA-512 crypt hash
        let salt = phai_crypto::shacrypt::salt(&self.random());
        let hash = phai_crypto::shacrypt::sha512_crypt(person.password.as_bytes(), salt.as_bytes(), None);
        answers += &format!("user = {}\nfull_name = {}\npassword = {hash}\n", person.login, person.full_name);
        std::fs::create_dir_all(RUN).map_err(|e| format!("{RUN}: {e}"))?;
        std::fs::write(ANSWERS, answers).map_err(|e| format!("{ANSWERS}: {e}"))?;
        let log = std::fs::File::create(INSTALL_LOG).map_err(|e| format!("{INSTALL_LOG}: {e}"))?;
        let err = log.try_clone().map_err(|e| e.to_string())?;
        // beside phaid itself (/usr/local/bin), with a PATH that has every tool it runs, whatever
        // PATH the service manager gave phaid
        let program = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("phai-install"))).filter(|p| p.exists()).unwrap_or_else(|| "/usr/local/bin/phai-install".into());
        let child = Command::new(&program)
            .args(["disk", ANSWERS])
            .env("PATH", "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin")
            .stdin(Stdio::null())
            .stdout(log)
            .stderr(err)
            .spawn()
            .map_err(|e| format!("{}: {e}", program.display()))?;
        eprintln!("phaid: installing to {disk} as {hostname} for {} from the admin page (pid {})", person.login, child.id());
        *slot = Some(child);
        *self.ended.lock().unwrap_or_else(|e| e.into_inner()) = None;
        Ok(())
    }

    fn install_progress(&self) -> Option<Progress> {
        let mut slot = self.install.lock().unwrap_or_else(|e| e.into_inner());
        let mut ended = self.ended.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = slot.as_mut() {
            if let Ok(Some(st)) = c.try_wait() {
                *ended = Some(st.success());
                *slot = None;
            }
        } else if ended.is_none() {
            return None;
        }
        let text = std::fs::read_to_string(INSTALL_LOG).unwrap_or_default();
        Some(phai_admin::parse_install_log(&text, *ended))
    }

    fn power(&self, what: Power) -> Result<(), String> {
        let cmd = match what {
            Power::Restart => "reboot",
            Power::ShutDown => "poweroff",
        };
        eprintln!("phaid: {cmd} from the admin page");
        // a moment first, so the page saying so reaches the phone
        Command::new("/bin/sh").args(["-c", &format!("sleep 2; {cmd}")]).env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(|_| ()).map_err(|e| e.to_string())
    }

    fn packages(&self) -> String {
        static CACHE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        CACHE
            .get_or_init(|| {
                Command::new("/sbin/apk").args(["list", "--installed"]).stdin(Stdio::null()).stderr(Stdio::null()).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
            })
            .clone()
    }

    fn random(&self) -> [u8; 16] {
        random16()
    }

    fn pause(&self, d: Duration) {
        std::thread::sleep(d);
    }

    fn directory(&self) -> Result<phai_json::Value, String> {
        let req = phai_ipc::Request { id: 0, cmd: "dir-show".into(), args: vec![] };
        crate::dir::command(&req).map_err(|f| f.message)
    }

    fn services(&self) -> Result<phai_json::Value, String> {
        let req = phai_ipc::Request { id: 0, cmd: "services".into(), args: vec![] };
        crate::services::command(&req).map_err(|f| f.message)
    }

    fn service_switch(&self, name: &str, on: bool) -> Result<(), String> {
        let req = phai_ipc::Request { id: 0, cmd: if on { "service-on" } else { "service-off" }.into(), args: vec![("name".into(), phai_json::Value::from(name))] };
        crate::services::command(&req).map(|_| ()).map_err(|f| f.message)
    }

    fn directory_change(&self, change: &str, by: &str) -> Result<String, String> {
        let req = phai_ipc::Request { id: 0, cmd: "dir-change".into(), args: vec![("change".into(), phai_json::Value::from(change)), ("by".into(), phai_json::Value::from(by))] };
        let v = crate::dir::command(&req).map_err(|f| f.message)?;
        if let Some(w) = v.get("system").and_then(phai_json::Value::as_str) {
            eprintln!("phaid: directory from the page: {w}");
        }
        Ok(v.get("done").and_then(phai_json::Value::as_str).unwrap_or("").to_string())
    }

    fn log(&self, line: &str) {
        eprintln!("{line}");
    }

    fn sign_in(&self, login: &str, password: &str) -> Result<phai_admin::Signed, phai_admin::Refused> {
        crate::dir::page_sign_in(&crate::dir::place(), login, password, now())
    }

    fn ssh(&self, cmd: &str, login: &str, args: Vec<(String, phai_json::Value)>) -> Result<phai_json::Value, String> {
        crate::ssh_access::for_page(cmd, login, args)
    }

    fn admins(&self) -> Vec<(String, String)> {
        crate::dir::page_admins(&crate::dir::place(), now())
    }

    fn reset_password(&self, login: &str, password: &str) -> Result<(), String> {
        crate::dir::page_reset(&crate::dir::place(), login, password, now())
    }

    fn two_step(&self, login: &str) -> Option<(Vec<u8>, Option<u64>)> {
        phai_second::Place::here().phone(login)
    }

    fn two_step_keep(&self, login: &str, kept: Option<(&[u8], u64)>) -> Result<(), String> {
        phai_second::Place::here().keep_phone(login, kept)
    }

    fn code(&self, login: &str, typed: &str, now: u64) -> Result<phai_second::Was, String> {
        phai_second::Place::here().check(login, typed, now)
    }

    fn spares_left(&self, login: &str) -> Option<usize> {
        phai_second::Place::here().spares(login).map(|s| s.tags.len())
    }

    fn spares_keep(&self, login: &str, codes: &[String]) -> Result<(), String> {
        let mut salt = [0u8; 16];
        phai_sys::random::fill(&mut salt).map_err(|e| e.to_string())?;
        let kept = phai_second::spare::Spares::of(codes, salt).ok_or("no memory for the recovery codes")?;
        phai_second::Place::here().keep_spares(login, Some(&kept))
    }

    /// The office's own networks, the networks of this machine's links (an office on public
    /// addresses, IPv6's global ones), and those of `/etc/phai/admin-from`.
    fn office(&self, ip: IpAddr) -> bool {
        in_office(ip)
    }

    /// The admin pages' PHS site on 127.0.0.1 (site.rs).
    fn site(&self, ask: &phai_admin::SiteAsk) -> Option<phai_http::Response> {
        crate::site::pass(ask)
    }
}

fn in_office(ip: IpAddr) -> bool {
    {
        let ip = match ip {
            IpAddr::V6(a) => a.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
            v4 => v4,
        };
        if phai_admin::office_address(ip) || phai_discover::net::here().link_of(ip, 0).is_some() {
            return true;
        }
        let (nets, _) = phai_admin::parse_networks(&std::fs::read_to_string(ADMIN_FROM).unwrap_or_default());
        phai_admin::in_networks(ip, &nets)
    }
}

/// A reader that fails once its connection has had `REQUEST_SECONDS` in all, so a request sent a
/// byte at a time cannot hold a connection open for long.
struct Deadline<R> {
    inner: R,
    until: Instant,
}

impl<R: Read> Read for Deadline<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if Instant::now() > self.until {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "the request took too long"));
        }
        self.inner.read(buf)
    }
}

pub(crate) fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// The accounts of ACME's clients, kept over restarts (บร5).
const ACME_ACCOUNTS: &str = "/etc/phai/tls/acme-accounts";

static ACME: Mutex<Option<crate::acme::Acme>> = Mutex::new(None);

/// What ACME needs from this machine: the authority's limits, http-01 asked over the office's
/// network (RFC 8555 8.3: port 80, the name's own Host, no redirect followed), the register.
struct AcmeOffice;

impl crate::acme::Office for AcmeOffice {
    fn allowed(&self, name: &str) -> bool {
        crate::https::within_office(name)
    }
    fn validate(&self, name: &str, token: &str, key_auth: &str) -> Result<(), String> {
        let res = phai_http::get(&format!("{name}:80"), &format!("/.well-known/acme-challenge/{token}")).map_err(|e| format!("{name}: {e}"))?;
        if res.status != 200 {
            return Err(format!("{name} answered {} at /.well-known/acme-challenge/{token}", res.status));
        }
        // the body is the key authorization; white space around it is allowed (8.3)
        if String::from_utf8_lossy(&res.body).trim() != key_auth {
            return Err(format!("{name} answered something other than the key authorization"));
        }
        Ok(())
    }
    fn issue(&self, csr: &[u8], names: &[String]) -> Result<String, String> {
        crate::https::issue_acme(csr, names)
    }
    fn now(&self) -> i64 {
        now() as i64
    }
    fn random(&self) -> [u8; 16] {
        crate::https::random().unwrap_or_default()
    }
}

/// An ACME request: over HTTPS only (RFC 8555 6.1), from the office only; the URLs given back are
/// made of the Host the client used.
fn acme(req: &phai_http::Request, peer: IpAddr, over: phai_admin::Over) -> phai_http::Response {
    let host = req.header("host").unwrap_or("").trim();
    let host_ok = !host.is_empty() && host.len() <= 260 && host.bytes().all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b));
    let r = if over != phai_admin::Over::Https || !in_office(peer) || !host_ok {
        crate::acme::Reply { status: 403, headers: vec![("Content-Type".into(), "text/plain".into())], body: b"ACME: over HTTPS, from the office\n".to_vec() }
    } else {
        let mut a = ACME.lock().unwrap_or_else(|e| e.into_inner());
        let a = a.get_or_insert_with(|| crate::acme::Acme::new(Some(ACME_ACCOUNTS.into())));
        let path = req.path.strip_prefix(crate::acme::PREFIX).unwrap_or("");
        let method = if req.method == "HEAD" { "HEAD" } else { req.method.as_str() };
        a.handle(method, path, &req.body, &format!("https://{host}"), &AcmeOffice)
    };
    let mut res = phai_http::Response::new(r.status);
    for (n, v) in &r.headers {
        res = res.with(n, v);
    }
    res.body = r.body;
    res
}

/// What to send back for what was read (the HEAD flag with it); the CA's certificate (ร7) is
/// answered here, everything else by the admin pages.
fn response_for(read: Result<Option<phai_http::Request>, phai_http::Error>, admin: &Admin<Machine>, peer: IpAddr, tls: bool) -> Option<(phai_http::Response, bool)> {
    match read {
        Ok(Some(req)) if req.target == crate::https::CA_PATH => {
            let der = crate::https::ca().map(|(d, _)| d).unwrap_or_default();
            let mut res = phai_http::Response::new(if der.is_empty() { 500 } else { 200 })
                .with("Content-Type", "application/x-x509-ca-cert")
                .with("Content-Disposition", "attachment; filename=\"phai-ca.crt\"");
            res.body = der;
            Some((res, req.method == "HEAD"))
        }
        Ok(Some(req)) if req.path == crate::acme::PREFIX || req.path.starts_with(&format!("{}/", crate::acme::PREFIX)) => {
            let over = over(&req, peer, tls);
            Some((acme(&req, peer, over), req.method == "HEAD"))
        }
        Ok(Some(req)) => {
            let over = over(&req, peer, tls);
            Some((admin.handle_over(&req, now(), phai_admin::asker(peer, &req), over), req.method == "HEAD"))
        }
        Ok(None) => None,
        Err(e) => phai_http::error_response(&e).map(|r| (r, false)),
    }
}

/// How a request came: over phaid's own TLS, or through the web role, which says in
/// X-Forwarded-Proto how it came to it (believed from this machine only, as X-Forwarded-For is);
/// plain HTTP where this machine has no HTTPS (/etc/phai/no-https) has nowhere to go.
fn over(req: &phai_http::Request, peer: IpAddr, tls: bool) -> phai_admin::Over {
    let forwarded_https = peer.is_loopback() && req.header("x-forwarded-proto").is_some_and(|p| p.trim().eq_ignore_ascii_case("https"));
    if tls || forwarded_https {
        phai_admin::Over::Https
    } else if Path::new("/etc/phai/no-https").exists() {
        phai_admin::Over::HttpOnly
    } else {
        phai_admin::Over::Http
    }
}

/// The connection's other end; one the kernel cannot say is no address (never in the office).
fn peer_of(s: &TcpStream) -> IpAddr {
    s.peer_addr().map(|a| a.ip()).unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
}

/// Close a connection whose one answer is already written, letting a client that is still
/// sending read that answer first (see [`LINGER_MS`]). Send FIN on our side, then drain what the
/// client keeps sending until it stops, [`LINGER_MAX`] bytes are gone, or the short read timeout
/// fires; then the socket is dropped (a full close). Never blocks longer than that.
fn polite_close(mut s: TcpStream) {
    let _ = s.shutdown(std::net::Shutdown::Write);
    let _ = s.set_read_timeout(Some(Duration::from_millis(LINGER_MS)));
    let mut sink = [0u8; 4096];
    let mut left = LINGER_MAX;
    while left > 0 {
        match s.read(&mut sink) {
            Ok(0) | Err(_) => break,
            Ok(n) => left = left.saturating_sub(n),
        }
    }
}

fn answer(s: TcpStream, admin: &Admin<Machine>) {
    let _ = s.set_read_timeout(Some(Duration::from_secs(REQUEST_SECONDS)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(REQUEST_SECONDS)));
    let Ok(read_half) = s.try_clone() else { return };
    let mut r = BufReader::new(Deadline { inner: read_half, until: Instant::now() + Duration::from_secs(REQUEST_SECONDS) });
    let peer = peer_of(&s);
    let mut w = s;
    if let Some((res, head)) = response_for(phai_http::read_request(&mut r, &phai_http::Limits::default()), admin, peer, false) {
        let _ = res.write_to(&mut w, now(), head);
    }
    polite_close(w);
}

/// The same over TLS 1.3 (ร7): the handshake, one request, its answer, close_notify.
fn answer_tls(s: TcpStream, admin: &Admin<Machine>, cfg: &phai_tls::server::ServerConfig) {
    let _ = s.set_read_timeout(Some(Duration::from_secs(REQUEST_SECONDS)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(REQUEST_SECONDS)));
    let Ok(raw) = s.try_clone() else { return };
    let peer = peer_of(&s);
    let Ok(t) = phai_tls::Tls::accept(s, cfg) else {
        let _ = raw.shutdown(std::net::Shutdown::Both);
        return;
    };
    let mut r = BufReader::new(Deadline { inner: t, until: Instant::now() + Duration::from_secs(REQUEST_SECONDS) });
    let read = phai_http::read_request(&mut r, &phai_http::Limits::default());
    if let Some((res, head)) = response_for(read, admin, peer, true) {
        let _ = res.write_to(&mut r.get_mut().inner, now(), head);
    }
    let t = r.into_inner().inner;
    let _ = t.close();
    polite_close(raw);
}

/// The admin pages over HTTPS on `addr` (ร7), as `serve_http` does over HTTP (port 443 given up
/// to the web role in the same way).
pub fn serve_https(addr: &str, admin: Arc<Admin<Machine>>, yields: bool) -> io::Result<()> {
    if yields && WEB_ON.load(Ordering::SeqCst) {
        return Ok(());
    }
    let l = listen(addr)?;
    // บร2: the certificate looked at again once an hour and taken when it was made again; a
    // connection open keeps the one it began with, so no one is cut
    let mut cfg = Arc::new(crate::https::config()?);
    let mut looked = Instant::now();
    let mut ca_seen = std::fs::metadata("/etc/phai/tls/ca.der").and_then(|m| m.modified()).ok();
    eprintln!("phaid: admin pages on https://{addr}/phai/");
    let active = Arc::new(AtomicUsize::new(0));
    let per = Arc::new(crate::per_address::PerAddress::default());
    loop {
        while active.load(Ordering::SeqCst) >= MAX_CONNECTIONS {
            std::thread::sleep(Duration::from_millis(20));
        }
        let Ok((s, _)) = l.accept() else {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        if yields && WEB_ON.load(Ordering::SeqCst) {
            return Ok(());
        }
        // once an hour, and at once when the authority changes (บร5ข's switch)
        let ca_now = std::fs::metadata("/etc/phai/tls/ca.der").and_then(|m| m.modified()).ok();
        if looked.elapsed() >= Duration::from_secs(3600) || ca_now != ca_seen {
            looked = Instant::now();
            ca_seen = ca_now;
            match crate::https::config() {
                Ok(c) if c.chain != cfg.chain => cfg = Arc::new(c),
                Ok(_) => {}
                Err(e) => eprintln!("phaid: the admin pages' certificate: {e}"),
            }
        }
        let ip = peer_of(&s);
        if !per.take(ip) {
            let _ = s.shutdown(std::net::Shutdown::Both);
            continue;
        }
        active.fetch_add(1, Ordering::SeqCst);
        let (a, n, c, p) = (admin.clone(), active.clone(), cfg.clone(), per.clone());
        let spawned = std::thread::Builder::new().stack_size(512 << 10).spawn(move || {
            answer_tls(s, &a, &c);
            p.give(ip);
            n.fetch_sub(1, Ordering::SeqCst);
        });
        if spawned.is_err() {
            per.give(ip);
            active.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

/// A listener on `addr`: `[::]:PORT` is IPv6 only (IPV6_V6ONLY), so it lives beside `0.0.0.0:PORT`
/// whatever net.ipv6.bindv6only says; anything else as std binds it.
fn listen(addr: &str) -> io::Result<TcpListener> {
    match addr.strip_prefix("[::]:").map(str::parse::<u16>) {
        Some(Ok(port)) => phai_discover::net::tcp6(port),
        _ => TcpListener::bind(addr),
    }
}

/// The web role (docs/web.md) holds ports 80 and 443 while it is on, and passes `/phai/` to
/// phaid's pages on [`LOOPBACK`]; phaid's own listeners on those ports give them up meanwhile.
static WEB_ON: AtomicBool = AtomicBool::new(false);
const WEB_LINK: &str = "/etc/runlevels/default/phai-web";
/// Where the web role finds the admin pages (`phai_web::PHAID`).
const LOOPBACK: &str = "127.0.0.1:8180";

/// Is the web role turned on (its runlevel link, looked at itself: it may dangle)?
pub fn web_role_on() -> bool {
    std::fs::symlink_metadata(WEB_LINK).is_ok()
}

/// Ports 80 and 443 given up (`true`) or taken back (`false`). Giving them up wakes the
/// listeners waiting in accept() with a connection of phaid's own, so the ports are free before
/// phai-web starts.
pub fn yield_ports(on: bool) {
    let was = WEB_ON.swap(on, Ordering::SeqCst);
    if on && !was {
        for a in ["127.0.0.1:80", "[::1]:80", "127.0.0.1:443", "[::1]:443"] {
            if let Ok(to) = a.parse() {
                let _ = TcpStream::connect_timeout(&to, Duration::from_millis(300));
            }
        }
        eprintln!("phaid: the web role is on: ports 80 and 443 are its, the pages stay at /phai/ through it");
    } else if !on && was {
        eprintln!("phaid: the web role is off: ports 80 and 443 are phaid's again");
    }
}

/// While the web role is on: its user, and its certificate made again when a site's name is
/// added, the machine renamed or the year runs out (looked at when web.conf, the hostname or the
/// office's domain change, and once an hour).
fn web_role_certificate(last: &mut (Vec<Option<std::time::SystemTime>>, Instant)) {
    let files = ["/etc/phai/web.conf", "/etc/hostname", "/etc/phai/dns.conf", "/etc/phai/dhcp.conf", crate::https::WEB_CERT, crate::https::WEB_KEY];
    let seen: Vec<_> = files.iter().map(|f| std::fs::metadata(f).and_then(|m| m.modified()).ok()).collect();
    if seen == last.0 && last.1.elapsed() < Duration::from_secs(3600) {
        return;
    }
    if crate::services::web_gid().is_none() {
        if let Err(e) = crate::services::web_user() {
            eprintln!("phaid: the web role's user: {e}");
        }
    }
    if let Some(gid) = crate::services::web_gid() {
        if let Err(e) = crate::https::web_cert(gid) {
            eprintln!("phaid: the web role's certificate: {e}");
        }
    }
    // looked at again with what was just written, so the files it wrote do not count as a change
    *last = (files.iter().map(|f| std::fs::metadata(f).and_then(|m| m.modified()).ok()).collect(), Instant::now());
}

/// While the print role is on: ipps's certificate made again when the machine is renamed, the
/// office's domain changes, it is taken away or the year runs out (looked at when those files
/// change, and once an hour), as the web role's is.
fn print_role_certificate(last: &mut (Vec<Option<std::time::SystemTime>>, Instant)) {
    let files = ["/etc/hostname", "/etc/phai/dns.conf", "/etc/phai/dhcp.conf", crate::https::PRINT_CERT, crate::https::PRINT_KEY];
    let seen: Vec<_> = files.iter().map(|f| std::fs::metadata(f).and_then(|m| m.modified()).ok()).collect();
    if seen == last.0 && last.1.elapsed() < Duration::from_secs(3600) {
        return;
    }
    match phai_sys::account::system_user(crate::print::USER, crate::print::SPOOL) {
        Ok((_, gid)) => {
            if let Err(e) = crate::https::print_cert(gid) {
                eprintln!("phaid: the print role's certificate: {e}");
            }
        }
        Err(e) => eprintln!("phaid: the print role's user: {e}"),
    }
    *last = (files.iter().map(|f| std::fs::metadata(f).and_then(|m| m.modified()).ok()).collect(), Instant::now());
}

/// PHP's service (stage ว3) linked while the web role is on and a site wants it, taken away when
/// none does. `said`: PHP not on this machine is said once, not every 2 s.
fn web_role_php(role_on: bool, said: &mut bool) {
    use crate::services::{php_linked, php_service, PHP_FPM};
    let want = role_on && std::fs::read_to_string("/etc/phai/web.conf").is_ok_and(|c| crate::services::php_wanted(&c));
    if want == php_linked() {
        return;
    }
    if want && !Path::new(PHP_FPM).exists() {
        if !*said {
            eprintln!("phaid: a site of the web role has php = yes, but PHP is not on this machine ({PHP_FPM})");
            *said = true;
        }
        return;
    }
    *said = false;
    match php_service(want) {
        Ok(note) => eprintln!("phaid: PHP for the web role {}{}{note}", if want { "on" } else { "off" }, if note.is_empty() { "" } else { ": " }),
        Err(e) => eprintln!("phaid: PHP for the web role: {e}"),
    }
}

/// PHS's service linked while /etc/phs/sites has a site, taken away when none is left (whether the web role is on
/// or not: a site of PHS may answer on its own port, and the admin pages will be one). `said`: PHS not on this
/// machine is said once, not every 2 s.
fn phs_sites(said: &mut bool) {
    use crate::services::{phs_linked, phs_service, phs_sites_here, PHS};
    let want = phs_sites_here();
    if want == phs_linked() {
        return;
    }
    if want && !Path::new(PHS).exists() {
        if !*said {
            eprintln!("phaid: /etc/phs/sites has a site, but PHS is not on this machine ({PHS})");
            *said = true;
        }
        return;
    }
    *said = false;
    match phs_service(want) {
        Ok(note) => eprintln!("phaid: PHS {}{}{note}", if want { "on" } else { "off" }, if note.is_empty() { "" } else { ": " }),
        Err(e) => eprintln!("phaid: PHS: {e}"),
    }
}

/// The admin pages on `addr` until the process ends: a thread per connection, at most 32 at once.
/// `yields`: a listener on port 80, given up while the web role is on (then Ok is returned).
pub fn serve_http(addr: &str, admin: Arc<Admin<Machine>>, yields: bool) -> io::Result<()> {
    if yields && WEB_ON.load(Ordering::SeqCst) {
        return Ok(());
    }
    let l = listen(addr)?;
    eprintln!("phaid: admin pages on http://{addr}/phai/");
    let active = Arc::new(AtomicUsize::new(0));
    let per = Arc::new(crate::per_address::PerAddress::default());
    loop {
        while active.load(Ordering::SeqCst) >= MAX_CONNECTIONS {
            std::thread::sleep(Duration::from_millis(20));
        }
        let s = match l.accept() {
            Ok((s, _)) => s,
            Err(e) => {
                eprintln!("phaid: accept on {addr}: {e}");
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
        if yields && WEB_ON.load(Ordering::SeqCst) {
            // the web role's turn: this listener (and the port) let go
            return Ok(());
        }
        let ip = peer_of(&s);
        if !per.take(ip) {
            let _ = s.shutdown(std::net::Shutdown::Both);
            continue;
        }
        active.fetch_add(1, Ordering::SeqCst);
        let (a, n, p) = (admin.clone(), active.clone(), per.clone());
        let spawned = std::thread::Builder::new().stack_size(256 << 10).spawn(move || {
            answer(s, &a);
            p.give(ip);
            n.fetch_sub(1, Ordering::SeqCst);
        });
        if spawned.is_err() {
            per.give(ip);
            active.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

/// Answers for this machine's name on the LAN until the process ends; tried again every 30 s if
/// the port cannot be had.
pub fn serve_mdns(port: u16) {
    loop {
        let host = std::fs::read_to_string("/etc/hostname").ok().map(|h| h.trim().to_string()).filter(|h| !h.is_empty()).unwrap_or_else(|| "phai".into());
        let me = phai_discover::Responder::phai_server(&host, port, env!("CARGO_PKG_VERSION"));
        // the shared folders, announced while their service is turned on (เพิ่มบริการ: the
        // runlevel's link, docs/smb.md ส6), so Macs and Linux's file managers find them
        let base = me.services.clone();
        let services = move || {
            let mut v = base.clone();
            if crate::services::smb_on() {
                v.push(phai_discover::Service { kind: "_smb._tcp".into(), port: 445, txt: vec![], instance: String::new(), subtypes: vec![] });
            }
            // the office's printers, while the print role is on (blueprint 10.2, พม2)
            if crate::services::print_on() {
                v.extend(crate::print::announced(&host));
            }
            Some(v)
        };
        if let Err(e) = phai_discover::net::serve_watching(me, &services) {
            eprintln!("phaid: mDNS on UDP 5353: {e}; trying again in 30 s");
        }
        std::thread::sleep(Duration::from_secs(30));
    }
}

/// Starts the web part on threads of its own: `http` is `ADDR:PORT`, or `None` for none.
pub fn start(http: Option<&str>, mdns: bool) {
    let Some(addr) = http else { return };
    let port = addr.rsplit(':').next().and_then(|p| p.parse().ok()).unwrap_or(80);
    let admin = Arc::new(Admin::new(Machine::new(), boot_pin()));
    // the admin pages' site asks phaid on a socket of its own, each question with its session (site.rs)
    #[cfg(unix)]
    crate::site::start(admin.clone());
    if let Ok(t) = std::fs::read_to_string(ADMIN_FROM) {
        for bad in phai_admin::parse_networks(&t).1 {
            eprintln!("phaid: {ADMIN_FROM}: {bad}");
        }
    }
    let host = addr.rsplit_once(':').map(|(h, _)| h).unwrap_or("0.0.0.0");
    // HTTPS beside HTTP on the usual ports (ร7); /etc/phai/no-https turns it off
    let mut https = Vec::new();
    if port == 80 && !Path::new("/etc/phai/no-https").exists() {
        https.push(format!("{host}:443"));
    }
    let mut http = vec![addr.to_string()];
    WEB_ON.store(web_role_on(), Ordering::SeqCst);
    if port == 80 {
        // for the web role's /phai/ (only this machine reaches it)
        http.push(LOOPBACK.into());
        let _ = std::thread::Builder::new().name("web-role".into()).spawn(|| {
            let mut last = (Vec::new(), Instant::now());
            let mut said = false;
            let mut phs_said = false;
            let mut print_last = (Vec::new(), Instant::now());
            let mut vpn_last: Option<Instant> = None;
            let mut sql_looked = Instant::now();
            loop {
                // บร2: the database role's certificate (the admin pages') made again when a third is
                // left, and phai-sql started again to read it (it reads it only when it starts)
                if sql_looked.elapsed() >= Duration::from_secs(3600) {
                    sql_looked = Instant::now();
                    // บร4: the revocation list made again daily (it is good for a week)
                    if let Err(e) = crate::https::crl() {
                        eprintln!("phaid: the revocation list: {e}");
                    }
                    if crate::sql::office() {
                        crate::sql::start();
                    }
                }
                let on = web_role_on();
                if on {
                    web_role_certificate(&mut last);
                }
                if crate::services::print_on() {
                    print_role_certificate(&mut print_last);
                }
                if crate::services::vpn_on() && vpn_last.is_none_or(|t| t.elapsed() > Duration::from_secs(3600)) {
                    vpn_last = Some(Instant::now());
                    if let Err(e) = crate::vpn::certificate() {
                        eprintln!("phaid: the VPN role's certificate: {e}");
                    }
                }
                web_role_php(on, &mut said);
                phs_sites(&mut phs_said);
                yield_ports(on);
                std::thread::sleep(Duration::from_secs(2));
            }
        });
    }
    // every address of the machine (the default): IPv6 too, on a socket of its own, so the place
    // `phai find` and mDNS give over IPv6 opens
    if host == "0.0.0.0" {
        http.push(format!("[::]:{port}"));
        if !https.is_empty() {
            https.push("[::]:443".into());
        }
    }
    for (addr, tls) in http.into_iter().map(|a| (a, false)).chain(https.into_iter().map(|a| (a, true))) {
        let a = admin.clone();
        let _ = std::thread::Builder::new().name(if tls { "https" } else { "http" }.into()).spawn(move || {
            let mut said = String::new();
            let yields = matches!(addr.rsplit(':').next(), Some("80") | Some("443"));
            loop {
                while yields && WEB_ON.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_secs(1));
                }
                let r = if tls { serve_https(&addr, a.clone(), yields) } else { serve_http(&addr, a.clone(), yields) };
                // the same trouble said once (a kernel without IPv6 would say it every 30 s)
                if let Err(e) = r {
                    let now = e.to_string();
                    if now != said {
                        eprintln!("phaid: {addr}: {now}; trying again every 30 s");
                        said = now;
                    }
                }
                // port 80 back from the web role comes back soon; anything else every 30 s
                std::thread::sleep(Duration::from_secs(if yields { 2 } else { 30 }));
            }
        });
    }
    if mdns && !Path::new("/etc/phai/no-mdns").exists() {
        let _ = std::thread::Builder::new().name("mdns".into()).spawn(move || serve_mdns(port));
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::Shutdown;

    /// A client still sending when the answer comes (what a 414/431 meets) reads that answer:
    /// `polite_close` drains the client's bytes so the socket closes cleanly, not with an RST that
    /// would discard the answer the client has not read yet.
    #[test]
    fn polite_close_lets_a_still_sending_client_read_the_answer() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let answer: &[u8] =
            b"HTTP/1.1 431 Request Header Fields Too Large\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            s.write_all(answer).unwrap();
            polite_close(s);
        });
        let mut c = TcpStream::connect(addr).unwrap();
        c.write_all(&[b'A'; 8 * 1024]).unwrap();
        let _ = c.shutdown(Shutdown::Write);
        let mut got = Vec::new();
        c.read_to_end(&mut got).unwrap();
        h.join().unwrap();
        assert!(got.starts_with(b"HTTP/1.1 431"), "the client read {} bytes, not the 431", got.len());
    }
}
