//! The machine's roots: the certificates it trusts to sign others. `PHAI_TLS_CA_FILE` (a PEM
//! bundle) when set; on Windows the system's ROOT store (crypt32); elsewhere the system's bundle
//! (Alpine and Debian /etc/ssl/certs/ca-certificates.crt, Fedora /etc/pki/tls/certs/ca-bundle.crt,
//! BSD and macOS /etc/ssl/cert.pem...). Read once, kept for the program's life.

use crate::client::x509::Cert;
use std::sync::OnceLock;

/// The bundles looked for, in order.
pub const BUNDLES: &[&str] = &[
    "/etc/ssl/certs/ca-certificates.crt",
    "/etc/pki/tls/certs/ca-bundle.crt",
    "/etc/ssl/ca-bundle.pem",
    "/etc/ssl/cert.pem",
    "/usr/local/etc/ssl/cert.pem",
    "/usr/local/share/certs/ca-root-nss.crt",
];

static ROOTS: OnceLock<Vec<Cert>> = OnceLock::new();

/// The machine's roots (read the first time).
pub fn system() -> &'static [Cert] {
    ROOTS.get_or_init(load)
}

fn load() -> Vec<Cert> {
    if let Some(f) = std::env::var_os("PHAI_TLS_CA_FILE") {
        return std::fs::read(f).map(|b| from_pem(&b)).unwrap_or_default();
    }
    #[cfg(windows)]
    {
        windows_roots()
    }
    #[cfg(not(windows))]
    {
        for b in BUNDLES {
            if let Ok(bytes) = std::fs::read(b) {
                let v = from_pem(&bytes);
                if !v.is_empty() {
                    return v;
                }
            }
        }
        Vec::new()
    }
}

/// Every CERTIFICATE block of a PEM text that reads as one (others skipped).
pub fn from_pem(b: &[u8]) -> Vec<Cert> {
    let text = String::from_utf8_lossy(b);
    let mut out = Vec::new();
    let mut rest = text.as_ref();
    while let Some(s) = rest.find("-----BEGIN CERTIFICATE-----") {
        let body = &rest[s + 27..];
        let Some(e) = body.find("-----END CERTIFICATE-----") else { break };
        if let Some(der) = base64(&body[..e]) {
            if let Some(c) = Cert::parse(&der) {
                out.push(c);
            }
        }
        rest = &body[e + 25..];
    }
    out
}

/// Base64 (RFC 4648 4) with whitespace skipped; None on anything else.
pub fn base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut acc = 0u32;
    let mut n = 0;
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            _ => return None,
        };
        acc = acc << 6 | v as u32;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((acc >> n) as u8);
        }
    }
    Some(out)
}

#[cfg(windows)]
fn windows_roots() -> Vec<Cert> {
    #[repr(C)]
    struct CertContext {
        encoding: u32,
        encoded: *const u8,
        len: u32,
        info: *const u8,
        store: *const u8,
    }
    #[link(name = "crypt32")]
    extern "system" {
        fn CertOpenSystemStoreW(prov: usize, name: *const u16) -> *mut u8;
        fn CertEnumCertificatesInStore(store: *mut u8, prev: *const CertContext) -> *const CertContext;
        fn CertCloseStore(store: *mut u8, flags: u32) -> i32;
    }
    let name: Vec<u16> = "ROOT".encode_utf16().chain([0]).collect();
    let mut out = Vec::new();
    // SAFETY: the store is opened, walked with the context each call gives back (the API frees
    // the one before), its bytes copied while the context lives, then closed.
    unsafe {
        let store = CertOpenSystemStoreW(0, name.as_ptr());
        if store.is_null() {
            return out;
        }
        let mut c: *const CertContext = std::ptr::null();
        loop {
            c = CertEnumCertificatesInStore(store, c);
            if c.is_null() {
                break;
            }
            let der = std::slice::from_raw_parts((*c).encoded, (*c).len as usize);
            if let Some(cert) = Cert::parse(der) {
                out.push(cert);
            }
        }
        CertCloseStore(store, 0);
    }
    out
}
