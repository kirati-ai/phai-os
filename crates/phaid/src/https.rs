//! The admin pages over HTTPS (blueprint 2.8, ร7): TLS 1.3 from phai-tls's server side, with a
//! certificate this machine makes for itself.
//!
//! /etc/phai/tls/ holds the machine's own authority (ca.der, ca.key: "Phai Server CA NAME",
//! 10 years) and the server certificate it signs (server.der, server.key: NAME, NAME.local and
//! the machine's addresses, 397 days). The server certificate is made again when it is missing,
//! has under 30 days left, or no longer names this machine. The authority's certificate is at
//! /phai/phai-ca.crt (over HTTP too), so a phone or a browser can be told to trust it once.

use phai_tls::server::ServerConfig;
use phai_tls::x509;
use std::io;
use std::net::IpAddr;
use std::os::unix::fs::OpenOptionsExt;

pub const DIR: &str = "/etc/phai/tls";
pub const CA_PATH: &str = "/phai/phai-ca.crt";

/// Random bytes for a key or a serial: an error when the kernel has none, never zeros (the
/// audit's CRITICAL-01: a CA key made from `[0; 32]` would have been kept for 10 years).
fn random<const N: usize>() -> io::Result<[u8; N]> {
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

/// The authority's certificate (DER), made the first time.
pub fn ca() -> io::Result<(Vec<u8>, [u8; 32])> {
    std::fs::create_dir_all(DIR)?;
    let (cert, key) = (format!("{DIR}/ca.der"), format!("{DIR}/ca.key"));
    if let (Ok(c), Ok(k)) = (std::fs::read(&cert), std::fs::read(&key)) {
        if let Ok(k) = <[u8; 32]>::try_from(k.as_slice()) {
            return Ok((c, k));
        }
    }
    let made = x509::make_ca(&format!("Phai Server CA {}", hostname()), x509::key_from(random()?), random()?, now()).ok_or_else(|| io::Error::other("making the CA"))?;
    write_secret(&key, &made.key)?;
    std::fs::write(&cert, &made.der)?;
    std::fs::write(format!("{DIR}/ca.pem"), x509::pem(&made.der))?;
    Ok((made.der, made.key))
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
    let (ca_der, ca_key) = ca()?;
    let (cert, key) = (format!("{DIR}/server.der"), format!("{DIR}/server.key"));
    let (names, ips) = wanted();
    let fresh = |der: &[u8]| {
        phai_tls::cert::Cert::parse(der).is_some_and(|c| {
            c.not_after - now() > 30 * 86400 && names.iter().take(2).all(|n| c.names(n))
        })
    };
    if let (Ok(c), Ok(k)) = (std::fs::read(&cert), std::fs::read(&key)) {
        if let Ok(k) = <[u8; 32]>::try_from(k.as_slice()) {
            if fresh(&c) {
                return Ok(ServerConfig { chain: vec![c, ca_der], key: k, alpn: vec!["http/1.1".into()] });
            }
        }
    }
    let ca_cn = ca_subject_cn(&ca_der).unwrap_or_else(|| format!("Phai Server CA {}", hostname()));
    let made = x509::make_server(&ca_cn, &ca_key, x509::key_from(random()?), &names, &ips, random()?, now()).ok_or_else(|| io::Error::other("making the server certificate"))?;
    write_secret(&key, &made.key)?;
    std::fs::write(&cert, &made.der)?;
    eprintln!("phaid: a new HTTPS certificate for {}", names.join(", "));
    Ok(ServerConfig { chain: vec![made.der, ca_der], key: made.key, alpn: vec!["http/1.1".into()] })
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
