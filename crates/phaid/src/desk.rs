//! `phaid` on a Phai Desktop that joined an office: signing in with an office account
//! (docs/directory.md step 3, docs/link.md "บริการ"). The commands `office-sign-in` and
//! `office-password` (docs/ipc.md 5), asked by the login page (phai-display).
//!
//! - The Server is asked first, over phai-link: at the address kept when the Desktop joined,
//!   and if nothing answers there, at the one its name is found at on the network (mDNS). Its
//!   key is checked before anything is sent, so a machine that took its address learns nothing.
//! - Its yes: the person is remembered in this machine's passwd, group and shadow (the
//!   office's ids, phai_directory::sign), with a hash made here of what was typed, and gets a
//!   home folder. Its no: the answer stands, and "turned off" also locks the remembered copy.
//! - No Server (away, another key, not answering in time): the remembered copy is checked,
//!   as Windows does with its cached logons. A person never remembered here cannot sign in.
//! - A machine the Server removed from the office is told so, and signs no one in with the
//!   office's accounts, not even from the remembered copy.

#![cfg_attr(not(unix), allow(dead_code, unused_imports))]

use crate::link::{load_keys, where_to, DIR, HANDSHAKE_SECONDS};
use phai_directory::sign::{self, Account, No};
use phai_directory::Policy;
use phai_ipc::{Code, Fault, Request};
use phai_json::Value;
use phai_link::noise::Rng;
use phai_link::office::{self, Kept};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long one address is waited for.
const CONNECT_SECONDS: u64 = 3;

/// Where a Desktop's files are (tests use their own).
pub struct Desk {
    pub link: PathBuf,
    pub etc: PathBuf,
    pub home: PathBuf,
    /// Look for the Server by its name when its address does not answer.
    pub browse: bool,
    /// Mount the person's shares at sign-in (`office_fs`); not in tests.
    pub mount: bool,
}

impl Desk {
    pub fn machine() -> Desk {
        Desk { link: DIR.into(), etc: "/etc".into(), home: "/home".into(), browse: true, mount: true }
    }
}

/// Why the Server could not be asked.
#[derive(Debug)]
pub(crate) enum Away {
    /// Nothing answered, or not in time, or another key answered.
    Gone(String),
    /// The Server says this machine is not one of its own (removed).
    Removed,
}

fn fault(m: impl Into<String>) -> Fault {
    Fault::new(Code::Failed, m)
}

fn answer(ok: bool, pairs: Vec<(&str, Value)>) -> Value {
    let mut v = vec![("ok", Value::from(ok))];
    v.extend(pairs);
    Value::object(v)
}

fn refused(why: &str, thai: &str) -> Value {
    answer(false, vec![("why", Value::from(why)), ("thai", Value::from(thai))])
}

/// The addresses to try for `kept`'s Server, the kept one first.
fn addresses(kept: &Kept, browse: bool) -> Vec<SocketAddr> {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut out: Vec<SocketAddr> = kept.address.iter().filter_map(|a| where_to(a).to_socket_addrs().ok()).flatten().collect();
    if browse {
        #[cfg(unix)]
        if let Ok(found) = phai_discover::net::browse("_phai._tcp", Duration::from_secs(1)) {
            for f in found {
                let host = f.host.trim_end_matches('.').trim_end_matches(".local");
                if host.eq_ignore_ascii_case(&kept.server_name) {
                    if let Some(ip) = f.addr {
                        let a = SocketAddr::new(ip.into(), crate::link::PORT);
                        if !out.contains(&a) {
                            out.push(a);
                        }
                    }
                }
            }
        }
    }
    out
}

/// A link to the Server, its handshake done, with `request` sent and its answer read; the
/// address that answered is kept for next time. The socket's timeouts are the handshake's.
pub(crate) fn talk(desk: &Desk, kept: &Kept, request: &Value, rng: Rng) -> Result<(office::Link<TcpStream>, TcpStream, Value), Away> {
    let keys = load_keys(&desk.link, rng).map_err(|e| Away::Gone(format!("{DIR}/key: {e}")))?;
    let mut last = "no address for the Server".to_string();
    for to in addresses(kept, desk.browse) {
        let s = match TcpStream::connect_timeout(&to, Duration::from_secs(CONNECT_SECONDS)) {
            Ok(s) => s,
            Err(e) => {
                last = format!("{to}: {e}");
                continue;
            }
        };
        let _ = s.set_read_timeout(Some(Duration::from_secs(HANDSHAKE_SECONDS)));
        let _ = s.set_write_timeout(Some(Duration::from_secs(HANDSHAKE_SECONDS)));
        let Ok(same) = s.try_clone() else { continue };
        let (mut link, said) = match office::again(s, &keys, kept, rng) {
            Ok(l) => l,
            Err(office::Error::Refused(office::Refusal::Stranger)) => return Err(Away::Removed),
            Err(e) => {
                last = format!("{to}: {e:?}");
                continue;
            }
        };
        let sent = link.send(request.to_json().as_bytes()).and_then(|_| link.recv());
        let reply = match sent {
            Ok(r) => r,
            Err(e) => {
                last = format!("{to}: {e:?}");
                continue;
            }
        };
        let v = std::str::from_utf8(&reply).ok().and_then(|t| phai_json::parse(t).ok()).ok_or_else(|| Away::Gone(format!("{to}: an answer that is not JSON")))?;
        // found somewhere else than kept, or the Server renamed (set-hostname; its key is the one
        // kept, so the name it says is its own): keep where it is and what it is called now, so
        // mDNS looks for the new name when the address changes too
        if let Some(now) = kept_now(kept, &to.to_string(), &said) {
            let _ = crate::link::write_atomic(&desk.link.join("office"), &now.to_text(), false);
            // รีโมทไผ่'s relay follows the Server to its new address
            if let Err(e) = relay_settings(&desk.etc, now.address.as_deref()) {
                eprintln!("phaid: {}: {e}", RELAY_SETTINGS);
            }
        }
        return Ok((link, same, v));
    }
    Err(Away::Gone(last))
}

/// รีโมทไผ่'s settings for the whole machine (phai-desk's linux/agent registry.rs: root's file, the agent only reads
/// it), under `etc`: the office's relay (ศูนย์รีโมทไผ่, phai-desk-relay on the Server, port 5601) is the Server this
/// machine joined, so its agent waits there under its ID with its own key.
pub const RELAY_SETTINGS: &str = "phai-desk/settings.json";
/// The key as it stands in the JSON text (each backslash escaped): `Software\Monrak\PhaiDesk` once read.
const DESK_KEY: &str = "Software\\\\Monrak\\\\PhaiDesk";

/// The file's text for the Server at `address` (`IP:PORT` as kept, or a bare host): the host alone and the relay's port.
pub fn relay_text(address: &str) -> Option<String> {
    let host = match address.parse::<std::net::SocketAddr>() {
        Ok(a) => a.ip().to_string(),
        Err(_) => address.rsplit_once(':').filter(|(h, p)| !h.contains(':') && p.parse::<u16>().is_ok()).map_or(address, |(h, _)| h).to_string(),
    };
    // only what a host name or an address holds: nothing that could close the JSON string
    let fine = !host.is_empty() && host.len() <= 253 && host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'));
    fine.then(|| format!("{{ \"{DESK_KEY}\": {{ \"Setup:RelayHost\": \"{host}\", \"Setup:RelayPort\": \"{}\" }} }}\n", crate::desk_centre::PORT))
}

/// Writes the relay's settings for the Server at `address` (joined, or found at a new address), or with `None`
/// (the office left) takes away a file this wrote; a file the keeper wrote otherwise is left as it is.
pub fn relay_settings(etc: &Path, address: Option<&str>) -> std::io::Result<()> {
    let file = etc.join(RELAY_SETTINGS);
    let ours = |t: &str| t.starts_with(&format!("{{ \"{DESK_KEY}\": {{ \"Setup:RelayHost\": ")) && t.lines().count() == 1;
    let now = std::fs::read_to_string(&file).ok();
    if now.as_deref().is_some_and(|t| !ours(t)) {
        return Ok(());
    }
    match address.and_then(relay_text) {
        Some(text) if now.as_deref() != Some(text.as_str()) => {
            if let Some(dir) = file.parent() {
                std::fs::create_dir_all(dir)?;
            }
            crate::link::write_atomic(&file, &text, false)
        }
        Some(_) => Ok(()),
        None if address.is_none() && now.is_some() => std::fs::remove_file(&file),
        None => Ok(()),
    }
}

/// What to keep of the office after the Server answered at `at` saying it is `said`: `None` when
/// nothing changed. A name that is not a host name (an older Server, a broken hello) is not kept.
fn kept_now(kept: &Kept, at: &str, said: &str) -> Option<Kept> {
    let mut now = kept.clone();
    now.address = Some(at.to_string());
    if office::good_name(said) && !said.eq_ignore_ascii_case(&kept.server_name) {
        now.server_name = said.to_string();
    }
    (now != *kept).then_some(now)
}

/// One request to the Server and its answer.
fn ask(desk: &Desk, kept: &Kept, request: &Value, rng: Rng) -> Result<Value, Away> {
    talk(desk, kept, request, rng).map(|(_, _, v)| v)
}

pub(crate) fn read_kept(desk: &Desk) -> Result<Kept, Fault> {
    std::fs::read_to_string(desk.link.join("office")).ok().and_then(|t| Kept::parse(&t)).ok_or_else(|| fault("not-joined: this machine is in no office (phai join ADDRESS PIN)"))
}

fn read(desk: &Desk, n: &str) -> Result<String, Fault> {
    std::fs::read_to_string(desk.etc.join(n)).map_err(|e| fault(format!("{}/{n}: {e}", desk.etc.display())))
}

fn write(desk: &Desk, n: &str, text: &str, mode: u32) -> Result<(), Fault> {
    crate::dir::write_over(&desk.etc.join(n), text, mode).map_err(|e| fault(format!("{}/{n}: {e}", desk.etc.display())))
}

/// The person's home: made 0700 and theirs if missing; one that is there is left as it is.
fn home(desk: &Desk, a: &Account) {
    let h = desk.home.join(&a.login);
    if h.exists() {
        return;
    }
    if let Err(e) = std::fs::create_dir_all(&h) {
        eprintln!("phaid: {}: {e}", h.display());
        return;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&h, std::fs::Permissions::from_mode(0o700));
        let _ = std::os::unix::fs::chown(&h, Some(a.uid), Some(phai_directory::OFFICE_GID));
    }
}

/// Where `login`'s policy is kept on this Desktop (root's), for a sign-in while the Server is away.
fn policy_file(desk: &Desk, login: &str) -> PathBuf {
    desk.link.join("policy").join(login)
}

/// Keeps the policy the Server gave `login` (none: the file goes).
fn keep_policy(desk: &Desk, login: &str, p: &Policy) {
    let f = policy_file(desk, login);
    if p.is_empty() {
        let _ = std::fs::remove_file(&f);
        return;
    }
    let dir = desk.link.join("policy");
    if let Err(e) = std::fs::create_dir_all(&dir).and_then(|_| crate::dir::write_over(&f, &(p.to_value().to_json() + "\n"), 0o600)) {
        eprintln!("phaid: {}: {e}", f.display());
    }
}

/// The policy kept for `login`: none if there is none, or it cannot be read.
pub(crate) fn kept_policy(desk: &Desk, login: &str) -> Policy {
    std::fs::read_to_string(policy_file(desk, login)).ok().and_then(|t| phai_json::parse(&t).ok()).and_then(|v| Policy::from_value(&v, false).ok()).unwrap_or_default()
}

/// The remembered copy, when the Server cannot be asked.
fn offline(desk: &Desk, login: &str, password: &str, why: &str) -> Result<Value, Fault> {
    let (passwd, shadow) = (read(desk, "passwd")?, read(desk, "shadow").unwrap_or_default());
    if !sign::is_office(&passwd, login) {
        eprintln!("phaid: office sign-in of {login}: the Server is away ({why}) and {login} was never remembered here");
        return Ok(refused("away", "ติดต่อเซิร์ฟเวอร์ไม่ได้ และเครื่องนี้ยังไม่เคยจำบัญชีนี้ไว้"));
    }
    let hash = shadow.lines().find(|l| l.split(':').next() == Some(login)).and_then(|l| l.split(':').nth(1)).unwrap_or("");
    if hash.starts_with('$') && phai_crypto::shacrypt::verify(password.as_bytes(), hash) {
        eprintln!("phaid: office sign-in of {login}: remembered copy (the Server is away: {why})");
        Ok(answer(true, vec![("login", Value::from(login)), ("online", Value::from(false)), ("policy", kept_policy(desk, login).to_value())]))
    } else {
        Ok(refused(No::Wrong.word(), No::Wrong.thai()))
    }
}

/// `office-sign-in`: `{"ok":true,"login","online","must_change"}` or `{"ok":false,"why","thai"}`.
pub fn sign_in_at(desk: &Desk, login: &str, password: &str, today: u64, rng: Rng) -> Result<Value, Fault> {
    let Some(login) = phai_sys::login::typed(login).filter(|_| !password.is_empty() && password.len() <= 1024) else {
        return Ok(refused(No::Wrong.word(), No::Wrong.thai()));
    };
    let login = login.as_str();
    let kept = read_kept(desk)?;
    let request = Value::object([("do", Value::from("sign-in")), ("login", Value::from(login)), ("password", Value::from(password))]);
    let v = match ask(desk, &kept, &request, rng) {
        Ok(v) => v,
        Err(Away::Removed) => return Ok(refused("removed", "เซิร์ฟเวอร์เอาเครื่องนี้ออกจากออฟฟิศแล้ว ติดต่อผู้ดูแลออฟฟิศ")),
        Err(Away::Gone(why)) => return offline(desk, login, password, &why),
    };
    if v.get("ok").and_then(Value::as_bool) != Some(true) {
        let why = v.get("why").and_then(Value::as_str).unwrap_or("");
        return match No::from_word(why) {
            Some(No::Off) => {
                // the remembered copy may not let them in either
                let _users = crate::dir::alone(&desk.etc);
                let (passwd, shadow) = (read(desk, "passwd")?, read(desk, "shadow").unwrap_or_default());
                if sign::is_office(&passwd, login) {
                    write(desk, "shadow", &sign::lock(&passwd, &shadow, login), 0o640)?;
                }
                Ok(refused(why, No::Off.thai()))
            }
            Some(n) => Ok(refused(why, n.thai())),
            // the Server could not read its directory, or does not know the question
            None => offline(desk, login, password, &format!("the Server answered {why:?}")),
        };
    }
    let a = v.get("account").ok_or_else(|| fault("the Server's answer has no account")).and_then(|a| Account::from_value(a).map_err(|e| fault(format!("the Server's account: {e}"))))?;
    if a.login != login {
        return Err(fault("the Server answered for someone else"));
    }
    let hash = crate::dir::hash(password); // slow on purpose: before the others are kept waiting
    let users = crate::dir::alone(&desk.etc);
    let (passwd, group, shadow) = (read(desk, "passwd")?, read(desk, "group")?, read(desk, "shadow").unwrap_or_default());
    let (p, g, s) = match sign::remember(&passwd, &group, &shadow, &a, &hash, today) {
        Ok(t) => t,
        Err(c) => return Ok(refused("clash", &c.thai())),
    };
    // shadow first: a passwd line without its shadow line cannot sign in; the other way can't either
    write(desk, "shadow", &s, 0o640)?;
    write(desk, "group", &g, 0o644)?;
    write(desk, "passwd", &p, 0o644)?;
    drop(users);
    home(desk, &a);
    keep_policy(desk, login, &a.policy);
    eprintln!("phaid: office sign-in of {login} (uid {}): the Server said yes{}", a.uid, if a.policy.is_empty() { String::new() } else { format!("; policy: {}", a.policy.describe()) });
    // the shares, mounted for this person with the token the Server gave (docs/link.md)
    if let (true, Some(token)) = (desk.mount, v.get("token").and_then(Value::as_str)) {
        let gid = sign::primary_gid(&p, login).unwrap_or(a.uid);
        if let Some(old) = crate::office_fs::start(login, a.uid, gid, token) {
            // signed in again with the shares still mounted: the token they had is dropped at the
            // Server, in a thread so the sign-in is not kept waiting
            let (d, kept) = (Desk::machine(), kept.clone());
            std::thread::spawn(move || {
                let _ = ask(&d, &kept, &Value::object([("do", Value::from("sign-out")), ("token", Value::from(old.as_str()))]), rng);
            });
        }
    }
    Ok(answer(true, vec![("login", Value::from(login)), ("online", Value::from(true)), ("must_change", Value::from(a.must_change)), ("policy", a.policy.to_value())]))
}

/// `office-password`: a new password, set at the Server (it must be reached), and the
/// remembered copy made from it.
pub fn password_at(desk: &Desk, login: &str, old: &str, new: &str, rng: Rng) -> Result<Value, Fault> {
    if new.chars().count() < 8 {
        return Ok(refused("short", "รหัสผ่านใหม่ต้องยาวอย่างน้อย 8 ตัว"));
    }
    let Some(login) = phai_sys::login::typed(login).filter(|_| new.len() <= 1024) else {
        return Ok(refused(No::Wrong.word(), No::Wrong.thai()));
    };
    let login = login.as_str();
    let kept = read_kept(desk)?;
    let request = Value::object([("do", Value::from("password")), ("login", Value::from(login)), ("old", Value::from(old)), ("new", Value::from(new))]);
    let v = match ask(desk, &kept, &request, rng) {
        Ok(v) => v,
        Err(Away::Removed) => return Ok(refused("removed", "เซิร์ฟเวอร์เอาเครื่องนี้ออกจากออฟฟิศแล้ว ติดต่อผู้ดูแลออฟฟิศ")),
        Err(Away::Gone(_)) => return Ok(refused("away", "ติดต่อเซิร์ฟเวอร์ไม่ได้ เปลี่ยนรหัสผ่านได้เมื่อเครื่องต่อกับเซิร์ฟเวอร์")),
    };
    if v.get("ok").and_then(Value::as_bool) != Some(true) {
        let why = v.get("why").and_then(Value::as_str).unwrap_or("server");
        let thai = match (No::from_word(why), why) {
            (Some(n), _) => n.thai(),
            (None, "short") => "",
            _ => "เซิร์ฟเวอร์เปลี่ยนรหัสผ่านไม่ได้ ลองใหม่อีกครั้ง",
        };
        if why == "short" {
            // the office's policy may ask for more than 8
            let least = v.get("min").and_then(Value::as_u64).unwrap_or(8).clamp(8, 64);
            return Ok(refused(why, &format!("รหัสผ่านใหม่ต้องยาวอย่างน้อย {least} ตัว ตามนโยบายของออฟฟิศ")));
        }
        return Ok(refused(why, thai));
    }
    let h = crate::dir::hash(new);
    let _users = crate::dir::alone(&desk.etc);
    let (passwd, shadow) = (read(desk, "passwd")?, read(desk, "shadow").unwrap_or_default());
    if sign::is_office(&passwd, login) {
        let s: String = shadow
            .lines()
            .map(|l| {
                let f: Vec<&str> = l.splitn(3, ':').collect();
                if f.len() == 3 && f[0] == login {
                    format!("{login}:{h}:{}\n", f[2])
                } else {
                    format!("{l}\n")
                }
            })
            .collect();
        write(desk, "shadow", &s, 0o640)?;
    }
    eprintln!("phaid: {login} set a new password at the Server");
    Ok(answer(true, vec![("login", Value::from(login))]))
}

/// `office-sign-out` (a Desktop, at logout): the person's shares unmounted and the Server told to
/// drop their token. Anyone may be signed out: with no shares mounted, nothing is done. A Server
/// that does not answer is not waited for (the token runs out by itself in 24 hours).
pub fn sign_out_at(desk: &Desk, login: &str, rng: Rng) -> Result<Value, Fault> {
    let Some(login) = phai_sys::login::typed(login) else {
        return Err(Fault::new(Code::BadArgs, "no such login"));
    };
    let login = login.as_str();
    let token = if desk.mount { crate::office_fs::stop(login) } else { None };
    let told = match (token, read_kept(desk)) {
        (Some(t), Ok(kept)) => ask(desk, &kept, &Value::object([("do", Value::from("sign-out")), ("token", Value::from(t.as_str()))]), rng).is_ok_and(|v| v.get("ok").and_then(Value::as_bool) == Some(true)),
        _ => false,
    };
    Ok(answer(true, vec![("login", Value::from(login)), ("told", Value::from(told))]))
}

/// Where the office's authority is kept on this Desktop.
fn ca_file(desk: &Desk) -> PathBuf {
    desk.etc.join("phai/tls/office-ca.der")
}

/// The office's other authority while it moves (บร5ข), trusted beside the first.
fn ca_also_file(desk: &Desk) -> PathBuf {
    desk.etc.join("phai/tls/office-ca-also.der")
}

/// A CA's certificate from its hex, or None.
fn ca_from_hex(hex: &str) -> Option<(Vec<u8>, phai_tls::cert::Cert)> {
    let der: Vec<u8> = (hex.len() % 2 == 0 && hex.len() <= 16384).then(|| (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok()).collect::<Option<Vec<u8>>>()).flatten()?;
    let c = phai_tls::cert::Cert::parse(&der)?;
    Some((der, c))
}

/// `der` written to `file` whole when it differs (true), or `file` taken away when `der` is None.
fn keep_file(file: &Path, der: Option<&[u8]>) -> Result<bool, Fault> {
    let Some(der) = der else {
        return match std::fs::remove_file(file) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(fault(format!("{}: {e}", file.display()))),
        };
    };
    if std::fs::read(file).is_ok_and(|old| old == der) {
        return Ok(false);
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| fault(format!("{}: {e}", dir.display())))?;
    }
    let tmp = file.with_extension("der.new");
    std::fs::write(&tmp, der).and_then(|_| std::fs::rename(&tmp, file)).map_err(|e| fault(format!("{}: {e}", file.display())))?;
    Ok(true)
}

/// บร3: the office's authority taken from the Server over phai-link (whose key was checked) and
/// kept where phai-tls's programs trust it beside the system's (/etc/phai/tls/office-ca.der, apart
/// from the Desktop's own authority, ca.der, which its own pages use): the office's
/// pages, ipps and mail are trusted with no copy by hand. Taken when the machine joins, when phaid
/// starts and once a day (the Server's authority made again with wider limits, บร1, comes so).
/// What is not a CA's certificate is refused and the one kept stays.
pub fn take_ca_at(desk: &Desk, rng: Rng) -> Result<Value, Fault> {
    let kept = read_kept(desk)?;
    let v = ask(desk, &kept, &Value::object([("do", Value::from("ca"))]), rng).map_err(|e| fault(format!("the Server: {e:?}")))?;
    if v.get("ok").and_then(Value::as_bool) != Some(true) {
        return Ok(answer(false, vec![("why", Value::from(v.get("why").and_then(Value::as_str).unwrap_or("no-ca")))]));
    }
    let Some((der, cert)) = ca_from_hex(v.get("der").and_then(Value::as_str).unwrap_or("")) else { return Err(fault("the Server's authority is not a certificate")) };
    if !cert.is_ca {
        return Err(fault("the Server gave a certificate that is not an authority's"));
    }
    // บร5ข: the other authority while the office moves; one that is not a CA's is not kept
    let also = v.get("also").and_then(Value::as_str).and_then(ca_from_hex).filter(|(d, c)| c.is_ca && *d != der);
    if v.get("also").is_some() && also.is_none() {
        eprintln!("phaid: the Server's other authority is not an authority's certificate; not trusted");
    }
    let changed = keep_file(&ca_file(desk), Some(&der))?;
    if changed {
        eprintln!("phaid: the office's authority from {} kept ({})", kept.server_name, if cert.constraints.is_some() { "limited to the office's names" } else { "not limited" });
    }
    let also_changed = keep_file(&ca_also_file(desk), also.as_ref().map(|(d, _)| d.as_slice()))?;
    if also_changed {
        eprintln!("phaid: the office's other authority {}", if also.is_some() { "kept beside it (the office is moving to a new one)" } else { "no longer trusted (the move is over)" });
    }
    Ok(answer(true, vec![("changed", Value::from(changed || also_changed)), ("limited", Value::from(cert.constraints.is_some())), ("also", Value::from(also.is_some()))]))
}

/// The machine's certificate from the office (บร4) and its key, made here and never sent.
pub fn machine_files(desk: &Desk) -> (PathBuf, PathBuf) {
    (desk.etc.join("phai/tls/machine.der"), desk.etc.join("phai/tls/machine.key"))
}

/// The machine's certificate (บร4): kept while it is the office authority's, for this key, and
/// over a third of its life is left; else a new key is made here (its private half stays, 0600),
/// its public half sent over phai-link, and what comes back checked before it is kept: a client
/// certificate for that key, signed by the office's authority.
pub fn take_machine_cert_at(desk: &Desk, rng: Rng, now: i64) -> Result<Value, Fault> {
    use phai_tls::cert::Cert;
    let ca = std::fs::read(ca_file(desk)).ok().and_then(|d| Cert::parse(&d)).ok_or_else(|| fault("no office authority here yet"))?;
    let (cert_file, key_file) = machine_files(desk);
    let mine = |der: &[u8], key: &[u8; 32]| {
        Cert::parse(der).filter(|c| c.for_clients() && !c.is_ca && c.signed_by(&ca) && phai_crypto::p256::public_key(key).is_some_and(|p| matches!(&c.key, phai_tls::cert::Key::P256(k) if k.as_slice() == p.as_slice())))
    };
    if let (Ok(der), Ok(key)) = (std::fs::read(&cert_file), std::fs::read(&key_file)) {
        if let Ok(key) = <[u8; 32]>::try_from(key.as_slice()) {
            if let Some(c) = mine(&der, &key).filter(|c| now < c.not_after - (c.not_after - c.not_before).max(0) / 3) {
                // still good unless the office revoked it alone (its key thought known): then a
                // new key and certificate. A machine removed from the office gets none: the
                // Server no longer knows it
                let listed = read_kept(desk).ok().and_then(|kept| ask(desk, &kept, &Value::object([("do", Value::from("crl"))]), rng).ok()).and_then(|v| v.get("der").and_then(Value::as_str).and_then(crate::link::unhex)).and_then(|d| phai_tls::cert::Crl::parse(&d)).filter(|l| l.signed_by(&ca));
                if !listed.is_some_and(|l| l.revokes(&c)) {
                    return Ok(answer(true, vec![("changed", Value::from(false))]));
                }
                eprintln!("phaid: the machine's certificate was revoked by the office: a new one asked for");
            }
        }
    }
    let kept = read_kept(desk)?;
    let mut r = [0u8; 32];
    rng(&mut r);
    let key = phai_tls::x509::key_from(r);
    let public = phai_crypto::p256::public_key(&key).ok_or_else(|| fault("no key"))?;
    let v = ask(desk, &kept, &Value::object([("do", Value::from("machine-cert")), ("key", Value::from(phai_link::office::hex(&public).as_str()))]), rng).map_err(|e| fault(format!("the Server: {e:?}")))?;
    if v.get("ok").and_then(Value::as_bool) != Some(true) {
        return Ok(answer(false, vec![("why", Value::from(v.get("why").and_then(Value::as_str).unwrap_or("refused")))]));
    }
    let der = v.get("der").and_then(Value::as_str).and_then(crate::link::unhex).ok_or_else(|| fault("the Server's certificate is not hex"))?;
    let c = mine(&der, &key).ok_or_else(|| fault("the Server gave a certificate that is not this machine's under the office's authority"))?;
    if let Some(dir) = cert_file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| fault(format!("{}: {e}", dir.display())))?;
    }
    let write = |file: &Path, bytes: &[u8], secret: bool| -> std::io::Result<()> {
        let tmp = file.with_extension("new");
        let _ = std::fs::remove_file(&tmp);
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(if secret { 0o600 } else { 0o644 });
        }
        #[cfg(not(unix))]
        let _ = secret;
        std::io::Write::write_all(&mut o.open(&tmp)?, bytes)?;
        std::fs::rename(&tmp, file)
    };
    write(&key_file, &key, true).and_then(|_| write(&cert_file, &der, false)).map_err(|e| fault(format!("{}: {e}", cert_file.display())))?;
    eprintln!("phaid: the machine's certificate from {} kept ({})", kept.server_name, c.dns_names.join(", "));
    Ok(answer(true, vec![("changed", Value::from(true))]))
}

/// The office's authority kept fresh while phaid runs (a Desktop in an office): at the start, then
/// once a day; an hour after a try the Server did not answer.
pub fn keep_ca() {
    let _ = std::thread::Builder::new().name("office-ca".into()).spawn(|| loop {
        let desk = Desk::machine();
        let wait = match read_kept(&desk) {
            Err(_) => 3600,
            Ok(_) => match take_ca_at(&desk, crate::link::urandom) {
                // while the office moves to a new authority, looked at hourly (บร5ข)
                Ok(v) => match (take_machine_cert_at(&desk, crate::link::urandom, crate::link::now() as i64), v.get("also").and_then(Value::as_bool) == Some(true)) {
                    (Ok(_), true) => 3600,
                    (Ok(_), false) => 86400,
                    (Err(e), _) => {
                        eprintln!("phaid: the machine's certificate: {}", e.message);
                        3600
                    }
                },
                Err(e) => {
                    eprintln!("phaid: the office's authority: {}", e.message);
                    3600
                }
            },
        };
        std::thread::sleep(Duration::from_secs(wait));
    });
}

/// `office-leave` (a Desktop): the Server is told (when it answers) to take this machine off its
/// list; every office person remembered here is locked (their homes stay: their files are
/// theirs); the office is forgotten. A Server that does not answer is not waited for: the
/// machine leaves anyway, and the answer says the Server still lists it.
pub fn leave_at(desk: &Desk, rng: Rng) -> Result<Value, Fault> {
    let kept = read_kept(desk)?;
    // the shares of whoever is signed in go first (the Server forgets their tokens with the machine)
    if desk.mount {
        crate::office_fs::stop_all();
    }
    let told = match ask(desk, &kept, &Value::object([("do", Value::from("leave"))]), rng) {
        Ok(v) => v.get("ok").and_then(Value::as_bool) == Some(true),
        // already off its list
        Err(Away::Removed) => true,
        Err(Away::Gone(why)) => {
            eprintln!("phaid: leaving the office of {}: the Server is away ({why})", kept.server_name);
            false
        }
    };
    let users = crate::dir::alone(&desk.etc);
    let (passwd, shadow) = (read(desk, "passwd")?, read(desk, "shadow").unwrap_or_default());
    let people = sign::office_people(&passwd);
    let locked = people.iter().fold(shadow.clone(), |s, p| sign::lock(&passwd, &s, p));
    if locked != shadow {
        write(desk, "shadow", &locked, 0o640)?;
    }
    drop(users);
    if let Err(e) = relay_settings(&desk.etc, None) {
        eprintln!("phaid: {RELAY_SETTINGS}: {e}");
    }
    match std::fs::remove_file(desk.link.join("office")) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(fault(format!("{}/office: {e}", desk.link.display()))),
    }
    // its authority no longer trusted here, and the machine's certificate from it gone (บร4: the
    // Server revokes it too)
    let _ = std::fs::remove_file(ca_file(desk));
    let _ = std::fs::remove_file(ca_also_file(desk));
    let (cert, key) = machine_files(desk);
    let _ = std::fs::remove_file(cert);
    let _ = std::fs::remove_file(key);
    eprintln!("phaid: left the office of {} (the Server {}; {} office people locked here)", kept.server_name, if told { "was told" } else { "still lists this machine" }, people.len());
    Ok(answer(true, vec![("server", Value::from(kept.server_name.as_str())), ("told", Value::from(told)), ("locked", Value::from(people.len() as u64))]))
}

/// The Phai Servers among what answered `_phai._tcp` (a Desktop answers too, and is left out),
/// each once by its address, sorted by name: `{"name","address","version"}`.
pub fn servers(found: &[phai_discover::Found]) -> Vec<Value> {
    let mut out: Vec<(String, String, String)> = Vec::new();
    for f in found {
        let txt = |k: &str| f.txt.iter().find_map(|t| t.strip_prefix(k).and_then(|v| v.strip_prefix('='))).unwrap_or("");
        if txt("edition") != "server" {
            continue;
        }
        let Some(ip) = f.addr else { continue };
        let name = f.host.trim_end_matches('.').trim_end_matches(".local").to_string();
        let name = if name.is_empty() { f.instance.clone() } else { name };
        if name.is_empty() || name.len() > 255 || out.iter().any(|(_, a, _)| *a == ip.to_string()) {
            continue;
        }
        out.push((name, ip.to_string(), txt("version").chars().take(32).collect()));
        // a network that answers with thousands is not listed past a page
        if out.len() >= 256 {
            break;
        }
    }
    out.sort();
    out.into_iter().map(|(n, a, v)| Value::object([("name", Value::from(n.as_str())), ("address", Value::from(a.as_str())), ("version", Value::from(v.as_str()))])).collect()
}

/// `office-find`: the Servers on this machine's networks, asked by mDNS for two seconds.
pub fn find() -> Result<Value, Fault> {
    #[cfg(unix)]
    let found = phai_discover::net::browse("_phai._tcp", Duration::from_secs(2)).map_err(|e| fault(format!("mDNS: {e}")))?;
    #[cfg(not(unix))]
    let found: Vec<phai_discover::Found> = vec![];
    Ok(Value::object([("servers", Value::Array(servers(&found)))]))
}

pub fn command(req: &Request) -> Result<Value, Fault> {
    let t = |n| crate::text_arg(req, n).unwrap_or_default();
    let desk = Desk::machine();
    match req.cmd.as_str() {
        "office-sign-in" => sign_in_at(&desk, t("login"), t("password"), crate::link::now() / 86400, crate::link::urandom),
        "office-password" => password_at(&desk, t("login"), t("old"), t("new"), crate::link::urandom),
        "office-leave" => leave_at(&desk, crate::link::urandom),
        "office-sign-out" => sign_out_at(&desk, t("login"), crate::link::urandom),
        "office-find" => find(),
        other => Err(Fault::new(Code::UnknownCommand, format!("no command {other:?}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dir::Place;
    use crate::link::Here;
    use std::net::TcpListener;
    use std::sync::Arc;

    fn rng(b: &mut [u8]) {
        crate::link::urandom(b)
    }

    /// รีโมทไผ่'s relay is the Server joined (phai-desk's `Setup:RelayHost`): written on joining, moved with the
    /// Server, taken away on leaving; a file the keeper wrote is never touched; an address that is not one writes nothing.
    #[test]
    fn the_relay_is_the_server_joined() {
        let etc = std::env::temp_dir().join(format!("phaid-relay-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&etc);
        let file = etc.join(RELAY_SETTINGS);
        relay_settings(&etc, Some("192.168.50.1:7419")).unwrap();
        let t = std::fs::read_to_string(&file).unwrap();
        let v = phai_json::parse(&t).unwrap();
        let o = v.get("Software\\Monrak\\PhaiDesk").expect("the key phai-desk reads");
        assert_eq!(o.get("Setup:RelayHost").and_then(phai_json::Value::as_str), Some("192.168.50.1"));
        assert_eq!(o.get("Setup:RelayPort").and_then(phai_json::Value::as_str), Some("5601"));
        relay_settings(&etc, Some("[fe80::1]:7419")).unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("\"fe80::1\""), "moved, IPv6 too");
        assert_eq!(relay_text("office.local"), Some(format!("{{ \"{DESK_KEY}\": {{ \"Setup:RelayHost\": \"office.local\", \"Setup:RelayPort\": \"5601\" }} }}\n")));
        assert_eq!(relay_text("evil\", \"x"), None, "nothing that closes the string");
        assert_eq!(relay_text(""), None);
        relay_settings(&etc, None).unwrap();
        assert!(!file.exists(), "left: taken away");
        // the keeper's own file stays, whatever happens
        std::fs::write(&file, "{ \"Software\\\\Monrak\\\\PhaiDesk\": { \"Setup:Language\": \"en\" } }\n").unwrap();
        relay_settings(&etc, Some("192.168.50.1:7419")).unwrap();
        relay_settings(&etc, None).unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("Setup:Language"));
        let _ = std::fs::remove_dir_all(&etc);
    }

    /// A Server renamed (set-hostname) is kept by its new name, with the address it answered at;
    /// nothing written when nothing changed; a name that is not one is not kept.
    #[test]
    fn the_server_s_new_name_is_kept() {
        let kept = Kept { server_key: [7; 32], server_name: "office".into(), my_name: "desk-1".into(), address: Some("192.168.50.1:7445".into()) };
        assert_eq!(kept_now(&kept, "192.168.50.1:7445", "office"), None);
        assert_eq!(kept_now(&kept, "192.168.50.1:7445", "OFFICE"), None, "the same name in other case");
        let renamed = kept_now(&kept, "192.168.50.1:7445", "srv-2").unwrap();
        assert_eq!((renamed.server_name.as_str(), renamed.address.as_deref()), ("srv-2", Some("192.168.50.1:7445")));
        assert_eq!(Kept::parse(&renamed.to_text()), Some(renamed.clone()), "read back from the file");
        let moved = kept_now(&kept, "192.168.50.9:7445", "office").unwrap();
        assert_eq!((moved.server_name.as_str(), moved.address.as_deref()), ("office", Some("192.168.50.9:7445")));
        assert_eq!(kept_now(&kept, "192.168.50.1:7445", "two words").map(|k| k.server_name), None);
        assert_eq!(kept_now(&kept, "192.168.50.1:7445", ""), None);
    }

    /// บร5ข: the other authority while the office moves: read from hex only when it is a
    /// certificate, written whole when it changed, taken away when the Server stops giving it.
    #[test]
    fn the_other_authority_while_the_office_moves() {
        let ca = phai_tls::x509::make_ca_limited("Phai Server CA srv 2", phai_tls::x509::key_from([5; 32]), [5; 16], 1_797_000_000, None).unwrap();
        let hex: String = ca.der.iter().map(|b| format!("{b:02x}")).collect();
        let (der, c) = ca_from_hex(&hex).unwrap();
        assert!(c.is_ca && der == ca.der);
        assert!(ca_from_hex(&hex[1..]).is_none() && ca_from_hex("zz").is_none() && ca_from_hex("00").is_none());
        assert!(ca_from_hex(&"00".repeat(9000)).is_none(), "no more than 8 KiB");
        let d = std::env::temp_dir().join(format!("phaid-ca-also-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let f = d.join("tls/office-ca-also.der");
        assert!(keep_file(&f, Some(&der)).unwrap(), "made, its folder too");
        assert!(!keep_file(&f, Some(&der)).unwrap(), "the same: nothing written");
        assert_eq!(std::fs::read(&f).unwrap(), der);
        assert!(keep_file(&f, None).unwrap());
        assert!(!f.exists());
        assert!(!keep_file(&f, None).unwrap(), "already gone");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// บร3: a Desktop takes the office's authority from its Server over phai-link, keeps it while
    /// it is the same, refuses what is not an authority's, and forgets it when it leaves.
    #[test]
    fn a_desktop_takes_the_offices_authority() {
        let root = std::env::temp_dir().join(format!("phaid-desk-ca-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (sd, dd, etc, home) = (root.join("server"), root.join("desk"), root.join("etc"), root.join("home"));
        for d in [&sd, &dd, &etc, &home] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(etc.join("passwd"), "root:x:0:0:root:/root:/bin/sh\n").unwrap();
        std::fs::write(etc.join("shadow"), "root:*:0:0:::::\n").unwrap();
        let key = phai_tls::x509::key_from([3; 32]);
        let limits = phai_tls::x509::Limits::office("home.arpa", "phai-server");
        let ca = phai_tls::x509::make_ca_limited("Phai Server CA phai-server", key, [1; 16], 1_797_000_000, Some(&limits)).unwrap();
        std::fs::write(sd.join("ca.der"), &ca.der).unwrap();
        let mut here = Here::open(&sd, "phai-server", rng).unwrap();
        here.ca = sd.join("ca.der");
        let here = Arc::new(here);
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let h2 = here.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let h = h2.clone();
                std::thread::spawn(move || h.talk(s));
            }
        });
        let desk = Desk { link: dd.clone(), etc: etc.clone(), home, browse: false, mount: false };
        // not in an office: nothing to take
        assert!(take_ca_at(&desk, rng).unwrap_err().message.starts_with("not-joined"));
        let pin = here.command(&Request { id: 1, cmd: "office-pin".into(), args: vec![] }, crate::link::now()).unwrap();
        crate::link::join(&dd, &addr, pin.get("pin").and_then(Value::as_str).unwrap(), Some("desk-1"), rng).unwrap();
        let field = |v: &Value, k: &str| v.get(k).and_then(Value::as_bool);
        let v = take_ca_at(&desk, rng).unwrap();
        assert_eq!((field(&v, "ok"), field(&v, "changed"), field(&v, "limited")), (Some(true), Some(true), Some(true)), "{}", v.to_json());
        assert_eq!(std::fs::read(etc.join("phai/tls/office-ca.der")).unwrap(), ca.der);
        assert_eq!(field(&take_ca_at(&desk, rng).unwrap(), "changed"), Some(false), "the same, not written again");
        // the office keeps its Server's name after asking it (the welcome carries the Desktop's own)
        assert_eq!(read_kept(&desk).unwrap().server_name, "phai-server");
        // the Server's authority made again (wider limits, บร1): taken
        let wider = phai_tls::x509::make_ca_limited("Phai Server CA phai-server", key, [2; 16], 1_797_000_000, Some(&phai_tls::x509::Limits::office("office.example", "phai-server"))).unwrap();
        std::fs::write(sd.join("ca.der"), &wider.der).unwrap();
        assert_eq!(field(&take_ca_at(&desk, rng).unwrap(), "changed"), Some(true));
        assert_eq!(std::fs::read(etc.join("phai/tls/office-ca.der")).unwrap(), wider.der);
        // a server's certificate, not an authority's, or no certificate: refused, the kept one stays
        let leaf = phai_tls::x509::make_server("Phai Server CA phai-server", &key, phai_tls::x509::key_from([4; 32]), &["phai-server".into()], &[], [5; 16], 1_797_000_000).unwrap();
        std::fs::write(sd.join("ca.der"), &leaf.der).unwrap();
        assert!(take_ca_at(&desk, rng).unwrap_err().message.contains("not an authority"));
        std::fs::write(sd.join("ca.der"), b"not der").unwrap();
        assert!(take_ca_at(&desk, rng).unwrap_err().message.contains("not a certificate"));
        std::fs::remove_file(sd.join("ca.der")).unwrap();
        assert_eq!(take_ca_at(&desk, rng).unwrap().get("why").and_then(Value::as_str), Some("no-ca"));
        assert_eq!(std::fs::read(etc.join("phai/tls/office-ca.der")).unwrap(), wider.der);
        // leaving: the authority is no longer trusted here
        leave_at(&desk, rng).unwrap();
        assert!(!etc.join("phai/tls/office-ca.der").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A Server (its directory and phai-link on 127.0.0.1) and a Desktop that joined it, each
    /// with its own folders; then sign-ins as the login page makes them.
    #[test]
    fn a_desktop_signs_in_with_an_office_account() {
        let root = std::env::temp_dir().join(format!("phaid-desk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (sd, dd, etc, home) = (root.join("server"), root.join("desk"), root.join("etc"), root.join("home"));
        for d in [&sd, &dd, &etc, &home] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(etc.join("passwd"), "root:x:0:0:root:/root:/bin/sh\nrung:x:1000:1000:รุ่ง:/home/rung:/bin/sh\n").unwrap();
        std::fs::write(etc.join("group"), "root:x:0:root\nrung:x:1000:\n").unwrap();
        std::fs::write(etc.join("shadow"), "root:*:0:0:::::\nrung:$6$a$b:20000:0:99999:7:::\n").unwrap();

        // the Server's directory: somchai with a password, in sales
        let place = Place { file: sd.join("directory.json"), log: sd.join("directory.log"), etc: None };
        let _one = crate::dir::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::dir::forget();
        let change = |j: &str| crate::dir::command_at(&Request { id: 1, cmd: "dir-change".into(), args: vec![("change".into(), Value::from(j))] }, &place, 1000).unwrap();
        change(r#"{"op":"add-person","login":"somchai","display":"สมชาย ใจดี","password":"รหัสผ่านยาวๆ"}"#);
        change(r#"{"op":"add-group","name":"sales","display":"ฝ่ายขาย"}"#);
        change(r#"{"op":"add-member","group":"sales","member":"somchai"}"#);

        // its phai-link, answering requests with that directory
        let here = Arc::new(Here::open(&sd, "phai-server", rng).unwrap());
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        crate::dir::set_test_place(Some(Place { file: place.file.clone(), log: place.log.clone(), etc: None }));
        let h2 = here.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let h = h2.clone();
                std::thread::spawn(move || h.talk(s));
            }
        });
        let pin = here.command(&Request { id: 1, cmd: "office-pin".into(), args: vec![] }, crate::link::now()).unwrap();
        let pin = pin.get("pin").and_then(Value::as_str).unwrap().to_string();
        crate::link::join(&dd, &addr, &pin, Some("desk-1"), rng).unwrap();
        let desk = Desk { link: dd.clone(), etc: etc.clone(), home: home.clone(), browse: false, mount: false };

        let ok = |v: &Value| v.get("ok").and_then(Value::as_bool) == Some(true);
        let why = |v: &Value| v.get("why").and_then(Value::as_str).unwrap_or("").to_string();

        // right: remembered, with a home; online
        let v = sign_in_at(&desk, "somchai", "รหัสผ่านยาวๆ", 20425, rng).unwrap();
        assert!(ok(&v) && v.get("online").and_then(Value::as_bool) == Some(true), "{}", v.to_json());
        let passwd = std::fs::read_to_string(etc.join("passwd")).unwrap();
        assert!(passwd.starts_with("root:x:0:0:root:/root:/bin/sh\nrung:x:1000:1000:"), "the machine's own lines stay");
        assert!(passwd.contains(":19999:สมชาย ใจดี:/home/somchai:/bin/sh"));
        assert!(std::fs::read_to_string(etc.join("group")).unwrap().contains("sales:x:"));
        assert!(home.join("somchai").is_dir());
        // the address it was found at is kept
        assert_eq!(Kept::parse(&std::fs::read_to_string(dd.join("office")).unwrap()).unwrap().address.as_deref(), Some(addr.as_str()));

        // wrong: the Server's no, no offline yes
        assert_eq!(why(&sign_in_at(&desk, "somchai", "ผิด", 20425, rng).unwrap()), "wrong");
        assert_eq!(why(&sign_in_at(&desk, "nobody", "รหัสผ่านยาวๆ", 20425, rng).unwrap()), "wrong");
        assert_eq!(why(&sign_in_at(&desk, "../etc", "x", 20425, rng).unwrap()), "wrong");
        // the log has each try, with the machine, and no password
        let log = std::fs::read_to_string(&place.log).unwrap();
        assert!(log.contains("desk-1(link) somchai signed in") && log.contains("sign-in of somchai refused: wrong"), "{log}");
        assert!(!log.contains("รหัสผ่านยาวๆ"));

        // sales' policy: told at sign-in, kept here
        change(r#"{"op":"set-policy","who":"sales","password_min":14,"lock_minutes":10,"deny_programs":["foot"]}"#);
        let v = sign_in_at(&desk, "somchai", "รหัสผ่านยาวๆ", 20425, rng).unwrap();
        let p = Policy::from_value(v.get("policy").unwrap(), true).unwrap();
        assert_eq!((p.password_min, p.lock_minutes, p.denies("foot")), (Some(14), Some(10), true), "{}", v.to_json());
        assert_eq!(kept_policy(&desk, "somchai"), p);
        assert!(kept_policy(&desk, "nobody").is_empty());
        // a password as long as the policy asks: 13 letters refused, at the Server and in the pages
        let r = password_at(&desk, "somchai", "รหัสผ่านยาวๆ", "1234567890123", rng).unwrap();
        assert_eq!(why(&r), "short");
        assert!(r.get("thai").and_then(Value::as_str).unwrap().contains("14 ตัว"), "{}", r.to_json());
        let e = crate::dir::command_at(&Request { id: 1, cmd: "dir-change".into(), args: vec![("change".into(), Value::from(r#"{"op":"set-password","login":"somchai","password":"1234567890123"}"#))] }, &place, 1000).unwrap_err();
        assert!(e.message.contains("อย่างน้อย 14 ตัว"), "{}", e.message);
        change(r#"{"op":"set-policy","who":"sales","lock_minutes":10,"deny_programs":["foot"]}"#);

        // a new password at the Server, and the remembered copy made from it
        assert_eq!(why(&password_at(&desk, "somchai", "รหัสผ่านยาวๆ", "สั้น", rng).unwrap()), "short");
        assert!(ok(&password_at(&desk, "somchai", "รหัสผ่านยาวๆ", "รหัสใหม่ของสมชาย", rng).unwrap()));
        assert!(ok(&sign_in_at(&desk, "somchai", "รหัสใหม่ของสมชาย", 20425, rng).unwrap()));
        assert_eq!(why(&sign_in_at(&desk, "somchai", "รหัสผ่านยาวๆ", 20425, rng).unwrap()), "wrong");

        // five wrong in a minute: held, even with the right one
        for _ in 0..5 {
            sign_in_at(&desk, "somchai", "ผิดๆ", 20425, rng).unwrap();
        }
        assert_eq!(why(&sign_in_at(&desk, "somchai", "รหัสใหม่ของสมชาย", 20425, rng).unwrap()), "too-fast");
        crate::dir::clear_tries();

        // the Server away (another address, nothing there): the remembered copy
        let gone = Kept { address: Some("127.0.0.1:1".into()), ..Kept::parse(&std::fs::read_to_string(dd.join("office")).unwrap()).unwrap() };
        crate::link::write_atomic(&dd.join("office"), &gone.to_text(), false).unwrap();
        let v = sign_in_at(&desk, "somchai", "รหัสใหม่ของสมชาย", 20425, rng).unwrap();
        assert!(ok(&v) && v.get("online").and_then(Value::as_bool) == Some(false), "{}", v.to_json());
        assert_eq!(v.get("policy").and_then(|p| p.get("lock_minutes")).and_then(Value::as_u64), Some(10), "the kept policy, offline");
        assert_eq!(why(&sign_in_at(&desk, "somchai", "ผิด", 20425, rng).unwrap()), "wrong");
        assert_eq!(why(&sign_in_at(&desk, "somying", "อะไรก็ได้", 20425, rng).unwrap()), "away", "never remembered here");
        assert_eq!(why(&password_at(&desk, "somchai", "รหัสใหม่ของสมชาย", "อีกรหัสหนึ่ง", rng).unwrap()), "away");

        // back, and the admin turned somchai off: refused, and the remembered copy locked
        let back = Kept { address: Some(addr.clone()), ..gone };
        crate::link::write_atomic(&dd.join("office"), &back.to_text(), false).unwrap();
        change(r#"{"op":"set-person","login":"somchai","enabled":false}"#);
        assert_eq!(why(&sign_in_at(&desk, "somchai", "รหัสใหม่ของสมชาย", 20425, rng).unwrap()), "off");
        crate::link::write_atomic(&dd.join("office"), &Kept { address: Some("127.0.0.1:1".into()), ..back.clone() }.to_text(), false).unwrap();
        assert_eq!(why(&sign_in_at(&desk, "somchai", "รหัสใหม่ของสมชาย", 20425, rng).unwrap()), "wrong", "locked: not even offline");

        // the Server removes the machine: told so
        crate::link::write_atomic(&dd.join("office"), &back.to_text(), false).unwrap();
        here.command(&Request { id: 1, cmd: "office-remove".into(), args: vec![("name".into(), Value::from("desk-1"))] }, crate::link::now()).unwrap();
        assert_eq!(why(&sign_in_at(&desk, "somchai", "รหัสใหม่ของสมชาย", 20425, rng).unwrap()), "removed");

        crate::dir::set_test_place(None);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Leaving: the Server takes the machine off its list, the office people remembered here are
    /// locked, the office is forgotten; a second leave is "not-joined". With the Server away the
    /// machine leaves too, and says the Server still lists it.
    #[test]
    fn a_desktop_leaves_its_office() {
        let root = std::env::temp_dir().join(format!("phaid-leave-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (sd, dd, etc, home) = (root.join("server"), root.join("desk"), root.join("etc"), root.join("home"));
        for d in [&sd, &dd, &etc, &home] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(etc.join("passwd"), "root:x:0:0:root:/root:/bin/sh\nrung:x:1000:1000:รุ่ง:/home/rung:/bin/sh\n").unwrap();
        std::fs::write(etc.join("group"), "root:x:0:root\nrung:x:1000:\n").unwrap();
        std::fs::write(etc.join("shadow"), "root:*:0:0:::::\nrung:$6$a$b:20000:0:99999:7:::\n").unwrap();
        let place = Place { file: sd.join("directory.json"), log: sd.join("directory.log"), etc: None };
        let _one = crate::dir::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::dir::forget();
        crate::dir::command_at(&Request { id: 1, cmd: "dir-change".into(), args: vec![("change".into(), Value::from(r#"{"op":"add-person","login":"somchai","display":"สมชาย","password":"รหัสผ่านยาวๆ"}"#))] }, &place, 1000).unwrap();
        let here = Arc::new(Here::open(&sd, "phai-server", rng).unwrap());
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        crate::dir::set_test_place(Some(Place { file: place.file.clone(), log: place.log.clone(), etc: None }));
        let h2 = here.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let h = h2.clone();
                std::thread::spawn(move || h.talk(s));
            }
        });
        let machines = |h: &Here| h.command(&Request { id: 1, cmd: "office-machines".into(), args: vec![] }, crate::link::now()).unwrap().get("machines").and_then(|m| m.as_array().map(|a| a.len())).unwrap();
        let join = |name: &str| {
            let pin = here.command(&Request { id: 1, cmd: "office-pin".into(), args: vec![("new".into(), Value::from(true))] }, crate::link::now()).unwrap();
            crate::link::join(&dd, &addr, pin.get("pin").and_then(Value::as_str).unwrap(), Some(name), rng).unwrap();
        };
        join("desk-1");
        let desk = Desk { link: dd.clone(), etc: etc.clone(), home: home.clone(), browse: false, mount: false };
        assert!(sign_in_at(&desk, "somchai", "รหัสผ่านยาวๆ", 20425, rng).unwrap().get("ok").and_then(Value::as_bool) == Some(true));
        assert_eq!(machines(&here), 1);

        let v = leave_at(&desk, rng).unwrap();
        assert_eq!(v.get("told").and_then(Value::as_bool), Some(true), "{}", v.to_json());
        assert_eq!(v.get("locked").and_then(Value::as_u64), Some(1));
        assert_eq!(machines(&here), 0, "off the Server's list");
        assert!(!dd.join("office").exists());
        let shadow = std::fs::read_to_string(etc.join("shadow")).unwrap();
        assert!(shadow.contains("somchai:!$") && shadow.contains("rung:$6$a$b:"), "office people locked, the machine's own not: {shadow}");
        assert!(home.join("somchai").is_dir(), "their files stay");
        assert!(leave_at(&desk, rng).unwrap_err().message.starts_with("not-joined"));
        // not in an office: no office sign-in at all
        assert!(sign_in_at(&desk, "somchai", "รหัสผ่านยาวๆ", 20425, rng).unwrap_err().message.starts_with("not-joined"));

        // joined again, signed in again (the hash made anew, unlocked), then left with the Server away
        join("desk-1");
        assert!(sign_in_at(&desk, "somchai", "รหัสผ่านยาวๆ", 20425, rng).unwrap().get("ok").and_then(Value::as_bool) == Some(true));
        assert!(!std::fs::read_to_string(etc.join("shadow")).unwrap().contains("somchai:!"));
        let kept = Kept::parse(&std::fs::read_to_string(dd.join("office")).unwrap()).unwrap();
        crate::link::write_atomic(&dd.join("office"), &Kept { address: Some("127.0.0.1:1".into()), ..kept }.to_text(), false).unwrap();
        let v = leave_at(&desk, rng).unwrap();
        assert_eq!(v.get("told").and_then(Value::as_bool), Some(false));
        assert!(!dd.join("office").exists());
        assert_eq!(machines(&here), 1, "the Server still lists it; its admin removes it");

        crate::dir::set_test_place(None);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// What mDNS found: only Servers, each address once, sorted; a Desktop and an answer with no
    /// address are left out.
    #[test]
    fn servers_among_what_answered() {
        use phai_discover::Found;
        use std::net::Ipv4Addr;
        let f = |inst: &str, host: &str, ip: Option<[u8; 4]>, edition: &str| Found { instance: inst.into(), host: host.into(), addr: ip.map(Ipv4Addr::from), port: 80, txt: vec!["path=/phai/".into(), "version=0.1.0".into(), format!("edition={edition}")], ..Found::default() };
        let found = vec![
            f("Phai Server office", "office.local", Some([192, 168, 1, 2]), "server"),
            f("Phai Desktop desk", "desk.local", Some([192, 168, 1, 9]), "desktop"),
            f("Phai Server again", "office.local", Some([192, 168, 1, 2]), "server"),
            f("Phai Server branch", "branch.local.", Some([10, 0, 0, 5]), "server"),
            f("Phai Server lost", "lost.local", None, "server"),
        ];
        let s = servers(&found);
        let names: Vec<(&str, &str)> = s.iter().map(|v| (v.get("name").and_then(Value::as_str).unwrap(), v.get("address").and_then(Value::as_str).unwrap())).collect();
        assert_eq!(names, vec![("branch", "10.0.0.5"), ("office", "192.168.1.2")]);
        assert_eq!(s[0].get("version").and_then(Value::as_str), Some("0.1.0"));
        // thousands answering: one page
        let many: Vec<Found> = (0..3000u32).map(|i| f("s", &format!("s{i}.local"), Some((0x0a000000 + i).to_be_bytes()), "server")).collect();
        assert_eq!(servers(&many).len(), 256);
    }

    #[test]
    fn not_in_an_office() {
        let root = std::env::temp_dir().join(format!("phaid-desk-none-{}", std::process::id()));
        let desk = Desk { link: root.join("link"), etc: root.join("etc"), home: root.join("home"), browse: false, mount: false };
        let e = sign_in_at(&desk, "somchai", "x", 1, rng).unwrap_err();
        assert!(e.message.starts_with("not-joined"), "{}", e.message);
    }
}
