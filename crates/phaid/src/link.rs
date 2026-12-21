//! `phaid`'s phai-link part (docs/link.md): on a Server, the port machines join and meet again
//! on (TCP 7419), the PIN and the machines kept; on a Desktop, joining an office. The commands
//! `office-pin`, `office-machines`, `office-remove` and `office-join` (docs/ipc.md 5) come here.
//!
//! Files, all in `/etc/phai/link` (0700): `key` (this machine's static private key in hex,
//! 0600, made on first start), `machines` (the Server's kept machines), `office` (the Desktop's
//! office).

#![cfg_attr(not(unix), allow(dead_code, unused_imports))]

use phai_ipc::{Code, Fault, Request};
use phai_json::Value;
use phai_link::noise::{Keys, Rng};
use phai_link::office::{self, Kept, Machines, Office, Peer};
use std::io::{self, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

pub const DIR: &str = "/etc/phai/link";
pub const PORT: u16 = 7419;
/// The office's authority (the Server's own, made by phaid's https; on a Desktop, the one taken
/// from its Server): phai-tls's programs trust it beside the system's (blueprint 10.3 บร3).
pub const CA_FILE: &str = "/etc/phai/tls/ca.der";
/// Connections answered at once; more wait in the kernel's queue.
const MAX_CONNECTIONS: usize = 64;
/// Silence during the handshake ends the connection.
pub(crate) const HANDSHAKE_SECONDS: u64 = 10;
/// Silence after it.
const IDLE_SECONDS: u64 = 15 * 60;

/// This machine's phai-link: its office (Server side), where its files are, its random bytes.
pub struct Here {
    pub office: Office,
    dir: PathBuf,
    rng: Rng,
    /// One writer of the machines' file at a time, in the order the changes were made.
    save: Mutex<()>,
    open: AtomicUsize,
    /// The office's authority, given to the Desktops that ask over this link (บร3).
    pub ca: PathBuf,
}

static HERE: OnceLock<Arc<Here>> = OnceLock::new();

fn fault(m: impl Into<String>) -> Fault {
    Fault::new(Code::Failed, m)
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Random bytes from the kernel (getrandom(2), phai-sys); phai-link stops rather than run on
/// predictable keys.
pub fn urandom(b: &mut [u8]) {
    if let Err(e) = phai_sys::random::fill(b) {
        panic!("no random bytes from the kernel ({e}): phai-link will not run on predictable keys");
    }
}

/// Writes `text` to `path` through a file beside it, renamed over it: a power cut leaves the old
/// file or the new one, never half of one.
pub(crate) fn write_atomic(path: &Path, text: &str, private: bool) -> io::Result<()> {
    let tmp = path.with_extension("new");
    // a .new left by a stop midway keeps its own mode if only truncated (0644 from an older
    // phaid): removed, and made anew with the mode wanted (the audit's HIGH-03)
    let _ = std::fs::remove_file(&tmp);
    {
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(if private { 0o600 } else { 0o644 });
        }
        let _ = private;
        let mut f = o.open(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

fn make_dir(dir: &Path) -> io::Result<()> {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    b.create(dir)
}

/// This machine's static keys: from `dir/key`, or made and kept there on the first start. A key
/// file that is not 64 hex digits is not replaced (the machines that joined know the old key):
/// phai-link stays off and the log says why.
pub fn load_keys(dir: &Path, rng: Rng) -> io::Result<Keys> {
    let path = dir.join("key");
    match std::fs::read_to_string(&path) {
        Ok(t) => office::unhex32(t.trim()).map(Keys::from_private).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, format!("{}: not a key (64 hex digits)", path.display()))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            make_dir(dir)?;
            let k = Keys::generate(rng);
            write_atomic(&path, &format!("{}\n", office::hex(&k.private)), true)?;
            Ok(k)
        }
        Err(e) => Err(e),
    }
}

/// The name a machine goes by: the host name, if it is one (docs/link.md), else "phai".
pub fn host_name() -> String {
    let n = std::fs::read_to_string("/proc/sys/kernel/hostname").or_else(|_| std::fs::read_to_string("/etc/hostname")).unwrap_or_default();
    let n = n.trim().split('.').next().unwrap_or("").to_string();
    if office::good_name(&n) {
        n
    } else {
        "phai".into()
    }
}

impl Here {
    /// Loads (or makes) the key and reads the kept machines from `dir`.
    pub fn open(dir: &Path, name: &str, rng: Rng) -> io::Result<Here> {
        let keys = load_keys(dir, rng)?;
        let machines = match std::fs::read_to_string(dir.join("machines")) {
            Ok(t) => {
                let (m, skipped) = Machines::parse(&t);
                if skipped > 0 {
                    eprintln!("phaid: {}/machines: {skipped} damaged line(s) skipped", dir.display());
                }
                m
            }
            Err(_) => Machines::default(),
        };
        Ok(Here { office: Office::new(name, keys, machines), dir: dir.to_path_buf(), rng, save: Mutex::new(()), open: AtomicUsize::new(0), ca: PathBuf::from(CA_FILE) })
    }

    fn save_machines(&self) -> io::Result<()> {
        let _one = self.save.lock().unwrap();
        let text = self.office.machines.lock().unwrap().to_text();
        write_atomic(&self.dir.join("machines"), &text, false)
    }

    /// One connection, start to end.
    pub fn talk(&self, s: TcpStream) {
        let ip = match s.peer_addr() {
            Ok(a) => a.ip(),
            Err(_) => return,
        };
        let _ = s.set_read_timeout(Some(Duration::from_secs(HANDSHAKE_SECONDS)));
        let _ = s.set_write_timeout(Some(Duration::from_secs(HANDSHAKE_SECONDS)));
        // the same socket, kept to lengthen its timeout once the handshake is done
        let Ok(same) = s.try_clone() else { return };
        let Peer { mut link, machine, joined } = match self.office.serve(s, ip, now(), self.rng) {
            Ok(p) => p,
            Err(office::Error::Io(_)) => return,
            Err(e) => {
                eprintln!("phaid: phai-link from {ip}: {e:?}");
                return;
            }
        };
        if joined {
            eprintln!("phaid: phai-link: {} joined from {ip} (key {})", machine.name, &office::hex(&machine.key)[..16]);
            if let Err(e) = self.save_machines() {
                eprintln!("phaid: {}/machines: {e}", self.dir.display());
            }
        } else {
            eprintln!("phaid: phai-link: {} is back, from {ip}", machine.name);
        }
        // after the handshake: requests, one message each (docs/link.md, "บริการ"; more to come)
        let _ = same.set_read_timeout(Some(Duration::from_secs(IDLE_SECONDS)));
        while let Ok(m) = link.recv() {
            let answer: Vec<u8> = match m.as_slice() {
                b"ping" => b"pong".to_vec(),
                // a JSON request: sign-in, password (docs/link.md, "บริการ")
                [b'{', ..] => match std::str::from_utf8(&m).ok().and_then(|t| phai_json::parse(t).ok()) {
                    // a file session: this link (and its thread) is the person's from now on
                    Some(v) if v.get("do").and_then(Value::as_str) == Some("files") => {
                        let token = v.get("token").and_then(Value::as_str).unwrap_or("");
                        match crate::files::open(token, &machine.name) {
                            Ok(session) => {
                                if link.send(session.welcome().to_json().as_bytes()).is_err() {
                                    break;
                                }
                                #[cfg(unix)]
                                crate::files::serve(&mut link, session, &machine.name);
                                break;
                            }
                            Err(no) => no.to_json().into_bytes(),
                        }
                    }
                    // the Desktop leaves the office: off the list, and this link ends
                    Some(v) if v.get("do").and_then(Value::as_str) == Some("leave") => {
                        let removed = self.office.machines.lock().unwrap().remove(&machine.name);
                        if removed {
                            if let Err(e) = self.save_machines() {
                                eprintln!("phaid: {}/machines: {e}", self.dir.display());
                            }
                            eprintln!("phaid: phai-link: {} left the office, from {ip}", machine.name);
                            #[cfg(unix)]
                            crate::https::revoke_machine(&machine.name, "left the office");
                        }
                        let _ = link.send(br#"{"ok":true}"#);
                        break;
                    }
                    // บร3: the office's authority, for the Desktop to trust: it comes over this
                    // link, whose key the Desktop checked, so no one between can give another
                    // บร5ข: while the office moves to a new authority, the other one comes beside it
                    // (`also`: the new one while prepared, the old one while moved), and a machine
                    // that took the new one is noted for ใบรับรองไผ่
                    Some(v) if v.get("do").and_then(Value::as_str) == Some("ca") => match std::fs::read(&self.ca) {
                        Ok(der) => {
                            #[cfg_attr(not(unix), allow(unused_mut))]
                            let mut a = vec![("ok".to_string(), Value::from(true)), ("der".into(), Value::from(office::hex(&der).as_str()))];
                            #[cfg(unix)]
                            if let Some(other) = crate::https::ca_other() {
                                a.push(("also".into(), Value::from(office::hex(&other).as_str())));
                                if crate::https::phase() == crate::https::Phase::Prepared {
                                    note_taken(crate::https::CA_NEXT_TAKEN, &machine.name);
                                }
                            }
                            Value::Object(a).to_json().into_bytes()
                        }
                        Err(_) => br#"{"ok":false,"why":"no-ca"}"#.to_vec(),
                    },
                    // บร4: the machine's certificate, for the key it made (its public half only comes);
                    // named as the machine that joined, never as it asks
                    // บร4: the revocation list, for a Desktop to see whether its own certificate is on it
                    #[cfg(unix)]
                    Some(v) if v.get("do").and_then(Value::as_str) == Some("crl") => match crate::https::crl() {
                        Ok(der) => Value::object([("ok", Value::from(true)), ("der", Value::from(office::hex(&der).as_str()))]).to_json().into_bytes(),
                        Err(_) => br#"{"ok":false,"why":"no-crl"}"#.to_vec(),
                    },
                    Some(v) if v.get("do").and_then(Value::as_str) == Some("machine-cert") => {
                        let key = v.get("key").and_then(Value::as_str).and_then(unhex).and_then(|k| <[u8; 65]>::try_from(k.as_slice()).ok());
                        match key {
                            #[cfg(unix)]
                            Some(k) => match crate::https::machine_cert(&machine.name, &k) {
                                Ok(der) => Value::object([("ok", Value::from(true)), ("der", Value::from(office::hex(&der).as_str()))]).to_json().into_bytes(),
                                Err(e) => {
                                    eprintln!("phaid: a certificate for {}: {e}", machine.name);
                                    br#"{"ok":false,"why":"refused"}"#.to_vec()
                                }
                            },
                            _ => br#"{"ok":false,"why":"bad-key"}"#.to_vec(),
                        }
                    }
                    Some(v) => crate::dir::link_request(&v, &machine.name).to_json().into_bytes(),
                    None => br#"{"ok":false,"why":"bad"}"#.to_vec(),
                },
                _ => b"unknown".to_vec(),
            };
            if link.send(&answer).is_err() {
                break;
            }
        }
    }

    /// `office-pin`, `office-machines`, `office-remove` (the Server's side).
    pub fn command(&self, req: &Request, now: u64) -> Result<Value, Fault> {
        match req.cmd.as_str() {
            "office-pin" => {
                let mut pins = self.office.pins.lock().unwrap();
                if crate::arg(req, "cancel").and_then(Value::as_bool) == Some(true) {
                    pins.cancel();
                    return Ok(Value::object([("pin", Value::Null)]));
                }
                // only looked at (จัดการเซิร์ฟเวอร์ shows it): none is made
                if crate::arg(req, "look").and_then(Value::as_bool) == Some(true) && pins.shown(now).is_none() {
                    return Ok(Value::object([("pin", Value::Null), ("server", Value::from(self.office.name.as_str())), ("port", Value::from(PORT as u64))]));
                }
                let shown = match pins.shown(now) {
                    Some(s) if crate::arg(req, "new").and_then(Value::as_bool) != Some(true) => s,
                    _ => {
                        pins.make(now, self.rng);
                        pins.shown(now).expect("a PIN just made is open")
                    }
                };
                Ok(Value::object([
                    ("pin", Value::from(shown.digits.as_str())),
                    ("seconds", Value::from(shown.seconds_left)),
                    ("wrong", Value::from(shown.wrong as u64)),
                    ("server", Value::from(self.office.name.as_str())),
                    ("port", Value::from(PORT as u64)),
                ]))
            }
            "office-machines" => {
                let list = self.office.machines.lock().unwrap().list().map(|m| Value::object([("name", Value::from(m.name.as_str())), ("key", Value::from(office::hex(&m.key).as_str())), ("joined", Value::from(m.joined))])).collect();
                Ok(Value::object([
                    ("server", Value::from(self.office.name.as_str())),
                    ("key", Value::from(office::hex(&self.office.keys.public).as_str())),
                    ("machines", Value::Array(list)),
                ]))
            }
            "office-remove" => {
                let name = crate::text_arg(req, "name").unwrap_or_default();
                let removed = self.office.machines.lock().unwrap().remove(name);
                if removed {
                    self.save_machines().map_err(|e| fault(format!("{}/machines: {e}", self.dir.display())))?;
                    eprintln!("phaid: phai-link: {name} removed");
                }
                // its certificates too, whether or not it was still on the list (บร4)
                #[cfg(unix)]
                let revoked = crate::https::revoke_machine(name, "removed from the office");
                #[cfg(not(unix))]
                let revoked = 0;
                Ok(Value::object([("removed", Value::from(removed)), ("revoked", Value::from(revoked as u64))]))
            }
            // บร5: a certificate made by hand for a router, a NAS, a camera, from its request
            // บร5ข: one step of moving the office to a new authority (prepare, switch, retire)
            "ca-step" => {
                let step = crate::text_arg(req, "step").unwrap_or_default();
                #[cfg(unix)]
                {
                    let p = crate::https::ca_step(step).map_err(|e| fault(e.to_string()))?;
                    Ok(Value::object([("phase", Value::from(format!("{p:?}").to_ascii_lowercase()))]))
                }
                #[cfg(not(unix))]
                {
                    let _ = step;
                    Err(fault("the authority is on a Phai Server"))
                }
            }
            "cert-issue" => {
                let csr = crate::text_arg(req, "csr").unwrap_or_default();
                let days = crate::text_arg(req, "days").and_then(|d| d.trim().parse::<i64>().ok()).unwrap_or(397);
                #[cfg(unix)]
                {
                    let (pem, serial, until) = crate::https::issue_request(csr, days).map_err(|e| fault(e.to_string()))?;
                    Ok(Value::object([("pem", Value::from(pem.as_str())), ("serial", Value::from(serial.as_str())), ("until", Value::from(until as u64))]))
                }
                #[cfg(not(unix))]
                {
                    let _ = (csr, days);
                    Err(fault("certificates are made on a Phai Server"))
                }
            }
            // บร4: a certificate revoked by its serial number, or every one of a machine's
            "cert-revoke" => {
                let why = crate::text_arg(req, "why").unwrap_or("revoked by the administrator");
                #[cfg(unix)]
                {
                    if let Some(m) = crate::text_arg(req, "machine") {
                        return Ok(Value::object([("revoked", Value::from(crate::https::revoke_machine(m, why) as u64))]));
                    }
                    let serial = crate::text_arg(req, "serial").ok_or_else(|| fault("serial or machine"))?;
                    let done = crate::https::revoke(serial, why).map_err(|e| fault(e.to_string()))?;
                    Ok(Value::object([("revoked", Value::from(u64::from(done)))]))
                }
                #[cfg(not(unix))]
                {
                    let _ = why;
                    Err(fault("revoking is done on a Phai Server"))
                }
            }
            other => Err(Fault::new(Code::UnknownCommand, format!("no command {other:?}"))),
        }
    }
}

/// Hex digits in pairs to bytes (at most 4096 of them).
/// `name` added to the file of names (a line each) once; the file is never longer than the office.
#[cfg_attr(not(unix), allow(dead_code))]
fn note_taken(file: &str, name: &str) {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    if text.lines().any(|l| l == name) || text.lines().count() >= 100_000 {
        return;
    }
    use std::io::Write;
    let _ = std::fs::OpenOptions::new().append(true).create(true).open(file).and_then(|mut f| f.write_all(format!("{name}\n").as_bytes()));
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || s.len() > 8192 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some((0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect())
}

/// `office-join` (a Desktop): joins the office at `address` (`HOST` or `HOST:PORT`) with `pin`,
/// under `name` (the host name if none), and keeps it in `dir/office`.
pub fn join(dir: &Path, address: &str, pin: &str, name: Option<&str>, rng: Rng) -> Result<Value, Fault> {
    let pin = pin.trim();
    if pin.len() != 6 || !pin.bytes().all(|b| b.is_ascii_digit()) {
        return Err(fault("the PIN is 6 digits"));
    }
    let keys = load_keys(dir, rng).map_err(|e| fault(format!("{DIR}/key: {e}")))?;
    let with_port = where_to(address);
    let to = with_port.to_socket_addrs().map_err(|e| fault(format!("{address}: {e}")))?.next().ok_or_else(|| fault(format!("{address}: no address")))?;
    let s = TcpStream::connect_timeout(&to, Duration::from_secs(5)).map_err(|e| fault(format!("{to}: {e}")))?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(HANDSHAKE_SECONDS)));
    let name = name.map(str::to_string).unwrap_or_else(host_name);
    let before = std::fs::read_to_string(dir.join("office")).ok().and_then(|t| Kept::parse(&t));
    let (mut link, kept) = office::join(s, pin, &keys, &name, rng).map_err(|e| match e {
        office::Error::Refused(r) => Fault::new(Code::Failed, format!("refused ({}): {}", r.code(), r.english())),
        office::Error::ServerChanged => fault("server-changed: another key answers at that address"),
        other => fault(format!("{other:?}")),
    })?;
    let kept = Kept { address: Some(to.to_string()), ..kept };
    write_atomic(&dir.join("office"), &kept.to_text(), false).map_err(|e| fault(format!("{DIR}/office: {e}")))?;
    // รีโมทไผ่'s relay is this Server (the machine's own link folder only: never from a test's)
    if dir == Path::new(DIR) {
        if let Err(e) = crate::desk::relay_settings(Path::new("/etc"), kept.address.as_deref()) {
            eprintln!("phaid: /etc/{}: {e}", crate::desk::RELAY_SETTINGS);
        }
    }
    // the channel works: one request and its answer
    link.send(b"ping").map_err(|e| fault(format!("{e:?}")))?;
    let pong = link.recv().map_err(|e| fault(format!("{e:?}")))?;
    let mut v = vec![
        ("server", Value::from(kept.server_name.as_str())),
        ("name", Value::from(kept.my_name.as_str())),
        ("key", Value::from(office::hex(&kept.server_key).as_str())),
        ("ping", Value::from(pong == b"pong")),
    ];
    if let Some(b) = before.filter(|b| b.server_key != kept.server_key) {
        v.push(("replaced", Value::from(b.server_name.as_str())));
    }
    Ok(Value::object(v))
}

/// `HOST`, `HOST:PORT`, `IP`, `IPv6`, `[IPv6]:PORT` as something to connect to; no port means 7419.
pub fn where_to(address: &str) -> String {
    use std::net::{IpAddr, SocketAddr};
    let a = address.trim();
    if a.parse::<SocketAddr>().is_ok() {
        return a.to_string();
    }
    if let Ok(ip) = a.parse::<IpAddr>() {
        return SocketAddr::new(ip, PORT).to_string();
    }
    match a.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') && p.parse::<u16>().is_ok() => a.to_string(),
        _ => format!("{a}:{PORT}"),
    }
}

/// The office's commands, with this machine's phai-link (started or not).
pub fn command(req: &Request) -> Result<Value, Fault> {
    if matches!(req.cmd.as_str(), "office-sign-in" | "office-password" | "office-leave" | "office-find" | "office-sign-out") {
        return crate::desk::command(req);
    }
    if req.cmd == "office-join" {
        let t = |n| crate::text_arg(req, n);
        let mut joined = join(Path::new(DIR), t("address").unwrap_or_default(), t("pin").unwrap_or_default(), t("name"), urandom)?;
        // the office's authority at once (บร3): its pages, ipps and mail trusted from now on
        let ca = crate::desk::take_ca_at(&crate::desk::Desk::machine(), urandom);
        if let (Value::Object(m), Ok(v)) = (&mut joined, &ca) {
            m.push(("ca".into(), Value::from(v.get("ok").and_then(Value::as_bool) == Some(true))));
        }
        if let Err(e) = ca {
            eprintln!("phaid: the office's authority: {}", e.message);
        }
        // and the machine's own certificate (บร4)
        let mc = crate::desk::take_machine_cert_at(&crate::desk::Desk::machine(), urandom, now() as i64);
        if let (Value::Object(m), Ok(v)) = (&mut joined, &mc) {
            m.push(("machine_cert".into(), Value::from(v.get("ok").and_then(Value::as_bool) == Some(true))));
        }
        if let Err(e) = mc {
            eprintln!("phaid: the machine's certificate: {}", e.message);
        }
        return Ok(joined);
    }
    match HERE.get() {
        Some(h) => h.command(req, now()),
        None => Err(fault("phai-link is not running on this machine (/etc/phai/no-link, or its key could not be read: see the log)")),
    }
}

/// The names of the office's Desktops (none where phai-link is not running): `set-hostname`
/// refuses one of them for the Server.
pub fn machine_names() -> Vec<String> {
    match HERE.get() {
        Some(h) => h.office.machines.lock().unwrap_or_else(|e| e.into_inner()).list().map(|m| m.name.clone()).collect(),
        None => Vec::new(),
    }
}

/// Starts the port on a thread of its own, unless `/etc/phai/no-link` is there.
pub fn start(addr: &str) {
    if Path::new("/etc/phai/no-link").exists() {
        return;
    }
    let here = match Here::open(Path::new(DIR), &host_name(), urandom) {
        Ok(h) => Arc::new(h),
        Err(e) => {
            eprintln!("phaid: phai-link stays off: {e}");
            return;
        }
    };
    let _ = HERE.set(here.clone());
    let addr = addr.to_string();
    let _ = std::thread::Builder::new().name("link".into()).spawn(move || loop {
        if let Err(e) = serve(&addr, here.clone()) {
            eprintln!("phaid: phai-link {addr}: {e}; trying again in 30 s");
        }
        std::thread::sleep(Duration::from_secs(30));
    });
}

/// Accepts connections, each on its own thread, at most [`MAX_CONNECTIONS`] at once.
pub fn serve(addr: &str, here: Arc<Here>) -> io::Result<()> {
    let l = TcpListener::bind(addr)?;
    eprintln!("phaid: phai-link on {addr}");
    for conn in l.incoming() {
        let s = match conn {
            Ok(s) => s,
            Err(e) => {
                eprintln!("phaid: phai-link accept: {e}");
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
        if here.open.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
            here.open.fetch_sub(1, Ordering::SeqCst);
            continue; // dropped: the other side sees it closed and tries later
        }
        let h = here.clone();
        let spawned = std::thread::Builder::new().stack_size(256 << 10).spawn(move || {
            h.talk(s);
            h.open.fetch_sub(1, Ordering::SeqCst);
        });
        if spawned.is_err() {
            here.open.fetch_sub(1, Ordering::SeqCst);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rng(b: &mut [u8]) {
        urandom(b)
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("phaid-link-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn req(cmd: &str, args: Vec<(&str, Value)>) -> Request {
        Request { id: 1, cmd: cmd.into(), args: args.into_iter().map(|(n, v)| (n.to_string(), v)).collect() }
    }

    #[test]
    fn addresses() {
        assert_eq!(where_to("192.168.1.5"), "192.168.1.5:7419");
        assert_eq!(where_to("192.168.1.5:8000"), "192.168.1.5:8000");
        assert_eq!(where_to("fd00::5"), "[fd00::5]:7419");
        assert_eq!(where_to("[fd00::5]:8000"), "[fd00::5]:8000");
        assert_eq!(where_to("phai.local"), "phai.local:7419");
        assert_eq!(where_to(" phai:99 "), "phai:99");
    }

    #[test]
    fn the_key_is_made_once_and_kept() {
        let d = scratch("key");
        let a = load_keys(&d, rng).unwrap();
        let b = load_keys(&d, rng).unwrap();
        assert_eq!(a.public, b.public);
        std::fs::write(d.join("key"), "not a key").unwrap();
        assert!(load_keys(&d, rng).is_err(), "a damaged key is never replaced");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A Server's phaid on 127.0.0.1 and a Desktop's `office-join` against it, files and all.
    #[test]
    fn a_desktop_joins_a_server() {
        let (sd, dd) = (scratch("server"), scratch("desk"));
        let here = Arc::new(Here::open(&sd, "phai-server", rng).unwrap());
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let h = here.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let h = h.clone();
                std::thread::spawn(move || h.talk(s));
            }
        });
        let t = now();
        let pin = here.command(&req("office-pin", vec![]), t).unwrap();
        let digits = pin.get("pin").and_then(Value::as_str).unwrap().to_string();
        assert_eq!(pin.get("seconds").and_then(Value::as_u64), Some(600));
        // asked again, the same PIN; `new` makes another
        assert_eq!(here.command(&req("office-pin", vec![]), t).unwrap().get("pin").and_then(Value::as_str), Some(digits.as_str()));

        let addr = format!("127.0.0.1:{port}");
        let wrong = format!("{:06}", (digits.parse::<u32>().unwrap() + 1) % 1_000_000);
        let e = join(&dd, &addr, &wrong, Some("desk-1"), rng).unwrap_err();
        assert_eq!(e.message, "refused (wrong-pin): the PIN is wrong");
        assert!(join(&dd, &addr, "12345", Some("desk-1"), rng).is_err(), "5 digits");

        let v = join(&dd, &addr, &digits, Some("desk-1"), rng).unwrap();
        assert_eq!(v.get("server").and_then(Value::as_str), Some("phai-server"));
        assert_eq!(v.get("ping").and_then(Value::as_bool), Some(true));
        let kept = Kept::parse(&std::fs::read_to_string(dd.join("office")).unwrap()).unwrap();
        assert_eq!(kept.server_key, here.office.keys.public);

        // the Server kept it, in its file too
        let m = here.command(&req("office-machines", vec![]), t).unwrap();
        let list = m.get("machines").and_then(Value::as_array).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].get("name").and_then(Value::as_str), Some("desk-1"));
        let (file, _) = Machines::parse(&std::fs::read_to_string(sd.join("machines")).unwrap());
        assert_eq!(file.len(), 1);
        // a Server started again reads the same key and machines
        let again = Here::open(&sd, "phai-server", rng).unwrap();
        assert_eq!(again.office.keys.public, here.office.keys.public);
        assert_eq!(again.office.machines.lock().unwrap().len(), 1);

        // meeting again with what the Desktop kept
        let s = TcpStream::connect(&addr).unwrap();
        let (mut link, name) = office::again(s, &load_keys(&dd, rng).unwrap(), &kept, rng).unwrap();
        assert_eq!(name, "phai-server", "the Server's name, not the Desktop's own");
        link.send(b"ping").unwrap();
        assert_eq!(link.recv().unwrap(), b"pong");

        // removed: a stranger now
        assert_eq!(here.command(&req("office-remove", vec![("name", Value::from("desk-1"))]), t).unwrap().get("removed").and_then(Value::as_bool), Some(true));
        let s = TcpStream::connect(&addr).unwrap();
        assert!(matches!(office::again(s, &load_keys(&dd, rng).unwrap(), &kept, rng), Err(office::Error::Refused(office::Refusal::Stranger))));
        assert_eq!(Machines::parse(&std::fs::read_to_string(sd.join("machines")).unwrap()).0.len(), 0);

        // cancelled: no PIN
        here.command(&req("office-pin", vec![("cancel", Value::from(true))]), t).unwrap();
        assert!(here.office.pins.lock().unwrap().shown(t).is_none());
        let _ = (std::fs::remove_dir_all(&sd), std::fs::remove_dir_all(&dd));
    }
}
