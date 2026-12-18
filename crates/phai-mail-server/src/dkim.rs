//! DKIM (RFC 6376, with RFC 8301's rules and RFC 8463's Ed25519): mail leaving the office is
//! signed (rsa-sha256, relaxed/relaxed, `From` signed once more than it appears so none can be
//! added), mail coming in has its signatures checked (rsa-sha256 and ed25519-sha256; rsa-sha1 and
//! keys under 1024 bits are refused, RFC 8301).
//!
//! Messages are read as lines, either line end taken (Maildir keeps LF, the wire has CRLF): the
//! canonical form is always CRLF. The body is hashed as it is read, never held whole.
//!
//! What it bears: up to [`MAX_SIGNATURES`] signatures looked at (more are left "none", RFC 6376
//! 6.1 lets a verifier stop); a header of at most [`MAX_HEADER`] bytes; tags repeated, missing,
//! out of range, `l=` past the body, `i=` not under `d=`, `h=` without `from`, a key revoked
//! (`p=` empty) or of the wrong kind: each a permerror or fail, never a panic.

use crate::resolve;
use phai_crypto::rsa::{Hash, PrivateKey, PublicKey};
use phai_crypto::Sha256;
use std::io::{self, BufRead, BufReader, Read};
use std::net::IpAddr;

pub const MAX_SIGNATURES: usize = 5;
pub const MAX_HEADER: usize = 1 << 20;
/// The selector Phai signs with: `phai._domainkey.DOMAIN`.
pub const SELECTOR: &str = "phai";

/// The header fields signed when present (RFC 6376 5.4.1's list, the ones that matter to people).
const SIGNED: [&str; 13] = ["from", "reply-to", "subject", "date", "to", "cc", "message-id", "in-reply-to", "references", "mime-version", "content-type", "content-transfer-encoding", "list-unsubscribe"];

/// One header field: its name and its whole text (name, colon, value, continuation lines), with
/// CRLF line ends.
#[derive(Debug, Clone)]
pub struct Field {
    pub name: String,
    pub raw: String,
}

/// The header of a message and the reader left at the body's first byte.
pub fn read_header<R: BufRead>(r: &mut R) -> io::Result<Vec<Field>> {
    let mut fields: Vec<Field> = Vec::new();
    let mut total = 0usize;
    let mut line = Vec::new();
    loop {
        line.clear();
        if r.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        total += line.len();
        if total > MAX_HEADER {
            return Err(io::Error::other("the header is too long"));
        }
        while matches!(line.last(), Some(b'\n' | b'\r')) {
            line.pop();
        }
        if line.is_empty() {
            break;
        }
        let text = String::from_utf8_lossy(&line).into_owned();
        if matches!(line[0], b' ' | b'\t') {
            if let Some(f) = fields.last_mut() {
                f.raw.push_str(&text);
                f.raw.push_str("\r\n");
            }
            continue;
        }
        let name = text.split(':').next().unwrap_or("").trim_end().to_ascii_lowercase();
        fields.push(Field { name, raw: format!("{text}\r\n") });
    }
    Ok(fields)
}

/// A field in relaxed form (RFC 6376 3.4.2): name small, unfolded, white space runs made one space,
/// none around the colon or at the end; CRLF after.
pub fn relaxed_header(raw: &str) -> String {
    let (name, value) = raw.split_once(':').unwrap_or((raw, ""));
    let unfolded: String = value.replace("\r\n", "").replace('\n', "");
    let mut v = String::new();
    let mut space = false;
    for c in unfolded.chars() {
        if c == ' ' || c == '\t' {
            space = true;
        } else {
            if space && !v.is_empty() {
                v.push(' ');
            }
            space = false;
            v.push(c);
        }
    }
    format!("{}:{}\r\n", name.trim().to_ascii_lowercase(), v)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Canon {
    Simple,
    Relaxed,
}

/// The body hash (RFC 6376 3.7): the body read on from `r`, canonicalized line by line, at most
/// `limit` bytes of the canonical form hashed (`l=`). Also says how many canonical bytes there
/// were in all (an `l=` above it is a failure).
pub fn body_hash<R: BufRead>(r: &mut R, canon: Canon, limit: Option<u64>) -> io::Result<([u8; 32], u64)> {
    let mut h = Sha256::new();
    let mut total = 0u64;
    let mut hashed = 0u64;
    let mut empty = 0u64;
    let mut any = false;
    let mut line = Vec::new();
    let feed = |h: &mut Sha256, b: &[u8], total: &mut u64, hashed: &mut u64| {
        *total += b.len() as u64;
        let take = match limit {
            Some(l) => (l.saturating_sub(*hashed)).min(b.len() as u64) as usize,
            None => b.len(),
        };
        h.update(&b[..take]);
        *hashed += take as u64;
    };
    loop {
        line.clear();
        if r.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        while matches!(line.last(), Some(b'\n' | b'\r')) {
            line.pop();
        }
        let text: Vec<u8> = match canon {
            Canon::Simple => line.clone(),
            Canon::Relaxed => {
                let mut out = Vec::with_capacity(line.len());
                let mut space = false;
                for &c in &line {
                    if c == b' ' || c == b'\t' {
                        space = true;
                    } else {
                        if space {
                            out.push(b' ');
                        }
                        space = false;
                        out.push(c);
                    }
                }
                out
            }
        };
        if text.is_empty() {
            empty += 1;
            continue;
        }
        any = true;
        for _ in 0..empty {
            feed(&mut h, b"\r\n", &mut total, &mut hashed);
        }
        empty = 0;
        feed(&mut h, &text, &mut total, &mut hashed);
        feed(&mut h, b"\r\n", &mut total, &mut hashed);
    }
    // an empty body: simple is one CRLF, relaxed nothing (RFC 6376 3.4.3, 3.4.4)
    if !any && canon == Canon::Simple {
        feed(&mut h, b"\r\n", &mut total, &mut hashed);
    }
    Ok((h.finish(), total))
}

/// `tag=value` pairs of a DKIM-Signature or a key record (RFC 6376 3.2), white space taken out of
/// the values that are base64. None when a tag is there twice or the list is broken.
pub fn tags(v: &str) -> Option<Vec<(String, String)>> {
    let mut out: Vec<(String, String)> = Vec::new();
    for part in v.split(';') {
        let part = part.trim_matches([' ', '\t', '\r', '\n']);
        if part.is_empty() {
            continue;
        }
        let (k, val) = part.split_once('=')?;
        let k = k.trim().to_string();
        if k.is_empty() || !k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') || out.iter().any(|(x, _)| *x == k) {
            return None;
        }
        out.push((k, val.trim_matches([' ', '\t', '\r', '\n']).to_string()));
    }
    Some(out)
}

fn tag<'a>(t: &'a [(String, String)], k: &str) -> Option<&'a str> {
    t.iter().find(|(x, _)| x == k).map(|(_, v)| v.as_str())
}

fn no_space(v: &str) -> String {
    v.chars().filter(|c| !c.is_whitespace()).collect()
}

/// The text a signature covers: the fields named by `h` (each name's instances from the bottom up,
/// one missing adds nothing), then the signature's own field with b= emptied and no final CRLF.
fn signed_text(fields: &[Field], h: &[String], canon: Canon, own: &str) -> String {
    let mut used: Vec<(String, usize)> = Vec::new();
    let mut out = String::new();
    for name in h {
        let name = name.trim().to_ascii_lowercase();
        let n = used.iter().find(|(x, _)| *x == name).map(|(_, n)| *n).unwrap_or(0);
        let found = fields.iter().rev().filter(|f| f.name == name).nth(n);
        match used.iter_mut().find(|(x, _)| *x == name) {
            Some(e) => e.1 += 1,
            None => used.push((name.clone(), 1)),
        }
        if let Some(f) = found {
            out += &match canon {
                Canon::Simple => f.raw.clone(),
                Canon::Relaxed => relaxed_header(&f.raw),
            };
        }
    }
    let own = match canon {
        Canon::Simple => own.to_string(),
        Canon::Relaxed => relaxed_header(own),
    };
    out += own.strip_suffix("\r\n").unwrap_or(&own);
    out
}

/// A field's text with the value of its `b=` tag taken out (`bh=` left as it is).
pub fn without_b(raw: &str) -> String {
    let Some((name, value)) = raw.split_once(':') else { return raw.to_string() };
    let mut out = format!("{name}:");
    let parts: Vec<&str> = value.split(';').collect();
    for (i, part) in parts.iter().enumerate() {
        let lead = part.len() - part.trim_start_matches([' ', '\t', '\r', '\n']).len();
        let body = &part[lead..];
        let is_b = body.strip_prefix('b').is_some_and(|rest| rest.trim_start_matches([' ', '\t', '\r', '\n']).starts_with('='));
        if is_b {
            let eq = body.find('=').expect("checked");
            out += &part[..lead + eq + 1];
            // what ends the field (its CRLF) stays when b= was the last tag
            if i == parts.len() - 1 && part.ends_with("\r\n") {
                out += "\r\n";
            }
        } else {
            out += part;
        }
        if i + 1 < parts.len() {
            out.push(';');
        }
    }
    out
}

/// Base64 lines folded for a header: 72 a line after the first.
fn fold(v: &str, first: usize) -> String {
    let mut out = String::new();
    let mut col = first;
    for c in v.chars() {
        if col >= 76 {
            out += "\r\n\t";
            col = 1;
        }
        out.push(c);
        col += 1;
    }
    out
}

/// A domain's key, as the signer keeps it.
pub struct Signer {
    pub domain: String,
    pub selector: String,
    pub key: PrivateKey,
}

impl Signer {
    /// The DNS record people put for this key: its name and its TXT text.
    pub fn record(&self) -> (String, String) {
        (format!("{}._domainkey.{}", self.selector, self.domain), format!("v=DKIM1; k=rsa; p={}", crate::dsn::b64(&self.key.public().to_spki())))
    }

    /// The DKIM-Signature field (CRLF at its end) for the message read from `m` (its header and
    /// body), signed at `now`. Err: the message could not be read, or the key would not sign.
    pub fn sign<R: Read>(&self, m: R, now: u64, rand: &mut dyn FnMut(&mut [u8])) -> io::Result<String> {
        let mut r = BufReader::new(m);
        let fields = read_header(&mut r)?;
        let (bh, _) = body_hash(&mut r, Canon::Relaxed, None)?;
        let mut h: Vec<String> = Vec::new();
        for name in SIGNED {
            for _ in fields.iter().filter(|f| f.name == name) {
                h.push(name.to_string());
            }
        }
        // From once more than it is there: another From added on the way breaks the signature
        h.push("from".into());
        // h= folded after a colon when a line would pass 76
        let mut hs = String::from("\th=");
        let mut col = 3;
        for (i, name) in h.iter().enumerate() {
            let piece = if i + 1 < h.len() { format!("{name}:") } else { format!("{name};") };
            if col + piece.len() > 76 {
                hs += "\r\n\t";
                col = 1;
            }
            col += piece.len();
            hs += &piece;
        }
        let head = format!("DKIM-Signature: v=1; a=rsa-sha256; c=relaxed/relaxed;\r\n\td={}; s={}; t={};\r\n{hs}\r\n\tbh={};\r\n\tb=", self.domain, self.selector, now, crate::dsn::b64(&bh));
        let text = signed_text(&fields, &h, Canon::Relaxed, &head);
        let sig = self.key.sign_pkcs1(Hash::Sha256, text.as_bytes(), rand).ok_or_else(|| io::Error::other("the key did not sign"))?;
        Ok(format!("{head}{}\r\n", fold(&crate::dsn::b64(&sig), 3)))
    }
}

/// What one signature came to (RFC 8601's words for `dkim=`).
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    Pass,
    Fail(String),
    Neutral(String),
    TempError(String),
    PermError(String),
}

impl Verdict {
    pub fn word(&self) -> &'static str {
        match self {
            Verdict::Pass => "pass",
            Verdict::Fail(_) => "fail",
            Verdict::Neutral(_) => "neutral",
            Verdict::TempError(_) => "temperror",
            Verdict::PermError(_) => "permerror",
        }
    }

    pub fn why(&self) -> &str {
        match self {
            Verdict::Pass => "",
            Verdict::Fail(w) | Verdict::Neutral(w) | Verdict::TempError(w) | Verdict::PermError(w) => w,
        }
    }
}

/// One signature checked: its domain (d=), selector and verdict.
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    pub domain: String,
    pub selector: String,
    pub verdict: Verdict,
}

/// Where keys are asked for: DNS, or given (tests).
pub trait Keys {
    /// The TXT records of `name`; Ok(None): no such name; Err: ask again later.
    fn txt(&self, name: &str) -> Result<Option<Vec<String>>, String>;
}

/// The name servers of /etc/resolv.conf.
pub struct Dns(pub Vec<IpAddr>);

impl Keys for Dns {
    fn txt(&self, name: &str) -> Result<Option<Vec<String>>, String> {
        resolve::txt(&self.0, name)
    }
}

enum Key {
    Rsa(PublicKey),
    Ed(Box<[u8; 32]>),
}

/// The key a record gives for algorithm `alg` (`rsa` or `ed25519`).
fn key_from(records: &[String], alg: &str) -> Result<Key, Verdict> {
    let mut last = Verdict::PermError("no key record".into());
    for rec in records {
        let Some(t) = tags(rec) else {
            last = Verdict::PermError("the key record is broken".into());
            continue;
        };
        if tag(&t, "v").is_some_and(|v| v != "DKIM1") {
            last = Verdict::PermError("the key record is not v=DKIM1".into());
            continue;
        }
        let k = tag(&t, "k").unwrap_or("rsa");
        if k != alg {
            last = Verdict::PermError(format!("the key is {k}, the signature {alg}"));
            continue;
        }
        if tag(&t, "h").is_some_and(|h| !h.split(':').any(|x| x.trim() == "sha256")) {
            last = Verdict::PermError("the key does not take sha256".into());
            continue;
        }
        let p = no_space(tag(&t, "p").unwrap_or(""));
        if p.is_empty() {
            return Err(Verdict::PermError("the key was revoked (p= empty)".into()));
        }
        let raw = crate::mime::base64(p.as_bytes());
        return match alg {
            "rsa" => match PublicKey::from_spki(&raw) {
                Some(pk) if pk.n.iter().skip_while(|&&b| b == 0).count() >= 128 => Ok(Key::Rsa(pk)),
                Some(_) => Err(Verdict::PermError("an RSA key under 1024 bits (RFC 8301)".into())),
                None => Err(Verdict::PermError("the RSA key cannot be read".into())),
            },
            _ => match <[u8; 32]>::try_from(raw.as_slice()) {
                Ok(k) => Ok(Key::Ed(Box::new(k))),
                Err(_) => Err(Verdict::PermError("the Ed25519 key is not 32 bytes".into())),
            },
        };
    }
    Err(last)
}

/// Is `sub` `d` or under it (case aside)?
fn under(sub: &str, d: &str) -> bool {
    let (sub, d) = (sub.to_ascii_lowercase(), d.to_ascii_lowercase());
    sub == d || sub.ends_with(&format!(".{d}"))
}

/// Every DKIM-Signature of the message (the first [`MAX_SIGNATURES`]) checked. `open` gives the
/// message from its start each time (one read per signature whose body hash must be made).
pub fn verify(open: &mut dyn FnMut() -> io::Result<Box<dyn Read>>, keys: &dyn Keys, now: u64) -> io::Result<Vec<Checked>> {
    let fields = read_header(&mut BufReader::new(open()?))?;
    let mut out = Vec::new();
    for f in fields.iter().filter(|f| f.name == "dkim-signature").take(MAX_SIGNATURES) {
        out.push(check_one(f, &fields, open, keys, now));
    }
    Ok(out)
}

fn check_one(f: &Field, fields: &[Field], open: &mut dyn FnMut() -> io::Result<Box<dyn Read>>, keys: &dyn Keys, now: u64) -> Checked {
    let value = f.raw.split_once(':').map(|x| x.1).unwrap_or("");
    let mut c = Checked { domain: String::new(), selector: String::new(), verdict: Verdict::PermError("no tags".into()) };
    let Some(t) = tags(value) else {
        c.verdict = Verdict::PermError("the signature's tags are broken".into());
        return c;
    };
    c.domain = tag(&t, "d").unwrap_or("").to_ascii_lowercase();
    c.selector = tag(&t, "s").unwrap_or("").to_string();
    c.verdict = check_tags(f, &t, fields, open, keys, now, &c.domain, &c.selector).err().unwrap_or(Verdict::Pass);
    c
}

#[allow(clippy::too_many_arguments)]
fn check_tags(f: &Field, t: &[(String, String)], fields: &[Field], open: &mut dyn FnMut() -> io::Result<Box<dyn Read>>, keys: &dyn Keys, now: u64, d: &str, s: &str) -> Result<(), Verdict> {
    let perm = |w: &str| Verdict::PermError(w.to_string());
    if tag(t, "v") != Some("1") {
        return Err(perm("v= is not 1"));
    }
    let a = tag(t, "a").ok_or_else(|| perm("no a="))?;
    let alg = match a {
        "rsa-sha256" => "rsa",
        "ed25519-sha256" => "ed25519",
        "rsa-sha1" => return Err(perm("rsa-sha1 is no longer taken (RFC 8301)")),
        other => return Err(Verdict::Neutral(format!("an algorithm not known here: {other}"))),
    };
    let b = crate::mime::base64(no_space(tag(t, "b").ok_or_else(|| perm("no b="))?).as_bytes());
    let bh = crate::mime::base64(no_space(tag(t, "bh").ok_or_else(|| perm("no bh="))?).as_bytes());
    if d.is_empty() || s.is_empty() || !d.contains('.') {
        return Err(perm("no d= or s="));
    }
    let h: Vec<String> = tag(t, "h").ok_or_else(|| perm("no h="))?.split(':').map(|x| x.trim().to_ascii_lowercase()).collect();
    if !h.iter().any(|x| x == "from") {
        return Err(perm("h= does not sign From"));
    }
    if h.len() > 100 {
        return Err(perm("h= names too many fields"));
    }
    if let Some(i) = tag(t, "i") {
        let dom = i.rsplit_once('@').map(|x| x.1).unwrap_or("");
        if !under(dom, d) {
            return Err(perm("i= is not under d="));
        }
    }
    let (hc, bc) = match tag(t, "c").unwrap_or("simple/simple").split_once('/') {
        Some((x, y)) => (x.to_string(), y.to_string()),
        None => (tag(t, "c").unwrap_or("simple").to_string(), "simple".into()),
    };
    let canon = |w: &str| match w {
        "simple" => Ok(Canon::Simple),
        "relaxed" => Ok(Canon::Relaxed),
        _ => Err(perm("c= is neither simple nor relaxed")),
    };
    let (hc, bc) = (canon(&hc)?, canon(&bc)?);
    let limit = match tag(t, "l") {
        Some(l) => Some(l.parse::<u64>().map_err(|_| perm("l= is no number"))?),
        None => None,
    };
    if let Some(x) = tag(t, "x") {
        let x = x.parse::<u64>().map_err(|_| perm("x= is no number"))?;
        if x < now {
            return Err(perm("the signature has expired (x=)"));
        }
        if let Some(st) = tag(t, "t").and_then(|v| v.parse::<u64>().ok()) {
            if x < st {
                return Err(perm("x= is before t="));
            }
        }
    }
    if tag(t, "q").is_some_and(|q| !q.split(':').any(|x| x.trim() == "dns/txt")) {
        return Err(perm("q= is not dns/txt"));
    }
    // the body
    let mut r = BufReader::new(open().map_err(|e| Verdict::TempError(e.to_string()))?);
    read_header(&mut r).map_err(|e| Verdict::TempError(e.to_string()))?;
    let (got, total) = body_hash(&mut r, bc, limit).map_err(|e| Verdict::TempError(e.to_string()))?;
    if limit.is_some_and(|l| l > total) {
        return Err(perm("l= is longer than the body"));
    }
    if got[..] != bh[..] {
        return Err(Verdict::Fail("the body was changed (bh= differs)".into()));
    }
    // the key
    let name = format!("{s}._domainkey.{d}");
    let records = match keys.txt(&name) {
        Ok(Some(r)) if !r.is_empty() => r,
        Ok(_) => return Err(perm(&format!("no key at {name}"))),
        Err(e) => return Err(Verdict::TempError(format!("{name}: {e}"))),
    };
    let key = key_from(&records, alg)?;
    let text = signed_text(fields, &h, hc, &without_b(&f.raw));
    let ok = match key {
        Key::Rsa(pk) => pk.verify_pkcs1(Hash::Sha256, text.as_bytes(), &b),
        Key::Ed(pk) => <[u8; 64]>::try_from(b.as_slice()).is_ok_and(|sig| phai_crypto::ed25519::verify(&pk, &Sha256::digest(text.as_bytes()), &sig)),
    };
    if ok {
        Ok(())
    } else {
        Err(Verdict::Fail("the signature does not match".into()))
    }
}

/// The folder of the domains' keys (`DOMAIN.der`, RSAPrivateKey, 0600) under the mail root.
pub const KEYS: &str = ".dkim";
/// The size of keys made here (RFC 8301: at least 1024, 2048 recommended).
pub const KEY_BITS: usize = 2048;

fn domain_ok(d: &str) -> bool {
    d.len() <= 253 && d.contains('.') && d.split('.').all(|l| !l.is_empty() && l.len() <= 63 && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
}

/// `domain`'s key from `root/.dkim`, made and kept the first time (a key made at once by two
/// threads: the first one written is the one used). None for a name that is no domain.
pub fn signer(root: &std::path::Path, domain: &str, rand: &mut dyn FnMut(&mut [u8])) -> io::Result<Option<Signer>> {
    let domain = domain.to_ascii_lowercase();
    if !domain_ok(&domain) {
        return Ok(None);
    }
    let dir = root.join(KEYS);
    let file = dir.join(format!("{domain}.der"));
    if let Ok(b) = std::fs::read(&file) {
        if let Some(key) = PrivateKey::from_der(&b) {
            return Ok(Some(Signer { domain, selector: SELECTOR.into(), key }));
        }
    }
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    }
    let key = PrivateKey::generate(KEY_BITS, rand);
    let tmp = dir.join(format!(".{domain}.{}.new", std::process::id()));
    {
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        let mut f = o.open(&tmp)?;
        std::io::Write::write_all(&mut f, &key.to_der())?;
        f.sync_all()?;
    }
    // hard link: never over a key another made meanwhile
    let r = std::fs::hard_link(&tmp, &file);
    let _ = std::fs::remove_file(&tmp);
    match r {
        Ok(()) => Ok(Some(Signer { domain, selector: SELECTOR.into(), key })),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            let b = std::fs::read(&file)?;
            Ok(PrivateKey::from_der(&b).map(|key| Signer { domain, selector: SELECTOR.into(), key }))
        }
        Err(e) => Err(e),
    }
}

/// A queued message as it leaves: its leading `Return-Path:` taken off (RFC 5321 4.4: only final
/// delivery adds one) and, when `sign` has a key for the domain of its From, a DKIM-Signature put
/// first. The reader and its length.
pub fn outgoing(path: &std::path::Path, sign: &dyn Fn(&str) -> Option<std::sync::Arc<Signer>>, now: u64, rand: &mut dyn FnMut(&mut [u8])) -> io::Result<(Box<dyn Read + Send>, u64)> {
    use std::io::{Seek, SeekFrom};
    let mut f = std::fs::File::open(path)?;
    let len = f.metadata()?.len();
    // how many bytes the Return-Path field takes at the start
    let skip = {
        let mut r = BufReader::new(&mut f);
        let mut at = 0u64;
        let mut line = Vec::new();
        let mut in_rp = false;
        loop {
            line.clear();
            let n = r.read_until(b'\n', &mut line)?;
            if n == 0 {
                break;
            }
            let starts_rp = line.len() >= 12 && line[..12].eq_ignore_ascii_case(b"return-path:");
            let cont = in_rp && matches!(line[0], b' ' | b'\t');
            if starts_rp || cont {
                in_rp = true;
                at += n as u64;
            } else {
                break;
            }
        }
        at
    };
    f.seek(SeekFrom::Start(skip))?;
    // the From's domain, from the header
    let fields = read_header(&mut BufReader::new(&mut f))?;
    let from = fields.iter().find(|x| x.name == "from").map(|x| x.raw.split_once(':').map(|v| v.1).unwrap_or("").to_string()).unwrap_or_default();
    let domain = crate::mime::addresses(&from.replace("\r\n", "")).into_iter().find_map(|a| a.host).unwrap_or_default().to_ascii_lowercase();
    let mut head = String::new();
    if let Some(s) = sign(&domain) {
        f.seek(SeekFrom::Start(skip))?;
        head = s.sign(&mut f, now, rand)?;
    }
    f.seek(SeekFrom::Start(skip))?;
    let total = len - skip + head.len() as u64;
    Ok((Box::new(io::Cursor::new(head.into_bytes()).chain(f)), total))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// RFC 6376 3.4.5's example, as written there.
    const EXAMPLE: &str = "A: X\r\nB : Y\t\r\n\tZ  \r\n\r\n C \r\nD \t E\r\n\r\n\r\n";

    #[test]
    fn canonical_forms_as_rfc_6376_3_4_5() {
        let mut r = Cursor::new(EXAMPLE.as_bytes());
        let fields = read_header(&mut r).unwrap();
        let relaxed: String = fields.iter().map(|f| relaxed_header(&f.raw)).collect();
        assert_eq!(relaxed, "a:X\r\nb:Y Z\r\n");
        let simple: String = fields.iter().map(|f| f.raw.clone()).collect();
        assert_eq!(simple, "A: X\r\nB : Y\t\r\n\tZ  \r\n");
        let at = r.position();
        let hash = |canon, limit| body_hash(&mut Cursor::new(&EXAMPLE.as_bytes()[at as usize..]), canon, limit).unwrap();
        assert_eq!(hash(Canon::Relaxed, None), (Sha256::digest(b" C\r\nD E\r\n"), 9));
        assert_eq!(hash(Canon::Simple, None), (Sha256::digest(b" C \r\nD \t E\r\n"), 12));
        assert_eq!(hash(Canon::Relaxed, Some(4)).0, Sha256::digest(b" C\r\n"));
        // the same message kept with LF only (Maildir) gives the same
        let lf = EXAMPLE.replace("\r\n", "\n");
        let mut r = Cursor::new(lf.as_bytes());
        read_header(&mut r).unwrap();
        assert_eq!(body_hash(&mut r, Canon::Relaxed, None).unwrap().0, Sha256::digest(b" C\r\nD E\r\n"));
        // empty bodies (RFC 6376 3.4.3, 3.4.4)
        assert_eq!(body_hash(&mut Cursor::new(b""), Canon::Simple, None).unwrap().0, Sha256::digest(b"\r\n"));
        assert_eq!(body_hash(&mut Cursor::new(b"\r\n\r\n"), Canon::Relaxed, None).unwrap().0, Sha256::digest(b""));
    }

    #[test]
    fn the_b_tag_emptied_and_tags_read() {
        assert_eq!(without_b("DKIM-Signature: a=rsa-sha256; bh=abc=; b=XYZ\r\n\tQ=\r\n"), "DKIM-Signature: a=rsa-sha256; bh=abc=; b=\r\n");
        assert_eq!(without_b("DKIM-Signature: b = XY; d=x.example\r\n"), "DKIM-Signature: b =; d=x.example\r\n");
        let t = tags(" v=1; a=rsa-sha256;\r\n\td=x.example ; b=AB\r\n CD;").unwrap();
        assert_eq!(tag(&t, "d"), Some("x.example"));
        assert_eq!(no_space(tag(&t, "b").unwrap()), "ABCD");
        assert!(tags("a=1; a=2").is_none(), "a tag twice");
        assert!(tags("novalue").is_none());
    }

    struct Given(Vec<(String, Vec<String>)>);
    impl Keys for Given {
        fn txt(&self, name: &str) -> Result<Option<Vec<String>>, String> {
            if name.starts_with("down.") {
                return Err("timed out".into());
            }
            Ok(self.0.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone()))
        }
    }

    fn rand() -> impl FnMut(&mut [u8]) {
        let mut c = 0u64;
        move |b: &mut [u8]| {
            for chunk in b.chunks_mut(32) {
                c += 1;
                let h = Sha256::digest(&c.to_be_bytes());
                chunk.copy_from_slice(&h[..chunk.len()]);
            }
        }
    }

    fn check(msg: &str, keys: &Given) -> Vec<Checked> {
        let m = msg.as_bytes().to_vec();
        verify(&mut || Ok(Box::new(Cursor::new(m.clone())) as Box<dyn Read>), keys, 1_800_000_000).unwrap()
    }

    const MSG: &str = "From: สมชาย <somchai@office.example>\nTo: friend@far.example\nSubject: =?UTF-8?B?4Lij4Liy4Lii4LiH4Liy4LiZ?=\nDate: Sun, 13 Dec 2026 10:00:00 +0700\nMessage-ID: <1@office.example>\n\nสวัสดี\n.dot line\n\n";

    #[test]
    fn signed_here_checked_here() {
        let mut r = rand();
        let s = Signer { domain: "office.example".into(), selector: SELECTOR.into(), key: PrivateKey::generate(1024, &mut r) };
        let (name, txt) = s.record();
        assert_eq!(name, "phai._domainkey.office.example");
        let keys = Given(vec![(name.clone(), vec![txt.clone()])]);
        let sig = s.sign(MSG.as_bytes(), 1_800_000_000, &mut r).unwrap();
        assert!(sig.starts_with("DKIM-Signature: v=1; a=rsa-sha256; c=relaxed/relaxed;\r\n\td=office.example; s=phai; t=1800000000;\r\n"), "{sig}");
        assert!(sig.contains("h=from:subject:date:to:message-id:from;"), "{sig}");
        assert!(sig.lines().all(|l| l.len() <= 78), "folded");
        let signed = format!("{sig}{MSG}");
        assert_eq!(check(&signed, &keys), vec![Checked { domain: "office.example".into(), selector: "phai".into(), verdict: Verdict::Pass }]);
        // what relaxed forgives: spaces, case of names, a header line folded on the way, CRLF
        let relaxed = signed.replace("Subject: =?", "subject:   =?").replace("\n", "\r\n");
        assert_eq!(check(&relaxed, &keys)[0].verdict, Verdict::Pass);
        // and what it does not
        let body = signed.replace("สวัสดี", "สวัสดีครับ");
        assert_eq!(check(&body, &keys)[0].verdict.word(), "fail");
        let subject = signed.replace("Subject: =?UTF-8?B?4Lij", "Subject: =?UTF-8?B?4LiX");
        assert_eq!(check(&subject, &keys)[0].verdict.word(), "fail");
        let from_added = format!("{sig}From: boss@office.example\n{MSG}");
        assert_eq!(check(&from_added, &keys)[0].verdict.word(), "fail", "a From added is caught (signed once more)");
        // a header field not signed may be added (Received on the way)
        let received = format!("Received: from somewhere\n{signed}");
        assert_eq!(check(&received, &keys)[0].verdict, Verdict::Pass);
        // the key: missing, revoked, DNS down, the wrong kind, too short
        assert_eq!(check(&signed, &Given(vec![]))[0].verdict.word(), "permerror");
        assert_eq!(check(&signed, &Given(vec![(name.clone(), vec!["v=DKIM1; k=rsa; p=".into()])]))[0].verdict.why(), "the key was revoked (p= empty)");
        assert_eq!(check(&signed, &Given(vec![(name.clone(), vec!["v=DKIM1; k=ed25519; p=AAAA".into()])]))[0].verdict.word(), "permerror");
        let down = signed.replace("d=office.example", "d=down.office.example");
        // d= changed: the signature covers itself, but the key is asked first only after the body
        assert_eq!(check(&down, &keys)[0].domain, "down.office.example");
    }

    #[test]
    fn ed25519_and_what_is_refused() {
        let seed = [7u8; 32];
        let public = phai_crypto::ed25519::public_key(&seed);
        let keys = Given(vec![("ed._domainkey.office.example".into(), vec![format!("v=DKIM1; k=ed25519; p={}", crate::dsn::b64(&public))])]);
        // signed by hand as RFC 8463 says: Ed25519 over the SHA-256 of the signed text
        let mut r = Cursor::new(MSG.as_bytes());
        let fields = read_header(&mut r).unwrap();
        let (bh, _) = body_hash(&mut r, Canon::Relaxed, None).unwrap();
        let head = format!("DKIM-Signature: v=1; a=ed25519-sha256; c=relaxed/relaxed; d=office.example; s=ed; h=from:to:subject; bh={}; b=", crate::dsn::b64(&bh));
        let text = signed_text(&fields, &["from".into(), "to".into(), "subject".into()], Canon::Relaxed, &head);
        let sig = phai_crypto::ed25519::sign(&seed, &Sha256::digest(text.as_bytes()));
        let msg = format!("{head}{}\n{MSG}", crate::dsn::b64(&sig));
        assert_eq!(check(&msg, &keys)[0].verdict, Verdict::Pass);
        assert_eq!(check(&msg.replace("friend@", "enemy@"), &keys)[0].verdict.word(), "fail");
        // rsa-sha1, h= without from, i= elsewhere, x= passed, l= past the body: refused
        let base = "DKIM-Signature: v=1; d=office.example; s=ed; bh=AA==; b=AA==;";
        for (extra, why) in [
            (" a=rsa-sha1; h=from", "rsa-sha1"),
            (" a=ed25519-sha256; h=to", "From"),
            (" a=ed25519-sha256; h=from; i=@elsewhere.example", "i="),
            (" a=ed25519-sha256; h=from; x=1", "expired"),
            (" a=ed25519-sha256; h=from; l=99999", "l="),
        ] {
            let v = &check(&format!("{base}{extra}\n{MSG}"), &keys)[0].verdict;
            assert!(v.word() == "permerror" && v.why().contains(why), "{extra}: {v:?}");
        }
        // more signatures than are looked at
        let many: String = (0..9).map(|_| format!("{base} a=x\n")).collect();
        assert_eq!(check(&format!("{many}{MSG}"), &keys).len(), MAX_SIGNATURES);
        // none at all
        assert!(check(MSG, &keys).is_empty());
    }

    #[test]
    fn a_key_kept_and_a_message_made_ready_to_leave() {
        let root = std::env::temp_dir().join(format!("phai-dkim-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let mut r = rand();
        assert!(signer(&root, "../etc", &mut r).unwrap().is_none(), "no path out of the folder");
        let s1 = signer(&root, "Office.example", &mut r).unwrap().unwrap();
        assert_eq!(s1.key.n.len(), KEY_BITS / 8);
        let s2 = signer(&root, "office.example", &mut r).unwrap().unwrap();
        assert_eq!(s1.key.n, s2.key.n, "kept, not made again");
        let (rn, rt) = s1.record();
        let keys = Given(vec![(rn, vec![rt])]);
        let s1 = std::sync::Arc::new(s1);
        let file = root.join("msg");
        std::fs::write(&file, format!("Return-Path: <somchai@office.example>\nReceived: from pc\n\tby office\n{MSG}")).unwrap();
        let sign = |d: &str| (d == "office.example").then(|| s1.clone());
        let (mut m, len) = outgoing(&file, &sign, 1_800_000_000, &mut r).unwrap();
        let mut out = Vec::new();
        m.read_to_end(&mut out).unwrap();
        assert_eq!(out.len() as u64, len);
        let text = String::from_utf8(out).unwrap();
        assert!(text.starts_with("DKIM-Signature: v=1;"));
        assert!(!text.contains("Return-Path"), "{text}");
        assert!(text.contains("Received: from pc\n\tby office\n"));
        assert_eq!(check(&text, &keys)[0].verdict, Verdict::Pass);
        // a From of another domain: left unsigned, still without Return-Path
        std::fs::write(&file, MSG.replace("somchai@office.example", "x@else.example")).unwrap();
        let (mut m, _) = outgoing(&file, &sign, 1_800_000_000, &mut r).unwrap();
        let mut out = String::new();
        m.read_to_string(&mut out).unwrap();
        assert!(out.starts_with("From: สมชาย <x@else.example>"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
