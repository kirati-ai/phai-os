//! The admin pages over HTTPS (blueprint 2.8, ร7): TLS 1.3 from phai-tls's server side, with a
//! certificate this machine makes for itself.
//!
//! /etc/phai/tls/ holds the machine's own authority (ca.der, ca.key: "Phai Server CA NAME",
//! 10 years) and the server certificate it signs (server.der, server.key: NAME, NAME.local and
//! the machine's addresses, 90 days since บร2). The server certificate is made again when it is missing,
//! has a third of its life left (บร2), or no longer names this machine. The authority's certificate is at
//! /phai/phai-ca.crt (over HTTP too), so a phone or a browser can be told to trust it once.
//! The web role's certificate (web.der, web.key) is made here too, for every site's name.
//!
//! บร1 (blueprint 10.3): the authority is limited to the office's names (nameConstraints: the
//! office's domain, this machine's name, localhost, .local, .home.arpa, .internal, and the private
//! addresses), so its key, were it to leak, could not pass for any name outside on the machines that
//! trust it. An authority made before บร1 is made again with the limits and the same key and name, so
//! what it signed stays good and the machines that trust the old certificate trust what it signs;
//! the old one is kept as ca-unlimited.der. A domain or a machine name set later widens the limits
//! the same way. A name outside them is left out of the certificates (said in the log). Every
//! certificate made is written at the end of `issued`, the register (serial, until, role, names).

use phai_tls::server::ServerConfig;
use phai_tls::x509;
use std::io;
use std::net::IpAddr;
use std::os::unix::fs::OpenOptionsExt;

pub const DIR: &str = "/etc/phai/tls";
/// บร2: a role's certificate lasts 90 days and is made again when a third of it is left, so a lost
/// key is good for weeks, not a year, and a month is left to notice a renewal that fails.
pub const DAYS: i64 = 90;
pub const CA_PATH: &str = "/phai/phai-ca.crt";

/// Random bytes for a key or a serial: an error when the kernel has none, never zeros (the
/// audit's CRITICAL-01: a CA key made from `[0; 32]` would have been kept for 10 years).
pub fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut b = [0u8; N];
    phai_sys::random::fill(&mut b)?;
    Ok(b)
}

fn write_secret(path: &str, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    let _ = std::fs::remove_file(path);
    std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?.write_all(bytes)
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn hostname() -> String {
    std::fs::read_to_string("/etc/hostname").ok().map(|h| h.trim().to_string()).filter(|h| !h.is_empty()).unwrap_or_else(|| "phai".into())
}

/// The authority's certificate (DER), made the first time, limited to the office's names.
pub fn ca() -> io::Result<(Vec<u8>, [u8; 32])> {
    std::fs::create_dir_all(DIR)?;
    let (cert, key) = (format!("{DIR}/ca.der"), format!("{DIR}/ca.key"));
    if let (Ok(c), Ok(k)) = (std::fs::read(&cert), std::fs::read(&key)) {
        if let Ok(k) = <[u8; 32]>::try_from(k.as_slice()) {
            let constraints = phai_tls::cert::Cert::parse(&c).and_then(|p| p.constraints);
            let Some(limits) = x509::Limits::needed(constraints.as_ref(), &office_domain(), &hostname()) else { return Ok((c, k)) };
            // made again with the same key and name: what it signed is still good
            let cn = ca_subject_cn(&c).unwrap_or_else(|| format!("Phai Server CA {}", hostname()));
            let Some(made) = x509::make_ca_limited(&cn, k, random()?, now(), Some(&limits)) else { return Ok((c, k)) };
            if constraints.is_none() {
                let _ = std::fs::write(format!("{DIR}/ca-unlimited.der"), &c);
            }
            write_ca(&made.der)?;
            eprintln!("phaid: the authority limited to {} and the private addresses", limits.dns.join(", "));
            return Ok((made.der, k));
        }
    }
    let limits = x509::Limits::office(&office_domain(), &hostname());
    let made = x509::make_ca_limited(&format!("Phai Server CA {}", hostname()), x509::key_from(random()?), random()?, now(), Some(&limits)).ok_or_else(|| io::Error::other("making the CA"))?;
    write_secret(&key, &made.key)?;
    write_ca(&made.der)?;
    Ok((made.der, made.key))
}

/// ca.der and ca.pem, each written whole and then renamed into place (read by the roles at any time).
fn write_ca(der: &[u8]) -> io::Result<()> {
    for (name, bytes) in [("ca.der", der.to_vec()), ("ca.pem", x509::pem(der).into_bytes())] {
        let tmp = format!("{DIR}/{name}.new");
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(&tmp, format!("{DIR}/{name}"))?;
    }
    Ok(())
}

/// A certificate signed by the authority for the names within its limits, written in the register.
fn issue(what: &str, names: Vec<String>, ips: Vec<IpAddr>) -> io::Result<x509::Made> {
    let (ca_der, ca_key) = ca()?;
    let ca = phai_tls::cert::Cert::parse(&ca_der);
    let (names, ips, out) = x509::keep_within(ca.as_ref().and_then(|c| c.constraints.as_ref()), names, ips);
    if !out.is_empty() {
        eprintln!("phaid: outside the office's names, left out of the {what} certificate: {}", out.join(", "));
    }
    let ca_cn = ca_subject_cn(&ca_der).unwrap_or_else(|| format!("Phai Server CA {}", hostname()));
    let serial: [u8; 16] = random()?;
    let made = x509::make_server_days(&ca_cn, &ca_key, x509::key_from(random()?), &names, &ips, serial, now(), DAYS).ok_or_else(|| io::Error::other(format!("making the {what} certificate")))?;
    let until = phai_tls::cert::Cert::parse(&made.der).map(|c| c.not_after).unwrap_or(0);
    let all: Vec<String> = names.iter().cloned().chain(ips.iter().map(|i| i.to_string())).collect();
    register(&format!("{}\t{until}\t{what}\t{}\n", serial.iter().map(|b| format!("{b:02x}")).collect::<String>(), all.join(",")));
    Ok(made)
}

/// The register of certificates made, written at its end only.
fn register(line: &str) {
    use std::io::Write;
    let f = std::fs::OpenOptions::new().append(true).create(true).mode(0o644).open(format!("{DIR}/issued"));
    if let Err(e) = f.and_then(|mut f| f.write_all(line.as_bytes())) {
        eprintln!("phaid: the certificates' register: {e}");
    }
}

/// Whether a certificate is good under the authority as it is now (signed by it, every name within
/// its limits: one made before บร1 with an address outside is made again at once), names `names`
/// and has over a third of its life left (บร2).
fn good_under(der: &[u8], ca_der: &[u8], names: &[String], ips: &[IpAddr]) -> bool {
    let (Some(c), Some(ca)) = (phai_tls::cert::Cert::parse(der), phai_tls::cert::Cert::parse(ca_der)) else { return false };
    let host = names.first().cloned().or_else(|| ips.first().map(|i| i.to_string())).unwrap_or_default();
    renew_at(c.not_before, c.not_after) > now() && names.iter().all(|n| c.names(n)) && phai_tls::cert::check_chain(&[der.to_vec()], &host, &[ca], now()).is_ok()
}

/// When a certificate is made again: a third of its life before it ends (30 days of 90).
pub fn renew_at(not_before: i64, not_after: i64) -> i64 {
    not_after - (not_after - not_before).max(0) / 3
}

/// The names within the authority's limits (those a certificate is checked against when it is fresh).
fn within_ca(names: Vec<String>, ips: Vec<IpAddr>) -> (Vec<String>, Vec<IpAddr>) {
    let c = std::fs::read(format!("{DIR}/ca.der")).ok().and_then(|d| phai_tls::cert::Cert::parse(&d)).and_then(|c| c.constraints);
    let (n, i, _) = x509::keep_within(c.as_ref(), names, ips);
    (n, i)
}

/// What the server certificate must name now: the host name, NAME.local, and the addresses.
fn wanted() -> (Vec<String>, Vec<IpAddr>) {
    let h = hostname();
    let names = vec![h.clone(), format!("{h}.local"), "localhost".into()];
    // IPv4 and the wider IPv6 addresses (a link-local one needs a zone, which a certificate cannot name)
    let here = phai_discover::net::here();
    let mut ips: Vec<IpAddr> = here.v4.iter().map(|a| IpAddr::V4(a.0)).collect();
    ips.extend(here.v6.iter().filter(|a| !a.link_local()).map(|a| IpAddr::V6(a.ip)));
    ips.push(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST));
    ips.push(IpAddr::V6(std::net::Ipv6Addr::LOCALHOST));
    (names, ips)
}

/// The server's certificate and key, made again when needed.
pub fn config() -> io::Result<ServerConfig> {
    // one at a time: the admin pages and the database role (crate::sql) may both ask at boot, and
    // the files are written by removing and making them again
    static MAKING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = MAKING.lock().unwrap_or_else(|e| e.into_inner());
    let (ca_der, _) = ca()?;
    let (cert, key) = (format!("{DIR}/server.der"), format!("{DIR}/server.key"));
    let (all_names, all_ips) = wanted();
    let (names, ips) = within_ca(all_names.clone(), all_ips.clone());
    let fresh = |der: &[u8]| good_under(der, &ca_der, &names[..names.len().min(2)], &ips);
    if let (Ok(c), Ok(k)) = (std::fs::read(&cert), std::fs::read(&key)) {
        if let Ok(k) = <[u8; 32]>::try_from(k.as_slice()) {
            if fresh(&c) {
                return Ok(ServerConfig { chain: vec![c, ca_der], key: k, alpn: vec!["http/1.1".into()] });
            }
        }
    }
    let made = issue("admin pages", all_names, all_ips)?;
    write_secret(&key, &made.key)?;
    std::fs::write(&cert, &made.der)?;
    eprintln!("phaid: a new HTTPS certificate for {}", names.join(", "));
    Ok(ServerConfig { chain: vec![made.der, ca_der], key: made.key, alpn: vec!["http/1.1".into()] })
}

/// The web role's HTTPS (docs/web.md ว4): one certificate for every name of every site and this
/// machine's own names and addresses, signed by the machine's authority, its key readable by the
/// group `phai-web` only (phai-web reads it after it is no longer root). Made again when a name
/// is missing (a site added, the machine renamed), under 30 days are left, or it is gone; the
/// key is new each time. phai-web reads it again within 2 s.
pub const WEB_CERT: &str = "/etc/phai/tls/web.der";
pub const WEB_KEY: &str = "/etc/phai/tls/web.key";
const WEB_CONF: &str = "/etc/phai/web.conf";
/// More names than this are not put in one certificate (a browser takes it, but each handshake
/// would carry them all): the first ones, as web.conf lists them.
const WEB_NAMES_MAX: usize = 400;

/// Every name a site of web.conf answers to: each `name =` word, and a short one with the
/// office's domain too (`intranet`, `intranet.home.arpa`). The file is root's (Phai Web writes
/// it through phaid), never what phai-web says: a certificate from the office's authority for any
/// name phai-web asked would let it pass for any site. Names checked as phai_web::name_ok does.
pub fn web_names(conf: &str, domain: &str) -> Vec<String> {
    let label = |l: &str| !l.is_empty() && l.len() <= 63 && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') && !l.starts_with('-') && !l.ends_with('-');
    let name_ok = |n: &str| !n.is_empty() && n.len() <= 253 && n.split('.').all(label);
    let mut out: Vec<String> = Vec::new();
    for line in conf.lines() {
        let line = line.split('#').next().unwrap_or("");
        let Some((k, v)) = line.split_once('=') else { continue };
        if !k.trim().eq_ignore_ascii_case("name") {
            continue;
        }
        for n in v.split_whitespace().map(|n| n.trim_end_matches('.').to_ascii_lowercase()).filter(|n| name_ok(n)) {
            let long = (!n.contains('.') && name_ok(domain)).then(|| format!("{n}.{domain}"));
            for x in std::iter::once(n).chain(long) {
                if !out.contains(&x) {
                    out.push(x);
                }
            }
        }
    }
    out.truncate(WEB_NAMES_MAX);
    out
}

/// The office's domain as Phai DNS takes it (phai_web::office_domain): dns.conf's, else
/// dhcp.conf's, else home.arpa.
fn office_domain() -> String {
    let find = |f: &str| {
        std::fs::read_to_string(f).ok()?.lines().find_map(|l| {
            let (k, v) = l.split('#').next()?.split_once('=')?;
            (k.trim() == "domain" && !v.trim().is_empty()).then(|| v.trim().trim_end_matches('.').to_ascii_lowercase())
        })
    };
    find("/etc/phai/dns.conf").or_else(|| find("/etc/phai/dhcp.conf")).unwrap_or_else(|| "home.arpa".into())
}

/// The web role's certificate made when needed (see [`WEB_CERT`]); `Ok(true)` when it was made
/// now. `gid`: the group `phai-web`'s, which may read the key.
#[cfg(unix)]
pub fn web_cert(gid: u32) -> io::Result<bool> {
    static MAKING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = MAKING.lock().unwrap_or_else(|e| e.into_inner());
    let names = web_names(&std::fs::read_to_string(WEB_CONF).unwrap_or_default(), &office_domain());
    role_cert(WEB_CERT, WEB_KEY, gid, &names, &[], "web")
}

/// The mail role's certificate (docs/mail.md ม4): the machine's names and addresses, its name in
/// the office's domain (the MX record's target), `mail` and `mail.DOMAIN`, and each mail domain's
/// `mail.` and the server name mail.conf gives (crate::mail::names); its key readable by the group
/// `phai-mail` only.
/// phai-mail-server reads it again within 2 s.
pub const MAIL_CERT: &str = "/etc/phai/tls/mail.der";
pub const MAIL_KEY: &str = "/etc/phai/tls/mail.key";
const MAIL_CONF: &str = "/etc/phai/mail.conf";

/// The mail role's certificate made when needed; `gid`: the group `phai-mail`'s.
#[cfg(unix)]
pub fn mail_cert(gid: u32) -> io::Result<bool> {
    static MAKING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = MAKING.lock().unwrap_or_else(|e| e.into_inner());
    let names = crate::mail::names(&std::fs::read_to_string(MAIL_CONF).unwrap_or_default(), &office_domain(), &hostname());
    role_cert(MAIL_CERT, MAIL_KEY, gid, &names, &[], "mail")
}

/// The print role's certificate (blueprint 10.2, พม3: ipps on 631): the machine's names and
/// addresses, its key readable by the group `phai-print` only; phai-print reads it again when the
/// certificate's file changes.
pub const PRINT_CERT: &str = "/etc/phai/tls/print.der";
pub const PRINT_KEY: &str = "/etc/phai/tls/print.key";

/// The print role's certificate made when needed; `gid`: the group `phai-print`'s.
#[cfg(unix)]
pub fn print_cert(gid: u32) -> io::Result<bool> {
    static MAKING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = MAKING.lock().unwrap_or_else(|e| e.into_inner());
    let domain = office_domain();
    let names = vec![format!("{}.{domain}", hostname())];
    role_cert(PRINT_CERT, PRINT_KEY, gid, &names, &[], "print")
}

/// The VPN role's certificate for its page (the gate, docs/vpn.md): made here, so that a program open to the internet never holds the office's
/// authority's key (until 2026-12-31 phai-vpn signed its own with it). `vpn.home.arpa` is the name the devices' settings carry.
pub const VPN_CERT: &str = "/etc/phai/tls/vpn.der";
pub const VPN_KEY: &str = "/etc/phai/tls/vpn.key";

/// The VPN role's certificate made when needed; `gid`: the group `phai-vpn`'s; `inside`: the server's address in the tunnel, where the
/// devices open the page.
#[cfg(unix)]
pub fn vpn_cert(gid: u32, inside: [u8; 4]) -> io::Result<bool> {
    static MAKING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = MAKING.lock().unwrap_or_else(|e| e.into_inner());
    role_cert(VPN_CERT, VPN_KEY, gid, &["vpn.home.arpa".to_string()], &[IpAddr::V4(inside.into())], "vpn")
}

/// A role's certificate signed by the machine's authority for this machine's own names and
/// addresses, `extra` names and the addresses `at`, its key readable by the group `gid` only (0640, root's). Made
/// again when a name is missing (a site added, the machine renamed), under 30 days are left, the
/// key's owner or mode is not so, or it is gone; the key is new each time. `Ok(true)`: made now.
#[cfg(unix)]
fn role_cert(cert: &str, key: &str, gid: u32, extra: &[String], at: &[IpAddr], what: &str) -> io::Result<bool> {
    use std::os::unix::fs::PermissionsExt;
    let (mut names, mut ips) = wanted();
    for a in at {
        if !ips.contains(a) {
            ips.push(*a);
        }
    }
    for n in extra {
        if !names.contains(n) {
            names.push(n.clone());
        }
    }
    let (ca_der, _) = ca()?;
    let (all_names, all_ips) = (names, ips);
    let (names, ips) = within_ca(all_names.clone(), all_ips.clone());
    let key_ok = std::fs::metadata(key).is_ok_and(|m| {
        use std::os::unix::fs::MetadataExt;
        m.gid() == gid && m.permissions().mode() & 0o777 == 0o640
    });
    if let Ok(c) = std::fs::read(cert) {
        let fresh = good_under(&c, &ca_der, &names, &ips);
        if fresh && key_ok {
            return Ok(false);
        }
    }
    let made = issue(what, all_names, all_ips)?;
    // the key first, made 0600 and only then given to the group: never readable by others
    write_secret(key, &made.key)?;
    std::os::unix::fs::chown(key, Some(0), Some(gid))?;
    std::fs::set_permissions(key, std::fs::Permissions::from_mode(0o640))?;
    // the certificate after: the role takes the pair once the certificate has changed
    let tmp = format!("{cert}.new");
    std::fs::write(&tmp, &made.der)?;
    std::fs::rename(&tmp, cert)?;
    eprintln!("phaid: a new certificate for the {what} role: {} names", names.len());
    Ok(true)
}

/// The common name in a certificate's subject (OID 2.5.4.3, a UTF8String or PrintableString).
fn ca_subject_cn(der: &[u8]) -> Option<String> {
    let c = phai_tls::cert::Cert::parse(der)?;
    let subj = c.subject();
    let oid_cn = [0x06, 0x03, 0x55, 0x04, 0x03];
    let at = subj.windows(5).position(|w| w == oid_cn)? + 5;
    let len = *subj.get(at + 1)? as usize;
    Some(String::from_utf8_lossy(subj.get(at + 2..at + 2 + len)?).into_owned())
}

/// บร5ข, เปลี่ยน CA (blueprint 10.3 "ถ้ากุญแจ CA หลุด"): a new authority made beside the old one while
/// the office moves, in three steps, each from ใบรับรองไผ่:
/// 1. `prepare`: the new one is made (ca-next.der, its key) and given out beside the current to every
///    Desktop over phai-link and on /phai/ca, while the current still signs everything;
/// 2. `switch`: the new one signs from now (ca.der), the old kept trusted (ca-old.der, its own
///    revocation list ca-old.crl), so what it signed still works; every role's certificate is made
///    again under the new one at once, and each Desktop's on its next look;
/// 3. `retire`: the old one is no longer given out or trusted, and what it signed stops working.
/// The phase is what files are there; a step out of order is refused.
pub const CA_NEXT: &str = "/etc/phai/tls/ca-next.der";
const CA_NEXT_KEY: &str = "/etc/phai/tls/ca-next.key";
pub const CA_OLD: &str = "/etc/phai/tls/ca-old.der";
const CA_OLD_KEY: &str = "/etc/phai/tls/ca-old.key";
pub const CRL_OLD: &str = "/etc/phai/tls/ca-old.crl";
/// The office's machines that took the new authority (a name a line), counted in ใบรับรองไผ่.
pub const CA_NEXT_TAKEN: &str = "/etc/phai/tls/ca-next-taken";

pub use crate::ca_move::{next_cn, phase_in, Phase};

pub fn phase() -> Phase {
    phase_in(std::path::Path::new(DIR))
}

/// The other authority given out beside the current one: the next while prepared, the old while
/// moved; none when there is one.
pub fn ca_other() -> Option<Vec<u8>> {
    match phase() {
        Phase::Prepared => std::fs::read(CA_NEXT).ok(),
        Phase::Moved => std::fs::read(CA_OLD).ok(),
        Phase::One => None,
    }
}

/// One step of the move (`prepare`, `switch`, `retire`); the phase after it.
pub fn ca_step(step: &str) -> io::Result<Phase> {
    let (ca_der, ca_key) = ca()?;
    let at = phase();
    match (step, at) {
        ("prepare", Phase::One) => {
            let cn = ca_subject_cn(&ca_der).unwrap_or_else(|| format!("Phai Server CA {}", hostname()));
            let limits = x509::Limits::office(&office_domain(), &hostname());
            let made = x509::make_ca_limited(&next_cn(&cn), x509::key_from(random()?), random()?, now(), Some(&limits)).ok_or_else(|| io::Error::other("making the new authority"))?;
            write_secret(CA_NEXT_KEY, &made.key)?;
            let tmp = format!("{CA_NEXT}.new");
            std::fs::write(&tmp, &made.der)?;
            std::fs::rename(&tmp, CA_NEXT)?;
            let _ = std::fs::remove_file(CA_NEXT_TAKEN);
            eprintln!("phaid: a new authority made beside the current one ({}), given out to the office", next_cn(&cn));
            Ok(Phase::Prepared)
        }
        ("switch", Phase::Prepared) => {
            let next = std::fs::read(CA_NEXT)?;
            let next_key = std::fs::read(CA_NEXT_KEY)?;
            if phai_tls::cert::Cert::parse(&next).is_none_or(|c| !c.is_ca) || next_key.len() != 32 {
                return Err(io::Error::other("the new authority's files are damaged; prepare again after removing ca-next.der"));
            }
            // the old one kept, with its own list, before the new one takes its place
            write_secret(CA_OLD_KEY, &ca_key)?;
            std::fs::write(format!("{CA_OLD}.new"), &ca_der)?;
            std::fs::rename(format!("{CA_OLD}.new"), CA_OLD)?;
            write_secret(&format!("{DIR}/ca.key"), &next_key)?;
            write_ca(&next)?;
            let _ = std::fs::remove_file(CA_NEXT);
            let _ = std::fs::remove_file(CA_NEXT_KEY);
            let _ = std::fs::remove_file(CRL_FILE);
            crl()?;
            renew_roles();
            eprintln!("phaid: the new authority signs from now; the old one is still trusted until it is retired");
            Ok(Phase::Moved)
        }
        ("retire", Phase::Moved) => {
            for f in [CA_OLD, CA_OLD_KEY, CRL_OLD] {
                let _ = std::fs::remove_file(f);
            }
            eprintln!("phaid: the old authority retired: no longer given out or trusted");
            Ok(Phase::One)
        }
        ("prepare" | "switch" | "retire", _) => Err(io::Error::other(format!("{step} cannot be done now (the move is at {at:?})"))),
        _ => Err(io::Error::other("a step is prepare, switch or retire")),
    }
}

/// บร4: the authority's revocation list, served at /phai/ca.crl.
pub const CRL_FILE: &str = "/etc/phai/tls/ca.crl";
/// The certificates revoked: `SERIAL<TAB>WHEN<TAB>WHY`, a line each, written at its end only.
const REVOKED: &str = "/etc/phai/tls/revoked";
/// A list is made daily and on each revocation, and good for a week, so a Server off for a few
/// days does not leave its machines refusing everything.
pub const CRL_DAYS: i64 = 7;

/// The revoked serial numbers in `text` (the file's lines), each once, with when.
pub fn revoked_list(text: &str) -> Vec<(Vec<u8>, i64)> {
    let mut seen = std::collections::HashSet::new();
    let mut v = Vec::new();
    for l in text.lines() {
        let mut f = l.split('\t');
        let (Some(serial), Some(when)) = (f.next(), f.next().and_then(|w| w.parse::<i64>().ok())) else { continue };
        if !hex_serial(serial) {
            continue;
        }
        let bytes: Vec<u8> = (0..serial.len()).step_by(2).map(|i| u8::from_str_radix(&serial[i..i + 2], 16).unwrap()).collect();
        if seen.insert(bytes.clone()) {
            v.push((bytes, when));
        }
    }
    v
}

fn hex_serial(s: &str) -> bool {
    !s.is_empty() && s.len() <= 40 && s.len() % 2 == 0 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The revocation list as it should be now: the one kept when the authority made it, under a day
/// old and naming every revoked certificate; else a new one (its number one more), written whole.
pub fn crl() -> io::Result<Vec<u8>> {
    use std::os::unix::fs::PermissionsExt;
    let (ca_der, ca_key) = ca()?;
    let ca_c = phai_tls::cert::Cert::parse(&ca_der).ok_or_else(|| io::Error::other("the authority does not parse"))?;
    // only what has not ended (a list of every revocation ever would grow without end)
    let list = crate::ca_move::still_listed(revoked_list(&std::fs::read_to_string(REVOKED).unwrap_or_default()), &std::fs::read_to_string(format!("{DIR}/issued")).unwrap_or_default(), now());
    let old = std::fs::read(CRL_FILE).ok().and_then(|d| phai_tls::cert::Crl::parse(&d));
    if let Some(l) = &old {
        let age = now() - l.this_update;
        if l.signed_by(&ca_c) && (0..86400).contains(&age) && l.revoked.len() == list.len() {
            return Ok(l.der.clone());
        }
    }
    let number = old.and_then(|l| l.number).unwrap_or(0) + 1;
    let ca_cn = ca_subject_cn(&ca_der).unwrap_or_else(|| format!("Phai Server CA {}", hostname()));
    let der = x509::make_crl(&ca_cn, &ca_key, &list, number, now(), now() + CRL_DAYS * 86400).ok_or_else(|| io::Error::other("making the revocation list"))?;
    let tmp = format!("{CRL_FILE}.new");
    std::fs::write(&tmp, &der)?;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644))?;
    std::fs::rename(&tmp, CRL_FILE)?;
    eprintln!("phaid: the revocation list made again (number {number}, {} revoked)", list.len());
    crl_old(&list);
    Ok(der)
}

/// Every role's certificate made again under the authority now (บร5ข's switch), each for the group
/// its key has now; a role never turned on has no certificate and gets none. The admin pages take
/// theirs when they see the authority's file changed.
fn renew_roles() {
    use std::os::unix::fs::MetadataExt;
    let gid = |key: &str| std::fs::metadata(key).ok().map(|m| m.gid());
    let made: [(&str, Option<io::Result<bool>>); 3] = [
        ("web", gid(WEB_KEY).map(web_cert)),
        ("mail", gid(MAIL_KEY).map(mail_cert)),
        ("print", gid(PRINT_KEY).map(print_cert)),
    ];
    for (what, r) in made {
        if let Some(Err(e)) = r {
            eprintln!("phaid: the {what} role's certificate under the new authority: {e}");
        }
    }
}

/// The old authority's own list while the office moves (บร5ข): what it signed is judged by it.
fn crl_old(list: &[(Vec<u8>, i64)]) {
    use std::os::unix::fs::PermissionsExt;
    let (Ok(der), Ok(key)) = (std::fs::read(CA_OLD), std::fs::read(CA_OLD_KEY)) else { return };
    let (Some(c), Ok(key)) = (phai_tls::cert::Cert::parse(&der), <[u8; 32]>::try_from(key.as_slice())) else { return };
    let old = std::fs::read(CRL_OLD).ok().and_then(|d| phai_tls::cert::Crl::parse(&d));
    if old.as_ref().is_some_and(|l| l.signed_by(&c) && (0..86400).contains(&(now() - l.this_update)) && l.revoked.len() == list.len()) {
        return;
    }
    let number = old.and_then(|l| l.number).unwrap_or(0) + 1;
    let cn = ca_subject_cn(&der).unwrap_or_default();
    let Some(made) = x509::make_crl(&cn, &key, list, number, now(), now() + CRL_DAYS * 86400) else { return };
    let tmp = format!("{CRL_OLD}.new");
    if std::fs::write(&tmp, &made).and_then(|_| std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644))).and_then(|_| std::fs::rename(&tmp, CRL_OLD)).is_err() {
        eprintln!("phaid: the old authority's revocation list could not be written");
    }
}

/// Revokes the certificate `serial` (hex, as in the register) for `why`; false when it was already.
/// The list is made again at once.
pub fn revoke(serial: &str, why: &str) -> io::Result<bool> {
    use std::io::Write;
    let serial = serial.trim().to_ascii_lowercase();
    if !hex_serial(&serial) {
        return Err(io::Error::other("a serial number is hex digits, in pairs"));
    }
    let text = std::fs::read_to_string(REVOKED).unwrap_or_default();
    if text.lines().any(|l| l.split('\t').next() == Some(serial.as_str())) {
        return Ok(false);
    }
    let why: String = why.chars().filter(|c| !c.is_control()).take(200).collect();
    std::fs::OpenOptions::new().append(true).create(true).mode(0o644).open(REVOKED)?.write_all(format!("{serial}\t{}\t{why}\n", now()).as_bytes())?;
    eprintln!("phaid: certificate {serial} revoked: {why}");
    crl()?;
    Ok(true)
}

/// A machine's certificate (บร4) for the machine `name` that joined, its own key's public half
/// `public`: clientAuth, 90 days, in the register as `machine`.
pub fn machine_cert(name: &str, public: &[u8; 65]) -> io::Result<Vec<u8>> {
    let dns = crate::machine_dns(name).ok_or_else(|| io::Error::other("a machine's name of letters, digits and hyphens"))?;
    let (ca_der, ca_key) = ca()?;
    let ca_cn = ca_subject_cn(&ca_der).unwrap_or_else(|| format!("Phai Server CA {}", hostname()));
    let serial: [u8; 16] = random()?;
    let der = x509::make_client(&ca_cn, &ca_key, public, &dns, serial, now(), DAYS).ok_or_else(|| io::Error::other("a key that is not a P-256 point"))?;
    let until = phai_tls::cert::Cert::parse(&der).map(|c| c.not_after).unwrap_or(0);
    register(&format!("{}\t{until}\tmachine\t{dns}\n", serial.iter().map(|b| format!("{b:02x}")).collect::<String>()));
    Ok(der)
}

/// Revokes every certificate made for the machine `name` (it left the office or was removed);
/// how many.
pub fn revoke_machine(name: &str, why: &str) -> usize {
    let Some(dns) = crate::machine_dns(name) else { return 0 };
    let issued = std::fs::read_to_string(format!("{DIR}/issued")).unwrap_or_default();
    let mut n = 0;
    for l in issued.lines() {
        let f: Vec<&str> = l.split('\t').collect();
        if f.len() >= 4 && f[2] == "machine" && f[3] == dns {
            match revoke(f[0], why) {
                Ok(true) => n += 1,
                Ok(false) => {}
                Err(e) => eprintln!("phaid: revoking {}: {e}", f[0]),
            }
        }
    }
    n
}

/// บร5: a certificate made by hand from a device's request (PKCS #10 PEM): for the names it asks
/// (its subjectAltName, else its common name), all within the office's limits or none made (a name
/// outside is said, never dropped quietly), `days` days (1 to 397), in the register as `by hand`.
/// Its PEM (the certificate, then the authority), its serial and its end.
pub fn issue_request(csr: &str, days: i64) -> io::Result<(String, String, i64)> {
    let r = phai_tls::cert::Request::from_pem(csr).ok_or_else(|| io::Error::other("not a certificate request, or its signature does not hold"))?;
    let mut names = r.dns_names.clone();
    if names.is_empty() && r.ip_addrs.is_empty() {
        names.extend(r.common_name.clone().map(|c| c.trim().to_ascii_lowercase()).filter(|c| !c.is_empty()));
    }
    if names.is_empty() && r.ip_addrs.is_empty() {
        return Err(io::Error::other("the request names no machine"));
    }
    issue_for(&r, names, days, "by hand")
}

/// A certificate for an ACME order (บร5, RFC 8555): the request already proven and its names the
/// order's, 90 days, in the register as `acme`.
pub fn issue_acme(csr_der: &[u8], names: &[String]) -> Result<String, String> {
    let r = phai_tls::cert::Request::parse(csr_der).ok_or("not a certificate request")?;
    issue_for(&r, names.to_vec(), DAYS, "acme").map(|(pem, _, _)| pem).map_err(|e| e.to_string())
}

/// Within the authority's name limits (บร1).
pub fn within_office(name: &str) -> bool {
    let Ok((ca_der, _)) = ca() else { return false };
    let c = phai_tls::cert::Cert::parse(&ca_der);
    let (_, _, out) = x509::keep_within(c.as_ref().and_then(|c| c.constraints.as_ref()), vec![name.to_string()], vec![]);
    out.is_empty()
}

fn issue_for(r: &phai_tls::cert::Request, names: Vec<String>, days: i64, role: &str) -> io::Result<(String, String, i64)> {
    if names.len() + r.ip_addrs.len() > 100 {
        return Err(io::Error::other("more than 100 names"));
    }
    let (ca_der, ca_key) = ca()?;
    let ca_c = phai_tls::cert::Cert::parse(&ca_der);
    let (_, _, out) = x509::keep_within(ca_c.as_ref().and_then(|c| c.constraints.as_ref()), names.clone(), r.ip_addrs.clone());
    if !out.is_empty() {
        return Err(io::Error::other(format!("outside the office's names: {}", out.join(", "))));
    }
    let ca_cn = ca_subject_cn(&ca_der).unwrap_or_else(|| format!("Phai Server CA {}", hostname()));
    let serial: [u8; 16] = random()?;
    let der = x509::make_server_for(&ca_cn, &ca_key, &r.spki, &names, &r.ip_addrs, serial, now(), days.clamp(1, 397)).ok_or_else(|| io::Error::other("making the certificate"))?;
    let until = phai_tls::cert::Cert::parse(&der).map(|c| c.not_after).unwrap_or(0);
    let hex: String = serial.iter().map(|b| format!("{b:02x}")).collect();
    let all: Vec<String> = names.iter().cloned().chain(r.ip_addrs.iter().map(|i| i.to_string())).collect();
    register(&format!("{hex}\t{until}\t{role}\t{}\n", all.join(",")));
    Ok((format!("{}{}", x509::pem(&der), x509::pem(&ca_der)), hex, until))
}
